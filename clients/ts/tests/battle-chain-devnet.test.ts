import assert from 'node:assert/strict';
import { generateKeyPairSync } from 'node:crypto';
import { mock, test } from 'node:test';
import { inspect } from 'node:util';
import { createRpc, createSolanaRpcApi, getAddressDecoder, type Address, type RpcTransport } from '@solana/kit';
import * as battleChain from '../src/battle/chain/index.js';
import { FLASHPOINT_BATTLE_PROGRAM_ADDRESS, prepareStartBattle, type AdmittedBattleChain } from '../src/battle/chain/index.js';
import * as runnerIndex from '../src/battle/chain/runner/index.js';
import {
  act, BATTLE_DEVNET, DEVNET_PACE, DEVNET_RECONCILE_EVERY_MS, DEVNET_RPC_ENV, DEVNET_RPC_FALLBACK_ENV, DEVNET_TIMEOUT_MS, devnetRpcFromEnv, endpointChain, endpointRunOptions, kitBattleChain,
  MAINNET_BETA_GENESIS_HASH, newSendContext, PUBLIC_DEVNET_RPC, readChain, RPC_DETAILS, RpcFailure, RunnerRefusal, RunnerState, walletFromKeyBytes, type StateStore,
} from '../src/battle/chain/runner/index.js';
import { createLosslessHttpsTransport } from '../examples/direct.js';
import { createBattleDevnetChain, createBattleDevnetRpc, createPacer, failoverTransport, pacedTransport } from '../src/battle/chain/runner/devnet.js';
import * as root from '../src/index.js';

const key = (n: number) => getAddressDecoder().decode(new Uint8Array(32).fill(n)) as Address;
const CLOCK = 'SysvarC1ock11111111111111111111111111111111';
const b64 = (u: Uint8Array) => Buffer.from(u).toString('base64');
const clockBytes = () => { const c = new Uint8Array(40); new DataView(c.buffer).setBigInt64(32, 1_800_000_000n, true); return c; };

type Call = { url: string; init: RequestInit; body: { jsonrpc: string; id: unknown; method: string; params: unknown[] }; at: number };
/** A fetch stub answering JSON-RPC by method; `answer` returns the result, or a Response to send as
 * is; each call records the time `clock` gives (default: real time). */
function stubFetch(answer: (method: string, params: unknown[]) => unknown, clock: () => number = () => Date.now()) {
  const calls: Call[] = [];
  const fake = (async (url: string | URL, init?: RequestInit) => {
    const body = JSON.parse(String(init!.body)) as Call['body'];
    calls.push({ url: String(url), init: init!, body, at: clock() });
    const a = answer(body.method, body.params);
    if (a instanceof Response) return a;
    if (typeof a === 'string' && a.startsWith('RAW:')) return new Response(a.slice(4).replace('$ID', JSON.stringify(body.id)), { status: 200, headers: { 'content-type': 'application/json' } });
    return new Response(JSON.stringify({ jsonrpc: '2.0', id: body.id, result: a }), { status: 200, headers: { 'content-type': 'application/json' } });
  }) as typeof globalThis.fetch;
  return { fetch: fake, calls };
}
/** A virtual clock: sleep advances it. */
function virtual() {
  const t = { ms: 1_000_000 };
  return { t, sleep: async (ms: number) => { t.ms += ms; }, clockMs: () => t.ms };
}
const epochInfo = (slot: number) => ({ absoluteSlot: slot, blockHeight: slot - 10, epoch: 0, slotIndex: 0, slotsInEpoch: 432000, transactionCount: null });

test('battle_devnet_constants_are_the_public_devnet', () => {
  // Literals, not the imported constants: a change of FP-059's config.ts fails here first.
  assert.deepEqual({ ...BATTLE_DEVNET }, { cluster: 'devnet', url: 'https://api.devnet.solana.com', genesisHash: 'EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG' });
  assert.ok(Object.isFrozen(BATTLE_DEVNET));
  assert.deepEqual([DEVNET_TIMEOUT_MS, { ...DEVNET_PACE }], [10_000, { intervalMs: 400, backoffMs: 1_000, backoffMaxMs: 16_000 }]);
  // Every runner on devnet reconciles an attempt in flight at most every 3 s; loopback as before.
  assert.equal(DEVNET_RECONCILE_EVERY_MS, 3_000);
  assert.deepEqual({ ...endpointRunOptions({ kind: 'devnet', url: BATTLE_DEVNET.url, genesis: BATTLE_DEVNET.genesisHash }) }, { reconcileEveryMs: 3_000 });
  assert.deepEqual({ ...endpointRunOptions({ kind: 'loopback', url: 'http://127.0.0.1:8899', genesis: key(7) }) }, {});
});

test('battle_devnet_exports_only_what_the_cli_may_call', () => {
  // The CLI cannot reach the transport's seams: no fetch, clock or pacer, no pin-taking program
  // check, no injectable admission; the root SDK has no unprofiled devnet transport.
  for (const name of ['battleDevnetRpc', 'endpointChain', 'endpointRunOptions', 'admitForCommand', 'DEVNET_PACE', 'DEVNET_TIMEOUT_MS', 'BATTLE_DEVNET', 'devnetRpcFromEnv', 'DEVNET_RPC_ENV', 'DEVNET_RPC_FALLBACK_ENV', 'PUBLIC_DEVNET_RPC', 'RPC_DETAILS']) {
    assert.ok(name in runnerIndex, name);
  }
  for (const name of ['createBattleDevnetRpc', 'createBattleDevnetChain', 'pacedTransport', 'failoverTransport', 'admitForCommandWith', 'createLosslessFixedDevnetTransport', 'createLosslessHttpsTransport']) {
    assert.ok(!(name in runnerIndex), name);
  }
  for (const name of ['admitBattleProgram', 'BATTLE_ELF', 'findBattleProgramDataPda', 'MAX_PROGRAM_DATA', 'admitBattleInit', 'prepareInitConfig', 'prepareSetConfig', 'prepareWithdrawFee', 'prepareCancel']) {
    assert.ok(name in battleChain, name);
  }
  assert.ok(!('checkBattleProgram' in battleChain));
  assert.ok(!('createLosslessFixedDevnetTransport' in root));
  assert.ok(!('createLosslessHttpsTransport' in root), 'the root SDK has no transport to a URL of the caller');
  assert.ok('createLosslessDevnetTransport' in root, 'the market keeps its profiled transport');
});

test('battle_devnet_rpc_posts_only_to_the_fixed_url', async () => {
  const v = virtual();
  const { fetch, calls } = stubFetch(m => m === 'getGenesisHash' ? BATTLE_DEVNET.genesisHash : m === 'getEpochInfo' ? epochInfo(500) : null, v.clockMs);
  const port = kitBattleChain(createBattleDevnetRpc({ fetch, sleep: v.sleep, clockMs: v.clockMs }));
  assert.equal(await port.genesisHash(), BATTLE_DEVNET.genesisHash);
  await port.finalizedHead();
  assert.equal(calls.length, 2);
  // The constructor paces its calls (virtual clock).
  assert.equal(calls[1]!.at - calls[0]!.at, 400);
  for (const c of calls) {
    assert.equal(c.url, 'https://api.devnet.solana.com');
    assert.deepEqual([c.init.method, c.init.redirect, c.init.credentials, c.init.referrerPolicy], ['POST', 'error', 'omit', 'no-referrer']);
    assert.equal(c.body.jsonrpc, '2.0');
    assert.equal(typeof c.body.id, 'string');
  }
});

