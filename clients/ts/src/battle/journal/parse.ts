/** Strict fp-battle-journal-v1 validator: every refusal is a typed error, never a partial journal. */
import {
  CLOCK_CONVENTION,
  CLOCK_KEYS,
  EVENT_BASE_KEYS,
  EVENT_EXTRA_KEYS,
  FULL_TIME_MIN_S,
  H2_KICKOFF_S,
  JOURNAL_KEYS,
  JOURNAL_SCHEMA,
  MAX_EVENTS,
  MAX_JOURNAL_BYTES,
  SOURCE_KEYS,
  type EventKind,
  type Half,
  type Journal,
  type JournalErrorCode,
  type JournalEvent,
  type JournalResult,
  type Precision,
  type Team,
} from './types.js';

class Refusal extends Error {
  constructor(readonly code: JournalErrorCode, readonly path: string, message: string) {
    super(message);
  }
}

function refuse(code: JournalErrorCode, path: string, message: string): never {
  throw new Refusal(code, path, message);
}

function failure(error: unknown): JournalResult {
  if (error instanceof Refusal) return { ok: false, error: Object.freeze({ code: error.code, path: error.path, message: error.message }) };
  throw error;
}

function exactKeys(value: unknown, keys: readonly string[], path: string): Record<string, unknown> {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) refuse('field', path, 'expected an object');
  const proto: unknown = Object.getPrototypeOf(value);
  if (proto !== Object.prototype && proto !== null) refuse('field', path, 'expected a plain object');
  const own = Reflect.ownKeys(value);
  if (own.length !== keys.length || own.some((key, i) => key !== keys[i])) refuse('keys', path, `expected exactly the keys ${keys.join(', ')} in this order`);
  const out: Record<string, unknown> = {};
  for (const key of keys) {
    const descriptor = Object.getOwnPropertyDescriptor(value, key);
    if (!descriptor || !('value' in descriptor) || !descriptor.enumerable) refuse('field', `${path}.${key}`, 'expected a plain data property');
    out[key] = descriptor.value;
  }
  return out;
}

function int(value: unknown, path: string, min: number, max: number): number {
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < min || value > max) refuse('field', path, `expected an integer in ${min}..${max}`);
  return value;
}

function oneOf<T extends string | number>(value: unknown, allowed: readonly T[], path: string): T {
  if (!allowed.includes(value as T)) refuse('field', path, `expected one of ${allowed.join(', ')}`);
  return value as T;
}

function ascii(value: unknown, path: string, pattern: RegExp): string {
  if (typeof value !== 'string' || !pattern.test(value)) refuse('field', path, `expected a string matching ${pattern.source}`);
  return value;
}

const MAX_CLOCK_S = 3 * 3600;
const JOURNAL_ID = /^(?=.{1,64}$)[a-z0-9]+(?:-[a-z0-9]+)*$/;
const SOURCE_REF = /^[\x21-\x7e]{1,256}$/;
const SHA256 = /^[0-9a-f]{64}$/;
const TEAM_NAME = /^(?=.{1,48}$)[\x21-\x7e](?:[\x20-\x7e]*[\x21-\x7e])?$/;
const LABEL = /^(0|[1-9][0-9]?|1[0-2][0-9])(?:\+([1-9][0-9]?))?$/;
const IN_PLAY: readonly EventKind[] = ['goal', 'red_card', 'var_start', 'var_end', 'penalty_awarded', 'feed_gap'];

/** Minute label rules: H1 shows 0..45 (+k only at 45), H2 45..90 (+k only at 90); the label minute ends at its clock. */
function checkLabel(label: string, half: Half, clock_s: number, precision: Precision, path: string): void {
  const match = LABEL.exec(label);
  if (!match) refuse('label', path, 'expected a minute label m or m+k');
  const m = Number(match[1]);
  const k = match[2] === undefined ? 0 : Number(match[2]);
  const [lo, hi] = half === 1 ? [0, 45] : [45, 90];
  if (m < lo || m > hi || (k > 0 && m !== hi)) refuse('label', path, `minute ${label} is not a half ${half} label`);
  const end = (m + k) * 60;
  const fits = precision === 'minute' ? clock_s === end : end === 0 ? clock_s === 0 : clock_s > end - 60 && clock_s <= end;
  if (!fits) refuse('label', path, `label ${label} does not match clock_s ${clock_s} at ${precision} precision`);
}

