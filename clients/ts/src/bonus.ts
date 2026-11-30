/**
 * FP-064 rule 1, the late-buyer bonus: a market's rule fields, buy records and
 * their SHA-256 chain, claims and the claim plan. Mirrors
 * programs/market/src/bonus.rs and late_bonus.rs in exact BigInt arithmetic and
 * refuses what the program refuses, before anything is signed.
 */
import { address, getProgramDerivedAddress, type Address, type Instruction, type ReadonlyUint8Array, type TransactionSigner } from '@solana/kit';
import {
  findClaimCursorPda, findPositionPda, getBonusFallbackInstruction, getBuyRecordEncoder, getCloseClaimCursorInstruction, getFeedClaimCursorInstruction,
  getSettleBonusInstruction, getSettleBonusValveInstruction, getSettlePositionInstruction, FLASHPOINT_MARKET_PROGRAM_ADDRESS,
  type BuyRecord, type ClaimCursor, type Market, type Position,
} from './generated/index.js';
import { WalletBonusRecordsSchema } from './generated/api/index.js';
// Both modules import accounts.ts, which imports this one: only hoisted functions may cross that cycle at load time.
import { resolveApiEndpoint } from './read-api.js';
import { parseBoundedWireJson } from '../examples/direct.js';

export const RULE_STATUS_QUO = 0;
export const RULE_LATE_BONUS = 1;
export const BONUS_FINAL_OPEN = 0;
export const BONUS_FINAL_PASS = 1;
export const BONUS_FINAL_FALLBACK = 2;
/** Q64 one: the largest tax rate, floor fraction and water level. */
export const BONUS_ONE = 1n << 64n;
export const BONUS_HOLD_SECS = 195;
export const BONUS_FALLBACK_SECS = 604_800n;
export const BONUS_VALVE_SECS = 2_592_000n;
export const BONUS_RECORD_LEN = 29;
/** Records per claim transaction, as measured in cu_profile (`settle_bonus_21`). */
export const BONUS_CLAIM_RECORDS = 21;

const RESOLVED = 2, VOID = 3;
const U32_MAX = 0xffff_ffffn, U64_MAX = (1n << 64n) - 1n, U128_MAX = (1n << 128n) - 1n;
const I64_MIN = -(1n << 63n), I64_MAX = (1n << 63n) - 1n, I128_MIN = -(1n << 127n), I128_MAX = (1n << 127n) - 1n;

function fail(reason: string): never { throw new Error('Rule-1 refused: ' + reason); }
const equalBytes = (a: ReadonlyUint8Array, b: ReadonlyUint8Array) => a.length === b.length && a.every((v, i) => v === b[i]);

export type BonusScalars = Readonly<{ tau: bigint; k: bigint; lam: bigint }>;
/** The rule fields of a Market's reserved bytes; all zero is rule 0, the status quo. */
export type MarketBonus = Readonly<{
  rule: number; finalState: number; openSecs: number; lastResumeTs: bigint; resolvedTs: bigint;
  buyChain: Uint8Array; scalars: BonusScalars;
}>;
/** What a resolved rule-1 market freezes for its claims. */
export type BonusFrozen = Readonly<{ winningOutcome: number; rFinal: bigint; sWinner: bigint; answerSince: number }>;

function readLe(bytes: ReadonlyUint8Array, at: number, length: number): bigint {
  let value = 0n;
  for (let i = length - 1; i >= 0; i--) value = (value << 8n) | BigInt(bytes[at + i]!);
  return value;
}
function writeLe(out: Uint8Array, at: number, length: number, value: bigint): void {
  for (let i = 0; i < length; i++) { out[at + i] = Number(value & 0xffn); value >>= 8n; }
}
const signed64 = (value: bigint) => (value >= 1n << 63n ? value - (1n << 64n) : value);

/** `MarketBonus::decode`: rule 0 is all zero; rule 1 keeps its tail zero, a known
 * final state, scalars in range and zero scalars unless a pass set them. */
