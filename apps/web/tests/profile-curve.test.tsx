import {afterEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import type {AnalyticsPositionRow,AnalyticsResultRow,AnalyticsSummaryRow,WalletAnalyticsSnapshot} from '@flashpoint/client';
import {WalletProfile,monotonePath,settledProfitCurve,type WalletProfileFinancial,type WalletProfileProps} from '../src/social/wallet-profile';
import type {FinancialCollection} from '../src/api/social-queries';
import type {FinancialPage,FinancialRow} from '@flashpoint/client';

const WALLET='11111111111111111111111111111111',OTHER='So11111111111111111111111111111111111111112',SNAPSHOT='c'.repeat(64),Q64=1n<<64n;
const DAY=86400;
function page(view:WalletAnalyticsSnapshot['view'],rows:WalletAnalyticsSnapshot['rows'],period:string,total=rows.length):WalletAnalyticsSnapshot {
 return {schema_version:1,snapshot_id:SNAPSHOT,expires_at:'4000000000',binding:{genesis:WALLET,program:OTHER,wallet:WALLET,market:null,market_id:null,terms_hash:null,outcome_ids:[]},view,period,metric:null,outcome:null,as_of:'42',as_of_unix:'1700000000',commitment:'finalized',availability:'available',coverage:{source:'committed_snapshot',complete:true,origin_admitted:true,as_of:'42',census_slot:'42',intervals:[{from:'0',to:'42'}],unknown_reasons:[]},rows,total_rows:String(total),next_cursor:null};
}
function open(id:string,gross:string,indicative:string|null):AnalyticsPositionRow {
 return {kind:'position',wallet:WALLET,market:OTHER,market_id:id.repeat(64),terms_hash:'b'.repeat(64),source_id:'7',fixture_id:'88',status:'open',availability:'available',unknown_reasons:[],gross_micro:gross,buy_count:'1',
  outcomes:[0,1].map(index=>({outcome_id:String(index),shares_q64:index===0?String(2n*Q64):'0',entry_gross_micro:index===0?gross:'0',average_entry:index===0?{gross_micro:gross,shares_q64:String(2n*Q64)}:null,current_price_q64:String(Q64),price_as_of_slot:'42',price_as_of_unix:'1700000000',indicative_curve_value_micro:index===0?indicative:'0',reference_change_num:indicative===null?null:index===0?String(BigInt(indicative)-BigInt(gross)):'0',reference_change_den_micro:index===0?gross:null,availability:indicative===null?'unavailable':'available',unknown_reasons:indicative===null?['missing_price']:[]})),
  indicative_curve_value_micro:indicative,reference_change_num:indicative===null?null:String(BigInt(indicative)-BigInt(gross)),reference_change_den_micro:gross,indicative_availability:indicative===null?'unavailable':'available',indicative_unknown_reasons:indicative===null?['missing_price']:[],terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null};
}
function settled(id:string,time:number,profit:string,status:'resolved'|'void'='resolved'):AnalyticsResultRow {
 const row=open(id,'1000000',null);
 return {...row,kind:'result',status,terminal_time:String(time),outcomes:row.outcomes.map(outcome=>({...outcome,current_price_q64:null,price_as_of_slot:null,price_as_of_unix:null,indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,availability:'unavailable',unknown_reasons:['terminal_lifecycle']})),
  indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],
  winnings_micro:status==='void'?'0':String(1000000n+BigInt(profit)),cashback_micro:'0',entitlement_micro:status==='void'?'1000000':String(1000000n+BigInt(profit)),profit_micro:status==='void'?'0':profit,
  roi:status==='void'?null:{numerator:profit,denominator:'1000000'},result_multiple:null,refund_micro:status==='void'?'1000000':'0',paid_micro:'0',claimable_micro:'0'};
}
const T0=1_700_000_000;
const HISTORY=[settled('1',T0+3*DAY,'2500000'),settled('2',T0,'-1000000'),settled('3',T0+3*DAY,'500000'),settled('4',T0+2*DAY,'0','void'),settled('5',T0+5*DAY,'4000000')];
function summary(profit:string|null,count:string|null='4'):AnalyticsSummaryRow {
 return {kind:'summary',wallet:WALLET,availability:profit===null?'unavailable':'available',unknown_reasons:profit===null?['missing_terminal_time']:[],gross_micro:profit===null?null:'4000000',profit_micro:profit,roi:profit===null?null:{numerator:profit,denominator:'4000000'},resolved_count:profit===null?null:count,void_refunded_volume_micro:profit===null?null:'1000000'};
}
function financial(history:WalletAnalyticsSnapshot['rows']=HISTORY,sum:AnalyticsSummaryRow=summary('6000000'),positions:WalletAnalyticsSnapshot['rows']=[open('a','2000000','2600000')]):WalletProfileFinancial {
 const rows=(view:WalletAnalyticsSnapshot['view'],items:WalletAnalyticsSnapshot['rows'],period:string)=>({page:page(view,items,period),rows:items});
 return {summary:rows('summary',[sum],'all-time'),history:rows('history',history,'all-time'),positions:rows('positions',positions,'all-time'),activity:rows('activity',[],'all-time')};
}
const props:WalletProfileProps={wallet:WALLET,profile:null,metadataState:'absent',financial:null,period:'all-time',onPeriodChange:()=>{}};
afterEach(()=>{cleanup();vi.unstubAllGlobals();});

