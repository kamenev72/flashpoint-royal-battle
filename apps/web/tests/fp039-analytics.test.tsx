import {afterEach,beforeAll,describe,expect,it,vi} from 'vitest';
import {webcrypto} from 'node:crypto';
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {AnalyticsSnapshotSchema,type AnalyticsHistoryRow,type AnalyticsPositionRow,type MarketsProjection} from '@flashpoint/client';
import base from '../e2e/fixtures/fp020-public.json';
import {createTimelineState,type TimelineState} from '../e2e/fixtures/fp039-timeline';
import {buildChart,causalKey} from '../src/markets/market-chart';
import {useMarketAnalytics} from '../src/api/market-queries';
import {App} from '../src/app';
import {ENDPOINT,WALLET as SOCIAL_WALLET} from './fixtures/social';
const modules=import.meta.glob('../e2e/fixtures/fp039-*.ts');
async function owner<T>(name:string):Promise<T>{const load=modules[`../e2e/fixtures/fp039-${name}.ts`];expect(load,`U8 ${name} owner is missing`).toBeTypeOf('function');return await load() as T;}
let state:TimelineState;
beforeAll(async()=>{Object.defineProperty(globalThis,'crypto',{value:webcrypto,configurable:true});state=await createTimelineState();});
afterEach(()=>{cleanup();vi.restoreAllMocks();});
async function fixture(){const [{createEnginePort},{buildModelSeed},{createModelAnalytics},constants]=await Promise.all([owner<typeof import('../e2e/fixtures/fp039-engine-port')>('engine-port'),owner<typeof import('../e2e/fixtures/fp039-seed')>('seed'),owner<typeof import('../e2e/fixtures/fp039-analytics')>('analytics'),owner<typeof import('../e2e/fixtures/fp039-constants')>('constants')]),port=createEnginePort(state),seed=await buildModelSeed(base as MarketsProjection,state),analytics=createModelAnalytics({port,seed,sessionStartUnix:BigInt(Math.floor(Date.now()/1000))});return {port,seed,analytics,constants,id:seed.ids.get('eq-arg-h1')!};}
describe('FP039 analytics from engine events and active entries',()=>{
 it.each(['https://ffflash.trade','http://127.0.0.1:4180'])('App recovers its visibility barrier from the MODEL projection at %s',async endpoint=>{
  const f=await fixture(),{createBridge,modelApiEndpoint:modelApi}=await owner<typeof import('../e2e/fixtures/fp039-bridge')>('bridge'),now=Date.now(),api=modelApi(endpoint),bridge=createBridge({port:f.port,seed:f.seed,marketsEndpoint:api,initial:state.stops[state.stopAt(30)],now:()=>now}),visibility=vi.spyOn(document,'visibilityState','get').mockReturnValue('visible'),fetch=vi.spyOn(globalThis,'fetch').mockRejectedValue(Error('Network is forbidden'));
  try{
   render(<QueryClientProvider client={bridge.client}><App endpoint={api} runtime={bridge.runtime} timeControl={bridge.control} onSnapshotMetrics={bridge.setMetrics}/></QueryClientProvider>);
   await waitFor(()=>expect(document.querySelector('[data-script-ready]')).not.toBeNull());const shell=document.querySelector('.app-shell'),plot=document.querySelector('.market-chart-plot'),projection=bridge.projected(),snapshot=bridge.control.getSnapshot();
   fireEvent.change(screen.getByRole('textbox',{name:/Amount/}),{target:{value:'12'}});
   for(let cycle=0;cycle<2;cycle++){
    await act(async()=>{visibility.mockReturnValue('hidden');document.dispatchEvent(new Event('visibilitychange'));});
    await act(async()=>{visibility.mockReturnValue('visible');document.dispatchEvent(new Event('visibilitychange'));});
    await waitFor(()=>expect(bridge.client.getQueryState(['markets',api])?.status).toBe('success'));
    await waitFor(()=>expect(bridge.port.metrics()?.barrier).toBe(false));
    expect(document.body.textContent).not.toContain("Can't load markets right now");expect(document.querySelector('.app-shell')).toBe(shell);expect(document.querySelector('.market-chart-plot')).toBe(plot);expect((screen.getByRole('textbox',{name:/Amount/}) as HTMLInputElement).value).toBe('12');
   }
   expect(bridge.projected()).toBe(projection);expect(bridge.control.getSnapshot()).toBe(snapshot);expect(bridge.port.pushes()).toHaveLength(1);expect(fetch).not.toHaveBeenCalled();
  }finally{cleanup();bridge.dispose();}
 });
 it.each(['http://127.0.0.1:4180','https://ffflash.trade'])('a MODEL App at %s keeps selected analytics current through a social route',async endpoint=>{
  const f=await fixture(),{createBridge,modelApiEndpoint:modelApi}=await owner<typeof import('../e2e/fixtures/fp039-bridge')>('bridge'),api=modelApi(endpoint),bridge=createBridge({port:f.port,seed:f.seed,marketsEndpoint:api,initial:state.stops[state.stopAt(30)],now:()=>Date.UTC(2026,9,13,12,0)}),original=location.pathname+location.search;
  const terms=f.seed.terms.get('eq-arg-h1')!,key=['market-analytics',api,f.id,terms.termsHash,terms.outcomes.map(outcome=>outcome.index),0,null,null];vi.spyOn(globalThis,'fetch').mockRejectedValue(Error('Network is forbidden'));
  try{
   history.replaceState(null,'','/markets');bridge.control.setFollow(false);expect(bridge.control.selectMarket(f.id)).toBe(true);
   render(<QueryClientProvider client={bridge.client}><App endpoint={api} runtime={bridge.runtime} timeControl={bridge.control} onSnapshotMetrics={bridge.setMetrics}/></QueryClientProvider>);
   await waitFor(()=>expect(document.querySelector('[data-script-ready]')).not.toBeNull());await waitFor(()=>expect(bridge.client.getQueryData(key)).toBe(bridge.port.analyticsAt(f.id)));
   const before=bridge.client.getQueryData(key);
   await act(async()=>{history.pushState(null,'','/leaderboard');window.dispatchEvent(new PopStateEvent('popstate'));});
   await act(async()=>{bridge.control.seek(31,{phase:'commit'});});
   expect(bridge.client.getQueryData(key)).toBe(bridge.port.analyticsAt(f.id));expect(bridge.client.getQueryData(key)).not.toBe(before);
   await act(async()=>{history.pushState(null,'','/markets');window.dispatchEvent(new PopStateEvent('popstate'));});
   await waitFor(()=>expect(bridge.client.getQueryData(key)).toBe(bridge.port.analyticsAt(f.id)));
   expect(document.querySelector('.market-chart-plot')).not.toBeNull();
  }finally{cleanup();bridge.dispose();history.replaceState(null,'',original);}
 });
 it('full_history_has_integer_UTC_times_unique_causal_identity_and_only_create_buy_rows',async()=>{
  const f=await fixture(),collection=f.analytics.history(f.id),rows=collection.rows as readonly AnalyticsHistoryRow[],events=state.history('eq-arg-h1');expect(rows).toHaveLength(events.length);
  for(let i=0;i<rows.length;i++){const row=rows[i],event=events[i];expect(BigInt(row.block_time!)-f.constants.KICKOFF_UNIX).toBe(BigInt(event.second));expect(row.causal_id).toEqual({slot:String(event.stop),outer_index:event.kind==='created'?'0':event.actor==='user'?'2':'1',block_ordinal:event.kind==='created'?'0':String(event.ordinal),inner_ordinal:'0'});expect(row.stored_p_q64).toBe(String(event.pAfterQ64));expect(['MarketCreated','Bought']).toContain(row.event_kind);if(i)expect(BigInt(row.block_time!)).toBeGreaterThanOrEqual(BigInt(rows[i-1].block_time!));}
  expect(new Set(rows.map(row=>causalKey(row)+':'+row.outcome_id)).size).toBe(rows.length);
  const chart=buildChart(collection,f.seed.terms.get('eq-arg-h1')!.outcomes,f.id,f.seed.terms.get('eq-arg-h1')!.termsHash);expect(chart.status).toBe('available');if(chart.status==='available')expect(chart.xBasis).toBe('UTC');
 });
 it('schemas_parse_pages_and_activity_holders_positions_are_cut_at_the_committed_stop',async()=>{
  // operator 2026-10-14 round 2: eq-arg-h1 now settles early at 38' post (answer_known), so result rows are cut at its settle stop instead of 45'
  const f=await fixture(),settle=state.markets.find(m=>m.key==='eq-arg-h1')!.settleStop!;expect(settle).toBe(state.stopAt(38,'post'));for(const minute of [28,30,37,38,45]){const stop=state.stopAt(minute),data=f.analytics.dataAt(f.id,stop),collections=[data.history,data.positions,data.activity,data.multiples,data.profits,...data.holdersByOutcome.values()];for(const collection of collections){expect(()=>AnalyticsSnapshotSchema.parse(collection.page)).not.toThrow();for(let offset=0;offset<collection.rows.length;offset+=100)expect(()=>AnalyticsSnapshotSchema.parse({...collection.page,rows:collection.rows.slice(offset,offset+100)})).not.toThrow();}
   expect(data.activity.rows.every(row=>row.kind==='activity'&&BigInt(row.causal_id.slot)<=BigInt(stop))).toBe(true);if(stop<settle){expect(data.multiples.rows).toHaveLength(0);expect(data.profits.rows).toHaveLength(0);}else expect(data.profits.rows.length).toBeGreaterThan(0);
  }
 });
 it('WALLET_row_equals_active_entry_sums_and_has_no_ghost_future_shares',async()=>{
  const f=await fixture();for(const [minute,outcome,id,grossMicro] of [[30,0,'early',25000000n],[35,1,'later',10000000n]] as const){const req={market:'eq-arg-h1',outcome,id,grossMicro,stop:state.stopAt(minute)},fill=f.port.preview(req);f.port.commit(req,{shares:fill.shares,fee:fill.fee,net:fill.net});}
  const before=f.analytics.dataAt(f.id,state.stopAt(29));expect(before.positions.rows.some(row=>'wallet' in row&&row.wallet===f.constants.WALLET)).toBe(false);
  for(const minute of [30,35]){const stop=state.stopAt(minute),current=f.port.current(),data=f.analytics.dataAt(f.id,stop),row=data.positions.rows.find(row=>row.kind==='position'&&row.wallet===f.constants.WALLET) as AnalyticsPositionRow,active=current.entries.filter(entry=>entry.market==='eq-arg-h1'&&entry.stop<=stop),market=current.market('eq-arg-h1',stop);
   expect(row.gross_micro).toBe(String(active.reduce((n,e)=>n+e.grossMicro,0n)));expect(row.buy_count).toBe(String(active.length));let value=0n;
   for(const outcome of row.outcomes){const index=Number(outcome.outcome_id),entries=active.filter(e=>e.outcome===index),shares=entries.reduce((n,e)=>n+e.fill.shares,0n),gross=entries.reduce((n,e)=>n+e.grossMicro,0n),indicative=shares*market.outcomes[index].p*1000000n/(1n<<128n);expect(outcome.shares_q64).toBe(String(shares));expect(outcome.entry_gross_micro).toBe(String(gross));expect(outcome.indicative_curve_value_micro).toBe(String(indicative));expect(outcome.average_entry).toEqual(shares>0n?{gross_micro:String(gross),shares_q64:String(shares)}:null);value+=indicative;}
   expect(row.indicative_curve_value_micro).toBe(String(value));expect(row.reference_change_num).toBe(String(value-BigInt(row.gross_micro!)));expect(row.reference_change_den_micro).toBe(row.gross_micro);
  }
 });
 it('terminal_WALLET_invariants_use_engine_settlement_and_do_not_claim_live_payment',async()=>{
  const f=await fixture(),req={market:'eq-arg-h1',outcome:0,grossMicro:25000000n,stop:state.stopAt(30),id:'terminal-entry'},fill=f.port.preview(req);f.port.commit(req,{shares:fill.shares,fee:fill.fee,net:fill.net});const stop=state.stopAt(45,'post'),settlement=f.port.current().position('eq-arg-h1',stop)!.settlement!,row=f.analytics.dataAt(f.id,stop).positions.rows.find(row=>row.kind==='position'&&row.wallet===f.constants.WALLET) as AnalyticsPositionRow;
  expect(row.entitlement_micro).toBe(String(settlement.total));expect(row.winnings_micro).toBe(String(settlement.winnings));expect(row.cashback_micro).toBe(String(settlement.cashback));expect(row.profit_micro).toBe(String(settlement.total-25000000n));expect(row.roi).toEqual({numerator:String(settlement.total-25000000n),denominator:'25000000'});expect(row.result_multiple).toEqual({numerator:String(settlement.total),denominator:'25000000'});expect(row.paid_micro).toBe('0');expect(row.claimable_micro).toBe(row.entitlement_micro);expect(row.indicative_unknown_reasons).toEqual(['terminal_lifecycle']);expect(row.outcomes.every(o=>o.current_price_q64===null&&o.indicative_curve_value_micro===null)).toBe(true);
 });
 it('causal_user_ids_survive_suffix_replay_and_are_not_reused_after_reset',async()=>{
  const f=await fixture();const buy=(minute:number,id:string)=>{const req={market:'eq-arg-h1',outcome:0,grossMicro:1000000n,stop:state.stopAt(minute),id},fill=f.port.preview(req);return f.port.commit(req,{shares:fill.shares,fee:fill.fee,net:fill.net});};
  buy(35,'late');const prior=(f.analytics.history(f.id).rows as readonly AnalyticsHistoryRow[]).find(row=>row.authority===f.constants.WALLET)!;buy(30,'early');const replayed=(f.analytics.history(f.id).rows as readonly AnalyticsHistoryRow[]).find(row=>row.authority===f.constants.WALLET&&row.causal_id.block_ordinal==='1')!;expect(replayed.causal_id).toEqual(prior.causal_id);f.port.reset();buy(30,'after-reset');const reset=(f.analytics.history(f.id).rows as readonly AnalyticsHistoryRow[]).find(row=>row.authority===f.constants.WALLET)!;expect(reset.causal_id.block_ordinal).toBe('3');
 });
 it('query_client_patch_is_instance_only_and_overrides_explicit_stale_options',async()=>{
  const f=await fixture(),{createModelQueryClient}=await owner<typeof import('../e2e/fixtures/fp039-query-client')>('query-client'),prototype=QueryClient.prototype.defaultQueryOptions,client=createModelQueryClient({marketsEndpoint:'http://127.0.0.1:4180',marketsFor:()=>base as MarketsProjection,analyticsFor:id=>f.analytics.dataAt(id,state.stopAt(30))}),analytics=client.defaultQueryOptions({queryKey:f.analytics.queryKeyFor(f.id),staleTime:0,gcTime:0,refetchOnMount:true,refetchOnWindowFocus:true});
  expect([analytics.staleTime,analytics.gcTime,analytics.refetchOnMount,analytics.refetchOnWindowFocus,analytics.refetchOnReconnect,analytics.structuralSharing]).toEqual([Infinity,Infinity,false,false,false,false]);expect(QueryClient.prototype.defaultQueryOptions).toBe(prototype);
  const markets=client.defaultQueryOptions({queryKey:['markets','http://127.0.0.1:4180'],enabled:false,meta:{owner:'App'},staleTime:0,gcTime:0,refetchInterval:1000,refetchOnMount:'always',refetchOnWindowFocus:'always',refetchOnReconnect:'always',retry:true});
  expect([markets.staleTime,markets.gcTime,markets.refetchInterval,markets.refetchOnMount,markets.refetchOnWindowFocus,markets.refetchOnReconnect,markets.retry]).toEqual([Infinity,Infinity,false,false,false,false,false]);expect(markets.enabled).toBe(false);expect(markets.meta).toEqual({owner:'App'});expect(client.defaultQueryOptions({queryKey:['social',ENDPOINT],staleTime:123}).staleTime).toBe(123);client.clear();
 });
 it('warmed_real_App_analytics_hook_is_ready_without_fetch_on_its_first_render',async()=>{
  const f=await fixture(),{createModelQueryClient}=await owner<typeof import('../e2e/fixtures/fp039-query-client')>('query-client'),stop=state.stopAt(30),client=createModelQueryClient({marketsEndpoint:'http://127.0.0.1:4180',marketsFor:()=>base as MarketsProjection,analyticsFor:id=>f.analytics.dataAt(id,stop)});f.analytics.refresh(client,f.id,stop);const fetch=vi.spyOn(globalThis,'fetch').mockRejectedValue(Error('Network is forbidden'));const terms=f.seed.terms.get('eq-arg-h1')!;function Read(){const query=useMarketAnalytics({endpoint:ENDPOINT,marketId:f.id,termsHash:terms.termsHash,outcomes:terms.outcomes,outcome:0});return <div data-testid="state">{query.state}</div>;}
  render(<QueryClientProvider client={client}><Read/></QueryClientProvider>);expect(screen.getByTestId('state').textContent).toBe('ready');expect(fetch).not.toHaveBeenCalled();expect(f.constants.WALLET).toBe(SOCIAL_WALLET);expect(f.constants.ANALYTICS_ENDPOINT).toBe(ENDPOINT);client.clear();
 });
 it('refresh_prefills_only_the_selected_born_market_and_preserves_full_history_identity',async()=>{
  const f=await fixture(),{createModelQueryClient}=await owner<typeof import('../e2e/fixtures/fp039-query-client')>('query-client'),client=createModelQueryClient({marketsEndpoint:'http://127.0.0.1:4180',marketsFor:()=>base as MarketsProjection,analyticsFor:id=>f.analytics.dataAt(id,state.stopAt(30))});const history=f.analytics.history(f.id),early=state.stopAt(30),later=state.stopAt(70),unborn=f.seed.ids.get('lead-ft')!;
  expect(f.analytics.refresh(client,unborn,early)).toBe(0);expect(f.analytics.refresh(client,null,early)).toBe(0);expect(client.getQueryCache().findAll({queryKey:['market-analytics']})).toHaveLength(0);
  expect(f.analytics.refresh(client,f.id,early)).toBe(1);expect(client.getQueryCache().findAll({queryKey:['market-analytics']})).toHaveLength(1);expect(client.getQueryData(f.analytics.queryKeyFor(unborn))).toBeUndefined();
  expect(f.analytics.refresh(client,unborn,later)).toBe(1);expect(client.getQueryCache().findAll({queryKey:['market-analytics']})).toHaveLength(2);expect(client.getQueryData(f.analytics.queryKeyFor(f.id))).toBe(f.analytics.dataAt(f.id,early));
  expect(f.analytics.history(f.id)).toBe(history);expect(f.analytics.dataAt(f.id,early)).toBe(f.analytics.dataAt(f.id,early));client.clear();
 });
});

