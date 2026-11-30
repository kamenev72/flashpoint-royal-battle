import {test,expect,type Page} from '@playwright/test';
import {mkdir} from 'node:fs/promises';

const run=(page:Page,script:string)=>page.evaluate(script);
const screenshotRunId=`${Date.now()}-${process.pid}`;
async function open(page:Page,db:string){
 await page.goto(`/e2e/fixtures/demo-lifecycle.html?db=${db}`);
 await expect(page.locator('#ready')).toHaveText('Simulated lifecycle browser fixture ready');
}
async function reviewInPanel(page:Page,price='0'){
 await page.getByLabel('Номер прогона').fill('1');
 await page.getByRole('button',{name:'Прочитать прогон'}).click();
 await expect(page.getByText('Курсор реконструкции: 4')).toBeVisible();
 await page.getByLabel(/Я понимаю, что это реконструкция/).check();
 await page.getByLabel('Цена CU, micro-lamports').fill(price);
 await page.getByRole('button',{name:'Подготовить исходное действие'}).click();
 await page.getByRole('button',{name:'Проверить действие'}).click();
 await expect(page.getByRole('dialog')).toBeVisible();
}

// Browser/IndexedDB/controller evidence only. Actual source, SBF and devnet n=0.
test('original review commits Signed before relay; HTTP 2xx remains UNKNOWN',async({page},info)=>{
 await open(page,`demo-order-${info.workerIndex}-${Date.now()}`);
 await run(page,"lifecycleFixture.initialize('pause')");
 await reviewInPanel(page);
 const review=await run(page,'lifecycleFixture.review()') as any;
 expect(review.intent.action.kind).toBe('pause');expect(review.lastValidBlockHeight).toBe('200');
 await run(page,"lifecycleFixture.defer('commit')");
 await page.getByRole('button',{name:'Подписать действие'}).click();
 await expect.poll(()=>run(page,'lifecycleFixture.counters().events')).toContain('commit-start');
 expect((await run(page,'lifecycleFixture.counters()') as any).posts).toHaveLength(0);
 await run(page,'lifecycleFixture.release()');
 await expect.poll(()=>run(page,'lifecycleFixture.records().then(rows=>rows[0]?.state)')).toBe('UNKNOWN');
 const {events,prompts,posts}=await run(page,'lifecycleFixture.counters()') as any;
 expect(prompts).toBe(1);expect(posts).toHaveLength(1);expect(events.indexOf('backend-submit')).toBeGreaterThan(events.indexOf('durable'));
 expect(events.slice(events.indexOf('durable')+1,events.indexOf('backend-submit'))).toContain('readback');
 expect(await run(page,'lifecycleFixture.safeView()')).not.toContain('AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8');
});

for(const kind of ['create_then_pause','pause','fence','extend_then_resume','resume','resolve','void']){
 for(const price of ['0','17'])test(`native ${kind} CU ${price} keeps typed preparation and exact message SHA`,async({page},info)=>{
  await open(page,`demo-matrix-${kind}-${price}-${info.workerIndex}-${Date.now()}`);
  const bindings=await page.evaluate(async({kind,price})=>(window as any).lifecycleFixture.initialize(kind,{computeUnitPriceMicroLamports:price}),{kind,price}) as any;
  await reviewInPanel(page,price);
  const review=await run(page,'lifecycleFixture.review()') as any;
  expect(review.intent).toEqual(bindings.original);expect(review.preparationId).toBe(bindings.preparation.preparation_id);
  expect(review.sourceDigest).toBe(bindings.preparation.source_digest);expect(review.expectedCursor).toBe('4');
  expect(review.computeUnitPriceMicroLamports).toBe(price);expect(review.blockhash).toBe(bindings.preparation.blockhash);
  expect((await run(page,'lifecycleFixture.counters()') as any).reviewedMessageSha256).toBe(bindings.preparation.expected_message_sha256);
  await page.getByRole('button',{name:'Подписать действие'}).click();
  await expect.poll(()=>run(page,'lifecycleFixture.records().then(rows=>rows[0]?.state)')).toBe('UNKNOWN');
  const record=(await run(page,'lifecycleFixture.records()') as any[])[0],packet=JSON.parse(record.packet);
  expect(packet.messageSha256).toBe(bindings.preparation.expected_message_sha256);
  expect(packet.lifecycleBinding.originalIntent).toEqual(bindings.original);expect(packet.lastValidBlockHeight).toBe('200');
  expect((await run(page,'lifecycleFixture.counters()') as any).prompts).toBe(1);
 });
}

