import {afterEach,expect,test,vi} from 'vitest';
import {act,cleanup,render,screen,within} from '@testing-library/react';
import type {AnalyticsPositionRow} from '@flashpoint/client';
import type {MarketAnalyticsCollection} from '../src/api/market-queries';
import {YourPosition,tickTier} from '../src/purchases/your-position';
afterEach(()=>cleanup());
const Q64=1n<<64n,wallet='wallet-a',outcomes=[{index:0,label:'Yes'},{index:1,label:'No'}] as const;
type OutcomeRow=AnalyticsPositionRow['outcomes'][number];
const item=(id:number,sharesHundredths:bigint,gross:bigint,value:bigint|null,extra:Partial<OutcomeRow>={}):OutcomeRow=>({outcome_id:String(id),shares_q64:(sharesHundredths*Q64/100n).toString(),entry_gross_micro:gross.toString(),average_entry:{gross_micro:gross.toString(),shares_q64:(sharesHundredths*Q64/100n).toString()},current_price_q64:Q64.toString(),price_as_of_slot:'42',price_as_of_unix:'0',indicative_curve_value_micro:value===null?null:value.toString(),reference_change_num:value===null?null:(value-gross).toString(),reference_change_den_micro:value===null?null:gross.toString(),availability:'available',unknown_reasons:[],...extra} as OutcomeRow);
const row=(items:OutcomeRow[],extra:Record<string,unknown>={})=>({kind:'position',wallet,market:'m',market_id:'market',terms_hash:'terms',source_id:'0',fixture_id:'0',status:'open',availability:'available',unknown_reasons:[],gross_micro:'0',buy_count:'1',outcomes:items,indicative_availability:'available',indicative_unknown_reasons:[],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null,...extra}) as unknown as AnalyticsPositionRow;
const collection=(rows:AnalyticsPositionRow[],page:Record<string,unknown>={})=>({page:{view:'positions',availability:'available',coverage:{complete:true},binding:{market_id:'market',terms_hash:'terms'},...page},rows}) as unknown as MarketAnalyticsCollection;
const card=()=>screen.getByRole('region',{name:'Your position'});
const cell=(name:string)=>[...card().querySelectorAll('dt')].find(dt=>dt.textContent!.startsWith(name))!.nextElementSibling!.textContent;

