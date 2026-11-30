import assert from 'node:assert/strict';
import { createPublicKey, generateKeyPairSync, verify } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { getAddressDecoder, getCompiledTransactionMessageDecoder, getTransactionDecoder, type Address } from '@solana/kit';
import {
  findBattlePda, findVaultPda, FLASHPOINT_BATTLE_ERROR__NOT_LIVE, FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED, FLASHPOINT_BATTLE_PROGRAM_ADDRESS,
  getBattleDecoder, MATCH_TIMEOUT_SECS, prepareStartBattle, ROUND_REASON, ROUND_STATUS, type AdmittedBattleChain,
} from '../src/battle/chain/index.js';
import {
  act, attemptArgs, clockUnixTimestamp, codeInText, compareBirths, errorText, keeperRunSucceeded, instructionErrorName, kitBattleChain, loadMatch, newCounters, newSendState, programErrorCode, readChain,
  reviewFingerprintOf, RpcFailure, runKeeper, RunnerRefusal, RunnerState, SYSVAR_CLOCK, TOO_FEW_PLAYERS, transactionErrorName, walletFromKeyBytes,
  type BattleChainPort, type BattleMatch, type ProgressEvent, type StateBinding, type StateStore,
} from '../src/battle/chain/runner/index.js';
import { findBattleProgramDataPda, prepareCancel, prepareInitConfig, prepareSetConfig, prepareWithdrawFee } from '../src/battle/chain/index.js';
import { birthsFile, birthsFileText, journalSha256 } from '../src/battle/journal/index.js';
import { decodeBase64 } from '../src/index.js';
import { repoRoot } from '../tools/codegen.mjs';
import { Crash, MODEL_GENESIS, ModelChain } from './battle-chain-model.js';

