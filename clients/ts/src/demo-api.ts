/** Public reconstruction controls. The server's durable Store owns once/CAS;
 * these handles bind a caller's review to captured public pins only. Current
 * account/source admission and native wallet transaction builders remain separate.
 */
import {address,signature as parseSignature,getCompiledTransactionMessageDecoder,getU32Decoder,getU64Decoder} from '@solana/kit';
import {
 AuthVerifyResponseSchema,DemoCatalogSchema,DemoRunStateSchema,DemoSourceObservationSchema,PublicUserPreparationSchema,DemoBuyQuoteBundleSchema,DemoClaimQuoteBundleSchema,
 DemoStartRequestSchema,DemoAdvanceRequestSchema,
 DemoPrepareIntentRequestSchema,DemoLifecyclePreparationSchema,DemoLifecycleStatusSchema,DemoSubmitIntentRequestSchema,
 type AuthVerifyResponse,type DemoCatalog,type DemoRunState,type DemoSourceObservation,type PublicUserPreparation,type DemoBuyQuoteBundle,type DemoClaimQuoteBundle,
 type DemoStartRequest,type DemoAdvanceRequest,type DemoLifecycleIntent,
 type DemoPrepareIntentRequest,type DemoLifecyclePreparation,type DemoLifecycleStatus,
} from './generated/api/index.js';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS} from './generated/programs/index.js';
import {resolveApiEndpoint,verifyNativeTerms,type ApiEndpoint,type NativeTermsInput} from './read-api.js';
import {requestApiJson,validateApiRequestOptions,type SocialRequestOptions} from './social-api.js';
import {decodeBase64,hashBytes,snapshotLifecycleBinding,validateSignedPacketStructure,verifyPersistedPacket,type LifecyclePacketBinding,type SignedPacket} from './transaction.js';
import {requireLifecycleProfile,type DevnetProfileInput,type LocalRehearsalProfileInput,type LifecycleProfile} from './config.js';

export type DemoSession=AuthVerifyResponse & Readonly<{genesis:string;program:string}>;
export type DemoApiBinding=Readonly<{
 genesis:string;program:string;profileDigest:string;operatorWallet:string;
 roles:DevnetProfileInput['roles'];
}>;
export type DemoApiOptions=Readonly<{fetch?:typeof fetch;now?:()=>number;timeoutMs?:number;currentSession?:()=>DemoSession|null}>;
export type DemoRequestOptions=Readonly<{signal?:AbortSignal}>;
export type DemoRunSelection=Readonly<{run_id:string;match_id:string;source_digest:string}>;
export type DemoIntentSelection=Readonly<{run_id:string;intent_id:string}>;
export type DemoUserPreparationSelection=DemoSourceSelection&Readonly<{kind:'buy'|'claim';wallet:string}>;
export type DemoBuyQuoteSelection=DemoSourceSelection&Readonly<{wallet:string}>;
export type DemoClaimQuoteSelection=DemoSourceSelection&Readonly<{wallet:string;native_terms:NativeTermsInput}>;
export type DemoSourceSelection=Readonly<{market_id:string;terms_hash:string;native_terms?:NativeTermsInput}>;
export type ReadonlyDeep<T>=T extends readonly (infer V)[]?readonly ReadonlyDeep<V>[]:T extends object?{readonly [K in keyof T]:ReadonlyDeep<T[K]>}:T;
type Immutable<T>=ReadonlyDeep<T>;
declare const checkedPreparation:unique symbol;
/** Only a checked prepare response grants this handle. Tracking DTOs and copies do not. */
export type DemoLifecyclePreparationHandle=Immutable<DemoLifecyclePreparation>&Readonly<{[checkedPreparation]:true}>;
const checkedPreparations=new WeakMap<object,LifecyclePacketBinding>();
/** Re-capture the complete profile and original pins through the sole packet validator. */
export function snapshotDemoLifecycleBinding(handle:DemoLifecyclePreparationHandle):LifecyclePacketBinding{
 try{const value=checkedPreparations.get(handle);if(!value)refuse();return snapshotLifecycleBinding(value);}catch{refuse();}
}
/** Native build metadata is exposed only from the checked, immutable handle. */
export function snapshotDemoLifecyclePreparation(handle:DemoLifecyclePreparationHandle):Immutable<DemoLifecyclePreparation>{
 try{if(!checkedPreparations.has(handle))refuse();return freeze(DemoLifecyclePreparationSchema.parse(handle));}catch{refuse();}
}
export type DemoApi=Readonly<{
 catalog:(options?:DemoRequestOptions)=>Promise<DemoCatalog>;
 readRun:(selection:DemoRunSelection,options?:DemoRequestOptions)=>Promise<DemoRunState>;
 /** Fresh source observation only; never grants a lifecycle preparation or signature. */
 readCurrentSource:(previous:DemoRunState,selection:DemoSourceSelection,options?:DemoRequestOptions)=>Promise<ReadonlyDeep<DemoSourceObservation>>;
 /** Public original pins only; the page independently rebuilds and simulates. */
 readUserPreparation:(bearer:string,previous:DemoRunState,selection:DemoUserPreparationSelection,options?:DemoRequestOptions)=>Promise<ReadonlyDeep<PublicUserPreparation>>;
 /** One authenticated local BUY read; all siblings share a newly admitted run. */
 readBuyQuoteBundle:(bearer:string,selection:DemoRunSelection,buy:DemoBuyQuoteSelection,options?:DemoRequestOptions)=>Promise<ReadonlyDeep<DemoBuyQuoteBundle>>;
 /** One authenticated local CLAIM read; the native terms and both siblings must agree. */
 readClaimQuoteBundle:(bearer:string,selection:DemoRunSelection,claim:DemoClaimQuoteSelection,options?:DemoRequestOptions)=>Promise<ReadonlyDeep<DemoClaimQuoteBundle>>;
 startRun:(session:DemoSession,input:DemoStartRequest,options?:DemoRequestOptions)=>Promise<DemoRunState>;
 advanceRun:(session:DemoSession,previous:DemoRunState,input:DemoAdvanceRequest,options?:DemoRequestOptions)=>Promise<DemoRunState>;
 prepareIntent:(session:DemoSession,previous:DemoRunState,intentId:string,input:DemoPrepareIntentRequest,options?:DemoRequestOptions)=>Promise<DemoLifecyclePreparationHandle>;
 readIntent:(selection:DemoIntentSelection,options?:DemoRequestOptions)=>Promise<DemoLifecycleStatus>;
 /** Anonymous observation of the exact durable signed original; grants no signing handle. */
 readPersistedIntent:(packet:SignedPacket,options?:DemoRequestOptions)=>Promise<DemoLifecycleStatus>;
 submitIntent:(session:DemoSession,preparation:DemoLifecyclePreparationHandle,packet:SignedPacket,options?:DemoRequestOptions)=>Promise<DemoLifecycleStatus>;
 /** Recovery only: checks the durable original packet against public native tracking. Never prepares or signs. */
 submitPersistedIntent:(session:DemoSession,packet:SignedPacket,options?:DemoRequestOptions)=>Promise<DemoLifecycleStatus>;
}>;
export class DemoApiError extends Error {
 readonly code:'refused'|'unknown';
 constructor(code:'refused'|'unknown'='refused'){super(code==='unknown'?'Demo API outcome unknown':'Demo API refused');this.name='DemoApiError';this.code=code;}
}
const U64_MAX=(1n<<64n)-1n,U32_MAX=(1n<<32n)-1n,zero='0'.repeat(64),encoder=new TextEncoder();
const BUY_RUN_BYTES=1024*1024,BUY_SOURCE_BYTES=64*1024,BUY_PREPARATION_BYTES=16*1024;
const sessionFields=['schema_version','token','wallet','session_binding','session_version','expires_at','resources'] as const;
function refuse():never{throw new DemoApiError();}
function fields(value:unknown,required:readonly string[],optional:readonly string[]=[]):asserts value is Record<string,unknown>{
 if(!value||typeof value!=='object'||Object.getPrototypeOf(value)!==Object.prototype)refuse();
 const descriptors=Object.getOwnPropertyDescriptors(value),keys=Reflect.ownKeys(value);
 if(keys.some(key=>typeof key!=='string'||![...required,...optional].includes(key))||required.some(key=>!Object.hasOwn(descriptors,key))||Object.values(descriptors).some(d=>!d.enumerable||!('value' in d)))refuse();
}
function key(value:unknown):string{if(typeof value!=='string')refuse();return address(value);}
function digest(value:unknown):string{if(typeof value!=='string'||!/^[0-9a-f]{64}$/.test(value)||value===zero)refuse();return value;}
function unsigned(value:unknown):string{if(typeof value!=='string'||!/^(0|[1-9][0-9]*)$/.test(value)||value.length>20||BigInt(value)>U64_MAX)refuse();return value;}
function freeze<T>(value:T):T{
 if(value!==null&&typeof value==='object'){for(const item of Object.values(value))freeze(item);Object.freeze(value);}return value;
}
/** Capture data without invoking accessors. The existing native terms verifier
 * owns the closed schema and canonical identity checks after this snapshot.
 */
