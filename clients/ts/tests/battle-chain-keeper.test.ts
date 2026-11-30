import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { getAddressDecoder, getCompiledTransactionMessageDecoder, type Address } from '@solana/kit';
import { getMintEncoder, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import {
  admitBattleChain, BATTLE_CU, BATTLE_STATE, findBattlePda, findConfigPda, findVaultPda, FLASHPOINT_BATTLE_PROGRAM_ADDRESS,
  getBattleDecoder, getCloseWindowInstructionDataDecoder, getConfigEncoder, getCreateBattleInstructionDataDecoder,
  getOpenRoundInstructionDataDecoder, getResolveRoundInstructionDataDecoder, MATCH_TIMEOUT_SECS, nextKeeperStep, prepareCloseWindow,
  prepareCreateBattle, prepareEndMatch, prepareFinalize, prepareHalftime, prepareOpenRound, prepareResolveBatch,
  prepareStartBattle, resolveParams, ROUND_STATUS, type BattleOperationContext, type KeeperBattleView, type KeeperPlanAction,
} from '../src/battle/chain/index.js';
import { decodeBase64 } from '../src/index.js';
import { repoRoot } from '../tools/codegen.mjs';

const key = (n: number) => getAddressDecoder().decode(new Uint8Array(32).fill(n)) as Address;
const program = FLASHPOINT_BATTLE_PROGRAM_ADDRESS;
const COMPUTE_BUDGET = 'ComputeBudget111111111111111111111111111111';
const keeper = key(1), stranger = key(20), mint = key(4), genesis = key(90), battle = key(50);
const vectors = JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8'));

async function context(payer: Address = keeper): Promise<BattleOperationContext> {
  const [configAddress, bump] = await findConfigPda({ programAddress: program });
  const chain = await admitBattleChain(
    { programAddress: program, configAddress, mintAddress: mint, keeper, genesisHash: genesis },
    {
      genesisHash: genesis,
      config: { address: configAddress, owner: program, data: new Uint8Array(getConfigEncoder().encode({ admin: key(2), keeper, treasury: key(3), mint, bump })) },
      mint: { address: mint, owner: TOKEN_PROGRAM_ADDRESS, data: new Uint8Array(getMintEncoder().encode({ mintAuthority: null, supply: 1_000_000n, decimals: 6, isInitialized: true, freezeAuthority: null })) },
    });
  return { chain, payer, reviewFingerprint: 'cd'.repeat(32), blockhash: key(77), lastValidBlockHeight: 1000n, computeUnitPriceMicroLamports: 0n };
}
/** The compiled message: Battle instructions (accounts as addresses, data) and the CU limit. */
function compiled(messageBase64: string) {
  const m = getCompiledTransactionMessageDecoder().decode(decodeBase64(messageBase64));
  if (m.version !== 'legacy') throw new Error('Battle packets are legacy messages');
  const at = (i: number) => m.staticAccounts[i]!;
  const limit = m.instructions.find(i => at(i.programAddressIndex) === COMPUTE_BUDGET && i.data?.[0] === 2)!.data!;
  const battleIx = m.instructions.filter(i => at(i.programAddressIndex) === program)
    .map(i => ({ accounts: (i.accountIndices ?? []).map(at), data: Uint8Array.from(i.data ?? []) }));
  return { payer: at(0), battleIx, limit: new DataView(limit.buffer, limit.byteOffset).getUint32(1, true) };
}
const create = { battleId: 7n, matchId: new Uint8Array(32).fill(9), rulesHash: new Uint8Array(32), entryAmount: 5_000_000n, minPlayers: 3, joinDeadline: 1_800_000_000n, windowSecs: 60n, deltaSecs: 10n };

test('battle_pda_matches_the_program_seeds', async () => {
  // Rust writes the address from Pubkey::find_program_address(["battle", id LE]) (battle_cycle.rs).
  const [address] = await findBattlePda(BigInt(vectors.battle_pda.battle_id));
  assert.equal(address, vectors.battle_pda.address);
});

test('keeper_create_battle_binds_the_match_and_uses_the_config_mint', async () => {
  const c = compiled((await prepareCreateBattle(await context(), create)).messageBase64);
  const [pda] = await findBattlePda(7n), [vault] = await findVaultPda({ battle: pda }), [config] = await findConfigPda();
  assert.equal(c.payer, keeper);
  assert.equal(c.limit, BATTLE_CU.createBattle);
  assert.equal(c.battleIx.length, 1);
  const ix = c.battleIx[0]!;
  assert.deepEqual(ix.accounts.slice(0, 5), [config, keeper, pda, vault, mint]);
  const { discriminator: _d, ...args } = getCreateBattleInstructionDataDecoder().decode(ix.data);
  assert.deepEqual({ ...args, matchId: Array.from(args.matchId), rulesHash: Array.from(args.rulesHash) },
    { ...create, matchId: Array.from(create.matchId), rulesHash: Array.from(create.rulesHash) });
  // Extra fields of a caller object never reach the instruction's accounts.
  const sneaky = { ...create, mint: key(66), vault: key(67), battle: key(68), keeper: key(69) };
  assert.deepEqual(compiled((await prepareCreateBattle(await context(), sneaky)).messageBase64).battleIx[0]!.accounts.slice(0, 5), [config, keeper, pda, vault, mint]);
});

test('keeper_calls_refuse_a_payer_other_than_the_config_keeper', async () => {
  const ctx = await context(stranger);
  await assert.rejects(prepareCreateBattle(ctx, create), /not the Config keeper/);
  await assert.rejects(prepareOpenRound(ctx, battle, { kind: 0, team: 0, outcomes: 3, crossesHalf: false, causeSeq: 1 }), /not the Config keeper/);
  await assert.rejects(prepareCloseWindow(ctx, battle, 0), /not the Config keeper/);
  await assert.rejects(prepareResolveBatch(ctx, battle, [{ round: 0, winner: 1, eventTs: 5n, answerHalf: 1 }]), /not the Config keeper/);
  await assert.rejects(prepareHalftime(ctx, battle), /not the Config keeper/);
  await assert.rejects(prepareEndMatch(ctx, battle), /not the Config keeper/);
  // Start and finalize are anyone's.
  assert.equal(compiled((await prepareStartBattle(ctx, battle)).messageBase64).payer, stranger);
  assert.equal(compiled((await prepareFinalize(ctx, battle)).messageBase64).limit, BATTLE_CU.finalize);
});

test('keeper_create_battle_refuses_out_of_range_parameters', async () => {
  const ctx = await context();
  for (const patch of [
    { matchId: new Uint8Array(31) }, { rulesHash: new Uint8Array(33) }, { entryAmount: 0n }, { minPlayers: 1 }, { minPlayers: 100_001 },
    { windowSecs: 4n }, { windowSecs: 601n }, { deltaSecs: -1n }, { deltaSecs: 301n }, { battleId: -1n },
  ]) await assert.rejects(prepareCreateBattle(ctx, { ...create, ...patch }), /refused/, JSON.stringify(patch, (_k, v) => typeof v === 'bigint' ? String(v) : v));
});

test('keeper_open_and_close_encode_the_round', async () => {
  const ctx = await context();
  const open = compiled((await prepareOpenRound(ctx, battle, { kind: 2, team: 1, outcomes: 2, crossesHalf: true, causeSeq: 41 })).messageBase64);
  assert.equal(open.limit, BATTLE_CU.openRound);
  const { discriminator: _o, ...args } = getOpenRoundInstructionDataDecoder().decode(open.battleIx[0]!.data);
  assert.deepEqual(args, { kind: 2, team: 1, outcomes: 2, crossesHalf: true, causeSeq: 41 });
  for (const bad of [{ causeSeq: 0 }, { causeSeq: 65_536 }, { outcomes: 4 }, { outcomes: 1 }, { kind: 3 }, { team: 3 }]) {
    await assert.rejects(prepareOpenRound(ctx, battle, { kind: 0, team: 0, outcomes: 3, crossesHalf: false, causeSeq: 1, ...bad }), /out of range/);
  }
  const close = compiled((await prepareCloseWindow(ctx, battle, 23)).messageBase64);
  assert.equal(getCloseWindowInstructionDataDecoder().decode(close.battleIx[0]!.data).round, 23);
  await assert.rejects(prepareCloseWindow(ctx, battle, 24), /out of range/);
});

test('keeper_resolve_batch_is_one_packet_in_canonical_order', async () => {
  const ctx = await context();
  const batch = [
    { round: 0, winner: 3, eventTs: 2700n, answerHalf: 1 },
    { round: 1, winner: 2, eventTs: 2700n, answerHalf: 1 },
    { round: 2, winner: 0, eventTs: 2701n, answerHalf: 1 },
  ];
  const c = compiled((await prepareResolveBatch(ctx, battle, batch)).messageBase64);
  assert.equal(c.limit, 3 * BATTLE_CU.resolveRound);
  assert.deepEqual(c.battleIx.map(ix => {
    const { discriminator: _r, ...args } = getResolveRoundInstructionDataDecoder().decode(ix.data);
    return args;
  }), batch);
  const reject = (rows: typeof batch, reason: RegExp) => assert.rejects(prepareResolveBatch(ctx, battle, rows), reason);
  await reject([], /1 to 4/);
  await reject(Array.from({ length: 5 }, (_, k) => ({ round: k, winner: 1, eventTs: 9n, answerHalf: 1 })), /1 to 4/);
  await reject([batch[1]!, batch[0]!], /canonical order/);
  await reject([batch[0]!, { ...batch[1]!, eventTs: 2699n }], /canonical order/);
  await reject([batch[0]!, batch[0]!], /canonical order/);
  await reject([batch[0]!, { ...batch[1]!, answerHalf: 2 }], /one half/);
  await reject([{ ...batch[0]!, winner: 4 }], /out of range/);
});

// ----- the plan executor -----

const KICKOFF = 1_800_000_000n;
const MATCH = new Uint8Array(32).fill(9);
const BINDING = { matchId: MATCH, windowSecs: 60n, deltaSecs: 10n };
const HEIGHT = 1_000n;
const golden = getBattleDecoder().decode(Uint8Array.from(Buffer.from(vectors.battle.hex, 'hex')));
const blankRound = { ...golden.rounds[0]!, status: 0, kind: 0, team: 0, outcomes: 0, crossesHalf: 0, causeSeq: 0, windowEnd: 0n, openTs: 0n };
function view(patch: Partial<KeeperBattleView> = {}, rounds: Record<number, object> = {}): KeeperBattleView {
  return {
    state: BATTLE_STATE.live, phase: 1, roundsLen: 0, joinDeadline: KICKOFF, lastEventTs: 0n, lastRoundPlusOne: 0,
    matchId: MATCH, windowSecs: 60n, deltaSecs: 10n, ...patch,
    rounds: Array.from({ length: 24 }, (_, k) => ({ ...blankRound, ...(rounds[k] ?? {}) })),
  };
}
/** Round k open on chain with its window ending at kickoff + w: a full 60 s window, or one closed
 * early (w < 60 when opened at kickoff), so every window here is one the program can produce. */
const opened = (k: number, w: number, extra: object = {}) => ({
  status: ROUND_STATUS.open, kind: 0, team: 0, outcomes: 3, crossesHalf: 0, causeSeq: 10 + k,
  openTs: KICKOFF + BigInt(Math.max(0, w - 60)), windowEnd: KICKOFF + BigInt(w), ...extra,
});
const applied = (k: number, w: number) => opened(k, w, { status: ROUND_STATUS.applied });
const open = (k: number, at = 0, extra: object = {}): KeeperPlanAction => ({ op: 'open_round', at, k, kind: 0, team: 0, outcomes: 3, crosses_half: false, cause_seq: 10 + k, ...extra });
const resolve = (k: number, at: number, eventAt: number, batch: number, extra: object = {}): KeeperPlanAction => ({ op: 'resolve_round', at, k, winner: 1, event_at: eventAt, answer_half: 1, batch, ...extra });
const PLAN: KeeperPlanAction[] = [
  open(0), open(1),
  { op: 'close_window', at: 20, k: 0 },
  resolve(0, 80, 70, 0), resolve(1, 80, 70, 0, { winner: 3 }),
  { op: 'halftime', at: 100 },
  { op: 'end_match', at: 200 },
];
const step = (b: KeeperBattleView, now: bigint, extra: object = {}, plan = PLAN) => nextKeeperStep({ plan, battle: b, now, blockHeight: HEIGHT, binding: BINDING, ...extra });
const send = (index: number, actions: KeeperPlanAction[], late = 0n) => ({ kind: 'send', index, actions, late });
const two = { 0: opened(0, 60), 1: opened(1, 60) };
const afterBatch = { roundsLen: 2, lastEventTs: KICKOFF + 70n, lastRoundPlusOne: 2 };
const bothApplied = { 0: applied(0, 20), 1: applied(1, 90) };

test('executor_starts_after_the_join_deadline_then_opens_rounds_one_by_one', () => {
  assert.deepEqual(step(view({ state: BATTLE_STATE.joining }), KICKOFF - 5n), { kind: 'wait', index: 0, until: KICKOFF });
  assert.deepEqual(step(view({ state: BATTLE_STATE.joining }), KICKOFF), { kind: 'start' });
  assert.deepEqual(step(view(), KICKOFF), send(0, [PLAN[0]!]));
  // Round 0 landed: the next one, due at the same time, follows, one second late.
  assert.deepEqual(step(view({ roundsLen: 1 }, { 0: opened(0, 60) }), KICKOFF + 1n), send(1, [PLAN[1]!], 1n));
});

test('executor_refuses_another_journal_window_or_delta_and_a_cancelled_battle', () => {
  assert.deepEqual(step(view({ matchId: new Uint8Array(32).fill(8) }), KICKOFF), { kind: 'refuse', index: 0, reason: 'the battle is bound to another journal' });
  assert.equal(step(view({ windowSecs: 61n }), KICKOFF).kind, 'refuse');
  assert.equal(step(view({ deltaSecs: 0n }), KICKOFF).kind, 'refuse');
  assert.deepEqual(step(view({ state: BATTLE_STATE.cancelled }), KICKOFF), { kind: 'refuse', index: 0, reason: 'the battle is cancelled' });
});

test('executor_refuses_when_the_chain_round_differs', () => {
  assert.deepEqual(step(view({ roundsLen: 1 }, { 0: opened(0, 60, { causeSeq: 99 }) }), KICKOFF), { kind: 'refuse', index: 0, reason: 'round 0 on chain differs from the plan' });
});

test('executor_refuses_an_invalid_plan_before_sending', () => {
  const end: KeeperPlanAction[] = [{ op: 'halftime', at: 100 }, { op: 'end_match', at: 200 }];
  const cases: [string, KeeperPlanAction[]][] = [
    ['round 1 out of order or range', [open(1), resolve(1, 80, 70, 0), ...end]],
    ['winner of round 0', [{ ...open(0), outcomes: 2 } as KeeperPlanAction, resolve(0, 80, 70, 0, { winner: 3 }), ...end]],
    ['resolves round 1, which is not open', [open(0), resolve(0, 80, 70, 0), resolve(1, 90, 75, 1), ...end]],
    ['round 0 answered in the other half', [open(0), resolve(0, 80, 70, 0, { answer_half: 2 }), ...end]],
    ['round 1 out of canonical order', [open(0), open(1), resolve(0, 80, 70, 0), resolve(1, 80, 60, 1), ...end]],
    ['round 0 is open at halftime', [open(0), ...end]],
    ['rounds open at full time', [open(0, 0, { crosses_half: true }), ...end]],
    ['closes round 0, which is not open', [open(0), resolve(0, 80, 70, 0), { op: 'close_window', at: 90, k: 0 }, ...end]],
    ['full time before halftime', [open(0), resolve(0, 80, 70, 0), { op: 'end_match', at: 200 }]],
    ['no full time', [open(0), resolve(0, 80, 70, 0), { op: 'halftime', at: 100 }]],
    ['more than four rounds open', [open(0), open(1), open(2), open(3), open(4), ...end]],
    ['round 0 outcomes', [open(0, 0, { outcomes: 4 }), resolve(0, 80, 70, 0), ...end]],
    ['round 0 kind or team', [open(0, 0, { kind: 3 }), resolve(0, 80, 70, 0), ...end]],
    ['round 0 kind or team', [open(0, 0, { team: 3 }), resolve(0, 80, 70, 0), ...end]],
    ['round 0 cause seq', [open(0, 0, { cause_seq: 0 }), resolve(0, 80, 70, 0), ...end]],
    ['round 0 cause seq', [open(0, 0, { cause_seq: 65536 }), resolve(0, 80, 70, 0), ...end]],
    ['round 0 cause seq', [open(0, 0, { cause_seq: 1.5 }), resolve(0, 80, 70, 0), ...end]],
    ['times are whole seconds from kickoff', [open(0, 1.5), resolve(0, 80, 70, 0), ...end]],
    ['times are whole seconds from kickoff', [open(0, -1), resolve(0, 80, 70, 0), ...end]],
    ['times are whole seconds from kickoff', [open(0, Number.NaN), resolve(0, 80, 70, 0), ...end]],
    ['times are whole seconds from kickoff', [open(0), resolve(0, 80, 70.5, 0), ...end]],
    ['a call after the match timeout', [open(0), resolve(0, 80, 70, 0), { op: 'halftime', at: 100 }, { op: 'end_match', at: MATCH_TIMEOUT_SECS }]],
    ['a call after the match timeout', [open(0), resolve(0, MATCH_TIMEOUT_SECS - 1, MATCH_TIMEOUT_SECS, 0), ...end]],
    ['round 0 fields', [open(0), resolve(0, 80, 70, 0, { winner: 1.5 }), ...end]],
    ['round 0 fields', [open(0), resolve(0, 80, 70, 0, { answer_half: 1.5 }), ...end]],
    ['round 0 fields', [open(0), resolve(0, 80, 70, 0.5), ...end]],
    ['round fields', [open(0, 0, { k: 0.5 }), resolve(0, 80, 70, 0), ...end]],
    ['round 0 fields', [open(0, 0, { crosses_half: 1 }), resolve(0, 80, 70, 0), ...end]],
    ['an unknown call', [open(0), { op: 'cancel', at: 10 } as unknown as KeeperPlanAction, resolve(0, 80, 70, 0), ...end]],
  ];
  for (const [reason, plan] of cases) {
    const s = step(view(), KICKOFF, {}, plan);
    assert.equal(s.kind, 'refuse', reason);
    assert.equal(s.kind === 'refuse' ? s.reason : '', 'invalid plan: ' + reason);
  }
  const k24 = [...Array.from({ length: 24 }, (_, k) => [open(k, k * 10), resolve(k, k * 10 + 5, k * 10 + 1, k)]).flat(), open(24, 300), ...end];
  assert.deepEqual(step(view(), KICKOFF, {}, k24), { kind: 'refuse', index: 48, reason: 'invalid plan: round 24 out of order or range' });
  // The last call may be due one second before the match timeout.
  const late = [open(0), resolve(0, 80, 70, 0), { op: 'halftime', at: 100 }, { op: 'end_match', at: MATCH_TIMEOUT_SECS - 1 }] as KeeperPlanAction[];
  assert.equal(step(view(), KICKOFF, {}, late).kind, 'send');
});

test('executor_refuses_a_pending_open_outside_the_plan', () => {
  assert.deepEqual(step(view({ roundsLen: 2 }, two), KICKOFF + 5n, { pendingOpen: { k: 5, lastValidBlockHeight: 1_150n } }),
    { kind: 'refuse', index: 0, reason: 'the pending open of round 5 is not in the plan' });
});

test('executor_refuses_a_batch_of_the_other_half', () => {
  // Another keeper recorded halftime while a crossing round was open (the program allows that);
  // the plan still answers it in the first half.
  const plan: KeeperPlanAction[] = [open(0, 0, { crosses_half: true }), resolve(0, 80, 70, 0), { op: 'halftime', at: 100 }, { op: 'end_match', at: 200 }];
  assert.deepEqual(step(view({ roundsLen: 1, phase: 2 }, { 0: opened(0, 60, { crossesHalf: 1 }) }), KICKOFF + 95n, {}, plan),
    { kind: 'refuse', index: 1, reason: 'the batch answers another half' });
});

test('executor_never_rebuilds_an_open_that_can_still_land', () => {
  // open_round takes its index from the chain: a rebuilt open would land a second round.
  const pendingOpen = { k: 0, lastValidBlockHeight: 1_150n };
  assert.deepEqual(step(view(), KICKOFF + 30n, { pendingOpen }), { kind: 'landing', index: 0, k: 0, lastValidBlockHeight: 1_150n });
  assert.deepEqual(step(view(), KICKOFF + 60n, { pendingOpen, blockHeight: 1_150n }), { kind: 'landing', index: 0, k: 0, lastValidBlockHeight: 1_150n });
  // Expired (finalized height past it) and not on chain: build it again, late, not refused.
  assert.deepEqual(step(view(), KICKOFF + 75n, { pendingOpen, blockHeight: 1_151n }), send(0, [PLAN[0]!], 75n));
  // Landed: the next open goes out.
  assert.deepEqual(step(view({ roundsLen: 1 }, { 0: opened(0, 60) }), KICKOFF + 30n, { pendingOpen }), send(1, [PLAN[1]!], 30n));
});

test('executor_does_not_trust_a_read_older_than_one_seen', () => {
  // Open 0 landed and open 1 is in flight; a lagging node shows no rounds at all.
  const pendingOpen = { k: 1, lastValidBlockHeight: 1_150n };
  assert.deepEqual(step(view(), KICKOFF + 5n, { pendingOpen }), { kind: 'landing', index: 1, k: 1, lastValidBlockHeight: 1_150n });
  assert.deepEqual(step(view(), KICKOFF + 80n, { pendingOpen, blockHeight: 1_151n }), { kind: 'stale' });
  assert.deepEqual(step(view({ roundsLen: 1 }, { 0: opened(0, 60) }), KICKOFF + 5n, { roundsLenSeen: 2 }), { kind: 'stale' });
});

test('executor_refuses_rounds_the_plan_did_not_open', () => {
  // A duplicate of round 0 landed as round 1 (a rebuilt open, or another keeper).
  const dup = { 0: opened(0, 60), 1: opened(0, 60) };
  assert.deepEqual(step(view({ roundsLen: 2 }, dup), KICKOFF + 1n), { kind: 'refuse', index: 1, reason: 'round 1 on chain differs from the plan' });
  const plan: KeeperPlanAction[] = [open(0), resolve(0, 80, 70, 0), { op: 'halftime', at: 100 }, { op: 'end_match', at: 200 }];
  // Before halftime: an extra first-half round would make halftime fail FirstHalfRoundOpen forever.
  const h1 = { roundsLen: 2, lastEventTs: KICKOFF + 70n, lastRoundPlusOne: 1 };
  assert.deepEqual(step(view(h1, { 0: applied(0, 60), 1: opened(0, 60) }), KICKOFF + 100n, {}, plan), { kind: 'refuse', index: 2, reason: 'the chain has rounds the plan did not open' });
  // Before full time: an extra round opened after halftime would make end_match fail RoundsStillOpen.
  assert.deepEqual(step(view({ ...h1, phase: 2 }, { 0: applied(0, 60), 1: opened(0, 160) }), KICKOFF + 200n, {}, plan), { kind: 'refuse', index: 3, reason: 'the chain has rounds the plan did not open' });
});

test('executor_reports_how_late_a_step_goes_out', () => {
  assert.deepEqual(step(view(), KICKOFF + 61n), send(0, [PLAN[0]!], 61n));
});

test('executor_closes_an_open_window_and_skips_one_already_closed', () => {
  assert.deepEqual(step(view({ roundsLen: 2 }, two), KICKOFF + 5n), { kind: 'wait', index: 2, until: KICKOFF + 20n });
  assert.deepEqual(step(view({ roundsLen: 2 }, two), KICKOFF + 20n), send(2, [PLAN[2]!]));
  // Closed early (window_end = now) or ended naturally: nothing to send for it; the batch is next.
  // Round 1 opened late, at 30: the batch waits for its window (90).
  assert.deepEqual(step(view({ roundsLen: 2 }, { 0: opened(0, 20), 1: opened(1, 90) }), KICKOFF + 31n), { kind: 'wait', index: 3, until: KICKOFF + 90n });
});

test('executor_sends_a_resolve_batch_as_one_packet_after_every_window_ends', () => {
  const rounds = { 0: opened(0, 20), 1: opened(1, 90) };
  // Planned at 80, but round 1's window ends at 90 on chain: resolve_round would fail WindowOpen.
  assert.deepEqual(step(view({ roundsLen: 2 }, rounds), KICKOFF + 80n), { kind: 'wait', index: 3, until: KICKOFF + 90n });
  const s = step(view({ roundsLen: 2 }, rounds), KICKOFF + 90n);
  assert.deepEqual(s, send(3, [PLAN[3]!, PLAN[4]!], 10n));
  assert.deepEqual(resolveParams(view(), s.kind === 'send' ? s.actions : []), [
    { round: 0, winner: 1, eventTs: KICKOFF + 70n, answerHalf: 1 }, { round: 1, winner: 3, eventTs: KICKOFF + 70n, answerHalf: 1 },
  ]);
});

test('executor_keeps_canonical_order_across_batches_of_one_event_time', () => {
  // Two batches at one event time (two goals in one minute): round 0 applied at T, round 1 next.
  const plan: KeeperPlanAction[] = [open(0), open(1), resolve(0, 80, 70, 0), resolve(1, 90, 70, 1, { winner: 2 }), { op: 'halftime', at: 100 }, { op: 'end_match', at: 200 }];
  const state = { roundsLen: 2, lastEventTs: KICKOFF + 70n, lastRoundPlusOne: 1 };
  const rounds = { 0: applied(0, 20), 1: opened(1, 60) };
  assert.deepEqual(step(view(state, rounds), KICKOFF + 90n, {}, plan), send(3, [plan[3]!]));
  // The chain applied a later event already (another keeper): round 1 at T is behind it.
  assert.deepEqual(step(view({ ...state, lastEventTs: KICKOFF + 75n }, rounds), KICKOFF + 90n, {}, plan), { kind: 'refuse', index: 3, reason: 'the batch is behind the last applied round' });
});

test('executor_refuses_a_partly_applied_batch', () => {
  const partly = { 0: applied(0, 20), 1: opened(1, 90) };
  assert.deepEqual(step(view({ roundsLen: 2, lastEventTs: KICKOFF + 70n, lastRoundPlusOne: 1 }, partly), KICKOFF + 95n), { kind: 'refuse', index: 3, reason: 'a resolve batch is partly applied' });
});

test('executor_follows_the_half_finalizes_and_reports_done', () => {
  assert.deepEqual(step(view(afterBatch, bothApplied), KICKOFF + 100n), send(5, [PLAN[5]!]));
  assert.deepEqual(step(view({ ...afterBatch, phase: 2 }, bothApplied), KICKOFF + 150n), { kind: 'wait', index: 6, until: KICKOFF + 200n });
  assert.deepEqual(step(view({ ...afterBatch, phase: 2, state: BATTLE_STATE.ended }, bothApplied), KICKOFF + 300n), { kind: 'finalize' });
  assert.deepEqual(step(view({ ...afterBatch, phase: 2, state: BATTLE_STATE.final }, bothApplied), KICKOFF + 300n), { kind: 'done' });
});

// ----- the live early close (journal README §5) -----

/** A closing event (VAR check, penalty, feed gap) at plan time `at`, feed number `seq`. */
const CLOSES = [{ seq: 12, at: 20 }];
const live = (b: KeeperBattleView, now: bigint, extra: object = {}, plan = PLAN) => step(b, now, { closes: CLOSES, ...extra }, plan);

test('executor_closes_every_window_born_before_a_closing_event_at_once', () => {
  // Both rounds were born before the event (causes 10, 11 < 12): both close, not only the plan's k0.
  assert.deepEqual(live(view({ roundsLen: 2 }, two), KICKOFF + 20n), { kind: 'close', rounds: [0, 1], late: 0n });
  assert.deepEqual(step(view({ roundsLen: 2 }, two), KICKOFF + 20n), send(2, [PLAN[2]!]));
  // Closed (window_end = now): the plan's close_window counts as landed, the batch is next.
  const closed = { 0: opened(0, 20), 1: opened(1, 20) };
  assert.deepEqual(live(view({ roundsLen: 2 }, closed), KICKOFF + 21n), { kind: 'wait', index: 3, until: KICKOFF + 80n });
});

test('executor_closes_windows_live_ahead_of_a_held_batch_and_an_open_in_flight', () => {
  // The batch waits for round 1's window (90); a closing event at 40 passes meanwhile.
  const plan: KeeperPlanAction[] = [open(0), open(1), resolve(0, 80, 70, 0), resolve(1, 80, 70, 0, { winner: 3 }), { op: 'halftime', at: 100 }, { op: 'end_match', at: 200 }];
  const closes = [{ seq: 12, at: 40 }];
  const rounds = { 0: opened(0, 60), 1: opened(1, 90) };
  assert.deepEqual(step(view({ roundsLen: 2 }, rounds), KICKOFF + 85n, {}, plan), { kind: 'wait', index: 2, until: KICKOFF + 90n });
  assert.deepEqual(step(view({ roundsLen: 2 }, rounds), KICKOFF + 41n, { closes }, plan), { kind: 'close', rounds: [0, 1], late: 1n });
  // Round 1's open is in flight and round 0 is open: the close goes first, then landing.
  const pendingOpen = { k: 1, lastValidBlockHeight: 1_150n };
  assert.deepEqual(step(view({ roundsLen: 1 }, { 0: opened(0, 60) }), KICKOFF + 40n, { closes, pendingOpen }, plan), { kind: 'close', rounds: [0], late: 0n });
  assert.deepEqual(step(view({ roundsLen: 1 }, { 0: opened(0, 40) }), KICKOFF + 40n, { closes, pendingOpen }, plan), { kind: 'landing', index: 1, k: 1, lastValidBlockHeight: 1_150n });
});

test('executor_live_close_spares_later_births_ended_windows_and_applied_rounds', () => {
  // Round 1 was born after the event (cause 13 > 12): its window stays open.
  const plan: KeeperPlanAction[] = [open(0), open(1, 0, { cause_seq: 13 }), resolve(0, 80, 70, 0), resolve(1, 80, 70, 0, { winner: 3 }), { op: 'halftime', at: 100 }, { op: 'end_match', at: 200 }];
  const rounds = { 0: opened(0, 60), 1: opened(1, 60, { causeSeq: 13 }) };
  assert.deepEqual(step(view({ roundsLen: 2 }, rounds), KICKOFF + 21n, { closes: CLOSES }, plan), { kind: 'close', rounds: [0], late: 1n });
  // Round 0's window ended (close_window would fail WindowClosed): nothing to close, wait for the batch.
  const ended = { 0: opened(0, 20), 1: opened(1, 60, { causeSeq: 13 }) };
  assert.deepEqual(step(view({ roundsLen: 2 }, ended), KICKOFF + 21n, { closes: CLOSES }, plan), { kind: 'wait', index: 2, until: KICKOFF + 80n });
  // Applied rounds are never closed.
  assert.deepEqual(live(view({ ...afterBatch, phase: 2 }, bothApplied), KICKOFF + 150n), { kind: 'wait', index: 6, until: KICKOFF + 200n });
});

test('executor_live_close_reports_lateness_from_the_planned_open', () => {
  // Round 1 (cause 11) is planned at 50, after the event at 20 (a batch held its birth): it is closed
  // as soon as it shows on chain; late counts from its planned open.
  const plan: KeeperPlanAction[] = [open(0), resolve(0, 50, 45, 0), open(1, 50, { cause_seq: 11 }), resolve(1, 120, 110, 1), { op: 'halftime', at: 130 }, { op: 'end_match', at: 200 }];
  const rounds = { 0: applied(0, 20), 1: opened(1, 116) };
  assert.deepEqual(step(view({ roundsLen: 2, lastEventTs: KICKOFF + 45n, lastRoundPlusOne: 1 }, rounds), KICKOFF + 56n, { closes: CLOSES }, plan), { kind: 'close', rounds: [1], late: 6n });
});

test('executor_live_close_keeps_refusals_stale_reads_and_the_start_first', () => {
  assert.deepEqual(live(view({ roundsLen: 2 }, two), KICKOFF + 20n, { roundsLenSeen: 3 }), { kind: 'stale' });
  assert.deepEqual(live(view({ roundsLen: 2, matchId: new Uint8Array(32).fill(8) }, two), KICKOFF + 20n), { kind: 'refuse', index: 0, reason: 'the battle is bound to another journal' });
  assert.deepEqual(live(view({ roundsLen: 2 }, { 0: opened(0, 60, { causeSeq: 99 }), 1: opened(1, 60) }), KICKOFF + 20n), { kind: 'refuse', index: 0, reason: 'round 0 on chain differs from the plan' });
  // While an open is landing the plan scan does not run: the close lane itself never closes a
  // foreign round, and names the plan's open of it.
  const three: KeeperPlanAction[] = [open(0), open(1), open(2), resolve(0, 80, 70, 0), resolve(1, 80, 70, 0), resolve(2, 80, 70, 0), { op: 'halftime', at: 100 }, { op: 'end_match', at: 200 }];
  const foreign = { 0: opened(0, 60), 1: opened(1, 60, { kind: 1, outcomes: 2 }) };
  assert.deepEqual(step(view({ roundsLen: 2 }, foreign), KICKOFF + 21n, { closes: CLOSES, pendingOpen: { k: 2, lastValidBlockHeight: 1_150n } }, three),
    { kind: 'refuse', index: 1, reason: 'round 1 on chain differs from the plan' });
  assert.deepEqual(live(view({ state: BATTLE_STATE.joining }), KICKOFF), { kind: 'start' });
});

test('executor_waits_until_the_next_closing_event_while_a_window_is_open', () => {
  const plan: KeeperPlanAction[] = [open(0), open(1), resolve(0, 80, 70, 0), resolve(1, 80, 70, 0, { winner: 3 }), { op: 'halftime', at: 100 }, { op: 'end_match', at: 200 }];
  const rounds = { 0: opened(0, 60), 1: opened(1, 60) };
  assert.deepEqual(step(view({ roundsLen: 2 }, rounds), KICKOFF + 5n, { closes: [{ seq: 12, at: 40 }] }, plan), { kind: 'wait', index: 2, until: KICKOFF + 40n });
  // No window open: the next closing event does not wake the keeper.
  assert.deepEqual(step(view({ roundsLen: 2 }, { 0: opened(0, 5), 1: opened(1, 5) }), KICKOFF + 6n, { closes: [{ seq: 12, at: 40 }] }, plan), { kind: 'wait', index: 2, until: KICKOFF + 80n });
});

test('executor_refuses_invalid_closing_events', () => {
  const cases: [string, object[]][] = [
    ['closing events out of order or range', [{ seq: 0, at: 20 }]],
    ['closing events out of order or range', [{ seq: 65536, at: 20 }]],
    ['closing events out of order or range', [{ seq: 12, at: 20 }, { seq: 12, at: 20 }]],
    ['closing events out of order or range', [{ seq: 12, at: 30 }, { seq: 13, at: 20 }]],
    ['times are whole seconds from kickoff', [{ seq: 12, at: 2.5 }]],
    ['a call after the match timeout', [{ seq: 12, at: 20 }, { seq: 13, at: MATCH_TIMEOUT_SECS }]],
    // The plan closes round 0 at 20; an event before its cause (10) cannot explain that close.
    ['close_window of round 0 has no closing event', [{ seq: 5, at: 20 }]],
    ['close_window of round 0 has no closing event', [{ seq: 12, at: 21 }]],
  ];
  for (const [reason, closes] of cases) {
    assert.deepEqual(step(view(), KICKOFF, { closes }), { kind: 'refuse', index: reason.startsWith('close_window') ? 2 : 0, reason: 'invalid plan: ' + reason }, reason);
  }
});
