/** U13 starts the native CP5 visual spec; U14 extends this actual App fixture. */
import {test,expect,type Page} from '@playwright/test';
import {readFileSync} from 'node:fs';
const nativeProjection=JSON.parse(readFileSync(new URL('../../../clients/ts/tests/fixtures/market-projection.json',import.meta.url),'utf8'));
const wallet='11111111111111111111111111111111';
export async function openSocialApp(page:Page,path='/profile/'+wallet){
 await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:"import {mount} from '/e2e/fixtures/fp020-social.tsx'; void mount();"}));
 await page.goto(path);
 if(path.startsWith('/profile/'))await expect(page.getByRole('heading',{name:'Profile',exact:true})).toBeVisible();
 else await expect(page.getByText('Local test data',{exact:true})).toBeVisible();
}
test('im_in_equalizer_keeps_match_and_outcome_separate',async({page})=>{
 const equalizer=nativeProjection.markets[1]!;
 await openSocialApp(page,'/markets/'+equalizer.market_id+'?o=0');
 const panel=page.getByRole('region',{name:'Purchase',exact:true});
 await expect(panel.getByRole('radio',{name:'Yes',exact:true})).toHaveAttribute('aria-checked','true');
 await panel.getByRole('textbox',{name:'Amount USDC',exact:true}).fill('10');
 const buy=panel.getByRole('button',{name:'Buy Yes',exact:true});await expect(buy).toBeEnabled();await expect(panel.getByRole('region',{name:'Purchase summary'})).toContainText('$10');
 expect(await page.evaluate(()=>window.fp020Visual.prompts())).toBe(0);await buy.click();
 const toast=page.getByTestId('activity-toast').filter({hasText:'Confirmed'});
 await expect(toast).toBeVisible();await toast.getByRole('button',{name:'Share',exact:true}).click();
 const card=page.getByRole('region',{name:"I'm in card",exact:true});await expect(card).toBeVisible();
 expect(await page.evaluate(()=>window.fp020Visual.prompts())).toBe(1);
 const image=card.getByRole('img',{name:"I'm in card",exact:true}),source=await image.getAttribute('src');
 expect(source).toMatch(/^data:image\/svg\+xml;charset=utf-8,/);
 const svg=decodeURIComponent(source!.slice(source!.indexOf(',')+1));
 expect(svg).toContain('Team 1 vs Team 2');expect(svg).toContain('$10 on Yes');expect(svg).not.toContain('Yes vs No');
 await expect(card.getByRole('link',{name:'Market and referral link'})).toHaveAttribute('href','/markets/'+equalizer.market_id+'?o=0&referrer='+wallet);
});
test('share_png_is_1200x630_png',async({page})=>{
 const external:string[]=[];page.on('request',request=>{const url=new URL(request.url());if(!['127.0.0.1','localhost'].includes(url.hostname))external.push(url.origin);});
 await page.addInitScript(()=>{
  const output=window as unknown as {fp020Copied?:string;fp020Mime?:string};
  Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:async(value:string)=>{output.fp020Copied=value;}}});
  const create=URL.createObjectURL.bind(URL);URL.createObjectURL=blob=>{if(blob instanceof Blob)output.fp020Mime=blob.type;return create(blob);};
 });
 await page.setViewportSize({width:360,height:900});await openSocialApp(page);
 await page.getByRole('tab',{name:'History',exact:true}).click();await expect(page.getByRole('table',{name:'Completed positions'})).toBeVisible();const share=page.getByRole('button',{name:'Share',exact:true});await expect(share).toBeEnabled();await share.click();
 const card=page.getByRole('region',{name:'Result card',exact:true});await expect(card.getByRole('img',{name:'Result card'})).toBeVisible();
 await expect(card.getByRole('button',{name:'Download PNG'})).toHaveCount(0);await expect(card.getByRole('link',{name:'Download SVG'})).toHaveCount(0);
 const target=await card.getByRole('link',{name:'Market and referral link'}).getAttribute('href');expect(target).toMatch(/^\/markets\/[a-f0-9]{64}\?referrer=/);
 await card.getByRole('button',{name:'Copy link'}).click();expect(await page.evaluate(()=>(window as unknown as {fp020Copied?:string}).fp020Copied)).toBe(new URL(target!,page.url()).href);
 const intent=new URL((await card.getByRole('link',{name:'Post on X'}).getAttribute('href'))!);expect(intent.origin+intent.pathname).toBe('https://x.com/intent/post');expect(intent.searchParams.get('url')).toBe(new URL(target!,page.url()).href);expect(intent.searchParams.get('text')).toContain('Who scores next?');
 await page.evaluate(()=>Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:async()=>{throw Error('Synthetic denied');}}}));await card.getByRole('button',{name:'Copy link'}).click();await expect(card.getByRole('textbox',{name:'Copy this link'})).toHaveValue(new URL(target!,page.url()).href);
 await card.getByRole('checkbox',{name:'I want to export this card'}).check();const downloadPromise=page.waitForEvent('download');await card.getByRole('button',{name:'Download PNG'}).click();const download=await downloadPromise;
 const stream=await download.createReadStream();if(!stream)throw Error('Missing actual PNG download');const chunks:Buffer[]=[];for await(const chunk of stream)chunks.push(Buffer.from(chunk));const bytes=Buffer.concat(chunks);
 expect(bytes.subarray(0,8)).toEqual(Buffer.from([137,80,78,71,13,10,26,10]));expect(await page.evaluate(()=>(window as unknown as {fp020Mime?:string}).fp020Mime)).toBe('image/png');
 const decoded=await page.evaluate(async base64=>{const bytes=Uint8Array.from(atob(base64),char=>char.charCodeAt(0)),image=await createImageBitmap(new Blob([bytes],{type:'image/png'}));const result={width:image.width,height:image.height};image.close();return result;},bytes.toString('base64'));expect(decoded).toEqual({width:1200,height:630});
 await card.getByRole('checkbox',{name:'I want to export this card'}).uncheck();await expect(card.getByRole('button',{name:'Download PNG'})).toHaveCount(0);
 expect(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth)).toBe(true);expect(external).toEqual([]);expect(await page.evaluate(()=>window.fp020Visual.prompts())).toBe(0);
 await card.getByRole('link',{name:'Market and referral link'}).click();await expect(page).toHaveURL(new URL(target!,page.url()).href);await expect(page.getByRole('region',{name:'Purchase',exact:true})).toBeVisible();await expect(page.getByRole('button',{name:'Log in with wallet',exact:true})).toHaveCount(0);
});

import {mkdirSync} from 'node:fs';
import {resolve} from 'node:path';
import type {VisualPort} from './fixtures/fp020-social';
const widths=[360,768,1440,320];
// The two case-sensitive groups are intentionally separate from human prose.
const noise=[/\bbps\b|\bslot\b|finalized|commitment|genesis|terms hash|\bepoch\b/i,/\b(UNKNOWN|OPEN|PAUSED|RESOLVED|VOID)\b/,
 /[0-9a-f]{32,}|[0-9a-f]{8}-[0-9a-f]{4}-|[1-9A-HJ-NP-Za-km-z]{21,}|\b0x[0-9a-f]{4,}/,
 /\d+\.\d{7,}|\d{6,}\s*\/\s*\d{6,}|\d{10,}|\d{4}-\d{2}-\d{2}T\d{2}:|lamports?/i,
 /oauth|pkce|\bconsent\b|\bsnapshot\b/i,/Participant|unknown USDC|Q64|Observation|Strongest observed|Local mode|Local archive|Fixture, not live|Tolerance|Unavailable/i,
 /\bRPC\b|MEV|priority fee|\btip\b|Jito|auto-approve/i];
