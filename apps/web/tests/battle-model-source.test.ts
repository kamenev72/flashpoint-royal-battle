import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {describe, expect, it} from 'vitest';
import {MODEL_JOURNAL} from '../src/battle/journals';
import {chainNowMs} from '../src/battle/model/chain-clock';
import {livesNow} from '../src/battle/model/lives';
import {verifyBattle} from '../src/battle/model/verify';
import {REASON} from '../src/battle/model/rules';
import {trackEliminations, type Eliminations} from '../src/battle/model/screen-state';
import {createModelBattle, crowdWeights, MODEL_DEFAULTS, weightedOutcome, type ModelBattle, type ModelOptions, type Timers} from '../src/battle/source/model-source';
import {BATTLE_STATE, ROUND_STATUS, type BattleAccount, type BattleSnapshot} from '../src/battle/source/types';

const dir = resolve(import.meta.dirname, '../../../clients/ts/src/battle/journal/journals');
const fileText = readFileSync(resolve(dir, 'fp039.json'), 'utf8');
const golden = JSON.parse(readFileSync(resolve(dir, 'fp039.births.json'), 'utf8')) as {journal_sha256: string; births: unknown[]};
const SHA = createHash('sha256').update(MODEL_JOURNAL.text).digest('hex');
const START = 1_800_000_000;

function model(extra: Partial<ModelOptions> = {}): {m: ModelBattle; tick: (seconds?: number) => void} {
  let wall = 0;
  const m = createModelBattle({journalText: MODEL_JOURNAL.text, journalSha256: SHA, now: () => wall, timers: null, startUnix: START, ...extra});
  const speed = extra.speed ?? 1;
  return {m, tick: (seconds = 1) => {
    wall += (seconds * 1000) / speed;
    m.advance();
  }};
}
const snap = (m: ModelBattle): BattleSnapshot => {
  const s = m.source.getState();
  if (s.status !== 'ready') throw new Error(s.status);
  return s.snapshot;
};
/** The price of every ticket bought (logic.rs finalize: the money identity is over tickets). */
const entries = (b: BattleAccount) => BigInt(b.tickets) * b.entryAmount;
const sum = (xs: ArrayLike<number>) => Array.from(xs).reduce((x, y) => x + y, 0);

type Run = Readonly<{m: ModelBattle; snapshots: BattleSnapshot[]; eliminations: Eliminations}>;

/** Plays the whole FP039 match: the local player joins, picks the answer in even rounds, skips odd ones, claims if alive. */
async function playMatch(seed: number): Promise<Run> {
  const {m, tick} = model({seed});
  expect((await m.actions.join()).ok).toBe(true);
  const snapshots: BattleSnapshot[] = [];
  let eliminations: Eliminations = new Map();
  let before: BattleAccount | null = null;
  for (let i = 0; i < 2000 && (m.inspect().pendingEvents > 0 || snap(m).battle.state !== BATTLE_STATE.final); i += 1) {
    tick();
    const s = snap(m), b = s.battle, truth = m.inspect();
    snapshots.push(s);
    if (before !== b) eliminations = trackEliminations(eliminations, before, b);
    before = b;
    // Invariants after every second: alive tickets and wallets, both histograms.
    const alivePlayers = truth.players.filter(p => p.lives > 0);
    expect([b.alive, b.aliveWallets]).toEqual([sum(alivePlayers.map(p => p.tickets)), alivePlayers.length]);
    expect([sum(b.hist), sum(b.histWallets)]).toEqual([b.alive, b.aliveWallets]);
    expect(livesNow(s.entry!, b)).toBe(truth.players.find(p => p.address === s.entry!.player)!.lives);
    if (b.state === BATTLE_STATE.live || b.state === BATTLE_STATE.ended) {
      expect(b.pot + b.feeTotal).toBe(entries(b));
      expect(b.alive).toBeGreaterThanOrEqual(1);
    }
    for (let k = 0; k < b.roundsLen; k += 1) {
      const r = b.rounds[k]!;
      const now = Math.floor(chainNowMs(s.clock, 0) / 1000);
      if (r.status !== ROUND_STATUS.open || BigInt(now) >= r.windowEnd || s.entry!.picks[k] !== 0 || livesNow(s.entry!, b) === 0 || k % 2 === 1) continue;
      expect((await m.actions.pick(k, m.births[k]!.winner as 1 | 2 | 3)).ok).toBe(true);
    }
    if (b.state === BATTLE_STATE.final && !s.entry!.claimed && livesNow(s.entry!, b) > 0) expect((await m.actions.claim()).ok).toBe(true);
  }
  return {m, snapshots, eliminations};
}

