import React from 'react';
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MarketView, type MarketPresentation } from '../src/markets/market-view';
import { MoneyValue } from '../src/components/money-value';
import { AppShell } from '../src/components/app-shell';
import { DataState } from '../src/components/data-state';
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();history.replaceState(null,'','/');localStorage.clear();});
const model: MarketPresentation = {id:'91',question:'Will Participant 2 equalize before the end of the current half?',participants:['Participant 1','Participant 2'],score:[1,0],period:'Half 1',rules:'Current half only',outcomes:[{index:0,label:'Yes'},{index:1,label:'No'}],status:'OPEN',sourceLabel:'Local archive',asOf:'2026-10-03T10:00:00Z',termsKnown:true,freshness:'fresh',admissionReason:null};
describe('pure sports presentation', () => {
  test('market identity belongs to details and the question precedes its opening score',()=>{
    render(<MarketView model={model}/>);
    const question=screen.getByRole('heading',{name:model.question}),score=screen.getByLabelText('Score at opening');
    expect(question.compareDocumentPosition(score)&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByText(model.id).closest('details')).toBeTruthy();
    expect(screen.getByText('Market ID').tagName).toBe('DT');
    expect(screen.getByText('Rules & market details').closest('details')?.hasAttribute('open')).toBe(false);
  });

  test.each([2,3,8])('keeps immutable K%i outcome order and full context', k => {
    const outcomes = Array.from({length:k},(_,index)=>({index,label:`Outcome ${k-index}`}));
    render(<MarketView model={{...model,outcomes}}><button>Review purchase</button></MarketView>);
    expect(screen.getByRole('heading',{name:model.question})).toBeTruthy();
    expect(screen.getAllByTestId('outcome-label').map(el=>el.textContent)).toEqual(outcomes.map(o=>o.label));
    for (const value of [model.period,model.rules,model.sourceLabel,model.asOf]) expect(screen.getByText(value)).toBeTruthy();
    expect(screen.getByLabelText('Score at opening').textContent).toContain('1 : 0');
    expect(screen.getByRole('button',{name:'Review purchase'})).toBeTruthy();
  });
  test('unknown has explanation and distinct score and price without fabricating OPEN',()=>{
    render(<MarketView model={{...model,status:'UNKNOWN',score:null,termsKnown:false,freshness:'unknown',admissionReason:'Unknown terms'}}/>);
    expect(screen.getByText('Unknown terms')).toBeTruthy();
    expect(screen.getByLabelText('Score at opening').textContent).toContain('unknown');
    expect(screen.getByRole('button',{name:'Purchase unavailable'}).hasAttribute('disabled')).toBe(true);
    expect(screen.queryByText('OPEN')).toBeNull();
    expect(screen.getByLabelText('Share price').textContent).toContain('unknown');
  });
  test('stale label never changes the passed status',()=>{
    render(<MarketView model={{...model,status:'HALTED',freshness:'stale'}}/>);
    expect(screen.getByText('HALTED')).toBeTruthy(); expect(screen.getByText('Stale data')).toBeTruthy();
    expect(screen.queryByText('OPEN')).toBeNull();
  });
  test('exact money is separate from unknown, units and Q64 rational',()=>{
    render(<><MoneyValue amount={9_007_199_254_740_993n} unit="USDC" label="Amount"/><MoneyValue amount={1_000_000_001n} unit="SOL"/><MoneyValue amount={1n} unit="shares"/><MoneyValue amount={null} unit="USDC" label="Fee"/><MoneyValue amount={0n} unit="USDC" label="Zero"/></>);
    expect(screen.getByLabelText('Amount').textContent).toBe('9,007,199,254.740993 USDC');
    expect(screen.getByText('1.000000001 SOL')).toBeTruthy();
    expect(screen.getByText('0.0000000000000000000542101086242752217003726400434970855712890625 shares')).toBeTruthy();
    expect(screen.getByLabelText('Fee').textContent).toBe('unknown USDC');
    expect(screen.getByLabelText('Zero').textContent).toBe('0.000000 USDC');
  });
  test('shell and data states expose accessible content',()=>{
    render(<AppShell walletSlot={<button>Wallet</button>}><DataState kind="error">Ошибка чтения</DataState><DataState kind="loading">Loading</DataState></AppShell>);
    expect(screen.getByRole('main')).toBeTruthy(); expect(screen.getByRole('alert').textContent).toBe('ERROR · Ошибка чтения');
    expect(screen.getByRole('status').textContent).toBe('LOADING · Loading');
    expect(screen.getByRole('button',{name:'Wallet'})).toBeTruthy();
  });
});

import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {verifyNativeTerms,type NativeTermsInput} from '@flashpoint/client';
import {App,type PurchaseRuntime} from '../src/app';
import {nativeProjection,simulatedChain,simulatedQuote} from './fixtures/synthetic-wallet';
import {operationFixture} from './fixtures/operations';
function deferred<T>(){let resolve!:(value:T)=>void,reject!:(reason:unknown)=>void;const promise=new Promise<T>((r,j)=>{resolve=r;reject=j;});return {promise,resolve,reject};}
let caseDeadline=0;
type Invocation<T>=Readonly<{invocationIndex:number;context:Readonly<{owner:object;args:readonly unknown[]}>;promise:Promise<T>}>;
type CompletionRecorder<Args extends unknown[],T>={calls:Invocation<T>[];call:(...args:Args)=>Promise<T>;next:()=>Promise<Invocation<T>>};
function completionRecorder<Args extends unknown[],T>(owner:object,original:(...args:Args)=>Promise<T>):CompletionRecorder<Args,T>{
 const calls:Invocation<T>[]=[],starts:{index:number;resolve:(call:Invocation<T>)=>void}[]=[];
 return {calls,call:(...args)=>{
  // Call the captured original once, preserving its receiver and exact promise.
  const promise=Reflect.apply(original,owner,args) as Promise<T>;
  const invocation=Object.freeze({invocationIndex:calls.length+1,context:Object.freeze({owner,args}),promise});calls.push(invocation);
  for(const start of starts)if(start.index===invocation.invocationIndex)start.resolve(invocation);
  return promise;
 },next:()=>{const start=deferred<Invocation<T>>();starts.push({index:calls.length+1,resolve:start.resolve});return start.promise;}};
}
type PurchaseCompletion=CompletionRecorder<Parameters<PurchaseRuntime['getChain']>,Awaited<ReturnType<PurchaseRuntime['getChain']>>>;
type ClaimCompletion=CompletionRecorder<Parameters<ClaimRuntime['prepare']>,Awaited<ReturnType<ClaimRuntime['prepare']>>>;
let purchaseCompletion:PurchaseCompletion|undefined,claimCompletion:ClaimCompletion|undefined;
beforeEach(()=>{caseDeadline=performance.now()+5_000;purchaseCompletion=undefined;claimCompletion=undefined;});
function remainingBudget(){const remaining=caseDeadline-performance.now();if(remaining<=0)throw Error('Existing 5s case budget exhausted');return remaining;}
async function actualCompletion<T>(promise:Promise<T>):Promise<T>{
 let timer:ReturnType<typeof setTimeout>|undefined;
 try{return await Promise.race([promise,new Promise<T>((_resolve,reject)=>{timer=setTimeout(()=>reject(Error('Actual completion exceeded existing 5s case budget')),remainingBudget());})]);}
 finally{if(timer!==undefined)clearTimeout(timer);}
}
async function discoverCompletion<T>(read:()=>T|undefined):Promise<T>{
 for(;;){const value=read();if(value!==undefined)return value;const turn=Math.min(5,remainingBudget());await act(async()=>{await new Promise<void>(resolve=>setTimeout(resolve,turn));});}
}
function purchaseRecordings(){
 const cache=new WeakMap<PurchaseRuntime,{runtime:PurchaseRuntime;recorder:PurchaseCompletion}>();
 return (original:PurchaseRuntime)=>{let entry=cache.get(original);if(!entry){const recorder=completionRecorder(original,original.getChain);entry={runtime:{...original,getChain:recorder.call},recorder};cache.set(original,entry);cache.set(entry.runtime,entry);}purchaseCompletion=entry.recorder;return entry.runtime;};
}
function consumer(overrides:Partial<PurchaseRuntime>={},gcTime=0){
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime}}});
 const original:PurchaseRuntime={invalidate:vi.fn(),getChain:async terms=>simulatedChain(terms),quote:async(draft,chain)=>simulatedQuote(draft,chain),submit:vi.fn(),list:async()=>[operationFixture('confirmed',true)],track:async()=>{},...overrides};
 const runtime=purchaseRecordings()(original);
 vi.stubGlobal('fetch',vi.fn(async()=>new Response(JSON.stringify(nativeProjection),{headers:{'content-type':'application/json'}})));
 const ui=render(<QueryClientProvider client={client}><App endpoint="http://127.0.0.1:4173" runtime={runtime}/></QueryClientProvider>);
 return {client,runtime,ui};
}
function tradeCta(){return screen.getByRole('region',{name:'Purchase',hidden:true}).querySelector<HTMLButtonElement>('button.glass-cta')!;}
function buyButton(){return tradeCta();}
function nativeSlippage(){
 fireEvent.click(screen.getByRole('button',{name:'Trade settings'}));
 const dialog=screen.getByRole('dialog',{name:'Trade settings'});
 fireEvent.change(within(dialog).getByRole('textbox',{name:'Custom max slippage (%)'}),{target:{value:'2'}});
 fireEvent.click(within(dialog).getByRole('button',{name:'Done'}));
}
async function ready(locked=false){
 // Short act turns allow App's terms verification to schedule its passive chain effect.
 // Await only the captured first invocation; later deliberately blocked reads stay blocked.
 const first=await discoverCompletion(()=>purchaseCompletion?.calls[0]);await act(async()=>{await actualCompletion(first.promise);});
 await screen.findByText('Open');
 expect(screen.getByRole('textbox',{name:'Amount USDC'}).hasAttribute('disabled')).toBe(locked);
}
// FP-060 Done-when 3 and 6: the real route carries no MODEL label, scripted data, Follow or NOW ×, and no price reads as a percentage.
test('actual App real route shows no MODEL labels, Follow, NOW × or percent prices',async()=>{
 consumer();await ready();
 const text=document.body.textContent!;
 for(const label of [/MODEL/,/TEST USDC/,/FICTIONAL TRADERS/i,/PROTOTYPE DATA/i,/NOW ×/])expect(text).not.toMatch(label);
 expect(screen.queryByRole('switch',{name:'Follow new markets'})).toBeNull();
 expect(document.querySelector('[data-time-control]')).toBeNull();expect(document.querySelector('.market-screen[data-live-layout]')).not.toBeNull();
 const prices=[...document.querySelectorAll('.ticket-outcome-price')];expect(prices.length).toBeGreaterThan(0);
 for(const price of prices)expect(price.textContent).not.toMatch(/%/);
});
test('actual App API ticks preserve draft outcome focus and unchanged review',async()=>{
 const {client,runtime}=consumer();await ready();
 const firstAdmission=await purchaseCompletion!.calls[0]!.promise;expect(firstAdmission.contextSlot).toBe(42n);expect(firstAdmission.terms.marketId).toBe(nativeProjection.markets[0]!.market_id);
 const amount=screen.getByRole('textbox',{name:'Amount USDC'});fireEvent.change(amount,{target:{value:'0.400001'}});fireEvent.click(screen.getByRole('radio',{name:'Team 2'}));
 await screen.findByRole('region',{name:'Purchase summary'});
 amount.focus();const radio=screen.getByRole('radio',{name:'Team 2'});
 vi.mocked(runtime.invalidate).mockClear();await act(async()=>{client.setQueryData(['markets','http://127.0.0.1:4173'],{...nativeProjection,context_slot:'43'});});
 await ready();expect(screen.getByRole('region',{name:'Purchase summary'})).toBeTruthy();expect(screen.getByRole('radio',{name:'Team 2'})).toBe(radio);expect(radio.getAttribute('aria-checked')).toBe('true');expect((amount as HTMLInputElement).value).toBe('0.400001');expect(document.activeElement).toBe(amount);expect(runtime.submit).not.toHaveBeenCalled();expect(runtime.invalidate).not.toHaveBeenCalled();
});
test('actual App late quote cannot restore review after draft change',async()=>{
 const pending=deferred<Awaited<ReturnType<PurchaseRuntime['quote']>>>();let answer!:Awaited<ReturnType<PurchaseRuntime['quote']>>;
 consumer({quote:async(draft,chain)=>{answer=simulatedQuote(draft,chain);return pending.promise;}});await ready();
 const amount=screen.getByRole('textbox',{name:'Amount USDC'});fireEvent.change(amount,{target:{value:'0.400001'}});await waitFor(()=>expect(answer).toBeDefined());fireEvent.change(amount,{target:{value:'0.500001'}});
 await act(async()=>pending.resolve(answer));expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();
});
test('actual App ignores old chain after market switch and preserves journal on outage',async()=>{
 const old=deferred<ReturnType<typeof simulatedChain>>();
 const {client}=consumer({getChain:async terms=>terms.marketId===nativeProjection.markets[0]!.market_id?old.promise:simulatedChain(terms,1)});
 await screen.findByRole('radio',{name:'Team 1'});fireEvent.click(await screen.findByRole('link',{name:/^Will Team 2 equalize before half-time\?/},{timeout:remainingBudget()}));await screen.findByRole('radio',{name:'Yes'});
 await act(async()=>old.resolve(simulatedChain(await verifyNativeTerms(nativeProjection.markets[0]!))));
 expect(screen.queryByText('Open')).toBeNull();expect(tradeCta().hasAttribute('disabled')).toBe(true);
 vi.stubGlobal('fetch',vi.fn(async()=>{throw Error('synthetic outage');}));await act(async()=>{await client.refetchQueries({queryKey:['markets','http://127.0.0.1:4173']});});
 await screen.findByText("Can't load markets right now. Your activity is kept.");fireEvent.click(screen.getByRole('button',{name:'Activity'}));fireEvent.click(within(screen.getByRole('region',{name:'Operations'})).getByText('Transaction details'));expect(screen.getByLabelText('State').textContent).toBe('UNKNOWN');fireEvent.click(within(screen.getByRole('dialog',{name:'Activity'})).getByRole('button',{name:'Close'}));expect(screen.queryByText('Open')).toBeNull();expect(screen.queryByRole('region',{name:'Live hub'})).toBeNull();
});

