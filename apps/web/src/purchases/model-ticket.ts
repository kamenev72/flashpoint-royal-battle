import {useCallback,useMemo} from 'react';
import {minuteLabel,modelTick,positionRank,useTimeSelector,type MatchTimeControl,type TimeAt,type TimeEntries,type TimeSub} from '../markets/time-control';
import type {MarketEconomics} from '../markets/market-economics';
import type {MarketsProjection} from '@flashpoint/client';
import type {ChainAdmission} from '../markets/market-model';
import {payoutPerShareQ64,winsNowMultipleBps} from './payout-estimate';

export type TicketTimeSource=Pick<MatchTimeControl,'subscribe'|'getSnapshot'|'getEntries'|'resetEntries'>&Partial<Pick<MatchTimeControl,'markets'>>;
export type ModelEntries=TimeEntries;
export type ModelTicketGate=Readonly<{
 source:TicketTimeSource;committed:TimeAt;minute:number;sub:TimeSub;rank:number;tick?:number;
 stateKey:string;minuteLabel:string;dragging:boolean;playing:boolean;held:boolean;
 entries:ModelEntries|null;invalid:boolean;
}>;
export type TicketTimeGate=Readonly<{source?:TicketTimeSource;stateKey:string;minuteLabel:string;reason:string|null;syncing:boolean;dragging:boolean;playing?:boolean}>;
export type PositionModelEntry=Readonly<{id:string;outcome:number;grossMicro:bigint;sharesQ64:bigint|null;curvePriceQ64:bigint|null;minuteLabel:string;active:boolean}>;
export type YourPositionModel=Readonly<{
 source?:TicketTimeSource;committed?:TimeAt;stateKey?:string;dragging?:boolean;playing?:boolean;held?:boolean;
 atLabel:string;entries:readonly PositionModelEntry[];totalEntries:number;invalid:boolean;
 winningLabel:string|null;resetDisabled:boolean;onReset:()=>void;
 /** MVP-DEMO Share P&L context: verified question and the match line at the committed minute. */
 share?:Readonly<{question:string;match:string}>;
 /** Signed five-minute difference from the engine owner, never priced again by src. */
 payoutDelta5?:ReadonlyMap<number,bigint|null>;
 /** Decided outcome from the verified projection (`pending_outcome` pending_end/winner) at the committed minute; absent while undecided. */
 answerIndex?:number|null;
 /** When the decided market settles (`HT`/`FT`), from the scripted market period. */
 settleLabel?:string|null;
}>;
export const MODEL_TICKET_COPY=Object.freeze({dragging:'Release the timeline to buy',noMarket:'No market is open at this minute',held:'Finishing your MODEL buy',behind:'Release to update',missed:'Price moved before your buy went through. Press Buy again.'} as const);

