import type {MarketEconomics} from './market-economics';
import {copy} from '../copy';
import {verifyChainTerms,type ImmutableTerms,type MarketsProjection,type WireAccount} from '@flashpoint/client';
import type {MarketPresentation} from './market-view';
export type ChainAdmission=Readonly<{terms:ImmutableTerms;status:number;contextSlot:bigint;epoch:number;genesis:string;sourceHealthy:boolean;expiresAt:number;economics?:MarketEconomics|null;
 /** MODEL only: state of the committed economics; absent in production. */
 modelStateKey?:string}>;
export function admissionReason(chain:ChainAdmission|null,now=Date.now()):string|null {
 if(!chain)return copy.chainUnverified;
 if(chain.expiresAt<=now)return copy.chainStale;
 if(!chain.sourceHealthy)return copy.sourceUnverified;
 if(chain.status!==0)return copy.admissionClosed;
 return null;
}
export async function admitChainMarket(input:{account:WireAccount;program:string;terms:ImmutableTerms;genesis:string;contextSlot:bigint;sourceHealthy:boolean;expiresAt:number}):Promise<ChainAdmission>{
 const m=await verifyChainTerms(input.account,input.program,input.terms);
 if(input.contextSlot<0n||!Number.isFinite(input.expiresAt))throw Error('Current market bounds');
 return Object.freeze({terms:input.terms,status:m.status===0&&m.admissionDeadlineSlot!==0n&&input.contextSlot>m.admissionDeadlineSlot?1:m.status,contextSlot:input.contextSlot,epoch:m.epoch,genesis:input.genesis,sourceHealthy:input.sourceHealthy,expiresAt:input.expiresAt});
}
export function acceptSnapshot(current:{marketId:string;generation:number},response:{marketId:string;generation:number}):boolean{return current.marketId===response.marketId&&current.generation===response.generation;}
export function marketModel(terms:ImmutableTerms|null,projection:MarketsProjection|null,chain:ChainAdmission|null):MarketPresentation {
 const valid=chain&&terms&&chain.terms.marketId===terms.marketId&&chain.terms.termsHash===terms.termsHash?chain:null;
 const reason=admissionReason(valid);
 return Object.freeze({id:terms?.marketId??'unknown',question:terms?.question??copy.questionUnknown,participants:Object.freeze([copy.participant1,copy.participant2] as const),score:terms?.score??null,period:terms?.period??copy.periodUnknown,rules:terms?.rules??copy.rulesUnknown,outcomes:terms?.outcomes??[],status:valid?(['OPEN','PAUSED','RESOLVED','VOID'][valid.status]??'UNKNOWN'):'UNKNOWN',sourceLabel:terms?.evidence==='simulated'?copy.localSimulation:copy.localArchive,asOf:valid?`finalized slot ${valid.contextSlot}`:projection?.context_slot?`${copy.archive}: slot ${projection.context_slot}`:copy.unknown,termsKnown:terms!==null,freshness:valid?(reason===null?'fresh':'stale'):projection?.freshness??'unknown',admissionReason:reason});
}

export type OutcomeRole='yes'|'no'|'a'|'b'|'c'|'d';
/** Outcome color follows canonical identity, never the current display order. */
/** Neutral outcomes share the grey 'd' role: No goal always; the MODEL 3-way Draw / Nobody too (operator 2026-10-14: Draw grey everywhere). */
const MODEL_NEUTRAL=new Set(['draw','nobody']);
const isNeutral=(label:string|undefined,count:number)=>{const l=label?.toLowerCase()??'';return l==='no goal'||(count===3&&MODEL_NEUTRAL.has(l));};
export function outcomeRole(index:number,outcomes:readonly Readonly<{index:number;label:string}>[]):OutcomeRole {
 const binary=outcomes.length===2&&outcomes.some(o=>o.label.toLowerCase()==='yes')&&outcomes.some(o=>o.label.toLowerCase()==='no');
 if(binary)return outcomes.find(o=>o.index===index)?.label.toLowerCase()==='yes'?'yes':'no';
 // No-goal is a canonical neutral outcome; display sorting cannot change its role.
 if(isNeutral(outcomes.find(o=>o.index===index)?.label,outcomes.length))return 'd';
 return (['a','b','c','d'] as const)[index%4]??'a';
}
const ID_DASHES=['','8 5','2 5','12 4 2 4','4 3','14 5','1 4 6 4','10 3 3 3 3 3'] as const;
/** Line style follows canonical ID: eight unique patterns; a canonical No-goal takes dash-dot (ID3's slot) and ID3 takes the displaced pattern. */
export function outcomeDash(index:number,outcomes:readonly Readonly<{index:number;label:string}>[]):string {
 const role=outcomeRole(index,outcomes);if(role==='yes'||role==='no')return '';
 const neutral=outcomes.find(o=>isNeutral(o.label,outcomes.length))?.index;
 if(index===neutral)return ID_DASHES[3];
 if(neutral!==undefined&&index===3)return ID_DASHES[neutral%ID_DASHES.length]!;
 return ID_DASHES[index%ID_DASHES.length]!;
}