/** Honest DS3.3 state vocabulary (operator decision 13.10 #2, evidence/OPERATOR-DECISIONS-20261013.md): phrases the design
 * REQUIRES when data is missing, stale or archived. Only these exact phrases are removed before the unchanged noise patterns run;
 * any other occurrence of the same words (raw enums, ids, debug text) is still reported. */
const honestStates=[
 /(?<![(\w_-])(?:OPEN|PAUSED|CLOSED|RESOLVED|VOID|STALE|ARCHIVE|LIVE)(?![\w_)-])/g, // DS3.3 status Badge: mono UPPERCASE via text-transform (README «Контент и тон»); raw enums in parentheses/snake_case, e.g. "(VOID)" or "RESOLVED_X", and UNKNOWN stay noise
 /\bSOURCE AGE UNKNOWN\b/g,                                    // scoreboard freshness label when the source age is not known
 /\bUNAVAILABLE\b/g,                                           // DataState label word
 /\b(?:is|are) unavailable\b/gi,                               // honest sentences: "Saving is unavailable…", "Verified price history is unavailable."
 /\bcurve price unavailable\b/gi,                              // screen-reader description of an outcome without a verified price
 /\bVOID refunds\b/g,                                            // profile stat label: VOID refunds are shown apart from ROI
 /\bcancelled \(VOID\)/gi,                                      // the VOID explanation names the settlement status it explains
 /\bUnavailable values remain hidden\b/g,                        // profile partial-data notice
 /\bRESOLVED MARKETS ONLY\b/g,                                   // profile scope note: settled accounting covers resolved markets only
 /(?<=\t)RESOLVED(?=\t)/g,
 /\bOPEN POSITIONS\b/g];                                          // profile tab label "Open positions" (DS3.3 profile tabs)                                     // leaderboard column header "Resolved" (DS3.3: Rank / Trader / Profit / ROI / Resolved / Volume)
