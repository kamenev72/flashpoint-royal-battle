/** Deterministic MODEL projection of the pinned keeper reducer/planner protocol. */
import {hashBytes, type NativeTermsInput} from '@flashpoint/client';
import type {TimeAt, TimeSub} from '../../src/markets/time-control';
export type Side = 1 | 2;
export type SubStop = Exclude<TimeSub, null>;
export type GoalEvent = Readonly<{kind:'goal';minute:number;side:Side;actionId:number;review:Readonly<{until:number}>|null}>;
/** A kickoff actionId opts the script into the MODEL whole-match winner market (FP039_MATCH does; synthetic scripts without it do not). */
export type MatchEvent = Readonly<{kind:'kickoff';minute:0;actionId?:number}> | GoalEvent | Readonly<{kind:'half_time';minute:45}> | Readonly<{kind:'second_half';minute:46}> | Readonly<{kind:'full_time';minute:90}>;
export type MatchScript = Readonly<{sourceId:7;fixtureId:string;teams:readonly [string,string];events:readonly MatchEvent[]}>;
function frozen<T>(value:T):T {if(value!==null && typeof value==='object'){for(const child of Object.values(value))frozen(child);Object.freeze(value);}return value;}
/** Operator 2026-10-25: the first goal comes at 12′ (was 28′) so the first in-play markets open early in the replay. */
export const FP039_MATCH:MatchScript = frozen({sourceId:7,fixtureId:'9223372036854775808',teams:['England','Argentina'],events:[
 {kind:'kickoff',minute:0,actionId:0},{kind:'goal',minute:12,side:1,actionId:12,review:null},{kind:'goal',minute:38,side:2,actionId:38,review:null},
 {kind:'half_time',minute:45},{kind:'second_half',minute:46},{kind:'goal',minute:68,side:2,actionId:68,review:null},
 {kind:'goal',minute:88,side:1,actionId:88,review:{until:89}},{kind:'full_time',minute:90},
]});
// operator 2026-10-14: main match-winner market for the demo
export const FP039_MARKET_KEYS=Object.freeze(['mw-ft','ng-h1','eq-arg-h1','ng-h2','eq-eng-h2'] as const);
/** MODEL product extension: whole-match winner market is not produced by the keeper planner (follow-up).
 * Native encoding: the SDK verifier accepts only the six protocol questions, so the row reuses the 3-outcome
 * next-goal shape with period 2 (it settles at the end of period 2). market_id and terms_hash are unique
 * (birth_ref = kickoff action, opening_seq 0, opening clock 0); question_key necessarily equals ng-h2's.
 * opening_seq 0 is the discriminator: the keeper never opens a market before the first observed event.
 * Outcome index order follows the native slots P1/P2/NONE: 0 England, 1 Argentina, 2 Draw. */
export const MATCH_WINNER_KEY='mw-ft';
export const MATCH_WINNER_QUESTION='Who wins? · Full match';
export const MATCH_WINNER_OUTCOMES=Object.freeze(['England','Argentina','Draw'] as const);
/** operator 2026-10-14 round 2: MODEL product extension "Who takes the lead? · before FT" (not produced by the keeper
 * planner; follow-up). Born at a goal that levels a non-zero score in the first half (only when >= 5 minutes remain to
 * FT), it reuses the mw-ft native encoding (next-goal shape, period 2, 3 outcomes) with the levelling goal as birth_ref,
 * so market_id/terms_hash are unique and opening_seq > 0 (unlike mw-ft). Answered by the next confirmed goal of either
 * half (scoring side) or Nobody at FT. Display discriminator (src/display/teams.ts): a period-2 next-goal row opened in
 * the first half (opening_clock_ms < 45′) at a level non-zero birth score — the keeper only births current-period
 * questions, so it never produces such a row. A second-half level score is not given a lead market: there the question
 * coincides with the protocol next_goal(2) market. Outcome index order: 0 England, 1 Argentina, 2 Nobody. */
