// What the Battle screen shows, derived from one source state (FP-066 design 2.4). Pure: the same
// snapshot, operations, journal and wall time always give the same UiState. Rows of the design
// table are evaluated top-down:
//   unavailable / stale > cancelled > final_* > ended > live > join_closed / awaiting_start >
//   joining > joined_waiting > not_joined
// Inside `live`, each open round card is round_open / round_closing / window_closed, applied
// rounds are round_applied history rows, and the page focus is what the open cards mean for this
// player (`liveFocus`: pick now, sending, locked, too late, watching, out), else awaiting the
// answer, else halftime, else between_rounds; an out player also gets the `out` overlay.
import {chainNowMs, pickable, PICK_GUARD_S, remainingMs} from './chain-clock';
import {eventText, journalMatchesBattle, matchBirths, reveal, roundText, type JournalView, type Reveal} from './journal-view';
import {livesHistory, livesNow, type ReplayedStep} from './lives';
import {MAX_LIVES, START_LIVES, split, type Reason} from './rules';
import {
  BATTLE_STATE,
  HALFTIME_STEP,
  ROUND_STATUS,
  type BattleAccount,
  type BattleSnapshot,
  type BattleSource,
  type EntryAccount,
  type OpView,
  type SourceKind,
  type SourceState,
} from '../source/types';

/** A survivor may press the permissionless Finalize this long after full time (Q8 default). */
export const FINALIZE_AFTER_S = 30;

export type CardState = 'round_open' | 'round_closing' | 'window_closed';
export type PickBlock = 'stale' | 'spectator' | 'out' | 'picked' | 'sending' | 'closed' | 'closing';
/** Tickets per outcome (Round.tally). */
export type Tally = readonly number[];

export type RoundCard = Readonly<{
  k: number;
  kind: number;
  team: number;
  outcomes: number;
  title: string;
  labels: readonly string[];
  /** The journal event that opened the round (e.g. `Goal England 12′`), null without a matched journal. */
  cause: string | null;
  windowEnd: bigint;
  remainingMs: number;
  state: CardState;
  /** The player's pick (1-based), 0 = none yet: a skip counts as the round majority. */
  myPick: number;
  canPick: boolean;
  blocked: PickBlock | null;
  /** Hidden while the window is open (Q4 default), shown once it closed. */
  tally: Tally | null;
}>;

export type AppliedRow = Readonly<{
  kind: 'round_applied';
  index: number;
  k: number;
  title: string;
  labels: readonly string[];
  /** Journal events that opened and answered the round, null without a matched journal. */
  cause: string | null;
  answer: string | null;
  winner: number;
  majority: number;
  reason: Reason;
  fee: bigint;
  tally: Tally;
  /** The player's own pick (0 = skipped), null for a spectator. */
  myPick: number | null;
  /**
   * The player had no life left before this round: not in it (engine::replay_round skips an out
   * player and the histogram holds only the alive), so it has no effective pick and no life to lose.
   */
  wasOut: boolean;
  /** Own pick or, when skipped, the majority; null for a spectator, an out player or when nobody picked. */
  myEffective: number | null;
  lifeLost: boolean | null;
  /** The round gave this player its bonus life (lives 1 to 2), null for a spectator or an out player. */
  lifeGained: boolean | null;
  /** Round.bonus: the counted second-half round gave its own pickers of the answer a life (rule s1_h2). */
  bonus: boolean;
  /** Players (wallets) knocked out by this round, null when unknown (applied before the page loaded). */
  knockedOut: number | null;
}>;
export type HistoryRow = AppliedRow | Readonly<{kind: 'halftime'; index: number}>;

export type PlayerView =
  | Readonly<{kind: 'spectator'}>
  | Readonly<{
      kind: 'entered';
      /** The entry's tickets: every pick and life of the entry is every ticket's. */
      tickets: number;
      lives: number;
      /** Life pips to draw: one, two while the player holds a bonus life (never more than MAX_LIVES). */
      maxLives: 1 | 2;
      out: boolean;
      outAtRound: number | null;
      claimed: boolean;
      refunded: boolean;
    }>;

export type JournalStatus = 'none' | 'matched' | 'mismatch';

export type BattleView = Readonly<{
  source: SourceKind;
  battleAddress: string;
  /** Battle.state (BATTLE_STATE) and whether the battle started (pot taken from the entries). */
  state: number;
  started: boolean;
  chainNowMs: number;
  /** Players (wallets) joined and alive: Battle.players, Battle.alive_wallets. */
  players: number;
  alive: number;
  /** Tickets bought and alive: Battle.tickets, Battle.alive (money and the split count tickets). */
  tickets: number;
  aliveTickets: number;
  minPlayers: number;
  entryAmount: bigint;
  /** Battle.pot once started; before the start (pot is still 0 on chain) the tickets bought, tickets x entry. */
  pot: bigint;
  feeTotal: bigint;
  half: number;
  joinDeadline: bigint;
  joinRemainingMs: number;
  player: PlayerView;
  /** Open rounds sorted by window_end (up to MAX_OPEN). */
  rounds: readonly RoundCard[];
  /** Applied steps in order. */
  history: readonly HistoryRow[];
  journal: JournalStatus;
  teams: readonly [string, string] | null;
  reveal: Reveal | null;
}>;

