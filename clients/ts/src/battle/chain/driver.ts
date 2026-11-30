/** The keeper's plan executor for one battle. The plan is the driver plan of the match journal
 * (`deriveBirths(...).plan`, owned by plan FP-066): program calls at times `at` in seconds from
 * kickoff (`Battle.join_deadline`). `nextKeeperStep` is pure: the caller reads the chain, acts on
 * the step, and asks again. Steps go strictly in plan order: canonical round order and the births
 * depend on it. What is done is read from the chain, not remembered.
 *
 * The caller's contract:
 * - Read the finalized block height first, then the Battle account and the Clock at confirmed or
 *   finalized commitment, with a minimum context slot no lower than any read before. Pass the
 *   highest `roundsLen` seen so far as `roundsLenSeen`: a read below it is `stale`, read again.
 * - `open_round` is the one call that is not safe to repeat: the program takes its index from the
 *   chain (`k = rounds_len`), so a second packet for it lands a second round. After sending one,
 *   pass it as `pendingOpen` until the chain shows it, or the finalized block height passes its
 *   `lastValidBlockHeight` (then it can never land, and the open may be built again). Until then
 *   the executor answers `landing`: resend the same signed bytes or wait.
 * - Every other call may be rebuilt at once (for example with a higher fee): a duplicate fails on
 *   chain (RoundNotOpen, WindowClosed, WrongHalf, NotLive, NotJoining, NotEnded) and changes nothing.
 * - A step sent after its planned time reports `late` seconds. Late opens move the program's
 *   first-window void away from the plan's `void_hint`; the caller compares the applied rounds with
 *   the births file. Refusals (an invalid plan, the chain disagreeing with it, another journal,
 *   window or delta) stop the run: nothing may be sent after one.
 * - Live early close: the plan closes windows at the reducer's time, which a held batch delays
 *   (journal README §5), but a live keeper must close them at the closing event itself (VAR check,
 *   penalty, feed gap). The caller passes those events as `closes`. A due close then goes ahead of
 *   a waiting batch, an open in flight or the next send: every window still open on chain whose
 *   round was born before the event (cause before it in the feed) is closed. That is the reducer's
 *   set of open rounds at the event, plus rounds an earlier event already answered whose batch is
 *   held for other windows; closing those changes nothing but picks, because such a round is a
 *   first-window void (the program voids by `open_ts`). A refusal, a stale read, start, finalize and
 *   done still come first. One `close_window` per packet; the plan's own `close_window` then counts
 *   as landed. */
import type { Battle } from './generated/accounts/index.js';
import type { Round } from './generated/types/index.js';
import type { ResolveParams } from './keeper.js';

/** `battle_state` and `round_status` in programs/battle/src/state.rs. */
export const BATTLE_STATE = Object.freeze({ joining: 1, live: 2, ended: 3, final: 4, cancelled: 5 });
export const ROUND_STATUS = Object.freeze({ open: 1, applied: 2 });
/** `engine::Reason` (programs/battle/src/engine.rs), stored as `Round.reason` once applied. */
export const ROUND_REASON = Object.freeze({ counted: 1, void: 2, nobodyPicked: 3, everyoneWrong: 4, loneSurvivor: 5 });
/** `state::MATCH_TIMEOUT_SECS`: from `started_at` (at or after kickoff) on, anyone may cancel the
 * battle, so no plan call may be due that late. */
export const MATCH_TIMEOUT_SECS = 7 * 24 * 3600;
/** `state::START_TIMEOUT_SECS`: from the join deadline on, anyone may cancel a battle never started. */
export const START_TIMEOUT_SECS = 3 * 3600;
/** state::MAX_ROUNDS and engine::MAX_OPEN; `cause_seq` is a u16 from 1. */
const MAX_ROUNDS = 24, MAX_OPEN = 4, MAX_SEQ = 0xffff;

/** One planned program call: the shape of the journal's `DriverAction` (FP-066). */
export type KeeperPlanAction =
  | { readonly op: 'open_round'; readonly at: number; readonly k: number; readonly kind: number; readonly team: number; readonly outcomes: number; readonly crosses_half: boolean; readonly cause_seq: number }
  | { readonly op: 'close_window'; readonly at: number; readonly k: number }
  | { readonly op: 'resolve_round'; readonly at: number; readonly k: number; readonly winner: number; readonly event_at: number; readonly answer_half: number; readonly batch: number }
  | { readonly op: 'halftime'; readonly at: number }
  | { readonly op: 'end_match'; readonly at: number };