const key = (n: number) => getAddressDecoder().decode(new Uint8Array(32).fill(n)) as Address;
const golden = getBattleDecoder().decode(Uint8Array.from(Buffer.from(JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8')).battle.hex, 'hex')));
const KICKOFF = 1_800_000_000n;
const LOCAL = join(repoRoot(), 'tools/battle/journals');
const FP066 = join(repoRoot(), 'clients/ts/src/battle/journal');
/** sha256 of the CLI's fingerprint JSON for battle 7 (computed apart from the runner, 4c). */
const KEEPER_FINGERPRINT = '09cbe3313c1b54565c34fe56a18718f418e2890e6c6a58a85306d06c094ddbb1';
const PLAYER_FINGERPRINT = 'd28050b815307d29341cd040c25fe2eb33bb1b0aa12e99f3c8ec65caf0291658';

/** A fresh Ed25519 key as the 64 bytes of a Solana key file (secret then public half). */
function keyBytes(): Uint8Array {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const priv = privateKey.export({ format: 'der', type: 'pkcs8' }).subarray(-32);
  const pub = publicKey.export({ format: 'der', type: 'spki' }).subarray(-32);
  return Uint8Array.from([...priv, ...pub]);
}

class MemoryStore implements StateStore {
  text: string | null = null;
  saves = 0;
  /** Die at this save: before the write (`before`) or after it. */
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

async function readMatch(dir: string, births: string): Promise<BattleMatch> {
  const birthsText = readFileSync(join(dir, births), 'utf8');
  const id = JSON.parse(birthsText).journal_id as string;
  return loadMatch(readFileSync(join(dir, id + '.json'), 'utf8'), birthsText);
}

type Setup = Awaited<ReturnType<typeof setup>>;
async function setup(match: BattleMatch, o: { players?: number; minPlayers?: number; finalizedLag?: bigint } = {}) {
  const wallet = await walletFromKeyBytes(keyBytes());
  const [battle] = await findBattlePda(7n);
  // A short finalized lag keeps the many runs fast; the blockhash still lives 150 blocks.
  const model = new ModelChain({ battle, kickoffUnix: KICKOFF, matchId: match.binding.matchId, windowSecs: match.binding.windowSecs, deltaSecs: match.binding.deltaSecs, golden, finalizedLag: 4n, ...o });
  const admitted: AdmittedBattleChain = Object.freeze({
    programAddress: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, configAddress: key(2), mintAddress: key(4), admin: key(3),
    keeper: wallet.address as Address, treasury: key(5), genesisHash: MODEL_GENESIS,
  });
  const binding: StateBinding = { role: 'keeper', program: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, genesis: MODEL_GENESIS, battle, signer: wallet.address, journal_sha256: match.journalSha256, births_sha256: match.birthsSha256 };
  model.keeper = wallet.address;
  return { match, wallet, battle, model, admitted, binding };
}
async function run(s: Setup, store: StateStore, extra: object = {}) {
  const state = await RunnerState.open(store, s.binding);
  return runKeeper(
    { match: s.match, chain: s.model.port(), wallet: s.wallet, state, battle: s.battle, admitted: s.admitted, reviewFingerprint: 'ab'.repeat(32) },
    { cuPrice: 0n, sleep: ms => s.model.sleep(ms), clockMs: () => s.model.ms, settleMs: 60_000, ...extra });
}
const opens = (m: BattleMatch) => m.plan.filter(a => a.op === 'open_round').length;

test('round_reason_and_timeout_match_the_program', () => {
  const engine = readFileSync(join(repoRoot(), 'programs/battle/src/engine.rs'), 'utf8');
  for (const [name, n] of [['Counted', 1], ['Void', 2], ['NobodyPicked', 3], ['EveryoneWrong', 4], ['LoneSurvivor', 5]] as const) {
    assert.match(engine, new RegExp(`\\n    ${name} = ${n},`), name);
  }
  assert.deepEqual(ROUND_REASON, { counted: 1, void: 2, nobodyPicked: 3, everyoneWrong: 4, loneSurvivor: 5 });
  const stateRs = readFileSync(join(repoRoot(), 'programs/battle/src/state.rs'), 'utf8');
  assert.match(stateRs, /pub const MATCH_TIMEOUT_SECS: i64 = 7 \* 24 \* 3600;/);
  assert.equal(MATCH_TIMEOUT_SECS, 604_800);
  assert.match(stateRs, new RegExp(`pub const TOO_FEW_PLAYERS: u8 = ${TOO_FEW_PLAYERS};`));
});

test('match_loading_refuses_another_births_file_and_impossible_plans', async () => {
  const journalText = readFileSync(join(LOCAL, 'fp065-localhost.json'), 'utf8');
  const birthsText = readFileSync(join(LOCAL, 'fp065-localhost.births.json'), 'utf8');
  const m = await loadMatch(journalText, birthsText);
  assert.equal(m.plan.length, 17);
  assert.deepEqual(m.closes, [{ seq: 4, at: 62 }]);
  const refused = async (j: string, b: string, category: string) => {
    await assert.rejects(loadMatch(j, b), (e: unknown) => e instanceof RunnerRefusal && e.category === category, category);
  };
  await refused(journalText, birthsText.replace('"winner":1', '"winner":2'), 'births');
  // Other params than the births were derived with: the schedule differs.
  await refused(journalText, birthsText.replace('"flat_s":50', '"flat_s":51'), 'births');
  await refused(journalText, birthsText.replace('"halftime_s":900}', '"halftime_s":900,"extra":1}'), 'births');
  await refused(journalText.replace('"teams"', '"teamz"'), birthsText, 'journal');
  // A births file the journal module would derive, but whose plan outlives the match timeout.
  const parsed = JSON.parse(birthsText);
  const far = birthsFileText(birthsFile(JSON.parse(journalText), await journalSha256(journalText), { ...parsed.params, flat_s: 700_000, halftime_s: 700_000 }));
  await refused(journalText, far, 'plan');
});

test('runner_plays_every_golden_journal_to_final_on_a_model_chain', async () => {
  const files: [string, string][] = [
    ...readdirSync(join(FP066, 'journals')).filter(f => f.endsWith('.births.json')).map(f => [join(FP066, 'journals'), f] as [string, string]),
    ...readdirSync(join(FP066, 'vectors')).filter(f => f.endsWith('.births.json')).map(f => [join(FP066, 'vectors'), f] as [string, string]),
    [LOCAL, 'fp065-localhost.births.json'],
  ];
  assert.ok(files.length >= 10);
  for (const [dir, f] of files) {
    const s = await setup(await readMatch(dir, f));
    const report = await run(s, new MemoryStore());
    assert.equal(report.outcome, 'done', `${f}: ${JSON.stringify(report.refusal)}`);
    assert.equal(report.parity?.unexplained, 0, f);
    const b = s.model.view(), jd = b.joinDeadline, W = b.windowSecs;
    assert.equal(b.roundsLen, opens(s.match), f);
    assert.equal(s.model.applied.filter(o => o === 'open').length, opens(s.match), `${f}: one landed open per plan open`);
    for (let k = 0; k < b.roundsLen; k++) {
      const r = b.rounds[k]!;
      assert.equal(r.status, ROUND_STATUS.applied, `${f} round ${k}`);
      // A window is closed early exactly when a closing event after its cause fell inside it.
      const closer = s.match.closes.some(c => c.seq > r.causeSeq && jd + BigInt(c.at) < r.openTs + W);
      if (closer) assert.ok(r.windowEnd < r.openTs + W, `${f} round ${k} closed early`);
      else assert.equal(r.windowEnd, r.openTs + W, `${f} round ${k} keeps its window`);
    }
    // Every packet settled: finalized, or proven expired.
    assert.ok(report.signatures.every(x => x.state === 'finalized'), f);
  }
});

test('runner_live_close_beats_the_held_batch_on_the_localhost_journal', async () => {
  // A cluster-like finalized lag of 32 slots here; the other runs use 4 to stay fast.
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'), { finalizedLag: 32n });
  const events: ProgressEvent[] = [];
  const report = await run(s, new MemoryStore(), { progress: (e: ProgressEvent) => events.push(e) });
  assert.equal(report.outcome, 'done');
  const b = s.model.view();
  // Penalty at 62: rounds 1 and 2 (open 50..80) close at about 62, not at the reference 80; round 3
  // (born at 80 from the goal at 60) closes as soon as it opens.
  for (const k of [1, 2]) assert.ok(b.rounds[k]!.windowEnd <= KICKOFF + 64n, `round ${k}: ${b.rounds[k]!.windowEnd - KICKOFF}`);
  assert.ok(b.rounds[3]!.windowEnd - b.rounds[3]!.openTs <= 2n);
  assert.equal(report.steps.close, 3);
  // Live closes go out within a few seconds of the penalty (or of round 3's open).
  assert.ok(BigInt(report.late_s.close_max) <= 3n, report.late_s.close_max);
  // The reported maximum is the largest lateness of the closes sent (each send says its own).
  const closeLate = events.filter(e => e.event === 'sent' && e.op.startsWith('close-')).map(e => BigInt(e.late_s ?? '-1'));
  assert.equal(closeLate.length, 3);
  assert.equal(report.late_s.close_max, closeLate.reduce((a, b) => (a > b ? a : b)).toString());
  assert.deepEqual(b.rounds.slice(0, 7).map(r => r.reason), [3, 2, 3, 2, 3, 3, 3]);
});

/** Every crash point is two runs on the model: the default takes every sent open and every
 * thirteenth durable write (both before and after it); FP065_FULL_CRASH_SWEEP=1 takes them all. */
const FULL_SWEEP = process.env.FP065_FULL_CRASH_SWEEP === '1';

test('runner_restart_after_any_crash_never_opens_twice', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const clean = await setup(match);
  const store0 = new MemoryStore();
  await run(clean, store0);
  const saves = store0.saves;
  let sends = 0;
  const openSends: number[] = [];
  {
    const s = await setup(match);
    s.model.afterSend = () => { sends += 1; if (s.model.lastSent === 'open') openSends.push(sends); };
    await run(s, new MemoryStore());
  }
  assert.ok(saves > 20 && sends > 10);
  assert.equal(openSends.length, opens(match));
  const finish = async (s: Setup, store: MemoryStore) => {
    store.crashAt = 0;
    const r = await run(s, store);
    assert.equal(r.outcome, 'done', JSON.stringify(r.refusal));
    assert.equal(s.model.view().roundsLen, opens(match));
    assert.equal(s.model.applied.filter(o => o === 'open').length, opens(match));
    return r;
  };
  for (let i = 1; i <= saves; i++) {
    if (!FULL_SWEEP && i % 13 !== 1) continue;
    for (const before of [false, true]) {
      const s = await setup(match), store = new MemoryStore();
      store.crashAt = i; store.before = before;
      await assert.rejects(run(s, store), Crash, `crash at save ${i}`);
      await finish(s, store);
    }
  }
  for (let j = 1; j <= sends; j++) {
    if (!FULL_SWEEP && !openSends.includes(j)) continue;
    // Killed right after a send: the packet is out, but the next durable write never happens.
    const s = await setup(match), store = new MemoryStore();
    let n = 0;
    s.model.afterSend = () => { n += 1; if (n === j) { store.crashAt = store.saves + 1; store.before = true; } };
    await assert.rejects(run(s, store), Crash, `crash after send ${j}`);
    s.model.afterSend = null;
    const r = await finish(s, store);
    assert.ok(r.restored.records > 0);
  }
});

test('runner_rebuilds_a_dropped_open_only_after_its_blockhash_expired_and_no_status_exists', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match);
  // The first packet the runner sends after start is open 0: drop it.
  let n = 0;
  s.model.afterSend = () => { n += 1; if (n === 1) s.model.dropNext = 1; };
  const store = new MemoryStore();
  const report = await run(s, store);
  assert.equal(report.outcome, 'done');
  assert.equal(s.model.view().roundsLen, opens(match));
  const state = JSON.parse(store.text!);
  assert.deepEqual(state.expired, ['open-0-a1']);
  assert.equal(report.signatures.find(x => x.id === 'open-0-a1')?.expired, true);
  assert.equal(report.signatures.find(x => x.id === 'open-0-a2')?.expired, false);
  const a1 = state.records.find((r: { id: string }) => r.id === 'open-0-a1');
  const a2 = state.records.find((r: { id: string }) => r.id === 'open-0-a2');
  assert.ok(a1 && a2);
  // The rebuild went out only once the finalized height passed the dropped packet's blockhash.
  const sent2 = s.model.sends.find(x => x.signature === JSON.parse(a2.packet).signature)!;
  assert.ok(sent2.finalizedHeight > BigInt(JSON.parse(a1.packet).lastValidBlockHeight));
  assert.ok(report.packets.expired >= 1);
  // A lost response is not a drop: the open landed and is not built again, and it counts as sent.
  const t = await setup(match);
  t.model.loseResponseNext = 2;
  const r2 = await run(t, new MemoryStore());
  assert.equal(r2.outcome, 'done');
  assert.equal(t.model.applied.filter(o => o === 'open').length, opens(match));
  assert.equal(r2.packets.expired, 0);
  assert.equal(r2.steps.open, opens(match));
  // Resends of the dropped open whose responses are lost (an RPC answering 429 to a packet it took
  // before) are waits, not healthy sends: the 300-wait bound keeps counting.
  const u = await setup(match);
  let m = 0;
  // Send 2 (the dropped open) is accepted; from send 3 on, its resends get no answer.
  u.model.afterSend = () => { m += 1; if (m === 1) u.model.dropNext = 1; if (m === 3) u.model.loseResponseNext = 20; };
  const r3 = await run(u, new MemoryStore());
  assert.equal(r3.outcome, 'done', JSON.stringify(r3.refusal));
  assert.equal(u.model.applied.filter(o => o === 'open').length, opens(match));
  assert.ok(r3.packets.rpc_waits >= 10, String(r3.packets.rpc_waits));
});

test('runner_finishes_behind_a_lagging_load_balanced_node', async () => {
  // Reads come from nodes 0 to 12 slots behind the tip, in an irregular order: some reads are
  // older than ones before them (only the floor stops that), and opens land before reads show them.
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  for (const lags of [[0, 9, 3, 12, 1, 7, 0, 11, 4], [12, 0, 12, 0, 6]]) {
    const s = await setup(match, { finalizedLag: 32n });
    s.model.readLags = lags;
    const store = new MemoryStore();
    const report = await run(s, store);
    assert.equal(report.outcome, 'done', JSON.stringify(report.refusal));
    assert.equal(s.model.applied.filter(o => o === 'open').length, opens(match), 'one landed open per plan open');
    assert.equal(report.parity?.unexplained, 0);
    // Killed mid-match and restarted behind the same nodes: still no second open.
    const t = await setup(match, { finalizedLag: 32n });
    t.model.readLags = lags;
    const st = new MemoryStore();
    st.crashAt = 60;
    await assert.rejects(run(t, st), Crash);
    st.crashAt = 0;
    assert.equal((await run(t, st)).outcome, 'done');
    assert.equal(t.model.applied.filter(o => o === 'open').length, opens(match));
  }
});

test('runner_read_floor_survives_restart', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match), store = new MemoryStore();
  store.crashAt = 40;
  await assert.rejects(run(s, store), Crash);
  const saved = BigInt(JSON.parse(store.text!).cursor.read_slot);
  assert.ok(saved > 0n);
  const before = s.model.readFloors.length;
  store.crashAt = 0;
  await run(s, store);
  assert.ok(s.model.readFloors[before]! >= saved, `first read after restart ${s.model.readFloors[before]} < ${saved}`);
});

