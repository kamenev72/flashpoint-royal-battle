/** Synthetic geometry controls for the declared production collision fix. */
import {afterEach, expect, test, vi} from 'vitest';
import {act, cleanup, render} from '@testing-library/react';
import type {MarketsProjection} from '@flashpoint/client';
import raw from '../../../clients/ts/tests/fixtures/market-projection.json';
import {MatchTimeline} from '../src/markets/match-timeline';
import {marketDisplay} from '../src/display/teams';

afterEach(() => {cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals();});
function fixture() {
  const p = structuredClone(raw) as MarketsProjection;
  p.freshness = 'fresh'; p.finalized_current = true;
  p.match = {period: 'second_half', clock_ms: '3300000', score: [1, 1], timeline: [
    {side: 1, period: 1, clock_ms: '0', confirmed: true, valid: true},
    {side: 2, period: 2, clock_ms: '3240000', confirmed: true, valid: true},
  ], healthy: true, var_active: false};
  for (const row of p.markets) {row.original_terms.question.period = 2; row.original_terms.opening_clock_ms = '3000000'; row.observed!.status = 'open';}
  return p;
}
function view(p: MarketsProjection, title = 'In this match') {
  return <MatchTimeline match={p.match} projection={p} rows={p.markets} selected={p.markets[0]} names={['Team 1', 'Team 2']} title={title} display={row => marketDisplay(row, {marketId: row.market_id, termsHash: row.terms_hash} as Parameters<typeof marketDisplay>[1])}/>;
}
const rect = (left: number, width: number, top = 0, height = 10) => ({left, right: left + width, top, bottom: top + height, width, height, x: left, y: top, toJSON() {return {};}}) as DOMRect;
function geometry(log?: string[], width = () => 358) {
  return vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function(this: HTMLElement) {
    log?.push('read');
    if (this.classList.contains('ds3-mtl')) return rect(0, width(), 0, 120);
    if (this.classList.contains('ds3-mtl-nowl')) return rect(140, 40, 38);
    if (this.classList.contains('ds3-mtl-tk')) return this.textContent === 'HT' ? rect(172, 14, 40) : rect(0, 14, 40);
    if (this.classList.contains('ds3-mtl-gl')) return rect(0, 48);
    return rect(0, 0);
  });
}
function animationFrames() {
  const frames = new Map<number, FrameRequestCallback>(); let seq = 0;
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {frames.set(++seq, cb); return seq;});
  vi.stubGlobal('cancelAnimationFrame', (id: number) => frames.delete(id));
  const flush = () => act(() => {const pending = [...frames]; frames.clear(); for (const [, callback] of pending) callback(16);});
  return {frames, flush};
}
test('axis collisions measure only on changed geometry or labels, never unrelated renders', () => {
  const {frames, flush} = animationFrames(), reads = geometry(), p = fixture(), ui = render(view(p));
  expect(reads).not.toHaveBeenCalled(); expect(frames.size).toBe(1); flush();
  reads.mockClear(); ui.rerender(view(p, 'Other heading'));
  expect(reads).not.toHaveBeenCalled(); expect(frames.size).toBe(0);
  p.match!.clock_ms = '3360000'; ui.rerender(view(p));
  expect(reads).not.toHaveBeenCalled(); expect(frames.size).toBe(1);
  flush(); expect(reads.mock.calls.length).toBeGreaterThan(0);
});
test('axis collision reads precede all writes and unchanged attributes are not rewritten', () => {
  const {flush} = animationFrames();
  const log: string[] = []; geometry(log);
  const original = Element.prototype.toggleAttribute;
  const writes = vi.spyOn(Element.prototype, 'toggleAttribute').mockImplementation(function(this: Element, name: string, force?: boolean) {log.push('write'); return original.call(this, name, force);});
  const p = fixture(), ui = render(view(p)); flush();
  expect(log.lastIndexOf('read')).toBeLessThan(log.indexOf('write'));
  writes.mockClear(); p.match!.clock_ms = '3360000'; ui.rerender(view(p));
  expect(writes).not.toHaveBeenCalled(); flush(); expect(writes).not.toHaveBeenCalled();
});
test('one observer survives five renders, coalesces three resizes and disconnects once', () => {
  let width = 358, callback: ResizeObserverCallback | undefined;
  const disconnect = vi.fn(), observe = vi.fn(), construct = vi.fn();
  class Observer {
    constructor(cb: ResizeObserverCallback) {construct(); callback = cb;}
    observe = observe; unobserve = vi.fn(); disconnect = disconnect;
  }
  vi.stubGlobal('ResizeObserver', Observer);
  const frames = new Map<number, FrameRequestCallback>(); let seq = 0;
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {frames.set(++seq, cb); return seq;});
  vi.stubGlobal('cancelAnimationFrame', (id: number) => frames.delete(id));
  const reads = geometry(undefined, () => width), p = fixture(), ui = render(view(p));
  act(() => {const pending = [...frames]; frames.clear(); for (const [, cb] of pending) cb(16);});
  for (let i = 0; i < 5; i++) ui.rerender(view(p, `Heading ${i}`));
  expect(construct).toHaveBeenCalledTimes(1);
  reads.mockClear(); width = 400;
  const emit = () => callback!([{contentRect: {width}} as ResizeObserverEntry], {} as ResizeObserver);
  act(() => {emit(); emit(); emit();}); expect(frames.size).toBe(1); expect(reads).not.toHaveBeenCalled();
  act(() => {const pending = [...frames]; frames.clear(); for (const [, cb] of pending) cb(16);});
  expect(reads.mock.calls.length).toBeGreaterThan(0);
  reads.mockClear(); act(emit); expect(frames.size).toBe(0); expect(reads).not.toHaveBeenCalled();
  ui.unmount(); expect(disconnect).toHaveBeenCalledTimes(1);
});
test('changed keys coalesce the newest geometry and unmount cancels an unmeasured frame', () => {
  const {frames, flush} = animationFrames(), reads = geometry(), p = fixture(), ui = render(view(p));
  flush(); reads.mockClear();
  p.match!.clock_ms = '3360000'; ui.rerender(view(p));
  p.match!.clock_ms = '3420000'; ui.rerender(view(p));
  expect(frames.size).toBe(1); expect(reads).not.toHaveBeenCalled();
  flush(); expect(reads.mock.calls.length).toBeGreaterThan(0);
  p.match!.clock_ms = '3480000'; ui.rerender(view(p));
  expect(frames.size).toBe(1); ui.unmount(); expect(frames.size).toBe(0);
  reads.mockClear(); flush(); expect(reads).not.toHaveBeenCalled();
});
