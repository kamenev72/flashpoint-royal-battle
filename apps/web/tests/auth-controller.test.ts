import {createHash, webcrypto} from 'node:crypto';
import {
 address, getBase58Decoder, getCompiledTransactionMessageEncoder,
 getTransactionDecoder, getTransactionEncoder, type Address,
} from '@solana/kit';
import {
 commitJournalSigned, createWalletAuthClient, prepareOperation, reserveJournalAdmission,
 transitionJournal, type AuthChallengeResponse, type AuthVerifyRequest, type AuthVerifyResponse,
 type JournalPort, type JournalRecord, type WalletAuthClient,
} from '@flashpoint/client';
import {afterEach, beforeEach, describe, expect, it, vi} from 'vitest';
import {createAuthController, type AuthAccessContext, type SignMessageWallet} from '../src/wallet/auth-controller';
import {createTransactionController} from '../src/wallet/transaction-controller';

const WALLET = address('11111111111111111111111111111111');
const OTHER = address('Vote111111111111111111111111111111111111111');
const ORIGIN = 'http://127.0.0.1:4173';
const NONCE = 'ab'.repeat(32);
// Entirely synthetic service output, never a credential from a wallet or server.
const TOKEN = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8';
const BINDING = createHash('sha256').update(TOKEN).digest('hex');
const NEXT_TOKEN = 'B'.repeat(42)+'A';
const NEXT_BINDING = createHash('sha256').update(NEXT_TOKEN).digest('hex');
const MESSAGE = 'Flashpoint local wallet authentication v1\n'
 + 'Domain: 127.0.0.1:4173\nAudience: flashpoint-local-wallet-auth-v1\n'
 + `Origin: ${ORIGIN}\nGenesis: ${WALLET}\nProgram: ${WALLET}\nWallet: ${WALLET}\n`
 + `Nonce: ${NONCE}\nIssued-At: 1000\nExpires-At: 1300\nResources: profile privacy x\n`
 + 'This signature authorizes local profile access, not spending or withdrawal.\n';
const encoder = new TextEncoder();
const refusal = /^Wallet auth (?:refused|unavailable)$/;

function challenge(): AuthChallengeResponse {
 return {schema_version:1, challenge_id:NONCE, wallet:WALLET, domain:'127.0.0.1:4173',
  audience:'flashpoint-local-wallet-auth-v1', origin:ORIGIN, genesis:WALLET, program:WALLET,
  issued_at:'1000', expires_at:'1300', resources:['profile','privacy','x'], message:MESSAGE};
}
function grant(): AuthVerifyResponse {
 return {schema_version:1, token:TOKEN, wallet:WALLET, session_binding:BINDING,
  session_version:'1', expires_at:'4600', resources:['profile','privacy','x']};
}
type Output = Awaited<ReturnType<SignMessageWallet['signMessage']>>;
function output(message:Uint8Array = encoder.encode(MESSAGE)): Output {
 return {account:WALLET, signedMessage:new Uint8Array(message), signature:new Uint8Array(64).fill(7), signatureType:'ed25519'};
}
function deferred<T>() {
 let resolve!: (value:T) => void;
 let reject!: (reason:unknown) => void;
 const promise = new Promise<T>((yes,no) => {resolve=yes; reject=no;});
 return {promise, resolve, reject};
}
async function flush() {for (let i=0;i<30;i++) await Promise.resolve();}

