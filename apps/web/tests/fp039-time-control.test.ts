import {afterEach,beforeAll,describe,expect,it} from 'vitest';
import {webcrypto} from 'node:crypto';
import {createTimelineState,type TimelineState} from '../e2e/fixtures/fp039-timeline';
import type {ScriptMarket,TimeAt} from '../src/markets/time-control';
import {momentStops,stepStop} from '../src/markets/scrub-model';

const modules=import.meta.glob('../e2e/fixtures/fp039-*.ts');
async function owner(){const load=modules['../e2e/fixtures/fp039-time-control.ts'];expect(load,'U9 time-control owner is missing').toBeTypeOf('function');return await load() as typeof import('../e2e/fixtures/fp039-time-control');}
let baseline:TimelineState;
const disposers:Array<()=>void>=[];
beforeAll(async()=>{Object.defineProperty(globalThis,'crypto',{value:webcrypto,configurable:true});baseline=await createTimelineState({flows:{}});});
afterEach(()=>{for(const dispose of disposers.splice(0))dispose();});

/** Only browser scheduling is replaced; all match facts come from the actual engine. */
class Clock {
 time=0;next=1;frames=new Map<number,FrameRequestCallback>();timers=new Map<number,{at:number;run:()=>void}>();
 visibility:'visible'|'hidden'='visible';events=new EventTarget();
 now=()=>this.time;
 raf=(run:FrameRequestCallback)=>{const id=this.next++;this.frames.set(id,run);return id;};
 caf=(id:number)=>{this.frames.delete(id);};
 setTimer=(run:()=>void,ms:number)=>{const id=this.next++;this.timers.set(id,{at:this.time+ms,run});return id;};
 clearTimer=(id:unknown)=>{this.timers.delete(id as number);};
 doc={addEventListener:this.events.addEventListener.bind(this.events),removeEventListener:this.events.removeEventListener.bind(this.events),get visibilityState(){return 'visible' as DocumentVisibilityState;}};
 constructor(){Object.defineProperty(this.doc,'visibilityState',{get:()=>this.visibility});}
 advance(ms:number){this.time+=ms;for(const [id,timer] of [...this.timers])if(timer.at<=this.time){this.timers.delete(id);timer.run();}}
 frame(ms:number){this.advance(ms);const work=[...this.frames];this.frames.clear();for(const [,run] of work)run(this.time);}
 // 25 ms frames divide the 125 ms sub-minute tick exactly (operator 2026-10-25: values move about every 125 ms).
 framesFor(ms:number){while(ms>0){const step=Math.min(ms,25);this.frame(step);ms-=step;}}
 hide(){this.visibility='hidden';this.events.dispatchEvent(new Event('visibilitychange'));}
}
async function fixture(initialMinute=0,initialSub?:'pre'|'post',dedupeEntryProjection=false){
 const {createMatchTimeControl}=await owner();let current=baseline;const clock=new Clock(),commits:Array<{cause:string;key:TimeAt;prev:TimeAt;version:number;tick:number}>=[];
 const markets:readonly ScriptMarket[]=Object.freeze(baseline.markets.map(m=>Object.freeze({marketId:m.marketId,kind:m.template,period:m.period,birth:baseline.stops[m.birthStop],end:baseline.stops[m.settleStop!],followRank:m.followRank,question:m.template==='equalizer'?'Will the trailing team equalize?':'Who scores next?',terms:m.row})));
 let resets=0;
 const control=createMatchTimeControl({port:{current:()=>current},markets,kickoffUnix:1784142000n,evidence:{label:'MODEL PREVIEW · scripted match and order flow',currency:'TEST USDC',wallet:'Simulated wallet · no funds move'},initial:baseline.stops[baseline.stopAt(initialMinute,initialSub??(initialMinute===0?'pre':undefined))],onCommit:change=>{commits.push(change);return dedupeEntryProjection&&(change.cause==='entry'||change.cause==='reset')?'101':String(100+commits.length);},onReset:()=>{resets++;current=current.withoutEntries();},raf:clock.raf,caf:clock.caf,now:clock.now,setTimer:clock.setTimer,clearTimer:clock.clearTimer,doc:clock.doc});
 disposers.push(control.dispose);
 commits.length=0;
 return {control,clock,commits,markets,id:(key:string)=>baseline.markets.find(m=>m.key===key)!.marketId,state:()=>current,resets:()=>resets,add:(id='control-entry',at:Readonly<{minute:number;tick:number}>={minute:30,tick:0})=>{current=current.withEntry({market:'eq-arg-h1',outcome:0,grossMicro:25000000n,stop:current.stopAt(at.minute),tick:at.tick,id}).state;control.bump('entry');}};
}

