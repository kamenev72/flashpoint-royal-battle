import {test,expect,type Page,type TestInfo} from '@playwright/test';
const sizes=[{width:320,height:800},{width:390,height:640},{width:768,height:400},{width:1440,height:800},{width:1440,height:400}];
for(const viewport of sizes){
 test(`market fits ${viewport.width}×${viewport.height} without obscured actions`,async({page},testInfo)=>{
  await page.setViewportSize(viewport);await page.goto('/e2e/fixtures/fp029-market.html');await page.evaluate(()=>document.fonts.ready);if((viewport.width===320&&viewport.height===800)||(viewport.width===390&&viewport.height===640)||(viewport.width===1440&&viewport.height===800))await captureModel(page,testInfo,`market-initial-${viewport.width}x${viewport.height}`);
  await expect(page.getByRole('heading',{level:1})).toHaveCount(1);
  const geometry=await page.evaluate(()=>{
   const teams=[...document.querySelectorAll('.ds35-scoreboard-teams .ds35-team')].map(element=>{const r=element.getBoundingClientRect();return {left:r.left,width:r.width,right:r.right};});
   const score=document.querySelector('.ds35-live-score')!.getBoundingClientRect();
   const ticket=document.querySelector('.trade-panel')!.getBoundingClientRect();
   const rules=document.getElementById('fixture-rules')!.getBoundingClientRect();
   return {overflow:document.documentElement.scrollWidth>innerWidth+1,teams,score:{left:score.left,right:score.right},ticketBottom:ticket.bottom,rulesTop:rules.top};
  });
  expect(geometry.overflow).toBe(false);expect(Math.abs(geometry.teams[0]!.width-geometry.teams[1]!.width)).toBeLessThanOrEqual(1);
  expect(geometry.teams[0]!.right).toBeLessThanOrEqual(geometry.score.left+1);expect(geometry.teams[1]!.left).toBeGreaterThanOrEqual(geometry.score.right-1);
  expect(geometry.rulesTop).toBeGreaterThanOrEqual(geometry.ticketBottom-1);
  // DS3.3 grid: ticket beside the question at ≥1024, directly after it in one column below.
  const columns=await page.evaluate(()=>{const q=document.querySelector('.market-question')!.getBoundingClientRect(),t=document.querySelector('.trade-panel')!.getBoundingClientRect();return {qRight:q.right,qBottom:q.bottom,tLeft:t.left,tTop:t.top};});
  if(viewport.width>=1024)expect(columns.tLeft).toBeGreaterThanOrEqual(columns.qRight);else expect(columns.tTop).toBeGreaterThanOrEqual(columns.qBottom-1);
  const buy=page.getByRole('region',{name:'Purchase',exact:true}).getByRole('button',{name:'Buy Yes',exact:true});
  await buy.scrollIntoViewIfNeeded();await expect(buy).toBeDisabled();if(viewport.width===1440&&viewport.height===800)await captureModel(page,testInfo,'market-disabled-buy-1440x800');
  expect(await buy.evaluate(element=>{const r=element.getBoundingClientRect();return r.height>=48&&r.left>=0&&r.right<=innerWidth+1;})).toBe(true);
 });
}
test('text at 200% and a short viewport keep ticket in ordinary flow',async({page},testInfo)=>{
 await page.setViewportSize({width:390,height:400});await page.goto('/e2e/fixtures/fp029-market.html');await page.evaluate(()=>document.fonts.ready);
 await page.addStyleTag({content:'html{font-size:200% !important}'});await captureModel(page,testInfo,'market-text200-initial-390x400');
 const amount=page.getByRole('textbox',{name:/Amount/});await amount.focus();await captureModel(page,testInfo,'market-text200-focused-390x400');
 const ticket=page.locator('.trade-panel');expect(await ticket.evaluate(element=>getComputedStyle(element).position)).not.toBe('sticky');
 expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
});
test('outcome controls have distinct semantics, visible focus and hover feedback',async({page},testInfo)=>{
 await page.goto('/e2e/fixtures/fp029-market.html');await page.evaluate(()=>document.fonts.ready);
 const yes=page.getByRole('radio',{name:'Yes',exact:true}),no=page.getByRole('radio',{name:'No',exact:true});
 const color=(element:HTMLElement)=>getComputedStyle(element).borderColor;
 expect(await yes.evaluate(color)).not.toBe(await no.evaluate(color));
 const before=await no.evaluate(element=>getComputedStyle(element).backgroundColor);await no.hover();await expect.poll(()=>no.evaluate(element=>getComputedStyle(element).backgroundColor)).not.toBe(before);await captureModel(page,testInfo,'outcome-hover');
 await yes.focus();expect(await yes.evaluate(element=>getComputedStyle(element).outlineStyle)).not.toBe('none');await captureModel(page,testInfo,'outcome-focus');await no.hover();await page.mouse.down();try{expect(await no.evaluate(element=>element.matches(':active'))).toBe(true);await captureModel(page,testInfo,'outcome-pressed');}finally{await page.mouse.up();}expect(await page.evaluate(()=>[window.fp029Visual.quotes,window.fp029Visual.signatures])).toEqual([0,0]);
});

