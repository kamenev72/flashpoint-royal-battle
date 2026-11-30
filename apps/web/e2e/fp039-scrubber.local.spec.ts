import {expect,test,type Page} from '@playwright/test';
type Port={seek:(m:number,sub?:'pre'|'post')=>Promise<void>;selectedMarketId:()=>string|null;markets:()=>readonly {key:string;marketId:string}[];state:()=>{minute:number;sub:'pre'|'post'|null;committed:{minute:number;sub:'pre'|'post'|null};dragging:boolean;playing:boolean;held:boolean};control:{markets:readonly {marketId:string;question:string}[];setFollow:(v:boolean)=>void;selectMarket:(id:string)=>boolean;setSpeed:(n:1|4)=>void}};
declare const window:Window&{fp039:Port};
const viewports=[{width:1512,height:860},{width:1440,height:900},{width:1440,height:780},{width:1280,height:720},{width:1920,height:1080}];
async function open(page:Page){await page.goto('/e2e/fixtures/fp039-match.html');await expect(page.locator('[data-script-ready]')).toBeVisible();await expect(page.getByRole('slider',{name:'Match minute'})).toBeVisible();}
async function seek(page:Page,m:number,sub?:'pre'|'post'){await page.evaluate(async({m,sub})=>window.fp039.seek(m,sub),{m,sub});}
async function id(page:Page,key:string){return page.evaluate(key=>window.fp039.markets().find(m=>m.key===key)!.marketId,key);}
async function question(page:Page,marketId:string){return page.evaluate(id=>window.fp039.control.markets.find(m=>m.marketId===id)!.question,marketId);}
async function selected(page:Page){return page.evaluate(()=>window.fp039.selectedMarketId());}
for(const viewport of viewports)test.describe(`${viewport.width}x${viewport.height}`,()=>{
 test.use({viewport});
 test('Follow crosses both births; the question cue selects the simultaneous next-goal market',async({page})=>{
  await open(page);await seek(page,0,'pre');const eq1=await id(page,'eq-arg-h1'),ng1=await id(page,'ng-h1'),eq2=await id(page,'eq-eng-h2'),ng2=await id(page,'ng-h2'),ng1Question=await question(page,ng1),ng2Question=await question(page,ng2);
  const follow=page.getByRole('switch',{name:'Follow new markets'});await expect(follow).toHaveAttribute('aria-checked','true');await seek(page,12,'post');expect(await selected(page)).toBe(eq1);
  const cue=page.locator('.ds35-question-cue .ds35-new-market');await expect(cue).toHaveAttribute('aria-label',`New market: ${ng1Question}. Jump in`);await cue.click();expect(await selected(page)).toBe(ng1);
  await seek(page,68,'post');expect(await selected(page)).toBe(eq2);await expect(cue).toHaveAttribute('aria-label',`New market: ${ng2Question}. Jump in`);await cue.click();expect(await selected(page)).toBe(ng2);
 });
 test('Follow off, reverse crossing and missing selections follow the single store policy',async({page})=>{
  await open(page);await seek(page,30);const eq1=await id(page,'eq-arg-h1'),ng1=await id(page,'ng-h1');await page.evaluate(id=>window.fp039.control.selectMarket(id),ng1);
  const follow=page.getByRole('switch',{name:'Follow new markets'});await follow.click();await expect(follow).toHaveAttribute('aria-checked','false');await seek(page,70);expect(await selected(page)).toBe(ng1);
  await follow.click();await expect(follow).toHaveAttribute('aria-checked','true');await seek(page,30);expect(await selected(page)).toBe(ng1);
  await seek(page,70);const eq2=await id(page,'eq-eng-h2');expect(await selected(page)).toBe(eq2);await seek(page,30);expect(await selected(page)).toBe(eq1);
 });
 test('APG keyboard exposes pre/post event stops and does not retain a cancelled gesture',async({page})=>{
  await open(page);await seek(page,11);const slider=page.getByRole('slider',{name:'Match minute'});await slider.focus();await slider.press('ArrowRight');expect(await page.evaluate(()=>window.fp039.state().committed)).toMatchObject({minute:12,sub:'pre'});await slider.press('ArrowRight');expect(await page.evaluate(()=>window.fp039.state().committed)).toMatchObject({minute:12,sub:'post'});
  await slider.press('Home');expect(await page.evaluate(()=>window.fp039.state().committed)).toMatchObject({minute:0,sub:'pre'});await slider.press('End');expect(await page.evaluate(()=>window.fp039.state().committed)).toMatchObject({minute:90,sub:'post'});
  await seek(page,30);const rail=await page.locator('.ds35-scrub-rail').boundingBox();expect(rail).not.toBeNull();const rulerY=rail!.y+8;await page.mouse.move(rail!.x+rail!.width/3,rulerY);await page.mouse.down();await page.mouse.move(rail!.x+rail!.width*.8,rulerY,{steps:12});await page.keyboard.press('Escape');await page.mouse.up();expect(await page.evaluate(()=>window.fp039.state().committed)).toMatchObject({minute:30,sub:null});expect(await page.evaluate(()=>window.fp039.state().dragging)).toBe(false);
 });
 test('replay controls and summary targets are at least 44px and do not expose future goals',async({page},info)=>{
  await open(page);await seek(page,0,'pre');const targets=await page.locator('.ds35-scrub-controls button,.ds35-follow-switch,.ds35-lane-hit').evaluateAll(elements=>elements.map(el=>{const r=el.getBoundingClientRect();return {name:el.getAttribute('aria-label')??el.textContent,lane:el.getAttribute('data-market-id'),width:r.width,height:r.height};}));await info.attach('target-sizes',{body:JSON.stringify(targets,null,2),contentType:'application/json'});
  // Lanes keep the compact reference rows; their ≥44px equivalent is the market row link (FP-060 Decisions 2026-11-11).
  expect(targets.filter(target=>target.lane).length).toBeGreaterThan(0);
  for(const target of targets){expect(target.width,target.name??'').toBeGreaterThanOrEqual(44);if(!target.lane){expect(target.height,target.name??'').toBeGreaterThanOrEqual(44);continue;}const link=await page.locator(`.ds35-mm-q[href="/markets/${target.lane}"]`).boundingBox();expect(link,target.name??'').not.toBeNull();expect(link!.width).toBeGreaterThanOrEqual(44);expect(link!.height).toBeGreaterThanOrEqual(44);}
  const hints=await page.locator('.ds35-scrub').evaluate(root=>[...root.querySelectorAll('*')].flatMap(el=>[el.childNodes.length===1&&el.firstChild?.nodeType===Node.TEXT_NODE?el.textContent:'',el.getAttribute('aria-label'),el.getAttribute('title')]).join('\n'));
  expect(hints).not.toMatch(/Goal (England|Argentina)|1–1|1–2|2–2|Will .*equaliz|Who .*next goal/i);await expect(page.getByRole('slider',{name:'Match minute'})).toHaveAttribute('aria-valuemin','0');await expect(page.getByRole('slider',{name:'Match minute'})).toHaveAttribute('aria-valuemax','90');
 });
 test('Play4x keeps MODEL and replay honesty visible at the two births and VAR',async({page},info)=>{
  await open(page);await page.getByRole('button',{name:'4× speed',exact:true}).click();const observations:unknown[]=[];
  for(const minute of [11,67,87]){await seek(page,minute);await page.getByRole('button',{name:'Play replay',exact:true}).click();await expect.poll(()=>page.evaluate(()=>window.fp039.state().minute),{timeout:10000}).toBeGreaterThan(minute);const observed=await page.evaluate(()=>({state:window.fp039.state(),text:document.body.innerText,liveClocks:document.querySelectorAll('.clock-live').length,clockStates:[...document.querySelectorAll('.match-clock')].map(el=>el.getAttribute('data-state'))}));observations.push(observed);expect(observed.text).toContain('MODEL · TEST USDC');await expect(page.locator('.ds35-model-chip')).toBeVisible();await expect(page.locator('.ds35-model-chip')).toHaveText('MODEL · scripted replay');expect(observed.text).not.toMatch(/\bLIVE\b/i);expect(observed.liveClocks).toBe(0);for(const state of observed.clockStates)expect(state).toMatch(/^(replay|paused)$/);await page.getByRole('button',{name:'Pause replay',exact:true}).click();}
  await info.attach('play4x-honesty',{body:JSON.stringify(observations,null,2),contentType:'application/json'});
 });
});
test('wallet hold refuses pointer, keyboard and market changes, then resumes after cancel',async({page})=>{
 await open(page);await seek(page,30);await page.getByRole('textbox',{name:/Amount TEST USDC/}).fill('25');await expect(page.locator('.trade-buy-action')).toBeEnabled();await page.locator('.trade-buy-action').click();const dialog=page.getByRole('dialog');await expect(dialog).toContainText(/no funds move/i);const before=await selected(page);expect(await page.evaluate(()=>window.fp039.state().held)).toBe(true);await page.evaluate(()=>{window.fp039.control.setFollow(false);window.fp039.control.selectMarket(window.fp039.markets()[1].marketId);});expect(await selected(page)).toBe(before);await seek(page,70);expect(await page.evaluate(()=>window.fp039.state().committed.minute)).toBe(30);await dialog.getByRole('button',{name:/Cancel/}).click();expect(await page.evaluate(()=>window.fp039.state().held)).toBe(false);await seek(page,70);expect(await page.evaluate(()=>window.fp039.state().committed.minute)).toBe(70);
});
