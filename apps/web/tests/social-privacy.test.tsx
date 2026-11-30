import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {SocialView} from '../src/social/social-view';
import {ENDPOINT,WALLET,OTHER,MARKET_ID,deferred,socialFixture} from './fixtures/social';
// DS3.3-DELTA row 7: the profile's completed positions live in their own History tab.
async function openHistory(){fireEvent.mouseDown(await screen.findByRole('tab',{name:'History'}),{button:0,ctrlKey:false});return screen.findByRole('table',{name:'Completed positions'});}

import React from 'react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {App,type PurchaseRuntime} from '../src/app';
import {nativeProjection,simulatedChain,simulatedQuote} from './fixtures/synthetic-wallet';
import {operationFixture} from './fixtures/operations';
beforeEach(()=>vi.stubGlobal('crypto',webcrypto));
afterEach(()=>{cleanup();vi.unstubAllGlobals();localStorage.clear();});
function openActivity(){fireEvent.click(screen.getByRole('button',{name:'Activity'}));const region=screen.getByRole('region',{name:'Operations'});fireEvent.click(within(region).getByText('Transaction details'));return screen.getByRole('dialog',{name:'Activity'});}
function closeActivity(){fireEvent.click(within(screen.getByRole('dialog',{name:'Activity'})).getByRole('button',{name:'Close'}));}
function operationState(){openActivity();const state=screen.getByLabelText('State').textContent;closeActivity();return state;}

