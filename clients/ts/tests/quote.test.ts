import assert from 'node:assert/strict';
import { test } from 'node:test';
import { minimumShares, tolerance, DEFAULT_TOLERANCE_BPS, TOLERANCE_PRESETS } from '../src/quote.js';
test('ceil_minshares_never_weakens_bps', () => {
  for (const bps of [0,50,100,200,500,1000,2000]) for (const shares of [0n,1n,101n,9007199254740993n,(1n<<128n)-1n]) {
    const min = minimumShares(shares,bps);
    assert.ok(min*10000n >= shares*BigInt(10000-bps));
    assert.ok((min-1n)*10000n < shares*BigInt(10000-bps));
  }
});
test('ui_tolerance_default_and_presets_are_explicit_and_frozen', () => {
  assert.equal(DEFAULT_TOLERANCE_BPS, 1000);
  assert.deepEqual(TOLERANCE_PRESETS, [100,500,1000,2000]);
  assert.equal(Object.isFrozen(TOLERANCE_PRESETS), true);
});
test('tolerance_accepts_explicit_integer_bps_through_2000', () => {
  for (const bps of [0,1,50,100,200,500,1000,1001,2000]) assert.equal(tolerance(bps),bps);
});
test('tolerance_rejects_missing_fractional_and_out_of_range_bps', () => {
  const message='Tolerance must be an explicit integer in 0..2000 bps';
  for (const bps of [2001,-1,100.5,NaN,undefined,Infinity]) {
    assert.throws(()=>tolerance(bps),{message});
    assert.throws(()=>minimumShares(10000n,bps),{message});
  }
});
test('minimum_shares_keeps_exact_explicit_slippage_and_u128_bounds', () => {
  assert.equal(minimumShares(10000n,2000),8000n);
  assert.equal(minimumShares(0n,2000),0n);
  for (const shares of [-1n,1n<<128n]) assert.throws(()=>minimumShares(shares,200),/Invalid u128 shares/);
});
