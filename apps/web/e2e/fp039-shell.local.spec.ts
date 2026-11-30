import {expect,test,type Page,type TestInfo} from '@playwright/test';
// Replayed against the current six-market MODEL screen; full-page sections may scroll at the accepted 44px density.
const viewports=[{width:1512,height:860},{width:1440,height:900},{width:1440,height:780},{width:1280,height:720},{width:1920,height:1080}] as const;
type LocalPort={seek:(minute:number,sub?:'pre'|'post')=>Promise<void>;markets:()=>readonly {key:string;marketId:string}[];selectedMarketId:()=>string|null;journal:()=>readonly unknown[];control:{selectMarket:(id:string)=>boolean;resetEntries:()=>void;setFollow:(on:boolean)=>void}};
declare const window:Window&{fp039:LocalPort};
async function seek(page:Page,minute:number,sub?:'pre'|'post'){
 await page.evaluate(async({minute,sub})=>window.fp039.seek(minute,sub),{minute,sub});
}
async function open(page:Page){
 await page.goto('/e2e/fixtures/fp039-match.html');
 await expect(page.locator('[data-script-ready]')).toBeVisible();
 await expect(page.locator('.ds35-scrub')).toBeVisible();
}
async function buy(page:Page){
 const before=await page.evaluate(()=>window.fp039.journal().length);
 const purchase=page.getByRole('region',{name:'Purchase',exact:true});
 await purchase.getByRole('textbox',{name:/Amount TEST USDC/}).fill('25');
 await expect(purchase.locator('.trade-buy-action')).toBeEnabled();
 await purchase.locator('.trade-buy-action').click();
 const dialog=page.getByRole('dialog');
 await expect(dialog).toContainText(/no funds move/i);
 await dialog.getByRole('button',{name:/^Confirm/}).click();
 await expect.poll(()=>page.evaluate(()=>window.fp039.journal().length)).toBe(before+1);
 await expect(page.locator('.your-position[data-model]')).toBeVisible();
}
async function measure(page:Page,info:TestInfo,state:string){
 await page.evaluate(()=>scrollTo(0,0));
 const report=await page.evaluate(()=>{
  const selectors={scoreboard:'.ds35-scoreboard-row',scrubber:'.ds35-scrub',question:'.market-area-question',markets:'.ds35-mm-list',chart:'.market-chart-plot',outcomes:'.ticket-outcomes',cta:'.trade-buy-action',position:'.your-position[data-model]'};
  const rects=Object.fromEntries(Object.entries(selectors).map(([name,selector])=>{
   const element=document.querySelector<HTMLElement>(selector),r=element?.getBoundingClientRect();
   return [name,r?{top:r.top,bottom:r.bottom,left:r.left,right:r.right,width:r.width,height:r.height}:null];
  }));
  const cta=document.querySelector<HTMLElement>(selectors.cta),ticket=document.querySelector<HTMLElement>('.trade-panel'),cr=cta?.getBoundingClientRect(),tr=ticket?.getBoundingClientRect();
  const occluded=Object.entries({cta:selectors.cta,position:selectors.position,chart:selectors.chart,thumb:'.ds35-scrub [role="slider"]'}).flatMap(([name,selector])=>{
   const el=document.querySelector<HTMLElement>(selector);if(!el)return [];
   const r=el.getBoundingClientRect(),y=name==='position'?r.bottom-24:(r.top+r.bottom)/2,x=(r.left+r.right)/2,hit=document.elementFromPoint(x,y);
   return [{name,visible:x>=0&&x<innerWidth&&y>=0&&y<innerHeight,clear:!!hit&&(el===hit||el.contains(hit))}];
  });
  const illegalPosition=[...document.querySelectorAll<HTMLElement>('body *')].flatMap(el=>{
   const css=getComputedStyle(el),r=el.getBoundingClientRect();if(!['sticky','fixed'].includes(css.position)||!r.width||!r.height||css.visibility==='hidden'||css.display==='none')return [];
   // The complete screen-reader chart table is deliberately clipped to a 1px box below the viewport.
   if(el.matches('.market-chart .market-chart-table.ui-visually-hidden')&&css.position==='fixed'&&css.clipPath==='inset(50%)'&&css.overflow==='hidden'&&r.width<=1.5&&r.height<=1.5&&r.top>=innerHeight)return [];
   if(el.matches('.shell-header,.market-area-ticket .ds33-ticket > .ticket-action,ol.ui-toast-viewport,[role="dialog"],[data-radix-popper-content-wrapper]')||el.matches('[data-state="open"][data-aria-hidden]'))return [];
   return [{tag:el.tagName,className:el.className,position:css.position}];
  });
  const preceding=ticket?Array.from(ticket.children).filter(el=>el!==ticket.querySelector('.ticket-action')&&!!(el.compareDocumentPosition(ticket.querySelector('.ticket-action')!)&Node.DOCUMENT_POSITION_FOLLOWING)).map(el=>el.getBoundingClientRect().bottom):[];
  return {rects,occluded,illegalPosition,scrollY,width:innerWidth,height:innerHeight,overflow:document.documentElement.scrollWidth-innerWidth,ticketPosition:ticket?getComputedStyle(ticket).position:null,ticketScroll:ticket?.scrollTop??0,ctaInside:!!cr&&!!tr&&cr.top>=tr.top&&cr.bottom<=tr.bottom+1,precedingAboveCta:!!cr&&preceding.every(bottom=>bottom<=cr.top+1),text:document.body.innerText};
 });
 await info.attach(`${state}-geometry`,{body:JSON.stringify(report,null,2),contentType:'application/json'});
 expect(report.scrollY,state).toBe(0);expect(report.overflow,state).toBeLessThanOrEqual(1);
 expect(report.text,state).toContain('MODEL · TEST USDC');await expect(page.locator('.ds35-model-chip')).toBeVisible();await expect(page.locator('.ds35-model-chip')).toHaveText('MODEL · scripted replay');expect(report.text,state).not.toMatch(/\bLIVE\b/i);
 expect(report.illegalPosition,state).toEqual([]);
 const required=['scoreboard','scrubber','question','chart','cta',...(state==='opening'?[]:['markets','outcomes']),...(/-(bought|VAR|settled)$/.test(state)?['position']:[])];
 for(const name of required)expect(report.rects[name as keyof typeof report.rects],`${state}: required ${name}`).not.toBeNull();
 if(report.rects.cta){expect(report.ticketPosition,state).toBe('static');expect(report.ticketScroll,state).toBe(0);expect(report.ctaInside,state).toBe(true);expect(report.precedingAboveCta,state).toBe(true);}
 for(const name of ['scoreboard','scrubber']){const rect=report.rects[name as keyof typeof report.rects];expect(rect,`${state}: ${name}`).not.toBeNull();expect(rect!.top,`${state}: ${name} top`).toBeGreaterThanOrEqual(0);expect(rect!.bottom,`${state}: ${name} bottom`).toBeLessThanOrEqual(report.height-8);}
 for(const name of ['cta',...(/-(bought|VAR|settled)$/.test(state)?['position']:[])]){
  const target=page.locator(name==='cta'?'.trade-buy-action':'.your-position[data-model]');await target.scrollIntoViewIfNeeded();const hit=await target.evaluate(el=>{const r=el.getBoundingClientRect(),x=(r.left+r.right)/2,y=(r.top+Math.min(r.bottom,r.top+innerHeight))/2,at=document.elementFromPoint(x,y);return {left:r.left,right:r.right,top:r.top,bottom:r.bottom,width:innerWidth,height:innerHeight,clear:!!at&&(el===at||el.contains(at))};});expect(hit.left).toBeGreaterThanOrEqual(0);expect(hit.right).toBeLessThanOrEqual(hit.width+1);expect(hit.top).toBeGreaterThanOrEqual(0);expect(hit.bottom).toBeLessThanOrEqual(hit.height+1);expect(hit.clear,`${state}: ${name} occlusion`).toBe(true);
 }
}
for(const viewport of viewports)test(`R11 MODEL screen keeps current markets and reachable controls at ${viewport.width}x${viewport.height}`,async({page},info)=>{
 test.setTimeout(180000);await page.setViewportSize(viewport);await open(page);
 await seek(page,0,'pre');await measure(page,info,'opening');
 const markets=await page.evaluate(()=>window.fp039.markets());expect(markets).toHaveLength(6);
 for(const market of markets.filter(market=>['eq-arg-h1','ng-h1','eq-eng-h2','ng-h2'].includes(market.key))){
  const half=market.key.endsWith('h1')?1:2,birth=half===1?12:68,at=half===1?30:70,end=half===1?45:90;
  await seek(page,birth,'post');expect(await page.evaluate(id=>window.fp039.control.selectMarket(id),market.marketId)).toBe(true);
  await measure(page,info,`${market.key}-birth`);
  await seek(page,at);await measure(page,info,`${market.key}-open`);
  await page.getByRole('textbox',{name:/Amount TEST USDC/}).fill('25');
  await expect(page.locator('.trade-buy-action')).toBeEnabled();await measure(page,info,`${market.key}-amount`);
  await buy(page);await measure(page,info,`${market.key}-bought`);
  await seek(page,88,'post');expect(await page.evaluate(id=>window.fp039.control.selectMarket(id),market.marketId)).toBe(true);await measure(page,info,`${market.key}-VAR`);
  await seek(page,end,'post');expect(await page.evaluate(id=>window.fp039.control.selectMarket(id),market.marketId)).toBe(true);await measure(page,info,`${market.key}-settled`);
  await page.evaluate(()=>window.fp039.control.resetEntries());
  await expect(page.locator('.your-position[data-model]')).toHaveCount(0);await measure(page,info,`${market.key}-reset`);
 }
 await seek(page,90,'post');await expect(page.locator('.ds35-mm-row')).toHaveCount(markets.length);
});
