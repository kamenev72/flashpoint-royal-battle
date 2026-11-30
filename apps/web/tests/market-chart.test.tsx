import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,test,vi} from 'vitest';
import type {AnalyticsHistoryRow,MarketAnalyticsSnapshot} from '@flashpoint/client';
import {MarketChart,buildChart,jumpTier,monotonePath,priceScale} from '../src/markets/market-chart';
import {MarketAnalyticsChart} from '../src/markets/market-view';
import {defaultChartSettings} from '../src/markets/market-tools';
const marketId='a'.repeat(64),termsHash='b'.repeat(64),market='1'.repeat(32),wallet='2'.repeat(32),q64=1n<<64n;
const outcomes=[{index:0,label:'Yes'},{index:1,label:'No'}];
function point(slot:number,price:bigint|null,extra:Partial<AnalyticsHistoryRow>={}):AnalyticsHistoryRow{return {kind:'history',market,market_id:marketId,terms_hash:termsHash,outcome_id:'0',causal_id:{slot:String(slot),block_ordinal:'0',outer_index:'0',inner_ordinal:'0'},event_kind:'Bought',block_time:null,stored_p_q64:price?.toString()??null,authority:null,gross_micro:null,shares_q64:null,availability:price===null?'unavailable':'available',unknown_reasons:price===null?['missing_price']:[],...extra};}
function history(rows:AnalyticsHistoryRow[]){const page:MarketAnalyticsSnapshot={schema_version:1,snapshot_id:'c'.repeat(64),expires_at:'9999999999',binding:{genesis:market,program:wallet,wallet:null,market,market_id:marketId,terms_hash:termsHash,outcome_ids:['0','1']},view:'history',period:'all-time',metric:null,outcome:null,as_of:'10000',as_of_unix:null,commitment:'finalized',availability:'available',coverage:{source:'accounting_projection',complete:true,origin_admitted:true,as_of:'10000',census_slot:'10000',intervals:[],unknown_reasons:[]},rows,total_rows:String(rows.length),next_cursor:null};return {page,rows};}
afterEach(cleanup);
test('price axis includes >1 and uses finite BigInt-normalized coordinates without a probability scale',()=>{
 const data=history([point(1,2n*q64),point(2,(1n<<128n)-1n)]);render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
 expect(screen.getByRole('heading',{name:'Curve price · USDC / 1K tokens'})).toBeTruthy();
 const svg=screen.getByRole('img',{name:'Verified curve price history'});expect(svg.innerHTML).not.toMatch(/NaN|Infinity/);
 expect(screen.getAllByText(/18,446,744,073,709,551,615/).length).toBeGreaterThan(0);expect(svg.textContent).not.toContain('%');
});
test('null values break step lines and a single point cannot invent a trend',()=>{
 const chart=buildChart(history([point(1,q64),point(2,null),point(3,2n*q64)]),outcomes,marketId,termsHash);
 expect(chart.status).toBe('available');if(chart.status==='available')expect(chart.series[0]!.segments.map(segment=>segment.length)).toEqual([1,1]);
 render(<MarketChart history={history([point(1,q64)])} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
 expect(screen.queryByTestId('price-line')).toBeNull();expect(screen.getByTestId('price-point')).toBeTruthy();
});
test('time switches entirely to causal sequence for any missing or nonmonotonic verified time',()=>{
 expect(buildChart(history([point(1,q64,{block_time:'1700000000'}),point(2,q64,{block_time:'1700000001'})]),outcomes,marketId,termsHash)).toHaveProperty('xBasis','UTC');
 expect(buildChart(history([point(1,q64,{block_time:'1700000000'}),point(2,q64)]),outcomes,marketId,termsHash)).toHaveProperty('xBasis','causal sequence');
 expect(buildChart(history([point(1,q64,{block_time:'1700000001'}),point(2,q64,{block_time:'1700000000'})]),outcomes,marketId,termsHash)).toHaveProperty('xBasis','causal sequence');
});
test('chart caps visible history at 1000 and rejects wrong identity instead of showing another market',()=>{
 const data=history(Array.from({length:1001},(_,index)=>point(index+1,q64)));
 render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
 expect(screen.getByRole('img',{name:'Verified curve price history'}).getAttribute('data-point-count')).toBe('1000');
 expect(screen.getByText(/Showing the latest 1,000 of 1,001/)).toBeTruthy();
 const chart=buildChart(data,outcomes,marketId,termsHash);if(chart.status==='available'){expect(chart.points[0]!.row.causal_id.slot).toBe('2');expect(chart.points.at(-1)!.row.causal_id.slot).toBe('1001');expect(chart.allPoints).toHaveLength(1001);}
 expect(buildChart(data,outcomes,'d'.repeat(64),termsHash)).toHaveProperty('status','unavailable');
});
test('duplicate or incomplete entries do not create a second marker; focus exposes exact fee-inclusive basis',()=>{
 const row=point(1,q64,{authority:wallet,gross_micro:'1000001',shares_q64:q64.toString()}),data=history([row]);
 render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet}/>);
 const marker=screen.getByRole('button',{name:/Your entry/});fireEvent.focus(marker);
 expect(marker.closest('svg')).toBeNull();
 expect(screen.getByText(/Gross entry \$1.000001/)).toBeTruthy();expect(screen.getByText(/Tokens 1,000 ·/)).toBeTruthy();
 cleanup();render(<MarketChart history={history([row,row])} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet}/>);
 expect(screen.queryByRole('button',{name:/Your entry/})).toBeNull();
});
test('K8 keeps eight distinct line identities when the four-color palette repeats',()=>{
 const options=Array.from({length:8},(_,index)=>({index,label:`Outcome ${index}`})),data=history([1,2].flatMap(slot=>options.map(item=>point(slot,q64,{outcome_id:String(item.index)}))));
 data.page.binding.outcome_ids=options.map(item=>String(item.index));
 render(<MarketChart history={data} outcomes={options} marketId={marketId} termsHash={termsHash}/>);
 expect(new Set(screen.getAllByTestId('price-line').map(line=>line.getAttribute('stroke-dasharray'))).size).toBe(8);
});
test('average lines require matching expiry, UTC timestamp and finalized commitment',()=>{
 const data=history([point(1,q64)]),basis={gross_micro:'1000000',shares_q64:q64.toString()},outcome={outcome_id:'0',shares_q64:q64.toString(),entry_gross_micro:'1000000',average_entry:basis,current_price_q64:q64.toString(),price_as_of_slot:'1',price_as_of_unix:null,indicative_curve_value_micro:'1000000',reference_change_num:'0',reference_change_den_micro:'1000000',availability:'available' as const,unknown_reasons:[]};
 const row={kind:'position' as const,wallet,market,market_id:marketId,terms_hash:termsHash,source_id:'0',fixture_id:'0',status:'open' as const,availability:'available' as const,unknown_reasons:[],gross_micro:'1000000',buy_count:'1',outcomes:[outcome],indicative_availability:'available' as const,indicative_unknown_reasons:[],indicative_curve_value_micro:'1000000',reference_change_num:'0',reference_change_den_micro:'1000000',terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null};
 const positions={page:{...data.page,view:'positions' as const,rows:[row]},rows:[row]},settings={...defaultChartSettings([0,1]),average:true};
 const averages=()=>Array.from(document.querySelectorAll('svg line')).filter(line=>line.textContent?.includes('Average entry:'));
 render(<MarketChart history={data} positions={positions} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} settings={settings}/>);expect(averages()).toHaveLength(1);cleanup();
 for(const page of [{...positions.page,expires_at:'9999999998'},{...positions.page,as_of_unix:'1'},JSON.parse(JSON.stringify({...positions.page,commitment:'processed'})) as MarketAnalyticsSnapshot]){
  render(<MarketChart history={data} positions={{...positions,page}} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} settings={settings}/>);expect(averages()).toHaveLength(0);cleanup();
 }
});

