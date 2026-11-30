// A player's real lives. Entry.lives is only "as of cursor applied steps" (state.rs Entry): the
// program catches an entry up lazily (logic::sync) when the player picks or claims. The screen
// replays the same steps, so lives, "out" and claim eligibility never read a stale value.
// Rule s1_h2: an entry joins with one life, halftime changes nothing, and a counted round with
// Round.bonus gives the entry's own pickers of the answer a second life (engine::replay_round).
import {MAX_LIVES, REASON, START_LIVES, replayRound} from './rules';
import {HALFTIME_STEP, MAX_ROUNDS, MAX_STEPS, type RoundAccount} from '../source/types';

/** The Entry fields the replay reads; picks by round index (Entry.picks, or the MODEL's own array). */
export type LivesEntry = Readonly<{lives: number; cursor: number; picks: ArrayLike<number>}>;
export type LivesBattle = Readonly<{steps: ArrayLike<number>; stepsLen: number; rounds: readonly Pick<RoundAccount, 'majority' | 'winner' | 'reason' | 'bonus'>[]}>;
/** One applied step: `round` is the round index, null for the halftime marker. */
export type ReplayedStep = Readonly<{index: number; round: number | null; livesBefore: number; livesAfter: number}>;

function checkBattle(battle: LivesBattle): void {
  if (!Number.isInteger(battle.stepsLen) || battle.stepsLen < 0 || battle.stepsLen > MAX_STEPS) throw new RangeError('steps_len out of range');
}

function apply(lives: number, step: number, picks: ArrayLike<number>, battle: LivesBattle): number {
  // Halftime is a step of the log but changes no lives (logic::sync, rule s1_h2).
  if (step === HALFTIME_STEP) return lives;
  if (!Number.isInteger(step) || step < 0 || step >= MAX_ROUNDS) throw new RangeError(`step ${step} is neither a round index nor halftime`);
  const r = battle.rounds[step]!;
  return replayRound(lives, picks[step] ?? 0, r.majority, r.winner, r.reason === REASON.counted, r.bonus !== 0);
}

/** logic::sync without mutation: the entry's lives and cursor after every applied step. */
export function syncLives(entry: LivesEntry, battle: LivesBattle): Readonly<{lives: number; cursor: number}> {
  checkBattle(battle);
  if (!Number.isInteger(entry.lives) || entry.lives < 0 || entry.lives > MAX_LIVES) throw new RangeError('entry lives out of range');
  let {lives, cursor} = entry;
  while (cursor < battle.stepsLen) {
    lives = apply(lives, battle.steps[cursor]!, entry.picks, battle);
    cursor += 1;
  }
  return {lives, cursor};
}

export function livesNow(entry: LivesEntry, battle: LivesBattle): number {
  return syncLives(entry, battle).lives;
}

/**
 * Every step replayed from the join (one life, cursor 0). Picks never change once sent and an
 * applied round never changes, so this equals the lazy replay from any cursor.
 */
export function livesHistory(entry: Pick<LivesEntry, 'picks'>, battle: LivesBattle): readonly ReplayedStep[] {
  checkBattle(battle);
  const out: ReplayedStep[] = [];
  let lives = START_LIVES;
  for (let index = 0; index < battle.stepsLen; index += 1) {
    const step = battle.steps[index]!;
    const after = apply(lives, step, entry.picks, battle);
    out.push(Object.freeze({index, round: step === HALFTIME_STEP ? null : step, livesBefore: lives, livesAfter: after}));
    lives = after;
  }
  return out;
}

/** The step that knocked the player out, or null while alive. */
export function eliminatedAt(entry: Pick<LivesEntry, 'picks'>, battle: LivesBattle): ReplayedStep | null {
  return livesHistory(entry, battle).find(s => s.livesBefore > 0 && s.livesAfter === 0) ?? null;
}

/** The stored lives must equal the replay from the join at the stored cursor; false means the data disagrees. */
export function entryConsistent(entry: LivesEntry, battle: LivesBattle): boolean {
  if (entry.cursor === 0) return entry.lives === START_LIVES;
  const step = livesHistory(entry, battle)[entry.cursor - 1];
  return step !== undefined && step.livesAfter === entry.lives;
}
