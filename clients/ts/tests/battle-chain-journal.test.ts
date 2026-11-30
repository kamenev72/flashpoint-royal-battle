import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { BATTLE_STATE, checkKeeperPlan, getBattleDecoder, nextKeeperStep, ROUND_STATUS, type KeeperPlanAction } from '../src/battle/chain/index.js';
import { birthsFile, birthsFileText, deriveBirths, journalSha256, parseJournal, schedule } from '../src/battle/journal/index.js';
import { repoRoot } from '../tools/codegen.mjs';

// The journal of the step 3b localhost cycle (tools/battle/journals): a penalty is awarded while a
// resolve batch is held for open windows, so the live keeper closes windows earlier than the plan.
const dir = join(repoRoot(), 'tools/battle/journals');
const text = readFileSync(join(dir, 'fp065-localhost.json'), 'utf8');
const birthsText = readFileSync(join(dir, 'fp065-localhost.births.json'), 'utf8');
const PARAMS = { window_s: 30, delta_s: 5, late_s: 60, max_open: 4, max_rounds: 24, flat_s: 50, ratio: 100, halftime_s: 900 };
/** The journal's closing kinds (births.ts closes every open window on them). */
const CLOSING = new Set(['var_start', 'penalty_awarded', 'feed_gap']);

async function load() {
  const parsed = parseJournal(text);
  assert.ok(parsed.ok);
  if (!parsed.ok) throw new Error('journal');
  const at = schedule(parsed.journal, 0, { flat_s: PARAMS.flat_s, ratio: PARAMS.ratio, halftime_s: PARAMS.halftime_s });
  const derived = deriveBirths(parsed.journal, at, PARAMS);
  const closes = parsed.journal.events.flatMap((e, i) => CLOSING.has(e.kind) ? [{ seq: e.seq, at: at[i]! }] : []);
  return { journal: parsed.journal, at, derived, closes, plan: derived.plan as readonly KeeperPlanAction[] };
}

test('localhost_journal_births_are_golden_and_the_plan_holds_a_batch_over_a_penalty', async () => {
  const { journal, at, derived, closes, plan } = await load();
  assert.equal(birthsFileText(birthsFile(journal, await journalSha256(text), PARAMS)), birthsText);
  assert.deepEqual(at, [0, 50, 60, 62, 112, 162, 212, 262]);
  assert.equal(derived.births.length, 7);
  assert.deepEqual(derived.skipped, []);
  assert.deepEqual(closes, [{ seq: 4, at: 62 }]);
  // The goal at 60 answers round 1, held until its window and round 2's end at 80; the reducer
  // then opens round 3 and closes only it, at 80, for the penalty at 62.
  assert.deepEqual(plan.filter(a => a.op === 'resolve_round' && a.k === 1), [{ op: 'resolve_round', at: 80, k: 1, winner: 1, event_at: 60, answer_half: 1, batch: 1 }]);
  assert.deepEqual(plan.filter(a => a.op === 'close_window'), [{ op: 'close_window', at: 80, k: 3 }]);
  assert.deepEqual(derived.births.map(b => b.void_hint), [null, 'first_window', null, 'first_window', null, null, null]);
  assert.equal(checkKeeperPlan(plan, closes), null);
});

test('localhost_journal_live_keeper_closes_at_the_penalty_not_after_the_held_batch', async () => {
  const { plan, closes } = await load();
  const KICKOFF = 1_800_000_000n, journalMatch = new Uint8Array(32).fill(1);
  const golden = getBattleDecoder().decode(Uint8Array.from(Buffer.from(JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8')).battle.hex, 'hex')));
  const opens = plan.filter((a): a is Extract<KeeperPlanAction, { op: 'open_round' }> => a.op === 'open_round');
  const chainRound = (k: number, openAt: number, status: number = ROUND_STATUS.open) => {
    const a = opens[k]!;
    return { ...golden.rounds[k]!, status, kind: a.kind, team: a.team, outcomes: a.outcomes, crossesHalf: a.crosses_half ? 1 : 0, causeSeq: a.cause_seq, openTs: KICKOFF + BigInt(openAt), windowEnd: KICKOFF + BigInt(openAt + 30) };
  };
  // At 62 rounds 0 (applied), 1 and 2 (open until 80) are on chain; the plan waits for 80.
  const rounds = [chainRound(0, 0, ROUND_STATUS.applied), chainRound(1, 50), chainRound(2, 50), ...golden.rounds.slice(3)];
  const battle = { ...golden, state: BATTLE_STATE.live, phase: 1, roundsLen: 3, joinDeadline: KICKOFF, lastEventTs: KICKOFF + 50n, lastRoundPlusOne: 1, matchId: journalMatch, windowSecs: 30n, deltaSecs: 5n, rounds };
  const input = { plan, battle, blockHeight: 0n, binding: { matchId: journalMatch, windowSecs: 30n, deltaSecs: 5n } };
  assert.deepEqual(nextKeeperStep({ ...input, now: KICKOFF + 61n, closes }), { kind: 'wait', index: 4, until: KICKOFF + 62n }, 'wakes for the penalty');
  assert.deepEqual(nextKeeperStep({ ...input, now: KICKOFF + 61n }), { kind: 'wait', index: 4, until: KICKOFF + 80n });
  assert.deepEqual(nextKeeperStep({ ...input, now: KICKOFF + 62n, closes }), { kind: 'close', rounds: [1, 2], late: 0n });
  // Round 3, born at 80 from the goal at 60 (before the penalty), is closed as soon as it opens.
  const later = [chainRound(0, 0, ROUND_STATUS.applied), { ...chainRound(1, 50, ROUND_STATUS.applied), windowEnd: KICKOFF + 62n }, { ...chainRound(2, 50), windowEnd: KICKOFF + 62n }, chainRound(3, 81), ...golden.rounds.slice(4)];
  assert.deepEqual(nextKeeperStep({ ...input, battle: { ...battle, roundsLen: 4, lastEventTs: KICKOFF + 60n, lastRoundPlusOne: 2, rounds: later }, now: KICKOFF + 82n, closes }), { kind: 'close', rounds: [3], late: 2n });
});
