/** Battle keeper operations as packets of the SDK's operation path, each with its measured
 * compute-unit limit. Keeper calls (create, open, close, resolve, halftime, full time, a cancel for
 * a match reason) must be paid and signed by the Config keeper; start, finalize and a timeout cancel
 * are anyone's. A resolve batch, the answers of
 * one match event, is one packet of adjacent `resolve_round` calls in canonical order, so the
 * program applies all of them or none. */
import { address, createNoopSigner, getProgramDerivedAddress, getU64Encoder, type Address, type ProgramDerivedAddress } from '@solana/kit';
import type { PreparedOperation } from '../../transaction.js';
import { BATTLE_CU } from './cu.js';
import {
  getCancelInstructionAsync, getCloseWindowInstructionAsync, getCreateBattleInstructionAsync, getEndMatchInstructionAsync, getFinalizeInstruction,
  getHalftimeInstructionAsync, getOpenRoundInstructionAsync, getResolveRoundInstructionAsync, getStartBattleInstruction,
} from './generated/instructions/index.js';
import { FLASHPOINT_BATTLE_PROGRAM_ADDRESS } from './generated/programs/index.js';
import { prepareBattlePacket, type BattleOperationContext } from './packet.js';

/** Program bounds (programs/battle/src/state.rs, engine.rs), checked before a packet is built. */
const MIN_PLAYERS = 2, MAX_PLAYERS = 100_000, MIN_WINDOW_SECS = 5n, MAX_WINDOW_SECS = 600n, MAX_DELTA_SECS = 300n;
const MAX_ROUNDS = 24, MAX_OPEN = 4, MAX_OUTCOMES = 3, U16 = 0xffff;

function refuse(reason: string): never {
  throw new Error('Battle keeper operation refused: ' + reason);
}
function integer(name: string, value: number, min: number, max: number): number {
  if (!Number.isSafeInteger(value) || value < min || value > max) refuse(`${name} out of range`);
  return value;
}
/** The keeper of the admitted Config pays and signs keeper calls. */
function keeperOf(ctx: BattleOperationContext): Address {
  const keeper = address(ctx.payer);
  if (keeper !== ctx.chain.keeper) refuse('the payer is not the Config keeper');
  return keeper;
}

/** The Battle PDA, seeds `battle` and the battle id as u64 little endian (`CreateBattle`). */
export function findBattlePda(battleId: bigint, config: { programAddress?: Address } = {}): Promise<ProgramDerivedAddress> {
  const { programAddress = FLASHPOINT_BATTLE_PROGRAM_ADDRESS } = config;
  return getProgramDerivedAddress({ programAddress, seeds: [new TextEncoder().encode('battle'), getU64Encoder().encode(battleId)] });
}

export type CreateBattleParams = Readonly<{
  battleId: bigint; matchId: Uint8Array; rulesHash: Uint8Array; entryAmount: bigint; minPlayers: number;
  joinDeadline: bigint; windowSecs: bigint; deltaSecs: bigint;
}>;

/** Creates the battle at its PDA with a vault of the Config mint. `matchId` binds the match
 * facts (the journal's sha256); `joinDeadline` is the planned kickoff by the chain clock. */
export async function prepareCreateBattle(ctx: BattleOperationContext, params: CreateBattleParams): Promise<PreparedOperation> {
  const keeper = keeperOf(ctx), programAddress = ctx.chain.programAddress;
  // Only the known fields: a caller object cannot carry accounts into the instruction.
  const p = {
    battleId: params.battleId, matchId: Uint8Array.from(params.matchId), rulesHash: Uint8Array.from(params.rulesHash),
    entryAmount: params.entryAmount, minPlayers: params.minPlayers, joinDeadline: params.joinDeadline,
    windowSecs: params.windowSecs, deltaSecs: params.deltaSecs,
  };
  if (p.matchId.length !== 32 || p.rulesHash.length !== 32) refuse('match id and rules hash are 32 bytes');
  if (p.battleId < 0n || p.battleId >= 2n ** 64n) refuse('battle id out of range');
  if (p.entryAmount <= 0n || p.entryAmount >= 2n ** 64n) refuse('entry amount out of range');
  integer('min players', p.minPlayers, MIN_PLAYERS, MAX_PLAYERS);
  if (p.windowSecs < MIN_WINDOW_SECS || p.windowSecs > MAX_WINDOW_SECS) refuse('window out of range');
  if (p.deltaSecs < 0n || p.deltaSecs > MAX_DELTA_SECS) refuse('delta out of range');
  const [battle] = await findBattlePda(p.battleId, { programAddress });
  const create = await getCreateBattleInstructionAsync({ ...p, keeper: createNoopSigner(keeper), battle, mint: ctx.chain.mintAddress }, { programAddress });
  return prepareBattlePacket(ctx, [create], BATTLE_CU.createBattle);
}

/** Anyone starts the battle once the join deadline passed (or cancels it for too few players). */
export function prepareStartBattle(ctx: BattleOperationContext, battle: string): Promise<PreparedOperation> {
  const start = getStartBattleInstruction({ battle: address(battle) }, { programAddress: ctx.chain.programAddress });
  return prepareBattlePacket(ctx, [start], BATTLE_CU.startBattle);
}

export type OpenRoundParams = Readonly<{ kind: number; team: number; outcomes: number; crossesHalf: boolean; causeSeq: number }>;

/** Opens the next round (the program assigns its index). `causeSeq` is the journal seq of the
 * event that births it; it starts at 1, because 0 reads as "no cause posted". */
