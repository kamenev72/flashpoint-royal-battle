import {expect,test,type Page} from '@playwright/test';
import {fixed} from '../src/purchases/position-text';
import {signedUsd,usd} from '../src/display/roi-display';
import {formatTokensQ64} from '../src/display/tokens';
import type {TimelineState} from './fixtures/fp039-timeline';
import {copy} from '../src/copy';
test.use({viewport:{width:1512,height:860}});
type Port={seek:(m:number,sub?:'pre'|'post')=>Promise<void>;timeline:()=>TimelineState;markets:()=>readonly {key:string;marketId:string}[];journal:()=>readonly {id:string}[];purchaseQuoteAttempts:()=>number;state:()=>{minute:number;committed:{minute:number};dragging:boolean;playing:boolean;held:boolean};selectedMarketId:()=>string|null;control:{seek:(minute:number,options:{phase:'drag'|'commit'})=>void;selectMarket:(id:string)=>boolean;resetEntries:()=>void;setSpeed:(n:1|4)=>void;subscribe:(listener:()=>void)=>()=>void;getSnapshot:()=>{minute:number;tick?:number};play:()=>void;pause:()=>void}};
declare const window:Window&{fp039:Port};
async function open(page:Page){await page.goto('/e2e/fixtures/fp039-match.html');await expect(page.locator('[data-script-ready]')).toBeVisible();}
async function seek(page:Page,m:number,sub?:'pre'|'post'){await page.evaluate(async({m,sub})=>window.fp039.seek(m,sub),{m,sub});}
async function select(page:Page,key:string){const id=await page.evaluate(key=>window.fp039.markets().find(m=>m.key===key)!.marketId,key);expect(await page.evaluate(id=>window.fp039.control.selectMarket(id),id)).toBe(true);await expect.poll(()=>page.evaluate(()=>window.fp039.selectedMarketId())).toBe(id);await expect(page.locator(`.ds35-lane-hit[data-market-id="${id}"]`)).toHaveAttribute('aria-current','true');}
async function buy(page:Page){const before=await page.evaluate(()=>window.fp039.journal().length);await page.getByRole('textbox',{name:/Amount TEST USDC/}).fill('25');await expect(page.locator('.trade-buy-action')).toBeEnabled();await page.locator('.trade-buy-action').click();const dialog=page.getByRole('dialog');await expect(dialog).toContainText(/no funds move/i);await dialog.getByRole('button',{name:'Confirm simulation',exact:true}).click();await expect.poll(()=>page.evaluate(()=>window.fp039.journal().length)).toBe(before+1);return page.evaluate(()=>window.fp039.journal().at(-1)!.id);}
test('E2E-1 keyboard 30 Yes25 settles to the engine payout; rewind keeps future buys neutral',async({page},info)=>{
 await open(page);await seek(page,29);const slider=page.getByRole('slider',{name:'Match minute'});await slider.focus();await slider.press('ArrowRight');await expect(slider).toHaveAttribute('aria-valuenow','30');await select(page,'eq-arg-h1');const id=await buy(page);
 await expect(page.locator('.trade-buy-action')).toHaveText('✓ Bought');await expect(page.locator('.trade-feedback [role=status]')).toContainText(/Bought .* tokens at 30′ \(MODEL\)/);await expect(page.locator('.your-position-buys-table tr[data-state=filled]')).toContainText('30′');
 const entry=await page.evaluate(id=>{const e=window.fp039.timeline().entries.find(e=>e.id===id)!;return {id:e.id,market:e.market,minute:e.minute,shares:String(e.fill.shares),gross:String(e.grossMicro),fee:String(e.fill.fee),net:String(e.fill.net)};},id);await info.attach('actual-model-entry',{body:JSON.stringify(entry,null,2),contentType:'application/json'});expect(entry).toMatchObject({id,market:'eq-arg-h1',minute:30,gross:'25000000'});expect(BigInt(entry.fee)+BigInt(entry.net)).toBe(25000000n);
 await page.getByRole('switch',{name:'Follow new markets'}).click();await expect(page.getByRole('switch',{name:'Follow new markets'})).toHaveAttribute('aria-checked','false');
 await seek(page,45,'post');expect(await page.evaluate(()=>window.fp039.selectedMarketId())).toBe(await page.evaluate(()=>window.fp039.markets().find(m=>m.key==='eq-arg-h1')!.marketId));const settled=await page.evaluate(()=>{const t=window.fp039.timeline(),p=t.position('eq-arg-h1',t.stopAt(45,'post'))!;return {total:String(p.settlement!.total),gross:String(p.grossPaid),kind:p.status};});expect(settled.kind).toBe('won');const payout=BigInt(settled.total),profit=payout-BigInt(settled.gross);await expect(page.locator('.your-position-result')).toHaveAttribute('data-phase','final');await expect(page.locator('.your-position-result-figure b')).toHaveText(signedUsd(profit));await expect(page.locator('.your-position-result-sub')).toContainText(`Payout ${usd(payout)} · final`);
 await seek(page,29);await expect(page.locator('.your-position[data-model]')).toContainText('Not filled yet at 29′ · your first buy fills at 30′');await expect(page.locator('.your-position-pay,.your-position-buys-table')).toHaveCount(0);await expect(page.locator('[data-testid=entry-ghost]')).toHaveText('You');
 await expect(page.getByRole('region',{name:'Claim funds'})).toHaveCount(0);await expect(page.getByRole('button',{name:'Review claim'})).toHaveCount(0);await expect(page.getByRole('button',{name:/Share/})).toHaveCount(0);expect((await page.locator('ol.ui-toast-viewport').allTextContents()).join(' ')).not.toMatch(/Bought|Activity/);
});
test('same-stop tick rewind keeps a bought side private until its own tick',async({page})=>{
 await open(page);await seek(page,30);await select(page,'eq-arg-h1');
 const pauseAtTick=()=>page.evaluate(()=>new Promise<void>((resolve,reject)=>{
  const control=window.fp039.control,timeout=window.setTimeout(()=>{unsubscribe();reject(Error('MODEL tick 4 not reached'));},5000);
  const unsubscribe=control.subscribe(()=>{const snapshot=control.getSnapshot();if(snapshot.minute!==30||snapshot.tick!==4)return;unsubscribe();control.pause();clearTimeout(timeout);resolve();});
  control.play();
 }));
 await pauseAtTick();const id=await buy(page);
 const admitted=await page.evaluate(id=>{const timeline=window.fp039.timeline(),entry=timeline.entries.find(item=>item.id===id)!;return {stop:entry.stop,tick:entry.tick,past:timeline.position(entry.market,entry.stop,0)?.ghostEntries.includes(id),now:timeline.position(entry.market,entry.stop,4)?.visibleEntries.includes(id)};},id);
 expect(admitted).toMatchObject({tick:4,past:true,now:true});
 await expect(page.locator('.your-position-buys-table tr[data-state=filled]')).toHaveCount(1);
 await expect(page.locator('.ds35-scrub-entry[data-outcome-role=yes]')).toHaveCount(1);
 await expect.poll(()=>page.evaluate(()=>window.fp039.state().held)).toBe(false);
 await page.evaluate(()=>window.fp039.control.seek(30,{phase:'drag'}));
 await expect.poll(()=>page.evaluate(()=>window.fp039.state().dragging)).toBe(true);
 await expect(page.locator('.market-question')).toContainText('Release to update');
 await expect(page.locator('.your-position-pay,.your-position-buys-table')).toHaveCount(0);
 await expect(page.locator('.trade-buy-action[data-done]')).toHaveCount(0);
 await expect(page.locator('.trade-feedback')).not.toContainText('Bought');
 await expect(page.locator('.ds35-scrub-entry')).toHaveCount(0);
 await expect(page.locator('[aria-label="Key moments"]')).not.toContainText('Your entry · Yes');
 await page.evaluate(()=>window.fp039.control.seek(30,{phase:'commit'}));
 await expect(page.locator('.your-position-note')).toContainText('Not filled yet at 30′');
 await expect(page.locator('.your-position-pay,.your-position-buys-table')).toHaveCount(0);
 await expect(page.locator('.trade-buy-action[data-done]')).toHaveCount(0);
 await expect(page.locator('.trade-feedback')).not.toContainText('Bought');
 await expect(page.locator('.ds35-scrub-entry')).toHaveCount(0);
 await expect(page.locator('[aria-label="Key moments"]')).not.toContainText('Your entry · Yes');
 await expect(page.locator('[data-testid=entry-ghost]')).toHaveText('You');
 await pauseAtTick();
 await expect(page.locator('.your-position-buys-table tr[data-state=filled]')).toHaveCount(1);
 await expect(page.locator('.ds35-scrub-entry[data-outcome-role=yes]')).toHaveCount(1);
});
test('past-buy quote, receipt and shares match engine preview on four markets at birth and open stops',async({page},info)=>{
 test.setTimeout(180000);await open(page);const evidence:unknown[]=[];
 for(const key of ['eq-arg-h1','ng-h1','eq-eng-h2','ng-h2'])for(const phase of ['birth','open']){
  await page.evaluate(()=>window.fp039.control.resetEntries());const half=key.endsWith('h1')?1:2,minute=phase==='birth'?(half===1?12:68):(half===1?30:70);await seek(page,minute,phase==='birth'?'post':undefined);await select(page,key);
  const expected=await page.evaluate(({key,minute,phase})=>{const timeline=window.fp039.timeline(),stop=timeline.stopAt(minute,phase==='birth'?'post':undefined),q=timeline.previewBuy({market:key,stop,outcome:0,grossMicro:25000000n}),side=timeline.sides(key,stop)[0];return {stop,price:String(side.priceQ64),shares:String(q.shares),fee:String(q.fee),net:String(q.net)};},{key,minute,phase});
  await expect(page.locator('.ticket-outcomes button').first().locator('.ticket-outcome-price')).toContainText(fixed(BigInt(expected.price),1n<<64n,3));const id=await buy(page);
  const actual=await page.evaluate(id=>{const e=window.fp039.timeline().entries.find(e=>e.id===id)!;return {stop:e.stop,shares:String(e.fill.shares),fee:String(e.fill.fee),net:String(e.fill.net)};},id);expect(actual).toEqual({stop:expected.stop,shares:expected.shares,fee:expected.fee,net:expected.net});evidence.push({key,minute,phase,id,expected,actual});
  const row=page.locator('.your-position-buys-table tr[data-state=filled]');await expect(row).toContainText(`${minute}′`);await expect(row.locator('td').nth(2)).toHaveText(usd(25000000n));await expect(row.locator('td').nth(3)).toHaveText(formatTokensQ64(BigInt(expected.shares)));
 }
 expect(evidence).toHaveLength(8);await info.attach('eight-model-roundtrips',{body:JSON.stringify(evidence,null,2),contentType:'application/json'});
});
test('Play4x and the88 VAR show MODEL replay; hiding and returning preserves liveness',async({page},info)=>{
 test.setTimeout(60000);await open(page);await seek(page,88,'post');await select(page,'eq-eng-h2');await expect(page.locator('.trade-buy-action')).toBeDisabled();await expect(page.locator('.trade-panel')).toContainText(/Market paused/);await expect(page.locator('.ticket-outcome-price').first()).not.toContainText('—');await expect(page.locator('.ticket-outcome-multiple').first()).toContainText('NOW ×');
 const errors=[copy.termsChainUnverified,copy.marketServiceUnavailable,'Market temporarily unavailable'],body=await page.locator('body').innerText();for(const error of errors)expect(body).not.toContain(error);
 await seek(page,0,'pre');await page.getByRole('button',{name:'4× speed',exact:true}).click();await page.getByRole('button',{name:'Play replay',exact:true}).click();await expect.poll(()=>page.evaluate(()=>window.fp039.state().minute)).toBeGreaterThan(0);
 // Headless Chromium keeps visibilityState 'visible' after a CDP minimize (checked 2026-11-11 on headless shell 153), so the
 // page visibility is shadowed on document: the app reads only document.visibilityState at call time and listens on document.
 const setHidden=(hidden:boolean)=>page.evaluate(hidden=>{
  if(hidden){Object.defineProperty(document,'visibilityState',{configurable:true,get:()=>'hidden'});Object.defineProperty(document,'hidden',{configurable:true,get:()=>true});}
  else{delete (document as {visibilityState?:unknown}).visibilityState;delete (document as {hidden?:unknown}).hidden;}
  document.dispatchEvent(new Event('visibilitychange',{bubbles:true}));
 },hidden);
 const visibility:unknown[]=[];
 try{
  await setHidden(true);
  await expect.poll(()=>page.evaluate(()=>document.visibilityState)).toBe('hidden');
  await expect.poll(()=>page.evaluate(()=>window.fp039.state().playing)).toBe(false);
  visibility.push(await page.evaluate(()=>({visibility:document.visibilityState,state:window.fp039.state()})));
  // A hidden page admits no draft and no buy at 30′, the minute that admits both after the return below.
  await seek(page,30);await page.waitForTimeout(1000);await expect(page.getByRole('textbox',{name:/Amount TEST USDC/})).toBeDisabled();await expect(page.locator('.trade-buy-action')).toBeDisabled();
 }finally{await setHidden(false);}
 await expect.poll(()=>page.evaluate(()=>document.visibilityState)).toBe('visible');
 await seek(page,30);expect(await page.evaluate(()=>window.fp039.state().minute)).toBe(30);
 await page.getByRole('textbox',{name:/Amount TEST USDC/}).fill('25');await expect(page.locator('.trade-buy-action')).toBeEnabled();
 visibility.push(await page.evaluate(()=>({visibility:document.visibilityState,state:window.fp039.state()})));
 await info.attach('shadowed-visibility',{body:JSON.stringify({browser:page.context().browser()!.version(),observations:visibility},null,2),contentType:'application/json'});
 // Text content, not innerText: the honesty chips are uppercased by CSS.
 await expect(page.locator('body')).toContainText('MODEL · TEST USDC');await expect(page.locator('body')).toContainText('MODEL · scripted replay');expect(await page.locator('body').innerText()).not.toMatch(/\bLIVE\b/i);await expect(page.locator('.clock-live')).toHaveCount(0);expect(await page.locator('.match-clock').getAttribute('data-state')).toMatch(/^(replay|paused)$/);
});
test('Play4x and 88 VAR retain portable MODEL liveness after a pause and seek',async({page},info)=>{
 await open(page);await seek(page,88,'post');await select(page,'eq-eng-h2');await expect(page.locator('.trade-buy-action')).toBeDisabled();await expect(page.locator('.trade-panel')).toContainText(/Market paused/);await expect(page.locator('.ticket-outcome-multiple').first()).toContainText('NOW ×');
 await seek(page,0,'pre');await page.getByRole('button',{name:'4× speed',exact:true}).click();await page.getByRole('button',{name:'Play replay',exact:true}).click();await expect.poll(()=>page.evaluate(()=>window.fp039.state().minute)).toBeGreaterThan(0);await expect(page.locator('body')).toContainText('MODEL · scripted replay');await expect(page.locator('.clock-live')).toHaveCount(0);
 await page.getByRole('button',{name:'Pause replay',exact:true}).click();await seek(page,30);await page.getByRole('textbox',{name:/Amount TEST USDC/}).fill('25');await expect(page.locator('.trade-buy-action')).toBeEnabled();const state=await page.evaluate(()=>({visibility:document.visibilityState,state:window.fp039.state()}));expect(state.visibility).toBe('visible');expect(state.state.minute).toBe(30);await info.attach('portable-play4x-liveness',{body:JSON.stringify(state),contentType:'application/json'});
});
test('drag stops autoquotes and stale minute cannot open a wallet before a fresh quote',async({page})=>{
 await open(page);await seek(page,30);await select(page,'eq-arg-h1');
 const buy=page.locator('.trade-buy-action');
 await page.getByRole('textbox',{name:/Amount TEST USDC/}).fill('25');await expect(buy).toBeEnabled();
 const rail=await page.locator('.ds35-scrub-rail').boundingBox();expect(rail).not.toBeNull();
 // The middle of the rail is a market lane button, which intentionally stops pointer propagation.
 // Start on the timeline ruler above the lanes so the scrubber owns the gesture.
 const rulerY=rail!.y+8;
 await page.mouse.move(rail!.x+rail!.width/3,rulerY);await page.mouse.down();
 const before=await page.evaluate(()=>window.fp039.purchaseQuoteAttempts());
 await page.mouse.move(rail!.x+rail!.width*31/90,rulerY,{steps:3});
 await expect.poll(()=>page.evaluate(()=>window.fp039.state().dragging)).toBe(true);
 await expect(buy).toBeDisabled();await expect(page.locator('.trade-panel')).toContainText('Release the timeline to buy');
 await page.waitForTimeout(100);expect(await page.evaluate(()=>window.fp039.purchaseQuoteAttempts())).toBe(before);
 await page.mouse.up();await expect.poll(()=>page.evaluate(()=>window.fp039.state().dragging)).toBe(false);
 await expect(page.locator('.ticket-model-at')).toContainText('31′');await expect(buy).toBeEnabled();
 await expect.poll(()=>page.evaluate(()=>window.fp039.purchaseQuoteAttempts())).toBe(before+1);

 // The DOM still has the 31′ review when the source advances synchronously to 32′. A stale click must be rejected
 // by the live state key before even opening the synthetic wallet; a new quote for 32′ may open it afterwards.
 const stale=await buy.evaluate(button=>{
  window.fp039.control.seek(32,{phase:'commit'});
  const wasEnabled=!(button as HTMLButtonElement).disabled;
  (button as HTMLButtonElement).click();
  return {wasEnabled,minute:window.fp039.state().committed.minute};
 });
 expect(stale).toEqual({wasEnabled:true,minute:32});
 await page.waitForTimeout(650); // A queued press would open the wallet within 500 ms; this stale click must never do so.
 await expect(page.getByRole('dialog')).toHaveCount(0);
 expect(await page.evaluate(()=>window.fp039.journal().length)).toBe(0);
 await expect(page.locator('.ticket-model-at')).toContainText('32′');
 await expect(buy).toBeEnabled();await expect(buy).not.toHaveAttribute('aria-disabled','true');
 await buy.click();const dialog=page.getByRole('dialog');await expect(dialog).toBeVisible();
 await expect(dialog.locator('dt:text("Price frozen at") + dd')).toHaveText('32′');
 expect(await page.evaluate(()=>window.fp039.journal().length)).toBe(0);
 await dialog.getByRole('button',{name:'Confirm simulation'}).click();
 await expect.poll(()=>page.evaluate(()=>window.fp039.journal().length)).toBe(1);
 const saved=await page.evaluate(()=>{
  const timeline=window.fp039.timeline();
  return {journal:window.fp039.journal().map(row=>row.id),entries:timeline.entries.map(entry=>({id:entry.id,minute:timeline.stops[entry.stop]!.minute}))};
 });
 expect(saved.entries).toEqual([{id:saved.journal[0],minute:32}]);
});
