import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFileSync} from 'node:fs';
import * as generated from '../src/generated/api/index.js';

const wire = generated as any;
const valid = () => ({
  period: 'first_half', clock_ms: '4000', score: [1, 0],
  timeline: [{side: 1, period: 1, clock_ms: '3500', confirmed: true, valid: true}],
  var_active: false, healthy: true,
});

function schema() {
  assert.equal(typeof wire.MatchContextSchema?.parse, 'function', 'additive MatchContext schema absent');
  return wire.MatchContextSchema;
}

test('match_context_native_fixture_and_optional_projection_are_exact', () => {
  const fixture = JSON.parse(readFileSync(new URL('../../tests/fixtures/market-projection.json', import.meta.url), 'utf8'));
  assert.ok(fixture.match && typeof fixture.match === 'object', 'native fixture match absent');
  assert.deepEqual(fixture.match, {...valid(), timeline: fixture.match.timeline});
  assert.equal(fixture.match.timeline.length, 1);
  const goal = fixture.match.timeline[0];
  assert.deepEqual(
    {side: goal.side, period: goal.period, confirmed: goal.confirmed, valid: goal.valid},
    {side: 1, period: 1, confirmed: true, valid: true},
  );
  assert.equal(typeof goal.clock_ms, 'string');
  assert.deepEqual(schema().parse(fixture.match), fixture.match);
  assert.deepEqual(wire.MarketsProjectionSchema.parse(fixture), fixture);
  const absent = {...fixture};
  delete absent.match;
  assert.deepEqual(wire.MarketsProjectionSchema.parse(absent), absent);
  const {markets: ignored, ...health} = fixture;
  assert.deepEqual(wire.HealthProjectionSchema.parse(health), health);
  const absentHealth = {...health};
  delete absentHealth.match;
  assert.deepEqual(wire.HealthProjectionSchema.parse(absentHealth), absentHealth);
});

test('match_context_nullable_clock_and_all_periods_preserve_strings', () => {
  const matchSchema = schema();
  for (const period of [null, 'pre_match', 'first_half', 'half_time', 'second_half', 'full_time']) {
    const value = {...valid(), period, clock_ms: null};
    assert.deepEqual(matchSchema.parse(value), value);
  }
  const value = {...valid(), clock_ms: '18446744073709551615', score: [4294967295, 4294967295]};
  assert.deepEqual(matchSchema.parse(value), value);
});

for (const [name, patch] of [
  ['extra', {extra: true}],
  ['clock-number', {clock_ms: 4000}],
  ['clock-leading-zero', {clock_ms: '04000'}],
  ['clock-overflow', {clock_ms: '18446744073709551616'}],
  ['negative-score', {score: [-1, 0]}],
  ['fractional-score', {score: [1.5, 0]}],
  ['u32-score-overflow', {score: [4294967296, 0]}],
  ['one-score', {score: [1]}],
  ['three-score', {score: [1, 0, 0]}],
  ['bad-period', {period: 'live'}],
] as const) {
  test('match_context_rejects_' + name, () => {
    const matchSchema = schema();
    assert.throws(() => matchSchema.parse({...valid(), ...patch}));
  });
}

for (const [name, patch] of [
  ['extra', {extra: true}],
  ['side', {side: 3}],
  ['period', {period: 3}],
  ['numeric-clock', {clock_ms: 4000}],
  ['leading-zero-clock', {clock_ms: '00'}],
  ['overflow-clock', {clock_ms: '18446744073709551616'}],
] as const) {
  test('match_timeline_rejects_' + name, () => {
    const matchSchema = schema();
    assert.throws(() => matchSchema.parse({...valid(), timeline: [{...valid().timeline[0], ...patch}]}));
  });
}
