import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { address, AccountRole, createNoopSigner, getBase58Decoder, getProgramDerivedAddress, type Instruction } from '@solana/kit';
import * as g from '../src/generated/index.js';
import { repoRoot } from '../tools/codegen.mjs';
import {
  BONUS_CLAIM_RECORDS, BONUS_FALLBACK_SECS, BONUS_FINAL_FALLBACK, BONUS_FINAL_OPEN, BONUS_FINAL_PASS, BONUS_VALVE_SECS,
  bonusChainOf, bonusClaimFloor, emptyBonusClaim, encodeMarketBonus, encodePositionChain, feedBonusClaim, planBonusClaim,
  type BonusClaimInput,
} from '../src/bonus.js';
import { bonusPassAccount, claimCursorAccount } from '../src/accounts.js';
import { parityMarkets, type ParityMarket } from './bonus-fixtures.js';

const key = (n: number) => address(getBase58Decoder().decode(new Uint8Array(32).fill(n)));
const vectors = JSON.parse(readFileSync(repoRoot() + '/clients/ts/tests/fixtures/abi-vectors.json', 'utf8'));
const marketBase = g.getMarketDecoder().decode(Buffer.from(vectors.vectors.find((v: any) => v.category === 'account' && v.name === 'Market' && v.case === 0).hex, 'hex'));
const program = key(1), RESOLVED_TS = 1_800_001_600n;
const [marketKey, marketBump] = await getProgramDerivedAddress({ programAddress: program, seeds: [new TextEncoder().encode('market'), marketBase.marketId] });
const markets = parityMarkets();
function own(market: ParityMarket, id: number) { return market.records.filter(([who]) => who === id).map(([, record]) => record); }
type Pick = { market: ParityMarket; walletId: number };
/** The first parity wallet that fits: a winner with at most 21 records, one with more than 42, or a loser. */
function pick(fits: (m: ParityMarket, records: g.BuyRecord[], pay: bigint) => boolean): Pick {
  for (const market of markets) for (const wallet of market.wallets) if (fits(market, own(market, wallet.id), wallet.pay)) return { market, walletId: wallet.id };
  throw new Error('no parity wallet fits');
}
const wins = (m: ParityMarket, records: g.BuyRecord[]) => records.some(r => r.outcome === m.frozen.winningOutcome);
const small = pick((m, r, pay) => r.length <= BONUS_CLAIM_RECORDS && pay > 0n && wins(m, r));
const large = pick((m, r, pay) => r.length > 2 * BONUS_CLAIM_RECORDS && pay > 0n);
const loser = pick((m, r) => !wins(m, r));