test('runner_refuses_a_state_of_another_binding', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match), store = new MemoryStore();
  await RunnerState.open(store, s.binding);
  const roles = [{ role: 'player' as const }, { role: 'cancel' as const }, { role: 'fee' as const }, { role: 'config' as const }];
  for (const change of [{ battle: key(9) }, { signer: key(9) }, { genesis: key(9) }, { program: key(9) }, { journal_sha256: '0'.repeat(64) }, { births_sha256: '0'.repeat(64) }, ...roles]) {
    await assert.rejects(RunnerState.open(store, { ...s.binding, ...change }), (e: unknown) => e instanceof RunnerRefusal && e.category === 'state', JSON.stringify(change));
  }
  await assert.rejects(RunnerState.open(new MemoryStore(), { ...s.binding, role: 'admin' as never }), (e: unknown) => e instanceof RunnerRefusal && e.detail === 'binding');
  const text = store.text!;
  for (const bad of [text.replace('"read_slot":"0"', '"read_slot":"-1"'), text.replace('"records":[]', '"records":[1]'), '{}', 'not json']) {
    const other = new MemoryStore(); other.text = bad;
    await assert.rejects(RunnerState.open(other, s.binding), RunnerRefusal);
  }
  // runKeeper refuses a state opened for another battle, signer, cluster, program, journal or role.
  for (const change of [{ battle: key(9) }, { signer: key(9) }, { genesis: key(9) }, { program: key(9) }, { journal_sha256: '0'.repeat(64) }, { births_sha256: '0'.repeat(64) }, ...roles]) {
    const foreign = await RunnerState.open(new MemoryStore(), { ...s.binding, ...change });
    await assert.rejects(runKeeper(
      { match: s.match, chain: s.model.port(), wallet: s.wallet, state: foreign, battle: s.battle, admitted: s.admitted, reviewFingerprint: 'ab'.repeat(32) },
      { cuPrice: 0n, sleep: ms => s.model.sleep(ms), clockMs: () => s.model.ms }), (e: unknown) => e instanceof RunnerRefusal && e.category === 'state', JSON.stringify(change));
  }
});

test('runner_never_opens_twice_when_statuses_run_ahead_of_reads', async () => {
  // A split RPC (review 3b-2): statuses and receipts from a node at the tip, the finalized head and
  // the reads from one 40 slots behind, more than the finalized lag. Reconcile finalizes an open
  // before any read shows it; the landed attempt raises the read floor and is never rebuilt.
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match);
  s.model.lag = { head: 40, read: 40, blockhash: 40, simulate: 40 };
  const report = await run(s, new MemoryStore());
  assert.equal(report.outcome, 'done', JSON.stringify(report.refusal));
  assert.equal(s.model.applied.filter(o => o === 'open').length, opens(match));
  assert.equal(s.model.view().roundsLen, opens(match));
});

test('runner_waits_out_rpc_failures_and_a_blockhash_the_simulating_node_lacks', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  // Reads and simulation on nodes 3 slots behind the blockhash's: simulation must be asked for the
  // blockhash's slot, not the read's, or it never finds the blockhash.
  const s = await setup(match);
  s.model.lag = { head: 0, read: 3, blockhash: 0, simulate: 3 };
  s.model.rpcDown = { blockhash: 4, simulate: 4, genesis: 4, status: 2 };
  const report = await run(s, new MemoryStore());
  assert.equal(report.outcome, 'done', JSON.stringify(report.refusal));
  assert.ok(report.packets.rpc_waits >= 4, String(report.packets.rpc_waits));
  assert.equal(s.model.applied.filter(o => o === 'open').length, opens(match));
});

test('runner_stops_without_funds_and_goes_on_after_a_restart_once_funded', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match), store = new MemoryStore();
  s.model.noFunds = true;
  const r1 = await run(s, store);
  assert.deepEqual([r1.outcome, r1.refusal?.category], ['refused', 'funds']);
  s.model.noFunds = false;
  const r2 = await run(s, store);
  assert.equal(r2.outcome, 'done', JSON.stringify(r2.refusal));
});

test('runner_stops_on_any_program_failure_and_waits_out_a_missing_blockhash', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  // A compute-budget overrun (or a panic) is the program's: three refusals, not 300 RPC waits.
  const s = await setup(match);
  s.model.simFail = { error: { InstructionError: [2n, 'ComputationalBudgetExceeded'] }, times: 99 };
  const r1 = await run(s, new MemoryStore());
  assert.deepEqual([r1.outcome, r1.refusal?.category], ['refused', 'program-refused']);
  assert.equal(r1.packets.sim_refused, 3);
  assert.match(r1.refusal!.detail, /ComputationalBudgetExceeded/);
  // A wallet without SOL simulates as AccountNotFound: funds.
  const t = await setup(match);
  t.model.simFail = { error: 'AccountNotFound', times: 99 };
  assert.deepEqual([(await run(t, new MemoryStore())).refusal?.category], ['funds']);
  // A blockhash the simulating node lacks for a while: the same packet is simulated again.
  const u = await setup(match);
  u.model.simFail = { error: 'BlockhashNotFound', times: 6 };
  const r3 = await run(u, new MemoryStore());
  assert.equal(r3.outcome, 'done', JSON.stringify(r3.refusal));
  assert.equal(r3.packets.sim_refused, 0);
  assert.equal(r3.packets.rpc_waits, 0, 'retried with the same packet, not waited');
});

test('runner_waits_for_a_status_node_behind_and_strict_min_context_nodes', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  // The dropped open's expiry check first meets a node without the status and two RPC failures.
  const s = await setup(match);
  let n = 0;
  s.model.afterSend = () => { n += 1; if (n === 1) { s.model.dropNext = 1; s.model.statusBehind = 3; s.model.rpcDown.status = 2; } };
  const r = await run(s, new MemoryStore());
  assert.equal(r.outcome, 'done', JSON.stringify(r.refusal));
  assert.equal(s.model.applied.filter(o => o === 'open').length, opens(match));
  // The expiry checks (the open's own, and the in-flight one during the run) met both.
  assert.deepEqual([s.model.statusBehind, s.model.rpcDown.status], [0, 0]);
  // Nodes behind a requested minContextSlot error (no pool node answers for them).
  const t = await setup(match);
  t.model.strictMin = true;
  t.model.lag = { head: 0, read: 2, blockhash: 0, simulate: 2 };
  const r2 = await run(t, new MemoryStore());
  assert.equal(r2.outcome, 'done', JSON.stringify(r2.refusal));
  assert.equal(t.model.applied.filter(o => o === 'open').length, opens(match));
});

test('runner_does_not_trust_a_processed_status_of_a_dead_fork', async () => {
  // The dropped open is reported processed by a node on a dead fork: the runner waits for
  // confirmation instead of counting the round as landed, then rebuilds it once it is proven gone.
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match);
  let n = 0;
  s.model.afterSend = () => { n += 1; if (n === 1) { s.model.dropNext = 1; s.model.forkProcessed = 5; } };
  const r = await run(s, new MemoryStore());
  assert.equal(r.outcome, 'done', JSON.stringify(r.refusal));
  assert.equal(s.model.applied.filter(o => o === 'open').length, opens(match));
});

test('runner_stops_stalled_when_a_status_says_landed_but_the_chain_never_shows_it', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match);
  let n = 0;
  s.model.afterSend = () => { n += 1; if (n === 1) { s.model.dropNext = 1; s.model.fakeFinalized = true; } };
  const r = await run(s, new MemoryStore(), { maxWallMs: 3_600_000 });
  assert.deepEqual([r.outcome, r.refusal?.category], ['refused', 'stalled']);
  assert.equal(s.model.view().roundsLen, 0, 'no second open of round 0');
});

test('runner_stops_stalled_when_a_dropped_resolve_is_said_to_have_landed', async () => {
  // A lying status node says the dropped first resolve finalized: the key is done, the round stays
  // open on chain, and the run stops `stalled` instead of resolving it twice or spinning.
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'));
  s.model.dropOp = 'resolve';
  s.model.fakeFinalized = true;
  const r = await run(s, new MemoryStore(), { maxWallMs: 3_600_000 });
  assert.deepEqual([r.outcome, r.refusal?.category, r.refusal?.detail], ['refused', 'stalled', 'landed but not seen']);
  assert.equal(new Set(s.model.sends.filter(x => x.op === 'resolve').map(x => x.signature)).size, 1, 'one resolve packet');
  assert.equal(s.model.applied.filter(o => o === 'resolve').length, 0);
});

