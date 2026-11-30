// Battle accounts for the devnet viewer tests (FP-066 step 4), in the generated client's shape
// (`@flashpoint/client/battle/generated`), each one a short match played by hand under programs/battle/src/logic.rs:
// the numbers in the comments are the program's own arithmetic, so a passing verifier agrees with it.
import {getAddressEncoder} from '@solana/kit';
import {BATTLE_DISCRIMINATOR, getBattleEncoder, type Battle, type Round} from '@flashpoint/client/battle/generated';
import {CELLS, MAX_OPEN, REASON, cell} from '../src/battle/model/rules';
import {BATTLE_STATE, FREE_SLOT, HALFTIME_STEP, MAX_ROUNDS, MAX_STEPS, ROUND_STATUS} from '../src/battle/source/types';

export type Mutable<T> = {-readonly [K in keyof T]: T[K]};
export const PRICE = 1_000_000n;
export const MINT = 'G7F4b9C8ec4YNU1R821nmChG6HqBUEjBgQwRhSJga3WK';
export const VAULT = '9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin';
export const BATTLE_ADDRESS = 'EasbkK87oDbYrUkm49FjkvSTKsSRtWCEmKsrgSQDb1yX';

export function round(over: Partial<Mutable<Round>> = {}): Round {
  return {
    openTs: 0n, windowEnd: 0n, eventTs: 0n, fee: 0n, tally: [0, 0, 0], kind: 0, team: 0, outcomes: 0, crossesHalf: 0, slot: 0, status: 0,
    majority: 0, winner: 0, reason: 0, answerHalf: 0, pad: new Uint8Array(2), causeSeq: 0, openHalf: 0, bonus: 0, reserved: new Uint8Array(4), ...over,
  };
}

/** An applied round: window 30 s from openTs, answered 100 s after it opened (past window + delta). */
function appliedRound(openTs: bigint, over: Partial<Mutable<Round>>): Round {
  return round({status: ROUND_STATUS.applied, outcomes: 3, openTs, windowEnd: openTs + 30n, eventTs: openTs + 100n, ...over});
}

type Story = Readonly<{
  /** Ticket price; PRICE unless a story needs a tiny pot. */
  price?: bigint;
  state: number; phase: number; tickets: number; players: number; pot: bigint; feeTotal?: bigint; prize?: bigint; dust?: bigint;
  startedAt?: bigint; steps?: readonly number[]; rounds?: readonly Round[]; slots?: readonly number[]; openCount?: number;
  /** [lives, picks per slot, tickets, wallets] per alive cell. */
  crowd: readonly (readonly [number, readonly number[], number, number])[];
  claimed?: number; refunded?: number; feeWithdrawn?: number; cancelReason?: number;
}>;

function battle(story: Story): Mutable<Battle> {
  const hist = new Array<number>(CELLS).fill(0);
  const histWallets = new Array<number>(CELLS).fill(0);
  let alive = 0;
  let aliveWallets = 0;
  for (const [lives, picks, tickets, wallets] of story.crowd) {
    const c = cell(lives, picks);
    hist[c]! += tickets;
    histWallets[c]! += wallets;
    alive += tickets;
    aliveWallets += wallets;
  }
  const rounds = Array.from({length: MAX_ROUNDS}, (_, k) => story.rounds?.[k] ?? round());
  const stepList = story.steps ?? [];
  const steps = new Uint8Array(MAX_STEPS);
  steps.set(stepList);
  const last = [...stepList].reverse().find(s => s !== HALFTIME_STEP);
  const slots = new Uint8Array(MAX_OPEN).fill(FREE_SLOT);
  slots.set(story.slots ?? []);
  return {
    discriminator: BATTLE_DISCRIMINATOR, battleId: 2n, entryAmount: story.price ?? PRICE, pot: story.pot, feeTotal: story.feeTotal ?? 0n, prize: story.prize ?? 0n,
    dust: story.dust ?? 0n, joinDeadline: 900n, startedAt: story.startedAt ?? (story.state === BATTLE_STATE.joining ? 0n : 1000n), endedAt: 0n,
    lastEventTs: last === undefined ? 0n : rounds[last]!.eventTs, windowSecs: 30n, deltaSecs: 5n, mint: MINT as Battle['mint'], vault: VAULT as Battle['vault'],
    matchId: new Uint8Array(32).fill(7), rulesHash: new Uint8Array(32).fill(9), players: story.players, alive, minPlayers: 2, claimed: story.claimed ?? 0,
    refunded: story.refunded ?? 0, aliveWallets, tickets: story.tickets, pad32: 0, state: story.state, phase: story.phase,
    roundsLen: story.rounds?.length ?? 0, stepsLen: stepList.length, openCount: story.openCount ?? 0, bump: 255, vaultBump: 254, feeWithdrawn: story.feeWithdrawn ?? 0,
    steps, slots, cancelReason: story.cancelReason ?? 0, lastRoundPlusOne: last === undefined ? 0 : last + 1, pad8: new Uint8Array(2), rounds, hist, histWallets,
  };
}

