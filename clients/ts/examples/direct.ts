/** Reusable local and configured devnet RPC ports. Importing never starts a CLI or request. */
import {address,createRpc,createSolanaRpcApi,getCompiledTransactionMessageDecoder,getCompiledTransactionMessageEncoder,getAddressEncoder,getProgramDerivedAddress,type Address,type RpcTransport,type TransactionMessageBytesBase64} from '@solana/kit';
import {getPositionSize} from '../src/generated/accounts/position.js';
import {getReferralAccrualSize} from '../src/generated/accounts/referralAccrual.js';
import {getMarketSize} from '../src/generated/accounts/market.js';
import {getActiveSlotSize} from '../src/generated/accounts/activeSlot.js';
import {getClaimCursorSize} from '../src/generated/accounts/claimCursor.js';
import {getTokenCodec} from '@solana-program/token';
import {decodeBase64,hashBytes} from '../src/transaction.js';
import {DEVNET_RPC_URL,requireDevnetProfile,type DevnetProfile} from '../src/config.js';
import {decodeAccountBase64,admitDevnetQuoteAccounts,requireDevnetQuoteAccounts,type AdmittedDevnetQuoteAccounts,type DevnetAccount} from '../src/accounts.js';

const U64_MAX=18446744073709551615n,MAX_BYTES=2*1024*1024,MAX_DEPTH=64,MAX_TOKENS=32768,MAX_MEMBERS=1024,MAX_ARRAY=4096;
const SYSTEM='11111111111111111111111111111111';
type Path=readonly (string|number)[];
type JsonRealm={parse:(text:string,reviver?:(this:unknown,key:string,value:unknown,context?:{source?:string})=>unknown)=>unknown;rawJSON?:(text:string)=>unknown};
function refuse(reason:string):never{throw Error('Local RPC rejected: '+reason);}
function u64(value:unknown):asserts value is bigint{if(typeof value!=='bigint'||value<0n||value>U64_MAX)refuse('u64 value or slot');}
function plain(value:unknown):value is Record<string,unknown>{return value!==null&&typeof value==='object'&&!Array.isArray(value)&&Object.getPrototypeOf(value)===Object.prototype;}
function fields(value:unknown,required:readonly string[],optional:readonly string[]=[]):asserts value is Record<string,unknown>{
 if(!plain(value))refuse('object shape');
 const keys=Reflect.ownKeys(value),descriptors=Object.getOwnPropertyDescriptors(value);
 if(keys.some(k=>typeof k!=='string'||(!required.includes(k)&&!optional.includes(k)))||required.some(k=>!Object.hasOwn(value,k))||Object.values(descriptors).some(d=>!d.enumerable||!('value' in d)))refuse('closed fields');
}

