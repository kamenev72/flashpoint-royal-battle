import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { address, blockhash, createNoopSigner, getBase58Decoder, getProgramDerivedAddress, type ReadonlyUint8Array } from '@solana/kit';
import { getMintEncoder, getTokenEncoder, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import * as g from '../src/generated/index.js';
import { buildUnsignedBuy, simulateBuyQuote, type SimulationResponse } from '../src/simulation.js';
import type { WireAccount } from '../src/accounts.js';
import { repoRoot } from '../tools/codegen.mjs';
import { bonusChainStep, encodeMarketBonus, encodePositionChain, type MarketBonus } from '../src/bonus.js';

const key = (n: number) => address(getBase58Decoder().decode(new Uint8Array(32).fill(n)));
const vectors = JSON.parse(readFileSync(repoRoot() + '/clients/ts/tests/fixtures/abi-vectors.json', 'utf8'));
const earlier = { outcome: 1, since: 20, shares: 77n, gross: 10n };

type Variant = { rule?: 0 | 1; first?: boolean; secondBuy?: boolean; firstMarketBuy?: boolean; postMarket?: (pre: MarketBonus, chain: Uint8Array) => Uint8Array; postPosition?: (chain: Uint8Array) => Uint8Array; preMarket?: Uint8Array };
/** A buy of 100 at unix 80 into a market whose open segment began at 50 with 100 open seconds before. */
async function fixture(variant: Variant = {}) {
  const program = key(1), buyer = key(2), mint = key(3), buyerToken = key(4), payer = key(5);
  const base = g.getMarketDecoder().decode(Buffer.from(vectors.vectors.find((v: any) => v.category === 'account' && v.name === 'Market').hex, 'hex'));
  const [market, marketBump] = await getProgramDerivedAddress({ programAddress: program, seeds: [new TextEncoder().encode('market'), base.marketId] });
  const [position, positionBump] = await g.findPositionPda({ market, buyer }, { programAddress: program });
  const [vault, vaultBump] = await g.findVaultPda({ market }, { programAddress: program });
  const [config, configBump] = await g.findConfigPda({ programAddress: program });
  const authority = (await getProgramDerivedAddress({ programAddress: program, seeds: [new TextEncoder().encode('__event_authority')] }))[0];
  const wire = (a: typeof program, owner: typeof program, data: ReadonlyUint8Array): WireAccount => ({ address: a, owner, data });
  // `earlier` is the market's one prior buy; with `secondBuy` it is this buyer's.
  const rule: MarketBonus = { rule: 1, finalState: 0, openSecs: 100, lastResumeTs: 50n, resolvedTs: 0n, buyChain: variant.firstMarketBuy ? new Uint8Array(32) : await bonusChainStep(new Uint8Array(32), earlier), scalars: { tau: 0n, k: 0n, lam: 0n } };
  const preReserved = variant.preMarket ?? (variant.rule === 0 ? new Uint8Array(128) : encodeMarketBonus(rule));
  const pm = { ...base, version: 1, bump: marketBump, vaultBump, k: 2, status: 0, epoch: 2, admissionDeadlineSlot: 0n, eventSeq: 2n, reserveR: 10n, feeLocked: 0n, totalGross: 10n, buyCount: variant.firstMarketBuy ? 0n : 1n, cashbackAccrued: 0n, referralAccrued: 0n, outcomes: Array.from({ length: 8 }, () => ({ r: 0n, s: 0n, p: 1n })), reserved: preReserved };
  const priorChain = variant.secondBuy ? await bonusChainStep(new Uint8Array(32), earlier) : new Uint8Array(32);
  const pp = { version: 1, bump: positionBump, market, authority: buyer, rentRefundTo: buyer, shares: variant.secondBuy ? [0n, 77n, ...Array<bigint>(6).fill(0n)] : Array<bigint>(8).fill(0n), grossPaid: variant.secondBuy ? 10n : 0n, cashbackAccrued: 0n, buyCount: variant.secondBuy ? 1 : 0, settled: false, reserved: variant.secondBuy ? encodePositionChain(priorChain) : new Uint8Array(64) };
  const tc = (owner: typeof program, amount: bigint) => ({ mint, owner, amount, delegate: null, state: 1, isNative: null, delegatedAmount: 0n, closeAuthority: null });
  const configBase = g.getConfigDecoder().decode(Buffer.from(vectors.vectors.find((v: any) => v.category === 'account' && v.name === 'Config').hex, 'hex'));
  const first = variant.first ?? false;
  const preState = { market: wire(market, program, g.getMarketEncoder().encode(pm)), position: first ? null : wire(position, program, g.getPositionEncoder().encode(pp)), buyerToken: wire(buyerToken, TOKEN_PROGRAM_ADDRESS, getTokenEncoder().encode(tc(buyer, 10000n))), vault: wire(vault, TOKEN_PROGRAM_ADDRESS, getTokenEncoder().encode(tc(market, 10n))), config: wire(config, program, g.getConfigEncoder().encode({ ...configBase, version: 1, bump: configBump, usdcMint: mint })), mint: wire(mint, TOKEN_PROGRAM_ADDRESS, getMintEncoder().encode({ mintAuthority: null, supply: 10010n, decimals: 6, isInitialized: true, freezeAuthority: null })), referralAccrual: null };
  const setup = first ? [g.getOpenPositionInstruction({ payer: createNoopSigner(payer), market, authority: buyer, position }, { programAddress: program })] : [];
  const build = buildUnsignedBuy({ buy: { config, market, position, buyer: createNoopSigner(buyer), buyerToken, vault, usdcMint: mint, eventAuthority: authority, program, outcome: 0, gross: 100n, minShares: 0n, expectedEpoch: 2, clientIntentId: new Uint8Array(16), referrer: null }, programAddress: program, setupInstructions: setup, version: 'legacy', blockhash: blockhash(key(7)), lastValidBlockHeight: 200n, feePayer: payer });
  const event = { envelope: { schemaVersion: 1, market, eventSeq: 3n, slot: 10n, unixTs: 80n }, authority: buyer, outcome: 0, gross: 100n, fee: 2n, net: 98n, shares: 1001n, cashback: 0n, referrer: null, referralAmount: 0n, epoch: 2, clientIntentId: new Uint8Array(16), postR: 108n, postS: 1001n, postP: 7n };
  // The program's record: since = 100 + (80 - 50) open seconds.
  const record = { outcome: 0, since: 130, shares: 1001n, gross: 100n };
  const marketChain = await bonusChainStep(rule.buyChain, record), positionChain = await bonusChainStep(priorChain, record);
  const postMarketReserved = variant.postMarket ? variant.postMarket(rule, marketChain) : variant.rule === 0 ? new Uint8Array(128) : encodeMarketBonus({ ...rule, buyChain: marketChain });
  const postPositionReserved = variant.postPosition ? variant.postPosition(positionChain) : variant.rule === 0 ? new Uint8Array(64) : encodePositionChain(positionChain);
  const returned = (owner: typeof program, data: ReadonlyUint8Array) => ({ owner, data: [Buffer.from(data).toString('base64'), 'base64'] as [string, string] });
  const response: SimulationResponse = { context: { slot: 10 }, value: { err: null, innerInstructions: [{ index: build.buyIndex, instructions: [{ programIdIndex: build.accountKeys.indexOf(program), accounts: [build.accountKeys.indexOf(authority)], data: getBase58Decoder().decode(g.getBoughtEventEncoder().encode(event)), stackHeight: 2 }] }], accounts: [
    returned(program, g.getMarketEncoder().encode({ ...pm, reserveR: 108n, feeLocked: 2n, totalGross: 110n, buyCount: variant.firstMarketBuy ? 1n : 2n, eventSeq: 3n, outcomes: pm.outcomes.map((o, i) => (i === 0 ? { r: 98n, s: 1001n, p: 7n } : o)), reserved: postMarketReserved })),
    returned(program, g.getPositionEncoder().encode({ ...pp, shares: pp.shares.map((v, i) => (i === 0 ? v + 1001n : v)), grossPaid: pp.grossPaid + 100n, buyCount: pp.buyCount + 1, reserved: postPositionReserved })),
    returned(TOKEN_PROGRAM_ADDRESS, getTokenEncoder().encode(tc(buyer, 9900n))), returned(TOKEN_PROGRAM_ADDRESS, getTokenEncoder().encode(tc(market, 110n))),
  ] } };
  return { context: { build, preState, minContextSlot: 9, genesis: 'synthetic-genesis', snapshotFingerprint: 'synthetic-verified-snapshot', toleranceBps: 200 }, response };
}
const quote = async (variant: Variant) => { const { context, response } = await fixture(variant); return simulateBuyQuote(context, async () => response); };

test('a_rule1_buy_simulation_advances_both_chains_exactly_as_the_program', async () => {
  for (const first of [false, true]) assert.equal((await quote({ first })).shares, 1001n);
  assert.equal((await quote({ secondBuy: true })).shares, 1001n);
  assert.equal((await quote({ firstMarketBuy: true })).shares, 1001n);
  assert.equal((await quote({ rule: 0 })).shares, 1001n);
});

test('a_rule1_buy_without_the_exact_record_is_not_a_quote', async () => {
  const cases: Record<string, Variant> = {
    'market chain not advanced': { postMarket: pre => encodeMarketBonus(pre) },
    'position chain not advanced': { postPosition: () => new Uint8Array(64) },
    'market rule bytes changed': { postMarket: (pre, chain) => encodeMarketBonus({ ...pre, buyChain: chain, openSecs: pre.openSecs + 1 }) },
    'market moved to rule 0': { postMarket: () => new Uint8Array(128) },
    'rule-0 market chained': { rule: 0, postMarket: (pre, chain) => encodeMarketBonus({ ...pre, buyChain: chain }) },
    'rule-0 position chained': { rule: 0, postPosition: chain => encodePositionChain(chain) },
  };
  for (const [name, variant] of Object.entries(cases)) await assert.rejects(() => quote(variant), /post-state mismatch/i, name);
  // A second buy chains onto the position's own chain, not a fresh one.
  const fresh = await bonusChainStep(new Uint8Array(32), { outcome: 0, since: 130, shares: 1001n, gross: 100n });
  await assert.rejects(() => quote({ secondBuy: true, postPosition: () => encodePositionChain(fresh) }), /post-state mismatch/i);
  const wrongSince = await bonusChainStep(await bonusChainStep(new Uint8Array(32), earlier), { outcome: 0, since: 129, shares: 1001n, gross: 100n });
  await assert.rejects(() => quote({ postMarket: pre => encodeMarketBonus({ ...pre, buyChain: wrongSince }) }), /post-state mismatch/i);
});

test('an_unknown_rule_or_broken_rule_layout_is_refused_before_simulation', async () => {
  for (const reserved of [Uint8Array.from({ length: 128 }, (_, i) => (i === 0 ? 2 : 0)), Uint8Array.from({ length: 128 }, (_, i) => (i === 0 ? 1 : i === 120 ? 1 : 0))]) {
    const { context, response } = await fixture({ preMarket: reserved });
    let calls = 0;
    await assert.rejects(() => simulateBuyQuote(context, async () => { calls++; return response; }), /Unsupported market/);
    assert.equal(calls, 0);
  }
});
