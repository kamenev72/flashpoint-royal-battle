// MODEL-only, pure BigInt port of the pinned curve-math core.rs/lib.rs.
// Money is micro-USDC; prices and shares are Q64. No accounts or transfers.
export const Q64 = 1n << 64n;
export const C_Q64 = 39_886_982_613_425_607_232n;
export const LN2_Q64 = 12_786_308_645_202_655_659n;
export const ALPHA_Q64 = 2n * Q64;
export const P0_Q64 = Q64 / 2n;
export const U64_MAX = (1n << 64n) - 1n;
export const U128_MAX = (1n << 128n) - 1n;
export type CurveErrorKind = 'Input' | 'Range' | 'ZeroOutput';
export class CurveError extends Error { readonly kind: CurveErrorKind; constructor(kind: CurveErrorKind, detail?: string) { super(detail ?? kind); this.kind = kind; } }
export type QuoteInput = Readonly<{totalMicro:bigint;ownMicro:bigint;supplyQ64:bigint;priceQ64:bigint;netMicro:bigint;alphaQ64:bigint}>;
export type Quote = Readonly<{quantityQ64:bigint;priceQ64:bigint;branch:0|1|2|3}>;
export type OutcomeLedger = Readonly<{r:bigint;s:bigint;p:bigint}>;
export type MarketLedger = Readonly<{k:number;reserveR:bigint;feeLocked:bigint;totalGross:bigint;buyCount:bigint;cashbackAccrued:bigint;referralAccrued:bigint;outcomes:readonly OutcomeLedger[]}>;
export type LedgerErrorKind = 'ZeroNet'|'InvalidOutcome'|'InvalidResolveOutcome'|'QuoteRange'|'QuoteRejected'|'Overflow';
export class LedgerError extends Error { readonly kind: LedgerErrorKind; constructor(kind:LedgerErrorKind) { super(kind);this.kind=kind; } }
export type BuyFill = Readonly<{outcome:number;gross:bigint;fee:bigint;net:bigint;cashback:bigint;shares:bigint;branch:0|1|2|3;preR:bigint;preS:bigint;preP:bigint;postR:bigint;postS:bigint;postP:bigint}>;
export type MarketResult = Readonly<{kind:'resolved';winner:number;rFinal:bigint;sWinner:bigint}> | Readonly<{kind:'void';reason:'winner_no_shares'|'false_premise'}>;
export type PositionLedger = Readonly<{shares:readonly bigint[];grossPaid:bigint;cashbackAccrued:bigint}>;
export type Settlement = Readonly<{kind:'won'|'lost'|'refund';winnings:bigint;cashback:bigint;refund:bigint;total:bigint}>;
const I128_MAX = (1n << 127n) - 1n;
const I128_MIN = -(1n << 127n);
const MICRO = 1_000_000n;
const range = (): never => { throw new CurveError('Range'); };
const invalid = (): never => { throw new CurveError('Input'); };
const zeroOutput = (): never => { throw new CurveError('ZeroOutput'); };
const abs = (value: bigint): bigint => value < 0n ? -value : value;
const u128 = (value: bigint): bigint => value < 0n || value > U128_MAX ? range() : value;
const i128 = (value: bigint): bigint => value < I128_MIN || value > I128_MAX ? range() : value;
function unsigned(value: unknown, maximum: bigint): asserts value is bigint {
  if (typeof value !== 'bigint' || value < 0n || value > maximum) invalid();
}
const add = (a: bigint, b: bigint): bigint => u128(a + b);
const mul = (a: bigint, b: bigint): bigint => u128((a * b) >> 64n);
function div(a: bigint, b: bigint): bigint {
  if (b === 0n) invalid();
  return u128((a << 64n) / b);
}
function mulDiv(a: bigint, b: bigint, denominator: bigint): bigint {
  if (denominator === 0n) invalid();
  return u128(a * b / denominator);
}
const money = (micro: bigint): bigint => mulDiv(micro, Q64, MICRO);
function signedMul(a: bigint, b: bigint): bigint {
  const magnitude = i128(mul(abs(a), abs(b)));
  return (a < 0n) !== (b < 0n) ? -magnitude : magnitude;
}
function log(value: bigint): bigint {
  if (value === 0n) invalid();
  let exponent = 0n;
  while (value >= 2n * Q64) { value /= 2n; exponent++; }
  while (value < Q64) { value *= 2n; exponent--; }
  const y = div(value - Q64, value + Q64);
  const y2 = mul(y, y);
  let term = y, sum = y;
  for (let j = 1n; j <= 22n; j++) {
    term = mul(term, y2);
    if (term === 0n) break;
    sum = add(sum, term / (2n * j + 1n));
  }
  return i128(i128(2n * sum) + exponent * LN2_Q64);
}
function expm1Small(x: bigint): bigint {
  let term = x, sum = x;
  for (let j = 2n; j <= 28n; j++) {
    term = signedMul(term, x) / j;
    if (term === 0n) break;
    sum = i128(sum + term);
  }
  return sum;
}
function exp(x: bigint): bigint {
  const exponent = x / LN2_Q64;
  const remainder = x - exponent * LN2_Q64;
  const base = i128(Q64 + expm1Small(remainder));
  if (base <= 0n) range();
  if (exponent >= 0n) {
    if (exponent > 0xffff_ffffn || exponent >= 256n || BigInt(base.toString(2).length) + exponent > 128n) range();
    return u128(base << exponent);
  }
  const shift = -exponent;
  if (shift > 0xffff_ffffn || shift >= 128n) range();
  const result = base >> shift;
  if (result === 0n) range();
  return result;
}
function smallTradeQuantity(x: bigint, p: bigint, t: bigint, gamma: bigint): bigint {
  let term = Q64, factor = Q64;
  for (let n = 1n; n <= 16n; n++) {
    const rising = add(gamma, (n - 1n) * Q64);
    term = mul(term, mul(rising, t)) / (n + 1n);
    if (term === 0n) break;
    const signed = i128(term);
    factor = i128(n % 2n === 0n ? factor + signed : factor - signed);
  }
  if (factor <= 0n) range();
  return mul(div(x, p), factor);
}
function smallExponentFactor(logRatio: bigint, exponent: bigint): bigint {
  const el = signedMul(exponent, logRatio);
  let term = logRatio, sum = logRatio;
  for (let n = 1n; n <= 18n; n++) {
    term = signedMul(term, el) / (n + 1n);
    if (term === 0n) break;
    sum = i128(sum + term);
  }
  return u128(sum);
}
function flow(total: bigint, own: bigint, p: bigint, x: bigint, alpha: bigint): readonly [bigint, bigint] {
  if (x === 0n) return [0n, p];
  const a = div(alpha, C_Q64);
  const k = add(Q64, a);
  const z = add(mul(a, total), own);
  if (z === 0n) range();
  const gamma = div(2n * Q64, k);
  const t = div(mul(k, x), z);
  const logRatio = log(add(Q64, t));
  let quantity: bigint;
  if (t < Q64 / 16n) {
    quantity = smallTradeQuantity(x, p, t, gamma);
  } else {
    const exponent = Q64 - gamma;
    let factor: bigint;
    if (abs(signedMul(exponent, logRatio)) < Q64 / 16n) {
      factor = smallExponentFactor(logRatio, exponent);
    } else {
      const powered = i128(exp(signedMul(exponent, logRatio)));
      const em = powered - Q64;
      factor = div(abs(em), abs(exponent));
    }
    quantity = mul(div(div(z, p), k), factor);
  }
  const newPrice = mul(p, exp(signedMul(gamma, logRatio)));
  return [quantity, newPrice];
}
function aboveCap(total: bigint, supply: bigint, quantity: bigint, p: bigint, x: bigint): boolean {
  const shares = add(supply, quantity);
  const reserves = add(total, x);
  return p * shares > (reserves << 64n);
}
function flowOrRange(total: bigint, own: bigint, p: bigint, x: bigint, alpha: bigint): readonly [bigint, bigint] | null {
  try { return flow(total, own, p, x, alpha); }
  catch (error) {
    if (error instanceof CurveError && error.kind === 'Range') return null;
    throw error;
  }
}
function rootQuote(total: bigint, own: bigint, supply: bigint, p: bigint, x: bigint, alpha: bigint): Quote {
  const full = flowOrRange(total, own, p, x, alpha);
  if (full !== null && full[1] !== 0n && !aboveCap(total, supply, full[0], full[1], x)) {
    if (full[0] === 0n) zeroOutput();
    return Object.freeze({quantityQ64: full[0], priceQ64: full[1], branch: 2});
  }
  let lo = 0n, hi = x;
  const lower = total > money(1n) ? total : money(1n);
  let mid = x < lower ? x : lower;
  const a = div(alpha, C_Q64);
  let converged = false;
  let lastFlow: readonly [bigint, bigint] | null = null;
  for (let iteration = 1; iteration <= 24; iteration++) {
    const current = flowOrRange(total, own, p, mid, alpha);
    if (current === null) {
      hi = mid;
      mid = lo + (hi - lo) / 2n;
      continue;
    }
    lastFlow = current;
    const [qm, pm] = current;
    const lhs = mul(pm, add(supply, qm));
    const rhs = add(total, mid);
    const gap = abs(lhs - rhs);
    const absoluteTolerance = Q64 / 10_000_000_000n;
    const relativeTolerance = rhs >> 48n;
    const tolerance = absoluteTolerance > relativeTolerance ? absoluteTolerance : relativeTolerance;
    if (gap <= tolerance || hi - lo <= 4n) { converged = true; break; }
    if (lhs <= rhs) lo = mid;
    else hi = mid;
    const z = add(mul(a, rhs), add(own, mid));
    const step = mul(div(gap, add(lhs, lhs)), z);
    const proposal = lhs > rhs ? (mid > step ? mid - step : 0n) : (mid + step > U128_MAX ? U128_MAX : mid + step);
    mid = step > 0n && proposal > lo && proposal < hi && proposal !== mid ? proposal : lo + (hi - lo) / 2n;
  }
  if (!converged || lastFlow === null) throw new CurveError('Range');
  const cap = div(add(total, mid), add(supply, lastFlow[0]));
  if (cap === 0n || x < mid) range();
  const quantity = add(lastFlow[0], div(x - mid, cap));
  if (quantity === 0n) zeroOutput();
  return Object.freeze({quantityQ64: quantity, priceQ64: cap, branch: 3});
}