test('public_chain_does_not_require_disclosure_bit_and_owner_x_edit_preserves_cas',async()=>{
 const f=await socialFixture();await f.auth.login();vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth} demoMode="local-rehearsal"/>);
 expect(await screen.findByRole('table',{name:'Public positions · lifetime basis'})).toBeTruthy();
 await openHistory();
 expect(screen.queryByLabelText('Publish open positions')).toBeNull();
 fireEvent.change(await screen.findByLabelText('Profile name'),{target:{value:'<local owner>'}});fireEvent.click(screen.getByRole('button',{name:'Save name'}));
 await screen.findByText('<local owner>');await screen.findByLabelText('Allow public X link');
 fireEvent.click(screen.getByLabelText('Allow public X link'));fireEvent.click(screen.getByRole('button',{name:'Save choices'}));
 await waitFor(()=>expect(f.requests.find(r=>r.path==='/v1/privacy')?.body).toEqual({expected_version:'1',reveal_open_positions:false,x_public_link:true}));
 expect(f.requests.filter(r=>r.body).every(r=>!JSON.stringify(r.body).includes('Bearer'))).toBe(true);
 expect(await screen.findByText(/On-chain positions and activity are public/)).toBeTruthy();
 fireEvent.mouseDown(await screen.findByRole('tab',{name:'Open positions'}),{button:0,ctrlKey:false});
 expect(await screen.findByRole('table',{name:'Public positions · lifetime basis'})).toBeTruthy();
});
test('late_private_response_ignored_after_logout',async()=>{
 const f=await socialFixture(),pending=deferred<void>(),accepted=deferred<Response>();await f.auth.login();
 const fetchAfterAcceptance:typeof fetch=async(input,init)=>{
  const response=await f.fetch(input,init);
  if(new URL(String(input)).pathname==='/v1/profile'&&init?.method==='POST'){accepted.resolve(response);await pending.promise;}
  return response;
 };
 vi.stubGlobal('fetch',fetchAfterAcceptance);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth} demoMode="local-rehearsal" marketCandidates={[{marketId:MARKET_ID}]}/>);
 await openHistory();
 const target=`/markets/${MARKET_ID}?referrer=${WALLET}`;
 const prepare=async()=>{await waitFor(()=>expect(screen.getByRole('button',{name:'Share'}).hasAttribute('disabled')).toBe(false));fireEvent.click(screen.getByRole('button',{name:'Share'}));};
 await prepare();await screen.findByRole('img',{name:'Result card'});
 expect(screen.getByRole('link',{name:'Market and referral link'}).getAttribute('href')).toBe(target);
 fireEvent.change(screen.getByLabelText('Profile name'),{target:{value:'late-private-sentinel'}});fireEvent.click(screen.getByRole('button',{name:'Save name'}));
 await waitFor(()=>expect(f.requests.some(r=>r.path==='/v1/profile'&&r.body!==null)).toBe(true));
 expect(f.requests.find(r=>r.path==='/v1/profile'&&r.body!==null)?.body).toEqual({expected_version:'0',display_name:'late-private-sentinel'});
 await waitFor(()=>expect(f.profile()).toMatchObject({version:'1',display_name:'late-private-sentinel'}));
 const response=await accepted.promise;expect(response.status).toBe(200);expect(await response.clone().json()).toMatchObject({version:'1',display_name:'late-private-sentinel'});
 fireEvent.click(screen.getByRole('button',{name:'Log out'}));await screen.findByRole('button',{name:'Log in with wallet'});
 await act(async()=>{pending.resolve();await Promise.resolve();});
 expect(screen.queryByLabelText('Profile name')).toBeNull();expect(screen.queryByText('late-private-sentinel')).toBeNull();
 expect(screen.queryByRole('link',{name:'Market and referral link'})).toBeNull();
 await prepare();await screen.findByText('Could not prepare this card. Refresh your profile and sharing choices.');
 expect(screen.queryByRole('link',{name:'Market and referral link'})).toBeNull();
 fireEvent.click(screen.getByRole('button',{name:'Refresh public data'}));await screen.findByRole('heading',{name:'late-private-sentinel'});
 expect(screen.queryByLabelText('Profile name')).toBeNull();
 await prepare();await screen.findByRole('img',{name:'Result card'});
 expect(screen.getByRole('link',{name:'Market and referral link'}).getAttribute('href')).toBe(target);
});
test('wallet_switch_and_session_expiry_remove_private_controls',async()=>{
 const f=await socialFixture();await f.auth.login();vi.stubGlobal('fetch',f.fetch);
 const view=render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth} demoMode="local-rehearsal"/>);
 await screen.findByLabelText('Profile name');f.switchWallet();
 view.rerender(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth} demoMode="local-rehearsal"/>);
 expect(screen.queryByLabelText('Profile name')).toBeNull();
 cleanup();const g=await socialFixture();await g.auth.login();vi.stubGlobal('fetch',g.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={g.auth}/>);
 await screen.findByLabelText('Profile name');g.expire();
 await waitFor(()=>expect(screen.queryByLabelText('Profile name')).toBeNull(),{timeout:2500});
});
test('typed_handle_fixture_not_live_proof_begin_pending_callback_unlink',async()=>{
 const f=await socialFixture();await f.auth.login();vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth} demoMode="local-rehearsal"/>);
 await screen.findByLabelText('Profile name');
 expect((screen.getByRole('button',{name:'Link X'}) as HTMLButtonElement).disabled).toBe(true);
 fireEvent.click(screen.getByLabelText('Allow public X link'));fireEvent.click(screen.getByRole('button',{name:'Link X'}));
 await screen.findByText(/Awaiting callback/);fireEvent.change(screen.getByLabelText('Callback code'),{target:{value:'synthetic-code'}});
 fireEvent.click(screen.getByRole('button',{name:'Complete X link'}));
 await screen.findByText('@fixture_handle');expect(f.profile().x_link!.observed_at).toMatch(/^[1-9][0-9]*$/);expect(screen.getByRole('link',{name:'@fixture_handle on X'}).closest('p')!.textContent).toContain('Verified on X · Test evidence');expect(screen.getByText(/Metadata observation/).textContent).toContain('oauth2_pkce_s256');expect(screen.getByText(/Fixture.*not live/i)).toBeTruthy();
 expect(document.body.textContent).not.toContain('synthetic-code');
 fireEvent.click(await screen.findByRole('button',{name:'Unlink X'}));await waitFor(()=>expect(screen.queryByText('@fixture_handle')).toBeNull());
});
test('unsafe_private_dto_rejected_and_service_error_redacted',async()=>{
 const f=await socialFixture();f.setProfile({...f.profile(),private_token:'never-public-sentinel'});vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}}/>);
 await screen.findByText('Profile metadata unavailable. Public on-chain positions remain visible.');expect(document.body.textContent).not.toContain('never-public-sentinel');
 expect(await openHistory()).toBeTruthy();
});
test('late_login_result_cannot_reopen_logout_or_other_route',async()=>{
 const f=await socialFixture(),wait=deferred<void>(),login=f.auth.login;
 const auth={...f.auth,login:async()=>{await wait.promise;return login();}};
 vi.stubGlobal('fetch',f.fetch);const view=render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={auth}/>);
 await screen.findByRole('button',{name:'Log in with wallet'});fireEvent.click(screen.getByRole('button',{name:'Log in with wallet'}));
 view.rerender(<SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}} auth={auth}/>);
 await act(async()=>{wait.resolve();await Promise.resolve();});
 expect(screen.queryByLabelText('Profile name')).toBeNull();
});

