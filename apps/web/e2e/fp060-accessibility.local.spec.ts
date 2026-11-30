import {expect,test,type Locator,type Page} from '@playwright/test';
import {readFileSync} from 'node:fs';
import {getAddressDecoder,getProgramDerivedAddress} from '@solana/kit';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS,type AnalyticsHistoryRow,type AnalyticsPositionRow,type AnalyticsSnapshotV2,type MarketsProjection} from '@flashpoint/client';

const nativeProjection=JSON.parse(readFileSync(new URL('../../../clients/ts/tests/fixtures/market-projection.json',import.meta.url),'utf8')) as MarketsProjection;
const productionInput=nativeProjection.markets[1]!,productionMarketId=productionInput.market_id;
const productionWallet='11111111111111111111111111111111',Q64=1n<<64n;

/** Local synthetic V2 pages for the frozen Rust projection's selected market. The SDK validates every page. */
async function productionAnalytics(url:URL,now:number):Promise<AnalyticsSnapshotV2>{
 const [market]=await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[new TextEncoder().encode('market'),Uint8Array.from(productionMarketId.match(/../g)!,part=>parseInt(part,16))]});
 const view=url.searchParams.get('view') as AnalyticsSnapshotV2['view'],metric=url.searchParams.get('metric') as AnalyticsSnapshotV2['metric'],outcome=url.searchParams.get('outcome');
 const history=(slot:string,id:string,event:'MarketCreated'|'Bought',price:bigint,at:number):AnalyticsHistoryRow=>({kind:'history',market,market_id:productionMarketId,terms_hash:productionInput.terms_hash,outcome_id:id,causal_id:{slot,block_ordinal:'0',outer_index:'0',inner_ordinal:'0'},event_kind:event,block_time:String(at),stored_p_q64:price.toString(),authority:event==='Bought'?productionWallet:null,gross_micro:event==='Bought'?'1000000':null,shares_q64:event==='Bought'?Q64.toString():null,availability:'available',unknown_reasons:[]});
 const prices:AnalyticsHistoryRow[]=[history('10','0','MarketCreated',Q64,now-180),history('11','1','MarketCreated',Q64,now-120),history('20','0','Bought',Q64*3n/2n,now-60)];
 const held=productionInput.original_terms.outcome_order.slice(0,2).map((_,index)=>({outcome_id:String(index),shares_q64:index===0?Q64.toString():'0',entry_gross_micro:index===0?'1000000':'0',average_entry:index===0?{gross_micro:'1000000',shares_q64:Q64.toString()}:null,current_price_q64:index===0?(Q64*3n/2n).toString():Q64.toString(),price_as_of_slot:index===0?'20':'11',price_as_of_unix:index===0?String(now-60):String(now-120),indicative_curve_value_micro:index===0?'1500000':'0',reference_change_num:index===0?'500000':null,reference_change_den_micro:index===0?'1000000':null,availability:'available' as const,unknown_reasons:[]}));
 const position:AnalyticsPositionRow={kind:'position',wallet:productionWallet,market,market_id:productionMarketId,terms_hash:productionInput.terms_hash,source_id:String(productionInput.original_terms.source_id),fixture_id:productionInput.original_terms.fixture_id,status:'paused',availability:'available',unknown_reasons:[],gross_micro:'1000000',buy_count:'1',outcomes:held,indicative_availability:'available',indicative_unknown_reasons:[],indicative_curve_value_micro:'1500000',reference_change_num:'500000',reference_change_den_micro:'1000000',terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null};
 const positions=Array.from({length:11},(_,index)=>({...position,wallet:getAddressDecoder().decode(new Uint8Array(32).fill(index))}));
 const activity:AnalyticsSnapshotV2['rows']=[{kind:'successful_effects',availability:'available',unknown_reasons:[],payload:{kind:'event',event:{...prices[2]!,kind:'activity'},receipt:{signature:'1'.repeat(64),slot:'20',block_ordinal:'0',block_hash:productionWallet,block_time:String(now-60),finality:'finalized',fee_payer:productionWallet,network_fee_lamports:'5000',network_fee_unknown_reason:null}}}];
 const rows=view==='history'?prices:view==='positions'||view==='holders'&&outcome==='0'?positions:view==='activity'?activity:[];
 return {schema_version:2,model_version:2,snapshot_id:'e'.repeat(64),expires_at:String(now+299),binding:{genesis:productionWallet,program:FLASHPOINT_MARKET_PROGRAM_ADDRESS,wallet:null,market,market_id:productionMarketId,terms_hash:productionInput.terms_hash,outcome_ids:['0','1']},view,period:'all-time',metric:view==='results'?metric:null,outcome:view==='holders'?outcome:null,as_of:'20',as_of_unix:String(now),commitment:'finalized',availability:'available',coverage:{source:'committed_snapshot',complete:true,origin_admitted:true,as_of:'20',census_slot:'20',intervals:[{from:'0',to:'20'}],unknown_reasons:[]},rows,total_rows:String(rows.length),next_cursor:null};
}