test('actual App changed economic context invalidates review; outage keeps admitted chain',async()=>{
 let status=0;const {client,runtime}=consumer({getChain:async terms=>simulatedChain(terms,status)});await ready();
 fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0.400001'}});await screen.findByRole('region',{name:'Purchase summary'});
 vi.stubGlobal('fetch',vi.fn(async()=>{throw Error('synthetic outage');}));await act(async()=>{await client.refetchQueries({queryKey:['markets','http://127.0.0.1:4173']});});await screen.findByText("Can't load markets right now. Your activity is kept.");expect(screen.getByText('Open')).toBeTruthy();expect(screen.getByRole('region',{name:'Purchase summary',hidden:true})).toBeTruthy();expect(screen.queryByRole('region',{name:'Live hub'})).toBeNull();
 status=1;await act(async()=>{client.setQueryData(['markets','http://127.0.0.1:4173'],{...nativeProjection,context_slot:'44'});});await waitFor(()=>expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull());expect(screen.queryByText('Open')).toBeNull();expect(runtime.submit).not.toHaveBeenCalled();
});
test('actual App ignores late review from prior market',async()=>{
 const pending=deferred<Awaited<ReturnType<PurchaseRuntime['quote']>>>();let answer!:Awaited<ReturnType<PurchaseRuntime['quote']>>;
 consumer({quote:async(draft,chain)=>{answer=simulatedQuote(draft,chain);return pending.promise;}});await ready();fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0.400001'}});await waitFor(()=>expect(answer).toBeDefined());fireEvent.click(screen.getByRole('link',{name:/^Will Team 2 equalize before half-time\?/}));await screen.findByRole('radio',{name:'Yes'});await act(async()=>pending.resolve(answer));expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();expect(screen.queryByRole('radio',{name:'Team 1'})).toBeNull();
});

test.each(['status','epoch','genesis','sourceHealthy','terms','refusal'] as const)('actual App withdraws runtime admission on changed %s',async change=>{
 let changed=false;const {client,runtime}=consumer({getChain:async terms=>{if(changed&&change==='refusal')throw Error('synthetic chain refusal');const chain=simulatedChain(terms);if(!changed)return chain;return {...chain,...(change==='status'?{status:1}:change==='epoch'?{epoch:1}:change==='genesis'?{genesis:'changed'}:change==='sourceHealthy'?{sourceHealthy:false}:{terms:{...terms,termsHash:'f'.repeat(64)}})};}});await ready();
 fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0.400001'}});await screen.findByRole('region',{name:'Purchase summary'});vi.mocked(runtime.invalidate).mockClear();changed=true;
 await act(async()=>{client.setQueryData(['markets','http://127.0.0.1:4173'],{...nativeProjection,context_slot:'44'});});await waitFor(()=>expect(runtime.invalidate).toHaveBeenCalled());expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();expect(runtime.submit).not.toHaveBeenCalled();
});
test('actual App invalidates runtime synchronously on draft and market selection then cleanup',async()=>{
 const {runtime,ui}=consumer();await ready();vi.mocked(runtime.invalidate).mockClear();fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0.400001'}});expect(runtime.invalidate).toHaveBeenCalled();
 vi.mocked(runtime.invalidate).mockClear();fireEvent.click(screen.getByRole('link',{name:/^Will Team 2 equalize before half-time\?/}));expect(runtime.invalidate).toHaveBeenCalled();await screen.findByRole('radio',{name:'Yes'});vi.mocked(runtime.invalidate).mockClear();ui.unmount();expect(runtime.invalidate).toHaveBeenCalled();
});

import {webcrypto} from 'node:crypto';
import {nativeRuntimeFixture} from './fixtures/synthetic-wallet';
import {claimFixture,claimKey} from './fixtures/positions';
import type {ClaimRuntime,ClaimDraft} from '../src/claims/claim-runtime';
test.each([false,true])('actual_App_PurchaseRuntime_pending_valid_RAM_wallet_fresh_sourceHealthy_%s',async healthy=>{
 vi.stubGlobal('crypto',webcrypto);const terms=await verifyNativeTerms(nativeProjection.markets[0]!),f=await nativeRuntimeFixture(true,{terms});
 const pending=deferred<void>();f.waitSign(pending.promise);let settled=false,error:unknown;
 const quotes=completionRecorder(f.runtime,f.runtime.quote);
 const runtime:PurchaseRuntime={...f.runtime,quote:quotes.call,submit:async(...args)=>{try{return await f.runtime.submit(...args);}catch(e){error=e;throw e;}finally{settled=true;}}};
 const {client}=consumer(runtime);await ready();nativeSlippage();
 const quoteStarted=quotes.next();fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0.000100'}});
 const quoteInvocation=await actualCompletion(quoteStarted);await act(async()=>{await actualCompletion(quoteInvocation.promise);});
 expect(quoteInvocation.context.args[0]).toEqual({gross:100n,outcome:0,toleranceBps:200,referrer:null});
 await screen.findByRole('region',{name:'Purchase summary'},{timeout:remainingBudget()});fireEvent.click(buyButton());await waitFor(()=>expect(f.counts().signs).toBe(1));
 f.setLive({...f.chain,sourceHealthy:healthy,contextSlot:11n});await act(async()=>{client.setQueryData(['markets','http://127.0.0.1:4173'],{...nativeProjection,context_slot:'44'});});
 if(!healthy)await waitFor(()=>expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull());else expect(screen.getByRole('region',{name:'Purchase summary'})).toBeTruthy();
 await act(async()=>pending.resolve());await waitFor(()=>expect(settled).toBe(true));
 expect(f.effects()).toEqual(healthy?{commits:1,sends:1}:{commits:0,sends:0});expect(error===undefined).toBe(healthy);const record=[...f.rows.values()][0]!;expect(record.state).toBe(healthy?'RPCaccepted':'reserved');expect(record.packet===null).toBe(!healthy);
});