function captureNativeTerms(input:unknown):NativeTermsInput{
 const literal=(value:unknown,depth=0):void=>{
  if(depth>4)refuse();
  if(value===null||['string','number','boolean'].includes(typeof value))return;
  if(!value||typeof value!=='object')refuse();
  const array=Array.isArray(value);
  if(Object.getPrototypeOf(value)!==(array?Array.prototype:Object.prototype))refuse();
  const descriptors=Object.getOwnPropertyDescriptors(value),keys=Reflect.ownKeys(descriptors);
  if(keys.length>32||keys.some(key=>typeof key!=='string'))refuse();
  if(array){
   const length=descriptors.length;
   if(!length||!('value' in length)||length.value>3||keys.length!==length.value+1)refuse();
   for(let index=0;index<length.value;index++)if(!Object.hasOwn(descriptors,String(index)))refuse();
  }
  for(const name of keys as string[]){
   if(array&&name==='length')continue;
   const descriptor=descriptors[name]!;
   if(!descriptor.enumerable||!('value' in descriptor))refuse();literal(descriptor.value,depth+1);
  }
 };
 literal(input);return freeze(structuredClone(input)) as NativeTermsInput;
}
async function guarded<T>(action:()=>Promise<T>):Promise<T>{try{return await action();}catch(error){if(error instanceof DemoApiError)throw error;refuse();}}
function date(value:string):void{
 const [year,month,day]=value.split('-').map(Number);const actual=new Date(Date.UTC(year!,month!-1,day!));
 if(year!<2026||actual.getUTCFullYear()!==year||actual.getUTCMonth()+1!==month||actual.getUTCDate()!==day)refuse();
}
function label(value:string):void{if(value.trim()!==value||!value.length||encoder.encode(value).length>161||/[\x00-\x1f\x7f-\x9f<>]/.test(value))refuse();}
function counter(value:string,add:bigint,max=U64_MAX):void{if(BigInt(value)+add>max)refuse();}
/** The action/state/counter matrix follows planner::validate_command. No pool,
 * payout, numerical domain, command ID or transaction bytes are computed here.
 */
