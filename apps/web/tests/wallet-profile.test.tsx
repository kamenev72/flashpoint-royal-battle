import {afterEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type {WalletAnalyticsSnapshot,AnalyticsPositionRow,AnalyticsResultRow,AnalyticsSummaryRow,AnalyticsActivityRow} from '@flashpoint/client';
import {WalletProfile,type WalletProfileProps,type WalletProfileFinancial} from '../src/social/wallet-profile';

const WALLET='11111111111111111111111111111111';
const OTHER='So11111111111111111111111111111111111111112';
const props:WalletProfileProps={wallet:WALLET,profile:null,metadataState:'absent',financial:null,period:'7d',onPeriodChange:()=>{}};
const MARKET_ID='a'.repeat(64),TERMS='b'.repeat(64),SNAPSHOT='c'.repeat(64),Q64=1n<<64n;
function openRow():AnalyticsPositionRow{
 return {kind:'position',wallet:WALLET,market:OTHER,market_id:MARKET_ID,terms_hash:TERMS,source_id:'7',fixture_id:'88',status:'open',availability:'available',unknown_reasons:[],gross_micro:'2500000',buy_count:'3',
  outcomes:[{outcome_id:'0',shares_q64:String(2n*Q64),entry_gross_micro:'1500000',average_entry:{gross_micro:'1500000',shares_q64:String(2n*Q64)},current_price_q64:String(Q64),price_as_of_slot:'42',price_as_of_unix:'1700000000',indicative_curve_value_micro:'2000000',reference_change_num:'500000',reference_change_den_micro:'1500000',availability:'available',unknown_reasons:[]},
   {outcome_id:'1',shares_q64:String(Q64),entry_gross_micro:'1000000',average_entry:{gross_micro:'1000000',shares_q64:String(Q64)},current_price_q64:String(Q64/2n),price_as_of_slot:'42',price_as_of_unix:'1700000000',indicative_curve_value_micro:'500000',reference_change_num:'-500000',reference_change_den_micro:'1000000',availability:'available',unknown_reasons:[]}],
  indicative_curve_value_micro:'2500000',reference_change_num:'0',reference_change_den_micro:'2500000',indicative_availability:'available',indicative_unknown_reasons:[],terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null};
}
function resultRow():AnalyticsResultRow{
 const row=openRow();return {...row,kind:'result',status:'resolved',gross_micro:'1000000',terminal_time:'1700000000',outcomes:row.outcomes.map((outcome,index)=>({...outcome,shares_q64:index===0?String(2n*Q64):'0',entry_gross_micro:index===0?'1000000':'0',average_entry:index===0?{gross_micro:'1000000',shares_q64:String(2n*Q64)}:null,current_price_q64:null,price_as_of_slot:null,price_as_of_unix:null,indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,availability:'unavailable',unknown_reasons:['terminal_lifecycle']})),indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],winnings_micro:'1900000',cashback_micro:'100000',entitlement_micro:'2000000',profit_micro:'1000000',roi:{numerator:'1000000',denominator:'1000000'},result_multiple:{numerator:'2000000',denominator:'1000000'},refund_micro:'0',paid_micro:'0',claimable_micro:'2000000'};
}
function financial():WalletProfileFinancial{
 const summary:AnalyticsSummaryRow={kind:'summary',wallet:WALLET,availability:'available',unknown_reasons:[],gross_micro:'1000000',profit_micro:'1000000',roi:{numerator:'1000000',denominator:'1000000'},resolved_count:'1',void_refunded_volume_micro:'0'};
 const activity:AnalyticsActivityRow={kind:'activity',market:OTHER,market_id:MARKET_ID,terms_hash:TERMS,causal_id:{slot:'42',block_ordinal:'1',outer_index:'0',inner_ordinal:'0'},event_kind:'Bought',block_time:'1700000000',authority:WALLET,gross_micro:'1500000',shares_q64:String(2n*Q64),stored_p_q64:String(Q64),outcome_id:'0',availability:'available',unknown_reasons:[]};
 function collection(view:WalletAnalyticsSnapshot['view'],rows:WalletAnalyticsSnapshot['rows'],period:string){
  const page:WalletAnalyticsSnapshot={schema_version:1,snapshot_id:SNAPSHOT,expires_at:'2000000000',binding:{genesis:WALLET,program:OTHER,wallet:WALLET,market:null,market_id:null,terms_hash:null,outcome_ids:[]},view,period,metric:null,outcome:null,as_of:'42',as_of_unix:'1700000000',commitment:'finalized',availability:'available',coverage:{source:'committed_snapshot',complete:true,origin_admitted:true,as_of:'42',census_slot:'42',intervals:[{from:'0',to:'42'}],unknown_reasons:[]},rows,total_rows:String(rows.length),next_cursor:null};
  return {page,rows};
 }
 return {summary:collection('summary',[summary],'7d'),history:collection('history',[resultRow()],'7d'),positions:collection('positions',[openRow()],'all-time'),activity:collection('activity',[activity],'all-time')};
}
afterEach(()=>{cleanup();vi.unstubAllGlobals();});
// DS3.3-DELTA row 7: completed positions live in their own History tab.
const openHistory=()=>fireEvent.mouseDown(screen.getByRole('tab',{name:'History'}),{button:0,ctrlKey:false});