/** The chain state the executor reads (a decoded `Battle`). */
export type KeeperBattleView = Pick<Battle, 'state' | 'phase' | 'roundsLen' | 'joinDeadline' | 'lastEventTs' | 'lastRoundPlusOne' | 'matchId' | 'windowSecs' | 'deltaSecs'> & { readonly rounds: readonly Round[] };

/** What the plan was derived for: the journal digest and the birth params' window and delta. */
export type KeeperPlanBinding = Readonly<{ matchId: Uint8Array; windowSecs: bigint; deltaSecs: bigint }>;

/** The last `open_round` packet sent for round `k`; it can land until `lastValidBlockHeight`. */
export type KeeperPendingOpen = Readonly<{ k: number; lastValidBlockHeight: bigint }>;

/** A closing event of the journal (`var_start`, `penalty_awarded`, `feed_gap`): its feed `seq` and
 * its time `at` in seconds from kickoff, on the plan's schedule. */
export type KeeperClose = Readonly<{ seq: number; at: number }>;

export type KeeperInput = Readonly<{
  plan: readonly KeeperPlanAction[];
  battle: KeeperBattleView;
  /** Chain clock (unix seconds) of the read. */
  now: bigint;
  /** Finalized block height, read before the Battle account. */
  blockHeight: bigint;
  binding: KeeperPlanBinding;
  roundsLenSeen?: number;
  pendingOpen?: KeeperPendingOpen;
  /** The journal's closing events, in feed order, for the live early close. */
  closes?: readonly KeeperClose[];
}>;

export type KeeperStep =
  /** Nothing to send before chain time `until`; `index` is the next undone plan group. */
  | { readonly kind: 'wait'; readonly index: number; readonly until: bigint }
  /** Send these actions now as one packet (one action, or one resolve batch); `late` seconds after plan. */
  | { readonly kind: 'send'; readonly index: number; readonly actions: readonly KeeperPlanAction[]; readonly late: bigint }
  /** Close these rounds' windows now, one `close_window` per packet (a duplicate the program
   * refuses with WindowClosed or RoundNotOpen is done): a closing event passed while they are open
   * on chain; `late` seconds after the event (or after the round's planned open). */
  | { readonly kind: 'close'; readonly rounds: readonly number[]; readonly late: bigint }
  /** The open sent for round `k` can still land: resend the same bytes or wait; do not rebuild. */
  | { readonly kind: 'landing'; readonly index: number; readonly k: number; readonly lastValidBlockHeight: bigint }
  /** The read is older than one seen before: read again. */
  | { readonly kind: 'stale' }
  /** Send `start_battle` (anyone): the join deadline passed. */
  | { readonly kind: 'start' }
  /** Send `finalize` (anyone): full time is recorded. */
  | { readonly kind: 'finalize' }
  /** The battle is final; nothing is left to send. */
  | { readonly kind: 'done' }
  /** The plan is invalid, the chain disagrees with it, or the battle cannot go on; send nothing. */
  | { readonly kind: 'refuse'; readonly index: number; readonly reason: string };

type Group = { index: number; actions: KeeperPlanAction[]; opensBefore: number };
type Refusal = { index: number; reason: string };

/** Plan actions grouped into packets (a resolve batch is one group, any other action its own),
 * each with the number of rounds the plan opens before it. */
function groups(plan: readonly KeeperPlanAction[]): Group[] {
  const out: Group[] = [];
  let opens = 0;
  plan.forEach((a, index) => {
    const last = out[out.length - 1]?.actions[0];
    if (a.op === 'resolve_round' && last?.op === 'resolve_round' && last.batch === a.batch) out[out.length - 1]!.actions.push(a);
    else out.push({ index, actions: [a], opensBefore: opens });
    if (a.op === 'open_round') opens += 1;
  });
  return out;
}

const safe = (n: unknown): n is number => typeof n === 'number' && Number.isSafeInteger(n);

/** A plan time (`at`, `event_at`): whole seconds from kickoff, due before the match timeout. */
function badTime(t: unknown): string | null {
  if (!safe(t) || t < 0) return 'times are whole seconds from kickoff';
  return t < MATCH_TIMEOUT_SECS ? null : 'a call after the match timeout';
}

