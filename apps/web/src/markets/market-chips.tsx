import {memo,useCallback,useRef,useState} from 'react';
import type {MarketsProjection,NativeTermsInput} from '@flashpoint/client';
import type {MarketDisplay} from '../display/teams';
import {Button} from '../components/ui/button';
import {behind,minuteLabel,positionRank,useTimeSelector,type MatchTimeControl,type TimeAt,type TimeSnapshot} from './time-control';
import {chipOrder,freshMarketCue,isMainMarket,marketShortLabel} from './scrub-model';
export type ScriptedMarketState='unborn'|'open'|'paused'|'settled';
/** Frame-derived labels expose only lifecycle moments already crossed. */
export function scriptedMarketState(control:MatchTimeControl,id:string,at:TimeAt):ScriptedMarketState {
 const market=control.markets.find(m=>m.marketId===id),rank=positionRank(at);if(!market||positionRank(market.birth)>rank)return 'unborn';
 let state:ScriptedMarketState='open';for(const moment of control.getMoments())if('marketId'in moment&&moment.marketId===id&&positionRank(moment.at)<=rank){if(moment.kind==='pause')state='paused';else if(moment.kind==='resume')state='open';else if(moment.kind==='settle')state='settled';}return state;
}
export function scriptedFrameKey(control:MatchTimeControl,s:TimeSnapshot):string {
 return `${+behind(s)}|${control.markets.map(m=>`${m.marketId}:${scriptedMarketState(control,m.marketId,s)}`).join('|')}`;
}
export type MarketChipsRowProps=Readonly<{control:MatchTimeControl;projection:MarketsProjection|null;rows:readonly NativeTermsInput[];display:(row:NativeTermsInput)=>MarketDisplay|undefined;selectedId:string|null;onSelect:(id:string)=>void;positionSummaries?:ReadonlyMap<string,string>}>;
/** Markets visited since their birth at the current frame; a market scrubbed back to unborn is forgotten. */
function useSeenMarkets(control:MatchTimeControl,selectedId:string|null,rank:number):ReadonlySet<string>{
 const seen=useRef(new Set<string>());
 for(const id of [...seen.current]){const m=control.markets.find(x=>x.marketId===id);if(!m||positionRank(m.birth)>rank)seen.current.delete(id);}
 if(selectedId!==null)seen.current.add(selectedId);
 return seen.current;
}
export const MarketChipsRow=memo(function MarketChipsRow({control,projection,rows,display,selectedId,onSelect,positionSummaries}:MarketChipsRowProps){
 const selectFrame=useCallback((s:TimeSnapshot)=>scriptedFrameKey(control,s),[control]);useTimeSelector(control,selectFrame,'');
 const seen=useSeenMarkets(control,selectedId,positionRank(control.getSnapshot()));
 const selectCue=useCallback((s:TimeSnapshot)=>freshMarketCue({markets:control.markets,moments:control.getMoments(),at:s,selectedId,seen})?.marketId??null,[control,selectedId,seen]);
 const cue=useTimeSelector(control,selectCue,null),follow=useTimeSelector(control,s=>s.follow,false),held=useTimeSelector(control,s=>s.held,false);
 const selectEntries=useCallback(()=>control.getEntries().revision,[control]);useTimeSelector(control,selectEntries,0);
 const [showSettled,setShowSettled]=useState(false);
 const snapshot=control.getSnapshot(),isBehind=behind(snapshot),entries=control.getEntries().entries;
 const visible=chipOrder(control.markets.filter(m=>rows.some(row=>row.market_id===m.marketId)&&scriptedMarketState(control,m.marketId,snapshot)!=='unborn').map(market=>({market,settled:scriptedMarketState(control,market.marketId,snapshot)==='settled'})));
 const collapsed=visible.filter(item=>item.settled&&!isMainMarket(item.market)&&item.market.marketId!==selectedId),hidden=showSettled?0:collapsed.length;
 const cueMarket=control.markets.find(m=>m.marketId===cue),cueRow=rows.find(row=>row.market_id===cue),cueDisplay=cueRow?display(cueRow):undefined;
 return <div className="ds35-chips-row market-area-chips">
  <Button variant="secondary" className="ds35-follow" aria-label="Follow new markets" aria-pressed={follow} disabled={held} onClick={()=>control.setFollow(!follow)}>Follow new markets <span>{follow?'On':'Off'}</span></Button>
  <div className="ds35-market-chips" aria-label="Markets at this minute">{visible.length===0?<span className="ds35-no-markets">No markets yet</span>:visible.map(({market:m,settled})=>{
   if(settled&&!showSettled&&collapsed.some(item=>item.market.marketId===m.marketId))return null;
   const row=rows.find(input=>input.market_id===m.marketId)!,proven=display(row);if(!proven?.verified)return null;
   const state=scriptedMarketState(control,m.marketId,snapshot),observed=projection?.markets.find(input=>input.market_id===m.marketId)?.observed;
   const winner=state==='settled'&&observed?.status==='resolved'?proven.outcomes.find(o=>o.index===observed.winning_outcome)?.label:null;
   const status=state==='settled'?(observed?.status==='void'?'Refund':winner?`✓ ${winner}`:'Settled'):state==='paused'?'Paused':'Open';
   const main=isMainMarket(m),label=main?'Who wins? · FT':marketShortLabel(m);
   const hasEntry=entries.some(entry=>entry.marketId===m.marketId),summary=state==='settled'&&!isBehind?positionSummaries?.get(m.marketId):undefined;
   return <Button key={m.marketId} variant="secondary" className="ds35-market-chip" data-market-id={m.marketId} data-state={state} data-main={main?'':undefined} aria-current={m.marketId===selectedId?'true':undefined} disabled={held} title={proven.question} onClick={()=>onSelect(m.marketId)}>{main&&<span className="ds35-chip-main">Main</span>}<span className="ds35-chip-label">{label}</span><small>{main?status:`${minuteLabel(m.birth)} · ${status}`}</small>{hasEntry&&<span className="ds35-chip-position" title={summary??'Your position · You'}>{summary??'You'}</span>}</Button>;
  })}{collapsed.length>0&&<Button variant="secondary" className="ds35-settled-toggle" aria-expanded={showSettled} onClick={()=>setShowSettled(value=>!value)}>{hidden>0?`+${hidden} settled`:'Hide settled'}</Button>}</div>
  <div className="ds35-chips-pill" role="status">{cueMarket&&cueDisplay?.verified&&<Button variant="secondary" className="ds35-new-market" aria-label={`New market: ${cueDisplay.question}. Jump in`} disabled={held} onClick={()=>onSelect(cueMarket.marketId)}>New · {marketShortLabel(cueMarket)} — jump in</Button>}</div>
 </div>;
});
/** Operator 2026-10-14 round 2: Follow is a compact switch at the right end of the chart legend row (MODEL hub). */
export const FollowSwitch=memo(function FollowSwitch({control}:{control:MatchTimeControl}){
 const follow=useTimeSelector(control,s=>s.follow,false),held=useTimeSelector(control,s=>s.held,false);
 return <div className="ds35-follow-slot"><button type="button" role="switch" className="ds35-follow-switch" aria-checked={follow} disabled={held} onClick={()=>control.setFollow(!follow)}><span className="ds35-follow-label">Follow new markets</span><span className="ds35-follow-track" aria-hidden="true"><span className="ds35-follow-thumb"/></span></button></div>;
});
export type NewMarketCueProps=Readonly<{control:MatchTimeControl;rows:readonly NativeTermsInput[];display:(row:NativeTermsInput)=>MarketDisplay|undefined;selectedId:string|null;onSelect:(id:string)=>void}>;
/** Operator 2026-10-14 round 2: the NEW cue sits on the market question line; same freshMarketCue rule as the former chips row. */
export const NewMarketCue=memo(function NewMarketCue({control,rows,display,selectedId,onSelect}:NewMarketCueProps){
 const selectFrame=useCallback((s:TimeSnapshot)=>scriptedFrameKey(control,s),[control]);useTimeSelector(control,selectFrame,'');
 const seen=useSeenMarkets(control,selectedId,positionRank(control.getSnapshot()));
 const selectCue=useCallback((s:TimeSnapshot)=>freshMarketCue({markets:control.markets,moments:control.getMoments(),at:s,selectedId,seen})?.marketId??null,[control,selectedId,seen]);
 const cue=useTimeSelector(control,selectCue,null),held=useTimeSelector(control,s=>s.held,false);
 const cueMarket=control.markets.find(m=>m.marketId===cue),cueRow=rows.find(row=>row.market_id===cue),cueDisplay=cueRow?display(cueRow):undefined;
 return <div className="ds35-question-cue" role="status">{cueMarket&&cueDisplay?.verified&&<Button variant="secondary" className="ds35-new-market" aria-label={`New market: ${cueDisplay.question}. Jump in`} disabled={held} onClick={()=>onSelect(cueMarket.marketId)}>New · {marketShortLabel(cueMarket)} — jump in</Button>}</div>;
});