for(const fault of ['viewer','anonymous','expired'])test(`${fault} has no signing prompt or backend POST`,async({page},info)=>{
 await open(page,`demo-auth-${fault}-${info.workerIndex}-${Date.now()}`);
 await page.evaluate(async fault=>(window as any).lifecycleFixture.initialize('pause',{viewer:fault==='viewer',anonymous:fault==='anonymous'}),fault);
 if(fault==='expired'){await run(page,'lifecycleFixture.prepare()');await run(page,'lifecycleFixture.expire()');}
 else{
  await page.getByLabel('Номер прогона').fill('1');await page.getByRole('button',{name:'Прочитать прогон'}).click();
  await expect(page.getByText('Курсор реконструкции: 4')).toBeVisible();
  await expect(page.getByRole('button',{name:'Подготовить исходное действие'})).toBeDisabled();
  expect(await run(page,'lifecycleFixture.prepare().then(()=>false,()=>true)')).toBe(true);
 }
 expect(await run(page,'lifecycleFixture.submit().then(()=>false,()=>true)')).toBe(true);
 const counts=await run(page,'lifecycleFixture.counters()') as any;expect(counts.prompts).toBe(0);expect(counts.posts).toHaveLength(0);expect(counts.prepares).toBe(fault==='expired'?1:0);
});

test('actual IndexedDB reload tracks after logout and fresh auth resends only original bytes',async({page},info)=>{
 await open(page,`demo-reload-${info.workerIndex}-${Date.now()}`);await run(page,"lifecycleFixture.initialize('pause')");
 await reviewInPanel(page);await page.getByRole('button',{name:'Подписать действие'}).click();
 await expect.poll(()=>run(page,'lifecycleFixture.records().then(rows=>rows[0]?.state)')).toBe('UNKNOWN');
 const before=(await run(page,'lifecycleFixture.records()') as any[])[0],first=(await run(page,'lifecycleFixture.counters()') as any).posts[0];
 await page.reload();await expect(page.locator('#ready')).toHaveText('Simulated lifecycle browser fixture ready');
 const tracked=await run(page,'lifecycleFixture.track()') as any;
 expect(tracked.record.packet).toBe(before.packet);expect(tracked.record.state).toBe('UNKNOWN');
 expect(tracked.record.lifecycleBinding).toEqual(before.lifecycleBinding);
 const packet=JSON.parse(tracked.record.packet);expect(packet.lifecycleBinding.expectedCursor).toBe('4');expect(packet.lastValidBlockHeight).toBe('200');
 const anonymous=await run(page,'lifecycleFixture.counters()') as any;
 expect(anonymous.prompts).toBe(0);expect(anonymous.prepares).toBe(0);expect(anonymous.posts).toHaveLength(0);expect(anonymous.unauthenticatedReads).toBeGreaterThan(0);
 expect((await run(page,'lifecycleFixture.resend()') as any).state).toBe('UNKNOWN');expect((await run(page,'lifecycleFixture.counters()') as any).posts).toHaveLength(0);
 await run(page,'lifecycleFixture.freshAuth()');expect((await run(page,'lifecycleFixture.resend()') as any).state).toBe('UNKNOWN');
 const fresh=await run(page,'lifecycleFixture.counters()') as any;expect(fresh.posts).toEqual([first]);expect(fresh.prompts).toBe(0);expect(fresh.prepares).toBe(0);
 expect((await run(page,'lifecycleFixture.records()') as any[])[0].packet).toBe(before.packet);
 const safe=await run(page,'lifecycleFixture.safeView()') as string;
 for(const forbidden of ['AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8','privateKey','CryptoKey','signedMessage','signatureType'])expect(safe).not.toContain(forbidden);
});

test('same-ID concurrent tab reservation cannot prompt a second wallet',async({page,context},info)=>{
 const db=`demo-tabs-${info.workerIndex}-${Date.now()}`;await open(page,db);
 const bindings=await run(page,"lifecycleFixture.initialize('pause')");await run(page,'lifecycleFixture.prepare()');
 const other=await context.newPage();await open(other,db);await other.evaluate(bindings=>(window as any).lifecycleFixture.attach(bindings),bindings);await run(other,'lifecycleFixture.prepare()');
 await run(page,"lifecycleFixture.defer('wallet')");await run(page,'lifecycleFixture.startSubmit()');
 await expect.poll(()=>run(page,'lifecycleFixture.counters().prompts')).toBe(1);
 const reserved=await run(other,'lifecycleFixture.submit()') as any;expect(reserved.state).toBe('reserved');expect(reserved.packet).toBe(null);
 expect((await run(other,'lifecycleFixture.counters()') as any).prompts).toBe(0);expect((await run(other,'lifecycleFixture.counters()') as any).posts).toHaveLength(0);
 await run(page,'lifecycleFixture.release()');await run(page,'lifecycleFixture.finish()');
 expect((await run(page,'lifecycleFixture.outcome()') as any).record.state).toBe('UNKNOWN');expect((await run(page,'lifecycleFixture.records()') as any[])).toHaveLength(1);
});

for(const fault of ['source','context'])test(`${fault} change before prompt refuses send`,async({page},info)=>{
 await open(page,`demo-change-${fault}-${info.workerIndex}-${Date.now()}`);await run(page,"lifecycleFixture.initialize('pause')");await run(page,'lifecycleFixture.prepare()');
 await run(page,fault==='source'?'lifecycleFixture.sourceChanged()':'lifecycleFixture.contextChanged()');
 expect(await run(page,'lifecycleFixture.submit().then(()=>false,()=>true)')).toBe(true);
 const counts=await run(page,'lifecycleFixture.counters()') as any;expect(counts.prompts).toBe(0);expect(counts.posts).toHaveLength(0);expect(await run(page,'lifecycleFixture.records()')).toEqual([]);
});

