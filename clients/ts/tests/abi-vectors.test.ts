import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import * as generated from '../src/generated/index.js';
import { decodeCanonical } from '../src/generated/canonical.js';
import { repoRoot } from '../tools/codegen.mjs';
import type { Codec } from '@solana/kit';
import { address, createNoopSigner } from '@solana/kit';

const root = repoRoot();
const corpus = JSON.parse(readFileSync(join(root, 'clients/ts/tests/fixtures/abi-vectors.json'), 'utf8'));
const idl = JSON.parse(readFileSync(join(root, 'idl/market.json'), 'utf8'));
const api = generated as unknown as Record<string, () => Codec<any, any>>;
const camel = (s: string) => s.replace(/^_/, '').replace(/_([a-z])/g, (_, c: string) => c.toUpperCase());
const pascal = (s: string) => camel(s).replace(/^./, c => c.toUpperCase());

function hydrate(value: any): any {
  if (typeof value === 'string' && /^-?\d+$/.test(value)) return BigInt(value);
  if (Array.isArray(value)) return value.map(hydrate);
  if (value && typeof value === 'object') {
    if ('$bytes' in value) return Uint8Array.from(Buffer.from(value.$bytes, 'hex'));
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [camel(k), hydrate(v)]));
  }
  if (['Win', 'CashbackOnly', 'Refund'].includes(value)) return ['Win', 'CashbackOnly', 'Refund'].indexOf(value);
  return value;
}

function codecFor(category: string, name: string): {codec: Codec<any, any>; prefix: number} {
  let suffix = category === 'instruction' ? 'InstructionData' : category === 'event' ? 'Event' : '';
  let prefix = 0;
  if (category === 'type') {
    const account = idl.accounts.find((a: any) => a.name === name);
    const event = idl.events.find((e: any) => e.name === name);
    if (account) prefix = account.discriminator.length;
    if (event) { suffix = 'Event'; prefix = event.discriminator.length + Buffer.from(corpus.cpi_tag_hex, 'hex').length; }
  }
  const factory = api['get' + pascal(name) + suffix + 'Codec'];
  assert.ok(factory, `missing generated codec ${category}/${name}`);
  return {codec: factory(), prefix};
}

test('all_abi_units_match_rust_vectors', () => {
  assert.equal(corpus.evidence_class, 'simulated');
  assert.equal(corpus.vectors.length, (26 + 8 + 18 + 34) * 3);
  for (const [category, key] of [['instruction','instructions'], ['account','accounts'], ['event','events'], ['type','types']]) {
    for (const unit of idl[key!]) assert.equal(corpus.vectors.filter((v: any) => v.category === category && v.name === unit.name).length, 3);
  }
  for (const vector of corpus.vectors) {
    const {codec, prefix} = codecFor(vector.category, vector.name);
    let input = hydrate(vector.input);
    // Anchor's converter flattens a single source struct argument.
    if (vector.category === 'instruction') {
      const instruction = idl.instructions.find((i: any) => i.name === vector.name);
      if (instruction.args.length === 1 && instruction.args[0].type?.defined) input = input[camel(instruction.args[0].name)];
    }
    const expected = Uint8Array.from(Buffer.from(vector.hex, 'hex'));
    const encoded = Uint8Array.from(codec.encode(input));
    assert.deepEqual(encoded.slice(prefix), expected, `${vector.category}/${vector.name}/${vector.case}`);
    const decoded = decodeCanonical(codec, encoded);
    assert.deepEqual(Uint8Array.from(codec.encode(decoded)), encoded);
    assert.throws(() => decodeCanonical(codec, encoded.slice(0, -1)), 'truncated');
    assert.throws(() => decodeCanonical(codec, Uint8Array.from([...encoded, 0])), 'trailing');
  }
});

