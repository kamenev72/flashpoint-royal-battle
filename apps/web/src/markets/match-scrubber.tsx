import {memo,useEffect,useId,useImperativeHandle,useLayoutEffect,useMemo,useRef,useState,type CSSProperties,type KeyboardEvent,type PointerEvent,type ReactNode,type Ref} from 'react';
import type {OutcomeRole} from './market-model';
import {Button} from '../components/ui/button';
import {CheckIcon,PauseIcon,PlayIcon,SkipBackIcon,SkipForwardIcon,XIcon} from '../components/icons';
import {modelPreviewTick,newMarketCue,positionRank,useTimeSelector,type MatchTimeControl,type TimeAt} from './time-control';
import {minutePosition,useAxisCollisions,type MatchLane} from './match-timeline';
import {clockText,crossingKey,domainEnd,jumpPosition,keyTarget,pointerMinute,rangeWhen,scrubGeometry,scrubValueText,seekTo,stepStop,stopAt,stopLabel,whenOf,type ScrubGeometry,type ScrubLane} from './scrub-model';
export type MatchScrubberProps=Readonly<{control:MatchTimeControl;names:readonly string[];lanes?:readonly MatchLane[];disabledReason?:string|null;
 /** MODEL lanes become buttons that select their market through the same path as the market chips. */
 onSelect?:(id:string)=>void}>;
