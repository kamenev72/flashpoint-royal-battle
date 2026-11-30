/** A command's admission (FP-065 step 4c), before any state is opened: the cluster by its genesis
 * hash, the deployed program by its real key when asked (always on devnet, and for init-config),
 * then the Config (or the Config init-config creates), the mint and the keeper. Every refusal is a
 * RunnerRefusal: `rpc` / `genesis` for the cluster, `admission` with the admission's fixed reason
 * for the accounts. */
import { address } from '@solana/kit';
import { findAssociatedTokenPda, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import { admitBattleChain, admitBattleInit, type AdmittedBattleChain } from '../admission.js';
import { findConfigPda } from '../generated/pdas/index.js';
import { FLASHPOINT_BATTLE_PROGRAM_ADDRESS } from '../generated/programs/index.js';
import { admitBattleProgram, findBattleProgramDataPda, type BattleDeployment, type ProgramExpectation, type ProgramObservation } from '../program.js';
import { readChain, RpcFailure, type BattleChainPort } from './chain.js';
import { BATTLE_DEVNET } from './cluster.js';
import { RunnerRefusal } from './refusal.js';

export type CommandAdmission = Readonly<{ admitted: AdmittedBattleChain; deployment: BattleDeployment | null; initExists: boolean | null }>;
export type CommandAdmissionInput = Readonly<{
  genesisHash: string; mint: string;
  /** The keeper the Config must hold; null: not pinned (set-config, withdraw-fee). */
  keeper: string | null;
  /** The program's expected upgrade authority (null: none); null itself: no program admission (loopback only). */
  program: ProgramExpectation | null;
  /** init-config: the Config to create (admin = the payer). */
  init?: Readonly<{ admin: string; keeper: string }>;
}>;
/** The CLI's admission retry: 50 attempts 200 ms apart (about 10 s) for the genesis read and for
 * the one-bank read, bounded by the command's deadline too. */
export const ADMISSION_RETRY = Object.freeze({ attempts: 50, intervalMs: 200 });
export type AdmissionRetry = Readonly<{ sleep: (ms: number) => Promise<void>; shouldStop?: () => boolean; attempts?: number; intervalMs?: number }>;
type ProgramCheck = (expected: ProgramExpectation, o: ProgramObservation) => Promise<BattleDeployment>;

const ADMISSION = 'Battle admission refused: ';

/** The genesis read, retried like a chain read (a public RPC's 429 is a wait). */
async function readGenesis(port: BattleChainPort, retry: AdmissionRetry): Promise<string> {
  const attempts = retry.attempts ?? ADMISSION_RETRY.attempts;
  for (let i = 0; ; i++) {
    if (i > 0 && retry.shouldStop?.()) throw new RunnerRefusal('stopped', 'genesis');
    try { return await port.genesisHash(); } catch (e) {
      if (e instanceof RunnerRefusal) throw e;
      if (!(e instanceof RpcFailure) || i + 1 >= attempts) throw new RunnerRefusal('rpc', 'genesis');
      await retry.sleep(retry.intervalMs ?? ADMISSION_RETRY.intervalMs);
    }
  }
}

/** Module export for tests only (runner/index.ts does not re-export it): the program check is a parameter. */
export async function admitForCommandWith(programCheck: ProgramCheck, port: BattleChainPort, input: CommandAdmissionInput, retry: AdmissionRetry): Promise<CommandAdmission> {
  const genesisHash = String(input.genesisHash), mint = address(input.mint);
  const program = input.program === null ? null : Object.freeze({ upgradeAuthority: input.program.upgradeAuthority });
  const init = input.init ? Object.freeze({ admin: address(input.init.admin), keeper: address(input.init.keeper) }) : null;
  const keeper = input.keeper === null ? null : address(input.keeper);
  // Devnet means program admission: no command runs there on a Config alone (any endpoint).
  if (genesisHash === BATTLE_DEVNET.genesisHash && program === null) throw new RunnerRefusal('admission', 'program pin required on devnet');
  if (init !== null && program === null) throw new RunnerRefusal('admission', 'program pin required for init-config');
  const seen = await readGenesis(port, retry);
  if (seen !== genesisHash) throw new RunnerRefusal('genesis', '');
  const [config] = await findConfigPda();
  const readRetry = { sleep: retry.sleep, attempts: retry.attempts ?? ADMISSION_RETRY.attempts, ...(retry.shouldStop ? { shouldStop: retry.shouldStop } : {}) };
  try {
    let deployment: BattleDeployment | null = null;
    let rows;
    if (program !== null) {
      const [programData] = await findBattleProgramDataPda();
      const treasury = init ? (await findAssociatedTokenPda({ owner: init.admin, mint, tokenProgram: TOKEN_PROGRAM_ADDRESS }))[0] : null;
      // One bank: the program, its ProgramData (the one large row), the Config, the mint (and the
      // treasury init-config needs).
      const read = await readChain(port, [FLASHPOINT_BATTLE_PROGRAM_ADDRESS, programData, config, mint, ...(treasury ? [treasury] : [])], 0n, readRetry, 1);
      deployment = await programCheck(program, { contextSlot: read.slot, program: read.accounts[0] ?? null, programData: read.accounts[1] ?? null });
      rows = read.accounts.slice(2);
    } else {
      rows = (await readChain(port, [config, mint], 0n, readRetry)).accounts;
    }
    const [cfg, mintRow, treasuryRow] = rows;
    if (!mintRow) throw new Error(ADMISSION + 'mint account');
    if (init !== null) {
      const r = await admitBattleInit({ mintAddress: mint, admin: init.admin, keeper: init.keeper, genesisHash }, { genesisHash: seen, config: cfg ?? null, mint: mintRow, treasury: treasuryRow ?? null });
      return Object.freeze({ admitted: r.chain, deployment, initExists: r.exists });
    }
    if (!cfg) throw new Error(ADMISSION + 'config account');
    const admitted = await admitBattleChain(
      { programAddress: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, configAddress: config, mintAddress: mint, keeper, genesisHash },
      { genesisHash: seen, config: cfg, mint: mintRow });
    return Object.freeze({ admitted, deployment, initExists: null });
  } catch (e) {
    if (e instanceof RunnerRefusal) throw e;
    // The admission's reasons are fixed literals: safe to pass on.
    const m = e instanceof Error && e.message.startsWith(ADMISSION) ? e.message.slice(ADMISSION.length) : '';
    throw new RunnerRefusal('admission', /^[a-z][a-z -]{0,63}$/.test(m) ? m : '');
  }
}

/** The CLI's admission: the program check is the pinned one (`admitBattleProgram`). */
export function admitForCommand(port: BattleChainPort, input: CommandAdmissionInput, retry: AdmissionRetry): Promise<CommandAdmission> {
  return admitForCommandWith(admitBattleProgram, port, input, retry);
}
