// FP-066 step 4: the devnet viewer end to end against the production build
// (playwright.battle.config.ts, vite preview on 127.0.0.1). Solana devnet is a stub: page.route
// answers every JSON-RPC call to https://api.devnet.solana.com from fixture accounts built with the
// generated encoder (tests/battle-viewer-fixtures.ts), and any other request off 127.0.0.1 is aborted
// and fails the test. No request leaves the machine.
import {Buffer} from 'node:buffer';
import {expect, test, type Page, type Route} from '@playwright/test';
import {DEVNET_GENESIS_HASH} from '@flashpoint/client';
import {FLASHPOINT_BATTLE_PROGRAM_ADDRESS, type Battle} from '@flashpoint/client/battle/generated';
import {SYSVAR_CLOCK, SYSVAR_OWNER, TOKEN_PROGRAM} from '../src/battle/source/devnet-read';
import {DEVNET_BATTLES} from '../src/battle/source/devnet-battles';
import {BATTLE_ADDRESS, MINT, VAULT, battleBytes, clockBytes, liveOpenRound, loneSurvivor, tokenAccountBytes} from '../tests/battle-viewer-fixtures';

const RPC = 'https://api.devnet.solana.com/';
/** The public RPC answers any origin; the stub does the same so the browser's CORS check passes. */
const CORS = {'access-control-allow-origin': '*'};
type Rows = Record<string, Readonly<{owner: string; data: Uint8Array}> | null>;
type Stub = {rows: Rows; slot: number; status: number; calls: string[]};

function stubChain(battle: Battle, unix: bigint): Stub {
  return {
    rows: {
      [BATTLE_ADDRESS]: {owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: battleBytes(battle)},
      [VAULT]: {owner: TOKEN_PROGRAM, data: tokenAccountBytes(MINT, BATTLE_ADDRESS, 3_000_000n)},
      [SYSVAR_CLOCK]: {owner: SYSVAR_OWNER, data: clockBytes(700n, unix)},
    },
    slot: 700, status: 200, calls: [],
  };
}

/** Route the devnet RPC to `stub` and abort everything else that is not on 127.0.0.1. */
async function serve(page: Page, stub: Stub | null): Promise<string[]> {
  const errors: string[] = [];
  page.on('console', message => {
    if (message.type() === 'error' && !/Failed to load resource/.test(message.text())) errors.push(message.text());
  });
  page.on('pageerror', error => errors.push(error.message));
  await page.route(url => url.hostname !== '127.0.0.1', async (route: Route) => {
    const url = route.request().url();
    if (url !== RPC || stub === null) {
      errors.push(`non-local request ${url}`);
      return route.abort();
    }
    const request = JSON.parse(route.request().postData() ?? '{}') as {id: number; method: string; params: unknown[]};
    stub.calls.push(request.method);
    if (stub.status !== 200) return route.fulfill({status: stub.status, body: 'unavailable', headers: CORS});
    const keys = (request.params[0] ?? []) as string[];
    const result = request.method === 'getGenesisHash' ? DEVNET_GENESIS_HASH : request.method === 'getMultipleAccounts'
      ? {context: {slot: stub.slot}, value: keys.map(k => {
        const row = stub.rows[k] ?? null;
        return row && {owner: row.owner, data: [Buffer.from(row.data).toString('base64'), 'base64'], executable: false, lamports: 1, rentEpoch: 0, space: row.data.length};
      })}
      : null;
    if (result === null) {
      errors.push(`unexpected RPC method ${request.method}`);
      return route.fulfill({json: {jsonrpc: '2.0', id: request.id, error: {code: -32601, message: 'not stubbed'}}, headers: CORS});
    }
    return route.fulfill({json: {jsonrpc: '2.0', id: request.id, result}, headers: CORS});
  });
  return errors;
}

test('the page without a battle lists the devnet battles and links the MODEL preview', async ({page}) => {
  const errors = await serve(page, null);
  await page.goto('/battle/');
  await expect(page.getByRole('heading', {level: 2, name: 'Battles on Solana devnet'})).toBeVisible();
  await expect(page.getByText('Solana devnet · read only · no wallet · test tokens, not real money')).toBeVisible();
  for (const b of DEVNET_BATTLES) await expect(page.getByRole('link', {name: b.title})).toHaveAttribute('href', `?battle=${b.address}`);
  await page.getByRole('link', {name: 'Open the MODEL preview'}).click();
  await expect(page.getByText('SIMULATION', {exact: true})).toBeVisible();
  await expect(page.getByRole('button', {name: /Play/})).toBeVisible();
  expect(errors).toEqual([]);
});

