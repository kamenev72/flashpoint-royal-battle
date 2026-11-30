/** Each family consumes a delivery from one fresh, actually executed browser/native run. */
import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash,randomUUID} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {dirname,join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {spawn} from 'node:child_process';
import {localhostFamilies,startNativeMoneyFixture} from '../tools/run-tests.mjs';

const root=resolve(dirname(fileURLToPath(import.meta.url)),'../../../..');
const sources=[
 'apps/web/e2e/fixtures/loopback-chain.ts','apps/web/e2e/fixtures/ram-wallet.ts','apps/web/e2e/local-money-cycle.spec.ts',
 'clients/ts/tests/localhost-money.test.ts','clients/ts/tools/run-tests.mjs','clients/ts/examples/direct.ts',
 'apps/web/src/app.tsx','apps/web/src/purchases/purchase-runtime.ts','apps/web/src/wallet/transaction-controller.ts',
 'apps/web/src/flows/purchase-flow.ts','apps/web/src/flows/review-admission.ts','apps/web/src/flows/claim-flow.ts',
 'apps/web/src/purchases/trade-panel.tsx','apps/web/src/purchases/trade-types.ts',
 'apps/web/src/wallet/indexeddb-journal.ts','apps/web/src/claims/claim-runtime.ts','apps/web/src/claims/claim-admission.ts',
 'crates/local-harness/src/bin/web_fixture.rs','crates/local-harness/tests/fp003_money_cycle.rs'
];
const sha=(bytes:Uint8Array|string)=>createHash('sha256').update(bytes).digest('hex');
let corpus:Promise<Map<string,Record<string,unknown>>>|undefined;
function currentRun(){return corpus??=(async()=>{
 assert.equal(typeof startNativeMoneyFixture,'function','harness import must link without running the SDK runner');
 const nonce=randomUUID(),manifest=Object.fromEntries(sources.map(path=>[path,sha(readFileSync(join(root,path)))]));
 const sourceDigest=sha(JSON.stringify(manifest)),binary=process.env.FP003_NATIVE_BINARY,elf=process.env.SBF_OUT_DIR;
 assert.ok(binary&&binary.startsWith('/'),'root must admit an explicit fresh native binary');
 assert.ok(elf&&elf.startsWith('/'),'root must admit an explicit public ELF directory');
 const binaryDigest=sha(readFileSync(binary)),elfDigest=sha(readFileSync(join(elf,'flashpoint_market.so')));
 const child=spawn(process.execPath,[join(root,'node_modules/@playwright/test/cli.js'),'test','e2e/local-money-cycle.spec.ts','--workers=1','--retries=0'],{
  cwd:join(root,'apps/web'),env:{...process.env,FP003_RUN_NONCE:nonce,FP003_SOURCE_DIGEST:sourceDigest,FP003_SOURCE_MANIFEST:JSON.stringify(manifest),FP003_BINARY_DIGEST:binaryDigest,FP003_ELF_DIGEST:elfDigest},detached:true,stdio:['ignore','pipe','pipe']
 });
 let stdout='',stderr='',timedOut=false;
 const bound=(part:string,stream:'stdout'|'stderr')=>{if(stream==='stdout')stdout+=part;else stderr+=part;if(Buffer.byteLength(stdout)+Buffer.byteLength(stderr)>1048576){timedOut=true;stop();}};
 function stop(){if(child.pid)try{process.kill(-child.pid,'SIGTERM');}catch{}setTimeout(()=>{if(child.pid)try{process.kill(-child.pid,'SIGKILL');}catch{}},2000).unref();}
 child.stdout.setEncoding('utf8');child.stderr.setEncoding('utf8');child.stdout.on('data',part=>bound(part,'stdout'));child.stderr.on('data',part=>bound(part,'stderr'));
 const timer=setTimeout(()=>{timedOut=true;stop();},900000);
 const exit=await new Promise<number|null>((yes,no)=>{child.once('error',no);child.once('close',yes);}).finally(()=>clearTimeout(timer));
 // Runtime errors are bounded. Raw signatures, signed bytes and bearer tokens are never emitted by the spec.
 assert.equal(timedOut,false,'current browser/native run exceeded its deadline or output bound');
 assert.equal(exit,0,`Current browser/native run failed:\n${stdout}\n${stderr}`);
 assert.doesNotMatch(stdout,/\b(?:skipped|\d+\s+skipped|TODO)\b/i);
 const deliveries=new Map<string,Record<string,unknown>>();
 for(const line of stdout.split('\n')){
  const marker=line.indexOf('FP003_ASSERTION ');if(marker<0)continue;
  const value:unknown=JSON.parse(line.slice(marker+'FP003_ASSERTION '.length));
  assert.ok(value&&typeof value==='object'&&!Array.isArray(value));const row=value as Record<string,unknown>;
  assert.deepEqual(Object.keys(row).sort(),['binaryDigest','cleanup','elfDigest','evidenceClass','family','n','nonce','receiptDigest','sourceDigest'].sort());
  assert.equal(row.nonce,nonce);assert.equal(row.sourceDigest,sourceDigest);assert.equal(row.binaryDigest,binaryDigest);assert.equal(row.elfDigest,elfDigest);
  assert.equal(row.evidenceClass,'simulated');assert.equal(row.cleanup,true);assert.equal(row.n,6);assert.match(String(row.receiptDigest),/^[a-f0-9]{64}$/);
  assert.ok(localhostFamilies.includes(String(row.family)));assert.ok(!deliveries.has(String(row.family)),'duplicate assertion delivery');deliveries.set(String(row.family),row);
 }
 assert.deepEqual([...deliveries.keys()].sort(),[...localhostFamilies].sort());
 assert.equal(sha(readFileSync(binary)),binaryDigest,'binary changed during current run');
 assert.equal(sha(readFileSync(join(elf,'flashpoint_market.so'))),elfDigest,'ELF changed during current run');
 assert.deepEqual(Object.fromEntries(sources.map(path=>[path,sha(readFileSync(join(root,path)))])),manifest,'source changed during current run');
 return deliveries;
})();}
for(const family of localhostFamilies)test(family,{timeout:930000},async()=>{
 const deliveries=await currentRun();assert.ok(deliveries.has(family),'actual current-run family absent');
});