const marketQueryKey=['markets','http://127.0.0.1:4173'] as const;
async function requestReview(amount='0.400001'){
 if(amount==='0.000100')nativeSlippage();
 fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:amount}});

 await screen.findByRole('region',{name:'Purchase summary'}, {timeout:remainingBudget()});
}
async function restCompletion(client:QueryClient,outage=false){
 const retained=client.getQueryData(marketQueryKey);
 vi.stubGlobal('fetch',vi.fn(async()=>{if(outage)throw Error('synthetic REST outage');return new Response(JSON.stringify(nativeProjection),{headers:{'content-type':'application/json'}});}));
 await act(async()=>{await client.refetchQueries({queryKey:marketQueryKey,exact:true});});
 expect(client.getQueryData(marketQueryKey)).toBe(retained);
}

test.each([
 ['success','unhealthy'],['success','refusal'],['error','unhealthy'],['error','refusal'],
] as const)('actual pending valid RAM wallet is withdrawn after identical REST %s and direct %s',async(completion,answer)=>{
 vi.stubGlobal('crypto',webcrypto);
 const terms=await verifyNativeTerms(nativeProjection.markets[0]!),f=await nativeRuntimeFixture(true,{terms});
 const pending=deferred<void>();f.waitSign(pending.promise);
 let changed=false,observations=0,settled=false,error:unknown;
 const runtime:PurchaseRuntime={...f.runtime,getChain:async t=>{try{if(changed&&answer==='refusal')throw Error('synthetic direct refusal');return await f.runtime.getChain(t);}finally{observations++;}},submit:async(...args)=>{try{return await f.runtime.submit(...args);}catch(e){error=e;throw e;}finally{settled=true;}}};
 const {client}=consumer(runtime);await ready();await requestReview('0.000100');
 fireEvent.click(buyButton());
 await waitFor(()=>expect(f.counts().signs).toBe(1));
 const before=observations;changed=true;if(answer==='unhealthy')f.setLive({...f.chain,sourceHealthy:false,contextSlot:11n});
 await restCompletion(client,completion==='error');
 // Release the real wallet even on old-source RED, so a missed refresh proves persist/send.
 let observed=false;
 try{await waitFor(()=>{expect(observations).toBeGreaterThan(before);expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();},{timeout:300});observed=true;}catch{}
 await act(async()=>pending.resolve());await waitFor(()=>expect(settled).toBe(true));
 expect(f.effects()).toEqual({commits:0,sends:0});expect(observed).toBe(true);expect(error).toBeDefined();
 expect(f.counts()).toEqual({signs:1,reserves:1});const record=[...f.rows.values()][0]!;expect(record.state).toBe('reserved');expect(record.packet).toBeNull();
});

test.each([false,true])('actual healthy identical REST completion preserves review DOM and completes one purchase; outage=%s',async outage=>{
 vi.stubGlobal('crypto',webcrypto);
 const terms=await verifyNativeTerms(nativeProjection.markets[0]!),f=await nativeRuntimeFixture(true,{terms});
 let observations=0,settled=false;
 const runtime:PurchaseRuntime={...f.runtime,getChain:async t=>{const result=await f.runtime.getChain(t);observations++;return result;},submit:async(...args)=>{try{return await f.runtime.submit(...args);}finally{settled=true;}}};
 const {client}=consumer(runtime);await ready();await requestReview('0.000100');
 const amount=screen.getByRole('textbox',{name:'Amount USDC'}),radio=screen.getByRole('radio',{name:'Team 1'}),review=screen.getByRole('region',{name:'Purchase summary'});
 amount.focus();const before=observations;await restCompletion(client,outage);await waitFor(()=>expect(observations).toBeGreaterThan(before));
 if(outage){expect(review.closest('[hidden]')?.hasAttribute('inert')).toBe(true);expect(screen.queryByRole('region',{name:'Live hub'})).toBeNull();expect(screen.queryByRole('button',{name:/^Buy /})).toBeNull();await restCompletion(client);}
 expect(screen.getByRole('region',{name:'Purchase summary'})).toBe(review);expect(screen.getByRole('textbox',{name:'Amount USDC'})).toBe(amount);expect((amount as HTMLInputElement).value).toBe('0.000100');
 expect(screen.getByRole('radio',{name:'Team 1'})).toBe(radio);expect(radio.getAttribute('aria-checked')).toBe('true');expect(document.activeElement).toBe(amount);
 fireEvent.click(buyButton());await waitFor(()=>expect(settled).toBe(true));
 expect(f.counts()).toEqual({signs:1,reserves:1});expect(f.effects()).toEqual({commits:1,sends:1});expect([...f.rows.values()][0]!.state).toBe('RPCaccepted');
});

test.each(['success','refusal'] as const)('equal Date.now REST completions keep latest admission after older late %s',async answer=>{
 const older=deferred<ReturnType<typeof simulatedChain>>(),newer=deferred<ReturnType<typeof simulatedChain>>();let reads=0;
 const {client}=consumer({getChain:async terms=>{reads++;return reads===1?simulatedChain(terms):reads===2?older.promise:newer.promise;}});await ready();await requestReview();
 const terms=await verifyNativeTerms(nativeProjection.markets[0]!),fixedNow=Date.now();vi.spyOn(Date,'now').mockReturnValue(fixedNow);
 const retained=client.getQueryData(marketQueryKey);await restCompletion(client);await waitFor(()=>expect(reads).toBe(2));
 const firstTimestamp=client.getQueryState(marketQueryKey)!.dataUpdatedAt;await restCompletion(client);await waitFor(()=>expect(reads).toBe(3));
 expect(client.getQueryState(marketQueryKey)!.dataUpdatedAt).toBe(firstTimestamp);expect(client.getQueryData(marketQueryKey)).toBe(retained);
 await act(async()=>newer.resolve({...simulatedChain(terms),sourceHealthy:answer==='refusal'}));
 if(answer==='success')await waitFor(()=>expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull());else expect(screen.getByRole('region',{name:'Purchase summary'})).toBeTruthy();
 await act(async()=>{if(answer==='success')older.resolve(simulatedChain(terms));else older.reject(Error('synthetic older refusal'));});
 expect(tradeCta().hasAttribute('disabled')).toBe(answer==='success');
 expect(screen.queryByRole('region',{name:'Purchase summary'})===null).toBe(answer==='success');
});

test.each([
 ['market','success'],['market','refusal'],['runtime','success'],['runtime','refusal'],['unmount','success'],['unmount','refusal'],
] as const)('late direct refresh after %s discards %s',async(boundary,answer)=>{
 const pending=deferred<ReturnType<typeof simulatedChain>>();let reads=0;
 // Keep only the unmounted query alive until its post-unmount REST controls complete.
 const {client,runtime,ui}=consumer({getChain:async terms=>{reads++;return reads===2?pending.promise:simulatedChain(terms,terms.marketId===nativeProjection.markets[0]!.market_id?0:1);}},boundary==='unmount'?Infinity:0);
 try{
  await ready();await restCompletion(client);await waitFor(()=>expect(reads).toBe(2));
  const cache=client.getQueryCache(),query=cache.find({queryKey:marketQueryKey,exact:true})!,retained=client.getQueryData(marketQueryKey);
  if(boundary==='market'){fireEvent.click(screen.getByRole('link',{name:/^Will Team 2 equalize before half-time\?/}));await waitFor(()=>expect(screen.getByLabelText('Purchase market status').textContent).toBe('Paused'));}
  else if(boundary==='runtime'){const replacement:PurchaseRuntime={...runtime,getChain:async terms=>simulatedChain(terms,1)};ui.rerender(<QueryClientProvider client={client}><App endpoint={marketQueryKey[1]} runtime={replacement}/></QueryClientProvider>);await waitFor(()=>expect(screen.getByLabelText('Purchase market status').textContent).toBe('Paused'));}
  else ui.unmount();
  vi.mocked(runtime.invalidate).mockClear();
  const terms=await verifyNativeTerms(nativeProjection.markets[0]!);await act(async()=>{if(answer==='success')pending.resolve(simulatedChain(terms));else pending.reject(Error('synthetic late refusal'));});
  expect(runtime.invalidate).not.toHaveBeenCalled();if(boundary!=='unmount'){expect(screen.getByLabelText('Purchase market status').textContent).toBe('Paused');expect(document.querySelector('article.market-question .market-question-badge')?.textContent).toBe('PAUSED');expect(document.querySelector('article.market-question')?.textContent).not.toMatch(/\bOpen\b/);}
  const before=reads;
  if(boundary==='unmount'){
   expect(cache.find({queryKey:marketQueryKey,exact:true})).toBe(query);expect(query.getObserversCount()).toBe(0);expect(client.getQueryData(marketQueryKey)).toBe(retained);
   const completions:string[]=[];
   const unsubscribe=cache.subscribe(event=>{if(event.type==='updated'&&event.query===query&&(event.action.type==='success'||event.action.type==='error'))completions.push(event.action.type);});
   try{for(const outage of [false,true]){
    await restCompletion(client,outage);
    expect(completions).toEqual(outage?['success','error']:['success']);expect(cache.find({queryKey:marketQueryKey,exact:true})).toBe(query);expect(query.getObserversCount()).toBe(0);
    expect(reads).toBe(before);expect(runtime.invalidate).not.toHaveBeenCalled();
   }}finally{unsubscribe();}
  }else await restCompletion(client);
 }finally{if(boundary==='unmount')client.clear();}
});