function fixture() {
 let time = 1000n;
 const challengeCalls: {wallet:string; signal:AbortSignal|undefined}[] = [];
 const proofs: {request:AuthVerifyRequest; signal:AbortSignal|undefined}[] = [];
 const logoutCalls: string[] = [];
 const signCalls: Uint8Array[] = [];
 let challengePort: () => Promise<AuthChallengeResponse> = async () => challenge();
 let verifyPort: () => Promise<AuthVerifyResponse> = async () => grant();
 let logoutPort: () => Promise<{schema_version:number; logged_out:boolean}> = async () => ({schema_version:1,logged_out:true});
 let signPort: (message:Uint8Array) => Promise<Output> = async message => output(message);
 const originalWallet: SignMessageWallet = {address:WALLET, async signMessage(message) {
  signCalls.push(new Uint8Array(message)); return signPort(message);
 }};
 let selected: SignMessageWallet|null = originalWallet;
 const client: WalletAuthClient = {
  async challenge(wallet,options) {challengeCalls.push({wallet,signal:options?.abortSignal}); return challengePort();},
  async verify(request,options) {proofs.push({request:structuredClone(request),signal:options?.abortSignal}); return verifyPort();},
  async logout(token) {logoutCalls.push(token); return logoutPort();},
 };
 const controller = createAuthController({client,getWallet:()=>selected,now:()=>time});
 return {controller,client,originalWallet,challengeCalls,proofs,logoutCalls,signCalls,
  now:()=>time, setTime:(value:bigint)=>{time=value;},
  select:(value:SignMessageWallet|null)=>{selected=value;},
  setChallenge:(port:typeof challengePort)=>{challengePort=port;},
  setVerify:(port:typeof verifyPort)=>{verifyPort=port;},
  setLogout:(port:typeof logoutPort)=>{logoutPort=port;},
  setSign:(port:typeof signPort)=>{signPort=port;}};
}

beforeEach(()=>vi.stubGlobal('crypto',webcrypto));
afterEach(()=>{vi.restoreAllMocks();vi.unstubAllGlobals();});

