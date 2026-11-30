import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync } from 'node:fs';
import {
  CLOCK_CONVENTION,
  DEFAULT_BIRTH_PARAMS,
  birthsFile,
  birthsFileText,
  compressGap,
  deriveBirths,
  matchTimeline,
  outcomeLabels,
  parseJournal,
  schedule,
  validateJournal,
  type BirthParams,
  type BirthsResult,
  type DriverAction,
  type Journal,
} from '../src/battle/journal/index.js';

// Tests run from dist/tests; the journal files stay in the source tree.
const dir = new URL('../../src/battle/journal/', import.meta.url);
const read = (path: string) => readFileSync(new URL(path, dir), 'utf8');
const sha = (text: string | Buffer) => createHash('sha256').update(text).digest('hex');
const list = (folder: string, births: boolean) =>
  readdirSync(new URL(folder + '/', dir)).filter(n => n.endsWith('.json') && n.endsWith('.births.json') === births).map(n => `${folder}/${n}`);
const journalPaths = [...list('journals', false), ...list('vectors', false)];
const birthsPaths = [...list('journals', true), ...list('vectors', true)];
function load(path: string): Journal {
  const r = parseJournal(read(path));
  assert.ok(r.ok, `${path}: ${r.ok ? '' : JSON.stringify(r.error)}`);
  return r.journal;
}

/** [k, kind, team, outcomes, crosses_half, cause_seq, answer_seq, winner, void]; void: '' | 'fw' first window | 'po' premise overturned. */
type Row = [number, number, number, number, 0 | 1, number, number, number, '' | 'fw' | 'po'];
const rows = (r: BirthsResult): Row[] =>
  r.births.map(b => [b.k, b.kind, b.team, b.outcomes, b.crosses_half ? 1 : 0, b.cause_seq, b.answer_seq, b.winner, b.void_hint === null ? '' : b.void_hint === 'first_window' ? 'fw' : 'po']);
const births = (j: Journal, params: Partial<BirthParams> = {}, ratio = 10) => deriveBirths(j, schedule(j, 0, { ratio }), params);

/**
 * Independent model of the program's refusals (programs/battle/src/logic.rs) applied to a driver
 * plan, plus two driver rules. A batch (one transaction) is adjacent resolves in ascending k with
 * one `at`, `event_at` and `answer_half`; across batches the program's canonical order holds. Set В
 * (FP-065 section 3, "Порядок применения"): every answer known by event c applies before the rounds
 * born by c open. A goal under VAR review from the start is known at its var_end.
 */
function checkPlan(j: Journal, at: readonly number[], r: BirthsResult, p: BirthParams): number {
  const open = new Map<number, { open_at: number; window_end: number; outcomes: number; crosses: boolean }>();
  let phase = 1, lastEvent = -Infinity, lastRoundPlusOne = 0, clock = -Infinity, opened = 0, peak = 0, ended = false;
  let prev: DriverAction | null = null, lastBatch = -1;
  const resolved = new Set<number>();
  const knownAt = (seq: number): number => {
    const e = j.events[seq - 1]!, next = j.events[seq];
    const reviewed = e.kind === 'goal' && next?.kind === 'var_start' && next.ref === seq && next.half === e.half && next.clock_s === e.clock_s;
    return reviewed ? j.events.findIndex(x => x.kind === 'var_end' && x.ref === seq) + 1 : seq;
  };
  for (const a of r.plan) {
    assert.ok(a.at >= clock && !ended, 'driver time never goes back; nothing after end_match');
    clock = a.at;
    switch (a.op) {
      case 'open_round':
        assert.equal(a.k, opened++, 'k is assigned in open order');
        assert.ok(Number.isInteger(a.cause_seq) && a.cause_seq >= 1 && a.cause_seq <= 0xffff, 'cause_seq is a journal seq (u16)');
        assert.equal(a.cause_seq, r.births[a.k]!.cause_seq, 'open_round posts the birth cause_seq');
        assert.ok(open.size < p.max_open && a.k < p.max_rounds, 'TooManyOpenRounds / TooManyRounds');
        for (const b of r.births) {
          if (b.k < a.k && knownAt(b.answer_seq) <= a.cause_seq) assert.ok(resolved.has(b.k), `set В: k${b.k} (answer seq ${b.answer_seq}) applies before k${a.k} (cause seq ${a.cause_seq}) opens`);
        }
        assert.equal(a.outcomes, a.kind === 0 ? 3 : 2);
        assert.equal(a.crosses_half, a.kind === 2);
        open.set(a.k, { open_at: a.at, window_end: a.at + p.window_s, outcomes: a.outcomes, crosses: a.crosses_half });
        peak = Math.max(peak, open.size);
        break;
      case 'close_window': {
        const o = open.get(a.k);
        assert.ok(o && a.at < o.window_end, 'close_window needs an open round with an open window');
        o.window_end = a.at;
        break;
      }
      case 'resolve_round': {
        const o = open.get(a.k);
        assert.ok(o, 'RoundNotOpen');
        assert.equal(a.answer_half, phase, 'WrongHalf');
        assert.ok(a.event_at <= a.at, 'EventTimeOutOfOrder (event time in the future)');
        // engine::in_canonical_order: (event_ts, k + 1) > (last_event_ts, last_round_plus_one).
        assert.ok(a.event_at > lastEvent || (a.event_at === lastEvent && a.k + 1 > lastRoundPlusOne), 'EventTimeOutOfOrder (canonical order)');
        assert.ok(a.at >= o.window_end, 'WindowOpen');
        assert.ok(a.winner <= o.outcomes, 'InvalidOutcome');
        const b = r.births[a.k]!;
        const programVoid = a.winner === 0 || a.event_at < o.open_at + p.window_s + p.delta_s;
        assert.equal(b.void_hint !== null, programVoid, `void hint of k${a.k}`);
        assert.deepEqual([b.winner, b.open_at, b.answer_at, b.applied_at], [a.winner, o.open_at, a.event_at, a.at]);
        assert.ok(b.open_at - at[b.cause_seq - 1]! <= p.late_s, 'no round opens later than late_s after its cause');
        assert.equal(at[b.answer_seq - 1], a.event_at, 'event_ts is the answering event time');
        lastEvent = a.event_at;
        lastRoundPlusOne = a.k + 1;
        open.delete(a.k);
        resolved.add(a.k);
        if (a.batch === lastBatch) {
          assert.ok(prev?.op === 'resolve_round' && prev.batch === a.batch, 'a batch is adjacent in the plan');
          assert.deepEqual([prev.at, prev.event_at, prev.answer_half], [a.at, a.event_at, a.answer_half], 'one batch, one transaction');
          assert.ok(prev.k < a.k, 'a batch is in ascending k');
        } else {
          assert.equal(a.batch, lastBatch + 1, 'batches are numbered in plan order');
        }
        lastBatch = a.batch;
        break;
      }
      case 'halftime':
        assert.equal(phase, 1);
        assert.ok([...open.values()].every(o => o.crosses), 'FirstHalfRoundOpen');
        phase = 2;
        break;
      case 'end_match':
        assert.ok(phase === 2 && open.size === 0, 'RoundsStillOpen');
        ended = true;
        break;
    }
    prev = a;
  }
  assert.ok(ended && open.size === 0 && r.births.length === opened);
  assert.equal(j.events.length, at.length);
  return peak;
}

