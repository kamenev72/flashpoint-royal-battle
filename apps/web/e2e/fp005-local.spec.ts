/** FP-005 C4 reads exact artifacts from the preceding genuine NORMAL and runs
 * no keeper, wallet, RPC, ledger or second money cycle. */
import {test,expect} from '@playwright/test';
import {readFileSync} from 'node:fs';
import {FP005_CURRENT_INVOCATION_PATH,FP005_HANDOFF_LIMIT,FP005_COMPLETED_BUNDLE_LIMIT,
  checkCompletedBundle,loadRootCurrentCompletedBundle,createRootBoundedReadPort,
  readRootFreshCompletedExpected,readRootHistoricalMaterialPair,requireRecordedBrowserCustody,
  waitForRetainedMarketReadiness,waitForRetainedBuyMarketReadiness,retainedSelectNodeTag,waitRetainedAuthSessionUi,retainedClaimReviewTags,driveRetainedBrowserAction,clickRetainedJournalStatus,closeRetainedUserActivity,actionHttpRefusalTag,startClosedBuyQuoteDiagnostic,createStageDeadline,createBrowserCustodyDriver,type BrowserCustodyDriverOptions,type PublicBrowserControl,type CurrentCompletedBundleExpected,type RootBoundedReadPort} from './fixtures/fp005';