test('profile_tabs_keep_settled_history_with_positions_and_offer_keyboard_activity_drilldown',async()=>{
 const user=userEvent.setup();render(<WalletProfile {...props} financial={financial()}/>);
 const positions=screen.getByRole('tab',{name:'Open positions'}),history=screen.getByRole('tab',{name:'History'}),activity=screen.getByRole('tab',{name:'Activity'});
 expect(positions.getAttribute('aria-selected')).toBe('true');
 expect(screen.getByRole('table',{name:'Public positions · lifetime basis'})).toBeTruthy();
 expect(screen.queryByRole('table',{name:'Public wallet activity · lifetime'})).toBeNull();
 positions.focus();await user.keyboard('{End}');
 await waitFor(()=>expect(activity.getAttribute('aria-selected')).toBe('true'));
 expect(activity).toBe(document.activeElement);
 const panel=screen.getByRole('tabpanel',{name:'Activity'});
 expect(within(panel).getByRole('table',{name:'Public wallet activity · lifetime'})).toBeTruthy();
 expect(within(panel).getByRole('link',{name:'Outcome 0'}).getAttribute('href')).toBe(`/markets/${MARKET_ID}?o=0`);
 expect(screen.queryByRole('table',{name:'Completed positions'})).toBeNull();
 expect(within(screen.getByRole('group',{name:'Completed RESOLVED accounting'})).getByText('+$1.00')).toBeTruthy();
 await user.keyboard('{Home}');
 await waitFor(()=>expect(positions.getAttribute('aria-selected')).toBe('true'));
 expect(screen.getByRole('table',{name:'Public positions · lifetime basis'})).toBeTruthy();
 await user.keyboard('{ArrowRight}');
 await waitFor(()=>expect(history.getAttribute('aria-selected')).toBe('true'));
 expect(within(screen.getByRole('tabpanel',{name:'History'})).getByRole('table',{name:'Completed positions'})).toBeTruthy();
 expect(screen.queryByRole('table',{name:'Public positions · lifetime basis'})).toBeNull();
});

test('wallet_without_profile_keeps_canonical_identity_and_public_accounting_state',()=>{
 render(<WalletProfile {...props}/>);
 expect(screen.getByRole('heading',{name:'…111111'})).toBeTruthy();
 expect(screen.getByRole('link',{name:'Canonical wallet profile'}).getAttribute('href')).toBe('/profiles/'+WALLET);
 expect(screen.getByText('1111…1111').getAttribute('title')).toBe(WALLET);
 expect(screen.queryByText(WALLET)).toBeNull();
 expect(screen.getByText('No profile metadata yet. Public on-chain positions remain visible.')).toBeTruthy();
 expect(screen.getByText('Public financial data unavailable.')).toBeTruthy();
 expect(screen.queryByText('$0.00')).toBeNull();
});

test('full_public_address_is_copied_only_on_user_action',async()=>{
 const writeText=vi.fn().mockResolvedValue(undefined);
 Object.defineProperty(navigator,'clipboard',{value:{writeText},configurable:true});
 render(<WalletProfile {...props}/>);
 expect(writeText).not.toHaveBeenCalled();
 fireEvent.click(screen.getByRole('button',{name:'Copy full wallet address'}));
 await waitFor(()=>expect(writeText).toHaveBeenCalledWith(WALLET));
 expect(await screen.findByRole('status')).toHaveProperty('textContent','Wallet address copied.');
});

test('clipboard_denied_has_selectable_full_address_without_success_claim',async()=>{
 Object.defineProperty(navigator,'clipboard',{value:{writeText:vi.fn().mockRejectedValue(Error('denied'))},configurable:true});
 render(<WalletProfile {...props}/>);
 fireEvent.click(screen.getByRole('button',{name:'Copy full wallet address'}));
 expect((await screen.findByRole('status')).textContent).toBe('Copy unavailable · select the full address: '+WALLET);
 expect(screen.getByText(WALLET).tagName).toBe('CODE');
 expect(screen.queryByText('Wallet address copied.')).toBeNull();
});

