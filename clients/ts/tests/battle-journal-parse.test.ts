import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync } from 'node:fs';
import {
  CLOCK_CONVENTION,
  MAX_EVENTS,
  canonicalJournalText,
  journalSha256,
  parseJournal,
  validateJournal,
  type JournalErrorCode,
} from '../src/battle/journal/index.js';

// Tests run from dist/tests; the journal files stay in the source tree.
const dir = new URL('../../src/battle/journal/', import.meta.url);
const read = (path: string) => readFileSync(new URL(path, dir), 'utf8');
const journalFiles = ['journals', 'vectors'].flatMap(folder =>
  readdirSync(new URL(folder + '/', dir)).filter(name => name.endsWith('.json') && !name.endsWith('.births.json')).map(name => `${folder}/${name}`),
);
const allJsonFiles = ['journals', 'vectors'].flatMap(folder => readdirSync(new URL(folder + '/', dir)).filter(name => name.endsWith('.json')).map(name => `${folder}/${name}`));

type Obj = Record<string, any>;
const fp039 = (): Obj => JSON.parse(read('journals/fp039.json'));
/** Mutate a copy of the FP039 journal and return the refusal code (or 'ok'). */
function code(mutate: (j: Obj) => unknown, base: () => Obj = fp039): JournalErrorCode | 'ok' {
  const j = base();
  const replaced = mutate(j);
  const r = validateJournal(replaced === undefined ? j : replaced);
  return r.ok ? 'ok' : r.error.code;
}
const textCode = (text: string): JournalErrorCode | 'ok' => {
  const r = parseJournal(text);
  return r.ok ? 'ok' : r.error.code;
};
const ev = (seq: number, half: number, clock_s: number, label: string, kind: string, extra: Obj = {}) => ({ seq, half, clock_s, label, kind, ...extra });
/** A minimal valid journal: kickoff, half time, kickoff, full time, with `middle` events spliced in by the caller. */
function skeleton(precision: 'minute' | 'second' = 'minute'): Obj {
  return {
    schema: 'fp-battle-journal-v1', journal_id: 'test', evidence: 'model', source: { ref: 'synthetic:test', sha256: null }, teams: ['Home', 'Away'],
    clock: { unit: 's', precision, convention: CLOCK_CONVENTION },
    events: [ev(1, 1, 0, '0', 'kickoff'), ev(2, 1, 2700, '45', 'half_time'), ev(3, 2, 2700, '45', 'kickoff'), ev(4, 2, 5400, '90', 'full_time')],
  };
}
/** Replace the event list and renumber seq. */
function withEvents(events: Obj[], precision: 'minute' | 'second' = 'minute'): Obj {
  const j = skeleton(precision);
  j.events = events.map((e, i) => ({ ...e, seq: i + 1 }));
  return j;
}

test('battle_journal_shipped_files_parse_and_are_canonical', async () => {
  assert.ok(journalFiles.includes('journals/fp039.json') && journalFiles.includes('journals/eng-arg.json'));
  for (const path of allJsonFiles) {
    const text = read(path);
    assert.equal(JSON.stringify(JSON.parse(text)) + '\n', text, path);
  }
  for (const path of journalFiles) {
    const text = read(path);
    const r = parseJournal(text);
    assert.ok(r.ok, `${path}: ${r.ok ? '' : JSON.stringify(r.error)}`);
    assert.equal(canonicalJournalText(r.journal), text, path);
    assert.ok(Object.isFrozen(r.journal) && Object.isFrozen(r.journal.events) && r.journal.events.every(e => Object.isFrozen(e)));
    assert.equal(await journalSha256(text), createHash('sha256').update(text).digest('hex'));
  }
});

