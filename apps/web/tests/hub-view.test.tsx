/** HubView (DS3.3 Live hub) display composition over simulated, SDK-shaped fixtures. */
import {readFileSync} from 'node:fs';
import {afterEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import type {ImmutableTerms,MarketsProjection} from '@flashpoint/client';
import type {MatchMarketsProps} from '../src/markets/match-markets';
import {marketDisplay} from '../src/display/teams';
import {nativeProjection} from './fixtures/synthetic-wallet';

const marketsProps:MatchMarketsProps[]=[];
vi.mock('../src/markets/match-markets',()=>({MatchMarkets:(props:MatchMarketsProps)=>{marketsProps.push(props);return <section aria-label="Markets in this match stub"/>;}}));
const {HubView,hubFeed}=await import('../src/home/hub-view');

afterEach(()=>{cleanup();vi.unstubAllGlobals();marketsProps.length=0;});
function fixture(change:(p:MarketsProjection)=>void=()=>{}){
 const p=structuredClone(nativeProjection);
 p.match={period:'first_half',clock_ms:'2100000',score:[1,0],timeline:[{side:1,period:1,clock_ms:'4000',confirmed:true,valid:true}],var_active:false,healthy:true};
 p.freshness='fresh';p.finalized_current=true;change(p);return p;
}
function displays(p:MarketsProjection){
 const map=new Map<string,ReturnType<typeof marketDisplay>>();
 for(const row of p.markets)map.set(JSON.stringify([row.market_id,row.terms_hash,row.question_key,row.original_terms]),marketDisplay(row,{marketId:row.market_id,termsHash:row.terms_hash} as ImmutableTerms));
 return map;
}
function reducedMotion(reduced:boolean){vi.stubGlobal('matchMedia',()=>({matches:reduced,addEventListener(){},removeEventListener(){}}));}

test('local_archive history is labelled archive and never claims LIVE, even when fresh and finalized',()=>{
 const p=fixture();render(<HubView projection={p} rows={p.markets} displays={displays(p)}/>);
 const hub=screen.getByRole('region',{name:'Live hub'});
 expect(hub.getAttribute('data-feed')).toBe('archive');
 expect(screen.getByRole('heading',{level:1,name:'Latest match'})).toBeTruthy();expect(screen.queryByRole('heading',{name:/live now/i})).toBeNull();
 const head=hub.querySelector('.hub-view-head')!;
 expect(head.querySelectorAll('.hub-view-badge')).toHaveLength(1);
 expect(within(head as HTMLElement).getByText('Archive')).toBeTruthy();
 expect(hub.querySelector('.hub-view-badge--live')).toBeNull();expect(head.querySelector('.hub-view-badge')!.textContent).not.toMatch(/live|as of/i);
 expect(screen.getByLabelText('Current score').textContent).toBe('1 – 0');
});

test('stale wins: exactly one Stale status badge without as-of; the scoreboard source line carries the details',()=>{
 const p=fixture(p=>{p.freshness='stale';p.finalized_current=false;});render(<HubView projection={p} rows={p.markets} displays={displays(p)}/>);
 const head=screen.getByRole('region',{name:'Live hub'}).querySelector('.hub-view-head')!;
 expect(within(head as HTMLElement).getByText('Stale')).toBeTruthy();
 expect(head.querySelectorAll('.hub-view-badge--stale')).toHaveLength(1);
 expect(head.textContent).not.toMatch(/as of/i);
 expect(screen.getByRole('region',{name:'Live hub'}).querySelectorAll('.score-label')).toHaveLength(1);
 expect(head.querySelectorAll('.hub-view-badge')).toHaveLength(1);expect(within(head as HTMLElement).queryByText(/archive/i)).toBeNull();
 expect(screen.getByRole('region',{name:'Live hub'}).querySelector('.score-label')?.textContent).toMatch(/STALE · AS OF 35′/);
 expect(screen.getByRole('region',{name:'Live hub'}).querySelector('.ds3-mtl-nowl')?.textContent).toBe('35′');
 expect(screen.getByRole('region',{name:'Live hub'}).getAttribute('data-feed')).toBe('stale');
});

test('LIVE needs non-archive history plus fresh, finalized, healthy, playing source proof',()=>{
 const p=fixture(),match=p.match!;
 expect(hubFeed(p,match,false)).toBe('archive');
 const live={...p,history_class:'live'} as unknown as MarketsProjection;
 expect(hubFeed(live,match,false)).toBe('live');
 expect(hubFeed(live,match,true)).toBe('archive');
 expect(hubFeed({...live,finalized_current:false},match,false)).toBe('unknown');
 expect(hubFeed({...live,freshness:'unknown'},match,false)).toBe('unknown');
 expect(hubFeed(live,{...match,var_active:true},false)).toBe('unknown');
 expect(hubFeed(live,{...match,period:'half_time'},false)).toBe('unknown');
 expect(hubFeed({...live,source:{...live.source,healthy:false}},match,false)).toBe('unknown');
});

test('single-match feed shows honest empty side states and no illustrative mock-up data',()=>{
 const p=fixture();render(<HubView projection={p} rows={p.markets} displays={displays(p)} walletConnected={false}/>);
 const side=screen.getByRole('complementary',{name:'More matches and your positions'});
 expect(within(within(side).getByRole('region',{name:'Other matches'})).getByText('Other matches are not available yet.')).toBeTruthy();
 expect(within(within(side).getByRole('region',{name:'Upcoming'})).getByText('Upcoming matches are not available yet.')).toBeTruthy();
 expect(side.textContent).not.toMatch(/\bEmpty\b/i);
 expect(within(within(side).getByRole('region',{name:'Your open positions'})).getByText('Connect wallet to see your positions.')).toBeTruthy();
 expect(document.body.textContent).not.toMatch(/North Harbour|Riverside|Port Vale|Kingsbridge|18,420|96\.52/);
 expect(document.body.textContent).not.toContain('$0');
});

test('positions slot renders only for a connected wallet; unknown wallet state never asks to connect',()=>{
 const p=fixture(),rows=p.markets,map=displays(p);
 const ui=render(<HubView projection={p} rows={rows} displays={map} walletConnected={false} positionsSlot={<p>Verified positions owner</p>} positionsHref="/profiles/x"/>);
 expect(screen.queryByText('Verified positions owner')).toBeNull();expect(screen.queryByRole('link',{name:'All'})).toBeNull();
 expect(screen.getByText('Connect wallet to see your positions.')).toBeTruthy();
 ui.rerender(<HubView projection={p} rows={rows} displays={map} positionsSlot={<p>Verified positions owner</p>}/>);
 expect(screen.queryByText('Verified positions owner')).toBeNull();expect(screen.queryByText('Connect wallet to see your positions.')).toBeNull();
 expect(screen.getByText('Open positions are not available here yet.')).toBeTruthy();
 ui.rerender(<HubView projection={p} rows={rows} displays={map} walletConnected positionsSlot={<p>Verified positions owner</p>} positionsHref="/profiles/x"/>);
 expect(screen.getByText('Verified positions owner')).toBeTruthy();expect(screen.getByRole('link',{name:'All'}).getAttribute('href')).toBe('/profiles/x');
 ui.rerender(<HubView projection={p} rows={rows} displays={map} walletConnected/>);
 expect(screen.getByText('Open positions are not available here yet.')).toBeTruthy();
});

test('markets accordion lists every market with the featured one first and open, archive-labelled, with row-bound economics',()=>{
 const p=fixture(),economics=vi.fn(()=>null);render(<HubView projection={p} rows={p.markets} displays={displays(p)} economics={economics}/>);
 const last=marketsProps.at(-1)!;
 expect(last.defaultOpenId).toBe(p.markets[0]!.market_id);expect(last.selectedId).toBe(p.markets[0]!.market_id);expect(last.includeSelected).toBe(true);
 expect(last.archive).toBe(true);expect(last.economics).toBe(economics);
 expect(last.title).toBe('Markets in this match');expect(last.rows).toHaveLength(p.markets.length);
 expect(last.display(p.markets[1]!)?.verified).toBe(true);
 render(<HubView projection={p} rows={p.markets} displays={displays(p)} selectedId={p.markets[1]!.market_id}/>);
 expect(marketsProps.at(-1)!.defaultOpenId).toBe(p.markets[1]!.market_id);
});

// FP-060 step 4 (step 3 review): the hub is a real route, so it carries no MODEL replay-goal preview or label.
test('real hub route has no MODEL replay-goal preview; timeline and markets get no strike',()=>{
 const p=fixture();render(<HubView projection={p} rows={p.markets} displays={displays(p)}/>);
 expect(screen.queryByRole('button',{name:/replay goal/i})).toBeNull();
 expect(document.body.textContent).not.toMatch(/MODEL|Model preview/i);
 expect(document.querySelector('.replay-goal')).toBeNull();
 expect(marketsProps.at(-1)!.strike).toBeNull();
 expect(screen.getByLabelText('Current score').textContent).toBe('1 – 0');
});

test('side column empty states use the compact DS3.3 label + reason form',()=>{
 const p=fixture();render(<HubView projection={p} rows={p.markets} displays={displays(p)} walletConnected={false}/>);
 const other=within(screen.getByRole('region',{name:'Other matches'})).getByRole('status');
 expect(other.querySelector('.hub-view-state-label')?.textContent).toBe('Unavailable');expect(other.querySelector('.hub-view-state-line')?.textContent).toBe('Other matches are not available yet.');
 const positions=within(screen.getByRole('region',{name:'Your open positions'})).getByRole('status');
 expect(positions.querySelector('.hub-view-state-label')?.textContent).toBe('Unavailable');
 expect(document.querySelector('.hub-view .data-state')).toBeNull();
});

test('how it works closes the hub in three ordered steps',()=>{
 const p=fixture();render(<HubView projection={p} rows={p.markets} displays={displays(p)}/>);
 const steps=within(screen.getByRole('region',{name:'How Flashpoint works'})).getAllByRole('listitem');
 expect(steps.map(step=>step.querySelector('h3')?.textContent)).toEqual(['Every goal opens a new market','Earlier entry buys more tokens','Winners share the final pool']);
});

test('absent match shows no fabricated score and keeps the hub honest',()=>{
 const p=fixture(p=>{delete p.match;});render(<HubView projection={p} rows={p.markets} displays={displays(p)}/>);
 expect(screen.queryByLabelText('Current score')).toBeNull();
 expect(screen.getByText('Current match details are not available yet.')).toBeTruthy();
});

test('only a proven live feed is titled "Live now"; it then shows the LIVE badge',()=>{
 const p={...fixture(),history_class:'live'} as unknown as MarketsProjection;
 render(<HubView projection={p} rows={p.markets} displays={displays(p)}/>);
 expect(screen.getByRole('heading',{level:1,name:'Live now'})).toBeTruthy();
 expect(screen.getByRole('region',{name:'Live hub'}).getAttribute('data-feed')).toBe('live');
 expect(document.querySelector('.hub-view-badge--live')).not.toBeNull();
});