test('metadata_error_is_distinct_from_absence_and_never_changes_canonical_identity',()=>{
 render(<WalletProfile {...props} metadataState="unavailable"/>);
 expect(screen.getByText('Profile metadata unavailable. Public on-chain positions remain visible.')).toBeTruthy();
 expect(screen.queryByText('No profile metadata yet. Public on-chain positions remain visible.')).toBeNull();
 expect(screen.getByRole('link',{name:'Canonical wallet profile'}).getAttribute('href')).toBe('/profiles/'+WALLET);
});

test('wallet_route_change_clears_copy_status_and_uses_new_address',async()=>{
 const writeText=vi.fn().mockResolvedValue(undefined);
 Object.defineProperty(navigator,'clipboard',{value:{writeText},configurable:true});
 const view=render(<WalletProfile {...props}/>);
 fireEvent.click(screen.getByRole('button',{name:'Copy full wallet address'}));
 await screen.findByText('Wallet address copied.');
 view.rerender(<WalletProfile {...props} wallet={OTHER}/>);
 expect(screen.queryByText('Wallet address copied.')).toBeNull();
 expect(screen.getByText('So11…1112').getAttribute('title')).toBe(OTHER);
 expect(screen.queryByText('1111…1111')).toBeNull();
 fireEvent.click(screen.getByRole('button',{name:'Copy full wallet address'}));
 await waitFor(()=>expect(writeText).toHaveBeenLastCalledWith(OTHER));
});

test('completed_period_control_does_not_claim_a_seven_day_open_position_basis',()=>{
 const onPeriodChange=vi.fn();
 render(<WalletProfile {...props} onPeriodChange={onPeriodChange}/>);
 fireEvent.click(screen.getByRole('button',{name:'All time'}));
 expect(onPeriodChange).toHaveBeenCalledWith('all-time');
 expect(screen.getByRole('button',{name:'This match'})).toHaveProperty('disabled',true);
 expect(screen.getByText('Completed result period')).toBeTruthy();
});

test('nickname_is_a_label_and_optional_x_observation_has_its_own_time_and_version',()=>{
 render(<WalletProfile {...props} metadataState="available" profile={{wallet:WALLET,display_name:'A chosen nickname',version:'4',x_link:{x_id:'9',handle:'fixture_handle',observed_at:'1700000000',method:'oauth2_pkce_s256',evidence_class:'simulated'}}}/>);
 expect(screen.getByRole('heading',{name:'A chosen nickname'})).toBeTruthy();
 expect(screen.getByRole('link',{name:'Canonical wallet profile'}).getAttribute('href')).toBe('/profiles/'+WALLET);
 expect(screen.getByRole('link',{name:'@fixture_handle on X'}).getAttribute('href')).toBe('https://x.com/fixture_handle');
 expect(screen.getByText('Metadata version 4')).toBeTruthy();
 expect(screen.getByText('2023-11-14T22:13:20.000Z')).toBeTruthy();
 expect(screen.getByText(/Test evidence/)).toBeTruthy();
 expect(screen.getByText('Fixture / not live')).toBeTruthy();
});

test('old_wallet_metadata_does_not_relabel_new_wallet',()=>{
 render(<WalletProfile {...props} wallet={OTHER} metadataState="available" profile={{wallet:WALLET,display_name:'Old nickname',version:'4',x_link:null}}/>);
 expect(screen.queryByText('Old nickname')).toBeNull();
 expect(screen.getByRole('heading',{name:'…111112'})).toBeTruthy();
 expect(screen.getByText('Profile metadata unavailable. Public on-chain positions remain visible.')).toBeTruthy();
});

test('late_clipboard_result_from_previous_wallet_does_not_report_success_on_new_route',async()=>{
 let resolve!:()=>void;
 Object.defineProperty(navigator,'clipboard',{value:{writeText:vi.fn().mockReturnValue(new Promise<void>(yes=>{resolve=yes;}))},configurable:true});
 const view=render(<WalletProfile {...props}/>);
 fireEvent.click(screen.getByRole('button',{name:'Copy full wallet address'}));
 view.rerender(<WalletProfile {...props} wallet={OTHER}/>);
 resolve();
 await Promise.resolve();
 expect(screen.queryByText('Wallet address copied.')).toBeNull();
 expect(screen.getByText('So11…1112').getAttribute('title')).toBe(OTHER);
});

