/** Stateless configured social consumers. Sessions come from the common wallet controller.
 * Tokens, callback codes and state are used only for the requested exchange.
 * Returned card HTML is opaque content; this module never inserts it into a DOM.
 */
import {address,getProgramDerivedAddress} from '@solana/kit';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS} from './generated/programs/index.js';
import {
 SocialPublicProfileSchema,SocialProfileSchema,SocialCreateRequestSchema,SocialUpdateRequestSchema,
 SocialPrivacyRequestSchema,SocialUnlinkRequestSchema,SocialXBeginRequestSchema,
 SocialXBeginResponseSchema,SocialXCallbackRequestSchema,SocialShareCardSchema,
 type SocialPublicProfile,type SocialProfile,type SocialCreateRequest,type SocialUpdateRequest,
 type SocialPrivacyRequest,type SocialUnlinkRequest,type SocialXBeginRequest,type SocialXBeginResponse,
 type SocialXCallbackRequest,type SocialShareCard,type SocialXObservation,type SocialOpenPosition,
} from './generated/api/index.js';
import {resolveApiEndpoint,readTimeoutMs,assertV2ShareRoot,validateFinancialRow,canonicalQuestionKey,type ApiEndpoint,type FinancialPeriod} from './read-api.js';
import {parseBoundedWireJson} from '../examples/direct.js';

export type SocialSession=Readonly<{wallet:string;token:string}>;
export type SocialRequestOptions=Readonly<{fetch?:typeof fetch;signal?:AbortSignal;timeoutMs?:number;now?:()=>number}>;
export type SocialXBeginOptions=SocialRequestOptions & Readonly<{expectedRedirectUri?:string}>;
export type SocialShareSelection=Readonly<{marketId:string;period?:FinancialPeriod;sourceId?:string;fixtureId?:string;financialSnapshot?:string;snapshotId?:string}>;
const encoder=new TextEncoder(),U64_MAX=(1n<<64n)-1n,PROFILE_BYTES=64*1024,SHARE_BYTES=16*1024*1024;
const opaquePattern=/^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$/,hexPattern=/^[0-9a-f]{64}$/;
/** Only a bounded, closed server404 response marks metadata as absent. */
export class SocialApiError extends Error {
 readonly status:number;
 constructor(status:number){super('Social API refused');this.name='SocialApiError';this.status=status;}
}
function refused():never{throw Error('Social API refused');}
async function guarded<T>(action:()=>Promise<T>):Promise<T>{try{return await action();}catch(error){if(error instanceof SocialApiError)throw error;refused();}}
function fields(value:unknown,keys:readonly string[]):asserts value is Record<string,unknown>{
 if(!value||typeof value!=='object'||Array.isArray(value)||Object.getPrototypeOf(value)!==Object.prototype||Object.keys(value).some(key=>!keys.includes(key)))refused();
}
function canonicalWallet(value:unknown):string{if(typeof value!=='string')refused();return address(value);}
function unsigned(value:unknown,max=U64_MAX):string{if(typeof value!=='string'||!/^(0|[1-9][0-9]*)$/.test(value)||value.length>20||BigInt(value)>max)refused();return value;}
function clock(options:SocialRequestOptions):bigint{const value=(options.now??Date.now)();if(!Number.isSafeInteger(value)||value<0)refused();return BigInt(Math.floor(value/1000));}
function display(value:string|null):void{if(value!==null&&(!value.length||value.trim()!==value||encoder.encode(value).length>64||/[\x00-\x1f\x7f-\x9f]/.test(value)))refused();}
function sessionContext(value:SocialSession):SocialSession{
 fields(value,['wallet','token']);const wallet=canonicalWallet(value.wallet);
 if(typeof value.token!=='string'||!opaquePattern.test(value.token))refused();return {wallet,token:value.token};
}
function optionsContext(options:SocialRequestOptions,extra:readonly string[]=[]):number{
 fields(options,['fetch','signal','timeoutMs','now',...extra]);
 const timeout=options.timeoutMs??10_000;
 if(!Number.isSafeInteger(timeout)||timeout<1||timeout>60_000||options.fetch!==undefined&&typeof options.fetch!=='function'||options.now!==undefined&&typeof options.now!=='function'||options.signal!==undefined&&!(options.signal instanceof AbortSignal))refused();
 return timeout;
}
/** The existing strict JSON scanner remains the parsing owner (2MiB ceiling).
 * Stream bounds are enforced before parsing; no unbounded response buffering.
 */