// Repository root derived from this spec's location (apps/web/e2e -> repo root).
const ROOT=decodeURIComponent(new URL('../../../',import.meta.url).pathname).replace(/\/$/,'');
test.use({trace:'off'});
async function sourceExpectedInvocation():Promise<CurrentCompletedBundleExpected>{return readRootFreshCompletedExpected(ROOT);}
async function sourceReadPort(pins:CurrentCompletedBundleExpected):Promise<RootBoundedReadPort>{
  return createRootBoundedReadPort(ROOT,[{path:FP005_CURRENT_INVOCATION_PATH,maxBytes:FP005_HANDOFF_LIMIT},
    {path:pins.bundlePath,maxBytes:FP005_COMPLETED_BUNDLE_LIMIT,sha256:pins.bundleSha256,length:pins.bundleLength}]);
}
test('FP-005 closed quote refusal tags keep localhost GET and finite statuses',()=>{
  const route='/v1/demo/runs/1/markets/'+'a'.repeat(64)+'/buy-quote/buyer';
  const claimRoute='/v1/demo/runs/1/markets/'+'a'.repeat(64)+'/claim-quote/buyer';
  const response=(path:string,status:number,method='GET',host='127.0.0.1')=>({
    url:()=>`http://${host}${path}`,request:()=>({method:()=>method}),status:()=>status,
  });
  for(const [status,tag] of [[401,'401'],[403,'403'],[409,'409'],[503,'503'],[500,'other']] as const){
    expect(actionHttpRefusalTag(response(route,status))).toBe('buy-quote-http-'+tag);
    expect(actionHttpRefusalTag(response(claimRoute,status))).toBe('preparation-http-'+tag);
  }
  expect(actionHttpRefusalTag(response('/v1/demo/runs/1/markets/'+'a'.repeat(64)+'/current-source',409))).toBe('source-http-409');
  expect(actionHttpRefusalTag(response('/v1/demo/runs/1/user-preparation/buy/wallet',503))).toBe('preparation-http-503');
  expect(actionHttpRefusalTag(response(route,200))).toBeNull();
  expect(actionHttpRefusalTag(response(claimRoute,200))).toBeNull();
  expect(actionHttpRefusalTag(response(route,409,'POST'))).toBeNull();
  expect(actionHttpRefusalTag(response(claimRoute,409,'POST'))).toBeNull();
  expect(actionHttpRefusalTag(response(route,409,'GET','example.com'))).toBeNull();
  expect(actionHttpRefusalTag(response(claimRoute,409,'GET','example.com'))).toBeNull();
  expect(actionHttpRefusalTag(response('/v1/demo/runs/1/markets/'+'a'.repeat(64),409))).toBeNull();
});
test('FP-005 selected Buy navigation diagnostics admit only fixed stages',()=>{
  const stages=['buy-begin','goto','realm-install','connect','readiness','document-ready'];
  for(const stage of stages)
    expect(retainedSelectNodeTag(stage)).toBe('FP005_NORMAL_SELECT_NODE STAGE='+stage);
  expect(stages.reduce((bytes,stage)=>bytes+Buffer.byteLength(retainedSelectNodeTag(stage)!+'\n'),0)).toBeLessThanOrEqual(512);
  for(const stage of ['connect RAW=private','prefix goto','document-ready-private','http://127.0.0.1:4173/markets/private'])
    expect(retainedSelectNodeTag(stage)).toBeNull();
});
test('FP-005 stage deadline refuses a stuck Node wait and holds for Root ACKs',async()=>{
  // FP-080: the one owner of the Node-side auth capture and journal stage deadlines.
  const sleep=(ms:number)=>new Promise<void>(resolve=>setTimeout(resolve,ms));
  const reason='FP-005 signing guard: Actual journal stage deadline';
  const unhandled:unknown[]=[];const onUnhandled=(error:unknown)=>{unhandled.push(error);};
  process.on('unhandledRejection',onUnhandled);
  try{
    // Windows are wide against short steps, so a loaded host cannot turn a correct deadline red.
    // No progress: one refusal with the fixed reason, long before the wait's own late result.
    let expired=0;const stuck=createStageDeadline(300,'Actual journal stage deadline',()=>{expired++;});
    const late=sleep(2000).then(()=>{throw Error('late private detail');});
    await expect(stuck.run(late)).rejects.toThrow(reason);
    expect([expired,stuck.expired()]).toEqual([1,true]);
    // After expiry no further Root frame can be written.
    let written=0;
    await expect(stuck.hold(async()=>{written++;})).rejects.toThrow(reason);
    expect(written).toBe(0);
    await sleep(2100);
    expect(expired).toBe(1);
    // The fixed reason wins even when onExpire cancels the wait synchronously
    // (the auth capture cancels its adapter), and a throwing onExpire is swallowed.
    let cancel!:(error:Error)=>void;
    const cancelled=createStageDeadline(300,'Actual auth capture deadline',()=>cancel(Error('browser channel uncertain: timeout')));
    await expect(cancelled.run(new Promise((_resolve,reject)=>{cancel=reject;}))).rejects.toThrow('FP-005 signing guard: Actual auth capture deadline');
    const throwing=createStageDeadline(300,'Actual auth capture deadline',()=>{throw Error('onExpire failure');});
    await expect(throwing.run(new Promise(()=>{}))).rejects.toThrow('FP-005 signing guard: Actual auth capture deadline');
    // Progress restarts the window (five 500 ms steps outlast one 1500 ms window), and a Root ACK
    // wait longer than the window is held outside it.
    let fired=0;const live=createStageDeadline(1500,'Actual journal stage deadline',()=>{fired++;});
    const work=(async()=>{for(let step=0;step<5;step++){await sleep(500);live.stage();}
      await live.hold(()=>sleep(2000));await sleep(20);return 'done';})();
    await expect(live.run(work)).resolves.toBe('done');
    // A finished wait leaves no timer behind.
    await sleep(1700);
    expect([fired,live.expired()]).toEqual([0,false]);
    // A wait that fails on its own keeps its own error.
    const own=createStageDeadline(1500,'Actual auth capture deadline',()=>{fired++;});
    await expect(own.run(Promise.reject(Error('TimeoutError: own')))).rejects.toThrow('TimeoutError: own');
    await sleep(1700);
    expect([fired,own.expired()]).toEqual([0,false]);
    // stage(ms) gives one stretch with a long bound of its own (market readiness, profile data)
    // its own window; stage() then returns to the default window.
    let longFired=0;const long=createStageDeadline(300,'Actual select stage deadline',()=>{longFired++;});
    const longWork=(async()=>{long.stage(1500);await sleep(800);long.stage();await sleep(50);return 'long';})();
    await expect(long.run(longWork)).resolves.toBe('long');
    expect([longFired,long.expired()]).toEqual([0,false]);
    const back=createStageDeadline(300,'Actual select stage deadline',()=>{});
    const backWork=(async()=>{back.stage(1500);await sleep(100);back.stage();await sleep(1000);return 'late';})();
    await expect(back.run(backWork)).rejects.toThrow('FP-005 signing guard: Actual select stage deadline');
    expect(unhandled).toEqual([]);
  }finally{process.off('unhandledRejection',onUnhandled);}
});
test('FP-005 abandoned browser custody stays UNKNOWN and never closes',async()=>{
  // FP-080: after the refusal exit the driver is UNKNOWN and the control uncertain, so a
  // refused run can never reach a closed browser receipt. That this happens before the
  // kill is held by the code order in abandonOwnedBrowserAndVite, not by this test.
  let uncertain=0;
  const control={state:()=>'poisoned',uncertain:()=>{uncertain++;}} as unknown as BrowserCustodyDriverOptions['control'];
  const driver=createBrowserCustodyDriver({control} as unknown as BrowserCustodyDriverOptions);
  expect(driver.state()).toBe('non_admitted');
  await driver.abandonOwnedBrowserAndVite();
  expect([driver.state(),uncertain]).toEqual(['unknown',1]);
  await expect(driver.closeOwnedBrowserAndVite()).rejects.toThrow(/UNKNOWN/);
  expect(driver.state()).toBe('unknown');
});
test('FP-005 optional quote diagnostic has zero CDP setup when disabled',async()=>{
  let sessions=0;const tags:string[]=[];
  const page={context:()=>({newCDPSession:async()=>{sessions++;throw Error('unexpected CDP');}})};
  const observer=await startClosedBuyQuoteDiagnostic(page as never,false,tag=>tags.push(tag));
  await observer.stop();
  expect(sessions).toBe(0);expect(tags).toEqual([]);
});
test('FP-005 optional quote diagnostic setup failure is closed and does not gate the action',async()=>{
  const tags:string[]=[];
  const page={context:()=>({newCDPSession:async()=>{throw Error('private setup details');}})};
  const observer=await startClosedBuyQuoteDiagnostic(page as never,true,tag=>tags.push(tag));
  await observer.stop();
  expect(tags).toEqual(['quote-diagnostic-unavailable']);
  let detached=0,resumed=0;
  const session={send:async(method:string,settings?:{state?:string})=>{
    if(method==='Debugger.setPauseOnExceptions'&&settings?.state==='all')throw Error('private CDP details');
    if(method==='Debugger.resume')resumed++;
    return {};
  },on:()=>{},off:()=>{},detach:async()=>{detached++;}};
  const armedPage={context:()=>({newCDPSession:async()=>session})};
  const second=await startClosedBuyQuoteDiagnostic(armedPage as never,true,tag=>tags.push(tag));
  await second.stop();
  expect(detached).toBe(1);
  expect(resumed).toBe(1);
  expect(tags).toEqual(['quote-diagnostic-unavailable','quote-diagnostic-unavailable']);
});
test('FP-005 optional quote diagnostic retries failed init cleanup without dropping the pause listener',async()=>{
  const tags:string[]=[];let disarms=0,resumes=0,detaches=0,off=0,classifications=0;
  let onPause:(event:unknown)=>void=()=>{throw Error('missing pause listener');};
  const session={send:async(method:string,settings?:{state?:string})=>{
    if(method==='Debugger.setPauseOnExceptions'&&settings?.state==='all')throw Error('private setup');
    if(method==='Debugger.setPauseOnExceptions'&&settings?.state==='none'&&++disarms===1)throw Error('private disarm');
    if(method==='Debugger.resume')resumes++;
    if(method==='Runtime.callFunctionOn')classifications++;
    return {};
  },on:(_event:string,listener:(event:unknown)=>void)=>{onPause=listener;},off:()=>{off++;},detach:async()=>{if(++detaches===1)throw Error('private detach');}};
  const page={context:()=>({newCDPSession:async()=>session})};
  const observer=await startClosedBuyQuoteDiagnostic(page as never,true,tag=>tags.push(tag));
  expect(tags).toEqual(['quote-diagnostic-unavailable']);
  expect(off).toBe(0);
  onPause({reason:'exception',data:{objectId:'late-armed'}});
  await expect.poll(()=>detaches).toBe(2);
  await observer.stop();
  expect([disarms,resumes,detaches,off,classifications]).toEqual([2,3,2,1,0]);
  expect(tags).toEqual(['quote-diagnostic-unavailable']);
});
test('FP-005 optional quote diagnostic resumes a rejected in-Page classifier',async()=>{
  const tags:string[]=[];let onPause:(event:unknown)=>void=()=>{throw Error('missing pause listener');};
  let resumes=0,detaches=0;
  const session={send:async(method:string)=>{
    if(method==='Runtime.callFunctionOn')throw Error('private classifier detail');
    if(method==='Debugger.resume')resumes++;
    return {};
  },on:(_event:string,listener:(event:unknown)=>void)=>{onPause=listener;},off:()=>{},detach:async()=>{detaches++;}};
  const page={context:()=>({newCDPSession:async()=>session})};
  const observer=await startClosedBuyQuoteDiagnostic(page as never,true,tag=>tags.push(tag));
  onPause({reason:'exception',data:{objectId:'closed'}});
  await expect.poll(()=>resumes).toBe(1);
  await observer.stop();
  expect(detaches).toBe(1);
  expect(tags).toEqual(['quote-diagnostic-armed','quote-exception-unknown']);
});
test('FP-005 optional quote diagnostic resumes unknown and classifies caught exception without raw text',async({page})=>{
  const tags:string[]=[];
  const observer=await startClosedBuyQuoteDiagnostic(page,true,tag=>tags.push(tag));
  try{
    expect(await page.evaluate(()=>{try{throw Error('private raw cannot escape');}catch{return 7;}})).toBe(7);
    expect(await page.evaluate(()=>{try{throw Error('Failed or incomplete simulation');}catch{return 11;}})).toBe(11);
    await expect.poll(()=>tags).toContain('quote-exception-simulation');
    expect(tags).not.toContain('private raw cannot escape');
    expect(tags).toEqual(['quote-diagnostic-armed','quote-exception-simulation']);
  }finally{await observer.stop();}
  expect(await page.evaluate(()=>13)).toBe(13);
});
test('FP-005 optional quote diagnostic resumes promise rejection and stops after first known tag',async({page})=>{
  const tags:string[]=[];
  const observer=await startClosedBuyQuoteDiagnostic(page,true,tag=>tags.push(tag));
  try{
    expect(await page.evaluate(()=>Promise.reject(Error('Quote context mismatch')).catch(()=>17))).toBe(17);
    await expect.poll(()=>tags).toContain('quote-exception-context');
    expect(await page.evaluate(()=>{try{throw Error('Failed or incomplete simulation');}catch{return 19;}})).toBe(19);
    expect(tags).toEqual(['quote-diagnostic-armed','quote-exception-context']);
  }finally{await observer.stop();}
});
test('FP-005 optional quote diagnostic classifies the exact generation invalidation without text',async({page})=>{
  const tags:string[]=[];
  const observer=await startClosedBuyQuoteDiagnostic(page,true,tag=>tags.push(tag));
  try{
    expect(await page.evaluate(()=>{try{throw Error('Market context changed');}catch{return 23;}})).toBe(23);
    await expect.poll(()=>tags).toContain('quote-exception-market-changed');
    expect(tags).toEqual(['quote-diagnostic-armed','quote-exception-market-changed']);
  }finally{await observer.stop();}
  expect(await page.evaluate(()=>31)).toBe(31);
});
test('FP-005 optional quote diagnostic reports one unknown on ordinary stop',async({page})=>{
  const tags:string[]=[];
  const observer=await startClosedBuyQuoteDiagnostic(page,true,tag=>tags.push(tag));
  expect(await page.evaluate(()=>{try{throw Error('private one-off value');}catch{return 21;}})).toBe(21);
  await observer.stop();
  expect(tags).toEqual(['quote-diagnostic-armed','quote-exception-unknown']);
});
test('FP-005 optional quote diagnostic bounds unknown exceptions and always resumes',async({page})=>{
  const tags:string[]=[];
  const observer=await startClosedBuyQuoteDiagnostic(page,true,tag=>tags.push(tag));
  try{
    expect(await page.evaluate(()=>{
      let getterCalls=0;const accessor=Object.defineProperty({},'message',{get(){getterCalls++;return 'private getter';}});
      try{throw accessor;}catch{}
      for(let i=0;i<31;i++)try{throw Error('unclassified');}catch{}
      return getterCalls;
    })).toBe(0);
    await expect.poll(()=>tags).toContain('quote-exception-unknown');
    expect(tags).toEqual(['quote-diagnostic-armed','quote-exception-unknown']);
    expect(await page.evaluate(()=>29)).toBe(29);
  }finally{await observer.stop();}
});
test('FP-005 simulated UI readiness excludes provisional outcomes before Original',async({page})=>{
  // Render the actual TradePanel; this is UI simulation, never native admission.
  const entry="import {mountRetainedReadinessControl} from '/e2e/fixtures/trade-flow.tsx'; mountRetainedReadinessControl();";
  await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:entry}));
  await page.goto('/');
  await expect(page.getByRole('radio',{name:'Outcome 1',exact:true})).toBeVisible();
  let ready=false;
  const pending=waitForRetainedMarketReadiness(page,3000).then(()=>{ready=true;});
  try{
    await page.waitForTimeout(80);
    expect(ready,'Provisional display cannot release Root Original').toBe(false);
    await page.getByRole('button',{name:'Verify display',exact:true}).click();
    await pending;
    await expect(page.getByRole('radio',{name:'Yes',exact:true})).toBeVisible();
  }finally{await pending.catch(()=>{});}
});
test('FP-005 post-preparation Buy waits for withdrawn market UI recovery',async({page})=>{
  test.setTimeout(45000);
  const projection=JSON.parse(readFileSync(new URL('../../../clients/ts/tests/fixtures/market-projection.json',import.meta.url),'utf8'));
  const market=projection.markets.find((row:{original_terms:{question:{predicate:number}}})=>row.original_terms.question.predicate===0).market_id as string;
  let unavailable=false;
  const entry="import {mount} from '/e2e/fixtures/trade-flow.tsx'; mount();";
  await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:entry}));
  await page.route('**/markets',route=>unavailable?route.fulfill({status:503,body:'Unavailable'}):route.fulfill({json:projection}));
  await page.goto('/markets/'+market);
  await waitForRetainedMarketReadiness(page,5000);
  unavailable=true;
  await page.getByRole('button',{name:'Refetch markets',exact:true}).click();
  await expect(page.getByText("Can't load markets right now. Your activity is kept.",{exact:true})).toBeVisible();
  expect(await page.getByRole('radio',{name:'Yes',exact:true}).count()).toBe(0);
  await expect(page.getByLabel('Wallet prompts',{exact:true})).toHaveText('0');
  // A later SAME public read recovers. This is actual App/driver UI simulation;
  // it supplies no native authority, packet, signature or monetary proof.
  const restore=setTimeout(()=>{unavailable=false;},12000);
  try{
    const action={schema:'fp005-public-control/v1',instance:'11'.repeat(32),root_nonce:'22'.repeat(32),context_sha256:'33'.repeat(32),phase:'drive_action',action_kind:'buy',
      parameters_base64:Buffer.from(JSON.stringify({market_id:market,outcome_label:'Yes',amount:'10',response_fault:'none'})).toString('base64')} as PublicBrowserControl;
    const forwarded=await driveRetainedBrowserAction(page,action,'http://127.0.0.1:8899');
    expect(forwarded()).toBe(0);
    await expect(page.getByLabel('Wallet prompts',{exact:true})).toHaveText('1');
    await expect(page.getByLabel('Send count',{exact:true})).toHaveText('1');
  }finally{clearTimeout(restore);}
});
test('FP-005 buy-only document readiness requires exact route and chain-backed blank ticket',async({page})=>{
  // Actual App fixture with simulated local UI data: no native money admission.
  const projection=JSON.parse(readFileSync(new URL('../../../clients/ts/tests/fixtures/market-projection.json',import.meta.url),'utf8'));
  const market=projection.markets.find((row:{original_terms:{question:{predicate:number}}})=>row.original_terms.question.predicate===0).market_id as string;
  const entry="import {mount} from '/e2e/fixtures/trade-flow.tsx'; mount();";
  await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:entry}));
  await page.route('**/markets',route=>route.fulfill({json:projection}));
  await page.goto('/markets/'+market);
  await waitForRetainedBuyMarketReadiness(page,'http://127.0.0.1:4173',market,5000);
  const panel=page.getByRole('region',{name:'Purchase',exact:true});
  await expect(panel.locator('.trade-market-status')).toHaveAttribute('data-state','open');
  const other=market==='f'.repeat(64)?'e'.repeat(64):'f'.repeat(64);
  await page.evaluate(id=>history.replaceState(null,'','/markets/'+id),other);
  await expect(waitForRetainedBuyMarketReadiness(page,'http://127.0.0.1:4173',market,250)).rejects.toThrow(/route/);
  await expect(waitForRetainedBuyMarketReadiness(page,'http://127.0.0.1:4173',other,250)).rejects.toThrow();
  await page.evaluate(id=>history.replaceState(null,'','/markets/'+id),market);
  await waitForRetainedBuyMarketReadiness(page,'http://127.0.0.1:4173',market,5000);
  const amount=panel.locator('.ticket-amount input');
  await expect(amount).toHaveCount(1);
  await amount.fill('10');
  await expect(panel.getByRole('button',{name:'Enter amount',exact:true})).toHaveCount(0);
  await expect(waitForRetainedBuyMarketReadiness(page,'http://127.0.0.1:4173',market,250)).rejects.toThrow();
});
test('FP-005 selected Buy navigation waits for delayed actual App projection',async({page})=>{
  // UI-only local App fixture; no ProductionHost, wallet or native admission.
  const projection=JSON.parse(readFileSync(new URL('../../../clients/ts/tests/fixtures/market-projection.json',import.meta.url),'utf8'));
  const market=projection.markets.find((row:{original_terms:{question:{predicate:number}}})=>row.original_terms.question.predicate===0).market_id as string;
  const entry="import {mount} from '/e2e/fixtures/trade-flow.tsx'; mount();";
  await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:entry}));
  let release!:()=>void;const gate=new Promise<void>(resolve=>{release=resolve;});let released=false;
  await page.route('**/markets',async route=>{await gate;released=true;await route.fulfill({json:projection});});
  await page.goto('/markets/'+market,{waitUntil:'domcontentloaded'});
  const ready=waitForRetainedBuyMarketReadiness(page,'http://127.0.0.1:4173',market,5000);
  let settled=false;void ready.then(()=>{settled=true;},()=>{settled=true;});
  try { await page.waitForTimeout(80);expect(settled).toBe(false);expect(released).toBe(false);release();await ready;expect(released).toBe(true); }
  finally { release();await ready.catch(()=>{}); }
});

