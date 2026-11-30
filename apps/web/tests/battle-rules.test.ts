import {describe, expect, it} from 'vitest';
import {getBattleDecoder, getBattleEncoder, getEntryDecoder, getEntryEncoder} from '@flashpoint/client/battle/generated';
import {
  CELLS,
  MAX_LIVES,
  MAX_OPEN,
  REASON,
  START_LIVES,
  applyRound,
  bonusEligible,
  cell,
  cellLives,
  cellPick,
  inCanonicalOrder,
  majority,
  reason,
  replayRound,
  roundFee,
  split,
  type Crowd,
} from '../src/battle/model/rules';
import {ModelEngine, ProgramError, prng} from '../src/battle/source/model-source';
import {CANCEL_REASON, ROUND_STATUS} from '../src/battle/source/types';

const U64_MAX = (1n << 64n) - 1n;
const never = (): bigint => {
  throw new Error('tie-break must run only on a tie');
};

/** engine.rs tests `hist_tickets`: (lives, picks, players, tickets) per cell. */
function crowdOf(cells: readonly (readonly [number, readonly number[], number, number])[]): Crowd {
  const c: Crowd = {tickets: new Array<number>(CELLS).fill(0), wallets: new Array<number>(CELLS).fill(0), alive: 0, aliveWallets: 0};
  for (const [lives, picks, players, tickets] of cells) {
    c.tickets[cell(lives, picks)]! += tickets;
    c.wallets[cell(lives, picks)]! += players;
    c.alive += tickets;
    c.aliveWallets += players;
  }
  return c;
}
/** engine.rs tests `hist_with`: `n` players of one ticket each per cell. */
const oneTicket = (cells: readonly (readonly [number, readonly number[], number])[]) => crowdOf(cells.map(([l, p, n]) => [l, p, n, n] as const));
const NONE = [0, 0, 0, 0] as const;

