import {expect,test} from 'vitest';
import type {MarketsProjection} from '@flashpoint/client';
import fixture from '../../../../clients/ts/tests/fixtures/market-projection.json';
import {createSnapshotIngress} from './snapshot-ingress';

function snapshot(seq='1',slot='100'):MarketsProjection {
 const value=structuredClone(fixture) as MarketsProjection;
 value.cursor.seq=seq;value.context_slot=slot;value.freshness='fresh';value.source_age_ms='0';value.finalized_current=true;
 return value;
}
function harness(){
 const frames=new Map<number,FrameRequestCallback>(),published:MarketsProjection[]=[];let id=0,resnapshots=0;
 const ingress=createSnapshotIngress({publish:value=>published.push(value),resnapshot:()=>{resnapshots++;},requestFrame:callback=>{frames.set(++id,callback);return id;},cancelFrame:handle=>{frames.delete(handle);}});
 return {ingress,published,frames,get resnapshots(){return resnapshots;},frame(){const pending=[...frames.values()];frames.clear();pending.forEach(callback=>callback(0));}};
}
const drain=async()=>{await Promise.resolve();};

test('validates FIFO before rendering and allows a full REST revision jump',async()=>{
 const h=harness();h.ingress.accept(snapshot('1'));h.ingress.accept(snapshot('20','102'));h.ingress.accept(snapshot('19','101'));
 expect(h.ingress.admissionReady()).toBe(false);expect(h.ingress.metrics().depth).toBe(3);expect(h.published).toHaveLength(0);
 await drain();expect(h.ingress.metrics()).toMatchObject({received:3,processed:3,accepted:2,retrograde:1,depth:0,highWater:3,coalesced:1});
 expect(h.ingress.admissionReady()).toBe(true);expect(h.frames.size).toBe(1);h.frame();expect(h.published.map(value=>value.cursor.seq)).toEqual(['20']);
 expect(h.ingress.metrics().source).toMatchObject({transport:'rest',fullSnapshot:true,deltas:false,upstreamContinuity:'unknown',cursor:'local_archive_revision'});
});
test('same cursor and slot allow freshness and health changes, while exact duplicates count once',async()=>{
 const h=harness();h.ingress.accept(snapshot());await drain();h.frame();
 const stale=snapshot();stale.freshness='stale';stale.source.healthy=false;stale.source_age_ms='999';
 h.ingress.accept(stale);h.ingress.accept(structuredClone(stale));await drain();h.frame();
 expect(h.ingress.metrics()).toMatchObject({processed:3,accepted:2,duplicates:1,refused:0,published:2});expect(h.published[1]?.freshness).toBe('stale');expect(h.ingress.admissionReady()).toBe(true);
 h.ingress.accept(snapshot());await drain();expect(h.ingress.admissionReady()).toBe(true);
});
test('initial stale REST releases continuity admission while native chain owns monetary admission',async()=>{
 const h=harness(),stale=snapshot();stale.freshness='stale';stale.source.healthy=false;stale.finalized_current=false;
 expect(h.ingress.admissionReady()).toBe(false);h.ingress.accept(stale);await drain();h.frame();
 expect(h.ingress.admissionReady()).toBe(true);expect(h.published[0]?.source.healthy).toBe(false);
});
test('captures and freezes caller bytes before processing and rendering',async()=>{
 const h=harness(),input=snapshot();h.ingress.accept(input);input.cursor.seq='99';input.markets[0]!.observed!.status='void';await drain();h.frame();
 expect(h.published[0]?.cursor.seq).toBe('1');expect(h.published[0]?.markets[0]?.observed?.status).toBe('paused');
 expect(Object.isFrozen(h.published[0])).toBe(true);expect(Object.isFrozen(h.published[0]?.markets[0]?.observed?.outcome_shares_q64)).toBe(true);
});
test('wrong source context cannot replace the pinned projection',async()=>{
 const h=harness();h.ingress.accept(snapshot());await drain();h.frame();
 const wrong=snapshot('2','101');wrong.fixture_id='92';wrong.markets.forEach(row=>{row.original_terms.fixture_id='92';});h.ingress.accept(wrong);await drain();h.frame();
 expect(h.published).toHaveLength(1);expect(h.ingress.metrics()).toMatchObject({refused:1,resnapshot:1,barrier:true});expect(h.ingress.admissionReady()).toBe(false);
});
test('same finalized anchor and slot refuse contradictory comparable native fields',async()=>{
 const h=harness();h.ingress.accept(snapshot());await drain();h.frame();
 const conflict=snapshot();conflict.markets[0]!.observed!.paid_winnings_micro_usdc='1';h.ingress.accept(conflict);await drain();h.frame();
 expect(h.published).toHaveLength(1);expect(h.ingress.metrics()).toMatchObject({refused:1,barrier:true});
 h.ingress.accept(snapshot('2','101'));await drain();h.frame();expect(h.ingress.admissionReady()).toBe(true);
});
test('availability and desired archive state are not native byte conflicts',async()=>{
 const h=harness();const unavailable=snapshot();unavailable.markets[0]!.observed=null;h.ingress.accept(unavailable);await drain();
 const complete=snapshot();complete.markets[0]!.desired_status='paused';h.ingress.accept(complete);await drain();h.frame();
 expect(h.ingress.metrics()).toMatchObject({accepted:2,refused:0});expect(h.published[0]?.markets[0]?.observed).not.toBeNull();
});
test('null slots cannot prove a native conflict and lower known slots remain retrograde',async()=>{
 const h=harness();h.ingress.accept(snapshot());await drain();
 const unknown=snapshot('2');unknown.context_slot=null;unknown.finalized_current=false;unknown.markets[0]!.observed!.paid_winnings_micro_usdc='1';h.ingress.accept(unknown);await drain();
 h.ingress.accept(snapshot('3','99'));await drain();expect(h.ingress.metrics()).toMatchObject({accepted:2,retrograde:1,refused:0});
});
test('duplicate full snapshots may restore a visible resnapshot barrier',async()=>{
 const h=harness();h.ingress.accept(snapshot());await drain();h.frame();h.ingress.setVisible(false);h.ingress.setVisible(true);
 expect(h.ingress.admissionReady()).toBe(false);h.ingress.accept(snapshot());await drain();h.frame();
 expect(h.ingress.metrics()).toMatchObject({duplicates:1,accepted:1,barrier:false,published:2});expect(h.ingress.admissionReady()).toBe(true);
});
test('count overflow drops bounded pending work and requires a fresh full snapshot',async()=>{
 const h=harness();for(let i=0;i<513;i++)h.ingress.accept(snapshot(String(i+1),String(i+100)));
 expect(h.ingress.metrics()).toMatchObject({received:513,highWater:512,overflow:1,depth:0,barrier:true,resnapshot:1,dropped:513});expect(h.ingress.admissionReady()).toBe(false);
 await drain();h.frame();expect(h.published).toHaveLength(0);
 const stale=snapshot('514','700');stale.freshness='stale';h.ingress.accept(stale);await drain();expect(h.ingress.admissionReady()).toBe(false);h.frame();expect(h.published).toHaveLength(0);
 h.ingress.accept(snapshot('515','701'));await drain();h.frame();expect(h.ingress.admissionReady()).toBe(true);expect(h.published[0]?.cursor.seq).toBe('515');
});
test('aggregate byte overflow is bounded before the 512 item limit',async()=>{
 const h=harness(),large=snapshot();large.markets=Array.from({length:400},(_,index)=>({...structuredClone(large.markets[0]!),market_id:index.toString(16).padStart(64,'0')}));
 for(let i=0;i<32&&!h.ingress.metrics().overflow;i++){large.cursor.seq=String(i+1);large.context_slot=String(i+100);h.ingress.accept(large);}
 const metrics=h.ingress.metrics();expect(metrics.overflow).toBe(1);expect(metrics.highWater).toBeLessThan(512);expect(metrics.byteHighWater).toBeLessThanOrEqual(8*1024*1024);expect(metrics.bytes).toBe(0);expect(metrics.receivedBytes).toBeGreaterThan(8*1024*1024);expect(h.resnapshots).toBe(1);
 await drain();h.frame();expect(h.published).toHaveLength(0);
});
test('hidden processing is independent of frames and only visible fresh completion releases admission',async()=>{
 const h=harness();h.ingress.accept(snapshot());await drain();h.ingress.setVisible(false);expect(h.frames.size).toBe(0);expect(h.ingress.admissionReady()).toBe(false);
 h.ingress.accept(snapshot('2','101'));await drain();expect(h.ingress.metrics()).toMatchObject({processed:2,accepted:2,visible:false,barrier:true});h.frame();expect(h.published).toHaveLength(0);
 h.ingress.setVisible(true);expect(h.ingress.admissionReady()).toBe(false);expect(h.resnapshots).toBe(2);
 const stale=snapshot('3','102');stale.freshness='stale';h.ingress.accept(stale);await drain();h.frame();expect(h.published).toHaveLength(0);
 h.ingress.accept(snapshot('4','103'));await drain();h.frame();expect(h.ingress.admissionReady()).toBe(true);expect(h.published[0]?.cursor.seq).toBe('4');expect(h.ingress.metrics().visibilityChanges).toBe(2);
});
test('generated bounds and source binding are refused before asynchronous work',async()=>{
 const h=harness();const invalid=snapshot();invalid.cursor.seq='01';h.ingress.accept(invalid);
 const mismatch=snapshot();mismatch.markets[0]!.original_terms.fixture_id='92';h.ingress.accept(mismatch);
 const duplicate=snapshot();duplicate.markets.push(structuredClone(duplicate.markets[0]!));h.ingress.accept(duplicate);
 await drain();expect(h.ingress.metrics()).toMatchObject({received:3,refused:3,processed:0,depth:0});expect(h.ingress.admissionReady()).toBe(false);
});
test('dispose cancels frames and queued work without publishing or refetching',async()=>{
 const h=harness();h.ingress.accept(snapshot());await drain();h.ingress.accept(snapshot('2','101'));h.ingress.dispose();h.ingress.dispose();h.ingress.setVisible(false);h.ingress.accept(snapshot('3','102'));await drain();h.frame();
 expect(h.frames.size).toBe(0);expect(h.published).toHaveLength(0);expect(h.resnapshots).toBe(0);expect(h.ingress.metrics()).toMatchObject({disposed:true,depth:0,bytes:0,received:2,processed:1,dropped:1});expect(h.ingress.admissionReady()).toBe(false);
});
test('new query-context owner admits independent archive revision without claiming transport epoch or retention',async()=>{
 const old=harness();old.ingress.accept(snapshot('100','200'));await drain();old.ingress.dispose();
 const next=harness(),different=snapshot();different.fixture_id='92';different.markets.forEach(row=>{row.original_terms.fixture_id='92';});next.ingress.accept(different);await drain();next.frame();
 expect(next.published[0]?.fixture_id).toBe('92');expect(next.ingress.metrics()).toMatchObject({accepted:1,retrograde:0,source:{transportEpoch:null,replayRetention:null,upstreamContinuity:'unknown'}});
});
