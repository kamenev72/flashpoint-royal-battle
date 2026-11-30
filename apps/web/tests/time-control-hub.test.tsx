/** Public synthetic rendering fixtures; SDK verification is real. */
import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import {verifyNativeTerms,type MarketsProjection,type NativeTermsInput} from '@flashpoint/client';
import {LiveHub} from '../src/home/live-hub';
import {AppShell} from '../src/components/app-shell';
import {marketDisplay} from '../src/display/teams';
import {termsIdentity,type MatchMoment,type MatchTimeControl,type ScriptMarket,type TimeSnapshot} from '../src/markets/time-control';
import {nativeProjection} from './fixtures/synthetic-wallet';
beforeEach(()=>vi.stubGlobal('crypto',webcrypto));afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();});
const nativeInput=({market_id,terms_hash,question_key,original_terms}:NativeTermsInput):NativeTermsInput=>({market_id,terms_hash,question_key,original_terms});
async function fixture(empty=false){
 const p=structuredClone(nativeProjection);p.markets=p.markets.slice(0,2);p.match={period:'first_half',clock_ms:'1800000',score:[1,0],timeline:[],var_active:false,healthy:true};
 const proofs=await Promise.all(p.markets.map(row=>verifyNativeTerms(nativeInput(row),{mode:'direct'})));const displays=new Map<string,ReturnType<typeof marketDisplay>>();for(const [index,row] of p.markets.entries()){const display=marketDisplay(row,proofs[index]!);displays.set(termsIdentity(row),display);displays.set(JSON.stringify([row.market_id,row.terms_hash,row.question_key,row.original_terms]),display);}
 const markets:ScriptMarket[]=p.markets.map((row,index)=>({marketId:row.market_id,terms:nativeInput(row),question:displays.get(termsIdentity(row))!.question,kind:index===0?'equalizer':'next_goal',period:1,birth:{minute:28,sub:'post'},end:{minute:45,sub:'post'},followRank:index===0?0:1}));
 let snapshot:TimeSnapshot={minute:30,sub:null,committed:{minute:30,sub:null},score:[1,0],period:'first_half',varActive:false,dragging:false,playing:false,follow:true,held:false,speed:1,selectedMarketId:empty?null:markets[0]!.marketId,projectionSeq:'10'};const listeners=new Set<()=>void>();
 const moments:MatchMoment[]=markets.map(m=>({id:'birth-'+m.marketId,kind:'birth',at:m.birth,marketId:m.marketId,family:m.kind,period:m.period,followRank:m.followRank,question:m.question}));
 const set=(patch:Partial<TimeSnapshot>)=>{snapshot={...snapshot,...patch};listeners.forEach(listener=>listener());};
 const control:MatchTimeControl={subscribe:listener=>{listeners.add(listener);return()=>{listeners.delete(listener);};},getSnapshot:()=>snapshot,getEntries:()=>({revision:0,entries:[]}),getMoments:()=>moments,markets,kickoffUnix:0n,evidence:{label:'MODEL PREVIEW · scripted match and order flow',currency:'TEST USDC',wallet:'MODEL wallet'},seek:()=>{},stepMoment:()=>{},play:()=>{},pause:()=>{},setSpeed:()=>{},setFollow:vi.fn(follow=>set({follow})),selectMarket:()=>true,resetEntries:()=>{},setHold:()=>{}};
 const onSelect=vi.fn();const props={projection:{...p,markets:empty?[]:p.markets} as MarketsProjection,rows:empty?[]:p.markets,displays,selectedId:empty?null:markets[0]!.marketId,panel:<div>Panel owner</div>,timeline:{control,binding:p.markets[0],onSelect,ready:true}};
 return {p,props,control,set,onSelect,markets,displays};
}
test('TC hub has compact scoreboard, its own scrubber and reserved slots without legacy context',async()=>{
 const f=await fixture();render(<LiveHub {...f.props}/>);expect(document.querySelector('section[data-time-control][data-ds-density="compact"]')).not.toBeNull();expect(document.querySelector('.ds35-model-label .ui-visually-hidden')?.textContent).toBe(f.control.evidence.label);expect(document.querySelector('.ds35-model-chip')?.textContent).toBe('MODEL · scripted replay');expect(document.querySelector('.ds35-model-label')?.getAttribute('title')).toBe(f.control.evidence.label);expect(screen.getByRole('slider')).toBeTruthy();expect(document.querySelector('.market-area-chips')).toBeNull();expect(document.querySelector('.market-area-chart .ds35-follow-switch')).not.toBeNull();expect(document.querySelector('.market-area-chart')).not.toBeNull();expect(document.querySelector('.market-area-position')).not.toBeNull();expect(screen.queryByRole('navigation',{name:'Match context'})).toBeNull();expect(screen.queryByRole('button',{name:'Model preview: replay goal'})).toBeNull();
});
test('zero market hub uses only a verified same-fixture binding',async()=>{
 const f=await fixture(true);render(<LiveHub {...f.props}/>);expect(screen.getByLabelText('Current score').textContent).toBe('1 – 0');expect(screen.getAllByText('Market opens at kickoff')).toHaveLength(1);expect(screen.queryByRole('heading',{level:1})).toBeNull();expect(screen.getByRole('switch',{name:'Follow new markets'})).toBeTruthy();cleanup();
 const foreign=structuredClone(f.props.timeline.binding!);foreign.original_terms.fixture_id=(BigInt(foreign.original_terms.fixture_id)+1n).toString();expect(foreign.original_terms.fixture_id).not.toBe(f.p.fixture_id);render(<LiveHub {...f.props} timeline={{...f.props.timeline,binding:foreign}}/>);expect(screen.queryByLabelText('Current score')).toBeNull();expect(screen.getByText('Current match details are not available yet.')).toBeTruthy();
});
test('clock consumes frame facts and always says Replay, including Play and VAR',async()=>{
 const f=await fixture();render(<LiveHub {...f.props}/>);expect(screen.getByLabelText('Current minute').textContent).toContain('30′');act(()=>f.set({minute:45,sub:'post',period:'half_time',playing:true}));expect(screen.getByLabelText('Current minute').textContent).toBe('Half-time');act(()=>f.set({minute:90,sub:'post',period:'full_time',varActive:true}));expect(screen.getByLabelText('Current minute').textContent).toBe('Full-time');expect(document.querySelector('.clock-live')).toBeNull();expect(document.querySelector('.match-clock')?.getAttribute('data-state')).toBe('paused');expect(document.body.textContent).not.toMatch(/\bLIVE\b/i);
});
// FP-039 demo fix (operator, 2026-10-14): the cue names the market it points at ("New · Who scores next? 1H — jump in").
// Operator 2026-10-14 round 2: Follow is a switch above the chart (right end of the legend row); the cue shares the question line; no chips strip.
test('Follow is a switch in the chart area and one accessible named NEW MARKET cue sits on the question line',async()=>{
 const f=await fixture();render(<LiveHub {...f.props}/>);const follow=screen.getByRole('switch',{name:'Follow new markets'});expect(follow.getAttribute('aria-checked')).toBe('true');expect(follow.closest('.market-area-chart')).not.toBeNull();fireEvent.click(follow);expect(f.control.setFollow).toHaveBeenCalledWith(false);expect(follow.getAttribute('aria-checked')).toBe('false');
 expect(document.querySelector('.ds35-chips-row')).toBeNull();expect(document.querySelector('.ds35-market-chip')).toBeNull();
 const pill=screen.getByRole('button',{name:/New market: .*Jump in/});expect(pill.textContent).toBe('New · Who scores next? 1H — jump in');expect(pill.getAttribute('aria-label')).toContain(f.markets[1]!.question);expect(pill.closest('[role="status"]')).not.toBeNull();expect(pill.closest('.market-area-question.ds35-question-row')).not.toBeNull();expect(pill.className).not.toContain('ui-button--primary');fireEvent.click(pill);expect(f.onSelect).toHaveBeenCalledWith(f.markets[1]!.marketId);expect(document.querySelectorAll('.ds35-new-market')).toHaveLength(1);act(()=>f.set({minute:33}));expect(document.querySelector('.ds35-new-market')).toBeNull();expect(document.querySelector('.ds35-question-cue')).not.toBeNull();
});
test('selected absent is never a first-row fallback and backward-before-birth hides all questions',async()=>{
 const f=await fixture();const ui=render(<LiveHub {...f.props} selectedId={'f'.repeat(64)}/>);expect(screen.queryByRole('heading',{level:1})).toBeNull();expect(document.body.textContent).toContain('No market is open at this minute');ui.rerender(<LiveHub {...f.props}/>);act(()=>f.set({minute:10,dragging:true,score:[0,0]}));for(const market of f.markets)expect(document.body.innerHTML).not.toContain(market.question);expect(screen.getByLabelText('Current score').getAttribute('aria-live')).toBe('off');
});
test('AppShell optional MODEL nav and onboarding leave default markup intact',()=>{
 const ui=render(<AppShell walletSlot={<span>Wallet</span>}>Body</AppShell>);expect(screen.getByRole('link',{name:'Live'})).toBeTruthy();expect(document.querySelector('.how-it-works-strip')).not.toBeNull();ui.rerender(<AppShell walletSlot={<span>Wallet</span>} onboarding={false} modelLabel="MODEL · TEST USDC" navLabels={{markets:'Match'}}>Body</AppShell>);expect(screen.getByRole('link',{name:'Match'})).toBeTruthy();expect(document.querySelector('.how-it-works-strip')).toBeNull();expect(screen.getByRole('button',{name:'How it works'})).toBeTruthy();expect(screen.getByText('MODEL · TEST USDC')).toBeTruthy();
});
// FP-039 demo fixes (operator, 2026-10-14): a visited market never cues again; "In this match" rows select market and outcome in one click.
test('cue hides after the named market was selected, also after returning to the followed one',async()=>{
 const f=await fixture();const ui=render(<LiveHub {...f.props}/>);expect(document.querySelector('.ds35-new-market')?.textContent).toBe('New · Who scores next? 1H — jump in');
 ui.rerender(<LiveHub {...f.props} selectedId={f.markets[1]!.marketId}/>);expect(document.querySelector('.ds35-new-market')).toBeNull();
 ui.rerender(<LiveHub {...f.props}/>);expect(document.querySelector('.ds35-new-market')).toBeNull();
 // Operator 2026-10-14 round 2: chips removed; the In this match rows carry the order (same birth: follow rank breaks the tie).
 const order=[...document.querySelectorAll('li.ds35-mm-row a.ds35-mm-q')].map(link=>link.getAttribute('href'));expect(order).toEqual([f.markets[0]!.marketId,f.markets[1]!.marketId].map(id=>'/markets/'+id));
});
test('In this match lists compact rows with outcome links and no future result',async()=>{
 const f=await fixture();render(<LiveHub {...f.props}/>);
 // Operator 2026-10-14 round 2: no visible "In this match" heading; the section keeps its accessible name.
 expect(screen.queryByRole('heading',{name:'In this match'})).toBeNull();expect(screen.getByRole('region',{name:'In this match'})).toBeTruthy();const list=screen.getByRole('region',{name:'Markets in this match'});const rows=[...list.querySelectorAll('li.ds35-mm-row')];expect(rows).toHaveLength(2);
 expect(rows.find(row=>row.getAttribute('aria-current')==='true')).toBeTruthy();for(const row of rows)expect(row.querySelector('.ds35-mm-pill')?.textContent).toBe('Open');
 const outcome=list.querySelector<HTMLAnchorElement>(`a.ds35-mm-out[href="/markets/${f.markets[1]!.marketId}?o=0"]`);expect(outcome).not.toBeNull();expect(list.textContent).not.toContain('✓');
 act(()=>f.set({minute:10,dragging:true,score:[0,0]}));expect(screen.queryByRole('region',{name:'Markets in this match'})).toBeNull();
});
// Operator 2026-10-14 round 2: rows show each side's pool share (same data as the split bar); no curve price, no "pays ×".
test('selected open row shows each side pool share and a labelled pool split bar from stored economics',async()=>{
 const f=await fixture(),Q=1n<<64n;render(<LiveHub {...f.props} economics={{reserveR:40_000_000n,totalGross:41_000_000n,buyCount:2n,outcomes:[{r:30_000_000n,s:20n*Q,p:3n*Q/2n},{r:10_000_000n,s:10n*Q,p:Q},{r:0n,s:0n,p:Q}]}}/>);
 const row=document.querySelector(`li.ds35-mm-row[aria-current="true"]`)!;const first=row.querySelector<HTMLAnchorElement>('a.ds35-mm-out')!;expect(first.querySelector('b')?.textContent).toBe('75%');expect(first.querySelector('small')).toBeNull();expect(first.getAttribute('aria-label')).toBe('Buy Team 1 · 75% share of pool now (MODEL)');expect(row.querySelector('.ds35-mm-legend')?.textContent).toBe('share of pool');expect(row.textContent).not.toContain('pays');expect(row.textContent).not.toContain('1.500');
 const bar=row.querySelector('.ds35-mm-split')!;expect(bar.getAttribute('aria-label')).toBe('Pool split now: Team 1 75% · Team 2 25% · No goal 0%');expect([...bar.querySelectorAll('span')].map(s=>(s as HTMLElement).style.inlineSize)).toEqual(['75%','25%','0%']);expect(row.querySelectorAll('a.ds35-mm-out')[2]!.querySelector('b')?.textContent).toBe('0%');
 expect(document.querySelectorAll('li.ds35-mm-row .ds35-mm-split')).toHaveLength(1);
});
