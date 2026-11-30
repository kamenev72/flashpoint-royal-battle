import {webcrypto} from 'node:crypto';
// Operator 2026-10-25: first goal at 12′, so eq-arg-h1 is born at 12′ post (was 28′).
import {afterEach,beforeAll,expect,test,vi} from 'vitest';
import {act,cleanup,render} from '@testing-library/react';
import base from '../e2e/fixtures/fp020-public.json';
import {createTimelineState,type TimelineState} from '../e2e/fixtures/fp039-timeline';
import {createEnginePort} from '../e2e/fixtures/fp039-engine-port';
import {buildModelSeed} from '../e2e/fixtures/fp039-seed';
import {createMatchTimeControl} from '../e2e/fixtures/fp039-time-control';
import {createModelAnalytics} from '../e2e/fixtures/fp039-analytics';
import {KICKOFF_UNIX,EVIDENCE} from '../e2e/fixtures/fp039-constants';
import {scriptMarketWindowAt} from '../src/markets/time-control';
import {MatchScrubber} from '../src/markets/match-scrubber';
import {scrubGeometry} from '../src/markets/scrub-model';
import {positionRank} from '../src/markets/time-control';
import {MarketAnalyticsChart} from '../src/markets/market-view';
import type {MarketsProjection} from '@flashpoint/client';
let state:TimelineState;const disposers:(()=>void)[]=[];
beforeAll(async()=>{vi.stubGlobal('crypto',webcrypto);state=await createTimelineState();});
afterEach(()=>{cleanup();disposers.splice(0).forEach(fn=>fn());});
async function fixture(minute=35,sub:'pre'|'post'|null=null){const port=createEnginePort(state),seed=await buildModelSeed(base as MarketsProjection,state),control=createMatchTimeControl({port,markets:seed.markets,kickoffUnix:KICKOFF_UNIX,evidence:EVIDENCE,initial:{minute,sub},onCommit:()=> '100',onReset:()=>{},raf:()=>1,caf:()=>{}});disposers.push(control.dispose);const marketWindow=(id:string)=>{const market=seed.markets.find(m=>m.marketId===id);return market?scriptMarketWindowAt(market,control.getMoments(),control.getSnapshot()):null;};return {port,seed,control,marketWindow};}
test('MODEL lane occupancy fits the reserved neutral four-row scrubber track at every stop',async()=>{
 const f=await fixture(0,'pre'),moments=f.control.getMoments();
 const rows=state.stops.map(stop=>scrubGeometry(moments,positionRank(stop)).rows);
 const at=(minute:number)=>rows[state.stops.filter(stop=>stop.minute===minute).at(-1)!.index];
 expect([at(0),at(30),at(68)]).toEqual([1,3,4]);
 expect(Math.max(...rows)).toBe(4);
});
test('original horizon is independent of future actual close; only frame-known terminal events close the window',async()=>{
 const f=await fixture(),eq=f.seed.ids.get('eq-arg-h1')!,ng=f.seed.ids.get('ng-h2')!;
 expect(f.marketWindow(eq)).toMatchObject({fromMinute:12,toMinute:45,closedAt:null});act(()=>f.control.seek(38,{phase:'commit',sub:'pre'}));expect(f.marketWindow(eq)?.closedAt).toBeNull();act(()=>f.control.seek(38,{phase:'commit',sub:'post'}));expect(f.marketWindow(eq)).toMatchObject({toMinute:45,closedAt:{minute:38,sub:'post'}});act(()=>f.control.seek(35,{phase:'drag'}));expect(f.control.getSnapshot().committed.minute).toBe(38);expect(f.marketWindow(eq)?.closedAt).toBeNull();
 act(()=>f.control.seek(88,{phase:'commit',sub:'post'}));expect(f.marketWindow(ng)).toMatchObject({fromMinute:68,toMinute:90,closedAt:null});act(()=>f.control.seek(89,{phase:'commit',sub:'post'}));expect(f.marketWindow(ng)?.closedAt?.minute).toBe(89);
});
test('only born lanes exist; original deadline extends to HT until close, then cap and successor appear, reversible on backward drag',async()=>{
 const f=await fixture(),eq=f.seed.ids.get('eq-arg-h1')!,lead=f.seed.ids.get('lead-ft')!;render(<MatchScrubber control={f.control} names={['England','Argentina']} onSelect={()=>{}}/>);const lane=(id:string)=>document.querySelector<HTMLElement>(`.ds35-scrub-base .ds35-scrub-lane[data-market-id="${id}"]`);
 expect(document.querySelectorAll('.ds35-scrub-base .ds35-scrub-lane')).toHaveLength(3);expect(lane(lead)).toBeNull();expect(parseFloat(lane(eq)!.style.width)).toBeCloseTo((45-12)/90*100);expect(document.querySelector('.ds35-scrub-close')).toBeNull();expect(document.querySelector('[data-when=future]')).toBeNull();expect(document.body.textContent).not.toContain('Who takes the lead');
 act(()=>f.control.seek(38,{phase:'commit',sub:'pre'}));expect(lane(eq)!.querySelector('.ds35-scrub-close')).toBeNull();act(()=>f.control.seek(38,{phase:'commit',sub:'post'}));expect(parseFloat(lane(eq)!.style.width)).toBeCloseTo((38-12)/90*100);expect(lane(eq)!.querySelector('.ds35-scrub-close')).not.toBeNull();expect(lane(lead)).not.toBeNull();
 act(()=>f.control.seek(35,{phase:'drag'}));expect(lane(lead)).toBeNull();expect(lane(eq)!.querySelector('.ds35-scrub-close')).toBeNull();expect(parseFloat(lane(eq)!.style.width)).toBeCloseTo((45-12)/90*100);
});
test('chart keeps HT on its fixed axis, stops at the known close and restores a live window on backward seek',async()=>{
 const f=await fixture(),id=f.seed.ids.get('eq-arg-h1')!,terms=f.seed.terms.get('eq-arg-h1')!,analytics=createModelAnalytics({port:f.port,seed:f.seed,sessionStartUnix:BigInt(Math.floor(Date.now()/1000))}),timeline={...f.control,marketWindow:f.marketWindow};const view=()=> <MarketAnalyticsChart data={analytics.dataAt(id,state.stopAt(f.control.getSnapshot().minute,f.control.getSnapshot().sub??undefined))} marketId={id} termsHash={terms.termsHash} outcomes={terms.outcomes} outcome={0} timeline={timeline}/>;const ui=render(view());
 expect(document.querySelector('desc')!.textContent).toContain('12′ to 45′');const ticks=()=>[...document.querySelectorAll('.market-chart-axis')].map(n=>n.textContent);expect(ticks()).toContain('45′');expect(ticks()).not.toContain('38′');act(()=>f.control.seek(40,{phase:'commit'}));ui.rerender(view());expect(ticks()).toContain('45′');expect(document.querySelector('.market-chart-legend')!.textContent).toContain('Last');expect(document.querySelector('.market-chart-legend-time')!.textContent).toBe('38′');const end=Number(document.querySelector('.market-chart-playhead')!.getAttribute('x1'));expect([...document.querySelectorAll('[data-testid=price-hold]')].every(n=>Number(n.getAttribute('x2'))===end)).toBe(true);act(()=>f.control.seek(35,{phase:'commit'}));ui.rerender(view());expect(document.querySelector('.market-chart-legend')!.textContent).not.toContain('Last');expect(ticks()).toContain('45′');
});