/** Capability evidence is about this realm, never an RPC/server/runtime proof. */
function losslessRealm(){
 const realm=JSON as unknown as JsonRealm,parse=realm.parse,rawJSON=realm.rawJSON;
 if(typeof rawJSON!=='function')refuse('lossless JSON capability');
 let source:string|undefined;
 try{
  const value=parse('18446744073709551615',function(_key,value,context){source=context?.source;return typeof value==='number'&&context?.source?BigInt(context.source):value;});
  if(source!==U64_MAX.toString()||value!==U64_MAX||JSON.stringify({n:rawJSON(U64_MAX.toString())})!=='{"n":18446744073709551615}')refuse('lossless JSON capability');
 }catch{refuse('lossless JSON capability');}
 return {parse,rawJSON};
}
function literalEndpoint(endpoint:string){
 if(typeof endpoint!=='string'||!/^https?:\/\/(?:127\.0\.0\.1|\[::1\]):[1-9][0-9]{0,4}\/?$/.test(endpoint))refuse('literal loopback URL');
 const url=new URL(endpoint),port=Number(url.port);
 // URL drops default ports; the literal spelling is validated independently.
 const writtenPort=Number(endpoint.match(/:([0-9]+)\/?$/)![1]);
 if(writtenPort>65535||(port&&port!==writtenPort))refuse('loopback port');
 return endpoint;
}
function isUiAmount(path:Path,method:string){
 if(path.at(-1)!=='uiAmount')return false;
 // Parsed SPL inner-instruction amounts are display metadata, never money authority.
 if(method==='simulateTransaction'&&path.length===10&&path[0]==='result'&&path[1]==='value'&&path[2]==='innerInstructions'&&typeof path[3]==='number'&&path[4]==='instructions'&&typeof path[5]==='number'&&path[6]==='parsed'&&path[7]==='info'&&path[8]==='tokenAmount')return true;
 const joined=path.map(p=>typeof p==='number'?'*':p).join('.');
 if(['getTokenAccountBalance','getTokenSupply','getTokenLargestAccounts'].includes(method)&&/^result\.value(?:\.\*)?\.uiAmount$/.test(joined))return true;
 return /(?:preTokenBalances|postTokenBalances)\.\*\.uiTokenAmount\.uiAmount$/.test(joined)||/data\.parsed\.info\.(?:tokenAmount|rentExemptReserve|delegatedAmount)\.uiAmount$/.test(joined);
}
/** Bound fields that Kit intentionally downcasts; validation precedes that transformation. */
function nativeSmallInteger(path:Path,value:bigint){
 const key=path.at(-1),parent=path.at(-2),names=['accountIndex','programIdIndex','index','numReadonlySignedAccounts','numReadonlyUnsignedAccounts','numRequiredSignatures','numRequiredSigners','numValidSigners','lastExtendedSlotStartIndex','decimals'];
 let max:bigint|undefined;
 if(typeof key==='string'&&names.includes(key))max=255n;
 if(typeof key==='number'&&['accounts','writableIndexes','readonlyIndexes'].includes(String(parent)))max=255n;
 if(key==='version')max=0n;
 if(key==='stackHeight')max=64n;
 if(key==='commission'||key==='burnPercent')max=100n;
 if(key==='shredVersion'||key==='samplePeriodSecs')max=65535n;
 if(typeof key==='string'&&['transactionIndex','featureSet','feature-set','loadedAccountsDataSize','computeUnitLimit','heapSize','loadedAccountsDataSizeLimit','transferFeeBasisPoints','blockRevenueCommissionBps','inflationRewardsCommissionBps','confirmationCount','latency','Custom'].includes(key))max=4294967295n;
 if(parent==='InstructionError'&&key===0)max=255n;
 if(max!==undefined&&value>max)refuse('native numeric downcast bound');
}
function numericToken(source:string,path:Path,method:string){
 if(method&&path.length===2&&path[0]==='error'&&path[1]==='code'){
  if(!/^(?:0|-?[1-9][0-9]*)$/.test(source))refuse('signed RPC error code grammar');
  const code=BigInt(source);if(code< -2147483648n||code>2147483647n)refuse('signed RPC error code bound');return;
 }
 if(method&&isUiAmount(path,method)){if(!Number.isFinite(Number(source)))refuse('nonfinite uiAmount');return;}
 if(!/^(?:0|[1-9][0-9]*)$/.test(source)||source.length>20)refuse('unsigned native integer grammar');
 const value=BigInt(source);u64(value);if(method)nativeSmallInteger(path,value);
}

