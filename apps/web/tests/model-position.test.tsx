import {afterEach,expect,test,vi} from 'vitest';
import {act,cleanup,render,screen} from '@testing-library/react';
import type {AnalyticsPositionRow,ImmutableTerms} from '@flashpoint/client';
import type {MarketAnalyticsCollection} from '../src/api/market-queries';
import type {ChainAdmission} from '../src/markets/market-model';
import type {TimeSnapshot} from '../src/markets/time-control';
import {modelPerShare} from '../src/purchases/model-position';
import {YourPosition,modelSettlement} from '../src/purchases/your-position';
import type {YourPositionModel} from '../src/purchases/model-ticket';

afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();});
const Q=1n<<64n,A='a'.repeat(64),B='b'.repeat(64),wallet='MODEL-WALLET',outcomes=[{index:0,label:'Yes'},{index:1,label:'No'}];
function source(){
 let snapshot:TimeSnapshot={minute:41,sub:null,committed:{minute:41,sub:null},period:'first_half',score:[1,0],varActive:false,dragging:false,playing:false,follow:true,held:false,speed:1,selectedMarketId:A,projectionSeq:'1'};
 const listeners=new Set<()=>void>(),control={subscribe:(listener:()=>void)=>{listeners.add(listener);return()=>{listeners.delete(listener);};},getSnapshot:()=>snapshot,getEntries:()=>({revision:0,entries:[]}),resetEntries:()=>{}};
 return {control,emit:(patch:Partial<TimeSnapshot>)=>{snapshot={...snapshot,...patch};for(const listener of listeners)listener();}};
}
function position(extra:Record<string,unknown>={}):AnalyticsPositionRow {
 return {kind:'position',wallet,market_id:A,terms_hash:B,status:'open',availability:'available',gross_micro:'10000000',buy_count:'1',outcomes:[{outcome_id:'0',shares_q64:(10n*Q).toString(),entry_gross_micro:'10000000',average_entry:{gross_micro:'10000000',shares_q64:(10n*Q).toString()},availability:'available',indicative_curve_value_micro:'12000000'}],indicative_availability:'available',indicative_curve_value_micro:'12000000',winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,result_multiple:null,refund_micro:null,...extra} as unknown as AnalyticsPositionRow;
}
function fixture(){
 const fake=source(),model:YourPositionModel={source:fake.control,committed:{minute:41,sub:null},stateKey:'41#0',dragging:false,playing:false,held:false,atLabel:'41′',entries:[{id:'entry',outcome:0,grossMicro:10000000n,sharesQ64:10n*Q,curvePriceQ64:Q,minuteLabel:'30′',active:true}],totalEntries:1,invalid:false,winningLabel:'Yes',resetDisabled:false,onReset:()=>{},payoutDelta5:new Map([[0,1_230_000n]])};
 const collection=(row:AnalyticsPositionRow):MarketAnalyticsCollection=>({page:{view:'positions',availability:'available',binding:{market_id:A,terms_hash:B},coverage:{complete:true}} as MarketAnalyticsCollection['page'],rows:[row]});
 const chain:ChainAdmission={terms:{marketId:A,termsHash:B} as ImmutableTerms,status:0,contextSlot:1n,epoch:1,genesis:'MODEL',sourceHealthy:true,expiresAt:Infinity,modelStateKey:'41#0',economics:{reserveR:50000000n,totalGross:0n,buyCount:1n,outcomes:[{r:0n,s:40n*Q,p:Q},{r:0n,s:10n*Q,p:Q}]}};
 return {fake,model,collection,chain,props:{positions:collection(position()),wallet,outcomes,chain,model}};
}
test('model_card_uses_exact_payout_value_and_engine_owned_positive_five_minute_delta',()=>{
 const {props}=fixture(),ui=render(<YourPosition {...props}/>);/* operator 2026-10-14 round 3: "$" amounts and roiDisplay (≤ +100% as percent). */expect(ui.container.querySelector('.your-position-pay b')!.textContent).toBe('≈ $12.50');expect(ui.container.textContent).toContain('+$2.50 · +25%');expect(ui.container.textContent).not.toContain('Value est.');expect(ui.container.textContent).toContain('If Yes wins now');expect(ui.container.textContent).toContain('▲ +$1.23 in 5′');/* operator 2026-10-14 round 2: the holdings line moved into the "Your buys" list (per-buy rows + cost-weighted total); the foot keeps Reset. */expect(ui.container.querySelector('.your-position-model-foot')!.textContent).toBe('Reset');/* operator 2026-10-14 round 4: Total row carries tokens (×1,000), Token/1$, P&L now and ROI; no avg line */expect(ui.container.querySelector('.your-position-buys-total')!.textContent).toBe('Total$10.0010,0001,000+$2.50+25%');expect(ui.container.querySelector('.your-position-buys-avg')).toBeNull();expect(ui.container.textContent!.match(/MODEL/g)).toHaveLength(1);expect(ui.container.querySelector('.your-position-live i')).toBeNull();
});
test('model_negative_or_missing_five_minute_delta_is_hidden_and_ordinary_scrub_is_instant',()=>{
 const {props,chain,model}=fixture(),ui=render(<YourPosition {...props} model={{...model,payoutDelta5:new Map([[0,-1n]])}}/>);expect(ui.container.querySelector('.your-position-delta5')).toBeNull();ui.rerender(<YourPosition {...props} chain={{...chain,economics:{...chain.economics!,reserveR:60000000n}}} model={{...model,payoutDelta5:undefined}}/>);expect(ui.container.querySelector('.your-position-pay b')!.textContent).toBe('≈ $15.00');expect(ui.container.querySelector('.your-position-pay')!.hasAttribute('data-fx')).toBe(false);
});
test('model_position_refuses_row_share_gross_identity_or_terminal_mismatch',()=>{
 const {props,collection}=fixture();for(const row of [position({gross_micro:'9999999'}),position({outcomes:[{outcome_id:'0',shares_q64:(9n*Q).toString()}]}),position({terms_hash:'c'.repeat(64)}),position({availability:'unavailable'}),position({status:'resolved'})]){const ui=render(<YourPosition {...props} positions={collection(row)}/>);expect(ui.container.textContent).toContain('Updating position');expect(ui.container.querySelector('.your-position-pay,.your-position-result')).toBeNull();ui.unmount();}
});
test('model_settlement_exact_entitlement_profit_ratio_and_refund_controls',()=>{
 const good=position({status:'resolved',winnings_micro:'20000000',cashback_micro:'100000',entitlement_micro:'20100000',profit_micro:'10100000',result_multiple:{numerator:'20100000',denominator:'10000000'}});
 expect(modelSettlement(good)).toEqual({kind:'won',amountMicro:20100000n,grossMicro:10000000n,profitMicro:10100000n,multiple:'×2.01'});
 for(const change of [{entitlement_micro:'20099999'},{profit_micro:'10000000'},{cashback_micro:null},{gross_micro:'0'},{winnings_micro:'-1'},{result_multiple:{numerator:'20100001',denominator:'10000000'}}])expect(modelSettlement({...good,...change} as AnalyticsPositionRow)).toBeNull();
 const lost={...good,winnings_micro:'0',cashback_micro:'0',entitlement_micro:'0',profit_micro:'-10000000',result_multiple:{numerator:'0',denominator:'10000000'}};expect(modelSettlement(lost)!.kind).toBe('lost');
 const refund=position({status:'void',refund_micro:'10000000',profit_micro:'0',result_multiple:null});expect(modelSettlement(refund)!.kind).toBe('void');expect(modelSettlement({...refund,refund_micro:'9999999'})).toBeNull();
});
test('model_terminal_card_uses_won_lost_refund_without_indicative_value_or_claim',()=>{
 const {props,collection}=fixture(),resolved=position({status:'resolved',winnings_micro:'20000000',cashback_micro:'0',entitlement_micro:'20000000',profit_micro:'10000000',result_multiple:{numerator:'20000000',denominator:'10000000'}}),ui=render(<YourPosition {...props} terminal positions={collection(resolved)}/>);
 expect(ui.container.querySelector('[data-result=won][data-phase=final]')).toBeTruthy();/* operator 2026-10-14 round 3: badge "You won", P&L + ROI row, "Payout $X · final". */expect(ui.container.querySelector('.your-position-badge')!.textContent).toBe('You won');expect(ui.container.textContent).toContain('Yes won');expect(ui.container.querySelector('.your-position-result-figure')!.textContent).toBe('+$10.00+100%');expect(ui.container.querySelector('.your-position-result-sub')!.textContent).toBe('Payout $20.00 · final');expect(ui.container.textContent).not.toContain('Your position · MODEL');expect(ui.container.textContent).not.toMatch(/If Yes wins|payout now|≈/);expect(ui.container.textContent).not.toContain('Value est.');expect(ui.container.querySelector('.your-position-pay')).toBeNull();
 ui.rerender(<YourPosition {...props} terminal positions={collection(position({status:'void',refund_micro:'10000000',profit_micro:'0'}))}/>);expect(ui.container.querySelector('[data-result=void]')!.textContent).toContain('Refunded');
});
test('model_terminal_card_rounds_golden_cents_and_retains_exact_micro_tooltip',()=>{
 const {props,model,collection,fake}=fixture();fake.emit({minute:45,sub:'post',committed:{minute:45,sub:'post'},period:'half_time',score:[1,1]});
 const row=position({status:'resolved',gross_micro:'25000000',outcomes:[{outcome_id:'0',shares_q64:(10n*Q).toString(),entry_gross_micro:'25000000',average_entry:{gross_micro:'25000000',shares_q64:(10n*Q).toString()},availability:'available'}],winnings_micro:'57535165',cashback_micro:'0',entitlement_micro:'57535165',profit_micro:'32535165',result_multiple:{numerator:'57535165',denominator:'25000000'}});
 const ui=render(<YourPosition {...props} terminal positions={collection(row)} model={{...model,atLabel:'45′',committed:{minute:45,sub:'post'},stateKey:'45post#0',entries:model.entries.map(entry=>({...entry,grossMicro:25000000n}))}}/>);
 // operator 2026-10-14 round 3: P&L big with "$", ROI > +100% shown as the payout multiple, payout below.
 expect(ui.container.querySelector('.your-position-result-figure b')!.textContent).toBe('+$32.54');
 expect(ui.container.querySelector('.your-position-roi')!.textContent).toBe('×2.30');
 expect(ui.container.querySelector('.your-position-result-sub')!.textContent).toBe('Payout $57.54 · final');
 expect(ui.container.querySelector('.your-position-result-figure')!.getAttribute('title')).toBe('Exact $57.535165 TEST USDC');
 expect(modelSettlement(row)!.amountMicro).toBe(57535165n);
});
test('model_behind_leaf_hides_all_committed_ahead_numbers_and_results_in_closed_details',()=>{
 const {props,fake}=fixture(),ui=render(<YourPosition {...props}/>);act(()=>fake.emit({minute:10,dragging:true}));expect(screen.getByText('Release to update')).toBeTruthy();expect(ui.container.innerHTML).not.toMatch(/12\.50|12\.00|10\.00|USDC\/share|Winner|data-result/);expect(ui.container.querySelector('.your-position-pay')).toBeNull();
 act(()=>fake.emit({minute:41,committed:{minute:41,sub:null},tick:4,dragging:true}));expect(screen.getByText('Release to update')).toBeTruthy();expect(ui.container.querySelector('.your-position-pay,.your-position-buys-table')).toBeNull();
});
test('model_only_play_forward_top_tier_sparks_and_reduced_motion_suppresses_fx',()=>{
 const {props,chain,model}=fixture(),ui=render(<YourPosition {...props}/>);ui.rerender(<YourPosition {...props} model={{...model,stateKey:'42#0',committed:{minute:42,sub:null},playing:true}} chain={{...chain,economics:{...chain.economics!,reserveR:60000000n}}}/>);expect(ui.container.querySelector('.your-position-pay')!.getAttribute('data-fx')).toBe('t3');expect(ui.container.querySelectorAll('.your-position-sparks i')).toHaveLength(8);
 ui.rerender(<YourPosition {...props} model={{...model,stateKey:'42#0',dragging:true}}/>);expect(ui.container.querySelector('.your-position-pay')!.hasAttribute('data-fx')).toBe(false);ui.unmount();
 vi.stubGlobal('matchMedia',()=>({matches:true,addEventListener:()=>{},removeEventListener:()=>{}}));const reduced=render(<YourPosition {...props}/>);reduced.rerender(<YourPosition {...props} model={{...model,stateKey:'42#0',committed:{minute:42,sub:null},playing:true}} chain={{...chain,economics:{...chain.economics!,reserveR:60000000n}}}/>);expect(reduced.container.querySelector('.your-position-pay')!.hasAttribute('data-fx')).toBe(false);expect(reduced.container.querySelector('.your-position-sparks')).toBeNull();
});