export function decodeMarketBonus(reserved: ReadonlyUint8Array): MarketBonus {
  if (reserved.length !== 128) fail('market layout');
  const value: MarketBonus = {
    rule: reserved[0]!, finalState: reserved[1]!, openSecs: Number(readLe(reserved, 2, 4)),
    lastResumeTs: signed64(readLe(reserved, 6, 8)), resolvedTs: signed64(readLe(reserved, 14, 8)),
    buyChain: Uint8Array.from(reserved.slice(22, 54)),
    scalars: { tau: readLe(reserved, 54, 16), k: readLe(reserved, 70, 16), lam: readLe(reserved, 86, 16) },
  };
  const { tau, k, lam } = value.scalars, zero = tau === 0n && k === 0n && lam === 0n;
  const valid = value.rule === RULE_STATUS_QUO ? reserved.every(byte => byte === 0)
    : value.rule === RULE_LATE_BONUS && reserved.slice(102).every(byte => byte === 0) && tau <= BONUS_ONE && k <= BONUS_ONE && lam <= BONUS_ONE
      && (value.finalState === BONUS_FINAL_PASS || ((value.finalState === BONUS_FINAL_OPEN || value.finalState === BONUS_FINAL_FALLBACK) && zero));
  if (!valid) fail('market layout');
  return value;
}

export function encodeMarketBonus(value: MarketBonus): Uint8Array {
  const { tau, k, lam } = value.scalars;
  if (!Number.isInteger(value.rule) || value.rule < 0 || value.rule > 255 || !Number.isInteger(value.finalState) || value.finalState < 0 || value.finalState > 255
    || !Number.isInteger(value.openSecs) || value.openSecs < 0 || BigInt(value.openSecs) > U32_MAX || value.buyChain.length !== 32
    || [value.lastResumeTs, value.resolvedTs].some(v => v < I64_MIN || v > I64_MAX) || [tau, k, lam].some(v => v < 0n || v > U128_MAX)) fail('market layout');
  const out = new Uint8Array(128);
  out[0] = value.rule; out[1] = value.finalState; writeLe(out, 2, 4, BigInt(value.openSecs));
  writeLe(out, 6, 8, BigInt.asUintN(64, value.lastResumeTs)); writeLe(out, 14, 8, BigInt.asUintN(64, value.resolvedTs));
  out.set(value.buyChain, 22); writeLe(out, 54, 16, tau); writeLe(out, 70, 16, k); writeLe(out, 86, 16, lam);
  return out;
}

/** A position's buy chain; the rest of its reserved bytes stays zero. */
export function decodePositionChain(reserved: ReadonlyUint8Array): Uint8Array {
  if (reserved.length !== 64 || reserved.slice(32).some(byte => byte !== 0)) fail('position layout');
  return Uint8Array.from(reserved.slice(0, 32));
}

export function encodePositionChain(chain: ReadonlyUint8Array): Uint8Array {
  if (chain.length !== 32) fail('position layout');
  const out = new Uint8Array(64); out.set(chain); return out;
}

/** `market_reserved_valid`: a valid layout whose rule-1 chain is empty exactly when there are no buys. */
export function marketBonus(market: Market): MarketBonus {
  const value = decodeMarketBonus(market.reserved);
  if (value.rule === RULE_LATE_BONUS && value.buyChain.every(byte => byte === 0) !== (market.buyCount === 0n)) fail('market layout');
  return value;
}

/** `position_reserved_valid`: the position's chain under its market's rule. */
export function positionChain(rule: number, position: Position): Uint8Array {
  if (rule === RULE_STATUS_QUO) {
    if (position.reserved.some(byte => byte !== 0)) fail('position layout');
    return new Uint8Array(32);
  }
  if (rule !== RULE_LATE_BONUS) fail('market rule');
  const chain = decodePositionChain(position.reserved);
  if (chain.every(byte => byte === 0) !== (position.buyCount === 0)) fail('position layout');
  return chain;
}

/** The 29 record bytes a buy appends to both chains (its Borsh encoding). */
export function buyRecordBytes(record: BuyRecord): Uint8Array {
  if (!Number.isInteger(record.outcome) || record.outcome < 0 || record.outcome > 255 || !Number.isInteger(record.since) || record.since < 0
    || BigInt(record.since) > U32_MAX || record.shares < 0n || record.shares > U128_MAX || record.gross < 0n || record.gross > U64_MAX) fail('record');
  const bytes = Uint8Array.from(getBuyRecordEncoder().encode(record));
  if (bytes.length !== BONUS_RECORD_LEN) fail('record');
  return bytes;
}

/** `sha256(chain || record)`. */
export async function bonusChainStep(chain: ReadonlyUint8Array, record: BuyRecord): Promise<Uint8Array> {
  if (chain.length !== 32) fail('chain');
  const input = new Uint8Array(32 + BONUS_RECORD_LEN); input.set(chain); input.set(buyRecordBytes(record), 32);
  return new Uint8Array(await crypto.subtle.digest('SHA-256', input));
}