for(const fault of ['source','height'])test(`simulated last-attempt ${fault} refusal retains signed UNKNOWN`,async({page},info)=>{
 await open(page,`demo-refusal-${fault}-${info.workerIndex}-${Date.now()}`);await run(page,"lifecycleFixture.initialize('pause')");await run(page,'lifecycleFixture.prepare()');
 await page.evaluate(fault=>(window as any).lifecycleFixture.finalAttemptRefusal(fault),fault);
 const record=await run(page,'lifecycleFixture.submit()') as any;expect(record.state).toBe('UNKNOWN');expect(record.progress).toBe('signed');expect(record.packet).not.toBe(null);
 const counts=await run(page,'lifecycleFixture.counters()') as any;expect(counts.prompts).toBe(1);expect(counts.posts).toHaveLength(1);expect(counts.simulatedTransportExecutions).toBe(0);
 expect((await run(page,'lifecycleFixture.track()') as any).record.packet).toBe(record.packet);
});

test('native postcondition and observation slot need separate finalized exact-wire chain receipt',async({page},info)=>{
 await open(page,`demo-finality-${info.workerIndex}-${Date.now()}`);await run(page,"lifecycleFixture.initialize('pause')");await run(page,'lifecycleFixture.prepare()');
 const original=await run(page,'lifecycleFixture.submit()') as any;await run(page,'lifecycleFixture.logout()');await run(page,'lifecycleFixture.nativeObservation()');
 let tracked=await run(page,'lifecycleFixture.track()') as any;
 expect(tracked.record.state).toBe('UNKNOWN');expect(tracked.native.accounts_satisfied).toBe(true);expect(tracked.native.observation_context_slot).toBe('150');expect(tracked.record.status).toBe(null);
 for(const mode of ['missing','wrong-wire']){
  await page.evaluate(mode=>(window as any).lifecycleFixture.finalizedReceipt(mode),mode);
  tracked=await run(page,'lifecycleFixture.track()') as any;expect(tracked.record.state).toBe('UNKNOWN');expect(tracked.record.packet).toBe(original.packet);
 }
 await run(page,"lifecycleFixture.finalizedReceipt('exact')");tracked=await run(page,'lifecycleFixture.track()') as any;
 expect(tracked.record.state).toBe('finalized');expect(tracked.record.status.slot).toBe('109');expect(tracked.native.observation_context_slot).toBe('150');expect(tracked.record.packet).toBe(original.packet);
 const counts=await run(page,'lifecycleFixture.counters()') as any;expect(counts.prompts).toBe(1);expect(counts.posts).toHaveLength(1);expect(counts.chainReads).toContain('receipt');
});

for(const width of [360,1440])test(`model review screenshot ${width} keeps focus and readable action/debits`,async({page},info)=>{
 await page.setViewportSize({width,height:900});
 await open(page,`demo-visual-${width}-${info.workerIndex}-${Date.now()}`);await run(page,"lifecycleFixture.initialize('create_then_pause')");
 await reviewInPanel(page);const dialog=page.getByRole('dialog');
 await expect(dialog.getByText('Создать рынок и приостановить',{exact:true})).toBeVisible();
 await expect(dialog.getByText('Will Participant 2 equalize before the end of the current half?',{exact:true})).toBeVisible();
 await expect(dialog.getByText('Создатель и паузер',{exact:true})).toBeVisible();
 const overflow=await dialog.evaluate(element=>({page:document.documentElement.scrollWidth-window.innerWidth,dialog:element.scrollWidth-element.clientWidth,offenders:[...document.querySelectorAll('body *')].filter(node=>node.getBoundingClientRect().right>window.innerWidth+1).map(node=>({tag:node.tagName,label:node.getAttribute('aria-label'),text:node.textContent?.slice(0,120),right:node.getBoundingClientRect().right})).slice(-12)}));
 const directory=`../../.local/fp005/browser-review/${screenshotRunId}`;await mkdir(directory,{recursive:true});
 await dialog.evaluate(element=>{element.scrollTop=0;});await page.screenshot({path:`${directory}/review-${width}-action.png`});
 await page.keyboard.press('Tab');expect(await dialog.evaluate(element=>element.contains(document.activeElement))).toBe(true);
 await page.getByRole('button',{name:'Подписать действие'}).focus();
 await expect(dialog.getByLabel('Комиссия сети')).toHaveText('0.000005000 SOL');
 await expect(dialog.getByLabel('Rent')).toHaveText('0.000060000 SOL');
 await expect(dialog.getByLabel('Всего SOL')).toHaveText('0.000065000 SOL');
 await page.screenshot({path:`${directory}/review-${width}-debits.png`});
 expect(overflow.page,JSON.stringify(overflow)).toBeLessThanOrEqual(1);expect(overflow.dialog).toBeLessThanOrEqual(1);
 expect((await run(page,'lifecycleFixture.counters()') as any).prompts).toBe(0);
});
