import {useCallback,useState} from 'react';
import {behind,minuteLabel,useTimeSelector,type MatchTimeControl,type TimeSnapshot} from './time-control';
import {scriptedFrameKey,scriptedMarketState} from './market-chips';
import {chipOrder,isMainMarket} from './scrub-model';
import {sideMultiples} from '../purchases/model-ticket';
import type {MarketsProjection,NativeTermsInput} from '@flashpoint/client';
import type {MarketDisplay} from '../display/teams';
import type {MarketEconomics} from './market-economics';
import {formatPriceQ64,formatSharesQ64,formatUsdExact2} from '../display/format';
import {Badge} from '../components/ui/badge';
import {Button} from '../components/ui/button';
import {Disclosure} from '../components/ui/disclosure';
import {ArrowRightIcon,ChevronDownIcon} from '../components/icons';
import {outcomeRole} from './market-model';
import {summaryTone} from '../display/roi-display';
import {laneMeta,matchTimelineModel,strikeTargets,useStrikePhase,type MatchLane,type MatchStrike} from './match-timeline';
/** "Markets in this match" accordion (DS3.3 MatchTimeline v3 companion). Owned by the FP-029 timeline worker. */
export type MatchMarketsProps=Readonly<{projection:MarketsProjection|null;rows:readonly NativeTermsInput[];display:(row:NativeTermsInput)=>MarketDisplay|undefined;selectedId:string|null;names:readonly string[];defaultOpenId?:string|null;title?:string;
 /** Hub lists every market of the match (featured one first); the market page omits its own market. */
 includeSelected?:boolean;
 /** Verified on-chain economics for a row (stored curve price p, pool reserve). Rows without it show outcome chips without prices. */
 economics?:(row:NativeTermsInput)=>MarketEconomics|null|undefined;
 /** Archive/replay labelling; defaults to the projection's history class (same rule as the timeline). */
 archive?:boolean;
 /** MODEL frame labels and spoiler fences; absent retains production rendering. */
 scripted?:Readonly<{control:MatchTimeControl;positionSummaries?:ReadonlyMap<string,string>}>;
 /** MODEL preview only: same trigger as MatchTimeline; markets opened by that goal appear with a lava edge. */
 strike?:MatchStrike|null}>;
