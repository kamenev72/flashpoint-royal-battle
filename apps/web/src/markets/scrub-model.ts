import type {MatchMoment, MatchPeriod, MatchTimeControl, ScriptMarket, TimeAt, TimeSnapshot, TimeSub} from './time-control';
import {MODEL_TICKS_PER_MINUTE,NEW_MARKET_WINDOW_MINUTES, positionRank,scriptMarketWindowAt} from './time-control';
import {minutePosition, type MatchLane} from './match-timeline';
export const SCRUB_END=90, SCRUB_PAGE=15, SCRUB_SNAP_PX=10;
export {positionRank} from './time-control';
const clamp=(n:number)=>Math.max(0,Math.min(SCRUB_END,Math.round(n)));
export function eventMinutes(moments:readonly MatchMoment[]):ReadonlySet<number>{
 const set=new Set<number>();for(const m of moments){if(m.at.sub!==null)set.add(m.at.minute);if(m.kind==='var'&&m.until.sub!==null)set.add(m.until.minute);}return set;
}
export function normalizePosition(minute:number,sub:TimeSub,events:ReadonlySet<number>):TimeAt|null {if(!Number.isFinite(minute))return null;const m=clamp(minute);return {minute:m,sub:events.has(m)?sub==='pre'?'pre':'post':null};}
export const domainStart=(events:ReadonlySet<number>):TimeAt=>({minute:0,sub:events.has(0)?'pre':null});
export const domainEnd=(events:ReadonlySet<number>):TimeAt=>({minute:90,sub:events.has(90)?'post':null});
export function stepPosition(at:TimeAt,direction:1|-1,events:ReadonlySet<number>):TimeAt {
 if(direction===1){if(events.has(at.minute)&&at.sub==='pre')return {minute:at.minute,sub:'post'};if(at.minute===90)return at;const minute=at.minute+1;return {minute,sub:events.has(minute)?'pre':null};}
 if(events.has(at.minute)&&at.sub==='post')return {minute:at.minute,sub:'pre'};if(at.minute===0)return at;const minute=at.minute-1;return {minute,sub:events.has(minute)?'post':null};
}
export function jumpPosition(minute:number,events:ReadonlySet<number>):TimeAt {return normalizePosition(minute,null,events)??domainStart(events);}
export function keyTarget(key:string,shift:boolean,at:TimeAt,events:ReadonlySet<number>):TimeAt|null {
 if(key==='ArrowRight'||key==='ArrowUp')return shift?jumpPosition(at.minute+SCRUB_PAGE,events):stepPosition(at,1,events);
 if(key==='ArrowLeft'||key==='ArrowDown')return shift?jumpPosition(at.minute-SCRUB_PAGE,events):stepPosition(at,-1,events);
 if(key==='PageUp')return jumpPosition(at.minute+SCRUB_PAGE,events);if(key==='PageDown')return jumpPosition(at.minute-SCRUB_PAGE,events);
 if(key==='Home')return domainStart(events);if(key==='End')return domainEnd(events);return null;
}
export function pointerMinute(clientX:number,rect:Readonly<{left:number;width:number}>,snapMinutes:readonly number[],bypass:boolean):Readonly<{minute:number;snapped:boolean}>|null {
 if(!Number.isFinite(clientX)||!Number.isFinite(rect.left)||!Number.isFinite(rect.width)||rect.width<=0)return null;
 const x=Math.max(0,Math.min(rect.width,clientX-rect.left)),raw=Math.round(x/rect.width*90);let best=raw,dist=Infinity;
 for(const minute of snapMinutes){if(!Number.isFinite(minute)||minute<0||minute>90)continue;const d=Math.abs(minute/90*rect.width-x);if(d<dist||(d===dist&&minute<best)){best=minute;dist=d;}}
 const snapped=!bypass&&dist<=SCRUB_SNAP_PX;return {minute:snapped?best:raw,snapped};
}
export type ScrubStop=Readonly<{at:TimeAt;rank:number;moments:readonly MatchMoment[]}>;
export function momentStops(moments:readonly MatchMoment[]):readonly ScrubStop[]{
 const groups=new Map<number,{at:TimeAt;rank:number;moments:MatchMoment[]}>();
 const add=(at:TimeAt,m:MatchMoment)=>{const rank=positionRank(at),group=groups.get(rank);if(group)group.moments.push(m);else groups.set(rank,{at,rank,moments:[m]});};
 for(const m of moments){add(m.at,m);if(m.kind==='var'&&positionRank(m.until)!==positionRank(m.at))add(m.until,m);}
 return [...groups.values()].sort((a,b)=>a.rank-b.rank);
}
function lowerBound(ranks:readonly number[],rank:number){let lo=0,hi=ranks.length;while(lo<hi){const m=(lo+hi)>>>1;if(ranks[m]!<rank)lo=m+1;else hi=m;}return lo;}
export function stepStop(stops:readonly ScrubStop[],at:TimeAt,direction:1|-1):ScrubStop|null {const rank=positionRank(at),i=lowerBound(stops.map(s=>s.rank),rank);return stops[direction===-1?i-1:stops[i]?.rank===rank?i+1:i]??null;}
export function stopAt(stops:readonly ScrubStop[],rank:number):ScrubStop|null {const i=lowerBound(stops.map(s=>s.rank),rank);return stops[i]?.rank===rank?stops[i]!:null;}
export function crossingKey(ranks:readonly number[],rank:number):number {const i=lowerBound(ranks,rank);return i*2+(ranks[i]===rank?1:0);}
export type LaneSegment=Readonly<{from:number;to:number;state:'open'|'paused';fromRank:number}>;
export type ScrubLane=Readonly<{marketId:string;row:number;start:number;end:number;startRank:number;endRank:number;segments:readonly LaneSegment[];family:'next_goal'|'equalizer'|'match_winner';question:string;birthId:string;closed?:boolean}>;
export type ScrubMark=Readonly<{id:string;kind:'goal'|'var'|'bolt'|'settle'|'entry';pos:number;rank:number;row:number|null;endPos?:number;endRank?:number;depth?:number;marketId?:string;count?:number;moment:MatchMoment}>;
export type ScrubGeometry=Readonly<{key:string;rows:number;lanes:readonly ScrubLane[];marks:readonly ScrubMark[];stops:readonly ScrubStop[];ranks:readonly number[];snapMinutes:readonly number[];events:ReadonlySet<number>;dropped:number}>;
function validAt(at:TimeAt):boolean{return !!at&&Number.isInteger(at.minute)&&at.minute>=0&&at.minute<=90&&(at.sub===null||at.sub==='pre'||at.sub==='post');}
export function scrubGeometry(moments:readonly MatchMoment[],current=Number.POSITIVE_INFINITY,currentTick=0):ScrubGeometry {
 const ids=new Set<string>(),births=new Map<string,Extract<MatchMoment,{kind:'birth'}>>(),valid:MatchMoment[]=[];let dropped=0;
 for(const m of moments){
  if(!m||typeof m.id!=='string'||ids.has(m.id)||!validAt(m.at)){dropped++;continue;}
  if(m.kind==='goal'&&(![1,2].includes(m.side)||!Array.isArray(m.score)||m.score.length!==2||!m.score.every(v=>Number.isInteger(v)&&v>=0))){dropped++;continue;}
  if(m.kind==='var'&&(!validAt(m.until)||positionRank(m.until)<positionRank(m.at))){dropped++;continue;}
  if(m.kind==='entry'&&m.tick!==undefined&&(!Number.isSafeInteger(m.tick)||m.tick<0||m.tick>=MODEL_TICKS_PER_MINUTE)){dropped++;continue;}
  if(m.kind==='birth'){if(births.has(m.marketId)||!['equalizer','next_goal','match_winner'].includes(m.family)||![1,2].includes(m.period)||![0,1].includes(m.followRank)){dropped++;continue;}births.set(m.marketId,m);}
  if(!['kickoff','half_time','full_time','goal','var','birth','pause','resume','settle','entry'].includes(m.kind)){dropped++;continue;}
  ids.add(m.id);valid.push(m);
 }
 const kept=valid.filter(m=>{if(m.kind!=='pause'&&m.kind!=='resume'&&m.kind!=='settle'&&m.kind!=='entry')return true;const b=births.get(m.marketId);if(!b||positionRank(m.at)<positionRank(b.at)){dropped++;return false;}return true;}).sort((a,b)=>positionRank(a.at)-positionRank(b.at));
 const events=eventMinutes(kept),lanes:ScrubLane[]=[],ends:number[]=[];
 const ordered=[...births.values()].sort((a,b)=>positionRank(a.at)-positionRank(b.at)||a.followRank-b.followRank||a.id.localeCompare(b.id));
 for(const b of ordered){
  const startRank=positionRank(b.at);if(startRank>current)continue;
  const related=kept.filter(m=>'marketId'in m&&m.marketId===b.marketId),at=current===Number.POSITIVE_INFINITY?{minute:90,sub:'post' as const}:{minute:Math.floor(current/3),sub:current%3===0?'pre' as const:current%3===2?'post' as const:null};
  const window=scriptMarketWindowAt({marketId:b.marketId,birth:b.at,period:b.period},related,at)!,endAt=window.closedAt??{minute:window.toMinute,sub:'post' as const},endRank=positionRank(endAt),start=minutePosition(b.at.minute),end=minutePosition(endAt.minute);
  let row=ends.findIndex(last=>last<startRank);if(row<0)row=ends.length;ends[row]=endRank;
  const segments:LaneSegment[]=[];let prev=b.at,state:'open'|'paused'='open';
  const pct=(at:TimeAt)=>(minutePosition(at.minute)-start)/((end-start)||1)*100;
  for(const m of related){if(positionRank(m.at)>current)continue;if((m.kind!=='pause'&&m.kind!=='resume')||positionRank(m.at)<startRank||positionRank(m.at)>=endRank)continue;const next=m.kind==='pause'?'paused':'open';if(next===state)continue;segments.push({from:pct(prev),to:pct(m.at),state,fromRank:positionRank(prev)});state=next;prev=m.at;}
  segments.push({from:pct(prev),to:100,state,fromRank:positionRank(prev)});
  lanes.push({marketId:b.marketId,row,start,end,startRank,endRank,segments,family:b.family,question:b.question,birthId:b.id,closed:window.closedAt!==null});
 }
 const marks:ScrubMark[]=[],birthGroups=new Map<number,MatchMoment[]>(),entries=new Map<string,ScrubMark>();
 for(const m of kept){const rank=positionRank(m.at);if(rank>current||m.kind==='entry'&&rank===current&&(m.tick??0)>currentTick)continue;const pos=minutePosition(m.at.minute),lane='marketId'in m?lanes.find(l=>l.marketId===m.marketId):undefined;
  if(m.kind==='goal')marks.push({id:m.id,kind:'goal',pos,rank,row:null,moment:m});
  if(m.kind==='var')marks.push({id:m.id,kind:'var',pos,rank,row:null,endPos:minutePosition(m.until.minute),endRank:positionRank(m.until),moment:m});
  if(m.kind==='birth'){const group=birthGroups.get(rank)??[];group.push(m);birthGroups.set(rank,group);}
  if(m.kind==='settle'&&lane)marks.push({id:m.id,kind:'settle',pos,rank,row:lane.row,marketId:lane.marketId,moment:m});
  if(m.kind==='entry'&&lane){const key=`${m.marketId}|${rank}`,old=entries.get(key);entries.set(key,old?{...old,count:(old.count??1)+1}:{id:m.id,kind:'entry',pos,rank,row:lane.row,marketId:lane.marketId,count:1,moment:m});}
 }
 for(const [rank,group] of birthGroups){const m=group[0]!;marks.push({id:m.id,kind:'bolt',pos:minutePosition(m.at.minute),rank,row:null,depth:Math.max(...group.map(b=>lanes.find(l=>l.birthId===b.id)!.row)),moment:m});}
 marks.push(...entries.values());const stops=momentStops(kept),ranks=stops.map(s=>s.rank);
 return {key:JSON.stringify([ranks,lanes.map(l=>[l.marketId,l.row,l.startRank,l.endRank])]),rows:Math.max(1,ends.length),lanes,marks,stops,ranks,snapMinutes:[...new Set(stops.map(s=>s.at.minute))],events,dropped};
}
export const whenOf=(rank:number,current:number):'past'|'now'|'future'=>rank<current?'past':rank===current?'now':'future';
export const rangeWhen=(from:number,until:number,current:number):'past'|'now'|'future'=>current<from?'future':current<until?'now':'past';
export function clockText(at:TimeAt,period:MatchPeriod|null):string {return at.minute===0?'KO':period==='half_time'?'HT':period==='full_time'?'FT':`${at.minute}′`;}
function phrase(m:MatchMoment,rank:number,current:number,names:readonly string[],lanes:readonly MatchLane[],stopRank:number,currentTick=0):string {
 const future=rank>current||m.kind==='entry'&&rank===current&&(m.tick??0)>currentTick;
 switch(m.kind){
  case 'goal':return future?'Goal':`Goal ${names[m.side-1]??`Team ${m.side}`} · ${m.valid?`${m.score[0]}–${m.score[1]}`:'cancelled'}`;
  case 'birth':return future?'New market':`New market · ${m.question}`;
  case 'var':return stopRank===positionRank(m.until)?'VAR decision':'VAR review';
  case 'kickoff':return 'Kick-off';case 'half_time':return 'Half-time';case 'full_time':return 'Full-time';
  case 'pause':return future?'Market paused':`Market paused · ${m.reason==='answer_known'?'answer known':m.reason==='var_review'?'VAR':'half-time'}`;
  case 'resume':return 'Market reopened';
  case 'entry':return future?'Your entry':`Your entry · ${m.outcomeLabel}`;
  case 'settle':{if(future)return 'Settled';const lane=lanes.find(l=>l.id===m.marketId);return lane?.status==='void'?'Void · refund':lane?.status==='resolved'&&lane.winner?`Settled · ${lane.winner.label} won`:'Settled';}
 }
}
export function stopLabel(stop:ScrubStop,names:readonly string[],current:number,lanes:readonly MatchLane[]=[],currentTick=0):string {
 const births=stop.moments.filter(m=>m.kind==='birth'),parts:string[]=[];
 for(const m of stop.moments){if(m.kind==='birth'&&births.length>1){if(m===births[0])parts.push(stop.rank>current?'New market':`${births.length} new markets`);}else parts.push(phrase(m,stop.rank,current,names,lanes,stop.rank,currentTick));}
 return `${clockText(stop.at,stop.at.minute===45?'half_time':stop.at.minute===90?'full_time':null)}${stop.at.sub==='pre'?' (before)':''} · ${parts.join(', ')}`;
}
export function scrubValueText(s:Pick<TimeSnapshot,'minute'|'sub'|'period'|'score'|'varActive'>,here:ScrubStop|null,after:ScrubStop|null,names:readonly string[]):string {
 const clock=s.period==='pre_match'?'Before kick-off':s.period==='half_time'?'Half-time':s.period==='full_time'?'Full-time':`${s.minute}′, ${s.period==='first_half'?'1st':'2nd'} half`;
 const noun=after?.moments.some(m=>m.kind==='goal')?'the goal':after?.moments.some(m=>m.kind==='half_time')?'half-time':after?.moments.some(m=>m.kind==='full_time')?'full-time':after?.moments.some(m=>m.kind==='kickoff')?'kick-off':after?.moments.some(m=>m.kind==='var')?'the VAR review':'the new markets';
 let text=`${clock}${s.sub==='pre'&&after&&s.period!=='pre_match'?', before '+noun:''}, ${names[0]||'Team 1'} ${s.score[0]}–${s.score[1]} ${names[1]||'Team 2'}${s.varActive?', VAR review in progress':''}`;
 if(here){const parts=here.moments.filter(m=>m.kind==='goal'||m.kind==='birth'||m.kind==='settle').map(m=>phrase(m,here.rank,positionRank(s),names,[],here.rank).replace(/^Goal /,'goal '));const births=here.moments.filter(m=>m.kind==='birth').length;if(births>1){const goals=parts.filter(p=>!p.startsWith('New market'));parts.splice(0,parts.length,...goals,`${births} new markets`);}if(parts.length)text+=`, ${parts.slice(0,2).join(', ')}${parts.length>2?`, and ${parts.length-2} more`:''}`;}
 return text;
}
export function seekTo(control:MatchTimeControl,at:TimeAt,phase:'drag'|'commit'):void {control.seek(at.minute,at.sub===null?{phase}:{phase,sub:at.sub});}
type CueMarket=Pick<ScriptMarket,'marketId'|'kind'|'period'|'birth'|'end'|'followRank'|'question'>;
/** Whole-match main market: born at kick-off and running to full-time (or the match-winner template); never keyed by id. */
export function isMainMarket(m:Pick<ScriptMarket,'kind'|'birth'|'end'>):boolean {return (m.kind as string)==='match_winner'||(m.birth?.minute===0&&m.end?.minute===90);}
/** Short human name used by chips and the NEW cue; unknown families fall back to the verified question. */
export function marketShortLabel(m:Pick<ScriptMarket,'kind'|'period'|'question'|'birth'|'end'>):string {
 if(isMainMarket(m))return 'Who wins? · Full match';
 if(m.kind==='next_goal')return `${m.birth?.minute===0?'Who scores first?':'Who scores next?'} ${m.period}H`;
 if(m.kind==='equalizer'){const team=/Will\s+(.+?)\s+equaliz/i.exec(m.question)?.[1];return `${team?`${team} equalize?`:'Equalizer?'} ${m.period}H`;}
 return m.question;
}
/** Main market first, then open/paused newest first, then settled newest first (follow rank breaks birth ties). */
export function chipOrder<T extends Readonly<{market:CueMarket;settled:boolean}>>(items:readonly T[]):T[] {
 return [...items].sort((a,b)=>Number(isMainMarket(b.market))-Number(isMainMarket(a.market))||Number(a.settled)-Number(b.settled)||positionRank(b.market.birth)-positionRank(a.market.birth)||a.market.followRank-b.market.followRank);
}
export type FreshCueInput=Readonly<{markets:readonly CueMarket[];moments:readonly MatchMoment[];at:TimeAt;selectedId:string|null;seen?:ReadonlySet<string>;windowMinutes?:number}>;
/** NEW cue: the newest market born within the window before `at`, still open, not viewed now and not visited since birth.
 * Two markets merely open in parallel never cue; the main market never cues. Uses only moments already crossed. */
export function freshMarketCue({markets,moments,at,selectedId,seen,windowMinutes=NEW_MARKET_WINDOW_MINUTES}:FreshCueInput):CueMarket|null {
 const rank=positionRank(at);let best:CueMarket|null=null;
 for(const m of markets){
  if(m.marketId===selectedId||seen?.has(m.marketId)||isMainMarket(m))continue;
  const birth=positionRank(m.birth);if(birth>rank||at.minute-m.birth.minute>=windowMinutes)continue;
  if(moments.some(x=>(x.kind==='pause'||x.kind==='settle')&&x.marketId===m.marketId&&positionRank(x.at)<=rank))continue;
  if(!best||birth>positionRank(best.birth)||(birth===positionRank(best.birth)&&m.followRank<best.followRank))best=m;
 }
 return best;
}
