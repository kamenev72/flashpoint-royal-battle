import React, {useState} from 'react';
import {webcrypto} from 'node:crypto';
import {afterEach, beforeEach, describe, expect, it, vi} from 'vitest';
import {act, cleanup, fireEvent, render, screen, waitFor, within} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import type {NativeTermsInput} from '@flashpoint/client';
import catalogJson from '../../../research/fp005/catalog.json';
import scenarioJson from '../../../research/fp005/scenario-map.json';
import {captureCatalogue, captureScenarioMap, capturedDemoModel, type CatalogueItem} from '../src/demo/model';
import {MatchPicker} from '../src/demo/match-picker';
import {ScenarioMap} from '../src/demo/scenario-map';
import {App,type PurchaseRuntime} from '../src/app';
import {nativeProjection,simulatedChain,simulatedQuote} from './fixtures/synthetic-wallet';
import {operationFixture} from './fixtures/operations';

const appClients=new Set<QueryClient>();
beforeEach(()=>{vi.stubGlobal('crypto',webcrypto);history.replaceState(null,'','/');});
afterEach(()=>{cleanup();for(const client of appClients)client.clear();appClients.clear();vi.restoreAllMocks();vi.unstubAllGlobals();history.replaceState(null,'','/');});

// Synthetic immutable context only; no native execution or quote evidence.
type MutableMarket = {-readonly [K in keyof NativeTermsInput]:NativeTermsInput[K]};
function currentMarket():MutableMarket {
 const fp=scenarioJson.fp;
 return {market_id:'a'.repeat(64),question_key:fp.question_key,terms_hash:'b'.repeat(64),original_terms:{
  schema_version:1,rule_version:1,local_finality_policy_version:1,source_id:fp.source,fixture_id:fp.fixture,
  template_id:1,template_version:1,question:{version:1,side:fp.side,period:fp.period,predicate:0,cutoff:0},
  k:2,outcome_order:[0,1,255],birth_ref:'c'.repeat(64),opening_seq:fp.opening_seq,opening_clock_ms:fp.opening_clock_ms,
  original_action_id:fp.original_action_id,observed_birth_score:[...fp.opening_score],canonical_hex:'0'.repeat(186)
 }};
}
function deepFreeze<T>(value:T):T {
 if(value&&typeof value==='object'){Object.values(value).forEach(deepFreeze);Object.freeze(value);}return value;
}

describe('curated reconstruction capture',()=>{
 it('captures the same frozen JSON once without retaining mutable caller references',()=>{
  const input=structuredClone(catalogJson),catalogue=captureCatalogue(input);
  input.items[0]!.sides[0]='Changed';
  expect(catalogue.items[0]!.sides[0]).toBe('England');
  expect(Object.isFrozen(catalogue)).toBe(true);expect(Object.isFrozen(catalogue.items)).toBe(true);
  expect(Object.isFrozen(catalogue.items[0]!.sides)).toBe(true);
  expect(capturedDemoModel.scenario.normal_paths).toEqual(scenarioJson.normal_paths);
  expect(capturedDemoModel.scenario.broken_branches).toEqual(scenarioJson.broken_branches);
  expect(()=>Object.assign(capturedDemoModel.scenario.external,{executable_price:'0'})).toThrow();
 });
 it.each([
  ['pre2026', (row:typeof catalogJson)=>{row.items[0]!.date='2025-12-31';}],
  ['bad calendar date', (row:typeof catalogJson)=>{row.items[0]!.date='2026-02-30';}],
  ['duplicate', (row:typeof catalogJson)=>{row.items.push(structuredClone(row.items[0]!));}],
  ['bad ID', (row:typeof catalogJson)=>{row.items[0]!.match_id='../england';}],
  ['bad digest', (row:typeof catalogJson)=>{row.items[0]!.sha256='x'.repeat(64);}],
  ['changed digest', (row:typeof catalogJson)=>{row.items[0]!.sha256='0'.repeat(64);}],
  ['future outcome label', (row:typeof catalogJson)=>{Object.assign(row.items[0]!,{future_winner:'Argentina'});}],
  ['unknown label', (row:typeof catalogJson)=>{Object.assign(row.items[0]!,{label:'Guaranteed winner'});}],
  ['unadmitted future match', (row:typeof catalogJson)=>{row.items[0]!.date='2027-01-01';}],
 ])('refuses %s before an item can become selectable',(_name,mutate)=>{
  const input=structuredClone(catalogJson);mutate(input);expect(()=>captureCatalogue(input)).toThrow();
 });
 it.each([
  'javascript:alert(1)','data:text/html,test','http://polymarket.com/sports/test',
  'https://user:password@polymarket.com/sports/test','https://polymarket.com.evil.invalid/sports/test',
  'https://polymarket.com/sports/test?auth=private','https://polymarket.com/sports/test#token',
 ])('refuses unsafe or unadmitted external source %s',source=>{
  const input=structuredClone(scenarioJson);input.external.source_url=source;
  expect(()=>captureScenarioMap(input)).toThrow();
 });
 it.each(['size','quote_asof','currency','settlement_period','revision'] as const)('refuses changed external %s without enabling coverage',field=>{
  const input=structuredClone(scenarioJson);input.external[field]='changed';
  expect(()=>captureScenarioMap(input)).toThrow();
  render(<ScenarioMap currentMarket={currentMarket()} model={input as unknown as typeof capturedDemoModel.scenario}/>);
  expect(screen.getByRole('alert').textContent).toMatch(/unavailable/i);
  expect(screen.queryByRole('link')).toBeNull();expect(screen.queryByRole('table')).toBeNull();
 });
});