test('renders_nothing_without_verified_row_for_this_wallet_and_market',()=>{
 const one=row([item(0,5240n,70_533_000n,96_520_000n)]);
 for(const [positions,who] of [[null,wallet],[collection([one]),null],[collection([one]),'other'],[collection([one],{view:'activity'}),wallet],[collection([one],{availability:'unavailable'}),wallet],[collection([one],{binding:{market_id:'other',terms_hash:'terms'}}),wallet],[collection([row([item(0,5240n,1n,1n)],{availability:'unavailable'})]),wallet],[collection([row([item(0,0n,0n,0n)])]),wallet]] as const){
  const ui=render(<YourPosition positions={positions} wallet={who} outcomes={outcomes}/>);expect(ui.container.innerHTML).toBe('');ui.unmount();
 }
});
test('shows_tokens_avg_entry_indicative_value_and_signed_change_from_exact_units',()=>{
 render(<YourPosition positions={collection([row([item(0,5250n,70_533_000n,96_520_000n)])])} wallet={wallet} outcomes={outcomes}/>);
 expect(cell('Tokens')).toBe('52,500');expect(cell('Avg entry')).toBe('1.343 USDC / 1K tokens');expect(cell('Value')).toBe('96.52 USDC+36.8%');
 expect(within(card()).getByText('est.')).toBeTruthy();expect(within(card()).getByText('Yes').closest('[data-outcome-role]')?.getAttribute('data-outcome-role')).toBe('yes');
 expect(within(card()).getByText('+36.8%').className).toContain('change-positive');expect(card().querySelector('[role=status],[role=alert]')).toBeNull();
});
test('negative_tiny_and_unavailable_changes_are_honest',()=>{
 const ui=render(<YourPosition positions={collection([row([item(1,1000n,10_000_000n,9_860_000n)])])} wallet={wallet} outcomes={outcomes}/>);expect(within(card()).getByText('−1.4%').className).toContain('change-negative');ui.unmount();
 const tiny=render(<YourPosition positions={collection([row([item(0,1000n,10_000_000n,10_000_001n)])])} wallet={wallet} outcomes={outcomes}/>);expect(within(card()).getByText('+<0.1%')).toBeTruthy();tiny.unmount();
 render(<YourPosition positions={collection([row([item(0,1000n,10_000_000n,null,{availability:'unavailable'})])])} wallet={wallet} outcomes={outcomes}/>);expect(cell('Value')).toBe('—');expect(cell('Tokens')).toBe('10,000');
});
test('terminal_rows_never_show_indicative_value_and_multi_outcomes_label_each',()=>{
 const ui=render(<YourPosition positions={collection([row([item(0,1000n,10_000_000n,12_000_000n)],{status:'resolved'})])} wallet={wallet} outcomes={outcomes}/>);expect(cell('Value')).toBe('—');ui.unmount();
 const three=[{index:0,label:'North'},{index:1,label:'River'},{index:2,label:'No goal'}];
 render(<YourPosition positions={collection([row([item(0,1000n,10_000_000n,12_000_000n),item(2,500n,5_000_000n,4_000_000n)])])} wallet={wallet} outcomes={three}/>);
 expect(within(card()).getByText('North').closest('[data-outcome-role]')?.getAttribute('data-outcome-role')).toBe('a');expect(within(card()).getByText('No goal').closest('[data-outcome-role]')?.getAttribute('data-outcome-role')).toBe('d');expect(within(card()).getAllByText('Tokens')).toHaveLength(2);
});
const chainWith=(extra:Record<string,unknown>={})=>({terms:{} as never,status:0,contextSlot:1n,epoch:0,genesis:'g',sourceHealthy:true,expiresAt:Date.now()+60_000,economics:{reserveR:50_000_000n,totalGross:0n,buyCount:1n,outcomes:[{r:0n,s:40n*Q64,p:Q64},{r:0n,s:10n*Q64,p:Q64}]},...extra});
test('payout_now_only_with_fresh_healthy_chain_admission_and_open_status',()=>{
 const positions=collection([row([item(0,1000n,10_000_000n,12_000_000n)])]),economics=chainWith().economics;
 const bare=render(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} economics={economics}/>);expect(card().textContent).not.toMatch(/Payout now/i);bare.unmount();
 const shown=render(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={chainWith()} live/>);
 const pay=card().querySelector('.your-position-pay')!;expect(pay.querySelector('b')?.textContent).toBe('≈ 12.50');expect(pay.textContent).toContain('If Yes wins');expect(pay.textContent).toContain('+$2.50 vs entry · ×1.25');expect(pay.querySelector('.your-position-live i')).toBeTruthy();
 expect(pay.textContent).not.toMatch(/Floor|minimum|last 5 min/);expect(pay.querySelector('[title]')?.getAttribute('title')).toMatch(/final payout is set at settlement/);shown.unmount();
 for(const chain of [chainWith({expiresAt:Date.now()-1}),chainWith({sourceHealthy:false}),chainWith({economics:null})]){const ui=render(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={chain as never} live/>);expect(card().querySelector('.your-position-pay')).toBeNull();ui.unmount();}
 const paused=render(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={chainWith({status:1}) as never} live/>);expect(card().querySelector('.your-position-pay b')?.textContent).toBe('≈ 12.50');expect(card().querySelector('.your-position-live i')).toBeNull();paused.unmount();
 render(<YourPosition positions={collection([row([item(0,1000n,10_000_000n,12_000_000n)],{status:'resolved'})])} wallet={wallet} outcomes={outcomes} chain={chainWith() as never} live/>);expect(card().querySelector('.your-position-pay')).toBeNull();
});
test('value_est_is_marked_indicative_and_partial_coverage_is_flagged',()=>{
 render(<YourPosition positions={collection([row([item(0,1000n,10_000_000n,12_000_000n)])],{coverage:{complete:false}})} wallet={wallet} outcomes={outcomes}/>);
 expect(within(card()).getByText(/indicative curve value, not a sellable balance or payout/)).toBeTruthy();expect(within(card()).getByText(/Partial coverage/)).toBeTruthy();
});
test('live_tick_windows_changes_tiers_by_size_and_drops_are_instant_and_neutral',async()=>{
 vi.useFakeTimers();try{
  const positions=collection([row([item(0,1000n,10_000_000n,12_000_000n)])]),at=(reserveR:bigint,extra:Record<string,unknown>={})=>chainWith({economics:{...chainWith().economics,reserveR},...extra}) as never;
  const ui=render(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={at(50_000_000n)} live/>);const value=()=>card().querySelector('.your-position-pay b')!.textContent;
  ui.rerender(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={at(51_000_000n)} live/>);ui.rerender(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={at(52_000_000n)} live/>);
  expect(value()).toBe('≈ 12.50');await act(async()=>{vi.advanceTimersByTime(4000);});
  expect(value()).toBe('≈ 13.00');expect(card().querySelector('.your-position-pay')?.getAttribute('data-fx')).toBe('t3');expect(card().querySelectorAll('.your-position-sparks i').length).toBeLessThanOrEqual(10);expect(card().querySelector('.your-position-chip-fx')?.textContent).toBe('+0.50');
  ui.rerender(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={at(48_000_000n)} live/>);expect(value()).toBe('≈ 12.00');expect(card().querySelector('.your-position-pay')?.getAttribute('data-fx')).toBe('down');expect(card().querySelector('.your-position-chip-fx')?.textContent).toBe('−1.00');
  ui.rerender(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={at(60_000_000n,{status:1})} live/>);expect(value()).toBe('≈ 15.00');expect(card().querySelector('.your-position-pay')?.getAttribute('data-fx')).toBeNull();
 }finally{vi.useRealTimers();}
});
test('tick_tiers_follow_relative_change_and_burst_cooldown',()=>{
 expect(tickTier(100_000n,100_100n,null,0)).toBe('t0');expect(tickTier(100_000n,100_200n,null,0)).toBe('t1');expect(tickTier(100_000n,101_000n,null,0)).toBe('t2');expect(tickTier(100_000n,103_000n,null,0)).toBe('t3');
 expect(tickTier(100_000n,103_000n,0,19_999)).toBe('t2');expect(tickTier(100_000n,103_000n,0,20_000)).toBe('t3');expect(tickTier(100_000n,99_000n,null,0)).toBe('down');
});
test('own_confirmed_purchase_celebrates_once_per_id_with_added_chip',()=>{
 const positions=collection([row([item(0,1000n,10_000_000n,12_000_000n)])]);
 const ui=render(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={chainWith() as never} live confirmedPurchase={{id:'buy-1',outcome:0,addedMicro:36_870_000n}}/>);
 expect(card().querySelector('.your-position-pay')?.getAttribute('data-fx')).toBe('buy');expect(card().querySelector('.your-position-chip-fx')?.textContent).toBe('+36.87 added');
 const chipNode=card().querySelector('.your-position-chip-fx');ui.rerender(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={chainWith() as never} live confirmedPurchase={{id:'buy-1',outcome:0,addedMicro:36_870_000n}}/>);expect(card().querySelector('.your-position-chip-fx')).toBe(chipNode);expect(card().querySelectorAll('.your-position-chip-fx')).toHaveLength(1);
});

