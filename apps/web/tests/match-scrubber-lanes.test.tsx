import {afterEach, beforeEach, expect, test, vi} from 'vitest';
import {act, cleanup, fireEvent, render, screen} from '@testing-library/react';
import {MatchScrubber, isMainLane, laneRowMap, laneStateAt, shortOutcome} from '../src/markets/match-scrubber';
import type {MatchLane} from '../src/markets/match-timeline';
import type {ScrubLane} from '../src/markets/scrub-model';
import {createIllustrativeTimeControl, ILLUSTRATIVE_MARKETS, ILLUSTRATIVE_MOMENTS} from '../e2e/fixtures/scrub-illustrative-control';
const rect = {left: 100, right: 1000, top: 0, bottom: 80, width: 900, height: 80, x: 100, y: 0, toJSON() {return {};}} as DOMRect;
beforeEach(() => {
  vi.stubGlobal('requestAnimationFrame', () => 1); vi.stubGlobal('cancelAnimationFrame', () => undefined);
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(rect);
});
afterEach(() => {cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals();});
const [eqB, ng1, eqA] = ILLUSTRATIVE_MARKETS.map(m => m.marketId);
// Only the fields the scrubber reads; the projection says the 1H equalizer resolved "Yes".
const resolved = [{id: eqB, status: 'resolved', winner: {index: 0, label: 'Yes', role: 'yes'}}, {id: ng1, status: 'void', winner: null}] as unknown as MatchLane[];
function mount(minute: number, onSelect = vi.fn(), held = false) {
  const control = createIllustrativeTimeControl({minute, held});
  const ui = render(<MatchScrubber control={control} names={['Team A', 'Team B']} lanes={resolved} onSelect={onSelect}/>);
  return {control, ui, onSelect};
}
test('born lanes are 24px buttons that select through onSelect; future lanes have no target', () => {
  const {onSelect, ui} = mount(30);
  const buttons = [...ui.container.querySelectorAll<HTMLButtonElement>('.ds35-lane-hit')];
  expect(buttons.map(b => b.dataset.marketId)).toEqual([eqB, ng1]);
  expect(ui.container.querySelector(`[data-market-id="${eqA}"]`)).toBeNull();
  const lane = screen.getByRole('button', {name: 'Team B equalize · 1H · Open'});
  fireEvent.pointerDown(lane); fireEvent.click(lane);
  expect(onSelect).toHaveBeenCalledWith(eqB);
  expect(ui.container.querySelector('.ds35-scrub-base [data-state=future]')).toBeNull();
});
test('settled labels appear only once the settle is at or before the scrubber time', () => {
  const {ui, control} = mount(40);
  expect(ui.container.querySelector('.ds35-scrub-settle-l')).toBeNull();
  expect(document.body.textContent).not.toContain('✓ Yes');
  act(() => control.set({minute: 50}));
  const labels = [...ui.container.querySelectorAll('.ds35-scrub-settle-l')].map(e => e.textContent);
  expect(labels).toEqual(['Yes', 'Void']);
  expect(screen.getByRole('button', {name: 'Team B equalize · 1H · ✓ Yes'}).getAttribute('data-outcome-role')).toBe('yes');
  expect(screen.getByRole('button', {name: 'Next goal · 1H · Void'})).toBeTruthy();
});
test('selected lane is marked current and held disables lane targets', () => {
  const {ui} = mount(30, vi.fn(), true);
  for (const button of ui.container.querySelectorAll<HTMLButtonElement>('.ds35-lane-hit')) expect(button.disabled).toBe(true);
  cleanup();
  const control = createIllustrativeTimeControl({minute: 30, selectedMarketId: ng1});
  const view = render(<MatchScrubber control={control} names={['Team A', 'Team B']} onSelect={vi.fn()}/>);
  expect(view.container.querySelector(`.ds35-lane-hit[data-market-id="${ng1}"]`)?.getAttribute('aria-current')).toBe('true');
});
test('without onSelect the production-shaped scrubber renders no lane targets', () => {
  const control = createIllustrativeTimeControl({minute: 30});
  const ui = render(<MatchScrubber control={control} names={['Team A', 'Team B']}/>);
  expect(ui.container.querySelector('.ds35-lane-hit')).toBeNull();
});
test('same-stop future entry marker and key moment stay neutral until its tick', () => {
  const control = createIllustrativeTimeControl({minute: 30, moments: [...ILLUSTRATIVE_MOMENTS, {id: 'entry-tick4', kind: 'entry', at: {minute: 30, sub: 'post'}, tick: 4, marketId: eqB!, entryId: 'buy-tick4', outcomeIndex: 0, outcomeLabel: 'Yes', role: 'yes'}]});
  control.set({tick: 0});const ui = render(<MatchScrubber control={control} names={['Team A', 'Team B']}/>);
  expect(ui.container.querySelector('.ds35-scrub-entry')).toBeNull();
  expect(ui.container.querySelector('[aria-label="Key moments"]')?.textContent).not.toContain('Your entry · Yes');
  act(() => control.set({tick: 4}));
  expect(ui.container.querySelector('.ds35-scrub-entry')?.getAttribute('data-outcome-role')).toBe('yes');
  expect(ui.container.querySelector('[aria-label="Key moments"]')?.textContent).toContain('Your entry · Yes');
  act(() => control.set({dragging: true}));
  expect(ui.container.querySelector('.ds35-scrub-entry')).toBeNull();
  expect(ui.container.querySelector('[aria-label="Key moments"]')?.textContent).not.toContain('Your entry · Yes');
  act(() => control.set({dragging: false, tick: 8}));
  expect(ui.container.querySelector('.ds35-scrub-entry')).toBeNull();
  expect(ui.container.querySelector('[aria-label="Key moments"]')?.textContent).not.toContain('Your entry · Yes');
});
test('main whole-match lane is detected by window, moved to the top row, and short outcomes abbreviate teams', () => {
  const lane = (marketId: string, row: number, start: number, end: number, family = 'next_goal'): ScrubLane => ({marketId, row, start, end, startRank: start, endRank: end, segments: [{from: 0, to: 100, state: 'open', fromRank: start}], family, question: 'q', birthId: 'b' + marketId} as unknown as ScrubLane);
  const lanes = [lane('a', 0, 31, 50), lane('b', 1, 31, 50), lane('main', 2, 0, 100)];
  expect(isMainLane(lanes[2]!)).toBe(true); expect(isMainLane(lane('w', 0, 10, 100, 'match_winner'))).toBe(true); expect(isMainLane(lanes[0]!)).toBe(false);
  const row = laneRowMap(lanes); expect([row(0), row(1), row(2)]).toEqual([1, 2, 0]);
  expect(laneStateAt(lanes[0]!, 10, undefined)).toBe('future'); expect(laneStateAt(lanes[0]!, 40, undefined)).toBe('open'); expect(laneStateAt(lanes[0]!, 50, 50)).toBe('settled');
  expect(shortOutcome('Argentina', ['England', 'Argentina'])).toBe('ARG'); expect(shortOutcome('Yes', ['England', 'Argentina'])).toBe('Yes');
});
test('a match_winner birth is kept by scrubGeometry as the KO→FT base lane', async () => {
  const {scrubGeometry} = await import('../src/markets/scrub-model');
  const at = (minute: number) => ({minute, sub: null}) as const;
  const geometry = scrubGeometry([
    {id: 'ko', kind: 'kickoff', at: {minute: 0, sub: 'pre'}},
    {id: 'birth-mw', kind: 'birth', at: {minute: 0, sub: 'post'}, marketId: 'mw', family: 'match_winner' as never, period: 2, followRank: 0, question: 'Who wins?'},
    {id: 'settle-mw', kind: 'settle', at: {minute: 90, sub: 'post'}, marketId: 'mw'},
    {id: 'ft', kind: 'full_time', at: {minute: 90, sub: 'post'}},
    {id: 'g', kind: 'goal', at: at(28), side: 1, score: [1, 0], valid: true, review: null},
  ]);
  const lane = geometry.lanes.find(l => l.marketId === 'mw');
  expect(lane).toBeTruthy(); expect(isMainLane(lane!)).toBe(true); expect(laneRowMap(geometry.lanes)(lane!.row)).toBe(0);
});
