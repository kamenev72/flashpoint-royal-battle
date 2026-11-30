import assert from 'node:assert/strict';
import { generateKeyPairSync } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { getAddressDecoder, type Address } from '@solana/kit';
import {
  BATTLE_STATE, findBattlePda, findVaultPda, FLASHPOINT_BATTLE_ERROR__JOIN_CLOSED, FLASHPOINT_BATTLE_ERROR__NOT_LIVE, FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED,
  FLASHPOINT_BATTLE_PROGRAM_ADDRESS, getBattleDecoder, ROUND_STATUS, type AdmittedBattleChain,
} from '../src/battle/chain/index.js';
import {
  PLAYER_TIMEOUT_MS, RpcFailure, runPlayer, RunnerRefusal, RunnerState, walletFromKeyBytes, type PlayerCommand, type ProgressEvent, type StateBinding, type StateStore,
} from '../src/battle/chain/runner/index.js';
import { repoRoot } from '../tools/codegen.mjs';
import { Crash, MODEL_GENESIS, ModelChain } from './battle-chain-model.js';

const key = (n: number) => getAddressDecoder().decode(new Uint8Array(32).fill(n)) as Address;
const golden = getBattleDecoder().decode(Uint8Array.from(Buffer.from(JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8')).battle.hex, 'hex')));
const KICKOFF = 1_800_000_000n;
const MINT = key(4);
const ENTRY = 1_000_000n;
const FUNDS = 10n * ENTRY;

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

/** One player with FUNDS in its token account of the battle mint, on a battle taking entries
 * (deadline far ahead, so a run's virtual time never closes it). */
async function setup(o: { finalizedLag?: bigint } = {}) {
  const wallet = await walletFromKeyBytes(keyBytes());
  const [battle] = await findBattlePda(7n);
  const [vault] = await findVaultPda({ battle });
  const model = new ModelChain({ battle, kickoffUnix: KICKOFF, matchId: new Uint8Array(32), windowSecs: 30n, deltaSecs: 5n, golden, finalizedLag: o.finalizedLag ?? 4n, players: 0 });
  model.battle = { ...model.battle, mint: MINT, vault, entryAmount: ENTRY, prize: 3n * ENTRY, joinDeadline: KICKOFF + 100_000n, tickets: 0, alive: 0 };
  const keys = await model.addPlayer(wallet.address, FUNDS);
  const admitted: AdmittedBattleChain = Object.freeze({
    programAddress: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, configAddress: key(2), mintAddress: MINT, admin: key(3),
    keeper: key(1), treasury: key(5), genesisHash: MODEL_GENESIS,
  });
  const binding: StateBinding = { role: 'player', program: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, genesis: MODEL_GENESIS, battle, signer: wallet.address, journal_sha256: null, births_sha256: null };
  return { wallet, battle, model, admitted, binding, keys, store: new MemoryStore() };
}
type Setup = Awaited<ReturnType<typeof setup>>;
async function play(s: Setup, command: PlayerCommand, extra: object = {}) {
  const state = await RunnerState.open(s.store, s.binding);
  return runPlayer(
    { chain: s.model.port(), wallet: s.wallet, state, battle: s.battle, admitted: s.admitted, reviewFingerprint: 'ab'.repeat(32) },
    command, { cuPrice: 0n, sleep: ms => s.model.sleep(ms), clockMs: () => s.model.ms, ...extra });
}
const funds = (s: Setup) => s.model.tokens.get(s.keys.token)!.amount;
const tickets = (s: Setup) => s.model.entries.get(s.keys.entry)?.tickets ?? null;

test('player_join_and_top_up_reach_their_targets_and_say_already_after', async () => {
  const s = await setup();
  const j = await play(s, { op: 'join', tickets: 2 });
  assert.deepEqual([j.outcome, j.tickets, j.packets.sent], ['joined', 2, 1]);
  const again = await play(s, { op: 'join', tickets: 2 });
  assert.deepEqual([again.outcome, again.tickets, again.packets.sent], ['already', 2, 0]);
  const t = await play(s, { op: 'top-up', to: 5 });
  assert.deepEqual([t.outcome, t.tickets], ['confirmed', 5]);
  // The target is reached: the same or a lower target buys nothing.
  for (const to of [5, 3]) {
    const r = await play(s, { op: 'top-up', to });
    assert.deepEqual([r.outcome, r.tickets, r.packets.sent], ['already', 5, 0], String(to));
  }
  assert.equal(funds(s), FUNDS - 5n * ENTRY);
  assert.deepEqual(s.model.applied, ['join', 'topup']);
  // No entry: a top-up, pick or claim is refused without signing anything.
  const t2 = await setup();
  const r = await play(t2, { op: 'top-up', to: 2 });
  assert.deepEqual([r.outcome, r.refusal?.category, r.refusal?.detail, r.signatures.length], ['refused', 'chain', 'no entry', 0]);
});

test('player_top_up_buys_to_the_target_once_across_any_crash_a_kill_and_a_lost_response', async () => {
  const joined = async () => {
    const s = await setup();
    assert.equal((await play(s, { op: 'join', tickets: 1 })).outcome, 'joined');
    return s;
  };
  const clean = await joined();
  const before = clean.store.saves;
  assert.equal((await play(clean, { op: 'top-up', to: 4 })).outcome, 'confirmed');
  const writes = clean.store.saves - before;
  assert.ok(writes >= 4, String(writes));
  for (let i = 1; i <= writes; i++) {
    for (const b of [true, false]) {
      const s = await joined();
      s.store.crashAt = s.store.saves + i; s.store.before = b;
      await assert.rejects(play(s, { op: 'top-up', to: 4 }), Crash, `crash ${b ? 'before' : 'after'} write ${i}`);
      s.store.crashAt = 0;
      const r = await play(s, { op: 'top-up', to: 4 });
      assert.ok(r.outcome === 'confirmed' || r.outcome === 'already', `${i} ${b}: ${r.outcome}`);
      assert.deepEqual([tickets(s), funds(s)], [4, FUNDS - 4n * ENTRY], `crash ${b ? 'before' : 'after'} write ${i}`);
    }
  }
  // Killed right after the send: the next durable write never happens. The packet is resent, not
  // rebuilt, so the three tickets are bought once.
  const k = await joined();
  k.model.afterSend = () => { k.model.afterSend = null; k.store.crashAt = k.store.saves + 1; k.store.before = true; };
  await assert.rejects(play(k, { op: 'top-up', to: 4 }), Crash);
  k.store.crashAt = 0;
  const rk = await play(k, { op: 'top-up', to: 4 });
  assert.deepEqual([rk.tickets, funds(k), k.model.applied.filter(o => o === 'topup').length], [4, FUNDS - 4n * ENTRY, 1]);
  // A lost response: the top-up landed; the run sees it and buys nothing more.
  const l = await joined();
  l.model.loseResponseNext = 1;
  const rl = await play(l, { op: 'top-up', to: 4 });
  assert.deepEqual([rl.outcome, rl.tickets, funds(l)], ['confirmed', 4, FUNDS - 4n * ENTRY]);
});

test('player_top_up_waits_for_a_top_up_to_another_target_in_flight', async () => {
  // The top-up to 3 is dropped and the run gives up (stopped, in flight). A top-up to 5 waits until
  // that packet is proven gone, then buys 4: never 2 + 4.
  const s = await setup();
  assert.equal((await play(s, { op: 'join', tickets: 1 })).outcome, 'joined');
  s.model.dropOp = 'topup';
  const r1 = await play(s, { op: 'top-up', to: 3 }, { timeoutMs: 5_000 });
  assert.equal(r1.outcome, 'stopped');
  const events: ProgressEvent[] = [];
  const r2 = await play(s, { op: 'top-up', to: 5 }, { progress: (e: ProgressEvent) => events.push(e) });
  assert.deepEqual([r2.outcome, r2.tickets, funds(s)], ['confirmed', 5, FUNDS - 5n * ENTRY]);
  assert.ok(events.some(e => e.event === 'waiting' && e.reason === 'another top-up in flight'));
  assert.ok(events.some(e => e.event === 'expired' && e.op === 'topup-3'));
  // The other way, by the money: the top-up to 3 is killed right after its send, and its packet lands
  // only after the top-up to 5 (started at the same instant) first reads the entry. Waiting for it
  // gives 5 tickets; not waiting would buy 4 on top of it: 1 + 2 + 4 = 7.
  const t = await setup();
  assert.equal((await play(t, { op: 'join', tickets: 1 })).outcome, 'joined');
  t.model.afterSend = () => { t.model.afterSend = null; t.store.crashAt = t.store.saves + 1; t.store.before = true; };
  await assert.rejects(play(t, { op: 'top-up', to: 3 }), Crash);
  t.store.crashAt = 0;
  const q2 = await play(t, { op: 'top-up', to: 5 });
  assert.deepEqual([q2.outcome, tickets(t), funds(t)], ['confirmed', 5, FUNDS - 5n * ENTRY]);
  assert.equal(t.model.applied.filter(o => o === 'topup').length, 2);
  // The earlier top-up lands only 10 slots (4 s) after its send, so the later one reads the entry
  // several times before it does: it must keep waiting, not wait once and buy (1 + 2 + 4 = 7).
  const u = await setup();
  assert.equal((await play(u, { op: 'join', tickets: 1 })).outcome, 'joined');
  u.model.delayOp = { op: 'topup', slots: 10n };
  u.model.afterSend = () => { u.model.afterSend = null; u.store.crashAt = u.store.saves + 1; u.store.before = true; };
  await assert.rejects(play(u, { op: 'top-up', to: 3 }), Crash);
  u.store.crashAt = 0;
  const waits: ProgressEvent[] = [];
  const q3 = await play(u, { op: 'top-up', to: 5 }, { progress: (e: ProgressEvent) => waits.push(e) });
  assert.deepEqual([q3.outcome, tickets(u), funds(u)], ['confirmed', 5, FUNDS - 5n * ENTRY]);
  assert.ok(waits.filter(e => e.reason === 'another top-up in flight').length >= 2);
});

test('player_wall_bound_reaches_the_read_retries', async () => {
  // A node that answers nothing: a player run bounded to 3 s ends 'stopped', not after 300 retries.
  const s = await setup();
  const port = s.model.port();
  const dead = { ...port, readWithClock: async () => { throw new RpcFailure('model: read down'); } };
  const state = await RunnerState.open(s.store, s.binding);
  const t0 = s.model.ms;
  const r = await runPlayer({ chain: dead, wallet: s.wallet, state, battle: s.battle, admitted: s.admitted, reviewFingerprint: 'ab'.repeat(32) },
    { op: 'join', tickets: 1 }, { cuPrice: 0n, sleep: ms => s.model.sleep(ms), clockMs: () => s.model.ms, timeoutMs: 3_000 });
  assert.deepEqual([r.outcome, r.refusal], ['stopped', null]);
  assert.ok(s.model.ms - t0 < 10_000, String(s.model.ms - t0));
});

test('player_top_up_reads_past_an_earlier_landed_top_up_behind_lagging_nodes', async () => {
  // The top-up to 4 lands, but its run is killed before it saves that. Behind head and read nodes
  // 50 slots back (the finalized slot they report is before that landing too), the top-up to 6 first
  // sees the landed top-up, which raises its read floor to that slot: it reads 4 tickets and buys 2,
  // never 1 + 3 + 5.
  const s = await setup();
  assert.equal((await play(s, { op: 'join', tickets: 1 })).outcome, 'joined');
  s.model.afterSend = () => { s.model.afterSend = null; s.store.crashAt = s.store.saves + 1; s.store.before = true; };
  await assert.rejects(play(s, { op: 'top-up', to: 4 }), Crash);
  s.store.crashAt = 0;
  await s.model.sleep(2_000);
  assert.equal(tickets(s), 4, 'the top-up to 4 landed');
  s.model.lag = { head: 50, read: 50, blockhash: 0, simulate: 0 };
  const r = await play(s, { op: 'top-up', to: 6 });
  assert.deepEqual([r.outcome, tickets(s), funds(s)], ['confirmed', 6, FUNDS - 6n * ENTRY]);
});

test('player_waits_for_a_battle_a_node_has_not_seen_and_has_a_default_bound_above_expiry', async () => {
  const s = await setup();
  s.model.hideBattle = 10;
  const events: ProgressEvent[] = [];
  const j = await play(s, { op: 'join', tickets: 1 }, { progress: (e: ProgressEvent) => events.push(e) });
  assert.deepEqual([j.outcome, s.model.hideBattle], ['joined', 0]);
  assert.ok(events.some(e => e.event === 'waiting' && e.reason === 'battle not visible'));
  // The default bound outlasts the blockhash expiry horizon (150 blocks, about 69 s on the model):
  // a join whose packets are all dropped is proven gone and rebuilt within one run.
  assert.ok(PLAYER_TIMEOUT_MS > 100_000);
  const t = await setup();
  t.model.dropOp = 'join';
  const r = await play(t, { op: 'join', tickets: 2 });
  assert.deepEqual([r.outcome, tickets(t)], ['joined', 2]);
  assert.equal(r.signatures.filter(x => x.expired).length, 1);
});

test('player_refuses_a_join_or_pick_with_other_arguments_while_the_earlier_can_land', async () => {
  // join --tickets 10 is killed after its send; join --tickets 1 right after must neither resend the
  // 10-ticket bytes as its own nor sign another join. The later run again with the same arguments
  // sees it land.
  const s = await setup();
  s.model.afterSend = () => { s.model.afterSend = null; s.store.crashAt = s.store.saves + 1; s.store.before = true; };
  await assert.rejects(play(s, { op: 'join', tickets: 3 }), Crash);
  s.store.crashAt = 0;
  const sends = s.model.sends.length;
  const other = await play(s, { op: 'join', tickets: 1 }, { timeoutMs: 1 });
  assert.deepEqual([other.outcome, other.refusal?.category, other.refusal?.detail], ['refused', 'state', 'another join in flight with other tickets']);
  assert.equal(s.model.sends.length, sends, 'nothing sent under the other command');
  const same = await play(s, { op: 'join', tickets: 3 });
  assert.deepEqual([same.outcome, tickets(s), funds(s)], ['joined', 3, FUNDS - 3n * ENTRY]);
  // A pick of another outcome while the first can land.
  const now = s.model.unix;
  const rounds = s.model.battle.rounds.map((x, i) => i === 0 ? { ...x, status: ROUND_STATUS.open, outcomes: 3, openTs: now, windowEnd: now + 30n } : x);
  s.model.battle = { ...s.model.battle, state: BATTLE_STATE.live, phase: 1, roundsLen: 1, openCount: 1, rounds };
  s.model.afterSend = () => { s.model.afterSend = null; s.store.crashAt = s.store.saves + 1; s.store.before = true; };
  await assert.rejects(play(s, { op: 'pick', round: 0, outcome: 2 }), Crash);
  s.store.crashAt = 0;
  const p = await play(s, { op: 'pick', round: 0, outcome: 3 }, { timeoutMs: 1 });
  assert.deepEqual([p.outcome, p.refusal?.detail], ['refused', 'another pick in flight with another outcome']);
  // Once the earlier attempt can no longer land (its blockhash is past the finalized height), the
  // other command goes on: the dropped 3-ticket join is proven gone and a 1-ticket join is built.
  const t = await setup();
  t.model.dropOp = 'join';
  assert.equal((await play(t, { op: 'join', tickets: 3 }, { timeoutMs: 5_000 })).outcome, 'stopped');
  await t.model.sleep(90_000);
  const one = await play(t, { op: 'join', tickets: 1 });
  assert.deepEqual([one.outcome, tickets(t), funds(t), one.signatures.filter(x => x.expired).length], ['joined', 1, FUNDS - ENTRY, 1]);
  // A join that landed with other tickets is 'already' (with the tickets it holds), not 'joined'.
  const u = await setup();
  u.model.afterSend = () => { u.model.afterSend = null; u.store.crashAt = u.store.saves + 1; u.store.before = true; };
  await assert.rejects(play(u, { op: 'join', tickets: 3 }), Crash);
  u.store.crashAt = 0;
  await u.model.sleep(1_000);
  const other1 = await play(u, { op: 'join', tickets: 1 });
  assert.deepEqual([other1.outcome, other1.tickets, u.model.sends.length], ['already', 3, 1]);
});

test('player_reports_joined_for_its_own_send_even_when_no_status_node_has_history', async () => {
  // The join this run sent lands, but no status node keeps the history: the entry shows it done,
  // and the run says 'joined' (it sent it), not 'already'.
  const s = await setup();
  s.model.afterSend = () => { s.model.forgetStatus = true; };
  const j = await play(s, { op: 'join', tickets: 2 });
  assert.deepEqual([j.outcome, j.tickets], ['joined', 2]);
  // A battle no node ever shows is refused after a bounded wait, with nothing sent.
  const t = await setup();
  t.model.hideBattle = Number.MAX_SAFE_INTEGER;
  const start = t.model.ms;
  const r = await play(t, { op: 'join', tickets: 1 });
  assert.deepEqual([r.outcome, r.refusal?.category, r.refusal?.detail, t.model.sends.length], ['refused', 'chain', 'battle account', 0]);
  assert.ok(t.model.ms - start < 60_000, String(t.model.ms - start));
});

test('player_pick_claim_and_refund_once_then_already', async () => {
  const s = await setup();
  assert.equal((await play(s, { op: 'join', tickets: 2 })).outcome, 'joined');
  // A live battle with round 0 open for 30 s.
  const now = s.model.unix;
  const rounds = s.model.battle.rounds.map((r, i) => i === 0 ? { ...r, status: ROUND_STATUS.open, outcomes: 3, openTs: now, windowEnd: now + 30n } : r);
  s.model.battle = { ...s.model.battle, state: BATTLE_STATE.live, phase: 1, roundsLen: 1, openCount: 1, rounds };
  const p = await play(s, { op: 'pick', round: 0, outcome: 2 });
  assert.deepEqual([p.outcome, s.model.entries.get(s.keys.entry)!.picks[0]], ['confirmed', 2]);
  assert.equal((await play(s, { op: 'pick', round: 0, outcome: 2 })).outcome, 'already');
  const other = await play(s, { op: 'pick', round: 0, outcome: 1 });
  assert.deepEqual([other.outcome, other.refusal?.detail], ['refused', 'picked another outcome']);
  // Claim before final is refused; once final, the prize per ticket is paid once.
  assert.equal((await play(s, { op: 'claim' })).refusal?.detail, 'not final');
  s.model.battle = { ...s.model.battle, state: BATTLE_STATE.final };
  const c = await play(s, { op: 'claim' });
  assert.equal(c.outcome, 'confirmed');
  assert.equal(funds(s), FUNDS - 2n * ENTRY + 2n * 3n * ENTRY);
  assert.equal((await play(s, { op: 'claim' })).outcome, 'already');
  assert.equal(funds(s), FUNDS - 2n * ENTRY + 2n * 3n * ENTRY);
  // A cancelled battle refunds the entries once.
  const t = await setup();
  assert.equal((await play(t, { op: 'join', tickets: 3 })).outcome, 'joined');
  assert.equal((await play(t, { op: 'refund' })).refusal?.detail, 'not cancelled');
  t.model.battle = { ...t.model.battle, state: BATTLE_STATE.cancelled, cancelReason: 3 };
  assert.equal((await play(t, { op: 'refund' })).outcome, 'confirmed');
  assert.equal((await play(t, { op: 'refund' })).outcome, 'already');
  assert.equal(funds(t), FUNDS);
  assert.deepEqual(t.model.applied, ['join', 'refund']);
});

test('player_program_refusal_signs_nothing', async () => {
  // A pick after the window closed, and a join after the deadline: simulation refuses, nothing is
  // signed or sent, and the report carries the program's code.
  const s = await setup();
  assert.equal((await play(s, { op: 'join', tickets: 1 })).outcome, 'joined');
  const now = s.model.unix;
  const rounds = s.model.battle.rounds.map((r, i) => i === 0 ? { ...r, status: ROUND_STATUS.open, outcomes: 2, openTs: now - 40n, windowEnd: now - 10n } : r);
  s.model.battle = { ...s.model.battle, state: BATTLE_STATE.live, phase: 1, roundsLen: 1, openCount: 1, rounds };
  const sends = s.model.sends.length, records = JSON.parse(s.store.text!).records.length;
  const p = await play(s, { op: 'pick', round: 0, outcome: 1 });
  assert.deepEqual([p.outcome, p.refusal?.category, p.code], ['refused', 'program-refused', FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED]);
  assert.deepEqual([s.model.sends.length, JSON.parse(s.store.text!).records.length], [sends, records]);
  const t = await setup();
  t.model.battle = { ...t.model.battle, joinDeadline: t.model.unix - 1n };
  const j = await play(t, { op: 'join', tickets: 1 });
  assert.deepEqual([j.outcome, j.code, j.signatures.length, t.model.sends.length], ['refused', FLASHPOINT_BATTLE_ERROR__JOIN_CLOSED, 0, 0]);
  // The state of another signer or of the keeper is refused before any read.
  const k = await setup();
  await assert.rejects(runPlayer(
    { chain: k.model.port(), wallet: k.wallet, state: await RunnerState.open(new MemoryStore(), { ...k.binding, role: 'keeper' }), battle: k.battle, admitted: k.admitted, reviewFingerprint: 'ab'.repeat(32) },
    { op: 'join', tickets: 1 }, { cuPrice: 0n, sleep: ms => k.model.sleep(ms), clockMs: () => k.model.ms }),
    (e: unknown) => e instanceof RunnerRefusal && e.category === 'state');
  assert.equal(k.model.sends.length, 0);
});

test('player_says_already_when_its_own_join_failed_and_another_client_joined', async () => {
  // Review 4a #7: this run's join fails on chain, seen at confirmed (an error status before
  // finalized, so the record is not 'failed' yet), and another client of the same wallet joins:
  // the entry is not this run's work, so 'already', not 'joined'.
  const s = await setup({ finalizedLag: 32n });
  s.model.chainFail = { op: 'join', times: 1 };
  s.model.onLand = (op, err) => {
    if (op !== 'join' || err === null || s.model.entries.has(s.keys.entry)) return;
    s.model.entries.set(s.keys.entry, {
      discriminator: new Uint8Array(8), battle: s.battle, player: s.wallet.address, lives: 1, cursor: 0, claimed: false, refunded: false,
      bump: 255, picks: new Uint8Array(24), tickets: 1,
    } as never);
  };
  const r = await play(s, { op: 'join', tickets: 1 });
  assert.deepEqual([r.outcome, r.packets.sent, r.tickets], ['already', 1, 1]);
  const rec = JSON.parse(s.store.text!).records[0];
  assert.deepEqual([rec.state === 'failed', rec.status?.error === null], [false, false], 'an error status, not yet failed');
});

test('player_ours_never_counts_an_expired_attempt', async () => {
  // Review 4c-1 #3: this run's join was dropped and proven gone, and another client of the same
  // wallet joined meanwhile: the entry is not this run's work, so 'already', not 'joined'.
  const s = await setup();
  s.model.dropOp = 'join';
  const progress = (e: ProgressEvent) => {
    if (e.event !== 'expired' || s.model.entries.has(s.keys.entry)) return;
    s.model.entries.set(s.keys.entry, {
      discriminator: new Uint8Array(8), battle: s.battle, player: s.wallet.address, lives: 1, cursor: 0, claimed: false, refunded: false,
      bump: 255, picks: new Uint8Array(24), tickets: 1,
    } as never);
    s.model.touch();
    // The rebuilt join then meets a node without its blockhash (a wait), and the next read sees the entry.
    s.model.simFail = { error: 'BlockhashNotFound', times: 10 };
  };
  const r = await play(s, { op: 'join', tickets: 1 }, { progress });
  assert.deepEqual([r.outcome, r.packets.sent, r.packets.expired, r.tickets], ['already', 1, 1, 1]);
});

test('player_reconcile_throttle_bounds_status_lookups', async () => {
  // The devnet throttle reaches runPlayer: an attempt in flight is reconciled at most every 3 s.
  const lookups = async (every: number | undefined) => {
    const s = await setup();
    s.model.dropOp = 'join';
    const p = s.model.port();
    let n = 0;
    const counted = { ...p, operations: Object.freeze({ ...p.operations, getSignatureStatus: (sig: string, o: never) => { n += 1; return p.operations.getSignatureStatus(sig, o); } }) };
    const state = await RunnerState.open(s.store, s.binding);
    await runPlayer({ chain: counted, wallet: s.wallet, state, battle: s.battle, admitted: s.admitted, reviewFingerprint: 'ab'.repeat(32) }, { op: 'join', tickets: 1 },
      { cuPrice: 0n, sleep: ms => s.model.sleep(ms), clockMs: () => s.model.ms, timeoutMs: 30_000, ...(every !== undefined ? { reconcileEveryMs: every } : {}) });
    return n;
  };
  const [throttled, every] = [await lookups(3_000), await lookups(undefined)];
  assert.ok(throttled <= 30_000 / 3_000 + 2, `throttled: ${throttled}`);
  assert.ok(every > 30, `unthrottled: ${every}`);
});

test('player_pick_started_before_its_round_opens_waits_and_lands_in_its_window', async () => {
  // Review 4c-2 #1: a pick of a round not open yet on a live battle waits (bounded, stop-aware),
  // and is sent only once the round is open: never before, never refused for the timing alone.
  const s = await setup();
  assert.equal((await play(s, { op: 'join', tickets: 1 })).outcome, 'joined');
  s.model.battle = { ...s.model.battle, state: BATTLE_STATE.live, phase: 1, roundsLen: 0, openCount: 0 };
  s.model.touch();
  const sendsBefore = s.model.sends.length;
  let waits = 0, sendsAtOpen = -1, openTs = 0n, windowEnd = 0n;
  const events: ProgressEvent[] = [];
  const progress = (e: ProgressEvent) => {
    events.push(e);
    if (e.event !== 'waiting' || e.reason !== 'round not open' || ++waits !== 5) return;
    // The keeper opens round 0 now (30 s window).
    sendsAtOpen = s.model.sends.length;
    openTs = s.model.unix; windowEnd = openTs + 30n;
    const rounds = s.model.battle.rounds.map((r, i) => i === 0 ? { ...r, status: ROUND_STATUS.open, outcomes: 3, openTs, windowEnd } : r);
    s.model.battle = { ...s.model.battle, roundsLen: 1, openCount: 1, rounds };
    s.model.touch();
  };
  const p = await play(s, { op: 'pick', round: 0, outcome: 3 }, { progress });
  assert.deepEqual([p.outcome, p.refusal, s.model.entries.get(s.keys.entry)!.picks[0]], ['confirmed', null, 3]);
  assert.equal(sendsAtOpen, sendsBefore, 'nothing sent before the round opened');
  assert.deepEqual([p.packets.sent, p.packets.sim_refused, p.packets.failed], [1, 0, 0]);
  assert.ok(!events.some(e => e.event === 'refused'));
  assert.ok(s.model.unix < windowEnd, 'landed inside the window');
  // A round that never opens: the pick stops at its wall bound, nothing sent.
  const t = await setup();
  assert.equal((await play(t, { op: 'join', tickets: 1 })).outcome, 'joined');
  t.model.battle = { ...t.model.battle, state: BATTLE_STATE.live, phase: 1, roundsLen: 0, openCount: 0 };
  t.model.touch();
  const n = t.model.sends.length;
  const stop = await play(t, { op: 'pick', round: 0, outcome: 1 }, { timeoutMs: 10_000 });
  assert.deepEqual([stop.outcome, t.model.sends.length], ['stopped', n]);
  // A round whose window already closed is refused as before (the program's WindowClosed: no wait).
  const now = t.model.unix;
  const closed = t.model.battle.rounds.map((r, i) => i === 0 ? { ...r, status: ROUND_STATUS.open, outcomes: 3, openTs: now - 40n, windowEnd: now - 10n } : r);
  t.model.battle = { ...t.model.battle, roundsLen: 1, openCount: 1, rounds: closed };
  t.model.touch();
  const late = await play(t, { op: 'pick', round: 0, outcome: 1 });
  assert.deepEqual([late.outcome, late.refusal?.category, late.code], ['refused', 'program-refused', FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED]);
});

test('player_pick_started_while_the_battle_is_joining_waits_for_the_start_and_the_open', async () => {
  // Review 4c-3 #2: a pick of a battle still joining (the keeper's start not landed yet) waits too,
  // signing and persisting nothing, until the battle is live and the round open; then it lands.
  const s = await setup();
  assert.equal((await play(s, { op: 'join', tickets: 1 })).outcome, 'joined');
  assert.equal(s.model.battle.state, BATTLE_STATE.joining);
  const sendsBefore = s.model.sends.length, recordsBefore = JSON.parse(s.store.text!).records.length;
  let waits = 0, sendsAtOpen = -1, recordsAtOpen = -1;
  const events: ProgressEvent[] = [];
  const progress = (e: ProgressEvent) => {
    events.push(e);
    if (e.event !== 'waiting' || e.reason !== 'round not open') return;
    waits += 1;
    if (waits === 5) {
      // The keeper's start lands: live, no round yet.
      s.model.battle = { ...s.model.battle, state: BATTLE_STATE.live, phase: 1, startedAt: s.model.unix, roundsLen: 0, openCount: 0 };
      s.model.touch();
    }
    if (waits === 10) {
      sendsAtOpen = s.model.sends.length;
      recordsAtOpen = JSON.parse(s.store.text!).records.length;
      const now = s.model.unix;
      const rounds = s.model.battle.rounds.map((r, i) => i === 0 ? { ...r, status: ROUND_STATUS.open, outcomes: 3, openTs: now, windowEnd: now + 30n } : r);
      s.model.battle = { ...s.model.battle, roundsLen: 1, openCount: 1, rounds };
      s.model.touch();
    }
  };
  const p = await play(s, { op: 'pick', round: 0, outcome: 2 }, { progress });
  assert.deepEqual([p.outcome, p.refusal, s.model.entries.get(s.keys.entry)!.picks[0]], ['confirmed', null, 2]);
  assert.deepEqual([sendsAtOpen, recordsAtOpen], [sendsBefore, recordsBefore], 'nothing sent or persisted while waiting');
  assert.ok(waits >= 10 && !events.some(e => e.event === 'refused'));
  assert.deepEqual([p.packets.sent, p.packets.sim_refused], [1, 0]);
});

test('player_reports_whether_an_attempt_can_still_land', async () => {
  // Review 4c-3 #3: every player report says `in_flight`, as the single-shot commands do: a join
  // whose packet never lands, stopped at its bound, is in flight (rerun it); a landed one is not.
  const s = await setup();
  s.model.dropOp = 'join';
  const stopped = await play(s, { op: 'join', tickets: 1 }, { timeoutMs: 5_000 });
  assert.deepEqual([stopped.outcome, stopped.in_flight, stopped.packets.sent], ['stopped', true, 1]);
  const t = await setup();
  const ok = await play(t, { op: 'join', tickets: 1 });
  assert.deepEqual([ok.outcome, ok.in_flight], ['joined', false]);
  const again = await play(t, { op: 'join', tickets: 1 });
  assert.deepEqual([again.outcome, again.in_flight], ['already', false]);
});

test('player_pick_waiting_on_a_battle_that_turns_cancelled_ended_or_final_is_refused_at_once', async () => {
  // Review 4d-1 #6: a pick waits only while the battle is joining or live. A battle cancelled at
  // its start (too few players), or one that ended or is final, while a pick waits for its round:
  // the next read stops the wait, the program refuses at the simulation (NotLive), nothing is
  // signed or sent, and the pick ends long before its wall bound.
  const cases = [
    // Cancelled at the start: still no round, round 0 awaited.
    { state: BATTLE_STATE.cancelled, round: 0, live: false },
    // Ended or final with round 0 opened: round 1 awaited.
    { state: BATTLE_STATE.ended, round: 1, live: true },
    { state: BATTLE_STATE.final, round: 1, live: true },
  ];
  for (const c of cases) {
    const s = await setup();
    assert.equal((await play(s, { op: 'join', tickets: 1 })).outcome, 'joined');
    if (c.live) {
      const now = s.model.unix;
      const rounds = s.model.battle.rounds.map((r, i) => i === 0 ? { ...r, status: ROUND_STATUS.open, outcomes: 3, openTs: now, windowEnd: now + 30n } : r);
      s.model.battle = { ...s.model.battle, state: BATTLE_STATE.live, phase: 1, startedAt: now, roundsLen: 1, openCount: 1, rounds };
      s.model.touch();
    }
    const sendsBefore = s.model.sends.length, recordsBefore = JSON.parse(s.store.text!).records.length;
    let waits = 0, turnedAt = 0;
    const progress = (e: ProgressEvent) => {
      if (e.event !== 'waiting' || e.reason !== 'round not open' || ++waits !== 3) return;
      turnedAt = s.model.ms;
      s.model.battle = { ...s.model.battle, state: c.state, ...(c.state === BATTLE_STATE.cancelled ? { cancelReason: 3 } : {}) };
      s.model.touch();
    };
    const p = await play(s, { op: 'pick', round: c.round, outcome: 1 }, { progress });
    const what = `state ${c.state}`;
    assert.deepEqual([p.outcome, p.refusal?.category, p.code, p.in_flight], ['refused', 'program-refused', FLASHPOINT_BATTLE_ERROR__NOT_LIVE, false], what);
    assert.deepEqual([p.packets.sent, s.model.sends.length, JSON.parse(s.store.text!).records.length], [0, sendsBefore, recordsBefore], `${what}: nothing signed or sent`);
    assert.ok(waits === 3 && s.model.ms - turnedAt < 10_000, `${what}: refused at once, not at the bound (${s.model.ms - turnedAt} ms, ${waits} waits)`);
  }
});
