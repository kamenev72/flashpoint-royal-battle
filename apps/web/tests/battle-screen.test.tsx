// FP-066 step 3: the Battle screen renders every UiState of model/screen-state.ts, wires the
// player's actions, keeps money exact and static, and the battle-local Countdown and Lives behave
// as the DS3 Q2 default says (chain clock, one-shot timers, STALE, never negative, 2 -> 1 pips).
import {act, cleanup, fireEvent, render, screen, within} from '@testing-library/react';
import {createHash} from 'node:crypto';
import {readFileSync, readdirSync} from 'node:fs';
import {resolve} from 'node:path';
import {afterEach, beforeEach, describe, expect, it, vi} from 'vitest';
import {parseJournal} from '@flashpoint/client/battle/journal';
import {modelFlags, modelOptions} from '../src/battle/battle-app';
import {createJournalView} from '../src/battle/model/journal-view';
import {REASON} from '../src/battle/model/rules';
import {derive, eliminationsStore, type DeriveInput, type UiState} from '../src/battle/model/screen-state';
import {BATTLE_STATE, HALFTIME_STEP, type BattleAccount, type BattleActions, type BattleSnapshot, type EntryAccount, type OpView, type SourceState} from '../src/battle/source/types';
import {actionKey, BattleScreen} from '../src/battle/ui/battle-screen';
import {Countdown, countdownMilestone} from '../src/battle/ui/countdown';
import {Lives, livesText} from '../src/battle/ui/lives';
import {MatchStrip} from '../src/battle/ui/match-strip';
import {RoundHistory} from '../src/battle/ui/round-history';
import {VerifyPanel} from '../src/battle/ui/verify-panel';
import {FLASHPOINT_BATTLE_PROGRAM_ADDRESS} from '@flashpoint/client/battle/generated';
import {BATTLE_ADDRESS as VIEWER_BATTLE, loneSurvivor} from './battle-viewer-fixtures';
import {applied, battleAccount, ENTRY, entryAccount, openRound, snapshotAt, T0} from './battle-fixtures';

const NOW = T0 + 500;
const NOW_MS = 50_000;

