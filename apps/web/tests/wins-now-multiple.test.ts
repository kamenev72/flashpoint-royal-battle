import {expect,test} from 'vitest';
import * as payouts from '../src/purchases/payout-estimate';
const Q=1n<<64n;
const call=(input:{reserveR:bigint;supply:bigint;price:bigint})=>(payouts as typeof payouts&{winsNowMultipleBps:(input:{reserveR:bigint;supply:bigint;price:bigint})=>bigint|null}).winsNowMultipleBps(input);
test('wins_now_multiple_exact_scale_and_truncation',()=>{
 expect(call({reserveR:50_000_000n,supply:40n*Q,price:Q})).toBe(12500n);
 expect(call({reserveR:7_000_001n,supply:3n*Q,price:2n*Q})).toBe(11666n);
 expect(call({reserveR:(1n<<64n)-1n,supply:Q,price:Q})).toBe(((1n<<64n)-1n)*10000n/1_000_000n);
});
test('wins_now_multiple_cold_and_nonpositive_sides_are_unknown',()=>{
 for(const input of [{reserveR:0n,supply:Q,price:Q},{reserveR:-1n,supply:Q,price:Q},{reserveR:1n,supply:0n,price:Q},{reserveR:1n,supply:-1n,price:Q},{reserveR:1n,supply:Q,price:0n},{reserveR:1n,supply:Q,price:-1n}])expect(call(input)).toBeNull();
});
test('wins_now_multiple_matches_independent_rational_for_synthetic_large_inputs',()=>{
 for(const r of [1n,999999n,25000000n,(1n<<64n)-1n])for(const s of [1n,Q,37n*Q+91n])for(const p of [1n,Q/2n,3n*Q+9n])expect(call({reserveR:r,supply:s,price:p})).toBe(r*(1n<<128n)*10000n/(s*p*1000000n));
});