test('battle_journal_golden_births_files_match_the_reducer', () => {
  assert.ok(birthsPaths.includes('journals/fp039.births.json') && birthsPaths.includes('journals/eng-arg.births.json'));
  for (const path of birthsPaths) {
    const text = read(path);
    const file = JSON.parse(text);
    const journalPath = path.replace(/\/([a-z0-9-]+)\..*$/, '/$1.json');
    const journalText = read(journalPath);
    assert.equal(file.schema, 'fp-battle-births-v1');
    assert.equal(file.journal_sha256, sha(journalText), path);
    const recomputed = birthsFileText(birthsFile(load(journalPath), sha(journalText), file.params));
    assert.equal(recomputed, text, path);
  }
  // Every journal has its default golden file.
  for (const path of journalPaths) assert.ok(birthsPaths.includes(path.replace(/\.json$/, '.births.json')), path);
});

test('battle_journal_fp039_births_match_the_hand_derivation', () => {
  const j = load('journals/fp039.json');
  const r = births(j);
  assert.deepEqual(rows(r), [
    [0, 0, 0, 3, 0, 1, 2, 1, ''], // 0' next goal -> England at 12'
    [1, 0, 0, 3, 0, 2, 3, 2, ''], // 12' next goal -> Argentina at 38'
    [2, 1, 2, 2, 0, 2, 3, 1, ''], // 12' Argentina equaliser -> yes at 38'
    [3, 0, 0, 3, 0, 3, 4, 3, ''], // 38' next goal -> nobody at the half-time whistle
    [4, 0, 0, 3, 0, 5, 6, 2, ''], // 46' next goal (1-1, no 46' equaliser) -> Argentina at 68'
    [5, 0, 0, 3, 0, 6, 7, 1, ''], // 68' next goal -> England at 88', applied after the VAR check
    [6, 1, 1, 2, 0, 6, 7, 1, ''], // 68' England equaliser -> yes at 88'
    [7, 0, 0, 3, 0, 9, 10, 3, 'fw'], // born at the 89' VAR confirmation, answered at 90': void
  ]);
  assert.deepEqual(r.skipped, []);
  const k5 = r.births[5]!, k7 = r.births[7]!;
  const at = schedule(j, 0);
  // The 88' goal under review answers at its own time but is applied only after the check ends.
  assert.ok(k5.answer_at === at[6] && k5.applied_at >= at[8]!);
  assert.ok(k7.answer_at - k7.open_at < DEFAULT_BIRTH_PARAMS.window_s + DEFAULT_BIRTH_PARAMS.delta_s);
});

test('battle_journal_eng_arg_births_mirror_the_program_host_test', () => {
  const j = load('journals/eng-arg.json');
  const r = births(j);
  assert.deepEqual(rows(r), [
    [0, 0, 0, 3, 0, 1, 2, 3, ''],
    [1, 0, 0, 3, 0, 3, 4, 1, ''],
    [2, 0, 0, 3, 0, 4, 5, 2, ''],
    [3, 1, 2, 2, 0, 4, 5, 1, ''],
    [4, 0, 0, 3, 0, 5, 6, 2, ''],
    [5, 0, 0, 3, 0, 6, 7, 3, ''],
    [6, 1, 1, 2, 0, 6, 7, 2, ''],
  ]);
  // programs/battle/src/logic/tests.rs three_second_half_goals_replay opens, in order, (kind, team, outcomes)
  // and resolves with these winners; one round in the first half.
  assert.deepEqual(r.births.map(b => [b.kind, b.team, b.outcomes, b.winner]), [
    [0, 0, 3, 3], [0, 0, 3, 1], [0, 0, 3, 2], [1, 2, 2, 1], [0, 0, 3, 2], [0, 0, 3, 3], [1, 1, 2, 2],
  ]);
  assert.equal(r.births.filter(b => j.events[b.answer_seq - 1]!.half === 1).length, 1);
});

test('battle_journal_eng_arg_facts_match_the_approved_manifest', () => {
  const j = load('journals/eng-arg.json');
  const bytes = readFileSync(new URL('../../../../' + j.source.ref, import.meta.url));
  assert.equal(sha(bytes), j.source.sha256);
  const m = JSON.parse(bytes.toString('utf8'));
  assert.deepEqual(j.teams, m.sides);
  assert.equal(j.evidence, 'public-reconstruction');
  const goals = j.events.filter(e => e.kind === 'goal');
  assert.deepEqual(goals.map(g => [g.label, g.kind === 'goal' ? g.team : 0]), m.facts.goals.map((g: { minute: string; side: number }) => [g.minute, g.side]));
  const rowAt = (kind: string) => m.rows.find((r: { action: { kind: string } }) => r.action.kind === kind).clock_ms / 1000;
  assert.equal(j.events.find(e => e.kind === 'half_time')!.clock_s, rowAt('half_time_finalised'));
  assert.equal(j.events.find(e => e.kind === 'full_time')!.clock_s, rowAt('game_finalised'));
  const goalRows = m.rows.filter((r: { action: { kind: string } }) => r.action.kind === 'goal');
  assert.deepEqual(goals.map(g => g.clock_s), goalRows.map((r: { clock_ms: number }) => r.clock_ms / 1000));
});

