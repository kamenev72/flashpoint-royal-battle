/** Browser composition of checked native preparation, auth and the existing journal. */
import {address,getProgramDerivedAddress,getU8Encoder,getU16Encoder,getU64Encoder,type Address} from '@solana/kit';
import {
 admitDevnetProfile,admitLocalRehearsalProfile,captureOperationIdentity,createDemoApi,
 createLifecycleRelayPort,findVaultPda,getActiveSlotSize,getMarketSize,
 getTokenCodec,hashBytes,prepareDemoLifecycleOperation,readPersistedOperation,
 reconcileOperation,broadcastOperation,requireLifecycleProfile,snapshotDemoLifecycleBinding,
 snapshotDemoLifecyclePreparation,snapshotLifecycleBinding,validateJournalRecord,
 type ApiEndpoint,type DemoApiBinding,type DemoApiOptions,type DemoCatalog,type DemoSession,
 type DemoAdvanceRequest,type DemoStartRequest,type DemoRunSelection,type DemoRunState,
 type DemoLifecyclePreparationHandle,type DemoLifecycleReviewIdentity,type DemoLifecycleStatus,
 type JournalPort,type JournalRecord,type LifecycleProfile,type LifecyclePacketBinding,
 type OperationIdentity,type OperationRpcPort,type PreparedOperation,type SignOnlyWallet,
} from '@flashpoint/client';
import {createTransactionController} from '../wallet/transaction-controller';
import type {AuthController,AuthAccessContext} from '../wallet/auth-controller';
import {mandatoryDebits,stable,type MandatoryDebitsRequest,type MandatoryDebitsResponse,type RentAccount} from '../purchases/purchase-admission';

type Immutable<T>=T extends readonly (infer V)[]?readonly Immutable<V>[]:T extends object?{readonly [K in keyof T]:Immutable<T[K]>}:T;
export type DemoLifecycleReview=Readonly<{
 id:string;scope:string;fingerprint:string;label:'reconstruction';
 intent:LifecyclePacketBinding['originalIntent'];runId:string;preparationId:string;
 mode:LifecyclePacketBinding['mode'];endpoint:string;profile:LifecyclePacketBinding['configuredProfile'];
 profileDigest:string;sourceDigest:string;expectedCursor:string;wallet:string;genesis:string;program:string;
 admittedContextSlot:string;blockhashContextSlot:string;blockhash:string;lastValidBlockHeight:string;
 computeUnitPriceMicroLamports:string;computeUnitLimit:number;
 solFee:bigint;rent:bigint;solTotal:bigint;payerLamports:bigint;canSign:true;
}>;
export type DemoLifecycleState=Readonly<{label:'reconstruction';run:Immutable<DemoRunState>|null;review:DemoLifecycleReview|null}>;
export type DemoLifecycleTracking=Readonly<{record:JournalRecord;native:Immutable<DemoLifecycleStatus>|null;nativeUnavailable:boolean}>;
export type DemoLifecycleDebitPort=(request:MandatoryDebitsRequest,preparation?:DemoLifecyclePreparationHandle)=>Promise<MandatoryDebitsResponse>;
export type DemoLifecycleReadinessPort=(minContextSlot:bigint)=>Promise<Readonly<{confirmedHeight:bigint;finalizedSlot:bigint}>>;
export type DemoLifecycleControllerOptions=Readonly<{
 endpoint:ApiEndpoint;profile:LifecycleProfile;binding:DemoApiBinding;auth:AuthController;journal:JournalPort;
 getWallet:()=>SignOnlyWallet|null;getProfile:()=>LifecycleProfile|null;
 chain:Pick<OperationRpcPort,'getGenesisHash'|'getSignatureStatus'|'getTransaction'>&Readonly<{getLifecycleReadiness?:DemoLifecycleReadinessPort}>;
 getMandatoryDebits:DemoLifecycleDebitPort;
 apiOptions?:Omit<DemoApiOptions,'currentSession'>;
}>;
export type DemoLifecycleController=Readonly<{
 read:()=>DemoLifecycleState;invalidate:()=>void;
 catalog:()=>Promise<DemoCatalog>;readRun:(selection:DemoRunSelection)=>Promise<DemoRunState>;
 startRun:(input:DemoStartRequest)=>Promise<DemoRunState>;advanceRun:(input:DemoAdvanceRequest)=>Promise<DemoRunState>;
 prepare:(input:Readonly<{intentId:string;computeUnitPriceMicroLamports:string}>)=>Promise<DemoLifecycleReview>;
 submit:(review:DemoLifecycleReview)=>Promise<JournalRecord>;list:()=>Promise<readonly JournalRecord[]>;
 track:(id:string)=>Promise<DemoLifecycleTracking>;resend:(id:string)=>Promise<JournalRecord>;
}>;
type Active={review:DemoLifecycleReview;prepared:PreparedOperation;handle:DemoLifecyclePreparationHandle;
 identity:OperationIdentity;context:AuthAccessContext;wallet:SignOnlyWallet;walletAddress:Address;
 generation:number;run:DemoRunState;request:MandatoryDebitsRequest;economics:string;cap:bigint};
