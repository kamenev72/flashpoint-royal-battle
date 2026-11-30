/** The chain as the keeper runner sees it: one port with the reads, simulation and sends it uses,
 * and the read contract of `nextKeeperStep` (finalized head first, then the accounts and the Clock
 * from one confirmed bank at a context slot no lower than any read before). `kitBattleChain` binds
 * the port to a Kit RPC: the loopback one, or the paced fixed devnet one (`devnet.ts`). */
import type { Address, Base64EncodedWireTransaction, Rpc, Signature, SolanaRpcApi } from '@solana/kit';
import { address } from '@solana/kit';
import { decodeAccountBase64, rpcAccount, type WireAccount } from '../../../accounts.js';
import type { JournalStatus } from '../../../journal.js';
import type { OperationRpcPort } from '../../../sender.js';
import { encodeBase64 } from '../../../transaction.js';
import { RunnerRefusal } from './refusal.js';

export const SYSVAR_CLOCK = 'SysvarC1ock11111111111111111111111111111111';

/** A failed RPC call (transport, rate limit, a node behind minContextSlot): a port throws this and
 * only this for an RPC failure, so a caller can wait it out and still stop on anything else. */
export class RpcFailure extends Error {
  constructor(method: string) {
    super(`battle rpc failure: ${method}`);
    this.name = 'RpcFailure';
  }
}

export type ChainHead = Readonly<{ slot: bigint; blockHeight: bigint }>;
export type AccountsRead = Readonly<{ slot: bigint; accounts: readonly (WireAccount | null)[]; unixTimestamp: bigint }>;
/** `commitment` is the node's confirmation status (`processed` when it reports none). */
export type SignatureSeen = Readonly<{ slot: bigint; err: unknown; commitment: 'processed' | 'confirmed' | 'finalized' }>;
/** A status lookup and the context slot of the node that answered: a null from a node behind the
 * finalized slot of the expiry decision proves nothing. */
export type StatusLookup = Readonly<{ seen: SignatureSeen | null; contextSlot: bigint }>;

export interface BattleChainPort {
  /** The sender's port (send, status, receipt). It carries no devnet profile, on devnet too: Battle
   * packets are unprofiled, and the cluster is bound by the genesis hash each send checks. */
  readonly operations: OperationRpcPort;
  genesisHash(): Promise<string>;
  finalizedHead(): Promise<ChainHead>;
  /** The accounts and the Clock sysvar from one bank at `confirmed`, at or after `minContextSlot`.
   * The row at `largeIndex` (a program's ProgramData) may hold up to 1 MiB; every other row, 12 KiB. */
  readWithClock(addresses: readonly string[], minContextSlot: bigint, largeIndex?: number): Promise<AccountsRead>;
  /** A blockhash and the context slot of the bank that issued it. */
  latestBlockhash(minContextSlot: bigint): Promise<{ blockhash: string; lastValidBlockHeight: bigint; contextSlot: bigint }>;
  /** Simulate a signed or unsigned wire without signature checks; `err` null when it would succeed. */
  simulate(wireBase64: string, minContextSlot: bigint): Promise<{ err: unknown }>;
  /** The signature's status with a history search (null when the node has none). Throws on an RPC failure. */
  signatureStatus(signature: string): Promise<StatusLookup>;
}

/** `Clock.unix_timestamp`: i64 little endian at offset 32 of the 40-byte sysvar. */
export function clockUnixTimestamp(data: ArrayLike<number>): bigint {
  if (data.length !== 40) throw new RunnerRefusal('chain', 'clock sysvar');
  return new DataView(Uint8Array.from(data).buffer).getBigInt64(32, true);
}

/** The variant of a failed instruction (`Custom`, `ComputationalBudgetExceeded`,
 * `ProgramFailedToComplete`, ...), or null when the error is not an instruction's. */
export function instructionErrorName(err: unknown): string | null {
  if (err === null || typeof err !== 'object' || !('InstructionError' in err)) return null;
  const ie = (err as { InstructionError: unknown }).InstructionError;
  if (!Array.isArray(ie) || ie.length !== 2) return 'InstructionError';
  const inner = ie[1] as unknown;
  if (typeof inner === 'string') return safeName(inner, 'InstructionError');
  if (inner !== null && typeof inner === 'object' && Object.keys(inner).length === 1) return safeName(Object.keys(inner)[0], 'InstructionError');
  return 'InstructionError';
}