/** A bounded structural scan decodes keys without using JSON.parse or allocating a tree. */
function scanJson(text:string,method:string){
 let i=0,tokens=0;
 const token=()=>{if(++tokens>MAX_TOKENS)refuse('JSON token bound');};
 const whitespace=()=>{while(i<text.length&&/[\x20\x09\x0a\x0d]/.test(text[i]!))i++;};
 const string=()=>{
  token();if(text[i++]!=='"')refuse('JSON string');let decoded='';
  while(i<text.length){
   const c=text[i++]!;if(c==='"')return decoded;
   if(c==='\\'){
    const escape=text[i++]!;
    if(escape==='u'){const hex=text.slice(i,i+4);if(!/^[0-9a-fA-F]{4}$/.test(hex))refuse('Unicode escape');decoded+=String.fromCharCode(Number.parseInt(hex,16));i+=4;}
    else{const escapes:Record<string,string>={'"':'"','\\':'\\','/':'/','b':'\b','f':'\f','n':'\n','r':'\r','t':'\t'};if(!Object.hasOwn(escapes,escape))refuse('JSON escape');decoded+=escapes[escape];}
   }else{if(c.charCodeAt(0)<32)refuse('JSON control character');decoded+=c;}
  }
  return refuse('unterminated JSON string');
 };
 const value=(path:Path,depth:number):void=>{
  if(depth>MAX_DEPTH)refuse('JSON depth bound');whitespace();const c=text[i];
  if(c==='"'){string();return;}token();
  if(c==='{'){
   i++;whitespace();const keys=new Set<string>();if(text[i]==='}'){i++;return;}
   while(true){whitespace();const key=string();if(keys.has(key))refuse('decoded duplicate JSON key');keys.add(key);if(keys.size>MAX_MEMBERS)refuse('JSON member bound');whitespace();if(text[i++]!==':')refuse('JSON colon');value([...path,key],depth+1);whitespace();const separator=text[i++];if(separator==='}')return;if(separator!==',')refuse('JSON object framing');}
  }
  if(c==='['){
   i++;whitespace();if(text[i]===']'){i++;return;}let count=0;
   while(true){if(count>=MAX_ARRAY)refuse('JSON array bound');value([...path,count++],depth+1);whitespace();const separator=text[i++];if(separator===']')return;if(separator!==',')refuse('JSON array framing');}
  }
  for(const literal of ['true','false','null'])if(text.startsWith(literal,i)){i+=literal.length;return;}
  const numeric=/^-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?/.exec(text.slice(i))?.[0];
  if(!numeric)refuse('JSON value');numericToken(numeric,path,method);i+=numeric.length;
 };
 value([],0);whitespace();if(i!==text.length)refuse('JSON trailing bytes');
}
/** Shared wire scanner: versions stay Numbers; unsafe unsigned integers stay exact. */
export function parseBoundedWireJson(text:string):unknown{
 const {parse}=losslessRealm();
 if(typeof text!=='string'||new TextEncoder().encode(text).length>MAX_BYTES)refuse('wire 2MiB bound');
 scanJson(text,'');
 return parse(text,function(_key,value,context){
  if(typeof value!=='number')return value;
  if(typeof context?.source!=='string')refuse('lossless reviver context');
  const integer=BigInt(context.source);
  return integer<=BigInt(Number.MAX_SAFE_INTEGER)?Number(integer):integer;
 });
}
function validateRequestTree(value:unknown,depth=0,state={tokens:0,characters:0},ancestors=new Set<object>()):void{
 if(depth>MAX_DEPTH||++state.tokens>MAX_TOKENS)refuse('request structure bound');
 if(typeof value==='bigint'){u64(value);return;}
 if(typeof value==='number'){if(!Number.isSafeInteger(value)||value<0||Object.is(value,-0))refuse('unsafe request number');return;}
 if(typeof value==='string'){state.characters+=value.length;if(state.characters>MAX_BYTES)refuse('request string bound');return;}
 if(value===null||typeof value==='boolean')return;
 if(typeof value!=='object'||ancestors.has(value))refuse('request JSON value or cycle');
 ancestors.add(value);
 if(Array.isArray(value)){
  if(value.length>MAX_ARRAY||Reflect.ownKeys(value).length!==value.length+1)refuse('request array bound or sparse fields');
  if(Object.entries(Object.getOwnPropertyDescriptors(value)).some(([key,d])=>key!=='length'&&(!d.enumerable||!('value' in d))))refuse('request array fields');
  for(const element of value)validateRequestTree(element,depth+1,state,ancestors);
 }else{
  if(!plain(value))refuse('request plain object');const descriptors=Object.getOwnPropertyDescriptors(value),keys=Reflect.ownKeys(value);
  if(keys.length>MAX_MEMBERS||keys.some(key=>typeof key!=='string')||Object.values(descriptors).some(d=>!d.enumerable||!('value' in d)))refuse('request fields');
  for(const [key,descriptor] of Object.entries(descriptors)){state.characters+=key.length;if(state.characters>MAX_BYTES)refuse('request key bound');validateRequestTree(descriptor.value,depth+1,state,ancestors);}
 }
 ancestors.delete(value);
}