export async function bonusChainOf(records: readonly BuyRecord[]): Promise<Uint8Array> {
  let chain: Uint8Array = new Uint8Array(32);
  for (const record of records) chain = await bonusChainStep(chain, record);
  return chain;
}

/** Open seconds at `now`: a clock at or before the segment start adds nothing. */
export function openSecsAt(openSecs: number, lastResumeTs: bigint, now: bigint): number {
  if (now <= lastResumeTs) return openSecs;
  const total = BigInt(openSecs) + (now - lastResumeTs);
  if (now - lastResumeTs > U32_MAX || total > U32_MAX) fail('open time overflow');
  return Number(total);
}

/** The cutoff clock is the open seconds at the last pause (resolve runs only from PAUSED). */
export function bonusFrozen(market: Market): BonusFrozen {
  const value = marketBonus(market);
  if (value.rule !== RULE_LATE_BONUS) fail('market rule');
  if (market.status !== RESOLVED || market.sWinner === 0n || market.winningOutcome >= market.k) fail('market not resolved');
  return { winningOutcome: market.winningOutcome, rFinal: market.rFinal, sWinner: market.sWinner, answerSince: value.openSecs };
}

/** `curve_math::claim_floor`: floor(R * shares / S). */
export function bonusClaimFloor(reserve: bigint, shares: bigint, supply: bigint): bigint {
  if (supply <= 0n || shares < 0n || shares > supply || reserve < 0n || reserve > U64_MAX) fail('claim input');
  const quotient = reserve * shares / supply;
  if (quotient > U64_MAX) fail('claim range');
  return quotient;
}

function baseOf(shares: bigint, frozen: BonusFrozen): bigint {
  return shares === 0n ? 0n : bonusClaimFloor(frozen.rFinal, shares, frozen.sWinner);
}

const ceilDiv = (numerator: bigint, denominator: bigint) => numerator / denominator + (numerator % denominator === 0n ? 0n : 1n);
const checkedU128 = (value: bigint) => { if (value > U128_MAX) fail('overflow'); return value; };

function give(profit: bigint, since: number, lam: bigint): bigint {
  let level = checkedU128(lam * BigInt(since));
  if (level > BONUS_ONE) level = BONUS_ONE;
  return checkedU128(profit * level) >> 64n;
}

/** One buy's change to the status-quo claim: minus its tax, plus its floor top-up or bonus. */
export function bonusAdjustment(record: BuyRecord, frozen: BonusFrozen, scalars: BonusScalars): bigint {
  if (record.outcome !== frozen.winningOutcome) return 0n;
  const base = baseOf(record.shares, frozen);
  let value: bigint;
  if (base > record.gross) {
    const profit = base - record.gross;
    const eligible = BigInt(record.since) + BigInt(BONUS_HOLD_SECS) < BigInt(frozen.answerSince);
    const tax = ceilDiv(checkedU128(profit * scalars.tau), BONUS_ONE);
    value = (eligible ? give(profit, record.since, scalars.lam) : 0n) - tax;
  } else if (base < record.gross) {
    value = checkedU128((record.gross - base) * scalars.k) >> 64n;
  } else return 0n;
  if (value < I128_MIN || value > I128_MAX) fail('overflow');
  return value;
}

/** A position's winnings: the status-quo claim on its winning shares plus its adjustments. */
export function bonusClaimWinnings(winningShares: bigint, frozen: BonusFrozen, adjustment: bigint): bigint {
  const total = baseOf(winningShares, frozen) + adjustment;
  if (total < 0n || total > U64_MAX) fail('overflow');
  return total;
}

/** Winnings without records after the valve delay; never above the records claim. */
export function bonusValveWinnings(winningShares: bigint, buyCount: number, frozen: BonusFrozen, tau: bigint): bigint {
  const base = baseOf(winningShares, frozen);
  const tax = ceilDiv(checkedU128(base * tau), BONUS_ONE);
  const after = base > tax ? base - tax : 0n;
  return after > BigInt(buyCount) ? after - BigInt(buyCount) : 0n;
}

/** A claim replaying a position's records, possibly over several transactions. */
export type BonusClaimProgress = Readonly<{ chain: Uint8Array; count: number; adjustment: bigint; winningShares: bigint }>;
export const emptyBonusClaim = (): BonusClaimProgress => ({ chain: new Uint8Array(32), count: 0, adjustment: 0n, winningShares: 0n });

