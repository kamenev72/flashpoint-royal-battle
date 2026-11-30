import {expect,test,type Page,type TestInfo} from '@playwright/test';
import {DEFAULT_TOLERANCE_BPS,verifyNativeTerms,type AnalyticsHistoryRow} from '@flashpoint/client';
import type {Fp039Port} from './fixtures/fp039-bridge';
import {exact64,trunc3,round3,forbiddenAfter,findLeaks,findSurfaceLeaks,CURRENT_MONEY_SELECTORS,CURRENT_ROI_SELECTOR,CURRENT_QUESTION_SELECTOR,CURRENT_RULES_QUESTION_SELECTOR,STRUCTURAL_COUNT_SELECTORS,type CurrentMoneyContext,type DOMSurface} from '../tests/fixtures/chart-history';
import {formatSharesQ64,formatUsd,formatUsdExact2} from '../src/display/format';
import {formatTokensFloorQ64,formatTokensQ64} from '../src/display/tokens';
import {formatMultiple,roiDisplay,signedUsd,usd} from '../src/display/roi-display';
import {estimatePayout,payoutPerShareQ64} from '../src/purchases/payout-estimate';
import {fixed} from '../src/purchases/position-text';
import {minuteLabel} from '../src/markets/time-control';
import {priceScale} from '../src/markets/chart-price-scale';
import {WALLET} from './fixtures/fp039-constants';
test.use({viewport:{width:1512,height:860}});
test('MODEL scrubber keeps real axis labels collision-free after the scheduled frame at 320px and 200% text',async({page})=>{
 await page.setViewportSize({width:320,height:800});
 await page.goto('/e2e/fixtures/fp039-match.html');await expect(page.locator('[data-script-ready]')).toBeVisible();
 await page.addStyleTag({content:'html{font-size:200% !important}'});
 await page.evaluate(()=>window.fp039.control.setFollow(false));
 await page.evaluate(async()=>window.fp039.seek(90,'post'));
 const geometry=await page.locator('.ds35-scrub-rail').evaluate(root=>{
  const box=root.getBoundingClientRect(),labels=[...root.querySelectorAll<HTMLElement>('.ds35-scrub-gl')].map(node=>({node,rect:node.getBoundingClientRect()}));
  const ticks=[...root.querySelectorAll<HTMLElement>('.ds35-scrub-tk')].map(node=>{
   const rect=node.getBoundingClientRect(),overlap=labels.some(({rect:label})=>label.width>0&&label.left<rect.right+4&&label.right>rect.left-4&&label.top<rect.bottom&&label.bottom>rect.top);
   return {text:node.textContent,overlap,hidden:node.hasAttribute('data-collide')};
  });
  const clamps=labels.map(({node,rect})=>{
   const at=parseFloat(node.style.left)/100*box.width,expected=!rect.width||!box.width?'':at-rect.width/2<0?'start':at+rect.width/2>box.width?'end':'';
   return {text:node.textContent,expected,actual:node.dataset.clamp??''};
  });
  return {ticks,clamps,documentWidth:document.documentElement.scrollWidth,viewport:innerWidth};
 });
 expect(geometry.ticks.map(tick=>tick.text)).toEqual(['KO','HT','FT']);
 for(const tick of geometry.ticks)expect(tick.hidden,`axis tick ${tick.text}`).toBe(tick.overlap);
 expect(geometry.clamps.length).toBeGreaterThan(1);
 for(const label of geometry.clamps)expect(label.actual,`goal ${label.text}`).toBe(label.expected);
 expect(geometry.documentWidth).toBeLessThanOrEqual(geometry.viewport+1);
});
test('MODEL late goal labels and resolved podium stay inside 320px at 200% text',async({page})=>{
 await page.setViewportSize({width:320,height:800});
 await page.goto('/e2e/fixtures/fp039-match.html');await expect(page.locator('[data-script-ready]')).toBeVisible();
 await page.addStyleTag({content:'html{font-size:200% !important}'});
 await page.evaluate(async()=>window.fp039.seek(90,'post'));
 const markers=page.getByTestId('goal-marker');await expect(markers.first()).toBeVisible();
 const bounds=await markers.evaluateAll(nodes=>nodes.map(node=>{
  const text=node.querySelector('text')!,svg=(node as SVGGElement).ownerSVGElement!,ink=text.getBoundingClientRect(),plot=svg.getBoundingClientRect();
  return {label:text.textContent,anchor:text.getAttribute('text-anchor'),left:ink.left,right:ink.right,plotLeft:plot.left,plotRight:plot.right};
 }));
 expect(bounds.some(item=>item.label==='2-2 88′')).toBe(true);
 for(const item of bounds){expect(item.left,`goal ${item.label} left`).toBeGreaterThanOrEqual(item.plotLeft-1);expect(item.right,`goal ${item.label} right`).toBeLessThanOrEqual(item.plotRight+1);}
 const width=await page.evaluate(()=>({document:document.documentElement.scrollWidth,viewport:window.innerWidth}));
 expect(width.document).toBeLessThanOrEqual(width.viewport+1);
});
test('MODEL offscreen chart table keeps every accessible price through selection and rewind',async({page})=>{
 test.setTimeout(120000);
 await page.setViewportSize({width:320,height:760});
 await page.goto('/e2e/fixtures/fp039-match.html');await expect(page.locator('[data-script-ready]')).toBeVisible();
 await page.addStyleTag({content:'html{font-size:200% !important}'});
 await page.evaluate(async()=>window.fp039.seek(90,'post'));
 const table=page.getByRole('table',{name:/MODEL curve price data/});
 const hidden=page.locator('.market-chart-table.ui-visually-hidden');
 const cdp=await page.context().newCDPSession(page);await cdp.send('Accessibility.enable');
 type AXNode=Readonly<{nodeId:string;childIds?:readonly string[];role?:Readonly<{value:string}>;name?:Readonly<{value:string}>;ignored?:boolean}>;
 const nativeCells=async()=>{
  const {nodes}=await cdp.send('Accessibility.getFullAXTree') as {nodes:AXNode[]};
  const tables=nodes.filter(node=>!node.ignored&&node.role?.value==='table'&&node.name?.value.startsWith('MODEL curve price data'));
  expect(tables).toHaveLength(1);
  const byId=new Map(nodes.map(node=>[node.nodeId,node]));const names:string[]=[];
  const visit=(id:string)=>{const node=byId.get(id);if(!node)return;if(!node.ignored&&node.role?.value==='cell')names.push(node.name?.value??'');for(const child of node.childIds??[])visit(child);};
  visit(tables[0]!.nodeId);return names;
 };
 const evidence=async()=>{
  const rows=hidden.locator('tbody tr'),count=await rows.count();
  expect(count).toBeGreaterThan(100);expect(await table.getByRole('row').count()).toBe(count+1);
  const cells=await hidden.locator('tbody td').allTextContents();
  expect(await table.getByRole('cell').allTextContents()).toEqual(cells);
  expect(await nativeCells()).toEqual(cells);
  return {count,first:await rows.first().textContent(),last:await rows.last().textContent(),cells};
 };
 const initial=await evidence();
 const geometry=await hidden.evaluate(element=>{const rect=element.getBoundingClientRect(),style=getComputedStyle(element);return {top:rect.top,viewport:innerHeight,position:style.position,contentVisibility:style.contentVisibility};});
 expect(geometry.top).toBeGreaterThan(geometry.viewport);expect(geometry.position).toBe('fixed');expect(geometry.contentVisibility).toBe('visible');
 await select(page,'mw-ft');await page.evaluate(()=>new Promise<void>(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve()))));const firstMarket=await evidence();
 const firstRow=await hidden.locator('tbody tr').first().elementHandle();expect(firstRow).not.toBeNull();
 await select(page,'lead-ft');await page.evaluate(()=>new Promise<void>(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve()))));const secondMarket=await evidence();
 expect(await hidden.locator('tbody tr').first().evaluate((row,prior)=>row===prior,firstRow)).toBe(true);
 await select(page,'mw-ft');await page.evaluate(()=>new Promise<void>(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve()))));expect(await evidence()).toEqual(firstMarket);
 expect(secondMarket.count).not.toBe(firstMarket.count);
 await page.evaluate(()=>window.fp039.control.setFollow(false));await seek(page,30);const past=await evidence();await seek(page,90,'post');expect((await evidence()).count).toBeGreaterThan(past.count);await seek(page,30);expect(await evidence()).toEqual(past);
 const settings=page.getByRole('button',{name:'Chart settings',exact:true});await settings.focus();await page.keyboard.press('Enter');
 const toggle=page.getByRole('checkbox',{name:'Table view',exact:true});await toggle.focus();await page.keyboard.press('Space');await expect(toggle).toBeChecked();await page.keyboard.press('Escape');await expect(settings).toBeFocused();
 const visible=page.locator('.market-chart-table:not(.ui-visually-hidden)');await expect(visible).toBeVisible();expect(await visible.locator('tbody tr').count()).toBe(past.count);
 expect(await nativeCells()).toEqual(await visible.locator('tbody td').allTextContents());
 expect(await visible.evaluate(element=>({position:getComputedStyle(element).position,contentVisibility:getComputedStyle(element).contentVisibility}))).toEqual({position:'static',contentVisibility:'visible'});
 const scroll=visible.getByRole('region',{name:/scrollable/});await scroll.evaluate(element=>{element.scrollLeft=64;(element as HTMLElement).focus();});await expect(scroll).toBeFocused();
 expect(await scroll.evaluate(element=>element.scrollLeft)).toBeGreaterThan(0);
 await seek(page,35);await expect(scroll).toBeFocused();expect(await scroll.evaluate(element=>element.scrollLeft)).toBeGreaterThan(0);expect(await nativeCells()).toEqual(await visible.locator('tbody td').allTextContents());
 await seek(page,30);await expect(scroll).toBeFocused();expect(await scroll.evaluate(element=>element.scrollLeft)).toBeGreaterThan(0);expect(await nativeCells()).toEqual(await visible.locator('tbody td').allTextContents());
 await settings.focus();await page.keyboard.press('Enter');const again=page.getByRole('checkbox',{name:'Table view',exact:true});await again.focus();await page.keyboard.press('Space');await expect(again).not.toBeChecked();await page.keyboard.press('Escape');expect(await evidence()).toEqual(past);
 expect(await page.evaluate(()=>document.documentElement.scrollWidth-window.innerWidth)).toBeLessThanOrEqual(1);
 expect(initial.count).toBeGreaterThan(0);
 await cdp.detach();
});
for(const width of [320,390,768])test(`MODEL resolved podium keeps exact profits readable at ${width}px and 200% text`,async({page})=>{
 await page.setViewportSize({width,height:900});
 await page.goto('/e2e/fixtures/fp039-match.html');await expect(page.locator('[data-script-ready]')).toBeVisible();
 await page.addStyleTag({content:'html{font-size:200% !important}'});
 await page.evaluate(async()=>window.fp039.seek(90,'post'));
 const podium=page.getByRole('list',{name:'Highest multiples podium'});await expect(podium).toBeVisible();
 const profits=await podium.locator('.ds35-result-profit').evaluateAll(elements=>elements.map(element=>{
  const text=element.firstChild;if(!(text instanceof Text))throw Error('Missing profit text');
  const value=element.textContent??'',amount=value.match(/^[+−-]?\$[\d,]+\.\d{2}/)?.[0];if(!amount)throw Error(`Invalid profit: ${value}`);
  const range=document.createRange();range.setStart(text,0);range.setEnd(text,amount.length);
  const card=element.closest('.result-card')?.getBoundingClientRect();if(!card)throw Error('Missing result card');
  return {value,amount,amountRects:[...range.getClientRects()].map(rect=>({left:rect.left,right:rect.right})),cardLeft:card.left,cardRight:card.right,scrollWidth:element.scrollWidth,clientWidth:element.clientWidth};
 }));
 expect(profits).toHaveLength(3);
 for(const profit of profits){
  expect(profit.value).toBe(`${profit.amount} profit`);
  expect(profit.amountRects,`unbroken amount ${profit.value}`).toHaveLength(1);
  expect(profit.amountRects[0]!.left,profit.value).toBeGreaterThanOrEqual(profit.cardLeft-1);
  expect(profit.amountRects[0]!.right,profit.value).toBeLessThanOrEqual(profit.cardRight+1);
  expect(profit.scrollWidth-profit.clientWidth,profit.value).toBeLessThanOrEqual(1);
 }
 expect(await page.evaluate(()=>document.documentElement.scrollWidth-window.innerWidth)).toBeLessThanOrEqual(1);
});
type QuoteCapture=Readonly<{gross:string;prevShares:string;preP:string;postR:string;net:string;postS:string;shares:string;postP:string;averagePrice:string}>;
type RoiBasis=Readonly<{wallet:string;view:'positions'|'holders';numerator:string;denominator:string}>;
type TabCounts=Readonly<{positions:string|null;holders:string|null;activity:string|null}>;
type TicketCapture=Readonly<{shown:boolean;stale:boolean;actionable:boolean;done:boolean;at:string;asOf:string|null;tolerance:string|null}>;
type Capture=Readonly<{snapshot:ReturnType<Fp039Port['state']>;selectedOutcome:number|null;quote:QuoteCapture|null;roi:readonly RoiBasis[];tabCounts:TabCounts;ticket:TicketCapture;axis:Readonly<{width:number;textScale:number;ticks:readonly Readonly<{visual:string;aria:string;title:string}>[];desc:string|null}>;surfaces:readonly DOMSurface[]}>;
type LeakCaptureWindow=Window&{fp039LeakCapture:()=>Capture};
async function open(page:Page){await page.goto('/e2e/fixtures/fp039-match.html');await expect(page.locator('[data-script-ready]')).toBeVisible();await installCapture(page);}
async function seek(page:Page,m:number,sub?:'pre'|'post'){await page.evaluate(async({m,sub})=>window.fp039.seek(m,sub),{m,sub});}
async function select(page:Page,key:string){const id=await page.evaluate(key=>window.fp039.markets().find(m=>m.key===key)!.marketId,key);expect(await page.evaluate(id=>window.fp039.control.selectMarket(id),id)).toBe(true);return id;}
async function buy(page:Page){const before=await page.evaluate(()=>window.fp039.journal().length);await page.getByRole('textbox',{name:/Amount TEST USDC/}).fill('25');await expect(page.locator('.trade-buy-action')).toBeEnabled();await page.locator('.trade-buy-action').click();const dialog=page.getByRole('dialog');await expect(dialog).toContainText(/no funds move/i);await dialog.getByRole('button',{name:'Confirm simulation',exact:true}).click();await expect.poll(()=>page.evaluate(()=>window.fp039.journal().length)).toBe(before+1);}
/** One synchronous collector is shared by stop scans and every backward animation frame. */
async function installCapture(page:Page){await page.evaluate(({selectors,roiSelector})=>{
 (window as unknown as LeakCaptureWindow).fp039LeakCapture=()=>{
  const snapshot=window.fp039.state(),surfaces:DOMSurface[]=[],counts=new Map(selectors.map(selector=>[selector,document.querySelectorAll(selector).length])),roi:RoiBasis[]=[];let elementId=0,quote:QuoteCapture|null=null,tabCounts:TabCounts={positions:null,holders:null,activity:null};
  const amount=document.querySelector<HTMLInputElement>('.ticket-amount input')?.value,chosen=document.querySelector<HTMLButtonElement>('.ticket-outcomes button[aria-checked=true]');
  const selectedOutcome=chosen&&/^\d+$/.test(chosen.value)?Number(chosen.value):null;
  if(amount==='25'&&chosen&&snapshot.selectedMarketId){const timeline=window.fp039.timeline(),key=timeline.keyOf(snapshot.selectedMarketId);if(key)try{
   const stop=timeline.stopAt(snapshot.committed.minute,snapshot.committed.sub??undefined);if(timeline.market(key,stop,snapshot.tick??0).status!=='open')throw Error('No open MODEL quote');const fill=timeline.previewBuy({market:key,outcome:Number(chosen.value),grossMicro:25_000_000n,stop,tick:snapshot.tick??0});
   quote={gross:'25000000',prevShares:String(fill.prevShares),preP:String(fill.preP),postR:String(fill.postR),net:String(fill.net),postS:String(fill.postS),shares:String(fill.shares),postP:String(fill.postP),averagePrice:String(fill.averagePriceMicroPerShare)};
  }catch{/* A closed or paused market has no current engine quote. */}}
  if(snapshot.selectedMarketId)try{
   const data=window.fp039.analyticsAt(snapshot.selectedMarketId),selected=Number(chosen?.value??0);
   const currentRows=(collection:typeof data.positions|undefined):string|null=>{if(!collection||collection.page.availability!=='available'||!collection.page.coverage.complete||!/^(0|[1-9]\d{0,14})$/.test(collection.page.total_rows)||collection.rows.length>Number(collection.page.total_rows))return null;return Number(collection.page.total_rows).toLocaleString('en-US');};
   tabCounts={positions:currentRows(data.positions),holders:currentRows(data.holdersByOutcome.get(selected)),activity:currentRows(data.activity)};
   for(const row of data.positions.rows)if(row.kind==='position'&&row.status!=='resolved'&&row.status!=='void'&&row.availability==='available'&&row.indicative_availability==='available'&&row.reference_change_num!==null&&row.reference_change_den_micro!==null)roi.push({wallet:row.wallet,view:'positions',numerator:row.reference_change_num,denominator:row.reference_change_den_micro});
   for(const row of data.holdersByOutcome.get(selected)?.rows??[])if(row.kind==='position'&&row.status!=='resolved'&&row.status!=='void'&&row.availability==='available'){
    const outcome=row.outcomes.find(item=>item.outcome_id===String(selected));if(outcome?.reference_change_num!==null&&outcome?.reference_change_num!==undefined&&outcome.reference_change_den_micro!==null&&outcome.reference_change_den_micro!==undefined)roi.push({wallet:row.wallet,view:'holders',numerator:outcome.reference_change_num,denominator:outcome.reference_change_den_micro});
   }
  }catch{/* An unborn market has no committed analytics rows. */}
  const summary=document.querySelector<HTMLElement>('.trade-summary'),action=document.querySelector<HTMLButtonElement>('.trade-buy-action');
  const detail=(name:string)=>[...document.querySelectorAll<HTMLElement>('.ticket-details dt')].find(node=>node.textContent===name)?.nextElementSibling?.textContent??null;
  const ticket:TicketCapture={shown:!!summary,stale:summary?.hasAttribute('data-stale')??false,actionable:!!action&&!action.disabled&&action.getAttribute('aria-disabled')!=='true',done:action?.hasAttribute('data-done')??false,at:document.querySelector('.ticket-model-at')?.textContent??'',asOf:detail('As of'),tolerance:detail('Tolerance')};
  const svg=document.querySelector<SVGSVGElement>('svg[data-point-count]'),tickNodes=[...svg?.querySelectorAll<SVGTextElement>('g > text.market-chart-axis[aria-label]')??[]],tickIndices=new Map(tickNodes.map((node,index)=>[node,index]));
  const axis={width:svg?.viewBox.baseVal.width??0,textScale:Number.parseFloat(getComputedStyle(document.documentElement).fontSize)/16,ticks:tickNodes.map(node=>({visual:node.textContent??'',aria:node.getAttribute('aria-label')??'',title:node.parentElement?.querySelector(':scope > title')?.textContent??''})),desc:svg?.querySelector(':scope > desc')?.textContent??null};
  for(const el of document.querySelectorAll('body *')){
   if(el.closest('script,style'))continue;
   const selector=selectors.find(selector=>el.matches(selector))??el.tagName.toLowerCase(),parentText=el.textContent??'',rateParent=el.parentElement?.textContent??'',leaf=el.children.length===0;
   const numericUnit:DOMSurface['numericUnit']=!leaf?undefined:el.matches('.trade-amount-chips button')&&/^\+\d+$/.test(parentText)?'quick-usdc-amount':el.matches('.market-table td:first-child')&&/^\d+′ · #\d+$/.test(parentText)?'chart-event-sequence':el.matches('.analytics-wallet a[data-short=true]')&&/^T-\d+$/.test(parentText)?'trader-ordinal':el.matches('.ds35-scrub-label,.ds35-scrub-gl small')&&/^\d+′$/.test(parentText)?'replay-event':el.matches('.ds35-scrub-gl b')&&/^\d+–\d+$/.test(parentText)?'replay-event':/^\d+(?:\.\d+)?$/.test(parentText)&&/^[-+]?\d+(?:\.\d+)?%$/.test(rateParent)?'percent':/^\d+$/.test(parentText)&&/^\d+ bps$/.test(rateParent)?'rate':undefined;
   const tickNode=el.matches('text.market-chart-axis[aria-label]')?el:el.matches('title')?el.parentElement?.querySelector(':scope > text.market-chart-axis[aria-label]'):null,axisIndex=tickNode?tickIndices.get(tickNode as SVGTextElement):undefined;
   const row=selector===roiSelector?el.closest('tr'):null,href=row?.querySelector<HTMLAnchorElement>('.analytics-wallet a[href^="/profiles/"]')?.getAttribute('href'),rowWallet=href?.slice('/profiles/'.length),rowView=row?.closest('table.dt-positions')?'positions' as const:row?.closest('table.dt-holders')?'holders' as const:undefined;
   const moneyRole=el.matches('.ticket-details dd')&&el.previousElementSibling?.textContent==='Minimum tokens'?'ticket-minimum' as const:el.matches('.ticket-details > p')&&parentText.startsWith('Price impact: ')?'ticket-impact' as const:undefined;
   const tabLabel=el.matches('.ui-tabs-count')?el.closest('button[role="tab"]')?.textContent??'':'';
   const tabCountRole=tabLabel.startsWith('Top Holders')?'holders' as const:tabLabel.startsWith('Positions')?'positions' as const:tabLabel.startsWith('Activity')?'activity' as const:undefined;
   const context={selector,elementId:++elementId,parentText,childElementCount:el.children.length,selectorCount:counts.get(selector)??0,...(rowWallet&&rowView?{rowWallet,rowView}:{}),...(moneyRole?{moneyRole}:{}),...(tabCountRole?{tabCountRole}:{}),...(numericUnit?{numericUnit}:{}),...(axisIndex===undefined?{}:{axisIndex})};
   // React can split a cash string into adjacent text nodes; qualify only its whole leaf text.
   if(el.children.length===0)surfaces.push({...context,kind:'text',value:parentText,attributeName:null});
   else for(const child of el.childNodes)if(child.nodeType===Node.TEXT_NODE)surfaces.push({...context,kind:'text',value:child.textContent??'',attributeName:null});
   for(const attribute of el.attributes)if(['aria-label','aria-valuetext','title','alt'].includes(attribute.name)||attribute.name.startsWith('data-'))surfaces.push({...context,kind:'attribute',value:attribute.value,attributeName:attribute.name});
  }
  return {snapshot,selectedOutcome,quote,roi,tabCounts,ticket,axis,surfaces};
 };
},{selectors:[...Object.values(CURRENT_MONEY_SELECTORS),CURRENT_ROI_SELECTOR,CURRENT_QUESTION_SELECTOR,CURRENT_RULES_QUESTION_SELECTOR,...STRUCTURAL_COUNT_SELECTORS],roiSelector:CURRENT_ROI_SELECTOR});}
async function capture(page:Page){return page.evaluate(()=>(window as unknown as LeakCaptureWindow).fp039LeakCapture());}
async function reference(page:Page){const raw=await page.evaluate(()=>{
 const t=window.fp039.timeline();return {stops:t.stops.map(s=>({minute:s.minute,sub:s.sub,index:s.index})),kickoff:String(window.fp039.kickoffUnix()),markets:t.markets.map(m=>({key:m.key,marketId:m.marketId,birth:m.birthStop,settle:m.settleStop,question:window.fp039.control.markets.find(row=>row.marketId===m.marketId)!.question,nativeTerms:m.row,rows:window.fp039.marketRows(m.marketId),events:t.history(m.key).map(e=>({stop:e.stop,pool:String(e.reserveAfter)})),states:t.stops.map(s=>{
  const position=t.position(m.key,s.index),model=t.market(m.key,s.index);return {stop:s.index,status:model.status,pauseReason:model.pauseReason,answer:model.pending.kind==='winner'&&(model.result?.kind==='resolved'||model.pauseReason==='answer_known')?model.pending.index:null,reserve:String(model.reserveR),supplies:model.outcomes.map(outcome=>String(outcome.s)),gross:position?.grossPaid.toString()??null,sides:t.sides(m.key,s.index).map(side=>({price:String(side.priceQ64),multiple:side.multipleBps?.toString()??null})),position:position?.legs.map(leg=>({outcome:leg.outcome,shares:String(leg.shares),gross:String(leg.gross),payout:leg.payoutIfWinsNow?.toString()??null,value:leg.valueEstimateMicro?.toString()??null,delta5:t.payoutDelta5(m.key,s.index,leg.outcome)?.toString()??null}))??[]};
 })})),goals:t.moments.filter(m=>m.kind==='goal').map(m=>({stop:m.stop,team:m.kind==='goal'?m.team:'',score:m.kind==='goal'?[...m.score]:[]}))};
});const markets=await Promise.all(raw.markets.map(async({nativeTerms,...market})=>({...market,rulesQuestion:(await verifyNativeTerms(nativeTerms,{mode:'direct'})).question})));return {...raw,markets};}
type Reference=Awaited<ReturnType<typeof reference>>;
const Q64=1n<<64n;
function entryPrice(gross:string,shares:string):bigint|null {const quantity=BigInt(shares);return quantity>0n?BigInt(gross)*Q64*Q64/(1_000_000n*quantity):null;}
/** The domain is built from independently admitted engine rows, not from a displayed Y token. */
function expectedAxis(ref:Reference,captured:Capture,frameIndex:number):readonly Readonly<{exact:string;visual:string}>[]{
 const market=ref.markets.find(item=>item.marketId===captured.snapshot.selectedMarketId),state=market?.states[frameIndex];if(!market||!state||captured.selectedOutcome===null)return [];
 const at=ref.stops[frameIndex]!;if(at.minute===0&&at.sub==='pre')return [];
 const closed=market.states.slice(0,frameIndex+1).find(item=>item.status==='resolved'||item.status==='void'||(item.status==='paused'&&item.pauseReason!=='var_review'));
 const cutoffStop=closed?ref.stops[closed.stop]!:at,cutoff=BigInt(ref.kickoff)+BigInt(cutoffStop.minute*60-(cutoffStop.sub==='pre'?1:0));
 const past=market.rows.filter((row):row is AnalyticsHistoryRow=>row.kind==='history'&&row.block_time!==null&&BigInt(row.block_time)<=cutoff);
 const own=past.filter(row=>row.event_kind==='Bought'&&row.outcome_id===String(captured.selectedOutcome)&&row.authority===WALLET&&row.availability==='available'&&row.gross_micro!==null&&row.shares_q64!==null&&BigInt(row.shares_q64)>0n);
 const basis=own.map(row=>entryPrice(row.gross_micro!,row.shares_q64!)).filter((price):price is bigint=>price!==null),gross=own.reduce((sum,row)=>sum+BigInt(row.gross_micro!),0n),shares=own.reduce((sum,row)=>sum+BigInt(row.shares_q64!),0n),average=own.length?entryPrice(String(gross),String(shares)):null;
 const payout=state.answer!==null&&average!==null?payoutPerShareQ64({reserveR:BigInt(state.reserve),supply:BigInt(state.supplies[state.answer]!)}):null;
 const settle=payout===null?null:state.answer===captured.selectedOutcome?payout:0n;
 const prices=[...(settle===null?[]:[settle]),...past.filter(row=>row.availability==='available'&&row.stored_p_q64!==null).map(row=>BigInt(row.stored_p_q64!)),...basis,...(average===null?[]:[average])];if(!prices.length)return [];
 const scale=priceScale(prices),width=captured.axis.width||640,textScale=captured.axis.textScale,narrow=width<480,left=Math.min(width-10-160,Math.max(narrow?78:84,Math.ceil((narrow?7:9)*6.7*textScale)+16)),chars=Math.max(3,Math.floor((left-16)/(6.7*textScale)));
 return scale.exact.map((exact,index)=>{const label=scale.labels[index]!;if(label.length<=chars)return {exact,visual:label};if(exact.length<=chars)return {exact,visual:exact};const micro=scale.microTicks[index]!;if(micro===0n)return {exact,visual:'0'};const digits=micro.toString(),compact=`≈${digits[0]}e${digits.length-7}`;return {exact,visual:compact.length<=chars?compact:'≈…'};});
}
function axisMismatches(captured:Capture,current:CurrentMoneyContext):string[]{
 if(!captured.axis.width)return current.axis?.length?['Y axis missing despite admitted price']:[];
 const expected=current.axis??[],actual=captured.axis.ticks;
 const rows=expected.map(tick=>({visual:tick.visual,aria:`${tick.exact} USDC per 1K tokens`,title:`Y axis ${tick.exact} USDC per 1K tokens`}));
 const issues=JSON.stringify(actual)===JSON.stringify(rows)?[]:[`Y axis expected ${JSON.stringify(rows)}, got ${JSON.stringify(actual)}`];
 const desc=expected.length?`Y axis ticks: ${expected.map(tick=>tick.exact).join(', ')} USDC per 1K tokens.`:'Y axis awaits a past price.';
 if(!captured.axis.desc?.includes(desc))issues.push(`Y desc missing ${desc}`);
 return issues;
}
/** Expectations come from the selected market at the captured committed stop, never from DOM. */
function currentMoney(ref:Reference,captured:Capture,frameIndex:number):CurrentMoneyContext{
 const committed=ref.stops.find(stop=>stop.minute===captured.snapshot.committed.minute&&stop.sub===captured.snapshot.committed.sub),committedIndex=committed?.index??-1,expected:{selector:string;text:string;parentText?:string;childElementCount?:number}[]=[];
 let impactBps:bigint|null=null;
 const market=ref.markets.find(market=>market.marketId===captured.snapshot.selectedMarketId),state=market?.states.find(state=>state.stop===committedIndex),hero=state?.position.find(leg=>BigInt(leg.shares)>0n);
 if(state&&BigInt(state.reserve)>0n)expected.push({selector:CURRENT_MONEY_SELECTORS.pool,text:formatUsd(BigInt(state.reserve)).replace(/^\$/,'')});
 if(state&&(state.status==='open'||state.status==='paused')&&hero&&hero.payout!==null&&state.gross!==null){
  const payout=BigInt(hero.payout),gain=payout-BigInt(hero.gross);
  expected.push({selector:CURRENT_MONEY_SELECTORS.payout,text:`≈ ${usd(payout)}`},{selector:CURRENT_MONEY_SELECTORS.gain,text:`${signedUsd(gain)} · ${roiDisplay(gain,BigInt(hero.gross)).text}`});
  if(hero.delta5!==null&&BigInt(hero.delta5)>0n)expected.push({selector:CURRENT_MONEY_SELECTORS.delta5,text:`▲ +${usd(BigInt(hero.delta5))} in 5′`});
 }
 if(captured.quote){const q=captured.quote,gross=BigInt(q.gross),shares=BigInt(q.shares),estimate=estimatePayout({gross,prev:BigInt(q.prevShares),preP:BigInt(q.preP),event:{postR:BigInt(q.postR),net:BigInt(q.net),postS:BigInt(q.postS),shares,postP:BigInt(q.postP)}}),avg=fixed(BigInt(q.averagePrice),1_000_000n,3),delta=estimate.payoutDelta;impactBps=estimate.impactBps;
  expected.push({selector:CURRENT_MONEY_SELECTORS.ticketTokens,text:formatTokensQ64(shares)},{selector:CURRENT_MONEY_SELECTORS.ticketAvg,text:avg,parentText:`$${avg} / 1K tokens`,childElementCount:1},{selector:CURRENT_MONEY_SELECTORS.ticketPayout,text:`≈ ${delta<0n?'−':''}${usd(delta).slice(1)}`},{selector:CURRENT_MONEY_SELECTORS.ticketGain,text:estimate.multiplierBps===null?`Your total ≈ ${usd(estimate.payoutIfWinsNow).slice(1)}`:`${signedUsd(delta-gross)} · ${formatMultiple(estimate.multiplierBps,10_000n)}`});
 }
 const roi=captured.roi.filter(item=>/^-?\d+$/.test(item.numerator)&&/^\d+$/.test(item.denominator)&&BigInt(item.denominator)>0n).map(item=>({wallet:item.wallet,view:item.view,text:roiDisplay(BigInt(item.numerator),BigInt(item.denominator)).text}));
 const currentAt=`At ${minuteLabel(captured.snapshot.committed)} · MODEL`,currentAsOf=`As of MODEL · ${minuteLabel(captured.snapshot.committed)}`;
 const boundTicket=captured.quote&&captured.ticket.shown&&!captured.ticket.stale&&captured.ticket.at===currentAt&&captured.ticket.asOf===currentAsOf&&captured.ticket.tolerance===`${DEFAULT_TOLERANCE_BPS} bps`;
 const minimumTokens=boundTicket?formatTokensFloorQ64(BigInt(captured.quote!.shares)*BigInt(10000-DEFAULT_TOLERANCE_BPS)/10000n):null;
 const birthCounts=new Map<number,number>();for(const item of ref.markets)if(item.birth<=frameIndex)birthCounts.set(item.birth,(birthCounts.get(item.birth)??0)+1);
 const birthPhrases=[...new Set([...birthCounts.values()].filter(count=>count>1).map(count=>`${count} new markets`))];
 return {frameIndex,committedIndex,expected,question:market&&market.birth<=frameIndex?market.question:null,rulesQuestion:market&&market.birth<=frameIndex?market.rulesQuestion:null,minimumTokens,impactText:boundTicket&&impactBps!==null?`Price impact: ${impactBps} bps`:null,birthPhrases,tabCounts:captured.tabCounts,roi,axis:expectedAxis(ref,captured,frameIndex)};
}
function forbiddenAt(ref:Reference,stop:number){
 const at=ref.stops[stop],cutoff=BigInt(ref.kickoff)+BigInt(at.minute*60-(at.sub==='pre'?1:0)),past=new Set<string>(),future=new Set<string>();
 const add=(s:number,values:readonly string[])=>{for(const value of values)(s<=stop?past:future).add(value);};
 for(const market of ref.markets){
  // Existing chart helper covers exact64, trunc3, round3 and formatSharesQ64(p,3).
  const history=market.rows.filter((row):row is AnalyticsHistoryRow=>row.kind==='history');
  for(const value of forbiddenAfter(history,cutoff))future.add(value);
  for(const row of history)if(row.block_time!==null&&BigInt(row.block_time)<=cutoff&&row.stored_p_q64!==null){const p=BigInt(row.stored_p_q64);for(const value of [row.stored_p_q64,exact64(p),trunc3(p),round3(p),formatSharesQ64(p,3)])past.add(value);}
  add(market.birth,[market.question]);if(market.settle!==null)add(market.settle,['Won','Lost','Refund','MODEL settlement','Market resolved']);
  for(const event of market.events)if(BigInt(event.pool)>0n)add(event.stop,[formatUsdExact2(BigInt(event.pool)),formatUsd(BigInt(event.pool)).replace(/^\$/,'')]);
  for(const s of market.states){for(const side of s.sides)if(side.multiple!==null){const n=fixed(BigInt(side.multiple),10000n,2);add(s.stop,[formatMultiple(BigInt(side.multiple),10_000n),'×'+n,n+'×']);}
   for(const position of s.position)for(const value of [position.payout,position.value])if(value!==null)add(s.stop,[formatUsdExact2(BigInt(value)),fixed(BigInt(value),1000000n,2),fixed(BigInt(value)+5000n,1000000n,2)]);
  }
 }
 for(const goal of ref.goals)add(goal.stop,[`Goal ${goal.team}`,goal.score.join('–'),goal.score.join(' – ')]);
 return [...future].filter(value=>value.length>0&&!past.has(value));
}
function leakContexts(surfaces:readonly DOMSurface[],leaks:readonly string[]){return leaks.map(value=>{
 const matches=surfaces.filter(surface=>findLeaks(surface.value,[value],{numericUnit:'scalar'}).length>0);
 return {value,count:matches.length,samples:matches.slice(0,8).map(surface=>({kind:surface.kind,selector:surface.selector,attributeName:surface.attributeName,numericUnit:surface.numericUnit??null,value:surface.value.slice(0,140),parentText:surface.parentText.slice(0,140)}))};
});}
function quoteMismatches(captured:Capture,current:CurrentMoneyContext){
 const {ticket,snapshot}=captured,expectedAt=`At ${minuteLabel(snapshot.committed)} · MODEL`;
 if(!ticket.actionable)return [];
 if(snapshot.dragging||ticket.stale||!ticket.shown||ticket.done||ticket.at!==expectedAt||!captured.quote)return [{selector:'.trade-buy-action',text:`Actionable ticket without a current engine quote at ${expectedAt}`}];
 const quoteSelectors=new Set<string>([CURRENT_MONEY_SELECTORS.ticketTokens,CURRENT_MONEY_SELECTORS.ticketAvg,CURRENT_MONEY_SELECTORS.ticketPayout,CURRENT_MONEY_SELECTORS.ticketGain]);
 return current.expected.filter(item=>quoteSelectors.has(item.selector)&&!captured.surfaces.some(surface=>surface.kind==='text'&&surface.selector===item.selector&&surface.value===item.text&&surface.parentText===(item.parentText??item.text)&&surface.childElementCount===(item.childElementCount??0)&&surface.selectorCount===1));
}
async function scanAllStops(page:Page,info:TestInfo,label:string){const ref=await reference(page);expect(ref.stops).toHaveLength(99);const scans:unknown[]=[],failures:unknown[]=[];
 for(const stop of ref.stops){await seek(page,stop.minute,stop.sub??undefined);const captured=await capture(page),frame=ref.stops.find(frame=>frame.minute===captured.snapshot.minute&&frame.sub===captured.snapshot.sub);expect(frame,`${label} captured frame is canonical`).toBeDefined();expect(frame!.index).toBe(stop.index);const forbidden=forbiddenAt(ref,frame!.index),current=currentMoney(ref,captured,frame!.index),leaks=findSurfaceLeaks(captured.surfaces,forbidden,current),quoteIssues=quoteMismatches(captured,current),axisIssues=axisMismatches(captured,current);scans.push({at:stop,snapshot:captured.snapshot,forbiddenCount:forbidden.length,leaks,quoteIssues,axisIssues});if(leaks.length||quoteIssues.length||axisIssues.length)failures.push({at:stop,leaks,quoteIssues,axisIssues,contexts:leakContexts(captured.surfaces,leaks)});}
 await info.attach(`${label}-99-stop-leak-scan`,{body:JSON.stringify({scans,failures}),contentType:'application/json'});return failures;
}
async function proveLeakCollectorSurfaces(page:Page){
 await seek(page,0,'post');const ref=await reference(page),stop=ref.stops.find(item=>item.minute===0&&item.sub==='post')!,before=await capture(page),current=currentMoney(ref,before,stop.index),future=forbiddenAt(ref,stop.index).find(value=>/^\d+\.\d{3}$/.test(value)&&findSurfaceLeaks(before.surfaces,[value],current).length===0);expect(future,'future stored-price display sample absent from admitted page').toBeDefined();
 const unborn=ref.markets.find(market=>market.birth>stop.index);expect(unborn,'prebirth question negative control requires a later market').toBeDefined();
 for(const selector of [CURRENT_QUESTION_SELECTOR,CURRENT_RULES_QUESTION_SELECTOR]){
  const prebirth=await page.evaluate(({question,selector})=>{const heading=document.querySelector<HTMLElement>(selector);if(!heading)throw Error('MODEL question heading missing: '+selector);const prior=heading.textContent;heading.textContent=question;try{return (window as unknown as LeakCaptureWindow).fp039LeakCapture();}finally{heading.textContent=prior;}},{question:unborn!.question,selector});
  const prebirthCurrent=currentMoney(ref,{...prebirth,snapshot:{...prebirth.snapshot,selectedMarketId:unborn!.marketId}},stop.index);
  expect(prebirthCurrent.question,'an unborn selected question cannot be qualified as current').toBeNull();expect(prebirthCurrent.rulesQuestion,'an unborn rules question cannot be qualified as current').toBeNull();
  expect(findSurfaceLeaks(prebirth.surfaces,[unborn!.question],prebirthCurrent),`${selector} exact unborn question is rejected`).toEqual([unborn!.question]);
 }
 const controls:ReadonlyArray<readonly [string,string]>=[
  ['visible price',`<span>Curve price ${future} TEST USDC / 1K tokens</span>`],
  ['aria-label',`<span aria-label="Curve price ${future} TEST USDC / 1K tokens">label</span>`],
  ['title',`<span title="Curve price ${future} TEST USDC / 1K tokens">label</span>`],
  ['SVG desc',`<svg><desc>Y axis ticks: ${future} USDC per 1K tokens.</desc></svg>`],
  ['Y tick aria',`<svg><text class="market-chart-axis" aria-label="${future} USDC per 1K tokens">axis</text></svg>`],
  ['Y tick title',`<svg><text class="market-chart-axis"><title>${future} USDC per 1K tokens</title>axis</text></svg>`],
  ['financial data-price',`<span data-price="${future}">label</span>`],
  ['financial data-gross-micro',`<span data-gross-micro="${future}">label</span>`],
 ];
 for(const [name,html] of controls){const captured=await page.evaluate(html=>{const probe=document.createElement('div');probe.innerHTML=html;document.body.append(probe);try{return (window as unknown as LeakCaptureWindow).fp039LeakCapture();}finally{probe.remove();}},html);expect(findSurfaceLeaks(captured.surfaces,[future!],currentMoney(ref,captured,stop.index)),name).toEqual([future]);}
 for(const host of ['.trade-amount-chips','.ds35-scrub','.market-area-question']){
  const captured=await page.evaluate(({host,price})=>{const parent=document.querySelector(host);if(!parent)throw Error(`Missing nested leak-control host ${host}`);const probe=document.createElement('span');probe.setAttribute('data-price',price);probe.textContent=`Curve price ${price} TEST USDC / 1K tokens`;parent.append(probe);try{return (window as unknown as LeakCaptureWindow).fp039LeakCapture();}finally{probe.remove();}},{host,price:future!});
  expect(findSurfaceLeaks(captured.surfaces,[future!],currentMoney(ref,captured,stop.index)),`${host} nested price text and attribute`).toEqual([future]);
 }
 const appendedCount=await page.evaluate(price=>{const node=document.querySelector('.ticket-outcomes');if(!node)throw Error('MODEL outcomes count host missing');const prior=node.getAttribute('data-count');node.setAttribute('data-count',`${prior??'2'} · Curve price ${price}`);try{return (window as unknown as LeakCaptureWindow).fp039LeakCapture();}finally{if(prior===null)node.removeAttribute('data-count');else node.setAttribute('data-count',prior);}},future!);
 expect(findSurfaceLeaks(appendedCount.surfaces,[future!],currentMoney(ref,appendedCount,stop.index)),'structural count cannot hide an appended future price').toEqual([future]);
 const mixed=await page.evaluate(price=>{const heading=document.querySelector<HTMLElement>('.market-question h1');if(!heading)throw Error('MODEL question heading missing');const before=heading.textContent;heading.textContent=`${before} · Curve price ${price} TEST USDC / 1K tokens`;try{return (window as unknown as LeakCaptureWindow).fp039LeakCapture();}finally{heading.textContent=before;}},future!);
 expect(findSurfaceLeaks(mixed.surfaces,[future!],currentMoney(ref,mixed,stop.index)),'mixed future price in current question').toEqual([future]);
}
test('E1/E1b every99 stop excludes future economics, goals and questions before and after E2E-1',async({page},info)=>{
 test.setTimeout(240000);await open(page);const noBuys=await scanAllStops(page,info,'no-buys');await proveLeakCollectorSurfaces(page);await seek(page,30);await select(page,'eq-arg-h1');await buy(page);const afterBuy=await scanAllStops(page,info,'after-25-Yes-at30');expect({noBuys,afterBuy}).toEqual({noBuys:[],afterBuy:[]});
});
test('E1b backward pointer drag scans all DOM text and attributes on every animation frame',async({page},info)=>{
 test.setTimeout(120000);await open(page);await seek(page,30);await select(page,'eq-arg-h1');await buy(page);await seek(page,90,'post');const ref=await reference(page);
 await page.evaluate(()=>{
  const w=window as unknown as LeakCaptureWindow&{leakFrames:Capture[];leakRunning:boolean};w.leakFrames=[];w.leakRunning=true;
  const frame=()=>{if(!w.leakRunning)return;w.leakFrames.push(w.fp039LeakCapture());requestAnimationFrame(frame);};requestAnimationFrame(frame);
 });
 const rail=await page.locator('.ds35-scrub-rail').boundingBox();expect(rail).not.toBeNull();const dragY=rail!.y+8;await page.mouse.move(rail!.x+rail!.width,dragY);await page.mouse.down();for(let minute=89;minute>=0;minute--){await page.mouse.move(rail!.x+rail!.width*minute/90,dragY);await page.waitForTimeout(17);}await page.mouse.up();
 const frames=await page.evaluate(()=>{const w=window as unknown as {leakFrames:Capture[];leakRunning:boolean};w.leakRunning=false;return w.leakFrames;});expect(frames.length).toBeGreaterThanOrEqual(90);const evidence=frames.map((frame,index)=>{const at={minute:frame.snapshot.minute,sub:frame.snapshot.sub},stop=ref.stops.find(s=>s.minute===at.minute&&s.sub===at.sub);expect(stop,`sample ${index} is canonical`).toBeDefined();const current=currentMoney(ref,frame,stop!.index),leaks=findSurfaceLeaks(frame.surfaces,forbiddenAt(ref,stop!.index),current),quoteIssues=quoteMismatches(frame,current),axisIssues=axisMismatches(frame,current);return {index,at,committed:frame.snapshot.committed,leaks,quoteIssues,axisIssues,...(leaks.length?{contexts:leakContexts(frame.surfaces,leaks)}:{})};});await info.attach('every-backward-frame-leak-results',{body:JSON.stringify(evidence),contentType:'application/json'});expect(evidence.filter(sample=>sample.leaks.length||sample.quoteIssues.length||sample.axisIssues.length)).toEqual([]);
});
test('E1 answer line and Y domain stay behind the same-minute pre/post drag cutoff',async({page})=>{
 await open(page);await page.evaluate(()=>window.fp039.control.setFollow(false));await seek(page,30);await select(page,'eq-arg-h1');await buy(page);
 const economics=()=>page.evaluate(()=>{const svg=document.querySelector('svg[data-point-count]')!;return {settle:svg.querySelector('[data-testid=settle-line]')?.textContent??null,y:[...svg.querySelectorAll('text.market-chart-axis[aria-label]')].map(node=>node.getAttribute('aria-label')),desc:svg.querySelector('desc')?.textContent,lines:[...svg.querySelectorAll('[data-testid=price-line]')].map(node=>node.getAttribute('d'))};});
 await seek(page,38,'pre');const before=await economics();expect(before.settle).toBeNull();
 await seek(page,38,'post');const after=await economics();expect(after.settle).toContain('Settle');expect(after).not.toEqual(before);
 const preview=await page.evaluate(()=>new Promise<Readonly<{dragging:boolean;committed:string;minute:number;settle:string|null;y:(string|null)[];desc:string|null;lines:(string|null)[]}>>(resolve=>{
  window.fp039.control.seek(38,{phase:'drag',sub:'pre'});
  requestAnimationFrame(()=>requestAnimationFrame(()=>{const s=window.fp039.state(),svg=document.querySelector('svg[data-point-count]')!;resolve({dragging:s.dragging,committed:`${s.committed.minute}${s.committed.sub??''}`,minute:s.minute,settle:svg.querySelector('[data-testid=settle-line]')?.textContent??null,y:[...svg.querySelectorAll('text.market-chart-axis[aria-label]')].map(node=>node.getAttribute('aria-label')),desc:svg.querySelector('desc')?.textContent??null,lines:[...svg.querySelectorAll('[data-testid=price-line]')].map(node=>node.getAttribute('d'))});}));
 }));
 expect(preview).toMatchObject({dragging:true,committed:'38post',minute:38});expect({settle:preview.settle,y:preview.y,desc:preview.desc,lines:preview.lines}).toEqual(before);
 await page.evaluate(()=>window.fp039.control.seek(38,{phase:'commit',sub:'post'}));await expect.poll(async()=> (await economics()).settle).toContain('Settle');
});
type SwitchCase='lane'|'follow12'|'follow68'|'backward70to30'|'cue';
type ShiftSource={node:string|null;previous:{x:number;y:number;width:number;height:number};current:{x:number;y:number;width:number;height:number}};
type SwitchProbe={start:number;switchAt:number|null;windowEnd:number|null;observedEnd:number|null;frames:{at:number;rafAt:number;path:boolean;state:string;selected:string|null;chartHeight:number;scrubHeight:number;chartExpanded:boolean;marketRows:number}[];shifts:{at:number;value:number;hadRecentInput:boolean;sources:ShiftSource[]}[];changes:{at:number;before:string|null;after:string|null}[];running:boolean;observer:PerformanceObserver;unsubscribe:()=>void;finish:()=>void;done:Promise<void>};
for(const kind of ['lane','follow12','follow68','backward70to30','cue'] as const)test(`R9 ${kind} changes selection with CLS≤0.1 and a verified price trace in every frame, n3`,async({page},info)=>{
 test.setTimeout(120000);await open(page);const runs:unknown[]=[];
 for(let n=0;n<3;n++){
  await page.evaluate(()=>window.fp039.control.setFollow(true));
  if(kind==='follow12')await seek(page,0,'pre');else if(kind==='follow68')await seek(page,30);else if(kind==='backward70to30')await seek(page,70);else{await seek(page,30);await select(page,'eq-arg-h1');}
  if(kind==='backward70to30')await select(page,'eq-eng-h2');if(kind==='cue'){await seek(page,11);await seek(page,12,'post');}
  const amount=page.getByRole('textbox',{name:/Amount TEST USDC/});if(await amount.isEnabled())await amount.fill('');else await expect(amount).toHaveValue('');await expect(amount).toHaveValue('');await expect(page.getByRole('dialog')).toHaveCount(0);const cleanTicket={amount:await amount.inputValue(),openReviews:await page.getByRole('dialog').count()},before=await page.evaluate(()=>window.fp039.selectedMarketId());
  await page.evaluate(()=>{
   if(!PerformanceObserver.supportedEntryTypes.includes('layout-shift'))throw Error('Layout-shift observation unsupported');
   const w=window as unknown as {switchProbe:SwitchProbe};let resolveDone:()=>void=()=>{};
   const probe:SwitchProbe=w.switchProbe={start:performance.now(),switchAt:null,windowEnd:null,observedEnd:null,frames:[],shifts:[],changes:[],running:true,observer:null as unknown as PerformanceObserver,unsubscribe:()=>{},finish:()=>{},done:new Promise<void>(resolve=>{resolveDone=resolve;})};
   const rect=(value:DOMRectReadOnly)=>({x:value.x,y:value.y,width:value.width,height:value.height});
   const collect=(entries:PerformanceEntry[])=>{for(const entry of entries){const row=entry as PerformanceEntry&{value:number;hadRecentInput:boolean;sources?:readonly {node:Node|null;previousRect:DOMRectReadOnly;currentRect:DOMRectReadOnly}[]};probe.shifts.push({at:row.startTime,value:row.value,hadRecentInput:row.hadRecentInput,sources:(row.sources??[]).map(source=>({node:source.node instanceof Element?`${source.node.tagName.toLowerCase()}${source.node.classList.length?'.'+[...source.node.classList].join('.'):''}`:null,previous:rect(source.previousRect),current:rect(source.currentRect)}))});}};
   probe.observer=new PerformanceObserver(list=>collect(list.getEntries()));probe.observer.observe({type:'layout-shift',buffered:false});
   probe.finish=()=>{if(!probe.running)return;collect(probe.observer.takeRecords());probe.observedEnd=performance.now();probe.running=false;probe.observer.disconnect();probe.unsubscribe();resolveDone();};
   let selected=window.fp039.selectedMarketId();
   probe.unsubscribe=window.fp039.control.subscribe(()=>{const next=window.fp039.selectedMarketId();if(next===selected)return;const at=performance.now();probe.changes.push({at,before:selected,after:next});selected=next;if(probe.switchAt===null){probe.switchAt=at;probe.windowEnd=at+1000;setTimeout(probe.finish,1000);}});
   const frame=(rafAt:number)=>{if(!probe.running)return;const svg=document.querySelector('svg[data-point-count]'),count=Number(svg?.getAttribute('data-point-count')??0),chart=document.querySelector('.market-area-chart'),scrub=document.querySelector('.ds35-scrub-track'),market=document.querySelector('.market-chart');probe.frames.push({at:performance.now(),rafAt,path:count>0&&!!svg?.querySelector('[data-testid=price-line],[data-testid=price-point]'),state:document.querySelector('.market-chart-state')?.textContent??'',selected:window.fp039.selectedMarketId(),chartHeight:chart?.getBoundingClientRect().height??0,scrubHeight:scrub?.getBoundingClientRect().height??0,chartExpanded:market?.hasAttribute('data-expanded')??false,marketRows:document.querySelectorAll('.ds35-mm-row').length});requestAnimationFrame(frame);};requestAnimationFrame(frame);
  });
  if(kind==='lane'){const id=await page.evaluate(()=>window.fp039.markets().find(m=>m.key==='ng-h1')!.marketId);await page.locator(`.ds35-lane-hit[data-market-id="${id}"]`).click();}
  else if(kind==='cue')await page.locator('.ds35-question-cue .ds35-new-market').click();else await seek(page,kind==='follow12'?12:kind==='follow68'?68:30,kind==='backward70to30'?undefined:'post');
  const after=await page.evaluate(()=>window.fp039.selectedMarketId());
  const probe=await page.evaluate(async()=>{const p=(window as unknown as {switchProbe:SwitchProbe}).switchProbe;if(p.switchAt===null)p.finish();await p.done;const {observer:_,unsubscribe:__,finish:___,done:____,running:_____,...result}=p;return result;});
  const inWindow=(at:number)=>probe.switchAt!==null&&probe.windowEnd!==null&&at>=probe.switchAt&&at<=probe.windowEnd;
  const windowShifts=probe.shifts.filter(s=>inWindow(s.at)),windowFrames=probe.frames.filter(f=>inWindow(f.at)),cls=windowShifts.reduce((sum,s)=>sum+s.value,0),record={n,before,after,cleanTicket,cls,...probe,windowShifts,windowFrames};runs.push(record);await info.attach(`switch-${kind}-run-${n}-raw`,{body:JSON.stringify(record,null,2),contentType:'application/json'});
  expect(after,`${kind} run ${n} must actually change`).not.toBe(before);expect(probe.changes.length).toBeGreaterThan(0);expect(probe.changes[0].before).toBe(before);expect(probe.changes[0].after).not.toBe(before);expect(probe.switchAt).not.toBeNull();expect(probe.windowEnd!-probe.switchAt!).toBe(1000);expect(probe.observedEnd!).toBeGreaterThanOrEqual(probe.windowEnd!);expect(cls,`${kind} run ${n}, all layout shifts including recent input`).toBeLessThanOrEqual(.1);expect(windowFrames.length).toBeGreaterThan(20);expect(Math.max(...windowFrames.map(frame=>frame.scrubHeight))-Math.min(...windowFrames.map(frame=>frame.scrubHeight)),`${kind} track height stays fixed`).toBeLessThanOrEqual(1);for(const frame of windowFrames){expect(frame.selected,`${kind} @${frame.at}`).not.toBeNull();if(before!==null)expect(frame.path,`${kind} @${frame.at}`).toBe(true);expect(frame.state).not.toMatch(/Checking the market terms|Loading price history/);}
 }
 expect(runs).toHaveLength(3);await info.attach(`switch-${kind}-n3`,{body:JSON.stringify(runs,null,2),contentType:'application/json'});
});