test('battle_journal_synthetic_vectors_match_the_hand_derivation', () => {
  const expected: Record<string, Row[]> = {
    // Away carded at 30': a round for Home (more players) crosses half time and is answered by Home's goal at 65'.
    'red-card-crosses-half': [[0, 0, 0, 3, 0, 1, 3, 3, ''], [1, 2, 1, 2, 1, 2, 5, 1, ''], [2, 0, 0, 3, 0, 4, 5, 1, ''], [3, 0, 0, 3, 0, 5, 6, 3, ''], [4, 1, 2, 2, 0, 5, 6, 2, '']],
    // 1-0 at half time: a 46' equaliser for Away takes Away's second-half slot, so 2-1 at 80' births none.
    'equaliser-46': [[0, 0, 0, 3, 0, 1, 2, 1, ''], [1, 0, 0, 3, 0, 2, 3, 3, ''], [2, 1, 2, 2, 0, 2, 3, 2, ''], [3, 0, 0, 3, 0, 4, 5, 2, ''], [4, 1, 2, 2, 0, 4, 5, 1, ''], [5, 0, 0, 3, 0, 5, 6, 1, ''], [6, 0, 0, 3, 0, 6, 7, 3, '']],
    // Away falls behind at 10' and again at 30': the second equaliser of the half is not born; the 46' one is.
    'equaliser-once-per-half': [[0, 0, 0, 3, 0, 1, 2, 1, ''], [1, 0, 0, 3, 0, 2, 3, 2, ''], [2, 1, 2, 2, 0, 2, 3, 1, ''], [3, 0, 0, 3, 0, 3, 4, 1, ''], [4, 0, 0, 3, 0, 4, 5, 3, ''], [5, 0, 0, 3, 0, 6, 7, 3, ''], [6, 1, 2, 2, 0, 6, 7, 2, '']],
    // A goal overturned after it took effect voids its equaliser (next goal continues); one overturned under review from the start never counts.
    'var-overturn': [[0, 0, 0, 3, 0, 1, 2, 1, ''], [1, 0, 0, 3, 0, 2, 5, 2, ''], [2, 1, 2, 2, 0, 2, 4, 0, 'po'], [3, 0, 0, 3, 0, 5, 9, 3, ''], [4, 1, 1, 2, 0, 5, 9, 2, ''], [5, 0, 0, 3, 0, 10, 11, 3, ''], [6, 1, 1, 2, 0, 10, 11, 2, '']],
    // Goals at 10:00, 10:30, 10:50: answers inside the first window are void, and the third goal's births are more than 60 s late.
    'two-goals-in-window': [[0, 0, 0, 3, 0, 1, 2, 1, ''], [1, 0, 0, 3, 0, 2, 3, 2, 'fw'], [2, 1, 2, 2, 0, 2, 3, 1, 'fw'], [3, 0, 0, 3, 0, 3, 4, 1, 'fw'], [4, 0, 0, 3, 0, 6, 7, 3, ''], [5, 1, 2, 2, 0, 6, 7, 2, '']],
    // Next goal + equaliser + two red rounds (one per team) open at once: the set В maximum.
    'four-open': [[0, 0, 0, 3, 0, 1, 2, 1, ''], [1, 0, 0, 3, 0, 2, 8, 3, ''], [2, 1, 2, 2, 0, 2, 8, 2, ''], [3, 2, 2, 2, 1, 3, 10, 1, ''], [4, 2, 1, 2, 1, 7, 11, 2, ''], [5, 0, 0, 3, 0, 9, 10, 2, ''], [6, 1, 2, 2, 0, 9, 10, 1, ''], [7, 0, 0, 3, 0, 10, 11, 3, '']],
  };
  assert.deepEqual(list('vectors', false).map(p => p.slice(8, -5)).sort(), Object.keys(expected).sort());
  for (const [id, want] of Object.entries(expected)) assert.deepEqual(rows(births(load(`vectors/${id}.json`))), want, id);
  assert.deepEqual(births(load('vectors/two-goals-in-window.json')).skipped, [{ kind: 0, team: 0, cause_seq: 4, reason: 'late' }]);
  // With a later lateness limit the same birth opens (and is void: its answer came first).
  assert.deepEqual(births(load('vectors/two-goals-in-window.json'), { late_s: 70 }).skipped, []);
  for (const id of Object.keys(expected).filter(id => id !== 'two-goals-in-window')) assert.deepEqual(births(load(`vectors/${id}.json`)).skipped, [], id);
  // At most 4 rounds can be open under set В, so MAX_OPEN = 4 never skips; a lower limit shows the skip path.
  const capped = births(load('vectors/four-open.json'), { max_open: 3 });
  assert.deepEqual(capped.skipped, [{ kind: 2, team: 1, cause_seq: 7, reason: 'max_open' }]);
  assert.deepEqual(rows(capped).slice(4), [[4, 0, 0, 3, 0, 9, 10, 2, ''], [5, 1, 2, 2, 0, 9, 10, 1, ''], [6, 0, 0, 3, 0, 10, 11, 3, '']]);
  assert.deepEqual(births(load('journals/fp039.json'), { max_rounds: 5 }).skipped.map(s => [s.cause_seq, s.reason]), [[6, 'max_rounds'], [6, 'max_rounds'], [9, 'max_rounds']]);
});

