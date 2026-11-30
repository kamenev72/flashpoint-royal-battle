/** The one devnet cluster the Battle CLI talks to (operator decision 2026-11-20, «own transport»):
 * its public URL and genesis come from the SDK's constants (`config.ts`, imported, never edited),
 * never from the command line. The genesis never comes from the environment either; the operator's
 * own RPC URL may (`BATTLE_DEVNET_RPC_URL`, `devnet.ts`), and must then answer this genesis.
 * `tests/battle-chain-devnet.test.ts` pins both literals, so a change of either constant fails a
 * Battle test instead of moving Battle's endpoint. */
import { DEVNET_GENESIS_HASH, DEVNET_RPC_URL } from '../../../config.js';

export const BATTLE_DEVNET = Object.freeze({ cluster: 'devnet' as const, url: DEVNET_RPC_URL, genesisHash: DEVNET_GENESIS_HASH });
/** Mainnet-beta's genesis: no Battle command ever runs against it, over any endpoint. */
export const MAINNET_BETA_GENESIS_HASH = '5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d';
