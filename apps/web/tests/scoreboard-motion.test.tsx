/** Simulated mounted transitions; this is display evidence, not native admission. */
import {readFileSync} from 'node:fs';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,render,screen} from '@testing-library/react';
import type {MarketsProjection} from '@flashpoint/client';
import raw from '../../../clients/ts/tests/fixtures/market-projection.json';
import {LiveHub,ScoreChangeModelPreview} from '../src/home/live-hub';
import {marketDisplay} from '../src/display/teams';

let intersect:(visible:boolean)=>void=()=>{};
let preference:(reduced:boolean)=>void=()=>{};
let reduced=false;
let css:HTMLStyleElement;
beforeEach(()=>{
 vi.useFakeTimers();reduced=false;
 css=document.createElement('style');css.textContent=readFileSync('src/styles/tokens.css','utf8');document.head.append(css);
 vi.stubGlobal('IntersectionObserver',class {
  constructor(callback:IntersectionObserverCallback){intersect=visible=>callback([{isIntersecting:visible,intersectionRatio:visible?1:0} as IntersectionObserverEntry],this as unknown as IntersectionObserver);}
  observe(){} disconnect(){}
 });
 vi.stubGlobal('matchMedia',()=>({get matches(){return reduced;},addEventListener:(_name:string,callback:(event:MediaQueryListEvent)=>void)=>{preference=value=>{reduced=value;callback({matches:value} as MediaQueryListEvent);};},removeEventListener(){}}));
});
afterEach(()=>{cleanup();css.remove();vi.unstubAllGlobals();vi.useRealTimers();});
function fixture():MarketsProjection {
 const p=structuredClone(raw) as MarketsProjection;
 p.freshness='fresh';p.finalized_current=true;p.source_age_ms='0';p.cursor.seq='10';
 p.match={period:'second_half',clock_ms:'3300000',score:[1,0],timeline:[{side:1,period:1,clock_ms:'4000',confirmed:true,valid:true}],healthy:true,var_active:false};
 for(const row of p.markets)row.observed!.status='open';
 return p;
}
function next(p:MarketsProjection):MarketsProjection {
 const value=structuredClone(p);value.cursor.seq=(BigInt(p.cursor.seq)+1n).toString();value.match!.score=[2,0];value.match!.clock_ms='3360000';
 value.match!.timeline.push({side:1,period:2,clock_ms:'3360000',confirmed:true,valid:true});return value;
}
function view(p:MarketsProjection){
 const displays=new Map(p.markets.map(row=>[JSON.stringify([row.market_id,row.terms_hash,row.question_key,row.original_terms]),marketDisplay(row,{marketId:row.market_id,termsHash:row.terms_hash} as Parameters<typeof marketDisplay>[1])]));
 return <LiveHub projection={p} rows={p.markets} displays={displays} selectedId={p.markets[0]!.market_id} panel={<button>Purchase owner</button>}/>;
}
function mount(p=fixture()) {const ui=render(view(p));act(()=>intersect(true));return ui;}
function effect(){return document.querySelector('[data-score-change]');}
test('local_archive cannot prove a live score change even when fresh and finalized',()=>{const p=fixture(),ui=mount(p);ui.rerender(view(next(p)));expect(screen.getByLabelText('Current score').textContent).toBe('2 – 0');expect(effect()).toBeNull();});
test('mount has exact score and source aria-live immediately, with no effect',()=>{
 mount();expect(screen.getByLabelText('Current score').textContent).toBe('1 – 0');expect(screen.getByLabelText('Current score').getAttribute('aria-live')).toBe('polite');expect(effect()).toBeNull();
});
test('archive duplicate delivery keeps final source text and aria-live with no decorative glyphs',()=>{
 const p=fixture(),ui=mount(p),n=next(p);ui.rerender(view(n));
 expect(screen.getByLabelText('Current score').textContent).toBe('2 – 0');expect(effect()).toBeNull();expect(screen.getByLabelText('Current score').getAttribute('aria-live')).toBe('polite');
 ui.rerender(view(structuredClone(n)));expect(effect()).toBeNull();
 expect(screen.getAllByRole('button',{name:'Purchase owner'})).toHaveLength(1);
 act(()=>vi.advanceTimersByTime(1100));expect(effect()).toBeNull();ui.rerender(view(n));expect(effect()).toBeNull();
});
test('MODEL preview reuses computed token counts/lifetime without claiming a source event',()=>{
 document.documentElement.style.setProperty('--ds-score-trails','2');document.documentElement.style.setProperty('--ds-score-spark-count','7');document.documentElement.style.setProperty('--ds-score-glow','1300ms');
 render(<ScoreChangeModelPreview previous={1} next={2} side={0} evidence="model"/>);expect(screen.getByText('MODEL · Score change preview')).toBeTruthy();expect(effect()!.getAttribute('aria-hidden')).toBe('true');expect(document.querySelectorAll('.ds3-score-trail')).toHaveLength(2);expect(document.querySelectorAll('.ds3-score-spark')).toHaveLength(7);
 act(()=>vi.advanceTimersByTime(1100));expect(effect()).not.toBeNull();act(()=>vi.advanceTimersByTime(200));expect(effect()).toBeNull();
 for(const name of ['trails','spark-count','glow'])document.documentElement.style.removeProperty(`--ds-score-${name}`);
});
test.each(['stale','unknown','paused','unfinalized','unhealthy','unreliable','history-fault','age-unknown','void','unknown-chain','slot-unavailable'] as const)('%s baseline cannot animate on recovery',kind=>{
 const p=fixture();
 if(kind==='stale'||kind==='unknown')p.freshness=kind;
 if(kind==='paused')p.match!.var_active=true;
 if(kind==='unfinalized')p.finalized_current=false;
 if(kind==='unhealthy')p.source.healthy=false;
 if(kind==='unreliable')p.source.reliability='unreliable';
 if(kind==='history-fault')p.source.error='history_fault';
 if(kind==='age-unknown')p.source_age_ms=null;
 if(kind==='void')p.markets[0]!.observed!.status='void';
 if(kind==='unknown-chain')p.chain_status='unknown';
 if(kind==='slot-unavailable')p.context_slot=null;
 const ui=mount(p);ui.rerender(view(next(fixture())));expect(screen.getByLabelText('Current score').textContent).toBe('2 – 0');expect(effect()).toBeNull();
});
test.each(['same-cursor','retrograde','multigoal','no-goal','unconfirmed','cancelled','correction','duplicate-tuple','wrong-side','reordered-history'] as const)('%s change renders final without motion',kind=>{
 const p=fixture(),ui=mount(p),n=next(p);
 if(kind==='same-cursor')n.cursor.seq=p.cursor.seq;
 if(kind==='retrograde')n.cursor.seq='9';
 if(kind==='multigoal'){n.match!.score=[3,0];n.match!.timeline.push({...n.match!.timeline[1]!,clock_ms:'3370000'});}
 if(kind==='no-goal')n.match!.timeline.pop();
 if(kind==='unconfirmed')n.match!.timeline[1]!.confirmed=false;
 if(kind==='cancelled')n.match!.timeline[1]!.valid=false;
 if(kind==='correction')n.match!.timeline[0]!.valid=false;
 if(kind==='duplicate-tuple')n.match!.timeline[1]={...n.match!.timeline[0]!};
 if(kind==='wrong-side')n.match!.timeline[1]!.side=2;
 if(kind==='reordered-history')n.match!.timeline.reverse();
 ui.rerender(view(n));expect(screen.getByLabelText('Current score').textContent).toBe(`${n.match!.score[0]} – ${n.match!.score[1]}`);expect(effect()).toBeNull();
});
test('replay never animates, including mounted score updates',()=>{
 const p=fixture();p.fixture_id='9223372036854775808';for(const row of p.markets)row.original_terms.fixture_id=p.fixture_id;
 const ui=mount(p);ui.rerender(view(next(p)));expect(effect()).toBeNull();expect(screen.getByLabelText('Current score').textContent).toBe('2 – 0');
});
test('fixture rebind resets baseline and does not animate',()=>{
 const p=fixture(),ui=mount(p),n=next(p);n.fixture_id='92';for(const row of n.markets)row.original_terms.fixture_id='92';ui.rerender(view(n));expect(effect()).toBeNull();
});
test('reduced preference live-cancels MODEL preview and does not restart on return',()=>{
 render(<ScoreChangeModelPreview previous={1} next={2} side={0} evidence="model"/>);expect(effect()).not.toBeNull();act(()=>preference(true));expect(effect()).toBeNull();act(()=>preference(false));expect(effect()).toBeNull();
});
test.each([[-1,0],[1,1],[1,3],[1,1.5],[4294967295,4294967296]])('MODEL invalid or correction %s → %s has no motion',(previous,next)=>{render(<ScoreChangeModelPreview previous={previous} next={next} side={0} evidence="model"/>);expect(effect()).toBeNull();});
test('MODEL respects initial reduced motion and cancels pending work on unmount',()=>{
 reduced=true;const ui=render(<ScoreChangeModelPreview previous={0} next={1} side={0} evidence="model"/>);expect(effect()).toBeNull();ui.unmount();reduced=false;
 const enabled=render(<ScoreChangeModelPreview previous={0} next={1} side={0} evidence="model"/>);expect(effect()).not.toBeNull();enabled.unmount();expect(vi.getTimerCount()).toBe(0);
});
test('initial reduced motion, missing observer, and hidden viewport render directly',()=>{
 reduced=true;const p=fixture(),ui=mount(p);ui.rerender(view(next(p)));expect(effect()).toBeNull();ui.unmount();reduced=false;vi.stubGlobal('IntersectionObserver',undefined);
 const second=render(view(p));second.rerender(view(next(p)));expect(effect()).toBeNull();
});
test('viewport exit cancels motion; return establishes a new baseline',()=>{
 const p=fixture(),ui=mount(p);ui.rerender(view(next(p)));expect(effect()).toBeNull();act(()=>intersect(false));expect(effect()).toBeNull();act(()=>intersect(true));
 const n=next(p);n.cursor.seq='12';n.match!.score=[3,0];n.match!.timeline.push({...n.match!.timeline[1]!,clock_ms:'3420000'});ui.rerender(view(n));expect(effect()).toBeNull();
});
test('document visibility return never replays an unseen goal',()=>{
 const p=fixture(),ui=mount(p);Object.defineProperty(document,'visibilityState',{configurable:true,value:'hidden'});act(()=>document.dispatchEvent(new Event('visibilitychange')));ui.rerender(view(next(p)));
 Object.defineProperty(document,'visibilityState',{configurable:true,value:'visible'});act(()=>document.dispatchEvent(new Event('visibilitychange')));expect(effect()).toBeNull();
});
