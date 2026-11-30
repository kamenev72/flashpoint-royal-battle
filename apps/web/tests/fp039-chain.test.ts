import {beforeAll,describe,expect,it} from 'vitest';
import {webcrypto} from 'node:crypto';
import type {MarketsProjection} from '@flashpoint/client';
import base from '../e2e/fixtures/fp020-public.json';
import {createTimelineState,type TimelineState} from '../e2e/fixtures/fp039-timeline';
import {estimatePayout} from '../src/purchases/payout-estimate';
import {modelStateKey} from '../src/purchases/model-ticket';
import type {MatchTimeControl,TimeSnapshot} from '../src/markets/time-control';
const modules=import.meta.glob('../e2e/fixtures/fp039-*.ts');
async function owner<T>(name:string):Promise<T>{const load=modules[`../e2e/fixtures/fp039-${name}.ts`];expect(load,`U8 ${name} owner is missing`).toBeTypeOf('function');return await load() as T;}
beforeAll(()=>{Object.defineProperty(globalThis,'crypto',{value:webcrypto,configurable:true});});
const draft={outcome:0,gross:25000000n,toleranceBps:200,referrer:null};
async function fixture(options:Readonly<{confirm?:()=>Promise<boolean>;mismatch?:boolean}>={}){
 const [{createEnginePort},{buildModelSeed},chain,constants]=await Promise.all([owner<typeof import('../e2e/fixtures/fp039-engine-port')>('engine-port'),owner<typeof import('../e2e/fixtures/fp039-seed')>('seed'),owner<typeof import('../e2e/fixtures/fp039-chain')>('chain'),owner<typeof import('../e2e/fixtures/fp039-constants')>('constants')]);
 const state=await createTimelineState({flows:{}}),nativePort=createEnginePort(state),seed=await buildModelSeed(base as MarketsProjection,state);
 let previewCalls=0,promptCalls=0,entryEmits=0,contextSlot=101n;
 const port={...nativePort,preview:(request:Parameters<typeof nativePort.preview>[0])=>{previewCalls++;return nativePort.preview(request);},commit:(request:Parameters<typeof nativePort.commit>[0],expectation:Parameters<typeof nativePort.commit>[1])=>nativePort.commit(request,options.mismatch?{...expectation,shares:expectation.shares+1n}:expectation)};
 let snapshot:TimeSnapshot;
 const move=(minute:number,sub?:'pre'|'post')=>{const current=port.current(),at=current.stops[current.stopAt(minute,sub)],match=current.match(at.index);snapshot=Object.freeze({minute:at.minute,sub:at.sub,committed:at,period:match.period,score:match.score,varActive:match.varActive,dragging:false,playing:false,held:false,follow:true,speed:1,selectedMarketId:seed.ids.get('eq-arg-h1')!,projectionSeq:'101'});};
 move(30);
 const control:MatchTimeControl={subscribe:()=>()=>{},getSnapshot:()=>snapshot,getMoments:()=>[],getEntries:()=>({revision:port.current().revision,entries:port.current().entries.map(e=>({id:e.id,marketId:seed.ids.get(e.market)!,outcome:e.outcome,at:port.current().stops[e.stop],grossMicro:e.grossMicro,sharesQ64:e.fill.shares,curvePriceQ64:e.fill.preP}))}),markets:seed.markets,kickoffUnix:constants.KICKOFF_UNIX,evidence:constants.EVIDENCE,seek:(m,o)=>{if(!snapshot.held)move(m,o.sub);},stepMoment:()=>{},play:()=>{},pause:()=>{},setSpeed:()=>{},setFollow:()=>{},selectMarket:()=>false,resetEntries:()=>{},setHold:held=>{snapshot=Object.freeze({...snapshot,held,playing:held?false:snapshot.playing});}};
 const journal=chain.createModelJournal(),runtime=chain.createModelPurchaseRuntime({port,seed,control,journal,wallet:{confirm:async()=>{promptCalls++;return options.confirm?options.confirm():true;}},sessionExpiresAt:Date.now()+43200000,now:()=>Date.now(),onEntry:()=>{entryEmits++;},contextSlot:()=>contextSlot});
 const terms=seed.terms.get('eq-arg-h1')!,scope='buy-'+constants.WALLET+'-'+terms.marketId;
 return {state,port,seed,control,journal,runtime,terms,scope,move,setContextSlot:(next:bigint)=>{contextSlot=next;},setFlags:(patch:Partial<TimeSnapshot>)=>{snapshot=Object.freeze({...snapshot,...patch});},counts:()=>({previewCalls,promptCalls,entryEmits})};
}
describe('FP039 chain: synthetic MODEL authority and atomic money controls',()=>{
 it('atomic_port_fill_mismatch_leaves_the_exact_timeline_unchanged',async()=>{
  const {createEnginePort}=await owner<typeof import('../e2e/fixtures/fp039-engine-port')>('engine-port'),state=await createTimelineState({flows:{}}),port=createEnginePort(state),request={market:'eq-arg-h1',outcome:0,grossMicro:25000000n,stop:state.stopAt(30),id:'atomic-entry'},fill=port.preview(request);
  expect(()=>port.commit(request,{shares:fill.shares+1n,fee:fill.fee,net:fill.net})).toThrow();expect(port.current()).toBe(state);expect(port.current().entries).toHaveLength(0);
  const entry=port.commit(request,{shares:fill.shares,fee:fill.fee,net:fill.net});expect(entry.id).toBe('atomic-entry');expect(port.current().revision).toBe(1);expect(port.current().entries).toHaveLength(1);
  const before=port.current();expect(()=>port.commit(request,{shares:fill.shares,fee:fill.fee,net:fill.net})).toThrow();expect(port.current()).toBe(before);expect(port.reset().entries).toHaveLength(0);expect(port.current().revision).toBe(2);
 });
 it('quote_refuses_outside_rest_and_bounds',async()=>{
  const f=await fixture(),chain=await f.runtime.getChain(f.terms);
  for(const patch of [{dragging:true},{held:true}]){f.setFlags(patch);await expect(f.runtime.quote(draft,chain)).rejects.toThrow('Stale');f.setFlags({dragging:false,playing:false,held:false});}
  for(const gross of [0n,-1n,10000000001n])await expect(f.runtime.quote({...draft,gross},chain)).rejects.toThrow('MODEL buys are 1–10,000 TEST USDC');
  for(const changed of [{...draft,outcome:-1},{...draft,outcome:1.5},{...draft,toleranceBps:-1},{...draft,toleranceBps:10001}])await expect(f.runtime.quote(changed,chain)).rejects.toThrow();
  f.move(31);await expect(f.runtime.quote(draft,chain)).rejects.toThrow('Stale');f.move(38);const closed=await f.runtime.getChain(f.terms);await expect(f.runtime.quote(draft,closed)).rejects.toThrow('Stale');expect(f.counts().previewCalls).toBe(0);
  // Operator 2026-10-25: Play alone does not refuse a quote at the minute on screen.
  f.move(30);f.setFlags({playing:true});expect((await f.runtime.quote(draft,await f.runtime.getChain(f.terms))).review.modelStateKey).toBe('30#0');
 });
 it('quote_accepts_both_closed_bounds_but_refuses_a_33rd_entry_without_preview',async()=>{
  const f=await fixture();let chain=await f.runtime.getChain(f.terms);
  for(const gross of [1000000n,10000000000n])expect((await f.runtime.quote({...draft,gross},chain)).review.gross).toBe(gross);
  for(let i=0;i<32;i++){const req={market:'eq-arg-h1',outcome:0,grossMicro:1000000n,stop:f.port.current().stopAt(30),id:'limit-'+i},fill=f.port.preview(req);f.port.commit(req,{shares:fill.shares,fee:fill.fee,net:fill.net});}
  chain=await f.runtime.getChain(f.terms);const calls=f.counts().previewCalls;await expect(f.runtime.quote(draft,chain)).rejects.toThrow('MODEL limit: 32 buys');expect(f.counts().previewCalls).toBe(calls);
 });
 it('chain_is_frozen_per_model_key_and_quotes_use_the_committed_engine_fill',async()=>{
  const f=await fixture(),chain=await f.runtime.getChain(f.terms);expect(await f.runtime.getChain(f.terms)).toBe(chain);expect(Object.isFrozen(chain)).toBe(true);expect(chain.economics).toBe(f.port.current().market('eq-arg-h1',f.port.current().stopAt(30)));expect([chain.status,chain.epoch,chain.contextSlot]).toEqual([0,1,101n]);
  const fill=f.port.current().previewBuy({market:'eq-arg-h1',outcome:0,grossMicro:draft.gross,stop:f.port.current().stopAt(30)}),quoted=await f.runtime.quote(draft,chain),estimate=estimatePayout({gross:draft.gross,prev:fill.prevShares,preP:fill.preP,event:fill});
  expect(quoted.review.quotedShares).toBe(fill.shares);expect(quoted.review.fee+quoted.review.net).toBe(draft.gross);expect(quoted.review.minShares).toBe(fill.shares*9800n/10000n);for(const [key,value] of Object.entries(estimate))expect(quoted.review[key as keyof typeof estimate]).toBe(value);
  expect([quoted.review.asOf,quoted.review.network,quoted.review.mint,quoted.review.modelStateKey]).toEqual(['MODEL · 30′','MODEL · simulated','TEST USDC','30#0']);
  const repeated=await f.runtime.quote(draft,chain);expect(repeated.review.fingerprint).toBe(quoted.review.fingerprint);f.move(31);const next=await f.runtime.quote(draft,await f.runtime.getChain(f.terms));expect(next.review.fingerprint).not.toBe(quoted.review.fingerprint);
  await expect(f.runtime.getChain({...f.terms,marketId:'a'.repeat(64)})).rejects.toThrow();await expect(f.runtime.getChain({...f.terms,termsHash:'b'.repeat(64)})).rejects.toThrow();f.move(10);await expect(f.runtime.getChain(f.terms)).rejects.toThrow();
 });
 it('revisiting the same MODEL stop after a newer projection uses its current context slot',async()=>{
  const f=await fixture(),first=await f.runtime.getChain(f.terms);expect(first.contextSlot).toBe(101n);
  f.move(90,'post');f.setContextSlot(111n);expect((await f.runtime.getChain(f.terms)).contextSlot).toBe(111n);
  f.move(30);f.setContextSlot(112n);const replayed=await f.runtime.getChain(f.terms);
  expect(replayed).not.toBe(first);expect(replayed.contextSlot).toBe(112n);
  f.setContextSlot(-1n);await expect(f.runtime.getChain(f.terms)).rejects.toThrow('MODEL projection slot unavailable');
 });
 // Operator 2026-10-25: sub-minute ticks re-price the market; a quote for a stale tick never reaches the wallet, and a
 // confirmed buy lands on the tick it was quoted on.
 it('quotes and buys are keyed on the sub-minute tick',async()=>{
  const f=await fixture();f.setFlags({tick:3,playing:true});const chain=await f.runtime.getChain(f.terms),stop=f.port.current().stopAt(30);
  expect(chain.modelStateKey).toBe('30.3#0');expect(chain.economics).toBe(f.port.current().market('eq-arg-h1',stop,3));
  const quoted=await f.runtime.quote(draft,chain);expect(quoted.review.modelStateKey).toBe('30.3#0');
  f.setFlags({tick:4});await expect(f.runtime.quote(draft,chain)).rejects.toThrow('Stale');await expect(f.runtime.submit('tick-stale',f.scope,quoted.prepared)).rejects.toThrow('Stale');
  expect(f.counts().promptCalls).toBe(0);expect(f.port.current().entries).toHaveLength(0);
  const fresh=await f.runtime.quote(draft,await f.runtime.getChain(f.terms));expect(fresh.review.modelStateKey).toBe('30.4#0');
  await f.runtime.submit('tick-fresh',f.scope,fresh.prepared);expect(f.port.current().entries.map(e=>[e.id,e.stop,e.tick])).toEqual([['tick-fresh',stop,4]]);
 });
 it('submit_refuses_before_wallet_prompt',async()=>{
  const f=await fixture(),quoted=await f.runtime.quote(draft,await f.runtime.getChain(f.terms));
  await expect(f.runtime.submit('entry-id','wrong-scope',quoted.prepared)).rejects.toThrow();await expect(f.runtime.submit('bad_id',f.scope,quoted.prepared)).rejects.toThrow();await expect(f.runtime.submit('entry-id',f.scope,{...quoted.prepared,messageSha256:'a'.repeat(64)})).rejects.toThrow();
  for(const patch of [{dragging:true},{held:true}]){f.setFlags(patch);await expect(f.runtime.submit('entry-id',f.scope,quoted.prepared)).rejects.toThrow();f.setFlags({dragging:false,playing:false,held:false});}
  f.move(31);await expect(f.runtime.submit('entry-id',f.scope,quoted.prepared)).rejects.toThrow();f.move(30);f.port.reset();await expect(f.runtime.submit('entry-id',f.scope,quoted.prepared)).rejects.toThrow();expect(f.counts().promptCalls).toBe(0);expect(f.port.current().entries).toHaveLength(0);expect(f.journal.rows()).toHaveLength(0);
 });
 it('submit_sets_held_before_first_await_and_rechecks_after_confirm',async()=>{
  let confirm!:(yes:boolean)=>void;const f=await fixture({confirm:()=>new Promise(resolve=>{confirm=resolve;})}),q=await f.runtime.quote(draft,await f.runtime.getChain(f.terms)),pending=f.runtime.submit('held-race',f.scope,q.prepared);
  expect(f.control.getSnapshot().held).toBe(true);f.control.seek(60,{phase:'commit'});expect(f.control.getSnapshot().committed.minute).toBe(30);f.port.reset();confirm(true);await expect(pending).rejects.toThrow();expect(f.port.current().entries).toHaveLength(0);expect(f.journal.rows()).toHaveLength(0);expect(f.control.getSnapshot().held).toBe(false);
 });
 it('buy_is_frozen_at_the_quoted_minute_while_the_replay_keeps_playing',async()=>{
  // Operator 2026-10-25: Buy never pauses the replay. The quote is for the minute on screen when Buy is pressed; the
  // replay may advance (and invalidate quotes) while the wallet is open, and the entry lands at the quoted stop and price.
  let confirm!:(yes:boolean)=>void;const f=await fixture({confirm:()=>new Promise(resolve=>{confirm=resolve;})});f.setFlags({playing:true});
  const q=await f.runtime.quote(draft,await f.runtime.getChain(f.terms)),pending=f.runtime.submit('frozen-entry',f.scope,q.prepared);
  f.move(33);f.setFlags({playing:true});f.runtime.invalidate();confirm(true);const record=await pending;
  const entry=f.port.current().entries[0]!;expect(record.id).toBe('frozen-entry');expect(f.port.current().stops[entry.stop]!.minute).toBe(30);expect(entry.fill.shares).toBe(q.review.quotedShares);expect(entry.fill.fee).toBe(q.review.fee);
  expect(f.journal.rows()).toHaveLength(1);expect(f.control.getSnapshot().held).toBe(false);
 });
 it('a quote for a minute no longer on screen never reaches the wallet',async()=>{
  const f=await fixture();f.setFlags({playing:true});const q=await f.runtime.quote(draft,await f.runtime.getChain(f.terms));f.move(31);f.setFlags({playing:true});
  await expect(f.runtime.submit('stale-entry',f.scope,q.prepared)).rejects.toThrow('Stale');expect(f.counts().promptCalls).toBe(0);expect(f.port.current().entries).toHaveLength(0);
 });
 it('submit_fill_mismatch_or_cancel_adds_nothing',async()=>{
  for(const option of [{confirm:async()=>false},{mismatch:true}]){const f=await fixture(option),q=await f.runtime.quote(draft,await f.runtime.getChain(f.terms)),before=f.port.current();await expect(f.runtime.submit('cancel-mismatch',f.scope,q.prepared)).rejects.toThrow();expect(f.port.current()).toBe(before);expect(f.journal.rows()).toHaveLength(0);expect(f.control.getSnapshot().held).toBe(false);expect(f.counts().entryEmits).toBe(0);}
 });
 it('successful_submit_has_one_journal_id_one_entry_and_one_revision',async()=>{
  const f=await fixture(),q=await f.runtime.quote(draft,await f.runtime.getChain(f.terms)),record=await f.runtime.submit('accepted-entry',f.scope,q.prepared),entry=f.port.current().entries[0];
  expect(entry.id).toBe(record.id);expect(entry.fill.shares).toBe(q.review.quotedShares);expect(entry.fill.fee).toBe(q.review.fee);expect(entry.fill.net).toBe(q.review.net);expect(f.port.current().revision).toBe(1);expect(record.state).toBe('finalized');expect(JSON.parse(record.packet!)).toEqual({simulated:true});expect(f.journal.rows()).toHaveLength(1);expect(f.counts()).toEqual({previewCalls:1,promptCalls:1,entryEmits:1});expect(modelStateKey(f.control.getSnapshot().committed.minute,f.control.getSnapshot().committed.sub,f.port.current().revision)).toBe('30#1');
  await expect(f.runtime.submit('accepted-entry',f.scope,q.prepared)).rejects.toThrow();expect(f.counts().promptCalls).toBe(1);expect(f.port.current().entries).toHaveLength(1);
 });
});