test('battle_devnet_rpc_keeps_integers_and_bounds', async () => {
  const v = virtual();
  let mode = 'big';
  const { fetch } = stubFetch((m, p) => {
    if (m !== 'getEpochInfo') return null;
    if (mode === 'big') return 'RAW:{"jsonrpc":"2.0","id":$ID,"result":{"absoluteSlot":9007199254740993,"blockHeight":9007199254740995,"epoch":1,"slotIndex":0,"slotsInEpoch":432000,"transactionCount":null}}';
    if (mode === 'duplicate') return 'RAW:{"jsonrpc":"2.0","id":$ID,"result":{"absoluteSlot":1,"absoluteSlot":2,"blockHeight":1,"epoch":1,"slotIndex":0,"slotsInEpoch":432000,"transactionCount":null}}';
    if (mode === 'huge') return 'RAW:{"jsonrpc":"2.0","id":$ID,"result":"' + 'A'.repeat(2 * 1024 * 1024) + '"}';
    if (mode === 'redirect') return Response.redirect('https://example.invalid/', 302);
    if (mode === 'status') return new Response('{"jsonrpc":"2.0","id":"x","error":{"code":429,"message":"Too many requests: opaque payload text"}}', { status: 429 });
    void p;
    return null;
  });
  const port = kitBattleChain(createBattleDevnetRpc({ fetch, sleep: v.sleep, clockMs: v.clockMs }));
  // A slot above 2^53 stays exact.
  assert.deepEqual(await port.finalizedHead(), { slot: 9007199254740993n, blockHeight: 9007199254740995n });
  for (mode of ['duplicate', 'huge', 'redirect', 'status']) {
    await assert.rejects(port.finalizedHead(), (e: unknown) => e instanceof RpcFailure && e.message === 'battle rpc failure: getEpochInfo', mode);
  }
  // A hung fetch is aborted at the per-call deadline: an RpcFailure, no response text.
  const hung = (async (_u: string | URL, init?: RequestInit) => new Promise<Response>((_r, reject) => {
    init!.signal!.addEventListener('abort', () => reject(new Error('aborted')));
  })) as typeof globalThis.fetch;
  const slow = kitBattleChain(createBattleDevnetRpc({ fetch: hung, timeoutMs: 50, sleep: v.sleep, clockMs: v.clockMs }));
  const t0 = Date.now();
  await assert.rejects(slow.finalizedHead(), (e: unknown) => e instanceof RpcFailure);
  assert.ok(Date.now() - t0 < 5_000);
  assert.throws(() => createBattleDevnetRpc({ fetch: hung, timeoutMs: 60_001 }), /deadline config/);
});

test('battle_devnet_rpc_paces_and_backs_off', async () => {
  const v = virtual();
  const starts: number[] = [];
  let fail = 0;
  const inner = (async () => {
    starts.push(v.t.ms);
    if (fail > 0) { fail -= 1; throw new Error('HTTP 429'); }
    return { jsonrpc: '2.0', id: '1', result: 1 };
  }) as never;
  const paced = pacedTransport(inner, createPacer(DEVNET_PACE, v.sleep, v.clockMs), () => true);
  const call = () => paced({ payload: {}, signal: undefined } as never);
  await call(); await call(); await Promise.all([call(), call()]);
  const gaps = (from: number) => starts.slice(from + 1).map((s, i) => s - starts[from + i]!);
  assert.deepEqual(gaps(0), [400, 400, 400], 'starts at least 400 ms apart, concurrent calls too');
  // Two failures: the next starts 1 s, then 2 s after the failure; a success resets the backoff.
  fail = 2;
  const n = starts.length;
  await assert.rejects(call());
  await assert.rejects(call());
  await call(); await call();
  assert.deepEqual(gaps(n), [1_000, 2_000, 400]);
  // The backoff doubles up to 16 s.
  fail = 7;
  const m = starts.length;
  for (let i = 0; i < 7; i++) await assert.rejects(call());
  await call();
  assert.deepEqual(gaps(m), [1_000, 2_000, 4_000, 8_000, 16_000, 16_000, 16_000]);
});

test('battle_devnet_port_reads_the_genesis_once_it_is_the_devnet_one', async () => {
  const v = virtual();
  let genesis: string = key(91);
  const { fetch, calls } = stubFetch(m => m === 'getGenesisHash' ? genesis : null);
  const port = createBattleDevnetChain({ fetch, sleep: v.sleep, clockMs: v.clockMs });
  assert.equal(await port.genesisHash(), key(91));
  assert.equal(await port.operations.getGenesisHash(), key(91), 'another genesis is never kept');
  genesis = BATTLE_DEVNET.genesisHash;
  assert.equal(await port.genesisHash(), BATTLE_DEVNET.genesisHash);
  const n = calls.length;
  genesis = key(92);
  assert.equal(await port.operations.getGenesisHash(), BATTLE_DEVNET.genesisHash);
  assert.equal(calls.length, n, 'kept for the process after the devnet answer');
  // The loopback port re-reads every time.
  const loop = kitBattleChain(createBattleDevnetRpc({ fetch, sleep: v.sleep, clockMs: v.clockMs }));
  await loop.genesisHash(); await loop.genesisHash();
  assert.equal(calls.length, n + 2);
});

test('battle_devnet_pacer_never_shortens_a_backoff_set_while_a_call_waits', async () => {
  // Review 4c-1 #5, on a manual clock: A fails (429) at 200 ms while B sleeps in its turn until 400
  // ms; B then starts no earlier than 1 s after A's failure.
  let now = 0;
  const timers: { at: number; resolve: () => void }[] = [];
  const sleep = (ms: number) => new Promise<void>(resolve => { timers.push({ at: now + ms, resolve }); });
  const flush = () => new Promise<void>(r => setImmediate(r));
  const advance = async (ms: number) => {
    now += ms;
    for (const x of timers.filter(x => x.at <= now)) { timers.splice(timers.indexOf(x), 1); x.resolve(); }
    for (let i = 0; i < 5; i++) await flush();
  };
  const pacer = createPacer(DEVNET_PACE, sleep, () => now);
  let failA: (e: unknown) => void = () => {};
  const a = pacer.run(() => new Promise((_r, reject) => { failA = reject; }), () => true);
  let bStart = -1;
  const b = pacer.run(async () => { bStart = now; return 1; }, () => true);
  await advance(0);
  await advance(200);
  failA(new Error('HTTP 429'));
  await assert.rejects(a);
  await advance(200);
  await advance(800);
  await advance(800);
  assert.equal(await b, 1);
  assert.ok(bStart >= 1_200, `B started at ${bStart} ms, A failed at 200 ms`);
});

