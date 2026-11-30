import {afterEach,beforeAll,describe,expect,it,vi} from 'vitest';
import {webcrypto} from 'node:crypto';
import {QueryObserver,focusManager,onlineManager} from '@tanstack/react-query';
import {readMarkets,type AnalyticsPositionRow,type MarketsProjection} from '@flashpoint/client';
import type {MarketAnalyticsData} from '../src/api/market-queries';
import base from '../e2e/fixtures/fp020-public.json';
import {createTimelineState,type TimelineState} from '../e2e/fixtures/fp039-timeline';

const modules=import.meta.glob('../e2e/fixtures/fp039-*.ts');
async function owner<T>(name:string):Promise<T>{const load=modules[`../e2e/fixtures/fp039-${name}.ts`];expect(load,`U9 ${name} owner is missing`).toBeTypeOf('function');return await load() as T;}
let baseline:TimelineState;
const disposers:Array<()=>void>=[];
beforeAll(async()=>{Object.defineProperty(globalThis,'crypto',{value:webcrypto,configurable:true});baseline=await createTimelineState();});
afterEach(()=>{for(const dispose of disposers.splice(0))dispose();vi.restoreAllMocks();});
async function fixture(minute=30,marketsEndpoint='http://127.0.0.1:4180'){
 const [{createBridge}, {createEnginePort},{buildModelSeed},constants]=await Promise.all([owner<typeof import('../e2e/fixtures/fp039-bridge')>('bridge'),owner<typeof import('../e2e/fixtures/fp039-engine-port')>('engine-port'),owner<typeof import('../e2e/fixtures/fp039-seed')>('seed'),owner<typeof import('../e2e/fixtures/fp039-constants')>('constants')]);
 const port=createEnginePort(baseline),seed=await buildModelSeed(base as MarketsProjection,baseline),frames=new Map<number,FrameRequestCallback>();let next=1,time=Date.UTC(2026,9,13,12,0);
 const bridge=createBridge({port,seed,marketsEndpoint,initial:baseline.stops[baseline.stopAt(minute,minute===0?'pre':undefined)],now:()=>time,raf:run=>{const id=next++;frames.set(id,run);return id;},caf:id=>{frames.delete(id);}});
 disposers.push(bridge.dispose);
 const terms=seed.terms.get('eq-arg-h1')!,scope='buy-'+constants.WALLET+'-'+terms.marketId;
 const frame=async()=>{time+=16;const work=[...frames];frames.clear();for(const [,run] of work)run(time);await Promise.resolve();};
 const quote=async()=>bridge.runtime.quote({outcome:0,gross:25000000n,toleranceBps:200,referrer:null},await bridge.runtime.getChain(terms));
 const begin=async(id='bridge-entry')=>{const q=await quote();return {pending:bridge.runtime.submit(id,scope,q.prepared),q};};
 return {bridge,port,seed,scope,terms,frame,quote,begin,id:(key:string)=>seed.ids.get(key)!};
}