type ModelPort={seek:(minute:number,sub?:'pre'|'post')=>Promise<void>;markets:()=>readonly {key:string;marketId:string}[];journal:()=>readonly {id:string}[];control:{selectMarket:(id:string)=>boolean}};
declare const window:Window&{fp039:ModelPort};
async function open(page:Page){await page.goto('/e2e/fixtures/fp039-match.html');await expect(page.locator('[data-script-ready]')).toBeVisible();}
async function seek(page:Page,minute:number,sub?:'pre'|'post'){await page.evaluate(async value=>window.fp039.seek(value.minute,value.sub),{minute,sub});}
async function select(page:Page,key:string){expect(await page.evaluate(key=>window.fp039.control.selectMarket(window.fp039.markets().find(m=>m.key===key)!.marketId),key)).toBe(true);}
async function openProductionRoute(page:Page){
 const endpoint='http://127.0.0.1:9911',now=Math.floor(Date.now()/1000),seen=new Set<string>();
 await page.route(`${endpoint}/**`,async route=>{
  const url=new URL(route.request().url());
  const analytics=url.pathname===`/v2/market-analytics/${productionMarketId}`;
  if(analytics)seen.add([url.searchParams.get('view'),url.searchParams.get('metric'),url.searchParams.get('outcome')].join(':'));
  const profileWallet=url.pathname.startsWith('/v1/profiles/')?url.pathname.slice('/v1/profiles/'.length):null;
  const body=url.pathname==='/markets'?nativeProjection:analytics?await productionAnalytics(url,now):profileWallet?{schema_version:2,wallet:profileWallet,display_name:null,version:'0',x_link:null}:{error:'missing_local_fixture'};
  return route.fulfill({status:url.pathname==='/markets'||analytics||profileWallet?200:404,contentType:'application/json',headers:{'Access-Control-Allow-Origin':'http://127.0.0.1:4173'},body:JSON.stringify(body)});
 });
 await page.goto(`/markets/${productionMarketId}?o=0&api=${encodeURIComponent(endpoint)}`);
 await expect(page.locator('.market-screen[data-live-layout]')).toBeVisible();
 await expect(page.getByRole('region',{name:'Purchase',exact:true})).toBeVisible();
 await expect(page.getByRole('img',{name:'Verified curve price history'})).toHaveAttribute('data-point-count','3');
 await expect(page.getByTestId('price-line')).toHaveCount(1);
 await expect(page.getByRole('table',{name:'Positions · whole wallet-market'}).locator('tbody tr')).toHaveCount(10);
 await expect(page.getByRole('button',{name:'Show all 11'})).toBeVisible();
 await expect(page.locator('.analytics-read-state [role="status"]')).toHaveCount(0);
 expect([...seen]).toEqual(expect.arrayContaining(['history::','positions::','activity::','results:multiple:','results:profit:','holders::0','holders::1']));
}
async function targets(locator:Locator){
 const sizes=await locator.evaluateAll(elements=>elements.filter(el=>el.getClientRects().length>0).map(el=>{const label=el.closest('label'),hit=label?.control===el?label:el,box=hit.getBoundingClientRect();return {name:el.getAttribute('aria-label')??el.textContent,width:box.width,height:box.height};}));
 expect(sizes.length).toBeGreaterThan(0);
 for(const size of sizes){expect(size.width,size.name??'').toBeGreaterThanOrEqual(44);expect(size.height,size.name??'').toBeGreaterThanOrEqual(44);}
}
const interactive='button,a[href],summary,[role="button"],[role="switch"],[role="tab"],input:not([type="hidden"]),textarea,select';
const interactiveExceptLanes=interactive.split(',').map(selector=>`${selector}:not(.ds35-lane-hit)`).join(',');
/** MODEL lane buttons keep the compact 14px rows of the FP-039 reference; each lane's market keeps a ≥44px row link
 * below, the WCAG 2.5.8 equivalent control (FP-060 Decisions 2026-11-11). Lane bands still never overlap. */
async function laneEquivalents(page:Page){
 const lanes=await page.locator('.ds35-lane-hit').evaluateAll(elements=>elements.filter(el=>el.getClientRects().length>0).map(el=>{const r=el.getBoundingClientRect();return {id:el.getAttribute('data-market-id'),width:r.width,height:r.height};}));
 expect(lanes.length).toBeGreaterThan(0);
 for(const lane of lanes){expect(lane.id).toMatch(/^[0-9a-f]{64}$/);expect(lane.width).toBeGreaterThanOrEqual(44);expect(lane.height).toBeGreaterThanOrEqual(13.5);await targets(page.locator(`.ds35-mm-q[href="/markets/${lane.id}"]`));}
 await noOverlap(page.locator('.ds35-lane-hit'));
}
async function noOverlap(locator:Locator){
 const boxes=await locator.evaluateAll(elements=>elements.filter(el=>el.getClientRects().length>0).map(el=>{const r=el.getBoundingClientRect();return {name:el.getAttribute('aria-label')??el.textContent?.trim(),left:r.left,right:r.right,top:r.top,bottom:r.bottom};}));
 for(let i=0;i<boxes.length;i++)for(let j=i+1;j<boxes.length;j++){
  const a=boxes[i]!,b=boxes[j]!;
  expect(Math.min(a.right,b.right)-Math.max(a.left,b.left)>1&&Math.min(a.bottom,b.bottom)-Math.max(a.top,b.top)>1,`${a.name} overlaps ${b.name}`).toBe(false);
 }
}
async function hitArea(locator:Locator){
 for(const control of await locator.all()){
  await control.scrollIntoViewIfNeeded();
  const probes=await control.evaluate(element=>{
   const box=element.getBoundingClientRect(),inset=6;
   const points=[[box.left+inset,box.top+inset],[box.right-inset,box.top+inset],[box.left+inset,box.bottom-inset],[box.right-inset,box.bottom-inset],[box.left+box.width/2,box.top+box.height/2]];
   const header=document.querySelector('.shell-header')?.getBoundingClientRect();
   return {box:{top:box.top,bottom:box.bottom},header:header?{top:header.top,bottom:header.bottom}:null,scrollY:window.scrollY,points:points.map(([x,y])=>{const top=document.elementFromPoint(x!,y!);return {x,y,hit:element.contains(top),top:top?.tagName.toLowerCase(),className:top?.getAttribute('class')?.slice(0,120),text:top?.textContent?.trim().slice(0,50)};})};
  });
  expect(probes.points.every(probe=>probe.hit),`hit area is clipped or covered: ${JSON.stringify(probes)}`).toBe(true);
 }
}
async function smallVisibleText(page:Page,selector:string){
 return page.locator(selector).evaluate(root=>{
  const walker=document.createTreeWalker(root,NodeFilter.SHOW_TEXT),small:{element:string;font:number}[]=[];
  for(let node=walker.nextNode();node;node=walker.nextNode()){
   if(!node.textContent?.trim())continue;const element=node.parentElement;if(!element)continue;
   const style=getComputedStyle(element);
   // Outcome units and screen-reader copies are deliberately clipped to 1px, not visible text.
   if(style.visibility==='hidden'||style.opacity==='0'||style.clipPath==='inset(50%)'||element.closest('.ui-visually-hidden'))continue;
   const range=document.createRange();range.selectNodeContents(node);
   if(![...range.getClientRects()].some(rect=>rect.width>0&&rect.height>0))continue;
   const font=parseFloat(style.fontSize);if(font<12)small.push({element:element.tagName.toLowerCase()+'.'+element.className,font});
  }
  return small;
 });
}