type Setup = { input: BonusClaimInput; pay: bigint; valve: bigint; records: g.BuyRecord[]; walletId: number; m: ParityMarket };
async function setup(chosen: Pick, overrides: { finalState?: number; rule?: number; status?: number; now?: bigint } = {}): Promise<Setup> {
  const m = chosen.market, walletId = chosen.walletId, records = own(m, walletId), wallet = m.wallets.find(w => w.id === walletId)!;
  const authority = createNoopSigner(key(20 + walletId));
  const finalState = overrides.finalState ?? BONUS_FINAL_PASS;
  const reserved = overrides.rule === 0 ? new Uint8Array(128) : encodeMarketBonus({
    rule: 1, finalState, openSecs: m.frozen.answerSince, lastResumeTs: 0n, resolvedTs: RESOLVED_TS,
    buyChain: await bonusChainOf(m.records.map(([, r]) => r)), scalars: finalState === BONUS_FINAL_PASS ? m.scalars : { tau: 0n, k: 0n, lam: 0n },
  });
  const market: g.Market = { ...marketBase, version: 1, bump: marketBump, k: m.k, status: overrides.status ?? 2, winningOutcome: m.frozen.winningOutcome, rFinal: m.frozen.rFinal, sWinner: m.frozen.sWinner, buyCount: BigInt(m.records.length), paidWinnings: 0n, paidCashback: 0n, cashbackAccrued: 1_000n, reserved };
  const shares = Array.from({ length: 8 }, (_, o) => records.filter(r => r.outcome === o).reduce((s, r) => s + r.shares, 0n));
  const [position, bump] = await g.findPositionPda({ market: marketKey, buyer: authority.address }, { programAddress: program });
  const positionState: g.Position = { discriminator: new Uint8Array(8), version: 1, bump, market: marketKey, authority: authority.address, rentRefundTo: authority.address, shares, grossPaid: records.reduce((s, r) => s + r.gross, 0n), cashbackAccrued: 3n, buyCount: records.length, settled: false, reserved: overrides.rule === 0 ? new Uint8Array(64) : encodePositionChain(await bonusChainOf(records)) };
  const accounts = { programAddress: program, config: key(10), market: marketKey, position, authority, vault: key(11), destination: key(12), usdcMint: key(13), eventAuthority: key(14) };
  return { input: { accounts, market, position: positionState, now: overrides.now ?? RESOLVED_TS + 1n, records }, pay: wallet.pay, valve: wallet.valve, records, walletId, m };
}
const only = (plan: { transactions: readonly (readonly Instruction[])[] }) => { assert.equal(plan.transactions.length, 1); assert.equal(plan.transactions[0]!.length, 1); return plan.transactions[0]![0]!; };
const discriminator = (ix: Instruction) => Array.from(ix.data!.slice(0, 8));

test('a_winner_with_few_records_claims_in_one_transaction_and_is_paid_its_records_claim', async () => {
  const s = await setup(small);
  const plan = await planBonusClaim(s.input);
  assert.equal(plan.path, 'records');
  assert.equal(plan.winnings, s.pay);
  assert.equal(plan.cashback, 3n);
  const ix = only(plan);
  assert.deepEqual(discriminator(ix), Array.from(g.SETTLE_BONUS_DISCRIMINATOR));
  assert.deepEqual(g.getSettleBonusInstructionDataDecoder().decode(ix.data!).records, s.records);
  // No cursor: its slot holds the program id placeholder.
  assert.equal(ix.accounts![8]!.address, program);
  assert.equal(ix.accounts![3]!.address, s.input.accounts.authority.address);
});