test('public_positions_show_each_outcome_basis_and_completed_profit_is_separate',()=>{
 render(<WalletProfile {...props} financial={financial()}/>);
 const summary=screen.getByRole('group',{name:'Completed RESOLVED accounting'});
 expect(within(summary).getByText('+$1.00')).toBeTruthy();
 expect(within(summary).getByText('+100%')).toBeTruthy();
 expect(screen.getByText('Settled accounting · RESOLVED markets only.')).toBeTruthy();
 const holdings=screen.getByRole('table',{name:'Public positions · lifetime basis'});
 expect(within(holdings).getByText('$2.50')).toBeTruthy();
 expect(within(holdings).getByText('0%')).toHaveProperty('className','change-neutral');
 expect(within(holdings).getByText('+33.3%')).toHaveProperty('className','change-positive');
 expect(within(holdings).getByText('−50%')).toHaveProperty('className','change-negative');
 expect(within(holdings).getByText('2,000 tokens')).toBeTruthy();
 expect(within(holdings).getByText('1,000 tokens')).toBeTruthy();
 expect(within(holdings).getByRole('link',{name:'Outcome 0'}).getAttribute('href')).toBe('/markets/'+MARKET_ID+'?o=0');
 expect(within(holdings).getByRole('link',{name:'Outcome 1'}).getAttribute('href')).toBe('/markets/'+MARKET_ID+'?o=1');
 openHistory();const history=screen.getByRole('table',{name:'Completed positions'});
 expect(within(history).getByText('+$1.00')).toBeTruthy();
 expect(within(history).getAllByText('$2.00')).toHaveLength(2);
 expect(screen.queryByText(/sellable|cash.out|PnL/i)).toBeNull();
});

test('public_position_exact_ratios_use_valid_block_containers',()=>{
 render(<WalletProfile {...props} financial={financial()}/>);
 const positions=screen.getByRole('table',{name:'Public positions · lifetime basis'});
 const disclosures=positions.querySelectorAll('details');
 expect(disclosures.length).toBeGreaterThan(0);
 for(const disclosure of disclosures)expect(disclosure.closest('p')).toBeNull();
 expect(within(positions).getByText('+33.3%')).toBeTruthy();
 expect(within(positions).getByText('−50%')).toBeTruthy();
});

test('metadata_failure_does_not_hide_admitted_public_positions_or_activity',()=>{
 render(<WalletProfile {...props} metadataState="unavailable" financial={financial()}/>);
 expect(screen.getByRole('table',{name:'Public positions · lifetime basis'})).toBeTruthy();
 fireEvent.mouseDown(screen.getByRole('tab',{name:'Activity'}),{button:0,ctrlKey:false});
 expect(screen.getByRole('table',{name:'Public wallet activity · lifetime'})).toBeTruthy();
 expect(screen.getByText('Profile metadata unavailable. Public on-chain positions remain visible.')).toBeTruthy();
});

test('mixed_snapshot_fence_is_refused_instead_of_showing_plausible_valuation',()=>{
 const data=financial();render(<WalletProfile {...props} financial={{...data,positions:{...data.positions,page:{...data.positions.page,snapshot_id:'d'.repeat(64)}}}}/>);
 expect(screen.getByText('Public financial snapshot changed. Refresh public data.')).toBeTruthy();
 expect(screen.queryByRole('table')).toBeNull();
 expect(screen.queryByText('$2.50')).toBeNull();
});

test('wallet_route_race_refuses_the_previous_wallet_financial_snapshot',()=>{
 const view=render(<WalletProfile {...props} financial={financial()}/>);
 openHistory();expect(screen.getByRole('table',{name:'Completed positions'})).toBeTruthy();
 view.rerender(<WalletProfile {...props} wallet={OTHER} financial={financial()}/>);
 expect(screen.getByText('Public financial snapshot changed. Refresh public data.')).toBeTruthy();
 expect(screen.queryByRole('table')).toBeNull();
});

test('duplicate_outcome_identity_cannot_relabel_a_share_position',()=>{
 const data=financial(),row=openRow();row.outcomes[1]={...row.outcomes[1],outcome_id:'0'};
 render(<WalletProfile {...props} financial={{...data,positions:{...data.positions,rows:[row]}}}/>);
 expect(screen.getByText('Public financial snapshot changed. Refresh public data.')).toBeTruthy();
 expect(screen.queryByRole('table')).toBeNull();
});

test('terminal_position_never_shows_current_reference_values_and_void_only_shows_refund',()=>{
 const data=financial(),resolved=resultRow(),voided:AnalyticsResultRow={...resultRow(),market_id:'e'.repeat(64),status:'void',gross_micro:'3000000',outcomes:resultRow().outcomes.map((outcome,index)=>({...outcome,entry_gross_micro:index===0?'3000000':'0',average_entry:index===0?{gross_micro:'3000000',shares_q64:String(2n*Q64)}:null})),profit_micro:'0',roi:null,result_multiple:null,winnings_micro:'0',cashback_micro:'0',entitlement_micro:'0',refund_micro:'3000000',claimable_micro:'3000000'};
 render(<WalletProfile {...props} financial={{...data,positions:{...data.positions,rows:[{...resolved,kind:'position'}]},history:{...data.history,rows:[resolved,voided]}}}/>);
 const positions=screen.getByRole('table',{name:'Public positions · lifetime basis'});
 expect(within(positions).queryByText('$2.50')).toBeNull();
 expect(within(positions).getByText('Terminal · see settled result')).toBeTruthy();
 openHistory();const history=screen.getByRole('table',{name:'Completed positions'});
 const row=within(history).getByText('Cancelled · refund').closest('tr')!;
 expect(within(row).getAllByText('$3.00')).toHaveLength(2);
 expect(within(row).queryByText('+$1.00')).toBeNull();
 expect(within(row).queryByText('+100%')).toBeNull();
});