export const LEAD_KEY='lead-ft';
export const LEAD_QUESTION='Who takes the lead? · before FT';
export const LEAD_NEUTRAL='Nobody';
export const isLeadKey=(key:string):boolean=>key===LEAD_KEY||key.startsWith(LEAD_KEY+'-');
const LEAD_MIN_REMAINING=5;
export type MatchPeriod = 'pre_match'|'first_half'|'half_time'|'second_half'|'full_time';
export type Stop = Readonly<TimeAt & {index:number;clockMs:number;x:number}>;
export type PauseReason = 'var_review'|'period_end'|'answer_known';
export type Question = Readonly<{version:1;side:0|1|2;period:1|2;predicate:0|1;cutoff:0}>;
export type Transition = Readonly<{stop:number;op:'create_then_pause'|'resume'|'pause'|'pause_reason'|'resolve'|'void';reason:PauseReason|null;epoch:number;lifecycleSeq:number}>;
export type MarketPlan = Readonly<{key:string;template:'next_goal'|'equalizer'|'match_winner'|'take_lead';question:Question;k:2|3;outcomeOrder:readonly number[];actionId:number;openingSeq:number;openingClockMs:number;birthScore:readonly [number,number];birthStop:number;followRank:0|1;
 transitions:readonly Transition[];answer:Readonly<{stop:number;index:number;referenceSeq:number}>|null;
 settle:Readonly<{stop:number;kind:'resolve';index:number}>|Readonly<{stop:number;kind:'void';reason:'false_premise'}>|null;
 openRanges:readonly (readonly [number,number])[];settleMinute:number|null}>;
