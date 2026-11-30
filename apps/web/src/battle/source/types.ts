// Battle data the screen reads, the same shape for the chain and the MODEL source (FP-066 design 2.3).
//
// The account types are the generated Codama types of FP-065 (idl/battle.json), imported type-only
// from the narrow SDK export `@flashpoint/client/battle/generated`: a type import adds nothing to the
// bundle, and the generated decoders (getBattleDecoder, getEntryDecoder) come from the same path
// without the chain client behind `@flashpoint/client/battle`. Program constants that the IDL does
// not carry stay named here, each with its source in programs/battle/src/state.rs.
import type {Battle, Entry, Round} from '@flashpoint/client/battle/generated';
import type {VaultRead} from './devnet-read';

/** Address of the screen's own API (snapshot, wallet); MODEL uses labels that are not on chain. */
export type Address = string;
/** A Pubkey field of the generated accounts (base58, branded by @solana/kit). */
export type ChainAddress = Battle['mint'];

/** state.rs `battle_state`. */
export const BATTLE_STATE = Object.freeze({joining: 1, live: 2, ended: 3, final: 4, cancelled: 5} as const);
/** state.rs `round_status`. */
export const ROUND_STATUS = Object.freeze({open: 1, applied: 2} as const);
/** state.rs `cancel_reason`. */
export const CANCEL_REASON = Object.freeze({matchCancelled: 1, matchAbandoned: 2, tooFewPlayers: 3, timeout: 4} as const);
/** state.rs MAX_ROUNDS, MAX_STEPS, HALFTIME_STEP, FREE_SLOT, MAX_PLAYERS, MIN_PLAYERS, USDC_DECIMALS. */
export const MAX_ROUNDS = 24;
export const MAX_STEPS = 32;
export const HALFTIME_STEP = 0xfe;
export const FREE_SLOT = 0xff;
export const MAX_PLAYERS = 100_000;
export const MIN_PLAYERS = 2;
export const USDC_DECIMALS = 6;
/** state.rs MIN_WINDOW_SECS, MAX_WINDOW_SECS, MAX_DELTA_SECS, START_TIMEOUT_SECS, MATCH_TIMEOUT_SECS. */
export const MIN_WINDOW_SECS = 5;
export const MAX_WINDOW_SECS = 600;
export const MAX_DELTA_SECS = 300;
export const START_TIMEOUT_SECS = 3 * 3600;
export const MATCH_TIMEOUT_SECS = 7 * 24 * 3600;

/**
 * The generated `Round` (state.rs `Round`, 64 bytes): tally counts tickets; `openHalf` is the half
 * its window opened in, `bonus` 1 when the applied, counted round gave its own pickers of the answer
 * a life (rule s1_h2).
 */
export type RoundAccount = Round;
/**
 * The generated `Battle` (state.rs `Battle`): `players` and `aliveWallets` count wallets, `tickets`
 * and `alive` count tickets; `hist` holds alive tickets and `histWallets` alive wallets per cell.
 */
export type BattleAccount = Battle;
/** The generated `Entry`. `lives` is only "as of `cursor` applied steps": read it through model/lives.ts. */
export type EntryAccount = Entry;

/**
 * Clock sysvar as observed by the reader. `observedAtMs` is the local wall time the value refers
 * to (a chain read takes the request/response midpoint: model/chain-clock.ts `observeClock`).
 * `rate` is chain seconds per wall second: absent (1) on chain, the speed factor in MODEL mode.
 */
export type ChainClock = Readonly<{unix: bigint; slot: bigint; observedAtMs: number; rate?: number}>;

export type SourceKind = 'devnet' | 'localnet' | 'model';

export type BattleSnapshot = Readonly<{
  battleAddress: Address;
  battle: BattleAccount;
  entry: EntryAccount | null;
  clock: ChainClock;
  contextSlot: bigint;
  fetchedAtMs: number;
  source: SourceKind;
  /** Devnet: the vault read in the same bank (model/verify.ts checks its balance); absent in MODEL. */
  vault?: VaultRead;
}>;

export type SourceState =
  | Readonly<{status: 'loading'}>
  | Readonly<{status: 'error'; error: string; last?: BattleSnapshot}>
  | Readonly<{status: 'ready'; snapshot: BattleSnapshot; stale: boolean}>;

/** Read side. The UI reads it through useSyncExternalStore: getState returns the same object until it changes. */
export interface BattleSource {
  getState(): SourceState;
  subscribe(listener: () => void): () => void;
  /** The connected wallet whose Entry is read, or null for a spectator. */
  setPlayer(address: Address | null): void;
  refresh(): Promise<void>;
  dispose(): void;
}

export type BattleAction = 'join' | 'pick' | 'claim' | 'refund' | 'finalize';
export type OpStatus = 'pending' | 'confirmed' | 'failed';
export type OpView = Readonly<{
  id: string;
  action: BattleAction;
  /** Round index for a pick, otherwise null. */
  round: number | null;
  outcome: number | null;
  status: OpStatus;
  /** Program error name or a client refusal, null unless failed. */
  error: string | null;
}>;
export type OpResult = Readonly<{ok: true; id: string} | {ok: false; id: string; error: string}>;

/** Write side: one call per player instruction. Keeper instructions never run in the browser. */
export interface BattleActions {
  join(): Promise<OpResult>;
  pick(round: number, outcome: 1 | 2 | 3): Promise<OpResult>;
  claim(): Promise<OpResult>;
  refund(): Promise<OpResult>;
  finalize(): Promise<OpResult>;
  operations(): readonly OpView[];
  subscribe(listener: () => void): () => void;
}
