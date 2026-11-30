/** Canonical MODEL cursor; engine stops remain the position identities. */
import {followTarget,positionRank,type MatchMoment,type MatchTimeControl,type TimeAt,type TimeEntries,type TimeSnapshot} from '../../src/markets/time-control';
import {momentStops,stepStop} from '../../src/markets/scrub-model';
import {outcomeRole} from '../../src/markets/market-model';
import {EVENT_DWELL,HOLD_COMMIT_MS,MS_PER_KEY} from './fp039-constants';
import type {EnginePort} from './fp039-engine-port';
import {FP039_MATCH,LEAD_NEUTRAL,MATCH_WINNER_OUTCOMES} from './fp039-match-script';
import type {TimelineState} from './fp039-timeline';

export type CommitCause='init'|'hold'|'release'|'seek'|'step'|'play'|'entry'|'reset';
export type CommitChange=Readonly<{prev:TimeAt;key:TimeAt;cause:CommitCause;version:number;tick:number}>;
/** Operator 2026-10-25: a sub-minute tick of the committed stop (lifecycle unchanged, prices and chart move). */
export type TickChange=Readonly<{key:TimeAt;tick:number;version:number}>;
export type TimeControlDeps=Readonly<{
 port:Pick<EnginePort,'current'>;markets:MatchTimeControl['markets'];kickoffUnix:bigint;evidence:MatchTimeControl['evidence'];
 onCommit:(change:CommitChange)=>string;onTick?:(change:TickChange)=>void;onReset:()=>void;initial?:TimeAt;
 raf?:(run:FrameRequestCallback)=>number;caf?:(id:number)=>void;now?:()=>number;
 setTimer?:(run:()=>void,ms:number)=>unknown;clearTimer?:(id:unknown)=>void;
 doc?:Pick<Document,'addEventListener'|'removeEventListener'|'visibilityState'>;
}>;
export type ModelTimeControl=MatchTimeControl&Readonly<{setWalletHold:(held:boolean)=>void;bump:(cause:'entry'|'reset')=>void;dispose:()=>void}>;

