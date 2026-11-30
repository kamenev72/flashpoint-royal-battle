import {afterEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {useState} from 'react';
import type {ImmutableTerms} from '@flashpoint/client';
import {TradePanel,type TradePanelProps} from '../src/purchases/trade-panel';
import type {ReviewSnapshot} from '../src/purchases/trade-types';
afterEach(()=>{cleanup();vi.restoreAllMocks();});
const Q=1n<<64n,terms={marketId:'a'.repeat(64),termsHash:'b'.repeat(64),question:'Will England score?',period:'first_half',rules:'MODEL',score:null,evidence:'simulated',outcomes:[{index:0,label:'Yes'},{index:1,label:'No'}]} as ImmutableTerms;
const review={fingerprint:'c'.repeat(64),question:terms.question,outcomeLabel:'Yes',referrer:null,gross:25000000n,fee:500000n,net:24500000n,quotedShares:10n*Q,minShares:9n*Q,averagePrice:2500000n,impactBps:null,solFee:0n,rent:0n,solTotal:0n,solCap:0n,payerLamports:0n,wallet:'MODEL',network:'MODEL',mint:'TEST USDC',terms:terms.termsHash,asOf:'MODEL 41′',toleranceBps:200,modelStateKey:'41#0'} as ReviewSnapshot;
const gate={stateKey:'41#0',minuteLabel:'41′',reason:null,syncing:false,dragging:false};
const props=(extra:Record<string,unknown>={}):TradePanelProps=>({terms,disabledReason:null,review:null,currentFingerprint:null,onQuote:async()=>{},onChange:()=>{},onSign:async()=>{},pending:false,marketState:'open',outcomePrices:new Map([[0,Q],[1,2n*Q]]),...extra});
const cta=()=>screen.getByRole('region',{name:'Purchase'}).querySelector<HTMLButtonElement>('button.glass-cta')!;
test('editing during an external quote cooldown admits only the fresh own quote',async()=>{
 const external={...review,fingerprint:'d'.repeat(64)},fresh={...review,fingerprint:'e'.repeat(64)};
 const sign=vi.fn<TradePanelProps['onSign']>(async()=>{}),quote=vi.fn<TradePanelProps['onQuote']>(async()=>{});
 function Scenario(){
  const [shown,setShown]=useState<ReviewSnapshot|null>(review);
  return <><button onClick={()=>setShown(external)}>External price update</button><TradePanel {...props({
   review:shown,currentFingerprint:shown?.fingerprint??null,timeGate:gate,onSign:sign,
   onChange:()=>setShown(null),onQuote:async (draft:Parameters<TradePanelProps['onQuote']>[0])=>{await quote(draft);setShown(fresh);},
  })}/></>;
 }
 render(<Scenario/>);
 fireEvent.click(screen.getByRole('button',{name:'External price update'}));
 expect(cta().textContent).toBe('Price changed — review');expect(cta().disabled).toBe(true);
 fireEvent.click(cta());expect(sign).not.toHaveBeenCalled();
 fireEvent.change(screen.getByRole('textbox',{name:/Amount TEST USDC/}),{target:{value:'25'}});
 expect(cta().disabled).toBe(true);expect(sign).not.toHaveBeenCalled();
 await waitFor(()=>expect(quote).toHaveBeenCalledTimes(1));
 await waitFor(()=>expect(screen.getByRole('region',{name:'Purchase summary'})).toBeTruthy());
 await waitFor(()=>expect(cta().disabled).toBe(false));
 fireEvent.click(cta());expect(sign).toHaveBeenCalledTimes(1);expect(sign.mock.calls[0]![0]).toEqual(fresh);
});
test('a temporarily missing external review cannot bypass its original cooldown deadline',async()=>{
 vi.useFakeTimers();
 try{
  const sign=vi.fn<TradePanelProps['onSign']>(async()=>{}),external={...review,fingerprint:'d'.repeat(64)};
  const at=(shown:ReviewSnapshot|null)=><TradePanel {...props({review:shown,currentFingerprint:shown?.fingerprint??null,onSign:sign,timeGate:gate})}/>;
  const ui=render(at(review));ui.rerender(at(external));expect(cta().textContent).toBe('Price changed — review');expect(cta().disabled).toBe(true);
  await act(async()=>{vi.advanceTimersByTime(100);});ui.rerender(at(null));expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();
  ui.rerender(at(external));expect(cta().textContent).toBe('Price changed — review');expect(cta().disabled).toBe(true);fireEvent.click(cta());expect(sign).not.toHaveBeenCalled();
  await act(async()=>{vi.advanceTimersByTime(399);});expect(cta().disabled).toBe(true);await act(async()=>{vi.advanceTimersByTime(1);});expect(cta().disabled).toBe(false);
  fireEvent.click(cta());expect(sign).toHaveBeenCalledTimes(1);expect(sign.mock.calls[0]![0]).toEqual(external);
 }finally{vi.useRealTimers();}
});
test('MODEL Play supersedes a paused external cooldown with a fresh admitted tick quote',async()=>{
 vi.useFakeTimers();
 try{
  const sign=vi.fn<TradePanelProps['onSign']>(async()=>{}),external={...review,fingerprint:'d'.repeat(64)},playQuote={...review,fingerprint:'e'.repeat(64),modelStateKey:'41.1#0'};
  const at=(shown:ReviewSnapshot,timeGate:Record<string,unknown>)=><TradePanel {...props({review:shown,currentFingerprint:shown.fingerprint,onSign:sign,timeGate})}/>;
  const ui=render(at(review,gate));ui.rerender(at(external,gate));expect(cta().textContent).toBe('Price changed — review');expect(cta().disabled).toBe(true);
  await act(async()=>{vi.advanceTimersByTime(125);});ui.rerender(at(playQuote,{...gate,stateKey:'41.1#0',playing:true}));
  expect(cta().disabled).toBe(false);fireEvent.click(cta());expect(sign).toHaveBeenCalledTimes(1);expect(sign.mock.calls[0]![0]).toEqual(playQuote);
 }finally{vi.useRealTimers();}
});
test('an unpressed MODEL Play tick admits its own fresh review after the fingerprint effect',async()=>{
 const fresh={...review,fingerprint:'d'.repeat(64),modelStateKey:'41.1#0'};
 const sign=vi.fn<TradePanelProps['onSign']>(async()=>{});
 const at=(shown:ReviewSnapshot,playing:boolean)=><TradePanel {...props({review:shown,currentFingerprint:shown.fingerprint,onSign:sign,timeGate:{...gate,stateKey:shown.modelStateKey,playing}})}/>;
 const ui=render(at(review,false));
 ui.rerender(at(fresh,true));
 await waitFor(()=>expect(cta().getAttribute('aria-disabled')).not.toBe('true'));
 expect(cta().disabled).toBe(false);
 fireEvent.click(cta());expect(sign).toHaveBeenCalledTimes(1);expect(sign.mock.calls[0]![0]).toEqual(fresh);
});
test('Play then Pause without a new quote cannot bypass the paused review deadline',async()=>{
 vi.useFakeTimers();
 try{
  const sign=vi.fn<TradePanelProps['onSign']>(async()=>{}),external={...review,fingerprint:'d'.repeat(64)};
  const at=(playing:boolean,shown:ReviewSnapshot)=><TradePanel {...props({review:shown,currentFingerprint:shown.fingerprint,onSign:sign,timeGate:{...gate,playing}})}/>;
  const ui=render(at(false,review));ui.rerender(at(false,external));expect(cta().disabled).toBe(true);
  await act(async()=>{vi.advanceTimersByTime(100);});ui.rerender(at(true,external));ui.rerender(at(false,external));
  expect(cta().textContent).toBe('Price changed — review');expect(cta().disabled).toBe(true);fireEvent.click(cta());expect(sign).not.toHaveBeenCalled();
  await act(async()=>{vi.advanceTimersByTime(399);});expect(cta().disabled).toBe(true);await act(async()=>{vi.advanceTimersByTime(1);});expect(cta().disabled).toBe(false);
 }finally{vi.useRealTimers();}
});
test('model_ticket_names_priced_minute_and_shows_described_multiple',()=>{
 render(<TradePanel {...props({timeGate:gate,outcomeMultiples:new Map([[0,12500n],[1,null]])})}/>);
 expect(screen.getByText('At 41′ · MODEL').getAttribute('role')).toBeNull();const yes=screen.getByRole('radio',{name:'Yes'});
 /* operator 2026-10-14 round 2: "PAYS 1.25×" → compact "NOW ×1.25" (screen readers: "If decided now ×1.25"). */expect(yes.textContent).toContain('If decided NOW ×1.25');expect(yes.querySelector('.ticket-outcome-multiple')!.getAttribute('title')).toBe('Payout multiple if the market were decided right now, before fee and price impact; the final payout depends on the pool at settlement');/* FP-060 step 5: NOW ×N is labelled before fee for screen readers too */expect(yes.textContent).toContain('NOW ×1.25, before fee');expect(yes.title).toContain('if decided now ×1.25 (MODEL, before fee)');const described=yes.getAttribute('aria-describedby')!.split(' ');expect(described).toHaveLength(2);expect(described.every(id=>document.getElementById(id))).toBe(true);expect(screen.getByRole('radio',{name:'No'}).textContent).toContain('NOW —');
});
test('model_review_at_other_key_cannot_sign_and_matching_snapshot_is_frozen_once',()=>{
 const sign=vi.fn<TradePanelProps['onSign']>(async(_snapshot)=>{}),ui=render(<TradePanel {...props({review,currentFingerprint:review.fingerprint,onSign:sign,timeGate:{...gate,stateKey:'42#0'}})}/>);
 expect(cta().disabled).toBe(true);fireEvent.click(cta());expect(sign).not.toHaveBeenCalled();
 // Operator 2026-10-25: during Play the minute moves on; a quote for another minute reads Updating price…, dims, never signs.
 expect(cta().textContent).toBe('Updating price…');expect(screen.getByRole('region',{name:'Purchase summary'}).hasAttribute('data-stale')).toBe(true);expect(screen.queryByText(/Price changed/)).toBeNull();
 ui.rerender(<TradePanel {...props({review,currentFingerprint:review.fingerprint,onSign:sign,timeGate:gate})}/>);fireEvent.click(cta());fireEvent.click(cta());expect(sign).toHaveBeenCalledTimes(1);expect(Object.isFrozen(sign.mock.calls[0]![0])).toBe(true);expect(sign.mock.calls[0]![0]).toEqual(review);
});
test('a backward MODEL seek hides a future frozen review but keeps an older review nonactionable',()=>{
 const sign=vi.fn<TradePanelProps['onSign']>(async()=>{}),ui=render(<TradePanel {...props({review,currentFingerprint:review.fingerprint,onSign:sign,timeGate:{...gate,stateKey:'40#0'}})}/>);
 expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();
 expect(ui.container.textContent).not.toContain('$25');
 expect(ui.container.querySelector('.ticket-details')?.textContent).not.toContain('As of MODEL 41′');
 fireEvent.click(cta());expect(sign).not.toHaveBeenCalled();
 ui.rerender(<TradePanel {...props({review,currentFingerprint:review.fingerprint,onSign:sign,timeGate:{...gate,stateKey:'42#0'}})}/>);
 expect(screen.getByRole('region',{name:'Purchase summary'}).hasAttribute('data-stale')).toBe(true);
 fireEvent.click(cta());expect(sign).not.toHaveBeenCalled();
 ui.rerender(<TradePanel {...props({review:{...review,modelStateKey:'bad-key'},currentFingerprint:review.fingerprint,onSign:sign,timeGate:gate})}/>);
 expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();
});
test('a future MODEL receipt waits for its entry minute and hides again on rewind',()=>{
 const future={id:'future-model-entry-causal',outcomeLabel:'FutureWinner',shares:10n*Q};
 const ui=render(<TradePanel {...props({timeGate:{...gate,stateKey:'40#0',minuteLabel:'40′'},confirmedPurchase:future})}/>);
 expect(ui.container.textContent).not.toContain('FutureWinner');
 ui.rerender(<TradePanel {...props({timeGate:gate,confirmedPurchase:{...future,minuteLabel:'41′'}})}/>);
 expect(screen.getByRole('status',{name:''}).textContent).toContain('Bought');
 ui.rerender(<TradePanel {...props({timeGate:{...gate,stateKey:'40#0',minuteLabel:'40′'},confirmedPurchase:future})}/>);
 expect(ui.container.textContent).not.toContain('FutureWinner');
 expect(cta().hasAttribute('data-done')).toBe(false);
});
test('same-stop drag hides a bought receipt and frozen quote before its tick',()=>{
 const listeners=new Set<()=>void>();let dragging=false;
 const source={subscribe:(listener:()=>void)=>{listeners.add(listener);return()=>{listeners.delete(listener);};},getSnapshot:()=>({minute:41,sub:null,committed:{minute:41,sub:null},tick:4,dragging,playing:false,held:false}) as never,getEntries:()=>({revision:0,entries:[]}),resetEntries:()=>{}};
 const purchase={id:'same-stop-buy',outcomeLabel:'Yes',shares:10n*Q,minuteLabel:'41′'};
 const fresh={...review,modelStateKey:'41.4#0'};
 const input=()=>props({review:fresh,currentFingerprint:fresh.fingerprint,timeGate:{...gate,stateKey:'41.4#0',source},confirmedPurchase:purchase});
 const ui=render(<TradePanel {...input()}/>);
 expect(ui.container.querySelector('.trade-feedback [role=status]')?.textContent).toContain('Bought');
 act(()=>{dragging=true;for(const listener of listeners)listener();});ui.rerender(<TradePanel {...input()}/>);
 expect(ui.container.querySelector('.trade-feedback [role=status]')?.textContent).toBe('Release to update');
 expect(ui.container.querySelector('.trade-buy-action[data-done]')).toBeNull();
 expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();
 expect(ui.container.textContent).not.toContain('$25.00');
});
test('model_drag_play_hold_and_pause_gate_keep_summary_and_pause_prices',()=>{
 const ui=render(<TradePanel {...props({review,currentFingerprint:review.fingerprint,timeGate:{...gate,reason:'Release the timeline to buy',dragging:true}})}/>);
 expect(screen.getByRole('region',{name:'Purchase summary'}).hasAttribute('data-stale')).toBe(true);expect(cta().disabled).toBe(true);
 for(const reason of ['Finishing your MODEL buy','Market paused · VAR review']){ui.rerender(<TradePanel {...props({review,currentFingerprint:review.fingerprint,timeGate:{...gate,reason},outcomeMultiples:new Map([[0,12500n]])})}/>);expect(cta().disabled).toBe(true);expect(screen.getByRole('status').textContent).toBe(reason);expect(screen.getByRole('radio',{name:'Yes'}).textContent).toContain('1.000');}
});
test('production_ticket_without_time_gate_has_no_model_markup',()=>{
 render(<TradePanel {...props()}/>);expect(document.querySelector('[data-model-time],.ticket-model-at,.ticket-outcome-multiple')).toBeNull();expect(screen.getByRole('radio',{name:'Yes'}).getAttribute('aria-describedby')!.split(' ')).toHaveLength(1);
});
test('model_behind_leaf_neutralizes_future_names_prices_review_and_hidden_details',()=>{
 const listeners=new Set<()=>void>();let dragging=false;
 const source={subscribe:(listener:()=>void)=>{listeners.add(listener);return()=>{listeners.delete(listener);};},getSnapshot:()=>({minute:dragging?10:41,sub:null,committed:{minute:41,sub:null},dragging,playing:false,held:false}) as never,getEntries:()=>({revision:0,entries:[]}),resetEntries:()=>{}};
 const ui=render(<TradePanel {...props({review:{...review,question:'Future secret market question',outcomeLabel:'FutureWinner'},currentFingerprint:review.fingerprint,timeGate:{...gate,source},outcomeLabels:[{index:0,label:'FutureWinner'},{index:1,label:'FutureLoser'}],outcomeMultiples:new Map([[0,876543n]])})}/>);
 act(()=>{dragging=true;for(const listener of listeners)listener();});ui.rerender(<TradePanel {...props({review:{...review,question:'Future secret market question',outcomeLabel:'FutureWinner'},currentFingerprint:review.fingerprint,timeGate:{...gate,source},outcomeLabels:[{index:0,label:'FutureWinner'},{index:1,label:'FutureLoser'}],outcomeMultiples:new Map([[0,876543n]])})}/>);
 expect(ui.container.innerHTML).not.toMatch(/FutureWinner|FutureLoser|Future secret|87\.65|25\.00|2\.500/);expect(screen.getByRole('status').textContent).toBe('Release to update');expect(cta().disabled).toBe(true);
});
// Operator 2026-10-25: during Play the price moves every sub-minute tick. Between a tick and its fresh quote the CTA keeps
// its label and look, never signs the stale quote, and a press in that window signs only the fresh admitted quote.
test('model_play_tick_keeps_the_cta_steady_and_a_press_signs_only_the_fresh_quote',async()=>{
 vi.useFakeTimers({toFake:['Date']});
 try{
  const sign=vi.fn<TradePanelProps['onSign']>(async(_snapshot)=>{}),playing={...gate,playing:true},fresh={...review,fingerprint:'d'.repeat(64),modelStateKey:'41.3#0'} as ReviewSnapshot;
  const ui=render(<TradePanel {...props({review,currentFingerprint:review.fingerprint,onSign:sign,timeGate:{...playing,stateKey:'41.3#0'}})}/>);
  expect(cta().textContent).toBe('Buy Yes');expect(cta().disabled).toBe(false);expect(screen.getByRole('region',{name:'Purchase summary'}).hasAttribute('data-stale')).toBe(false);
  // Steady between a tick and its fresh quote: the look stays, assistive tech hears it is not actionable yet.
  expect(cta().getAttribute('aria-disabled')).toBe('true');
  fireEvent.click(cta());expect(sign).not.toHaveBeenCalled();
  ui.rerender(<TradePanel {...props({review:fresh,currentFingerprint:fresh.fingerprint,onSign:sign,timeGate:{...playing,stateKey:'41.3#0'}})}/>);
  expect(sign).toHaveBeenCalledTimes(1);expect(sign.mock.calls[0]![0]).toEqual(fresh);
  // A stale press older than 500 ms is dropped, never replayed onto a later quote.
  ui.rerender(<TradePanel {...props({review:fresh,currentFingerprint:fresh.fingerprint,onSign:sign,timeGate:{...playing,stateKey:'41.4#0'}})}/>);fireEvent.click(cta());vi.setSystemTime(Date.now()+600);
  ui.rerender(<TradePanel {...props({review:{...fresh,fingerprint:'e'.repeat(64),modelStateKey:'41.4#0'},currentFingerprint:'e'.repeat(64),onSign:sign,timeGate:{...playing,stateKey:'41.4#0'}})}/>);expect(sign).toHaveBeenCalledTimes(1);
  await act(async()=>{});
  // Paused (not playing) a stale key still reads Updating price… and is disabled.
  ui.rerender(<TradePanel {...props({review:{...fresh,fingerprint:'e'.repeat(64),modelStateKey:'41.4#0'},currentFingerprint:'e'.repeat(64),onSign:sign,timeGate:{...gate,stateKey:'41.5#0'}})}/>);expect(cta().textContent).toBe('Updating price…');expect(cta().disabled).toBe(true);
 }finally{vi.useRealTimers();}
});
// Operator 2026-10-25: «Вот эти кнопки моргают очень часто при каждом обновлении цифр в реплее». During Play each sub-minute
// tick's chain read lags the time source by a few ms (`syncing`): the controls stay enabled through that lag, a stale quote
// still never signs, and only a lag past the tick budget (600 ms) disables them visibly; outside Play syncing disables at once.
test('model_play_tick_lag_keeps_outcomes_enabled_buy_blocked_and_disables_only_past_the_budget',async()=>{
 vi.useFakeTimers();
 try{
  const sign=vi.fn<TradePanelProps['onSign']>(async()=>{}),play={...gate,stateKey:'41.3#0',playing:true},fresh={...review,modelStateKey:'41.3#0'};
  const at=(timeGate:Record<string,unknown>)=><TradePanel {...props({review:fresh,currentFingerprint:fresh.fingerprint,onSign:sign,timeGate})}/>;
  const radios=()=>screen.getAllByRole('radio') as HTMLButtonElement[];
  const ui=render(at({...play,syncing:true}));
  expect(radios().map(r=>r.disabled)).toEqual([false,false]);
  expect(screen.getByRole('textbox').hasAttribute('disabled')).toBe(false);
  // The lagging tick still blocks the buy (aria-disabled; a press there waits for the fresh quote, see fp060-step6-money).
  expect(cta().getAttribute('aria-disabled')).toBe('true');
  // Ticks keep arriving: each lag ends within the budget, so the buttons never flip.
  for(let i=0;i<5;i++){
   await act(async()=>{vi.advanceTimersByTime(100);});ui.rerender(at({...play,syncing:false}));expect(radios().every(r=>!r.disabled)).toBe(true);
   ui.rerender(at({...play,syncing:true}));expect(radios().every(r=>!r.disabled)).toBe(true);
  }
  // A chain read stuck past the budget is real staleness: the controls show it.
  await act(async()=>{vi.advanceTimersByTime(650);});
  expect(radios().every(r=>r.disabled)).toBe(true);expect(sign).not.toHaveBeenCalled();
  ui.rerender(at({...play,syncing:false}));expect(radios().every(r=>!r.disabled)).toBe(true);
  // Not playing (seek, release): syncing disables at once, as before.
  ui.rerender(at({...play,playing:false,syncing:true}));expect(radios().every(r=>r.disabled)).toBe(true);
 }finally{vi.useRealTimers();}
});