describe('memory wallet auth controller — synthetic ports',()=>{
 it('healthy login sends actual copied bytes and keeps an immutable public projection without a bearer',async()=>{
  const f=fixture(), storage=vi.spyOn(Storage.prototype,'setItem');
  const session=await f.controller.login();
  expect(session).toEqual({wallet:WALLET,sessionBinding:BINDING,sessionVersion:1n,expiresAt:4600n,resources:['profile','privacy','x']});
  expect(f.proofs[0]!.request).toEqual({challenge_id:NONCE,account:WALLET,
   signed_message:Buffer.from(MESSAGE).toString('base64'),signature:Buffer.alloc(64,7).toString('base64'),signature_type:'ed25519'});
  expect(f.signCalls).toHaveLength(1);expect(Array.from(f.signCalls[0]!)).toEqual(Array.from(encoder.encode(MESSAGE)));
  expect(Object.isFrozen(session)).toBe(true);expect(Object.isFrozen(session.resources)).toBe(true);
  const state=f.controller.state();expect(Object.isFrozen(state)).toBe(true);
  expect(state).toEqual({status:'authenticated',session});
  const json=JSON.stringify(state,(_key,value)=>typeof value==='bigint'?value.toString():value);
  expect(json).not.toContain(TOKEN);expect(Object.keys(session).sort()).toEqual(['expiresAt','resources','sessionBinding','sessionVersion','wallet']);
  let privateSignal:AbortSignal|undefined;
  expect(await f.controller.access(async (bearer,signal)=>{expect(bearer).toBe(TOKEN);privateSignal=signal;return 'private profile';})).toBe('private profile');
  expect(privateSignal?.aborted).toBe(false);expect(storage).not.toHaveBeenCalled();
  await f.controller.logout();
  expect(privateSignal?.aborted).toBe(true);expect(f.logoutCalls).toEqual([TOKEN]);
  expect(f.controller.state()).toEqual({status:'anonymous',session:null});
  const call=vi.fn(async()=> 'no permission');await expect(f.controller.access(call)).rejects.toThrow(refusal);expect(call).not.toHaveBeenCalled();
 });

 it('snapshots the service grant so later caller mutation cannot change identity, expiry or scopes',async()=>{
  const f=fixture(), source=grant();f.setVerify(async()=>source);
  const session=await f.controller.login();source.wallet=OTHER;source.expires_at='999';source.resources.reverse();source.token='B'.repeat(43);
  expect(f.controller.state().session).toEqual(session);
  await f.controller.access(async bearer=>{expect(bearer).toBe(TOKEN);return null;});
 });

 it.each(['account','message','mutated input','signature type','short signature','long signature','missing output'] as const)
 ('refuses actual signMessage %s mismatch before verify',async fault=>{
  const f=fixture();f.setSign(async message=>{
   if(fault==='mutated input'){message[0]^=1;return output(message);}
   const value=output(message);
   if(fault==='account')value.account=OTHER;
   if(fault==='message')value.signedMessage[0]^=1;
   if(fault==='signature type')value.signatureType='ED25519';
   if(fault==='short signature')value.signature=new Uint8Array(63);
   if(fault==='long signature')value.signature=new Uint8Array(65);
   return fault==='missing output'?undefined as unknown as Output:value;
  });
  await expect(f.controller.login()).rejects.toThrow(refusal);expect(f.proofs).toHaveLength(0);
  expect(f.controller.state().session).toBeNull();
 });

 it.each(['absent','address only'] as const)('a %s wallet grants no private permission or signing capability',async kind=>{
  const f=fixture();f.select(kind==='absent'?null:{address:WALLET} as SignMessageWallet);
  const privateCall=vi.fn(async()=> 'private');await expect(f.controller.access(privateCall)).rejects.toThrow(refusal);
  await expect(f.controller.login()).rejects.toThrow(refusal);expect(f.challengeCalls).toHaveLength(0);expect(privateCall).not.toHaveBeenCalled();
 });

 const badGrants: [string,(value:AuthVerifyResponse)=>void][] = [
  ['wallet',v=>{v.wallet=OTHER;}],['zero version',v=>{v.session_version='0';}],
  ['leading zero version',v=>{v.session_version='01';}],['overflow version',v=>{v.session_version='18446744073709551616';}],
  ['numeric version',v=>{(v as unknown as {session_version:unknown}).session_version=1;}],
  ['expired',v=>{v.expires_at='1000';}],['future bound',v=>{v.expires_at='4601';}],
  ['overflow expiry',v=>{v.expires_at='18446744073709551616';}],['leading zero expiry',v=>{v.expires_at='04600';}],
  ['missing resource',v=>{v.resources.pop();}],['duplicate resource',v=>{v.resources=['profile','profile','x'];}],
  ['resource order',v=>{v.resources.reverse();}],['spend resource',v=>{v.resources=['profile','privacy','spend'] as AuthVerifyResponse['resources'];}],
  ['schema version',v=>{v.schema_version=2;}],['binding',v=>{v.session_binding='';}],
 ];
 it.each(badGrants)('fails closed on a returned grant with wrong %s',async (_name,change)=>{
  const f=fixture(), value=grant();change(value);f.setVerify(async()=>value);
  await expect(f.controller.login()).rejects.toThrow(refusal);expect(f.controller.state().session).toBeNull();
  const call=vi.fn(async()=>true);await expect(f.controller.access(call)).rejects.toThrow(refusal);expect(call).not.toHaveBeenCalled();
 });

 it('accepts the nonzero u64 version maximum without numeric rounding',async()=>{
  const f=fixture();f.setVerify(async()=>({...grant(),session_version:'18446744073709551615'}));
  expect((await f.controller.login()).sessionVersion).toBe(18446744073709551615n);
 });

 const stages=['challenge','sign','verify'] as const;
 const changes=['address switch','in-place address switch','wallet object switch','disconnect','logout','invalidate','expiry'] as const;
 it.each(stages.flatMap(stage=>changes.map(change=>[stage,change] as const)))
 ('late %s after %s cannot restore a grant',async (stage,change)=>{
  const f=fixture(), wait=deferred<any>();
  if(stage==='challenge')f.setChallenge(()=>wait.promise);
  if(stage==='sign')f.setSign(()=>wait.promise);
  if(stage==='verify')f.setVerify(()=>wait.promise);
  const pending=f.controller.login(), refused=expect(pending).rejects.toThrow(refusal);
  await flush();
  expect(f.controller.state().status).toBe('pending');
  expect(f.signCalls).toHaveLength(stage==='challenge'?0:1);
  expect(f.proofs).toHaveLength(stage==='verify'?1:0);
  if(change==='address switch')f.select({...f.originalWallet,address:OTHER});
  if(change==='in-place address switch')(f.originalWallet as {address:Address}).address=OTHER;
  if(change==='wallet object switch')f.select({...f.originalWallet});
  if(change==='disconnect')f.select(null);
  if(change==='logout')await f.controller.logout();
  if(change==='invalidate')f.controller.invalidate();
  if(change==='expiry')f.setTime(1300n);
  wait.resolve(stage==='challenge'?challenge():stage==='sign'?output():grant());
  await refused;expect(f.controller.state().session).toBeNull();
  if(stage!=='verify')expect(f.proofs).toHaveLength(0);
 });

 it.each(stages)('invalidate promptly refuses a noncooperative pending %s without awaiting its completion',async stage=>{
  const f=fixture(), wait=deferred<any>();
  if(stage==='challenge')f.setChallenge(()=>wait.promise);
  if(stage==='sign')f.setSign(()=>wait.promise);
  if(stage==='verify')f.setVerify(()=>wait.promise);
  const pending=f.controller.login(), refused=expect(pending).rejects.toThrow(refusal);await flush();
  f.controller.invalidate();await refused;
  expect(f.challengeCalls[0]!.signal?.aborted).toBe(true);
  if(stage==='verify')expect(f.proofs[0]!.signal?.aborted).toBe(true);
  wait.reject(Error('untrusted port diagnostic'));await flush();
  expect(f.controller.state()).toEqual({status:'anonymous',session:null});
 });

 it('parallel logins grant only the last generation even when the first verifier ignores abort',async()=>{
  const f=fixture(), old=deferred<AuthVerifyResponse>();let calls=0;
  f.setVerify(()=>++calls===1?old.promise:Promise.resolve({...grant(),session_binding:NEXT_BINDING,token:NEXT_TOKEN}));
  const first=f.controller.login(), refused=expect(first).rejects.toThrow(refusal);await flush();
  const second=await f.controller.login();await refused;
  old.resolve(grant());await flush();
  expect(f.controller.state().session).toEqual(second);expect(second.sessionBinding).toBe(NEXT_BINDING);
  expect(f.proofs[0]!.signal?.aborted).toBe(true);
  await f.controller.access(async bearer=>{expect(bearer).toBe(NEXT_TOKEN);return null;});
 });

 it.each(changes)('late private payload after %s is refused and the old signal is aborted',async change=>{
  const f=fixture();await f.controller.login();const wait=deferred<string>();let signal:AbortSignal|undefined;
  const pending=f.controller.access(async (_bearer,s)=>{signal=s;return wait.promise;}), refused=expect(pending).rejects.toThrow(refusal);
  if(change==='address switch')f.select({...f.originalWallet,address:OTHER});
  if(change==='in-place address switch')(f.originalWallet as {address:Address}).address=OTHER;
  if(change==='wallet object switch')f.select({...f.originalWallet});
  if(change==='disconnect')f.select(null);
  if(change==='logout')await f.controller.logout();
  if(change==='invalidate')f.controller.invalidate();
  if(change==='expiry')f.setTime(4600n);
  wait.resolve('late private data');await refused;
  expect(signal?.aborted).toBe(true);expect(f.controller.state().session).toBeNull();
 });

 it('a new login aborts private access and ignores old private data without clearing the new session',async()=>{
  const f=fixture();await f.controller.login();const wait=deferred<string>();
  const pending=f.controller.access(()=>wait.promise), refused=expect(pending).rejects.toThrow(refusal);
  const current=await f.controller.login();await refused;wait.resolve('late');await flush();
  expect(f.controller.state().session).toEqual(current);
 });

 it('logout clears memory and aborts access synchronously before unavailable server cleanup finishes',async()=>{
  const f=fixture();await f.controller.login();const cleanup=deferred<{schema_version:number;logged_out:boolean}>(), data=deferred<string>();
  f.setLogout(()=>cleanup.promise);
  const access=f.controller.access(()=>data.promise), refused=expect(access).rejects.toThrow(refusal);
  const logout=f.controller.logout(), unavailable=expect(logout).rejects.toThrow(refusal);
  expect(f.controller.state()).toEqual({status:'anonymous',session:null});await refused;
  cleanup.reject(Error(TOKEN+' server unavailable '+MESSAGE));await unavailable;data.resolve('late');await flush();
  expect(f.controller.state()).toEqual({status:'unavailable',session:null});
  expect(f.signCalls).toHaveLength(1);
 });

 it('a late logout failure does not change the newer login',async()=>{
  const f=fixture();await f.controller.login();const wait=deferred<{schema_version:number;logged_out:boolean}>();f.setLogout(()=>wait.promise);
  const logout=f.controller.logout(), refused=expect(logout).rejects.toThrow(refusal);
  const current=await f.controller.login();wait.reject(Error('untrusted'));await refused;
  expect(f.controller.state().session).toEqual(current);
 });

 it.each(['negative','overflow','wrong type','throw'] as const)('untrusted %s clock drops a live grant before access',async kind=>{
  const f=fixture();let invalid=false;
  const c=createAuthController({client:f.client,getWallet:()=>f.originalWallet,now:()=>{
   if(!invalid)return 1000n;
   if(kind==='throw')throw Error(TOKEN);
   return kind==='negative'?-1n:kind==='overflow'?18446744073709551616n:1000 as unknown as bigint;
  }});await c.login();invalid=true;
  expect(c.state().session).toBeNull();const call=vi.fn(async()=>true);await expect(c.access(call)).rejects.toThrow(refusal);expect(call).not.toHaveBeenCalled();
 });

 it('state and access expire at the exact deadline and reconnecting an old account does not revive memory',async()=>{
  const f=fixture();await f.controller.login();f.setTime(4599n);expect(await f.controller.access(async()=>true)).toBe(true);
  f.setTime(4600n);expect(f.controller.state().session).toBeNull();
  f.setTime(1000n);const call=vi.fn(async()=>true);await expect(f.controller.access(call)).rejects.toThrow(refusal);expect(call).not.toHaveBeenCalled();
  await f.controller.login();f.select({...f.originalWallet,address:OTHER});expect(f.controller.state().session).toBeNull();
  f.select(f.originalWallet);await expect(f.controller.access(call)).rejects.toThrow(refusal);
 });

 it.each(['challenge','sign','verify','private'] as const)('normalizes hostile %s diagnostics to static errors',async stage=>{
  const f=fixture(), fail=async():Promise<never>=>{throw Error(TOKEN+' '+MESSAGE);};
  if(stage==='challenge')f.setChallenge(fail);if(stage==='sign')f.setSign(fail);if(stage==='verify')f.setVerify(fail);
  if(stage==='private'){await f.controller.login();await expect(f.controller.access(fail)).rejects.toThrow(refusal);}
  else await expect(f.controller.login()).rejects.toThrow(refusal);
 });
});