test('many_records_go_through_a_cursor_fed_in_measured_chunks', async () => {
  const s = await setup(large);
  const plan = await planBonusClaim(s.input);
  assert.equal(plan.path, 'cursor');
  assert.equal(plan.winnings, s.pay);
  const [cursor] = await g.findClaimCursorPda({ position: s.input.accounts.position }, { programAddress: program });
  const feeds = plan.transactions.slice(0, -1).map(tx => { assert.equal(tx.length, 1); return g.getFeedClaimCursorInstructionDataDecoder().decode(tx[0]!.data!); });
  assert.deepEqual(feeds.map(f => f.expectedCount), feeds.map((_, i) => i * BONUS_CLAIM_RECORDS));
  for (const tx of plan.transactions.slice(0, -1)) {
    const accounts = tx[0]!.accounts!;
    assert.deepEqual([accounts[0]!.address, accounts[1]!.address, accounts[2]!.address, accounts[3]!.address], [marketKey, s.input.accounts.position, s.input.accounts.authority.address, cursor]);
    assert.equal(accounts[2]!.role, AccountRole.WRITABLE_SIGNER);
  }
  assert.ok(feeds.every(f => f.records.length === BONUS_CLAIM_RECORDS));
  const settle = plan.transactions.at(-1)![0]!;
  const rest = g.getSettleBonusInstructionDataDecoder().decode(settle.data!).records;
  assert.ok(rest.length >= 1 && rest.length <= BONUS_CLAIM_RECORDS);
  assert.deepEqual([...feeds.flatMap(f => f.records), ...rest], s.records);
  assert.equal(settle.accounts![8]!.address, cursor);
  // A cursor already fed with the first chunk resumes after it.
  const prefix = await feedBonusClaim(emptyBonusClaim(), s.records.slice(0, BONUS_CLAIM_RECORDS), s.m.frozen, s.m.scalars, s.records.length);
  const open: g.ClaimCursor = { discriminator: new Uint8Array(8), version: 1, bump: 255, position: s.input.accounts.position, authority: s.input.accounts.authority.address, chain: prefix.chain, count: prefix.count, adjustment: prefix.adjustment, winningShares: prefix.winningShares, reserved: new Uint8Array(32) };
  const resumed = await planBonusClaim({ ...s.input, cursor: open });
  assert.equal(resumed.winnings, s.pay);
  assert.equal(resumed.transactions.length, plan.transactions.length - 1);
  assert.equal(g.getFeedClaimCursorInstructionDataDecoder().decode(resumed.transactions[0]![0]!.data!).expectedCount, BONUS_CLAIM_RECORDS);
  // A cursor fed with other records is closed, then the claim is fed from the start.
  for (const changed of [{ ...open, adjustment: open.adjustment + 1n }, { ...open, count: open.count - 1 }, { ...open, winningShares: open.winningShares + 1n }, { ...open, count: s.records.length + 1 }]) {
    const restarted = await planBonusClaim({ ...s.input, cursor: changed });
    assert.equal(restarted.winnings, s.pay);
    assert.deepEqual(restarted.transactions[0]!.map(discriminator), [Array.from(g.CLOSE_CLAIM_CURSOR_DISCRIMINATOR)]);
    assert.deepEqual(restarted.transactions.slice(1).map(tx => tx.map(discriminator)), plan.transactions.map(tx => tx.map(discriminator)));
    assert.equal(g.getFeedClaimCursorInstructionDataDecoder().decode(restarted.transactions[1]![0]!.data!).expectedCount, 0);
  }
  await assert.rejects(() => planBonusClaim({ ...s.input, cursor: { ...open, authority: key(99) } }), /claim cursor identity/);
});

test('a_stale_cursor_with_few_records_is_closed_in_the_settling_transaction_and_not_passed_on', async () => {
  const s = await setup(small);
  const [cursorKey] = await g.findClaimCursorPda({ position: s.input.accounts.position }, { programAddress: program });
  const stale: g.ClaimCursor = { discriminator: new Uint8Array(8), version: 1, bump: 255, position: s.input.accounts.position, authority: s.input.accounts.authority.address, chain: new Uint8Array(32).fill(1), count: 1, adjustment: 0n, winningShares: 0n, reserved: new Uint8Array(32) };
  const plan = await planBonusClaim({ ...s.input, cursor: stale });
  assert.equal(plan.path, 'records');
  assert.equal(plan.winnings, s.pay);
  assert.equal(plan.transactions.length, 1);
  assert.deepEqual(plan.transactions[0]!.map(discriminator), [Array.from(g.CLOSE_CLAIM_CURSOR_DISCRIMINATOR), Array.from(g.SETTLE_BONUS_DISCRIMINATOR)]);
  const [close, settle] = plan.transactions[0]!;
  assert.equal(close!.accounts![3]!.address, cursorKey);
  assert.deepEqual(g.getSettleBonusInstructionDataDecoder().decode(settle!.data!).records, s.records);
  // The cursor closed just before is omitted: its slot holds the program id placeholder.
  assert.equal(settle!.accounts![8]!.address, program);
});

