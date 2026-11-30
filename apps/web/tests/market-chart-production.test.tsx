import {createHash} from 'node:crypto';
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,test} from 'vitest';
import type {AnalyticsPositionRow} from '@flashpoint/client';
import {MarketChart} from '../src/markets/market-chart';
import {MarketAnalyticsChart} from '../src/markets/market-view';
import {defaultChartSettings} from '../src/markets/market-tools';
import {K,history,market,marketId,outcomes,point,price,q64,resetTimedRows,termsHash,timedRow,wallet} from './fixtures/chart-history';
// FP-060 step 7e: P1–P7/P9 add exact Y tick titles and accessible names; stripping only those additions reproduces the prior hashes.
const NOW=Number(K+2200n)*1000;
const expected:Record<string,string>={P1:'4e9535ad662b236a37f13bf6645a9b40a0ed82d9a21876b17f9d628d99ede4a1',P2:'bf28a8b7b9c98e41684a1890215db67c2cf8b8c53f5a14ac8faef32959371bab',P3:'5013d58a9875bb6a7a1819129ed38681b675bab09f9fb115f571765aba4e032a',P4:'47c8230e8a7e1f857363dffa835ed1d5735b4307e43b25ee2bcadd8e92fed0cb',P5:'d758b876189a75e9eaf21a50bb3434ff7d9a0ac8028d9fbf7dd199ac3c28f823',P6:'50aff5be3cf869442f89549af385ff3d527a81895cf54160faa65ff23292a281',P7:'f1666cc39b9157af0cbe80525fa903016a1cda422930f1ca6855ca0ade1f5571',P8:'05c404c88d8e376265c94e7426c8dc3bdd283bedc273759e730e4894df8dfb14',P9:'8b292beeef67879a2037a6e7fff5d817419536600d1bebe3de067111f23823aa'};
function normalized(html:string){return html.replace(/id="[^"]*-fill"/g,'id="ID-fill"').replace(/url\(#[^)]*\)/g,'url(#ID)');}
function pinned(name:string,...html:string[]){const digest=createHash('sha256').update(html.map(normalized).join('\n')).digest('hex');expect(digest,`CAPTURE ${name}=${digest}`).toBe(expected[name]);}
afterEach(()=>{cleanup();resetTimedRows();});
function binary(){return history([timedRow(1800,0,600,{authority:wallet,gross_micro:'1200000',shares_q64:(2n*q64).toString()}),timedRow(1800,1,800),timedRow(1860,0,710),timedRow(1860,1,580),timedRow(2100,0,1499),timedRow(2100,1,660)]);}
function positions(data:ReturnType<typeof history>){
 const basis={gross_micro:'1200000',shares_q64:(2n*q64).toString()},side={outcome_id:'0',shares_q64:basis.shares_q64,entry_gross_micro:basis.gross_micro,average_entry:basis,current_price_q64:price(1499).toString(),price_as_of_slot:'5',price_as_of_unix:null,indicative_curve_value_micro:'2998000',reference_change_num:'1798000',reference_change_den_micro:basis.gross_micro,availability:'available' as const,unknown_reasons:[]};
 const row:AnalyticsPositionRow={kind:'position',wallet,market,market_id:marketId,terms_hash:termsHash,source_id:'0',fixture_id:'0',status:'open',availability:'available',unknown_reasons:[],gross_micro:basis.gross_micro,buy_count:'1',outcomes:[side],indicative_availability:'available',indicative_unknown_reasons:[],indicative_curve_value_micro:'2998000',reference_change_num:'1798000',reference_change_den_micro:basis.gross_micro,terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null};
 return {page:{...data.page,view:'positions' as const,rows:[row]},rows:[row]};
}
test('P1 UTC binary history, verified wallet entry and fenced Avg',()=>{const data=binary();const ui=render(<MarketChart history={data} positions={positions(data)} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} now={NOW}/>);const ticks=[...ui.container.querySelectorAll('svg g > title')].filter(tick=>tick.textContent?.startsWith('Y axis '));expect(ticks.length).toBeGreaterThan(0);for(const tick of ticks){const name=tick.textContent!.slice('Y axis '.length);expect(name).toMatch(/ USDC per 1K tokens$/);expect(tick.parentElement?.querySelector('text.market-chart-axis')?.getAttribute('aria-label')).toBe(name);}pinned('P1',ui.container.innerHTML);});
test('production Avg moves into the legend when three spaced entry controls occupy every plot anchor',()=>{
 const mine={authority:wallet,gross_micro:'1200000',shares_q64:(2n*q64).toString()};
 const data=history([timedRow(1740,0,600),timedRow(1760,0,600,mine),timedRow(1860,0,600,mine),timedRow(1960,0,600,mine),timedRow(1980,0,600)]);
 render(<MarketChart history={data} positions={positions(data)} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} now={NOW}/>);
 expect(document.querySelectorAll('.market-chart-entry-rail .market-chart-you')).toHaveLength(0);
 expect(screen.getAllByRole('button',{name:/^Your entry/})).toHaveLength(3);
 expect(document.querySelector('.market-chart-average')?.getAttribute('data-label-location')).toBe('legend');
 expect(document.querySelector('.market-chart-avg-readout')?.textContent).toBe('Avg 0.600');
});
test('production clustered entry rail links each UTC button to exactly one verified dot',()=>{
 const mine={authority:wallet,gross_micro:'1200000',shares_q64:(2n*q64).toString()};
 const data=history([timedRow(1740,0,600),timedRow(1760,0,600,mine),timedRow(1761,0,600,mine),timedRow(1762,0,600,mine),timedRow(1800,0,600)]);
 render(<MarketChart history={data} positions={positions(data)} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} now={NOW}/>);
 const buttons=screen.getAllByRole('button',{name:/^Your entry/});expect(buttons).toHaveLength(3);
 expect(document.querySelectorAll('.market-chart-entry-rail .market-chart-you')).toHaveLength(3);
 for(const [index,button] of buttons.entries()){
  expect(button.querySelector('.market-chart-you-label')?.textContent).toMatch(new RegExp(`^You ${index+1} · \\d{2}:\\d{2}:\\d{2} UTC$`));
  expect(document.getElementById(button.getAttribute('aria-describedby')!)?.textContent).toMatch(/UTC · Yes · paid \$1\.20/);
  fireEvent.focus(button);
  const selected=document.querySelectorAll('svg .market-chart-entry[data-selected=true]');expect(selected).toHaveLength(1);
  expect(selected[0]?.getAttribute('data-entry-key')).toBe(button.getAttribute('data-entry-key'));
  expect(document.querySelector('.market-chart-entry-basis')?.textContent).toContain(`Your entry ${index+1} · `);
 }
});
test('P2 UTC keyboard hover and polite announcement',()=>{const data=binary();const ui=render(<MarketChart history={data} positions={positions(data)} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} now={NOW}/>);const plot=screen.getByRole('group',{name:/arrow keys/});fireEvent.keyDown(plot,{key:'Home'});fireEvent.keyDown(plot,{key:'ArrowRight'});pinned('P2',ui.container.innerHTML);});
test('P3 table, step and grid settings',()=>{const data=binary();const ui=render(<MarketChart history={data} positions={positions(data)} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} now={NOW} settings={{...defaultChartSettings([0,1]),table:true,step:true,grid:true}}/>);pinned('P3',ui.container.innerHTML);});
test('P4 causal sequence, null gap and single-point series',()=>{const data=history([point(1,q64),point(2,null),point(3,2n*q64),point(4,q64,{outcome_id:'1'})]);const ui=render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash} now={NOW}/>);pinned('P4',ui.container.innerHTML);});
test('P5 live Now edge and archived Last edge',()=>{const data=binary();data.page.as_of_unix=String(K+2110n);const ui=render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash} now={NOW}/>);const live=ui.container.innerHTML;ui.rerender(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash} now={NOW} archive/>);pinned('P5',live,ui.container.innerHTML);});
test('P6 latest 1000 cap preserves complete exact table and cap note',()=>{const data=history(Array.from({length:1001},(_,i)=>point(i+1,q64+BigInt(i))));const ui=render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash} now={NOW}/>);pinned('P6',ui.container.innerHTML);});
test('P7 four outcomes retain role and dash identity in display order',()=>{const options=[{index:2,label:'Away'},{index:0,label:'Home'},{index:3,label:'No goal'},{index:1,label:'Draw'}],data=history([1,2].flatMap(slot=>options.map(item=>point(slot,q64*BigInt(item.index+1),{outcome_id:String(item.index)}))));data.page.binding.outcome_ids=options.map(item=>String(item.index));const ui=render(<MarketChart history={data} outcomes={options} marketId={marketId} termsHash={termsHash} now={NOW}/>);pinned('P7',ui.container.innerHTML);});
test('P8 null history and mismatched market fail closed',()=>{const ui=render(<MarketChart history={null} outcomes={outcomes} marketId={marketId} termsHash={termsHash} now={NOW}/>);const pending=ui.container.innerHTML;ui.rerender(<MarketChart history={binary()} outcomes={outcomes} marketId={'d'.repeat(64)} termsHash={termsHash} now={NOW}/>);pinned('P8',pending,ui.container.innerHTML);});
test('P9 terminal MarketAnalyticsChart marks last prices',()=>{const data=binary(),result={kind:'result',status:'resolved',market_id:marketId,terms_hash:termsHash,wallet};const ui=render(<MarketAnalyticsChart data={{history:data,positions:null,profits:{page:data.page,rows:[result]},multiples:null} as never} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} outcome={0}/>);pinned('P9',ui.container.innerHTML);});

