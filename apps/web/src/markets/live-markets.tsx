import {memo,useRef} from 'react';
import {Button} from '../components/ui/button';
import {outcomeRole} from './market-model';
import type {MarketEconomics} from './market-economics';
import {NEW_MARKET_WINDOW_MINUTES,useTimeReading,type MatchTimeSource,type TimeReading} from './time-control';
import type {MatchLane} from './match-timeline';
/**
 * DS3.5 market rows and the NEW cue on real data (FP-060 step 3). Every value comes from the lanes of
 * `matchTimelineModel` (verified immutable terms bound to the projection fixture, observed lifecycle status) and the
 * read-only live time source; nothing is scripted, extrapolated or labelled MODEL.
 */
const FULL_MATCH_MS=5_400_000n;
/** The whole-match market: opened at kick-off and answered at full-time (same rule as `isMainMarket` in MODEL). */
export function isLiveMainLane(lane:Pick<MatchLane,'openingMs'|'deadline'>):boolean {return lane.openingMs===0n&&lane.deadline==='FT';}
const birthMinute=(lane:MatchLane)=>Number((lane.openingMs<FULL_MATCH_MS?lane.openingMs:FULL_MATCH_MS)/60_000n);
const running=(lane:MatchLane)=>lane.observed?.status==='open'||lane.observed?.status==='paused';
/** Main market first, then open/paused newest first, then ended newest first (opening order breaks ties). */
export function liveRowOrder(lanes:readonly MatchLane[]):MatchLane[] {
 return lanes.map((lane,index)=>({lane,index})).sort((a,b)=>Number(isLiveMainLane(b.lane))-Number(isLiveMainLane(a.lane))||Number(running(b.lane))-Number(running(a.lane))||(a.lane.openingMs===b.lane.openingMs?a.index-b.index:a.lane.openingMs>b.lane.openingMs?-1:1)).map(entry=>entry.lane);
}
export type LiveCueInput=Readonly<{lanes:readonly MatchLane[];reading:TimeReading;selectedId:string|null;seen?:ReadonlySet<string>;windowMinutes?:number}>;
/**
 * NEW cue from real births: the newest market whose verified opening minute is within the window before the source
 * minute, observed open, not the main market, not viewed now and not visited this session. A stale, unknown or absent
 * clock never cues: newness cannot be proven against a clock that stands still.
 */
export function liveMarketCue({lanes,reading,selectedId,seen,windowMinutes=NEW_MARKET_WINDOW_MINUTES}:LiveCueInput):MatchLane|null {
 if(reading.minute===null||(reading.state!=='live'&&reading.state!=='paused')||reading.freshness!=='fresh')return null;
 let best:MatchLane|null=null;
 for(const lane of lanes){
  if(lane.id===selectedId||seen?.has(lane.id)||isLiveMainLane(lane)||lane.observed?.status!=='open')continue;
  const born=birthMinute(lane),age=reading.minute-born;if(age<0||age>=windowMinutes)continue;
  if(!best||lane.openingMs>best.openingMs)best=lane;
 }
 return best;
}
/** Short name for the cue: the verified question itself; real markets carry no script family. */
function shortLabel(lane:MatchLane):string {return `${lane.question} · ${lane.openMinute}`;}
export const LiveNewMarketCue=memo(function LiveNewMarketCue({lanes,source,selectedId}:{lanes:readonly MatchLane[];source:MatchTimeSource;selectedId:string|null}){
 const reading=useTimeReading(source),seen=useRef(new Set<string>());
 if(selectedId!==null)seen.current.add(selectedId);
 const cue=liveMarketCue({lanes,reading,selectedId,seen:seen.current});
 return <div className="ds35-question-cue" role="status">{cue&&<Button asChild variant="secondary" className="ds35-new-market"><a href={cue.href} aria-label={`New market: ${cue.question}. Jump in`}>New · {shortLabel(cue)} — jump in</a></Button>}</div>;
});
const STATUS:Record<MatchLane['status'],string>={live:'Live',open:'Open',stale:'Stale',archive:'Archive',paused:'Paused',resolved:'Settled',void:'Refund',unknown:'Unknown'};
/** Pool split per outcome from the verified per-outcome net reserve `r` of this exact row; never implied from prices. */
export function livePoolSplit(economics:MarketEconomics|null|undefined,outcomes:number):readonly number[]|null {
 if(!economics||economics.outcomes.length!==outcomes||outcomes<2)return null;
 const pool=economics.outcomes.map(o=>o.r>0n?o.r:0n),total=pool.reduce((sum,value)=>sum+value,0n);
 return total>0n?pool.map(value=>Number(value*10_000n/total)/100):null;
}
/**
 * "Markets in this match" rows in the DS3.5 form. Pool share appears only where verified on-chain economics of that
 * exact row exist (today: the selected market); other rows show outcomes without a share (documented gap, Decisions).
 */
