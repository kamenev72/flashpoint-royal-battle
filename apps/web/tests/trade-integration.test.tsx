import React from 'react';
import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import type {JournalRecord} from '@flashpoint/client';
import {App,type PurchaseRuntime} from '../src/app';
import {createPurchaseRuntime} from '../src/purchases/purchase-runtime';
import {nativeProjection,simulatedChain,simulatedQuote} from './fixtures/synthetic-wallet';
import {operationFixture} from './fixtures/operations';

const payer='11111111111111111111111111111111';
const catalogue=nativeProjection.markets.map(({market_id,terms_hash,question_key,original_terms})=>({market_id,terms_hash,question_key,original_terms}));
const panel=()=>screen.getByRole('region',{name:'Purchase'});
const buy=()=>within(panel()).getByRole('button',{name:/^Buy /});
const amount=()=>within(panel()).getByRole('textbox',{name:'Amount USDC'});
function deferred<T>(){let resolve!:(v:T)=>void;const promise=new Promise<T>(r=>{resolve=r;});return {promise,resolve};}
function mount(overrides:Partial<PurchaseRuntime>={}){
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 const runtime:PurchaseRuntime={invalidate:vi.fn(),getChain:vi.fn(async terms=>simulatedChain(terms)),quote:vi.fn(async(draft,chain)=>simulatedQuote(draft,chain)),submit:vi.fn(async()=>operationFixture('reserved')),list:async()=>[],track:vi.fn(async()=>{}),getPayer:()=>payer,...overrides};
 const ui=render(<QueryClientProvider client={client}><App endpoint={null} catalogue={catalogue} runtime={runtime}/></QueryClientProvider>);
 return {runtime,ui,client};
}
// The first App mount takes about 0.8 s cold; the 1 s default leaves no room under a loaded suite.
async function ready(){await screen.findByText('Open',{},{timeout:5000});}
async function price(){fireEvent.change(amount(),{target:{value:'0.400001'}});await waitFor(()=>expect(buy().hasAttribute('disabled')).toBe(false));}
beforeEach(()=>{vi.stubGlobal('crypto',webcrypto);localStorage.clear();history.replaceState(null,'','/');});
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();localStorage.clear();history.replaceState(null,'','/');});

