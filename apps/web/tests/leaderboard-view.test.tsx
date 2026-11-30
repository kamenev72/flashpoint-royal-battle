import {createHash,webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {getAddressDecoder} from '@solana/kit';
import type {AnalyticsRow,FinancialPage,FinancialRow,MarketAnalyticsSnapshot} from '@flashpoint/client';
import {Leaderboard,qualifyingMultiples,MULTIPLE_MIN_ENTRY_MICRO,type LeaderboardProps} from '../src/social/leaderboard-view';
import {SocialView} from '../src/social/social-view';
import type {MarketAnalyticsCollection} from '../src/api/market-queries';
import {ENDPOINT,WALLET,OTHER,financialRow,socialFixture} from './fixtures/social';
beforeEach(()=>vi.stubGlobal('crypto',webcrypto));
afterEach(()=>{cleanup();vi.unstubAllGlobals();});

const wallet=(fill:number)=>getAddressDecoder().decode(new Uint8Array(32).fill(fill));
function ranked(profit:string,gross:string,who:string,delta:Partial<FinancialRow>={}):FinancialRow {
 const entitlement=String(BigInt(gross)+BigInt(profit));
 return financialRow({kind:'leaderboard',wallet:who,profit,gross,roi:{numerator:profit,denominator:gross},entitlement,winnings:entitlement,cashback:'0',claimable:entitlement,referral:null,...delta});
}
function collection(rows:FinancialRow[],complete=true):LeaderboardProps['ranking'] {
 const page={version:'1',snapshot_id:'b'.repeat(64),period:'7d',metric:'profit',as_of:'42',as_of_unix:'1',commitment:'finalized',availability:complete?'available':'unavailable',
  coverage:{source:'committed_snapshot',complete,origin_admitted:complete,as_of:'42',census_slot:'42',intervals:[{from:'0',to:'42'}],unknown_reasons:complete?[]:['history_gap']},
  units:{amount:'usdc_atomic',roi:'ratio',terminal_time:'unix_seconds_utc'},rows,total_rows:String(rows.length),excluded_wallets:'0',next_cursor:null,expires_at:'999'} as FinancialPage;
 return {page,rows};
}
const five=[ranked('405780000','250780000',wallet(1)),ranked('354750000','76600000',wallet(2)),ranked('343090000','292550000',wallet(3)),ranked('170900000','429310000',WALLET,{resolved_count:'8',void_refunded_volume:'5000000'}),ranked('-87600000','207630000',wallet(5))];
function board(props:Partial<LeaderboardProps>={}) {
 const base:LeaderboardProps={ranking:collection(five),loading:false,error:false,period:'7d',onPeriodChange:()=>{},matchAvailable:true,metric:'profit',onMetricChange:()=>{},onRefresh:()=>{},viewer:null,link:path=>path};
 return render(<Leaderboard {...base} {...props}/>);
}
function result(who:string,gross:string,entitlement:string,delta:Record<string,unknown>={}):AnalyticsRow {
 return {kind:'result',wallet:who,market:wallet(60),market_id:'c'.repeat(64),terms_hash:'a'.repeat(64),source_id:'7',fixture_id:'88',status:'resolved',availability:'available',unknown_reasons:[],
  gross_micro:gross,buy_count:'1',outcomes:[],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,terminal_time:'1',
  winnings_micro:entitlement,cashback_micro:'0',entitlement_micro:entitlement,profit_micro:String(BigInt(entitlement)-BigInt(gross)),roi:{numerator:String(BigInt(entitlement)-BigInt(gross)),denominator:gross},
  result_multiple:{numerator:entitlement,denominator:gross},refund_micro:'0',paid_micro:'0',claimable_micro:entitlement,indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],...delta} as AnalyticsRow;
}
function multiples(rows:AnalyticsRow[],complete=true):MarketAnalyticsCollection {
 return {page:{schema_version:1,view:'results',period:'all-time',metric:'multiple',availability:complete?'available':'unavailable',coverage:{source:'committed_snapshot',complete,origin_admitted:complete,as_of:'42',census_slot:'42',intervals:[],unknown_reasons:[]},rows,total_rows:String(rows.length),next_cursor:null} as unknown as MarketAnalyticsSnapshot,rows};
}

