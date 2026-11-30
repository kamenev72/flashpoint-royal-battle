import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {describe, expect, it} from 'vitest';
import {parseJournal} from '@flashpoint/client/battle/journal';
import {createJournalView, matchBirths} from '../src/battle/model/journal-view';
import {REASON} from '../src/battle/model/rules';
import {derive, liveFocus, trackEliminations, type DeriveInput, type UiState} from '../src/battle/model/screen-state';
import {BATTLE_STATE, HALFTIME_STEP, type BattleAccount, type EntryAccount, type OpView, type SourceState} from '../src/battle/source/types';
import {applied, battleAccount, ENTRY, entryAccount, openRound, snapshotAt, T0} from './battle-fixtures';

const NOW = T0 + 500;
const NOW_MS = 50_000;
const ready = (battle: BattleAccount, entry: EntryAccount | null, stale = false): SourceState => ({status: 'ready', snapshot: snapshotAt(battle, entry, NOW, NOW_MS), stale});
const ui = (state: SourceState, extra: Partial<DeriveInput> = {}): UiState => derive({state, nowMs: NOW_MS, ...extra});
const op = (action: OpView['action'], status: OpView['status'] = 'pending', round: number | null = null, outcome: number | null = null): OpView => ({id: `${action}-${round}`, action, round, outcome, status, error: null});
const view = (state: UiState) => {
  if (!('view' in state) || !state.view) throw new Error(`no view in ${state.kind}`);
  return state.view;
};

const live = (rounds = [openRound(NOW - 10, 60, 0)], steps: number[] = [], over: Partial<BattleAccount> = {}) =>
  battleAccount({state: BATTLE_STATE.live, phase: 1, players: 10, alive: 8, pot: 49_000_000n, feeTotal: 1_000_000n, startedAt: BigInt(T0 + 100), ...over}, rounds, steps);
const joining = (over: Partial<BattleAccount> = {}) => battleAccount({players: 3, alive: 3, joinDeadline: BigInt(NOW + 60), ...over});
const finalWith = (steps: number[]) => battleAccount({state: BATTLE_STATE.final, phase: 2, players: 4, alive: 1, pot: 19_600_000n, prize: 19_600_000n, feeTotal: 400_000n},
  [applied(1, 1, REASON.counted)], steps);
const final = finalWith([0]);
const ended = (endedAgo: number) => battleAccount({state: BATTLE_STATE.ended, phase: 2, players: 4, alive: 3, pot: 19_600_001n, endedAt: BigInt(NOW - endedAgo)}, [applied(1, 1, REASON.counted)], [0]);
const cancelled = battleAccount({state: BATTLE_STATE.cancelled, cancelReason: 3, players: 1, alive: 1});