test('mobile public rows keep numeric values with their own column labels',async({page})=>{
 await page.setViewportSize({width:320,height:800});await page.goto('/e2e/fixtures/fp029-market.html');
 await page.getByRole('tab',{name:'Top Holders',exact:true}).click();
 const table=page.getByRole('table',{name:'Top holders · Yes',exact:true});
 const metrics=await table.evaluate(element=>{const wrapper=element.parentElement!;const cells=[...element.querySelectorAll('tbody tr:first-child td')].map(cell=>({width:cell.getBoundingClientRect().width,label:cell.getAttribute('data-label'),copy:getComputedStyle(cell,'::before').content,text:cell.textContent,first:[...cell.childNodes].find(node=>node.nodeType===Node.TEXT_NODE&&node.textContent!.trim()!=='')?.textContent?.trim()??(cell.firstElementChild?.firstChild?.textContent??'').trim()}));return {table:element.getBoundingClientRect().width,wrapper:wrapper.clientWidth,cells,overflow:document.documentElement.scrollWidth>innerWidth+1};});
 expect(metrics.overflow).toBe(false);expect(metrics.table).toBeLessThanOrEqual(metrics.wrapper+1);
 // DS3.3-DELTA #8 (tabs migration): two-line mobile rows without per-cell ::before labels; MODEL basis 27.10 USDC / 20 shares at 1.842.
 expect(metrics.cells.map(cell=>cell.label)).toEqual(['#','Trader','Outcome','Tokens','Value est.','Change']);
 const cell=(label:string)=>metrics.cells.find(item=>item.label===label)!;
 expect(cell('Tokens').text).toBe('20,000');expect(cell('Value est.').first).toBe('36.84');expect(cell('Value est.').text).toContain('curve price 1.842 USDC / 1K tokens');
 expect(cell('Change').first).toBe('+35.9%');expect(cell('Change').text).toContain('exact 9740000/27100000');
});

test('DS3 price chart uses token colors, solid binary lines and instant reduced motion',async({page})=>{
 await page.emulateMedia({reducedMotion:'reduce'});await page.goto('/e2e/fixtures/fp029-market.html');
 const chart=page.getByRole('img',{name:'Verified curve price history'});
 const styles=await chart.evaluate(element=>({
  lines:[...element.querySelectorAll('[data-testid=price-line]')].map(line=>({width:getComputedStyle(line).strokeWidth,dash:line.getAttribute('stroke-dasharray'),color:getComputedStyle(line).stroke})),
  animations:[...element.querySelectorAll('.market-chart-series')].map(series=>getComputedStyle(series).animationName),
  font:getComputedStyle(element.querySelector('.market-chart-axis')!).fontFamily,
 }));
 expect(styles.lines).toHaveLength(2);expect(styles.lines.every(line=>line.width==='2.5px'&&line.dash==='')).toBe(true);
 expect(styles.lines.map(line=>line.color)).toEqual(['rgb(34, 229, 132)','rgb(255, 122, 138)']);
 expect(styles.font).toContain('JetBrains Mono');expect(styles.animations).toEqual(['none','none']);
 const yourEntry=page.getByRole('button',{name:/^Your entry · Yes/}).first();
 await expect(yourEntry.locator('.market-chart-you-label')).toHaveText('You');
 const description=await yourEntry.getAttribute('aria-describedby');expect(description).toBeTruthy();
 await expect(page.locator(`[id="${description}"]`)).toContainText(/UTC · Yes · paid \$12\.10 · 10,000 tokens/);
 const tip=yourEntry.locator('.market-chart-you-tip');await expect(tip).toBeHidden();await yourEntry.focus();await expect(tip).toBeVisible();
});

test('DS3 results podium fits mobile and VOID has no victory decoration',async({page})=>{
 await page.setViewportSize({width:320,height:800});await page.goto('/e2e/fixtures/fp029-market.html?result=resolved');
 const podium=page.getByRole('list',{name:'Highest multiples podium'});await expect(podium).toBeVisible();
 await expect(podium.getByRole('listitem')).toHaveCount(3);await expect(podium).toContainText('3.2× (32000000/10000000)');
 await expect(podium).toContainText('+22 USDC');await expect(page.getByText('At least $10 total entry')).toBeVisible();
 expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
 await page.goto('/e2e/fixtures/fp029-market.html?result=void');
 await expect(page.getByRole('heading',{name:'Cancelled · full refund'})).toBeVisible();
 await expect(page.getByRole('list',{name:'Highest multiples podium'})).toHaveCount(0);await expect(page.locator('.result-stars')).toHaveCount(0);
});

