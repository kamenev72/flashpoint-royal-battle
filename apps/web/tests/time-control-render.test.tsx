/** Frame emissions exercise real external-store leaves without rendering App. */
import {webcrypto} from 'node:crypto';
import {afterEach,expect,test,vi} from 'vitest';
import {act,cleanup,render,screen,waitFor} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {App} from '../src/app';
import type {PurchaseFlowArgs} from '../src/flows/purchase-flow';
import type {MatchTimeControl,ScriptMarket,TimeSnapshot} from '../src/markets/time-control';
import {nativeProjection} from './fixtures/synthetic-wallet';
const counts=vi.hoisted(()=>({app:0}));
vi.mock('../src/flows/purchase-flow',async original=>{const actual=await original<typeof import('../src/flows/purchase-flow')>();return {...actual,usePurchaseFlow:(args:PurchaseFlowArgs)=>{counts.app++;return actual.usePurchaseFlow(args);}};});
vi.mock('../src/api/market-queries',()=>({useMarketAnalytics:()=>({state:'ready',data:null,reason:null,refresh:()=>{}})}));
afterEach(()=>{cleanup();vi.unstubAllGlobals();});
test('ten frame-only updates change the clock without an App render',async()=>{
 vi.stubGlobal('crypto',webcrypto);vi.stubGlobal('fetch',vi.fn(async()=>{throw Error('Synthetic controls forbid network');}));
 const p=structuredClone(nativeProjection);p.cursor.seq='10';p.match={period:'first_half',clock_ms:'1800000',score:[1,0],timeline:[],var_active:false,healthy:true};
 const markets:ScriptMarket[]=p.markets.map(row=>({marketId:row.market_id,terms:{market_id:row.market_id,terms_hash:row.terms_hash,question_key:row.question_key,original_terms:row.original_terms},question:'MODEL',kind:'next_goal',followRank:1,period:1,birth:{minute:28,sub:'post'},end:{minute:45,sub:'post'}}));
 let snapshot:TimeSnapshot={minute:30,sub:null,committed:{minute:30,sub:null},period:'first_half',score:[1,0],varActive:false,dragging:false,playing:false,follow:true,held:false,speed:1,selectedMarketId:p.markets[0]!.market_id,projectionSeq:'10'};const listeners=new Set<()=>void>();const entries={revision:0,entries:[]};
 const moments=[] as const;
 const control:MatchTimeControl={subscribe:l=>{listeners.add(l);return()=>{listeners.delete(l);};},getSnapshot:()=>snapshot,getEntries:()=>entries,getMoments:()=>moments,markets,kickoffUnix:0n,evidence:{label:'MODEL PREVIEW',currency:'TEST USDC',wallet:'MODEL'},seek:()=>{},stepMoment:()=>{},play:()=>{},pause:()=>{},setSpeed:()=>{},setFollow:()=>{},selectMarket:()=>true,resetEntries:()=>{},setHold:()=>{}};
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0,staleTime:Infinity}}});client.setQueryData(['markets','http://127.0.0.1:4173'],p);render(<QueryClientProvider client={client}><App endpoint="http://127.0.0.1:4173" timeControl={control}/></QueryClientProvider>);await waitFor(()=>expect(document.querySelector('[data-script-ready]')).not.toBeNull());const before=counts.app;
 for(let minute=31;minute<=40;minute++){act(()=>{snapshot={...snapshot,minute};listeners.forEach(listener=>listener());});expect(screen.getByLabelText('Current minute').textContent).toContain(`${minute}′`);}
 expect(counts.app).toBe(before);
});
