import {webcrypto} from 'node:crypto';
import {beforeEach,afterEach,describe,it,expect,vi} from 'vitest';
import {getCompiledTransactionMessageDecoder} from '@solana/kit';
import {admitDevnetProfile,decodeBase64,snapshotDemoLifecycleBinding,snapshotDemoLifecyclePreparation,type DemoLifecyclePreparationHandle,type SignedPacket} from '@flashpoint/client';
import {fixture} from '../e2e/fixtures/demo-lifecycle';
import {createDemoLifecycleController} from '../src/demo/lifecycle-controller';

// Simulated public backend/RAM wallet. No key files, providers or actual bank admission.
const TOKEN='AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8';
const encoded=(value:unknown)=>JSON.stringify(value,(_key,item)=>typeof item==='bigint'?String(item):item);
function deferred(){let resolve!:()=>void;const promise=new Promise<void>(yes=>resolve=yes);return {promise,resolve};}
// Waits are bounded by real time, not by a count of 1 ms polls: in a parallel full run the awaited
// work (response bodies, WebCrypto) can outlast 200 polls. Captured before any test fakes timers
// (vitest fakes `performance` too).
const realNow=performance.now.bind(performance),REAL_WAIT_MS=5_000;
async function until(check:()=>boolean){for(const stop=realNow()+REAL_WAIT_MS;!check()&&realNow()<stop;)await new Promise(r=>setTimeout(r,1));expect(check()).toBe(true);}
async function devnetControllerFixture(){
 const f=await fixture('pause'),profile=admitDevnetProfile({...f.publicBindings().pins as any,rpcUrl:'https://api.devnet.solana.com',upgradeAuthority:'So11111111111111111111111111111111111111112'});
 const preparation={...f.preparation,mode:'devnet' as const,endpoint:profile.rpcUrl};
 const originalFetch=f.options.apiOptions.fetch,originalDebits=f.options.getMandatoryDebits,handles:unknown[][]=[];
 const options:Parameters<typeof createDemoLifecycleController>[0]={...f.options,profile,getProfile:()=>profile,
  getMandatoryDebits:async(request,...extra:unknown[])=>{handles.push(extra);return originalDebits(request);},
  apiOptions:{...f.options.apiOptions,fetch:async(url,options)=>{
   const result=await originalFetch(url,options);
   if(String(url).endsWith('/prepare'))return Response.json(preparation);
   if(String(url).includes('/intents/'))return Response.json({...await result.json(),preparation});
   return result;
  }}};
 const controller=createDemoLifecycleController(options);
 return {...f,options,get signs(){return f.signs;},controller,profile,handles,preparation,select:()=>controller.readRun(f.selection),prepare:()=>controller.prepare({intentId:f.original.intent_id,computeUnitPriceMicroLamports:'0'})};
}
beforeEach(()=>vi.stubGlobal('crypto',webcrypto));
afterEach(()=>{vi.restoreAllMocks();vi.unstubAllGlobals();});


