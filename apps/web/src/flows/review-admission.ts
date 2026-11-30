import {useRef,useState} from 'react';
import type {ReviewSnapshot} from '../purchases/trade-types';

const stable=(v:ReviewSnapshot)=>JSON.stringify(v,(_,x)=>typeof x==='bigint'?x.toString():x);
export const validSol=(value:unknown):value is bigint=>typeof value==='bigint'&&value>=0n&&value<1n<<64n;
/** The current summary must still be the first summary displayed for this fingerprint. */
export function admitReview(review:ReviewSnapshot,displayedSnapshot:ReviewSnapshot|null,currentFingerprint:string|null):boolean {
 const unchanged=displayedSnapshot!==null&&stable(displayedSnapshot)===stable(review);
 const completeSol=validSol(review.solFee)&&validSol(review.rent)&&validSol(review.solTotal)&&validSol(review.solCap)&&validSol(review.payerLamports)&&review.solFee+review.rent===review.solTotal&&review.solCap===review.solTotal&&review.payerLamports>=review.solCap;
 return completeSol&&unchanged&&review.fingerprint===currentFingerprint&&review.solFee!==null&&review.rent!==null&&review.gross>0n&&review.fee+review.net===review.gross&&review.minShares<=review.quotedShares;
}
export function useDisplayedSnapshot(review:ReviewSnapshot|null):ReviewSnapshot|null {
 const captured=useRef(new Map<string,ReviewSnapshot>());
 if(review===null)return null;
 let snapshot=captured.current.get(review.fingerprint);
 if(snapshot===undefined){snapshot=Object.freeze({...review});captured.current.set(review.fingerprint,snapshot);}
 return snapshot;
}
/** The ref closes the double-click window before React can render the busy state. */
export function usePendingGuard(){
 const pending=useRef(false);
 const [busy,setBusy]=useState(false);
 return {busy,acquire:()=>{if(pending.current)return false;pending.current=true;setBusy(true);return true;},release:()=>{pending.current=false;setBusy(false);}};
}
