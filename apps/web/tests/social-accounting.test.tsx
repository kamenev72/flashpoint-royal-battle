import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {accounting,formatMoney,formatRoi} from '../src/social/accounting';
import {SocialView} from '../src/social/social-view';
import {loadProfileSnapshot} from '../src/api/social-queries';
import {ENDPOINT,WALLET,OTHER,MARKET_ID,financialRow,unknownRow,socialFixture} from './fixtures/social';
// DS3.3-DELTA row 7: the profile's completed positions live in their own History tab.
async function openHistory(){fireEvent.mouseDown(await screen.findByRole('tab',{name:'History'}),{button:0,ctrlKey:false});return screen.findByRole('table',{name:'Completed positions'});}

beforeEach(()=>vi.stubGlobal('crypto',webcrypto));
afterEach(()=>{cleanup();vi.unstubAllGlobals();});

test('finalized_profit_not_paid_cashflow',()=>{
 const value=accounting(financialRow(),true);
 expect(value.profit).toBe('1.000000 USDC');expect(value.paid).toBe('0.000000 USDC');expect(value.claimable).toBe('2.000000 USDC');
 expect(value.roi).toBe('100% (1000000/1000000)');
});
test('referral_void_excluded_from_trader_roi',()=>{
 const value=accounting(financialRow(),true);
 expect(value.roi).toBe('100% (1000000/1000000)');expect(value.voidVolume).toBe('3.000000 USDC');expect(value.referralClaimable).toBe('7.000000 USDC');
 expect(accounting(financialRow({status:'void',profit:'0',roi:null}),true).roi).toBe('Unavailable');
});
test('unknown_denominator_unavailable',()=>{
 expect(accounting(unknownRow(financialRow()),false).profit).toBe('Unavailable');
 expect(formatRoi({numerator:'5',denominator:'0'})).toBe('Unavailable');
 expect(accounting(financialRow(),false).roi).toBe('Unavailable');
});
test('signed_bigint_precision_and_exact_nonterminating_ratio',()=>{
 expect(formatMoney('-340282366920938463463374607431768211455')).toBe('-340282366920938463463374607431768.211455 USDC');
 expect(formatRoi({numerator:'-1',denominator:'3'})).toBe('-100/3% (-1/3)');
 expect(formatMoney(null)).toBe('Unavailable');
});
test('public_history_no_login_and_every_page_consumed',async()=>{
 const f=await socialFixture();f.paginatedHistory();vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} marketCandidates={[{marketId:MARKET_ID}]} currentMatch={{sourceId:'7',fixtureId:'88'}}/>);
 const table=await openHistory();
 expect(within(table).getAllByRole('row')).toHaveLength(3);
 fireEvent.click(within(table).getAllByText('Position details')[1]);expect(within(table).getByText('-0.500000 USDC')).toBeTruthy();
 expect(f.requests.filter(r=>r.path==='/v2/wallet-analytics/'+WALLET&&r.params.get('view')==='history')).toHaveLength(1);
 expect(f.requests.every(r=>r.path!=='/v1/history')).toBe(true);
 expect(f.requests.every(r=>r.authorization===null)).toBe(true);
});
test('public_profile_missing_does_not_hide_completed_history',async()=>{
 const f=await socialFixture();f.setProfileStatus(404);vi.stubGlobal('fetch',f.fetch);
 const snapshot=await loadProfileSnapshot(ENDPOINT,WALLET,{period:'7d'},new AbortController().signal);
 expect(snapshot.profile).toBeNull();expect(snapshot.history.rows).toHaveLength(1);expect(snapshot.portfolio.rows).toHaveLength(1);
});
test('periods_7d_alltime_match_query_and_profit_roi_ranking',async()=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);
 const view=render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} marketCandidates={[{marketId:MARKET_ID}]} currentMatch={{sourceId:'7',fixtureId:'88'}}/>);
 await openHistory();
 fireEvent.click(screen.getByRole('button',{name:'All time'}));
 await waitFor(()=>expect(f.requests.some(r=>r.path==='/v2/wallet-analytics/'+WALLET&&r.params.get('view')==='summary'&&r.params.get('period')==='all-time')).toBe(true));
 fireEvent.click(screen.getByRole('button',{name:'This match'}));
 await waitFor(()=>expect(f.requests.some(r=>r.path==='/v2/wallet-analytics/'+WALLET&&r.params.get('view')==='history'&&r.params.get('period')==='match'&&r.params.get('fixture_id')==='88')).toBe(true));
 view.rerender(<SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}} currentMatch={{sourceId:'7',fixtureId:'88'}}/>);
 const ranking=await screen.findByRole('table',{name:'Wallet leaderboard'});
 expect(within(ranking).getByRole('link',{name:'…111112'}).getAttribute('href')).toBe('/profiles/'+OTHER);
 fireEvent.click(screen.getByRole('button',{name:'Rank by · Profit'}));fireEvent.click(screen.getByRole('radio',{name:/^ROI/}));
 await waitFor(()=>expect(f.requests.some(r=>r.path==='/v1/leaderboard'&&r.params.get('metric')==='roi')).toBe(true));
});
test('multiwallet_x_no_money_merge',async()=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}} currentMatch={{sourceId:'7',fixtureId:'88'}}/>);
 const table=await screen.findByRole('table',{name:'Wallet leaderboard'});
 const rows=within(table).getAllByRole('row');expect(rows).toHaveLength(3);
 expect(rows[1].textContent).toContain('+$1.00');expect(rows[2].textContent).toContain('−$0.000001');
 expect(screen.getByText(/Different wallets/)).toBeTruthy();
});
test('unknown_coverage_cannot_assign_rank',async()=>{
 const f=await socialFixture();f.setCoverage(false);vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}} currentMatch={{sourceId:'7',fixtureId:'88'}}/>);
 const table=await screen.findByRole('table',{name:'Wallet leaderboard'});
 expect(within(table).getAllByRole('row')).toHaveLength(1);
 expect(screen.getByText('History is incomplete. Rankings are not ready yet.')).toBeTruthy();
});

// The registered file runs the ingress unit's actual assertions in the default suite.
import '../src/social/snapshot-ingress.test';


test.each([403,503])('metadata_%s_is_unavailable_not_absent_and_chain_history_survives',async status=>{
 const f=await socialFixture();f.setProfileStatus(status);vi.stubGlobal('fetch',f.fetch);
 const snapshot=await loadProfileSnapshot(ENDPOINT,WALLET,{period:'7d'},new AbortController().signal);
 expect(snapshot.profile).toBeNull();expect((snapshot as any).metadataState).toBe('unavailable');
 expect(snapshot.history.rows).toHaveLength(1);expect(snapshot.portfolio.rows).toHaveLength(1);
});
test('metadata_404_is_explicit_absence_without_hiding_chain_facts',async()=>{
 const f=await socialFixture();f.setProfileStatus(404);vi.stubGlobal('fetch',f.fetch);
 const snapshot=await loadProfileSnapshot(ENDPOINT,WALLET,{period:'7d'},new AbortController().signal);
 expect((snapshot as any).metadataState).toBe('absent');expect(snapshot.history.rows).toHaveLength(1);
});