describe('MODEL source on the FP039 scripted match', () => {
  it('carries the SDK journal byte for byte, and its births are the golden births', () => {
    expect(MODEL_JOURNAL.text).toBe(fileText);
    expect(SHA).toBe(golden.journal_sha256);
    const {m} = model();
    const births = m.births.map(({k, kind, team, outcomes, crosses_half, cause_seq, answer_seq, winner, void_hint}) => ({k, kind, team, outcomes, crosses_half, cause_seq, answer_seq, winner, void_hint}));
    // 15-s windows with delta 55 keep the chain default first-window threshold (60 + 10), so even k7's void hint matches.
    expect([MODEL_DEFAULTS.windowS, MODEL_DEFAULTS.deltaS]).toEqual([15, 55]);
    expect(births).toEqual(golden.births);
    expect(Buffer.from(snap(m).battle.matchId).toString('hex')).toBe(SHA);
    expect(snap(m).source).toBe('model');
  });

  it('conserves money, keeps a survivor, voids k7 and agrees with the per-player truth every second', async () => {
    const {m, snapshots, eliminations} = await playMatch(39);
    const last = snapshots.at(-1)!, b = last.battle, truth = m.inspect();
    expect(b.state).toBe(BATTLE_STATE.final);
    expect(b.players).toBe(MODEL_DEFAULTS.players + 1);
    expect(b.tickets).toBe(sum(truth.players.map(p => p.tickets)));
    expect(b.tickets).toBeGreaterThan(b.players); // some simulated players hold 2 or 3 tickets
    expect(b.alive).toBeGreaterThanOrEqual(1);
    expect(b.prize * BigInt(b.alive) + b.dust + b.feeTotal).toBe(entries(b));
    expect(b.claimed).toBe(b.alive);
    expect(truth.vault).toBe(b.dust + b.feeTotal);
    expect(truth.refusals.filter(r => r.action === 'claim' || r.action === 'finalize')).toEqual([]);
    expect(truth.applied.map(a => a.k)).toEqual([0, 1, 2, 3, 4, 5, 6, 7]);
    expect(truth.applied[7]!.reason).toBe(REASON.void);
    // Every keeper call of the driver plan was accepted, each round carries its birth's cause_seq, and
    // the battle ends at the canonical position of the last applied round (k7 at full time).
    expect(truth.refusals.filter(r => r.player === null)).toEqual([]);
    expect(b.rounds.slice(0, b.roundsLen).map(r => r.causeSeq)).toEqual(m.births.map(x => x.cause_seq));
    expect([b.lastEventTs, b.lastRoundPlusOne]).toEqual([BigInt(m.kickoffUnix + m.births[7]!.answer_at), 8]);
    m.births.forEach((birth, k) => expect(truth.applied[k]!.reason === REASON.void).toBe(birth.void_hint !== null));
    // Fees: 2% of the pot for every counted round, nothing otherwise.
    let pot = entries(b);
    for (const a of truth.applied) {
      expect(a.fee).toBe(a.reason === REASON.counted ? (pot * 200n) / 10_000n : 0n);
      pot -= a.fee;
    }
    expect(pot).toBe(b.pot);
    // The alive diff gives the exact knock-outs where one round was applied between snapshots.
    expect(eliminations.size).toBeGreaterThan(0);
    for (const [k, n] of eliminations) expect(n).toBe(truth.applied[k]!.knockedOutWallets);
    expect(await m.actions.claim()).toMatchObject({ok: false, error: livesNow(last.entry!, b) > 0 ? 'AlreadyClaimed' : 'PlayerOut'});
  });

  it('money on tickets at FINAL over many seeds: prize x alive tickets + dust + fees = tickets x entry, survivors >= 1', () => {
    let bonuses = 0, multi = 0;
    for (let seed = 1; seed <= 60; seed += 1) {
      const {m, tick} = model({seed, player: null});
      for (let i = 0; i < 2000 && (m.inspect().pendingEvents > 0 || snap(m).battle.state !== BATTLE_STATE.final); i += 1) tick();
      const b = snap(m).battle, truth = m.inspect();
      expect(b.state, `seed ${seed}`).toBe(BATTLE_STATE.final);
      expect(b.prize * BigInt(b.alive) + b.dust + b.feeTotal, `seed ${seed}`).toBe(entries(b));
      expect(b.dust < BigInt(b.alive)).toBe(true);
      expect(b.aliveWallets, `seed ${seed}`).toBeGreaterThanOrEqual(1);
      expect([b.alive, b.aliveWallets]).toEqual([sum(truth.players.filter(p => p.lives > 0).map(p => p.tickets)), truth.players.filter(p => p.lives > 0).length]);
      // Every survivor claimed prize x its tickets: the vault keeps exactly the fees and the dust.
      expect([b.claimed, truth.vault]).toEqual([b.alive, b.dust + b.feeTotal]);
      // A bonus round is counted, opened in the second half, and its answer had under a third of the tally.
      for (const a of truth.applied.filter(x => x.bonus)) {
        const r = b.rounds[a.k]!;
        expect([a.reason, r.openHalf, r.bonus]).toEqual([REASON.counted, 2, 1]);
        expect(3 * r.tally[a.winner - 1]!).toBeLessThan(sum(r.tally));
      }
      bonuses += truth.applied.filter(x => x.bonus).length;
      multi += truth.players.filter(p => p.tickets > 1).length;
    }
    expect(multi).toBeGreaterThan(0);
    expect(bonuses).toBeGreaterThan(0);
  });

  it('every snapshot of a MODEL battle passes the viewer checks (model/verify.ts), vault included', () => {
    let checked = 0;
    const scenarios: [string, Partial<ModelOptions>][] = [];
    for (let seed = 1; seed <= 24; seed += 1) scenarios.push([`watch ${seed}`, {seed, player: null}], [`play ${seed}`, {seed}]);
    scenarios.push(['cancel', {seed: 5, players: 0}]);
    for (const [name, options] of scenarios) {
      const {m, tick} = model(options);
      for (let i = 0; i < 2000; i += 1) {
        const b = snap(m).battle;
        const failed = verifyBattle(b, {amount: m.inspect().vault}).filter(r => r.status === 'fail');
        expect(failed, `${name}, tick ${i}`).toEqual([]);
        checked += 1;
        if (m.inspect().pendingEvents === 0 && (b.state === BATTLE_STATE.final || b.state === BATTLE_STATE.cancelled)) break;
        tick();
      }
    }
    expect(checked).toBeGreaterThan(5_000);
  });

  it('is deterministic for a seed and differs between seeds', async () => {
    const show = (r: Run) => JSON.stringify({battle: r.snapshots.at(-1)!.battle, truth: r.m.inspect()}, (_k, v: unknown) => (typeof v === 'bigint' ? v.toString() : v instanceof Uint8Array ? [...v] : v));
    const [a, b, c] = await Promise.all([playMatch(39), playMatch(39), playMatch(40)]);
    expect(show(a)).toBe(show(b));
    expect(show(a)).not.toBe(show(c));
  });
});