/**
 * The live page focus from the player's side. While a pick window is open: `round_open` (a card
 * this player can pick), `pick_sending`, `round_closing` (no pick and past the cutoff),
 * `pick_locked` (every card in its window already picked), `watching` (spectator) or `out`.
 * Otherwise `window_closed` (awaiting an answer), `halftime` or `between_rounds`.
 */
export type LiveFocus =
  | 'round_open' | 'pick_sending' | 'round_closing' | 'pick_locked' | 'watching' | 'out'
  | 'window_closed' | 'halftime' | 'between_rounds';

export type UiState =
  | Readonly<{kind: 'loading'}>
  | Readonly<{kind: 'unavailable'; error: string; view: BattleView | null}>
  | Readonly<{kind: 'stale'; view: BattleView}>
  | Readonly<{kind: 'cancelled'; view: BattleView; reason: number; refund: bigint | null; refunded: boolean; pending: boolean}>
  /** `prize`: the player's prize, prize per ticket x its tickets. */
  | Readonly<{kind: 'final_claim'; view: BattleView; prize: bigint; pending: boolean}>
  | Readonly<{kind: 'final_claimed'; view: BattleView; prize: bigint}>
  /** `prize`: Battle.prize, the prize per surviving ticket. */
  | Readonly<{kind: 'final_out' | 'final_watch'; view: BattleView; prize: bigint}>
  | Readonly<{kind: 'ended'; view: BattleView; estimate: bigint | null; finalizeAvailable: boolean; pending: boolean}>
  | Readonly<{kind: 'live'; view: BattleView; focus: LiveFocus; overlay: 'out' | null; lastApplied: AppliedRow | null}>
  | Readonly<{kind: 'join_closed' | 'awaiting_start'; view: BattleView; willCancel: boolean}>
  | Readonly<{kind: 'joining' | 'joined_waiting'; view: BattleView}>
  | Readonly<{kind: 'not_joined'; view: BattleView}>;

export type UiKind = UiState['kind'];

/** Round index -> players (wallets) knocked out, from consecutive snapshots (`trackEliminations`). */
export type Eliminations = ReadonlyMap<number, number>;

export type DeriveInput = Readonly<{
  state: SourceState;
  nowMs: number;
  ops?: readonly OpView[];
  journal?: JournalView | null;
  eliminations?: Eliminations;
  guardS?: number;
  finalizeAfterS?: number;
}>;

/**
 * Per-round knock-outs are only in the RoundApplied log, so the screen takes the alive-wallets diff
 * when exactly one round step was applied between two snapshots. Rounds applied before the first
 * snapshot, or several at once, stay unknown.
 */
export function trackEliminations(prev: Eliminations, before: BattleAccount | null, after: BattleAccount): Eliminations {
  if (!before || after.stepsLen !== before.stepsLen + 1) return prev;
  const step = after.steps[before.stepsLen]!;
  if (step === HALFTIME_STEP || after.aliveWallets > before.aliveWallets) return prev;
  const next = new Map(prev);
  next.set(step, before.aliveWallets - after.aliveWallets);
  return next;
}

/** Eliminations as an external store: every source state is seen, not only the rendered ones. */
export type EliminationsStore = Readonly<{get(): Eliminations; subscribe(listener: () => void): () => void; dispose(): void}>;

const battleOf = (state: SourceState): BattleAccount | null => (state.status === 'ready' ? state.snapshot.battle : null);

/**
 * Follows `source` from now on and applies trackEliminations to each consecutive pair of battle
 * accounts it publishes, so a source that publishes after every applied step (the MODEL source)
 * gives exact per-round knock-outs, while a poll that skips steps leaves those rounds unknown.
 */
export function eliminationsStore(source: Pick<BattleSource, 'getState' | 'subscribe'>): EliminationsStore {
  let before = battleOf(source.getState());
  let map: Eliminations = new Map();
  const listeners = new Set<() => void>();
  const off = source.subscribe(() => {
    const after = battleOf(source.getState());
    if (!after || after === before) return;
    const next = trackEliminations(map, before, after);
    before = after;
    if (next === map) return;
    map = next;
    for (const l of [...listeners]) l();
  });
  return Object.freeze({
    get: () => map,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    dispose() {
      off();
      listeners.clear();
    },
  });
}

