/** Local MODEL purchase adapter. It never signs or submits a chain transaction. */
import {hashBytes,reserveJournal,commitJournalSigned,transitionJournal,type ImmutableTerms,type JournalRecord,type PreparedOperation} from '@flashpoint/client';
import {address} from '@solana/kit';
import type {ReactNode} from 'react';
import type {PurchaseRuntime} from '../../src/app';
import type {ChainAdmission} from '../../src/markets/market-model';
import {minuteLabel,type MatchTimeControl} from '../../src/markets/time-control';
import {currentModelStateKey,modelStateKey} from '../../src/purchases/model-ticket';
import {estimatePayout} from '../../src/purchases/payout-estimate';
import type {PurchaseDraft,ReviewSnapshot} from '../../src/purchases/trade-types';
import {EVIDENCE,MODEL_GENESIS,WALLET} from './fp039-constants';
import type {EnginePort} from './fp039-engine-port';
import {isLeadKey,LEAD_NEUTRAL} from './fp039-match-script';
import type {ModelSeed} from './fp039-seed';
import {EngineError,MAX_ENTRIES,MAX_ENTRY_GROSS,MIN_ENTRY_GROSS,type BuyPreview,type BuyRequest} from './fp039-timeline';
export type WalletRequest=Readonly<{kind:'purchase';question:string;outcomeLabel:string;gross:bigint;minute:string;tokensQ64?:bigint}>;
export type ModelWallet=Readonly<{confirm:(request:WalletRequest)=>Promise<boolean>}>;
export type ModelJournal=Readonly<{list:()=>Promise<readonly JournalRecord[]>;rows:()=>readonly JournalRecord[];clear:()=>void;stage:(id:string,scope:string,prepared:PreparedOperation,slot:string)=>()=>JournalRecord;finalize:(id:string,scope:string,prepared:PreparedOperation,slot:string)=>JournalRecord}>;
const MODEL_PACKET='{"simulated":true}',MODEL_PACKET_SHA256='4b3d969985468b0bedf7cd6f4e796dfe2a8e08d226fe596ca9eb822ba84505cb';
/** SDK states describe this local synthetic journal only, never native finality. */
export function createModelJournal():ModelJournal{
 const records=new Map<string,JournalRecord>();
 function stage(id:string,scope:string,prepared:PreparedOperation,slot:string):()=>JournalRecord{
  if(records.has(id))throw Error('MODEL journal id already exists');
  let record=reserveJournal({id,scope,payer:prepared.payer,genesisHash:prepared.genesisHash,reviewFingerprint:prepared.reviewFingerprint,messageSha256:prepared.messageSha256},[...records.values()]);
  record=commitJournalSigned(record,record.revision,MODEL_PACKET,MODEL_PACKET_SHA256);
  record=transitionJournal(record,record.revision,'finalized',{commitment:'finalized',slot,error:null});
  return ()=>{if(records.has(id))throw Error('MODEL journal id already exists');records.set(id,record);return record;};
 }
 return Object.freeze({list:async()=>Object.freeze([...records.values()]),rows:()=>Object.freeze([...records.values()]),clear:()=>records.clear(),stage,finalize:(id:string,scope:string,prepared:PreparedOperation,slot:string)=>stage(id,scope,prepared,slot)()});
}
type ChainMeta=Readonly<{key:string;stop:number;tick:number;revision:number;stateKey:string}>;
type Quote=Readonly<{fingerprint:string;meta:ChainMeta;chain:ChainAdmission;request:BuyRequest;fill:BuyPreview;review:ReviewSnapshot;prepared:PreparedOperation}>;
export type ModelPurchaseDeps=Readonly<{port:EnginePort;seed:ModelSeed;control:MatchTimeControl;wallet:ModelWallet;journal:ModelJournal;sessionExpiresAt:number;now:()=>number;onEntry:()=>void;contextSlot:()=>bigint;walletSlot?:ReactNode}>;
export function createModelPurchaseRuntime(deps:ModelPurchaseDeps):PurchaseRuntime&Readonly<{clearQuotes:()=>void;quoteAttempts:()=>number}>{
 const {port,seed,control,wallet,journal}=deps,chains=new Map<string,ChainAdmission>(),chainMeta=new WeakMap<ChainAdmission,ChainMeta>(),quotes=new Map<string,Quote>();
 // The quote being signed survives replay-driven invalidation while its wallet request is open.
 let signing:Quote|null=null,quoteAttempts=0;
 const stateKey=()=>{const snapshot=control.getSnapshot(),key=modelStateKey(snapshot.committed.minute,snapshot.committed.sub,port.current().revision,snapshot.tick??0);if(currentModelStateKey(control)!==key)throw Error('Stale');return key;};
 /** Quote and the pre-wallet check need the committed minute on screen (a stale minute never signs). After the
  * wallet confirms, the buy is frozen at its quoted stop (operator 2026-10-25: buying never pauses the replay):
  * only the entries revision, the session and the market at that stop must still hold. */
 function rest(meta:ChainMeta,ownHeld=false,frozen=false):void{
  const snapshot=control.getSnapshot(),current=port.current(),now=deps.now();
  if(meta.revision!==current.revision||!frozen&&meta.stateKey!==stateKey()||snapshot.dragging||snapshot.held&&!ownHeld||!Number.isFinite(now)||now>=deps.sessionExpiresAt||current.market(meta.key,meta.stop,meta.tick).status!=='open')throw Error('Stale');
 }
 function retain<K,V>(map:Map<K,V>,key:K,value:V,max:number):void{map.delete(key);map.set(key,value);if(map.size>max)map.delete(map.keys().next().value!);}
 async function getChain(terms:ImmutableTerms):Promise<ChainAdmission>{
  const key=seed.specOf.get(terms.marketId),verified=key?seed.terms.get(key):null;
  if(!key||!verified||verified.termsHash!==terms.termsHash)throw Error('MODEL market unknown');
  const current=port.current(),snapshot=control.getSnapshot(),at=snapshot.committed,stop=current.stopAt(at.minute,at.sub??undefined),tick=snapshot.tick??0,model=current.market(key,stop,tick);
  if(model.status==='unborn')throw Error('MODEL market not born at this minute');const modelKey=stateKey(),slot=deps.contextSlot();
  if(typeof slot!=='bigint'||slot<0n)throw Error('MODEL projection slot unavailable');
  const cacheKey=terms.marketId+'|'+modelKey,existing=chains.get(cacheKey);if(existing?.contextSlot===slot)return existing;
  const chain=Object.freeze({terms:verified,status:model.statusCode!,epoch:model.epoch,economics:model,sourceHealthy:true,contextSlot:slot,genesis:MODEL_GENESIS,expiresAt:deps.sessionExpiresAt,modelStateKey:modelKey});
  chainMeta.set(chain,Object.freeze({key,stop,tick,revision:current.revision,stateKey:modelKey}));retain(chains,cacheKey,chain,256);return chain;
 }
 function preview(request:BuyRequest):BuyPreview{
  try{return port.preview(request);}catch(error){if(error instanceof EngineError){if(error.kind==='invalid_amount')throw Error('MODEL buys are 1–10,000 TEST USDC');if(error.kind==='entries_limit')throw Error('MODEL limit: 32 buys. Reset my buys to buy again.');if(error.kind==='market_not_open')throw Error('Market '+error.detail+' at this minute');}throw error;}
 }
 async function quote(draft:PurchaseDraft,chain:ChainAdmission):Promise<{review:ReviewSnapshot;prepared:PreparedOperation}>{
  quoteAttempts++;
  const meta=chainMeta.get(chain);if(!meta||chain.modelStateKey!==meta.stateKey||chain.status!==0)throw Error('Stale');rest(meta);
  if(typeof draft.gross!=='bigint'||draft.gross<MIN_ENTRY_GROSS||draft.gross>MAX_ENTRY_GROSS)throw Error('MODEL buys are 1–10,000 TEST USDC');
  if(port.current().entries.length>=MAX_ENTRIES)throw Error('MODEL limit: 32 buys. Reset my buys to buy again.');
  if(!Number.isInteger(draft.outcome)||!chain.terms.outcomes.some(o=>o.index===draft.outcome)||!Number.isInteger(draft.toleranceBps)||draft.toleranceBps<0||draft.toleranceBps>10000||draft.referrer!==null&&typeof draft.referrer!=='string')throw Error('Invalid MODEL draft');
  if(draft.referrer!==null)address(draft.referrer);
  const request=Object.freeze({market:meta.key,outcome:draft.outcome,grossMicro:draft.gross,stop:meta.stop,tick:meta.tick,referred:draft.referrer!==null,expectedRevision:meta.revision}),fill=preview(request);
  if(fill.fee+fill.net!==draft.gross)throw Error('MODEL fill conservation');
  const estimate=estimatePayout({gross:draft.gross,prev:fill.prevShares,preP:fill.preP,event:fill}),fingerprint=await hashBytes(new TextEncoder().encode(JSON.stringify(['fp039-model-quote-v1',chain.terms.marketId,meta.stateKey,String(draft.gross),draft.outcome,draft.toleranceBps,draft.referrer,String(fill.shares),String(fill.fee),String(fill.net),String(fill.cashback),chain.epoch])));rest(meta);
  const at=port.current().stops[meta.stop];
  const review:ReviewSnapshot=Object.freeze({fingerprint,question:seed.labels.get(meta.key)!,outcomeLabel:chain.terms.outcomes.find(o=>o.index===draft.outcome)!.label,referrer:draft.referrer,gross:draft.gross,fee:fill.fee,cashback:fill.cashback,net:fill.net,quotedShares:fill.shares,minShares:fill.shares*BigInt(10000-draft.toleranceBps)/10000n,...estimate,averagePrice:estimate.averagePriceMicroPerShare,solFee:5000n,rent:0n,solTotal:5000n,solCap:5000n,payerLamports:100000n,wallet:EVIDENCE.wallet,network:'MODEL · simulated',mint:EVIDENCE.currency,terms:chain.terms.termsHash,asOf:'MODEL · '+minuteLabel(at),toleranceBps:draft.toleranceBps,modelStateKey:meta.stateKey});
  // MODEL-only compatibility identity for PurchaseRuntime; unknown is deliberate.
  // This is not a native PreparedOperation: there are no wire bytes, signers or signature.
  // SOL fields above are the accepted MODEL display parameters, no debit proof.
  const prepared=Object.freeze({payer:WALLET,genesisHash:MODEL_GENESIS,reviewFingerprint:fingerprint,messageSha256:fingerprint} satisfies Pick<PreparedOperation,'payer'|'genesisHash'|'reviewFingerprint'|'messageSha256'>) as unknown as PreparedOperation;
  retain(quotes,fingerprint,Object.freeze({fingerprint,meta,chain,request,fill,review,prepared}),32);return {review,prepared};
 }
 async function submit(id:string,scope:string,prepared:PreparedOperation):Promise<JournalRecord>{
  const q=quotes.get(prepared.reviewFingerprint);
  if(!q||scope!=='buy-'+WALLET+'-'+q.chain.terms.marketId||typeof id!=='string'||!/^[0-9A-Za-z-]{1,64}$/.test(id)||journal.rows().some(r=>r.id===id)||port.current().entries.some(e=>e.id===id)||prepared.payer!==q.prepared.payer||prepared.genesisHash!==q.prepared.genesisHash||prepared.messageSha256!==q.prepared.messageSha256)throw Error('Simulated review changed');
  rest(q.meta);control.setHold(true);signing=q;
  try{
   const confirmed=await wallet.confirm({kind:'purchase',question:q.review.question,outcomeLabel:(q.meta.key==='mw-ft'&&q.request.outcome===2?'Draw':isLeadKey(q.meta.key)&&q.request.outcome===2?LEAD_NEUTRAL:q.review.outcomeLabel),gross:q.review.gross,minute:minuteLabel(port.current().stops[q.meta.stop]),tokensQ64:q.fill.shares});
   if(!confirmed)throw Error('Simulation cancelled');rest(q.meta,true,true);if(quotes.get(q.fingerprint)!==q)throw Error('Simulated review changed');
   const accept=journal.stage(id,scope,prepared,String(deps.contextSlot()));
   port.commit({...q.request,id},{shares:q.fill.shares,fee:q.fill.fee,net:q.fill.net});const record=accept();quotes.delete(q.fingerprint);deps.onEntry();return record;
  }finally{if(signing===q)signing=null;control.setHold(false);}
 }
 const clear=()=>{quotes.clear();if(signing)quotes.set(signing.fingerprint,signing);};
 return Object.freeze({getPayer:()=>WALLET,getChain,quote,quoteAttempts:()=>quoteAttempts,submit,list:journal.list,track:async()=>{},invalidate:clear,clearQuotes:clear,walletSlot:deps.walletSlot});
}
