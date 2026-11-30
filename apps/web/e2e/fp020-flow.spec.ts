/** 20 declared UI controls; actual n is recorded by runner, no native execution claim. */
import {test,expect,type Page,type Route} from '@playwright/test';
import {readFileSync} from 'node:fs';
const projection=JSON.parse(readFileSync(new URL('../../../clients/ts/tests/fixtures/market-projection.json',import.meta.url),'utf8'));
const fixtureEntry="import {mount} from '/e2e/fixtures/trade-flow.tsx'; mount();";
async function open(page:Page,query=''){
 await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:fixtureEntry}));
 await page.route('**/markets',route=>route.fulfill({json:{...projection,markets:projection.markets.map((row:typeof projection.markets[number],index:number)=>index===0?{...row,observed:{...row.observed,status:'open'}}:row)}}));
 await page.goto('/'+query);await expect(page.getByText('Actual FP-020 App — simulated UI n=1')).toBeVisible();
 await expect(page.getByRole('radio',{name:'Team 1',exact:true})).toBeVisible();
}
const panel=(page:Page)=>page.getByRole('region',{name:'Purchase',exact:true});
const amount=(page:Page)=>page.getByRole('textbox',{name:'Amount USDC',exact:true});
const buy=(page:Page)=>panel(page).getByRole('button',{name:/^Buy /});
const summary=(page:Page)=>page.getByRole('region',{name:'Purchase summary'});
const counter=(page:Page,name:string)=>page.getByLabel(name,{exact:true});
async function quoted(page:Page,value='2.000001'){
 await amount(page).fill(value);await expect(buy(page)).toBeEnabled();
 await expect(counter(page,'Wallet prompts')).toHaveText('0');
}
async function control(page:Page,name:string){await page.getByRole('button',{name,exact:true}).click();}
/** The hub outcome links were removed (DS3.3); drive the same in-app ?o= navigation through the App's own link routing. */
async function deepLink(page:Page,outcome:number){await page.evaluate(index=>{const link=document.createElement('a');link.href=`${location.pathname}?o=${index}`;link.textContent='Deep link';(document.querySelector('main')??document.body).append(link);link.click();link.remove();},outcome);}
async function noSigning(page:Page){await expect(counter(page,'Wallet prompts')).toHaveText('0');await expect(counter(page,'Send count')).toHaveText('0');}

