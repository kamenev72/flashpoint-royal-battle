/** Browser composition only. SDK, native adapters and controllers own admission and money. */
import {useEffect,useMemo,useState,useSyncExternalStore} from 'react';
import {address,getProgramDerivedAddress,type Address} from '@solana/kit';
import {
 admitLocalRehearsalProfile,admitDevnetProfile,readEndpoint,createPublicApiProfile,resolveApiEndpoint,requestApiJson,validateApiRequestOptions,
 DemoStartRequestSchema,createWalletAuthClient,createDemoApi,verifyChainTerms,
 decodeCanonical,owned,getPositionCodec,getReferrerLedgerCodec,findPositionPda,findReferrerLedgerPda,
 findAssociatedTokenPda,TOKEN_PROGRAM_ADDRESS,
 type LifecycleProfile,type LocalRehearsalProfileInput,type DemoRunSelection,type DemoApiBinding,type ApiEndpoint,
 keeperBonusRecords,type ImmutableTerms,type SocialRequestOptions,type BonusRecordsSource,walletChain,
} from '@flashpoint/client';
import {App,type AcceptedMarketContext,type AppClaims} from '../app';
import {copy} from '../copy';
import {createLocalWalletClient,createWalletAccess,WalletPanel} from '../wallet/wallet-panel';
import {createAuthController,type AuthController} from '../wallet/auth-controller';
import {createIndexedDbJournal,type IndexedDbJournal} from '../wallet/indexeddb-journal';
import {createPurchaseRuntime} from '../purchases/purchase-runtime';
import {createClaimRuntime,type ClaimRuntime} from '../claims/claim-runtime';
import {admitClaim,bonusClaimNeed,captureBonusRecords,captureNative,requireLifetime} from '../claims/claim-admission';
import {createDemoLifecycleController} from '../demo/lifecycle-controller';
import {createNativeChain,type NativeChain} from './native-chain';

export type PublicBootstrap=Readonly<{
 profile:LifecycleProfile;apiEndpoint:ApiEndpoint;nativeProfileDigest:string;
 runSelection:DemoRunSelection;tokenAccount?:Address;
}>;
export type HostPlatform=Readonly<{fetch?:typeof fetch;factory?:IDBFactory;signal?:AbortSignal}>;
const selectionSchema=DemoStartRequestSchema.pick({run_id:true,match_id:true,source_digest:true});
function refuse():never{throw Error('Local setup unavailable');}
function fields(value:unknown,required:readonly string[],optional:readonly string[]=[]):Record<string,unknown>{
 if(!value||typeof value!=='object'||Array.isArray(value)||Object.getPrototypeOf(value)!==Object.prototype)refuse();
 const descriptors=Object.getOwnPropertyDescriptors(value),keys=Reflect.ownKeys(value);
 if(keys.some(key=>typeof key!=='string'||!required.includes(key)&&!optional.includes(key))||required.some(key=>!Object.hasOwn(descriptors,key))||Object.values(descriptors).some(d=>!d.enumerable||!('value' in d)))refuse();
 return Object.fromEntries(Object.entries(descriptors).map(([key,d])=>[key,d.value]));
}
/** Explicit configuration selects transport; wire response metadata never does. */
function configuredOrigin(origin:string):ApiEndpoint{
 if(typeof origin!=='string')refuse();
 return origin.startsWith('https://')?createPublicApiProfile(origin):readEndpoint(origin);
}
/** Configured public pins are captured, not a proof of a current native bank. */
export function capturePublicBootstrap(input:unknown):PublicBootstrap{
 const value=fields(input,['schema_version','profile','api_endpoint','native_profile_digest','run_selection'],['mode','token_account']);
 if((value.schema_version!==1&&value.schema_version!==2)||typeof value.api_endpoint!=='string'||value.api_endpoint.length>256||typeof value.native_profile_digest!=='string'||!/^[a-f0-9]{64}$/.test(value.native_profile_digest))refuse();
 // V1 retains its exact local shape. V2 opts into only the fixed devnet profile.
 if(value.schema_version===1?Object.hasOwn(value,'mode'):value.mode!=='devnet')refuse();
 const profile=value.schema_version===1?admitLocalRehearsalProfile(value.profile as LocalRehearsalProfileInput):admitDevnetProfile(value.profile);
 const apiEndpoint=value.schema_version===2&&value.api_endpoint.startsWith('https://')?createPublicApiProfile(value.api_endpoint):readEndpoint(value.api_endpoint);
 const selection=fields(value.run_selection,['run_id','match_id','source_digest']),runSelection=Object.freeze(selectionSchema.parse(selection));
 const tokenAccount=value.token_account===undefined?undefined:typeof value.token_account==='string'?address(value.token_account):refuse();
 return Object.freeze({profile,apiEndpoint,nativeProfileDigest:value.native_profile_digest,runSelection,...(tokenAccount===undefined?{}:{tokenAccount})});
}
export async function readPublicBootstrap(origin:string,options:SocialRequestOptions={}):Promise<PublicBootstrap>{
 const endpoint=configuredOrigin(origin),captured=fields(options,[],['fetch','signal','timeoutMs']) as SocialRequestOptions;
 validateApiRequestOptions(captured);captured.signal?.throwIfAborted();
 const raw=await requestApiJson(endpoint,'/fp005-public-config.json',captured,undefined,undefined,65536);
 captured.signal?.throwIfAborted();const config=capturePublicBootstrap(raw);
 // Local and edge policies cannot be mixed before any native or browser owner.
 if((typeof endpoint==='string')!==(typeof config.apiEndpoint==='string'))refuse();
 return config;
}

