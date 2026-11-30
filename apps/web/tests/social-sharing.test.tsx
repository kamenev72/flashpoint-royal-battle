import {readShareCardV2} from '@flashpoint/client';
import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {SocialView} from '../src/social/social-view';
import * as sharing from '../src/social/share-card';
import {ShareCard,shareVariant,shareSvg} from '../src/social/share-card';
import {ENDPOINT,WALLET,MARKET_ID,SNAPSHOT,HISTORY_SNAPSHOT,SHARE_SNAPSHOT,deferred,financialRow,socialFixture} from './fixtures/social';
import {readShareCard,type SocialShareCard} from '@flashpoint/client';
import {loadProfileSnapshot,loadPinnedShare} from '../src/api/social-queries';
import * as socialQueries from '../src/api/social-queries';
// DS3.3-DELTA row 7: the profile's completed positions live in their own History tab.
async function openHistory(){fireEvent.mouseDown(await screen.findByRole('tab',{name:'History'}),{button:0,ctrlKey:false});return screen.findByRole('table',{name:'Completed positions'});}

// Vitest disables CSS by default; supply the actual canonical export input.
vi.mock('../src/styles/tokens.css?inline',async()=>{
 const {readFileSync}=await import('node:fs');return {default:readFileSync('src/styles/tokens.css','utf8')};
});
beforeEach(()=>vi.stubGlobal('crypto',webcrypto));
afterEach(()=>{cleanup();vi.unstubAllGlobals();window.history.replaceState({},'','/');});

test('standalone_share_visual_uses_ds3_tokens_and_dark_ink_cta_without_changing_exact_results',async()=>{
 const f=await socialFixture(),card=await readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch});
 const svg=shareSvg(card.metadata,{question:'Will the match end level?',outcome:'Yes'});
 const document=new DOMParser().parseFromString(svg,'image/svg+xml');
 expect(document.querySelector('parsererror')).toBeNull();
 expect(document.querySelector('svg>rect')?.getAttribute('fill')).toBe('var(--ds-canvas)');
 expect(document.querySelector('a text')?.getAttribute('fill')).toBe('var(--ds-ink)');
 expect(document.querySelector('style')?.textContent).toContain('--ds-font-display:');
 expect(document.querySelector('style')?.textContent).toContain('--ds-font-mono:');
 expect(document.documentElement.textContent).toContain('+$1');
 expect(document.documentElement.textContent).toContain('+100%');
 expect(document.documentElement.textContent).toContain('TEST USDC · NOT REAL MONEY');
 expect(document.querySelector('a')?.getAttribute('href')).toBe(card.metadata.referrer_target);
});

