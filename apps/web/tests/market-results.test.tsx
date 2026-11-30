import {cleanup,render,screen,within} from '@testing-library/react';
import {afterEach,expect,test} from 'vitest';
import type {AnalyticsResultRow,MarketAnalyticsSnapshot} from '@flashpoint/client';
import {MarketResults} from '../src/markets/market-results';
const market='1'.repeat(32),id='a'.repeat(64),terms='b'.repeat(64),wallet='2'.repeat(32);
function row(gross='10000000',status:'resolved'|'void'='resolved'):AnalyticsResultRow{return {kind:'result',wallet,market,market_id:id,terms_hash:terms,source_id:'0',fixture_id:'0',status,availability:'available',unknown_reasons:[],gross_micro:gross,buy_count:'1',outcomes:[],indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,terminal_time:'1',winnings_micro:'20000000',cashback_micro:'0',entitlement_micro:status==='void'?gross:'20000000',profit_micro:status==='void'?'0':(20000000n-BigInt(gross)).toString(),roi:status==='void'?null:{numerator:(20000000n-BigInt(gross)).toString(),denominator:gross},result_multiple:status==='void'?null:{numerator:'20000000',denominator:gross},refund_micro:status==='void'?gross:'0',paid_micro:'0',claimable_micro:status==='void'?gross:'20000000'};}
function collection(rows:AnalyticsResultRow[],metric:'multiple'|'profit'){const page:MarketAnalyticsSnapshot={schema_version:1,snapshot_id:'c'.repeat(64),expires_at:'9999999999',binding:{genesis:market,program:market,wallet:null,market,market_id:id,terms_hash:terms,outcome_ids:['0','1']},view:'results',period:'all-time',metric,outcome:null,as_of:'10',as_of_unix:null,commitment:'finalized',availability:'available',coverage:{source:'accounting_projection',complete:true,origin_admitted:true,as_of:'10',census_slot:'10',intervals:[],unknown_reasons:[]},rows,total_rows:String(rows.length),next_cursor:null};return {page,rows};}
afterEach(cleanup);
test('multiples exclude entries below $10 while profit list keeps them and separates entitlement',()=>{
 render(<MarketResults status="resolved" multiples={collection([row(),row('9999999')],'multiple')} profits={collection([row('9999999')],'profit')}/>);
 const multiples=screen.getByRole('list',{name:'Highest multiples podium'});expect(within(multiples).getAllByRole('listitem')).toHaveLength(1);
 expect(screen.getByText('At least $10 total entry')).toBeTruthy();expect(within(multiples).getByText('2× (20000000/10000000)')).toBeTruthy();
 const profits=screen.getByRole('table',{name:'Largest profit'});expect(within(profits).getByText('+10.000001 USDC')).toBeTruthy();expect(within(profits).getAllByText('20 USDC')).toHaveLength(2);expect(within(profits).queryByText(/\$/)).toBeNull();
});
test('VOID uses refunds and never presents a victory multiple showcase',()=>{
 render(<MarketResults status="void" multiples={collection([],'multiple')} profits={collection([row('10000000','void')],'profit')}/>);
 expect(screen.getByRole('heading',{name:'Cancelled · full refund'})).toBeTruthy();expect(screen.queryByRole('heading',{name:'Highest multiples'})).toBeNull();expect(screen.queryByText(/Result multiple is entitlement/)).toBeNull();expect(screen.queryByText(/×/)).toBeNull();expect(screen.getByText('Refund 10 USDC')).toBeTruthy();
});

test('resolved_showcase_requires_explicit_verified_winner_separate_from_profit',()=>{
 const ui=render(<MarketResults status="resolved" multiples={collection([row()],'multiple')} profits={collection([row()],'profit')}/>);
 expect(screen.getByText('Verified winning outcome is unavailable.')).toBeTruthy();
 ui.rerender(<MarketResults status="resolved" winningOutcomeLabel="No" multiples={collection([row()],'multiple')} profits={collection([row()],'profit')}/>);
 expect(screen.getByText('Winning outcome · No')).toBeTruthy();
 expect(screen.getByText(/^Result multiple is entitlement divided by whole entry\. Profit excludes that original entry; claimed status does not change the result\.$/)).toBeTruthy();
 expect(screen.queryByText('Winning outcome · Yes')).toBeNull();
});

test('DS3 podium uses native exact rank and exposes multiple, signed profit and entitlement separately',()=>{
 const first={...row(),wallet:'3'.repeat(32),result_multiple:{numerator:'20000009',denominator:'10000000'}},second={...row(),wallet:'4'.repeat(32),result_multiple:{numerator:'20000008',denominator:'10000000'}},third={...row(),wallet:'5'.repeat(32)},fourth={...row(),wallet:'6'.repeat(32)};
 render(<MarketResults status="resolved" multiples={collection([first,second,third,fourth],'multiple')} profits={collection([first],'profit')}/>);
 const podium=screen.getByRole('list',{name:'Highest multiples podium'});
 expect(within(podium).getAllByRole('listitem').map(item=>item.getAttribute('data-rank'))).toEqual(['1','2','3']);
 expect(within(podium).getByText('2× (20000009/10000000)')).toBeTruthy();
 expect(within(podium).getByText('2× (20000008/10000000)')).toBeTruthy();
 expect(within(podium).getAllByText('+10 USDC')).toHaveLength(3);
 expect(within(screen.getByRole('table',{name:'Highest multiples'})).getAllByRole('row')).toHaveLength(2);
});

test('DS3 VOID never builds a podium or celebration',()=>{
 render(<MarketResults status="void" multiples={collection([row()],'multiple')} profits={collection([row('10000000','void')],'profit')}/>);
 expect(screen.queryByRole('list',{name:'Highest multiples podium'})).toBeNull();
 expect(document.querySelector('.result-stars')).toBeNull();
});

test('DS3.3 results tables mark the connected wallet and hide complete-coverage service text',()=>{
 const me={...row(),wallet:'7'.repeat(32)};
 render(<MarketResults status="resolved" wallet={me.wallet} multiples={collection([row()],'multiple')} profits={collection([row(),me],'profit')}/>);
 const rows=within(screen.getByRole('table',{name:'Largest profit'})).getAllByRole('row').slice(1);
 expect(rows[1]!.className).toContain('is-you');expect(within(rows[1]!).getByText('You')).toBeTruthy();expect(within(rows[0]!).queryByText('You')).toBeNull();
 expect(rows.map(item=>item.querySelector('td.dt-rank')?.textContent)).toEqual(['1','2']);
 expect(screen.queryByText(/Finalized slot/)).toBeNull();expect(screen.queryByText(wallet)).toBeNull();
});
test('DS3.3 results keep partial coverage visible as service text',()=>{
 const partial=collection([row()],'profit');partial.page.coverage={...partial.page.coverage,complete:false,unknown_reasons:['source_gap']};
 render(<MarketResults status="resolved" multiples={collection([row()],'multiple')} profits={partial}/>);
 expect(screen.getByText(/Finalized slot 10 · Partial coverage/)).toBeTruthy();expect(screen.getByText('Unavailable: source_gap')).toBeTruthy();
});
