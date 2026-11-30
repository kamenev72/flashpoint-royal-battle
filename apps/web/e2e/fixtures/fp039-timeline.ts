/** Persistent MODEL engine. Full-life history is private to the fixture bridge. */
import type {NativeTermsInput} from '@flashpoint/client';
import {MODEL_TICKS_PER_MINUTE} from '../../src/markets/time-control';
import {applyBuy,capPriceQ64,claimFloor,emptyLedger,LedgerError,P0_Q64,Q64,resolveLedger,settlePosition,voidLedger,type BuyFill,type MarketLedger,type MarketResult,type OutcomeLedger,type Settlement} from './fp039-curve';
import {deriveProtocolPlan,FP039_MATCH,nativeTermsRow,stopIndex,type MatchScript,type MatchState,type MarketPlan,type PauseReason,type ProtocolPlan,type Side,type Stop,type SubStop} from './fp039-match-script';
import {FlowError,FP039_FLOWS,generateFlow,validateFlow,type FlowTables,type ScriptedBuy} from './fp039-order-flow';
export const MODEL_COPY=Object.freeze({banner:'MODEL PREVIEW · scripted match and order flow',clock:'REPLAY',currency:'TEST USDC',wallet:'Simulated wallet · no funds move',numbers:'MODEL numbers · v13 pricing math over a scripted order flow · no chain state',entryTag:'what-if',payoutTag:'MODEL payout',valueTag:'Value est. (MODEL)',settlementPending:'MODEL settlement pending'} as const);
export const MIN_ENTRY_GROSS=1000000n;
export const MAX_ENTRY_GROSS=10000000000n;
export const MAX_ENTRIES=32;
export type MarketStatus='unborn'|'open'|'paused'|'resolved'|'void';
export type PendingView=Readonly<{kind:'unresolved'}>|Readonly<{kind:'winner';index:number;referenceSeq:number}>|Readonly<{kind:'false_premise'}>;
export type MarketState=Readonly<{evidence:'model';key:string;version:number;status:MarketStatus;statusCode:0|1|2|3|null;pauseReason:PauseReason|null;epoch:number;lifecycleSeq:number;eventSeq:number;lifecycleEventSeq:number;lifecycleSupplyQ64:readonly bigint[];
 reserveR:bigint;totalGross:bigint;feeLocked:bigint;buyCount:bigint;cashbackAccrued:bigint;outcomes:readonly OutcomeLedger[];pending:PendingView;result:MarketResult|null;historyLength:number}>;