test('battle_journal_red_card_overturn_voids_its_round', () => {
  const ev = (seq: number, half: 1 | 2, clock_s: number, label: string, kind: string, extra = {}) => ({ seq, half, clock_s, label, kind, ...extra });
  const r = validateJournal({
    schema: 'fp-battle-journal-v1', journal_id: 'red-overturn', evidence: 'model', source: { ref: 'synthetic:red-overturn', sha256: null }, teams: ['Home', 'Away'],
    clock: { unit: 's', precision: 'second', convention: CLOCK_CONVENTION },
    events: [ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 600, '10', 'red_card', { team: 2 }), ev(3, 1, 630, '11', 'var_start', { ref: 2 }), ev(4, 1, 690, '12', 'var_end', { ref: 2, decision: 'overturned' }),
      ev(5, 1, 2700, '45', 'half_time'), ev(6, 2, 2700, '45', 'kickoff'), ev(7, 2, 5400, '90', 'full_time')],
  });
  assert.ok(r.ok);
  const b = births(r.journal);
  assert.deepEqual(rows(b), [[0, 0, 0, 3, 0, 1, 5, 3, ''], [1, 2, 1, 2, 1, 2, 4, 0, 'po'], [2, 0, 0, 3, 0, 6, 7, 3, '']]);
  // The check closed the open window early (picks stop during VAR).
  assert.deepEqual(b.plan.filter(a => a.op === 'close_window').map(a => a.k), [1]);
});

test('battle_journal_driver_plans_satisfy_program_rules', () => {
  for (const path of journalPaths) {
    const j = load(path);
    for (const ratio of [1, 10]) {
      for (const params of [{}, { max_open: 3 }, { window_s: 15 }]) {
        const p = { ...DEFAULT_BIRTH_PARAMS, ...params };
        const at = schedule(j, 1_800_000_000, { ratio });
        const r = deriveBirths(j, at, p);
        assert.ok(checkPlan(j, at, r, p) <= p.max_open);
      }
    }
  }
  const j = load('vectors/four-open.json');
  const at = schedule(j, 0);
  assert.equal(checkPlan(j, at, deriveBirths(j, at), DEFAULT_BIRTH_PARAMS), 4);
});

const ev = (seq: number, half: 1 | 2, clock_s: number, label: string, kind: string, extra = {}) => ({ seq, half, clock_s, label, kind, ...extra });
function syntheticJournal(id: string, precision: 'minute' | 'second', events: object[]): Journal {
  const v = validateJournal({
    schema: 'fp-battle-journal-v1', journal_id: id, evidence: 'model', source: { ref: `synthetic:${id}`, sha256: null }, teams: ['Home', 'Away'],
    clock: { unit: 's', precision, convention: CLOCK_CONVENTION }, events,
  });
  assert.ok(v.ok, v.ok ? '' : JSON.stringify(v.error));
  return v.journal;
}
const minuteJournal = (id: string, events: object[]): Journal => syntheticJournal(id, 'minute', events);
/** Every param set the driver tests use, at real time and compressed: the plan must pass checkPlan. */
function checkAllParams(j: Journal): void {
  for (const ratio of [1, 10]) {
    for (const params of [{}, { max_open: 3 }, { window_s: 15 }]) {
      const p = { ...DEFAULT_BIRTH_PARAMS, ...params };
      const t = schedule(j, 1_800_000_000, { ratio });
      checkPlan(j, t, deriveBirths(j, t, p), p);
    }
  }
}
const resolves = (r: BirthsResult) => r.plan.flatMap(a => (a.op === 'resolve_round' ? [[a.batch, a.k, a.event_at, a.at] as const] : []));
const opens = (r: BirthsResult) => r.plan.flatMap(a => (a.op === 'open_round' ? [[a.k, a.at]] : []));

test('battle_journal_same_second_events_keep_canonical_order_and_answers_before_births', () => {
  // Minute precision puts distinct events on one clock second. The program applies rounds by
  // (event time, k), strictly increasing, and set В applies an event's answers before the rounds it
  // births open. So each event's answers go out at once, and only an older round that a later event
  // at the same second answers joins that batch, before the births open.
  // Two Home goals at 60': k1 is applied at 450 before k2 and k3 open, then k2 at the same event time
  // with a higher k, so a player knocked out by k1 never picks in k2 or k3.
  const two = minuteJournal('two-goals-in-one-minute', [
    ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 2700, '45', 'half_time'), ev(3, 2, 2700, '45', 'kickoff'),
    ev(4, 2, 3600, '60', 'goal', { team: 1 }), ev(5, 2, 3600, '60', 'goal', { team: 1 }), ev(6, 2, 5400, '90', 'full_time')]);
  const g = births(two);
  assert.deepEqual(rows(g), [[0, 0, 0, 3, 0, 1, 2, 3, ''], [1, 0, 0, 3, 0, 3, 4, 1, ''], [2, 0, 0, 3, 0, 4, 5, 1, 'fw'], [3, 1, 2, 2, 0, 4, 6, 2, ''], [4, 0, 0, 3, 0, 5, 6, 3, '']]);
  assert.deepEqual(resolves(g), [[0, 0, 270, 270], [1, 1, 450, 450], [2, 2, 450, 510], [3, 3, 630, 630], [3, 4, 630, 630]]);
  assert.deepEqual(opens(g), [[0, 0], [1, 360], [2, 450], [3, 450], [4, 510]]);
  assert.deepEqual(g.skipped, []);

  // Home leads 2-0 with Away's equaliser (k2) open, scores at 45' (k3) and the whistle is at 45' (k2, k4).
  // k2 < k3, so the whistle's "no" for k2 joins the goal's batch; k4, born by the goal, opens after it.
  const half = minuteJournal('goal-at-the-half-time-whistle', [
    ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 600, '10', 'goal', { team: 1 }), ev(3, 1, 1200, '20', 'goal', { team: 1 }), ev(4, 1, 2700, '45', 'goal', { team: 1 }),
    ev(5, 1, 2700, '45', 'half_time'), ev(6, 2, 2700, '45', 'kickoff'), ev(7, 2, 5400, '90', 'full_time')]);
  const h = births(half);
  assert.deepEqual(rows(h), [[0, 0, 0, 3, 0, 1, 2, 1, ''], [1, 0, 0, 3, 0, 2, 3, 1, ''], [2, 1, 2, 2, 0, 2, 5, 2, ''], [3, 0, 0, 3, 0, 3, 4, 1, ''], [4, 0, 0, 3, 0, 4, 5, 3, 'fw'], [5, 0, 0, 3, 0, 6, 7, 3, ''], [6, 1, 2, 2, 0, 6, 7, 2, '']]);
  assert.deepEqual(resolves(h), [[0, 0, 90, 90], [1, 1, 180, 180], [2, 2, 330, 330], [2, 3, 330, 330], [3, 4, 330, 390], [4, 5, 690, 690], [4, 6, 690, 690]]);
  const pos = (op: DriverAction['op'], k: number) => h.plan.findIndex(a => a.op === op && 'k' in a && a.k === k);
  assert.ok(pos('resolve_round', 2) < pos('resolve_round', 3) && pos('resolve_round', 3) < pos('open_round', 4));

  // Home is carded at 10' (Away's red round k1 crosses half time); Home scores at 90' (k4) with the whistle
  // at 90' (k1, k5, k6). Only k1 < k4 joins the goal's batch; k5 and k6 follow at the whistle.
  const full = minuteJournal('goal-at-the-full-time-whistle', [
    ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 600, '10', 'red_card', { team: 1 }), ev(3, 1, 1200, '20', 'goal', { team: 1 }), ev(4, 1, 2700, '45', 'half_time'),
    ev(5, 2, 2700, '45', 'kickoff'), ev(6, 2, 5400, '90', 'goal', { team: 1 }), ev(7, 2, 5400, '90', 'full_time')]);
  const f = births(full);
  assert.deepEqual(rows(f).map(row => [row[0], row[6], row[7], row[8]]), [[0, 3, 1, ''], [1, 7, 2, ''], [2, 4, 3, ''], [3, 4, 2, ''], [4, 6, 1, ''], [5, 7, 2, ''], [6, 7, 3, 'fw']]);
  assert.deepEqual(resolves(f).filter(x => x[0] >= 2), [[2, 1, 690, 690], [2, 4, 690, 690], [3, 5, 690, 750], [3, 6, 690, 750]]);

  for (const j of [two, half, full]) checkAllParams(j);
});