function event(value: unknown, path: string): JournalEvent {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) refuse('field', path, 'expected an object');
  const kind = oneOf((value as { kind?: unknown }).kind, Object.keys(EVENT_EXTRA_KEYS) as EventKind[], `${path}.kind`);
  const v = exactKeys(value, [...EVENT_BASE_KEYS, ...EVENT_EXTRA_KEYS[kind]], path);
  const base = {
    seq: int(v.seq, `${path}.seq`, 1, MAX_EVENTS),
    half: oneOf<Half>(v.half, [1, 2], `${path}.half`),
    clock_s: int(v.clock_s, `${path}.clock_s`, 0, MAX_CLOCK_S),
    label: ascii(v.label, `${path}.label`, /^[0-9+]{1,6}$/),
    kind,
  };
  switch (kind) {
    case 'goal':
    case 'red_card':
    case 'penalty_awarded':
      return { ...base, kind, team: oneOf<Team>(v.team, [1, 2], `${path}.team`) };
    case 'var_start':
      return { ...base, kind, ref: int(v.ref, `${path}.ref`, 1, MAX_EVENTS) };
    case 'var_end':
      return { ...base, kind, ref: int(v.ref, `${path}.ref`, 1, MAX_EVENTS), decision: oneOf(v.decision, ['stands', 'overturned'] as const, `${path}.decision`) };
    case 'feed_gap':
      return { ...base, kind, until_clock_s: int(v.until_clock_s, `${path}.until_clock_s`, 0, MAX_CLOCK_S) };
    default:
      return { ...base, kind };
  }
}

type Phase = 'pre' | 'h1' | 'ht' | 'h2' | 'ft';

/** Order and pairing rules over the whole event list (README "Validation"). */
function checkSequence(events: readonly JournalEvent[], precision: Precision): void {
  let phase: Phase = 'pre';
  let openCheck: number | null = null;
  let gapUntil: { half: Half; clock_s: number } | null = null;
  const reviewed = new Set<number>();
  for (const [i, e] of events.entries()) {
    const path = `events[${i}]`;
    if (e.seq !== i + 1) refuse('seq', `${path}.seq`, `expected seq ${i + 1}`);
    if (phase === 'ft') refuse('after_full_time', path, 'no event may follow full_time');
    const prev = events[i - 1];
    if (prev && (e.half < prev.half || (e.half === prev.half && e.clock_s < prev.clock_s))) refuse('order', path, '(half, clock_s) must never decrease');
    if (precision === 'minute' && e.clock_s % 60 !== 0) refuse('clock', `${path}.clock_s`, 'minute precision needs whole minutes');
    checkLabel(e.label, e.half, e.clock_s, precision, `${path}.label`);
    if (openCheck !== null && !(e.kind === 'var_end' && e.ref === openCheck)) refuse('var_pair', path, `VAR check of seq ${openCheck} is open: only its var_end may follow`);
    if (gapUntil && e.half === gapUntil.half && e.clock_s < gapUntil.clock_s) refuse('feed_gap', path, 'event inside a feed gap');
    gapUntil = null;
    if (phase === 'pre' && e.kind !== 'kickoff') refuse('boundary', path, 'the journal starts with the first-half kickoff');
    switch (e.kind) {
      case 'kickoff':
        if (phase === 'pre' && e.half === 1) {
          if (e.clock_s !== 0) refuse('clock', `${path}.clock_s`, 'first-half kickoff is at 0');
          phase = 'h1';
        } else if (phase === 'ht' && e.half === 2) {
          if (e.clock_s !== H2_KICKOFF_S) refuse('clock', `${path}.clock_s`, `second-half kickoff is at ${H2_KICKOFF_S}`);
          phase = 'h2';
        } else refuse('boundary', path, 'kickoff out of place or repeated');
        continue;
      case 'half_time':
        if (phase !== 'h1' || e.half !== 1) refuse('boundary', path, 'half_time out of place or repeated');
        if (e.clock_s < H2_KICKOFF_S) refuse('clock', `${path}.clock_s`, `half_time is at ${H2_KICKOFF_S} or later`);
        phase = 'ht';
        continue;
      case 'full_time':
        if (phase !== 'h2' || e.half !== 2) refuse('boundary', path, 'full_time out of place or repeated');
        if (e.clock_s < FULL_TIME_MIN_S) refuse('clock', `${path}.clock_s`, `full_time is at ${FULL_TIME_MIN_S} or later`);
        phase = 'ft';
        continue;
      default:
        break;
    }
    if (!IN_PLAY.includes(e.kind) || !((phase === 'h1' && e.half === 1) || (phase === 'h2' && e.half === 2))) refuse('outside_half', path, `${e.kind} outside a half`);
    if (e.kind === 'var_start') {
      const target = events[e.ref - 1];
      if (e.ref >= e.seq || !target || (target.kind !== 'goal' && target.kind !== 'red_card') || target.half !== e.half) refuse('var_pair', `${path}.ref`, 'var_start must refer to an earlier goal or red card of this half');
      if (events.slice(e.ref, i).some(x => x.kind === 'goal' || x.kind === 'red_card')) refuse('var_pair', `${path}.ref`, 'var_start must refer to the latest goal or red card');
      if (reviewed.has(e.ref)) refuse('var_pair', `${path}.ref`, 'an event is reviewed at most once');
      reviewed.add(e.ref);
      openCheck = e.ref;
    } else if (e.kind === 'var_end') {
      if (openCheck !== e.ref) refuse('var_pair', path, 'var_end without an open var_start for this ref');
      openCheck = null;
    } else if (e.kind === 'feed_gap') {
      if (e.until_clock_s <= e.clock_s) refuse('feed_gap', `${path}.until_clock_s`, 'a feed gap ends after it starts');
      gapUntil = { half: e.half, clock_s: e.until_clock_s };
    }
  }
  if (phase !== 'ft') refuse('boundary', 'events', 'the journal ends with full_time');
}