test('one_click_from_summary_to_wallet',async({page})=>{
 await open(page);await quoted(page);await expect(summary(page)).toContainText('$2.000001');
 await expect(page.getByRole('dialog')).toHaveCount(0);await expect(page.getByRole('button',{name:'Review purchase'})).toHaveCount(0);
 const details=panel(page).locator('details');await expect(details).not.toHaveAttribute('open','');await details.locator('summary').click();
 for(const exact of ['2.000001 USDC','0.004001 USDC','1.996000 USDC','975.781955236953990606707520782947540283203125 tokens','1000 bps','As of finalized slot 42'])await expect(details.getByText(exact,{exact:true})).toBeVisible();
 for(const label of ['Quoted tokens','Minimum tokens','Network fee','Rent','Total SOL','SOL cap for this purchase','Payer balance','Wallet','Network','Mint','Terms'])await expect(details).toContainText(label);
 await buy(page).click();await expect(counter(page,'Wallet prompts')).toHaveText('1');await expect(counter(page,'Send count')).toHaveText('1');await expect(page.getByRole('dialog')).toHaveCount(0);
});
for(const width of [360,1440])test(`summary_has_at_most_six_rows (${width})`,async({page})=>{
 await page.setViewportSize({width,height:900});await open(page);await quoted(page);
 await expect(summary(page).locator('dt')).toHaveCount(5);await expect(summary(page)).toContainText('$2.000001');
 await expect(panel(page).getByText('No selling before resolution · payout comes from the resolved pool')).toBeVisible();await expect(panel(page).getByText(/If Team 1 wins/)).toBeVisible();await noSigning(page);
});
test('amount_change_invalidates_and_requotes',async({page})=>{
 await open(page);await quoted(page);await control(page,'Hold next quote');await amount(page).fill('3.000001');
 await expect(summary(page)).toHaveCount(0);await expect(panel(page).getByRole('button',{name:'Getting price…'})).toBeDisabled();
 await expect(counter(page,'Quote count')).toHaveText('2');await noSigning(page);await control(page,'Release quote');await expect(buy(page)).toBeEnabled();await expect(summary(page)).toContainText('$3.000001');
});
test('outcome_change_invalidates_and_requotes',async({page})=>{
 await open(page);await quoted(page);await control(page,'Hold next quote');const radio=page.getByRole('radio',{name:'Team 2',exact:true});await radio.click();await expect(radio).toHaveAttribute('aria-checked','true');
 await expect(summary(page)).toHaveCount(0);await expect(counter(page,'Quote count')).toHaveText('2');await noSigning(page);await control(page,'Release quote');await expect(buy(page)).toHaveText('Buy Team 2');await expect(buy(page)).toBeEnabled();await expect(summary(page)).toContainText('$2.000001');
});
test('slippage_change_requotes',async({page})=>{
 await open(page);await quoted(page);await control(page,'Hold next quote');await control(page,'Max slippage 10 %');await control(page,'5 %');await control(page,'Done');
 await expect(summary(page)).toHaveCount(0);await expect(counter(page,'Quote count')).toHaveText('2');await noSigning(page);await control(page,'Release quote');await expect(buy(page)).toBeEnabled();await expect(panel(page).getByRole('button',{name:'Max slippage 5 %',exact:true})).toBeVisible();await expect(panel(page).locator('details')).toContainText('500 bps');await expect(counter(page,'Last quote bps')).toHaveText('500');
});
test('external_requote_requires_fresh_click',async({page})=>{
 await open(page);await quoted(page);await control(page,'Hold next quote');await control(page,'Simulate external price');await expect(counter(page,'Quote count')).toHaveText('2');await noSigning(page);
 const start=Date.now();await control(page,'Release quote');const cooling=panel(page).getByRole('button',{name:'Price changed — review',exact:true});await expect(cooling).toBeDisabled();
 await page.waitForTimeout(350);await expect(cooling).toBeDisabled();await noSigning(page);await expect(buy(page)).toBeEnabled();expect(Date.now()-start).toBeGreaterThanOrEqual(500);await noSigning(page);
 await buy(page).click();await expect(counter(page,'Wallet prompts')).toHaveText('1');
});
test('inputs_and_autoquote_locked_while_wallet_pending',async({page})=>{
 await open(page);await quoted(page);await control(page,'Hold wallet');await buy(page).click();await expect(counter(page,'Wallet prompts')).toHaveText('1');
 await expect(amount(page)).toBeDisabled();for(const name of ['Team 1','Team 2'])await expect(page.getByRole('radio',{name,exact:true})).toBeDisabled();
 for(const name of ['+5','+10','+25','Trade settings','Max slippage 10 %'])await expect(panel(page).getByRole('button',{name,exact:true})).toBeDisabled();
 await control(page,'Simulate external price');await page.waitForTimeout(650);await expect(counter(page,'Quote count')).toHaveText('1');await expect(counter(page,'Send count')).toHaveText('0');
 await control(page,'Release wallet');await expect(counter(page,'Send count')).toHaveText('0');await expect(counter(page,'Wallet prompts')).toHaveText('1');await expect(counter(page,'Operation state')).toHaveText('reserved');
});
test('paused_blocks_buy_and_keeps_draft',async({page})=>{
 await open(page);await quoted(page);await amount(page).focus();await page.getByRole('button',{name:'Pause market',exact:true}).evaluate((button:HTMLButtonElement)=>button.click());
 await expect(buy(page)).toBeDisabled();await expect(panel(page).getByRole('status')).toHaveText('Market paused');await expect(amount(page)).toHaveValue('2.000001');await expect(amount(page)).toBeFocused();await page.waitForTimeout(650);await expect(counter(page,'Quote count')).toHaveText('1');await noSigning(page);
});
test('unknown_shows_only_check_status',async({page})=>{
 await open(page);await quoted(page);await buy(page).click();await page.getByRole('button',{name:'Activity',exact:true}).click();const activity=page.getByRole('dialog',{name:'Activity'});await activity.getByText('Transaction details',{exact:true}).click();await expect(activity.getByLabel('State',{exact:true})).toHaveText('UNKNOWN');await activity.getByRole('button',{name:'Close',exact:true}).click();
 const original=await counter(page,'Operation id').textContent(),packet=await counter(page,'Operation packet').textContent();expect(original).toBeTruthy();expect(packet).toBeTruthy();
 await expect(panel(page).getByRole('button',{name:'Check status',exact:true})).toBeEnabled();await expect(buy(page)).toHaveCount(0);await expect(amount(page)).toBeDisabled();
 await panel(page).getByRole('button',{name:'Check status',exact:true}).click();await expect(counter(page,'Tracked id')).toHaveText(original!);await expect(counter(page,'Operation id')).toHaveText(original!);await expect(counter(page,'Operation packet')).toHaveText(packet!);await expect(counter(page,'Wallet prompts')).toHaveText('1');await expect(counter(page,'Send count')).toHaveText('1');
});
test('wallet_reject_is_not_a_buy',async({page})=>{
 await open(page);await quoted(page);await control(page,'Reject next wallet');await buy(page).click();await expect(counter(page,'Wallet prompts')).toHaveText('1');await expect(counter(page,'Send count')).toHaveText('0');await expect(counter(page,'Record count')).toHaveText('1');await expect(counter(page,'Operation state')).toHaveText('reserved');await expect(counter(page,'Operation packet')).toHaveText('');await expect(page.getByRole('alert')).toContainText('Signing did not complete');
});
test('settings_dialog_has_no_mev_tip_priority',async({page})=>{
 await open(page);for(const name of ['Trade settings','Max slippage 10 %']){const trigger=panel(page).getByRole('button',{name,exact:true});await trigger.focus();await trigger.press('Enter');const dialog=page.getByRole('dialog',{name:'Trade settings'});await expect(dialog).toBeVisible();await expect(page.getByRole('dialog')).toHaveCount(1);
 await expect(dialog.getByRole('textbox')).toHaveCount(4);await expect(dialog).not.toContainText(/MEV|tip|priority fee/i);await expect(dialog.getByText('Max slippage',{exact:true})).toBeVisible();await page.keyboard.press('Escape');await expect(dialog).toHaveCount(0);await expect(trigger).toBeFocused();}
 await noSigning(page);
});
test('stale_summary_cannot_sign',async({page})=>{
 await open(page);await quoted(page);await control(page,'Hold next quote');await control(page,'Simulate external price');await expect(summary(page)).toHaveCount(0);await expect(panel(page).getByRole('button',{name:'Getting price…'})).toBeDisabled();await expect(counter(page,'Quote count')).toHaveText('2');await noSigning(page);
});
test('cta_double_click_signs_once',async({page})=>{
 await open(page);await quoted(page);await control(page,'Hold wallet');await buy(page).evaluate((button:HTMLButtonElement)=>{button.click();button.click();});await expect(counter(page,'Wallet prompts')).toHaveText('1');await control(page,'Release wallet');await expect(counter(page,'Send count')).toHaveText('1');await expect(counter(page,'Record count')).toHaveText('1');
});
test('custom_input_rejects_out_of_range_and_fractional_bps',async({page})=>{
 await open(page);await control(page,'Trade settings');const input=page.getByRole('textbox',{name:'Custom max slippage (%)',exact:true});await input.fill('0.07');await expect(input).not.toHaveAttribute('aria-invalid','true');
 for(const value of ['0.007','20.01','1e-3']){await input.fill(value);await expect(input).toHaveAttribute('aria-invalid','true');await expect(page.getByRole('alert')).toContainText('Enter 0–20 %');expect(await page.evaluate(()=>localStorage.getItem('fp.trade-settings.v1'))).toBe('7');}
 await control(page,'Done');await quoted(page);await expect(counter(page,'Last quote bps')).toHaveText('7');await noSigning(page);
});
test('stored_tolerance_above_cap_falls_back_to_default',async({page})=>{
 await page.addInitScript(()=>localStorage.setItem('fp.trade-settings.v1','2001'));await open(page);await expect(panel(page).getByRole('button',{name:'Max slippage 10 %',exact:true})).toBeVisible();await quoted(page);await expect(counter(page,'Last quote bps')).toHaveText('1000');
});
test('settings_default_without_storage',async({page})=>{
 await open(page);expect(await page.evaluate(()=>localStorage.getItem('fp.trade-settings.v1'))).toBeNull();await quoted(page);await expect(counter(page,'Last quote bps')).toHaveText('1000');
});
test('comma_amount_is_rejected_with_hint',async({page})=>{
 await open(page);await amount(page).fill('2,5');await expect(page.getByRole('alert')).toHaveText('Use a dot, e.g. 2.5');await expect(counter(page,'Quote count')).toHaveText('0');await noSigning(page);
});
test('invalid_referrer_blocks_with_human_copy',async({page})=>{
 await open(page,'?referrer=invalid');await amount(page).fill('2');await expect(buy(page)).toBeDisabled();await expect(panel(page).getByRole('status')).toHaveText('Invalid referrer. Open a valid referral link or continue without it.');await expect(panel(page)).toContainText('Invalid referrer. Open a valid referral link or continue without it.');await page.waitForTimeout(650);await expect(counter(page,'Quote count')).toHaveText('0');await noSigning(page);
});
test('unknown_fee_shows_reason_on_cta',async({page})=>{
 await open(page);await control(page,'Unknown next fee');await amount(page).fill('2');await expect(buy(page)).toBeDisabled();await expect(panel(page).getByRole('status')).toHaveText('Network fee unavailable — retry');await noSigning(page);
});