describe('bounded analytics memo work',()=>{
 it('reuses settled data but preserves live as-of times and historical-entry isolation',async()=>{
  const f=await fixture(),end=state.markets.find(m=>m.key==='eq-arg-h1')!.settleStop!,final=f.analytics.dataAt(f.id,end);expect(f.analytics.dataAt(f.id,state.stopAt(90,'post'))).toBe(final);const before=f.analytics.dataAt(f.id,end-1);expect(before.profits.rows).toHaveLength(0);expect(f.analytics.dataAt(f.id,end)).toBe(final);
  const live=f.seed.ids.get('mw-ft')!,a=f.analytics.dataAt(live,state.stopAt(40)),b=f.analytics.dataAt(live,state.stopAt(41));expect(a).not.toBe(b);expect((a.positions.rows[0] as AnalyticsPositionRow).outcomes[0].price_as_of_slot).not.toBe((b.positions.rows[0] as AnalyticsPositionRow).outcomes[0].price_as_of_slot);
  const req={market:'eq-arg-h1',outcome:0,grossMicro:1000000n,stop:state.stopAt(30),id:'history-revision'},fill=f.port.preview(req);f.port.commit(req,{shares:fill.shares,fee:fill.fee,net:fill.net});const changed=f.analytics.dataAt(f.id,end);expect(changed).not.toBe(final);expect(changed.positions.rows.some(row=>'wallet' in row&&row.wallet===f.constants.WALLET)).toBe(true);f.port.reset();expect(f.analytics.dataAt(f.id,end).positions.rows.some(row=>'wallet' in row&&row.wallet===f.constants.WALLET)).toBe(false);
 });
 it('evicts older memo entries while retaining stable full history and recent snapshots',async()=>{
  const f=await fixture(),id=f.seed.ids.get('mw-ft')!,first=f.analytics.dataAt(id,state.stopAt(10)),history=first.history;const second=f.analytics.dataAt(id,state.stopAt(11));f.analytics.dataAt(id,state.stopAt(12));expect(f.analytics.dataAt(id,state.stopAt(11))).toBe(second);const again=f.analytics.dataAt(id,state.stopAt(10));expect(again).not.toBe(first);expect(again).toEqual(first);expect(again.history).toBe(history);
 });
});
