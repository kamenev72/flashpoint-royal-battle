import {test,expect,chromium,type Page,type TestInfo} from '@playwright/test';
import {createHash} from 'node:crypto';
import {mkdirSync,mkdtempSync,readFileSync,writeFileSync,rmSync} from 'node:fs';
import {resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

// Actual Chromium and shipped components over public synthetic DTOs. No native
// host, SBF, source admission, wallet outcome or devnet readiness is established.
test.use({trace:'off',screenshot:'off',video:'off',actionTimeout:5_000});
const root=fileURLToPath(new URL('../../../',import.meta.url));
const scenario=JSON.parse(readFileSync(resolve(root,'research/fp005/scenario-map.json'),'utf8'));
const catalogue=JSON.parse(readFileSync(resolve(root,'research/fp005/catalog.json'),'utf8'));
const nativeTerms=JSON.parse(readFileSync(resolve(root,'clients/ts/tests/fixtures/market-projection.json'),'utf8')).markets[0];
const origin='http://127.0.0.1:4173';
const evidence=resolve(root,'.local/fp005/browser-story');
const runId='b-semantic-'+Date.now();
const sha=(bytes:string|Uint8Array)=>createHash('sha256').update(bytes).digest('hex');
const states=new Map<Page,{errors:string[];remote:string[]}>();
const images:{path:string;sha256:string;bytes:number}[]=[];

/** Resolve package URLs through the real Vite transform without another entry
 * file or copied package implementation. Only the browser test entry is routed. */
function publicImport(source:string,binding:string|RegExp,path:string,named?:string):string{
 const imports=[...source.matchAll(/import\s+([^;]+?)\s+from\s+["']([^"']+)["']/g)];
 const matches=imports.filter(row=>typeof binding==='string'?row[1]!.trim()===binding:binding.test(row[1]!));
 if(matches.length!==1)throw Error('Vite public module anchor missing: '+path);
 if(named){
  const clause=matches[0]![1]!.trim().match(/^\{([\s\S]*)\}$/);
  const anchors=clause?.[1]!.split(',').map(value=>value.trim()).filter(value=>new RegExp('\\b'+named+'\\b').test(value));
  if(anchors?.length!==1||anchors[0]!==named)throw Error('Vite public module binding refused: '+named);
 }
 const supplied=matches[0]![2]!,url=new URL(supplied,origin);
 if(!supplied.startsWith('/')||supplied.startsWith('//')||url.origin!==origin||
  url.protocol!=='http:'||url.username||url.password||url.hash||url.pathname!==path||supplied!==path+url.search||
  (path.startsWith('/node_modules/')?!/^\?v=[a-f0-9]+$/.test(url.search):url.search!==''))
  throw Error('Vite public module URL refused: '+path);
 return supplied;
}
async function packageUrls(main:string,load:(url:string)=>Promise<string>):Promise<Record<string,string>>{
 const cjsAlias=(name:'React'|'createRoot')=>{
  const projection=name==='React'?'':'\\["createRoot"\\]';
  const matches=[...main.matchAll(new RegExp('\\bconst '+name+' = ([\\w$]+)'+projection+';','g'))];
  if(matches.length!==1)throw Error('Vite CJS projection anchor missing: '+name);
  return matches[0]![1]!;
 };
 const urls={
  react:publicImport(main,cjsAlias('React'),'/node_modules/.vite/deps/react.js'),
  root:publicImport(main,cjsAlias('createRoot'),'/node_modules/.vite/deps/react-dom_client.js'),
  query:publicImport(main,/\bQueryClientProvider\b/,'/node_modules/.vite/deps/@tanstack_react-query.js','QueryClientProvider'),
 };
 const host=await load(publicImport(main,/\bProductionHost\b/,'/src/runtime/production-host.tsx','ProductionHost'));
 return {...urls,sdk:publicImport(host,/\breadEndpoint\b/,'/@fs'+resolve(root,'clients/ts/dist/src/index.js'),'readEndpoint')};
}
function chromeExecutable(platform:string):string{
 if(platform==='darwin')return '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
 if(platform==='linux')return '/opt/google/chrome/google-chrome';
 throw Error('Unsupported full Chrome platform');
}
function entry(urls:Record<string,string>):string{return `
 import React from ${JSON.stringify(urls.react)};
 import ReactDOMClient from ${JSON.stringify(urls.root)};
 import {QueryClient,QueryClientProvider} from ${JSON.stringify(urls.query)};
 import {readShareCard,canonicalQuestionKey} from ${JSON.stringify(urls.sdk)};
 import {App} from '/src/app.tsx';
 import {ShareCard} from '/src/social/share-card.tsx';
 import {captureCatalogue,captureScenarioMap,capturedDemoModel} from '/src/demo/model.ts';
 import {nativeProjection,simulatedChain,simulatedQuote} from '/tests/fixtures/synthetic-wallet.ts';
 import {operationFixture} from '/tests/fixtures/operations.ts';
 import {socialFixture,ENDPOINT,WALLET,MARKET_ID} from '/tests/fixtures/social.ts';
 import '/src/styles/app.css';import '/src/social/social.css';
 const h=React.createElement,client=new QueryClient({defaultOptions:{queries:{retry:false,refetchOnWindowFocus:false}}});
 const records=[operationFixture('signed',true)],originalRecord=JSON.stringify(records);
 let held=false,release=null,quotes=0,signs=0,invalidations=0,quotedMarket=null;
 let quotedTerms=null,quotedReview=null,quoteFingerprint=null,preparedFingerprint=null;
 const runtime={invalidate:()=>{invalidations++;},getChain:async terms=>simulatedChain(terms),
  quote:async(draft,chain)=>{quotes++;quotedMarket=chain.terms.marketId;const answer=simulatedQuote(draft,chain);
   quotedTerms=JSON.stringify(chain.terms);quotedReview=JSON.stringify(answer.review,(_key,value)=>typeof value==='bigint'?String(value):value);
   quoteFingerprint=answer.review.fingerprint;preparedFingerprint=answer.prepared.reviewFingerprint;
   if(held)await new Promise(ok=>{release=ok;});return answer;},
  submit:async()=>{signs++;throw Error('Synthetic browser fixture never signs');},list:async()=>records,track:async()=>{}};
 const nativeCatalogue=nativeProjection.markets.map(({market_id,question_key,terms_hash,original_terms})=>({market_id,question_key,terms_hash,original_terms}));
 const mounted=ReactDOMClient.createRoot(document.getElementById('root'));
 let receipt=null,savedReceipt=null,mode='local-rehearsal';
 const render=()=>mounted.render(h(QueryClientProvider,{client},h('p',{'data-testid':'evidence-class'},'Simulated browser mechanism · actual SBF/source/devnet n=0'),
  h(App,{endpoint:null,catalogue:nativeCatalogue,runtime,experience:true}),
  receipt&&h('div',{className:'social-view app-shell'},h(ShareCard,{metadata:receipt,link:receipt.referrer_target,demoMode:mode}))));
 globalThis.story=Object.freeze({
  state:()=>({quotes,signs,invalidations,quotedMarket,quotedTerms,quotedReview,quoteFingerprint,preparedFingerprint,
   journal:JSON.stringify(records),originalRecord,currentMarket:nativeCatalogue[0].market_id,originalFullTerms:JSON.stringify(nativeCatalogue[0].original_terms)}),
  hold:()=>{held=true;},release:()=>{held=false;release?.();release=null;},
  async receipt(profit='1000000',kind='equalizer',displayMode='local-rehearsal',escaped=false,selected='0',winner='0'){
   const f=await socialFixture(),questionKey=await canonicalQuestionKey({version:1,side:2,period:2,predicate:0,cutoff:0});
   f.setCard(card=>({...card,metadata:{...card.metadata,
    title:escaped?'<script>alert("one")</script> & <svg onload="bad">':card.metadata.title,
    description:escaped?'</desc><script>two</script>':card.metadata.description,
    open_positions:[],
    position:{...card.metadata.position,profit,roi:{numerator:profit,denominator:'1000000'}},
    position_context:kind==='neutral'?null:{kind:'equalizer',wallet:WALLET,market:f.market,market_id:MARKET_ID,
     period:'7d',source_id:'7',fixture_id:'88',status:'resolved',k:'2',template_id:'1',template_version:'1',
     question_key:questionKey,equalizer_side:'2',equalizer_period:'2',selected_outcome:selected,winning_outcome:winner}}}));
   receipt=(await readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch})).metadata;
   // Taint only the renderer input after SDK admission: foreign positions are not an accepted Share wire.
   if(escaped)receipt={...receipt,open_positions:[{...f.open,gross:'123456789'}]};
   savedReceipt=receipt;mode=displayMode;render();return {snapshot:receipt.snapshot_id,market:receipt.market_id,consent:receipt.profile_version};
  },
  displayMode:value=>{mode=value;render();},
  clear:()=>{receipt=null;render();},
  restore:()=>{receipt=savedReceipt;render();},
  captured:()=>({normal:capturedDemoModel.scenario.normal_paths,broken:capturedDemoModel.scenario.broken_branches,catalogue:capturedDemoModel.catalogue}),
  controls:()=>{
   const old=structuredClone(capturedDemoModel.catalogue);old.items[0].date='2025-12-31';
   let oldRefused=false;try{captureCatalogue(old);}catch{oldRefused=true;}
   const rejected=[];for(const field of ['size','quote_asof','currency','settlement_period','revision']){
    const changed=structuredClone(capturedDemoModel.scenario);changed.external[field]='changed';
    try{captureScenarioMap(changed);}catch{rejected.push(field);}
   }return {oldRefused,rejected};
  }
 });render();
 `;}
async function open(page:Page):Promise<void>{
 const state={errors:[] as string[],remote:[] as string[]};states.set(page,state);
 page.on('pageerror',error=>state.errors.push(error.message));
 await page.route('**/*',async route=>{
  const url=new URL(route.request().url());
  if(url.hostname!=='127.0.0.1'&&url.hostname!=='localhost'&&url.hostname!=='[::1]'){
   state.remote.push(url.origin+url.pathname);await route.abort('blockedbyclient');return;
  }await route.continue();
 });
 const response=await page.request.get(origin+'/src/main.tsx');expect(response.ok()).toBe(true);
 const urls=await packageUrls(await response.text(),async path=>{
  const host=await page.request.get(origin+path);expect(host.ok()).toBe(true);return host.text();
 });
 await page.route(url=>url.pathname==='/fp005-story-entry.js',route=>route.fulfill({contentType:'application/javascript',body:entry(urls)}));
 await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:'import "/fp005-story-entry.js";'}));
 await page.goto('/');await page.waitForFunction(()=>typeof (globalThis as any).story?.state==='function');
 await expect(page.getByRole('region',{name:'Purchase',exact:true}).getByRole('textbox',{name:'Amount USDC',exact:true})).toBeEnabled();
 await expect(page.getByRole('button',{name:'Trade settings',exact:true})).toBeEnabled();
 await expect(page.getByTestId('evidence-class')).toHaveText('Simulated browser mechanism · actual SBF/source/devnet n=0');
}
/** Inspect the actual captured summary and exact Details without invoking Buy. */
async function reviewControls(page:Page):Promise<void>{
 const purchase=page.getByRole('region',{name:'Purchase',exact:true});
 const buy=purchase.getByRole('button',{name:'Buy Team 1',exact:true});
 await expect(buy).toBeEnabled();
 const before=await page.evaluate(()=>(globalThis as any).story.state());
 expect(before.quoteFingerprint).toMatch(/^[0-9a-f]{64}$/);expect(before.preparedFingerprint).toBe(before.quoteFingerprint);
 const captured=JSON.parse(before.quotedReview),terms=JSON.parse(before.quotedTerms);
 expect(captured.fingerprint).toBe(before.quoteFingerprint);expect(captured.terms).toBe(terms.termsHash);
 expect(before.originalFullTerms).toBe(JSON.stringify(nativeTerms.original_terms));
 const summary=purchase.getByRole('region',{name:'Purchase summary',exact:true});await expect(summary).toBeVisible();
 const summaryValues=await summary.evaluate(element=>Object.fromEntries([...element.querySelectorAll('dt')].map(dt=>[dt.textContent,dt.nextElementSibling!.textContent])));
 expect(summaryValues).toMatchObject({'You pay':'$0.400001','Fee':'$0.004001'});
 await expect(purchase.getByRole('button',{name:'Max slippage 10 %',exact:true})).toBeVisible();
 const details=purchase.locator('details').filter({has:page.locator('summary').filter({hasText:/^Transaction details$/})});
 if(!await details.evaluate(element=>(element as HTMLDetailsElement).open))await details.locator('summary').click();
 await expect(details.getByText(captured.question,{exact:true})).toBeVisible();
 await expect(details.getByText('Outcome: '+captured.outcomeLabel,{exact:true})).toBeVisible();
 const exact=await details.evaluate(element=>Object.fromEntries([...element.querySelectorAll('dt')].map(dt=>[dt.textContent,dt.nextElementSibling!.textContent])));
 expect(exact).toMatchObject({'Amount':'0.400001 USDC','Fee':'0.004001 USDC','Net purchase':'0.396000 USDC',
  'Quoted tokens':'1000 tokens','Minimum tokens':'975.781955236953990606707520782947540283203125 tokens','Tolerance':'1000 bps',
  'Network fee':'0.000005000 SOL','Rent':'0.000000000 SOL','Total SOL':'0.000005000 SOL','SOL cap for this purchase':'0.000005000 SOL','Payer balance':'0.000100000 SOL',
  'Wallet':captured.wallet,'Network':captured.network,'Mint':captured.mint,'Terms':captured.terms,'As of':'As of '+captured.asOf});
 await buy.scrollIntoViewIfNeeded();await expect(buy).toBeVisible();
 const settings=purchase.getByRole('button',{name:'Trade settings',exact:true});
 await settings.focus();await page.keyboard.press('Enter');const dialog=page.getByRole('dialog',{name:'Trade settings',exact:true});
 await expect(dialog).toBeVisible();await dialog.getByRole('textbox',{name:'Custom max slippage (%)',exact:true}).scrollIntoViewIfNeeded();
 await expect(dialog.getByRole('textbox',{name:'Custom max slippage (%)',exact:true})).toHaveValue('10');
 for(let count=0;count<5;count++){await page.keyboard.press('Tab');expect(await dialog.evaluate(element=>element.contains(document.activeElement))).toBe(true);}
 await page.keyboard.press('Escape');await expect(dialog).toHaveCount(0);await expect(settings).toBeFocused();await expect(buy).toBeEnabled();
 const after=await page.evaluate(()=>(globalThis as any).story.state());
 expect(after).toEqual(before);expect(after.signs).toBe(0);expect(after.journal).toBe(after.originalRecord);
}
async function picture(page:Page,info:TestInfo,name:string):Promise<void>{
 mkdirSync(evidence,{recursive:true});const path=resolve(evidence,runId+'-'+name+'.png');
 const bytes=await page.screenshot({path,fullPage:true});
 const pin={path,sha256:sha(bytes),bytes:bytes.length};images.push(pin);
 await info.attach(name,{body:bytes,contentType:'image/png'});
}
async function noOverflow(page:Page):Promise<void>{
 const bounds=await page.evaluate(()=>({viewport:innerWidth,document:document.documentElement.scrollWidth,
  body:document.body.scrollWidth,clipping:getComputedStyle(document.body).overflowX,
  offending:[...document.querySelectorAll('.purchase-slot,.trade-summary,.demo-match-picker,.demo-scenario-map,.scenario-paths,.shell-activity,.activity-drawer,.social-share,.social-share img')]
   .filter(element=>{const rect=element.getBoundingClientRect();return rect.left< -1||rect.right>innerWidth+1;})
   .map(element=>({tag:element.tagName,class:element.className,width:element.getBoundingClientRect().width}))}));
 expect(bounds.clipping,'body clipping must not conceal reflow').not.toBe('hidden');
 expect(bounds.document,'document horizontal reflow').toBeLessThanOrEqual(bounds.viewport+1);
 expect(bounds.body,'body horizontal reflow').toBeLessThanOrEqual(bounds.viewport+1);
 expect(bounds.offending,'map, picker and receipt remain within viewport').toEqual([]);
}
test.afterEach(async({page},info)=>{
 const state=states.get(page);if(!state)return;
 if(info.status!==info.expectedStatus)await picture(page,info,'RED-'+info.testId.replace(/[^a-zA-Z0-9-]/g,'_'));
 await page.goto('about:blank');expect(state.errors,'actual component JavaScript errors').toEqual([]);
 expect(state.remote,'no automatic external provider call').toEqual([]);states.delete(page);
});
test.afterAll(()=>{
 mkdirSync(evidence,{recursive:true});
 const paths=['apps/web/e2e/demo-story.spec.ts','apps/web/src/app.tsx','apps/web/src/demo/model.ts','apps/web/src/demo/match-picker.tsx','apps/web/src/demo/scenario-map.tsx','apps/web/src/social/share-card.tsx','apps/web/public/memes/comeback.svg','research/fp005/catalog.json','research/fp005/scenario-map.json','research/fp005/assets.json',
  'apps/web/src/purchases/trade-panel.tsx','apps/web/src/purchases/trade-settings.tsx','apps/web/src/flows/purchase-flow.ts','apps/web/src/operations/activity.tsx','apps/web/src/operations/operation-list.tsx','apps/web/src/components/ui/dialog.tsx','apps/web/tests/fixtures/synthetic-wallet.ts','clients/ts/tests/fixtures/market-projection.json'];
 writeFileSync(resolve(evidence,runId+'-images.json'),JSON.stringify({schema:'flashpoint.fp005.browser-story/v1',run_id:runId,evidence_class:'simulated',actual_sbf_n:0,actual_source_n:0,actual_devnet_n:0,
  text_resize:{mechanism:'root-font-size',scale:2,native_browser_zoom:false,exported_svg_text_growth:false},
  source_sha256:Object.fromEntries(paths.map(path=>[path,sha(readFileSync(resolve(root,path)))])),images},null,2)+'\n');
});