test('FP-005 retained nonterminal journal opens the actual Activity control before checking status',async({page})=>{
  test.setTimeout(25000);
  const projection=JSON.parse(readFileSync(new URL('../../../clients/ts/tests/fixtures/market-projection.json',import.meta.url),'utf8'));
  const entry="import {mount} from '/e2e/fixtures/trade-flow.tsx'; mount({trackDelayMs:1200});";
  await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:entry}));
  await page.route('**/markets',route=>route.fulfill({json:{...projection,markets:projection.markets.map((row:typeof projection.markets[number],index:number)=>index===0?{...row,observed:{...row.observed,status:'open'}}:row)}}));
  await page.goto('/');
  await expect(page.getByRole('radio',{name:'Team 1',exact:true})).toBeVisible();
  await page.getByRole('textbox',{name:'Amount USDC',exact:true}).fill('2.000001');
  const buy=page.getByRole('region',{name:'Purchase',exact:true}).getByRole('button',{name:/^Buy /});
  await expect(buy).toBeEnabled();await buy.click();
  await expect(page.getByLabel('Operation state',{exact:true})).toHaveText('UNKNOWN');
  const id=await page.getByLabel('Operation id',{exact:true}).textContent();expect(id).toBeTruthy();
  await expect(page.getByRole('dialog',{name:'Activity',exact:true})).toHaveCount(0);
  await clickRetainedJournalStatus(page,id!);
  const drawer=page.getByRole('dialog',{name:'Activity',exact:true});
  await expect(drawer.getByRole('region',{name:'Operations',exact:true})).toBeVisible();
  await expect(page.getByRole('link',{name:'Leaderboard',exact:true})).toHaveCount(0);
  const close=drawer.getByRole('button',{name:'Close',exact:true});
  await expect(close).toBeDisabled();
  await closeRetainedUserActivity(page);
  await expect(drawer).toHaveCount(0);
  await expect(page.getByLabel('Tracked id',{exact:true})).toHaveText(id!);
  await clickRetainedJournalStatus(page,id!);
  await expect(close).toBeEnabled();
  await close.evaluate(button=>(button as HTMLButtonElement).disabled=true);
  await expect(closeRetainedUserActivity(page)).rejects.toThrow('One enabled actual Activity close button');
  await close.evaluate(button=>(button as HTMLButtonElement).disabled=false);
  await close.evaluate(button=>(button as HTMLElement).hidden=true);
  await expect(closeRetainedUserActivity(page)).rejects.toThrow('One enabled actual Activity close button');
  await drawer.locator('button[hidden]').evaluate(button=>(button as HTMLElement).hidden=false);
  await drawer.evaluate(element=>{const duplicate=document.createElement('button');duplicate.textContent='Close';duplicate.dataset.duplicateClose='';element.appendChild(duplicate);});
  await expect(closeRetainedUserActivity(page)).rejects.toThrow('One enabled actual Activity close button');
  await drawer.locator('[data-duplicate-close]').evaluate(button=>button.remove());
  await closeRetainedUserActivity(page);
  await expect(drawer).toHaveCount(0);
  await expect(page.getByRole('link',{name:'Leaderboard',exact:true})).toBeVisible();
  await expect(closeRetainedUserActivity(page)).rejects.toThrow('One actual Activity drawer to close');
  await clickRetainedJournalStatus(page,id!);
  await expect(page.getByLabel('Wallet prompts',{exact:true})).toHaveText('1');
  await expect(page.getByLabel('Send count',{exact:true})).toHaveText('1');
});