/** `ClaimProgress::feed`: all or nothing. */
export async function feedBonusClaim(progress: BonusClaimProgress, records: readonly BuyRecord[], frozen: BonusFrozen, scalars: BonusScalars, buyCount: number): Promise<BonusClaimProgress> {
  let { chain, count, adjustment, winningShares }: { chain: Uint8Array; count: number; adjustment: bigint; winningShares: bigint } = progress;
  for (const record of records) {
    count += 1;
    if (count > buyCount) fail('too many records');
    chain = await bonusChainStep(chain, record);
    adjustment += bonusAdjustment(record, frozen, scalars);
    if (adjustment < I128_MIN || adjustment > I128_MAX) fail('overflow');
    if (record.outcome === frozen.winningOutcome) winningShares = checkedU128(winningShares + record.shares);
  }
  return { chain, count, adjustment, winningShares };
}

/** `ClaimProgress::finish`: the winnings once every buy of the position matches its chain. */
export function finishBonusClaim(progress: BonusClaimProgress, chain: ReadonlyUint8Array, buyCount: number, positionWinningShares: bigint, frozen: BonusFrozen): bigint {
  if (progress.count !== buyCount || !equalBytes(progress.chain, chain) || progress.winningShares !== positionWinningShares) fail('records do not match the position');
  return bonusClaimWinnings(positionWinningShares, frozen, progress.adjustment);
}

/** The claim of one wallet's whole record list (the parity vectors' `pay`). */
export async function bonusRecordsClaim(records: readonly BuyRecord[], frozen: BonusFrozen, scalars: BonusScalars): Promise<bigint> {
  const progress = await feedBonusClaim(emptyBonusClaim(), records, frozen, scalars, records.length);
  return finishBonusClaim(progress, progress.chain, records.length, progress.winningShares, frozen);
}

/** A wallet's records on one market. */
export type WalletBuyRecords = Readonly<{ market: Address; authority: Address; records: readonly BuyRecord[] }>;
/**
 * Where a wallet's records come from: the keeper read API (`keeperBonusRecords`)
 * or records the client replayed itself. The claim plan checks them against the
 * position's on-chain chain either way.
 */
export interface BonusRecordsSource { walletRecords(market: Address, authority: Address): Promise<WalletBuyRecords> }

const MAX_RECORDS_BYTES = 2 * 1024 * 1024;
const hexOf = (bytes: ReadonlyUint8Array) => Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('');
/**
 * The keeper read API as a records source: `GET /v1/wallets/{wallet}/bonus-records/{market}`
 * on a literal localhost endpoint, without credentials, referrer or redirects.
 * The keeper serves records only after the census chains at its finalized
 * watermark match them; this source checks the echoes, that `market_id` derives
 * the asked market and that the records hash to the response's own position
 * chain, and `planBonusClaim` checks them against the on-chain position again.
 */
export function keeperBonusRecords(endpoint: string | URL, options: Readonly<{ fetch?: typeof fetch; signal?: AbortSignal; programAddress?: Address }> = {}): BonusRecordsSource {
  // A URL is accepted only as a bare origin; the string rules then apply to it.
  const program = address(options.programAddress ?? FLASHPOINT_MARKET_PROGRAM_ADDRESS);
  const base = resolveApiEndpoint(typeof endpoint === 'string' ? endpoint : endpoint instanceof URL && endpoint.href === endpoint.origin + '/' ? endpoint.origin : fail('records endpoint'));
  return Object.freeze({
    async walletRecords(market: Address, authority: Address): Promise<WalletBuyRecords> {
      const marketKey = address(market), wallet = address(authority);
      const response = await (options.fetch ?? fetch)(`${base}/v1/wallets/${wallet}/bonus-records/${marketKey}`, { method: 'GET', credentials: 'omit', redirect: 'error', referrerPolicy: 'no-referrer', signal: options.signal ?? AbortSignal.timeout(10_000) });
      if (response.status !== 200 || response.redirected || response.type === 'opaque' || response.type === 'opaqueredirect' || !/^application\/json(?:\s*;\s*charset=utf-8)?$/i.test(response.headers.get('content-type') ?? '') || !response.body) fail('records service unavailable');
      const reader = response.body.getReader(), decoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
      let size = 0, text = '';
      try {
        for (;;) {
          const chunk = await reader.read();
          if (chunk.done) break;
          size += chunk.value.byteLength;
          if (size > MAX_RECORDS_BYTES) { await reader.cancel(); fail('records response bounds'); }
          text += decoder.decode(chunk.value, { stream: true });
        }
        text += decoder.decode();
      } finally { reader.releaseLock(); }
      const value = WalletBonusRecordsSchema.parse(parseBoundedWireJson(text));
      if (value.wallet !== wallet || value.market !== marketKey || value.version !== '1' || value.commitment !== 'finalized') fail('records context');
      const [derived] = await getProgramDerivedAddress({ programAddress: program, seeds: [new TextEncoder().encode('market'), Uint8Array.from(value.market_id.match(/../g)!, byte => parseInt(byte, 16))] });
      if (derived !== marketKey) fail('records market identity');
      const records: BuyRecord[] = value.records.map(r => Object.freeze({ outcome: Number(r.outcome), since: Number(r.since), shares: BigInt(r.shares), gross: BigInt(r.gross) }));
      if (String(records.length) !== value.buy_count || hexOf(await bonusChainOf(records)) !== value.position_chain) fail('records do not match their position chain');
      return Object.freeze({ market: marketKey, authority: wallet, records: Object.freeze(records) });
    },
  });
}