const matches=(text:string)=>{const cleaned=honestStates.reduce((rest,phrase)=>rest.replace(phrase,' '),text);return noise.flatMap(pattern=>cleaned.match(pattern)?.[0]??[]);};
async function port<T>(page:Page,read:(port:VisualPort)=>T):Promise<T>{return page.evaluate(read=>new Function('p','return ('+read+')(p)')(window.fp020Visual),read.toString());}
async function openVisual(page:Page,path='/'){
 const errors:string[]=[],external:string[]=[];page.on('pageerror',error=>errors.push(error.message));page.on('request',request=>{const url=new URL(request.url());if(!['127.0.0.1','localhost'].includes(url.hostname))external.push(url.origin);});
 await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:"import {mount} from '/e2e/fixtures/fp020-visual.tsx'; void mount();"}));
 await page.goto(path);await expect.poll(()=>page.evaluate(()=>window.fp020Visual?.ready)).toBe(true);await expect(page.getByText('Local test harness',{exact:true})).toBeVisible();
 return {errors,external};
}
async function scan(page:Page,positive:string[]){
 // Positives are visible (innerText) but case-insensitive: DS3.3 renders labels through CSS text-transform. Noise patterns keep reading innerText as rendered.
 expect(positive.length).toBeGreaterThan(0);const text=await page.locator('body').innerText(),folded=text.replace(/\s+/g,' ').toLowerCase();for(const value of positive)expect(folded,`visible positive "${value}"`).toContain(value.toLowerCase());expect(matches(text),'visible main-flow technical noise').toEqual([]);
}
async function settled(page:Page){await expect(page.getByRole('region',{name:'Purchase',exact:true}).getByRole('radio',{name:'Team 1',exact:true})).toBeVisible();}
async function quoteVisual(page:Page){await page.getByRole('textbox',{name:'Amount USDC',exact:true}).fill('10');await expect(page.getByRole('button',{name:'Buy Team 1',exact:true})).toBeEnabled();await expect(page.getByRole('region',{name:'Purchase summary'})).toContainText('$10');}
async function snapshot(page:Page,width:number,screen:string,info:import('@playwright/test').TestInfo){
 const directory=resolve(import.meta.dirname,'../../../.local/fp020/screens');mkdirSync(directory,{recursive:true});const path=resolve(directory,`${width}-${screen}.png`);await page.screenshot({path,fullPage:true});await info.attach(`${width}-${screen}`,{path,contentType:'image/png'});
 expect(await page.evaluate(()=>document.documentElement.scrollWidth-window.innerWidth),'horizontal reflow').toBeLessThanOrEqual(1);
}
for(const width of widths)test(`noise_scan_main_flow_is_clean (${width})`,async({page},info)=>{
 test.setTimeout(60_000);await page.setViewportSize({width,height:900});const observed=await openVisual(page);await settled(page);
 await scan(page,['Team 1','Team 2','1 – 0','Buy Team 1','Open']);await snapshot(page,width,'hub-open',info);
 for(const status of ['paused','resolved','void','open'] as const){await page.evaluate(status=>window.fp020Visual.status(status),status);await expect(page.getByRole('region',{name:'Purchase',exact:true}).getByLabel('Purchase market status')).toHaveText(status==='open'?'Open':status==='paused'?'Paused':'Closed');const selectedRow=page.locator('article.market-question[aria-current="true"]');await expect(selectedRow).toContainText(status==='paused'?'Goal under review':status==='resolved'?'Settled: Team 1 won':status==='void'?'Cancelled — full refund':'Open');await scan(page,status==='paused'?['Goal under review','Your amount is kept']:status==='resolved'?['Settled:','won']:status==='void'?['Cancelled','full refund']:['Team 1','Open']);await snapshot(page,width,'market-'+status,info);}
 await quoteVisual(page);await scan(page,['If Team 1 wins','Max slippage','10 %','Buy Team 1','$10']);expect(await page.getByRole('region',{name:'Purchase summary'}).locator('dt').count()).toBeLessThanOrEqual(6);await snapshot(page,width,'purchase',info);
 await page.getByRole('button',{name:'Trade settings',exact:true}).click();await expect(page.getByRole('dialog',{name:'Trade settings'})).toBeVisible();await scan(page,['Trade settings','Custom max slippage (%)','Reset','Done']);await snapshot(page,width,'settings',info);await page.keyboard.press('Escape');
 await page.getByRole('button',{name:'Buy Team 1',exact:true}).click();await expect(page.getByTestId('activity-toast')).toBeVisible();await scan(page,['Confirmed','Share']);await snapshot(page,width,'toast',info);
 await page.getByTestId('activity-toast').getByRole('button',{name:'Share',exact:true}).click();await scan(page,["I'm in",'Copy link','Post on X']);await snapshot(page,width,'im-in',info);
 await page.getByRole('button',{name:'Activity',exact:true}).click();await expect(page.getByRole('dialog',{name:'Activity',exact:true})).toBeVisible();await scan(page,['Activity','Confirmed','Transaction details']);await snapshot(page,width,'activity',info);await page.keyboard.press('Escape');
 await page.evaluate(()=>window.fp020Visual.claims('win'));await page.getByRole('button',{name:'Check your payout',exact:true}).click();await expect(page.getByText('You won $15',{exact:true})).toBeVisible();await scan(page,['Simulated claim presentation','You won $15','Referral earnings $20']);await snapshot(page,width,'position',info);
 await page.getByRole('button',{name:'Review claim',exact:true}).click();await expect(page.getByRole('dialog',{name:'Claim review'})).toBeVisible();await scan(page,['Claim review','You won $15','Sign claim']);await snapshot(page,width,'claim',info);await page.keyboard.press('Escape');
 await page.evaluate(()=>window.fp020Visual.claims('refund'));await page.getByRole('button',{name:'Check your payout',exact:true}).click();await expect(page.getByText('Refund $10',{exact:true})).toBeVisible();await scan(page,['Refund $10','Referral earnings $20']);await snapshot(page,width,'refund',info);
 expect(observed.errors).toEqual([]);expect(observed.external).toEqual([]);expect(await port(page,p=>p.prompts())).toBe(1);
});
for(const width of widths)test(`noise_scan_screens_are_non_vacuous (${width})`,async({page},info)=>{
 test.setTimeout(60_000);await page.setViewportSize({width,height:900});const observed=await openVisual(page,'/profile/'+wallet);await page.getByRole('tab',{name:'History',exact:true}).click();await expect(page.getByRole('table',{name:'Completed positions'})).toBeVisible();await expect(page.getByRole('alert')).toHaveCount(0);await scan(page,['Profile','Profit','ROI','Markets','Claimable','Completed positions']);await snapshot(page,width,'profile',info);
 await page.getByRole('button',{name:'Share',exact:true}).click();await expect(page.getByRole('region',{name:'Result card'})).toBeVisible();await scan(page,['Result card','Copy link','Post on X']);await snapshot(page,width,'share',info);
 await page.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Leaderboard',exact:true}).click();await expect(page.getByRole('table',{name:'Wallet leaderboard'})).toBeVisible();await expect(page.getByRole('alert')).toHaveCount(0);await scan(page,['Leaderboard','7 days','All time','This match','Profit',...(width>=768?['ROI']:[])]);await snapshot(page,width,'leaderboard',info);
 expect(await port(page,p=>p.prompts())).toBe(0);expect(observed.errors).toEqual([]);expect(observed.external).toEqual([]);
});
for(const width of widths)for(const scene of ['loading','empty','error'])test(`noise_scan_${scene} (${width})`,async({page},info)=>{
 await page.setViewportSize({width,height:900});const observed=await openVisual(page,'/?scene='+scene);const positive=scene==='loading'?'Loading markets':scene==='empty'?'No markets yet. Check back soon.':"Can't load markets right now. Your activity is kept.";await expect(page.getByText(positive,{exact:true})).toBeVisible();await scan(page,[positive,'Flashpoint','Recent activity']);await snapshot(page,width,scene,info);expect(await port(page,p=>p.prompts())).toBe(0);expect(observed.errors).toEqual([]);expect(observed.external).toEqual([]);
});
test('noise_scan_detects_open_details',async({page})=>{
 await openVisual(page);await settled(page);await quoteVisual(page);await scan(page,['Buy Team 1','$10']);const details=page.getByRole('region',{name:'Purchase',exact:true}).locator('details');await details.locator('summary').click();expect(matches(await page.locator('body').innerText())).toContain('bps');await expect(details).toContainText('1000 bps');
});
test('draft_and_focus_survive_projection_ticks',async({page})=>{
 await openVisual(page);await settled(page);const amount=page.getByRole('textbox',{name:'Amount USDC'});await amount.fill('10');const outcome=page.getByRole('radio',{name:'Team 2',exact:true});await outcome.click();await expect(page.getByRole('button',{name:'Buy Team 2',exact:true})).toBeEnabled();await expect(page.getByRole('region',{name:'Purchase summary'})).toContainText('$10');await amount.focus();const node=await amount.elementHandle();
 for(let n=0;n<12;n++)await page.evaluate(n=>window.fp020Visual.tick([1,n%2]),n);
 await expect(page.getByLabel('Current score')).toHaveText('1 – 1');await expect(amount).toHaveValue('10');await expect(amount).toBeFocused();await expect(outcome).toHaveAttribute('aria-checked','true');expect(await node!.evaluate(el=>el===document.activeElement)).toBe(true);expect(await port(page,p=>p.prompts())).toBe(0);await expect.poll(()=>port(page,p=>p.metrics()?.depth)).toBe(0);expect((await port(page,p=>p.metrics()))?.accepted).toBeGreaterThanOrEqual(12);
});
test('keyboard_settings_traps_tab_and_escape_returns_purchase_focus',async({page})=>{
 await openVisual(page);await settled(page);const amount=page.getByRole('textbox',{name:'Amount USDC'});await amount.focus();await expect(amount).toBeFocused();await page.keyboard.press('Shift+Tab');expect(await page.getByRole('region',{name:'Purchase',exact:true}).evaluate(el=>el.contains(document.activeElement))).toBe(true);
 const trigger=page.getByRole('button',{name:'Trade settings',exact:true});await trigger.focus();await page.keyboard.press('Enter');const dialog=page.getByRole('dialog',{name:'Trade settings'});await expect(dialog).toBeVisible();for(let step=0;step<12;step++){await page.keyboard.press('Tab');expect(await dialog.evaluate(el=>el.contains(document.activeElement))).toBe(true);}await page.keyboard.press('Escape');await expect(dialog).toHaveCount(0);await expect(trigger).toBeFocused();expect(await port(page,p=>p.prompts())).toBe(0);
});
async function textSamples(page:Page,includeHidden=false){return page.evaluate(includeHidden=>{
 const walker=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT),samples:{path:string;text:string;font:number}[]=[];let node:Node|null;
 while(node=walker.nextNode()){const text=node.textContent?.trim(),parent=node.parentElement;if(!text||!parent||parent.closest('svg,canvas,script,style'))continue;const range=document.createRange();range.selectNodeContents(node);if(!includeHidden&&![...range.getClientRects()].some(rect=>rect.width>0&&rect.height>0))continue;const style=getComputedStyle(parent);if(!includeHidden&&(style.visibility==='hidden'||style.opacity==='0'))continue;const parts:string[]=[];for(let el:Element|null=parent;el&&el!==document.body;el=el.parentElement)parts.unshift(el.tagName+':'+Array.from(el.parentElement!.children).indexOf(el));samples.push({path:parts.join('/')+':'+Array.from(parent.childNodes).indexOf(node as ChildNode),text,font:parseFloat(style.fontSize)});}
 for(const el of document.querySelectorAll<HTMLInputElement|HTMLSelectElement|HTMLTextAreaElement>('input,select,textarea')){if(!el.value||!el.getClientRects().length||['checkbox','radio'].includes((el as HTMLInputElement).type))continue;const style=getComputedStyle(el);samples.push({path:'control:'+Array.from(document.querySelectorAll('input,select,textarea')).indexOf(el),text:el.value,font:parseFloat(style.fontSize)});}
 return {width:innerWidth,height:innerHeight,dpr:devicePixelRatio,visualScale:visualViewport?.scale??1,zoom:getComputedStyle(document.documentElement).zoom,bodyZoom:getComputedStyle(document.body).zoom,transform:getComputedStyle(document.documentElement).transform,bodyTransform:getComputedStyle(document.body).transform,samples};
},includeHidden);}
test('text_200_doubles_every_visible_text_element_at_same_viewport',async({page},info)=>{
 test.setTimeout(60_000);await page.setViewportSize({width:768,height:900});await openVisual(page);await settled(page);await quoteVisual(page);
 const measure=async(scene:string)=>{
  await page.evaluate(()=>document.documentElement.style.fontSize='100%');const before=await textSamples(page),beforeAll=await textSamples(page,true);
  await page.evaluate(()=>document.documentElement.style.fontSize='200%');const after=await textSamples(page),afterAll=await textSamples(page,true);
  expect(before.samples.length,scene).toBeGreaterThan(0);expect(before.samples.some(s=>s.path.split('/').some(part=>/^H[12]:/.test(part))),scene+' heading sample').toBe(true);
  for(const field of ['width','height','zoom','bodyZoom','transform','bodyTransform','dpr','visualScale'] as const)expect(after[field],`${scene}: ${field}`).toBe(before[field]);
  expect(before.samples.some(s=>s.path.includes('BUTTON'))).toBe(true);
  // Reflow may swap desktop cells for their compact labels. All semantic text stays in the DOM,
  // and every text node visible at either size must double its computed font size.
  expect(afterAll.samples.map(s=>[s.path,s.text]),scene+' semantic text').toEqual(beforeAll.samples.map(s=>[s.path,s.text]));
  const baseline=new Map(beforeAll.samples.map(s=>[s.path,s])),scaled=new Map(afterAll.samples.map(s=>[s.path,s]));
  const scaleErrors:string[]=[];
  for(const sample of before.samples){const next=scaled.get(sample.path)!;expect(next.text).toBe(sample.text);if(Math.abs(next.font/sample.font-2)>0.0000005)scaleErrors.push(`${sample.path} ${JSON.stringify(sample.text)}: ${sample.font}→${next.font}`);}
  for(const sample of after.samples){const prior=baseline.get(sample.path)!;expect(prior.text).toBe(sample.text);if(Math.abs(sample.font/prior.font-2)>0.0000005)scaleErrors.push(`${sample.path} ${JSON.stringify(sample.text)}: ${prior.font}→${sample.font}`);}
  expect(scaleErrors,scene+' every visible node scales 2×').toEqual([]);
  if(scene==='ranking'){
   const row=page.locator('.lb-table tbody tr.lb-row').first();
   await expect(row.locator('.lb-c-rank')).toHaveText(/^\d+$/);
   await expect(row.getByRole('button',{name:/^Details for /})).toBeVisible();
   await expect(row.locator('.lb-meta .lb-unit')).toHaveText([/^ROI\s*$/,/^\s*resolved$/,/^Vol\s*$/]);
  }
  await info.attach('text200-'+scene,{body:JSON.stringify({before,after}),contentType:'application/json'});await page.evaluate(()=>document.documentElement.style.fontSize='100%');
 };
 await measure('hub');await page.getByRole('button',{name:'Trade settings',exact:true}).click();await measure('settings');await page.keyboard.press('Escape');
 await page.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Profile',exact:true}).click();await page.getByRole('tab',{name:'History',exact:true}).click();await expect(page.getByRole('table',{name:'Completed positions'})).toBeVisible();await measure('profile');await page.getByRole('button',{name:'Share',exact:true}).click();await expect(page.getByRole('region',{name:'Result card'})).toBeVisible();await measure('share');
 await page.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Leaderboard',exact:true}).click();await expect(page.getByRole('table',{name:'Wallet leaderboard'})).toBeVisible();await measure('ranking');expect(await port(page,p=>p.prompts())).toBe(0);
});
test('reflow_320_open_details_wrap_exact_identifiers_and_money',async({page})=>{
 await page.setViewportSize({width:320,height:900});await openVisual(page,'/?referrer='+wallet);await settled(page);await quoteVisual(page);const details=page.getByRole('region',{name:'Purchase',exact:true}).locator('details');await details.locator('summary').click();await expect(details).toContainText(wallet);await expect(details).toContainText('10.000000 USDC');expect(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth)).toBeLessThanOrEqual(1);expect(await details.evaluate(el=>el.scrollWidth-el.clientWidth)).toBeLessThanOrEqual(1);
});
test('glass_allowlist_reduced_motion_and_cdp_reduced_transparency',async({page})=>{
 await page.setViewportSize({width:360,height:900});await page.emulateMedia({reducedMotion:'reduce'});await openVisual(page);await settled(page);await page.getByRole('button',{name:'Trade settings',exact:true}).click();
 const active=await page.locator('*').evaluateAll(elements=>elements.filter(el=>getComputedStyle(el).backdropFilter!=='none').map(el=>({tag:el.tagName,classes:el.className,allowed:el.matches('.shell-header-surface,.shell-navigation,.ui-dialog,.review-dialog,.ui-toast,.activity-drawer')})));// DS3 is matte (DS3.3 README: glass off; operator decision 13.10 #2): no surface may use a backdrop filter; the old allowlist stays as the only places one would ever be tolerated.
 expect(active.filter(row=>!row.allowed)).toEqual([]);expect(active).toEqual([]);
 expect(await page.locator('*').evaluateAll(elements=>elements.filter(el=>el.getClientRects().length>0).every(el=>getComputedStyle(el).animationName==='none'&&getComputedStyle(el).transitionDuration.split(',').every(value=>parseFloat(value)===0)))).toBe(true);
 const cdp=await page.context().newCDPSession(page);await cdp.send('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-transparency',value:'reduce'},{name:'prefers-reduced-motion',value:'reduce'}]});const glass=await page.locator('.glass').evaluateAll(elements=>elements.map(el=>({backdrop:getComputedStyle(el).backdropFilter,background:getComputedStyle(el).backgroundColor})));for(const value of glass){expect(value.backdrop).toBe('none');expect(value.background).toMatch(/^rgb\(/);}expect(await page.locator('body *').evaluateAll(elements=>elements.filter(el=>getComputedStyle(el).backdropFilter!=='none').length)).toBe(0);await cdp.detach();
});
test('query_main_injection_is_exact_and_unrelated_resources_are_preserved',async({page})=>{
 const entry="import {mount} from '/e2e/fixtures/fp020-visual.tsx'; void mount();",paths=['/src/main.tsx','/src/main.tsx?t=2005','/src/app.tsx','/nested/src/main.tsx','/src/main.tsx-other','/src/main.tsx/extra?t=2005'];
 await page.route(url=>url.pathname==='/',async route=>{const response=await route.fetch(),body=await response.text();expect(body.match(/src="\/src\/main\.tsx(?:\?[^"\s]*)?"/g)).toHaveLength(1);await route.fulfill({response,body:body.replace(/src="\/src\/main\.tsx(?:\?[^"\s]*)?"/,'src="/src/main.tsx?t=1005"')});});await openVisual(page);await settled(page);
 const bodies=await page.evaluate(async paths=>Promise.all(paths.map(async path=>({path,body:await(await fetch(path)).text()}))),paths);for(const row of bodies.slice(0,2))expect(row.body).toBe(entry);for(const row of bodies.slice(2))expect(row.body).not.toContain('/e2e/fixtures/fp020-visual.tsx');expect(await port(page,p=>p.prompts())).toBe(0);
});
for(const width of widths)test(`production_entry_api_is_clean (${width})`,async({page})=>{
 const errors:string[]=[],external:string[]=[],entries:string[]=[];page.on('pageerror',error=>errors.push(error.message));page.on('request',request=>{const url=new URL(request.url());if(url.pathname==='/src/main.tsx')entries.push(url.pathname);if(!['127.0.0.1','localhost'].includes(url.hostname))external.push(url.origin);});await page.setViewportSize({width,height:900});await page.route('http://127.0.0.1:9912/markets',route=>route.fulfill({json:nativeProjection}));await page.goto('/?api='+encodeURIComponent('http://127.0.0.1:9912'));await expect(page.getByText('Local test data',{exact:true})).toBeVisible();await scan(page,['Team 1','Team 2','1 – 0','Paused','Connect a wallet']);expect(entries).toHaveLength(1);expect(await page.evaluate(()=>window.fp020Visual)).toBeUndefined();expect(errors).toEqual([]);expect(external).toEqual([]);expect(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth)).toBeLessThanOrEqual(1);
});