test('battle_devnet_backs_off_only_on_429_5xx_or_the_deadline', async () => {
  // D4: HTTP 429 and 5xx and the per-call deadline delay the next start (1 s, then doubling); any
  // other refusal (a 4xx, a JSON bound) surfaces at once, the next call 400 ms later as usual.
  const v = virtual();
  let mode = 'ok';
  const { fetch, calls } = stubFetch(m => {
    if (m !== 'getEpochInfo') return null;
    if (mode === '404') return new Response('{}', { status: 404 });
    if (mode === '429') return new Response('{}', { status: 429 });
    if (mode === '503') return new Response('{}', { status: 503 });
    if (mode === 'shape') return 'RAW:{"jsonrpc":"2.0","id":$ID,"result":{"absoluteSlot":1,"absoluteSlot":2}}';
    return epochInfo(500);
  }, v.clockMs);
  const port = kitBattleChain(createBattleDevnetRpc({ fetch, sleep: v.sleep, clockMs: v.clockMs }));
  const gapAfter = async (m: string) => {
    mode = m;
    const n = calls.length;
    await port.finalizedHead().catch(() => {});
    mode = 'ok';
    await port.finalizedHead();
    return calls[n + 1]!.at - calls[n]!.at;
  };
  assert.deepEqual([await gapAfter('ok'), await gapAfter('404'), await gapAfter('shape')], [400, 400, 400]);
  assert.deepEqual([await gapAfter('429'), await gapAfter('503')], [1_000, 1_000], 'a success between resets the doubling');
  // The deadline: a hung fetch (real 50 ms) backs off too.
  const hung = (async (_u: string | URL, init?: RequestInit) => new Promise<Response>((_r, reject) => {
    init!.signal!.addEventListener('abort', () => reject(new Error('aborted')));
  })) as typeof globalThis.fetch;
  let hang = true;
  const starts: number[] = [];
  const either = (async (u: string | URL, init?: RequestInit) => { starts.push(v.t.ms); return hang ? hung(u, init) : fetch(u, init); }) as typeof globalThis.fetch;
  const slow = kitBattleChain(createBattleDevnetRpc({ fetch: either, timeoutMs: 50, sleep: v.sleep, clockMs: v.clockMs }));
  await assert.rejects(slow.finalizedHead(), RpcFailure);
  hang = false;
  await slow.finalizedHead();
  assert.equal(starts[1]! - starts[0]!, 1_000);
});

test('battle_devnet_rpcs_of_one_process_share_one_pacer', async () => {
  // Review 4c-1 #12: two constructions (no injected clock) space their starts as one, at least 400
  // ms apart in real time; so do two endpointChain ports.
  const { fetch, calls } = stubFetch(m => m === 'getEpochInfo' ? epochInfo(500) : null);
  const a = kitBattleChain(createBattleDevnetRpc({ fetch })), b = kitBattleChain(createBattleDevnetRpc({ fetch }));
  await a.finalizedHead();
  await b.finalizedHead();
  await a.finalizedHead();
  assert.ok(calls[1]!.at - calls[0]!.at >= 390 && calls[2]!.at - calls[1]!.at >= 390, `${calls[1]!.at - calls[0]!.at} ${calls[2]!.at - calls[1]!.at}`);
});

test('battle_devnet_endpoint_chain_is_paced_and_reads_the_genesis_once', async () => {
  // endpointChain({kind: 'devnet'}), the CLI's port, through the global fetch: the fixed URL, the
  // shared pacer, the genesis kept after the devnet answer.
  const { fetch, calls } = stubFetch(m => m === 'getGenesisHash' ? BATTLE_DEVNET.genesisHash : m === 'getEpochInfo' ? epochInfo(500) : null);
  const real = globalThis.fetch;
  globalThis.fetch = fetch;
  try {
    const port = endpointChain({ kind: 'devnet', url: BATTLE_DEVNET.url, genesis: BATTLE_DEVNET.genesisHash });
    assert.equal(await port.genesisHash(), BATTLE_DEVNET.genesisHash);
    assert.equal(await port.operations.getGenesisHash(), BATTLE_DEVNET.genesisHash);
    await port.finalizedHead();
    assert.deepEqual(calls.map(c => [c.url, c.body.method]), [[BATTLE_DEVNET.url, 'getGenesisHash'], [BATTLE_DEVNET.url, 'getEpochInfo']]);
    assert.ok(calls[1]!.at - calls[0]!.at >= 390, String(calls[1]!.at - calls[0]!.at));
  } finally {
    globalThis.fetch = real;
  }
});

test('battle_devnet_default_deadline_is_10_s', async () => {
  // No timeoutMs: a hung call is aborted at 10,000 ms (mock timers), not before.
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const hung = (async (_u: string | URL, init?: RequestInit) => new Promise<Response>((_r, reject) => {
      init!.signal!.addEventListener('abort', () => reject(new Error('aborted')));
    })) as typeof globalThis.fetch;
    const port = kitBattleChain(createBattleDevnetRpc({ fetch: hung, sleep: async () => {}, clockMs: () => 0 }));
    let settled = false;
    const p = port.finalizedHead().finally(() => { settled = true; });
    p.catch(() => {});
    for (let i = 0; i < 5; i++) await new Promise<void>(r => setImmediate(r));
    mock.timers.tick(9_999);
    for (let i = 0; i < 5; i++) await new Promise<void>(r => setImmediate(r));
    assert.equal(settled, false, 'still waiting at 9,999 ms');
    mock.timers.tick(1);
    for (let i = 0; i < 5; i++) await new Promise<void>(r => setImmediate(r));
    assert.equal(settled, true, 'aborted at 10,000 ms');
    await assert.rejects(p, RpcFailure);
  } finally {
    mock.timers.reset();
  }
});

class MemoryStore implements StateStore {
  text: string | null = null;
  async load() { return this.text; }
  async save(text: string) { this.text = text; }
}

test('battle_devnet_genesis_mismatch_stops_the_send', async () => {
  // The stub answers another genesis: the persisted attempt is never broadcast; the run stops
  // 'genesis' (sender.ts requireOperationGenesis) with no sendTransaction call.
  const v = virtual();
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const wallet = await walletFromKeyBytes(Uint8Array.from([...privateKey.export({ format: 'der', type: 'pkcs8' }).subarray(-32), ...publicKey.export({ format: 'der', type: 'spki' }).subarray(-32)]));
  const { fetch, calls } = stubFetch(m => {
    switch (m) {
      case 'getGenesisHash': return key(91);
      case 'getEpochInfo': return epochInfo(500);
      case 'getMultipleAccounts': return { context: { slot: 501 }, value: [{ data: [b64(clockBytes()), 'base64'], executable: false, lamports: 1, owner: 'Sysvar1111111111111111111111111111111111111', rentEpoch: 0, space: 40 }] };
      case 'getLatestBlockhash': return { context: { slot: 502 }, value: { blockhash: key(9), lastValidBlockHeight: 700 } };
      case 'simulateTransaction': return { context: { slot: 503 }, value: { err: null, logs: [], accounts: null, unitsConsumed: 0, returnData: null } };
      default: throw new Error(m);
    }
  });
  const port = createBattleDevnetChain({ fetch, sleep: v.sleep, clockMs: v.clockMs });
  const admitted: AdmittedBattleChain = Object.freeze({
    programAddress: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, configAddress: key(2), mintAddress: key(4), admin: key(3), keeper: key(1), treasury: key(5), genesisHash: BATTLE_DEVNET.genesisHash,
  });
  const state = await RunnerState.open(new MemoryStore(), { role: 'keeper', program: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, genesis: BATTLE_DEVNET.genesisHash, battle: key(50), signer: wallet.address, journal_sha256: '0'.repeat(64), births_sha256: '0'.repeat(64) });
  const ctx = newSendContext({ chain: port, state, wallet, admitted, reviewFingerprint: 'ab'.repeat(32), cuPrice: 0n, clockMs: v.clockMs, sleep: v.sleep });
  const read = await readChain(port, [], 0n, { sleep: v.sleep });
  await assert.rejects(act(ctx, 'start', read, c => prepareStartBattle(c, key(50)), []), (e: unknown) => e instanceof RunnerRefusal && e.category === 'genesis');
  assert.ok(!calls.some(c => c.body.method === 'sendTransaction'));
});

