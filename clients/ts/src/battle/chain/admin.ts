/** Battle admin operations as packets of the SDK's operation path (FP-065 step 4c), each with its
 * measured compute-unit limit: `init_config` (the admin pays and becomes the Config admin, the
 * program's upgrade authority co-signs), `set_config` (the admin hands over admin, keeper and
 * treasury; the admin after the call co-signs) and `withdraw_fee` (fees and dust to the Config
 * treasury, once). Every signer is a noop signer: the packet's required signers come out of the
 * compiled message, and the wallet signs them all. */
import { address, createNoopSigner, type Address } from '@solana/kit';
import type { PreparedOperation } from '../../transaction.js';
import { BATTLE_CU } from './cu.js';
import { getInitConfigInstructionAsync, getSetConfigInstructionAsync, getWithdrawFeeInstructionAsync } from './generated/instructions/index.js';
import { findVaultPda } from './generated/pdas/index.js';
import { prepareBattlePacket, type BattleOperationContext } from './packet.js';
import { findBattleProgramDataPda } from './program.js';

function refuse(reason: string): never {
  throw new Error('Battle admin operation refused: ' + reason);
}
/** The admin of the admitted Config pays and signs admin calls. */
function adminOf(ctx: BattleOperationContext): Address {
  const admin = address(ctx.payer);
  if (admin !== ctx.chain.admin) refuse('the payer is not the Config admin');
  return admin;
}

/** Creates the Config: admin = the payer (`ctx.chain.admin`), keeper, mint and treasury from the
 * admitted Config to create (`admitBattleInit`). The upgrade authority co-signs and must be another
 * key than the admin (decision 2a). */
export async function prepareInitConfig(ctx: BattleOperationContext, a: Readonly<{ upgradeAuthority: string; programData: string }>): Promise<PreparedOperation> {
  const admin = adminOf(ctx), authority = address(a.upgradeAuthority), programData = address(a.programData);
  if (authority === admin) refuse('the upgrade authority is the admin');
  if (authority === ctx.chain.keeper) refuse('the keeper is the upgrade authority');
  const [pda] = await findBattleProgramDataPda();
  if (programData !== pda) refuse('another program data account');
  const init = await getInitConfigInstructionAsync({
    payer: createNoopSigner(admin), upgradeAuthority: createNoopSigner(authority), programData, mint: ctx.chain.mintAddress,
    treasury: ctx.chain.treasury, admin, keeper: ctx.chain.keeper,
  }, { programAddress: ctx.chain.programAddress });
  return prepareBattlePacket(ctx, [init], BATTLE_CU.initConfig);
}

export type ConfigTarget = Readonly<{ admin: string; keeper: string; treasury: string }>;

/** Sets admin, keeper and treasury. The admin after the call signs too (an unchanged admin signs
 * both roles, one signature). */
export async function prepareSetConfig(ctx: BattleOperationContext, t: ConfigTarget): Promise<PreparedOperation> {
  const admin = adminOf(ctx), next = address(t.admin);
  const set = await getSetConfigInstructionAsync({
    admin: createNoopSigner(admin), newAdmin: createNoopSigner(next), treasury: address(t.treasury), adminArg: next, keeper: address(t.keeper),
  }, { programAddress: ctx.chain.programAddress });
  return prepareBattlePacket(ctx, [set], BATTLE_CU.setConfig);
}

/** Moves the battle's fees and dust from its vault to the Config treasury (`ctx.chain.treasury`). */
export async function prepareWithdrawFee(ctx: BattleOperationContext, battle: string, vault: string): Promise<PreparedOperation> {
  const admin = adminOf(ctx), battleAddress = address(battle), programAddress = ctx.chain.programAddress;
  const [pda] = await findVaultPda({ battle: battleAddress }, { programAddress });
  if (address(vault) !== pda) refuse('the vault is not the battle vault');
  const withdraw = await getWithdrawFeeInstructionAsync({
    admin: createNoopSigner(admin), battle: battleAddress, vault: pda, mint: ctx.chain.mintAddress, treasury: ctx.chain.treasury,
  }, { programAddress });
  return prepareBattlePacket(ctx, [withdraw], BATTLE_CU.withdrawFee);
}
