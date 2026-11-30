import assert from 'node:assert/strict';
import { test } from 'node:test';
import { atomic, parseUsdcInput, formatUsdc, formatQ64, U64_MAX, U128_MAX } from '../src/amounts.ts';

test('u64_u128_overflow_bad_grammar_and_extra_precision_rejected', () => {
  assert.equal(atomic('18446744073709551615', 64), U64_MAX);
  assert.equal(atomic('340282366920938463463374607431768211455', 128), U128_MAX);
  assert.equal(atomic('9007199254740993', 64), 9007199254740993n);
  for (const value of ['', '00', '01', '-1', '+1', '1.0', '1e3', ' 1', '1 ', '1,000']) assert.throws(() => atomic(value, 64));
  assert.throws(() => atomic((U64_MAX + 1n).toString(), 64));
  assert.throws(() => atomic((U128_MAX + 1n).toString(), 128));
  assert.throws(() => atomic(1 as unknown as string, 64));
  for (const input of ['0.0000001', '1.', '.1', '-1', '01.1', '1e2', ' 1', '1,2']) assert.throws(() => parseUsdcInput(input, 'en'));
});

test('scale6_parser_and_localized_output_keep_every_atomic_unit', () => {
  assert.equal(parseUsdcInput('9007199254.740993', 'en'), 9007199254740993n);
  assert.equal(parseUsdcInput('1,000001', 'ru'), 1000001n);
  assert.equal(formatUsdc(9007199254740993n, 'en'), '9,007,199,254.740993');
  assert.equal(formatUsdc(9007199254740993n, 'ru'), '9\u202f007\u202f199\u202f254,740993');
  assert.equal(formatUsdc(1n, 'en'), '0.000001');
  assert.equal(formatUsdc(U64_MAX, 'en'), '18,446,744,073,709.551615');
  assert.throws(() => parseUsdcInput('18446744073709.551616', 'en'));
  assert.throws(() => formatUsdc(-1n, 'en'));
});

test('q64_display_uses_integer_division_with_explicit_precision', () => {
  assert.equal(formatQ64(1n << 64n, 6), '1.000000');
  assert.equal(formatQ64((1n << 63n) + 1n, 20), '0.50000000000000000005');
  assert.equal(formatQ64(U128_MAX, 6), '18446744073709551615.999999');
  assert.throws(() => formatQ64(U128_MAX + 1n, 6));
  assert.throws(() => formatQ64(1n, 25));
});
