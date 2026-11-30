import {describe,it,expect,vi} from 'vitest';
import {createIndexedDbJournal} from '../src/wallet/indexeddb-journal';

// Event-boundary fixture only: production code owns validation and transitions.
function fixture() {
 const rows = new Map<string,unknown>();
 const transactions: any[]=[];
 let strictUnsupported=false;
 let strictIgnored=false;
 const db:any={objectStoreNames:{contains:()=>true},close(){db.closed=true;},transaction(_store:string,mode:string,options:unknown){
  if(strictUnsupported) throw new Error('strict unsupported');
  const tx:any={mode,options,durability:mode==='readwrite'&&!strictIgnored?'strict':'default',error:null,pending:new Map(rows),completed:false,aborted:false,abort(){tx.aborted=true;tx.onabort?.();},complete(){if(tx.completed||tx.aborted)return;tx.completed=true;if(mode==='readwrite'){rows.clear();for(const [k,v] of tx.pending)rows.set(k,v);}tx.oncomplete?.();},objectStore(){return {
   getAll(){return request(()=>[...tx.pending.values()]);},get(id:string){return request(()=>tx.pending.get(id));},
   put(row:any){return request(()=>{tx.pending.set(row.id,structuredClone(row));return row.id;});}
  };}};
  function request(work:()=>unknown){const r:any={};queueMicrotask(()=>{try{r.result=work();r.onsuccess?.();}catch(e){r.error=e;r.onerror?.();}});return r;}
  transactions.push(tx);return tx;
 }};
 const factory:any={open(){const r:any={};queueMicrotask(()=>{r.result=db;r.onsuccess?.();});return r;}};
 return {rows,transactions,db,factory,setUnsupported(){strictUnsupported=true;},setIgnored(){strictIgnored=true;}};
}
const identity={id:'one',scope:'scope',payer:'11111111111111111111111111111111',genesisHash:'11111111111111111111111111111111',reviewFingerprint:'a'.repeat(64),messageSha256:'b'.repeat(64)};
async function requests(){for(let i=0;i<8;i++)await Promise.resolve();}
async function finish<T>(f:ReturnType<typeof fixture>,promise:Promise<T>){await requests();f.transactions.at(-1).complete();return promise;}
describe('production IndexedDB journal with injected event port',()=>{
 it('requires strict durability and waits past put success for transaction completion',async()=>{
  const f=fixture(),j=await createIndexedDbJournal({factory:f.factory});let settled=false;
  const p=j.reserve(identity).then(r=>{settled=true;return r;});await requests();expect(settled).toBe(false);
  expect(f.transactions[0].mode).toBe('readwrite');expect(f.transactions[0].options).toEqual({durability:'strict'});
  f.transactions[0].complete();expect((await p).record.state).toBe('reserved');expect(f.rows.size).toBe(1);
 });
 it('rejects late abort even after successful put',async()=>{
  const f=fixture(),j=await createIndexedDbJournal({factory:f.factory});const p=j.reserve(identity);const check=expect(p).rejects.toThrow();await requests();f.transactions[0].abort();await check;expect(f.rows.size).toBe(0);
 });
 it('uses atomic owner reserve and CAS and returns immutable snapshots',async()=>{
  const f=fixture(),j=await createIndexedDbJournal({factory:f.factory});const reserved=await finish(f,j.reserve(identity));expect(Object.isFrozen(reserved)).toBe(true);expect(reserved.created).toBe(true);
  const duplicate=await finish(f,j.reserve(identity));expect(duplicate.created).toBe(false);expect(duplicate.record).toEqual(reserved.record);
  const conflict=j.reserve({...identity,id:'two'});const rejected=expect(conflict).rejects.toThrow();await requests();await rejected;expect(f.transactions[2].pending.size).toBe(1);
  const signed=await finish(f,j.commitSigned('one',0,'{}','c'.repeat(64)));expect(signed.revision).toBe(1);
  await expect(j.commitSigned('one',0,'{}','c'.repeat(64))).rejects.toThrow();
  const read=await finish(f,j.get('one'));expect(read).toEqual(signed);expect(read).not.toBe(signed);expect(Object.isFrozen(read)).toBe(true);
  const list=await finish(f,j.list({scope:'scope'}));expect(Object.isFrozen(list)).toBe(true);expect(list).toEqual([signed]);
  const unknown=await finish(f,j.transition('one',1,'UNKNOWN'));expect(unknown.state).toBe('UNKNOWN');expect(unknown.packet).toBe('{}');
 });
 it('fails closed on corrupt rows including unrelated records',async()=>{
  const f=fixture(),j=await createIndexedDbJournal({factory:f.factory});f.rows.set('bad',{id:'bad'});
  await expect(j.reserve(identity)).rejects.toThrow();await expect(j.list({scope:'other'})).rejects.toThrow();await expect(j.get('bad')).rejects.toThrow();expect(f.rows.size).toBe(1);
 });
 it('refuses unsupported strict durability and closes on version change',async()=>{
  const f=fixture(),j=await createIndexedDbJournal({factory:f.factory});f.setUnsupported();await expect(j.reserve(identity)).rejects.toThrow('strict unsupported');f.db.onversionchange();expect(f.db.closed).toBe(true);j.close();
 });
 it('refuses a factory silently ignoring strict durability',async()=>{
  const f=fixture(),j=await createIndexedDbJournal({factory:f.factory});f.setIgnored();await expect(j.reserve(identity)).rejects.toThrow('strict durability unavailable');expect(f.rows.size).toBe(0);
 });
 it('rejects unavailable, blocked and failed opens',async()=>{
  await expect(createIndexedDbJournal()).rejects.toThrow();
  for(const event of ['onblocked','onerror']){const factory={open(){const r:any={error:new Error('open failed')};queueMicrotask(()=>r[event]());return r;}} as unknown as IDBFactory;await expect(createIndexedDbJournal({factory})).rejects.toThrow();}
 });
 it('rejects transaction error after put success',async()=>{
  const f=fixture(),j=await createIndexedDbJournal({factory:f.factory});const p=j.reserve(identity),check=expect(p).rejects.toThrow();await requests();f.transactions[0].error=new Error('quota');f.transactions[0].onerror();await check;expect(f.rows.size).toBe(0);
 });
});