test('selected_position_highprofit_ignores_portfolio_and_referral',async()=>{
 const f=await socialFixture();f.setCard(card=>({...card,metadata:{...card.metadata,stats:financialRow({profit:'999999999',roi:{numerator:'999999999',denominator:'1000000'}}),position:{...card.metadata.position!,profit:'999999',roi:{numerator:'999999',denominator:'1000000'}}}}));
 const card=await readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch});
 expect(shareVariant(card.metadata)).toBe('neutral');
 expect(shareVariant({...card.metadata,position:{...card.metadata.position!,profit:'1000000',roi:{numerator:'1000000',denominator:'1000000'}}})).toBe('high-profit');
});
test('missing_proof_unknown_zero_gross_void_stay_neutral',async()=>{
 const f=await socialFixture();const card=await readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch});
 expect(shareVariant({...card.metadata,position:null})).toBe('neutral');
 expect(shareVariant({...card.metadata,coverage:{...card.metadata.coverage,origin_admitted:null}})).toBe('neutral');
 expect(shareVariant({...card.metadata,position:{...card.metadata.position!,gross:'0'}})).toBe('neutral');
 expect(shareVariant({...card.metadata,position:{...card.metadata.position!,status:'void'}})).toBe('neutral');
});
test('local_original_svg_escapes_metadata_and_separates_costs_test_tokens',async()=>{
 const f=await socialFixture();const card=await readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch});
 const metadata={...card.metadata,title:'<script>alert(1)</script>'},svg=shareSvg(metadata,{question:metadata.title});
 expect(svg).toContain('<svg');expect(svg).toContain('Test USDC');expect(svg).toContain('&lt;script&gt;');expect(svg).not.toContain('<script>');
 expect(svg).not.toMatch(/Network|Rent|VOID/);expect(svg).not.toMatch(/rare|rarity|редк/i);
 render(<ShareCard metadata={metadata} link={metadata.referrer_target}/>);const breakdown=screen.getByText('Card breakdown').closest('details')!;expect(breakdown.open).toBe(false);fireEvent.click(screen.getByText('Card breakdown'));
 expect(breakdown.textContent).toContain('Referral');expect(breakdown.textContent).toContain('VOID');expect(breakdown.textContent).toContain('Network');expect(breakdown.textContent).toContain('Rent');expect(breakdown.textContent).toContain(metadata.title);
});
test('open_positions_opt_in_share_safe_and_opaque_html_never_inserted',async()=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} marketCandidates={[{marketId:MARKET_ID}]}/>);
 await openHistory();
 await waitFor(()=>expect(screen.getByRole('button',{name:'Share'}).hasAttribute('disabled')).toBe(false));fireEvent.click(screen.getByRole('button',{name:'Share'}));
 const preview=await screen.findByRole('img',{name:'Result card'});
 expect(preview).toBeTruthy();expect(document.body.textContent).not.toContain('private-server-html');expect(screen.queryByRole('link',{name:'Download SVG'})).toBeNull();
 fireEvent.click(screen.getByLabelText('I want to export this card'));
 expect(screen.getByRole('link',{name:'Download SVG'}).getAttribute('href')).toMatch(/^data:image\/svg\+xml/);
 expect(f.requests.find(r=>r.path.startsWith('/v1/share/'))?.params.has('snapshot_id')).toBe(false);
});
test('consent_snapshot_position_mismatch_refuses_share',async()=>{
 const f=await socialFixture();f.setCard(card=>({...card,metadata:{...card.metadata,profile_version:'9'}}));vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} marketCandidates={[{marketId:MARKET_ID}]}/>);
 await openHistory();await waitFor(()=>expect(screen.getByRole('button',{name:'Share'}).hasAttribute('disabled')).toBe(false));fireEvent.click(screen.getByRole('button',{name:'Share'}));
 await screen.findByText('Could not prepare this card. Refresh your profile and sharing choices.');expect(screen.queryByRole('img')).toBeNull();
});
test('ref_link_cannot_change_pending_buy_and_preserves_api_query',async()=>{
 const f=await socialFixture(),paths:string[]=[];vi.stubGlobal('fetch',f.fetch);window.history.replaceState({},'',`/profiles/${WALLET}?api=${encodeURIComponent(ENDPOINT)}`);
 const original=socialQueries.loadPinnedShare;let completion:ReturnType<typeof loadPinnedShare>|undefined;
 const read=vi.spyOn(socialQueries,'loadPinnedShare').mockImplementation((...args)=>{completion=Reflect.apply(original,socialQueries,args);return completion;});
 try {
  render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} marketCandidates={[{marketId:MARKET_ID}]} navigate={path=>paths.push(path)}/>);
  await openHistory();await waitFor(()=>expect(screen.getByRole('button',{name:'Share'}).hasAttribute('disabled')).toBe(false));fireEvent.click(screen.getByRole('button',{name:'Share'}));
  expect(read).toHaveBeenCalledTimes(1);expect(completion).toBeDefined();
  await act(async()=>{await completion;});
  const link=screen.getByRole('link',{name:'Market and referral link'});fireEvent.click(link);
  await waitFor(()=>expect(paths).toHaveLength(1));const url=new URL(paths[0],window.location.origin);
  expect(url.pathname).toBe('/markets/'+MARKET_ID);expect(url.searchParams.get('referrer')).toBe(WALLET);expect(url.searchParams.get('api')).toBe(ENDPOINT);
 }finally{read.mockRestore();}
});

test('distinct_financial_and_share_ids_pin_the_displayed_financial_result',async()=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);const signal=new AbortController().signal;
 const snapshot=await loadProfileSnapshot(ENDPOINT,WALLET,{period:'7d'},signal);
 expect(snapshot.portfolio.page.snapshot_id).toBe(f.snapshot);expect(snapshot.history.page.snapshot_id).toBe(f.snapshot);
 const card=await loadPinnedShare(ENDPOINT,snapshot,MARKET_ID,{period:'7d'},signal);
 expect(card.metadata.snapshot_id).toBe(SHARE_SNAPSHOT);expect(card.metadata.stats.gross).toEqual((snapshot.portfolio.rows[0] as any).gross_micro);
 expect(card.metadata.position?.gross).toEqual((snapshot.history.rows[0] as any).gross_micro);
 expect(f.requests.filter(r=>r.path.startsWith('/v1/share/')).map(r=>r.params.get('snapshot_id'))).toEqual([null]);
 const pinned=await readShareCardV2(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot,period:'7d',snapshotId:card.metadata.snapshot_id},{signal});
 expect(pinned.metadata).toEqual(card.metadata);
});