/** The program error code of a failed instruction (`{ InstructionError: [i, { Custom: n }] }`), or null. */
export function programErrorCode(err: unknown): number | null {
  if (err === null || typeof err !== 'object' || !('InstructionError' in err)) return null;
  const ie = (err as { InstructionError: unknown }).InstructionError;
  if (!Array.isArray(ie) || ie.length !== 2) return null;
  const inner = ie[1] as unknown;
  if (inner === null || typeof inner !== 'object' || !('Custom' in inner)) return null;
  const code = Number((inner as { Custom: unknown }).Custom);
  return Number.isSafeInteger(code) ? code : null;
}

/** An error variant name as the operator may see it: an identifier, or `error` (an RPC must not
 * put arbitrary text into refusals, progress lines or logs). */
export function safeName(name: string | null | undefined, fallback = 'error'): string {
  return typeof name === 'string' && /^[A-Za-z][A-Za-z0-9]{0,47}$/.test(name) ? name : fallback;
}

/** The name of a transaction error that is not a program error (`'BlockhashNotFound'`,
 * `{ InsufficientFundsForRent: ... }`, ...), or null. */
export function transactionErrorName(err: unknown): string | null {
  if (typeof err === 'string') return safeName(err);
  if (err !== null && typeof err === 'object') {
    const keys = Object.keys(err);
    if (keys.length === 1 && keys[0] !== 'InstructionError') return safeName(keys[0]);
  }
  return null;
}

/** A bounded printable rendering of a transaction error for the journal (journal.ts status). */
export function errorText(err: unknown): string {
  let s = '';
  try { s = JSON.stringify(err, (_k, v: unknown) => typeof v === 'bigint' ? v.toString() : v) ?? ''; } catch { s = ''; }
  s = s.replace(/[^\x20-\x7e]/g, '').slice(0, 256);
  return s.length > 0 ? s : 'error';
}

/** One read: the confirmed context `slot` of the accounts and the Clock (`now`), and the finalized
 * head read before it (`finalizedSlot`, `height`). */
export type ChainRead = Readonly<{ slot: bigint; height: bigint; finalizedSlot: bigint; now: bigint; accounts: readonly (WireAccount | null)[] }>;

/** One read under the executor's contract. `floor` is the highest context slot read before; a node
 * behind it answers with an error, retried every 200 ms (`attempts` times, then refused `rpc`).
 * `largeIndex` names the one row that may be large (`readWithClock`). */
export async function readChain(port: BattleChainPort, addresses: readonly string[], floor: bigint, retry: Readonly<{ sleep: (ms: number) => Promise<void>; attempts?: number; shouldStop?: () => boolean }>, largeIndex?: number): Promise<ChainRead> {
  const attempts = retry.attempts ?? 300;
  for (let i = 0; ; i++) {
    // A stop asked for while the RPC fails reaches the retries (not only the next step).
    if (i > 0 && retry.shouldStop?.()) throw new RunnerRefusal('stopped', 'read');
    try {
      const head = await port.finalizedHead();
      const min = head.slot > floor ? head.slot : floor;
      const r = await port.readWithClock(addresses, min, largeIndex);
      if (r.slot < min || r.accounts.length !== addresses.length) throw new Error('read below the floor');
      return Object.freeze({ slot: r.slot, height: head.blockHeight, finalizedSlot: head.slot, now: r.unixTimestamp, accounts: r.accounts });
    } catch (e) {
      if (e instanceof RunnerRefusal) throw e;
      if (i + 1 >= attempts) throw new RunnerRefusal('rpc', 'read');
      await retry.sleep(200);
    }
  }
}

type AccountRow = { owner: string; data: readonly [string, string]; executable: boolean } | null;

/** Run one RPC call; any failure but a refusal becomes `RpcFailure`. */
async function call<T>(method: string, f: () => Promise<T>): Promise<T> {
  try { return await f(); } catch (e) {
    if (e instanceof RunnerRefusal) throw e;
    throw new RpcFailure(method);
  }
}

/** A large returned row (a program's ProgramData): canonical base64, at most 1 MiB decoded
 * (`decodeAccountBase64`), with its owner and executable flag. */
function wideAccount(key: Address, row: AccountRow): WireAccount {
  if (!row || !Array.isArray(row.data) || typeof row.data[0] !== 'string' || row.data[1] !== 'base64' || typeof row.executable !== 'boolean') throw new Error('Missing or invalid returned account');
  return { address: key, owner: address(row.owner), data: decodeAccountBase64(row.data[0]), executable: row.executable };
}