describe('scenario map controls',()=>{
 it('explains all four model paths and all eleven broken branches below the owned market',()=>{
  render(<><section aria-label="Owned purchase">Existing direct quote and buy</section><ScenarioMap currentMarket={currentMarket()}/></>);
  const purchase=screen.getByRole('region',{name:'Owned purchase'}),map=screen.getByRole('region',{name:'Scenario map'});
  expect(purchase.compareDocumentPosition(map)&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(within(map).getByText('Model · n=4')).toBeTruthy();
  const table=within(map).getByRole('table',{name:'Four model paths'});
  expect(within(table).getAllByRole('row')).toHaveLength(5);
  for(const path of scenarioJson.normal_paths){
   const row=within(table).getByRole('row',{name:new RegExp(path.id.replaceAll('_',' '),'i')});
   expect(within(row).getAllByRole('cell').map(cell=>cell.textContent).slice(-2)).toEqual([path.F,path.E]);
  }
  const limits=within(map).getByText('Limits and broken paths (11)').closest('details')!;
  fireEvent.click(within(limits).getByText('Limits and broken paths (11)'));
  expect(within(limits).getAllByRole('listitem')).toHaveLength(11);
  for(const branch of scenarioJson.broken_branches)expect(within(limits).getByText(branch.implication)).toBeTruthy();
  expect(within(map).getByText(scenarioJson.fp.predicate)).toBeTruthy();
  expect(within(map).getByText(scenarioJson.external.condition)).toBeTruthy();
  expect(map.textContent).toContain('No combined actual PnL');
  expect(screen.queryByRole('button',{name:/profit|trade|buy|referral/i})).toBeNull();
 });
 it('keeps every external uncertainty visible and never converts an unknown quote to zero',()=>{
  render(<ScenarioMap currentMarket={currentMarket()}/>);
  const external=screen.getByRole('region',{name:'External context'});
  for(const label of ['Executable quote','Depth','Fill','Currency / FX','Size','Quote as of']){
   const term=within(external).getByText(label);expect(term.nextElementSibling?.textContent).toBe('UNKNOWN');
  }
  expect(external.textContent).not.toMatch(/\$0|0 USD|0\.00/);
  expect(screen.getByRole('status',{name:'Cross-market coverage'}).textContent).toMatch(/unavailable.*UNKNOWN/i);
 });
 it('provides one explicit credential-free outbound source link with no automatic network action',()=>{
  const fetch=vi.fn(),open=vi.spyOn(window,'open');vi.stubGlobal('fetch',fetch);
  render(<ScenarioMap currentMarket={currentMarket()}/>);
  const link=screen.getByRole('link',{name:'Open Polymarket source'});
  expect(link.getAttribute('href')).toBe(scenarioJson.external.source_url);
  expect(link.getAttribute('rel')).toContain('noreferrer');expect(link.getAttribute('rel')).toContain('noopener');
  expect(link.getAttribute('referrerpolicy')).toBe('no-referrer');expect(link.getAttribute('target')).toBeNull();
  expect(fetch).not.toHaveBeenCalled();expect(open).not.toHaveBeenCalled();
  link.addEventListener('click',event=>event.preventDefault(),{once:true});fireEvent.click(link);
  expect(fetch).not.toHaveBeenCalled();expect(open).not.toHaveBeenCalled();
 });
 it.each([
  ['source', (row:MutableMarket)=>{row.original_terms.source_id=8;}],
  ['fixture', (row:MutableMarket)=>{row.original_terms.fixture_id='99';}],
  ['opening time', (row:MutableMarket)=>{row.original_terms.opening_clock_ms='3300001';}],
  ['question', (row:MutableMarket)=>{row.question_key='d'.repeat(64);}],
  ['rules', (row:MutableMarket)=>{row.original_terms.rule_version=2;}],
  ['outcomes', (row:MutableMarket)=>{row.original_terms.outcome_order=[1,0,255];}],
 ])('displays immutable %s mismatch while leaving cross-market coverage unavailable',(_name,mutate)=>{
  const market=currentMarket();mutate(market);const frozen=deepFreeze(market),before=JSON.stringify(frozen);
  render(<ScenarioMap currentMarket={frozen}/>);
  expect(screen.getByRole('status',{name:'Model binding'}).textContent).toMatch(/differs/);
  expect(screen.getByRole('status',{name:'Cross-market coverage'}).textContent).toMatch(/unavailable/i);
  expect(screen.getByText(frozen.market_id)).toBeTruthy();expect(screen.getByText(frozen.terms_hash)).toBeTruthy();
  expect(JSON.stringify(frozen)).toBe(before);
 });
 it('does not bind a model to absent current immutable terms',()=>{
  render(<ScenarioMap currentMarket={null}/>);
  expect(screen.getByRole('status',{name:'Model binding'}).textContent).toMatch(/unavailable/i);
  expect(screen.getByRole('status',{name:'Cross-market coverage'}).textContent).toMatch(/unavailable/i);
 });
});

describe('catalogue preview controls',()=>{
 it('selects only a captured catalogue item and preserves a frozen active money operation',()=>{
  const operation=deepFreeze({state:'UNKNOWN',market:currentMarket(),signedPacket:'original-bytes',journalId:'saved_1'});
  const before=JSON.stringify(operation),onPreview=vi.fn();
  function Host(){const [preview,setPreview]=useState<string|null>(null);return <MatchPicker catalogue={capturedDemoModel.catalogue} selectedPreview={preview} onPreview={(item:CatalogueItem)=>{onPreview(item);setPreview(item.match_id);}}/>;}
  render(<Host/>);
  const select=screen.getByRole('combobox',{name:'Reconstruction preview'});
  fireEvent.change(select,{target:{value:catalogJson.items[0]!.match_id}});
  expect(onPreview).toHaveBeenCalledExactlyOnceWith(capturedDemoModel.catalogue.items[0]);
  expect((select as HTMLSelectElement).value).toBe(catalogJson.items[0]!.match_id);
  expect(screen.getByText('Reconstruction · source 7 · model timing')).toBeTruthy();
  expect(screen.getByText(/Preview only/)).toBeTruthy();expect(JSON.stringify(operation)).toBe(before);
  expect(screen.queryByRole('button',{name:/start|sign|buy/i})).toBeNull();
  fireEvent.change(select,{target:{value:'unknown'}});expect(onPreview).toHaveBeenCalledTimes(1);
 });
 it('rejects a fabricated catalogue and an unadmitted selected preview',()=>{
  const onPreview=vi.fn();
  const {rerender}=render(<MatchPicker catalogue={catalogJson as unknown as typeof capturedDemoModel.catalogue} selectedPreview={null} onPreview={onPreview}/>);
  expect(screen.getByRole('alert').textContent).toMatch(/unavailable/i);expect(screen.queryByRole('combobox')).toBeNull();
  rerender(<MatchPicker catalogue={capturedDemoModel.catalogue} selectedPreview="future-winner" onPreview={onPreview}/>);
  expect((screen.getByRole('combobox') as HTMLSelectElement).value).toBe('');
  expect(screen.getByRole('status').textContent).toMatch(/unavailable/i);expect(onPreview).not.toHaveBeenCalled();
 });
});

// Actual App state owners with public synthetic fixtures: simulated mechanism,
// not a native wallet outcome, executable quote or live reconstruction.
function nativeCatalogue():readonly NativeTermsInput[] {
 return nativeProjection.markets.map(({market_id,question_key,terms_hash,original_terms})=>({market_id,question_key,terms_hash,original_terms}));
}
function deferred<T>() {
 let resolve!:(value:T)=>void;const promise=new Promise<T>(done=>{resolve=done;});return {promise,resolve};
}
function appHarness(props:React.ComponentProps<typeof App>&{experience?:boolean}) {
 localStorage.clear();
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});appClients.add(client);
 const view=(next=props)=><QueryClientProvider client={client}><App {...next}/></QueryClientProvider>;
 return {client,ui:render(view()),view};
}
function purchasePorts(overrides:Partial<PurchaseRuntime>={}) {
 return {invalidate:vi.fn(),getChain:vi.fn(async terms=>simulatedChain(terms)),quote:vi.fn(async(draft,chain)=>simulatedQuote(draft,chain)),submit:vi.fn(),list:vi.fn(async()=>[]),track:vi.fn(async()=>{}),...overrides} satisfies PurchaseRuntime;
}
async function purchaseReady() {
 const purchase=await screen.findByRole('region',{name:'Purchase'});
 await waitFor(()=>{
  expect(within(purchase).queryByRole('status')).toBeNull();
  expect(within(purchase).getByRole('textbox',{name:'Amount USDC'}).hasAttribute('disabled')).toBe(false);
 });
}
function expectCurrentInput(input:NativeTermsInput) {
 const map=screen.getByRole('region',{name:'Scenario map'});
 expect(within(map).getByText(input.market_id).textContent).toBe(input.market_id);expect(within(map).getByText(input.terms_hash).textContent).toBe(input.terms_hash);
}
async function journalDetails(record:ReturnType<typeof operationFixture>) {
 const activity=screen.getByRole('region',{name:'Activity'});
 await within(activity).findByRole('button',{name:'Status unknown'});
 fireEvent.click(within(activity).getByRole('button',{name:'Activity'}));
 const drawer=await screen.findByRole('dialog',{name:'Activity'}),operations=within(drawer).getByRole('region',{name:'Operations'});
 fireEvent.click(within(operations).getByText('Transaction details'));
 expect(within(operations).getByText(`Operation ${record.id}`).textContent).toBe(`Operation ${record.id}`);
 expect(within(operations).getByLabelText('State').textContent).toBe('UNKNOWN');
 expect(within(operations).getByLabelText('Progress').textContent).toBe('signed');
 const text=operations.textContent;
 fireEvent.click(within(drawer).getByRole('button',{name:'Close'}));
 await waitFor(()=>expect(screen.queryByRole('dialog',{name:'Activity'})).toBeNull());
 return text;
}

