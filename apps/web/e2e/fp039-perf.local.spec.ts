/** R10 CPU4× traces keep causal and input checks; frame timings are recorded for observation. */
import {loadavg} from 'node:os';
import {expect,test,type Page,type TestInfo} from '@playwright/test';
// Playwright's DOM/screencast trace snapshotter runs on the measured main thread; raw probe JSON is attached instead.
test.use({viewport:{width:1512,height:860},trace:'off'});
type CursorState={minute:number;sub:'pre'|'post'|null;committed:{minute:number;sub:'pre'|'post'|null};projectionSeq:string;dragging:boolean;playing:boolean;follow:boolean};
type ProjectionPush={seq:number;key:string;content:string};
type Port={seek:(m:number,sub?:'pre'|'post')=>Promise<void>;pushes:()=>readonly ProjectionPush[];state:()=>CursorState;control:{subscribe:(listener:()=>void)=>()=>void;setFollow:(v:boolean)=>void;setSpeed:(n:1|4)=>void}};
type Fiber={flags:number;child:Fiber|null;sibling:Fiber|null;type:{name?:string}|null;memoizedProps:unknown};
type AppCommit={at:number;flags:number;name:string};
type PointerSample={type:string;at:number;eventAt:number;pointerId:number;pointerType:string;trusted:boolean;buttons:number;x:number;y:number;state:CursorState};
type Rest={minute:number;start:number;end:number|null;startEventIndex:number;resumeEventIndex:number|null;requestedStart:number;requestedEnd:number|null;startState:CursorState;endState:CursorState|null;startPushCount:number;endPushCount:number|null};
type StateSample={at:number;state:CursorState;pushCount:number};
type Probe={start:number;end:number;running:boolean;frames:{at:number;rafAt:number;gap:number;state:CursorState}[];longTasks:{at:number;duration:number;name:string}[];rests:Rest[];pointerEvents:PointerSample[];stateChanges:StateSample[];observer:PerformanceObserver;pointerListener:(event:PointerEvent)=>void;unsubscribe:()=>void};
type DragProjectionTrace={start:{pushes:number;state:CursorState};beforeRelease:{pushes:number;pushRows:readonly ProjectionPush[];state:CursorState};trace:{pushes:number;pushRows:readonly ProjectionPush[];state:CursorState;stateChanges:readonly StateSample[];rests:readonly Rest[]}};
declare const window:Window&{fp039:Port;fp039AppCommits:AppCommit[];fp039RootCommits:number;fp039MatchedRoots:number;fp039HookViolations:string[];fp039Probe:Probe};
function load(){const values=loadavg();if(values.length!==3||values.some(v=>!Number.isFinite(v)))throw Error('R10 host loadavg is unavailable');return {raw:values.join(' '),oneMinute:values[0],fiveMinute:values[1],fifteenMinute:values[2]};}
async function hook(page:Page){await page.addInitScript(()=>{
 const w=window as unknown as Window&{fp039?:Port;fp039AppCommits:AppCommit[];fp039RootCommits:number;fp039MatchedRoots:number;fp039HookViolations:string[];__REACT_DEVTOOLS_GLOBAL_HOOK__:unknown};w.fp039AppCommits=[];w.fp039RootCommits=0;w.fp039MatchedRoots=0;w.fp039HookViolations=[];let rendererId=0;
 w.__REACT_DEVTOOLS_GLOBAL_HOOK__={supportsFiber:true,isDisabled:false,renderers:new Map(),inject(renderer:unknown){const id=++rendererId;(this as {renderers:Map<number,unknown>}).renderers.set(id,renderer);return id;},onCommitFiberUnmount(){},onPostCommitFiberRoot(){},onCommitFiberRoot(_id:number,root:{current:Fiber}){
  w.fp039RootCommits++;let appLike=0,matched=0;const visit=(fiber:Fiber|null)=>{for(let f=fiber;f;f=f.sibling){const p=f.memoizedProps;
   // The MODEL mount extends the controller by spread: its stable methods, not its object identity, bind this real App.
   if(p!==null&&typeof p==='object'&&'endpoint'in p&&'runtime'in p&&'timeControl'in p){appLike++;
    const control=p.timeControl;
    if(control!==null&&typeof control==='object'&&'getSnapshot'in control&&'subscribe'in control&&control.getSnapshot===(w.fp039?.control as {getSnapshot?:unknown}|undefined)?.getSnapshot&&control.subscribe===w.fp039?.control.subscribe){
     matched++;if((f.flags&1)!==0)w.fp039AppCommits.push({at:performance.now(),flags:f.flags,name:f.type?.name??'<minified>'});
    }
   }
   visit(f.child);
  }};try{visit(root.current);}catch(cause){w.fp039HookViolations.push(`root ${w.fp039RootCommits}: ${String(cause)}`);return;}
  if(appLike>0){if(appLike!==1||matched!==1)w.fp039HookViolations.push(`root ${w.fp039RootCommits}: ${appLike} App-shaped, ${matched} controller-matched`);else w.fp039MatchedRoots++;}
 }};
});}
async function open(page:Page,cpu:number){await hook(page);const cdp=await page.context().newCDPSession(page);await cdp.send('Emulation.setCPUThrottlingRate',{rate:cpu});await page.goto('/e2e/fixtures/fp039-match.html');await expect(page.locator('[data-script-ready]')).toBeVisible();await page.evaluate(async()=>{window.fp039.control.setFollow(true);await window.fp039.seek(0,'pre');});await page.waitForTimeout(1000);const counts=await page.evaluate(()=>({root:window.fp039RootCommits,matched:window.fp039MatchedRoots,app:window.fp039AppCommits.length,violations:window.fp039HookViolations}));expect(counts.root,'production DevTools hook must observe root commits').toBeGreaterThan(0);expect(counts.violations,'only one real App fiber may match each MODEL root').toEqual([]);expect(counts.matched,'production hook must identify the real App fiber').toBeGreaterThan(0);expect(counts.app,'production hook must observe actual initial App work').toBeGreaterThan(0);return cdp;}
async function begin(page:Page){return page.evaluate(()=>{
 if(!PerformanceObserver.supportedEntryTypes.includes('longtask'))throw Error('Long-task observation unsupported');
 const snapshot=():CursorState=>{const s=window.fp039.state();return {minute:s.minute,sub:s.sub,committed:{minute:s.committed.minute,sub:s.committed.sub},projectionSeq:s.projectionSeq,dragging:s.dragging,playing:s.playing,follow:s.follow};};
 const now=performance.now(),state=snapshot(),pushCount=window.fp039.pushes().length,probe:Probe=window.fp039Probe={start:now,end:0,running:true,frames:[],longTasks:[],rests:[],pointerEvents:[],stateChanges:[{at:now,state,pushCount}],observer:null as unknown as PerformanceObserver,pointerListener:()=>{},unsubscribe:()=>{}};
 probe.observer=new PerformanceObserver(list=>{for(const e of list.getEntries())probe.longTasks.push({at:e.startTime,duration:e.duration,name:e.name});});probe.observer.observe({type:'longtask',buffered:false});
 probe.unsubscribe=window.fp039.control.subscribe(()=>probe.stateChanges.push({at:performance.now(),state:snapshot(),pushCount:window.fp039.pushes().length}));let pointerId:number|null=null;
 probe.pointerListener=event=>{
  if(event.type==='pointerdown'){if(!(event.target instanceof Element)||!event.target.closest('.ds35-scrub-track'))return;pointerId=event.pointerId;}
  if(pointerId===null||event.pointerId!==pointerId)return;
  const at=performance.now(),state=snapshot();probe.pointerEvents.push({type:event.type,at,eventAt:event.timeStamp,pointerId:event.pointerId,pointerType:event.pointerType,trusted:event.isTrusted,buttons:event.buttons,x:event.clientX,y:event.clientY,state});
  const rest=probe.rests.at(-1);if(event.type==='pointermove'&&rest&&rest.end===null&&rest.requestedEnd!==null){rest.end=at;rest.resumeEventIndex=probe.pointerEvents.length-1;rest.endState=state;rest.endPushCount=window.fp039.pushes().length;}
  if(event.type==='pointerup'||event.type==='pointercancel')pointerId=null;
 };
 for(const type of ['pointerdown','pointermove','pointerup','pointercancel'])document.addEventListener(type,probe.pointerListener as EventListener,true);
 // Include the first interval from the actual sampling start; rAF's timestamp is retained separately.
 let previous=now;const frame=(rafAt:number)=>{if(!probe.running)return;const at=performance.now();probe.frames.push({at,rafAt,gap:at-previous,state:snapshot()});previous=at;requestAnimationFrame(frame);};requestAnimationFrame(frame);
 return {app:window.fp039AppCommits.length,root:window.fp039RootCommits,pushes:pushCount,start:now,state};
});}
async function end(page:Page){return page.evaluate(()=>{
 const p=window.fp039Probe;p.end=performance.now();p.running=false;for(const e of p.observer.takeRecords())p.longTasks.push({at:e.startTime,duration:e.duration,name:e.name});p.observer.disconnect();p.unsubscribe();for(const type of ['pointerdown','pointermove','pointerup','pointercancel'])document.removeEventListener(type,p.pointerListener as EventListener,true);const {observer:_,running:__,pointerListener:___,unsubscribe:____,...trace}=p,pushRows=window.fp039.pushes();return {...trace,appCommits:window.fp039AppCommits.filter(c=>c.at>=p.start&&c.at<=p.end),rootCommits:window.fp039RootCommits,pushes:pushRows.length,pushRows,state:window.fp039.state(),body:document.body.innerText,liveClocks:document.querySelectorAll('.clock-live').length,clockStates:[...document.querySelectorAll('.match-clock')].map(el=>el.getAttribute('data-state'))};
});}
function stats(gaps:readonly number[]){const sorted=[...gaps].sort((a,b)=>a-b);return {frames:sorted.length,p95:sorted[Math.max(0,Math.ceil(sorted.length*.95)-1)]??Infinity,max:sorted.at(-1)??Infinity};}
async function drag(page:Page,rests:boolean){
 const rail=await page.locator('.ds35-scrub-rail').boundingBox();expect(rail).not.toBeNull();const rulerY=rail!.y+8;await page.mouse.move(rail!.x,rulerY);const start=await begin(page);await page.mouse.down();
 for(let minute=1;minute<=90;minute++){await page.mouse.move(rail!.x+rail!.width*minute/90,rulerY);await page.waitForTimeout(16);
  if(rests&&[12,45,68].includes(minute)){await page.evaluate(minute=>{const p=window.fp039Probe,last=p.pointerEvents.at(-1);if(!last||last.type!=='pointermove')throw Error('Rest requires an observed pointer move');const s=window.fp039.state();p.rests.push({minute,start:last.at,end:null,startEventIndex:p.pointerEvents.length-1,resumeEventIndex:null,requestedStart:performance.now(),requestedEnd:null,startState:{minute:s.minute,sub:s.sub,committed:{minute:s.committed.minute,sub:s.committed.sub},projectionSeq:s.projectionSeq,dragging:s.dragging,playing:s.playing,follow:s.follow},endState:null,startPushCount:window.fp039.pushes().length,endPushCount:null});},minute);await page.waitForTimeout(200);await page.evaluate(()=>{window.fp039Probe.rests.at(-1)!.requestedEnd=performance.now();});}
 }
 const beforeRelease=await page.evaluate(()=>{const pushRows=window.fp039.pushes();return {pushes:pushRows.length,pushRows,state:window.fp039.state(),app:window.fp039AppCommits.length};});await page.mouse.up();await page.evaluate(()=>new Promise<void>(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve()))));const trace=await end(page);
 const pointerGaps=trace.pointerEvents.slice(1).map((event,index)=>{const previous=trace.pointerEvents[index],plannedRest=trace.rests.find(rest=>rest.startEventIndex===index&&rest.resumeEventIndex===index+1);return {from:index,to:index+1,fromType:previous.type,toType:event.type,fromAt:previous.at,toAt:event.at,gap:event.at-previous.at,eventGap:event.eventAt-previous.eventAt,deliveryLag:event.at-event.eventAt,plannedRestMinute:plannedRest?.minute??null};});
 // A delayed pointer delivery invalidates the requested motion cadence; attribution needs the raw event/frame/task trace.
 return {start,beforeRelease,trace,rail,moves:trace.pointerEvents.filter(event=>event.type==='pointermove').length,pointerGaps,unplannedPointerPauses:pointerGaps.filter(gap=>gap.gap>=150&&gap.plannedRestMinute===null),stats:stats(trace.frames.map(f=>f.gap))};
}
async function play(page:Page){await page.evaluate(()=>window.fp039.control.setSpeed(4));const start=await begin(page);await page.getByRole('button',{name:'Play replay',exact:true}).click();await expect.poll(()=>page.evaluate(()=>{const s=window.fp039.state();return s.minute===90&&s.sub==='post'&&!s.playing;}),{timeout:45000,intervals:[100]}).toBe(true);const trace=await end(page);return {start,trace,stats:stats(trace.frames.map(f=>f.gap))};}
async function attach(info:TestInfo,name:string,value:unknown){await info.attach(name,{body:JSON.stringify(value,null,2),contentType:'application/json'});}
/** Pure trace check: the root can exercise rejected synthetic traces without a browser. */
export function validateDragProjectionTrace(measured:DragProjectionTrace,rests:boolean):void{
 const {start,beforeRelease,trace}=measured;
 const require=(condition:boolean,message:string)=>{if(!condition)throw Error('R10 projection: '+message);};
 const key=(at:CursorState['committed'])=>String(at.minute)+(at.sub==='post'?'+':at.sub==='pre'?'-':'');
 const same=(a:CursorState['committed'],b:CursorState['committed'])=>a.minute===b.minute&&a.sub===b.sub;
 const keys=(rows:readonly ProjectionPush[],expected:readonly string[],label:string)=>require(rows.length===expected.length&&rows.every((row,index)=>row.key===expected[index]),label);
 require(trace.pushRows.length===trace.pushes&&beforeRelease.pushRows.length===beforeRelease.pushes,'actual row counts must match snapshots');
 require(Number.isSafeInteger(start.pushes)&&start.pushes>0&&start.pushes<=beforeRelease.pushes&&beforeRelease.pushes<=trace.pushes,'push counts must preserve the initial projection');
 for(let index=0;index<trace.pushRows.length;index++){
  const row=trace.pushRows[index];require(Number.isSafeInteger(row.seq)&&row.seq>=0&&(index===0||row.seq>trace.pushRows[index-1].seq),'actual projection sequences must strictly increase');
  if(index<beforeRelease.pushRows.length){const before=beforeRelease.pushRows[index];require(row.seq===before.seq&&row.key===before.key&&row.content===before.content,'release must preserve the actual push prefix');}
 }
 const expected=rests?['12+','45+','68+']:[];
 keys(beforeRelease.pushRows.slice(start.pushes),expected,'before release keys must match the rest protocol');
 keys(trace.pushRows.slice(start.pushes),[...expected,'90+'],'release must add exactly the final 90+ push');
 const snapshot=(state:CursorState,pushCount:number,label:string)=>{
  require(Number.isSafeInteger(pushCount)&&pushCount>0&&pushCount<=trace.pushes,label+' push count is invalid');
  require(/^\d+$/.test(state.projectionSeq)&&Number.isSafeInteger(Number(state.projectionSeq))&&Number(state.projectionSeq)===trace.pushRows[pushCount-1].seq,label+' projectionSeq must match the actual pushed row');
 };
 snapshot(start.state,start.pushes,'start');snapshot(beforeRelease.state,beforeRelease.pushes,'before release');snapshot(trace.state,trace.pushes,'end');
 require(key(start.state.committed)==='0-','initial committed stop must be 0 pre');
 require(key(beforeRelease.state.committed)===(rests?'68+':'0-'),'before release committed stop must match the protocol');
 require(key(trace.state.committed)==='90+','release must commit 90 post');
 const transitions:StateSample[]=[];let previous=start.state.committed,previousCount=start.pushes,previousSeq=Number(start.state.projectionSeq),previousAt=-Infinity;
 for(const sample of trace.stateChanges){
  snapshot(sample.state,sample.pushCount,'state change');
  require(Number.isFinite(sample.at)&&sample.at>=previousAt&&sample.pushCount>=previousCount&&Number(sample.state.projectionSeq)>=previousSeq,'state trace and projectionSeq must be monotone');
  if(!same(previous,sample.state.committed))transitions.push(sample);
  previous=sample.state.committed;previousCount=sample.pushCount;previousSeq=Number(sample.state.projectionSeq);previousAt=sample.at;
 }
 require(transitions.length===expected.length+1&&transitions.every((sample,index)=>key(sample.state.committed)===[...expected,'90+'][index]),'actual committed transitions must match rests and release');
 require(trace.rests.length===expected.length&&trace.rests.every((rest,index)=>rest.minute===[12,45,68][index]),'actual rests must match the protocol');
 for(const [index,rest] of trace.rests.entries()){
  require(rest.end!==null&&rest.endState!==null&&rest.endPushCount!==null,'rest must have an observed resumed boundary');
  snapshot(rest.startState,rest.startPushCount,'rest start');snapshot(rest.endState!,rest.endPushCount!,'rest end');
  require(rest.startPushCount===start.pushes+index&&rest.endPushCount===rest.startPushCount+1,'each rest must add exactly one actual push');
  require(key(rest.startState.committed)===(index===0?'0-':expected[index-1])&&key(rest.endState!.committed)===expected[index],'rest must advance the committed post-stop');
  const changes=transitions.filter(sample=>sample.at>=rest.start&&sample.at<=rest.end!);
  require(changes.length===1&&key(changes[0].state.committed)===expected[index]&&changes[0].state.dragging&&changes[0].pushCount===rest.endPushCount,'each rest must commit once while still dragging');
  require(trace.pushRows[rest.startPushCount].key===expected[index],'rest push must identify its actual post-stop');
 }
}
function assertDrag(measured:Awaited<ReturnType<typeof drag>>,rests:boolean){
 validateDragProjectionTrace(measured,rests);
 const {trace,rail}=measured,down=trace.pointerEvents.filter(e=>e.type==='pointerdown'),up=trace.pointerEvents.filter(e=>e.type==='pointerup'),moves=trace.pointerEvents.filter(e=>e.type==='pointermove');
 expect(down,'one actual pointerdown on the scrubber').toHaveLength(1);expect(up,'one actual pointerup').toHaveLength(1);expect(trace.pointerEvents.filter(e=>e.type==='pointercancel')).toEqual([]);expect(moves.length,'observed browser pointermoves').toBeGreaterThanOrEqual(90);
 for(const event of trace.pointerEvents){expect(event.trusted,'page.mouse must deliver trusted events').toBe(true);expect(event.pointerType).toBe('mouse');expect(event.pointerId).toBe(down[0].pointerId);}for(const move of moves)expect(move.buttons&1).toBe(1);
 expect(Math.abs(down[0].x-rail!.x),'pointer starts at 0′').toBeLessThanOrEqual(1);expect(Math.abs(moves.at(-1)!.x-(rail!.x+rail!.width)),'pointer reaches 90′').toBeLessThanOrEqual(1);
 expect(measured.start.state).toMatchObject({minute:0,sub:'pre',dragging:false,playing:false,follow:true});expect(measured.beforeRelease.state).toMatchObject({minute:90,sub:'post',dragging:true,playing:false,follow:true});expect(trace.state).toMatchObject({minute:90,sub:'post',dragging:false,playing:false,follow:true});
 const dragStates=trace.stateChanges.filter(sample=>sample.state.dragging);expect(dragStates.length,'actual controller enters a drag').toBeGreaterThan(0);for(const sample of dragStates)expect(sample.state).toMatchObject({playing:false,follow:true});
 expect(measured.unplannedPointerPauses,'unplanned browser pointer gaps ≥150 ms invalidate the requested drag protocol; raw pushes and timings remain attached').toEqual([]);
 expect(trace.rests.map(rest=>rest.minute)).toEqual(rests?[12,45,68]:[]);
 for(const rest of trace.rests){expect(rest.startState).toMatchObject({minute:rest.minute,dragging:true,playing:false,follow:true});expect(rest.endState).toMatchObject({minute:rest.minute,dragging:true,playing:false,follow:true});expect(rest.end).not.toBeNull();expect(rest.resumeEventIndex).toBe(rest.startEventIndex+1);expect(rest.end!-rest.start,'actual pointer rest duration').toBeGreaterThanOrEqual(200);expect(rest.requestedEnd!-rest.requestedStart,'requested 200 ms rest').toBeGreaterThanOrEqual(200);}
}
for(const protocol of ['rest-free','three-rests','play-4x'] as const)test(`R10 ${protocol} at CPU4x keeps five correctness traces and records timings`,async({page},info)=>{
 test.setTimeout(300000);const attempts:unknown[]=[];
 for(let attempt=0;attempt<5;attempt++){
  const cdp=await open(page,4),system=load(),result=protocol==='play-4x'?await play(page):await drag(page,protocol==='three-rests');await cdp.send('Emulation.setCPUThrottlingRate',{rate:1});await cdp.detach();const record={evidenceClass:'tracking-only',protocol,cpu:4,attempt,loadavg:system,confounded:system.oneMinute>4,...result};attempts.push(record);await attach(info,`${protocol}-attempt-${attempt}-raw`,record);
  const trace=result.trace;expect(trace.body).toContain('MODEL · TEST USDC');expect(trace.body).toMatch(/MODEL · SCRIPTED REPLAY/i);expect(trace.body).not.toMatch(/\bLIVE\b/i);expect(trace.liveClocks).toBe(0);for(const state of trace.clockStates)expect(state).toMatch(/^(replay|paused)$/);
  if(protocol!=='play-4x'){
   const measured=result as Awaited<ReturnType<typeof drag>>;assertDrag(measured,protocol==='three-rests');expect(measured.moves).toBeGreaterThanOrEqual(90);
   if(protocol==='rest-free'){expect(measured.beforeRelease.pushes-measured.start.pushes).toBe(0);expect(trace.appCommits.length).toBe(2+trace.pushes-measured.start.pushes);}
   else expect(trace.rests.map(rest=>rest.minute)).toEqual([12,45,68]);
  }
 }
 await attach(info,`${protocol}-all-attempts`,attempts);expect(attempts).toHaveLength(5);
});
test('R10 CPU1x tracking records a real90-move drag without substituting for the CPU4x goal',async({page},info)=>{
 const cdp=await open(page,1),system=load(),result=await drag(page,false);await cdp.detach();await attach(info,'cpu1-tracking-raw',{evidenceClass:'tracking-only',n:1,cpu:1,loadavg:system,...result});assertDrag(result,false);expect(result.moves).toBe(90);expect(result.trace.appCommits.length).toBeGreaterThan(0);
 expect(result.trace.appCommits.length,'tracking must preserve the original App-commit invariant').toBe(2+result.trace.pushes-result.start.pushes);
});
test('R10 CPU1x three-rests tracking verifies actual hold pushes without substituting for the CPU4x goal',async({page},info)=>{
 const cdp=await open(page,1),system=load(),result=await drag(page,true);await cdp.detach();await attach(info,'cpu1-three-rests-tracking-raw',{evidenceClass:'tracking-only',n:1,cpu:1,loadavg:system,...result});assertDrag(result,true);expect(result.moves).toBe(90);expect(result.trace.appCommits.length).toBeGreaterThan(0);
});