test('runner_keeps_a_landed_packet_whose_status_a_node_forgot', async () => {
  // Once the finalize packet is seen confirmed, the status nodes lose the history: reconcile turns
  // the record UNKNOWN but keeps its progress. It executed, so it is waited for and never expired,
  // even while settling long after its blockhash is past the finalized height.
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'));
  const store = new (class extends MemoryStore {
    override async save(text: string) {
      await super.save(text);
      const st = JSON.parse(text) as { records: { id: string; progress: string }[] };
      if (st.records.some(x => x.id.startsWith('finalize-') && x.progress === 'confirmed')) s.model.forgetStatus = true;
    }
  })();
  const r = await run(s, store, { settleMs: 120_000 });
  assert.equal(r.outcome, 'done', JSON.stringify(r.refusal));
  assert.ok(s.model.forgetStatus, 'the finalize packet was seen confirmed');
  const st = JSON.parse(store.text!) as { expired: string[]; records: { id: string; state: string; progress: string }[] };
  const fin = st.records.find(x => x.id === 'finalize-a1')!;
  assert.deepEqual([fin.state, fin.progress], ['UNKNOWN', 'confirmed']);
  for (const x of st.records) if (x.progress === 'confirmed' || x.progress === 'finalized') assert.ok(!st.expired.includes(x.id), x.id);
  assert.equal(r.signatures.find(x => x.id === 'finalize-a1')?.expired, false);
});

test('runner_expires_a_dropped_close_during_the_match_once_it_is_gone', async () => {
  // The live close of round 1 is dropped; its window then ends by itself and the executor never asks
  // for that close again. The attempt is still proven gone (blockhash past the finalized height, no
  // status from a node at the finalized slot) and expired during the match, not left to the end.
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'));
  s.model.dropOp = 'close';
  const events: ProgressEvent[] = [];
  const r = await run(s, new MemoryStore(), { progress: (e: ProgressEvent) => events.push(e) });
  assert.equal(r.outcome, 'done', JSON.stringify(r.refusal));
  const expired = events.findIndex(e => e.event === 'expired' && e.op === 'close-1');
  const finalize = events.findIndex(e => e.event === 'sent' && e.op === 'finalize');
  assert.ok(expired >= 0 && expired < finalize, `expired at ${expired}, finalize at ${finalize}`);
  assert.equal(r.packets.expired, 1);
  assert.equal(r.signatures.find(x => x.id === 'close-1-a1')?.expired, true);
  // The close step repeats for the dropped close (resends, later reads, larger lateness): the
  // reported maximum is still the largest lateness a close was sent with.
  const sentLate = events.filter(e => e.event === 'sent' && e.op.startsWith('close-')).map(e => BigInt(e.late_s ?? '-1'));
  assert.ok(sentLate.length >= 2 && sentLate.every(l => l >= 0n), JSON.stringify(sentLate.map(String)));
  assert.equal(r.late_s.close_max, sentLate.reduce((a, b) => (a > b ? a : b)).toString());
  assert.ok(events.filter(e => e.op === 'close-1' && (e.event === 'resent' || e.event === 'waiting')).length >= 3, 'the close step repeated');
});

test('runner_reports_the_lateness_of_an_open_whose_first_send_failed', async () => {
  // The genesis check fails for 3 s from open 0's first send (an RPC hiccup): nothing goes out
  // until then; a 'landing' step sends the persisted attempt, and it counts with the lateness of
  // that first transmission (at least 3 s), not of the build.
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match);
  const port = s.model.port();
  let downUntil = -1, armed = false;
  const flaky: BattleChainPort = { ...port, operations: Object.freeze({ ...port.operations, async getGenesisHash() {
    if (s.model.ms < downUntil) throw new RpcFailure('model: genesis down');
    return port.operations.getGenesisHash();
  } }) };
  const store = new (class extends MemoryStore {
    override async save(text: string) {
      await super.save(text);
      const st = JSON.parse(text) as { records: { id: string; progress: string }[] };
      if (!armed && st.records.some(x => x.id === 'open-0-a1' && x.progress === 'signed')) { armed = true; downUntil = s.model.ms + 3_000; }
    }
  })();
  const events: ProgressEvent[] = [];
  const state = await RunnerState.open(store, s.binding);
  const r = await runKeeper(
    { match: s.match, chain: flaky, wallet: s.wallet, state, battle: s.battle, admitted: s.admitted, reviewFingerprint: 'ab'.repeat(32) },
    { cuPrice: 0n, sleep: ms => s.model.sleep(ms), clockMs: () => s.model.ms, settleMs: 60_000, progress: (e: ProgressEvent) => events.push(e) });
  assert.equal(r.outcome, 'done', JSON.stringify(r.refusal));
  assert.ok(armed);
  const i = events.findIndex(e => e.op === 'open-0' && e.event === 'waiting');
  const sent = events.find(e => e.op === 'open-0' && e.event === 'sent');
  assert.ok(i >= 0 && sent && events.indexOf(sent) > i, 'waited, then sent');
  assert.ok(sent!.late_s !== undefined && BigInt(sent!.late_s) >= 3n, `late_s ${sent!.late_s}`);
  const openLate = events.filter(e => e.event === 'sent' && e.op.startsWith('open-')).map(e => BigInt(e.late_s!));
  assert.equal(r.late_s.open_max, openLate.reduce((a, b) => (a > b ? a : b)).toString());
  assert.equal(r.steps.open, opens(match));
});

test('runner_settle_expiry_raises_the_read_floor_so_a_restart_never_reopens', async () => {
  // Run 1 stops right after open 0 is sent, and the status nodes keep no history: settling sees no
  // status once the blockhash is past the finalized height and expires the attempt, though it
  // landed at slot S. The expiry raises the saved floor to that decision's finalized slot (past S),
  // so run 2, behind head and read nodes 400 slots back (the finalized slot they report is before S
  // too), reads at or past S, sees round 0 and never opens it again (two rounds with one cause
  // would be a second open of round 0).
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match);
  const store = new MemoryStore();
  let sentOpen = false;
  s.model.afterSend = () => { if (s.model.lastSent === 'open' && !sentOpen) { sentOpen = true; s.model.forgetStatus = true; } };
  const r1 = await run(s, store, { shouldStop: () => sentOpen, settleMs: 120_000 });
  assert.equal(r1.outcome, 'stopped');
  const st = JSON.parse(store.text!) as { expired: string[]; cursor: { read_slot: string }; records: { id: string; packet: string | null }[] };
  assert.ok(st.expired.includes('open-0-a1'), 'settled as gone');
  const landedAt = s.model.landedSlot(JSON.parse(st.records.find(x => x.id === 'open-0-a1')!.packet!).signature);
  assert.ok(landedAt !== null, 'it did land');
  assert.ok(BigInt(st.cursor.read_slot) >= landedAt!, `floor ${st.cursor.read_slot} < landed ${landedAt}`);
  s.model.afterSend = null;
  s.model.forgetStatus = false;
  s.model.lag = { head: 400, read: 400, blockhash: 0, simulate: 0 };
  await run(s, store, { maxWallMs: 20_000, settleMs: 1_000 });
  // Round k on chain is birth k of the plan; a second open of round 0 would shift every later one.
  const b = s.model.view();
  assert.ok(b.roundsLen >= 2, String(b.roundsLen));
  for (let k = 0; k < b.roundsLen; k++) {
    const want = s.match.births[k]!;
    assert.deepEqual([b.rounds[k]!.causeSeq, b.rounds[k]!.kind, b.rounds[k]!.team], [want.cause_seq, want.kind, want.team], `round ${k}`);
  }
});

test('runner_waits_for_a_node_that_has_not_seen_the_battle_yet', async () => {
  // Right after create a node may not have the battle: a stale read, not a refusal.
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match);
  s.model.hideBattle = 20;
  const r = await run(s, new MemoryStore());
  assert.equal(r.outcome, 'done', JSON.stringify(r.refusal));
  assert.equal(s.model.hideBattle, 0);
  // A battle no node ever shows stops `stalled` within the bound.
  const t = await setup(match);
  t.model.hideBattle = Number.MAX_SAFE_INTEGER;
  const r2 = await run(t, new MemoryStore(), { maxWallMs: 3_600_000 });
  assert.deepEqual([r2.outcome, r2.refusal?.category, r2.refusal?.detail], ['refused', 'stalled', 'battle account not visible']);
});