describe('derive: one fixture per UiState', () => {
  it('loading and unavailable', () => {
    expect(ui({status: 'loading'})).toEqual({kind: 'loading'});
    expect(ui({status: 'error', error: 'RPC 503'})).toEqual({kind: 'unavailable', error: 'RPC 503', view: null});
    const last = ui({status: 'error', error: 'RPC 503', last: snapshotAt(live(), entryAccount(), NOW, NOW_MS)});
    expect(last.kind).toBe('unavailable');
    expect(view(last).rounds[0]).toMatchObject({canPick: false, blocked: 'stale'});
    expect(ui(ready(battleAccount({state: 9}), null)).kind).toBe('unavailable');
  });

  it('stale disables picks but keeps the last view', () => {
    const s = ui(ready(live(), entryAccount(), true));
    expect(s.kind).toBe('stale');
    expect(view(s).rounds[0]).toMatchObject({state: 'round_open', canPick: false, blocked: 'stale'});
  });

  it('cancelled: refund of the entry, done once refunded, nothing for a spectator', () => {
    expect(ui(ready(cancelled, entryAccount()))).toMatchObject({kind: 'cancelled', reason: 3, refund: ENTRY, refunded: false, pending: false});
    expect(ui(ready(cancelled, entryAccount({refunded: true})))).toMatchObject({kind: 'cancelled', refund: null, refunded: true});
    expect(ui(ready(cancelled, null))).toMatchObject({kind: 'cancelled', refund: null, refunded: false});
    expect(ui(ready(cancelled, entryAccount()), {ops: [op('refund')]})).toMatchObject({kind: 'cancelled', pending: true});
    // Cancelled before the start: Battle.pot is 0, the tickets bought are what is refunded.
    expect(view(ui(ready(cancelled, null))).pot).toBe(ENTRY);
    // logic::refund pays entry_amount x the entry's tickets.
    expect(ui(ready(battleAccount({state: BATTLE_STATE.cancelled, cancelReason: 1, players: 1, tickets: 3}), entryAccount({tickets: 3})))).toMatchObject({kind: 'cancelled', refund: 3n * ENTRY});
    expect(view(ui(ready(battleAccount({state: BATTLE_STATE.cancelled, cancelReason: 1, players: 1, tickets: 3}), null))).pot).toBe(3n * ENTRY);
  });

  it('final: claim, claimed, out (from the replay, not the stored lives) and spectator', () => {
    expect(ui(ready(final, entryAccount({}, {0: 1})))).toMatchObject({kind: 'final_claim', prize: 19_600_000n, pending: false});
    expect(ui(ready(final, entryAccount({}, {0: 1})), {ops: [op('claim')]})).toMatchObject({kind: 'final_claim', pending: true});
    expect(ui(ready(final, entryAccount({claimed: true}, {0: 1}))).kind).toBe('final_claimed');
    // The stored lives (1 at cursor 0) look claimable; the replay of halftime and round 0 (wrong pick) says out.
    const out = finalWith([HALFTIME_STEP, 0]);
    expect(ui(ready(out, entryAccount({lives: 1, cursor: 0}, {0: 2}))).kind).toBe('final_out');
    expect(ui(ready(final, null))).toMatchObject({kind: 'final_watch', prize: 19_600_000n});
    // An entry of three tickets claims the prize per ticket three times (logic::claim_prize).
    const three = battleAccount({state: BATTLE_STATE.final, phase: 2, players: 2, tickets: 4, alive: 3, aliveWallets: 1, pot: 19_600_000n, prize: 6_533_333n, dust: 1n, feeTotal: 400_000n}, [applied(1, 1, REASON.counted)], [0]);
    expect(ui(ready(three, entryAccount({tickets: 3}, {0: 1})))).toMatchObject({kind: 'final_claim', prize: 19_599_999n});
    expect(ui(ready(three, entryAccount({tickets: 3, claimed: true}, {0: 1})))).toMatchObject({kind: 'final_claimed', prize: 19_599_999n});
    expect(ui(ready(three, null))).toMatchObject({kind: 'final_watch', prize: 6_533_333n});
    expect(view(ui(ready(three, null)))).toMatchObject({players: 2, alive: 1, tickets: 4, aliveTickets: 3});
  });

  it('ended: estimate floor(pot/alive), Finalize only for survivors 30 s after full time', () => {
    expect(ui(ready(ended(10), entryAccount({}, {0: 1})))).toMatchObject({kind: 'ended', estimate: 6_533_333n, finalizeAvailable: false});
    expect(ui(ready(ended(30), entryAccount({}, {0: 1})))).toMatchObject({kind: 'ended', finalizeAvailable: true});
    expect(ui(ready(ended(30), null))).toMatchObject({kind: 'ended', finalizeAvailable: false});
    expect(ui(ready(ended(30), entryAccount({}, {0: 1})), {ops: [op('finalize')]})).toMatchObject({kind: 'ended', pending: true});
  });

  it('live round_open: pickable card, tally hidden while the window is open', () => {
    const s = ui(ready(live([openRound(NOW - 10, 60, 0, {tally: [3, 1, 0]})]), entryAccount()));
    expect(s).toMatchObject({kind: 'live', focus: 'round_open', overlay: null});
    expect(view(s).rounds[0]).toMatchObject({k: 0, state: 'round_open', canPick: true, blocked: null, myPick: 0, tally: null, remainingMs: 50_000, title: 'Next goal'});
  });

  it('live round_closing inside the guard and window_closed after window_end (tally revealed)', () => {
    const closing = ui(ready(live([openRound(NOW - 58, 60, 0)]), entryAccount()));
    expect(closing).toMatchObject({kind: 'live', focus: 'round_closing'});
    expect(view(closing).rounds[0]).toMatchObject({state: 'round_closing', canPick: false, blocked: 'closing'});
    const closed = ui(ready(live([openRound(NOW - 61, 60, 0, {tally: [3, 1, 0]})]), entryAccount()));
    expect(closed).toMatchObject({kind: 'live', focus: 'window_closed'});
    expect(view(closed).rounds[0]).toMatchObject({state: 'window_closed', blocked: 'closed', tally: [3, 1, 0], remainingMs: 0});
    // A wider guard closes earlier.
    expect(ui(ready(live([openRound(NOW - 50, 60, 0)]), entryAccount()), {guardS: 15})).toMatchObject({focus: 'round_closing'});
  });

  it('live round_applied rows: reason, own or majority pick, life lost, knock-outs when known', () => {
    const b = live([applied(1, 2, REASON.counted, {fee: 1_000_000n, tally: [2, 5, 1]}), applied(0, 1, REASON.void, {tally: [1, 0, 0]})], [0, 1]);
    const s = ui(ready(b, entryAccount()), {eliminations: new Map([[0, 2]])});
    expect(s).toMatchObject({kind: 'live', focus: 'between_rounds'});
    expect(view(s).history).toEqual([
      expect.objectContaining({kind: 'round_applied', k: 0, reason: REASON.counted, winner: 1, majority: 2, myPick: 0, myEffective: 2, lifeLost: true, knockedOut: 2, fee: 1_000_000n}),
      // One life (rule s1_h2): the skipper went out with the wrong majority, so it is not in round 1.
      expect.objectContaining({kind: 'round_applied', k: 1, reason: REASON.void, wasOut: true, myEffective: null, lifeLost: null, knockedOut: null}),
    ]);
    // A player who picked the answer stays in and takes part in the void round through the majority.
    expect(view(ui(ready(b, entryAccount({}, {0: 1})))).history[1]).toMatchObject({k: 1, wasOut: false, myEffective: 1, lifeLost: false, lifeGained: false});
    if (s.kind !== 'live') throw new Error(s.kind);
    expect(s.lastApplied?.k).toBe(1);
    expect(view(ui(ready(b, null))).history[0]).toMatchObject({myPick: null, myEffective: null, lifeLost: null, lifeGained: null});
  });

  it('a second-half bonus round: the own picker of the answer gains a life, shown as two pips; halftime keeps lives', () => {
    const b = live([applied(1, 1, REASON.counted), applied(3, 1, REASON.counted, {openHalf: 2, bonus: 1, tally: [6, 1, 1]})], [0, HALFTIME_STEP, 1], {phase: 2});
    const s = view(ui(ready(b, entryAccount({}, {0: 1, 1: 3}))));
    expect(s.player).toMatchObject({kind: 'entered', lives: 2, maxLives: 2, out: false});
    expect(s.history[2]).toMatchObject({kind: 'round_applied', k: 1, bonus: true, lifeGained: true, lifeLost: false, myEffective: 3});
    expect(s.history[0]).toMatchObject({k: 0, bonus: false, lifeGained: false, lifeLost: false});
    // A skipper follows the wrong majority and is out; the bonus is only for own pickers.
    expect(view(ui(ready(b, entryAccount({}, {0: 1})))).player).toMatchObject({lives: 0, out: true, outAtRound: 1});
    // The bonus life covers the next wrong pick: back to one pip, still in.
    const after = live([applied(1, 1, REASON.counted), applied(3, 1, REASON.counted, {openHalf: 2, bonus: 1}), applied(2, 2, REASON.counted)], [0, HALFTIME_STEP, 1, 2], {phase: 2});
    expect(view(ui(ready(after, entryAccount({}, {0: 1, 1: 3, 2: 1})))).player).toMatchObject({lives: 1, maxLives: 1, out: false});
  });

  it('live halftime and between_rounds when no round is open', () => {
    expect(ui(ready(live([applied(1, 1, REASON.counted)], [0, HALFTIME_STEP], {phase: 2}), entryAccount({}, {0: 1})))).toMatchObject({kind: 'live', focus: 'halftime', lastApplied: {k: 0}});
    expect(ui(ready(live([], []), entryAccount()))).toMatchObject({kind: 'live', focus: 'between_rounds', lastApplied: null});
    const half = view(ui(ready(live([applied(1, 1, REASON.counted)], [0, HALFTIME_STEP], {phase: 2}), entryAccount({}, {0: 1}))));
    expect(half.player).toMatchObject({kind: 'entered', lives: 1, maxLives: 1});
    expect(half.history[1]).toEqual({kind: 'halftime', index: 1});
  });

  it('live out: overlay on any focus, picks blocked, the knock-out round named', () => {
    const b = live([applied(1, 1, REASON.counted), applied(2, 2, REASON.counted), openRound(NOW - 5, 60, 0)], [0, 1]);
    const s = ui(ready(b, entryAccount({}, {0: 3, 1: 3})));
    expect(s).toMatchObject({kind: 'live', focus: 'out', overlay: 'out'});
    // One life (rule s1_h2): the first counted wrong pick knocks the player out.
    expect(view(s).player).toMatchObject({kind: 'entered', lives: 0, out: true, outAtRound: 0});
    expect(view(s).rounds[0]).toMatchObject({canPick: false, blocked: 'out'});
    expect(ui(ready(live([applied(1, 1, REASON.counted), applied(2, 2, REASON.counted)], [0, 1]), entryAccount({}, {0: 3, 1: 3})))).toMatchObject({focus: 'between_rounds', overlay: 'out'});
  });

  it('live focus is the player\'s own: never "pick now" for a spectator, an out player or a pick already in', () => {
    const focus = (b: BattleAccount, entry: EntryAccount | null, extra: Partial<DeriveInput> = {}) => {
      const s = ui(ready(b, entry), extra);
      if (s.kind !== 'live') throw new Error(s.kind);
      return s.focus;
    };
    const open = live([openRound(NOW - 10, 60, 0)]);
    const closing = live([openRound(NOW - 58, 60, 0)]);
    expect(focus(open, entryAccount())).toBe('round_open');
    expect(focus(open, null)).toBe('watching');
    expect(focus(closing, null)).toBe('watching');
    expect(focus(open, entryAccount({}, {0: 2}))).toBe('pick_locked');
    expect(focus(closing, entryAccount({}, {0: 2}))).toBe('pick_locked');
    expect(focus(open, entryAccount(), {ops: [op('pick', 'confirmed', 0, 1)]})).toBe('pick_locked');
    expect(focus(open, entryAccount(), {ops: [op('pick', 'pending', 0, 1)]})).toBe('pick_sending');
    // "Too late" only for a player who has no pick in.
    expect(focus(closing, entryAccount())).toBe('round_closing');
    // A pickable card wins over a locked one; a closing card without a pick wins over a locked one.
    const two = (a: number, b: number) => live([openRound(NOW - a, 60, 0), openRound(NOW - b, 60, 1)]);
    expect(focus(two(10, 10), entryAccount({}, {0: 1}))).toBe('round_open');
    expect(focus(two(10, 58), entryAccount({}, {0: 1}))).toBe('round_closing');
    // Once every window is closed everyone awaits the answer, whatever their pick.
    for (const entry of [null, entryAccount(), entryAccount({}, {0: 1})]) expect(focus(live([openRound(NOW - 61, 60, 0)]), entry)).toBe('window_closed');
    // liveFocus reads only the cards and the player.
    expect(liveFocus({rounds: [], player: {kind: 'spectator'}}, true)).toBe('halftime');
  });

  it('history rows after the knock-out: no effective pick, no life to lose', () => {
    const b = live([applied(1, 1, REASON.counted), applied(2, 2, REASON.counted), applied(1, 2, REASON.counted)], [0, 1, 2]);
    const rows = view(ui(ready(b, entryAccount({}, {0: 3, 1: 3})))).history;
    expect(rows[0]).toMatchObject({k: 0, wasOut: false, myEffective: 3, lifeLost: true});
    expect(rows[1]).toMatchObject({k: 1, wasOut: true, myPick: 3, myEffective: null, lifeLost: null});
    expect(rows[2]).toMatchObject({k: 2, wasOut: true, myPick: 0, myEffective: null, lifeLost: null});
  });

  it('pick blocks: spectator, already picked, sending, confirmed but not yet read', () => {
    const b = live();
    expect(view(ui(ready(b, null))).rounds[0]).toMatchObject({blocked: 'spectator', canPick: false});
    expect(view(ui(ready(b, entryAccount({}, {0: 2})))).rounds[0]).toMatchObject({blocked: 'picked', myPick: 2});
    expect(view(ui(ready(b, entryAccount()), {ops: [op('pick', 'pending', 0, 1)]})).rounds[0]).toMatchObject({blocked: 'sending', canPick: false});
    expect(view(ui(ready(b, entryAccount()), {ops: [op('pick', 'confirmed', 0, 3)]})).rounds[0]).toMatchObject({blocked: 'picked', myPick: 3});
    expect(view(ui(ready(b, entryAccount()), {ops: [op('pick', 'failed', 0, 3)]})).rounds[0]).toMatchObject({blocked: null, canPick: true});
  });

  it('several open rounds: cards sorted by window_end, focus on the most actionable', () => {
    const b = live([openRound(NOW - 5, 60, 0, {kind: 1, team: 2, outcomes: 2}), openRound(NOW - 70, 60, 1)]);
    const s = ui(ready(b, entryAccount()));
    expect(s).toMatchObject({kind: 'live', focus: 'round_open'});
    expect(view(s).rounds.map(r => [r.k, r.state])).toEqual([[1, 'window_closed'], [0, 'round_open']]);
    expect(view(s).rounds[1]).toMatchObject({title: 'Will Away equalise this half?', labels: ['Yes', 'No']});
  });

  it('join_closed and awaiting_start after the deadline, with the will-cancel warning', () => {
    expect(ui(ready(joining({joinDeadline: BigInt(NOW), players: 1}), null))).toMatchObject({kind: 'join_closed', willCancel: true});
    expect(ui(ready(joining({joinDeadline: BigInt(NOW)}), entryAccount()))).toMatchObject({kind: 'awaiting_start', willCancel: false});
  });

  it('joining, joined_waiting and not_joined before the deadline; the pot is the entries', () => {
    expect(ui(ready(joining(), null), {ops: [op('join')]}).kind).toBe('joining');
    const waiting = ui(ready(joining(), entryAccount()));
    expect(waiting.kind).toBe('joined_waiting');
    expect(view(waiting).joinRemainingMs).toBe(60_000);
    const open = ui(ready(joining(), null));
    expect(open.kind).toBe('not_joined');
    expect(view(open)).toMatchObject({pot: 3n * ENTRY, players: 3, player: {kind: 'spectator'}});
    // Before the start the pot is the tickets bought, not the players: 3 wallets with 7 tickets.
    expect(view(ui(ready(joining({tickets: 7}), null)))).toMatchObject({pot: 7n * ENTRY, players: 3, tickets: 7});
  });
});