test('FP-005 retained lifecycle status uses its visible operator journal before and after reload',async({page},info)=>{
  test.setTimeout(45000);
  await page.goto(`/e2e/fixtures/demo-lifecycle.html?db=fp005-owner-${info.workerIndex}-${Date.now()}`);
  await expect(page.locator('#ready')).toHaveText('Simulated lifecycle browser fixture ready');
  await page.evaluate(()=>(window as any).lifecycleFixture.initialize('pause'));
  await page.getByLabel('Номер прогона',{exact:true}).fill('1');
  await page.getByRole('button',{name:'Прочитать прогон',exact:true}).click();
  await expect(page.getByText('Курсор реконструкции: 4',{exact:true})).toBeVisible();
  await page.getByLabel('Я понимаю, что это реконструкция с модельным временем',{exact:true}).check();
  await page.getByLabel('Цена CU, micro-lamports',{exact:true}).fill('0');
  await page.getByRole('button',{name:'Подготовить исходное действие',exact:true}).click();
  await page.getByRole('button',{name:'Проверить действие',exact:true}).click();
  await page.getByRole('button',{name:'Подписать действие',exact:true}).click();
  await expect.poll(()=>page.evaluate(async()=>(await (window as any).lifecycleFixture.records())[0]?.state)).toBe('UNKNOWN');
  const id=await page.evaluate(async()=>(await (window as any).lifecycleFixture.records())[0]?.id as string);
  expect(id).toBeTruthy();
  await expect(page.getByRole('dialog',{name:'Activity',exact:true})).toHaveCount(0);
  await clickRetainedJournalStatus(page,id,'lifecycle');
  await expect(page.getByRole('region',{name:'Наблюдение реконструкции '+id,exact:true})).toBeVisible();
  await expect(page.getByRole('dialog',{name:'Activity',exact:true})).toHaveCount(0);
  const before=await page.evaluate(()=>(window as any).lifecycleFixture.counters());
  expect(before.prompts).toBe(1);expect(before.posts).toHaveLength(1);
  await page.reload();await expect(page.locator('#ready')).toHaveText('Simulated lifecycle browser fixture ready');
  await clickRetainedJournalStatus(page,id,'lifecycle');
  await expect(page.getByRole('dialog',{name:'Activity',exact:true})).toHaveCount(0);
  const after=await page.evaluate(()=>(window as any).lifecycleFixture.counters());
  expect(after.prompts).toBe(0);expect(after.posts).toHaveLength(0);
});