test('actual_App_owns_leaderboard_route_without_a_market_response',()=>{
 history.replaceState(null,'','/leaderboard');
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 try {
  render(<QueryClientProvider client={client}><App endpoint={null}/></QueryClientProvider>);
  expect(screen.getByRole('heading',{name:'Leaderboard'})).toBeTruthy();
 } finally {cleanup();client.clear();history.replaceState(null,'','/markets');}
});

function tradeCta(){return screen.getByRole('region',{name:'Purchase'}).querySelector<HTMLButtonElement>('button.glass-cta')!;}
function settings5(){
 fireEvent.click(screen.getByRole('button',{name:'Trade settings'}));
 const dialog=screen.getByRole('dialog',{name:'Trade settings'});
 fireEvent.click(within(dialog).getByRole('button',{name:'5 %'}));
 fireEvent.click(within(dialog).getByRole('button',{name:'Done'}));
}
function expectSettings5(){
 expect(screen.getByRole('button',{name:'Max slippage 5 %'})).toBeTruthy();
 fireEvent.click(screen.getByRole('button',{name:'Trade settings'}));
 const dialog=screen.getByRole('dialog',{name:'Trade settings'});
 expect((within(dialog).getByRole('textbox',{name:'Custom max slippage (%)'}) as HTMLInputElement).value).toBe('5');
 fireEvent.click(within(dialog).getByRole('button',{name:'Done'}));
}

test('actual_App_routes_and_referrer_popstate_fence_pending_buy_and_keep_draft_journal',async()=>{
 history.replaceState(null,'','/markets');
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 const catalogue=nativeProjection.markets.map(({market_id,question_key,terms_hash,original_terms})=>({market_id,question_key,terms_hash,original_terms}));
 const pending=deferred<ReturnType<typeof simulatedQuote>>(),freshPending=deferred<ReturnType<typeof simulatedQuote>>();let answer!:ReturnType<typeof simulatedQuote>,freshAnswer!:ReturnType<typeof simulatedQuote>;
 const record=operationFixture('confirmed',true),saved=structuredClone(record);let quoteCount=0;
 const runtime:PurchaseRuntime={invalidate:vi.fn(),getChain:async terms=>simulatedChain(terms),quote:vi.fn(async(draft,chain)=>{const next=simulatedQuote(draft,chain);if(quoteCount++===0){answer=next;return pending.promise;}if(quoteCount===2){freshAnswer=next;return freshPending.promise;}return next;}),submit:vi.fn(),list:async()=>[record],track:vi.fn(async()=>{})};
 try {
  render(<QueryClientProvider client={client}><App endpoint={null} catalogue={catalogue} runtime={runtime}/></QueryClientProvider>);
  await screen.findByText('Open');
  const amount=screen.getByRole('textbox',{name:'Amount USDC'}),outcome=screen.getByRole('radio',{name:'Team 2'});
  fireEvent.change(amount,{target:{value:'0.400001'}});fireEvent.click(outcome);
  settings5();

  await waitFor(()=>expect(runtime.quote).toHaveBeenCalledTimes(1));
  fireEvent.click(screen.getByRole('link',{name:'Leaderboard'}));
  expect(screen.getByRole('heading',{name:'Leaderboard'})).toBeTruthy();
  const moneySubtree=amount.closest('[hidden]');expect(moneySubtree).not.toBeNull();expect(moneySubtree!.hasAttribute('inert')).toBe(true);
  openActivity();expect(screen.getByLabelText('State').textContent).toBe('UNKNOWN');
  expect(screen.getAllByRole('button',{name:'Check status'})).toHaveLength(1);expect(runtime.track).not.toHaveBeenCalled();closeActivity();
  await act(async()=>{history.pushState(null,'',`/markets?referrer=${WALLET}`);window.dispatchEvent(new PopStateEvent('popstate'));});
  openActivity();const check=screen.getByRole('button',{name:'Check status'});fireEvent.click(check);await waitFor(()=>expect(runtime.track).toHaveBeenCalledWith(record.id));await waitFor(()=>expect(check.hasAttribute('disabled')).toBe(false));closeActivity();
  await waitFor(()=>expect(runtime.quote).toHaveBeenCalledTimes(2));
  await act(async()=>{pending.resolve(answer);await Promise.resolve();});
  expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();
  expect(screen.getByRole('textbox',{name:'Amount USDC'})).toBe(amount);expect((amount as HTMLInputElement).value).toBe('0.400001');
  expect(screen.getByRole('radio',{name:'Team 2'})).toBe(outcome);expect(outcome.getAttribute('aria-checked')).toBe('true');
  expect(vi.mocked(runtime.quote).mock.calls[0]![0]).toMatchObject({gross:400001n,outcome:1,referrer:null});
  expect(answer.review.referrer).toBeNull();expect(runtime.submit).not.toHaveBeenCalled();
  await act(async()=>{freshPending.resolve(freshAnswer);await Promise.resolve();});
  await screen.findByRole('region',{name:'Purchase summary'});
  expect(vi.mocked(runtime.quote).mock.calls[1]![0]).toEqual({gross:400001n,outcome:1,toleranceBps:500,referrer:WALLET});
  expect(vi.mocked(runtime.quote).mock.calls[1]![1].terms.marketId).toBe(catalogue[0]!.market_id);
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(within(screen.getByText('Transaction details').closest('details')!).getByText(`Referrer: ${WALLET}`)).toBeTruthy();
  await act(async()=>{history.pushState(null,'',`/markets?referrer=So11111111111111111111111111111111111111112`);window.dispatchEvent(new PopStateEvent('popstate'));});
  expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();expect(operationState()).toBe('UNKNOWN');
  await screen.findByRole('region',{name:'Purchase summary'});
  expect(vi.mocked(runtime.quote).mock.calls[2]![0]).toEqual({gross:400001n,outcome:1,toleranceBps:500,referrer:OTHER});
  expectSettings5();
  expect(record).toEqual(saved);expect(runtime.submit).not.toHaveBeenCalled();
 } finally {pending.resolve(answer);freshPending.resolve(freshAnswer);cleanup();client.clear();history.replaceState(null,'','/markets');}
});