// Actual App geometry closes the empty desktop tracks and lost panel-owner styling.
for(const width of [320,360,768,1440])test(`layout_purchase_and_market_extent (${width})`,async({page},info)=>{
 await page.setViewportSize({width,height:900});const observed=await openVisual(page);await settled(page);await quoteVisual(page);
 const geometry=await page.locator('.hub-markets').evaluate(container=>{
  const panel=container.querySelector<HTMLElement>('.trade-panel')!,input=panel.querySelector<HTMLInputElement>('input[inputmode="decimal"]')!.closest<HTMLElement>('.trade-amount-input')!,cta=panel.querySelector<HTMLButtonElement>('.glass-cta')!,summary=panel.querySelector<HTMLElement>('.trade-summary')!;
  const box=(el:Element)=>{const r=el.getBoundingClientRect();return {left:r.left,right:r.right,top:r.top,bottom:r.bottom,width:r.width};},style=getComputedStyle(panel),bounds=box(panel),padding={left:parseFloat(style.paddingLeft),right:parseFloat(style.paddingRight),top:parseFloat(style.paddingTop),bottom:parseFloat(style.paddingBottom)},border={left:parseFloat(style.borderLeftWidth),right:parseFloat(style.borderRightWidth)};
  const terms=Array.from(summary.querySelectorAll('dt')),values=Array.from(summary.querySelectorAll('dd'));
  // DS3.3 market grid (layout migration): every grid area counts as occupied content (question, ticket column, chart, In this match, tabs, Rules).
  return {container:box(container),occupiedBottom:Math.max(...Array.from(container.children,el=>box(el).bottom)),gap:parseFloat(getComputedStyle(container).rowGap),ctaBottomInset:bounds.bottom-box(cta).bottom,question:box(container.querySelector('.market-question')!),padding,scrollbarGutter:bounds.width-panel.clientWidth-border.left-border.right,inner:{left:bounds.left+panel.clientLeft+padding.left,right:bounds.left+panel.clientLeft+panel.clientWidth-padding.right},input:box(input),cta:box(cta),summary:box(summary),pairs:terms.map((term,index)=>({term:box(term),value:box(values[index]!)})),overflow:{html:document.documentElement.scrollWidth-innerWidth,panel:panel.scrollWidth-panel.clientWidth,summary:summary.scrollWidth-summary.clientWidth}};
 });
 await info.attach('layout-geometry-'+width,{body:JSON.stringify(geometry,null,2),contentType:'application/json'});await snapshot(page,width,'layout-purchase',info);
 expect.soft(geometry.container.bottom-geometry.occupiedBottom,'grid ends at occupied content').toBeLessThanOrEqual(geometry.gap+1);
 // DS3.3 ticket: the CTA footer owns the bottom inset (sticky footer), so the panel's bottom padding is 0 by design.
 for(const side of ['left','right','top'] as const)expect.soft(geometry.padding[side],'panel padding').toBeGreaterThanOrEqual(16);expect.soft(geometry.ctaBottomInset,'CTA keeps a bottom inset inside the ticket').toBeGreaterThanOrEqual(8);
 if(width>=1024)expect.soft(geometry.input.left,'ticket column sits beside the question').toBeGreaterThanOrEqual(geometry.question.right);else expect.soft(geometry.input.top,'ticket follows the question in one column').toBeGreaterThanOrEqual(geometry.question.bottom);
 for(const field of [geometry.input,geometry.summary]){expect.soft(field.left,'field inner left').toBeCloseTo(geometry.inner.left,0);expect.soft(field.right,'field inner right').toBeCloseTo(geometry.inner.right,0);}
 // DS3.3 slanted CTA in the sticky footer: inside the inner edges and nearly full width (skew insets its box by a few px).
 expect.soft(geometry.cta.left,'CTA inside inner left').toBeGreaterThanOrEqual(geometry.inner.left-1);expect.soft(geometry.cta.right,'CTA inside inner right').toBeLessThanOrEqual(geometry.inner.right+1);expect.soft(geometry.cta.width,'CTA spans the ticket').toBeGreaterThanOrEqual(geometry.inner.right-geometry.inner.left-8);
 expect.soft(geometry.pairs.length).toBeGreaterThan(0);for(const pair of geometry.pairs){expect.soft(pair.term.top,'summary row aligned').toBeCloseTo(pair.value.top,0);expect.soft(pair.term.left).toBeCloseTo(geometry.inner.left,0);expect.soft(pair.value.right).toBeCloseTo(geometry.inner.right,0);}
 for(const value of Object.values(geometry.overflow))expect.soft(value,'no horizontal overflow').toBeLessThanOrEqual(1);
 expect(observed.errors).toEqual([]);expect(observed.external).toEqual([]);expect(await port(page,p=>p.prompts())).toBe(0);
});