test('only current query completion refreshes admission; fetch start and cancellation preserve review',async()=>{
 let reads=0;const {client,runtime}=consumer({getChain:async terms=>{reads++;return simulatedChain(terms);}});await ready();await requestReview();
 const review=screen.getByRole('region',{name:'Purchase summary'}),before=reads;vi.mocked(runtime.invalidate).mockClear();
 await act(async()=>{client.setQueryData(['markets',marketQueryKey[1],'foreign'],nativeProjection);client.setQueryData(['markets','http://127.0.0.1:9999'],nativeProjection);});
 expect(reads).toBe(before);expect(runtime.invalidate).not.toHaveBeenCalled();
 const pending=deferred<Response>();vi.stubGlobal('fetch',vi.fn(()=>pending.promise));
 let fetchResult!:Promise<void>;act(()=>{fetchResult=client.refetchQueries({queryKey:marketQueryKey,exact:true});});
 expect(reads).toBe(before);expect(screen.getByRole('region',{name:'Purchase summary'})).toBe(review);expect(runtime.invalidate).not.toHaveBeenCalled();
 await act(async()=>{await client.cancelQueries({queryKey:marketQueryKey,exact:true});await fetchResult;});
 expect(reads).toBe(before);expect(screen.getByRole('region',{name:'Purchase summary'})).toBe(review);
 await restCompletion(client);await waitFor(()=>expect(reads).toBe(before+1));expect(screen.getByRole('region',{name:'Purchase summary'})).toBe(review);
});

function nativeCatalogue():{-readonly [Key in keyof NativeTermsInput]:NativeTermsInput[Key]}[]{
 return structuredClone(nativeProjection.markets.map(({market_id,question_key,terms_hash,original_terms})=>({market_id,question_key,terms_hash,original_terms})));
}
function directConsumer(catalogue:readonly NativeTermsInput[],overrides:Partial<PurchaseRuntime>={}){
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 const runtime:PurchaseRuntime={invalidate:vi.fn(),getChain:vi.fn(async terms=>simulatedChain(terms)),quote:vi.fn(async(draft,chain)=>simulatedQuote(draft,chain)),submit:vi.fn(),list:async()=>[],track:async()=>{},...overrides};
 const fetch=vi.fn(async()=>{throw Error('Direct catalogue must not request REST');});vi.stubGlobal('fetch',fetch);
 const record=purchaseRecordings();
 const view=(rows:readonly NativeTermsInput[],ports=runtime)=><QueryClientProvider client={client}><App endpoint={null} runtime={record(ports)} {...{catalogue:rows}}/></QueryClientProvider>;
 const ui=render(view(catalogue));
 return {client,runtime,ui,fetch,replace:(rows:readonly NativeTermsInput[],ports=runtime)=>ui.rerender(view(rows,ports))};
}

test('native direct catalogue actual App buys once through the RAM wallet without REST',async()=>{
 vi.stubGlobal('crypto',webcrypto);const catalogue=nativeCatalogue(),terms=await verifyNativeTerms(catalogue[0]!,{mode:'direct'}),f=await nativeRuntimeFixture(true,{terms});
 let settled=false;const quote=vi.fn(f.runtime.quote),submit=vi.fn(async(...args:Parameters<PurchaseRuntime['submit']>)=>{try{return await f.runtime.submit(...args);}finally{settled=true;}});
 const {fetch}=directConsumer(catalogue,{...f.runtime,quote,submit});await ready();
 expect(screen.getAllByRole('article').map(row=>within(row).getByRole('heading'))).toHaveLength(catalogue.length);expect(screen.queryByText('Set a local read API to open markets.')).toBeNull();
 expect(screen.getByText('Open')).toBeTruthy();expect(screen.getByLabelText('Purchase market status').textContent).toBe('Open');await requestReview('0.000100');
 fireEvent.click(buyButton());await waitFor(()=>expect(settled).toBe(true));
 expect(quote).toHaveBeenCalledTimes(1);expect(submit).toHaveBeenCalledTimes(1);expect(f.counts()).toEqual({signs:1,reserves:1});expect(f.effects()).toEqual({commits:1,sends:1});
 const record=[...f.rows.values()][0]!;expect(record.state).toBe('RPCaccepted');expect(record.packet).not.toBeNull();expect(fetch).not.toHaveBeenCalled();
});

test.each([
 ['empty',()=>[]],['oversized',()=>Array.from({length:4097},()=>nativeCatalogue()[0]!)],
 ['duplicate',()=>{const rows=nativeCatalogue();return [...rows,structuredClone(rows[0]!)];}],
 ['full REST DTO',()=>structuredClone(nativeProjection.markets)],
 ['invalid unselected terms',()=>{const rows=nativeCatalogue();rows[1]!.terms_hash='f'.repeat(64);return rows;}],
] as const)('native direct catalogue %s refuses quote signing and send for the entire catalogue',async(_name,input)=>{
 vi.stubGlobal('crypto',webcrypto);const terms=await verifyNativeTerms(nativeCatalogue()[0]!,{mode:'direct'}),f=await nativeRuntimeFixture(true,{terms});
 const getChain=vi.fn(f.runtime.getChain),quote=vi.fn(f.runtime.quote),submit=vi.fn(f.runtime.submit);
 const {fetch}=directConsumer(input() as readonly NativeTermsInput[],{...f.runtime,getChain,quote,submit});
 await screen.findByText('Terms catalogue is unverified');fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC',hidden:true}),{target:{value:'0.000100'}});
 const button=tradeCta();expect(button.hasAttribute('disabled')).toBe(true);fireEvent.click(button);
 expect(screen.queryByText('Open')).toBeNull();expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();expect(getChain).not.toHaveBeenCalled();expect(quote).not.toHaveBeenCalled();expect(submit).not.toHaveBeenCalled();
 expect(f.counts()).toEqual({signs:0,reserves:0});expect(f.effects()).toEqual({commits:0,sends:0});expect(fetch).not.toHaveBeenCalled();
});

test('native direct catalogue unknown selected market refuses quote signing and send',async()=>{
 history.replaceState(null,'',`/markets/${'f'.repeat(64)}`);vi.stubGlobal('crypto',webcrypto);
 const catalogue=nativeCatalogue(),terms=await verifyNativeTerms(catalogue[0]!,{mode:'direct'}),f=await nativeRuntimeFixture(true,{terms}),getChain=vi.fn(f.runtime.getChain),quote=vi.fn(f.runtime.quote),submit=vi.fn(f.runtime.submit);
 const {fetch}=directConsumer(catalogue,{...f.runtime,getChain,quote,submit});await screen.findByText('Selected market is missing from the terms catalogue');
 expect(screen.getAllByRole('article',{hidden:true}).map(row=>within(row).getByRole('heading',{hidden:true}))).toHaveLength(catalogue.length);fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC',hidden:true}),{target:{value:'0.000100'}});
 const button=tradeCta();expect(button.hasAttribute('disabled')).toBe(true);fireEvent.click(button);
 expect(getChain).not.toHaveBeenCalled();expect(quote).not.toHaveBeenCalled();expect(submit).not.toHaveBeenCalled();expect(f.counts()).toEqual({signs:0,reserves:0});expect(f.effects()).toEqual({commits:0,sends:0});expect(fetch).not.toHaveBeenCalled();
});

test('native direct catalogue captures nested caller data synchronously before awaits',async()=>{
 const catalogue=nativeCatalogue(),expected=await verifyNativeTerms(catalogue[0]!,{mode:'direct'}),expectedOther=await verifyNativeTerms(catalogue[1]!,{mode:'direct'});
 const {replace,fetch}=directConsumer(catalogue);
 catalogue[0]!.original_terms.question.side=2;catalogue[0]!.original_terms.observed_birth_score[0]=99;catalogue[0]!.market_id='f'.repeat(64);
 catalogue[1]!.original_terms.question.side=1;catalogue[1]!.original_terms.observed_birth_score[1]=99;catalogue.push(structuredClone(catalogue[1]!));
 await ready();expect(screen.getByRole('heading',{name:expected.question,level:3,hidden:true})).toBeTruthy();expect(screen.getByLabelText('Score at opening').textContent).toContain(expected.score!.join(' : '));
 replace(catalogue);expect(screen.getAllByRole('article').map(row=>within(row).getByRole('heading'))).toHaveLength(2);fireEvent.click(screen.getByRole('link',{name:/^Will Team 2 equalize before half-time\?/}));await ready();
 expect(screen.getByRole('heading',{name:expectedOther.question,level:3,hidden:true})).toBeTruthy();expect(screen.getByLabelText('Score at opening').textContent).toContain(expectedOther.score!.join(' : '));
 expect(Object.isFrozen(catalogue)).toBe(false);expect(Object.isFrozen(catalogue[0]!.original_terms.question)).toBe(false);expect(fetch).not.toHaveBeenCalled();
});