test('missing_native_indicators_show_unavailable_not_zero_or_ui_recomputed_value',()=>{
 const data=financial(),row=openRow();row.indicative_availability='unavailable';row.indicative_unknown_reasons=['missing_price'];row.indicative_curve_value_micro=null;row.reference_change_num=null;row.reference_change_den_micro=null;row.outcomes=row.outcomes.map(outcome=>({...outcome,availability:'unavailable',current_price_q64:null,indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,unknown_reasons:['missing_price']}));
 render(<WalletProfile {...props} financial={{...data,positions:{...data.positions,rows:[row]}}}/>);
 const positions=screen.getByRole('table',{name:'Public positions · lifetime basis'});
 expect(within(positions).queryByText('0%')).toBeNull();
 expect(within(positions).queryByText('$2.50')).toBeNull();
 expect(within(positions).getAllByText('Unavailable').length).toBeGreaterThan(1);
});

test('partial_coverage_never_exposes_reference_or_completed_money',()=>{
 const data=financial();
 const incomplete=Object.fromEntries(Object.entries(data).map(([view,collection])=>[view,{...collection,page:{...collection.page,availability:'unavailable',coverage:{...collection.page.coverage,complete:false,unknown_reasons:['history_gap']}}}])) as WalletProfileFinancial;
 render(<WalletProfile {...props} financial={incomplete}/>);
 expect(screen.getByText('Public financial data is partial. Unavailable values remain hidden.')).toBeTruthy();
 expect(screen.queryByText(/coverage complete/)).toBeNull();
 expect(screen.getByText(/coverage incomplete/)).toBeTruthy();
 expect(screen.queryByText('$2.50')).toBeNull();
 expect(screen.queryByText('+$1.00')).toBeNull();
});

test('missing_price_does_not_hide_verified_shares_or_entry_gross',()=>{
 const data=financial(),row=openRow();
 row.indicative_availability='unavailable';row.indicative_unknown_reasons=['missing_price'];row.indicative_curve_value_micro=null;row.reference_change_num=null;row.reference_change_den_micro=null;
 row.outcomes[0]={...row.outcomes[0],availability:'unavailable',unknown_reasons:['missing_price'],current_price_q64:null,indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null};
 render(<WalletProfile {...props} financial={{...data,positions:{...data.positions,rows:[row]}}}/>);
 const positions=screen.getByRole('table',{name:'Public positions · lifetime basis'});
 expect(within(positions).getByText('2,000 tokens')).toBeTruthy();
 expect(within(positions).getByText('0.750')).toBeTruthy();
 expect(within(positions).getByTitle('Entry $1.50 incl. fee · USDC per 1K tokens')).toBeTruthy();
 expect(within(positions).getByText('Current curve price unavailable.')).toBeTruthy();
 expect(within(positions).queryByText('$2.50')).toBeNull();
});

test('expired_snapshot_and_completed_period_mismatch_require_refresh',()=>{
 const data=financial(),expired=Object.fromEntries(Object.entries(data).map(([view,collection])=>[view,{...collection,page:{...collection.page,expires_at:'1'}}])) as WalletProfileFinancial;
 const view=render(<WalletProfile {...props} financial={expired}/>);
 expect(screen.getByText('Public financial snapshot expired. Refresh public data.')).toBeTruthy();
 expect(screen.queryByRole('table')).toBeNull();
 view.rerender(<WalletProfile {...props} financial={financial()} period="all-time"/>);
 expect(screen.getByText('Public financial snapshot changed. Refresh public data.')).toBeTruthy();
 expect(screen.queryByRole('table')).toBeNull();
});