/** The closing events: u16 feed numbers from 1, strictly increasing, at plan times in order. */
function badCloses(closes: readonly KeeperClose[]): string | null {
  let seq = 0, at = 0;
  for (const c of closes) {
    if (!safe(c.seq) || c.seq <= seq || c.seq > MAX_SEQ) return 'closing events out of order or range';
    const t = badTime(c.at);
    if (t) return t;
    if (c.at < at) return 'closing events out of order or range';
    seq = c.seq; at = c.at;
  }
  return null;
}

/** The plan against the program's rules it can be checked against without the chain. */
function invalid(gs: readonly Group[], closes?: readonly KeeperClose[]): Refusal | null {
  const outcomes = new Map<number, number>(), crosses = new Map<number, boolean>(), causes = new Map<number, number>(), resolved = new Set<number>();
  let half = 1, last: [number, number] = [-Infinity, -1];
  if (closes) {
    const c = badCloses(closes);
    if (c) return { index: 0, reason: 'invalid plan: ' + c };
  }
  for (const g of gs) {
    const a = g.actions[0]!, bad = (reason: string): Refusal => ({ index: g.index, reason: 'invalid plan: ' + reason });
    if (half === 3) return bad('a call after full time');
    for (const x of g.actions) {
      // Before any BigInt: a fraction or NaN would throw, a far time would outlive the battle.
      const t = badTime(x.at) ?? (x.op === 'resolve_round' ? badTime(x.event_at) : null);
      if (t) return bad(t);
      if ('k' in x && !safe(x.k)) return bad('round fields');
      if (x.op === 'resolve_round' && !(safe(x.winner) && safe(x.answer_half) && safe(x.batch))) return bad(`round ${x.k} fields`);
    }
    switch (a.op) {
      case 'open_round':
        if (a.k !== g.opensBefore || a.k >= MAX_ROUNDS) return bad(`round ${a.k} out of order or range`);
        if (!(a.outcomes === 2 || a.outcomes === 3)) return bad(`round ${a.k} outcomes`);
        if (![0, 1, 2].includes(a.kind) || ![0, 1, 2].includes(a.team)) return bad(`round ${a.k} kind or team`);
        if (!safe(a.cause_seq) || a.cause_seq < 1 || a.cause_seq > MAX_SEQ) return bad(`round ${a.k} cause seq`);
        if (typeof a.crosses_half !== 'boolean') return bad(`round ${a.k} fields`);
        outcomes.set(a.k, a.outcomes); crosses.set(a.k, a.crosses_half); causes.set(a.k, a.cause_seq);
        if (outcomes.size - resolved.size > MAX_OPEN) return bad('more than four rounds open');
        break;
      case 'close_window':
        if (!outcomes.has(a.k) || resolved.has(a.k)) return bad(`closes round ${a.k}, which is not open`);
        // With the closing events given, every planned close must come from one of them (after the
        // round's cause, not later than the close). One way only: an event the caller lists in
        // excess, or a missing kind another listed event happens to explain, is not detected here.
        if (closes && !closes.some(c => c.at <= a.at && c.seq > causes.get(a.k)!)) return bad(`close_window of round ${a.k} has no closing event`);
        break;
      case 'resolve_round':
        if (g.actions.length > MAX_OPEN) return bad('a batch of more than four');
        for (const x of g.actions) {
          if (x.op !== 'resolve_round') return bad('a batch holds only resolves');
          if (!outcomes.has(x.k) || resolved.has(x.k)) return bad(`resolves round ${x.k}, which is not open`);
          if (x.winner < 0 || x.winner > outcomes.get(x.k)!) return bad(`winner of round ${x.k}`);
          if (x.answer_half !== half) return bad(`round ${x.k} answered in the other half`);
          if (!(x.event_at > last[0] || (x.event_at === last[0] && x.k > last[1]))) return bad(`round ${x.k} out of canonical order`);
          last = [x.event_at, x.k];
          resolved.add(x.k);
        }
        break;
      case 'halftime':
        if (half !== 1) return bad('a second halftime');
        for (const [k, c] of crosses) if (!c && !resolved.has(k)) return bad(`round ${k} is open at halftime`);
        half = 2;
        break;
      case 'end_match':
        if (half !== 2) return bad('full time before halftime');
        if (resolved.size !== outcomes.size) return bad('rounds open at full time');
        half = 3;
        break;
      default:
        return bad('an unknown call');
    }
  }
  return half === 3 ? null : { index: gs.length === 0 ? 0 : gs[gs.length - 1]!.index, reason: 'invalid plan: no full time' };
}

