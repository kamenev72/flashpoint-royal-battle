import {webcrypto} from 'node:crypto';
import {afterEach, expect, it, vi} from 'vitest';
import {cleanup, render, screen} from '@testing-library/react';
import {BattleApp, battleMode, modelSeed} from '../src/battle/battle-app';
import {MODEL_DEFAULTS} from '../src/battle/source/model-source';
import {DEVNET_GENESIS_HASH} from '@flashpoint/client';
import {FLASHPOINT_BATTLE_PROGRAM_ADDRESS} from '@flashpoint/client/battle/generated';
import {DEVNET_BATTLES} from '../src/battle/source/devnet-battles';
import {SYSVAR_CLOCK, SYSVAR_OWNER, TOKEN_PROGRAM} from '../src/battle/source/devnet-read';
import {BATTLE_ADDRESS, MINT, VAULT, battleBytes, loneSurvivor, tokenAccountBytes, clockBytes} from './battle-viewer-fixtures';

const b64 = (bytes: Uint8Array) => Buffer.from(bytes).toString('base64');
const ROWS: Readonly<Record<string, Readonly<{owner: string; data: Uint8Array}>>> = {
  [BATTLE_ADDRESS]: {owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: battleBytes(loneSurvivor())},
  [VAULT]: {owner: TOKEN_PROGRAM, data: tokenAccountBytes(MINT, BATTLE_ADDRESS, 3_000_000n)},
  [SYSVAR_CLOCK]: {owner: SYSVAR_OWNER, data: clockBytes(600n, 1_764_500_000n)},
};
function accounts(keys: readonly string[]) {
  return {context: {slot: 600}, value: keys.map(k => (ROWS[k] ? {owner: ROWS[k]!.owner, data: [b64(ROWS[k]!.data), 'base64'], executable: false, lamports: 1, rentEpoch: 0, space: ROWS[k]!.data.length} : null))};
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it('the URL picks the mode; only ?model runs the MODEL source', () => {
  expect([battleMode(''), battleMode('?model'), battleMode('?seed=4&model'), battleMode('?modelx'), battleMode('?battle=x'), battleMode('?model&battle=x')]).toEqual(['index', 'model', 'model', 'index', 'devnet', 'model']);
  expect([modelSeed('?model'), modelSeed('?model&seed=7'), modelSeed('?seed=-1'), modelSeed('?seed=1e3')]).toEqual([MODEL_DEFAULTS.seed, 7, MODEL_DEFAULTS.seed, MODEL_DEFAULTS.seed]);
});

it('without ?model or ?battle the page lists the devnet battles and links the MODEL preview', () => {
  render(<BattleApp search=""/>);
  expect(screen.getByRole('heading', {level: 1}).textContent).toBe('Flashpoint Battle');
  expect(screen.getByRole('heading', {level: 2, name: 'Battles on Solana devnet'})).toBeTruthy();
  expect(screen.getByText('Solana devnet · read only · no wallet · test tokens, not real money')).toBeTruthy();
  for (const b of DEVNET_BATTLES) expect(screen.getByRole('link', {name: b.title}).getAttribute('href')).toBe(`?battle=${b.address}`);
  expect(screen.getByRole('link', {name: 'Open the MODEL preview'}).getAttribute('href')).toBe('?model');
  expect(screen.queryByText(/MODEL · not on chain/)).toBeNull();
  expect(document.body.textContent).not.toMatch(/FP-\d+/);
});

it('a ?battle= value that is not an address is refused before any request', () => {
  const fetch = vi.fn();
  vi.stubGlobal('fetch', fetch);
  render(<BattleApp search="?battle=not-an-address"/>);
  expect(screen.getByRole('alert').textContent).toContain('That is not a Solana account address.');
  expect(fetch).not.toHaveBeenCalled();
});

it('?battle= reads the battle from devnet as a spectator and checks it', async () => {
  vi.stubGlobal('crypto', webcrypto);
  const calls: string[] = [];
  vi.stubGlobal('fetch', async (url: string, init: {body: string}) => {
    const request = JSON.parse(init.body) as {id: number; method: string; params: unknown[]};
    calls.push(`${url} ${request.method}`);
    const result = request.method === 'getGenesisHash' ? DEVNET_GENESIS_HASH : accounts(request.params[0] as string[]);
    return {ok: true, status: 200, json: async () => ({jsonrpc: '2.0', id: request.id, result})};
  });
  render(<BattleApp search={`?battle=${BATTLE_ADDRESS}`}/>);
  expect(await screen.findByRole('heading', {level: 2, name: 'Full time: prizes are fixed'})).toBeTruthy();
  expect(screen.queryByRole('button', {name: /join|claim|pick|lock in/i})).toBeNull();
  const checks = screen.getAllByRole('listitem').filter(li => li.hasAttribute('data-check'));
  expect(checks.map(li => li.getAttribute('data-status'))).not.toContain('fail');
  expect(checks.map(li => li.getAttribute('data-check'))).toContain('vault');
  expect(new Set(calls)).toEqual(new Set(['https://api.devnet.solana.com getGenesisHash', 'https://api.devnet.solana.com getMultipleAccounts']));
});

it('?model&table carries the MODEL label and reaches the lobby of the scripted match', async () => {
  vi.stubGlobal('crypto', webcrypto);
  render(<BattleApp search="?model&table"/>);
  expect(screen.getByText('MODEL · not on chain · scripted match · simulated players')).toBeTruthy();
  expect(screen.getByText('MODEL', {selector: '.ui-badge *, .ui-badge'})).toBeTruthy();
  expect(await screen.findByRole('heading', {level: 2, name: 'Join the battle'})).toBeTruthy();
  expect(screen.getByText('Joining closes in')).toBeTruthy();
  expect(screen.getByText(/^\d+ \/ \d+$/)).toBeTruthy();
});