export type GoalView = Readonly<{side:Side;period:1|2;minute:number;clockMs:number;confirmed:boolean;valid:true}>;
export type MatchState = Readonly<{evidence:'model';mode:'replay';stop:number;minute:number;sub:SubStop|null;clockMs:number;period:MatchPeriod;phase:0|1|2;score:readonly [number,number];goals:readonly GoalView[];varActive:boolean;healthy:boolean;pendingGoal:Readonly<{side:Side;minute:number}>|null;revisionSeq:number}>;
export type ProtocolPlan = Readonly<{script:MatchScript;stops:readonly Stop[];eventMinutes:ReadonlySet<number>;matchStates:readonly MatchState[];markets:readonly MarketPlan[];nonBirths:readonly Readonly<{stop:number;question:string;reason:'duplicate_question'}>[]}>;
export class ScriptError extends Error {readonly kind='invalid_script';constructor(detail='invalid_script'){super(detail);}}
function invalid(detail:string):never {throw new ScriptError(detail);}
export function validateScript(script:MatchScript):void {
 if(!script || script.sourceId!==7 || typeof script.fixtureId!=='string' || !/^(0|[1-9][0-9]{0,19})$/.test(script.fixtureId) || BigInt(script.fixtureId)>(1n<<64n)-1n)invalid('fixture');
 if(!Array.isArray(script.teams)||script.teams.length!==2||script.teams.some(t=>typeof t!=='string'||!t.trim()))invalid('teams');
 if(!Array.isArray(script.events)||script.events.length<4||script.events[0]?.kind!=='kickoff'||script.events[0].minute!==0)invalid('kickoff');
 let previous=-1;const ids=new Set<number>(),fixed=new Set<string>();
 for(let i=0;i<script.events.length;i++){
  const e:MatchEvent=script.events[i];if(!e||!Number.isSafeInteger(e.minute)||e.minute<=previous||e.minute>90)invalid('minutes');previous=e.minute;
  if(e.kind==='goal'){
   if(!((e.minute>=1&&e.minute<=44)||(e.minute>=47&&e.minute<=89))||e.side!==1&&e.side!==2)invalid('goal');
   if(!Number.isSafeInteger(e.actionId)||e.actionId<0||ids.has(e.actionId))invalid('actionId');ids.add(e.actionId);
   if(e.review!==null&&(!e.review||!Number.isSafeInteger(e.review.until)||e.review.until<=e.minute||e.review.until>89||e.review.until>=(script.events[i+1]?.minute??90)))invalid('review');
  }else{
   const minute={kickoff:0,half_time:45,second_half:46,full_time:90}[e.kind];
   if(minute===undefined||e.minute!==minute||fixed.has(e.kind))invalid('fixed event');fixed.add(e.kind);
   if(e.kind==='kickoff'&&e.actionId!==undefined){if(!Number.isSafeInteger(e.actionId)||e.actionId<0||ids.has(e.actionId))invalid('actionId');ids.add(e.actionId);}
  }
 }
 if(!['kickoff','half_time','second_half','full_time'].every(k=>fixed.has(k)))invalid('period boundaries');
}
function eventSet(script:MatchScript):Set<number>{const set=new Set([0,45,90]);for(const e of script.events)if(e.kind==='goal'){set.add(e.minute);if(e.review)set.add(e.review.until);}return set;}
// Membership and iteration are exposed without mutable Set methods.
function readonlySet(set:Set<number>):ReadonlySet<number>{let view:ReadonlySet<number>;view=Object.freeze({size:set.size,has:(n:number)=>set.has(n),keys:()=>set.keys(),values:()=>set.values(),entries:()=>set.entries(),[Symbol.iterator]:()=>set[Symbol.iterator](),forEach:(cb:(v:number,k:number,s:ReadonlySet<number>)=>void,thisArg?:unknown)=>set.forEach(v=>cb.call(thisArg,v,v,view))});return view;}
export function buildStops(script:MatchScript):readonly Stop[]{validateScript(script);const events=eventSet(script),stops:Stop[]=[];for(let minute=0;minute<=90;minute++){for(const sub of events.has(minute)?['pre','post'] as const:[null])stops.push(Object.freeze({index:stops.length,minute,sub,clockMs:minute*60000,x:minute}));}return Object.freeze(stops);}
export function stopIndex(stops:readonly Stop[],minute:number,sub?:SubStop):number{
 if(!Number.isSafeInteger(minute)||minute<0||minute>90||sub!==undefined&&sub!=='pre'&&sub!=='post')throw new RangeError('invalid_stop');
 const index=stops.findIndex(s=>s.minute===minute&&(s.sub===null||s.sub===(sub??'post')));if(index<0)throw new RangeError('invalid_stop');return index;
}
type LogicalGoal={side:Side;period:1|2;minute:number;actionId:number;firstSeq:number;confirmed:boolean};
type MutablePlan=Omit<{-readonly [K in keyof MarketPlan]:MarketPlan[K]},'transitions'|'openRanges'> & {transitions:Transition[];openRanges:[number,number][];status:'open'|'paused'|'terminal';reason:PauseReason|null;epoch:number;lifecycleSeq:number};
export function deriveProtocolPlan(input:MatchScript):ProtocolPlan {
 validateScript(input);
 const script=frozen({...input,teams:[...input.teams] as [string,string],events:input.events.map(e=>e.kind==='goal'?{...e,review:e.review?{...e.review}:null}:{...e})});
 const stops=buildStops(script),eventMinutes=readonlySet(eventSet(script)),states:MatchState[]=[],plans:MutablePlan[]=[],nonBirths:ProtocolPlan['nonBirths'][number][]=[];
 const goals:LogicalGoal[]=[],ends=new Map<1|2,{seq:number;stop:number}>();let phase:0|1|2=0,seq=0,period:MatchPeriod='pre_match',score:readonly [number,number]=Object.freeze([0,0]);
 const push=(m:MutablePlan,stop:number,op:Transition['op'],reason:PauseReason|null)=>{if(op!=='pause_reason')m.lifecycleSeq++;if(op==='resume')m.epoch++;m.reason=reason;m.transitions.push(Object.freeze({stop,op,reason,epoch:m.epoch,lifecycleSeq:m.lifecycleSeq}));};
 for(const stop of stops){
  let revised=false,confirmedNow:LogicalGoal|null=null;
  const kickoff=script.events[0];
  if(stop.index===0&&kickoff.kind==='kickoff'&&kickoff.actionId!==undefined){
   // MODEL product extension: whole-match winner market is not produced by the keeper planner (follow-up).
   const m:MutablePlan={key:MATCH_WINNER_KEY,template:'match_winner',question:Object.freeze({version:1,side:0,period:2,predicate:1,cutoff:0} as const),k:3,outcomeOrder:Object.freeze([0,1,2]),actionId:kickoff.actionId,openingSeq:seq,openingClockMs:stop.clockMs,birthScore:score,birthStop:stop.index,followRank:0,transitions:[],answer:null,settle:null,openRanges:[],settleMinute:null,status:'paused',reason:null,epoch:0,lifecycleSeq:0};
   push(m,stop.index,'create_then_pause',null);push(m,stop.index,'resume',null);m.status='open';plans.push(m);
  }
  if(stop.sub==='post'||stop.sub===null){
   const event=script.events.find(e=>e.minute===stop.minute);
   let levelled:LogicalGoal|null=null;
   if(event){seq++;revised=true;switch(event.kind){
    case 'kickoff':phase=1;period='first_half';break;
    case 'second_half':phase=2;period='second_half';break;
    case 'half_time':phase=0;period='half_time';ends.set(1,{seq,stop:stop.index});break;
    case 'full_time':phase=0;period='full_time';ends.set(2,{seq,stop:stop.index});break;
    case 'goal':goals.push({side:event.side,period:phase as 1|2,minute:event.minute,actionId:event.actionId,firstSeq:seq,confirmed:event.review===null});if(event.review===null)levelled=goals.at(-1)!;break;
   }}
   const confirm=script.events.find(e=>e.kind==='goal'&&e.review?.until===stop.minute);
   if(confirm?.kind==='goal'){seq++;revised=true;levelled=goals.find(g=>g.actionId===confirm.actionId)!;levelled.confirmed=true;}
   confirmedNow=levelled;
  }
  if(revised){
   score=Object.freeze([goals.filter(g=>g.confirmed&&g.side===1).length,goals.filter(g=>g.confirmed&&g.side===2).length]);
   const healthy=!goals.some(g=>!g.confirmed);
   if(phase!==0&&healthy){for(const goal of goals.filter(g=>g.confirmed&&g.period===phase&&stop.minute-g.minute<=5)){
    const questions:Question[]=[{version:1,side:0,period:phase,predicate:1,cutoff:0}];if(score[0]!==score[1])questions.push({version:1,side:score[0]<score[1]?1:2,period:phase,predicate:0,cutoff:0});
    for(const question of questions){const name=question.predicate===1?`next_goal(${phase})`:`equalizer(${question.side},${phase})`;
     // The MODEL winner and lead markets do not occupy the protocol question namespace in this projection.
     if(plans.some(m=>m.template!=='match_winner'&&m.template!=='take_lead'&&m.question.predicate===question.predicate&&m.question.side===question.side&&m.question.period===question.period)){nonBirths.push(Object.freeze({stop:stop.index,question:name,reason:'duplicate_question'}));continue;}
     const ng=question.predicate===1,key=ng?`ng-h${phase}`:`eq-${script.teams[question.side-1].slice(0,3).toLowerCase()}-h${phase}`;
     const m:MutablePlan={key,template:ng?'next_goal':'equalizer',question:Object.freeze(question),k:ng?3:2,outcomeOrder:Object.freeze(ng?[0,1,2]:[0,1,255]),actionId:goal.actionId,openingSeq:seq,openingClockMs:stop.clockMs,birthScore:score,birthStop:stop.index,followRank:ng?1:0,transitions:[],answer:null,settle:null,openRanges:[],settleMinute:null,status:'paused',reason:null,epoch:0,lifecycleSeq:0};
     push(m,stop.index,'create_then_pause',null);push(m,stop.index,'resume',null);m.status='open';plans.push(m);
    }
   }
    // operator 2026-10-14 round 2: MODEL "Who takes the lead? · before FT" (see LEAD_KEY); opt-in with the kickoff actionId like mw-ft.
    const g=confirmedNow as LogicalGoal|null;
    if(g&&kickoff.kind==='kickoff'&&kickoff.actionId!==undefined&&phase===1&&score[0]===score[1]&&score[0]>0&&90-stop.minute>=LEAD_MIN_REMAINING){
     const key=score[0]===1?LEAD_KEY:LEAD_KEY+'-'+score[0];
     if(!plans.some(m=>m.key===key)){
      const m:MutablePlan={key,template:'take_lead',question:Object.freeze({version:1,side:0,period:2,predicate:1,cutoff:0} as const),k:3,outcomeOrder:Object.freeze([0,1,2]),actionId:g.actionId,openingSeq:seq,openingClockMs:stop.clockMs,birthScore:score,birthStop:stop.index,followRank:0,transitions:[],answer:null,settle:null,openRanges:[],settleMinute:null,status:'paused',reason:null,epoch:0,lifecycleSeq:0};
      push(m,stop.index,'create_then_pause',null);push(m,stop.index,'resume',null);m.status='open';plans.push(m);
     }
    }
   }
   for(const m of plans){if(m.status==='terminal')continue;
    const lead=m.template==='take_lead',later=goals.filter(g=>g.confirmed&&(lead||g.period===m.question.period)&&g.firstSeq>m.openingSeq);let answer:{index:number;referenceSeq:number}|null=null,byGoal=false;const end=ends.get(m.question.period);
    const winner=m.template==='match_winner';
    if(winner){if(end)answer={index:score[0]>score[1]?0:score[0]<score[1]?1:2,referenceSeq:end.seq};}
    else if(m.template==='next_goal'||lead){if(later.length){answer={index:later[0].side-1,referenceSeq:later[0].firstSeq};byGoal=true;}else if(end)answer={index:2,referenceSeq:end.seq};}
    else {const running=[...m.birthScore];for(const g of later){running[g.side-1]++;if(running[0]===running[1]){answer={index:0,referenceSeq:g.firstSeq};byGoal=true;break;}}if(!answer&&end)answer={index:1,referenceSeq:end.seq};}
    if(answer&&m.answer===null)m.answer=Object.freeze({stop:stop.index,...answer});
    // The winner and lead markets stay open through half-time; it pauses only for VAR review and its final answer.
    const outside=!winner&&!lead&&phase!==m.question.period;
    if(m.status==='open'&&(!healthy||outside||answer)){push(m,stop.index,'pause',!healthy?'var_review':outside?'period_end':'answer_known');m.status='paused';}
    if(m.status==='paused'&&healthy){
     // MODEL product decision (operator 2026-10-14): early settlement on the deciding goal; keeper settles at period end (follow-up P4)
     if(answer&&(end||byGoal)){push(m,stop.index,'resolve',null);m.status='terminal';m.settle=Object.freeze({stop:stop.index,kind:'resolve',index:answer.index});m.settleMinute=stop.minute;}
     else if(!answer&&(winner||lead||phase===m.question.period)){push(m,stop.index,'resume',null);m.status='open';}
     else if(answer&&m.reason==='var_review')push(m,stop.index,'pause_reason','answer_known');
    }
   }
  }
  for(const m of plans)if(m.status==='open'){const range=m.openRanges.at(-1);if(range&&range[1]===stop.index-1)range[1]=stop.index;else m.openRanges.push([stop.index,stop.index]);}
  const pending=goals.find(g=>!g.confirmed);
  states.push(Object.freeze({evidence:'model',mode:'replay',stop:stop.index,minute:stop.minute,sub:stop.sub,clockMs:stop.clockMs,period,phase,score,goals:Object.freeze(goals.map(g=>Object.freeze({side:g.side,period:g.period,minute:g.minute,clockMs:g.minute*60000,confirmed:g.confirmed,valid:true as const}))),varActive:!!pending,healthy:!pending,pendingGoal:pending?Object.freeze({side:pending.side,minute:pending.minute}):null,revisionSeq:seq}));
 }
 const markets=plans.sort((a,b)=>a.birthStop-b.birthStop||a.followRank-b.followRank).map(({status:_status,reason:_reason,epoch:_epoch,lifecycleSeq:_ls,...m})=>frozen(m));
 return Object.freeze({script,stops,eventMinutes,matchStates:Object.freeze(states),markets:Object.freeze(markets),nonBirths:Object.freeze(nonBirths)});
}
function le(n:number|bigint,size:number):Uint8Array{let value=BigInt(n);if(value<0n||value>=1n<<BigInt(size*8))invalid('terms bounds');const out=new Uint8Array(size);for(let i=0;i<size;i++){out[i]=Number(value&255n);value>>=8n;}return out;}
function concat(...parts:Uint8Array[]):Uint8Array{const out=new Uint8Array(parts.reduce((n,p)=>n+p.length,0));let offset=0;for(const p of parts){out.set(p,offset);offset+=p.length;}return out;}
const hex=(bytes:Uint8Array)=>Array.from(bytes,b=>b.toString(16).padStart(2,'0')).join('');
const unhex=(s:string)=>Uint8Array.from(s.match(/../g)!,v=>parseInt(v,16));
const digest=(domain:string,...parts:Uint8Array[])=>hashBytes(concat(new TextEncoder().encode(domain),...parts));
// match_winner and take_lead are encoded with the native 3-outcome template (2); see MATCH_WINNER_KEY and LEAD_KEY.
export async function nativeTermsRow(plan:MarketPlan,script:MatchScript):Promise<NativeTermsInput>{
 validateScript(script);const q=plan.question,qb=concat(le(q.version,2),le(q.side,1),le(q.period,1),le(q.predicate,1),le(q.cutoff,1)),birth=concat(le(plan.actionId,8),new Uint8Array(24)),template=plan.template==='equalizer'?1:2;
 const canonical=concat(le(1,2),le(1,2),le(1,2),le(script.sourceId,1),le(BigInt(script.fixtureId),8),le(template,2),le(1,2),qb,le(plan.k,1),Uint8Array.from(plan.outcomeOrder),birth,le(plan.openingSeq,8),le(plan.openingClockMs,8),le(plan.actionId,8),le(plan.birthScore[0],4),le(plan.birthScore[1],4));
 const question_key=await digest('flashpoint:qkey:v1',qb),terms_hash=await digest('flashpoint:terms:v1',canonical),market_id=await digest('flashpoint:market:v1',le(script.sourceId,1),le(BigInt(script.fixtureId),8),le(template,2),le(1,2),unhex(question_key),birth);
 return frozen({market_id,question_key,terms_hash,original_terms:{schema_version:1,rule_version:1,local_finality_policy_version:1,source_id:script.sourceId,fixture_id:script.fixtureId,template_id:template,template_version:1,question:{...q},k:plan.k,outcome_order:[...plan.outcomeOrder],birth_ref:hex(birth),opening_seq:String(plan.openingSeq),opening_clock_ms:String(plan.openingClockMs),original_action_id:String(plan.actionId),observed_birth_score:[...plan.birthScore],canonical_hex:hex(canonical)}});
}
