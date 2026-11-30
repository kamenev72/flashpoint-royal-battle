// TS port of the pure Battle rules in programs/battle/src/engine.rs: lives (rule s1_h2), histogram
// cells, majority with an injected tie-break, the reason a round counts, the bonus life, the round
// application on the ticket and wallet histograms, the per-player replay, fee and split. Same
// constants and the same integer math (bigint for money); tests/battle-rules.test.ts pins it to the
// Rust host tests' expected values and checks the histogram against a per-player model.
//
// Rule s1_h2 (operator, 2026-11-18): one life for the whole match, halftime changes nothing; in a
// counted round whose window opened in the second half, a right pick of an outcome that fewer than a
// third of the round's tally chose gives a second life, never more than two. Tickets (operator,
// 2026-11-19): every pick and life of an entry is every ticket's; the histogram, the tally, the
// majority, the bonus third and the money weigh tickets, and a wallet histogram moved the same way
// makes the lone survivor one wallet, not one ticket.

/** Rounds that may be open at the same time (engine::MAX_OPEN). */
export const MAX_OPEN = 4;
/** Lives of a new entry (engine::START_LIVES). */
export const START_LIVES = 1;
/** A bonus never raises lives above this (engine::MAX_LIVES). */
export const MAX_LIVES = 2;
const SLOT_BITS = 2;
const LIVES_SHIFT = SLOT_BITS * MAX_OPEN;
/** Cells: lives (1 or 2) times a pick (none or 1..=3) in each open slot (engine::CELLS = 512). */
export const CELLS = 1 << (LIVES_SHIFT + 1);
export const MAX_OUTCOMES = 3;
/** Fee per counted round, basis points of the pot (rules 16.11: 2%). */
export const FEE_BPS = 200n;
export const BPS_DENOMINATOR = 10_000n;
const U64_MAX = (1n << 64n) - 1n;

/** engine::Reason, stored on chain as u8. */
export const REASON = Object.freeze({counted: 1, void: 2, nobodyPicked: 3, everyoneWrong: 4, loneSurvivor: 5} as const);
export type Reason = (typeof REASON)[keyof typeof REASON];

function checkLives(lives: number): void {
  if (lives !== 1 && lives !== 2) throw new RangeError('a histogram cell holds 1 or 2 lives');
}

/** Histogram cell of an alive player: `lives` is 1 or 2, `picks[s]` the pick (0..=3) in slot s. */
export function cell(lives: number, picks: ArrayLike<number>): number {
  checkLives(lives);
  if (picks.length !== MAX_OPEN) throw new RangeError(`picks must have ${MAX_OPEN} slots`);
  let c = (lives - 1) << LIVES_SHIFT;
  for (let s = 0; s < MAX_OPEN; s += 1) {
    const p = picks[s]!;
    if (!Number.isInteger(p) || p < 0 || p > MAX_OUTCOMES) throw new RangeError('a pick is 0..=3');
    c |= p << (SLOT_BITS * s);
  }
  return c;
}

export function cellLives(c: number): 1 | 2 {
  return c >> LIVES_SHIFT === 1 ? 2 : 1;
}

export function cellPick(c: number, slot: number): number {
  return (c >> (SLOT_BITS * slot)) & 0b11;
}

function clearSlot(c: number, slot: number): number {
  return c & ~(0b11 << (SLOT_BITS * slot));
}

/** engine::cell_with_pick: the cell whose pick in `slot` is `pick` and whose other bits are `rest`. */
function cellWithPick(rest: number, slot: number, pick: number): number {
  const shift = SLOT_BITS * slot;
  const low = rest & ((1 << shift) - 1);
  return ((rest >> shift) << (shift + SLOT_BITS)) | (pick << shift) | low;
}

/**
 * engine::bonus_eligible: whether a counted round answered `winner` (1-based) gives its pickers of
 * `winner` a life, i.e. fewer than a third of the round's tally (picks weighted by tickets) chose
 * it: `3 * tally[winner - 1] < total`, the total a u64 sum of the three counters (BigInt here). A
 * winner outside 1..=3 never qualifies. The caller checks that the round opened in the second half
 * (Round.open_half == 2).
 */
export function bonusEligible(tally: readonly number[], winner: number): boolean {
  if (!Number.isInteger(winner) || winner < 1 || winner > MAX_OUTCOMES) return false;
  const t = tally[winner - 1];
  if (t === undefined) return false;
  const total = tally.slice(0, MAX_OUTCOMES).reduce((sum, n) => sum + BigInt(n), 0n);
  return 3n * BigInt(t) < total;
}

/**
 * Most picked outcome (1-based), null when nobody picked; the tally counts tickets. Equal leaders
 * are ordered by outcome number and one is chosen as `tieRand() % leaders`; `tieRand` (a u64) runs
 * only on a tie. The program draws it from sha256("battle-tie" || battle || k || tally); MODEL mode
 * from its seeded PRNG.
 */
export function majority(tally: readonly number[], outcomes: number, tieRand: () => bigint): number | null {
  const n = Math.min(outcomes, MAX_OUTCOMES);
  const counts = tally.slice(0, Math.max(n, 0));
  const best = counts.reduce((a, b) => Math.max(a, b), 0);
  if (best === 0) return null;
  const leaders = counts.flatMap((t, i) => (t === best ? [i + 1] : []));
  if (leaders.length === 1) return leaders[0]!;
  const r = tieRand();
  if (r < 0n || r > U64_MAX) throw new RangeError('tie-break must be a u64');
  return leaders[Number(r % BigInt(leaders.length))]!;
}