const NONE = [0, 0, 0, 0] as const;

/**
 * A (2 tickets) picks 1, B (1) picks 2 in a first-half round answered 1: counted, B out, fee
 * floor(3,000,000 × 2%) = 60,000. Halftime. A alone picks 2 in a second-half round answered 2: lone
 * survivor, not counted. Final: split(2,940,000, 2) = 1,470,000 per ticket, dust 0.
 */
export function loneSurvivor(): Mutable<Battle> {
  return battle({
    state: BATTLE_STATE.final, phase: 2, tickets: 3, players: 2, pot: 2_940_000n, feeTotal: 60_000n, prize: 1_470_000n,
    steps: [0, HALFTIME_STEP, 1],
    rounds: [
      appliedRound(1100n, {tally: [2, 1, 0], majority: 1, winner: 1, reason: REASON.counted, fee: 60_000n, answerHalf: 1, openHalf: 1}),
      appliedRound(4000n, {outcomes: 2, tally: [0, 2, 0], majority: 2, winner: 2, reason: REASON.loneSurvivor, answerHalf: 2, openHalf: 2}),
    ],
    crowd: [[1, NONE, 2, 1]],
  });
}

/**
 * Second half: A (1 ticket) picks 1, B, C (3 tickets) and D pick 2: tally [1, 5, 0]. Answer 1:
 * counted, 3 × 1 < 6 so A gains a second life; the rest are out. Fee 120,000; final prize 5,880,000.
 */
export function bonusLife(): Mutable<Battle> {
  return battle({
    state: BATTLE_STATE.final, phase: 2, tickets: 6, players: 4, pot: 5_880_000n, feeTotal: 120_000n, prize: 5_880_000n,
    steps: [HALFTIME_STEP, 0],
    rounds: [appliedRound(3000n, {tally: [1, 5, 0], majority: 2, winner: 1, reason: REASON.counted, fee: 120_000n, answerHalf: 2, openHalf: 2, bonus: 1})],
    crowd: [[2, NONE, 1, 1]],
  });
}

/**
 * A (2 tickets) and B (1) pick 1, C (4) picks 2: tally [3, 4, 0], majority 2, answer 1: counted, C
 * out, fee 140,000. Final: split(6,860,000, 3) = 2,286,666 per ticket and dust 2.
 */
export function withDust(): Mutable<Battle> {
  return battle({
    state: BATTLE_STATE.final, phase: 2, tickets: 7, players: 3, pot: 6_860_000n, feeTotal: 140_000n, prize: 2_286_666n, dust: 2n,
    steps: [0, HALFTIME_STEP],
    rounds: [appliedRound(1100n, {tally: [3, 4, 0], majority: 2, winner: 1, reason: REASON.counted, fee: 140_000n, answerHalf: 1, openHalf: 1})],
    crowd: [[1, NONE, 3, 2]],
  });
}

/** Before the deadline: A (2 tickets) and B (1) joined, nothing else. */
export function joining(): Mutable<Battle> {
  return battle({state: BATTLE_STATE.joining, phase: 0, tickets: 3, players: 2, pot: 0n, crowd: [[1, NONE, 3, 2]]});
}

/** Live, first half: round 1 open in slot 0, A (2 tickets) picked 1, B has not picked. */
export function liveOpenRound(): Mutable<Battle> {
  return battle({
    state: BATTLE_STATE.live, phase: 1, tickets: 3, players: 2, pot: 3_000_000n, slots: [0], openCount: 1,
    rounds: [round({status: ROUND_STATUS.open, outcomes: 3, openTs: 1100n, windowEnd: 1130n, tally: [2, 0, 0], slot: 0, openHalf: 1})],
    crowd: [[1, [1, 0, 0, 0], 2, 1], [1, NONE, 1, 1]],
  });
}

