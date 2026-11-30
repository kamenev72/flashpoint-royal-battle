// Read-only view of one Battle on Solana devnet (FP-066 step 4; decision 2026-11-28 #3: no wallet in
// the browser). One getGenesisHash per reader, then one getMultipleAccounts per read: the Battle
// account, its vault and the Clock sysvar, all from one bank at `confirmed`. Nothing else is read: no
// Entry accounts and no getProgramAccounts, since the crowd is in the Battle's own histograms. Every
// refusal is typed, so the page can tell a wrong address (permanent) from a busy RPC (transient).
import {getAddressDecoder, isAddress, type Address} from '@solana/kit';
import {DEVNET_GENESIS_HASH, DEVNET_RPC_URL} from '@flashpoint/client';
import {BATTLE_DISCRIMINATOR, FLASHPOINT_BATTLE_PROGRAM_ADDRESS, getBattleDecoder, getBattleSize, type Battle} from '@flashpoint/client/battle/generated';
import {observeClock} from '../model/chain-clock';
import type {ChainClock} from './types';

export const SYSVAR_CLOCK = 'SysvarC1ock11111111111111111111111111111111';
export const SYSVAR_OWNER = 'Sysvar1111111111111111111111111111111111111';
export const TOKEN_PROGRAM = 'TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA';
/** Classic SPL token account: mint 0..32, authority 32..64, amount u64 LE at 64; 165 bytes. */
const TOKEN_ACCOUNT_SIZE = 165;
const CLOCK_SIZE = 40;
export const DEVNET_READ_TIMEOUT_MS = 10_000;

/**
 * `address`: the `?battle=` value is not an account address; `cluster`: the RPC is not devnet;
 * `missing`, `owner`, `size`, `discriminator`, `decode`: the account is not a Battle of the deployed
 * program; `rate-limit`, `rpc`: the RPC failed or answered something malformed, try again later.
 */
export type RefusalKind = 'address' | 'cluster' | 'missing' | 'owner' | 'size' | 'discriminator' | 'decode' | 'rate-limit' | 'rpc';

export class ViewerRefusal extends Error {
  readonly kind: RefusalKind;
  /** The reason in plain words, without the kind: what the page shows. */
  readonly detail: string;
  constructor(kind: RefusalKind, detail: string) {
    super(`battle viewer ${kind}: ${detail}`);
    this.name = 'ViewerRefusal';
    this.kind = kind;
    this.detail = detail;
  }
  /** Worth another read later: the RPC, not the account, is at fault. */
  get transient(): boolean {
    return this.kind === 'rpc' || this.kind === 'rate-limit';
  }
}

/** The vault's balance, or why it could not be read as this battle's vault. */
export type VaultRead = Readonly<{amount: bigint}> | Readonly<{problem: string}>;

export type DevnetRead = Readonly<{
  battleAddress: Address;
  battle: Battle;
  vault: VaultRead;
  clock: ChainClock;
  /** Slot of the bank that answered; the next read asks for at least this slot. */
  contextSlot: bigint;
  fetchedAtMs: number;
}>;

/** The part of `fetch` the reader uses, so tests stub it without a network. */
export type JsonFetch = (url: string, init: {method: 'POST'; headers: Record<string, string>; body: string; signal: AbortSignal}) => Promise<{ok: boolean; status: number; json(): Promise<unknown>}>;

export type DevnetReaderOptions = Readonly<{
  fetch: JsonFetch;
  rpcUrl?: string;
  genesisHash?: string;
  nowMs?: () => number;
  timeoutMs?: number;
}>;

export interface DevnetReader {
  read(battleAddress: Address): Promise<DevnetRead>;
}

/** The `battle` query parameter as a base58 account address. */
export function battleAddressFromQuery(search: string): Address {
  const value = new URLSearchParams(search).get('battle');
  if (value === null || !isAddress(value)) throw new ViewerRefusal('address', 'the battle= parameter must be a devnet account address');
  return value;
}

type AccountRow = Readonly<{owner: string; data: Uint8Array}>;