test('battle_devnet_reads_a_padded_program_data_row', async () => {
  // A devnet ProgramData padded to `--max-len` 512,000 (512,045 bytes) is one large row: decoded
  // through the 1 MiB bound; 1,048,577 bytes are refused; every other row keeps its 12 KiB bound.
  const v = virtual();
  let size = 512_045;
  const { fetch } = stubFetch(m => {
    if (m === 'getEpochInfo') return epochInfo(500);
    if (m !== 'getMultipleAccounts') return null;
    const big = new Uint8Array(size); big[0] = 3; big[size - 1] = 9;
    return { context: { slot: 501 }, value: [
      { data: [b64(new Uint8Array(36)), 'base64'], executable: true, lamports: 1, owner: battleChain.LOADER_V3, rentEpoch: 0, space: 36 },
      { data: [b64(big), 'base64'], executable: false, lamports: 1, owner: battleChain.LOADER_V3, rentEpoch: 0, space: size },
      { data: [b64(clockBytes()), 'base64'], executable: false, lamports: 1, owner: 'Sysvar1111111111111111111111111111111111111', rentEpoch: 0, space: 40 },
    ] };
  });
  const port = kitBattleChain(createBattleDevnetRpc({ fetch, sleep: v.sleep, clockMs: v.clockMs }));
  const read = await readChain(port, [key(60), key(61)], 0n, { sleep: v.sleep, attempts: 1 }, 1);
  assert.deepEqual([read.accounts[0]!.executable, read.accounts[1]!.data.length, read.accounts[1]!.data[size - 1], read.accounts[1]!.executable], [true, 512_045, 9, false]);
  // Not the large row: the 12 KiB bound refuses it.
  await assert.rejects(readChain(port, [key(60), key(61)], 0n, { sleep: v.sleep, attempts: 1 }), (e: unknown) => e instanceof RunnerRefusal && e.category === 'rpc');
  size = 1_048_577;
  await assert.rejects(readChain(port, [key(60), key(61)], 0n, { sleep: v.sleep, attempts: 1 }, 1), (e: unknown) => e instanceof RunnerRefusal && e.category === 'rpc');
});

// ----- step 4d-4: the operator's own devnet RPC through BATTLE_DEVNET_RPC_URL (a secret) -----

/** A fake API key: never a real one; every output must stay free of it. */
const FAKE_KEY = 'fp065FakeApiKeyNotReal0123';
const ENV_URL = `https://devnet.rpc-provider.test/?api-key=${FAKE_KEY}`;
/** URLs the operator's variable must never be: each is refused, and no refusal names it. */
const BAD_URLS = [
  `http://devnet.rpc-provider.test/?api-key=${FAKE_KEY}`,
  `https://user:${FAKE_KEY}@devnet.rpc-provider.test/`,
  `https://${FAKE_KEY}@devnet.rpc-provider.test/`,
  `https://devnet.rpc-provider.test/#${FAKE_KEY}`,
  `https://devnet.rpc-provider.test/?api-key=${FAKE_KEY}#`,
  `https://127.0.0.1/?api-key=${FAKE_KEY}`,
  `https://2130706433/?api-key=${FAKE_KEY}`,
  `https://[::1]/?api-key=${FAKE_KEY}`,
  `https://localhost/?api-key=${FAKE_KEY}`,
  `https://rpc.localhost/?api-key=${FAKE_KEY}`,
  `https://devnet/?api-key=${FAKE_KEY}`,
  `https://devnet.rpc-provider.test/?api-key=${FAKE_KEY} x`,
  `ftp://devnet.rpc-provider.test/${FAKE_KEY}`,
  `devnet.rpc-provider.test/?api-key=${FAKE_KEY}`,
  `https:///${FAKE_KEY}`,
];
const createRpcOver = (transport: RpcTransport) => createRpc({ api: createSolanaRpcApi({ defaultCommitment: 'finalized' }), transport });
const leaks = (x: unknown) => {
  const text = `${inspect(x, { showHidden: true, depth: 8 })} ${JSON.stringify(x, (_k, v) => typeof v === 'bigint' ? v.toString() : v) ?? ''} ${x instanceof Error ? `${x.message} ${x.stack ?? ''}` : String(x)}`;
  return text.includes(FAKE_KEY) || text.includes('rpc-provider.test');
};

test('battle_devnet_https_transport_takes_only_a_validated_host_name_url', async () => {
  // The one export added to examples/direct.ts: the shared lossless transport at an https URL of
  // the caller (a host name, no userinfo, no fragment). Its query may carry an API key: a refusal
  // never names the URL, not even in its stack or own properties.
  const { fetch, calls } = stubFetch(m => m === 'getGenesisHash' ? BATTLE_DEVNET.genesisHash : null);
  const rpc = createRpcOver(createLosslessHttpsTransport(ENV_URL, { fetch }));
  assert.equal(await rpc.getGenesisHash().send(), BATTLE_DEVNET.genesisHash);
  assert.deepEqual(calls.map(c => [c.url, c.init.method, c.init.redirect, c.init.credentials, c.init.referrerPolicy]), [[ENV_URL, 'POST', 'error', 'omit', 'no-referrer']]);
  // A port and an explicit default path pass too.
  for (const ok of ['https://rpc.example-provider.test:8443/v1/', 'https://a-b.c-d.test']) createLosslessHttpsTransport(ok, { fetch });
  for (const bad of BAD_URLS) {
    let thrown: unknown = null;
    try { createLosslessHttpsTransport(bad, { fetch }); } catch (e) { thrown = e; }
    assert.ok(thrown instanceof Error && thrown.message === 'Local RPC rejected: https endpoint', `refused: ${bad.replace(FAKE_KEY, 'K')}`);
    assert.ok(!leaks(thrown), `no URL in the refusal of ${bad.replace(FAKE_KEY, 'K')}`);
  }
  for (const bad of [undefined, null, 42, 'x'.repeat(5000)]) assert.throws(() => createLosslessHttpsTransport(bad as unknown as string, { fetch }), /https endpoint/);
  // The shared transport's own checks stay (a bad deadline is refused as before).
  assert.throws(() => createLosslessHttpsTransport(ENV_URL, { fetch, timeoutMs: 0 }), /fetch or deadline config/);
});