test('wide_integer_number_overflow_and_fixed_array_size_rejected', () => {
  const codec = generated.getBuyInstructionDataCodec();
  const input = {outcome: 0, gross: 1n, minShares: 1n, expectedEpoch: 0, clientIntentId: new Uint8Array(16), referrer: null};
  for (const gross of [Number.MAX_SAFE_INTEGER + 2, 1, -1n, 1n << 64n]) assert.throws(() => codec.encode({...input, gross} as any));
  for (const minShares of [-1n, 1n << 128n]) assert.throws(() => codec.encode({...input, minShares}));
  for (const size of [15, 17]) assert.throws(() => codec.encode({...input, clientIntentId: new Uint8Array(size)}));
  // The first signed 128-bit field (FP-064 claim cursor) is BigInt-only too.
  const cursor = generated.getClaimCursorEncoder();
  const key = address('11111111111111111111111111111111');
  const state = {version: 1, bump: 255, position: key, authority: key, chain: new Uint8Array(32), count: 1, adjustment: -5n, winningShares: 7n, reserved: new Uint8Array(32)};
  assert.equal(cursor.encode(state).length, 8 + 166);
  for (const adjustment of [-5, 1 << 30]) assert.throws(() => cursor.encode({...state, adjustment} as any));
});

test('every_instruction_builder_matches_anchor_account_meta_order_and_roles', () => {
  assert.equal(corpus.account_meta_vectors.length, 26 * 3);
  for (const vector of corpus.account_meta_vectors) {
    const definition = idl.instructions.find((i:any) => i.name === vector.name);
    const data = corpus.vectors.find((v:any) => v.category === 'instruction' && v.name === vector.name && v.case === vector.case);
    let args = hydrate(data.input);
    if (definition.args.length === 1 && definition.args[0].type?.defined) args = args[camel(definition.args[0].name)];
    // The renderer resolves the setAuthorities admin account/arg collision.
    if (vector.name === 'set_authorities') { args.adminArg = args.admin; delete args.admin; }
    const input = {...args};
    definition.accounts.forEach((account:any, index:number) => {
      const meta = vector.accounts[index];
      input[camel(account.name)] = account.optional && vector.case === 0 ? null : account.signer ? createNoopSigner(address(meta.address)) : address(meta.address);
    });
    const factory = (generated as any)['get' + pascal(vector.name) + 'Instruction'];
    assert.ok(factory, `missing instruction builder ${vector.name}`);
    const built = definition.accounts.length ? factory(input) : factory();
    assert.deepEqual(Uint8Array.from(built.data), Uint8Array.from(Buffer.from(data.hex, 'hex')));
    assert.deepEqual((built.accounts ?? []).map((a:any) => ({address:a.address,signer:!!(a.role & 2),writable:!!(a.role & 1)})), vector.accounts);
  }
});

test('noncanonical_option_bool_enum_discriminator_and_trailing_rejected', () => {
  const codec = generated.getBuyInstructionDataCodec();
  const bytes = Uint8Array.from(codec.encode({outcome:0,gross:1n,minShares:1n,expectedEpoch:0,clientIntentId:new Uint8Array(16),referrer:null}));
  const badOption = bytes.slice(); badOption[badOption.length-1] = 2;
  assert.throws(() => codec.decode(badOption));
  const badDiscriminator = bytes.slice(); badDiscriminator[0] = badDiscriminator[0]! ^ 1;
  assert.throws(() => codec.decode(badDiscriminator));
  assert.throws(() => codec.decode(Uint8Array.from([...bytes, 0])));
  const boolVector = corpus.vectors.find((v:any) => v.category === 'account' && v.name === 'Position' && v.case === 0);
  const boolBytes = Uint8Array.from(Buffer.from(boolVector.hex, 'hex'));
  const positionType = idl.types.find((t:any) => t.name === 'Position');
  const reserved = positionType.type.fields.find((f:any) => f.name === '_reserved').type.array[1];
  boolBytes[boolBytes.length - reserved - 1] = 2;
  assert.throws(() => generated.getPositionCodec().decode(boolBytes));
  assert.throws(() => generated.getSettlementKindCodec().decode(new Uint8Array([3])));
  const event = corpus.vectors.find((v:any) => v.category === 'event' && v.name === 'Bought' && v.case === 0);
  for (const offset of [0, Buffer.from(corpus.cpi_tag_hex, 'hex').length]) {
    const bad = Uint8Array.from(Buffer.from(event.hex, 'hex')); bad[offset] = bad[offset]! ^ 1;
    assert.throws(() => generated.getBoughtEventCodec().decode(bad));
  }
});