function base64Bytes(text: string): Uint8Array {
  const binary = atob(text);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) out[i] = binary.charCodeAt(i);
  return out;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** One `getMultipleAccounts` row (base64), null for a missing account; malformed rows are an RPC fault. */
function accountRow(value: unknown): AccountRow | null {
  if (value === null) return null;
  if (!isRecord(value) || typeof value.owner !== 'string' || !Array.isArray(value.data) || value.data[1] !== 'base64' || typeof value.data[0] !== 'string') throw new ViewerRefusal('rpc', 'malformed account row');
  try {
    return {owner: value.owner, data: base64Bytes(value.data[0])};
  } catch {
    throw new ViewerRefusal('rpc', 'account data is not base64');
  }
}

function sameBytes(a: ArrayLike<number>, b: ArrayLike<number>, length: number): boolean {
  for (let i = 0; i < length; i += 1) if (a[i] !== b[i]) return false;
  return true;
}

/** The Battle account: owned by the deployed program, its exact size, its discriminator, canonical bytes. */
export function decodeBattleRow(row: AccountRow | null, programAddress: string = FLASHPOINT_BATTLE_PROGRAM_ADDRESS): Battle {
  if (row === null) throw new ViewerRefusal('missing', 'no account at this address on devnet');
  if (row.owner !== programAddress) throw new ViewerRefusal('owner', 'the account is not owned by the Battle program');
  if (row.data.length !== getBattleSize()) throw new ViewerRefusal('size', `${row.data.length} bytes, a Battle has ${getBattleSize()}`);
  if (!sameBytes(row.data, BATTLE_DISCRIMINATOR, 8)) throw new ViewerRefusal('discriminator', 'the account is not a Battle');
  try {
    return getBattleDecoder().decode(row.data);
  } catch {
    throw new ViewerRefusal('decode', 'the Battle bytes do not decode');
  }
}

/** Clock sysvar: slot u64 LE at 0, unix_timestamp i64 LE at 32. */
export function decodeClockRow(row: AccountRow | null): Readonly<{slot: bigint; unix: bigint}> {
  if (row === null || row.owner !== SYSVAR_OWNER || row.data.length !== CLOCK_SIZE) throw new ViewerRefusal('rpc', 'malformed Clock sysvar');
  const view = new DataView(row.data.buffer, row.data.byteOffset, row.data.byteLength);
  return {slot: view.getBigUint64(0, true), unix: view.getBigInt64(32, true)};
}

/** The vault must be a classic SPL token account of the battle's mint whose authority is the battle. */
export function decodeVaultRow(row: AccountRow | null, battle: Battle, battleAddress: string): VaultRead {
  if (row === null) return {problem: 'the vault account does not exist'};
  if (row.owner !== TOKEN_PROGRAM || row.data.length !== TOKEN_ACCOUNT_SIZE) return {problem: 'the vault is not a classic SPL token account'};
  const addresses = getAddressDecoder();
  if (addresses.decode(row.data.subarray(0, 32)) !== battle.mint) return {problem: 'the vault holds another mint'};
  if (addresses.decode(row.data.subarray(32, 64)) !== battleAddress) return {problem: 'the vault is not controlled by the battle'};
  return {amount: new DataView(row.data.buffer, row.data.byteOffset + 64, 8).getBigUint64(0, true)};
}

