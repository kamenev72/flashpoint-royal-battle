import {test,expect} from '@playwright/test';
import {spawn,type ChildProcessWithoutNullStreams} from 'node:child_process';
import {createInterface} from 'node:readline';
import {mkdtemp,readFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {resolve,isAbsolute,join} from 'node:path';

type Ready={url:string;origin:string;evidence_class:string;market_id:string;wallet:string};
type RefreshAck={command:'refresh';sequence:1;status:'ready'};
let child:ChildProcessWithoutNullStreams,ready:Ready,ownedDirectory:string|undefined;
let pending:{yes:(ack:RefreshAck)=>void;no:(error:Error)=>void;timer:ReturnType<typeof setTimeout>}|undefined;
let closed:Promise<void>,refreshUsed=false;
function refreshNative():Promise<RefreshAck>{
 if(pending||refreshUsed||child.exitCode!==null||child.signalCode!==null)return Promise.reject(Error('Native refresh unavailable'));
 refreshUsed=true;
 return new Promise((yes,no)=>{
  const timer=setTimeout(()=>{pending=undefined;child.kill('SIGTERM');no(Error('Native refresh ACK timeout'));},15000);
  pending={yes,no,timer};
  child.stdin.write(JSON.stringify({command:'refresh',sequence:1})+'\n',error=>{
   if(error&&pending){clearTimeout(pending.timer);const waiting=pending;pending=undefined;waiting.no(Error('Native refresh write failed'));}
  });
 });
}
test.beforeAll(async()=>{
 const target=process.env.CARGO_TARGET_DIR;if(target!==undefined&&!isAbsolute(target))throw Error('Absolute native target required');
 ownedDirectory=await mkdtemp(join(tmpdir(),'fp029-native-conformance-'));
 child=spawn(resolve(target??'../../target','debug/examples/web_projection_fixture'),['--outcomes','--auth-store',join(ownedDirectory,'index.sqlite')],{stdio:'pipe'});
 let diagnostic='';child.stderr.on('data',part=>{diagnostic+=part.toString();if(diagnostic.length>131072)child.kill('SIGTERM');});
 let failReady:(error:Error)=>void=()=>{};
 closed=new Promise<void>(yes=>child.once('close',()=>{
  if(pending){clearTimeout(pending.timer);const waiting=pending;pending=undefined;waiting.no(Error('Native fixture closed before refresh ACK'));}
  failReady(Error('Native fixture closed '+child.exitCode+' '+diagnostic));yes();
 }));
 const lines=createInterface({input:child.stdout});
 child.once('close',()=>lines.close());
 ready=await new Promise<Ready>((yes,no)=>{
  const timer=setTimeout(()=>{child.kill('SIGTERM');no(Error('Native outcome fixture readiness timeout'));},15000);
  failReady=error=>{clearTimeout(timer);no(error);};
  let initialized=false;
  child.once('error',error=>{failReady(error);});
  lines.on('line',line=>{try{
   if(line.length>1024)throw Error('Native fixture line bounds');
   const value=JSON.parse(line);
   if(!initialized){
    if(Object.keys(value).sort().join(',')!=='evidence_class,market_id,origin,url,wallet'||value.evidence_class!=='simulated'||value.origin!=='http://127.0.0.1:4173'||!/^http:\/\/127[.]0[.]0[.]1:[1-9][0-9]*$/.test(value.url))throw Error('Native fixture envelope refused');
    initialized=true;clearTimeout(timer);yes(value);
   }else{
    if(!pending||Object.keys(value).sort().join(',')!=='command,sequence,status'||value.command!=='refresh'||value.sequence!==1||value.status!=='ready')throw Error('Native refresh ACK refused');
    clearTimeout(pending.timer);const waiting=pending;pending=undefined;waiting.yes(value);
   }
  }catch{
   if(pending){clearTimeout(pending.timer);const waiting=pending;pending=undefined;waiting.no(Error('Native fixture control refused'));}
   failReady(Error('Native fixture envelope refused'));child.kill('SIGTERM');
  }});
 });
});
test.afterAll(async()=>{
 if(child){if(child.exitCode===null&&child.signalCode===null)child.kill('SIGTERM');await closed;}
 if(ownedDirectory)await rm(ownedDirectory,{recursive:true});
});
test('actual Rust serde passes generated SDK and browser for successful failed incomplete and eventless outcomes',async({page})=>{
 const errors:string[]=[];page.on('pageerror',error=>errors.push(error.message));
 await page.goto('/e2e/fixtures/fp029-market.html?nativeOutcomes=1&api='+encodeURIComponent(ready.url)+'&identity='+ready.market_id);
 await expect(page.getByText('Transaction failed',{exact:true})).toBeVisible();
 await expect(page.getByText('Evidence incomplete',{exact:true}).first()).toBeVisible();
 await expect(page.getByText('Opened position',{exact:true})).toBeVisible();
 await expect(page.getByText('Bought',{exact:true}).first()).toBeVisible();
 const state=await page.evaluate(()=>(window as any).fp029Outcomes);
 expect(state.status).toBe('ready');expect(state.schema).toBe(2);expect(state.model).toBe(2);
 expect(state.kinds).toEqual(expect.arrayContaining(['successful_effects','failed_attempt','incomplete_evidence']));
 expect(state.payloads).toEqual(expect.arrayContaining(['event','eventless_opening']));
 await expect(page.locator('td[data-label="Network fee"]').filter({hasText:/^0[.]000005 SOL/}).first()).toBeVisible();
 await expect(page.getByText('Confirmed',{exact:true}).first()).toBeVisible();
 expect(await page.getByRole('button',{name:/Buy|Retry|Share/i}).count()).toBe(0);
 expect(await page.evaluate(()=>[window.fp029Visual.quotes,window.fp029Visual.signatures])).toEqual([0,0]);expect(errors).toEqual([]);
});
test('actual Rust failed-only wallet is visible without a position or purchase Share',async({page})=>{
 await page.goto('/e2e/fixtures/fp029-market.html?nativeOutcomes=1&root=wallet&api='+encodeURIComponent(ready.url)+'&identity='+ready.wallet);
 await expect(page.getByRole('table',{name:'Public wallet activity · lifetime'})).toBeVisible();
 await expect(page.getByText('Transaction failed',{exact:true})).toBeVisible();
 await expect(page.getByText('Opened position',{exact:true})).toBeVisible();
 const state=await page.evaluate(()=>(window as any).fp029Outcomes);expect(state.status).toBe('ready');expect(state.kinds.filter((kind:string)=>kind==='failed_attempt')).toHaveLength(1);
 expect(await page.getByRole('button',{name:/Buy|Retry|Share/i}).count()).toBe(0);
});
test('actual Rust safe503 is a browser data error and cannot become empty success',async({page})=>{
 const source=JSON.parse(await readFile(resolve('../../crates/keeper/.local/fp029/b2/wire/integrity503.json'),'utf8'));
 expect(Object.keys(source).sort()).toEqual(['body','content_type','evidence_class','status']);expect(source.status).toBe(503);expect(source.evidence_class).toBe('simulated');expect(source.content_type).toBe('application/problem+json');
 const body=JSON.parse(source.body);expect(body).toEqual({type:'about:blank',title:'Service Unavailable',status:503,code:'integrity_incident'});
 await page.route(ready.url+'/v2/market-analytics/**',route=>route.fulfill({status:source.status,contentType:source.content_type,headers:{'Access-Control-Allow-Origin':'http://127.0.0.1:4173','Vary':'Origin'},body:source.body}));
 await page.goto('/e2e/fixtures/fp029-market.html?nativeOutcomes=1&api='+encodeURIComponent(ready.url)+'&identity='+ready.market_id);
 await expect(page.getByRole('alert')).toHaveText('Activity data could not be verified. Refresh to try again.');
 expect(await page.getByRole('table').count()).toBe(0);expect(await page.getByText(/No verified activity/).count()).toBe(0);
 expect(await page.evaluate(()=>(window as any).fp029Outcomes)).toEqual({status:'refused',code:'integrity_incident'});
});

// Same-binding synthetic model replacement; no append-only ingestion or post-resolution Buy claim.
test('native same SDK root survives view period refresh and retained Share with SDK expiry refusal',async({page})=>{
 const errors:string[]=[];page.on('pageerror',error=>errors.push(error.message));
 await page.exposeFunction('fp029RefreshNative',refreshNative);
 await page.goto('/e2e/fixtures/fp029-market.html?nativeConformance=1&api='+encodeURIComponent(ready.url)+'&identity='+ready.market_id);
 const proof=await page.evaluate(async()=>await (window as any).fp029Conformance);
 expect(proof).toBeDefined();
 const position=(page:any)=>{const rows=page.rows.filter((row:any)=>row.kind==='position');expect(rows).toHaveLength(1);return rows[0];};
 const first=proof.first,root=first.snapshot_id,expiry=first.expires_at;
 expect(first.schema_version).toBe(2);expect(first.model_version).toBe(2);expect(first.view).toBe('positions');expect(first.period).toBe('all-time');
 expect(first.binding.wallet).toBe(proof.buyer);expect(proof.buyer).not.toBe(ready.wallet);
 expect(position(first).gross_micro).toBe('2000000000');expect(position(first).status).toBe('resolved');expect(first.coverage.complete).toBe(true);
 for(const page of [proof.summary,proof.activity,proof.match]){
  expect(page.snapshot_id).toBe(root);expect(page.expires_at).toBe(expiry);
  expect(page.binding).toEqual(first.binding);expect(page.as_of).toBe(first.as_of);expect(page.as_of_unix).toBe(first.as_of_unix);
  expect(page.coverage).toEqual(first.coverage);expect(page.commitment).toBe(first.commitment);
 }
 expect(proof.summary.view).toBe('summary');expect(proof.summary.period).toBe('7d');
 expect(proof.summary.rows).toEqual([expect.objectContaining({kind:'summary',availability:'available',gross_micro:'2000000000',resolved_count:'1'})]);
 expect(proof.activity.view).toBe('activity');expect(proof.activity.period).toBe('all-time');
 expect(proof.match.view).toBe('positions');expect(proof.match.period).toBe('match:7:18446744073709551615');expect(position(proof.match).gross_micro).toBe('2000000000');
 const metadata=proof.share.metadata;
 expect(metadata.financial_snapshot_id).toBe(root);expect(metadata.expires_at).toBe(expiry);expect(metadata.profile_version).toBeNull();
 expect(metadata.market_id).toBe(ready.market_id);expect(metadata.wallet).toBe(proof.buyer);expect(metadata.period).toBe('all-time');
 expect(metadata.stats.availability).toBe('available');expect(metadata.stats.gross).toBe('2000000000');
 expect(metadata.position).toMatchObject({availability:'available',status:'resolved',gross:'2000000000'});expect(metadata.open_positions).toEqual([]);
 expect(metadata.position_context).toMatchObject({market_id:ready.market_id,wallet:proof.buyer,status:'resolved'});
 expect(proof.ack).toEqual({command:'refresh',sequence:1,status:'ready'});
 expect(proof.fresh.snapshot_id).not.toBe(root);expect(proof.fresh.binding).toEqual(first.binding);expect(position(proof.fresh).gross_micro).toBe('4000000000');
 expect(proof.retained).toEqual(first);expect(proof.retained.expires_at).toBe(expiry);expect(position(proof.retained).gross_micro).toBe('2000000000');
 expect(proof.retainedShare.metadata).toEqual(metadata);expect(JSON.stringify(proof.retainedShare.metadata)).toBe(JSON.stringify(metadata));expect(proof.retainedShare.html).toBe(proof.share.html);
 expect(proof.expired).toEqual({boundary:'SDK',analyticsRefused:true,shareRefused:true,calls:0});
 expect(await page.evaluate(()=>[window.fp029Visual.quotes,window.fp029Visual.signatures])).toEqual([0,0]);expect(errors).toEqual([]);
});