test('FP-005 retained Admin auth ignores withdrawn market while Buyer still requires verified Purchase',async({page})=>{
  test.setTimeout(25000);
  const seed=JSON.parse(readFileSync(new URL('./fixtures/fp020-public.json',import.meta.url),'utf8'));
  const selected=seed.markets[0].market_id as string;
  const entry=`import {mount} from '/e2e/fixtures/fp020-social.tsx';
    await mount({rest:true,seed:${JSON.stringify(seed)},interactiveSimulation:true});
    const original=window.fetch;window.fetch=(request,init)=>{
      const url=new URL(request instanceof Request?request.url:String(request),location.origin);
      return url.origin===location.origin&&url.pathname==='/markets'
        ?Promise.resolve(new Response('{}',{status:503})):original(request,init);
    };`;
  await page.route('**/*',route=>['127.0.0.1','localhost'].includes(new URL(route.request().url()).hostname)
    ?route.continue():route.abort('blockedbyclient'));
  await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:entry}));
  await page.goto('/markets/'+selected);
  await expect(page.getByText("Can't load markets right now. Your activity is kept.",{exact:true})).toBeVisible();
  // The fixture's mock auth is signed in, while its walletSlot omits the
  // production host's Sign out control. Supply only that host UI marker here.
  await page.getByText('Simulated wallet · confirmation required',{exact:true}).evaluate(node=>{
    const button=document.createElement('button');button.type='button';button.textContent='Sign out';node.replaceWith(button);
  });
  const signOut=page.getByRole('button',{name:'Sign out',exact:true});
  await expect(signOut).toBeVisible();
  await expect(page.getByRole('region',{name:'Purchase',exact:true}).getByRole('radio')).toHaveCount(0);
  const roles={admin:'known-admin',buyer:'known-buyer'};
  await waitRetainedAuthSessionUi(page,roles.admin,roles,250);
  await expect(waitRetainedAuthSessionUi(page,roles.buyer,roles,250)).rejects.toThrow();
  await expect(waitRetainedAuthSessionUi(page,'unknown-wallet',roles,250)).rejects.toThrow('Known retained auth role');
  await signOut.evaluate(button=>(button as HTMLElement).hidden=true);
  await expect(waitRetainedAuthSessionUi(page,roles.admin,roles,250)).rejects.toThrow();
});