test('actual_App_one_panel_autoquote_one_Buy_click_preserves_runtime_scope_and_first_summary',async()=>{
 const {runtime}=mount();await ready();expect(panel().classList.contains('glass')).toBe(false);expect(screen.queryByRole('button',{name:'Get quote'})).toBeNull();
 await price();expect(runtime.quote).toHaveBeenCalledTimes(1);expect(vi.mocked(runtime.quote).mock.calls[0]?.[0]).toEqual({gross:400001n,outcome:0,toleranceBps:1000,referrer:null});expect(screen.queryByRole('dialog')).toBeNull();
 fireEvent.click(buy());await waitFor(()=>expect(runtime.submit).toHaveBeenCalledTimes(1));expect(vi.mocked(runtime.submit).mock.calls[0]?.[1]).toBe('buy-'+payer+'-'+catalogue[0]!.market_id);
});
test('actual_App_wallet_pending_locks_panel_settings_and_keeps_native_invalidation',async()=>{
 const pending=deferred<JournalRecord>(),{runtime,ui}=mount({submit:vi.fn(()=>pending.promise)});await ready();await price();fireEvent.click(buy());await waitFor(()=>expect(runtime.submit).toHaveBeenCalledTimes(1));
 expect(amount().hasAttribute('disabled')).toBe(true);expect(within(panel()).getByRole('radio',{name:'Team 2'}).hasAttribute('disabled')).toBe(true);expect(within(panel()).getByRole('button',{name:'Trade settings'}).hasAttribute('disabled')).toBe(true);
 fireEvent.change(amount(),{target:{value:'9'}});expect((amount() as HTMLInputElement).value).toBe('0.400001');expect(runtime.quote).toHaveBeenCalledTimes(1);
 vi.mocked(runtime.invalidate).mockClear();ui.unmount();expect(runtime.invalidate).toHaveBeenCalled();await act(async()=>pending.resolve(operationFixture('reserved')));
});
test.each(['reserved','signed','RPCaccepted','processed','confirmed','UNKNOWN'] as const)('actual_App_retains_same_payer_market_%s_original_id_across_genesis',async state=>{
 const original=operationFixture(state==='UNKNOWN'?'confirmed':state,state==='UNKNOWN');
 const record={...original,id:'retained-original',scope:'buy-'+payer+'-'+catalogue[0]!.market_id,genesisHash:'So11111111111111111111111111111111111111112'};
 const {runtime}=mount({list:async()=>[record]});await ready();const selected=within(panel());expect(selected.queryByRole('button',{name:/^Buy /})).toBeNull();expect(amount().hasAttribute('disabled')).toBe(true);
 fireEvent.click(selected.getByRole('button',{name:'Check status'}));await waitFor(()=>expect(runtime.track).toHaveBeenCalledWith('retained-original'));expect(runtime.submit).not.toHaveBeenCalled();expect(runtime.quote).not.toHaveBeenCalled();expect(record).toEqual({...original,id:'retained-original',scope:'buy-'+payer+'-'+catalogue[0]!.market_id,genesisHash:'So11111111111111111111111111111111111111112'});
});
test.each(['foreign_wallet','foreign_market','finalized','failed','missing_getter'] as const)('actual_App_does_not_infer_retention_scope_from_%s',async kind=>{
 const record={...operationFixture(kind==='finalized'||kind==='failed'?kind:'confirmed',kind!=='finalized'&&kind!=='failed'),scope:'buy-'+(kind==='foreign_wallet'?'foreign-payer':payer)+'-'+(kind==='foreign_market'?catalogue[1]!.market_id:catalogue[0]!.market_id)};
 const {runtime}=mount({list:async()=>[record],...(kind==='missing_getter'?{getPayer:undefined}:{})});await ready();expect(within(panel()).queryByRole('button',{name:'Check status'})).toBeNull();await price();expect(buy().hasAttribute('disabled')).toBe(false);expect(runtime.submit).not.toHaveBeenCalled();
});
test('actual_Runtime_getPayer_reads_only_current_public_wallet_without_quote_or_admission',()=>{
 let wallet:{address:string}|null={address:payer};const getWallet=vi.fn(()=>wallet),getChain=vi.fn(),quoteContext=vi.fn();
 const runtime=createPurchaseRuntime({journal:{} as never,rpc:{} as never,getWallet:getWallet as never,getChain,quoteContext,getMandatoryDebits:vi.fn()});
 expect(runtime.getPayer?.()).toBe(payer);wallet={address:'current-public-payer'};expect(runtime.getPayer?.()).toBe('current-public-payer');wallet=null;expect(runtime.getPayer?.()).toBeNull();expect(getWallet).toHaveBeenCalledTimes(3);expect(getChain).not.toHaveBeenCalled();expect(quoteContext).not.toHaveBeenCalled();
});
test('actual_App_known_disconnected_wallet_keeps_short_disabled_Buy_and_exact_connect_reason',async()=>{
 const {runtime}=mount({getPayer:()=>null});await ready();
 const purchase=within(panel()),cta=purchase.getByRole('button',{name:'Buy Team 1'});
 expect(cta.hasAttribute('disabled')).toBe(true);expect(purchase.getByRole('status').textContent).toBe('Connect wallet');
 expect(cta.getAttribute('aria-describedby')).toBe(purchase.getByRole('status').id);
 fireEvent.click(cta);expect(runtime.quote).not.toHaveBeenCalled();expect(runtime.submit).not.toHaveBeenCalled();
});
test('actual_App_terms_footer_targets_existing_immutable_rules_disclosure',async()=>{
 mount();await ready();const link=within(panel()).getByRole('link',{name:'Terms'});expect(link.getAttribute('href')).toBe('#terms');const target=document.getElementById('terms');expect(target?.tagName).toBe('DETAILS');expect(target?.textContent).toContain('Rules:');
});
