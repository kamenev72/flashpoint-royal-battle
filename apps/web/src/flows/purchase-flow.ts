import {useCallback,useEffect,useRef,useState} from 'react';
import {type ImmutableTerms,type JournalRecord,type PreparedOperation} from '@flashpoint/client';
import {copy} from '../copy';
import type {PurchaseRuntime} from '../app';
import type {ChainAdmission} from '../markets/market-model';
import type {PurchaseDraft,ReviewSnapshot} from '../purchases/trade-types';
import {admitReview,useDisplayedSnapshot,usePendingGuard} from './review-admission';
import {matchesPurchaseCapture,finalizedPurchaseCapture,type PurchaseShareCapture,type PurchaseDisplayContext} from '../social/share-context';

type JournalSource=Readonly<{list:()=>Promise<readonly JournalRecord[]>;track:(id:string)=>Promise<unknown>}>;
export type FlowJournal=Readonly<{source:JournalSource|undefined;getGeneration:()=>number;setRecords:(rows:readonly JournalRecord[])=>void;setError:(error:string|null)=>void}>;
export type PurchaseFlowArgs=Readonly<{runtime?:PurchaseRuntime;journal?:JournalSource;chain:ChainAdmission|null;terms:ImmutableTerms|null;attribution:Readonly<{referrer:string|null;error:string|null}>;getGeneration:()=>number;getAdmissionReason:()=>string|null;ingressReady:()=>boolean;publicWallet?:string|null;displayContext?:PurchaseDisplayContext;getShareContext?:()=>PurchaseDisplayContext|undefined;getModelStateKey?:()=>string|undefined}>;
export function usePurchaseFlow({runtime,journal,chain,terms,attribution,getGeneration,getAdmissionReason,ingressReady,publicWallet,displayContext,getShareContext,getModelStateKey}:PurchaseFlowArgs){
 const [quoteRevision,setQuoteRevision]=useState(0);
 const [review,setReview]=useState<{review:ReviewSnapshot;prepared:PreparedOperation}|null>(null),[records,setRecords]=useState<readonly JournalRecord[]>([]),[error,setError]=useState<string|null>(null);
 const captures=useRef(new Map<string,PurchaseShareCapture>()),shareGeneration=useRef(0);
 const [,setShareRevision]=useState(0);
 const clearShares=useCallback(()=>{shareGeneration.current++;captures.current.clear();setShareRevision(value=>value+1);},[]);
 useEffect(()=>{clearShares();return()=>{shareGeneration.current++;captures.current.clear();};},[journal,runtime,publicWallet,clearShares]);
 const draftVersion=useRef(0),fingerprint=useRef<string|null>(null),currentDraft=useRef<PurchaseDraft|null>(null),journalGeneration=useRef(0);
 const generation={get current(){return getGeneration();}},model={get admissionReason(){return getAdmissionReason();}},ingress={current:{admissionReady:ingressReady}};
 const displayed=useDisplayedSnapshot(review?.review??null),pending=usePendingGuard();
 const invalidate=()=>{runtime?.invalidate();draftVersion.current++;fingerprint.current=null;setReview(null);currentDraft.current=null;setQuoteRevision(v=>v+1);};
 useEffect(()=>{const token=++journalGeneration.current;journal?.list().then(rows=>{if(journalGeneration.current===token)setRecords(rows);}).catch(()=>{if(journalGeneration.current===token)setError(copy.journalUnavailable);});return()=>{journalGeneration.current++;};},[journal]);
 async function quote(draft:PurchaseDraft){if(attribution.error)throw Error(attribution.error);if(!runtime||!chain||model.admissionReason||draft.referrer!==attribution.referrer||ingress.current&&!ingress.current.admissionReady())throw Error(copy.purchaseUnverified);const token=generation.current,version=++draftVersion.current;const capturedDraft=Object.freeze({...draft});currentDraft.current=capturedDraft;const result=await runtime.quote(draft,chain);if(token!==generation.current||version!==draftVersion.current)throw Error(copy.marketChanged);if(result.review.modelStateKey!==getModelStateKey?.()||result.review.modelStateKey!==chain.modelStateKey)throw Error(copy.marketChanged);fingerprint.current=result.review.fingerprint;setReview(result);}
 async function sign(snapshot:ReviewSnapshot){
  if(!runtime||!review||attribution.error||model.admissionReason||snapshot.referrer!==attribution.referrer||ingress.current&&!ingress.current.admissionReady()||snapshot.fingerprint!==fingerprint.current||snapshot.fingerprint!==review.prepared.reviewFingerprint||snapshot.modelStateKey!==getModelStateKey?.()||snapshot.modelStateKey!==chain?.modelStateKey)throw Error(copy.reviewChanged);
  const draft=currentDraft.current,outcome=draft&&chain?.terms.outcomes.find(o=>o.index===draft.outcome);
  if(!draft||!outcome||snapshot.gross!==draft.gross||snapshot.outcomeLabel!==outcome.label||snapshot.toleranceBps!==draft.toleranceBps||snapshot.referrer!==draft.referrer||!admitReview(snapshot,displayed,fingerprint.current)||!admitReview(review.review,displayed,fingerprint.current)||!pending.acquire())throw Error(copy.reviewChanged);
  try{
   const token=journalGeneration.current;
   const id=crypto.randomUUID(),scope='buy-'+review.prepared.payer+'-'+(terms?.marketId??'unknown'),shareToken=shareGeneration.current;
   // Only the first displayed, admitted summary supplies this ephemeral UI capture.
   let capture:PurchaseShareCapture|undefined;
   try{const shown=getShareContext?.()??displayContext,selectedLabel=shown?.outcomes?.find(value=>value.index===draft.outcome)?.label;
    capture=Object.freeze({kind:'purchase',id,scope,payer:review.prepared.payer,marketId:chain!.terms.marketId,outcome:draft.outcome,reviewFingerprint:review.prepared.reviewFingerprint,messageSha256:review.prepared.messageSha256,snapshot:displayed!,context:Object.freeze({match:shown?.match,question:shown?.question??'Market purchase',outcome:selectedLabel??`Outcome ${draft.outcome+1}`})});
   }catch{/* Missing presentation must never refuse the native purchase. */}
   const result=await runtime.submit(id,scope,review.prepared);fingerprint.current=null;setReview(null);currentDraft.current=null;
   if(capture&&journalGeneration.current===token&&shareGeneration.current===shareToken&&matchesPurchaseCapture(result,capture)){captures.current.set(id,capture);setShareRevision(value=>value+1);}
   const rows=await runtime.list();if(journalGeneration.current===token)setRecords(rows);if(result.state==='reserved'&&journalGeneration.current===token)setError(copy.walletUnresolved);
  }finally{pending.release();}
 }
 async function track(id:string){
  if(!journal)throw Error(copy.trackingUnavailable);const token=journalGeneration.current;
  await journal.track(id);if(journalGeneration.current!==token)return;
  const rows=await journal.list();if(journalGeneration.current===token)setRecords(rows);
 }
 function shareFor(record:JournalRecord,wallet:string|null|undefined=publicWallet):PurchaseShareCapture|null{
  const current=records.find(value=>value.id===record.id&&value.revision===record.revision&&value.state===record.state);
  return current&&matchesPurchaseCapture(record,captures.current.get(record.id))?finalizedPurchaseCapture(current,captures.current.get(record.id),wallet):null;
 }
 const journalState:FlowJournal={source:journal,getGeneration:()=>journalGeneration.current,setRecords,setError};
 return {review,displayed,records,error,quote,sign,invalidate,track,pending:pending.busy,quoteRevision,currentFingerprint:fingerprint.current,journal:journalState,shareFor,clearShares};
}
