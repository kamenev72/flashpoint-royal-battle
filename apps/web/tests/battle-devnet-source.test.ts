import {describe, expect, it} from 'vitest';
import type {Address} from '@solana/kit';
import {ViewerRefusal, type DevnetRead, type DevnetReader} from '../src/battle/source/devnet-read';
import {ENDED_POLL_MS, JOINING_POLL_MS, LIVE_POLL_MS, SETTLED_POLL_MS, createDevnetSource, pollDelayMs, retryDelayMs, type DevnetSnapshot, type Timers, type Visibility} from '../src/battle/source/devnet-source';
import {BATTLE_STATE} from '../src/battle/source/types';
import {viewerState} from '../src/battle/devnet-view';
import {STALE_AFTER_MS} from '../src/battle/model/chain-clock';
import {BATTLE_ADDRESS, joining, liveOpenRound, loneSurvivor} from './battle-viewer-fixtures';

type Step = DevnetRead | ViewerRefusal;

function read(battle = liveOpenRound(), slot = 500n): DevnetRead {
  return {battleAddress: BATTLE_ADDRESS as Address, battle, vault: {amount: 3_000_000n}, clock: {unix: 1_764_500_000n, slot, observedAtMs: 10}, contextSlot: slot, fetchedAtMs: 20};
}

/** A reader that answers from a script, one step per call; the last step repeats. */
function scripted(steps: Step[]): DevnetReader & {calls: number} {
  const reader = {
    calls: 0,
    async read() {
      const step = steps[Math.min(reader.calls, steps.length - 1)]!;
      reader.calls += 1;
      if (step instanceof ViewerRefusal) throw step;
      return step;
    },
  };
  return reader;
}

function fakeTimers(): Timers & {pending(): number[]; fire(): Promise<void>} {
  let next = 0;
  const queue = new Map<number, {run: () => void; ms: number}>();
  return {
    set(run, ms) {
      next += 1;
      queue.set(next, {run, ms});
      return next;
    },
    clear(handle) {
      queue.delete(handle as number);
    },
    pending: () => [...queue.values()].map(t => t.ms),
    async fire() {
      const entries = [...queue.entries()];
      queue.clear();
      for (const [, t] of entries) t.run();
      await settle();
    },
  };
}

function fakeVisibility(hidden = false): Visibility & {set(hidden: boolean): void} {
  const listeners = new Set<() => void>();
  return {
    hidden: () => hidden,
    subscribe(on) {
      listeners.add(on);
      return () => listeners.delete(on);
    },
    set(value) {
      hidden = value;
      for (const l of listeners) l();
    },
  };
}

const settle = () => new Promise<void>(resolve => setTimeout(resolve, 0));
const rpcDown = () => new ViewerRefusal('rpc', 'getMultipleAccounts: HTTP 503');