export type SideView=Readonly<{evidence:'model';outcome:number;priceQ64:bigint;capQ64:bigint|null;multipleBps:bigint|null;cold:boolean;atCap:boolean}>;
export type HistoryEvent=Readonly<{evidence:'model';seq:number;stop:number;minute:number;second:number;kind:'created'|'buy';actor:'model'|'user';buyer:number|null;entryId:string|null;ordinal:number;outcome:number;gross:bigint;fee:bigint;net:bigint;shares:bigint;pAfterQ64:bigint;reserveAfter:bigint;supplyAfter:bigint}>;
export type BuyRequest=Readonly<{market:string;outcome:number;grossMicro:bigint;stop:number;tick?:number;referred?:boolean;expectedRevision?:number;id?:string}>;
export type BuyPreview=BuyFill & Readonly<{evidence:'model';tag:'what-if';market:string;stop:number;tick:number;minute:number;prevShares:bigint;averagePriceMicroPerShare:bigint;binding:Readonly<{revision:number;stop:number;tick:number}>}>;
export type UserEntry=Readonly<{evidence:'model';tag:'what-if';id:string;seq:number;market:string;outcome:number;grossMicro:bigint;referred:boolean;stop:number;tick:number;minute:number;sub:SubStop|null;fill:BuyFill}>;
export type PositionLeg=Readonly<{outcome:number;shares:bigint;gross:bigint;entries:number;payoutIfWinsNow:bigint|null;multipleBps:bigint|null;valueEstimateMicro:bigint|null}>;
export type PositionView=Readonly<{evidence:'model';tag:'what-if';market:string;stop:number;tick:number;status:'open'|'paused'|'won'|'lost'|'refunded';grossPaid:bigint;cashbackAccrued:bigint;legs:readonly PositionLeg[];visibleEntries:readonly string[];ghostEntries:readonly string[];settlement:(Settlement & Readonly<{label:'MODEL payout';multipleBps:bigint}>)|null}>;
type M<K extends string,X>=Readonly<{evidence:'model';id:string;kind:K;stop:number;minute:number;at:Stop}&X>;
export type Moment=M<'kickoff'|'half_time'|'full_time',{}>|M<'goal',{side:Side;team:string;score:readonly [number,number];underReview:boolean;valid:true;review:Readonly<{until:Stop}>|null}>|M<'var',{endStop:number;endMinute:number;until:Stop;goalId:string}>|M<'birth',{market:string;followRank:0|1}>|M<'pause',{market:string;reason:PauseReason}>|M<'resume'|'settle',{market:string}>|M<'entry',{market:string;entryId:string}>;
/** template is the native/UI family; product marks the MODEL extensions (mw-ft winner, lead-ft take-the-lead), both encoded as next_goal. */
export type MarketPlanView=Readonly<{evidence:'model';key:string;marketId:string;row:NativeTermsInput;template:'next_goal'|'equalizer';product?:'match_winner'|'take_lead';period:1|2;k:2|3;birthStop:number;birthMinute:number;settleStop:number|null;settleMinute:number|null;xDomain:readonly [number,number];followRank:0|1}>;
export type EngineErrorKind='invalid_stop'|'unknown_market'|'market_not_open'|'invalid_outcome'|'invalid_amount'|'invalid_id'|'entries_limit'|'stale_revision'|'zero_net'|'quote_rejected'|'quote_range'|'overflow';
export class EngineError extends Error {readonly kind:EngineErrorKind;readonly detail:string|null;constructor(kind:EngineErrorKind,detail:string|null=null){super(detail?kind+': '+detail:kind);this.kind=kind;this.detail=detail;}}
export interface TimelineState {
 readonly evidence:'model';readonly revision:number;readonly stops:readonly Stop[];readonly markets:readonly MarketPlanView[];readonly entries:readonly UserEntry[];readonly moments:readonly Moment[];readonly diagnostics:Readonly<{quoteCalls:number}>;
 stopAt(minute:number,sub?:SubStop):number;ticks(stop:number):number;match(stop:number):MatchState;market(key:string,stop:number,tick?:number):MarketState;keyOf(marketId:string):string|null;
 existing(stop:number):readonly string[];born(stop:number):readonly string[];fallbackMarket(stop:number):string|null;discreteKey(stop:number):string;
 sides(key:string,stop:number,tick?:number):readonly SideView[];history(key:string):readonly HistoryEvent[];visibleHistory(key:string,stop:number,tick?:number):readonly HistoryEvent[];priceDomain(key:string):Readonly<{minQ64:bigint;maxQ64:bigint}>;
 position(key:string,stop:number,tick?:number):PositionView|null;payoutDelta5(key:string,stop:number,outcome:number,tick?:number):bigint|null;
 previewBuy(request:BuyRequest):BuyPreview;withEntry(request:BuyRequest):Readonly<{state:TimelineState;entry:UserEntry}>;withoutEntries():TimelineState;
}
type Replay=Readonly<{states:readonly MarketState[];ledgers:readonly MarketLedger[];ticks:readonly (TickData|undefined)[];history:readonly HistoryEvent[];fills:ReadonlyMap<number,UserEntry>;calls:number;visible:Map<number,readonly HistoryEvent[]>}>;
type Context={plan:ProtocolPlan;tickable:readonly boolean[];markets:readonly MarketPlanView[];flows:ReadonlyMap<string,readonly ScriptedBuy[]>;base:ReadonlyMap<string,Replay>;baseMoments:readonly Moment[];baseCalls:number;maxEntries:number;version:number};
const unresolved:PendingView=Object.freeze({kind:'unresolved'});
const statusCode=(status:MarketStatus):MarketState['statusCode']=>status==='unborn'?null:status==='open'?0:status==='paused'?1:status==='resolved'?2:3;
function buy(ledger:MarketLedger,outcome:number,gross:bigint,referred:boolean):ReturnType<typeof applyBuy>{
 try{return applyBuy(ledger,outcome,gross,referred);}catch(error){if(error instanceof LedgerError){const kinds={ZeroNet:'zero_net',InvalidOutcome:'invalid_outcome',InvalidResolveOutcome:'invalid_outcome',QuoteRange:'quote_range',QuoteRejected:'quote_rejected',Overflow:'overflow'} as const;throw new EngineError(kinds[error.kind]);}throw error;}
}
/** Operator 2026-10-25: the replay moves more than once per second. A stop whose next stop has no lifecycle transition is
 * split into TICKS sub-minute ticks; tick t reveals the next stop's scripted buys with second <= tickSecond(stop,t), so
 * prices, pools, positions and the chart move during the minute. Tick 0 is the stop itself (unchanged semantics). */