describe('derive: precedence', () => {
  it('follows the table top-down', () => {
    // An error beats a final battle in the last snapshot.
    expect(ui({status: 'error', error: 'down', last: snapshotAt(final, entryAccount({}, {0: 1}), NOW, NOW_MS)}).kind).toBe('unavailable');
    // Stale beats cancelled and final.
    expect(ui(ready(cancelled, entryAccount(), true)).kind).toBe('stale');
    expect(ui(ready(final, entryAccount({}, {0: 1}), true)).kind).toBe('stale');
    // Cancelled beats a pending join; final beats a pending pick.
    expect(ui(ready(cancelled, null), {ops: [op('join')]}).kind).toBe('cancelled');
    expect(ui(ready(final, entryAccount({}, {0: 1})), {ops: [op('pick', 'pending', 0, 1)]}).kind).toBe('final_claim');
    // After the deadline the join cannot land: awaiting_start/join_closed beat joining.
    expect(ui(ready(joining({joinDeadline: BigInt(NOW)}), null), {ops: [op('join')]}).kind).toBe('join_closed');
    // A pending join beats joined_waiting (the entry may already be read).
    expect(ui(ready(joining(), entryAccount()), {ops: [op('join')]}).kind).toBe('joining');
    // Live focus: open beats closing beats closed.
    expect(ui(ready(live([openRound(NOW - 58, 60, 0), openRound(NOW - 70, 60, 1)]), entryAccount())).kind === 'live').toBe(true);
    expect(ui(ready(live([openRound(NOW - 58, 60, 0), openRound(NOW - 70, 60, 1)]), entryAccount()))).toMatchObject({focus: 'round_closing'});
  });
});