/** Financial operations stay closed until a genuine complete source owner exists.
 * Lifecycle keeps its original read-only chain and checked-preparation debit port.
 * This facade refuses before reading caller arguments or invoking native ports.
 */
function financialPorts(chain:NativeChain,profile:LifecycleProfile):NativeChain{
 if(profile.mode!=='devnet')return chain;
 const unavailable=async()=>refuse();
 return Object.freeze({...chain,
  operationRpc:Object.freeze({...chain.operationRpc,sendTransaction:unavailable}),
  getChain:unavailable,quoteContext:unavailable,getNativeState:unavailable,
  getMandatoryDebits:unavailable,simulation:unavailable,
 });
}

/** The SDK's refusal of records that do not match the on-chain position (count, chain or winning shares). */
const refutedRecords=(error:unknown)=>error instanceof Error&&/^Rule-1 refused: (records do not match the position|too many records)$/.test(error.message);
/**
 * FP-064: the one production source of a wallet's rule-1 buy records: the keeper read API of
 * the owned local profile. The public edge answers 503 to every financial read, so a public
 * profile gets no source and fails closed: a rule-1 winner is not claimable with records (the
 * valve stays its own action once open).
 */
function productionBonusRecords(config:PublicBootstrap,options:Readonly<{fetch?:typeof fetch}>):BonusRecordsSource|undefined{
 return typeof config.apiEndpoint==='string'?keeperBonusRecords(config.apiEndpoint,{...options,programAddress:address(config.profile.programAddress)}):undefined;
}

