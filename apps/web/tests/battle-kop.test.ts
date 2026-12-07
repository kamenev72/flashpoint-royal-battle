// Piggy bank -> boost (src/battle/model/kop.ts, decision 2026-12-07): the ledger rules and their
// money, then the MODEL integration on the FP039 scripted match (out players answer for points,
// the battle itself is unchanged).
import {createHash} from 'node:crypto';
import {describe, expect, it} from 'vitest';
import {MODEL_JOURNAL} from '../src/battle/journals';
import {decimals, KopLedger, waterfill} from '../src/battle/model/kop';
import {createModelBattle, type ModelBattle, type ModelOptions} from '../src/battle/source/model-source';
import type {RoundCard} from '../src/battle/model/screen-state';
import {kopCard} from '../src/battle/ui/battle-screen';
import {BATTLE_STATE, ROUND_STATUS} from '../src/battle/source/types';

const TICKET = 10_000_000;
const SHA = createHash('sha256').update(MODEL_JOURNAL.text).digest('hex');
const START = 1_800_000_000;

describe('KOP ledger', () => {
  it('splits every ticket into a seat and a piggy-bank share', () => {
    const k = new KopLedger(TICKET);
    expect([k.seatPerTicket, k.piggyPerTicket]).toEqual([9_000_000, 1_000_000]);
    k.join('a', 1);
    k.join('b', 3);
    expect(k.piggyMicro).toBe(4_000_000);
    expect(() => k.join('a', 1)).toThrow(/twice/);
    expect(() => new KopLedger(TICKET, {lam: 1})).toThrow(RangeError);
  });

  it('a right answer scores tickets x min(cap, answered / right); wrong, missing and void score 0', () => {
    const k = new KopLedger(TICKET);
    for (const [a, t] of [['a', 1], ['b', 2], ['c', 1], ['d', 1]] as const) k.join(a, t);
    // a right (1 ticket), b wrong (2), c right (1), d no answer: answered 4 tickets, right 2.
    const picks: Record<string, number> = {a: 1, b: 2, c: 1, d: 0};
    const r = k.resolve(0, 1, x => picks[x]!);
    expect([r.answered, r.right, r.rate]).toEqual([4, 2, 2]);
    expect(['a', 'b', 'c', 'd'].map(x => k.view(x)!.points)).toEqual([2, 0, 2, 0]);
    // void (winner 0) and a round nobody got right score nothing and do not move R.
    expect(k.resolve(1, 0, x => picks[x]!).rate).toBe(0);
    expect(k.resolve(2, 3, x => picks[x]!).rate).toBe(0);
    expect(k.rateSum).toBe(2);
    // the cap: one right ticket out of 40 answering scores 10, not 40.
    const big = new KopLedger(TICKET);
    big.join('solo', 1);
    big.join('crowd', 39);
    expect(big.resolve(0, 1, x => (x === 'solo' ? 1 : 2)).rate).toBe(10);
  });

  it('an out player answers once per round through linePick, never after full time', () => {
    const k = new KopLedger(TICKET);
    k.join('a', 1);
    k.join('b', 1);
    expect(k.linePick('a', 0, 2)).toBe(true);
    expect(k.linePick('a', 0, 1)).toBe(false);
    expect(k.linePick('nobody', 0, 1)).toBe(false);
    // b's own battle pick is used; a has none and answers with its line pick.
    k.resolve(0, 2, x => (x === 'b' ? 1 : 0));
    expect([k.view('a')!.points, k.view('b')!.points]).toEqual([2, 0]);
    k.finish(() => false);
    expect(k.linePick('a', 1, 1)).toBe(false);
  });

  it('survivors are topped up to tickets x R, so per ticket no survivor has fewer points than a knocked-out player', () => {
    // Property over random games: random tickets, answers and survivors.
    let seed = 7;
    const rnd = () => ((seed = (seed * 1103515245 + 12345) >>> 0) / 2 ** 32);
    for (let game = 0; game < 300; game += 1) {
      const k = new KopLedger(TICKET);
      const players = Array.from({length: 2 + Math.floor(rnd() * 30)}, (_, i) => ({a: `p${i}`, t: 1 + Math.floor(rnd() * 3)}));
      for (const p of players) k.join(p.a, p.t);
      const alive = new Set(players.map(p => p.a));
      for (let r = 0; r < 1 + Math.floor(rnd() * 8); r += 1) {
        const outcomes = rnd() < 0.5 ? 2 : 3, winner = rnd() < 0.1 ? 0 : 1 + Math.floor(rnd() * outcomes);
        const picks = new Map(players.map(p => [p.a, rnd() < 0.15 ? 0 : 1 + Math.floor(rnd() * outcomes)]));
        k.resolve(r, winner, a => picks.get(a)!);
        for (const p of players) if (alive.size > 1 && winner > 0 && picks.get(p.a) !== winner && rnd() < 0.7) alive.delete(p.a);
      }
      k.finish(a => alive.has(a));
      const per = (a: string, t: number) => k.view(a)!.points / t;
      const minSurvivor = Math.min(...players.filter(p => alive.has(p.a)).map(p => per(p.a, p.t)));
      const maxOut = Math.max(0, ...players.filter(p => !alive.has(p.a)).map(p => per(p.a, p.t)));
      expect(minSurvivor + 1e-9).toBeGreaterThanOrEqual(maxOut);
      // boosts per ticket follow the same order, and the piggy bank is paid out in full.
      const boost = (a: string, t: number) => k.boosts!.get(a)! / t;
      expect(Math.min(...players.filter(p => alive.has(p.a)).map(p => boost(p.a, p.t))) + 1e-6)
        .toBeGreaterThanOrEqual(Math.max(0, ...players.filter(p => !alive.has(p.a)).map(p => boost(p.a, p.t))));
      expect(Math.abs(k.allocated() - k.piggyMicro)).toBeLessThan(1e-3);
    }
  });

  it('caps a boost at one ticket price per ticket and shares the excess; without points, splits by tickets', () => {
    expect(waterfill(100, [8, 1, 1], [50, 50, 50], [true, true, true]).alloc).toEqual([50, 25, 25]);
    const capped = waterfill(200, [8, 1, 1], [50, 50, 50], [true, true, true]);
    expect([capped.alloc, capped.rest]).toEqual([[50, 50, 50], 50]);
    const k = new KopLedger(TICKET);
    for (const a of ['a', 'b', 'c']) k.join(a, 1);
    k.finish(() => false);
    expect([...k.boosts!.values()]).toEqual([1_000_000, 1_000_000, 1_000_000].map(x => x));
  });

  it('splits the rest by tickets among zero-point players when every point holder is capped', () => {
    const k = new KopLedger(TICKET);
    k.join('solo', 1);
    for (let i = 0; i < 29; i += 1) k.join(`z${i}`, 1);
    k.resolve(0, 1, a => (a === 'solo' ? 1 : 0));
    k.finish(() => false);
    // 30 USDC in the piggy bank: the only point holder is capped at one ticket (10 USDC), the other
    // 20 USDC goes by tickets to the 29 players without points.
    expect(k.boosts!.get('solo')).toBe(TICKET);
    for (let i = 0; i < 29; i += 1) expect(k.boosts!.get(`z${i}`)).toBeCloseTo(20_000_000 / 29, 3);
    expect(Math.abs(k.allocated() - k.piggyMicro)).toBeLessThan(1e-3);
  });

  it('a cancelled battle refunds every ticket\'s piggy-bank share and gives no boost', () => {
    const k = new KopLedger(TICKET);
    k.join('a', 1);
    k.join('b', 3);
    expect(k.refundOf('a')).toBe(0);
    k.cancel();
    expect([k.cancelled, k.refundOf('a'), k.refundOf('b'), k.boostOf('a', () => true)]).toEqual([true, 1_000_000, 3_000_000, 0]);
    // seat refunds (9 per ticket) + piggy-bank refunds = tickets x ticket.
    expect(4 * k.seatPerTicket + k.refundOf('a') + k.refundOf('b')).toBe(4 * TICKET);
    expect(k.linePick('a', 0, 1)).toBe(false);
  });

  it('formats points and seat sizes without floating noise', () => {
    expect([decimals(2, 1), decimals(4.95, 1), decimals(1.1, 2), decimals(0, 2), decimals(-1, 1)]).toEqual(['2.0', '5.0', '1.10', '0.00', '0.0']);
  });
});

