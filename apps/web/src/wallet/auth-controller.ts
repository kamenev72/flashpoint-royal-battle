import {AuthVerifyResponseSchema, type AuthVerifyResponse, type WalletAuthClient} from '@flashpoint/client';
import type {Address} from '@solana/kit';

/** Actual signMessage output is required; a signature-only adapter cannot supply this port. */
export type SignMessageWallet = {
 readonly address: Address;
 signMessage(message: Uint8Array): Promise<{
  account: Address;
  signedMessage: Uint8Array;
  signature: Uint8Array;
  signatureType: string;
 }>;
};
export type AuthSession = Readonly<{
 wallet: Address;
 sessionBinding: string;
 sessionVersion: bigint;
 expiresAt: bigint;
 resources: readonly AuthVerifyResponse['resources'][number][];
}>;
/** Public identity pins and a same-owner freshness check; never a bearer or a new grant. */
export type AuthAccessContext = Readonly<{
 session: AuthSession;
 generation: bigint;
 isCurrent: () => boolean;
}>;
export type AuthState =
 | Readonly<{status:'authenticated'; session:AuthSession}>
 | Readonly<{status:'anonymous'|'pending'|'unavailable'; session:null}>;
export type AuthController = Readonly<{
 state(): AuthState;
 login(): Promise<AuthSession>;
 logout(): Promise<void>;
 invalidate(): void;
 access<T>(call:(bearer:string, signal:AbortSignal, context:AuthAccessContext)=>Promise<T>): Promise<T>;
}>;
type Options = Readonly<{client:WalletAuthClient; getWallet:()=>SignMessageWallet|null; now:()=>bigint}>;
type Epoch = {
 readonly generation: bigint;
 readonly wallet: SignMessageWallet;
 readonly address: Address;
 readonly abort: AbortController;
 challengeExpires?: bigint;
};
type Grant = Readonly<{epoch:Epoch; token:string; session:AuthSession}>;
const U64_MAX = 18446744073709551615n;
const encoder = new TextEncoder();
function refuse(): never {throw Error('Wallet auth refused');}
function base64(bytes:Uint8Array): string {return btoa(String.fromCharCode(...bytes));}

/** Abort is also a completion fence for ports that ignore their AbortSignal. */
async function abortable<T>(promise:Promise<T>, signal:AbortSignal): Promise<T> {
 if(signal.aborted) {void promise.catch(()=>{});refuse();}
 let abort = ()=>{};
 const canceled = new Promise<never>((_resolve,reject)=>{
  abort=()=>reject(Error('Wallet auth refused'));
  signal.addEventListener('abort',abort,{once:true});
 });
 try {return await Promise.race([promise,canceled]);}
 finally {signal.removeEventListener('abort',abort);}
}