test('rank_by_offers_only_api_metrics_and_requests_roi_from_the_existing_owner',async()=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}} currentMatch={{sourceId:'7',fixtureId:'88'}}/>);
 await screen.findByRole('table',{name:'Wallet leaderboard'});
 expect(f.requests.filter(r=>r.path==='/v1/leaderboard').at(-1)?.params.get('metric')).toBe('profit');
 const trigger=screen.getByRole('button',{name:'Rank by · Profit'});expect(trigger.getAttribute('aria-expanded')).toBe('false');
 fireEvent.click(trigger);expect(trigger.getAttribute('aria-expanded')).toBe('true');
 const panel=screen.getByRole('group',{name:'Rank by'});
 expect(within(panel).getAllByRole('radio').map(node=>node.textContent?.replace('✓',''))).toEqual(['ProfitPayout minus entry','ROIProfit ÷ entry']);
 expect(within(panel).queryByText(/Volume/)).toBeNull();
 expect(within(panel).getByRole('radio',{name:/^Profit/}).getAttribute('aria-checked')).toBe('true');
 expect(within(panel).getByRole('radiogroup',{name:'Ranking metric'}).getAttribute('aria-orientation')).toBe('vertical');
 fireEvent.keyDown(within(panel).getByRole('radio',{name:/^Profit/}),{key:'Escape'});expect(screen.queryByRole('group',{name:'Rank by'})).toBeNull();
 fireEvent.click(trigger);fireEvent.click(screen.getByRole('radio',{name:/^ROI/}));
 await waitFor(()=>expect(f.requests.filter(r=>r.path==='/v1/leaderboard').at(-1)?.params.get('metric')).toBe('roi'));
 expect(screen.getByRole('button',{name:'Rank by · ROI'})).toBeTruthy();expect(screen.queryByRole('group',{name:'Rank by'})).toBeNull();
 const table=await screen.findByRole('table',{name:'Wallet leaderboard'});
 expect(within(table).getByRole('columnheader',{name:'ROI'}).getAttribute('aria-sort')).toBe('descending');
 expect(within(table).getByRole('columnheader',{name:'Profit'}).getAttribute('aria-sort')).toBeNull();
});

test('period_tabs_are_the_api_periods_and_match_needs_a_current_match',async()=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);
 const view=render(<SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}}/>);
 await screen.findByRole('table',{name:'Wallet leaderboard'});
 const tabs=within(screen.getByRole('tablist',{name:'Period'})).getAllByRole('tab');
 expect(tabs.map(tab=>tab.textContent)).toEqual(['7 days','All time','This match']);
 expect(tabs[0]!.getAttribute('aria-selected')).toBe('true');expect((tabs[2] as HTMLButtonElement).disabled).toBe(true);
 fireEvent.keyDown(tabs[0]!,{key:'ArrowRight'});
 await waitFor(()=>expect(f.requests.filter(r=>r.path==='/v1/leaderboard').at(-1)?.params.get('period')).toBe('all-time'));
 view.rerender(<SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}} currentMatch={{sourceId:'7',fixtureId:'88'}}/>);
 await screen.findByRole('table',{name:'Wallet leaderboard'});
 fireEvent.click(screen.getByRole('tab',{name:'This match'}));
 await waitFor(()=>{const params=f.requests.filter(r=>r.path==='/v1/leaderboard').at(-1)!.params;expect(params.get('period')).toBe('match');expect(params.get('fixture_id')).toBe('88');});
});