test('our market precedes external context, four model paths and eleven broken branches stay bounded',async({page})=>{
 await open(page);
 const map=page.getByRole('region',{name:'Scenario map'}),purchase=page.getByRole('region',{name:'Purchase',exact:true});
 expect(await purchase.evaluate(element=>Boolean(element.compareDocumentPosition(document.querySelector('.demo-scenario-map')!)&Node.DOCUMENT_POSITION_FOLLOWING))).toBe(true);
 expect(await page.locator('.purchase-slot,.demo-match-picker,.demo-scenario-map,.shell-activity').evaluateAll(elements=>elements.map(element=>element.classList.contains('purchase-slot')?'purchase':element.classList.contains('demo-match-picker')?'preview':element.classList.contains('demo-scenario-map')?'model':'activity'))).toEqual(['purchase','preview','model','activity']);
 await expect(map.getByText('Model · n=4',{exact:true})).toBeVisible();
 const table=map.getByRole('table',{name:'Four model paths'});await expect(table.getByRole('row')).toHaveCount(5);
 for(const path of scenario.normal_paths){const row=table.getByRole('row').filter({hasText:path.id.replaceAll('_',' ')});await expect(row.getByRole('cell')).toHaveCount(3);expect((await row.getByRole('cell').allTextContents()).slice(-2)).toEqual([path.F,path.E]);}
 await map.getByText('Limits and broken paths (11)',{exact:true}).click();await expect(map.getByRole('listitem')).toHaveCount(11);
 for(const branch of scenario.broken_branches)await expect(map.getByText(branch.implication,{exact:true})).toBeVisible();
 const external=map.getByRole('region',{name:'External context'});
 for(const label of ['Executable quote','Depth','Fill','Currency / FX','Size','Quote as of'])expect(await external.locator('dt').filter({hasText:new RegExp('^'+label.replace(/[.*+?^${}()|[\]\\]/g,'\\$&')+'$')}).evaluate(element=>element.nextElementSibling!.textContent)).toBe('UNKNOWN');
 await expect(map.getByRole('status',{name:'Cross-market coverage'})).toContainText('unavailable');
 await expect(map).toContainText('No combined actual PnL');
 const link=external.getByRole('link',{name:'Open Polymarket source'});await expect(link).toHaveAttribute('href',scenario.external.source_url);
 await expect(link).toHaveAttribute('rel','noopener noreferrer');await expect(link).toHaveAttribute('referrerpolicy','no-referrer');expect(await link.getAttribute('target')).toBeNull();
 expect(await page.evaluate(()=>(globalThis as any).story.controls())).toEqual({oldRefused:true,rejected:['size','quote_asof','currency','settlement_period','revision']});
});
for(const phase of ['quote pending','review ready'])test('catalogue preview preserves original market and signed UNKNOWN with '+phase,async({page})=>{
 await open(page);const purchase=page.getByRole('region',{name:'Purchase',exact:true}),amount=purchase.getByRole('textbox',{name:'Amount USDC',exact:true});
 const before=await page.evaluate(()=>(globalThis as any).story.state());
 if(phase==='quote pending')await page.evaluate(()=>(globalThis as any).story.hold());
 await amount.fill('0.400001');await page.waitForFunction(()=>(globalThis as any).story.state().quotes===1);
 const buy=purchase.getByRole('button',{name:'Buy Team 1',exact:true});
 if(phase==='review ready')await expect(buy).toBeEnabled();
 else {await expect(purchase.getByRole('region',{name:'Purchase summary',exact:true})).toHaveCount(0);await expect(buy).toHaveCount(0);}
 const atQuote=await page.evaluate(()=>(globalThis as any).story.state());
 await page.getByRole('combobox',{name:'Reconstruction preview'}).selectOption(catalogue.items[0]!.match_id);
 await expect(page.getByText('Reconstruction · source 7 · model timing')).toBeVisible();await expect(amount).toHaveValue('0.400001');
 if(phase==='quote pending')await page.evaluate(()=>(globalThis as any).story.release());
 await expect(buy).toBeEnabled();await expect(purchase.getByRole('region',{name:'Purchase summary',exact:true})).toBeVisible();
 const after=await page.evaluate(()=>(globalThis as any).story.state());
 expect(after.journal).toBe(before.originalRecord);expect(after.currentMarket).toBe(before.currentMarket);expect(after.quotedMarket).toBe(before.currentMarket);expect(after.quotes).toBe(1);expect(after.signs).toBe(0);expect(after.invalidations).toBe(atQuote.invalidations);
 expect(after.originalFullTerms).toBe(before.originalFullTerms);expect(after.originalFullTerms).toBe(JSON.stringify(nativeTerms.original_terms));
 expect(after.quotedTerms).toBe(atQuote.quotedTerms);expect(after.quotedReview).toBe(atQuote.quotedReview);
 expect(after.quoteFingerprint).toBe(atQuote.quoteFingerprint);expect(after.preparedFingerprint).toBe(after.quoteFingerprint);
 await page.getByRole('region',{name:'Activity',exact:true}).getByRole('button',{name:'Activity',exact:true}).click();
 const activity=page.getByRole('dialog',{name:'Activity',exact:true}),operations=activity.getByRole('region',{name:'Operations',exact:true});
 await operations.getByText('Transaction details',{exact:true}).click();await expect(operations.getByLabel('State',{exact:true})).toHaveText('UNKNOWN');
 await expect(operations.getByText('Operation synthetic-operation',{exact:true})).toBeVisible();
 await activity.getByRole('button',{name:'Close',exact:true}).click();await expect(activity).toHaveCount(0);
 await reviewControls(page);
});

