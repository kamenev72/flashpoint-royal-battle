import assert from 'node:assert/strict';
import { generateKeyPairSync } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { AccountState, findAssociatedTokenPda, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import { address, getAddressDecoder, getCompiledTransactionMessageDecoder, getTransactionDecoder, type Address } from '@solana/kit';
import {
  BATTLE_STATE, findBattlePda, findBattleProgramDataPda, findVaultPda, FLASHPOINT_BATTLE_PROGRAM_ADDRESS, getBattleDecoder,
  MATCH_TIMEOUT_SECS, START_TIMEOUT_SECS, type AdmittedBattleChain, type BattleDeployment,
} from '../src/battle/chain/index.js';
import {
  cancelSpec, createSpec, exitCode, initConfigSpec, loadMatch, runSingle, RunnerRefusal, RunnerState, setConfigSpec, walletFromKeyBytes, withdrawFeeSpec,
  type BattleChainPort, type SingleReport, type SingleSpec, type StateStore,
} from '../src/battle/chain/runner/index.js';
import { decodeBase64 } from '../src/index.js';
import { repoRoot } from '../tools/codegen.mjs';
import { Crash, MODEL_GENESIS, ModelChain, SLOT_MS } from './battle-chain-model.js';

const key = (n: number) => getAddressDecoder().decode(new Uint8Array(32).fill(n)) as Address;
const golden = getBattleDecoder().decode(Uint8Array.from(Buffer.from(JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8')).battle.hex, 'hex')));
const KICKOFF = 1_800_000_000n;
const MINT = key(4);
const LOCAL = join(repoRoot(), 'tools/battle/journals');

function keyBytes(): Uint8Array {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const priv = privateKey.export({ format: 'der', type: 'pkcs8' }).subarray(-32);
  const pub = publicKey.export({ format: 'der', type: 'spki' }).subarray(-32);
  return Uint8Array.from([...priv, ...pub]);
}
class MemoryStore implements StateStore {
  text: string | null = null;
  saves = 0;
  crashAt = 0;
  before = false;
  async load() { return this.text; }
  async save(text: string) {
    this.saves += 1;
    if (this.saves === this.crashAt && this.before) throw new Crash('before save');
    this.text = text;
    if (this.saves === this.crashAt) throw new Crash('after save');
  }
}
const ataOf = async (owner: string) => (await findAssociatedTokenPda({ owner: address(owner), mint: MINT, tokenProgram: TOKEN_PROGRAM_ADDRESS }))[0];

type Who = 'admin' | 'ua' | 'keeper' | 'admin2' | 'keeper2' | 'other';
/** A model chain with a battle (joining, deadline far ahead) of the MINT, its vault, the admin's
 * treasury (ATA), and named keys; Config is absent until `configured`. */
async function world() {
  const bytes = { admin: keyBytes(), ua: keyBytes(), keeper: keyBytes(), admin2: keyBytes(), keeper2: keyBytes(), other: keyBytes() };
  const who = {} as Record<Who, Address>;
  for (const k of Object.keys(bytes) as Who[]) who[k] = (await walletFromKeyBytes(bytes[k])).address as Address;
  const [battle] = await findBattlePda(7n);
  const [vault] = await findVaultPda({ battle });
  const model = new ModelChain({ battle, kickoffUnix: KICKOFF, matchId: new Uint8Array(32), windowSecs: 30n, deltaSecs: 5n, golden, finalizedLag: 4n, players: 0 });
  model.battle = { ...model.battle, mint: MINT, vault, entryAmount: 1_000_000n, joinDeadline: KICKOFF + 100_000n, tickets: 0, alive: 0, feeWithdrawn: 0, feeTotal: 0n, dust: 0n };
  model.upgradeAuthority = who.ua;
  model.keeper = who.keeper;
  const treasury = await ataOf(who.admin);
  model.tokens.set(treasury, { owner: who.admin, amount: 0n });
  model.tokens.set(vault, { owner: battle, amount: 0n });
  await model.setConfig(null);
  const [programData] = await findBattleProgramDataPda();
  const deployment: BattleDeployment = Object.freeze({ programData, elfSha256: 'ab'.repeat(32), elfBytes: 1024, programDataBytes: 1069, deploySlot: 0n, upgradeAuthority: who.ua });
  const chain = (c: { admin: Address; keeper: Address; treasury: Address }): AdmittedBattleChain => Object.freeze({
    programAddress: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, configAddress: model.configAddress!, mintAddress: MINT, ...c, genesisHash: MODEL_GENESIS,
  });
  const configured = async (c: { admin: Address; keeper: Address; treasury: Address } = { admin: who.admin, keeper: who.keeper, treasury }) => {
    await model.setConfig({ ...c, mint: MINT, bump: model.configBump });
    return chain(c);
  };
  return { bytes, who, battle, vault, model, treasury, deployment, chain, configured };
}
type World = Awaited<ReturnType<typeof world>>;

async function single(w: World, admitted: AdmittedBattleChain, signers: readonly Who[], spec: SingleSpec, store: StateStore, extra: object = {}, chain?: BattleChainPort): Promise<SingleReport> {
  const wallet = await walletFromKeyBytes(w.bytes[signers[0]!], signers.slice(1).map(s => w.bytes[s]));
  const state = await RunnerState.open(store, {
    role: spec.role, program: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, genesis: MODEL_GENESIS, battle: spec.subject, signer: wallet.address,
    journal_sha256: spec.journal?.journal_sha256 ?? null, births_sha256: spec.journal?.births_sha256 ?? null,
  });
  return runSingle({ chain: chain ?? w.model.port(), wallet, state, admitted, reviewFingerprint: 'ab'.repeat(32) },
    spec, { cuPrice: 0n, sleep: ms => w.model.sleep(ms), clockMs: () => w.model.ms, deadlineAt: w.model.ms + 120_000, ...extra });
}
const brief = (r: SingleReport) => [r.outcome, r.refusal?.category ?? null, r.refusal?.detail ?? null];
/** The chain's Clock at the next read (no time passes before a run's first read). */
const readNow = (m: ModelChain) => m.startUnix + (m.slot * BigInt(SLOT_MS)) / 1000n;
/** Reads (and the finalized head) lag the tip by `slots`. */
function lagReads(m: ModelChain, slots: number) {
  m.lag.read = slots; m.lag.head = slots;
}
/** A harmless duplicate: reads lag the tip until the first duplicate the program refuses. */
function lagUntilDuplicate(m: ModelChain, slots: number) {
  lagReads(m, slots);
  return { progress: (e: { event: string }) => { if (e.event === 'duplicate') lagReads(m, 0); } };
}
/** Kill the run right after its first send: the next durable write never happens. */
function killAfterSend(m: ModelChain, store: MemoryStore) {
  m.afterSend = () => { m.afterSend = null; store.crashAt = store.saves + 1; store.before = true; };
}
const sentSignatures = (m: ModelChain, op: string) => m.sends.filter(x => x.op === op).map(x => x.signature);

test('single_init_config_creates_the_config_once_co_signed_and_says_already_after', async () => {
  const w = await world();
  const admitted = w.chain({ admin: w.who.admin, keeper: w.who.keeper, treasury: w.treasury });
  const spec = await initConfigSpec({ admitted, deployment: w.deployment, upgradeAuthority: w.who.ua });
  const store = new MemoryStore();
  const r = await single(w, admitted, ['admin', 'ua'], spec, store);
  assert.deepEqual([...brief(r), r.packets.sent, r.in_flight], ['initialized', null, null, 1, false]);
  assert.deepEqual(w.model.config, { admin: w.who.admin, keeper: w.who.keeper, treasury: w.treasury, mint: MINT, bump: w.model.configBump });
  assert.deepEqual([r.config, r.admin, r.keeper, r.treasury, r.mint], [w.model.configAddress, w.who.admin, w.who.keeper, w.treasury, MINT]);
  // The packet the model executed carried both signers: the admin pays, the upgrade authority signs.
  const packet = JSON.parse(JSON.parse(store.text!).records[0].packet) as { wireBase64: string };
  const tx = getTransactionDecoder().decode(decodeBase64(packet.wireBase64));
  const m = getCompiledTransactionMessageDecoder().decode(tx.messageBytes);
  assert.deepEqual(m.staticAccounts.slice(0, m.header.numSignerAccounts), [w.who.admin, w.who.ua]);
  assert.ok(Object.values(tx.signatures).every(s => s !== null));
  // Again, and from a fresh state: already, nothing sent.
  const again = await single(w, admitted, ['admin', 'ua'], spec, store);
  assert.deepEqual([again.outcome, again.packets.sent], ['already', 0]);
  const fresh = await single(w, admitted, ['admin', 'ua'], spec, new MemoryStore());
  assert.deepEqual([fresh.outcome, fresh.packets.sent], ['already', 0]);
  // A Config with other values: refused, never overwritten.
  await w.model.setConfig({ admin: w.who.admin, keeper: w.who.keeper2, treasury: w.treasury, mint: MINT, bump: w.model.configBump });
  assert.deepEqual(brief(await single(w, admitted, ['admin', 'ua'], spec, new MemoryStore())), ['refused', 'chain', 'another config']);
  // No treasury account: refused before anything is built.
  const t = await world();
  t.model.tokens.delete(t.treasury);
  const ta = t.chain({ admin: t.who.admin, keeper: t.who.keeper, treasury: t.treasury });
  const tr = await single(t, ta, ['admin', 'ua'], await initConfigSpec({ admitted: ta, deployment: t.deployment, upgradeAuthority: t.who.ua }), new MemoryStore());
  assert.deepEqual([...brief(tr), t.model.sends.length], ['refused', 'chain', 'treasury', 0]);
});

test('single_init_config_resends_after_a_kill_and_reads_a_config_made_meanwhile', async () => {
  // Killed right after the send: the rerun resends the same bytes (no second packet) and first sees
  // it land ('initialized'); the run after that says 'already'.
  const w = await world();
  const admitted = w.chain({ admin: w.who.admin, keeper: w.who.keeper, treasury: w.treasury });
  const spec = await initConfigSpec({ admitted, deployment: w.deployment, upgradeAuthority: w.who.ua });
  const store = new MemoryStore();
  killAfterSend(w.model, store);
  await assert.rejects(single(w, admitted, ['admin', 'ua'], spec, store), Crash);
  store.crashAt = 0;
  const r = await single(w, admitted, ['admin', 'ua'], spec, store);
  assert.equal(r.outcome, 'initialized');
  assert.equal(new Set(sentSignatures(w.model, 'init')).size, 1, 'the same packet, resent');
  assert.deepEqual(w.model.applied.filter(o => o === 'init'), ['init']);
  assert.equal((await single(w, admitted, ['admin', 'ua'], spec, store)).outcome, 'already');
  // The same Config created meanwhile (a read behind the tip): AccountAlreadyInUse (0) is a
  // harmless duplicate; the re-read decides. Kept behind, the run stops 'stalled'.
  const d = await world();
  const da = d.chain({ admin: d.who.admin, keeper: d.who.keeper, treasury: d.treasury });
  const ds = await initConfigSpec({ admitted: da, deployment: d.deployment, upgradeAuthority: d.who.ua });
  await d.model.sleep(40_000);
  await d.configured();
  const dup = await single(d, da, ['admin', 'ua'], ds, new MemoryStore(), lagUntilDuplicate(d.model, 60));
  assert.deepEqual([dup.outcome, dup.packets.duplicates, dup.packets.sent], ['already', 1, 0]);
  const e = await world();
  const ea = e.chain({ admin: e.who.admin, keeper: e.who.keeper, treasury: e.treasury });
  await e.model.sleep(40_000);
  await e.configured();
  lagReads(e.model, 60);
  const stuck = await single(e, ea, ['admin', 'ua'], await initConfigSpec({ admitted: ea, deployment: e.deployment, upgradeAuthority: e.who.ua }), new MemoryStore());
  assert.deepEqual(brief(stuck), ['refused', 'stalled', 'duplicate without effect']);
  assert.equal(stuck.packets.duplicates, 11);
});

test('single_set_config_hands_over_by_generations_and_refuses_what_it_must', async () => {
  const w = await world();
  const start = await w.configured();
  const set = async (target: { admin: Address; keeper: Address }, signers: readonly Who[], store: StateStore, admitted = start) =>
    single(w, admitted, signers, await setConfigSpec({ admitted, payer: w.who[signers[0]!], target, deployment: w.deployment }), store);
  const store = new MemoryStore();
  // A to B to A to B from one state file: each lands under the next generation, each says 'set'.
  for (const keeper of [w.who.keeper2, w.who.keeper, w.who.keeper2]) {
    const r = await set({ admin: w.who.admin, keeper }, ['admin'], store);
    assert.deepEqual([r.outcome, r.in_flight], ['set', false]);
    assert.equal(w.model.config!.keeper, keeper);
  }
  assert.deepEqual(JSON.parse(store.text!).records.map((x: { id: string }) => x.id), ['setcfg-1-a1', 'setcfg-2-a1', 'setcfg-3-a1']);
  assert.equal((await set({ admin: w.who.admin, keeper: w.who.keeper2 }, ['admin'], store)).outcome, 'already');
  // The hand-over to another admin: the new admin co-signs; Config = (admin2, keeper, ATA(admin2)).
  const t2 = await ataOf(w.who.admin2);
  // Its treasury missing: refused before anything is built.
  assert.deepEqual(brief(await set({ admin: w.who.admin2, keeper: w.who.keeper }, ['admin', 'admin2'], store)), ['refused', 'chain', 'treasury']);
  w.model.tokens.set(t2, { owner: w.who.admin2, amount: 0n });
  const h = await set({ admin: w.who.admin2, keeper: w.who.keeper }, ['admin', 'admin2'], store);
  assert.equal(h.outcome, 'set');
  assert.deepEqual(w.model.config, { admin: w.who.admin2, keeper: w.who.keeper, treasury: t2, mint: MINT, bump: w.model.configBump });
  // Rerun by the old admin: done before the admin check.
  assert.equal((await set({ admin: w.who.admin2, keeper: w.who.keeper }, ['admin', 'admin2'], store)).outcome, 'already');
  // The old admin with another target: Config is read every loop, its admin is no longer the payer.
  assert.deepEqual(brief(await set({ admin: w.who.admin, keeper: w.who.keeper2 }, ['admin'], new MemoryStore())), ['refused', 'chain', 'not the admin']);
  // Decision 2a: never hand the admin to the upgrade authority.
  const now = w.chain({ admin: w.who.admin2, keeper: w.who.keeper, treasury: t2 });
  w.model.tokens.set(await ataOf(w.who.ua), { owner: w.who.ua, amount: 0n });
  const ua = await set({ admin: w.who.ua, keeper: w.who.keeper }, ['admin2', 'ua'], new MemoryStore(), now);
  assert.deepEqual([...brief(ua), w.model.config!.admin], ['refused', 'chain', 'new admin is the upgrade authority', w.who.admin2]);
  // Nor the keeper (review 4c-2 #7): refused before anything is built.
  const sends = w.model.sends.length;
  const kua = await set({ admin: w.who.admin2, keeper: w.who.ua }, ['admin2'], new MemoryStore(), now);
  assert.deepEqual([...brief(kua), w.model.config!.keeper, w.model.sends.length], ['refused', 'chain', 'keeper is the upgrade authority', w.who.keeper, sends]);
});

test('single_set_config_reads_a_hand_over_landed_meanwhile_and_refuses_other_arguments_in_flight', async () => {
  // A hand-over landed in a bank newer than the read (another party): the simulation says NotAdmin,
  // a harmless duplicate; the re-read shows the target: 'already', nothing sent.
  const w = await world();
  const start = await w.configured();
  const t2 = await ataOf(w.who.admin2);
  w.model.tokens.set(t2, { owner: w.who.admin2, amount: 0n });
  w.model.touch();
  await w.model.sleep(40_000);
  await w.model.setConfig({ admin: w.who.admin2, keeper: w.who.keeper, treasury: t2, mint: MINT, bump: w.model.configBump });
  const spec = await setConfigSpec({ admitted: start, payer: w.who.admin, target: { admin: w.who.admin2, keeper: w.who.keeper }, deployment: null });
  const r = await single(w, start, ['admin', 'admin2'], spec, new MemoryStore(), lagUntilDuplicate(w.model, 60));
  assert.deepEqual([r.outcome, r.packets.duplicates, r.packets.sent], ['already', 1, 0]);
  // A set-config whose packet never lands (bounded run: stopped, in flight); a rerun with another
  // target while it can still land is refused and signs nothing.
  const x = await world();
  const xs = await x.configured();
  x.model.dropOp = 'setcfg';
  const store = new MemoryStore();
  const first = await single(x, xs, ['admin'], await setConfigSpec({ admitted: xs, payer: x.who.admin, target: { admin: x.who.admin, keeper: x.who.keeper2 }, deployment: null }), store, { deadlineAt: x.model.ms + 5_000 });
  assert.deepEqual([first.outcome, first.in_flight], ['stopped', true]);
  const records = JSON.parse(store.text!).records.length, sends = x.model.sends.length;
  const other = await single(x, xs, ['admin'], await setConfigSpec({ admitted: xs, payer: x.who.admin, target: { admin: x.who.admin, keeper: x.who.other }, deployment: null }), store);
  assert.deepEqual(brief(other), ['refused', 'state', 'another set-config in flight with other arguments']);
  assert.deepEqual([JSON.parse(store.text!).records.length, x.model.sends.length], [records, sends]);
  // The same target resends the dropped packet until it is proven gone, then builds another: 'set'.
  const same = await single(x, xs, ['admin'], await setConfigSpec({ admitted: xs, payer: x.who.admin, target: { admin: x.who.admin, keeper: x.who.keeper2 }, deployment: null }), store);
  assert.deepEqual([same.outcome, x.model.config!.keeper, x.model.applied.filter(o => o === 'setcfg').length], ['set', x.who.keeper2, 1]);
});

test('single_cancel_keeper_reasons_the_timeout_path_and_refusals', async () => {
  const w = await world();
  const admitted = await w.configured();
  const store = new MemoryStore();
  const k = await single(w, admitted, ['keeper'], cancelSpec({ admitted, battle: w.battle, payer: w.who.keeper, reason: 1 }), store);
  assert.deepEqual([k.outcome, k.cancel_reason, w.model.battle.state, w.model.battle.cancelReason], ['cancelled', 1, BATTLE_STATE.cancelled, 1]);
  const again = await single(w, admitted, ['keeper'], cancelSpec({ admitted, battle: w.battle, payer: w.who.keeper, reason: 1 }), store);
  assert.deepEqual([again.outcome, again.cancel_reason, again.packets.sent], ['already', 1, 0]);
  // Anyone else, on the timeout path: one second early is refused with the seconds left; at the
  // deadline it cancels with reason 4 (TIMEOUT).
  const t = await world();
  const ta = await t.configured();
  t.model.battle = { ...t.model.battle, joinDeadline: readNow(t.model) - BigInt(START_TIMEOUT_SECS) + 1n };
  const early = await single(t, ta, ['other'], cancelSpec({ admitted: ta, battle: t.battle, payer: t.who.other, reason: 4 }), new MemoryStore());
  assert.deepEqual([...brief(early), t.model.sends.length], ['refused', 'chain', 'not timed out: 1 s left', 0]);
  t.model.battle = { ...t.model.battle, joinDeadline: readNow(t.model) - BigInt(START_TIMEOUT_SECS) };
  const timed = await single(t, ta, ['other'], cancelSpec({ admitted: ta, battle: t.battle, payer: t.who.other, reason: 4 }), new MemoryStore());
  assert.deepEqual([timed.outcome, timed.cancel_reason], ['cancelled', 4]);
  // A live battle: the match timeout from its start.
  const l = await world();
  const la = await l.configured();
  l.model.battle = { ...l.model.battle, state: BATTLE_STATE.live, startedAt: readNow(l.model) - BigInt(MATCH_TIMEOUT_SECS) + 5n };
  assert.deepEqual(brief(await single(l, la, ['other'], cancelSpec({ admitted: la, battle: l.battle, payer: l.who.other, reason: 4 }), new MemoryStore())), ['refused', 'chain', 'not timed out: 5 s left']);
  // Past full time: no cancel.
  l.model.battle = { ...l.model.battle, state: BATTLE_STATE.ended };
  assert.deepEqual(brief(await single(l, la, ['keeper'], cancelSpec({ admitted: la, battle: l.battle, payer: l.who.keeper, reason: 2 }), new MemoryStore())), ['refused', 'chain', 'past full time']);
  // Cancelled meanwhile (a read behind the tip): CannotCancel is a harmless duplicate, then 'already'.
  const d = await world();
  const da = await d.configured();
  await d.model.sleep(40_000);
  d.model.battle = { ...d.model.battle, state: BATTLE_STATE.cancelled, cancelReason: 2 };
  d.model.touch();
  const dup = await single(d, da, ['keeper'], cancelSpec({ admitted: da, battle: d.battle, payer: d.who.keeper, reason: 1 }), new MemoryStore(), lagUntilDuplicate(d.model, 60));
  assert.deepEqual([dup.outcome, dup.cancel_reason, dup.packets.duplicates], ['already', 2, 1]);
});

test('single_cancel_kill_and_rerun_resends_and_another_reason_in_flight_is_refused', async () => {
  const w = await world();
  const admitted = await w.configured();
  const store = new MemoryStore();
  killAfterSend(w.model, store);
  await assert.rejects(single(w, admitted, ['keeper'], cancelSpec({ admitted, battle: w.battle, payer: w.who.keeper, reason: 1 }), store), Crash);
  store.crashAt = 0;
  // While the dropped packet can still land, another reason is refused; the same one resends it.
  const other = await single(w, admitted, ['keeper'], cancelSpec({ admitted, battle: w.battle, payer: w.who.keeper, reason: 2 }), store);
  assert.deepEqual(brief(other), ['refused', 'state', 'another cancel in flight with another reason']);
  const r = await single(w, admitted, ['keeper'], cancelSpec({ admitted, battle: w.battle, payer: w.who.keeper, reason: 1 }), store);
  assert.deepEqual([r.outcome, r.cancel_reason, new Set(sentSignatures(w.model, 'cancel')).size], ['cancelled', 1, 1]);
});

test('single_withdraw_fee_moves_fee_and_dust_once_and_refuses_what_it_must', async () => {
  const final = async () => {
    const w = await world();
    const admitted = await w.configured();
    w.model.battle = { ...w.model.battle, state: BATTLE_STATE.final, feeTotal: 1_000n, dust: 7n };
    w.model.tokens.set(w.vault, { owner: w.battle, amount: 5_007n });
    w.model.touch();
    return { w, admitted };
  };
  const { w, admitted } = await final();
  const spec = await withdrawFeeSpec({ admitted, battle: w.battle, payer: w.who.admin });
  const store = new MemoryStore();
  const r = await single(w, admitted, ['admin'], spec, store);
  assert.deepEqual([r.outcome, r.amount, r.treasury, r.packets.sent], ['withdrawn', 1_007n, w.treasury, 1]);
  assert.deepEqual([w.model.tokens.get(w.treasury)!.amount, w.model.tokens.get(w.vault)!.amount, w.model.battle.feeWithdrawn], [1_007n, 4_000n, 1]);
  assert.deepEqual([(await single(w, admitted, ['admin'], spec, store)).outcome, (await single(w, admitted, ['admin'], spec, new MemoryStore())).outcome], ['already', 'already']);
  assert.equal(w.model.tokens.get(w.treasury)!.amount, 1_007n, 'paid once');
  // Refusals, each before anything is built.
  const refusedOn = async (patch: (x: Awaited<ReturnType<typeof final>>) => void, payer: Who, detail: string) => {
    const x = await final();
    patch(x);
    const rr = await single(x.w, x.admitted, [payer], await withdrawFeeSpec({ admitted: x.admitted, battle: x.w.battle, payer: x.w.who[payer] }), new MemoryStore());
    assert.deepEqual([...brief(rr), x.w.model.sends.length], ['refused', 'chain', detail, 0], detail);
  };
  await refusedOn(x => { x.w.model.battle = { ...x.w.model.battle, state: BATTLE_STATE.cancelled }; }, 'admin', 'cancelled: no fee');
  await refusedOn(x => { x.w.model.battle = { ...x.w.model.battle, state: BATTLE_STATE.live }; }, 'admin', 'not final');
  await refusedOn(() => {}, 'keeper', 'not the admin');
  await refusedOn(x => { x.w.model.tokens.set(x.w.treasury, { owner: x.w.who.admin, amount: 0n, state: AccountState.Frozen }); }, 'admin', 'treasury');
  await refusedOn(x => { x.w.model.tokens.set(x.w.treasury, { owner: x.w.who.other, amount: 0n }); }, 'admin', 'treasury');
  await refusedOn(x => { x.w.model.battle = { ...x.w.model.battle, vault: key(9) }; }, 'admin', 'vault');
  // Withdrawn meanwhile (a read behind the tip): FeeAlreadyWithdrawn is a harmless duplicate.
  const d = await final();
  await d.w.model.sleep(40_000);
  d.w.model.battle = { ...d.w.model.battle, feeWithdrawn: 1 };
  d.w.model.touch();
  const dup = await single(d.w, d.admitted, ['admin'], await withdrawFeeSpec({ admitted: d.admitted, battle: d.w.battle, payer: d.w.who.admin }), new MemoryStore(), lagUntilDuplicate(d.w.model, 60));
  assert.deepEqual([dup.outcome, dup.packets.duplicates, dup.amount], ['already', 1, 1_007n]);
  // Killed after the send: the rerun resends the same packet, which pays once.
  const k = await final();
  const ks = new MemoryStore();
  killAfterSend(k.w.model, ks);
  const kspec = await withdrawFeeSpec({ admitted: k.admitted, battle: k.w.battle, payer: k.w.who.admin });
  await assert.rejects(single(k.w, k.admitted, ['admin'], kspec, ks), Crash);
  ks.crashAt = 0;
  const kr = await single(k.w, k.admitted, ['admin'], kspec, ks);
  assert.deepEqual([kr.outcome, k.w.model.tokens.get(k.w.treasury)!.amount, new Set(sentSignatures(k.w.model, 'withdraw')).size], ['withdrawn', 1_007n, 1]);
});

test('single_create_keeps_the_cli_create_rules', async () => {
  const match = await loadMatch(readFileSync(join(LOCAL, 'fp065-localhost.json'), 'utf8'), readFileSync(join(LOCAL, 'fp065-localhost.births.json'), 'utf8'));
  const params = (entryAmount = 1_000_000n) => ({
    battleId: 7n, matchId: Uint8Array.from(match.binding.matchId), rulesHash: new Uint8Array(32), entryAmount, minPlayers: 3,
    joinDeadline: KICKOFF + 600n, windowSecs: match.binding.windowSecs, deltaSecs: match.binding.deltaSecs,
  });
  const w = await world();
  const admitted = await w.configured();
  w.model.battleExists = false;
  const store = new MemoryStore();
  const spec = (p = params()) => createSpec({ battle: w.battle, params: p, match, admitted });
  // Killed after the send: the rerun resends it ('created': first seen landing), the next run says
  // 'exists'.
  killAfterSend(w.model, store);
  await assert.rejects(single(w, admitted, ['keeper'], spec(), store), Crash);
  store.crashAt = 0;
  // Other parameters while it can land: refused, nothing signed.
  const records = JSON.parse(store.text!).records.length;
  assert.deepEqual(brief(await single(w, admitted, ['keeper'], spec(params(2_000_000n)), store)), ['refused', 'state', 'another create in flight with other parameters']);
  assert.equal(JSON.parse(store.text!).records.length, records);
  const c = await single(w, admitted, ['keeper'], spec(), store);
  assert.deepEqual([c.outcome, c.battle, c.battle_id, new Set(sentSignatures(w.model, 'create')).size], ['created', w.battle, 7n, 1]);
  assert.equal((await single(w, admitted, ['keeper'], spec(), store)).outcome, 'exists');
  assert.deepEqual(brief(await single(w, admitted, ['keeper'], spec(params(2_000_000n)), new MemoryStore())), ['refused', 'chain', 'another battle at this id']);
  // Killed once the send was recorded: the rerun only resends (counts no send of its own), and
  // still says 'created': it first saw that attempt land (critique 15: a kill and rerun is ours).
  const r2 = await world();
  const r2a = await r2.configured();
  r2.model.battleExists = false;
  const r2s = new MemoryStore();
  r2.model.afterSend = () => { r2.model.afterSend = null; r2s.crashAt = r2s.saves + 1; r2s.before = false; };
  await assert.rejects(single(r2, r2a, ['keeper'], createSpec({ battle: r2.battle, params: params(), match, admitted: r2a }), r2s), Crash);
  r2s.crashAt = 0;
  const again = await single(r2, r2a, ['keeper'], createSpec({ battle: r2.battle, params: params(), match, admitted: r2a }), r2s);
  assert.deepEqual([again.outcome, again.packets.sent, again.packets.resent >= 1], ['created', 0, true]);
  // Lamports at the PDA (System-owned, no data) are no battle; another owner is refused unread.
  const o = await world();
  const oa = await o.configured();
  o.model.battleExists = false;
  o.model.setRow(o.battle, { owner: TOKEN_PROGRAM_ADDRESS, data: new Uint8Array(8) });
  assert.deepEqual(brief(await single(o, oa, ['keeper'], createSpec({ battle: o.battle, params: params(), match, admitted: oa }), new MemoryStore())), ['refused', 'chain', 'battle account owner']);
  o.model.setRow(o.battle, { owner: '11111111111111111111111111111111' as Address, data: new Uint8Array(0) });
  const sys = await single(o, oa, ['keeper'], createSpec({ battle: o.battle, params: params(), match, admitted: oa }), new MemoryStore());
  assert.ok(sys.packets.sent === 1, JSON.stringify(sys.refusal));
  // A bound: a create that never lands stops 'stopped' with in_flight at the deadline.
  const b = await world();
  const ba = await b.configured();
  b.model.battleExists = false;
  b.model.dropOp = 'create';
  const t0 = b.model.ms;
  const bounded = await single(b, ba, ['keeper'], createSpec({ battle: b.battle, params: params(), match, admitted: ba }), new MemoryStore(), { deadlineAt: b.model.ms + 2_000 });
  assert.deepEqual([bounded.outcome, bounded.in_flight], ['stopped', true]);
  assert.ok(b.model.ms - t0 < 5_000, `${b.model.ms - t0} ms`);
});

test('single_refuses_a_state_of_another_binding', async () => {
  const w = await world();
  const admitted = await w.configured();
  const spec = cancelSpec({ admitted, battle: w.battle, payer: w.who.keeper, reason: 1 });
  const wallet = await walletFromKeyBytes(w.bytes.keeper);
  const base = { role: 'cancel' as const, program: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, genesis: MODEL_GENESIS, battle: w.battle, signer: wallet.address, journal_sha256: null, births_sha256: null };
  for (const change of [{ role: 'fee' as const }, { role: 'player' as const }, { battle: key(9) }, { signer: key(9) }, { genesis: key(9) }, { program: key(9) }, { journal_sha256: '0'.repeat(64) }]) {
    const state = await RunnerState.open(new MemoryStore(), { ...base, ...change });
    await assert.rejects(runSingle({ chain: w.model.port(), wallet, state, admitted, reviewFingerprint: 'ab'.repeat(32) }, spec,
      { cuPrice: 0n, sleep: ms => w.model.sleep(ms), clockMs: () => w.model.ms, deadlineAt: w.model.ms + 1000 }),
    (e: unknown) => e instanceof RunnerRefusal && e.category === 'state', JSON.stringify(change));
  }
  assert.equal(w.model.sends.length, 0);
});

test('single_set_config_never_says_done_while_another_target_can_still_land', async () => {
  // Review 4c-1 #1 (important): set_config has no compare-and-swap, so an earlier attempt with
  // another target that can still land would undo a Config that equals this run's target. Such a
  // rerun is refused 'state' (exit 1), never 'already'.
  const w = await world();
  const start = await w.configured();
  const target = (keeper: Address) => setConfigSpec({ admitted: start, payer: w.who.admin, target: { admin: w.who.admin, keeper }, deployment: null });
  w.model.dropOp = 'setcfg';
  const store = new MemoryStore();
  const typo = await single(w, start, ['admin'], await target(w.who.keeper2), store, { deadlineAt: w.model.ms + 3_000 });
  assert.deepEqual([typo.outcome, typo.in_flight], ['stopped', true]);
  const sends = w.model.sends.length;
  const back = await single(w, start, ['admin'], await target(w.who.keeper), store);
  assert.deepEqual([...brief(back), exitCode('set-config', back)], ['refused', 'state', 'another set-config in flight with other arguments', 1]);
  assert.equal(w.model.sends.length, sends, 'nothing sent');
  // Once that packet can no longer land (its blockhash expired and no status: proven gone), the
  // same rerun says 'already'.
  await w.model.sleep(90_000);
  assert.equal((await single(w, start, ['admin'], await target(w.who.keeper), store)).outcome, 'already');
  // The race: the earlier packet lands between this run's read (which shows the target) and its
  // final reconcile. Still refused: it was live at the read.
  const x = await world();
  const xs = await x.configured();
  // Sent once, before the 2 s resend: it lands 20 slots (8 s) later.
  x.model.delayOp = { op: 'setcfg', slots: 20n };
  const xstore = new MemoryStore();
  const first = await single(x, xs, ['admin'], await setConfigSpec({ admitted: xs, payer: x.who.admin, target: { admin: x.who.admin, keeper: x.who.keeper2 }, deployment: null }), xstore, { deadlineAt: x.model.ms + 1_500 });
  assert.deepEqual([first.outcome, first.in_flight], ['stopped', true]);
  const p = x.model.port();
  const slowRead: BattleChainPort = { ...p, readWithClock: async (a, m, l) => { const r = await p.readWithClock(a, m, l); await x.model.sleep(10_000); return r; } };
  const racing = await single(x, xs, ['admin'], await setConfigSpec({ admitted: xs, payer: x.who.admin, target: { admin: x.who.admin, keeper: x.who.keeper }, deployment: null }), xstore, {}, slowRead);
  assert.deepEqual(brief(racing), ['refused', 'state', 'another set-config in flight with other arguments']);
  assert.equal(x.model.config!.keeper, x.who.keeper2, 'the earlier packet did land');
});

test('single_ours_never_counts_an_expired_attempt', async () => {
  // Review 4c-1 #3: this run's timeout cancel was dropped and proven gone; then the keeper cancels.
  // The battle is cancelled, but not by this run: 'already'.
  const w = await world();
  const admitted = await w.configured();
  w.model.battle = { ...w.model.battle, joinDeadline: readNow(w.model) - BigInt(START_TIMEOUT_SECS) - 100n };
  w.model.dropOp = 'cancel';
  const progress = (e: { event: string }) => {
    if (e.event !== 'expired' || w.model.battle.state === BATTLE_STATE.cancelled) return;
    w.model.battle = { ...w.model.battle, state: BATTLE_STATE.cancelled, cancelReason: 1 };
    w.model.touch();
  };
  const r = await single(w, admitted, ['other'], cancelSpec({ admitted, battle: w.battle, payer: w.who.other, reason: 4 }), new MemoryStore(), { progress });
  assert.deepEqual([r.outcome, r.cancel_reason, r.packets.sent, r.packets.expired], ['already', 1, 1, 1]);
});

test('single_cancel_reads_the_config_keeper_each_time', async () => {
  // Review 4c-1 #4: the keeper rotated after admission: the old keeper's match-reason cancel is
  // refused 'not the keeper' at once (it would simulate CannotCancel until 'stalled').
  const w = await world();
  const admitted = await w.configured();
  await w.model.setConfig({ admin: w.who.admin, keeper: w.who.keeper2, treasury: w.treasury, mint: MINT, bump: w.model.configBump });
  const r = await single(w, admitted, ['keeper'], cancelSpec({ admitted, battle: w.battle, payer: w.who.keeper, reason: 1 }), new MemoryStore());
  assert.deepEqual([...brief(r), w.model.sends.length], ['refused', 'chain', 'not the keeper', 0]);
  // The new keeper, admitted afresh, cancels.
  const now = w.chain({ admin: w.who.admin, keeper: w.who.keeper2, treasury: w.treasury });
  const k2 = await single(w, now, ['keeper2'], cancelSpec({ admitted: now, battle: w.battle, payer: w.who.keeper2, reason: 2 }), new MemoryStore());
  assert.deepEqual([k2.outcome, k2.cancel_reason], ['cancelled', 2]);
});

test('single_reconcile_throttle_bounds_status_lookups', async () => {
  // The devnet throttle (DEVNET_RECONCILE_EVERY_MS): an attempt in flight is reconciled at most
  // every 3 s of the run's clock, not every loop.
  const lookups = async (every: number | undefined) => {
    const w = await world();
    const start = await w.configured();
    w.model.dropOp = 'setcfg';
    const p = w.model.port();
    let n = 0;
    const counted: BattleChainPort = { ...p, operations: Object.freeze({ ...p.operations, getSignatureStatus: (sig: string, o: never) => { n += 1; return p.operations.getSignatureStatus(sig, o); } }) };
    await single(w, start, ['admin'], await setConfigSpec({ admitted: start, payer: w.who.admin, target: { admin: w.who.admin, keeper: w.who.keeper2 }, deployment: null }),
      new MemoryStore(), { deadlineAt: w.model.ms + 30_000, ...(every !== undefined ? { reconcileEveryMs: every } : {}) }, counted);
    return n;
  };
  const [throttled, every] = [await lookups(3_000), await lookups(undefined)];
  assert.ok(throttled <= 30_000 / 3_000 + 2, `throttled: ${throttled}`);
  assert.ok(every > 30, `unthrottled: ${every}`);
});