test('DS3 binary lines are solid and entry labels stay tied to exact owner values',()=>{
 const data=history([point(1,q64,{authority:wallet,gross_micro:'1000001',shares_q64:q64.toString()}),point(2,2n*q64),point(1,q64,{outcome_id:'1'}),point(2,q64,{outcome_id:'1'})]);
 render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet}/>);
 // DS3.3-DELTA row 2: 2.5px lines. The labeled rail control names its causal event and still exposes the exact owner basis.
 for(const line of screen.getAllByTestId('price-line')){expect(line.getAttribute('stroke-width')).toBe('2.5');expect(line.getAttribute('stroke-dasharray')).toBe('');}
 const you=screen.getByRole('button',{name:'Your entry 1'});expect(you.querySelector('.market-chart-you-label')?.textContent).toBe('You 1 · Event #1');expect(you.closest('svg')).toBeNull();
 expect(document.getElementById(you.getAttribute('aria-describedby')!)?.textContent).toContain('Yes · paid $1.000001 · 1,000 tokens');
 expect(document.querySelector('svg .market-chart-entry')?.getAttribute('data-entry-key')).toBe(you.getAttribute('data-entry-key'));
 fireEvent.focus(you);expect(screen.getByText(/Tokens 1,000 · Exact basis 1000001 micro USDC/)).toBeTruthy();
 expect(screen.getByTestId('price-area').getAttribute('fill')).toMatch(/^url\(#/);
});

