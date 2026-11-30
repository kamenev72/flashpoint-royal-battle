import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {beforeAll, expect, test} from 'vitest';
import type {MarketLedger, PositionLedger, QuoteInput} from '../e2e/fixtures/fp039-curve';

let curve: typeof import('../e2e/fixtures/fp039-curve');
beforeAll(async () => { curve = await import('../e2e/fixtures/fp039-curve'); });
const repo = resolve(import.meta.dirname, '../../..');
const read = (path: string) => readFileSync(resolve(repo, path), 'utf8');
const digest = (bytes: string | Uint8Array) => createHash('sha256').update(bytes).digest('hex');
const fixture = (name: string) => read(`research/v13/fixtures/${name}`);
const Q = 1n << 64n;
const U64 = (1n << 64n) - 1n;
const U128 = (1n << 128n) - 1n;
const input = (totalMicro: bigint, ownMicro: bigint, supplyQ64: bigint, priceQ64: bigint, netMicro: bigint, alphaQ64 = Q / 4n): QuoteInput =>
  ({totalMicro, ownMicro, supplyQ64, priceQ64, netMicro, alphaQ64});
const kind = (run: () => unknown, want: string, ctor?: new (...args: never[]) => Error) => {
  let thrown: unknown;
  try { run(); } catch (error) { thrown = error; }
  expect(thrown).toBeInstanceOf(ctor ?? curve.CurveError);
  expect(thrown).toMatchObject({kind: want});
};
const abs = (x: bigint) => x < 0n ? -x : x;
type Purchase = {gross_micro: string; outcome: string; wallet: string; referrer?: string | null};
type History = {case_id: string; alpha: string; outcomes: string; pot_micro: string; fees_micro: string; purchases: Purchase[];
  terminal_by_winner: {winner: string; state: string; claims_micro: Record<string, string>; dust_micro: string; platform_fee_micro: string}[]};
// Quote integer tokens before JSON parsing; public v13 rows include u64s above 2^53.
const jsonl = <T,>(name: string): T[] => fixture(name).trim().split('\n').map(line =>
  JSON.parse(line.replace(/(?<=[:,\[]\s*)(\d+)(?=\s*[,}\]])/g, '"$1"')) as T);
function replay(k: number, purchases: readonly Purchase[]) {
  let ledger = curve.emptyLedger(k);
  const wallets = new Map<string, PositionLedger>();
  for (const purchase of purchases) {
    const outcome = Number(purchase.outcome);
    const gross = BigInt(purchase.gross_micro);
    const {ledger: next, fill} = curve.applyBuy(ledger, outcome, gross, purchase.referrer != null);
    expect(fill.fee + fill.net).toBe(gross);
    const old = wallets.get(purchase.wallet) ?? {shares: Array<bigint>(k).fill(0n), grossPaid: 0n, cashbackAccrued: 0n};
    const shares = [...old.shares];
    shares[outcome] += fill.shares;
    wallets.set(purchase.wallet, {shares, grossPaid: old.grossPaid + gross, cashbackAccrued: old.cashbackAccrued + fill.cashback});
    ledger = next;
  }
  return {ledger, wallets};
}

test('pins ported Rust sources and all eight frozen v13 corpora', () => {
  const pins = {
    'crates/curve-math/src/core.rs': '4db2f440c1b8f5dae1221975a5a8a20a9f1036c35d58e416b654949e18aee88f',
    'crates/curve-math/src/lib.rs': 'e828361ff2e1512634bfa87227d796c6aca974b52968a09cd402b22c87d2cbea',
    'programs/market/src/buy.rs': 'fa0692d0ea733dbb2fc9dbf324b2696e52e9aff2a55f7e16f359a6a4f90fac8e',
    'programs/market/src/lifecycle.rs': 'b0c7269c4d9c798b8ede81b0db553c15dd5cd565864c8754be8752c0c813d37a',
    'programs/market/src/state.rs': 'd7a8f64b7b061b066eb8c0f504d5846c48bb2925ba640dbe723695750522b588',
    'programs/market/src/instructions/create.rs': '0237d750fc8a7c76eb37061d69abbe066ea8e1016a1776876e2a330bfe491806',
    'research/v13/fixtures/SHA256SUMS': '742a409d7eb5e6c963ea5c66dbdbd5a09f8813d4e97a85cd726a846937d9cde4',
  };
  for (const [path, sha] of Object.entries(pins)) expect(digest(read(path)), path).toBe(sha);
  const sums = fixture('SHA256SUMS').trim().split('\n');
  expect(sums).toHaveLength(8);
  for (const line of sums) {
    const [sha, name] = line.split(/\s+/);
    expect(digest(fixture(name)), name).toBe(sha);
  }
  const changed = Buffer.from(read('crates/curve-math/src/core.rs'));
  changed[0] ^= 1;
  expect(digest(changed)).not.toBe(pins['crates/curve-math/src/core.rs']);
});