test('battle_devnet_rpc_from_the_environment_is_public_unless_set_and_keeps_its_url_hidden', () => {
  assert.equal(DEVNET_RPC_ENV, 'BATTLE_DEVNET_RPC_URL');
  assert.deepEqual([...RPC_DETAILS], ['devnet rpc url', 'devnet fallback rpc url']);
  // Unset or empty: the compiled-in public URL, as before.
  assert.equal(devnetRpcFromEnv(undefined), PUBLIC_DEVNET_RPC);
  assert.equal(devnetRpcFromEnv(''), PUBLIC_DEVNET_RPC);
  assert.deepEqual({ ...PUBLIC_DEVNET_RPC }, { kind: 'public' });
  // Set: the env RPC. Its URL is no property: JSON, inspect and a spread see only the kind.
  const env = devnetRpcFromEnv(ENV_URL);
  assert.deepEqual([env.kind, { ...env }, JSON.stringify(env), Object.isFrozen(env)], ['env', { kind: 'env' }, '{"kind":"env"}', true]);
  assert.ok(!leaks(env));
  // A bad one: refused early ('rpc', 'devnet rpc url'), the URL in no part of the refusal.
  for (const bad of BAD_URLS) {
    let thrown: unknown = null;
    try { devnetRpcFromEnv(bad); } catch (e) { thrown = e; }
    assert.ok(thrown instanceof RunnerRefusal && thrown.category === 'rpc' && thrown.detail === 'devnet rpc url', bad.replace(FAKE_KEY, 'K'));
    assert.ok(!leaks(thrown), bad.replace(FAKE_KEY, 'K'));
  }
});

test('battle_devnet_endpoint_chain_posts_to_the_environment_rpc_with_the_same_pins', async () => {
  // endpointChain with the env RPC: every call goes to its URL, through the one pacer (400 ms), with
  // the transport's request flags; the devnet genesis is still the pin (another genesis is never
  // kept); a forged {kind: 'env'} without a URL of devnetRpcFromEnv is refused, never public.
  let genesis = MAINNET_BETA_GENESIS_HASH;
  const { fetch, calls } = stubFetch(m => m === 'getGenesisHash' ? genesis : m === 'getEpochInfo' ? epochInfo(500) : null);
  const real = globalThis.fetch;
  globalThis.fetch = fetch;
  try {
    const dv = { kind: 'devnet' as const, url: BATTLE_DEVNET.url, genesis: BATTLE_DEVNET.genesisHash };
    const port = endpointChain(dv, devnetRpcFromEnv(ENV_URL));
    assert.equal(await port.genesisHash(), MAINNET_BETA_GENESIS_HASH, 'another genesis: reported, not kept');
    genesis = BATTLE_DEVNET.genesisHash;
    assert.equal(await port.genesisHash(), BATTLE_DEVNET.genesisHash);
    genesis = MAINNET_BETA_GENESIS_HASH;
    assert.equal(await port.genesisHash(), BATTLE_DEVNET.genesisHash, 'the devnet answer is kept');
    await port.finalizedHead();
    assert.deepEqual(calls.map(c => [c.url, c.body.method]), [[ENV_URL, 'getGenesisHash'], [ENV_URL, 'getGenesisHash'], [ENV_URL, 'getEpochInfo']]);
    for (let i = 1; i < calls.length; i++) assert.ok(calls[i]!.at - calls[i - 1]!.at >= 390, String(calls[i]!.at - calls[i - 1]!.at));
    for (const c of calls) assert.deepEqual([c.init.method, c.init.redirect, c.init.credentials, c.init.referrerPolicy], ['POST', 'error', 'omit', 'no-referrer']);
    assert.ok(!leaks(port));
    // The public RPC when none is set, as before.
    const before = calls.length;
    await endpointChain(dv, PUBLIC_DEVNET_RPC).finalizedHead();
    await endpointChain(dv).finalizedHead();
    assert.deepEqual(calls.slice(before).map(c => c.url), [BATTLE_DEVNET.url, BATTLE_DEVNET.url]);
    assert.throws(() => endpointChain(dv, Object.freeze({ kind: 'env' as const })), (e: unknown) => e instanceof RunnerRefusal && e.category === 'rpc' && e.detail === 'devnet rpc url');
    // Loopback ignores it: the loopback URL, whatever RPC is passed.
    const n = calls.length;
    await endpointChain({ kind: 'loopback', url: 'http://127.0.0.1:1', genesis: key(7) }, devnetRpcFromEnv(ENV_URL)).finalizedHead();
    assert.deepEqual(calls.slice(n).map(c => c.url), ['http://127.0.0.1:1']);
  } finally {
    globalThis.fetch = real;
  }
});

// ----- step 4d-10: the operator's fallback devnet RPC (BATTLE_DEVNET_RPC_FALLBACK_URL, a secret) -----

/** A second fake key and URL (the fallback's): no output may ever hold either. */
const FB_KEY = 'fp065FallbackKeyNotReal4567';
const FB_URL = `https://devnet.rpc-fallback.test/?api_key=${FB_KEY}`;
const leaksAny = (x: unknown) => {
  const text = `${inspect(x, { showHidden: true, depth: 8 })} ${JSON.stringify(x, (_k, v) => typeof v === 'bigint' ? v.toString() : v) ?? ''} ${x instanceof Error ? `${x.message} ${x.stack ?? ''}` : String(x)}`;
  return leaks(x) || text.includes(FB_KEY) || text.includes('rpc-fallback.test');
};
type Which = 'primary' | 'fallback' | 'public' | 'other';
/** What an endpoint does with one call: a result, a fetch that fails naming its URL, an HTTP
 * status, or a JSON-RPC error answer. */
const FAIL = Symbol('fail');
type Answer = unknown;
type TwoCall = { which: Which; method: string; params: unknown[]; at: number };
/** A fetch stub for the two endpoints (the env URL is the primary, FB_URL the fallback). */
function twoFetch(answer: (which: Which, method: string, params: unknown[]) => Answer, clock: () => number = () => Date.now()) {
  const calls: TwoCall[] = [];
  const fake = (async (url: string | URL, init?: RequestInit) => {
    const u = String(url);
    const which: Which = u === ENV_URL ? 'primary' : u === FB_URL ? 'fallback' : u === BATTLE_DEVNET.url ? 'public' : 'other';
    const body = JSON.parse(String(init!.body)) as Call['body'];
    calls.push({ which, method: body.method, params: body.params, at: clock() });
    const a = answer(which, body.method, body.params);
    if (a === FAIL) throw new TypeError(`fetch failed: ${u}`, { cause: new Error(`connect ECONNREFUSED ${u}`) });
    if (a instanceof Response) return a;
    if (a !== null && typeof a === 'object' && 'rpcError' in a) {
      return new Response(JSON.stringify({ jsonrpc: '2.0', id: body.id, error: { code: (a as { rpcError: number }).rpcError, message: `node answer from ${u}` } }), { status: 200, headers: { 'content-type': 'application/json' } });
    }
    return new Response(JSON.stringify({ jsonrpc: '2.0', id: body.id, result: a }), { status: 200, headers: { 'content-type': 'application/json' } });
  }) as typeof globalThis.fetch;
  return { fetch: fake, calls };
}
const isGenesisRefusal = (detail: string) => (e: unknown) => e instanceof RunnerRefusal && e.category === 'genesis' && e.detail === detail;
const trace = (calls: readonly TwoCall[]) => calls.map(c => `${c.which} ${c.method}`);