export function quote(input: QuoteInput): Quote {
  if (input === null || typeof input !== 'object') invalid();
  const {totalMicro, ownMicro, supplyQ64, priceQ64, netMicro, alphaQ64} = input;
  for (const field of [totalMicro, ownMicro, netMicro]) unsigned(field, U64_MAX);
  for (const field of [supplyQ64, priceQ64, alphaQ64]) unsigned(field, U128_MAX);
  if (ownMicro > totalMicro || netMicro === 0n || alphaQ64 === 0n || priceQ64 === 0n) invalid();
  if (totalMicro === 0n) {
    if (ownMicro !== 0n || supplyQ64 !== 0n || priceQ64 !== P0_Q64) invalid();
    const quantity = mulDiv(netMicro, 2n * Q64, MICRO);
    if (quantity === 0n) zeroOutput();
    return Object.freeze({quantityQ64: quantity, priceQ64: P0_Q64, branch: 0});
  }
  if (supplyQ64 > 0n) {
    const capFloor = (totalMicro << 128n) / (supplyQ64 * MICRO);
    // Admission compares the wide rational cap before narrowing, as in Rust.
    if (priceQ64 >= capFloor) {
      const cap = u128(capFloor);
      const quantity = mulDiv(netMicro, supplyQ64, totalMicro);
      if (cap === 0n) range();
      if (quantity === 0n) zeroOutput();
      return Object.freeze({quantityQ64: quantity, priceQ64: cap, branch: 1});
    }
  }
  return rootQuote(money(totalMicro), money(ownMicro), supplyQ64, priceQ64, money(netMicro), alphaQ64);
}

