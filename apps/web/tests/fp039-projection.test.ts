import {beforeAll,describe,expect,it} from 'vitest';
import {webcrypto} from 'node:crypto';
import {MarketsProjectionSchema,readMarkets,type MarketsProjection} from '@flashpoint/client';
import base from '../e2e/fixtures/fp020-public.json';
import {createTimelineState,type TimelineState} from '../e2e/fixtures/fp039-timeline';
const modules=import.meta.glob('../e2e/fixtures/fp039-*.ts');
async function owners(){const names=['seed','projection'] as const;const loaded=await Promise.all(names.map(async name=>{const load=modules[`../e2e/fixtures/fp039-${name}.ts`];expect(load,`U8 ${name} owner is missing`).toBeTypeOf('function');return load();}));return {seed:loaded[0] as typeof import('../e2e/fixtures/fp039-seed'),projection:loaded[1] as typeof import('../e2e/fixtures/fp039-projection')};}
let state:TimelineState;
beforeAll(async()=>{Object.defineProperty(globalThis,'crypto',{value:webcrypto,configurable:true});state=await createTimelineState();});
describe('FP039 projection over the real 99 stops',()=>{
 it('parses every stop, exposes born markets only and has ten snapshots including the initial snapshot',async()=>{
  const {seed:{buildModelSeed},projection:{buildProjectionContent,createProjectionPusher}}=await owners(),seed=await buildModelSeed(base as MarketsProjection,state),writes:MarketsProjection[]=[];
  const pusher=createProjectionPusher(p=>writes.push(p));
  pusher.pushIfChanged(state.stops[0],buildProjectionContent(seed,state,0));const initial=writes.length;
  for(const stop of state.stops){pusher.pushIfChanged(stop,buildProjectionContent(seed,state,stop.index));const p=MarketsProjectionSchema.parse(pusher.current());expect(p.markets.map(row=>row.market_id)).toEqual(state.existing(stop.index).map(key=>seed.ids.get(key)));expect(p.source).toEqual({reliability:'reliable',healthy:true,error:null});expect(p.match!.healthy).toBe(state.match(stop.index).healthy);expect([p.freshness,p.finalized_current,p.history_class,p.source_age_ms,p.chain_status]).toEqual(['fresh',true,'local_archive','0','finalized_cache']);}
  const observedChanges=writes.map(p=>({seq:p.cursor.seq,period:p.match!.period,score:p.match!.score,varActive:p.match!.var_active,healthy:p.match!.healthy,markets:p.markets.map(row=>({id:state.keyOf(row.market_id),status:row.observed!.status,epoch:row.observed!.epoch,lifecycle:row.observed!.lifecycle_seq,event:row.observed!.event_seq,pending:row.pending_outcome.kind}))}));
  const trace=JSON.stringify({initial,walkStops:state.stops.length,keys:pusher.pushes().map(p=>p.key),observedChanges});
  expect(initial,trace).toBe(1);expect(writes.length,trace).toBe(10);expect(writes.length-initial,trace).toBe(9);
  expect(pusher.pushes().map(p=>p.key)).toEqual(['0-','0+','12+','38+','45+','46','68+','88+','89+','90+']);
  expect(writes.map(p=>BigInt(p.cursor.seq))).toEqual(writes.map((_p,index)=>101n+BigInt(index)));
  const read=await readMarkets('http://127.0.0.1:9911',{fetch:async()=>Response.json(pusher.current())});/* operator 2026-10-14: main match-winner market for the demo; operator 2026-10-14 round 2: + lead-ft */expect(read.markets).toHaveLength(6);
 });
 it('maps lifecycle snapshots rather than buy counters or current supplies',async()=>{
  const {seed:{buildModelSeed},projection:{buildProjectionContent}}=await owners(),seed=await buildModelSeed(base as MarketsProjection,state),stop=state.stopAt(35),key='eq-arg-h1',m=state.market(key,stop),p=buildProjectionContent(seed,state,stop),row=p.markets.find(r=>r.market_id===seed.ids.get(key))!;
  expect(row.observed!.event_seq).toBe(String(m.lifecycleEventSeq));expect(row.observed!.outcome_shares_q64).toEqual(m.lifecycleSupplyQ64.map(String));expect(row.observed!.event_seq).not.toBe(String(m.eventSeq));
  expect(row.observed!.paid_winnings_micro_usdc).toBe('0');expect(row.observed!.paid_cashback_micro_usdc).toBe('0');expect(row.observed!.paid_refunds_micro_usdc).toBe('0');expect(row.price_q64).toBeNull();
  const terminal=buildProjectionContent(seed,state,state.stopAt(45,'post')).markets.find(r=>r.market_id===seed.ids.get(key))!;expect(terminal.observed!.status).toBe('resolved');expect(terminal.observed!.winning_outcome).toBe(0);expect(terminal.pending_outcome.kind).toBe('winner');
 });
 it('content key ignores clock/context/cursor but includes score, pause reason and lifecycle',async()=>{
  const {seed:{buildModelSeed},projection:{buildProjectionContent,contentKey}}=await owners(),seed=await buildModelSeed(base as MarketsProjection,state),a=buildProjectionContent(seed,state,state.stopAt(30)),b=buildProjectionContent(seed,state,state.stopAt(31));
  expect(contentKey(a)).toBe(contentKey(b));expect(contentKey({...a,match:{...a.match!,clock_ms:'123456'},cursor:{seq:'999'},context_slot:'999'})).toBe(contentKey(a));
  expect(contentKey(buildProjectionContent(seed,state,state.stopAt(88,'post')))).not.toBe(contentKey(buildProjectionContent(seed,state,state.stopAt(89,'post'))));
 });
 it('deduplicates forward/backward pushes and uses strictly monotonic snapshot sequence',async()=>{
  const {seed:{buildModelSeed},projection:{buildProjectionContent,createProjectionPusher}}=await owners(),seed=await buildModelSeed(base as MarketsProjection,state),writes:MarketsProjection[]=[],pusher=createProjectionPusher(p=>writes.push(p));
  for(const minute of [30,31,38,30])pusher.pushIfChanged(state.stops[state.stopAt(minute)],buildProjectionContent(seed,state,state.stopAt(minute)));
  expect(writes.map(p=>p.cursor.seq)).toEqual(['101','102','103']);expect(writes.every(p=>p.context_slot===p.cursor.seq)).toBe(true);expect(pusher.current().match!.clock_ms).toBe('1800000');expect(pusher.pushes().map(p=>p.key)).toEqual(['30','38+','30']);
 });
 it('entry and reset produce at most one push and never a forced content nonce',async()=>{
  const {seed:{buildModelSeed},projection:{buildProjectionContent,createProjectionPusher,contentKey}}=await owners(),seed=await buildModelSeed(base as MarketsProjection,state),stop=state.stopAt(30),writes:MarketsProjection[]=[],pusher=createProjectionPusher(p=>writes.push(p));
  const before=buildProjectionContent(seed,state,stop);pusher.pushIfChanged(state.stops[stop],before);
  const changed=state.withEntry({market:'eq-arg-h1',outcome:0,grossMicro:25000000n,stop,id:'projection-entry'}).state,after=buildProjectionContent(seed,changed,stop);
  expect(contentKey(after)).toBe(contentKey(before));expect(pusher.pushIfChanged(changed.stops[stop],after)).toBe(false);
  const reset=changed.withoutEntries();expect(pusher.pushIfChanged(reset.stops[stop],buildProjectionContent(seed,reset,stop))).toBe(false);expect(writes).toHaveLength(1);
 });
});