export function createMatchTimeControl(deps:TimeControlDeps):ModelTimeControl{
 const listeners=new Set<()=>void>(),raf=deps.raf??requestAnimationFrame,caf=deps.caf??cancelAnimationFrame;
 const setTimer=deps.setTimer??((run:()=>void,ms:number)=>setTimeout(run,ms));
 const clearTimer=deps.clearTimer??((id:unknown)=>clearTimeout(id as ReturnType<typeof setTimeout>));
 const doc=deps.doc??(typeof document==='undefined'?undefined:document);
 let disposed=false,frame=canonical(deps.initial??deps.port.current().stops[0]),committed=frame;
 let dragging=false,playing=false,follow=true,appHold=false,walletHold=false,speed:1|4=1,tick=0;
 let selectedMarketId=followTarget({markets:deps.markets,from:frame,to:frame,selectedId:null,follow});
 let projectionSeq='100',committedRevision=deps.port.current().revision,animation:number|null=null,rest:unknown|null=null;
 let playAcc=0,playLast=0,lastTimestamp=0,cachedState:TimelineState|null=null;
 let entries:TimeEntries,moments:readonly MatchMoment[],snapshot:TimeSnapshot,lastEmittedRevision:number|null=null;
 const held=()=>appHold||walletHold;
 function canonical(at:TimeAt):TimeAt{const state=deps.port.current();return state.stops[state.stopAt(at.minute,at.sub??undefined)];}
 function refreshViews():void{
  const state=deps.port.current();if(cachedState===state)return;cachedState=state;
  entries=Object.freeze({revision:state.revision,entries:Object.freeze(state.entries.map(entry=>Object.freeze({id:entry.id,marketId:state.markets.find(m=>m.key===entry.market)!.marketId,outcome:entry.outcome,at:state.stops[entry.stop],tick:entry.tick,grossMicro:entry.grossMicro,sharesQ64:entry.fill.shares,curvePriceQ64:entry.fill.preP})))});
  moments=Object.freeze(state.moments.map((moment):MatchMoment=>{
   const common={id:moment.id,at:moment.at};
   if(moment.kind==='kickoff'||moment.kind==='half_time'||moment.kind==='full_time')return Object.freeze({...common,kind:moment.kind});
   if(moment.kind==='goal')return Object.freeze({...common,kind:'goal',side:moment.side,score:moment.score,valid:moment.valid,review:moment.review});
   if(moment.kind==='var')return Object.freeze({...common,kind:'var',until:moment.until,goalId:moment.goalId});
   if(!('market' in moment))throw Error('MODEL market moment binding');
   const plan=state.markets.find(m=>m.key===moment.market)!,market=deps.markets.find(m=>m.marketId===plan.marketId)!;
   if(moment.kind==='birth')return Object.freeze({...common,kind:'birth',marketId:market.marketId,family:market.kind,period:market.period,followRank:market.followRank,question:market.question});
   if(moment.kind==='pause')return Object.freeze({...common,kind:'pause',marketId:market.marketId,reason:moment.reason});
   if(moment.kind==='entry'){
    const entry=state.entries.find(e=>e.id===moment.entryId)!,labels=plan.product==='match_winner'?[...MATCH_WINNER_OUTCOMES]:plan.product==='take_lead'?[...FP039_MATCH.teams,LEAD_NEUTRAL]:market.kind==='equalizer'?['Yes','No']:[...FP039_MATCH.teams,'No goal'];
    const outcomes=labels.map((label,index)=>({index,label}));
    return Object.freeze({...common,kind:'entry',marketId:market.marketId,entryId:entry.id,outcomeIndex:entry.outcome,outcomeLabel:labels[entry.outcome]!,role:outcomeRole(entry.outcome,outcomes),tick:entry.tick});
   }
   return Object.freeze({...common,kind:moment.kind,marketId:market.marketId});
  }));
 }
 function emit():void{
  refreshViews();const state=deps.port.current(),facts=state.match(state.stopAt(frame.minute,frame.sub??undefined));
  const next:TimeSnapshot={minute:frame.minute,sub:frame.sub,committed,period:facts.period,score:facts.score,varActive:facts.varActive,dragging,playing,follow,held:held(),speed,selectedMarketId,projectionSeq,tick};
  // A buy/reset can change entries without changing the lifecycle projection or any TimeSnapshot field.
  if(snapshot&&lastEmittedRevision===entries.revision&&Object.keys(next).every(key=>next[key as keyof TimeSnapshot]===snapshot[key as keyof TimeSnapshot]))return;
  lastEmittedRevision=entries.revision;snapshot=Object.freeze(next);for(const listener of [...listeners])listener();
 }
 /** Play dwell of a stop. Operator 2026-10-25: no wait at kick-off — the 0′ stops advance on the first frames after
  * Play, so the match starts moving at once; other event stops keep EVENT_DWELL. */
 function dwell(at:TimeAt|undefined):number{return !at||at.minute===0?0:MS_PER_KEY[speed]*(at.sub===null?1:EVENT_DWELL);}
 function clearRest():void{if(rest!==null){clearTimer(rest);rest=null;}}
 function pauseInternal():void{playing=false;playAcc=0;if(animation!==null){caf(animation);animation=null;}}
 function commit(key:TimeAt,cause:CommitCause):void{
  const version=deps.port.current().revision;
  // A new stop, a seek or a step starts at the stop itself (tick 0); a buy or reset keeps the sub-minute tick on screen.
  const resetTick=(key!==committed||(cause!=='entry'&&cause!=='reset'))&&tick!==0;if(resetTick)tick=0;
  if(key===committed&&version===committedRevision&&!resetTick){emit();return;}
  const prev=committed;
  selectedMarketId=followTarget({markets:deps.markets,from:prev,to:key,selectedId:selectedMarketId,follow});
  committed=key;committedRevision=version;refreshViews();
  projectionSeq=deps.onCommit({prev,key,cause,version,tick});emit();
 }
 /** Sub-minute steps of a stop during Play: 8 ticks at 1×, every fourth tick at 4×, so values move about every 125 ms. */
 function steps(at:TimeAt):number{const state=deps.port.current(),n=state.ticks(state.stopAt(at.minute,at.sub??undefined));return n>1&&dwell(at)>0?n/(speed===4?4:1):1;}
 const need=(at:TimeAt)=>dwell(at)/steps(at);
 function frameTick(timestamp:number):void{
  // Operator 2026-10-25: a buy never pauses the replay; holds freeze user controls only (seek, step, select, reset).
  animation=null;if(disposed||!playing)return;
  lastTimestamp=timestamp;playAcc+=Math.min(250,Math.max(0,timestamp-playLast));playLast=timestamp;
  const wait=need(committed);
  if(playAcc>=wait){
   const state=deps.port.current(),index=state.stopAt(committed.minute,committed.sub??undefined),n=state.ticks(index),stride=n/steps(committed);
   if(tick+stride<n){
    // Discard a backlog; at most one step per frame. A tick changes prices and chart only, never the lifecycle.
    playAcc=Math.min(playAcc-wait,Math.max(0,wait-1));tick+=stride;deps.onTick?.({key:committed,tick,version:state.revision});emit();
   }else{
    const next=state.stops[index+1];
    playAcc=Math.min(playAcc-wait,Math.max(0,(next?need(next):0)-1));
    if(next){frame=next;if(index+1===state.stops.length-1)playing=false;commit(next,'play');}else{playing=false;emit();}
   }
  }
  if(playing)animation=raf(frameTick);
 }
 function setHeld(owner:'app'|'wallet',value:boolean):void{
  if(disposed||typeof value!=='boolean')return;
  if(owner==='app')appHold=value;else walletHold=value;
  if(held()){clearRest();dragging=false;frame=committed;}emit();
 }
 function onVisibility():void{if(doc?.visibilityState==='hidden'){pauseInternal();emit();}}
 refreshViews();projectionSeq=deps.onCommit({prev:committed,key:committed,cause:'init',version:committedRevision,tick:0});emit();
 doc?.addEventListener('visibilitychange',onVisibility);
 return Object.freeze({
  playbackStepMs:MS_PER_KEY,markets:deps.markets,kickoffUnix:deps.kickoffUnix,evidence:deps.evidence,
  subscribe:(listener:()=>void)=>{if(!disposed)listeners.add(listener);return ()=>listeners.delete(listener);},
  getSnapshot:()=>snapshot,getMoments:()=>{refreshViews();return moments;},getEntries:()=>{refreshViews();return entries;},
  seek:(minute,options)=>{
   if(disposed||held()||!Number.isFinite(minute)||!options||(options.phase!=='drag'&&options.phase!=='commit'))return;
   if(options.sub!==undefined&&options.sub!=='pre'&&options.sub!=='post')return;
   clearRest();pauseInternal();const state=deps.port.current(),m=Math.round(Math.max(0,Math.min(90,minute)));
   frame=state.stops[state.stopAt(m,options.sub)];
   if(options.phase==='drag'){dragging=true;emit();rest=setTimer(()=>{rest=null;if(!disposed&&!held())commit(frame,'hold');},HOLD_COMMIT_MS);}
   else{const wasDragging=dragging;dragging=false;commit(frame,wasDragging?'release':'seek');}
  },
  stepMoment:direction=>{if(disposed||held()||(direction!==1&&direction!==-1))return;clearRest();pauseInternal();dragging=false;frame=committed;const next=stepStop(momentStops(moments),committed,direction);if(next){frame=canonical(next.at);commit(frame,'step');}else emit();},
  play:()=>{if(disposed||held()||playing)return;clearRest();dragging=false;frame=committed;const state=deps.port.current();playing=true;playAcc=0;playLast=(deps.now??(()=>lastTimestamp))();if(committed===state.stops[state.stops.length-1]){frame=state.stops[0];commit(frame,'play');}else emit();animation=raf(frameTick);},
  pause:()=>{if(disposed)return;pauseInternal();emit();},
  setSpeed:value=>{if(disposed||(value!==1&&value!==4)||value===speed)return;speed=value;playAcc=0;playLast=(deps.now??(()=>lastTimestamp))();emit();},
  setFollow:value=>{if(disposed||typeof value!=='boolean'||value===follow)return;follow=value;emit();},
  selectMarket:id=>{if(disposed||held())return false;const market=deps.markets.find(m=>m.marketId===id);if(!market||positionRank(market.birth)>positionRank(committed))return false;if(id!==selectedMarketId){selectedMarketId=id;emit();}return true;},
  resetEntries:()=>{if(disposed||held()||deps.port.current().entries.length===0)return;clearRest();pauseInternal();dragging=false;frame=committed;deps.onReset();commit(committed,'reset');},
  setHold:value=>setHeld('app',value),setWalletHold:value=>setHeld('wallet',value),
  bump:cause=>{if(disposed)return;commit(committed,cause);},
  dispose:()=>{if(disposed)return;clearRest();pauseInternal();doc?.removeEventListener('visibilitychange',onVisibility);listeners.clear();disposed=true;}
 });
}
