/** Validate completed REST reads before coalescing their display in App's query owner. */
import {MarketsProjectionSchema,type MarketsProjection} from '@flashpoint/client';

export const SNAPSHOT_QUEUE_LIMIT=512;
// readMarkets already bounds a response to 1 MiB. Pending immutable captures get 8 MiB total.
export const SNAPSHOT_QUEUE_BYTE_LIMIT=8*1024*1024;
export type SnapshotIngressOptions=Readonly<{
 publish:(snapshot:MarketsProjection)=>void;
 resnapshot:()=>void;
 requestFrame?:(callback:FrameRequestCallback)=>number;
 cancelFrame?:(handle:number)=>void;
}>;
export type SnapshotIngressMetrics=Readonly<{
 received:number;processed:number;accepted:number;duplicates:number;retrograde:number;refused:number;
 depth:number;highWater:number;bytes:number;byteHighWater:number;receivedBytes:number;processedBytes:number;
 acceptedBytes:number;overflow:number;dropped:number;published:number;coalesced:number;resnapshot:number;
 visibilityChanges:number;visible:boolean;barrier:boolean;disposed:boolean;
 source:Readonly<{transport:'rest';fullSnapshot:true;deltas:false;cursor:'local_archive_revision';upstreamContinuity:'unknown';transportEpoch:null;replayRetention:null}>;
}>;
export type SnapshotIngress=Readonly<{
 accept:(snapshot:MarketsProjection)=>void;
 setVisible:(visible:boolean)=>void;
 admissionReady:()=>boolean;
 metrics:()=>SnapshotIngressMetrics;
 dispose:()=>void;
}>;

const source=Object.freeze({transport:'rest',fullSnapshot:true,deltas:false,cursor:'local_archive_revision',upstreamContinuity:'unknown',transportEpoch:null,replayRetention:null} as const);
const encoder=new TextEncoder();
function canonical(value:unknown):string {
 if(Array.isArray(value))return '['+value.map(canonical).join(',')+']';
 if(value!==null&&typeof value==='object')return '{'+Object.entries(value).sort(([a],[b])=>a<b?-1:a>b?1:0).map(([key,row])=>JSON.stringify(key)+':'+canonical(row)).join(',')+'}';
 return JSON.stringify(value);
}
function freeze<T>(value:T):T {
 if(value!==null&&typeof value==='object'){for(const row of Object.values(value))freeze(row);Object.freeze(value);}
 return value;
}
function fresh(value:MarketsProjection):boolean {
 return value.freshness==='fresh'&&value.source.healthy&&value.source.reliability==='reliable'&&value.source.error===null&&value.finalized_current&&value.chain_status==='finalized_cache'&&value.context_slot!==null;
}
function boundCapture(input:MarketsProjection):Readonly<{snapshot:MarketsProjection;key:string;bytes:number}> {
 // The generated SDK schema remains the only DTO validator; App passes readMarkets successes.
 const snapshot=freeze(MarketsProjectionSchema.parse(input));
 if(!snapshot.read_only||!snapshot.cache||new Set(snapshot.markets.map(row=>row.market_id)).size!==snapshot.markets.length)throw Error('Projection capability or identity');
 for(const row of snapshot.markets)if(row.original_terms.source_id!==snapshot.source_id||row.original_terms.fixture_id!==snapshot.fixture_id||row.observed&&row.observed.outcome_shares_q64.length!==row.original_terms.k)throw Error('Projection binding');
 const key=canonical(snapshot);
 return {snapshot,key,bytes:encoder.encode(key).length};
}
function nativeConflict(previous:MarketsProjection,next:MarketsProjection):boolean {
 const prior=new Map(previous.markets.map(row=>[row.market_id,row]));
 const comparable=previous.cursor.seq===next.cursor.seq&&previous.context_slot!==null&&previous.context_slot===next.context_slot&&previous.chain_status==='finalized_cache'&&next.chain_status==='finalized_cache';
 for(const row of next.markets){
  const old=prior.get(row.market_id);if(!old)continue;
  // A market identity binds immutable terms even when native-account availability changes.
  if(old.question_key!==row.question_key||old.terms_hash!==row.terms_hash||canonical(old.original_terms)!==canonical(row.original_terms))return true;
  // Missing accounts/unknown slots cannot evidence contradictory native bytes. Archive intent,
  // health and freshness are deliberately excluded from this comparison.
  if(comparable&&old.observed!==null&&row.observed!==null&&canonical(old.observed)!==canonical(row.observed))return true;
 }
 return false;
}