// Expected values are the ones in programs/battle/src/engine.rs `mod tests` and logic/tests.rs.
describe('engine.rs port', () => {
  it('constants: one life to start, never more than two, 512 cells', () => {
    expect([START_LIVES, MAX_LIVES, MAX_OPEN, CELLS]).toEqual([1, 2, 4, 512]);
  });

  it('cell_round_trips', () => {
    for (const lives of [1, 2]) {
      for (const p0 of [0, 1, 2, 3]) {
        for (const p3 of [0, 1, 2, 3]) {
          const c = cell(lives, [p0, 0, 0, p3]);
          expect([cellLives(c), cellPick(c, 0), cellPick(c, 3), c < CELLS]).toEqual([lives, p0, p3, true]);
        }
      }
    }
    expect(() => cell(0, [0, 0, 0, 0])).toThrow(RangeError);
    expect(() => cell(3, [0, 0, 0, 0])).toThrow(RangeError);
    expect(() => cell(1, [4, 0, 0, 0])).toThrow(RangeError);
    expect(() => cell(1, [0, 0, 0])).toThrow(RangeError);
  });

  it('majority_and_tie: the tie-break runs only on a tie and picks leaders in outcome order', () => {
    expect(majority([0, 0, 0], 3, never)).toBeNull();
    expect(majority([1, 4, 2], 3, never)).toBe(2);
    expect(majority([3, 3, 1], 3, () => 0n)).toBe(1);
    expect(majority([3, 3, 1], 3, () => 1n)).toBe(2);
    expect(majority([2, 2, 2], 3, () => 5n)).toBe(3);
    // A two-outcome round ignores the third counter.
    expect(majority([1, 1, 9], 2, () => 1n)).toBe(2);
    expect(majority([0, 0, 9], 2, never)).toBeNull();
    expect(majority([4, 4, 0], 3, () => U64_MAX)).toBe(2);
    expect(() => majority([4, 4, 0], 3, () => U64_MAX + 1n)).toThrow(RangeError);
    expect(() => majority([4, 4, 0], 3, () => -1n)).toThrow(RangeError);
  });

  it('bonus_needs_fewer_than_a_third_of_the_submitted_picks (the tally weighs tickets)', () => {
    expect(bonusEligible([1, 3, 0], 1)).toBe(true); // 1 of 4
    expect(bonusEligible([1, 2, 0], 1)).toBe(false); // exactly a third is not fewer
    expect(bonusEligible([2, 4, 0], 1)).toBe(false); // 2 of 6
    expect(bonusEligible([0, 2, 1], 1)).toBe(true); // an outcome nobody picked
    expect(bonusEligible([0, 0, 0], 1)).toBe(false); // nobody picked anything
    expect(bonusEligible([3, 1, 1], 1)).toBe(false); // the majority never qualifies
    expect(bonusEligible([1, 3, 0], 0) || bonusEligible([1, 3, 0], 4)).toBe(false);
    // logic/tests.rs tickets_weigh_...: by players 1 of 3 picks, by tickets 1 of 8 qualifies.
    expect(bonusEligible([1, 7, 0], 1)).toBe(true);
    // The third boundary on large ticket counts: 3 * t < total, exact in u64.
    expect(bonusEligible([1_431_655_765, 2_863_311_530, 0], 1)).toBe(false);
    expect(bonusEligible([1_431_655_764, 2_863_311_530, 0], 1)).toBe(true);
    expect(bonusEligible([4_294_967_295, 4_294_967_295, 4_294_967_295], 3)).toBe(false);
  });

  it('everyone_wrong_does_not_count_even_with_stale_tally', () => {
    const h = oneTicket([[1, [1, 0, 0, 0], 1], [2, [1, 0, 0, 0], 3]]);
    expect(applyRound(h, 0, 1, 2, true)).toEqual({reason: REASON.everyoneWrong, tickets: 0, wallets: 0});
    expect(h.alive).toBe(4);
    expect([h.tickets[cell(1, NONE)], h.tickets[cell(2, NONE)]]).toEqual([1, 3]);
  });

  it('counted_round_costs_wrong_players_a_life (the skipper follows the majority)', () => {
    const h = oneTicket([[2, [2, 0, 0, 0], 1], [2, [1, 0, 0, 0], 2], [1, [1, 0, 0, 0], 1], [1, [0, 0, 0, 0], 1]]);
    expect(applyRound(h, 0, 1, 2, false)).toEqual({reason: REASON.counted, tickets: 2, wallets: 2});
    expect(h.alive).toBe(3);
    expect([h.tickets[cell(2, NONE)], h.tickets[cell(1, NONE)]]).toEqual([1, 2]);
  });

  it('void_nobody_and_lone_survivor_do_not_count', () => {
    let h = oneTicket([[1, [1, 0, 0, 0], 1], [1, [2, 0, 0, 0], 1]]);
    expect(applyRound(h, 0, 1, null, true).reason).toBe(REASON.void);
    expect(h.alive).toBe(2);
    h = oneTicket([[1, NONE, 2]]);
    expect(applyRound(h, 0, null, 1, true).reason).toBe(REASON.nobodyPicked);
    h = oneTicket([[1, [2, 0, 0, 0], 1]]);
    expect(applyRound(h, 0, 2, 1, true).reason).toBe(REASON.loneSurvivor);
    expect(h.alive).toBe(1);
    // reason() alone: another slot's picks do not count for this round.
    const other = oneTicket([[2, [1, 2, 0, 0], 2]]);
    expect(reason(other.tickets, other.aliveWallets, 1, 1, 1)).toBe(REASON.everyoneWrong);
  });

  it('bonus_gives_the_minority_pickers_a_second_life_and_caps_at_two', () => {
    const h = oneTicket([[1, [2, 0, 3, 0], 2], [2, [0, 1, 3, 1], 1], [1, [0, 0, 1, 0], 1], [2, [3, 0, 1, 0], 4], [2, NONE, 1]]);
    expect(applyRound(h, 2, 1, 3, true)).toEqual({reason: REASON.counted, tickets: 1, wallets: 1});
    expect(h.alive).toBe(8);
    expect(h.tickets[cell(2, [2, 0, 0, 0])]).toBe(2); // bonus: lives 1 to 2
    expect(h.tickets[cell(2, [0, 1, 0, 1])]).toBe(1); // already two: keeps two
    expect(h.tickets[cell(1, [3, 0, 0, 0])]).toBe(4); // wrong with two lives: keeps one
    expect(h.tickets[cell(1, NONE)]).toBe(1); // the skipper follows the wrong majority
    expect(h.tickets.reduce((x, y) => x + y, 0)).toBe(8);
    // The same round without the bonus leaves the right lives-1 pickers at one life.
    const h2 = oneTicket([[1, [2, 0, 3, 0], 2], [1, [0, 0, 1, 0], 1]]);
    applyRound(h2, 2, 1, 3, false);
    expect(h2.tickets[cell(1, [2, 0, 0, 0])]).toBe(2);
  });

  it('a_bonus_moved_up_is_not_applied_twice', () => {
    const h = oneTicket([[1, [2, 0, 0, 0], 1], [1, [1, 0, 0, 0], 1], [1, [1, 0, 0, 0], 1], [1, [1, 0, 0, 0], 1]]);
    expect(applyRound(h, 0, 1, 2, true)).toEqual({reason: REASON.counted, tickets: 3, wallets: 3});
    expect([h.alive, h.tickets[cell(2, NONE)]]).toEqual([1, 1]);
    expect(replayRound(1, 2, 1, 2, true, true)).toBe(2);
  });

  it('replay_gives_the_bonus_only_to_pickers_and_caps_it', () => {
    expect(replayRound(1, 3, 1, 3, true, true)).toBe(2);
    expect(replayRound(2, 3, 1, 3, true, true)).toBe(2);
    expect(replayRound(1, 0, 3, 3, true, true)).toBe(1); // a skipper never gets the bonus
    expect(replayRound(1, 3, 1, 3, false, true)).toBe(1); // not counted
    expect(replayRound(2, 1, 1, 3, true, true)).toBe(1);
    expect(replayRound(1, 1, 1, 3, true, true)).toBe(0);
    // Without the bonus: a right pick keeps the lives, a skip follows the majority.
    expect(replayRound(1, 0, 1, 2, true, false)).toBe(0);
    expect(replayRound(1, 2, 1, 2, true, false)).toBe(1);
    expect(replayRound(0, 2, 2, 2, true, true)).toBe(0);
  });

  it('lone_survivor_is_one_player_whatever_its_tickets', () => {
    // One player with three tickets is alone: the round does not count.
    const h = crowdOf([[1, [1, 0, 0, 0], 1, 3]]);
    expect(applyRound(h, 0, 1, 2, false).reason).toBe(REASON.loneSurvivor);
    expect([h.alive, h.aliveWallets]).toEqual([3, 1]);
    // Two players of one ticket each are not.
    expect(applyRound(crowdOf([[1, [1, 0, 0, 0], 1, 1], [1, [2, 0, 0, 0], 1, 1]]), 0, 1, 2, false).reason).toBe(REASON.counted);
    // reason() reads the wallet count, not the ticket total.
    const many = crowdOf([[1, [2, 0, 0, 0], 1, 5]]);
    expect(reason(many.tickets, many.aliveWallets, 0, 1, 2)).toBe(REASON.loneSurvivor);
    expect(reason(many.tickets, 2, 0, 1, 2)).toBe(REASON.counted);
  });

  it('knock_outs_count_tickets_and_players_apart', () => {
    const h = crowdOf([[1, [2, 0, 0, 0], 1, 5], [1, [1, 0, 0, 0], 2, 3]]);
    expect(applyRound(h, 0, 1, 2, false)).toEqual({reason: REASON.counted, tickets: 3, wallets: 2});
    expect([h.alive, h.aliveWallets]).toEqual([5, 1]);
    expect([h.tickets[cell(1, NONE)], h.wallets[cell(1, NONE)]]).toEqual([5, 1]);
  });

  it('a_bonus_moves_tickets_and_players_together', () => {
    const h = crowdOf([[1, [2, 0, 0, 0], 1, 4], [2, [1, 0, 0, 0], 3, 9]]);
    expect(applyRound(h, 0, 1, 2, true)).toEqual({reason: REASON.counted, tickets: 0, wallets: 0});
    expect([h.tickets[cell(2, NONE)], h.wallets[cell(2, NONE)]]).toEqual([4, 1]);
    expect([h.tickets[cell(1, NONE)], h.wallets[cell(1, NONE)]]).toEqual([9, 3]);
    expect([h.alive, h.aliveWallets]).toEqual([13, 4]);
  });

  it('canonical_order_is_event_time_then_round', () => {
    expect(inCanonicalOrder(0, 0, 0, 0)).toBe(true); // the first round at any time
    expect(inCanonicalOrder(100, 3, 100, 3)).toBe(true);
    expect(inCanonicalOrder(100, 3, 100, 2)).toBe(false); // same event, same round again
    expect(inCanonicalOrder(100, 3, 100, 1)).toBe(false); // same event, an older round after a newer
    expect(inCanonicalOrder(100, 3, 101, 0)).toBe(true); // a later event, any round
    expect(inCanonicalOrder(100, 3, 99, 23)).toBe(false); // an earlier event
  });

  it('fee_and_split', () => {
    expect(roundFee(1_000_000n)).toBe(20_000n);
    expect(roundFee(49n)).toBe(0n);
    expect(roundFee(U64_MAX)).toBe(U64_MAX / 50n);
    expect(split(100n, 3)).toEqual({prize: 33n, dust: 1n});
    expect(split(100n, 0)).toBeNull();
    expect(() => roundFee(-1n)).toThrow(RangeError);
    expect(() => roundFee(U64_MAX + 1n)).toThrow(RangeError);
    expect(() => split(100n, -1)).toThrow(RangeError);
  });

  it('money_is_conserved_through_fees_and_split, plus seeded random pots of tickets', () => {
    const entries = 997n * 1_000_000n;
    let pot = entries, fees = 0n;
    for (let i = 0; i < 30; i += 1) {
      const f = roundFee(pot);
      pot -= f;
      fees += f;
      expect(pot + fees).toBe(entries);
    }
    for (const s of [1, 2, 3, 7, 997]) {
      const {prize, dust} = split(pot, s)!;
      expect(prize * BigInt(s) + dust).toBe(pot);
      expect(dust < BigInt(s)).toBe(true);
    }
    const rand = prng(66);
    for (let i = 0; i < 500; i += 1) {
      const tickets = 2 + (rand() % 5000), entry = 1n + BigInt(rand() % 50_000_000);
      const counted = rand() % 25, survivors = 1 + (rand() % tickets);
      let p = BigInt(tickets) * entry, f = 0n;
      for (let k = 0; k < counted; k += 1) {
        const fee = roundFee(p);
        p -= fee;
        f += fee;
      }
      const {prize, dust} = split(p, survivors)!;
      expect(prize * BigInt(survivors) + dust + f).toBe(BigInt(tickets) * entry);
      expect(dust < BigInt(survivors)).toBe(true);
    }
  });
});

