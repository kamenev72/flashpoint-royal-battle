// Countdown on chain time (FP-066 Q2 default: a battle-local composition of existing DS3 tokens).
// mm:ss from the extrapolated Clock sysvar, never the wall clock alone; one-shot setTimeout at
// the next whole chain second, never setInterval (DS3 MatchClock rule); STALE instead of a
// number when the source is stale; never negative. The visible digits are a timer (not live)
// whose name already holds the label, so the visible label is hidden from screen readers; a
// separate polite region speaks only at 30 and 10 seconds left.
import {useEffect, useState} from 'react';
import {chainNowMs, formatCountdown, msToNextSecond, remainingMs} from '../model/chain-clock';
import type {ChainClock} from '../source/types';

/**
 * Wall time for this render; re-renders at the next whole chain second of `clock` with a
 * one-shot timer that is re-armed after every render. No clock (or a stale one): no timer.
 */
export function useChainNow(clock: ChainClock | null): number {
  const [, setTick] = useState(0);
  const now = Date.now();
  useEffect(() => {
    if (!clock) return;
    const id = setTimeout(() => setTick(t => t + 1), msToNextSecond(clock, Date.now()));
    return () => clearTimeout(id);
  });
  return now;
}

/** Spoken milestone for `ms` left: only crossing 30 s and 10 s changes it. */
export function countdownMilestone(ms: number): string {
  const s = Math.ceil(Math.max(0, ms) / 1000);
  if (s === 0) return '';
  if (s <= 10) return '10 seconds left';
  if (s <= 30) return '30 seconds left';
  return '';
}

/** "1 minute 5 seconds" for the timer's accessible name. */
function spoken(ms: number): string {
  const total = Math.ceil(Math.max(0, ms) / 1000), m = Math.floor(total / 60), s = total % 60;
  const parts = [m > 0 ? `${m} ${m === 1 ? 'minute' : 'minutes'}` : '', `${s} ${s === 1 ? 'second' : 'seconds'}`].filter(Boolean);
  return parts.join(' ');
}

export type CountdownProps = Readonly<{
  /** Unix seconds (chain time) the countdown runs to. */
  deadline: bigint;
  clock: ChainClock;
  stale: boolean;
  label: string;
  /** Names the countdown in the spoken milestones, e.g. `Round 2`. */
  name?: string;
  size?: 'md' | 'lg';
}>;

export function Countdown({deadline, clock, stale, label, name, size = 'md'}: CountdownProps) {
  const now = useChainNow(stale ? null : clock);
  const left = remainingMs(deadline, chainNowMs(clock, now));
  const milestone = stale ? '' : countdownMilestone(left);
  return <span className="battle-countdown" data-size={size} data-urgent={!stale && left <= 10_000 ? 'true' : undefined}>
    <span className="battle-countdown-label" aria-hidden={stale ? undefined : 'true'}>{label}</span>
    {stale
      ? <span className="battle-countdown-value" data-stale="true">STALE</span>
      : <span className="battle-countdown-value" role="timer" aria-label={`${label} ${spoken(left)}`}>{formatCountdown(left)}</span>}
    <span className="ui-visually-hidden" aria-live="polite">{milestone && name ? `${name}: ${milestone}` : milestone}</span>
  </span>;
}