for(const width of [320,390,768,1440])for(const text200 of width===1440?[false]:[false,true]){
 test(`MODEL controls reflow at ${width}px${text200?' and 200% text':''}`,async({page},info)=>{
  await page.setViewportSize({width,height:900});await open(page);
  if(text200)await page.addStyleTag({content:'html{font-size:200% !important}'});
  if(width<=390){
   await expect(page.locator('.ds35-scrub-launch')).toBeVisible();
   await page.getByRole('button',{name:'Play replay'}).click();await page.getByRole('button',{name:'Pause replay'}).click();
   await seek(page,0,'pre');await expect(page.locator('.ds35-scrub-launch')).toHaveCount(0);
   await page.screenshot({path:info.outputPath(`model-rewound-${width}${text200?'-text200':''}.png`),fullPage:false});
  }
  await seek(page,12,'post');await targets(page.locator('.ds35-question-cue button'));
  await seek(page,30);
  await targets(page.locator('.ds35-scrub-controls button,.ds35-follow-switch,.ds35-mm-q,.ds35-mm-out[href],.market-chart-top button'));
  await laneEquivalents(page);
  await targets(page.locator('.market-screen').locator(interactiveExceptLanes));
  await targets(page.locator('.shell-layout').locator(interactiveExceptLanes));
  await noOverlap(page.locator('.market-data .analytics-wallet a,.market-data .analytics-wallet .dt-copy'));
  if(text200&&width<=768)await hitArea(page.locator('.market-positions .dt-compact tbody tr').first().locator('.analytics-wallet a,.dt-copy'));
  await page.getByRole('button',{name:'Trade settings',exact:true}).click();
  const settings=page.getByRole('dialog',{name:'Trade settings'});await expect(settings).toBeVisible();
  await targets(settings.locator(interactive));
  await targets(settings.locator('.trade-settings-input,.trade-settings-quick-field'));
  await noOverlap(settings.locator('.trade-settings-quick-field'));
  const quick=settings.locator('.trade-settings-quick-field').first();await quick.click({position:{x:2,y:2}});await expect(quick.locator('input')).toBeFocused();
  expect(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth),'trade settings viewport width').toBeLessThanOrEqual(1);
  if(width===320&&text200)await settings.screenshot({path:info.outputPath('model-trade-settings-320-text200.png')});
  await page.keyboard.press('Escape');await expect(settings).toHaveCount(0);
  if(width===320&&text200){
   await page.getByRole('button',{name:'Chart settings'}).click();
   const chartSettings=page.getByRole('dialog',{name:'Chart settings'});await expect(chartSettings).toBeVisible();
   await targets(chartSettings.locator(interactive));await targets(chartSettings.locator('.market-setting'));
   await chartSettings.screenshot({path:info.outputPath('model-chart-settings-320-text200.png')});
   await page.keyboard.press('Escape');await expect(chartSettings).toHaveCount(0);
  }
  if(width===768&&!text200||width===320&&text200){
   for(const tab of [/^Activity/,/^Top Holders/]){await page.getByRole('tab',{name:tab}).click();await targets(page.locator('.market-screen').locator(interactiveExceptLanes));await noOverlap(page.locator('.market-data .analytics-wallet a,.market-data .analytics-wallet .dt-copy'));if(!text200)expect(await smallVisibleText(page,'.market-screen')).toEqual([]);}
   await page.getByRole('tab',{name:/^Positions/}).click();
  }
  if(!text200)expect(await smallVisibleText(page,'.market-screen')).toEqual([]);
  await noOverlap(page.locator('.ds35-scrub-controls button'));
  await noOverlap(page.locator('.ticket-details>summary,.ticket-footer a'));
  await noOverlap(page.locator('.shell-layout .app-header a,.shell-layout .app-header button,.shell-layout .how-it-works-actions button'));
  await noOverlap(page.locator('.ds35-follow-switch,.market-chart-top button'));
  if(text200)await noOverlap(page.locator('.ds35-model-chip,.ds35-team'));
  if(width<=390){const hint=page.locator('.ds35-scrub-launch');if(await hint.count()){
   const box=await hint.boundingBox(),section=await page.locator('.ds35-scrub').boundingBox();expect(box).not.toBeNull();expect(section).not.toBeNull();
   expect(box!.x).toBeGreaterThanOrEqual(-1);expect(box!.x+box!.width).toBeLessThanOrEqual(width+1);expect(box!.y).toBeGreaterThanOrEqual(section!.y-1);
  }}
  expect(await page.locator('.wallet-slot>span').evaluate(element=>element.scrollWidth-element.clientWidth)).toBeLessThanOrEqual(1);
  expect(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth)).toBeLessThanOrEqual(1);
  if(width===320){
   const clipped=await page.locator('.ds35-mm-row').evaluateAll(rows=>rows.flatMap((row,index)=>{
    const outer=row.getBoundingClientRect(),next=rows[index+1]?.getBoundingClientRect();
    const children=[...row.querySelectorAll('.ds35-mm-head,.ds35-mm-outcomes,.ds35-mm-result,.ds35-mm-split')].flatMap(child=>{
     const box=child.getBoundingClientRect(),overflow=child.scrollHeight-child.clientHeight;
     return box.top<outer.top-1||box.bottom>outer.bottom+1||overflow>1?[{row:index,child:child.className,outerBottom:outer.bottom,childBottom:box.bottom,overflow}]:[];
    });
    if(next&&outer.bottom>next.top+1)children.push({row:index,child:'next row',outerBottom:outer.bottom,childBottom:next.top,overflow:0});
    return children;
   }));
   expect(clipped,'market row text must remain inside its card').toEqual([]);
  }
  await page.evaluate(()=>scrollTo(0,0));
  await page.screenshot({path:info.outputPath(`model-viewport-${width}${text200?'-text200':''}.png`),fullPage:false});
  await page.screenshot({path:info.outputPath(`model-full-${width}${text200?'-text200':''}.png`),fullPage:true});
  if(width===320)await page.locator('.market-in-match').screenshot({path:info.outputPath(`model-market-cards-${width}${text200?'-text200':''}.png`)});
 });
}