test('battle_journal_same_second_goal_under_var_review_is_awaited_before_older_answers', () => {
  // Home carded at 10' (Away's red round k1); Home 1-0 at 30' (k2 next goal, k3 Away equaliser); at 40'
  // Home scores (answers k2) and Away scores under VAR review from the start. If Away's goal stands it
  // answers k1 "yes" at 40', and k1 < k2 must apply first, so the driver waits for the decision before
  // it applies k2 and opens the 40' births.
  const var40 = (end: number, label: string, decision: string) => minuteJournal(`var-at-40-${label}-${decision}`, [
    ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 600, '10', 'red_card', { team: 1 }), ev(3, 1, 1800, '30', 'goal', { team: 1 }),
    ev(4, 1, 2400, '40', 'goal', { team: 1 }), ev(5, 1, 2400, '40', 'goal', { team: 2 }), ev(6, 1, 2400, '40', 'var_start', { ref: 5 }),
    ev(7, 1, end, label, 'var_end', { ref: 5, decision }), ev(8, 1, 2700, '45', 'half_time'), ev(9, 2, 2700, '45', 'kickoff'), ev(10, 2, 5400, '90', 'full_time')]);
  // The decision at 42' comes 90 s later on the schedule: k1 and k2 apply then, and the 40' next goal is
  // more than 60 s late, so it is skipped; the confirmation births the next goal (cause 7).
  const late = births(var40(2520, '42', 'stands'));
  assert.deepEqual(rows(late).slice(0, 5), [[0, 0, 0, 3, 0, 1, 3, 1, ''], [1, 2, 2, 2, 1, 2, 5, 1, ''], [2, 0, 0, 3, 0, 3, 4, 1, ''], [3, 1, 2, 2, 0, 3, 8, 2, ''], [4, 0, 0, 3, 0, 7, 8, 3, '']]);
  assert.deepEqual(late.skipped, [{ kind: 0, team: 0, cause_seq: 4, reason: 'late' }]);
  assert.deepEqual(resolves(late).slice(1, 3), [[1, 1, 300, 390], [1, 2, 300, 390]]);
  // Overturned at 42': the driver still had to wait to know it; k1 stays open until full time.
  const over = births(var40(2520, '42', 'overturned'));
  assert.deepEqual(rows(over).slice(1, 3), [[1, 2, 2, 2, 1, 2, 10, 2, ''], [2, 0, 0, 3, 0, 3, 4, 1, '']]);
  assert.deepEqual(resolves(over)[1], [1, 2, 300, 390]);
  assert.deepEqual(over.skipped, [{ kind: 0, team: 0, cause_seq: 4, reason: 'late' }]);
  // Decided within the same minute: no wait, the 40' next goal opens after k1 and k2 apply.
  const quick = births(var40(2400, '40', 'stands'));
  assert.deepEqual(resolves(quick).slice(1, 3), [[1, 1, 300, 300], [1, 2, 300, 300]]);
  assert.deepEqual(opens(quick)[4], [4, 300]);
  assert.deepEqual(quick.skipped, []);
  for (const j of [var40(2520, '42', 'stands'), var40(2520, '42', 'overturned'), var40(2400, '40', 'stands'), var40(2400, '40', 'overturned')]) checkAllParams(j);
});

/** Seeded PRNG (mulberry32) for the random journal tests. */
function prng(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let x = Math.imul(state ^ (state >>> 15), 1 | state);
    x = (x + Math.imul(x ^ (x >>> 7), 61 | x)) ^ x;
    return ((x ^ (x >>> 14)) >>> 0) / 2 ** 32;
  };
}

/**
 * A random journal at minute precision with events crowded into `hot` random minutes per half plus
 * the whistle's minute, VAR checks from the start and later, goals (share `goals` of incidents before
 * the card share), cards, penalties and both whistles.
 */