const ms = (seconds: bigint): number => Number(seconds) * 1000;

function pending(ops: readonly OpView[], action: OpView['action'], round: number | null = null): OpView | undefined {
  return ops.find(o => o.status === 'pending' && o.action === action && (round === null || o.round === round));
}

function playerView(entry: EntryAccount | null, battle: BattleAccount, history: readonly ReplayedStep[] | null): PlayerView {
  if (!entry || !history) return {kind: 'spectator'};
  const lives = livesNow(entry, battle);
  const out = history.find(s => s.livesBefore > 0 && s.livesAfter === 0);
  const maxLives = lives >= MAX_LIVES ? MAX_LIVES : START_LIVES;
  return {kind: 'entered', tickets: entry.tickets, lives, maxLives, out: lives === 0, outAtRound: out?.round ?? null, claimed: entry.claimed, refunded: entry.refunded};
}

function buildView(snapshot: BattleSnapshot, input: DeriveInput, frozen: boolean): BattleView {
  const {battle: b, entry} = snapshot;
  const ops = input.ops ?? [];
  const guardS = input.guardS ?? PICK_GUARD_S;
  const now = chainNowMs(snapshot.clock, input.nowMs);
  const history = entry ? livesHistory(entry, b) : null;
  const player = playerView(entry, b, history);

  const journal = input.journal ?? null;
  const usable = journal && journalMatchesBattle(journal, b) ? journal : null;
  const births = usable ? matchBirths(usable, b) : null;
  const journalStatus: JournalStatus = !journal ? 'none' : births ? 'matched' : 'mismatch';
  const teams = births && usable ? usable.journal.teams : null;
  const text = (k: number) => {
    const r = b.rounds[k]!;
    return roundText(r.kind, r.team, r.outcomes, teams ?? undefined);
  };
  // Causes of opened rounds and answers of applied rounds are within the reveal (design 4.5).
  const event = (seq: number | undefined) => {
    const e = seq === undefined || !usable || !teams ? undefined : usable.journal.events[seq - 1];
    return e && teams ? eventText(e, teams) : null;
  };

  const rounds: RoundCard[] = [];
  for (let k = 0; k < b.roundsLen; k += 1) {
    const r = b.rounds[k]!;
    if (r.status !== ROUND_STATUS.open) continue;
    const left = remainingMs(r.windowEnd, now);
    const state: CardState = left <= 0 ? 'window_closed' : pickable(r.windowEnd, now, guardS) ? 'round_open' : 'round_closing';
    const confirmed = ops.find(o => o.action === 'pick' && o.round === k && o.status === 'confirmed');
    const myPick = entry?.picks[k] || confirmed?.outcome || 0;
    const blocked: PickBlock | null =
      frozen ? 'stale'
      : player.kind === 'spectator' ? 'spectator'
      : player.out ? 'out'
      : myPick !== 0 ? 'picked'
      : pending(ops, 'pick', k) ? 'sending'
      : state === 'window_closed' ? 'closed'
      : state === 'round_closing' ? 'closing'
      : null;
    rounds.push({
      k, kind: r.kind, team: r.team, outcomes: r.outcomes, ...text(k), cause: event(births?.[k]?.cause_seq), windowEnd: r.windowEnd, remainingMs: left, state, myPick,
      canPick: state === 'round_open' && blocked === null, blocked, tally: state === 'window_closed' ? r.tally : null,
    });
  }
  rounds.sort((x, y) => (x.windowEnd < y.windowEnd ? -1 : x.windowEnd > y.windowEnd ? 1 : x.k - y.k));

  const rows: HistoryRow[] = [];
  for (let index = 0; index < b.stepsLen; index += 1) {
    const k = b.steps[index]!;
    if (k === HALFTIME_STEP) {
      rows.push({kind: 'halftime', index});
      continue;
    }
    const r = b.rounds[k]!;
    const step = history?.[index];
    const myPick = entry ? entry.picks[k] ?? 0 : null;
    const wasOut = step !== undefined && step.livesBefore === 0;
    rows.push({
      kind: 'round_applied', index, k, ...text(k), cause: event(births?.[k]?.cause_seq), answer: event(births?.[k]?.answer_seq), winner: r.winner, majority: r.majority, reason: r.reason as Reason, fee: r.fee, tally: r.tally,
      myPick, wasOut, myEffective: myPick === null || wasOut ? null : myPick || r.majority || null,
      lifeLost: step && !wasOut ? step.livesAfter < step.livesBefore : null,
      lifeGained: step && !wasOut ? step.livesAfter > step.livesBefore : null, bonus: r.bonus !== 0, knockedOut: input.eliminations?.get(k) ?? null,
    });
  }

  const beforeStart = b.state === BATTLE_STATE.joining || (b.state === BATTLE_STATE.cancelled && b.startedAt === 0n);
  return {
    source: snapshot.source, battleAddress: snapshot.battleAddress, state: b.state, started: !beforeStart, chainNowMs: now,
    players: b.players, alive: b.aliveWallets, tickets: b.tickets, aliveTickets: b.alive, minPlayers: b.minPlayers, entryAmount: b.entryAmount,
    pot: beforeStart ? BigInt(b.tickets) * b.entryAmount : b.pot, feeTotal: b.feeTotal, half: b.phase,
    joinDeadline: b.joinDeadline, joinRemainingMs: remainingMs(b.joinDeadline, now),
    player, rounds, history: rows, journal: journalStatus, teams,
    reveal: births && usable ? reveal(usable, b, births) : null,
  };
}