for(const width of [320,390,768,1440])for(const text200 of width===1440?[false]:[false,true]){
 test(`actual market route reflows at ${width}px${text200?' and 200% text':''}`,async({page},info)=>{
  await page.setViewportSize({width,height:900});await openProductionRoute(page);
  if(text200)await page.addStyleTag({content:'html{font-size:200% !important}'});
  await targets(page.locator('.ds35-mm-q,.ds35-mm-out[href],.market-chart-top button,.market-data [role="tab"],.ticket-outcomes button'));
  await targets(page.locator('.market-screen').locator(interactive));
  await targets(page.locator('.shell-layout').locator(interactive));
  await noOverlap(page.locator('.market-data .analytics-wallet a,.market-data .analytics-wallet .dt-copy'));
  if(text200&&width<=768)await hitArea(page.locator('.market-positions .dt-compact tbody tr').first().locator('.analytics-wallet a,.dt-copy'));
  await page.getByRole('tab',{name:/^Activity/}).click();
  await expect(page.locator('.market-activity .dt-act a[href]')).toHaveCount(1);
  await targets(page.locator('.market-activity .dt-act a[href]'));
  await targets(page.locator('.market-screen').locator(interactive));
  await noOverlap(page.locator('.market-data .analytics-wallet a,.market-data .analytics-wallet .dt-copy'));
  if(!text200)expect(await smallVisibleText(page,'.market-screen')).toEqual([]);
  await page.getByRole('tab',{name:/^Top Holders/}).click();
  await expect(page.locator('.market-positions .dt-holders')).toBeVisible();
  await targets(page.locator('.market-screen').locator(interactive));
  await noOverlap(page.locator('.market-data .analytics-wallet a,.market-data .analytics-wallet .dt-copy'));
  if(!text200)expect(await smallVisibleText(page,'.market-screen')).toEqual([]);
  await page.getByRole('tab',{name:/^Positions/}).click();
  await noOverlap(page.locator('.ticket-outcomes button'));
  await noOverlap(page.locator('.ticket-details>summary,.ticket-footer a'));
  await noOverlap(page.locator('.shell-layout .app-header a,.shell-layout .app-header button,.shell-layout .how-it-works-actions button'));
  await noOverlap(page.locator('.market-chart-plot svg>text.market-chart-axis'));
  expect(await page.locator('.wallet-slot>span').evaluate(element=>element.scrollWidth-element.clientWidth)).toBeLessThanOrEqual(1);
  if(!text200)expect(await smallVisibleText(page,'.market-screen')).toEqual([]);
  if(text200&&width<=390){
   const status=await page.locator('.ds35-live-status').evaluate(element=>{
    const range=document.createRange();range.selectNodeContents(element);
    return {width:element.getBoundingClientRect().width,lines:new Set([...range.getClientRects()].filter(rect=>rect.width>0).map(rect=>Math.round(rect.top))).size};
   });
   expect(status.width,'match status uses the whole scoreboard row').toBeGreaterThan(200);
   expect(status.lines,'match status wraps by words').toBeLessThanOrEqual(7);
   const headings=await page.locator('.market-positions thead tr').evaluate(row=>['.dt-who','.dt-main'].map(selector=>{
    const element=row.querySelector(selector)!;const range=document.createRange();range.selectNodeContents(element);
    return {width:element.getBoundingClientRect().width,lines:new Set([...range.getClientRects()].filter(rect=>rect.width>0).map(rect=>Math.round(rect.top))).size};
   }));
   expect(headings[0]!.width,'Trader header width').toBeGreaterThan(70);
   expect(headings[0]!.lines,'Trader must remain a word').toBeLessThanOrEqual(1);
   expect(headings[1]!.lines,'Value heading wraps by words').toBeLessThanOrEqual(3);
  }
  if(width===320&&text200){
   await page.getByRole('button',{name:'Show all 11'}).click();
   await expect(page.getByRole('table',{name:'Positions · whole wallet-market'}).locator('tbody tr')).toHaveCount(11);
   await targets(page.getByRole('button',{name:'Show top 10'}));
   await page.getByRole('button',{name:'Show top 10'}).click();
  }
  await expect(page.locator('[data-time-control],.ds35-follow-switch')).toHaveCount(0);
  const overflow=await page.evaluate(()=>({amount:document.documentElement.scrollWidth-innerWidth,offenders:[...document.querySelectorAll('*')].flatMap(element=>{const box=element.getBoundingClientRect(),style=getComputedStyle(element),gap=element.scrollWidth-element.clientWidth;return box.width>0&&gap>5&&style.overflowX==='visible'?[`${element.tagName.toLowerCase()}.${String(element.className).slice(0,80)}: ${Math.round(box.left)}..${Math.round(box.right)} scroll ${element.clientWidth}..${element.scrollWidth}`]:[]}).slice(0,35)}));
  expect(overflow.amount,overflow.offenders.join('\n')).toBeLessThanOrEqual(1);
  await page.screenshot({path:info.outputPath(`actual-market-viewport-${width}${text200?'-text200':''}.png`),fullPage:false});
  await page.screenshot({path:info.outputPath(`actual-market-full-${width}${text200?'-text200':''}.png`),fullPage:true});
  if(width===320&&text200){
   await page.locator('.market-area-scoreboard').screenshot({path:info.outputPath('actual-market-header-320-text200.png')});
   await page.locator('.market-data').screenshot({path:info.outputPath('actual-market-data-320-text200.png')});
  }
 });
}

