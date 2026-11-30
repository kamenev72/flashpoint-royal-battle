/** The bridge's only mutable pointer; rejected candidates never replace it. */
import {EngineError,type BuyPreview,type BuyRequest,type TimelineState,type UserEntry} from './fp039-timeline';
export type ExpectedFill=Readonly<{shares:bigint;fee:bigint;net:bigint}>;
export type EnginePort=Readonly<{current:()=>TimelineState;preview:(request:BuyRequest)=>BuyPreview;commit:(request:BuyRequest,expect:ExpectedFill)=>UserEntry;reset:()=>TimelineState}>;
export function createEnginePort(initial:TimelineState):EnginePort{
 let current=initial;
 return Object.freeze({current:()=>current,preview:(request:BuyRequest)=>current.previewBuy(request),commit:(request:BuyRequest,expect:ExpectedFill)=>{
  const candidate=current.withEntry(request),fill=candidate.entry.fill;
  if(!expect||fill.shares!==expect.shares||fill.fee!==expect.fee||fill.net!==expect.net)throw new EngineError('quote_rejected','MODEL fill changed');
  current=candidate.state;return candidate.entry;
 },reset:()=>{current=current.withoutEntries();return current;}});
}