export function validateDemoLifecycleAction(intent:DemoLifecycleIntent):void{
 const expected=intent.expected,kind=intent.action.kind,slot=BigInt(intent.basis.context_slot),k=intent.original_terms.k;
 if(expected!==null){
  if(expected.account_version!==1||expected.outcome_shares_q64.length!==k||BigInt(expected.event_seq)<BigInt(expected.lifecycle_seq)||!['open','paused'].includes(expected.status)||expected.void_reason!=='none'||expected.resolution_ref!==zero||expected.winning_shares_q64!=='0'||expected.paid_winnings_micro_usdc!=='0'||expected.paid_cashback_micro_usdc!=='0'||expected.paid_refunds_micro_usdc!=='0')refuse();
 }
 if(kind==='create_then_pause'){
  if(expected!==null||BigInt(intent.action.admission_deadline_slot)<=slot)refuse();return;
 }
 if(expected===null)refuse();
 if(kind==='pause'){
  if(expected.status!=='open')refuse();counter(expected.lifecycle_seq,1n);counter(expected.event_seq,1n);return;
 }
 if(expected.status!=='paused')refuse();
 let lifecycle=1n,event=1n,epoch=false;
 switch(kind){
  case 'fence':lifecycle=2n;event=2n;epoch=true;break;
  case 'resume':epoch=true;break;
  case 'extend_then_resume':{
   const previous=BigInt(expected.admission_deadline_slot),next=BigInt(intent.action.admission_deadline_slot);
   if(previous===0n||slot<=previous||next<=slot||next<previous)refuse();event=2n;epoch=true;break;
  }
  case 'resolve':if(intent.action.index>=k)refuse();break;
  case 'void':if(intent.action.reason!=='false_premise')refuse();break;
 }
 counter(expected.lifecycle_seq,lifecycle);counter(expected.event_seq,event);if(epoch)counter(expected.epoch,1n,U32_MAX);
}
/** Required role set is independent of compiled message signer ordering. */
export function demoLifecycleRequiredWallets(intent:Readonly<Pick<DemoLifecycleIntent,'action'>>,operatorWallet:string,roles:DevnetProfileInput['roles']):readonly string[]{
 const kind=intent.action.kind;
 return Object.freeze([...new Set([operatorWallet,...(kind==='create_then_pause'?[roles.creatorAuthority,roles.pauserAuthority]:[kind==='resolve'||kind==='void'?roles.resolverAuthority:roles.pauserAuthority])])].sort());
}

/** Configuration is captured once. A branded public API selects transport;
 * it grants neither a live call nor account/lifecycle spending authority.
 */
