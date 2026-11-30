import {test,expect,type Page} from '@playwright/test';
import {readFileSync} from 'node:fs';
const projection=JSON.parse(readFileSync(new URL('../../../clients/ts/tests/fixtures/market-projection.json',import.meta.url),'utf8'));
const fixtureEntry="import {mount} from '/e2e/fixtures/trade-flow.tsx'; mount();";
async function openPurchaseApp(page:Page){
 await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:fixtureEntry}));
 await page.route('**/markets',route=>route.fulfill({json:projection}));
 await page.goto('/');await expect(page.getByText('Actual FP-020 App — simulated UI n=1')).toBeVisible();
}
test('control: warm query mounts the purchase App without replacing unrelated assets',async({page})=>{
 test.setTimeout(15000);
 const mainRequests:string[]=[];
 page.on('request',request=>{const url=new URL(request.url());if(url.pathname==='/src/main.tsx')mainRequests.push(url.pathname+url.search);});
 // Preserve the real Vite document and vary only its main resource cache query.
 await page.route(url=>url.pathname==='/',async route=>{const response=await route.fetch(),body=await response.text();const main=/src="\/src\/main\.tsx(?:\?[^"\s]*)?"/g;expect(body.match(main)).toHaveLength(1);await route.fulfill({response,body:body.replace(main,'src="/src/main.tsx?t=1005"')});});
 await openPurchaseApp(page);
 expect(mainRequests).toContain('/src/main.tsx?t=1005');
 await expect(page.getByRole('textbox',{name:'Amount USDC'})).toBeVisible();
 await expect(page.getByRole('region',{name:'Purchase',exact:true}).getByRole('button',{name:'Enter amount',exact:true})).toBeDisabled();
 await expect(page.getByLabel('Wallet prompts',{exact:true})).toHaveText('0');
 const paths=['/src/main.tsx','/src/main.tsx?t=2005','/src/app.tsx','/nested/src/main.tsx','/src/main.tsx-other','/src/main.tsx/extra?t=2005'];
 const resources=await page.evaluate(async paths=>Promise.all(paths.map(async path=>({path,body:await (await fetch(path)).text()}))),paths);
 for(const resource of resources.slice(0,2))expect(resource.body,resource.path+': fixture entry').toBe(fixtureEntry);
 for(const resource of resources.slice(2))expect(resource.body,resource.path+': unrelated asset').not.toContain('/e2e/fixtures/trade-flow.tsx');
 await expect(page.getByLabel('Wallet prompts',{exact:true})).toHaveText('0');
});
test('simulated actual App preserves draft focus on API ticks and restores dialog keyboard focus',async({page})=>{
 await openPurchaseApp(page);
 const panel=page.getByRole('region',{name:'Purchase',exact:true}),amount=page.getByRole('textbox',{name:'Amount USDC'}),radio=page.getByRole('radio',{name:'Team 2',exact:true});
 await amount.fill('0.400001');await radio.click();await expect(radio).toHaveAttribute('aria-checked','true');
 const buy=panel.getByRole('button',{name:/^Buy Team 2/});await expect(buy).toBeEnabled();
 await amount.focus();
 // Programmatic cache notification leaves the user's focused DOM node untouched.
 await page.getByRole('button',{name:'Simulate external price'}).evaluate((button:HTMLButtonElement)=>button.click());
 await expect(amount).toBeFocused();await expect(amount).toHaveValue('0.400001');await expect(radio).toHaveAttribute('aria-checked','true');await expect(buy).toBeEnabled();
 const details=panel.locator('details');await expect(details).not.toHaveAttribute('open','');await details.locator('summary').click();await expect(details.getByText('0.400001 USDC',{exact:true})).toBeVisible();
 const trigger=panel.getByRole('button',{name:'Trade settings',exact:true});await trigger.focus();await trigger.press('Enter');await expect(page.getByRole('dialog',{name:'Trade settings'})).toBeVisible();
 await page.keyboard.press('Escape');await expect(trigger).toBeFocused();
 await amount.fill('0.500001');await expect(panel.getByRole('region',{name:'Purchase summary'})).toHaveCount(0);await expect(page.getByLabel('Wallet prompts',{exact:true})).toHaveText('0');
 await expect(buy).toBeEnabled();await buy.click();await expect(page.getByLabel('Wallet prompts',{exact:true})).toHaveText('1');await expect(page.getByRole('dialog')).toHaveCount(0);
 await page.getByRole('button',{name:'Activity',exact:true}).click();const activity=page.getByRole('dialog',{name:'Activity'});await activity.getByText('Transaction details',{exact:true}).click();await expect(activity.getByLabel('State',{exact:true})).toHaveText('UNKNOWN');
});
