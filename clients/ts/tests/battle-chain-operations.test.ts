import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { getAddressDecoder, getCompiledTransactionMessageDecoder, type Address } from '@solana/kit';
import type { WireAccount } from '../src/accounts.js';
import { ASSOCIATED_TOKEN_PROGRAM_ADDRESS, findAssociatedTokenPda, getMintEncoder, getTokenEncoder, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import {
  ADD_TICKETS_DISCRIMINATOR, admitBattleChain, BATTLE_CU, findBattleProgramDataPda, findConfigPda, findVaultPda, FLASHPOINT_BATTLE_PROGRAM_ADDRESS, getAddTicketsInstructionDataDecoder,
  getBattleDecoder, getBattleEncoder, getCancelInstructionDataDecoder, getConfigEncoder, getInitConfigInstructionDataDecoder, getJoinInstructionDataDecoder,
  getSetConfigInstructionDataDecoder, JOIN_DISCRIMINATOR, prepareAddTickets, prepareCancel, prepareClaimPrize, prepareInitConfig, prepareJoin, prepareRefund,
  prepareSetConfig, prepareSubmitPick, prepareWithdrawFee, type BattleOperationContext,
} from '../src/battle/chain/index.js';
import { decodeBase64 } from '../src/index.js';
import { repoRoot } from '../tools/codegen.mjs';

const key = (n: number) => getAddressDecoder().decode(new Uint8Array(32).fill(n)) as Address;
const program = FLASHPOINT_BATTLE_PROGRAM_ADDRESS;
const COMPUTE_BUDGET = 'ComputeBudget111111111111111111111111111111';
const player = key(20), mint = key(4), genesis = key(90), battle = key(50);
const camel = (s: string) => s.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase());

async function context(): Promise<BattleOperationContext> {
  const [configAddress, bump] = await findConfigPda({ programAddress: program });
  const chain = await admitBattleChain(
    { programAddress: program, configAddress, mintAddress: mint, keeper: key(1), genesisHash: genesis },
    {
      genesisHash: genesis,
      config: { address: configAddress, owner: program, data: new Uint8Array(getConfigEncoder().encode({ admin: key(2), keeper: key(1), treasury: key(3), mint, bump })) },
      mint: { address: mint, owner: TOKEN_PROGRAM_ADDRESS, data: new Uint8Array(getMintEncoder().encode({ mintAuthority: null, supply: 1_000_000n, decimals: 6, isInitialized: true, freezeAuthority: null })) },
    });
  return { chain, payer: player, reviewFingerprint: 'ab'.repeat(32), blockhash: key(77), lastValidBlockHeight: 1000n, computeUnitPriceMicroLamports: 0n };
}
const token = (owner: Address, amount: bigint, tokenMint = mint) => ({
  address: key(30), owner: TOKEN_PROGRAM_ADDRESS,
  data: new Uint8Array(getTokenEncoder().encode({ mint: tokenMint, owner, amount, delegate: null, state: 1, isNative: null, delegatedAmount: 0n, closeAuthority: null })),
});
/** A Battle account from the golden vector with the fields a join reads set. */
async function battleAccount(patch: object = {}): Promise<WireAccount> {
  const vectors = JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8'));
  const { discriminator: _d, ...fields } = getBattleDecoder().decode(Uint8Array.from(Buffer.from(vectors.battle.hex, 'hex')));
  const [vault] = await findVaultPda({ battle }, { programAddress: program });
  const data = new Uint8Array(getBattleEncoder().encode({ ...fields, state: 1, mint, vault, entryAmount: 5_000_000n, players: 2, tickets: 2, ...patch }));
  return { address: battle, owner: program, data };
}
/** Programs of the compiled instructions, in order, and the compute-unit limit requested. */
function compiled(messageBase64: string) {
  const m = getCompiledTransactionMessageDecoder().decode(decodeBase64(messageBase64));
  if (m.version !== 'legacy') throw new Error('Battle packets are legacy messages');
  const programs = m.instructions.map(i => m.staticAccounts[i.programAddressIndex]);
  const limit = m.instructions.find(i => m.staticAccounts[i.programAddressIndex] === COMPUTE_BUDGET && i.data?.[0] === 2)!;
  const data = limit.data!;
  return { m, programs, limit: new DataView(data.buffer, data.byteOffset).getUint32(1, true) };
}