describe('actual App map and preview composition',()=>{
 it('requires the explicit experience capability for both controls',()=>{
  const props={endpoint:null,catalogue:nativeCatalogue()},h=appHarness(props);
  expect(screen.queryByRole('region',{name:'Scenario map'})).toBeNull();expect(screen.queryByRole('combobox',{name:'Reconstruction preview'})).toBeNull();
  h.ui.rerender(h.view({...props,experience:false}));
  expect(screen.queryByRole('region',{name:'Scenario map'})).toBeNull();expect(screen.queryByRole('region',{name:'Match preview'})).toBeNull();
  h.ui.rerender(h.view({...props,experience:true}));
  expect(screen.getByRole('region',{name:'Scenario map'})).toBeTruthy();expect(screen.getByRole('combobox',{name:'Reconstruction preview'})).toBeTruthy();
 });
 it('puts the owned purchase above the admitted preview and external model, before activity',async()=>{
  const catalogue=nativeCatalogue(),runtime=purchasePorts();appHarness({endpoint:null,catalogue,runtime,experience:true});await purchaseReady();
  const picker=screen.getByRole('region',{name:'Match preview'}),purchase=screen.getByRole('region',{name:'Purchase'}),map=screen.getByRole('region',{name:'Scenario map'}),activity=screen.getByRole('region',{name:'Activity'}),main=screen.getByRole('main');
  expect(main.contains(purchase)&&main.contains(picker)&&main.contains(map)&&main.contains(activity)).toBe(true);
  expect(purchase.compareDocumentPosition(picker)&Node.DOCUMENT_POSITION_FOLLOWING).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  expect(picker.compareDocumentPosition(map)&Node.DOCUMENT_POSITION_FOLLOWING).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  expect(map.compareDocumentPosition(activity)&Node.DOCUMENT_POSITION_FOLLOWING).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  expectCurrentInput(catalogue[0]!);
  expect(screen.getByRole('status',{name:'Cross-market coverage'}).textContent).toMatch(/unavailable.*UNKNOWN/i);
  expect(runtime.quote).not.toHaveBeenCalled();expect(runtime.submit).not.toHaveBeenCalled();
 });
 it.each(['quote pending','review ready'] as const)('preserves immutable purchase terms and the original signed UNKNOWN journal when preview changes with %s',async phase=>{
  const catalogue=nativeCatalogue(),pending=deferred<ReturnType<typeof simulatedQuote>>(),record=deepFreeze(operationFixture('signed',true));
  const before=JSON.stringify(record),signedPayload=record.packet,packetHash=record.packetSha256;
  expect(signedPayload).toBe(JSON.stringify({synthetic:true}));expect(packetHash).toBe('c'.repeat(64));
  expect(record.reviewFingerprint).toBe('a'.repeat(64));expect(record.messageSha256).toBe('b'.repeat(64));let answer!:ReturnType<typeof simulatedQuote>;
  const runtime=purchasePorts({quote:vi.fn(async(draft,chain)=>{answer=simulatedQuote(draft,chain);return pending.promise;}),list:vi.fn(async()=>[record]),submit:vi.fn(async()=>operationFixture('reserved'))});
  const fetch=vi.fn();vi.stubGlobal('fetch',fetch);appHarness({endpoint:null,catalogue,runtime,experience:true});await purchaseReady();
  const operationsBefore=await journalDetails(record),purchase=screen.getByRole('region',{name:'Purchase'});
  const settingsButton=within(purchase).getByRole('button',{name:'Max slippage 10 %'});
  const amount=within(purchase).getByRole('textbox',{name:'Amount USDC'});fireEvent.change(amount,{target:{value:'0.400001'}});
  await waitFor(()=>expect(runtime.quote).toHaveBeenCalledTimes(1));
  const [draft,quotedChain]=vi.mocked(runtime.quote).mock.calls[0]!,quotedTerms=quotedChain.terms;
  expect(draft).toEqual({gross:400001n,outcome:0,toleranceBps:1000,referrer:null});
  expect(quotedTerms.marketId).toBe(catalogue[0]!.market_id);expect(quotedTerms.termsHash).toBe(catalogue[0]!.terms_hash);
  expect(answer.review.terms).toBe(quotedTerms.termsHash);expect(answer.prepared.reviewFingerprint).toBe(answer.review.fingerprint);
  const termsBefore=JSON.stringify(quotedTerms);
  const quoteBefore=JSON.stringify(answer,(_,value)=>typeof value==='bigint'?value.toString():value),picker=screen.getByRole('combobox',{name:'Reconstruction preview'});
  let capturedBuyButton:HTMLElement|null=null,reviewBefore:string|null=null;
  if(phase==='review ready'){
   await act(async()=>{pending.resolve(answer);await pending.promise;});capturedBuyButton=await within(purchase).findByRole('button',{name:'Buy Team 1'});
   await waitFor(()=>expect(capturedBuyButton!.hasAttribute('disabled')).toBe(false));
   fireEvent.click(within(purchase).getByText('Transaction details'));reviewBefore=within(purchase).getByText(quotedTerms.termsHash).closest('details')!.textContent;
  }else expect(within(purchase).queryByRole('region',{name:'Purchase summary'})).toBeNull();
  vi.mocked(runtime.invalidate).mockClear();vi.mocked(runtime.getChain).mockClear();vi.mocked(runtime.list).mockClear();
  fireEvent.change(picker,{target:{value:catalogJson.items[0]!.match_id}});
  if(phase==='quote pending')await act(async()=>{pending.resolve(answer);await pending.promise;});
  const buyButton=await within(purchase).findByRole('button',{name:'Buy Team 1'});
  await waitFor(()=>expect(buyButton.hasAttribute('disabled')).toBe(false));if(capturedBuyButton)expect(buyButton).toBe(capturedBuyButton);
  expect((amount as HTMLInputElement).value).toBe('0.400001');expectCurrentInput(catalogue[0]!);
  expect(within(purchase).getByRole('button',{name:'Max slippage 10 %'})).toBe(settingsButton);
  expect((picker as HTMLSelectElement).value).toBe(catalogJson.items[0]!.match_id);
  expect(await journalDetails(record)).toBe(operationsBefore);
  expect(JSON.stringify(record)).toBe(before);expect(record.packet).toBe(signedPayload);expect(record.packetSha256).toBe(packetHash);
  expect(runtime.invalidate).not.toHaveBeenCalled();expect(runtime.getChain).not.toHaveBeenCalled();expect(runtime.quote).toHaveBeenCalledTimes(1);
  expect(runtime.submit).not.toHaveBeenCalled();expect(runtime.list).not.toHaveBeenCalled();expect(runtime.track).not.toHaveBeenCalled();expect(fetch).not.toHaveBeenCalled();
  if(phase==='quote pending')fireEvent.click(within(purchase).getByText('Transaction details'));
  const reviewDetails=within(purchase).getByText(quotedTerms.termsHash).closest('details')!;
  if(reviewBefore!==null)expect(reviewDetails.textContent).toBe(reviewBefore);
  expect(within(reviewDetails).getByText(quotedTerms.question).textContent).toBe(quotedTerms.question);
  expect(within(reviewDetails).getByText('0.400001 USDC').textContent).toBe('0.400001 USDC');
  expect(within(reviewDetails).getByText('1000 bps').textContent).toBe('1000 bps');
  expect(JSON.stringify(quotedTerms)).toBe(termsBefore);
  expect(within(reviewDetails).getByText('0.004001 USDC').textContent).toBe('0.004001 USDC');
  expect(within(reviewDetails).getByText('0.396000 USDC').textContent).toBe('0.396000 USDC');
  expect(within(reviewDetails).getByText('1000 tokens').textContent).toBe('1000 tokens');
  expect(JSON.stringify(answer,(_,value)=>typeof value==='bigint'?value.toString():value)).toBe(quoteBefore);
  fireEvent.click(buyButton);
  await waitFor(()=>expect(runtime.submit).toHaveBeenCalledExactlyOnceWith(expect.any(String),`buy-${answer.prepared.payer}-${quotedTerms.marketId}`,answer.prepared));
  expect(vi.mocked(runtime.submit).mock.calls[0]![2]).toBe(answer.prepared);expect(runtime.quote).toHaveBeenCalledTimes(1);
  expect(JSON.stringify(record)).toBe(before);expect(record.packet).toBe(signedPayload);expect(record.packetSha256).toBe(packetHash);
 });
 it('uses the selected accepted query context after a preview and cache refresh without an extra fetch',async()=>{
  const endpoint='http://127.0.0.1:4173',pending=deferred<Response>(),marketRead=vi.fn(()=>pending.promise),analytics:string[]=[],runtime=purchasePorts(),accepted=vi.fn();
  const fetch=vi.fn((input:string,options:RequestInit)=>{
   const url=new URL(input);expect(url.origin).toBe(endpoint);expect(options.method).toBe('GET');expect(new Headers(options.headers).has('authorization')).toBe(false);
   if(url.pathname==='/markets'){expect(url.search).toBe('');return marketRead();}
   expect(url.pathname).toBe('/v2/market-analytics/'+nativeProjection.markets[1]!.market_id);
   expect([...url.searchParams.entries()]).toEqual([['view','history'],['period','all-time'],['limit','100']]);
   analytics.push(url.href);return Promise.resolve(Response.json({error:'unavailable'},{status:503}));
  });vi.stubGlobal('fetch',fetch);
  const selected=nativeProjection.markets[1]!,selectedInput=nativeCatalogue()[1]!;history.replaceState(null,'',`/markets/${selected.market_id}`);
  const h=appHarness({endpoint,runtime,experience:true,onAcceptedContext:accepted});
  expect(screen.getByRole('status',{name:'Model binding'}).textContent).toMatch(/Current immutable market unavailable/);
  fireEvent.change(screen.getByRole('combobox',{name:'Reconstruction preview'}),{target:{value:catalogJson.items[0]!.match_id}});
  await act(async()=>{pending.resolve(new Response(JSON.stringify(nativeProjection),{headers:{'content-type':'application/json'}}));await pending.promise;});await purchaseReady();
  expectCurrentInput(selected);expect(within(screen.getByRole('radio',{name:'Yes',checked:true})).getByText('Yes',{selector:'.ticket-outcome-name'}).textContent).toBe('Yes');
  expect(accepted.mock.lastCall?.[0]?.nativeTerms).toEqual(selectedInput);
  expect(accepted.mock.lastCall?.[0]?.terms.marketId).toBe(selected.market_id);expect(accepted.mock.lastCall?.[0]?.terms.termsHash).toBe(selected.terms_hash);
  await act(async()=>{h.client.setQueryData(['markets',endpoint],{...nativeProjection,cursor:{seq:'5'}});});
  await waitFor(()=>{expectCurrentInput(selected);expect(accepted.mock.lastCall?.[0]?.nativeTerms).toEqual(selectedInput);});
  expect(accepted.mock.lastCall?.[0]?.terms.marketId).toBe(selected.market_id);expect(accepted.mock.lastCall?.[0]?.terms.termsHash).toBe(selected.terms_hash);
  expect((screen.getByRole('combobox',{name:'Reconstruction preview'}) as HTMLSelectElement).value).toBe(catalogJson.items[0]!.match_id);
  expect(marketRead).toHaveBeenCalledTimes(1);expect(analytics.length).toBeGreaterThan(0);expect(fetch).toHaveBeenCalledTimes(1+analytics.length);expect(runtime.quote).not.toHaveBeenCalled();expect(runtime.submit).not.toHaveBeenCalled();
 });
 it('does not pass an unverified direct input to the model',async()=>{
  const catalogue=nativeCatalogue().map(row=>({...row,terms_hash:'0'.repeat(64)}));appHarness({endpoint:null,catalogue,experience:true});
  await screen.findByText('Terms catalogue is unverified');
  expect(screen.getByRole('status',{name:'Model binding'}).textContent).toMatch(/Current immutable market unavailable/);
  expect(within(screen.getByRole('region',{name:'Scenario map'})).queryByText(catalogue[0]!.market_id)).toBeNull();
 });
 it.each(['/leaderboard','/profile/11111111111111111111111111111111'])('keeps all experience contents hidden and inert on the social route %s',path=>{
  history.replaceState(null,'',path);const h=appHarness({endpoint:null,experience:true});
  expect(screen.queryByRole('region',{name:'Scenario map'})).toBeNull();expect(screen.queryByRole('region',{name:'Match preview'})).toBeNull();
  const map=h.ui.container.querySelector('.demo-scenario-map'),picker=h.ui.container.querySelector('.demo-match-picker');
  expect(map?.closest('[hidden][inert]')).toBeTruthy();expect(picker?.closest('[hidden][inert]')).toBe(map?.closest('[hidden][inert]'));
 });
});