test('DS3 palette and shapes follow immutable outcome IDs when display order changes',()=>{
 const options=[{index:2,label:'Away'},{index:0,label:'Home'},{index:3,label:'No goal'},{index:1,label:'Draw'}];
 const data=history([1,2].flatMap(slot=>options.map(item=>point(slot,q64,{outcome_id:String(item.index)}))));data.page.binding.outcome_ids=options.map(item=>String(item.index));
 render(<MarketChart history={data} outcomes={options} marketId={marketId} termsHash={termsHash}/>);
 const roles=screen.getAllByTestId('price-line').map(line=>[line.closest('[data-outcome-role]')?.getAttribute('data-outcome-role'),line.getAttribute('stroke-dasharray')]);
 expect(roles).toEqual([['c','2 5'],['a',''],['d','12 4 2 4'],['b','8 5']]);
 expect([...document.querySelectorAll('.market-chart-legend [data-marker]')].map(node=>node.getAttribute('data-marker'))).toEqual(['triangle','circle','diamond','square']);
});

test('DS3 draw runs on first show and a history update is immediate',()=>{
 const ui=render(<MarketChart history={history([point(1,q64),point(2,2n*q64)])} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
 expect(screen.getByRole('img',{name:'Verified curve price history'}).getAttribute('data-draw')).toBe('first');
 ui.rerender(<MarketChart history={history([point(1,q64),point(2,3n*q64)])} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
 expect(screen.getByRole('img',{name:'Verified curve price history'}).getAttribute('data-draw')).toBe('instant');
});

test('DS3 entry basis above stored price stays in the common Y domain and selected fill never joins a gap',()=>{
 const data=history([point(1,q64,{authority:wallet,gross_micro:'3000000',shares_q64:q64.toString()}),point(2,q64),point(3,null),point(4,q64),point(5,q64)]);
 render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet}/>);
 const svg=screen.getByRole('img',{name:'Verified curve price history'});
 expect(svg.textContent).toContain('3 USDC per 1K tokens');
 expect(screen.getAllByTestId('price-area')).toHaveLength(2);
 expect(screen.getAllByTestId('price-line')).toHaveLength(2);
});


