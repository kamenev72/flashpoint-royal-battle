import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  BONUS_FINAL_FALLBACK, BONUS_FINAL_OPEN, BONUS_FINAL_PASS, BONUS_ONE, bonusChainOf, bonusRecordsClaim, bonusValveWinnings,
  buyRecordBytes, decodeMarketBonus, decodePositionChain, encodeMarketBonus, encodePositionChain, marketBonus, openSecsAt,
  positionChain, type MarketBonus,
} from '../src/bonus.js';
import type { Market, Position } from '../src/generated/index.js';
import { parityMarkets } from './bonus-fixtures.js';

const hex = (bytes: Uint8Array) => Buffer.from(bytes).toString('hex');

test('rule1_claims_and_chains_match_the_round5_reference_vectors', async () => {
  const markets = parityMarkets();
  assert.equal(markets.length, 200);
  let wallets = 0;
  for (const market of markets) {
    assert.equal(hex(await bonusChainOf(market.records.map(([, record]) => record))), market.chain, `market ${market.index}`);
    let paid = 0n;
    for (const wallet of market.wallets) {
      const own = market.records.filter(([id]) => id === wallet.id).map(([, record]) => record);
      assert.equal(own.length, wallet.count);
      assert.equal(hex(await bonusChainOf(own)), wallet.chain);
      const pay = await bonusRecordsClaim(own, market.frozen, market.scalars);
      assert.equal(pay, wallet.pay, `market ${market.index} wallet ${wallet.id}`);
      const shares = own.filter(record => record.outcome === market.frozen.winningOutcome).reduce((sum, record) => sum + record.shares, 0n);
      const valve = bonusValveWinnings(shares, wallet.count, market.frozen, market.scalars.tau);
      assert.equal(valve, wallet.valve, `market ${market.index} wallet ${wallet.id} valve`);
      assert.ok(valve <= pay, 'the valve never beats the records claim');
      paid += pay; wallets += 1;
    }
    assert.equal(paid, market.paid);
    assert.ok(paid <= market.frozen.rFinal, 'claims stay within R');
  }
  assert.equal(wallets, 1042);
});

test('a_tampered_foreign_or_partial_record_list_does_not_claim', async () => {
  const market = parityMarkets().find(m => m.wallets.some(w => w.count >= 3))!;
  const wallet = market.wallets.find(w => w.count >= 3)!;
  const own = market.records.filter(([id]) => id === wallet.id).map(([, record]) => record);
  const changed = own.map((record, i) => (i === 1 ? { ...record, gross: record.gross + 1n } : record));
  // Whole-list claims are self-consistent; a position's chain is what pins them (bonus-claim tests).
  assert.notEqual(hex(await bonusChainOf(changed)), wallet.chain);
  assert.notEqual(hex(await bonusChainOf(own.slice(1))), wallet.chain);
  assert.notEqual(hex(await bonusChainOf([...own].reverse())), wallet.chain);
});

const rule1 = (overrides: Partial<MarketBonus> = {}): MarketBonus => ({
  rule: 1, finalState: BONUS_FINAL_PASS, openSecs: 1_200, lastResumeTs: -7n, resolvedTs: 1_800_001_600n,
  buyChain: new Uint8Array(32).fill(7), scalars: { tau: BONUS_ONE / 3n, k: BONUS_ONE, lam: 12_345n }, ...overrides,
});