describe('the simulated crowd never sees the journal answer', () => {
  it('weights are fixed per round shape and map a uniform draw to an outcome', () => {
    expect([crowdWeights(3), crowdWeights(2)]).toEqual([[2, 2, 1], [1, 1]]);
    expect([0, 0.39, 0.4, 0.79, 0.8, 0.999].map(u => weightedOutcome([2, 2, 1], u))).toEqual([1, 1, 2, 2, 3, 3]);
    expect([0, 0.49, 0.5, 0.99].map(u => weightedOutcome([1, 1], u))).toEqual([1, 1, 2, 2]);
  });

  it('picks follow the prior, not the answer: "Nobody" rounds get about a fifth of the picks', () => {
    // FP039 k3 and k7 are answered "Nobody" (outcome 3). A crowd that knew the answer made it the
    // majority almost every time, so the tally at window close gave the answer away.
    const tally = [0, 0, 0];
    for (let seed = 1; seed <= 40; seed += 1) {
      const {m, tick} = model({seed, player: null});
      for (let i = 0; i < 2000 && snap(m).battle.state !== BATTLE_STATE.final; i += 1) tick();
      for (const k of [3, 7]) snap(m).battle.rounds[k]!.tally.forEach((n, i) => (tally[i]! += n));
    }
    const total = tally.reduce((x, y) => x + y, 0);
    expect(total).toBeGreaterThan(150);
    expect(tally[2]! / total).toBeLessThan(0.3);
    expect(tally[2]! / total).toBeGreaterThan(0.1);
  });
});