test.each([['alpha2_582.tsv', 582], ['stress_1746.tsv', 1746], ['quote_budget_1307.tsv', 1307]] as const)(
  'quote parity %s (%i pinned vectors)', (name, count) => {
    const [header, ...rows] = fixture(name).trim().split('\n');
    expect(header).toBe('case_id\ttotal_micro\town_micro\tsupply_q64\tprice_q64\tnet_micro\talpha_q64\texpected_quantity\texpected_price\texpected_branch');
    expect(rows).toHaveLength(count);
    const ids = new Set<string>();
    for (const row of rows) {
      const columns = row.split('\t');
      expect(columns).toHaveLength(10);
      const id = columns[0];
      expect(id).not.toBe('');
      expect(ids.has(id), id).toBe(false);
      ids.add(id);
      const [total, own, supply, price, net, alpha, quantity, after, branch] = columns.slice(1).map(BigInt);
      expect(curve.quote(input(total, own, supply, price, net, alpha)), id).toEqual({quantityQ64: quantity, priceQ64: after, branch: Number(branch)});
    }
  });

test('103 v13 histories preserve pot, fees, 4056 buys, 2191 claims, supply and dust', () => {
  const rows = jsonl<History>('ledger_alpha2_103.jsonl');
  expect(rows).toHaveLength(103);
  expect(new Set(rows.map(row => row.case_id)).size).toBe(103);
  expect(rows.find(row => row.case_id === 'sparse-0-1000000000000')?.pot_micro).toBe('1000000000000000001');
  let purchases = 0, claims = 0;
  for (const row of rows) {
    expect(row.alpha).toBe('2');
    const k = Number(row.outcomes);
    const {ledger, wallets} = replay(k, row.purchases);
    purchases += row.purchases.length;
    expect(ledger.reserveR, row.case_id).toBe(BigInt(row.pot_micro));
    expect(ledger.feeLocked, row.case_id).toBe(BigInt(row.fees_micro));
    expect(ledger.totalGross).toBe(ledger.reserveR + ledger.feeLocked);
    expect(ledger.outcomes.reduce((sum, o) => sum + o.r, 0n)).toBe(ledger.reserveR);
    for (let outcome = 0; outcome < k; outcome++) {
      expect([...wallets.values()].reduce((sum, p) => sum + p.shares[outcome], 0n)).toBe(ledger.outcomes[outcome].s);
    }
    expect(row.terminal_by_winner).toHaveLength(k);
    for (const [winner, branch] of row.terminal_by_winner.entries()) {
      expect(Number(branch.winner)).toBe(winner);
      expect(branch.state).toBe('RESOLVED');
      const result = curve.resolveLedger(ledger, winner);
      expect(result.kind).toBe('resolved');
      const actual: Record<string, bigint> = {};
      for (const [wallet, position] of wallets) {
        const settlement = curve.settlePosition(result, position);
        if (position.shares[winner] > 0n) {
          actual[wallet] = curve.claimFloor(ledger.reserveR, position.shares[winner], ledger.outcomes[winner].s);
          expect(settlement.winnings).toBe(actual[wallet]);
          claims++;
        } else expect(settlement.total).toBe(0n);
      }
      expect(actual, `${row.case_id}/${winner}`).toEqual(Object.fromEntries(Object.entries(branch.claims_micro).map(([id, amount]) => [id, BigInt(amount)])));
      const paid = Object.values(actual).reduce((sum, amount) => sum + amount, 0n);
      const dust = ledger.reserveR - paid;
      expect(dust).toBe(BigInt(branch.dust_micro));
      expect(dust).toBeLessThan(BigInt(Object.keys(actual).length));
      expect(paid + dust).toBe(ledger.reserveR);
      expect(BigInt(branch.platform_fee_micro)).toBe(ledger.feeLocked);
    }
  }
  expect(purchases).toBe(4056);
  expect(claims).toBe(2191);
});