export function createSnapshotIngress(options:SnapshotIngressOptions):SnapshotIngress {
 const requestFrame=options.requestFrame??requestAnimationFrame,cancelFrame=options.cancelFrame??cancelAnimationFrame;
 type Entry=ReturnType<typeof boundCapture>&Readonly<{generation:number}>;
 const queue:Entry[]=[];
 let bytes=0,visible=true,barrier=true,requiresFreshRecovery=false,disposed=false,scheduled=false,generation=0,frame:number|null=null;
 let last:Entry|null=null,pending:Entry|null=null,context:string|null=null,highestSlot:bigint|null=null;
 const counts={received:0,processed:0,accepted:0,duplicates:0,retrograde:0,refused:0,highWater:0,byteHighWater:0,receivedBytes:0,processedBytes:0,acceptedBytes:0,overflow:0,dropped:0,published:0,coalesced:0,resnapshot:0,visibilityChanges:0};
 function cancelDisplay(){if(frame!==null){cancelFrame(frame);frame=null;}pending=null;}
 function clearQueue(){counts.dropped+=queue.length;queue.length=0;bytes=0;}
 function resnapshot(){counts.resnapshot++;options.resnapshot();}
 function invalidate(){generation++;barrier=true;requiresFreshRecovery=true;cancelDisplay();resnapshot();}
 function display(entry:Entry){
  if(!visible||barrier||disposed)return;
  if(pending!==null)counts.coalesced++;
  pending=entry;
  if(frame===null)frame=requestFrame(()=>{
   frame=null;const current=pending;pending=null;
   if(current!==null&&visible&&!barrier&&!disposed){counts.published++;options.publish(current.snapshot);}
  });
 }
 function process(){
  scheduled=false;if(disposed)return;
  while(queue.length){
   const entry=queue.shift()!;bytes-=entry.bytes;counts.processed++;counts.processedBytes+=entry.bytes;
   const value=entry.snapshot,nextContext=canonical([value.schema_version,value.history_class,value.source_id,value.fixture_id]);
   if(context!==null&&context!==nextContext){counts.refused++;invalidate();continue;}
   const slot=value.context_slot===null?null:BigInt(value.context_slot);
   if(last!==null&&(BigInt(value.cursor.seq)<BigInt(last.snapshot.cursor.seq)||slot!==null&&highestSlot!==null&&slot<highestSlot)){counts.retrograde++;continue;}
   if(last!==null&&nativeConflict(last.snapshot,value)){counts.refused++;invalidate();continue;}
   const recovering=barrier&&visible&&entry.generation===generation&&(!requiresFreshRecovery||fresh(value));
   if(last?.key===entry.key){
    counts.duplicates++;
    if(recovering){barrier=false;display(entry);}
    continue;
   }
   context=nextContext;last=entry;if(slot!==null)highestSlot=slot;
   counts.accepted++;counts.acceptedBytes+=entry.bytes;
   if(recovering)barrier=false;
   display(entry);
  }
 }
 function accept(input:MarketsProjection){
  if(disposed)return;
  counts.received++;
  let capture:ReturnType<typeof boundCapture>;
  try{capture=boundCapture(input);}catch{counts.refused++;invalidate();return;}
  counts.receivedBytes+=capture.bytes;
  if(queue.length>=SNAPSHOT_QUEUE_LIMIT||capture.bytes>SNAPSHOT_QUEUE_BYTE_LIMIT-bytes){
   counts.overflow++;clearQueue();counts.dropped++;invalidate();return;
  }
  queue.push({...capture,generation});bytes+=capture.bytes;
  counts.highWater=Math.max(counts.highWater,queue.length);counts.byteHighWater=Math.max(counts.byteHighWater,bytes);
  if(!scheduled){scheduled=true;queueMicrotask(process);}
 }
 function setVisible(next:boolean){
  if(disposed||visible===next)return;
  visible=next;counts.visibilityChanges++;clearQueue();invalidate();
 }
 // Native getChain owns source health, expiry and monetary admission. REST health alone
 // must not disable an otherwise admitted direct purchase when continuity is intact.
 function admissionReady(){return !disposed&&visible&&!barrier&&queue.length===0&&last!==null;}
 function metrics():SnapshotIngressMetrics{return Object.freeze({...counts,depth:queue.length,bytes,visible,barrier,disposed,source});}
 function dispose(){if(disposed)return;disposed=true;generation++;barrier=true;clearQueue();cancelDisplay();last=null;context=null;highestSlot=null;}
 return Object.freeze({accept,setVisible,admissionReady,metrics,dispose});
}