test('a finished battle reads from devnet, shows its result and passes every check', async ({page}) => {
  const stub = stubChain(loneSurvivor(), 1_764_500_000n);
  const errors = await serve(page, stub);
  await page.goto(`/battle/?battle=${BATTLE_ADDRESS}`);
  await expect(page.getByRole('heading', {level: 2, name: 'Full time: prizes are fixed'})).toBeVisible();
  const checks = page.locator('[data-check]');
  await expect(checks).toHaveCount(8);
  expect(await checks.evaluateAll(items => items.map(i => `${i.getAttribute('data-check')}:${i.getAttribute('data-status')}`))).toEqual([
    'entries:pass', 'fees:pass', 'payout:pass', 'refunds:na', 'vault:pass', 'crowd:pass', 'rounds:pass', 'order:pass',
  ]);
  await expect(page.getByRole('link', {name: BATTLE_ADDRESS})).toHaveAttribute('href', `https://explorer.solana.com/address/${BATTLE_ADDRESS}?cluster=devnet`);
  await expect(page.getByRole('button', {name: /join|claim|refund|lock in|finalize/i})).toHaveCount(0);
  expect(stub.calls.slice(0, 3)).toEqual(['getGenesisHash', 'getMultipleAccounts', 'getMultipleAccounts']);
  expect(stub.calls.every(m => m === 'getGenesisHash' || m === 'getMultipleAccounts')).toBe(true);
  expect(errors).toEqual([]);
});

test('a live battle shows its open round to a spectator, without a pick button', async ({page}) => {
  const errors = await serve(page, stubChain(liveOpenRound(), 1_110n));
  await page.goto(`/battle/?battle=${BATTLE_ADDRESS}`);
  await expect(page.getByRole('heading', {level: 2, name: 'Flash round open: watching'})).toBeVisible();
  await expect(page.getByRole('button', {name: /lock in/i})).toHaveCount(0);
  await expect(page.locator('[data-check]')).toHaveCount(8);
  expect(await page.locator('[data-check][data-status=fail]').count()).toBe(0);
  expect(errors).toEqual([]);
});

test('an account that is not a Battle is refused in plain words and not polled again', async ({page}) => {
  const stub = stubChain(loneSurvivor(), 1_764_500_000n);
  stub.rows[BATTLE_ADDRESS] = {owner: TOKEN_PROGRAM, data: new Uint8Array(165)};
  const errors = await serve(page, stub);
  await page.goto(`/battle/?battle=${BATTLE_ADDRESS}`);
  await expect(page.getByRole('alert')).toContainText('Not available: the account is not owned by the Battle program.');
  const calls = stub.calls.length;
  // Longer than the first retry pause (2 s): a transient refusal would have read again by now.
  await page.waitForTimeout(2_500);
  expect(stub.calls.length).toBe(calls);
  expect(errors).toEqual([]);
});

test('a devnet RPC that does not answer is said so, and the page keeps trying', async ({page}) => {
  const stub = stubChain(loneSurvivor(), 1_764_500_000n);
  stub.status = 503;
  const errors = await serve(page, stub);
  await page.goto(`/battle/?battle=${BATTLE_ADDRESS}`);
  await expect(page.getByRole('alert')).toContainText('Solana devnet did not answer');
  stub.status = 200;
  await expect(page.getByRole('heading', {level: 2, name: 'Full time: prizes are fixed'})).toBeVisible({timeout: 10_000});
  expect(errors).toEqual([]);
});

test('a ?battle= value that is not an address is refused before any request', async ({page}) => {
  const stub = stubChain(loneSurvivor(), 1_764_500_000n);
  const errors = await serve(page, stub);
  await page.goto('/battle/?battle=not-an-address');
  await expect(page.getByRole('alert')).toContainText('That is not a Solana account address.');
  expect(stub.calls).toEqual([]);
  expect(errors).toEqual([]);
});

test('the viewer fits a 320 px phone without horizontal scroll', async ({page}) => {
  await serve(page, stubChain(loneSurvivor(), 1_764_500_000n));
  await page.setViewportSize({width: 320, height: 640});
  for (const path of ['/battle/', `/battle/?battle=${BATTLE_ADDRESS}`]) {
    await page.goto(path);
    await expect(page.getByRole('heading', {level: 2})).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), path).toBe(true);
  }
});
