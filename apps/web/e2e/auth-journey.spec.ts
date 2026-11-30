import {test, expect, type Page} from '@playwright/test';
import {spawn} from 'node:child_process';
import {createInterface} from 'node:readline';
import {createHash} from 'node:crypto';
import {existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {isAbsolute,resolve} from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {getAddressDecoder} from '@solana/kit';

// Credentials and proofs must never enter Playwright traces, screenshots or reports.
test.use({trace:'off', screenshot:'off', video:'off'});
const origin='http://127.0.0.1:4173';
const program='2Z8hfCkiDfxSsJ4Zw2Z19MBUNM7kPJcP4L35xfjbppWU';
const genesis=getAddressDecoder().decode(new Uint8Array(32).fill(31));
type Ready={url:string;origin:string;genesis:string;program:string;auth_enabled:boolean;evidence_class:string};
type Owned={child:ReturnType<typeof spawn>; ready:Ready; exited:Promise<void>; stderrHash:()=>string};

// Observe actual Chromium HTTP, including preflight. Project metadata immediately:
// never retain request bodies, proofs, bearer values or arbitrary URLs/header values.
async function observeAuthTransport(page:Page,endpoint:string) {
 const cdp=await page.context().newCDPSession(page);
 const records:Record<string,unknown>[]=[];
 const requests=new Map<string,Record<string,unknown>>();
 const pending=new Map<string,Record<string,unknown>>();
 const paths=new Set(['/v1/auth/challenge','/v1/auth/verify','/v1/auth/logout']);
 function metadata(headers:Record<string,string>) {
  const names=Object.keys(headers).map(name=>name.toLowerCase())
   .filter(name=>/^[a-z0-9-]{1,64}$/.test(name)).sort().slice(0,64);
  const values:Record<string,string|string[]>={};
  for(const name of names) {
   if(!['cache-control','pragma','content-type','origin','sec-fetch-mode','sec-fetch-dest',
    'sec-fetch-site','access-control-request-method','access-control-request-headers'].includes(name))continue;
   const key=Object.keys(headers).find(key=>key.toLowerCase()===name)!;
   const value=headers[key];
   if(name==='cache-control')values[name]=value.split(',').slice(0,8).map(part=>
    ['no-cache','no-store','max-age=0'].includes(part.trim())?part.trim():'other');
   else if(name==='pragma')values[name]=value==='no-cache'?'no-cache':'other';
   else if(name==='content-type')values[name]=['application/json','application/json; charset=utf-8'].includes(value)?value:'other';
   else if(name==='origin')values[name]=[origin,endpoint].includes(value)?value:'other';
   else if(name==='access-control-request-headers')values[name]=value.split(',').slice(0,8).map(part=>
    ['authorization','content-type','cache-control','pragma'].includes(part.trim().toLowerCase())?part.trim().toLowerCase():'other');
   else if(name==='access-control-request-method')values[name]=value==='POST'?'POST':'other';
   else {
    const allowed=name==='sec-fetch-mode'?['cors','same-origin','no-cors','navigate']:
     name==='sec-fetch-dest'?['empty','document','script']:['same-origin','same-site','cross-site','none'];
    values[name]=allowed.includes(value)?value:'other';
   }
  }
  return {names,values};
 }
 cdp.on('Network.requestWillBeSent',event=>{
  if(records.length>=64)return;
  let url:URL;try{url=new URL(event.request.url);}catch{return;}
  if(url.origin!==endpoint||!paths.has(url.pathname)||url.search||url.hash
   ||!['POST','OPTIONS'].includes(event.request.method))return;
  const record:Record<string,unknown>={path:url.pathname,method:event.request.method,
   request:metadata(event.request.headers),...(pending.get(event.requestId)??{})};
  pending.delete(event.requestId);requests.set(event.requestId,record);records.push(record);
 });
 cdp.on('Network.requestWillBeSentExtraInfo',event=>{
  const projected={actualRequest:metadata(event.headers)};
  const record=requests.get(event.requestId);
  if(record)Object.assign(record,projected);
  else if(pending.size<128)pending.set(event.requestId,{...pending.get(event.requestId),...projected});
 });
 cdp.on('Network.responseReceivedExtraInfo',event=>{
  if(!Number.isSafeInteger(event.statusCode)||event.statusCode<100||event.statusCode>599)return;
  const projected={httpStatus:event.statusCode,response:metadata(event.headers)};
  const record=requests.get(event.requestId);
  if(record)Object.assign(record,projected);
  else if(pending.size<128)pending.set(event.requestId,{...pending.get(event.requestId),...projected});
 });
 cdp.on('Network.responseReceived',event=>{
  const record=requests.get(event.requestId);if(!record)return;
  const status=event.response.status;
  if(Number.isSafeInteger(status)&&status>=100&&status<=599)record.httpStatus=status;
  record.response=metadata(event.response.headers);
 });
 cdp.on('Network.loadingFailed',event=>{
  const record=requests.get(event.requestId);if(!record)return;
  record.failure=event.corsErrorStatus?'cors':event.canceled?'canceled':'network';
  if(event.corsErrorStatus) {
   const value=event.corsErrorStatus.corsError;
   record.corsError=['MissingAllowOriginHeader','PreflightMissingAllowOriginHeader','PreflightInvalidStatus',
    'PreflightDisallowedHeader','InvalidAllowOriginValue','AllowOriginMismatch','DisallowedByMode'].includes(value)?value:'other';
  }
 });
 await cdp.send('Network.enable');
 return {records,async close(){await cdp.detach();pending.clear();requests.clear();}};
}

async function startFixture(binary:string,store:string):Promise<Owned> {
 const child=spawn(binary,['--auth-store',store,'--auth-genesis',genesis,'--web-origin',origin],
  {detached:true,stdio:['ignore','pipe','pipe']});
 const stderr=createHash('sha256');
 child.stderr!.on('data',bytes=>stderr.update(bytes));
 const exited=new Promise<void>(ok=>child.once('exit',()=>ok()));
 const lines=createInterface({input:child.stdout!});
 try {
  const ready=await new Promise<Ready>((ok,fail)=>{
   const timer=setTimeout(()=>fail(Error('Auth fixture readiness timeout')),10_000);
   const finish=(value?:Ready)=>{clearTimeout(timer);value?ok(value):fail(Error('Auth fixture readiness refused'));};
   child.once('error',()=>finish());child.once('exit',()=>finish());
   lines.once('line',line=>{try {
    const value=JSON.parse(line);
    const keys=['url','origin','genesis','program','auth_enabled','evidence_class'];
    if(!value||Object.keys(value).length!==keys.length||keys.some(key=>!(key in value))
     ||!/^http:\/\/127\.0\.0\.1:[1-9][0-9]{0,4}$/.test(value.url)
     ||Number(new URL(value.url).port)>65535||value.origin!==origin||value.genesis!==genesis
     ||value.program!==program||value.auth_enabled!==true||value.evidence_class!=='simulated')finish();
    else finish(value);
   }catch{finish();}});
  });
  return {child,ready,exited,stderrHash:()=>stderr.digest('hex')};
 } catch(error) {
  await stopFixture({child,ready:{} as Ready,exited,stderrHash:()=>''});
  throw error;
 } finally {lines.close();}
}

function groupExists(pid:number):boolean {
 try {process.kill(-pid,0);return true;}
 catch(error) {if((error as NodeJS.ErrnoException).code==='ESRCH')return false;throw Error('Owned fixture group inspection failed');}
}
async function stopFixture(owned:Owned):Promise<{exited:boolean;noChildren:boolean}> {
 const pid=owned.child.pid;
 if(pid===undefined)return {exited:true,noChildren:true};
 if(groupExists(pid))process.kill(-pid,'SIGTERM');
 let timer:ReturnType<typeof setTimeout>|undefined;
 const settled=await Promise.race([owned.exited.then(()=>true),new Promise<false>(ok=>{
  timer=setTimeout(()=>ok(false),5_000);
 })]);
 clearTimeout(timer);
 if(!settled&&groupExists(pid))process.kill(-pid,'SIGKILL');
 if(!settled) {
  let finalTimer:ReturnType<typeof setTimeout>|undefined;
  try {await Promise.race([owned.exited,new Promise<never>((_,fail)=>{
   finalTimer=setTimeout(()=>fail(Error('Owned fixture exit timeout')),5_000);
  })]);} finally {clearTimeout(finalTimer);}
 }
 const noChildren=!groupExists(pid);
 if(!noChildren)throw Error('Owned fixture group remains; scratch retained');
 return {exited:true,noChildren};
}

// Read only this test's bounded synthetic Store, after its writer has exited.
// Never return the BLOB, canonical message, bearer or signature to the reporter.
function storedSession(store:string,binding:string) {
 const db=new DatabaseSync(store,{readOnly:true});
 try {
  const row=db.prepare("SELECT typeof(value) AS kind,length(value) AS bytes FROM meta WHERE key='auth.v1'").get();
  if(!row||row.kind!=='blob'||typeof row.bytes!=='number'||row.bytes>1_048_576)throw Error('Synthetic auth state bounds refused');
  const blob=db.prepare("SELECT value FROM meta WHERE key='auth.v1'").get()!.value as Uint8Array;
  const state=JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(blob));
  if(state.version!==1||!Array.isArray(state.sessions)||state.sessions.length>256
   ||!Array.isArray(state.challenges)||state.challenges.length>256)throw Error('Synthetic auth state shape refused');
  const matches=state.sessions.filter((session:{binding:number[]})=>Array.isArray(session.binding)
   &&Buffer.from(session.binding).toString('hex')===binding);
  if(matches.length!==1)throw Error('Synthetic session binding missing or duplicated');
  const session=matches[0];
  return {revoked:session.revoked===true,version:session.version,resources:session.resources,
   digestOnly:Array.isArray(session.binding)&&session.binding.length===32
    &&!('token' in session)&&!('bearer' in session),sessionCount:state.sessions.length,
   usedChallengeCount:state.challenges.filter((challenge:{used:boolean})=>challenge.used===true).length};
 } finally {db.close();}
}

