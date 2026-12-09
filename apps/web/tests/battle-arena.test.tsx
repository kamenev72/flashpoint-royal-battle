// FP-066 step 8: the MODEL arena (src/battle/arena): its pace, its numbers, and one whole scripted
// match driven the way the arena drives it (virtual clock, pace() per frame) from Play to full time.
import {createHash, webcrypto} from 'node:crypto';
import {cleanup, fireEvent, render, screen, within} from '@testing-library/react';
import {afterEach, describe, expect, it, vi} from 'vitest';
import {arenaView, BattleApp} from '../src/battle/battle-app';
import {arenaTitle, createSession, CROWD, onlyJoins, positionPnl, rankPlayers, revealCount, sessionOptions, ticketsFor} from '../src/battle/arena/arena';
import {createModelBattle, crowdTickets} from '../src/battle/source/model-source';
import {pastBattles, platformHistory, platformRows, roiPercent, roiText} from '../src/battle/arena/platform';
import {teamColors, TONES} from '../src/battle/arena/teams';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {canAfford, dollars, formatX, matchClockAt, minuteText, multiplierX100, pace, PACE, type PaceInput} from '../src/battle/arena/pace';
import {MODEL_JOURNAL} from '../src/battle/journals';
import {BATTLE_STATE} from '../src/battle/source/types';
import {derive} from '../src/battle/model/screen-state';

// Unmount after each render: the arena's animation loop must not outlive the test environment.
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const base: PaceInput = {kind: 'live', focus: 'between_rounds', boostAnswerable: false, pickable: 1, waiting: false, autoplay: false, holding: false, paused: false, speed: 1};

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
    // Two questions on one goal share the window: half the pace each; autoplay watches faster.
    expect(pace({...base, focus: 'round_open', pickable: 2})).toBe(PACE.decide / 2);
    expect(pace({...base, focus: 'round_open', autoplay: true})).toBe(PACE.watch);
    // A full lobby waits for Start match replay.
    expect(pace({...base, kind: 'joined_waiting', focus: null, waiting: true})).toBe(0);
  });
});

describe('arena numbers', () => {
  it('the multiplier is pot / alive tickets / ticket price, in integer hundredths', () => {
    expect(multiplierX100(315_000_000n, 35, 9_000_000n)).toBe(100n);
    expect(multiplierX100(308_700_000n, 7, 9_000_000n)).toBe(490n);
    expect(multiplierX100(290_545_971n, 2, 9_000_000n)).toBe(1614n);
    // On the $10 ticket the $9 seats start at x0.9: the arena shows no multiplier until the first answer.
    expect(multiplierX100(35n * 9_000_000n, 35, 10_000_000n)).toBe(90n);
    expect([multiplierX100(0n, 3, 9_000_000n), multiplierX100(100n, 0, 9_000_000n), multiplierX100(100n, 1, 0n)]).toEqual([null, null, null]);
    expect([formatX(100n), formatX(490n), formatX(1614n), formatX(null)]).toEqual(['×1.0', '×4.9', '×16', '×—']);
  });

  it('dollars round micro USDC toward zero to cents, negatives with a minus', () => {
    expect([dollars(315_000_000n), dollars(290_545_971n), dollars(1_999), dollars(1_234_567_890_000n)]).toEqual(['$315.00', '$290.54', '$0.00', '$1,234,567.89']);
    expect([dollars(-12_770_000n), dollars(-20_000_000n)]).toEqual(['\u2212$12.77', '\u2212$20.00']);
  });

  it('typed dollars buy whole $10 tickets, never more than the wallet pays', () => {
    const W = 25_000_000_000n;
    expect([ticketsFor('10', W), ticketsFor('25', W), ticketsFor('1,000', W), ticketsFor('$2500', W)]).toEqual([1, 2, 100, 250]);
    // Under $10, empty, negative or not a number buys nothing.
    expect([ticketsFor('', W), ticketsFor('5', W), ticketsFor('-30', W), ticketsFor('abc', W)]).toEqual([0, 0, 0, 0]);
    expect(ticketsFor('1000000', W)).toBe(2500);
    expect(ticketsFor('50', 30_000_000n)).toBe(3);
  });

  it('the demo wallet pays only what it holds', () => {
    expect([canAfford(100_000_000n, 3, 10_000_000n), canAfford(10_000_000n, 1, 10_000_000n)]).toEqual([true, true]);
    expect([canAfford(10_000_000n, 3, 10_000_000n), canAfford(9_999_999n, 1, 10_000_000n), canAfford(100_000_000n, 0, 10_000_000n)]).toEqual([false, false, false]);
  });

  it('the match clock follows the event schedule, flat over half time', () => {
    const chain = [100, 190, 400, 460, 600], clock = [0, 720, 2700, 2700, 5400];
    expect([50, 100, 145, 190, 430, 530, 600, 700].map(t => matchClockAt(t, chain, clock))).toEqual([0, 0, 360, 720, 2700, 4050, 5400, 5400]);
    expect([minuteText(0), minuteText(719), minuteText(720), minuteText(5460)]).toEqual(['0′', '11′', '12′', '90′']);
  });
});