test('battle_cu_limits_equal_the_rust_profile', () => {
  const profile = JSON.parse(readFileSync(join(repoRoot(), 'reports/battle/cu_profile.json'), 'utf8'));
  const rust = Object.fromEntries(profile.rows.map((row: { shape: string; limit: number }) => [camel(row.shape.replace(/^battle_/, '')), row.limit]));
  assert.deepEqual({ ...BATTLE_CU }, rust);
});

test('battle_join_reads_the_battle_and_needs_an_existing_funded_token_account', async () => {
  const ctx = await context();
  const open = await battleAccount();
  await assert.rejects(prepareJoin(ctx, open, token(player, 4_999_999n)), /less than the price/);
  await assert.rejects(prepareJoin(ctx, open, token(key(21), 5_000_000n)), /Token identity/);
  await assert.rejects(prepareJoin(ctx, open, token(player, 5_000_000n, key(8))), /Token identity/);
  await assert.rejects(prepareJoin(ctx, await battleAccount({ state: 2 }), token(player, 5_000_000n)), /not taking entries/);
  await assert.rejects(prepareJoin(ctx, await battleAccount({ mint: key(8) }), token(player, 5_000_000n)), /another mint/);
  await assert.rejects(prepareJoin(ctx, await battleAccount({ vault: key(9) }), token(player, 5_000_000n)), /vault differs/);
  await assert.rejects(prepareJoin(ctx, { ...open, owner: TOKEN_PROGRAM_ADDRESS }, token(player, 5_000_000n)), /owner or identity/);
  await assert.rejects(prepareJoin(ctx, await battleAccount({ entryAmount: 5_000_001n }), token(player, 5_000_000n)), /less than the price/);
  const packet = await prepareJoin(ctx, open, token(player, 5_000_000n));
  const { programs, limit } = compiled(packet.messageBase64);
  assert.equal(programs.at(-1), program);
  assert.ok(!programs.includes(ASSOCIATED_TOKEN_PROGRAM_ADDRESS), 'join does not create the token account');
  assert.equal(limit, BATTLE_CU.join);
  assert.equal(packet.programAddress, program);
  assert.deepEqual(packet.requiredSigners, [player]);
});

/** The tickets argument of the packet's Battle instruction, which must be `join` or `add_tickets`
 * (by discriminator, with that instruction's account count). */
function ticketsArg(messageBase64: string, kind: 'join' | 'addTickets'): number {
  const { m } = compiled(messageBase64);
  const ix = m.instructions.find(i => m.staticAccounts[i.programAddressIndex] === program)!;
  const decoded = (kind === 'join' ? getJoinInstructionDataDecoder() : getAddTicketsInstructionDataDecoder()).decode(ix.data!);
  assert.deepEqual(Array.from(decoded.discriminator), Array.from(kind === 'join' ? JOIN_DISCRIMINATOR : ADD_TICKETS_DISCRIMINATOR), kind);
  assert.equal(ix.accountIndices!.length, kind === 'join' ? 8 : 7, kind);
  return decoded.tickets;
}