describe('FP039 canonical time control over the real match',()=>{
 it('notifies a changed buy or reset revision even when the lifecycle projection stays at one sequence',async()=>{
  const f=await fixture(30,undefined,true),seq=f.control.getSnapshot().projectionSeq,revisions:number[]=[];
  f.control.subscribe(()=>revisions.push(f.control.getEntries().revision));
  f.add();expect(f.control.getSnapshot().projectionSeq).toBe(seq);expect(revisions).toEqual([1]);
  f.control.bump('entry');expect(revisions).toEqual([1]);
  f.control.resetEntries();expect(f.control.getSnapshot().projectionSeq).toBe(seq);expect(revisions).toEqual([1,2]);
 });
 it('drag updates the frame synchronously without a second rAF or a projection commit',async()=>{
  const f=await fixture();let notifications=0;f.control.subscribe(()=>notifications++);
  for(const minute of [10,20,30])f.control.seek(minute,{phase:'drag'});
  expect(f.control.getSnapshot().minute).toBe(30);expect(f.control.getSnapshot().committed.minute).toBe(0);expect(f.control.getSnapshot().dragging).toBe(true);expect(notifications).toBe(3);expect(f.clock.frames.size).toBe(0);expect(f.commits).toHaveLength(0);
 });
 it('play_from_unfinished_drag_restores_the_committed_frame',async()=>{
  const f=await fixture(30);f.control.seek(10,{phase:'drag'});expect(f.control.getSnapshot().minute).toBe(10);
  f.control.play();const snapshot=f.control.getSnapshot();expect(snapshot.playing).toBe(true);expect(snapshot.dragging).toBe(false);
  expect(snapshot.minute).toBe(snapshot.committed.minute);expect(snapshot.sub).toBe(snapshot.committed.sub);expect(snapshot.committed.minute).toBe(30);expect(f.commits).toHaveLength(0);
 });
 it('step_without_a_neighbour_restores_the_committed_frame',async()=>{
  for(const [minute,sub,drag,direction] of [[0,'pre',10,-1],[90,'post',70,1]] as const){
   const f=await fixture(minute,sub);f.control.seek(drag,{phase:'drag'});f.control.stepMoment(direction);
   const snapshot=f.control.getSnapshot();expect(snapshot.dragging).toBe(false);expect(snapshot.minute).toBe(snapshot.committed.minute);expect(snapshot.sub).toBe(snapshot.committed.sub);expect(snapshot.committed).toBe(f.state().stops[f.state().stopAt(minute,sub)]);expect(f.commits).toHaveLength(0);
  }
 });
 it('a 150 ms rest commits once while dragging and movement restarts the timer',async()=>{
  const f=await fixture();f.control.seek(30,{phase:'drag'});f.clock.advance(100);f.control.seek(31,{phase:'drag'});f.clock.advance(149);
  expect(f.commits).toHaveLength(0);expect(f.control.getSnapshot().committed.minute).toBe(0);f.clock.advance(1);
  expect(f.commits.map(c=>[c.cause,c.key.minute])).toEqual([['hold',31]]);expect(f.control.getSnapshot().dragging).toBe(true);expect(f.control.getSnapshot().committed).toBe(f.state().stops[f.state().stopAt(31)]);expect(f.control.getSnapshot().projectionSeq).toBe('101');
 });
 it('same-target drag motion restarts the 150 ms hold without another state notification',async()=>{
  const f=await fixture();let notifications=0;f.control.subscribe(()=>notifications++);
  f.control.seek(30,{phase:'drag'});const frame=f.control.getSnapshot();f.clock.advance(100);
  f.control.seek(30,{phase:'drag'});expect(f.control.getSnapshot()).toBe(frame);expect(notifications).toBe(1);
  f.clock.advance(149);expect(f.commits).toHaveLength(0);f.clock.advance(1);
  expect(f.commits.map(c=>[c.cause,c.key.minute])).toEqual([['hold',30]]);
 });
 it('release clears dragging after a hold without repeating the same commit',async()=>{
  const f=await fixture();f.control.seek(30,{phase:'drag'});f.clock.advance(150);const seq=f.control.getSnapshot().projectionSeq;let notifications=0;f.control.subscribe(()=>notifications++);
  f.control.seek(30,{phase:'commit'});expect(f.commits).toHaveLength(1);expect(f.control.getSnapshot().dragging).toBe(false);expect(f.control.getSnapshot().projectionSeq).toBe(seq);expect(notifications).toBe(1);
  const snapshot=f.control.getSnapshot();f.control.seek(30,{phase:'commit'});expect(f.control.getSnapshot()).toBe(snapshot);expect(notifications).toBe(1);
 });
 it('normalizes finite input and ignores malformed commands without replacing the snapshot',async()=>{
  const f=await fixture(30),snapshot=f.control.getSnapshot();
  for(const minute of [NaN,Infinity,-Infinity])f.control.seek(minute,{phase:'commit'});
  f.control.seek(20,{phase:'unknown'} as never);expect(f.control.getSnapshot()).toBe(snapshot);
  f.control.seek(11.6,{phase:'commit'});expect([f.control.getSnapshot().minute,f.control.getSnapshot().sub]).toEqual([12,'post']);
  f.control.seek(29.4,{phase:'commit',sub:'pre'});expect([f.control.getSnapshot().minute,f.control.getSnapshot().sub]).toEqual([29,null]);
  f.control.seek(-50,{phase:'commit',sub:'pre'});expect([f.control.getSnapshot().minute,f.control.getSnapshot().sub]).toEqual([0,'pre']);
  f.control.seek(500,{phase:'commit'});expect([f.control.getSnapshot().minute,f.control.getSnapshot().sub]).toEqual([90,'post']);
 });
 it('follow_only_at_commit',async()=>{
  // operator 2026-10-14: main match-winner market for the demo
  // operator 2026-10-25: first goal at 12′, so the h1 markets are born at 12′ post.
  const f=await fixture(11);f.control.seek(30,{phase:'drag'});expect(f.control.getSnapshot().selectedMarketId).toBe(f.id('mw-ft'));
  f.control.seek(30,{phase:'commit'});expect(f.control.getSnapshot().selectedMarketId).toBe(f.id('eq-arg-h1'));
  f.control.seek(70,{phase:'drag'});expect(f.control.getSnapshot().selectedMarketId).toBe(f.id('eq-arg-h1'));
  f.control.seek(70,{phase:'commit'});expect(f.control.getSnapshot().selectedMarketId).toBe(f.id('eq-eng-h2'));
 });
 it('backward_crossing_does_not_follow',async()=>{
  const f=await fixture(70);expect(f.control.selectMarket(f.id('ng-h1'))).toBe(true);f.control.seek(40,{phase:'commit'});expect(f.control.getSnapshot().selectedMarketId).toBe(f.id('ng-h1'));
 });
 it('missing_selected_market_forces_switch',async()=>{
  const f=await fixture(70);f.control.setFollow(false);f.control.seek(40,{phase:'commit'});/* operator 2026-10-14 round 2: eq-arg-h1/ng-h1 settle at 38' post, so the forced switch at 40' lands on the newest open market, lead-ft (born 38' post) */expect(f.control.getSnapshot().selectedMarketId).toBe(f.id('lead-ft'));f.control.seek(11,{phase:'commit'});/* operator 2026-10-14: main match-winner market for the demo (operator 2026-10-25: before the 12′ goal) */expect(f.control.getSnapshot().selectedMarketId).toBe(f.id('mw-ft'));
 });
 it('Follow off preserves a born selection across a new birth and enabling Follow does not jump',async()=>{
  const f=await fixture(30);f.control.selectMarket(f.id('ng-h1'));f.control.setFollow(false);f.control.seek(70,{phase:'commit'});expect(f.control.getSnapshot().selectedMarketId).toBe(f.id('ng-h1'));f.control.setFollow(true);expect(f.control.getSnapshot().selectedMarketId).toBe(f.id('ng-h1'));
 });
 it('selection refuses unknown and future markets and emits only on a changed selection',async()=>{
  const f=await fixture(30);let count=0;f.control.subscribe(()=>count++);
  expect(f.control.selectMarket('invalid')).toBe(false);expect(f.control.selectMarket('a'.repeat(64))).toBe(false);expect(f.control.selectMarket(f.id('eq-eng-h2'))).toBe(false);expect(count).toBe(0);
  expect(f.control.selectMarket(f.id('ng-h1'))).toBe(true);expect(count).toBe(1);f.control.selectMarket(f.id('ng-h1'));expect(count).toBe(1);
 });
 it('stepMoment uses the common grouped moment stops in both directions',async()=>{
  const f=await fixture(30);const groups=momentStops(f.control.getMoments());const next=stepStop(groups,f.control.getSnapshot().committed,1)!;
  expect([next.at.minute,next.at.sub]).toEqual([38,'post']);f.control.stepMoment(1);expect(f.control.getSnapshot().committed).toBe(f.state().stops[f.state().stopAt(38,'post')]);
  f.control.stepMoment(-1);expect([f.control.getSnapshot().minute,f.control.getSnapshot().sub]).toEqual([12,'post']);expect(f.commits.map(c=>c.cause)).toEqual(['step','step']);
 });
 it('seek_refused_while_held',async()=>{
  const f=await fixture(30);f.add();f.control.setHold(true);const snapshot=f.control.getSnapshot(),state=f.state(),commits=f.commits.length;
  f.control.seek(70,{phase:'drag'});f.control.seek(70,{phase:'commit'});f.control.stepMoment(1);f.control.play();expect(f.control.selectMarket(f.id('ng-h1'))).toBe(false);f.control.resetEntries();f.clock.framesFor(5000);
  expect(f.control.getSnapshot()).toBe(snapshot);expect(snapshot.playing).toBe(false);expect(f.state()).toBe(state);expect(f.resets()).toBe(0);expect(f.commits).toHaveLength(commits);
  f.control.setHold(false);f.control.seek(31,{phase:'commit'});expect(f.control.getSnapshot().minute).toBe(31);
 });
 it('a hold keeps an already running replay playing but freezes user controls',async()=>{
  // Operator 2026-10-25: Buy must not pause the replay.
  const f=await fixture(30);f.control.play();f.control.setWalletHold(true);expect(f.control.getSnapshot().playing).toBe(true);
  f.clock.framesFor(1000);expect(f.control.getSnapshot().committed.minute).toBe(31);expect(f.commits.at(-1)!.cause).toBe('play');
  f.control.seek(70,{phase:'commit'});expect(f.control.selectMarket(f.id('ng-h1'))).toBe(false);expect(f.control.getSnapshot().committed.minute).toBe(31);
  f.control.setWalletHold(false);expect(f.control.getSnapshot().playing).toBe(true);
 });
 it('wallet and App holds are independent and cancel a pending drag rest',async()=>{
  const f=await fixture(30);f.control.seek(31,{phase:'drag'});f.control.setWalletHold(true);f.control.setHold(true);f.control.setHold(false);f.clock.advance(150);
  expect(f.control.getSnapshot().held).toBe(true);expect(f.control.getSnapshot().committed.minute).toBe(30);expect(f.commits).toHaveLength(0);f.control.seek(32,{phase:'commit'});expect(f.control.getSnapshot().minute).not.toBe(32);
  f.control.setWalletHold(false);expect(f.control.getSnapshot().held).toBe(false);f.control.seek(32,{phase:'commit'});expect(f.control.getSnapshot().committed.minute).toBe(32);
 });
 // Operator 2026-10-25: the default replay is 2× slower than FP-039 (1 s per minute stop at 1×).
 it('plain stops take 1000 ms and event stops dwell three times at 1x',async()=>{
  const f=await fixture(11);f.control.play();f.clock.framesFor(999);expect(f.control.getSnapshot().minute).toBe(11);f.clock.frame(1);expect([f.control.getSnapshot().minute,f.control.getSnapshot().sub]).toEqual([12,'pre']);
  f.clock.framesFor(2999);expect(f.control.getSnapshot().sub).toBe('pre');f.clock.frame(1);expect([f.control.getSnapshot().minute,f.control.getSnapshot().sub]).toEqual([12,'post']);expect(f.commits.map(c=>c.cause)).toEqual(['play','play']);
 });
 // Operator 2026-10-25: «в демо после того как запускаешь реплей какая-то дебильная задержка секунды 3-4, нужно её убрать
 // полностью, чтобы сразу после запуска начинался матч». The 0′ stops have no dwell: Play from kick-off advances on the first frames.
 it('Play from kick-off starts the match at once: no dwell on the 0′ stops',async()=>{
  const f=await fixture(0);expect([f.control.getSnapshot().minute,f.control.getSnapshot().sub]).toEqual([0,'pre']);f.control.play();
  f.clock.frame(16);expect([f.control.getSnapshot().minute,f.control.getSnapshot().sub]).toEqual([0,'post']);
  f.clock.frame(16);expect([f.control.getSnapshot().minute,f.control.getSnapshot().sub]).toEqual([1,null]);
  f.clock.framesFor(983);expect(f.control.getSnapshot().minute).toBe(1);f.clock.frame(1);expect(f.control.getSnapshot().minute).toBe(2);
  expect(f.commits.map(c=>c.cause)).toEqual(['play','play','play']);
  const g=await fixture(0);g.control.setSpeed(4);g.control.play();g.clock.frame(16);g.clock.frame(16);expect(g.control.getSnapshot().minute).toBe(1);
 });
 it('4x advances a stop every 250 ms in two 125 ms ticks and caps a long frame gap to one step',async()=>{
  const f=await fixture(30);f.control.setSpeed(4);f.control.play();f.clock.frame(124);expect([f.control.getSnapshot().minute,f.control.getSnapshot().tick]).toEqual([30,0]);
  f.clock.frame(1);expect([f.control.getSnapshot().minute,f.control.getSnapshot().tick]).toEqual([30,4]);f.clock.frame(125);expect([f.control.getSnapshot().minute,f.control.getSnapshot().tick]).toEqual([31,0]);
  f.clock.frame(5000);expect([f.control.getSnapshot().minute,f.control.getSnapshot().tick]).toEqual([31,4]);f.clock.frame(0);expect([f.control.getSnapshot().minute,f.control.getSnapshot().tick]).toEqual([31,4]);expect(f.commits).toHaveLength(1);
 });
 // Operator 2026-10-25: «значения обновляются с шагом в 1 минуту матча, оно сильно по топорному выглядит». A plain stop plays as
 // eight 125 ms ticks at 1×; ticks never commit a stop, a seek or step returns to tick 0, a buy keeps the tick on screen.
 it('1x plays eight sub-minute ticks per plain stop; seek resets and an entry keeps the tick',async()=>{
  const ticks:number[]=[];const f=await fixture(30);f.control.subscribe(()=>ticks.push(f.control.getSnapshot().tick??0));f.control.play();
  f.clock.framesFor(999);expect([f.control.getSnapshot().minute,f.control.getSnapshot().tick]).toEqual([30,7]);expect([...new Set(ticks)]).toEqual([0,1,2,3,4,5,6,7]);expect(f.commits).toHaveLength(0);
  f.clock.frame(1);expect([f.control.getSnapshot().minute,f.control.getSnapshot().tick]).toEqual([31,0]);expect(f.commits.map(c=>[c.cause,c.tick])).toEqual([['play',0]]);
  f.clock.framesFor(375);expect(f.control.getSnapshot().tick).toBe(3);f.add('control-entry',{minute:31,tick:3});expect(f.control.getSnapshot().tick).toBe(3);expect(f.commits.at(-1)).toMatchObject({cause:'entry',tick:3});
  expect(f.control.getEntries().entries[0]).toMatchObject({id:'control-entry',tick:3});
  expect(f.control.getMoments().find(moment=>moment.kind==='entry')).toMatchObject({entryId:'control-entry',tick:3});
  f.control.seek(31,{phase:'commit'});expect([f.control.getSnapshot().minute,f.control.getSnapshot().tick,f.control.getSnapshot().playing]).toEqual([31,0,false]);expect(f.commits.at(-1)).toMatchObject({cause:'seek',tick:0});
 });
 it('Play ends at full time and restarts from the pre-kickoff stop',async()=>{
  const f=await fixture(90,'pre');f.control.play();f.clock.framesFor(3000);expect([f.control.getSnapshot().minute,f.control.getSnapshot().sub,f.control.getSnapshot().playing]).toEqual([90,'post',false]);
  f.control.play();expect([f.control.getSnapshot().minute,f.control.getSnapshot().sub,f.control.getSnapshot().playing]).toEqual([0,'pre',true]);/* operator 2026-10-14: main match-winner market for the demo */expect(f.control.getSnapshot().selectedMarketId).toBe(f.id('mw-ft'));
 });
 it('hidden document and a seek pause Play and cancel its scheduled frame',async()=>{
  const f=await fixture(30);f.control.play();f.clock.hide();expect(f.control.getSnapshot().playing).toBe(false);expect(f.clock.frames.size).toBe(0);f.clock.framesFor(1000);expect(f.control.getSnapshot().minute).toBe(30);
  f.control.play();f.control.seek(31,{phase:'drag'});expect(f.control.getSnapshot().playing).toBe(false);expect(f.clock.frames.size).toBe(0);
 });
 it('frame score and VAR facts follow pre/post boundaries without committing early',async()=>{
  const f=await fixture(87);f.control.seek(88,{phase:'drag',sub:'pre'});expect(f.control.getSnapshot().score).toEqual([1,2]);expect(f.control.getSnapshot().varActive).toBe(false);
  f.control.seek(88,{phase:'drag',sub:'post'});expect(f.control.getSnapshot().score).toEqual([1,2]);expect(f.control.getSnapshot().varActive).toBe(true);
  f.control.seek(89,{phase:'drag',sub:'post'});expect(f.control.getSnapshot().score).toEqual([2,2]);expect(f.control.getSnapshot().varActive).toBe(false);expect(f.control.getSnapshot().committed.minute).toBe(87);
 });
 it('entries and moments are stable per engine revision and refresh actual fills after a buy',async()=>{
  const f=await fixture(30),entries=f.control.getEntries(),moments=f.control.getMoments();/* operator 2026-10-14: main match-winner market for the demo; operator 2026-10-14 round 2: + birth/pause/settle of lead-ft */expect(moments).toHaveLength(28);f.control.seek(31,{phase:'commit'});expect(f.control.getEntries()).toBe(entries);expect(f.control.getMoments()).toBe(moments);
  f.add();const changed=f.control.getEntries();expect(changed.revision).toBe(1);expect(changed.entries).toHaveLength(1);expect(changed.entries[0]).toMatchObject({id:'control-entry',marketId:f.id('eq-arg-h1'),outcome:0,grossMicro:25000000n});expect(changed.entries[0].sharesQ64).toBe(f.state().entries[0].fill.shares);expect(changed.entries[0].curvePriceQ64).toBe(f.state().entries[0].fill.preP);/* operator 2026-10-14: main match-winner market for the demo; operator 2026-10-14 round 2: 28 + 1 entry */expect(f.control.getMoments()).toHaveLength(29);expect(f.control.getMoments().find(m=>m.kind==='entry')).toMatchObject({entryId:'control-entry',marketId:f.id('eq-arg-h1'),outcomeIndex:0});expect(f.commits.at(-1)?.cause).toBe('entry');
 });
 it('reset increments the engine revision once and refreshes entries without an App remount',async()=>{
  const f=await fixture(30);f.add();const before=f.control.getEntries().revision;f.control.resetEntries();expect(f.resets()).toBe(1);expect(f.control.getEntries().revision).toBe(before+1);expect(f.control.getEntries().entries).toHaveLength(0);/* operator 2026-10-14: main match-winner market for the demo; operator 2026-10-14 round 2: + lead-ft moments */expect(f.control.getMoments()).toHaveLength(28);expect(f.control.getSnapshot().committed.minute).toBe(30);expect(f.commits.at(-1)?.cause).toBe('reset');expect(Object.keys(f.control.getSnapshot()).sort()).toEqual(['committed','dragging','follow','held','minute','period','playing','projectionSeq','score','selectedMarketId','speed','sub','tick','varActive'].sort());
 });
 it('invalid speed and follow values are ignored and detached getters stay bound',async()=>{
  const f=await fixture(30),snapshot=f.control.getSnapshot(),{getSnapshot,getEntries}=f.control;f.control.setSpeed(2 as never);f.control.setFollow('yes' as never);expect(getSnapshot()).toBe(snapshot);expect(getEntries()).toBe(f.control.getEntries());
 });
 it('unsubscribe and disposal remove timer and animation effects',async()=>{
  const f=await fixture(30);let notifications=0;const off=f.control.subscribe(()=>notifications++);f.control.seek(31,{phase:'drag'});off();f.control.dispose();const snapshot=f.control.getSnapshot();f.clock.advance(5000);f.clock.frame(5000);expect(f.commits).toHaveLength(0);expect(f.control.getSnapshot()).toBe(snapshot);expect(notifications).toBe(1);expect(f.clock.frames.size).toBe(0);expect(f.clock.timers.size).toBe(0);
 });
});