test('runner_stop_reaches_the_read_retries_and_run_exits_by_its_rule', async () => {
  // Reads start failing after the first open; the stop the operator asks for while readChain
  // retries is a stop ('stopped'), not 300 retries and a refusal 'rpc'.
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'));
  const port = s.model.port();
  let failing = false, failures = 0;
  const flaky: BattleChainPort = { ...port, readWithClock: async (a, m) => {
    if (failing) { failures += 1; throw new RpcFailure('model: read down'); }
    return port.readWithClock(a, m);
  } };
  s.model.afterSend = () => { if (s.model.lastSent === 'open') failing = true; };
  const state = await RunnerState.open(new MemoryStore(), s.binding);
  const r = await runKeeper(
    { match: s.match, chain: flaky, wallet: s.wallet, state, battle: s.battle, admitted: s.admitted, reviewFingerprint: 'ab'.repeat(32) },
    { cuPrice: 0n, sleep: ms => s.model.sleep(ms), clockMs: () => s.model.ms, settleMs: 5_000, shouldStop: () => failures >= 2 });
  assert.deepEqual([r.outcome, r.refusal], ['stopped', null]);
  assert.ok(failures < 10, String(failures));
  await assert.rejects(readChain(flaky, [s.battle], 0n, { sleep: ms => s.model.sleep(ms), shouldStop: () => true }),
    (e: unknown) => e instanceof RunnerRefusal && e.category === 'stopped');
  // The CLI's exit rule for run.
  const ok = (outcome: string, unexplained: number | null) => keeperRunSucceeded({ outcome: outcome as never, parity: unexplained === null ? null : { unexplained } as never });
  assert.deepEqual([ok('done', 0), ok('done', 1), ok('done', null), ok('cancelled', null), ok('stopped', 0), ok('refused', 0)], [true, false, false, true, false, false]);
});

test('runner_and_player_wall_bounds_reach_the_read_retries', async () => {
  // A node that answers nothing: a run bounded to 5 s ends 'stopped' within a few seconds, not after
  // 300 read retries.
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'));
  const port = s.model.port();
  const dead: BattleChainPort = { ...port, readWithClock: async () => { throw new RpcFailure('model: read down'); } };
  const state = await RunnerState.open(new MemoryStore(), s.binding);
  const t0 = s.model.ms;
  const r = await runKeeper(
    { match: s.match, chain: dead, wallet: s.wallet, state, battle: s.battle, admitted: s.admitted, reviewFingerprint: 'ab'.repeat(32) },
    { cuPrice: 0n, sleep: ms => s.model.sleep(ms), clockMs: () => s.model.ms, settleMs: 1_000, maxWallMs: 5_000 });
  assert.deepEqual([r.outcome, r.refusal], ['stopped', null]);
  assert.ok(s.model.ms - t0 < 15_000, String(s.model.ms - t0));
});

test('runner_stops_after_three_on_chain_failures_of_one_key', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match);
  s.model.chainFail = { op: 'open', times: 3 };
  const store = new MemoryStore();
  const r = await run(s, store);
  assert.deepEqual([r.outcome, r.refusal?.category], ['refused', 'program-refused']);
  assert.match(r.refusal!.detail, /^open-\d+ Custom \d+$/, 'the variant name and code from the status text');
  assert.equal(r.packets.failed, 3);
  // The failures stay in the state, but belong to that run: a restart after the cause is gone
  // tries again instead of refusing at once.
  const r2 = await run(s, store);
  assert.equal(r2.outcome, 'done', JSON.stringify(r2.refusal));
  assert.equal(r2.packets.failed, 0);
});

test('runner_refuses_a_sender_refusal_instead_of_waiting', async () => {
  // An RPC carrying a devnet profile is refused by the sender for an unprofiled packet (sender.ts):
  // deterministic, so the run stops 'state' at once.
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'));
  const port = s.model.port();
  const profiled: BattleChainPort = { ...port, operations: Object.freeze({ ...port.operations, configuredProfile: {} as never }) };
  const state = await RunnerState.open(new MemoryStore(), s.binding);
  const r = await runKeeper(
    { match: s.match, chain: profiled, wallet: s.wallet, state, battle: s.battle, admitted: s.admitted, reviewFingerprint: 'ab'.repeat(32) },
    { cuPrice: 0n, sleep: ms => s.model.sleep(ms), clockMs: () => s.model.ms, settleMs: 5_000 });
  assert.deepEqual([r.outcome, r.refusal?.category], ['refused', 'state']);
});

test('runner_reports_no_parity_for_another_journal_and_cancelled_for_any_reason', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match);
  s.model.battle = { ...s.model.battle, matchId: new Uint8Array(32).fill(3) };
  const r = await run(s, new MemoryStore());
  assert.deepEqual([r.outcome, r.refusal?.category, r.parity, r.cancel_reason], ['refused', 'chain', null, null]);
  // Decision D3 (2026-11-20, reversing 3b-2's "cancelled only for too few players"): a battle
  // cancelled for any reason (the keeper's match reasons 1 and 2, anyone's timeout 4) stops the run
  // 'cancelled', exit 0.
  for (const reason of [1, 2, 4]) {
    const t = await setup(match);
    t.model.battle = { ...t.model.battle, state: 5, cancelReason: reason };
    const r2 = await run(t, new MemoryStore());
    assert.deepEqual([r2.outcome, r2.refusal, r2.cancel_reason, keeperRunSucceeded(r2)], ['cancelled', null, reason, true], String(reason));
  }
});

test('runner_stops_cancelled_when_the_keeper_cancels_mid_match', async () => {
  // A keeper's `cancel` (its own state file) lands while `run` is opening rounds: the run's packets
  // in flight then fail on chain (fees only), and the run stops 'cancelled' with the reason.
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'));
  let opens = 0;
  s.model.afterSend = () => {
    if (s.model.lastSent === 'open' && ++opens === 2) s.model.battle = { ...s.model.battle, state: 5, cancelReason: 1 };
  };
  const r = await run(s, new MemoryStore());
  assert.deepEqual([r.outcome, r.cancel_reason, keeperRunSucceeded(r)], ['cancelled', 1, true]);
  assert.ok(r.steps.open >= 2);
});

test('runner_refuses_another_cluster_on_send', async () => {
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'));
  s.model.genesisOverride = key(9);
  const r = await run(s, new MemoryStore());
  assert.deepEqual([r.outcome, r.refusal?.category], ['refused', 'genesis']);
});

