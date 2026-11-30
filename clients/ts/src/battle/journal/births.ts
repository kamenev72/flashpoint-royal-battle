/**
 * Set В (V2) round births derived from journal facts, simulated the way the round driver runs them
 * (README "Births" and "Driver model"). Pure and deterministic: the screen, the MODEL source and
 * FP-065's driver must all get the same births from the same journal and parameters.
 */
import { schedule } from './schedule.js';
import {
  BIRTHS_SCHEMA,
  DEFAULT_BIRTH_PARAMS,
  DEFAULT_SCHEDULE_PARAMS,
  NO,
  NOBODY,
  ROUND_KIND,
  YES,
  type Birth,
  type BirthParams,
  type BirthsFile,
  type BirthsResult,
  type DriverAction,
  type Half,
  type Journal,
  type RoundKind,
  type ScheduleParams,
  type SkippedBirth,
  type SkipReason,
  type Team,
  type TimedBirth,
} from './types.js';

type Candidate = { readonly kind: RoundKind; readonly team: 0 | Team; readonly outcomes: 2 | 3; readonly crosses_half: boolean };
type OpenRound = Candidate & { readonly k: number; readonly cause_seq: number; readonly premise_seq: number; readonly open_at: number; window_end: number };
/** A round and the winner an event posts for it. */
type Answer = [OpenRound, number];
/** An answer in a batch: the round, the posted winner, the answering event and its half. */
type Answered = readonly [OpenRound, number, number, Half];

const nextGoal: Candidate = { kind: ROUND_KIND.next_goal, team: 0, outcomes: 3, crosses_half: false };
const equaliser = (team: Team): Candidate => ({ kind: ROUND_KIND.equaliser, team, outcomes: 2, crosses_half: false });
const redCard = (team: Team): Candidate => ({ kind: ROUND_KIND.red_card, team, outcomes: 2, crosses_half: true });

/** A goal by `team`: next goal -> that team, equaliser -> yes when the goal levels the score, that team's red round -> yes. */
function goalAnswers(rounds: readonly OpenRound[], team: Team, level: boolean): Answer[] {
  const out: Answer[] = [];
  for (const r of rounds) {
    if (r.kind === ROUND_KIND.next_goal) out.push([r, team]);
    else if (r.kind === ROUND_KIND.equaliser && level) out.push([r, YES]);
    else if (r.kind === ROUND_KIND.red_card && r.team === team) out.push([r, YES]);
  }
  return out;
}

/** The half-time whistle answers rounds that do not cross it, full time answers all: next goal -> nobody, the rest -> no. */
function whistleAnswers(rounds: readonly OpenRound[], fullTime: boolean): Answer[] {
  return rounds.filter(r => fullTime || !r.crosses_half).map((r): Answer => [r, r.kind === ROUND_KIND.next_goal ? NOBODY : NO]);
}

/** Overturning incident `ref` after it took effect voids its equaliser and red rounds (winner 0); next goal continues. */
function overturnAnswers(rounds: readonly OpenRound[], ref: number): Answer[] {
  return rounds.filter(r => r.premise_seq === ref && r.kind !== ROUND_KIND.next_goal).map((r): Answer => [r, 0]);
}

function checkBirthParams(p: BirthParams): void {
  for (const [key, min] of [['window_s', 1], ['delta_s', 0], ['late_s', 0], ['max_open', 1], ['max_rounds', 1]] as const) {
    if (!Number.isSafeInteger(p[key]) || p[key] < min) throw new RangeError(`${key} must be an integer >= ${min}`);
  }
}

/**
 * Births of `journal` with event `i` handled at wall time `at[i]` (seconds, non-decreasing, any origin).
 * Use `schedule(journal, 0)` for the driver's times: FP-065's keeper executor adds the kickoff itself.
 */
