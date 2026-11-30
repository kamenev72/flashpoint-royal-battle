import {test,expect,type Page,type Route,type TestInfo} from '@playwright/test';
import {spawn} from 'node:child_process';
import {createInterface} from 'node:readline';
import {isAbsolute,resolve} from 'node:path';
test('actual Chromium reads Rust projection through generated consumer',async({page},testInfo)=>{
 test.setTimeout(90000);await installReadBoundary(page);
 const target=process.env.CARGO_TARGET_DIR;if(target!==undefined&&!isAbsolute(target))throw Error('Absolute native target required');
 const child=spawn(resolve(target??'../../target','debug/examples/web_projection_fixture'),[],{stdio:['ignore','pipe','pipe']});
 const lines=createInterface({input:child.stdout}),closed=new Promise<void>(ok=>child.once('close',()=>ok()));
 let diagnostic='';child.stderr.on('data',b=>{diagnostic+=b.toString();});
 try{
  const ready=await new Promise<{url:string}>((ok,fail)=>{const timer=setTimeout(()=>fail(Error('Rust fixture timeout '+diagnostic)),10000);lines.once('line',line=>{clearTimeout(timer);try{ok(JSON.parse(line));}catch(e){fail(e);}});child.once('exit',code=>{clearTimeout(timer);fail(Error('Rust fixture exited '+code+' '+diagnostic));});});
  await page.goto('/?api='+encodeURIComponent(ready.url));
  await expect(page.getByRole('region',{name:'Live hub'})).toBeVisible();
  await expect(page.getByText('Local test data',{exact:true})).toBeVisible();
  // FP-060 Done-when 3: the real Rust keeper route renders the DS3.5 layout with no MODEL label, scripted data or Follow.
  await expect(page.locator('.market-screen[data-live-layout]')).toBeVisible();await expect(page.locator('[data-time-control]')).toHaveCount(0);
  await expect(page.getByRole('switch',{name:'Follow new markets'})).toHaveCount(0);
  const text=await page.locator('body').textContent()??'';for(const label of [/MODEL/,/TEST USDC/,/FICTIONAL TRADERS/i,/PROTOTYPE DATA/i,/NOW ×/])expect(text).not.toMatch(label);
  await expect(page.getByLabel('Current score',{exact:true})).toHaveText('1 – 0');
  await expect(page.locator('.featured-match').getByText(/1st half/)).toBeVisible();
  await expect(page.getByText('Rules unknown')).toHaveCount(0);
  const purchase=page.getByRole('region',{name:'Purchase',exact:true});
  await expect(purchase.getByRole('button',{name:/^Buy /})).toBeDisabled();
  await expect(purchase.getByRole('status')).toHaveText('Connect a wallet that supports separate signing');
  const value=await page.evaluate(async url=>{const r=await fetch(url+'/markets',{credentials:'omit',redirect:'error',referrerPolicy:'no-referrer'});return {status:r.status,data:await r.json()};},ready.url);
  expect(value.status).toBe(200);expect(value.data.match.score).toEqual([1,0]);expect(value.data.match.period).toBe('first_half');expect(value.data.context_slot).toBe('18446744073709551615');
  await page.route('**/fp005-public-config.json',route=>route.fulfill({status:503,body:'{}',contentType:'application/json'}));
  await page.goto('/');
  expect(await page.evaluate(async url=>{try{await fetch(url+'/markets',{headers:{Authorization:'synthetic-forbidden'},credentials:'omit'});return false;}catch{return true;}},ready.url)).toBe(true);
  await page.unroute('**/fp005-public-config.json');
  for(const viewport of [{width:390,height:844},{width:1280,height:720}])for(const state of ['failed-config','working-reader','pending-config','failed-reader'] as const){
   await test.step(`single_status_and_trust ${state} ${viewport.width}x${viewport.height}`,()=>singleStatusAndTrust(page,testInfo,ready.url,viewport,state));
  }
 }finally{child.kill('SIGTERM');await closed;lines.close();await testInfo.attach('owned-native-child-closure',{body:JSON.stringify({pid:child.pid,closed:true,exitCode:child.exitCode,signal:child.signalCode}),contentType:'application/json'});}
});


test('explicit malformed API at the real entry never falls back to native bootstrap',async({page})=>{
 await installReadBoundary(page);
 await page.route('**/fp005-public-config.json',route=>route.fulfill({status:503,body:'{}',contentType:'application/json'}));
 for(const endpoint of ['', 'https://unconfigured.example', 'http://127.0.0.1:4198/path']){
  await page.goto('/?api='+encodeURIComponent(endpoint));
  await expect(page.getByText('Not connected to a local chain. Markets are unavailable in this preview.',{exact:true})).toBeVisible();
  await page.evaluate(()=>new Promise<void>(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve()))));
  expect(await page.evaluate(()=>(window as any).readonlyBoundary)).toEqual({bootstrap:0,rpc:0,idb:0,walletDiscovery:0,walletAccounts:0,connect:0,sign:0,send:0});
 }
});


