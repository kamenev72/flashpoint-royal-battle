import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import {
  BATTLE_STATE, getBattleDecoder, nextKeeperStep, resolveParams, ROUND_STATUS, type KeeperBattleView, type KeeperPlanAction,
} from '../src/battle/chain/index.js';
import { deriveBirths, journalSha256, parseJournal, schedule } from '../src/battle/journal/index.js';
import { repoRoot } from '../tools/codegen.mjs';

const KICKOFF = 1_800_000_000n, WINDOW = 60n;
type Mutable<T> = { -readonly [K in keyof T]: T[K] };
type Chain = Mutable<Omit<KeeperBattleView, 'rounds'>> & { rounds: Mutable<KeeperBattleView['rounds'][number]>[] };

/** A small model of the program (programs/battle/src/logic.rs) for the keeper's calls: it applies
 * what the executor sends and fails on anything the program would refuse. */
function apply(b: Chain, actions: readonly KeeperPlanAction[], now: bigint) {
  if (actions[0]?.op === 'resolve_round') {
    for (const p of resolveParams(b, actions)) {
      const r = b.rounds[p.round]!;
      assert.equal(r.status, ROUND_STATUS.open, 'RoundNotOpen');
      assert.ok(now >= r.windowEnd, 'WindowOpen');
      assert.ok(p.eventTs <= now, 'EventTimeOutOfOrder: event after now');
      assert.equal(p.answerHalf, b.phase, 'WrongHalf');
      assert.ok(p.eventTs > b.lastEventTs || (p.eventTs === b.lastEventTs && p.round + 1 > b.lastRoundPlusOne), 'EventTimeOutOfOrder');
      Object.assign(r, { status: ROUND_STATUS.applied });
      b.lastEventTs = p.eventTs;
      b.lastRoundPlusOne = p.round + 1;
    }
    return;
  }
  for (const a of actions) {
    const open = b.rounds.slice(0, b.roundsLen).filter(r => r.status === ROUND_STATUS.open);
    switch (a.op) {
      case 'open_round':
        assert.ok(open.length < 4, 'TooManyOpenRounds');
        assert.ok(b.roundsLen < 24, 'TooManyRounds');
        Object.assign(b.rounds[b.roundsLen]!, {
          status: ROUND_STATUS.open, kind: a.kind, team: a.team, outcomes: a.outcomes, crossesHalf: a.crosses_half ? 1 : 0,
          causeSeq: a.cause_seq, openTs: now, windowEnd: now + WINDOW,
        });
        b.roundsLen += 1;
        break;
      case 'close_window': {
        const r = b.rounds[a.k]!;
        assert.ok(r.status === ROUND_STATUS.open && now < r.windowEnd, 'WindowClosed');
        r.windowEnd = now;
        break;
      }
      case 'halftime':
        assert.equal(b.phase, 1, 'WrongHalf');
        assert.ok(open.every(r => r.crossesHalf !== 0), 'FirstHalfRoundOpen');
        b.phase = 2;
        break;
      case 'end_match':
        assert.equal(b.phase, 2, 'WrongHalf');
        assert.equal(open.length, 0, 'RoundsStillOpen');
        b.state = BATTLE_STATE.ended;
        break;
      case 'resolve_round':
        throw new Error('unreachable');
    }
  }
}

// Every journal and vector of the contract gives a driver plan that FP-065's keeper executor runs
// as it is (README §5-6: times from kickoff, schedule from 0): from kickoff on a fresh live battle
// bound to the journal to finalization, with every packet accepted by the program model, every
// planned round opened and applied, and no refusal.
test('battle_journal_plans_run_through_the_keeper_executor_to_the_end', async () => {
  const dir = join(repoRoot(), 'clients/ts/src/battle/journal');
  const files = ['journals', 'vectors'].flatMap(d => readdirSync(join(dir, d))
    .filter(f => f.endsWith('.json') && !f.endsWith('.births.json')).map(f => join(dir, d, f)));
  assert.ok(files.length >= 8, 'the shipped journals and vectors');
  const accounts = JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8'));
  const golden = getBattleDecoder().decode(Uint8Array.from(Buffer.from(accounts.battle.hex, 'hex')));
  for (const file of files) {
    const text = readFileSync(file, 'utf8');
    const parsed = parseJournal(text);
    assert.ok(parsed.ok, file);
    if (!parsed.ok) continue;
    const derived = deriveBirths(parsed.journal, schedule(parsed.journal, 0));
    const plan: readonly KeeperPlanAction[] = derived.plan;
    const matchId = Uint8Array.from(Buffer.from(await journalSha256(text), 'hex'));
    const binding = { matchId, windowSecs: WINDOW, deltaSecs: 10n };
    const b: Chain = {
      state: BATTLE_STATE.live, phase: 1, roundsLen: 0, joinDeadline: KICKOFF, lastEventTs: 0n, lastRoundPlusOne: 0,
      matchId, windowSecs: WINDOW, deltaSecs: 10n,
      rounds: golden.rounds.map(r => ({ ...r, status: 0, causeSeq: 0, windowEnd: 0n, openTs: 0n })),
    };
    let now = KICKOFF, first = true, sends = 0;
    for (let guard = 0; ; guard += 1) {
      assert.ok(guard < 10_000, `${file}: no end`);
      const step = nextKeeperStep({ plan, battle: b, now, blockHeight: 0n, binding, roundsLenSeen: b.roundsLen });
      if (step.kind === 'wait') { now = step.until; continue; }
      if (step.kind === 'send') {
        if (first) assert.equal(step.late, 0n, `${file}: the first call is due at kickoff`);
        first = false;
        apply(b, step.actions, now);
        sends += 1;
        now += 1n;
        continue;
      }
      if (step.kind === 'finalize') { b.state = BATTLE_STATE.final; continue; }
      assert.equal(step.kind, 'done', `${file}: ${step.kind === 'refuse' ? step.reason : step.kind}`);
      break;
    }
    assert.equal(b.roundsLen, derived.births.length, `${file}: every birth opened`);
    assert.ok(b.rounds.slice(0, b.roundsLen).every(r => r.status === ROUND_STATUS.applied), `${file}: every round applied`);
    assert.ok(sends > 0 && b.phase === 2 && b.state === BATTLE_STATE.final, file);
  }
});