async function request(endpoint:ApiEndpoint,path:string,options:SocialRequestOptions,body?:unknown,token?:string,maxBytes=PROFILE_BYTES):Promise<unknown>{
 const url=resolveApiEndpoint(endpoint),timeout=options.timeoutMs??readTimeoutMs(endpoint),start=Date.now(),signal=options.signal;
 parseBoundedWireJson('0');signal?.throwIfAborted();
 const headers:Record<string,string>={accept:'application/json'};
 let text:string|undefined;
 if(body!==undefined){text=JSON.stringify(body);if(encoder.encode(text).length>PROFILE_BYTES)refused();headers['content-type']='application/json';}
 if(token!==undefined)headers.authorization='Bearer '+token;
 const controller=new AbortController();let reader:ReadableStreamDefaultReader<Uint8Array>|undefined,response:Response|undefined,finished=false;
 let rejectAbort:(reason:unknown)=>void=()=>{};
 const aborted=new Promise<never>((_resolve,reject)=>{rejectAbort=reject;});
 const abort=()=>{controller.abort();rejectAbort(Error('Social API refused'));void reader?.cancel().catch(()=>{});};
 signal?.addEventListener('abort',abort,{once:true});const timer=setTimeout(abort,timeout);
 try{return await Promise.race([aborted,(async()=>{
  response=await (options.fetch??globalThis.fetch)(url+path,{method:body===undefined?'GET':'POST',headers,...(text===undefined?{}:{body:text}),credentials:'omit',redirect:'error',referrerPolicy:'no-referrer',signal:controller.signal});
  if(controller.signal.aborted){void response.body?.cancel().catch(()=>{});refused();}
  if(!(response.status===200||response.status===404&&(path.startsWith('/v1/profiles/')||path==='/v1/profile'))||response.redirected||response.type==='opaque'||response.type==='opaqueredirect'||!response.body||!/^application\/json(?:\s*;\s*charset=utf-8)?$/i.test(response.headers.get('content-type')??'')||response.headers.has('transfer-encoding'))refused();
  const length=response.headers.get('content-length');if(length!==null&&(!/^(0|[1-9][0-9]*)$/.test(length)||length.length>8||BigInt(length)>BigInt(maxBytes)))refused();
  reader=response.body.getReader();const decoder=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true});let size=0,content='';
  for(;;){const chunk=await reader.read();controller.signal.throwIfAborted();if(chunk.done){finished=true;break;}size+=chunk.value.byteLength;if(size>maxBytes)refused();content+=decoder.decode(chunk.value,{stream:true});}
  content+=decoder.decode();if(length!==null&&BigInt(length)!==BigInt(size))refused();
  const value=parseBoundedWireJson(content);controller.signal.throwIfAborted();if(Date.now()-start>=timeout)refused();
  if(response.status===404){fields(value,['error']);if(Object.keys(value).length!==1||value.error!=='unsupported_route')refused();throw new SocialApiError(404);}
  return value;
 })()]);}finally{
  clearTimeout(timer);signal?.removeEventListener('abort',abort);
  if(reader){if(!finished)void reader.cancel().catch(()=>{});try{reader.releaseLock();}catch{/* A canceled read can still be pending. */}}
  else if(response?.body)void response.body.cancel().catch(()=>{});
 }
}
function validateObservation(value:SocialXObservation|null,options:SocialRequestOptions):void{
 if(value!==null&&BigInt(value.observed_at)>clock(options))refused();
}
async function marketAddress(id:string):Promise<string>{
 if(!hexPattern.test(id))refused();const bytes=Uint8Array.from(id.match(/../g)!,pair=>parseInt(pair,16));
 return (await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[encoder.encode('market'),bytes]}))[0];
}
async function validatePositions(rows:SocialOpenPosition[],selectedMarket?:string):Promise<void>{
 const seen=new Set<string>();
 for(const row of rows){
  canonicalWallet(row.market);if(await marketAddress(row.market_id)!==row.market||selectedMarket!==undefined&&selectedMarket!==row.market_id||seen.has(row.market_id))refused();seen.add(row.market_id);
  if(row.availability==='unavailable'){if(!row.unknown_reasons.length||row.gross!==null||row.buy_count!==null||row.shares_q64!==null)refused();}
  else if(row.unknown_reasons.length||row.gross===null||row.buy_count===null||row.shares_q64===null)refused();
 }
}
function validateProfile(value:SocialProfile,wallet:string,options:SocialRequestOptions,expectedVersion?:string):SocialProfile{
 canonicalWallet(value.wallet);if(value.wallet!==wallet||expectedVersion!==undefined&&value.version!==expectedVersion)refused();
 display(value.display_name);validateObservation(value.x_link,options);if(!value.consent.x_public_link&&value.x_link!==null)refused();return value;
}
function nextVersion(expected:string):string{const current=BigInt(unsigned(expected));if(current===U64_MAX)refused();return (current+1n).toString();}
export async function readPublicProfile(endpoint:ApiEndpoint,wallet:string,options:SocialRequestOptions={}):Promise<SocialPublicProfile>{
 return guarded(async()=>{optionsContext(options);const key=canonicalWallet(wallet);
  const value=SocialPublicProfileSchema.parse(await request(endpoint,'/v1/profiles/'+key,options));
  canonicalWallet(value.wallet);if(value.wallet!==key)refused();
  display(value.display_name);validateObservation(value.x_link,options);return value;
 });
}
/** Own metadata only; the common wallet access owner supplies the bearer. */
export async function readSocialProfile(endpoint:ApiEndpoint,session:SocialSession,options:SocialRequestOptions={}):Promise<SocialProfile>{
 return guarded(async()=>{optionsContext(options);const context=sessionContext(session);
  return validateProfile(SocialProfileSchema.parse(await request(endpoint,'/v1/profile',options,undefined,context.token)),context.wallet,options);
 });
}
export async function createSocialProfile(endpoint:ApiEndpoint,session:SocialSession,input:SocialCreateRequest,options:SocialRequestOptions={}):Promise<SocialProfile>{
 return guarded(async()=>{optionsContext(options);const context=sessionContext(session),body=SocialCreateRequestSchema.parse(input);
  const value=validateProfile(SocialProfileSchema.parse(await request(endpoint,'/v1/profile/create',options,body,context.token)),context.wallet,options,'0');
  if(value.display_name!==null||value.consent.reveal_open_positions||value.consent.x_public_link||value.x_link!==null)refused();return value;
 });
}
export async function updateSocialProfile(endpoint:ApiEndpoint,session:SocialSession,input:SocialUpdateRequest,options:SocialRequestOptions={}):Promise<SocialProfile>{
 return guarded(async()=>{optionsContext(options);const context=sessionContext(session),body=SocialUpdateRequestSchema.parse(input),version=nextVersion(body.expected_version);display(body.display_name);
  const value=validateProfile(SocialProfileSchema.parse(await request(endpoint,'/v1/profile',options,body,context.token)),context.wallet,options,version);
  if(value.display_name!==body.display_name)refused();return value;
 });
}
export async function updateSocialPrivacy(endpoint:ApiEndpoint,session:SocialSession,input:SocialPrivacyRequest,options:SocialRequestOptions={}):Promise<SocialProfile>{
 return guarded(async()=>{optionsContext(options);const context=sessionContext(session),body=SocialPrivacyRequestSchema.parse(input),version=nextVersion(body.expected_version);
  const value=validateProfile(SocialProfileSchema.parse(await request(endpoint,'/v1/privacy',options,body,context.token)),context.wallet,options,version);
  if(value.consent.reveal_open_positions!==body.reveal_open_positions||value.consent.x_public_link!==body.x_public_link)refused();return value;
 });
}
export async function unlinkSocialX(endpoint:ApiEndpoint,session:SocialSession,input:SocialUnlinkRequest,options:SocialRequestOptions={}):Promise<SocialProfile>{
 return guarded(async()=>{optionsContext(options);const context=sessionContext(session),body=SocialUnlinkRequestSchema.parse(input),version=nextVersion(body.expected_version);
  const value=validateProfile(SocialProfileSchema.parse(await request(endpoint,'/v1/x/unlink',options,body,context.token)),context.wallet,options,version);if(value.x_link!==null)refused();return value;
 });
}
function validateAuthorize(value:SocialXBeginResponse,options:SocialXBeginOptions):void{
 const url=new URL(value.authorization_url),params=url.searchParams,keys=['response_type','client_id','redirect_uri','scope','state','code_challenge','code_challenge_method'];
 if(url.origin!=='https://x.com'||url.pathname!=='/i/oauth2/authorize'||url.username||url.password||url.hash||Array.from(params.keys()).length!==keys.length||keys.some(key=>params.getAll(key).length!==1)||Array.from(params.keys()).some(key=>!keys.includes(key)))refused();
 const client=params.get('client_id')!,redirect=params.get('redirect_uri')!,callback=new URL(redirect);
 if(!/^[\x21-\x7e]{1,256}$/.test(client)||redirect.length>2048||callback.username||callback.password||callback.hash||!(callback.protocol==='https:'||callback.protocol==='http:'&&['127.0.0.1','[::1]'].includes(callback.hostname)))refused();
 if(options.expectedRedirectUri!==undefined&&options.expectedRedirectUri!==redirect||params.get('response_type')!=='code'||params.get('state')!==value.state||params.get('scope')!=='tweet.read users.read'||params.get('code_challenge_method')!=='S256'||!opaquePattern.test(params.get('code_challenge')!))refused();
}
export async function beginSocialXLink(endpoint:ApiEndpoint,session:SocialSession,input:SocialXBeginRequest,options:SocialXBeginOptions={}):Promise<SocialXBeginResponse>{
 return guarded(async()=>{optionsContext(options,['expectedRedirectUri']);if(options.expectedRedirectUri!==undefined&&typeof options.expectedRedirectUri!=='string')refused();
  const context=sessionContext(session),body=SocialXBeginRequestSchema.parse(input);if(body.express_public_link_consent!==true)refused();
  const value=SocialXBeginResponseSchema.parse(await request(endpoint,'/v1/x/begin',options,body,context.token));validateAuthorize(value,options);return value;
 });
}
export async function completeSocialXLink(endpoint:ApiEndpoint,session:SocialSession,input:SocialXCallbackRequest,options:SocialRequestOptions={}):Promise<SocialProfile>{
 return guarded(async()=>{optionsContext(options);const context=sessionContext(session),body=SocialXCallbackRequestSchema.parse(input);
  if(body.code!==null&&(!/^[\x21-\x7e]+$/.test(body.code)||encoder.encode(body.code).length>4096))refused();
  const value=validateProfile(SocialProfileSchema.parse(await request(endpoint,'/v1/x/callback',options,body,context.token)),context.wallet,options);
  if(body.code===null||!value.consent.x_public_link||value.x_link===null)refused();return value;
 });
}
async function readShareCardIn(endpoint:ApiEndpoint,wallet:string,selection:SocialShareSelection,options:SocialRequestOptions,requireV2Root:boolean):Promise<SocialShareCard>{
 return guarded(async()=>{optionsContext(options);const key=canonicalWallet(wallet);fields(selection,['marketId','period','sourceId','fixtureId','financialSnapshot','snapshotId']);
  if(typeof selection.marketId!=='string'||!hexPattern.test(selection.marketId)||selection.snapshotId!==undefined&&(typeof selection.snapshotId!=='string'||!hexPattern.test(selection.snapshotId))||selection.financialSnapshot!==undefined&&(typeof selection.financialSnapshot!=='string'||!hexPattern.test(selection.financialSnapshot))||selection.snapshotId===undefined&&selection.financialSnapshot===undefined)refused();
  const period=selection.period??'7d';if(!['7d','all-time','match'].includes(period))refused();
  const params=new URLSearchParams({market_id:selection.marketId,period});let expectedPeriod:string=period;
  if(period==='match'){const source=unsigned(selection.sourceId,255n),fixture=unsigned(selection.fixtureId);params.set('source_id',source);params.set('fixture_id',fixture);expectedPeriod=`match:${source}:${fixture}`;}
  else if(selection.sourceId!==undefined||selection.fixtureId!==undefined)refused();
  if(requireV2Root){if(selection.financialSnapshot===undefined)refused();assertV2ShareRoot(endpoint,key,selection.financialSnapshot,options.now??Date.now);}
   if(selection.financialSnapshot!==undefined)params.set('financial_snapshot',selection.financialSnapshot);
  if(selection.snapshotId!==undefined)params.set('snapshot_id',selection.snapshotId);
  const value=SocialShareCardSchema.parse(await request(endpoint,'/v1/share/'+key+'?'+params.toString(),options,undefined,undefined,SHARE_BYTES)),metadata=value.metadata,current=clock(options);
  if(selection.financialSnapshot!==undefined&&metadata.financial_snapshot_id!==selection.financialSnapshot||metadata.wallet!==key||metadata.market_id!==selection.marketId||metadata.period!==expectedPeriod||selection.snapshotId!==undefined&&metadata.snapshot_id!==selection.snapshotId||metadata.market!==await marketAddress(selection.marketId)||metadata.referrer_target!==`/markets/${selection.marketId}?referrer=${key}`)refused();
  const asOfTime=BigInt(metadata.as_of_unix),expiry=BigInt(metadata.expires_at);if(asOfTime>current||asOfTime<-(1n<<63n)||asOfTime>(1n<<63n)-1n||expiry<=current||expiry>current+300n)refused();
  validateFinancialRow(metadata.stats,'portfolio',key,expectedPeriod);
  if(metadata.position!==null){
   validateFinancialRow(metadata.position,'history',key,expectedPeriod);if(metadata.position.market!==metadata.market)refused();
   if(expectedPeriod==='7d'&&metadata.position.availability==='available'){const terminal=BigInt(metadata.position.terminal_time!);if(terminal<asOfTime-604800n||terminal>asOfTime)refused();}
  }
  const coverage=metadata.coverage;if(coverage.as_of!==metadata.as_of||coverage.complete&&(coverage.unknown_reasons.length||coverage.origin_admitted===false||metadata.position?.availability==='unavailable')||!coverage.complete&&(!coverage.unknown_reasons.length||metadata.stats.availability!=='unavailable')||coverage.complete&&metadata.stats.availability!=='available')refused();
  const requiresGlobalProof=coverage.complete||metadata.stats.availability==='available'||metadata.position?.availability==='available'||metadata.open_positions.some(row=>row.availability==='available');
  if(requiresGlobalProof&&(coverage.source!=='committed_snapshot'||coverage.origin_admitted!==true||coverage.census_slot!==metadata.as_of||coverage.intervals.length!==1||coverage.intervals[0]!.from!=='0'||coverage.intervals[0]!.to!==metadata.as_of))refused();
  const context=metadata.position_context;
  if(context!==null){
   const position=metadata.position;
   if(position===null||position.availability!=='available'||position.status!=='resolved'||!coverage.complete||coverage.unknown_reasons.length||coverage.origin_admitted!==true||context.wallet!==metadata.wallet||context.wallet!==position.wallet||context.market!==metadata.market||context.market!==position.market||context.market_id!==metadata.market_id||context.period!==metadata.period||context.source_id!==position.source_id||context.fixture_id!==position.fixture_id||context.status!==position.status)refused();
   if(await canonicalQuestionKey({version:1,side:Number(context.equalizer_side),period:Number(context.equalizer_period),predicate:0,cutoff:0})!==context.question_key)refused();
  }
  let previous:bigint|null=null;for(const interval of coverage.intervals){const from=BigInt(interval.from),to=BigInt(interval.to);if(from>to||to>BigInt(metadata.as_of)||previous!==null&&from<=previous)refused();previous=to;}
  if(coverage.census_slot!==null&&BigInt(coverage.census_slot)>BigInt(metadata.as_of))refused();
  await validatePositions(metadata.open_positions,selection.marketId);if(requireV2Root)assertV2ShareRoot(endpoint,key,selection.financialSnapshot!,options.now??Date.now,metadata);return value;
 });
}

/** Shared strict API exchange owner for generated demo consumers. */
export {request as requestApiJson,optionsContext as validateApiRequestOptions};

export async function readShareCard(endpoint:ApiEndpoint,wallet:string,selection:SocialShareSelection,options:SocialRequestOptions={}):Promise<SocialShareCard>{
 return readShareCardIn(endpoint,wallet,selection,options,false);
}
export type SocialShareV2Selection=SocialShareSelection&Readonly<{financialSnapshot:string}>;
export async function readShareCardV2(endpoint:ApiEndpoint,wallet:string,selection:SocialShareV2Selection,options:SocialRequestOptions={}):Promise<SocialShareCard>{
 return readShareCardIn(endpoint,wallet,selection,options,true);
}
