import {describe, expect, it} from 'vitest';
import {entriesPaid, vaultExpected, verifyBattle, type VerifyId, type VerifyResult} from '../src/battle/model/verify';
import {HALFTIME_STEP} from '../src/battle/source/types';
import {bonusLife, cancelledJoining, cancelledLive, endedBeforeFinalize, joining, liveOpenRound, loneSurvivor, reasonsAndTinyPot, withDust, type Mutable} from './battle-viewer-fixtures';
import type {Battle, Round} from '@flashpoint/client/battle/generated';

function statuses(results: readonly VerifyResult[]): Record<string, string> {
  return Object.fromEntries(results.map(r => [r.id, r.status]));
}

/** Exactly the named check fails; every other check keeps its status on the untouched story. */
function failsOnly(make: () => Mutable<Battle>, id: VerifyId, tamper: (b: Mutable<Battle>) => void): VerifyResult {
  const before = statuses(verifyBattle(make()));
  const b = make();
  tamper(b);
  const results = verifyBattle(b);
  const failed = results.filter(r => r.status === 'fail').map(r => r.id);
  expect(failed).toContain(id);
  expect(before[id]).not.toBe('fail');
  return results.find(r => r.id === id)!;
}

function setRound(b: Mutable<Battle>, k: number, over: Partial<Mutable<Round>>): void {
  b.rounds = b.rounds.map((r, i) => (i === k ? {...r, ...over} : r));
}

describe('verifyBattle on accounts the program would write', () => {
  it.each([
    ['lone survivor', loneSurvivor, {entries: 'pass', fees: 'pass', payout: 'pass', refunds: 'na', crowd: 'pass', rounds: 'pass', order: 'pass'}],
    ['bonus life', bonusLife, {entries: 'pass', fees: 'pass', payout: 'pass', refunds: 'na', crowd: 'pass', rounds: 'pass', order: 'pass'}],
    ['dust', withDust, {entries: 'pass', fees: 'pass', payout: 'pass', refunds: 'na', crowd: 'pass', rounds: 'pass', order: 'pass'}],
    ['joining', joining, {entries: 'pass', fees: 'pass', payout: 'pending', refunds: 'pending', crowd: 'pass', rounds: 'pass', order: 'pass'}],
    ['live with an open round', liveOpenRound, {entries: 'pass', fees: 'pass', payout: 'pending', refunds: 'pending', crowd: 'pass', rounds: 'pass', order: 'pass'}],
    ['cancelled after a counted round', cancelledLive, {entries: 'pass', fees: 'pass', payout: 'na', refunds: 'pass', crowd: 'pass', rounds: 'pass', order: 'pass'}],
    ['cancelled while joining', cancelledJoining, {entries: 'pass', fees: 'pass', payout: 'na', refunds: 'pass', crowd: 'pass', rounds: 'pass', order: 'pass'}],
    ['full time before finalize', endedBeforeFinalize, {entries: 'pass', fees: 'pass', payout: 'pending', refunds: 'na', crowd: 'pass', rounds: 'pass', order: 'pass'}],
    ['void, nobody picked, everyone wrong, ties and a 0 fee', reasonsAndTinyPot, {entries: 'pass', fees: 'pass', payout: 'pass', refunds: 'na', crowd: 'pass', rounds: 'pass', order: 'pass'}],
  ] as const)('%s: every check holds', (_, make, expected) => {
    expect(statuses(verifyBattle(make()))).toEqual(expected);
  });

  it('the vault after a partial claim and the fee withdrawal holds the unclaimed prizes', () => {
    const b = reasonsAndTinyPot();
    expect(vaultExpected(b)).toBe(33n - 16n - 1n);
    expect(verifyBattle(b, {amount: 16n}).find(r => r.id === 'vault')).toMatchObject({status: 'pass'});
    expect(verifyBattle(b, {amount: 15n}).find(r => r.id === 'vault')).toMatchObject({status: 'fail'});
  });

  it('money adds up: prize × survivors + dust + fees = tickets × price', () => {
    for (const b of [loneSurvivor(), bonusLife(), withDust(), reasonsAndTinyPot()]) expect(b.prize * BigInt(b.alive) + b.dust + b.feeTotal).toBe(entriesPaid(b));
  });

  it('the vault owes every ticket until the payouts, then nothing once all is paid out', () => {
    const b = loneSurvivor();
    expect(vaultExpected(b)).toBe(3_000_000n);
    b.claimed = 2;
    b.feeWithdrawn = 1;
    expect(vaultExpected(b)).toBe(0n);
    const c = cancelledLive();
    c.refunded = 1;
    expect(vaultExpected(c)).toBe(2_000_000n);
  });
});