test('kit_battle_chain_maps_the_rpc_answers', async () => {
  // A stub of the lossless Kit RPC (bigint numbers), checking what the adapter asks and maps.
  const calls: { method: string; args: unknown[] }[] = [];
  const clock = new Uint8Array(40); new DataView(clock.buffer).setBigInt64(32, 1_800_000_123n, true);
  const b64 = (u: Uint8Array) => Buffer.from(u).toString('base64');
  const answers: Record<string, (...a: unknown[]) => unknown> = {
    getGenesisHash: () => MODEL_GENESIS,
    getEpochInfo: () => ({ absoluteSlot: 900n, blockHeight: 800n, epoch: 1n, slotIndex: 0n, slotsInEpoch: 432000n, transactionCount: null }),
    getMultipleAccounts: (keys: unknown) => ({ context: { slot: 905n }, value: (keys as string[]).map(k => k === SYSVAR_CLOCK
      ? { owner: 'Sysvar1111111111111111111111111111111111111', data: [b64(clock), 'base64'], executable: false, lamports: 1n, rentEpoch: 0n, space: 40n }
      : null) }),
    getLatestBlockhash: () => ({ context: { slot: 906n }, value: { blockhash: key(7), lastValidBlockHeight: 950n } }),
    simulateTransaction: () => ({ context: { slot: 907n }, value: { err: { InstructionError: [2n, { Custom: 6021n }] }, logs: [] } }),
    sendTransaction: () => 'sig1',
    getSignatureStatuses: () => ({ context: { slot: 908n }, value: [{ slot: 904n, confirmations: null, err: 'BlockhashNotFound', confirmationStatus: null }] }),
    getTransaction: () => null,
  };
  const rpc = new Proxy({}, { get: (_t, method: string) => (...args: unknown[]) => ({ send: async () => { calls.push({ method, args }); return answers[method]!(...args); } }) });
  const port = kitBattleChain(rpc as never);
  assert.deepEqual(await port.finalizedHead(), { slot: 900n, blockHeight: 800n });
  const read = await readChain(port, [key(50)], 0n, { sleep: async () => {} });
  assert.deepEqual([read.slot, read.height, read.finalizedSlot, read.now, read.accounts], [905n, 800n, 900n, 1_800_000_123n, [null]]);
  assert.deepEqual(calls.find(c => c.method === 'getMultipleAccounts')!.args[1], { commitment: 'confirmed', encoding: 'base64', minContextSlot: 900n });
  assert.deepEqual(await port.latestBlockhash(905n), { blockhash: key(7), lastValidBlockHeight: 950n, contextSlot: 906n });
  const sim = await port.simulate('AAAA', 906n);
  assert.equal(programErrorCode(sim.err), FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED);
  assert.deepEqual(calls.find(c => c.method === 'simulateTransaction')!.args[1], { encoding: 'base64', sigVerify: false, replaceRecentBlockhash: false, commitment: 'confirmed', minContextSlot: 906n });
  assert.equal(await port.operations.sendTransaction(new Uint8Array([1, 2])), 'sig1');
  assert.deepEqual(calls.find(c => c.method === 'sendTransaction')!.args, ['AQI=', { encoding: 'base64', skipPreflight: true, maxRetries: 0n }]);
  assert.deepEqual(await port.operations.getSignatureStatus('sig1', { searchTransactionHistory: true }), { commitment: 'processed', slot: '904', error: '"BlockhashNotFound"' });
  assert.deepEqual(await port.signatureStatus('sig1'), { seen: { slot: 904n, err: 'BlockhashNotFound', commitment: 'processed' }, contextSlot: 908n });
  assert.equal(instructionErrorName({ InstructionError: [2n, 'ComputationalBudgetExceeded'] }), 'ComputationalBudgetExceeded');
  assert.equal(instructionErrorName({ InstructionError: [2n, { Custom: 6021n }] }), 'Custom');
  assert.equal(instructionErrorName('BlockhashNotFound'), null);
  // Every RPC failure surfaces as RpcFailure, the one error the runner waits out.
  const failing = kitBattleChain(new Proxy({}, { get: () => () => ({ send: async () => { throw new Error('HTTP 429'); } }) }) as never);
  await assert.rejects(failing.latestBlockhash(1n), RpcFailure);
  await assert.rejects(failing.simulate('AAAA', 1n), RpcFailure);
  await assert.rejects(failing.operations.getGenesisHash(), RpcFailure);
  await assert.rejects(failing.signatureStatus('sig1'), RpcFailure);
  await assert.rejects(failing.finalizedHead(), RpcFailure);
  await assert.rejects(failing.readWithClock([key(50)], 1n), RpcFailure);
  await assert.rejects(failing.genesisHash(), RpcFailure);
  await assert.rejects(failing.operations.sendTransaction(new Uint8Array([1])), RpcFailure);
  await assert.rejects(failing.operations.getSignatureStatus('sig1', { searchTransactionHistory: true }), RpcFailure);
  await assert.rejects(failing.operations.getTransaction!('sig1', { commitment: 'finalized', encoding: 'base64', maxSupportedTransactionVersion: 0 }), RpcFailure);
  // A malformed answer (a proxy hiccup: `value: null`) is an RPC failure too, one bounded wait, not
  // a TypeError that would stop the run as a broken state.
  const malformed = kitBattleChain(new Proxy({}, { get: () => () => ({ send: async () => ({ context: { slot: 1n }, value: null }) }) }) as never);
  await assert.rejects(malformed.finalizedHead(), RpcFailure);
  await assert.rejects(malformed.readWithClock([key(50)], 1n), RpcFailure);
  await assert.rejects(malformed.latestBlockhash(1n), RpcFailure);
  await assert.rejects(malformed.simulate('AAAA', 1n), RpcFailure);
  await assert.rejects(malformed.signatureStatus('sig1'), RpcFailure);
  // A program failure in a status (Kit bigints) keeps its Custom code through the journal's text.
  answers.getSignatureStatuses = () => ({ context: { slot: 909n }, value: [{ slot: 904n, confirmations: null, err: { InstructionError: [2n, { Custom: 6021n }] }, confirmationStatus: 'finalized' }] });
  const failed = await port.operations.getSignatureStatus('sig1', { searchTransactionHistory: true });
  assert.equal(codeInText(failed?.error ?? null), FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED);
  assert.equal(transactionErrorName('BlockhashNotFound'), 'BlockhashNotFound');
  assert.equal(transactionErrorName({ InsufficientFundsForRent: { account_index: 0 } }), 'InsufficientFundsForRent');
  assert.equal(transactionErrorName({ InstructionError: [0, { Custom: 1 }] }), null);
  // An RPC's own text never reaches a refusal or progress line: names are identifiers or `error`.
  assert.equal(transactionErrorName('Blockhash\nNotFound'), 'error');
  assert.equal(transactionErrorName({ ['x'.repeat(60)]: 1 }), 'error');
  assert.equal(instructionErrorName({ InstructionError: [2n, '<script>'] }), 'InstructionError');
  assert.equal(errorText('x'.repeat(400) + '\u0001').length, 256);
  assert.throws(() => clockUnixTimestamp(new Uint8Array(39)), RunnerRefusal);
  // A node behind minContextSlot answers an error: the read retries, then refuses 'rpc'.
  let n = 0;
  const behind: BattleChainPort = { ...port, readWithClock: async () => { n += 1; throw new Error('Minimum context slot has not been reached'); } };
  await assert.rejects(readChain(behind, [key(50)], 0n, { sleep: async () => {}, attempts: 5 }), (e: unknown) => e instanceof RunnerRefusal && e.category === 'rpc');
  assert.equal(n, 5);
});

test('runner_reports_a_battle_cancelled_for_too_few_players', async () => {
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'), { players: 1, minPlayers: 2 });
  const report = await run(s, new MemoryStore());
  assert.equal(report.outcome, 'cancelled');
  assert.equal(report.cancel_reason, TOO_FEW_PLAYERS);
  assert.equal(report.steps.start, 1);
  assert.equal(report.steps.open, 0);
});

test('act_treats_a_harmless_duplicate_as_done_and_stops_after_three_refusals', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match), store = new MemoryStore();
  const state = await RunnerState.open(store, s.binding);
  const real = s.model.port();
  let code = FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED;
  const port: BattleChainPort = { ...real, simulate: async () => ({ err: { InstructionError: [2, { Custom: BigInt(code) }] } }) };
  const ctx = {
    chain: port, state, wallet: s.wallet, admitted: s.admitted, reviewFingerprint: 'ab'.repeat(32), cuPrice: 0n,
    clockMs: () => s.model.ms, sleep: (ms: number) => s.model.sleep(ms), counters: newCounters(), ...newSendState(),
  };
  const read = { slot: 0n, height: 0n, finalizedSlot: 0n, now: KICKOFF, accounts: [] };
  const build = (c: Parameters<typeof prepareStartBattle>[0]) => prepareStartBattle(c, s.battle);
  assert.deepEqual(await act(ctx, 'close-0', read, build, [FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED]), { outcome: 'duplicate', code: FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED });
  assert.equal(state.records.length, 0, 'nothing signed for a duplicate');
  // A new attempt whose first send fails before going out (the genesis check's RPC is down): one
  // wait, not two, and it is not counted as sent; the next call sends the persisted bytes.
  {
    const t = await setup(match);
    t.model.battle = { ...t.model.battle, joinDeadline: KICKOFF - 60n };
    const tState = await RunnerState.open(new MemoryStore(), t.binding);
    const tCtx = {
      chain: t.model.port(), state: tState, wallet: t.wallet, admitted: t.admitted, reviewFingerprint: 'ab'.repeat(32), cuPrice: 0n,
      clockMs: () => t.model.ms, sleep: (ms: number) => t.model.sleep(ms), counters: newCounters(), ...newSendState(tState),
    };
    const tRead = await readChain(tCtx.chain, [t.battle], 0n, { sleep: ms => t.model.sleep(ms) });
    t.model.rpcDown.genesis = 1;
    const tBuild = (c: Parameters<typeof prepareStartBattle>[0]) => prepareStartBattle(c, t.battle);
    assert.equal((await act(tCtx, 'start', tRead, tBuild, [])).outcome, 'waiting');
    assert.deepEqual([tCtx.counters.rpc_waits, tCtx.counters.sent, t.model.sends.length, tState.records.length], [1, 0, 0, 1]);
    assert.equal((await act(tCtx, 'start', tRead, tBuild, [])).outcome, 'sent');
    assert.deepEqual([tCtx.counters.sent, t.model.sends.length], [1, 1]);
  }
  code = FLASHPOINT_BATTLE_ERROR__NOT_LIVE;
  for (let i = 0; i < 2; i++) assert.deepEqual(await act(ctx, 'close-0', read, build, [FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED]), { outcome: 'refused', code: FLASHPOINT_BATTLE_ERROR__NOT_LIVE });
  await assert.rejects(act(ctx, 'close-0', read, build, [FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED]), (e: unknown) => e instanceof RunnerRefusal && e.category === 'program-refused');
  assert.equal(state.records.length, 0);
});