test('search_filters_loaded_rows_locally_and_keeps_true_rank',async()=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}}/>);
 const table=await screen.findByRole('table',{name:'Wallet leaderboard'});const before=f.requests.length;
 fireEvent.change(screen.getByRole('searchbox',{name:'Search traders by wallet'}),{target:{value:'So11'}});
 const rows=within(table).getAllByRole('row');expect(rows).toHaveLength(2);
 expect(rows[1]!.textContent).toContain('…111112');expect(within(rows[1]!).getAllByRole('cell')[0]!.textContent).toBe('2');
 fireEvent.change(screen.getByRole('searchbox',{name:'Search traders by wallet'}),{target:{value:'zzz'}});
 expect(within(table).getAllByRole('row')).toHaveLength(1);expect(screen.getByText('No trader matches “zzz”')).toBeTruthy();
 expect(f.requests.length).toBe(before);
});

test('trader_cell_is_suffix_label_with_profile_link_and_copies_full_address',async()=>{
 const writeText=vi.fn(async()=>{});Object.defineProperty(navigator,'clipboard',{value:{writeText},configurable:true});
 board();const table=screen.getByRole('table',{name:'Wallet leaderboard'});
 const link=within(table).getByRole('link',{name:'…'+wallet(2).slice(-6)});expect(link.getAttribute('href')).toBe('/profiles/'+wallet(2));
 fireEvent.click(within(table).getByRole('button',{name:'Copy full address '+wallet(2)}));
 await waitFor(()=>expect(writeText).toHaveBeenCalledWith(wallet(2)));
});

test('expanded_row_shows_only_api_fields_and_never_invents_win_counts_or_multiples',()=>{
 board();const table=screen.getByRole('table',{name:'Wallet leaderboard'});
 expect(within(table).getAllByRole('row')).toHaveLength(6);
 const toggle=within(table).getByRole('button',{name:'Details for …'+WALLET.slice(-6)});expect(toggle.getAttribute('aria-expanded')).toBe('false');
 fireEvent.click(toggle);expect(toggle.getAttribute('aria-expanded')).toBe('true');
 const detail=document.getElementById(toggle.getAttribute('aria-controls')!)!;
 expect(detail.textContent).toContain('Entry → payout$429.31 → $600.21');expect(detail.textContent).toContain('VOID refunds · excluded from ROI$5.00');
 expect(within(detail).getByRole('link',{name:'Open profile …'+WALLET.slice(-6)}).getAttribute('href')).toBe('/profiles/'+WALLET);
 expect(detail.textContent).not.toMatch(/Won|lost|Biggest win|Best multiple/);
 fireEvent.click(toggle);expect(toggle.getAttribute('aria-expanded')).toBe('false');expect(within(table).getAllByRole('row')).toHaveLength(6);
});

// FP-039 MODEL rows (follow/modelView): no detail row; avatar and nickname both open the profile.
test('model_rows_do_not_expand_and_both_avatar_and_nickname_open_the_profile',()=>{
 const navigate=vi.fn();board({navigate,follow:true});const table=screen.getByRole('table',{name:'Wallet leaderboard'});
 const row=within(table).getByRole('link',{name:'…'+WALLET.slice(-6)}).closest('tr')!;
 expect(within(table).queryAllByRole('button',{name:/Details for/})).toHaveLength(0);
 fireEvent.click(row);expect(within(table).getAllByRole('row')).toHaveLength(6);
 expect(navigate).not.toHaveBeenCalled();expect(screen.queryByText('VOID refunds')).toBeNull();
 const name=within(row).getByRole('link',{name:'…'+WALLET.slice(-6)}),avatar=within(row).getByRole('link',{name:'Open profile …'+WALLET.slice(-6)});
 for(const link of [name,avatar]){
  expect(link.getAttribute('href')).toBe('/profiles/'+WALLET);fireEvent.click(link);
  expect(navigate).toHaveBeenLastCalledWith('/profiles/'+WALLET);
 }
 expect(navigate).toHaveBeenCalledTimes(2);
});