function randomMinuteJournal(rand: () => number, id: string, { hot = 3, goals = 0.5 } = {}): Journal {
  const pick = <T,>(xs: readonly T[]): T => xs[Math.floor(rand() * xs.length)]!;
  const events: object[] = [];
  const push = (half: 1 | 2, minute: number, kind: string, extra = {}) => events.push(ev(events.length + 1, half, minute * 60, String(minute), kind, extra));
  push(1, 0, 'kickoff');
  for (const half of [1, 2] as const) {
    if (half === 2) push(2, 45, 'kickoff');
    const [lo, hi] = half === 1 ? [1, 45] : [46, 90];
    const hotMinutes = Array.from({ length: hot }, () => lo + Math.floor(rand() * (hi - lo + 1))).concat(hi);
    const minutes = Array.from({ length: Math.floor(rand() * 9) }, () => pick(hotMinutes)).sort((a, b) => a - b);
    let floor = lo, incident = 0, reviewed = true;
    for (const m0 of minutes) {
      const m = Math.max(m0, floor);
      const roll = rand();
      if (roll < 0.6 || (roll < 0.75 && incident === 0)) {
        push(half, m, roll < goals ? 'goal' : 'red_card', { team: pick([1, 2]) });
        incident = events.length;
        reviewed = false;
        if (rand() < 0.3) {
          const end = Math.min(hi, m + pick([0, 0, 1, 2]));
          push(half, m, 'var_start', { ref: incident });
          push(half, end, 'var_end', { ref: incident, decision: pick(['stands', 'overturned']) });
          reviewed = true;
          floor = end;
        }
      } else if (roll < 0.85 && !reviewed) {
        const end = Math.min(hi, m + pick([0, 1]));
        push(half, m, 'var_start', { ref: incident });
        push(half, end, 'var_end', { ref: incident, decision: pick(['stands', 'overturned']) });
        reviewed = true;
        floor = end;
      } else {
        push(half, m, 'penalty_awarded', { team: pick([1, 2]) });
      }
    }
    push(half, hi, half === 1 ? 'half_time' : 'full_time');
  }
  return minuteJournal(id, events);
}

/**
 * Births without their timing (void hints, open and answer times) and skips, with lateness off
 * (`late_s` 1e9). Set В decides births in feed order, so these must not depend on whether events
 * share a second: compare the default schedule and real time with one event every 1000 s.
 */
function assertBirthsIgnoreSharedSeconds(j: Journal, params: Partial<BirthParams> = {}): void {
  const p = { ...params, late_s: 1e9 };
  const facts = (r: BirthsResult) => ({ births: rows(r).map(row => row.slice(0, 8)), skipped: r.skipped });
  const apart = facts(deriveBirths(j, j.events.map((_, i) => 1000 * i), p));
  for (const ratio of [10, 1]) assert.deepEqual(facts(deriveBirths(j, schedule(j, 0, { ratio }), p)), apart, `${j.journal_id} ratio ${ratio} ${JSON.stringify(params)}`);
}

test('battle_journal_random_minute_journals_give_plans_the_program_accepts', () => {
  // Seeded random journals at minute precision: deriveBirths never throws and every plan passes
  // checkPlan (program refusals, canonical order, batches, set В).
  const rand = prng(0x5eed);
  let crowded = 0;
  for (let n = 0; n < 300; n += 1) {
    const j = randomMinuteJournal(rand, `random-${n}`);
    const at = schedule(j, 0);
    if (j.events.some((e, i) => i > 0 && at[i] === at[i - 1] && e.kind !== 'var_start' && e.kind !== 'kickoff')) crowded += 1;
    checkAllParams(j);
  }
  assert.ok(crowded >= 100, `only ${crowded} journals put two events on one second`);
  // Journals crowded into one or two minutes per half with more cards: the most answers ahead.
  for (const shape of [{ hot: 1, goals: 0.3 }, { hot: 0, goals: 0.3 }]) {
    for (let n = 0; n < 150; n += 1) checkAllParams(randomMinuteJournal(rand, `random-crowded-${n}`, shape));
  }
});

test('battle_journal_card_does_not_birth_a_red_round_while_one_answered_ahead_is_open_in_feed_order', () => {
  // README section 4 rule 4: a card births a red round for the team with more players unless that team's
  // red round is still open. Rules run in feed order. A batch may apply an older round early for a later
  // event at the same second (section 5); until that event is reached the round is still open, so a card
  // in between births nothing. Bug (a3c6837): the card read the driver's state and birthed a phantom k5.
  // Home carded at 10' (Away's red round k1); at 90' Home scores (answers k2 and takes the whistle's "no"
  // for k1 into its batch), Home is carded again, then the whistle: at the card k1 is still open.
  const home = minuteJournal('second-card-before-the-whistle-that-answers-the-first', [
    ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 600, '10', 'red_card', { team: 1 }), ev(3, 1, 2700, '45', 'half_time'), ev(4, 2, 2700, '45', 'kickoff'),
    ev(5, 2, 5400, '90', 'goal', { team: 1 }), ev(6, 2, 5400, '90', 'red_card', { team: 1 }), ev(7, 2, 5400, '90', 'full_time')]);
  const want = [[0, 0, 0, 3, 0, 1, 3, 3, ''], [1, 2, 2, 2, 1, 2, 7, 2, ''], [2, 0, 0, 3, 0, 4, 5, 1, ''], [3, 0, 0, 3, 0, 5, 7, 3, 'fw'], [4, 1, 2, 2, 0, 5, 7, 2, 'fw']];
  assert.deepEqual(rows(births(home)), want);
  assert.deepEqual(rows(births(home, {}, 1)), want);
  assert.deepEqual(resolves(births(home)).slice(1, 3), [[1, 1, 660, 660], [1, 2, 660, 660]]);
  // The same match with the teams swapped (Away carded at 10' and 90', Away scores at 90').
  const away = minuteJournal('second-card-before-the-whistle-away', [
    ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 600, '10', 'red_card', { team: 2 }), ev(3, 1, 2700, '45', 'half_time'), ev(4, 2, 2700, '45', 'kickoff'),
    ev(5, 2, 5400, '90', 'goal', { team: 2 }), ev(6, 2, 5400, '90', 'red_card', { team: 2 }), ev(7, 2, 5400, '90', 'full_time')]);
  assert.deepEqual(rows(births(away)), [[0, 0, 0, 3, 0, 1, 3, 3, ''], [1, 2, 1, 2, 1, 2, 7, 2, ''], [2, 0, 0, 3, 0, 4, 5, 2, ''], [3, 0, 0, 3, 0, 5, 7, 3, 'fw'], [4, 1, 1, 2, 0, 5, 7, 2, 'fw']]);
  // Second precision: the later event that answers Home's red round k1 is Home's goal at 62:08, not a whistle.
  const second = syntheticJournal('second-card-before-the-goal-that-answers-the-first', 'second', [
    ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 2700, '45', 'red_card', { team: 2 }), ev(3, 1, 2700, '45', 'half_time'), ev(4, 2, 2700, '45', 'kickoff'),
    ev(5, 2, 3728, '63', 'goal', { team: 2 }), ev(6, 2, 3728, '63', 'red_card', { team: 2 }), ev(7, 2, 3728, '63', 'goal', { team: 1 }), ev(8, 2, 5820, '90+7', 'full_time')]);
  assert.deepEqual(rows(births(second)), [[0, 0, 0, 3, 0, 1, 3, 3, ''], [1, 2, 1, 2, 1, 2, 7, 1, ''], [2, 0, 0, 3, 0, 4, 5, 2, ''], [3, 0, 0, 3, 0, 5, 7, 1, 'fw'], [4, 1, 1, 2, 0, 5, 7, 1, 'fw'], [5, 0, 0, 3, 0, 7, 8, 3, '']]);
  for (const j of [home, away, second]) {
    assertBirthsIgnoreSharedSeconds(j);
    checkAllParams(j);
  }
});