test('tiny_nonzero_native_change_keeps_sign_and_exact_ratio',()=>{
 const data=financial(),row=openRow();row.indicative_curve_value_micro='2499999';row.reference_change_num='-1';row.reference_change_den_micro='2500000';row.outcomes[0]={...row.outcomes[0],current_price_q64:String(Q64-1n),indicative_curve_value_micro:'1999999',reference_change_num:'499999'};
 render(<WalletProfile {...props} financial={{...data,positions:{...data.positions,rows:[row]}}}/>);
 const positions=screen.getByRole('table',{name:'Public positions · lifetime basis'});
 const value=within(positions).getByText('Loss <0.1%');
 expect(value).toHaveProperty('className','change-negative');
 expect(value.getAttribute('title')).toBe('-1/2500000');
 expect(within(positions).queryByText('0%')).toBeNull();
});

test('invalid_wallet_route_never_creates_canonical_link_copy_or_financial_claim',()=>{
 render(<WalletProfile {...props} wallet={'z'.repeat(44)} financial={financial()}/>);
 expect(screen.getByText('Wallet address unavailable. Open a profile using a full valid public address.')).toBeTruthy();
 expect(screen.queryByRole('link')).toBeNull();
 expect(screen.queryByRole('button',{name:'Copy full wallet address'})).toBeNull();
 expect(screen.queryByRole('table')).toBeNull();
 expect(screen.queryByRole('heading',{name:'…zzzzzz'})).toBeNull();
});

test('terminal_position_history_preserves_exact_accounting_and_existing_clicked_share_owner',()=>{
 const data=financial(),row={...resultRow(),kind:'position' as const},onShareMarket=vi.fn();
 render(<WalletProfile {...props} financial={{...data,history:{...data.history,rows:[row]}}} onShareMarket={onShareMarket} shareableMarketIds={[MARKET_ID]}/>);
 openHistory();const history=screen.getByRole('table',{name:'Completed positions'});
 expect(within(history).getByText('+$1.00')).toBeTruthy();
 expect(within(history).getByText('Profit',{selector:'dt'}).nextElementSibling).toHaveProperty('textContent','1.000000 USDC');
 expect(within(history).getByText('Already paid').nextElementSibling).toHaveProperty('textContent','0.000000 USDC');
 expect(within(history).getByText('100% (1000000/1000000)')).toBeTruthy();
 expect(onShareMarket).not.toHaveBeenCalled();
 fireEvent.click(within(history).getByRole('button',{name:'Share'}));
 expect(onShareMarket).toHaveBeenCalledExactlyOnceWith(MARKET_ID);
});

test('completed_share_is_disabled_without_verified_market_context',()=>{
 const onShareMarket=vi.fn();render(<WalletProfile {...props} financial={financial()} onShareMarket={onShareMarket} shareableMarketIds={[]}/>);
 openHistory();const history=screen.getByRole('table',{name:'Completed positions'}),button=within(history).getByRole('button',{name:'Share'});
 expect(button).toHaveProperty('disabled',true);fireEvent.click(button);expect(onShareMarket).not.toHaveBeenCalled();
});

test('open_rows_cannot_masquerade_as_completed_history',()=>{
 const data=financial();render(<WalletProfile {...props} financial={{...data,history:{...data.history,rows:[openRow()]}}}/>);
 expect(screen.getByText('Public financial snapshot changed. Refresh public data.')).toBeTruthy();
 expect(screen.queryByRole('table')).toBeNull();
});


test('unavailable_summary_keeps_bound_proven_positions_and_results_visible',()=>{
 const data=financial(),summary=data.summary.rows[0] as AnalyticsSummaryRow;
 const unavailable:AnalyticsSummaryRow={...summary,availability:'unavailable',unknown_reasons:['missing_terminal_time'],gross_micro:null,profit_micro:null,roi:null,resolved_count:null,void_refunded_volume_micro:null};
 render(<WalletProfile {...props} financial={{...data,summary:{...data.summary,rows:[unavailable]}}}/>);
 expect(screen.getByText('Public financial data is partial. Unavailable values remain hidden.')).toBeTruthy();
 const stats=screen.getByRole('group',{name:'Completed RESOLVED accounting'});
 expect(within(stats).queryByText('+$1.00')).toBeNull();
 expect(within(stats).queryByText('$0.00')).toBeNull();
 expect(within(stats).getAllByText('Unavailable')).toHaveLength(5);
 const positions=screen.getByRole('table',{name:'Public positions · lifetime basis'});
 expect(within(positions).getByText('$2.50')).toBeTruthy();
 expect(within(positions).getByText('2,000 tokens')).toBeTruthy();
 openHistory();const history=screen.getByRole('table',{name:'Completed positions'});
 expect(within(history).getByText('+$1.00')).toBeTruthy();
 expect(within(history).getByText('+100%')).toBeTruthy();
});