test('parity_reports_reason_winner_and_late', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const jd = KICKOFF, W = 30n, D = 5n;
  const round = (k: number, patch: object) => {
    const b = match.births[k]!;
    return { ...golden.rounds[k]!, status: ROUND_STATUS.applied, openTs: jd + BigInt(b.open_at), windowEnd: jd + BigInt(b.open_at) + W, eventTs: jd + BigInt(b.answer_at), reason: ROUND_REASON.counted, winner: b.winner, ...patch };
  };
  const view = (rounds: object[]) => ({ roundsLen: rounds.length, joinDeadline: jd, rounds: rounds as never });
  // Births: k0 counted (winner 1), k1 first_window.
  const ok = compareBirths(match, view([round(0, { reason: ROUND_REASON.nobodyPicked }), round(1, { reason: ROUND_REASON.void, winner: 0 })]));
  assert.deepEqual([ok.applied, ok.matched, ok.unexplained, ok.explained_by_late], [2, 2, 0, 0]);
  for (const reason of [ROUND_REASON.everyoneWrong, ROUND_REASON.loneSurvivor]) assert.equal(compareBirths(match, view([round(0, { reason })])).matched, 1);
  // Round 0 opened 16 s late: answered at 50 < 16 + 30 + 5, a first-window void the plan did not predict.
  const late = compareBirths(match, view([round(0, { openTs: jd + 16n, reason: ROUND_REASON.void, winner: 0 })]));
  assert.deepEqual([late.explained_by_late, late.unexplained], [1, 0]);
  assert.equal(late.discrepancies[0]!.open_late_s, '16');
  const wrong = compareBirths(match, view([round(0, { winner: 2 })]));
  assert.deepEqual([wrong.unexplained, wrong.discrepancies[0]!.event_ts_ok], [1, true]);
  // A late open does not explain a void posted with another event time.
  const lateMoved = compareBirths(match, view([round(0, { openTs: jd + 16n, eventTs: jd + 49n, reason: ROUND_REASON.void, winner: 0 })]));
  assert.deepEqual([lateMoved.explained_by_late, lateMoved.unexplained, lateMoved.discrepancies[0]!.event_ts_ok], [0, 1, false]);
  const moved = compareBirths(match, view([round(0, { eventTs: jd + 51n })]));
  assert.deepEqual([moved.unexplained, moved.discrepancies[0]!.event_ts_ok], [1, false]);
});

test('wallet_from_key_bytes_signs_and_refuses_bad_keys', async () => {
  const bytes = keyBytes();
  const wallet = await walletFromKeyBytes(bytes);
  assert.equal(wallet.address, getAddressDecoder().decode(bytes.subarray(32)));
  await assert.rejects(walletFromKeyBytes(bytes.subarray(0, 63)), (e: unknown) => e instanceof RunnerRefusal && e.category === 'keypair');
  const other = keyBytes();
  await assert.rejects(walletFromKeyBytes(Uint8Array.from([...bytes.subarray(0, 32), ...other.subarray(32)])), (e: unknown) => e instanceof RunnerRefusal && e.category === 'keypair');
  // It signs the wire it is given with the key's own signature.
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'));
  const ctx = { chain: { ...s.admitted, keeper: wallet.address as Address }, payer: wallet.address, reviewFingerprint: 'ab'.repeat(32), blockhash: key(77), lastValidBlockHeight: 10n, computeUnitPriceMicroLamports: 0n };
  const prepared = await prepareStartBattle(ctx, s.battle);
  const signed = getTransactionDecoder().decode(await wallet.signTransaction(decodeBase64(prepared.wireBase64)));
  const m = getCompiledTransactionMessageDecoder().decode(signed.messageBytes);
  const sig = signed.signatures[m.staticAccounts[0]!]!;
  const spki = Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), Buffer.from(bytes.subarray(32))]);
  assert.ok(verify(null, Buffer.from(signed.messageBytes), createPublicKey({ key: spki, format: 'der', type: 'spki' }), Buffer.from(sig)));
});

test('wallet_with_a_co_signer_signs_exactly_its_signer_set', async () => {
  // init_config's admin (payer) and upgrade authority: two signatures that verify, in one wire.
  const adminBytes = keyBytes(), uaBytes = keyBytes();
  const wallet = await walletFromKeyBytes(adminBytes, [uaBytes]);
  const ua = getAddressDecoder().decode(uaBytes.subarray(32)) as Address;
  assert.deepEqual([wallet.address, wallet.cosigners], [getAddressDecoder().decode(adminBytes.subarray(32)), [ua]]);
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'));
  const chain = { ...s.admitted, admin: wallet.address as Address };
  const ctx = (payer: string) => ({ chain, payer, reviewFingerprint: 'ab'.repeat(32), blockhash: key(77), lastValidBlockHeight: 10n, computeUnitPriceMicroLamports: 0n });
  const [programData] = await findBattleProgramDataPda();
  const prepared = await prepareInitConfig(ctx(wallet.address), { upgradeAuthority: ua, programData });
  const signed = getTransactionDecoder().decode(await wallet.signTransaction(decodeBase64(prepared.wireBase64)));
  const spki = (pub: Uint8Array) => createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), Buffer.from(pub)]), format: 'der', type: 'spki' });
  for (const [bytes, who] of [[adminBytes, wallet.address], [uaBytes, ua]] as const) {
    assert.ok(verify(null, Buffer.from(signed.messageBytes), spki(bytes.subarray(32)), Buffer.from(signed.signatures[who as Address]!)), who);
  }
  // A message whose signer set is not exactly {payer, co-signer}: refused, nothing signed.
  const extra = await prepareSetConfig(ctx(wallet.address), { admin: key(41), keeper: key(1), treasury: key(44) });
  await assert.rejects(wallet.signTransaction(decodeBase64(extra.wireBase64)), (e: unknown) => e instanceof RunnerRefusal && e.category === 'keypair' && e.detail === 'signer set');
  const alone = await prepareSetConfig(ctx(wallet.address), { admin: wallet.address, keeper: key(1), treasury: key(44) });
  await assert.rejects(wallet.signTransaction(decodeBase64(alone.wireBase64)), (e: unknown) => e instanceof RunnerRefusal && e.detail === 'signer set');
  const coFirst = await walletFromKeyBytes(uaBytes, [adminBytes]);
  await assert.rejects(coFirst.signTransaction(decodeBase64(prepared.wireBase64)), (e: unknown) => e instanceof RunnerRefusal && e.detail === 'signer set');
  // Duplicate keys, or a co-signer equal to the payer: refused.
  await assert.rejects(walletFromKeyBytes(adminBytes, [adminBytes]), (e: unknown) => e instanceof RunnerRefusal && e.category === 'keypair' && e.detail === 'duplicate');
  await assert.rejects(walletFromKeyBytes(adminBytes, [uaBytes, uaBytes]), (e: unknown) => e instanceof RunnerRefusal && e.detail === 'duplicate');
  await assert.rejects(walletFromKeyBytes(adminBytes, [uaBytes.subarray(0, 63)]), (e: unknown) => e instanceof RunnerRefusal && e.category === 'keypair');
  // Without co-signers a two-signer message is signed by the payer alone: the SDK then refuses the
  // packet for its missing signature (as before 4c).
  const solo = await walletFromKeyBytes(adminBytes);
  const half = getTransactionDecoder().decode(await solo.signTransaction(decodeBase64(prepared.wireBase64)));
  assert.equal(half.signatures[ua], null);
});