function journal(value: unknown): Journal {
  const v = exactKeys(value, JOURNAL_KEYS, '$');
  if (v.schema !== JOURNAL_SCHEMA) refuse('schema', '$.schema', `expected ${JOURNAL_SCHEMA}`);
  const journal_id = ascii(v.journal_id, '$.journal_id', JOURNAL_ID);
  const evidence = oneOf(v.evidence, ['model', 'public-reconstruction'] as const, '$.evidence');
  const s = exactKeys(v.source, SOURCE_KEYS, '$.source');
  const ref = ascii(s.ref, '$.source.ref', SOURCE_REF);
  const synthetic = evidence === 'model' && ref.startsWith('synthetic:');
  const sha256 = s.sha256 === null && synthetic ? null : ascii(s.sha256, '$.source.sha256', SHA256);
  if (!Array.isArray(v.teams) || Object.getPrototypeOf(v.teams) !== Array.prototype || v.teams.length !== 2) refuse('field', '$.teams', 'expected two team names');
  const teams = [ascii(v.teams[0], '$.teams[0]', TEAM_NAME), ascii(v.teams[1], '$.teams[1]', TEAM_NAME)] as const;
  if (teams[0] === teams[1]) refuse('field', '$.teams', 'team names must differ');
  const c = exactKeys(v.clock, CLOCK_KEYS, '$.clock');
  oneOf(c.unit, ['s'] as const, '$.clock.unit');
  const precision = oneOf(c.precision, ['minute', 'second'] as const, '$.clock.precision');
  oneOf(c.convention, [CLOCK_CONVENTION] as const, '$.clock.convention');
  if (!Array.isArray(v.events) || Object.getPrototypeOf(v.events) !== Array.prototype) refuse('field', '$.events', 'expected an array');
  if (v.events.length > MAX_EVENTS) refuse('size', '$.events', `at most ${MAX_EVENTS} events`);
  const events = Array.from(v.events, (e, i) => Object.freeze(event(e, `events[${i}]`)));
  checkSequence(events, precision);
  return Object.freeze({
    schema: JOURNAL_SCHEMA,
    journal_id,
    evidence,
    source: Object.freeze({ ref, sha256 }),
    teams: Object.freeze(teams),
    clock: Object.freeze({ unit: 's' as const, precision, convention: CLOCK_CONVENTION }),
    events: Object.freeze(events),
  });
}

/** Validate an already parsed value. The result is a frozen copy built from the checked fields. */
export function validateJournal(value: unknown): JournalResult {
  try {
    return { ok: true, journal: journal(value) };
  } catch (error) {
    return failure(error);
  }
}

/** The only accepted file form: compact JSON in canonical key order plus one trailing newline. */
export function canonicalJournalText(value: Journal): string {
  return JSON.stringify(value) + '\n';
}

/** Parse journal file text. Refuses anything whose bytes are not the canonical form of what it parses to. */
export function parseJournal(text: string): JournalResult {
  try {
    if (typeof text !== 'string') refuse('json', '$', 'expected file text');
    if (new TextEncoder().encode(text).length > MAX_JOURNAL_BYTES) refuse('size', '$', `at most ${MAX_JOURNAL_BYTES} bytes`);
    let parsed: unknown;
    try {
      parsed = JSON.parse(text);
    } catch {
      refuse('json', '$', 'not JSON');
    }
    if (JSON.stringify(parsed) + '\n' !== text) refuse('canonical', '$', 'file bytes must equal JSON.stringify(value) + "\\n"');
    return { ok: true, journal: journal(parsed) };
  } catch (error) {
    return failure(error);
  }
}

/** Hex sha256 of the file bytes: the value the driver stores as Battle.match_id. */
export async function journalSha256(text: string): Promise<string> {
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
  return Array.from(new Uint8Array(digest), b => b.toString(16).padStart(2, '0')).join('');
}