test('canonical_next_scorer_neutral_id_two_uses_dash_dot',()=>{
 const options=[{index:0,label:'Team 1'},{index:1,label:'Team 2'},{index:2,label:'No goal'}];
 const data=history(options.flatMap(item=>[1,2].map(slot=>point(slot,q64,{outcome_id:String(item.index)}))));data.page.binding.outcome_ids=options.map(item=>String(item.index));
 render(<MarketChart history={data} outcomes={options} marketId={marketId} termsHash={termsHash}/>);
 const neutral=screen.getAllByTestId('price-line').find(line=>line.closest('[data-outcome-role]')?.getAttribute('data-outcome-role')==='d')!;
 expect(neutral.getAttribute('stroke-dasharray')).toBe('12 4 2 4');
});


test('neutral_id_two_keeps_all_eight_line_identities_distinct',()=>{
 const options=Array.from({length:8},(_,index)=>({index,label:index===2?'No goal':`Outcome ${index}`}));
 const data=history(options.flatMap(item=>[1,2].map(slot=>point(slot,q64,{outcome_id:String(item.index)}))));data.page.binding.outcome_ids=options.map(item=>String(item.index));
 render(<MarketChart history={data} outcomes={options} marketId={marketId} termsHash={termsHash}/>);
 const lines=screen.getAllByTestId('price-line');expect(new Set(lines.map(line=>line.getAttribute('stroke-dasharray'))).size).toBe(8);
 expect(lines[2]!.getAttribute('stroke-dasharray')).toBe('12 4 2 4');
});

