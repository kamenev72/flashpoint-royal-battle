/** Synthetic read-owner inputs only; no admission slot is a match minute. */
import {afterEach,expect,test,vi} from 'vitest';
import {act,cleanup,render,screen,within} from '@testing-library/react';
import type {MarketsProjection,NativeTermsInput} from '@flashpoint/client';
import raw from '../../../clients/ts/tests/fixtures/market-projection.json';
import {MatchTimeline} from '../src/markets/match-timeline';
import {marketDisplay} from '../src/display/teams';
afterEach(cleanup);
function fixture(){
 const p=structuredClone(raw) as MarketsProjection;p.freshness='fresh';p.finalized_current=true;
 p.match={period:'second_half',clock_ms:'3300000',score:[1,1],timeline:[{side:1,period:1,clock_ms:'600000',confirmed:true,valid:true},{side:2,period:2,clock_ms:'3240000',confirmed:true,valid:true}],healthy:true,var_active:false};
 for(const row of p.markets){row.original_terms.question.period=2;row.original_terms.opening_clock_ms='3000000';row.observed!.status='open';}
 return p;
}
function view(p:MarketsProjection,rows:readonly NativeTermsInput[]=p.markets,verified=true){return <MatchTimeline match={p.match} projection={p} rows={rows} selected={rows[0]} names={['Team 1','Team 2']} display={row=>verified?marketDisplay(row,{marketId:row.market_id,termsHash:row.terms_hash} as Parameters<typeof marketDisplay>[1]):undefined}/>;}
test('bar has canonical milestones, exact observed minute and goals, not slot-derived time',()=>{
 render(view(fixture()));const bar=screen.getByRole('region',{name:'Match timeline'});for(const label of ['KO','HT','FT','55′','10′ · Team 1 · 1 – 0','54′ · Team 2 · 1 – 1'])expect(within(bar).getByText(label)).toBeTruthy();
 expect(bar.textContent).not.toContain('18446744073709551615');expect(bar.querySelector('[data-current-market-window]')).not.toBeNull();
});
test.each([['stale','STALE · AS OF 55′'],['unknown','FRESHNESS UNKNOWN · AS OF 55′']] as const)('%s keeps source playhead honestly labelled',(freshness,label)=>{
 const p=fixture();p.freshness=freshness;render(view(p));expect(screen.getByText(label)).toBeTruthy();expect(screen.getByText(label).getAttribute('data-freshness')).toBe(freshness);
});
test('missing minute, invalid goal minute and unconfirmed goal are hidden',()=>{
 const p=fixture();p.match!.clock_ms=null;p.match!.timeline[0]!.clock_ms='not-a-clock';p.match!.timeline[1]!.confirmed=false;render(view(p));expect(screen.queryByText(/Now ·/)).toBeNull();expect(screen.queryByText(/Team 1 · 1/)).toBeNull();expect(screen.queryByText(/Team 2 · 1/)).toBeNull();expect(screen.queryByText(/Unknown/)).toBeNull();
});
test.each(['unverified','past-ft','unknown-cutoff','binding-mismatch'] as const)('%s terms do not draw a market window',kind=>{
 const p=fixture();if(kind==='past-ft')p.markets[0]!.original_terms.opening_clock_ms='5460000';if(kind==='unknown-cutoff')p.markets[0]!.original_terms.question.cutoff=1;if(kind==='binding-mismatch')p.markets[0]!.original_terms.fixture_id='92';
 const ui=render(view(p,p.markets,kind!=='unverified'));expect(ui.container.querySelector('[data-current-market-window]')).toBeNull();
});
test('half-time window comes from terms, and remaining full-time window is separate',()=>{
 const p=fixture();p.markets[0]!.original_terms.question.period=1;p.markets[0]!.original_terms.opening_clock_ms='600000';render(view(p));expect(screen.getByText(/^Opened 10′ at /).textContent).toContain('closes HT');expect(document.querySelector('[data-current-market-window]')!.getAttribute('data-deadline')).toBe('HT');
});
test('full-time terms can prove a window opened before half-time',()=>{const p=fixture();p.markets[0]!.original_terms.opening_clock_ms='600000';render(view(p));expect(document.querySelector('[data-current-market-window]')?.getAttribute('data-deadline')).toBe('FT');});
test('stoppage label stays exact while first-half marker stays at HT edge',()=>{const p=fixture();p.match!.period='first_half';p.match!.clock_ms='3060000';render(view(p));expect(screen.getByText('45+6′')).toBeTruthy();expect((document.querySelector('.ds3-mtl-now') as HTMLElement).style.left).toBe('50%');});
test('ambiguous duplicate goal tuple is hidden instead of counted twice',()=>{const p=fixture();p.match!.timeline.push({...p.match!.timeline[0]!});render(view(p));expect(screen.queryByText(/10′ · Team 1/)).toBeNull();expect(screen.getByText('54′ · Team 2')).toBeTruthy();});
test('unbound match details and a goal after the source clock provide no display proof',()=>{const p=fixture();p.match!.timeline[1]!.clock_ms='3600000';const ui=render(view(p));expect(screen.queryByText(/60′ · Team 2/)).toBeNull();p.markets[0]!.original_terms.fixture_id='92';ui.rerender(view(p));expect(screen.queryByRole('region',{name:'Match timeline'})).toBeNull();});
test.each(['resolved','void','paused'] as const)('sibling %s stays a canonical grey link',status=>{
 const p=fixture();p.markets[1]!.observed!.status=status;render(view(p));const link=within(screen.getByRole('region',{name:'Match timeline'})).getByRole('link');expect(link.getAttribute('href')).toBe(`/markets/${p.markets[1]!.market_id}`);expect(link.className).toContain('ds3-mtl-lane');expect(link.getAttribute('data-status')).toBe(status);
 expect(link.textContent).toContain(status==='resolved'?'✓ Yes':status==='void'?'Void':'Paused');expect(document.querySelectorAll('[data-current-market-window]')).toHaveLength(1);
});
test('missing sibling read list, goal score proof and current match invent nothing',()=>{
 const p=fixture();p.match!.score=[3,2];const ui=render(view(p,[p.markets[0]!]));expect(within(screen.getByRole('region',{name:'Match timeline'})).queryByRole('link')).toBeNull();expect(screen.getByText('10′ · Team 1')).toBeTruthy();expect(screen.queryByText('10′ · Team 1 · 1 – 0')).toBeNull();
 delete p.match;ui.rerender(view(p));expect(screen.queryByRole('region',{name:'Match timeline'})).toBeNull();
});
// DS3.3 MatchTimeline v3 (DS3.3-DELTA row 3): staircase lanes, lightning, open-to-deadline, proven cut, honest states.
function live(p:MarketsProjection){p.history_class='local_archive';p.finalized_current=true;p.source={reliability:'reliable',healthy:true,error:null};return p;}
function v3(p:MarketsProjection,extra:Partial<Parameters<typeof MatchTimeline>[0]>={}){return <MatchTimeline match={p.match} projection={p} rows={p.markets} selected={p.markets[0]} names={['Team 1','Team 2']} display={row=>marketDisplay(row,{marketId:row.market_id,termsHash:row.terms_hash} as Parameters<typeof marketDisplay>[1])} {...extra}/>;}
test('v3 header counts verified rows and observed status only; archive never says live',()=>{
 const p=live(fixture());const ui=render(v3(p,{archive:false}));const bar=screen.getByRole('region',{name:'Match timeline'});
 expect(within(bar).getByRole('heading',{name:'In this match'})).toBeTruthy();expect(within(bar).getByText('2 markets · 2 live')).toBeTruthy();
 ui.rerender(v3(p,{archive:true}));expect(within(bar).getByText('2 markets · 2 open')).toBeTruthy();expect(bar.querySelector('.ds3-mtl')!.hasAttribute('data-warning')).toBe(false);
 p.freshness='stale';ui.rerender(v3(p,{archive:true}));expect(bar.querySelector('.ds3-mtl')!.hasAttribute('data-warning')).toBe(true);p.freshness='fresh';
 p.markets[1]!.observed!.status='resolved';ui.rerender(v3(p,{archive:false}));expect(within(bar).getByText('2 markets · 1 live')).toBeTruthy();
 ui.rerender(v3(p,{title:null}));expect(within(screen.getByRole('region',{name:'Match timeline'})).queryByRole('heading')).toBeNull();
});
test('v3 lightning only joins a confirmed goal to the market whose verified opening clock it equals',()=>{
 const p=fixture();const ui=render(v3(p));expect(document.querySelectorAll('.ds3-mtl-bolt')).toHaveLength(0);
 for(const row of p.markets)row.original_terms.opening_clock_ms='3240000';ui.rerender(v3(p));
 expect(document.querySelectorAll('.ds3-mtl-bolt')).toHaveLength(1);expect(document.querySelectorAll('.ds3-mtl-conn')).toHaveLength(1);
 p.match!.timeline[1]!.valid=false;p.match!.score=[1,0];ui.rerender(v3(p));expect(document.querySelectorAll('.ds3-mtl-bolt')).toHaveLength(0);
});
test('v3 open lane runs to its deadline: played part up to the source minute, pulse only on a verified minute',()=>{
 const p=fixture();const ui=render(v3(p,{archive:false}));const lane=document.querySelector('[data-current-market-window]') as HTMLElement;
 expect(lane.hasAttribute('data-running')).toBe(true);expect(lane.hasAttribute('data-dot')).toBe(true);expect(lane.hasAttribute('data-pulse')).toBe(true);
 ui.rerender(v3(p,{archive:true}));expect(lane.hasAttribute('data-dot')).toBe(true);expect(lane.hasAttribute('data-pulse')).toBe(false);
 p.freshness='stale';ui.rerender(v3(p,{archive:false}));expect(lane.hasAttribute('data-dot')).toBe(true);expect(lane.hasAttribute('data-pulse')).toBe(false);p.freshness='fresh';
 expect(parseFloat(lane.style.left)).toBeCloseTo(3000000/5400000*100,3);expect(parseFloat(lane.style.width)).toBeCloseTo(100-3000000/5400000*100,3);
 expect(parseFloat(lane.style.getPropertyValue('--np'))).toBeCloseTo(300000/2400000*100,3);
 p.match!.clock_ms=null;ui.rerender(v3(p));const after=document.querySelector('[data-current-market-window]') as HTMLElement;
 expect(after.hasAttribute('data-pulse')).toBe(false);expect(after.style.getPropertyValue('--np')).toBe('0%');expect(document.querySelector('.ds3-mtl-now')).toBeNull();
});
test('v3 closed lane takes the winner colour and is cut only where a confirmed goal proves the close',()=>{
 const p=fixture();const row=p.markets[1]!;row.observed!.status='resolved';row.observed!.winning_outcome=0;row.original_terms.question.side=2;row.original_terms.question.predicate=0;
 const ui=render(v3(p));let link=within(screen.getByRole('region',{name:'Match timeline'})).getByRole('link');
 expect(link.getAttribute('data-outcome-role')).toBe('yes');expect(parseFloat(link.style.width)).toBeCloseTo(240000/5400000*100,3);expect(link.textContent).toContain('resolved 54′');
 p.match!.score=[3,2];ui.rerender(v3(p));link=within(screen.getByRole('region',{name:'Match timeline'})).getByRole('link');
 expect(parseFloat(link.style.width)).toBeCloseTo(100-3000000/5400000*100,3);expect(link.textContent).not.toMatch(/resolved \d/);
 p.match!.score=[1,1];row.observed!.winning_outcome=1;ui.rerender(v3(p));link=within(screen.getByRole('region',{name:'Match timeline'})).getByRole('link');
 expect(link.getAttribute('data-outcome-role')).toBe('no');expect(link.textContent).toContain('resolved FT');
});
test('v3 current lane is outlined, keyboard-focusable and not a self-link unless the hub asks for one',()=>{
 const p=fixture();const ui=render(v3(p));const lane=document.querySelector('[data-current-market-window]') as HTMLElement;
 expect(lane.tagName).toBe('SPAN');expect(lane.tabIndex).toBe(0);expect(lane.hasAttribute('data-current')).toBe(true);expect(lane.textContent).toContain('You are on this market');
 ui.rerender(v3(p,{linkSelected:true}));const linked=document.querySelector('[data-current-market-window]') as HTMLElement;
 expect(linked.tagName).toBe('A');expect(linked.getAttribute('href')).toBe(`/markets/${p.markets[0]!.market_id}`);expect(linked.textContent).toContain('Open market →');
});
test('v3 hover card carries verified question, opening minute and score, deadline from terms and status',()=>{
 const p=fixture();render(v3(p,{archive:false}));const link=within(screen.getByRole('region',{name:'Match timeline'})).getByRole('link');
 const tip=link.querySelector('.ds3-mtl-tip')!;expect(tip.textContent).toContain('Opened 50′ at 1–0 · closes FT');expect(tip.textContent).toContain('Open market →');
 expect(link.getAttribute('aria-label')).toContain('Opened 50′ at 1–0 · closes FT');expect(tip.textContent).not.toMatch(/\d\.\d{3}/);
});
test('v3 hover card shows stored prices only from verified economics bound to that row',()=>{
 const p=fixture(),Q64=1n<<64n,price={reserveR:1n,totalGross:1n,buyCount:1n,outcomes:[{r:0n,s:0n,p:1512n*Q64/1000n+1n},{r:0n,s:0n,p:1338n*Q64/1000n+1n}]};
 const ui=render(v3(p,{archive:false,economics:row=>row.market_id===p.markets[1]!.market_id?price:undefined}));
 expect(within(screen.getByRole('region',{name:'Match timeline'})).getByRole('link').querySelector('.ds3-mtl-tip-s')!.textContent).toBe('Live · YES 1.512 · NO 1.338');
 expect((document.querySelector('[data-current-market-window] .ds3-mtl-tip-s') as HTMLElement).textContent).toBe('Live');
 p.markets[1]!.observed!.status='resolved';ui.rerender(v3(p,{archive:false,economics:()=>price}));expect(within(screen.getByRole('region',{name:'Match timeline'})).getByRole('link').querySelector('.ds3-mtl-tip-s')!.textContent).toBe('✓ Yes won');
});
test('v3 axis tick hides where the now-label really overlaps it; edge score labels are anchored inside the axis',()=>{
 const frames:FrameRequestCallback[]=[];
 const request=vi.spyOn(window,'requestAnimationFrame').mockImplementation(callback=>{frames.push(callback);return frames.length;});
 const rect=(left:number,width:number,top=0,height=10)=>({left,right:left+width,top,bottom:top+height,width,height,x:left,y:top,toJSON(){return {};}}) as DOMRect;
 const spy=vi.spyOn(HTMLElement.prototype,'getBoundingClientRect').mockImplementation(function(this:HTMLElement){
  if(this.classList.contains('ds3-mtl'))return rect(0,358,0,120);
  if(this.classList.contains('ds3-mtl-nowl'))return rect(140,40,38);
  if(this.classList.contains('ds3-mtl-tk'))return this.textContent==='HT'?rect(172,14,40):this.textContent==='KO'?rect(0,14,40):rect(344,14,40);
  if(this.classList.contains('ds3-mtl-gl'))return rect(0,48);
  return rect(0,0);
 });
 try{
  const p=fixture();p.match!.timeline[0]!.clock_ms='0';render(v3(p));
  act(()=>{for(const callback of frames.splice(0))callback(16);});
  const ticks=[...document.querySelectorAll<HTMLElement>('.ds3-mtl-tk')];
  expect(ticks.map(tick=>[tick.textContent,tick.hasAttribute('data-collide')])).toEqual([['KO',false],['HT',true],['FT',false]]);
  expect((document.querySelector('.ds3-mtl-gl') as HTMLElement).dataset.clamp).toBe('start');
 }finally{spy.mockRestore();request.mockRestore();}
});
test('motion: intro runs once per mount and stops; reduced-motion handled in CSS; re-renders never restart it',async()=>{
 vi.useFakeTimers();
 try{
  const p=fixture();const ui=render(v3(p));const root=document.querySelector('.ds3-mtl') as HTMLElement;
  expect(root.hasAttribute('data-intro')).toBe(true);expect(document.querySelector('.ds3-mtl-goal')!.getAttribute('style')).toContain('--dl: 0.00s');
  await act(async()=>{await vi.advanceTimersByTimeAsync(5000);});expect(root.hasAttribute('data-intro')).toBe(false);
  ui.rerender(v3(p,{archive:false}));expect(document.querySelector('.ds3-mtl')!.hasAttribute('data-intro')).toBe(false);
 }finally{vi.useRealTimers();}
});
test('motion: MODEL strike marks only the replayed goal, the lane it closed and the lanes it opened, alternating a/b per key',()=>{
 const p=fixture();const opened=p.markets[0]!,closed=p.markets[1]!;
 opened.original_terms.opening_clock_ms='3240000';
 closed.observed!.status='resolved';closed.observed!.winning_outcome=0;closed.original_terms.question.side=2;closed.original_terms.question.predicate=0;
 const before=structuredClone(p);
 const ui=render(v3(p));expect(document.querySelector('[data-strike],[data-strike-new],[data-strike-closed]')).toBeNull();
 ui.rerender(v3(p,{strike:{key:'1'}}));
 const goals=[...document.querySelectorAll('.ds3-mtl-goal')];expect(goals.map(goal=>goal.getAttribute('data-strike'))).toEqual([null,'a']);
 expect(document.querySelector(`[data-current-market-window]`)!.getAttribute('data-strike-new')).toBe('a');
 expect(within(screen.getByRole('region',{name:'Match timeline'})).getByRole('link').getAttribute('data-strike-closed')).toBe('a');
 ui.rerender(v3(p,{strike:{key:'1'}}));expect(goals[1]!.getAttribute('data-strike')).toBe('a');
 ui.rerender(v3(p,{strike:{key:'2'}}));expect(goals[1]!.getAttribute('data-strike')).toBe('b');
 ui.rerender(v3(p,{strike:{key:'3',goalIndex:0}}));expect(goals.map(goal=>goal.getAttribute('data-strike'))).toEqual(['a',null]);expect(document.querySelector('[data-strike-new]')).toBeNull();
 expect(p).toEqual(before);
});
test('stateLabel={false} keeps the playhead to the source minute, still amber when not live, with the honest label in its title',()=>{
 const p=fixture();p.freshness='stale';const ui=render(v3(p,{stateLabel:false}));
 const label=screen.getByText('55′');expect(label.className).toBe('ds3-mtl-nowl');expect(label.getAttribute('data-freshness')).toBe('stale');expect(label.getAttribute('title')).toBe('STALE · AS OF 55′');
 expect(screen.queryByText('STALE · AS OF 55′')).toBeNull();expect(document.querySelector('.ds3-mtl')!.hasAttribute('data-warning')).toBe(true);
 p.freshness='fresh';ui.rerender(v3(p,{stateLabel:false,archive:true}));expect(screen.getByText('55′').hasAttribute('title')).toBe(false);expect(document.querySelector('.ds3-mtl-block')!.hasAttribute('data-archive')).toBe(true);
 ui.rerender(v3(p,{archive:true}));p.freshness='unknown';ui.rerender(v3(p));expect(screen.getByText('FRESHNESS UNKNOWN · AS OF 55′')).toBeTruthy();
});