import {webcrypto} from 'node:crypto';
import {address,getBase58Decoder,getCompiledTransactionMessageEncoder,getTransactionEncoder,getTransactionDecoder} from '@solana/kit';
import {admitDevnetProfile,admitLocalRehearsalProfile,createLifecycleRelayPort,hashBytes,DEVNET_RPC_URL,FLASHPOINT_MARKET_PROGRAM_ADDRESS,prepareOperation,reserveJournalAdmission,commitJournalSigned,transitionJournal,type DevnetProfile,type LifecycleProfile,type LifecyclePacketBinding,type JournalPort,type JournalRecord,type OperationIdentity,type OperationRpcPort} from '@flashpoint/client';
import projection from '../../../clients/ts/tests/fixtures/market-projection.json';
import {createTransactionController} from '../src/wallet/transaction-controller';
Object.defineProperty(globalThis,'crypto',{value:webcrypto,configurable:true});
function deferred<T>(){let resolve!:(v:T)=>void;let reject!:(e:unknown)=>void;const promise=new Promise<T>((a,b)=>{resolve=a;reject=b;});return {promise,resolve,reject};}
async function controllerFixture(profile?:DevnetProfile,mode?:'local-rehearsal'|'devnet'){
 const key=await crypto.subtle.generateKey({name:'Ed25519'},true,['sign','verify']);
 const payer=getBase58Decoder().decode(new Uint8Array(await crypto.subtle.exportKey('raw',key.publicKey)));
 const genesis=address('11111111111111111111111111111111'),program=mode?FLASHPOINT_MARKET_PROGRAM_ADDRESS:profile?address(profile.programAddress):genesis;
 const message=getCompiledTransactionMessageEncoder().encode({version:'legacy',header:{numSignerAccounts:1,numReadonlySignerAccounts:0,numReadonlyNonSignerAccounts:1},staticAccounts:[address(payer),program],lifetimeToken:genesis as any,instructions:[{programAddressIndex:1,accountIndices:[0],data:new Uint8Array([1])}]});
 let lifecycleProfile:LifecycleProfile|undefined,lifecycleBinding:LifecyclePacketBinding|undefined;
 if(mode){
  const pins={...profilePins(configuredProfile()),roles:{admin:payer,creatorAuthority:payer,resolverAuthority:payer,pauserAuthority:payer},treasuryDestination:payer,...(mode==='local-rehearsal'?{rpcUrl:'http://127.0.0.1:8899/',upgradeAuthority:null}:{})};
  lifecycleProfile=mode==='local-rehearsal'?admitLocalRehearsalProfile(pins):admitDevnetProfile(pins);
  const market=projection.markets[1];
  const originalIntent={schema_version:1,intent_id:'e'.repeat(64),market_id:market.market_id,question_key:market.question_key,terms_hash:market.terms_hash,original_terms:structuredClone(market.original_terms),expected:null,basis:{genesis,program,source_id:7,fixture_id:market.original_terms.fixture_id,seq:'4',projection_digest:'d'.repeat(64),context_slot:'42'},action:{kind:'create_then_pause',admission_deadline_slot:'44'},required_wallets:[payer],admission_config_seq:'1'};
  lifecycleBinding={schemaVersion:1,mode,endpoint:lifecycleProfile.rpcUrl,configuredProfile:pins,profileDigest:'c'.repeat(64),sourceDigest:'b'.repeat(64),expectedCursor:'4',runId:'1',intentId:originalIntent.intent_id,preparationId:'f'.repeat(64),originalIntent,admittedContextSlot:'42',configSeq:'1',blockhash:genesis,blockhashContextSlot:'43',lastValidBlockHeight:'200',computeUnitPriceMicroLamports:'0',expectedMessageSha256:await hashBytes(message)} as LifecyclePacketBinding;
 }
 const prepared=await prepareOperation({transaction:{messageBytes:message as any,signatures:{[payer]:null}},reviewedMessageBytes:message,requiredSigners:[payer],payer,genesisHash:genesis,programAddress:program,blockhash:genesis,reviewFingerprint:'a'.repeat(64),lastValidBlockHeight:mode?'200':'1',...(lifecycleProfile?{lifecycleProfile,lifecycleBinding}:profile?{devnetProfile:profile}:{})});
 let live:OperationIdentity|null={payer,genesisHash:genesis,reviewFingerprint:prepared.reviewFingerprint,...(lifecycleProfile?{lifecycleProfile,lifecycleBinding:structuredClone(lifecycleBinding)}:profile?{devnetProfile:profile}:{})};
 const rows=new Map<string,JournalRecord>(),events:string[]=[],sent:Uint8Array[]=[];
 let signs=0;let reserveWait:Promise<void>|undefined,commitWait:Promise<void>|undefined,signWait:Promise<void>|undefined;let commitFail=false;
 let reservationTransform:((record:JournalRecord)=>JournalRecord)|undefined;
 const journal:JournalPort={async reserve(i){const result=reserveJournalAdmission(i,[...rows.values()]);rows.set(i.id,result.record);if(reserveWait)await reserveWait;events.push('reserved');return reservationTransform?{...result,record:reservationTransform(result.record)}:result;},async get(id){events.push('read');return rows.get(id)??null;},async list(){return [...rows.values()];},async commitSigned(id,r,p,h){events.push('commit-start');if(commitWait)await commitWait;if(commitFail)throw Error('quota');const result=commitJournalSigned(rows.get(id)!,r,p,h);rows.set(id,result);events.push('durable');return result;},async transition(id,r,s,status){const result=transitionJournal(rows.get(id)!,r,s,status);rows.set(id,result);return result;}};
 let wallet:any={address:payer,async signTransaction(wire:Uint8Array){signs++;events.push('sign');if(signWait)await signWait;const tx=getTransactionDecoder().decode(wire);const sig=new Uint8Array(await crypto.subtle.sign('Ed25519',key.privateKey,new Uint8Array(tx.messageBytes)));return getTransactionEncoder().encode({...tx,signatures:{[payer]:sig}} as any);}};
 const adapter={async getGenesisHash(){return genesis;},async sendTransaction(wire:Uint8Array){events.push('send');sent.push(new Uint8Array(wire));if(mode)throw Error('response lost');const tx=getTransactionDecoder().decode(wire);return getBase58Decoder().decode(tx.signatures[address(payer)]!);},async getSignatureStatus(){return null;}};
 const rpc:OperationRpcPort=lifecycleProfile?createLifecycleRelayPort(lifecycleProfile,lifecycleBinding!,adapter):{...(profile?{configuredProfile:profile}:{}),...adapter};
 const make=(port:JournalPort=journal,selected:OperationRpcPort=rpc)=>createTransactionController({journal:port,rpc:selected,getIdentity:()=>live,getWallet:()=>wallet});
 return {prepared,journal,rows,events,sent,make,rpc,adapter,get signs(){return signs;},setLive(v:OperationIdentity|null){live=v;},changeProfile(p:DevnetProfile){(live as any).devnetProfile=p;},mutateLifecycle(change:(current:any)=>void){change(live);},transformReservation(change:(record:JournalRecord)=>JournalRecord){reservationTransform=change;},replaceWallet(){wallet={...wallet};},unsupportedWallet(){wallet={address:payer,signAndSendTransaction(){throw Error('must not prompt');}};},waitReserve(p:Promise<void>){reserveWait=p;},waitCommit(p:Promise<void>){commitWait=p;},waitSign(p:Promise<void>){signWait=p;},failCommit(){commitFail=true;}};
}
async function until(check:()=>boolean){for(let i=0;i<100&&!check();i++)await new Promise(r=>setTimeout(r,1));expect(check()).toBe(true);}
describe('durable transaction controller',()=>{
 it('reserved tracking uses neither wallet nor RPC after logout',async()=>{const f=await controllerFixture();await f.journal.reserve({id:'one',scope:'scope',payer:f.prepared.payer,genesisHash:f.prepared.genesisHash,reviewFingerprint:f.prepared.reviewFingerprint,messageSha256:f.prepared.messageSha256});f.setLive(null);const rpc={async getGenesisHash():Promise<string>{throw Error('unexpected RPC');},async sendTransaction():Promise<string>{throw Error('unexpected send');},async getSignatureStatus():Promise<null>{throw Error('unexpected status');}};const c=createTransactionController({journal:f.journal,rpc,getIdentity:()=>null,getWallet:()=>{throw Error('unexpected wallet');}});expect((await c.track('one')).state).toBe('reserved');expect(f.signs).toBe(0);});

 it('waits for reservation, then durable completion and readback before send',async()=>{const f=await controllerFixture(),reserve=deferred<void>(),commit=deferred<void>();f.waitReserve(reserve.promise);f.waitCommit(commit.promise);const p=f.make().submit({id:'one',scope:'scope',prepared:f.prepared});await until(()=>f.rows.size===1);expect(f.signs).toBe(0);reserve.resolve();await until(()=>f.events.includes('commit-start'));expect(f.sent).toHaveLength(0);commit.resolve();expect((await p).state).toBe('RPCaccepted');expect(f.events.indexOf('send')).toBeGreaterThan(f.events.indexOf('durable'));expect(f.events.slice(f.events.indexOf('durable')+1,f.events.indexOf('send'))).toContain('read');});
 it('duplicate reservation never signs even when reserved or UNKNOWN',async()=>{const f=await controllerFixture();const binding={id:'one',scope:'scope',payer:f.prepared.payer,genesisHash:f.prepared.genesisHash,reviewFingerprint:f.prepared.reviewFingerprint,messageSha256:f.prepared.messageSha256};await f.journal.reserve(binding);for(const unknown of [false,true]){if(unknown)await f.journal.transition('one',0,'UNKNOWN');await f.make().submit({id:'one',scope:'scope',prepared:f.prepared});}expect(f.signs).toBe(0);expect(f.sent).toHaveLength(0);});
 it('failed durable commit prevents send and keeps original reservation',async()=>{const f=await controllerFixture();f.failCommit();await expect(f.make().submit({id:'one',scope:'scope',prepared:f.prepared})).rejects.toThrow('quota');expect(f.sent).toHaveLength(0);expect(f.rows.get('one')!.state).toBe('reserved');});
 it.each(['review','wallet'] as const)('replacement of %s during prompt prevents broadcast',async kind=>{const f=await controllerFixture(),wait=deferred<void>();f.waitSign(wait.promise);const p=f.make().submit({id:'one',scope:'scope',prepared:f.prepared});const rejected=expect(p).rejects.toThrow();await until(()=>f.signs===1);if(kind==='review')f.setLive({...f.prepared,reviewFingerprint:'b'.repeat(64)});else f.replaceWallet();wait.resolve();await rejected;expect(f.sent).toHaveLength(0);expect(f.rows.get('one')!.state).toBe('reserved');});
 it('sign-and-send-only wallet is rejected before any prompt',async()=>{const f=await controllerFixture();f.unsupportedWallet();await expect(f.make().submit({id:'one',scope:'scope',prepared:f.prepared})).rejects.toThrow();expect(f.signs).toBe(0);expect(f.sent).toHaveLength(0);});
 it('signed tracking survives logout, resend preserves bytes',async()=>{const f=await controllerFixture();const c=f.make();await c.submit({id:'one',scope:'scope',prepared:f.prepared});f.setLive(null);expect((await f.make().track('one')).state).toBe('UNKNOWN');await f.make().resend('one');expect(f.signs).toBe(1);expect(f.sent).toHaveLength(2);expect(f.sent[1]).toEqual(f.sent[0]);});
 it('rechecks replacement after asynchronous reservation',async()=>{const f=await controllerFixture(),wait=deferred<void>();f.waitReserve(wait.promise);const p=f.make().submit({id:'one',scope:'scope',prepared:f.prepared}),rejected=expect(p).rejects.toThrow();await until(()=>f.rows.size===1);f.setLive(null);wait.resolve();await rejected;expect(f.signs).toBe(0);});
});

