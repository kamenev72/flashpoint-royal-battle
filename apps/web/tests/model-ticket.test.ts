import {afterEach,expect,test} from 'vitest';
import {act,cleanup,renderHook} from '@testing-library/react';
import * as ticket from '../src/purchases/model-ticket';
import type {TimeEntries,TimeSnapshot} from '../src/markets/time-control';
afterEach(()=>cleanup());
const Q=1n<<64n,A='a'.repeat(64),B='b'.repeat(64);
function source(initial:Partial<TimeSnapshot>={},initialEntries:TimeEntries={revision:0,entries:[]}){
 let snapshot:TimeSnapshot={minute:41,sub:null,committed:{minute:41,sub:null},period:'first_half',score:[1,0],varActive:false,dragging:false,playing:false,follow:true,held:false,speed:1,selectedMarketId:A,projectionSeq:'1',...initial},entries=initialEntries;
 const listeners=new Set<()=>void>(),control={subscribe:(listener:()=>void)=>{listeners.add(listener);return()=>{listeners.delete(listener);};},getSnapshot:()=>snapshot,getEntries:()=>entries,resetEntries:()=>{entries={revision:entries.revision+1,entries:[]};for(const listener of listeners)listener();}};
 return {control,listeners,emit:(patch:Partial<TimeSnapshot>,nextEntries?:TimeEntries)=>{snapshot={...snapshot,...patch};if(nextEntries)entries=nextEntries;for(const listener of listeners)listener();}};
}
const entry=(id='one',minute=30,marketId=A)=>({id,marketId,outcome:0,at:{minute,sub:null},grossMicro:25_000_000n,sharesQ64:10n*Q,curvePriceQ64:Q} as const);
test('model_state_key_uses_canonical_sub_and_rejects_invalid_time_or_revision',()=>{
 expect(ticket.modelStateKey(41,null,0)).toBe('41#0');expect(ticket.modelStateKey(28,'pre',2)).toBe('28-#2');expect(ticket.modelStateKey(28,'post',2)).toBe('28+#2');
 for(const [minute,sub,revision] of [[-1,null,0],[91,null,0],[1.5,null,0],[NaN,null,0],[28,'mid',0],[41,null,-1],[41,null,1.5],[41,null,Number.MAX_SAFE_INTEGER+1]] as const)expect(()=>ticket.modelStateKey(minute,sub as never,revision)).toThrow(RangeError);
});
test('capture_entries_is_deep_frozen_and_rejects_invalid_synthetic_inputs',()=>{
 const valid={revision:1,entries:[entry()]},captured=ticket.captureEntries(valid)!;expect(Object.isFrozen(captured)).toBe(true);expect(Object.isFrozen(captured.entries)).toBe(true);expect(Object.isFrozen(captured.entries[0])).toBe(true);expect(Object.isFrozen(captured.entries[0]!.at)).toBe(true);expect(captured.entries[0]).not.toBe(valid.entries[0]);
 const rejected=[{grossMicro:0n},{grossMicro:-1n},{grossMicro:1 as never},{sharesQ64:0n},{curvePriceQ64:0n},{curvePriceQ64:1 as never},{outcome:-1},{outcome:8},{outcome:1.5},{id:''},{id:'a'.repeat(65)},{marketId:'not-a-market'},{at:{minute:91,sub:null}},{at:{minute:28,sub:'mid'}}];
 for(const patch of rejected)expect(ticket.captureEntries({revision:0,entries:[{...entry(),...patch} as never]})).toBeNull();expect(ticket.captureEntries({revision:-1,entries:[]})).toBeNull();expect(ticket.captureEntries({revision:0,entries:[entry(),entry()]})).toBeNull();
});
test('gate_is_null_without_source',()=>{expect(renderHook(()=>ticket.useModelTicketGate(undefined)).result.current).toBeNull();});
test('gate_renders_at_drag_start_release_not_sixty_frame_notifications',()=>{
 const fake=source({minute:30,committed:{minute:30,sub:null}});let renders=0;const hook=renderHook(()=>{renders++;return ticket.useModelTicketGate(fake.control);}),initial=renders;
 act(()=>fake.emit({dragging:true}));expect(renders).toBe(initial+1);for(let minute=31;minute<=90;minute++)act(()=>fake.emit({minute}));expect(renders).toBe(initial+1);expect(hook.result.current!.stateKey).toBe('30#0');
 act(()=>fake.emit({minute:90,committed:{minute:90,sub:null},dragging:false}));expect(renders).toBe(initial+2);expect(hook.result.current!.stateKey).toBe('90#0');
});
test('gate_committed_revision_play_hold_and_live_getter_advance_without_frame_key',()=>{
 const fake=source(),hook=renderHook(()=>ticket.useModelTicketGate(fake.control));expect(ticket.currentModelStateKey(fake.control)).toBe('41#0');
 act(()=>fake.emit({playing:true}));expect(hook.result.current!.playing).toBe(true);act(()=>fake.emit({committed:{minute:42,sub:null}},{revision:1,entries:[entry()]}));expect(hook.result.current!.stateKey).toBe('42#1');
 act(()=>fake.emit({held:true}));expect(ticket.ticketTimeGate(hook.result.current!,{chainStateKey:'42#1',hasMarket:true}).reason).toBe('Finishing your MODEL buy');
});
test('ticket_time_gate_reason_precedence_sync_and_source_are_canonical',()=>{
 const fake=source(),hook=renderHook(()=>ticket.useModelTicketGate(fake.control));act(()=>fake.emit({dragging:true,playing:true}));let gate=ticket.ticketTimeGate(hook.result.current!,{chainStateKey:'41#0',hasMarket:false});expect(gate.reason).toBe('Release the timeline to buy');expect(gate.syncing).toBe(false);expect(gate.source).toBe(fake.control);
 act(()=>fake.emit({dragging:false}));// Operator 2026-10-25: Play alone never blocks a buy.
 act(()=>fake.emit({playing:true}));expect(ticket.ticketTimeGate(hook.result.current!,{chainStateKey:'41#0',hasMarket:true}).reason).toBeNull();expect(ticket.ticketTimeGate(hook.result.current!,{chainStateKey:'41#0',hasMarket:false}).reason).toBe('No market is open at this minute');act(()=>fake.emit({playing:false}));expect(ticket.ticketTimeGate(hook.result.current!,{chainStateKey:undefined,hasMarket:false}).reason).toBe('No market is open at this minute');
 gate=ticket.ticketTimeGate(hook.result.current!,{chainStateKey:'40#0',hasMarket:true,pausedReason:'Market paused · VAR review'});expect(gate.syncing).toBe(true);expect(gate.reason).toBe('Market paused · VAR review');
});
test('position_model_orders_market_entries_redacts_future_prices_and_keeps_total_reset_count',()=>{
 const fake=source({}, {revision:2,entries:[entry('late',72),entry('now',41),entry('other',30,B),entry('early',28)]}),hook=renderHook(()=>ticket.useModelTicketGate(fake.control)),delta=new Map([[0,123n]]),model=ticket.positionModel(hook.result.current!,A,undefined,delta);
 expect(model.entries.map(entry=>entry.id)).toEqual(['early','now','late']);expect(model.entries[2]!.active).toBe(false);expect(model.entries[2]!.sharesQ64).toBeNull();expect(model.entries[2]!.curvePriceQ64).toBeNull();expect(model.totalEntries).toBe(4);expect(model.source).toBe(fake.control);expect(model.payoutDelta5).toBe(delta);
 expect(ticket.entryReceipt(hook.result.current!,'late')).toBeNull();expect(ticket.entryReceipt(hook.result.current!,'now')).toEqual({minuteLabel:'41′',sharesQ64:10n*Q});
});
test('same-stop buy stays a neutral ghost with no receipt until its own tick is admitted',()=>{
 const own={...entry('same',41),tick:4},fake=source({tick:0},{revision:1,entries:[own]}),hook=renderHook(()=>ticket.useModelTicketGate(fake.control));
 const view=()=>ticket.positionModel(hook.result.current!,A).entries[0]!;
 expect(view()).toMatchObject({active:false,sharesQ64:null,curvePriceQ64:null});
 expect(ticket.entryReceipt(hook.result.current!,'same')).toBeNull();
 act(()=>fake.emit({tick:3}));expect(view().active).toBe(false);expect(ticket.entryReceipt(hook.result.current!,'same')).toBeNull();
 act(()=>fake.emit({tick:4}));expect(view()).toMatchObject({active:true,sharesQ64:10n*Q,curvePriceQ64:Q});expect(ticket.entryReceipt(hook.result.current!,'same')).toEqual({minuteLabel:'41′',sharesQ64:10n*Q});
 act(()=>fake.emit({tick:0}));expect(view().active).toBe(false);expect(ticket.entryReceipt(hook.result.current!,'same')).toBeNull();
 act(()=>fake.emit({tick:0,minute:42,committed:{minute:42,sub:null}}));expect(view().active).toBe(true);
});
test('drag frame changes do not stale the committed entry gate when preview crosses the stop',()=>{
 const fake=source({tick:4},{revision:1,entries:[{...entry('same',41),tick:4}]}),hook=renderHook(()=>ticket.useModelTicketGate(fake.control));
 expect(ticket.entryReceipt(hook.result.current!,'same')).not.toBeNull();
 act(()=>fake.emit({minute:40,dragging:true}));const gate=hook.result.current!;
 expect(gate.rank).toBe(41*3+1);expect(gate.tick).toBe(4);
 act(()=>fake.emit({minute:42}));expect(hook.result.current).toBe(gate);
 expect(ticket.positionModel(gate,A).entries[0]?.active).toBe(true);
});
test('capture_entries_rejects_noncanonical_future_ticks',()=>{
 for(const tick of [-1,1.5,8,Number.NaN])expect(ticket.captureEntries({revision:1,entries:[{...entry(),tick}]})).toBeNull();
 expect(ticket.captureEntries({revision:1,entries:[{...entry(),tick:4}]})).not.toBeNull();
});
test('an invalid current MODEL tick fails closed for position and receipt',()=>{
 const fake=source({tick:8},{revision:1,entries:[{...entry('same',41),tick:7}]}),hook=renderHook(()=>ticket.useModelTicketGate(fake.control));
 expect(ticket.currentModelStateKey(fake.control)).toBeUndefined();expect(hook.result.current?.invalid).toBe(true);
 expect(ticket.positionModel(hook.result.current!,A).entries[0]).toMatchObject({active:false,sharesQ64:null,curvePriceQ64:null});
 expect(ticket.entryReceipt(hook.result.current!,'same')).toBeNull();
});
test('side_multiples_are_exact_and_empty_or_cold_sides_stay_unknown',()=>{
 expect(ticket.sideMultiples(null).size).toBe(0);expect(ticket.sideMultiples({reserveR:50_000_000n,totalGross:0n,buyCount:0n,outcomes:[{r:0n,s:40n*Q,p:Q},{r:0n,s:0n,p:Q}]})).toEqual(new Map([[0,12500n],[1,null]]));
});
// Operator 2026-10-25: MODEL sub-minute ticks are part of the quote identity; tick 0 keeps the stop key unchanged.
test('model_state_key_includes_the_sub_minute_tick_and_stop_key_drops_only_it',()=>{
 expect(ticket.modelStateKey(30,null,2,0)).toBe('30#2');expect(ticket.modelStateKey(30,null,2,5)).toBe('30.5#2');expect(ticket.modelStateKey(12,'post',0,7)).toBe('12+.7#0');
 for(const tick of [-1,1.5,8,256,Number.NaN])expect(()=>ticket.modelStateKey(30,null,0,tick)).toThrow(RangeError);
 expect(ticket.modelStopKey('30.5#2')).toBe('30#2');expect(ticket.modelStopKey('12+.7#0')).toBe('12+#0');expect(ticket.modelStopKey('30#2')).toBe('30#2');expect(ticket.modelStopKey(undefined)).toBeNull();
 const s=source({tick:3});expect(ticket.currentModelStateKey(s.control)).toBe('41.3#0');s.emit({tick:4});expect(ticket.currentModelStateKey(s.control)).toBe('41.4#0');
 const {result}=renderHook(()=>ticket.useModelTicketGate(s.control));expect(result.current?.stateKey).toBe('41.4#0');act(()=>s.emit({tick:5}));expect(result.current?.stateKey).toBe('41.5#0');
});
test('future review order uses canonical stop, sub-minute tick and revision and rejects foreign keys',()=>{
 for(const [review,current] of [['42#0','41#0'],['41+#0','41#0'],['41.4#0','41.3#0'],['41.3#2','41.3#1']])expect(ticket.futureModelReviewKey(review,current),`${review} after ${current}`).toBe(true);
 for(const [review,current] of [['40#0','41#0'],['41-#0','41#0'],['41.3#0','41.4#0'],['41.3#0','41.3#1'],['41#0','41#0']])expect(ticket.futureModelReviewKey(review,current),`${review} admitted before ${current}`).toBe(false);
 for(const key of [undefined,'bad-key','91#0','41.256#0','041#0','41.0#0','41#01'])expect(ticket.futureModelReviewKey(key,'41#0'),`noncanonical ${key}`).toBe(true);
 expect(ticket.futureModelReviewKey('41#0','bad-key')).toBe(true);
});