/** Quote identity of the committed MODEL frame: stop, sub-minute tick (operator 2026-10-25) and entries revision. */
export function modelStateKey(minute:number,sub:TimeSub,revision:number,tick=0):string {
 positionRank({minute,sub});
 if(!Number.isSafeInteger(revision)||revision<0)throw new RangeError('Invalid MODEL entries revision');
 if(modelTick(tick)===null)throw new RangeError('Invalid MODEL tick');
 return `${minute}${sub==='pre'?'-':sub==='post'?'+':''}${tick?'.'+tick:''}#${revision}`;
}
/** The stop part of a MODEL state key (sub-minute tick removed): a tick re-prices the quote without invalidating the draft. */
export function modelStopKey(key:string|undefined):string|null {return key===undefined?null:key.replace(/\.\d+(?=#)/,'');}
/** A stale MODEL review may remain visible during forward Play, never after rewinding before its economics. */
export function futureModelReviewKey(reviewKey:string|undefined,currentKey:string):boolean {
 const parse=(key:string|undefined):readonly [number,number,number]|null=>{
  const match=/^([0-9]{1,2})([-+])?(?:\.([0-9]{1,3}))?#([0-9]+)$/.exec(key??'');if(!match)return null;
  const tick=Number(match[3]??0),revision=Number(match[4]);
  if(modelTick(tick)===null||!Number.isSafeInteger(revision)||revision<0)return null;
  const minute=Number(match[1]),sub=match[2]==='-'?'pre':match[2]==='+'?'post':null;
  try{if(modelStateKey(minute,sub,revision,tick)!==key)return null;return [positionRank({minute,sub}),tick,revision];}catch{return null;}
 };
 const review=parse(reviewKey),current=parse(currentKey);if(!review||!current)return true;
 for(let index=0;index<review.length;index++){if(review[index]!>current[index]!)return true;if(review[index]!<current[index]!)return false;}
 return false;
}
/** The live read closes quote/sign races even before the parent renders new chain props. */
export function currentModelStateKey(source:TicketTimeSource|undefined):string|undefined {
 if(!source)return undefined;
 try{const {committed,tick}=source.getSnapshot();return modelStateKey(committed.minute,committed.sub,source.getEntries().revision,tick??0);}catch{return undefined;}
}
export function captureEntries(input:ModelEntries):ModelEntries|null {
 if(!input||!Number.isSafeInteger(input.revision)||input.revision<0||!Array.isArray(input.entries))return null;
 const seen=new Set<string>(),entries:TimeEntries['entries'][number][]=[];
 try{
  for(const entry of input.entries){
   if(!entry||typeof entry.id!=='string'||!/^[0-9A-Za-z-]{1,64}$/.test(entry.id)||seen.has(entry.id)||typeof entry.marketId!=='string'||!/^[a-f0-9]{64}$/.test(entry.marketId)||!Number.isInteger(entry.outcome)||entry.outcome<0||entry.outcome>7||modelTick(entry.tick)===null||typeof entry.grossMicro!=='bigint'||entry.grossMicro<=0n||typeof entry.sharesQ64!=='bigint'||entry.sharesQ64<=0n||typeof entry.curvePriceQ64!=='bigint'||entry.curvePriceQ64<=0n)return null;
   positionRank(entry.at);seen.add(entry.id);entries.push(Object.freeze({...entry,at:Object.freeze({...entry.at})}));
  }
 }catch{return null;}
 return Object.freeze({revision:input.revision,entries:Object.freeze(entries)});
}
/** A committed/flags/revision key: drag frame minute and sub never render the parent. */
export function useModelTicketGate(source:TicketTimeSource|undefined):ModelTicketGate|null {
 const select=useCallback((snapshot:ReturnType<TicketTimeSource['getSnapshot']>)=>{
  const key=currentModelStateKey(source)??'invalid';
  return `${key}|${+snapshot.dragging}${+snapshot.playing}${+snapshot.held}`;
 },[source]);
 const key=useTimeSelector(source,select,'');
 return useMemo(()=>{
  if(!source)return null;
  const snapshot=source.getSnapshot(),committed=Object.freeze({...snapshot.committed}),entries=captureEntries(source.getEntries());
  let rank=-1,label='Unavailable';try{rank=positionRank(committed);label=minuteLabel(committed);}catch{/* Invalid source remains visibly unavailable. */}
  const stateKey=currentModelStateKey(source)??'invalid';
  // This gate subscribes to committed identity and flags, not every pointer frame. Preview privacy belongs to behind().
  return Object.freeze({source,committed,minute:committed.minute,sub:committed.sub,rank,tick:modelTick(snapshot.tick)??-1,stateKey,minuteLabel:label,dragging:snapshot.dragging,playing:snapshot.playing,held:snapshot.held,entries,invalid:rank<0||stateKey==='invalid'});
 },[source,key]);
}
export function ticketTimeGate(gate:ModelTicketGate,input:Readonly<{chainStateKey:string|undefined;hasMarket:boolean;pausedReason?:string|null}>):TicketTimeGate {
 // Operator 2026-10-25: Play never blocks a buy; the quote is for the minute on screen and is frozen when Buy is pressed.
 const reason=gate.held?MODEL_TICKET_COPY.held:gate.dragging?MODEL_TICKET_COPY.dragging:!input.hasMarket||gate.invalid?MODEL_TICKET_COPY.noMarket:input.pausedReason??null;
 return Object.freeze({source:gate.source,stateKey:gate.stateKey,minuteLabel:gate.minuteLabel,reason,syncing:gate.invalid||input.chainStateKey!==gate.stateKey,dragging:gate.dragging,playing:gate.playing});
}
type PositionInput=Readonly<{winningLabel:string|null;resetDisabled:boolean;onReset:()=>void;answerIndex?:number|null;share?:Readonly<{question:string;match:string}>}>;
function entryAdmitted(entry:TimeEntries['entries'][number],gate:ModelTicketGate):boolean {
 if(gate.invalid)return false;
 const rank=positionRank(entry.at);
 return rank<gate.rank||rank===gate.rank&&(entry.tick??0)<=(gate.tick??0);
}
export function positionModel(gate:ModelTicketGate,marketId:string,input:PositionInput={winningLabel:null,resetDisabled:gate.held,onReset:gate.source.resetEntries},payoutDelta5?:ReadonlyMap<number,bigint|null>):YourPositionModel {
 const entries=gate.entries?.entries.filter(entry=>entry.marketId===marketId).sort((a,b)=>positionRank(a.at)-positionRank(b.at)||(a.tick??0)-(b.tick??0)).map(entry=>{
  const active=entryAdmitted(entry,gate);
  return Object.freeze({id:entry.id,outcome:entry.outcome,grossMicro:entry.grossMicro,sharesQ64:active?entry.sharesQ64:null,curvePriceQ64:active?entry.curvePriceQ64:null,minuteLabel:minuteLabel(entry.at),active});
 })??[];
 const period=gate.source.markets?.find(market=>market.marketId===marketId)?.period,answer=input.answerIndex;
 return Object.freeze({source:gate.source,committed:gate.committed,stateKey:gate.stateKey,dragging:gate.dragging,playing:gate.playing,held:gate.held,atLabel:gate.minuteLabel,entries:Object.freeze(entries),totalEntries:gate.entries?.entries.length??0,invalid:gate.invalid||gate.entries===null,winningLabel:input.winningLabel,resetDisabled:input.resetDisabled||gate.held,onReset:input.onReset,payoutDelta5,answerIndex:typeof answer==='number'&&Number.isInteger(answer)&&answer>=0&&answer<=7?answer:null,settleLabel:period===1?'HT':period===2?'FT':null,share:input.share});
}
export function entryReceipt(gate:ModelTicketGate,id:string):Readonly<{minuteLabel:string;sharesQ64:bigint}>|null {
 const entry=gate.entries?.entries.find(entry=>entry.id===id);
 return !entry||!entryAdmitted(entry,gate)?null:Object.freeze({minuteLabel:minuteLabel(entry.at),sharesQ64:entry.sharesQ64});
}
export function sideMultiples(economics:MarketEconomics|null|undefined):ReadonlyMap<number,bigint|null> {
 return new Map(economics?.outcomes.map((outcome,index)=>[index,winsNowMultipleBps({reserveR:economics.reserveR,supply:outcome.s,price:outcome.p})])??[]);
}
type ProjectionRow=MarketsProjection['markets'][number];
type BoundTerms=Readonly<{marketId:string;termsHash:string}>;
/** MODEL: decided outcome of the verified projection row bound to these terms — answer known (`pending_end`) or resolved (`winner`); never for void. */
export function modelAnswerIndex(row:ProjectionRow|null|undefined,terms:BoundTerms|null|undefined):number|null {
 if(!row||!terms||row.market_id!==terms.marketId||row.terms_hash!==terms.termsHash||row.observed?.status==='void')return null;
 const pending=row.pending_outcome;
 return (pending.kind==='pending_end'||pending.kind==='winner')&&Number.isInteger(pending.index)&&pending.index>=0&&pending.index<=7?pending.index:null;
}
/** MODEL chart settle line: the decided winner's pool payout per share from the bound chain economics (frozen once decided). */
export function modelSettleOverlay(answer:number|null,chain:ChainAdmission|null|undefined,terms:BoundTerms|null|undefined):Readonly<{winner:number;payoutPerShareQ64:bigint}>|null {
 if(answer===null||!chain?.economics||!terms||chain.terms.marketId!==terms.marketId||chain.terms.termsHash!==terms.termsHash)return null;
 const supply=chain.economics.outcomes[answer]?.s,perShare=supply===undefined?null:payoutPerShareQ64({reserveR:chain.economics.reserveR,supply});
 return perShare===null?null:Object.freeze({winner:answer,payoutPerShareQ64:perShare});
}