test('battle_join_and_top_up_price_every_ticket', async () => {
  const ctx = await context();
  const open = await battleAccount({ tickets: 10 });
  assert.equal(ticketsArg((await prepareJoin(ctx, open, token(player, 5_000_000n))).messageBase64, 'join'), 1, 'one ticket by default');
  assert.equal(ticketsArg((await prepareJoin(ctx, open, token(player, 15_000_000n), 3)).messageBase64, 'join'), 3);
  await assert.rejects(prepareJoin(ctx, open, token(player, 14_999_999n), 3), /less than the price of the tickets/);
  for (const bad of [0, -1, 1.5, 2 ** 32, Number.NaN]) {
    await assert.rejects(prepareJoin(ctx, open, token(player, 15_000_000n), bad), /integer from 1/);
    await assert.rejects(prepareAddTickets(ctx, open, token(player, 15_000_000n), bad), /integer from 1/);
  }
  // All tickets of the battle and their price must fit, and a join needs a free player place,
  // as the program checks; a top-up adds no player.
  await assert.rejects(prepareJoin(ctx, await battleAccount({ tickets: 0xffff_fffe }), token(player, 10_000_000n), 2), /battle is full/);
  const crowded = await battleAccount({ players: 100_000, tickets: 100_000 });
  await assert.rejects(prepareJoin(ctx, crowded, token(player, 5_000_000n)), /join refused: the battle is full/);
  await prepareJoin(ctx, await battleAccount({ players: 99_999, tickets: 99_999 }), token(player, 5_000_000n));
  await prepareAddTickets(ctx, crowded, token(player, 5_000_000n), 1);
  await assert.rejects(prepareAddTickets(ctx, await battleAccount({ tickets: 3, entryAmount: 2n ** 62n }), token(player, 2n ** 63n), 1), /battle is full/);
  const topUp = await prepareAddTickets(ctx, open, token(player, 10_000_000n), 2);
  assert.equal(ticketsArg(topUp.messageBase64, 'addTickets'), 2);
  const { programs, limit } = compiled(topUp.messageBase64);
  assert.equal(programs.at(-1), program);
  assert.equal(limit, BATTLE_CU.addTickets);
  assert.deepEqual(topUp.requiredSigners, [player]);
  await assert.rejects(prepareAddTickets(ctx, await battleAccount({ state: 2 }), token(player, 5_000_000n), 1), /top-up refused: the battle is not taking entries/);
  await assert.rejects(prepareAddTickets(ctx, open, token(player, 9_999_999n), 2), /less than the price/);
});

test('battle_pick_uses_its_measured_limit', async () => {
  const ctx = await context();
  const { programs, limit } = compiled((await prepareSubmitPick(ctx, battle, 0, 1)).messageBase64);
  assert.equal(programs.at(-1), program);
  assert.equal(limit, BATTLE_CU.submitPick);
});

test('battle_claim_and_refund_prepend_an_idempotent_ata_create', async () => {
  const ctx = await context();
  const [ata] = await findAssociatedTokenPda({ owner: player, mint, tokenProgram: TOKEN_PROGRAM_ADDRESS });
  for (const [prepare, shape] of [[prepareClaimPrize, 'claimPrize'], [prepareRefund, 'refund']] as const) {
    const { m, programs, limit } = compiled((await prepare(ctx, battle)).messageBase64);
    const withoutBudget = programs.filter(p => p !== COMPUTE_BUDGET);
    assert.deepEqual(withoutBudget, [ASSOCIATED_TOKEN_PROGRAM_ADDRESS, program], shape);
    const create = m.instructions.find(i => m.staticAccounts[i.programAddressIndex] === ASSOCIATED_TOKEN_PROGRAM_ADDRESS)!;
    assert.deepEqual([...create.data!], [1], 'CreateIdempotent');
    const pay = m.instructions.find(i => m.staticAccounts[i.programAddressIndex] === program)!;
    assert.equal(m.staticAccounts[pay.accountIndices![3]!], ata, 'payout goes to the player ATA');
    assert.equal(limit, BATTLE_CU.createAtaIdempotent + BATTLE_CU[shape]);
  }
});

