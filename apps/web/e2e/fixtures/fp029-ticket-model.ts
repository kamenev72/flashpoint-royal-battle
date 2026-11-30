/** Importable MODEL quote mechanism for FP-029 design fixtures (ticket owner). No provider, signing, transfer or money execution. */
import {useEffect,useState} from 'react';
import type {ImmutableTerms} from '@flashpoint/client';
import type {PurchaseDraft,ReviewSnapshot} from '../../src/purchases/trade-types';
const Q64=1n<<64n;
const up=(thousandths:bigint)=>(Q64*thousandths+999n)/1000n;
/** Illustrative MODEL quote (25 USDC → 13.01 shares at 1.883, payout ≈ 41.20). Labelled MODEL wherever it is shown. */
export function modelReview(terms:ImmutableTerms,wallet='MODEL1111111111111111111111111111111111111'):ReviewSnapshot {
 return {fingerprint:'model',question:terms.question,outcomeLabel:terms.outcomes[0]!.label,referrer:null,gross:25_000_000n,fee:500_000n,net:24_500_000n,quotedShares:up(13010n),minShares:up(12880n),averagePrice:1_883_000n,impactBps:120n,payoutIfWinsNow:41_200_000n,payoutDelta:41_200_000n,multiplierBps:16480n,averagePriceMicroPerShare:1_883_000n,coldOutcome:false,solFee:5000n,rent:0n,solTotal:5000n,solCap:5000n,payerLamports:1_000_000_000n,wallet,network:'local',mint:'MODEL mint',terms:terms.termsHash,asOf:'MODEL slot 42',toleranceBps:1000};
}
/** Types into the ticket amount field like a user, so the panel runs its own debounce → quote → admission path. */
export function typeAmount(text:string,root:ParentNode=document):void {
 const input=root.querySelector<HTMLInputElement>('.trade-panel input[inputmode="decimal"]');if(!input)return;
 Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value')!.set!.call(input,text);input.dispatchEvent(new Event('input',{bubbles:true}));
}
/** Spread LAST into <TradePanel … {...useModelQuote(terms,{autoAmount:'25.00'})}/>: review/currentFingerprint/onQuote/onChange answer every draft with a MODEL quote,
 * and onSign is a MODEL no-op — it never signs, sends or counts a signature, even though the MODEL quote is admitted so the CTA looks enabled. */
export function useModelQuote(terms:ImmutableTerms,{autoAmount}:{autoAmount?:string}={}){
 const [review,setReview]=useState<ReviewSnapshot|null>(null),[count,setCount]=useState(0);
 useEffect(()=>{if(autoAmount){const timer=setTimeout(()=>typeAmount(autoAmount),30);return()=>clearTimeout(timer);}},[autoAmount]);
 return {review,currentFingerprint:review?.fingerprint??null,
  onQuote:async(draft:PurchaseDraft)=>{const n=count+1;setCount(n);setReview({...modelReview(terms),fingerprint:'model-'+n,gross:draft.gross,outcomeLabel:terms.outcomes.find(o=>o.index===draft.outcome)!.label,toleranceBps:draft.toleranceBps});},
  onChange:()=>setReview(null),
  onSign:async(_snapshot:ReviewSnapshot)=>{/* MODEL no-op: no wallet, no signature, no transfer. */}} as const;
}
