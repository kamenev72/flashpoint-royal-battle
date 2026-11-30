import {useCallback,useEffect,useLayoutEffect,useRef,useState,type CSSProperties} from 'react';
import type {MarketsProjection,NativeTermsInput} from '@flashpoint/client';
import type {MarketDisplay} from '../display/teams';
import {matchTeams} from '../display/teams';
import {minuteLabel} from '../display/format';
import {sourceMinute} from '../home/match-clock';
import {outcomeRole,type OutcomeRole} from './market-model';
import type {MarketEconomics} from './market-economics';
import {formatSharesQ64} from '../display/format';
type Match=MarketsProjection['match'];
type Observed=MarketsProjection['markets'][number]['observed'];
type Display=(row:NativeTermsInput)=>MarketDisplay|undefined;
type Props=Readonly<{match:Match;projection:MarketsProjection|null;rows:readonly NativeTermsInput[];selected:NativeTermsInput|undefined;names:readonly string[];display:Display;
 /** Section heading; `null` leaves the heading to the caller (hub "Match timeline" row). */
 title?:string|null;
 /** Archive/replay data: labelled and never drawn as a live match. Defaults to the projection's own history class. */
 archive?:boolean;
 /** The hub links the featured market's lane as well; the market page keeps its own lane as "You are on this market". */
 linkSelected?:boolean;
 /** Verified on-chain economics per row (stored curve price p); without it the hover card shows status only. */
 economics?:(row:NativeTermsInput)=>MarketEconomics|null|undefined;
 /** MODEL preview only: replay a goal's strike (lightning → closed lane flash → opened lanes grow). Data never changes. */
 strike?:MatchStrike|null;
 /** false: the playhead shows only the source minute (still amber when not live) because the caller's scoreboard
  * already carries the STALE / FRESHNESS UNKNOWN / AS OF line. Default true keeps the self-contained honest label. */
 stateLabel?:boolean}>;
/**
 * Explicit MODEL-preview trigger shared by MatchTimeline and MatchMarkets. A new `key` replays the sequence once;
 * `goalIndex` indexes `matchTimelineModel(...).goals` (confirmed goals in timeline order); default = latest valid goal.
 */
export type MatchStrike=Readonly<{key:string;goalIndex?:number}>;
const HALF=2_700_000n,FULL=5_400_000n;
function clock(value:string):bigint|null {
 if(! /^(0|[1-9]\d{0,19})$/.test(value))return null;
 const parsed=BigInt(value);return parsed<=(1n<<64n)-1n?parsed:null;
}
// A diagram coordinate, never a money value, slot, or a fabricated source minute.
function position(ms:bigint,period?:1|2){const edge=period===1?HALF:FULL;return Number(ms>edge?edge:ms)/5_400_000*100;}
/** Diagram coordinate shared with the replay scrubber; never a source clock. */
export function minutePosition(minute:number):number {return Number.isFinite(minute)?position(BigInt(Math.max(0,Math.min(90,Math.trunc(minute))))*60_000n):0;}
export type LaneStatus='live'|'open'|'stale'|'archive'|'paused'|'resolved'|'void'|'unknown';
export type MatchGoal=Readonly<{ms:bigint;period:1|2;side:1|2;valid:boolean;pos:number;minute:string;score:readonly [number,number]|null;text:string}>;
export type MatchLane=Readonly<{row:NativeTermsInput;id:string;question:string;outcomes:MarketDisplay['outcomes'];start:number;end:number;deadline:'HT'|'FT';openingMs:bigint;period:1|2;
 openMinute:string;birth:readonly [number,number];observed:Observed|undefined;status:LaneStatus;statusLabel:string;winner:Readonly<{index:number;label:string;role:OutcomeRole}>|null;close:Readonly<{pos:number;minute:string;ms:bigint|null}>|null;current:boolean;href:string}>;
export type MatchTimelineModel=Readonly<{goals:readonly MatchGoal[];complete:boolean;now:Readonly<{pos:number;minute:string}>|null;playhead:string|null;freshness:MarketsProjection['freshness'];
 warning:boolean;archive:boolean;live:boolean;lanes:readonly MatchLane[];countLabel:string|null}>;
