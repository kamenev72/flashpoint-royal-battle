import {afterEach, beforeEach, expect, test, vi} from 'vitest';
import {act, cleanup, fireEvent, render, screen} from '@testing-library/react';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {MatchScrubber} from '../src/markets/match-scrubber';
import {createIllustrativeTimeControl} from '../e2e/fixtures/scrub-illustrative-control';
import type {TimeAt} from '../src/markets/time-control';
const rect = {left: 100, right: 1000, top: 0, bottom: 80, width: 900, height: 80, x: 100, y: 0, toJSON() {return {};}} as DOMRect;
let frames: Map<number, FrameRequestCallback>, seq: number;
beforeEach(() => {
  frames = new Map(); seq = 0;
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {frames.set(++seq, cb); return seq;});
  vi.stubGlobal('cancelAnimationFrame', (id: number) => frames.delete(id));
  class Pointer extends MouseEvent {pointerId: number; isPrimary: boolean; pointerType: string;
    constructor(type: string, init: PointerEventInit = {}) {super(type, init); this.pointerId = init.pointerId ?? 1; this.isPrimary = init.isPrimary ?? true; this.pointerType = init.pointerType ?? 'mouse';}
  }
  vi.stubGlobal('PointerEvent', Pointer);
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(rect);
});
afterEach(() => {cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals();});
const flush = () => act(() => {const pending = [...frames]; frames.clear(); pending.forEach(([, cb]) => cb(16));});
function mount(initial: Parameters<typeof createIllustrativeTimeControl>[0] = {minute: 30}) {
  const control = createIllustrativeTimeControl(initial), seek = vi.spyOn(control, 'seek');
  const ui = render(<MatchScrubber control={control} names={['Team A', 'Team B']}/>);
  const slider = screen.getByRole('slider', {name: 'Match minute'}), track = ui.container.querySelector('.ds35-scrub-track') as HTMLElement;
  return {control, seek, ui, slider, track};
}
function pointer(target: Element, type: string, x: number, extra: PointerEventInit = {}) {fireEvent(target, new PointerEvent(type, {bubbles: true, cancelable: true, clientX: x, pointerId: 1, isPrimary: true, pointerType: 'mouse', ...extra}));}
test('APG slider reads frame valuetext and owns only element-local transform properties', () => {
  const {slider, ui, control} = mount();
  expect(slider.getAttribute('aria-valuemin')).toBe('0'); expect(slider.getAttribute('aria-valuemax')).toBe('90'); expect(slider.getAttribute('aria-valuenow')).toBe('30');
  expect(slider.getAttribute('aria-valuetext')).toContain('30′, 1st half'); expect(slider.getAttribute('aria-valuetext')).toContain('Team A 1–0 Team B');
  const carriage = ui.container.querySelector('.ds35-scrub-carriage') as HTMLElement;
  expect(carriage.style.getPropertyValue('--scr-x')).toBe('33.333'); expect(carriage.style.left).toBe('');
  expect(carriage.querySelector('.ds35-scrub-label')!.compareDocumentPosition(slider) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  act(() => control.set({minute: 31})); expect(carriage.style.getPropertyValue('--scr-x')).toBe('34.444');
});
test.each([['ArrowRight', 31, undefined], ['PageUp', 45, 'post'], ['PageDown', 15, undefined], ['Home', 0, 'pre'], ['End', 90, 'post']] as const)('%s commits APG target', (key, minute, sub) => {
  const {slider, seek} = mount(); fireEvent.keyDown(slider, {key});
  expect(seek).toHaveBeenLastCalledWith(minute, sub ? {phase: 'commit', sub} : {phase: 'commit'});
});
test('event arrows visit pre/post; domain ends and modified or unrelated keys are ignored', () => {
  const {slider, seek, control} = mount({minute: 28, sub: 'pre'});
  fireEvent.keyDown(slider, {key: 'ArrowRight'}); expect(seek).toHaveBeenLastCalledWith(28, {phase: 'commit', sub: 'post'});
  seek.mockClear(); act(() => control.set({minute: 90, sub: 'post'}));
  for (const key of ['ArrowRight', 'End', 'Enter', ' ', 'Tab', 'a']) fireEvent.keyDown(slider, {key});
  fireEvent.keyDown(slider, {key: 'ArrowLeft', ctrlKey: true}); expect(seek).not.toHaveBeenCalled();
});
test('track click seeks synchronously, focuses the thumb and commits once on release', () => {
  const {track, slider, seek} = mount(); const capture = vi.fn(), release = vi.fn(); track.setPointerCapture = capture; track.releasePointerCapture = release;
  pointer(track, 'pointerdown', 700); expect(seek).toHaveBeenLastCalledWith(60, {phase: 'drag'}); expect(capture).toHaveBeenCalledWith(1); expect(document.activeElement).toBe(slider);
  pointer(track, 'pointerup', 700); pointer(track, 'lostpointercapture', 700);
  expect(seek.mock.calls.filter(([, options]) => options.phase === 'commit')).toHaveLength(1); expect(release).toHaveBeenCalledWith(1); expect(track.hasAttribute('data-dragging')).toBe(false);
});
test('moves coalesce to one seek per rAF; gesture geometry is measured once', () => {
  const {track, seek} = mount(); flush(); const reads = vi.mocked(HTMLElement.prototype.getBoundingClientRect); reads.mockClear();
  pointer(track, 'pointerdown', 400); for (let i = 0; i < 6; i++) pointer(track, 'pointermove', 500 + i * 20); expect(seek).toHaveBeenCalledTimes(1);
  flush(); expect(seek).toHaveBeenCalledTimes(2); expect(seek).toHaveBeenLastCalledWith(50, {phase: 'drag'});
  expect(reads.mock.instances.filter(e => (e as HTMLElement).classList.contains('ds35-scrub-rail'))).toHaveLength(1);
  pointer(track, 'pointerup', 600); expect(reads.mock.instances.filter(e => (e as HTMLElement).classList.contains('ds35-scrub-rail'))).toHaveLength(1);
  expect(frames.size).toBe(1); flush(); expect(reads.mock.instances.filter(e => (e as HTMLElement).classList.contains('ds35-scrub-rail'))).toHaveLength(2);
});
test('physical movement inside a magnetic stop refreshes the drag hold without another frame change', () => {
  const {track, seek} = mount();
  pointer(track, 'pointerdown', 386); expect(seek).toHaveBeenLastCalledWith(28, {phase: 'drag', sub: 'post'});
  // The pointer may move away and back inside one rAF; motion still restarts the hold.
  pointer(track, 'pointermove', 388); pointer(track, 'pointermove', 386); flush();
  expect(seek.mock.calls.filter(([, options]) => options.phase === 'drag')).toEqual([
    [28, {phase: 'drag', sub: 'post'}], [28, {phase: 'drag', sub: 'post'}],
  ]);
  pointer(track, 'pointermove', 386); flush();
  expect(seek.mock.calls.filter(([, options]) => options.phase === 'drag')).toHaveLength(2);
});
test('release uses its own Shift modifier to bypass a magnetic snap', () => {
  const {track, seek} = mount(); pointer(track, 'pointerdown', 386); expect(seek).toHaveBeenLastCalledWith(28, {phase: 'drag', sub: 'post'});
  expect(track.hasAttribute('data-snapped')).toBe(true); pointer(track, 'pointerup', 386, {shiftKey: true}); expect(seek).toHaveBeenLastCalledWith(29, {phase: 'commit'});
});
test('secondary, nonprimary and concurrent pointers do not replace the active gesture', () => {
  const {track, seek} = mount(); pointer(track, 'pointerdown', 700, {button: 2}); pointer(track, 'pointerdown', 700, {isPrimary: false}); expect(seek).not.toHaveBeenCalled();
  pointer(track, 'pointerdown', 700); pointer(track, 'pointerdown', 800, {pointerId: 2}); expect(seek).toHaveBeenCalledTimes(1);
});
test.each(['pointercancel', 'lostpointercapture', 'blur', 'unmount', 'held'] as const)('%s commits the last drag value exactly once', kind => {
  const {track, seek, ui, control} = mount(); flush(); pointer(track, 'pointerdown', 600);
  if (kind === 'unmount') ui.unmount(); else if (kind === 'blur') fireEvent.blur(window); else if (kind === 'held') act(() => control.set({held: true})); else pointer(track, kind, 600);
  expect(seek.mock.calls.filter(([, options]) => options.phase === 'commit')).toEqual([[50, {phase: 'commit'}]]);
  expect(frames.size).toBe(kind === 'unmount' ? 0 : 1); flush(); expect(frames.size).toBe(0);
});
test('Escape restores the exact pre-drag position and playback pauses before seeking', () => {
  const {track, slider, seek, control} = mount({minute: 28, sub: 'pre', playing: true}); const pause = vi.spyOn(control, 'pause');
  pointer(track, 'pointerdown', 600); expect(pause.mock.invocationCallOrder[0]).toBeLessThan(seek.mock.invocationCallOrder[0]!);
  fireEvent.keyDown(slider, {key: 'Escape'}); expect(seek).toHaveBeenLastCalledWith(28, {phase: 'commit', sub: 'pre'});
});
test('held control disables all controls and announces the purchase hold', () => {
  const {slider, track, seek} = mount({minute: 30, held: true});
  expect(slider.getAttribute('aria-disabled')).toBe('true'); expect(screen.getByText('Finishing your MODEL buy')).toBeTruthy();
  pointer(track, 'pointerdown', 700); fireEvent.keyDown(slider, {key: 'ArrowRight'}); expect(seek).not.toHaveBeenCalled();
  for (const button of screen.getAllByRole('button')) expect((button as HTMLButtonElement).disabled).toBe(true);
});
test('future disclosure stays generic across text, aria, title, data and hover surfaces', () => {
  const {ui, track, control} = mount({minute: 30});
  const surfaces = () => [...ui.container.querySelectorAll('*')].flatMap(e => [e.textContent ?? '', ...[...e.attributes].filter(a => a.name === 'title' || a.name.startsWith('aria-') || a.name.startsWith('data-')).map(a => a.value)]).join('|');
  expect(surfaces()).not.toMatch(/Goal Team B|1–1|1–2|2–2|Will Team A|Next goal in the second half/);
  expect(screen.getByRole('button', {name: 'Next key moment'})).toBeTruthy();
  pointer(track, 'pointerenter', 480); pointer(track, 'pointermove', 480); flush(); expect(ui.container.querySelector('.ds35-scrub-hover')!.textContent).toBe('38′');
  expect(surfaces()).not.toContain('Goal Team B');
  act(() => control.set({minute: 10, sub: null}));
  expect(ui.container.querySelectorAll('.ds35-scrub-base .ds35-scrub-lane')).toHaveLength(0); expect(ui.container.querySelector('[data-state="paused"]')).toBeNull();
});
test('controls expose play, speed, previous and next actions without another primary', () => {
  const {control} = mount(); const step = vi.spyOn(control, 'stepMoment'), play = vi.spyOn(control, 'play'), speed = vi.spyOn(control, 'setSpeed');
  fireEvent.click(screen.getByRole('button', {name: /^Previous key moment/})); expect(step).toHaveBeenCalledWith(-1);
  fireEvent.click(screen.getByRole('button', {name: 'Play replay'})); expect(play).toHaveBeenCalled();
  fireEvent.click(screen.getByRole('button', {name: '4× speed'})); expect(speed).toHaveBeenCalledWith(4);
  expect(document.querySelector('.ds35-scrub .ui-button--primary')).toBeNull();
});
test('CSS keeps position transform-only, pointer mapping stable and reduced motion explicit', () => {
  const css = readFileSync(resolve(import.meta.dirname, '../src/styles/ds35-scrubber.css'), 'utf8');
  const carriage = css.match(/\.ds35-scrub-carriage\s*\{([^}]+)\}/)![1]!;
  expect(carriage).toContain('transform:translateX(calc(var(--scr-x) * 1cqi))'); expect(carriage).not.toContain('transition');
  expect(css).toContain('touch-action:pan-y'); expect(css).toContain('prefers-reduced-motion');
  expect(readFileSync(resolve(import.meta.dirname, '../src/styles/ds33.css'), 'utf8')).toContain("@import './ds35-scrubber.css'");
});