export type LoopbackRpcOptions=Readonly<{fetch?:typeof fetch;timeoutMs?:number}>;
/** One lossless bounded transport owner; public constructors admit their endpoint first. */
function createLosslessTransport(url:string,options:LoopbackRpcOptions):RpcTransport{
 const {parse,rawJSON}=losslessRealm(),fetcher=options.fetch??globalThis.fetch,timeoutMs=options.timeoutMs??30000;
 if(typeof fetcher!=='function'||!Number.isSafeInteger(timeoutMs)||timeoutMs<1||timeoutMs>60000)refuse('fetch or deadline config');
 return async<TResponse>({payload,signal}:Parameters<RpcTransport>[0])=>{
  const start=Date.now();signal?.throwIfAborted();fields(payload,['jsonrpc','id','method','params']);
  if(payload.jsonrpc!=='2.0'||typeof payload.id!=='string'||!payload.id.length||payload.id.length>128||typeof payload.method!=='string'||!payload.method.length||payload.method.length>128||!Array.isArray(payload.params))refuse('JSON RPC request');
  const id=payload.id,method=payload.method;validateRequestTree(payload);
  const body=JSON.stringify(payload,(_key,value:unknown)=>typeof value==='bigint'?rawJSON(value.toString()):value);
  if(new TextEncoder().encode(body).length>MAX_BYTES)refuse('request 2MiB bound');scanJson(body,method);
  const controller=new AbortController();let reader:ReadableStreamDefaultReader<Uint8Array>|undefined,finished=false;
  let rejectAbort:(reason:unknown)=>void=()=>{};
  const aborted=new Promise<never>((_resolve,reject)=>{rejectAbort=reject;});
  const abort=(reason:unknown)=>{controller.abort(reason);rejectAbort(reason);void reader?.cancel().catch(()=>{});};
  const callerAbort=()=>abort(signal?.reason??Error('RPC caller abort'));
  signal?.addEventListener('abort',callerAbort,{once:true});
  const timer=setTimeout(()=>abort(Error('RPC overall deadline exceeded')),Math.max(0,timeoutMs-(Date.now()-start)));
  try{
   return await Promise.race([aborted,(async()=>{
    controller.signal.throwIfAborted();if(Date.now()-start>=timeoutMs)refuse('overall deadline');
    const response=await fetcher(url,{method:'POST',headers:{'content-type':'application/json','accept':'application/json'},body,signal:controller.signal,redirect:'error',credentials:'omit',referrerPolicy:'no-referrer'});
    if(!response.ok||response.redirected)refuse('HTTP status or redirect');
    const length=response.headers.get('content-length');if(length!==null&&(!/^(0|[1-9][0-9]*)$/.test(length)||BigInt(length)>BigInt(MAX_BYTES)))refuse('response length');
    if(!response.body)refuse('missing response body');reader=response.body.getReader();controller.signal.throwIfAborted();
    const decoder=new TextDecoder('utf-8',{fatal:true});let bytes=0,text='';
    while(true){const chunk=await reader.read();controller.signal.throwIfAborted();if(chunk.done){finished=true;break;}bytes+=chunk.value.byteLength;if(bytes>MAX_BYTES)refuse('response stream 2MiB bound');text+=decoder.decode(chunk.value,{stream:true});}
    text+=decoder.decode();scanJson(text,method);
    const decoded=parse(text,function(_key,value,context){
     if(typeof value!=='number')return value;
     if(typeof context?.source!=='string')refuse('lossless reviver context');
     return /^(?:0|[1-9][0-9]*)$/.test(context.source)?BigInt(context.source):value;
    });
    fields(decoded,['jsonrpc','id'],['result','error']);
    if(decoded.jsonrpc!=='2.0'||decoded.id!==id||typeof decoded.id!=='string'||Object.hasOwn(decoded,'result')===Object.hasOwn(decoded,'error'))refuse('JSON RPC response identity or envelope');
    if(Object.hasOwn(decoded,'error')){fields(decoded.error,['code','message'],['data']);if(typeof decoded.error.message!=='string'||!['number','bigint'].includes(typeof decoded.error.code))refuse('RPC error shape');decoded.error.code=Number(decoded.error.code);}
    controller.signal.throwIfAborted();if(Date.now()-start>=timeoutMs)refuse('overall deadline');
    // The API, not this transport, owns result extraction, Solana errors and numeric downcasts.
    return decoded as TResponse;
   })()]);
  }finally{
   clearTimeout(timer);signal?.removeEventListener('abort',callerAbort);
   if(reader){if(!finished)void reader.cancel().catch(()=>{});try{reader.releaseLock();}catch{/* A pending read is being canceled. */}}
  }
 };
}
/** Literal URL, lossless native integers, bounded request/response, and one overall deadline. */
export function createLosslessLoopbackTransport(endpoint:string,options:LoopbackRpcOptions={}):RpcTransport{
 return createLosslessTransport(literalEndpoint(endpoint),options);
}
export type DevnetRpcOptions=LoopbackRpcOptions;
/** Retained expected pins select the fixed URL; they are not chain or historical-bank proof. */
export function createLosslessDevnetTransport(profile:DevnetProfile,options:DevnetRpcOptions={}):RpcTransport{
 const selected=requireDevnetProfile(profile);
 if(selected.rpcUrl!==DEVNET_RPC_URL)refuse('configured devnet endpoint');
 return createLosslessTransport(DEVNET_RPC_URL,options);
}
/** The fixed public devnet URL without a market profile, for programs that have no DevnetProfile
 * (FP-065 Battle): the caller pins the cluster by its genesis hash and admits its own program.
 * Market callers keep createDevnetRpc. */
