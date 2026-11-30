import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { address, getBase58Decoder, getProgramDerivedAddress } from '@solana/kit';
import { FLASHPOINT_MARKET_PROGRAM_ADDRESS } from '../src/generated/programs/index.js';
import type { BuyRecord } from '../src/generated/index.js';
import { bonusChainOf, keeperBonusRecords } from '../src/bonus.js';
import { WalletBonusRecordsSchema } from '../src/generated/api/index.js';

const ENDPOINT = 'http://127.0.0.1:9911';
const key = (n: number) => address(getBase58Decoder().decode(new Uint8Array(32).fill(n)));
const hex = (bytes: Uint8Array) => Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('');
const marketId = new Uint8Array(32).fill(5);
const [market] = await getProgramDerivedAddress({ programAddress: FLASHPOINT_MARKET_PROGRAM_ADDRESS, seeds: [new TextEncoder().encode('market'), marketId] });
const wallet = key(21);
// Q64 shares and u64 gross far above 2^53: a float anywhere would round them.
const records: BuyRecord[] = [
  { outcome: 1, since: 10, shares: (1n << 100n) + 3n, gross: 1_000_000n },
  { outcome: 7, since: 4_294_967_295, shares: (1n << 128n) - 1n, gross: (1n << 64n) - 1n },
  { outcome: 0, since: 0, shares: 1n, gross: 0n },
];

async function wire(list: readonly BuyRecord[] = records): Promise<Record<string, any>> {
  return {
    version: '1', commitment: 'finalized', as_of: '18446744073709551615', market, market_id: hex(marketId), wallet,
    buy_count: String(list.length), position_chain: hex(await bonusChainOf(list)),
    records: list.map(r => ({ outcome: String(r.outcome), since: String(r.since), shares: String(r.shares), gross: String(r.gross) })),
  };
}
const respond = (text: string, init: ResponseInit = {}) => new Response(text, { status: 200, headers: { 'Content-Type': 'application/json' }, ...init });
type Call = { url: string; init: RequestInit | undefined };
function port(answer: () => Response | Promise<Response>) {
  const calls: Call[] = [];
  const fetch = (async (url: string | URL | Request, init?: RequestInit) => { calls.push({ url: String(url), init }); return answer(); }) as typeof globalThis.fetch;
  return { calls, fetch };
}
const read = (answer: () => Response | Promise<Response>) => keeperBonusRecords(ENDPOINT, { fetch: port(answer).fetch }).walletRecords(market, wallet);

test('keeper_records_are_read_exactly_from_a_literal_localhost_endpoint', async () => {
  const body = JSON.stringify(await wire()), transport = port(() => respond(body));
  const value = await keeperBonusRecords(ENDPOINT, { fetch: transport.fetch }).walletRecords(market, wallet);
  assert.deepEqual(value, { market, authority: wallet, records });
  assert.ok(Object.isFrozen(value) && Object.isFrozen(value.records) && value.records.every(r => Object.isFrozen(r)));
  assert.equal(transport.calls.length, 1);
  const [call] = transport.calls;
  assert.equal(call!.url, `${ENDPOINT}/v1/wallets/${wallet}/bonus-records/${market}`);
  assert.equal(call!.init?.method, 'GET');
  assert.equal(call!.init?.credentials, 'omit');
  assert.equal(call!.init?.redirect, 'error');
  assert.equal(call!.init?.referrerPolicy, 'no-referrer');
  assert.equal(call!.init?.headers, undefined);
  assert.ok(call!.init?.signal instanceof AbortSignal);
  // A URL endpoint is the same literal origin.
  const url = port(() => respond(body));
  assert.deepEqual(await keeperBonusRecords(new URL(ENDPOINT), { fetch: url.fetch }).walletRecords(market, wallet), value);
  assert.equal(url.calls[0]!.url, call!.url);
  // A wallet without a position: the keeper proves it has no records.
  const none = await read(async () => respond(JSON.stringify(await wire([]))));
  assert.deepEqual(none, { market, authority: wallet, records: [] });
});