/** No injectable admission/factory bypass: tests supply only fetch and IDB events. */
export async function loadProductionHost(origin:string,platform:HostPlatform={}){
 const currentOrigin=resolveApiEndpoint(configuredOrigin(origin)),ports=fields(platform,[],['fetch','factory','signal']) as HostPlatform;
 const options=ports.fetch===undefined?{}:{fetch:ports.fetch},config=await readPublicBootstrap(currentOrigin,{...options,...(ports.signal?{signal:ports.signal}:{})});
 ports.signal?.throwIfAborted();
 let disposed=false,generation=0,revision=0,walletGeneration=0,accepted:AcceptedMarketContext|null=null;
 let walletAccess:ReturnType<typeof createWalletAccess>|null=null,claim:ClaimRuntime|null=null;
 let journal:IndexedDbJournal|null=null,walletClient:ReturnType<typeof createLocalWalletClient>|null=null;
 let claims:AppClaims|undefined,unsubscribe:(()=>void)|null=null;
 let invalidateProfile:(()=>void)|null=null;
 let userPreparationAuth:AuthController|null=null;
 const listeners=new Set<()=>void>(),stop=new AbortController(),profile=config.profile;
 const getWallet=()=>disposed||stop.signal.aborted?null:walletAccess?.getWallet()??null,getVersion=()=>disposed||stop.signal.aborted?null:walletAccess?.getVersion()??null;
 const live=()=>{ports.signal?.throwIfAborted();if(disposed||stop.signal.aborted)refuse();};
 const contextCurrent=(context:AcceptedMarketContext,token:number)=>{live();if(accepted!==context||generation!==token)refuse();};
 const binding:DemoApiBinding={genesis:profile.expectedGenesisHash,program:profile.programAddress,profileDigest:config.nativeProfileDigest,operatorWallet:profile.roles.admin,roles:profile.roles};
 const sourceApi=createDemoApi(config.apiEndpoint,binding,options,profile);
 const readFreshSource=async(terms:ImmutableTerms)=>{
  live();const context=accepted,token=generation;
  if(!context||context.terms.marketId!==terms.marketId||context.terms.termsHash!==terms.termsHash||context.nativeTerms.original_terms.source_id!==7)refuse();
  const run=await sourceApi.readRun(config.runSelection,{signal:stop.signal});contextCurrent(context,token);
  const source=await sourceApi.readCurrentSource(run,{market_id:terms.marketId,terms_hash:terms.termsHash,native_terms:context.nativeTerms},{signal:stop.signal});
  contextCurrent(context,token);return source;
 };
 const readUserPreparation:NonNullable<Parameters<typeof createNativeChain>[0]['readUserPreparation']>=async selection=>{
  live();const context=accepted,token=generation,owner=userPreparationAuth;
  if(!owner)refuse();
  if(!context||selection.kind==='buy'&&(context.terms.marketId!==selection.terms.marketId||context.terms.termsHash!==selection.terms.termsHash))refuse();
  if(selection.kind==='claim'){
   const [market]=await getProgramDerivedAddress({programAddress:address(profile.programAddress),seeds:[new TextEncoder().encode('market'),Uint8Array.from(context.terms.marketId.match(/../g)!,b=>parseInt(b,16))]});
   contextCurrent(context,token);if(selection.market!==market)refuse();
  }
  return owner.access(async(bearer,signal,access)=>{
   if(access.session.wallet!==selection.wallet||!access.isCurrent())refuse();
   const combined=AbortSignal.any([signal,stop.signal]);
   if(selection.kind==='claim'){
    const bundle=await sourceApi.readClaimQuoteBundle(bearer,config.runSelection,{market_id:context.terms.marketId,terms_hash:context.terms.termsHash,wallet:selection.wallet,native_terms:context.nativeTerms},{signal:combined});
    contextCurrent(context,token);if(!access.isCurrent())refuse();
    return Object.freeze({preparation:bundle.preparation,runContextSlot:BigInt(bundle.run.context_slot)});
   }
   const run=await sourceApi.readRun(config.runSelection,{signal:combined});contextCurrent(context,token);
   const preparation=await sourceApi.readUserPreparation(bearer,run,{market_id:context.terms.marketId,terms_hash:context.terms.termsHash,kind:selection.kind,wallet:selection.wallet,native_terms:context.nativeTerms},{signal:combined});
   contextCurrent(context,token);if(!access.isCurrent())refuse();
   // Preserve the SDK-admitted run basis without replacing any held Original field.
   return Object.freeze({preparation,runContextSlot:BigInt(run.context_slot)});
  });
 };
 const readBuyQuoteBundle:NonNullable<Parameters<typeof createNativeChain>[0]['readBuyQuoteBundle']>=async selection=>{
  live();const context=accepted,token=generation,owner=userPreparationAuth;
  if(!owner||!context||context.terms.marketId!==selection.terms.marketId||context.terms.termsHash!==selection.terms.termsHash||context.nativeTerms.original_terms.source_id!==7)refuse();
  return owner.access(async(bearer,signal,access)=>{
   if(access.session.wallet!==selection.wallet||!access.isCurrent())refuse();
   const combined=AbortSignal.any([signal,stop.signal]);
   const bundle=await sourceApi.readBuyQuoteBundle(bearer,config.runSelection,{market_id:context.terms.marketId,terms_hash:context.terms.termsHash,wallet:selection.wallet,native_terms:context.nativeTerms},{signal:combined});
   contextCurrent(context,token);if(!access.isCurrent())refuse();
   return Object.freeze({source:bundle.source,preparation:bundle.preparation,runContextSlot:BigInt(bundle.run.context_slot)});
  });
 };
 const chain=createNativeChain({profile,rpcOptions:options,getWallet,getVersion,readFreshSource,readUserPreparation,readBuyQuoteBundle,onProfileUnavailable:()=>{
  if(stop.signal.aborted)return;stop.abort();invalidateProfile?.();
 },...(config.tokenAccount?{tokenAccountHint:config.tokenAccount}:{})});
 try{
  // Wallet discovery, auth and journal construction follow genuine account admission.
  await chain.admitProfile();live();
  const financial=financialPorts(chain,profile);
  journal=await createIndexedDbJournal(ports.factory===undefined?{}:{factory:ports.factory});live();
  const chainId=walletChain(profile);walletClient=createLocalWalletClient(chainId);walletAccess=createWalletAccess(walletClient,chainId);
  const selectedAccess=walletAccess,selectedClient=walletClient,selectedJournal=journal;
  const now=()=>BigInt(Math.floor(Date.now()/1000));
  const getAuthWallet=()=>disposed||stop.signal.aborted?null:selectedAccess.getAuthWallet();
  const authPolicy=typeof config.apiEndpoint==='string'?{origin:currentOrigin,genesis:profile.expectedGenesisHash,program:profile.programAddress,now}:{mode:'public-behind-edge' as const,origin:currentOrigin,domain:currentOrigin.slice('https://'.length),audience:'flashpoint-public-wallet-auth-v1' as const,genesis:profile.expectedGenesisHash,program:profile.programAddress,now};
  const originalAuth=createAuthController({client:createWalletAuthClient(resolveApiEndpoint(config.apiEndpoint),authPolicy,options),getWallet:getAuthWallet,now});
  userPreparationAuth=originalAuth;
  const exposedAccess=Object.freeze({...selectedAccess,getWallet,getVersion,getAuthWallet});
  let observedSession=originalAuth.state().session;
  const notify=()=>{observedSession=originalAuth.state().session;revision++;for(const listener of [...listeners])listener();};
  const pins={genesis:profile.expectedGenesisHash,program:address(profile.programAddress),mint:address(profile.mintAddress)},bonusRecords=productionBonusRecords(config,options);
  const makeClaim=()=>createClaimRuntime({journal:selectedJournal,rpc:financial.operationRpc,getWallet,getNativeState:financial.getNativeState,simulation:financial.simulation,getMandatoryDebits:financial.getMandatoryDebits,version:getVersion()??0,...(bonusRecords?{bonusRecords}:{})},pins);
  const purchase=createPurchaseRuntime({journal:selectedJournal,rpc:financial.operationRpc,getWallet,getChain:async terms=>{
   const context=accepted,token=generation;live();if(!context)refuse();
   const admitted=await financial.getChain(terms);contextCurrent(context,token);return admitted;
  },quoteContext:financial.quoteContext,getMandatoryDebits:financial.getMandatoryDebits});
  claim=makeClaim();
  let lifecycle:ReturnType<typeof createDemoLifecycleController>;
  const invalidateUnsigned=()=>{generation++;purchase.invalidate();claim?.invalidate();lifecycle?.invalidate();};
  const refreshCurrentClaims=(token:number)=>generation===token&&!disposed&&!stop.signal.aborted?refreshClaims().catch(()=>{}):Promise.resolve();
  const auth:AuthController=Object.freeze({state:()=>originalAuth.state(),invalidate(){originalAuth.invalidate();invalidateUnsigned();const token=generation;notify();void refreshCurrentClaims(token);},
   async login(){live();invalidateUnsigned();const token=generation,promise=originalAuth.login();notify();try{return await promise;}finally{notify();await refreshCurrentClaims(token);}},
   async logout(){invalidateUnsigned();const token=generation,promise=originalAuth.logout();notify();try{await promise;}finally{notify();void refreshCurrentClaims(token);}},
   access:originalAuth.access});
  lifecycle=createDemoLifecycleController({endpoint:config.apiEndpoint,profile,binding,auth,journal:selectedJournal,getWallet,getProfile:()=>disposed||stop.signal.aborted?null:profile,chain:chain.chainReads,getMandatoryDebits:chain.getLifecycleMandatoryDebits,apiOptions:options});
  invalidateProfile=()=>{accepted=null;claims=undefined;originalAuth.invalidate();invalidateUnsigned();walletGeneration++;notify();};
  async function refreshClaims(){
   if(profile.mode==='devnet'){claims=undefined;notify();return;}
   const context=accepted,wallet=getWallet(),token=generation,currentClaim=claim!;
   if(!context||!wallet){claims=undefined;notify();return;}
   const walletAddress=address(wallet.address);
   const market=(await getProgramDerivedAddress({programAddress:pins.program,seeds:[new TextEncoder().encode('market'),Uint8Array.from(context.terms.marketId.match(/../g)!,b=>parseInt(b,16))]}))[0];
   if(disposed||accepted!==context||generation!==token||getWallet()!==wallet)return;
   const base={runtime:currentClaim,market,marketId:context.terms.marketId,referralBalance:null,pendingUnswept:null};
   claims=Object.freeze({...base,status:'loading'});notify();
   let status:AppClaims['status']='unavailable',referralBalance:bigint|null=null,reason:string|undefined,bonus:AppClaims['bonus'];
   try{
    const draft={kind:'settle_position' as const,market},snapshot=captureNative(await financial.getNativeState(draft,walletAddress),draft);requireLifetime(snapshot,pins);
    if(!('marketAccount' in snapshot))refuse();
    const nativeMarket=await verifyChainTerms(snapshot.marketAccount,pins.program,context.terms),[positionKey,positionBump]=await findPositionPda({market,buyer:walletAddress},{programAddress:pins.program});
    owned(snapshot.position,positionKey,pins.program);const position=decodeCanonical(getPositionCodec(),snapshot.position.data);
    if(position.version!==1||position.bump!==positionBump||position.market!==market||position.authority!==wallet.address||nativeMarket.status!==2&&nativeMarket.status!==3)refuse();
    if(position.settled)status='settled';
    else{
     // A rule-1 winner is ready only once its records match the position; the valve is offered apart.
     const need=bonusClaimNeed(draft,snapshot);
     if(need==='waiting')reason=copy.claimBonusWaiting;
     else{
      if(need){reason=copy.claimBonusRecordsUnavailable;bonus=need.valveOpen?Object.freeze({valve:true}):undefined;}
      if(!need||bonusRecords){
       const records=need&&bonusRecords?captureBonusRecords(await bonusRecords.walletRecords(market,walletAddress),market,walletAddress,need.buyCount):null;
       // Records arrived: a refusal is about them only when the position refutes them. Any other
       // refusal is no reason to steer the winner to the smaller, irreversible valve.
       await admitClaim(draft,snapshot,walletAddress,pins,getVersion()??0,records).catch((error:unknown)=>{if(need&&!refutedRecords(error)){reason=undefined;bonus=undefined;}throw error;});
       status='ready';bonus=undefined;
      }
     }
    }
   }catch{/* An unavailable Position is never an invented zero or settled position. */}
   try{
    const recipient=config.tokenAccount??(await findAssociatedTokenPda({mint:pins.mint,owner:walletAddress,tokenProgram:TOKEN_PROGRAM_ADDRESS}))[0];
    const draft={kind:'claim_referral' as const,recipient,amount:10_000_000n},snapshot=captureNative(await financial.getNativeState(draft,walletAddress),draft);requireLifetime(snapshot,pins);
    if(!('ledger' in snapshot))refuse();
    const [ledgerKey,ledgerBump]=await findReferrerLedgerPda({referrer:walletAddress},{programAddress:pins.program});owned(snapshot.ledger,ledgerKey,pins.program);
    const ledger=decodeCanonical(getReferrerLedgerCodec(),snapshot.ledger.data);if(ledger.version!==1||ledger.bump!==ledgerBump||ledger.referrer!==wallet.address)refuse();referralBalance=ledger.balance;
   }catch{/* Unknown referral balance stays null; no unswept amount is inferred. */}
   if(disposed||generation!==token||accepted!==context||getWallet()!==wallet||claim!==currentClaim)return;
   claims=Object.freeze({...base,status,referralBalance,...(status==='unavailable'?{reason:reason??copy.claimDataUnavailable,...(bonus?{bonus}:{})}:{})});notify();
  }
  const acceptContext=(context:AcceptedMarketContext|null)=>{
   if(disposed||stop.signal.aborted||accepted===context)return;
   // The selected purchase market is independent of the operator's original
   // lifecycle run. Wallet/session/profile changes still invalidate all scopes.
   accepted=context;generation++;purchase.invalidate();claim?.invalidate();claims=undefined;notify();void refreshClaims().catch(()=>{});
  };
  unsubscribe=selectedAccess.subscribe(()=>{
   if(disposed||stop.signal.aborted)return;
   originalAuth.invalidate();invalidateUnsigned();walletGeneration++;claim=makeClaim();claims=undefined;notify();void refreshClaims().catch(()=>{});
  });
  const timer=setInterval(()=>{
   if(originalAuth.state().session!==observedSession){invalidateUnsigned();const token=generation;notify();void refreshCurrentClaims(token);}
  },1000);
  const dispose=()=>{
   if(disposed)return;disposed=true;accepted=null;originalAuth.invalidate();invalidateUnsigned();stop.abort();clearInterval(timer);unsubscribe?.();selectedAccess.dispose();selectedJournal.close();
   const disposable=selectedClient as typeof selectedClient&Partial<Disposable>;disposable[Symbol.dispose]?.();listeners.clear();ports.signal?.removeEventListener('abort',dispose);
  };
  ports.signal?.addEventListener('abort',dispose,{once:true});live();
  return Object.freeze({config,chain:financial,walletClient:selectedClient,walletAccess:exposedAccess,journal:selectedJournal,auth,purchase,lifecycle,demoMode:profile.mode,
   get claim(){return claim!;},acceptContext,subscribe:(listener:()=>void)=>{listeners.add(listener);return ()=>{listeners.delete(listener);};},revision:()=>revision,
   view:()=>({claims,walletGeneration,contextKey:profile.canonicalIdentity+':'+walletGeneration+':'+(auth.state().session?.sessionBinding??'anonymous')}),dispose});
 }catch(error){disposed=true;stop.abort();unsubscribe?.();walletAccess?.dispose();journal?.close();const disposable=walletClient as (NonNullable<typeof walletClient>&Partial<Disposable>)|null;disposable?.[Symbol.dispose]?.();throw error;}
}
export type ProductionSession=Awaited<ReturnType<typeof loadProductionHost>>;

