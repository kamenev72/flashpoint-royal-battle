/** Actual App and SDK-verified catalogue; offline synthetic social and wallet ports. */
import React,{useReducer} from 'react';
import {createRoot} from 'react-dom/client';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {getWallets} from '@wallet-standard/app';
import type {Wallet} from '@wallet-standard/base';
import {Dialog} from 'radix-ui';
import {hashBytes,reserveJournal,commitJournalSigned,transitionJournal,type JournalRecord,type PreparedOperation,type MarketsProjection} from '@flashpoint/client';
import {App,type PurchaseRuntime,type AppClaims} from '../../src/app';
import {nativeProjection,simulatedChain,simulatedQuote} from '../../tests/fixtures/synthetic-wallet';
import {ENDPOINT,WALLET,socialFixture} from '../../tests/fixtures/social';
import type {ClaimReviewSnapshot} from '../../src/claims/claim-review';
import type {ClaimRuntime} from '../../src/claims/claim-runtime';
import type {SnapshotIngressMetrics} from '../../src/social/snapshot-ingress';
import {address} from '@solana/kit';
import '../../src/styles/app.css';
import '../../src/styles/ds33.css';

export type VisualPort={ready:boolean;prompts:()=>number;tick:(score?:readonly [number,number],clockMs?:string)=>void;status:(status:'open'|'paused'|'resolved'|'void')=>void;metrics:()=>SnapshotIngressMetrics|undefined;claims:(kind:'win'|'refund'|null)=>void;journal:()=>readonly JournalRecord[]};
declare global {interface Window {fp020Visual:VisualPort;}}

