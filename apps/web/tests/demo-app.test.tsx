import React from 'react';
import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {address} from '@solana/kit';
import {readEndpoint,type DemoCatalog,type DemoLifecycleIntent,type DemoRunState} from '@flashpoint/client';
import corpus from '../../../clients/ts/tests/fixtures/fp005-lifecycle-messages.json';
import {App,type AppClaims} from '../src/app';
import type {ClaimRuntime} from '../src/claims/claim-runtime';
import type {DemoOperatorPanelProps} from '../src/demo/operator-panel';
import type {DemoLifecycleController,DemoLifecycleReview} from '../src/demo/lifecycle-controller';
import {operationFixture} from './fixtures/operations';
import {nativeProjection} from './fixtures/synthetic-wallet';

// Simulated controller boundary over the existing public corpus. These App
// composition tests establish no native admission, wallet or live authority.
const appClients=new Set<QueryClient>();
beforeEach(()=>{vi.stubGlobal('crypto',webcrypto);history.replaceState(null,'','/');});
afterEach(()=>{cleanup();for(const client of appClients)client.clear();appClients.clear();vi.restoreAllMocks();vi.unstubAllGlobals();});
function demoFixture(){
 const vector=corpus.vectors.find(row=>row.id==='create_then_pause-cu-price-0')!,native=vector.nativePreparation;
 const intent=structuredClone(vector.originalIntent) as DemoLifecycleIntent;
 const run:DemoRunState={schema_version:1,label:'reconstruction',match_id:'eng-arg-2026',run_id:'1',fixture_id:'91',source_digest:native.source_digest,profile_digest:native.profile_digest,genesis:native.genesis,program:native.program,operator_wallet:native.operator_wallet,consent_version:1,start_ms:'1700000000000',cursor:'4',context_slot:'101',config_seq:'1',projection_digest:intent.basis.projection_digest,intents:[intent]};
 const review:DemoLifecycleReview={id:'simulated-review',scope:'simulated-lifecycle',fingerprint:'a'.repeat(64),label:'reconstruction',intent,runId:run.run_id,preparationId:native.preparation_id,mode:'local-rehearsal',endpoint:native.endpoint,profile:vector.expectedLifecycleProfile as DemoLifecycleReview['profile'],profileDigest:run.profile_digest,sourceDigest:run.source_digest,expectedCursor:run.cursor,wallet:native.operator_wallet,genesis:native.genesis,program:native.program,admittedContextSlot:native.admitted_context_slot,blockhashContextSlot:native.blockhash_context_slot,blockhash:native.blockhash,lastValidBlockHeight:native.last_valid_block_height,computeUnitPriceMicroLamports:'0',computeUnitLimit:native.compute_unit_limit,solFee:5000n,rent:60000n,solTotal:65000n,payerLamports:10000000n,canSign:true};
 const catalog:DemoCatalog={schema_version:1,items:[{match_id:run.match_id,date:'2026-07-15',source_id:7,source_digest:run.source_digest,label:'England vs Argentina',evidence_class:'tracking-only',timing:'model'}]};
 let loaded:DemoRunState|null=null,current:DemoLifecycleReview|null=null;
 const methods={read:vi.fn(()=>({label:'reconstruction' as const,run:loaded,review:current})),invalidate:vi.fn(()=>{current=null;}),catalog:vi.fn(async()=>catalog),readRun:vi.fn(async()=>{loaded=run;return run;}),startRun:vi.fn(async()=>{loaded=run;return run;}),advanceRun:vi.fn(async()=>{loaded=run;return run;}),prepare:vi.fn(async()=>{current=review;return review;}),submit:vi.fn(async()=>operationFixture('reserved')),list:vi.fn(async()=>[]),track:vi.fn(async()=>({record:operationFixture(),native:null,nativeUnavailable:true})),resend:vi.fn(async()=>operationFixture())} satisfies DemoLifecycleController;
 return {controller:methods,methods,review};
}
function claimsFixture(){
 const record=operationFixture('reserved',true);
 const runtime:ClaimRuntime={invalidate:vi.fn(),read:vi.fn(()=>null),prepare:vi.fn(async()=>{throw Error('Simulated claims unavailable');}),submit:vi.fn(async()=>record),list:vi.fn(async()=>[record]),track:vi.fn(async()=>record),resend:vi.fn(async()=>record)};
 const claims:AppClaims={runtime,market:address('11111111111111111111111111111111'),marketId:'b'.repeat(64),status:'unavailable',reason:'Состояние получения не подтверждено',referralBalance:null,pendingUnswept:null};
 return {claims,runtime,record};
}
function appView(demo?:DemoOperatorPanelProps,claims?:AppClaims){
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});appClients.add(client);
 const catalogue=nativeProjection.markets.map(({market_id,question_key,terms_hash,original_terms})=>({market_id,question_key,terms_hash,original_terms}));
 const view=(port=demo)=><QueryClientProvider client={client}><App endpoint={null} catalogue={catalogue} claims={claims} {...{demo:port}}/></QueryClientProvider>;
 return {view,ui:render(view())};
}