/** One sentinel owner shared by the real-entry ready, failure and pending cases. */
async function installReadBoundary(page:Page){
 await page.addInitScript(()=>{
  const counters={bootstrap:0,rpc:0,idb:0,walletDiscovery:0,walletAccounts:0,connect:0,sign:0,send:0};
  (window as any).readonlyBoundary=counters;
  const chains=['solana:localnet'],accounts=[{address:'11111111111111111111111111111111',publicKey:new Uint8Array(32),chains,features:['solana:signMessage','solana:signTransaction']}];
  const wallet={version:'1.0.0',name:'Read-only boundary sentinel',icon:'data:image/svg+xml;base64,PHN2Zy8+',chains,
   get accounts(){counters.walletAccounts++;return accounts;},
   features:{
    'standard:connect':{version:'1.0.0',connect:async()=>{counters.connect++;return {accounts};}},
    'standard:disconnect':{version:'1.0.0',disconnect:async()=>{}},
    'standard:events':{version:'1.0.0',on:()=>()=>{}},
    'solana:signMessage':{version:'1.0.0',signMessage:async()=>{counters.sign++;throw Error('Unexpected read-only signMessage');}},
    'solana:signTransaction':{version:'1.0.0',supportedTransactionVersions:[0,'legacy'],signTransaction:async()=>{counters.sign++;throw Error('Unexpected read-only signTransaction');}}
   }};
  const register=(api:{register:(wallet:unknown)=>unknown})=>api.register(wallet);
  window.addEventListener('wallet-standard:app-ready',event=>{counters.walletDiscovery++;register((event as CustomEvent).detail);});
  window.dispatchEvent(new CustomEvent('wallet-standard:register-wallet',{detail:register}));
  const originalFetch=window.fetch.bind(window);
  window.fetch=async(input,init)=>{
   const url=String(input instanceof Request?input.url:input);
   if(url.includes('/fp005-public-config.json'))counters.bootstrap++;
   let body:unknown=init?.body;
   if(body===undefined&&input instanceof Request){try{body=await input.clone().text();}catch{/* An unreadable request is still passed to the original owner. */}}
   if(typeof body==='string'){try{const rpc=JSON.parse(body);if(rpc&&typeof rpc.method==='string'){counters.rpc++;if(rpc.method==='sendTransaction')counters.send++;}}catch{/* Non-JSON read requests are not RPC. */}}
   return originalFetch(input,init);
  };
  const originalOpen=IDBFactory.prototype.open;
  IDBFactory.prototype.open=function(...args:Parameters<IDBFactory['open']>){counters.idb++;return originalOpen.apply(this,args);};
 });
}


