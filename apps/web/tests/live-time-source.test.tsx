import {afterEach,expect,test} from 'vitest';
import {act,cleanup,render,screen} from '@testing-library/react';
import type {MarketsProjection} from '@flashpoint/client';
import raw from '../../../clients/ts/tests/fixtures/market-projection.json';
import {createLiveTimeSource,projectionMinute} from '../src/markets/live-time-source';
import {LiveTimeBar,readingText} from '../src/markets/live-time-bar';
import {modelReading,modelTimeSource,type MatchTimeSource,type TimeSnapshot} from '../src/markets/time-control';

afterEach(cleanup);
type Match=NonNullable<MarketsProjection['match']>;
function projection(seq:number,match:Partial<Match>|null,patch:Partial<MarketsProjection>={}):MarketsProjection {
 const base=structuredClone(raw) as MarketsProjection;
 return {...base,cursor:{seq:String(seq)},freshness:'fresh',source_age_ms:'1200',
  match:match===null?undefined:{...base.match!,clock_ms:'1800000',period:'first_half',var_active:false,healthy:true,...match},...patch};
}
class Clock {
 t=0;timers=new Map<number,{at:number;fn:()=>void}>();next=1;
 now=()=>this.t;
 setTimer=(fn:()=>void,ms:number)=>{const id=this.next++;this.timers.set(id,{at:this.t+ms,fn});return id;};
 clearTimer=(id:unknown)=>{this.timers.delete(id as number);};
 advance(ms:number){this.t+=ms;for(const [id,timer] of [...this.timers])if(timer.at<=this.t){this.timers.delete(id);timer.fn();}}
}
const live=(clock=new Clock())=>({clock,source:createLiveTimeSource({now:clock.now,setTimer:clock.setTimer,clearTimer:clock.clearTimer,staleAfterMs:30_000})});

test('null projection and a projection without match context read as no clock',()=>{
 const {source}=live();
 expect(source.getReading()).toEqual({minute:null,period:null,freshness:'unknown',state:'off',ageMs:null});
 source.update(null);expect(source.getReading().minute).toBeNull();
 source.update(projection(1,null));
 expect(source.getReading()).toMatchObject({minute:null,period:null,state:'off'});
 source.update(projection(2,{clock_ms:null,period:'first_half'}));
 expect(source.getReading()).toMatchObject({minute:null,period:'first_half',state:'live'});
 expect(readingText(source.getReading())).toBe('Waiting for match clock');
 source.update(null);expect(source.getReading()).toMatchObject({minute:null,period:null,state:'off'});
});

test('minute only: whole minutes from clock_ms, seconds dropped and never extrapolated',()=>{
 expect(projectionMinute('1859999')).toBe(30);expect(projectionMinute('0')).toBe(0);
 for(const bad of [null,undefined,'','-1','01','1.5','99999999999999999999'])expect(projectionMinute(bad)).toBeNull();
 const {clock,source}=live();
 source.update(projection(1,{clock_ms:'1859999'}));
 const first=source.getReading();
 expect(first).toMatchObject({minute:30,period:'first_half',freshness:'fresh',state:'live',ageMs:'1200'});
 expect(readingText(first)).toBe('30′');expect(readingText(first)).not.toMatch(/:/);
 clock.advance(29_000);
 expect(source.getReading()).toBe(first);
 source.update(projection(2,{clock_ms:String(47*60_000+5_000)}));
 expect(readingText(source.getReading())).toBe('45+2′');
 source.update(projection(3,{clock_ms:String(62*60_000),period:'second_half'}));
 expect(source.getReading()).toMatchObject({minute:62,period:'second_half'});
 // A minute without a period stays a bare minute; no period is invented.
 source.update(projection(4,{clock_ms:String(10*60_000),period:null}));
 expect(source.getReading()).toMatchObject({minute:10,period:null,state:'off'});
});