test('battle_devnet_fallback_serves_what_the_first_rpc_fails_and_stays_until_it_fails', async () => {
  // A call the active endpoint fails (no answer, HTTP 5xx) goes once to the other; if that one
  // serves it, it is the active one from then on (one `onSwitch`), and the first is not asked again
  // until the second fails a call. Both failing: the call fails (RpcFailure), nothing moves.
  const v = virtual();
  const up = { primary: true, fallback: true };
  const { fetch, calls } = twoFetch((which, m) => {
    if (!up[which as 'primary' | 'fallback']) return which === 'primary' ? FAIL : new Response('busy', { status: 503 });
    return m === 'getGenesisHash' ? BATTLE_DEVNET.genesisHash : m === 'getEpochInfo' ? epochInfo(which === 'primary' ? 500 : 600) : null;
  }, v.clockMs);
  const switches: string[] = [];
  const port = createBattleDevnetChain({ url: ENV_URL, fallbackUrl: FB_URL, fetch, sleep: v.sleep, clockMs: v.clockMs, hooks: { onSwitch: to => switches.push(to) } });
  // Admission's genesis read checks both endpoints and answers the pin.
  assert.equal(await port.genesisHash(), BATTLE_DEVNET.genesisHash);
  assert.deepEqual(trace(calls).sort(), ['fallback getGenesisHash', 'primary getGenesisHash']);
  assert.equal((await port.finalizedHead()).slot, 500n, 'the first endpoint serves while it answers');
  up.primary = false;
  let n = calls.length;
  assert.equal((await port.finalizedHead()).slot, 600n, 'the fallback serves the call the first one failed');
  assert.deepEqual([trace(calls.slice(n)), switches], [['primary getEpochInfo', 'fallback getEpochInfo'], ['fallback']]);
  up.primary = true;
  n = calls.length;
  assert.equal((await port.finalizedHead()).slot, 600n);
  assert.deepEqual(trace(calls.slice(n)), ['fallback getEpochInfo'], 'it stays on the fallback, the first one is not asked');
  up.fallback = false;
  n = calls.length;
  assert.equal((await port.finalizedHead()).slot, 500n, 'back to the first when the fallback fails');
  assert.deepEqual([trace(calls.slice(n)), switches], [['fallback getEpochInfo', 'primary getEpochInfo'], ['fallback', 'primary']]);
  up.primary = false;
  n = calls.length;
  const e = await port.finalizedHead().then(() => null, (x: unknown) => x);
  assert.ok(e instanceof RpcFailure, 'both down: an RPC failure, a wait for the runner');
  assert.deepEqual([trace(calls.slice(n)), switches], [['primary getEpochInfo', 'fallback getEpochInfo'], ['fallback', 'primary']], 'nothing moves');
  up.primary = true;
  n = calls.length;
  await port.finalizedHead();
  assert.deepEqual(trace(calls.slice(n)), ['primary getEpochInfo'], 'still on the first one');
  assert.ok(!leaksAny(port) && !leaksAny(e));
});

test('battle_devnet_fallback_is_bound_by_the_devnet_genesis_before_it_serves', async () => {
  const v = virtual();
  const mk = (answer: (which: Which, m: string) => Answer) => {
    const f = twoFetch((which, m) => answer(which, m), v.clockMs);
    return { ...f, port: createBattleDevnetChain({ url: ENV_URL, fallbackUrl: FB_URL, fetch: f.fetch, sleep: v.sleep, clockMs: v.clockMs }) };
  };
  const head = (m: string) => m === 'getEpochInfo' ? epochInfo(700) : null;
  // Another cluster's URL in either variable: refused at admission's genesis read, naming which.
  for (const [wrong, detail] of [['fallback', 'fallback rpc'], ['primary', 'primary rpc']] as const) {
    const { port } = mk((which, m) => m === 'getGenesisHash' ? (which === wrong ? MAINNET_BETA_GENESIS_HASH : BATTLE_DEVNET.genesisHash) : head(m));
    const e = await port.genesisHash().then(() => null, (x: unknown) => x);
    assert.ok(isGenesisRefusal(detail)(e), `${wrong}: ${String(e)}`);
    assert.ok(!leaksAny(e));
  }
  // A fallback down at admission: the first one's pin is enough to start; the fallback is checked
  // right before it first serves, then serves.
  let fallbackUp = false;
  let fallbackGenesis: string = BATTLE_DEVNET.genesisHash;
  let primaryUp = true;
  const a = mk((which, m) => {
    if (which === 'fallback' && !fallbackUp) return FAIL;
    if (which === 'primary' && !primaryUp) return FAIL;
    return m === 'getGenesisHash' ? (which === 'fallback' ? fallbackGenesis : BATTLE_DEVNET.genesisHash) : head(m);
  });
  assert.equal(await a.port.genesisHash(), BATTLE_DEVNET.genesisHash);
  fallbackUp = true;
  primaryUp = false;
  let n = a.calls.length;
  await a.port.finalizedHead();
  assert.deepEqual(trace(a.calls.slice(n)), ['primary getEpochInfo', 'fallback getGenesisHash', 'fallback getEpochInfo']);
  // The same, but the fallback then answers another cluster: that call is refused `genesis`.
  fallbackUp = false;
  primaryUp = true;
  fallbackGenesis = MAINNET_BETA_GENESIS_HASH;
  const b = mk((which, m) => {
    if (which === 'fallback' && !fallbackUp) return FAIL;
    if (which === 'primary' && !primaryUp) return FAIL;
    return m === 'getGenesisHash' ? (which === 'fallback' ? fallbackGenesis : BATTLE_DEVNET.genesisHash) : head(m);
  });
  assert.equal(await b.port.genesisHash(), BATTLE_DEVNET.genesisHash);
  fallbackUp = true;
  primaryUp = false;
  n = b.calls.length;
  const e = await b.port.finalizedHead().then(() => null, (x: unknown) => x);
  assert.ok(isGenesisRefusal('fallback rpc')(e), String(e));
  assert.deepEqual(trace(b.calls.slice(n)), ['primary getEpochInfo', 'fallback getGenesisHash'], 'nothing else asked of it');
  // Both down at admission: an RPC failure (admission retries it), no pin answered.
  const c = mk(() => FAIL);
  assert.ok(await c.port.genesisHash().then(() => false, (x: unknown) => x instanceof RpcFailure));
  // A first RPC that answers every call with a JSON-RPC error (a refused key): never admitted, the
  // fallback serves.
  const switches: string[] = [];
  const f = twoFetch((which, m) => which === 'primary' ? { rpcError: -32401 } : m === 'getGenesisHash' ? BATTLE_DEVNET.genesisHash : head(m), v.clockMs);
  const d = createBattleDevnetChain({ url: ENV_URL, fallbackUrl: FB_URL, fetch: f.fetch, sleep: v.sleep, clockMs: v.clockMs, hooks: { onSwitch: to => switches.push(to) } });
  assert.equal(await d.genesisHash(), BATTLE_DEVNET.genesisHash);
  n = f.calls.length;
  assert.equal((await d.finalizedHead()).slot, 700n);
  assert.deepEqual([trace(f.calls.slice(n)), switches], [['primary getGenesisHash', 'fallback getEpochInfo'], ['fallback']]);
});