test('Follow keyboard order matches its position above the chart, and Play does not announce prices',async({page})=>{
 await open(page);await seek(page,30);
 const follow=page.getByRole('switch',{name:'Follow new markets'});await follow.focus();await expect(follow).toBeFocused();
 await page.keyboard.press('Tab');expect(await page.evaluate(()=>document.activeElement?.closest('.market-chart')!==null)).toBe(true);
 const announcements=await page.evaluate(async()=>{
  const screen=document.querySelector('.market-screen');if(!screen?.querySelector('.market-chart [aria-live="polite"]'))throw Error('Missing chart announcement region');
  let changes=0;const observer=new MutationObserver(records=>{for(const record of records){const node=record.target,element=node instanceof Element?node:node.parentElement;if(element?.closest('[aria-live="polite"],[role="status"]'))changes++;}});
  observer.observe(screen,{subtree:true,characterData:true,childList:true});
  const play=document.querySelector<HTMLButtonElement>('button[aria-label="Play replay"]');if(!play)throw Error('Missing replay control');play.click();
  await new Promise(resolve=>setTimeout(resolve,800));observer.disconnect();return changes;
 });
 expect(announcements).toBe(0);
});

for(const width of [320,390,768])test(`profile and pinned leaderboard row reflow at ${width}px and 200% text`,async({page},info)=>{
 await page.setViewportSize({width,height:900});
 for(const [name,url] of [['profile','/e2e/fixtures/fp029-profile.html'],['leaderboard','/e2e/fixtures/fp029-leaderboard.html']] as const){
  await page.goto(url);await page.evaluate(()=>document.fonts.ready);
  if(name==='profile')await expect(page.locator('.wallet-profile')).toBeVisible();
  else await expect(page.getByRole('group',{name:'Your position in this ranking'})).toBeVisible();
  for(const scale of [100,200]){
   await page.addStyleTag({content:`html{font-size:${scale}% !important}`});
   expect(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth),`${name} ${width}px ${scale}%`).toBeLessThanOrEqual(1);
   if(scale===100)expect(await smallVisibleText(page,'.social-view')).toEqual([]);
   if(width===390&&scale===100){
    const tops=await page.getByRole('navigation',{name:'Main navigation'}).getByRole('link').evaluateAll(elements=>elements.map(element=>element.getBoundingClientRect().top));
    expect(Math.max(...tops)-Math.min(...tops),`${name} PROFILE wraps at 390px`).toBeLessThanOrEqual(1);
   }
   const clipped=await page.locator('.wallet-slot>span').evaluate(element=>element.scrollWidth-element.clientWidth);expect(clipped).toBeLessThanOrEqual(1);
   if(name==='profile'){
    await targets(page.locator('.wallet-period,.wallet-action,details.wallet-exact>summary'));
    await expect(page.locator('.wallet-x-chip')).toBeVisible();await expect(page.locator('.wallet-x-chip>span[aria-hidden=true]')).toHaveText('X');await targets(page.locator('.wallet-x-chip'));
    await noOverlap(page.locator('.wallet-address-row>a,.wallet-address-row>.wallet-copy'));
    if(scale===200){
     const headerLines=await page.locator('.wallet-profile-header').evaluate(header=>{
      const lines=(selector:string)=>{
       const element=header.querySelector<HTMLElement>(selector)!;
       const range=document.createRange();range.selectNodeContents(element);
       return new Set([...range.getClientRects()].filter(rect=>rect.width>0&&rect.height>0).map(rect=>Math.round(rect.top))).size;
      };
      return {name:lines('.wallet-name'),fixture:lines('.wallet-fixture-badge')};
     });
     expect(headerLines.name,`${width}px wallet name line count`).toBeLessThanOrEqual(2.1);
     expect(headerLines.fixture,`${width}px fixture badge line count`).toBeLessThanOrEqual(2.1);
     const headingGap=await page.locator('.wallet-table thead tr').first().evaluate(row=>{
      const market=row.querySelector('.wallet-m-a')!.getBoundingClientRect(),value=row.querySelector('.wallet-m-b')!.getBoundingClientRect();
      return Math.min(market.bottom,value.bottom)-Math.max(market.top,value.top)>1?value.left-market.right:Infinity;
     });
     expect(headingGap,`${width}px Market and Value headings must separate`).toBeGreaterThanOrEqual(4);
     const readability=await page.locator('.wallet-settled').evaluate(section=>{
      const node=(selector:string)=>{
       const result=section.querySelector<HTMLElement>(selector);
       if(!result)throw new Error(`Missing profile label: ${selector}`);
       return result;
      };
      const lines=(selector:string)=>{
       const element=node(selector),lineHeight=parseFloat(getComputedStyle(element).lineHeight);
       return element.getBoundingClientRect().height/lineHeight;
      };
      return {
       titleWidth:node('.wallet-settled-hero dt').getBoundingClientRect().width,
       captionWidth:node('.wallet-settled-caption').getBoundingClientRect().width,
       indicativeRatio:node('.wallet-indicative').getBoundingClientRect().width/section.getBoundingClientRect().width,
       titleLines:lines('.wallet-settled-hero dt'),
       captionLines:lines('.wallet-settled-caption'),
       noteLines:lines('.wallet-indicative-note'),
       profitLines:lines('.wallet-settled-hero dd'),
       entryLines:lines('.wallet-stats>div:nth-child(2) dd'),
       refundLines:lines('.wallet-settled-secondary>dl>div:nth-child(2) dd'),
      };
     });
     expect(readability.titleWidth,`${width}px Settled Profit title width`).toBeGreaterThan(160);
     expect(readability.captionWidth,`${width}px period caption width`).toBeGreaterThan(130);
     expect(readability.titleLines,`${width}px Settled Profit line count`).toBeLessThanOrEqual(2.1);
     expect(readability.captionLines,`${width}px period caption line count`).toBeLessThanOrEqual(2.1);
     expect(readability.noteLines,`${width}px indicative note line count`).toBeLessThanOrEqual(4.1);
     for(const [amount,lines] of [['profit',readability.profitLines],['resolved entry',readability.entryLines],['VOID refund',readability.refundLines]] as const)
      expect(lines,`${width}px ${amount} amount must fit one line`).toBeLessThanOrEqual(1.1);
     if(width<=390)expect(readability.indicativeRatio,`${width}px indicative group must span the card`).toBeGreaterThan(.7);
    }
   }
   else {
    await targets(page.locator('.lb-per-b'));
    await noOverlap(page.locator('.lb-who-n>a,.lb-who-n>.lb-copy'));
    expect(await page.locator('.lb-you').evaluate(element=>element.scrollWidth-element.clientWidth)).toBeLessThanOrEqual(1);
    if(width<=390&&scale===200){
     const edge=page.locator('a.lb-pod.lb-pod-3');await edge.focus();await expect(edge).toBeFocused();
     const outline=await edge.evaluate(element=>{const style=getComputedStyle(element);return {style:style.outlineStyle,offset:parseFloat(style.outlineOffset)};});
     expect(outline.style).toBe('solid');expect(outline.offset).toBeLessThanOrEqual(0);
     await page.screenshot({path:info.outputPath(`leaderboard-focus-${width}-text200.png`),fullPage:false});
    }
   }
   await targets(page.locator('.social-view').locator(interactive));
   await targets(page.locator('.shell-layout').locator(interactive));
   await page.screenshot({path:info.outputPath(`${name}-viewport-${width}-text${scale}.png`),fullPage:false});
   await page.screenshot({path:info.outputPath(`${name}-full-${width}-text${scale}.png`),fullPage:true});
   if(width===320&&scale===200&&name==='profile'){
    await page.locator('.wallet-profile-header').screenshot({path:info.outputPath('profile-identity-320-text200.png')});
    await page.locator('.wallet-settled').screenshot({path:info.outputPath('profile-profit-320-text200.png')});
   }
  }
 }
});