describe('MODEL source actions go through the program refusals', () => {
  it('join, pick and claim refusals; the spectator has no wallet', async () => {
    const {m, tick} = model({players: 3});
    expect(await m.actions.pick(0, 1)).toMatchObject({ok: false, error: 'NoEntry'});
    expect(await m.actions.claim()).toMatchObject({ok: false, error: 'NoEntry'});
    expect((await m.actions.join()).ok).toBe(true);
    expect(await m.actions.join()).toMatchObject({ok: false, error: 'AlreadyJoined'});
    expect(await m.actions.pick(0, 1)).toMatchObject({ok: false, error: 'NotLive'});
    tick(MODEL_DEFAULTS.joinLeadS);
    expect(snap(m).battle.state).toBe(BATTLE_STATE.live);
    expect(await m.actions.pick(0, 4 as 3)).toMatchObject({ok: false, error: 'InvalidOutcome'});
    expect((await m.actions.pick(0, 2)).ok).toBe(true);
    expect(await m.actions.pick(0, 1)).toMatchObject({ok: false, error: 'AlreadyPicked'});
    expect(await m.actions.pick(5, 1)).toMatchObject({ok: false, error: 'RoundNotOpen'});
    expect(await m.actions.claim()).toMatchObject({ok: false, error: 'NotFinal'});
    expect(await m.actions.finalize()).toMatchObject({ok: false, error: 'NotEnded'});
    expect(snap(m).entry?.picks[0]).toBe(2);
    expect(snap(m).battle.rounds[0]!.tally.reduce((x, y) => x + y, 0)).toBeGreaterThanOrEqual(1);
    m.source.setPlayer(null);
    expect(snap(m).entry).toBeNull();
    expect(await m.actions.refund()).toMatchObject({ok: false, error: 'NoWallet'});
    expect(m.actions.operations().map(o => o.status)).not.toContain('pending');
  });

  it('a pick after window_end is refused like the program does', async () => {
    const {m, tick} = model({players: 2});
    await m.actions.join();
    tick(MODEL_DEFAULTS.joinLeadS + MODEL_DEFAULTS.windowS);
    expect(snap(m).battle.rounds[0]!.status).toBe(ROUND_STATUS.open);
    expect(await m.actions.pick(0, 1)).toMatchObject({ok: false, error: 'WindowClosed'});
  });

  it('too few players cancels at kickoff and every entry is refunded once', async () => {
    const {m, tick} = model({players: 0});
    await m.actions.join();
    expect(await m.actions.refund()).toMatchObject({ok: false, error: 'NotCancelled'});
    tick(MODEL_DEFAULTS.joinLeadS);
    const b = snap(m).battle;
    expect([b.state, b.cancelReason, b.players]).toEqual([BATTLE_STATE.cancelled, 3, 1]);
    expect(await m.actions.join()).toMatchObject({ok: false, error: 'AlreadyJoined'});
    expect((await m.actions.refund()).ok).toBe(true);
    expect(await m.actions.refund()).toMatchObject({ok: false, error: 'AlreadyRefunded'});
    expect([snap(m).battle.refunded, m.inspect().vault]).toEqual([1, 0n]);
    expect(snap(m).entry?.refunded).toBe(true);
  });

  it('joining after the deadline is refused', async () => {
    const {m, tick} = model({players: 2});
    tick(MODEL_DEFAULTS.joinLeadS);
    expect(await m.actions.join()).toMatchObject({ok: false, error: 'NotJoining'});
  });
});

describe('MODEL source as an external store', () => {
  it('keeps one state object until something changes, and notifies on change', async () => {
    const {m, tick} = model({players: 2});
    const first = m.source.getState();
    expect(m.source.getState()).toBe(first);
    let calls = 0;
    const off = m.source.subscribe(() => (calls += 1));
    await m.actions.join();
    expect(calls).toBeGreaterThan(0);
    expect(m.source.getState()).not.toBe(first);
    off();
    const seen = calls;
    tick(MODEL_DEFAULTS.joinLeadS);
    expect(calls).toBe(seen);
  });

  it('a speed factor runs chain time faster and the snapshot clock extrapolates at that rate', () => {
    const {m, tick} = model({speed: 10});
    tick(MODEL_DEFAULTS.joinLeadS);
    const s = snap(m);
    expect(s.battle.state).toBe(BATTLE_STATE.live);
    expect(s.clock.rate).toBe(10);
    expect(chainNowMs(s.clock, s.clock.observedAtMs + 1000)).toBe(Number(s.clock.unix) * 1000 + 10_000);
    expect(m.chainNow()).toBe(START + MODEL_DEFAULTS.joinLeadS);
  });

  it('with timers, an operation is pending until the fake signer lands it', async () => {
    const queue: (() => void)[] = [];
    const timers: Timers = {set: run => queue.push(run), clear: () => undefined};
    const m = createModelBattle({journalText: MODEL_JOURNAL.text, journalSha256: SHA, now: () => 0, timers, startUnix: START, latencyMs: 700});
    const done = m.actions.join();
    expect(m.actions.operations()).toEqual([{id: 'op-1', action: 'join', round: null, outcome: null, status: 'pending', error: null}]);
    queue.splice(0).forEach(run => run());
    expect(await done).toEqual({ok: true, id: 'op-1'});
    expect(m.actions.operations()[0]!.status).toBe('confirmed');
    m.source.dispose();
  });

  it('refuses a journal that is not canonical and a bad match id', () => {
    expect(() => createModelBattle({journalText: MODEL_JOURNAL.text.trimEnd(), journalSha256: SHA, timers: null})).toThrow(/journal refused/);
    expect(() => createModelBattle({journalText: MODEL_JOURNAL.text, journalSha256: 'ab', timers: null})).toThrow(RangeError);
  });
});