for(const profile of ['reflow-320','text200-320','reduced-motion-320'] as const)test(`opened_details_exact_attribution_and_money (${profile})`,async({page},info)=>{
 const referrer='So11111111111111111111111111111111111111112';await page.setViewportSize({width:320,height:900});if(profile==='reduced-motion-320')await page.emulateMedia({reducedMotion:'reduce'});
 const observed=await openVisual(page,'/?referrer='+referrer);await settled(page);const panel=page.getByRole('region',{name:'Purchase',exact:true}),amount=panel.getByRole('textbox',{name:'Amount USDC',exact:true});await amount.fill('0.400001');const buy=panel.getByRole('button',{name:'Buy Team 1',exact:true});await expect(panel.getByRole('region',{name:'Purchase summary'})).toContainText('$0.400001');await expect(buy).toBeEnabled();
 const details=panel.locator('details'),toggle=details.locator('summary');await toggle.focus();await page.keyboard.press('Enter');await expect(details).toHaveAttribute('open','');const attribution=details.getByText('Referrer: '+referrer,{exact:true});await expect(attribution).toBeVisible();await expect(details.getByText('0.400001 USDC',{exact:true})).toBeVisible();
 if(profile==='text200-320'){
  const before=await textSamples(page);await page.evaluate(()=>document.documentElement.style.fontSize='200%');const after=await textSamples(page);
  expect(before.samples.length).toBeGreaterThan(0);expect(before.samples.some(s=>s.path.includes('DETAILS')&&s.text.includes(referrer))).toBe(true);expect(before.samples.some(s=>s.path.startsWith('control:')&&s.text==='0.400001')).toBe(true);expect(after.samples.map(s=>[s.path,s.text])).toEqual(before.samples.map(s=>[s.path,s.text]));for(let n=0;n<before.samples.length;n++)expect(after.samples[n]!.font/before.samples[n]!.font,before.samples[n]!.path).toBeCloseTo(2,6);
  for(const key of ['width','height','dpr','visualScale','zoom','bodyZoom','transform','bodyTransform'] as const)expect(after[key]).toBe(before[key]);await info.attach('opened-details-text-growth',{body:JSON.stringify({before,after}),contentType:'application/json'});
 }
 await attribution.scrollIntoViewIfNeeded();await expect(attribution).toBeInViewport();const layout=await attribution.evaluate(paragraph=>{const details=paragraph.closest('details')!,bounds=paragraph.getBoundingClientRect(),range=document.createRange();range.selectNodeContents(paragraph);return {paragraph:{client:paragraph.clientWidth,scroll:paragraph.scrollWidth,width:bounds.width},details:{client:details.clientWidth,scroll:details.scrollWidth},htmlOverflow:document.documentElement.scrollWidth-innerWidth,fragments:Array.from(range.getClientRects()).filter(rect=>rect.width>0&&rect.height>0).map(rect=>({left:rect.left-bounds.left,right:rect.right-bounds.left}))};});
 await info.attach('opened-details-address-layout',{body:JSON.stringify(layout),contentType:'application/json'});expect(layout.fragments.length).toBeGreaterThan(0);expect(layout.fragments.every(rect=>rect.left>=-1&&rect.right<=layout.paragraph.width+1)).toBe(true);expect(layout.paragraph.scroll-layout.paragraph.client).toBeLessThanOrEqual(1);expect(layout.details.scroll-layout.details.client).toBeLessThanOrEqual(1);expect(layout.htmlOverflow).toBeLessThanOrEqual(1);await snapshot(page,320,'details-'+profile,info);
 if(profile==='reduced-motion-320'){expect(await page.evaluate(()=>matchMedia('(prefers-reduced-motion: reduce)').matches)).toBe(true);const effects=await panel.locator('*').evaluateAll(elements=>elements.filter(el=>el.getClientRects().length>0).map(el=>{const style=getComputedStyle(el);return {animation:style.animationName,transition:style.transitionDuration,scroll:style.scrollBehavior};}));expect(effects.length).toBeGreaterThan(0);expect(effects.every(effect=>effect.animation.split(',').every(name=>name.trim()==='none')&&effect.transition.split(',').every(value=>parseFloat(value)===0)&&effect.scroll==='auto')).toBe(true);}
 await buy.scrollIntoViewIfNeeded();await expect(buy).toBeInViewport();await expect(buy).toBeEnabled();await toggle.scrollIntoViewIfNeeded();await toggle.focus();await page.keyboard.press('Enter');await expect(details).not.toHaveAttribute('open');await expect(toggle).toBeFocused();
 if(profile==='text200-320'){await amount.fill('0.0000001');await expect(panel.getByRole('alert')).toBeVisible();await expect(panel.getByRole('button',{name:/^Buy /})).toHaveCount(0);await amount.fill('0.400001');await expect(panel.getByRole('alert')).toHaveCount(0);await expect(buy).toBeEnabled();await expect(amount).toHaveValue('0.400001');expect(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth)).toBeLessThanOrEqual(1);await snapshot(page,320,'details-text200-corrected',info);
  await page.evaluate(()=>document.documentElement.style.fontSize='100%');await page.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Profile',exact:true}).click();const name=page.getByRole('textbox',{name:'Profile name',exact:true});await expect(name).toBeVisible();await name.fill('Scoped synthetic text200');const before=await textSamples(page);await page.evaluate(()=>document.documentElement.style.fontSize='200%');const after=await textSamples(page);expect(before.samples.some(s=>s.path.startsWith('control:')&&s.text==='Scoped synthetic text200')).toBe(true);expect(after.samples.map(s=>[s.path,s.text])).toEqual(before.samples.map(s=>[s.path,s.text]));for(let n=0;n<before.samples.length;n++)expect(after.samples[n]!.font/before.samples[n]!.font,before.samples[n]!.path).toBeCloseTo(2,6);for(const key of ['width','height','dpr','visualScale','zoom','bodyZoom','transform','bodyTransform'] as const)expect(after[key]).toBe(before[key]);await name.scrollIntoViewIfNeeded();await expect(name).toBeInViewport();await name.fill('Scoped synthetic text200');await expect(name).toHaveValue('Scoped synthetic text200');await info.attach('authenticated-profile-name-text-growth',{body:JSON.stringify({before,after}),contentType:'application/json'});await snapshot(page,320,'profile-name-text200',info);}
 expect(observed.errors).toEqual([]);expect(observed.external).toEqual([]);expect(await port(page,p=>p.prompts())).toBe(0);
});

