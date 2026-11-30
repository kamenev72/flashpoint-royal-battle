// Journal facts on the screen: round labels from the births (design 4.4) and the score revealed
// only as far as the chain has progressed (design 4.5). Every round carries the journal seq of its
// cause (Round.cause_seq, posted by the driver at open_round), so chain round k is matched exactly
// to birth k; any disagreement drops the journal labels for every round.
import {
  ROUND_KIND,
  deriveBirths,
  outcomeLabels,
  schedule,
  type Birth,
  type BirthParams,
  type Journal,
  type JournalEvent,
} from '@flashpoint/client/battle/journal';
import {minuteLabel} from '../../display/format';
import {BATTLE_STATE, type BattleAccount} from '../source/types';

export type JournalView = Readonly<{journal: Journal; sha256: string; births: readonly Birth[]}>;

export function createJournalView(journal: Journal, sha256: string, params: Partial<BirthParams> = {}): JournalView {
  if (!/^[0-9a-f]{64}$/.test(sha256)) throw new RangeError('journal sha256 must be 64 lowercase hex digits');
  return Object.freeze({journal, sha256, births: deriveBirths(journal, schedule(journal, 0), params).births});
}

export function hex(bytes: ArrayLike<number>): string {
  return Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('');
}

/** The journal may label this battle only when sha256(journal) == Battle.match_id. */
export function journalMatchesBattle(view: JournalView, battle: Pick<BattleAccount, 'matchId'>): boolean {
  return hex(battle.matchId) === view.sha256;
}

/**
 * Births for rounds 0..roundsLen when every chain round k is birth k: the same cause_seq, kind,
 * team and outcomes. Null on any disagreement, including a round opened without a cause (cause_seq
 * 0: journal seqs start at 1), so the screen falls back to chain-only labels.
 */
export function matchBirths(view: JournalView, battle: Pick<BattleAccount, 'rounds' | 'roundsLen'>): readonly Birth[] | null {
  const out: Birth[] = [];
  for (let k = 0; k < battle.roundsLen; k += 1) {
    const r = battle.rounds[k]!, b = view.births[k];
    if (!b || b.cause_seq !== r.causeSeq || b.kind !== r.kind || b.team !== r.team || b.outcomes !== r.outcomes) return null;
    out.push(b);
  }
  return out;
}

const DEFAULT_TEAMS: readonly [string, string] = ['Home', 'Away'];

/** Round question and outcome labels in program order; `teams` from the journal or generic. */
export function roundText(kind: number, team: number, outcomes: number, teams: readonly [string, string] = DEFAULT_TEAMS): Readonly<{title: string; labels: readonly string[]}> {
  const name = team === 1 || team === 2 ? teams[team - 1] : null;
  if (kind === ROUND_KIND.next_goal && outcomes === 3) return {title: 'Next goal', labels: outcomeLabels(ROUND_KIND.next_goal, teams)};
  if (kind === ROUND_KIND.equaliser && outcomes === 2 && name) return {title: `Will ${name} equalise this half?`, labels: outcomeLabels(ROUND_KIND.equaliser, teams)};
  if (kind === ROUND_KIND.red_card && outcomes === 2 && name) return {title: `Will ${name} score before full time?`, labels: outcomeLabels(ROUND_KIND.red_card, teams)};
  return {title: 'Flash round', labels: Array.from({length: outcomes}, (_, i) => `Outcome ${i + 1}`)};
}

/** Match minute of a journal event, `38′` or `45+2′` (display/format.ts minuteLabel). */
export function eventMinute(event: Pick<JournalEvent, 'clock_s' | 'half'>): string {
  return minuteLabel(String(event.clock_s * 1000), event.half);
}

/** One-line description of a journal event, e.g. `Goal England 12′`. */
export function eventText(event: JournalEvent, teams: readonly [string, string]): string {
  const at = eventMinute(event);
  switch (event.kind) {
    case 'kickoff': return event.half === 1 ? `Kickoff ${at}` : `Second half kickoff ${at}`;
    case 'half_time': return `Half time ${at}`;
    case 'full_time': return `Full time ${at}`;
    case 'goal': return `Goal ${teams[event.team - 1]} ${at}`;
    case 'red_card': return `Red card ${teams[event.team - 1]} ${at}`;
    case 'var_start': return `VAR check ${at}`;
    case 'var_end': return `VAR: ${event.decision === 'stands' ? 'decision stands' : 'overturned'} ${at}`;
    case 'penalty_awarded': return `Penalty ${teams[event.team - 1]} ${at}`;
    case 'feed_gap': return `Feed gap ${at}`;
  }
}

export type Reveal = Readonly<{
  seq: number;
  half: 1 | 2;
  label: string;
  /** Match clock of event R (seconds, absolute in the second half) and its kind. */
  clockS: number;
  kind: JournalEvent['kind'];
  score: readonly [number, number];
  underReview: boolean;
}>;

/**
 * Score and minute as of event R = the latest of: causes of opened rounds, answers of applied
 * rounds, half time once the second half started, full time once the match ended.
 */
export function reveal(view: JournalView, battle: Pick<BattleAccount, 'rounds' | 'roundsLen' | 'phase' | 'state'>, births: readonly Birth[]): Reveal {
  const events = view.journal.events;
  let r = 1;
  births.forEach((b, k) => {
    r = Math.max(r, b.cause_seq);
    if (battle.rounds[k]!.status === 2) r = Math.max(r, b.answer_seq);
  });
  const seqOf = (kind: JournalEvent['kind']) => events.find(e => e.kind === kind)?.seq ?? 1;
  if (battle.phase === 2) r = Math.max(r, seqOf('half_time'));
  if (battle.state === BATTLE_STATE.ended || battle.state === BATTLE_STATE.final) r = Math.max(r, seqOf('full_time'));
  const seen = events.slice(0, r);
  const overturned = new Set(seen.flatMap(e => (e.kind === 'var_end' && e.decision === 'overturned' ? [e.ref] : [])));
  const decided = new Set(seen.flatMap(e => (e.kind === 'var_end' ? [e.ref] : [])));
  const pending = new Set(seen.flatMap(e => (e.kind === 'var_start' && !decided.has(e.ref) ? [e.ref] : [])));
  const score: [number, number] = [0, 0];
  for (const e of seen) if (e.kind === 'goal' && !overturned.has(e.seq) && !pending.has(e.seq)) score[e.team - 1]! += 1;
  const at = events[r - 1]!;
  return Object.freeze({seq: r, half: at.half, label: at.label, clockS: at.clock_s, kind: at.kind, score, underReview: pending.size > 0});
}
