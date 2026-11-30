/** FP-039 demo fixes (operator, 2026-10-14): named NEW cue, chip order with the main market first. Synthetic markets only. */
import {expect, test} from 'vitest';
import type {MatchMoment, ScriptMarket, TimeAt} from '../src/markets/time-control';
import {chipOrder, freshMarketCue, isMainMarket, marketShortLabel} from '../src/markets/scrub-model';
import {outcomeSplit} from '../src/markets/match-markets';
const at = (minute: number, sub: TimeAt['sub'] = null): TimeAt => ({minute, sub});
const id = (c: string) => c.repeat(64);
const market = (c: string, kind: string, period: 1 | 2, birth: TimeAt, end: TimeAt, followRank: 0 | 1, question: string) =>
  ({marketId: id(c), kind, period, birth, end, followRank, question, terms: {} as ScriptMarket['terms']}) as unknown as ScriptMarket;
const main = market('0', 'match_winner', 2, at(0, 'pre'), at(90, 'post'), 0, 'Who wins the match?');
const eq1 = market('1', 'equalizer', 1, at(28, 'post'), at(45, 'post'), 0, 'Will Argentina equalize before half-time?');
const ng1 = market('2', 'next_goal', 1, at(28, 'post'), at(45, 'post'), 1, 'Who scores next in the first half?');
const eq2 = market('3', 'equalizer', 2, at(68, 'post'), at(90, 'post'), 0, 'Will England equalize before full-time?');
const ng2 = market('4', 'next_goal', 2, at(68, 'post'), at(90, 'post'), 1, 'Who scores next in the second half?');
const markets = [main, eq1, ng1, eq2, ng2];
const settle = (m: ScriptMarket, when: TimeAt): MatchMoment => ({id: 'settle-' + m.marketId, kind: 'settle', at: when, marketId: m.marketId});

test('cue names the sibling born with the followed market and hides once it is selected or visited', () => {
  const request = {markets, moments: [] as MatchMoment[]};
  const cue = freshMarketCue({...request, at: at(30), selectedId: eq1.marketId});
  expect(cue?.marketId).toBe(ng1.marketId);
  expect(marketShortLabel(cue!)).toBe('Who scores next? 1H');
  expect(freshMarketCue({...request, at: at(30), selectedId: ng1.marketId})?.marketId).toBe(eq1.marketId);
  expect(freshMarketCue({...request, at: at(30), selectedId: eq1.marketId, seen: new Set([eq1.marketId, ng1.marketId])})).toBeNull();
});
test('two markets merely open in parallel never cue after the window; the main market never cues', () => {
  const request = {markets, moments: [] as MatchMoment[]};
  expect(freshMarketCue({...request, at: at(40), selectedId: eq1.marketId})).toBeNull();
  expect(freshMarketCue({...request, at: at(2), selectedId: null})).toBeNull();
  expect(freshMarketCue({...request, at: at(28, 'pre'), selectedId: main.marketId})).toBeNull();
  expect(freshMarketCue({...request, at: at(70), selectedId: eq2.marketId})?.marketId).toBe(ng2.marketId);
  expect(freshMarketCue({...request, at: at(70), selectedId: eq2.marketId, moments: [settle(ng2, at(69))]})).toBeNull();
});
test('short labels and main detection never depend on a hard-coded key', () => {
  expect(isMainMarket(main)).toBe(true);
  expect(isMainMarket({...main, kind: 'next_goal', birth: at(0), end: at(90, 'post')} as ScriptMarket)).toBe(true);
  expect(isMainMarket(eq2)).toBe(false);
  expect(marketShortLabel(main)).toBe('Who wins? · Full match');
  expect(marketShortLabel(eq1)).toBe('Argentina equalize? 1H');
  expect(marketShortLabel({...ng1, birth: at(0), end: at(45, 'post')})).toBe('Who scores first? 1H');
});
test('chips: main first, then open newest first, settled last', () => {
  const settled = new Set([eq1.marketId, ng1.marketId]);
  const order = chipOrder([eq1, ng1, eq2, ng2, main].map(m => ({market: m, settled: settled.has(m.marketId)}))).map(item => item.market.marketId);
  expect(order).toEqual([main.marketId, eq2.marketId, ng2.marketId, eq1.marketId, ng1.marketId]);
});
test('ratio bar uses the stored per-outcome pool split, else the multiple-implied split', () => {
  const Q64 = 1n << 64n;
  const pool = outcomeSplit({reserveR: 100n, totalGross: 0n, buyCount: 2n, outcomes: [{r: 75n, s: 1n, p: Q64}, {r: 25n, s: 1n, p: Q64}]}, new Map());
  expect(pool).toEqual({kind: 'pool', shares: [75, 25]});
  const implied = outcomeSplit({reserveR: 0n, totalGross: 0n, buyCount: 0n, outcomes: [{r: 0n, s: 0n, p: Q64}, {r: 0n, s: 0n, p: Q64}]}, new Map([[0, 20_000n], [1, 20_000n]]));
  expect(implied).toEqual({kind: 'implied', shares: [50, 50]});
  expect(outcomeSplit(null, new Map())).toBeNull();
});