function SessionWallet({host}:{host:ProductionSession}){
 useSyncExternalStore(host.subscribe,host.revision,host.revision);const state=host.auth.state(),[error,setError]=useState(false);
 async function login(){setError(false);try{await host.auth.login();}catch{setError(true);}}
 async function logout(){setError(false);try{await host.auth.logout();}catch{setError(true);}}
 return <><WalletPanel client={host.walletClient} access={host.walletAccess}/><section aria-label={copy.walletSignIn}>
  {state.status==='authenticated'?<button onClick={()=>void logout()}>{copy.signOut}</button>:<button disabled={state.status==='pending'||host.walletAccess.getAuthWallet()===null} onClick={()=>void login()}>{copy.walletSignIn}</button>}
  {error&&<p role="alert">{copy.walletSignInUnavailable}</p>}
 </section></>;
}
function SessionApp({host}:{host:ProductionSession}){
 useSyncExternalStore(host.subscribe,host.revision,host.revision);const view=host.view(),session=host.auth.state().session;
 const runtime=useMemo(()=>Object.freeze({...host.purchase,walletSlot:<SessionWallet host={host}/>}),[host,view.walletGeneration]);
 const canOperate=session?.wallet===host.config.profile.roles.admin&&host.walletAccess.getWallet()?.address===session.wallet;
 return <App endpoint={host.config.apiEndpoint} socialEndpoint={host.config.apiEndpoint} runtime={runtime} claims={view.claims} auth={host.auth} onAcceptedContext={host.acceptContext} experience demoMode={host.demoMode} demo={{controller:host.lifecycle,canOperate,contextKey:view.contextKey,unavailableReason:copy.operatorSignIn}}/>;
}
/** Main keeps the one QueryClient and App keeps the one query/router/ingress owner. */
export function ProductionHost({origin,readOnlyEndpoint=null,platform}:{origin:string;readOnlyEndpoint?:string|null;platform?:HostPlatform}){
 // Explicit read-only configuration never starts financial or browser owners.
 // Invalid explicit input remains explicit and cannot fall back to native mode.
 if(readOnlyEndpoint!==null){
  let endpoint:string;
  try{endpoint=readEndpoint(readOnlyEndpoint);}catch{return <App endpoint={null} unavailableMessage={copy.localSetupUnavailable}/>;}
  return <App endpoint={endpoint}/>;
 }
 return <NativeProductionHost key={origin} origin={origin} platform={platform}/>;
}
function NativeProductionHost({origin,platform}:{origin:string;platform?:HostPlatform}){
 const [state,setState]=useState<{host:ProductionSession|null;failed:boolean}>({host:null,failed:false});
 useEffect(()=>{
  const abort=new AbortController();let current=true,host:ProductionSession|null=null;setState({host:null,failed:false});
  void loadProductionHost(origin,{...platform,signal:abort.signal}).then(value=>{host=value;if(current)setState({host:value,failed:false});else value.dispose();}).catch(()=>{if(current)setState({host:null,failed:true});});
  return()=>{current=false;abort.abort();host?.dispose();};
 },[origin,platform]);
 return state.host?<SessionApp host={state.host}/>:<App endpoint={null} unavailableMessage={state.failed?copy.localSetupUnavailable:undefined}/>;
}