for(const [profit,kind,caption,exact] of [
 ['1000000','equalizer','Called the equalizer.','1.000000 tUSDC · local rehearsal'],
 ['0','equalizer','Right call. Broke even.','0.000000 tUSDC · local rehearsal'],
 ['-999999','equalizer','Right call. Expensive entry.','-0.999999 tUSDC · local rehearsal'],
 ['999999999','neutral','Result receipt','999.999999 tUSDC · local rehearsal'],
])test('SDK-admitted receipt has honest caption and exact amounts: '+caption,async({page},info)=>{
 await page.setViewportSize({width:360,height:800});await open(page);
 const pins=await page.evaluate(([profit,kind])=>(globalThis as any).story.receipt(profit,kind),[profit,kind]);
 const card=page.getByRole('region',{name:'Result card'});await expect(card.getByText(caption,{exact:true})).toBeVisible();
 const image=card.getByRole('img',{name:'Result card'});const svg=decodeURIComponent((await image.getAttribute('src'))!.split(',').slice(1).join(','));
 expect(svg).toContain(exact);expect(svg).toContain('2.000000 tUSDC · local rehearsal');expect(svg).toContain('Payout entitlement');expect(svg).toContain('Already paid');expect(svg).toContain('Claimable');
 expect(svg).toContain('Network: Unavailable');expect(svg).toContain('Rent: Unavailable');expect(svg).toContain(pins.snapshot);expect(svg).toContain(pins.market);
 expect(svg).not.toMatch(/Dumb|rare|Argentina|degen|victory/i);expect(svg.includes('id="equalizer-art"')).toBe(kind==='equalizer');
 await expect(card.getByRole('link',{name:'Download SVG'})).toHaveCount(0);await expect(card.getByRole('checkbox',{name:'I want to export this card'})).not.toBeChecked();
 await noOverflow(page);await picture(page,info,'receipt-'+(profit.startsWith('-')?'negative':profit==='0'?'zero':kind==='neutral'?'neutral':'positive')+'-360');
 if(kind==='neutral')for(const [selected,winner] of [['1','1'],['1','0'],['0','1']]){
  await page.evaluate(([selected,winner])=>(globalThis as any).story.receipt('999999999','equalizer','local-rehearsal',false,selected,winner),[selected,winner]);
  await expect(card.getByText('Result receipt',{exact:true})).toBeVisible();
  const rejected=decodeURIComponent((await image.getAttribute('src'))!.split(',').slice(1).join(','));
  const actualContext=await page.evaluate(svg=>JSON.parse(new DOMParser().parseFromString(svg,'image/svg+xml').querySelector('metadata')!.textContent!).position_context,rejected);
  expect(actualContext).toMatchObject({kind:'equalizer',status:'resolved',selected_outcome:selected,winning_outcome:winner});
  expect(rejected).toContain('999.999999 tUSDC · local rehearsal');expect(rejected).not.toContain('id="equalizer-art"');
  expect(rejected).not.toContain('Called the equalizer.');
  await picture(page,info,'receipt-native-outcomes-'+selected+'-'+winner+'-360');
 }
});