export function createLosslessFixedDevnetTransport(options:DevnetRpcOptions={}):RpcTransport{
 return createLosslessTransport(DEVNET_RPC_URL,options);
}
const HTTPS_HOST=/^(?=.{1,253}$)(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z](?:[a-z0-9-]{0,61}[a-z0-9])?$/;
/** An https URL of a host name: printable ASCII, no userinfo, no fragment, no IP literal, no
 * localhost. It may carry a secret (an API key in its query): no refusal names it. */
function httpsEndpoint(endpoint:string){
 if(typeof endpoint!=='string'||endpoint.length>2048||!/^[\x21-\x7e]+$/.test(endpoint)||endpoint.includes('#'))refuse('https endpoint');
 let url:URL;
 // A URL parse error carries its input: never let it out.
 try{url=new URL(endpoint);}catch{refuse('https endpoint');}
 if(url.protocol!=='https:')refuse('https endpoint');
 if(url.username!==''||url.password!=='')refuse('https endpoint');
 if(!HTTPS_HOST.test(url.hostname)||url.hostname.endsWith('.localhost'))refuse('https endpoint');
 return endpoint;
}
/** The same transport at an https RPC of the caller's choosing, for programs without a market
 * profile (FP-065 Battle: the operator's own devnet RPC): the caller pins the cluster by its
 * genesis hash and admits its own program. */