describe('public access context from the existing ephemeral auth owner',()=>{
 it('passes the frozen public session and local generation without exposing its bearer',async()=>{
  const f=fixture();f.setVerify(async()=>({...grant(),session_version:'99'}));
  const session=await f.controller.login();
  const context:AuthAccessContext=await f.controller.access(async (bearer,signal,value)=>{
   expect(bearer).toBe(TOKEN);expect(signal.aborted).toBe(false);return value;
  });
  expect(context).toBeDefined();
  expect(context.session).toBe(session);
  expect(context.generation).toBeTypeOf('bigint');expect(context.generation).toBeGreaterThan(0n);
  expect(context.generation).not.toBe(session.sessionVersion);
  expect(context.isCurrent()).toBe(true);expect(Object.isFrozen(context)).toBe(true);
  expect(Object.keys(context).sort()).toEqual(['generation','isCurrent','session']);
  const projection=JSON.stringify(context,(_key,value)=>typeof value==='bigint'?value.toString():value);
  expect(projection).not.toContain(TOKEN);expect(projection).not.toContain('bearer');
  expect(projection).not.toContain('token');
  expect(await f.controller.access(async (bearer,signal)=>({authorized:bearer===TOKEN,aborted:signal.aborted})))
   .toEqual({authorized:true,aborted:false});
 });

 const changes=['address switch','in-place address switch','wallet object switch','disconnect',
  'logout','invalidate','expiry','relogin'] as const;
 it.each(changes)('an escaped context detects %s and refuses pending completion',async change=>{
  const f=fixture();await f.controller.login();
  const context=await f.controller.access(async (_bearer,_signal,value)=>value);
  expect(context).toBeDefined();expect(context.isCurrent()).toBe(true);
  const wait=deferred<string>();let signal:AbortSignal|undefined;
  const pending=f.controller.access(async (_bearer,s)=>{signal=s;return wait.promise;});
  const refused=expect(pending).rejects.toThrow(refusal);
  let currentSession:Awaited<ReturnType<typeof f.controller.login>>|null=null;
  if(change==='address switch')f.select({...f.originalWallet,address:OTHER});
  if(change==='in-place address switch')(f.originalWallet as {address:Address}).address=OTHER;
  if(change==='wallet object switch')f.select({...f.originalWallet});
  if(change==='disconnect')f.select(null);
  if(change==='logout')await f.controller.logout();
  if(change==='invalidate')f.controller.invalidate();
  if(change==='expiry')f.setTime(4600n);
  if(change==='relogin'){
   f.setVerify(async()=>({...grant(),session_binding:NEXT_BINDING,token:NEXT_TOKEN}));
   currentSession=await f.controller.login();
  }
  // This check itself must clear an expired or changed-wallet grant before state() is read.
  expect(context.isCurrent()).toBe(false);expect(signal?.aborted).toBe(true);await refused;
  wait.resolve('late private payload');await flush();
  if(currentSession){
   expect(context.isCurrent()).toBe(false);
   expect(f.controller.state().session).toBe(currentSession);
   const current=await f.controller.access(async (_bearer,_signal,value)=>value);
   expect(current.session).toBe(currentSession);expect(current.generation).toBeGreaterThan(context.generation);
   expect(current.isCurrent()).toBe(true);
  }else{
   expect(f.controller.state().session).toBeNull();
   f.setTime(1000n);f.select(f.originalWallet);
   expect(context.isCurrent()).toBe(false);
   await expect(f.controller.access(async()=> 'no revived authority')).rejects.toThrow(refusal);
  }
 });

 it.each(['negative','overflow','wrong type','throw'] as const)
 ('the public current check drops authority on an untrusted %s clock',async kind=>{
  const f=fixture();let invalid=false;
  const controller=createAuthController({client:f.client,getWallet:()=>f.originalWallet,now:()=>{
   if(!invalid)return 1000n;
   if(kind==='throw')throw Error(TOKEN);
   return kind==='negative'?-1n:kind==='overflow'?18446744073709551616n:1000 as unknown as bigint;
  }});
  await controller.login();
  const context=await controller.access(async (_bearer,_signal,value)=>value);
  expect(context).toBeDefined();expect(context.isCurrent()).toBe(true);invalid=true;
  expect(context.isCurrent()).toBe(false);expect(controller.state().session).toBeNull();
  invalid=false;expect(context.isCurrent()).toBe(false);
  await expect(controller.access(async()=> 'no revived authority')).rejects.toThrow(refusal);
 });

});