const thumbRegistry=new WeakMap<MatchTimeControl,HTMLElement>();
const LENS_PX=80;
const axisSelectors={labels:'.ds35-scrub-gl',ticks:'.ds35-scrub-tk',clamped:'.ds35-scrub-gl'};
type RowMap=(row:number)=>number;
type Common=Readonly<{control:MatchTimeControl;geometry:ScrubGeometry;names:readonly string[];lanes:readonly MatchLane[];rowOf:RowMap}>;
const NO_LANES:readonly MatchLane[]=[];
/** The whole-match market (born at kick-off, ends at full-time) is the base lane; detected by family or window, never by key. */
export function isMainLane(lane:ScrubLane):boolean {return lane.family==='match_winner'||(lane.start<=0&&lane.end>=100);}
/** Display rows: the main lane is drawn first (top of the stack); every other lane keeps its relative order. */
export function laneRowMap(lanes:readonly ScrubLane[]):RowMap {
 const main=lanes.find(isMainLane);if(!main||main.row===0)return row=>row;
 const k=main.row;return row=>row===k?0:row<k?row+1:row;
}
export type LaneState='future'|'open'|'paused'|'settled'|'closed';
/** State at the CURRENT scrubber rank only: nothing after `current` is read. */
export function laneStateAt(lane:ScrubLane,current:number,settleRank:number|undefined):LaneState {
 if(lane.startRank>current)return 'future';
 if(settleRank!==undefined&&settleRank<=current)return 'settled';
 if(lane.endRank<=current)return 'closed';
 return visibleSegments(lane,current).at(-1)?.state==='paused'?'paused':'open';
}
const settleRanks=(geometry:ScrubGeometry)=>new Map(geometry.marks.flatMap(m=>m.kind==='settle'&&m.marketId?[[m.marketId,m.rank] as const]:[]));
export function laneName(lane:ScrubLane):string {
 if(isMainLane(lane))return 'Who wins?';
 const half=lane.start<50?'1H':'2H';
 if(lane.family==='equalizer'){const team=/Will\s+(.+?)\s+equaliz/i.exec(lane.question)?.[1];return `${team??'Equalizer'}${team?' equalize':''} · ${half}`;}
 if(lane.family==='next_goal')return `Next goal · ${half}`;
 return lane.question.length>28?lane.question.slice(0,27)+'…':lane.question;
}
/** "ARG" for a team outcome, otherwise the outcome label as shown elsewhere ("Yes", "No goal", "Draw"). */
export function shortOutcome(label:string,names:readonly string[]):string {return names.includes(label)?label.replace(/[^A-Za-z]/g,'').slice(0,3).toUpperCase():label;}
/** Known result of a settled lane: only when the settle moment is at/before the current rank AND the bound projection says so. */
function laneResult(match:MatchLane|undefined,names:readonly string[]):Readonly<{text:string;full:string;role?:OutcomeRole;voided?:true}>|null {
 if(match?.status==='void')return {text:'Void',full:'Void',voided:true};
 if(match?.status==='resolved'&&match.winner)return {text:shortOutcome(match.winner.label,names),full:`✓ ${match.winner.label}`,role:match.winner.role};
 return null;
}
function Controls({control,geometry,names,lanes,disabled}:Common&{disabled:boolean}){
 useTimeSelector(control,s=>crossingKey(geometry.ranks,positionRank(s)),0);
 const playing=useTimeSelector(control,s=>s.playing,false),speed=useTimeSelector(control,s=>s.speed,1),atEnd=useTimeSelector(control,s=>positionRank(s)===positionRank(domainEnd(geometry.events)),false);
 const [launchedControl,setLaunchedControl]=useState<MatchTimeControl|null>(()=>control.getSnapshot().playing?control:null);
 useEffect(()=>{const observe=()=>{if(control.getSnapshot().playing)setLaunchedControl(control);};observe();return control.subscribe(observe);},[control]);
 const s=control.getSnapshot(),rank=positionRank(s),prev=stepStop(geometry.stops,s,-1),next=stepStop(geometry.stops,s,1);
 const previous=prev?`Previous key moment: ${stopLabel(prev,names,rank,lanes,modelPreviewTick(s))}`:'No earlier key moment',following=next?'Next key moment':'No later key moment';
 const playLabel=playing?'Pause replay':atEnd?'Replay from kick-off':'Play replay';
 return <div className="ds35-scrub-controls" role="group" aria-label="Replay controls">
  <Button variant="icon" aria-label={previous} title={previous} disabled={disabled||!prev} onClick={()=>control.stepMoment(-1)}><SkipBackIcon/></Button>
  <span className="ds35-scrub-play">
   {!disabled&&!playing&&launchedControl!==control&&<span className="ds35-scrub-launch" aria-hidden="true"><span>Launch the match</span><svg viewBox="0 0 90 28" fill="none" focusable="false"><path d="M83 3C58 0 18 0 8 23M3 14l5 9 11-4"/></svg></span>}
   <Button variant="icon" aria-label={playLabel} title={playLabel} disabled={disabled} onClick={()=>{if(playing)control.pause();else{setLaunchedControl(control);control.play();}}}>{playing?<PauseIcon/>:<PlayIcon/>}</Button>
  </span>
  <div className="ds35-scrub-speed" role="group" aria-label="Replay speed">{([1,4] as const).map(value=><Button key={value} variant="quiet" aria-label={`${value}× speed`} aria-pressed={speed===value} disabled={disabled} onClick={()=>control.setSpeed(value)}>{value}×</Button>)}</div>
  <Button variant="icon" aria-label={following} title={following} disabled={disabled||!next} onClick={()=>control.stepMoment(1)}><SkipForwardIcon/></Button>
 </div>;
}
function visibleSegments(lane:ScrubLane,current:number){
 // An unpassed pause is represented by the same hollow open bar as the rest of the future.
 const segments=lane.segments.filter(segment=>segment.fromRank<=current);
 return segments.map((segment,index)=>({...segment,to:index===segments.length-1?100:segment.to}));
}
function LaneBars({geometry,selected,current,rowOf}:{geometry:ScrubGeometry;selected:string|null;current:number;rowOf:RowMap}){
 const settles=settleRanks(geometry);
 return <>{geometry.lanes.map(lane=>{
  const future=lane.startRank>current,segments=future?[{from:0,to:100,state:'open' as const,fromRank:lane.startRank}]:visibleSegments(lane,current);
  return <span key={lane.marketId} className="ds35-scrub-lane" data-market-id={lane.marketId} data-current={selected===lane.marketId||undefined} data-when={whenOf(lane.startRank,current)} data-state={laneStateAt(lane,current,settles.get(lane.marketId))} data-main={isMainLane(lane)||undefined} style={{left:`${lane.start}%`,width:`${lane.end-lane.start}%`,'--row':rowOf(lane.row),'--a':lane.start,'--b':lane.end} as CSSProperties}>
   {segments.map((segment,index)=><span key={index} className="ds35-scrub-segment" data-state={segment.state} style={{left:`${segment.from}%`,width:`${segment.to-segment.from}%`}}/>)}
   {lane.closed&&<span className="ds35-scrub-close"/>}
  </span>;
 })}</>;
}
function Reveal({control,children}:{control:MatchTimeControl;children:ReactNode}){
 const minute=useTimeSelector(control,s=>s.minute,0);
 return <div className="ds35-scrub-past" style={{'--scr-x':minutePosition(minute).toFixed(3)} as CSSProperties} aria-hidden="true"><div className="ds35-scrub-past-in">{children}</div></div>;
}
type CarriageProps=Common&{disabled:boolean;helpId:string;reasonId:string|null;onKeyDown:(event:KeyboardEvent<HTMLElement>)=>void};
function Carriage({control,geometry,names,disabled,helpId,reasonId,onKeyDown}:CarriageProps){
 const minute=useTimeSelector(control,s=>s.minute,0),sub=useTimeSelector(control,s=>s.sub,null);
 const text=useTimeSelector(control,s=>scrubValueText(s,stopAt(geometry.stops,positionRank(s)),stopAt(geometry.stops,positionRank({minute:s.minute,sub:'post'})),names),'');
 const s=control.getSnapshot(),pct=minutePosition(minute);
 return <div className="ds35-scrub-carriage" style={{'--scr-x':pct.toFixed(3)} as CSSProperties}>
  <span className="ds35-scrub-line" aria-hidden="true"/>
  <span className="ds35-scrub-label" aria-hidden="true" data-edge={pct<6?'start':pct>94?'end':undefined}>{clockText({minute,sub},s.period)}</span>
  <span className="ds35-scrub-thumb" role="slider" tabIndex={0} aria-label="Match minute" aria-valuemin={0} aria-valuemax={90} aria-valuenow={minute} aria-valuetext={text} aria-orientation="horizontal" aria-describedby={`${helpId}${reasonId?' '+reasonId:''}`} aria-disabled={disabled||undefined} onKeyDown={onKeyDown} ref={element=>{if(element){thumbRegistry.set(control,element);return ()=>{if(thumbRegistry.get(control)===element)thumbRegistry.delete(control);};}}}/>
 </div>;
}
function Marks({control,geometry,names,lanes,rowOf}:Common){
 useTimeSelector(control,s=>crossingKey(geometry.ranks,positionRank(s)),0);
 const cue=useTimeSelector(control,s=>newMarketCue({markets:control.markets,moments:control.getMoments(),at:s,selectedId:s.selectedMarketId}),null),snapshot=control.getSnapshot(),rank=positionRank(snapshot);
 return <div className="ds35-scrub-marks" aria-hidden="true">{geometry.marks.map(mark=>{
  const when=mark.kind==='var'?rangeWhen(mark.rank,mark.endRank!,rank):whenOf(mark.rank,rank),future=when==='future',style={left:`${mark.pos}%`,'--row':rowOf(mark.row??0),'--px':mark.pos} as CSSProperties;
  const stop=stopAt(geometry.stops,mark.rank),label=stop?stopLabel(stop,names,rank,lanes,modelPreviewTick(snapshot)):undefined;
  if(mark.kind==='goal'&&mark.moment.kind==='goal'){const goal=mark.moment;return <span key={mark.id} data-when={when} data-valid={goal.valid} className="ds35-scrub-goal" title={label}>
   <i className="ds35-scrub-gd" style={style}/><span className="ds35-scrub-gl" style={style}>{future?<b>Goal</b>:<b>{goal.valid?`${goal.score[0]}–${goal.score[1]}`:'Cancelled'}</b>}<small>{goal.at.minute}′</small></span>
  </span>;}
  if(mark.kind==='var')return <span key={mark.id} className="ds35-scrub-var" data-when={when} data-zero={mark.endPos===mark.pos||undefined} title={label} style={{...style,width:`${Math.max(0,Math.min(mark.endPos!,minutePosition(control.getSnapshot().minute))-mark.pos)}%`}}/>;
  if(mark.kind==='bolt')return <svg key={mark.id} className="ds35-scrub-bolt" data-when={when} data-pill={!future&&geometry.lanes.some(l=>l.startRank===mark.rank&&l.marketId===cue)||undefined} style={{...style,height:`calc(1.375rem + ${rowOf(mark.depth??0)+.5} * var(--scr-row))`}} viewBox="0 0 12 100" preserveAspectRatio="none" focusable="false"><polyline points="7,6 1,45 11,58 6,100"/></svg>;
  if(mark.kind==='settle'){const lane=lanes.find(l=>l.id===mark.marketId),winner=!future&&lane?.status==='resolved'?lane.winner:null,voided=!future&&lane?.status==='void',end=voided?'Void':winner?shortOutcome(winner.label,names):null;return <span key={mark.id} className="ds35-scrub-settle" data-when={when} data-outcome-role={winner?.role} data-void={voided||undefined} data-flip={mark.pos>88||undefined} title={label} style={style}>{voided?<XIcon/>:<CheckIcon/>}{end&&<b className="ds35-scrub-settle-l">{end}</b>}</span>;}
  return <span key={mark.id} className="ds35-scrub-entry" data-when={when} data-outcome-role={!future&&mark.moment.kind==='entry'?mark.moment.role:undefined} title={label} style={style}/>;
 })}</div>;
}
/** MODEL lane targets use the full target row around each thin drawn lane; future lanes stay ghosts without a target. */
function LaneHits({geometry,lanes,names,selected,current,disabled,rowOf,onSelect}:{geometry:ScrubGeometry;lanes:readonly MatchLane[];names:readonly string[];selected:string|null;current:number;disabled:boolean;rowOf:RowMap;onSelect:(id:string)=>void}){
 const settles=settleRanks(geometry);
 return <div className="ds35-scrub-hits">{geometry.lanes.map(lane=>{
  const state=laneStateAt(lane,current,settles.get(lane.marketId));if(state==='future')return null;
  const result=state==='settled'?laneResult(lanes.find(l=>l.id===lane.marketId),names):null,name=laneName(lane),main=isMainLane(lane),current_=selected===lane.marketId;
  const status=state==='settled'?(result?.full??'Settled'):state==='paused'?'Paused':state==='closed'?'Closed':'Open';
  return <button key={lane.marketId} type="button" className="ds35-lane-hit" data-market-id={lane.marketId} data-state={state} data-main={main||undefined} data-outcome-role={result?.role} data-void={result?.voided} data-flip={lane.start>55||undefined}
   aria-current={current_?'true':undefined} aria-label={`${name} · ${status}`} disabled={disabled} style={{left:`${lane.start}%`,width:`${lane.end-lane.start}%`,'--row':rowOf(lane.row)} as CSSProperties}
   onPointerDown={event=>event.stopPropagation()} onClick={()=>onSelect(lane.marketId)}>
   <span className="ds35-lane-bar" aria-hidden="true"/><span className="ds35-lane-tip" aria-hidden="true"><b>{name}</b> · {status}</span>
  </button>;
 })}</div>;
}
type HoverHandle={show:(x:number,text:string)=>void;hide:()=>void};
function Hover({ref}:{ref:Ref<HoverHandle>}){
 const [value,setValue]=useState<{x:number;text:string}|null>(null);
 useImperativeHandle(ref,()=>({show:(x,text)=>setValue({x,text}),hide:()=>setValue(null)}),[]);
 return <span className="ds35-scrub-hover" hidden={!value} style={{'--hx':value?.x??0} as CSSProperties}>{value?.text??''}</span>;
}
type Gesture={id:number;rect:{left:number;width:number};start:TimeAt;x:number;moved:boolean;shift:boolean;frame:number;last:TimeAt|null};
export const MatchScrubber=memo(function MatchScrubber({control,names,lanes=NO_LANES,disabledReason=null,onSelect}:MatchScrubberProps){
 const revision=useTimeSelector(control,()=>control.getEntries().revision,0),selected=useTimeSelector(control,s=>s.selectedMarketId,null),held=useTimeSelector(control,s=>s.held,false);
 const moments=useMemo(()=>control.getMoments(),[control,revision]),navigation=useMemo(()=>scrubGeometry(moments),[moments]);
 const crossing=useTimeSelector(control,s=>crossingKey(navigation.ranks,positionRank(s)),0);
 const tick=useTimeSelector(control,modelPreviewTick,0),geometry=useMemo(()=>scrubGeometry(moments,positionRank(control.getSnapshot()),tick),[moments,crossing,tick,control]),rowOf=useMemo(()=>laneRowMap(geometry.lanes),[geometry]);
 const snapshot=control.getSnapshot(),rank=positionRank(snapshot),reason=held?'Finishing your MODEL buy':disabledReason,disabled=reason!==null;
 const gesture=useRef<Gesture|null>(null),[gestureActive,setGestureActive]=useState(false);
 const collisionKey=JSON.stringify([geometry.key,geometry.marks.filter(m=>m.kind==='goal').map(m=>m.rank<=rank?stopLabel(stopAt(geometry.stops,m.rank)!,names,rank,[],tick):'Goal')]);
 // Defer changed label measurements until gesture end; pointer mapping owns one rect per gesture.
 const measuredKey=useRef(collisionKey);if(!gesture.current)measuredKey.current=collisionKey;
 const rail=useAxisCollisions(measuredKey.current,axisSelectors),track=useRef<HTMLDivElement>(null),hover=useRef<HoverHandle>(null),hoverRect=useRef<{left:number;width:number}|null>(null),hoverFrame=useRef(0),hoverPosition=useRef(0);
 const helpId=useId(),reasonId=useId(),blurListener=useRef<(()=>void)|null>(null);
 const end=(target:TimeAt|null)=>{
  const g=gesture.current;if(!g)return;gesture.current=null;setGestureActive(false);if(g.frame)cancelAnimationFrame(g.frame);
  if(blurListener.current)window.removeEventListener('blur',blurListener.current);blurListener.current=null;
  track.current?.removeAttribute('data-dragging');track.current?.removeAttribute('data-snapped');
  try{track.current?.releasePointerCapture?.(g.id);}catch{}
  seekTo(control,target??g.last??g.start,'commit');
 };
 const flushGesture=()=>{
  const g=gesture.current;if(!g)return;g.frame=0;const hit=pointerMinute(g.x,g.rect,geometry.snapMinutes,g.shift);if(!hit)return;
  track.current?.toggleAttribute('data-snapped',hit.snapped);const target=jumpPosition(hit.minute,geometry.events);
  const moved=g.moved;g.moved=false;
  // A moving pointer can stay snapped to one stop. Refresh its hold timer without publishing a new frame.
  if(moved||!g.last||positionRank(g.last)!==positionRank(target)){g.last=target;seekTo(control,target,'drag');}
 };
 useLayoutEffect(()=>{if(disabled)end(null);},[disabled]);
 useEffect(()=>()=>{end(null);if(hoverFrame.current)cancelAnimationFrame(hoverFrame.current);},[control]);
 useEffect(()=>{
  const element=rail.current;if(!element||typeof ResizeObserver==='undefined')return;
  const observer=new ResizeObserver(()=>{hoverRect.current=null;const g=gesture.current;if(g){const box=element.getBoundingClientRect();g.rect={left:box.left,width:box.width};}});
  observer.observe(element);return ()=>observer.disconnect();
 },[rail]);
 const down=(event:PointerEvent<HTMLDivElement>)=>{
  if(disabled||gesture.current||event.isPrimary===false||(event.pointerType==='mouse'&&event.button!==0))return;
  const box=rail.current?.getBoundingClientRect();if(!box||box.width<=0)return;event.preventDefault();hover.current?.hide();
  const s=control.getSnapshot();if(s.playing)control.pause();gesture.current={id:event.pointerId,rect:{left:box.left,width:box.width},start:{minute:s.minute,sub:s.sub},x:event.clientX,moved:false,shift:event.shiftKey,frame:0,last:null};setGestureActive(true);
  try{event.currentTarget.setPointerCapture?.(event.pointerId);}catch{}
  thumbRegistry.get(control)?.focus({preventScroll:true});event.currentTarget.setAttribute('data-dragging','');
  const blur=()=>end(null);blurListener.current=blur;window.addEventListener('blur',blur);flushGesture();
 };
 const move=(event:PointerEvent<HTMLDivElement>)=>{
  const g=gesture.current;if(g){if(event.pointerId!==g.id)return;g.moved ||= event.clientX!==g.x;g.x=event.clientX;g.shift=event.shiftKey;if(!g.frame)g.frame=requestAnimationFrame(flushGesture);return;}
  if(event.pointerType!=='mouse')return;hoverPosition.current=event.clientX;if(hoverFrame.current)return;
  hoverFrame.current=requestAnimationFrame(()=>{hoverFrame.current=0;if(gesture.current)return;const box=hoverRect.current??rail.current?.getBoundingClientRect();if(!box||box.width<=0)return;hoverRect.current={left:box.left,width:box.width};
   // Magnifier lens: ONE custom property per frame; CSS derives every lane/marker scale from it (no React state).
   if(track.current?.hasAttribute('data-lens'))rail.current?.style.setProperty('--lens-x',((hoverPosition.current-box.left)/box.width*100).toFixed(2));const hit=pointerMinute(hoverPosition.current,box,geometry.snapMinutes,false);if(!hit)return;
   const stop=hit.snapped?geometry.stops.find(s=>s.at.minute===hit.minute):null,s=control.getSnapshot();hover.current?.show(minutePosition(hit.minute),stop&&stop.rank<=positionRank(s)?stopLabel(stop,names,positionRank(s),lanes,modelPreviewTick(s)):clockText(jumpPosition(hit.minute,geometry.events),null));});
 };
 const up=(event:PointerEvent<HTMLDivElement>)=>{const g=gesture.current;if(!g||event.pointerId!==g.id)return;const hit=pointerMinute(event.clientX,g.rect,geometry.snapMinutes,event.shiftKey);end(hit?jumpPosition(hit.minute,geometry.events):null);};
 const cancel=(event:PointerEvent<HTMLDivElement>)=>{if(gesture.current?.id===event.pointerId)end(null);};
 const keyDown=(event:KeyboardEvent<HTMLElement>)=>{
  if(event.ctrlKey||event.metaKey||event.altKey)return;
  if(event.key==='Escape'&&gesture.current){event.preventDefault();end(gesture.current.start);return;}
  const s=control.getSnapshot(),target=keyTarget(event.key,event.shiftKey,s,geometry.events);if(!target)return;event.preventDefault();if(disabled)return;if(s.playing)control.pause();if(positionRank(target)!==positionRank(s))seekTo(control,target,'commit');
 };
 const common={control,geometry,names,lanes,rowOf};
 const bars=useMemo(()=><LaneBars geometry={geometry} selected={selected} current={rank} rowOf={rowOf}/>,[geometry,selected,collisionKey,crossingKey(geometry.ranks,rank),rowOf]);
 return <section className="ds35-scrub" aria-label="Match replay timeline" data-disabled={disabled||undefined} data-gesture={gestureActive||undefined}>
  <div className="ds35-scrub-body"><Controls {...common} disabled={disabled}/>
   <div ref={track} className="ds35-scrub-track" style={{'--scr-rows':geometry.rows} as CSSProperties} onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={cancel} onLostPointerCapture={cancel} onPointerEnter={event=>{if(!gesture.current){const box=rail.current?.getBoundingClientRect();hoverRect.current=box?{left:box.left,width:box.width}:null;
     if(box&&box.width>0&&event.pointerType==='mouse'&&typeof matchMedia==='function'&&!matchMedia('(prefers-reduced-motion: reduce)').matches){rail.current?.style.setProperty('--lens-r',(LENS_PX/box.width*100).toFixed(2));track.current?.setAttribute('data-lens','');}}}}
    onPointerLeave={()=>{if(hoverFrame.current)cancelAnimationFrame(hoverFrame.current);hoverFrame.current=0;hover.current?.hide();track.current?.removeAttribute('data-lens');rail.current?.style.removeProperty('--lens-x');}}>
    <div ref={rail} className="ds35-scrub-rail">
     <div className="ds35-scrub-base" aria-hidden="true"><span className="ds35-scrub-axis"/><span className="ds35-scrub-half"/>{bars}<span className="ds35-scrub-tk" data-edge="start">KO</span><span className="ds35-scrub-tk" style={{left:'50%'}}>HT</span><span className="ds35-scrub-tk" data-edge="end">FT</span></div>
     <Reveal control={control}><span className="ds35-scrub-axis"/>{bars}</Reveal>
     <Marks {...common}/><Carriage {...common} disabled={disabled} helpId={helpId} reasonId={reason?reasonId:null} onKeyDown={keyDown}/>
     {onSelect&&<LaneHits geometry={geometry} lanes={lanes} names={names} selected={selected} current={rank} disabled={disabled} rowOf={rowOf} onSelect={onSelect}/>}<Hover ref={hover}/>
    </div>
   </div>
  </div>
  {reason&&<p className="ds35-scrub-reason" id={reasonId}>{reason}</p>}
  <p className="ui-visually-hidden" id={helpId}>Arrow keys move one minute and step before and after each event. Page Up and Page Down move 15 minutes. Home and End go to kick-off and full-time.</p>
  <ol className="ui-visually-hidden" aria-label="Key moments">{geometry.stops.filter(stop=>stop.rank<=rank).map(stop=><li key={stop.rank}>{stopLabel(stop,names,rank,lanes,tick)}{stop.rank>rank?' (upcoming)':''}</li>)}</ol>
 </section>;
});
