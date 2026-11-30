import {test,expect} from '@playwright/test';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
const url='/e2e/fixtures/ds3-catalog.html';
for(const width of [320,390,1440]) {
 test(`DS3 catalog geometry, local fonts and exact primary states at ${width}`,async({page},testInfo)=>{
  const external:string[]=[];page.on('request',request=>{if(!/^https?:\/\/(?:127\.0\.0\.1|localhost)(?::\d+)?\//.test(request.url())&&!request.url().startsWith('data:'))external.push(request.url());});
  await page.setViewportSize({width,height:800});await page.goto(url);await page.evaluate(()=>document.fonts.ready);
  await expect(page.getByRole('heading',{level:1})).toHaveText('Night Match · DS3.2');
  expect(external).toEqual([]);expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
  const primary=page.getByTestId('primary-default');
  const read=(element:HTMLElement)=>{const c=getComputedStyle(element),r=element.getBoundingClientRect();return {bg:c.backgroundColor,color:c.color,font:c.fontFamily,weight:c.fontWeight,transform:c.transform,width:r.width,height:r.height,left:r.left,right:r.right};};
  const normal=await primary.evaluate(read);expect(normal.bg).toBe('rgb(255, 69, 0)');expect(normal.color).toBe('rgb(16, 20, 22)');expect(normal.font).toContain('Barlow Condensed');expect(normal.weight).toBe('800');expect(normal.height).toBeGreaterThanOrEqual(48);expect(normal.left).toBeGreaterThanOrEqual(0);expect(normal.right).toBeLessThanOrEqual(width);
  await primary.hover();await expect.poll(()=>primary.evaluate(e=>getComputedStyle(e).backgroundColor)).toBe('rgb(255, 106, 43)');const hover=await primary.evaluate(read);expect(hover.width).toBe(normal.width);expect(hover.height).toBe(normal.height);
  await primary.focus();expect(await primary.evaluate(e=>getComputedStyle(e).boxShadow)).toContain('255, 226, 150');
  const point=await primary.boundingBox();await page.mouse.move(point!.x+point!.width/2,point!.y+point!.height/2);await page.mouse.down();await expect.poll(()=>primary.evaluate(e=>getComputedStyle(e).backgroundColor)).toBe('rgb(242, 65, 0)');await page.mouse.up();
  await page.screenshot({path:testInfo.outputPath(`ds3-${width}.png`),fullPage:true});
 });
 test(`DS3 catalog text 200% remains usable at ${width}`,async({page},testInfo)=>{
  await page.setViewportSize({width,height:640});await page.goto(url);await page.addStyleTag({content:'html{font-size:200% !important}'});
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
  const amount=page.getByRole('textbox',{name:'Amount USDC'});await amount.focus();await amount.scrollIntoViewIfNeeded();expect(await amount.evaluate(e=>{const r=e.getBoundingClientRect();return r.left>=0&&r.right<=innerWidth+1&&r.width>0;})).toBe(true);
  await page.screenshot({path:testInfo.outputPath(`ds3-${width}-text200.png`),fullPage:true});
 });
}
test('binary/K4 selections retain labels, checks, immutable roles and tint without lava',async({page})=>{
 await page.goto(url);const no=page.getByRole('radio',{name:'NO',exact:true});await no.click();await expect(no).toHaveAttribute('aria-checked','true');
 expect(await no.evaluate(e=>getComputedStyle(e.querySelector('.ui-choice-check')!).visibility)).toBe('visible');
 expect(await no.evaluate(e=>getComputedStyle(e).color)).toBe('rgb(255, 122, 138)');expect(await no.evaluate(e=>getComputedStyle(e).backgroundColor)).not.toBe('rgb(255, 69, 0)');
 for(const [name,role,marker] of [['Team A','a','●'],['Team B','b','■'],['Team C','c','▲'],['Abandoned','d','◆']]){const choice=page.getByRole('radio',{name,exact:true});await choice.click();await expect(choice).toHaveAttribute('data-outcome-role',role);await expect(choice).toHaveAttribute('aria-checked','true');await expect(choice.locator('.ui-outcome-marker')).toHaveText(marker);}
});
test('loading label retains width and disabled action is explained',async({page})=>{
 await page.goto(url);const loading=page.getByTestId('loading-toggle'),before=await loading.boundingBox();await loading.click();await expect(loading).toHaveAttribute('aria-busy','true');await expect(loading).toBeDisabled();const after=await loading.boundingBox();expect(after!.width).toBe(before!.width);expect(after!.height).toBe(before!.height);await expect(loading).toHaveText('BUY YES · LOADING DEMO');
 const ticket=page.getByRole('region',{name:'Ticket and table'});const buy=ticket.getByRole('button',{name:'BUY YES',exact:true});await expect(buy).toBeDisabled();await expect(page.locator('#ticket-reason')).toBeVisible();await expect(ticket.locator('.ui-count-up')).toHaveCount(0);
});
test('tabs and dialog retain keyboard owners and reduced motion ends immediately',async({page})=>{
 await page.emulateMedia({reducedMotion:'reduce'});await page.goto(url);const tab=page.getByRole('tab',{name:'Top Holders',exact:true});await tab.focus();await page.keyboard.press('End');await expect(page.getByRole('tabpanel')).toHaveText('Illustrative activity');await page.keyboard.press('Home');await expect(page.getByRole('tabpanel')).toHaveText('Illustrative holders');
 const trigger=page.getByRole('button',{name:'Open dialog',exact:true});await trigger.click();await expect(page.getByRole('dialog')).toBeVisible();await page.keyboard.press('Escape');await expect(page.getByRole('dialog')).toHaveCount(0);await expect(trigger).toBeFocused();
 expect(await page.locator('.ui-count-up').first().evaluate(e=>e.textContent)).toBe('12.4012.40');
 expect(await page.locator('.ds-motion-rise').evaluate(e=>getComputedStyle(e).animationName)).toBe('none');
});
test('blocked self-hosted fonts retain readable fallback geometry',async({page})=>{
 await page.route('**/fonts/*.woff2',route=>route.abort());await page.setViewportSize({width:320,height:640});await page.goto(url);
 expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);expect(await page.getByRole('heading',{level:1}).evaluate(e=>getComputedStyle(e).fontFamily)).toContain('Arial Narrow');
 await expect(page.getByTestId('primary-default')).toBeVisible();
});


test('catalog exposes the full canonical token inventory and explicitly MODEL score preview',async({page})=>{
 const source=readFileSync(resolve(import.meta.dirname,'../src/styles/tokens.css'),'utf8');
 const owner=source.match(/:root\s*\{([^{}]+)\}/)![1]!;
 const expected=[...owner.matchAll(/(--ds-[\w-]+)\s*:/g)].map(m=>m[1]);
 await page.goto(url);await page.getByRole('region',{name:'Tokens',exact:true}).getByText('All token roles',{exact:true}).click();
 const actual=await page.getByRole('region',{name:'Tokens',exact:true}).locator('dt').allTextContents();
 expect(actual).toEqual(expected);
 await expect(page.getByText('MODEL · Score change preview',{exact:true})).toBeVisible();
 await page.getByLabel('Reduced motion preview',{exact:true}).check();
 await expect(page.locator('[data-score-change]')).toHaveCount(0);
 await expect(page.getByText('MODEL · Score change preview · final score 1–0',{exact:true})).toBeVisible();
});


// Preserve the old primitive target property with actual layout, including one-letter labels.
for(const width of [390,1440])for(const blockedFonts of [false,true]){
 test('all visible primitive targets keep 44px at '+width+' fonts '+(blockedFonts?'blocked':'ready'),async({page})=>{
  if(blockedFonts)await page.route('**/fonts/*.woff2',route=>route.abort());
  await page.setViewportSize({width,height:900});await page.goto(url);await page.evaluate(()=>document.fonts.ready);
  const targets=await page.locator('.ui-button,.ui-chip,.ui-tabs-trigger,.ui-toggle-item').evaluateAll(elements=>elements.filter(e=>e.getClientRects().length>0).map(e=>{const r=e.getBoundingClientRect();return {label:e.textContent,width:r.width,height:r.height,primary:e.classList.contains('ui-button--primary')};}));
  expect(targets.length).toBeGreaterThan(20);
  for(const target of targets){expect(target.width,JSON.stringify(target)).toBeGreaterThanOrEqual(44);expect(target.height,JSON.stringify(target)).toBeGreaterThanOrEqual(target.primary?48:44);}
 });
}
const builtHtml=readFileSync(resolve(import.meta.dirname,'../dist/index.html'),'utf8');
const builtAsset=builtHtml.match(/<link\b[^>]*href="([^"]+\.css)"[^>]*>/)?.[1];
if(!builtAsset||!/^\/assets\/[\w.-]+\.css$/.test(builtAsset))throw new Error('Fresh production CSS asset is required before this suite');
const builtCss=readFileSync(resolve(import.meta.dirname,'../dist',builtAsset.slice(1)),'utf8');
test('fresh built CSS keeps floating layers matte with reduced transparency',async({page,context})=>{
 await page.goto(url);
 // Isolate the built CSS: no Vite development stylesheet may mask a broken production rule.
 await page.evaluate(()=>{document.querySelectorAll('style,link[rel=stylesheet]').forEach(e=>e.remove());document.body.innerHTML='<div class="glass ui-dialog">Dialog</div><div class="glass ui-toast">Toast</div><button class="ui-button ui-button--primary glass-cta">Buy</button>';});
 await page.addStyleTag({content:builtCss});
 expect(await page.locator('link[rel=stylesheet],style[data-vite-dev-id]').count()).toBe(0);
 const session=await context.newCDPSession(page);
 for(const reduced of [false,true]){
  await session.send('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-transparency',value:reduced?'reduce':'no-preference'}]});
  expect(await page.evaluate(()=>matchMedia('(prefers-reduced-transparency: reduce)').matches)).toBe(reduced);
  for(const selector of ['.glass.ui-dialog','.glass.ui-toast']){
   const style=await page.locator(selector).evaluate(e=>{const c=getComputedStyle(e);return {bg:c.backgroundColor,image:c.backgroundImage,opacity:c.opacity,blur:c.backdropFilter};});
   expect(style.bg,selector).toMatch(/^rgb\(\d+, \d+, \d+\)$/);
   expect(style.image,selector).toBe('none');expect(style.opacity,selector).toBe('1');expect(style.blur,selector).toBe('none');
  }
  // Adding the stylesheet can start the real button's color transition; assert its settled state.
  await expect.poll(()=>page.locator('.glass-cta').evaluate(e=>{const c=getComputedStyle(e);return {bg:c.backgroundColor,color:c.color,image:c.backgroundImage};})).toEqual({bg:'rgb(255, 69, 0)',color:'rgb(16, 20, 22)',image:'none'});
 }
 await session.detach();
});