function storedAuthProjection(store:string) {
 const db=new DatabaseSync(store,{readOnly:true});
 try {
  const row=db.prepare("SELECT typeof(value) AS kind,length(value) AS bytes FROM meta WHERE key='auth.v1'").get();
  if(!row)return {state:'absent'};
  if(row.kind!=='blob'||typeof row.bytes!=='number'||row.bytes<1||row.bytes>1_048_576)
   return {state:'bounds-refused'};
  const blob=db.prepare("SELECT value FROM meta WHERE key='auth.v1'").get()!.value as Uint8Array;
  const state=JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(blob));
  if(state.version!==1||!Array.isArray(state.sessions)||state.sessions.length>256
   ||!Array.isArray(state.challenges)||state.challenges.length>256)return {state:'shape-refused'};
  const projection={state:'present',bytes:row.bytes,version:state.version,
   challengeCount:state.challenges.length,usedChallengeCount:state.challenges.filter((value:{used:boolean})=>value.used===true).length,
   sessionCount:state.sessions.length,revokedSessionCount:state.sessions.filter((value:{revoked:boolean})=>value.revoked===true).length,
   sessionBindingArrays:state.sessions.every((value:{binding:number[]})=>Array.isArray(value.binding)&&value.binding.length===32),
   sessionVersionNumbers:state.sessions.every((value:{version:number})=>typeof value.version==='number'),
   sessionResourceArrays:state.sessions.every((value:{resources:string[]})=>Array.isArray(value.resources))};
  return {...projection,projectionSha256:createHash('sha256').update(JSON.stringify(projection)).digest('hex')};
 } finally {db.close();}
}

