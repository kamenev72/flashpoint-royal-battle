import {expect,test,type Locator,type Page} from '@playwright/test';

const url='/e2e/fixtures/ds35-catalog.html';
const sections=[
 'Match scrubber · illustrative MODEL',
 'Market navigation · MODEL',
 'Compact scoreboard · MODEL',
 'Replay price chart · MODEL',
 'Ticket and position · MODEL',
] as const;
const region=(page:Page,name:typeof sections[number])=>page.getByRole('region',{name,exact:true});
const slider=(page:Page)=>region(page,sections[0]).getByRole('slider',{name:'Match minute',exact:true});
async function clickMinute(page:Page,minute:number){
 const rail=region(page,sections[0]).locator('.ds35-scrub-rail');
 await rail.scrollIntoViewIfNeeded();
 const box=await rail.boundingBox();expect(box).not.toBeNull();
 await page.mouse.click(box!.x+box!.width*minute/90,box!.y+box!.height/2);
 await expect(slider(page)).toHaveAttribute('aria-valuenow',String(minute));
}
async function targetFloor(buttons:Locator){
 const count=await buttons.count();expect(count).toBeGreaterThan(0);
 for(let i=0;i<count;i++){
  const box=await buttons.nth(i).boundingBox();expect(box).not.toBeNull();
  expect(box!.width).toBeGreaterThanOrEqual(44);expect(box!.height).toBeGreaterThanOrEqual(44);
 }
}
async function noOverflow(page:Page){
 expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
}