export function deriveBirths(journal: Journal, at: readonly number[], params: Partial<BirthParams> = {}): BirthsResult {
  const p: BirthParams = { ...DEFAULT_BIRTH_PARAMS, ...params };
  checkBirthParams(p);
  const events = journal.events;
  if (at.length !== events.length || at.some((t, i) => !Number.isSafeInteger(t) || (i > 0 && t < at[i - 1]!))) {
    throw new RangeError('one non-decreasing integer time per event is required');
  }
  let now = at[0] ?? 0;
  let half: 0 | Half = 0;
  let nextK = 0;
  const score: [number, number] = [0, 0];
  const reds: [number, number] = [0, 0];
  const open: OpenRound[] = [];
  const equaliserUsed = new Set<string>();
  const done = new Map<number, TimedBirth>();
  const skipped: SkippedBirth[] = [];
  const plan: DriverAction[] = [];
  /** Goals and cards under VAR review from the start: they take effect at their var_end. */
  const underReview = new Set<number>();
  /**
   * Rounds a batch applied early for a later event at the same second (`earlierAnswersAt`), with that
   * event's seq. They are resolved on chain, but set В decides births in feed order: until the
   * answering event is reached such a round is still open (README section 5).
   */
  const answeredAhead: { readonly round: OpenRound; readonly seq: number }[] = [];
  /** Seq of the event being handled. */
  let seqNow = 0;
  let batch = 0;
  /** The program's canonical position (Battle.last_event_ts, last_round_plus_one). */
  let lastEventAt = -Infinity;
  let lastRoundPlusOne = 0;

  /** A goal or card directly followed by its var_start at the same clock: under review from the start. */
  function reviewedFromStart(i: number): boolean {
    const e = events[i]!, next = events[i + 1];
    return (e.kind === 'goal' || e.kind === 'red_card') && next?.kind === 'var_start' && next.ref === e.seq && next.half === e.half && next.clock_s === e.clock_s;
  }

  /**
   * Answers that events after `i` give at event time `t` to open rounds older than round `kMax`,
   * which event `i` answers. Canonical order applies them before round kMax, and set В applies
   * event i's answers before its births open, so they join event i's batch. `ready` is when the
   * driver knows them: a goal under VAR review at `t` takes effect only at its var_end (nothing else
   * may come between), so if it could answer one of these rounds the batch waits for the decision.
   * The scan stops at a whistle or a kickoff: a second-half answer cannot precede `halftime`.
   */
  function earlierAnswersAt(i: number, t: number, kMax: number): { answers: Answered[]; ready: number } {
    const s: [number, number] = [score[0], score[1]];
    let rounds = open.filter(r => r.k < kMax);
    const answers: Answered[] = [];
    let ready = -Infinity;
    const take = (found: Answer[], seq: number, h: Half): void => {
      for (const [r, winner] of found) answers.push([r, winner, seq, h]);
      rounds = rounds.filter(r => !found.some(([f]) => f === r));
    };
    for (let j = i + 1; j < events.length && at[j] === t && rounds.length > 0; j += 1) {
      const e = events[j]!;
      if (e.kind === 'goal') {
        const after: [number, number] = [s[0], s[1]];
        after[e.team - 1]! += 1;
        const found = goalAnswers(rounds, e.team, after[0] === after[1]);
        const end = reviewedFromStart(j) ? events[j + 2] : undefined;
        if (end?.kind === 'var_end') {
          if (found.length > 0) ready = Math.max(ready, at[j + 2]!);
          if (end.decision === 'overturned') continue;
        }
        take(found, e.seq, e.half);
        s[e.team - 1] = after[e.team - 1]!;
      } else if (e.kind === 'var_end' && e.decision === 'overturned' && !reviewedFromStart(e.ref - 1)) {
        const target = events[e.ref - 1]!;
        if (target.kind === 'goal') s[target.team - 1]! -= 1;
        take(overturnAnswers(rounds, e.ref), e.seq, e.half);
      } else if (e.kind === 'half_time' || e.kind === 'full_time') {
        take(whistleAnswers(rounds, e.kind === 'full_time'), e.seq, e.half);
        break;
      } else if (e.kind === 'kickoff') {
        break;
      }
    }
    return { answers, ready };
  }

  /**
   * Apply event `i`'s answers at event time `answerAt` as one batch (one transaction): together with
   * older rounds that a later event at the same time answers (`earlierAnswersAt`), in ascending k, at
   * the time every window in it has closed (resolve_round needs now >= window_end). Batches follow
   * each other in strictly increasing (event_ts, k), as engine::in_canonical_order requires; if
   * that order cannot be kept, throw instead of returning a plan the program would refuse.
   */
  function resolve(i: number, answers: readonly Answer[], answerSeq: number, answerAt: number, answerHalf: Half): void {
    if (answers.length === 0) return;
    const items: Answered[] = answers.map(([r, winner]): Answered => [r, winner, answerSeq, answerHalf]);
    for (const [r] of items) open.splice(open.indexOf(r), 1);
    const early = earlierAnswersAt(i, answerAt, Math.max(...items.map(([r]) => r.k)));
    for (const item of early.answers) {
      open.splice(open.indexOf(item[0]), 1);
      answeredAhead.push({ round: item[0], seq: item[2] });
      items.push(item);
    }
    items.sort((a, b) => a[0].k - b[0].k);
    now = Math.max(now, early.ready, ...items.map(([r]) => r.window_end));
    for (const [r, winner, seq, h] of items) {
      if (!(answerAt > lastEventAt || (answerAt === lastEventAt && r.k + 1 > lastRoundPlusOne))) {
        throw new RangeError(`round ${r.k} answered at ${answerAt} would follow round ${lastRoundPlusOne - 1} answered at ${lastEventAt}: the program refuses this order`);
      }
      lastEventAt = answerAt;
      lastRoundPlusOne = r.k + 1;
      plan.push({ op: 'resolve_round', at: now, k: r.k, winner, event_at: answerAt, answer_half: h, batch });
      const void_hint = winner === 0 ? 'premise_overturned' : answerAt < r.open_at + p.window_s + p.delta_s ? 'first_window' : null;
      done.set(r.k, Object.freeze({
        k: r.k, kind: r.kind, team: r.team, outcomes: r.outcomes, crosses_half: r.crosses_half,
        cause_seq: r.cause_seq, answer_seq: seq, winner, void_hint,
        open_at: r.open_at, answer_at: answerAt, applied_at: now,
      }));
    }
    batch += 1;
  }

  /**
   * Rounds open in feed order at the current event, which the birth rules read: the rounds open on
   * chain plus those answered ahead whose answering event comes later. An answer under VAR review
   * from the start carries the goal's seq, but nothing that births can come between the goal and its
   * var_end. On chain fewer rounds can be open, so a birth that passes `max_open` here passes on chain.
   */
  function openInFeedOrder(): OpenRound[] {
    return [...open, ...answeredAhead.filter(a => a.seq > seqNow).map(a => a.round)];
  }

  /** Open births in the given order (next goal, equaliser, red card) unless late or over a program limit. */
  function birth(candidates: readonly Candidate[], causeSeq: number, causeAt: number, premiseSeq: number): void {
    for (const c of candidates) {
      const reason: SkipReason | null =
        now - causeAt > p.late_s ? 'late' : openInFeedOrder().length >= p.max_open ? 'max_open' : nextK >= p.max_rounds ? 'max_rounds' : null;
      if (reason) {
        skipped.push(Object.freeze({ kind: c.kind, team: c.team, cause_seq: causeSeq, reason }));
        continue;
      }
      const k = nextK++;
      open.push({ ...c, k, cause_seq: causeSeq, premise_seq: premiseSeq, open_at: now, window_end: now + p.window_s });
      plan.push({ op: 'open_round', at: now, k, kind: c.kind, team: c.team, outcomes: c.outcomes, crosses_half: c.crosses_half, cause_seq: causeSeq });
    }
  }

  function closeWindows(): void {
    for (const r of [...open].sort((a, b) => a.k - b.k)) {
      if (r.window_end > now) {
        r.window_end = now;
        plan.push({ op: 'close_window', at: now, k: r.k });
      }
    }
  }

  function claimEqualiser(team: Team, h: Half): Candidate[] {
    const key = `${team}:${h}`;
    if (equaliserUsed.has(key)) return [];
    equaliserUsed.add(key);
    return [equaliser(team)];
  }

  function goal(i: number, team: Team, goalSeq: number, goalAt: number, causeSeq: number, causeAt: number): void {
    const h = half as Half;
    score[team - 1]! += 1;
    const level = score[0] === score[1];
    resolve(i, goalAnswers(open, team, level), goalSeq, goalAt, h);
    const trailing: Team | null = level ? null : score[0] < score[1] ? 1 : 2;
    birth([nextGoal, ...(trailing ? claimEqualiser(trailing, h) : [])], causeSeq, causeAt, goalSeq);
  }

  function card(team: Team, cardSeq: number, causeSeq: number, causeAt: number): void {
    reds[team - 1]! += 1;
    if (reds[0] === reds[1]) return;
    const more: Team = reds[0] < reds[1] ? 1 : 2;
    if (openInFeedOrder().some(r => r.kind === ROUND_KIND.red_card && r.team === more)) return;
    birth([redCard(more)], causeSeq, causeAt, cardSeq);
  }

  events.forEach((e, i) => {
    const t = at[i]!;
    now = Math.max(now, t);
    seqNow = e.seq;
    switch (e.kind) {
      case 'kickoff': {
        half = e.half;
        const trailing: Team | null = e.half === 2 && score[0] !== score[1] ? (score[0] < score[1] ? 1 : 2) : null;
        birth([nextGoal, ...(trailing ? claimEqualiser(trailing, 2) : [])], e.seq, t, e.seq);
        return;
      }
      case 'goal':
        if (reviewedFromStart(i)) underReview.add(e.seq);
        else goal(i, e.team, e.seq, t, e.seq, t);
        return;
      case 'red_card':
        if (reviewedFromStart(i)) underReview.add(e.seq);
        else card(e.team, e.seq, e.seq, t);
        return;
      case 'var_start':
      case 'penalty_awarded':
      case 'feed_gap':
        closeWindows();
        return;
      case 'var_end': {
        const target = events[e.ref - 1]!;
        if (target.kind !== 'goal' && target.kind !== 'red_card') throw new RangeError('var_end must refer to a goal or red card');
        if (underReview.delete(e.ref)) {
          // Never in effect until now: answers carry the incident's time, births count from the confirmation.
          if (e.decision === 'stands') {
            if (target.kind === 'goal') goal(i, target.team, target.seq, at[e.ref - 1]!, e.seq, t);
            else card(target.team, target.seq, e.seq, t);
          }
        } else if (e.decision === 'overturned') {
          // Already in effect: rounds it answered stay applied; equaliser and red rounds it caused lose their premise.
          if (target.kind === 'goal') score[target.team - 1]! -= 1;
          else reds[target.team - 1]! -= 1;
          resolve(i, overturnAnswers(open, e.ref), e.seq, t, half as Half);
        }
        return;
      }
      case 'half_time':
        resolve(i, whistleAnswers(open, false), e.seq, t, 1);
        plan.push({ op: 'halftime', at: now });
        half = 0;
        return;
      case 'full_time':
        resolve(i, whistleAnswers(open, true), e.seq, t, 2);
        plan.push({ op: 'end_match', at: now });
        return;
    }
  });
  if (open.length !== 0 || done.size !== nextK) throw new RangeError('journal left rounds unanswered');
  const births = Array.from({ length: nextK }, (_, k) => done.get(k)!);
  return Object.freeze({ births: Object.freeze(births), skipped: Object.freeze(skipped), plan: Object.freeze(plan.map(a => Object.freeze(a))) });
}