test('model_profile_links_preserve_modified_clicks_and_native_keyboard_focus',()=>{
 const navigate=vi.fn();board({navigate,follow:true});const table=screen.getByRole('table',{name:'Wallet leaderboard'});
 const row=within(table).getByRole('link',{name:'…'+WALLET.slice(-6)}).closest('tr')!;
 // Stop jsdom's unsupported document navigation after observing the component's own default handling.
 const native:EventListener=event=>{expect(event.defaultPrevented).toBe(false);event.preventDefault();};
 document.addEventListener('click',native);
 for(const link of within(row).getAllByRole('link')){
  for(const modifier of ['ctrlKey','metaKey','shiftKey','altKey'])fireEvent.click(link,{[modifier]:true});
  fireEvent.click(link,{button:1});link.focus();expect(document.activeElement).toBe(link);
  expect(link.hasAttribute('tabindex')).toBe(false);
 }
 document.removeEventListener('click',native);
 expect(navigate).not.toHaveBeenCalled();
});

test('podium_is_top_three_by_the_ranking_and_only_with_three_rows',()=>{
 board();const podium=screen.getByRole('region',{name:'Top three'});
 const cards=within(podium).getAllByRole('link');expect(cards.map(card=>card.textContent?.slice(0,2))).toEqual(['#2','#1','#3']);
 expect(cards[1]!.textContent).toContain('+$405.78');expect(cards[1]!.textContent).toContain('ROI +161.8%');
 cleanup();board({ranking:collection(five.slice(0,2))});expect(screen.queryByRole('region',{name:'Top three'})).toBeNull();
});

test('pinned_you_row_only_for_the_authenticated_ranked_wallet',()=>{
 board({viewer:WALLET});let you=screen.getByRole('group',{name:'Your position in this ranking'});
 expect(you.textContent).toContain('#4');expect(you.textContent).toContain('+$170.90');expect(you.textContent).toContain('of 5');
 expect(within(you).queryAllByRole('link')).toHaveLength(0);
 // MODEL only: the pinned row's avatar and nickname open the profile.
 cleanup();const navigate=vi.fn();board({viewer:WALLET,navigate,follow:true});you=screen.getByRole('group',{name:'Your position in this ranking'});
 const links=within(you).getAllByRole('link');expect(links).toHaveLength(2);
 for(const link of links){expect(link.getAttribute('href')).toBe('/profiles/'+WALLET);fireEvent.click(link);}
 expect(navigate).toHaveBeenCalledTimes(2);
 cleanup();board({viewer:null});expect(screen.queryByRole('group',{name:'Your position in this ranking'})).toBeNull();
 cleanup();board({viewer:OTHER});expect(screen.queryByRole('group',{name:'Your position in this ranking'})).toBeNull();
});

test('incomplete_coverage_assigns_no_rank_podium_or_you_row',()=>{
 board({ranking:collection(five,false),viewer:WALLET});
 expect(within(screen.getByRole('table',{name:'Wallet leaderboard'})).getAllByRole('row')).toHaveLength(1);
 expect(screen.getByText('History is incomplete. Rankings are not ready yet.')).toBeTruthy();
 expect(screen.queryByRole('region',{name:'Top three'})).toBeNull();expect(screen.queryByRole('group',{name:'Your position in this ranking'})).toBeNull();
});