test('hub_renders_match_context',async({page})=>{
 await open(page);await expect(page.getByRole('region',{name:'Live hub'})).toBeVisible();
 expect(projection.match.score).toEqual([1,0]);expect(projection.match.period).toBe('first_half');
 await expect(page.getByLabel('Current score',{exact:true})).toHaveText('1 – 0');await expect(page.getByText(/1st half/).first()).toBeVisible();
 await control(page,'Match tick');await expect(page.getByLabel('Current score',{exact:true})).toHaveText('2 – 1');await expect(page.getByLabel('Current minute',{exact:true})).toHaveText('55′');
 await expect(page.getByText('Local test data',{exact:true})).toBeVisible();await expect(page.getByText('England',{exact:true})).toHaveCount(0);await noSigning(page);
});
test('paused_resolved_void_states',async({page})=>{
 await open(page);await amount(page).fill('2.000001');const row=page.getByRole('article',{name:'Who scores next? · 1st half'});
 await control(page,'Pause market');await expect(row.getByText('Goal under review — buying paused. Your amount is kept.',{exact:true})).toBeVisible();await expect(amount(page)).toHaveValue('2.000001');
 await control(page,'Resolve market');await expect(row.getByText('Settled: Team 1 won',{exact:true})).toBeVisible();await expect(buy(page)).toBeDisabled();await expect(panel(page).getByRole('status')).toHaveText('Closed');
 await control(page,'Void market');await expect(row.getByText('Cancelled — full refund',{exact:true})).toBeVisible();await expect(row.getByText('VOID',{exact:true})).toBeVisible();await noSigning(page);
});
test('error_loading_empty_states',async({page})=>{
 await page.goto('/');await expect(page.getByRole('alert')).toHaveText("ERROR · Not connected to a local chain. Markets are unavailable in this preview.");await expect(page.getByRole('region',{name:'Live hub'})).not.toBeVisible();await expect(page.getByRole('region',{name:'Activity',exact:true})).toBeVisible();
 await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:fixtureEntry}));
 const failedMarkets=(route:Route)=>route.fulfill({status:500,body:'Unavailable'});
 await page.route('**/markets',failedMarkets);await page.goto('/');
 await expect(page.getByRole('alert')).toHaveText("ERROR · Can't load markets right now. Your activity is kept.");
 await expect(page.getByRole('region',{name:'Live hub'})).not.toBeVisible();await expect(page.getByRole('region',{name:'Activity',exact:true})).toBeVisible();await noSigning(page);
 await page.unroute('**/markets',failedMarkets);
 let release!:(()=>void);const wait=new Promise<void>(resolve=>{release=resolve;});await page.route('**/markets',async route=>{await wait;await route.fulfill({json:{...projection,markets:[]}});});
 await page.goto('/');await expect(page.getByRole('status').filter({hasText:'Loading markets'})).toBeVisible();await expect(page.getByRole('region',{name:'Live hub'})).not.toBeVisible();release();await expect(page.getByText('No markets yet. Check back soon.',{exact:true})).toBeVisible();await expect(page.getByRole('region',{name:'Live hub'})).not.toBeVisible();await noSigning(page);
});
test('human_labels_keep_canonical_sign_identity',async({page})=>{
 await open(page);await deepLink(page,1);await expect(page).toHaveURL(/\?o=1$/);await expect(page.getByRole('radio',{name:'Team 2',exact:true})).toHaveAttribute('aria-checked','true');await quoted(page);
 await expect(buy(page)).toHaveText('Buy Team 2');await expect(summary(page)).toContainText('$2.000001');await expect(counter(page,'Canonical outcome')).toHaveText('Participant 2');
 const canonicalQuestion=await counter(page,'Canonical question').textContent(),fingerprint=await counter(page,'First quote fingerprint').textContent();expect(canonicalQuestion).toBe('Who will score the next goal before the end of the current half?');
 await panel(page).locator('details summary').click();await expect(panel(page).locator('details')).toContainText('Participant 2');await buy(page).click();await expect(counter(page,'Wallet prompts')).toHaveText('1');await expect(counter(page,'Signed fingerprint')).toHaveText(fingerprint!);await expect(counter(page,'Send count')).toHaveText('1');
});
test('pending_deeplink_cannot_edit_or_sign_twice',async({page})=>{
 await open(page);await quoted(page);await control(page,'Hold wallet');await buy(page).click();await expect(counter(page,'Wallet prompts')).toHaveText('1');const url=page.url();
 await deepLink(page,1);await expect(page).toHaveURL(url);await expect(page.getByRole('radio',{name:'Team 1',exact:true})).toHaveAttribute('aria-checked','true');await expect(amount(page)).toHaveValue('2.000001');await expect(counter(page,'Quote count')).toHaveText('1');
 await control(page,'Release wallet');await expect(counter(page,'Send count')).toHaveText('0');await expect(counter(page,'Wallet prompts')).toHaveText('1');await expect(counter(page,'Operation state')).toHaveText('reserved');
});