/** The golden births file of a journal: births on the default schedule from kickoff 0, unless params say otherwise. */
export function birthsFile(journal: Journal, journalSha256: string, params: Partial<BirthParams & ScheduleParams> = {}): BirthsFile {
  if (!/^[0-9a-f]{64}$/.test(journalSha256)) throw new RangeError('journal sha256 must be 64 hex digits');
  const merged = { ...DEFAULT_BIRTH_PARAMS, ...DEFAULT_SCHEDULE_PARAMS, ...params };
  const birthParams: BirthParams = { window_s: merged.window_s, delta_s: merged.delta_s, late_s: merged.late_s, max_open: merged.max_open, max_rounds: merged.max_rounds };
  const scheduleParams: ScheduleParams = { flat_s: merged.flat_s, ratio: merged.ratio, halftime_s: merged.halftime_s };
  const at = schedule(journal, 0, scheduleParams);
  const result = deriveBirths(journal, at, birthParams);
  const births = result.births.map(
    (b): Birth => ({ k: b.k, kind: b.kind, team: b.team, outcomes: b.outcomes, crosses_half: b.crosses_half, cause_seq: b.cause_seq, answer_seq: b.answer_seq, winner: b.winner, void_hint: b.void_hint }),
  );
  return {
    schema: BIRTHS_SCHEMA,
    journal_id: journal.journal_id,
    journal_sha256: journalSha256,
    params: { ...birthParams, ...scheduleParams },
    schedule_s: at,
    births,
    skipped: result.skipped.map(s => ({ kind: s.kind, team: s.team, cause_seq: s.cause_seq, reason: s.reason })),
  };
}

/** Canonical file text of a births file (same rule as journals). */
export function birthsFileText(file: BirthsFile): string {
  return JSON.stringify(file) + '\n';
}

/** Outcome labels in program order: next goal [home, away, Nobody]; equaliser and red card [Yes, No]. */
export function outcomeLabels(kind: RoundKind, teams: readonly [string, string]): readonly string[] {
  return kind === ROUND_KIND.next_goal ? [teams[0], teams[1], 'Nobody'] : ['Yes', 'No'];
}
