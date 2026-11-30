/** fp-battle-journal-v1: match facts for one Battle, and the round births derived from them (README.md). */
export const JOURNAL_SCHEMA = 'fp-battle-journal-v1';
export const BIRTHS_SCHEMA = 'fp-battle-births-v1';
export const CLOCK_CONVENTION = 'H1 from 0; H2 kickoff at 2700; minute label m+k ends at (m+k)*60';
/** Second-half kickoff on the journal clock, and the earliest whistles. */
export const H2_KICKOFF_S = 2700;
export const FULL_TIME_MIN_S = 5400;
export const MAX_JOURNAL_BYTES = 262_144;
export const MAX_EVENTS = 1024;

/** 1 = home (teams[0]), 2 = away (teams[1]); the program's team codes. */
export type Team = 1 | 2;
export type Half = 1 | 2;
export type Evidence = 'model' | 'public-reconstruction';
export type Precision = 'minute' | 'second';

type EventBase<K extends string> = {
  readonly seq: number;
  readonly half: Half;
  readonly clock_s: number;
  readonly label: string;
  readonly kind: K;
};
export type KickoffEvent = EventBase<'kickoff'>;
export type HalfTimeEvent = EventBase<'half_time'>;
export type FullTimeEvent = EventBase<'full_time'>;
/** The credited team: an own goal is already resolved to the team that benefits. */
export type GoalEvent = EventBase<'goal'> & { readonly team: Team };
/** The carded team. */
export type RedCardEvent = EventBase<'red_card'> & { readonly team: Team };
/** A VAR check of the goal or red card with seq `ref`. */
export type VarStartEvent = EventBase<'var_start'> & { readonly ref: number };
export type VarEndEvent = EventBase<'var_end'> & { readonly ref: number; readonly decision: 'stands' | 'overturned' };
/** The team awarded the penalty. */
export type PenaltyAwardedEvent = EventBase<'penalty_awarded'> & { readonly team: Team };
/** The feed is out until `until_clock_s` (same half). */
export type FeedGapEvent = EventBase<'feed_gap'> & { readonly until_clock_s: number };
export type JournalEvent =
  | KickoffEvent
  | HalfTimeEvent
  | FullTimeEvent
  | GoalEvent
  | RedCardEvent
  | VarStartEvent
  | VarEndEvent
  | PenaltyAwardedEvent
  | FeedGapEvent;
export type EventKind = JournalEvent['kind'];

export type Journal = {
  readonly schema: typeof JOURNAL_SCHEMA;
  readonly journal_id: string;
  readonly evidence: Evidence;
  /** `sha256` is null only for a synthetic MODEL journal (`ref` starts with `synthetic:`). */
  readonly source: { readonly ref: string; readonly sha256: string | null };
  readonly teams: readonly [string, string];
  readonly clock: { readonly unit: 's'; readonly precision: Precision; readonly convention: typeof CLOCK_CONVENTION };
  readonly events: readonly JournalEvent[];
};

/** Canonical key order: the validator refuses any other order, so equal facts have equal bytes. */
export const JOURNAL_KEYS = ['schema', 'journal_id', 'evidence', 'source', 'teams', 'clock', 'events'] as const;
export const SOURCE_KEYS = ['ref', 'sha256'] as const;
export const CLOCK_KEYS = ['unit', 'precision', 'convention'] as const;
export const EVENT_BASE_KEYS = ['seq', 'half', 'clock_s', 'label', 'kind'] as const;
export const EVENT_EXTRA_KEYS: { readonly [K in EventKind]: readonly string[] } = {
  kickoff: [],
  half_time: [],
  full_time: [],
  goal: ['team'],
  red_card: ['team'],
  var_start: ['ref'],
  var_end: ['ref', 'decision'],
  penalty_awarded: ['team'],
  feed_gap: ['until_clock_s'],
};

export type JournalErrorCode =
  | 'size'
  | 'json'
  | 'canonical'
  | 'keys'
  | 'field'
  | 'schema'
  | 'seq'
  | 'order'
  | 'clock'
  | 'label'
  | 'boundary'
  | 'outside_half'
  | 'after_full_time'
  | 'var_pair'
  | 'feed_gap';
export type JournalError = { readonly code: JournalErrorCode; readonly path: string; readonly message: string };
export type JournalResult = { readonly ok: true; readonly journal: Journal } | { readonly ok: false; readonly error: JournalError };

