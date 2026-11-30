/** Real App, query cache, timeline and SDK integration; no network and no App remount. */
import {webcrypto} from 'node:crypto';
import {afterEach,beforeAll,beforeEach,expect,it,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {QueryClientProvider} from '@tanstack/react-query';
import type {MarketAnalyticsData} from '../src/api/market-queries';
import type {MarketsProjection} from '@flashpoint/client';
import {App,type PurchaseRuntime} from '../src/app';
import type {ChainAdmission} from '../src/markets/market-model';
import {cents,fixed} from '../src/purchases/your-position';
import {roiDisplay} from '../src/display/roi-display'; // operator 2026-10-14 round 3: one ROI display rule for the gain line.
import {scriptMarketWindowAt} from '../src/markets/time-control';
import base from '../e2e/fixtures/fp020-public.json';
import {createTimelineState,type TimelineState} from '../e2e/fixtures/fp039-timeline';
const modules=import.meta.glob('../e2e/fixtures/fp039-*.ts');
async function owner<T>(name:string):Promise<T>{const load=modules[`../e2e/fixtures/fp039-${name}.ts`];expect(load,`U9 ${name} owner is missing`).toBeTypeOf('function');return await load() as T;}
let baseline:TimelineState;const disposers:Array<()=>void>=[];
beforeAll(async()=>{Object.defineProperty(globalThis,'crypto',{value:webcrypto,configurable:true});baseline=await createTimelineState();});
/* operator 2026-10-14 MVP-DEMO: pin Date to createBridge's frozen MODEL session clock (2026-10-13T12:00Z, 12 h TTL); unpinned, the chain admission and analytics snapshot expire at 2026-10-14T00:00Z and App fails closed (no prices, chart series or position). */
beforeEach(()=>{vi.useFakeTimers({toFake:['Date'],now:Date.UTC(2026,9,13,12,0)});history.replaceState(null,'','/e2e/fixtures/fp039-match.html');vi.stubGlobal('fetch',vi.fn(async()=>{throw Error('Integration tests forbid network');}));});
afterEach(()=>{cleanup();vi.useRealTimers();for(const dispose of disposers.splice(0))dispose();vi.unstubAllGlobals();history.replaceState(null,'','/');});
async function fixture(minute=30,wrapRuntime?:(base:PurchaseRuntime)=>PurchaseRuntime,clock?:Pick<import('../e2e/fixtures/fp039-bridge').BridgeDeps,'raf'|'caf'|'now'>){
 const [{createBridge},{createEnginePort},{buildModelSeed}]=await Promise.all([owner<typeof import('../e2e/fixtures/fp039-bridge')>('bridge'),owner<typeof import('../e2e/fixtures/fp039-engine-port')>('engine-port'),owner<typeof import('../e2e/fixtures/fp039-seed')>('seed')]);
 const port=createEnginePort(baseline),seed=await buildModelSeed(base as MarketsProjection,baseline),bridge=createBridge({port,seed,marketsEndpoint:'http://127.0.0.1:4180',initial:baseline.stops[baseline.stopAt(minute,minute===0?'pre':undefined)],...clock});disposers.push(()=>{bridge.dispose();bridge.client.clear();});
 const payoutDelta5=(id:string)=>{const timeline=port.current(),key=seed.specOf.get(id)!,s=bridge.control.getSnapshot().committed,stop=timeline.stopAt(s.minute,s.sub??undefined);return new Map(timeline.sides(key,stop).map(side=>[side.outcome,timeline.payoutDelta5(key,stop,side.outcome)]));};
 render(<QueryClientProvider client={bridge.client}><App endpoint="http://127.0.0.1:4180" runtime={wrapRuntime?.(bridge.runtime)??bridge.runtime} timeControl={bridge.control} modelPayoutDelta5={payoutDelta5}/></QueryClientProvider>);
 await waitFor(()=>expect(document.querySelector('[data-script-ready]')).not.toBeNull());
 const seek=async(minute:number,sub?:'pre'|'post')=>{await act(async()=>bridge.control.seek(minute,sub?{phase:'commit',sub}:{phase:'commit'}));};
 const select=async(key:string)=>{await act(async()=>{expect(bridge.control.selectMarket(seed.ids.get(key)!)).toBe(true);});await waitFor(()=>expect(screen.getByRole('heading',{level:1}).textContent).toBe(seed.labels.get(key)));};
 const buy=async(key='eq-arg-h1',outcome=0,id='app-integration-buy')=>{const terms=seed.terms.get(key)!,scope='buy-'+bridge.runtime.getPayer!()+'-'+terms.marketId;let pending:ReturnType<typeof bridge.runtime.submit>|undefined;
  await act(async()=>{const quoted=await bridge.runtime.quote({outcome,gross:25000000n,toleranceBps:200,referrer:null},await bridge.runtime.getChain(terms));pending=bridge.runtime.submit(id,scope,quoted.prepared);});
  await act(async()=>{bridge.resolveWallet(true);await pending;});await waitFor(()=>expect(document.querySelector('.your-position[data-model]')).not.toBeNull());
 };
 return {bridge,port,seed,seek,select,buy};
}
it('zero markets has the real MODEL hub and selecting a born market preserves plot identity',async()=>{
 const f=await fixture(0),plot=document.querySelector('.market-chart-plot');expect(document.body.textContent).toContain('MODEL · TEST USDC');expect(screen.getByRole('link',{name:'Match'})).toBeTruthy();expect(document.body.textContent).not.toMatch(/\bLIVE\b/);
 /* operator 2026-10-14: main match-winner market for the demo — mw-ft exists at 0′, so the empty-chart label is gone. */expect(document.body.textContent).not.toContain('Market opens at kickoff');expect(f.bridge.control.getSnapshot().selectedMarketId).toBe(f.seed.ids.get('mw-ft'));
 await f.seek(28,'post');await f.select('eq-arg-h1');expect(document.querySelector('.market-chart-plot')).toBe(plot);expect(document.querySelector('.market-chart-series path')).not.toBeNull();expect(vi.mocked(fetch)).not.toHaveBeenCalled();
});
it('publishes a new MODEL public frame by the next paint while its chain read is pending, then admits only the matching chain',async()=>{
 let hold=false,base:PurchaseRuntime|null=null,quoteCalls=0;const pending:Array<{terms:Parameters<PurchaseRuntime['getChain']>[0];resolve:(value:ChainAdmission)=>void;reject:(reason:Error)=>void}>=[];
 const f=await fixture(30,runtime=>{base=runtime;return {...runtime,getChain:terms=>hold?new Promise<ChainAdmission>((resolve,reject)=>pending.push({terms,resolve,reject})):runtime.getChain(terms),quote:(draft,chain)=>{quoteCalls++;return runtime.quote(draft,chain);}};});
 await f.select('mw-ft');await act(async()=>f.bridge.control.setFollow(false));
 await waitFor(()=>expect(document.querySelector('.ticket-outcome-price')?.textContent).not.toContain('—'));
 fireEvent.change(document.querySelector<HTMLInputElement>('.trade-amount-input input')!,{target:{value:'25'}});
 await waitFor(()=>expect(document.querySelector('.trade-summary')).not.toBeNull());
 const before=quoteCalls,priorSeq=f.bridge.projected().cursor.seq;
 const frames=new Map<number,FrameRequestCallback>();let frameId=0;
 vi.stubGlobal('requestAnimationFrame',(callback:FrameRequestCallback)=>{frames.set(++frameId,callback);return frameId;});
 vi.stubGlobal('cancelAnimationFrame',(handle:number)=>{frames.delete(handle);});
 hold=true;await f.seek(45,'post');await waitFor(()=>expect(pending).toHaveLength(1));
 expect(f.bridge.projected().cursor.seq).not.toBe(priorSeq);
 // Clock/score are leaf subscribers; the public projection must catch up before the next paint.
 expect(frames.size).toBeGreaterThan(0);
 await act(async()=>{const callbacks=[...frames.values()];frames.clear();callbacks.forEach(callback=>callback(performance.now()));});
 expect(document.querySelector('[data-script-ready]')).not.toBeNull();
 expect(document.querySelector('.match-clock-value')?.textContent).toBe('Half-time');
 expect(document.querySelector('.trade-buy-action')?.hasAttribute('disabled')).toBe(true);
 expect(document.querySelector('.ticket-outcome-price')?.textContent).toContain('—');
 expect(quoteCalls).toBe(before);
 const read=pending.shift()!;await act(async()=>read.resolve(await base!.getChain(read.terms)));
 const selected=f.bridge.control.getSnapshot().selectedMarketId!,key=f.seed.specOf.get(selected)!,stop=f.port.current().stopAt(45,'post'),price=fixed(f.port.current().sides(key,stop)[0].priceQ64,1n<<64n,3);
 await waitFor(()=>expect(document.querySelector('.ticket-outcome-price')?.textContent).toContain(price));
 await waitFor(()=>expect(quoteCalls).toBeGreaterThan(before));
 await waitFor(()=>expect(document.querySelector('.trade-buy-action')?.hasAttribute('disabled')).toBe(false));
 expect(document.querySelector('[data-script-ready]')).not.toBeNull();
});
it('a slow MODEL chain cannot leave the old open question under a new settled clock and analytics frame',async()=>{
 let hold=false;const pending:Array<{resolve:(value:ChainAdmission)=>void}>=[];
 const f=await fixture(30,runtime=>({...runtime,getChain:terms=>hold?new Promise<ChainAdmission>(resolve=>pending.push({resolve})):runtime.getChain(terms)}));
 await f.select('eq-arg-h1');await act(async()=>f.bridge.control.setFollow(false));
 expect(document.querySelector('.market-question-state')).toBeNull();
 const priorPoints=Number(document.querySelector('.market-chart-plot svg')?.getAttribute('data-point-count')??0);
 hold=true;await f.seek(45,'post');await waitFor(()=>expect(pending).toHaveLength(1));
 const stop=f.port.current().stopAt(45,'post'),score=f.port.current().match(stop).score;
 await waitFor(()=>expect(document.querySelector('.market-question-state')?.textContent).toMatch(/Settled:/));
 expect(document.querySelector('.match-clock-value')?.textContent).toBe('Half-time');
 expect(document.querySelector('.featured-score-number')?.textContent).toContain(`${score[0]} – ${score[1]}`);
 expect(document.querySelector('.ds35-mm-row[aria-current="true"]')?.getAttribute('data-status')).toBe('settled');
 await waitFor(()=>expect(Number(document.querySelector('.market-chart-plot svg')?.getAttribute('data-point-count')??0)).toBeGreaterThan(priorPoints));
 const market=f.seed.markets.find(market=>market.marketId===f.seed.ids.get('eq-arg-h1'))!;
 const closed=scriptMarketWindowAt(market,f.bridge.control.getMoments(),f.bridge.control.getSnapshot().committed)?.closedAt;
 expect(closed).not.toBeNull();
 expect(document.querySelector('.market-chart-plot svg desc')?.textContent).toContain(`At ${closed!.minute}′:`);
 expect(document.querySelector('.market-data')?.textContent).not.toContain('Release to update');
 expect(document.querySelector('.ticket-outcome-price')?.textContent).toContain('—');
 expect(document.querySelector('.trade-buy-action')?.hasAttribute('disabled')).toBe(true);
});
it('a slow tick-only Play read keeps the prior review visible but cannot sign it until the fresh chain arrives',async()=>{
 const frames=new Map<number,FrameRequestCallback>();let id=0,now=Date.UTC(2026,9,13,12,0),hold=false,base:PurchaseRuntime|null=null;
 const quoteResults:string[]=[];
 const pending:Array<{terms:Parameters<PurchaseRuntime['getChain']>[0];resolve:(value:ChainAdmission)=>void}>=[];
 const f=await fixture(30,runtime=>{base=runtime;return {...runtime,getChain:terms=>hold?new Promise<ChainAdmission>(resolve=>pending.push({terms,resolve})):runtime.getChain(terms),quote:async(draft,chain)=>{try{const result=await runtime.quote(draft,chain);quoteResults.push('ok '+result.review.modelStateKey);return result;}catch(error){quoteResults.push('error '+String(error));throw error;}}};},{
  raf:callback=>{frames.set(++id,callback);return id;},caf:handle=>{frames.delete(handle);},now:()=>now
 });
 fireEvent.change(document.querySelector<HTMLInputElement>('.trade-amount-input input')!,{target:{value:'25'}});
 await waitFor(()=>expect(document.querySelector('.trade-summary')).not.toBeNull());
 const projectionSeq=f.bridge.projected().cursor.seq;
 await act(async()=>{f.bridge.control.play();now+=125;const callbacks=[...frames.values()];frames.clear();callbacks.forEach(callback=>callback(now));});
 expect(f.bridge.control.getSnapshot().tick).toBe(1);
 expect(f.bridge.projected().cursor.seq).toBe(projectionSeq);
 await waitFor(()=>expect(document.querySelector<HTMLButtonElement>('.trade-buy-action')?.disabled).toBe(false));
 await waitFor(()=>expect(document.querySelector('.trade-buy-action')?.getAttribute('aria-disabled')).not.toBe('true')).catch(()=>{
  const action=document.querySelector<HTMLButtonElement>('.trade-buy-action');
  throw Error(JSON.stringify({tick:f.bridge.control.getSnapshot().tick,playing:f.bridge.control.getSnapshot().playing,stateKey:document.querySelector('.ticket-model-at')?.textContent,action:action?.textContent,disabled:action?.disabled,ariaDisabled:action?.getAttribute('aria-disabled'),summary:document.querySelector('.trade-summary')?.textContent,quote:f.bridge.port.purchaseQuoteAttempts(),quoteResults,feedback:document.querySelector('.ticket-action')?.textContent}));
 });
 const reviewText=document.querySelector('.trade-summary')!.textContent;
 hold=true;
 // A second tick requests a delayed chain while keeping the same public projection.
 await act(async()=>{now+=125;const callbacks=[...frames.values()];frames.clear();callbacks.forEach(callback=>callback(now));});
 await waitFor(()=>expect(pending).toHaveLength(1));
 await act(async()=>new Promise(resolve=>setTimeout(resolve,35)));
 expect(document.querySelector('.trade-summary')?.textContent).toBe(reviewText);
 const buy=document.querySelector<HTMLButtonElement>('.trade-buy-action')!;
 expect(buy.disabled).toBe(false);expect(buy.getAttribute('aria-disabled')).toBe('true');
 fireEvent.click(buy);expect(f.bridge.shell().walletRequest).toBeNull();
 const read=pending.shift()!;await act(async()=>read.resolve(await base!.getChain(read.terms)));
 await waitFor(()=>expect(f.bridge.shell().walletRequest).not.toBeNull());
 await act(async()=>f.bridge.resolveWallet(false));
});
it('a real 150 ms hold commit publishes its accepted projection while the pointer is still down',async()=>{
 const f=await fixture(30),before=f.bridge.projected().cursor.seq;
 await act(async()=>{f.bridge.control.seek(45,{phase:'drag',sub:'post'});});
 await waitFor(()=>expect(f.bridge.control.getSnapshot().committed.minute).toBe(45),{timeout:1000});
 expect(f.bridge.control.getSnapshot().dragging).toBe(true);
 expect(f.bridge.projected().cursor.seq).not.toBe(before);
 await waitFor(()=>expect(document.querySelector('[data-script-ready]')).not.toBeNull());
 expect(document.querySelector('.match-clock-value')?.textContent).toBe('Half-time');
 expect(document.querySelector('.trade-buy-action')?.hasAttribute('disabled')).toBe(true);
 await act(async()=>{f.bridge.control.seek(45,{phase:'commit',sub:'post'});});
});
it('A→B→A at one MODEL state key revokes the old review and waits for a fresh quote',async()=>{
 let hold=false,release:(()=>void)|null=null;const f=await fixture(30,runtime=>({...runtime,quote:async(draft,chain)=>{
  const result=await runtime.quote(draft,chain);
  if(hold)await new Promise<void>(resolve=>{release=resolve;});
  return result;
 }}));
 await f.select('eq-arg-h1');fireEvent.change(document.querySelector<HTMLInputElement>('.trade-amount-input input')!,{target:{value:'25'}});
 await waitFor(()=>expect(document.querySelector('.trade-summary')).not.toBeNull());
 const seq=f.bridge.projected().cursor.seq,oldTokens=document.querySelector('.ticket-quote dd')?.textContent;
 hold=true;await act(async()=>{
  expect(f.bridge.control.selectMarket(f.seed.ids.get('ng-h1')!)).toBe(true);
  expect(f.bridge.control.selectMarket(f.seed.ids.get('eq-arg-h1')!)).toBe(true);
 });
 expect(f.bridge.projected().cursor.seq).toBe(seq);
 await waitFor(()=>expect(release).not.toBeNull());
 expect(document.querySelector('.ticket-quote dd')?.textContent).toBe('—');
 expect(document.querySelector('.trade-buy-action')?.hasAttribute('disabled')).toBe(true);
 fireEvent.click(document.querySelector<HTMLButtonElement>('.trade-buy-action')!);
 expect(f.bridge.shell().walletRequest).toBeNull();
 await act(async()=>release!());
 await waitFor(()=>expect(document.querySelector('.ticket-quote dd')?.textContent).toBe(oldTokens));
 await waitFor(()=>expect(document.querySelector<HTMLButtonElement>('.trade-buy-action')?.disabled).toBe(false));
 fireEvent.click(document.querySelector<HTMLButtonElement>('.trade-buy-action')!);
 await waitFor(()=>expect(f.bridge.shell().walletRequest).not.toBeNull());
 await act(async()=>f.bridge.resolveWallet(false));
});
it('A→B→A cannot reuse the old A publication while a fresh same-key chain is pending',async()=>{
 let holdA=false,marketA:string|null=null,base:PurchaseRuntime|null=null,quoteCalls=0;
 const pending:Array<{terms:Parameters<PurchaseRuntime['getChain']>[0];resolve:(value:ChainAdmission)=>void}>=[];
 const f=await fixture(30,runtime=>{base=runtime;return {...runtime,
  getChain:terms=>holdA&&terms.marketId===marketA?new Promise<ChainAdmission>(resolve=>pending.push({terms,resolve})):runtime.getChain(terms),
  quote:(draft,chain)=>{quoteCalls++;return runtime.quote(draft,chain);}
 };});
 marketA=f.seed.ids.get('eq-arg-h1')!;await f.select('eq-arg-h1');
 fireEvent.change(document.querySelector<HTMLInputElement>('.trade-amount-input input')!,{target:{value:'25'}});
 await waitFor(()=>expect(document.querySelector('.trade-summary')).not.toBeNull());
 const before=quoteCalls,seq=f.bridge.projected().cursor.seq;
 holdA=true;
 await act(async()=>{
  expect(f.bridge.control.selectMarket(f.seed.ids.get('ng-h1')!)).toBe(true);
  expect(f.bridge.control.selectMarket(f.seed.ids.get('eq-arg-h1')!)).toBe(true);
 });
 expect(f.bridge.projected().cursor.seq).toBe(seq);
 await waitFor(()=>expect(pending).toHaveLength(1));
 fireEvent.change(document.querySelector<HTMLInputElement>('.trade-amount-input input')!,{target:{value:'26'}});
 await act(async()=>new Promise(resolve=>setTimeout(resolve,225)));
 expect(quoteCalls,'old A publication cannot admit a new quote').toBe(before);
 fireEvent.click(document.querySelector<HTMLButtonElement>('.trade-buy-action')!);
 expect(f.bridge.shell().walletRequest).toBeNull();
 const read=pending.shift()!;await act(async()=>read.resolve(await base!.getChain(read.terms)));
 fireEvent.change(document.querySelector<HTMLInputElement>('.trade-amount-input input')!,{target:{value:'25'}});
 await waitFor(()=>expect(quoteCalls).toBeGreaterThan(before));
 await waitFor(()=>expect(document.querySelector<HTMLButtonElement>('.trade-buy-action')?.disabled).toBe(false));
 fireEvent.click(document.querySelector<HTMLButtonElement>('.trade-buy-action')!);
 await waitFor(()=>expect(f.bridge.shell().walletRequest).not.toBeNull());
 await act(async()=>f.bridge.resolveWallet(false));
});
it('same-sequence MODEL selection rejects a foreign or late chain without an old-market price or wallet action',async()=>{
 let blocked:string|null=null,base:PurchaseRuntime|null=null;const pending:Array<{terms:Parameters<PurchaseRuntime['getChain']>[0];resolve:(value:ChainAdmission)=>void;reject:(reason:Error)=>void}>=[];
 const f=await fixture(30,runtime=>{base=runtime;return {...runtime,getChain:terms=>terms.marketId===blocked?new Promise<ChainAdmission>((resolve,reject)=>pending.push({terms,resolve,reject})):runtime.getChain(terms)};});
 await f.select('eq-arg-h1');await waitFor(()=>expect(document.querySelector('.ticket-outcome-price')?.textContent).not.toContain('—'));
 const seq=f.bridge.projected().cursor.seq,oldPrice=document.querySelector('.ticket-outcome-price')?.textContent;
 blocked=f.seed.ids.get('ng-h1')!;await f.select('ng-h1');expect(f.bridge.projected().cursor.seq).toBe(seq);
 await waitFor(()=>expect(pending).toHaveLength(1));expect(document.querySelector('.trade-buy-action')?.hasAttribute('disabled')).toBe(true);
 expect(document.querySelector('.ticket-outcome-price')?.textContent).not.toBe(oldPrice);
 await f.select('eq-arg-h1');await waitFor(()=>expect(document.querySelector('.ticket-outcome-price')?.textContent).toBe(oldPrice));
 const late=pending.shift()!;await act(async()=>late.resolve(await base!.getChain(late.terms)));
 expect(document.querySelector('.market-question')?.textContent).toContain(f.seed.labels.get('eq-arg-h1'));
 expect(document.querySelector('.ticket-outcome-price')?.textContent).toBe(oldPrice);
 blocked=f.seed.ids.get('eq-arg-h1')!;
 for(const variant of ['market','hash','state','slot','reject'] as const){
  await f.select('ng-h1');await f.select('eq-arg-h1');await waitFor(()=>expect(pending).toHaveLength(1));
  const wrong=pending.shift()!,chain=await base!.getChain(wrong.terms);
  await act(async()=>{
   if(variant==='reject')wrong.reject(Error('MODEL read rejected'));
   else wrong.resolve(variant==='market'?{...chain,terms:{...chain.terms,marketId:'f'.repeat(64)}}:variant==='hash'?{...chain,terms:{...chain.terms,termsHash:'f'.repeat(64)}}:variant==='state'?{...chain,modelStateKey:'29#0'}:{...chain,contextSlot:chain.contextSlot+1n});
  });
  expect(document.querySelector('.trade-buy-action')?.hasAttribute('disabled')).toBe(true);
  expect(document.querySelector('.ticket-outcome-price')?.textContent).toContain('—');
  expect(pending).toHaveLength(0);
 }
});
it('chart legend and ticket have the same engine price at every open stop without remounting',async()=>{
 const f=await fixture(),plot=document.querySelector('.market-chart-plot');let checks=0;
 for(const key of ['eq-arg-h1','ng-h1','eq-eng-h2','ng-h2'])for(const stop of baseline.stops){
  if(baseline.market(key,stop.index).status!=='open')continue;await f.seek(stop.minute,stop.sub??undefined);await f.select(key);
  const price=fixed(baseline.sides(key,stop.index)[0].priceQ64,1n<<64n,3);
  await waitFor(()=>expect(document.querySelector('.ticket-outcomes button:first-child .ticket-outcome-price')?.textContent).toContain(price));
  expect(document.querySelector('.market-chart-legend-item:first-child .market-chart-legend-price')?.textContent).toBe(price);expect(document.querySelector('.market-chart-plot')).toBe(plot);checks++;
 }
 expect(checks).toBeGreaterThanOrEqual(60);expect(vi.mocked(fetch)).not.toHaveBeenCalled();
},30000);
it('Activity, holders and Results render committed data and neutralize a backward frame',async()=>{
 const f=await fixture();await f.buy();await f.seek(45,'post');/* operator 2026-10-14 round 2 (6a): Follow leaves the finished market (newest open, else main); the user clicks back to review it. */await waitFor(()=>expect(f.bridge.control.getSnapshot().selectedMarketId).not.toBe(f.seed.ids.get('eq-arg-h1')));await f.select('eq-arg-h1');const source=document.querySelector('.market-data')!;expect(source.textContent).toContain('MODEL settlement');expect(document.body.textContent).not.toContain('Source error');
 await f.seek(29);expect(document.querySelector('.market-result')).toBeNull();
 const query=f.bridge.client.getQueryCache().getAll().find(q=>q.queryKey[0]==='market-analytics'&&q.queryKey[2]===f.seed.ids.get('eq-arg-h1'))!,data=query.state.data as MarketAnalyticsData;
 expect(data.activity.rows.every(row=>row.kind==='activity'&&Number(row.causal_id.slot)<=baseline.stopAt(29))).toBe(true);
 fireEvent.click(screen.getByRole('tab',{name:/Activity/}));expect(document.querySelector('.market-data')?.textContent).not.toContain('MODEL settlement');
 await f.seek(45,'post');act(()=>f.bridge.control.seek(29,{phase:'drag'}));expect(document.querySelector('.market-data')?.textContent).toBe('Release to update');expect(document.querySelector('.market-result')).toBeNull();/* operator 2026-10-25: first goal at 12′, settled payout 47.73 -> 47.73 */expect(document.body.textContent).not.toContain('47.73');
});
it('R24 payout, gain, value and five-minute delta use the engine owners',async()=>{
 const f=await fixture();await f.buy();
 for(const minute of [30,35,37]){await f.seek(minute);const timeline=f.port.current(),stop=timeline.stopAt(minute),position=timeline.position('eq-arg-h1',stop)!,leg=position.legs[0],payout=leg.payoutIfWinsNow!,delta=timeline.payoutDelta5('eq-arg-h1',stop,0);
  /* operator 2026-10-14 round 3: "$" amounts ("≈ $X"); the gain line reads "+$G · ROI" (≤ +100% percent, above it the payout ÷ paid multiple). Payout and gain stay engine-bound. */await waitFor(()=>expect(document.querySelector('.your-position-pay-figure b')?.textContent).toBe('≈ $'+cents(payout)));
  const gain=payout-leg.gross;/* operator 2026-10-14 round 3 */expect(document.querySelector('.your-position-pay-sub')?.textContent).toBe(`${gain<0n?'−':gain>0n?'+':''}$${cents(gain)} · ${roiDisplay(gain,leg.gross).text}`);
  /* operator 2026-10-14 MVP-DEMO: the position card no longer shows the indicative 'Value est.' line (MODEL appears once, in the header); payout, gain and delta stay engine-bound. */expect(document.querySelector('.your-position-model-value')).toBeNull();
  /* operator 2026-10-14 round 3: "$" in the 5′ delta */if(delta!==null&&delta>0n)expect(document.querySelector('.your-position-delta5')?.textContent).toBe('▲ +$'+cents(delta)+' in 5′');else expect(document.querySelector('.your-position-delta5')).toBeNull();
 }
 expect(document.body.textContent).not.toMatch(/Floor|minimum payout/i);
});
it('Won and ghost states preserve the App, chart and local journal; reset clears in place',async()=>{
 const f=await fixture(),shell=document.querySelector('.app-shell'),plot=document.querySelector('.market-chart-plot');await f.buy();await f.seek(45,'post');/* operator 2026-10-14 round 2 (6a): Follow moved off eq-arg-h1 once it finished; reselect it to read the result. */await waitFor(()=>expect(f.bridge.control.getSnapshot().selectedMarketId).not.toBe(f.seed.ids.get('eq-arg-h1')));await f.select('eq-arg-h1');/* operator 2026-10-25: first goal at 12′; engine settlement.total for the 25.00 Yes buy at 30' is 47.729855 (was 102.827167) */await waitFor(()=>expect(document.querySelector('.your-position[data-model]')?.textContent).toContain('47.73'));/* operator 2026-10-14 round 3: the settled card reads badge 'You won', '<winner> won', P&L + ROI (+$22.73 = 47.73 − 25.00; ROI +91 % — up to +100 % reads as a percent) and 'Payout $X · final' below. */{const result=document.querySelector('.your-position-result[data-result=won][data-phase=final]')!;expect(result.querySelector('.your-position-badge')?.textContent).toBe('You won');expect(result.querySelector('.your-position-result-when')?.textContent).toBe('Yes won');expect(result.querySelector('.your-position-result-figure')?.textContent).toBe('+$22.73+91%');expect(result.querySelector('.your-position-result-sub')?.textContent).toBe('Payout $47.73 · final');expect(result.textContent).not.toMatch(/If Yes wins|≈|in 5′/);}expect(document.querySelector('.your-position-result-figure')?.getAttribute('title')).toContain('47.729855');
 await f.seek(29);expect(document.querySelector('.your-position[data-model]')?.textContent).toContain('Not filled yet');expect(document.querySelector('.your-position[data-model]')?.textContent).not.toContain('47.73');
 await act(async()=>f.bridge.control.resetEntries());await waitFor(()=>expect(f.bridge.port.journal()).toHaveLength(0));expect(f.port.current().entries).toHaveLength(0);expect(document.querySelector('.your-position[data-model]')).toBeNull();expect(document.querySelector('.app-shell')).toBe(shell);expect(document.querySelector('.market-chart-plot')).toBe(plot);
});
it('88 VAR retains healthy source and replay honesty without MODEL toast or Share',async()=>{
 const f=await fixture();await f.buy();await f.seek(88,'post');await f.select('eq-eng-h2');expect(document.body.textContent).not.toContain('Source error');expect(document.body.textContent).not.toMatch(/\bLIVE\b/);expect(document.body.textContent).toContain('MODEL PREVIEW');expect(document.querySelector('.clock-live')).toBeNull();expect(screen.queryByRole('button',{name:/Share/})).toBeNull();expect(document.querySelector('ol.ui-toast-viewport')?.textContent??'').toBe('');
});
