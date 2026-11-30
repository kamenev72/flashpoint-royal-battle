import {Profiler,useLayoutEffect} from 'react';
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,expect,test,vi} from 'vitest';
import * as Chart from '../src/markets/market-chart';
import {MarketAnalyticsChart} from '../src/markets/market-view';
import {defaultChartSettings} from '../src/markets/market-tools';
import type {TimeSnapshot} from '../src/markets/time-control';
import {exact64,findLeaks,forbiddenAfter,history,K,marketId,outcomes,price,q64,resetTimedRows,termsHash,timedRow,wallet} from './fixtures/chart-history';
import {formatUsd} from '../src/display/format';
import {formatTokensExactQ64} from '../src/display/tokens';
afterEach(()=>{cleanup();resetTimedRows();vi.unstubAllGlobals();vi.useRealTimers();});
const defaults=defaultChartSettings([0,1]);
const axis=(cutoffSecond:number,fromMinute=28,toMinute=45)=>({evidence:'model' as const,kickoffUnix:K,fromMinute,toMinute,cutoffSecond});
const dataOf=(data:ReturnType<typeof history>)=>({history:data,positions:null,profits:null,multiples:null} as never);
function rows(){return [timedRow(1680,0,500),timedRow(1680,1,800),timedRow(1800,0,600),timedRow(1800,1,750),timedRow(1860,0,710,{authority:wallet,gross_micro:'1200000',shares_q64:(2n*q64).toString()}),timedRow(1860,1,580),timedRow(1980,0,1499,{stored_p_q64:((14996n*q64+9999n)/10000n).toString()}),timedRow(1980,1,530),timedRow(2040,0,730),timedRow(2040,1,510),timedRow(2400,0,2718,{stored_p_q64:((2718281n*q64+999999n)/1000000n).toString(),authority:wallet,gross_micro:'7777777',shares_q64:(5n*q64).toString()}),timedRow(2400,1,660),timedRow(2520,0,2900),timedRow(2520,1,3141,{stored_p_q64:((3141592n*q64+999999n)/1000000n).toString()})];}
const props=(data:ReturnType<typeof history>,cutoffSecond:number)=>({history:data,outcomes,marketId,termsHash,wallet,settings:defaults,now:Number(K)*1000,matchAxis:axis(cutoffSecond)});
function replayEconomics(){const svg=document.querySelector('svg[data-point-count]')!;const attributes=(selector:string,names:readonly string[])=>[...svg.querySelectorAll(selector)].map(node=>names.map(name=>node.getAttribute(name)));
 return {viewBox:svg.getAttribute('viewBox'),desc:svg.querySelector('desc')?.textContent,y:attributes('text.market-chart-axis[aria-label]',['x','y','aria-label']),grid:attributes('.market-chart-grid',['x1','x2','y1','y2']),paths:attributes('[data-testid=price-line]',['d']),areas:attributes('[data-testid=price-area]',['d']),window:attributes('text.market-chart-axis:not([aria-label]):not(.is-playhead)',['x','text-anchor']),hit:attributes('.market-chart-hit',['x','width']),playhead:attributes('.market-chart-playhead',['x1']),averages:[...svg.querySelectorAll('.market-chart-average')].map(node=>node.outerHTML),averageReadouts:[...document.querySelectorAll('.market-chart-avg-readout')].map(node=>node.textContent),entryDots:attributes('circle.market-chart-entry',['cx','cy','data-entry-key']),expanded:document.querySelector('.market-chart')?.getAttribute('data-expanded'),table:document.querySelector('.market-chart-table')?.className,status:document.querySelector('.market-chart-state')?.textContent};}
function leaks(data:ReturnType<typeof history>,cutoffSecond:number){
 // A past-derived Y tick may happen to spell a future price. The paired-history oracle above proves its causality.
 const visible=document.body.cloneNode(true) as HTMLElement;
 for(const tick of visible.querySelectorAll('svg text.market-chart-axis[aria-label]'))tick.parentElement?.remove();
 for(const desc of visible.querySelectorAll('svg desc'))desc.textContent=desc.textContent?.replace(/Y axis ticks: .*? USDC per 1K tokens\./,'Y axis ticks derived from admitted prices.')??'';
 return findLeaks(visible.innerHTML,forbiddenAfter(data.rows,K+BigInt(cutoffSecond)));
}
function plot(){return screen.getByRole('group',{name:/arrow keys/});}
function snapshot(minute=30):TimeSnapshot{return {minute,sub:null,committed:{minute,sub:null},period:'first_half',score:[1,0],varActive:false,dragging:false,playing:false,follow:true,held:false,speed:1,selectedMarketId:marketId,projectionSeq:'100'};}
function control(){let value=snapshot();const listeners=new Set<()=>void>();return {subscribe:(fn:()=>void)=>{listeners.add(fn);return()=>{listeners.delete(fn);};},getSnapshot:()=>value,kickoffUnix:K,marketWindow:(_id:string)=>({fromMinute:28,toMinute:45}),emit:(patch:Partial<TimeSnapshot>)=>{value={...value,...patch};for(const listener of listeners)listener();}};}