describe('FP039 bridge commits, local authority and durable MODEL state',()=>{
 it('public MODEL refetches use the latest canonical projection without calling the live reader',async()=>{
  const endpoint='https://ffflash.trade',f=await fixture(30,endpoint),client=f.bridge.client,key=['markets',endpoint],fetch=vi.spyOn(globalThis,'fetch').mockRejectedValue(Error('Network is forbidden'));
  const {pending}=await f.begin('refetch-entry');f.bridge.resolveWallet(true);await pending;f.bridge.control.seek(38,{phase:'commit'});
  const projection=f.bridge.projected(),state=f.bridge.control.getSnapshot(),entries=f.port.current().entries,journal=f.bridge.port.journal();
  await expect(client.fetchQuery({queryKey:key,queryFn:()=>readMarkets(endpoint),staleTime:0})).resolves.toBe(projection);
  await client.refetchQueries({queryKey:key,exact:true});
  expect(client.getQueryData(key)).toBe(projection);expect(client.getQueryState(key)?.status).toBe('success');expect(f.bridge.control.getSnapshot()).toBe(state);expect(f.port.current().entries).toBe(entries);expect(f.bridge.port.journal()).toEqual(journal);expect(fetch).not.toHaveBeenCalled();
  // The MODEL override is exact; foreign endpoint keys retain SDK admission errors.
  const other='https://foreign.invalid';await expect(client.fetchQuery({queryKey:['markets',other],queryFn:()=>readMarkets(other)})).rejects.toThrow('Exact literal localhost API required');expect(fetch).not.toHaveBeenCalled();
 });
 it('mounted MODEL observers survive invalidation, reconnect, focus and remount with the same cursor',async()=>{
  const endpoint='https://ffflash.trade',f=await fixture(30,endpoint),client=f.bridge.client,key=['markets',endpoint],fetch=vi.spyOn(globalThis,'fetch').mockRejectedValue(Error('Network is forbidden'));
  const options={queryKey:key,queryFn:()=>readMarkets(endpoint),staleTime:0,gcTime:0,refetchInterval:1,refetchOnMount:'always' as const,refetchOnWindowFocus:'always' as const,refetchOnReconnect:'always' as const};
  const observer=new QueryObserver(client,options);let unsubscribe=observer.subscribe(()=>{});client.mount();
  try{
   await client.invalidateQueries({queryKey:key,exact:true});expect(observer.getCurrentResult().status).toBe('success');
   focusManager.setFocused(false);onlineManager.setOnline(false);onlineManager.setOnline(true);focusManager.setFocused(true);await Promise.resolve();
   unsubscribe();unsubscribe=new QueryObserver(client,options).subscribe(()=>{});await Promise.resolve();
   expect(client.getQueryState(key)?.status).toBe('success');expect(client.getQueryData(key)).toBe(f.bridge.projected());expect(f.bridge.port.pushes()).toHaveLength(1);expect(fetch).not.toHaveBeenCalled();
  }finally{unsubscribe();client.unmount();focusManager.setFocused(undefined);onlineManager.setOnline(true);}
 });
 it('MODEL read failures stay visible and do not fall back to another data source',async()=>{
  const f=await fixture(),{createModelQueryClient}=await owner<typeof import('../e2e/fixtures/fp039-query-client')>('query-client'),endpoint='https://ffflash.trade',fallback=vi.fn(async()=>f.bridge.projected()),fetch=vi.spyOn(globalThis,'fetch').mockRejectedValue(Error('Network is forbidden'));
  const client=createModelQueryClient({marketsEndpoint:endpoint,marketsFor:()=>{throw Error('MODEL projection unavailable');},analyticsFor:()=>{throw Error('Not requested');}});
  try{await expect(client.fetchQuery({queryKey:['markets',endpoint],queryFn:fallback})).rejects.toThrow('MODEL projection unavailable');expect(client.getQueryState(['markets',endpoint])?.status).toBe('error');expect(fallback).not.toHaveBeenCalled();expect(fetch).not.toHaveBeenCalled();}finally{client.clear();}
 });
 it('boot prefills the projection and analytics at the actual initial committed stop',async()=>{
  const f=await fixture(30),p=f.bridge.projected();expect(f.bridge.client.getQueryData(['markets','http://127.0.0.1:4180'])).toBe(p);expect(f.bridge.control.getSnapshot().committed).toBe(f.port.current().stops[f.port.current().stopAt(30)]);/* operator 2026-10-14: main match-winner market for the demo */expect(p.markets.map(row=>row.market_id)).toEqual([f.id('mw-ft'),f.id('eq-arg-h1'),f.id('ng-h1')]);expect(f.bridge.port.state().committed.minute).toBe(30);
  const selected=f.bridge.control.getSnapshot().selectedMarketId,cached=f.bridge.client.getQueryCache().findAll({queryKey:['market-analytics']});expect(selected).not.toBeNull();expect(cached.map(q=>q.queryKey[2])).toEqual([selected]);expect(cached[0]!.state.data).toBe(f.bridge.port.analyticsAt(selected!));
 });
 it('refreshes only the selected market before listeners on A to B to A and Follow',async()=>{
  const f=await fixture(30),client=f.bridge.client,A=f.id('eq-arg-h1'),B=f.id('mw-ft');f.bridge.control.setFollow(false);expect(f.bridge.control.selectMarket(A)).toBe(true);
  const keyA=['market-analytics','http://127.0.0.1:9911',A],cachedA=client.getQueryCache().findAll({queryKey:keyA})[0]!.state.data;
  expect(f.bridge.control.selectMarket(B)).toBe(true);const keyB=['market-analytics','http://127.0.0.1:9911',B],cachedB=client.getQueryCache().findAll({queryKey:keyB})[0]!.state.data;
  f.bridge.control.seek(31,{phase:'commit'});expect(client.getQueryCache().findAll({queryKey:keyA})[0]!.state.data).toBe(cachedA);expect(client.getQueryCache().findAll({queryKey:keyB})[0]!.state.data).not.toBe(cachedB);
  const heard:string[]=[];f.bridge.control.subscribe(()=>{const selected=f.bridge.control.getSnapshot().selectedMarketId;if(selected){heard.push(selected);expect(client.getQueryCache().findAll({queryKey:['market-analytics','http://127.0.0.1:9911',selected]})[0]!.state.data).toBe(f.bridge.port.analyticsAt(selected));}});
  expect(f.bridge.control.selectMarket(A)).toBe(true);expect(heard).toEqual([A]);expect(client.getQueryCache().findAll({queryKey:keyA})[0]!.state.data).toBe(f.bridge.port.analyticsAt(A));
  f.bridge.control.setFollow(true);f.bridge.control.seek(70,{phase:'commit'});const followed=f.bridge.control.getSnapshot().selectedMarketId!;expect(heard.at(-1)).toBe(followed);expect(client.getQueryCache().findAll({queryKey:['market-analytics','http://127.0.0.1:9911',followed]})[0]!.state.data).toBe(f.bridge.port.analyticsAt(followed));
 });
 it('refreshes every visited selected outcome but rejects foreign analytics identities',async()=>{
  const f=await fixture(30),client=f.bridge.client,A=f.id('eq-arg-h1'),baseKey=f.bridge.client.getQueryCache().findAll({queryKey:['market-analytics','http://127.0.0.1:9911',A]})[0]!.queryKey,stale=f.bridge.port.analyticsAt(A);
  f.bridge.control.setFollow(false);expect(f.bridge.control.selectMarket(A)).toBe(true);
  const alternate=[...baseKey];alternate[5]=1;client.setQueryData(alternate,stale);
  const wrongEndpoint=[...baseKey];wrongEndpoint[1]='http://127.0.0.1:9912';
  const disabledEndpoint=[...baseKey];disabledEndpoint[1]=null;
  const wrongTerms=[...baseKey];wrongTerms[3]='0'.repeat(64);
  const wrongOutcomes=[...baseKey];wrongOutcomes[4]=[1,0];
  const wrongSelectedOutcome=[...baseKey];wrongSelectedOutcome[5]=7;
  const wrongGenesis=[...baseKey];wrongGenesis[6]='foreign-genesis';
  const foreign=[wrongEndpoint,disabledEndpoint,wrongTerms,wrongOutcomes,wrongSelectedOutcome,wrongGenesis];for(const key of foreign)client.setQueryData(key,stale);
  f.bridge.control.seek(31,{phase:'commit'});const current=f.bridge.port.analyticsAt(A);expect(current).not.toBe(stale);expect(client.getQueryData(alternate)).toBe(current);
  for(const key of foreign)expect(client.getQueryData(key)).toBe(stale);
 });
 it('same-content commits refresh analytics without pushing and a released drag pushes once',async()=>{
  const f=await fixture(30),initial=f.bridge.port.pushes().length,slot=f.bridge.projected().cursor.seq;
  f.bridge.control.seek(31,{phase:'commit'});expect(f.bridge.port.pushes()).toHaveLength(initial);expect(f.bridge.control.getSnapshot().projectionSeq).toBe(slot);
  f.bridge.control.seek(38,{phase:'drag'});f.bridge.control.seek(45,{phase:'drag'});expect(f.bridge.port.pushes()).toHaveLength(initial);f.bridge.control.seek(45,{phase:'commit'});expect(f.bridge.port.pushes()).toHaveLength(initial+1);expect(f.bridge.control.getSnapshot().projectionSeq).toBe(f.bridge.projected().cursor.seq);expect(f.bridge.projected().markets.find(row=>row.market_id===f.id('eq-arg-h1'))!.observed!.status).toBe('resolved');
  const pushes=f.bridge.port.pushes();for(let i=1;i<pushes.length;i++)expect(pushes[i].content).not.toBe(pushes[i-1].content);
 });
 it('subscribers observe projection and selected analytics already refreshed by a commit',async()=>{
  const f=await fixture(30),observations:string[]=[];f.bridge.control.subscribe(()=>{const s=f.bridge.control.getSnapshot();observations.push(s.projectionSeq);expect(f.bridge.projected().cursor.seq).toBe(s.projectionSeq);expect(f.bridge.client.getQueryData(['markets','http://127.0.0.1:4180'])).toEqual(f.bridge.projected());
   const stop=f.port.current().stopAt(s.committed.minute,s.committed.sub??undefined),selected=s.selectedMarketId!,key=f.port.current().keyOf(selected)!,data=f.bridge.client.getQueryCache().getAll().find(q=>q.queryKey[0]==='market-analytics'&&q.queryKey[2]===selected)!.state.data as MarketAnalyticsData;
   expect(data.activity.rows).toHaveLength(f.port.current().visibleHistory(key,stop,s.tick??0).filter(event=>event.kind==='buy').length);
   expect(data.activity.rows.every(row=>row.kind==='activity'&&Number(row.causal_id.slot)<=stop)).toBe(true);
  });
  f.bridge.control.seek(38,{phase:'commit'});expect(observations).toHaveLength(1);expect(f.bridge.projected().markets.find(row=>row.market_id===f.id('eq-arg-h1'))!.desired_status).toBe('result_pending');
 });
 it('refreshes the selected outcome on a tick and after an entry reset with no observer',async()=>{
  const f=await fixture(30),A=f.id('eq-arg-h1'),client=f.bridge.client;f.bridge.control.setFollow(false);expect(f.bridge.control.selectMarket(A)).toBe(true);
  const key=f.bridge.client.getQueryCache().findAll({queryKey:['market-analytics','http://127.0.0.1:9911',A]})[0]!.queryKey,baseline=client.getQueryData(key);
  f.bridge.control.play();for(let i=0;i<12;i++)await f.frame();const tick=f.bridge.control.getSnapshot().tick!;expect(tick).toBeGreaterThan(0);expect(client.getQueryData(key)).toBe(f.bridge.port.analyticsAt(A));expect(client.getQueryData(key)).not.toBe(baseline);f.bridge.control.pause();
  const {pending}=await f.begin('selected-entry');f.bridge.resolveWallet(true);await pending;const bought=client.getQueryData(key) as MarketAnalyticsData;expect(bought.positions.rows.some(row=>row.kind==='position'&&row.wallet===f.bridge.runtime.getPayer!())).toBe(true);
  f.bridge.control.resetEntries();const reset=client.getQueryData(key) as MarketAnalyticsData;expect(reset).toBe(f.bridge.port.analyticsAt(A));expect(reset).not.toBe(bought);expect(reset.positions.rows.some(row=>row.kind==='position'&&row.wallet===f.bridge.runtime.getPayer!())).toBe(false);
 });
 it('wallet request holds time and an App false update cannot release the dialog hold',async()=>{
  const f=await fixture(),{pending}=await f.begin();expect(f.bridge.shell().walletRequest).toMatchObject({kind:'purchase',gross:25000000n});expect(f.bridge.control.getSnapshot().held).toBe(true);
  f.bridge.control.setHold(false);f.bridge.control.seek(70,{phase:'commit'});f.bridge.control.resetEntries();expect(f.bridge.control.getSnapshot().committed.minute).toBe(30);expect(f.port.current().revision).toBe(0);expect(f.bridge.control.getSnapshot().held).toBe(true);
  f.bridge.resolveWallet(false);await expect(pending).rejects.toThrow();expect(f.bridge.shell().walletRequest).toBeNull();expect(f.bridge.control.getSnapshot().held).toBe(false);expect(f.bridge.port.journal()).toHaveLength(0);expect(f.port.current().entries).toHaveLength(0);
 });
 it('entry refreshes exact positions and revision once without a content push',async()=>{
  const f=await fixture(),initial=f.bridge.port.pushes().length,{pending,q}=await f.begin();f.bridge.resolveWallet(true);const record=await pending;
  expect(record.state).toBe('finalized');expect(f.port.current().entries).toHaveLength(1);expect(f.port.current().entries[0].id).toBe(record.id);expect(f.bridge.control.getEntries().revision).toBe(1);expect(f.bridge.control.getEntries().entries[0].sharesQ64).toBe(q.review.quotedShares);expect(f.bridge.port.pushes()).toHaveLength(initial);expect(f.bridge.port.journal()).toHaveLength(1);expect(f.bridge.control.getSnapshot().held).toBe(false);
  const data=f.bridge.client.getQueryCache().getAll().find(query=>query.queryKey[0]==='market-analytics'&&query.queryKey.includes(f.id('eq-arg-h1')))!.state.data as MarketAnalyticsData,position=data.positions.rows.find(row=>row.kind==='position'&&row.wallet===f.bridge.runtime.getPayer!()) as AnalyticsPositionRow;
  expect(position.gross_micro).toBe('25000000');expect(position.buy_count).toBe('1');expect(position.outcomes.find(outcome=>outcome.outcome_id==='0')!.shares_q64).toBe(String(q.review.quotedShares));
 });
 it('reset clears entries, local journal and quotes while preserving the App shell identity',async()=>{
  const f=await fixture(),{pending}=await f.begin();f.bridge.resolveWallet(true);await pending;const shell=f.bridge.shell(),initial=f.bridge.port.pushes().length,oldQuote=await f.quote();f.bridge.control.resetEntries();
  expect(f.port.current().entries).toHaveLength(0);expect(f.bridge.port.journal()).toHaveLength(0);expect(f.bridge.control.getEntries().revision).toBe(2);expect(f.bridge.control.getSnapshot().committed.minute).toBe(30);expect(f.bridge.shell()).toBe(shell);expect('appKey' in shell).toBe(false);expect('claims' in shell).toBe(false);expect(f.bridge.port.pushes()).toHaveLength(initial);
  await expect(f.bridge.runtime.submit('old-after-reset',f.scope,oldQuote.prepared)).rejects.toThrow();expect(f.bridge.shell().walletRequest).toBeNull();expect(f.port.current().entries).toHaveLength(0);
 });
 it('debug seek waits for two frame turns and exposes read-only timeline evidence',async()=>{
  const f=await fixture();let finished=false;const seeking=f.bridge.port.seek(38).then(()=>{finished=true;});expect(f.bridge.control.getSnapshot().committed.minute).toBe(38);expect(finished).toBe(false);
  await f.frame();expect(finished).toBe(false);await f.frame();await seeking;expect(finished).toBe(true);expect(f.bridge.port.selectedMarketId()).toBe(f.bridge.control.getSnapshot().selectedMarketId);/* operator 2026-10-14: main match-winner market for the demo; operator 2026-10-14 round 2: + lead-ft (plan list, not born-only) */expect(f.bridge.port.markets()).toHaveLength(6);expect(f.bridge.port.timeline()).toBe(f.port.current());expect(f.bridge.port.quoteCalls()).toBe(f.port.current().diagnostics.quoteCalls);expect(Object.isFrozen(f.bridge.port)).toBe(true);expect('commit' in f.bridge.port).toBe(false);
 });
 it('disposal cancels a pending synthetic wallet operation without entry or journal residue',async()=>{
  const f=await fixture(),{pending}=await f.begin();f.bridge.dispose();await expect(pending).rejects.toThrow();expect(f.port.current().entries).toHaveLength(0);expect(f.bridge.port.journal()).toHaveLength(0);expect(f.bridge.shell().walletRequest).toBeNull();expect(f.bridge.control.getSnapshot().held).toBe(false);
 });
 it('localhost redirects to the same URL on literal 127.0.0.1 and foreign hosts refuse',async()=>{
  const {modelLocation}=await owner<typeof import('../e2e/fixtures/fp039-bridge')>('bridge');
  expect(modelLocation('http://localhost:4180/markets/abc?t=30&o=1#history')).toMatchObject({allowed:false,redirect:'http://127.0.0.1:4180/markets/abc?t=30&o=1#history'});
  for(const host of ['example.com','127.0.0.1.example.com','192.168.1.2','[::1]'])expect(modelLocation(`http://${host}:4180/markets/abc?t=30`)).toMatchObject({allowed:false,redirect:null});
 });
 it('public demo hosts are accepted only from the explicit vite.demo.config.ts list',async()=>{
  const {modelLocation,hostAllowed}=await owner<typeof import('../e2e/fixtures/fp039-bridge')>('bridge');
  const {DEMO_ALLOWED_HOSTS}=await import('../vite.demo.config');
  for(const host of ['ffflash.trade','www.ffflash.trade','fp-demo.vercel.app'])expect(modelLocation(`https://${host}/demo/app.html`).allowed).toBe(false);
  for(const host of ['127.0.0.1','ffflash.trade','www.ffflash.trade','fp-demo.vercel.app','a.b.vercel.app','FFFLASH.TRADE'])expect(modelLocation(`https://${host}/demo/app.html?t=30`,DEMO_ALLOWED_HOSTS)).toMatchObject({allowed:true,redirect:null,initialMinute:30});
  for(const host of ['vercel.app','evilvercel.app','fp-demo.vercel.app.example.com','ffflash.trade.example.com','evil.ffflash.trade','example.com','192.168.1.2'])expect(modelLocation(`https://${host}/demo/app.html`,DEMO_ALLOWED_HOSTS)).toMatchObject({allowed:false,redirect:null});
  expect(modelLocation('ftp://ffflash.trade/demo',DEMO_ALLOWED_HOSTS).allowed).toBe(false);
  expect([hostAllowed('x.vercel.app',['*.vercel.app']),hostAllowed('.vercel.app',['*.vercel.app']),hostAllowed('vercel.app',['*.vercel.app'])]).toEqual([true,false,false]);
 });
 it('ready URL strips only t and accepts initial minute solely from its closed local input',async()=>{
  const {modelLocation}=await owner<typeof import('../e2e/fixtures/fp039-bridge')>('bridge');
  expect(modelLocation('http://127.0.0.1:4180/markets/abc?t=30&o=1#history')).toEqual({allowed:true,redirect:null,url:'http://127.0.0.1:4180/markets/abc?o=1#history',initialMinute:30});
  for(const input of ['91','-1','3.5','abc','100','']){const located=modelLocation(`http://127.0.0.1:4180/?t=${input}&o=2`);expect(located.initialMinute).toBeNull();expect(located.url).toBe('http://127.0.0.1:4180/?o=2');}
 });
});