export type BonusClaimAccounts = Readonly<{
  programAddress: Address; config: Address; market: Address; position: Address; authority: TransactionSigner;
  vault: Address; destination: Address; usdcMint: Address; eventAuthority: Address;
}>;
export type BonusClaimInput = Readonly<{
  accounts: BonusClaimAccounts; market: Market; position: Position;
  /** Unix time the claim is planned for; the program checks its own clock again. */
  now: bigint;
  records?: readonly BuyRecord[] | null;
  /** The position's open claim cursor, if one exists. */
  cursor?: ClaimCursor | null;
  /**
   * Paths that pay less than the records claim and cannot be undone: the valve
   * (this position, no bonus or 1x top-up) and the fallback (the whole market
   * returns to today's claims). The plan refuses them unless allowed.
   */
  allow?: Readonly<{ valve?: boolean; fallback?: boolean }>;
}>;
export type BonusClaimPath = 'records' | 'cursor' | 'valve' | 'fallback' | 'status-quo' | 'cashback' | 'refund';
/** Instructions grouped by transaction, in order, with what the claim must pay. */
export type BonusClaimPlan = Readonly<{ path: BonusClaimPath; transactions: readonly (readonly Instruction[])[]; winnings: bigint; cashback: bigint; refund: bigint }>;

/**
 * The claim of one position: which instructions settle it and what they pay.
 * Rule 0 and positions without winning shares settle as today; a rule-1 winner
 * claims with records (through a cursor past `BONUS_CLAIM_RECORDS`), after the
 * fallback as today, or without records through the valve after 30 days. A
 * cursor the chosen path does not use is closed first, returning its rent. The
 * authority is meant to pay the fee: a last settle of 21 records with a cursor
 * does not fit 1232 bytes with a second signer.
 */