describe('existing SDK and direct operation consumers',()=>{
 it.each(['healthy','wrong domain','wrong scope','wrong message','expired'] as const)
 ('uses existing SDK canonical validation before any wallet prompt: %s',async kind=>{
  const value=challenge(), requests: {url:string;init:RequestInit|undefined}[]=[];
  if(kind==='wrong domain')value.domain='127.0.0.1:4174';
  if(kind==='wrong scope')value.resources.reverse();if(kind==='wrong message')value.message+=' ';
  if(kind==='expired'){value.issued_at='700';value.expires_at='1000';value.message=MESSAGE.replace('Issued-At: 1000','Issued-At: 700').replace('Expires-At: 1300','Expires-At: 1000');}
  const fetcher:typeof fetch=async (input,init)=>{
   const url=String(input);requests.push({url,init});
   return new Response(JSON.stringify(url.endsWith('/challenge')?value:url.endsWith('/verify')?grant():{schema_version:1,logged_out:true}),{headers:{'content-type':'application/json'}});
  };
  const sign=vi.fn(async (message:Uint8Array)=>output(message));
  const client=createWalletAuthClient('http://127.0.0.1:4174',{origin:ORIGIN,genesis:WALLET,program:WALLET,now:()=>1000n},{fetch:fetcher});
  // A stable wallet object is the generation identity, independent of its address.
  const wallet={address:WALLET,signMessage:sign};const stable=createAuthController({client,getWallet:()=>wallet,now:()=>1000n});
  expect(stable.state().session).toBeNull();
  if(kind==='healthy'){
   await stable.login();await stable.logout();expect(requests).toHaveLength(3);expect(sign).toHaveBeenCalledTimes(1);
   expect(requests.every(r=>r.init?.credentials==='omit')).toBe(true);
   expect(JSON.parse(requests[1]!.init!.body as string).signed_message).toBe(Buffer.from(MESSAGE).toString('base64'));
  }else{await expect(stable.login()).rejects.toThrow(refusal);expect(sign).not.toHaveBeenCalled();expect(requests).toHaveLength(1);}
 });

 it('auth outage and logout leave the submitted operation journal and same-byte tracking independent',async()=>{
  const key=await crypto.subtle.generateKey({name:'Ed25519'},true,['sign','verify']);
  const payer=address(getBase58Decoder().decode(new Uint8Array(await crypto.subtle.exportKey('raw',key.publicKey))));
  const message=getCompiledTransactionMessageEncoder().encode({version:'legacy',header:{numSignerAccounts:1,numReadonlySignerAccounts:0,numReadonlyNonSignerAccounts:1},
   staticAccounts:[payer,WALLET],lifetimeToken:WALLET as any,instructions:[{programAddressIndex:1,accountIndices:[0],data:new Uint8Array([1])}]});
  const prepared=await prepareOperation({transaction:{messageBytes:message as any,signatures:{[payer]:null}},reviewedMessageBytes:message,requiredSigners:[payer],payer,
   genesisHash:WALLET,programAddress:WALLET,blockhash:WALLET,reviewFingerprint:'a'.repeat(64),lastValidBlockHeight:'1'});
  const rows=new Map<string,JournalRecord>(),sent:Uint8Array[]=[];let signs=0;
  const journal:JournalPort={async reserve(input){const result=reserveJournalAdmission(input,[...rows.values()]);rows.set(input.id,result.record);return result;},
   async get(id){return rows.get(id)??null;},async list(){return [...rows.values()];},
   async commitSigned(id,revision,packet,hash){const row=commitJournalSigned(rows.get(id)!,revision,packet,hash);rows.set(id,row);return row;},
   async transition(id,revision,state,status){const row=transitionJournal(rows.get(id)!,revision,state,status);rows.set(id,row);return row;}};
  const wallet={address:payer,async signTransaction(wire:Uint8Array){signs++;const transaction=getTransactionDecoder().decode(wire);
   const signature=new Uint8Array(await crypto.subtle.sign('Ed25519',key.privateKey,new Uint8Array(transaction.messageBytes)));
   return getTransactionEncoder().encode({...transaction,signatures:{[payer]:signature}} as any);}};
  const rpc={async getGenesisHash(){return WALLET;},async sendTransaction(wire:Uint8Array){sent.push(new Uint8Array(wire));return getBase58Decoder().decode(getTransactionDecoder().decode(wire).signatures[payer]!);},async getSignatureStatus(){return null;}};
  // Transaction identity is stable across awaits, as required by the existing owner.
  const identity={payer,genesisHash:WALLET,reviewFingerprint:prepared.reviewFingerprint};
  const tx=createTransactionController({journal,rpc,getIdentity:()=>identity,getWallet:()=>wallet});
  const submitted=await tx.submit({id:'money',scope:'synthetic',prepared});expect(submitted.state).toBe('RPCaccepted');
  const f=fixture();await f.controller.login();f.setLogout(async()=>{throw Error('synthetic outage');});
  await expect(f.controller.logout()).rejects.toThrow(refusal);
  expect(rows.get('money')).toEqual(submitted);expect(JSON.stringify([...rows.values()])).not.toContain(TOKEN);
  expect((await tx.track('money')).state).toBe('UNKNOWN');await tx.resend('money');
  expect(signs).toBe(1);expect(sent).toHaveLength(2);expect(sent[1]).toEqual(sent[0]);
 });
});
