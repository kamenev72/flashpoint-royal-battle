// Builders for Battle account fixtures in the generated client's shape (@flashpoint/client/battle/generated,
// programs/battle/src/state.rs), zeroed by default.
import {BATTLE_DISCRIMINATOR, ENTRY_DISCRIMINATOR} from '@flashpoint/client/battle/generated';
import {CELLS, MAX_OPEN, START_LIVES} from '../src/battle/model/rules';
import {
  BATTLE_STATE,
  FREE_SLOT,
  MAX_ROUNDS,
  MAX_STEPS,
  ROUND_STATUS,
  type BattleAccount,
  type BattleSnapshot,
  type ChainAddress,
  type EntryAccount,
  type RoundAccount,
  type SourceKind,
} from '../src/battle/source/types';

type Mutable<T> = {-readonly [K in keyof T]: T[K]};

export const T0 = 1_000_000;
export const ENTRY = 5_000_000n;
const addr = (label: string) => label as ChainAddress;

export function roundAccount(over: Partial<Mutable<RoundAccount>> = {}): RoundAccount {
  return {
    openTs: 0n, windowEnd: 0n, eventTs: 0n, fee: 0n, tally: [0, 0, 0], kind: 0, team: 0, outcomes: 0, crossesHalf: 0,
    slot: 0, status: 0, majority: 0, winner: 0, reason: 0, answerHalf: 0, pad: new Uint8Array(2), causeSeq: 0, openHalf: 0, bonus: 0,
    reserved: new Uint8Array(4), ...over,
  };
}

/** An applied round as resolve_round leaves it. */
export function applied(winner: number, majority: number, reason: number, over: Partial<Mutable<RoundAccount>> = {}): RoundAccount {
  return roundAccount({status: ROUND_STATUS.applied, outcomes: 3, winner, majority, reason, ...over});
}

/** An open round in `slot`, window [openTs, openTs + window). */
export function openRound(openTs: number, window: number, slot: number, over: Partial<Mutable<RoundAccount>> = {}): RoundAccount {
  return roundAccount({status: ROUND_STATUS.open, outcomes: 3, openTs: BigInt(openTs), windowEnd: BigInt(openTs + window), slot, ...over});
}

/**
 * A Battle with `rounds` at indices 0.. and `steps` applied in that order. `players` and `alive`
 * given without `aliveWallets`/`tickets` mean one ticket per player (wallets = tickets).
 */
export function battleAccount(over: Partial<Mutable<BattleAccount>> = {}, rounds: readonly RoundAccount[] = [], steps: readonly number[] = []): BattleAccount {
  const allRounds = Array.from({length: MAX_ROUNDS}, (_, k) => rounds[k] ?? roundAccount());
  const allSteps = Uint8Array.from({length: MAX_STEPS}, (_, i) => steps[i] ?? 0);
  const slots = new Uint8Array(MAX_OPEN).fill(FREE_SLOT);
  rounds.forEach((r, k) => {
    if (r.status === ROUND_STATUS.open) slots[r.slot] = k;
  });
  const players = over.players ?? 0, alive = over.alive ?? 0;
  return {
    discriminator: BATTLE_DISCRIMINATOR, battleId: 7n, entryAmount: ENTRY, pot: 0n, feeTotal: 0n, prize: 0n, dust: 0n,
    joinDeadline: BigInt(T0 + 100), startedAt: 0n, endedAt: 0n, lastEventTs: 0n, windowSecs: 60n, deltaSecs: 10n,
    mint: addr('mint'), vault: addr('vault'), matchId: new Uint8Array(32), rulesHash: new Uint8Array(32),
    players, alive, minPlayers: 2, claimed: 0, refunded: 0, aliveWallets: alive, tickets: players, pad32: 0,
    state: BATTLE_STATE.joining, phase: 0, roundsLen: rounds.length, stepsLen: steps.length,
    openCount: rounds.filter(r => r.status === ROUND_STATUS.open).length, bump: 0, vaultBump: 0, feeWithdrawn: 0,
    steps: allSteps, slots, cancelReason: 0, lastRoundPlusOne: 0, pad8: new Uint8Array(2), rounds: allRounds,
    hist: new Array<number>(CELLS).fill(0), histWallets: new Array<number>(CELLS).fill(0),
    ...over,
  };
}

export function entryAccount(over: Partial<Mutable<EntryAccount>> = {}, picks: Readonly<Record<number, number>> = {}): EntryAccount {
  return {
    discriminator: ENTRY_DISCRIMINATOR, battle: addr('battle'), player: addr('player'), lives: START_LIVES, cursor: 0, claimed: false, refunded: false, bump: 0,
    picks: Uint8Array.from({length: MAX_ROUNDS}, (_, k) => picks[k] ?? 0), tickets: 1, ...over,
  };
}

/** A snapshot observed at wall time `nowMs` with the chain clock at `unix` (rate 1). */
export function snapshotAt(battle: BattleAccount, entry: EntryAccount | null, unix: number, nowMs = 50_000, source: SourceKind = 'devnet'): BattleSnapshot {
  return {battleAddress: 'battle', battle, entry, clock: {unix: BigInt(unix), slot: 1n, observedAtMs: nowMs}, contextSlot: 1n, fetchedAtMs: nowMs, source};
}