for(const width of [320,390])for(const text200 of [false,true])test(`MODEL Avg and You labels do not overlap at ${width}px${text200?' and 200% text':''}`,async({page},info)=>{
 await page.setViewportSize({width,height:844});await open(page);if(text200)await page.addStyleTag({content:'html{font-size:200% !important}'});await seek(page,13);await select(page,'eq-arg-h1');
 await page.getByRole('textbox',{name:/Amount TEST USDC/}).fill('25');await expect(page.locator('.trade-buy-action')).toBeEnabled();
 await page.locator('.trade-buy-action').click();const dialog=page.getByRole('dialog');await expect(dialog).toContainText(/no funds move/i);
 await dialog.getByRole('button',{name:'Confirm simulation',exact:true}).click();
 const confirmation=page.locator('.trade-feedback [role="status"]');await expect(confirmation).toBeVisible();await expect(confirmation).toContainText(/Bought [\d,]+ .+ tokens/);await expect(confirmation).not.toHaveClass(/ui-visually-hidden/);
 await expect.poll(()=>page.evaluate(()=>window.fp039.journal().length)).toBe(1);await seek(page,30);
 if(width===320&&text200){
  const ticks=await page.locator('svg[data-point-count] text.market-chart-axis[aria-label]').evaluateAll(elements=>elements.map(element=>{
   const rect=element.getBoundingClientRect(),svg=element.ownerSVGElement!,frame=svg.getBoundingClientRect(),exact=element.getAttribute('aria-label')??'';
   return {visual:element.textContent??'',exact,title:element.parentElement?.querySelector('title')?.textContent??'',desc:svg.querySelector('desc')?.textContent??'',left:rect.left,right:rect.right,frameLeft:frame.left,frameRight:frame.right};
  }));
  expect(ticks.length).toBeGreaterThan(0);
  for(const tick of ticks){expect(tick.left,tick.visual).toBeGreaterThanOrEqual(tick.frameLeft-1);expect(tick.right,tick.visual).toBeLessThanOrEqual(tick.frameRight+1);expect(tick.exact).toMatch(/ USDC per 1K tokens$/);expect(tick.title).toContain(tick.exact.replace(' USDC per 1K tokens',''));expect(tick.desc).toContain(tick.exact.replace(' USDC per 1K tokens',''));}
 }
 const avg=page.locator('.market-chart-avg-label,.market-chart-avg-readout').first(),you=page.locator('.market-chart-you').first();
 await expect(avg).toBeVisible();await expect(you).toBeVisible();
 await page.locator('.market-area-chart').screenshot({path:info.outputPath(`model-chart-avg-you-${width}${text200?'-text200':''}.png`)});
 const a=await avg.boundingBox(),b=await you.boundingBox();expect(a).not.toBeNull();expect(b).not.toBeNull();
 await expect(you.locator('.market-chart-you-label')).toHaveCSS('visibility','visible');
 expect(Math.min(a!.x+a!.width,b!.x+b!.width)-Math.max(a!.x,b!.x)>1&&Math.min(a!.y+a!.height,b!.y+b!.height)-Math.max(a!.y,b!.y)>1).toBe(false);
 await page.locator('.market-chart-plot').focus();await page.keyboard.press('Tab');await expect(you).toBeFocused();
 const tooltip=page.locator('.market-chart-you-tip');await expect(tooltip).toBeVisible();
 await expect(you).toHaveAccessibleDescription(/paid .* tokens/);
 const tipBox=await tooltip.boundingBox();expect(tipBox).not.toBeNull();expect(tipBox!.width).toBeGreaterThan(160);
 expect(await tooltip.evaluate(element=>element.scrollWidth-element.clientWidth),'single-entry tooltip must wrap by words').toBeLessThanOrEqual(1);
 expect(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth),'focused entry tooltip and buys table').toBeLessThanOrEqual(1);
});