test('voluntary download preserves escaped exact SVG and omits private open positions; scope cannot restore consent',async({page},info)=>{
 await open(page);await page.evaluate(()=>(globalThis as any).story.receipt('-1','equalizer','local-rehearsal',true));
 const card=page.getByRole('region',{name:'Result card'}),consent=card.getByRole('checkbox',{name:'I want to export this card'});
 await consent.focus();await page.keyboard.press('Space');await expect(consent).toBeChecked();
 const link=card.getByRole('link',{name:'Download SVG'});await expect(link).toBeVisible();
 const href=(await link.getAttribute('href'))!,svg=decodeURIComponent(href.slice(href.indexOf(',')+1));
 expect(svg).toContain('&lt;script&gt;');expect(svg).not.toContain('<script>');expect(svg).not.toContain('<svg onload');expect(svg).not.toContain('open_positions');expect(svg).not.toContain('123456789');expect(svg).not.toContain('Bearer');expect(svg).not.toContain('signedMessage');
 expect(svg).toContain('-0.000001 tUSDC · local rehearsal');
 mkdirSync(evidence,{recursive:true});const downloaded=await Promise.all([page.waitForEvent('download'),link.click()]);
 const path=resolve(evidence,runId+'-escaped-equalizer-download.svg');await downloaded[0].saveAs(path);expect(readFileSync(path,'utf8')).toBe(svg);
 const documentState=await page.evaluate(svg=>{const doc=new DOMParser().parseFromString(svg,'image/svg+xml');return {parserErrors:doc.querySelectorAll('parsererror').length,scripts:doc.querySelectorAll('script').length,onload:doc.querySelectorAll('[onload]').length,metadata:JSON.parse(doc.querySelector('metadata')!.textContent!)};},svg);
 expect(documentState.parserErrors).toBe(0);expect(documentState.scripts).toBe(0);expect(documentState.onload).toBe(0);expect(documentState.metadata).not.toHaveProperty('open_positions');
 await picture(page,info,'export-opt-in');
 await page.evaluate(()=>(globalThis as any).story.displayMode('devnet'));await expect(link).toHaveCount(0);await expect(consent).not.toBeChecked();
 await page.evaluate(()=>(globalThis as any).story.displayMode('local-rehearsal'));await expect(link).toHaveCount(0);await expect(consent).not.toBeChecked();
 expect(decodeURIComponent((await card.getByRole('img').getAttribute('src'))!.split(',').slice(1).join(','))).toBe(svg);
 await consent.check();await page.evaluate(()=>(globalThis as any).story.clear());await expect(page.getByRole('link',{name:'Download SVG'})).toHaveCount(0);
 await page.evaluate(()=>(globalThis as any).story.restore());await expect(consent).not.toBeChecked();
 expect(sha(readFileSync(resolve(root,'apps/web/public/memes/comeback.svg')))).toBe('63e91f75232b2bb713be212dae024a8b6982c855a914a4ed5e58aeed5fad3983');
 const assets=JSON.parse(readFileSync(resolve(root,'research/fp005/assets.json'),'utf8'));
 expect(assets.assets).toHaveLength(1);expect(assets.assets[0]).toMatchObject({path:'apps/web/public/memes/comeback.svg',kind:'original_local_svg',dimensions:{width:360,height:640},financial_tier:'ordinary; rarity unavailable; Dumb disabled',sha256:sha(readFileSync(resolve(root,'apps/web/public/memes/comeback.svg')))});
});