function model(extra: Partial<ModelOptions> = {}): {m: ModelBattle; tick: (seconds?: number) => void} {
  let wall = 0;
  const m = createModelBattle({journalText: MODEL_JOURNAL.text, journalSha256: SHA, now: () => wall, timers: null, startUnix: START, ...extra});
  return {m, tick: (seconds = 1) => {
    wall += seconds * 1000;
    m.advance();
  }};
}

function runToFinal(m: ModelBattle, tick: () => void, each: () => void = () => undefined): void {
  for (let i = 0; i < 3000; i += 1) {
    tick();
    each();
    const s = m.source.getState();
    if (s.status === 'ready' && s.snapshot.battle.state === BATTLE_STATE.final && m.inspect().pendingEvents === 0) return;
  }
  throw new Error('match did not finish');
}

describe('the out player\'s round card with the piggy bank', () => {
  const card: RoundCard = {k: 3, kind: 0, team: 0, outcomes: 3, title: 'Next goal', labels: ['A', 'B', 'Nobody'], cause: null,
    windowEnd: 0n, remainingMs: 5000, state: 'round_open', myPick: 0, canPick: false, blocked: 'out', tally: null};
  it('can answer an open round once; a battle pick made before the knock-out stays the answer', () => {
    expect(kopCard(card, 0)).toMatchObject({canPick: true, blocked: null, myPick: 0});
    expect(kopCard(card, 2)).toMatchObject({canPick: false, blocked: 'picked', myPick: 2});
    expect(kopCard({...card, myPick: 1}, 0)).toMatchObject({canPick: false, blocked: 'picked', myPick: 1});
    expect(kopCard({...card, state: 'window_closed'}, 0)).toMatchObject({canPick: false, blocked: 'closed'});
    expect(kopCard({...card, state: 'round_closing'}, 0)).toMatchObject({canPick: false, blocked: 'closing'});
  });
});

