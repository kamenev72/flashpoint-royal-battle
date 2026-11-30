import {afterEach,expect,test} from 'vitest';
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import {MarketResults} from '../src/markets/market-results';
import {MarketAnalyticsTabs} from '../src/markets/market-tabs';
afterEach(()=>cleanup());
const props={status:'resolved',multiples:null,profits:null};
test('model_results_heading_marks_settlement_and_preserves_region_name',()=>{
 render(<MarketResults {...props} evidence="model"/>);expect(screen.getByRole('region',{name:'Market results'})).toBeTruthy();expect(screen.getByRole('heading',{name:'Market resolved · MODEL settlement'})).toBeTruthy();
});
test('model_void_heading_marks_model_and_default_heading_is_unchanged',()=>{
 const ui=render(<MarketResults {...props} status="void" evidence="model"/>);expect(screen.getByRole('heading',{name:'Cancelled · full refund · MODEL'})).toBeTruthy();ui.rerender(<MarketResults {...props} status="void"/>);expect(screen.getByRole('heading',{name:'Cancelled · full refund'})).toBeTruthy();
});
test('model_results_and_tabs_behind_leaf_remove_ahead_winners_and_rows',()=>{
 const listeners=new Set<()=>void>();let dragging=false;
 const source={subscribe:(listener:()=>void)=>{listeners.add(listener);return()=>{listeners.delete(listener);};},getSnapshot:()=>({minute:dragging?10:90,sub:null,committed:{minute:90,sub:null},dragging,playing:false,held:false}) as never,getEntries:()=>({revision:0,entries:[]}),resetEntries:()=>{}};
 const ui=render(<><MarketResults {...props} evidence="model" winningOutcomeLabel="AheadWinner" timeSource={source}/><MarketAnalyticsTabs data={null} outcomes={[{index:0,label:'AheadWinner'}]} outcome={0} status="resolved" winningOutcomeLabel="AheadWinner" timeSource={source} evidence="model"/></>);
 expect(ui.container.textContent).toContain('AheadWinner');act(()=>{dragging=true;for(const listener of listeners)listener();});expect(ui.container.innerHTML).not.toMatch(/AheadWinner|resolved|settlement|Highest multiples|Curve price/);expect(screen.getAllByText('Release to update')).toHaveLength(2);
});