/** SDK owns canonical/wire validation and transport; this owner holds only an ephemeral grant. */
export function createAuthController({client,getWallet,now}:Options): AuthController {
 let generation = 0n;
 let active: Epoch|null = null;
 let grant: Grant|null = null;
 let state: AuthState = Object.freeze({status:'anonymous',session:null});

 function clock(): bigint {
  const value=now();
  if(typeof value!=='bigint'||value<0n||value>U64_MAX)refuse();
  return value;
 }
 function clear(status:'anonymous'|'unavailable'='anonymous'): void {
  const previous=active;
  generation+=1n;active=null;grant=null;state=Object.freeze({status,session:null});
  // Drop authority before synchronous abort listeners or asynchronous cleanup run.
  previous?.abort.abort();
 }
 function requireCurrent(epoch:Epoch): bigint {
  try {
   if(active!==epoch||generation!==epoch.generation||epoch.abort.signal.aborted)refuse();
   const selected=getWallet();
   if(selected!==epoch.wallet||selected.address!==epoch.address)refuse();
   const current=clock();
   const expires=grant?.epoch===epoch?grant.session.expiresAt:epoch.challengeExpires;
   if(expires!==undefined&&current>=expires)refuse();
   return current;
  } catch {
   if(active===epoch)clear();
   refuse();
  }
 }

 return Object.freeze({
  state(): AuthState {
   if(active) {try {requireCurrent(active);} catch {/* The fence already dropped authority. */}}
   return state;
  },
  async login(): Promise<AuthSession> {
   clear();
   let epoch:Epoch|null=null;
   try {
    const wallet=getWallet();
    if(!wallet||typeof wallet.address!=='string'||typeof wallet.signMessage!=='function')refuse();
    clock();
    epoch={generation,wallet,address:wallet.address,abort:new AbortController()};
    active=epoch;state=Object.freeze({status:'pending',session:null});
    const options={abortSignal:epoch.abort.signal};
    const challenge=await abortable(client.challenge(epoch.address,options),epoch.abort.signal);
    requireCurrent(epoch);
    // The existing client validated the server's canonical policy before this prompt.
    if(challenge.wallet!==epoch.address)refuse();
    epoch.challengeExpires=BigInt(challenge.expires_at);
    requireCurrent(epoch);
    const expected=encoder.encode(challenge.message);
    const signed=await abortable(wallet.signMessage(new Uint8Array(expected)),epoch.abort.signal);
    requireCurrent(epoch);
    if(!signed||signed.account!==epoch.address||signed.signatureType!=='ed25519'
     ||!(signed.signedMessage instanceof Uint8Array)||!(signed.signature instanceof Uint8Array)
     ||signed.signature.length!==64)refuse();
    // Preserve the actual returned output independently of the port's mutable arrays.
    const actual=new Uint8Array(signed.signedMessage),signature=new Uint8Array(signed.signature);
    if(actual.length!==expected.length||actual.some((value,index)=>value!==expected[index]))refuse();
    requireCurrent(epoch);
    const raw=await abortable(client.verify({challenge_id:challenge.challenge_id,account:signed.account,
     signed_message:base64(actual),signature:base64(signature),signature_type:'ed25519'},options),epoch.abort.signal);
    const current=requireCurrent(epoch);
    // Reuse the single generated wire contract; this is no second signature verifier.
    const response=AuthVerifyResponseSchema.parse(raw);
    const version=BigInt(response.session_version),expires=BigInt(response.expires_at);
    if(response.wallet!==epoch.address||version===0n||expires<=current||expires-current>3600n
     ||response.resources.length!==3||response.resources[0]!=='profile'
     ||response.resources[1]!=='privacy'||response.resources[2]!=='x')refuse();
    const session:AuthSession=Object.freeze({wallet:epoch.address,sessionBinding:response.session_binding,
     sessionVersion:version,expiresAt:expires,resources:Object.freeze([...response.resources])});
    requireCurrent(epoch);
    epoch.challengeExpires=undefined;
    grant=Object.freeze({epoch,token:response.token,session});
    state=Object.freeze({status:'authenticated',session});
    return session;
   } catch {
    // A superseded attempt must not clear a newer authenticated generation.
    if(epoch===null||active===epoch)clear('unavailable');
    refuse();
   }
  },
  async logout(): Promise<void> {
   const token=grant?.token;
   clear();
   const cleanupGeneration=generation;
   if(token===undefined)return;
   try {
    const result=await client.logout(token);
    if(generation!==cleanupGeneration)return;
    clock();
    if(!result.logged_out)refuse();
   } catch {
    if(generation===cleanupGeneration)state=Object.freeze({status:'unavailable',session:null});
    throw Error('Wallet auth unavailable');
   }
  },
  invalidate(): void {clear();},
  async access<T>(call:(bearer:string, signal:AbortSignal, context:AuthAccessContext)=>Promise<T>): Promise<T> {
   const captured=grant,capturedCall=call;
   try {
    if(!captured)refuse();
    requireCurrent(captured.epoch);
    const context:AuthAccessContext=Object.freeze({session:captured.session,generation:captured.epoch.generation,
     isCurrent():boolean {
      try {
       if(grant!==captured)return false;
       requireCurrent(captured.epoch);
       return grant===captured;
      } catch {return false;}
     }});
    const payload=await abortable(capturedCall(captured.token,captured.epoch.abort.signal,context),captured.epoch.abort.signal);
    requireCurrent(captured.epoch);
    if(grant!==captured)refuse();
    return payload;
   } catch {refuse();}
  },
 });
}