test('settled_curve_is_cumulative_resolved_profit_by_resolution_time_and_reproduces_the_summary',()=>{
 const data=financial(),curve=settledProfitCurve(data.history,data.summary.rows[0] as AnalyticsSummaryRow,true);
 expect(curve).not.toBeNull();
 expect(curve!.map(point=>[point.time,point.cumulative,point.settled])).toEqual([[BigInt(T0),-1000000n,1],[BigInt(T0+3*DAY),2000000n,2],[BigInt(T0+5*DAY),6000000n,1]]);
});

test('settled_curve_is_refused_unless_the_complete_verified_history_matches_exactly',()=>{
 const sum=summary('6000000'),base=financial();
 const curve=(history:WalletProfileFinancial['history'],row:AnalyticsSummaryRow=sum,proven=true)=>settledProfitCurve(history,row,proven);
 expect(curve(base.history,sum,false)).toBeNull();
 expect(curve(base.history,summary(null))).toBeNull();
 expect(curve(base.history,summary('6000001'))).toBeNull();
 expect(curve(base.history,summary('6000000','5'))).toBeNull();
 expect(curve({...base.history,page:page('history',HISTORY,'all-time',HISTORY.length+1)})).toBeNull();
 expect(curve({...base.history,rows:HISTORY.map((row,index)=>index===0?{...row,availability:'unavailable' as const}:row)})).toBeNull();
 expect(curve({...base.history,rows:HISTORY.map((row,index)=>index===0?{...row,terminal_time:null}:row)})).toBeNull();
 expect(curve({...base.history,page:{...base.history.page,coverage:{...base.history.page.coverage,origin_admitted:false}}})).toBeNull();
 expect(curve({...base.history,rows:[],page:page('history',[],'all-time')},summary('0','0'))).toBeNull();
});

test('monotone_path_passes_through_every_point_without_overshoot',()=>{
 const points:[number,number][]=[[0,200],[100,150],[200,150],[300,40],[400,30]];
 const path=monotonePath(points),segments=path.split(' C').slice(1).map(part=>part.split(' ').map(Number));
 expect(path.startsWith('M0 200')).toBe(true);
 expect(segments).toHaveLength(points.length-1);
 segments.forEach(([,c1,,c2,x,y],index)=>{
  const [from,to]=[points[index]![1],points[index+1]![1]],low=Math.min(from,to),high=Math.max(from,to);
  expect([x,y]).toEqual(points[index+1]);
  expect(c1).toBeGreaterThanOrEqual(low);expect(c1).toBeLessThanOrEqual(high);
  expect(c2).toBeGreaterThanOrEqual(low);expect(c2).toBeLessThanOrEqual(high);
 });
 expect(segments[1]![1]).toBe(150);expect(segments[1]![3]).toBe(150);
});

test('hovering_or_focusing_the_curve_shows_the_value_and_date_at_that_settlement_without_animation',async()=>{
 render(<WalletProfile {...props} financial={financial()}/>);
 const group=screen.getByRole('group',{name:'Completed RESOLVED accounting'}),curve=within(group).getByRole('slider',{name:'Cumulative settled profit by resolution time'});
 expect(within(group).getByText('+$6.00')).toBeTruthy();
 expect(curve.getAttribute('aria-valuenow')).toBe('3');
 fireEvent.focus(curve);fireEvent.keyDown(curve,{key:'ArrowLeft'});
 await waitFor(()=>expect(curve.getAttribute('aria-valuenow')).toBe('2'));
 expect(within(group).getByText('+$2.00')).toBeTruthy();
 expect(within(group).getByText('Nov 17, 2023 · cumulative after 2 settlements')).toBeTruthy();
 expect(curve.getAttribute('aria-valuetext')).toBe('Nov 17, 2023: +$2.00 cumulative settled profit');
 fireEvent.keyDown(curve,{key:'Home'});
 await waitFor(()=>expect(within(group).getByText('−$1.00')).toBeTruthy());
 fireEvent.blur(curve);
 await waitFor(()=>expect(within(group).getByText('+$6.00')).toBeTruthy());
 expect(within(group).queryByText('−$1.00')).toBeNull();
});

