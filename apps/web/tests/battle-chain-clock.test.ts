import {describe, expect, it} from 'vitest';
import {chainNowMs, chainNowS, chainOffsetMs, formatCountdown, isStale, msToNextSecond, observeClock, pickable, PICK_GUARD_S, remainingMs, STALE_AFTER_MS} from '../src/battle/model/chain-clock';

const UNIX = 1_700_000_000n;

describe('chain clock', () => {
  it('takes half the round trip off the response time and keeps a fixed offset', () => {
    const clock = observeClock(UNIX, 5n, 10_000, 10_400);
    expect(clock.observedAtMs).toBe(10_200);
    expect(chainOffsetMs(clock)).toBe(1_700_000_000_000 - 10_200);
    expect(chainNowMs(clock, 10_200)).toBe(1_700_000_000_000);
    expect(chainNowMs(clock, 12_700)).toBe(1_700_000_002_500);
    expect(chainNowS(clock, 12_700)).toBe(1_700_000_002);
    expect(() => observeClock(UNIX, 5n, 10_400, 10_000)).toThrow(RangeError);
  });

  it('MODEL clocks run at their rate; a bad rate is refused', () => {
    const fast = {unix: UNIX, slot: 0n, observedAtMs: 0, rate: 10};
    expect(chainNowMs(fast, 1_000)).toBe(1_700_000_010_000);
    expect(() => chainNowMs({...fast, rate: 0}, 0)).toThrow(RangeError);
    expect(() => chainNowMs({...fast, rate: Number.NaN}, 0)).toThrow(RangeError);
  });

  it('countdown never goes negative and the 3 s guard closes picks before window_end', () => {
    const end = UNIX + 60n, endMs = Number(end) * 1000;
    expect(PICK_GUARD_S).toBe(3);
    expect(remainingMs(end, endMs + 5_000)).toBe(0);
    expect(remainingMs(end, endMs - 1_500)).toBe(1_500);
    expect(pickable(end, endMs - 3_001)).toBe(true);
    expect(pickable(end, endMs - 3_000)).toBe(false);
    expect(pickable(end, endMs - 1)).toBe(false);
    expect(pickable(end, endMs - 1, 0)).toBe(true);
    expect(pickable(end, endMs, 0)).toBe(false);
    expect(() => pickable(end, endMs, -1)).toThrow(RangeError);
  });

  it('formats mm:ss rounding up, so 00:00 shows only at the deadline', () => {
    expect([0, -500, 1, 999, 1_000, 59_001, 60_000, 61_000, 600_000].map(formatCountdown)).toEqual(['00:00', '00:00', '00:01', '00:01', '00:01', '01:00', '01:00', '01:01', '10:00']);
  });

  it('stale after 10 s without a successful read', () => {
    expect(STALE_AFTER_MS).toBe(10_000);
    expect(isStale(0, 10_000)).toBe(false);
    expect(isStale(0, 10_001)).toBe(true);
  });

  it('schedules the next render at the next whole chain second', () => {
    const clock = {unix: UNIX, slot: 0n, observedAtMs: 0};
    expect(msToNextSecond(clock, 0)).toBe(1_000);
    expect(msToNextSecond(clock, 250)).toBe(750);
    expect(msToNextSecond(clock, 999.5)).toBe(1);
    expect(msToNextSecond({...clock, rate: 10}, 25)).toBe(75);
  });
});