export function laneBadge(lane:MatchLane,scripted=false){
 if(scripted&&(lane.status==='live'||lane.status==='archive'||lane.status==='open'))return <Badge>Open</Badge>;
 switch(lane.status){
  case 'live':return <Badge status="live"/>;
  case 'paused':return <Badge status="paused"/>;
  case 'resolved':return <Badge status="resolved"/>;
  case 'void':return <Badge status="void"/>;
  case 'stale':return <Badge className="ds3-mm-badge--warning">Stale</Badge>;
  case 'archive':return <Badge className="ds3-mm-badge--archive">Archive</Badge>;
  case 'open':return <Badge>Open</Badge>;
  default:return <Badge>Unknown</Badge>;
 }
}
const VOID_NOTE='The market was cancelled (VOID): every entry is refunded in full. Refunds are separate from winning profit and multiples.';
function Prices({lane,economics}:{lane:MatchLane;economics:MarketEconomics|null|undefined}){
 if(lane.status==='resolved')return lane.winner?<span className="ds3-mm-prices"><span className="ds3-mm-chip" data-outcome-role={lane.winner.role} title={lane.winner.label}><i aria-hidden="true"/><b>{lane.winner.label}</b><span>✓ won</span></span></span>:null;
 // VOID is stated in words, not only by the badge; the explanation is in the title and in the expanded body.
 if(lane.status==='void')return <span className="ds3-mm-prices"><span className="ds3-mm-void" title={VOID_NOTE}>Cancelled — full refund</span></span>;
 // Prices only from verified economics bound to this exact row; never inferred for siblings.
 const priced=economics&&economics.outcomes.length===lane.outcomes.length?economics:null;
 return <span className="ds3-mm-prices" data-count={lane.outcomes.length}>{lane.outcomes.map(outcome=>{const p=priced?.outcomes[outcome.index]?.p;return <span key={outcome.index} className="ds3-mm-chip" data-outcome-role={outcomeRole(outcome.index,lane.outcomes)} title={outcome.label} aria-label={p!==undefined?`${outcome.label} · stored price ${formatPriceQ64(p,3)}`:outcome.label}><i aria-hidden="true"/><b>{outcome.label}</b>{p!==undefined&&<span>{formatSharesQ64(p,3)}</span>}</span>;})}</span>;
}
export function MatchMarkets(props:MatchMarketsProps){return props.scripted?<ScriptedMarkets {...props} control={props.scripted.control} positionSummaries={props.scripted.positionSummaries}/>:<LegacyMatchMarkets {...props}/>;}
/** Pool split per outcome from the stored per-outcome net reserve `r`; falls back to the payout-multiple-implied split. */
export function outcomeSplit(economics:MarketEconomics|null|undefined,multiples:ReadonlyMap<number,bigint|null>):Readonly<{kind:'pool'|'implied';shares:readonly number[]}>|null {
 if(!economics||economics.outcomes.length<2)return null;
 const pool=economics.outcomes.map(o=>o.r>0n?o.r:0n),total=pool.reduce((sum,value)=>sum+value,0n);
 if(total>0n)return {kind:'pool',shares:pool.map(value=>Number(value*10_000n/total)/100)};
 const weights=economics.outcomes.map((_,index)=>{const m=multiples.get(index);return m&&m>0n?10n**12n/m:0n;}),sum=weights.reduce((acc,value)=>acc+value,0n);
 return sum>0n?{kind:'implied',shares:weights.map(value=>Number(value*10_000n/sum)/100)}:null;
}
const STATUS_TEXT={open:'Open',paused:'Paused',settled:'Settled',unborn:'Open'} as const;
function ScriptedMarkets({projection,rows,display,selectedId,economics,title,control,positionSummaries}:MatchMarketsProps&{control:MatchTimeControl;positionSummaries?:ReadonlyMap<string,string>}){
 const select=useCallback((s:TimeSnapshot)=>scriptedFrameKey(control,s),[control]);useTimeSelector(control,select,'');
 const snapshot=control.getSnapshot(),isBehind=behind(snapshot);
 const items=chipOrder(control.markets.flatMap(market=>{const row=rows.find(input=>input.market_id===market.marketId);if(!row||!display(row)?.verified)return [];const state=scriptedMarketState(control,market.marketId,snapshot);return state==='unborn'?[]:[{market,row,state,settled:state==='settled'}];}));
 if(!items.length)return null;
 return <section className="ds3-mm ds35-mm" aria-label={title??'Markets in this match'} data-headed={title?'':undefined}>{title&&<div className="ds3-mm-head"><h2>{title}</h2></div>}<ul className="ds35-mm-list" role="list">{items.map(({market:m,row,state})=>{
  const proven=display(row)!,observed=projection?.markets.find(input=>input.market_id===row.market_id)?.observed,main=isMainMarket(m),current=row.market_id===selectedId,href='/markets/'+row.market_id;
  const value=isBehind||state==='settled'?null:economics?.(row),priced=value&&value.outcomes.length===proven.outcomes.length?value:null,multiples=sideMultiples(priced);
  const voided=state==='settled'&&observed?.status==='void',winner=state==='settled'&&observed?.status==='resolved'?proven.outcomes.find(o=>o.index===observed.winning_outcome):undefined;
  const status=voided?'Refund':STATUS_TEXT[state],summary=state==='settled'&&!isBehind?positionSummaries?.get(row.market_id):undefined;
  const split=state==='settled'?null:outcomeSplit(priced,multiples),splitText=split?`${split.kind==='pool'?'Pool split now':'Implied split now (from payout multiples)'}: ${proven.outcomes.map((o,i)=>`${o.label} ${Math.round(split.shares[i]??0)}%`).join(' · ')}`:'';
  return <li key={row.market_id} className="ds35-mm-row" data-status={voided?'void':state} data-main={main?'':undefined} aria-current={current?'true':undefined}>
   <div className="ds35-mm-head"><span className="ds35-mm-pill" data-status={voided?'void':state}>{status}</span>{main&&<span className="ds35-mm-main">Main</span>}<a className="ds35-mm-q" href={href}>{proven.question}</a><small className="ds35-mm-birth">{main?'Full match':`${minuteLabel(m.birth)} · ${m.period}H`}{current?' · Viewing':''}{isBehind?' · Release to update':''}</small></div>
   {state==='settled'?<p className="ds35-mm-result">{winner?<span className="ds35-mm-won" data-outcome-role={outcomeRole(winner.index,proven.outcomes)}>✓ {winner.label}</span>:<span className="ds35-mm-won">{voided?'Cancelled — full refund':'Settled'}</span>}{summary&&<span className="ds35-mm-you" data-tone={summaryTone(summary)}>{summary}</span>}</p>
   // Operator 2026-10-14 round 2: rows show each side's share of the pool now (same data as the split bar), never a
   // curve price or a "pays ×" multiple, which read as betting odds / a final multiple.
   :<div className="ds35-mm-outcomes" data-count={proven.outcomes.length}>{split?.kind==='pool'&&<span className="ds35-mm-legend" aria-hidden="true">share of pool</span>}{proven.outcomes.map((o,i)=>{
    const share=split?.kind==='pool'?Math.round(split.shares[i]??0):null;
    const label=`${o.label}${share!==null?` · ${share}% share of pool now (MODEL)`:''}`;
    const body=<><i aria-hidden="true"/><span className="ds35-mm-out-name">{o.label}</span>{share!==null&&<b>{share}%</b>}</>;
    return state==='open'?<a key={o.index} className="ds35-mm-out" href={`${href}?o=${o.index}`} data-outcome-role={outcomeRole(o.index,proven.outcomes)} aria-label={`Buy ${label}`} title={label}>{body}</a>:<span key={o.index} className="ds35-mm-out" data-outcome-role={outcomeRole(o.index,proven.outcomes)} aria-label={label} title={label}>{body}</span>;
   })}</div>}
   {split&&<div className="ds35-mm-split" role="img" aria-label={splitText} title={splitText}>{proven.outcomes.map((o,i)=><span key={o.index} data-outcome-role={outcomeRole(o.index,proven.outcomes)} style={{inlineSize:`${split.shares[i]??0}%`}}/>)}</div>}
  </li>;
 })}</ul></section>;
}
function LegacyMatchMarkets({projection,rows,display,selectedId,names,defaultOpenId=null,title,includeSelected=false,economics,archive,strike}:MatchMarketsProps) {
 const [openId,setOpenId]=useState<string|null>(defaultOpenId);
 const model=matchTimelineModel({match:projection?.match,projection,rows,selectedId,display,names,archive});
 const phase=useStrikePhase(strike?.key),fresh=phase?strikeTargets(model,strike)?.opened??[]:[];
 const running=(lane:MatchLane)=>lane.observed?.status==='open'||lane.observed?.status==='paused';
 const cards=model.lanes.filter(lane=>includeSelected||!lane.current).map((lane,index)=>({lane,index})).sort((a,b)=>{
  const rank=(lane:MatchLane)=>lane.id===defaultOpenId||lane.current?0:running(lane)?1:2;
  return rank(a.lane)-rank(b.lane)||(a.lane.openingMs===b.lane.openingMs?a.index-b.index:a.lane.openingMs>b.lane.openingMs?-1:1);
 }).map(entry=>entry.lane);
 if(!cards.length)return null;
 return <section className="ds3-mm" aria-label={title??'Markets in this match'} data-headed={title?'':undefined}>
  {title&&<div className="ds3-mm-head"><h2>{title}</h2>{model.countLabel&&<span>{model.countLabel}</span>}</div>}
  <div className="ds3-mm-list">{cards.map(lane=>{
   const value=economics?.(lane.row),isOpen=openId===lane.id,ended=lane.status==='resolved'||lane.status==='void';
   const pool=value&&value.outcomes.length===lane.outcomes.length?value.reserveR:null;
   const closes=lane.status==='resolved'?{k:'Resolved',v:`${lane.close?`${lane.close.minute} · `:''}${lane.winner?.label??'Result confirmed'}`}:lane.status==='void'?{k:'Result',v:'Void · full refund'}:{k:'Closes',v:lane.deadline};
   return <Disclosure key={lane.id} className="ds3-mm-card" open={isOpen} data-status={lane.status} data-strike={fresh.includes(lane.id)?phase!:undefined} onToggle={event=>{const next=event.currentTarget.open;setOpenId(current=>next?lane.id:current===lane.id?null:current);}}
    summary={<><span className="ds3-mm-q"><strong>{lane.question}</strong><small>{laneMeta(lane)}</small></span><span className="ds3-mm-meta">{laneBadge(lane)}<Prices lane={lane} economics={value}/></span><ChevronDownIcon className="ds3-mm-chev" aria-hidden="true"/></>}>
    <div className="ds3-mm-body">
     <dl className="ds3-mm-kv">
      <div data-dup><dt>Opened</dt><dd>{lane.openMinute} · at {lane.birth[0]}–{lane.birth[1]}</dd></div>
      <div data-dup><dt>{closes.k}</dt><dd>{closes.v}</dd></div>
      {pool!==null&&<div><dt>Pool</dt><dd>{formatUsdExact2(pool)}</dd></div>}
      {pool!==null&&value&&<div><dt>Buys</dt><dd>{value.buyCount.toString().replace(/\B(?=(\d{3})+(?!\d))/g,',')}</dd></div>}
     </dl>
     {lane.status==='void'&&<p className="ds3-mm-note">{VOID_NOTE}</p>}
     <Button asChild variant="secondary" className="ds3-mm-cta"><a href={lane.href}>{ended?'View results':'Open market'}<ArrowRightIcon aria-hidden="true"/></a></Button>
    </div>
   </Disclosure>;
  })}</div>
 </section>;
}