// ----- engine.rs model check: the histogram application plus the lazy per-entry replay against a
// direct per-player model of the rules, op for op (engine.rs tests `run`), with tickets.

type ModelRound = {slot: number; outcomes: number; tally: number[]; majority: number; winner: number; counted: boolean; openHalf: number; bonus: boolean};
type Seen = {bonus: number; second: number; regain: number; capped: number};
type Op = readonly [number, number, number, number, number];
const HALF = -1;
/** Fast checks for the hot loop; `expect` runs only on a mismatch, for its diff. */
const sameArray = (a: readonly number[], b: readonly number[]) => a.length === b.length && a.every((x, i) => x === b[i]);
function check<T>(actual: T, expected: T, ok: boolean, message: string): void {
  if (!ok) expect(actual, message).toEqual(expected);
}

/** Tickets of player `p`: one to four, varying with `seed` (engine.rs `tickets_of`). */
const ticketsOf = (p: number, seed: number) => 1 + ((p * 5 + seed) % 4);

function runModel(nPlayers: number, seed: number, ops: readonly Op[]): Seen {
  const tickets = Array.from({length: nPlayers}, (_, p) => ticketsOf(p, seed));
  const seen: Seen = {bonus: 0, second: 0, regain: 0, capped: 0};
  const bonuses = new Array<number>(nPlayers).fill(0);
  const lostAfterBonus = new Array<boolean>(nPlayers).fill(false);
  // Direct model.
  const lives = new Array<number>(nPlayers).fill(START_LIVES);
  const picks = Array.from({length: nPlayers}, () => new Array<number>(24).fill(0));
  const rounds: ModelRound[] = [];
  const slots: (number | null)[] = new Array<number | null>(MAX_OPEN).fill(null);
  const steps: number[] = [];
  let half = 1, clock = 0, lastRoundPlusOne = 0;
  // Chain view.
  const ch: Crowd = {tickets: new Array<number>(CELLS).fill(0), wallets: new Array<number>(CELLS).fill(0), alive: tickets.reduce((x, y) => x + y, 0), aliveWallets: nPlayers};
  ch.tickets[cell(START_LIVES, NONE)] = ch.alive;
  ch.wallets[cell(START_LIVES, NONE)] = ch.aliveWallets;
  const entryLives = new Array<number>(nPlayers).fill(START_LIVES);
  const cursor = new Array<number>(nPlayers).fill(0);
  const sync = (p: number) => {
    while (cursor[p]! < steps.length) {
      const k = steps[cursor[p]!]!;
      if (k !== HALF) {
        const r = rounds[k]!;
        entryLives[p] = replayRound(entryLives[p]!, picks[p]![k]!, r.majority, r.winner, r.counted, r.bonus);
      }
      cursor[p]! += 1;
    }
  };
  const openPicks = (p: number) => slots.map(k => (k === null ? 0 : picks[p]![k]!));
  const entryCell = (p: number) => cell(entryLives[p]!, openPicks(p));

  for (const [op, a, b, c, d] of ops) {
    switch (op % 5) {
      case 0: { // open a round in a free slot
        const slot = slots.indexOf(null);
        if (rounds.length >= 24 || slot < 0) break;
        slots[slot] = rounds.length;
        rounds.push({slot, outcomes: 2 + (a % 2), tally: [0, 0, 0], majority: 0, winner: 0, counted: false, openHalf: half, bonus: false});
        break;
      }
      case 1:
      case 2: { // one player picks, or (a % 4 == 0) every player as a skewed crowd
        const open = slots.filter((k): k is number => k !== null);
        if (open.length === 0) break;
        const k = open[b % open.length]!;
        const outcomes = rounds[k]!.outcomes;
        const crowd = a % 4 === 0;
        const pickers = crowd ? Array.from({length: nPlayers}, (_, p) => p) : [a % nPlayers];
        for (const p of pickers) {
          sync(p);
          check(entryLives[p], lives[p], entryLives[p] === lives[p], 'replay drifted');
          if (lives[p] === 0 || picks[p]![k] !== 0) continue;
          let outcome: number;
          if (crowd) {
            const r8 = (p * 7 + c) % 8;
            if (r8 === 5) continue;
            outcome = r8 <= 4 ? 1 : 2 + (c % (outcomes - 1));
          } else {
            outcome = 1 + (c % outcomes);
          }
          const old = entryCell(p);
          picks[p]![k] = outcome;
          rounds[k]!.tally[outcome - 1]! += tickets[p]!;
          const next = entryCell(p);
          ch.tickets[old]! -= tickets[p]!;
          ch.tickets[next]! += tickets[p]!;
          ch.wallets[old]! -= 1;
          ch.wallets[next]! += 1;
        }
        break;
      }
      case 3: { // apply an open round in the canonical order
        const open = slots.filter((k): k is number => k !== null);
        if (open.length === 0) break;
        const k = open[a % open.length]!;
        const ts = clock + (d % 3);
        if (!inCanonicalOrder(clock, lastRoundPlusOne, ts, k)) break;
        clock = ts;
        lastRoundPlusOne = k + 1;
        const r = rounds[k]!;
        const maj = majority(r.tally, r.outcomes, () => BigInt(b));
        const winner = b % 5 === 0 ? null : maj !== null && Math.floor(b / 5) % 2 === 0 ? maj : 1 + (c % r.outcomes);
        // Direct model, as the rules read.
        const alive = lives.flatMap((l, p) => (l > 0 ? [p] : []));
        const eff = (p: number) => picks[p]![k] || maj || 0;
        const counted = winner !== null && maj !== null && alive.length > 1 && alive.some(p => eff(p) === winner);
        const total = r.tally.reduce((x, y) => x + y, 0);
        const bonus = counted && r.openHalf === 2 && 3 * r.tally[winner! - 1]! < total;
        let knocked = 0, knockedW = 0;
        if (counted) {
          for (const p of alive) {
            if (eff(p) !== winner) {
              lives[p]! -= 1;
              if (bonuses[p]! > 0) lostAfterBonus[p] = true;
              if (lives[p] === 0) {
                knocked += tickets[p]!;
                knockedW += 1;
              }
            } else if (bonus && picks[p]![k] === winner) {
              if (lives[p] === 2) {
                seen.capped += 1;
              } else {
                seen.bonus += 1;
                if (bonuses[p]! > 0) seen.second += 1;
                if (lostAfterBonus[p]) seen.regain += 1;
                bonuses[p]! += 1;
                lives[p] = 2;
              }
            }
          }
        }
        // Chain view.
        const eligible = r.openHalf === 2 && winner !== null && bonusEligible(r.tally, winner);
        const out = applyRound(ch, r.slot, maj, winner, eligible);
        check(out.reason === REASON.counted, counted, (out.reason === REASON.counted) === counted, 'counted');
        check([out.tickets, out.wallets], [knocked, knockedW], out.tickets === knocked && out.wallets === knockedW, 'knocked out');
        Object.assign(r, {majority: maj ?? 0, winner: winner ?? 0, counted, bonus});
        slots[r.slot] = null;
        steps.push(k);
        break;
      }
      default: // halftime once; lives do not change
        if (half !== 1) break;
        half = 2;
        steps.push(HALF);
    }
    // Invariants after every op.
    const aliveModel = lives.filter(l => l > 0).length;
    const aliveTickets = lives.reduce((n, l, p) => n + (l > 0 ? tickets[p]! : 0), 0);
    check([ch.alive, ch.aliveWallets], [aliveTickets, aliveModel], ch.alive === aliveTickets && ch.aliveWallets === aliveModel, 'alive');
    if (aliveModel < 1) throw new Error('a counted round must leave a survivor');
    const expectT = new Array<number>(CELLS).fill(0), expectW = new Array<number>(CELLS).fill(0);
    for (let p = 0; p < nPlayers; p += 1) {
      if (lives[p] === 0) continue;
      expectT[cell(lives[p]!, openPicks(p))]! += tickets[p]!;
      expectW[cell(lives[p]!, openPicks(p))]! += 1;
    }
    check(ch.tickets, expectT, sameArray(ch.tickets, expectT), 'ticket histogram differs from the per-player model');
    check(ch.wallets, expectW, sameArray(ch.wallets, expectW), 'player histogram differs from the per-player model');
  }
  for (let p = 0; p < nPlayers; p += 1) {
    sync(p);
    check(entryLives[p], lives[p], entryLives[p] === lives[p], 'replay at the end');
  }
  return seen;
}