function configuredProfile(elfSha256='a'.repeat(64)):DevnetProfile {
 const k='11111111111111111111111111111111';
 return admitDevnetProfile({schemaVersion:1,rpcUrl:DEVNET_RPC_URL,expectedGenesisHash:k,programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,configAddress:k,mintAddress:k,elfSha256,elfByteLength:100,abiSha256:'b'.repeat(64),roles:{admin:k,creatorAuthority:k,resolverAuthority:k,pauserAuthority:k},treasuryDestination:k,referralVault:k,upgradeAuthority:k});
}
function profilePins(profile:DevnetProfile) {
 const {mode:_,canonicalIdentity:__,...rest}=profile;
 return JSON.parse(JSON.stringify(rest));
}
describe('configured devnet journal ownership',()=>{
 it('persists v2 pins in the same durable IndexedDB rows across reopen',async()=>{
  const f=fixture(),j=await createIndexedDbJournal({factory:f.factory}),profile=configuredProfile();
  const original=await finish(f,j.reserve({...identity,configuredProfile:profilePins(profile)} as any));
  expect(original.record.version).toBe(2);j.close();
  const reopened=await createIndexedDbJournal({factory:f.factory}),restored=await finish(f,reopened.get(identity.id));
  expect((restored as any).configuredProfile).toEqual(profilePins(profile));expect(Object.isFrozen((restored as any).configuredProfile.roles)).toBe(true);
  await expect(reopened.reserve({...identity,configuredProfile:profilePins(configuredProfile('c'.repeat(64)))} as any)).rejects.toThrow();
 });
 it('uses original profile after reload and rejects profile drift during signing',async()=>{
  const profile=configuredProfile(),f=await controllerFixture(profile),submitted=await f.make().submit({id:'one',scope:'buy',prepared:f.prepared});
  expect(submitted.version).toBe(2);expect((submitted as any).configuredProfile).toEqual(profilePins(profile));
  const bytes=f.sent[0];f.changeProfile(configuredProfile('c'.repeat(64)));
  await f.make().track('one');await f.make().resend('one');expect(f.signs).toBe(1);expect(f.sent[1]).toEqual(bytes);
  const changed=await controllerFixture(profile),wait=deferred<void>();changed.waitSign(wait.promise);
  const pending=changed.make().submit({id:'one',scope:'buy',prepared:changed.prepared}),rejected=expect(pending).rejects.toThrow();
  await until(()=>changed.signs===1);changed.changeProfile(configuredProfile('c'.repeat(64)));wait.resolve();await rejected;
  expect(changed.sent.length).toBe(0);expect(changed.rows.get('one')?.packet).toBeNull();
 });
});

