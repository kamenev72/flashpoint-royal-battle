import {beforeAll,describe,expect,it} from 'vitest';
import {webcrypto} from 'node:crypto';
import {getProgramDerivedAddress} from '@solana/kit';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS,verifyNativeTerms,type MarketsProjection} from '@flashpoint/client';
import base from '../e2e/fixtures/fp020-public.json';
import {createTimelineState,type TimelineState} from '../e2e/fixtures/fp039-timeline';
const modules=import.meta.glob('../e2e/fixtures/fp039-*.ts');
async function owner(){const load=modules['../e2e/fixtures/fp039-seed.ts'];expect(load,'U8 seed owner is missing').toBeTypeOf('function');return await load() as typeof import('../e2e/fixtures/fp039-seed');}
let state:TimelineState;
beforeAll(async()=>{Object.defineProperty(globalThis,'crypto',{value:webcrypto,configurable:true});state=await createTimelineState();});
describe('FP039 seed: one native terms encoder',()=>{
 it('preserves all four engine rows and maps canonical births and public display',async()=>{
  const {buildModelSeed}=await owner(),seed=await buildModelSeed(base as MarketsProjection,state);
  // operator 2026-10-14: main match-winner market for the demo
  // operator 2026-10-14 round 2: lead-ft (take_lead, encoded next_goal, period 2) born at 38' post
  expect(seed.markets.map(m=>[m.kind,m.period,m.birth.minute,m.birth.sub,m.followRank])).toEqual([['next_goal',2,0,'pre',0],['equalizer',1,12,'post',0],['next_goal',1,12,'post',1],['next_goal',2,38,'post',0],['equalizer',2,68,'post',0],['next_goal',2,68,'post',1]]);
  for(const plan of state.markets){
   const id=seed.ids.get(plan.key)!;expect(id).toBe(plan.row.market_id);expect(seed.specOf.get(id)).toBe(plan.key);
   const row=seed.rows.get(plan.key)!;expect(row.original_terms).toBe(plan.row.original_terms);
   expect(seed.markets.find(m=>m.marketId===id)!.terms).toBe(plan.row);
   expect((await verifyNativeTerms(plan.row,{mode:'direct'})).termsHash).toBe(seed.terms.get(plan.key)!.termsHash);
   const pda=(await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[new TextEncoder().encode('market'),Uint8Array.from(id.match(/../g)!,h=>parseInt(h,16))]}))[0];
   expect(seed.accounts.get(plan.key)).toBe(pda);expect(seed.labels.get(plan.key)).not.toContain('Participant');
  }
  expect(seed.labels.get('mw-ft')).toBe('Who wins? · Full match');expect(seed.markets[0]!.question).toBe('Who wins? · Full match');
 });
 it('rejects tampered native terms instead of constructing a second encoding',async()=>{
  const {buildModelSeed}=await owner(),first=state.markets[0],row={...first.row,original_terms:{...first.row.original_terms,opening_seq:'999'}};
  const corrupt={...state,markets:[{...first,row},...state.markets.slice(1)]};
  await expect(buildModelSeed(base as MarketsProjection,corrupt)).rejects.toThrow();
 });
 it('rejects source or fixture rebinding and duplicate markets',async()=>{
  const {buildModelSeed}=await owner();
  for(const changed of [{...base,source_id:8},{...base,fixture_id:'1'}])await expect(buildModelSeed(changed as MarketsProjection,state)).rejects.toThrow();
  await expect(buildModelSeed(base as MarketsProjection,{...state,markets:[state.markets[0],state.markets[0]]})).rejects.toThrow();
 });
});