/** The plan's refusal, or null: the checks `nextKeeperStep` runs first, for an offline check. */
export function checkKeeperPlan(plan: readonly KeeperPlanAction[], closes?: readonly KeeperClose[]): Readonly<{ index: number; reason: string }> | null {
  return invalid(groups(plan), closes);
}

const seconds = (n: number) => BigInt(n);
const sameBytes = (a: ArrayLike<number>, b: ArrayLike<number>) => a.length === b.length && Array.from(a).every((x, i) => x === b[i]);

/** The resolve calls of a batch, with event times on the chain clock. */
export function resolveParams(battle: Pick<KeeperBattleView, 'joinDeadline'>, actions: readonly KeeperPlanAction[]): ResolveParams[] {
  return actions.map(a => {
    if (a.op !== 'resolve_round') throw new Error('Battle keeper plan: a batch holds only resolves');
    return { round: a.k, winner: a.winner, eventTs: battle.joinDeadline + seconds(a.event_at), answerHalf: a.answer_half };
  });
}

function round(b: KeeperBattleView, k: number): Round | undefined {
  return k < b.roundsLen ? b.rounds[k] : undefined;
}

/** Whether the chain round is the one the plan opens. */
function sameRound(r: Round, a: Extract<KeeperPlanAction, { op: 'open_round' }>): boolean {
  return r.kind === a.kind && r.team === a.team && r.outcomes === a.outcomes && (r.crossesHalf !== 0) === a.crosses_half && r.causeSeq === a.cause_seq;
}

/** Whether a group is already on chain; a refusal string when the chain contradicts the plan. */
function landed(g: Group, b: KeeperBattleView, now: bigint): boolean | string {
  const a = g.actions[0]!;
  switch (a.op) {
    case 'open_round': {
      const r = round(b, a.k);
      if (!r) return false;
      return sameRound(r, a) || `round ${a.k} on chain differs from the plan`;
    }
    case 'close_window': {
      const r = round(b, a.k);
      if (!r) return `round ${a.k} to close is not open on chain`;
      return r.status !== ROUND_STATUS.open || r.windowEnd <= now;
    }
    case 'resolve_round': {
      const rounds = g.actions.map(x => round(b, x.op === 'resolve_round' ? x.k : -1));
      if (rounds.some(r => !r)) return 'a resolved round is not open on chain';
      const done = rounds.filter(r => r!.status === ROUND_STATUS.applied).length;
      if (done === rounds.length) return true;
      if (done > 0) return 'a resolve batch is partly applied';
      return false;
    }
    case 'halftime':
      return b.phase === 2;
    case 'end_match':
      return b.state === BATTLE_STATE.ended || b.state === BATTLE_STATE.final;
  }
}

/** What the keeper does next for the plan on the battle (see the module comment). */
export function nextKeeperStep(input: KeeperInput): KeeperStep {
  const gs = groups(input.plan);
  const bad = invalid(gs, input.closes);
  if (bad) return { kind: 'refuse', ...bad };
  const base = planStep(input, gs);
  const { battle: b, now, closes } = input;
  if (!closes || closes.length === 0 || b.state !== BATTLE_STATE.live) return base;
  if (base.kind !== 'wait' && base.kind !== 'landing' && base.kind !== 'send') return base;
  const opens = gs.flatMap(g => g.actions[0]!.op === 'open_round' ? [{ index: g.index, a: g.actions[0] as Extract<KeeperPlanAction, { op: 'open_round' }> }] : []);
  const rounds: number[] = [];
  let late = 0n, anyOpen = false;
  for (let k = 0; k < b.roundsLen; k++) {
    const r = b.rounds[k]!;
    if (r.status !== ROUND_STATUS.open || r.windowEnd <= now) continue;
    anyOpen = true;
    const o = opens[k];
    // Defensive: the plan scan or the pending check refuses extra rounds before this.
    if (!o) return { kind: 'refuse', index: input.plan.length, reason: 'the chain has rounds the plan did not open' };
    // The plan scan checks this too, but not while an open is landing: never close a foreign round.
    if (!sameRound(r, o.a)) return { kind: 'refuse', index: o.index, reason: `round ${k} on chain differs from the plan` };
    const p = o.a;
    // The first closing event after the round's cause that has passed by the chain clock.
    let at: bigint | undefined;
    for (const c of closes) {
      const t = b.joinDeadline + seconds(c.at);
      if (c.seq > r.causeSeq && t <= now && (at === undefined || t < at)) at = t;
    }
    if (at === undefined) continue;
    rounds.push(k);
    const since = now - (at > b.joinDeadline + seconds(p.at) ? at : b.joinDeadline + seconds(p.at));
    if (since > late) late = since;
  }
  if (rounds.length > 0) return { kind: 'close', rounds, late };
  if (base.kind === 'wait' && anyOpen) {
    // Wake for the next closing event while a window is open.
    const next = closes.map(c => b.joinDeadline + seconds(c.at)).find(t => t > now);
    if (next !== undefined && next < base.until) return { ...base, until: next };
  }
  return base;
}