describe('KOP in the MODEL source', () => {
  it('a cancelled MODEL battle refunds the seat and the piggy-bank share: together the ticket', async () => {
    const {m, tick} = model({players: 0, kop: true, entryAmount: 9_000_000n});
    expect((await m.actions.join()).ok).toBe(true);
    for (let i = 0; i < 120; i += 1) tick();
    const st = m.kop!.get(), s = m.source.getState();
    if (s.status !== 'ready') throw new Error(s.status);
    expect(s.snapshot.battle.state).toBe(BATTLE_STATE.cancelled);
    expect(st.cancelled).toBe(true);
    expect(Number(s.snapshot.battle.entryAmount) + st.me!.refundMicro).toBe(st.ticketMicro);
    expect(st.me!.boostMicro).toBe(0);
  });

  it('never changes the battle: the same seed plays the same rounds, lives and money with and without it', async () => {
    for (const seed of [39, 7, 123]) {
      const off = model({seed}), on = model({seed, kop: true});
      expect((await off.m.actions.join()).ok).toBe(true);
      expect((await on.m.actions.join()).ok).toBe(true);
      runToFinal(off.m, () => off.tick());
      runToFinal(on.m, () => on.tick());
      const a = off.m.inspect(), b = on.m.inspect();
      expect(b.applied).toEqual(a.applied);
      expect(b.players.map(p => [p.address, p.tickets, p.lives, p.picks])).toEqual(a.players.map(p => [p.address, p.tickets, p.lives, p.picks]));
      expect(b.vault).toBe(a.vault);
      expect(off.m.kop).toBeNull();
    }
  });

  it('an out player answers open rounds for points, once each, and gets a boost at full time; the piggy bank is paid out in full', async () => {
    const {m, tick} = model({seed: 39, kop: true, entryAmount: 9_000_000n});
    expect((await m.actions.join()).ok).toBe(true);
    const kop = m.kop!;
    expect(kop.get().ticketMicro).toBe(10_000_000);
    let answered = 0, refusedWhileAlive = false;
    runToFinal(m, tick, () => {
      const s = m.source.getState();
      if (s.status !== 'ready') return;
      const b = s.snapshot.battle, me = kop.get().me!;
      for (let k = 0; k < b.roundsLen; k += 1) {
        const r = b.rounds[k]!;
        if (r.status !== ROUND_STATUS.open || me.linePicks.has(k)) continue;
        if (me.alive) {
          // Alive players pick in the battle; the line pick is refused for them.
          if (!refusedWhileAlive) refusedWhileAlive = kop.linePick(k, 1) === false;
          continue;
        }
        // Out: answer the first outcome; a second answer to the same round is refused.
        expect(kop.linePick(k, 1)).toBe(true);
        expect(kop.linePick(k, 2)).toBe(false);
        answered += 1;
      }
    });
    const st = kop.get();
    expect(refusedWhileAlive).toBe(true);
    expect(st.finished).toBe(true);
    expect(st.me).not.toBeNull();
    // The local player never picks in the battle here (it rides the round majority), is knocked
    // out once a majority is wrong and answers for the piggy bank from then on.
    expect(answered).toBeGreaterThan(0);
    expect(st.me!.linePicks.size).toBe(answered);
    expect(st.me!.boostMicro).toBeGreaterThanOrEqual(0);
    expect(st.me!.boostMicro).toBeLessThanOrEqual(st.ticketMicro);
    expect(st.piggyMicro).toBe(1_000_000 * (m.inspect().players.reduce((x, p) => x + p.tickets, 0)));
  });
});