/* operator 2026-10-14 round 3: MODEL podium = top-3 positive-profit multiples among winners, #1 stacks on top; table = winners only in $ with 2 decimals. */
import {within} from '@testing-library/react';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import type {AnalyticsResultRow,MarketAnalyticsSnapshot} from '@flashpoint/client';
import {modelMultiple,modelRoi,modelUsd} from '../src/markets/market-results';
const market='1'.repeat(32),marketId='a'.repeat(64),terms='b'.repeat(64);
function entry(wallet:string,gross:string,entitlement:string):AnalyticsResultRow{const profit=(BigInt(entitlement)-BigInt(gross)).toString();return {kind:'result',wallet,market,market_id:marketId,terms_hash:terms,source_id:'0',fixture_id:'0',status:'resolved',availability:'available',unknown_reasons:[],gross_micro:gross,buy_count:'1',outcomes:[],indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,terminal_time:'1',winnings_micro:entitlement,cashback_micro:'0',entitlement_micro:entitlement,profit_micro:profit,roi:{numerator:profit,denominator:gross},result_multiple:{numerator:entitlement,denominator:gross},refund_micro:'0',paid_micro:'0',claimable_micro:entitlement};}
function page(rows:AnalyticsResultRow[],metric:'multiple'|'profit',id=marketId,hash=terms){const snapshot:MarketAnalyticsSnapshot={schema_version:1,snapshot_id:'c'.repeat(64),expires_at:'9999999999',binding:{genesis:market,program:market,wallet:null,market,market_id:id,terms_hash:hash,outcome_ids:['0','1']},view:'results',period:'all-time',metric,outcome:null,as_of:'10',as_of_unix:null,commitment:'finalized',availability:'available',coverage:{source:'accounting_projection',complete:true,origin_admitted:true,as_of:'10',census_slot:'10',intervals:[],unknown_reasons:[]},rows,total_rows:String(rows.length),next_cursor:null};return {page:snapshot,rows};}
const w=(digit:string)=>digit.repeat(32);
const you=entry(w('3'),'75000000','354295184'),big=entry(w('4'),'25500000000','35437747284'),mid=entry(w('5'),'2500000000','3989047332'),under=entry(w('6'),'20500000000','16089900189'),lostA=entry(w('7'),'1000000000','0'),lostB=entry(w('8'),'500000000','0'),flat=entry(w('9'),'500000000','507044334');
const native=[under,big,you,lostA,mid,lostB,flat];
const names=new Map<string,string|null>([[w('3'),null],[w('4'),'MODEL trader 2'],[w('5'),'MODEL trader 16'],[w('6'),'MODEL trader 4'],[w('7'),'MODEL trader 25'],[w('8'),'MODEL trader 28'],[w('9'),'MODEL trader 24']]);
const renderModel=(rows=native)=>render(<MarketResults status="resolved" evidence="model" winningOutcomeLabel="Yes" wallet={w('3')} names={names} multiples={page(rows,'multiple')} profits={page(rows,'profit')}/>);
const many=[...'ABCDEFGHJKLM'].map((digit,index)=>entry(w(digit),'10000000',String(40-index)+'000000')).concat(entry(w('3'),'10000000','11000000'));
test('MODEL results initially render ten winners per ranking plus one true-rank You, with independent full lists',()=>{
 renderModel(many);
 const multiples=screen.getByRole('table',{name:'Highest multiples'}),profits=screen.getByRole('table',{name:'Largest profit'});
 const body=(table:HTMLElement)=>within(table).getAllByRole('row').slice(1);
 expect(within(screen.getByRole('list',{name:'Highest multiples podium'})).getAllByRole('listitem')).toHaveLength(3);
 expect(body(multiples).map(row=>row.querySelector('.dt-rank')?.textContent)).toEqual(['4','5','6','7','8','9','10','13']);
 expect(body(profits).map(row=>row.querySelector('.dt-rank')?.textContent)).toEqual(['1','2','3','4','5','6','7','8','9','10','13']);
 const own=body(multiples).at(-1)!;expect(own.classList.contains('is-you')).toBe(true);
 expect(own.textContent).toContain('You');expect(own.textContent).toContain('$10.00');expect(own.textContent).toContain('$11.00');expect(own.textContent).toContain('+$1.00');expect(own.textContent).toContain('+10.00%');
 const allMultiples=screen.getByRole('button',{name:'Show all 13 highest multiples'}),allProfits=screen.getByRole('button',{name:'Show all 13 largest profit'});
 expect(allMultiples.getAttribute('aria-expanded')).toBe('false');expect(allProfits.getAttribute('aria-expanded')).toBe('false');
 fireEvent.click(allMultiples);
 expect(body(multiples)).toHaveLength(10);expect(body(profits)).toHaveLength(11);
 expect(body(multiples).filter(row=>row.classList.contains('is-you'))).toHaveLength(1);
 fireEvent.click(allProfits);
 expect(body(profits)).toHaveLength(13);expect(body(profits).filter(row=>row.classList.contains('is-you'))).toHaveLength(1);
 fireEvent.click(screen.getByRole('button',{name:'Show top 10 highest multiples'}));
 expect(body(multiples)).toHaveLength(8);expect(body(profits)).toHaveLength(13);
});
test('MODEL result expansion resets before a different market renders',()=>{
 const view=(rows:AnalyticsResultRow[],id:string,hash:string)=><MarketResults status="resolved" evidence="model" winningOutcomeLabel="Yes" wallet={w('3')} names={names} multiples={page(rows,'multiple',id,hash)} profits={page(rows,'profit',id,hash)}/>;
 const otherId='d'.repeat(64),otherHash='e'.repeat(64),otherRows=many.map(row=>({...row,market_id:otherId,terms_hash:otherHash}));
 const ui=render(view(many,marketId,terms));
 fireEvent.click(screen.getByRole('button',{name:'Show all 13 highest multiples'}));
 expect(within(screen.getByRole('table',{name:'Highest multiples'})).getAllByRole('row')).toHaveLength(11);
 ui.rerender(view(otherRows,otherId,otherHash));
 expect(screen.getByRole('button',{name:'Show all 13 highest multiples'}).getAttribute('aria-expanded')).toBe('false');
 expect(within(screen.getByRole('table',{name:'Highest multiples'})).getAllByRole('row')).toHaveLength(9);
 ui.rerender(view(many,marketId,terms));
 expect(within(screen.getByRole('table',{name:'Highest multiples'})).getAllByRole('row')).toHaveLength(9);
});
test('MODEL resolved default DOM stays bounded for 160 winners while Show all retains every exact-ranked row',()=>{
 const alphabet='123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
 const walletAt=(index:number)=>alphabet[Math.floor(index/alphabet.length)]+alphabet[index%alphabet.length]+'A'.repeat(30);
 const large=Array.from({length:159},(_,index)=>entry(walletAt(index),'10000000',`${200-index}000000`)).concat(entry(w('3'),'10000000','11000000'));
 renderModel(large);
 const multiples=screen.getByRole('table',{name:'Highest multiples'}),profits=screen.getByRole('table',{name:'Largest profit'});
 const body=(table:HTMLElement)=>within(table).getAllByRole('row').slice(1);
 expect(body(multiples)).toHaveLength(8);expect(body(profits)).toHaveLength(11);
 expect(document.querySelectorAll('.ds35-results-table tbody tr')).toHaveLength(19);
 expect(body(multiples).at(-1)?.querySelector('.dt-rank')?.textContent).toBe('160');
 fireEvent.click(screen.getByRole('button',{name:'Show all 160 highest multiples'}));
 expect(body(multiples)).toHaveLength(157);expect(body(profits)).toHaveLength(11);
 fireEvent.click(screen.getByRole('button',{name:'Show all 160 largest profit'}));
 expect(body(profits)).toHaveLength(160);
 expect(body(multiples).at(-1)?.textContent).toContain('+$1.00');
 expect(body(profits).at(-1)?.querySelector('.dt-rank')?.textContent).toBe('160');
});
test('collapsed own rank never revives a losing entry or bypasses the multiple-entry threshold',()=>{
 const other=many.filter(row=>row.wallet!==w('3'));
 const ui=renderModel([...other,entry(w('3'),'10000000','0')]);
 expect(within(screen.getByRole('table',{name:'Highest multiples'})).queryByText('You')).toBeNull();
 expect(within(screen.getByRole('table',{name:'Largest profit'})).queryByText('You')).toBeNull();
 ui.rerender(<MarketResults status="resolved" evidence="model" winningOutcomeLabel="Yes" wallet={w('3')} names={names} multiples={page([...other,entry(w('3'),'9000000','11000000')],'multiple')} profits={page([...other,entry(w('3'),'9000000','11000000')],'profit')}/>);
 expect(within(screen.getByRole('table',{name:'Highest multiples'})).queryByText('You')).toBeNull();
 const own=within(screen.getByRole('table',{name:'Largest profit'})).getByText('You').closest('tr');
 expect(own?.querySelector('.dt-rank')?.textContent).toBe('13');
 expect(own?.textContent).toContain('+$2.00');
});
test('model_podium_shows_only_top_three_positive_multiples_without_fractions_or_E_G',()=>{
 renderModel();
 const podium=screen.getByRole('list',{name:'Highest multiples podium'}),cards=within(podium).getAllByRole('listitem');
 expect(cards.map(card=>card.getAttribute('data-rank'))).toEqual(['1','2','3']);
 expect(cards[0]!.getAttribute('data-you')).toBe('true');expect(within(cards[0]!).getByText('You')).toBeTruthy();
 expect(within(cards[0]!).getByText('×4.7')).toBeTruthy();expect(within(cards[0]!).getByText('+$279.30 profit')).toBeTruthy();expect(within(cards[0]!).getByText('Paid $75.00 → Payout $354.30')).toBeTruthy();
 expect(within(cards[1]!).getByText('T-16')).toBeTruthy();expect(within(cards[1]!).getByText('+59.56%')).toBeTruthy();expect(within(cards[1]!).getByText('+$1,489.05 profit')).toBeTruthy();
 expect(within(cards[2]!).getByText('T-2')).toBeTruthy();expect(within(cards[2]!).getByText('+38.97%')).toBeTruthy();
 expect(podium.textContent).not.toMatch(/−|\d\/\d|E\/G|E − G|USDC|T-4\b/);
 const section=screen.getByRole('region',{name:'Market results'});expect(section.textContent).not.toMatch(/\(\d+\/\d+\)|E\/G|E − G|Result multiple/);
});
test('model_results_table_lists_winners_only_by_multiple_with_dollar_columns',()=>{
 renderModel();
 const table=screen.getByRole('table',{name:'Highest multiples'}),[head,...rows]=within(table).getAllByRole('row');
 expect(within(head!).getAllByRole('columnheader').map(cell=>cell.textContent)).toEqual(['#','Trader','Paid','Payout','Profit','ROI']);
 expect(rows.map(row=>row.querySelector('td.dt-rank')?.textContent)).toEqual(['4','5']);
 expect(within(rows[0]!).getByText('T-24')).toBeTruthy();expect(within(rows[0]!).getByText('+$7.04')).toBeTruthy();expect(within(rows[0]!).getByText('+1.40%')).toBeTruthy();
 expect(within(rows[1]!).getByText('T-4')).toBeTruthy();expect(within(rows[1]!).getByText('$20,500.00')).toBeTruthy();expect(within(rows[1]!).getByText('$16,089.90')).toBeTruthy();expect(within(rows[1]!).getByText('−$4,410.10')).toBeTruthy();expect(within(rows[1]!).getByText('−21.51%')).toBeTruthy();
 expect(screen.queryByText('T-25')).toBeNull();expect(screen.queryByText('T-28')).toBeNull();expect(screen.queryByText(/\$0\.00/)).toBeNull();
 expect(screen.getAllByText('2 losing entries not shown')).toHaveLength(2);
 const profit=within(screen.getByRole('table',{name:'Largest profit'})).getAllByRole('row').slice(1);
 expect(profit.map(row=>row.querySelector('td.dt-main')?.textContent)).toEqual(['+$9,937.75','+$1,489.05','+$279.30','+$7.04','−$4,410.10']);
});
test('model_podium_shows_fewer_cards_for_fewer_positive_winners_and_empty_state_without_winners',()=>{
 const ui=renderModel([lostA,under,you]);
 expect(within(screen.getByRole('list',{name:'Highest multiples podium'})).getAllByRole('listitem')).toHaveLength(1);
 expect(within(screen.getByRole('table',{name:'Highest multiples'})).getAllByRole('row').slice(1).map(row=>row.querySelector('td.dt-rank')?.textContent)).toEqual(['2']);
 ui.unmount();renderModel([lostA,lostB]);
 expect(screen.queryByRole('list',{name:'Highest multiples podium'})).toBeNull();expect(screen.getAllByText('No winning entries in this snapshot.')).toHaveLength(2);
});
test('model_roi_rule_percent_up_to_100_then_multiple_and_dollars_two_decimals',()=>{
 expect(modelRoi(100_000_000n,200_000_000n)).toBe('+100.00%');expect(modelRoi(100_000_000n,200_000_001n)).toBe('×2.0');expect(modelRoi(100_000_000n,70_000_000n)).toBe('−30.00%');expect(modelRoi(100_000_000n,100_000_000n)).toBe('0.00%');
 expect(modelMultiple(75_000_000n,354_295_184n)).toBe('×4.7');expect(modelMultiple(1_000_000n,150_000_000n)).toBe('×150');
 expect(modelUsd(9_937_747_284n,true)).toBe('+$9,937.75');expect(modelUsd(-4_410_099_811n,true)).toBe('−$4,410.10');expect(modelUsd(75_000_000n)).toBe('$75.00');
});
test('model_podium_rank_one_stacks_above_rank_two_and_three',()=>{
 const css=readFileSync(resolve(import.meta.dirname,'../src/styles/ds35-results.css'),'utf8');
 const z=(rank:number)=>Number(new RegExp(`\\.ds35-results-podium \\.result-card\\[data-rank="${rank}"\\] \\{[^}]*z-index:(\\d+)`).exec(css)?.[1]);
 expect(z(1)).toBeGreaterThan(z(2));expect(z(1)).toBeGreaterThan(z(3));
});
