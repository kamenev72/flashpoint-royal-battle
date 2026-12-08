// FP-066 step 8: the MODEL arena (src/battle/arena): its pace, its numbers, and one whole scripted
// match driven the way the arena drives it (virtual clock, pace() per frame) from Play to full time.
import {createHash, webcrypto} from 'node:crypto';
import {cleanup, fireEvent, render, screen} from '@testing-library/react';
import {afterEach, describe, expect, it, vi} from 'vitest';
import {arenaView, BattleApp} from '../src/battle/battle-app';
import {createSession} from '../src/battle/arena/arena';
import {dollars, formatX, matchClockAt, minuteText, multiplierX100, pace, PACE, type PaceInput} from '../src/battle/arena/pace';
import {MODEL_JOURNAL} from '../src/battle/journals';
import {derive} from '../src/battle/model/screen-state';

// Unmount after each render: the arena's animation loop must not outlive the test environment.
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const base: PaceInput = {kind: 'live', focus: 'between_rounds', boostAnswerable: false, holding: false, paused: false, speed: 1};

describe('arena pace', () => {
  it('slows for a decision, speeds through gaps, holds, pauses and doubles', () => {
    expect(pace({...base, focus: 'round_open'})).toBe(PACE.decide);
    expect(pace({...base, focus: 'out', boostAnswerable: true})).toBe(PACE.decide);
    expect(pace({...base, focus: 'pick_locked'})).toBe(PACE.window);
    expect(pace({...base, focus: 'out'})).toBe(PACE.window);
    expect(pace({...base, focus: 'window_closed'})).toBe(PACE.gap);
    expect(pace({...base, kind: 'joined_waiting', focus: null})).toBe(PACE.lobby);
    expect(pace({...base, kind: 'ended', focus: null})).toBe(PACE.gap);
    expect([pace({...base, kind: 'final_claim', focus: null}), pace({...base, kind: 'final_out', focus: null}), pace({...base, kind: 'final_claimed', focus: null})]).toEqual([0, 0, 0]);
    expect(pace({...base, focus: 'round_open', holding: true})).toBe(PACE.hold);
    expect(pace({...base, focus: 'round_open', holding: true, paused: true})).toBe(0);
    expect(pace({...base, focus: 'round_open', speed: 2})).toBe(2 * PACE.decide);
  });
});

describe('arena numbers', () => {
  it('the multiplier is pot / alive tickets / ticket price, in integer hundredths', () => {
    expect(multiplierX100(315_000_000n, 35, 9_000_000n)).toBe(100n);
    expect(multiplierX100(308_700_000n, 7, 9_000_000n)).toBe(490n);
    expect(multiplierX100(290_545_971n, 2, 9_000_000n)).toBe(1614n);
    expect([multiplierX100(0n, 3, 9_000_000n), multiplierX100(100n, 0, 9_000_000n), multiplierX100(100n, 1, 0n)]).toEqual([null, null, null]);
    expect([formatX(100n), formatX(490n), formatX(1614n), formatX(null)]).toEqual(['×1.0', '×4.9', '×16', '×—']);
  });

  it('dollars round micro USDC down to cents', () => {
    expect([dollars(315_000_000n), dollars(290_545_971n), dollars(1_999), dollars(1_234_567_890_000n)]).toEqual(['$315.00', '$290.54', '$0.00', '$1,234,567.89']);
  });

  it('the match clock follows the event schedule, flat over half time', () => {
    const chain = [100, 190, 400, 460, 600], clock = [0, 720, 2700, 2700, 5400];
    expect([50, 100, 145, 190, 430, 530, 600, 700].map(t => matchClockAt(t, chain, clock))).toEqual([0, 0, 360, 720, 2700, 4050, 5400, 5400]);
    expect([minuteText(0), minuteText(719), minuteText(720), minuteText(5460)]).toEqual(['0′', '11′', '12′', '90′']);
  });
});

/** Runs one arena session as the page does, 50 ms frames, the player never picking; wall ms per phase. */
async function playThrough(seed: number) {
  const s = createSession(createHash('sha256').update(MODEL_JOURNAL.text).digest('hex'), seed);
  expect((await s.m.actions.join()).ok).toBe(true);
  let wall = 0;
  const windows = new Map<number, number>();
  for (; wall < 600_000; wall += 50) {
    const ui = derive({state: s.m.source.getState(), nowMs: s.clock.virt, ops: s.m.actions.operations(), journal: s.journal});
    if (ui.kind === 'final_out' || ui.kind === 'final_claim') return {wall, windows, ui};
    if (ui.kind === 'live') for (const c of ui.view.rounds) if (c.canPick) windows.set(c.k, (windows.get(c.k) ?? 0) + 50);
    s.clock.virt += 50 * pace({kind: ui.kind, focus: ui.kind === 'live' ? ui.focus : null, boostAnswerable: false, holding: false, paused: false, speed: 1});
    s.m.advance();
  }
  throw new Error('the arena did not reach full time');
}

describe('arena session', () => {
  it('plays the scripted match from Play to the payout in about a minute and a half, with time to decide', async () => {
    const {wall, windows} = await playThrough(39);
    // Without holds (a few seconds each in the page) the whole match runs in under 75 wall seconds.
    expect(wall).toBeLessThan(75_000);
    expect(windows.size).toBeGreaterThan(0);
    // Every window the player could still act on lasted at least 4.5 wall seconds.
    for (const ms of windows.values()) expect(ms).toBeGreaterThanOrEqual(4_500);
  });
});

describe('arena page', () => {
  it('?model opens the arena, ?model&table the full MODEL screen', () => {
    expect([arenaView('?model'), arenaView('?model&seed=7'), arenaView('?model&table'), arenaView('?battle=x'), arenaView('')]).toEqual([true, true, false, false, false]);
    // The flags of the full screen keep opening it.
    expect(['kop=0', 'scenario=cancel', 'scenario=watch', 'speed=4', 'latency=6'].map(f => arenaView(`?model&${f}`))).toEqual([false, false, false, false, false]);
  });

  it('shows the Play screen, labelled as a simulation, and starts on Play', async () => {
    vi.stubGlobal('crypto', webcrypto);
    render(<BattleApp search="?model"/>);
    expect(screen.getByText('SIMULATION')).toBeTruthy();
    const play = await screen.findByRole('button', {name: /Play/});
    await vi.waitFor(() => expect((play as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(play);
    expect(await screen.findByRole('button', {name: /Pause/})).toBeTruthy();
    expect(screen.getByText('Kickoff in')).toBeTruthy();
    // The multiplier is on the $10 ticket, not the $9 seat: alone in the lobby, the pot is one seat.
    expect(screen.getByText('×0.9')).toBeTruthy();
  });
});