export function feeCeil(grossMicro: bigint): readonly [bigint, bigint] {
  unsigned(grossMicro, U64_MAX);
  const fee = (grossMicro + 49n) / 50n;
  return Object.freeze([fee, grossMicro - fee]);
}
export function referralPart(grossMicro: bigint): bigint {
  unsigned(grossMicro, U64_MAX);
  return grossMicro / 200n;
}
export function claimFloor(reserveMicro: bigint, shares: bigint, supply: bigint): bigint {
  unsigned(reserveMicro, U64_MAX);
  unsigned(shares, U128_MAX);
  unsigned(supply, U128_MAX);
  if (supply === 0n || shares > supply) invalid();
  const quotient = u128(reserveMicro * shares / supply);
  if (quotient > U64_MAX) range();
  return quotient;
}
export function capPriceQ64(reserveMicro: bigint, supplyQ64: bigint): bigint | null {
  unsigned(reserveMicro, U64_MAX);
  unsigned(supplyQ64, U128_MAX);
  return supplyQ64 === 0n ? null : (reserveMicro << 128n) / (supplyQ64 * MICRO);
}
export function emptyLedger(k: number): MarketLedger {
  if (!Number.isInteger(k) || k < 2 || k > 8) invalid();
  const outcomes = Object.freeze(Array.from({length: k}, () => Object.freeze({r: 0n, s: 0n, p: P0_Q64})));
  return Object.freeze({k, reserveR: 0n, feeLocked: 0n, totalGross: 0n, buyCount: 0n, cashbackAccrued: 0n, referralAccrued: 0n, outcomes});
}
function ledgerAdd(a: bigint, b: bigint, maximum = U64_MAX): bigint {
  const sum = a + b;
  if (sum < 0n || sum > maximum) throw new LedgerError('Overflow');
  return sum;
}
export function applyBuy(ledger: MarketLedger, outcome: number, grossMicro: bigint, referred: boolean): Readonly<{ledger: MarketLedger; fill: BuyFill}> {
  const [fee, net] = feeCeil(grossMicro);
  if (net === 0n) throw new LedgerError('ZeroNet');
  if (!Number.isInteger(outcome) || outcome < 0 || outcome >= ledger.k) throw new LedgerError('InvalidOutcome');
  const before = ledger.outcomes[outcome];
  let quoted: Quote;
  try {
    quoted = quote({totalMicro: ledger.reserveR, ownMicro: before.r, supplyQ64: before.s, priceQ64: before.p, netMicro: net, alphaQ64: ALPHA_Q64});
  } catch (error) {
    if (error instanceof CurveError) throw new LedgerError(error.kind === 'Range' ? 'QuoteRange' : 'QuoteRejected');
    throw error;
  }
  const part = referred ? referralPart(grossMicro) : 0n;
  // Every checked value is computed before constructing the new snapshot.
  const reserveR = ledgerAdd(ledger.reserveR, net);
  const r = ledgerAdd(before.r, net);
  const s = ledgerAdd(before.s, quoted.quantityQ64, U128_MAX);
  const feeLocked = ledgerAdd(ledger.feeLocked, fee);
  const totalGross = ledgerAdd(ledger.totalGross, grossMicro);
  const buyCount = ledgerAdd(ledger.buyCount, 1n);
  const cashbackAccrued = ledgerAdd(ledger.cashbackAccrued, part);
  const referralAccrued = ledgerAdd(ledger.referralAccrued, part);
  const outcomes = Object.freeze(ledger.outcomes.map((old, index) => Object.freeze(index === outcome ? {r, s, p: quoted.priceQ64} : {...old})));
  const next = Object.freeze({k: ledger.k, reserveR, feeLocked, totalGross, buyCount, cashbackAccrued, referralAccrued, outcomes});
  const fill = Object.freeze({outcome, gross: grossMicro, fee, net, cashback: part, shares: quoted.quantityQ64, branch: quoted.branch,
    preR: ledger.reserveR, preS: before.s, preP: before.p, postR: reserveR, postS: s, postP: quoted.priceQ64});
  return Object.freeze({ledger: next, fill});
}
export function resolveLedger(ledger: MarketLedger, winner: number): MarketResult {
  if (!Number.isInteger(winner) || winner < 0 || winner >= ledger.k) throw new LedgerError('InvalidResolveOutcome');
  const sWinner = ledger.outcomes[winner].s;
  return sWinner === 0n ? Object.freeze({kind: 'void', reason: 'winner_no_shares'}) :
    Object.freeze({kind: 'resolved', winner, rFinal: ledger.reserveR, sWinner});
}
export function voidLedger(reason: 'false_premise'): MarketResult {
  if (reason !== 'false_premise') invalid();
  return Object.freeze({kind: 'void', reason});
}
export function settlePosition(result: MarketResult, position: PositionLedger): Settlement {
  unsigned(position.grossPaid, U64_MAX);
  unsigned(position.cashbackAccrued, U64_MAX);
  for (const shares of position.shares) unsigned(shares, U128_MAX);
  if (result.kind === 'void') {
    return Object.freeze({kind: 'refund', winnings: 0n, cashback: 0n, refund: position.grossPaid, total: position.grossPaid});
  }
  if (!Number.isInteger(result.winner) || result.winner < 0 || result.winner >= position.shares.length) invalid();
  const winnings = claimFloor(result.rFinal, position.shares[result.winner], result.sWinner);
  const cashback = position.cashbackAccrued;
  const total = ledgerAdd(winnings, cashback);
  return Object.freeze({kind: winnings > 0n ? 'won' : 'lost', winnings, cashback, refund: 0n, total});
}