test('without_verified_settlement_history_the_number_and_stats_remain_but_no_curve_is_drawn',()=>{
 render(<WalletProfile {...props} financial={financial([],summary('0','0'))}/>);
 const group=screen.getByRole('group',{name:'Completed RESOLVED accounting'});
 expect(within(group).queryByRole('slider')).toBeNull();
 // A period with no settled results is stated, not shown as a $0 result.
 expect(within(group).getByText('No settled results yet')).toBeTruthy();
 expect(within(group).queryByText('$0.00')).toBeNull();
 expect(within(group).queryByText('No verified settlement history to chart for this period.')).toBeNull();
 // Resolved entry / Resolved markets read '—' (not 0) and History carries no count for a period without results.
 expect(within(group).queryByText('0')).toBeNull();expect(within(group).getAllByText('—')).toHaveLength(2);
 expect(screen.getByRole('tab',{name:'History'}).textContent).toBe('History');
 expect(within(group).getByText('ROI')).toBeTruthy();
 cleanup();
 render(<WalletProfile {...props} financial={financial(HISTORY,summary('5000000'))}/>);
 expect(screen.queryByRole('slider')).toBeNull();
 expect(within(screen.getByRole('group',{name:'Completed RESOLVED accounting'})).getByText('+$5.00')).toBeTruthy();
});

test('unrealized_estimate_is_indicative_and_outside_settled_profit_and_roi',()=>{
 // Money-honesty: no wallet-level mark-to-market aggregate; only a count beside the settled group, values stay per position.
 const view=render(<WalletProfile {...props} financial={financial()}/>);
 const group=screen.getByRole('group',{name:'Completed RESOLVED accounting'}),openCount=screen.getByRole('group',{name:'Open positions · not settled'});
 expect(group.contains(openCount)).toBe(false);
 expect(within(openCount).getByText('1')).toBeTruthy();
 expect(within(openCount).getByText('Value est. per position · indicative')).toBeTruthy();
 expect(openCount.textContent).not.toMatch(/\$/);
 expect(screen.queryByText('+$0.60')).toBeNull();
 view.rerender(<WalletProfile {...props} financial={financial(HISTORY,summary('6000000'),[open('a','2000000','2600000'),open('d','1000000',null)])}/>);
 const both=screen.getByRole('group',{name:'Open positions · not settled'});
 expect(within(both).getByText('2')).toBeTruthy();expect(both.textContent).not.toMatch(/\$|Unavailable/);
 expect(within(screen.getByRole('group',{name:'Completed RESOLVED accounting'})).getByText('+$6.00')).toBeTruthy();
});

test('header_shares_the_canonical_profile_link_only_on_click_and_omits_unverified_rank_and_edit',async()=>{
 const writeText=vi.fn().mockResolvedValue(undefined);
 Object.defineProperty(navigator,'clipboard',{value:{writeText},configurable:true});
 const view=render(<WalletProfile {...props} financial={financial()}/>);
 expect(screen.queryByText('all time')).toBeNull();
 expect(screen.queryByRole('button',{name:'Edit profile'})).toBeNull();
 expect(writeText).not.toHaveBeenCalled();
 fireEvent.click(screen.getByRole('button',{name:'Share profile link'}));
 await waitFor(()=>expect(writeText).toHaveBeenCalledWith(new URL('/profiles/'+WALLET,location.origin).href));
 expect(await screen.findByText('Profile link copied.')).toBeTruthy();
 const onEditProfile=vi.fn();
 view.rerender(<WalletProfile {...props} financial={financial()} rank={{position:'4',scope:'all-time'}} onEditProfile={onEditProfile}/>);
 expect(screen.getByText('all time').parentElement?.textContent).toBe('#4all time');
 fireEvent.click(screen.getByRole('button',{name:'Edit profile'}));
 expect(onEditProfile).toHaveBeenCalledOnce();
});

