import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {isAddress} from '@solana/kit';
import {DEVNET_GENESIS_HASH} from '@flashpoint/client';
import {FLASHPOINT_BATTLE_PROGRAM_ADDRESS, type Battle} from '@flashpoint/client/battle/generated';
import {describe, expect, it} from 'vitest';
import {DEVNET_BATTLES} from '../src/battle/source/devnet-battles';
import {SYSVAR_CLOCK, SYSVAR_OWNER, TOKEN_PROGRAM, ViewerRefusal, battleAddressFromQuery, createDevnetReader, type JsonFetch, type RefusalKind} from '../src/battle/source/devnet-read';
import {BATTLE_ADDRESS, MINT, VAULT, battleBytes, clockBytes, loneSurvivor, tokenAccountBytes} from './battle-viewer-fixtures';

type Row = Readonly<{owner: string; data: Uint8Array}> | null;
type Call = Readonly<{method: string; params: readonly unknown[]}>;

const base64 = (bytes: Uint8Array): string => Buffer.from(bytes).toString('base64');

type Chain = {genesis: string; slot: number; rows: Map<string, Row>; status?: number; error?: unknown; malformed?: boolean; throws?: boolean};

function chain(battle: Battle = loneSurvivor()): Chain {
  return {
    genesis: DEVNET_GENESIS_HASH,
    slot: 500,
    rows: new Map<string, Row>([
      [BATTLE_ADDRESS, {owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: battleBytes(battle)}],
      [VAULT, {owner: TOKEN_PROGRAM, data: tokenAccountBytes(MINT, BATTLE_ADDRESS, 3_000_000n)}],
      [SYSVAR_CLOCK, {owner: SYSVAR_OWNER, data: clockBytes(500n, 1_764_500_000n)}],
    ]),
  };
}

/** A JSON-RPC stub over `state`, recording every call; no request leaves the process. */
function stub(state: Chain): {fetch: JsonFetch; calls: Call[]} {
  const calls: Call[] = [];
  const fetch: JsonFetch = async (_url, init) => {
    const request = JSON.parse(init.body) as {id: number; method: string; params: unknown[]};
    calls.push({method: request.method, params: request.params});
    if (state.throws) throw new TypeError('network down');
    const status = state.status ?? 200;
    const reply = (body: unknown) => ({ok: status >= 200 && status < 300, status, json: async () => body});
    if (state.error !== undefined) return reply({jsonrpc: '2.0', id: request.id, error: state.error});
    if (request.method === 'getGenesisHash') return reply({jsonrpc: '2.0', id: request.id, result: state.genesis});
    const keys = request.params[0] as string[];
    if (state.malformed) return reply({jsonrpc: '2.0', id: request.id, result: {context: {slot: state.slot}, value: []}});
    const value = keys.map(k => {
      const row = state.rows.get(k) ?? null;
      return row === null ? null : {owner: row.owner, data: [base64(row.data), 'base64'], executable: false, lamports: 1, rentEpoch: 0, space: row.data.length};
    });
    return reply({jsonrpc: '2.0', id: request.id, result: {context: {slot: state.slot}, value}});
  };
  return {fetch, calls};
}

function clockTicks(...values: number[]): () => number {
  let i = 0;
  return () => values[Math.min(i++, values.length - 1)]!;
}

async function refusal(promise: Promise<unknown>): Promise<ViewerRefusal> {
  const error = await promise.then(() => null, (e: unknown) => e);
  expect(error).toBeInstanceOf(ViewerRefusal);
  return error as ViewerRefusal;
}