test('mobile wallet two-line rows keep the entry basis and financial numbers visible without overflow',async({page})=>{
 const errors:string[]=[];page.on('console',message=>{if(message.type()==='error')errors.push(message.text());});page.on('pageerror',error=>errors.push(error.message));
 await page.setViewportSize({width:320,height:800});await page.goto('/e2e/fixtures/fp029-market.html');await page.locator('a[href^="/profiles/"]').last().click();
 const table=page.getByRole('table',{name:'Public positions · lifetime basis',exact:true});
 const header=table.getByRole('columnheader',{name:'Indicative value',exact:true});
 expect(await header.evaluate(element=>element.getBoundingClientRect().width)).toBeGreaterThan(50);
 const metrics=await table.evaluate(element=>({width:element.getBoundingClientRect().width,wrapper:element.parentElement!.clientWidth,scroll:element.parentElement!.scrollWidth,pageOverflow:document.documentElement.scrollWidth>innerWidth+1}));
 // DS3.3-DELTA #8 (profile migration): two-line mobile rows replace the ≥600px sideways-scrolling table; nothing may overflow.
 expect(metrics.width).toBeLessThanOrEqual(metrics.wrapper+1);expect(metrics.pageOverflow).toBe(false);
 // Two fully visible outcome summaries must not make one mobile row a full screen tall.
 expect(await table.locator('tbody tr').first().evaluate(row=>row.getBoundingClientRect().height)).toBeLessThan(400);
 await expect(table.getByRole('link',{name:'Outcome 0',exact:true})).toHaveCount(1);
 await expect(table.getByRole('link',{name:'Outcome 1',exact:true})).toHaveCount(1);
 // Entry basis stays visible on mobile: Avg entry (USDC / 1K tokens) per outcome with the entry gross in its title.
 const entries=table.locator('td.wallet-entry');await expect(entries).toHaveCount(2);
 await expect(entries.nth(0)).toBeVisible();await expect(entries.nth(0)).toHaveText('1.355');await expect(entries.nth(0)).toHaveAttribute('title','Entry $13.55 incl. fee · USDC per 1K tokens');
 await expect(entries.nth(1)).toBeVisible();await expect(entries.nth(1)).toHaveText('1.050');await expect(entries.nth(1)).toHaveAttribute('title','Entry $10.50 incl. fee · USDC per 1K tokens');
 expect(errors).toEqual([]);
});


for(const width of [390,1440])for(const blockedFonts of [false,true]){
 test('wallet periods retain 44px targets at '+width+' fonts '+(blockedFonts?'blocked':'ready'),async({page})=>{
  if(blockedFonts)await page.route('**/fonts/*.woff2',route=>route.abort());
  await page.setViewportSize({width,height:900});await page.goto('/e2e/fixtures/fp029-profile.html');await page.evaluate(()=>document.fonts.ready);
  const targets=await page.locator('.wallet-period').evaluateAll(elements=>elements.filter(e=>e.getClientRects().length>0).map(e=>{const r=e.getBoundingClientRect();return {label:e.textContent,width:r.width,height:r.height};}));
  expect(targets.length).toBeGreaterThanOrEqual(3);
  for(const target of targets){expect(target.width,JSON.stringify(target)).toBeGreaterThanOrEqual(44);expect(target.height,JSON.stringify(target)).toBeGreaterThanOrEqual(44);}
 });
}
test('numeric position, quote, table and wallet cells retain computed tabular typography',async({page})=>{
 await page.goto('/e2e/fixtures/fp029-market.html');await page.evaluate(()=>document.fonts.ready);
 for(const selector of ['.your-position-grid>div>dd','.dt td.num','.ticket-quote dd']){
  const cells=page.locator(selector);expect(await cells.count(),selector).toBeGreaterThan(0);
  for(const style of await cells.evaluateAll(elements=>elements.map(e=>{const c=getComputedStyle(e);return {text:e.textContent,numeric:c.fontVariantNumeric,family:c.fontFamily};}))){
   expect(style.numeric,selector+' '+style.text).toContain('tabular-nums');expect(style.family).toMatch(/Barlow|JetBrains Mono/);
  }
 }
 await page.goto('/e2e/fixtures/fp029-profile.html');await page.evaluate(()=>document.fonts.ready);
 const cells=page.locator('.wallet-number');expect(await cells.count()).toBeGreaterThan(0);
 for(const style of await cells.evaluateAll(elements=>elements.map(e=>({numeric:getComputedStyle(e).fontVariantNumeric,family:getComputedStyle(e).fontFamily})))){expect(style.numeric).toContain('tabular-nums');expect(style.family).toMatch(/Barlow|JetBrains Mono/);}
});

/** MODEL viewport evidence; automation does not prove physical keyboard or operator acceptance. */
async function captureModel(page:Page,testInfo:TestInfo,name:string){
 await page.evaluate(()=>document.fonts.ready);
 const path=testInfo.outputPath(name+'.png');
 await page.screenshot({path,fullPage:false,animations:'disabled'});
 await testInfo.attach(name,{path,contentType:'image/png'});
}
