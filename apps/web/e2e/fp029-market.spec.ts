import {test,expect,type Page} from '@playwright/test';
test('price axis, exact entries and public market tabs remain readable',async({page})=>{
 await page.goto('/e2e/fixtures/fp029-market.html');
 await expect(page.getByRole('img',{name:'Verified curve price history'})).toBeVisible();
 await expect(page.getByRole('tab',{name:'Positions',exact:true})).toHaveAttribute('aria-selected','true');
 await expect(page.locator('svg text').filter({hasText:'1.25'})).toBeVisible();
 const entry=page.getByRole('button',{name:/Your entry/}).first();await entry.focus();await expect(page.getByRole('status').filter({hasText:'Exact basis'})).toBeVisible();
 // FP-060 step 4: Positions is the first tab on real data; Top Holders keeps its per-outcome table.
 await expect(page.getByRole('tabpanel')).toContainText('Indicative');
 await page.getByRole('tab',{name:'Top Holders',exact:true}).click();await expect(page.getByRole('tabpanel').getByRole('table',{name:/^Top holders · /})).toBeVisible();
 await page.getByRole('tab',{name:'Activity',exact:true}).click();await expect(page.getByRole('tabpanel')).toContainText('Bought');
 await page.getByRole('tab',{name:'Comments',exact:true}).click();expect(await page.getByRole('textbox',{name:/comment/i}).count()).toBe(0);
});

test('DS3 tools update the graph immediately and keep the selected source amounts exact',async({page})=>{
 await page.goto('/e2e/fixtures/fp029-market.html');
 await page.getByRole('button',{name:'Chart settings',exact:true}).click();
 await page.getByRole('checkbox',{name:'My avg entry',exact:true}).check();await page.getByRole('checkbox',{name:'Table view',exact:true}).check();
 await page.keyboard.press('Escape');
 const chart=page.getByRole('img',{name:'Verified curve price history'});await expect(chart).toHaveAttribute('data-draw','instant');
 await expect(chart).toContainText('Avg 1.355');
 await expect(page.getByRole('table',{name:/Verified curve price data/})).toContainText('$15 / 10,000 tokens');
 expect(await page.evaluate(()=>[window.fp029Visual.quotes,window.fp029Visual.signatures])).toEqual([0,0]);
});

test('comment composer exists only as a labelled inert MODEL prototype',async({page})=>{
 await page.goto('/e2e/fixtures/fp029-market.html?comments=prototype');
 const prototype=page.getByRole('region',{name:'MODEL comment composer'});await expect(prototype).toContainText('Prototype composer. Comments cannot be posted.');
 await prototype.getByRole('textbox',{name:'Prototype comment draft'}).fill('Local design draft');
 await expect(prototype.getByRole('button',{name:'Post unavailable'})).toBeDisabled();
 expect(await page.evaluate(()=>[window.fp029Visual.quotes,window.fp029Visual.signatures])).toEqual([0,0]);
});
test('settings and local save do not unlock an UNKNOWN purchase',async({page})=>{
 await page.goto('/e2e/fixtures/fp029-market.html?lock=unknown');
 const purchase=page.getByRole('region',{name:'Purchase',exact:true});
 await page.getByRole('button',{name:'Chart settings',exact:true}).click();await page.getByRole('checkbox',{name:'Grid',exact:true}).uncheck();await page.keyboard.press('Escape');
 await expect(page.getByRole('button',{name:'Chart settings',exact:true})).toBeFocused();
 await page.getByRole('button',{name:'Save market on this device',exact:true}).click();await expect(page.getByRole('button',{name:'Remove saved market from this device',exact:true})).toHaveAttribute('aria-pressed','true');
 await expect(purchase.getByRole('button',{name:'Buy Yes',exact:true})).toHaveCount(0);
 await expect(purchase.getByRole('button',{name:'Check status',exact:true})).toBeDisabled();
 expect(await page.evaluate(()=>[window.fp029Visual.quotes,window.fp029Visual.signatures])).toEqual([0,0]);
});

test('MODEL wallet without metadata exposes positions and returns to exact market outcome',async({page})=>{
 const errors:string[]=[];page.on('pageerror',error=>errors.push(error.message));
 await page.goto('/e2e/fixtures/fp029-market.html');
 const profile=page.locator('a[href^="/profiles/"]').last();const target=await profile.getAttribute('href');await profile.click();
 await expect(page.getByRole('region',{name:'Public wallet profile',exact:true})).toBeVisible();
 await expect(page.getByText('No profile metadata yet. Public on-chain positions remain visible.')).toBeVisible();
 await expect(page.getByRole('link',{name:'Canonical wallet profile',exact:true})).toHaveAttribute('href',target!);
 expect(new URL(page.url()).searchParams.get('wallet')).toBe(target!.slice('/profiles/'.length));
 await expect(page.getByRole('table',{name:'Public positions · lifetime basis',exact:true})).toBeVisible();
 await page.getByRole('link',{name:'Outcome 1',exact:true}).click();
 await expect(page.getByRole('img',{name:'Verified curve price history'})).toBeVisible();
 expect(new URL(page.url()).searchParams.get('wallet')).toBeNull();
 expect(new URL(page.url()).searchParams.get('o')).toBe('1');
 expect(await page.evaluate(()=>[window.fp029Visual.quotes,window.fp029Visual.signatures])).toEqual([0,0]);
 expect(errors).toEqual([]);
});