test('stale source: the clock stands at the last minute and staleness is visible',()=>{
 const {source}=live();
 source.update(projection(1,{clock_ms:String(30*60_000)}));
 source.update(projection(2,{clock_ms:String(31*60_000)},{freshness:'stale',source_age_ms:'45000'}));
 expect(source.getReading()).toMatchObject({minute:30,freshness:'stale',state:'stale',ageMs:'45000'});
 source.update(projection(3,{clock_ms:String(33*60_000)},{freshness:'stale'}));
 expect(source.getReading().minute).toBe(30);
 expect(readingText(source.getReading())).toBe('Stale · as of 30′');
 source.update(projection(4,{clock_ms:String(34*60_000),healthy:false}));
 expect(source.getReading()).toMatchObject({minute:30,state:'stale',freshness:'fresh'});
 source.update(projection(5,{clock_ms:String(35*60_000)}));
 expect(source.getReading()).toMatchObject({minute:35,state:'live',freshness:'fresh'});
 // Out-of-order projections never move the clock back.
 source.update(projection(4,{clock_ms:String(20*60_000)}));
 expect(source.getReading().minute).toBe(35);
 source.update(projection(6,{clock_ms:String(36*60_000)},{freshness:'unknown',source_age_ms:null}));
 expect(source.getReading()).toMatchObject({minute:36,state:'unknown'});
 expect(readingText(source.getReading())).toBe('Freshness unknown · as of 36′');
});

// FP-060 Done-when 4 audit: the period stands with the minute, and an unknown shown minute is not replaced by a stale one.
test('stale source: the period stands with the minute; a stale projection never moves it to half-time or the 2nd half',()=>{
 const {source}=live();
 source.update(projection(1,{clock_ms:String(44*60_000),period:'first_half'}));
 source.update(projection(2,{clock_ms:String(45*60_000),period:'half_time'},{freshness:'stale'}));
 expect(source.getReading()).toMatchObject({minute:44,period:'first_half',state:'stale'});
 source.update(projection(3,{clock_ms:String(46*60_000),period:'second_half'},{freshness:'stale'}));
 expect(source.getReading()).toMatchObject({minute:44,period:'first_half',state:'stale'});
 expect(readingText(source.getReading())).toBe('Stale · as of 44′');
 source.update(projection(4,{clock_ms:String(47*60_000),period:'second_half'}));
 expect(source.getReading()).toMatchObject({minute:47,period:'second_half',state:'live'});
});
test('stale source after an unknown minute keeps the minute unknown instead of adopting the stale clock',()=>{
 const {source}=live();
 source.update(projection(1,{clock_ms:null,period:'first_half'}));
 expect(source.getReading()).toMatchObject({minute:null,period:'first_half',state:'live'});
 source.update(projection(2,{clock_ms:String(31*60_000),period:'first_half'},{freshness:'stale'}));
 expect(source.getReading()).toMatchObject({minute:null,period:'first_half',state:'stale'});
 // A first projection that is already stale still states what it saw.
 const first=live().source;first.update(projection(1,{clock_ms:String(31*60_000)},{freshness:'stale'}));
 expect(first.getReading()).toMatchObject({minute:31,period:'first_half',state:'stale'});
});
test('no update past the threshold turns the clock stale without ticking it',()=>{
 const {clock,source}=live();let emits=0;source.subscribe(()=>emits++);
 source.update(projection(1,{clock_ms:String(40*60_000)}));
 clock.advance(29_999);expect(source.getReading().state).toBe('live');
 clock.advance(1);
 expect(source.getReading()).toMatchObject({minute:40,freshness:'stale',state:'stale'});
 expect(emits).toBe(2);
 source.update(projection(2,{clock_ms:String(41*60_000)}));
 expect(source.getReading()).toMatchObject({minute:41,state:'live'});
 source.dispose();expect(clock.timers.size).toBe(0);
});

test('pause: VAR and half-time stand still with the source minute',()=>{
 const {source}=live();
 source.update(projection(1,{clock_ms:String(38*60_000),var_active:true}));
 expect(source.getReading()).toMatchObject({minute:38,state:'paused'});
 expect(readingText(source.getReading())).toBe('Paused · 38′');
 source.update(projection(2,{clock_ms:String(45*60_000),period:'half_time'}));
 expect(source.getReading()).toMatchObject({minute:45,period:'half_time',state:'paused'});
 expect(readingText(source.getReading())).toBe('HT');
 source.update(projection(3,{clock_ms:String(90*60_000),period:'full_time'}));
 expect(source.getReading()).toMatchObject({state:'off'});expect(readingText(source.getReading())).toBe('FT');
});