test('FP-005 terminal Buyer auth waits for actual App Claim before driving its review',async({page})=>{
  test.setTimeout(30000);
  const seed=JSON.parse(readFileSync(new URL('./fixtures/fp020-public.json',import.meta.url),'utf8'));
  const market=seed.markets[0].market_id as string;
  const entry=`import {mount} from '/e2e/fixtures/fp020-social.tsx'; await mount({rest:true,seed:${JSON.stringify(seed)},interactiveSimulation:true});`;
  await page.route('**/*',route=>['127.0.0.1','localhost'].includes(new URL(route.request().url()).hostname)
    ?route.continue():route.abort('blockedbyclient'));
  await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:entry}));
  await page.goto('/markets/'+market);
  await waitForRetainedMarketReadiness(page,5000);
  // The actual App fixture supplies simulated auth/journal, not native proof.
  // Its wallet slot lacks only the production host's signed-in UI marker.
  await page.getByText('Simulated wallet · confirmation required',{exact:true}).evaluate(node=>{
    const button=document.createElement('button');button.type='button';button.textContent='Sign out';node.replaceWith(button);
  });
  const roles={admin:'known-admin',buyer:'known-buyer'};
  await waitRetainedAuthSessionUi(page,roles.buyer,roles,1000);
  await page.evaluate(()=>window.fp020Visual.status('resolved'));
  const status=page.getByRole('region',{name:'Purchase',exact:true}).getByLabel('Purchase market status');
  await expect(status).toHaveAttribute('data-state','closed');
  await expect(page.getByRole('button',{name:'Check your payout',exact:true})).toHaveCount(0);
  expect(await retainedClaimReviewTags(page)).toEqual(['claim-review-button-absent','claim-market-closed','claim-modal-none']);
  // Auth must not acknowledge a closed market while its Claim is still absent.
  await expect(waitRetainedAuthSessionUi(page,roles.buyer,roles,250)).rejects.toThrow();
  const ready=waitRetainedAuthSessionUi(page,roles.buyer,roles,5000);
  await page.evaluate(()=>window.fp020Visual.claims('win'));
  await ready;
  expect(await retainedClaimReviewTags(page)).toEqual(['claim-review-button-enabled','claim-market-closed','claim-modal-none']);
  const claimButton=page.getByRole('button',{name:'Check your payout',exact:true});
  await claimButton.evaluate(button=>(button as HTMLButtonElement).disabled=true);
  expect((await retainedClaimReviewTags(page))[0]).toBe('claim-review-button-disabled');
  await claimButton.evaluate(button=>{(button as HTMLButtonElement).disabled=false;(button as HTMLElement).hidden=true;});
  expect((await retainedClaimReviewTags(page))[0]).toBe('claim-review-button-hidden');
  await page.getByRole('button',{name:'Check your payout',exact:true,includeHidden:true})
    .evaluate(button=>(button as HTMLElement).hidden=false);
  const action={schema:'fp005-public-control/v1',instance:'11'.repeat(32),root_nonce:'22'.repeat(32),context_sha256:'33'.repeat(32),phase:'drive_action',action_kind:'claim',
    parameters_base64:Buffer.from(JSON.stringify({market_id:market,response_fault:'none'})).toString('base64')} as PublicBrowserControl;
  const stages:string[]=[];
  const forwarded=await driveRetainedBrowserAction(page,action,'http://127.0.0.1:8899',stage=>stages.push(stage));
  expect(forwarded()).toBe(0);
  expect(stages).toEqual(['review','prepare','sign']);
  const wallet=page.getByRole('dialog',{name:'Simulated wallet request',exact:true});
  await expect(wallet).toContainText('Simulated claim');
  expect(await retainedClaimReviewTags(page)).toContain('claim-modal-open');
  await wallet.getByRole('button',{name:'Confirm simulation',exact:true}).click();
  await expect.poll(()=>page.evaluate(()=>window.fp020Visual.journal().length)).toBe(1);
  expect(await page.evaluate(()=>window.fp020Visual.prompts())).toBe(1);
});