for(const width of [320,390])for(const text200 of [false,true])test(`clustered MODEL entries keep every You visible at ${width}px${text200?' and 200% text':''}`,async({page},info)=>{
 await page.emulateMedia({reducedMotion:'reduce'});await page.setViewportSize({width,height:844});await open(page);
 if(text200)await page.addStyleTag({content:'html{font-size:200% !important}'});
 await seek(page,13);await select(page,'eq-arg-h1');
 for(let index=0;index<3;index++){
  await page.getByRole('textbox',{name:/Amount TEST USDC/}).fill('1');
  const buy=page.locator('.trade-buy-action');await expect(buy).toBeEnabled();await buy.click();
  await page.getByRole('dialog').getByRole('button',{name:'Confirm simulation',exact:true}).click();
  await expect.poll(()=>page.evaluate(()=>window.fp039.journal().length)).toBe(index+1);
 }
 await seek(page,30);
 await expect(page.locator('svg .market-chart-entry')).toHaveCount(3);
 await expect(page.locator('.market-chart-entry-rail .market-chart-you')).toHaveCount(3);
 const labels=page.locator('.market-chart-you-label,.market-chart-avg-label,.market-chart-avg-readout');
 await expect(labels).toHaveCount(4);
 expect(await labels.evaluateAll(elements=>elements.map(element=>getComputedStyle(element).visibility))).toEqual(['visible','visible','visible','visible']);
 await noOverlap(labels);
 await page.locator('.market-chart').screenshot({path:info.outputPath(`model-chart-cluster-${width}${text200?'-text200':''}.png`)});
 await targets(page.locator('.market-chart-you'));
 for(const button of await page.locator('.market-chart-you').all()){
  await button.focus();await expect(button).toBeFocused();
  await expect(button).toHaveAccessibleDescription(/paid .* tokens/);
  const selected=page.locator('svg .market-chart-entry[data-selected=true]');await expect(selected).toHaveCount(1);
  expect(await selected.getAttribute('data-entry-key')).toBe(await button.getAttribute('data-entry-key'));
  await expect(page.locator('.market-chart-entry-selection')).toHaveCount(1);
  const visible=(await button.locator('.market-chart-you-label').textContent())!;
  await expect(page.locator('.market-chart-entry-basis')).toContainText(visible.replace(/^You /,'Your entry '));
  const tooltip=button.locator('.market-chart-you-tip');await expect(tooltip).toBeVisible();
  const box=await tooltip.boundingBox();expect(box).not.toBeNull();expect(box!.x).toBeGreaterThanOrEqual(0);expect(box!.x+box!.width).toBeLessThanOrEqual(width+1);
  expect(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth)).toBeLessThanOrEqual(1);
 }
});