test('ingress_accounting_balances_twelve_sequential_projection_ticks',async({page},info)=>{
 await openVisual(page);await settled(page);
 type Metrics=NonNullable<ReturnType<VisualPort['metrics']>>&{chain_inflight:number;chain_pending:boolean};
 const metrics=()=>port(page,p=>p.metrics() as Metrics|undefined);
 const idle=async()=>{await expect.poll(async()=>{const value=await metrics();return !!value&&value.depth===0&&value.bytes===0&&!value.barrier&&value.chain_inflight===0&&!value.chain_pending;}).toBe(true);};
 await idle();const before=(await metrics())!;
 for(let n=0;n<12;n++){await page.evaluate(n=>window.fp020Visual.tick([1,n%2]),n);await expect.poll(async()=>((await metrics())?.processed??0)-before.processed).toBe(n+1);await idle();}
 const after=(await metrics())!,delta=(key:keyof Pick<Metrics,'received'|'processed'|'accepted'|'overflow'|'dropped'|'refused'|'processedBytes'|'receivedBytes'|'acceptedBytes'|'published'>)=>after[key]-before[key];
 for(const key of ['received','processed','accepted'] as const)expect(delta(key),key).toBe(12);expect(delta('processed')).toBe(delta('received'));
 for(const key of ['overflow','dropped','refused'] as const)expect(delta(key),key).toBe(0);
 expect(delta('processedBytes')).toBe(delta('receivedBytes'));expect(delta('acceptedBytes')).toBeGreaterThan(0);expect(delta('published')).toBeGreaterThan(0);
 expect(after.depth).toBe(0);expect(after.bytes).toBe(0);expect(after.barrier).toBe(false);expect(after.chain_inflight).toBe(0);expect(after.chain_pending).toBe(false);
 await info.attach('sequential-ingress-accounting',{body:JSON.stringify({before,after}),contentType:'application/json'});expect(await port(page,p=>p.prompts())).toBe(0);
});

