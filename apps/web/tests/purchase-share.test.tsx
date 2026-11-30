import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,renderHook,screen,waitFor} from '@testing-library/react';
import {reserveJournal,commitJournalSigned,transitionJournal,verifyNativeTerms,type JournalRecord,type PreparedOperation} from '@flashpoint/client';
import {usePurchaseFlow} from '../src/flows/purchase-flow';
import {ShareCard,shareSvg} from '../src/social/share-card';
import {Activity} from '../src/operations/activity';
import {nativeProjection,simulatedChain,simulatedQuote} from './fixtures/synthetic-wallet';
import {WALLET,OTHER,deferred} from './fixtures/social';
import type {PurchaseRuntime} from '../src/app';
import type {PurchaseShareCapture} from '../src/social/share-context';
beforeEach(()=>vi.stubGlobal('crypto',webcrypto));
afterEach(()=>{cleanup();vi.unstubAllGlobals();});
async function setup(options:{wait?:Promise<void>;state?:'reserved'|'confirmed'|'finalized'|'failed'|'UNKNOWN';mismatch?:'id'|'scope'|'payer'|'reviewFingerprint'|'messageSha256';}={}){
 const terms=await verifyNativeTerms(nativeProjection.markets[0]!),chain=simulatedChain(terms);let records:readonly JournalRecord[]=[],returned!:JournalRecord;
 const runtime:PurchaseRuntime={invalidate:vi.fn(),getPayer:()=>WALLET,getChain:async()=>chain,quote:async(draft,chain)=>{const q=simulatedQuote(draft,chain);return {...q,prepared:{...q.prepared,messageSha256:'b'.repeat(64)} as PreparedOperation};},submit:async(id,scope,prepared)=>{
  let record=reserveJournal({id,scope,payer:prepared.payer,genesisHash:WALLET,reviewFingerprint:prepared.reviewFingerprint,messageSha256:prepared.messageSha256},[]);
  const state=options.state??'finalized';if(state!=='reserved'){record=commitJournalSigned(record,record.revision,'{"synthetic":true}','c'.repeat(64));record=transitionJournal(record,record.revision,state==='UNKNOWN'?'confirmed':state,state==='failed'?{commitment:'finalized',slot:'42',error:'synthetic failure'}:{commitment:state==='UNKNOWN'?'confirmed':state,slot:'42',error:null});if(state==='UNKNOWN')record=transitionJournal(record,record.revision,'UNKNOWN');}
  if(options.mismatch){const key=options.mismatch;record={...record,[key]:key==='payer'?OTHER:key==='id'?'other-id':key==='scope'?'other-scope':'e'.repeat(64)};}
  returned=record;if(options.wait)await options.wait;records=[record];return record;
 },list:async()=>records,track:async()=>{}};
 let wallet:string|null=WALLET,journal:PurchaseRuntime=runtime;
 const hook=renderHook(()=>usePurchaseFlow({runtime,journal,chain,terms,attribution:{referrer:null,error:null},getGeneration:()=>1,getAdmissionReason:()=>null,ingressReady:()=>true,publicWallet:wallet,displayContext:{match:'Team 1 vs Team 2',question:'Who scores next?',outcomes:[{index:0,label:'Team 1'},{index:1,label:'Team 2'}]}}));
 await act(async()=>hook.result.current.quote({gross:10_000_000n,outcome:1,toleranceBps:1000,referrer:null}));
 const shareFor=(record:JournalRecord)=>hook.result.current.shareFor?.(record,wallet)??null;
 return {hook,runtime,terms,shareFor,record:()=>returned,setWallet:(value:string|null)=>{wallet=value;hook.rerender();},setJournal:()=>{journal={...runtime};hook.rerender();}};
}
test('im_in_link_carries_referrer_and_outcome',async()=>{
 const f=await setup(),first=f.hook.result.current.displayed!;await act(async()=>f.hook.result.current.sign(first));const capture=f.shareFor(f.record());expect(capture).not.toBeNull();expect(capture?.snapshot).toEqual(first);
 render(<ShareCard metadata={capture!} link={`/markets/${f.terms.marketId}?o=1&referrer=${WALLET}`}/>);
 const link=new URL(screen.getByRole('link',{name:'Market and referral link'}).getAttribute('href')!,location.origin);expect(link.pathname).toBe('/markets/'+f.terms.marketId);expect(link.searchParams.get('o')).toBe('1');expect(link.searchParams.get('referrer')).toBe(WALLET);
 expect(screen.getByRole('heading',{name:"I'm in"})).toBeTruthy();expect(decodeURIComponent(screen.getByRole('img',{name:"I'm in card"}).getAttribute('src')!)).toContain("$10 on Team 2");
});
test('im_in_card_has_no_profit_claim',async()=>{
 const f=await setup();await act(async()=>f.hook.result.current.sign(f.hook.result.current.displayed!));const capture=f.shareFor(f.record());expect(capture).not.toBeNull();
 const svg=shareSvg(capture!);expect(svg).toContain("I'm in");expect(svg).toContain('Test USDC');expect(svg).not.toMatch(/Profit|ROI|wins|return|entitlement|Snapshot|Participant|finalized|Network|Rent/);
});
test.each(['reserved','confirmed','failed','UNKNOWN'] as const)('purchase_%s_is_never_shareable',async state=>{const f=await setup({state});await act(async()=>f.hook.result.current.sign(f.hook.result.current.displayed!));expect(f.shareFor(f.record())).toBeNull();});
test.each(['id','scope','payer','reviewFingerprint','messageSha256'] as const)('purchase_capture_requires_exact_returned_%s',async mismatch=>{const f=await setup({mismatch});await act(async()=>f.hook.result.current.sign(f.hook.result.current.displayed!));expect(f.shareFor(f.record())).toBeNull();});
test('late_purchase_completion_after_privacy_wallet_or_journal_change_cannot_restore_capture',async()=>{
 for(const change of ['privacy','wallet','journal'] as const){const wait=deferred<void>(),f=await setup({wait:wait.promise});let pending!:Promise<void>;act(()=>{pending=f.hook.result.current.sign(f.hook.result.current.displayed!);});
  await act(async()=>{if(change==='privacy')f.hook.result.current.clearShares?.();else if(change==='wallet')f.setWallet(OTHER);else f.setJournal();});
  await act(async()=>{wait.resolve();await pending;});expect(f.shareFor(f.record())).toBeNull();cleanup();
 }
});
test('purchase_capture_clears_for_disconnect_reload_and_changed_record_identity',async()=>{
 const f=await setup();await act(async()=>f.hook.result.current.sign(f.hook.result.current.displayed!));expect(f.shareFor(f.record())).not.toBeNull();expect(f.shareFor({...f.record(),messageSha256:'e'.repeat(64)})).toBeNull();
 await act(async()=>f.setWallet(null));expect(f.shareFor(f.record())).toBeNull();
 const reload=await setup();expect(reload.shareFor(f.record())).toBeNull();
});
test('activity_share_action_requires_current_matching_finalized_capture',async()=>{
 const f=await setup();await act(async()=>f.hook.result.current.sign(f.hook.result.current.displayed!));const record=f.record(),capture=f.shareFor(record);expect(capture).not.toBeNull();
 const onShare=vi.fn(),view=render(<Activity records={[{...record,state:'confirmed',progress:'confirmed',status:{commitment:'confirmed',slot:'41',error:null}}]} onTrack={async()=>{}} shareFor={f.shareFor} onShare={onShare}/>);
 view.rerender(<Activity records={[record]} onTrack={async()=>{}} shareFor={f.shareFor} onShare={onShare}/>);fireEvent.click(await screen.findByRole('button',{name:'Share'}));expect(onShare).toHaveBeenCalledWith(capture);
 view.rerender(<Activity records={[record]} onTrack={async()=>{}} shareFor={()=>null} onShare={onShare}/>);await waitFor(()=>expect(screen.queryByRole('button',{name:'Share'})).toBeNull());
});