// operator 2026-10-14 round 2 (4a): three $25 Yes buys — engine probe eq-arg-h1 at 29′/33′/37′ filled 43.7641/28.8227/18.3671 shares (4 dp).
test('model_buys_list_rows_and_cost_weighted_average',()=>{
 const {props,model}=fixture(),shares=[437_641n,288_227n,183_671n].map(tenThousandths=>tenThousandths*Q/10_000n);
 const entries=[['a','29′',shares[0]!],['b','33′',shares[1]!],['c','37′',shares[2]!]].map(([id,minuteLabel,sharesQ64])=>({id:id as string,outcome:0,grossMicro:25_000_000n,sharesQ64:sharesQ64 as bigint,curvePriceQ64:Q,minuteLabel:minuteLabel as string,active:true}));
 const total=shares.reduce((sum,item)=>sum+item,0n),row=position({gross_micro:'75000000',outcomes:[{outcome_id:'0',shares_q64:total.toString()}]} as Partial<AnalyticsPositionRow>);
 const ui=render(<YourPosition {...props} positions={fixture().collection(row)} model={{...model,entries:[...entries,{id:'d',outcome:0,grossMicro:5_000_000n,sharesQ64:null,curvePriceQ64:null,minuteLabel:'44′',active:false}]}}/>);
 // operator 2026-10-14 round 4: Min | Side | Paid | Tokens | Token/1$ | P&L now | ROI; tokens = shares × 1,000; no "share" wording.
 const cells=(tr:Element)=>[...tr.children].map(cell=>cell.textContent);
 expect(cells(ui.container.querySelector('.your-position-buys-table thead tr')!)).toEqual(['Min','Side','Paid','Tokens','Token/1$','P&L now','ROI']);
 const rows=[...ui.container.querySelectorAll('.your-position-buys-table tbody tr')].map(cells);
 // The fixture pool (S = 40 shares) cannot pay 90.95 shares, so the if-wins-now P&L is an honest dash.
 expect(rows).toEqual([['29′','Yes','$25.00','43,764','1,751','—','—'],['33′','Yes','$25.00','28,823','1,153','—','—'],['37′','Yes','$25.00','18,367','735','—','—'],['44′','Buy · not filled yet']]);
 expect([...ui.container.querySelectorAll('.your-position-buys-table tbody tr[data-state=filled]')].every(tr=>tr.getAttribute('data-outcome-role')==='yes')).toBe(true);
 expect(ui.container.querySelector('.your-position-buys-table tbody tr[data-state=ghost]')?.hasAttribute('data-outcome-role')).toBe(false);
 expect(ui.container.querySelector('.your-position-buys-table tbody')!.textContent).not.toMatch(/paid|shares/);
 // Σpaid ÷ Σshares (75 ÷ 90.89…), not the mean of the three entry prices (0.933).
 const avg=Number(75_000_000n*Q*1000n/(total*1_000_000n))/1000;expect(avg).toBeLessThan(0.84);
 expect(modelPerShare(75_000_000n,total)).toBe('0.825');expect(cells(ui.container.querySelector('.your-position-buys-total')!)).toEqual(['Total','','$75.00','90,954','1,213','—','—']);
 expect(ui.container.querySelector('.your-position-buys-avg')).toBeNull();expect(ui.container.querySelector('.your-position')!.textContent).not.toMatch(/share/i);
 expect(ui.container.querySelector('.your-position-buys-ghosts')!.textContent).toBe('+1 not filled yet at this minute');
 expect(ui.container.innerHTML).not.toMatch(/USDC\/share|curve price/);
});
test('future MODEL buy row keeps only minute and type when future side or money changes',()=>{
 const {props,model}=fixture(),past=model.entries[0]!,future={id:'future',outcome:0,grossMicro:5_000_000n,sharesQ64:null,curvePriceQ64:null,minuteLabel:'44′',active:false};
 const ui=render(<YourPosition {...props} model={{...model,entries:[past,future],totalEntries:2}}/>),row=()=>ui.container.querySelector('.your-position-buys-table tbody tr[data-state=ghost]')!;
 const baseline=row().outerHTML,pastRow=ui.container.querySelector('.your-position-buys-table tbody tr[data-state=filled]')!.outerHTML,total=ui.container.querySelector('.your-position-buys-total')!.outerHTML;
 expect(row().textContent).toBe('44′Buy · not filled yet');expect(row().hasAttribute('title')).toBe(false);expect(row().hasAttribute('data-outcome-role')).toBe(false);
 ui.rerender(<YourPosition {...props} model={{...model,entries:[past,{...future,outcome:1,grossMicro:99_000_000n,sharesQ64:9n*Q,curvePriceQ64:3n*Q}],totalEntries:2}}/>);
 expect(row().outerHTML).toBe(baseline);expect(ui.container.querySelector('.your-position-buys-table tbody tr[data-state=filled]')!.outerHTML).toBe(pastRow);expect(ui.container.querySelector('.your-position-buys-total')!.outerHTML).toBe(total);
});
// operator 2026-10-14 round 2 (5): "settles at HT/FT" only while decided-but-unsettled; no hard-coded HT; settled reads "final".
test('model_decided_copy_names_the_settle_period_only_before_settlement',()=>{
 const {props,model,chain}=fixture(),paused={...chain,status:1} as ChainAdmission;
 const ui=render(<YourPosition {...props} chain={paused} model={{...model,answerIndex:0,settleLabel:'FT'}}/>);
 /* operator 2026-10-14 round 3 */expect(ui.container.querySelector('.your-position-result[data-phase=pending] .your-position-result-sub')!.textContent).toBe('Payout $12.50 · settles at FT');
 ui.rerender(<YourPosition {...props} chain={paused} model={{...model,answerIndex:0,settleLabel:null}}/>);
 expect(ui.container.querySelector('.your-position-result[data-phase=pending]')!.textContent).toContain('· awaiting settlement');expect(ui.container.textContent).not.toMatch(/settles at/);
});