test('financial_page_id_is_not_an_existing_share_cache_key',async()=>{
 const f=await socialFixture();
 await expect(readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot,snapshotId:f.snapshot},{fetch:f.fetch})).rejects.toThrow();
 const card=await readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch});
 expect(card.metadata.snapshot_id).toBe(SHARE_SNAPSHOT);
});

const changedCards:readonly [string,(card:SocialShareCard)=>SocialShareCard][]=[
 ['consent',card=>({...card,metadata:{...card.metadata,profile_version:'9'}})],
 ['portfolio amount',card=>({...card,metadata:{...card.metadata,stats:{...card.metadata.stats,gross:'1000001'}}})],
 ['selected position',card=>({...card,metadata:{...card.metadata,position:{...card.metadata.position!,paid:'1'}}})],
 ['missing selected position',card=>({...card,metadata:{...card.metadata,position:null}})],
 ['slot',card=>({...card,metadata:{...card.metadata,as_of:'43',coverage:{...card.metadata.coverage,as_of:'43'}}})],
 ['time',card=>({...card,metadata:{...card.metadata,as_of_unix:(BigInt(card.metadata.as_of_unix)+1n).toString()}})],
 ['coverage provenance',card=>({...card,metadata:{...card.metadata,coverage:{...card.metadata.coverage,census_slot:'41'}}})],
 ['unselected open position',card=>({...card,metadata:{...card.metadata,open_positions:[{market:WALLET,market_id:'f'.repeat(64),status:'open',gross:'1',buy_count:'1',shares_q64:['1','0'],availability:'available',unknown_reasons:[]}]}})],
];
test.each(changedCards)('changed_%s_cannot_be_shared_as_the_displayed_snapshot',async(kind,change)=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);const signal=new AbortController().signal;
 const snapshot=await loadProfileSnapshot(ENDPOINT,WALLET,{period:'7d'},signal);
 const captured=snapshot;
 f.setCard(change);
 await expect(loadPinnedShare(ENDPOINT,captured,MARKET_ID,{period:'7d'},signal)).rejects.toThrow();
});

test('stale_history_or_expired_display_snapshot_cannot_bind_a_fresh_card',async()=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);const signal=new AbortController().signal;
 const snapshot=await loadProfileSnapshot(ENDPOINT,WALLET,{period:'7d'},signal);
 const staleHistory={...snapshot,financial:{...snapshot.financial,history:{...snapshot.history,page:{...snapshot.history.page,as_of:'41'}}}};
 await expect(loadPinnedShare(ENDPOINT,staleHistory,MARKET_ID,{period:'7d'},signal)).rejects.toThrow();
 const expired={...snapshot,financial:{...snapshot.financial,summary:{...snapshot.portfolio,page:{...snapshot.portfolio.page,expires_at:String(f.now-1)}}}};
 await expect(loadPinnedShare(ENDPOINT,expired,MARKET_ID,{period:'7d'},signal)).rejects.toThrow();
});

test('match_period_and_selected_source_remain_bound_with_distinct_ids',async()=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);const signal=new AbortController().signal;
 const period={period:'match',sourceId:'7',fixtureId:'88'} as const;
 const snapshot=await loadProfileSnapshot(ENDPOINT,WALLET,period,signal);
 expect((await loadPinnedShare(ENDPOINT,snapshot,MARKET_ID,period,signal)).metadata.period).toBe('match:7:88');
 await expect(loadPinnedShare(ENDPOINT,snapshot,MARKET_ID,{period:'7d'},signal)).rejects.toThrow();
});

test('late_share_response_after_context_abort_cannot_restore_the_card',async()=>{
 const f=await socialFixture(),pending=deferred<void>(),started=deferred<void>();
 const fetchPort:typeof fetch=async(input,init)=>{const response=await f.fetch(input,init);
  if(new URL(String(input)).pathname.startsWith('/v1/share/')){started.resolve();await pending.promise;}return response;};
 vi.stubGlobal('fetch',fetchPort);const abort=new AbortController();
 const snapshot=await loadProfileSnapshot(ENDPOINT,WALLET,{period:'7d'},abort.signal);
 const result=loadPinnedShare(ENDPOINT,snapshot,MARKET_ID,{period:'7d'},abort.signal);
 const refusal=expect(result).rejects.toThrow();await started.promise;abort.abort();pending.resolve();await refusal;
});

