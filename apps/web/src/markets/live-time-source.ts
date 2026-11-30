import type {MarketsProjection} from '@flashpoint/client';
import {seqAtLeast, type MatchTimeSource, type TimeFreshness, type TimeReading, type TimeState} from './time-control';

/** Three missed 10 s `/markets` polls: past this the client itself calls the clock stale. */
export const LIVE_STALE_AFTER_MS = 30_000;
/** While stale, the shown source age is refreshed at the poll cadence instead of freezing at the moment it went stale. */
export const LIVE_STALE_AGE_REFRESH_MS = 10_000;
const U64_MAX = 18446744073709551615n;
export type LiveTimeSourceOptions = Readonly<{
  staleAfterMs?: number; now?: () => number;
  setTimer?: (callback: () => void, ms: number) => unknown; clearTimer?: (handle: unknown) => void;
}>;
/** Read-only live time from the keeper projection. `update` is fed by the app's `/markets` query; there is no seek or play. */
/** `receivedAtMs`: when the projection was fetched (the query's update time). A cached projection keeps its fetch time,
 *  so it is not treated as fresh just because a component mounted now; without it a new `cursor.seq` counts as received
 *  at the call time and a repeated one does not renew the age. */
export type LiveTimeSource = MatchTimeSource & Readonly<{update: (projection: MarketsProjection | null, receivedAtMs?: number) => void; dispose: () => void}>;

/** Whole elapsed minutes from `match.clock_ms`; seconds are dropped, never shown or extrapolated. */
export function projectionMinute(clockMs: string | null | undefined): number | null {
  if (typeof clockMs !== 'string' || !/^(0|[1-9][0-9]{0,19})$/.test(clockMs)) return null;
  const clock = BigInt(clockMs);
  if (clock > U64_MAX) return null;
  const minute = clock / 60_000n;
  return minute > 1000n ? null : Number(minute);
}

type Observed = Readonly<{minute: number | null; period: TimeReading['period']; freshness: TimeFreshness; healthy: boolean; varActive: boolean; ageMs: string | null; seq: string}>;
function observe(projection: MarketsProjection): Observed {
  const match = projection.match;
  const healthy = projection.source.healthy && projection.source.error === null && match?.healthy === true;
  return {minute: projectionMinute(match?.clock_ms), period: match?.period ?? null, freshness: projection.freshness, healthy, varActive: match?.var_active === true, ageMs: projection.source_age_ms, seq: projection.cursor.seq};
}
function stateOf(o: Observed, freshness: TimeFreshness): TimeState {
  if (o.period === null && o.minute === null) return 'off';
  if (freshness === 'stale' || !o.healthy) return 'stale';
  if (freshness === 'unknown') return 'unknown';
  if (o.period === 'half_time' || o.varActive) return 'paused';
  return o.period === 'first_half' || o.period === 'second_half' ? 'live' : 'off';
}
const EMPTY: TimeReading = Object.freeze({minute: null, period: null, freshness: 'unknown', state: 'off', ageMs: null});

/**
 * Minute and period come only from the projection. While the source is stale (projection `freshness`, an unhealthy
 * source, or no update for `staleAfterMs`) the clock stands at the minute and period shown before it went stale;
 * staleness is stated in `freshness`/`state`. Out-of-order projections (lower `cursor.seq`) are ignored.
 */
export function createLiveTimeSource(options: LiveTimeSourceOptions = {}): LiveTimeSource {
  const staleAfterMs = options.staleAfterMs ?? LIVE_STALE_AFTER_MS;
  if (!Number.isSafeInteger(staleAfterMs) || staleAfterMs <= 0) throw new RangeError('Invalid live staleness threshold');
  const now = options.now ?? Date.now;
  const setTimer = options.setTimer ?? ((callback: () => void, ms: number) => setTimeout(callback, ms));
  const clearTimer = options.clearTimer ?? ((handle: unknown) => clearTimeout(handle as ReturnType<typeof setTimeout>));
  const listeners = new Set<() => void>();
  // While stale the clock stands at the reading shown before (minute and period); `shown` tells whether a reading from an
  // observation was published, so the very first projection may be stale and still states what it saw.
  let observed: Observed | null = null, receivedAt = 0, standing: Readonly<{minute: number | null; period: TimeReading['period']}> | null = null, shown = false;
  const elapsed = () => Math.max(0, now() - receivedAt);
  // Source age now = the age the keeper stated when it served the projection + time since that fetch.
  const ageNow = (o: Observed): string | null => o.ageMs === null || !/^(0|[1-9][0-9]{0,19})$/.test(o.ageMs) ? null : String(BigInt(o.ageMs) + BigInt(Math.floor(elapsed())));
  let reading: TimeReading = EMPTY, timer: unknown = null, disposed = false;
  const emit = () => { for (const listener of [...listeners]) listener(); };
  const compute = (): TimeReading => {
    if (!observed) { standing = null; return EMPTY; }
    const freshness: TimeFreshness = elapsed() >= staleAfterMs ? 'stale' : observed.freshness;
    const state = stateOf(observed, freshness);
    // Stale: the clock stands at the minute and period shown when the source went stale, even an unknown minute; a stale
    // projection's minute or period is never adopted once a reading was shown.
    if (state === 'stale') standing ??= shown ? {minute: reading.minute, period: reading.period} : {minute: observed.minute, period: observed.period};
    else standing = null;
    return Object.freeze({minute: standing ? standing.minute : observed.minute, period: standing ? standing.period : observed.period, freshness, state, ageMs: ageNow(observed)});
  };
  const publish = () => {
    const next = compute();
    shown = observed !== null;
    if (next.minute === reading.minute && next.period === reading.period && next.freshness === reading.freshness && next.state === reading.state && next.ageMs === reading.ageMs) return;
    reading = next; emit();
  };
  const arm = () => {
    if (timer !== null) clearTimer(timer);
    if (!observed || disposed) { timer = null; return; }
    // Fire when the fetch reaches the threshold; once stale, keep the shown age current at the poll cadence.
    const wait = reading.state === 'stale' ? LIVE_STALE_AGE_REFRESH_MS : Math.max(0, staleAfterMs - elapsed());
    timer = setTimer(() => { timer = null; publish(); arm(); }, wait);
  };
  return Object.freeze({
    subscribe: (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    getReading: () => reading,
    update: (projection: MarketsProjection | null, receivedAtMs?: number) => {
      if (disposed) return;
      if (projection === null) { observed = null; publish(); arm(); return; }
      const next = observe(projection);
      if (observed && !seqAtLeast(next.seq, observed.seq)) return;
      const at = now();
      // Without a fetch time, the same snapshot again (e.g. a re-render) proves no new fetch: its age keeps running.
      if (receivedAtMs === undefined && observed && next.seq === observed.seq) { observed = next; publish(); arm(); return; }
      const fetched = receivedAtMs !== undefined && Number.isSafeInteger(receivedAtMs) && receivedAtMs > 0 && receivedAtMs <= at ? receivedAtMs : at;
      // A repeated snapshot keeps its latest proven fetch time; an older one never moves it back.
      receivedAt = observed && next.seq === observed.seq ? Math.max(receivedAt, fetched) : fetched; observed = next;
      publish(); arm();
    },
    dispose: () => { disposed = true; if (timer !== null) clearTimer(timer); timer = null; listeners.clear(); },
  });
}
