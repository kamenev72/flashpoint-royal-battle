/** The Battle program as deployed (FP-065 step 4c): its loader-v3 Program and ProgramData accounts,
 * read in one bank, admitted only for the pinned ELF and the expected upgrade authority. The
 * deployment may be padded (`solana program deploy --max-len`): the ELF must then be followed by
 * zero bytes only. The deploy slot is only bounded by the read's context slot (localhost: 0). */
import { address, getAddressDecoder, getAddressEncoder, getProgramDerivedAddress, type Address, type ProgramDerivedAddress } from '@solana/kit';
import { owned, type WireAccount } from '../../accounts.js';
import { hashBytes } from '../../transaction.js';
import { FLASHPOINT_BATTLE_PROGRAM_ADDRESS } from './generated/programs/index.js';

export const LOADER_V3 = 'BPFLoaderUpgradeab1e11111111111111111111111';
/** The LinuxGnuX86_64 `battle_pin` (crates/local-harness/src/program_fixture.rs); tied to it by
 * tests/battle-chain-admission.test.ts through fixtures/battle-accounts.json (battle_cycle.rs) and
 * to reports/battle/cu_profile.json. */
export const BATTLE_ELF = Object.freeze({ sha256: 'e0814208f4e0ac325f5913fd3ba26ed52aebdb76c5fb53d412530c876d51e6cf', bytes: 408_120 });
/** `decodeAccountBase64`'s bound (accounts.ts): a devnet deploy needs `--max-len` <= 1,048,531. */
export const MAX_PROGRAM_DATA = 1_048_576;
/** ProgramData: u32 variant 3, u64 deploy slot, the authority option (tag at 12, key at 13..45), ELF at 45. */
const PROGRAM_DATA_HEADER = 45;
const ELF_MAGIC = [0x7f, 0x45, 0x4c, 0x46, 0x02, 0x01, 0x01] as const;

export type ProgramObservation = Readonly<{ contextSlot: bigint; program: WireAccount | null; programData: WireAccount | null }>;
/** Public facts of the admitted deployment (the CLI prints them as evidence). */
export type BattleDeployment = Readonly<{
  programData: Address; elfSha256: string; elfBytes: number; programDataBytes: number; deploySlot: bigint; upgradeAuthority: Address | null;
}>;
export type ProgramExpectation = Readonly<{ upgradeAuthority: string | null }>;

function refuse(reason: string): never {
  throw new Error('Battle admission refused: ' + reason);
}

/** The ProgramData PDA of the Battle program under the upgradeable loader. */
export function findBattleProgramDataPda(): Promise<ProgramDerivedAddress> {
  return getProgramDerivedAddress({ programAddress: address(LOADER_V3), seeds: [getAddressEncoder().encode(FLASHPOINT_BATTLE_PROGRAM_ADDRESS)] });
}

/** Module export for tests only (chain/index.ts does not re-export it): the pin is a parameter. */
export async function checkBattleProgram(pin: Readonly<{ sha256: string; bytes: number }>, expected: ProgramExpectation, o: ProgramObservation): Promise<BattleDeployment> {
  // Capture every caller-owned value before the first await.
  const pinned = { sha256: String(pin.sha256), bytes: Number(pin.bytes) };
  let authority: Address | null;
  try { authority = expected.upgradeAuthority === null ? null : address(expected.upgradeAuthority); } catch { return refuse('expected upgrade authority'); }
  const contextSlot = o.contextSlot;
  const copy = (row: WireAccount | null) => row === null ? null : { address: address(row.address), owner: address(row.owner), data: Uint8Array.from(row.data), executable: row.executable === true };
  const program = copy(o.program), pd = copy(o.programData);
  if (!Number.isSafeInteger(pinned.bytes) || pinned.bytes < 64 || !/^[0-9a-f]{64}$/.test(pinned.sha256) || typeof contextSlot !== 'bigint') refuse('pin');
  const [pda] = await findBattleProgramDataPda();
  // The Program account: executable, owned by the loader, pointing at the ProgramData PDA. (owned()
  // refuses executable accounts, so the checks are written out.)
  if (program === null || program.address !== FLASHPOINT_BATTLE_PROGRAM_ADDRESS) refuse('program account');
  if (program.owner !== LOADER_V3) refuse('program owner');
  if (program.executable !== true) refuse('program executable');
  const pv = new DataView(program.data.buffer, program.data.byteOffset, program.data.byteLength);
  if (program.data.length !== 36 || pv.getUint32(0, true) !== 2 || getAddressDecoder().decode(program.data.subarray(4)) !== pda) refuse('program data address');
  // The ProgramData account: not executable, owned by the loader, at the PDA.
  if (pd === null) refuse('program data missing');
  try { owned(pd, pda, address(LOADER_V3)); } catch { refuse('program data owner'); }
  const d = pd.data;
  if (d.length < PROGRAM_DATA_HEADER + pinned.bytes || d.length > MAX_PROGRAM_DATA) refuse('program data size');
  const dv = new DataView(d.buffer, d.byteOffset, d.byteLength);
  if (dv.getUint32(0, true) !== 3) refuse('program data variant');
  const deploySlot = dv.getBigUint64(4, true);
  if (deploySlot > contextSlot) refuse('program data slot');
  // The authority option. None (an expected `none`): only the tag counts. The loader's SetAuthority
  // rewrites the serialized option alone, so bytes 13..45 keep the old key and are no evidence.
  if (authority === null) {
    if (d[12] !== 0) refuse('upgrade authority');
  } else if (d[12] !== 1 || getAddressDecoder().decode(d.subarray(13, 45)) !== authority) refuse('upgrade authority');
  if (!ELF_MAGIC.every((b, i) => d[PROGRAM_DATA_HEADER + i] === b)) refuse('elf magic');
  const end = PROGRAM_DATA_HEADER + pinned.bytes;
  if (await hashBytes(d.subarray(PROGRAM_DATA_HEADER, end)) !== pinned.sha256) refuse('elf hash');
  for (let i = end; i < d.length; i++) if (d[i] !== 0) refuse('program data tail');
  return Object.freeze({
    programData: pda, elfSha256: pinned.sha256, elfBytes: pinned.bytes, programDataBytes: d.length, deploySlot, upgradeAuthority: authority,
  });
}

/** The deployment, admitted against the pinned Battle ELF: callers cannot provide another hash. */
export function admitBattleProgram(expected: ProgramExpectation, o: ProgramObservation): Promise<BattleDeployment> {
  return checkBattleProgram(BATTLE_ELF, expected, o);
}