/** Runs one arena session as the page does, 50 ms frames, the player never picking; wall ms per phase. */
async function playThrough(seed: number, autoplay = false) {
  const s = createSession(createHash('sha256').update(MODEL_JOURNAL.text).digest('hex'), seed);
  expect((await s.m.actions.join()).ok).toBe(true);
  let wall = 0;
  const windows = new Map<number, number>();
  for (; wall < 600_000; wall += 50) {
    const ui = derive({state: s.m.source.getState(), nowMs: s.clock.virt, ops: s.m.actions.operations(), journal: s.journal});
    if (ui.kind === 'final_out' || ui.kind === 'final_claim') return {wall, windows, ui};
    const pickable = ui.kind === 'live' ? ui.view.rounds.filter(c => c.canPick).length : 0;
    if (ui.kind === 'live') for (const c of ui.view.rounds) if (c.canPick) windows.set(c.k, (windows.get(c.k) ?? 0) + 50);
    s.clock.virt += 50 * pace({kind: ui.kind, focus: ui.kind === 'live' ? ui.focus : null, boostAnswerable: false, pickable, waiting: false, autoplay, holding: false, paused: false, speed: 1});
    s.m.advance();
  }
  throw new Error('the arena did not reach full time');
}

describe('arena session', () => {
  it('gives about 10 wall seconds per question (20 when two share a goal) and still ends in about two minutes', async () => {
    const {wall, windows} = await playThrough(39);
    // Without holds (a few seconds each in the page) the whole match runs in under 105 wall seconds.
    expect(wall).toBeLessThan(105_000);
    expect(windows.size).toBeGreaterThan(0);
    // Every window the player could still act on lasted at least 9.5 wall seconds.
    for (const ms of windows.values()) expect(ms).toBeGreaterThanOrEqual(9_500);
  });

  it('one life for the whole match: the arena gives no second life where the deployed rule (s1_h2) would (operator 2026-12-09)', () => {
    const sha = createHash('sha256').update(MODEL_JOURNAL.text).digest('hex');
    // The battle played to the end on its own clock: the crowd picks, the player does not.
    const play = (m: ReturnType<typeof createModelBattle>, clock: {virt: number}) => {
      for (let i = 0; i < 3000; i += 1) { clock.virt += 1000; m.advance(); }
      const state = m.source.getState();
      if (state.status !== 'ready') throw new Error('no battle');
      // Full time reached: every round of the match is in.
      expect([BATTLE_STATE.ended, BATTLE_STATE.final]).toContain(state.snapshot.battle.state);
      const rounds = state.snapshot.battle.rounds.slice(0, Number(state.snapshot.battle.roundsLen));
      return {rounds: rounds.length, bonus: rounds.filter(r => r.bonus !== 0).length, twoLives: m.inspect().players.some(p => p.lives > 1)};
    };
    // Seed 2: the arena's own crowd under the deployed rule earns bonus lives...
    const clock = {virt: 0};
    const deployed = play(createModelBattle({...sessionOptions(sha, 2, 1, clock), bonusLife: true}), clock);
    expect(deployed.bonus).toBeGreaterThan(0);
    expect(deployed.twoLives).toBe(true);
    // ...the arena session on the same seed gives none.
    const s = createSession(sha, 2);
    expect(play(s.m, s.clock)).toEqual({rounds: deployed.rounds, bonus: 0, twoLives: false});
  });

  it('without the bonus life no round gives a second life where the deployed rule (s1_h2) would', () => {
    const sha = createHash('sha256').update(MODEL_JOURNAL.text).digest('hex');
    // A MODEL battle played to the end on its own clock; the crowd picks, nobody local.
    const bonuses = (seed: number, bonusLife?: boolean) => {
      const clock = {ms: 0};
      const m = createModelBattle({journalText: MODEL_JOURNAL.text, journalSha256: sha, seed, timers: null, now: () => clock.ms, startUnix: 1_800_000_000, latencyMs: 0, players: 60, ...(bonusLife === undefined ? {} : {bonusLife})});
      for (let i = 0; i < 6000; i += 1) { clock.ms += 1000; m.advance(); }
      const state = m.source.getState();
      if (state.status !== 'ready') throw new Error('no battle');
      const b = state.snapshot.battle;
      expect([BATTLE_STATE.ended, BATTLE_STATE.final]).toContain(b.state);
      return {rounds: b.rounds.slice(0, Number(b.roundsLen)).filter(r => r.bonus !== 0).length, twoLives: m.inspect().players.some(p => p.lives > 1)};
    };
    // A crowd where the deployed rule gives a bonus life somewhere...
    const seed = [...Array(40).keys()].map(i => i + 1).find(x => bonuses(x).rounds > 0);
    expect(seed).toBeDefined();
    // ...gives none without it.
    expect(bonuses(seed!, false)).toEqual({rounds: 0, twoLives: false});
  });

  it('autoplay watches faster: about 5 seconds a question, under 75 seconds in all', async () => {
    const {wall, windows} = await playThrough(39, true);
    expect(wall).toBeLessThan(75_000);
    for (const ms of windows.values()) expect(ms).toBeGreaterThanOrEqual(4_500);
  });

  it('the questions say which half they close with', () => {
    const teams = ['England', 'Argentina'];
    expect(arenaTitle({kind: 0, team: 0, title: 'Next goal'}, 1, teams)).toBe('Who scores next before half time?');
    expect(arenaTitle({kind: 0, team: 0, title: 'Next goal'}, 2, teams)).toBe('Who scores next before full time?');
    expect(arenaTitle({kind: 1, team: 2, title: 'Will Argentina equalise this half?'}, 1, teams)).toBe('Will Argentina equalise before half time?');
    expect(arenaTitle({kind: 2, team: 1, title: 'Will England score before full time'}, 2, teams)).toBe('Will England score before full time?');
  });

  it('the crowd mixes small players, mid-size and whales: 1000 players in all', async () => {
    expect([crowdTickets(0, 0), crowdTickets(0.5, 0.99), crowdTickets(0.8, 0), crowdTickets(0.8, 1), crowdTickets(0.99, 0), crowdTickets(0.99, 1)]).toEqual([1, 3, 10, 300, 1000, 5000]);
    const s = createSession(createHash('sha256').update(MODEL_JOURNAL.text).digest('hex'), 39);
    expect((await s.m.actions.join()).ok).toBe(true);
    for (let i = 0; i < 20; i += 1) { s.clock.virt += 1000; s.m.advance(); }
    const players = s.m.inspect().players;
    expect(players.length).toBe(CROWD);
    expect(players.some(p => p.tickets >= 1000)).toBe(true);
    expect(players.filter(p => p.tickets <= 3).length).toBeGreaterThan(CROWD / 2);
  });

  it('the ring draws a batch of joins over several frames, never more than waits, and repaints on a knock-out', async () => {
    // A batch of 90 newcomers at 60 fps eases in: each frame the share of the waiting dots its time is worth
    // against 0.3 s, at least one, a handful at most, done in well under a second.
    let waiting = 90, frames = 0, most = 0;
    while (waiting > 0) {
      const n = revealCount(waiting, 1000 / 60);
      expect(n).toBeGreaterThanOrEqual(1);
      expect(n).toBeLessThanOrEqual(waiting);
      most = Math.max(most, n);
      waiting -= n;
      frames += 1;
    }
    expect(most).toBeLessThanOrEqual(6);
    expect(frames).toBeGreaterThan(10);
    expect(frames).toBeLessThan(60);
    expect(revealCount(0, 16)).toBe(0);
    expect(revealCount(5, 10_000)).toBe(5);
    // The model lets the crowd in at whole seconds: those batches are joins only, drawn on top.
    const s = createSession(createHash('sha256').update(MODEL_JOURNAL.text).digest('hex'), 39);
    expect((await s.m.actions.join()).ok).toBe(true);
    const first = s.m.inspect().players;
    s.clock.virt += 3000;
    s.m.advance();
    const later = s.m.inspect().players;
    expect(later.length).toBeGreaterThan(first.length);
    const painted = {n: first.length, alive: first.map(p => p.lives > 0)};
    expect(onlyJoins(painted, later)).toBe(true);
    // Nothing new, a knock-out among the drawn, or a newcomer already out: the whole crowd is repainted.
    expect(onlyJoins(painted, first)).toBe(false);
    expect(onlyJoins(painted, later.map((p, i) => (i === 0 ? {...p, lives: 0} : p)))).toBe(false);
    expect(onlyJoins(painted, later.map((p, i) => (i === later.length - 1 ? {...p, lives: 0} : p)))).toBe(false);
  });

  it('PnL counts what the player paid, $10 a ticket; the page shows it only after the first answer', () => {
    const p = (tickets: number, lives = 1) => ({tickets, lives});
    // Before kickoff a position is worth its full refund.
    expect(positionPnl(p(3), 9_000_000n * 10n, 10, false)).toBe(0n);
    // Kickoff: the pot holds the $9 seats, the boost-fund dollar is not in it (hidden until the first answer).
    expect(positionPnl(p(2), 9_000_000n * 5101n, 5101, true)).toBe(-2_000_000n);
    // An out position loses all it paid; after knock-outs the survivors are up on what they paid.
    expect(positionPnl(p(3, 0), 9_000_000n * 5101n, 5100, true)).toBe(-30_000_000n);
    expect(positionPnl(p(100), 9_000_000n * 8103n, 5101, true)).toBe((9_000_000n * 8103n / 5101n) * 100n - 1_000_000_000n);
  });

  it('the leaderboard keeps the biggest positions on top from kickoff', () => {
    const p = (address: string, tickets: number, lives = 1) => ({address, tickets, lives, picks: []});
    const players = [p('small', 1), p('whale', 5000), p('mid', 100), p('out-small', 2, 0), p('out-whale', 3000, 0)];
    const names = (pot: bigint, aliveTickets: number, started: boolean) => rankPlayers(players, pot, aliveTickets, started).map(x => x.address);
    // Before kickoff every position is worth its refund: the biggest first.
    expect(names(9_000_000n * 8103n, 8103, false)).toEqual(['whale', 'mid', 'small', 'out-whale', 'out-small']);
    // Kickoff: every alive ticket is worth $9 of the $10 it cost, every alive PnL is negative. Still the biggest
    // first, never the $10 tickets with the smallest loss; a pot below that (fees) keeps the same order.
    expect(names(9_000_000n * 5101n, 5101, true)).toEqual(['whale', 'mid', 'small', 'out-small', 'out-whale']);
    expect(names(8_800_000n * 5101n, 5101, true)).toEqual(['whale', 'mid', 'small', 'out-small', 'out-whale']);
    // After knock-outs the multiplier is above x1: the biggest plus first; the out by their PnL, the smallest loss first.
    expect(names(9_000_000n * 8103n, 5101, true)).toEqual(['whale', 'mid', 'small', 'out-small', 'out-whale']);
  });

  it('a session can join with three tickets', async () => {
    const s = createSession(createHash('sha256').update(MODEL_JOURNAL.text).digest('hex'), 39, 3);
    expect((await s.m.actions.join()).ok).toBe(true);
    expect(s.m.inspect().players.find(p => p.address === 'model-player')?.tickets).toBe(3);
    expect(() => createSession(createHash('sha256').update(MODEL_JOURNAL.text).digest('hex'), 39, 1_000_001)).toThrow(RangeError);
    expect(() => createSession(createHash('sha256').update(MODEL_JOURNAL.text).digest('hex'), 39, 0)).toThrow(RangeError);
  });
});

