/** The keeper's run loop for one battle: read the chain under the executor's contract, ask
 * `nextKeeperStep`, act on the step, repeat until the battle is final, cancelled (for any reason:
 * too few players at the start, a keeper's `cancel` for a match reason, anyone's after the timeout;
 * decision 2026-11-20, D3), refused or stopped. Each round the run's reads first show pickable
 * (the battle live, the round's window not ended by the chain clock, and the round not being
 * closed by the step of that read) is reported once, as the progress event `opened`: the players'
 * cue. A round closed at its open or past its window is never announced; a restarted run announces
 * again the rounds it first sees pickable. What is done is read from the chain; what is in flight
 * is read from the durable state, so a killed keeper restarts where it was and never opens a round
 * twice. */
import { getBattleDecoder, type Battle } from '../generated/accounts/index.js';
import {
  FLASHPOINT_BATTLE_ERROR__NOT_ENDED, FLASHPOINT_BATTLE_ERROR__NOT_JOINING, FLASHPOINT_BATTLE_ERROR__NOT_LIVE,
  FLASHPOINT_BATTLE_ERROR__ROUND_NOT_OPEN, FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED, FLASHPOINT_BATTLE_ERROR__WRONG_HALF,
} from '../generated/errors/index.js';
import { reconcileOperation } from '../../../reconcile.js';
import type { SignOnlyWallet } from '../../../wallet.js';
import type { AdmittedBattleChain } from '../admission.js';
import { BATTLE_STATE, nextKeeperStep, resolveParams, type KeeperPlanAction } from '../driver.js';
import {
  prepareCloseWindow, prepareEndMatch, prepareFinalize, prepareHalftime, prepareOpenRound, prepareResolveBatch, prepareStartBattle,
} from '../keeper.js';
import type { BattleOperationContext } from '../packet.js';
import type { PreparedOperation } from '../../../transaction.js';
import { readChain, type BattleChainPort, type ChainRead } from './chain.js';
import type { BattleMatch } from './match.js';
import { compareBirths, type ParityReport } from './parity.js';
import { RunnerRefusal, type RunnerRefusalCategory } from './refusal.js';
import { act, expireIfGone, newSendContext, type PacketCounters, type ProgressEvent } from './send.js';
import { packetFields, terminal, type RunnerState } from './state.js';

/** `cancel_reason::TOO_FEW_PLAYERS` (programs/battle/src/state.rs). */
export const TOO_FEW_PLAYERS = 3;
/** Executor refusals that bind the battle to another match: no parity is computed for them. */
const BINDING_REFUSALS = new Set(['the battle is bound to another journal', 'the battle has another window or delta than the plan']);
/** Default throttle of the reconcile of an attempt in flight (devnet: `DEVNET_RECONCILE_EVERY_MS`). */
const RECONCILE_EVERY_MS = 1000;
/** Consecutive stale reads or 'landed' answers (the chain never shows what a status said landed)
 * after which the run stops `stalled` instead of spinning: about 5 minutes. */
const MAX_STALLS = 1500;

export type KeeperRunInput = Readonly<{
  match: BattleMatch; chain: BattleChainPort; wallet: SignOnlyWallet; state: RunnerState;
  battle: string; admitted: AdmittedBattleChain; reviewFingerprint: string;
}>;
export type KeeperRunOptions = Readonly<{
  cuPrice: bigint; sleep: (ms: number) => Promise<void>; clockMs: () => number;
  maxWallMs?: number; progress?: (e: ProgressEvent) => void; shouldStop?: () => boolean;
  /** How long the run waits for its packets to settle at the end (default 60 s). */
  settleMs?: number;
  /** Reconcile an attempt in flight at most this often (default 1 s). */
  reconcileEveryMs?: number;
}>;
export type StepCounts = { start: number; open: number; close: number; resolve: number; halftime: number; end: number; finalize: number };
export type KeeperRunReport = Readonly<{
  outcome: 'done' | 'cancelled' | 'refused' | 'stopped';
  refusal: Readonly<{ category: RunnerRefusalCategory; detail: string }> | null;
  battle: string; journal_sha256: string; births_sha256: string;
  /** `Battle.cancel_reason` of a cancelled battle (1, 2: the keeper's match reasons; 3: too few
   * players; 4: a timeout), else null. */
  cancel_reason: number | null;
  restored: Readonly<{ records: number; pending_open: number | null; expired: number }>;
  steps: StepCounts; packets: PacketCounters;
  late_s: Readonly<{ max: string; open_max: string; close_max: string }>;
  skipped: number; parity: ParityReport | null;
  signatures: readonly Readonly<{ id: string; signature: string; state: string; expired: boolean }>[];
}>;