test('tabs_are_open_positions_history_activity_with_counts_outside_names_and_keep_selection_across_reload',()=>{
 const view=render(<WalletProfile {...props} financial={financial()}/>);
 expect(screen.getAllByRole('tab').map(tab=>[tab.textContent,tab.getAttribute('aria-selected')])).toEqual([['Open positions1','true'],['History5','false'],['Activity0','false']]);
 expect(screen.getByRole('table',{name:'Public positions · lifetime basis'})).toBeTruthy();
 expect(screen.queryByRole('table',{name:'Completed positions'})).toBeNull();
 fireEvent.mouseDown(screen.getByRole('tab',{name:'History'}),{button:0,ctrlKey:false});
 expect(within(screen.getByRole('tabpanel',{name:'History'})).getByRole('table',{name:'Completed positions'})).toBeTruthy();
 view.rerender(<WalletProfile {...props} financial={financial()} loading/>);
 expect(screen.queryByRole('table')).toBeNull();
 view.rerender(<WalletProfile {...props} financial={financial()}/>);
 expect(screen.getByRole('tab',{name:'History'}).getAttribute('aria-selected')).toBe('true');
 expect(screen.getByRole('table',{name:'Completed positions'})).toBeTruthy();
});

test('short_address_is_shown_and_the_full_address_appears_only_when_copy_fails',async()=>{
 Object.defineProperty(navigator,'clipboard',{value:{writeText:vi.fn().mockRejectedValue(Error('denied'))},configurable:true});
 render(<WalletProfile {...props} financial={financial()}/>);
 const link=screen.getByRole('link',{name:'Canonical wallet profile'});
 expect(link.getAttribute('href')).toBe('/profiles/'+WALLET);expect(link.textContent).toBe('1111…1111');
 expect(screen.queryByText(WALLET)).toBeNull();
 fireEvent.click(screen.getByRole('button',{name:'Copy full wallet address'}));
 expect((await screen.findByText(WALLET)).tagName).toBe('CODE');
 expect(screen.queryByText('Wallet address copied.')).toBeNull();
});

test('period_chip_names_contain_their_visible_labels',()=>{
 render(<WalletProfile {...props} financial={financial()}/>);
 for(const [visible,name] of [['1W','1W · Last 7 days'],['All','All time'],['Match','This match']]){const button=screen.getByRole('button',{name});expect(button.textContent).toBe(visible);expect(name.toLowerCase()).toContain(visible.toLowerCase());}
 expect(screen.getByRole('button',{name:'All time'}).getAttribute('aria-pressed')).toBe('true');
});

function ranking(wallets:readonly string[],options:Readonly<{complete?:boolean;metric?:'profit'|'roi'}>={}):FinancialCollection {
 const complete=options.complete??true;
 const rows:FinancialRow[]=wallets.map((wallet,index)=>({kind:'leaderboard',wallet,market:null,source_id:null,fixture_id:null,status:null,terminal_time:null,availability:'available',unknown_reasons:[],gross:'1000000',profit:String((wallets.length-index)*1000000-2500000),roi:null,resolved_count:'1',void_refunded_volume:'0',buy_count:'1',winnings:null,cashback:null,entitlement:null,paid:null,claimable:null,refund:null,referral:null}));
 const page:FinancialPage={version:'1',snapshot_id:'f'.repeat(64),period:'all-time',metric:options.metric??'profit',as_of:'42',as_of_unix:'1700000000',commitment:'finalized',availability:complete?'available':'unavailable',
  coverage:{source:'committed_snapshot',complete,origin_admitted:complete,as_of:'42',census_slot:'42',intervals:[{from:'0',to:'42'}],unknown_reasons:complete?[]:['history_gap']},
  units:{amount:'usdc_atomic',roi:'ratio',terminal_time:'unix_seconds_utc'},rows,total_rows:String(rows.length),excluded_wallets:'0',next_cursor:null,expires_at:'4000000000'};
 return {page,rows};
}
const PEERS=['So11111111111111111111111111111111111111112','Vote111111111111111111111111111111111111111',WALLET,'Stake11111111111111111111111111111111111111'];