for(const width of [320,390])test(`production chart component separates Avg and both You entries at ${width}px and 200% text`,async({page},info)=>{
 await page.emulateMedia({reducedMotion:'reduce'});await page.setViewportSize({width,height:844});
 await page.goto('/e2e/fixtures/fp029-market.html');await expect(page.locator('.market-chart[data-x-basis="UTC"]')).toBeVisible();
 await page.addStyleTag({content:'html{font-size:200% !important}'});
 await expect(page.locator('.market-chart-you-label')).toHaveCount(2);
 const labels=page.locator('.market-chart-you-label,.market-chart-avg-label,.market-chart-avg-readout');await expect(labels).toHaveCount(3);
 expect(await labels.evaluateAll(elements=>elements.map(element=>getComputedStyle(element).visibility))).toEqual(['visible','visible','visible']);
 await noOverlap(labels);await targets(page.locator('.market-chart-you'));
 for(const button of await page.locator('.market-chart-you').all()){
  await button.focus();await expect(button).toBeFocused();await expect(button).toHaveAccessibleDescription(/UTC · .*paid \$/);
  const selected=page.locator('svg .market-chart-entry[data-selected=true]');await expect(selected).toHaveCount(1);
  expect(await selected.getAttribute('data-entry-key')).toBe(await button.getAttribute('data-entry-key'));
  await expect(page.locator('.market-chart-entry-selection')).toHaveCount(1);
  const tooltip=button.locator('.market-chart-you-tip');await expect(tooltip).toBeVisible();
  const tipBox=await tooltip.boundingBox();expect(tipBox).not.toBeNull();expect(tipBox!.width).toBeGreaterThan(160);
  expect(await tooltip.evaluate(element=>element.scrollWidth-element.clientWidth)).toBeLessThanOrEqual(1);
  expect(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth)).toBeLessThanOrEqual(1);
 }
 await page.locator('.market-chart').screenshot({path:info.outputPath(`production-chart-avg-you-${width}-text200.png`)});
 expect(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth)).toBeLessThanOrEqual(1);
});

for(const [width,height] of [[320,700],[390,844]])test(`leaderboard rank six remains clear of sticky You at ${width}px`,async({page},info)=>{
 await page.setViewportSize({width,height});await page.goto('/e2e/fixtures/fp029-leaderboard.html');
 const row=page.locator('.lb-table tbody tr.lb-row').nth(5),you=page.getByRole('group',{name:'Your position in this ranking'});
 await expect(row).toBeVisible();await expect(you).toBeVisible();
 const initial=await row.boundingBox();if(initial!.y<0||initial!.y+initial!.height>height)await row.scrollIntoViewIfNeeded();
 await page.screenshot({path:info.outputPath(`leaderboard-row-six-${width}.png`),fullPage:false});
 await row.screenshot({path:info.outputPath(`leaderboard-row-six-detail-${width}.png`)});
 await you.screenshot({path:info.outputPath(`leaderboard-sticky-you-${width}.png`)});
 const a=await row.boundingBox(),b=await you.boundingBox();expect(a).not.toBeNull();expect(b).not.toBeNull();
 expect(a!.y).toBeGreaterThanOrEqual(0);expect(a!.y+a!.height).toBeLessThanOrEqual(height+1);
 expect(Math.min(a!.x+a!.width,b!.x+b!.width)-Math.max(a!.x,b!.x)>1&&Math.min(a!.y+a!.height,b!.y+b!.height)-Math.max(a!.y,b!.y)>1).toBe(false);
});

test('two- and three-outcome markers survive grayscale and color-vision simulation',async({page},info)=>{
 await page.setViewportSize({width:390,height:844});await open(page);await seek(page,30);
 const cdp=await page.context().newCDPSession(page);
 try{
  for(const key of ['eq-arg-h1','mw-ft']){
   await select(page,key);const count=key==='mw-ft'?3:2;
   await expect(page.locator('.ticket-outcomes')).toHaveAttribute('data-count',String(count));
   const roles=await page.locator('.ticket-outcomes [data-outcome-role]').evaluateAll(elements=>elements.map(el=>{const marker=el.querySelector('.ui-outcome-marker')!;const style=getComputedStyle(marker);return {role:el.getAttribute('data-outcome-role'),color:style.backgroundColor,radius:style.borderRadius,clip:style.clipPath,transform:style.transform};}));
   expect(new Set(roles.map(role=>role.color)).size).toBe(count);
   expect(new Set(roles.map(role=>`${role.radius}|${role.clip}|${role.transform}`)).size).toBe(count);
   const rowRoles=await page.locator('.ds35-mm-row[aria-current=true] .ds35-mm-out[data-outcome-role]').evaluateAll(elements=>elements.map(el=>{const style=getComputedStyle(el.querySelector('i')!);return {role:el.getAttribute('data-outcome-role'),color:style.backgroundColor,shape:`${style.borderRadius}|${style.clipPath}|${style.transform}`};}));
   expect(rowRoles).toHaveLength(count);
   expect(new Set(rowRoles.map(role=>role.color)).size).toBe(count);
   expect(new Set(rowRoles.map(role=>role.shape)).size).toBe(count);
   for(const [mode,vision] of [['grayscale','achromatopsia'],['deuteranopia','deuteranopia']] as const){
    await cdp.send('Emulation.setEmulatedVisionDeficiency',{type:vision});
    await page.screenshot({path:info.outputPath(`${key}-${mode}-viewport.png`),fullPage:false});
    await page.screenshot({path:info.outputPath(`${key}-${mode}-full.png`),fullPage:true});
   }
  }
 }finally{await cdp.send('Emulation.setEmulatedVisionDeficiency',{type:'none'});}
});