test('battle_journal_phantom_red_round_no_longer_delays_and_voids_counted_rounds', () => {
  // Home carded at 5' (Away's red round k1), Home scores at 20' (k2 next goal, k3 Away equaliser). At 30':
  // penalty, a VAR check overturns the 20' goal (k3 void), Home is carded again, Away scores; Home scores
  // at 32'. The overturn's batch takes Away's goal answers for k1 and k2 (older than k3). At the card k1
  // is still open in feed order, so no red round is born, and Away's goal births k4 next goal and k5
  // Home equaliser at once (270); the 32' goal answers both after the first window (360 >= 270 + 70).
  // Bug (a3c6837): a phantom Away red round (cause 7) held the 30' births back to 330, so both were void.
  const j = minuteJournal('phantom-red-round-voids-counted-rounds', [
    ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 300, '5', 'red_card', { team: 1 }), ev(3, 1, 1200, '20', 'goal', { team: 1 }),
    ev(4, 1, 1800, '30', 'penalty_awarded', { team: 2 }), ev(5, 1, 1800, '30', 'var_start', { ref: 3 }), ev(6, 1, 1800, '30', 'var_end', { ref: 3, decision: 'overturned' }),
    ev(7, 1, 1800, '30', 'red_card', { team: 1 }), ev(8, 1, 1800, '30', 'goal', { team: 2 }), ev(9, 1, 1920, '32', 'goal', { team: 1 }),
    ev(10, 1, 2700, '45', 'half_time'), ev(11, 2, 2700, '45', 'kickoff'), ev(12, 2, 5400, '90', 'full_time')]);
  assert.deepEqual(schedule(j, 0), [0, 90, 180, 270, 270, 270, 270, 270, 360, 450, 540, 810]);
  const want = [[0, 0, 0, 3, 0, 1, 3, 1, ''], [1, 2, 2, 2, 1, 2, 8, 1, ''], [2, 0, 0, 3, 0, 3, 8, 2, ''], [3, 1, 2, 2, 0, 3, 6, 0, 'po'],
    [4, 0, 0, 3, 0, 8, 9, 1, ''], [5, 1, 1, 2, 0, 8, 9, 1, ''], [6, 0, 0, 3, 0, 9, 10, 3, ''], [7, 0, 0, 3, 0, 11, 12, 3, '']];
  const r = births(j);
  assert.deepEqual(rows(r), want);
  assert.deepEqual(opens(r).slice(4, 6), [[4, 270], [5, 270]]);
  // Real time: the 30' births open at 1800 and the 32' goal at 1920 is past the first window too.
  assert.deepEqual(rows(births(j, {}, 1)), want);
  assertBirthsIgnoreSharedSeconds(j);
  checkAllParams(j);
});

test('battle_journal_max_open_counts_a_round_answered_ahead_until_its_event', () => {
  // Rule 6 counts open rounds in feed order too. Home carded at 10' (Away's red round k1). At 90' Home scores
  // (k2 answered, k1's whistle "no" joins the batch; k3 next goal and k4 Away equaliser open), Away is carded
  // twice (Home now has more players), then the whistle. At the second card k1, k3 and k4 are open, so with
  // max_open 3 Home's red round is skipped; with the default 4 it opens.
  // Bug (a3c6837): k1 no longer counted once its batch was sent, so max_open 3 birthed it.
  const j = minuteJournal('max-open-counts-a-round-answered-ahead', [
    ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 600, '10', 'red_card', { team: 1 }), ev(3, 1, 2700, '45', 'half_time'), ev(4, 2, 2700, '45', 'kickoff'),
    ev(5, 2, 5400, '90', 'goal', { team: 1 }), ev(6, 2, 5400, '90', 'red_card', { team: 2 }), ev(7, 2, 5400, '90', 'red_card', { team: 2 }), ev(8, 2, 5400, '90', 'full_time')]);
  assert.deepEqual(births(j, { max_open: 3 }).skipped, [{ kind: 2, team: 1, cause_seq: 7, reason: 'max_open' }]);
  assert.equal(births(j, { max_open: 3 }).births.length, 5);
  assert.deepEqual(births(j).skipped, []);
  assert.deepEqual(rows(births(j)).at(-1), [5, 2, 1, 2, 1, 7, 8, 2, 'fw']);
  for (const max_open of [4, 3]) assertBirthsIgnoreSharedSeconds(j, { max_open });
  checkAllParams(j);
});