test('ledger variants preserve referral cashback and both void refunds', () => {
  type Variant = {case_id: string; outcomes: string; purchases: Purchase[]; pot_micro: string; fees_micro: string;
    resolution: {kind: string; winner: string | null}; distribution: {cashback?: Record<string,string>; claims?: Record<string,string>; refunds?: Record<string,string>; referral?: Record<string,string>; platform_fee?: string; dust?: string; fee_paid?: string}};
  const rows = jsonl<Variant>('ledger_variants.jsonl');
  expect(rows.map(row => row.case_id)).toEqual(['referral_losing_buyer', 'void_explicit', 'winner_no_shares']);
  for (const row of rows) {
    const {ledger, wallets} = replay(Number(row.outcomes), row.purchases);
    expect(ledger.reserveR).toBe(BigInt(row.pot_micro));
    expect(ledger.feeLocked).toBe(BigInt(row.fees_micro));
    const result = row.resolution.kind === 'void' ? curve.voidLedger('false_premise') : curve.resolveLedger(ledger, Number(row.resolution.winner));
    expect(result).toMatchObject(row.case_id === 'referral_losing_buyer' ? {kind: 'resolved', winner: 1} :
      {kind: 'void', reason: row.case_id === 'void_explicit' ? 'false_premise' : 'winner_no_shares'});
    for (const [wallet, position] of wallets) {
      const settlement = curve.settlePosition(result, position);
      if (result.kind === 'void') {
        expect(settlement).toEqual({kind: 'refund', winnings: 0n, cashback: 0n, refund: BigInt(row.distribution.refunds![wallet]), total: 10_000_000n});
      } else {
        const winnings = BigInt(row.distribution.claims?.[wallet] ?? '0');
        const cashback = BigInt(row.distribution.cashback?.[wallet] ?? '0');
        expect(settlement).toEqual({kind: winnings > 0n ? 'won' : 'lost', winnings, cashback, refund: 0n, total: winnings + cashback});
      }
    }
    if (row.case_id === 'referral_losing_buyer') {
      expect(ledger.cashbackAccrued).toBe(50_000n);
      expect(ledger.referralAccrued).toBe(BigInt(row.distribution.referral!.author));
      expect(ledger.feeLocked - ledger.cashbackAccrued - ledger.referralAccrued).toBe(BigInt(row.distribution.platform_fee!));
      expect(BigInt(row.distribution.dust!)).toBe(0n);
    }
  }
});

test('kernel unit cases mirror every core.rs bootstrap, cap, sparse and crossing case', () => {
  expect(curve.quote(input(0n, 0n, 0n, Q / 2n, 9_800_000n))).toEqual({quantityQ64: 98n * Q / 5n, priceQ64: Q / 2n, branch: 0});
  const supply = 98n * Q / 5n;
  expect(curve.quote(input(9_800_000n, 9_800_000n, supply, Q / 2n, 2n))).toEqual({quantityQ64: 2n * supply / 9_800_000n, priceQ64: Q / 2n, branch: 1});
  const crossing = curve.quote(input(9_800_000n, 0n, 0n, Q / 2n, 49_000_000n));
  expect(crossing.branch).toBe(3);
  expect(abs(crossing.quantityQ64 - 7_857_826_575_684_974n * Q / 1_000_000_000_000_000n)).toBeLessThan(Q / 1_000_000n);
  expect(abs(crossing.priceQ64 - 7_482_985_203_815_644n * Q / 1_000_000_000_000_000n)).toBeLessThan(Q / 1_000_000n);
  const sparse = curve.quote(input(59_365_623_947_638n, 5n, 9_800n * Q / 1_000_000_000n, 2_147_484_169n << 32n, 2n, Q / 2n));
  expect(sparse.branch).toBe(2);
  expect(abs(sparse.quantityQ64 - 73_786_958_393_408n)).toBeLessThanOrEqual(1n);
  expect(abs(sparse.priceQ64 - 9_223_374_274_535_424_572n)).toBeLessThanOrEqual(2n);
  for (const alpha of [Q / 4n, Q / 2n, 5n * Q]) {
    const got = curve.quote(input(100_000_000_000_000n, 1n, Q, Q / 2n, 1n, alpha));
    expect(got.branch).toBe(2);
    expect(got.quantityQ64).toBeGreaterThan(0n);
    expect(got.priceQ64).toBeGreaterThanOrEqual(Q / 2n);
  }
  const tiny = curve.quote(input(1n, 0n, 0n, Q / 2n, 100_000_000_000_000n));
  expect(tiny.branch).toBe(3);
  expect(tiny.quantityQ64).toBeGreaterThan(0n);
  expect(curve.quote(input(5_001_000_068_600_106n, 4_001_000_058_800_004n, 9_863_099_032_436_020_376_753_584_181n, 138_036_712_962_320_818_785n, 1_000_000_000_000_000n)).branch).toBe(3);
});