// inventory: negative
test('keeper_records_refuse_endpoints_and_addresses_before_any_fetch', async () => {
  const transport = port(() => { throw new Error('called'); });
  for (const endpoint of ['https://127.0.0.1:9911', 'http://localhost:9911', 'http://127.0.0.2:9911', 'http://127.0.0.1:9911/', 'http://127.0.0.1:9911/v1', 'http://user@127.0.0.1:9911', 'http://127.0.0.1:9911?x=1', 'http://127.0.0.1:65536'])
    assert.throws(() => keeperBonusRecords(endpoint, { fetch: transport.fetch }));
  for (const endpoint of [new URL('http://127.0.0.1:9911/v1'), new URL('http://127.0.0.1:9911/?x=1'), new URL('http://user@127.0.0.1:9911'), new URL('https://example.com'), new URL('http://127.0.0.1:9911#x')])
    assert.throws(() => keeperBonusRecords(endpoint, { fetch: transport.fetch }));
  assert.throws(() => keeperBonusRecords(123 as unknown as string, { fetch: transport.fetch }));
  const source = keeperBonusRecords(ENDPOINT, { fetch: transport.fetch });
  await assert.rejects(() => source.walletRecords('x' as any, wallet));
  await assert.rejects(() => source.walletRecords(market, `${wallet}/../x` as any));
  assert.equal(transport.calls.length, 0);
});

// inventory: negative
test('keeper_records_with_a_wrong_echo_market_count_or_chain_are_refused', async () => {
  const other = await wire([records[0]!]);
  const mutations: ((v: Record<string, any>) => void)[] = [
    v => { v.wallet = key(22); }, v => { v.market = key(23); }, v => { v.version = '2'; }, v => { v.commitment = 'confirmed'; },
    // An echo of the asked market whose market_id derives another address.
    v => { v.market_id = '06'.repeat(32); },
    v => { v.buy_count = '2'; }, v => { v.buy_count = '4'; }, v => { v.buy_count = '03'; },
    v => { v.records.pop(); }, v => { v.records.reverse(); }, v => { v.records[0].since = '11'; }, v => { v.records[1].shares = '340282366920938463463374607431768211454'; },
    v => { v.position_chain = other.position_chain; }, v => { v.position_chain = v.position_chain.toUpperCase(); },
    v => { v.records[0].outcome = '8'; }, v => { v.records[0].since = '4294967296'; }, v => { v.records[0].gross = '18446744073709551616'; },
    v => { v.records[0].shares = '340282366920938463463374607431768211456'; }, v => { v.as_of = '-1'; },
    v => { v.extra = '1'; }, v => { v.records[0].extra = '1'; }, v => { delete v.position_chain; }, v => { v.records = null; },
  ];
  for (const mutate of mutations) {
    const value = await wire();
    mutate(value);
    await assert.rejects(() => read(() => respond(JSON.stringify(value))), JSON.stringify(value));
  }
  // Numbers on the wire are refused even when they would round-trip.
  const text = JSON.stringify(await wire()).replace('"since":"10"', '"since":10');
  await assert.rejects(() => read(() => respond(text)));
});

// inventory: negative
test('keeper_records_refuse_duplicate_keys_failed_statuses_content_types_and_redirects', async () => {
  const good = JSON.stringify(await wire());
  assert.equal((await read(() => respond(good))).records.length, records.length);
  await assert.rejects(() => read(() => respond(good.replace('{"version":"1",', '{"version":"1","version":"1",'))), /duplicate/);
  await assert.rejects(() => read(() => respond(good.replace('"outcome":"1",', '"outcome":"1","outcome":"1",'))), /duplicate/);
  const problem = JSON.stringify({ type: 'about:blank', title: 'Service Unavailable', status: 503 });
  for (const status of [400, 404, 503])
    await assert.rejects(() => read(() => respond(problem, { status, headers: { 'Content-Type': 'application/problem+json' } })));
  await assert.rejects(() => read(() => respond(good, { status: 201 })));
  for (const type of ['text/plain', 'application/problem+json', 'application/json-seq', ''])
    await assert.rejects(() => read(() => respond(good, { headers: { 'Content-Type': type } })));
  assert.equal((await read(() => respond(good, { headers: { 'Content-Type': 'application/json; charset=utf-8' } }))).records.length, records.length);
  await assert.rejects(() => read(() => Response.redirect(`${ENDPOINT}/elsewhere`, 302)));
  const redirected = respond(good);
  Object.defineProperty(redirected, 'redirected', { value: true });
  await assert.rejects(() => read(() => redirected));
  const opaque = respond(good);
  Object.defineProperty(opaque, 'type', { value: 'opaque' });
  await assert.rejects(() => read(() => opaque));
  // A redirect the transport refuses itself (redirect: 'error').
  await assert.rejects(() => read(() => { throw new TypeError('redirect refused'); }));
  await assert.rejects(() => read(() => new Response(null, { status: 200, headers: { 'Content-Type': 'application/json' } })));
  await assert.rejects(() => read(() => respond('{"version":"1"')));
  await assert.rejects(() => read(() => respond(good + ' '.repeat(2 * 1024 * 1024))));
  // An endless body is cut at the bound, not buffered.
  let pulled = 0, cancelled = false;
  const endless = new ReadableStream<Uint8Array>({
    pull(controller) { if (pulled >= 8 * 1024 * 1024) controller.close(); else { pulled += 65_536; controller.enqueue(new Uint8Array(65_536).fill(0x20)); } },
    cancel() { cancelled = true; },
  });
  await assert.rejects(() => read(() => new Response(endless, { status: 200, headers: { 'Content-Type': 'application/json' } })), /bounds/);
  assert.ok(cancelled && pulled < 3 * 1024 * 1024);
  await assert.rejects(() => read(() => new Response(Uint8Array.from([0xff, 0xfe]), { status: 200, headers: { 'Content-Type': 'application/json' } })));
});