type TrustState='failed-config'|'working-reader'|'pending-config'|'failed-reader';
async function singleStatusAndTrust(page:Page,testInfo:TestInfo,url:string,viewport:{width:number;height:number},state:TrustState){
 await page.setViewportSize(viewport);
 let release!:()=>void;const held=new Promise<void>(ok=>{release=ok;}),pendingRoutes:Promise<void>[]=[];
 const configPattern='**/fp005-public-config.json',readerPattern='http://127.0.0.1:4198/**';
 const configRoute=(route:Route)=>{
  const done=(async()=>{if(state==='pending-config')await held;try{await route.fulfill({status:503,body:'{}',contentType:'application/json'});}catch(error){if(!route.request().failure())throw error;}})();
  pendingRoutes.push(done);return done;
 };
 const readerRoute=(route:Route)=>route.fulfill({status:503,body:'{}',contentType:'application/json'});
 await page.route(configPattern,configRoute);await page.route(readerPattern,readerRoute);
 try{
  await page.goto(state==='working-reader'?'/?api='+encodeURIComponent(url):state==='failed-reader'?'/?api='+encodeURIComponent('http://127.0.0.1:4198'):'/');
  const mainState=page.locator('#main-content > div > p.data-state');
  if(state==='working-reader'){
   await expect(page.getByRole('region',{name:'Live hub',exact:true})).toBeVisible();
   await expect(page.getByLabel('Current score',{exact:true})).toHaveText('1 – 0');
   await expect(mainState).toHaveCount(0);
   const purchase=page.getByRole('region',{name:'Purchase',exact:true});
   await expect(purchase.getByRole('button',{name:/^Buy /})).toBeDisabled();
   await expect(purchase.getByRole('status')).toHaveCount(1);
   await expect(purchase.getByRole('status')).toHaveText('Connect a wallet that supports separate signing');
   await page.evaluate(()=>document.fonts.ready);expect(await page.evaluate(()=>scrollY)).toBe(0);
   await captureActual(page,testInfo,`${state}-initial-${viewport.width}x${viewport.height}`);
   const rules=page.getByRole('region',{name:'Rules and demo controls',exact:true});
   await expect(rules).toBeVisible();await expect(rules.getByRole('heading',{name:'Rules',exact:true})).toBeVisible();
   const order=await page.evaluate(()=>{const ticket=document.querySelector('.trade-panel')!,rules=document.querySelector('.market-rules-section')!;return {following:Boolean(ticket.compareDocumentPosition(rules)&Node.DOCUMENT_POSITION_FOLLOWING),ticketBottom:ticket.getBoundingClientRect().bottom+scrollY,rulesTop:rules.getBoundingClientRect().top+scrollY};});
   expect(order.following).toBe(true);expect(order.rulesTop).toBeGreaterThanOrEqual(order.ticketBottom-1);
   const details=page.locator('details#terms'),summary=page.locator('details#terms > summary');
   await expect(summary).toHaveText('Resolution rules');await expect(details).not.toHaveAttribute('open','');
   await summary.focus();await expect(summary).toBeFocused();await page.keyboard.press('Enter');await expect(details).toHaveAttribute('open','');
   await expect(details.getByText('Flashpoint’s operator submits the result. There is no dispute mechanism in this prototype.',{exact:true})).toBeVisible();
   await expect(details.getByText('When the market settles, winning tokens receive a payout from the final pool. Losing tokens receive no payout. A cancelled market refunds your purchase.',{exact:true})).toBeVisible();
   await page.keyboard.press('Space');await expect(details).not.toHaveAttribute('open','');
   await page.keyboard.press('Enter');await expect(details).toHaveAttribute('open','');
   await captureActual(page,testInfo,`${state}-rules-keyboard-${viewport.width}x${viewport.height}`);
   await testInfo.attach(`rules-order-${viewport.width}`,{body:JSON.stringify(order),contentType:'application/json'});
  }else{
   const message=state==='failed-config'?'Not connected to a local chain. Markets are unavailable in this preview.':"Can't load markets right now. Your activity is kept.";
   await expect(mainState).toHaveCount(1);await expect(mainState).toHaveText('ERROR · '+message);
   await expect(mainState).toHaveAttribute('role','alert');await expect(page.getByRole('alert')).toHaveCount(1);
   await expect(page.getByRole('region',{name:'Live hub',exact:true})).toHaveCount(0);
   await expect(page.getByRole('region',{name:'Rules and demo controls',exact:true})).toHaveCount(0);
   await expect(page.locator('details#terms')).toBeHidden();
   expect(await page.locator('details#terms').evaluate(element=>element.closest('[hidden][inert]')!==null)).toBe(true);
   await captureActual(page,testInfo,`${state}-initial-${viewport.width}x${viewport.height}`);
  }
  if(state==='failed-config'||state==='pending-config')await expect.poll(()=>page.evaluate(()=>(window as any).readonlyBoundary.bootstrap)).toBeGreaterThan(0);
  const counters=await page.evaluate(()=>(window as any).readonlyBoundary as {bootstrap:number;rpc:number;idb:number;walletDiscovery:number;walletAccounts:number;connect:number;sign:number;send:number});
  if(state==='working-reader'||state==='failed-reader')expect(counters.bootstrap).toBe(0);else expect(counters.bootstrap).toBeGreaterThan(0);
  expect({...counters,bootstrap:0}).toEqual({bootstrap:0,rpc:0,idb:0,walletDiscovery:0,walletAccounts:0,connect:0,sign:0,send:0});
  await testInfo.attach(`readonly-boundary-${state}-${viewport.width}`,{body:JSON.stringify(counters),contentType:'application/json'});
 }finally{
  release();await Promise.all(pendingRoutes);await page.unroute(configPattern,configRoute);await page.unroute(readerPattern,readerRoute);
 }
}
async function captureActual(page:Page,testInfo:TestInfo,name:string){
 await page.evaluate(()=>document.fonts.ready);
 const path=testInfo.outputPath(name+'.png');await page.screenshot({path,fullPage:false,animations:'disabled'});
 await testInfo.attach(name,{path,contentType:'image/png'});
}