test('battle_devnet_fallback_takes_a_node_behind_and_leaves_other_node_answers_alone', async () => {
  // A JSON-RPC error answer that is not a node behind (here invalid params) is the node's answer:
  // no other endpoint is asked, the caller gets its RPC failure. A node behind (minContextSlot not
  // reached, -32016; unhealthy, -32005) sends the same request once to the other endpoint, which
  // then serves and becomes the active one; both behind: the first one's answer, nothing moves.
  const v = virtual();
  const switches: string[] = [];
  const answers: Record<'primary' | 'fallback', Answer> = { primary: { rpcError: -32602 }, fallback: { context: { slot: 950 }, value: [{ data: [b64(clockBytes()), 'base64'], executable: false, lamports: 1, owner: 'Sysvar1111111111111111111111111111111111111', rentEpoch: 0, space: 40 }] } };
  const { fetch, calls } = twoFetch((which, m) => m === 'getGenesisHash' ? BATTLE_DEVNET.genesisHash : m === 'getMultipleAccounts' ? answers[which as 'primary' | 'fallback'] : null, v.clockMs);
  const port = createBattleDevnetChain({ url: ENV_URL, fallbackUrl: FB_URL, fetch, sleep: v.sleep, clockMs: v.clockMs, hooks: { onSwitch: to => switches.push(to) } });
  await port.genesisHash();
  let n = calls.length;
  const e = await port.readWithClock([], 900n).then(() => null, (x: unknown) => x);
  assert.ok(e instanceof RpcFailure && !leaksAny(e), String(e));
  assert.deepEqual([trace(calls.slice(n)), switches], [['primary getMultipleAccounts'], []]);
  for (const code of [-32016, -32005]) {
    answers.primary = { rpcError: code };
    switches.length = 0;
    const p = createBattleDevnetChain({ url: ENV_URL, fallbackUrl: FB_URL, fetch, sleep: v.sleep, clockMs: v.clockMs, hooks: { onSwitch: to => switches.push(to) } });
    await p.genesisHash();
    n = calls.length;
    assert.equal((await p.readWithClock([], 900n)).slot, 950n, `${code}: the fallback serves`);
    assert.deepEqual([trace(calls.slice(n)), switches], [['primary getMultipleAccounts', 'fallback getMultipleAccounts'], ['fallback']]);
  }
  answers.primary = { rpcError: -32016 };
  answers.fallback = { rpcError: -32016 };
  switches.length = 0;
  const both = createBattleDevnetChain({ url: ENV_URL, fallbackUrl: FB_URL, fetch, sleep: v.sleep, clockMs: v.clockMs, hooks: { onSwitch: to => switches.push(to) } });
  await both.genesisHash();
  n = calls.length;
  assert.ok(await both.readWithClock([], 900n).then(() => false, (x: unknown) => x instanceof RpcFailure));
  n = calls.length;
  assert.ok(await both.readWithClock([], 900n).then(() => false, (x: unknown) => x instanceof RpcFailure));
  assert.deepEqual([trace(calls.slice(n)), switches], [['primary getMultipleAccounts', 'fallback getMultipleAccounts'], []], 'still the first one');
});

test('battle_devnet_fallback_reports_each_genesis_check_and_switches_only_a_call_that_failed_over', async () => {
  // onCheck: true once an endpoint answered the pin, false for a check with no answer (a dead or
  // mis-keyed fallback is visible at the start). Overlapping calls: one that the first endpoint
  // served never moves the calls back after another call moved them.
  const v = virtual();
  const checks: string[] = [];
  let fallbackUp = false;
  const { fetch } = twoFetch((which, m) => which === 'fallback' && !fallbackUp ? new Response('no', { status: 401 }) : m === 'getGenesisHash' ? BATTLE_DEVNET.genesisHash : m === 'getEpochInfo' ? epochInfo(1000) : null, v.clockMs);
  const port = createBattleDevnetChain({ url: ENV_URL, fallbackUrl: FB_URL, fetch, sleep: v.sleep, clockMs: v.clockMs, hooks: { onCheck: (role, ok) => checks.push(`${role} ${ok}`) } });
  assert.equal(await port.genesisHash(), BATTLE_DEVNET.genesisHash);
  assert.deepEqual(checks.sort(), ['fallback false', 'primary true']);
  fallbackUp = true;
  await port.genesisHash();
  assert.deepEqual(checks.slice(2), [], 'the port keeps the pin: no second admission check');
  // Overlapping calls: call A's primary attempt fails and A moves the calls to the fallback; call
  // B, started at the same time on the primary, gets its answer only after that move. B was served
  // by its first endpoint: it must not move the calls back.
  let n = 0;
  let release: () => void = () => {};
  const moved = new Promise<void>(r => { release = r; });
  const switches: string[] = [];
  const reply = (id: unknown, result: unknown) => new Response(JSON.stringify({ jsonrpc: '2.0', id, result }), { status: 200, headers: { 'content-type': 'application/json' } });
  const gated = (async (url: string | URL, init?: RequestInit) => {
    const body = JSON.parse(String(init!.body)) as Call['body'];
    if (body.method === 'getGenesisHash') return reply(body.id, BATTLE_DEVNET.genesisHash);
    if (String(url) === ENV_URL && n++ === 0) throw new TypeError('fetch failed');
    if (String(url) === ENV_URL) await moved;
    return reply(body.id, epochInfo(1100));
  }) as typeof globalThis.fetch;
  const q = createBattleDevnetChain({ url: ENV_URL, fallbackUrl: FB_URL, fetch: gated, sleep: v.sleep, clockMs: v.clockMs, hooks: { onSwitch: to => { switches.push(to); release(); } } });
  await q.genesisHash();
  await Promise.all([q.finalizedHead(), q.finalizedHead()]);
  assert.deepEqual(switches, ['fallback']);
  // And the calls stay on the fallback.
  const m = n;
  await q.finalizedHead();
  assert.equal(n, m, 'the primary is not asked');
});