test.each([WALLET,OTHER,null])('actual_App_initial_referrer_link_preserves_original_market_draft_and_review_%s',async referrer=>{
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 const catalogue=nativeProjection.markets.map(({market_id,question_key,terms_hash,original_terms})=>({market_id,question_key,terms_hash,original_terms}));
 history.replaceState(null,'',`/markets/${catalogue[0]!.market_id}${referrer===null?'':`?referrer=${referrer}`}`);
 const runtime:PurchaseRuntime={invalidate:vi.fn(),getChain:async terms=>simulatedChain(terms),quote:vi.fn(async(draft,chain)=>simulatedQuote(draft,chain)),submit:vi.fn(),list:async()=>[],track:vi.fn()};
 try {
  render(<QueryClientProvider client={client}><App endpoint={null} catalogue={catalogue} runtime={runtime}/></QueryClientProvider>);
  await screen.findByText('Open');
  fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0.400001'}});
  fireEvent.click(screen.getByRole('radio',{name:'Team 2'}));settings5();
  await screen.findByRole('region',{name:'Purchase summary'});
  expect(vi.mocked(runtime.quote).mock.calls[0]![0]).toEqual({gross:400001n,outcome:1,toleranceBps:500,referrer});
  expect(vi.mocked(runtime.quote).mock.calls[0]![1].terms.marketId).toBe(catalogue[0]!.market_id);
  expect(screen.getByRole('region',{name:'Purchase'}).textContent).toContain(`Referrer: ${referrer??'none'}`);
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(within(screen.getByText('Transaction details').closest('details')!).getByText(`Referrer: ${referrer??'none'}`)).toBeTruthy();
  expect(runtime.submit).not.toHaveBeenCalled();
 } finally {cleanup();client.clear();history.replaceState(null,'','/markets');}
});

test.each(['','not-a-wallet','1'.repeat(33),'z'.repeat(44),`${WALLET}&referrer=${OTHER}`,`${WALLET}&referrer=${WALLET}`])('actual_App_invalid_referrer_link_refuses_quote_with_English_correction_%s',async value=>{
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 const catalogue=nativeProjection.markets.map(({market_id,question_key,terms_hash,original_terms})=>({market_id,question_key,terms_hash,original_terms}));
 history.replaceState(null,'',`/markets/${catalogue[0]!.market_id}?referrer=${value}`);
 const runtime:PurchaseRuntime={invalidate:vi.fn(),getChain:async terms=>simulatedChain(terms),quote:vi.fn(async(draft,chain)=>simulatedQuote(draft,chain)),submit:vi.fn(),list:async()=>[],track:vi.fn()};
 try {
  render(<QueryClientProvider client={client}><App endpoint={null} catalogue={catalogue} runtime={runtime}/></QueryClientProvider>);
  await screen.findByRole('radio',{name:'Team 2'});
  fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0.400001'}});
  await waitFor(()=>expect(tradeCta().hasAttribute('disabled')).toBe(true));
  expect(within(screen.getByRole('region',{name:'Purchase'})).getByRole('status').textContent).toMatch(/invalid referrer.*valid referral link.*without it/i);

  fireEvent.click(tradeCta());expect(runtime.quote).not.toHaveBeenCalled();expect(runtime.submit).not.toHaveBeenCalled();
 } finally {cleanup();client.clear();history.replaceState(null,'','/markets');}
});