const BENIGN = Object.freeze({
  close: [FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED, FLASHPOINT_BATTLE_ERROR__ROUND_NOT_OPEN],
  resolve: [FLASHPOINT_BATTLE_ERROR__ROUND_NOT_OPEN],
  halftime: [FLASHPOINT_BATTLE_ERROR__WRONG_HALF],
  end: [FLASHPOINT_BATTLE_ERROR__NOT_LIVE],
  start: [FLASHPOINT_BATTLE_ERROR__NOT_JOINING],
  finalize: [FLASHPOINT_BATTLE_ERROR__NOT_ENDED],
  open: [] as number[],
});

function decodeBattle(read: ChainRead, program: string): Battle {
  const row = read.accounts[0];
  if (!row) throw new RunnerRefusal('chain', 'battle account missing');
  if (row.owner !== program || row.executable) throw new RunnerRefusal('chain', 'battle owner');
  try { return getBattleDecoder().decode(row.data); } catch { throw new RunnerRefusal('chain', 'battle bytes'); }
}

type Built = Readonly<{ key: string; build: (ctx: BattleOperationContext) => Promise<PreparedOperation>; benign: readonly number[]; count: keyof StepCounts }>;

function planCall(battle: string, b: Battle, actions: readonly KeeperPlanAction[]): Built {
  const a = actions[0]!;
  switch (a.op) {
    case 'open_round':
      return { key: `open-${a.k}`, benign: BENIGN.open, count: 'open', build: ctx => prepareOpenRound(ctx, battle, { kind: a.kind, team: a.team, outcomes: a.outcomes, crossesHalf: a.crosses_half, causeSeq: a.cause_seq }) };
    case 'close_window':
      return { key: `close-${a.k}`, benign: BENIGN.close, count: 'close', build: ctx => prepareCloseWindow(ctx, battle, a.k) };
    case 'resolve_round':
      return { key: `resolve-${a.batch}`, benign: BENIGN.resolve, count: 'resolve', build: ctx => prepareResolveBatch(ctx, battle, resolveParams(b, actions)) };
    case 'halftime':
      return { key: 'halftime', benign: BENIGN.halftime, count: 'halftime', build: ctx => prepareHalftime(ctx, battle) };
    case 'end_match':
      return { key: 'end', benign: BENIGN.end, count: 'end', build: ctx => prepareEndMatch(ctx, battle) };
  }
}

/** The CLI's exit rule for `run`: 0 only for a match done with births parity and no unexplained
 * round, or a cancelled battle (any reason: the run's goal, a settled battle, holds). */
export function keeperRunSucceeded(r: Pick<KeeperRunReport, 'outcome' | 'parity'>): boolean {
  return (r.outcome === 'done' && r.parity !== null && r.parity.unexplained === 0) || r.outcome === 'cancelled';
}