test('wrong_foreign_or_partial_records_and_wrong_rule_are_refused_before_signing', async () => {
  const s = await setup(small), other = own(large.market, large.walletId);
  const tampered = s.records.map((r, i) => (i === 0 ? { ...r, since: r.since + 1 } : r));
  await assert.rejects(() => planBonusClaim({ ...s.input, records: tampered }), /records do not match the position/);
  await assert.rejects(() => planBonusClaim({ ...s.input, records: other }), /Rule-1 refused/);
  const several = await setup(pick((m, r, pay) => r.length >= 2 && r.length <= BONUS_CLAIM_RECORDS && pay > 0n && wins(m, r)));
  await assert.rejects(() => planBonusClaim({ ...several.input, records: several.records.slice(1) }), /records do not match the position/);
  // An empty list is no records: before the valve delay a winner must bring them.
  await assert.rejects(() => planBonusClaim({ ...s.input, records: [] }), /records required/);
  await assert.rejects(() => planBonusClaim({ ...s.input, records: [...s.records, s.records[0]!] }), /too many records/);
  const rule0 = await setup(small, { rule: 0 });
  await assert.rejects(() => planBonusClaim(rule0.input), /records on a rule-0 market/);
  const bad = { ...s.input.market, reserved: Uint8Array.from(s.input.market.reserved, (b, i) => (i === 0 ? 2 : b)) };
  await assert.rejects(() => planBonusClaim({ ...s.input, market: bad }), /market layout/);
});

test('a_claim_above_what_the_market_still_owes_is_refused', async () => {
  const s = await setup(small);
  const owed = s.input.market.rFinal - s.pay;
  await assert.rejects(() => planBonusClaim({ ...s.input, market: { ...s.input.market, paidWinnings: owed + 1n } }), /claim exceeds the reserve/);
  assert.equal((await planBonusClaim({ ...s.input, market: { ...s.input.market, paidWinnings: owed } })).winnings, s.pay);
  await assert.rejects(() => planBonusClaim({ ...s.input, market: { ...s.input.market, paidCashback: 998n } }), /claim exceeds the reserve/);
  await assert.rejects(() => planBonusClaim({ ...s.input, position: { ...s.input.position, settled: true } }), /already settled/);
  await assert.rejects(() => planBonusClaim({ ...s.input, position: { ...s.input.position, authority: key(98) } }), /position identity/);
  await assert.rejects(() => planBonusClaim({ ...s.input, accounts: { ...s.input.accounts, position: key(97) } }), /position identity/);
  // A decoded market that is not the account claimed against.
  await assert.rejects(() => planBonusClaim({ ...s.input, market: { ...s.input.market, marketId: new Uint8Array(32).fill(5) } }), /market identity/);
  await assert.rejects(() => planBonusClaim({ ...s.input, market: { ...s.input.market, bump: marketBump ^ 1 } }), /market identity/);
});

test('without_records_the_valve_pays_after_thirty_days_and_never_beats_the_records_claim', async () => {
  const s = await setup(small);
  await assert.rejects(() => planBonusClaim({ ...s.input, records: null, now: RESOLVED_TS + BONUS_VALVE_SECS - 1n, allow: { valve: true } }), /records required/);
  // The valve pays less and cannot be undone: refused unless allowed.
  await assert.rejects(() => planBonusClaim({ ...s.input, records: [], now: RESOLVED_TS + BONUS_VALVE_SECS }), /must be allowed/);
  const plan = await planBonusClaim({ ...s.input, records: null, now: RESOLVED_TS + BONUS_VALVE_SECS, allow: { valve: true } });
  assert.equal(plan.path, 'valve');
  assert.equal(plan.winnings, s.valve);
  assert.ok(plan.winnings <= s.pay);
  assert.deepEqual(discriminator(only(plan)), Array.from(g.SETTLE_BONUS_VALVE_DISCRIMINATOR));
});

