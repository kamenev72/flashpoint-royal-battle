/** Battle player operations as packets of the SDK's operation path (`prepareOperation`, then the
 * existing sender, journal and reconcile), each with its measured compute-unit limit. */
import { address, createNoopSigner } from '@solana/kit';
import { findAssociatedTokenPda, getCreateAssociatedTokenIdempotentInstruction, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import { owned, tokenAccount, type WireAccount } from '../../accounts.js';
import type { PreparedOperation } from '../../transaction.js';
import { BATTLE_CU } from './cu.js';
import { getBattleDecoder } from './generated/accounts/index.js';
import { getAddTicketsInstruction, getClaimPrizeInstruction, getJoinInstruction, getRefundInstruction, getSubmitPickInstruction } from './generated/instructions/index.js';
import { findEntryPda, findVaultPda } from './generated/pdas/index.js';
import { prepareBattlePacket as prepare, type BattleOperationContext } from './packet.js';

export type { BattleOperationContext } from './packet.js';

/** `battle_state::JOINING` in programs/battle/src/state.rs. */
const BATTLE_JOINING = 1;
const U32_MAX = 0xffff_ffff;
/** `MAX_PLAYERS` in programs/battle/src/state.rs: players (wallets) per battle. */
const MAX_PLAYERS = 100_000;
const U64_MAX = 0xffff_ffff_ffff_ffffn;

/** Accounts and the price of `tickets` tickets, checked against the on-chain Battle (it must be
 * taking entries; all its tickets and their price must still fit, as the program checks) and the
 * player's own token account of the battle mint, which must exist and hold the price. */
async function buyTickets(ctx: BattleOperationContext, battle: WireAccount, playerToken: WireAccount, tickets: number, what: 'join' | 'top-up') {
  if (!Number.isInteger(tickets) || tickets < 1 || tickets > U32_MAX) throw new Error(`Battle ${what} refused: tickets must be an integer from 1 to ${U32_MAX}`);
  const player = address(ctx.payer), programAddress = ctx.chain.programAddress;
  const battleRow = { address: address(battle.address), owner: address(battle.owner), data: Uint8Array.from(battle.data), executable: battle.executable === true };
  owned(battleRow, battleRow.address, programAddress);
  const state = getBattleDecoder().decode(battleRow.data);
  if (state.state !== BATTLE_JOINING) throw new Error(`Battle ${what} refused: the battle is not taking entries`);
  if (state.mint !== ctx.chain.mintAddress) throw new Error(`Battle ${what} refused: the battle uses another mint`);
  const [vault] = await findVaultPda({ battle: battleRow.address }, { programAddress });
  if (state.vault !== vault) throw new Error(`Battle ${what} refused: the battle vault differs`);
  const total = state.tickets + tickets;
  if ((what === 'join' && state.players >= MAX_PLAYERS) || total > U32_MAX || BigInt(total) * state.entryAmount > U64_MAX) throw new Error(`Battle ${what} refused: the battle is full`);
  const price = BigInt(tickets) * state.entryAmount;
  const token = tokenAccount(playerToken, address(playerToken.address), ctx.chain.mintAddress, player);
  if (token.amount < price) throw new Error(`Battle ${what} refused: the token account holds less than the price of the tickets`);
  const [entry] = await findEntryPda({ battle: battleRow.address, player }, { programAddress });
  const accounts = { battle: battleRow.address, entry, player: createNoopSigner(player), playerToken: address(playerToken.address), vault, mint: ctx.chain.mintAddress };
  return { accounts, programAddress };
}

/** Join with `tickets` tickets (default one) at the battle's entry amount each, paid from the
 * player's own token account (Royal Battle: every pick and life of the entry is every ticket's).
 * Join does not create that token account. */
export async function prepareJoin(ctx: BattleOperationContext, battle: WireAccount, playerToken: WireAccount, tickets = 1): Promise<PreparedOperation> {
  const { accounts, programAddress } = await buyTickets(ctx, battle, playerToken, tickets, 'join');
  return prepare(ctx, [getJoinInstruction({ ...accounts, tickets }, { programAddress })], BATTLE_CU.join);
}

/** Buy `tickets` more tickets for the player's entry before the join deadline (the program checks
 * the deadline and that the entry exists). A top-up adds to the entry and is not idempotent: if a
 * sent top-up is UNKNOWN, reconcile it and re-read `Entry.tickets` before preparing another, or
 * the player buys twice. */
export async function prepareAddTickets(ctx: BattleOperationContext, battle: WireAccount, playerToken: WireAccount, tickets: number): Promise<PreparedOperation> {
  const { accounts, programAddress } = await buyTickets(ctx, battle, playerToken, tickets, 'top-up');
  return prepare(ctx, [getAddTicketsInstruction({ ...accounts, tickets }, { programAddress })], BATTLE_CU.addTickets);
}

export async function prepareSubmitPick(ctx: BattleOperationContext, battle: string, round: number, outcome: number): Promise<PreparedOperation> {
  const player = address(ctx.payer), battleAddress = address(battle), programAddress = ctx.chain.programAddress;
  const [entry] = await findEntryPda({ battle: battleAddress, player }, { programAddress });
  const pick = getSubmitPickInstruction({ battle: battleAddress, entry, player: createNoopSigner(player), round, outcome }, { programAddress });
  return prepare(ctx, [pick], BATTLE_CU.submitPick);
}

/** Claim and refund pay only to the player's associated token account, created first if it is
 * missing (idempotent, paid by the player). */
async function payout(ctx: BattleOperationContext, battle: string, kind: 'claimPrize' | 'refund'): Promise<PreparedOperation> {
  const player = address(ctx.payer), battleAddress = address(battle), programAddress = ctx.chain.programAddress;
  const mint = ctx.chain.mintAddress, signer = createNoopSigner(player);
  const [playerToken] = await findAssociatedTokenPda({ owner: player, mint, tokenProgram: TOKEN_PROGRAM_ADDRESS });
  const [vault] = await findVaultPda({ battle: battleAddress }, { programAddress });
  const [entry] = await findEntryPda({ battle: battleAddress, player }, { programAddress });
  const create = getCreateAssociatedTokenIdempotentInstruction({ payer: signer, ata: playerToken, owner: player, mint });
  const accounts = { battle: battleAddress, entry, player: signer, playerToken, vault, mint };
  const pay = kind === 'claimPrize' ? getClaimPrizeInstruction(accounts, { programAddress }) : getRefundInstruction(accounts, { programAddress });
  return prepare(ctx, [create, pay], BATTLE_CU.createAtaIdempotent + BATTLE_CU[kind]);
}

export function prepareClaimPrize(ctx: BattleOperationContext, battle: string): Promise<PreparedOperation> {
  return payout(ctx, battle, 'claimPrize');
}

export function prepareRefund(ctx: BattleOperationContext, battle: string): Promise<PreparedOperation> {
  return payout(ctx, battle, 'refund');
}