function browserEntry(sdkUrl:string,kitUrl:string,ready:Ready):string {
 return `
import {createAuthController} from '/src/wallet/auth-controller.ts';
import {createWalletAuthClient,readMarkets,getBuyInstructionDataEncoder,getBuyInstructionDataDecoder} from ${JSON.stringify(sdkUrl)};
import {getAddressDecoder} from ${JSON.stringify(kitUrl)};
const policy=${JSON.stringify({origin,genesis,program})};
let endpoint=${JSON.stringify(ready.url)},selected=null,client,controller;
let mode='normal',promptRelease=null,verifyRelease=null,holdVerify=false;
let pending=null,initialProof=null,initialToken=null,lastToken=null;
let signedCount=0,challengeCount=0,verifyCount=0,logoutCount=0,actualSignature64=false,lastVerifyStatus=null;
let accessCount=0,accessRelease=null,accessPending=null;
let loginFailure=null,lastFetch=null;
const refused=async call=>{try{await call();return false;}catch{return true;}};
const now=()=>BigInt(Math.floor(Date.now()/1000));
async function wallet() {
 const keys=await crypto.subtle.generateKey({name:'Ed25519'},false,['sign','verify']);
 const publicBytes=new Uint8Array(await crypto.subtle.exportKey('raw',keys.publicKey));
 const address=getAddressDecoder().decode(publicBytes);
 return Object.freeze({address,async signMessage(message) {
  signedCount+=1;
  const actual=new Uint8Array(message);
  if(mode==='message')actual[0]^=1;
  const signature=new Uint8Array(await crypto.subtle.sign('Ed25519',keys.privateKey,actual));
  actualSignature64=signature.length===64&&await crypto.subtle.verify('Ed25519',keys.publicKey,signature,actual);
  const account=mode==='account'?getAddressDecoder().decode(new Uint8Array(32).fill(9)):address;
  if(mode==='defer')await new Promise(ok=>{promptRelease=ok;});
  // The actual returned bytes and account enter B1; no signature-only wrapper.
  return {account,signedMessage:actual,signature,signatureType:'ed25519'};
 }});
}
async function transport(url,options) {
 const route=new URL(url).pathname;
 if(route.endsWith('/challenge'))challengeCount+=1;
 if(route.endsWith('/verify')) {
  verifyCount+=1;
  if(initialProof===null)initialProof=JSON.parse(options.body);
 }
 if(route.endsWith('/logout'))logoutCount+=1;
 const phase=route.endsWith('/challenge')?'challenge':route.endsWith('/verify')?'verify':route.endsWith('/logout')?'logout':'other';
 lastFetch={phase,result:'pending',httpStatus:null};
 let response;
 try {response=await fetch(url,options);}
 catch(error){lastFetch={phase,result:'fetch-refused',httpStatus:null};throw error;}
 lastFetch={phase,result:'response',httpStatus:response.status};
 if(route.endsWith('/verify'))lastVerifyStatus=response.status;
 if(route.endsWith('/verify')&&response.status===200) {
  const grant=await response.clone().json();
  lastToken=grant.token;if(initialToken===null)initialToken=grant.token;
  if(holdVerify)await new Promise(ok=>{verifyRelease=ok;});
 }
 return response;
}
function attachClient() {
 client=createWalletAuthClient(endpoint,{...policy,now},{fetch:transport,timeoutMs:10_000});
 controller=createAuthController({client,getWallet:()=>selected,now});
}
function state() {
 const value=controller.state();
 return {status:value.status,session:value.session?{wallet:value.session.wallet,
  binding:value.session.sessionBinding,version:value.session.sessionVersion.toString(),
  expiry:value.session.expiresAt.toString(),resources:[...value.session.resources]}:null,
  tokenAbsent:!('token' in value)&&(!value.session||!('token' in value.session)),
  storageEmpty:localStorage.length===0&&sessionStorage.length===0,
  counts:{signed:signedCount,challenge:challengeCount,verify:verifyCount,logout:logoutCount,access:accessCount},actualSignature64};
}
selected=await wallet();attachClient();
globalThis.authTransport=Object.freeze({
 state,
 async login(){try{await controller.login();return state();}catch(error){
  const value=state();loginFailure={status:value.status,sessionPresent:value.session!==null,
   tokenAbsent:value.tokenAbsent,storageEmpty:value.storageEmpty,counts:value.counts,
   actualSignature64:value.actualSignature64,lastFetch};throw error;
 }},
 loginFailure(){return loginFailure;},
 async logout(){await controller.logout();return state();},
 async access(){return {refused:await refused(()=>controller.access(async()=>{accessCount+=1;return true;})),...state()};},
 async replay(){const denied=await refused(()=>client.verify(initialProof));
  return {refused:denied,httpStatus:lastVerifyStatus,...state()};},
 async outputMismatch(value){mode=value;const before=verifyCount;
  const denied=await refused(()=>controller.login());mode='normal';
  return {refused:denied,noVerify:verifyCount===before,...state()};},
 startPrompt(){mode='defer';pending=controller.login().then(()=>false,()=>true);},
 promptWaiting(){return promptRelease!==null;},
 async switchAccount(){selected=await wallet();return state();},
 async finishPrompt(){mode='normal';const release=promptRelease;promptRelease=null;release();
  return {refused:await pending,...state()};},
 startVerify(){holdVerify=true;pending=controller.login().then(()=>false,()=>true);},
 verifyWaiting(){return verifyRelease!==null;},
 async finishVerify(){holdVerify=false;const release=verifyRelease;verifyRelease=null;release();
  const denied=await pending;
  // Revoke the orphaned successful transport grant without exposing it to B1 or Node.
  if(lastToken!==null)await client.logout(lastToken);
  return {refused:denied,...state()};},
 startAccess(){accessPending=controller.access(async()=>{accessCount+=1;
  return await new Promise(ok=>{accessRelease=ok;});}).then(()=>false,()=>true);},
 async finishAccess(){const release=accessRelease;accessRelease=null;release(true);
  return {refused:await accessPending,...state()};},
 endpoint(url){endpoint=url;attachClient();return state();},
 async repeatedLogout(){const result=await client.logout(initialToken);return result.logged_out;},
 async publicRead(){const data=await readMarkets(endpoint);return {available:data.markets.length>0,
  contextExact:data.context_slot==='18446744073709551615',anonymous:controller.state().session===null};},
 async directData(){const bytes=getBuyInstructionDataEncoder().encode({outcome:0,gross:1n,
  minShares:1n,expectedEpoch:1,clientIntentId:new Uint8Array(16),referrer:null});
  const decoded=getBuyInstructionDataDecoder().decode(bytes);
  return {available:decoded.gross===1n&&decoded.minShares===1n,anonymous:controller.state().session===null};},
 async outage(){const unavailable=createWalletAuthClient('http://127.0.0.1:1',{...policy,now},{timeoutMs:1000});
  const other=createAuthController({client:unavailable,getWallet:()=>selected,now});
  const before=signedCount;
  return {refused:await refused(()=>other.login()),noPrompt:signedCount===before};}
});
document.body.textContent='Auth transport ready — simulated RAM wallet';
`;
}

