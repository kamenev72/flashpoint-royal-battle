import {useCallback,useEffect,useLayoutEffect,useMemo,useRef,useState,type CSSProperties,type ReactNode} from 'react';
import type {MarketsProjection,NativeTermsInput} from '@flashpoint/client';
import {matchTeams,type MarketDisplay} from '../display/teams';
import {EnglandFlag,ArgentinaFlag,NeutralFlag} from '../display/flags';
import type {MarketEconomics} from '../markets/market-economics';
import {MarketQuestion} from './market-question';
import {MatchMarkets} from '../markets/match-markets';
import {matchTimelineModel,type MatchLane} from '../markets/match-timeline';
import {MarketRow} from './market-row';
import {HubView} from './hub-view';
import {LiveTimeBar,useLiveTimeSource} from '../markets/live-time-bar';
import {LiveMarketRows,LiveNewMarketCue} from '../markets/live-markets';
import {MatchClock,ScoreboardAsOfLine,sourceMinute} from './match-clock';
import {MatchScrubber} from '../markets/match-scrubber';
import {FollowSwitch,NewMarketCue} from '../markets/market-chips';
import {behind,minuteLabel,positionRank,termsIdentity,useTimeSelector,type MatchTimeControl,type TimeSnapshot} from '../markets/time-control';
const flags={EnglandFlag,ArgentinaFlag,NeutralFlag};
type Match=NonNullable<MarketsProjection['match']>;
type ScoreFrame=Readonly<{binding:string;seq:bigint;score:readonly number[];timeline:readonly string[];clock:bigint}>;
type ScoreMotion=Readonly<{key:string;side:number;old:number;next:number;trails:number;sparks:number}>;
const goalTuple=(goal:Match['timeline'][number])=>JSON.stringify([goal.side,goal.period,goal.clock_ms,goal.confirmed,goal.valid]);
function elapsed(value:string|null):bigint|null {
 if(value===null||! /^(0|[1-9]\d{0,19})$/.test(value))return null;
 const parsed=BigInt(value);return parsed<=(1n<<64n)-1n?parsed:null;
}
/** UI-local RAM evidence only: no goal ID, delivery guarantee or durable state. */
function scoreFrame(projection:MarketsProjection|null,match:Match|undefined,selected:NativeTermsInput|undefined,replay:boolean):ScoreFrame|null {
 const clock=elapsed(match?.clock_ms??null),seq=elapsed(projection?.cursor.seq??null);
 const row=projection?.markets.find(row=>row.market_id===selected?.market_id);
 // The current DTO proves only local_archive. Fresh/finalized archive data is
 // still history, so production motion stays inactive until a future wire owner
 // proves live provenance; neither a cursor nor a UI prop grants that proof.
 if(!projection||!match||!selected||replay||projection.history_class==='local_archive'||projection.freshness!=='fresh'||!projection.finalized_current||projection.source_age_ms===null||!projection.source.healthy||projection.source.reliability!=='reliable'||projection.source.error!==null||projection.chain_status!=='finalized_cache'||projection.context_slot===null||!match.healthy||match.var_active||!['first_half','second_half'].includes(match.period??'')||row?.observed?.status==='paused'||row?.observed?.status==='void'||row?.desired_status==='paused'||clock===null||seq===null)return null;
 if(match.score.length!==2||match.score.some(score=>!Number.isInteger(score)||score<0||score>0xffffffff))return null;
 const timeline=match.timeline.map(goalTuple);
 if(new Set(timeline).size!==timeline.length)return null;
 let last=0n;
 for(const goal of match.timeline){const time=elapsed(goal.clock_ms);if(time===null||time<last||time>clock||![1,2].includes(goal.side)||![1,2].includes(goal.period))return null;last=time;}
 return {binding:JSON.stringify([projection.source_id,projection.fixture_id,selected.market_id,selected.terms_hash]),seq,score:[...match.score],timeline,clock};
}
function motionTokens(element:HTMLElement){
 const local=getComputedStyle(element),root=getComputedStyle(document.documentElement);
 const token=(name:string)=>(local.getPropertyValue(name)||root.getPropertyValue(name)).trim();
 const duration=(name:string)=>{const value=token(name),match=/^(\d+(?:\.\d+)?)(ms|s)$/.exec(value);return match?Number(match[1])*(match[2]==='s'?1000:1):0;};
 const fall=duration('--ds-score-fall');
 const lifetime=Math.max(duration('--ds-score-glow'),duration('--ds-score-cool'),fall+duration('--ds-score-old-exit'),fall+duration('--ds-score-impact'),fall+duration('--ds-score-shake'),fall+duration('--ds-score-sparks'),fall+duration('--ds-score-ring')+duration('--ds-score-ring-delay'));
 const count=(name:string,ceiling:number)=>{const value=Number(token(name));return Number.isInteger(value)&&value>=0?Math.min(value,ceiling):0;};
 return {lifetime,trails:count('--ds-score-trails',3),sparks:count('--ds-score-spark-count',24)};
}
function ScoreGlyphs({motion}:{motion:ScoreMotion}){
 return <div key={motion.key} className="ds3-score-change" data-score-change={motion.key} data-side={motion.side} aria-hidden="true">
  <div className="ds3-score-glyphs"><span className="ds3-score-old">{motion.old}</span><span className="ds3-score-new">{motion.next}</span>{Array.from({length:motion.trails},(_,index)=><span className="ds3-score-trail" style={{'--score-trail-index':index+1} as CSSProperties} key={index}>{motion.next}</span>)}</div>
  <i className="ds3-score-ring"/><i className="ds3-score-ring ds3-score-ring--second"/>
  {Array.from({length:motion.sparks},(_,index)=><i className="ds3-score-spark" style={{'--score-spark-index':index,'--score-spark-count':motion.sparks} as CSSProperties} key={index}/>)}
 </div>;
}
/** Decorative MODEL only. It accepts no projection and proves no source event. */
export function ScoreChangeModelPreview({previous,next,side,evidence}:{previous:number;next:number;side:0|1;evidence:'model'}){
 const surface=useRef<HTMLDivElement>(null),timer=useRef<ReturnType<typeof setTimeout>|null>(null);
 const [motion,setMotion]=useState<ScoreMotion|null>(null);
 const valid=Number.isInteger(previous)&&previous>=0&&Number.isInteger(next)&&next===previous+1&&next<=0xffffffff;
 useLayoutEffect(()=>{
  setMotion(null);
  const media=typeof matchMedia==='function'?matchMedia('(prefers-reduced-motion: reduce)'):null;
  if(evidence!=='model'||!media||media.matches||!surface.current||!valid)return;
  const tokens=motionTokens(surface.current);if(tokens.lifetime<=0)return;
  const cancel=()=>{if(timer.current!==null)clearTimeout(timer.current);timer.current=null;setMotion(null);};
  setMotion({key:JSON.stringify(['model',previous,next,side]),old:previous,next,side,trails:tokens.trails,sparks:tokens.sparks});
  timer.current=setTimeout(cancel,tokens.lifetime);
  const preference=(event:MediaQueryListEvent)=>{if(event.matches)cancel();};media.addEventListener('change',preference);
  return ()=>{media.removeEventListener('change',preference);if(timer.current!==null)clearTimeout(timer.current);timer.current=null;};
 },[previous,next,side,evidence,valid]);
 return <div className="ds3-score-model" data-evidence="model"><p>MODEL · Score change preview</p><div className="ds3-score-stage" ref={surface}><span className="ds3-score-model-final" data-side={side} aria-hidden="true">{valid?next:''}</span>{motion&&<ScoreGlyphs motion={motion}/>}</div></div>;
}
function scoreStatus(projection:MarketsProjection|null,match:Match,replay:boolean,withClock:boolean):string {
 const minute=sourceMinute(match),freshness=projection?.freshness??'unknown',archive=projection?.history_class==='local_archive';
 const state=replay?'REPLAY':archive?'ARCHIVE':freshness==='stale'?'STALE':freshness==='unknown'?'FRESHNESS UNKNOWN':match.var_active?'PAUSED':!match.healthy||!projection?.source.healthy?'SOURCE UNAVAILABLE':match.period==='half_time'?'HALF-TIME':match.period==='full_time'?'FULL-TIME':projection?.finalized_current&&projection.source.reliability==='reliable'&&projection.source.error===null&&minute?'LIVE':'SOURCE OBSERVATION';
 return state+((replay||archive)&&freshness!=='fresh'?` · ${freshness==='stale'?'STALE':'FRESHNESS UNKNOWN'}`:'')+(minute?` · AS OF ${minute}`:match.period==='half_time'?' · HALF-TIME':match.period==='full_time'?' · FULL-TIME':' · SOURCE CLOCK UNAVAILABLE')+(withClock&&state!=='SOURCE UNAVAILABLE'&&(!match.healthy||!projection?.source.healthy)?' · SOURCE UNAVAILABLE':'')+(withClock&&(projection?.source_age_ms??null)===null?' · SOURCE AGE UNKNOWN':'');
}
/** Shared by LiveHub and its labelled simulated catalog, with the same binding. */
export function MatchScoreboard({projection,selected,verified,replay,clock,statusBelow=false}:{projection:MarketsProjection|null;selected:NativeTermsInput|undefined;verified:boolean;replay:boolean;clock?:ReactNode;statusBelow?:boolean}){
 const match=verified&&selected&&projection?.source_id===selected.original_terms.source_id&&projection?.fixture_id===selected.original_terms.fixture_id?projection.match:undefined;
 const surface=useRef<HTMLDivElement>(null),baseline=useRef<ScoreFrame|null>(null),seen=useRef<string[]>([]),timer=useRef<ReturnType<typeof setTimeout>|null>(null);
 const [intersecting,setIntersecting]=useState(false),[documentVisible,setDocumentVisible]=useState(()=>document.visibilityState==='visible'),[reduced,setReduced]=useState(()=>typeof matchMedia==='function'?matchMedia('(prefers-reduced-motion: reduce)').matches:true),[motion,setMotion]=useState<ScoreMotion|null>(null);
 const previousVisible=useRef(false),everVisible=useRef(false),previousReduced=useRef(reduced),suppressNext=useRef(false),lastInput=useRef('');
 const visible=intersecting&&documentVisible;
 const frame=scoreFrame(projection,match,selected,replay);
 const input=JSON.stringify([frame?.binding,projection?.cursor.seq,match,projection?.history_class,projection?.freshness,projection?.finalized_current,projection?.source,projection?.source_age_ms,projection?.chain_status,projection?.context_slot,selected?.market_id,projection?.markets.find(row=>row.market_id===selected?.market_id)?.observed?.status,replay]);
 function cancel(){if(timer.current!==null)clearTimeout(timer.current);timer.current=null;setMotion(null);}
 useEffect(()=>{
  const element=surface.current;
  // Without viewport proof, display the final score and never animate.
  const observer=element&&typeof IntersectionObserver==='function'?new IntersectionObserver(entries=>setIntersecting(entries.some(entry=>entry.isIntersecting&&entry.intersectionRatio>0))):null;
  if(element)observer?.observe(element);
  const visibility=()=>setDocumentVisible(document.visibilityState==='visible');document.addEventListener('visibilitychange',visibility);
  const media=typeof matchMedia==='function'?matchMedia('(prefers-reduced-motion: reduce)'):null;
  const preference=(event:MediaQueryListEvent)=>setReduced(event.matches);media?.addEventListener('change',preference);
  return ()=>{observer?.disconnect();document.removeEventListener('visibilitychange',visibility);media?.removeEventListener('change',preference);if(timer.current!==null)clearTimeout(timer.current);};
 },[]);
 useLayoutEffect(()=>{
  const changed=lastInput.current!==input;lastInput.current=input;
  if(visible&&!previousVisible.current){if(everVisible.current)suppressNext.current=true;everVisible.current=true;baseline.current=null;}
  if(previousReduced.current!==reduced){baseline.current=null;if(!reduced)suppressNext.current=true;}
  previousVisible.current=visible;previousReduced.current=reduced;
  if(!visible||reduced||!frame){baseline.current=null;cancel();return;}
  const previous=baseline.current;baseline.current=frame;
  if(suppressNext.current){if(changed)suppressNext.current=false;cancel();return;}
  if(!previous||previous.binding!==frame.binding){cancel();return;}
  const sameScore=previous.score.every((value,index)=>value===frame.score[index]);
  const sameHistory=previous.timeline.length===frame.timeline.length&&previous.timeline.every((value,index)=>value===frame.timeline[index]);
  if(sameScore&&sameHistory&&frame.seq>=previous.seq)return;
  const side=frame.score.findIndex((value,index)=>value===previous.score[index]!+1);
  const added=match!.timeline[match!.timeline.length-1];
  const unambiguous=frame.seq>previous.seq&&frame.clock>=previous.clock&&side>=0&&frame.score[1-side]===previous.score[1-side]&&frame.timeline.length===previous.timeline.length+1&&previous.timeline.every((value,index)=>value===frame.timeline[index])&&added?.confirmed&&added.valid&&added.side===side+1&&elapsed(added.clock_ms)!>=previous.clock;
  if(!unambiguous){cancel();return;}
  const key=JSON.stringify([frame.binding,previous.score,frame.score,goalTuple(added)]);
  if(seen.current.includes(key)){cancel();return;}
  const tokens=surface.current?motionTokens(surface.current):null;
  if(!tokens||tokens.lifetime<=0){cancel();return;}
  cancel();seen.current.push(key);if(seen.current.length>64)seen.current.shift();
  setMotion({key,side,old:previous.score[side]!,next:frame.score[side]!,trails:tokens.trails,sparks:tokens.sparks});
  timer.current=setTimeout(()=>{timer.current=null;setMotion(null);},tokens.lifetime);
 },[input,visible,reduced]);
 return <div className="ds3-score-stage" ref={surface}>
  {match?<><p className="match-score ds3-score-value" aria-label="Current score" aria-live="polite" aria-atomic="true"><span>{match.score[0]}</span><span> – </span><span>{match.score[1]}</span></p>
   {clock!==undefined&&<ScoreboardAsOfLine.Provider value={true}>{clock}</ScoreboardAsOfLine.Provider>}
   {/* One as-of line: with an embedded clock it also carries source health and age, stated once. */}
   {!statusBelow&&<p className="score-label">{scoreStatus(projection,match,replay,clock!==undefined)}</p>}
   {motion&&<ScoreGlyphs motion={motion}/>}
  </>:<><p>Current match details are not available yet.</p>{clock}</>}
 </div>;
}
type HubSlots=Readonly<{panel:ReactNode;controlsSlot?:ReactNode;marketHidden?:boolean;details?:ReactNode;rules?:ReactNode;chartSlot?:ReactNode;dataSlot?:ReactNode;shareSlot?:ReactNode;positionSlot?:ReactNode}>;
export type LiveHubTimeline=Readonly<{control:MatchTimeControl;binding?:NativeTermsInput;onSelect:(id:string)=>void;ready:boolean;display?:(row:NativeTermsInput)=>MarketDisplay|undefined;positionSummaries?:ReadonlyMap<string,string>}>;
type LiveHubProps=Readonly<{projection:MarketsProjection|null;projectionReceivedAt?:number;rows:readonly NativeTermsInput[];displays:ReadonlyMap<string,MarketDisplay>;selectedId:string|null;economics?:MarketEconomics|null;view?:'hub'|'market';timeline?:LiveHubTimeline}>&HubSlots;
export function TimeControlClock({control}:{control:MatchTimeControl}){
 const label=useTimeSelector(control,s=>s.period==='half_time'?'Half-time':s.period==='full_time'?'Full-time':minuteLabel(s),'');
 const paused=useTimeSelector(control,s=>s.varActive,false);
 return <div className="match-clock ds35-match-clock" data-state={paused?'paused':'replay'} role="group" aria-label="Match clock"><div className="match-clock-plate"><span className="match-clock-value" aria-label="Current minute">{label}</span><span className="clock-replay">Replay</span>{paused&&<span className="clock-paused">Paused · VAR</span>}</div></div>;
}
/** MODEL goal cue: crisp digit swap + one lava glow pulse and ring burst on the scoring digit (≤700ms), inside the scoreboard. */
export const GOAL_FX_MS=700;
type GoalFx=Readonly<{key:string;side:0|1}>;
export function TimeControlScore({control,verified}:{control:MatchTimeControl;verified:boolean}){
 const score=useTimeSelector(control,s=>s.score.join(' – '),''),dragging=useTimeSelector(control,s=>s.dragging,false),varActive=useTimeSelector(control,s=>s.varActive,false);
 const surface=useRef<HTMLDivElement>(null),previous=useRef<Readonly<{score:readonly [number,number];rank:number}>|null>(null),timer=useRef<ReturnType<typeof setTimeout>|null>(null);
 const [fx,setFx]=useState<GoalFx|null>(null);
 useEffect(()=>()=>{if(timer.current!==null)clearTimeout(timer.current);timer.current=null;},[]);
 useLayoutEffect(()=>{
  const snapshot=control.getSnapshot(),prior=previous.current,rank=positionRank(snapshot);previous.current={score:snapshot.score,rank};
  if(timer.current!==null){clearTimeout(timer.current);timer.current=null;setFx(null);}
  const media=typeof matchMedia==='function'?matchMedia('(prefers-reduced-motion: reduce)'):null,side=snapshot.score.findIndex((value,index)=>prior&&value===prior.score[index]!+1);
  // Only a forward pass over exactly one valid goal of the bound script animates; drags, rewinds and VAR never do.
  const goal=control.getMoments().some(m=>m.kind==='goal'&&m.valid&&m.side===side+1&&positionRank(m.review?.until??m.at)<=rank&&prior&&positionRank(m.review?.until??m.at)>prior.rank);
  if(!verified||dragging||varActive||!prior||rank<=prior.rank||side<0||snapshot.score[1-side]!==prior.score[1-side]||!goal||!media||media.matches||!surface.current||document.visibilityState!=='visible')return;
  setFx({key:JSON.stringify(['model',prior.score,snapshot.score,rank]),side:side as 0|1});
  timer.current=setTimeout(()=>{timer.current=null;setFx(null);},GOAL_FX_MS);
  const preference=(event:MediaQueryListEvent)=>{if(event.matches){if(timer.current!==null)clearTimeout(timer.current);timer.current=null;setFx(null);}};media.addEventListener('change',preference);
  return()=>media.removeEventListener('change',preference);
 },[control,score,dragging,varActive,verified]);
 const valid=verified&&control.getSnapshot().score.length===2&&control.getSnapshot().score.every(value=>Number.isInteger(value)&&value>=0&&value<=0xffffffff);
 const parts=score.split(' – ');
 const digit=(index:0|1)=>{const goal=fx?.side===index;return <span key={goal?fx.key:`digit-${index}`} className="ds35-score-digit" data-goal={goal?'':undefined} data-evidence={goal?'model':undefined}>{parts[index]}{goal&&<i className="ds35-goal-ring" aria-hidden="true"/>}</span>;};
 return <div className="ds35-score" ref={surface} data-goal-fx={fx?'':undefined}>{valid?<><strong className="featured-score-number" aria-label="Current score" aria-live="off">{digit(0)}<span className="ds35-score-dash"> – </span>{digit(1)}</strong><span className="ui-visually-hidden" data-score-announcement="" aria-live={dragging?'off':'polite'} aria-atomic="true">Current score {score}</span></>:<p>Current match details are not available yet.</p>}</div>;
}
function TimeControlQuestion({control,row,display,projection,economics}:{control:MatchTimeControl;row:NativeTermsInput|undefined;display:MarketDisplay|undefined;projection:MarketsProjection|null;economics?:MarketEconomics|null}){
 const market=control.markets.find(m=>m.marketId===row?.market_id),select=useCallback((s:TimeSnapshot)=>Boolean(market&&positionRank(s)<positionRank(market.birth)),[market]);
 const future=useTimeSelector(control,select,false),isBehind=useTimeSelector(control,behind,false);
 if(!row||!display?.verified||future)return null;
 if(isBehind)return <article className="market-question" aria-label={display.question}><h1 id={'question-'+row.market_id}>{display.question}</h1><p>Release to update</p></article>;
 const projected=projection?.markets.find(m=>m.market_id===row.market_id),pending=projected?.pending_outcome;
 return <MarketQuestion row={row} display={display} observed={projected?.observed} economics={economics} archive={false} answerIndex={pending&&(pending.kind==='pending_end'||pending.kind==='winner')&&Number.isInteger(pending.index)?pending.index:null}/>;
}
function TimeControlHub({projection,rows,displays,selectedId,panel,details,rules,chartSlot,dataSlot,positionSlot,economics,timeline}:{timeline:LiveHubTimeline}&LiveHubProps){
 const control=timeline.control,display=(row:NativeTermsInput)=>timeline.display?.(row)??(timeline.display?undefined:displays.get(termsIdentity(row)));
 const selected=rows.find(row=>row.market_id===selectedId),binding=timeline.binding,verified=Boolean(binding&&display(binding)?.verified&&projection?.match&&projection.source_id===binding.original_terms.source_id&&projection.fixture_id===binding.original_terms.fixture_id);
 const teams=matchTeams(binding?.original_terms??{source_id:0,fixture_id:'0'}),names=useMemo(()=>teams.names,[control,binding?.market_id]);
 const lanes=useMemo(()=>selected&&display(selected)?.verified?matchTimelineModel({match:projection?.match,projection,rows,selectedId,display,names,archive:false}).lanes:[],[projection,rows,selectedId,displays]);
 const rulesBody=rules??details;
 // Stable identity for the memoised scrubber: lane clicks take the chips' selection path.
 const onSelect=useRef(timeline.onSelect);useLayoutEffect(()=>{onSelect.current=timeline.onSelect;});const selectLane=useCallback((id:string)=>onSelect.current(id),[]);
 return <section className="live-hub market-screen" aria-label="Match hub" data-time-control="" data-ds-density="compact" data-script-ready={timeline.ready?'':undefined}><div className="market-grid hub-markets">
  <header className="featured-match market-scoreboard market-area-scoreboard ds35-scoreboard-row"><span className="ds35-model-label" title={control.evidence.label}><span className="ds35-model-chip" aria-hidden="true">MODEL · scripted replay</span><span className="ui-visually-hidden">{control.evidence.label}</span></span><div className="ds35-scoreboard-teams">{teams.names.map((name,index)=>{const Flag=flags[teams.flags[index]??'NeutralFlag'];return <span className="ds35-team" key={index}><Flag aria-hidden="true"/><span>{name}</span></span>;})}<TimeControlScore control={control} verified={verified}/></div><TimeControlClock control={control}/></header>
  <div className="market-area-scrubber"><MatchScrubber control={control} names={names} lanes={lanes} onSelect={selectLane}/></div>
  {/* Operator 2026-10-14 round 2: no chips strip (it duplicated the rows); the NEW cue shares the question line. */}
  <div className="market-area-question ds35-question-row"><TimeControlQuestion control={control} row={selected} display={selected?display(selected):undefined} projection={projection} economics={economics}/><NewMarketCue control={control} rows={rows} display={display} selectedId={selectedId} onSelect={timeline.onSelect}/></div>
  <aside className="market-area-side hub-purchase" aria-label="Ticket"><div className="market-area-ticket">{panel}</div><div className="market-area-position">{positionSlot}</div></aside>
  {/* The Follow switch is first visually and in keyboard order; the chart itself owns the growing slot. */}
  <div className="market-area-chart ds35-chart-area"><FollowSwitch control={control}/>{chartSlot??<p className="ds35-empty-chart">{rows.length===0?'Market opens at kickoff':'No market is open at this minute'}</p>}</div>
  <section className="market-area-match market-in-match" aria-label="In this match"><MatchMarkets projection={projection} rows={rows} display={display} selectedId={selectedId} names={names} economics={row=>row.market_id===selectedId?economics:control.economicsOf?.(row.market_id)??null} scripted={{control,positionSummaries:timeline.positionSummaries}}/></section>
  {dataSlot&&<div className="market-area-tabs">{dataSlot}</div>}{rulesBody&&<section className="market-area-rules market-rules-section" aria-labelledby="market-rules-title"><h2 id="market-rules-title">Rules</h2>{rulesBody}</section>}
 </div></section>;
}
/** Display composition only. App and TradePanel retain admission and draft ownership. */
export function LiveHub({projection,projectionReceivedAt,rows,displays,selectedId,panel,controlsSlot,marketHidden=false,details,rules,chartSlot,dataSlot,shareSlot,positionSlot,economics,view='market',timeline}:LiveHubProps){
 // MODEL replay: the hub sits in one hidden/inert wrapper until the replay projection is admitted.
 if(timeline)return <div hidden={marketHidden} inert={marketHidden}><TimeControlHub projection={projection} rows={rows} displays={displays} selectedId={selectedId} panel={panel} details={details} rules={rules} chartSlot={chartSlot} dataSlot={dataSlot} positionSlot={positionSlot} economics={economics} timeline={timeline}/></div>;
 if(view==='hub')return <HubView projection={projection} rows={rows} displays={displays} selectedId={selectedId} economics={row=>row.market_id===selectedId?economics:null}/>;
 const selected=rows.find(row=>row.market_id===selectedId)??rows[0];
 const display=(row:NativeTermsInput)=>displays.get(JSON.stringify([row.market_id,row.terms_hash,row.question_key,row.original_terms]));
 const source=selected?.original_terms??projection??{source_id:0,fixture_id:'0'};
 const teams=matchTeams(source);
 const verified=Boolean(selected&&display(selected)?.verified);
 const match=selected&&verified&&projection?.source_id===source.source_id&&projection?.fixture_id===source.fixture_id?projection.match:undefined;
 const archive=projection?.history_class==='local_archive';
 // The read-only clock reads only the projection bound to the verified selected fixture; otherwise it reads nothing.
 const timeSource=useLiveTimeSource(match?projection:null,projectionReceivedAt);
 const team=(index:0|1)=>{const Flag=flags[teams.flags[index]??'NeutralFlag'];return <span className="ds35-team" data-side={index}><Flag aria-hidden="true"/><span className="team-name">{teams.names[index]}</span></span>;};
 const rulesBody=rules??details;
 // Only the selected market has verified on-chain economics here; siblings show outcomes without a pool share.
 const laneEconomics=(lane:MatchLane)=>lane.id===selected?.market_id?economics??undefined:undefined;
 const lanes=match&&selected&&verified?matchTimelineModel({match,projection,rows,selectedId:selected.market_id,display,names:teams.names,archive:archive||teams.publicReplay}).lanes:[];
 // Rows the DS3.5 list can reach stay there; any other market (no verified match context, e.g. a direct terms
 // catalogue) keeps a canonical link in a plain fallback list so it stays reachable.
 const laneIds=new Set(lanes.map(lane=>lane.id));
 const unreached=rows.filter(row=>row.market_id!==selected?.market_id&&!laneIds.has(row.market_id));
 // FP-060 step 3: the DS3.5 composition on real data. No MODEL label, replay control, Follow or scripted data:
 // the context caption takes the MODEL label's slot, the time bar is read-only and rows/cue come from verified lanes.
 return <section className="live-hub market-screen" aria-label={marketHidden?undefined:"Live hub"} data-live-layout="" data-ds-density="compact"><div className="market-grid hub-markets">
  <div hidden={marketHidden} inert={marketHidden} style={marketHidden?undefined:{display:'contents'}}>
  <header className="featured-match market-scoreboard market-area-scoreboard ds35-scoreboard-row" data-archive={archive||teams.publicReplay?'true':undefined}>
   <nav className="ds35-live-context" aria-label="Match context">
    <a className="market-back" href="/markets" aria-label="Back to live"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true"><path d="M15 18l-6-6 6-6"/></svg><span>Live</span></a>
    {teams.publicReplay?<><span className="market-context-badge">REPLAY</span><span className="match-caption">Replay of a real 2026 match</span></>:<span className="market-context-caption">Local test data</span>}
    {teams.date&&<span className="match-date">{new Date(teams.date+'T00:00:00Z').toLocaleDateString('en-US',{month:'long',day:'numeric',year:'numeric',timeZone:'UTC'})}</span>}
   </nav>
   <div className="ds35-scoreboard-teams">
    {team(0)}<div className="ds35-live-score"><MatchScoreboard projection={projection} selected={selected} verified={verified} replay={teams.publicReplay} clock={null} statusBelow/></div>{team(1)}
    {match&&<p className="ds35-live-status score-label">{scoreStatus(projection,match,teams.publicReplay,true)}</p>}
   </div>
   {/* With a bound match the score's single as-of line states stale/source/age facts (clock={null} above), so the clock
       plate does not repeat them; without one the clock keeps its own indicators. */}
   <div className="ds35-match-clock"><ScoreboardAsOfLine.Provider value={Boolean(match)}><MatchClock match={match} freshness={projection?.freshness??'unknown'} finalized={projection?.finalized_current??false} ageMs={projection?.source_age_ms??null} replay={teams.publicReplay||archive}/></ScoreboardAsOfLine.Provider></div>
  </header>
  {match&&<div className="market-area-scrubber"><LiveTimeBar source={timeSource}/></div>}
  <div className="market-area-question ds35-question-row">{selected&&<MarketQuestion row={selected} display={display(selected)} observed={projection?.markets.find(m=>m.market_id===selected.market_id)?.observed} economics={economics} archive={archive||teams.publicReplay} shareSlot={shareSlot}/>}{match&&<LiveNewMarketCue lanes={lanes} source={timeSource} selectedId={selected?.market_id??null}/>}</div>
  {/* Right column: ticket (the page anchor) with Your position below. */}
  <aside className="market-area-side hub-purchase" aria-label="Ticket"><div className="market-area-ticket">{panel}</div>{positionSlot&&<div className="market-area-position">{positionSlot}</div>}</aside>
  {chartSlot&&<div className="market-area-chart">{chartSlot}</div>}
  <section className="market-area-match market-in-match" aria-label="In this match">
   <LiveMarketRows lanes={lanes} selectedId={selected?.market_id??null} economics={laneEconomics}/>
   {unreached.length>0&&<div className="market-other-markets" role="region" aria-label="Other markets"><h3>Other markets</h3>{unreached.map(row=><MarketRow key={row.market_id} row={row} display={display(row)} observed={projection?.markets.find(m=>m.market_id===row.market_id)?.observed} selected={false}/>)}</div>}
  </section>
  {dataSlot&&<div className="market-area-tabs">{dataSlot}</div>}
  </div>
  {(rulesBody||controlsSlot)&&<section className="market-area-rules market-rules-section" aria-label={marketHidden?undefined:"Rules and demo controls"}>{rulesBody&&<div hidden={marketHidden} inert={marketHidden}><h2 id="market-rules-title">Rules</h2>{rulesBody}</div>}{controlsSlot}</section>}
 </div></section>;
}