test('malformed quote fields are Input before any arithmetic', () => {
  for (const bad of [input(0n,1n,0n,Q/2n,1n), input(1n,2n,Q,Q/2n,1n), input(0n,0n,0n,Q/3n,1n),
    input(1n,0n,0n,Q/2n,0n), input(1n,0n,0n,Q/2n,1n,0n)]) kind(() => curve.quote(bad), 'Input');
  const valid = input(1n,0n,0n,Q/2n,1n);
  for (const [field, maximum] of Object.entries({totalMicro:U64,ownMicro:U64,netMicro:U64,supplyQ64:U128,priceQ64:U128,alphaQ64:U128})) {
    for (const bad of [-1n, maximum+1n, 5]) kind(() => curve.quote({...valid,[field]:bad} as QuoteInput), 'Input');
  }
});

test('ZeroOutput and all six Range cases match independent pinned Rust outputs', () => {
  kind(() => curve.quote(input(999_999_999n,0n,1000n,340282366580656096542436143968393604024n,1n,2n*Q)), 'ZeroOutput');
  for (const bad of [input(1n,0n,0n,U128,U64,2n*Q),input(U64,U64,1n,1n,U64,2n*Q),
    input(1n,1n,U128,U128,U64,2n*Q),input(U64,0n,0n,U128,U64,U128),
    input(1n,0n,0n,Q/2n,U64,U128),input(U64,U64,U128,1n,U64,1n)]) kind(() => curve.quote(bad), 'Range');
});

test('fee, referral, claim and cap boundaries conserve money without unsafe narrowing', () => {
  const gross = [0n,1n,2n,49n,50n,51n,199n,200n,201n,U64];
  const fees = [0n,1n,1n,1n,1n,2n,4n,4n,5n,U64/50n+1n];
  gross.forEach((g,index) => {
    const [fee, net] = curve.feeCeil(g);
    expect(fee).toBe(fees[index]);
    expect(fee+net).toBe(g);
    expect(2n*curve.referralPart(g)).toBeLessThanOrEqual(fee);
    expect(Object.isFrozen(curve.feeCeil(g))).toBe(true);
  });
  expect([curve.referralPart(199n),curve.referralPart(200n),curve.referralPart(201n),curve.referralPart(U64)]).toEqual([0n,1n,1n,U64/200n]);
  expect(curve.claimFloor(U64,U128,U128)).toBe(U64);
  const claims = [U128/3n,U128/3n,U128-2n*(U128/3n)].map(s => curve.claimFloor(U64,s,U128));
  const paid = claims.reduce((sum,p) => sum+p,0n);
  expect(paid).toBeLessThanOrEqual(U64);
  expect(U64-paid).toBeLessThan(3n);
  expect(curve.capPriceQ64(1_000_000n,2n*Q)).toBe(Q/2n);
  expect(curve.capPriceQ64(U64,1n)).toBe((U64<<128n)/1_000_000n); // rational cap remains wide
  expect(curve.capPriceQ64(0n,0n)).toBeNull();
  for (const bad of [-1n,U64+1n,5 as unknown as bigint]) {
    kind(() => curve.feeCeil(bad),'Input');
    kind(() => curve.referralPart(bad),'Input');
    kind(() => curve.claimFloor(bad,1n,1n),'Input');
    kind(() => curve.capPriceQ64(bad,1n),'Input');
  }
  for (const bad of [-5n,U128+1n,5 as unknown as bigint]) {
    kind(() => curve.claimFloor(100n,bad,10n),'Input');
    kind(() => curve.claimFloor(100n,0n,bad),'Input');
    kind(() => curve.capPriceQ64(100n,bad),'Input');
  }
  kind(() => curve.claimFloor(1n,1n,0n),'Input');
  kind(() => curve.claimFloor(1n,2n,1n),'Input');
});