describe('devnet reader', () => {
  it('reads the battle, its vault and the Clock from one bank after one genesis check', async () => {
    const state = chain();
    const {fetch, calls} = stub(state);
    const reader = createDevnetReader({fetch, nowMs: clockTicks(1000, 1100, 1200, 1300)});
    const first = await reader.read(BATTLE_ADDRESS as never);
    expect(first.battle).toEqual(loneSurvivor());
    expect(first.vault).toEqual({amount: 3_000_000n});
    expect(first.clock).toMatchObject({unix: 1_764_500_000n, slot: 500n, observedAtMs: 1250});
    expect(first.contextSlot).toBe(500n);
    expect(calls.map(c => c.method)).toEqual(['getGenesisHash', 'getMultipleAccounts', 'getMultipleAccounts']);
    expect(calls[1]!.params[0]).toEqual([BATTLE_ADDRESS]);
    expect(calls[2]!.params[0]).toEqual([BATTLE_ADDRESS, VAULT, SYSVAR_CLOCK]);
    expect(calls[2]!.params[1]).toMatchObject({encoding: 'base64', commitment: 'confirmed', minContextSlot: 500});
    state.slot = 510;
    await reader.read(BATTLE_ADDRESS as never);
    expect(calls.map(c => c.method).slice(3)).toEqual(['getMultipleAccounts']);
    expect(calls[3]!.params[1]).toMatchObject({minContextSlot: 500});
    expect(calls.every(c => !['getProgramAccounts', 'sendTransaction'].includes(c.method))).toBe(true);
  });

  it.each<[string, (s: Chain) => void, RefusalKind, boolean]>([
    ['another cluster', s => (s.genesis = '4uhcVJyU9pJkvQyS88uRDiswHXSCkY3zQawwpjk2NsNY'), 'cluster', false],
    ['no account at the address', s => s.rows.set(BATTLE_ADDRESS, null), 'missing', false],
    ['an account of another program', s => s.rows.set(BATTLE_ADDRESS, {owner: TOKEN_PROGRAM, data: battleBytes(loneSurvivor())}), 'owner', false],
    ['a truncated account', s => s.rows.set(BATTLE_ADDRESS, {owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: battleBytes(loneSurvivor()).subarray(0, 100)}), 'size', false],
    ['another account type of the program', s => {
      const data = battleBytes(loneSurvivor());
      data[0] ^= 1;
      s.rows.set(BATTLE_ADDRESS, {owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data});
    }, 'discriminator', false],
    ['HTTP 429', s => (s.status = 429), 'rate-limit', true],
    ['HTTP 503', s => (s.status = 503), 'rpc', true],
    ['a JSON-RPC error', s => (s.error = {code: -32005, message: 'busy'}), 'rpc', true],
    ['a malformed result', s => (s.malformed = true), 'rpc', true],
    ['a network failure', s => (s.throws = true), 'rpc', true],
    ['a malformed Clock', s => s.rows.set(SYSVAR_CLOCK, {owner: SYSVAR_OWNER, data: new Uint8Array(39)}), 'rpc', true],
  ])('refuses %s', async (_, breakIt, kind, transient) => {
    const state = chain();
    breakIt(state);
    const error = await refusal(createDevnetReader({fetch: stub(state).fetch}).read(BATTLE_ADDRESS as never));
    expect(error.kind).toBe(kind);
    expect(error.transient).toBe(transient);
  });

  it('refuses an answer from a bank older than the last one', async () => {
    const state = chain();
    const reader = createDevnetReader({fetch: stub(state).fetch});
    await reader.read(BATTLE_ADDRESS as never);
    state.slot = 499;
    expect((await refusal(reader.read(BATTLE_ADDRESS as never))).kind).toBe('rpc');
  });

  it('times out a request that never answers', async () => {
    const hang: JsonFetch = (_url, init) => new Promise((_, reject) => init.signal.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError'))));
    const error = await refusal(createDevnetReader({fetch: hang, timeoutMs: 5}).read(BATTLE_ADDRESS as never));
    expect(error.kind).toBe('rpc');
    expect(error.message).toContain('timed out');
  });

  it.each<[string, (s: Chain) => void, string]>([
    ['missing', s => s.rows.set(VAULT, null), 'does not exist'],
    ['not a token account', s => s.rows.set(VAULT, {owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(165)}), 'not a classic SPL token account'],
    ['of another mint', s => s.rows.set(VAULT, {owner: TOKEN_PROGRAM, data: tokenAccountBytes(VAULT, BATTLE_ADDRESS, 1n)}), 'another mint'],
    ['controlled by someone else', s => s.rows.set(VAULT, {owner: TOKEN_PROGRAM, data: tokenAccountBytes(MINT, VAULT, 1n)}), 'not controlled by the battle'],
  ])('reports a vault that is %s, without refusing the battle', async (_, breakIt, problem) => {
    const state = chain();
    breakIt(state);
    const read = await createDevnetReader({fetch: stub(state).fetch}).read(BATTLE_ADDRESS as never);
    expect(read.vault).toEqual({problem: expect.stringContaining(problem)});
  });
});

describe('battle address', () => {
  it('comes from ?battle= and must be an account address', () => {
    expect(battleAddressFromQuery(`?battle=${BATTLE_ADDRESS}`)).toBe(BATTLE_ADDRESS);
    for (const search of ['', '?battle=', '?battle=not-an-address', '?battle=0OIl', `?b=${BATTLE_ADDRESS}`]) {
      expect(() => battleAddressFromQuery(search)).toThrow(ViewerRefusal);
    }
  });

  it('lists only battles the devnet report records', () => {
    const report = readFileSync(resolve(import.meta.dirname, '../../../reports/battle/devnet-runs.md'), 'utf8');
    const rows = report.split('\n').filter(line => /^\|\s*Battle account\s*\|/.test(line));
    const recorded = rows.flatMap(line => [...line.matchAll(/`([1-9A-HJ-NP-Za-km-z]{32,44})`/g)].map(m => m[1]!));
    // A subset, not equality: FP-065 adds a battle to its report first, and the page lists it in a later
    // FP-066 change; a battle the report does not record must never be listed.
    expect(recorded.length).toBeGreaterThanOrEqual(2);
    expect(DEVNET_BATTLES.length).toBeGreaterThanOrEqual(2);
    for (const b of DEVNET_BATTLES) expect(recorded).toContain(b.address);
    for (const b of DEVNET_BATTLES) expect(isAddress(b.address)).toBe(true);
  });
});