export const TICKS=MODEL_TICKS_PER_MINUTE;
/** History second of a stop (tick 0) or of a sub-minute tick: the cut-off every visible event is at or before. */
export function tickSecond(stop:Stop,tick:number):number{return stop.minute*60-(stop.sub==='pre'?1:0)+Math.floor(60*tick/TICKS);}
type TickData=Readonly<{states:readonly MarketState[];ledgers:readonly MarketLedger[]}>;
const activeAt=(entry:Pick<UserEntry,'stop'|'tick'>,stop:number,tick:number):boolean=>entry.stop<stop||entry.stop===stop&&entry.tick<=tick;
function replayMarket(ctx:Context,plan:MarketPlan,entries:readonly UserEntry[],prior?:Replay,newEntry?:Omit<UserEntry,'fill'>):Replay {
 // A tick-0 entry fills right after its stop (prefix kept through the stop before it); a sub-minute entry fills inside the
 // next stop, which is replayed in full from the ledger of its own stop.
 const sub=!!newEntry&&newEntry.tick>0,keep=newEntry?(sub?newEntry.stop+1:newEntry.stop):0,base=sub?keep-1:keep;
 const states:MarketState[]=prior?prior.states.slice(0,keep):[],ledgers:MarketLedger[]=prior?prior.ledgers.slice(0,keep):[],history:HistoryEvent[]=prior?prior.history.slice(0,prior.states[base].historyLength):[];
 const ticks:(TickData|undefined)[]=prior?prior.ticks.slice(0,sub?keep-1:keep):[];
 const fills=new Map<number,UserEntry>();for(const entry of entries)if(prior&&'fill' in entry&&(sub?entry.tick===0&&entry.stop<=base||entry.tick>0&&entry.stop<base:entry.stop<=keep&&!(entry.tick>0&&entry.stop===keep)))fills.set(entry.seq,entry);
 let ledger=prior?prior.ledgers[base]:emptyLedger(plan.k),old=prior?.states[base],status:MarketStatus=old?.status??'unborn',pauseReason=old?.pauseReason??null,epoch=old?.epoch??0,lifecycleSeq=old?.lifecycleSeq??0,lifecycleEventSeq=old?.lifecycleEventSeq??0,lifecycleSupplyQ64=old?.lifecycleSupplyQ64??Object.freeze(ledger.outcomes.map(o=>o.s)),result=old?.result??null,calls=0;
 const pendingAt=(stop:number):PendingView=>plan.answer&&plan.answer.stop<=stop?Object.freeze({kind:'winner',index:plan.answer.index,referenceSeq:plan.answer.referenceSeq}):unresolved;
 const snapshot=(stop:number):MarketState=>Object.freeze({evidence:'model',key:plan.key,version:++ctx.version,status,statusCode:statusCode(status),pauseReason,epoch,lifecycleSeq,eventSeq:status==='unborn'?0:1+lifecycleSeq+Number(ledger.buyCount),lifecycleEventSeq,lifecycleSupplyQ64,reserveR:ledger.reserveR,totalGross:ledger.totalGross,feeLocked:ledger.feeLocked,buyCount:ledger.buyCount,cashbackAccrued:ledger.cashbackAccrued,outcomes:ledger.outcomes,pending:pendingAt(stop),result,historyLength:history.length});
 let previous=old??snapshot(0);
 const execute=(stop:Stop,outcome:number,gross:bigint,referred:boolean,actor:'model'|'user',buyer:number|null,entryId:string|null,ordinal:number,second:number):BuyFill=>{
  const applied=buy(ledger,outcome,gross,referred);calls++;ledger=applied.ledger;const fill=applied.fill;
  history.push(Object.freeze({evidence:'model',seq:history.length+1,stop:stop.index,minute:stop.minute,second,kind:'buy',actor,buyer,entryId,ordinal,outcome,gross:fill.gross,fee:fill.fee,net:fill.net,shares:fill.shares,pAfterQ64:fill.postP,reserveAfter:fill.postR,supplyAfter:fill.postS}));return fill;
 };
 // An entry is stamped at the stop or tick it was bought on; a sub-minute entry executes inside the next stop.
 const fillUser=(entry:Omit<UserEntry,'fill'>,at:Stop):void=>{const own=ctx.plan.stops[entry.stop],fill=execute(at,entry.outcome,entry.grossMicro,entry.referred,'user',null,entry.id,entry.seq,tickSecond(own,entry.tick));fills.set(entry.seq,Object.freeze({...entry,fill}));};
 const stamped=new Map<number,ScriptedBuy[]>();
 for(const ticket of ctx.flows.get(plan.key)??[]){const stop=stopIndex(ctx.plan.stops,ticket.minute,'pre'),group=stamped.get(stop)??[];group.push(ticket);stamped.set(stop,group);}
 const ticketSecond=(ticket:ScriptedBuy)=>(ticket.minute-1)*60+1+Math.floor(58*ticket.ordinal/ticket.countInMinute);
 const all=newEntry&&sub?[...entries,newEntry]:entries;
 for(let i=keep;i<ctx.plan.stops.length;i++){
  const stop=ctx.plan.stops[i];let changed=false;
  if(prior&&!sub&&i===keep){fillUser(newEntry!,stop);changed=true;}
  else {
   for(const transition of plan.transitions.filter(t=>t.stop===i)){
    changed=true;epoch=transition.epoch;lifecycleSeq=transition.lifecycleSeq;pauseReason=transition.reason;
    switch(transition.op){
     // A pre-kickoff birth (mw-ft at 0′ pre) is stamped one second before kickoff, like a pre-stop entry.
     case 'create_then_pause':status='paused';ledger=emptyLedger(plan.k);for(let outcome=0;outcome<plan.k;outcome++)history.push(Object.freeze({evidence:'model',seq:history.length+1,stop:i,minute:stop.minute,second:stop.minute*60-(stop.sub==='pre'?1:0),kind:'created',actor:'model',buyer:null,entryId:null,ordinal:0,outcome,gross:0n,fee:0n,net:0n,shares:0n,pAfterQ64:P0_Q64,reserveAfter:0n,supplyAfter:0n}));break;
     case 'resume':status='open';break;
     case 'pause':status='paused';break;
     case 'pause_reason':break;
     case 'resolve':if(plan.settle?.kind!=='resolve')throw new EngineError('invalid_outcome');result=resolveLedger(ledger,plan.settle.index);status=result.kind==='void'?'void':'resolved';break;
     case 'void':result=voidLedger('false_premise');status='void';break;
    }
    if(transition.op!=='pause_reason'){lifecycleEventSeq=1+lifecycleSeq+Number(ledger.buyCount);lifecycleSupplyQ64=Object.freeze(ledger.outcomes.map(o=>o.s));}
   }
   const tickets=stamped.get(i)??[];let next=0;
   if(i>0&&ctx.tickable[i-1]){
    // Sub-minute ticks of the previous stop: its tick t shows the buys up to tickSecond(previous,t) and the entries
    // bought on ticks <= t (after those buys). No transition happens at this stop (tickable).
    const before=ctx.plan.stops[i-1],own=all.filter(e=>e.stop===i-1&&e.tick>0).sort((a,b)=>a.tick-b.tick||a.seq-b.seq),tickStates:MarketState[]=[states[i-1]!],tickLedgers:MarketLedger[]=[ledgers[i-1]!];let at=0,last=states[i-1]!;
    for(let t=1;t<TICKS;t++){
     const cut=tickSecond(before,t);let moved=false;
     while(next<tickets.length&&ticketSecond(tickets[next])<=cut){const ticket=tickets[next++];execute(stop,ticket.outcome,ticket.grossMicro,false,'model',ticket.buyer,null,ticket.ordinal,ticketSecond(ticket));moved=true;}
     while(at<own.length&&own[at].tick<=t){fillUser(own[at++],stop);moved=true;}
     if(moved){last=snapshot(i-1);changed=true;}tickStates.push(last);tickLedgers.push(ledger);
    }
    ticks[i-1]=Object.freeze({states:Object.freeze(tickStates),ledgers:Object.freeze(tickLedgers)});
   }
   for(;next<tickets.length;next++){const ticket=tickets[next];execute(stop,ticket.outcome,ticket.grossMicro,false,'model',ticket.buyer,null,ticket.ordinal,ticketSecond(ticket));changed=true;}
   for(const entry of all.filter(e=>e.stop===i&&e.tick===0).sort((a,b)=>a.seq-b.seq)){fillUser(entry,stop);changed=true;}
  }
  const state=changed?snapshot(i):previous;states.push(state);ledgers.push(ledger);previous=state;
 }
 return Object.freeze({states:Object.freeze(states),ledgers:Object.freeze(ledgers),ticks:Object.freeze(ticks),history:Object.freeze(history),fills,calls,visible:new Map()});
}
function momentsFor(ctx:Context,entries:readonly UserEntry[]):readonly Moment[]{
 const moments:Moment[]=[],p=ctx.plan;
 const common=(id:string,stop:number)=>({evidence:'model' as const,id,stop,minute:p.stops[stop].minute,at:p.stops[stop]});
 for(const event of p.script.events){const stop=stopIndex(p.stops,event.minute);if(event.kind==='second_half')continue;
  if(event.kind==='goal'){
   const id='goal-'+event.actionId,until=event.review?p.stops[stopIndex(p.stops,event.review.until)]:null,confirmed=p.matchStates[stop].score;
   // A goal marker counts the goal it describes, even while VAR is pending.
   const score:readonly [number,number]=event.review?Object.freeze([confirmed[0]+(event.side===1?1:0),confirmed[1]+(event.side===2?1:0)]):confirmed;
   moments.push(Object.freeze({...common(id,stop),kind:'goal',side:event.side,team:p.script.teams[event.side-1],score,underReview:event.review!==null,valid:true,review:until?Object.freeze({until}):null}));
   if(until)moments.push(Object.freeze({...common('var-'+event.actionId,stop),kind:'var',endStop:until.index,endMinute:until.minute,until,goalId:id}));
  }else moments.push(Object.freeze({...common(event.kind+'-'+stop,stop),kind:event.kind}));
 }
 for(const plan of p.markets){moments.push(Object.freeze({...common('birth-'+plan.key,plan.birthStop),kind:'birth',market:plan.key,followRank:plan.followRank}));
  for(const t of plan.transitions){if(t.op==='pause')moments.push(Object.freeze({...common('pause-'+plan.key+'-'+t.stop,t.stop),kind:'pause',market:plan.key,reason:t.reason!}));
   else if(t.op==='resume'&&t.stop!==plan.birthStop)moments.push(Object.freeze({...common('resume-'+plan.key+'-'+t.stop,t.stop),kind:'resume',market:plan.key}));
   else if(t.op==='resolve'||t.op==='void')moments.push(Object.freeze({...common('settle-'+plan.key,t.stop),kind:'settle',market:plan.key}));
  }
 }
 for(const e of entries)moments.push(Object.freeze({...common('entry-'+e.id,e.stop),kind:'entry',market:e.market,entryId:e.id}));
 const rank=(m:Moment)=>'market' in m?1+(p.markets.find(plan=>plan.key===m.market)?.followRank??0):0;
 moments.sort((a,b)=>a.stop-b.stop||rank(a)-rank(b));return Object.freeze(moments);
}
function makeState(ctx:Context,replays:ReadonlyMap<string,Replay>,entries:readonly UserEntry[],revision:number,nextSeq:number,quoteCalls:number):TimelineState {
 const sideCache=new WeakMap<MarketState,readonly SideView[]>(),positionCache=new Map<string,PositionView|null>(),domains=new Map<string,Readonly<{minQ64:bigint;maxQ64:bigint}>>(),existingCache=new Map<number,readonly string[]>(),bornCache=new Map<number,readonly string[]>();
 const checkStop=(stop:number):void=>{if(!Number.isSafeInteger(stop)||stop<0||stop>=ctx.plan.stops.length)throw new EngineError('invalid_stop');};
 const replay=(key:string):Replay=>{const found=replays.get(key);if(!found)throw new EngineError('unknown_market');return found;};
 const planFor=(key:string)=>ctx.plan.markets.find(m=>m.key===key)!;
 const ticksAt=(stop:number):number=>{checkStop(stop);return ctx.tickable[stop]?TICKS:1;};
 const checkTick=(stop:number,tick:number):void=>{if(!Number.isSafeInteger(tick)||tick<0||tick>=ticksAt(stop))throw new EngineError('invalid_stop');};
 const market=(key:string,stop:number,tick=0):MarketState=>{const r=replay(key);checkStop(stop);checkTick(stop,tick);return tick===0?r.states[stop]:r.ticks[stop]!.states[tick]!;};
 const ledgerAt=(r:Replay,stop:number,tick:number):MarketLedger=>tick===0?r.ledgers[stop]:r.ticks[stop]!.ledgers[tick]!;
 function validate(request:BuyRequest):Readonly<{plan:MarketPlan;replay:Replay;id:string}>{
  if(!request||request.expectedRevision!==undefined&&(!Number.isSafeInteger(request.expectedRevision)||request.expectedRevision<0||request.expectedRevision!==revision))throw new EngineError('stale_revision');
  const r=replay(request.market),tick=request.tick??0;checkStop(request.stop);checkTick(request.stop,tick);
  if(typeof request.grossMicro!=='bigint'||request.grossMicro<MIN_ENTRY_GROSS||request.grossMicro>MAX_ENTRY_GROSS||request.referred!==undefined&&typeof request.referred!=='boolean')throw new EngineError('invalid_amount');
  const plan=planFor(request.market);if(!Number.isSafeInteger(request.outcome)||request.outcome<0||request.outcome>=plan.k)throw new EngineError('invalid_outcome');
  const at=market(request.market,request.stop,tick);if(at.status!=='open')throw new EngineError('market_not_open',at.status);
  if(entries.length>=ctx.maxEntries)throw new EngineError('entries_limit');
  const id=request.id===undefined?'e'+nextSeq:request.id;if(typeof id!=='string'||!/^[0-9A-Za-z-]{1,64}$/.test(id)||entries.some(e=>e.id===id))throw new EngineError('invalid_id');
  return Object.freeze({plan,replay:r,id});
 }
 const existing=(stop:number):readonly string[]=>{checkStop(stop);if(!existingCache.has(stop))existingCache.set(stop,Object.freeze(ctx.markets.filter(m=>m.birthStop<=stop).map(m=>m.key)));return existingCache.get(stop)!;};
 const born=(stop:number):readonly string[]=>{checkStop(stop);if(!bornCache.has(stop))bornCache.set(stop,Object.freeze(ctx.markets.filter(m=>m.birthStop===stop).map(m=>m.key)));return bornCache.get(stop)!;};
 function position(key:string,stop:number,tick=0):PositionView|null {
  const m=market(key,stop,tick),cacheKey=key+':'+stop+':'+tick;if(positionCache.has(cacheKey))return positionCache.get(cacheKey)!;
  const all=entries.filter(e=>e.market===key);if(!all.length){positionCache.set(cacheKey,null);return null;}
  const active=all.filter(e=>activeAt(e,stop,tick)),ghost=all.filter(e=>!activeAt(e,stop,tick)),grossPaid=active.reduce((n,e)=>n+e.grossMicro,0n),cashbackAccrued=active.reduce((n,e)=>n+e.fill.cashback,0n),shares=m.outcomes.map((_o,i)=>active.filter(e=>e.outcome===i).reduce((n,e)=>n+e.fill.shares,0n));
  const legs:PositionLeg[]=m.outcomes.flatMap((outcome,i)=>{const leg=active.filter(e=>e.outcome===i);if(!leg.length)return [];const gross=leg.reduce((n,e)=>n+e.grossMicro,0n),payout=m.result===null&&outcome.s>0n?claimFloor(m.reserveR,shares[i],outcome.s):null;return [Object.freeze({outcome:i,shares:shares[i],gross,entries:leg.length,payoutIfWinsNow:payout,multipleBps:payout===null?null:payout*10000n/gross,valueEstimateMicro:m.result===null?(shares[i]*outcome.p*1000000n)>>128n:null})];});
  const raw=m.result&&active.length?settlePosition(m.result,{shares:Object.freeze(shares),grossPaid,cashbackAccrued}):null;
  const settlement=raw?Object.freeze({...raw,label:'MODEL payout' as const,multipleBps:grossPaid===0n?0n:raw.total*10000n/grossPaid}):null;
  const view:PositionView=Object.freeze({evidence:'model',tag:'what-if',market:key,stop,tick,status:settlement?settlement.kind==='refund'?'refunded':settlement.kind:m.status==='paused'?'paused':'open',grossPaid,cashbackAccrued,legs:Object.freeze(legs),visibleEntries:Object.freeze(active.map(e=>e.id)),ghostEntries:Object.freeze(ghost.map(e=>e.id)),settlement});positionCache.set(cacheKey,view);return view;
 }
 const state:TimelineState={evidence:'model',revision,stops:ctx.plan.stops,markets:ctx.markets,entries,moments:entries.length?momentsFor(ctx,entries):ctx.baseMoments,diagnostics:Object.freeze({quoteCalls}),
  stopAt:(minute,sub)=>{try{return stopIndex(ctx.plan.stops,minute,sub);}catch{throw new EngineError('invalid_stop');}},ticks:ticksAt,
  match:stop=>{checkStop(stop);return ctx.plan.matchStates[stop];},market,keyOf:id=>ctx.markets.find(m=>m.marketId===id)?.key??null,existing,born,
  fallbackMarket:stop=>{const alive=existing(stop);return alive.length?ctx.markets.filter(m=>m.birthStop<=stop).sort((a,b)=>b.birthStop-a.birthStop||a.followRank-b.followRank)[0].key:null;},
  discreteKey:stop=>{checkStop(stop);return ctx.plan.matchStates[stop].revisionSeq+'|'+existing(stop).map(key=>{const m=market(key,stop);return `${key}:${m.statusCode}:${m.pauseReason}:${m.lifecycleSeq}`;}).join(',');},
  sides:(key,stop,tick=0)=>{const m=market(key,stop,tick);if(!sideCache.has(m))sideCache.set(m,Object.freeze(m.status==='unborn'?[]:m.outcomes.map((o,outcome)=>{const cap=capPriceQ64(m.reserveR,o.s);return Object.freeze({evidence:'model' as const,outcome,priceQ64:o.p,capQ64:cap,multipleBps:cap===null?null:cap*10000n/o.p,cold:o.s===0n,atCap:cap!==null&&o.p>=cap});})));return sideCache.get(m)!;},
  history:key=>replay(key).history,
  visibleHistory:(key,stop,tick=0)=>{const r=replay(key),length=market(key,stop,tick).historyLength;if(!r.visible.has(length))r.visible.set(length,Object.freeze(r.history.slice(0,length)));return r.visible.get(length)!;},
  priceDomain:key=>{const r=replay(key);if(!domains.has(key))domains.set(key,Object.freeze({minQ64:P0_Q64,maxQ64:r.history.reduce((p,h)=>h.pAfterQ64>p?h.pAfterQ64:p,P0_Q64)}));return domains.get(key)!;},position,
  payoutDelta5:(key,stop,outcome,tick=0)=>{market(key,stop,tick);const plan=planFor(key);if(!Number.isSafeInteger(outcome)||outcome<0||outcome>=plan.k)throw new EngineError('invalid_outcome');const now=ctx.plan.stops[stop];if(now.minute<5)return null;
   // Five match minutes earlier at the same sub-minute tick (tick 0 where that stop does not tick).
   const previous=stopIndex(ctx.plan.stops,now.minute-5),priorTick=tick<ticksAt(previous)?tick:0,active=entries.filter(e=>e.market===key&&e.outcome===outcome&&activeAt(e,stop,tick));if(!active.length||active.some(e=>!activeAt(e,previous,priorTick)))return null;const current=position(key,stop,tick)?.legs.find(l=>l.outcome===outcome)?.payoutIfWinsNow,prior=position(key,previous,priorTick)?.legs.find(l=>l.outcome===outcome)?.payoutIfWinsNow;return current==null||prior==null?null:current-prior;},
  previewBuy:request=>{const valid=validate(request),tick=request.tick??0,fill=buy(ledgerAt(valid.replay,request.stop,tick),request.outcome,request.grossMicro,request.referred??false).fill,prevShares=entries.filter(e=>e.market===request.market&&e.outcome===request.outcome&&activeAt(e,request.stop,tick)).reduce((n,e)=>n+e.fill.shares,0n);return Object.freeze({...fill,evidence:'model',tag:'what-if',market:request.market,stop:request.stop,tick,minute:ctx.plan.stops[request.stop].minute,prevShares,averagePriceMicroPerShare:request.grossMicro*Q64/fill.shares,binding:Object.freeze({revision,stop:request.stop,tick})});},
  withEntry:request=>{const valid=validate(request),stop=ctx.plan.stops[request.stop],newEntry:Omit<UserEntry,'fill'>=Object.freeze({evidence:'model',tag:'what-if',id:valid.id,seq:nextSeq,market:request.market,outcome:request.outcome,grossMicro:request.grossMicro,referred:request.referred??false,stop:request.stop,tick:request.tick??0,minute:stop.minute,sub:stop.sub});
   const changed=replayMarket(ctx,valid.plan,entries.filter(e=>e.market===request.market),valid.replay,newEntry),nextReplays=new Map(replays);nextReplays.set(request.market,changed);
   const entry=changed.fills.get(nextSeq)!,nextEntries=Object.freeze([...entries.map(e=>e.market===request.market?changed.fills.get(e.seq)!:e),entry]);
   return Object.freeze({state:makeState(ctx,nextReplays,nextEntries,revision+1,nextSeq+1,quoteCalls+changed.calls),entry});},
  withoutEntries:()=>makeState(ctx,ctx.base,Object.freeze([]),revision+1,nextSeq,ctx.baseCalls),
 };return Object.freeze(state);
}
export async function createTimelineState(options:Readonly<{script?:MatchScript;flows?:FlowTables;maxEntries?:number}>={}):Promise<TimelineState>{
 const maxEntries=options.maxEntries??MAX_ENTRIES;if(!Number.isSafeInteger(maxEntries)||maxEntries<1||maxEntries>MAX_ENTRIES)throw new EngineError('invalid_amount','maxEntries');
 const plan=deriveProtocolPlan(options.script??FP039_MATCH),rows=await Promise.all(plan.markets.map(m=>nativeTermsRow(m,plan.script))),tables=options.flows??FP039_FLOWS,flows=new Map<string,readonly ScriptedBuy[]>();
 for(const key of Object.keys(tables)){const m=plan.markets.find(m=>m.key===key);if(!m)throw new FlowError('unknown market');validateFlow(m,tables[key],plan.stops,plan.eventMinutes);flows.set(key,generateFlow(key,m.k,tables[key]));}
 const markets=Object.freeze(plan.markets.map((m,i)=>Object.freeze({evidence:'model' as const,key:m.key,marketId:rows[i].market_id,row:rows[i],...(m.template==='match_winner'||m.template==='take_lead'?{template:'next_goal' as const,product:m.template}:{template:m.template}),period:m.question.period,k:m.k,birthStop:m.birthStop,birthMinute:plan.stops[m.birthStop].minute,settleStop:m.settle?.stop??null,settleMinute:m.settleMinute,xDomain:Object.freeze([plan.stops[m.birthStop].minute,m.settleMinute??90] as const),followRank:m.followRank})));
 // A stop ticks when the next stop is the next minute and has no lifecycle transition in any market (the scripted buys of
 // that minute reveal gradually); transitions and same-minute pre/post pairs stay on whole stops.
 const tickable=Object.freeze(plan.stops.map((stop,index)=>index+1<plan.stops.length&&plan.stops[index+1].minute===stop.minute+1&&!plan.markets.some(m=>m.transitions.some(t=>t.stop===index+1))));
 const ctx:Context={plan,tickable,markets,flows,base:new Map(),baseMoments:[],baseCalls:0,maxEntries,version:0},base=new Map<string,Replay>();
 // Protocol markets replay first so their snapshot versions stay identical with the MODEL winner extension added.
 for(const m of [...plan.markets].sort((a,b)=>Number(a.template==='match_winner'||a.template==='take_lead')-Number(b.template==='match_winner'||b.template==='take_lead')))base.set(m.key,replayMarket(ctx,m,[]));ctx.base=base;ctx.baseCalls=Array.from(base.values()).reduce((n,r)=>n+r.calls,0);ctx.baseMoments=momentsFor(ctx,[]);
 return makeState(ctx,base,Object.freeze([]),0,1,ctx.baseCalls);
}