export async function mount(options:{rest?:boolean;seed?:MarketsProjection;interactiveSimulation?:boolean}={}){
 const endpoint=location.origin;let status:'open'|'paused'|'resolved'|'void'='open',seq=42,metrics:SnapshotIngressMetrics|undefined;
 const seed=structuredClone(options.seed??nativeProjection);let modelMatch=seed.match;
 const selectedInput=()=>seed.markets.find(row=>row.market_id===/^\/markets\/([a-f0-9]{64})$/.exec(location.pathname)?.[1])??seed.markets[0]!;
 const projection=()=>({...structuredClone(seed),...(options.seed?{match:structuredClone(modelMatch)}:{}),context_slot:String(seq),cursor:{seq:String(seq)},markets:seed.markets.map(row=>({...structuredClone(row),observed:{...structuredClone(row.observed),epoch:'0',status}}))});
 let projected=projection();const scene=new URLSearchParams(location.search).get('scene');
 const input=options.seed?selectedInput():nativeProjection.markets[0]!,fixture=await socialFixture({marketId:input.market_id,fixtureId:input.original_terms.fixture_id});
 const nativeFetch=window.fetch.bind(window);window.fetch=(request,init)=>{
  const url=new URL(request instanceof Request?request.url:String(request),location.origin);
  if(url.origin===ENDPOINT)return fixture.fetch(url.href,init);
  if(options.rest&&url.origin===location.origin&&url.pathname==='/markets'){
   if(scene==='loading')return new Promise<Response>(()=>{});
   if(scene==='error')return Promise.resolve(new Response('{}',{status:500}));
   return Promise.resolve(Response.json(scene==='empty'?{...projected,markets:[]}:projected));
  }
  if(url.origin===location.origin)return nativeFetch(request,init);
  throw Error('Nonlocal fixture request refused');
 };
 const account={address:WALLET,publicKey:new Uint8Array(32),chains:[`solana:${WALLET}`],features:['solana:signMessage','solana:signTransaction']};
 // This wallet is deliberately metadata-only. It cannot claim native execution.
 const wallet={version:'1.0.0',name:'FP-020 test wallet',icon:'data:image/svg+xml;base64,PHN2Zy8+',chains:account.chains,accounts:[account],features:{
  'standard:connect':{version:'1.0.0',connect:async()=>({accounts:[account]})},
  'standard:disconnect':{version:'1.0.0',disconnect:async()=>{}},
  'standard:events':{version:'1.0.0',on:()=>()=>{}},
  'solana:signMessage':{version:'1.0.0',signMessage:async(...requests:{message:Uint8Array}[])=>requests.map(request=>({account,signedMessage:request.message,signature:new Uint8Array(64).fill(7),signatureType:'ed25519'}))},
  'solana:signTransaction':{version:'1.0.0',supportedTransactionVersions:['legacy',0],signTransaction:async()=>{throw Error('No native signature in this UI fixture');}}
 }} as unknown as Wallet;getWallets().register(wallet);
 await fixture.auth.login();
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}}),rows=new Map<string,JournalRecord>();let prompts=0,notify=()=>{};
 let pendingWallet:{kind:'purchase'|'claim';resolve:(confirmed:boolean)=>void}|null=null;
 const finishWallet=(confirmed:boolean)=>{const pending=pendingWallet;if(!pending)return;pendingWallet=null;notify();pending.resolve(confirmed);};
 async function completeMetadata(id:string,scope:string,prepared:PreparedOperation,kind:'purchase'|'claim',recheck=()=>{}){
  if(options.interactiveSimulation){
   if(pendingWallet)throw Error('A simulation request is already open');
   prompts++;const confirmed=await new Promise<boolean>(resolve=>{pendingWallet={kind,resolve};notify();});
   if(!confirmed)throw Error('Simulation cancelled');
  }else prompts++;
  recheck();let record=reserveJournal({id,scope,payer:prepared.payer,genesisHash:prepared.genesisHash??WALLET,reviewFingerprint:prepared.reviewFingerprint,messageSha256:prepared.messageSha256},[...rows.values()]);
  record=commitJournalSigned(record,record.revision,'{"simulated":true}','c'.repeat(64));record=transitionJournal(record,record.revision,'finalized',{commitment:'finalized',slot:'42',error:null});rows.set(id,record);notify();return record;
 }
 const runtime:PurchaseRuntime={getPayer:()=>WALLET,invalidate:()=>{},getChain:async terms=>simulatedChain(terms,['open','paused','resolved','void'].indexOf(status)),quote:async(draft,chain)=>{const result=simulatedQuote(draft,chain);return {...result,review:{...result.review,payoutIfWinsNow:draft.gross+5_000_000n,multiplierBps:15000n},prepared:{...result.prepared,...(options.interactiveSimulation?{genesisHash:WALLET}:{}),messageSha256:result.review.fingerprint} as PreparedOperation};},submit:(id,scope,prepared)=>completeMetadata(id,scope,prepared,'purchase'),list:async()=>[...rows.values()],track:async()=>{},walletSlot:<span>{options.interactiveSimulation?'Simulated wallet · confirmation required':'Test wallet · 1111…1111'}</span>};
 const catalogue=seed.markets.map(({market_id,question_key,terms_hash,original_terms})=>({market_id,question_key,terms_hash,original_terms}));
 let claimReview:ClaimReviewSnapshot|null=null,claimPrepared:PreparedOperation|null=null,claimKind:'win'|'refund'|null=null,claimComplete=false,claimGeneration=0;
 const claimRuntime:ClaimRuntime={invalidate:()=>{claimGeneration++;claimReview=null;claimPrepared=null;},read:()=>claimReview,prepare:async draft=>{
  if(options.interactiveSimulation&&claimComplete)throw Error('Simulated claim already completed');
  const amount=claimKind==='refund'?10_000_000n:15_000_000n,marketId=options.seed?selectedInput().market_id:input.market_id;
  const fingerprint=options.interactiveSimulation?await hashBytes(new TextEncoder().encode(JSON.stringify(['model-claim',marketId,draft.kind,String(amount),WALLET]))):'d'.repeat(64);
  claimReview={fingerprint,kind:draft.kind,amount,winnings:claimKind==='win'?amount:0n,cashback:0n,refund:claimKind==='refund'?amount:0n,recipient:WALLET,ledgerBalance:20_000_000n,wallet:WALLET,network:'simulated',mint:WALLET,account:WALLET,scope:options.interactiveSimulation?'model-claim-'+marketId:'presentation-only',asOf:'simulated presentation',solFee:5000n,rent:0n,solTotal:5000n,solCap:5000n,payerLamports:100000n};
  claimPrepared={payer:WALLET,reviewFingerprint:fingerprint,...(options.interactiveSimulation?{genesisHash:WALLET,messageSha256:fingerprint}:{})} as PreparedOperation;
  return {review:claimReview,prepared:claimPrepared};
 },submit:async(id,scope,prepared)=>{
  if(!options.interactiveSimulation)throw Error('Simulated claim presentation cannot sign');
  const token=claimGeneration,captured=claimPrepared;
  const recheck=()=>{if(claimComplete||!captured||claimGeneration!==token||claimReview?.fingerprint!==prepared.reviewFingerprint||scope!==claimReview.scope||prepared.payer!==captured.payer||prepared.genesisHash!==captured.genesisHash||prepared.messageSha256!==captured.messageSha256||prepared.reviewFingerprint!==captured.reviewFingerprint)throw Error('Simulated claim review changed');};
  recheck();const record=await completeMetadata(id,scope,prepared,'claim',recheck);claimComplete=true;notify();return record;
 },list:runtime.list,track:async()=>{throw Error('No simulated claim transaction');},resend:async()=>{throw Error('No simulated claim transaction');}};
 window.fp020Visual={ready:true,prompts:()=>prompts,tick:(score,clockMs)=>{seq++;if(options.seed){modelMatch={...modelMatch!,...(score?{score:[...score]}:{}),...(clockMs?{clock_ms:clockMs}:{})};projected=projection();}else projected={...projection(),match:score?{...nativeProjection.match!,score:[...score]}:nativeProjection.match};client.setQueryData(['markets',endpoint],projected);},status:next=>{status=next;seq++;projected=projection();client.setQueryData(['markets',endpoint],projected);},metrics:()=>metrics,claims:kind=>{claimKind=kind;notify();},journal:()=>[...rows.values()]};
 function Fixture(){const [,render]=useReducer(value=>value+1,0);notify=render;const claims:AppClaims|undefined=claimKind?{runtime:claimRuntime,market:address(WALLET),marketId:options.seed?selectedInput().market_id:input.market_id,status:'ready',referralBalance:20_000_000n,pendingUnswept:0n}:undefined;return <QueryClientProvider client={client}><p>Local test harness</p>{(options.seed||options.interactiveSimulation)&&<p>MODEL · Scripted score, clock and settlement; metadata simulation only.</p>}{claimKind&&<p>Simulated claim presentation</p>}{claimComplete&&<p>Simulated claim complete</p>}<App endpoint={options.rest?endpoint:null} catalogue={catalogue} claims={claims} onSnapshotMetrics={next=>{metrics=next;}} runtime={runtime} socialEndpoint={ENDPOINT} auth={fixture.auth} demoMode={options.seed||options.interactiveSimulation?"local-rehearsal":undefined}/>{options.interactiveSimulation&&<Dialog.Root open={pendingWallet!==null} onOpenChange={open=>{if(!open)finishWallet(false);}}><Dialog.Portal><Dialog.Overlay className="review-overlay"/><Dialog.Content className="review-dialog"><Dialog.Title>Simulated wallet request</Dialog.Title><Dialog.Description>Metadata simulation only. No funds move and no balance change is proved.</Dialog.Description><p>{pendingWallet?.kind==='claim'?'Simulated claim':'Simulated purchase'}</p><button type="button" onClick={()=>finishWallet(true)}>Confirm simulation</button><button type="button" onClick={()=>finishWallet(false)}>Cancel</button></Dialog.Content></Dialog.Portal></Dialog.Root>}</QueryClientProvider>;}
 createRoot(document.getElementById('root')!).render(<Fixture/>);
}