export async function prepareOpenRound(ctx: BattleOperationContext, battle: string, round: OpenRoundParams): Promise<PreparedOperation> {
  const keeper = keeperOf(ctx);
  const args = {
    kind: integer('kind', round.kind, 0, 2), team: integer('team', round.team, 0, 2),
    outcomes: integer('outcomes', round.outcomes, 2, MAX_OUTCOMES), crossesHalf: round.crossesHalf === true,
    causeSeq: integer('cause seq', round.causeSeq, 1, U16),
  };
  const open = await getOpenRoundInstructionAsync({ keeper: createNoopSigner(keeper), battle: address(battle), ...args }, { programAddress: ctx.chain.programAddress });
  return prepareBattlePacket(ctx, [open], BATTLE_CU.openRound);
}

/** Closes a round's pick window early (VAR check, penalty, feed gap). */
export async function prepareCloseWindow(ctx: BattleOperationContext, battle: string, round: number): Promise<PreparedOperation> {
  const keeper = keeperOf(ctx);
  const close = await getCloseWindowInstructionAsync({ keeper: createNoopSigner(keeper), battle: address(battle), round: integer('round', round, 0, MAX_ROUNDS - 1) }, { programAddress: ctx.chain.programAddress });
  return prepareBattlePacket(ctx, [close], BATTLE_CU.closeWindow);
}

export type ResolveParams = Readonly<{ round: number; winner: number; eventTs: bigint; answerHalf: number }>;

/** One packet of up to four `resolve_round` calls in canonical order: `(eventTs, round)` strictly
 * increases and every answer is of one half. Winner 0 voids a round (premise overturned). */
export async function prepareResolveBatch(ctx: BattleOperationContext, battle: string, resolves: readonly ResolveParams[]): Promise<PreparedOperation> {
  const keeper = keeperOf(ctx), battleAddress = address(battle), programAddress = ctx.chain.programAddress;
  if (resolves.length < 1 || resolves.length > MAX_OPEN) refuse('a batch holds 1 to 4 resolves');
  const rows = resolves.map(r => ({
    round: integer('round', r.round, 0, MAX_ROUNDS - 1), winner: integer('winner', r.winner, 0, MAX_OUTCOMES),
    eventTs: r.eventTs, answerHalf: integer('answer half', r.answerHalf, 1, 2),
  }));
  for (const [i, r] of rows.entries()) {
    if (r.eventTs < -(2n ** 63n) || r.eventTs >= 2n ** 63n) refuse('event time out of range');
    if (r.answerHalf !== rows[0]!.answerHalf) refuse('a batch answers in one half');
    const prev = rows[i - 1];
    if (prev && !(r.eventTs > prev.eventTs || (r.eventTs === prev.eventTs && r.round > prev.round))) refuse('a batch goes in canonical order');
  }
  const signer = createNoopSigner(keeper);
  const instructions = await Promise.all(rows.map(r => getResolveRoundInstructionAsync({ keeper: signer, battle: battleAddress, ...r }, { programAddress })));
  return prepareBattlePacket(ctx, instructions, BATTLE_CU.resolveRound * rows.length);
}

/** The first-half whistle: answers of the first half are all applied and the second half begins. */
export async function prepareHalftime(ctx: BattleOperationContext, battle: string): Promise<PreparedOperation> {
  const half = await getHalftimeInstructionAsync({ keeper: createNoopSigner(keeperOf(ctx)), battle: address(battle) }, { programAddress: ctx.chain.programAddress });
  return prepareBattlePacket(ctx, [half], BATTLE_CU.halftime);
}

/** Full time: every round is answered; finalization is open to anyone after this. */
export async function prepareEndMatch(ctx: BattleOperationContext, battle: string): Promise<PreparedOperation> {
  const end = await getEndMatchInstructionAsync({ keeper: createNoopSigner(keeperOf(ctx)), battle: address(battle) }, { programAddress: ctx.chain.programAddress });
  return prepareBattlePacket(ctx, [end], BATTLE_CU.endMatch);
}

/** Anyone fixes survivors, prize, dust and fee after full time. */
export function prepareFinalize(ctx: BattleOperationContext, battle: string): Promise<PreparedOperation> {
  const finalize = getFinalizeInstruction({ battle: address(battle) }, { programAddress: ctx.chain.programAddress });
  return prepareBattlePacket(ctx, [finalize], BATTLE_CU.finalize);
}

/** `cancel_reason` values a cancel packet carries (programs/battle/src/state.rs): the keeper's match
 * reasons, or anyone's timeout (the program then records TIMEOUT whatever is passed). */
export const CANCEL_REASON = Object.freeze({ matchCancelled: 1, matchAbandoned: 2, tooFewPlayers: 3, timeout: 4 });

/** Cancels the battle: the Config keeper with a match reason (1, 2), or anyone else once the battle
 * timed out (4; `START_TIMEOUT_SECS` after the join deadline while joining, `MATCH_TIMEOUT_SECS`
 * after the start while live). The keeper cannot take the timeout path: the program refuses a
 * keeper's reason 4. */
export async function prepareCancel(ctx: BattleOperationContext, battle: string, reason: 1 | 2 | 4): Promise<PreparedOperation> {
  const payer = address(ctx.payer);
  if (reason === 1 || reason === 2) keeperOf(ctx);
  else if (reason !== 4) refuse('a cancel reason is 1, 2 or 4');
  else if (payer === ctx.chain.keeper) refuse('the Config keeper cancels with a match reason');
  const cancel = await getCancelInstructionAsync({ signer: createNoopSigner(payer), battle: address(battle), reason }, { programAddress: ctx.chain.programAddress });
  return prepareBattlePacket(ctx, [cancel], BATTLE_CU.cancel);
}
