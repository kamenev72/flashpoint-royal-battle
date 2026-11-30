// The devnet viewer's BattleSource (FP-066 step 4): polls one Battle through the read-only devnet
// reader and publishes snapshots in the shape the screen already reads, always as a spectator (no
// wallet, no Entry). Load on the public RPC stays small: one getMultipleAccounts per poll, every
// LIVE_POLL_MS while the match is live and slower otherwise, nothing while the tab is hidden, and a
// growing pause after a failed read. A refusal of the account itself (not a Battle, not devnet)
// stops polling for good; an RPC failure keeps the last snapshot, marked stale, and retries.
import type {Address} from '@solana/kit';
import {BATTLE_STATE, type BattleSnapshot, type BattleSource, type SourceState} from './types';
import {ViewerRefusal, type DevnetRead, type DevnetReader, type VaultRead} from './devnet-read';

export const LIVE_POLL_MS = 3_000;
export const JOINING_POLL_MS = 10_000;
export const ENDED_POLL_MS = 5_000;
/** FINAL and CANCELLED change only by claims and refunds. */
export const SETTLED_POLL_MS = 30_000;
export const RETRY_BASE_MS = 2_000;
export const RETRY_MAX_MS = 30_000;

/** A devnet snapshot also carries the vault read in the same bank (for model/verify.ts). */
export type DevnetSnapshot = BattleSnapshot & Readonly<{vault: VaultRead}>;

export type Timers = Readonly<{set(run: () => void, ms: number): unknown; clear(handle: unknown): void}>;
/** Page visibility; the default reads `document`. */
export type Visibility = Readonly<{hidden(): boolean; subscribe(onChange: () => void): () => void}>;

export type DevnetSourceOptions = Readonly<{
  address: Address;
  reader: DevnetReader;
  timers?: Timers;
  visibility?: Visibility;
}>;

export type DevnetSource = BattleSource & Readonly<{
  /** The vault of the current snapshot, null before the first read. */
  vault(): VaultRead | null;
}>;

const browserTimers: Timers = {set: (run, ms) => setTimeout(run, ms), clear: handle => clearTimeout(handle as ReturnType<typeof setTimeout>)};
const documentVisibility: Visibility = {
  hidden: () => typeof document !== 'undefined' && document.hidden,
  subscribe(onChange) {
    if (typeof document === 'undefined') return () => undefined;
    document.addEventListener('visibilitychange', onChange);
    return () => document.removeEventListener('visibilitychange', onChange);
  },
};

/** Pause before the next read, by battle state. */
export function pollDelayMs(state: number): number {
  switch (state) {
    case BATTLE_STATE.live: return LIVE_POLL_MS;
    case BATTLE_STATE.ended: return ENDED_POLL_MS;
    case BATTLE_STATE.joining: return JOINING_POLL_MS;
    default: return SETTLED_POLL_MS;
  }
}

/** Pause after `failures` failed reads in a row: 2, 4, 8, 16, then 30 s. */
export function retryDelayMs(failures: number): number {
  return Math.min(RETRY_MAX_MS, RETRY_BASE_MS * 2 ** Math.max(0, failures - 1));
}

function snapshotOf(read: DevnetRead): DevnetSnapshot {
  return Object.freeze({
    battleAddress: read.battleAddress, battle: read.battle, entry: null, clock: read.clock, contextSlot: read.contextSlot,
    fetchedAtMs: read.fetchedAtMs, source: 'devnet', vault: read.vault,
  }) as DevnetSnapshot;
}

export function createDevnetSource(options: DevnetSourceOptions): DevnetSource {
  const timers = options.timers ?? browserTimers;
  const visibility = options.visibility ?? documentVisibility;
  const listeners = new Set<() => void>();
  let state: SourceState = Object.freeze({status: 'loading'});
  let last: DevnetSnapshot | null = null;
  let timer: unknown = null;
  let inFlight = false;
  let failures = 0;
  let stopped = false;
  let disposed = false;

  const emit = () => {
    for (const listener of [...listeners]) listener();
  };
  const set = (next: SourceState) => {
    state = next;
    emit();
  };
  const schedule = (ms: number) => {
    if (timer !== null) timers.clear(timer);
    timer = null;
    if (stopped || disposed || visibility.hidden()) return;
    timer = timers.set(() => {
      timer = null;
      void poll();
    }, ms);
  };

  async function poll(): Promise<void> {
    if (inFlight || stopped || disposed) return;
    inFlight = true;
    try {
      const read = await options.reader.read(options.address);
      if (disposed) return;
      failures = 0;
      last = snapshotOf(read);
      set(Object.freeze({status: 'ready', snapshot: last, stale: false}));
      schedule(pollDelayMs(read.battle.state));
    } catch (error) {
      if (disposed) return;
      const refusal = error instanceof ViewerRefusal ? error : new ViewerRefusal('rpc', 'unexpected read failure');
      if (!refusal.transient) {
        stopped = true;
        set(Object.freeze({status: 'error', error: `Not available: ${refusal.detail}.`, ...(last ? {last} : {})}));
        return;
      }
      failures += 1;
      set(last ? Object.freeze({status: 'ready', snapshot: last, stale: true}) : Object.freeze({status: 'error', error: `Solana devnet did not answer (${refusal.detail}); trying again.`}));
      schedule(retryDelayMs(failures));
    } finally {
      inFlight = false;
    }
  }

  const unsubscribeVisibility = visibility.subscribe(() => {
    if (visibility.hidden()) {
      if (timer !== null) timers.clear(timer);
      timer = null;
    } else {
      void poll();
    }
  });
  void poll();

  return Object.freeze({
    getState: () => state,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    /** The viewer never reads an Entry: there is no wallet in the browser (decision 2026-11-28 #3). */
    setPlayer: () => undefined,
    refresh: () => poll(),
    vault: () => last?.vault ?? null,
    dispose() {
      disposed = true;
      if (timer !== null) timers.clear(timer);
      timer = null;
      unsubscribeVisibility();
      listeners.clear();
    },
  });
}