describe('per-round eliminations from the alive-wallets diff', () => {
  const step = (_before: BattleAccount, steps: number[], alive: number) => battleAccount({alive}, [applied(1, 1, REASON.counted), applied(1, 1, REASON.counted)], steps);
  it('records the diff when exactly one round step was applied; unknown otherwise', () => {
    const b0 = battleAccount({alive: 10}, [applied(1, 1, REASON.counted)], [0]);
    const b1 = step(b0, [0, 1], 7);
    expect([...trackEliminations(new Map(), b0, b1)]).toEqual([[1, 3]]);
    expect(trackEliminations(new Map(), null, b1).size).toBe(0);
    expect(trackEliminations(new Map(), b0, step(b0, [0, HALFTIME_STEP], 10)).size).toBe(0);
    const b2 = battleAccount({alive: 10}, [], []);
    expect(trackEliminations(new Map(), b2, step(b2, [0, 1], 6)).size).toBe(0);
    // Wallets, not tickets: 3 players with 9 tickets knocked out count as 3.
    const t0 = battleAccount({alive: 20, aliveWallets: 10}, [applied(1, 1, REASON.counted)], [0]);
    const t1 = battleAccount({alive: 11, aliveWallets: 7}, [applied(1, 1, REASON.counted), applied(1, 1, REASON.counted)], [0, 1]);
    expect([...trackEliminations(new Map(), t0, t1)]).toEqual([[1, 3]]);
  });
});