test('native direct catalogue replacement with equal terms keys invalidates a pending actual RAM wallet',async()=>{
 vi.stubGlobal('crypto',webcrypto);const catalogue=nativeCatalogue(),terms=await verifyNativeTerms(catalogue[0]!,{mode:'direct'}),f=await nativeRuntimeFixture(true,{terms}),pending=deferred<void>();f.waitSign(pending.promise);
 let settled=false,error:unknown;const invalidate=vi.fn(()=>f.runtime.invalidate());
 const runtime:PurchaseRuntime={...f.runtime,invalidate,submit:async(...args)=>{try{return await f.runtime.submit(...args);}catch(e){error=e;throw e;}finally{settled=true;}}};
 const {replace,fetch}=directConsumer(catalogue,runtime);await ready();await requestReview('0.000100');fireEvent.click(buyButton());await waitFor(()=>expect(f.counts().signs).toBe(1));
 const replacement=structuredClone(catalogue);expect(replacement).toEqual(catalogue);expect(replacement).not.toBe(catalogue);invalidate.mockClear();replace(replacement);
 expect(invalidate).toHaveBeenCalled();expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();await ready(true);
 await act(async()=>pending.resolve());await waitFor(()=>expect(settled).toBe(true));expect(error).toBeDefined();expect(f.counts()).toEqual({signs:1,reserves:1});expect(f.effects()).toEqual({commits:0,sends:0});
 const record=[...f.rows.values()][0]!;expect(record.state).toBe('reserved');expect(record.packet).toBeNull();expect(fetch).not.toHaveBeenCalled();
});

test.each([
 ['catalogue','success'],['catalogue','refusal'],['market','success'],['market','refusal'],
 ['runtime','success'],['runtime','refusal'],['unmount','success'],['unmount','refusal'],
] as const)('native direct catalogue discards late chain %s boundary %s',async(boundary,answer)=>{
 const catalogue=nativeCatalogue(),pending=deferred<ReturnType<typeof simulatedChain>>();let reads=0;
 const {runtime,replace,ui,fetch}=directConsumer(catalogue,{getChain:async terms=>{reads++;return reads===1?pending.promise:simulatedChain(terms,1);}});
 await waitFor(()=>expect(reads).toBe(1));
 if(boundary==='catalogue')replace(structuredClone(catalogue));
 else if(boundary==='market')fireEvent.click(screen.getByRole('link',{name:/^Will Team 2 equalize before half-time\?/}));
 else if(boundary==='runtime')replace(catalogue,{...runtime,getChain:async terms=>simulatedChain(terms,1)});
 else ui.unmount();
 if(boundary!=='unmount')await screen.findByText('Paused');vi.mocked(runtime.invalidate).mockClear();
 const terms=await verifyNativeTerms(catalogue[0]!,{mode:'direct'});await act(async()=>{if(answer==='success')pending.resolve(simulatedChain(terms));else pending.reject(Error('Synthetic late direct refusal'));});
 expect(runtime.invalidate).not.toHaveBeenCalled();if(boundary!=='unmount'){expect(screen.getByText('Paused')).toBeTruthy();expect(screen.queryByText('Open')).toBeNull();expect(tradeCta().hasAttribute('disabled')).toBe(true);}
 expect(runtime.submit).not.toHaveBeenCalled();expect(fetch).not.toHaveBeenCalled();
});

test.each([
 ['catalogue','success'],['catalogue','refusal'],['market','success'],['market','refusal'],
 ['runtime','success'],['runtime','refusal'],['unmount','success'],['unmount','refusal'],
] as const)('native direct catalogue discards late quote %s boundary %s',async(boundary,answer)=>{
 const catalogue=nativeCatalogue(),pending=deferred<Awaited<ReturnType<PurchaseRuntime['quote']>>>();let result!:Awaited<ReturnType<PurchaseRuntime['quote']>>,changed=false;
 const {runtime,replace,ui,fetch}=directConsumer(catalogue,{getChain:async terms=>simulatedChain(terms,changed?1:0),quote:async(draft,chain)=>{result=simulatedQuote(draft,chain);return pending.promise;}});
 await ready();fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0.400001'}});
 await waitFor(()=>expect(result).toBeDefined());expect(screen.getByRole('button',{name:'Getting price…'})).toBeTruthy();changed=true;
 if(boundary==='catalogue')replace(structuredClone(catalogue));
 else if(boundary==='market')fireEvent.click(screen.getByRole('link',{name:/^Will Team 2 equalize before half-time\?/}));
 else if(boundary==='runtime')replace(catalogue,{...runtime,getChain:async terms=>simulatedChain(terms,1)});
 else ui.unmount();
 if(boundary!=='unmount')await screen.findByText('Paused');vi.mocked(runtime.invalidate).mockClear();
 await act(async()=>{if(answer==='success')pending.resolve(result);else pending.reject(Error('Synthetic late quote refusal'));});
 expect(runtime.invalidate).not.toHaveBeenCalled();expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();if(boundary!=='unmount'){expect(screen.getByText('Paused')).toBeTruthy();expect(screen.queryByText('Open')).toBeNull();}
 expect(runtime.submit).not.toHaveBeenCalled();expect(fetch).not.toHaveBeenCalled();
});

test('native direct catalogue healthy admission preserves draft outcome focus and review on same identity',async()=>{
 vi.stubGlobal('crypto',webcrypto);const catalogue=nativeCatalogue(),terms=await verifyNativeTerms(catalogue[0]!,{mode:'direct'}),f=await nativeRuntimeFixture(true,{terms}),getChain=vi.fn(f.runtime.getChain),invalidate=vi.fn(()=>f.runtime.invalidate());
 const {client,replace,fetch}=directConsumer(catalogue,{...f.runtime,getChain,invalidate});await ready();await requestReview('0.000100');
 const amount=screen.getByRole('textbox',{name:'Amount USDC'}),radio=screen.getByRole('radio',{name:'Team 1'}),review=screen.getByRole('region',{name:'Purchase summary'});amount.focus();const reads=getChain.mock.calls.length;invalidate.mockClear();
 replace(catalogue);await act(async()=>{client.setQueryData(['markets',null],nativeProjection);client.setQueryData(marketQueryKey,nativeProjection);});
 expect(getChain).toHaveBeenCalledTimes(reads);expect(invalidate).not.toHaveBeenCalled();expect(screen.getByRole('region',{name:'Purchase summary'})).toBe(review);
 expect(screen.getByRole('textbox',{name:'Amount USDC'})).toBe(amount);expect((amount as HTMLInputElement).value).toBe('0.000100');expect(screen.getByRole('radio',{name:'Team 1'})).toBe(radio);expect(radio.getAttribute('aria-checked')).toBe('true');expect(document.activeElement).toBe(amount);
 expect(screen.getByText('Open')).toBeTruthy();expect(f.counts()).toEqual({signs:0,reserves:0});expect(f.effects()).toEqual({commits:0,sends:0});expect(fetch).not.toHaveBeenCalled();
});

type ClaimsEntry=Readonly<{runtime:ClaimRuntime;market:ReturnType<typeof claimKey>;marketId:string;status:'loading'|'unavailable'|'ready'|'settled';reason?:string;referralBalance:bigint|null;pendingUnswept:bigint|null}>;
type ClaimSource={endpoint:string|null;catalogue?:readonly NativeTermsInput[];runtime?:PurchaseRuntime};
function claimsConsumer(claims:ClaimsEntry,source:ClaimSource={endpoint:null,catalogue:nativeCatalogue()}){
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 const fetch=vi.fn(async()=>{throw Error('synthetic read/auth outage');});vi.stubGlobal('fetch',fetch);
 const cache=new WeakMap<ClaimRuntime,{runtime:ClaimRuntime;recorder:ClaimCompletion}>(),purchase=purchaseRecordings();
 const view=(entry:ClaimsEntry,current:ClaimSource)=>{
  let captured=cache.get(entry.runtime);if(!captured){const recorder=completionRecorder(entry.runtime,entry.runtime.prepare);captured={runtime:{...entry.runtime,prepare:recorder.call},recorder};cache.set(entry.runtime,captured);cache.set(captured.runtime,captured);}claimCompletion=captured.recorder;
  return <QueryClientProvider client={client}><App {...current} {...(current.runtime?{runtime:purchase(current.runtime)}:{})} {...{claims:{...entry,runtime:captured.runtime}}}/></QueryClientProvider>;
 };
 const ui=render(view(claims,source));
 return {client,ui,fetch,replace:(entry:ClaimsEntry,current=source)=>ui.rerender(view(entry,current))};
}
function claimsEntry(f:Awaited<ReturnType<typeof claimFixture>>,overrides:Partial<ClaimsEntry>={}):ClaimsEntry{
 // This synthetic pair tests App selection consistency only; it is not native catalogue provenance.
 return {runtime:f.runtime,market:f.pp.market,marketId:nativeProjection.markets[0]!.market_id,status:'ready',referralBalance:null,pendingUnswept:null,...overrides};
}
async function claimReady(){
 await discoverCompletion(()=>{const button=screen.queryByRole('button',{name:'Check your payout'});return button&&!button.hasAttribute('disabled')?button:undefined;});
 const button=await screen.findByRole('button',{name:'Check your payout'});await waitFor(()=>expect(button.hasAttribute('disabled')).toBe(false));return button;
}
async function preparePosition(){
 const activity=screen.queryByRole('dialog',{name:'Activity'});if(activity){
  const close=within(activity).getByRole('button',{name:'Close'});
  await waitFor(()=>expect(close.hasAttribute('disabled')).toBe(false),{timeout:remainingBudget()});
  fireEvent.click(close);
  await waitFor(()=>expect(screen.queryByRole('dialog',{name:'Activity'})).toBeNull(),{timeout:remainingBudget()});
 }
 const button=await claimReady();if(!claimCompletion)throw Error('Claim consumer recorder missing');
 // Arm the next invocation before the click. The start resolves an object, never
 // the contained promise, so invocation and full App-consumed completion differ.
 const started=claimCompletion.next();fireEvent.click(button);
 await act(async()=>{const invocation=await actualCompletion(started);await actualCompletion(invocation.promise);});
 await screen.findByRole('button',{name:'Review claim'});
}
function signClaim(){fireEvent.click(screen.getByRole('button',{name:'Review claim'}));fireEvent.click(screen.getByRole('button',{name:'Sign claim'}));}