for(const width of [360,1440,320])test('actual App and contextual receipt reflow at width '+width,async({page},info)=>{
 await page.setViewportSize({width,height:900});await open(page);await page.evaluate(()=>(globalThis as any).story.receipt());
 await page.getByText('Limits and broken paths (11)',{exact:true}).click();await noOverflow(page);
 await expect(page.getByRole('combobox',{name:'Reconstruction preview'})).toBeVisible();await expect(page.getByRole('textbox',{name:'Amount USDC',exact:true})).toBeEnabled();await expect(page.getByRole('button',{name:'Trade settings',exact:true})).toBeEnabled();
 await picture(page,info,'story-'+width);
});
test('200% text resize retains map, receipt, review controls and measured text growth',async({page},info)=>{
 await page.setViewportSize({width:768,height:1024});await open(page);await page.evaluate(()=>(globalThis as any).story.receipt());
 const selectors=['.demo-match-picker h2','.demo-match-picker label','.demo-scenario-map h2','.external-context p','.social-share h2','.social-share label'];
 const sizes=()=>page.evaluate(selectors=>selectors.map(selector=>parseFloat(getComputedStyle(document.querySelector(selector)!).fontSize)),selectors);
 const before=await sizes();await page.locator('html').evaluate(html=>{html.style.fontSize=String(parseFloat(getComputedStyle(html).fontSize)*2)+'px';});
 const after=await sizes();after.forEach((value,index)=>expect(value/before[index]!,selectors[index]).toBeCloseTo(2,6));
 await noOverflow(page);await page.getByRole('textbox',{name:'Amount USDC',exact:true}).fill('0.400001');await reviewControls(page);await noOverflow(page);
 expect(await page.evaluate(()=>({width:innerWidth,dpr:devicePixelRatio,scale:visualViewport!.scale,zoom:getComputedStyle(document.body).zoom}))).toEqual({width:768,dpr:1,scale:1,zoom:'1'});
 await picture(page,info,'story-text-200');
});
test('native browser zoom 200% reflows the actual story and preserves exact voluntary export',async({},info)=>{
 // Full Chrome reads ChromeZoomLevelPrefs; the installed headless shell ignores it.
 // The default storage partition key is "x".
 // Its browser zoom factor is pow(1.2, level), independently of CSS/pinch zoom.
 // Only these newly created, unauthenticated test profiles are ever accessed.
 const observations=[];
 const executablePath=chromeExecutable(process.platform);
 const executableSha256=sha(readFileSync(executablePath));
 mkdirSync(evidence,{recursive:true});
 for(const factor of [1,2]){
  const profile=mkdtempSync(resolve(evidence,runId+'-native-zoom-'+factor+'-'));
  mkdirSync(resolve(profile,'Default'));
  const preferences={partition:{default_zoom_level:{x:Math.log(factor)/Math.log(1.2)}}};
  writeFileSync(resolve(profile,'Default/Preferences'),JSON.stringify(preferences));
  const home=resolve(profile,'home');mkdirSync(home);
  let context:Awaited<ReturnType<typeof chromium.launchPersistentContext>>|undefined,page:Page|undefined;
  try{
   context=await chromium.launchPersistentContext(profile,{executablePath,headless:true,viewport:null,
    baseURL:origin,acceptDownloads:true,args:['--window-size=640,900'],
    env:{PATH:'/usr/bin:/bin',LANG:'C',LC_ALL:'C',HOME:home,
     XDG_CONFIG_HOME:resolve(home,'.config'),XDG_CACHE_HOME:resolve(home,'.cache')}});
   page=context.pages()[0]??await context.newPage();
   await open(page);await page.evaluate(()=>(globalThis as any).story.receipt());
   await page.getByText('Limits and broken paths (11)',{exact:true}).click();
   const session=await context.newCDPSession(page);
   const browser=await session.send('Browser.getVersion');
   const window=await session.send('Browser.getWindowForTarget');
   const metrics=await page.evaluate(()=>({innerWidth,innerHeight,outerWidth,outerHeight,
    dpr:devicePixelRatio,pinchScale:visualViewport!.scale,visualWidth:visualViewport!.width,
    htmlZoom:getComputedStyle(document.documentElement).zoom,bodyZoom:getComputedStyle(document.body).zoom,
    rootFont:getComputedStyle(document.documentElement).fontSize,
    captionFont:getComputedStyle(document.querySelector('.social-share h2')!).fontSize}));
   const card=page.getByRole('region',{name:'Result card'}),image=card.getByRole('img',{name:'Result card'});
   await expect(card.getByText('Called the equalizer.',{exact:true})).toBeVisible();
   const renderedSvg=decodeURIComponent((await image.getAttribute('src'))!.split(',').slice(1).join(','));
   expect(renderedSvg).toContain('1.000000 tUSDC · local rehearsal');
   expect(renderedSvg).toContain('2.000000 tUSDC · local rehearsal');
   expect(renderedSvg).toContain('Payout entitlement');expect(renderedSvg).toContain('Already paid');
   expect(renderedSvg).toContain('Claimable');expect(renderedSvg).toContain('Network: Unavailable');
   const consent=card.getByRole('checkbox',{name:'I want to export this card'});
   await expect(consent).not.toBeChecked();await expect(card.getByRole('link',{name:'Download SVG'})).toHaveCount(0);
   await consent.focus();await page.keyboard.press('Space');await expect(consent).toBeChecked();
   const link=card.getByRole('link',{name:'Download SVG'});
   const exportedSvg=decodeURIComponent((await link.getAttribute('href'))!.split(',').slice(1).join(','));
   expect(exportedSvg).toBe(renderedSvg);
   const [download]=await Promise.all([page.waitForEvent('download'),link.click()]);
   const downloadPath=resolve(evidence,runId+'-native-zoom-'+factor+'-download.svg');
   await download.saveAs(downloadPath);expect(readFileSync(downloadPath,'utf8')).toBe(renderedSvg);
   await noOverflow(page);await expect(page.getByRole('combobox',{name:'Reconstruction preview'})).toBeVisible();
   await page.getByRole('textbox',{name:'Amount USDC',exact:true}).fill('0.400001');
   await reviewControls(page);await noOverflow(page);
   const mechanism=await page.evaluate(()=>(globalThis as any).story.state());
   expect(mechanism.signs).toBe(0);expect(mechanism.journal).toBe(mechanism.originalRecord);
   await picture(page,info,'story-native-zoom-'+factor);
   observations.push({requested_factor:factor,profile,seeded_preferences:preferences,
    browser_version:context.browser()!.version(),browser,window:window.bounds,metrics,
    rendered_svg_sha256:sha(renderedSvg),download_path:downloadPath,download_sha256:sha(readFileSync(downloadPath)),
    original_asset_sha256:sha(readFileSync(resolve(root,'apps/web/public/memes/comeback.svg')))});
   const state=states.get(page)!;expect(state.errors).toEqual([]);expect(state.remote).toEqual([]);
  }finally{
   if(page)states.delete(page);
   try{await context?.close();}finally{rmSync(profile,{recursive:true});}
  }
 }
 const [baseline,zoomed]=observations;
 const measuredFactor=zoomed!.metrics.dpr/baseline!.metrics.dpr;
 const nativeZoomChecks={
  unchanged_window:JSON.stringify(zoomed!.window)===JSON.stringify(baseline!.window),
  doubled_dpr:Math.abs(measuredFactor-2)<0.000001,
  halved_css_width:zoomed!.metrics.innerWidth*2===baseline!.metrics.innerWidth,
  halved_css_height:Math.abs(zoomed!.metrics.innerHeight*2-baseline!.metrics.innerHeight)<=1,
  reflow_320:zoomed!.metrics.innerWidth===320,
  no_pinch:observations.every(value=>value.metrics.pinchScale===1),
  no_css_zoom:observations.every(value=>value.metrics.htmlZoom==='1'&&value.metrics.bodyZoom==='1'),
  unchanged_fonts:zoomed!.metrics.rootFont===baseline!.metrics.rootFont&&zoomed!.metrics.captionFont===baseline!.metrics.captionFont,
 };
 writeFileSync(resolve(evidence,runId+'-native-zoom.json'),JSON.stringify({
  schema:'flashpoint.fp005.native-browser-zoom/v1',evidence_class:'simulated',actual_sbf_n:0,actual_source_n:0,
  actual_devnet_n:0,mechanism:'fresh full Chrome profile partition.default_zoom_level',
  executable_path:executablePath,executable_sha256:executableSha256,
  native_zoom_measured_factor:measuredFactor,native_zoom_proven:Object.values(nativeZoomChecks).every(Boolean),
  native_zoom_checks:nativeZoomChecks,
  source_sha256:sha(readFileSync(resolve(root,'apps/web/e2e/demo-story.spec.ts'))),observations,
 },null,2)+'\n');
 expect(zoomed!.window,'native window has unchanged physical bounds').toEqual(baseline!.window);
 expect(measuredFactor,'actual native browser zoom, not a preference-only claim').toBeCloseTo(2,6);
 expect(zoomed!.metrics.innerWidth*2,'200% zoom halves CSS viewport at the same native window').toBeCloseTo(baseline!.metrics.innerWidth,0);
 expect(Math.abs(zoomed!.metrics.innerHeight*2-baseline!.metrics.innerHeight),'CSS viewport height halves with at most one px rounding').toBeLessThanOrEqual(1);
 expect(zoomed!.metrics.innerWidth,'native zoom also exercises 320 CSS px reflow').toBe(320);
 for(const observation of observations){
  expect(observation.metrics.pinchScale,'pinch scale stays at 100%').toBe(1);
  expect(observation.metrics.htmlZoom,'no CSS zoom substitute').toBe('1');
  expect(observation.metrics.bodyZoom,'no CSS zoom substitute').toBe('1');
 }
 expect(zoomed!.metrics.rootFont,'no root text-resize substitute').toBe(baseline!.metrics.rootFont);
 expect(zoomed!.metrics.captionFont).toBe(baseline!.metrics.captionFont);
});
test('reduced motion and keyboard consent keep explicit focus and no automatic signature',async({page})=>{
 await page.emulateMedia({reducedMotion:'reduce'});await open(page);await page.evaluate(()=>(globalThis as any).story.receipt());
 const picker=page.getByRole('combobox',{name:'Reconstruction preview'});await picker.focus();await expect(picker).toBeFocused();
 expect(await picker.evaluate(element=>({outline:parseFloat(getComputedStyle(element).outlineWidth),motion:matchMedia('(prefers-reduced-motion: reduce)').matches}))).toEqual({outline:6,motion:true});
 const durations=await page.evaluate(()=>[...document.querySelectorAll('button,input,select,.demo-scenario-map,.social-share')].map(element=>({animation:getComputedStyle(element).animationDuration,transition:getComputedStyle(element).transitionDuration})));
 expect(durations.length).toBeGreaterThan(0);expect(durations.every(value=>value.animation==='0s'&&value.transition==='0s')).toBe(true);
 const consent=page.getByRole('checkbox',{name:'I want to export this card'});await consent.focus();await page.keyboard.press('Space');await expect(consent).toBeChecked();await page.keyboard.press('Space');await expect(consent).not.toBeChecked();await expect(page.getByRole('link',{name:'Download SVG'})).toHaveCount(0);
 expect((await page.evaluate(()=>(globalThis as any).story.state())).signs).toBe(0);
});