test('unknown_activity_authority_is_partial_without_hiding_proven_rows_or_inventing_amounts',()=>{
 const data=financial(),activity=data.activity.rows[0] as AnalyticsActivityRow;
 const unavailable:AnalyticsActivityRow={...activity,availability:'unavailable',unknown_reasons:['history_gap'],authority:null,gross_micro:null,shares_q64:null,stored_p_q64:null,outcome_id:null};
 render(<WalletProfile {...props} financial={{...data,activity:{...data.activity,rows:[unavailable]}}}/>);
 expect(screen.queryByText('Public financial snapshot changed. Refresh public data.')).toBeNull();
 expect(screen.getByText('Public financial data is partial. Unavailable values remain hidden.')).toBeTruthy();
 expect(within(screen.getByRole('table',{name:'Public positions · lifetime basis'})).getByText('$2.50')).toBeTruthy();
 fireEvent.mouseDown(screen.getByRole('tab',{name:'Activity'}),{button:0,ctrlKey:false});
 const activityTable=screen.getByRole('table',{name:'Public wallet activity · lifetime'});
 expect(within(activityTable).getAllByText('Unavailable')).toHaveLength(2);
 expect(within(activityTable).queryByText('$0.00')).toBeNull();
 expect(within(activityTable).queryByText('$1.50')).toBeNull();
 expect(screen.getByText(/Financial observation UTC/)).toBeTruthy();
 expect(screen.queryByText(/verified block.*2023-11-14/i)).toBeNull();
});

test('wrong_or_available_missing_activity_authority_still_refuses_the_entire_snapshot',()=>{
 const data=financial(),activity=data.activity.rows[0] as AnalyticsActivityRow;
 const view=render(<WalletProfile {...props} financial={{...data,activity:{...data.activity,rows:[{...activity,authority:OTHER,availability:'unavailable',unknown_reasons:['history_gap']}]}}}/>);
 expect(screen.getByText('Public financial snapshot changed. Refresh public data.')).toBeTruthy();
 expect(screen.queryByRole('table')).toBeNull();
 view.rerender(<WalletProfile {...props} financial={{...data,activity:{...data.activity,rows:[{...activity,authority:null}]}}}/>);
 expect(screen.getByText('Public financial snapshot changed. Refresh public data.')).toBeTruthy();
 expect(screen.queryByRole('table')).toBeNull();
});

test('incomplete_root_proof_never_promotes_available_rows_to_financial_claims',()=>{
 const data=financial();
 const unproved=Object.fromEntries(Object.entries(data).map(([view,collection])=>[view,{...collection,page:{...collection.page,coverage:{...collection.page.coverage,source:'accounting_projection',origin_admitted:false}}}])) as WalletProfileFinancial;
 render(<WalletProfile {...props} financial={unproved}/>);
 expect(screen.getByText('Public financial data is partial. Unavailable values remain hidden.')).toBeTruthy();
 expect(screen.queryByText('+$1.00')).toBeNull();
 expect(screen.queryByText('$2.50')).toBeNull();
 expect(screen.queryByText('2,000 tokens')).toBeNull();
 expect(screen.queryByText(/coverage complete/)).toBeNull();
});

test('unavailable_wallet_lists_show_no_zero_counts_and_no_empty_claims',()=>{
 // Control: an unavailable, incomplete snapshot with zero rows is not "0 positions" and not "no positions".
 const data=financial();
 const unavailable=Object.fromEntries(Object.entries(data).map(([view,collection])=>[view,{rows:[],page:{...collection.page,availability:'unavailable',rows:[],total_rows:'0',coverage:{...collection.page.coverage,complete:false,unknown_reasons:['history_gap']}}}])) as unknown as WalletProfileFinancial;
 render(<WalletProfile {...props} financial={unavailable}/>);
 expect(screen.getByText('Public financial data is partial. Unavailable values remain hidden.')).toBeTruthy();
 expect(screen.getAllByRole('tab').map(tab=>tab.textContent)).toEqual(['Open positions','History','Activity']);
 expect(screen.queryByText('No public positions in this snapshot.')).toBeNull();
 expect(screen.getByText('Public positions unavailable.')).toBeTruthy();
 fireEvent.mouseDown(screen.getByRole('tab',{name:'History'}),{button:0,ctrlKey:false});
 expect(screen.queryByText('No completed positions in this period.')).toBeNull();
 expect(screen.getByText('Completed positions unavailable.')).toBeTruthy();
 fireEvent.mouseDown(screen.getByRole('tab',{name:'Activity'}),{button:0,ctrlKey:false});
 expect(screen.queryByText('No public wallet activity in this snapshot.')).toBeNull();
 expect(screen.getByText('Public wallet activity unavailable.')).toBeTruthy();
});