test('applyBuy mirrors program fields, referral accrual and immutable snapshots', () => {
  const old = curve.emptyLedger(2);
  const before = {...old,outcomes:old.outcomes.map(o => ({...o}))};
  const {ledger,fill} = curve.applyBuy(old,0,25_000_000n,false);
  expect(fill).toEqual({outcome:0,gross:25_000_000n,fee:500_000n,net:24_500_000n,cashback:0n,shares:903890459611768029184n,branch:0,
    preR:0n,preS:0n,preP:Q/2n,postR:24_500_000n,postS:903890459611768029184n,postP:Q/2n});
  expect(ledger).toEqual({k:2,reserveR:24_500_000n,feeLocked:500_000n,totalGross:25_000_000n,buyCount:1n,cashbackAccrued:0n,referralAccrued:0n,
    outcomes:[{r:24_500_000n,s:903890459611768029184n,p:Q/2n},{r:0n,s:0n,p:Q/2n}]});
  expect(old).toEqual(before);
  expect(ledger).not.toBe(old);
  const referred = curve.applyBuy(old,0,25_000_000n,true);
  expect(referred.fill.cashback).toBe(125_000n);
  expect(referred.ledger.cashbackAccrued).toBe(125_000n);
  expect(referred.ledger.referralAccrued).toBe(125_000n);
  for (const value of [old,old.outcomes,...old.outcomes,ledger,ledger.outcomes,...ledger.outcomes,fill,referred,
    curve.quote(input(0n,0n,0n,Q/2n,1n)),curve.resolveLedger(ledger,0),curve.voidLedger('false_premise'),
    curve.settlePosition(curve.resolveLedger(ledger,0),{shares:[fill.shares,0n],grossPaid:25_000_000n,cashbackAccrued:0n})]) expect(Object.isFrozen(value)).toBe(true);
});

test('buy and resolve refuse invalid outcomes, zero net, mapped quote errors and every counter overflow', () => {
  const empty = curve.emptyLedger(2);
  for (const gross of [0n,1n]) kind(() => curve.applyBuy(empty,0,gross,false),'ZeroNet',curve.LedgerError);
  kind(() => curve.applyBuy(empty,-1,1n,false),'ZeroNet',curve.LedgerError); // precedence: net before outcome
  for (const outcome of [-1,2,1.5,NaN,Infinity]) {
    kind(() => curve.applyBuy(empty,outcome,25_000_000n,false),'InvalidOutcome',curve.LedgerError);
    kind(() => curve.resolveLedger(empty,outcome),'InvalidResolveOutcome',curve.LedgerError);
  }
  for (const k of [1,9,2.5,NaN]) kind(() => curve.emptyLedger(k),'Input');
  for (const field of ['reserveR','feeLocked','totalGross','buyCount','cashbackAccrued','referralAccrued'] as const) {
    kind(() => curve.applyBuy({...empty,[field]:U64},0,25_000_000n,true),'Overflow',curve.LedgerError);
  }
  const capped: MarketLedger = {...empty,reserveR:1_000_000n,outcomes:[{r:1_000_000n,s:U128,p:Q/2n},empty.outcomes[1]]};
  kind(() => curve.applyBuy(capped,0,2n,false),'Overflow',curve.LedgerError);
  kind(() => curve.applyBuy({...empty,outcomes:[{r:0n,s:0n,p:0n},empty.outcomes[1]]},0,25_000_000n,false),'QuoteRejected',curve.LedgerError);
  kind(() => curve.applyBuy({...empty,reserveR:1n,outcomes:[{r:0n,s:0n,p:U128},empty.outcomes[1]]},0,U64,false),'QuoteRange',curve.LedgerError);
  kind(() => curve.applyBuy(empty,0,-1n,false),'Input');
});