async function claimState(state:string){await waitFor(()=>expect(screen.queryByRole('dialog',{name:'Claim review'})).toBeNull(),{timeout:remainingBudget()});if(!screen.queryByRole('dialog',{name:'Activity'}))fireEvent.click(screen.getByRole('button',{name:'Activity'}));await waitFor(()=>expect(screen.getByLabelText('State').textContent).toBe(state),{timeout:remainingBudget()});const details=screen.getByLabelText('State').closest('details')!;if(!details.open)fireEvent.click(within(details).getByText('Transaction details'));}
test('actual completion control delays final App market identity digest past the old purchase DOM deadline',async()=>{
 vi.stubGlobal('crypto',webcrypto);
 // Build the native fixture before installing the spy; App still verifies its own source.
 const terms=await verifyNativeTerms(nativeProjection.markets[0]!),f=await nativeRuntimeFixture(true,{terms});
 const row=nativeProjection.markets[0]!,native=row.original_terms;
 const le=(value:number|bigint,size:number)=>{let n=BigInt(value);return Uint8Array.from({length:size},()=>{const byte=Number(n&255n);n>>=8n;return byte;});};
 const expectedInput=Buffer.concat([Buffer.from('flashpoint:market:v1'),le(native.source_id,1),le(BigInt(native.fixture_id),8),le(native.template_id,2),le(native.template_version,2),Buffer.from(row.question_key,'hex'),Buffer.from(native.birth_ref,'hex')]).toString('hex');
 const owner=webcrypto.subtle,original=owner.digest,release=deferred<void>();
 let reached=0,held:ArrayBuffer|undefined,delivered:ArrayBuffer|undefined,actualDigest:Promise<ArrayBuffer>|undefined;
 const spy=vi.spyOn(owner,'digest').mockImplementation((algorithm,data)=>{
  const bytes=ArrayBuffer.isView(data)?new Uint8Array(data.buffer,data.byteOffset,data.byteLength):new Uint8Array(data);
  const nativePromise=Reflect.apply(original,owner,[algorithm,data]) as Promise<ArrayBuffer>;
  const result=nativePromise.then(async output=>{if(Buffer.from(bytes).toString('hex')===expectedInput){reached++;held=output;await release.promise;delivered=output;}return output;});
  if(Buffer.from(bytes).toString('hex')===expectedInput)actualDigest=result;
  return result;
 });
 const getChain=vi.fn(f.runtime.getChain),quote=vi.fn(f.runtime.quote);let finished=false;
 const submit=vi.fn(async(...args:Parameters<PurchaseRuntime['submit']>)=>{try{return await f.runtime.submit(...args);}finally{finished=true;}});
 const {client,ui}=consumer({...f.runtime,getChain,quote,submit});let timer:ReturnType<typeof setTimeout>|undefined,releaseTask:Promise<void>|undefined;
 try{
  await discoverCompletion(()=>held);expect(reached).toBe(1);expect(Buffer.from(held!).toString('hex')).toBe(row.market_id);
  expect(tradeCta().hasAttribute('disabled')).toBe(true);expect(screen.queryByText('Open')).toBeNull();expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();
  expect(getChain).not.toHaveBeenCalled();expect(quote).not.toHaveBeenCalled();expect(submit).not.toHaveBeenCalled();expect(f.counts().signs).toBe(0);
  releaseTask=new Promise<void>(resolve=>{timer=setTimeout(()=>{release.resolve();resolve();},1_200);});
  await ready();expect(delivered).toBe(held);expect(reached).toBe(1);expect(getChain).toHaveBeenCalledTimes(1);
  await requestReview('0.000100');fireEvent.click(buyButton());await waitFor(()=>expect(finished).toBe(true));
  expect(quote).toHaveBeenCalledTimes(1);expect(submit).toHaveBeenCalledTimes(1);expect(f.counts()).toEqual({signs:1,reserves:1});expect(f.effects()).toEqual({commits:1,sends:1});
 }finally{await releaseTask;release.resolve();if(timer!==undefined)clearTimeout(timer);if(actualDigest)await act(async()=>{await actualDigest;});ui.unmount();client.clear();spy.mockRestore();}
});
test('actual completion control holds the full App consumed claim prepare result past the old review DOM deadline',async()=>{
 vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(),owner=f.runtime,original=owner.prepare,release=deferred<void>();
 let held:Awaited<ReturnType<ClaimRuntime['prepare']>>|undefined,delivered:typeof held,fullPrepare:ReturnType<ClaimRuntime['prepare']>|undefined,timer:ReturnType<typeof setTimeout>|undefined,releaseTask:Promise<void>|undefined;
 const prepare:ClaimRuntime['prepare']=draft=>{
  const nativePromise=Reflect.apply(original,owner,[draft]) as ReturnType<ClaimRuntime['prepare']>;
  fullPrepare=nativePromise.then(async result=>{held=result;expect(screen.queryByRole('button',{name:'Review claim'})).toBeNull();expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});releaseTask=new Promise<void>(resolve=>{timer=setTimeout(()=>{release.resolve();resolve();},1_200);});await release.promise;delivered=result;return result;});
  return fullPrepare;
 };
 const {client,ui}=claimsConsumer(claimsEntry(f,{runtime:{...owner,prepare}}));
 const preparation=preparePosition();void preparation.catch(()=>{});
 try{
  await preparation;expect(held).toBeDefined();expect(delivered).toBe(held);expect(screen.getByRole('button',{name:'Review claim'})).toBeTruthy();
  signClaim();await claimState('RPCaccepted');expect(f.counts()).toEqual({signs:1,reserves:1,commits:1,sends:1});
 }finally{await releaseTask;release.resolve();if(timer!==undefined)clearTimeout(timer);if(fullPrepare)await act(async()=>{await fullPrepare;});await preparation.catch(()=>{});ui.unmount();client.clear();}
});
describe('actual App claims',()=>{
 test('binding selected A to B blocks new settlement for old A until matching producer pair arrives',async()=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(),catalogue=nativeCatalogue(),prepare=vi.fn(f.runtime.prepare),entry=claimsEntry(f,{runtime:{...f.runtime,prepare}});
  const {replace}=claimsConsumer(entry,{endpoint:null,catalogue});await preparePosition();fireEvent.click(screen.getByRole('link',{name:/^Will Team 2 equalize before half-time\?/}));await screen.findByRole('radio',{name:'Yes'});
  expect(screen.queryByRole('button',{name:'Review claim'})).toBeNull();expect(screen.queryByRole('button',{name:'Check your payout'})).toBeNull();expect(prepare).toHaveBeenCalledTimes(1);expect(screen.getByText(/Position does not belong to the selected market/)).toBeTruthy();
  replace({...entry,marketId:catalogue[1]!.market_id});await preparePosition();expect(prepare).toHaveBeenCalledTimes(2);expect(f.counts().signs).toBe(0);
 });
 test.each(['missing id','invalid id','missing terms','different id'] as const)('binding %s withholds settlement before native prepare',async boundary=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(),prepare=vi.fn(f.runtime.prepare),entry=claimsEntry(f,{runtime:{...f.runtime,prepare},marketId:boundary==='missing id'?undefined as unknown as string:boundary==='invalid id'?'A'.repeat(64):boundary==='different id'?'f'.repeat(64):nativeProjection.markets[0]!.market_id});
  claimsConsumer(entry,{endpoint:null,...(boundary==='missing terms'?{}:{catalogue:nativeCatalogue()})});
  await screen.findByText(/Position does not belong to the selected market/);expect(screen.queryByRole('button',{name:'Check your payout'})).toBeNull();expect(prepare).not.toHaveBeenCalled();expect(f.counts().signs).toBe(0);
 });
 test('binding selected mismatch leaves manual global referral available',async()=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture('referral'),entry=claimsEntry(f,{referralBalance:10_000_000n,pendingUnswept:99_000_000n});claimsConsumer(entry);
  fireEvent.click(await screen.findByRole('link',{name:/^Will Team 2 equalize before half-time\?/}));await screen.findByRole('radio',{name:'Yes'});expect(screen.queryByRole('button',{name:'Check your payout'})).toBeNull();
  fireEvent.change(screen.getByLabelText('Recipient token account'),{target:{value:claimKey(4)}});fireEvent.change(screen.getByLabelText('Referral amount, USDC'),{target:{value:'10.000000'}});fireEvent.click(screen.getByRole('button',{name:'Review referral'}));await screen.findByRole('button',{name:'Review claim'});signClaim();await claimState('RPCaccepted');expect(f.counts().signs).toBe(1);
 });
 test('binding id replacement during final native refresh rejects the old settlement before wallet',async()=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(),wait=deferred<void>(),catalogue=nativeCatalogue(),entry=claimsEntry(f);let entered=false,finished=false;
  const runtime:ClaimRuntime={...f.runtime,submit:async(...args)=>{entered=true;try{return await f.runtime.submit(...args);}finally{finished=true;}}};const {replace}=claimsConsumer({...entry,runtime},{endpoint:null,catalogue});
  await preparePosition();f.setNativeWait(wait.promise);signClaim();await waitFor(()=>expect(entered).toBe(true));replace({...entry,runtime,marketId:catalogue[1]!.market_id});await act(async()=>wait.resolve());await waitFor(()=>expect(finished).toBe(true));
  expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});expect(screen.queryByRole('button',{name:'Review claim'})).toBeNull();
 });
 test.each([['winner','101.000004 USDC'],['cashback','1.000001 USDC'],['zero','0.000000 USDC'],['void','200.000001 USDC']] as const)('claim-only %s uses native review and the same journal',async(kind,amount)=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(kind);claimsConsumer(claimsEntry(f));await preparePosition();
  fireEvent.click(screen.getByRole('button',{name:'Review claim'}));const dialog=screen.getByRole('dialog');fireEvent.click(within(dialog).getByText('Transaction details'));expect(within(dialog).getAllByText(amount).length).toBeGreaterThan(0);
  expect(within(dialog).getByRole('button',{name:'Sign claim'}).hasAttribute('disabled')).toBe(false);expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
  fireEvent.click(within(dialog).getByRole('button',{name:'Sign claim'}));await claimState('RPCaccepted');expect(f.counts()).toEqual({signs:1,reserves:1,commits:1,sends:1});
  expect(screen.queryByRole('button',{name:'Review claim'})).toBeNull();expect([...f.rows.values()][0]!.packet).not.toBeNull();
 });
 test.each(['loading','unavailable','settled'] as const)('shows %s native entry without inventing a settlement',async status=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture();claimsConsumer(claimsEntry(f,{status,reason:'Native position unavailable'}));
  await screen.findByRole('region',{name:'Claim funds'});expect(screen.queryByRole('button',{name:'Check your payout'})).toBeNull();
  expect(screen.getByText(status==='loading'?'Loading native state…':status==='unavailable'?'Native position unavailable':'Position already claimed')).toBeTruthy();expect(f.counts().signs).toBe(0);
 });
 test('global referral remains manual after settlement and excludes pending unswept funds',async()=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture('referral'),drafts:ClaimDraft[]=[];
  const runtime:ClaimRuntime={...f.runtime,prepare:async draft=>{drafts.push(draft);return f.runtime.prepare(draft);}};
  claimsConsumer(claimsEntry(f,{runtime,status:'settled',referralBalance:10_000_000n,pendingUnswept:99_000_000n}));
  expect(screen.getByRole('button',{name:'Review referral'}).hasAttribute('disabled')).toBe(true);
  fireEvent.change(screen.getByLabelText('Recipient token account'),{target:{value:claimKey(4)}});
  for(const amount of ['9.999999','10.000001']){fireEvent.change(screen.getByLabelText('Referral amount, USDC'),{target:{value:amount}});expect(screen.getByRole('button',{name:'Review referral'}).hasAttribute('disabled')).toBe(true);}
  fireEvent.change(screen.getByLabelText('Referral amount, USDC'),{target:{value:'10.000000'}});fireEvent.click(screen.getByRole('button',{name:'Review referral'}));await screen.findByRole('button',{name:'Review claim'});
  expect(drafts).toEqual([{kind:'claim_referral',recipient:claimKey(4),amount:10_000_000n}]);signClaim();await claimState('RPCaccepted');expect(f.counts().signs).toBe(1);
 });
 test('read API and auth outage leave a correct direct claim available',async()=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(),{fetch}=claimsConsumer(claimsEntry(f),{endpoint:null,catalogue:nativeCatalogue()});
  await preparePosition();signClaim();await claimState('RPCaccepted');expect(f.counts().sends).toBe(1);expect(fetch).not.toHaveBeenCalled();
 });
 test('unchanged entry and direct catalogue retain review recipient focus and operation identity',async()=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(),catalogue=nativeCatalogue(),invalidate=vi.fn(f.runtime.invalidate),runtime={...f.runtime,invalidate},entry=claimsEntry(f,{runtime});
  const {client,replace,fetch}=claimsConsumer(entry,{endpoint:null,catalogue});await screen.findByRole('link',{name:/^Will Team 2 equalize before half-time\?/});await preparePosition();
  const button=screen.getByRole('button',{name:'Review claim'}),recipient=screen.getByLabelText('Recipient token account');fireEvent.change(recipient,{target:{value:claimKey(4)}});recipient.focus();invalidate.mockClear();
  replace({...entry});await act(async()=>{client.setQueryData(['markets',null],nativeProjection);client.setQueryData(marketQueryKey,nativeProjection);});
  expect(invalidate).not.toHaveBeenCalled();expect(screen.getByRole('button',{name:'Review claim'})).toBe(button);expect(screen.getByLabelText('Recipient token account')).toBe(recipient);expect(document.activeElement).toBe(recipient);expect((recipient as HTMLInputElement).value).toBe(claimKey(4));expect(fetch).not.toHaveBeenCalled();
  signClaim();await claimState('RPCaccepted');expect(f.counts().signs).toBe(1);
 });
 test('mixed purchase and claims use one shared journal list and tracking owner',async()=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture();f.loseSend();const claimList=vi.fn(f.runtime.list),list=vi.fn(f.runtime.list),track=vi.fn(async(id:string)=>{await f.runtime.track(id);});
  const purchase:PurchaseRuntime={invalidate:()=>{},getChain:async terms=>simulatedChain(terms),quote:async(draft,chain)=>simulatedQuote(draft,chain),submit:vi.fn(),list,track};
  claimsConsumer(claimsEntry(f,{runtime:{...f.runtime,list:claimList}}),{endpoint:null,catalogue:nativeCatalogue(),runtime:purchase});await preparePosition();signClaim();await claimState('UNKNOWN');fireEvent.click(screen.getByRole('button',{name:'Check status'}));await waitFor(()=>expect(track).toHaveBeenCalledTimes(1));
  expect(list.mock.calls.length).toBeGreaterThanOrEqual(2);expect(claimList).not.toHaveBeenCalled();expect(screen.getAllByRole('region',{name:'Operations'})).toHaveLength(1);expect(f.counts().signs).toBe(1);
 });
 test('doubleclick and UNKNOWN tracking retain the original id scope and packet without signing again',async()=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(),wait=deferred<void>();f.setSignWait(wait.promise);f.loseSend();
  const submit=vi.fn(f.runtime.submit),track=vi.fn(f.runtime.track);claimsConsumer(claimsEntry(f,{runtime:{...f.runtime,submit,track}}));await preparePosition();signClaim();
  fireEvent.click(screen.getByRole('button',{name:'Sign claim'}));await waitFor(()=>expect(f.counts().signs).toBe(1));await act(async()=>wait.resolve());await claimState('UNKNOWN');
  const record=[...f.rows.values()][0]!,original=record.packet;expect(submit).toHaveBeenCalledTimes(1);expect(submit.mock.calls[0]![0]).toBe(record.id);expect(submit.mock.calls[0]![1]).toBe(record.scope);
  const activity=screen.getByRole('dialog',{name:'Activity'}),check=within(activity).getByRole('button',{name:'Check status'}),close=within(activity).getByRole('button',{name:'Close'});
  fireEvent.click(check);expect(check.getAttribute('aria-busy')).toBe('true');expect(close.hasAttribute('disabled')).toBe(true);
  fireEvent.click(close);expect(screen.getByRole('dialog',{name:'Activity'})).toBe(activity);
  expect(activity.contains(document.activeElement)).toBe(true);expect(screen.getByRole('main',{hidden:true}).closest('[aria-hidden="true"]')).not.toBeNull();expect(screen.queryByRole('button',{name:'Check your payout'})).toBeNull();
  await waitFor(()=>expect(track).toHaveBeenCalledWith(record.id));expect(f.rows.get(record.id)!.packet).toBe(original);expect(f.counts().signs).toBe(1);
  await preparePosition();expect(close.hasAttribute('disabled')).toBe(false);expect(screen.queryByRole('dialog',{name:'Activity'})).toBeNull();signClaim();await screen.findByText('Signing did not complete. Check the details before trying again.');fireEvent.click(within(screen.getByRole('dialog',{name:'Claim review'})).getByText('Transaction details'));await screen.findByText('invalid journal operation');expect(f.counts().signs).toBe(1);expect(f.counts().sends).toBe(1);
 });
 test('a cancelled wallet retries the same review id and authoritative scope',async()=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(),attempts:{id:string;scope:string}[]=[];
  const submit:ClaimRuntime['submit']=async(id,scope,prepared)=>{attempts.push({id,scope});if(attempts.length===1)throw Error('Synthetic wallet cancellation');return f.runtime.submit(id,scope,prepared);};
  claimsConsumer(claimsEntry(f,{runtime:{...f.runtime,submit}}));await preparePosition();signClaim();await screen.findByText('Signing did not complete. Check the details before trying again.');fireEvent.click(within(screen.getByRole('dialog',{name:'Claim review'})).getByText('Transaction details'));await screen.findByText('Synthetic wallet cancellation');fireEvent.click(screen.getByRole('button',{name:'Sign claim'}));await claimState('RPCaccepted');
  expect(attempts).toHaveLength(2);expect(attempts[1]).toEqual(attempts[0]);expect([...f.rows.values()][0]!.scope).toBe(attempts[0]!.scope);expect(f.counts().signs).toBe(1);
 });
 test.each(['selected market','runtime','claim market','source','endpoint','unmount'] as const)('late prepare cannot restore review after %s replacement',async boundary=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(),wait=deferred<void>(),catalogue=nativeCatalogue();f.setNativeWait(wait.promise);let started=false,finished=false;
  const runtime:ClaimRuntime={...f.runtime,prepare:async draft=>{started=true;try{return await f.runtime.prepare(draft);}finally{finished=true;}}},entry=claimsEntry(f,{runtime});
  const {ui,replace}=claimsConsumer(entry,{endpoint:null,catalogue});await screen.findByRole('link',{name:/^Will Team 2 equalize before half-time\?/});fireEvent.click(screen.getByRole('button',{name:'Check your payout'}));await waitFor(()=>expect(started).toBe(true));
  if(boundary==='selected market')fireEvent.click(screen.getByRole('link',{name:/^Will Team 2 equalize before half-time\?/}));else if(boundary==='runtime')replace({...entry,runtime:{...f.runtime}});else if(boundary==='claim market')replace({...entry,market:claimKey(90)});else if(boundary==='source')replace(entry,{endpoint:null,catalogue:structuredClone(catalogue)});else if(boundary==='endpoint')replace(entry,{endpoint:marketQueryKey[1]});else ui.unmount();
  await act(async()=>wait.resolve());await waitFor(()=>expect(finished).toBe(true));expect(screen.queryByRole('button',{name:'Review claim'})).toBeNull();expect(f.runtime.read()).toBeNull();expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
 });
 test.each(['selected market','runtime','claim market','source','endpoint','unmount'] as const)('late wallet submit cannot persist or render after %s replacement',async boundary=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(),wait=deferred<void>(),catalogue=nativeCatalogue();f.setSignWait(wait.promise);let finished=false;
  const runtime:ClaimRuntime={...f.runtime,submit:async(...args)=>{try{return await f.runtime.submit(...args);}finally{finished=true;}}},entry=claimsEntry(f,{runtime});
  const {ui,replace}=claimsConsumer(entry,{endpoint:null,catalogue});const marketLink=await screen.findByRole('link',{name:/^Will Team 2 equalize before half-time\?/});await preparePosition();signClaim();await waitFor(()=>expect(f.counts().signs).toBe(1));
  if(boundary==='selected market')fireEvent.click(marketLink);else if(boundary==='runtime')replace({...entry,runtime:{...f.runtime}});else if(boundary==='claim market')replace({...entry,market:claimKey(90)});else if(boundary==='source')replace(entry,{endpoint:null,catalogue:structuredClone(catalogue)});else if(boundary==='endpoint')replace(entry,{endpoint:marketQueryKey[1]});else ui.unmount();
  expect(screen.queryByRole('button',{name:'Review claim'})).toBeNull();await act(async()=>wait.resolve());await waitFor(()=>expect(finished).toBe(true));expect(f.counts()).toEqual({signs:1,reserves:1,commits:0,sends:0});expect(f.runtime.read()).toBeNull();expect(screen.queryByText('RPCaccepted')).toBeNull();
 });
 test('App discards an already prepared result delivered by a replaced source',async()=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(),wait=deferred<void>(),catalogue=nativeCatalogue();let captured=false;
  const runtime:ClaimRuntime={...f.runtime,prepare:async draft=>{const result=await f.runtime.prepare(draft);captured=true;await wait.promise;return result;}};
  const entry=claimsEntry(f,{runtime}),{replace}=claimsConsumer(entry,{endpoint:null,catalogue});fireEvent.click(await claimReady());await waitFor(()=>expect(captured).toBe(true));
  replace(entry,{endpoint:null,catalogue:structuredClone(catalogue)});await act(async()=>wait.resolve());expect(screen.queryByRole('button',{name:'Review claim'})).toBeNull();expect(f.counts().signs).toBe(0);
 });
 test.each(['source','unmount'] as const)('App ignores late completed journal refresh after %s',async boundary=>{
  vi.stubGlobal('crypto',webcrypto);const f=await claimFixture(),wait=deferred<readonly ReturnType<typeof operationFixture>[]>(),catalogue=nativeCatalogue();let reads=0;
  const runtime:ClaimRuntime={...f.runtime,list:async()=>{reads++;return reads===1?[]:wait.promise;}};
  const entry=claimsEntry(f,{runtime}),{ui,replace}=claimsConsumer(entry,{endpoint:null,catalogue});await preparePosition();signClaim();await waitFor(()=>expect(reads).toBe(2));
  if(boundary==='source')replace(entry,{endpoint:null,catalogue:structuredClone(catalogue)});else ui.unmount();await act(async()=>wait.resolve([operationFixture('confirmed',true)]));
  expect(screen.queryByText('confirmed')).toBeNull();expect(screen.queryByRole('button',{name:'Review claim'})).toBeNull();expect(f.counts().signs).toBe(1);
 });
});