test('before_a_pass_the_fallback_after_seven_days_pays_today_s_claim', async () => {
  const open = await setup(small, { finalState: BONUS_FINAL_OPEN });
  await assert.rejects(() => planBonusClaim({ ...open.input, now: RESOLVED_TS + BONUS_FALLBACK_SECS - 1n, allow: { fallback: true } }), /bonus pass not final/);
  // The fallback ends the bonus for the whole market: refused unless allowed.
  await assert.rejects(() => planBonusClaim({ ...open.input, now: RESOLVED_TS + BONUS_FALLBACK_SECS }), /must be allowed/);
  const plan = await planBonusClaim({ ...open.input, now: RESOLVED_TS + BONUS_FALLBACK_SECS, allow: { fallback: true } });
  assert.equal(plan.transactions[0]![0]!.accounts![0]!.address, marketKey);
  assert.equal(plan.path, 'fallback');
  assert.deepEqual(plan.transactions[0]!.map(discriminator), [Array.from(g.BONUS_FALLBACK_DISCRIMINATOR), Array.from(g.SETTLE_POSITION_DISCRIMINATOR)]);
  const winning = open.input.position.shares[open.m.frozen.winningOutcome]!;
  assert.equal(plan.winnings, bonusClaimFloor(open.m.frozen.rFinal, winning, open.m.frozen.sWinner));
  const after = await setup(small, { finalState: BONUS_FINAL_FALLBACK });
  const quo = await planBonusClaim(after.input);
  assert.equal(quo.path, 'status-quo');
  assert.equal(quo.winnings, plan.winnings);
  assert.deepEqual(discriminator(only(quo)), Array.from(g.SETTLE_POSITION_DISCRIMINATOR));
});

test('losers_rule0_and_void_positions_settle_as_today', async () => {
  const lost = await planBonusClaim((await setup(loser)).input);
  assert.deepEqual([lost.path, lost.winnings, lost.cashback], ['cashback', 0n, 3n]);
  const rule0 = await setup(small, { rule: 0 });
  const quo = await planBonusClaim({ ...rule0.input, records: null });
  const winning = rule0.input.position.shares[rule0.m.frozen.winningOutcome]!;
  assert.deepEqual([quo.path, quo.winnings], ['status-quo', bonusClaimFloor(rule0.m.frozen.rFinal, winning, rule0.m.frozen.sWinner)]);
  const voided = await setup(small, { status: 3 });
  await assert.rejects(() => planBonusClaim(voided.input), /records on a void market/);
  const refund = await planBonusClaim({ ...voided.input, records: null });
  assert.deepEqual([refund.path, refund.winnings, refund.cashback, refund.refund], ['refund', 0n, 0n, voided.input.position.grossPaid]);
  const paused = await setup(small, { status: 1 });
  await assert.rejects(() => planBonusClaim(paused.input), /market not final/);
});

