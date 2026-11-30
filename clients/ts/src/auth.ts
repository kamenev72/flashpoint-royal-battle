/** Stateless local auth transport. Callers own wallet prompts, generations and memory tokens. */
import {address,getAddressDecoder,getAddressEncoder} from '@solana/kit';
import {
 AuthChallengeRequestSchema,AuthChallengeResponseSchema,AuthVerifyRequestSchema,AuthVerifyResponseSchema,
 AuthLogoutRequestSchema,AuthLogoutResponseSchema,
 type AuthChallengeResponse,type AuthVerifyRequest,type AuthVerifyResponse,type AuthLogoutResponse,
} from './generated/api/index.js';
import {readEndpoint,publicApiEndpoint} from './read-api.js';
import {hashBytes} from './transaction.js';
import {parseBoundedWireJson} from '../examples/direct.js';

export type WalletAuthPolicy=Readonly<{origin:string;genesis:string;program:string;now:()=>bigint}>|Readonly<{mode:'public-behind-edge';origin:string;domain:string;audience:'flashpoint-public-wallet-auth-v1';genesis:string;program:string;now:()=>bigint}>;
export type WalletAuthClientOptions=Readonly<{fetch?:typeof fetch;timeoutMs?:number}>;
export type WalletAuthRequestOptions=Readonly<{abortSignal?:AbortSignal}>;
export type WalletAuthClient=Readonly<{
 challenge:(wallet:string,options?:WalletAuthRequestOptions)=>Promise<AuthChallengeResponse>;
 verify:(request:AuthVerifyRequest,options?:WalletAuthRequestOptions)=>Promise<AuthVerifyResponse>;
 logout:(token:string,options?:WalletAuthRequestOptions)=>Promise<AuthLogoutResponse>;
}>;
const U64_MAX=18446744073709551615n,MAX_BYTES=16384,AUDIENCE='flashpoint-local-wallet-auth-v1';
const encoder=new TextEncoder();
function refuse():never{throw Error('Wallet auth refused');}
function canonicalKey(value:string):string{
 const key=address(value);
 if(getAddressDecoder().decode(getAddressEncoder().encode(key))!==value)refuse();
 return value;
}
function u64(value:unknown):bigint{
 if(typeof value!=='bigint'||value<0n||value>U64_MAX)refuse();
 return value;
}
function decimal(value:string):bigint{
 if(typeof value!=='string'||!/^(0|[1-9][0-9]*)$/.test(value)||value.length>20)refuse();
 return u64(BigInt(value));
}
function add(value:bigint,delta:bigint):bigint{return u64(value+delta);}
function scopes(resources:readonly string[]){
 if(resources.length!==3||resources[0]!=='profile'||resources[1]!=='privacy'||resources[2]!=='x')refuse();
}
function base64(value:string,max:number,exact?:number):Uint8Array{
 if(typeof value!=='string'||value.length>4*Math.ceil(max/3)||!/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(value))refuse();
 const binary=atob(value);
 if(binary.length>max||(exact!==undefined&&binary.length!==exact)||btoa(binary)!==value)refuse();
 return Uint8Array.from(binary,c=>c.charCodeAt(0));
}
function tokenBytes(token:string):Uint8Array{
 if(typeof token!=='string'||!/^[A-Za-z0-9_-]{43}$/.test(token))refuse();
 const bytes=base64(token.replaceAll('-','+').replaceAll('_','/')+'=',32,32);
 if(btoa(String.fromCharCode(...bytes)).replaceAll('+','-').replaceAll('/','_').replace(/=+$/,'')!==token)refuse();
 return bytes;
}
function ownData(value:unknown,keys:readonly string[]){
 if(!value||typeof value!=='object'||Object.getPrototypeOf(value)!==Object.prototype||Reflect.ownKeys(value).length!==keys.length)refuse();
 const descriptors=Object.getOwnPropertyDescriptors(value);
 if(keys.some(key=>!descriptors[key]?.enumerable||!('value' in descriptors[key]!)))refuse();
}