test('battle_journal_canonical_bytes_refusals', () => {
  const text = read('journals/fp039.json');
  const obj = JSON.parse(text);
  assert.equal(textCode(text), 'ok');
  assert.equal(textCode(JSON.stringify(obj, null, 1) + '\n'), 'canonical');
  assert.equal(textCode(text.slice(0, -1)), 'canonical');
  assert.equal(textCode(text + '\n'), 'canonical');
  assert.equal(textCode(text.slice(0, -1) + '\r\n'), 'canonical');
  assert.equal(textCode(String.fromCharCode(0xfeff) + text), 'json');
  assert.equal(textCode(text.replace('"clock_s":720', '"clock_s":720.0')), 'canonical');
  assert.equal(textCode(text.replace('"clock_s":720', '"clock_s":7.2e2')), 'canonical');
  assert.equal(textCode(text.replace('"journal_id":"fp039"', '"journal_id":"fp038","journal_id":"fp039"')), 'canonical');
  assert.equal(textCode(text.replace('"England"', '"\\u0045ngland"')), 'canonical');
});

test('battle_journal_json_and_size_refusals', () => {
  assert.equal(textCode(''), 'json');
  assert.equal(textCode('not json\n'), 'json');
  assert.equal(textCode('{"schema":\n'), 'json');
  assert.equal(textCode(42 as unknown as string), 'json');
  assert.equal(textCode('"' + 'x'.repeat(262_144) + '"\n'), 'size');
  const big = skeleton();
  big.events = Array.from({ length: MAX_EVENTS + 1 }, (_, i) => ev(i + 1, 1, 0, '0', 'kickoff'));
  assert.equal(code(() => big), 'size');
});

test('battle_journal_header_refusals', () => {
  assert.equal(code(() => undefined), 'ok');
  assert.equal(code(j => { j.schema = 'fp-battle-journal-v2'; }), 'schema');
  assert.equal(code(() => null), 'field');
  assert.equal(code(() => []), 'field');
  assert.equal(code(j => { delete j.events; }), 'keys');
  assert.equal(code(j => { j.notes = 'x'; }), 'keys');
  assert.equal(code(j => ({ journal_id: j.journal_id, schema: j.schema, evidence: j.evidence, source: j.source, teams: j.teams, clock: j.clock, events: j.events })), 'keys');
  assert.equal(code(j => { j.source = { sha256: j.source.sha256, ref: j.source.ref }; }), 'keys');
  assert.equal(code(j => { j.clock = { precision: 'minute', unit: 's', convention: CLOCK_CONVENTION }; }), 'keys');
  assert.equal(code(j => { j.journal_id = 'FP039'; }), 'field');
  assert.equal(code(j => { j.journal_id = 'fp--039'; }), 'field');
  assert.equal(code(j => { j.evidence = 'live'; }), 'field');
  assert.equal(code(j => { j.source.ref = 'has space'; }), 'field');
  assert.equal(code(j => { j.source.sha256 = 'A'.repeat(64); }), 'field');
  assert.equal(code(j => { j.source.sha256 = null; }), 'field');
  assert.equal(code(j => { j.source.ref = 'synthetic:x'; j.source.sha256 = null; j.evidence = 'model'; }), 'ok');
  assert.equal(code(j => { j.evidence = 'public-reconstruction'; j.source.ref = 'synthetic:x'; j.source.sha256 = null; }), 'field');
  assert.equal(code(j => { j.teams = ['England', 'England']; }), 'field');
  assert.equal(code(j => { j.teams = ['England', 'Argentina', 'France']; }), 'field');
  assert.equal(code(j => { j.teams = [' England', 'Argentina']; }), 'field');
  assert.equal(code(j => { j.teams = ['', 'Argentina']; }), 'field');
  assert.equal(code(j => { j.teams = ['Espa' + String.fromCharCode(0xf1) + 'a', 'Argentina']; }), 'field');
  assert.equal(code(j => { j.clock.unit = 'ms'; }), 'field');
  assert.equal(code(j => { j.clock.precision = 'tenth'; }), 'field');
  assert.equal(code(j => { j.clock.convention = 'H2 kickoff at 2760'; }), 'field');
  assert.equal(code(j => { j.events = {}; }), 'field');
  // Only plain data objects: class instances and accessors are refused.
  class Header { constructor(readonly j: Obj) { Object.assign(this, j); } }
  assert.equal(code(j => new Header(j)), 'field');
  assert.equal(code(j => { const v = j.journal_id; delete j.journal_id; const k = Object.keys(j); const o: Obj = {}; Object.defineProperty(o, 'schema', { value: j.schema, enumerable: true }); Object.defineProperty(o, 'journal_id', { get: () => v, enumerable: true }); for (const key of k.slice(1)) o[key] = j[key]; return o; }), 'field');
});

