/** Operator-only walkthrough. Agents may parse --list; recorded executions n=0. */
import {test,expect} from '@playwright/test';
import {readFileSync} from 'node:fs';

// From apps/web, --output=../../.local/fp020/video resolves to the coordinator's .local.
// npm --workspace apps/web run test:e2e -- e2e/fp020-demo-recording.spec.ts --output=../../.local/fp020/video
test.use({viewport:{width:1440,height:900},video:'on'});
const seed=JSON.parse(readFileSync(new URL('./fixtures/fp020-public.json',import.meta.url),'utf8'));
const equalizer='ecb5a86bed0683c69acebb42d078d7285dffbbc09a31187709aa1a5cd59a0714';

test('operator records public reconstruction with explicit metadata simulation',async({page})=>{
 test.setTimeout(120_000);
 const errors:string[]=[],external:string[]=[];
 page.on('pageerror',error=>errors.push(error.message));
 await page.route('**/*',route=>{
  const url=new URL(route.request().url());
  if(['127.0.0.1','localhost'].includes(url.hostname))return route.continue();
  external.push(url.origin);return route.abort('blockedbyclient');
 });
 await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:`import {mount} from '/e2e/fixtures/fp020-social.tsx';await mount({rest:true,seed:${JSON.stringify(seed)},interactiveSimulation:true});`}));
 await test.step('Hub: immutable public births, model clock and score',async()=>{
  await page.goto('/');await expect(page.getByText('Local test harness',{exact:true})).toBeVisible();
  await expect(page.getByText('MODEL · Scripted score, clock and settlement; metadata simulation only.',{exact:true})).toBeVisible();
  await expect(page.getByLabel('Current minute',{exact:true})).toHaveText('55′');
  await expect(page.locator('.ds35-mm-row')).toHaveCount(2);await expect(page.getByRole('heading',{level:1})).toHaveCount(1);
  const sibling=seed.markets.find((market:{market_id:string})=>market.market_id!==equalizer)!.market_id;
  await expect(page.getByRole('heading',{level:1})).toHaveAttribute('id','question-'+equalizer);
  await page.locator('a.ds35-mm-q[href="/markets/'+sibling+'"]').click();
  await expect(page.getByRole('heading',{level:1})).toHaveAttribute('id','question-'+sibling);
  await page.locator('a.ds35-mm-q[href="/markets/'+equalizer+'"]').click();
  await expect(page.getByRole('heading',{level:1})).toHaveAttribute('id','question-'+equalizer);await page.waitForTimeout(1200);
 });
 await test.step('Equalizer: amount ten and one displayed summary',async()=>{
  await expect(page).toHaveURL(new RegExp('/markets/'+equalizer+'$'));
  const purchase=page.getByRole('region',{name:'Purchase',exact:true});
  await expect(purchase.getByRole('radio',{name:'Yes',exact:true})).toHaveAttribute('aria-checked','true');
  await purchase.getByRole('textbox',{name:'Amount USDC',exact:true}).fill('10');
  await expect(purchase.getByRole('region',{name:'Purchase summary',exact:true})).toBeVisible();
  await expect(purchase.getByRole('textbox',{name:'Amount USDC',exact:true})).toHaveValue('10');
  const summary=purchase.getByRole('region',{name:'Purchase summary',exact:true});await expect(summary).toHaveCount(1);
  await expect(summary.locator('dt').filter({hasText:/^You pay$/}).locator('xpath=following-sibling::dd[1]')).toHaveText('$10');
  await expect(purchase.getByRole('button',{name:'Buy Yes',exact:true})).toBeEnabled();await page.waitForTimeout(1200);
 });
 await test.step('Explicit mock wallet confirmation and retained share preview',async()=>{
  await page.getByRole('region',{name:'Purchase',exact:true}).getByRole('button',{name:'Buy Yes',exact:true}).click();
  const wallet=page.getByRole('dialog',{name:'Simulated wallet request',exact:true});await expect(wallet).toBeVisible();
  await page.waitForTimeout(1200);await wallet.getByRole('button',{name:'Confirm simulation',exact:true}).click();
  const notice=page.getByTestId('activity-toast').filter({hasText:'Confirmed'});await expect(notice).toBeVisible();
  await notice.getByRole('button',{name:'Share',exact:true}).click();
  await expect(page.getByRole('region',{name:"I'm in card",exact:true})).toBeVisible();
 });
 await test.step('Controlled goal review and resume retain the draft owner',async()=>{
  await page.evaluate(()=>{window.fp020Visual.tick([1,1],'5100000');window.fp020Visual.status('paused');});
  await expect(page.getByLabel('Purchase market status')).toHaveText('Paused');
  await expect(page.locator('article.market-question[aria-current="true"]')).toContainText('Goal under review');await expect(page.getByRole('textbox',{name:'Amount USDC',exact:true})).toHaveValue('10');await page.waitForTimeout(1600);
  await page.evaluate(()=>window.fp020Visual.status('open'));await expect(page.getByLabel('Purchase market status')).toHaveText('Open');await page.waitForTimeout(1200);
 });
 await test.step('Model result and existing claim review',async()=>{
  await page.evaluate(()=>{window.fp020Visual.tick([1,2],'5580000');window.fp020Visual.status('resolved');});
  await expect(page.getByLabel('Purchase market status')).toHaveText('Closed');
  await page.evaluate(()=>window.fp020Visual.claims('win'));
  await page.getByRole('button',{name:'Check your payout',exact:true}).click();await expect(page.getByText('You won $15',{exact:true})).toBeVisible();
  await page.getByRole('button',{name:'Review claim',exact:true}).click();
  await expect(page.getByRole('dialog',{name:'Claim review',exact:true})).toBeVisible();await page.waitForTimeout(1200);
 });
 await test.step('Explicit simulated claim confirmation; no balance proof',async()=>{
  await page.getByRole('dialog',{name:'Claim review',exact:true}).getByRole('button',{name:'Sign claim',exact:true}).click();
  const wallet=page.getByRole('dialog',{name:'Simulated wallet request',exact:true});await expect(wallet).toContainText('Simulated claim');
  await page.waitForTimeout(1200);await wallet.getByRole('button',{name:'Confirm simulation',exact:true}).click();
  await expect(page.getByText('Simulated claim complete',{exact:true})).toBeVisible();
  expect(await page.evaluate(()=>window.fp020Visual.prompts())).toBe(2);
 });
 await test.step('Share the original purchase preview without posting externally',async()=>{
  const card=page.getByRole('region',{name:"I'm in card",exact:true});await card.scrollIntoViewIfNeeded();await expect(card).toBeVisible();
  await expect(card.getByRole('link',{name:'Market and referral link',exact:true})).toHaveAttribute('href','/markets/'+equalizer+'?o=0&referrer=11111111111111111111111111111111');
  await expect(card.getByRole('link',{name:'Post on X',exact:true})).toHaveAttribute('href',/^https:\/\/x\.com\/intent\/post\?/);
  await page.waitForTimeout(1600);
 });
 expect(errors).toEqual([]);expect(external).toEqual([]);
});
