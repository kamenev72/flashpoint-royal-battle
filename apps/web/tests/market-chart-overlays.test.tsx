import {act,cleanup,render} from '@testing-library/react';
import {afterEach,expect,test,vi} from 'vitest';
import {MarketChart,chartGoals,chartSettleSecond,type ChartOverlays} from '../src/markets/market-chart';
import {defaultChartSettings} from '../src/markets/market-tools';
import type {MatchMoment} from '../src/markets/time-control';
import {history,K,marketId,outcomes,q64,resetTimedRows,termsHash,timedRow,wallet} from './fixtures/chart-history';
afterEach(()=>{cleanup();resetTimedRows();vi.unstubAllGlobals();document.documentElement.style.fontSize='';});
const defaults=defaultChartSettings([0,1]);
function rows(){return [timedRow(1680,0,500),timedRow(1680,1,800),timedRow(1860,0,710,{authority:wallet,gross_micro:'1200000',shares_q64:(2n*q64).toString()}),timedRow(1860,1,580),timedRow(2040,0,730),timedRow(2040,1,510)];}
const moments:readonly MatchMoment[]=[
 {id:'goal-28',kind:'goal',at:{minute:28,sub:null},side:1,score:[1,0],valid:true,review:null},
 {id:'goal-38',kind:'goal',at:{minute:38,sub:null},side:2,score:[1,1],valid:true,review:null},
 {id:'goal-42',kind:'goal',at:{minute:42,sub:null},side:1,score:[2,1],valid:true,review:{until:{minute:44,sub:null}}},
 {id:'goal-43',kind:'goal',at:{minute:43,sub:null},side:2,score:[2,2],valid:false,review:null},
];
const chart=(cutoffSecond:number,overlays?:ChartOverlays,selectedOutcome=0)=><MarketChart history={history(rows())} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} settings={defaults} selectedOutcome={selectedOutcome} now={Number(K)*1000} matchAxis={{evidence:'model',kickoffUnix:K,fromMinute:28,toMinute:45,cutoffSecond}} overlays={overlays}/>;
const goals=()=>[...document.querySelectorAll('[data-testid=goal-marker]')].map(node=>node.textContent);

test('goal_markers_never_leak_ahead_of_the_scrubber_and_skip_the_birth_goal',()=>{
 const overlays={goals:chartGoals(moments)},ui=render(chart(2279,overlays));
 expect(goals()).toEqual([]);
 ui.rerender(chart(2280,overlays));expect(goals()).toEqual(['1-1 38′']);
 // A reviewed goal shows only when its review ends; an invalid goal never shows.
 ui.rerender(chart(2580,overlays));expect(goals()).toEqual(['1-1 38′']);
 ui.rerender(chart(2640,overlays));expect(goals()).toEqual(['1-1 38′','2-1 42′']);
});
test('late MODEL goal caption anchors inward at 320px and 200% text',()=>{
 let deliver:ResizeObserverCallback|undefined;
 class FakeRO {constructor(callback:ResizeObserverCallback){deliver=callback;}observe(){}disconnect(){}unobserve(){}}
 vi.stubGlobal('ResizeObserver',FakeRO);document.documentElement.style.fontSize='32px';
 const data=history([timedRow(4080,0,500),timedRow(4080,1,800),timedRow(5280,0,710)]);
 render(<MarketChart history={data} outcomes={outcomes} marketId={marketId} termsHash={termsHash} wallet={wallet} settings={defaults} selectedOutcome={0} now={Number(K)*1000} matchAxis={{evidence:'model',kickoffUnix:K,fromMinute:68,toMinute:90,cutoffSecond:5400}} overlays={{goals:[{second:5280,visibleSecond:5280,label:'2-2 88′'}]}}/>);
 act(()=>deliver?.([{contentRect:{width:280,height:250}} as ResizeObserverEntry],{} as ResizeObserver));
 const marker=document.querySelector('[data-testid=goal-marker]')!;
 const line=marker.querySelector('line')!,label=marker.querySelector('text')!;
 expect(label.textContent).toBe('2-2 88′');
 expect(label.getAttribute('text-anchor')).toBe('end');
 expect(Number(label.getAttribute('x'))).toBeLessThan(Number(line.getAttribute('x1')));
});
test('settle moment belongs to the selected market and rejects unrelated or malformed events',()=>{
 const events:readonly MatchMoment[]=[
  {id:'var',kind:'pause',marketId,reason:'var_review',at:{minute:35,sub:null}},
  {id:'foreign',kind:'settle',marketId:'d'.repeat(64),at:{minute:36,sub:null}},
  {id:'answer',kind:'pause',marketId,reason:'answer_known',at:{minute:38,sub:'post'}},
  {id:'settle',kind:'settle',marketId,at:{minute:39,sub:null}},
 ];
 expect(chartSettleSecond(events,marketId)).toBe(2280);
 expect(chartSettleSecond(events,'e'.repeat(64))).toBeNull();
 expect(chartSettleSecond([events[0]!,events[1]!],marketId)).toBeNull();
 expect(chartSettleSecond([{id:'invalid',kind:'settle',marketId,at:{minute:131,sub:null}}],marketId)).toBeNull();
});
test('settle_line_shows_the_decided_payout_per_share_only_when_provided_and_the_user_holds_the_side',()=>{
 const ui=render(chart(2100));expect(document.querySelector('[data-testid=settle-line]')).toBeNull();
 const settle={winner:0,payoutPerShareQ64:(1448n*q64+999n)/1000n,visibleSecond:2100};
 ui.rerender(chart(2100,{settle}));expect(document.querySelector('[data-testid=settle-line]')!.textContent).toContain('Settle 1.448');expect(document.querySelector('.market-chart-average')).toBeTruthy();
 ui.rerender(chart(2100,{settle:{winner:1,payoutPerShareQ64:settle.payoutPerShareQ64,visibleSecond:2100}}));expect(document.querySelector('[data-testid=settle-line] text')!.textContent).toBe('Settle 0.000');
 ui.rerender(chart(2100,{settle},1));expect(document.querySelector('[data-testid=settle-line]')).toBeNull();
});
test('future answer never changes replay settle line, accessible text or Y domain before its moment',()=>{
 const base={winner:0,payoutPerShareQ64:(1448n*q64+999n)/1000n,visibleSecond:2280};
 const changed={winner:1,payoutPerShareQ64:99n*q64,visibleSecond:2280};
 const ui=render(chart(2279,{settle:base}));
 const economics=()=>{const svg=document.querySelector('svg[data-point-count]')!;return {settle:svg.querySelector('[data-testid=settle-line]')?.outerHTML??null,y:[...svg.querySelectorAll('text.market-chart-axis[aria-label]')].map(node=>node.parentElement?.outerHTML),desc:svg.querySelector('desc')?.textContent,viewBox:svg.getAttribute('viewBox'),lines:[...svg.querySelectorAll('[data-testid=price-line]')].map(node=>node.getAttribute('d'))};};
 const before=economics();expect(before.settle).toBeNull();
 ui.rerender(chart(2279,{settle:changed}));expect(economics()).toEqual(before);
 ui.rerender(chart(2280,{settle:base}));expect(economics().settle).toContain('Settle 1.448');
 const admitted=economics();ui.rerender(chart(2280,{settle:changed}));expect(economics()).not.toEqual(admitted);
 ui.rerender(chart(2279,{settle:changed}));expect(economics()).toEqual(before);
});
test('model_time_chart_drops_the_entry_footnote',()=>{
 render(chart(2100));expect(document.querySelector('.market-chart-footnote')).toBeNull();expect(document.body.textContent).not.toContain('Earlier entry');
});