test('text200_ranking_and_voluntary_svg_controls_remain_usable',async({page},info)=>{
 await page.setViewportSize({width:320,height:900});const observed=await openVisual(page,'/leaderboard');const table=page.getByRole('table',{name:'Wallet leaderboard',exact:true});await expect(table).toBeVisible();await page.evaluate(()=>document.documentElement.style.fontSize='200%');
 const rankBy=page.getByRole('button',{name:'Rank by · Profit',exact:true});await rankBy.scrollIntoViewIfNeeded();await expect(rankBy).toBeInViewport();await rankBy.click();
 const roi=page.getByRole('radiogroup',{name:'Ranking metric',exact:true}).getByRole('radio',{name:/^ROI/});await expect(roi).toBeInViewport();await roi.click();
 await page.getByRole('button',{name:'Rank by · ROI',exact:true}).click();await expect(roi).toHaveAttribute('aria-checked','true');await page.keyboard.press('Escape');await expect(table).toBeVisible();await expect(table.locator('tbody tr')).not.toHaveCount(0);expect(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth)).toBeLessThanOrEqual(1);await snapshot(page,320,'ranking-roi-text200',info);
 await page.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Profile',exact:true}).click();await page.getByRole('tab',{name:'History',exact:true}).click();await expect(page.getByRole('table',{name:'Completed positions',exact:true})).toBeVisible();await page.getByRole('button',{name:'Share',exact:true}).click();const card=page.getByRole('region',{name:'Result card',exact:true});await expect(card.getByRole('img',{name:'Result card',exact:true})).toBeVisible();const pinned=card.getByRole('link',{name:'Market and referral link',exact:true}),target=await pinned.getAttribute('href');expect(target).toMatch(/^\/markets\/[a-f0-9]{64}\?referrer=/);
 const consent=card.getByRole('checkbox',{name:'I want to export this card',exact:true}),svg=card.getByRole('link',{name:'Download SVG',exact:true});await expect(svg).toHaveCount(0);await consent.check();await svg.scrollIntoViewIfNeeded();await expect(svg).toBeInViewport();await expect(svg).toHaveAttribute('download',/\.svg$/);const pending=page.waitForEvent('download');await svg.click();expect((await pending).suggestedFilename()).toMatch(/\.svg$/);await consent.uncheck();await expect(svg).toHaveCount(0);await expect(pinned).toBeVisible();await expect(pinned).toHaveAttribute('href',target!);expect(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth)).toBeLessThanOrEqual(1);await snapshot(page,320,'share-svg-text200',info);
 expect(observed.errors).toEqual([]);expect(observed.external).toEqual([]);expect(await port(page,p=>p.prompts())).toBe(0);
});


test('layout_adjacent_cards_form_compact_desktop_list',async({page},info)=>{
 // FP-060 step 3 (DS3.5): "Markets in this match" are compact rows (every market of the match, the viewed one marked) beside the ticket column.
 await page.setViewportSize({width:1440,height:900});const observed=await openVisual(page);await settled(page);await quoteVisual(page);
 const geometry=await page.locator('.hub-markets').evaluate(container=>{
  const section=container.querySelector<HTMLElement>('.market-in-match')!,cards=Array.from(section.querySelectorAll<HTMLElement>('.ds35-mm-row, article.market-row')),list=cards[0]?.parentElement??section;
  const box=(el:Element)=>{const r=el.getBoundingClientRect();return {left:r.left,right:r.right,top:r.top,bottom:r.bottom,width:r.width,height:r.height};},bounds=cards.map(box),gap=parseFloat(getComputedStyle(list).rowGap);
  return {cards:bounds,questions:cards.map(card=>card.textContent?.trim()??''),links:Array.from(section.querySelectorAll('a[href^="/markets/"]'),a=>a.getAttribute('href')),gap,panel:box(container.querySelector('.market-area-side')!),adjacentGaps:bounds.slice(1).map((card,index)=>card.top-bounds[index]!.bottom),overflow:document.documentElement.scrollWidth-innerWidth};
 });
 await info.attach('compact-desktop-list-geometry',{body:JSON.stringify(geometry,null,2),contentType:'application/json'});await snapshot(page,1440,'compact-market-list',info);
 expect(geometry.cards.length).toBeGreaterThan(0);expect(geometry.questions.every(question=>!!question)).toBe(true);
 const others=nativeProjection.markets.slice(1).map((market:{market_id:string})=>'/markets/'+market.market_id);for(const href of others)expect(geometry.links.some(link=>link?.startsWith(href))).toBe(true);
 expect(Number.isFinite(geometry.gap)).toBe(true);expect(geometry.adjacentGaps).toHaveLength(Math.max(0,geometry.cards.length-1));
 for(const card of geometry.cards){expect(card.width).toBeGreaterThan(0);expect(card.height).toBeGreaterThan(0);expect(card.right,'cards stay left of the ticket column').toBeLessThanOrEqual(geometry.panel.left);}
 for(const gap of geometry.adjacentGaps){expect.soft(gap,'market cards do not overlap').toBeGreaterThanOrEqual(0);expect.soft(gap,'adjacent market cards use the configured list gap').toBeLessThanOrEqual(geometry.gap+1);}
 expect(geometry.overflow).toBeLessThanOrEqual(1);
 expect(observed.errors).toEqual([]);expect(observed.external).toEqual([]);expect(await port(page,p=>p.prompts())).toBe(0);
});


