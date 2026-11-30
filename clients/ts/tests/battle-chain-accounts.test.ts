import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { getBattleDecoder, getConfigDecoder, getEntryDecoder, getRoundOpenedEventDecoder, ROUND_OPENED_EVENT_DISCRIMINATOR } from '../src/battle/chain/index.js';
import { repoRoot } from '../tools/codegen.mjs';

// Rust writes these from the program's own types (battle_cycle.rs,
// ts_account_vectors_match_the_program_layout): every field holds a distinct non-zero value.
const vectors = JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8'));
const camel = (s: string) => s.replace(/^_/, '').replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase());
const hex = (value: string) => Uint8Array.from(Buffer.from(value, 'hex'));

function expected(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(expected);
  if (value && typeof value === 'object' && '$bytes' in value) return Array.from(hex((value as { $bytes: string }).$bytes));
  if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).map(([k, v]) => [camel(k), expected(v)]));
  return value;
}
function normalize(value: unknown): unknown {
  if (typeof value === 'bigint') return value.toString();
  if (value instanceof Uint8Array) return Array.from(value);
  if (Array.isArray(value)) return value.map(normalize);
  if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, normalize(v)]));
  return value;
}
/** Decoded fields equal the Rust values one by one, and the decoder takes every byte. */
function check(name: string, decode: (bytes: Uint8Array) => object, discriminated = true) {
  const bytes = hex(vectors[name].hex);
  const { discriminator, ...fields } = normalize(decode(bytes)) as Record<string, unknown>;
  if (discriminated) assert.deepEqual(discriminator, Array.from(bytes.slice(0, 8)), name + ' discriminator');
  const want = expected(vectors[name].fields) as Record<string, unknown>;
  assert.deepEqual(Object.keys(fields).sort(), Object.keys(want).sort(), name + ' field set');
  for (const key of Object.keys(want)) assert.deepEqual(fields[key], want[key], name + '.' + key);
}

test('battle_zero_copy_account_decodes_field_by_field', () => {
  check('battle', bytes => getBattleDecoder().decode(bytes));
  assert.equal(hex(vectors.battle.hex).length, 8 + 5936);
});

test('entry_and_config_decode_field_by_field', () => {
  check('entry', bytes => getEntryDecoder().decode(bytes));
  check('config', bytes => getConfigDecoder().decode(bytes));
});

test('round_opened_is_plain_emit_with_its_discriminator_at_offset_zero', () => {
  // Battle uses emit!, not event CPI: the log payload is discriminator || borsh, no anchor:event
  // tag. Event decoders keep the discriminator as a hidden constant prefix, not a field.
  const bytes = hex(vectors.round_opened.hex);
  assert.deepEqual(Array.from(ROUND_OPENED_EVENT_DISCRIMINATOR), Array.from(bytes.slice(0, 8)));
  check('round_opened', data => getRoundOpenedEventDecoder().decode(data), false);
  const wrongTag = Uint8Array.from(bytes); wrongTag.set([bytes[0]! ^ 1], 0);
  assert.throws(() => getRoundOpenedEventDecoder().decode(wrongTag));
});

test('battle_decoder_refuses_a_short_or_long_account', () => {
  const bytes = hex(vectors.battle.hex);
  assert.throws(() => getBattleDecoder().decode(bytes.slice(0, -1)));
  assert.throws(() => getBattleDecoder().decode(Uint8Array.from([...bytes, 0])));
});
