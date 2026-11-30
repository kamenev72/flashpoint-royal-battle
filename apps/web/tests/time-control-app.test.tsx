/** Synthetic integration controls; native terms verification and ingress stay real. */
import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {verifyNativeTerms,type MarketsProjection,type NativeTermsInput} from '@flashpoint/client';
import {App,type PurchaseRuntime} from '../src/app';
import {marketDisplay} from '../src/display/teams';
import {termsIdentity,type MatchTimeControl,type ScriptMarket,type TimeEntries,type TimeSnapshot} from '../src/markets/time-control';
import {nativeProjection,simulatedChain,simulatedQuote} from './fixtures/synthetic-wallet';
vi.mock('@flashpoint/client',async original=>{const actual=await original<typeof import('@flashpoint/client')>();return {...actual,verifyNativeTerms:vi.fn(actual.verifyNativeTerms)};});
vi.mock('../src/api/market-queries',()=>({useMarketAnalytics:()=>({state:'ready',data:null,reason:null,refresh:()=>{}})}));
vi.mock('../src/markets/market-view',async original=>{const actual=await original<typeof import('../src/markets/market-view')>();return {...actual,MarketAnalyticsChart:({marketId,emptyLabel}:{marketId:string|null;emptyLabel?:string})=><div className="market-analytics-chart"><div className="market-chart" data-state={marketId===null?'pending':'ready'}><div className="market-chart-plot"><svg><g className="market-chart-series"><path d="M0 0L1 1"/></g></svg></div>{marketId===null&&<p className="market-chart-state">{emptyLabel}</p>}</div></div>};});
const endpoint='http://127.0.0.1:4173';
const modelChain=(terms:Parameters<typeof simulatedChain>[0])=>({...simulatedChain(terms),contextSlot:BigInt(nativeProjection.context_slot!)});
const nativeInput=({market_id,terms_hash,question_key,original_terms}:NativeTermsInput):NativeTermsInput=>({market_id,terms_hash,question_key,original_terms});
beforeEach(()=>{vi.stubGlobal('crypto',webcrypto);vi.stubGlobal('fetch',vi.fn(async()=>{throw Error('Synthetic controls forbid network');}));history.replaceState(null,'','/e2e/fixtures/fp039-match.html');});
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();history.replaceState(null,'','/');});
async function fixture(empty=false){
 const base=structuredClone(nativeProjection);base.cursor.seq='10';base.match={period:'first_half',clock_ms:'1800000',score:[1,0],timeline:[],var_active:false,healthy:true};
 const all=base.markets.slice(0,2);base.markets=empty?[]:all;
 const proofs=await Promise.all(all.map(row=>verifyNativeTerms(nativeInput(row),{mode:'direct'})));
 const markets:ScriptMarket[]=all.map((row,index)=>({marketId:row.market_id,kind:index===0?'equalizer':'next_goal',period:1,birth:{minute:28,sub:'post'},end:{minute:45,sub:'post'},followRank:index===0?0:1,question:marketDisplay(row,proofs[index]!).question,terms:nativeInput(row)}));
 let current:TimeSnapshot={minute:30,sub:null,committed:{minute:30,sub:null},period:'first_half',score:[1,0],varActive:false,dragging:false,playing:false,follow:true,held:false,speed:1,selectedMarketId:empty?null:all[0]!.market_id,projectionSeq:'10'};
 const listeners=new Set<()=>void>();const entries:TimeEntries={revision:0,entries:[]};
 const set=(patch:Partial<TimeSnapshot>)=>{current={...current,...patch};listeners.forEach(listener=>listener());};
 const moments=markets.map(m=>({id:'birth-'+m.marketId,kind:'birth' as const,at:m.birth,marketId:m.marketId,family:m.kind,period:m.period,followRank:m.followRank,question:m.question}));
 const control:MatchTimeControl={subscribe:listener=>{listeners.add(listener);return()=>{listeners.delete(listener);};},getSnapshot:()=>current,getMoments:()=>moments,getEntries:()=>entries,markets,kickoffUnix:0n,evidence:{label:'MODEL PREVIEW · scripted match and order flow',currency:'TEST USDC',wallet:'MODEL wallet: no funds move'},seek:()=>{},stepMoment:()=>{},play:()=>{},pause:()=>{},setSpeed:()=>{},setFollow:follow=>set({follow}),selectMarket:vi.fn(id=>{set({selectedMarketId:id});return true;}),resetEntries:()=>{},setHold:vi.fn(held=>{if(held!==current.held)set({held});})};
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0,staleTime:Infinity}}});client.setQueryData(['markets',endpoint],base);
 const runtime:PurchaseRuntime={invalidate:vi.fn(),getPayer:()=> '11111111111111111111111111111111',getChain:async terms=>({...modelChain(terms),modelStateKey:'30#0'}),quote:vi.fn(async(draft,chain)=>({...simulatedQuote(draft,chain),review:{...simulatedQuote(draft,chain).review,modelStateKey:'30#0'}})),submit:async()=>{throw Error('No synthetic submit in these controls');},list:async()=>[],track:async()=>{}};
 return {base,all,markets,control,set,client,runtime,questions:markets.map(m=>m.question),view:(tc=control,currentEndpoint=endpoint)=><QueryClientProvider client={client}><App endpoint={currentEndpoint} runtime={runtime} timeControl={tc}/></QueryClientProvider>};
}
async function ready(){await waitFor(()=>expect(document.querySelector('[data-script-ready]')).not.toBeNull());}
test('zero markets keeps the time hub and the MODEL no-market ticket',async()=>{
 const f=await fixture(true);render(f.view());await ready();expect(document.querySelector('[data-time-control]')?.closest('[hidden]')).toBeNull();expect(screen.queryByText('No markets yet. Check back soon.')).toBeNull();expect(screen.getByRole('region',{name:'Purchase'}).textContent).toContain('No market is open at this minute');expect(screen.getAllByText('Market opens at kickoff')).toHaveLength(1);
});
test('store selection waits for its projection and never falls back to the first row',async()=>{
 const f=await fixture();render(f.view());await ready();expect(screen.getByRole('heading',{level:1}).textContent).toBe(f.questions[0]);
 act(()=>f.set({selectedMarketId:f.all[1]!.market_id,projectionSeq:'11'}));expect(screen.getByRole('heading',{level:1}).textContent).toBe(f.questions[0]);
 await act(async()=>{f.client.setQueryData(['markets',endpoint],{...f.base,cursor:{...f.base.cursor,seq:'11'}});});await waitFor(()=>expect(screen.getByRole('heading',{level:1}).textContent).toBe(f.questions[1]));
 act(()=>f.set({selectedMarketId:'f'.repeat(64)}));expect(screen.queryByRole('heading',{level:1})).toBeNull();expect(document.body.textContent).toContain('No market is open at this minute');
});
test('verified cache survives ingress key reordering and switches without a pending chart frame',async()=>{
 const f=await fixture();render(f.view());await ready();const chart=document.querySelector('.market-analytics-chart'),calls=vi.mocked(verifyNativeTerms).mock.calls.length;const pending:boolean[]=[];
 const observer=new MutationObserver(()=>pending.push(Boolean(document.querySelector('.market-chart[data-state="pending"]'))));observer.observe(document.querySelector('.market-area-chart')!,{subtree:true,childList:true,attributes:true});
 const reordered=structuredClone(f.base);reordered.cursor.seq='11';reordered.markets=reordered.markets.map(row=>({...row,original_terms:Object.fromEntries(Object.entries(row.original_terms).reverse()) as NativeTermsInput['original_terms']}));
 expect(termsIdentity(reordered.markets[1]!)).toBe(termsIdentity(f.all[1]!));
 await act(async()=>{f.set({selectedMarketId:f.all[1]!.market_id,projectionSeq:'11'});f.client.setQueryData(['markets',endpoint],reordered);});await waitFor(()=>expect(screen.getByRole('heading',{level:1}).textContent).toBe(f.questions[1]));
 expect(document.querySelector('.market-analytics-chart')).toBe(chart);expect(document.querySelector('.market-chart[data-state="pending"]')).toBeNull();expect(pending).not.toContain(true);expect(vi.mocked(verifyNativeTerms).mock.calls.length).toBe(calls);observer.disconnect();
});
test.each(['question','score'] as const)('same identity with changed %s metadata is reverified and cannot buy',async field=>{
 const f=await fixture(),ui=render(f.view());await ready();fireEvent.change(screen.getByRole('textbox',{name:/Amount/}),{target:{value:'25'}});await waitFor(()=>{const cta=document.querySelector<HTMLButtonElement>('.glass-cta');expect(cta?.disabled).toBe(false);expect(cta?.getAttribute('aria-disabled')).not.toBe('true');});const invalid=structuredClone(f.base);invalid.cursor.seq='11';const row=invalid.markets[0]!;
 if(field==='question')row.original_terms.question={...row.original_terms.question,period:row.original_terms.question.period===1?2:1};else row.original_terms.observed_birth_score=[99,98];
 expect(termsIdentity(row)).toBe(termsIdentity(f.all[0]!));const calls=vi.mocked(verifyNativeTerms).mock.calls.length;vi.mocked(f.runtime.quote).mockClear();
 // Existing ingress rejects a mutation after admission. A new synthetic read domain admits its
 // first DTO while the same TC-owned proof cache survives, reaching the cache-hit threat directly.
 const otherEndpoint='http://127.0.0.1:4174';f.client.setQueryData(['markets',otherEndpoint],invalid);act(()=>f.set({projectionSeq:'11'}));ui.rerender(f.view(f.control,otherEndpoint));
 await waitFor(()=>expect(vi.mocked(verifyNativeTerms).mock.calls.slice(calls).map(([input])=>input)).toContainEqual(nativeInput(row)));
 await waitFor(()=>expect(document.querySelector<HTMLButtonElement>('.glass-cta')?.disabled).toBe(true));expect(vi.mocked(verifyNativeTerms).mock.calls.length).toBeGreaterThan(calls);fireEvent.click(document.querySelector<HTMLButtonElement>('.glass-cta')!);expect(f.runtime.quote).not.toHaveBeenCalled();expect(screen.queryByRole('heading',{level:1})?.textContent??'').not.toBe(f.questions[0]);
});
test('existing ingress rejects an immutable same-identity mutation before cache and blocks buying',async()=>{
 const f=await fixture();render(f.view());await ready();fireEvent.change(screen.getByRole('textbox',{name:/Amount/}),{target:{value:'25'}});await waitFor(()=>{const cta=document.querySelector<HTMLButtonElement>('.glass-cta');expect(cta?.disabled).toBe(false);expect(cta?.getAttribute('aria-disabled')).not.toBe('true');});const calls=vi.mocked(verifyNativeTerms).mock.calls.length;vi.mocked(f.runtime.quote).mockClear();
 const invalid=structuredClone(f.base);invalid.cursor.seq='11';invalid.markets[0]!.original_terms.observed_birth_score=[99,98];expect(termsIdentity(invalid.markets[0]!)).toBe(termsIdentity(f.all[0]!));
 await act(async()=>{f.client.setQueryData(['markets',endpoint],invalid);});await waitFor(()=>expect(document.querySelector<HTMLButtonElement>('.glass-cta')?.disabled).toBe(true));expect(vi.mocked(verifyNativeTerms).mock.calls.length).toBe(calls);fireEvent.click(document.querySelector<HTMLButtonElement>('.glass-cta')!);expect(f.runtime.quote).not.toHaveBeenCalled();
});
// Operator 2026-10-14 round 2: the chips strip is gone; scrubber lane buttons take the same selection path.
test('selection links and lane buttons use the store without history and reject absent rows',async()=>{
 const f=await fixture();render(f.view());await ready();const push=vi.spyOn(history,'pushState'),replace=vi.spyOn(history,'replaceState');
 fireEvent.click(document.querySelector<HTMLButtonElement>(`.ds35-lane-hit[data-market-id="${f.all[1]!.market_id}"]`)!);expect(f.control.selectMarket).toHaveBeenCalledWith(f.all[1]!.market_id);
 const link=document.createElement('a');link.href='/markets/'+ 'f'.repeat(64);link.textContent='Unknown market';document.querySelector('.app-shell')!.append(link);fireEvent.click(link);expect(f.control.selectMarket).not.toHaveBeenCalledWith('f'.repeat(64));expect(push).not.toHaveBeenCalled();expect(replace).not.toHaveBeenCalled();
});
test('backward frame hides a not-yet-born selected question in ticket, heading and rules',async()=>{
 const f=await fixture();render(f.view());await ready();expect(document.body.textContent).toContain(f.questions[0]);
 act(()=>f.set({minute:10,sub:null,dragging:true,score:[0,0]}));expect(document.body.innerHTML).not.toContain(f.questions[0]);expect(document.body.textContent).toContain('Release to update');
});
test('TC is ignored for the direct catalogue and shell defaults stay production',async()=>{
 const f=await fixture();render(<QueryClientProvider client={f.client}><App endpoint={null} catalogue={f.all.map(nativeInput)} timeControl={f.control}/></QueryClientProvider>);await screen.findByRole('heading',{level:1});expect(document.querySelector('[data-time-control]')).toBeNull();expect(f.control.setHold).not.toHaveBeenCalled();expect(screen.getByRole('link',{name:'Live'})).toBeTruthy();
});
// operator 2026-10-14 round 2 (6a): with Follow on, a forward commit that finishes the selected market moves to the newest open one.
test('Follow leaves a market that becomes answer-known on a forward commit; drags and backward commits never jump',async()=>{
 const f=await fixture(),a=f.all[0]!.market_id,b=f.all[1]!.market_id,select=f.control.selectMarket as ReturnType<typeof vi.fn>;
 const decided=[...f.control.getMoments(),{id:'pause-a',kind:'pause' as const,at:{minute:38,sub:null},marketId:a,reason:'answer_known' as const}];
 render(f.view({...f.control,getMoments:()=>decided}));await ready();select.mockClear();
 act(()=>f.set({committed:{minute:36,sub:null},minute:36}));expect(select).not.toHaveBeenCalled();
 act(()=>f.set({dragging:true,minute:40}));act(()=>f.set({dragging:false,committed:{minute:33,sub:null},minute:33}));expect(select).not.toHaveBeenCalled();
 act(()=>f.set({follow:false}));act(()=>f.set({committed:{minute:39,sub:null},minute:39}));expect(select).not.toHaveBeenCalled();
 act(()=>f.set({follow:true,committed:{minute:33,sub:null},minute:33}));act(()=>f.set({committed:{minute:39,sub:null},minute:39}));
 expect(select).toHaveBeenCalledTimes(1);expect(select).toHaveBeenCalledWith(b);expect(f.control.getSnapshot().selectedMarketId).toBe(b);
});