describe('actual App demo composition — simulated controller',()=>{
 it('keeps one pending market read across visibility resnapshot',async()=>{
  const requests:{signal:AbortSignal;resolve:(value:Response)=>void}[]=[],analytics:string[]=[];
  vi.stubGlobal('fetch',vi.fn((input:string,options:RequestInit)=>{
   const url=new URL(input);expect(url.origin).toBe('http://127.0.0.1:8080');expect(options.method).toBe('GET');
   if(url.pathname==='/markets')return new Promise<Response>(resolve=>{requests.push({signal:options.signal as AbortSignal,resolve});});
   expect(url.pathname).toBe('/v2/market-analytics/'+nativeProjection.markets[0]!.market_id);
   expect([...url.searchParams.entries()]).toEqual([['view','history'],['period','all-time'],['limit','100']]);
   analytics.push(url.href);return Promise.resolve(Response.json({error:'unavailable'},{status:503}));
  }));
  const endpoint=readEndpoint('http://127.0.0.1:8080');
  const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});appClients.add(client);
  const ui=render(<QueryClientProvider client={client}><App endpoint={endpoint}/></QueryClientProvider>);
  const response=()=>new Response(JSON.stringify(nativeProjection),{headers:{'content-type':'application/json'}});
  try{
   await waitFor(()=>expect(requests).toHaveLength(1));requests[0]!.resolve(response());
   await screen.findByRole('region',{name:'Purchase'});
   await waitFor(()=>expect(analytics.length).toBeGreaterThan(0));
   void client.refetchQueries({queryKey:['markets',endpoint],exact:true},{cancelRefetch:false});
   await waitFor(()=>expect(requests).toHaveLength(2));
   const visibility=vi.spyOn(document,'visibilityState','get').mockReturnValue('hidden');
   fireEvent(document,new Event('visibilitychange'));
   visibility.mockReturnValue('visible');fireEvent(document,new Event('visibilitychange'));
   await new Promise(resolve=>setTimeout(resolve,0));
   expect(requests[1]!.signal.aborted).toBe(false);
   expect(requests).toHaveLength(2);expect(analytics.length).toBeGreaterThan(0);
  }finally{ui.unmount();for(const request of requests)request.resolve(response());}
 });
 it('has no operator lifecycle UI or capability without an explicit demo port',async()=>{
  appView();
  expect(screen.queryByRole('region',{name:'Оператор реконструкции'})).toBeNull();
  for(const name of ['Начать реконструкцию','Подготовить исходное действие','Подписать действие'])expect(screen.queryByRole('button',{name})).toBeNull();
  const purchase=await screen.findByRole('region',{name:'Purchase'}),main=screen.getByRole('main');
  expect(main.contains(purchase)).toBe(true);
  expect(within(main).getByRole('region',{name:'Activity'}).textContent).toContain('Recent activity');
  expect(within(purchase).getByRole('button',{name:'Buy Team 1'}).hasAttribute('disabled')).toBe(true);
  expect(within(purchase).getByRole('status').textContent).toBe('Connect a wallet that supports separate signing');
 });
 it('keeps the configured panel, purchase, claims and original journal inside the same AppShell',async()=>{
  const f=demoFixture(),c=claimsFixture();
  appView({controller:f.controller,canOperate:false,contextKey:'source-a',unavailableReason:'Нужна сессия оператора'},c.claims);
  const main=screen.getByRole('main'),panel=within(main).getByRole('region',{name:'Оператор реконструкции'});
  const hub=await within(main).findByRole('region',{name:'Live hub'}),purchase=within(hub).getByRole('region',{name:'Purchase'}),claim=within(main).getByRole('region',{name:'Claim funds'}),activity=within(main).getByRole('region',{name:'Activity'});
  const articles=within(hub).getAllByRole('article');
  expect(articles).toHaveLength(nativeProjection.markets.length);expect(within(articles[0]!).getByRole('heading').id).toBe(`question-${nativeProjection.markets[0]!.market_id}`);
  fireEvent.click(within(articles[0]!).getByRole('button',{name:'Share market'}));
  const selectedLink=new URL((await within(articles[0]!).findByRole('textbox',{name:'Copy market link'}) as HTMLInputElement).value);
  expect(selectedLink.search).toBe('?o=0');
  expect([selectedLink.pathname,...articles.slice(1).map(row=>within(row).getByRole('heading').querySelector('a')?.getAttribute('href'))]).toEqual(nativeProjection.markets.map(row=>`/markets/${row.market_id}`));
  expect(main.contains(panel)&&main.contains(purchase)&&main.contains(claim)&&main.contains(activity)).toBe(true);
  await within(panel).findByRole('option',{name:/England vs Argentina/});
  fireEvent.change(within(panel).getByLabelText('Номер прогона'),{target:{value:'1'}});
  fireEvent.change(within(panel).getByLabelText('ID запроса запуска'),{target:{value:'start_1'}});
  fireEvent.click(within(panel).getByLabelText(/Я понимаю, что это реконструкция/));
  const start=within(panel).getByRole('button',{name:'Начать реконструкцию'});
  expect(start.hasAttribute('disabled')).toBe(true);fireEvent.click(start);
  expect(within(panel).getByText('Нужна сессия оператора')).toBeTruthy();expect(f.methods.startRun).not.toHaveBeenCalled();
  await within(activity).findByRole('button',{name:'Status unknown'});
  fireEvent.click(within(activity).getByRole('button',{name:'Activity'}));
  const drawer=await screen.findByRole('dialog',{name:'Activity'}),operations=within(drawer).getByRole('region',{name:'Operations'});
  fireEvent.click(within(operations).getByText('Transaction details'));
  expect(within(operations).getByText(`Operation ${c.record.id}`).textContent).toBe(`Operation ${c.record.id}`);
  expect(within(operations).getByLabelText('State').textContent).toBe(c.record.state);
  expect(panel.contains(drawer)).toBe(false);
  fireEvent.click(within(operations).getByRole('button',{name:'Check status'}));
  await waitFor(()=>expect(c.runtime.track).toHaveBeenCalledExactlyOnceWith(c.record.id));expect(f.methods.track).not.toHaveBeenCalled();expect(f.methods.submit).not.toHaveBeenCalled();
 });
 it('keeps the global demo panel and journal mounted on social routes without granting capabilities',async()=>{
   const f=demoFixture(),c=claimsFixture();appView({controller:f.controller,canOperate:false,contextKey:'source-a',unavailableReason:'Нужна сессия оператора'},c.claims);
   const panel=screen.getByRole('region',{name:'Оператор реконструкции'}),activity=screen.getByRole('region',{name:'Activity'});
   await within(panel).findByRole('option',{name:/England vs Argentina/});
   fireEvent.click(screen.getByRole('link',{name:'Leaderboard'}));
   expect(location.pathname).toBe('/leaderboard');
   expect(screen.getByRole('region',{name:'Оператор реконструкции'})).toBe(panel);
   expect(screen.getByRole('region',{name:'Activity'})).toBe(activity);
   expect(panel.closest('[hidden],[inert]')).toBeNull();expect(activity.closest('[hidden],[inert]')).toBeNull();
   expect(activity.compareDocumentPosition(panel)&Node.DOCUMENT_POSITION_FOLLOWING).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
   expect(f.methods.startRun).not.toHaveBeenCalled();expect(f.methods.submit).not.toHaveBeenCalled();expect(c.runtime.submit).not.toHaveBeenCalled();
  });
 it.each(['context','readiness'] as const)('forwards changed host %s to invalidate a captured operator review',async change=>{
  const f=demoFixture(),initial={controller:f.controller,canOperate:true,contextKey:'source-a'};
  const {view,ui}=appView(initial),panel=screen.getByRole('region',{name:'Оператор реконструкции'});
  await within(panel).findByRole('option',{name:/England vs Argentina/});
  fireEvent.change(within(panel).getByLabelText('Номер прогона'),{target:{value:'1'}});
  fireEvent.click(within(panel).getByRole('button',{name:'Прочитать прогон'}));
  await within(panel).findByText('Курсор реконструкции: 4');
  fireEvent.click(within(panel).getByLabelText(/Я понимаю, что это реконструкция/));
  fireEvent.click(within(panel).getByRole('button',{name:'Подготовить исходное действие'}));
  fireEvent.click(await within(panel).findByRole('button',{name:'Проверить действие'}));
  expect(screen.getByRole('dialog',{name:'Проверка исходного действия'})).toBeTruthy();expect(f.controller.read().review).toBe(f.review);
  ui.rerender(view({...initial,contextKey:change==='context'?'source-b':initial.contextKey,canOperate:change!=='readiness'}));
  expect(screen.queryByRole('dialog')).toBeNull();expect(screen.queryByRole('button',{name:'Проверить действие'})).toBeNull();
  expect(f.controller.read().review).toBeNull();expect(f.methods.submit).not.toHaveBeenCalled();
 });
});