test('rail_shows_owner_ranked_profit_rows_marks_this_profile_and_viewer_and_never_fetches',()=>{
 const fetch=vi.fn();vi.stubGlobal('fetch',fetch);const navigate=vi.fn();
 render(<WalletProfile {...props} financial={financial()} navigate={navigate} rail={{ranking:ranking(PEERS),period:'all-time',viewer:WALLET}}/>);
 const rail=screen.getByRole('complementary',{name:'Leaderboard'}),items=within(rail).getAllByRole('listitem');
 expect(items.map(item=>item.querySelector('.profile-rail-rank')?.textContent)).toEqual(['1','2','3','4']);
 expect(items[2]!.querySelector('a')!.getAttribute('aria-current')).toBe('page');
 expect(within(items[2]!).getByText('You')).toBeTruthy();
 expect(within(items[0]!).getByText('+$1.50')).toBeTruthy();expect(within(items[3]!).getByText('−$1.50')).toBeTruthy();
 const you=within(rail).getByText('Your rank').closest('a')!;expect(you.textContent).toContain('#3');
 fireEvent.click(within(items[0]!).getByRole('link'));expect(navigate).toHaveBeenCalledWith('/profiles/'+PEERS[0]);
 expect(fetch).not.toHaveBeenCalled();
});

test('rail_collapses_and_refuses_unverified_or_non_profit_rankings',()=>{
 const view=render(<WalletProfile {...props} financial={financial()} rail={{ranking:ranking(PEERS),period:'all-time',viewer:WALLET}}/>);
 const collapse=screen.getByRole('button',{name:'Collapse leaderboard'});expect(collapse.getAttribute('aria-expanded')).toBe('true');
 fireEvent.click(collapse);
 const expand=screen.getByRole('button',{name:'Expand leaderboard · your rank #3'});expect(expand.getAttribute('aria-expanded')).toBe('false');
 expect(screen.queryByRole('list')).toBeNull();
 view.rerender(<WalletProfile {...props} financial={financial()} rail={{ranking:ranking(PEERS,{complete:false}),period:'all-time',viewer:WALLET}}/>);
 fireEvent.click(screen.getByRole('button',{name:'Expand leaderboard'}));
 const rail=screen.getByRole('complementary',{name:'Leaderboard'});
 expect(within(rail).getByText('Ranking unavailable')).toBeTruthy();expect(within(rail).queryByRole('listitem')).toBeNull();expect(within(rail).queryByText('Your rank')).toBeNull();
 view.rerender(<WalletProfile {...props} financial={financial()} rail={{ranking:ranking(PEERS,{metric:'roi'}),period:'all-time',viewer:WALLET}}/>);
 expect(screen.queryByRole('complementary',{name:'Leaderboard'})).toBeNull();
});

test('no_settled_results_in_a_period_is_stated_not_shown_as_zero',()=>{
 render(<WalletProfile {...props} period="match" currentMatch={{sourceId:'7',fixtureId:'88'}} financial={(()=>{const data=financial([],summary('0','0'));const fix=(collection:WalletProfileFinancial['summary'],period:string)=>({...collection,page:{...collection.page,period}});return {summary:fix(data.summary,'match:7:88'),history:fix(data.history,'match:7:88'),positions:fix(data.positions,'match:7:88'),activity:fix(data.activity,'match:7:88')};})()}/>);
 const group=screen.getByRole('group',{name:'Completed RESOLVED accounting'});
 expect(within(group).getByText('No settled results in this match')).toBeTruthy();
 expect(group.textContent).not.toMatch(/\$0\.00(?!\d)|\+\$0/);
 expect(within(group).queryByRole('slider')).toBeNull();
});

test('curve_escape_returns_to_the_latest_settlement',async()=>{
 render(<WalletProfile {...props} financial={financial()}/>);
 const curve=screen.getByRole('slider',{name:'Cumulative settled profit by resolution time'});
 fireEvent.focus(curve);fireEvent.keyDown(curve,{key:'Home'});
 await waitFor(()=>expect(curve.getAttribute('aria-valuenow')).toBe('1'));
 fireEvent.keyDown(curve,{key:'Escape'});
 await waitFor(()=>expect(curve.getAttribute('aria-valuenow')).toBe('3'));
 expect(within(screen.getByRole('group',{name:'Completed RESOLVED accounting'})).getByText('+$6.00')).toBeTruthy();
});

test('share_is_reached_before_profile_metadata_in_tab_order',()=>{
 render(<WalletProfile {...props} metadataState="available" profile={{wallet:WALLET,display_name:'Nick',version:'2',x_link:null}} financial={financial()}/>);
 const share=screen.getByRole('button',{name:'Share profile link'}),summary=screen.getByText('Profile metadata');
 expect(share.compareDocumentPosition(summary)&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});