describe('checked browser lifecycle controller — simulated native corpus/RAM wallet',()=>{
 it('lifecycle_devnet_debit_handle_causal_passes_same_original_to_review_and_submit',async()=>{
  const f=await devnetControllerFixture();await f.select();const review=await f.prepare();
  expect(f.handles).toHaveLength(1);expect(f.handles[0]).toHaveLength(1);
  const handle=f.handles[0][0] as DemoLifecyclePreparationHandle;
  expect(snapshotDemoLifecycleBinding(handle)).toMatchObject({mode:'devnet',endpoint:f.profile.rpcUrl,preparationId:f.preparation.preparation_id});
  expect(snapshotDemoLifecyclePreparation(handle).expected_message_sha256).toBe(f.preparation.expected_message_sha256);
  const record=await f.controller.submit(review);expect(record.state).toBe('UNKNOWN');expect(f.signs).toBe(1);
  expect(f.handles).toHaveLength(2);expect(f.handles[1]).toEqual([handle]);
  expect(f.debRequests[0].messageSha256).toBe(f.preparation.expected_message_sha256);
  expect(f.debRequests[1].messageBase64).toBe(f.debRequests[0].messageBase64);
  expect(f.reads.some(read=>read.startsWith('readiness:'))).toBe(false);
 });
 it('devnet lifecycle preserves its existing ports without local readiness',async()=>{
  const f=await devnetControllerFixture(),{getLifecycleReadiness:_readiness,...chain}=f.options.chain;
  const controller=createDemoLifecycleController({...f.options,chain});await controller.readRun(f.selection);
  const review=await controller.prepare({intentId:f.original.intent_id,computeUnitPriceMicroLamports:'0'});
  const record=await controller.submit(review);
  expect(record.state).toBe('UNKNOWN');expect(f.signs).toBe(1);
  expect(f.reads.some(read=>read.startsWith('readiness:'))).toBe(false);
 });
 it('local lifecycle requires its captured readiness read before any review',async()=>{
  const f=await fixture('pause'),{getLifecycleReadiness:_readiness,...chain}=f.options.chain;
  expect(()=>createDemoLifecycleController({...f.options,chain})).toThrow('Lifecycle review unavailable');
  expect(f.signs).toBe(0);expect(f.rows.size).toBe(0);
 });
 it('lifecycle_local_debit_port_retains_one_argument_at_review_and_submit',async()=>{
  const f=await fixture('pause'),arity:number[]=[],debits=f.options.getMandatoryDebits;
  const controller=createDemoLifecycleController({...f.options,getMandatoryDebits:async(request,...extra:unknown[])=>{arity.push(1+extra.length);return debits(request);}});
  await controller.readRun(f.selection);await controller.submit(await controller.prepare({intentId:f.original.intent_id,computeUnitPriceMicroLamports:'0'}));
  expect(arity).toEqual([1,1]);expect(f.signs).toBe(1);
 });
 it('local pre-sign height accepts exactly 96 remaining block heights after fresh run and debits',async()=>{
  const f=await fixture('pause');await f.select();const review=await f.prepare();f.setHeight(104n);
  const record=await f.controller.submit(review);
  expect(record.state).toBe('UNKNOWN');expect(f.reads).toContain('readiness:102');
  expect(f.debRequests).toHaveLength(2);expect(f.events.indexOf('wallet')).toBeGreaterThan(f.events.indexOf('reserve'));
 });
 it.each([105n,200n,201n,-1n,'104',2n**64n])('local pre-sign height %s refuses before wallet, journal and POST',async height=>{
  const f=await fixture('pause');await f.select();const review=await f.prepare();f.setHeight(height);
  await expect(f.controller.submit(review)).rejects.toThrow('Lifecycle review unavailable');
  expect(f.reads).toContain('readiness:102');expect(f.debRequests).toHaveLength(2);
  expect(f.signs).toBe(0);expect(f.rows.size).toBe(0);expect(f.events).not.toContain('reserve');
  expect(f.calls.filter(call=>call.url.endsWith('/submit'))).toHaveLength(0);
 });
 it.each(['before','during'] as const)('local pre-sign height refuses %s genesis drift before wallet, journal and POST',async when=>{
  const f=await fixture('pause');await f.select();const review=await f.prepare();
  if(when==='before')f.setGenesis(f.profile.programAddress);
  else f.onReadiness(()=>f.setGenesis(f.profile.programAddress));
  await expect(f.controller.submit(review)).rejects.toThrow('Lifecycle review unavailable');
  expect(f.signs).toBe(0);expect(f.rows.size).toBe(0);
  expect(f.calls.filter(call=>call.url.endsWith('/submit'))).toHaveLength(0);
 });
 it('local pre-sign waits for finalized account floor while reserve stays sufficient',async()=>{
  const f=await fixture('pause');await f.select();const review=await f.prepare();let reads=0;
  f.setFinalizedSlot(101n);f.onReadiness(()=>{if(++reads===2)f.setFinalizedSlot(102n);});
  const record=await f.controller.submit(review);
  expect(record.state).toBe('UNKNOWN');expect(reads).toBe(2);
  expect(f.events.indexOf('reserve')).toBeGreaterThan(-1);expect(f.signs).toBe(1);
 });
 it('local pre-sign refuses if height reserve falls while awaiting finalized account floor',async()=>{
  const f=await fixture('pause');await f.select();const review=await f.prepare();let reads=0;
  f.setFinalizedSlot(101n);f.onReadiness(()=>{if(++reads===2)f.setHeight(105n);});
  await expect(f.controller.submit(review)).rejects.toThrow('Lifecycle review unavailable');
  expect(reads).toBe(2);expect(f.signs).toBe(0);expect(f.rows.size).toBe(0);
  expect(f.calls.filter(call=>call.url.endsWith('/submit'))).toHaveLength(0);
 });
 it('local pre-sign refuses malformed finalized account slot',async()=>{
  const f=await fixture('pause');await f.select();const review=await f.prepare();f.setFinalizedSlot('102');
  await expect(f.controller.submit(review)).rejects.toThrow('Lifecycle review unavailable');
  expect(f.signs).toBe(0);expect(f.rows.size).toBe(0);
 });
 it('withdrawn review during local readiness read cannot sign or reserve',async()=>{
  const f=await fixture('pause');await f.select();const review=await f.prepare(),wait=deferred();let entered=false;
  f.onReadiness(async()=>{entered=true;await wait.promise;});
  const pending=f.controller.submit(review);await until(()=>entered);f.controller.invalidate();wait.resolve();
  await expect(pending).rejects.toThrow('Lifecycle review unavailable');
  expect(f.signs).toBe(0);expect(f.rows.size).toBe(0);
  expect(f.calls.filter(call=>call.url.endsWith('/submit'))).toHaveLength(0);
 });
 it('a late readiness reply after the 20-second deadline cannot sign or reserve',async()=>{
  const f=await fixture('pause');await f.select();const review=await f.prepare(),wait=deferred();let entered=false;
  f.onReadiness(async()=>{entered=true;await wait.promise;});
  vi.useFakeTimers();
  try{
   const pending=f.controller.submit(review);pending.catch(()=>{});
   // Each 1 ms fake step also yields one real event-loop turn. Wait for the readiness read by real
   // time, and stop at 15 s of fake time, well before the 20-second deadline under test.
   for(let fake=0,stop=realNow()+REAL_WAIT_MS;!entered&&fake<15_000&&realNow()<stop;fake++)await vi.advanceTimersByTimeAsync(1);
   expect(entered).toBe(true);
   await vi.advanceTimersByTimeAsync(20_001);await expect(pending).rejects.toThrow('Lifecycle review unavailable');
   wait.resolve();await Promise.resolve();
   expect(f.signs).toBe(0);expect(f.rows.size).toBe(0);
   expect(f.calls.filter(call=>call.url.endsWith('/submit'))).toHaveLength(0);
  }finally{vi.useRealTimers();}
 });
 it('local pre-sign refuses when finalized account floor does not catch up before bounded deadline',async()=>{
  const f=await fixture('pause');await f.select();const review=await f.prepare();f.setFinalizedSlot(101n);
  let now=Date.now();vi.spyOn(Date,'now').mockImplementation(()=>{now+=20_001;return now;});
  await expect(f.controller.submit(review)).rejects.toThrow('Lifecycle review unavailable');
  expect(f.signs).toBe(0);expect(f.rows.size).toBe(0);
  expect(f.calls.filter(call=>call.url.endsWith('/submit'))).toHaveLength(0);
 });
 it('a signed local packet is still the only packet after its blockhash expires',async()=>{
  const f=await fixture('pause');await f.select();const record=await f.controller.submit(await f.prepare());
  f.setHeight(201n);const retried=await f.make().resend(record.id);
  expect(retried.packet).toBe(record.packet);expect(f.signs).toBe(1);
  expect(f.calls.filter(call=>call.url.endsWith('/prepare'))).toHaveLength(1);
 });
 it('reviews original typed intent, selected CU policy, full rent footprint and public pins without authority secrets',async()=>{
  const f=await fixture();await f.select();const review=await f.prepare();
  expect(review.intent).toEqual(f.original);expect(review.preparationId).toBe(f.preparation.preparation_id);expect(review.runId).toBe('1');expect(review.lastValidBlockHeight).toBe('200');expect(review.blockhashContextSlot).toBe('102');
  expect(review.solFee).toBe(5000n);expect(review.rent).toBe(60000n);expect(review.solTotal).toBe(65000n);expect(review.canSign).toBe(true);
  expect(f.debRequests[0].rentAccounts.map(a=>a.kind)).toEqual(['market','activeSlot','marketVault']);expect(f.debRequests[0].rentAccounts.map(a=>a.space)).toEqual([792,106,165]);
  expect(f.debRequests[0].minContextSlot).toBe(101n);expect(f.debRequests[0].messageSha256).toBe(f.preparation.expected_message_sha256);
  expect(Object.isFrozen(review)).toBe(true);expect(encoded(f.controller.read())).not.toContain(TOKEN);expect(encoded(review)).not.toContain('isCurrent');expect(f.signs).toBe(0);
 });
 it.each(['create_then_pause','resolve','void'])('separate SPL treasury is preserved while %s uses the reviewed RAM admin',async kind=>{
  const f=await fixture(kind);expect(f.profile.treasuryDestination).not.toBe(f.payer);await f.select();
  const review=await f.prepare();const record=await f.controller.submit(review),packet=JSON.parse(record.packet!) as SignedPacket;
  const message=getCompiledTransactionMessageDecoder().decode(decodeBase64(packet.messageBase64));
  expect(message.staticAccounts[0]).toBe(f.payer);expect(message.header.numSignerAccounts).toBe(1);
  expect(message.staticAccounts).not.toContain(f.profile.treasuryDestination);expect(record.state).toBe('UNKNOWN');
  const original=record.packet;await f.make().resend(record.id);expect(f.rows.get(record.id)!.packet).toBe(original);expect(f.signs).toBe(1);
 });
 it('non-creation action has no rent footprint',async()=>{const f=await fixture('pause');await f.select();const review=await f.prepare();expect(f.debRequests[0].rentAccounts).toEqual([]);expect(review.rent).toBe(0n);expect(review.solTotal).toBe(5000n);});
 it('captures read-only chain methods and refuses a direct-send chain field',async()=>{const f=await fixture();expect(()=>createDemoLifecycleController({...f.options,chain:{...f.options.chain,sendTransaction:async()=>''} as any})).toThrow();expect(()=>createDemoLifecycleController({...f.options,chain:{...f.options.chain,get getGenesisHash(){throw Error('must not read');}}} as any)).toThrow();});
 it.each(['null-fee','null-rent','null-balance','insufficient','wrong-message','old-context','occupied-rent'] as const)('unknown or unsafe %s debits cannot prompt',async fault=>{
  const f=await fixture();f.onDebits(response=>{if(fault==='null-fee')response.fee.value=null;if(fault==='null-rent')response.accounts.rentAccounts[0].rentMinimum=null;if(fault==='null-balance')response.accounts.payerLamports=null;if(fault==='insufficient')response.accounts.payerLamports=1n;if(fault==='wrong-message')response.messageSha256='a'.repeat(64);if(fault==='old-context')response.fee.contextSlot=100n;if(fault==='occupied-rent')response.accounts.rentAccounts[0].dataLength=800;});
  await f.select();await expect(f.prepare()).rejects.toThrow();expect(f.signs).toBe(0);expect(f.calls.filter(c=>c.url.endsWith('/submit'))).toHaveLength(0);
 });
 it.each(['logout','expiry','wallet','profile','source'] as const)('fences %s while prepare backend is awaited',async fault=>{
  const f=await fixture(),wait=deferred();await f.select();f.onFetch(async url=>{if(url.endsWith('/prepare'))await wait.promise;});const pending=f.prepare(),rejected=expect(pending).rejects.toThrow();await until(()=>f.calls.some(c=>c.url.endsWith('/prepare')));
  if(fault==='logout')await f.logout();if(fault==='expiry')f.setTime(1700003600n);if(fault==='wallet')f.replaceWallet();if(fault==='profile')f.setProfile(null);if(fault==='source')f.controller.invalidate();wait.resolve();await rejected;expect(f.controller.read().review).toBe(null);expect(f.signs).toBe(0);
 });
 it.each(['logout','wallet','source'] as const)('fences %s while exact debit query is awaited',async fault=>{
  const f=await fixture(),wait=deferred();await f.select();f.waitDebits(wait.promise);const pending=f.prepare(),rejected=expect(pending).rejects.toThrow();await until(()=>f.debRequests.length===1);if(fault==='logout')await f.logout();if(fault==='wallet')f.replaceWallet();if(fault==='source')f.controller.invalidate();wait.resolve();await rejected;expect(f.signs).toBe(0);
 });
 it('rechecks source and economics before any wallet prompt',async()=>{
  for(const fault of ['cursor','economics']){const f=await fixture();await f.select();const review=await f.prepare();if(fault==='cursor')f.setRun({...f.run,cursor:'5',context_slot:'102',projection_digest:'a'.repeat(64)});else f.onDebits(response=>{response.fee.value=5001n;});await expect(f.controller.submit(review)).rejects.toThrow();expect(f.signs).toBe(0);expect(f.rows.size).toBe(0);}
 });
 it('waits for durable signed commit and readback before checked backend POST; HTTP 2xx still means UNKNOWN',async()=>{
  const f=await fixture('pause'),wait=deferred();await f.select();const review=await f.prepare();f.waitCommit(wait.promise);const pending=f.controller.submit(review);await until(()=>f.events.includes('commit-start'));expect(f.events).not.toContain('backend-submit');wait.resolve();const record=await pending;
  expect(record.state).toBe('UNKNOWN');expect(record.progress).toBe('signed');expect(f.signs).toBe(1);expect(f.calls.filter(c=>c.url.endsWith('/submit'))).toHaveLength(1);expect(f.events.indexOf('backend-submit')).toBeGreaterThan(f.events.indexOf('durable'));expect(f.events.slice(f.events.indexOf('durable')+1,f.events.indexOf('backend-submit'))).toContain('readback');
  expect(f.controller.read().review).toBe(null);
  expect(encoded(f.controller.read())).not.toContain(TOKEN);expect(encoded([...f.rows.values()])).not.toContain(TOKEN);expect(f.calls.at(-1)!.authorization).toBe('Bearer '+TOKEN);
 });
 it.each(['logout','wallet','review'] as const)('fences %s across reservation and wallet prompt',async fault=>{
  for(const boundary of ['reserve','wallet']){const f=await fixture('pause'),wait=deferred();await f.select();const review=await f.prepare();if(boundary==='reserve')f.waitReserve(wait.promise);else f.waitSign(wait.promise);const pending=f.controller.submit(review),rejected=expect(pending).rejects.toThrow();await until(()=>boundary==='reserve'?f.rows.size===1:f.signs===1);if(fault==='logout')await f.logout();if(fault==='wallet')f.replaceWallet();if(fault==='review')f.controller.invalidate();wait.resolve();await rejected;expect(f.calls.filter(c=>c.url.endsWith('/submit'))).toHaveLength(0);expect([...f.rows.values()][0].packet).toBe(null);}
 });
 it('new review refuses an original Signed/UNKNOWN scope and reload resend uses old bytes without wallet or prepare',async()=>{
  const f=await fixture('pause');await f.select();const review=await f.prepare(),record=await f.controller.submit(review),originalPacket=record.packet;
  const prepares=f.calls.filter(c=>c.url.endsWith('/prepare')).length;await expect(f.prepare()).rejects.toThrow();expect(f.calls.filter(c=>c.url.endsWith('/prepare')).length).toBe(prepares);
  const reloaded=f.make();await reloaded.resend(record.id);expect(f.signs).toBe(1);expect(f.rows.get(record.id)!.packet).toBe(originalPacket);const submits=f.calls.filter(c=>c.url.endsWith('/submit'));expect(submits).toHaveLength(2);expect(submits[1].body).toEqual(submits[0].body);expect(f.calls.filter(c=>c.url.endsWith('/prepare')).length).toBe(prepares);
 });
 it('browser Signed commit before first native submit recovers matching Planned preparation with no new prompt',async()=>{
  const f=await fixture('pause'),wait=deferred();await f.select();const review=await f.prepare();f.waitCommit(wait.promise);const pending=f.controller.submit(review);await until(()=>f.events.includes('commit-start'));await f.logout();wait.resolve();const record=await pending;
  expect(record.state).toBe('UNKNOWN');expect(f.calls.filter(call=>call.url.endsWith('/submit'))).toHaveLength(0);const original=record.packet;await f.auth.login();const reloaded=f.make();await reloaded.resend(record.id);
  expect(f.signs).toBe(1);expect(f.rows.get(record.id)!.packet).toBe(original);expect(f.calls.filter(call=>call.url.endsWith('/submit'))).toHaveLength(1);expect(f.calls.filter(call=>call.url.endsWith('/prepare'))).toHaveLength(1);
 });
 it('replacement of the profile callback while debit port awaits invalidates its captured review',async()=>{
  const f=await fixture(),wait=deferred();await f.select();f.waitDebits(wait.promise);const pending=f.prepare(),rejected=expect(pending).rejects.toThrow();await until(()=>f.debRequests.length===1);(f.options as any).getProfile=()=>f.profile;wait.resolve();await rejected;expect(f.signs).toBe(0);
 });
 it('logout preserves genuine chain tracking and separately labelled native account observation, no send',async()=>{
  const f=await fixture('pause');await f.select();const review=await f.prepare(),record=await f.controller.submit(review),packet=JSON.parse(record.packet!) as SignedPacket;
  const message=getCompiledTransactionMessageDecoder().decode(decodeBase64(packet.messageBase64));
  f.setChain({commitment:'finalized',slot:'109',error:null},{slot:109,blockTime:null,transaction:[packet.wireBase64,'base64'],version:'legacy',meta:{err:null,fee:5000,preBalances:message.staticAccounts.map(()=>1),postBalances:message.staticAccounts.map(()=>1),logMessages:null,rewards:null}});f.setNativeStatus({accounts_satisfied:true,observation_context_slot:'110',persisted_source_eligible:false});await f.logout();const before=f.calls.filter(c=>c.url.endsWith('/submit')).length;
  const tracked=await f.make().track(record.id);expect(tracked.record.state).toBe('finalized');expect(tracked.native!.accounts_satisfied).toBe(true);expect(tracked.native!.observation_context_slot).toBe('110');expect(tracked.record.status?.slot).toBe('109');expect(f.calls.filter(c=>c.url.endsWith('/submit')).length).toBe(before);expect(f.calls.at(-1)!.authorization).toBe(null);expect(f.signs).toBe(1);
 });
 it('persisted account postcondition cannot fabricate chain finalized execution',async()=>{const f=await fixture('pause');await f.select();const record=await f.controller.submit(await f.prepare());f.setNativeStatus({transport:'FinalizedSuccess',accounts_satisfied:true,observation_context_slot:'150'});const tracked=await f.make().track(record.id);expect(tracked.record.state).toBe('UNKNOWN');expect(tracked.native!.accounts_satisfied).toBe(true);expect(tracked.record.status).toBe(null);});
 it.each(['preparation','source','cursor','message','blockhash','height','admission-slot','blockhash-slot','config','cu-price','cu-limit','signature','wire'] as const)('fresh tracking refuses schema-valid substituted %s custody without losing the durable original',async fault=>{
  const f=await fixture('pause');await f.select();const record=await f.controller.submit(await f.prepare()),packet=JSON.parse(record.packet!) as SignedPacket;
  const preparation=structuredClone(f.preparation);
  if(fault==='preparation')preparation.preparation_id='a'.repeat(64);if(fault==='source')preparation.source_digest='a'.repeat(64);if(fault==='cursor')preparation.expected_cursor='5';if(fault==='message')preparation.expected_message_sha256='a'.repeat(64);if(fault==='blockhash')preparation.blockhash='So11111111111111111111111111111111111111112';if(fault==='height')preparation.last_valid_block_height='201';if(fault==='admission-slot')preparation.admitted_context_slot='102';if(fault==='blockhash-slot')preparation.blockhash_context_slot='103';if(fault==='config')preparation.config_seq='2';if(fault==='cu-price')preparation.compute_unit_price_micro_lamports='1';if(fault==='cu-limit')preparation.compute_unit_limit++;
  f.setNativeStatus({preparation,signature:fault==='signature'?'1'.repeat(64):packet.signature,wire_sha256:fault==='wire'?'a'.repeat(64):packet.wireSha256});await f.logout();const before=f.calls.length;
  const tracked=await f.make().track(record.id);expect(tracked.native).toBe(null);expect(tracked.nativeUnavailable).toBe(true);expect(tracked.record.state).toBe('UNKNOWN');expect(tracked.record.packet).toBe(record.packet);expect(f.rows.get(record.id)!.packet).toBe(record.packet);expect(f.signs).toBe(1);expect(f.calls.slice(before).every(call=>call.method==='GET'&&call.authorization===null)).toBe(true);
 });
 it('anonymous fresh tracking binds matching Planned observation after browser Signed and before native Signed',async()=>{
  const f=await fixture('pause'),wait=deferred();await f.select();const review=await f.prepare();f.waitCommit(wait.promise);const pending=f.controller.submit(review);await until(()=>f.events.includes('commit-start'));await f.logout();wait.resolve();const record=await pending;
  const tracked=await f.make().track(record.id);expect(tracked.native!.transport).toBe('Planned');expect(tracked.native!.signature).toBe(null);expect(tracked.native!.wire_sha256).toBe(null);expect(tracked.nativeUnavailable).toBe(false);expect(tracked.record.packet).toBe(record.packet);expect(f.signs).toBe(1);expect(f.calls.filter(call=>call.url.endsWith('/submit'))).toHaveLength(0);
 });
 it('an unsigned journal reservation cannot attach unbound native custody',async()=>{
  const f=await fixture('pause'),wait=deferred();await f.select();const review=await f.prepare();f.waitReserve(wait.promise);const pending=f.controller.submit(review),rejected=expect(pending).rejects.toThrow();await until(()=>f.rows.size===1);f.controller.invalidate();wait.resolve();await rejected;
  const tracked=await f.make().track(review.id);expect(tracked.record.packet).toBe(null);expect(tracked.native).toBe(null);expect(tracked.nativeUnavailable).toBe(true);expect(f.signs).toBe(0);
 });
 it.each(['review','profile','wallet','wallet-callback','profile-callback','debits-callback'] as const)('withdrawn %s scope during relay token verification prevents physical POST after durable Signed',async fault=>{
  const f=await fixture('pause'),wait=deferred();await f.select();const review=await f.prepare();let entered=false;
  const digest=crypto.subtle.digest.bind(crypto.subtle);vi.spyOn(crypto.subtle,'digest').mockImplementation(async(algorithm,data)=>{
   const bytes=ArrayBuffer.isView(data)?new Uint8Array(data.buffer,data.byteOffset,data.byteLength):new Uint8Array(data);
   if(new TextDecoder().decode(bytes)===TOKEN&&f.rows.get(review.id)?.packet!=null){entered=true;await wait.promise;}return digest(algorithm,data);
  });
  const pending=f.controller.submit(review);await until(()=>entered);const original=f.rows.get(review.id)!.packet;expect(original).not.toBe(null);expect(f.auth.state().session).not.toBe(null);
  if(fault==='review')f.controller.invalidate();if(fault==='profile')f.setProfile(null);if(fault==='wallet')f.replaceWallet();if(fault==='wallet-callback')(f.options as any).getWallet=()=>null;if(fault==='profile-callback')(f.options as any).getProfile=()=>f.profile;if(fault==='debits-callback')(f.options as any).getMandatoryDebits=async()=>{throw Error('replacement callback');};
  expect(f.auth.state().session).not.toBe(null);wait.resolve();const record=await pending;expect(record.state).toBe('UNKNOWN');expect(record.packet).toBe(original);expect(f.rows.get(review.id)!.packet).toBe(original);expect(f.calls.filter(call=>call.url.endsWith('/submit'))).toHaveLength(0);expect(f.signs).toBe(1);expect(f.calls.filter(call=>call.url.endsWith('/prepare'))).toHaveLength(1);
 });
 it.each(['generation','profile','wallet','wallet-callback','profile-callback'] as const)('withdrawn %s scope during recovery GET prevents POST under unchanged fresh auth',async fault=>{
  const f=await fixture('pause');await f.select();const record=await f.controller.submit(await f.prepare()),reloaded=f.make(),wait=deferred();let entered=false;
  f.onFetch(async url=>{if(url.includes('/intents/')&&!url.endsWith('/submit')){entered=true;await wait.promise;}});const before=f.calls.length,pending=reloaded.resend(record.id);await until(()=>entered);
  if(fault==='generation')reloaded.invalidate();if(fault==='profile')f.setProfile(null);if(fault==='wallet')f.replaceWallet();if(fault==='wallet-callback')(f.options as any).getWallet=()=>null;if(fault==='profile-callback')(f.options as any).getProfile=()=>f.profile;
  expect(f.auth.state().session).not.toBe(null);wait.resolve();const recovered=await pending;expect(recovered.state).toBe('UNKNOWN');expect(recovered.packet).toBe(record.packet);expect(f.calls.slice(before).filter(call=>call.method==='POST')).toHaveLength(0);expect(f.signs).toBe(1);expect(f.calls.filter(call=>call.url.endsWith('/prepare'))).toHaveLength(1);
 });
 it.each((['initial-journal','broadcast-journal','genesis','relay-journal'] as const).flatMap(boundary=>(['generation','run','wallet','auth-replacement','profile','wallet-callback','profile-callback','debits-callback'] as const).map(fault=>({boundary,fault}))))('withdrawn $fault at $boundary before recovery scope capture cannot POST',async({boundary,fault})=>{
  const f=await fixture('pause');await f.select();const record=await f.controller.submit(await f.prepare()),wait=deferred();let entered=false,reads=0;
  const delayedRead=boundary==='initial-journal'?1:boundary==='broadcast-journal'?2:boundary==='relay-journal'?3:0;
  const journal={...f.journal,async get(id:string){reads++;if(reads===delayedRead){entered=true;await wait.promise;}return f.journal.get(id);}};
  const options={...f.options,journal,chain:{...f.options.chain,async getGenesisHash(){if(boundary==='genesis'){entered=true;await wait.promise;}return f.options.chain.getGenesisHash();}}};
  const reloaded=createDemoLifecycleController(options),before=f.calls.length,pending=reloaded.resend(record.id);await until(()=>entered);
  if(fault==='generation')reloaded.invalidate();if(fault==='run')await reloaded.readRun(f.selection);if(fault==='wallet')f.replaceWallet();
  if(fault==='auth-replacement'){const previous=f.auth.state().session;await f.auth.login();expect(f.auth.state().session).not.toBe(previous);}
  if(fault==='profile')f.setProfile(null);if(fault==='wallet-callback')options.getWallet=()=>null;if(fault==='profile-callback')options.getProfile=()=>f.profile;if(fault==='debits-callback')options.getMandatoryDebits=async()=>{throw Error('replacement callback');};
  expect(f.auth.state().session).not.toBe(null);wait.resolve();const recovered=await pending;
  expect(f.calls.slice(before).filter(call=>call.method==='POST')).toHaveLength(0);expect(recovered.state).toBe('UNKNOWN');expect(recovered.packet).toBe(record.packet);expect(f.rows.get(record.id)!.packet).toBe(record.packet);expect(f.signs).toBe(1);expect(f.calls.filter(call=>call.url.endsWith('/prepare'))).toHaveLength(1);
 });
 it.each(['absent','public-only'] as const)('fresh authenticated recovery with %s transaction wallet resends only the old signed bytes',async walletMode=>{
  const f=await fixture('pause');await f.select();const record=await f.controller.submit(await f.prepare());const reloaded=await fixture('pause',{journal:f.journal,publicBindings:f.publicBindings()});expect(reloaded.options.getWallet()).toBe(null);
  if(walletMode==='public-only'){const publicWallet={address:reloaded.payer};(reloaded.options as any).getWallet=()=>publicWallet;}
  const recovered=await reloaded.make().resend(record.id);expect(recovered.packet).toBe(record.packet);expect(recovered.state).toBe('UNKNOWN');expect(reloaded.signs).toBe(0);expect(reloaded.calls.filter(call=>call.url.endsWith('/prepare'))).toHaveLength(0);expect(reloaded.calls.filter(call=>call.url.endsWith('/submit'))).toHaveLength(1);expect(reloaded.calls.at(-1)!.body.wire_base64).toBe((JSON.parse(record.packet!) as SignedPacket).wireBase64);
 });
 it.each(['generation','profile'] as const)('withdrawn %s after HTTP begins preserves UNKNOWN and cannot invent native absence',async fault=>{
  const f=await fixture('pause'),wait=deferred();await f.select();const review=await f.prepare();let entered=false;f.onFetch(async url=>{if(url.endsWith('/submit')){entered=true;await wait.promise;}});const pending=f.controller.submit(review);await until(()=>entered);const original=f.rows.get(review.id)!.packet;
  if(fault==='generation')f.controller.invalidate();else f.setProfile(null);wait.resolve();const record=await pending;expect(record.state).toBe('UNKNOWN');expect(record.packet).toBe(original);expect(f.calls.filter(call=>call.url.endsWith('/submit'))).toHaveLength(1);expect(f.transportExecutions).toBe(1);expect(f.signs).toBe(1);
 });
 it.each(['start','advance'] as const)('withdrawn lifecycle %s scope across token digest prevents its control POST',async operation=>{
  const f=await fixture('pause'),wait=deferred();await f.select();let entered=false;const digest=crypto.subtle.digest.bind(crypto.subtle);vi.spyOn(crypto.subtle,'digest').mockImplementation(async(algorithm,data)=>{
   const bytes=ArrayBuffer.isView(data)?new Uint8Array(data.buffer,data.byteOffset,data.byteLength):new Uint8Array(data);if(new TextDecoder().decode(bytes)===TOKEN){entered=true;await wait.promise;}return digest(algorithm,data);
  });
  const pending=operation==='start'?f.controller.startRun({...f.selection,request_id:'start-withdrawn',expected_cursor:'0',consent_version:1}):f.controller.advanceRun({request_id:'advance-withdrawn',expected_cursor:'4',through_seq:'5',consent_version:1}),rejected=expect(pending).rejects.toThrow();await until(()=>entered);f.controller.invalidate();expect(f.auth.state().session).not.toBe(null);wait.resolve();await rejected;expect(f.calls.filter(call=>call.method==='POST')).toHaveLength(0);expect(f.signs).toBe(0);
 });
 it('explicit resend after logout cannot call backend POST or mint a signing handle',async()=>{const f=await fixture('pause');await f.select();const record=await f.controller.submit(await f.prepare());await f.logout();const before=f.calls.filter(c=>c.method==='POST').length;expect((await f.make().resend(record.id)).state).toBe('UNKNOWN');expect(f.calls.filter(c=>c.method==='POST')).toHaveLength(before);expect(f.signs).toBe(1);});
 it('public catalog/read and source advance preserve reconstruction labels and invalidate prior review',async()=>{const f=await fixture();const catalog=await f.controller.catalog();expect(catalog.items[0].evidence_class).toBe('tracking-only');await f.select();await f.prepare();const next=await f.controller.advanceRun({request_id:'advance-next',expected_cursor:'4',through_seq:'5',consent_version:1});expect(next.cursor).toBe('5');expect(f.controller.read().review).toBe(null);expect(next.intents[0].basis.seq).toBe('4');});
});