test('runner_state_holds_only_its_roles_op_keys', async () => {
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const s = await setup(match);
  // A keeper state with one landed start record; the same record under another role's key refuses.
  s.model.battle = { ...s.model.battle, joinDeadline: KICKOFF - 60n };
  const store = new MemoryStore();
  const state = await RunnerState.open(store, s.binding);
  const ctx = { chain: s.model.port(), state, wallet: s.wallet, admitted: s.admitted, reviewFingerprint: 'ab'.repeat(32), cuPrice: 0n,
    clockMs: () => s.model.ms, sleep: (ms: number) => s.model.sleep(ms), counters: newCounters(), ...newSendState(state) };
  const read = await readChain(ctx.chain, [s.battle], 0n, { sleep: ms => s.model.sleep(ms) });
  assert.equal((await act(ctx, 'start', read, c => prepareStartBattle(c, s.battle), [])).outcome, 'sent');
  const text = store.text!;
  assert.ok(text.includes('"start-a1"'));
  const foreign = new MemoryStore(); foreign.text = text.replaceAll('"start-a1"', '"withdraw-a1"');
  await assert.rejects(RunnerState.open(foreign, s.binding), (e: unknown) => e instanceof RunnerRefusal && e.category === 'state' && e.detail === 'record');
  // The fee role holds exactly that key.
  const fee = new MemoryStore(); fee.text = foreign.text.replace('"role":"keeper"', '"role":"fee"');
  const feeState = await RunnerState.open(fee, { ...s.binding, role: 'fee' });
  assert.equal(feeState.records[0]!.id, 'withdraw-a1');
  // Building: a key of another role is refused at the top of act, before anything is read or signed.
  for (const k of ['withdraw', 'cancel', 'init', 'setcfg-1', 'join', 'pick-0', 'topup-2', 'bogus']) {
    await assert.rejects(act(ctx, k, read, c => prepareStartBattle(c, s.battle), []), (e: unknown) => e instanceof RunnerRefusal && e.detail === 'op key', k);
  }
  assert.equal(state.records.length, 1);
  for (const [role, ok, bad] of [['player', 'topup-3', 'open-1'], ['cancel', 'cancel', 'withdraw'], ['fee', 'withdraw', 'cancel'], ['config', 'setcfg-999', 'setcfg-1000']] as const) {
    const st = await RunnerState.open(new MemoryStore(), { ...s.binding, role, journal_sha256: null, births_sha256: null });
    assert.equal(st.nextId(ok), `${ok}-a1`, role);
    assert.throws(() => st.nextId(bad), (e: unknown) => e instanceof RunnerRefusal && e.detail === 'op key', `${role} ${bad}`);
  }
});

test('review_fingerprints_stay_byte_for_byte_the_cli_ones', async () => {
  // The literal sha256 of JSON ["fp065-battle-<role>-v1", subject, journal, births] (battle.mjs since
  // 3b-3) for battle 7 of the localhost journal: a change would orphan every state file's packets.
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const [battle] = await findBattlePda(7n);
  const b = { program: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, genesis: key(7), battle, signer: key(8) };
  assert.equal(await reviewFingerprintOf({ ...b, role: 'keeper', journal_sha256: match.journalSha256, births_sha256: match.birthsSha256 }), KEEPER_FINGERPRINT);
  assert.equal(await reviewFingerprintOf({ ...b, role: 'player', journal_sha256: null, births_sha256: null }), PLAYER_FINGERPRINT);
  assert.notEqual(await reviewFingerprintOf({ ...b, role: 'cancel', journal_sha256: null, births_sha256: null }), PLAYER_FINGERPRINT);
});

test('attempt_args_read_the_four_admin_and_cancel_instructions', async () => {
  const s = await setup(await readMatch(LOCAL, 'fp065-localhost.births.json'));
  const chain = { ...s.admitted, admin: key(2), keeper: key(1), treasury: key(3) };
  const ctx = (payer: string) => ({ chain, payer, reviewFingerprint: 'ab'.repeat(32), blockhash: key(77), lastValidBlockHeight: 10n, computeUnitPriceMicroLamports: 0n });
  const rec = (p: { messageBase64: string }) => ({ packet: JSON.stringify({ messageBase64: p.messageBase64 }) }) as never;
  const [programData] = await findBattleProgramDataPda();
  const [vault] = await findVaultPda({ battle: s.battle });
  const program = FLASHPOINT_BATTLE_PROGRAM_ADDRESS;
  assert.deepEqual(attemptArgs(rec(await prepareInitConfig(ctx(key(2)), { upgradeAuthority: key(40), programData })), program), { op: 'init-config', admin: key(2), keeper: key(1), mint: key(4), treasury: key(3) });
  assert.deepEqual(attemptArgs(rec(await prepareSetConfig(ctx(key(2)), { admin: key(41), keeper: key(42), treasury: key(43) })), program), { op: 'set-config', admin: key(41), keeper: key(42), treasury: key(43) });
  assert.deepEqual(attemptArgs(rec(await prepareCancel(ctx(key(1)), s.battle, 2)), program), { op: 'cancel', reason: 2 });
  assert.deepEqual(attemptArgs(rec(await prepareWithdrawFee(ctx(key(2)), s.battle, vault)), program), { op: 'withdraw-fee' });
  assert.equal(attemptArgs(rec(await prepareCancel(ctx(key(1)), s.battle, 2)), key(9)), null, 'another program');
});

test('runner_reports_each_round_opened_once_per_run', async () => {
  // Review 4c-2 #1 and 4c-3 #1: the players' cue. A keeper run prints {"event":"opened","round":k}
  // the first time one of its reads shows round k pickable: the battle live, the round open, its
  // window not ended by the chain clock, and not being closed by this very step. Exactly once per
  // round per run, whoever opened it. A round closed at its open (the localhost journal's round 3:
  // a closing event before its planned open) or past its window is never announced.
  const match = await readMatch(LOCAL, 'fp065-localhost.births.json');
  const announced = Array.from({ length: opens(match) }, (_, k) => k).filter(k => k !== 3);
  const s = await setup(match);
  const events: ProgressEvent[] = [];
  const r = await run(s, new MemoryStore(), { progress: (e: ProgressEvent) => events.push(e) });
  assert.equal(r.outcome, 'done');
  const opened = events.filter(e => e.event === 'opened').map(e => e.event === 'opened' ? e.round : -1);
  assert.deepEqual(opened, announced, 'each pickable round once, in order; round 3 (closed at its open) never');
  for (const e of events.filter(e => e.event === 'opened')) assert.deepEqual(Object.keys(e).sort(), ['event', 'round']);
  const b = s.model.view();
  assert.ok(b.rounds[3]!.windowEnd - b.rounds[3]!.openTs <= 2n, 'round 3 closed at its open');
  // Stopped mid-match and run again: the second run reports every round it first sees pickable,
  // never one applied before it started, and the two runs together cover every pickable round.
  const t = await setup(match);
  const store = new MemoryStore();
  const first: ProgressEvent[] = [], second: ProgressEvent[] = [];
  await run(t, store, { maxWallMs: 150_000, settleMs: 1_000, progress: (e: ProgressEvent) => first.push(e) });
  const applied = t.model.view().rounds.flatMap((r, k) => r.status === ROUND_STATUS.applied ? [k] : []);
  assert.ok(applied.length > 0);
  const r2 = await run(t, store, { progress: (e: ProgressEvent) => second.push(e) });
  assert.equal(r2.outcome, 'done');
  const rounds = (es: ProgressEvent[]) => es.flatMap(e => e.event === 'opened' ? [e.round] : []);
  for (const es of [first, second]) assert.equal(new Set(rounds(es)).size, rounds(es).length, 'once per run');
  assert.deepEqual([...new Set([...rounds(first), ...rounds(second)])].sort((a, b) => a - b), announced);
  assert.ok(rounds(first).length > 0 && rounds(second).length > 0);
  assert.deepEqual(rounds(second).filter(k => applied.includes(k)), [], 'no announcement of a round already applied');
  // A restart past a window's end: round 0 is still open on chain (unresolved) but its window
  // ended while no keeper ran: the new run never announces it.
  const u = await setup(match);
  const ustore = new MemoryStore();
  const before: ProgressEvent[] = [], after: ProgressEvent[] = [];
  await run(u, ustore, { maxWallMs: 40_000, settleMs: 1_000, progress: (e: ProgressEvent) => before.push(e) });
  assert.deepEqual(rounds(before), [0]);
  await u.model.sleep(25_000);
  const r0 = u.model.view().rounds[0]!;
  assert.ok(r0.status === ROUND_STATUS.open && u.model.unix >= r0.windowEnd, 'round 0 open on chain, its window ended');
  assert.equal((await run(u, ustore, { progress: (e: ProgressEvent) => after.push(e) })).outcome, 'done');
  assert.ok(!rounds(after).includes(0), `announced round 0 past its window: ${rounds(after)}`);
  assert.ok(rounds(after).includes(1));
  // A battle no longer live (cancelled with a round open and its window not ended): none.
  const c = await setup(match);
  const now = c.model.unix;
  const crounds = c.model.battle.rounds.map((x, i) => i === 0 ? { ...x, status: ROUND_STATUS.open, outcomes: 3, openTs: now, windowEnd: now + 30n } : x);
  c.model.battle = { ...c.model.battle, state: 5, cancelReason: 1, roundsLen: 1, openCount: 1, rounds: crounds };
  const cancelled: ProgressEvent[] = [];
  assert.equal((await run(c, new MemoryStore(), { progress: (e: ProgressEvent) => cancelled.push(e) })).outcome, 'cancelled');
  assert.deepEqual(rounds(cancelled), []);
});