describe('platform leaderboard', () => {
  const crowd = [{address: 'sim-1', tickets: 1, lives: 1}, {address: 'sim-2', tickets: 3000, lives: 0}, {address: 'sim-3', tickets: 40, lives: 1}, {address: 'model-player', tickets: 5, lives: 1}];

  it('a simulated player\'s past battles are the same on every load, and you have none', () => {
    expect(pastBattles('sim-2', 3000, 39)).toEqual(pastBattles('sim-2', 3000, 39));
    expect(pastBattles('sim-2', 3000, 39)).not.toEqual(pastBattles('sim-2', 3000, 40));
    const h = platformHistory(crowd, 'model-player', 39);
    expect(h.get('model-player')!.allTime.battles).toBe(0);
    for (const p of crowd.slice(0, 3)) {
      const past = pastBattles(p.address, p.tickets, 39), all = h.get(p.address)!.allTime;
      // Profit is what the battles paid minus what they cost; the week is a part of all time.
      expect(all.battles).toBe(past.length);
      expect(all.profitMicro).toBe(past.reduce((a, b) => a + b.payoutMicro - b.stakeMicro, 0n));
      expect(all.volumeMicro).toBe(past.reduce((a, b) => a + b.stakeMicro, 0n));
      // The week is the battles under 7 days old.
      const week = past.filter(b => b.ageS < 7 * 86_400), w = h.get(p.address)!.week;
      expect([w.battles, w.volumeMicro, w.profitMicro]).toEqual([week.length, week.reduce((a, b) => a + b.stakeMicro, 0n), week.reduce((a, b) => a + b.payoutMicro - b.stakeMicro, 0n)]);
    }
  });

  it('ROI reads as on the earlier demo: a percent up to +100% and for losses, the multiple above', () => {
    const t = (profit: bigint, volume: bigint) => ({battles: 1, survived: 0, volumeMicro: volume, profitMicro: profit, bestX100: null, best: null});
    expect([roiText(t(96n, 100n)), roiText(t(-12n, 100n)), roiText(t(512n, 100n)), roiText(t(1150n, 100n)), roiText(t(0n, 100n)), roiText(t(0n, 0n))])
      .toEqual(['+96%', '\u221212%', '×6.12', '×12.5', '0%', '—']);
    expect(roiText(t(100n, 100n))).toBe('+100%');
  });

  it('this battle counts live: its stake at once, its PnL only once the first question is answered', () => {
    const h = platformHistory(crowd, 'model-player', 39);
    const stakeOf = (p: {tickets: number}) => 10_000_000n * BigInt(p.tickets);
    const before = platformRows(crowd, h, 'all', {stakeOf, valueOf: null, ended: false, fixture: 'England v Argentina'}, 'profit');
    const you = before.find(r => r.address === 'model-player')!;
    expect([you.totals.battles, you.totals.volumeMicro, you.totals.profitMicro]).toEqual([1, 50_000_000n, 0n]);
    const after = platformRows(crowd, h, 'all', {stakeOf, valueOf: p => (p.lives > 0 ? 30_000_000n * BigInt(p.tickets) : 0n), ended: true, fixture: 'England v Argentina'}, 'profit');
    const youAfter = after.find(r => r.address === 'model-player')!;
    expect([youAfter.totals.profitMicro, youAfter.totals.survived, youAfter.totals.bestX100]).toEqual([100_000_000n, 1, 300n]);
    // Your best battle is this one: entry, payout and the match, for Biggest multiples.
    expect(youAfter.totals.best).toEqual({x100: 300n, stakeMicro: 50_000_000n, payoutMicro: 150_000_000n, fixture: 'England v Argentina'});
    // Full time without a counted answer: no value to read, nobody counts as survived.
    const flat = platformRows(crowd, h, 'all', {stakeOf, valueOf: null, ended: true, fixture: 'England v Argentina'}, 'profit').find(r => r.address === 'model-player')!;
    expect([flat.totals.survived, flat.totals.bestX100]).toEqual([0, null]);
    // Ranked by profit, or by ROI.
    for (const [rows, key] of [[after, (r: typeof after[number]) => Number(r.totals.profitMicro)], [platformRows(crowd, h, 'all', {stakeOf, valueOf: null, ended: false, fixture: 'England v Argentina'}, 'roi'), (r: typeof after[number]) => roiPercent(r.totals) ?? 0]] as const) {
      for (let i = 1; i < rows.length; i += 1) expect(key(rows[i - 1]!)).toBeGreaterThanOrEqual(key(rows[i]!));
    }
  });
});