test('a_cursor_the_path_does_not_use_is_closed_first_and_empty_records_count_as_none', async () => {
  const lost = await setup(loser);
  const [cursorKey] = await g.findClaimCursorPda({ position: lost.input.accounts.position }, { programAddress: program });
  const cursor: g.ClaimCursor = { discriminator: new Uint8Array(8), version: 1, bump: 255, position: lost.input.accounts.position, authority: lost.input.accounts.authority.address, chain: new Uint8Array(32).fill(1), count: 1, adjustment: 0n, winningShares: 0n, reserved: new Uint8Array(32) };
  const plan = await planBonusClaim({ ...lost.input, cursor });
  assert.equal(plan.path, 'cashback');
  assert.deepEqual(plan.transactions[0]!.map(discriminator), [Array.from(g.CLOSE_CLAIM_CURSOR_DISCRIMINATOR), Array.from(g.SETTLE_POSITION_DISCRIMINATOR)]);
  assert.equal(plan.transactions[0]![0]!.accounts![3]!.address, cursorKey);
  await assert.rejects(() => planBonusClaim({ ...lost.input, cursor: { ...cursor, authority: key(95) } }), /claim cursor identity/);
  const rule0 = await setup(small, { rule: 0 });
  assert.equal((await planBonusClaim({ ...rule0.input, records: [] })).path, 'status-quo');
  // Every path that settles without the cursor closes it first.
  const close = Array.from(g.CLOSE_CLAIM_CURSOR_DISCRIMINATOR), settle = Array.from(g.SETTLE_POSITION_DISCRIMINATOR);
  const winner = await setup(small);
  const own = { ...cursor, position: winner.input.accounts.position, authority: winner.input.accounts.authority.address };
  const valve = await planBonusClaim({ ...winner.input, records: null, cursor: own, now: RESOLVED_TS + BONUS_VALVE_SECS, allow: { valve: true } });
  assert.deepEqual(valve.transactions[0]!.map(discriminator), [close, Array.from(g.SETTLE_BONUS_VALVE_DISCRIMINATOR)]);
  const after = await setup(small, { finalState: BONUS_FINAL_FALLBACK });
  const quo = await planBonusClaim({ ...after.input, cursor: { ...own, position: after.input.accounts.position, authority: after.input.accounts.authority.address } });
  assert.deepEqual(quo.transactions[0]!.map(discriminator), [close, settle]);
  const pending = await setup(small, { finalState: BONUS_FINAL_OPEN });
  const fallback = await planBonusClaim({ ...pending.input, cursor: { ...own, position: pending.input.accounts.position, authority: pending.input.accounts.authority.address }, now: RESOLVED_TS + BONUS_FALLBACK_SECS, allow: { fallback: true } });
  assert.deepEqual(fallback.transactions[0]!.map(discriminator), [close, Array.from(g.BONUS_FALLBACK_DISCRIMINATOR), settle]);
  const voided = await setup(small, { status: 3 });
  const refund = await planBonusClaim({ ...voided.input, records: null, cursor: { ...own, position: voided.input.accounts.position, authority: voided.input.accounts.authority.address } });
  assert.deepEqual(refund.transactions[0]!.map(discriminator), [close, settle]);
});

test('pass_and_cursor_readers_check_owner_pda_bump_and_binding', async () => {
  const market = key(30), cranker = key(31), position = key(32), authority = key(33);
  const [passKey, passBump] = await g.findPassPda({ market, cranker }, { programAddress: program });
  const [cursorKey, cursorBump] = await g.findClaimCursorPda({ position }, { programAddress: program });
  const pass = { version: 1, bump: passBump, market, cranker, lam: 1n, chain: new Uint8Array(32), count: 2n, profit: 3n, need: 0n, give: 1n, giveHi: 2n, giveMax: 3n, reserved: new Uint8Array(32) };
  const cursor = { version: 1, bump: cursorBump, position, authority, chain: new Uint8Array(32), count: 1, adjustment: -4n, winningShares: 9n, reserved: new Uint8Array(32) };
  const passAccount = (value: typeof pass, at = passKey, owner = program) => ({ address: at, owner, data: g.getBonusPassEncoder().encode(value) });
  const cursorAccount = (value: typeof cursor, at = cursorKey, owner = program) => ({ address: at, owner, data: g.getClaimCursorEncoder().encode(value) });
  assert.equal((await bonusPassAccount(passAccount(pass), program, market, cranker)).count, 2n);
  assert.equal((await claimCursorAccount(cursorAccount(cursor), program, position, authority)).adjustment, -4n);
  for (const bad of [passAccount(pass, key(40)), passAccount(pass, passKey, key(41)), passAccount({ ...pass, bump: (passBump ^ 1) as typeof passBump }), passAccount({ ...pass, cranker: key(42) }), passAccount({ ...pass, version: 2 }), passAccount({ ...pass, reserved: new Uint8Array(32).fill(1) })])
    await assert.rejects(() => bonusPassAccount(bad, program, market, cranker));
  for (const bad of [cursorAccount(cursor, key(43)), cursorAccount(cursor, cursorKey, key(44)), cursorAccount({ ...cursor, bump: (cursorBump ^ 1) as typeof cursorBump }), cursorAccount({ ...cursor, authority: key(45) }), cursorAccount({ ...cursor, position: key(46) }), cursorAccount({ ...cursor, reserved: new Uint8Array(32).fill(1) })])
    await assert.rejects(() => claimCursorAccount(bad, program, position, authority));
});
