/** Lifecycle-only projection: continuous prices stay in engine/analytics. */
import type {MarketsProjection} from '@flashpoint/client';
import type {TimeAt} from '../../src/markets/time-control';
import {keyId,PUSH_SEQ_START} from './fp039-constants';
import type {ModelSeed} from './fp039-seed';
import type {TimelineState} from './fp039-timeline';
export type ProjectionContent=Omit<MarketsProjection,'cursor'|'context_slot'>;
export function buildProjectionContent(seed:ModelSeed,state:TimelineState,stop:number):ProjectionContent{
 const match=state.match(stop),markets=state.existing(stop).map(key=>{
  const model=state.market(key,stop),row=seed.rows.get(key);if(!row||state.keyOf(row.market_id)!==key||model.status==='unborn')throw Error('MODEL projection binding mismatch');
  const terminal=model.result!==null,resolved=model.result?.kind==='resolved',pending=model.pending;
  const pending_outcome=pending.kind==='false_premise'?{kind:'false_premise' as const}:pending.kind==='winner'&&(resolved||model.pauseReason==='answer_known')?{kind:resolved?'winner' as const:'pending_end' as const,index:pending.index,reference_seq:String(pending.referenceSeq)}:{kind:'unresolved' as const};
  return {...row,desired_status:model.status==='open'?'open' as const:model.status==='paused'&&model.pauseReason!=='answer_known'?'paused' as const:'result_pending' as const,pending_outcome,observed:{account_version:1,status:model.status,epoch:String(model.epoch),lifecycle_seq:String(model.lifecycleSeq),event_seq:String(model.lifecycleEventSeq),admission_deadline_slot:'0',winning_outcome:resolved?model.result!.kind==='resolved'?model.result!.winner:0:0,void_reason:model.result?.kind==='void'?model.result.reason:'none' as const,resolution_ref:terminal?seed.resolutionRefs.get(key)!:'0'.repeat(64),winning_shares_q64:model.result?.kind==='resolved'?String(model.result.sWinner):'0',outcome_shares_q64:model.lifecycleSupplyQ64.map(String),paid_winnings_micro_usdc:'0',paid_cashback_micro_usdc:'0',paid_refunds_micro_usdc:'0'},price_q64:null};
 });
 return {schema_version:1,read_only:true,cache:true,source_id:seed.base.source_id,fixture_id:seed.base.fixture_id,source:{reliability:'reliable',healthy:true,error:null},source_age_ms:'0',freshness:'fresh',chain_status:'finalized_cache',finalized_current:true,history_class:'local_archive',markets,match:{period:match.period,clock_ms:'0',score:[...match.score],timeline:match.goals.map(g=>({side:g.side,period:g.period,clock_ms:String(g.clockMs),confirmed:g.confirmed,valid:g.valid})),var_active:match.varActive,healthy:match.healthy}};
}
function canonical(value:unknown):string{
 if(Array.isArray(value))return '['+value.map(canonical).join(',')+']';
 if(value!==null&&typeof value==='object')return '{'+Object.entries(value).sort(([a],[b])=>a<b?-1:a>b?1:0).map(([key,value])=>JSON.stringify(key)+':'+canonical(value)).join(',')+'}';
 const encoded=JSON.stringify(value);if(encoded===undefined)throw Error('MODEL projection is not JSON');return encoded;
}
export function contentKey(content:ProjectionContent|MarketsProjection):string{
 const {cursor:_cursor,context_slot:_context,...rest}=content as MarketsProjection;
 return canonical({...rest,match:rest.match?{...rest.match,clock_ms:'0'}:null});
}
export type ProjectionPush=Readonly<{seq:number;key:string;content:string}>;
export type ProjectionPusher=Readonly<{pushIfChanged:(at:TimeAt,content:ProjectionContent)=>boolean;current:()=>MarketsProjection;pushes:()=>readonly ProjectionPush[]}>;
export function createProjectionPusher(write:(projection:MarketsProjection)=>void,startSeq=PUSH_SEQ_START):ProjectionPusher{
 if(!Number.isSafeInteger(startSeq)||startSeq<0||startSeq===Number.MAX_SAFE_INTEGER)throw RangeError('MODEL projection sequence');
 let seq=startSeq,lastKey:string|null=null,current:MarketsProjection|undefined;const pushes:ProjectionPush[]=[];
 return Object.freeze({pushIfChanged:(at:TimeAt,content:ProjectionContent)=>{
  const key=contentKey(content);if(key===lastKey)return false;if(seq>=Number.MAX_SAFE_INTEGER)throw RangeError('MODEL projection sequence');
  const nextSeq=seq+1,projection:MarketsProjection={...content,cursor:{seq:String(nextSeq)},context_slot:String(nextSeq),match:content.match?{...content.match,clock_ms:String(at.minute*60000)}:undefined};keyId(at);
  write(projection);seq=nextSeq;lastKey=key;current=projection;pushes.push(Object.freeze({seq,key:keyId(at),content:key}));return true;
 },current:()=>{if(!current)throw Error('MODEL projection is not initialized');return current;},pushes:()=>Object.freeze([...pushes])});
}