test('claim journal observation uses the existing case budget beyond the old one-second DOM deadline',async()=>{
 vi.stubGlobal('crypto',webcrypto);
 const f=await claimFixture(),pending=deferred<void>();
 let submitted:Promise<Awaited<ReturnType<ClaimRuntime['submit']>>>|undefined;
 const runtime={...f.runtime,submit:(...args:Parameters<ClaimRuntime['submit']>)=>{
  submitted=(async()=>{await pending.promise;return f.runtime.submit(...args);})();return submitted;
 }};
 claimsConsumer(claimsEntry(f,{runtime}));await preparePosition();signClaim();
 expect(f.counts().sends).toBe(0);
 const timer=setTimeout(()=>pending.resolve(),1200);
 try{await claimState('RPCaccepted');}
 finally{clearTimeout(timer);pending.resolve();if(submitted)await act(async()=>{await actualCompletion(submitted!);});}
 expect(f.counts()).toEqual({signs:1,reserves:1,commits:1,sends:1});
});


test('rules_follow_ticket_and_canonical_outcome_roles_survive_display_sort',async()=>{
 const {outcomeRole}=await import('../src/markets/market-model');const binary=[{index:0,label:'Yes'},{index:1,label:'No'}],multi=[{index:3,label:'Fourth'},{index:0,label:'First'},{index:2,label:'Third'},{index:1,label:'Second'}];
 expect(outcomeRole(0,binary)).toBe('yes');expect(outcomeRole(1,[...binary].reverse())).toBe('no');expect(multi.map(o=>outcomeRole(o.index,multi))).toEqual(['d','a','c','b']);
 render(<MarketView model={model}><button>Ticket action</button></MarketView>);const ticket=screen.getByRole('button',{name:'Ticket action'}),rules=screen.getByText('Rules & market details');expect(ticket.compareDocumentPosition(rules)&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});


import * as marketAnalyticsQueries from '../src/api/market-queries';
test('actual_App_analytics_failure_and_refresh_preserve_admitted_purchase_review',async()=>{
 const refresh=vi.fn();
 const analytics=vi.spyOn(marketAnalyticsQueries,'useMarketAnalytics').mockReturnValue({state:'unavailable',data:null,reason:'Verified analytics unavailable',refresh});
 const {runtime}=consumer();await ready();await requestReview('0.400001');
 const before=screen.getByRole('region',{name:'Purchase summary'}).textContent;
 const invalidations=vi.mocked(runtime.invalidate).mock.calls.length;
 expect(screen.getByRole('heading',{name:'Curve price · USDC / 1K tokens'})).toBeTruthy();
 expect(screen.getByRole('tab',{name:'Top Holders'})).toBeTruthy();
 expect(screen.getByText('Verified analytics unavailable')).toBeTruthy();
 fireEvent.click(screen.getByRole('button',{name:'Refresh market analytics'}));
 expect(refresh).toHaveBeenCalledOnce();
 expect(vi.mocked(runtime.invalidate).mock.calls.length).toBe(invalidations);
 expect(screen.getByRole('region',{name:'Purchase summary'}).textContent).toBe(before);
 expect(screen.getByRole('textbox',{name:'Amount USDC'})).toHaveProperty('value','0.400001');
 expect(analytics.mock.calls.some(([context])=>context.marketId===nativeProjection.markets[0]!.market_id&&context.termsHash===nativeProjection.markets[0]!.terms_hash)).toBe(true);
});


test('neutral_no_goal_keeps_its_role_when_the_market_display_is_reordered',async()=>{
 const {outcomeRole}=await import('../src/markets/market-model');
 const next=[{index:0,label:'Participant 1'},{index:1,label:'Participant 2'},{index:2,label:'No goal'}];
 expect(next.map(o=>outcomeRole(o.index,next))).toEqual(['a','b','d']);
 expect([...next].reverse().map(o=>outcomeRole(o.index,[...next].reverse()))).toEqual(['d','b','a']);
});

import {PoolSummary} from '../src/markets/pool-summary';
test('pool_amounts_are_not_probability',()=>{
 const economics={reserveR:1234572n,totalGross:1234572n,buyCount:3n,outcomes:[{r:1234567n,s:1n,p:1n},{r:2n,s:1n,p:1n},{r:3n,s:1n,p:1n}]};
 const view=render(<PoolSummary economics={economics} outcomeLabels={['First','Second','Third']}/>);
 const pool=screen.getByRole('region',{name:'Pool summary'});
 expect(within(pool).getByText('Stakes are not a probability. Winners split the final pool by tokens held.')).toBeTruthy();
 expect(within(pool).getByText('Pool $1.234572')).toBeTruthy();expect(within(pool).getByText('3 buys')).toBeTruthy();
 for(const amount of ['$1.234567','$0.000002','$0.000003'])expect(within(pool).getByText(amount)).toBeTruthy();
 expect(pool.textContent).not.toContain('%');expect(within(pool).queryByRole('progressbar')).toBeNull();
 for(const name of ['First','Second','Third'])expect(within(pool).getByText(name)).toBeTruthy();
 view.rerender(<PoolSummary economics={{...economics,reserveR:0n,totalGross:0n,buyCount:0n,outcomes:economics.outcomes.map(row=>({...row,r:0n}))}}/>);
 expect(screen.getByText('No buys yet')).toBeTruthy();expect(screen.queryByRole('progressbar')).toBeNull();
 view.rerender(<PoolSummary economics={null}/>);expect(screen.queryByRole('region',{name:'Pool summary'})).toBeNull();expect(screen.queryByText('$0')).toBeNull();
});

test('trusted_resolver_disclosure_in_App_rules',async()=>{
 consumer();await ready();fireEvent.click(screen.getByText('Resolution rules'));
 expect(screen.getByText('Flashpoint’s operator submits the result. There is no dispute mechanism in this prototype.')).toBeTruthy();
});
