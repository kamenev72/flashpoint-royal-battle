/** Battle chain admission: the client acts only on the expected program, its Config PDA, the
 * six-decimal mint and keeper recorded in that Config, and the expected cluster. `admitBattleInit`
 * admits the Config an `init_config` would create (FP-065 step 4c): the admin's own six-decimal mint
 * without a freeze authority, and the admin's associated token account of it as the treasury. */
import { address, type Address } from '@solana/kit';
import { findAssociatedTokenPda, getMintCodec, TOKEN_PROGRAM_ADDRESS, type Mint } from '@solana-program/token';
import { canonicalClassicSplBytes, owned, tokenAccount, type WireAccount } from '../../accounts.js';
import { getConfigDecoder } from './generated/accounts/index.js';
import { findConfigPda } from './generated/pdas/index.js';
import { FLASHPOINT_BATTLE_PROGRAM_ADDRESS } from './generated/programs/index.js';

const SYSTEM_PROGRAM = '11111111111111111111111111111111';

/** Public pins the operator publishes for one deployment. `keeper` null: not pinned (the admin's
 * commands, set-config and withdraw-fee, act whoever the keeper is). */
export type BattleChainExpectation = Readonly<{
  programAddress: string; configAddress: string; mintAddress: string; keeper: string | null; genesisHash: string;
}>;
/** Current account bytes from one RPC bank, and that cluster's genesis hash. */
export type BattleChainObservation = Readonly<{ genesisHash: string; config: WireAccount; mint: WireAccount }>;
export type AdmittedBattleChain = Readonly<{
  programAddress: Address; configAddress: Address; mintAddress: Address;
  admin: Address; keeper: Address; treasury: Address; genesisHash: string;
}>;

function refuse(reason: string): never {
  throw new Error('Battle admission refused: ' + reason);
}
function attempt<T>(reason: string, read: () => T): T {
  try { return read(); } catch { return refuse(reason); }
}
function snapshot(row: WireAccount): WireAccount {
  return { address: address(row.address), owner: address(row.owner), data: Uint8Array.from(row.data), executable: row.executable === true };
}
/** The canonical, initialized six-decimal classic SPL mint at `mintAddress`. */
function mintOf(row: WireAccount, mintAddress: Address): Mint {
  attempt('mint owner', () => owned(row, mintAddress, TOKEN_PROGRAM_ADDRESS));
  const codec = getMintCodec();
  const mint = attempt('mint bytes', () => codec.decode(row.data));
  if (row.data.length !== 82 || !canonicalClassicSplBytes(row.data, codec.encode(mint)) || !mint.isInitialized || mint.decimals !== 6) refuse('mint');
  return mint;
}

export async function admitBattleChain(expected: BattleChainExpectation, observation: BattleChainObservation): Promise<AdmittedBattleChain> {
  // Capture every caller-owned value before the first await.
  const pins = attempt('expected addresses', () => ({
    programAddress: address(expected.programAddress), configAddress: address(expected.configAddress),
    mintAddress: address(expected.mintAddress), keeper: expected.keeper === null ? null : address(expected.keeper), genesisHash: String(expected.genesisHash),
  }));
  const seen = attempt('observation', () => ({
    genesisHash: String(observation.genesisHash), config: snapshot(observation.config), mint: snapshot(observation.mint),
  }));
  if (pins.programAddress !== FLASHPOINT_BATTLE_PROGRAM_ADDRESS) refuse('program');
  if (seen.genesisHash !== pins.genesisHash) refuse('genesis hash');
  const [configAddress, configBump] = await findConfigPda({ programAddress: pins.programAddress });
  if (pins.configAddress !== configAddress) refuse('config address');
  attempt('config owner', () => owned(seen.config, configAddress, pins.programAddress));
  const config = attempt('config bytes', () => getConfigDecoder().decode(seen.config.data));
  if (config.bump !== configBump) refuse('config bump');
  if (pins.keeper !== null && config.keeper !== pins.keeper) refuse('keeper');
  if (config.mint !== pins.mintAddress) refuse('config mint');
  mintOf(seen.mint, pins.mintAddress);
  return Object.freeze({
    programAddress: pins.programAddress, configAddress, mintAddress: pins.mintAddress,
    admin: config.admin, keeper: config.keeper, treasury: config.treasury, genesisHash: pins.genesisHash,
  });
}

/** The Config `init_config` creates: admin = the payer, keeper, and the treasury derived as the
 * admin's associated token account of the mint (never typed in). */
export type BattleInitExpectation = Readonly<{ mintAddress: string; admin: string; keeper: string; genesisHash: string }>;
/** `config` null: no account at the Config PDA. */
export type BattleInitObservation = Readonly<{ genesisHash: string; config: WireAccount | null; mint: WireAccount; treasury: WireAccount | null }>;

/** The Config this command creates, as an AdmittedBattleChain (so the send path stays one), and
 * whether exactly that Config exists already. The mint is fixed to this Config for ever (decision
 * 1a): it must be the admin's (mint authority) with no freeze authority (the program checks
 * neither). A Config of other values refuses `another config`. */
export async function admitBattleInit(expected: BattleInitExpectation, observation: BattleInitObservation): Promise<Readonly<{ chain: AdmittedBattleChain; exists: boolean }>> {
  const pins = attempt('expected addresses', () => ({
    mintAddress: address(expected.mintAddress), admin: address(expected.admin), keeper: address(expected.keeper), genesisHash: String(expected.genesisHash),
  }));
  const seen = attempt('observation', () => ({
    genesisHash: String(observation.genesisHash), mint: snapshot(observation.mint),
    config: observation.config === null ? null : snapshot(observation.config),
    treasury: observation.treasury === null ? null : snapshot(observation.treasury),
  }));
  const programAddress = FLASHPOINT_BATTLE_PROGRAM_ADDRESS;
  if (seen.genesisHash !== pins.genesisHash) refuse('genesis hash');
  const mint = mintOf(seen.mint, pins.mintAddress);
  if (mint.mintAuthority.__option !== 'Some' || mint.mintAuthority.value !== pins.admin) refuse('mint authority');
  if (mint.freezeAuthority.__option !== 'None') refuse('freeze authority');
  const [treasury] = await findAssociatedTokenPda({ owner: pins.admin, mint: pins.mintAddress, tokenProgram: TOKEN_PROGRAM_ADDRESS });
  if (seen.treasury === null) refuse('treasury');
  // Token-owned, canonical, this mint and owner, initialized and not frozen.
  attempt('treasury', () => tokenAccount(seen.treasury!, treasury, pins.mintAddress, pins.admin));
  const [configAddress, configBump] = await findConfigPda({ programAddress });
  let exists = false;
  const c = seen.config;
  // An absent account, or lamports sent to the PDA (System-owned, no data): Anchor's init creates it.
  if (c !== null && !(c.owner === SYSTEM_PROGRAM && c.data.length === 0 && c.executable !== true)) {
    attempt('config owner', () => owned(c, configAddress, programAddress));
    const config = attempt('another config', () => getConfigDecoder().decode(c.data));
    if (config.admin !== pins.admin || config.keeper !== pins.keeper || config.treasury !== treasury || config.mint !== pins.mintAddress || config.bump !== configBump) refuse('another config');
    exists = true;
  }
  const chain = Object.freeze({
    programAddress, configAddress, mintAddress: pins.mintAddress, admin: pins.admin, keeper: pins.keeper, treasury, genesisHash: pins.genesisHash,
  });
  return Object.freeze({ chain, exists });
}