test('battle_journal_event_field_refusals', () => {
  assert.equal(code(j => { j.events[1].team = 0; }), 'field');
  assert.equal(code(j => { j.events[1].team = '1'; }), 'field');
  assert.equal(code(j => { j.events[1].half = 3; }), 'field');
  assert.equal(code(j => { j.events[1].seq = 0; }), 'field');
  assert.equal(code(j => { j.events[1].clock_s = -60; }), 'field');
  assert.equal(code(j => { j.events[1].clock_s = 720.5; }), 'field');
  assert.equal(code(j => { j.events[1].kind = 'own_goal'; }), 'field');
  assert.equal(code(j => { j.events[1].label = "12'"; }), 'field');
  assert.equal(code(j => { j.events[8].decision = 'reversed'; }), 'field');
  assert.equal(code(j => { j.events[1].player = 'Kane'; }), 'keys');
  assert.equal(code(j => { delete j.events[1].team; }), 'keys');
  assert.equal(code(j => { j.events[0].team = 1; }), 'keys');
  assert.equal(code(j => { const { seq, half, clock_s, label, kind, team } = j.events[1]; j.events[1] = { half, seq, clock_s, label, kind, team }; }), 'keys');
  assert.equal(code(j => { j.events[1] = null; }), 'field');
});

test('battle_journal_seq_order_and_clock_refusals', () => {
  assert.equal(code(j => { j.events[2].seq = 4; }), 'seq');
  assert.equal(code(j => { j.events[2].seq = 2; }), 'seq');
  // (half, clock_s) never decreases: same half going back, and a half going back.
  assert.equal(code(j => { [j.events[1].clock_s, j.events[1].label, j.events[2].clock_s, j.events[2].label] = [2280, '38', 720, '12']; }), 'order');
  assert.equal(code(() => withEvents([ev(0, 1, 0, '0', 'kickoff'), ev(0, 1, 2700, '45', 'half_time'), ev(0, 2, 2700, '45', 'kickoff'), ev(0, 1, 2700, '45', 'goal', { team: 1 }), ev(0, 2, 5400, '90', 'full_time')])), 'order');
  assert.equal(code(j => { j.events[1].clock_s = 725; }), 'clock');
  assert.equal(code(j => { j.events[0].clock_s = 60; j.events[0].label = '1'; }), 'clock');
  assert.equal(code(j => { j.events[4].clock_s = 2760; j.events[4].label = '46'; }), 'clock');
  assert.equal(code(() => withEvents([ev(0, 1, 0, '0', 'kickoff'), ev(0, 1, 2640, '44', 'half_time'), ev(0, 2, 2700, '45', 'kickoff'), ev(0, 2, 5400, '90', 'full_time')])), 'clock');
  assert.equal(code(() => withEvents([ev(0, 1, 0, '0', 'kickoff'), ev(0, 1, 2700, '45', 'half_time'), ev(0, 2, 2700, '45', 'kickoff'), ev(0, 2, 5340, '89', 'full_time')])), 'clock');
  // Stoppage time on both whistles is valid.
  assert.equal(code(() => withEvents([ev(0, 1, 0, '0', 'kickoff'), ev(0, 1, 2820, '45+2', 'half_time'), ev(0, 2, 2700, '45', 'kickoff'), ev(0, 2, 5760, '90+6', 'full_time')])), 'ok');
});