test('biggest_multiples_threshold_applies_only_there_and_unavailable_is_never_zero',()=>{
 const below=String(MULTIPLE_MIN_ENTRY_MICRO-1n),at=String(MULTIPLE_MIN_ENTRY_MICRO);
 const rows=[result(wallet(1),'12000000','280800000'),result(wallet(2),below,'900000000'),result(wallet(3),at,'98000000'),
  result(wallet(4),'50000000','50000000',{status:'void',result_multiple:null,roi:null}),result(wallet(5),'40000000','0',{result_multiple:null}),
  result(wallet(6),'25000000','352500000'),{...result(wallet(7),'30000000','0'),kind:'position'} as AnalyticsRow];
 expect(qualifyingMultiples(multiples(rows))!.map(row=>row.wallet)).toEqual([wallet(1),wallet(6),wallet(3)]);
 expect(qualifyingMultiples(multiples(rows,false))).toBeNull();expect(qualifyingMultiples(null)).toBeNull();
 board({multiples:multiples(rows)});const side=screen.getByRole('complementary',{name:'Biggest multiples'});
 expect(side.textContent).toContain('Payout ÷ entry · min. $10');
 const items=within(side).getAllByRole('listitem');expect(items).toHaveLength(3);
 expect(items[0]!.textContent).toContain('×23.4');expect(within(items[0]!).getByTitle('23.4× (280800000/12000000)')).toBeTruthy();
 expect(items[2]!.textContent).toContain('$10.00 → $98.00');expect(side.textContent).not.toMatch(/\b0(\.0)?×/);
 // The Profit ranking keeps every wallet, including the one whose only win is below the multiple threshold.
 expect(within(screen.getByRole('table',{name:'Wallet leaderboard'})).getAllByRole('row')).toHaveLength(6);
 cleanup();board({multiples:undefined});
 expect(within(screen.getByRole('complementary',{name:'Biggest multiples'})).getByText(/^Unavailable/)).toBeTruthy();
 expect(within(screen.getByRole('complementary',{name:'Biggest multiples'})).queryAllByRole('listitem')).toHaveLength(0);
});

test('money_is_exact_two_decimal_with_true_minus_and_side_period_is_labelled',()=>{
 board({multiples:multiples([result(wallet(1),'12000000','280800000')])});
 const table=screen.getByRole('table',{name:'Wallet leaderboard'}),rows=within(table).getAllByRole('row');
 expect(rows[1]!.textContent).toContain('+$405.78');expect(rows[2]!.textContent).toContain('$76.60');expect(rows[5]!.textContent).toContain('−$87.60');
 expect(table.textContent).not.toContain('-$');
 const side=screen.getByRole('complementary',{name:'Biggest multiples'});
 expect(within(side).getByLabelText('Period: All time').textContent).toBe('All time');expect(side.textContent).toContain('All time · not filtered by the period above');
 cleanup();board({period:'all-time',multiples:multiples([result(wallet(1),'12000000','280800000')])});
 expect(screen.getByRole('complementary',{name:'Biggest multiples'}).textContent).not.toContain('not filtered');
});

test('side_column_precedes_footnote_refresh_in_tab_order',()=>{
 board();const side=screen.getByRole('complementary',{name:'Biggest multiples'}),refresh=screen.getByRole('button',{name:'Refresh'});
 expect(side.compareDocumentPosition(refresh)&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

test('profile_route_renders_rail_only_from_a_complete_profit_leaderboard_read',async()=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}}/>);
 const rail=await screen.findByRole('complementary',{name:'Leaderboard'});expect(rail.textContent).toContain('…111112');
 const reads=f.requests.filter(r=>r.path==='/v1/leaderboard');expect(reads.length).toBeGreaterThan(0);
 expect(reads.every(r=>r.params.get('metric')==='profit'&&r.params.get('period')==='7d'&&r.authorization===null)).toBe(true);
 cleanup();vi.unstubAllGlobals();vi.stubGlobal('crypto',webcrypto);
 const g=await socialFixture();g.setCoverage(false);vi.stubGlobal('fetch',g.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}}/>);
 await waitFor(()=>expect(g.requests.some(r=>r.path==='/v1/leaderboard')).toBe(true));
 await waitFor(()=>expect(screen.queryByText('Loading SocialFi…')).toBeNull());await new Promise(resolve=>setTimeout(resolve,50));
 expect(screen.queryByRole('complementary',{name:'Leaderboard'})).toBeNull();
});