export function LiveMarketRows({lanes,selectedId,economics}:{lanes:readonly MatchLane[];selectedId:string|null;economics?:(lane:MatchLane)=>MarketEconomics|null|undefined}){
 const items=liveRowOrder(lanes);
 if(!items.length)return null;
 return <section className="ds3-mm ds35-mm" aria-label="Markets in this match"><ul className="ds35-mm-list" role="list">{items.map(lane=>{
  const main=isLiveMainLane(lane),current=lane.id===selectedId,ended=lane.status==='resolved'||lane.status==='void',status=STATUS[lane.status];
  const shares=ended?null:livePoolSplit(economics?.(lane),lane.outcomes.length);
  const splitText=shares?`Pool split now: ${lane.outcomes.map((o,i)=>`${o.label} ${Math.round(shares[i]??0)}%`).join(' · ')}`:'';
  // Outcome links only on observed-open rows: they select the market and outcome in the ticket, whose admission
  // (freshness, deadline, chain status) still decides whether a purchase can be quoted. Paused rows show text.
  const state=ended?(lane.status==='void'?'void':'settled'):lane.status==='paused'?'paused':lane.observed?.status==='open'?'open':lane.status;
  return <li key={lane.id} className="ds35-mm-row" data-status={state} data-main={main?'':undefined} aria-current={current?'true':undefined}>
   <div className="ds35-mm-head"><span className="ds35-mm-pill" data-status={state}>{status}</span>{main&&<span className="ds35-mm-main">Main</span>}<a className="ds35-mm-q" href={lane.href}>{lane.question}</a><small className="ds35-mm-birth">{main?'Full match':`${lane.openMinute} · ${lane.period}H`}{current?' · Viewing':''}</small></div>
   {ended?<p className="ds35-mm-result">{lane.winner?<span className="ds35-mm-won" data-outcome-role={lane.winner.role}>✓ {lane.winner.label}</span>:<span className="ds35-mm-won">{lane.status==='void'?'Cancelled — full refund':'Result confirmed'}</span>}</p>
   :<div className="ds35-mm-outcomes" data-count={lane.outcomes.length}>{shares&&<span className="ds35-mm-legend" aria-hidden="true">share of pool</span>}{lane.outcomes.map((o,i)=>{
    const share=shares?Math.round(shares[i]??0):null,label=`${o.label}${share!==null?` · ${share}% share of pool now`:''}`;
    const body=<><i aria-hidden="true"/><span className="ds35-mm-out-name">{o.label}</span>{share!==null&&<b>{share}%</b>}</>;
    return lane.observed?.status==='open'?<a key={o.index} className="ds35-mm-out" href={`${lane.href}?o=${o.index}`} data-outcome-role={outcomeRole(o.index,lane.outcomes)} aria-label={`Buy ${label}`} title={label}>{body}</a>:<span key={o.index} className="ds35-mm-out" data-outcome-role={outcomeRole(o.index,lane.outcomes)} aria-label={label} title={label}>{body}</span>;
   })}</div>}
   {shares&&<div className="ds35-mm-split" role="img" aria-label={splitText} title={splitText}>{lane.outcomes.map((o,i)=><span key={o.index} data-outcome-role={outcomeRole(o.index,lane.outcomes)} style={{inlineSize:`${shares[i]??0}%`}}/>)}</div>}
  </li>;
 })}</ul></section>;
}