/** The keeper cancelled after the first counted round of loneSurvivor: the fee goes back to the pot. */
export function cancelledLive(): Mutable<Battle> {
  return battle({
    state: BATTLE_STATE.cancelled, phase: 1, tickets: 3, players: 2, pot: 3_000_000n, steps: [0], cancelReason: 2,
    rounds: [appliedRound(1100n, {tally: [2, 1, 0], majority: 1, winner: 1, reason: REASON.counted, fee: 60_000n, answerHalf: 1, openHalf: 1})],
    crowd: [[1, NONE, 2, 1]],
  });
}

/** The keeper cancelled while joining: the pot was never set, every ticket is refunded. */
export function cancelledJoining(): Mutable<Battle> {
  return battle({state: BATTLE_STATE.cancelled, phase: 0, tickets: 3, players: 2, pot: 0n, startedAt: 0n, cancelReason: 1, crowd: [[1, NONE, 3, 2]]});
}

/** loneSurvivor at full time, before finalize: no prize yet. */
export function endedBeforeFinalize(): Mutable<Battle> {
  return {...loneSurvivor(), state: BATTLE_STATE.ended, prize: 0n};
}

/**
 * Price 11, A, B and C one ticket each (pot 33, so 2% of it rounds down to a 0 fee). Round 1 is
 * answered 20 s after it opened, inside window 30 + delta 5: void, its tie 1–1 stood for majority 2.
 * Round 2: nobody picked. Round 3: all three picked 1, the answer is 2: everyone wrong, nobody loses a
 * life. Round 4: A picks 1, B picks 2, C skips; the tie 1–1 gives majority 1 and the answer is 1:
 * counted, fee 0, B out. Final: split(33, 2) = 16 per ticket, dust 1; A claimed, fee and dust withdrawn.
 */
export function reasonsAndTinyPot(): Mutable<Battle> {
  const at = (openTs: bigint, eventTs: bigint, over: Partial<Mutable<Round>>) => appliedRound(openTs, {eventTs, answerHalf: 1, openHalf: 1, ...over});
  return battle({
    price: 11n, state: BATTLE_STATE.final, phase: 2, tickets: 3, players: 3, pot: 33n, prize: 16n, dust: 1n, claimed: 1, feeWithdrawn: 1,
    steps: [0, 1, 2, 3, HALFTIME_STEP],
    rounds: [
      at(1100n, 1120n, {tally: [1, 1, 0], majority: 2, winner: 0, reason: REASON.void}),
      at(1200n, 1300n, {tally: [0, 0, 0], majority: 0, winner: 1, reason: REASON.nobodyPicked}),
      at(1400n, 1500n, {tally: [3, 0, 0], majority: 1, winner: 2, reason: REASON.everyoneWrong}),
      at(1600n, 1700n, {tally: [1, 1, 0], majority: 1, winner: 1, reason: REASON.counted}),
    ],
    crowd: [[1, NONE, 2, 2]],
  });
}

/** The account bytes the program would hold for `b` (discriminator + Battle). */
export function battleBytes(b: Battle): Uint8Array {
  return Uint8Array.from(getBattleEncoder().encode(b));
}

/** Clock sysvar bytes: slot u64 LE at 0, unix_timestamp i64 LE at 32. */
export function clockBytes(slot: bigint, unix: bigint): Uint8Array {
  const out = new Uint8Array(40);
  const view = new DataView(out.buffer);
  view.setBigUint64(0, slot, true);
  view.setBigInt64(32, unix, true);
  return out;
}

/** A classic SPL token account (165 bytes): mint, authority, amount, initialized. */
export function tokenAccountBytes(mint: string, authority: string, amount: bigint): Uint8Array {
  const out = new Uint8Array(165);
  const addresses = getAddressEncoder();
  out.set(addresses.encode(mint as never), 0);
  out.set(addresses.encode(authority as never), 32);
  new DataView(out.buffer).setBigUint64(64, amount, true);
  out[108] = 1;
  return out;
}