test('multi variant keeps three canonical outcomes, one h1 and no money action',async({page})=>{
 await page.goto('/e2e/fixtures/fp029-market.html?market=multi');
 await expect(page.getByRole('heading',{level:1})).toHaveCount(1);
 const purchase=page.getByRole('region',{name:'Purchase',exact:true});
 for(const name of ['Team 1','Team 2','No goal'])await expect(purchase.getByRole('radio',{name,exact:true})).toBeVisible();
 await expect(page.getByRole('region',{name:'In this match',exact:true})).toBeVisible();const rules=page.getByRole('region',{name:'Rules and demo controls',exact:true});await expect(rules).toBeVisible();await expect(rules.getByRole('heading',{level:2,name:'Rules',exact:true})).toBeVisible();
 expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
 expect(await page.evaluate(()=>[window.fp029Visual.quotes,window.fp029Visual.signatures])).toEqual([0,0]);
});

// MODEL layout only: one automatic local illustrative quote; no Buy, wallet, signing or transport quote.
for(const viewport of [{width:1280,height:720},{width:1440,height:900}]){
 test(`MODEL quote is readable on the first screen at ${viewport.width}x${viewport.height}`,async({page},testInfo)=>{
  await page.setViewportSize(viewport);await page.goto('/e2e/fixtures/fp029-market.html?ticket=quote');
  await expect(page.getByRole('region',{name:'Purchase summary',exact:true})).toBeVisible();
  await page.evaluate(()=>document.fonts.ready);
  expect(await page.evaluate(()=>scrollY)).toBe(0);
  await expect(page.locator('.ticket-quote')).toContainText('13,010');
  await expect(page.locator('.ticket-quote')).toContainText('1.883');
  await expect(page.locator('.trade-summary')).toContainText('You pay');
  await expect(page.locator('.trade-summary')).toContainText('$25');
  const geometry=await firstScreenTicket(page);
  await testInfo.attach('first-screen-geometry',{body:JSON.stringify(geometry,null,2),contentType:'application/json'});
  for(const item of geometry){
   expect(item.inside,JSON.stringify(item)).toBe(true);
   expect(item.text.length,JSON.stringify(item)).toBeGreaterThan(0);
   for(const text of item.text){expect(text.inside,JSON.stringify(text)).toBe(true);expect(text.hit,JSON.stringify(text)).toBe(true);}
  }
  expect(await page.evaluate(()=>[window.fp029Visual.quotes,window.fp029Visual.signatures])).toEqual([1,0]);
  const path=testInfo.outputPath(`model-quote-first-screen-${viewport.width}x${viewport.height}.png`);
  await page.screenshot({path,fullPage:false,animations:'disabled'});await testInfo.attach('MODEL quote first screen',{path,contentType:'image/png'});
 });
}

for(const pool of ['three-way','zero','missing'] as const){
 test(`MODEL pool ${pool} is an amount or unavailable, never an implied probability`,async({page})=>{
  await page.goto('/e2e/fixtures/fp029-market.html?market=multi'+(pool==='three-way'?'':'&pool='+pool));
  await expect(page.getByText('MODEL · Illustrative prices and positions. Purchases are unavailable.',{exact:true})).toBeVisible();
  await expect(page.locator('.ticket-outcome-name')).toHaveText(['Team 1','Team 2','No goal']);
  const facts=page.locator('.market-question-facts');
  if(pool==='three-way'){
   await expect(facts.getByText('Pool 18,420.55 USDC',{exact:true})).toBeVisible();
   await expect(facts.getByText('214 buys',{exact:true})).toBeVisible();
   await expect(facts.getByText('No buys yet',{exact:true})).toHaveCount(0);
  }else if(pool==='zero'){
   await expect(facts.getByText('No buys yet',{exact:true})).toBeVisible();
   await expect(facts).not.toContainText('Pool');await expect(facts).not.toContainText('214 buys');
  }else{
   // The production owner omits unknown economics; absence cannot become a zero-pool claim.
   await expect(facts).not.toContainText(/Pool|buys|No buys yet/);
  }
  await expect(facts).not.toContainText('%');await expect(facts.getByRole('progressbar')).toHaveCount(0);
  expect(await page.evaluate(()=>[window.fp029Visual.quotes,window.fp029Visual.signatures])).toEqual([0,0]);
 });
}

/** Hit-test every visible text fragment as well as each box: sticky CTA and overflow can hide text. */
async function firstScreenTicket(page:Page){
 return page.evaluate(()=>['.ticket-quote','.trade-summary','.trade-buy-action'].map(selector=>{
  const element=document.querySelector<HTMLElement>(selector)!;
  const box=(rect:DOMRect)=>({left:rect.left,top:rect.top,right:rect.right,bottom:rect.bottom});
  const inside=(rect:DOMRect)=>rect.width>0&&rect.height>0&&rect.left>=0&&rect.top>=0&&rect.right<=innerWidth+1&&rect.bottom<=innerHeight+1;
  const text:{value:string;inside:boolean;hit:boolean;rect:ReturnType<typeof box>}[]=[];
  const walker=document.createTreeWalker(element,NodeFilter.SHOW_TEXT);
  while(walker.nextNode()){
   const node=walker.currentNode,parent=node.parentElement!;
   if(!node.textContent?.trim()||parent.closest('.ui-visually-hidden')||getComputedStyle(parent).visibility==='hidden')continue;
   const range=document.createRange();range.selectNodeContents(node);
   for(const rect of range.getClientRects()){
    const hit=document.elementFromPoint(rect.left+rect.width/2,rect.top+rect.height/2);
    text.push({value:node.textContent.trim(),inside:inside(rect),hit:hit!==null&&parent.contains(hit),rect:box(rect)});
   }
  }
  return {selector,inside:inside(element.getBoundingClientRect()),rect:box(element.getBoundingClientRect()),text};
 }));
}