describe('engine.rs model check: histogram + lazy replay versus a per-player model, with tickets', () => {
  it('histogram_matches_per_player_model and model_check_reaches_every_bonus_path (seeded)', () => {
    const rand = prng(0x9e3779b9);
    const total: Seen = {bonus: 0, second: 0, regain: 0, capped: 0};
    for (let i = 0; i < 1200; i += 1) {
      const n = 1 + (rand() % 23), len = rand() % 160;
      const ops = Array.from({length: len}, (): Op => {
        const v = rand();
        return [v & 0xff, (v >>> 8) & 0xff, (v >>> 16) & 0xff, (v >>> 24) & 0xff, rand() & 0xff];
      });
      const s = runModel(n, rand() % 256, ops);
      total.bonus += s.bonus;
      total.second += s.second;
      total.regain += s.regain;
      total.capped += s.capped;
    }
    expect(Object.values(total).every(n => n > 0), JSON.stringify(total)).toBe(true);
  });
});

// logic/tests.rs scenarios replayed through the MODEL engine (same params: T0, 5 USDC, 60 s window, 10 s delta).
const T0 = 1_000_000, ENTRY = 5_000_000n, W = 60;
const PARAMS = {battleId: 7n, matchId: new Uint8Array(32).fill(1), rulesHash: new Uint8Array(32).fill(2), entryAmount: ENTRY, minPlayers: 2, joinDeadline: T0 + 100, windowSecs: W, deltaSecs: 10};
const battle = () => new ModelEngine(PARAMS, T0);
/** One player per element, holding that many tickets, started at T0 + 100 (logic/tests.rs `live_tickets`). */
function liveTickets(tickets: readonly number[]): [ModelEngine, string[]] {
  const e = battle();
  const players = tickets.map((_, i) => `p${i}`);
  players.forEach((p, i) => expect(e.join(p, tickets[i]!, T0 + 1)).toBe(BigInt(tickets[i]!) * ENTRY));
  expect(e.start(T0 + 100)).toBe(true);
  return [e, players];
}
const live = (n: number) => liveTickets(new Array<number>(n).fill(1));
function code(run: () => unknown): string | null {
  try {
    run();
    return null;
  } catch (error) {
    if (error instanceof ProgramError) return error.code;
    throw error;
  }
}
const lives = (b: ModelEngine) => b.players.map(p => p.lives);

