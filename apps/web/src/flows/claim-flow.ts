import {useRef,useState} from 'react';
import {address} from '@solana/kit';
import {U64_MAX,type PreparedOperation} from '@flashpoint/client';
import {copy} from '../copy';
import type {AppClaims} from '../app';
import type {ClaimDraft,ClaimRuntime} from '../claims/claim-runtime';
import type {ClaimReviewSnapshot} from '../claims/claim-review';
import {stable} from '../purchases/purchase-admission';
import type {FlowJournal} from './purchase-flow';
type AppClaimReview=Readonly<{runtime:ClaimRuntime;id:string;review:ClaimReviewSnapshot;prepared:PreparedOperation}>;
type ReferralState=Readonly<{status:AppClaims['status'];referralBalance?:bigint|null}>;
/** Both the button and preparation use this complete manual referral predicate. */
export function referralClaimEnabled(claims:ReferralState|undefined,draft:ClaimDraft|null):boolean {
 if(!claims||claims.status==='loading'||!draft||draft.kind!=='claim_referral'||typeof draft.amount!=='bigint'||typeof claims.referralBalance!=='bigint'||claims.referralBalance<0n||claims.referralBalance>U64_MAX||draft.amount<10_000_000n||draft.amount>U64_MAX||draft.amount>claims.referralBalance)return false;
 try{return typeof draft.recipient==='string'&&address(draft.recipient)===draft.recipient;}catch{return false;}
}
function freezeCapture<T>(value:T):T {
 if(value!==null&&typeof value==='object'){for(const nested of Object.values(value))freezeCapture(nested);Object.freeze(value);}return value;
}
export function useClaimFlow({claims,getSettlementMatches,journal:journalState}:{claims?:AppClaims;getSettlementMatches:()=>boolean;journal:FlowJournal}){
 const [claimReview,setClaimReview]=useState<AppClaimReview|null>(null),[claimPanelGeneration,setClaimPanelGeneration]=useState(0);
 const claimGeneration=useRef(0),activeClaim=useRef<AppClaimReview|null>(null);
 const journal=journalState.source,setRecords=journalState.setRecords,setError=journalState.setError;
 const invalidateClaim=()=>{claimGeneration.current++;claims?.runtime.invalidate();activeClaim.current=null;setClaimReview(null);if(claims)setClaimPanelGeneration(value=>value+1);};
 const disposeClaim=()=>{claimGeneration.current++;claims?.runtime.invalidate();activeClaim.current=null;};
 async function prepareClaim(draft:ClaimDraft){
  const settlementMatches=getSettlementMatches();
  // A plain position claim needs a ready claim; the valve only an offered valve on a claim not ready.
  if(!claims||claims.status==='loading'||draft.kind==='settle_position'&&(!settlementMatches||draft.market!==claims.market||(draft.allow?draft.allow.valve!==true||claims.status!=='unavailable'||claims.bonus?.valve!==true:claims.status!=='ready')))throw Error(copy.claimUnverified);
  if(draft.kind==='claim_referral'&&!referralClaimEnabled(claims,draft))throw Error(copy.claimUnverified);
  const token=++claimGeneration.current,ports=claims.runtime;activeClaim.current=null;setClaimReview(null);
  const result=await ports.prepare(draft);
  if(claimGeneration.current!==token)throw Error(copy.claimChanged);
  const captured=freezeCapture(structuredClone(result));
  const next=Object.freeze({runtime:ports,id:crypto.randomUUID(),prepared:captured.prepared,review:captured.review});activeClaim.current=next;setClaimReview(next);
 }
 async function signClaim(snapshot:ClaimReviewSnapshot){
  const settlementMatches=getSettlementMatches();
  const active=activeClaim.current,token=claimGeneration.current;
  if(!active||!journal||active.runtime!==claims?.runtime||active.review.kind==='settle_position'&&!settlementMatches||stable(snapshot)!==stable(active.review)||snapshot.fingerprint!==active.prepared.reviewFingerprint||active.runtime.read()?.fingerprint!==snapshot.fingerprint)throw Error(copy.claimReviewChanged);
  const journalToken=journalState.getGeneration();
  const result=await active.runtime.submit(active.id,active.review.scope,active.prepared);
  if(claimGeneration.current!==token||activeClaim.current!==active)return;
  activeClaim.current=null;setClaimReview(null);
  if(result.state==='reserved')setError(copy.walletUnresolved);
  try{const rows=await journal.list();if(claimGeneration.current===token&&journalState.getGeneration()===journalToken)setRecords(rows);}catch{if(claimGeneration.current===token&&journalState.getGeneration()===journalToken)setError(copy.journalRetained);}
 }
 return {claimReview,claimPanelGeneration,prepareClaim,signClaim,invalidateClaim,disposeClaim};
}