/** Round kinds as `open_round` takes them (programs/battle/src/lib.rs OpenRoundArgs). */
export const ROUND_KIND = { next_goal: 0, equaliser: 1, red_card: 2 } as const;
export type RoundKind = (typeof ROUND_KIND)[keyof typeof ROUND_KIND];
/** Next goal: 1 home, 2 away, 3 nobody. Equaliser and red card: 1 yes, 2 no. */
export const NOBODY = 3;
export const YES = 1;
export const NO = 2;

/** Why the program will void the round: answered inside open + window + delta, or its premise was overturned. */
export type VoidHint = null | 'first_window' | 'premise_overturned';
export type Birth = {
  /** Round index the program assigns at `open_round`; skipped births take none. */
  readonly k: number;
  readonly kind: RoundKind;
  /** 0 for next goal; the team asked about for equaliser and red card. */
  readonly team: 0 | Team;
  readonly outcomes: 2 | 3;
  readonly crosses_half: boolean;
  /** The event whose handling opens the round. */
  readonly cause_seq: number;
  /** The event that answers it; its time is the posted event_ts. */
  readonly answer_seq: number;
  /** The `resolve_round` winner the driver posts; 0 = cancelled premise. */
  readonly winner: number;
  readonly void_hint: VoidHint;
};
export type SkipReason = 'late' | 'max_open' | 'max_rounds';
export type SkippedBirth = {
  readonly kind: RoundKind;
  readonly team: 0 | Team;
  readonly cause_seq: number;
  readonly reason: SkipReason;
};
export const BIRTH_KEYS = ['k', 'kind', 'team', 'outcomes', 'crosses_half', 'cause_seq', 'answer_seq', 'winner', 'void_hint'] as const;
export const SKIPPED_KEYS = ['kind', 'team', 'cause_seq', 'reason'] as const;

export type BirthParams = {
  /** Battle.window_secs. */
  readonly window_s: number;
  /** Battle.delta_secs. */
  readonly delta_s: number;
  /** A birth that would open more than this after its cause is skipped (spec section 3). */
  readonly late_s: number;
  /** engine::MAX_OPEN. */
  readonly max_open: number;
  /** state::MAX_ROUNDS. */
  readonly max_rounds: number;
};
export const DEFAULT_BIRTH_PARAMS: BirthParams = Object.freeze({ window_s: 60, delta_s: 10, late_s: 60, max_open: 4, max_rounds: 24 });

export type ScheduleParams = {
  /** F: gaps up to this many seconds are kept as they are. */
  readonly flat_s: number;
  /** r: a longer gap becomes max(F, ceil(gap / r)). */
  readonly ratio: number;
  /** Half-time break on the match timeline before compression (MODEL: the 15-minute maximum); at least 1 s. */
  readonly halftime_s: number;
};
export const DEFAULT_SCHEDULE_PARAMS: ScheduleParams = Object.freeze({ flat_s: 90, ratio: 10, halftime_s: 900 });

/**
 * One program call of the driver plan, at simulated wall time `at`. `open_round` carries the
 * `cause_seq` the program stores in `Round.cause_seq`. Resolves with the same `batch` (numbered
 * 0, 1, 2, ... in plan order) are one event's answers, plus older rounds a later event at the same
 * second answers: they are adjacent, in ascending `k`, share `at`, `event_at` and `answer_half`, and
 * the driver sends them in one transaction. Across batches `(event_at, k)` strictly increases;
 * several batches may share one `event_at` (README "Driver model").
 */
export type DriverAction =
  | { readonly op: 'open_round'; readonly at: number; readonly k: number; readonly kind: RoundKind; readonly team: 0 | Team; readonly outcomes: 2 | 3; readonly crosses_half: boolean; readonly cause_seq: number }
  | { readonly op: 'close_window'; readonly at: number; readonly k: number }
  | { readonly op: 'resolve_round'; readonly at: number; readonly k: number; readonly winner: number; readonly event_at: number; readonly answer_half: Half; readonly batch: number }
  | { readonly op: 'halftime'; readonly at: number }
  | { readonly op: 'end_match'; readonly at: number };

/** A birth with its simulated times: open, posted event time, and application. */
export type TimedBirth = Birth & { readonly open_at: number; readonly answer_at: number; readonly applied_at: number };
export type BirthsResult = {
  readonly births: readonly TimedBirth[];
  readonly skipped: readonly SkippedBirth[];
  readonly plan: readonly DriverAction[];
};

export type BirthsFile = {
  readonly schema: typeof BIRTHS_SCHEMA;
  readonly journal_id: string;
  readonly journal_sha256: string;
  readonly params: BirthParams & ScheduleParams;
  /** Wall offset of each event from kickoff (seconds), in seq order. */
  readonly schedule_s: readonly number[];
  readonly births: readonly Birth[];
  readonly skipped: readonly SkippedBirth[];
};