async function invoke(page:Page,script:string) {return page.evaluate(script) as Promise<any>;}

test('actual Rust HTTP, SDK and Chromium Ed25519 auth preserve memory and generation fences',async({page,context})=>{
 test.setTimeout(90_000);
 const root=resolve('../..'),target=process.env.CARGO_TARGET_DIR;
 if(target!==undefined&&!isAbsolute(target))throw Error('Absolute native target required');
 const evidence=resolve(root,'.fp/auth-b4');
 mkdirSync(evidence,{recursive:true});
 const scratch=mkdtempSync(resolve(evidence,'owned-store-')),store=resolve(scratch,'auth.sqlite');
 const binary=resolve(target??resolve(root,'target'),'debug/examples/web_projection_fixture');
 const report:Record<string,unknown>={evidence_class:'simulated',genesisBinding:'synthetic bytes[31;32]',
  liveWallet:false,actualRpcGenesis:false,realMoney:false,actualExecution:true,
  binarySha256:createHash('sha256').update(readFileSync(binary)).digest('hex'),cleanup:[]};
 const children:Owned[]=[];
 let observer:Awaited<ReturnType<typeof observeAuthTransport>>|undefined;
 let stage='fixture-start';
 let failure=false;
 try {
  const first=await startFixture(binary,store);children.push(first);
  observer=await observeAuthTransport(page,first.ready.url);report.transport=observer.records;
  const foreign=await context.newPage();
  await foreign.goto(first.ready.url+'/health');
  await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',
   body:browserEntry('/@fs/'+resolve(root,'clients/ts/dist/src/index.js'),
    '/@fs/'+resolve(root,'node_modules/@solana/kit/dist/index.browser.mjs'),first.ready)}));
  await page.goto('/');
  await expect(page.getByText('Auth transport ready — simulated RAM wallet',{exact:true})).toBeVisible();

  stage='first-login';
  let login;
  try {login=await invoke(page,'authTransport.login()');}
  catch(error){report.loginFailure=await invoke(page,'authTransport.loginFailure()');throw error;}
  expect(login.status,'Real Rust/SDK/browser login').toBe('authenticated');
  expect(login.actualSignature64,'Actual returned WebCrypto Ed25519 signature').toBe(true);
  expect(login.tokenAbsent&&login.storageEmpty,'Only public session projection reaches Node').toBe(true);
  expect(login.session.resources).toEqual(['profile','privacy','x']);expect(login.session.version).toBe('1');
  const binding=login.session.binding;
  stage='nonce-replay';
  const replay=await invoke(page,'authTransport.replay()');
  expect(replay.refused&&replay.httpStatus===401,'Consumed real proof rejects on actual HTTP transport').toBe(true);
  report.login=login;report.replayHttpStatus=replay.httpStatus;

  stage='logout-access';
  await invoke(page,'authTransport.startAccess()');
  const logout=await invoke(page,'authTransport.logout()');
  expect(logout.status).toBe('anonymous');
  expect((await invoke(page,'authTransport.finishAccess()')).refused,'Late private completion after logout').toBe(true);
  const before=logout.counts.access,denied=await invoke(page,'authTransport.access()');
  expect(denied.refused&&denied.counts.access===before,'Old memory grant cannot call private access').toBe(true);
  report.logoutAccessRefused=true;

  const firstCleanup=await stopFixture(first);(report.cleanup as unknown[]).push(firstCleanup);
  stage='store-before-restart';
  report.beforeRestart=storedSession(store,binding);
  expect((report.beforeRestart as any).revoked&&(report.beforeRestart as any).version===2).toBe(true);
  expect((report.beforeRestart as any).digestOnly).toBe(true);
  stage='restart-replay';
  const second=await startFixture(binary,store);children.push(second);
  await invoke(page,`authTransport.endpoint(${JSON.stringify(second.ready.url)})`);
  const replayRestart=await invoke(page,'authTransport.replay()');
  expect(replayRestart.refused&&replayRestart.httpStatus===401,'Restart preserves consumed nonce').toBe(true);
  expect(await invoke(page,'authTransport.repeatedLogout()'),'Known revoked logout remains idempotent').toBe(true);
  report.restartReplayHttpStatus=replayRestart.httpStatus;report.idempotentRevokedLogout=true;

  // The existing /health document retains the first literal HTTP origin after restart.
  // A real browser preflight to the second server is denied; no Origin spoof or mock.
  stage='foreign-origin';
  const corsDenied=await foreign.evaluate(async endpoint=>{
   try {await fetch(endpoint+'/v1/auth/challenge',{method:'POST',headers:{'content-type':'application/json'},
    body:JSON.stringify({wallet:'11111111111111111111111111111111'}),credentials:'omit',redirect:'error',referrerPolicy:'no-referrer'});return false;}
   catch{return true;}
  },second.ready.url);
  expect(corsDenied,'Foreign literal browser origin cannot read auth').toBe(true);
  report.foreignOrigin={origin:first.ready.url,denied:true};await foreign.close();

  stage='wallet-output-mismatch';
  for(const value of ['message','account']) {
   const mismatch=await invoke(page,`authTransport.outputMismatch(${JSON.stringify(value)})`);
   expect(mismatch.refused&&mismatch.noVerify,`Actual wallet ${value} mismatch refuses before verify`).toBe(true);
  }
  report.walletOutputMismatchRefusedBeforeVerify=2;
  stage='late-wallet';
  const verifyBefore=(await invoke(page,'authTransport.state()')).counts.verify;
  await invoke(page,'authTransport.startPrompt()');
  await page.waitForFunction('authTransport.promptWaiting()');
  const switched=await invoke(page,'authTransport.switchAccount()');
  expect(switched.status).toBe('anonymous');
  const latePrompt=await invoke(page,'authTransport.finishPrompt()');
  expect(latePrompt.refused&&latePrompt.counts.verify===verifyBefore,'Account generation fences late actual wallet output').toBe(true);
  report.lateWalletAfterAccountSwitchRefused=true;

  stage='late-verify';
  await invoke(page,'authTransport.startVerify()');
  await page.waitForFunction('authTransport.verifyWaiting()');
  expect((await invoke(page,'authTransport.logout()')).status).toBe('anonymous');
  const lateVerify=await invoke(page,'authTransport.finishVerify()');
  expect(lateVerify.refused&&lateVerify.session===null,'Late actual verify response cannot restore logout grant').toBe(true);
  report.lateVerifyAfterLogoutRefused=true;

  stage='fresh-login-public-direct-outage';
  const fresh=await invoke(page,'authTransport.login()');
  expect(fresh.status).toBe('authenticated');
  expect(fresh.session.binding!==binding,'Fresh session uses a different noncredential binding').toBe(true);
  await invoke(page,'authTransport.logout()');
  const publicRead=await invoke(page,'authTransport.publicRead()');
  expect(publicRead.available&&publicRead.contextExact&&publicRead.anonymous).toBe(true);
  const direct=await invoke(page,'authTransport.directData()');
  expect(direct.available&&direct.anonymous,'Existing direct data codec requires no auth').toBe(true);
  const outage=await invoke(page,'authTransport.outage()');
  expect(outage.refused&&outage.noPrompt,'Auth outage refuses before wallet prompt').toBe(true);
  expect((await invoke(page,'authTransport.publicRead()')).available).toBe(true);
  report.publicRead=publicRead;report.directDataCodec=direct;report.authOutage=outage;
  const final=await invoke(page,'authTransport.state()');
  expect(final.tokenAbsent&&final.storageEmpty&&final.session===null).toBe(true);
  report.final=final;
  const secondCleanup=await stopFixture(second);(report.cleanup as unknown[]).push(secondCleanup);
  stage='store-after-restart';
  report.afterRestart=storedSession(store,binding);
  expect((report.afterRestart as any).revoked&&(report.afterRestart as any).version===2).toBe(true);
  report.actualHttpChildren=2;report.result='GREEN';
 } catch(error) {failure=true;report.result='RED';report.failureStage=stage;throw error;}
 finally {
  let clean=true;
  for(const child of children) {
   try {await stopFixture(child);}
   catch {clean=false;}
  }
  report.stderrHashes=children.map(child=>child.stderrHash());
  if(observer) {try{await observer.close();}catch{report.observerDetachFailed=true;}}
  report.noOwnedChildren=clean;
  if(clean&&existsSync(store)) {
   try{report.stoppedStoreProjection=storedAuthProjection(store);}
   catch{report.stoppedStoreProjection={state:'read-refused'};}
  }
  if(clean)rmSync(scratch,{recursive:true,force:false});
  report.scratchRemoved=clean&&!existsSync(scratch);
  writeFileSync(resolve(evidence,'result.json'),JSON.stringify(report,null,2)+'\n');
  if(!clean&&!failure)throw Error('Owned fixture cleanup failed; scratch retained');
 }
});
