import {expect, test} from 'vitest';
import type {MatchMoment, TimeAt} from '../src/markets/time-control';
import {positionRank} from '../src/markets/time-control';
import {minutePosition, type MatchLane} from '../src/markets/match-timeline';
import {crossingKey, domainEnd, domainStart, eventMinutes, jumpPosition, keyTarget, momentStops, normalizePosition, pointerMinute, scrubGeometry, scrubValueText, stepPosition, stepStop, stopLabel} from '../src/markets/scrub-model';
import {ILLUSTRATIVE_MOMENTS, createIllustrativeTimeControl} from '../e2e/fixtures/scrub-illustrative-control';
const at = (minute: number, sub: TimeAt['sub'] = null): TimeAt => ({minute, sub});
const events = new Set([0, 28, 38, 45, 68, 88, 89, 90]);
test('canonical position owner orders pre/plain/post and minute position matches the timeline', () => {
  expect([at(28, 'pre'), at(28), at(28, 'post'), at(29)].map(positionRank)).toEqual([84, 85, 86, 88]);
  expect([0, 45, 90, 120, -5, NaN, Infinity].map(minutePosition)).toEqual([0, 50, 100, 100, 0, 0, 0]);
});
test('normalization rejects nonfinite input, rounds and clamps, and canonicalizes event sub', () => {
  for (const minute of [NaN, Infinity, -Infinity]) expect(normalizePosition(minute, null, events)).toBeNull();
  expect(normalizePosition(-3, null, events)).toEqual(at(0, 'post')); expect(normalizePosition(95, null, events)).toEqual(at(90, 'post'));
  expect(normalizePosition(27.6, null, events)).toEqual(at(28, 'post')); expect(normalizePosition(30, 'pre', events)).toEqual(at(30));
});
test('arrows walk both event sub-states and remain at the ends', () => {
  expect(stepPosition(at(27), 1, events)).toEqual(at(28, 'pre'));
  expect(stepPosition(at(28, 'pre'), 1, events)).toEqual(at(28, 'post'));
  expect(stepPosition(at(28, 'post'), 1, events)).toEqual(at(29));
  expect(stepPosition(at(29), -1, events)).toEqual(at(28, 'post'));
  expect(stepPosition(at(28, 'post'), -1, events)).toEqual(at(28, 'pre'));
  expect(stepPosition(at(28, 'pre'), -1, events)).toEqual(at(27));
  expect(stepPosition(domainStart(events), -1, events)).toEqual(at(0, 'pre'));
  expect(stepPosition(domainEnd(events), 1, events)).toEqual(at(90, 'post'));
});
test('APG key mapping uses 15 minutes and leaves unrelated keys alone', () => {
  for (const key of ['ArrowRight', 'ArrowUp']) expect(keyTarget(key, false, at(30), events)).toEqual(at(31));
  for (const key of ['ArrowLeft', 'ArrowDown']) expect(keyTarget(key, false, at(30), events)).toEqual(at(29));
  expect(keyTarget('PageUp', false, at(30), events)).toEqual(at(45, 'post'));
  expect(keyTarget('PageDown', false, at(30), events)).toEqual(at(15));
  expect(keyTarget('ArrowRight', true, at(80), events)).toEqual(at(90, 'post'));
  expect(keyTarget('Home', false, at(30), events)).toEqual(at(0, 'pre'));
  expect(keyTarget('End', false, at(30), events)).toEqual(at(90, 'post'));
  for (const key of ['Enter', ' ', 'Tab', 'a', 'Escape', '']) expect(keyTarget(key, false, at(30), events)).toBeNull();
});
test('pointer mapping clamps, rejects invalid geometry, snaps by pixels and permits Shift bypass', () => {
  const rect = {left: 100, width: 900};
  expect([100, 550, 1000, 50, 2000].map(x => pointerMinute(x, rect, [], false)?.minute)).toEqual([0, 45, 90, 0, 90]);
  expect(pointerMinute(386, rect, [28], false)).toEqual({minute: 28, snapped: true});
  expect(pointerMinute(392, rect, [28], false)).toEqual({minute: 29, snapped: false});
  expect(pointerMinute(390, rect, [30, 28], false)).toEqual({minute: 28, snapped: true});
  expect(pointerMinute(386, rect, [28], true)).toEqual({minute: 29, snapped: false});
  expect(pointerMinute(100, {left: 0, width: 0}, [], false)).toBeNull(); expect(pointerMinute(NaN, rect, [], false)).toBeNull();
});
test('canonical four markets form two stable reused lanes with eight stops and VAR decision', () => {
  const g = scrubGeometry(ILLUSTRATIVE_MOMENTS);
  expect(g.rows).toBe(2); expect(g.lanes).toHaveLength(4); expect(g.lanes.map(l => l.row)).toEqual([0, 1, 0, 1]);
  expect(g.stops.map(s => s.at)).toEqual([0, 28, 38, 45, 68, 88, 89, 90].map(m => at(m, 'post')));
  expect(eventMinutes(ILLUSTRATIVE_MOMENTS)).toEqual(events); expect(g.dropped).toBe(0);
  expect(g.lanes[0]!.start).toBe(minutePosition(28)); expect(g.lanes[0]!.end).toBe(minutePosition(38));
  expect(g.lanes[0]!.segments.map(s => s.state)).toEqual(['open']);
  expect(g.key).toBe(scrubGeometry(ILLUSTRATIVE_MOMENTS).key);
  expect(g.marks.filter(m => m.kind === 'bolt')).toHaveLength(2);
});
test('stop steps, grouping, and crossing keys separate exact hits from both neighboring intervals', () => {
  const stops = momentStops(ILLUSTRATIVE_MOMENTS);
  expect(stops[1]!.moments.filter(m => m.kind === 'birth')).toHaveLength(2);
  expect(stepStop(stops, at(30), 1)?.at).toEqual(at(38, 'post')); expect(stepStop(stops, at(30), -1)?.at).toEqual(at(28, 'post'));
  expect(stepStop(stops, at(0, 'post'), -1)).toBeNull(); expect(stepStop(stops, at(90, 'post'), 1)).toBeNull();
  const ranks = stops.map(s => s.rank); expect(crossingKey(ranks, positionRank(at(30)))).toBe(crossingKey(ranks, positionRank(at(37))));
  expect(crossingKey(ranks, positionRank(at(38, 'post')))).not.toBe(crossingKey(ranks, positionRank(at(39))));
});
test('malformed moments are dropped, including unknown market, duplicate birth and unsafe time/score', () => {
  const bad = [
    {...ILLUSTRATIVE_MOMENTS[0], id: 'invalid-minute', at: at(91)},
    {...ILLUSTRATIVE_MOMENTS[0], id: 'fraction', at: at(12.5)},
    {...ILLUSTRATIVE_MOMENTS[0], id: 'nan', at: at(NaN)},
    {...ILLUSTRATIVE_MOMENTS[0], id: 'sub', at: {minute: 12, sub: 'mid'}},
    ILLUSTRATIVE_MOMENTS[0],
    {...ILLUSTRATIVE_MOMENTS.find(m => m.kind === 'birth'), id: 'birth-again'},
    {id: 'before', kind: 'settle', at: at(20), marketId: '1'.repeat(64)},
    {id: 'unknown', kind: 'entry', at: at(30), marketId: 'missing'},
    {id: 'bad-var', kind: 'var', at: at(30), until: at(29), goalId: 'g28'},
    {id: 'side', kind: 'goal', at: at(30), side: 3, score: [0, 0], valid: true},
    {id: 'score', kind: 'goal', at: at(30), side: 1, score: [-1, 0], valid: true},
  ] as unknown as readonly MatchMoment[];
  const result = scrubGeometry([...ILLUSTRATIVE_MOMENTS, ...bad]);
  expect(result.dropped).toBe(11); expect(result.lanes).toHaveLength(4);
});
test('future labels disclose only minute and type even when verified result data is ahead', () => {
  const stops = momentStops(ILLUSTRATIVE_MOMENTS), current = positionRank(at(30));
  expect(stopLabel(stops.find(s => s.at.minute === 38)!, ['Team A', 'Team B'], current)).toContain('38′ · Goal');
  for (const s of stops.filter(s => s.rank > current)) expect(stopLabel(s, ['Team A', 'Team B'], current)).not.toMatch(/Team [AB]|1–1|1–2|2–2|Will|Next goal|Yes won|refund/i);
  const lane = {id: '1'.repeat(64), status: 'resolved', winner: {label: 'Yes', role: 'yes'}} as MatchLane;
  const settle = stops.find(s => s.at.minute === 45)!;
  expect(stopLabel(settle, [], current, [lane])).not.toContain('Yes won');
  expect(stopLabel(settle, [], positionRank(at(50)), [lane])).toContain('Yes won');
});
test('same-stop entry ticks keep future side out of labels and marker groups', () => {
  const birth = ILLUSTRATIVE_MOMENTS.find((moment): moment is Extract<MatchMoment, {kind: 'birth'}> => moment.kind === 'birth')!;
  const future: MatchMoment = {id: 'entry-future-tick', kind: 'entry', at: at(30), tick: 4, marketId: birth.marketId, entryId: 'future', outcomeIndex: 1, outcomeLabel: 'No', role: 'no'};
  const past: MatchMoment = {id: 'entry-past-tick', kind: 'entry', at: at(30), tick: 2, marketId: birth.marketId, entryId: 'past', outcomeIndex: 0, outcomeLabel: 'Yes', role: 'yes'};
  const moments = [...ILLUSTRATIVE_MOMENTS, future, past], rank = positionRank(at(30)), stop = momentStops(moments).find(item => item.rank === rank)!;
  expect(stopLabel(stop, [], rank, [], 0)).not.toMatch(/Yes|No/);
  expect(scrubGeometry(moments, rank, 0).marks.filter(mark => mark.kind === 'entry')).toHaveLength(0);
  expect(stopLabel(stop, [], rank, [], 3)).toContain('Your entry · Yes');
  expect(stopLabel(stop, [], rank, [], 3)).not.toContain('No');
  const admitted = scrubGeometry(moments, rank, 3).marks.filter(mark => mark.kind === 'entry');
  expect(admitted).toHaveLength(1);expect(admitted[0]!.count).toBe(1);expect(admitted[0]!.moment).toBe(past);
  expect(scrubGeometry(moments, rank, 4).marks.find(mark => mark.kind === 'entry')?.count).toBe(2);
});
test('valuetext uses frame facts and event sub-state without a future goal disclosure', () => {
  const control = createIllustrativeTimeControl({minute: 38, sub: 'pre'}), s = control.getSnapshot(), stops = momentStops(control.getMoments());
  expect(scrubValueText(s, null, stops.find(st => st.at.minute === 38)!, ['Team A', 'Team B'])).toBe('38′, 1st half, before the goal, Team A 1–0 Team B');
  const before = createIllustrativeTimeControl({minute: 0, sub: 'pre'}).getSnapshot();
  expect(scrubValueText(before, null, stops[0]!, ['Team A', 'Team B'])).toBe('Before kick-off, Team A 0–0 Team B');
  expect(jumpPosition(28, events)).toEqual(at(28, 'post'));
});