describe('team colours', () => {
  it('each team takes its flag colour, the away team its second one on a clash, unknown teams the outcome colours', () => {
    expect(teamColors(['England', 'Argentina'])).toEqual(['var(--ds-team-red)', 'var(--ds-team-sky)']);
    expect(teamColors(['England', 'Spain'])).toEqual(['var(--ds-team-red)', 'var(--ds-team-yellow)']);
    expect(teamColors(['France', 'Italy'])).toEqual(['var(--ds-team-blue)', 'var(--ds-team-green)']);
    expect(teamColors(['Home', 'Away'])).toEqual(['var(--ds-outcome-a)', 'var(--ds-outcome-b)']);
    expect(teamColors([' england ', 'Atlantis'])).toEqual(['var(--ds-team-red)', 'var(--ds-outcome-b)']);
    // The fallbacks never repeat the other side: sky home against an unknown team, an unknown team against green.
    expect(teamColors(['Argentina', 'Atlantis'])).toEqual(['var(--ds-team-sky)', 'var(--ds-outcome-a)']);
    expect(teamColors(['Atlantis', 'Mexico'])).toEqual(['var(--ds-outcome-a)', 'var(--ds-team-red)']);
  });

  it('every team colour is a DS token that reads on the dark panels, as the outcome colours do', () => {
    const tokens = readFileSync(resolve(__dirname, '../src/styles/tokens.css'), 'utf8');
    const hex = (name: string) => tokens.match(new RegExp(`${name}:\\s*#([0-9A-Fa-f]{6})`))?.[1];
    const rgb = (h: string) => h.match(/../g)!.map(x => parseInt(x, 16));
    const lum = (c: number[]) => c.map(x => { const v = x / 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }).reduce((v, x, i) => v + x * [0.2126, 0.7152, 0.0722][i]!, 0);
    const contrast = (a: number[], b: number[]) => { const l = [lum(a), lum(b)].sort((x, y) => y - x); return (l[0]! + 0.05) / (l[1]! + 0.05); };
    const panel = rgb(hex('--ds-panel')!), canvas = rgb(hex('--ds-canvas')!);
    for (const tone of TONES) {
      const h = hex(`--ds-team-${tone}`);
      expect(h, tone).toBeTruthy();
      const c = rgb(h!), selected = c.map((v, i) => v * 0.12 + panel[i]! * 0.88);
      expect(contrast(c, selected), `${tone} on its selected tint`).toBeGreaterThanOrEqual(4.5);
      expect(contrast(c, canvas), `${tone} on the canvas`).toBeGreaterThanOrEqual(4.5);
    }
  });
});