describe('journal labels and reveal', () => {
  const text = readFileSync(resolve(import.meta.dirname, '../../../clients/ts/src/battle/journal/journals/fp039.json'), 'utf8');
  const sha = createHash('sha256').update(text).digest('hex');
  const parsed = parseJournal(text);
  if (!parsed.ok) throw new Error(parsed.error.message);
  const journal = createJournalView(parsed.journal, sha, {window_s: 60, delta_s: 10});
  const matchId = Uint8Array.from(Buffer.from(sha, 'hex'));
  // FP039 births: k0 next goal caused by the kickoff (seq 1) and answered by the 12' goal; k1 next goal and
  // k2 Argentina equaliser caused by the 12' goal (seq 2).
  const rounds = [applied(1, 1, REASON.counted, {causeSeq: 1}), openRound(NOW - 5, 60, 0, {causeSeq: 2}), openRound(NOW - 5, 60, 1, {kind: 1, team: 2, outcomes: 2, causeSeq: 2})];

  it('labels rounds from the journal when sha256(journal) == match_id and reveals only what the chain reached', () => {
    const s = view(ui(ready(live(rounds, [0], {matchId}), entryAccount()), {journal}));
    expect(s.journal).toBe('matched');
    expect(s.rounds.map(r => [r.title, r.labels])).toEqual([['Next goal', ['England', 'Argentina', 'Nobody']], ['Will Argentina equalise this half?', ['Yes', 'No']]]);
    expect(s.reveal).toMatchObject({seq: 2, label: '12', score: [1, 0], half: 1});
  });

  it('a different match_id or a round that is not the next birth drops every journal label', () => {
    const other = view(ui(ready(live(rounds, [0]), entryAccount()), {journal}));
    expect([other.journal, other.reveal, other.rounds[0]!.labels]).toEqual(['mismatch', null, ['Home', 'Away', 'Nobody']]);
    const shifted = [applied(1, 1, REASON.counted, {causeSeq: 1}), openRound(NOW - 5, 60, 0, {kind: 2, team: 1, outcomes: 2, causeSeq: 2})];
    expect(view(ui(ready(live(shifted, [0], {matchId}), entryAccount()), {journal})).journal).toBe('mismatch');
    expect(view(ui(ready(live(rounds, [0], {matchId}), entryAccount()))).journal).toBe('none');
  });

  it('matches chain round k to birth k exactly by cause_seq, kind, team and outcomes', () => {
    const battle = live(rounds, [0], {matchId});
    expect(matchBirths(journal, battle)).toEqual(journal.births.slice(0, 3));
    // Each field on its own breaks the match, and the screen falls back to chain-only labels.
    const k2 = rounds[2]!;
    for (const [field, over] of [
      ['cause_seq', {causeSeq: 3}], ['cause_seq 0 (no cause posted)', {causeSeq: 0}], ['kind', {kind: 2}], ['team', {team: 1}], ['outcomes', {outcomes: 3}],
    ] as const) {
      const bad = live([rounds[0]!, rounds[1]!, {...k2, ...over}], [0], {matchId});
      expect(matchBirths(journal, bad), field).toBeNull();
      const s = view(ui(ready(bad, entryAccount()), {journal}));
      expect([s.journal, s.teams, s.reveal, s.rounds.every(r => r.cause === null)], field).toEqual(['mismatch', null, null, true]);
      expect(s.rounds[0]!.labels, field).toEqual(['Home', 'Away', 'Nobody']);
    }
    // A cause_seq that differs on an applied round breaks the match too.
    expect(matchBirths(journal, live([{...rounds[0]!, causeSeq: 2}, rounds[1]!, k2], [0], {matchId}))).toBeNull();
  });
});