// FP-060 step 4: the real-data chart draws only `view=history` points. A price gap stays visible (broken line, a marked
// band and a note) and is never bridged, interpolated or carried forward; "You" markers come only from finalized Bought rows.
test('real-data chart keeps price gaps visible and invents no points',()=>{
 resetTimedRows();
 const rows=[timedRow(1800,0,600),timedRow(1830,0,null),timedRow(1860,0,null),timedRow(1900,0,700),timedRow(1950,0,720),timedRow(2000,0,null)];
 render(<MarketChart history={history(rows)} outcomes={outcomes} marketId={marketId} termsHash={termsHash} now={NOW} settings={{...defaultChartSettings([0,1]),visibleOutcomes:[0]}}/>);
 const svg=document.querySelector('svg[data-point-count]')!;
 expect(svg.getAttribute('data-point-count')).toBe('6');
 // Two gaps: 1800→1900 (two unpriced events) and the trailing one at 2000; the trailing gap has no end marker past 1950.
 expect(svg.querySelectorAll('[data-testid="price-gap"]')).toHaveLength(2);
 expect(screen.getByTestId('price-gap-note').textContent).toBe('Price unavailable for 3 verified events · the line is broken there, not filled in.');
 // Each priced segment is drawn on its own; nothing joins across the gap.
 expect(svg.querySelectorAll('[data-testid="price-line"]')).toHaveLength(1);expect(svg.querySelectorAll('[data-testid="price-point"]')).toHaveLength(1);
 expect(svg.querySelector('[data-testid="price-hold"]')).toBeNull();
 // The latest event has no price: the legend says so instead of carrying 0.720 forward.
 expect(document.querySelector('.market-chart-legend-price')?.textContent).toBe('—');
});
test('real-data You markers come only from finalized Bought rows of the connected wallet',()=>{
 resetTimedRows();
 const buy={authority:wallet,gross_micro:'1200000',shares_q64:(2n*q64).toString()};
 const rows=[timedRow(1800,0,600,buy),timedRow(1860,0,650,{...buy,event_kind:'Settled'}),timedRow(1900,0,700,{...buy,availability:'unavailable',unknown_reasons:['missing_price']}),timedRow(1950,0,720,{...buy,authority:'3'.repeat(32)})];
 const ui=render(<MarketChart history={history(rows)} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} now={NOW}/>);
 expect(screen.getAllByRole('button',{name:/^Your entry/})).toHaveLength(1);
 const confirmed=history(rows);
 ui.rerender(<MarketChart history={{...confirmed,page:JSON.parse(JSON.stringify({...confirmed.page,commitment:'confirmed'}))}} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} now={NOW}/>);
 expect(screen.queryByRole('button',{name:/^Your entry/})).toBeNull();expect(screen.getByRole('status').textContent).toBe('Verified price history is unavailable.');
});