/**
 * What the open rounds mean for this player, so the headline (and the status region that speaks
 * it) never tells a spectator, an out player or a player whose pick is in to "pick now".
 */
export function liveFocus(view: Pick<BattleView, 'rounds' | 'player'>, halftimeLast: boolean): LiveFocus {
  const inWindow = view.rounds.filter(r => r.state !== 'window_closed');
  if (inWindow.length > 0) {
    if (view.player.kind === 'spectator') return 'watching';
    if (view.player.out) return 'out';
    if (inWindow.some(r => r.canPick)) return 'round_open';
    if (inWindow.some(r => r.blocked === 'sending')) return 'pick_sending';
    if (inWindow.some(r => r.blocked === 'closing')) return 'round_closing';
    return 'pick_locked';
  }
  if (view.rounds.length > 0) return 'window_closed';
  return halftimeLast ? 'halftime' : 'between_rounds';
}

export function derive(input: DeriveInput): UiState {
  const {state} = input;
  if (state.status === 'loading') return {kind: 'loading'};
  if (state.status === 'error') return {kind: 'unavailable', error: state.error, view: state.last ? buildView(state.last, input, true) : null};
  if (state.stale) return {kind: 'stale', view: buildView(state.snapshot, input, true)};

  const view = buildView(state.snapshot, input, false);
  const {battle: b} = state.snapshot;
  const ops = input.ops ?? [];
  const p = view.player;
  switch (b.state) {
    case BATTLE_STATE.cancelled: {
      const entered = p.kind === 'entered';
      // logic::refund pays entry_amount x the entry's tickets.
      return {kind: 'cancelled', view, reason: b.cancelReason, refund: entered && !p.refunded ? b.entryAmount * BigInt(p.tickets) : null, refunded: entered && p.refunded, pending: !!pending(ops, 'refund')};
    }
    case BATTLE_STATE.final: {
      if (p.kind === 'spectator') return {kind: 'final_watch', view, prize: b.prize};
      if (p.out) return {kind: 'final_out', view, prize: b.prize};
      // logic::claim_prize pays the prize per surviving ticket x the entry's tickets.
      const mine = b.prize * BigInt(p.tickets);
      return p.claimed ? {kind: 'final_claimed', view, prize: mine} : {kind: 'final_claim', view, prize: mine, pending: !!pending(ops, 'claim')};
    }
    case BATTLE_STATE.ended: {
      const survivor = p.kind === 'entered' && !p.out;
      const due = view.chainNowMs >= ms(b.endedAt + BigInt(input.finalizeAfterS ?? FINALIZE_AFTER_S));
      // Estimate per surviving ticket: Battle.alive counts tickets (engine::split).
      return {kind: 'ended', view, estimate: split(b.pot, b.alive)?.prize ?? null, finalizeAvailable: survivor && due, pending: !!pending(ops, 'finalize')};
    }
    case BATTLE_STATE.live: {
      const last = b.stepsLen > 0 ? b.steps[b.stepsLen - 1]! : null;
      const focus = liveFocus(view, last === HALFTIME_STEP);
      const lastApplied = [...view.history].reverse().find((h): h is AppliedRow => h.kind === 'round_applied') ?? null;
      return {kind: 'live', view, focus, overlay: p.kind === 'entered' && p.out ? 'out' : null, lastApplied};
    }
    case BATTLE_STATE.joining:
      if (view.chainNowMs >= ms(b.joinDeadline)) return {kind: p.kind === 'entered' ? 'awaiting_start' : 'join_closed', view, willCancel: b.players < b.minPlayers};
      if (pending(ops, 'join')) return {kind: 'joining', view};
      return p.kind === 'entered' ? {kind: 'joined_waiting', view} : {kind: 'not_joined', view};
    default:
      return {kind: 'unavailable', error: `Unknown battle state ${b.state}`, view: buildView(state.snapshot, input, true)};
  }
}
