import {afterEach, expect, test} from 'vitest';
import {act, cleanup, renderHook} from '@testing-library/react';
import type {NativeTermsInput} from '@flashpoint/client';
import raw from '../../../clients/ts/tests/fixtures/market-projection.json';
import {
  behind, followTarget, minuteLabel, newMarketCue, positionRank, seqAtLeast,
  termsIdentity, useTimeSelector, type MatchMoment, type MatchTimeControl,
  type ScriptMarket, type TimeAt, type TimeSnapshot,
} from '../src/markets/time-control';

afterEach(cleanup);
const id = (digit: string) => digit.repeat(64);
const at = (minute: number, sub: TimeAt['sub'] = null): TimeAt => ({minute, sub});
const terms: NativeTermsInput = raw.markets[0];
function market(digit: string, birth: TimeAt, followRank: 0 | 1, end = at(45, 'post')): ScriptMarket {
  return {marketId: id(digit), birth, followRank, end, kind: followRank === 0 ? 'equalizer' : 'next_goal', period: birth.minute < 45 ? 1 : 2, question: 'MODEL question', terms};
}
const markets = [market('1', at(28, 'post'), 1), market('2', at(28, 'post'), 0), market('3', at(68, 'post'), 1, at(90, 'post')), market('4', at(68, 'post'), 0, at(90, 'post'))];
const snapshot = (patch: Partial<TimeSnapshot> = {}): TimeSnapshot => ({minute: 30, sub: null, committed: at(30), period: 'first_half', score: [1, 0], varActive: false, dragging: false, playing: false, follow: true, held: false, speed: 1, selectedMarketId: id('2'), projectionSeq: '100', ...patch});
function store() {
  let current = snapshot();
  const listeners = new Set<() => void>();
  const moments: readonly MatchMoment[] = [];
  const entries = {revision: 0, entries: []};
  const control: MatchTimeControl = {
    subscribe: listener => {listeners.add(listener); return () => {listeners.delete(listener);};},
    getSnapshot: () => current, getMoments: () => moments, getEntries: () => entries,
    markets, kickoffUnix: 0n, evidence: {label: 'MODEL PREVIEW', currency: 'TEST USDC', wallet: 'no funds move'},
    seek: () => {}, stepMoment: () => {}, play: () => {}, pause: () => {},
    setSpeed: () => {}, setFollow: () => {}, selectMarket: () => true,
    resetEntries: () => {}, setHold: () => {},
  };
  return {control, listeners, set(patch: Partial<TimeSnapshot>) {current = {...current, ...patch}; listeners.forEach(listener => listener());}};
}