test('battle_devnet_fallback_resends_the_same_packet_and_paces_on_its_own', async () => {
  // The send the first RPC throttles (HTTP 429) goes to the fallback byte for byte (one signature:
  // it lands at most once), without waiting for the first one's backoff: each endpoint has its own
  // pacer. Back on the first one (the fallback failing a call), its backoff still holds.
  const v = virtual();
  let throttle = true, fallbackUp = true;
  const { fetch, calls } = twoFetch((which, m) => {
    if (which === 'primary' && throttle && m !== 'getGenesisHash') return new Response('slow down', { status: 429 });
    if (which === 'fallback' && !fallbackUp) return FAIL;
    return m === 'getGenesisHash' ? BATTLE_DEVNET.genesisHash : m === 'sendTransaction' ? 'sig' : m === 'getEpochInfo' ? epochInfo(800) : null;
  }, v.clockMs);
  const port = createBattleDevnetChain({ url: ENV_URL, fallbackUrl: FB_URL, fetch, sleep: v.sleep, clockMs: v.clockMs });
  await port.genesisHash();
  const wire = Uint8Array.from({ length: 200 }, (_, i) => i);
  const n = calls.length;
  assert.equal(await port.operations.sendTransaction(wire), 'sig');
  const [p, f] = calls.slice(n);
  assert.deepEqual([p!.which, f!.which, p!.method, f!.method], ['primary', 'fallback', 'sendTransaction', 'sendTransaction']);
  assert.deepEqual(f!.params, p!.params, 'the same packet, the same options');
  assert.equal((p!.params as unknown[])[0], b64(wire));
  assert.ok(f!.at - p!.at < DEVNET_PACE.backoffMs, `the fallback did not wait for the first one's backoff: ${f!.at - p!.at} ms`);
  throttle = false;
  fallbackUp = false;
  const m = calls.length;
  assert.equal((await port.finalizedHead()).slot, 800n);
  const [fb, back] = calls.slice(m);
  assert.deepEqual([fb!.which, back!.which], ['fallback', 'primary']);
  assert.ok(back!.at - p!.at >= DEVNET_PACE.backoffMs, `the first one's backoff holds: ${back!.at - p!.at} ms`);
});

test('battle_devnet_rpc_from_the_environment_with_a_fallback_keeps_both_urls_hidden', async () => {
  assert.equal(DEVNET_RPC_FALLBACK_ENV, 'BATTLE_DEVNET_RPC_FALLBACK_URL');
  // Both set: the env RPC with a fallback; only the fallback: the public one with a fallback;
  // an empty fallback is unset. No URL is a property: JSON, inspect and a spread see kind and flag.
  const both = devnetRpcFromEnv(ENV_URL, FB_URL);
  assert.deepEqual([{ ...both }, JSON.stringify(both), Object.isFrozen(both)], [{ kind: 'env', fallback: true }, '{"kind":"env","fallback":true}', true]);
  const onlyFb = devnetRpcFromEnv(undefined, FB_URL);
  assert.deepEqual({ ...onlyFb }, { kind: 'public', fallback: true });
  assert.deepEqual({ ...devnetRpcFromEnv('', FB_URL) }, { kind: 'public', fallback: true });
  assert.deepEqual({ ...devnetRpcFromEnv(ENV_URL, '') }, { kind: 'env' });
  assert.equal(devnetRpcFromEnv(undefined, ''), PUBLIC_DEVNET_RPC);
  assert.equal(devnetRpcFromEnv(undefined, undefined), PUBLIC_DEVNET_RPC);
  assert.ok(!leaksAny(both) && !leaksAny(onlyFb));
  // A bad fallback: refused early with its own detail; a bad first URL is named first.
  for (const bad of BAD_URLS) {
    for (const [value, fallback, detail] of [[ENV_URL, bad, 'devnet fallback rpc url'], [undefined, bad, 'devnet fallback rpc url'], [bad, FB_URL, 'devnet rpc url'], [bad, bad, 'devnet rpc url']] as const) {
      let thrown: unknown = null;
      try { devnetRpcFromEnv(value, fallback); } catch (e) { thrown = e; }
      assert.ok(thrown instanceof RunnerRefusal && thrown.category === 'rpc' && thrown.detail === detail, `${detail}: ${bad.replace(FAKE_KEY, 'K')}`);
      assert.ok(!leaksAny(thrown));
    }
  }
  // endpointChain: the first URL, then the fallback when it throttles (HTTP 429; onSwitch), at once:
  // the process keeps one pacer per endpoint, so the first one's backoff never delays the fallback.
  // Forged RPCs are refused.
  const { fetch, calls } = twoFetch((which, m) => which === 'primary' && m === 'getEpochInfo' ? new Response('slow down', { status: 429 }) : m === 'getGenesisHash' ? BATTLE_DEVNET.genesisHash : m === 'getEpochInfo' ? epochInfo(900) : null);
  const real = globalThis.fetch;
  globalThis.fetch = fetch;
  try {
    const dv = { kind: 'devnet' as const, url: BATTLE_DEVNET.url, genesis: BATTLE_DEVNET.genesisHash };
    const switches: string[] = [];
    const port = endpointChain(dv, both, { onSwitch: to => switches.push(to) });
    assert.equal(await port.genesisHash(), BATTLE_DEVNET.genesisHash);
    assert.equal((await port.finalizedHead()).slot, 900n);
    assert.deepEqual([trace(calls).slice(2), switches], [['primary getEpochInfo', 'fallback getEpochInfo'], ['fallback']]);
    assert.deepEqual(trace(calls).slice(0, 2).sort(), ['fallback getGenesisHash', 'primary getGenesisHash']);
    assert.ok(calls[3]!.at - calls[2]!.at < DEVNET_PACE.backoffMs, `no shared backoff: ${calls[3]!.at - calls[2]!.at} ms`);
    // Only a fallback: the public URL first.
    const n = calls.length;
    await endpointChain(dv, onlyFb).genesisHash();
    assert.deepEqual(trace(calls.slice(n)).sort(), ['fallback getGenesisHash', 'public getGenesisHash']);
    assert.ok(!leaksAny(port));
    for (const [forged, detail] of [[{ kind: 'env', fallback: true }, 'devnet rpc url'], [{ kind: 'public', fallback: true }, 'devnet fallback rpc url']] as const) {
      assert.throws(() => endpointChain(dv, Object.freeze({ ...forged })), (e: unknown) => e instanceof RunnerRefusal && e.category === 'rpc' && e.detail === detail);
    }
  } finally {
    globalThis.fetch = real;
  }
});

test('battle_devnet_failover_transport_answers_genesis_only_after_an_endpoint_did', async () => {
  // The two-endpoint transport over plain transports: the genesis answer is the pin, and only after
  // an endpoint answered it; the request's own id comes back.
  const answers: Record<string, unknown> = { a: BATTLE_DEVNET.genesisHash, b: { error: true } };
  const endpoint = (name: string): RpcTransport => (async ({ payload }: { payload: unknown }) => {
    const a = answers[name];
    if (a === FAIL) throw new Error('down');
    const id = (payload as { id: string }).id;
    return (a !== null && typeof a === 'object') ? { jsonrpc: '2.0', id, error: { code: -1, message: 'x' } } : { jsonrpc: '2.0', id, result: a };
  }) as RpcTransport;
  const t = failoverTransport([endpoint('a'), endpoint('b')], BATTLE_DEVNET.genesisHash);
  assert.deepEqual(await t({ payload: { jsonrpc: '2.0', id: 'q1', method: 'getGenesisHash', params: [] } }), { jsonrpc: '2.0', id: 'q1', result: BATTLE_DEVNET.genesisHash });
  answers.a = FAIL;
  answers.b = FAIL;
  const u = failoverTransport([endpoint('a'), endpoint('b')], BATTLE_DEVNET.genesisHash);
  await assert.rejects(u({ payload: { jsonrpc: '2.0', id: 'q2', method: 'getGenesisHash', params: [] } }), /down/);
  await assert.rejects(u({ payload: { jsonrpc: '2.0', id: 'q3', method: 'getEpochInfo', params: [] } }), /down/);
});