for(const width of [320,390,1440]){
 test(`DS3.5 real component sections remain accessible without overflow at ${width}`,async({page},testInfo)=>{
  const external:string[]=[];
  page.on('request',request=>{if(!/^https?:\/\/(?:127\.0\.0\.1|localhost)(?::\d+)?\//.test(request.url())&&!request.url().startsWith('data:'))external.push(request.url());});
  await page.setViewportSize({width,height:800});await page.goto(url);await page.evaluate(()=>document.fonts.ready);
  await expect(page.getByRole('heading',{level:1})).toHaveText('DS3.5 MODEL · illustrative catalog');
  for(const name of sections){
   const section=region(page,name);await expect(section).toHaveCount(1);
   await expect(section.getByRole('heading',{level:2,name,exact:true})).toHaveCount(1);
  }
  await expect(slider(page)).toHaveCount(1);
  await expect(region(page,sections[1]).getByRole('button',{name:'Follow new markets',exact:true})).toHaveAttribute('aria-pressed','true');
  await expect(region(page,sections[2]).getByLabel('Current score',{exact:true})).toHaveCount(1);
  await expect(region(page,sections[3]).getByRole('img',{name:'MODEL curve price history',exact:true})).toHaveCount(1);
  await expect(region(page,sections[4]).locator('.trade-panel[data-model-time]')).toHaveCount(1);
  expect(external).toEqual([]);await noOverflow(page);
  await page.screenshot({path:testInfo.outputPath(`ds35-${width}.png`),fullPage:true});
 });

 test(`DS3.5 scrubber exposes APG keys, click alternative and 44px targets at ${width}`,async({page})=>{
  await page.setViewportSize({width,height:800});await page.goto(url);
  const thumb=slider(page);await thumb.focus();await expect(thumb).toBeFocused();
  await thumb.press('Home');await expect(thumb).toHaveAttribute('aria-valuenow','0');
  await thumb.press('End');await expect(thumb).toHaveAttribute('aria-valuenow','90');
  await thumb.press('PageDown');await expect(thumb).toHaveAttribute('aria-valuenow','75');
  await clickMinute(page,60);
  await targetFloor(region(page,sections[0]).getByRole('group',{name:'Replay controls',exact:true}).getByRole('button'));
  await targetFloor(region(page,sections[1]).getByRole('button',{name:'Follow new markets',exact:true}));
  expect(await thumb.getAttribute('aria-valuetext')).toMatch(/60/);
  await noOverflow(page);
 });

 test(`DS3.5 component states retain geometry with 200% text at ${width}`,async({page},testInfo)=>{
  await page.setViewportSize({width,height:800});await page.goto(url);
  await page.addStyleTag({content:'html{font-size:200% !important}'});
  await noOverflow(page);await targetFloor(region(page,sections[0]).getByRole('group',{name:'Replay controls',exact:true}).getByRole('button'));
  const amount=region(page,sections[4]).getByRole('textbox',{name:'Amount TEST USDC',exact:true});
  await amount.scrollIntoViewIfNeeded();await amount.focus();await expect(amount).toBeFocused();
  expect(await amount.evaluate(element=>{const box=element.getBoundingClientRect();return box.left>=0&&box.right<=innerWidth+1&&box.width>0;})).toBe(true);
  await page.screenshot({path:testInfo.outputPath(`ds35-${width}-text200.png`),fullPage:true});
 });
}

test('DS3.5 one canonical control drives Follow and one new-market cue across both births',async({page})=>{
 await page.goto(url);const nav=region(page,sections[1]),follow=nav.getByRole('button',{name:'Follow new markets',exact:true});
 await clickMinute(page,28);
 const cue=nav.getByRole('button',{name:/^New market: .*\. Jump in$/});
 await expect(cue).toHaveCount(1);await expect(nav.getByRole('status')).toHaveCount(1);
 await cue.click();await expect(nav.locator('button[aria-current=true]')).toHaveCount(1);
 await expect(nav.locator('button[aria-current=true]')).toContainText('Who scores next?');
 // Visiting the cued market consumes that birth's NEW hint; the next birth may cue again.
 await expect(cue).toHaveCount(0);
 await follow.click();await expect(follow).toHaveAttribute('aria-pressed','false');
 await follow.click();await expect(follow).toHaveAttribute('aria-pressed','true');
 await clickMinute(page,68);await expect(cue).toHaveCount(1);
 await expect(nav.locator('button[aria-current=true]')).toHaveCount(1);
 await expect(nav).not.toContainText(/six markets|38′.*New market|89′.*New market/i);
});

test('DS3.5 replay chart uses minute cutoff, neutral future entries and stable plot identity',async({page})=>{
 await page.goto(url);const chart=region(page,sections[3]),plot=chart.locator('.market-chart-plot');
 await expect(chart.locator('[data-x-basis=match-minute]')).toHaveCount(1);
 await expect(chart.locator('.market-chart-playhead')).toHaveCount(1);
 await expect(chart.locator('.is-playhead')).toHaveText('30′');
 await expect(chart.locator('[data-testid=entry-ghost]')).toHaveCount(1);
 await expect(chart.locator('[data-testid=entry-ghost]')).toHaveText('You');
 const before=await plot.elementHandle();
 await clickMinute(page,35);
 await expect(chart.locator('.is-playhead')).toHaveText('35′');
 await expect(chart.locator('[data-testid=entry-ghost]')).toHaveCount(0);
 expect(await plot.evaluate((element,prior)=>element===prior,before!)).toBe(true);
 await expect(chart.locator('svg[data-point-count]')).toHaveAttribute('data-draw','instant');
});

test('DS3.5 MODEL ticket and position states show honest values and visible buys',async({page})=>{
 await page.setViewportSize({width:1440,height:900});await page.emulateMedia({reducedMotion:'reduce'});await page.goto(url);
 const examples=region(page,sections[4]),ticket=examples.locator('.trade-panel[data-model-time]');
 await expect(ticket).toContainText('TEST USDC');await expect(ticket.locator('.ticket-outcome-multiple').first()).toContainText('NOW ×');
 await expect(ticket.locator('.trade-buy-action')).toBeDisabled();
 await expect(examples.getByText(/Not filled yet/)).toHaveCount(1);
 await expect(examples.locator('.your-position-result[data-phase=final]')).toHaveCount(3);
 await expect(examples.locator('.your-position-result[data-result=won]')).toContainText('Payout');
 await expect(examples.locator('.your-position-result[data-result=lost]')).toContainText('Payout');
 await expect(examples.locator('.your-position-result[data-result=void]')).toContainText('Refund');
 await expect(examples.locator('.your-position-pay')).toContainText('≈ $');
 await expect(examples.locator('.ui-count-up')).toHaveCount(0);await expect(examples).not.toContainText(/\bFloor\b/);
 const cards=examples.locator('.your-position[data-model]');await expect(cards).toHaveCount(5);
 for(let i=0;i<await cards.count();i++){const card=cards.nth(i),box=await card.boundingBox();expect(box).not.toBeNull();expect(box!.height).toBeGreaterThan(0);await expect(card.locator('details')).toHaveCount(0);}
 await expect(cards.nth(1).locator('.your-position-buys-table tbody tr[data-state=filled]')).toHaveCount(1);
 await targetFloor(examples.getByRole('button',{name:'Reset my buys'}));
});

test('DS3.5 score change runs only for an illustrative Play step and stops with reduced motion',async({page})=>{
 await page.goto(url);const compact=region(page,sections[2]);
 await clickMinute(page,38);await expect(compact.locator('[data-goal-fx]')).toHaveCount(0);
 await clickMinute(page,30);
 await region(page,sections[0]).getByRole('button',{name:'Play replay',exact:true}).click();
 await compact.getByRole('button',{name:'Next illustrative Play frame',exact:true}).click();
 await expect(compact.getByLabel('Current score',{exact:true})).toHaveText('1 – 1');
 await expect(compact.locator('[data-goal-fx]')).toHaveCount(1);await expect(compact.locator('[data-goal]')).toHaveCount(1);
 await page.emulateMedia({reducedMotion:'reduce'});
 await expect(compact.locator('[data-goal-fx]')).toHaveCount(0);
});