test('FP-005 model due UI sequence keeps actual App buy claim Activity and background access',async({page})=>{
  test.setTimeout(45000);
  const seed=JSON.parse(readFileSync(new URL('./fixtures/fp020-public.json',import.meta.url),'utf8'));
  const market=seed.markets[0].market_id as string;
  const entry=`import {mount} from '/e2e/fixtures/fp020-social.tsx'; await mount({rest:true,seed:${JSON.stringify(seed)},interactiveSimulation:true});`;
  await page.route('**/*',route=>['127.0.0.1','localhost'].includes(new URL(route.request().url()).hostname)
    ?route.continue():route.abort('blockedbyclient'));
  await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:entry}));
  await page.goto('/markets/'+market+'?o=0');
  await expect(page.getByText('MODEL · Scripted score, clock and settlement; metadata simulation only.',{exact:true})).toBeVisible();
  const panel=page.getByRole('region',{name:'Purchase',exact:true});
  // Clock and score follow the public replay. The seeded market exists at 0/2700
  // only as a UI scene; genuine market birth, lifecycle and C5 remain S4 evidence.
  const due=[
    [0,'open',[0,0]],[2700,'open',[0,0]],[3300,'open',[1,0]],
    [3301,'open',[1,0]],[5100,'paused',[1,1]],[5101,'paused',[1,1]],
    [5580,'paused',[1,2]],[5581,'paused',[1,2]],[5700,'resolved',[1,2]],
  ] as const;
  for(const [second,status,score] of due){
    await page.evaluate(([time,next,result])=>{window.fp020Visual.tick(result,String(time*1000));window.fp020Visual.status(next);},
      [second,status,score] as const);
    await expect(panel.getByLabel('Purchase market status'),`model due ${second}`).toHaveText(status==='open'?'Open':status==='paused'?'Paused':'Closed');
    if(second===3300){
      await panel.getByRole('textbox',{name:'Amount USDC',exact:true}).fill('10');
      await panel.getByRole('button',{name:'Buy Yes',exact:true}).click();
      const wallet=page.getByRole('dialog',{name:'Simulated wallet request',exact:true});
      await expect(wallet).toContainText('Simulated purchase');
      await wallet.getByRole('button',{name:'Confirm simulation',exact:true}).click();
      await page.getByRole('region',{name:'Activity',exact:true}).getByRole('button',{name:'Activity',exact:true}).click();
      await closeRetainedUserActivity(page);
      await expect(page.getByRole('link',{name:'Profile',exact:true})).toBeVisible();
    }
    if(second===5700){
      await page.evaluate(()=>window.fp020Visual.claims('win'));
      await page.getByRole('button',{name:'Check your payout',exact:true}).click();
      await page.getByRole('button',{name:'Review claim',exact:true}).click();
      await page.getByRole('dialog',{name:'Claim review',exact:true}).getByRole('button',{name:'Sign claim',exact:true}).click();
      const wallet=page.getByRole('dialog',{name:'Simulated wallet request',exact:true});
      await expect(wallet).toContainText('Simulated claim');
      await wallet.getByRole('button',{name:'Confirm simulation',exact:true}).click();
      await page.getByRole('region',{name:'Activity',exact:true}).getByRole('button',{name:'Activity',exact:true}).click();
      await closeRetainedUserActivity(page);
      await expect(page.getByRole('link',{name:'Profile',exact:true})).toBeVisible();
    }
  }
  expect(await page.evaluate(()=>window.fp020Visual.prompts())).toBe(2);
  expect(await page.evaluate(()=>window.fp020Visual.journal())).toHaveLength(2);
});