test('battle_journal_label_refusals', () => {
  assert.equal(code(j => { j.events[1].label = '13'; }), 'label');
  assert.equal(code(j => { j.events[1].label = '012'; }), 'label');
  assert.equal(code(j => { j.events[1].label = '11+1'; }), 'label');
  assert.equal(code(j => { j.events[3].label = '46'; j.events[3].clock_s = 2760; }), 'label');
  assert.equal(code(j => { j.events[5].label = '45+23'; j.events[5].clock_s = 4080; }), 'label');
  assert.equal(code(j => { j.events[4].label = '0'; }), 'label');
  assert.equal(code(j => { j.events[9].label = '89+1'; }), 'label');
  // Second precision: the label minute ends at or after the clock, within one minute.
  const second = (clock_s: number, label: string) => code(() => withEvents([ev(0, 1, 0, '0', 'kickoff'), ev(0, 1, clock_s, label, 'goal', { team: 1 }), ev(0, 1, 2760, '45+1', 'half_time'), ev(0, 2, 2700, '45', 'kickoff'), ev(0, 2, 5400, '90', 'full_time')], 'second'));
  assert.equal(second(719, '12'), 'ok');
  assert.equal(second(720, '12'), 'ok');
  assert.equal(second(660, '12'), 'label');
  assert.equal(second(721, '12'), 'label');
  assert.equal(second(2701, '45+1'), 'ok');
});

test('battle_journal_boundary_refusals', () => {
  const k1 = ev(0, 1, 0, '0', 'kickoff'), ht = ev(0, 1, 2700, '45', 'half_time'), k2 = ev(0, 2, 2700, '45', 'kickoff'), ft = ev(0, 2, 5400, '90', 'full_time');
  const g1 = ev(0, 1, 600, '10', 'goal', { team: 1 });
  assert.equal(code(() => withEvents([k1, ht, k2, ft])), 'ok');
  assert.equal(code(() => withEvents([g1, k1, ht, k2, ft])), 'boundary');
  assert.equal(code(() => withEvents([k1, k1, ht, k2, ft])), 'boundary');
  assert.equal(code(() => withEvents([k1, k2, ft])), 'boundary');
  assert.equal(code(() => withEvents([k1, ht, ht, k2, ft])), 'boundary');
  assert.equal(code(() => withEvents([k1, ht, k2, k2, ft])), 'boundary');
  assert.equal(code(() => withEvents([k1, ht, k2])), 'boundary');
  assert.equal(code(() => withEvents([k1, ht, ft])), 'boundary');
  assert.equal(code(() => withEvents([k1, ev(0, 1, 5400, '45+45', 'full_time')])), 'boundary');
  assert.equal(code(() => withEvents([k1, ev(0, 2, 2700, '45', 'half_time'), k2, ft])), 'boundary');
  assert.equal(code(() => withEvents([k1, ht, k2, ft, ev(0, 2, 5460, '90+1', 'goal', { team: 1 })])), 'after_full_time');
  assert.equal(code(() => withEvents([k1, ht, k2, ft, ev(0, 2, 5460, '90+1', 'full_time')])), 'after_full_time');
});

test('battle_journal_events_only_inside_a_half', () => {
  const k1 = ev(0, 1, 0, '0', 'kickoff'), ht = ev(0, 1, 2700, '45', 'half_time'), k2 = ev(0, 2, 2700, '45', 'kickoff'), ft = ev(0, 2, 5400, '90', 'full_time');
  for (const kind of ['goal', 'red_card', 'penalty_awarded']) {
    assert.equal(code(() => withEvents([k1, ht, ev(0, 2, 2700, '45', kind, { team: 1 }), k2, ft])), 'outside_half', kind);
    assert.equal(code(() => withEvents([k1, ev(0, 2, 2700, '45', kind, { team: 2 }), ht, k2, ft])), 'outside_half', kind);
  }
  assert.equal(code(() => withEvents([k1, ht, ev(0, 2, 2700, '45', 'feed_gap', { until_clock_s: 2760 }), k2, ft])), 'outside_half');
  assert.equal(code(() => withEvents([k1, ev(0, 1, 2700, '45', 'goal', { team: 1 }), ht, k2, ft])), 'ok');
});