describe('devnet source', () => {
  it('publishes a spectator snapshot with the vault and polls by battle state', async () => {
    const timers = fakeTimers();
    const source = createDevnetSource({address: BATTLE_ADDRESS as Address, reader: scripted([read()]), timers, visibility: fakeVisibility()});
    expect(source.getState()).toEqual({status: 'loading'});
    await settle();
    const state = source.getState();
    expect(state.status).toBe('ready');
    const snapshot = (state as {snapshot: DevnetSnapshot}).snapshot;
    expect(snapshot).toMatchObject({entry: null, source: 'devnet', battleAddress: BATTLE_ADDRESS, vault: {amount: 3_000_000n}});
    expect(source.vault()).toEqual({amount: 3_000_000n});
    expect(timers.pending()).toEqual([LIVE_POLL_MS]);
    source.dispose();
    expect(timers.pending()).toEqual([]);
  });

  it('keeps the last snapshot as stale through RPC failures and backs off', async () => {
    const timers = fakeTimers();
    const reader = scripted([read(), rpcDown(), rpcDown(), read(liveOpenRound(), 510n)]);
    const source = createDevnetSource({address: BATTLE_ADDRESS as Address, reader, timers, visibility: fakeVisibility()});
    await settle();
    await timers.fire();
    expect(source.getState()).toMatchObject({status: 'ready', stale: true});
    expect(timers.pending()).toEqual([2_000]);
    await timers.fire();
    expect(timers.pending()).toEqual([4_000]);
    await timers.fire();
    expect(source.getState()).toMatchObject({status: 'ready', stale: false, snapshot: {contextSlot: 510n}});
    expect(timers.pending()).toEqual([LIVE_POLL_MS]);
    source.dispose();
  });

  it('shows an RPC failure before any snapshot as an error and keeps retrying', async () => {
    const timers = fakeTimers();
    const source = createDevnetSource({address: BATTLE_ADDRESS as Address, reader: scripted([rpcDown()]), timers, visibility: fakeVisibility()});
    await settle();
    expect(source.getState()).toMatchObject({status: 'error', error: expect.stringContaining('trying again')});
    expect(timers.pending()).toEqual([2_000]);
    source.dispose();
  });

  it.each(['missing', 'owner', 'cluster', 'discriminator'] as const)('stops for good on a %s refusal', async kind => {
    const timers = fakeTimers();
    const reader = scripted([read(), new ViewerRefusal(kind, 'refused')]);
    const source = createDevnetSource({address: BATTLE_ADDRESS as Address, reader, timers, visibility: fakeVisibility()});
    await settle();
    await timers.fire();
    expect(source.getState()).toMatchObject({status: 'error', error: 'Not available: refused.', last: {source: 'devnet'}});
    expect(timers.pending()).toEqual([]);
    await source.refresh();
    expect(reader.calls).toBe(2);
    source.dispose();
  });

  it('does not poll while the tab is hidden and reads at once when it shows again', async () => {
    const timers = fakeTimers();
    const visibility = fakeVisibility();
    const reader = scripted([read()]);
    const source = createDevnetSource({address: BATTLE_ADDRESS as Address, reader, timers, visibility});
    await settle();
    visibility.set(true);
    expect(timers.pending()).toEqual([]);
    visibility.set(false);
    await settle();
    expect(reader.calls).toBe(2);
    expect(timers.pending()).toEqual([LIVE_POLL_MS]);
    source.dispose();
  });

  it('ignores a read that lands after dispose', async () => {
    const timers = fakeTimers();
    const source = createDevnetSource({address: BATTLE_ADDRESS as Address, reader: scripted([read()]), timers, visibility: fakeVisibility()});
    let notified = 0;
    source.subscribe(() => (notified += 1));
    source.dispose();
    await settle();
    expect(source.getState()).toEqual({status: 'loading'});
    expect(notified).toBe(0);
    expect(timers.pending()).toEqual([]);
  });

  it('the viewer shows a snapshot as stale only once the last good read is 10 s old', () => {
    const snapshot = {...read(), entry: null, source: 'devnet' as const, fetchedAtMs: 1_000};
    const failedOnce = {status: 'ready' as const, snapshot, stale: true};
    expect(viewerState(failedOnce, 1_000 + STALE_AFTER_MS)).toMatchObject({stale: false});
    expect(viewerState(failedOnce, 1_001 + STALE_AFTER_MS)).toBe(failedOnce);
    const fresh = {status: 'ready' as const, snapshot, stale: false};
    expect(viewerState(fresh, 1_001 + STALE_AFTER_MS)).toMatchObject({stale: true});
    expect(viewerState(fresh, 2_000)).toBe(fresh);
    const loading = {status: 'loading' as const};
    expect(viewerState(loading, 99_999)).toBe(loading);
  });

  it('polls faster while live than while joining or settled', () => {
    expect(pollDelayMs(BATTLE_STATE.live)).toBe(LIVE_POLL_MS);
    expect(pollDelayMs(BATTLE_STATE.ended)).toBe(ENDED_POLL_MS);
    expect(pollDelayMs(joining().state)).toBe(JOINING_POLL_MS);
    expect(pollDelayMs(loneSurvivor().state)).toBe(SETTLED_POLL_MS);
    expect(pollDelayMs(BATTLE_STATE.cancelled)).toBe(SETTLED_POLL_MS);
    expect([1, 2, 3, 4, 5, 9].map(retryDelayMs)).toEqual([2_000, 4_000, 8_000, 16_000, 30_000, 30_000]);
  });
});