beforeEach(() => {
  vi.useFakeTimers({now: NOW_MS, toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date']});
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const snap = (battle: BattleAccount, entry: EntryAccount | null): BattleSnapshot => snapshotAt(battle, entry, NOW, NOW_MS, 'model');
const ready = (battle: BattleAccount, entry: EntryAccount | null, stale = false): SourceState => ({status: 'ready', snapshot: snap(battle, entry), stale});
const live = (rounds = [openRound(NOW - 10, 60, 0)], steps: number[] = [], over: Partial<BattleAccount> = {}) =>
  battleAccount({state: BATTLE_STATE.live, phase: 1, players: 10, alive: 8, pot: 49_000_000n, feeTotal: 1_000_000n, startedAt: BigInt(T0 + 100), ...over}, rounds, steps);
const joining = (over: Partial<BattleAccount> = {}) => battleAccount({players: 3, alive: 3, joinDeadline: BigInt(NOW + 60), ...over});
const finalWith = (steps: number[]) => battleAccount({state: BATTLE_STATE.final, phase: 2, players: 4, alive: 1, pot: 19_600_000n, prize: 19_600_000n, feeTotal: 400_000n}, [applied(1, 1, REASON.counted)], steps);
const final = finalWith([0]);
const ended = (endedAgo: number) => battleAccount({state: BATTLE_STATE.ended, phase: 2, players: 4, alive: 3, pot: 19_600_001n, endedAt: BigInt(NOW - endedAgo)}, [applied(1, 1, REASON.counted)], [0]);
const cancelled = battleAccount({state: BATTLE_STATE.cancelled, cancelReason: 3, players: 1, alive: 1});
const op = (action: OpView['action'], status: OpView['status'] = 'pending', round: number | null = null, outcome: number | null = null, error: string | null = null): OpView => ({id: `${action}-${round}-${status}`, action, round, outcome, status, error});

function fakeActions(): BattleActions & {calls: string[]} {
  const calls: string[] = [];
  const done = (name: string) => () => {
    calls.push(name);
    return Promise.resolve({ok: true as const, id: name});
  };
  return {
    calls, join: done('join'), claim: done('claim'), refund: done('refund'), finalize: done('finalize'),
    pick: (k, outcome) => {
      calls.push(`pick:${k}:${outcome}`);
      return Promise.resolve({ok: true, id: 'pick'});
    },
    operations: () => [], subscribe: () => () => undefined,
  };
}

type Case = Readonly<{state: SourceState; extra?: Partial<DeriveInput>; wallet?: boolean}>;
function show({state, extra = {}, wallet = true}: Case, actions = fakeActions()) {
  const ui = derive({state, nowMs: NOW_MS, ...extra});
  const snapshot = state.status === 'ready' ? state.snapshot : state.status === 'error' ? state.last ?? null : null;
  const utils = render(<BattleScreen ui={ui} snapshot={snapshot} ops={extra.ops ?? []} actions={actions} journal={extra.journal ?? null} model={{seed: 39}} wallet={wallet}/>);
  return {ui, actions, ...utils};
}
const headline = () => screen.getByRole('heading', {level: 2}).textContent;

describe('every UiState renders its headline and main content', () => {
  it('loading and unavailable without a snapshot are one data state line', () => {
    show({state: {status: 'loading'}});
    expect(screen.getByRole('status').textContent).toBe('LOADING · Preparing the scripted match');
    cleanup();
    show({state: {status: 'error', error: 'RPC 503'}});
    expect(screen.getByRole('alert').textContent).toBe('ERROR · RPC 503');
  });

  it('unavailable with the last snapshot and stale both freeze the rounds: STALE countdown, disabled picks', () => {
    show({state: {status: 'error', error: 'RPC 503', last: snap(live(), entryAccount())}});
    expect(screen.getByRole('alert').textContent).toContain('RPC 503');
    expect(screen.getByText('STALE')).toBeTruthy();
    expect(screen.getAllByRole('radio').every(r => (r as HTMLButtonElement).disabled)).toBe(true);
    cleanup();
    const {ui} = show({state: ready(live(), entryAccount(), true)});
    expect(ui.kind).toBe('stale');
    expect(headline()).toBe('Data is stale');
    expect(screen.getAllByText(/No fresh read from Solana devnet for 10 seconds/).length).toBeGreaterThan(0);
    expect(screen.getByText('Data is stale: this round may have moved on.')).toBeTruthy();
    expect(screen.queryByRole('timer')).toBeNull();
    expect(screen.getAllByRole('radio').every(r => (r as HTMLButtonElement).disabled)).toBe(true);
  });

  it('cancelled: refund the exact entry, refunded, and the spectator line', () => {
    const {actions} = show({state: ready(cancelled, entryAccount())});
    expect(headline()).toBe('Battle cancelled: entries are refunded');
    expect(screen.getByText('Too few players joined before kickoff.')).toBeTruthy();
    expect(within(screen.getByRole('region', {name: 'Refunds'})).getByText('5.000000 USDC')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', {name: 'Refund entry'}));
    expect(actions.calls).toEqual(['refund']);
    cleanup();
    show({state: ready(cancelled, entryAccount()), extra: {ops: [op('refund')]}});
    expect(screen.getByRole('button', {name: 'Refunding'}).getAttribute('aria-busy')).toBe('true');
    cleanup();
    show({state: ready(cancelled, entryAccount({refunded: true}))});
    expect(screen.getByText('Entry refunded.')).toBeTruthy();
    expect(screen.queryByRole('button', {name: 'Refund entry'})).toBeNull();
    cleanup();
    show({state: ready(cancelled, null)});
    expect(screen.getByText('Every player gets the price of its tickets back.')).toBeTruthy();
    expect(within(screen.getByRole('region', {name: 'Refunds'})).getByText('MODEL · TEST USDC · NOT REAL MONEY')).toBeTruthy();
  });

  it('final_claim / final_claimed / final_out / final_watch', () => {
    const {actions} = show({state: ready(final, entryAccount({}, {0: 1}))});
    expect(headline()).toBe('You survived: claim your prize');
    expect(screen.getAllByText('19.600000 USDC').length).toBe(1);
    fireEvent.click(screen.getByRole('button', {name: 'Claim prize'}));
    expect(actions.calls).toEqual(['claim']);
    cleanup();
    show({state: ready(final, entryAccount({claimed: true}, {0: 1}))});
    expect(headline()).toBe('Prize claimed');
    // MODEL: the payout card itself says the money is test money and the wallet simulated.
    expect(screen.getByText('Paid to your simulated wallet.')).toBeTruthy();
    expect(within(screen.getByRole('region', {name: 'Prize'})).getByText('MODEL · TEST USDC · NOT REAL MONEY')).toBeTruthy();
    cleanup();
    const ui = derive({state: ready(final, entryAccount({claimed: true}, {0: 1})), nowMs: NOW_MS});
    render(<BattleScreen ui={ui} snapshot={snap(final, entryAccount({claimed: true}, {0: 1}))} ops={[]} actions={fakeActions()} journal={null} model={null} wallet/>);
    expect(screen.getByText('Paid to your wallet.')).toBeTruthy();
    // Outside MODEL the page is the devnet viewer: its money is the operator's test token, said on the card.
    expect(within(screen.getByRole('region', {name: 'Prize'})).getByText('DEVNET · TEST TOKENS · NOT REAL MONEY')).toBeTruthy();
    expect(screen.queryByText('MODEL · TEST USDC · NOT REAL MONEY')).toBeNull();
    cleanup();
    show({state: ready(finalWith([HALFTIME_STEP, 0]), entryAccount({}, {0: 2}))});
    expect(headline()).toBe('Full time: you were knocked out');
    expect(screen.getByText('You were knocked out in round 1.')).toBeTruthy();
    cleanup();
    show({state: ready(final, null)});
    expect(headline()).toBe('Full time: prizes are fixed');
    expect(screen.getByText('Prize per ticket')).toBeTruthy();
    expect(screen.getByText(/^1 survivor with 1 ticket · Pot ÷ surviving tickets/)).toBeTruthy();
  });

  it('ended: the estimate is labelled, finalize appears for survivors 30 s after full time', () => {
    show({state: ready(ended(10), entryAccount({}, {0: 1}))});
    expect(headline()).toBe('Full time: fixing the prize');
    expect(screen.getByText('Estimate per ticket')).toBeTruthy();
    expect(screen.getByText('6.533333 USDC')).toBeTruthy();
    expect(screen.getByText('A survivor can fix the prize 30 seconds after full time.')).toBeTruthy();
    cleanup();
    const {actions} = show({state: ready(ended(30), entryAccount({}, {0: 1}))});
    fireEvent.click(screen.getByRole('button', {name: 'Fix the prize'}));
    expect(actions.calls).toEqual(['finalize']);
  });

  it('live round_open: choose locally, then Lock in sends exactly one pick', () => {
    const {actions} = show({state: ready(live([openRound(NOW - 10, 60, 0, {tally: [3, 1, 0]})]), entryAccount())});
    expect(headline()).toBe('Flash round open: pick now');
    const card = screen.getByRole('article', {name: 'Next goal'});
    const lock = within(card).getByRole('button', {name: 'Choose an outcome'});
    expect((lock as HTMLButtonElement).disabled).toBe(true);
    expect(within(card).getByRole('timer').textContent).toBe('00:47');
    expect(within(card).queryByText(/^Picks/)).toBeNull();
    fireEvent.click(within(card).getByRole('radio', {name: 'Away'}));
    expect(actions.calls).toEqual([]);
    fireEvent.click(within(card).getByRole('button', {name: 'Lock in Away'}));
    expect(actions.calls).toEqual(['pick:0:2']);
  });

  it('live: sending, picked (locked colour kept), closing, closed with tally, out overlay and spectator', () => {
    show({state: ready(live(), entryAccount()), extra: {ops: [op('pick', 'pending', 0, 1)]}});
    expect(headline()).toBe('Sending your pick');
    expect(screen.getByRole('button', {name: 'Sending your pick'}).getAttribute('aria-busy')).toBe('true');
    expect(screen.getByRole('radio', {name: 'Home'}).getAttribute('aria-checked')).toBe('true');
    cleanup();
    show({state: ready(live(), entryAccount({}, {0: 3}))});
    expect(headline()).toBe('Pick locked: waiting for the window to close');
    expect(screen.getByText('Your pick: Nobody · locked')).toBeTruthy();
    expect(screen.getByRole('radio', {name: 'Nobody'}).getAttribute('aria-checked')).toBe('true');
    expect(screen.queryByRole('button', {name: /Lock in/})).toBeNull();
    cleanup();
    show({state: ready(live([openRound(NOW - 58, 60, 0)]), entryAccount())});
    expect(headline()).toBe('Too late to land a pick');
    expect(screen.getByText(/^Too late to land a pick: picks close 3 seconds/)).toBeTruthy();
    expect(screen.getAllByRole('radio').every(r => (r as HTMLButtonElement).disabled)).toBe(true);
    expect(screen.getByRole('timer').textContent).toBe('00:02');
    cleanup();
    // Past the cutoff with the pick already in: locked, never "too late".
    show({state: ready(live([openRound(NOW - 58, 60, 0)]), entryAccount({}, {0: 1}))});
    expect(headline()).toBe('Pick locked: waiting for the window to close');
    expect(screen.getByText('Your pick: Home · locked')).toBeTruthy();
    cleanup();
    show({state: ready(live([openRound(NOW - 61, 60, 0, {tally: [3, 1, 0]})]), entryAccount())});
    expect(headline()).toBe('Awaiting the answer');
    expect(screen.getByText('Window closed: you take the round majority.')).toBeTruthy();
    expect(screen.getByText('Home 3 · Away 1 · Nobody 0', {exact: false})).toBeTruthy();
    cleanup();
    // The stored Entry still says 1 life at cursor 0: the replay of a second-half bonus round (own pick of the answer) says 2.
    show({state: ready(live([applied(3, 1, REASON.counted, {openHalf: 2, bonus: 1}), openRound(NOW - 10, 60, 0)], [HALFTIME_STEP, 0], {phase: 2}), entryAccount({}, {0: 3}))});
    expect(screen.getByRole('img', {name: '2 of 2 lives left'})).toBeTruthy();
    cleanup();
    // One life: the first counted wrong pick knocks the player out.
    const out = live([applied(2, 1, REASON.counted), applied(2, 1, REASON.counted, {slot: 1}), openRound(NOW - 10, 60, 0)], [0, 1]);
    show({state: ready(out, entryAccount({}, {0: 1, 1: 1}))});
    expect(headline()).toBe('You are out: watching');
    expect(screen.getByRole('note').textContent).toBe('Out in round 1: watching');
    expect(screen.getByText('You are out: watching this round.')).toBeTruthy();
    expect(screen.getByRole('img', {name: 'Out: no lives left'})).toBeTruthy();
    cleanup();
    show({state: ready(live(), null)});
    expect(headline()).toBe('Flash round open: watching');
    expect(screen.getByText('Watching: only players who joined can pick.')).toBeTruthy();
  });

  it('live halftime and between_rounds focus', () => {
    show({state: ready(live([applied(1, 1, REASON.counted)], [0, HALFTIME_STEP], {phase: 2}), entryAccount({}, {0: 1}))});
    expect(headline()).toBe('Halftime: lives carry over');
    expect(screen.getByRole('img', {name: '1 of 1 life left'})).toBeTruthy();
    cleanup();
    show({state: ready(live([applied(1, 1, REASON.counted)], [0]), entryAccount({}, {0: 1}))});
    expect(headline()).toBe('Next flash round soon');
    expect(screen.getByRole('img', {name: '1 of 1 life left'})).toBeTruthy();
  });

  it('lobby: not_joined (Join), no wallet, joining, joined_waiting, join_closed and awaiting_start with the cancel warning', () => {
    const {actions} = show({state: ready(joining(), null)});
    expect(headline()).toBe('Join the battle');
    expect(screen.getByRole('timer', {name: 'Joining closes in 1 minute 0 seconds'}).textContent).toBe('01:00');
    expect(screen.getByText('Pot (entries so far)')).toBeTruthy();
    expect(screen.getByText('$15.00')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', {name: 'Join the battle'}));
    expect(actions.calls).toEqual(['join']);
    cleanup();
    show({state: ready(joining(), null), wallet: false});
    expect(screen.queryByRole('button', {name: 'Join the battle'})).toBeNull();
    expect(screen.getByText('Watching without a wallet: a wallet is needed to join.')).toBeTruthy();
    cleanup();
    show({state: ready(joining(), null), extra: {ops: [op('join')]}});
    expect(headline()).toBe('Joining the battle');
    expect(screen.getByRole('button', {name: 'Joining'}).getAttribute('aria-busy')).toBe('true');
    cleanup();
    show({state: ready(joining(), entryAccount())});
    expect(headline()).toBe('You are in: kickoff soon');
    expect(screen.getByText('You are in with 1 ticket and 1 life.')).toBeTruthy();
    cleanup();
    show({state: ready(joining({players: 1, joinDeadline: BigInt(NOW - 1)}), null)});
    expect(headline()).toBe('Joining closed: waiting for kickoff');
    expect(screen.getByText('Too few players: the battle will be cancelled and entries refunded.')).toBeTruthy();
    cleanup();
    show({state: ready(joining({joinDeadline: BigInt(NOW - 1)}), entryAccount())});
    expect(headline()).toBe('You are in: waiting for kickoff');
    expect(screen.queryByText(/will be cancelled/)).toBeNull();
  });

  it('two polite regions: the headline and the latest round result, each spoken only when its own text changes', () => {
    // Halftime, a bonus round (own pick of the answer: 1 -> 2 lives), then a wrong pick (2 -> 1).
    const settled = [applied(3, 1, REASON.counted, {openHalf: 2, bonus: 1}), applied(2, 1, REASON.counted, {slot: 1})];
    const state = ready(live([...settled, openRound(NOW - 10, 60, 0)], [HALFTIME_STEP, 0, 1], {phase: 2}), entryAccount({}, {0: 3, 1: 1}));
    const {rerender} = show({state, extra: {eliminations: new Map([[1, 3]])}});
    const region = (name: string) => document.querySelector(`[role=status][data-region=${name}]`)!;
    expect(region('headline').textContent).toBe('Flash round open: pick now');
    const result = region('result');
    expect(result.textContent).toBe('Round 2: Away. Counted. You lost a life. 3 knocked out.');
    const node = result.firstChild;
    // The window closes: a new headline, the same result node (nothing re-announced).
    const closed = ready(live([...settled, openRound(NOW - 61, 60, 0)], [HALFTIME_STEP, 0, 1], {phase: 2}), entryAccount({}, {0: 3, 1: 1}));
    const props = {ops: [], actions: fakeActions(), journal: null, model: {seed: 39}, wallet: true} as const;
    rerender(<BattleScreen ui={derive({state: closed, nowMs: NOW_MS, eliminations: new Map([[1, 3]])})} snapshot={closed.status === 'ready' ? closed.snapshot : null} {...props}/>);
    expect(region('headline').textContent).toBe('Awaiting the answer');
    expect(region('result').firstChild).toBe(node);
    expect(region('result').textContent).toBe('Round 2: Away. Counted. You lost a life. 3 knocked out.');
    cleanup();
    // The bonus round itself is announced as a bonus life.
    show({state: ready(live([settled[0]!], [HALFTIME_STEP, 0], {phase: 2}), entryAccount({}, {0: 3}))});
    expect(region('result').textContent).toBe('Round 1: Nobody. Counted. You won a bonus life.');
    cleanup();
    // A stale data state speaks for itself: the headline region stays silent.
    show({state: ready(live(), entryAccount(), true)});
    expect(region('headline').textContent).toBe('');
    // The visible countdown label is hidden from screen readers; the timer's name carries it.
    cleanup();
    show({state: ready(live(), entryAccount())});
    expect(screen.getByRole('timer', {name: /^Pick closes in /})).toBeTruthy();
    expect(screen.getByText('Pick closes in').getAttribute('aria-hidden')).toBe('true');
  });

  it('a void round reads as no counted answer; rows after the knock-out say out, never "kept"', () => {
    const b = live([applied(1, 1, REASON.counted), applied(2, 2, REASON.counted), applied(0, 2, REASON.void), applied(1, 2, REASON.counted)], [0, 1, 2, 3]);
    show({state: ready(b, entryAccount({}, {0: 3, 1: 3}))});
    const rows = screen.getAllByRole('listitem');
    // One life: the wrong pick in round 1 knocks the player out; every later row says out.
    for (const row of rows.slice(0, 3)) expect(within(row).getByText('Out before this round')).toBeTruthy();
    expect(within(rows[1]!).getByText('None (answered inside the first window, or its cause was overturned)')).toBeTruthy();
    expect(within(rows[3]!).getByText('Nobody · life lost')).toBeTruthy();
    expect(screen.queryByText(/kept/)).toBeNull();
    expect(document.querySelector('[role=status][data-region=result]')!.textContent).toBe('Round 4: Home. Counted.');
  });
});

describe('focus moves to a new action only when focus is free', () => {
  it('actionKey names the first pickable round, claim, refund, finalize and join', () => {
    const at = (state: SourceState, extra: Partial<DeriveInput> = {}): UiState => derive({state, nowMs: NOW_MS, ...extra});
    expect(actionKey(at(ready(live([applied(1, 1, REASON.counted), openRound(NOW - 10, 60, 0)], [0]), entryAccount({}, {0: 1}))))).toBe('round:1');
    expect(actionKey(at(ready(live(), null)))).toBeNull();
    expect(actionKey(at(ready(final, entryAccount({}, {0: 1}))))).toBe('claim');
    expect(actionKey(at(ready(final, entryAccount({}, {0: 1})), {ops: [op('claim')]}))).toBeNull();
    expect(actionKey(at(ready(cancelled, entryAccount())))).toBe('refund');
    expect(actionKey(at(ready(ended(30), entryAccount({}, {0: 1}))))).toBe('finalize');
    expect(actionKey(at(ready(joining(), null)))).toBe('join');
    expect(actionKey(at(ready(joining(), null)), false)).toBeNull();
  });

  it('Lock in pressed with focus hands focus to the round status line, which counts as free for the next round', () => {
    const actions = fakeActions();
    const props = {actions, journal: null, model: {seed: 1}, wallet: true} as const;
    const open = ready(live([openRound(NOW - 10, 60, 0)]), entryAccount());
    const {rerender} = render(<BattleScreen ui={derive({state: open, nowMs: NOW_MS})} snapshot={open.status === 'ready' ? open.snapshot : null} ops={[]} {...props}/>);
    fireEvent.click(screen.getByRole('radio', {name: 'Away'}));
    const lock = screen.getByRole('button', {name: 'Lock in Away'});
    lock.focus();
    fireEvent.click(lock);
    expect(actions.calls).toEqual(['pick:0:2']);
    const status = document.getElementById('battle-round-0-status')!;
    expect(document.activeElement).toBe(status);
    const picked = ready(live([openRound(NOW - 10, 60, 0)]), entryAccount({}, {0: 2}));
    rerender(<BattleScreen ui={derive({state: picked, nowMs: NOW_MS})} snapshot={picked.status === 'ready' ? picked.snapshot : null} ops={[]} {...props}/>);
    expect(screen.queryByRole('button', {name: /Lock in/})).toBeNull();
    expect(document.activeElement).toBe(status);
    expect(status.textContent).toBe('Your pick: Away · locked');
    // A new pickable round takes focus from the resting status line.
    const next = ready(live([openRound(NOW - 10, 60, 0), openRound(NOW - 2, 60, 1)]), entryAccount({}, {0: 2}));
    rerender(<BattleScreen ui={derive({state: next, nowMs: NOW_MS})} snapshot={next.status === 'ready' ? next.snapshot : null} ops={[]} {...props}/>);
    expect(document.activeElement).toBe(document.getElementById('battle-round-1-title'));
  });

  it('a refusal toast names the reason and stays until dismissed; a confirmation times out', () => {
    const props = {actions: fakeActions(), journal: null, model: {seed: 1}, wallet: true} as const;
    const state = ready(live(), entryAccount());
    const ui = derive({state, nowMs: NOW_MS});
    const snapshot = state.status === 'ready' ? state.snapshot : null;
    const {rerender} = render(<BattleScreen ui={ui} snapshot={snapshot} ops={[op('pick', 'pending', 0, 1), op('join', 'pending')]} {...props}/>);
    rerender(<BattleScreen ui={ui} snapshot={snapshot} ops={[op('pick', 'failed', 0, 1, 'WindowClosed'), op('join', 'confirmed')]} {...props}/>);
    expect(screen.getByText('Pick refused')).toBeTruthy();
    expect(screen.getByText('Round 1: Home · The pick window closed before it landed.')).toBeTruthy();
    expect(screen.getByText('You joined the battle')).toBeTruthy();
    act(() => vi.advanceTimersByTime(60_000));
    expect(screen.getByText('Pick refused')).toBeTruthy();
    expect(screen.queryByText('You joined the battle')).toBeNull();
  });

  it('a round that opens moves focus to its question; focus on a usable control stays', () => {
    const actions = fakeActions();
    const between = derive({state: ready(live([applied(1, 1, REASON.counted)], [0]), entryAccount({}, {0: 1})), nowMs: NOW_MS});
    const open = ready(live([applied(1, 1, REASON.counted), openRound(NOW - 10, 60, 0)], [0]), entryAccount({}, {0: 1}));
    const props = {ops: [], actions, journal: null, model: {seed: 1}, wallet: true} as const;
    const {rerender} = render(<BattleScreen ui={between} snapshot={snap(live(), null)} {...props}/>);
    rerender(<BattleScreen ui={derive({state: open, nowMs: NOW_MS})} snapshot={open.status === 'ready' ? open.snapshot : null} {...props}/>);
    expect(document.activeElement).toBe(screen.getByRole('heading', {name: 'Next goal'}));
    cleanup();
    const second = render(<BattleScreen ui={between} snapshot={snap(live(), null)} {...props}/>);
    const rules = document.createElement('button');
    document.body.append(rules);
    rules.focus();
    second.rerender(<BattleScreen ui={derive({state: open, nowMs: NOW_MS})} snapshot={open.status === 'ready' ? open.snapshot : null} {...props}/>);
    expect(document.activeElement).toBe(rules);
    rules.remove();
  });
});

describe('round history', () => {
  it('labels every reason and shows effective picks, lives, knock-outs (— when unknown) and fees', () => {
    const rounds = [
      applied(3, 1, REASON.counted, {fee: 1_000_000n, tally: [4, 2, 1], openHalf: 2, bonus: 1}),
      applied(0, 2, REASON.void, {slot: 1}),
      applied(2, 0, REASON.nobodyPicked),
      applied(3, 1, REASON.everyoneWrong),
      applied(1, 1, REASON.loneSurvivor),
    ];
    const b = live(rounds, [HALFTIME_STEP, 0, 1, 2, 3, 4], {phase: 2});
    const ui = derive({state: ready(b, entryAccount({}, {0: 3})), nowMs: NOW_MS, eliminations: new Map([[0, 2]])});
    if (ui.kind !== 'live') throw new Error(ui.kind);
    render(<RoundHistory history={ui.view.history} players={10} alive={8}/>);
    for (const label of ['Counted', 'Void', 'Nobody picked', 'Everyone wrong', 'Lone survivor']) expect(screen.getByText(label)).toBeTruthy();
    expect(screen.getByText('Halftime: lives carry over')).toBeTruthy();
    expect(screen.getByText('Knocked out so far: 2')).toBeTruthy();
    // Round 1 opened after halftime; Nobody had 1 of 7 tickets: the own picker gains the bonus life.
    const first = screen.getAllByRole('listitem').at(-2)!;
    expect(within(first).getByText('Nobody · bonus life')).toBeTruthy();
    expect(within(first).getByText('Bonus life')).toBeTruthy();
    expect(within(first).getByText('$1.00')).toBeTruthy();
    expect(within(first).getByText('2')).toBeTruthy();
    expect(within(first).getByText('Home 4 · Away 2 · Nobody 1')).toBeTruthy();
    // Skipped rounds take the majority; unknown knock-outs are a dash, not 0.
    const second = screen.getAllByRole('listitem').at(-3)!;
    expect(within(second).getByText('Away (majority) · kept')).toBeTruthy();
    expect(within(second).getByText('None (answered inside the first window, or its cause was overturned)')).toBeTruthy();
    expect(within(second).getByText('—')).toBeTruthy();
  });
});

describe('Countdown and Lives (battle-local DS3 compositions)', () => {
  const clock = {unix: BigInt(NOW), slot: 1n, observedAtMs: NOW_MS};

  it('mm:ss from the chain clock, re-rendered by one-shot timers at each chain second, never setInterval', () => {
    const interval = vi.spyOn(globalThis, 'setInterval');
    render(<Countdown deadline={BigInt(NOW + 65)} clock={{...clock, observedAtMs: NOW_MS - 400}} stale={false} label="Pick closes in"/>);
    const timer = screen.getByRole('timer');
    expect(timer.textContent).toBe('01:05');
    act(() => vi.advanceTimersByTime(599));
    expect(timer.textContent).toBe('01:05');
    act(() => vi.advanceTimersByTime(1));
    expect(timer.textContent).toBe('01:04');
    act(() => vi.advanceTimersByTime(64_000));
    expect(timer.textContent).toBe('00:00');
    act(() => vi.advanceTimersByTime(30_000));
    expect(timer.textContent).toBe('00:00');
    expect(interval).not.toHaveBeenCalled();
  });

  it('a MODEL speed factor runs the countdown at the chain rate; stale shows STALE and arms no timer', () => {
    const {unmount} = render(<Countdown deadline={BigInt(NOW + 40)} clock={{...clock, rate: 4}} stale={false} label="Joining closes in"/>);
    act(() => vi.advanceTimersByTime(2500));
    expect(screen.getByRole('timer').textContent).toBe('00:30');
    unmount();
    const timeout = vi.spyOn(globalThis, 'setTimeout');
    render(<Countdown deadline={BigInt(NOW + 40)} clock={clock} stale label="Joining closes in"/>);
    expect(screen.queryByRole('timer')).toBeNull();
    expect(screen.getByText('STALE')).toBeTruthy();
    expect(timeout).not.toHaveBeenCalled();
  });

  it('speaks only at 30 and 10 seconds left', () => {
    expect([65_000, 31_000, 30_000, 11_000, 10_000, 1, 0, -5].map(countdownMilestone)).toEqual(['', '', '30 seconds left', '30 seconds left', '10 seconds left', '10 seconds left', '', '']);
  });

  it('one pip, two with a bonus life, empty pips when lives are lost, one text alternative', () => {
    expect([livesText(2, 2), livesText(1, 2), livesText(1, 1), livesText(0, 1)]).toEqual(['2 of 2 lives left', '1 of 2 lives left', '1 of 1 life left', 'Out: no lives left']);
    const {container, rerender} = render(<Lives lives={1} max={2}/>);
    expect([...container.querySelectorAll('.battle-life')].map(p => p.getAttribute('data-on'))).toEqual(['true', 'false']);
    rerender(<Lives lives={1} max={1}/>);
    expect(container.querySelectorAll('.battle-life')).toHaveLength(1);
    rerender(<Lives lives={0} max={1}/>);
    expect(screen.getByRole('img', {name: 'Out: no lives left'}).textContent).toBe('OUT');
  });
});

describe('match strip: score and minute only up to event R', () => {
  const text = readFileSync(resolve(import.meta.dirname, '../../../clients/ts/src/battle/journal/journals/fp039.json'), 'utf8');
  const sha = createHash('sha256').update(text).digest('hex');
  const parsed = parseJournal(text);
  if (!parsed.ok) throw new Error(parsed.error.message);
  const journal = createJournalView(parsed.journal, sha, {window_s: 60, delta_s: 10});
  const matchId = Uint8Array.from(Buffer.from(sha, 'hex'));
  const strip = (b: BattleAccount) => {
    const ui = derive({state: ready(b, null), nowMs: NOW_MS, journal});
    if (!('view' in ui) || !ui.view) throw new Error(ui.kind);
    return render(<MatchStrip view={ui.view} scripted/>);
  };

  it('pre-match 0–0, then 1–0 at 12′ once round 1 is answered, never a later goal', () => {
    strip(joining({matchId}));
    expect(screen.getByRole('region', {name: 'Match'}).textContent).toContain('0–0');
    expect(screen.getByText('Pre-match')).toBeTruthy();
    cleanup();
    strip(live([openRound(NOW - 10, 60, 0, {causeSeq: 1})], [], {matchId}));
    expect(screen.getByText('0–0')).toBeTruthy();
    expect(screen.getByText('0′')).toBeTruthy();
    cleanup();
    strip(live([applied(1, 1, REASON.counted, {causeSeq: 1}), openRound(NOW - 5, 60, 0, {causeSeq: 2}), openRound(NOW - 5, 60, 1, {kind: 1, team: 2, outcomes: 2, causeSeq: 2})], [0], {matchId}));
    expect(screen.getByText('1–0')).toBeTruthy();
    expect(screen.getByText('12′')).toBeTruthy();
    expect(screen.getByText('1st half')).toBeTruthy();
    expect(screen.queryByText('1–1')).toBeNull();
  });

  it('a journal that does not match the battle hides the score', () => {
    strip(live());
    expect(screen.getByRole('status').textContent).toContain('Journal does not match the chain');
    expect(screen.queryByText('0–0')).toBeNull();
  });
});

describe('verify panel', () => {
  it('lists every check of model/verify.ts; on devnet with the vault and Explorer links', () => {
    const battle = loneSurvivor();
    render(<VerifyPanel battle={battle} address={VIEWER_BATTLE} journal={null} source={{kind: 'devnet', slot: 512n, vault: {amount: 3_000_000n}}}/>);
    const checks = screen.getAllByRole('listitem').map(li => [li.getAttribute('data-check'), li.getAttribute('data-status')]);
    expect(checks).toEqual([['entries', 'pass'], ['fees', 'pass'], ['payout', 'pass'], ['refunds', 'na'], ['vault', 'pass'], ['crowd', 'pass'], ['rounds', 'pass'], ['order', 'pass']]);
    expect(screen.getByText('Read from Solana devnet at slot 512.')).toBeTruthy();
    const links = screen.getAllByRole('link').map(a => a.getAttribute('href'));
    expect(links).toEqual([`https://explorer.solana.com/address/${FLASHPOINT_BATTLE_PROGRAM_ADDRESS}?cluster=devnet`, `https://explorer.solana.com/address/${VIEWER_BATTLE}?cluster=devnet`, `https://explorer.solana.com/address/${battle.vault}?cluster=devnet`]);
    cleanup();
    render(<VerifyPanel battle={{...battle, prize: battle.prize + 1n}} address={VIEWER_BATTLE} journal={null} source={{kind: 'model', seed: 39}}/>);
    expect(screen.getAllByRole('listitem').map(li => li.getAttribute('data-check'))).not.toContain('vault');
    expect(screen.getByText('✗ does not hold')).toBeTruthy();
    expect(screen.getByText(/MODEL source · simulated crowd seed 39/)).toBeTruthy();
    expect(screen.queryAllByRole('link')).toEqual([]);
  });
});

describe('eliminations store follows every published state', () => {
  it('per-round knock-outs from consecutive snapshots; several steps at once stay unknown', () => {
    let state: SourceState = ready(live([openRound(NOW - 10, 60, 0), openRound(NOW - 10, 60, 1)]), null);
    const listeners = new Set<() => void>();
    const source = {getState: () => state, subscribe: (l: () => void) => (listeners.add(l), () => listeners.delete(l))};
    const store = eliminationsStore(source);
    let notified = 0;
    store.subscribe(() => (notified += 1));
    const publish = (b: BattleAccount) => {
      state = ready(b, null);
      for (const l of listeners) l();
    };
    publish(live([applied(1, 1, REASON.counted), openRound(NOW - 10, 60, 1)], [0], {alive: 5}));
    publish(live([applied(1, 1, REASON.counted), applied(1, 1, REASON.counted), openRound(NOW, 60, 0)], [0, 1], {alive: 4}));
    publish(live([applied(1, 1, REASON.counted), applied(1, 1, REASON.counted), applied(1, 1, REASON.counted), applied(1, 1, REASON.counted)], [0, 1, 2, 3], {alive: 2}));
    expect([...store.get()]).toEqual([[0, 3], [1, 1]]);
    expect(notified).toBe(2);
    store.dispose();
    expect(listeners.size).toBe(0);
  });
});

describe('MODEL flags and money discipline', () => {
  it('speed, scenario and seed come from the URL; anything invalid keeps the default', () => {
    expect(modelFlags('?model')).toEqual({seed: 39, speed: 1, latencyS: 0.7, scenario: 'match', kop: true});
    expect(modelFlags('?model&speed=4&scenario=cancel&seed=7&latency=6')).toEqual({seed: 7, speed: 4, latencyS: 6, scenario: 'cancel', kop: true});
    expect([modelFlags('?latency=0').latencyS, modelFlags('?latency=31').latencyS, modelFlags('?latency=-1').latencyS, modelFlags('?latency=2.5').latencyS]).toEqual([0, 0.7, 0.7, 2.5]);
    expect(modelOptions(modelFlags('?speed=4&latency=6'))).toMatchObject({latencyMs: 1500});
    expect([modelFlags('?speed=0.1').speed, modelFlags('?speed=61').speed, modelFlags('?speed=1e2').speed, modelFlags('?speed=0.25').speed]).toEqual([1, 1, 1, 0.25]);
    expect(modelFlags('?scenario=watch').scenario).toBe('watch');
    expect(modelFlags('?scenario=other').scenario).toBe('match');
    expect(modelOptions(modelFlags('?speed=4&scenario=cancel'))).toEqual({seed: 39, speed: 4, latencyMs: 175, players: 0, kop: true, entryAmount: 9_000_000n});
    // The piggy bank is on by default (decision 2026-12-07); ?kop=0 plays the program's rule alone.
    expect(modelFlags('').kop).toBe(true);
    expect(modelOptions(modelFlags('?kop=0&scenario=cancel'))).toEqual({seed: 39, speed: 1, latencyMs: 700, players: 0});
    expect(modelOptions(modelFlags('?scenario=watch'))).toMatchObject({player: null});
  });

  it('battle UI files show money only through MoneyValue / exact formatters and never animate it', () => {
    const dir = resolve(import.meta.dirname, '../src/battle/ui');
    for (const file of readdirSync(dir)) {
      const source = readFileSync(resolve(dir, file), 'utf8');
      expect(source, file).not.toMatch(/CountUp|count-up|toFixed|toLocaleString|Number\(\s*\w*(amount|prize|pot|fee)/i);
    }
  });
});
