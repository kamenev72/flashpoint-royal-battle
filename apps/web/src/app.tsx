import {copy} from './copy';
import {useEffect,useLayoutEffect,useMemo,useRef,useState} from 'react';
import {flushSync} from 'react-dom';
import {isCancelledError,useQuery,useQueryClient} from '@tanstack/react-query';
import {readMarkets,resolveApiEndpoint,verifyNativeTerms,type ApiEndpoint,type MarketsProjection,type NativeTermsInput,type ImmutableTerms,type PreparedOperation,type JournalRecord} from '@flashpoint/client';
import {address,type Address} from '@solana/kit';
import {AppShell} from './components/app-shell';
import {DataState} from './components/data-state';
import {LiveHub,type LiveHubTimeline} from './home/live-hub';
import {marketDisplay,matchTeams,type MarketDisplay} from './display/teams';
import {settledSummary} from './display/roi-display';
import {marketModel,type ChainAdmission} from './markets/market-model';
import {useMarketAnalytics} from './api/market-queries';
import {MarketAnalyticsChart,MarketAnalyticsTabs} from './markets/market-view';
import {chartGoals,chartSettleSecond} from './markets/market-chart';
import {Button} from './components/ui/button';
import {Disclosure} from './components/ui/disclosure';
import {MarketShareActions} from './markets/market-tools';
import {YourPosition,modelSettlement} from './purchases/your-position';
import {TradePanel,type TradePanelProps} from './purchases/trade-panel';
import {currentModelStateKey,entryReceipt,MODEL_TICKET_COPY,modelAnswerIndex,modelStopKey,modelSettleOverlay,positionModel,sideMultiples,ticketTimeGate,useModelTicketGate} from './purchases/model-ticket';
import {behind,followTarget,positionRank,scriptMarketWindowAt,seqAtLeast,termsIdentity,useTimeSelector,type MatchTimeControl,type TimeAt,type TimeSnapshot} from './markets/time-control';
import type {ChartTimeline} from './markets/market-view';
import type {PurchaseDraft,ReviewSnapshot} from './purchases/trade-types';
export type {PurchaseDraft,ReviewSnapshot} from './purchases/trade-types';
import {Activity} from './operations/activity';
import {ClaimPanel} from './claims/claim-panel';
import {ClaimReview} from './claims/claim-review';
import type {ClaimRuntime} from './claims/claim-runtime';
import {usePurchaseFlow} from './flows/purchase-flow';
import {useClaimFlow} from './flows/claim-flow';
import {DemoOperatorPanel,type DemoOperatorPanelProps} from './demo/operator-panel';
import {MatchPicker} from './demo/match-picker';
import {ScenarioMap} from './demo/scenario-map';
import {capturedDemoModel} from './demo/model';
import type {DemoDisplayMode} from './social/accounting';
import type {AuthController} from './wallet/auth-controller';
import {SocialView} from './social/social-view';
import {ShareCard} from './social/share-card';
import {purchaseShareLink,type PurchaseShareCapture,type MarketCandidate} from './social/share-context';
import {createSnapshotIngress,type SnapshotIngressMetrics,type SnapshotIngressOptions} from './social/snapshot-ingress';
export type PurchaseRuntime=Readonly<{invalidate:()=>void;getPayer?:()=>string|null;getChain:(terms:ImmutableTerms)=>Promise<ChainAdmission>;quote:(draft:PurchaseDraft,chain:ChainAdmission)=>Promise<{review:ReviewSnapshot;prepared:PreparedOperation}>;submit:(id:string,scope:string,prepared:PreparedOperation)=>Promise<JournalRecord>;list:()=>Promise<readonly JournalRecord[]>;track:(id:string)=>Promise<void>;walletSlot?:React.ReactNode}>;
export type AppClaims=Readonly<{runtime:ClaimRuntime;market:Address;marketId:string;status:'loading'|'unavailable'|'ready'|'settled';reason?:string;bonus?:Readonly<{valve:boolean}>;referralBalance:bigint|null;pendingUnswept:bigint|null}>;
/** The sole selected query/catalogue owner exports only verified immutable terms. */
export type AcceptedMarketContext=Readonly<{nativeTerms:NativeTermsInput;terms:ImmutableTerms}>;
type CatalogueCapture=Readonly<{rows:readonly NativeTermsInput[]|null}>;
type BoundTerms=Readonly<{input:NativeTermsInput;semantic:string;terms:ImmutableTerms;display:MarketDisplay}>;
type TermsCache={values:Map<string,BoundTerms>;pending:Map<string,Promise<BoundTerms>>};
type PublishedModel=Readonly<{control:MatchTimeControl;runtime:PurchaseRuntime|undefined;projection:MarketsProjection;selected:string|null;stateKey:string;terms:ImmutableTerms|null;chain:ChainAdmission|null}>;
function semanticTerms(input:unknown):string|null {
 try{
  const sorted=(value:unknown):unknown=>value===null?['null']:Array.isArray(value)?['array',value.map(sorted)]:typeof value==='object'?['object',Object.keys(value).sort().map(key=>[key,sorted((value as Record<string,unknown>)[key])])]:typeof value==='bigint'?['bigint',value.toString()]:['scalar',typeof value,value];
  return JSON.stringify(sorted(input))??null;
 }catch{return null;}
}
function cachedTerms(cache:TermsCache,row:NativeTermsInput):BoundTerms|undefined {
 const value=cache.values.get(termsIdentity(row)),semantic=semanticTerms(row.original_terms);
 return semantic!==null&&value?.semantic===semantic?value:undefined;
}
/** Cache a proof together with its captured input; metadata is never admitted by its hash key alone. */
async function verifyCachedTerms(cache:TermsCache,row:NativeTermsInput):Promise<BoundTerms> {
 const hit=cachedTerms(cache,row);if(hit)return hit;
 const input=freezeCapture(structuredClone({market_id:row.market_id,terms_hash:row.terms_hash,question_key:row.question_key,original_terms:row.original_terms}));
 const key=termsIdentity(input),semantic=semanticTerms(input.original_terms);if(semantic===null)throw Error('Invalid terms metadata');
 const pendingKey=JSON.stringify([key,semantic]),pending=cache.pending.get(pendingKey);if(pending)return pending;
 const work=verifyNativeTerms(input,{mode:'direct'}).then(terms=>{const value=Object.freeze({input,semantic,terms,display:marketDisplay(input,terms)});cache.values.set(key,value);return value;}).finally(()=>{cache.pending.delete(pendingKey);});
 cache.pending.set(pendingKey,work);return work;
}
const selectedFromTime=(s:TimeSnapshot)=>s.selectedMarketId,sequenceFromTime=(s:TimeSnapshot)=>s.projectionSeq;
/** Frame subscriptions stay in leaves; App subscribes only to committed gates and selection. */
function TimeTicket({control,props}:{control:MatchTimeControl;props:TradePanelProps}){
 const market=control.markets.find(m=>m.marketId===props.terms?.marketId);
 const unborn=useTimeSelector(control,s=>Boolean(behind(s)&&market&&positionRank(s)<positionRank(market.birth)),false);
 return <TradePanel {...props} {...(unborn?{terms:null,displayQuestion:MODEL_TICKET_COPY.behind,outcomeLabels:[],outcomePrices:undefined,outcomeMultiples:undefined,review:null,currentFingerprint:null}: {})}/>;
}
function TimeRules({control,children}:{control:MatchTimeControl;children:React.ReactNode}){
 return useTimeSelector(control,behind,false)?<p>{MODEL_TICKET_COPY.behind}</p>:<>{children}</>;
}
function freezeCapture<T>(value:T):T {
 if(value!==null&&typeof value==='object'){for(const nested of Object.values(value))freezeCapture(nested);Object.freeze(value);}return value;
}
function captureCatalogue(input:readonly NativeTermsInput[]):CatalogueCapture {
 try{
  // Use the existing generated projection's finite market limit; no current state is supplied.
  if(!Array.isArray(input)||input.length===0||input.length>4096)throw Error('Catalogue bounds');
  const rows=structuredClone(input);
  if(rows.some(row=>row===null||typeof row!=='object'||typeof row.market_id!=='string')||new Set(rows.map(row=>row.market_id)).size!==rows.length)throw Error('Catalogue identity');
  return Object.freeze({rows:freezeCapture(rows)});
 }catch{return Object.freeze({rows:null});}
}
type SocialRoute=Readonly<{kind:'profile';wallet:string}|{kind:'leaderboard'}>;
type ReferrerAttribution=Readonly<{referrer:string|null;error:string|null}>;
function currentReferrer():ReferrerAttribution {
 const values=new URLSearchParams(location.search).getAll('referrer');
 if(values.length===0)return Object.freeze({referrer:null,error:null});
 try {
  if(values.length!==1||values[0]==='')throw Error('Invalid referrer');
  return Object.freeze({referrer:address(values[0]!),error:null});
 }catch{return Object.freeze({referrer:null,error:copy.invalidReferrerLink});}
}
function currentRoute():SocialRoute|null {
 if(location.pathname==='/leaderboard')return {kind:'leaderboard'};
 const profile=/^\/profiles?\/([1-9A-HJ-NP-Za-km-z]{32,44})$/.exec(location.pathname);
 return profile?{kind:'profile',wallet:profile[1]!}:null;
}
/** REST cache, immutable model, mutable draft, and durable journal remain separate owners. */
export function App({endpoint:configuredEndpoint,runtime,catalogue,claims,socialEndpoint,auth,onSnapshotMetrics,demo,experience=false,demoMode,onAcceptedContext,unavailableMessage,timeControl,modelPayoutDelta5}:{endpoint:ApiEndpoint|null;unavailableMessage?:string;runtime?:PurchaseRuntime;catalogue?:readonly NativeTermsInput[];claims?:AppClaims;socialEndpoint?:ApiEndpoint|null;auth?:AuthController;demo?:DemoOperatorPanelProps;experience?:boolean;demoMode?:DemoDisplayMode;onAcceptedContext?:(context:AcceptedMarketContext|null)=>void;timeControl?:MatchTimeControl;modelPayoutDelta5?:(marketId:string)=>ReadonlyMap<number,bigint|null>;onSnapshotMetrics?:(metrics:SnapshotIngressMetrics & Readonly<{chain_inflight:number;chain_highwater:number;chain_pending:boolean}>)=>void}) {
 const client=useQueryClient();
 // Validate the existing brand before query keys can inspect caller objects.
 const endpoint=useMemo(()=>{try{if(configuredEndpoint===null)return null;resolveApiEndpoint(configuredEndpoint);return configuredEndpoint;}catch{return null;}},[configuredEndpoint]);
 const endpointRefused=configuredEndpoint!==null&&endpoint===null;
 const tc=endpoint!==null?timeControl:undefined,gate=useModelTicketGate(tc);
 const timeSelected=useTimeSelector(tc,selectedFromTime,null),timeSequence=useTimeSelector(tc,sequenceFromTime,'');
 const cacheOwner=useRef<{control:MatchTimeControl|undefined;cache:TermsCache}>({control:tc,cache:{values:new Map(),pending:new Map()}});
 if(cacheOwner.current.control!==tc)cacheOwner.current={control:tc,cache:{values:new Map(),pending:new Map()}};
 const termsCache=cacheOwner.current.cache;
 const entryUrl=useRef(location.pathname+location.search);
 const [selectedShare,setSelectedShare]=useState<PurchaseShareCapture|null>(null);
 const [socialRoute,setSocialRoute]=useState<SocialRoute|null>(currentRoute);
 const [attribution,setAttribution]=useState<ReferrerAttribution>(currentReferrer);
 const [selectedPreview,setSelectedPreview]=useState<string|null>(null);
 const socialSource=useMemo(()=>{try{if(socialEndpoint===null)return null;const selected=socialEndpoint??endpoint??'';resolveApiEndpoint(selected);return selected;}catch{return null;}},[socialEndpoint,endpoint]);
 const [projection,setProjection]=useState<MarketsProjection|null>(null),[snapshotReady,setSnapshotReady]=useState(true);
 const ingress=useRef<ReturnType<typeof createSnapshotIngress>|null>(null),chainRefresh=useRef<(()=>void)|null>(null);
 const publishedModel=useRef<PublishedModel|null>(null);
 const rawModelPending=useRef(false);
 // Physical reads can outlive the effect that requested them. Keep their budget for App's lifetime.
 const chainBudget=useRef({inFlight:0,highwater:0,pending:false}),chainCompletion=useRef<(()=>void)|null>(null);
 const metricSink=useRef(onSnapshotMetrics);metricSink.current=onSnapshotMetrics;
 const direct=!endpointRefused&&endpoint===null&&catalogue!==undefined;
 // Capture before verification's first await, retaining the caller's original identity separately.
 const captured=useMemo(()=>direct?captureCatalogue(catalogue!):null,[direct,catalogue]);
 const [directRows,setDirectRows]=useState<Readonly<{capture:CatalogueCapture;rows:readonly NativeTermsInput[]}>|null>(null),[sourceError,setSourceError]=useState<string|null>(null);
 const query=useQuery({queryKey:['markets',endpoint],queryFn:({signal})=>readMarkets(endpoint!,{signal}),enabled:endpoint!==null,retry:false,refetchInterval:endpoint===null?false:10_000});
 const [termsState,setTerms]=useState<ImmutableTerms|null>(null),[chain,setChain]=useState<ChainAdmission|null>(null),[legacySelected,setSelected]=useState<string|null>(/^\/markets\/([a-f0-9]{64})$/.exec(location.pathname)?.[1]??null);
 const adopted=useRef<{control:MatchTimeControl|undefined;id:string|null}>({control:tc,id:null});if(adopted.current.control!==tc)adopted.current={control:tc,id:null};
 if(tc&&projection&&seqAtLeast(projection.cursor.seq,timeSequence))adopted.current.id=timeSelected;
 const selected=tc?adopted.current.id:legacySelected;
 const [outcomeSearch,setOutcomeSearch]=useState(()=>location.search);
 const generation=useRef(0);
 const [displayMap,setDisplayMap]=useState<ReadonlyMap<string,MarketDisplay>>(new Map());
 const finalizedOrder=useRef<string[]>([]);
 const [,setExpiryTick]=useState(0);
 // Purchase and claim runtimes share the same durable journal; claim-only App uses its runtime.
 const journal=runtime??claims?.runtime;
 const row=direct?undefined:projection?.markets.find(m=>m.market_id===selected)??(!tc&&selected===null?projection?.markets[0]:undefined);
 const terms=tc?(row?cachedTerms(termsCache,row)?.terms??null:null):termsState;
 const purchase=usePurchaseFlow({runtime,journal,chain,terms,attribution,getGeneration:()=>generation.current,getAdmissionReason:()=>model.admissionReason,ingressReady:()=>{
  if(ingress.current&&!ingress.current.admissionReady())return false;
  if(!tc)return true;
  const admitted=publishedModel.current,snapshot=tc.getSnapshot();
  return !rawModelPending.current&&!!admitted&&admitted.control===tc&&admitted.runtime===runtime&&admitted.chain!==null&&admitted.terms!==null&&!snapshot.dragging&&!snapshot.held&&admitted.projection.cursor.seq===snapshot.projectionSeq&&admitted.selected===snapshot.selectedMarketId&&admitted.stateKey===currentModelStateKey(tc)&&admitted.chain.modelStateKey===admitted.stateKey&&admitted.chain.terms.marketId===admitted.terms.marketId&&admitted.chain.terms.termsHash===admitted.terms.termsHash;
 },publicWallet:runtime?.getPayer?.()??null,getModelStateKey:tc?()=>currentModelStateKey(tc):undefined,getShareContext:()=>shownRow&&shownDisplay?.verified?{question:shownDisplay.question,match:matchTeams(shownRow.original_terms).names.join(' vs '),outcomes:shownDisplay.outcomes}:undefined});
 const {review,records,error,quote,sign,invalidate,track}=purchase;
 const currentJournal=useRef(purchase.journal);currentJournal.current=purchase.journal;
 const lastModelJournal=useRef({control:tc,source:journal,revision:gate?.entries?.revision??null});
 useEffect(()=>{
  const previous=lastModelJournal.current,revision=gate?.entries?.revision??null;
  lastModelJournal.current={control:tc,source:journal,revision};
  // MODEL reset keeps App and its journal owner alive; only reset-to-empty re-lists it.
  if(!tc||!journal||!gate?.entries||gate.invalid||gate.entries.entries.length!==0||previous.control!==tc||previous.source!==journal||previous.revision===null||revision===null||revision<=previous.revision)return;
  let active=true;const journalToken=currentJournal.current.getGeneration();
  const current=()=>{
   if(!active||currentJournal.current.source!==journal||currentJournal.current.getGeneration()!==journalToken)return false;
   try{const entries=tc.getEntries();return entries.revision===revision&&entries.entries.length===0;}catch{return false;}
  };
  void journal.list().then(rows=>{if(current())currentJournal.current.setRecords(rows);}).catch(()=>{if(current())currentJournal.current.setError(copy.journalUnavailable);});
  return()=>{active=false;};
 },[tc,journal,gate?.entries?.revision,gate?.entries?.entries.length,gate?.invalid]);
 const {claimReview,claimPanelGeneration,prepareClaim,signClaim,invalidateClaim,disposeClaim}=useClaimFlow({claims,getSettlementMatches:()=>settlementMatches,journal:purchase.journal});
 const rows=direct?(directRows?.capture===captured?directRows.rows:[]):projection?.markets;
 // Archive ticks do not change the immutable terms or the draft's DOM owner.
 const rowKey=(input:NativeTermsInput)=>tc?termsIdentity(input):JSON.stringify([input.market_id,input.terms_hash,input.question_key,input.original_terms]);
 const termsKey=row?rowKey(row):null,termsSemantic=tc&&row?semanticTerms(row.original_terms):null;
 const chainContext=useRef<string|null>(null);
 useLayoutEffect(()=>{
  invalidateClaim();
  return disposeClaim;
 },[claims?.runtime,claims?.market,claims?.marketId,claims?.status,claims?.referralBalance,selected,endpoint,captured,termsKey,runtime]);
 useLayoutEffect(()=>{
  // MODEL projection, selected verified terms and chain have one publication owner below.
  // Its live tuple fences a quote before this effect can run for a new selection.
  if(tc)return()=>{generation.current++;runtime?.invalidate();};
  const token=++generation.current;invalidate();chainContext.current=null;setChain(null);setTerms(null);setSourceError(null);setDirectRows(null);
  if(direct){
   if(!captured?.rows)setSourceError(copy.catalogueUnverified);
   else void Promise.all(captured.rows.map(input=>verifyNativeTerms(input,{mode:'direct'}))).then(verified=>{
    if(generation.current!==token)return;
    setDirectRows({capture:captured,rows:captured.rows!});
    setDisplayMap(new Map(captured.rows!.map((input,index)=>[JSON.stringify([input.market_id,input.terms_hash,input.question_key,input.original_terms]),marketDisplay(input,verified[index]!)])));
    const index=selected===null?0:captured.rows!.findIndex(input=>input.market_id===selected);
    if(index<0){setSourceError(copy.marketMissing);return;}setTerms(verified[index]!);
   }).catch(()=>{if(generation.current===token)setSourceError(copy.catalogueUnverified);});
  }else if(row)void verifyNativeTerms(row).then(t=>{if(generation.current===token){setTerms(t);setDisplayMap(current=>new Map(current).set(termsKey!,marketDisplay(row,t)));}}).catch(()=>{if(generation.current===token)setSourceError(copy.termsChainUnverified);});
  return()=>{generation.current++;runtime?.invalidate();};
 },[termsKey,termsSemantic,selected,runtime,endpoint,captured,tc]);
 useEffect(()=>{
  if(!tc)return;let cancelled=false;
  void Promise.all(tc.markets.map(m=>verifyCachedTerms(termsCache,m.terms))).then(values=>{if(cancelled||cacheOwner.current.cache!==termsCache)return;setDisplayMap(current=>{const next=new Map(current);for(const value of values)next.set(termsIdentity(value.input),value.display);return next;});}).catch(()=>{/* Selected input has its own fail-closed error owner. */});
  return()=>{cancelled=true;};
 },[tc]);
 // Display verification keeps the exact ingress-frozen rows and never changes money generation.
 const displayKey=direct?null:JSON.stringify(projection?.markets.map(input=>[input.market_id,input.terms_hash,input.question_key,input.original_terms])??[]);
 useEffect(()=>{
  if(direct||tc)return;let cancelled=false;const capturedRows=(projection?.markets??[]).filter(input=>JSON.stringify([input.market_id,input.terms_hash,input.question_key,input.original_terms])!==termsKey);
  void Promise.all(capturedRows.map(async input=>{const key=JSON.stringify([input.market_id,input.terms_hash,input.question_key,input.original_terms]);try{return [key,marketDisplay(input,await verifyNativeTerms(input))] as const;}catch{return null;}})).then(entries=>{if(!cancelled)setDisplayMap(current=>{const next=new Map(entries.filter((entry):entry is NonNullable<typeof entry>=>entry!==null));if(termsKey!==null&&current.has(termsKey))next.set(termsKey,current.get(termsKey)!);return next;});});
  return()=>{cancelled=true;};
 },[displayKey,direct,termsKey,tc]);
 // One cache-completion owner validates full snapshots before coalescing their display.
 const currentTerms=useRef(terms);currentTerms.current=terms;
 useEffect(()=>{
  let active=true,sequence=0;const budget=chainBudget.current,cache=client.getQueryCache();
  let acceptedModel:MarketsProjection|null=null,acceptedVersion=0,modelTicket=0,modelRawVersion=0,modelRequestRawVersion=0,modelRequestKey:string|null=null,modelPending:(()=>void)|null=null,modelFallback:number|null=null;
  let lastSelected=tc?.getSnapshot().selectedMarketId??null;
  setProjection(null);setSnapshotReady(true);publishedModel.current=null;rawModelPending.current=false;
  const emit=()=>{if(active&&owner){if(!tc)setSnapshotReady(owner.admissionReady());metricSink.current?.({...owner.metrics(),chain_inflight:budget.inFlight,chain_highwater:budget.highwater,chain_pending:budget.pending});}};
  const requestFallback=(callback:FrameRequestCallback)=>typeof window.requestAnimationFrame==='function'?window.requestAnimationFrame(callback):window.setTimeout(()=>callback(performance.now()),16);
  const cancelModelFallback=()=>{if(modelFallback!==null){if(typeof window.cancelAnimationFrame==='function')window.cancelAnimationFrame(modelFallback);else window.clearTimeout(modelFallback);modelFallback=null;}};
  const modelCurrent=(ticket:number,next:MarketsProjection,selectedId:string|null,stateKey:string)=>{
   if(!active||modelTicket!==ticket||modelRequestRawVersion!==modelRawVersion||acceptedModel!==next||!owner?.admissionReady()||document.visibilityState==='hidden'||!tc)return false;
   const snapshot=tc.getSnapshot();
   return snapshot.projectionSeq===next.cursor.seq&&snapshot.selectedMarketId===selectedId&&currentModelStateKey(tc)===stateKey;
  };
  const publishModel=(ticket:number,next:MarketsProjection,selectedId:string|null,stateKey:string,bound:BoundTerms|null,current:ChainAdmission|null)=>{
   if(!modelCurrent(ticket,next,selectedId,stateKey))return;
   const context=current?JSON.stringify([current.terms,current.status,current.epoch,current.genesis,current.sourceHealthy,modelStopKey(current.modelStateKey)]):null;
   // This is the only MODEL publication owner: public projection and matching economics
   // either enter React together or the public projection is visibly nonactionable.
   publishedModel.current={control:tc!,runtime,projection:next,selected:selectedId,stateKey,terms:bound?.terms??null,chain:current};
   rawModelPending.current=false;
   flushSync(()=>{
    if(chainContext.current!==context)invalidate();chainContext.current=context;
    if(current)setSourceError(null);
    setProjection(next);setChain(current);setSnapshotReady(current!==null);
   });
  };
  const requestModel=(force=false)=>{
   if(!tc||!acceptedModel||!active)return;
   const next=acceptedModel,snapshot=tc.getSnapshot(),stateKey=currentModelStateKey(tc),selectedId=snapshot.selectedMarketId;
   if(snapshot.projectionSeq!==next.cursor.seq||stateKey===undefined)return;
   const key=JSON.stringify([acceptedVersion,selectedId,stateKey]);
   if(!force&&key===modelRequestKey)return;
   modelRequestKey=key;modelRequestRawVersion=modelRawVersion;const ticket=++modelTicket;cancelModelFallback();
   // MODEL's immediate local chain normally resolves before paint. A slow or failed
   // read still exposes a *new public frame* by the next paint, without an old chain.
   // A tick-only reprice keeps the prior review visible but nonactionable until its
   // fresh chain arrives; its live state key already closes quote and sign admission.
   const prior=publishedModel.current,newPublicFrame=prior?.control!==tc||prior.runtime!==runtime||prior.projection!==next||prior.selected!==selectedId;
   if(newPublicFrame)modelFallback=requestFallback(()=>{modelFallback=null;publishModel(ticket,next,selectedId,stateKey,null,null);});
   const row=next.markets.find(item=>item.market_id===selectedId);
   if(!row||!runtime||next.context_slot===null){publishModel(ticket,next,selectedId,stateKey,null,null);cancelModelFallback();return;}
   void verifyCachedTerms(termsCache,row).then(bound=>{
    if(!modelCurrent(ticket,next,selectedId,stateKey))return;
    const launchModel=()=>{
     if(!modelCurrent(ticket,next,selectedId,stateKey))return;
     if(budget.inFlight>=8){modelPending=launchModel;budget.pending=true;emit();return;}
     budget.inFlight++;budget.highwater=Math.max(budget.highwater,budget.inFlight);emit();
     void runtime.getChain(bound.terms).then(current=>{
      if(!modelCurrent(ticket,next,selectedId,stateKey))return;
      const matches=current.terms.marketId===bound.terms.marketId&&current.terms.termsHash===bound.terms.termsHash&&current.modelStateKey===stateKey&&current.contextSlot===BigInt(next.context_slot!);
      publishModel(ticket,next,selectedId,stateKey,bound,matches?current:null);cancelModelFallback();
     }).catch(()=>{if(modelCurrent(ticket,next,selectedId,stateKey)){publishModel(ticket,next,selectedId,stateKey,bound,null);cancelModelFallback();}})
      .finally(()=>{budget.inFlight--;chainCompletion.current?.();});
    };
    launchModel();
   }).catch(()=>{if(modelCurrent(ticket,next,selectedId,stateKey)){setSourceError(copy.termsChainUnverified);publishModel(ticket,next,selectedId,stateKey,null,null);cancelModelFallback();}});
  };
  const launch=()=>{
   const requestedTerms=currentTerms.current;if(!active||!runtime||!requestedTerms)return;
   if(budget.inFlight>=8){budget.pending=true;emit();return;}
   const request=sequence,token=generation.current;budget.inFlight++;budget.highwater=Math.max(budget.highwater,budget.inFlight);emit();
   void runtime.getChain(requestedTerms).then(current=>{
    if(!active||generation.current!==token||request!==sequence)return;
    // MODEL sub-minute ticks (FP-060, operator 2026-10-25) re-price without invalidating the draft; a stale tick's review stays blocked by its key.
    const context=JSON.stringify([current.terms,current.status,current.epoch,current.genesis,current.sourceHealthy,modelStopKey(current.modelStateKey)]);
    if(chainContext.current!==context)invalidate();chainContext.current=context;setChain(current);
    if(endpoint===null&&document.visibilityState!=='hidden')setSnapshotReady(true);
   }).catch(()=>{if(active&&generation.current===token&&request===sequence){invalidate();setChain(null);}})
    .finally(()=>{budget.inFlight--;chainCompletion.current?.();});
  };
  const complete=()=>{if(!active)return;if(budget.pending){budget.pending=false;if(tc){const latest=modelPending;modelPending=null;latest?.();}else launch();}emit();};chainCompletion.current=complete;
  const refresh=()=>{if(tc){requestModel();return;}sequence++;launch();};chainRefresh.current=refresh;
  // MODEL commits remain discrete, but their admitted projection must reach React
  // before a new cutoff can paint against the previous market. Native validation
  // and visibility barriers stay owned by the same ingress.
  let modelFrameId=0;const modelFrames=new Map<number,FrameRequestCallback>();
  const requestDisplay:SnapshotIngressOptions['requestFrame']=tc?callback=>{const id=++modelFrameId;modelFrames.set(id,callback);queueMicrotask(()=>{const run=modelFrames.get(id);modelFrames.delete(id);run?.(performance.now());});return id;}:callback=>typeof window.requestAnimationFrame==='function'?window.requestAnimationFrame(callback):window.setTimeout(()=>callback(performance.now()),16);
  const cancelDisplay:SnapshotIngressOptions['cancelFrame']=tc?handle=>{modelFrames.delete(handle);}:handle=>typeof window.cancelAnimationFrame==='function'?window.cancelAnimationFrame(handle):window.clearTimeout(handle);
  const owner=endpoint===null?null:createSnapshotIngress({requestFrame:requestDisplay,cancelFrame:cancelDisplay,publish:next=>{if(active){if(tc){acceptedModel=next;acceptedVersion++;requestModel(true);}else setProjection(next);emit();}},resnapshot:()=>{
   if(!active)return;invalidate();if(tc){modelTicket++;modelRequestKey=null;cancelModelFallback();publishedModel.current=null;setSnapshotReady(false);}emit();
   void client.refetchQueries({queryKey:['markets',endpoint],exact:true},{cancelRefetch:false}).finally(()=>{if(active){if(!tc)refresh();emit();}});
  }});ingress.current=owner;
  const deliver=(next:MarketsProjection)=>{
   const acceptedBefore=owner?.metrics().accepted??0;
   if(tc){modelRawVersion++;rawModelPending.current=true;}
   owner?.accept(next);emit();
   if(tc)queueMicrotask(()=>{
    if(!active||!owner||owner.metrics().accepted!==acceptedBefore||!owner.admissionReady())return;
    // A duplicate or retrograde raw read did not replace the accepted MODEL frame.
    rawModelPending.current=false;requestModel(true);
   });
   else{queueMicrotask(()=>{if(active)emit();});refresh();}
  };
  const unsubscribe=endpoint===null?()=>{}:cache.subscribe(event=>{
   if(event.type!=='updated'||event.query!==cache.find({queryKey:['markets',endpoint],exact:true}))return;
   if(event.action.type==='success')deliver(event.query.state.data as MarketsProjection);
   else if(event.action.type==='error'&&!isCancelledError(event.action.error)&&!tc)refresh();
  });
  const cached=endpoint===null?undefined:cache.find({queryKey:['markets',endpoint],exact:true})?.state.data as MarketsProjection|undefined;
  if(cached)deliver(cached);else if(!tc)refresh();
  const unsubscribeTime=tc?.subscribe(()=>{
   const current=tc.getSnapshot();
   if(current.selectedMarketId!==lastSelected){lastSelected=current.selectedMarketId;publishedModel.current=null;generation.current++;invalidate();}
   requestModel();
  })??(()=>{});
  const visibility=()=>{
   const visible=document.visibilityState!=='hidden';
   if(owner){owner.setVisible(visible);if(tc){modelTicket++;modelRequestKey=null;cancelModelFallback();publishedModel.current=null;rawModelPending.current=true;setSnapshotReady(false);}emit();}else{setSnapshotReady(false);if(visible)refresh();}
   if(!visible)invalidate();
  };
  document.addEventListener('visibilitychange',visibility);
  if(document.visibilityState==='hidden')visibility();
  return()=>{active=false;sequence++;modelTicket++;cancelModelFallback();chainRefresh.current=null;if(chainCompletion.current===complete)chainCompletion.current=null;budget.pending=false;modelPending=null;unsubscribeTime();unsubscribe();owner?.dispose();modelFrames.clear();if(ingress.current===owner)ingress.current=null;if(publishedModel.current?.control===tc)publishedModel.current=null;rawModelPending.current=false;document.removeEventListener('visibilitychange',visibility);};
 },[runtime,endpoint,client,tc]);
 useEffect(()=>{if(!tc)chainRefresh.current?.();},[terms,tc]);
 // MODEL chain reads complete asynchronously after a committed stop or tick changes. Keep every
 // economics-bearing display on the same live key as the time source, including the transition frame.
 const displayChain=tc&&(!gate||gate.invalid||!terms||chain?.terms.marketId!==terms.marketId||chain?.terms.termsHash!==terms.termsHash||chain?.modelStateKey!==gate.stateKey||chain.modelStateKey!==currentModelStateKey(tc))?null:chain;
 const presented=marketModel(terms,direct?null:projection,displayChain);
 const model=snapshotReady?presented:Object.freeze({...presented,admissionReason:copy.waitForVerification});
 // Display only the same accepted input that owns the selected verified terms.
 const selectedInput=direct?rows?.find(input=>input.market_id===(selected??rows?.[0]?.market_id)):row;
 const scenarioMarket=terms&&selectedInput?.market_id===terms.marketId&&selectedInput.terms_hash===terms.termsHash?selectedInput:null;
 // REST ticks replace row identity, not immutable terms; republishing would fence the host's in-flight chain read.
 const acceptedKey=scenarioMarket?JSON.stringify([scenarioMarket.market_id,scenarioMarket.terms_hash,scenarioMarket.question_key,scenarioMarket.original_terms]):null;
 const acceptedMarket=useRef(scenarioMarket);acceptedMarket.current=scenarioMarket;
 useLayoutEffect(()=>{
  const input=acceptedMarket.current,nativeTerms=input?Object.freeze({market_id:input.market_id,question_key:input.question_key,terms_hash:input.terms_hash,original_terms:input.original_terms}):null;
  onAcceptedContext?.(snapshotReady&&nativeTerms&&terms?Object.freeze({nativeTerms,terms}):null);
  return()=>{onAcceptedContext?.(null);};
 },[onAcceptedContext,acceptedKey,terms,snapshotReady]);
 const currentPayer=runtime?.getPayer?.();
 const scope=currentPayer&&terms?'buy-'+currentPayer+'-'+terms.marketId:null;
 const retainedOperation=scope?records.find(record=>record.scope===scope&&record.state!=='finalized'&&record.state!=='failed'):null;
 const hold=Boolean(purchase.pending||retainedOperation);
 useEffect(()=>{tc?.setHold(hold);},[tc,hold]);
 // Operator 2026-10-14 round 2 (6a): with Follow on, a forward commit that finishes the selected market (answer known,
 // settled or ended) moves the selection to the newest open market, else the main one. Drags, backward moves and holds never jump.
 useEffect(()=>{
  if(!tc)return;
  let last:TimeAt|null=null;try{last=tc.getSnapshot().committed;}catch{last=null;}
  const check=()=>{
   let snapshot:TimeSnapshot;try{snapshot=tc.getSnapshot();}catch{return;}
   const from=last,to=snapshot.committed;last=to;
   if(!from||!to||snapshot.dragging||!snapshot.follow||snapshot.held)return;
   let target:string|null=null;
   try{if(positionRank(to)<=positionRank(from))return;target=followTarget({markets:tc.markets,from,to,selectedId:snapshot.selectedMarketId,follow:true,moments:tc.getMoments()});}catch{return;}
   if(target!==null&&target!==snapshot.selectedMarketId)tc.selectMarket(target);
  };
  return tc.subscribe(check);
 },[tc]);
 useEffect(()=>()=>{tc?.setHold(false);},[tc]);
 function chooseMarket(id:string,outcome?:number){
  if(!tc)return;if(purchase.pending){invalidate();invalidateClaim();return;}if(retainedOperation)return;
  if(!rows?.some(input=>input.market_id===id))return;tc.selectMarket(id);
  // MODEL rows pick market and outcome in one click; the outcome request lives in state only (no history entry).
  setOutcomeSearch(outcome===undefined?'':'?o='+outcome);
 }
 function navigate(path:string,replace=false){
  if(purchase.pending){invalidate();invalidateClaim();return;}if(retainedOperation)return;
  const target=new URL(path,location.origin);if(target.origin!==location.origin)return;
  if(tc){
   const market=/^\/markets\/([a-f0-9]{64})$/.exec(target.pathname)?.[1],outcome=target.searchParams.get('o');if(market!==undefined){chooseMarket(market,outcome!==null&&/^[0-7]$/.test(outcome)?Number(outcome):undefined);return;}
   if(target.pathname==='/'||target.pathname==='/markets'){
    if(socialRoute!==null){invalidate();invalidateClaim();history.pushState(null,'',entryUrl.current);setSocialRoute(null);setAttribution(currentReferrer());setOutcomeSearch(location.search);}return;
   }
  }
  if(!['/','/markets','/leaderboard'].includes(target.pathname)&&!/^\/markets\/[a-f0-9]{64}$/.test(target.pathname)&&!/^\/profiles?\/[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(target.pathname))return;
  const search=new URLSearchParams(location.search);for(const key of new Set(target.searchParams.keys()))search.delete(key);target.searchParams.forEach((value,key)=>search.append(key,value));target.search=search.toString();
  invalidate();invalidateClaim();
  if(replace)history.replaceState(null,'',target);else history.pushState(null,'',target);
  setSocialRoute(currentRoute());setAttribution(currentReferrer());setOutcomeSearch(location.search);
  const id=/^\/markets\/([a-f0-9]{64})$/.exec(target.pathname)?.[1];
  if(id!==undefined)setSelected(id);else if(target.pathname==='/'||target.pathname==='/markets')setSelected(null);
 }
 useEffect(()=>{const pop=()=>{if(purchase.pending){invalidate();invalidateClaim();return;}if(retainedOperation)return;invalidate();invalidateClaim();setSocialRoute(currentRoute());setAttribution(currentReferrer());setOutcomeSearch(location.search);if(tc)return;const id=/^\/markets\/([a-f0-9]{64})$/.exec(location.pathname)?.[1];if(id!==undefined)setSelected(id);else if(location.pathname==='/'||location.pathname==='/markets')setSelected(null);};window.addEventListener('popstate',pop);return()=>window.removeEventListener('popstate',pop);},[runtime,claims?.runtime,purchase.pending,retainedOperation,tc]);
 function routeClick(event:React.MouseEvent<HTMLDivElement>){
  if(event.defaultPrevented||event.button!==0||event.metaKey||event.ctrlKey||event.shiftKey||event.altKey)return;
  const anchor=(event.target as Element).closest<HTMLAnchorElement>('a[href]');if(!anchor||anchor.target||anchor.hasAttribute('download')||anchor.getAttribute('href')?.startsWith('#'))return;
  const target=new URL(anchor.href,location.href);
  if(target.origin===location.origin&&(['/','/markets','/leaderboard'].includes(target.pathname)||/^\/(markets|profiles?)\/[^/]+$/.test(target.pathname))){event.preventDefault();navigate(target.pathname+target.search);}
 }
 // The native producer owns the address/id pair; App checks only the selected verified terms.
 const marketState=model.status==='OPEN'?'open':model.status==='PAUSED'?'paused':model.status==='RESOLVED'||model.status==='VOID'?'closed':undefined;
 const settlementMatches=claims!==undefined&&typeof claims.marketId==='string'&&/^[a-f0-9]{64}$/.test(claims.marketId)&&terms?.marketId===claims.marketId;
 const knownPosition=claims!==undefined&&claimReview?.review.kind==='settle_position'&&settlementMatches&&claimReview.runtime===claims?.runtime&&claims.runtime.read()?.fingerprint===claimReview.review.fingerprint?claimReview.review:undefined;
 const shownRow=rows?.find(input=>input.market_id===(tc?selected:selected??rows[0]?.market_id));
 const provenDisplay=(input:NativeTermsInput)=>tc?cachedTerms(termsCache,input)?.display:displayMap.get(rowKey(input));
 const shownDisplay=shownRow?provenDisplay(shownRow):undefined;
 const marketCandidates=useMemo<readonly MarketCandidate[]>(()=>Object.freeze((rows??[]).flatMap(input=>{const display=provenDisplay(input);return display?.verified?[Object.freeze({marketId:input.market_id,context:Object.freeze({question:display.question,match:matchTeams(input.original_terms).names.join(' vs ')})})]:[];})),[rows,displayMap,tc]);
 const matchInput=shownDisplay?.verified?shownRow:undefined;
 const currentMatch=matchInput?{sourceId:String(matchInput.original_terms.source_id),fixtureId:matchInput.original_terms.fixture_id}:undefined;
 const sharedRecord=selectedShare?records.find(record=>record.id===selectedShare.id):undefined;
 const activeShare=!tc&&sharedRecord?purchase.shareFor(sharedRecord,currentPayer):null;
 const outcomesQuery=new URLSearchParams(outcomeSearch).getAll('o');
 const requestedOutcome=outcomesQuery.length===1&&/^[0-7]$/.test(outcomesQuery[0]!)&&terms?.outcomes.some(o=>o.index===Number(outcomesQuery[0]))?Number(outcomesQuery[0]):null;
 // Public analytics retain their own immutable read fence and never enter purchase admission.
 const analyticsOutcomes=useMemo(()=>shownDisplay?.verified?shownDisplay.outcomes:terms?.outcomes??[],[shownDisplay,terms]);
 const analyticsOutcome=requestedOutcome??analyticsOutcomes[0]?.index??0;
 const analytics=useMarketAnalytics({endpoint:socialRoute===null?socialSource:null,marketId:terms?.marketId??null,termsHash:terms?.termsHash??null,outcomes:analyticsOutcomes,outcome:analyticsOutcome});
 // Archive/stale match data: the chart keeps its axis on the last verified trade instead of `Now`.
 const chartArchive=direct||projection===null||projection.history_class==='local_archive'||projection.freshness!=='fresh';
 // DS3.3-DELTA #5: the analytics provenance line and Refresh show only for stale/partial/unavailable/error data.
 const analyticsNotice=analytics.state==='unavailable'||analytics.state==='expired'||analytics.state==='error'||analytics.state==='partial'||projection?.freshness==='stale';
 const chartTimeline=useMemo<ChartTimeline|undefined>(()=>tc?{subscribe:tc.subscribe,getSnapshot:tc.getSnapshot,kickoffUnix:tc.kickoffUnix,playbackStepMs:tc.playbackStepMs,marketWindow:id=>{const market=tc.markets.find(m=>m.marketId===id);return market?scriptMarketWindowAt(market,tc.getMoments(),tc.getSnapshot()):null;}}:undefined,[tc]);
 const emptyChartLabel=!rows?.length?'Market opens at kickoff':!shownRow?MODEL_TICKET_COPY.noMarket:'Checking the market terms';
 // FP-039 MODEL: decided outcome (answer known or resolved) from the verified projection row; goal markers and the settle line.
 const modelAnswer=tc?modelAnswerIndex(row,terms):null;
 const goalMarks=useMemo(()=>tc?chartGoals(tc.getMoments()):undefined,[tc]);
 const decided=tc?modelSettleOverlay(modelAnswer,displayChain,terms):null;
 const settleSecond=tc&&terms?chartSettleSecond(tc.getMoments(),terms.marketId):null;
 const chartOverlays=tc?{goals:goalMarks,settle:decided&&settleSecond!==null?{...decided,visibleSecond:settleSecond}:null}:undefined;
 const analyticsChart=tc?<MarketAnalyticsChart overlays={chartOverlays} data={analytics.data} marketId={terms&&shownDisplay?.verified?terms.marketId:null} termsHash={terms&&shownDisplay?.verified?terms.termsHash:null} outcomes={analyticsOutcomes} wallet={currentPayer??null} outcome={analyticsOutcome} archive={true} timeline={chartTimeline} emptyLabel={emptyChartLabel}/>:terms&&shownDisplay?.verified?<><MarketAnalyticsChart data={analytics.data} marketId={terms.marketId} termsHash={terms.termsHash} outcomes={analyticsOutcomes} wallet={currentPayer??null} outcome={analyticsOutcome} archive={chartArchive}/>{analyticsNotice&&<div className="analytics-read-state">{analytics.reason&&<p role="status">{analytics.reason}</p>}{analytics.data&&<p>Finalized public data · slot {analytics.data.history.page.as_of} · {analytics.data.history.page.coverage.complete?'Complete coverage':'Partial coverage'}</p>}<Button disabled={socialSource===null||analytics.state==='loading'} onClick={analytics.refresh}>Refresh market analytics</Button></div>}</>:undefined;
 const winningOutcomeLabel=row&&terms?.marketId===row.market_id&&terms.termsHash===row.terms_hash&&projection?.finalized_current&&row.observed?.status==='resolved'?analyticsOutcomes.find(item=>item.index===row.observed!.winning_outcome)?.label??null:null;
 const analyticsTabs=terms&&shownDisplay?.verified?<MarketAnalyticsTabs decided={decided} data={analytics.data} outcomes={analyticsOutcomes} outcome={analyticsOutcome} status={model.status} winningOutcomeLabel={winningOutcomeLabel} wallet={currentPayer??null} evidence={tc?'model':undefined} timeSource={tc}/>:undefined;
 const unavailable=endpointRefused||(endpoint===null&&!direct)||(endpoint!==null&&query.isError)||sourceError!==null;
 const loading=endpoint!==null&&query.isPending;
 // DS3.3 Rules rows: verified terms and existing product copy only; source/as-of text lives here.
 const rules=<><Disclosure id="terms" summary="Resolution rules"><h3>{terms?.question}</h3><p>{copy.rules}: {model.rules}</p><p>{copy.howSettlement}</p><p>{copy.trustedResolverDisclosure}</p></Disclosure>
  <Disclosure summary="Source & timing"><p aria-label="Score at opening">Score at opening: {terms?.score?.join(' : ')??'Score not recorded'}</p><p>{copy.source}: {model.sourceLabel} · {model.asOf}</p>{sourceError&&<p>{sourceError}</p>}</Disclosure>
  <Disclosure summary="Payout & fees"><p>{copy.howBuyAndHold}</p><p>{copy.howEstimateLimits}</p></Disclosure>
  <Disclosure summary="Market terms"><dl><dt>{copy.marketId}</dt><dd>{terms?.marketId??copy.unknown}</dd><dt>{copy.outcomes}</dt><dd>{analyticsOutcomes.map(item=>item.label).join(' · ')||copy.unknown}</dd></dl></Disclosure></>;
 // Ticket prices only from verified chain economics of the current terms, and only while that admission is
 // unexpired, source-healthy and non-terminal (OPEN/PAUSED) — mirrors currentPrice(terminal); otherwise `—`.
 const priceChain=displayChain&&terms&&displayChain.terms.marketId===terms.marketId&&displayChain.terms.termsHash===terms.termsHash&&Number.isFinite(displayChain.expiresAt)&&displayChain.expiresAt>Date.now()&&displayChain.sourceHealthy&&(displayChain.status===0||displayChain.status===1)?displayChain:null;
 const priceExpiry=priceChain?.expiresAt??null;
 useEffect(()=>{if(priceExpiry===null)return;const timer=setTimeout(()=>setExpiryTick(value=>value+1),Math.max(0,priceExpiry-Date.now())+1);return()=>clearTimeout(timer);},[priceExpiry]);
 const outcomePrices=priceChain?.economics?new Map(priceChain.economics.outcomes.map((outcome,index)=>[index,outcome.p] as const)):undefined;
 // Payout "updates live" only for live pool data: non-archive, fresh, finalized projection and an OPEN admission.
 const payoutLive=!tc&&!chartArchive&&projection?.finalized_current===true&&priceChain?.status===0;
 // Confirmation only from this market's newest finalized journal record captured in this session (never UNKNOWN/failed).
 const sessionCaptures=terms&&currentPayer?records.flatMap(record=>{if(record.scope!=='buy-'+currentPayer+'-'+terms.marketId||record.state!=='finalized')return [];const capture=purchase.shareFor(record,currentPayer);return capture&&capture.marketId===terms.marketId?[capture]:[];}):[];
 for(const capture of sessionCaptures)if(!finalizedOrder.current.includes(capture.id))finalizedOrder.current.push(capture.id);
 const confirmedCapture=sessionCaptures.reduce<(typeof sessionCaptures)[number]|null>((newest,capture)=>!newest||finalizedOrder.current.indexOf(capture.id)>finalizedOrder.current.indexOf(newest.id)?capture:newest,null);
 const shareSlot=!tc&&terms&&shownDisplay?.verified?<MarketShareActions marketId={terms.marketId} outcome={analyticsOutcome} genesis={analytics.data?.history.page.binding.genesis??''} program={analytics.data?.history.page.binding.program??''} outcomes={analyticsOutcomes}/>:undefined;
 const delta5=useMemo(()=>gate&&terms?modelPayoutDelta5?.(terms.marketId):undefined,[modelPayoutDelta5,gate?.stateKey,terms?.marketId]);
 // MVP-DEMO Share P&L: the verified question plus the time-controlled match line.
 const shareTeams=shownRow?matchTeams(shownRow.original_terms).names:null,shareScore=projection?.match?.score;
 const shareContext=tc&&shownDisplay?.verified&&shareTeams?{question:shownDisplay.question,match:shareScore?`${shareTeams[0]} ${shareScore[0]}–${shareScore[1]} ${shareTeams[1]}`:`${shareTeams[0]} vs ${shareTeams[1]}`}:undefined;
 const position=gate?positionModel(gate,terms?.marketId??selected??'',{winningLabel:winningOutcomeLabel,resetDisabled:hold,onReset:()=>{if(!hold)tc?.resetEntries();},answerIndex:modelAnswer,share:shareContext},delta5):undefined;
 const positionSlot=tc&&position&&(position.totalEntries>0||position.invalid)?<YourPosition positions={analytics.data?.positions??null} wallet={currentPayer??null} outcomes={analyticsOutcomes} economics={priceChain?.economics} chain={priceChain} live={false} model={position} terminal={marketState==='closed'||row?.observed?.status==='resolved'||row?.observed?.status==='void'}/>:!tc&&terms&&shownDisplay?.verified?<YourPosition positions={analytics.data?.positions??null} wallet={currentPayer??null} outcomes={analyticsOutcomes} economics={priceChain?.economics} chain={priceChain} live={payoutLive} confirmedPurchase={confirmedCapture?{id:confirmedCapture.id,outcome:confirmedCapture.outcome}:null} terminal={marketState==='closed'||row?.observed?.status==='resolved'||row?.observed?.status==='void'}/>:undefined;
 const summaryOwner=useRef<{control:MatchTimeControl|undefined;revision:number|undefined;wallet:string|null|undefined;values:Map<string,string>}>({control:tc,revision:gate?.entries?.revision,wallet:currentPayer,values:new Map()});
 if(summaryOwner.current.control!==tc||summaryOwner.current.revision!==gate?.entries?.revision||summaryOwner.current.wallet!==currentPayer)summaryOwner.current={control:tc,revision:gate?.entries?.revision,wallet:currentPayer,values:new Map()};
 const settlementRow=tc&&terms&&shownDisplay?.verified?analytics.data?.positions?.rows.find(item=>item.kind==='position'&&item.wallet===currentPayer&&item.market_id===terms.marketId&&item.terms_hash===terms.termsHash):undefined;
 if(settlementRow?.kind==='position'&&gate&&!gate.invalid&&!gate.dragging){const settled=modelSettlement(settlementRow);/* operator 2026-10-14 round 3: "You won +$279.30 · ×4.72" / "You lost −$25.00 · −100%" / "Refunded $25.00". */const text=settled?settledSummary(settled):null;if(text)summaryOwner.current.values.set(settlementRow.market_id,text);}
 const receipt=gate&&confirmedCapture?entryReceipt(gate,confirmedCapture.id):null;
 const timeGate=gate?ticketTimeGate(gate,{chainStateKey:chain?.modelStateKey,hasMarket:Boolean(terms&&shownRow&&shownDisplay?.verified),pausedReason:marketState==='paused'?'Market paused · buying paused':null}):undefined;
 // During a MODEL read lag, timeGate already blocks signing; keep the accepted steady-ticket cue.
 const modelChainUpdating=Boolean(tc&&chain&&!displayChain&&timeGate?.syncing);
 const panelProps:TradePanelProps={terms,displayQuestion:shownDisplay?.question??'Awaiting verification',outcomeLabels:shownDisplay?.outcomes??terms?.outcomes.map(o=>({index:o.index,label:`Outcome ${o.index+1}`})),requestedOutcome,outcomePrices,payoutLive,confirmedPurchase:confirmedCapture?{id:confirmedCapture.id,outcomeLabel:confirmedCapture.context.outcome??confirmedCapture.snapshot.outcomeLabel,...(receipt?{minuteLabel:receipt.minuteLabel,shares:receipt.sharesQ64}:{})}:null,referrer:attribution.referrer,disabledReason:tc&&!terms?MODEL_TICKET_COPY.noMarket:unavailable?'Market temporarily unavailable':attribution.error??(!runtime?copy.walletChainUnverified:modelChainUpdating?null:model.admissionReason),review:review?.review??null,currentFingerprint:purchase.currentFingerprint,onQuote:quote,onChange:invalidate,onSign:sign,pending:purchase.pending,quoteRevision:purchase.quoteRevision,round:chain?.epoch,marketState,walletConnected:currentPayer===undefined?undefined:currentPayer!==null,retainedOperation,onTrack:track,...(tc?{timeGate,outcomeMultiples:sideMultiples(priceChain?.economics)}:{})};
 const panel=tc?<TimeTicket control={tc} props={panelProps}/>:<TradePanel {...panelProps}/>;
 const binding=tc?.markets.find(m=>cachedTerms(termsCache,m.terms))?.terms;
 const timeline:LiveHubTimeline|undefined=tc?{control:tc,binding,onSelect:chooseMarket,ready:projection!==null&&seqAtLeast(projection.cursor.seq,timeSequence)&&(selected===null||Boolean(shownRow&&terms&&shownDisplay?.verified))&&tc.markets.length>0&&tc.markets.every(m=>Boolean(cachedTerms(termsCache,m.terms))),display:provenDisplay,positionSummaries:summaryOwner.current.values}:undefined;
 const hubHidden=unavailable||loading||(tc?projection===null:!rows?.length);
 return <div onClick={routeClick}><AppShell demoMode={demoMode} onboarding={!tc} modelLabel={tc?'MODEL · TEST USDC':undefined} navLabels={tc?{markets:'Match'}:undefined} walletSlot={runtime?.walletSlot??<span>{copy.walletDisconnected}</span>} activeSection={socialRoute?.kind??'markets'} profileHref={auth?.state().session?'/profiles/'+auth.state().session!.wallet:undefined}>{socialRoute&&<SocialView endpoint={socialSource} route={socialRoute} auth={auth} navigate={navigate} marketCandidates={marketCandidates} currentMatch={currentMatch} demoMode={demoMode} onPrivacyChange={purchase.clearShares} onLogout={purchase.clearShares}/>}<div hidden={socialRoute!==null} inert={socialRoute!==null}>
  {unavailable?<DataState kind="error">{unavailableMessage??copy.marketServiceUnavailable}</DataState>:loading?<DataState kind="loading">{copy.loadingMarkets}</DataState>:rows?.length===0&&!tc?<DataState kind="empty">No markets yet. Check back soon.</DataState>:null}
  {error&&<DataState kind="error">{error}</DataState>}
  <LiveHub projection={direct?null:projection} projectionReceivedAt={!direct&&query.data!==undefined&&query.data===projection&&query.dataUpdatedAt>0?query.dataUpdatedAt:undefined} rows={rows??[]} displays={displayMap} selectedId={tc?selected:selected??rows?.[0]?.market_id??null} panel={panel} rules={tc?<TimeRules control={tc}>{rules}</TimeRules>:rules} chartSlot={analyticsChart} dataSlot={analyticsTabs} shareSlot={shareSlot} positionSlot={positionSlot} economics={displayChain?.economics} marketHidden={hubHidden} timeline={timeline} controlsSlot={tc?undefined:<>
  {experience&&<MatchPicker catalogue={capturedDemoModel.catalogue} selectedPreview={selectedPreview} onPreview={item=>setSelectedPreview(item.match_id)}/>}
  {experience&&<ScenarioMap currentMarket={scenarioMarket}/>}</>}/>
  {!tc&&claims&&<><ClaimPanel key={claimPanelGeneration} status={claims.status} reason={claims.reason} bonus={claims.bonus} market={settlementMatches?claims.market:undefined} position={knownPosition} referralBalance={claims.referralBalance} pendingUnswept={claims.pendingUnswept} onPrepare={prepareClaim}/>{claims.status==='ready'&&!settlementMatches&&<DataState kind="error">{copy.positionBindingUnverified}</DataState>}</>}{!tc&&claimReview&&<ClaimReview key={claimReview.id} review={claimReview.review} currentFingerprint={claims?.runtime.read()?.fingerprint??null} onSign={signClaim}/>}
  </div>{!tc&&<Activity records={records} onTrack={track} shareFor={record=>purchase.shareFor(record,currentPayer)} onShare={setSelectedShare}/>}{activeShare&&<ShareCard key={activeShare.id} metadata={activeShare} link={purchaseShareLink(activeShare)} navigate={navigate} demoMode={demoMode}/>}
  {demo&&<DemoOperatorPanel {...demo}/>}</AppShell></div>;
}