export async function planBonusClaim(input: BonusClaimInput): Promise<BonusClaimPlan> {
  const { accounts: a, market, position } = input, program = a.programAddress, authority = a.authority.address;
  const [positionKey] = await findPositionPda({ market: a.market, buyer: authority }, { programAddress: program });
  if (a.position !== positionKey || position.market !== a.market || position.authority !== authority || position.version !== 1) fail('position identity');
  if (position.settled) fail('position already settled');
  const [marketKey, marketBump] = await getProgramDerivedAddress({ programAddress: program, seeds: [new TextEncoder().encode('market'), market.marketId] });
  if (a.market !== marketKey || market.bump !== marketBump || market.version !== 1) fail('market identity');
  const [cursorKey] = await findClaimCursorPda({ position: a.position }, { programAddress: program });
  const common = { config: a.config, market: a.market, position: a.position, authority: a.authority, vault: a.vault, destination: a.destination, usdcMint: a.usdcMint, eventAuthority: a.eventAuthority, program };
  const settlePosition = () => getSettlePositionInstruction(common, { programAddress: program });
  const plan = (path: BonusClaimPath, transactions: Instruction[][], winnings: bigint, refund = 0n): BonusClaimPlan => {
    const cashback = refund > 0n ? 0n : position.cashbackAccrued;
    if (winnings > market.rFinal - market.paidWinnings || cashback > market.cashbackAccrued - market.paidCashback) fail('claim exceeds the reserve');
    return Object.freeze({ path, transactions: Object.freeze(transactions.map(tx => Object.freeze(tx))), winnings, cashback, refund });
  };
  const records = input.records && input.records.length > 0 ? input.records : null, cursor = input.cursor ?? null;
  if (cursor && (cursor.version !== 1 || cursor.position !== a.position || cursor.authority !== authority)) fail('claim cursor identity');
  // Paths that settle without the cursor close it first, in the same transaction.
  const closing = (...instructions: Instruction[]): Instruction[] => cursor ? [getCloseClaimCursorInstruction({ market: a.market, position: a.position, authority: a.authority, claimCursor: cursorKey, eventAuthority: a.eventAuthority, program }, { programAddress: program }), ...instructions] : instructions;
  const value = marketBonus(market);
  if (market.status === VOID) {
    if (records) fail('records on a void market');
    return plan('refund', [closing(settlePosition())], 0n, position.grossPaid);
  }
  if (market.status !== RESOLVED || market.winningOutcome >= market.k || market.sWinner === 0n) fail('market not final');
  const chain = positionChain(value.rule, position);
  const winningShares = position.shares[market.winningOutcome] ?? 0n;
  if (value.rule === RULE_STATUS_QUO) {
    if (records) fail('records on a rule-0 market');
    return plan('status-quo', [closing(settlePosition())], winningShares === 0n ? 0n : bonusClaimFloor(market.rFinal, winningShares, market.sWinner));
  }
  const frozen = bonusFrozen(market);
  if (winningShares === 0n) return plan('cashback', [closing(settlePosition())], 0n);
  if (value.finalState === BONUS_FINAL_FALLBACK) return plan('status-quo', [closing(settlePosition())], baseOf(winningShares, frozen));
  if (value.finalState === BONUS_FINAL_OPEN) {
    if (input.now < value.resolvedTs + BONUS_FALLBACK_SECS) fail('bonus pass not final');
    if (!input.allow?.fallback) fail('bonus pass not final; the fallback returns the whole market to today\'s claims and must be allowed');
    const fallback = getBonusFallbackInstruction({ market: a.market, eventAuthority: a.eventAuthority, program }, { programAddress: program });
    return plan('fallback', [closing(fallback, settlePosition())], baseOf(winningShares, frozen));
  }
  if (!records) {
    if (input.now < value.resolvedTs + BONUS_VALVE_SECS) fail('records required');
    if (!input.allow?.valve) fail('records required; the valve pays less than the records claim and must be allowed');
    return plan('valve', [closing(getSettleBonusValveInstruction(common, { programAddress: program }))], bonusValveWinnings(winningShares, position.buyCount, frozen, value.scalars.tau));
  }
  // A cursor fed with other records (another client, an older list) is closed
  // and the claim fed again from the start. A cursor that still mismatches
  // after that re-feed is a parity bug between the keeper or SDK and the
  // program, not a case to retry.
  let start = 0, restart = false;
  if (cursor) {
    const prefix = await feedBonusClaim(emptyBonusClaim(), records.slice(0, cursor.count), frozen, value.scalars, position.buyCount).catch(() => null);
    if (!prefix || prefix.count !== cursor.count || !equalBytes(prefix.chain, cursor.chain) || prefix.adjustment !== cursor.adjustment || prefix.winningShares !== cursor.winningShares) restart = true;
    else start = cursor.count;
  }
  const whole = await feedBonusClaim(emptyBonusClaim(), records, frozen, value.scalars, position.buyCount);
  const winnings = finishBonusClaim(whole, chain, position.buyCount, winningShares, frozen);
  const settle = (rest: readonly BuyRecord[], withCursor: boolean) => getSettleBonusInstruction({ ...common, ...(withCursor ? { claimCursor: cursorKey } : {}), records: [...rest] }, { programAddress: program });
  const usable = cursor !== null && !restart;
  if (!usable && records.length <= BONUS_CLAIM_RECORDS) return plan('records', [closing(settle(records, false))], winnings);
  // The stale cursor closes in a transaction of its own before it is fed again.
  const transactions: Instruction[][] = restart ? [closing()] : [];
  let count = start;
  while (records.length - count > BONUS_CLAIM_RECORDS) {
    const chunk = records.slice(count, count + BONUS_CLAIM_RECORDS);
    transactions.push([getFeedClaimCursorInstruction({ market: a.market, position: a.position, authority: a.authority, claimCursor: cursorKey, eventAuthority: a.eventAuthority, program, expectedCount: count, records: [...chunk] }, { programAddress: program })]);
    count += chunk.length;
  }
  transactions.push([settle(records.slice(count), true)]);
  return plan('cursor', transactions, winnings);
}