test('actual_App_navigate_referrer_replacement_fences_late_quote_preserves_draft_and_signed_journal',async()=>{
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 const catalogue=nativeProjection.markets.map(({market_id,question_key,terms_hash,original_terms})=>({market_id,question_key,terms_hash,original_terms}));
 const path=`/markets/${catalogue[0]!.market_id}`;history.replaceState(null,'',`${path}?referrer=${WALLET}`);
 const pending=deferred<ReturnType<typeof simulatedQuote>>(),record=operationFixture('confirmed',true),saved=structuredClone(record);let old!:ReturnType<typeof simulatedQuote>,count=0;
 const runtime:PurchaseRuntime={invalidate:vi.fn(),getChain:async terms=>simulatedChain(terms),quote:vi.fn(async(draft,chain)=>{const next=simulatedQuote(draft,chain);if(count++===0){old=next;return pending.promise;}return next;}),submit:vi.fn(),list:async()=>[record],track:vi.fn()};
 try {
  render(<QueryClientProvider client={client}><App endpoint={null} catalogue={catalogue} runtime={runtime}/></QueryClientProvider>);
  await screen.findByText('Open');
  const amount=screen.getByRole('textbox',{name:'Amount USDC'}),outcome=screen.getByRole('radio',{name:'Team 2'});
  fireEvent.change(amount,{target:{value:'0.400001'}});fireEvent.click(outcome);settings5();
  await waitFor(()=>expect(runtime.quote).toHaveBeenCalledTimes(1));
  const link=screen.getByRole('link',{name:'Live'});link.setAttribute('href',`${path}?referrer=${OTHER}`);fireEvent.click(link);
  expect(location.search).toBe(`?referrer=${OTHER}`);
  await act(async()=>{pending.resolve(old);await Promise.resolve();});expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();
  expect(screen.getByRole('textbox',{name:'Amount USDC'})).toBe(amount);expect((amount as HTMLInputElement).value).toBe('0.400001');
  expect(screen.getByRole('radio',{name:'Team 2'})).toBe(outcome);expect(outcome.getAttribute('aria-checked')).toBe('true');
  expectSettings5();
  await screen.findByRole('region',{name:'Purchase summary'});
  expect(vi.mocked(runtime.quote).mock.calls[0]![0]).toEqual({gross:400001n,outcome:1,toleranceBps:500,referrer:WALLET});
  expect(vi.mocked(runtime.quote).mock.calls[1]![0]).toEqual({gross:400001n,outcome:1,toleranceBps:500,referrer:OTHER});
  expect(vi.mocked(runtime.quote).mock.calls[1]![1].terms.marketId).toBe(catalogue[0]!.market_id);
  expect(screen.queryByRole('dialog')).toBeNull();expect(within(screen.getByText('Transaction details').closest('details')!).getByText(`Referrer: ${OTHER}`)).toBeTruthy();
  link.setAttribute('href',`${path}?referrer=${WALLET}&referrer=${OTHER}`);fireEvent.click(link);
  expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();expect(tradeCta().hasAttribute('disabled')).toBe(true);
  expect(new URLSearchParams(location.search).getAll('referrer')).toEqual([WALLET,OTHER]);
  expect(record).toEqual(saved);expect(operationState()).toBe('UNKNOWN');expect(runtime.submit).not.toHaveBeenCalled();
 } finally {pending.resolve(old);cleanup();client.clear();history.replaceState(null,'','/markets');}
});