test('D1 production ResizeObserver observes a plot that appears after null history and cleans up',()=>{
 const observed:Element[]=[],disconnect=vi.fn();let deliver:((entries:ResizeObserverEntry[])=>void)|undefined;
 class FakeRO{constructor(callback:ResizeObserverCallback){deliver=entries=>callback(entries,this as unknown as ResizeObserver);}observe(node:Element){observed.push(node);}disconnect=disconnect;unobserve(){};}
 vi.stubGlobal('ResizeObserver',FakeRO);
 const data=history(rows()),ui=render(<Chart.MarketChart {...props(data,1800)} history={null} matchAxis={undefined}/>);
 ui.rerender(<Chart.MarketChart {...props(data,1800)} matchAxis={undefined}/>);
 expect(observed).toContain(document.querySelector('.market-chart-plot'));
 act(()=>{deliver?.([{contentRect:{width:900,height:360}} as ResizeObserverEntry]);});
 expect(screen.getByRole('img',{name:'Verified curve price history'}).getAttribute('viewBox')).toBe('0 0 900 360');
 ui.unmount();expect(disconnect).toHaveBeenCalledTimes(1);
});
test('D3 settings reset before the first layout commit of a market switch and keep DOM nodes',()=>{
 const data=history(rows()),commits:number[]=[];function Probe(){useLayoutEffect(()=>{commits.push(document.querySelectorAll('.market-chart-table-scroll').length);});return null;}
 const chart=(id:string,data:ReturnType<typeof history>)=><><MarketAnalyticsChart data={dataOf(data)} marketId={id} termsHash={termsHash} outcomes={outcomes} wallet={wallet} outcome={0}/><Probe/></>;
 const ui=render(chart(marketId,data)),node=document.querySelector('.market-chart-plot'),button=screen.getByRole('button',{name:'Chart settings'});
 fireEvent.click(button);fireEvent.click(screen.getByRole('checkbox',{name:'Table view'}));expect(document.querySelector('.market-chart-table-scroll')).toBeTruthy();
 const id='d'.repeat(64),other=history(data.rows.map(row=>({...row,market_id:id})));other.page.binding.market_id=id;
 ui.rerender(chart(id,other));expect(commits.at(-1)).toBe(0);expect(document.querySelector('.market-chart-plot')).toBe(node);expect(screen.getByRole('button',{name:'Chart settings'})).toBe(button);expect(node?.querySelector('svg')).toBeTruthy();
});
test('MODEL reuses stateless chart table rows while every cell follows the selected market and cutoff',()=>{
 const otherId='d'.repeat(64),otherTerms='e'.repeat(64);
 const first=history([timedRow(1680,0,500),timedRow(1800,0,600,{authority:wallet,gross_micro:'1000000',shares_q64:q64.toString()}),timedRow(2400,1,3141)]);
 const secondRows=[timedRow(1680,1,800),timedRow(1800,1,2500,{authority:wallet,gross_micro:'2000000',shares_q64:q64.toString()}),timedRow(1980,0,1700),timedRow(2400,1,5000)].map(row=>({...row,market_id:otherId,terms_hash:otherTerms}));
 const second=history(secondRows);second.page.binding.market_id=otherId;second.page.binding.terms_hash=otherTerms;
 const cells=()=>[...document.querySelectorAll('.market-chart-table tbody tr')].map(row=>[...row.children].map(cell=>cell.textContent));
 const nodes=()=>[...document.querySelectorAll('.market-chart-table tbody tr')];
 const view=(data:ReturnType<typeof history>,id:string,hash:string,cutoff:number,table:boolean,evidence:'model'|'verified'='model')=><Chart.MarketChart {...props(data,cutoff)} marketId={id} termsHash={hash} selectedOutcome={1} settings={{...defaults,table}} matchAxis={{...axis(cutoff),evidence}}/>;
 const expectedSecond=[
  ['28′ · #1','No',exact64(price(800)),'—'],
  ['30′ · #2','No',exact64(price(2500)),`${formatUsd(2_000_000n)} / ${formatTokensExactQ64(q64)} tokens`],
  ['33′ · #3','Yes',exact64(price(1700)),'—'],
 ];
 for(const table of [false,true]){
  const ui=render(view(first,marketId,termsHash,2100,table)),original=nodes();expect(original).toHaveLength(2);
  const region=table?screen.getByRole('region',{name:/scrollable/}):null;
  if(region){region.focus();region.scrollLeft=31;expect(document.activeElement).toBe(region);}
  expect(screen.getByRole('table',{name:/MODEL curve price data/})).toBeTruthy();
  ui.rerender(view(second,otherId,otherTerms,2100,table));expect(cells()).toEqual(expectedSecond);expect(nodes()[0]).toBe(original[0]);expect(nodes()[1]).toBe(original[1]);
  if(region){expect(screen.getByRole('region',{name:/scrollable/})).toBe(region);expect(document.activeElement).toBe(region);expect(region.scrollLeft).toBe(31);}
  ui.rerender(view(second,otherId,otherTerms,1800,table));expect(cells()).toEqual(expectedSecond.slice(0,2));expect(nodes()[0]).toBe(original[0]);expect(document.querySelector('.market-chart-table')?.textContent).not.toContain(exact64(price(1700)));
  ui.rerender(view(first,marketId,termsHash,2100,table));expect(cells()).toHaveLength(2);expect(cells()[0]).toEqual(['28′ · #1','Yes',exact64(price(500)),'—']);expect(nodes()[0]).toBe(original[0]);
  ui.rerender(view(second,otherId,otherTerms,1680,table));expect(cells()).toEqual(expectedSecond.slice(0,1));expect(document.querySelector('.market-chart-table')?.textContent).not.toContain(exact64(price(2500)));
  ui.unmount();cleanup();
 }
 // Verified replay retains causal row identity; the ordinal reuse is MODEL-only.
 const ui=render(view(first,marketId,termsHash,2100,false,'verified')),original=nodes();
 ui.rerender(view(second,otherId,otherTerms,2100,false,'verified'));expect(nodes()[0]).not.toBe(original[0]);expect(cells()).toEqual(expectedSecond);
 ui.unmount();cleanup();
 // Production UTC history also keeps its causal keys when no replay axis exists.
 const production=(data:ReturnType<typeof history>,id:string,hash:string)=><Chart.MarketChart {...props(data,2100)} marketId={id} termsHash={hash} selectedOutcome={1} settings={{...defaults,table:true}} matchAxis={undefined}/>;
 const live=render(production(first,marketId,termsHash)),liveRows=nodes();
 live.rerender(production(second,otherId,otherTerms));expect(nodes()[0]).not.toBe(liveRows[0]);expect(cells()).toHaveLength(second.rows.length);
});
test('cutoff hides future values in series, exact table, entry basis, Avg title, aria and desc',()=>{
 const data=history(rows());render(<Chart.MarketChart {...props(data,2100)} settings={{...defaults,table:true}}/>);
 expect(leaks(data,2100)).toEqual([]);expect(document.querySelector('svg[data-point-count]')?.getAttribute('data-point-count')).toBe('10');
 const playhead=Number(document.querySelector('.market-chart-playhead')?.getAttribute('x1'));
 for(const path of screen.getAllByTestId('price-line')){const numbers=path.getAttribute('d')!.match(/-?\d+(?:\.\d+)?/g)!.map(Number);for(let i=0;i<numbers.length;i+=2)expect(numbers[i]).toBeLessThanOrEqual(playhead+.01);}
 expect(document.querySelector('desc')?.textContent).toContain('At 35′');expect(document.querySelector('desc')?.textContent).not.toContain('Latest');
 const cells=[...document.querySelectorAll('tbody tr td:first-child')].map(node=>node.textContent);expect(cells.every(text=>/^(28|30|31|33|34)′ · #\d+$/.test(text!))).toBe(true);
});
test('sweep every seven seconds hides all future rows and fences previous live announcements',()=>{
 const data=history(rows()),ui=render(<Chart.MarketChart {...props(data,1560)}/>);
 for(let second=1560;second<=2820;second+=7){fireEvent.keyDown(plot(),{key:'End'});ui.rerender(<Chart.MarketChart {...props(data,second)}/>);expect(leaks(data,second),String(second)).toEqual([]);expect(document.querySelector('svg[data-point-count]')?.getAttribute('data-point-count')).toBe(String(data.rows.filter(row=>BigInt(row.block_time!)<=K+BigInt(second)).length));for(const ghost of document.querySelectorAll('[data-testid=entry-ghost]'))expect(ghost.textContent).toBe('You');}
});
test('keyboard and pointer inspection are limited to past anchors, with a synchronous backward fence',()=>{
 const data=history(rows()),ui=render(<Chart.MarketChart {...props(data,1980)}/>);
 fireEvent.keyDown(plot(),{key:'End'});expect(document.querySelector('.market-chart-legend-time')?.textContent).toBe('33′');fireEvent.keyDown(plot(),{key:'ArrowRight'});expect(document.querySelector('.market-chart-legend-time')?.textContent).toBe('33′');fireEvent.keyDown(plot(),{key:'Home'});expect(document.querySelector('.market-chart-legend-time')?.textContent).toBe('28′');
 fireEvent.keyDown(plot(),{key:'End'});ui.rerender(<Chart.MarketChart {...props(data,1800)}/>);expect(document.querySelector('[aria-live]')?.textContent).toBe('');expect(document.querySelector('.market-chart-legend-time')?.textContent).toBe('30′');
 const hit=document.querySelector('.market-chart-hit')!,head=document.querySelector('.market-chart-playhead')!;expect(Number(hit.getAttribute('width'))).toBeCloseTo(Number(head.getAttribute('x1'))-Number(hit.getAttribute('x')),5);
});
test('fixed X geometry survives later cutoffs while Y admits only past prices',()=>{
 const data=history(rows()),ui=render(<Chart.MarketChart {...props(data,1800)}/>);
 const fixed=()=>[...document.querySelectorAll('.market-chart-axis:not(.is-playhead):not([aria-label])')].map(node=>[node.textContent,node.getAttribute('x')]);const baseline=fixed(),viewBox=document.querySelector('svg[data-point-count]')!.getAttribute('viewBox'),startX=screen.getAllByTestId('price-line').map(path=>path.getAttribute('d')!.match(/^M ([^ ]+)/)?.[1]);
 for(const second of [1920,2520]){ui.rerender(<Chart.MarketChart {...props(data,second)}/>);expect(fixed()).toEqual(baseline);expect(document.querySelector('svg[data-point-count]')!.getAttribute('viewBox')).toBe(viewBox);expect(screen.getAllByTestId('price-line').map(path=>path.getAttribute('d')!.match(/^M ([^ ]+)/)?.[1])).toEqual(startX);}
});
test('same admitted prefix ignores future price and entry basis until admission, then fences backward',()=>{
 const base=history(rows()),futurePrice=history(base.rows.map(row=>row.block_time===String(K+2520n)&&row.outcome_id==='1'?{...row,stored_p_q64:price(9000).toString()}:row)),futureBasis=history(base.rows.map(row=>row.block_time===String(K+2400n)&&row.authority===wallet?{...row,gross_micro:'9876543',shares_q64:(9n*q64).toString()}:row));
 const ui=render(<Chart.MarketChart {...props(base,2100)}/>),past=replayEconomics();
 for(const changed of [futurePrice,futureBasis]){
  ui.rerender(<Chart.MarketChart {...props(changed,2100)}/>);expect(replayEconomics()).toEqual(past);
  ui.rerender(<Chart.MarketChart {...props(base,2580)}/>);const admitted=replayEconomics();
  ui.rerender(<Chart.MarketChart {...props(changed,2580)}/>);expect(replayEconomics()).not.toEqual(admitted);
  ui.rerender(<Chart.MarketChart {...props(changed,2100)}/>);expect(replayEconomics()).toEqual(past);
 }
 ui.rerender(<Chart.MarketChart {...props(base,1560)}/>);expect(document.querySelectorAll('text.market-chart-axis[aria-label]')).toHaveLength(0);expect(document.querySelector('desc')?.textContent).toContain('Y axis awaits a past price');
});
test('replay Y labels stay approximate when abbreviated at 200% text, with exact accessible ticks',()=>{
 let deliver:((entries:ResizeObserverEntry[])=>void)|undefined;
 class FakeRO{constructor(callback:ResizeObserverCallback){deliver=entries=>callback(entries,this as unknown as ResizeObserver);}observe(){}disconnect(){}unobserve(){}}
 vi.stubGlobal('ResizeObserver',FakeRO);
 const large=history([timedRow(1680,0,10n**18n),timedRow(1800,0,2n*10n**18n)]),tiny=history([timedRow(1680,0,null,{stored_p_q64:'1',availability:'available',unknown_reasons:[]}),timedRow(1800,0,null,{stored_p_q64:'2',availability:'available',unknown_reasons:[]})]);
 const ui=render(<Chart.MarketChart {...props(large,1800)}/>);
 const check=(maxChars:number)=>{const svg=document.querySelector('svg[data-point-count]')!,desc=svg.querySelector('desc')!.textContent!,labels=[...svg.querySelectorAll('text.market-chart-axis[aria-label]')];expect(labels.length).toBeGreaterThan(0);for(const label of labels){const exact=label.getAttribute('aria-label')!.replace(' USDC per 1K tokens',''),visual=label.textContent!;expect(label.parentElement!.querySelector('title')!.textContent).toContain(exact);expect(desc).toContain(exact);expect(visual.length).toBeLessThanOrEqual(maxChars);if(visual!==exact&&exact.length>maxChars)expect(visual).toMatch(/^≈/);}return labels.map(label=>label.textContent);};
 try{
  document.documentElement.style.fontSize='32px';act(()=>deliver?.([{contentRect:{width:320,height:320}} as ResizeObserverEntry]));expect(check(7).some(label=>label?.startsWith('≈'))).toBe(true);
  ui.rerender(<Chart.MarketChart {...props(tiny,1800)}/>);check(7);
  ui.rerender(<Chart.MarketChart {...props(large,1800)}/>);document.documentElement.style.fontSize='48px';act(()=>deliver?.([{contentRect:{width:280,height:320}} as ResizeObserverEntry]));expect(check(4)).toContain('≈…');
 }finally{document.documentElement.style.removeProperty('font-size');}
});
test('future own Buy ghosts disclose minute and type regardless of side, basis, availability or hidden outcome',()=>{
 const base=history(rows()),future=base.rows.find(row=>row.block_time===String(K+2400n)&&row.authority===wallet)!;
 const changed=history(base.rows.map(row=>row===future?{...row,outcome_id:'1',gross_micro:'9999999',shares_q64:null,stored_p_q64:null,availability:'unavailable' as const,unknown_reasons:['missing_price']}:row));
 const settings={...defaults,visibleOutcomes:[0]},ui=render(<Chart.MarketChart {...props(base,2100)} settings={settings}/>);
 const ghost=()=>[...document.querySelectorAll('[data-testid=entry-ghost]')].map(node=>node.outerHTML),before=ghost();expect(before).toHaveLength(1);expect(before[0]).toContain('data-minute="40"');expect(before[0]).toContain('>You</text>');expect(before[0]).not.toMatch(/outcome-role|9999999|7777777/);
 ui.rerender(<Chart.MarketChart {...props(changed,2100)} settings={settings}/>);expect(ghost()).toEqual(before);
 ui.rerender(<Chart.MarketChart {...props(changed,2460)} settings={settings}/>);ui.rerender(<Chart.MarketChart {...props(changed,2100)} settings={settings}/>);expect(ghost()).toEqual(before);
});
test('a future hidden-side trade cannot change replay table visibility or empty-state copy',()=>{
 const past=timedRow(1680,0,500),future=timedRow(2400,0,900),base=history([past,future]),hidden=history([past,{...future,outcome_id:'1'}]),settings={...defaults,visibleOutcomes:[0]};
 const ui=render(<Chart.MarketChart {...props(base,1800)} settings={settings}/>),atOne=replayEconomics();ui.rerender(<Chart.MarketChart {...props(hidden,1800)} settings={settings}/>);expect(replayEconomics()).toEqual(atOne);
 ui.rerender(<Chart.MarketChart {...props(base,1560)} settings={settings}/>);const atZero=replayEconomics();expect(atZero.status).toBe('No trades yet.');ui.rerender(<Chart.MarketChart {...props(hidden,1560)} settings={settings}/>);expect(replayEconomics()).toEqual(atZero);
 const futureOnly=history([future]),otherSide=history([{...future,outcome_id:'1'}]);ui.rerender(<Chart.MarketChart {...props(futureOnly,1560)} settings={settings}/>);const empty=replayEconomics();expect(empty.status).toBe('No trades yet.');ui.rerender(<Chart.MarketChart {...props(otherSide,1560)} settings={settings}/>);expect(replayEconomics()).toEqual(empty);
});
test('minute labels include window ticks and replace boundary ticks with one playhead',()=>{
 const data=history(rows()),ui=render(<Chart.MarketChart {...props(data,1860)}/>);expect([...document.querySelectorAll('.market-chart-axis')].map(node=>node.textContent)).toEqual(expect.arrayContaining(['28′','35′','45′','31′']));expect(document.querySelector('.is-playhead')?.textContent).toBe('31′');
 ui.rerender(<Chart.MarketChart {...props(data,1680)}/>);expect([...document.querySelectorAll('.market-chart-axis')].filter(node=>node.textContent==='28′')).toHaveLength(1);
 ui.rerender(<Chart.MarketChart {...props(data,2700)}/>);expect([...document.querySelectorAll('.market-chart-axis')].filter(node=>node.textContent==='45′')).toHaveLength(1);
 const win={minX:K+4080n,maxX:K+5400n,from:68,to:90},px=(x:bigint)=>60+Number(x-win.minX)/Number(win.maxX-win.minX)*570;expect(Chart.matchTicks(win,K+4200n,70,px,label=>label.length*6.7,60,630).map(t=>t.label)).toContain('80′');
 const short={minX:K+5280n,maxX:K+5400n,from:88,to:90};expect(Chart.matchTicks(short,K+5280n,88,x=>60+Number(x-short.minX)/120*570,label=>label.length*6.7,60,630).map(t=>t.label)).toEqual(['88′','90′']);
});
test('legend uses truncated current prices, and Last only after the window ends',()=>{
 const data=history(rows()),ui=render(<Chart.MarketChart {...props(data,1860)} archive/>);expect(document.querySelector('.market-chart-legend')?.textContent).toBe('Yes0.710No0.58031′');
 ui.rerender(<Chart.MarketChart {...props(data,1980)} archive/>);expect(document.querySelector('.market-chart-legend')?.textContent).toContain('Yes1.499');
 ui.rerender(<Chart.MarketChart {...props(data,3600)} archive/>);expect(document.querySelector('.market-chart-legend')?.textContent).toContain('Last');expect(document.querySelector('.market-chart-legend-time')?.textContent).toBe('45′');
});
test('future wallet entry is a neutral ghost and Avg uses only filled past entries',()=>{
 const data=history(rows()),ui=render(<Chart.MarketChart {...props(data,2100)}/>);expect(screen.getAllByRole('button',{name:/Your entry/})).toHaveLength(1);/* operator 2026-10-14 round 2 (4b): the MODEL marker describes minute · side · paid · shares · paid÷shares and keeps its visible tooltip. */const you=screen.getByRole('button',{name:'Your entry 1'}),tip=document.getElementById(you.getAttribute('aria-describedby')!)!.textContent;expect(tip).toMatch(/^31′ · Yes · paid 1\.20 · [\d,.]+ tokens · [\d.]+ \/ 1K tokens$/);expect(document.querySelector('svg .market-chart-entry title')!.textContent).toBe(tip);expect(screen.getByTestId('entry-ghost').getAttribute('data-minute')).toBe('40');expect(screen.getByTestId('entry-ghost').getAttribute('aria-hidden')).toBe('true');expect(screen.getByTestId('entry-ghost').textContent).toBe('You');expect(document.querySelector('.market-chart-avg-label')?.textContent).toBe('Avg 0.600');expect(leaks(data,2100)).toEqual([]);
 fireEvent.focus(screen.getByRole('button',{name:/Your entry/}));ui.rerender(<Chart.MarketChart {...props(data,1800)}/>);expect(document.querySelector('.market-chart-entry-basis')).toBeNull();
 ui.rerender(<Chart.MarketChart {...props(data,2400)}/>);expect(screen.getAllByRole('button',{name:/Your entry/})).toHaveLength(2);expect(screen.queryByTestId('entry-ghost')).toBeNull();expect(document.querySelector('.market-chart-avg-label')?.textContent).toBe('Avg 1.283');
});
test('scrubbing has no draw/jump/sparks/flash; only a new wallet entry pops once',()=>{
 vi.useFakeTimers({toFake:['setTimeout','clearTimeout','Date']});const data=history(rows()),ui=render(<Chart.MarketChart {...props(data,1800)}/>);
 for(const second of [1860,1980,2100,2400,2520,2700]){ui.rerender(<Chart.MarketChart {...props(data,second)}/>);expect(document.querySelector('svg[data-point-count]')?.getAttribute('data-draw')).toBe('instant');expect(document.querySelectorAll('.market-chart-entry.is-fresh')).toHaveLength(0);}
 const fresh=timedRow(2100,0,1800,{authority:wallet,gross_micro:'1100000',shares_q64:q64.toString()}),changed=history([...data.rows,fresh].sort((a,b)=>Number(BigInt(a.block_time!)-BigInt(b.block_time!))));ui.rerender(<Chart.MarketChart {...props(changed,2100)}/>);expect(document.querySelectorAll('.market-chart-entry.is-fresh')).toHaveLength(1);expect(document.querySelectorAll('.market-chart-jump,.market-chart-sparks i,.is-flash')).toHaveLength(0);act(()=>vi.advanceTimersByTime(5000));expect(document.querySelectorAll('.market-chart-entry.is-fresh,.market-chart-jump,.market-chart-sparks i,.is-flash')).toHaveLength(0);
});
test('equal-second rows are past together and null gaps remain broken',()=>{
 const data=history([timedRow(1680,0,500),timedRow(1800,0,600),timedRow(1800,1,700),timedRow(1900,0,null),timedRow(1950,0,800)]),ui=render(<Chart.MarketChart {...props(data,1800)}/>);expect(document.querySelector('svg[data-point-count]')?.getAttribute('data-point-count')).toBe('3');ui.rerender(<Chart.MarketChart {...props(data,1950)}/>);expect(document.querySelectorAll('.market-chart-series[data-outcome-role=yes] [data-testid=price-line]')).toHaveLength(1);expect(document.querySelectorAll('.market-chart-series[data-outcome-role=yes] [data-testid=price-point]')).toHaveLength(1);expect(Chart.pastCount([],1n)).toBe(0);expect(Chart.pastCount([{x:1n},{x:1n},{x:1n}],1n)).toBe(3);
});
test('invalid windows, cutoffs, identity, times and oversized histories fail closed',()=>{
 const original=history(rows()),cases:[ReturnType<typeof history>,ReturnType<typeof axis>,string][]=[];
 for(const [from,to] of [[45,45],[28.5,45],[-1,45],[28,131]])cases.push([original,axis(1800,from,to),'Replay window is unavailable.']);for(const cutoff of [NaN,-5,1.5])cases.push([original,axis(cutoff),'Replay minute is unavailable.']);
 for(const second of [1659,2760])cases.push([history([timedRow(second,0,712)]),axis(1800),'Replay price history is outside this market window.']);cases.push([history([timedRow(1800,0,712),timedRow(1700,1,817)]),axis(1800),'Replay price history is out of order.']);cases.push([history([timedRow(1800,0,712,{block_time:null})]),axis(1800),'Replay price history is out of order.']);
 cases.push([history(Array.from({length:1001},(_,i)=>timedRow(1680+Math.floor(i/20),0,712))),axis(1800),'Replay price history is too long to draw.']);const wrong=history(rows());wrong.page.binding.market_id='d'.repeat(64);cases.push([wrong,axis(1800),'Price history is unavailable.']);
 for(const [data,matchAxis,reason] of cases){render(<Chart.MarketChart {...props(data,1800)} matchAxis={matchAxis}/>);expect(document.querySelector('[data-state=unavailable]')?.textContent).toContain(reason);expect(screen.queryByRole('img')).toBeNull();expect(findLeaks(document.body.innerHTML,forbiddenAfter(data.rows,K-1n))).toEqual([]);cleanup();}
 const tc={...control(),marketWindow:()=>null};render(<MarketAnalyticsChart data={dataOf(original)} marketId={marketId} termsHash={termsHash} outcomes={outcomes} outcome={0} timeline={tc}/>);expect(screen.getByRole('status').textContent).toBe('Replay window is unavailable.');
});
test('cutoff helpers distinguish pre/post, reject malformed inputs and label point minutes by floor',()=>{
 expect([Chart.matchCutoffSecond(28,'pre'),Chart.matchCutoffSecond(28,'post'),Chart.matchCutoffSecond(28,null)]).toEqual([1679,1680,1680]);expect([Chart.playheadMinute(1679),Chart.playheadMinute(1680)]).toEqual([28,28]);expect([Chart.pointMinute(K,K+1679n),Chart.pointMinute(K,K+1680n),Chart.pointMinute(K,K+1739n)]).toEqual([27,28,28]);
 for(const [m,sub] of [[12.5,null],[-1,null],[131,null],[0,'pre'],[Infinity,null],[28,'later']] as const)expect(Chart.matchCutoffSecond(m,sub as never)).toBeNaN();
});
test('timeline ready/pending/zero-market states keep the same plot and tools until no market',()=>{
 const data=history(rows()),tc=control(),ui=render(<MarketAnalyticsChart data={dataOf(data)} marketId={marketId} termsHash={termsHash} outcomes={outcomes} wallet={wallet} outcome={0} timeline={tc}/>),node=document.querySelector('.market-chart-plot'),button=screen.getByRole('button',{name:'Chart settings'});
 ui.rerender(<MarketAnalyticsChart data={null} marketId={'d'.repeat(64)} termsHash={termsHash} outcomes={outcomes} wallet={wallet} outcome={0} timeline={tc}/>);expect(document.querySelector('.market-chart-plot')).toBe(node);expect(screen.getByRole('button',{name:'Chart settings'})).toBe(button);expect(screen.getByRole('status').textContent).toBe('Loading price history…');expect(document.querySelector('.market-chart-legend')?.textContent).toBe('');expect(screen.queryByRole('img')).toBeNull();
 ui.rerender(<MarketAnalyticsChart data={null} marketId={null} termsHash={null} outcomes={outcomes} wallet={wallet} outcome={0} timeline={tc} emptyLabel="Market opens at kickoff"/>);expect(document.querySelector('.market-chart-plot')).toBe(node);expect(screen.getByRole('status').textContent).toBe('Market opens at kickoff');expect(screen.queryByRole('button',{name:'Chart settings'})).toBeNull();
});
test('timeline subscription observes only cutoff seconds and keeps the open settings popover',async()=>{
 const data=history(rows()),tc=control();let commits=0;render(<Profiler id="chart" onRender={()=>{commits++;}}><MarketAnalyticsChart data={dataOf(data)} marketId={marketId} termsHash={termsHash} outcomes={outcomes} wallet={wallet} outcome={0} timeline={tc}/></Profiler>);
 // Count store updates after the initial UI has settled.
 await act(async()=>{});const count=commits;act(()=>tc.emit({minute:31}));expect(commits).toBe(count+1);act(()=>tc.emit({minute:31}));expect(commits).toBe(count+1);act(()=>tc.emit({playing:true,speed:4}));expect(commits).toBe(count+1);act(()=>tc.emit({sub:'pre'}));expect(commits).toBe(count+2);
 fireEvent.click(screen.getByRole('button',{name:'Chart settings'}));for(let minute=32;minute<42;minute++)act(()=>tc.emit({minute,sub:null}));expect(screen.getByRole('dialog',{name:'Chart settings'})).toBeTruthy();
});
test('D1 time pending to ready reuses the observed plot and one observer instance',()=>{
 const instances:{nodes:Element[];disconnect:ReturnType<typeof vi.fn>}[]=[];class FakeRO{nodes:Element[]=[];disconnect=vi.fn();constructor(_callback:ResizeObserverCallback){instances.push(this);}observe(node:Element){this.nodes.push(node);}unobserve(){};}
 vi.stubGlobal('ResizeObserver',FakeRO);const data=history(rows()),ui=render(<Chart.MarketChart {...props(data,1800)} history={null}/>),node=document.querySelector('.market-chart-plot');expect(node).toBeTruthy();ui.rerender(<Chart.MarketChart {...props(data,1800)}/>);expect(document.querySelector('.market-chart-plot')).toBe(node);expect(instances).toHaveLength(1);expect(instances[0]!.nodes).toEqual([node]);ui.unmount();expect(instances[0]!.disconnect).toHaveBeenCalledTimes(1);
});
// Dense MODEL entries keep exact dots and move both visible labels into a wrapping, focusable rail.
test('model_close_entries_keep_visible_names_and_exact_dots',()=>{
 const mine={authority:wallet,gross_micro:'1200000',shares_q64:(2n*q64).toString()};
 const data=history([timedRow(1680,0,500),timedRow(1680,1,800),timedRow(1860,0,600,mine),timedRow(1880,0,600,mine),timedRow(1880,1,580)]);
 render(<Chart.MarketChart {...props(data,2100)}/>);
 const you=screen.getAllByRole('button',{name:/^Your entry/});expect(you).toHaveLength(2);
 expect(document.querySelector('.market-chart-entry-rail')?.querySelectorAll('.market-chart-you')).toHaveLength(2);
 expect(you.map(button=>button.querySelector('.market-chart-you-label')?.textContent)).toEqual(['You 1 · 31′','You 2 · 31′']);
 expect(you.map(button=>button.getAttribute('aria-label'))).toEqual(['Your entry 1','Your entry 2']);
 for(const button of you)expect(document.getElementById(button.getAttribute('aria-describedby')!)?.textContent).toBe('31′ · Yes · paid 1.20 · 2,000 tokens · 0.600 / 1K tokens');
 expect(document.querySelectorAll('svg .market-chart-entry')).toHaveLength(2);
 for(const [index,button] of you.entries()){
  fireEvent.focus(button);
  const selected=document.querySelectorAll('svg .market-chart-entry[data-selected=true]');
  expect(selected).toHaveLength(1);
  expect(selected[0]?.getAttribute('data-entry-key')).toBe(button.getAttribute('data-entry-key'));
  expect(document.querySelector('.market-chart-entry-selection')).not.toBeNull();
  expect(document.querySelector('.market-chart-entry-basis')?.textContent).toContain(`Your entry ${index+1} · 31′`);
 }
});

test('MODEL holds each available price to the shared cutoff without adding trade rows or bridging unavailable tails',()=>{
 const data=history([timedRow(1680,0,500),timedRow(1680,1,800),timedRow(1800,0,600),timedRow(1900,1,null)]),ui=render(<Chart.MarketChart {...props(data,1860)}/>);
 const check=()=>{const head=Number(document.querySelector('.market-chart-playhead')!.getAttribute('x1'));for(const tail of screen.getAllByTestId('price-hold'))expect(Number(tail.getAttribute('x2'))).toBeCloseTo(head);};check();expect(screen.getAllByTestId('price-hold')).toHaveLength(2);expect(document.querySelector('svg[data-point-count]')!.getAttribute('data-point-count')).toBe('3');ui.rerender(<Chart.MarketChart {...props(data,1950)}/>);check();expect(screen.getAllByTestId('price-hold')).toHaveLength(1);expect(document.querySelector('[data-replay-head="1"]')).toBeNull();ui.rerender(<Chart.MarketChart {...props(data,3600)}/>);expect(Number(screen.getByTestId('price-hold').getAttribute('x2'))).toBeLessThanOrEqual(640);
});

test('playback integration animates admitted geometry and pause/backward restore the exact cutoff synchronously',()=>{
 let n=0;const frames=new Map<number,FrameRequestCallback>();vi.stubGlobal('requestAnimationFrame',(fn:FrameRequestCallback)=>{frames.set(++n,fn);return n;});vi.stubGlobal('cancelAnimationFrame',(id:number)=>frames.delete(id));const tick=(at:number)=>act(()=>{const run=[...frames.values()];frames.clear();run.forEach(fn=>fn(at));});
 const data=history(rows()),ui=render(<Chart.MarketChart {...props(data,1800)} replayDuration={500}/>),x=()=>Number(document.querySelector('.market-chart-playhead')!.getAttribute('x1')),start=x();ui.rerender(<Chart.MarketChart {...props(data,1860)} replayDuration={500}/>);expect(x()).toBe(start);tick(0);tick(250);const halfway=x();expect(halfway).toBeGreaterThan(start);expect(leaks(data,1860)).toEqual([]);ui.rerender(<Chart.MarketChart {...props(data,1860)} replayDuration={0}/>);expect(x()).toBeGreaterThan(halfway);expect(frames.size).toBe(0);ui.rerender(<Chart.MarketChart {...props(data,1800)} replayDuration={500}/>);expect(x()).toBe(start);expect(leaks(data,1800)).toEqual([]);expect(frames.size).toBe(0);
});