test('rule1_market_and_position_layouts_round_trip_and_refuse_malformed_bytes', () => {
  assert.equal(decodeMarketBonus(new Uint8Array(128)).rule, 0);
  const value = rule1(), bytes = encodeMarketBonus(value);
  assert.deepEqual(decodeMarketBonus(bytes), value);
  // Offsets of the program's `bonus::layout`.
  assert.deepEqual([bytes[0], bytes[1], bytes[2], bytes[3]], [1, BONUS_FINAL_PASS, 1_200 & 0xff, 1_200 >> 8]);
  assert.deepEqual(Array.from(bytes.slice(6, 14)), [0xf9, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
  assert.deepEqual(Array.from(bytes.slice(22, 54)), Array(32).fill(7));
  assert.equal(bytes.slice(102).every(byte => byte === 0), true);
  const broken = (edit: (b: Uint8Array) => void) => { const b = Uint8Array.from(bytes); edit(b); return b; };
  for (const [name, b] of [
    ['rule 2', broken(b => { b[0] = 2; })],
    ['rule 0 with a stray byte', (() => { const b = new Uint8Array(128); b[50] = 1; return b; })()],
    ['non-zero tail', broken(b => { b[102] = 1; })],
    ['unknown final state', broken(b => { b[1] = 3; })],
    ['tau above one', encodeMarketBonus(rule1({ scalars: { tau: BONUS_ONE + 1n, k: 0n, lam: 0n } }))],
    ['k above one', encodeMarketBonus(rule1({ scalars: { tau: 0n, k: BONUS_ONE + 1n, lam: 0n } }))],
    ['lam above the cap', encodeMarketBonus(rule1({ scalars: { tau: 0n, k: 0n, lam: BONUS_ONE + 1n } }))],
    ['scalars before a pass', encodeMarketBonus(rule1({ finalState: BONUS_FINAL_OPEN }))],
    ['scalars after the fallback', encodeMarketBonus(rule1({ finalState: BONUS_FINAL_FALLBACK }))],
    ['short', bytes.slice(0, 127)],
  ] as const) assert.throws(() => decodeMarketBonus(b), /market layout/, name);
  assert.deepEqual(decodeMarketBonus(encodeMarketBonus(rule1({ finalState: BONUS_FINAL_FALLBACK, scalars: { tau: 0n, k: 0n, lam: 0n } }))).finalState, BONUS_FINAL_FALLBACK);
  // The chain is empty exactly when there are no buys.
  const market = { reserved: bytes, buyCount: 3n } as unknown as Market;
  assert.equal(marketBonus(market).rule, 1);
  assert.throws(() => marketBonus({ ...market, buyCount: 0n }), /market layout/);
  assert.throws(() => marketBonus({ ...market, reserved: encodeMarketBonus(rule1({ buyChain: new Uint8Array(32) })) }), /market layout/);
  const chain = new Uint8Array(32).fill(9), reserved = encodePositionChain(chain);
  assert.deepEqual(decodePositionChain(reserved), chain);
  assert.throws(() => decodePositionChain(Uint8Array.from(reserved, (b, i) => (i === 40 ? 1 : b))), /position layout/);
  const position = { reserved, buyCount: 2 } as unknown as Position;
  assert.deepEqual(positionChain(1, position), chain);
  assert.throws(() => positionChain(0, position), /position layout/);
  assert.throws(() => positionChain(1, { ...position, buyCount: 0 }), /position layout/);
  assert.throws(() => positionChain(2, position), /market rule/);
});

test('record_bytes_and_open_time_follow_the_program', () => {
  const record = { outcome: 3, since: 0x01020304, shares: (1n << 100n) + 5n, gross: 0x0a0b0c0d0e0f1011n };
  const bytes = buyRecordBytes(record);
  assert.equal(bytes.length, 29);
  assert.deepEqual(Array.from(bytes.slice(0, 5)), [3, 4, 3, 2, 1]);
  assert.equal(Buffer.from(bytes.slice(5, 21)).readBigUInt64LE(0), 5n);
  assert.equal(Buffer.from(bytes.slice(21, 29)).readBigUInt64LE(0), 0x0a0b0c0d0e0f1011n);
  for (const bad of [{ ...record, outcome: 256 }, { ...record, since: -1 }, { ...record, since: 2 ** 32 }, { ...record, shares: 1n << 128n }, { ...record, gross: 1n << 64n }, { ...record, gross: -1n }]) assert.throws(() => buyRecordBytes(bad), /record/);
  assert.equal(openSecsAt(100, 50n, 40n), 100);
  assert.equal(openSecsAt(100, 50n, 50n), 100);
  assert.equal(openSecsAt(100, 50n, 80n), 130);
  assert.throws(() => openSecsAt(0xffff_fff0, 0n, 100n), /overflow/);
});