export function createDevnetReader(options: DevnetReaderOptions): DevnetReader {
  const rpcUrl = options.rpcUrl ?? DEVNET_RPC_URL;
  const genesisHash = options.genesisHash ?? DEVNET_GENESIS_HASH;
  const nowMs = options.nowMs ?? (() => Date.now());
  const timeoutMs = options.timeoutMs ?? DEVNET_READ_TIMEOUT_MS;
  let id = 0;
  let clusterChecked = false;
  let minContextSlot = 0n;
  const vaults = new Map<string, string>();

  async function call(method: string, params: readonly unknown[]): Promise<unknown> {
    id += 1;
    const abort = new AbortController();
    const timer = setTimeout(() => abort.abort(), timeoutMs);
    let response: Awaited<ReturnType<JsonFetch>>;
    let body: unknown;
    try {
      response = await options.fetch(rpcUrl, {method: 'POST', headers: {'content-type': 'application/json'}, body: JSON.stringify({jsonrpc: '2.0', id, method, params}), signal: abort.signal});
      if (response.status === 429) throw new ViewerRefusal('rate-limit', `${method}: HTTP 429`);
      if (!response.ok) throw new ViewerRefusal('rpc', `${method}: HTTP ${response.status}`);
      body = await response.json();
    } catch (error) {
      if (error instanceof ViewerRefusal) throw error;
      throw new ViewerRefusal('rpc', `${method}: ${abort.signal.aborted ? 'timed out' : 'request failed'}`);
    } finally {
      clearTimeout(timer);
    }
    if (!isRecord(body)) throw new ViewerRefusal('rpc', `${method}: malformed response`);
    if (body.error !== undefined) {
      const code = isRecord(body.error) && typeof body.error.code === 'number' ? body.error.code : null;
      throw new ViewerRefusal(code === 429 ? 'rate-limit' : 'rpc', `${method}: error ${code ?? 'unknown'}`);
    }
    if (!('result' in body)) throw new ViewerRefusal('rpc', `${method}: no result`);
    return body.result;
  }

  async function checkCluster(): Promise<void> {
    const seen = await call('getGenesisHash', []);
    if (typeof seen !== 'string') throw new ViewerRefusal('rpc', 'getGenesisHash: malformed result');
    if (seen !== genesisHash) throw new ViewerRefusal('cluster', 'the RPC is not Solana devnet');
    clusterChecked = true;
  }

  async function accounts(keys: readonly string[]): Promise<Readonly<{slot: bigint; rows: readonly (AccountRow | null)[]; sentAtMs: number; receivedAtMs: number}>> {
    const sentAtMs = nowMs();
    const result = await call('getMultipleAccounts', [keys, {encoding: 'base64', commitment: 'confirmed', minContextSlot: Number(minContextSlot)}]);
    const receivedAtMs = nowMs();
    if (!isRecord(result) || !isRecord(result.context) || typeof result.context.slot !== 'number' || !Array.isArray(result.value) || result.value.length !== keys.length) throw new ViewerRefusal('rpc', 'getMultipleAccounts: malformed result');
    const slot = BigInt(result.context.slot);
    if (slot < minContextSlot) throw new ViewerRefusal('rpc', 'getMultipleAccounts: answer from an older bank');
    return {slot, rows: result.value.map(accountRow), sentAtMs, receivedAtMs};
  }

  return Object.freeze({
    async read(battleAddress: Address): Promise<DevnetRead> {
      if (!isAddress(battleAddress)) throw new ViewerRefusal('address', 'not an account address');
      if (!clusterChecked) await checkCluster();
      let vaultAddress = vaults.get(battleAddress);
      if (vaultAddress === undefined) {
        // First read of this battle: learn its vault (fixed at create_battle), then read all three from
        // one bank no older than this one.
        const first = await accounts([battleAddress]);
        vaultAddress = decodeBattleRow(first.rows[0] ?? null).vault;
        vaults.set(battleAddress, vaultAddress);
        minContextSlot = first.slot;
      }
      const seen = await accounts([battleAddress, vaultAddress, SYSVAR_CLOCK]);
      const battle = decodeBattleRow(seen.rows[0] ?? null);
      const clock = decodeClockRow(seen.rows[2] ?? null);
      minContextSlot = seen.slot;
      return Object.freeze({
        battleAddress,
        battle,
        vault: battle.vault === vaultAddress ? decodeVaultRow(seen.rows[1] ?? null, battle, battleAddress) : {problem: 'the battle names another vault'},
        clock: observeClock(clock.unix, clock.slot, seen.sentAtMs, seen.receivedAtMs),
        contextSlot: seen.slot,
        fetchedAtMs: seen.receivedAtMs,
      });
    },
  });
}