/** The plan's own next step, without the live early close. */
function planStep(input: KeeperInput, gs: readonly Group[]): KeeperStep {
  const { plan, battle: b, now, binding } = input;
  if (!sameBytes(b.matchId, binding.matchId)) return { kind: 'refuse', index: 0, reason: 'the battle is bound to another journal' };
  if (b.windowSecs !== binding.windowSecs || b.deltaSecs !== binding.deltaSecs) return { kind: 'refuse', index: 0, reason: 'the battle has another window or delta than the plan' };
  if (input.roundsLenSeen !== undefined && b.roundsLen < input.roundsLenSeen) return { kind: 'stale' };
  if (b.state === BATTLE_STATE.cancelled) return { kind: 'refuse', index: 0, reason: 'the battle is cancelled' };
  if (b.state === BATTLE_STATE.joining) return now < b.joinDeadline ? { kind: 'wait', index: 0, until: b.joinDeadline } : { kind: 'start' };
  const pending = input.pendingOpen;
  if (pending && b.roundsLen <= pending.k) {
    const g = gs.find(x => x.actions[0]!.op === 'open_round' && x.opensBefore === pending.k);
    if (!g) return { kind: 'refuse', index: 0, reason: `the pending open of round ${pending.k} is not in the plan` };
    // Not visible yet: it can still land, or this read is behind it.
    if (input.blockHeight <= pending.lastValidBlockHeight) return { kind: 'landing', index: g.index, k: pending.k, lastValidBlockHeight: pending.lastValidBlockHeight };
    if (b.roundsLen < pending.k) return { kind: 'stale' };
  }
  for (const g of gs) {
    const done = landed(g, b, now);
    if (typeof done === 'string') return { kind: 'refuse', index: g.index, reason: done };
    if (done) continue;
    // The first undone group: the chain holds exactly the rounds the plan opened before it.
    if (b.roundsLen !== g.opensBefore) return { kind: 'refuse', index: g.index, reason: 'the chain has rounds the plan did not open' };
    if (b.state !== BATTLE_STATE.live) return { kind: 'refuse', index: g.index, reason: 'the battle is not live' };
    const a = g.actions[0]!;
    const planned = b.joinDeadline + seconds(a.at);
    let due = planned;
    if (a.op === 'resolve_round') {
      // resolve_round needs now >= window_end (WindowOpen), event_ts <= now, the battle's half,
      // and (event_ts, round) after the last applied round (EventTimeOutOfOrder).
      const params = resolveParams(b, g.actions);
      for (const p of params) {
        const r = round(b, p.round)!;
        if (r.windowEnd > due) due = r.windowEnd;
        if (p.eventTs > due) due = p.eventTs;
      }
      const first = params[0]!;
      if (first.answerHalf !== b.phase) return { kind: 'refuse', index: g.index, reason: 'the batch answers another half' };
      const after = first.eventTs > b.lastEventTs || (first.eventTs === b.lastEventTs && first.round + 1 > b.lastRoundPlusOne);
      if (!after) return { kind: 'refuse', index: g.index, reason: 'the batch is behind the last applied round' };
    }
    if (now < due) return { kind: 'wait', index: g.index, until: due };
    return { kind: 'send', index: g.index, actions: g.actions, late: now - planned };
  }
  if (b.state === BATTLE_STATE.final) return { kind: 'done' };
  if (b.state === BATTLE_STATE.ended) return { kind: 'finalize' };
  return { kind: 'refuse', index: plan.length, reason: 'the battle is not at full time after the plan' };
}