type OperationScope={generation:number;run:DemoRunState|null;wallet:SignOnlyWallet|null;walletAddress:Address|null;
 authSession:AuthAccessContext['session']|null};
type SessionScope=OperationScope&{session:DemoSession;context:AuthAccessContext;signal:AbortSignal;reviewed?:Active};
const encoder=new TextEncoder();
const U64_MAX=(1n<<64n)-1n;
// Model reserve: ~77 block heights for measured post-read/persist/flight, plus 19 spare.
const LOCAL_PRESIGN_HEIGHT_RESERVE=96n,LOCAL_READINESS_TIMEOUT_MS=20_000,LOCAL_READINESS_POLL_MS=250;
function refuse():never{throw Error('Lifecycle review unavailable');}
function exactHeight(value:unknown):bigint{
 if(typeof value!=='bigint'||value<0n||value>U64_MAX)refuse();return value;
}
function exactHeightDecimal(value:unknown):bigint{
 if(typeof value!=='string'||!/^(0|[1-9][0-9]*)$/.test(value))refuse();
 return exactHeight(BigInt(value));
}
function ownData(object:object,name:string):unknown{
 const descriptor=Object.getOwnPropertyDescriptor(object,name);
 if(!descriptor?.enumerable||!('value' in descriptor))refuse();return descriptor.value;
}
function frozen<T>(value:T):T{
 if(value!==null&&typeof value==='object'){for(const item of Object.values(value))frozen(item);Object.freeze(value);}return value;
}
function requestFor(prepared:PreparedOperation,minContextSlot:bigint,rentAccounts:readonly RentAccount[]):MandatoryDebitsRequest{
 return frozen({messageBase64:prepared.messageBase64,messageSha256:prepared.messageSha256,payer:prepared.payer,genesis:prepared.genesisHash,minContextSlot,rentAccounts:rentAccounts.map(account=>({...account}))});
}
function sameCausalRun(previous:DemoRunState,current:DemoRunState):boolean{
 const {context_slot:oldSlot,...old}=previous,{context_slot:newSlot,...next}=current;
 return BigInt(newSlot)>=BigInt(oldSlot)&&stable(old)===stable(next);
}

/** Share the existing generated rent footprint; it grants no signing or account admission. */
export async function demoLifecycleRentFootprint(binding:LifecyclePacketBinding,payer:string,profile:LifecycleProfile,requireLive:()=>void):Promise<RentAccount[]>{
 if(binding.originalIntent.action.kind!=='create_then_pause')return [];
 const intent=binding.originalIntent,terms=intent.original_terms,programAddress=address(profile.programAddress);
 const bytes=(hex:string)=>Uint8Array.from(hex.match(/../g)!,byte=>parseInt(byte,16));
 const [market]=await getProgramDerivedAddress({programAddress,seeds:[encoder.encode('market'),bytes(intent.market_id)]});requireLive();
 const [slot]=await getProgramDerivedAddress({programAddress,seeds:[encoder.encode('slot'),getU8Encoder().encode(terms.source_id),getU64Encoder().encode(BigInt(terms.fixture_id)),getU16Encoder().encode(terms.template_id),bytes(intent.question_key)]});requireLive();
 const [vault]=await findVaultPda({market},{programAddress});requireLive();
 return [{kind:'market',address:market,payer,space:getMarketSize()},{kind:'activeSlot',address:slot,payer,space:getActiveSlotSize()},{kind:'marketVault',address:vault,payer,space:getTokenCodec().fixedSize}];
}