/** Trusted literal policy is captured once; server echoes never choose identity or origin. */
export function createWalletAuthClient(endpoint:string,policy:WalletAuthPolicy,options:WalletAuthClientOptions={}):WalletAuthClient{
 try{
  const publicMode=!!policy&&typeof policy==='object'&&Object.getOwnPropertyDescriptor(policy,'mode')?.value==='public-behind-edge';
  ownData(policy,publicMode?['mode','origin','domain','audience','genesis','program','now']:['origin','genesis','program','now']);
  const url=publicMode?publicApiEndpoint(endpoint):readEndpoint(endpoint);
  const origin=publicMode?publicApiEndpoint(policy.origin):readEndpoint(policy.origin),domain=origin.slice(publicMode?'https://'.length:'http://'.length),genesis=canonicalKey(policy.genesis),program=canonicalKey(policy.program),clock=policy.now;
  const audience=publicMode?'flashpoint-public-wallet-auth-v1':AUDIENCE;
  if(publicMode&&(!('mode' in policy)||policy.domain!==domain||policy.audience!==audience))refuse();
  if(typeof clock!=='function')refuse();
  const now=()=>u64(clock());now();
  const fetcher=options.fetch===undefined?globalThis.fetch:options.fetch,timeoutMs=options.timeoutMs??30000;
  if(typeof fetcher!=='function'||!Number.isSafeInteger(timeoutMs)||timeoutMs<1||timeoutMs>60000)refuse();
  const canonicalMessage=(wallet:string,nonce:string,issued:string,expires:string)=>
   `Flashpoint ${publicMode?'public':'local'} wallet authentication v1\nDomain: ${domain}\nAudience: ${audience}\nOrigin: ${origin}\nGenesis: ${genesis}\nProgram: ${program}\nWallet: ${wallet}\nNonce: ${nonce}\nIssued-At: ${issued}\nExpires-At: ${expires}\nResources: profile privacy x\n${publicMode?'This signature authorizes profile access, not spending, withdrawal or lifecycle operations.':'This signature authorizes local profile access, not spending or withdrawal.'}\n`;
  const validateMessage=(message:string,wallet:string,nonce:string,issued:string,expires:string)=>{
   const bytes=encoder.encode(message);
   if(bytes.length>4096||!/^[\x20-\x7e\n]+$/.test(message)||message!==canonicalMessage(wallet,nonce,issued,expires))refuse();
   const issuedAt=decimal(issued),expiresAt=decimal(expires),current=now();
   if(expiresAt!==add(issuedAt,300n)||current>=expiresAt||issuedAt>add(current,30n))refuse();
  };
  const validateChallenge=(raw:unknown,wallet:string):AuthChallengeResponse=>{
   const value=AuthChallengeResponseSchema.parse(raw);
   canonicalKey(value.wallet);canonicalKey(value.genesis);canonicalKey(value.program);scopes(value.resources);
   if(value.wallet!==wallet||value.domain!==domain||value.audience!==audience||value.origin!==origin||value.genesis!==genesis||value.program!==program)refuse();
   validateMessage(value.message,wallet,value.challenge_id,value.issued_at,value.expires_at);
   return value;
  };
  const validateProof=(input:AuthVerifyRequest):AuthVerifyRequest=>{
   ownData(input,['challenge_id','account','signed_message','signature','signature_type']);
   const value=AuthVerifyRequestSchema.parse(input);canonicalKey(value.account);
   base64(value.signature,64,64);
   const bytes=base64(value.signed_message,4096),message=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(bytes),lines=message.split('\n');
   if(lines.length!==13||!lines[8]?.startsWith('Issued-At: ')||!lines[9]?.startsWith('Expires-At: '))refuse();
   validateMessage(message,value.account,value.challenge_id,lines[8].slice(11),lines[9].slice(12));
   return value;
  };
  const validateGrant=async(raw:unknown,wallet:string):Promise<AuthVerifyResponse>=>{
   const value=AuthVerifyResponseSchema.parse(raw);canonicalKey(value.wallet);scopes(value.resources);
   if(value.wallet!==wallet||decimal(value.session_version)===0n)refuse();
   tokenBytes(value.token);const binding=await hashBytes(encoder.encode(value.token));
   if(value.session_binding!==binding)refuse();
   const current=now(),expires=decimal(value.expires_at);
   if(expires<=current||expires>add(current,3600n))refuse();
   return value;
  };
  async function post(route:'challenge'|'verify'|'logout',body:unknown,requestOptions:WalletAuthRequestOptions={},token?:string):Promise<unknown>{
   // Fail before issuing any nonce if the current realm cannot parse exact native integers.
   parseBoundedWireJson('0');
   const text=JSON.stringify(body),bytes=encoder.encode(text);
   if(bytes.length>MAX_BYTES)refuse();
   const headers:Record<string,string>={'content-type':'application/json','accept':'application/json'};
   if(token!==undefined){tokenBytes(token);headers.authorization='Bearer '+token;}
   if(encoder.encode(Object.entries(headers).map(([key,value])=>key+': '+value+'\r\n').join('')).length>MAX_BYTES)refuse();
   const signal=requestOptions.abortSignal;signal?.throwIfAborted();
   const controller=new AbortController();let reader:ReadableStreamDefaultReader<Uint8Array>|undefined,response:Response|undefined,finished=false;
   let rejectAbort:(reason:unknown)=>void=()=>{};
   const aborted=new Promise<never>((_resolve,reject)=>{rejectAbort=reject;});
   const abort=()=>{controller.abort();rejectAbort(Error('Wallet auth refused'));void reader?.cancel().catch(()=>{});};
   signal?.addEventListener('abort',abort,{once:true});
   const timer=setTimeout(abort,timeoutMs),start=Date.now();
   try{
    return await Promise.race([aborted,(async()=>{
     controller.signal.throwIfAborted();
     response=await fetcher!(url+'/v1/auth/'+route,{method:'POST',headers,body:text,signal:controller.signal,credentials:'omit',redirect:'error',referrerPolicy:'no-referrer'});
     if(controller.signal.aborted){void response.body?.cancel().catch(()=>{});refuse();}
     if(response.status!==200||response.redirected||response.type==='opaque'||response.type==='opaqueredirect'||!response.body||!/^application\/json(?:\s*;\s*charset=utf-8)?$/i.test(response.headers.get('content-type')??'')||response.headers.has('transfer-encoding'))refuse();
     const length=response.headers.get('content-length');
     if(length!==null&&(!/^(0|[1-9][0-9]*)$/.test(length)||length.length>5||BigInt(length)>BigInt(MAX_BYTES)))refuse();
     reader=response.body.getReader();controller.signal.throwIfAborted();
     const decoder=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true});let size=0,content='';
     while(true){const chunk=await reader.read();controller.signal.throwIfAborted();if(chunk.done){finished=true;break;}size+=chunk.value.byteLength;if(size>MAX_BYTES)refuse();content+=decoder.decode(chunk.value,{stream:true});}
     content+=decoder.decode();if(length!==null&&BigInt(length)!==BigInt(size))refuse();
     const value=parseBoundedWireJson(content);controller.signal.throwIfAborted();if(Date.now()-start>=timeoutMs)refuse();return value;
    })()]);
   }finally{
    clearTimeout(timer);signal?.removeEventListener('abort',abort);
    if(reader){if(!finished)void reader.cancel().catch(()=>{});try{reader.releaseLock();}catch{/* A pending read is being canceled. */}}
    else if(response?.body)void response.body.cancel().catch(()=>{});
   }
  }
  return Object.freeze({
   async challenge(wallet:string,requestOptions?:WalletAuthRequestOptions){
    try{const body=AuthChallengeRequestSchema.parse({wallet:canonicalKey(wallet)});return validateChallenge(await post('challenge',body,requestOptions),body.wallet);}catch{refuse();}
   },
   async verify(input:AuthVerifyRequest,requestOptions?:WalletAuthRequestOptions){
    try{const body=validateProof(input);return await validateGrant(await post('verify',body,requestOptions),body.account);}catch{refuse();}
   },
   async logout(token:string,requestOptions?:WalletAuthRequestOptions){
    try{tokenBytes(token);const value=AuthLogoutResponseSchema.parse(await post('logout',AuthLogoutRequestSchema.parse({}),requestOptions,token));if(!value.logged_out)refuse();return value;}catch{refuse();}
   },
  });
 }catch{refuse();}
}