// inventory: negative
test('keeper_records_are_read_up_to_the_advertised_bound_and_refused_above_it', async () => {
  const oas = JSON.parse(readFileSync(new URL('../../../../docs/api/openapi.json', import.meta.url), 'utf8'));
  const bound: number = oas.components.schemas.WalletBonusRecords.properties.records.maxItems;
  // The keeper serves up to the advertised bound: that many records at their
  // widest still fit the shared wire scanner's token and byte bounds.
  const widest: BuyRecord = { outcome: 7, since: 4_294_967_295, shares: (1n << 128n) - 1n, gross: (1n << 64n) - 1n };
  const full = Array.from({ length: bound }, () => widest);
  assert.equal((await read(async () => respond(JSON.stringify(await wire(full))))).records.length, bound);
  // One record more is refused even with a matching count and chain.
  await assert.rejects(() => read(async () => respond(JSON.stringify(await wire([...full, widest])))));
});

test('keeper_records_check_the_market_pda_under_the_profiles_program', async () => {
  // A profile on another program id: its market PDA is accepted only when that program is named.
  const program = key(33), [other] = await getProgramDerivedAddress({ programAddress: program, seeds: [new TextEncoder().encode('market'), marketId] });
  const body = JSON.stringify({ ...(await wire()), market: other });
  const named = await keeperBonusRecords(ENDPOINT, { fetch: port(() => respond(body)).fetch, programAddress: program }).walletRecords(other, wallet);
  assert.deepEqual(named, { market: other, authority: wallet, records });
  await assert.rejects(() => keeperBonusRecords(ENDPOINT, { fetch: port(() => respond(body)).fetch }).walletRecords(other, wallet), /records market identity/);
  // The default program's market is refused under the other program.
  await assert.rejects(async () => keeperBonusRecords(ENDPOINT, { fetch: port(async () => respond(JSON.stringify(await wire()))).fetch, programAddress: program }).walletRecords(market, wallet), /records market identity/);
  assert.throws(() => keeperBonusRecords(ENDPOINT, { programAddress: 'not-a-key' as never }));
});

test('the_generated_schema_alone_refuses_out_of_range_and_noncanonical_fields', async () => {
  // Without the chain and count checks: each value below is refused by the wire schema itself.
  WalletBonusRecordsSchema.parse(await wire());
  const cases: ((v: Record<string, any>) => void)[] = [
    v => { v.records[0].outcome = '8'; }, v => { v.records[0].since = '4294967296'; }, v => { v.records[0].gross = '18446744073709551616'; },
    v => { v.records[0].shares = '340282366920938463463374607431768211456'; }, v => { v.buy_count = '03'; }, v => { v.buy_count = '4294967296'; },
    v => { v.position_chain = v.position_chain.toUpperCase(); }, v => { v.market_id = v.market_id.slice(2); }, v => { v.as_of = '18446744073709551616'; },
    v => { v.records[0].since = 10; }, v => { v.records = Array(3601).fill(v.records[0]); },
  ];
  for (const mutate of cases) {
    const value = await wire();
    mutate(value);
    assert.throws(() => WalletBonusRecordsSchema.parse(value));
  }
});