// Three narrow fixture contracts, independent of the operator-only walkthrough.
import {verifyNativeTerms,validateJournalRecord} from '@flashpoint/client';
const recordingSeed=JSON.parse(readFileSync(new URL('./fixtures/fp020-public.json',import.meta.url),'utf8'));
const publicEqualizer='ecb5a86bed0683c69acebb42d078d7285dffbbc09a31187709aa1a5cd59a0714';
async function openRecordingFixture(page:Page,tamper=false){
 const errors:string[]=[],external:string[]=[];
 page.on('pageerror',error=>errors.push(error.message));
 page.on('request',request=>{if(!['127.0.0.1','localhost'].includes(new URL(request.url()).hostname))external.push(request.url());});
 const body=`import {mount} from '/e2e/fixtures/fp020-social.tsx';
 const seed=${JSON.stringify(recordingSeed)};
 ${tamper?"seed.fixture_id='91';seed.markets.forEach(row=>row.original_terms.fixture_id='91');":''}
 await mount({rest:true,seed,interactiveSimulation:true});`;
 await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body}));
 await page.goto('/markets/'+publicEqualizer+'?o=0');
 await expect(page.getByText('Local test harness',{exact:true})).toBeVisible();
 return {errors,external};
}
const recordingJournal=async(page:Page)=>(await page.evaluate(()=>window.fp020Visual.journal())).map(validateJournalRecord);
test('recording_fixture_public_identity_tamper_refused_without_prompt',async({page,context},info)=>{
 await page.setViewportSize({width:1440,height:900});const observed=await openRecordingFixture(page);
 await expect(page.getByRole('heading',{name:'Will Argentina equalize before full-time?',exact:true}).first()).toBeVisible();
 await expect(page.getByLabel('Current minute',{exact:true})).toHaveText('55′');
 // DS3.5 (FP-060 step 3): every seed market of the match is one 'In this match' row; the selected one is marked as viewed.
 await expect(page.locator('.ds35-mm-row')).toHaveCount(recordingSeed.markets.length);await expect(page.locator('.ds35-mm-row[aria-current="true"] a.ds35-mm-q')).toHaveAttribute('href','/markets/'+publicEqualizer);
 await expect(page.getByText('MODEL · Scripted score, clock and settlement; metadata simulation only.',{exact:true})).toBeVisible();
 const accepted=await Promise.all(recordingSeed.markets.map((row:Parameters<typeof verifyNativeTerms>[0])=>verifyNativeTerms(row)));let rejected=0;for(const row of recordingSeed.markets){const bad=structuredClone(row);bad.original_terms.fixture_id='91';try{await verifyNativeTerms(bad);}catch{rejected++;}}
 expect({accepted:accepted.map(row=>({marketId:row.marketId,termsHash:row.termsHash})),rejected}).toEqual({accepted:[
  {marketId:publicEqualizer,termsHash:'f6e5784f7d881e322be7a687776aa2dfc4a59eba8a7dc482a25dc166f360b3f2'},
  {marketId:'a4058abc1789a0694e51aec1e6171fb594721c004967ecc516903a78361180ae',termsHash:'741329c0e4d68b3404c055d67b69944759ae2b26aa5d61411c208265f07ec70e'}],rejected:2});
 const directory=resolve(import.meta.dirname,'../../../.local/fp020/u15-recording-r1/screens');mkdirSync(directory,{recursive:true});const path=resolve(directory,'public-seed-hub.png');await page.screenshot({path,fullPage:true});await info.attach('public-seed-hub',{path,contentType:'image/png'});
 expect(await port(page,p=>p.prompts())).toBe(0);expect(await recordingJournal(page)).toEqual([]);
 const invalid=await context.newPage();const refused=await openRecordingFixture(invalid,true);
 await expect(invalid.getByRole('alert').filter({hasText:"Can't load markets right now. Your activity is kept."})).toBeVisible();
 await expect(invalid.getByText('Terms or current chain data are unverified',{exact:true})).toHaveCount(1);
 await expect(invalid.locator('button:enabled').filter({hasText:/^Buy /})).toHaveCount(0);
 await expect(invalid.getByRole('dialog',{name:'Simulated wallet request',exact:true})).toHaveCount(0);
 expect(await port(invalid,p=>p.prompts())).toBe(0);expect(await recordingJournal(invalid)).toEqual([]);
 expect(observed.errors).toEqual([]);expect(refused.errors).toEqual([]);expect(observed.external).toEqual([]);expect(refused.external).toEqual([]);
});
test('recording_fixture_buy_requires_explicit_confirmation_and_cancel_has_no_completion',async({page})=>{
 const observed=await openRecordingFixture(page);const panel=page.getByRole('region',{name:'Purchase',exact:true});
 await panel.getByRole('textbox',{name:'Amount USDC',exact:true}).fill('10');const buy=panel.getByRole('button',{name:'Buy Yes',exact:true});await expect(buy).toBeEnabled();await expect(panel.getByRole('region',{name:'Purchase summary',exact:true})).toContainText('$10');
 const summary=await panel.getByRole('region',{name:'Purchase summary',exact:true}).innerText();const buyElement=await buy.elementHandle();expect(buyElement).not.toBeNull();await buy.click();
 const dialog=page.getByRole('dialog',{name:'Simulated wallet request',exact:true});await expect(dialog).toBeVisible();await expect(dialog).toContainText('Simulated purchase');
 expect(await port(page,p=>p.prompts())).toBe(1);expect(await recordingJournal(page)).toEqual([]);expect(await buyElement!.evaluate(button=>(button as HTMLButtonElement).disabled)).toBe(true);
 await dialog.getByRole('button',{name:'Cancel',exact:true}).click();await expect(dialog).toHaveCount(0);await expect(page.getByTestId('activity-toast')).toHaveCount(0);expect(await recordingJournal(page)).toEqual([]);
 await expect(buy).toBeEnabled();expect(await panel.getByRole('region',{name:'Purchase summary',exact:true}).innerText()).toBe(summary);
 await buy.click();await expect(dialog).toBeVisible();expect(await port(page,p=>p.prompts())).toBe(2);
 await dialog.getByRole('button',{name:'Confirm simulation',exact:true}).click();await expect(dialog).toHaveCount(0);
 await expect(page.getByTestId('activity-toast').filter({hasText:'Confirmed'})).toBeVisible();
 const rows=await recordingJournal(page);expect(rows).toHaveLength(1);expect(rows[0]).toMatchObject({scope:'buy-'+wallet+'-'+publicEqualizer,payer:wallet,genesisHash:wallet,state:'finalized'});expect(rows[0]!.reviewFingerprint).toMatch(/^[a-f0-9]{64}$/);expect(rows[0]!.messageSha256).toBe(rows[0]!.reviewFingerprint);
 await expect(page.getByRole('region',{name:'Claim funds',exact:true})).toHaveCount(0);await expect(page.getByLabel('Purchase market status')).toHaveText('Open');expect(await port(page,p=>p.prompts())).toBe(2);expect(observed.errors).toEqual([]);expect(observed.external).toEqual([]);
});
test('recording_fixture_isolated_claim_uses_existing_review_and_explicit_confirmation',async({page})=>{
 const observed=await openRecordingFixture(page);await expect(page.getByRole('radio',{name:'Yes',exact:true})).toBeVisible();
 expect(await recordingJournal(page)).toEqual([]);await page.evaluate(()=>window.fp020Visual.claims('win'));
 await page.getByRole('button',{name:'Check your payout',exact:true}).click();await expect(page.getByText('You won $15',{exact:true})).toBeVisible();
 await page.getByRole('button',{name:'Review claim',exact:true}).click();const review=page.getByRole('dialog',{name:'Claim review',exact:true});await expect(review).toBeVisible();
 const sign=review.getByRole('button',{name:'Sign claim',exact:true});const signElement=await sign.elementHandle();expect(signElement).not.toBeNull();await sign.click();const dialog=page.getByRole('dialog',{name:'Simulated wallet request',exact:true});await expect(dialog).toBeVisible();await expect(dialog).toContainText('Simulated claim');
 expect(await signElement!.evaluate(button=>(button as HTMLButtonElement).disabled)).toBe(true);expect(await port(page,p=>p.prompts())).toBe(1);expect(await recordingJournal(page)).toEqual([]);
 await dialog.getByRole('button',{name:'Confirm simulation',exact:true}).click();await expect(dialog).toHaveCount(0);await expect(review).toHaveCount(0);
 await expect(page.getByText('Simulated claim complete',{exact:true})).toBeVisible();
 const rows=await recordingJournal(page);expect(rows).toHaveLength(1);expect(rows[0]).toMatchObject({scope:'model-claim-'+publicEqualizer,payer:wallet,genesisHash:wallet,state:'finalized'});expect(rows[0]!.messageSha256).toBe(rows[0]!.reviewFingerprint);
 await page.getByRole('button',{name:'Check your payout',exact:true}).click();await expect(page.getByRole('button',{name:'Review claim',exact:true})).toHaveCount(0);expect(await port(page,p=>p.prompts())).toBe(1);expect(await recordingJournal(page)).toHaveLength(1);expect(observed.errors).toEqual([]);expect(observed.external).toEqual([]);
});
