// The MODEL arena's director and numbers (FP-066 steps 8-9). The arena drives the MODEL source on its
// own virtual clock (`timers: null`, `advance()`), so the scripted match plays at a watchable pace: slow
// while a pick window is open (slower still when two questions share it), a short hold after each answer,
// fast between events, stopped in a full lobby until Start match replay. Pure functions, tested in
// tests/battle-arena.test.tsx.
import type {LiveFocus, UiKind} from '../model/screen-state';

/** Chain milliseconds per wall millisecond for each phase (before the 1x/2x control). */
export const PACE = Object.freeze({
  lobby: 3,
  /** A window the player can still act on: its 12 pickable chain seconds become 10 wall seconds. */
  decide: 1.2,
  /** The same window in autoplay, where nobody picks: about 5 wall seconds. */
  watch: 2.4,
  /** A window is open but the player has nothing left to do in it. */
  window: 7,
  /** Between events, half time and after full time. */
  gap: 30,
  /** Holds after an answer, a goal or a knock-out, so the reveal animates. */
  hold: 0.12,
});

/** Wall milliseconds of each hold. */
export const HOLD_MS = Object.freeze({answer: 2400, goal: 1300, out: 1800, whistle: 1100});

export type PaceInput = Readonly<{
  kind: UiKind;
  focus: LiveFocus | null;
  /** An out player with the piggy bank can still answer an open round. */
  boostAnswerable: boolean;
  /** Open rounds the player can still act on: two questions on one goal share the time, so it runs half as fast. */
  pickable: number;
  /** The lobby is full and waits for the Start match replay button. */
  waiting: boolean;
  autoplay: boolean;
  holding: boolean;
  paused: boolean;
  speed: number;
}>;

export function pace(p: PaceInput): number {
  if (p.paused || p.waiting) return 0;
  if (p.holding) return PACE.hold;
  let base: number;
  switch (p.kind) {
    case 'loading': case 'not_joined': case 'joining': case 'joined_waiting': case 'awaiting_start': case 'join_closed':
      base = PACE.lobby;
      break;
    case 'live':
      if (p.focus === 'round_open' || p.boostAnswerable) base = (p.autoplay ? PACE.watch : PACE.decide) / Math.max(1, p.pickable);
      else if (p.focus === 'round_closing' || p.focus === 'pick_sending' || p.focus === 'pick_locked' || p.focus === 'watching' || p.focus === 'out') base = PACE.window;
      else base = PACE.gap;
      break;
    case 'final_claim': case 'final_out': case 'final_watch': case 'final_claimed': case 'cancelled':
      // Settled: the clock stops and the arena stops re-rendering.
      return 0;
    default:
      base = PACE.gap;
  }
  return base * p.speed;
}

/**
 * What one ticket would pay if the battle ended now, over what it cost: pot / alive tickets / ticket
 * price (the seat plus its piggy-bank share), in hundredths (500 = x5.00). Null before anyone holds a
 * ticket or once nobody is alive. Integer micro USDC in, integer out: no float on money.
 */
export function multiplierX100(pot: bigint, aliveTickets: number, ticketMicro: bigint): bigint | null {
  if (aliveTickets <= 0 || ticketMicro <= 0n || pot <= 0n) return null;
  return (pot * 100n) / (BigInt(aliveTickets) * ticketMicro);
}

export function formatX(x100: bigint | null): string {
  if (x100 === null) return '×—';
  const whole = x100 / 100n, cents = x100 % 100n;
  return whole >= 10n ? `×${whole}` : `×${whole}.${(cents / 10n).toString()}`;
}

/** Whole dollars and cents of micro USDC, rounded toward zero: `$315.00`, `−$1.23`. */
export function dollars(micro: bigint | number): string {
  const raw = typeof micro === 'bigint' ? micro : BigInt(Math.trunc(micro));
  if (raw < 0n) return '\u2212' + dollars(-raw);
  const m = raw;
  const cents = m / 10_000n;
  return `$${(cents / 100n).toString().replace(/\B(?=(\d{3})+(?!\d))/g, ',')}.${(cents % 100n).toString().padStart(2, '0')}`;
}

/** Match clock (journal seconds, H2 absolute from 2700) at chain second `t`, from the event schedule. */
export function matchClockAt(t: number, eventsChain: readonly number[], eventsClock: readonly number[]): number {
  if (eventsChain.length === 0 || t <= eventsChain[0]!) return eventsClock[0] ?? 0;
  for (let i = 1; i < eventsChain.length; i += 1) {
    const t0 = eventsChain[i - 1]!, t1 = eventsChain[i]!;
    if (t < t1) {
      const c0 = eventsClock[i - 1]!, c1 = eventsClock[i]!;
      return t1 === t0 ? c1 : c0 + ((c1 - c0) * (t - t0)) / (t1 - t0);
    }
  }
  return eventsClock[eventsClock.length - 1]!;
}

/** Whole match minutes, `12′`, never past `90′`. */
export function minuteText(clockS: number): string {
  return `${Math.min(90, Math.floor(clockS / 60))}′`;
}

/** The demo wallet can pay for `tickets` tickets of `ticketMicro` from `balanceMicro`. */
export function canAfford(balanceMicro: bigint, tickets: number, ticketMicro: bigint): boolean {
  return tickets >= 1 && balanceMicro >= ticketMicro * BigInt(tickets);
}