test('open_position_count_requires_root_proof',()=>{
 const data=financial(),view=render(<WalletProfile {...props} financial={data}/>);
 const group=()=>screen.getByRole('group',{name:'Open positions · not settled'});
 expect(within(group()).getByText('1',{selector:'dd'})).toBeTruthy();
 const unproved=Object.fromEntries(Object.entries(data).map(([name,collection])=>[name,{...collection,page:{...collection.page,coverage:{...collection.page.coverage,source:'accounting_projection',origin_admitted:false}}}])) as WalletProfileFinancial;
 view.rerender(<WalletProfile {...props} financial={unproved}/>);
 expect(within(group()).getByText('Unavailable',{selector:'dd'})).toBeTruthy();
 expect(within(group()).queryByText('1',{selector:'dd'})).toBeNull();
});

test.each(['local-rehearsal','devnet'] as const)('completed_exact_money_preserves_admitted_display_mode_%s',mode=>{
 render(<WalletProfile {...props} financial={financial()} demoMode={mode}/>);openHistory();
 const history=screen.getByRole('table',{name:'Completed positions'});
 expect(within(history).getByText('Profit',{selector:'dt'}).nextElementSibling).toHaveProperty('textContent',`1.000000 tUSDC · ${mode==='local-rehearsal'?'local rehearsal':'devnet'}`);
});

// FP-060 step 6: the real-route profile reads tokens (1 share = 1,000 tokens, prices USDC / 1K tokens), ROI only for RESOLVED,
// the VOID refund disclosure stays, and no MODEL label, fictional trader or Follow reaches it.
test('fp060_step6_real_profile_reads_tokens_resolved_roi_void_disclosure_and_no_model_labels',()=>{
 const data=financial(),voided:AnalyticsResultRow={...resultRow(),market_id:'e'.repeat(64),status:'void',gross_micro:'3000000',profit_micro:'0',roi:null,result_multiple:null,winnings_micro:'0',cashback_micro:'0',entitlement_micro:'0',refund_micro:'3000000',claimable_micro:'3000000'};
 const ui=render(<WalletProfile {...props} financial={{...data,history:{...data.history,rows:[resultRow(),voided]}}}/>);
 const positions=screen.getByRole('table',{name:'Public positions · lifetime basis'});
 expect(within(positions).getByRole('columnheader',{name:/^Tokens$/})).toBeTruthy();
 expect(within(positions).getByRole('columnheader',{name:/Avg entry USDC \/ 1K tokens/})).toBeTruthy();
 expect(within(positions).getByText('2,000 tokens').getAttribute('title')).toBe('Exact 2,000 tokens');
 expect(screen.getByText('VOID refunds')).toBeTruthy();expect(screen.getByText('· excluded from ROI')).toBeTruthy();
 openHistory();const voidRow=within(screen.getByRole('table',{name:'Completed positions'})).getByText('Cancelled · refund').closest('tr')!;
 expect(voidRow.textContent).not.toMatch(/%|×/);
 fireEvent.mouseDown(screen.getByRole('tab',{name:/^Activity/}),{button:0,ctrlKey:false});
 const activity=screen.getByRole('table',{name:'Public wallet activity · lifetime'});
 expect(within(activity).getByRole('columnheader',{name:'Tokens'})).toBeTruthy();expect(within(activity).getByText('2,000')).toBeTruthy();
 expect(ui.container.textContent).not.toMatch(/\bshares?\b|USDC\/share|MODEL|PROTOTYPE|fictional|Follow/i);
});

// DECISIONS 2026-10-09 FP-029: finalized on-chain holdings and activity are public without opt-in; the X link shows only
// with consent (the public profile carries x_link only then); pending/unknown financial pages are never shown.
test('fp060_step6_privacy_public_chain_without_opt_in_x_only_with_consent_pending_never_public',()=>{
 const data=financial(),ui=render(<WalletProfile {...props} metadataState="absent" financial={data}/>);
 expect(screen.getByRole('table',{name:'Public positions · lifetime basis'})).toBeTruthy();
 expect(screen.queryByRole('link',{name:/on X$/})).toBeNull();
 ui.rerender(<WalletProfile {...props} metadataState="available" profile={{wallet:WALLET,display_name:null,version:'2',x_link:null}} financial={data}/>);
 expect(screen.queryByRole('link',{name:/on X$/})).toBeNull();expect(screen.getByRole('table',{name:'Public positions · lifetime basis'})).toBeTruthy();
 const pending=(collection:WalletProfileFinancial['activity'])=>({...collection,page:{...collection.page,commitment:'confirmed'}}) as unknown as WalletProfileFinancial['activity'];
 ui.rerender(<WalletProfile {...props} financial={{...data,activity:pending(data.activity)}}/>);
 expect(screen.getByRole('alert').textContent).toBe('Public financial snapshot changed. Refresh public data.');
 expect(screen.queryByRole('table')).toBeNull();
});
