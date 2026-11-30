import {useEffect,useId,useLayoutEffect,useRef,useState,type CSSProperties,type KeyboardEvent,type ReactNode} from 'react';
import {createPortal} from 'react-dom';
import type {MarketsProjection} from '@flashpoint/client';
import type {MatchStrike} from '../markets/match-timeline';
import {minuteLabel} from '../display/format';
import {ScoreChangeModelPreview} from './live-hub';
import {Button} from '../components/ui/button';

type Match=NonNullable<MarketsProjection['match']>;
/** DS3.4 Timeline strike order (prototype Main.dc.html replayGoal): score change, +300 ms strike, sequence ends ≈3.4 s. */
export const REPLAY_GOAL_TIMING=Object.freeze({strikeMs:300,scoreMs:1400,totalMs:3400});
export type ReplayGoalState=Readonly<{trigger:ReactNode;strike:MatchStrike|null;running:boolean}>;
export type ReplayGoalPreviewProps=Readonly<{
 /** The verified match already bound to the scoreboard/timeline (same object MatchScoreboard/MatchTimeline receive); absent → disabled trigger. */
 match:Match|undefined;
 /** Composition slot: place `trigger` in the timeline header and pass `strike` to MatchTimeline and MatchMarkets. */
 children:(state:ReplayGoalState)=>ReactNode;
}>;
type Replay=Readonly<{goalIndex:number;side:0|1;previous:number;next:number;minute:string}>;

/** The last valid confirmed goal, and its digits only when the timeline is consistent with the shown score. */
export function replayableGoal(match:Match|undefined):Replay|null {
 if(!match||match.score.length!==2)return null;
 const confirmed=match.timeline.filter(goal=>goal.confirmed);
 const index=confirmed.reduce((found,goal,at)=>goal.valid&&(goal.side===1||goal.side===2)?at:found,-1);
 const goal=confirmed[index];if(!goal)return null;
 const side=(goal.side-1) as 0|1,next=confirmed.slice(0,index+1).filter(item=>item.valid&&item.side===goal.side).length;
 if(next!==match.score[side]||!Number.isInteger(next)||next<1||next>0xffffffff)return null;
 return {goalIndex:index,side,previous:next-1,next,minute:minuteLabel(goal.clock_ms,goal.period===2?2:1)};
}
const reducedMotion=()=>typeof matchMedia!=='function'||matchMedia('(prefers-reduced-motion: reduce)').matches;

/** MODEL preview of one goal (DS3.4 Timeline strike). Decorative only: it never changes the projection, the score text,
 * aria-live or any market; reduced motion keeps the final state; focus stays on (and returns to) the trigger. */
export function ReplayGoalPreview({match,children}:ReplayGoalPreviewProps){
 const replay=replayableGoal(match);
 const scope=useRef<HTMLDivElement>(null),trigger=useRef<HTMLButtonElement>(null),timers=useRef<ReturnType<typeof setTimeout>[]>([]);
 const statusId=useId();
 const [run,setRun]=useState<{key:string;replay:Replay}|null>(null),[strike,setStrike]=useState<MatchStrike|null>(null),[score,setScore]=useState(false),[status,setStatus]=useState('');
 const [overlay,setOverlay]=useState<{host:HTMLElement;style:CSSProperties}|null>(null);
 function clear(){for(const timer of timers.current)clearTimeout(timer);timers.current=[];}
 function stop(restoreFocus:boolean){
  clear();setRun(null);setStrike(null);setScore(false);setOverlay(null);
  if(restoreFocus||!document.activeElement||document.activeElement===document.body)trigger.current?.focus();
 }
 useEffect(()=>clear,[]);
 function start(){
  if(!replay||run)return;
  if(reducedMotion()){setStatus(`Model preview: the ${replay.minute} goal is shown in its final state. The real score is unchanged.`);return;}
  const key=JSON.stringify(['replay-goal',replay.goalIndex,replay.minute,Date.now()]);
  setRun({key,replay});setScore(true);setStatus(`Model preview: replaying the ${replay.minute} goal. The real score is unchanged.`);
  timers.current.push(setTimeout(()=>setStrike({key,goalIndex:replay.goalIndex}),REPLAY_GOAL_TIMING.strikeMs));
  timers.current.push(setTimeout(()=>{setScore(false);setOverlay(null);},REPLAY_GOAL_TIMING.scoreMs));
  timers.current.push(setTimeout(()=>{stop(false);setStatus('Model preview finished.');},REPLAY_GOAL_TIMING.totalMs));
 }
 // Place the MODEL digit exactly over the scoring side's digit; the real digit is only hidden visually meanwhile.
 useLayoutEffect(()=>{
  if(!score||!run){setOverlay(null);return;}
  const value=scope.current?.querySelector<HTMLElement>('.ds3-score-value'),host=value?.closest<HTMLElement>('.ds3-score-stage');
  const digit=value?.children[run.replay.side===0?0:2] as HTMLElement|undefined;
  if(!value||!host||!digit){setOverlay(null);return;}
  const box=digit.getBoundingClientRect(),origin=host.getBoundingClientRect();
  setOverlay({host,style:{'--replay-left':`${box.left-origin.left}px`,'--replay-top':`${box.top-origin.top}px`,'--replay-width':`${box.width}px`,'--replay-height':`${box.height}px`,'--replay-digit-size':getComputedStyle(value).fontSize} as CSSProperties});
 },[score,run]);
 function escape(event:KeyboardEvent){if(event.key==='Escape'&&run){event.preventDefault();event.stopPropagation();stop(true);setStatus('Model preview stopped.');}}
 const button=<>
  <Button ref={trigger} variant="quiet" className="replay-goal-trigger" disabled={!replay} aria-label="Model preview: replay goal" aria-describedby={statusId} title={replay?undefined:'No confirmed goal to replay'} onClick={start} onKeyDown={escape}>
   <span className="replay-goal-model">Model preview</span><span>Replay<span className="replay-goal-m-hide"> goal</span></span>
  </Button>
  <span id={statusId} className="ui-visually-hidden" role="status">{status}</span>
 </>;
 return <div ref={scope} className="replay-goal" data-replay-goal={run?(strike?'strike':'score'):undefined} data-replay-side={run&&overlay?run.replay.side:undefined} onKeyDown={escape}>
  {children({trigger:button,strike,running:run!==null})}
  {overlay&&run&&createPortal(<div className="replay-goal-score" style={overlay.style} aria-hidden="true"><ScoreChangeModelPreview previous={run.replay.previous} next={run.replay.next} side={0} evidence="model"/></div>,overlay.host)}
 </div>;
}