describe('logic.rs scenarios on the MODEL engine', () => {
  it('picks_only_inside_window_once_and_in_range', () => {
    const [b, [p0, p1]] = live(3);
    const k = b.openRound(0, 0, 0, 3, false, T0 + 200);
    expect(code(() => b.submitPick(p0!, k, 0, T0 + 200))).toBe('InvalidOutcome');
    expect(code(() => b.submitPick(p0!, k, 4, T0 + 200))).toBe('InvalidOutcome');
    b.submitPick(p0!, k, 1, T0 + 200 + W - 1);
    expect(code(() => b.submitPick(p0!, k, 2, T0 + 201))).toBe('AlreadyPicked');
    expect(code(() => b.submitPick(p1!, k, 2, T0 + 200 + W))).toBe('WindowClosed');
    expect(code(() => b.submitPick(p1!, 5, 1, T0 + 201))).toBe('RoundNotOpen');
    expect(b.rounds[0]!.tally).toEqual([1, 0, 0]);
  });

  it('early_close_ends_the_window', () => {
    const [b, [p0]] = live(2);
    const k = b.openRound(0, 0, 0, 3, false, T0 + 200);
    b.closeWindow(k, T0 + 210);
    expect(code(() => b.submitPick(p0!, k, 1, T0 + 210))).toBe('WindowClosed');
    expect(code(() => b.closeWindow(k, T0 + 211))).toBe('WindowClosed');
  });

  it('resolve_checks_window_order_and_half', () => {
    const [b, [p0]] = live(2);
    const k = b.openRound(0, 0, 0, 3, false, T0 + 200);
    b.submitPick(p0!, k, 1, T0 + 201);
    const end = T0 + 200 + W;
    expect(code(() => b.resolveRound(k, 1, end - 1, 1, end - 1, never))).toBe('WindowOpen');
    expect(code(() => b.resolveRound(k, 1, end + 1, 1, end, never))).toBe('EventTimeOutOfOrder');
    expect(code(() => b.resolveRound(k, 1, end + 20, 2, end + 20, never))).toBe('WrongHalf');
    expect(code(() => b.resolveRound(k, 4, end + 20, 1, end + 20, never))).toBe('InvalidOutcome');
    b.resolveRound(k, 1, end + 20, 1, end + 20, never);
    expect(code(() => b.resolveRound(k, 1, end + 20, 1, end + 20, never))).toBe('RoundNotOpen');
    // Answers must not go back in match time.
    const k2 = b.openRound(0, 0, 0, 3, false, end + 20);
    b.submitPick(p0!, k2, 1, end + 21);
    expect(code(() => b.resolveRound(k2, 1, end + 19, 1, end + 20 + W + 30, never))).toBe('EventTimeOutOfOrder');
  });

  it('same_event_rounds_apply_in_canonical_order', () => {
    for (const reversed of [false, true]) {
      const [b, [x, y]] = live(2);
      b.halftime();
      const t = T0 + 200;
      const a = b.openRound(0, 0, 0, 2, false, t);
      const bb = b.openRound(0, 0, 0, 2, false, t);
      for (const [p, k, o] of [[x!, a, 2], [y!, a, 1], [x!, bb, 1], [y!, bb, 2]] as const) b.submitPick(p, k, o, t + 1);
      const ev = t + 300;
      if (reversed) {
        b.resolveRound(bb, 1, ev, 2, ev, () => 0n);
        expect(code(() => b.resolveRound(a, 1, ev, 2, ev, () => 0n))).toBe('EventTimeOutOfOrder');
        expect(b.rounds[a]!.status).toBe(ROUND_STATUS.open);
      } else {
        const first = b.resolveRound(a, 1, ev, 2, ev, () => 0n);
        const second = b.resolveRound(bb, 1, ev, 2, ev, () => 0n);
        expect([first.reason, second.reason, b.alive]).toEqual([REASON.counted, REASON.loneSurvivor, 1]);
        b.endMatch(ev);
        b.finalize();
        expect(code(() => b.claimPrize(x!))).toBe('PlayerOut');
        expect(b.claimPrize(y!)).toBe(2n * ENTRY - (2n * ENTRY) / 50n);
      }
    }
  });

  it('round_keeps_its_cause_seq and its open half; the Battle keeps its canonical position', () => {
    const [b, [p0]] = live(2);
    const k = b.openRound(4321, 0, 0, 3, false, T0 + 200);
    expect(b.battleAccount('mint', 'vault').rounds[k]).toMatchObject({causeSeq: 4321, openHalf: 1, bonus: 0});
    expect(() => b.openRound(0x10000, 0, 0, 3, false, T0 + 200)).toThrow(RangeError);
    b.submitPick(p0!, k, 1, T0 + 201);
    const ev = T0 + 200 + W + 10;
    b.resolveRound(k, 1, ev, 1, ev, never);
    const acc = b.battleAccount('mint', 'vault');
    expect([acc.lastEventTs, acc.lastRoundPlusOne]).toEqual([BigInt(ev), k + 1]);
  });

  it('answer_in_first_window_is_void_and_free', () => {
    const [b, [p0, p1]] = live(2);
    const k = b.openRound(0, 0, 0, 3, false, T0 + 200);
    b.submitPick(p0!, k, 1, T0 + 201);
    b.submitPick(p1!, k, 2, T0 + 201);
    const ev = T0 + 200 + W + 10 - 1;
    const a = b.resolveRound(k, 1, ev, 1, ev, () => 0n);
    expect(a.reason).toBe(REASON.void);
    expect([a.fee, b.pot, b.alive]).toEqual([0n, 2n * ENTRY, 2]);
  });

  it('counted_round_takes_two_percent_and_the_only_life_of_the_wrong', () => {
    const [b, [p0, p1, p2]] = live(3);
    const k = b.openRound(0, 0, 0, 3, false, T0 + 200);
    b.submitPick(p0!, k, 1, T0 + 201);
    b.submitPick(p1!, k, 2, T0 + 201);
    b.submitPick(p2!, k, 2, T0 + 201);
    const ev = T0 + 200 + W + 10;
    const a = b.resolveRound(k, 1, ev, 1, ev, never);
    expect([a.reason, a.knockedOut, a.bonus]).toEqual([REASON.counted, 2, false]);
    expect(a.fee).toBe((3n * ENTRY) / 50n);
    expect(b.pot + b.feeTotal).toBe(3n * ENTRY);
    expect(lives(b)).toEqual([1, 0, 0]);
    expect([b.hist[cell(1, NONE)], b.alive]).toEqual([1, 1]);
  });

  it('halftime_needs_first_half_rounds_closed_and_keeps_lives', () => {
    const [b] = live(2);
    const k = b.openRound(0, 0, 0, 3, false, T0 + 200);
    b.openRound(0, 2, 1, 2, true, T0 + 200);
    expect(code(() => b.halftime())).toBe('FirstHalfRoundOpen');
    const ev = T0 + 400;
    b.resolveRound(k, 3, ev, 1, ev, never);
    const before = [...b.hist];
    b.halftime();
    expect(b.hist).toEqual(before); // halftime changes no lives (rule s1_h2)
    expect(b.hist[cell(1, NONE)]).toBe(2);
    expect(code(() => b.halftime())).toBe('WrongHalf');
    // The red-card round crossed halftime and is answered in the second half.
    expect(code(() => b.endMatch(ev))).toBe('RoundsStillOpen');
    b.resolveRound(1, 2, ev + 1, 2, ev + 1, never);
    b.endMatch(ev + 2);
  });

  /** Four players; one picks 1, three pick 2; the answer 1 has 1 of 4 picks (logic/tests.rs `minority_round`). */
  function minorityRound(openInSecondHalf: boolean) {
    const [b, ps] = live(4);
    const t = T0 + 200;
    if (openInSecondHalf) b.halftime();
    const k = b.openRound(0, 2, 1, 2, true, t);
    expect(b.rounds[k]!.openHalf).toBe(openInSecondHalf ? 2 : 1);
    for (const [p, o] of [[0, 1], [1, 2], [2, 2], [3, 2]] as const) b.submitPick(ps[p]!, k, o, t + 1);
    if (!openInSecondHalf) b.halftime();
    const ev = t + 300;
    return {b, ps, a: b.resolveRound(k, 1, ev, 2, ev, never)};
  }

  it('second_half_minority_pick_gives_a_second_life', () => {
    const {b, ps, a} = minorityRound(true);
    expect([a.reason, a.knockedOut, a.bonus]).toEqual([REASON.counted, 3, true]);
    expect(b.rounds[0]!.bonus).toBe(1);
    expect(lives(b)).toEqual([2, 0, 0, 0]);
    expect([b.alive, b.hist[cell(2, NONE)]]).toEqual([1, 1]);
    // The bonus life is on the histogram too: the next pick moves the entry out of its cell.
    const t = T0 + 600;
    const k = b.openRound(0, 0, 0, 3, false, t);
    b.submitPick(ps[0]!, k, 3, t);
    expect(b.rounds[k]!.slot).toBe(0);
    expect(b.hist[cell(2, [3, 0, 0, 0])]).toBe(1);
    expect(b.entryAccount('battle', ps[0]!)!.lives).toBe(2);
  });

  it('round_opened_in_the_first_half_gives_no_bonus', () => {
    const {b, a} = minorityRound(false);
    expect([a.reason, a.knockedOut, a.bonus]).toEqual([REASON.counted, 3, false]);
    expect(b.rounds[0]!.bonus).toBe(0);
    expect(lives(b)).toEqual([1, 0, 0, 0]);
    expect(b.hist[cell(1, NONE)]).toBe(1);
  });

  it('lone_survivor_stops_fees; a qualifying tally of an uncounted round gives no bonus', () => {
    const [b, [p0, p1]] = live(2);
    let k = b.openRound(0, 0, 0, 2, false, T0 + 200);
    b.submitPick(p0!, k, 1, T0 + 201);
    b.submitPick(p1!, k, 2, T0 + 201);
    let t = T0 + 300;
    // One pick each: a tie, nobody skipped. Player 1 has one life and is out.
    b.resolveRound(k, 1, t, 1, t, () => 0n);
    expect(b.alive).toBe(1);
    b.halftime();
    const pot = b.pot;
    k = b.openRound(0, 0, 0, 2, false, t);
    t += 100;
    expect(b.resolveRound(k, 2, t, 2, t, () => 0n).reason).toBe(REASON.nobodyPicked);
    k = b.openRound(0, 0, 0, 2, false, t);
    b.submitPick(p0!, k, 1, t);
    expect(code(() => b.submitPick(p1!, k, 1, t))).toBe('PlayerOut');
    t += 100;
    const a = b.resolveRound(k, 2, t, 2, t, never);
    expect(a.reason).toBe(REASON.loneSurvivor);
    expect(b.pot).toBe(pot);
    expect(bonusEligible(b.rounds[k]!.tally, 2)).toBe(true);
    expect([a.bonus, b.rounds[k]!.bonus]).toEqual([false, 0]);
  });

  it('everyone_wrong_round_gives_no_bonus_even_when_its_tally_qualifies', () => {
    const [b, es] = live(4);
    b.halftime();
    const t = T0 + 200;
    const ka = b.openRound(0, 0, 0, 2, false, t);
    const kb = b.openRound(0, 0, 0, 2, false, t);
    for (const [p, oa, ob] of [[0, 1, 2], [1, 2, 1], [2, 2, 1], [3, 2, 1]] as const) {
      b.submitPick(es[p]!, ka, oa, t + 1);
      b.submitPick(es[p]!, kb, ob, t + 1);
    }
    const ev = t + 300;
    let a = b.resolveRound(kb, 1, ev, 2, ev, never);
    expect([a.reason, a.knockedOut, b.alive]).toEqual([REASON.counted, 1, 3]);
    a = b.resolveRound(ka, 1, ev + 1, 2, ev + 1, never);
    expect([a.reason, a.bonus, b.alive]).toEqual([REASON.everyoneWrong, false, 3]);
    expect(bonusEligible(b.rounds[ka]!.tally, 1)).toBe(true);
    expect(b.rounds[ka]!.bonus).toBe(0);
    expect(lives(b)).toEqual([0, 1, 1, 1]);
  });

  it('full_cycle_conserves_money (bonus in the second half, a tie, claims and the treasury)', () => {
    const [b, es] = live(8);
    let t = T0 + 200;
    // Round 0 (H1): players 0-6 pick 1, player 7 skips and follows the majority 1; all right.
    let k = b.openRound(0, 0, 0, 3, false, t);
    for (const e of es.slice(0, 7)) b.submitPick(e, k, 1, t + 1);
    t += 300;
    let a = b.resolveRound(k, 1, t, 1, t, never);
    expect([a.reason, a.bonus, b.alive]).toEqual([REASON.counted, false, 8]);
    b.halftime();
    // Round 1 (H2): 0 and 1 pick 3, 2-5 pick 1, 6 picks 2, 7 skips. The answer 3 has 2 of 7 picks:
    // 0 and 1 get a second life; the rest, the skipper with them (majority 1), lose their only life.
    k = b.openRound(0, 1, 2, 3, false, t);
    for (const [p, o] of [[0, 3], [1, 3], [2, 1], [3, 1], [4, 1], [5, 1], [6, 2]] as const) b.submitPick(es[p]!, k, o, t + 1);
    t += 300;
    a = b.resolveRound(k, 3, t, 2, t, never);
    expect([a.majority, a.reason, a.bonus]).toEqual([1, REASON.counted, true]);
    expect([a.knockedOut, b.alive]).toEqual([6, 2]);
    // Round 2 (H2): a 1-1 tie, the draw makes 1 the majority; answer 1. Player 1 is wrong and keeps
    // the bonus life; 1 of 2 picks is not fewer than a third, so no bonus.
    k = b.openRound(0, 0, 0, 2, false, t);
    b.submitPick(es[0]!, k, 1, t + 1);
    b.submitPick(es[1]!, k, 2, t + 1);
    t += 300;
    a = b.resolveRound(k, 1, t, 2, t, () => 0n);
    expect([a.reason, a.bonus, a.knockedOut, b.alive]).toEqual([REASON.counted, false, 0, 2]);
    expect([b.entryAccount('battle', es[0]!)!.lives, lives(b)[0], lives(b)[1]]).toEqual([2, 2, 1]);
    expect(code(() => b.finalize())).toBe('NotEnded');
    b.endMatch(t);
    expect(code(() => b.claimPrize(es[1]!))).toBe('NotFinal');
    const {prize, dust} = b.finalize();
    let paid = 0n;
    es.forEach((e, p) => {
      const result = code(() => (paid += b.claimPrize(e)));
      expect(result).toBe(p <= 1 ? null : 'PlayerOut');
      if (result === null) expect(code(() => b.claimPrize(e))).toBe('AlreadyClaimed');
    });
    expect(paid).toBe(2n * prize);
    expect(b.vault).toBe(b.feeTotal + dust);
    expect(paid + b.feeTotal + dust).toBe(8n * ENTRY);
  });

  it('three_second_half_goals_replay: reasons [1,1,5,5,5,5,5] and two fees', () => {
    const [b, [p0, p1]] = live(2);
    const kick = T0 + 100, at = (min: number) => kick + min * 60;
    let k = b.openRound(0, 0, 0, 3, false, at(0));
    b.submitPick(p0!, k, 3, at(0));
    b.submitPick(p1!, k, 3, at(0));
    b.resolveRound(k, 3, at(45), 1, at(45), never);
    b.halftime();
    k = b.openRound(0, 0, 0, 3, false, at(46));
    b.submitPick(p0!, k, 1, at(46));
    b.submitPick(p1!, k, 3, at(46));
    b.resolveRound(k, 1, at(55), 2, at(55), () => 0n);
    expect(b.alive).toBe(1);
    let ng = b.openRound(0, 0, 0, 3, false, at(55));
    const eqAway = b.openRound(0, 1, 2, 2, false, at(55));
    b.submitPick(p0!, ng, 2, at(55));
    b.submitPick(p0!, eqAway, 1, at(55));
    expect(code(() => b.submitPick(p1!, ng, 2, at(55)))).toBe('PlayerOut');
    b.resolveRound(ng, 2, at(85), 2, at(85), never);
    b.resolveRound(eqAway, 1, at(85), 2, at(85), never);
    ng = b.openRound(0, 0, 0, 3, false, at(85));
    b.submitPick(p0!, ng, 2, at(85));
    b.resolveRound(ng, 2, at(93), 2, at(93), never);
    ng = b.openRound(0, 0, 0, 3, false, at(93));
    const eqHome = b.openRound(0, 1, 1, 2, false, at(93));
    b.submitPick(p0!, ng, 3, at(93));
    b.submitPick(p0!, eqHome, 2, at(93));
    b.resolveRound(ng, 3, at(95), 2, at(95), never);
    b.resolveRound(eqHome, 2, at(95), 2, at(95), never);
    expect(b.rounds).toHaveLength(7);
    b.endMatch(at(96));
    const {prize, dust} = b.finalize();
    const f1 = roundFee(2n * ENTRY), f2 = roundFee(2n * ENTRY - f1);
    expect(b.feeTotal).toBe(f1 + f2);
    expect(b.rounds.map(r => r.reason)).toEqual([1, 1, 5, 5, 5, 5, 5]);
    expect([b.alive, dust]).toEqual([1, 0n]);
    expect(b.claimPrize(p0!)).toBe(prize);
    expect(prize + b.feeTotal).toBe(2n * ENTRY);
  });

  it('join_buys_tickets_and_tops_up_until_the_deadline', () => {
    const b = battle();
    expect(code(() => b.join('zero', 0, T0 + 1))).toBe('InvalidTickets');
    expect(b.join('e', 3, T0 + 1)).toBe(3n * ENTRY);
    expect([b.player('e')!.tickets, b.player('e')!.lives]).toEqual([3, START_LIVES]);
    expect(code(() => b.addTickets('e', 0, T0 + 2))).toBe('InvalidTickets');
    expect(b.addTickets('e', 2, T0 + 99)).toBe(2n * ENTRY);
    expect(code(() => b.addTickets('e', 1, T0 + 100))).toBe('JoinClosed');
    expect(code(() => b.addTickets('nobody', 1, T0 + 2))).toBe('NoEntry');
    b.join('other', 1, T0 + 1);
    const acc = b.battleAccount('mint', 'vault');
    expect([b.player('e')!.tickets, b.player('other')!.tickets, acc.players, acc.tickets, acc.alive, acc.aliveWallets]).toEqual([5, 1, 2, 6, 6, 2]);
    expect([acc.hist[cell(START_LIVES, NONE)], acc.histWallets[cell(START_LIVES, NONE)]]).toEqual([6, 2]);
    // All tickets of the battle and their price must fit the counters.
    expect(code(() => b.addTickets('e', 4_294_967_295 - 5, T0 + 2))).toBe('BattleFull');
    expect(code(() => b.join('huge', 4_294_967_295, T0 + 2))).toBe('BattleFull');
    expect([b.tickets, b.players.length, b.player('e')!.tickets]).toEqual([6, 2, 5]);
    expect(b.start(T0 + 100)).toBe(true);
    expect(b.pot).toBe(6n * ENTRY);
    expect(code(() => b.addTickets('e', 1, T0 + 1))).toBe('NotJoining');
    // The price of every ticket of the battle must fit in u64.
    const rich = new ModelEngine({...PARAMS, entryAmount: U64_MAX / 4n}, T0);
    rich.join('r', 3, T0 + 1);
    expect(code(() => rich.addTickets('r', 2, T0 + 1))).toBe('BattleFull');
    expect(code(() => rich.join('s', 2, T0 + 1))).toBe('BattleFull');
    expect([rich.tickets, rich.player('r')!.tickets]).toEqual([3, 3]);
    expect(rich.vault).toBe(3n * (U64_MAX / 4n));
  });

  it('minimum_players_counts_wallets_not_tickets', () => {
    const b = battle();
    b.join('e', 5, T0 + 1);
    expect(b.start(T0 + 100)).toBe(false);
    expect(b.cancelReason).toBe(CANCEL_REASON.tooFewPlayers);
    expect(b.refund('e')).toBe(5n * ENTRY);
    expect(b.vault).toBe(0n);
  });

  it('tickets_weigh_the_majority_the_bonus_and_the_prize', () => {
    const [b, es] = liveTickets([3, 1, 1, 1, 4]);
    let t = T0 + 200;
    // H1: by tickets the majority is 1 (7 to 2), so the skipper (player 3) follows 1.
    let k = b.openRound(0, 0, 0, 2, false, t);
    for (const [p, o] of [[0, 1], [1, 2], [2, 2], [4, 1]] as const) b.submitPick(es[p]!, k, o, t + 1);
    expect(b.rounds[k]!.tally).toEqual([7, 2, 0]);
    t += 300;
    let a = b.resolveRound(k, 1, t, 1, t, never);
    expect([a.majority, a.reason, a.knockedOut, a.knockedOutWallets]).toEqual([1, REASON.counted, 2, 2]);
    expect([b.alive, b.aliveWallets]).toEqual([8, 3]);
    b.halftime();
    // H2: player 3 (1 ticket) picks 1, players 0 and 4 (7 tickets) pick 2; the answer is 1.
    // By players 1 of 3 picks is not fewer than a third; by tickets 1 of 8 is: a bonus.
    k = b.openRound(0, 0, 0, 2, false, t);
    for (const [p, o] of [[3, 1], [0, 2], [4, 2]] as const) b.submitPick(es[p]!, k, o, t + 1);
    t += 300;
    a = b.resolveRound(k, 1, t, 2, t, never);
    expect([a.reason, a.bonus, a.knockedOut, a.knockedOutWallets]).toEqual([REASON.counted, true, 7, 2]);
    expect([b.alive, b.aliveWallets]).toEqual([1, 1]);
    expect(lives(b)[3]).toBe(2);
    b.endMatch(t);
    const {prize, dust} = b.finalize();
    expect(b.claimPrize(es[3]!)).toBe(prize);
    expect(prize + dust + b.feeTotal).toBe(10n * ENTRY);
  });

  it('lone_survivor_is_one_wallet_whatever_its_tickets', () => {
    const [b, es] = liveTickets([3, 1]);
    let t = T0 + 200;
    let k = b.openRound(0, 0, 0, 2, false, t);
    b.submitPick(es[0]!, k, 1, t + 1);
    b.submitPick(es[1]!, k, 2, t + 1);
    t += 300;
    expect(b.resolveRound(k, 1, t, 1, t, never).reason).toBe(REASON.counted);
    expect([b.alive, b.aliveWallets]).toEqual([3, 1]);
    const pot = b.pot;
    k = b.openRound(0, 0, 0, 2, false, t);
    b.submitPick(es[0]!, k, 2, t + 1);
    t += 300;
    const a = b.resolveRound(k, 2, t, 1, t, never);
    expect([a.reason, a.fee, b.pot]).toEqual([REASON.loneSurvivor, 0n, pot]);
    b.halftime();
    b.endMatch(t);
    const {prize, dust} = b.finalize();
    const paid = b.claimPrize(es[0]!);
    expect([paid, prize]).toEqual([pot - dust, pot / 3n]);
    expect(paid + dust + b.feeTotal).toBe(4n * ENTRY);
  });

  it('a_picked_entry_moves_all_its_tickets', () => {
    const [b, es] = liveTickets([4, 1]);
    const k = b.openRound(0, 0, 0, 3, false, T0 + 200);
    b.submitPick(es[0]!, k, 3, T0 + 201);
    const picks = [0, 0, 0, 0];
    picks[b.rounds[k]!.slot] = 3;
    expect([b.hist[cell(1, NONE)], b.hist[cell(1, picks)]]).toEqual([1, 4]);
    expect([b.histWallets[cell(1, NONE)], b.histWallets[cell(1, picks)]]).toEqual([1, 1]);
    expect(b.rounds[k]!.tally).toEqual([0, 0, 4]);
  });

  it('claims_never_exceed_survivors and refunds_never_exceed_entries, counted in tickets', () => {
    const [b, es] = liveTickets([2, 3]);
    b.halftime();
    b.endMatch(T0 + 200);
    const {prize} = b.finalize();
    // With 3 of the 5 surviving tickets already paid, the entry of 3 would exceed them.
    b.claimed = 3;
    expect(code(() => b.claimPrize(es[1]!))).toBe('MoneyNotConserved');
    expect(b.player(es[1]!)!.claimed).toBe(false);
    expect(b.claimPrize(es[0]!)).toBe(2n * prize);
    expect(b.claimed).toBe(5);
    const c = battle();
    c.join('a', 1, T0 + 1);
    c.join('b', 3, T0 + 1);
    c.cancel(true, CANCEL_REASON.matchCancelled, T0 + 2);
    expect(c.refund('a')).toBe(ENTRY);
    c.refunded = 2;
    expect(code(() => c.refund('b'))).toBe('MoneyNotConserved');
    expect(c.player('b')!.refunded).toBe(false);
    c.refunded = 1;
    expect(c.refund('b')).toBe(3n * ENTRY);
    expect(c.refunded).toBe(c.tickets);
  });

  it('cancel_voids_accrued_fees: the pot is the tickets again', () => {
    const [b, es] = live(3);
    const t = T0 + 200;
    const k = b.openRound(0, 0, 0, 2, false, t);
    for (const [p, o] of [[0, 1], [1, 1], [2, 2]] as const) b.submitPick(es[p]!, k, o, t + 1);
    const a = b.resolveRound(k, 1, t + 300, 1, t + 300, never);
    expect([a.reason, b.feeTotal]).toEqual([REASON.counted, (3n * ENTRY) / 50n]);
    expect(code(() => b.cancel(true, CANCEL_REASON.timeout, t + 301))).toBe('InvalidCancelReason');
    expect(code(() => b.cancel(false, 0, t + 301))).toBe('CannotCancel');
    b.cancel(true, CANCEL_REASON.matchAbandoned, t + 301);
    expect([b.feeTotal, b.pot]).toEqual([0n, 3n * ENTRY]);
    expect(es.reduce((n, e) => n + b.refund(e), 0n)).toBe(3n * ENTRY);
    expect(b.vault).toBe(0n);
  });

  it('create and start refusals match the program', () => {
    expect(code(() => new ModelEngine({...PARAMS, entryAmount: 0n}, T0))).toBe('InvalidEntryAmount');
    expect(code(() => new ModelEngine({...PARAMS, minPlayers: 1}, T0))).toBe('InvalidMinPlayers');
    expect(code(() => new ModelEngine({...PARAMS, joinDeadline: T0}, T0))).toBe('InvalidDeadline');
    expect(code(() => new ModelEngine({...PARAMS, windowSecs: 4}, T0))).toBe('InvalidWindow');
    expect(code(() => new ModelEngine({...PARAMS, deltaSecs: -1}, T0))).toBe('InvalidWindow');
    const b = battle();
    b.join('a', 1, T0 + 99);
    expect(code(() => b.join('b', 1, T0 + 100))).toBe('JoinClosed');
    expect(code(() => b.join('a', 1, T0 + 50))).toBe('AlreadyJoined');
    expect(code(() => b.start(T0 + 99))).toBe('JoinStillOpen');
    expect(b.start(T0 + 100)).toBe(false);
    expect(b.cancelReason).toBe(CANCEL_REASON.tooFewPlayers);
    expect(code(() => b.join('b', 1, T0 + 1))).toBe('NotJoining');
    expect(b.refund('a')).toBe(ENTRY);
    expect(code(() => b.refund('a'))).toBe('AlreadyRefunded');
    expect(code(() => b.refund('nobody'))).toBe('NoEntry');
    expect(b.vault).toBe(0n);
  });
});