test('actual_App_bounds_physical_chain_calls_across_runtime_endpoint_churn_and_drains_latest_owner',async()=>{
 history.replaceState(null,'','/markets');
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 vi.stubGlobal('fetch',vi.fn(async()=>Response.json(nativeProjection)));
 type Metric=Parameters<NonNullable<Parameters<typeof App>[0]['onSnapshotMetrics']>>[0];
 const metrics:Metric[]=[],held:(()=>void)[]=[],calls:{owner:number;market:string}[]=[];
 let physical=0,physicalHighwater=0,released=false;
 const make=(owner:number):PurchaseRuntime=>({invalidate:vi.fn(),getChain:terms=>{
  calls.push({owner,market:terms.marketId});physical++;physicalHighwater=Math.max(physicalHighwater,physical);
  const result=owner===9?Promise.resolve({...simulatedChain(terms),sourceHealthy:false}):new Promise<ReturnType<typeof simulatedChain>>(resolve=>{
   const complete=()=>resolve(simulatedChain(terms));held.push(complete);if(released)complete();
  });
  return result.finally(()=>{physical--;});
 },quote:vi.fn(),submit:vi.fn(),list:async()=>[],track:async()=>{}});
 const view=(owner:number)=><QueryClientProvider client={client}><App endpoint={`http://127.0.0.1:${4173+owner}`} runtime={make(owner)} onSnapshotMetrics={value=>metrics.push(value)}/></QueryClientProvider>;
 const mounted=render(view(0));
 try {
  await waitFor(()=>expect(calls.length).toBeGreaterThan(0));
  for(let owner=1;owner<=9;owner++){
   await act(async()=>{mounted.rerender(view(owner));});
   await waitFor(()=>expect(screen.getByRole('radio',{name:'Team 1'})).toBeTruthy());
  }
  expect(calls.length).toBeLessThanOrEqual(8);expect(physicalHighwater).toBeLessThanOrEqual(8);
  expect(metrics.at(-1)).toMatchObject({chain_inflight:physical,chain_highwater:physicalHighwater,chain_pending:true});
  await act(async()=>{held[0]!();await Promise.resolve();});
  await waitFor(()=>expect(calls.some(call=>call.owner===9)).toBe(true));
  expect(calls.length).toBeLessThanOrEqual(9);expect(calls.at(-1)).toEqual({owner:9,market:nativeProjection.markets[0]!.market_id});
  expect(calls.filter(call=>call.owner===9)).toHaveLength(1);
  expect(tradeCta().hasAttribute('disabled')).toBe(true);
  released=true;await act(async()=>{held.forEach(resolve=>resolve());await Promise.resolve();});
  expect(tradeCta().hasAttribute('disabled')).toBe(true);
  expect(metrics.at(-1)).toMatchObject({chain_inflight:0,chain_highwater:physicalHighwater,chain_pending:false});
 } finally {released=true;held.forEach(resolve=>resolve());cleanup();client.clear();history.replaceState(null,'','/markets');}
});

/** Actual OwnerControls remounts, with committed synthetic profile versions. */
async function advanceProfile(f:Awaited<ReturnType<typeof socialFixture>>,version:number){
 while(BigInt(f.profile().version)<BigInt(version))await f.auth.access(async token=>{const response=await f.fetch(ENDPOINT+'/v1/profile',{method:'POST',headers:{authorization:'Bearer '+token},body:JSON.stringify({expected_version:f.profile().version,display_name:'Synthetic owner'})});expect(response.ok).toBe(true);});
}
test('fresh_x_consent_is_required_for_owner_versions_4_and_6',async()=>{
 const f=await socialFixture();await f.auth.login();await advanceProfile(f,4);vi.stubGlobal('fetch',f.fetch);const begins:string[]=[];f.setBeforePost(async path=>{if(path==='/v1/x/begin')begins.push(f.profile().version);});
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth} demoMode="local-rehearsal"/>);
 for(const version of [4,6]){
  if(version===6){await advanceProfile(f,6);fireEvent.click(screen.getByRole('button',{name:'Refresh public data'}));}
  const consent=await screen.findByLabelText('Allow public X link'),begin=screen.getByRole('button',{name:'Link X'});expect((consent as HTMLInputElement).checked).toBe(false);expect((begin as HTMLButtonElement).disabled).toBe(true);fireEvent.click(begin);expect(begins).toHaveLength(version===4?0:1);
  fireEvent.click(consent);expect((begin as HTMLButtonElement).disabled).toBe(false);fireEvent.click(begin);await screen.findByText('Awaiting callback');expect(begins).toHaveLength(version===4?1:2);
 }
 expect(begins).toEqual(['4','6']);expect(f.requests.filter(row=>row.path==='/v1/x/begin').every(row=>row.body?.express_public_link_consent===true)).toBe(true);
});
test('unlink_persists_privacy_cas_then_fresh_checkbox_begins_version_7',async()=>{
 const f=await socialFixture();await f.auth.login();await f.auth.access(async token=>{expect((await f.fetch(ENDPOINT+'/v1/x/callback',{method:'POST',headers:{authorization:'Bearer '+token},body:JSON.stringify({state:'synthetic',code:'synthetic'})})).ok).toBe(true);});await advanceProfile(f,5);vi.stubGlobal('fetch',f.fetch);
 const begins:string[]=[];f.setBeforePost(async path=>{if(path==='/v1/x/begin')begins.push(f.profile().version);});render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth} demoMode="local-rehearsal"/>);
 await screen.findByText('@fixture_handle');fireEvent.click(await screen.findByRole('button',{name:'Unlink X'}));await waitFor(()=>expect(f.profile().version).toBe('6'));await waitFor(()=>expect(screen.queryByRole('button',{name:'Unlink X'})).toBeNull());
 const old=await screen.findByLabelText('Allow public X link');expect((old as HTMLInputElement).checked).toBe(false);fireEvent.click(old);fireEvent.click(screen.getByRole('button',{name:'Save choices'}));await waitFor(()=>expect(f.profile().version).toBe('7'));await waitFor(()=>expect(old.isConnected).toBe(false));
 expect(f.requests.filter(row=>row.path==='/v1/privacy').map(row=>row.body)).toEqual([{expected_version:'6',reveal_open_positions:false,x_public_link:true}]);const fresh=await screen.findByLabelText('Allow public X link'),begin=screen.getByRole('button',{name:'Link X'});expect((fresh as HTMLInputElement).checked).toBe(false);expect((begin as HTMLButtonElement).disabled).toBe(true);fireEvent.click(begin);expect(begins).toEqual([]);fireEvent.click(fresh);fireEvent.click(begin);await screen.findByText('Awaiting callback');expect(begins).toEqual(['7']);
});
test('privacy_cas_failure_is_visible_and_does_not_mutate_x_or_chain_facts',async()=>{
 const f=await socialFixture();await f.auth.login();vi.stubGlobal('fetch',f.fetch);f.setBeforePost(async path=>{if(path==='/v1/privacy')await advanceProfile(f,1);});render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth}/>);await screen.findByLabelText('Allow public X link');fireEvent.click(screen.getByLabelText('Allow public X link'));fireEvent.click(screen.getByRole('button',{name:'Save choices'}));await screen.findByRole('alert');expect(screen.getByRole('alert').textContent).toContain('Could not save your changes');expect(f.privateProfile().consent.reveal_open_positions).toBe(false);expect(f.privateProfile().consent.x_public_link).toBe(false);expect(screen.getByRole('table',{name:'Public positions · lifetime basis'})).toBeTruthy();expect(f.requests.filter(row=>row.path==='/v1/x/begin')).toHaveLength(0);
});

