import React from 'react';
import {afterEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,renderHook,screen,waitFor} from '@testing-library/react';
function ReviewPanel({review,currentFingerprint,onSign}:{review:ReviewSnapshot;currentFingerprint:string|null;onSign:(review:ReviewSnapshot)=>Promise<void>}){
 return <TradePanel terms={null} referrer={review.referrer} disabledReason={null} review={review} currentFingerprint={currentFingerprint} onQuote={async()=>{}} onChange={()=>{}} onSign={onSign} pending={false}/>;
}
function tradeCta(){return screen.getByRole('region',{name:'Purchase'}).querySelector<HTMLButtonElement>('button.glass-cta')!;}
function transactionDetails(){return screen.getByText('Transaction details').closest('details')!;}

import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {App,type AppClaims,type PurchaseRuntime} from '../src/app';
import {TradePanel} from '../src/purchases/trade-panel';
import type {ReviewSnapshot} from '../src/purchases/trade-types';
import {nativeProjection,simulatedChain,simulatedQuote} from './fixtures/synthetic-wallet';
import {operationFixture} from './fixtures/operations';
import {OperationList} from '../src/operations/operation-list';
import {ClaimPanel} from '../src/claims/claim-panel';
import {address} from '@solana/kit';
import type {ClaimDraft,ClaimRuntime} from '../src/claims/claim-runtime';
import {referralClaimEnabled,useClaimFlow} from '../src/flows/claim-flow';
import {usePurchaseFlow} from '../src/flows/purchase-flow';
import {admitReview,useDisplayedSnapshot} from '../src/flows/review-admission';

afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();localStorage.clear();history.replaceState(null,'','/');});
const review:ReviewSnapshot={fingerprint:'a'.repeat(64),question:'Synthetic local question',outcomeLabel:'Yes',referrer:null,gross:400001n,fee:4001n,net:396000n,quotedShares:1n<<64n,minShares:18000000000000000000n,averagePrice:null,impactBps:null,solFee:5000n,rent:0n,solTotal:5000n,solCap:5000n,payerLamports:100000n,wallet:'wallet',network:'local',mint:'mint',terms:'terms',asOf:'simulated n=1',toleranceBps:200};
function deferred<T>(){let resolve!:(value:T)=>void;const promise=new Promise<T>(r=>{resolve=r;});return {promise,resolve};}
function openReview(){return tradeCta();}
async function appQuote(delta:Partial<ReviewSnapshot>={}){
 const submit=vi.fn(async()=>operationFixture('reserved')),client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 const runtime:PurchaseRuntime={invalidate:()=>{},getChain:async terms=>simulatedChain(terms),quote:async(draft,chain)=>{const q=simulatedQuote(draft,chain);return {...q,review:{...q.review,...delta}};},submit,list:async()=>[],track:async()=>{}};
 const catalogue=nativeProjection.markets.map(({market_id,terms_hash,question_key,original_terms})=>({market_id,terms_hash,question_key,original_terms}));
 render(<QueryClientProvider client={client}><App endpoint={null} runtime={runtime} catalogue={catalogue}/></QueryClientProvider>);
 await screen.findByText('Open');
 fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0.400001'}});
 await screen.findByRole('region',{name:'Purchase summary'});
 return {submit,runtime};
}
test('sign_refuses_changed_fingerprint',()=>{
 const signed=vi.fn(async()=>{}),ui=render(<ReviewPanel review={review} currentFingerprint={review.fingerprint} onSign={signed}/>);openReview();
 ui.rerender(<ReviewPanel review={review} currentFingerprint={'b'.repeat(64)} onSign={signed}/>);fireEvent.click(tradeCta());expect(signed).not.toHaveBeenCalled();expect((tradeCta() as HTMLButtonElement).disabled).toBe(true);
});
test('draft_change_invalidates_review',async()=>{await appQuote();fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0.500001'}});expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();});
test('double_submit_is_refused',async()=>{const pending=deferred<void>(),signed=vi.fn(()=>pending.promise);render(<ReviewPanel review={review} currentFingerprint={review.fingerprint} onSign={signed}/>);const button=openReview();fireEvent.click(button);fireEvent.click(button);expect(signed).toHaveBeenCalledTimes(1);await act(async()=>pending.resolve());});
const rejectedReviews:Record<string,Partial<ReviewSnapshot>>={gross_zero:{gross:0n,fee:0n,net:0n},unknown_fee:{solFee:null},unknown_rent:{rent:null},unknown_total:{solTotal:null},unknown_cap:{solCap:null},unknown_balance:{payerLamports:null},negative_fee:{solFee:-1n},overflow_fee:{solFee:1n<<64n},negative_rent:{rent:-1n},overflow_rent:{rent:1n<<64n},negative_total:{solTotal:-1n},overflow_total:{solTotal:1n<<64n},negative_cap:{solCap:-1n},overflow_cap:{solCap:1n<<64n},negative_balance:{payerLamports:-1n},overflow_balance:{payerLamports:1n<<64n},malformed_sol:{solFee:5000 as never},sol_sum:{solTotal:5001n,solCap:5001n},sol_cap:{solCap:5001n},sol_balance:{payerLamports:4999n},fee_net_sum:{net:396001n},minimum_shares:{minShares:review.quotedShares+1n},fingerprint:{fingerprint:'b'.repeat(64)}};
test.each(Object.entries(rejectedReviews))('review_admission_rejects_each_condition: %s',(name,delta)=>{const signed=vi.fn(async()=>{});render(<ReviewPanel review={{...review,...delta}} currentFingerprint={review.fingerprint} onSign={signed}/>);const button=openReview();expect(button.disabled,name).toBe(true);fireEvent.click(button);expect(signed).not.toHaveBeenCalled();});
test('unknown_mandatory_debit_blocks_sign',async()=>{const {submit}=await appQuote({solFee:null});const button=openReview();expect(button.disabled).toBe(true);fireEvent.click(button);expect(submit).not.toHaveBeenCalled();});
test.each<[string,Partial<ReviewSnapshot>]>([['gross',{gross:500001n,net:496000n}],['outcome',{outcomeLabel:'different outcome'}],['tolerance',{toleranceBps:500}],['referrer',{referrer:'11111111111111111111111111111111'}]])('sign_refuses_draft_review_mismatch: %s',async(_name,delta)=>{const {submit}=await appQuote(delta);const button=openReview();fireEvent.click(button);await waitFor(()=>expect(screen.getByRole('alert').textContent).toContain('changed'));expect(submit).not.toHaveBeenCalled();});
test('same_fingerprint_changed_summary_cannot_sign',()=>{const signed=vi.fn(async()=>{}),ui=render(<ReviewPanel review={review} currentFingerprint={review.fingerprint} onSign={signed}/>);openReview();ui.rerender(<ReviewPanel review={{...review,gross:500001n,net:496000n}} currentFingerprint={review.fingerprint} onSign={signed}/>);const button=tradeCta() as HTMLButtonElement;expect(button.disabled).toBe(true);fireEvent.click(button);expect(signed).not.toHaveBeenCalled();});
test('same_fingerprint_changed_referrer_cannot_sign_displayed_summary',()=>{const first={...review,referrer:'11111111111111111111111111111111'},signed=vi.fn(async()=>{}),ui=render(<ReviewPanel review={first} currentFingerprint={review.fingerprint} onSign={signed}/>);openReview();expect(screen.getByText(`Referrer: ${first.referrer}`)).toBeTruthy();ui.rerender(<ReviewPanel review={{...first,referrer:'So11111111111111111111111111111111111111112'}} currentFingerprint={review.fingerprint} onSign={signed}/>);const button=tradeCta() as HTMLButtonElement;expect(button.disabled).toBe(true);fireEvent.click(button);expect(signed).not.toHaveBeenCalled();});
test('first_rendered_summary_cannot_be_replaced_before_dialog_opens',()=>{const signed=vi.fn(async()=>{}),ui=render(<ReviewPanel review={review} currentFingerprint={review.fingerprint} onSign={signed}/>);ui.rerender(<ReviewPanel review={{...review,gross:500001n,net:496000n}} currentFingerprint={review.fingerprint} onSign={signed}/>);expect(openReview().disabled).toBe(true);expect(signed).not.toHaveBeenCalled();});
test.each(Object.entries(rejectedReviews))('pure_review_admission_rejects_each_condition: %s',(_name,delta)=>{expect(admitReview({...review,...delta},{...review,...delta},review.fingerprint)).toBe(false);});
test('pure_review_admission_requires_exact_displayed_snapshot',()=>{expect(admitReview(review,review,review.fingerprint)).toBe(true);expect(admitReview(review,null,review.fingerprint)).toBe(false);expect(admitReview({...review,referrer:'changed'},review,review.fingerprint)).toBe(false);});
test('displayed_snapshot_retains_first_render_per_fingerprint_across_null_and_new_fingerprint',()=>{
 const hook=renderHook(({value}:{value:ReviewSnapshot|null})=>useDisplayedSnapshot(value),{initialProps:{value:review as ReviewSnapshot|null}}),first=hook.result.current;
 expect(Object.isFrozen(first)).toBe(true);hook.rerender({value:{...review,gross:500001n}});expect(hook.result.current).toBe(first);
 const next={...review,fingerprint:'b'.repeat(64)};hook.rerender({value:next});expect(hook.result.current).toEqual(next);hook.rerender({value:null});expect(hook.result.current).toBeNull();const changed={...review,gross:500001n};hook.rerender({value:changed});expect(hook.result.current).toBe(first);expect(hook.result.current?.gross).toBe(400001n);expect(admitReview(changed,hook.result.current,review.fingerprint)).toBe(false);
});
test.each(['null','another_fingerprint'] as const)('displayed_snapshot_cannot_recapture_altered_fingerprint_after_%s',interruption=>{
 const referred={...review,referrer:'11111111111111111111111111111111',cashback:1234n};
 const hook=renderHook(({value}:{value:ReviewSnapshot|null})=>useDisplayedSnapshot(value),{initialProps:{value:referred as ReviewSnapshot|null}}),first=hook.result.current;
 expect(Object.isFrozen(first)).toBe(true);expect(admitReview(referred,first,referred.fingerprint)).toBe(true);
 const next=interruption==='null'?null:{...referred,fingerprint:'b'.repeat(64)};hook.rerender({value:next});expect(hook.result.current).toEqual(next);
 const changed={...referred,cashback:1235n};hook.rerender({value:changed});expect(hook.result.current).toBe(first);expect(admitReview(changed,hook.result.current,referred.fingerprint)).toBe(false);
});
test('pure_review_admission_requires_exact_authenticated_cashback_snapshot',()=>{
 const referred={...review,referrer:'11111111111111111111111111111111',cashback:1234n};expect(admitReview(referred,referred,referred.fingerprint)).toBe(true);expect(admitReview({...referred,cashback:1235n},referred,referred.fingerprint)).toBe(false);
});
test('unknown_offers_only_check_status',async()=>{const tracked=vi.fn(async()=>{});render(<OperationList records={[operationFixture('confirmed',true)]} onTrack={tracked}/>);expect(screen.getAllByRole('button').map(button=>button.textContent)).toEqual(['Check status']);fireEvent.click(screen.getByRole('button',{name:'Check status'}));await waitFor(()=>expect(tracked).toHaveBeenCalledTimes(1));expect(tracked).toHaveBeenCalledWith('synthetic-operation');});

const recipient=address('11111111111111111111111111111111');
function referralDraft(amount=10_000_000n):ClaimDraft{return {kind:'claim_referral',recipient,amount};}
test('referral_predicate_rejects_atomic_overflow_without_consumer_parser',()=>{expect(referralClaimEnabled({status:'ready',referralBalance:1n<<64n},referralDraft(1n<<64n))).toBe(false);});
const referralCases:[string,AppClaims['status'],bigint|null,ClaimDraft|null,boolean][]=[
 ['loading','loading',10_000_000n,referralDraft(),false],['unavailable Position with known ledger','unavailable',10_000_000n,referralDraft(),true],['unavailable Position without ledger','unavailable',null,referralDraft(),false],['settled','settled',10_000_000n,referralDraft(),true],['ready','ready',10_000_000n,referralDraft(),true],['balance unknown','ready',null,referralDraft(),false],['balance too low','ready',9_999_999n,referralDraft(),false],['amount below minimum','ready',10_000_000n,referralDraft(9_999_999n),false],['amount over balance','ready',10_000_000n,referralDraft(10_000_001n),false],['draft missing','ready',10_000_000n,null,false],['recipient invalid','ready',10_000_000n,{kind:'claim_referral',recipient:'invalid' as never,amount:10_000_000n},false],['amount malformed','ready',10_000_000n,{kind:'claim_referral',recipient,amount:10 as never},false],['settlement draft','ready',10_000_000n,{kind:'settle_position',market:recipient},false]
];
test.each(referralCases)('referral_predicate_is_single_owner: %s',async(_name,status,referralBalance,draft,enabled)=>{
 const prepare=vi.fn(async()=>{throw Error('Synthetic preparation reached');});
 const runtime={invalidate:()=>{},prepare,list:async()=>[],track:async()=>operationFixture(),read:()=>null} as unknown as ClaimRuntime;
 const claims:AppClaims={runtime,status,referralBalance,pendingUnswept:null,market:recipient,marketId:'a'.repeat(64)};
 expect(referralClaimEnabled(claims,draft)).toBe(enabled);
 const flow=renderHook(()=>useClaimFlow({claims,getSettlementMatches:()=>false,journal:{source:runtime,getGeneration:()=>1,setRecords:()=>{},setError:()=>{}}}));
 if(draft){await expect(flow.result.current.prepareClaim(draft)).rejects.toThrow(enabled?'Synthetic preparation reached':'Claim is unverified');expect(prepare).toHaveBeenCalledTimes(enabled?1:0);}
 if(draft?.kind==='claim_referral'&&typeof draft.amount==='bigint'){
  render(<ClaimPanel status={status} referralBalance={referralBalance} onPrepare={async()=>{}}/>);
  fireEvent.change(screen.getByLabelText('Recipient token account'),{target:{value:draft.recipient}});fireEvent.change(screen.getByLabelText('Referral amount, USDC'),{target:{value:(Number(draft.amount)/1e6).toFixed(6)}});
  expect((screen.getByRole('button',{name:'Review referral'}) as HTMLButtonElement).disabled).toBe(!enabled);
 }
});
async function purchaseHook(overrides:Partial<PurchaseRuntime>={}){
 const terms=(await import('@flashpoint/client')).verifyNativeTerms;
 const row=nativeProjection.markets[0]!,verified=await terms(row),chain=simulatedChain(verified),submit=vi.fn(async()=>operationFixture('reserved'));
 const runtime:PurchaseRuntime={invalidate:vi.fn(),getChain:async()=>chain,quote:async(draft,current)=>simulatedQuote(draft,current),submit,list:async()=>[],track:async()=>{},...overrides};
 let generation=1,admissionReason:string|null=null;
 const ingress={current:{admissionReady:()=>true}},draft={gross:400001n,outcome:0,toleranceBps:200,referrer:null};
 const hook=renderHook(()=>usePurchaseFlow({runtime,journal:runtime,chain,terms:verified,attribution:{referrer:null,error:null},getGeneration:()=>generation,getAdmissionReason:()=>admissionReason,ingressReady:()=>ingress.current.admissionReady()}));
 await act(async()=>hook.result.current.quote(draft));
 return {hook,runtime,submit,draft,setGeneration:(value:number)=>{generation=value;},setReason:(value:string|null)=>{admissionReason=value;},ingress};
}
test('flow_sign_refuses_same_fingerprint_altered_summary_before_submit',async()=>{const {hook,submit}=await purchaseHook();const captured=hook.result.current.displayed!;await expect(hook.result.current.sign({...captured,gross:500001n,net:496000n})).rejects.toThrow('changed');expect(submit).not.toHaveBeenCalled();});
test('flow_double_submit_is_refused_before_second_runtime_submit',async()=>{const pending=deferred<ReturnType<typeof operationFixture>>(),submit=vi.fn(()=>pending.promise),{hook}=await purchaseHook({submit});const captured=hook.result.current.displayed!;let first!:Promise<void>;act(()=>{first=hook.result.current.sign(captured);});await expect(hook.result.current.sign(captured)).rejects.toThrow('changed');expect(submit).toHaveBeenCalledTimes(1);await act(async()=>{pending.resolve(operationFixture('reserved'));await first;});});
test('flow_draft_change_invalidates_current_review_synchronously',async()=>{const {hook,submit}=await purchaseHook();const captured=hook.result.current.displayed!;act(()=>hook.result.current.invalidate());expect(hook.result.current.review).toBeNull();expect(hook.result.current.displayed).toBeNull();await expect(hook.result.current.sign(captured)).rejects.toThrow('changed');expect(submit).not.toHaveBeenCalled();});
test('flow_sign_rechecks_App_readiness_predicates_before_submit',async()=>{const {hook,submit,setReason,ingress}=await purchaseHook();const captured=hook.result.current.displayed!;setReason('source unavailable');await expect(hook.result.current.sign(captured)).rejects.toThrow('changed');setReason(null);ingress.current.admissionReady=()=>false;await expect(hook.result.current.sign(captured)).rejects.toThrow('changed');expect(submit).not.toHaveBeenCalled();});
test('flow_unknown_mandatory_debit_blocks_direct_sign',async()=>{const {hook,submit}=await purchaseHook({quote:async(draft,chain)=>{const q=simulatedQuote(draft,chain);return {...q,review:{...q.review,solCap:null}};}});await expect(hook.result.current.sign(hook.result.current.displayed!)).rejects.toThrow('changed');expect(submit).not.toHaveBeenCalled();});
test('flow_mutated_producer_summary_cannot_sign_original_displayed_summary',async()=>{const {hook,submit}=await purchaseHook(),captured=hook.result.current.displayed!;Object.assign(hook.result.current.review!.review,{gross:500001n,net:496000n});await expect(hook.result.current.sign(captured)).rejects.toThrow('changed');expect(submit).not.toHaveBeenCalled();});
test('flow_late_quote_keeps_App_generation_fence',async()=>{const pending=deferred<Awaited<ReturnType<PurchaseRuntime['quote']>>>(),{hook,runtime,draft,setGeneration}=await purchaseHook(),current=hook.result.current.review!;Object.assign(runtime,{quote:()=>pending.promise});let quote!:Promise<void>;act(()=>{quote=hook.result.current.quote(draft);});const refused=expect(quote).rejects.toThrow(/changed/i);setGeneration(2);act(()=>hook.result.current.invalidate());await act(async()=>{pending.resolve(current);await refused;});expect(hook.result.current.review).toBeNull();});
