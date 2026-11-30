// FP-060 1c regression: the MODEL 3-way markets show their neutral outcome as "Draw" (Who wins? · Full match)
// or "Nobody" (Who takes the lead? · before FT) while the verified terms keep the native label. A review snapshot
// whose outcome label is swapped between those display names (or to any label other than the verified one)
// never reaches the wallet prompt, the engine or the journal.
import {afterEach,beforeAll,describe,expect,it} from 'vitest';
import {webcrypto} from 'node:crypto';
import {act,cleanup,renderHook} from '@testing-library/react';
import type {MarketsProjection} from '@flashpoint/client';
import base from '../e2e/fixtures/fp020-public.json';
import {createTimelineState} from '../e2e/fixtures/fp039-timeline';
import {createEnginePort} from '../e2e/fixtures/fp039-engine-port';
import {buildModelSeed} from '../e2e/fixtures/fp039-seed';
import {createModelJournal,createModelPurchaseRuntime,type WalletRequest} from '../e2e/fixtures/fp039-chain';
import {EVIDENCE,KICKOFF_UNIX,WALLET} from '../e2e/fixtures/fp039-constants';
import {LEAD_KEY,MATCH_WINNER_KEY} from '../e2e/fixtures/fp039-match-script';
import {usePurchaseFlow} from '../src/flows/purchase-flow';
import {currentModelStateKey} from '../src/purchases/model-ticket';
import {marketDisplay} from '../src/display/teams';
import type {MatchTimeControl,TimeSnapshot} from '../src/markets/time-control';

beforeAll(()=>{Object.defineProperty(globalThis,'crypto',{value:webcrypto,configurable:true});});
afterEach(()=>cleanup());

async function fixture(key:string,minute:number){
 const state=await createTimelineState({flows:{}}),port=createEnginePort(state),seed=await buildModelSeed(base as MarketsProjection,state);
 const at=state.stops[state.stopAt(minute)]!,match=state.match(at.index);
 const snapshot:TimeSnapshot=Object.freeze({minute:at.minute,sub:at.sub,committed:at,period:match.period,score:match.score,varActive:match.varActive,dragging:false,playing:false,held:false,follow:true,speed:1,selectedMarketId:seed.ids.get(key)!,projectionSeq:'101'});
 let held=false;
 const control={subscribe:()=>()=>{},getSnapshot:()=>held?{...snapshot,held}:snapshot,getMoments:()=>[],getEntries:()=>({revision:port.current().revision,entries:[]}),markets:seed.markets,kickoffUnix:KICKOFF_UNIX,evidence:EVIDENCE,
  seek:()=>{},stepMoment:()=>{},setPlaying:()=>{},setSpeed:()=>{},setFollow:()=>{},selectMarket:()=>true,setHold:(value:boolean)=>{held=value;},resetEntries:()=>{}} as unknown as MatchTimeControl;
 const prompts:WalletRequest[]=[],journal=createModelJournal();
 const runtime=createModelPurchaseRuntime({port,seed,control,journal,wallet:{confirm:async request=>{prompts.push(request);return true;}},sessionExpiresAt:Date.now()+43_200_000,now:()=>Date.now(),onEntry:()=>{},contextSlot:()=>101n});
 const terms=seed.terms.get(key)!,chain=await runtime.getChain(terms);
 const hook=renderHook(()=>usePurchaseFlow({runtime,journal:runtime,chain,terms,attribution:{referrer:null,error:null},getGeneration:()=>1,getAdmissionReason:()=>null,ingressReady:()=>true,getModelStateKey:()=>currentModelStateKey(control)}));
 return {hook,port,journal,prompts,terms,row:seed.markets.find(m=>m.marketId===terms.marketId)!.terms};
}

describe('MODEL review snapshot: Draw / Nobody label swap is refused',()=>{
 for(const [key,neutral,swapped] of [[MATCH_WINNER_KEY,'Draw','Nobody'],[LEAD_KEY,'Nobody','Draw']] as const){
  it(`${key}: a review relabelled from the verified neutral outcome to "${swapped}" (or "${neutral}") is refused before the wallet prompt`,async()=>{
   const f=await fixture(key,40),draft={outcome:2,gross:25_000_000n,toleranceBps:200,referrer:null};
   // Display maps the neutral slot to the MODEL name; the verified terms (and the review) keep the native label.
   const display=marketDisplay(f.row,f.terms);expect(display.outcomes[2]!.label).toBe(neutral);
   const verified=f.terms.outcomes.find(o=>o.index===2)!.label;expect(verified).not.toBe(neutral);expect(verified).not.toBe(swapped);
   await act(async()=>f.hook.result.current.quote(draft));
   const shown=f.hook.result.current.displayed!;expect(shown.outcomeLabel).toBe(verified);
   for(const label of [swapped,neutral,f.terms.outcomes[0]!.label])
    await expect(f.hook.result.current.sign(Object.freeze({...shown,outcomeLabel:label}))).rejects.toThrow(/changed/i);
   expect(f.prompts).toEqual([]);expect(f.port.current().entries).toHaveLength(0);expect(f.journal.rows()).toHaveLength(0);expect(f.hook.result.current.pending).toBe(false);
   // Positive control: the untouched snapshot signs once, and the simulated wallet names the market's own neutral.
   await act(async()=>f.hook.result.current.sign(shown));
   expect(f.prompts.map(p=>p.outcomeLabel)).toEqual([neutral]);expect(f.port.current().entries).toHaveLength(1);expect(f.journal.rows()).toHaveLength(1);
   expect(f.journal.rows()[0]!.scope).toBe('buy-'+WALLET+'-'+f.terms.marketId);
  });
 }
});