export async function runKeeper(input: KeeperRunInput, options: KeeperRunOptions): Promise<KeeperRunReport> {
  const { match, chain, state, battle, admitted } = input;
  const { sleep, clockMs } = options;
  const b0 = state.binding;
  if (b0.role !== 'keeper' || b0.battle !== battle || b0.signer !== input.wallet.address || b0.program !== admitted.programAddress
    || b0.genesis !== admitted.genesisHash || b0.journal_sha256 !== match.journalSha256 || b0.births_sha256 !== match.birthsSha256) {
    throw new RunnerRefusal('state', 'the state belongs to another run');
  }
  const pending0 = state.pendingOpen();
  const restored = Object.freeze({ records: state.records.length, pending_open: pending0?.k ?? null, expired: state.expired.size });
  const steps: StepCounts = { start: 0, open: 0, close: 0, resolve: 0, halftime: 0, end: 0, finalize: 0 };
  const late = { max: 0n, open_max: 0n, close_max: 0n };
  const ctx = newSendContext({
    chain, state, wallet: input.wallet, admitted, reviewFingerprint: input.reviewFingerprint, cuPrice: options.cuPrice,
    clockMs, sleep, ...(options.progress ? { progress: options.progress } : {}),
  });
  const counters = ctx.counters;
  /** Lateness counts only for attempts counted sent, with the lateness passed by the step that
   * made the attempt's first counted transmission (a resend counts none). */
  const noteLate = (count: keyof StepCounts, l: bigint | undefined) => {
    if (l === undefined) return;
    if (l > late.max) late.max = l;
    if (count === 'open' && l > late.open_max) late.open_max = l;
    if (count === 'close' && l > late.close_max) late.close_max = l;
  };
  let stalls = 0;
  /** Rounds reported `opened` in this run. */
  const openedSeen = new Set<number>();
  const stalled = (why: string) => {
    stalls += 1;
    if (stalls >= MAX_STALLS) throw new RunnerRefusal('stalled', why);
  };
  const reconciledAt = new Map<string, number>();
  let lastHead: Readonly<{ slot: bigint; blockHeight: bigint }> | null = null;
  const reconcileInFlight = async (force = false) => {
    for (const r of state.records) {
      if (r.packet === null || terminal(r) || state.expired.has(r.id)) continue;
      const last = reconciledAt.get(r.id) ?? -Infinity;
      if (!force && clockMs() - last < (options.reconcileEveryMs ?? RECONCILE_EVERY_MS)) continue;
      reconciledAt.set(r.id, clockMs());
      try {
        await reconcileOperation(state.journal, chain.operations, r.id);
        // An attempt the executor will not ask for again (a close whose window then ended) is
        // still settled here, not reconciled for the rest of the match.
        const now = state.records.find(x => x.id === r.id)!;
        if (lastHead && !terminal(now)) await expireIfGone(ctx, now, lastHead);
      } catch (e) { if (state.broken) throw e; /* else tracking only */ }
    }
  };
  const started = clockMs();
  /** A stop asked for, or the wall bound passed: checked at every step and in every read retry. */
  const stopNow = () => options.shouldStop?.() === true || (options.maxWallMs !== undefined && clockMs() - started > options.maxWallMs);
  let outcome: KeeperRunReport['outcome'] = 'stopped';
  let refusal: KeeperRunReport['refusal'] = null;
  let last: Battle | null = null;
  let bound = true;
  try {
    for (;;) {
      if (stopNow()) { outcome = 'stopped'; break; }
      await reconcileInFlight();
      const read = await readChain(chain, [battle], state.cursor.readSlot, { sleep, shouldStop: stopNow });
      lastHead = { slot: read.finalizedSlot, blockHeight: read.height };
      if (read.accounts[0] === null) {
        // A node that has not seen the battle yet (a fresh floor right after create): a stale read.
        stalled('battle account not visible');
        await sleep(200);
        continue;
      }
      const b = decodeBattle(read, admitted.programAddress);
      last = b;
      state.observe(read.slot);
      const step = nextKeeperStep({
        plan: match.plan, closes: match.closes, battle: b, now: read.now, blockHeight: read.height, binding: match.binding,
        roundsLenSeen: state.cursor.roundsLenSeen, ...(state.pendingOpen() ? { pendingOpen: state.pendingOpen()! } : {}),
      });
      if (step.kind !== 'stale') {
        state.observe(read.slot, b.roundsLen);
        // The players' cue: a round this run sees pickable for the first time, whoever opened it.
        // A round this step closes (a closing event passed, or a planned close is due) is not.
        const planned = step.kind === 'send' ? step.actions[0] : undefined;
        const closing = step.kind === 'close' ? step.rounds : planned?.op === 'close_window' ? [planned.k] : [];
        for (let k = 0; k < b.roundsLen; k++) {
          const r = b.rounds[k];
          // (An applied round's window has ended: resolve_round requires it.)
          if (!r || b.state !== BATTLE_STATE.live || read.now >= r.windowEnd || closing.includes(k) || openedSeen.has(k)) continue;
          openedSeen.add(k);
          options.progress?.({ event: 'opened', round: k });
        }
      }
      let outcomeOfAct: string | null = null;
      switch (step.kind) {
        case 'done':
          outcome = 'done';
          break;
        case 'refuse':
          if (step.reason === 'the battle is cancelled') { outcome = 'cancelled'; break; }
          if (BINDING_REFUSALS.has(step.reason)) bound = false;
          throw new RunnerRefusal(step.reason.startsWith('invalid plan') ? 'plan' : 'chain', step.reason);
        case 'stale':
          stalled('stale reads');
          await sleep(200);
          continue;
        case 'wait': {
          stalls = 0;
          const ms = Number(step.until - read.now) * 1000;
          await sleep(Math.max(100, Math.min(1000, ms)));
          continue;
        }
        case 'start':
          outcomeOfAct = (await act(ctx, 'start', read, c => prepareStartBattle(c, battle), BENIGN.start)).outcome;
          if (outcomeOfAct === 'sent') steps.start += 1;
          break;
        case 'finalize':
          outcomeOfAct = (await act(ctx, 'finalize', read, c => prepareFinalize(c, battle), BENIGN.finalize)).outcome;
          if (outcomeOfAct === 'sent') steps.finalize += 1;
          break;
        case 'close':
          for (const k of step.rounds) {
            const res = await act(ctx, `close-${k}`, read, c => prepareCloseWindow(c, battle, k), BENIGN.close, step.late);
            if (res.outcome === 'sent') {
              steps.close += 1;
              noteLate('close', res.late);
            }
            outcomeOfAct = res.outcome;
          }
          break;
        case 'landing':
        case 'send': {
          const actions = step.kind === 'send' ? step.actions : [match.plan[step.index]!];
          const call = planCall(battle, b, actions);
          // A landing step resends an open already built: its lateness is that open's planned time
          // to now (the first transmission's lateness, whenever it happens).
          const l = step.kind === 'send' ? step.late : read.now - (b.joinDeadline + BigInt(match.plan[step.index]!.at));
          const res = await act(ctx, call.key, read, call.build, call.benign, l);
          outcomeOfAct = res.outcome;
          if (res.outcome === 'sent') {
            steps[call.count] += 1;
            noteLate(call.count, res.late);
          }
          break;
        }
      }
      if (outcome === 'done' || outcome === 'cancelled') break;
      if (outcomeOfAct === 'landed') stalled('landed but not seen'); else if (outcomeOfAct !== 'waiting') stalls = 0;
      await sleep(outcomeOfAct === 'sent' || outcomeOfAct === 'waiting' || outcomeOfAct === 'resent' ? 300 : 150);
    }
  } catch (e) {
    if (!(e instanceof RunnerRefusal)) throw e;
    if (e.category === 'stopped') outcome = 'stopped';
    else {
      outcome = 'refused';
      refusal = Object.freeze({ category: e.category, detail: e.detail });
    }
  }
  // Let the packets sent settle (finalized, failed or proven expired), within a bound.
  const settleUntil = clockMs() + (options.settleMs ?? 60_000);
  for (;;) {
    await reconcileInFlight(true);
    const open = state.records.filter(r => r.packet !== null && !terminal(r) && !state.expired.has(r.id));
    if (open.length === 0 || clockMs() >= settleUntil) break;
    try {
      const head = await chain.finalizedHead();
      // An executed attempt is waited for (finalized), never expired.
      for (const r of open) await expireIfGone(ctx, r, head);
    } catch (e) { if (state.broken) throw e; /* else retry until the bound */ }
    await sleep(400);
  }
  let parity: ParityReport | null = null;
  try {
    const read = await readChain(chain, [battle], state.cursor.readSlot, { sleep, attempts: 50, shouldStop: stopNow });
    last = decodeBattle(read, admitted.programAddress);
  } catch { /* keep the last read */ }
  if (last && bound) parity = compareBirths(match, last);
  await state.save();
  return Object.freeze({
    outcome, refusal, battle, journal_sha256: match.journalSha256, births_sha256: match.birthsSha256,
    cancel_reason: last !== null && last.state === BATTLE_STATE.cancelled ? last.cancelReason : null,
    restored, steps, packets: counters,
    late_s: Object.freeze({ max: late.max.toString(), open_max: late.open_max.toString(), close_max: late.close_max.toString() }),
    skipped: match.skipped.length, parity,
    signatures: Object.freeze(state.records.filter(r => r.packet !== null).map(r => Object.freeze({ id: r.id, signature: packetFields(r).signature, state: r.state, expired: state.expired.has(r.id) }))),
  });
}
