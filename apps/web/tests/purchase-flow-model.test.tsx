import {afterEach,expect,test,vi} from 'vitest';
import {act,cleanup,renderHook} from '@testing-library/react';
import {verifyNativeTerms} from '@flashpoint/client';
import type {PurchaseRuntime} from '../src/app';
import {usePurchaseFlow} from '../src/flows/purchase-flow';
import {nativeProjection,simulatedChain,simulatedQuote} from './fixtures/synthetic-wallet';
import {operationFixture} from './fixtures/operations';

afterEach(()=>{cleanup();vi.restoreAllMocks();});
type MutableFixtureRuntime={-readonly [K in keyof PurchaseRuntime]:PurchaseRuntime[K]};
function deferred<T>(){let resolve!:(value:T)=>void;const promise=new Promise<T>(done=>{resolve=done;});return {promise,resolve};}
async function fixture(model=true){
 const terms=await verifyNativeTerms(nativeProjection.markets[0]!),chain={...simulatedChain(terms),...(model?{modelStateKey:'41#0'}:{})};
 const live={key:model?'41#0':undefined as string|undefined},draft={gross:400001n,outcome:0,toleranceBps:200,referrer:null};
 const submit=vi.fn<PurchaseRuntime['submit']>(async(_id,_scope,_prepared)=>operationFixture('reserved'));
 const runtime:MutableFixtureRuntime={invalidate:vi.fn(),getChain:async()=>chain,quote:async(draft,current)=>{const result=simulatedQuote(draft,current);return {...result,review:{...result.review,...(model?{modelStateKey:live.key}:{})}};},submit,list:async()=>[],track:async()=>{}};
 const hook=renderHook(()=>usePurchaseFlow({runtime,journal:runtime,chain,terms,attribution:{referrer:null,error:null},getGeneration:()=>1,getAdmissionReason:()=>null,ingressReady:()=>true,...(model?{getModelStateKey:()=>live.key}:{})}));
 return {hook,runtime,chain,live,draft,submit};
}
test('flow_deferred_quote_refuses_live_change_without_chain_rerender',async()=>{
 const {hook,runtime,chain,live,draft}=await fixture(),response={...simulatedQuote(draft,chain),review:{...simulatedQuote(draft,chain).review,modelStateKey:'41#0'}};
 const pending=deferred<typeof response>();runtime.quote=()=>pending.promise;
 let quote!:Promise<void>;act(()=>{quote=hook.result.current.quote(draft);});const refused=expect(quote).rejects.toThrow(/Market context changed/i);
 live.key='42#0';expect(chain.modelStateKey).toBe('41#0');
 await act(async()=>{pending.resolve(response);await refused;});expect(hook.result.current.review).toBeNull();
});
test('flow_sign_refuses_live_change_without_chain_rerender_before_id',async()=>{
 const {hook,chain,live,draft,submit}=await fixture();await act(async()=>hook.result.current.quote(draft));
 const snapshot=hook.result.current.displayed!,id=vi.spyOn(crypto,'randomUUID');live.key='42#0';expect(chain.modelStateKey).toBe('41#0');
 await expect(hook.result.current.sign(snapshot)).rejects.toThrow(/changed/i);expect(id).not.toHaveBeenCalled();expect(submit).not.toHaveBeenCalled();expect(hook.result.current.pending).toBe(false);
});
test('flow_matching_live_key_signs_first_frozen_snapshot_once',async()=>{
 const {hook,runtime,draft,submit}=await fixture();await act(async()=>hook.result.current.quote(draft));
 const first=hook.result.current.displayed!;expect(Object.isFrozen(first)).toBe(true);expect(first.modelStateKey).toBe('41#0');
 const pending=deferred<ReturnType<typeof operationFixture>>();submit.mockImplementation(()=>pending.promise);runtime.submit=submit;
 let signed!:Promise<void>;act(()=>{signed=hook.result.current.sign(first);});await expect(hook.result.current.sign(first)).rejects.toThrow(/changed/i);
 expect(submit).toHaveBeenCalledTimes(1);expect(submit.mock.calls[0]![1]).toBe('buy-11111111111111111111111111111111-'+nativeProjection.markets[0]!.market_id);
 await act(async()=>{pending.resolve(operationFixture('reserved'));await signed;});
});
test('flow_production_undefined_model_keys_preserve_submit',async()=>{
 const {hook,draft,submit}=await fixture(false);await act(async()=>hook.result.current.quote(draft));expect(hook.result.current.displayed!.modelStateKey).toBeUndefined();
 await act(async()=>hook.result.current.sign(hook.result.current.displayed!));expect(submit).toHaveBeenCalledTimes(1);
});
test('flow_quote_refuses_review_priced_at_other_model_state',async()=>{
 const {hook,runtime,chain,draft}=await fixture();runtime.quote=async()=>({...simulatedQuote(draft,chain),review:{...simulatedQuote(draft,chain).review,modelStateKey:'40#0'}});
 await expect(hook.result.current.quote(draft)).rejects.toThrow(/changed/i);expect(hook.result.current.review).toBeNull();
});
