import {test,expect,type Page} from '@playwright/test';
async function open(page:Page,db:string){await page.goto(`/e2e/fixtures/journal.html?db=${db}`);await expect(page.locator('#ready')).toHaveText('Journal fixture ready');}
const run=(page:Page,script:string)=>page.evaluate(script);
test('real IndexedDB serializes two-tab scope reservation',async({page,context},info)=>{
 const db=`journal-scope-${info.workerIndex}-${Date.now()}`;await open(page,db);const prepared=await run(page,'journalFixture.initialize()');
 const other=await context.newPage();await open(other,db);await other.evaluate(p=>(window as any).journalFixture.attach(p),prepared);
 const results=await Promise.allSettled([run(page,"journalFixture.reserve('first','buy')"),run(other,"journalFixture.reserve('second','buy')")]);
 expect(results.filter(r=>r.status==='fulfilled')).toHaveLength(1);expect(results.filter(r=>r.status==='rejected')).toHaveLength(1);
 expect(await run(page,'journalFixture.list().then(rows=>rows.length)')).toBe(1);
 expect(await run(page,'journalFixture.counters().wallet')).toBe(0);expect(await run(other,'journalFixture.counters().wallet')).toBe(0);
});
test('same-ID second tab cannot prompt during pending wallet request',async({page,context},info)=>{
 const db=`journal-id-${info.workerIndex}-${Date.now()}`;await open(page,db);const prepared=await run(page,'journalFixture.initialize({defer:true})');
 await run(page,'journalFixture.startSubmit()');await expect.poll(()=>run(page,'journalFixture.counters().wallet')).toBe(1);
 const other=await context.newPage();await open(other,db);await other.evaluate(p=>(window as any).journalFixture.attach(p),prepared);
 expect((await run(other,'journalFixture.submit()') as any).state).toBe('reserved');expect(await run(other,'journalFixture.counters().wallet')).toBe(0);
 await run(page,'journalFixture.release()');await run(page,'journalFixture.finish()');expect((await run(page,'journalFixture.read()') as any).state).toBe('RPCaccepted');
 await run(other,'journalFixture.submit()');expect(await run(other,'journalFixture.counters().wallet')).toBe(0);expect((await run(page,'journalFixture.counters()') as any).sends).toHaveLength(1);
});
test('reload and null history retain original packet; explicit resend uses identical bytes',async({page},info)=>{
 await open(page,`journal-reload-${info.workerIndex}-${Date.now()}`);await run(page,'journalFixture.initialize({version:0})');await run(page,"journalFixture.mode('lost')");
 const before=await run(page,'journalFixture.submit()') as any;expect(before.state).toBe('UNKNOWN');expect((await run(page,'journalFixture.counters()') as any).wallet).toBe(1);
 await page.reload();await expect(page.locator('#ready')).toHaveText('Journal fixture ready');
 const after=await run(page,'journalFixture.track()') as any;expect(after.packet).toBe(before.packet);expect(after.state).toBe('UNKNOWN');
 const packet=JSON.parse(before.packet);expect((await run(page,'journalFixture.counters()') as any).statuses).toEqual([{sig:packet.signature,history:true}]);
 await run(page,"journalFixture.mode('expired')");expect((await run(page,'journalFixture.resend()') as any).state).toBe('UNKNOWN');
 const counts=await run(page,'journalFixture.counters()') as any;expect(counts.wallet).toBe(0);expect(counts.sends).toEqual([packet.wireBase64]);expect((await run(page,'journalFixture.read()') as any).packet).toBe(before.packet);
});
test('actual database closure during persistence blocks send and preserves reservation',async({page},info)=>{
 await open(page,`journal-failure-${info.workerIndex}-${Date.now()}`);await run(page,'journalFixture.initialize()');await run(page,'journalFixture.failPersistence()');
 await run(page,'journalFixture.startSubmit()');await run(page,'journalFixture.finish()');expect((await run(page,'journalFixture.outcome()') as any).ok).toBe(false);
 expect((await run(page,'journalFixture.counters()') as any).sends).toHaveLength(0);await run(page,'journalFixture.reopen()');
 const record=await run(page,'journalFixture.read()') as any;expect(record.state).toBe('reserved');expect(record.packet).toBeNull();
 await run(page,'journalFixture.submit()');expect((await run(page,'journalFixture.counters()') as any).wallet).toBe(1);
});
test('replaced review during wallet prompt cannot broadcast',async({page},info)=>{
 await open(page,`journal-review-${info.workerIndex}-${Date.now()}`);await run(page,'journalFixture.initialize({defer:true})');await run(page,'journalFixture.startSubmit()');
 await expect.poll(()=>run(page,'journalFixture.counters().wallet')).toBe(1);await run(page,'journalFixture.changeReview()');await run(page,'journalFixture.release()');await run(page,'journalFixture.finish()');
 expect((await run(page,'journalFixture.outcome()') as any).ok).toBe(false);expect((await run(page,'journalFixture.counters()') as any).sends).toHaveLength(0);expect((await run(page,'journalFixture.read()') as any).state).toBe('reserved');
});
test('logout preserves tracking; finality needs exact native execution receipt',async({page},info)=>{
 await open(page,`journal-finality-${info.workerIndex}-${Date.now()}`);await run(page,'journalFixture.initialize()');const first=await run(page,'journalFixture.submit()') as any;
 await run(page,'journalFixture.logout()');await run(page,"journalFixture.status({commitment:'confirmed',slot:'20',error:null})");expect((await run(page,'journalFixture.track()') as any).state).toBe('confirmed');
 await run(page,"journalFixture.status({commitment:'finalized',slot:'10',error:null})");expect((await run(page,'journalFixture.track()') as any).state).toBe('UNKNOWN');
 await run(page,"journalFixture.status({commitment:'finalized',slot:'10',error:null},true)");const final=await run(page,'journalFixture.track()') as any;expect(final.state).toBe('finalized');expect(final.packet).toBe(first.packet);
 expect((await run(page,'journalFixture.counters()') as any).wallet).toBe(1);
});
test('corrupted persisted digest prevents same-byte resend',async({page},info)=>{
 await open(page,`journal-corrupt-${info.workerIndex}-${Date.now()}`);await run(page,'journalFixture.initialize()');await run(page,'journalFixture.submit()');await run(page,"journalFixture.tamper('operation')");
 const result=await run(page,"journalFixture.resend().then(()=>false,()=>true)");expect(result).toBe(true);const counts=await run(page,'journalFixture.counters()') as any;expect(counts.wallet).toBe(1);expect(counts.sends).toHaveLength(1);
});