// operator 2026-10-14 round 3: one ROI display rule (percent up to +100%, payout multiple above, losses as percent).
test('roi_display_percent_multiple_and_loss_rule',async()=>{
 const {roiDisplay,settledSummary,summaryTone}=await import('../src/display/roi-display');
 expect(roiDisplay(16_750_000n,25_000_000n)).toEqual({text:'+67%',tone:'pos'});
 expect(roiDisplay(75_000_000n,75_000_000n)).toEqual({text:'+100%',tone:'pos'});
 expect(roiDisplay(279_300_000n,75_000_000n)).toEqual({text:'×4.72',tone:'pos'});
 expect(roiDisplay(267_390_000n,75_000_000n).text).toBe('×4.57');
 expect(roiDisplay(9_975_000_000n,1_000_000_000n).text).toBe('×11.0');expect(roiDisplay(8_994_000n,1_000_000n).text).toBe('×9.99');
 expect(roiDisplay(11_000_000n,1_000_000n).text).toBe('×12.0');
 expect(roiDisplay(-25_000_000n,25_000_000n)).toEqual({text:'−100%',tone:'neg'});
 expect(roiDisplay(-10_000_000n,25_000_000n)).toEqual({text:'−40%',tone:'neg'});
 expect(roiDisplay(0n,25_000_000n)).toEqual({text:'0%',tone:'flat'});
 expect(roiDisplay(5n,25_000_000n).text).toBe('+<1%');
 expect(roiDisplay(1n,0n)).toEqual({text:'—',tone:'flat'});
 expect(settledSummary({kind:'won',amountMicro:354_300_000n,grossMicro:75_000_000n,profitMicro:279_300_000n})).toBe('You won +$279.30 · ×4.72');
 expect(settledSummary({kind:'lost',amountMicro:0n,grossMicro:25_000_000n,profitMicro:-25_000_000n})).toBe('You lost −$25.00 · −100%');
 expect(settledSummary({kind:'void',amountMicro:25_000_000n,grossMicro:25_000_000n,profitMicro:null})).toBe('Refunded $25.00');
 expect(summaryTone('You won +$1.00 · +4%')).toBe('pos');expect(summaryTone('You lost −$1.00 · −4%')).toBe('neg');expect(summaryTone('Refunded $1.00')).toBe('flat');
});
// operator 2026-10-14 round 4: tokens = shares × 1,000; per-row and per-side P&L/ROI; overall Total when both sides; bare minutes.
function twoSides(){
 const base=fixture(),entries=[{id:'a',outcome:0,grossMicro:10_000_000n,sharesQ64:10n*Q,curvePriceQ64:Q,minuteLabel:'30′',active:true},{id:'b',outcome:1,grossMicro:5_000_000n,sharesQ64:2n*Q,curvePriceQ64:Q,minuteLabel:'38′ (before)',active:true}];
 const row=position({gross_micro:'15000000',outcomes:[{outcome_id:'0',shares_q64:(10n*Q).toString()},{outcome_id:'1',shares_q64:(2n*Q).toString()}]} as Partial<AnalyticsPositionRow>);
 return {...base,positions:base.collection(row),model:{...base.model,entries}};
}
const tableRows=(root:Element,selector:string)=>[...root.querySelectorAll(selector)].map(tr=>[...tr.children].map(cell=>cell.textContent));
test('model_buys_round4_open_rows_and_totals_show_tokens_pnl_now_and_roi',()=>{
 const {props,positions,model}=twoSides(),ui=render(<YourPosition {...props} positions={positions} model={model}/>);
 expect(tableRows(ui.container,'.your-position-buys-table thead tr')).toEqual([['Min','Side','Paid','Tokens','Token/1$','P&L now','ROI']]);
 // R = $50, S(Yes) = 40, S(No) = 10: Yes 10 shares → $12.50 (+25%), No 2 shares → $10.00 (+100%).
 expect(tableRows(ui.container,'.your-position-buys-table tbody tr')).toEqual([['30′','Yes','$10.00','10,000','1,000','+$2.50','+25%'],['38′','No','$5.00','2,000','400','+$5.00','+100%']]);
 // Only one side can win: the overall "now" P&L is an honest dash, never the sum of two exclusive scenarios.
 expect(tableRows(ui.container,'.your-position-buys-table tfoot tr')).toEqual([['Total','Yes','$10.00','10,000','1,000','+$2.50','+25%'],['Total','No','$5.00','2,000','400','+$5.00','+100%'],['Total','All','$15.00','12,000','800','—','—']]);
 expect(ui.container.querySelector('.your-position-buys-table tbody .your-position-buy-pnl')!.getAttribute('data-tone')).toBe('pos');
 expect(ui.container.innerHTML).not.toMatch(/\(before\)/);expect(ui.container.querySelector('.your-position')!.textContent).not.toMatch(/share/i);
});
test('model_buys_round4_decided_rows_pay_winner_and_zero_loser_with_overall_total',()=>{
 const {props,positions,model,chain}=twoSides(),paused={...chain,status:1} as ChainAdmission;
 const ui=render(<YourPosition {...props} positions={positions} chain={paused} model={{...model,answerIndex:0,settleLabel:'FT'}}/>);
 expect(tableRows(ui.container,'.your-position-buys-table thead tr')[0]![5]).toBe('P&L');
 expect(tableRows(ui.container,'.your-position-buys-table tbody tr')).toEqual([['30′','Yes','$10.00','10,000','1,000','+$2.50','+25%'],['38′','No','$5.00','2,000','400','−$5.00','−100%']]);
 // Overall = frozen payout $12.50 − paid $15.00 = −$2.50, −17% (half-up of 16.67%).
 expect(tableRows(ui.container,'.your-position-buys-table tfoot tr')).toEqual([['Total','Yes','$10.00','10,000','1,000','+$2.50','+25%'],['Total','No','$5.00','2,000','400','−$5.00','−100%'],['Total','All','$15.00','12,000','800','−$2.50','−17%']]);
 const losing=ui.container.querySelectorAll('.your-position-buys-table tbody tr')[1]!;
 expect(losing.querySelector('.your-position-buy-pnl')!.getAttribute('data-tone')).toBe('neg');expect(losing.querySelector('.your-position-buy-roi')!.getAttribute('data-tone')).toBe('neg');
 expect(ui.container.querySelector('.your-position')!.textContent).not.toMatch(/share|paid ÷/i);
});