test('battle_journal_births_do_not_depend_on_events_sharing_a_second', () => {
  // Metamorphic: with lateness off, the default schedule (which crowds minute-precision events onto one
  // second, so the driver applies older rounds early for a later event) and distinct times give the
  // same births and skips, for every shipped journal and vector and for seeded random journals, also
  // ones crowded into the whistle's minute with more cards (where a phantom red round appeared).
  for (const path of journalPaths) for (const max_open of [4, 3]) assertBirthsIgnoreSharedSeconds(load(path), { max_open });
  const rand = prng(0xfeed);
  for (const shape of [{}, { hot: 1, goals: 0.3 }, { hot: 0, goals: 0.3 }]) {
    for (let n = 0; n < 500; n += 1) {
      const j = randomMinuteJournal(rand, `shared-second-${n}`, shape);
      for (const max_open of [4, 3]) assertBirthsIgnoreSharedSeconds(j, { max_open });
    }
  }
});

test('battle_journal_real_time_and_compressed_runs_agree_for_shipped_matches', () => {
  for (const path of ['journals/fp039.json', 'journals/eng-arg.json']) {
    const j = load(path);
    assert.deepEqual(rows(births(j, {}, 1)), rows(births(j)), path);
  }
});

test('battle_journal_schedule_compresses_only_long_gaps', () => {
  assert.deepEqual([0, 60, 90, 91, 120, 900, 1800, 2700].map(g => compressGap(g, 90, 10)), [0, 60, 90, 90, 90, 90, 180, 270]);
  assert.deepEqual([0, 91, 2700].map(g => compressGap(g, 90, 1)), [0, 91, 2700]);
  assert.equal(compressGap(1001, 90, 10), 101);
  assert.throws(() => compressGap(-1, 90, 10));
  assert.throws(() => compressGap(1.5, 90, 10));
  const fp039 = load('journals/fp039.json');
  const engArg = load('journals/eng-arg.json');
  assert.deepEqual(matchTimeline(fp039), [0, 720, 2280, 2700, 3600, 4980, 6180, 6180, 6240, 6300]);
  assert.deepEqual(schedule(fp039, 0), [0, 90, 246, 336, 426, 564, 684, 684, 744, 804]);
  assert.deepEqual(schedule(fp039, 1_800_000_000).map(t => t - 1_800_000_000), schedule(fp039, 0));
  assert.deepEqual(schedule(engArg, 0), [0, 270, 360, 450, 630, 720, 810]);
  // Real time keeps every gap; the half-time break is the only added time.
  assert.equal(schedule(engArg, 0, { ratio: 1 }).at(-1), 5700 + 900);
  // Stoppage before the half-time whistle pushes the second half back.
  const ev = (seq: number, half: 1 | 2, clock_s: number, label: string, kind: string) => ({ seq, half, clock_s, label, kind });
  const r = validateJournal({ ...JSON.parse(read('journals/eng-arg.json')), events: [ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 2880, '45+3', 'half_time'), ev(3, 2, 2700, '45', 'kickoff'), ev(4, 2, 5400, '90', 'full_time')] });
  assert.ok(r.ok);
  assert.deepEqual(matchTimeline(r.journal, 600), [0, 2880, 3480, 6180]);
  for (const bad of [{ ratio: 0 }, { ratio: 1.5 }, { flat_s: -1 }, { halftime_s: -5 }]) assert.throws(() => schedule(fp039, 0, bad));
  assert.throws(() => schedule(fp039, 0.5));
});

test('battle_journal_schedule_refuses_a_zero_second_half_time_break', () => {
  // A 0 s break puts a second-half answer at 45' on the half-time whistle's second; no order of those
  // calls passes the program (WrongHalf before halftime, canonical order after), so deriveBirths could
  // only throw. The schedule refuses the parameter instead; a break of 1 s already works.
  const j = minuteJournal('second-half-goal-at-the-restart', [
    ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 600, '10', 'red_card', { team: 1 }), ev(3, 1, 2700, '45', 'half_time'), ev(4, 2, 2700, '45', 'kickoff'),
    ev(5, 2, 2700, '45', 'goal', { team: 2 }), ev(6, 2, 5400, '90', 'full_time')]);
  assert.throws(() => schedule(j, 0, { halftime_s: 0 }), /halftime_s must be an integer >= 1/);
  assert.throws(() => matchTimeline(j, 0), /halftime_s must be an integer >= 1/);
  assert.throws(() => birthsFile(j, sha('x'), { halftime_s: 0 }), /halftime_s must be an integer >= 1/);
  const at = schedule(j, 0, { halftime_s: 1 });
  assert.deepEqual(at.slice(2, 5), [300, 301, 301]);
  checkPlan(j, at, deriveBirths(j, at), DEFAULT_BIRTH_PARAMS);
});

test('battle_journal_reducer_refuses_bad_inputs', () => {
  const j = load('journals/fp039.json');
  const at = schedule(j, 0);
  assert.throws(() => deriveBirths(j, at.slice(1)));
  assert.throws(() => deriveBirths(j, [...at.slice(0, -1), 0]));
  assert.throws(() => deriveBirths(j, at.map(t => t + 0.5)));
  for (const bad of [{ window_s: 0 }, { delta_s: -1 }, { late_s: 1.5 }, { max_open: 0 }, { max_rounds: 0 }]) assert.throws(() => deriveBirths(j, at, bad));
  assert.throws(() => birthsFile(j, 'not-a-digest'));
});

test('battle_journal_outcome_labels_follow_program_order', () => {
  assert.deepEqual(outcomeLabels(0, ['England', 'Argentina']), ['England', 'Argentina', 'Nobody']);
  assert.deepEqual(outcomeLabels(1, ['England', 'Argentina']), ['Yes', 'No']);
  assert.deepEqual(outcomeLabels(2, ['England', 'Argentina']), ['Yes', 'No']);
});