function effective(c: number, slot: number, majorityPick: number): number {
  const p = cellPick(c, slot);
  return p === 0 ? majorityPick : p;
}

/**
 * engine::reason: whether a round counts, given the ticket histogram before application and the
 * alive wallets (the lone survivor is one wallet, whatever its tickets). `winner` null = void
 * round; `majorityPick` null = nobody picked.
 */
export function reason(hist: readonly number[], aliveWallets: number, slot: number, majorityPick: number | null, winner: number | null): Reason {
  if (winner === null || majorityPick === null) return winner === null ? REASON.void : REASON.nobodyPicked;
  if (aliveWallets <= 1) return REASON.loneSurvivor;
  const anyoneRight = hist.some((n, c) => n > 0 && effective(c, slot, majorityPick) === winner);
  return anyoneRight ? REASON.counted : REASON.everyoneWrong;
}

/** engine::Crowd: alive tickets and wallets per cell and their totals; applyRound moves them in place. */
export type Crowd = {tickets: number[]; wallets: number[]; alive: number; aliveWallets: number};
/** The reason, and the tickets and wallets a round knocked out (engine::KnockedOut). */
export type RoundResult = Readonly<{reason: Reason; tickets: number; wallets: number}>;

/**
 * engine::apply_round: apply one round to both histograms in place and free its slot. A counted
 * round keeps at least one player alive. With `bonus` (the caller checked bonusEligible and the
 * second half), a counted round also gives the players who picked the answer themselves a second
 * life; a player at two keeps two. Cells are visited by pick in `slot` first (none, then 1..=3),
 * then ascending: every target has no pick in `slot` and was visited already, so a count moved up
 * by a bonus is never applied twice (engine.rs explains the order).
 */
export function applyRound(crowd: Crowd, slot: number, majorityPick: number | null, winner: number | null, bonus: boolean): RoundResult {
  if (crowd.tickets.length !== CELLS || crowd.wallets.length !== CELLS) throw new RangeError(`histograms have ${CELLS} cells`);
  if (!Number.isInteger(slot) || slot < 0 || slot >= MAX_OPEN) throw new RangeError('slot out of range');
  const why = reason(crowd.tickets, crowd.aliveWallets, slot, majorityPick, winner);
  const counted = why === REASON.counted;
  const withBonus = counted && bonus;
  const m = majorityPick ?? 0, w = winner ?? 0;
  const {tickets, wallets} = crowd;
  let outTickets = 0, outWallets = 0;
  for (let pick = 0; pick <= MAX_OUTCOMES; pick += 1) {
    for (let rest = 0; rest < CELLS >> SLOT_BITS; rest += 1) {
      const c = cellWithPick(rest, slot, pick);
      const n = tickets[c]!;
      if (n === 0) continue;
      const p = wallets[c]!;
      const freed = clearSlot(c, slot);
      let target: number;
      if (!counted) {
        target = freed;
      } else if (effective(c, slot, m) === w) {
        target = withBonus && w === pick ? freed | (1 << LIVES_SHIFT) : freed;
      } else if (cellLives(c) === 1) {
        tickets[c] = 0;
        wallets[c] = 0;
        outTickets += n;
        outWallets += p;
        continue;
      } else {
        target = freed & ~(1 << LIVES_SHIFT);
      }
      if (target !== c) {
        tickets[c] = 0;
        wallets[c] = 0;
        tickets[target]! += n;
        wallets[target]! += p;
      }
    }
  }
  crowd.alive -= outTickets;
  crowd.aliveWallets -= outWallets;
  return Object.freeze({reason: why, tickets: outTickets, wallets: outWallets});
}

/** engine::replay_round: one player's lives after an applied round (0 = out); mirrors applyRound. */
export function replayRound(lives: number, pick: number, majorityPick: number, winner: number, counted: boolean, bonus: boolean): number {
  if (lives === 0 || !counted) return lives;
  const eff = pick === 0 ? majorityPick : pick;
  if (eff !== winner) return lives - 1;
  return bonus && pick === winner ? MAX_LIVES : lives;
}

/**
 * Canonical application order (engine::in_canonical_order): rounds apply by (answer event time,
 * round index), strictly increasing, so two rounds answered by one event apply oldest first and the
 * keeper's call order cannot pick the winner. `lastRoundPlusOne` is Battle.last_round_plus_one,
 * 0 before the first applied round.
 */
export function inCanonicalOrder(lastEventTs: number, lastRoundPlusOne: number, eventTs: number, k: number): boolean {
  return eventTs > lastEventTs || (eventTs === lastEventTs && k + 1 > lastRoundPlusOne);
}

function checkU64(value: bigint, name: string): void {
  if (value < 0n || value > U64_MAX) throw new RangeError(`${name} must be a u64`);
}

/** Fee of one counted round: floor(pot * 2%). */
export function roundFee(pot: bigint): bigint {
  checkU64(pot, 'pot');
  return (pot * FEE_BPS) / BPS_DENOMINATOR;
}

/** Equal split of the pot between surviving tickets: prize per ticket and the dust left over; null without survivors. */
export function split(pot: bigint, survivors: number): Readonly<{prize: bigint; dust: bigint}> | null {
  checkU64(pot, 'pot');
  if (!Number.isInteger(survivors) || survivors < 0) throw new RangeError('survivors must be a non-negative integer');
  if (survivors === 0) return null;
  const s = BigInt(survivors);
  const prize = pot / s;
  return Object.freeze({prize, dust: pot - prize * s});
}