test('anonymous_bigint_loss_and_labelled_periods_keep_max_u64_match_context',async()=>{
 const fixtureId='18446744073709551615',f=await socialFixture({fixtureId});const exact='9007199254740993';const loss=financialRow({gross:exact,profit:'-'+exact,roi:{numerator:'-'+exact,denominator:exact},winnings:'0',cashback:'0',entitlement:'0',paid:'0',claimable:'0'});f.setPortfolio(loss);f.setHistory([{...loss,kind:'history',market:f.market,source_id:'7',fixture_id:fixtureId,status:'resolved',terminal_time:String(f.now),referral:null}]);f.setRanking([{...loss,kind:'leaderboard',referral:null}]);vi.stubGlobal('fetch',f.fetch);
 const view=render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth} marketCandidates={[{marketId:MARKET_ID}]} currentMatch={{sourceId:'7',fixtureId}}/>);expect(await screen.findByRole('table',{name:'Public positions · lifetime basis'})).toBeTruthy();expect(f.auth.state().status).toBe('anonymous');expect(localStorage.length).toBe(0);expect(sessionStorage.length).toBe(0);await openHistory();
 const summary=screen.getByRole('group',{name:'Completed RESOLVED accounting'});expect(summary.textContent).toContain('−$9,007,199,254.740993');expect(within(summary).getByTitle('-9007199254740993/9007199254740993').textContent).toBe('−100%');
 const history=screen.getByRole('table',{name:'Completed positions'});fireEvent.click(within(history).getByText('Position details'));expect(within(history).getByText('-9007199254.740993 USDC')).toBeTruthy();expect(within(history).getByTitle('-9007199254740993/9007199254740993').textContent).toBe('−100%');
 for(const [label,period] of [['All time','all-time'],['This match','match'],['7 days','7d']] as const){
  fireEvent.click(screen.getByRole('button',{name:label==='7 days'?'1W · Last 7 days':label}));await waitFor(()=>expect(f.requests.filter(row=>row.path==='/v2/wallet-analytics/'+WALLET&&row.params.get('view')==='summary').at(-1)?.params.get('period')).toBe(period));await waitFor(()=>{expect(screen.queryByText('Loading SocialFi…')).toBeNull();expect(screen.getByRole('table',{name:'Completed positions'})).toBeTruthy();});
  expect(screen.getByRole('button',{name:label==='7 days'?'1W · Last 7 days':label}).getAttribute('aria-pressed')).toBe('true');expect(screen.getByRole('group',{name:'Completed RESOLVED accounting'}).textContent).toContain('−$9,007,199,254.740993');expect(screen.getByRole('table',{name:'Completed positions'}).textContent).toContain('-100%');
  const snapshot=await loadProfileSnapshot(ENDPOINT,WALLET,period==='match'?{period,sourceId:'7',fixtureId}:{period},new AbortController().signal);
  expect(snapshot.portfolio.rows[0]).toMatchObject({gross_micro:exact,profit_micro:'-'+exact,roi:{numerator:'-'+exact,denominator:exact}});expect(snapshot.history.rows[0]).toMatchObject({gross_micro:exact,profit_micro:'-'+exact,status:'resolved'});expect(snapshot.profile?.schema_version).toBe(2);expect('open_positions' in snapshot.profile!).toBe(false);expect(snapshot.openPositions).toHaveLength(1);
  if(period==='match'){const params=f.requests.filter(row=>row.path==='/v2/wallet-analytics/'+WALLET&&row.params.get('view')==='summary').at(-1)!.params;expect(params.get('source_id')).toBe('7');expect(params.get('fixture_id')).toBe(fixtureId);}
 }
 view.rerender(<SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}} auth={f.auth} currentMatch={{sourceId:'7',fixtureId}}/>);await waitFor(()=>{expect(screen.queryByText('Loading SocialFi…')).toBeNull();const current=screen.getByRole('table',{name:'Wallet leaderboard'});expect(current.textContent).toContain('−100%');expect(within(current).getByTitle('-100% (-9007199254740993/9007199254740993)')).toBeTruthy();});const ranking=screen.getByRole('table',{name:'Wallet leaderboard'});expect(within(ranking).getByRole('link',{name:'…111111'})).toBeTruthy();expect(within(ranking).getByTitle('-100% (-9007199254740993/9007199254740993)')).toBeTruthy();
 for(const [label,period] of [['All time','all-time'],['This match','match'],['7 days','7d']] as const){fireEvent.click(screen.getByRole('tab',{name:label}));await waitFor(()=>expect(f.requests.filter(row=>row.path==='/v1/leaderboard').at(-1)?.params.get('period')).toBe(period));expect(screen.getByRole('tab',{name:label}).getAttribute('aria-selected')).toBe('true');if(period==='match'){const params=f.requests.filter(row=>row.path==='/v1/leaderboard').at(-1)!.params;expect(params.get('source_id')).toBe('7');expect(params.get('fixture_id')).toBe(fixtureId);}
  for(const [metricLabel,metric] of [['ROI','roi'],['Profit','profit']] as const){fireEvent.click(screen.getByRole('button',{name:/^Rank by · /}));fireEvent.click(screen.getByRole('radio',{name:new RegExp('^'+metricLabel)}));await waitFor(()=>expect(f.requests.filter(row=>row.path==='/v1/leaderboard').at(-1)?.params.get('metric')).toBe(metric));fireEvent.click(screen.getByRole('button',{name:'Rank by · '+metricLabel}));expect(screen.getByRole('radio',{name:new RegExp('^'+metricLabel)}).getAttribute('aria-checked')).toBe('true');fireEvent.keyDown(screen.getByRole('radio',{name:new RegExp('^'+metricLabel)}),{key:'Escape'});await waitFor(()=>{expect(screen.queryByText('Loading SocialFi…')).toBeNull();const rows=screen.getByRole('table',{name:'Wallet leaderboard'});expect(rows.textContent).toContain('−100%');expect(within(rows).getByTitle('-100% (-9007199254740993/9007199254740993)')).toBeTruthy();});}
 }
 expect(f.requests.every(row=>row.authorization===null)).toBe(true);expect(f.auth.state().status).toBe('anonymous');
});