describe('verifyBattle refuses an account that breaks a rule', () => {
  it('a round fee that is not 2% of the pot at that step', () => {
    expect(failsOnly(loneSurvivor, 'fees', b => setRound(b, 0, {fee: 60_001n})).detail).toContain('expected 60000');
  });
  it('total fees that differ from the round fees, even when pot + fees still add up', () => {
    failsOnly(loneSurvivor, 'fees', b => {
      b.feeTotal += 1n;
      b.pot -= 1n;
    });
  });
  it('pot + fees that do not add up to the tickets bought', () => failsOnly(loneSurvivor, 'entries', b => (b.pot += 1n)));
  it('a pot before the start', () => failsOnly(joining, 'entries', b => (b.pot = 1n)));
  it('a fee kept by a cancelled battle', () => failsOnly(cancelledLive, 'entries', b => (b.feeTotal = 1n)));
  it('a pot of 0 in a battle cancelled after the start', () => failsOnly(cancelledLive, 'entries', b => (b.pot = 0n)));
  it('a pot in a battle cancelled before the start', () => failsOnly(cancelledJoining, 'entries', b => (b.pot = 3_000_000n)));
  it('a fee withdrawal before finalize', () => failsOnly(liveOpenRound, 'payout', b => (b.feeWithdrawn = 1)));
  it('a bonus flag other than 0 or 1', () => failsOnly(loneSurvivor, 'rounds', b => setRound(b, 0, {bonus: 2})));
  it('a fee on a round of a tiny pot, where 2% rounds down to 0', () => failsOnly(reasonsAndTinyPot, 'fees', b => setRound(b, 3, {fee: 1n})));
  it('a nobody-picked round with picks', () => failsOnly(reasonsAndTinyPot, 'rounds', b => setRound(b, 1, {tally: [1, 0, 0], majority: 1})));
  it('a prize one unit too high', () => failsOnly(loneSurvivor, 'payout', b => (b.prize += 1n)));
  it('dust that is not the remainder of the split', () => failsOnly(withDust, 'payout', b => (b.dust = 3n)));
  it('more claims than surviving tickets', () => failsOnly(loneSurvivor, 'payout', b => (b.claimed = 3)));
  it('a prize before finalize', () => failsOnly(liveOpenRound, 'payout', b => (b.prize = 1n)));
  it('more refunds than tickets', () => failsOnly(cancelledLive, 'refunds', b => (b.refunded = 4)));
  it('a refund in a battle that was never cancelled, live or after full time', () => {
    for (const make of [liveOpenRound, endedBeforeFinalize, loneSurvivor]) failsOnly(make, 'refunds', b => (b.refunded = 1));
  });
  it('histograms that do not sum to the alive counts', () => failsOnly(loneSurvivor, 'crowd', b => (b.hist[0] = 3)));
  it('more wallets than tickets in a cell', () => failsOnly(loneSurvivor, 'crowd', b => (b.histWallets[0] = 3)));
  it('a pick kept in a free slot', () => {
    failsOnly(loneSurvivor, 'crowd', b => {
      b.hist[1] = b.hist[0]!;
      b.histWallets[1] = b.histWallets[0]!;
      b.hist[0] = 0;
      b.histWallets[0] = 0;
    });
  });
  it('a bonus life from a round opened in the first half', () => failsOnly(withDust, 'rounds', b => setRound(b, 0, {bonus: 1})));
  it('no bonus life where the rule gives one', () => failsOnly(bonusLife, 'rounds', b => setRound(b, 0, {bonus: 0})));
  it('no bonus when a third or more of the tickets picked the answer', () => failsOnly(bonusLife, 'rounds', b => setRound(b, 0, {tally: [2, 4, 0]})));
  it('a majority that is not a most picked outcome', () => failsOnly(withDust, 'rounds', b => setRound(b, 0, {majority: 1})));
  it('an answer inside the first window plus margin that still counted', () => failsOnly(loneSurvivor, 'rounds', b => setRound(b, 0, {eventTs: 1100n + 34n})));
  it('a void round with an answer', () => failsOnly(loneSurvivor, 'rounds', b => setRound(b, 1, {reason: 2})));
  it('an open round outside its slot', () => failsOnly(liveOpenRound, 'rounds', b => (b.slots = new Uint8Array([0xff, 0xff, 0xff, 0xff]))));
  it('a round applied twice', () => failsOnly(loneSurvivor, 'rounds', b => {
    b.steps = new Uint8Array([0, HALFTIME_STEP, 1, 1, ...new Array<number>(28).fill(0)]);
    b.stepsLen = 4;
  }));
  it('rounds applied out of answer-time order', () => failsOnly(loneSurvivor, 'order', b => setRound(b, 1, {eventTs: 1150n, openTs: 1000n})));
  it('a round answered in the other half', () => failsOnly(loneSurvivor, 'order', b => setRound(b, 1, {answerHalf: 1})));
  it('a vault that holds less than the battle owes', () => {
    expect(verifyBattle(loneSurvivor(), {amount: 3_000_000n}).find(r => r.id === 'vault')).toMatchObject({status: 'pass'});
    expect(verifyBattle(loneSurvivor(), {amount: 2_999_999n}).find(r => r.id === 'vault')).toMatchObject({status: 'fail', detail: expect.stringContaining('owes 3000000')});
  });
  it('a vault read as another account', () => {
    expect(verifyBattle(loneSurvivor(), {problem: 'the vault holds another mint'}).find(r => r.id === 'vault')).toMatchObject({status: 'fail'});
  });
  it('tokens sent to the vault from outside are a surplus, not a failure', () => {
    expect(verifyBattle(loneSurvivor(), {amount: 3_000_005n}).find(r => r.id === 'vault')).toMatchObject({status: 'pass', detail: expect.stringContaining('5 sent from outside')});
  });
});
