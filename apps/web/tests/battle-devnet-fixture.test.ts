// The devnet accounts site/tests/verify-battle.mjs serves from its stub RPC (FP-066 step 6), kept as a
// golden JSON so the publication check needs no TypeScript: a finished battle (the loneSurvivor story
// of battle-viewer-fixtures.ts), its vault and the Clock, as getMultipleAccounts rows. A change to the
// fixtures or the generated encoder fails here; regenerate with FP066_WRITE_DEVNET_FIXTURE=1.
import {readFileSync, writeFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {FLASHPOINT_BATTLE_PROGRAM_ADDRESS} from '@flashpoint/client/battle/generated';
import {expect, it} from 'vitest';
import {SYSVAR_CLOCK, SYSVAR_OWNER, TOKEN_PROGRAM} from '../src/battle/source/devnet-read';
import {BATTLE_ADDRESS, MINT, VAULT, battleBytes, clockBytes, loneSurvivor, tokenAccountBytes} from './battle-viewer-fixtures';

const FILE = resolve(import.meta.dirname, '../e2e/fixtures/battle-devnet-accounts.json');
const b64 = (bytes: Uint8Array) => Buffer.from(bytes).toString('base64');

function fixture(): string {
  const rows = {
    [BATTLE_ADDRESS]: {owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: b64(battleBytes(loneSurvivor()))},
    [VAULT]: {owner: TOKEN_PROGRAM, data: b64(tokenAccountBytes(MINT, BATTLE_ADDRESS, 3_000_000n))},
    [SYSVAR_CLOCK]: {owner: SYSVAR_OWNER, data: b64(clockBytes(700n, 1_764_500_000n))},
  };
  return JSON.stringify({schema: 'fp066-devnet-accounts-v1', battle: BATTLE_ADDRESS, slot: 700, rows}, null, 2) + '\n';
}

it('the golden devnet accounts equal the viewer fixtures', () => {
  if (process.env.FP066_WRITE_DEVNET_FIXTURE === '1') writeFileSync(FILE, fixture());
  expect(readFileSync(FILE, 'utf8')).toBe(fixture());
});
