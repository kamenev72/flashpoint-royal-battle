// Chain time for countdowns and pick gating. The program compares the Clock sysvar with
// window_end (logic.rs:200 refuses now >= window_end), so the screen never uses the wall clock
// alone: it extrapolates the last observed Clock value.
import type {ChainClock} from '../source/types';

/** Picks are disabled this many seconds before window_end, to leave room to sign, send and land (Q3 default). */
export const PICK_GUARD_S = 3;
/** A source with no successful read for this long is STALE and picks are disabled. */
export const STALE_AFTER_MS = 10_000;

function secondsToMs(value: bigint): number {
  const ms = Number(value) * 1000;
  if (!Number.isFinite(ms)) throw new RangeError('time out of range');
  return ms;
}

/**
 * A Clock read: the value refers to the midpoint of the request, so half the round trip is
 * taken off the response time.
 */
export function observeClock(unix: bigint, slot: bigint, sentAtMs: number, receivedAtMs: number): ChainClock {
  if (!(receivedAtMs >= sentAtMs)) throw new RangeError('response before request');
  return Object.freeze({unix, slot, observedAtMs: sentAtMs + (receivedAtMs - sentAtMs) / 2});
}

/** Chain time minus local wall time at the observation (rate 1). */
export function chainOffsetMs(clock: ChainClock): number {
  return secondsToMs(clock.unix) - clock.observedAtMs;
}

/** Chain time in ms at local wall time `nowMs`. */
export function chainNowMs(clock: ChainClock, nowMs: number): number {
  const rate = clock.rate ?? 1;
  if (!(rate > 0) || !Number.isFinite(rate)) throw new RangeError('clock rate must be positive');
  return secondsToMs(clock.unix) + (nowMs - clock.observedAtMs) * rate;
}

/** Whole chain seconds, as the program's Clock reads them. */
export function chainNowS(clock: ChainClock, nowMs: number): number {
  return Math.floor(chainNowMs(clock, nowMs) / 1000);
}

/** Time left until `deadline` (unix seconds); never negative. */
export function remainingMs(deadline: bigint, nowChainMs: number): number {
  return Math.max(0, secondsToMs(deadline) - nowChainMs);
}

/** A pick may still land: more than the guard is left before window_end. */
export function pickable(windowEnd: bigint, nowChainMs: number, guardS: number = PICK_GUARD_S): boolean {
  if (!Number.isFinite(guardS) || guardS < 0) throw new RangeError('guard must be a non-negative number of seconds');
  return remainingMs(windowEnd, nowChainMs) > guardS * 1000;
}

export function isStale(lastSuccessMs: number, nowMs: number, staleAfterMs: number = STALE_AFTER_MS): boolean {
  return nowMs - lastSuccessMs > staleAfterMs;
}

/** mm:ss, whole seconds rounded up so 0:00 shows only at the deadline; never negative. */
export function formatCountdown(ms: number): string {
  const total = Math.ceil(Math.max(0, ms) / 1000);
  const minutes = Math.floor(total / 60);
  return `${String(minutes).padStart(2, '0')}:${String(total % 60).padStart(2, '0')}`;
}

/** Wall ms until the next whole chain second, for a one-shot setTimeout (no setInterval). */
export function msToNextSecond(clock: ChainClock, nowMs: number): number {
  const now = chainNowMs(clock, nowMs);
  const chainMs = 1000 - (((now % 1000) + 1000) % 1000);
  return Math.max(1, Math.ceil(chainMs / (clock.rate ?? 1)));
}