test('battle_journal_var_pairing_refusals', () => {
  const k1 = ev(0, 1, 0, '0', 'kickoff'), ht = ev(0, 1, 2700, '45', 'half_time'), k2 = ev(0, 2, 2700, '45', 'kickoff'), ft = ev(0, 2, 5400, '90', 'full_time');
  const g = (clock_s: number, label: string, team = 1) => ev(0, 1, clock_s, label, 'goal', { team });
  const vs = (clock_s: number, label: string, ref: number) => ev(0, 1, clock_s, label, 'var_start', { ref });
  const ve = (clock_s: number, label: string, ref: number, decision = 'stands') => ev(0, 1, clock_s, label, 'var_end', { ref, decision });
  assert.equal(code(() => withEvents([k1, g(600, '10'), vs(600, '10', 2), ve(660, '11', 2), ht, k2, ft])), 'ok');
  assert.equal(code(() => withEvents([k1, g(600, '10'), ve(660, '11', 2), ht, k2, ft])), 'var_pair');
  assert.equal(code(() => withEvents([k1, g(600, '10'), vs(600, '10', 1), ve(660, '11', 1), ht, k2, ft])), 'var_pair');
  assert.equal(code(() => withEvents([k1, g(600, '10'), vs(600, '10', 3), ve(660, '11', 3), ht, k2, ft])), 'var_pair');
  assert.equal(code(() => withEvents([k1, g(600, '10'), vs(600, '10', 2), ve(660, '11', 3), ht, k2, ft])), 'var_pair');
  assert.equal(code(() => withEvents([k1, g(600, '10'), vs(600, '10', 2), g(660, '11', 2), ve(720, '12', 2), ht, k2, ft])), 'var_pair');
  assert.equal(code(() => withEvents([k1, g(600, '10'), vs(600, '10', 2), ht, k2, ft])), 'var_pair');
  assert.equal(code(() => withEvents([k1, g(600, '10'), vs(600, '10', 2), ve(660, '11', 2), vs(720, '12', 2), ve(780, '13', 2), ht, k2, ft])), 'var_pair');
  assert.equal(code(() => withEvents([k1, g(600, '10'), g(720, '12', 2), vs(720, '12', 2), ve(780, '13', 2), ht, k2, ft])), 'var_pair');
  assert.equal(code(() => withEvents([k1, g(600, '10'), ht, k2, ev(0, 2, 2760, '46', 'var_start', { ref: 2 }), ev(0, 2, 2820, '47', 'var_end', { ref: 2, decision: 'stands' }), ft])), 'var_pair');
  assert.equal(code(() => withEvents([k1, ev(0, 1, 600, '10', 'red_card', { team: 2 }), vs(660, '11', 2), ve(720, '12', 2, 'overturned'), ht, k2, ft])), 'ok');
});

test('battle_journal_feed_gap_refusals', () => {
  const k1 = ev(0, 1, 0, '0', 'kickoff'), ht = ev(0, 1, 2700, '45', 'half_time'), k2 = ev(0, 2, 2700, '45', 'kickoff'), ft = ev(0, 2, 5400, '90', 'full_time');
  const gap = (until_clock_s: number) => ev(0, 1, 600, '10', 'feed_gap', { until_clock_s });
  assert.equal(code(() => withEvents([k1, gap(900), ev(0, 1, 900, '15', 'goal', { team: 1 }), ht, k2, ft])), 'ok');
  assert.equal(code(() => withEvents([k1, gap(600), ht, k2, ft])), 'feed_gap');
  assert.equal(code(() => withEvents([k1, gap(900), ev(0, 1, 840, '14', 'goal', { team: 1 }), ht, k2, ft])), 'feed_gap');
  assert.equal(code(() => withEvents([k1, gap(3000), ht, k2, ft])), 'feed_gap');
  assert.equal(code(() => withEvents([k1, ev(0, 1, 2400, '40', 'feed_gap', { until_clock_s: 2700 }), ht, k2, ft])), 'ok');
});