test('live scrubber is read-only: no slider, no replay controls, no seek path',()=>{
 const {source}=live();
 source.update(projection(1,{clock_ms:String(30*60_000)},{freshness:'stale',source_age_ms:'45000'}));
 render(<LiveTimeBar source={source}/>);
 expect(screen.queryByRole('slider')).toBeNull();expect(screen.queryAllByRole('button')).toHaveLength(0);
 const meter=screen.getByRole('meter',{name:'Match minute'});
 expect(meter.getAttribute('aria-valuenow')).toBe('30');expect(meter.getAttribute('aria-valuetext')).toBe('Stale · as of 30′');
 expect(screen.getByText('Stale · as of 30′ · source age 45 s')).toBeTruthy();
 act(()=>source.update(projection(2,{clock_ms:String(32*60_000)})));
 expect(screen.getByRole('meter').getAttribute('aria-valuenow')).toBe('32');
 // The source type exposes only reads.
 expect(Object.keys(source).sort()).toEqual(['dispose','getReading','subscribe','update']);
 const readOnly:MatchTimeSource=source;expect('seek' in readOnly||'play' in readOnly).toBe(false);
});

test('MODEL replay reads through the same source without its playback',()=>{
 const snapshot:TimeSnapshot={minute:30,sub:null,committed:{minute:30,sub:null},period:'first_half',score:[1,0],varActive:false,dragging:false,playing:true,follow:true,held:false,speed:1,selectedMarketId:null,projectionSeq:'1'};
 let current=snapshot;const listeners=new Set<()=>void>();
 const model=modelTimeSource({subscribe:l=>{listeners.add(l);return()=>listeners.delete(l);},getSnapshot:()=>current});
 expect(model.getReading()).toEqual({minute:30,period:'first_half',freshness:'fresh',state:'live',ageMs:null});
 expect(model.getReading()).toBe(model.getReading());
 current={...snapshot,playing:false};expect(model.getReading().state).toBe('paused');
 expect(modelReading({...snapshot,period:'half_time',minute:45}).state).toBe('paused');
 expect(Object.keys(model).sort()).toEqual(['getReading','subscribe']);
});

// FP-060 step 4 (step 3 review): a cached projection is not fresh just because the hub mounted now.
test('cached projection: freshness and source age run from the fetch time, not the mount time',()=>{
 const {clock,source}=live();clock.t=100_000;
 // Fetched 40 s ago with a 1.2 s source age: stale at once, the clock stands, the age is 41.2 s.
 source.update(projection(1,{clock_ms:String(30*60_000)}),60_000);
 expect(source.getReading()).toMatchObject({minute:30,freshness:'stale',state:'stale',ageMs:'41200'});
 // While stale the shown age keeps running at the poll cadence.
 clock.advance(10_000);expect(source.getReading().ageMs).toBe('51200');
 // A fresh poll of the same snapshot (structural sharing keeps the object) renews it; the age restarts from the fetch.
 source.update(projection(1,{clock_ms:String(30*60_000)}),clock.t);
 expect(source.getReading()).toMatchObject({freshness:'fresh',state:'live',ageMs:'1200'});
 // The same snapshot without fetch evidence (a re-render) or with an older fetch time does not renew it.
 clock.advance(20_000);source.update(projection(1,{clock_ms:String(30*60_000)}));source.update(projection(1,{clock_ms:String(30*60_000)}),1);
 clock.advance(10_000);expect(source.getReading()).toMatchObject({state:'stale',ageMs:'31200'});
 // A fetch time from the future is not trusted; the call time is used.
 source.update(projection(2,{clock_ms:String(31*60_000)}),clock.t+60_000);
 expect(source.getReading()).toMatchObject({minute:31,state:'live',ageMs:'1200'});
 source.dispose();expect(clock.timers.size).toBe(0);
});
