/** Wall-clock schedule of a journal from a given kickoff, long quiet gaps compressed (README "Schedule"). */
import { DEFAULT_SCHEDULE_PARAMS, H2_KICKOFF_S, type Journal, type ScheduleParams } from './types.js';

function checkParams(p: ScheduleParams): void {
  if (!Number.isSafeInteger(p.flat_s) || p.flat_s < 0) throw new RangeError('flat_s must be a non-negative integer');
  if (!Number.isSafeInteger(p.ratio) || p.ratio < 1) throw new RangeError('ratio must be an integer >= 1');
  // A 0 s break puts second-half answers on the half-time whistle's second, an order the program refuses.
  if (!Number.isSafeInteger(p.halftime_s) || p.halftime_s < 1) throw new RangeError('halftime_s must be an integer >= 1');
}

/** A gap up to F seconds is kept; a longer one becomes max(F, ceil(gap / r)). r = 1 keeps real time. */
export function compressGap(gap_s: number, flat_s: number, ratio: number): number {
  if (!Number.isSafeInteger(gap_s) || gap_s < 0) throw new RangeError('gap must be a non-negative integer');
  return gap_s <= flat_s ? gap_s : Math.max(flat_s, Math.ceil(gap_s / ratio));
}

/** Seconds since kickoff on the uncompressed match timeline: H2 starts `halftime_s` after the half-time whistle. */
export function matchTimeline(journal: Journal, halftime_s: number = DEFAULT_SCHEDULE_PARAMS.halftime_s): number[] {
  checkParams({ ...DEFAULT_SCHEDULE_PARAMS, halftime_s });
  const whistle = journal.events.find(e => e.kind === 'half_time');
  if (!whistle) throw new RangeError('journal without half_time');
  const h2 = whistle.clock_s + halftime_s - H2_KICKOFF_S;
  return journal.events.map(e => (e.half === 1 ? e.clock_s : e.clock_s + h2));
}

/** Seconds of every event from origin `kickoff_unix`, in seq order. FP-065's keeper executor takes plan
 * times from kickoff, so its driver passes 0 (README "Schedule"). */
export function schedule(journal: Journal, kickoff_unix: number, params: Partial<ScheduleParams> = {}): number[] {
  const p = { ...DEFAULT_SCHEDULE_PARAMS, ...params };
  checkParams(p);
  if (!Number.isSafeInteger(kickoff_unix)) throw new RangeError('kickoff must be integer unix seconds');
  const timeline = matchTimeline(journal, p.halftime_s);
  const out: number[] = [];
  timeline.forEach((m, i) => {
    const prev = out[i - 1];
    out.push(prev === undefined ? kickoff_unix : prev + compressGap(m - timeline[i - 1]!, p.flat_s, p.ratio));
  });
  return out;
}
