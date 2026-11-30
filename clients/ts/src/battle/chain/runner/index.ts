/** The Battle runner (FP-065 steps 3b and 4c): the typed loops, their ports and the CLI's rules,
 * without any Node I/O. The CLI (`tools/battle/battle.mjs`) binds them to files, keys and an RPC:
 * a literal loopback one, or the fixed devnet one (`endpointChain`). `devnet.ts` and `admit.ts` are
 * re-exported by name: their test seams (an injected fetch and clock, an injected program check)
 * stay module exports. */
export * from './refusal.js';
export * from './match.js';
export * from './parity.js';
export * from './state.js';
export * from './chain.js';
export * from './wallet.js';
export * from './send.js';
export * from './keeper.js';
export * from './args.js';
export * from './player.js';
export * from './attempt.js';
export * from './cluster.js';
export * from './single.js';
export * from './commands.js';
export {
  battleDevnetRpc, DEVNET_PACE, DEVNET_RECONCILE_EVERY_MS, DEVNET_RPC_ENV, DEVNET_RPC_FALLBACK_ENV, DEVNET_TIMEOUT_MS, devnetRpcFromEnv, endpointChain, endpointRunOptions, PUBLIC_DEVNET_RPC, RPC_DETAILS,
} from './devnet.js';
export type { DevnetRole, DevnetRpc, EndpointHooks } from './devnet.js';
export { ADMISSION_RETRY, admitForCommand } from './admit.js';
export type { AdmissionRetry, CommandAdmission, CommandAdmissionInput } from './admit.js';