test('refused_x_callback_clears_pending_code_without_publishing_a_link',async()=>{
 const f=await socialFixture();await f.auth.login();let callbacks=0;
 vi.stubGlobal('fetch',async(input:RequestInfo|URL,init?:RequestInit)=>{if(new URL(String(input)).pathname==='/v1/x/callback'&&init?.method==='POST'){callbacks++;return Response.json({error:'x_refused'},{status:400});}return f.fetch(input,init);});
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth} demoMode="local-rehearsal"/>);
 await screen.findByLabelText('Allow public X link');fireEvent.click(screen.getByLabelText('Allow public X link'));fireEvent.click(screen.getByRole('button',{name:'Link X'}));await screen.findByText('Awaiting callback');
 fireEvent.change(screen.getByLabelText('Callback code'),{target:{value:'synthetic-consumed'}});fireEvent.click(screen.getByRole('button',{name:'Complete X link'}));
 await screen.findByRole('alert');expect(screen.getByRole('alert').textContent).toBe('Could not save your changes. Refresh the profile and try again.');expect(callbacks).toBe(1);expect(f.profile().x_link).toBeNull();expect(screen.queryByLabelText('Callback code')).toBeNull();expect(screen.queryByText('synthetic-consumed')).toBeNull();expect(screen.queryByText('@fixture_handle')).toBeNull();
});


test('x_only_privacy_reload_preserves_deprecated_bit_and_has_no_chain_visibility_toggle',async()=>{
 const f=await socialFixture();await f.auth.login();
 await f.auth.access(async token=>{expect((await f.fetch(ENDPOINT+'/v1/privacy',{method:'POST',headers:{authorization:'Bearer '+token},body:JSON.stringify({expected_version:'0',reveal_open_positions:true,x_public_link:false})})).ok).toBe(true);});
 vi.stubGlobal('fetch',f.fetch);render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth}/>);
 await screen.findByLabelText('Allow public X link');expect(screen.queryByLabelText('Publish open positions')).toBeNull();
 fireEvent.click(screen.getByLabelText('Allow public X link'));fireEvent.click(screen.getByRole('button',{name:'Save choices'}));
 await waitFor(()=>expect(f.requests.filter(row=>row.path==='/v1/privacy').at(-1)?.body).toEqual({expected_version:'1',reveal_open_positions:true,x_public_link:true}));
});

