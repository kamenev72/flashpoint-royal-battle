import {expect,test} from 'vitest';

const Q=1n<<64n;
async function estimate(){return import('../src/purchases/payout-estimate');}
const first={gross:102n,prev:0n,preP:Q/2n,event:{postR:1100n,net:100n,postS:10n*Q,shares:2n*Q,postP:3n*Q/4n}};

test('first_buyer_estimate_equals_pro_rata',async()=>{
 const {estimatePayout}=await estimate();
 expect(estimatePayout(first)).toEqual({payoutIfWinsNow:220n,payoutDelta:220n,multiplierBps:21568n,averagePriceMicroPerShare:51n,impactBps:5000n,coldOutcome:false});
});
test('repeat_buyer_estimate_uses_position_shares',async()=>{
 const {estimatePayout}=await estimate();
 expect(estimatePayout({...first,prev:3n*Q})).toMatchObject({payoutIfWinsNow:550n,payoutDelta:175n,multiplierBps:null});
});
test('dilution_sign_can_go_both_ways',async()=>{
 const {estimatePayout}=await estimate();
 // The same held 2Q at three synthetic pool states, not a new curve rule.
 const input={...first,prev:Q,event:{...first.event,shares:Q}};
 const baseline=estimatePayout(input),other=estimatePayout({...input,event:{...input.event,postR:1200n}}),same=estimatePayout({...input,event:{...input.event,postR:1200n,postS:20n*Q}});
 expect(baseline.payoutIfWinsNow).toBe(220n);expect(other.payoutIfWinsNow).toBe(240n);expect(same.payoutIfWinsNow).toBe(120n);
});
test('capped_branch_is_net_x098',async()=>{
 const {estimatePayout}=await estimate(),preS=98n*Q/5n,bought=preS/10n;
 // Frozen cap quantity floors shares; the .98 gross estimate loses one micro to dust.
 const result=estimatePayout({gross:1_000_000n,prev:0n,preP:Q/2n,event:{postR:10_780_000n,net:980_000n,postS:preS+bought,shares:bought,postP:Q/2n}});
 expect(result.payoutIfWinsNow).toBe(979_999n);expect(result.multiplierBps).toBe(9799n);expect(result.payoutDelta).toBe(979_999n);
});
test('cold_outcome_estimate_has_explanatory_copy',async()=>{
 const {estimatePayout,payoutExplanation}=await estimate();
 const cold=estimatePayout({...first,event:{...first.event,postS:first.event.shares}});
 expect(cold.coldOutcome).toBe(true);expect(cold.payoutIfWinsNow).toBe(1100n);
 expect(payoutExplanation('England',cold.coldOutcome)).toBe("What this buy pays if England wins and the market settled now. Buys on other outcomes raise it; buys on yours dilute it; the final payout is set at settlement. You'd be first on this outcome.");
 expect(payoutExplanation('England',false)).not.toContain('first on this outcome');
 const bootstrap=estimatePayout({...first,event:{...first.event,postR:100n,postS:first.event.shares}});
 expect(bootstrap.coldOutcome).toBe(false);
});
test('impact_null_when_pre_price_zero',async()=>{
 const {estimatePayout}=await estimate();expect(estimatePayout({...first,preP:0n}).impactBps).toBeNull();
});
test('max_u64_u128_and_price_impact_remain_exact_bigints',async()=>{
 const {estimatePayout}=await estimate(),u64=(1n<<64n)-1n,u128=(1n<<128n)-1n;
 const result=estimatePayout({gross:u64,prev:0n,preP:1n,event:{postR:u64,net:u64,postS:u128,shares:u128,postP:u128}});
 expect(result.payoutIfWinsNow).toBe(18446744073709551615n);expect(result.multiplierBps).toBe(10000n);expect(result.averagePriceMicroPerShare).toBe(0n);
 expect(result.impactBps).toBe(3402823669209384634633746074317682114540000n);
});
test('one_micro_zero_prior_pool_and_fractional_q64_are_not_floats',async()=>{
 const {estimatePayout}=await estimate();
 expect(estimatePayout({gross:1n,prev:0n,preP:0n,event:{postR:1n,net:1n,postS:3n,shares:3n,postP:0n}})).toEqual({payoutIfWinsNow:1n,payoutDelta:1n,multiplierBps:10000n,averagePriceMicroPerShare:6148914691236517205n,impactBps:null,coldOutcome:false});
 expect(estimatePayout({...first,event:{...first.event,postR:1n,net:1n}}).payoutIfWinsNow).toBe(0n);
});
test('invalid_zero_divisors_refuse_instead_of_fabricating_estimates',async()=>{
 const {estimatePayout}=await estimate();
 for(const input of [{...first,gross:0n},{...first,event:{...first.event,shares:0n}},{...first,event:{...first.event,postS:0n}}])expect(()=>estimatePayout(input)).toThrow();
});
test('floor_property_preserves_reserve_and_share_precision',async()=>{
 const {estimatePayout}=await estimate();let cases=0;
 const reserves=[1n,2n,101n,1_000_001n,(1n<<64n)-1n],supplies=[3n,Q-1n,Q+1n,(1n<<128n)-1n];
 for(const reserve of reserves)for(const supply of supplies)for(const held of [1n,supply/2n,supply]){
  const result=estimatePayout({gross:1n,prev:0n,preP:0n,event:{postR:reserve,net:1n,postS:supply,shares:held,postP:0n}}),payout=result.payoutIfWinsNow;
  expect(payout* supply).toBeLessThanOrEqual(reserve*held);expect((payout+1n)*supply).toBeGreaterThan(reserve*held);expect(payout).toBeLessThanOrEqual(reserve);cases++;
 }
 expect(cases).toBe(60);
});
