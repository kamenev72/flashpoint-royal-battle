import {getProgramDerivedAddress} from '@solana/kit';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS,validateJournalRecord,type JournalRecord} from '@flashpoint/client';
import type {ReviewSnapshot} from '../purchases/trade-types';
export type ShareDisplayContext=Readonly<{match?:string;question:string;outcome?:string}>;
export type PurchaseDisplayContext=Readonly<{match?:string;question:string;outcomes?:readonly Readonly<{index:number;label:string}>[]}>;
export type MarketCandidate=Readonly<{marketId:string;context?:ShareDisplayContext}>;
export type PurchaseShareCapture=Readonly<{kind:'purchase';id:string;scope:string;payer:string;marketId:string;outcome:number;reviewFingerprint:string;messageSha256:string;snapshot:ReviewSnapshot;context:ShareDisplayContext}>;
/** A finite display index of SDK-verified candidates, never an admission check. */
export async function indexShareCandidates(candidates:readonly MarketCandidate[]):Promise<ReadonlyMap<string,MarketCandidate>>{
 const entries=await Promise.all(candidates.filter(candidate=>/^[a-f0-9]{64}$/.test(candidate.marketId)).map(async candidate=>{
  const bytes=Uint8Array.from(candidate.marketId.match(/../g)!,part=>parseInt(part,16));
  const [market]=await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[new TextEncoder().encode('market'),bytes]});
  return [market,candidate] as const;
 }));return new Map(entries);
}
/** UI association only. Existing SDK validation owns journal semantics. */
export function matchesPurchaseCapture(record:unknown,capture:PurchaseShareCapture|undefined):boolean{
 if(!capture)return false;
 try{const current=validateJournalRecord(record);return current.id===capture.id&&current.scope===capture.scope&&current.payer===capture.payer&&current.reviewFingerprint===capture.reviewFingerprint&&current.messageSha256===capture.messageSha256;}catch{return false;}
}
export function purchaseShareLink(capture:PurchaseShareCapture,search=location.search):string{
 const params=new URLSearchParams({o:String(capture.outcome),referrer:capture.payer}),api=new URLSearchParams(search).get('api');
 if(api!==null)params.set('api',api);return `/markets/${capture.marketId}?${params}`;
}
export function finalizedPurchaseCapture(record:JournalRecord,capture:PurchaseShareCapture|undefined,wallet:string|null|undefined):PurchaseShareCapture|null{
 if(!capture||wallet!==capture.payer||!matchesPurchaseCapture(record,capture))return null;
 const current=validateJournalRecord(record);return current.state==='finalized'&&current.status?.error===null?capture:null;
}