/** Verified window from immutable terms only: the question period is the deadline (HT or FT). */
function windowFor(row:NativeTermsInput,projection:MarketsProjection|null,display:MarketDisplay|undefined){
 const terms=row.original_terms,q=terms.question,opening=clock(terms.opening_clock_ms);
 if(!display?.verified||terms.source_id!==projection?.source_id||terms.fixture_id!==projection?.fixture_id||q.version!==1||q.cutoff!==0||![0,1].includes(q.predicate)||![1,2].includes(q.period)||opening===null)return null;
 const period=q.period===1?1:2,end=period===1?HALF:FULL;
 if(opening>end)return null;
 return {start:position(opening,period),end:position(end),deadline:period===1?'HT' as const:'FT' as const,openingMs:opening,period:period as 1|2,openMinute:minuteLabel(terms.opening_clock_ms,period),question:display.question,outcomes:display.outcomes};
}
/**
 * One read model for the timeline and the "Markets in this match" list. Every value comes from the
 * bound projection (source clock, confirmed goals, observed status) or verified immutable terms;
 * anything that cannot be proven is left out (null), never estimated.
 */
export function matchTimelineModel({match,projection,rows,selectedId,display,names,archive}:Readonly<{match:Match;projection:MarketsProjection|null;rows:readonly NativeTermsInput[];selectedId:string|null|undefined;display:Display;names:readonly string[];archive?:boolean}>):MatchTimelineModel {
 const replay=archive??(projection?.history_class==='local_archive'||(projection?matchTeams(projection).publicReplay:false));
 const freshness=projection?.freshness??'unknown';
 const minute=sourceMinute(match),now=minute&&match&&match.clock_ms!==null?clock(match.clock_ms):null;
 const observedClock=match?.clock_ms==null?null:clock(match.clock_ms);
 const timeline=match?.timeline??[];
 const candidate=timeline.filter(goal=>{const time=clock(goal.clock_ms);return goal.confirmed&&time!==null&&(observedClock===null||time<=observedClock)&&[1,2].includes(goal.period)&&[1,2].includes(goal.side);});
 const tuple=(goal:typeof candidate[number])=>JSON.stringify([goal.side,goal.period,goal.clock_ms]);
 const counts=new Map<string,number>();for(const goal of candidate)counts.set(tuple(goal),(counts.get(tuple(goal))??0)+1);
 const kept=candidate.filter(goal=>counts.get(tuple(goal))===1);
 const valid=kept.filter(goal=>goal.valid);
 const complete=Boolean(match)&&kept.length===timeline.filter(goal=>goal.confirmed).length&&valid.filter(goal=>goal.side===1).length===match!.score[0]&&valid.filter(goal=>goal.side===2).length===match!.score[1]&&kept.every((goal,index)=>index===0||clock(goal.clock_ms)!>=clock(kept[index-1]!.clock_ms)!);
 const running=[0,0];
 const goals:MatchGoal[]=kept.map(goal=>{
  const ms=clock(goal.clock_ms)!,period=goal.period===1?1:2,side=goal.side===1?1:2;
  if(goal.valid)running[side-1]=running[side-1]!+1;
  const score=complete&&goal.valid?[running[0]!,running[1]!] as const:null,label=minuteLabel(goal.clock_ms,period);
  return {ms,period,side,valid:goal.valid,pos:position(ms,period),minute:label,score,text:`${label} · ${names[side-1]??`Team ${side}`}${score?` · ${score[0]} – ${score[1]}`:''}`};
 });
 const healthy=Boolean(match?.healthy)&&Boolean(projection?.source.healthy);
 const live=!replay&&freshness==='fresh'&&healthy&&!match?.var_active&&Boolean(projection?.finalized_current)&&projection?.source.reliability==='reliable'&&projection.source.error===null;
 const playhead=minute===null?null:freshness==='stale'?`STALE · AS OF ${minute}`:freshness==='unknown'?`FRESHNESS UNKNOWN · AS OF ${minute}`:!healthy?`SOURCE UNAVAILABLE · AS OF ${minute}`:match?.var_active?`PAUSED · AS OF ${minute}`:minute;
 const nowPosition=now===null?null:position(now,match?.period==='first_half'?1:2);
 const provenClose=(win:NonNullable<ReturnType<typeof windowFor>>,row:NativeTermsInput,observed:Observed|undefined)=>{
  // Cut early only where a confirmed goal in a complete, score-consistent timeline closed the question.
  if(observed?.status!=='resolved')return null;
  const q=row.original_terms.question;
  // "No"/"No goal" can only be decided when the question's own deadline (HT or FT) passes.
  if(q.predicate===1?observed.winning_outcome===2:observed.winning_outcome===1)return {pos:win.end,minute:win.deadline as string,ms:null};
  if(!complete)return null;
  const after=goals.filter(goal=>goal.valid&&goal.period===win.period&&goal.ms>win.openingMs);
  const hit=q.predicate===1?(after[0]&&after[0].side-1===observed.winning_outcome?after[0]:undefined):(observed.winning_outcome===0?after.find(goal=>goal.score!==null&&goal.score[0]===goal.score[1]&&goal.side===q.side):undefined);
  return hit?{pos:hit.pos,minute:hit.minute,ms:hit.ms}:null;
 };
 const lanes=rows.flatMap((row,order)=>{
  const shown=display(row),win=windowFor(row,projection,shown);if(!win||!shown)return [];
  const observed=projection?.markets.find(value=>value.market_id===row.market_id)?.observed??undefined;
  const raw=observed?.status;
  const status:LaneStatus=raw==='open'?(live?'live':replay?'archive':freshness==='stale'?'stale':match?.var_active?'paused':'open'):raw==='paused'?'paused':raw==='resolved'?'resolved':raw==='void'?'void':'unknown';
  const statusLabel={live:'Live',open:'Open',stale:'Stale',archive:'Archive',paused:'Paused',resolved:'Resolved',void:'Void',unknown:'Status unavailable'}[status];
  const found=raw==='resolved'?shown.outcomes.find(outcome=>outcome.index===observed!.winning_outcome):undefined;
  const winner=found?{index:found.index,label:found.label,role:outcomeRole(found.index,shown.outcomes)}:null;
  const birth=row.original_terms.observed_birth_score;
  return [{order,lane:{row,id:row.market_id,question:win.question,outcomes:win.outcomes,start:win.start,end:win.end,deadline:win.deadline,openingMs:win.openingMs,period:win.period,openMinute:win.openMinute,
   birth:[birth[0]!,birth[1]!] as const,observed,status,statusLabel,winner,close:provenClose(win,row,observed),current:row.market_id===selectedId,href:`/markets/${row.market_id}`} satisfies MatchLane}];
 }).sort((a,b)=>a.lane.openingMs===b.lane.openingMs?(a.lane.period-b.lane.period||a.order-b.order):a.lane.openingMs<b.lane.openingMs?-1:1).map(entry=>entry.lane);
 const open=lanes.filter(lane=>lane.observed?.status==='open').length;
 const countLabel=lanes.length?`${lanes.length} market${lanes.length===1?'':'s'} · ${open} ${live?'live':'open'}`:null;
 return {goals,complete,now:nowPosition===null||minute===null?null:{pos:nowPosition,minute},playhead,freshness,warning:freshness!=='fresh'||!healthy||Boolean(match?.var_active),archive:replay,live,lanes,countLabel};
}
/** "Opened 52′ at 1–2 · closes 70′" — only verified terms, plus a closing minute when a goal proves it. */
export function laneMeta(lane:MatchLane):string {
 const end=lane.status==='resolved'?(lane.close?`resolved ${lane.close.minute}`:'resolved'):lane.status==='void'?'void':`closes ${lane.deadline}`;
 return `Opened ${lane.openMinute} at ${lane.birth[0]}–${lane.birth[1]} · ${end}`;
}
export function laneStatusText(lane:MatchLane,economics?:MarketEconomics|null):string {
 const priced=economics&&economics.outcomes.length===lane.outcomes.length&&(lane.observed?.status==='open'||lane.observed?.status==='paused')?economics:null;
 if(priced)return [lane.statusLabel,...lane.outcomes.map(outcome=>`${outcome.label.toUpperCase()} ${formatSharesQ64(priced.outcomes[outcome.index]!.p,3)}`)].join(' · ');
 return lane.status==='resolved'?`✓ ${lane.winner?.label??'Result confirmed'} won`:lane.status==='void'?'Void · full refund':lane.statusLabel;
}
const REM_TOP=4,REM_STEP=1.25,REM_AXIS=1.875;
function Bolt({goal,first,last}:{goal:MatchGoal;first:number;last:number}){
 const depth=REM_TOP+first*REM_STEP+REM_STEP/2-REM_AXIS,px=depth*16,z=(f:number)=>Math.round(6+f*(px-6));
 return <>
  <svg className="ds3-mtl-bolt" style={{left:`${goal.pos}%`,height:`calc(${REM_TOP-REM_AXIS}rem + ${first+.5} * var(--mtl-step))`}} viewBox={`0 0 12 ${px}`} preserveAspectRatio="none" aria-hidden="true" focusable="false"><polyline points={`7,6 1,${z(.45)} 11,${z(.58)} 6,${px}`}/></svg>
  {last>first&&<span className="ds3-mtl-conn" aria-hidden="true" style={{left:`${goal.pos}%`,top:`calc(${REM_TOP}rem + ${first+.5} * var(--mtl-step))`,height:`calc(${last-first} * var(--mtl-step))`}}/>}
 </>;
}
/** Hide an axis tick (KO/HT/FT) wherever the now-label actually overlaps it: font, width and text zoom all change that. */
export type AxisSelectors=Readonly<{labels:string;ticks:string;clamped:string}>;
const AXIS_SELECTORS:AxisSelectors={labels:'.ds3-mtl-nowl',ticks:'.ds3-mtl-tk',clamped:'.ds3-mtl-gl'};
export function useAxisCollisions<T extends HTMLElement=HTMLDivElement>(key:string|null,selectors:AxisSelectors=AXIS_SELECTORS){
 const ref=useRef<T>(null),state=useRef({width:-1,frame:0});
 const measure=useCallback(()=>{
  const root=ref.current;if(!root)return;
  // Read the whole geometry before any attribute write can invalidate layout.
  const labels=[...root.querySelectorAll<HTMLElement>(selectors.labels)].map(e=>e.getBoundingClientRect()).filter(r=>r.width>0);
  const ticks=[...root.querySelectorAll<HTMLElement>(selectors.ticks)].map(e=>({e,r:e.getBoundingClientRect()}));
  const box=root.getBoundingClientRect();
  const clamped=[...root.querySelectorAll<HTMLElement>(selectors.clamped)].map(e=>({e,w:e.getBoundingClientRect().width,at:parseFloat(e.style.left)/100*box.width}));
  state.current.width=box.width;
  for(const {e,r} of ticks){
   const hit=r.width>0&&labels.some(l=>l.left<r.right+4&&l.right>r.left-4&&l.top<r.bottom&&l.bottom>r.top);
   if(e.hasAttribute('data-collide')!==hit)e.toggleAttribute('data-collide',hit);
  }
 for(const {e,w,at} of clamped){const value=!w||!box.width?'':at-w/2<0?'start':at+w/2>box.width?'end':'';if((e.dataset.clamp??null)!==value)e.dataset.clamp=value;}
 },[selectors.labels,selectors.ticks,selectors.clamped]);
 const schedule=useCallback(()=>{
  // Key, resize and font changes share one prepaint read, outside the React commit.
  if(state.current.frame)return;
  state.current.frame=requestAnimationFrame(()=>{state.current.frame=0;measure();});
 },[measure]);
 useLayoutEffect(()=>{
  const root=ref.current;if(key===null||!root)return;
  let live=true;
  const scheduleLive=()=>{if(live)schedule();};
  const observer=typeof ResizeObserver==='undefined'?null:new ResizeObserver(entries=>{const last=entries[entries.length-1];if(last&&last.contentRect.width!==state.current.width)scheduleLive();});
  observer?.observe(root);void document.fonts?.ready.then(scheduleLive);
  return ()=>{live=false;observer?.disconnect();if(state.current.frame)cancelAnimationFrame(state.current.frame);state.current.frame=0;};
 },[key!==null,schedule]);
 useLayoutEffect(()=>{if(key!==null)schedule();},[key,schedule]);
 return ref;
}
/** The goal a MODEL strike replays, and the lanes it closed and opened (ids). Pure: reads the model, never changes it. */
export function strikeTargets(model:MatchTimelineModel,strike:MatchStrike|null|undefined){
 if(!strike)return null;
 const index=strike.goalIndex??model.goals.reduce((found,goal,at)=>goal.valid?at:found,-1),goal=model.goals[index];
 if(!goal||!goal.valid)return null;
 return {index,opened:model.lanes.filter(lane=>lane.openingMs===goal.ms&&lane.period===goal.period).map(lane=>lane.id),
  closed:model.lanes.filter(lane=>lane.status==='resolved'&&lane.close?.ms===goal.ms).map(lane=>lane.id)};
}
/** Each new strike key flips a/b so the same CSS animation restarts without remounting (DS3.4 rule). */
export function useStrikePhase(key:string|undefined):'a'|'b'|null {
 const ref=useRef<{key:string|undefined;phase:'a'|'b'}>({key:undefined,phase:'b'});
 if(key!==undefined&&key!==ref.current.key)ref.current={key,phase:ref.current.phase==='a'?'b':'a'};
 return key===undefined?null:ref.current.phase;
}
const STEP_GOAL=.32,STEP_LANE=.1,GROW=.7;
/** DS3.3 MatchTimeline v3: label-free lanes, lightning from the goal to the market it opened, details on hover/focus. */
export function MatchTimeline({match,projection,rows,selected,names,display,title='In this match',archive,linkSelected=false,economics,strike,stateLabel=true}:Props){
 const shown=Boolean(match&&selected&&display(selected)?.verified&&selected.original_terms.source_id===projection?.source_id&&selected.original_terms.fixture_id===projection?.fixture_id);
 const model=shown?matchTimelineModel({match,projection,rows,selectedId:selected!.market_id,display,names,archive}):null;
 const axisNow=model?.now??null,axisLabel=axisNow?(stateLabel?model!.playhead:axisNow.minute):null;
 const axis=useAxisCollisions(model?JSON.stringify([model.goals.map(g=>[g.pos,g.valid,g.minute,g.score]),axisNow?.pos??null,axisLabel]):null);
 // First-show intro, once per mount: goals pop in order, bolts draw, lanes grow. Later renders never replay it.
 const [intro,setIntro]=useState(true);
 const introGoals=model?.goals.length??0,introLanes=model?.lanes.length??0;
 useEffect(()=>{if(!shown||!intro)return;const timer=setTimeout(()=>setIntro(false),Math.ceil((.3+introGoals*STEP_GOAL+introLanes*STEP_LANE+GROW+.4)*1000));return ()=>clearTimeout(timer);},[shown,intro,introGoals,introLanes]);
 const phase=useStrikePhase(strike?.key);
 if(!shown||!model)return null;
 const {goals,lanes,now}=model;
 const nowLabel=now?(stateLabel?model.playhead:now.minute):null;
 const target=phase?strikeTargets(model,strike):null;
 const lastValid=goals.reduce((found,goal,index)=>goal.valid?index:found,-1);
 return <section className="ds3-mtl-block" aria-label="Match timeline" data-archive={model.archive||undefined} data-headed={title!==null||undefined}>
  {title!==null&&<div className="ds3-mtl-head"><h2>{title}</h2>{model.countLabel&&<span>{model.countLabel}</span>}</div>}
  <div ref={axis} className="ds3-mtl" data-intro={intro||undefined} data-warning={model.warning||undefined} style={{height:`calc(${REM_TOP+.5}rem + ${lanes.length} * var(--mtl-step))`}} role="group" aria-label="Goals and the markets they opened">
   <span className="ds3-mtl-line" aria-hidden="true"/>
   {now&&<span className="ds3-mtl-played" aria-hidden="true" style={{width:`${now.pos}%`}}/>}
   <span className="ds3-mtl-tk" data-edge="start" data-hidden={goals.some(goal=>goal.pos<4)?'':undefined}>KO</span>
   <span className="ds3-mtl-tk" data-hidden={now&&Math.abs(now.pos-50)<4.5?'':undefined} style={{left:'50%'}}>HT</span>
   <span className="ds3-mtl-tk" data-edge="end" data-hidden={goals.some(goal=>goal.pos>96)||(now&&now.pos>92)?'':undefined}>FT</span>
   {now&&<><span className="ds3-mtl-now" aria-hidden="true" style={{left:`${now.pos}%`}}/><span className="ds3-mtl-nowl" data-freshness={model.freshness} data-long={nowLabel!==now.minute||undefined} data-flip={now.pos>(nowLabel!==now.minute?84:88)?'':undefined} title={nowLabel!==model.playhead?model.playhead??undefined:undefined} style={{left:`${now.pos}%`}}>{nowLabel}</span></>}
   {goals.map((goal,index)=>{
    const opened=lanes.flatMap((lane,laneIndex)=>goal.valid&&lane.openingMs===goal.ms&&lane.period===goal.period?[laneIndex]:[]);
    return <span key={index} className="ds3-mtl-goal" data-valid={goal.valid} data-strike={target?.index===index?phase!:undefined} style={{'--dl':`${(index*STEP_GOAL).toFixed(2)}s`} as CSSProperties}>
     {opened.length>0&&<Bolt goal={goal} first={opened[0]!} last={opened[opened.length-1]!}/>}
     {goal.valid&&<span className="ds3-mtl-gl" aria-hidden="true" data-edge={goal.pos<4?'start':goal.pos>96?'end':undefined} style={{left:`${goal.pos}%`}}>{goal.score&&<b>{goal.score[0]}–{goal.score[1]}</b>}<small>{goal.minute}</small></span>}
     <i className="ds3-mtl-gd" aria-hidden="true" data-last={index===lastValid||undefined} style={{left:`${goal.pos}%`}}/>
    </span>;
   })}
   {lanes.map((lane,index)=>{
    const drawEnd=lane.status==='resolved'&&lane.close?Math.max(lane.start,Math.min(lane.end,lane.close.pos)):lane.end;
    const running=lane.observed?.status==='open'||lane.observed?.status==='paused';
    const played=running&&now?Math.max(0,Math.min(100,(now.pos-lane.start)/((lane.end-lane.start)||1)*100)):running?0:100;
    const dot=running&&now!==null&&now.pos>=lane.start&&now.pos<=lane.end,pulse=dot&&model.live;
    const by=goals.findIndex(goal=>goal.valid&&goal.ms===lane.openingMs&&goal.period===lane.period),sibling=by<0?index:index-lanes.findIndex(other=>other.openingMs===lane.openingMs&&other.period===lane.period);
    const delay=by<0?.3+index*STEP_LANE:.3+by*STEP_GOAL+sibling*STEP_LANE,fresh=target?.opened.indexOf(lane.id)??-1;
    const style={top:`calc(${REM_TOP}rem + ${index} * var(--mtl-step))`,left:`${lane.start}%`,width:`${Math.max(0,drawEnd-lane.start)}%`,'--np':`${played}%`,'--dl':`${delay.toFixed(2)}s`,'--sd':`${(1.25+Math.max(0,fresh)*STEP_LANE).toFixed(2)}s`} as CSSProperties;
    const meta=laneMeta(lane),statusText=laneStatusText(lane,economics?.(lane.row));
    const aria=`${lane.question}, ${meta}, ${statusText}`;
    const tip=<span className="ds3-mtl-tip"><strong>{lane.question}</strong><span className="ds3-mtl-tip-m">{meta}</span><span className="ds3-mtl-tip-s">{statusText}</span><span className="ds3-mtl-tip-c">{lane.current&&!linkSelected?'You are on this market':running?'Open market →':'View results →'}</span></span>;
    const attrs={className:'ds3-mtl-lane','data-status':lane.status,'data-running':running||undefined,'data-dot':dot||undefined,'data-pulse':pulse||undefined,'data-current':lane.current||undefined,'data-current-market-window':lane.current?'':undefined,'data-deadline':lane.deadline,'data-flip':drawEnd>62?'':undefined,'data-outcome-role':lane.winner?.role,'data-strike-new':fresh>=0?phase!:undefined,'data-strike-closed':target?.closed.includes(lane.id)?phase!:undefined,style};
    return lane.current&&!linkSelected?<span key={lane.id} {...attrs} tabIndex={0} role="group" aria-label={`${aria}. You are on this market`}><span className="ds3-mtl-bar"/>{tip}</span>:<a key={lane.id} {...attrs} href={lane.href} aria-label={aria}><span className="ds3-mtl-bar"/>{tip}</a>;
   })}
  </div>
  {goals.length>0&&<ol className="ui-visually-hidden" aria-label="Goals">{goals.map((goal,index)=><li key={index}>{goal.valid?goal.text:<><s>{goal.text}</s> VAR · Cancelled goal</>}</li>)}</ol>}
 </section>;
}