test('FP-005 exact fresh NORMAL artifact bundle and all twelve families',async()=>{
  const pins=await sourceExpectedInvocation();const checked=await loadRootCurrentCompletedBundle(await sourceReadPort(pins),pins);
  expect(checked.schema).toBe('fp005.cp6.checked/v1');expect(checked.familyCount).toBe(12);
  expect(checked.bundle.invocation.nonce).toBe(pins.nonce);expect(checked.bundle.invocation.mode).toBe('NORMAL');
  expect(checked.bundle.bindings.candidate_code_digest).toBe(pins.candidateCodeDigest);
  expect(checked.bundle.bindings.market_runs).toEqual(pins.marketRuns);
  expect(checked.bundle.invocation.input_sha256).toBe(pins.inputSha256);
  expect(checked.localReadyCandidate).toBe(false);expect(checked.operatorRehearsalStatus).toBe('pending');
});
test('FP-005 tampered complete bundle is rejected by independent checker',async()=>{
  const pins=await sourceExpectedInvocation();const checked=await loadRootCurrentCompletedBundle(await sourceReadPort(pins),pins);
  await expect(checkCompletedBundle(Buffer.from(JSON.stringify({...checked.bundle,n:2})+'\n'),pins)).rejects.toThrow();
  const altered=structuredClone(checked.bundle) as any;altered.bindings.market_runs[1].market_id=altered.bindings.market_runs[0].market_id;
  await expect(checkCompletedBundle(Buffer.from(JSON.stringify(altered)+'\n'),pins)).rejects.toThrow();
});
test('FP-005 recorded exact opt-in SVG renders at 360 and 1440',async({page})=>{
  const pins=await sourceExpectedInvocation();const checked=await loadRootCurrentCompletedBundle(await sourceReadPort(pins),pins);
  const artifact=checked.bundle.artifacts.find(row=>row.id===checked.bundle.export.svg_artifact_id);
  expect(artifact?.kind).toBe('svg');expect(checked.bundle.export.consent).toBe(true);
  const raw=Buffer.from(artifact!.raw_base64,'base64');expect(raw.length).toBeGreaterThan(0);expect(raw.length).toBeLessThanOrEqual(1048576);
  const svg=new TextDecoder('utf-8',{fatal:true}).decode(raw);
  await page.route('**/*',route=>route.abort());
  const structure=await page.evaluate(source=>{
    const doc=new DOMParser().parseFromString(source,'image/svg+xml');const root=doc.documentElement;
    const unsafe=doc.querySelector('parsererror,script,foreignObject,iframe,object,embed')!==null
      ||Array.from(doc.querySelectorAll('*')).some(element=>Array.from(element.attributes).some(attribute=>
        /^on/i.test(attribute.name)||/javascript:|expression\s*\(|url\s*\(/i.test(attribute.value)
        ||element.localName!=='a'&&['href','xlink:href','src'].includes(attribute.name)&&/^(?:https?:|\/\/)/i.test(attribute.value)));
    return {unsafe,localName:root.localName,label:root.getAttribute('aria-label'),width:Number(root.getAttribute('width')),
      height:Number(root.getAttribute('height')),text:root.textContent};
  },svg);
  expect(structure.unsafe).toBe(false);expect(structure.localName).toBe('svg');
  expect(structure.width).toBeGreaterThan(0);expect(structure.height).toBeGreaterThan(0);
  expect(structure.text).toMatch(/tUSDC|test token|simulat/i);
  for(const width of [360,1440]){
    await page.setViewportSize({width,height:1000});
    await page.setContent('<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; img-src data:; style-src \'unsafe-inline\'"><style>body{margin:0}img{display:block;max-width:100%;height:auto}</style><img alt="Recorded opted-in card">');
    const image=page.getByAltText('Recorded opted-in card');await image.evaluate((node,source)=>{(node as HTMLImageElement).src='data:image/svg+xml;base64,'+source;},raw.toString('base64'));
    await image.evaluate(node=>(node as HTMLImageElement).decode());const box=await image.boundingBox();
    expect(box!.width).toBeGreaterThan(0);expect(box!.width).toBeLessThanOrEqual(width);
    expect(box!.height).toBeCloseTo(box!.width*structure.height/structure.width,1);
    expect(await image.evaluate(node=>(node as HTMLImageElement).naturalWidth)).toBe(structure.width);
  }
});
test('FP-005 recorded physical browser and Node receipts correlate',async()=>{
  const pins=await sourceExpectedInvocation();const checked=await loadRootCurrentCompletedBundle(await sourceReadPort(pins),pins);
  requireRecordedBrowserCustody(checked);
});
test('FP-005 immutable historical material pair matches current code ELF and inputs',async()=>{
  const historical=await readRootHistoricalMaterialPair(ROOT);
  expect(historical.schema).toBe('fp005.cp6.checked/v1');expect(historical.familyCount).toBe(12);
  expect(historical.bundle.numeric_rows).toHaveLength(16);
  expect(historical.bundle.invocation.mode).toBe('NORMAL');expect(historical.bundle.n).toBe(1);
  expect(historical.localReadyCandidate).toBe(false);expect(historical.operatorRehearsalStatus).toBe('pending');
});