const timed=(slot:number,price:bigint,outcome='0',extra:Partial<AnalyticsHistoryRow>={})=>point(slot,price,{outcome_id:outcome,block_time:String(1_700_000_000+slot*60),...extra});
const cubicSegments=(d:string)=>[...d.matchAll(/C ([-\d.]+) ([-\d.]+) ([-\d.]+) ([-\d.]+) ([-\d.]+) ([-\d.]+)/g)].map(m=>m.slice(1).map(Number));
test('DS3.3 default line is a monotone cubic through every verified point without overshoot',()=>{
 const pts=[[0,300],[40,280],[50,200],[120,190],[200,60]] as const,d=monotonePath(pts);
 expect(d.startsWith('M 0 300')).toBe(true);const curves=cubicSegments(d);expect(curves).toHaveLength(4);
 curves.forEach((c,k)=>{const [y0,y1]=[pts[k]![1],pts[k+1]![1]];expect([c[4],c[5]]).toEqual([...pts[k+1]!]);for(const y of [c[1]!,c[3]!]){expect(y).toBeLessThanOrEqual(Math.max(y0,y1)+1e-9);expect(y).toBeGreaterThanOrEqual(Math.min(y0,y1)-1e-9);}});
 // A local extremum gets a flat tangent, so the curve never dips below a verified point.
 const bump=cubicSegments(monotonePath([[0,100],[10,50],[20,100]]));expect(bump[0]![3]).toBe(50);expect(bump[1]![1]).toBe(50);
 expect(monotonePath([[0,10],[0,5],[10,1]])).toContain('L 0 5');
 const data=history([1,2,3,4].map(slot=>timed(slot,BigInt(slot)*q64)));
 render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
 const svg=screen.getByRole('img',{name:'Verified curve price history'});expect(svg.getAttribute('data-line')).toBe('monotone');
 expect(screen.getByTestId('price-line').getAttribute('d')).toMatch(/ C /);
 cleanup();render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash} settings={{...defaultChartSettings([0,1]),step:true}}/>);
 const step=screen.getByTestId('price-line').getAttribute('d')!;expect(step).not.toMatch(/ C /);expect(step).toMatch(/ H [\d.]+ V /);
});
test('DS3.3 price ticks are 3-4 stored USDC per 1K tokens values (above 1 allowed) with no visible axis caption',()=>{
 const scale=priceScale([q64,q64*184n/100n]);expect(scale.labels).toEqual(['1.00','1.25','1.50','1.75']);
 expect(priceScale([q64,3n*q64]).labels).toEqual(['1.00','2.00','3.00']);
 expect(priceScale([q64/4n,5n*q64/4n]).labels.length).toBeLessThanOrEqual(5);
 render(<MarketChart history={history([1,2,3].map(slot=>timed(slot,q64+BigInt(slot)*q64/4n)))} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
 const axis=[...document.querySelectorAll('svg .market-chart-axis')].map(node=>node.textContent);
 expect(axis.filter(text=>/^\d/.test(text??'')).length).toBeGreaterThanOrEqual(3);expect(axis.join(' ')).not.toMatch(/%|USDC|Curve/);
 expect(screen.getByRole('img',{name:'Verified curve price history'}).querySelector('desc')?.textContent).toContain('USDC per 1K tokens');
});
test('DS3.3 time ticks claim Now only for a live snapshot near the last verified trade; archive shows its own time',()=>{
 const live=history([1,2,3].map(slot=>timed(slot,q64)));const last=1_700_000_180;
 live.page={...live.page,as_of_unix:String(last+5),expires_at:String(last+300)};
 render(<MarketChart history={live} outcomes={outcomes} marketId={marketId} termsHash={termsHash} now={(last+10)*1000}/>);
 const ticks=()=>[...document.querySelectorAll('svg .market-chart-axis')].map(node=>node.textContent).filter(text=>/^(Now|\d\d:)/.test(text??''));
 expect(ticks()).toEqual(['22:14:20','22:15:22','Now']);cleanup();
 render(<MarketChart history={live} outcomes={outcomes} marketId={marketId} termsHash={termsHash} now={(last+10)*1000} archive/>);
 expect(ticks()).toEqual(['22:14:20','22:15:20','22:16:20']);cleanup();
 render(<MarketChart history={live} outcomes={outcomes} marketId={marketId} termsHash={termsHash} now={(last+301)*1000}/>);
 expect(ticks()).toEqual(['22:14:20','22:15:20','22:16:20']);cleanup();
 const old={...live,page:{...live.page,as_of_unix:String(last+86_400),expires_at:String(last+90_000)}};
 render(<MarketChart history={old} outcomes={outcomes} marketId={marketId} termsHash={termsHash} now={(last+86_410)*1000}/>);
 expect(ticks()).not.toContain('Now');
});
test('DS3.3 legend shows current prices; hover and keyboard inspect the nearest verified trade without a tooltip card',()=>{
 const data=history([timed(1,q64),timed(1,q64,'1'),timed(2,3n*q64/2n),timed(3,7n*q64/4n),timed(3,5n*q64/4n,'1')]);
 render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
 const legend=()=>document.querySelector('.market-chart-legend')!.textContent;
 expect(legend()).toBe('Yes1.750No1.250');
 const plot=screen.getByRole('group',{name:/arrow keys/});fireEvent.keyDown(plot,{key:'Home'});
 expect(legend()).toBe('Yes1.000No1.00022:14:20');expect(document.querySelector('.market-chart-hover circle')).toBeTruthy();
 expect(screen.getByText('Yes 1.000 USDC per 1K tokens, No 1.000 USDC per 1K tokens · 22:14:20 UTC')).toBeTruthy();
 fireEvent.keyDown(plot,{key:'ArrowRight'});expect(legend()).toBe('Yes1.500No1.00022:15:20');
 fireEvent.keyDown(plot,{key:'Escape'});expect(legend()).toBe('Yes1.750No1.250');expect(document.querySelector('.market-chart-hover')).toBeNull();
 expect(document.querySelector('[role=tooltip]')).toBeNull();
});
test('DS3.3 average entry renders as a dashed Avg line from the fenced owner basis only',()=>{
 const data=history([point(1,q64)]),basis={gross_micro:'1346000',shares_q64:q64.toString()},outcome={outcome_id:'0',shares_q64:q64.toString(),entry_gross_micro:'1346000',average_entry:basis,current_price_q64:q64.toString(),price_as_of_slot:'1',price_as_of_unix:null,indicative_curve_value_micro:'1000000',reference_change_num:'0',reference_change_den_micro:'1000000',availability:'available' as const,unknown_reasons:[]};
 const row={kind:'position' as const,wallet,market,market_id:marketId,terms_hash:termsHash,source_id:'0',fixture_id:'0',status:'open' as const,availability:'available' as const,unknown_reasons:[],gross_micro:'1346000',buy_count:'1',outcomes:[outcome],indicative_availability:'available' as const,indicative_unknown_reasons:[],indicative_curve_value_micro:'1000000',reference_change_num:'0',reference_change_den_micro:'1000000',terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null};
 render(<MarketChart history={data} positions={{page:{...data.page,view:'positions' as const,rows:[row]},rows:[row]}} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet}/>);
 expect(document.querySelector('.market-chart-avg-label')?.textContent).toBe('Avg 1.346');
 expect(document.querySelector('.market-chart-average line')?.getAttribute('stroke-dasharray')).toBe('4 5');
});
test('DS3.3 analytics chart block renders only the chart settings control; share/save live in the question meta row',()=>{
 const data=history([point(1,q64),point(2,2n*q64)]);
 render(<MarketAnalyticsChart data={{history:data,positions:null} as never} marketId={marketId} termsHash={termsHash} outcomes={outcomes} outcome={0}/>);
 expect(screen.getByRole('button',{name:'Chart settings'}).closest('.market-chart-top')).toBeTruthy();
 expect(screen.queryByRole('button',{name:'Share market'})).toBeNull();expect(screen.queryByRole('button',{name:/Save market/})).toBeNull();
});
test('DS3.3 Table view scrolls inside its own focusable labelled box and keeps the exact table name',()=>{
 render(<MarketChart history={history([point(1,q64),point(2,2n*q64)])} outcomes={outcomes} marketId={marketId} termsHash={termsHash} settings={{...defaultChartSettings([0,1]),table:true}}/>);
 const region=screen.getByRole('region',{name:'Verified curve price data · causal sequence · scrollable'});
 expect(region.getAttribute('tabindex')).toBe('0');expect(region.querySelector('table')).toBe(screen.getByRole('table',{name:/Verified curve price data/}));
 cleanup();render(<MarketChart history={history([point(1,q64),point(2,2n*q64)])} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
 expect(screen.queryByRole('region',{name:/scrollable/})).toBeNull();expect(screen.getByRole('table',{name:/Verified curve price data/})).toBeTruthy();
});

test('DS3.4 price jump tiers are BigInt rises over the window: 0.5% ring, 1.5% thicker + legend flash, 3% sparks; falls are silent',()=>{
 expect([1004n,1005n,1015n,1030n,990n].map(per=>jumpTier(1000n*q64,per*q64))).toEqual([0,1,2,3,0]);
 expect(jumpTier(undefined,2n*q64)).toBe(0);
});
test('DS3.4 price jump fires on the series head only after a verified update, once per 4 s window, never on first show',()=>{
 vi.useFakeTimers({toFake:['setTimeout','clearTimeout','Date']});
 try{
  const rows=(head:bigint)=>history([timed(1,q64),timed(1,q64,'1'),timed(2,head),timed(2,q64,'1')]);
  const ui=render(<MarketChart history={rows(q64)} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
  expect(document.querySelector('.market-chart-jump')).toBeNull();
  ui.rerender(<MarketChart history={rows(q64*102n/100n)} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
  const ring=document.querySelector('.market-chart-jump')!;expect(ring.className).toBe('market-chart-jump j2 fxs1');expect(ring.getAttribute('data-outcome-role')).toBe('yes');
  expect(document.querySelectorAll('.market-chart-sparks i')).toHaveLength(0);
  expect(document.querySelector('.market-chart-legend-item.is-flash')?.getAttribute('data-outcome-role')).toBe('yes');
  // A second rise inside the same 4 s window waits for the window end and then fires once (+3.9% → sparks).
  ui.rerender(<MarketChart history={rows(q64*106n/100n)} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
  expect(document.querySelector('.market-chart-jump')?.className).toBe('market-chart-jump j2 fxs1');
  act(()=>{vi.advanceTimersByTime(4000);});
  expect(document.querySelector('.market-chart-jump')?.className).toBe('market-chart-jump j3 fxs0');expect(document.querySelectorAll('.market-chart-sparks i')).toHaveLength(8);
  // Hover/keyboard inspection hides the legend flash; the head ring is not tied to the hovered point.
  fireEvent.keyDown(screen.getByRole('group',{name:/arrow keys/}),{key:'Home'});expect(document.querySelector('.market-chart-legend-item.is-flash')).toBeNull();
  act(()=>{vi.advanceTimersByTime(2000);});expect(document.querySelector('.market-chart-jump')).toBeNull();
 }finally{vi.useRealTimers();}
});
test('DS3.4 purchase confirm pops only a newly verified wallet entry, never on first show or a wallet switch',()=>{
 vi.useFakeTimers({toFake:['setTimeout','clearTimeout','Date']});
 try{
  const mine=(slot:number)=>timed(slot,q64,'0',{authority:wallet,gross_micro:'1000000',shares_q64:q64.toString()});
  const ui=render(<MarketChart history={history([mine(1),timed(2,q64)])} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet}/>);
  expect(document.querySelectorAll('.market-chart-entry.is-fresh,[data-fresh]')).toHaveLength(0);
  ui.rerender(<MarketChart history={history([mine(1),timed(2,q64),mine(3)])} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet}/>);
  const fresh=[...document.querySelectorAll('.market-chart-entry.is-fresh')];expect(fresh).toHaveLength(1);expect(document.querySelectorAll('.market-chart-you[data-fresh]')).toHaveLength(1);
  expect(document.querySelectorAll('.market-chart-entry')).toHaveLength(2);
  fireEvent.keyDown(screen.getByRole('group',{name:/arrow keys/}),{key:'End'});expect(document.querySelectorAll('.market-chart-entry.is-fresh')).toHaveLength(1);
  act(()=>{vi.advanceTimersByTime(800);});expect(document.querySelectorAll('.market-chart-entry.is-fresh')).toHaveLength(0);
  const other='3'.repeat(32);
  ui.rerender(<MarketChart history={history([mine(1),timed(2,q64),mine(3),timed(4,q64,'0',{authority:other,gross_micro:'1000000',shares_q64:q64.toString()})])} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={other}/>);
  expect(document.querySelectorAll('.market-chart-entry.is-fresh,[data-fresh]')).toHaveLength(0);
 }finally{vi.useRealTimers();}
});
test('DS3.4 plot keeps its minimum height and is free to grow with a stretched container',()=>{
 render(<MarketChart history={history([point(1,q64),point(2,2n*q64)])} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);
 const plot=screen.getByRole('group',{name:/arrow keys/});expect(plot.style.getPropertyValue('--plot-min')).toBe(`${300/16}rem`);
 expect(screen.getByRole('img',{name:'Verified curve price history'}).getAttribute('height')).toBe('100%');
});
test('DS3.3 My entries and My avg entry follow the ticket-selected outcome; Table view keeps every entry',()=>{
 const buy=(slot:number,outcome:string)=>point(slot,q64,{outcome_id:outcome,authority:wallet,gross_micro:'1000000',shares_q64:q64.toString()});
 const data=history([buy(1,'0'),buy(2,'1'),point(3,2n*q64),point(3,2n*q64,{outcome_id:'1'})]);
 const basis={gross_micro:'1000000',shares_q64:q64.toString()},side=(id:string)=>({outcome_id:id,shares_q64:q64.toString(),entry_gross_micro:'1000000',average_entry:basis,current_price_q64:q64.toString(),price_as_of_slot:'1',price_as_of_unix:null,indicative_curve_value_micro:'1000000',reference_change_num:'0',reference_change_den_micro:'1000000',availability:'available' as const,unknown_reasons:[]});
 const row={kind:'position' as const,wallet,market,market_id:marketId,terms_hash:termsHash,source_id:'0',fixture_id:'0',status:'open' as const,availability:'available' as const,unknown_reasons:[],gross_micro:'2000000',buy_count:'2',outcomes:[side('0'),side('1')],indicative_availability:'available' as const,indicative_unknown_reasons:[],indicative_curve_value_micro:'2000000',reference_change_num:'0',reference_change_den_micro:'2000000',terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null};
 const positions={page:{...data.page,view:'positions' as const,rows:[row]},rows:[row]};
 render(<MarketChart history={data} positions={positions} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} selectedOutcome={1}/>);
 expect(screen.getAllByRole('button',{name:/Your entry/}).map(button=>button.getAttribute('aria-label'))).toEqual(['Your entry · No · $1']);
 expect([...document.querySelectorAll('.market-chart-average')].map(node=>node.getAttribute('style'))).toEqual(['color: var(--ds-outcome-no);']);
 expect(screen.getByRole('table',{name:/Verified curve price data/}).textContent?.match(/\$1 \/ 1,000 tokens/g)).toHaveLength(2);
 // Contract v3-r2 §216 keeps the entry/payout sentence as one micro line under the plot.
 expect(document.querySelector('.market-chart-plot + .market-chart-footnote')?.textContent).toBe('Earlier entry at a lower price buys more tokens. Final payout depends on the resolved pool.');
});
test('R3 control: every legend item carries its series dash + marker, so K8, K8 with No goal at ID2 and K4 with No goal at ID1 legends stay unambiguous',()=>{
 const configs=[Array.from({length:8},(_,index)=>({index,label:`Outcome ${index}`})),Array.from({length:8},(_,index)=>({index,label:index===2?'No goal':`Outcome ${index}`})),Array.from({length:4},(_,index)=>({index,label:index===1?'No goal':`Outcome ${index}`}))];
 for(const options of configs){
  const data=history(options.flatMap(item=>[1,2].map(slot=>point(slot,q64,{outcome_id:String(item.index)}))));data.page.binding.outcome_ids=options.map(item=>String(item.index));
  render(<MarketChart history={data} outcomes={options} marketId={marketId} termsHash={termsHash}/>);
  const lines=screen.getAllByTestId('price-line'),items=[...document.querySelectorAll('.market-chart-legend-item')];
  expect(items).toHaveLength(options.length);
  const triples=items.map((item,index)=>{const swatch=item.querySelector('line');expect(swatch,`legend swatch ${options[index]!.label}`).toBeTruthy();expect(swatch!.getAttribute('stroke-dasharray')).toBe(lines[index]!.getAttribute('stroke-dasharray'));return `${item.getAttribute('data-outcome-role')}|${item.querySelector('[data-marker]')?.getAttribute('data-marker')}|${swatch!.getAttribute('stroke-dasharray')}`;});
  expect(new Set(triples).size,triples.join(' ; ')).toBe(options.length);
  cleanup();
 }
});
test('terminal or archive markets label legend prices as last verified, never current; live markets stay unlabelled',()=>{
 const data=history([timed(1,q64),timed(1,q64,'1'),timed(2,7n*q64/4n),timed(2,5n*q64/4n,'1')]),legend=()=>document.querySelector('.market-chart-legend')!.textContent;
 render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash}/>);expect(legend()).toBe('Yes1.750No1.250');cleanup();
 render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash} archive/>);expect(legend()).toBe('YesLast1.750NoLast1.250');cleanup();
 const result={kind:'result',status:'resolved',market_id:marketId,terms_hash:termsHash,wallet};
 render(<MarketAnalyticsChart data={{history:data,positions:null,profits:{page:data.page,rows:[result]},multiples:null} as never} marketId={marketId} termsHash={termsHash} outcomes={outcomes} outcome={0}/>);
 expect(legend()).toBe('YesLast1.750NoLast1.250');expect([...document.querySelectorAll('svg .market-chart-axis')].map(node=>node.textContent)).not.toContain('Now');
});