test('share_optional_metadata_absence_is_null_not_version_zero',async()=>{
 const f=await socialFixture();f.setProfileStatus(404);vi.stubGlobal('fetch',f.fetch);const signal=new AbortController().signal;
 const snapshot=await loadProfileSnapshot(ENDPOINT,WALLET,{period:'7d'},signal);
 const card=await loadPinnedShare(ENDPOINT,snapshot,MARKET_ID,{period:'7d'},signal);
 expect((card.metadata as any).schema_version).toBe(2);expect((card.metadata as any).profile_version).toBeNull();
 expect(card.metadata.position?.gross).toEqual((snapshot.history.rows[0] as any).gross_micro);
});


test('canonical_market_share_is_closed_private_query_free_and_cancel_safe',async()=>{
 const ports=sharing as unknown as {canonicalMarketLink:(id:string,outcome:number,origin:string,declaredOutcomeIds?:readonly string[])=>string;shareMarketLink:(id:string,outcome:number,origin:string,ports:{share?:(data:{url:string})=>Promise<void>;clipboard?:{writeText:(value:string)=>Promise<void>}})=>Promise<string>};
 expect(typeof ports.canonicalMarketLink).toBe('function');expect(typeof ports.shareMarketLink).toBe('function');
 const link=ports.canonicalMarketLink(MARKET_ID,2,'http://127.0.0.1:4173');expect(link).toBe(`http://127.0.0.1:4173/markets/${MARKET_ID}?o=2`);
 expect(ports.canonicalMarketLink(MARKET_ID,7,'http://127.0.0.1:4173')).toContain('?o=7');expect(()=>ports.canonicalMarketLink(MARKET_ID,2,'http://127.0.0.1:4173',['0','1'])).toThrow();
 for(const [id,outcome,origin] of [[MARKET_ID.toUpperCase(),0,'http://127.0.0.1:4173'],[MARKET_ID,8,'http://127.0.0.1:4173'],[MARKET_ID,0,'https://evil.test/path?referrer=private']] as const)expect(()=>ports.canonicalMarketLink(id,outcome,origin)).toThrow();
 const calls:string[]=[],clipboard={writeText:async(value:string)=>{calls.push(value);}};
 expect(await ports.shareMarketLink(MARKET_ID,2,'http://127.0.0.1:4173',{share:async()=>{throw new DOMException('Cancelled','AbortError');},clipboard})).toBe('cancelled');expect(calls).toEqual([]);
 expect(await ports.shareMarketLink(MARKET_ID,2,'http://127.0.0.1:4173',{clipboard})).toBe('copied');expect(calls).toEqual([link]);
 expect(await ports.shareMarketLink(MARKET_ID,2,'http://127.0.0.1:4173',{clipboard:{writeText:async()=>{throw Error('Denied');}}})).toBe('unavailable');
});
