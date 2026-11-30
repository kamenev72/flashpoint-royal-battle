import {describe, expect, it} from 'vitest';
import {eliminatedAt, entryConsistent, livesHistory, livesNow, syncLives} from '../src/battle/model/lives';
import {MAX_LIVES, REASON, START_LIVES} from '../src/battle/model/rules';
import {HALFTIME_STEP} from '../src/battle/source/types';
import {applied, battleAccount, entryAccount} from './battle-fixtures';

/** A counted second-half round answered `winner` that gave its own pickers of `winner` a life. */
const bonusRound = (winner: number, majority: number) => applied(winner, majority, REASON.counted, {openHalf: 2, bonus: 1});

// Entry.lives is "as of cursor" (state.rs Entry): every case below has a stored value that is wrong
// for the current Battle, and livesNow must replay logic::sync (rule s1_h2) to get the real one.
describe('livesNow (port of logic::sync, rule s1_h2)', () => {
  it('a new entry has one life; a skipped pick follows the majority when the round counts', () => {
    expect([START_LIVES, MAX_LIVES]).toEqual([1, 2]);
    const skipper = entryAccount();
    expect(skipper.lives).toBe(1);
    expect(livesNow(skipper, battleAccount({}, [applied(1, 2, REASON.counted)], [0]))).toBe(0);
    expect(livesNow(skipper, battleAccount({}, [applied(1, 1, REASON.counted)], [0]))).toBe(1);
    // An own pick beats the majority either way.
    expect(livesNow(entryAccount({}, {0: 1}), battleAccount({}, [applied(1, 2, REASON.counted)], [0]))).toBe(1);
    expect(livesNow(entryAccount({}, {0: 3}), battleAccount({}, [applied(1, 1, REASON.counted)], [0]))).toBe(0);
  });

  it('void, nobody-picked, everyone-wrong and lone-survivor rounds never cost a life', () => {
    const wrong = entryAccount({}, {0: 3});
    for (const reason of [REASON.void, REASON.nobodyPicked, REASON.everyoneWrong, REASON.loneSurvivor]) {
      expect(livesNow(wrong, battleAccount({}, [applied(reason === REASON.void ? 0 : 1, 2, reason)], [0])), `reason ${reason}`).toBe(1);
    }
    expect(livesNow(wrong, battleAccount({}, [applied(1, 2, REASON.counted)], [0]))).toBe(0);
  });

  it('halftime changes no lives', () => {
    const half = battleAccount({}, [], [HALFTIME_STEP]);
    expect(livesNow(entryAccount({lives: 2}), half)).toBe(2);
    expect(livesNow(entryAccount({lives: 1}), half)).toBe(1);
    expect(livesNow(entryAccount({lives: 0}), half)).toBe(0);
  });

  it('Round.bonus gives a second life only to entries that picked the answer themselves, never above two', () => {
    const b = battleAccount({}, [bonusRound(3, 1)], [HALFTIME_STEP, 0]);
    expect(livesNow(entryAccount({}, {0: 3}), b)).toBe(2); // picked the minority answer
    expect(livesNow(entryAccount({lives: 2}, {0: 3}), b)).toBe(2); // already two: keeps two
    expect(livesNow(entryAccount({}, {}), b)).toBe(0); // skipped: follows the wrong majority
    expect(livesNow(entryAccount({}, {0: 1}), b)).toBe(0);
    expect(livesNow(entryAccount({lives: 2}, {0: 1}), b)).toBe(1); // wrong with two: keeps one
    // A skipper whose majority is the answer keeps its life but gets no bonus.
    expect(livesNow(entryAccount({}, {}), battleAccount({}, [bonusRound(3, 3)], [HALFTIME_STEP, 0]))).toBe(1);
    // The same round without Round.bonus (first half, or not under a third): no second life.
    expect(livesNow(entryAccount({}, {0: 3}), battleAccount({}, [applied(3, 1, REASON.counted)], [0]))).toBe(1);
    // A bonus flag on a round that did not count changes nothing.
    expect(livesNow(entryAccount({}, {0: 1}), battleAccount({}, [applied(3, 1, REASON.everyoneWrong, {bonus: 1})], [0]))).toBe(1);
  });

  it('replay starts at the entry cursor and never re-applies a seen step', () => {
    // Round 0: right. Halftime. Round 1: a bonus for the pickers of 2.
    const b = battleAccount({}, [applied(1, 1, REASON.counted), bonusRound(2, 1)], [0, HALFTIME_STEP, 1]);
    const picks = {0: 1, 1: 2};
    expect(livesNow(entryAccount({lives: 1, cursor: 2}, picks), b)).toBe(2);
    expect(livesNow(entryAccount({lives: 1, cursor: 0}, picks), b)).toBe(2);
    expect(syncLives(entryAccount({lives: 1, cursor: 2}, picks), b)).toEqual({lives: 2, cursor: 3});
    // Already synced: nothing to replay, even if the round data would say otherwise.
    expect(livesNow(entryAccount({lives: 1, cursor: 3}, picks), b)).toBe(1);
  });

  it('an out player stays out through right picks, bonus rounds and halftime', () => {
    const b = battleAccount({}, [applied(1, 1, REASON.counted), bonusRound(2, 1)], [0, HALFTIME_STEP, 1]);
    expect(livesNow(entryAccount({lives: 0, cursor: 1}, {0: 3, 1: 2}), b)).toBe(0);
    expect(livesNow(entryAccount({}, {0: 3, 1: 2}), b)).toBe(0);
  });

  it('the history from the join reproduces the stored lives and names the knock-out round', () => {
    // Right, halftime, bonus (1 -> 2), wrong (2 -> 1), wrong (1 -> 0).
    const b = battleAccount({}, [applied(1, 1, REASON.counted), bonusRound(2, 1), applied(3, 3, REASON.counted), applied(1, 1, REASON.counted)], [0, HALFTIME_STEP, 1, 2, 3]);
    const picks = {0: 1, 1: 2, 2: 1, 3: 2};
    expect(livesHistory(entryAccount({}, picks), b).map(s => [s.round, s.livesBefore, s.livesAfter])).toEqual([[0, 1, 1], [null, 1, 1], [1, 1, 2], [2, 2, 1], [3, 1, 0]]);
    expect(eliminatedAt(entryAccount({}, picks), b)).toEqual({index: 4, round: 3, livesBefore: 1, livesAfter: 0});
    expect(eliminatedAt(entryAccount({}, {0: 1, 1: 2, 2: 3, 3: 1}), b)).toBeNull();
    expect(entryConsistent(entryAccount({lives: 2, cursor: 3}, picks), b)).toBe(true);
    expect(entryConsistent(entryAccount({lives: 1, cursor: 3}, picks), b)).toBe(false);
    expect(entryConsistent(entryAccount({lives: 1, cursor: 0}, picks), b)).toBe(true);
    expect(entryConsistent(entryAccount({lives: 2, cursor: 0}, picks), b)).toBe(false);
  });

  it('refuses corrupt step data instead of reading past the round table', () => {
    expect(() => livesNow(entryAccount(), battleAccount({}, [], [30]))).toThrow(RangeError);
    expect(() => livesNow(entryAccount(), battleAccount({stepsLen: 33}))).toThrow(RangeError);
    expect(() => livesNow(entryAccount({lives: 3}), battleAccount())).toThrow(RangeError);
  });
});