describe('the MODEL accounts have the generated Battle and Entry layouts', () => {
  it('encode and decode through the generated codecs without loss, the bonus and tickets included', () => {
    const [b, es] = liveTickets([3, 1, 2]);
    b.halftime();
    const k = b.openRound(77, 0, 0, 3, false, T0 + 200);
    for (const [p, o] of [[1, 2], [0, 1], [2, 1]] as const) b.submitPick(es[p]!, k, o, T0 + 201);
    expect(b.resolveRound(k, 2, T0 + 300, 2, T0 + 300, never)).toMatchObject({reason: REASON.counted, bonus: true, knockedOut: 5, knockedOutWallets: 2});
    const acc = b.battleAccount('11111111111111111111111111111111', '11111111111111111111111111111111');
    const decoded = getBattleDecoder().decode(getBattleEncoder().encode(acc));
    expect(decoded).toEqual(acc);
    expect(decoded.rounds[k]).toMatchObject({openHalf: 2, bonus: 1, tally: [5, 1, 0], causeSeq: 77});
    expect([decoded.tickets, decoded.alive, decoded.aliveWallets, decoded.players]).toEqual([6, 1, 1, 3]);
    expect(decoded.hist.reduce((x, y) => x + y, 0)).toBe(1);
    expect(decoded.histWallets.reduce((x, y) => x + y, 0)).toBe(1);
    const entry = b.entryAccount('11111111111111111111111111111111', es[1]!)!;
    const player = {...entry, player: '11111111111111111111111111111111' as typeof entry.player};
    expect(getEntryDecoder().decode(getEntryEncoder().encode(player))).toEqual(player);
    // Stored lives are as of the cursor (synced at the pick, after halftime); the replay adds the bonus.
    expect([entry.tickets, entry.picks[k], entry.lives, entry.cursor]).toEqual([1, 2, 1, 1]);
    expect(lives(b)[1]).toBe(2);
  });
});