test('battle_admin_calls_and_cancel_have_their_accounts_signers_and_limits', async () => {
  // The admitted Config: admin key(2), keeper key(1), treasury key(3). Admin calls are paid and
  // signed by the admin; the second signer of init_config is the upgrade authority, of a
  // hand-over set_config the new admin.
  const base = await context();
  const as = (payer: Address) => ({ ...base, payer });
  const admin = key(2), keeper = key(1), ua = key(40), next = key(41);
  const [configAddress] = await findConfigPda({ programAddress: program });
  const [programData] = await findBattleProgramDataPda();
  const accountsOf = (messageBase64: string) => {
    const { m, limit } = compiled(messageBase64);
    const ix = m.instructions.find(i => m.staticAccounts[i.programAddressIndex] === program)!;
    return { limit, accounts: ix.accountIndices!.map(i => m.staticAccounts[i]), data: Uint8Array.from(ix.data!), signers: m.staticAccounts.slice(0, m.header.numSignerAccounts) };
  };
  // init_config: (config, payer, upgrade authority, program data, mint, treasury, system).
  const init = await prepareInitConfig(as(admin), { upgradeAuthority: ua, programData });
  const i = accountsOf(init.messageBase64);
  assert.deepEqual(i.accounts, [configAddress, admin, ua, programData, mint, key(3), '11111111111111111111111111111111']);
  assert.deepEqual([i.signers, init.requiredSigners, i.limit], [[admin, ua], [admin, ua], BATTLE_CU.initConfig]);
  const { discriminator: _i, ...initArgs } = getInitConfigInstructionDataDecoder().decode(i.data);
  assert.deepEqual(initArgs, { admin, keeper });
  await assert.rejects(prepareInitConfig(as(key(9)), { upgradeAuthority: ua, programData }), /payer is not the Config admin/);
  await assert.rejects(prepareInitConfig(as(admin), { upgradeAuthority: admin, programData }), /upgrade authority is the admin/);
  await assert.rejects(prepareInitConfig(as(admin), { upgradeAuthority: keeper, programData }), /keeper is the upgrade authority/);
  await assert.rejects(prepareInitConfig(as(admin), { upgradeAuthority: ua, programData: key(42) }), /another program data/);
  // set_config: (config, admin, new admin, treasury); an unchanged admin signs once.
  const same = accountsOf((await prepareSetConfig(as(admin), { admin, keeper: key(43), treasury: key(44) })).messageBase64);
  assert.deepEqual([same.accounts, same.signers, same.limit], [[configAddress, admin, admin, key(44)], [admin], BATTLE_CU.setConfig]);
  const hand = await prepareSetConfig(as(admin), { admin: next, keeper: key(43), treasury: key(44) });
  const h = accountsOf(hand.messageBase64);
  assert.deepEqual([h.accounts, h.signers, hand.requiredSigners], [[configAddress, admin, next, key(44)], [admin, next], [admin, next]]);
  const { discriminator: _s, ...setArgs } = getSetConfigInstructionDataDecoder().decode(h.data);
  assert.deepEqual(setArgs, { admin: next, keeper: key(43) });
  await assert.rejects(prepareSetConfig(as(keeper), { admin: next, keeper, treasury: key(44) }), /payer is not the Config admin/);
  // withdraw_fee: (config, admin, battle, vault, mint, treasury, token program); the vault is the battle's.
  const [vault] = await findVaultPda({ battle }, { programAddress: program });
  const wf = accountsOf((await prepareWithdrawFee(as(admin), battle, vault)).messageBase64);
  assert.deepEqual([wf.accounts, wf.signers, wf.limit], [[configAddress, admin, battle, vault, mint, key(3), TOKEN_PROGRAM_ADDRESS], [admin], BATTLE_CU.withdrawFee]);
  await assert.rejects(prepareWithdrawFee(as(keeper), battle, vault), /payer is not the Config admin/);
  await assert.rejects(prepareWithdrawFee(as(admin), battle, key(45)), /not the battle vault/);
  // cancel: (config, signer, battle); the keeper with a match reason, anyone else on the timeout.
  const kc = accountsOf((await prepareCancel(as(keeper), battle, 1)).messageBase64);
  assert.deepEqual([kc.accounts, kc.signers, kc.limit, getCancelInstructionDataDecoder().decode(kc.data).reason], [[configAddress, keeper, battle], [keeper], BATTLE_CU.cancel, 1]);
  assert.equal(getCancelInstructionDataDecoder().decode(accountsOf((await prepareCancel(as(player), battle, 4)).messageBase64).data).reason, 4);
  await assert.rejects(prepareCancel(as(player), battle, 1), /not the Config keeper/);
  await assert.rejects(prepareCancel(as(keeper), battle, 4), /keeper cancels with a match reason/);
  await assert.rejects(prepareCancel(as(keeper), battle, 3 as never), /reason is 1, 2 or 4/);
});