export function createDemoLifecycleController(options:DemoLifecycleControllerOptions):DemoLifecycleController{
 const profile=requireLifecycleProfile(ownData(options,'profile'));
 const auth=ownData(options,'auth') as AuthController,journal=ownData(options,'journal') as JournalPort;
 const getWallet=ownData(options,'getWallet') as DemoLifecycleControllerOptions['getWallet'];
 const getProfile=ownData(options,'getProfile') as DemoLifecycleControllerOptions['getProfile'];
 const getMandatoryDebits=ownData(options,'getMandatoryDebits') as DemoLifecycleControllerOptions['getMandatoryDebits'];
 if(typeof getWallet!=='function'||typeof getProfile!=='function'||typeof getMandatoryDebits!=='function')refuse();
 const suppliedChain=ownData(options,'chain') as DemoLifecycleControllerOptions['chain'];
 if(!suppliedChain||Object.getPrototypeOf(suppliedChain)!==Object.prototype
  ||Reflect.ownKeys(suppliedChain).some(name=>typeof name!=='string'||!['getGenesisHash','getLifecycleReadiness','getSignatureStatus','getTransaction'].includes(name)))refuse();
 const genesisMethod=ownData(suppliedChain,'getGenesisHash') as OperationRpcPort['getGenesisHash'];
 const hasReadiness=Object.hasOwn(suppliedChain,'getLifecycleReadiness');
 const readinessMethod=hasReadiness?ownData(suppliedChain,'getLifecycleReadiness') as DemoLifecycleReadinessPort:undefined;
 const statusMethod=ownData(suppliedChain,'getSignatureStatus') as OperationRpcPort['getSignatureStatus'];
 const receiptMethod=Object.hasOwn(suppliedChain,'getTransaction')?ownData(suppliedChain,'getTransaction') as NonNullable<OperationRpcPort['getTransaction']>:undefined;
 if(typeof genesisMethod!=='function'||profile.mode==='local-rehearsal'&&typeof readinessMethod!=='function'
  ||hasReadiness&&typeof readinessMethod!=='function'||typeof statusMethod!=='function'||receiptMethod!==undefined&&typeof receiptMethod!=='function')refuse();
 // Capture only genuine read methods. No injected RPC send method reaches a relay.
 const chain={getGenesisHash:()=>genesisMethod.call(suppliedChain),...(readinessMethod?{getLifecycleReadiness:(minimum:bigint)=>readinessMethod.call(suppliedChain,minimum)}:{}),getSignatureStatus:(...args:Parameters<typeof statusMethod>)=>statusMethod.call(suppliedChain,...args),
  ...(receiptMethod?{getTransaction:(...args:Parameters<typeof receiptMethod>)=>receiptMethod.call(suppliedChain,...args)}:{})};
 const binding=ownData(options,'binding') as DemoApiBinding;
 let ephemeral:SessionScope|null=null;
 const api=createDemoApi(ownData(options,'endpoint') as ApiEndpoint,binding,{...(options.apiOptions??{}),currentSession:()=>{
  try{if(ephemeral){requireSessionScope(ephemeral);return ephemeral.session;}}catch{/* Withdrawn operation scope cannot authorize another POST. */}return null;
 }},profile);
 let generation=0,run:DemoRunState|null=null,active:Active|null=null;
 const invalidate=()=>{generation++;active=null;};
 function callbacksCurrent():void{
  if(ownData(options,'getWallet')!==getWallet||ownData(options,'getProfile')!==getProfile||ownData(options,'getMandatoryDebits')!==getMandatoryDebits)refuse();
 }
 function profileCurrent():void{
  callbacksCurrent();const selected=getProfile();if(!selected||requireLifecycleProfile(selected).canonicalIdentity!==profile.canonicalIdentity)refuse();
 }
 function epochCurrent(token:number,selectedRun:DemoRunState,context:AuthAccessContext,wallet:SignOnlyWallet,walletAddress:Address):void{
  profileCurrent();if(generation!==token||run!==selectedRun||!context.isCurrent()||context.session.wallet!==walletAddress
   ||getWallet()!==wallet||wallet.address!==walletAddress||walletAddress!==profile.roles.admin)refuse();
 }
 function current():Active|null{
  if(!active)return null;try{epochCurrent(active.generation,active.run,active.context,active.wallet,active.walletAddress);return active;}catch{return null;}
 }
 function captureOperationScope():OperationScope{
  const wallet=getWallet();return {generation,run,wallet,walletAddress:wallet===null?null:address(wallet.address),authSession:auth.state().session};
 }
 function requireOperationScope(scope:OperationScope):void{
  profileCurrent();if(generation!==scope.generation||run!==scope.run||auth.state().session!==scope.authSession
   ||getWallet()!==scope.wallet||scope.wallet!==null&&scope.wallet.address!==scope.walletAddress
   ||scope.walletAddress!==null&&scope.walletAddress!==scope.authSession?.wallet)refuse();
 }
 function requireSessionScope(scope:SessionScope):void{
  requireOperationScope(scope);if(!scope.context.isCurrent()||scope.signal.aborted||scope.context.session!==scope.authSession
   ||scope.reviewed&&current()!==scope.reviewed)refuse();
 }
 async function withSession<T>(call:(session:DemoSession,context:AuthAccessContext,signal:AbortSignal)=>Promise<T>,reviewed?:Active,operationScope=captureOperationScope()):Promise<T>{
  if(ephemeral!==null)refuse();
  requireOperationScope(operationScope);
  let capturedScope:SessionScope|null=null;
  try{return await auth.access(async(token,signal,context)=>{
   profileCurrent();if(!context.isCurrent()||signal.aborted||context.session.wallet!==profile.roles.admin)refuse();
   const session=frozen({schema_version:1 as const,token,wallet:context.session.wallet,session_binding:context.session.sessionBinding,
    session_version:String(context.session.sessionVersion),expires_at:String(context.session.expiresAt),resources:[...context.session.resources],genesis:profile.expectedGenesisHash,program:profile.programAddress});
   const scope={...operationScope,session,context,signal,reviewed};requireSessionScope(scope);if(ephemeral!==null)refuse();ephemeral=scope;capturedScope=scope;
   try{const value=await call(session,context,signal);requireSessionScope(scope);return value;}
   finally{if(ephemeral===scope)ephemeral=null;}
  });}finally{if(ephemeral===capturedScope)ephemeral=null;}
 }
 function relayFor(id:string,input:LifecyclePacketBinding,reviewed?:Active,operationScope?:OperationScope):OperationRpcPort{
  const original=snapshotLifecycleBinding(input),restored=original.mode==='devnet'?admitDevnetProfile(original.configuredProfile):admitLocalRehearsalProfile(original.configuredProfile);
  if(restored.canonicalIdentity!==profile.canonicalIdentity)refuse();
  return createLifecycleRelayPort(profile,original,{...chain,async sendTransaction(wire:Uint8Array):Promise<string>{
   if(operationScope)requireOperationScope(operationScope);
   const persisted=await readPersistedOperation(journal,id);
   if(operationScope)requireOperationScope(operationScope);
   if(stable(persisted.packet.lifecycleBinding)!==stable(original)||persisted.packet.wireBase64!==btoa(String.fromCharCode(...wire))
    ||reviewed&&(current()!==reviewed||stable(persisted.packet.messageBase64)!==stable(reviewed.prepared.messageBase64)))refuse();
   await withSession(async(session,context,signal)=>{
    if(reviewed&&(current()!==reviewed||context.generation!==reviewed.context.generation||context.session.sessionBinding!==reviewed.context.session.sessionBinding))refuse();
    if(reviewed)await api.submitIntent(session,reviewed.handle,persisted.packet,{signal});
    else await api.submitPersistedIntent(session,persisted.packet,{signal});
   },reviewed,operationScope);
   // A checked HTTP DTO does not preserve the native RPC send outcome. Chain
   // acceptance/finality is observed separately, never invented from HTTP 2xx.
   throw Error('Lifecycle relay outcome unknown');
  }});
 }
 return Object.freeze({
  read:()=>Object.freeze({label:'reconstruction' as const,run,review:current()?.review??null}),invalidate,
  catalog:()=>api.catalog(),
  async readRun(selection:DemoRunSelection){
   invalidate();const token=generation;run=null;
   const selected=await api.readRun(selection);if(generation!==token)refuse();run=selected;return selected;
  },
  async startRun(input:DemoStartRequest){
   invalidate();const token=generation;run=null;
   const selected=await withSession((session,_context,signal)=>api.startRun(session,input,{signal}));
   profileCurrent();if(generation!==token)refuse();run=selected;return selected;
  },
  async advanceRun(input:DemoAdvanceRequest){
   const previous=run;invalidate();const token=generation;if(!previous)refuse();
   const selected=await withSession((session,_context,signal)=>api.advanceRun(session,previous,input,{signal}));
   profileCurrent();if(generation!==token)refuse();run=selected;return selected;
  },
  async prepare(input:Readonly<{intentId:string;computeUnitPriceMicroLamports:string}>){
   const intentId=ownData(input,'intentId') as string,price=ownData(input,'computeUnitPriceMicroLamports') as string;
   invalidate();const token=generation,selectedRun=run,wallet=getWallet();
   if(!selectedRun||!wallet||typeof wallet.signTransaction!=='function')refuse();const walletAddress=address(wallet.address);
   let prepareStage:'session'|'binding'|'scope'|'journal'|'api'|'native'='session';
   try{return await withSession(async(session,context,signal)=>{
    prepareStage='binding';
    const requireLive=()=>epochCurrent(token,selectedRun,context,wallet,walletAddress);requireLive();
    prepareStage='scope';
    const scope='lifecycle_'+await hashBytes(encoder.encode(stable({profile:profile.canonicalIdentity,payer:walletAddress,run:selectedRun.run_id,intent:intentId})));requireLive();
    prepareStage='journal';
    const rows=(await journal.list()).map(validateJournalRecord);requireLive();
    if(rows.some(row=>row.scope===scope&&!['finalized','failed'].includes(row.state)))refuse();
    prepareStage='api';
    const handle=await api.prepareIntent(session,selectedRun,intentId,{consent_version:1,expected_cursor:selectedRun.cursor,compute_unit_price_micro_lamports:price},{signal});requireLive();
    prepareStage='native';
    const original=snapshotDemoLifecycleBinding(handle),native=snapshotDemoLifecyclePreparation(handle);
    let fingerprint=await hashBytes(encoder.encode(stable(original)));requireLive();
    let reviewIdentity:DemoLifecycleReviewIdentity=Object.freeze({payer:walletAddress,genesisHash:profile.expectedGenesisHash,reviewFingerprint:fingerprint,lifecycleProfile:profile,authGeneration:context.generation,sessionBinding:context.session.sessionBinding});
    const currentReview=()=>{try{requireLive();return reviewIdentity;}catch{return null;}};
    const provisional=await prepareDemoLifecycleOperation({preparation:handle,currentReview});requireLive();
    const rents=await demoLifecycleRentFootprint(original,walletAddress,profile,requireLive);requireLive();
    const request=requestFor(provisional,BigInt(original.admittedContextSlot),rents);
    const response=await (profile.mode==='devnet'?getMandatoryDebits(request,handle):getMandatoryDebits(request));requireLive();const debits=mandatoryDebits(request,response);
    if(debits.total===null||debits.balance===null||debits.fee===null||debits.rent===null||debits.balance<debits.total)refuse();
    fingerprint=await hashBytes(encoder.encode(stable({binding:original,messageSha256:provisional.messageSha256,payer:walletAddress,genesis:profile.expectedGenesisHash,economics:debits.economics,cap:debits.total})));requireLive();
    reviewIdentity=Object.freeze({...reviewIdentity,reviewFingerprint:fingerprint});
    const prepared=await prepareDemoLifecycleOperation({preparation:handle,currentReview});requireLive();
    if(prepared.messageBase64!==provisional.messageBase64||prepared.messageSha256!==provisional.messageSha256)refuse();
    const id='lifecycle_'+original.preparationId;
    const review:DemoLifecycleReview=frozen({id,scope,fingerprint,label:'reconstruction',intent:original.originalIntent,runId:original.runId,preparationId:original.preparationId,
     mode:original.mode,endpoint:original.endpoint,profile:original.configuredProfile,profileDigest:original.profileDigest,sourceDigest:original.sourceDigest,expectedCursor:original.expectedCursor,wallet:walletAddress,genesis:profile.expectedGenesisHash,program:profile.programAddress,
     admittedContextSlot:original.admittedContextSlot,blockhashContextSlot:original.blockhashContextSlot,blockhash:original.blockhash,lastValidBlockHeight:original.lastValidBlockHeight,computeUnitPriceMicroLamports:original.computeUnitPriceMicroLamports,computeUnitLimit:native.compute_unit_limit,
     solFee:debits.fee,rent:debits.rent,solTotal:debits.total,payerLamports:debits.balance,canSign:true});
    active={review,prepared,handle,identity:captureOperationIdentity({payer:walletAddress,genesisHash:profile.expectedGenesisHash,reviewFingerprint:fingerprint,lifecycleProfile:profile,lifecycleBinding:original}),context,wallet,walletAddress,generation:token,run:selectedRun,request,economics:debits.economics,cap:debits.total};
    return review;
   });}catch(error){try{console.debug('FP005_NORMAL_LIFECYCLE_NODE STAGE=prepare-refusal-'+prepareStage);}catch{}if(generation===token)invalidate();throw error;}
  },
  async submit(review:DemoLifecycleReview){
   const admitted=current();if(!admitted||review!==admitted.review)refuse();const token=admitted.generation;
   try{
    const latest=await api.readRun({run_id:admitted.run.run_id,match_id:admitted.run.match_id,source_digest:admitted.run.source_digest});
    if(current()!==admitted||!sameCausalRun(admitted.run,latest))refuse();
    const minimum=BigInt(latest.context_slot)>admitted.request.minContextSlot?BigInt(latest.context_slot):admitted.request.minContextSlot;
    const request=requestFor(admitted.prepared,minimum,admitted.request.rentAccounts);
    const response=await (profile.mode==='devnet'?getMandatoryDebits(request,admitted.handle):getMandatoryDebits(request));if(current()!==admitted)refuse();const debits=mandatoryDebits(request,response);
    if(debits.total!==admitted.cap||debits.balance===null||debits.balance<admitted.cap||debits.economics!==admitted.economics)refuse();
    if(profile.mode==='local-rehearsal'){
     const readReadiness=chain.getLifecycleReadiness;if(!readReadiness)refuse();
     const lastValid=exactHeightDecimal(review.lastValidBlockHeight),blockhashSlot=exactHeightDecimal(review.blockhashContextSlot);
     const heightMinimum=minimum>blockhashSlot?minimum:blockhashSlot,deadline=Date.now()+LOCAL_READINESS_TIMEOUT_MS;
     let timeout:ReturnType<typeof setTimeout>|undefined;
     try{await Promise.race([new Promise<never>((_resolve,reject)=>{timeout=setTimeout(()=>reject(Error('Lifecycle review unavailable')),LOCAL_READINESS_TIMEOUT_MS);}),
      (async()=>{for(;;){
       if(Date.now()>deadline||current()!==admitted)refuse();
       if(await chain.getGenesisHash()!==profile.expectedGenesisHash||current()!==admitted)refuse();
       const readiness=await readReadiness(heightMinimum);if(current()!==admitted)refuse();
       if(!readiness||typeof readiness!=='object'||Object.getPrototypeOf(readiness)!==Object.prototype
        ||Reflect.ownKeys(readiness).some(name=>name!=='confirmedHeight'&&name!=='finalizedSlot'))refuse();
       const height=exactHeight(ownData(readiness,'confirmedHeight')),finalizedSlot=exactHeight(ownData(readiness,'finalizedSlot'));
       if(await chain.getGenesisHash()!==profile.expectedGenesisHash||current()!==admitted||lastValid-height<LOCAL_PRESIGN_HEIGHT_RESERVE||Date.now()>deadline)refuse();
       if(finalizedSlot>=blockhashSlot)return;
       await new Promise(resolve=>setTimeout(resolve,LOCAL_READINESS_POLL_MS));if(current()!==admitted)refuse();
      }})(),
     ]);}finally{if(timeout!==undefined)clearTimeout(timeout);}
    }
   }catch(error){if(generation===token)invalidate();throw error;}
   const rpc=relayFor(review.id,admitted.prepared.lifecycleBinding!,admitted);
   const controller=createTransactionController({journal,rpc,getWallet,getIdentity:()=>current()===admitted?admitted.identity:null});
   try{return await controller.submit({id:review.id,scope:review.scope,prepared:admitted.prepared});}
   finally{if(active===admitted)invalidate();}
  },
  list:()=>journal.list(),
  async track(id:string){
   const stored=validateJournalRecord(await journal.get(id));if(stored.id!==id||!stored.lifecycleBinding)refuse();
   const record=stored.packet===null?stored:await reconcileOperation(journal,relayFor(id,stored.lifecycleBinding),id);
   let native:DemoLifecycleStatus|null=null;try{
    if(stored.packet!==null){const persisted=await readPersistedOperation(journal,id);if(persisted.record.packet!==stored.packet)refuse();native=await api.readPersistedIntent(persisted.packet);}
   }catch{/* Public native observation unavailable; original chain result remains. */}
   return Object.freeze({record,native,nativeUnavailable:native===null});
  },
  async resend(id:string){
   // Withdrawal during any durable read belongs to this explicit recovery attempt.
   const operationScope=captureOperationScope();
   const persisted=await readPersistedOperation(journal,id);if(!persisted.packet.lifecycleBinding)refuse();
   return broadcastOperation(journal,relayFor(id,persisted.packet.lifecycleBinding,undefined,operationScope),id);
  },
 });
}