test('multi_outcome_holding_compares_payout_with_whole_position_gross',()=>{
 // 20 Yes (entry 27.10) + 20 No (entry 21.00): if Yes wins at 50.00 the wallet result is +1.90, not +22.90.
 const two=row([item(0,2000n,27_100_000n,30_000_000n),item(1,2000n,21_000_000n,20_000_000n)],{gross_micro:'48100000'});
 const chain=chainWith({economics:{reserveR:100_000_000n,totalGross:0n,buyCount:2n,outcomes:[{r:0n,s:40n*Q64,p:Q64},{r:0n,s:40n*Q64,p:Q64}]}}) as never;
 render(<YourPosition positions={collection([two])} wallet={wallet} outcomes={outcomes} chain={chain} live/>);
 const subs=[...card().querySelectorAll('.your-position-pay-sub')].map(node=>node.textContent);
 expect(subs).toEqual(['+$1.90 vs total entry · ×1.04','+$1.90 vs total entry · ×1.04']);expect(card().textContent).not.toMatch(/\+22\.90|vs entry ·/);
});
test('market_level_terminal_overrides_open_rows',()=>{
 render(<YourPosition positions={collection([row([item(0,1000n,10_000_000n,12_000_000n)])])} wallet={wallet} outcomes={outcomes} chain={chainWith() as never} live terminal/>);
 expect(cell('Value')).toBe('—');expect(card().querySelector('.your-position-change')).toBeNull();expect(card().querySelector('.your-position-pay')).toBeNull();expect(cell('Tokens')).toBe('10,000');
});
test('position_celebration_never_replays_after_remount',()=>{
 const positions=collection([row([item(0,1000n,10_000_000n,12_000_000n)])]);
 const first=render(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={chainWith() as never} live confirmedPurchase={{id:'remount-p',outcome:0,addedMicro:1_000_000n}}/>);expect(card().querySelector('.your-position-pay')?.getAttribute('data-fx')).toBe('buy');first.unmount();
 render(<YourPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={chainWith() as never} live confirmedPurchase={{id:'remount-p',outcome:0,addedMicro:1_000_000n}}/>);expect(card().querySelector('.your-position-pay')?.getAttribute('data-fx')).toBeNull();
});