export function createLosslessHttpsTransport(endpoint:string,options:DevnetRpcOptions={}):RpcTransport{
 return createLosslessTransport(httpsEndpoint(endpoint),options);
}
export function createLoopbackRpc(endpoint:string,options:LoopbackRpcOptions={}){
 // DEFAULT_RPC_CONFIG rejects MAX_U64 before transport; this retains the installed native API.
 return createRpc({api:createSolanaRpcApi({defaultCommitment:'finalized'}),transport:createLosslessLoopbackTransport(endpoint,options)});
}
export type LoopbackRpc=ReturnType<typeof createLoopbackRpc>;
export type DevnetRpc=LoopbackRpc&Readonly<{configuredProfile:DevnetProfile}>;
/** Native RPC methods plus the exact data property consumed by OperationRpcPort adapters. */
export function createDevnetRpc(profile:DevnetProfile,options:DevnetRpcOptions={}):DevnetRpc{
 const selected=requireDevnetProfile(profile);
 const rpc=createRpc({api:createSolanaRpcApi({defaultCommitment:'finalized'}),transport:createLosslessDevnetTransport(selected,options)});
 // Kit's RPC proxy forbids own properties; retain its methods through a frozen holder.
 const configured=Object.create(rpc);
 Object.defineProperty(configured,'configuredProfile',{value:selected,enumerable:true});
 return Object.freeze(configured) as DevnetRpc;
}
export type DevnetDebitBinding=Readonly<{profile:DevnetProfile;quoteAccounts:AdmittedDevnetQuoteAccounts}>;
export type NativeRentTarget=Readonly<{kind:'position'|'referralAccrual'|'market'|'activeSlot'|'marketVault'|'claimCursor';address:string;payer:string;space:number}>;
export type NativeDebitRequest=Readonly<{messageBase64:string;messageSha256:string;payer:string;genesis:string;minContextSlot:bigint;rentAccounts:readonly NativeRentTarget[]}>;
export type NativeRentProof=NativeRentTarget&{exists:boolean;owner:string|null;executable:boolean;dataLength:number;lamports:bigint;rentMinimum:bigint|null};
export type NativeDebitProof={messageSha256:string;payer:string;genesis:string;fee:{contextSlot:bigint;value:bigint|null};accounts:{contextSlot:bigint;payerLamports:bigint|null;rentAccounts:NativeRentProof[]}};
const rentTargetSizes={position:getPositionSize(),referralAccrual:getReferralAccrualSize(),market:getMarketSize(),activeSlot:getActiveSlotSize(),marketVault:getTokenCodec().fixedSize,claimCursor:getClaimCursorSize()};
function contextSlot(value:unknown,min:bigint){if(!plain(value)||!plain(value.context))refuse('native context');const slot=value.context.slot;u64(slot);if(slot<min)refuse('native context regression');return slot;}
function nullableU64(value:unknown):bigint|null{if(value===null)return null;u64(value);return value;}
function accountView(value:unknown,captureData=false){
 if(value===null)return null;
 if(!plain(value)||typeof value.owner!=='string'||typeof value.executable!=='boolean'||!Array.isArray(value.data)||value.data.length!==2||value.data[1]!=='base64'||typeof value.data[0]!=='string')refuse('native account shape');
 address(value.owner);u64(value.lamports);u64(value.rentEpoch);
 const encoded=value.data[0];let data:Uint8Array|undefined,dataLength:number;
 if(captureData){data=decodeAccountBase64(encoded);dataLength=data.length;}
 else{
  if(encoded.length>MAX_BYTES||!/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(encoded))refuse('native account base64');
  const binary=atob(encoded);if(btoa(binary)!==encoded)refuse('native account canonical base64');dataLength=binary.length;
 }
 if(value.space!==undefined&&(typeof value.space!=='bigint'||value.space!==BigInt(dataLength)))refuse('native account data length');
 return {owner:value.owner,executable:value.executable,dataLength,lamports:value.lamports,...(captureData?{data}: {})};
}
/** Observe native costs. Existing purchase-admission remains the cost/admission decision owner. */
export async function getMandatoryDebits(rpc:LoopbackRpc,input:NativeDebitRequest,options:Readonly<{abortSignal?:AbortSignal;onGenesisUnavailable?:()=>void;quoteCommitment?:'confirmed'}>={},binding?:DevnetDebitBinding):Promise<NativeDebitProof>{
 let bound:Readonly<{profile:DevnetProfile;quoteAccounts:AdmittedDevnetQuoteAccounts;slot:number}>|undefined;
 // Only data descriptors route identities; no caller input/options/getter is read first.
 if(binding!==undefined){
  if(binding===null||typeof binding!=='object')refuse('confirmed devnet binding');
  const descriptors=Object.getOwnPropertyDescriptors(binding);
  const selected=requireDevnetProfile(descriptors.profile?.value);
  const original=requireDevnetQuoteAccounts(descriptors.quoteAccounts?.value,selected,0);
  fields(binding,['profile','quoteAccounts']);
  bound=Object.freeze({profile:selected,quoteAccounts:original,slot:original.contextSlot});
 }
 let bankConfig:DevnetAccount|undefined,bankMint:DevnetAccount|undefined;
 function recheckBinding(){
  if(!bound)return;
  requireDevnetProfile(bound.profile);
  // An original quote remains bound at its own slot, never a later fee/bank floor.
  requireDevnetQuoteAccounts(bound.quoteAccounts,bound.profile,bound.slot,bankConfig,bankMint);
  const descriptors=Object.getOwnPropertyDescriptors(binding!);
  if(descriptors.profile?.value!==bound.profile||descriptors.quoteAccounts?.value!==bound.quoteAccounts)refuse('confirmed devnet binding epoch changed');
  fields(binding,['profile','quoteAccounts']);
  const configured=Object.getOwnPropertyDescriptor(rpc,'configuredProfile');
  if(!configured||!('value' in configured)||configured.value!==bound.profile)refuse('configured devnet RPC profile');
 }
 recheckBinding();
 fields(options,[],['abortSignal','onGenesisUnavailable','quoteCommitment']);
 if(options.quoteCommitment!==undefined&&options.quoteCommitment!=='confirmed')refuse('quote commitment');
 const commitment=options.quoteCommitment??'finalized';
 if(bound&&commitment!=='confirmed')refuse('confirmed devnet quote commitment');
 const {abortSignal,onGenesisUnavailable}=options;
 if(onGenesisUnavailable!==undefined&&typeof onGenesisUnavailable!=='function')refuse('native genesis callback');
 const transportOptions={abortSignal};
 fields(input,['messageBase64','messageSha256','payer','genesis','minContextSlot','rentAccounts']);
 if(typeof input.messageBase64!=='string'||typeof input.messageSha256!=='string'||!/^[a-f0-9]{64}$/.test(input.messageSha256)||typeof input.payer!=='string'||typeof input.genesis!=='string'||!Array.isArray(input.rentAccounts)||input.rentAccounts.length>3)refuse('native debit request');
 address(input.payer);address(input.genesis);u64(input.minContextSlot);
 if(bound&&input.genesis!==bound.profile.expectedGenesisHash)refuse('native genesis binding');
 const kinds=new Set<string>(),addresses=new Set<string>([input.payer]);
 const targets=input.rentAccounts.map(target=>{
  fields(target,['kind','address','payer','space']);
  if(typeof target.kind!=='string'||!Object.hasOwn(rentTargetSizes,target.kind)||typeof target.address!=='string'||target.payer!==input.payer||target.space!==rentTargetSizes[target.kind as NativeRentTarget['kind']]||kinds.has(target.kind)||addresses.has(target.address))refuse('exact generated rent footprint');
  address(target.address);kinds.add(target.kind);addresses.add(target.address);
  return Object.freeze({kind:target.kind as NativeRentTarget['kind'],address:target.address,payer:input.payer,space:target.space as number});
 });
 // Capture caller-owned metadata before the first await.
 const request={messageBase64:input.messageBase64,messageSha256:input.messageSha256,payer:input.payer,genesis:input.genesis,minContextSlot:input.minContextSlot,rentAccounts:targets};
 const message=decodeBase64(request.messageBase64),compiled=getCompiledTransactionMessageDecoder().decode(message),roundtrip=getCompiledTransactionMessageEncoder().encode(compiled);
 if(compiled.staticAccounts[0]!==request.payer||compiled.header.numSignerAccounts<1||compiled.version!==0&&compiled.version!=='legacy'||compiled.version===0&&compiled.addressTableLookups?.length||roundtrip.length!==message.length||roundtrip.some((byte,i)=>byte!==message[i]))refuse('native final message binding');
 const messageSha256=await hashBytes(message);recheckBinding();
 if(messageSha256!==request.messageSha256)refuse('native final message hash');
 const commonAddresses:Address[]=[];
 if(bound){
  const [programData]=await getProgramDerivedAddress({programAddress:address('BPFLoaderUpgradeab1e11111111111111111111111'),seeds:[getAddressEncoder().encode(address(bound.profile.programAddress))]});recheckBinding();
  commonAddresses.push(address(bound.profile.programAddress),programData,address(bound.profile.configAddress),address(bound.profile.mintAddress),address(bound.profile.referralVault));
  if(new Set([...commonAddresses,...addresses]).size!==commonAddresses.length+addresses.size)refuse('confirmed devnet bank duplicate address');
 }
 const minimum=bound&&BigInt(bound.slot)>request.minContextSlot?BigInt(bound.slot):request.minContextSlot;
 async function observeGenesis(){
  // An unreceived reply rejects only this read; a received genesis that differs notifies the profile owner.
  const observed=await rpc.getGenesisHash().send(transportOptions);
  try{if(observed!==request.genesis)refuse('native genesis changed');return observed;}
  catch(error){try{onGenesisUnavailable?.();}catch{/* Notification never replaces native refusal. */}throw error;}
 }
 const genesis=await observeGenesis();recheckBinding();
 const fee=await rpc.getFeeForMessage(request.messageBase64 as TransactionMessageBytesBase64,{commitment,minContextSlot:minimum}).send(transportOptions);recheckBinding();
 const feeSlot=contextSlot(fee,minimum),feeValue=nullableU64(fee.value);
 const accounts=await rpc.getMultipleAccounts([...commonAddresses,address(request.payer),...targets.map(target=>address(target.address))],{commitment,encoding:'base64',minContextSlot:feeSlot}).send(transportOptions);recheckBinding();
 const accountsSlot=contextSlot(accounts,feeSlot),offset=commonAddresses.length;
 if(!Array.isArray(accounts.value)||accounts.value.length!==offset+targets.length+1)refuse('native account identity/order count');
 if(bound){
  if(accountsSlot>BigInt(Number.MAX_SAFE_INTEGER))refuse('confirmed devnet bank context slot');
  const common=commonAddresses.map((key,index)=>{
   const row=accountView(accounts.value[index],true);
   if(!row||!row.data)refuse('confirmed devnet common account');
   return {address:key,owner:address(row.owner),data:row.data,executable:row.executable,lamports:row.lamports};
  });
  const [program,programData,config,mint,referralVault]=common;
  if(!program||!programData||!config||!mint||!referralVault)refuse('confirmed devnet common account');
  if(programData.data.length<12)refuse('confirmed devnet ProgramData size');
  bankConfig=config;bankMint=mint;
  const deploymentSlot=new DataView(programData.data.buffer,programData.data.byteOffset,programData.data.byteLength).getBigUint64(4,true);
  const fresh=await admitDevnetQuoteAccounts(bound.profile,{commitment:'confirmed',contextSlot:Number(accountsSlot),genesisHash:genesis,abiSha256:bound.profile.abiSha256,deploymentSlot,program,programData,config,mint,referralVault});recheckBinding();
  requireDevnetQuoteAccounts(fresh,bound.profile,Number(accountsSlot),config,mint);
 }
 const payer=accountView(accounts.value[offset]);if(payer&&(payer.owner!==SYSTEM||payer.executable||payer.dataLength!==0))refuse('native fee payer account');
 const observations=targets.map((target,i)=>({target,account:accountView(accounts.value[offset+i+1])}));
 const rentAccounts:NativeRentProof[]=[];
 for(const {target,account} of observations){
  // This bare native result carries no context slot. Do not manufacture one.
  const observedRent=await rpc.getMinimumBalanceForRentExemption(BigInt(target.space),{commitment}).send(transportOptions);recheckBinding();
  const rentMinimum=nullableU64(observedRent);
  rentAccounts.push({...target,exists:account!==null,owner:account?.owner??null,executable:account?.executable??false,dataLength:account?.dataLength??0,lamports:account?.lamports??0n,rentMinimum});
 }
 await observeGenesis();recheckBinding();
 return {messageSha256:request.messageSha256,payer:request.payer,genesis,fee:{contextSlot:feeSlot,value:feeValue},accounts:{contextSlot:accountsSlot,payerLamports:payer?.lamports??null,rentAccounts}};
}