export function createDemoApi(endpoint:ApiEndpoint,input:DemoApiBinding,options:DemoApiOptions={},lifecycleProfile?:LifecycleProfile):DemoApi{
 try{
  resolveApiEndpoint(endpoint);
  fields(input,['genesis','program','profileDigest','operatorWallet','roles']);
  fields(input.roles,['admin','creatorAuthority','resolverAuthority','pauserAuthority']);
  const binding:DemoApiBinding=freeze({genesis:key(input.genesis),program:key(input.program),profileDigest:digest(input.profileDigest),operatorWallet:key(input.operatorWallet),roles:{admin:key(input.roles.admin),creatorAuthority:key(input.roles.creatorAuthority),resolverAuthority:key(input.roles.resolverAuthority),pauserAuthority:key(input.roles.pauserAuthority)}});
  if(binding.program!==FLASHPOINT_MARKET_PROGRAM_ADDRESS||![binding.roles.admin,binding.roles.creatorAuthority,binding.roles.resolverAuthority,binding.roles.pauserAuthority].includes(binding.operatorWallet))refuse();
  const fullProfile=lifecycleProfile===undefined?undefined:requireLifecycleProfile(lifecycleProfile);
  if(fullProfile&&(fullProfile.expectedGenesisHash!==binding.genesis||fullProfile.programAddress!==binding.program||fullProfile.roles.admin!==binding.operatorWallet||Object.keys(binding.roles).some(role=>binding.roles[role as keyof DemoApiBinding['roles']]!==fullProfile.roles[role as keyof DemoApiBinding['roles']])))refuse();
  fields(options,[],['fetch','now','timeoutMs','currentSession']);
  const currentSession=options.currentSession;if(currentSession!==undefined&&typeof currentSession!=='function')refuse();
  // The local synchronous Main can be collecting native index proofs between
  // HTTP requests. Waiting does not renew any source or transaction lifetime.
  const transportBudget=fullProfile?.mode==='local-rehearsal'?60_000:10_000;
  const captured:SocialRequestOptions=Object.freeze({fetch:options.fetch??globalThis.fetch,now:options.now??Date.now,timeoutMs:options.timeoutMs??transportBudget});
  validateApiRequestOptions(captured);if(captured.timeoutMs!>transportBudget)refuse();
  const clock=():bigint=>{const value=captured.now!();if(!Number.isSafeInteger(value)||value<0)refuse();return BigInt(value);};clock();
  const handles=new WeakSet<DemoRunState>(),requests=new Map<string,{payload:string;outcome?:string}>();
  const ownPreparations=new WeakSet<object>(),originals=new Map<string,{preparation:DemoLifecyclePreparation;status?:DemoLifecycleStatus}>(),prepareRequests=new Map<string,string>(),submitted=new Map<string,{wire:string;signature:string;digest:string;review:string}>();
  const sameSubmission=(id:string,packet:SignedPacket):boolean=>{
   const prior=submitted.get(id);if(prior&&(prior.wire!==packet.wireBase64||prior.signature!==packet.signature||prior.digest!==packet.wireSha256||prior.review!==packet.reviewFingerprint))refuse();return prior!==undefined;
  };
  const requestOptions=(value:DemoRequestOptions={}):SocialRequestOptions=>{
   fields(value,[],['signal']);const request={...captured,...(value.signal===undefined?{}:{signal:value.signal})};validateApiRequestOptions(request);request.signal?.throwIfAborted();return request;
  };
  const selected=(value:DemoRunSelection):DemoRunSelection=>{
   fields(value,['run_id','match_id','source_digest']);const run_id=unsigned(value.run_id);if(run_id==='0'||typeof value.match_id!=='string'||!/^[a-z0-9-]{1,80}$/.test(value.match_id))refuse();return Object.freeze({run_id,match_id:value.match_id,source_digest:digest(value.source_digest)});
  };
  const sessionCapture=(value:DemoSession):DemoSession=>{
   fields(value,[...sessionFields,'genesis','program']);const raw=Object.fromEntries(sessionFields.map(name=>[name,value[name]]));
   const grant=AuthVerifyResponseSchema.parse(raw);
   if(key(value.genesis)!==binding.genesis||key(value.program)!==binding.program||key(grant.wallet)!==binding.operatorWallet||!/^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$/.test(grant.token)||grant.resources.join(',')!=='profile,privacy,x')refuse();
   return freeze({...grant,genesis:binding.genesis,program:binding.program});
  };
  const sessionCurrent=(value:DemoSession):void=>{
   const now=clock()/1000n,expiry=BigInt(value.expires_at);if(expiry<=now||expiry>now+3600n)refuse();
  };
  const validateSession=async(value:DemoSession):Promise<void>=>{
   sessionCurrent(value);if(await hashBytes(encoder.encode(value.token))!==value.session_binding)refuse();sessionCurrent(value);
  };
  const lifecycleSessionCurrent=(value:DemoSession):void=>{
   if(!fullProfile||!currentSession)refuse();sessionCurrent(value);
   const active=currentSession();if(active===null)refuse();const live=sessionCapture(active);sessionCurrent(live);if(JSON.stringify(live)!==JSON.stringify(value))refuse();
  };
  const validateLifecycleSession=async(value:DemoSession):Promise<void>=>{
   lifecycleSessionCurrent(value);await validateSession(value);lifecycleSessionCurrent(value);
  };
  const intentSelection=(value:DemoIntentSelection):DemoIntentSelection=>{
   fields(value,['run_id','intent_id']);const run_id=unsigned(value.run_id);if(run_id==='0')refuse();return Object.freeze({run_id,intent_id:digest(value.intent_id)});
  };
  const intentPath=(value:DemoIntentSelection)=>'/v1/demo/runs/'+value.run_id+'/intents/'+value.intent_id;
  const originalKey=(value:DemoIntentSelection)=>value.run_id+':'+value.intent_id;
  const profilePins=():LocalRehearsalProfileInput|DevnetProfileInput=>{
   if(!fullProfile)refuse();const p=fullProfile;
   return freeze({schemaVersion:p.schemaVersion,rpcUrl:p.rpcUrl,expectedGenesisHash:p.expectedGenesisHash,programAddress:p.programAddress,configAddress:p.configAddress,mintAddress:p.mintAddress,elfSha256:p.elfSha256,elfByteLength:p.elfByteLength,abiSha256:p.abiSha256,roles:{...p.roles},treasuryDestination:p.treasuryDestination,referralVault:p.referralVault,upgradeAuthority:p.upgradeAuthority});
  };
  const packetBinding=(value:DemoLifecyclePreparation):LifecyclePacketBinding=>{
   if(!fullProfile)refuse();return snapshotLifecycleBinding({schemaVersion:1,mode:value.mode,endpoint:value.endpoint,configuredProfile:profilePins(),profileDigest:value.profile_digest,sourceDigest:value.source_digest,expectedCursor:value.expected_cursor,runId:value.run_id,intentId:value.intent_id,preparationId:value.preparation_id,originalIntent:value.original_intent,admittedContextSlot:value.admitted_context_slot,configSeq:value.config_seq,blockhash:value.blockhash,blockhashContextSlot:value.blockhash_context_slot,lastValidBlockHeight:value.last_valid_block_height,computeUnitPriceMicroLamports:value.compute_unit_price_micro_lamports,expectedMessageSha256:value.expected_message_sha256});
  };
  const preparation=async(raw:unknown,selection:DemoIntentSelection,previous?:DemoRunState,body?:DemoPrepareIntentRequest):Promise<DemoLifecyclePreparation>=>{
   if(!fullProfile)refuse();const value=freeze(DemoLifecyclePreparationSchema.parse(raw));
   if(value.mode!==fullProfile.mode||value.endpoint!==fullProfile.rpcUrl||value.run_id!==selection.run_id||value.intent_id!==selection.intent_id||digest(value.profile_digest)!==binding.profileDigest||key(value.genesis)!==binding.genesis||key(value.program)!==binding.program||key(value.operator_wallet)!==binding.operatorWallet||value.fixture_id!==value.original_intent.original_terms.fixture_id||value.required_wallets.join(',')!==value.original_intent.required_wallets.join(',')||BigInt(value.expected_cursor)<BigInt(value.original_intent.basis.seq))refuse();
   digest(value.source_digest);digest(value.preparation_id);digest(value.expected_message_sha256);
   if(previous){
    const original=previous.intents.find(intent=>intent.intent_id===selection.intent_id);
    if(!original||value.fixture_id!==previous.fixture_id||value.source_digest!==previous.source_digest||value.expected_cursor!==previous.cursor||value.config_seq!==previous.config_seq||BigInt(value.admitted_context_slot)<BigInt(previous.context_slot)||JSON.stringify(value.original_intent)!==JSON.stringify(original))refuse();
   }
   if(body&&(value.expected_cursor!==body.expected_cursor||value.compute_unit_price_micro_lamports!==body.compute_unit_price_micro_lamports))refuse();
   packetBinding(value);
   await verifyNativeTerms({market_id:value.original_intent.market_id,question_key:value.original_intent.question_key,terms_hash:value.original_intent.terms_hash,original_terms:value.original_intent.original_terms},{mode:'direct'});
   return value;
  };
  const retainOriginal=(selection:DemoIntentSelection,value:DemoLifecyclePreparation):void=>{
   const id=originalKey(selection),record=originals.get(id);
   if(record){if(JSON.stringify(record.preparation)!==JSON.stringify(value))refuse();}
   else{if(originals.size>=10_000)refuse();originals.set(id,{preparation:value});}
  };
  const nativeBudget=(packet:SignedPacket,original:DemoLifecyclePreparation):void=>{
   const message=getCompiledTransactionMessageDecoder().decode(decodeBase64(packet.messageBase64));if(message.version!=='legacy')refuse();
   const limit=message.instructions[0],price=message.instructions[1];
   const budget='ComputeBudget111111111111111111111111111111';
   if(!limit||!price||message.staticAccounts[limit.programAddressIndex]!==budget||message.staticAccounts[price.programAddressIndex]!==budget||limit.accountIndices?.length||price.accountIndices?.length||limit.data?.length!==5||limit.data[0]!==2||price.data?.length!==9||price.data[0]!==3||getU32Decoder().decode(limit.data,1)!==original.compute_unit_limit||getU64Decoder().decode(price.data,1)!==BigInt(original.compute_unit_price_micro_lamports))refuse();
  };
  const status=async(raw:unknown,selection:DemoIntentSelection,packet?:SignedPacket,allowPlanned=false):Promise<DemoLifecycleStatus>=>{
   const value=freeze(DemoLifecycleStatusSchema.parse(raw)),original=await preparation(value.preparation,selection);
   if((value.signature===null)!==(value.wire_sha256===null)||value.transport==='Planned'&&value.signature!==null||value.transport==='Signed'&&(value.signature===null||value.attempted)||value.attempted&&['Planned','Signed'].includes(value.transport)||['Unknown','ObservedPending'].includes(value.transport)&&!value.attempted||['Unknown','ObservedPending','FinalizedSuccess','FinalizedError','ExpiredUnresolved'].includes(value.transport)&&value.signature===null)refuse();
   if(value.signature!==null){parseSignature(value.signature);digest(value.wire_sha256);}
   if(packet){
    if(JSON.stringify(packetBinding(original))!==JSON.stringify(packet.lifecycleBinding))refuse();nativeBudget(packet,original);
    if(value.transport==='Planned'&&allowPlanned){if(value.signature!==null||value.wire_sha256!==null)refuse();}
    else if(value.signature!==packet.signature||value.wire_sha256!==packet.wireSha256||value.transport==='Planned')refuse();
   }
   retainOriginal(selection,original);const record=originals.get(originalKey(selection))!,prior=record.status;
   if(prior&&(BigInt(value.observation_context_slot)<BigInt(prior.observation_context_slot)||prior.signature!==null&&(value.signature!==prior.signature||value.wire_sha256!==prior.wire_sha256)||prior.attempted&&!value.attempted||prior.accounts_satisfied&&!value.accounts_satisfied||['FinalizedSuccess','FinalizedError','Conflict'].includes(prior.transport)&&value.transport!==prior.transport))refuse();
   record.status=value;return value;
  };
  const lifecycleRequest=async(path:string,request:SocialRequestOptions,body?:unknown,s?:DemoSession):Promise<unknown>=>{
   if(body!==undefined&&encoder.encode(JSON.stringify(body)).length>16*1024)refuse();
   if(s)lifecycleSessionCurrent(s);
   try{return await requestApiJson(endpoint,path,request,body,s?.token,1024*1024);}catch{if(body!==undefined)throw new DemoApiError('unknown');refuse();}
  };
  const submitSigned=async(session:DemoSession,input:SignedPacket,options:DemoRequestOptions|undefined,originalBinding?:LifecyclePacketBinding):Promise<DemoLifecycleStatus>=>{
   if(!fullProfile)refuse();const packet=validateSignedPacketStructure(input),captured=originalBinding??snapshotLifecycleBinding(packet.lifecycleBinding);
   const selection=intentSelection({run_id:captured.runId,intent_id:captured.intentId}),s=sessionCapture(session),request=requestOptions(options);
   if(packet.packetVersion!==3||packet.payer!==binding.operatorWallet||packet.genesisHash!==binding.genesis||packet.programAddress!==binding.program||JSON.stringify(packet.lifecycleBinding)!==JSON.stringify(captured))refuse();
   const body=freeze(DemoSubmitIntentRequestSchema.parse({preparation_id:captured.preparationId,wire_base64:packet.wireBase64})),id=originalKey(selection);sameSubmission(id,packet);
   await validateLifecycleSession(s);request.signal?.throwIfAborted();
   const verified=await verifyPersistedPacket(packet,{payer:binding.operatorWallet,genesisHash:binding.genesis,reviewFingerprint:packet.reviewFingerprint,lifecycleProfile:fullProfile,lifecycleBinding:captured});lifecycleSessionCurrent(s);request.signal?.throwIfAborted();
   if(originalBinding===undefined){
    const raw=await lifecycleRequest(intentPath(selection),request);lifecycleSessionCurrent(s);request.signal?.throwIfAborted();
    await status(raw,selection,verified,true);lifecycleSessionCurrent(s);request.signal?.throwIfAborted();
   }
   if(!sameSubmission(id,verified)){if(submitted.size>=10_000)refuse();submitted.set(id,{wire:verified.wireBase64,signature:verified.signature,digest:verified.wireSha256,review:verified.reviewFingerprint});}
   const raw=await lifecycleRequest(intentPath(selection)+'/submit',request,body,s);
   try{lifecycleSessionCurrent(s);request.signal?.throwIfAborted();const value=await status(raw,selection,verified);lifecycleSessionCurrent(s);request.signal?.throwIfAborted();return value;}catch{throw new DemoApiError('unknown');}
  };
  const signers=(intent:DemoLifecycleIntent):readonly string[]=>demoLifecycleRequiredWallets(intent,binding.operatorWallet,binding.roles);
  const run=async(raw:unknown,selection:DemoRunSelection,previous?:DemoRunState,target?:string):Promise<DemoRunState>=>{
   const value=DemoRunStateSchema.parse(raw);
   if(value.run_id!==selection.run_id||value.match_id!==selection.match_id||value.source_digest!==selection.source_digest||digest(value.profile_digest)!==binding.profileDigest||key(value.genesis)!==binding.genesis||key(value.program)!==binding.program||key(value.operator_wallet)!==binding.operatorWallet||BigInt(value.start_ms)>clock()||value.config_seq==='0')refuse();
   if(target!==undefined&&value.cursor!==target)refuse();
   if(previous&&(value.fixture_id!==previous.fixture_id||value.start_ms!==previous.start_ms||BigInt(value.context_slot)<BigInt(previous.context_slot)||BigInt(value.config_seq)<BigInt(previous.config_seq)||BigInt(value.cursor)<BigInt(previous.cursor)))refuse();
   if(value.cursor==='0'){if(value.projection_digest!==null||value.intents.length)refuse();}
   else digest(value.projection_digest);
   const seen=new Set<string>(),markets=new Set<string>();
   for(const intent of value.intents){
    const basis=intent.basis,basisSeq=BigInt(basis.seq);digest(basis.projection_digest);
    // Retained commands keep their original basis; this read DTO proves no
    // current source eligibility or permission to broadcast those bytes.
    if(seen.has(digest(intent.intent_id))||markets.has(intent.market_id)||key(basis.genesis)!==binding.genesis||key(basis.program)!==binding.program||basis.source_id!==7||basis.fixture_id!==value.fixture_id||basisSeq===0n||basisSeq>BigInt(value.cursor)||(basis.seq===value.cursor&&basis.projection_digest!==value.projection_digest)||BigInt(basis.context_slot)>BigInt(value.context_slot)||intent.admission_config_seq!==value.config_seq||intent.original_terms.source_id!==7||intent.original_terms.fixture_id!==value.fixture_id||basisSeq<BigInt(intent.original_terms.opening_seq))refuse();
    seen.add(intent.intent_id);markets.add(intent.market_id);
    const required=signers(intent);if(intent.required_wallets.length!==required.length||intent.required_wallets.some((wallet,index)=>key(wallet)!==required[index]))refuse();
    await verifyNativeTerms({market_id:intent.market_id,question_key:intent.question_key,terms_hash:intent.terms_hash,original_terms:intent.original_terms},{mode:'direct'});validateDemoLifecycleAction(intent);
   }
   const result=freeze(value);handles.add(result);return result;
  };
  const once=(id:string,operation:string,run:string,body:unknown)=>{
   const payload=JSON.stringify({operation,run,body}),previous=requests.get(id);
   if(previous){if(previous.payload!==payload)refuse();return previous;}
   if(requests.size>=10_000)refuse();const record={payload} as {payload:string;outcome?:string};requests.set(id,record);return record;
  };
  const post=async(path:string,body:DemoStartRequest|DemoAdvanceRequest,s:DemoSession,selection:DemoRunSelection,request:SocialRequestOptions,previous?:DemoRunState,target?:string):Promise<DemoRunState>=>{
   if(encoder.encode(JSON.stringify(body)).length>16*1024)refuse();
   if(fullProfile&&currentSession)await validateLifecycleSession(s);else await validateSession(s);request.signal?.throwIfAborted();
   const record=once(body.request_id,previous?'advance':'start',selection.run_id,body);
   const value=await run(await requestApiJson(endpoint,path,request,body,s.token,1024*1024),selection,previous,target);
   if(fullProfile&&currentSession)lifecycleSessionCurrent(s);else sessionCurrent(s);request.signal?.throwIfAborted();
   const outcome=JSON.stringify(value);if(record.outcome!==undefined&&record.outcome!==outcome)refuse();record.outcome=outcome;return value;
  };
  type SourceInput=Readonly<{market_id:string;terms_hash:string;native?:NativeTermsInput}>;
  const sourceInput=async(input:DemoSourceSelection,request:SocialRequestOptions):Promise<SourceInput>=>{
   fields(input,['market_id','terms_hash'],['native_terms']);
   const market_id=digest(input.market_id),terms_hash=digest(input.terms_hash);
   const native=Object.hasOwn(input,'native_terms')?captureNativeTerms(input.native_terms):undefined;
   if(native!==undefined){
    if(native.market_id!==market_id||native.terms_hash!==terms_hash||native.original_terms.source_id!==7||unsigned(native.original_terms.opening_seq)==='0')refuse();
    const terms=await verifyNativeTerms(native,{mode:'direct'});request.signal?.throwIfAborted();
    if(terms.marketId!==market_id||terms.termsHash!==terms_hash)refuse();
   }
   return Object.freeze({market_id,terms_hash,...(native===undefined?{}:{native})});
  };
  const sourceBasis=(previous:DemoRunState,selection:SourceInput):void=>{
   if(!handles.has(previous)||previous.projection_digest===null)refuse();
   const matches=previous.intents.filter(intent=>intent.market_id===selection.market_id);
   if(matches.length>1)refuse();
   const native=selection.native;
   if(native!==undefined){
    if(native.original_terms.fixture_id!==previous.fixture_id||BigInt(native.original_terms.opening_seq)>BigInt(previous.cursor)||matches.length===1&&(matches[0]!.question_key!==native.question_key||matches[0]!.terms_hash!==native.terms_hash||matches[0]!.original_terms.canonical_hex!==native.original_terms.canonical_hex))refuse();
   }else if(matches.length!==1||matches[0]!.terms_hash!==selection.terms_hash)refuse();
  };
  const sourceValue=(raw:unknown,previous:DemoRunState,selection:SourceInput):ReadonlyDeep<DemoSourceObservation>=>{
   const value=DemoSourceObservationSchema.parse(raw);
   if(!fullProfile||value.mode!==fullProfile.mode||value.run_id!==previous.run_id||value.fixture_id!==previous.fixture_id||value.cursor!==previous.cursor||digest(value.profile_digest)!==binding.profileDigest||value.profile_digest!==previous.profile_digest||digest(value.source_digest)!==previous.source_digest||digest(value.projection_digest)!==previous.projection_digest||value.market_id!==selection.market_id||value.terms_hash!==selection.terms_hash||key(value.genesis)!==binding.genesis||key(value.program)!==binding.program||value.rpc_endpoint!==fullProfile.rpcUrl||BigInt(value.context_slot)<BigInt(previous.context_slot)||BigInt(value.config_seq)<BigInt(previous.config_seq)||BigInt(value.native_unix_ms)<BigInt(value.source_anchor_unix_ms))refuse();
   if(value.purchase_source_eligible&&(!value.source_healthy||value.planner_reason!=='ready'||value.market_status!=='OPEN'||value.admission_deadline_slot!=='0'&&BigInt(value.context_slot)>BigInt(value.admission_deadline_slot)))refuse();
   return freeze(value);
  };
  type UserSelection=Readonly<SourceInput&{kind:'buy'|'claim';wallet:string}>;
  const userSelection=async(input:DemoUserPreparationSelection,request:SocialRequestOptions):Promise<UserSelection>=>{
   fields(input,['market_id','terms_hash','kind','wallet'],['native_terms']);
   if(input.kind!=='buy'&&input.kind!=='claim')refuse();
   const wallet=key(input.wallet),source=await sourceInput({market_id:input.market_id,terms_hash:input.terms_hash,...(Object.hasOwn(input,'native_terms')?{native_terms:input.native_terms}:{})},request);
   return Object.freeze({...source,kind:input.kind,wallet});
  };
  const preparationValue=(raw:unknown,previous:DemoRunState,selection:UserSelection):ReadonlyDeep<PublicUserPreparation>=>{
   const value=PublicUserPreparationSchema.parse(raw);
   if(value.schema!=='fp005.public-user-preparation/v1'||value.kind!==selection.kind||value.run_id!==previous.run_id||value.market_id!==selection.market_id||value.terms_hash!==selection.terms_hash||key(value.wallet)!==selection.wallet||key(value.genesis)!==binding.genesis||key(value.program)!==binding.program||digest(value.profile_digest)!==binding.profileDigest||value.profile_digest!==previous.profile_digest||digest(value.source_digest)!==previous.source_digest||value.version!=='legacy'||BigInt(value.minimum_context_slot)<BigInt(previous.context_slot)||BigInt(value.config_seq)<BigInt(previous.config_seq)||!/^[0-9a-f]{32}$/.test(value.intent_id))refuse();
   digest(value.id);key(value.market_pda);key(value.blockhash);
   if(selection.kind==='claim'&&(value.gross_micro!==null||value.outcome!==null||value.tolerance_bps!==null||value.referrer!==null))refuse();
   return freeze(value);
  };
  return Object.freeze({
   catalog:(options?:DemoRequestOptions)=>guarded(async()=>{
    const request=requestOptions(options),value=DemoCatalogSchema.parse(await requestApiJson(endpoint,'/v1/demo/catalog',request,undefined,undefined,64*1024)),seen=new Set<string>();
    for(const item of value.items){date(item.date);label(item.label);digest(item.source_digest);if(seen.has(item.match_id))refuse();seen.add(item.match_id);}request.signal?.throwIfAborted();return freeze(value);
   }),
   readRun:(input:DemoRunSelection,options?:DemoRequestOptions)=>guarded(async()=>{
    const selection=selected(input),request=requestOptions(options),value=await run(await requestApiJson(endpoint,'/v1/demo/runs/'+selection.run_id,request,undefined,undefined,1024*1024),selection);request.signal?.throwIfAborted();return value;
   }),
   readCurrentSource:(previous:DemoRunState,input:DemoSourceSelection,options?:DemoRequestOptions)=>guarded(async()=>{
    if(!fullProfile||!handles.has(previous))refuse();
    const request=requestOptions(options),selection=await sourceInput(input,request);sourceBasis(previous,selection);
    const raw=await requestApiJson(endpoint,'/v1/demo/runs/'+previous.run_id+'/markets/'+selection.market_id+'/current-source',request,undefined,undefined,64*1024);request.signal?.throwIfAborted();
    return sourceValue(raw,previous,selection);
   }),
   readUserPreparation:(bearer:string,previous:DemoRunState,input:DemoUserPreparationSelection,options?:DemoRequestOptions)=>guarded(async()=>{
    if(!fullProfile||fullProfile.mode!=='local-rehearsal'||!handles.has(previous)||typeof bearer!=='string'||!/^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$/.test(bearer))refuse();
    const request=requestOptions(options),selection=await userSelection(input,request);sourceBasis(previous,selection);
    const raw=await requestApiJson(endpoint,'/v1/demo/runs/'+previous.run_id+'/markets/'+selection.market_id+'/user-preparation/'+selection.kind+'/'+selection.wallet,request,undefined,bearer,16*1024);request.signal?.throwIfAborted();
    return preparationValue(raw,previous,selection);
   }),
   readBuyQuoteBundle:(bearer:string,input:DemoRunSelection,buy:DemoBuyQuoteSelection,options?:DemoRequestOptions)=>guarded(async()=>{
    if(!fullProfile||fullProfile.mode!=='local-rehearsal'||typeof bearer!=='string'||!/^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$/.test(bearer))refuse();
    const selection=selected(input),request=requestOptions(options);
    fields(buy,['market_id','terms_hash','wallet'],['native_terms']);
    const wallet=key(buy.wallet),sourceSelection=await sourceInput({market_id:buy.market_id,terms_hash:buy.terms_hash,...(Object.hasOwn(buy,'native_terms')?{native_terms:buy.native_terms}:{})},request);
    const raw=await requestApiJson(endpoint,'/v1/demo/runs/'+selection.run_id+'/markets/'+sourceSelection.market_id+'/buy-quote/'+wallet,request,undefined,bearer,2*1024*1024);request.signal?.throwIfAborted();
    const envelope=DemoBuyQuoteBundleSchema.parse(raw);
    // The server emits canonical sibling JSON. Check those independent bounds
    // before minting a run handle; the outer 2 MiB cap includes wire whitespace.
    for(const [value,max] of [[envelope.run,BUY_RUN_BYTES],[envelope.source,BUY_SOURCE_BYTES],[envelope.preparation,BUY_PREPARATION_BYTES]] as const){
     if(encoder.encode(JSON.stringify(value)).length>max)refuse();
    }
    const freshRun=await run(envelope.run,selection);
    sourceBasis(freshRun,sourceSelection);
    const source=sourceValue(envelope.source,freshRun,sourceSelection),preparation=preparationValue(envelope.preparation,freshRun,{...sourceSelection,kind:'buy',wallet});
    request.signal?.throwIfAborted();return freeze({schema_version:1 as const,run:freshRun,source,preparation});
   }),
   readClaimQuoteBundle:(bearer:string,input:DemoRunSelection,claim:DemoClaimQuoteSelection,options?:DemoRequestOptions)=>guarded(async()=>{
    if(!fullProfile||fullProfile.mode!=='local-rehearsal'||typeof bearer!=='string'||!/^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$/.test(bearer))refuse();
    const selection=selected(input),request=requestOptions(options);
    fields(claim,['market_id','terms_hash','wallet','native_terms']);
    const wallet=key(claim.wallet),sourceSelection=await sourceInput({market_id:claim.market_id,terms_hash:claim.terms_hash,native_terms:claim.native_terms},request);
    if(sourceSelection.native===undefined)refuse();
    const raw=await requestApiJson(endpoint,'/v1/demo/runs/'+selection.run_id+'/markets/'+sourceSelection.market_id+'/claim-quote/'+wallet,request,undefined,bearer,2*1024*1024);request.signal?.throwIfAborted();
    const envelope=DemoClaimQuoteBundleSchema.parse(raw);
    for(const [value,max] of [[envelope.run,BUY_RUN_BYTES],[envelope.preparation,BUY_PREPARATION_BYTES]] as const){
     if(encoder.encode(JSON.stringify(value)).length>max)refuse();
    }
    const freshRun=await run(envelope.run,selection);
    sourceBasis(freshRun,sourceSelection);
    const preparation=preparationValue(envelope.preparation,freshRun,{...sourceSelection,kind:'claim',wallet});
    request.signal?.throwIfAborted();return freeze({schema_version:1 as const,run:freshRun,preparation});
   }),
   startRun:(session:DemoSession,input:DemoStartRequest,options?:DemoRequestOptions)=>guarded(async()=>{
    fields(input,['match_id','source_digest','run_id','request_id','expected_cursor','consent_version']);
    const body=DemoStartRequestSchema.parse(input),selection=selected({run_id:body.run_id,match_id:body.match_id,source_digest:body.source_digest}),s=sessionCapture(session),request=requestOptions(options);
    return post('/v1/demo/runs',body,s,selection,request,undefined,'0');
   }),
   advanceRun:(session:DemoSession,previous:DemoRunState,input:DemoAdvanceRequest,options?:DemoRequestOptions)=>guarded(async()=>{
    if(!handles.has(previous))refuse();fields(input,['request_id','expected_cursor','through_seq','consent_version']);const body=DemoAdvanceRequestSchema.parse(input);
    if(body.expected_cursor!==previous.cursor||BigInt(body.through_seq)<=BigInt(body.expected_cursor)||BigInt(body.through_seq)-BigInt(body.expected_cursor)>100n)refuse();
    const selection=selected({run_id:previous.run_id,match_id:previous.match_id,source_digest:previous.source_digest}),s=sessionCapture(session),request=requestOptions(options);
    return post('/v1/demo/runs/'+previous.run_id+'/advance',body,s,selection,request,previous,body.through_seq);
   }),
   prepareIntent:(session:DemoSession,previous:DemoRunState,intentId:string,input:DemoPrepareIntentRequest,options?:DemoRequestOptions)=>guarded(async()=>{
    let prepareStage:'handle'|'request'|'retention'|'session'|'transport'|'response'='handle';
    try{
    if(!handles.has(previous))refuse();fields(input,['consent_version','expected_cursor','compute_unit_price_micro_lamports']);
    prepareStage='request';
    const body=freeze(DemoPrepareIntentRequestSchema.parse(input)),selection=intentSelection({run_id:previous.run_id,intent_id:intentId}),s=sessionCapture(session),request=requestOptions(options);
    if(body.expected_cursor!==previous.cursor||!previous.intents.some(intent=>intent.intent_id===selection.intent_id))refuse();
    lifecycleSessionCurrent(s);const id=originalKey(selection),payload=JSON.stringify(body),prior=prepareRequests.get(id);
    prepareStage='retention';
    if(prior!==undefined&&prior!==payload)refuse();if(prior===undefined){if(prepareRequests.size>=10_000)refuse();prepareRequests.set(id,payload);}
    prepareStage='session';
    await validateLifecycleSession(s);request.signal?.throwIfAborted();
    prepareStage='transport';
    const raw=await lifecycleRequest(intentPath(selection)+'/prepare',request,body,s);lifecycleSessionCurrent(s);request.signal?.throwIfAborted();
    prepareStage='response';
    const value=await preparation(raw,selection,previous,body);lifecycleSessionCurrent(s);request.signal?.throwIfAborted();retainOriginal(selection,value);
    const handle=value as unknown as DemoLifecyclePreparationHandle;checkedPreparations.set(handle,packetBinding(value));ownPreparations.add(handle);return handle;
    }catch(error){try{console.debug('FP005_NORMAL_LIFECYCLE_NODE STAGE=sdk-prepare-refusal-'+prepareStage);}catch{}throw error;}
   }),
   readIntent:(input:DemoIntentSelection,options?:DemoRequestOptions)=>guarded(async()=>{
    if(!fullProfile)refuse();const selection=intentSelection(input),request=requestOptions(options),raw=await lifecycleRequest(intentPath(selection),request);
    const value=await status(raw,selection);request.signal?.throwIfAborted();return value;
   }),
   readPersistedIntent:(input:SignedPacket,options?:DemoRequestOptions)=>guarded(async()=>{
    if(!fullProfile)refuse();const packet=validateSignedPacketStructure(input),captured=snapshotLifecycleBinding(packet.lifecycleBinding),request=requestOptions(options);
    if(packet.packetVersion!==3||packet.payer!==binding.operatorWallet||packet.genesisHash!==binding.genesis||packet.programAddress!==binding.program)refuse();
    const verified=await verifyPersistedPacket(packet,{payer:binding.operatorWallet,genesisHash:binding.genesis,reviewFingerprint:packet.reviewFingerprint,lifecycleProfile:fullProfile,lifecycleBinding:captured});request.signal?.throwIfAborted();
    const selection=intentSelection({run_id:captured.runId,intent_id:captured.intentId}),raw=await lifecycleRequest(intentPath(selection),request);request.signal?.throwIfAborted();
    const value=await status(raw,selection,verified,true);request.signal?.throwIfAborted();return value;
   }),
   submitIntent:(session:DemoSession,handle:DemoLifecyclePreparationHandle,input:SignedPacket,options?:DemoRequestOptions)=>guarded(async()=>{
    if(!ownPreparations.has(handle)||!fullProfile)refuse();
    return submitSigned(session,input,options,snapshotDemoLifecycleBinding(handle));
   }),
   submitPersistedIntent:(session:DemoSession,input:SignedPacket,options?:DemoRequestOptions)=>guarded(()=>submitSigned(session,input,options)),
  });
 }catch{refuse();}
}