test('positions rank all legal minutes and order pre, normal, post without an event catalogue', () => {
  for (let minute = 0; minute <= 90; minute++) {
    expect(['pre', null, 'post'].map(sub => positionRank(at(minute, sub as TimeAt['sub'])))).toEqual([minute * 3, minute * 3 + 1, minute * 3 + 2]);
    if (minute < 90) expect(positionRank(at(minute, 'post'))).toBeLessThan(positionRank(at(minute + 1, 'pre')));
  }
});
test.each([-1, 91, 1.5, NaN, Infinity])('positions reject minute %s', minute => expect(() => positionRank(at(minute))).toThrow(RangeError));
test('positions reject an unknown sub and minute labels distinguish only before', () => {
  expect(() => positionRank(at(28, 'unknown' as TimeAt['sub']))).toThrow(RangeError);
  expect(minuteLabel(at(0, 'pre'))).toBe('0′ (before)');
  expect(minuteLabel(at(28, 'post'))).toBe('28′');
  expect(minuteLabel(at(90))).toBe('90′');
});
test('Follow selects newest crossed birth with rank-zero priority regardless of catalogue order', () => {
  expect(followTarget({markets, from: at(0, 'pre'), to: at(28, 'pre'), selectedId: null, follow: true})).toBeNull();
  expect(followTarget({markets, from: at(28, 'pre'), to: at(28, 'post'), selectedId: null, follow: true})).toBe(id('2'));
  expect(followTarget({markets, from: at(27), to: at(70), selectedId: id('1'), follow: true})).toBe(id('4'));
  const tied = [...markets, market('5', at(68, 'post'), 0)];
  expect(followTarget({markets: tied, from: at(30), to: at(70), selectedId: id('1'), follow: true})).toBe(id('4'));
});
test('no crossing preserves born selection, including settled markets; backwards never follows', () => {
  expect(followTarget({markets, from: at(69), to: at(70), selectedId: id('1'), follow: true})).toBe(id('1'));
  expect(followTarget({markets, from: at(90, 'post'), to: at(70), selectedId: id('3'), follow: true})).toBe(id('3'));
  expect(followTarget({markets, from: at(28, 'post'), to: at(28, 'post'), selectedId: id('1'), follow: true})).toBe(id('1'));
  expect(followTarget({markets, from: at(30), to: at(70), selectedId: id('1'), follow: false})).toBe(id('1'));
});
test('missing or unborn selection forces newest born market even with Follow off', () => {
  expect(followTarget({markets, from: at(70), to: at(30), selectedId: id('4'), follow: false})).toBe(id('2'));
  expect(followTarget({markets, from: at(70), to: at(90, 'post'), selectedId: id('f'), follow: false})).toBe(id('4'));
  expect(followTarget({markets, from: at(30), to: at(27), selectedId: id('2'), follow: false})).toBeNull();
});
test('Follow rejects malformed and duplicate ids, invalid kinds, ranks and births', () => {
  const request = {from: at(27), to: at(30), selectedId: null, follow: false};
  for (const patch of [{marketId: ''}, {marketId: 'a'.repeat(63)}, {marketId: 'A'.repeat(64)}, {kind: 'unknown'}, {followRank: 2}, {birth: at(28.5)}, {birth: at(28, 'other' as TimeAt['sub'])}]) {
    expect(() => followTarget({...request, markets: [{...markets[0], ...patch} as ScriptMarket]})).toThrow(RangeError);
  }
  expect(() => followTarget({...request, markets: [markets[0], markets[0]]})).toThrow(RangeError);
  expect(() => followTarget({...request, markets, selectedId: 'bad'})).toThrow(RangeError);
});
test('new market cue is unselected, newest, rank-prioritized and expires at the exact window boundary', () => {
  const request = {markets, moments: [], selectedId: null};
  expect(newMarketCue({...request, at: at(28, 'pre')})).toBeNull();
  expect(newMarketCue({...request, at: at(28, 'post')})).toBe(id('2'));
  expect(newMarketCue({...request, at: at(32), selectedId: id('2')})).toBe(id('1'));
  expect(newMarketCue({...request, at: at(33)})).toBeNull();
  expect(newMarketCue({...request, at: at(69)})).toBe(id('4'));
  expect(newMarketCue({...request, at: at(30), windowMinutes: 2})).toBeNull();
});
test('cue ignores future pause/settle and excludes them precisely once reached', () => {
  const pause: MatchMoment = {id: 'pause-2', kind: 'pause', marketId: id('2'), reason: 'answer_known', at: at(29, 'post')};
  const settle: MatchMoment = {id: 'settle-1', kind: 'settle', marketId: id('1'), at: at(30, 'post')};
  const request = {markets, moments: [pause, settle], selectedId: null};
  expect(newMarketCue({...request, at: at(29, 'pre')})).toBe(id('2'));
  expect(newMarketCue({...request, at: at(29, 'post')})).toBe(id('1'));
  expect(newMarketCue({...request, at: at(30, 'pre')})).toBe(id('1'));
  expect(newMarketCue({...request, at: at(30, 'post')})).toBeNull();
});
test('sequence comparison is exact across unsafe-number and u64 boundaries', () => {
  expect(seqAtLeast('9007199254740993', '9007199254740992')).toBe(true);
  expect(seqAtLeast('9007199254740992', '9007199254740993')).toBe(false);
  expect(seqAtLeast('18446744073709551615', '18446744073709551615')).toBe(true);
  expect(seqAtLeast('0', '1')).toBe(false);
  expect(seqAtLeast('0', '0')).toBe(true);
});
test.each(['', '01', '-1', '+1', '1.0', ' 1', '1e2', '18446744073709551616', 'x'])('sequence comparison follows explicit invalid current/target policy for %j', bad => {
  expect(seqAtLeast(bad, '0')).toBe(false);
  expect(seqAtLeast('0', bad)).toBe(true);
  expect(seqAtLeast(bad, bad)).toBe(false);
});
test('terms identity ignores key order and nonidentity terms fields but changes each canonical member', () => {
  const reordered: NativeTermsInput = {original_terms: {...terms.original_terms, question: {...terms.original_terms.question}}, question_key: terms.question_key, terms_hash: terms.terms_hash, market_id: terms.market_id};
  expect(termsIdentity(reordered)).toBe(termsIdentity(terms));
  expect(termsIdentity({...terms, original_terms: {...terms.original_terms, opening_seq: '999'}})).toBe(termsIdentity(terms));
  for (const changed of [{...terms, market_id: id('f')}, {...terms, terms_hash: id('f')}, {...terms, question_key: id('f')}, {...terms, original_terms: {...terms.original_terms, canonical_hex: '00'}}]) expect(termsIdentity(changed)).not.toBe(termsIdentity(terms));
  expect(termsIdentity(terms)).toBe([terms.market_id, terms.terms_hash, terms.question_key, terms.original_terms.canonical_hex].join('|'));
});
test('behind compares the frame with committed position only while dragging', () => {
  expect(behind(snapshot({minute: 28, sub: 'pre', committed: at(28, 'post'), dragging: true}))).toBe(true);
  expect(behind(snapshot({minute: 28, sub: null, committed: at(28, 'post'), dragging: true}))).toBe(true);
  expect(behind(snapshot({minute: 28, sub: 'post', committed: at(28, 'post'), dragging: true}))).toBe(false);
  expect(behind(snapshot({minute: 29, committed: at(28, 'post'), dragging: true}))).toBe(false);
  expect(behind(snapshot({minute: 27, committed: at(28, 'post'), dragging: false}))).toBe(false);
  // A same-stop drag previews tick 0 even when the committed buy was at tick 4.
  expect(behind(snapshot({minute: 30, committed: at(30), tick: 4, dragging: true}))).toBe(true);
  expect(behind(snapshot({minute: 30, committed: at(30), tick: 0, dragging: true}))).toBe(false);
});
test('primitive subscription leaves selection untouched across minute-only updates', () => {
  const source = store(); let renders = 0;
  const observable = {subscribe: source.control.subscribe, getSnapshot: source.control.getSnapshot};
  const hook = renderHook(() => {renders++; return useTimeSelector(observable, value => value.selectedMarketId, null);});
  const initialRenders = renders;
  for (let minute = 31; minute <= 40; minute++) act(() => source.set({minute}));
  expect(renders).toBe(initialRenders);
  expect(hook.result.current).toBe(id('2'));
  act(() => source.set({selectedMarketId: id('1')}));
  expect(renders).toBe(initialRenders + 1);
  expect(hook.result.current).toBe(id('1'));
  hook.unmount(); expect(source.listeners.size).toBe(0);
});
test('derived behind subscription renders once when crossing committed then stays stable per frame', () => {
  const source = store(); let renders = 0;
  const hook = renderHook(() => {renders++; return useTimeSelector(source.control, behind, false);});
  const first = renders;
  act(() => source.set({dragging: true, minute: 29}));
  expect(hook.result.current).toBe(true); expect(renders).toBe(first + 1);
  for (let minute = 28; minute >= 0; minute--) act(() => source.set({minute}));
  expect(renders).toBe(first + 1);
  act(() => source.set({minute: 30}));
  expect(hook.result.current).toBe(false); expect(renders).toBe(first + 2);
});
test('selector reads the new callback, fallback and control and releases the old subscription', () => {
  const first = store(), second = store();
  second.set({minute: 68});
  const hook = renderHook(({control, chooseMinute, fallback}: {control: MatchTimeControl | undefined; chooseMinute: boolean; fallback: number}) => useTimeSelector(control, value => chooseMinute ? value.minute : value.speed, fallback), {initialProps: {control: first.control as MatchTimeControl | undefined, chooseMinute: false, fallback: -1}});
  expect(hook.result.current).toBe(1);
  hook.rerender({control: first.control, chooseMinute: true, fallback: -1}); expect(hook.result.current).toBe(30);
  hook.rerender({control: second.control, chooseMinute: true, fallback: -1}); expect(hook.result.current).toBe(68); expect(first.listeners.size).toBe(0);
  hook.rerender({control: undefined, chooseMinute: true, fallback: -2}); expect(hook.result.current).toBe(-2); expect(second.listeners.size).toBe(0);
  hook.rerender({control: undefined, chooseMinute: false, fallback: -3}); expect(hook.result.current).toBe(-3);
});
// operator 2026-10-14 round 2 (6a): Follow leaves a selected market that becomes decided/settled/ended while time moves forward.
test('Follow hands a finished market over to the newest open market, else the main market; never backwards or without moments', () => {
  const main: ScriptMarket = {...market('9', at(0, 'pre'), 1, at(90, 'post')), kind: 'next_goal'};
  const all = [main, ...markets];
  const pause = (marketId: string, minute: number, reason: 'answer_known' | 'var_review' | 'period_end' = 'answer_known'): MatchMoment => ({id: `p-${marketId}-${minute}-${reason}`, at: at(minute), kind: 'pause', marketId, reason});
  const settle = (marketId: string, minute: number): MatchMoment => ({id: `s-${marketId}-${minute}`, at: at(minute), kind: 'settle', marketId});
  // 38′ goal decides both H1 markets: newest open is none of them → main market.
  const decided = [pause(id('2'), 38), settle(id('1'), 38)];
  expect(followTarget({markets: all, from: at(37), to: at(38), selectedId: id('2'), follow: true, moments: decided})).toBe(id('9'));
  // Only the equalizer is decided: the open next-goal market (newest) takes over before the main market.
  expect(followTarget({markets: all, from: at(37), to: at(38), selectedId: id('2'), follow: true, moments: [pause(id('2'), 38)]})).toBe(id('1'));
  // Settled immediately on the deciding goal (engine change): same handover.
  expect(followTarget({markets: all, from: at(37), to: at(39), selectedId: id('1'), follow: true, moments: [settle(id('1'), 38)]})).toBe(id('2'));
  // Market end (HT) also hands over, without any moment.
  expect(followTarget({markets: all, from: at(45), to: at(46), selectedId: id('2'), follow: true, moments: []})).toBe(id('9'));
  // A VAR pause is not a finish.
  expect(followTarget({markets: all, from: at(37), to: at(38), selectedId: id('2'), follow: true, moments: [pause(id('2'), 38, 'var_review')]})).toBe(id('2'));
  // Backwards (drag back / release earlier), Follow off, already-finished selection and calls without moments never jump.
  expect(followTarget({markets: all, from: at(40), to: at(36), selectedId: id('2'), follow: true, moments: decided})).toBe(id('2'));
  expect(followTarget({markets: all, from: at(37), to: at(38), selectedId: id('2'), follow: false, moments: decided})).toBe(id('2'));
  expect(followTarget({markets: all, from: at(39), to: at(40), selectedId: id('2'), follow: true, moments: decided})).toBe(id('2'));
  expect(followTarget({markets: all, from: at(37), to: at(38), selectedId: id('2'), follow: true})).toBe(id('2'));
  // Births still win, with Q12 equalizer priority.
  expect(followTarget({markets: all, from: at(60), to: at(70), selectedId: id('2'), follow: true, moments: decided})).toBe(id('4'));
  // The main market itself finishing at FT keeps it selected.
  expect(followTarget({markets: all, from: at(89), to: at(90, 'post'), selectedId: id('9'), follow: true, moments: []})).toBe(id('9'));
});
