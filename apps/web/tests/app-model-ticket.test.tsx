/** Synthetic caller controls: the purchase hook itself is the real implementation. */
import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import type {AnalyticsPositionRow,JournalRecord} from '@flashpoint/client';
import type {MarketAnalyticsData} from '../src/api/market-queries';
import type {PurchaseFlowArgs} from '../src/flows/purchase-flow';
import type {YourPositionProps} from '../src/purchases/your-position';
import {App,type PurchaseRuntime} from '../src/app';
import type {MatchMoment,MatchTimeControl,ScriptMarket,TimeEntries,TimeSnapshot} from '../src/markets/time-control';
import {nativeProjection,simulatedChain,simulatedQuote} from './fixtures/synthetic-wallet';
import {operationFixture} from './fixtures/operations';
const seen=vi.hoisted(()=>({args:null as PurchaseFlowArgs|null,flow:null as ReturnType<typeof import('../src/flows/purchase-flow').usePurchaseFlow>|null,position:null as YourPositionProps|null,analytics:null as MarketAnalyticsData|null}));
vi.mock('../src/flows/purchase-flow',async original=>{const actual=await original<typeof import('../src/flows/purchase-flow')>();return {...actual,usePurchaseFlow:(args:PurchaseFlowArgs)=>{seen.args=args;const value=actual.usePurchaseFlow(args);seen.flow=value;return value;}};});
vi.mock('../src/purchases/your-position',async original=>{const actual=await original<typeof import('../src/purchases/your-position')>();return {...actual,YourPosition:(props:YourPositionProps)=>{seen.position=props;return <actual.YourPosition {...props}/>;}};});
vi.mock('../src/api/market-queries',()=>({useMarketAnalytics:()=>({state:'ready',data:seen.analytics,reason:null,refresh:()=>{}})}));
const endpoint='http://127.0.0.1:4173',Q=1n<<64n;
const modelChain=(terms:Parameters<typeof simulatedChain>[0])=>({...simulatedChain(terms),contextSlot:BigInt(nativeProjection.context_slot!)});
beforeEach(()=>{vi.stubGlobal('crypto',webcrypto);vi.stubGlobal('fetch',vi.fn(async()=>{throw Error('Synthetic controls forbid network');}));history.replaceState(null,'','/e2e/fixtures/fp039-match.html');seen.args=null;seen.flow=null;seen.position=null;seen.analytics=null;});
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();history.replaceState(null,'','/');});
function fixture(withEntry=false,settles=false){
 const base=structuredClone(nativeProjection);base.cursor.seq='10';base.match={period:'first_half',clock_ms:'1800000',score:[1,0],timeline:[],var_active:false,healthy:true};base.markets=base.markets.slice(0,2);
 const markets:ScriptMarket[]=base.markets.map((row,index)=>({marketId:row.market_id,terms:{market_id:row.market_id,terms_hash:row.terms_hash,question_key:row.question_key,original_terms:row.original_terms},question:'MODEL',kind:index===0?'equalizer':'next_goal',followRank:index===0?0:1,period:1,birth:{minute:28,sub:'post'},end:{minute:45,sub:'post'}}));
 let snapshot:TimeSnapshot={minute:30,sub:null,committed:{minute:30,sub:null},period:'first_half',score:[1,0],varActive:false,dragging:false,playing:false,follow:true,held:false,speed:1,selectedMarketId:base.markets[0]!.market_id,projectionSeq:'10'};
 let entries:TimeEntries={revision:withEntry?1:0,entries:withEntry?[{id:'entry-1',marketId:base.markets[0]!.market_id,outcome:0,at:{minute:29,sub:null},grossMicro:25_000_000n,sharesQ64:25n*Q,curvePriceQ64:Q}]:[]};const listeners=new Set<()=>void>();
 const set=(patch:Partial<TimeSnapshot>,emit=true)=>{snapshot={...snapshot,...patch};if(emit)listeners.forEach(listener=>listener());};
 const moments:readonly MatchMoment[]=settles?[{id:'synthetic-settle',kind:'settle',marketId:base.markets[0]!.market_id,at:{minute:45,sub:'post'}}]:[];
 const control:MatchTimeControl={subscribe:listener=>{listeners.add(listener);return()=>{listeners.delete(listener);};},getSnapshot:()=>snapshot,getEntries:()=>entries,getMoments:()=>moments,markets,kickoffUnix:0n,evidence:{label:'MODEL PREVIEW',currency:'TEST USDC',wallet:'MODEL wallet'},seek:()=>{},stepMoment:()=>{},play:()=>{},pause:()=>{},setSpeed:()=>{},setFollow:()=>{},selectMarket:vi.fn(()=>true),resetEntries:vi.fn(()=>{entries={revision:entries.revision+1,entries:[]};listeners.forEach(listener=>listener());}),setHold:vi.fn(held=>{if(snapshot.held!==held)set({held});})};
 let resolveSubmit!:(record:ReturnType<typeof operationFixture>)=>void;const submit=vi.fn(()=>new Promise<ReturnType<typeof operationFixture>>(resolve=>{resolveSubmit=resolve;}));
 let journalRows:readonly JournalRecord[]=[];const list=vi.fn(async()=>journalRows);
 const runtime:PurchaseRuntime={invalidate:()=>{},getPayer:()=> '11111111111111111111111111111111',getChain:async terms=>({...modelChain(terms),modelStateKey:`30#${entries.revision}`}),quote:async(draft,chain)=>({...simulatedQuote(draft,chain),review:{...simulatedQuote(draft,chain).review,modelStateKey:`30#${entries.revision}`}}),submit,list,track:async()=>{}};
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0,staleTime:Infinity}}});client.setQueryData(['markets',endpoint],base);
 return {control,set,runtime,base,client,submit,list,setJournalRows:(rows:readonly JournalRecord[])=>{journalRows=rows;},resolve:()=>resolveSubmit(operationFixture('reserved')),view:(payout?: (id:string)=>ReadonlyMap<number,bigint|null>)=><QueryClientProvider client={client}><App endpoint={endpoint} runtime={runtime} timeControl={control} modelPayoutDelta5={payout}/></QueryClientProvider>};
}
async function admitted(){await waitFor(()=>expect(seen.args?.terms).not.toBeNull());await waitFor(()=>expect(seen.args?.getAdmissionReason()).toBeNull());}
test('App passes a live model key getter which sees a change before any emit or chain render',async()=>{
 const f=fixture();render(f.view());await admitted();const args=seen.args!;expect(args.chain?.modelStateKey).toBe('30#0');expect(args.getModelStateKey?.()).toBe('30#0');f.set({committed:{minute:31,sub:null}},false);expect(args.chain?.modelStateKey).toBe('30#0');expect(args.getModelStateKey?.()).toBe('31#0');
});
test('MODEL hides an old chain price and pool after a backward commit until the current key is read',async()=>{
 const f=fixture(),q=1n<<64n;
 f.set({minute:31,committed:{minute:31,sub:null}},false);
 let key='31#0';
 const economics={reserveR:135_877_000_000n,totalGross:135_877_000_000n,buyCount:2n,outcomes:[{r:50_000_000n,s:25n*q,p:3n*q},{r:50_000_000n,s:25n*q,p:7n*q}]};
 vi.spyOn(f.runtime,'getChain').mockImplementation(async terms=>({...modelChain(terms),modelStateKey:key,economics}));
 render(f.view());await admitted();
 await waitFor(()=>expect(document.querySelector('.market-question-facts b')?.textContent).toBe('135,877'));
 expect(document.querySelectorAll('.ticket-outcome-price')[0]?.textContent).toContain('3.000');
 act(()=>f.set({minute:30,committed:{minute:30,sub:null},dragging:true}));
 await waitFor(()=>expect(document.querySelector('.ticket-model-at')?.textContent).toBe('At 30′ · MODEL'));
 expect(document.querySelector('.market-question-facts b')).toBeNull();
 expect([...document.querySelectorAll('.ticket-outcome-price')].map(node=>node.textContent)).not.toContainEqual(expect.stringContaining('3.000'));
 expect([...document.querySelectorAll('.ticket-outcome-price')].map(node=>node.textContent)).not.toContainEqual(expect.stringContaining('7.000'));
 expect([...document.querySelectorAll('.ticket-outcome-multiple')].every(node=>node.textContent?.includes('NOW —'))).toBe(true);
 key='30#1';act(()=>f.control.resetEntries());
 await waitFor(()=>expect(document.querySelector('.market-question-facts b')?.textContent).toBe('135,877'));
 expect(document.querySelectorAll('.ticket-outcome-price')[0]?.textContent).toContain('3.000');
});
test('MODEL rejects same-key economics from another selected market',async()=>{
 const f=fixture(),first=f.base.markets[0]!,second=f.base.markets[1]!,q=1n<<64n;
 f.set({selectedMarketId:second.market_id},false);
 const quote=vi.spyOn(f.runtime,'quote');
 const foreign=vi.spyOn(f.runtime,'getChain').mockImplementation(async terms=>({...modelChain({...terms,marketId:first.market_id,termsHash:first.terms_hash}),modelStateKey:'30#0',economics:{reserveR:135_877_000_000n,totalGross:135_877_000_000n,buyCount:2n,outcomes:[{r:50_000_000n,s:25n*q,p:3n*q},{r:50_000_000n,s:25n*q,p:7n*q}]}}));
 render(f.view());
 await waitFor(()=>expect(seen.args?.terms?.marketId).toBe(second.market_id));
 await waitFor(()=>expect(foreign).toHaveBeenCalledTimes(1));await act(async()=>{await foreign.mock.results[0]!.value;});
 expect(seen.args?.chain).toBeNull();
 await waitFor(()=>expect(screen.getByRole('heading',{level:1}).textContent).toBeTruthy());
 expect(screen.getByRole('heading',{level:1}).id).toBe('question-'+second.market_id);
 expect(document.querySelector('.market-question-facts b')).toBeNull();
 fireEvent.change(screen.getByRole('textbox',{name:/Amount/}),{target:{value:'25'}});
 const cta=document.querySelector<HTMLButtonElement>('.glass-cta')!;expect(cta.getAttribute('aria-disabled')).toBe('true');fireEvent.click(cta);expect(quote).not.toHaveBeenCalled();
});
test('MODEL same-stop drag hides committed tick economics until release',async()=>{
 const f=fixture(),q=1n<<64n;
 f.set({tick:4},false);
 vi.spyOn(f.runtime,'getChain').mockImplementation(async terms=>({...modelChain(terms),modelStateKey:'30.4#0',economics:{reserveR:135_877_000_000n,totalGross:135_877_000_000n,buyCount:2n,outcomes:[{r:50_000_000n,s:25n*q,p:3n*q},{r:50_000_000n,s:25n*q,p:7n*q}]}}));
 render(f.view());await waitFor(()=>expect(document.querySelector('.market-question-facts b')?.textContent).toBe('135,877'));
 act(()=>f.set({dragging:true}));
 expect(document.querySelector('.market-question-facts b')).toBeNull();
 expect([...document.querySelectorAll('.ticket-outcome-price')].every(node=>node.textContent?.includes('—'))).toBe(true);
 expect(document.querySelector('.market-question')?.textContent).toContain('Release to update');
});
test('MODEL rejects same-key economics with another terms hash for the selected market',async()=>{
 const f=fixture(),first=f.base.markets[0]!,otherHash=f.base.markets[1]!.terms_hash,q=1n<<64n;
 const quote=vi.spyOn(f.runtime,'quote');
 const foreign=vi.spyOn(f.runtime,'getChain').mockImplementation(async terms=>({...modelChain({...terms,termsHash:otherHash}),modelStateKey:'30#0',economics:{reserveR:135_877_000_000n,totalGross:135_877_000_000n,buyCount:2n,outcomes:[{r:50_000_000n,s:25n*q,p:3n*q},{r:50_000_000n,s:25n*q,p:7n*q}]}}));
 render(f.view());
 await waitFor(()=>expect(foreign).toHaveBeenCalledTimes(1));await act(async()=>{await foreign.mock.results[0]!.value;});
 expect(seen.args?.chain).toBeNull();
 expect(screen.getByRole('heading',{level:1}).id).toBe('question-'+first.market_id);
 expect(document.querySelector('.market-question-facts b')).toBeNull();
 fireEvent.change(screen.getByRole('textbox',{name:/Amount/}),{target:{value:'25'}});
 const cta=document.querySelector<HTMLButtonElement>('.glass-cta')!;expect(cta.getAttribute('aria-disabled')).toBe('true');fireEvent.click(cta);expect(quote).not.toHaveBeenCalled();
});
test('a forward MODEL tick preserves the ticket controls while old economics are hidden and buying is blocked',async()=>{
 const f=fixture(),q=1n<<64n;
 vi.spyOn(f.runtime,'getChain').mockImplementation(async terms=>({...modelChain(terms),modelStateKey:'30#0',economics:{reserveR:1_234_000_000n,totalGross:1_234_000_000n,buyCount:1n,outcomes:[{r:1_000_000n,s:q,p:3n*q},{r:1_000_000n,s:q,p:7n*q}]}}));
 render(f.view());await admitted();
 fireEvent.change(screen.getByRole('textbox',{name:/Amount/}),{target:{value:'25'}});
 await waitFor(()=>expect(screen.getByRole('region',{name:'Purchase summary'})).toBeTruthy());
 expect(document.querySelectorAll('.ticket-outcome-price')[0]?.textContent).toContain('3.000');
 act(()=>f.set({minute:31,committed:{minute:31,sub:null},playing:true}));
 await waitFor(()=>expect(document.querySelector('.ticket-model-at')?.textContent).toBe('At 31′ · MODEL'));
 expect(screen.getAllByRole('radio')[0]?.hasAttribute('disabled')).toBe(false);
 expect([...document.querySelectorAll('.ticket-outcome-price')].every(node=>node.textContent?.includes('—'))).toBe(true);
 expect(document.querySelector('.trade-feedback')?.textContent).toContain('Purchase unavailable. Refresh the market and try again.');
 expect(document.querySelector<HTMLButtonElement>('.glass-cta')?.getAttribute('aria-disabled')).toBe('true');
});
test('an actual pending purchase holds TC and blocks chip selection until completion',async()=>{
 const f=fixture();render(f.view());await admitted();await act(async()=>{await seen.flow!.quote({gross:400001n,outcome:0,toleranceBps:200,referrer:null});});expect(seen.flow!.displayed).not.toBeNull();let signed!:Promise<void>;act(()=>{signed=seen.flow!.sign(seen.flow!.displayed!);});await waitFor(()=>expect(f.control.getSnapshot().held).toBe(true));
 // Operator 2026-10-14 round 2: the chips strip is gone; the NEW cue on the question line is the held-blocked selection button.
 const chip=document.querySelector<HTMLButtonElement>('.ds35-new-market')!;expect(chip.disabled).toBe(true);fireEvent.click(chip);expect(f.control.selectMarket).not.toHaveBeenCalled();expect(f.submit).toHaveBeenCalledTimes(1);await act(async()=>{f.resolve();await signed;});await waitFor(()=>expect(f.control.getSnapshot().held).toBe(false));
});
test('engine-owned payout delta reaches model position and is not recomputed on frame changes',async()=>{
 const f=fixture(true),delta=new Map<number,bigint|null>([[0,3_400_000n],[1,null]]),read=vi.fn(()=>delta);render(f.view(read));await admitted();await waitFor(()=>expect(seen.position?.model?.payoutDelta5).toBe(delta));const calls=read.mock.calls.length;
 act(()=>f.set({minute:29,dragging:true}));expect(read.mock.calls.length).toBe(calls);act(()=>f.set({minute:31,dragging:false,committed:{minute:31,sub:null}}));await waitFor(()=>expect(read.mock.calls.length).toBeGreaterThan(calls));expect(seen.position?.model?.source).toBe(f.control);
});
test('MODEL header applies on the social route and TC has no Activity or Share surface',async()=>{
 const f=fixture();render(f.view());await admitted();expect(screen.getByRole('link',{name:'Match'})).toBeTruthy();expect(screen.getByText('MODEL · TEST USDC')).toBeTruthy();expect(screen.queryByRole('region',{name:'Activity'})).toBeNull();expect(document.querySelector('[data-testid="activity-toast"]')).toBeNull();expect(screen.queryByRole('button',{name:/^Share/})).toBeNull();fireEvent.click(screen.getByRole('link',{name:'Leaderboard'}));expect(screen.getByRole('link',{name:'Match'})).toBeTruthy();expect(screen.getByText('MODEL · TEST USDC')).toBeTruthy();
});
test('MODEL reset-to-empty re-lists the existing journal source without an App remount',async()=>{
 const f=fixture(true),record=operationFixture('finalized');f.setJournalRows([record]);render(f.view());await admitted();await waitFor(()=>expect(seen.flow?.records).toHaveLength(1));const before=f.list.mock.calls.length;
 f.setJournalRows([]);act(()=>f.control.resetEntries());await waitFor(()=>expect(seen.flow?.records).toHaveLength(0));expect(f.list.mock.calls.length).toBeGreaterThan(before);
});
test('MODEL VOID summary reports the gross refund without null profit arithmetic',async()=>{
 const f=fixture(true,true);render(f.view());await admitted();const terms=seen.args!.terms!;
 const row={kind:'position',wallet:f.runtime.getPayer!(),market_id:terms.marketId,terms_hash:terms.termsHash,status:'void',availability:'available',gross_micro:'25000000',buy_count:'1',outcomes:[{outcome_id:'0',shares_q64:String(25n*Q),entry_gross_micro:'25000000',availability:'unavailable'}],refund_micro:'25000000',profit_micro:'0',result_multiple:null} as unknown as AnalyticsPositionRow;
 const page={availability:'available',binding:{market_id:terms.marketId,terms_hash:terms.termsHash,outcome_ids:terms.outcomes.map(o=>String(o.index)),genesis:'',program:''},coverage:{complete:true,origin_admitted:true,unknown_reasons:[]},as_of_unix:null,expires_at:'0',total_rows:'0'};
 const empty={page:{...page,view:'history'},rows:[]};
 seen.analytics={history:empty,positions:{page:{...page,view:'positions',total_rows:'1'},rows:[row]},activity:empty,profits:empty,multiples:empty,holdersByOutcome:new Map(),names:new Map(),metadataUnavailable:[],metadataLimited:false} as unknown as MarketAnalyticsData;
 act(()=>f.set({minute:45,sub:'post',committed:{minute:45,sub:'post'},period:'half_time'}));
 // Operator 2026-10-14 round 2: the summary formerly on the chip is the settled In this match row's "your result".
 await waitFor(()=>expect(document.querySelector('.ds35-mm-you')?.textContent).toBe('Refunded $25.00'));/* operator 2026-10-14 round 3 */
 // This caller control isolates the summary; the native projection fixture is still paused.
 // Terminal card invariants have separate coherent fixtures in model-position.test.tsx.
 expect(document.querySelector('.ds35-mm-you')?.textContent).not.toMatch(/[+−]|null|NaN/);
});