async function durableFlow<T>(f:ReturnType<typeof fixture>,pending:Promise<T>):Promise<T>{
 let done=false;
 pending.then(()=>{done=true;},()=>{done=true;});
 for(let i=0;i<300&&!done;i++){
  await requests();
  for(const tx of f.transactions)if(!tx.completed&&!tx.aborted)tx.complete();
  await new Promise(resolve=>setTimeout(resolve,1));
 }
 expect(done).toBe(true);
 return pending;
}
const lifecycleChanges={
 preparation(current:any){current.lifecycleBinding.preparationId='b'.repeat(64);},
 intent(current:any){current.lifecycleBinding.originalIntent.basis.projection_digest='b'.repeat(64);},
 profile(current:any){
  const pins={...current.lifecycleBinding.configuredProfile,elfSha256:'b'.repeat(64)};
  current.lifecycleProfile=current.lifecycleBinding.mode==='devnet'?admitDevnetProfile(pins):admitLocalRehearsalProfile(pins);
  current.lifecycleBinding.configuredProfile=pins;
 },
};
describe('lifecycle v3 web journal ownership',()=>{
 it.each(['local-rehearsal','devnet'] as const)('durably restores original %s binding, lifetime and UNKNOWN bytes without signing again',async mode=>{
  const f=await controllerFixture(undefined,mode),events=fixture(),journal=await createIndexedDbJournal({factory:events.factory});
  const original=await durableFlow(events,f.make(journal).submit({id:'lifecycle',scope:'run-1',prepared:f.prepared}));
  expect(original.version).toBe(3);expect(original.state).toBe('UNKNOWN');
  expect(original.lifecycleBinding).toEqual(f.prepared.lifecycleBinding);
  expect(original.lifecycleBinding?.admittedContextSlot).toBe('42');expect(original.lifecycleBinding?.blockhashContextSlot).toBe('43');
  expect(JSON.parse(original.packet!).lastValidBlockHeight).toBe('200');
  expect(f.signs).toBe(1);expect(f.sent).toHaveLength(1);journal.close();f.setLive(null);
  const reopened=await createIndexedDbJournal({factory:events.factory}),controller=f.make(reopened);
  const restored=await durableFlow(events,reopened.get('lifecycle'));
  expect(restored).toEqual(original);expect(Object.isFrozen(restored?.lifecycleBinding?.originalIntent.basis)).toBe(true);
  expect((await durableFlow(events,controller.track('lifecycle'))).state).toBe('UNKNOWN');
  const resent=await durableFlow(events,controller.resend('lifecycle'));
  expect(resent.lifecycleBinding).toEqual(original.lifecycleBinding);expect(resent.packet).toBe(original.packet);
  expect(f.signs).toBe(1);expect(f.sent).toHaveLength(2);expect(f.sent[1]).toEqual(f.sent[0]);reopened.close();
 });
 it.each(['local-rehearsal','devnet'] as const)('requires the original private %s relay before reservation or wallet prompt',async mode=>{
  const f=await controllerFixture(undefined,mode);
  const opposite=await controllerFixture(undefined,mode==='devnet'?'local-rehearsal':'devnet');
  for(const rpc of [f.adapter,{...f.rpc},opposite.rpc])await expect(f.make(f.journal,rpc).submit({id:'lifecycle',scope:'run-1',prepared:f.prepared})).rejects.toThrow();
  expect(f.rows.size).toBe(0);expect(f.signs).toBe(0);expect(f.sent).toHaveLength(0);
 });
 for(const [name,change] of Object.entries(lifecycleChanges)){
  it('refuses '+name+' change during packet verification before reservation',async()=>{
   const f=await controllerFixture(undefined,'local-rehearsal'),wait=deferred<void>();
   const digest=crypto.subtle.digest.bind(crypto.subtle);let intercepted=false;
   const spy=vi.spyOn(crypto.subtle,'digest').mockImplementation(async(algorithm,data)=>{if(!intercepted){intercepted=true;await wait.promise;}return digest(algorithm,data);});
   try{
    const pending=f.make().submit({id:'lifecycle',scope:'run-1',prepared:f.prepared}),rejected=expect(pending).rejects.toThrow();
    await until(()=>intercepted);f.mutateLifecycle(change);wait.resolve();await rejected;
    expect(f.rows.size).toBe(0);expect(f.signs).toBe(0);expect(f.sent).toHaveLength(0);
   }finally{wait.resolve();spy.mockRestore();}
  });
  it('refuses '+name+' change during reservation before wallet prompt',async()=>{
   const f=await controllerFixture(undefined,'local-rehearsal'),wait=deferred<void>();f.waitReserve(wait.promise);
   const pending=f.make().submit({id:'lifecycle',scope:'run-1',prepared:f.prepared}),rejected=expect(pending).rejects.toThrow();
   await until(()=>f.rows.size===1);f.mutateLifecycle(change);wait.resolve();await rejected;
   expect(f.signs).toBe(0);expect(f.rows.get('lifecycle')?.packet).toBeNull();expect(f.sent).toHaveLength(0);
  });
  it('refuses '+name+' change during wallet await before durable signed commit',async()=>{
   const f=await controllerFixture(undefined,'devnet'),wait=deferred<void>();f.waitSign(wait.promise);
   const pending=f.make().submit({id:'lifecycle',scope:'run-1',prepared:f.prepared}),rejected=expect(pending).rejects.toThrow();
   await until(()=>f.signs===1);f.mutateLifecycle(change);wait.resolve();await rejected;
   expect(f.rows.get('lifecycle')?.packet).toBeNull();expect(f.events).not.toContain('commit-start');expect(f.sent).toHaveLength(0);
  });
 }
 it('rejects a valid but different returned preparation before prompting',async()=>{
  const f=await controllerFixture(undefined,'local-rehearsal');
  f.transformReservation(record=>reserveJournalAdmission({id:record.id,scope:record.scope,payer:record.payer,genesisHash:record.genesisHash,reviewFingerprint:record.reviewFingerprint,messageSha256:record.messageSha256,lifecycleBinding:{...f.prepared.lifecycleBinding!,preparationId:'b'.repeat(64)}},[]).record);
  await expect(f.make().submit({id:'lifecycle',scope:'run-1',prepared:f.prepared})).rejects.toThrow();
  expect(f.signs).toBe(0);expect(f.events).not.toContain('commit-start');expect(f.sent).toHaveLength(0);
 });
 it('duplicate v3 reservation preserves original ownership and never prompts',async()=>{
  const f=await controllerFixture(undefined,'local-rehearsal'),binding={id:'lifecycle',scope:'run-1',payer:f.prepared.payer,genesisHash:f.prepared.genesisHash,reviewFingerprint:f.prepared.reviewFingerprint,messageSha256:f.prepared.messageSha256,lifecycleBinding:f.prepared.lifecycleBinding!};
  const original=await f.journal.reserve(binding);
  expect(await f.make().submit({id:'lifecycle',scope:'run-1',prepared:f.prepared})).toEqual(original.record);
  expect(f.signs).toBe(0);expect(f.sent).toHaveLength(0);
 });
});