test('owner_authenticated_profile_preserves_saved_name_when_public_metadata_is_unavailable',async()=>{
 const f=await socialFixture();await f.auth.login();
 await f.auth.access(async token=>{
  expect((await f.fetch(ENDPOINT+'/v1/profile',{method:'POST',headers:{authorization:'Bearer '+token},body:JSON.stringify({expected_version:'0',display_name:'Saved owner nickname'})})).ok).toBe(true);
  expect((await f.fetch(ENDPOINT+'/v1/privacy',{method:'POST',headers:{authorization:'Bearer '+token},body:JSON.stringify({expected_version:'1',reveal_open_positions:true,x_public_link:false})})).ok).toBe(true);
 });
 f.setProfileStatus(503);vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth}/>);
 const name=await screen.findByLabelText('Profile name');
 expect((name as HTMLInputElement).value).toBe('Saved owner nickname');
 expect(screen.getByText('Profile metadata unavailable. Public on-chain positions remain visible.')).toBeTruthy();
 expect(screen.getByRole('table',{name:'Public positions · lifetime basis'})).toBeTruthy();
 expect(f.requests.some(row=>row.path==='/v1/profile'&&row.body===null&&row.authorization?.startsWith('Bearer '))).toBe(true);
 fireEvent.click(screen.getByRole('button',{name:'Save name'}));
 await waitFor(()=>expect(f.requests.filter(row=>row.path==='/v1/profile'&&row.body!==null).at(-1)?.body).toEqual({expected_version:'2',display_name:'Saved owner nickname'}));
 await waitFor(()=>expect(f.privateProfile()).toMatchObject({version:'3',display_name:'Saved owner nickname'}));
 await waitFor(()=>expect(screen.getByRole('button',{name:'Save name'}).hasAttribute('disabled')).toBe(false));
 const consent=await screen.findByLabelText('Allow public X link');fireEvent.click(consent);fireEvent.click(screen.getByRole('button',{name:'Save choices'}));
 await waitFor(()=>expect(f.requests.filter(row=>row.path==='/v1/privacy').at(-1)?.body).toEqual({expected_version:'3',reveal_open_positions:true,x_public_link:true}));
 expect(f.privateProfile().display_name).toBe('Saved owner nickname');expect(screen.queryByLabelText('Publish open positions')).toBeNull();
});

import {createPublicApiProfile,type ApiEndpoint} from '@flashpoint/client';
import {loadProfileSnapshot} from '../src/api/social-queries';
test('profile_snapshot_uses_branded_endpoint_and_keeps_public_chain_without_metadata',async()=>{
 const endpoint=createPublicApiProfile('https://api.flashpoint.example'),f=await socialFixture();
 const transport:typeof fetch=(input,init)=>{const url=new URL(String(input));return f.fetch(ENDPOINT+url.pathname+url.search,init);},fetcher=vi.fn(transport);
 vi.stubGlobal('fetch',fetcher);
 const read=()=>loadProfileSnapshot(endpoint,WALLET,{period:'7d'},new AbortController().signal);
 const present=await read();expect(present.metadataState).toBe('available');expect(present.profile?.version).toBe('0');
 expect(present.financial.history.rows).toHaveLength(1);
 const calls=fetcher.mock.calls.length;
 await expect(loadProfileSnapshot({...endpoint} as ApiEndpoint,WALLET,{period:'7d'},new AbortController().signal)).rejects.toThrow();
 expect(fetcher).toHaveBeenCalledTimes(calls);
 for(const [fault,state] of [['absent','absent'],['forbidden','unavailable'],['malformed','unavailable'],['network','unavailable']] as const){
  f.setProfileStatus(fault==='absent'?404:fault==='forbidden'?403:200);
  f.setProfile(fault==='malformed'?{...f.profile(),private_token:'closed-synthetic-field'}:f.profile());
  vi.stubGlobal('fetch',vi.fn(async(input,init)=>{
   if(fault==='network'&&new URL(String(input)).pathname.startsWith('/v1/profiles/'))throw Error('Synthetic metadata outage');
   return transport(input,init);
  }));
  const snapshot=await read();expect(snapshot.profile).toBeNull();expect(snapshot.metadataState).toBe(state);
  expect(snapshot.financial.history.rows).toHaveLength(1);expect(snapshot.financial.positions.rows).toHaveLength(1);
  expect(snapshot.financial.activity.rows).toHaveLength(0);
  expect(snapshot.financial.activity.page).toMatchObject({view:'activity',availability:'available'});
 }
 const abort=new AbortController();abort.abort();
 await expect(loadProfileSnapshot(endpoint,WALLET,{period:'7d'},abort.signal)).rejects.toThrow();
});