describe('arena page', () => {
  it('?model opens the arena, ?model&table the full MODEL screen', () => {
    expect([arenaView('?model'), arenaView('?model&seed=7'), arenaView('?model&table'), arenaView('?battle=x'), arenaView('')]).toEqual([true, true, false, false, false]);
    // The flags of the full screen keep opening it.
    expect(['kop=0', 'scenario=cancel', 'scenario=watch', 'speed=4', 'latency=6'].map(f => arenaView(`?model&${f}`))).toEqual([false, false, false, false, false]);
  });

  it('the Rules button opens the walkthrough; Escape closes only it and gives focus back; Play then goes straight to the wallet', async () => {
    vi.stubGlobal('crypto', webcrypto);
    render(<BattleApp search="?model"/>);
    const play = await screen.findByRole('button', {name: /Play/});
    await vi.waitFor(() => expect((play as HTMLButtonElement).disabled).toBe(false));
    const rules = screen.getByRole('button', {name: 'Rules'});
    rules.focus();
    fireEvent.click(rules);
    expect(screen.getByRole('dialog', {name: 'How Royal Battle works'})).toBeTruthy();
    for (let i = 0; i < 3; i += 1) fireEvent.click(screen.getByRole('button', {name: 'Next'}));
    // From the Rules button the last step closes; it never starts the wallet.
    expect(screen.getByRole('button', {name: 'Close'})).toBeTruthy();
    fireEvent.keyDown(window, {key: 'Escape'});
    expect(screen.queryByRole('dialog', {name: 'How Royal Battle works'})).toBeNull();
    expect(screen.queryByRole('dialog', {name: 'Connect a wallet'})).toBeNull();
    await vi.waitFor(() => expect(document.activeElement).toBe(rules));
    // Seen once: Play goes on to the wallet.
    fireEvent.click(screen.getByRole('button', {name: /Play/}));
    expect(screen.getByRole('dialog', {name: 'Connect a wallet'})).toBeTruthy();
  });

  it('Play → demo wallet popup (account, permissions) → tickets → confirm, then the lobby; all a simulation', async () => {
    vi.stubGlobal('crypto', webcrypto);
    render(<BattleApp search="?model"/>);
    expect(screen.getByText('SIMULATION')).toBeTruthy();
    expect(screen.getByText(`Simulation · scripted match · ${(CROWD - 1).toLocaleString('en-US')} simulated players and you · test USDC`)).toBeTruthy();
    const play = await screen.findByRole('button', {name: /Play/});
    await vi.waitFor(() => expect((play as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(play);
    // The first Play walks through the rules: four steps, then Play goes on to the wallet.
    const tour = screen.getByRole('dialog', {name: 'How Royal Battle works'});
    expect(tour.textContent).toContain('$9 goes into the jackpot, $1 into the boost fund');
    for (const title of ['Call every moment', 'Wrong call, you are out', 'Survivors take the jackpot']) {
      fireEvent.click(screen.getByRole('button', {name: 'Next'}));
      expect(screen.getByRole('heading', {name: title})).toBeTruthy();
    }
    fireEvent.click(screen.getByRole('button', {name: 'Play'}));
    expect(screen.queryByRole('dialog', {name: 'How Royal Battle works'})).toBeNull();
    expect(screen.getByRole('dialog', {name: 'Connect a wallet'})).toBeTruthy();
    expect(screen.getByText('Solana · simulated')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', {name: 'Next'}));
    fireEvent.click(screen.getByRole('button', {name: 'Connect'}));
    fireEvent.click(await screen.findByRole('button', {name: /Join the battle/}, {timeout: 3000}));
    expect(screen.getByRole('dialog', {name: 'Approve transaction'})).toBeTruthy();
    expect(screen.getByText('Join Royal Battle')).toBeTruthy();
    expect(screen.getByText('$0.00 · simulation')).toBeTruthy();
    // The wallet shows where the money goes: $9 a ticket into the jackpot, $1 into the boost fund.
    expect(screen.getByText('Into the jackpot')).toBeTruthy();
    expect(screen.getByText('Boost fund')).toBeTruthy();
    expect(screen.getByText('Balance after')).toBeTruthy();
    expect(screen.getByText('$24,990.00')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', {name: 'Confirm'}));
    expect(await screen.findByRole('button', {name: /Pause/}, {timeout: 3000})).toBeTruthy();
    expect(screen.getByText(/Demo wallet · \$24,990\.00/)).toBeTruthy();
    expect(screen.getByText('Kickoff in')).toBeTruthy();
    // Until the first answer the page shows positions only: no multiplier, no PnL (operator 2026-12-09).
    expect(screen.getByText('Your position')).toBeTruthy();
    expect(document.querySelector('.arena-core')!.textContent).not.toContain('×');
    expect(document.querySelector('.arena-you')!.textContent).toContain('your position · 1 ticket × $10');
    expect([...document.querySelectorAll('.arena-lb-pnl')].every(e => e.textContent === '—')).toBe(true);
    // The board under the questions has the leaderboard and the activity, no profile tab; a row opens that player
    // inside the Leaderboard page (the Profile page is only yours).
    expect(within(screen.getByRole('region', {name: 'Leaderboard and activity'})).getAllByRole('tab').map(t => t.textContent)).toEqual(['Leaderboard', 'Activity']);
    const row = document.querySelector('.arena-lb li button') as HTMLButtonElement;
    const name = row.querySelector('.arena-lb-name')!.textContent!;
    fireEvent.click(row);
    const nav = screen.getByRole('navigation', {name: 'Views'});
    expect(within(nav).getByRole('button', {name: 'Leaderboard'}).getAttribute('aria-current')).toBe('page');
    expect(within(nav).getByRole('button', {name: 'Profile'}).getAttribute('aria-current')).toBeNull();
    expect(screen.getByRole('heading', {level: 1}).textContent).toContain(name);
    expect(screen.getByText('Simulated player · simulated history')).toBeTruthy();
    expect(screen.getAllByRole('tab').map(t => t.textContent)).toEqual(['This battle', expect.stringMatching(/^History \d+$/)]);
    // Back to the leaderboard, built as the earlier demo's: periods, search, rank by; no "Full table" anywhere.
    fireEvent.click(screen.getByRole('button', {name: '← Leaderboard'}));
    expect(screen.getByRole('heading', {level: 1, name: 'Leaderboard'})).toBeTruthy();
    expect(within(screen.getByRole('tablist', {name: 'Period'})).getAllByRole('tab').map(t => t.textContent)).toEqual(['7 days', 'All time', 'This battle']);
    expect(screen.getByRole('searchbox', {name: 'Find a player'})).toBeTruthy();
    expect(screen.getByRole('list', {name: 'Top three'}).querySelectorAll('li')).toHaveLength(3);
    expect(screen.queryByText('Full table')).toBeNull();
    // Labelled a simulation, and before the first counted answer your only battle shows no profit.
    expect(screen.getByText(/Simulated players · past battles are a simulated history/)).toBeTruthy();
    expect(document.querySelector('.arena-lbx-you .arena-lbx-you-v')!.textContent).toBe('—');
    expect([...document.querySelectorAll('.arena-lbx-table tr[data-me="yes"] td[data-sign]')].map(td => td.textContent)).toEqual(['—', '—']);
    // Going back from a player returns to the period and search left behind.
    const periods = () => within(screen.getByRole('tablist', {name: 'Period'}));
    fireEvent.click(periods().getByRole('tab', {name: '7 days'}));
    fireEvent.click(document.querySelector('.arena-lbx-table tbody th button') as HTMLButtonElement);
    fireEvent.click(screen.getByRole('button', {name: '← Leaderboard'}));
    expect(periods().getByRole('tab', {name: '7 days'}).getAttribute('aria-selected')).toBe('true');
    expect(document.activeElement).toBe(screen.getByRole('heading', {level: 1, name: 'Leaderboard'}));
    // The Profile page is you.
    fireEvent.click(within(nav).getByRole('button', {name: 'Profile'}));
    expect(screen.getByRole('heading', {level: 1}).textContent).toContain('You');
    expect(screen.queryByRole('button', {name: '← Leaderboard'})).toBeNull();
    // Before the first counted answer your profit and ROI read '—' there too.
    expect(document.querySelector('.arena-pv-profit b')!.textContent).toMatch(/^—/);
    expect([...document.querySelectorAll('.arena-prof-stats dd')].find(dd => dd.previousElementSibling?.textContent === 'ROI')!.textContent).toMatch(/^—/);
    // Back on the match: the rules block under the board, as a prediction market writes them.
    fireEvent.click(screen.getByRole('button', {name: 'Match'}));
    const rules = screen.getByRole('region', {name: 'Rules'});
    expect(rules.textContent).toContain('No pick means you go with the majority');
    expect(rules.textContent).toContain('Resolution source');
    expect(rules.textContent).toContain('MODEL engine in this browser');
  });
});