/** The port over a Kit RPC. Sends skip preflight: the runner simulates first, and a send error
 * would otherwise hide whether the packet was accepted. With `pinnedGenesis` (the devnet port, whose
 * URL is fixed for the process), the genesis hash is read until it answers that pin, then kept
 * for the process: a re-read of the same endpoint adds nothing a lying RPC could not fake. */
export function kitBattleChain(rpc: Rpc<SolanaRpcApi>, options: Readonly<{ pinnedGenesis?: string }> = {}): BattleChainPort {
  let genesisSeen: string | null = null;
  const operations: OperationRpcPort = Object.freeze({
    async getGenesisHash() {
      if (genesisSeen !== null) return genesisSeen;
      const g = await call('getGenesisHash', async () => String(await rpc.getGenesisHash().send()));
      if (options.pinnedGenesis !== undefined && g === options.pinnedGenesis) genesisSeen = g;
      return g;
    },
    async sendTransaction(wire: Uint8Array) {
      return call('sendTransaction', async () => String(await rpc.sendTransaction(encodeBase64(wire) as Base64EncodedWireTransaction, { encoding: 'base64', skipPreflight: true, maxRetries: 0n }).send()));
    },
    async getSignatureStatus(signature: string): Promise<JournalStatus | null> {
      return call('getSignatureStatuses', async () => {
        const v = (await rpc.getSignatureStatuses([signature as Signature], { searchTransactionHistory: true }).send()).value[0];
        if (!v) return null;
        return { commitment: v.confirmationStatus ?? 'processed', slot: String(v.slot), error: v.err === null ? null : errorText(v.err) };
      });
    },
    async getTransaction(signature: string, options: { commitment: 'finalized'; encoding: 'base64'; maxSupportedTransactionVersion: 0 }) {
      return call('getTransaction', () => rpc.getTransaction(signature as Signature, options).send());
    },
  });
  return Object.freeze({
    operations,
    genesisHash: () => operations.getGenesisHash(),
    async finalizedHead() {
      return call('getEpochInfo', async () => {
        const e = await rpc.getEpochInfo({ commitment: 'finalized' }).send();
        return { slot: BigInt(e.absoluteSlot), blockHeight: BigInt(e.blockHeight) };
      });
    },
    async readWithClock(addresses: readonly string[], minContextSlot: bigint, largeIndex?: number) {
      const keys = [...addresses, SYSVAR_CLOCK].map(a => address(a));
      return call('getMultipleAccounts', async () => {
        const r = await rpc.getMultipleAccounts(keys, { commitment: 'confirmed', encoding: 'base64', minContextSlot }).send();
        const rows = r.value as unknown as readonly AccountRow[];
        if (rows.length !== keys.length) throw new Error('account count');
        const clock = rows[rows.length - 1];
        if (!clock) throw new Error('clock sysvar');
        const accounts = rows.slice(0, -1).map((row, i) => row === null ? null
          : i === largeIndex ? wideAccount(keys[i]!, row)
          : rpcAccount(keys[i]!, { owner: row.owner, data: [row.data[0], row.data[1]], executable: row.executable }));
        const clockRow = rpcAccount(keys[keys.length - 1]!, { owner: clock.owner, data: [clock.data[0], clock.data[1]], executable: clock.executable });
        return { slot: BigInt(r.context.slot), accounts, unixTimestamp: clockUnixTimestamp(clockRow.data) };
      });
    },
    async latestBlockhash(minContextSlot: bigint) {
      return call('getLatestBlockhash', async () => {
        const r = await rpc.getLatestBlockhash({ commitment: 'confirmed', minContextSlot }).send();
        return { blockhash: String(r.value.blockhash), lastValidBlockHeight: BigInt(r.value.lastValidBlockHeight), contextSlot: BigInt(r.context.slot) };
      });
    },
    async simulate(wireBase64: string, minContextSlot: bigint) {
      return call('simulateTransaction', async () => {
        const v = (await rpc.simulateTransaction(wireBase64 as Base64EncodedWireTransaction, { encoding: 'base64', sigVerify: false, replaceRecentBlockhash: false, commitment: 'confirmed', minContextSlot }).send()).value;
        return { err: v.err };
      });
    },
    async signatureStatus(signature: string) {
      return call('getSignatureStatuses', async () => {
        const r = await rpc.getSignatureStatuses([signature as Signature], { searchTransactionHistory: true }).send();
        const v = r.value[0];
        return { seen: v ? { slot: BigInt(v.slot), err: v.err, commitment: v.confirmationStatus ?? 'processed' } : null, contextSlot: BigInt(r.context.slot) };
      });
    },
  });
}