test('tiny_nonzero_roi_is_signed_below_a_tenth_not_zero_in_column_podium_and_you_row',()=>{
 const gain=ranked('1','2000000',wallet(1)),loss=ranked('-1','2000000',WALLET),zero=ranked('0','2000000',wallet(3));
 board({ranking:collection([gain,zero,loss]),viewer:WALLET});
 const table=screen.getByRole('table',{name:'Wallet leaderboard'}),rows=within(table).getAllByRole('row');
 expect(within(rows[1]!).getByTitle(/\(1\/2000000\)$/).textContent).toBe('ROI +<0.1%');expect(within(rows[3]!).getByTitle(/\(-1\/2000000\)$/).textContent).toBe('ROI −<0.1%');
 expect(within(rows[2]!).getByTitle(/\(0\/2000000\)$/).textContent).toBe('ROI 0%');expect(table.textContent).not.toMatch(/[+−]0%/);
 const podium=screen.getByRole('region',{name:'Top three'});expect(podium.textContent).toContain('ROI +<0.1%');expect(podium.textContent).toContain('ROI −<0.1%');
 cleanup();board({ranking:collection([gain,zero,loss]),viewer:WALLET,metric:'roi'});
 expect(screen.getByRole('group',{name:'Your position in this ranking'}).textContent).toContain('−<0.1%');
});

// FP-060 1c: production markup (no follow/modelView) is pinned to unmodified main (02a4fcc), closed and with one row expanded.
// FP-060 step 6: expanded repinned on purpose (only the label "VOID refunds · excluded from ROI" changed; closed is main's).
const PRODUCTION_LEADERBOARD:Readonly<Record<string,string>>={closed:'e62f0a174be158257df686e1e080360c1a444c773aaf6faa8019b1459bf0bb7b',expanded:'697e75c201f5acc071678cf04176567bcef9a22c068d2409ae8b326045fc1c1b'};
function digest(html:string):string {
 const ids=new Map<string,string>();
 return createHash('sha256').update(html.replace(/_r_[0-9a-z]+_/gi,id=>{let n=ids.get(id);if(n===undefined){n=`_r_${ids.size}_`;ids.set(id,n);}return n;})).digest('hex');
}
test('production_leaderboard_markup_matches_main',()=>{
 const ui=board({viewer:WALLET});
 const closed=digest(ui.container.innerHTML);
 fireEvent.click(within(screen.getByRole('table',{name:'Wallet leaderboard'})).getByRole('button',{name:'Details for …'+WALLET.slice(-6)}));
 const expanded=digest(ui.container.innerHTML);
 expect({closed,expanded},`CAPTURE closed=${closed} expanded=${expanded}`).toEqual(PRODUCTION_LEADERBOARD);
});

// FP-060 step 6: the real-route leaderboard has no MODEL label, fictional name or Follow; multiples use the one rule
// (`formatMultiple`, exact ratio in the title); the expanded row keeps the VOID refund disclosure.
test('fp060_step6_real_leaderboard_has_no_model_labels_one_multiple_rule_and_void_disclosure',()=>{
 const ui=board({multiples:multiples([result(wallet(1),'12000000','280800000'),result(wallet(2),'10000000','99950000')])});
 expect(screen.queryByRole('button',{name:/^Follow/})).toBeNull();
 expect(ui.container.textContent).not.toMatch(/MODEL|PROTOTYPE|fictional|Follow/i);
 const items=within(screen.getByRole('complementary',{name:'Biggest multiples'})).getAllByRole('listitem');
 expect(items.map(item=>item.querySelector('.lb-mx')!.textContent)).toEqual(['×23.4','×10.0']);
 fireEvent.click(within(screen.getByRole('table',{name:'Wallet leaderboard'})).getByRole('button',{name:'Details for …'+WALLET.slice(-6)}));
 expect(screen.getByText('VOID refunds · excluded from ROI')).toBeTruthy();
});
