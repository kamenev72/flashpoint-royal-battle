import {copy} from '../copy';
import {useEffect,useRef,useState} from 'react';
import {resolveApiEndpoint,readSocialProfile,SocialApiError,createSocialProfile,updateSocialProfile,updateSocialPrivacy,beginSocialXLink,completeSocialXLink,unlinkSocialX,
 type ApiEndpoint,type FinancialMetric,type FinancialPeriod,type SocialProfile,type SocialXBeginResponse,
 type SocialPublicProfile,type SocialShareCard} from '@flashpoint/client';
import type {AuthController,AuthSession,AuthState} from '../wallet/auth-controller';
import {loadProfileSnapshot,loadSocialRanking,loadPinnedShare,type ProfileSnapshot,type FinancialCollection,type SocialPeriod} from '../api/social-queries';
import {ShareCard} from './share-card';
import {receiptCurrency,type DemoDisplayMode} from './accounting';
import {WalletProfile} from './wallet-profile';
import {indexShareCandidates,type MarketCandidate,type ShareDisplayContext} from './share-context';
import {Leaderboard} from './leaderboard-view';
import type {MarketAnalyticsCollection} from '../api/market-queries';
import './social.css';

export type SocialViewProps={endpoint:ApiEndpoint|null;route:{kind:'profile';wallet:string}|{kind:'leaderboard'};auth?:AuthController;navigate?:(path:string)=>void;marketCandidates?:readonly MarketCandidate[];currentMatch?:Readonly<{sourceId:string;fixtureId:string}>;demoMode?:DemoDisplayMode;onPrivacyChange?:()=>void;onLogout?:()=>void;
 /** Leaderboard side column: results(metric=multiple) from the market analytics owner; absent → honest unavailable. */
 multiples?:MarketAnalyticsCollection|null};
/** operator 2026-10-14 round 2: MODEL-only presentation seam (fictional names, market labels, multiples, Follow).
 * Installed by the local MODEL entry only; production never installs it, so its markup and reads are unchanged. */
export type SocialMarketLabel=Readonly<{question:string;outcomes:readonly string[]}>;
export type SocialModel=Readonly<{notice:string;names:ReadonlyMap<string,string>;marketLabel:(marketId:string)=>SocialMarketLabel|null;multiples:(period:FinancialPeriod)=>MarketAnalyticsCollection|null;
 /** operator 2026-10-14 round 3: total traded volume (all buys: resolved, open and lost) in atomic USDC; the ROI denominator stays the resolved entry. */
 volume:(wallet:string,period:FinancialPeriod)=>string|null}>;
let installedModel:SocialModel|null=null;
export function installSocialModel(model:SocialModel|null):void {installedModel=model;}
const noCandidates:readonly MarketCandidate[]=[];
const anonymous:AuthState={status:'anonymous',session:null};
function sessionKey(session:AuthSession):string {return `${session.wallet}:${session.sessionBinding}:${session.sessionVersion}`;}
function currentKey(auth:AuthController):string|null {const state=auth.state();return state.status==='authenticated'?sessionKey(state.session):null;}
function withApi(path:string):string {
 const api=new URLSearchParams(window.location.search).get('api');if(api===null)return path;
 const url=new URL(path,window.location.origin);url.searchParams.set('api',api);return url.pathname+url.search;
}
function OwnerControls({auth,session,endpoint,profile,onMutation}:{auth:AuthController;session:AuthSession;endpoint:ApiEndpoint;profile:SocialPublicProfile|null;onMutation:()=>void}) {
 const key=sessionKey(session),mounted=useRef(true),generation=useRef(0),latestAuth=useRef(auth);latestAuth.current=auth;
 const [name,setName]=useState(profile?.display_name??''),[ownProfile,setOwnProfile]=useState<SocialProfile|null>(null),[ownReady,setOwnReady]=useState(false),[xConsent,setXConsent]=useState(false);
 const [busy,setBusy]=useState(false),[error,setError]=useState(false),[pendingX,setPendingX]=useState<SocialXBeginResponse|null>(null),[code,setCode]=useState('');
 useEffect(()=>{mounted.current=true;return ()=>{mounted.current=false;generation.current++;};},[auth]);
 const eligible=()=>mounted.current&&latestAuth.current===auth&&currentKey(auth)===key;
 async function mutate(action:(bearer:string,signal:AbortSignal)=>Promise<SocialProfile|SocialXBeginResponse>,kind:'profile'|'begin'='profile') {
  if(busy||!eligible())return;const captured=++generation.current;setBusy(true);setError(false);
  try {const result=await auth.access(action);if(!eligible()||generation.current!==captured)return;
   if(kind==='begin')setPendingX(result as SocialXBeginResponse);else {const value=result as SocialProfile;setOwnProfile(value);setName(value.display_name??'');setXConsent(false);setPendingX(null);setCode('');onMutation();}
  } catch {if(eligible()&&generation.current===captured){setError(true);setPendingX(null);setCode('');}}
  finally {if(eligible()&&generation.current===captured)setBusy(false);}
 }
 useEffect(()=>{
  let active=true;setOwnReady(false);setOwnProfile(null);
  void auth.access((token,signal)=>readSocialProfile(endpoint,{wallet:session.wallet,token},{signal})).then(value=>{
   if(active&&eligible()){setOwnProfile(value);setName(value.display_name??'');setOwnReady(true);}
  }).catch(error=>{if(active&&eligible()){if(error instanceof SocialApiError&&error.status===404)setOwnReady(true);else setError(true);}});
  return()=>{active=false;};
 },[auth,key,endpoint,profile?.version]);
 const context=(token:string)=>({wallet:session.wallet,token});
 return <section className="social-owner" aria-label={copy.editOwnProfile}><h2>{copy.yourProfile}</h2>
  <p>{copy.publicChainConsent}</p>
  {ownReady&&ownProfile===null&&<button disabled={busy} onClick={()=>void mutate((token,signal)=>createSocialProfile(endpoint,context(token),{},{signal}))}>{copy.createProfile}</button>}
  {ownReady&&ownProfile&&<>
   <label>{copy.profileName}<input value={name} maxLength={64} onChange={e=>setName(e.target.value)}/></label>
   <button disabled={busy} onClick={()=>void mutate((token,signal)=>updateSocialProfile(endpoint,context(token),{expected_version:ownProfile.version,display_name:name===''?null:name},{signal}))}>{copy.saveName}</button>
   <label><input type="checkbox" checked={xConsent} onChange={e=>setXConsent(e.target.checked)}/>{copy.allowPublicX}</label>
   <p>{copy.chooseConsent}</p>
   <button disabled={busy} onClick={()=>void mutate((token,signal)=>updateSocialPrivacy(endpoint,context(token),{expected_version:ownProfile.version,reveal_open_positions:ownProfile.consent.reveal_open_positions,x_public_link:xConsent},{signal}))}>{copy.saveConsent}</button>
   <button disabled={busy||!xConsent} onClick={()=>void mutate((token,signal)=>beginSocialXLink(endpoint,context(token),{express_public_link_consent:true},{signal}),'begin')}>{copy.linkX}</button>
   {pendingX&&<div><p>{copy.pendingX}</p><details><summary>Link details</summary><p>{copy.xProtocolLimits}</p></details>
    <label>{copy.callbackCode}<input value={code} autoComplete="off" onChange={e=>setCode(e.target.value)}/></label>
    <button disabled={busy||!code} onClick={()=>void mutate((token,signal)=>completeSocialXLink(endpoint,context(token),{state:pendingX.state,code},{signal}))}>{copy.completeX}</button>
   </div>}
   {ownProfile.x_link&&<button disabled={busy} onClick={()=>void mutate((token,signal)=>unlinkSocialX(endpoint,context(token),{expected_version:ownProfile.version},{signal}))}>{copy.unlinkX}</button>}
  </>}{busy&&<p role="status">{copy.saving}</p>}{error&&<p role="alert">{copy.profileChangeUnavailable}</p>}
 </section>;
}
/** Route/endpoint keys fence completions from the previous public context. */
export function SocialView(props:SocialViewProps) {
 const endpointKey=props.endpoint!==null&&typeof props.endpoint==='object'?resolveApiEndpoint(props.endpoint):props.endpoint,routeKey=props.route.kind==='profile'?`profile:${props.route.wallet}`:'leaderboard';return <SocialScreen key={`${endpointKey}:${routeKey}`} {...props}/>;
}
function SocialScreen({endpoint,route,auth,navigate,marketCandidates=noCandidates,currentMatch,demoMode,onPrivacyChange,onLogout,multiples}:SocialViewProps) {
 const model=installedModel;
 const [period,setPeriod]=useState<FinancialPeriod>('7d'),[metric,setMetric]=useState<FinancialMetric>('profit');
 const source=currentMatch?.sourceId??'',fixture=currentMatch?.fixtureId??'';
 const [candidateIndex,setCandidateIndex]=useState<ReadonlyMap<string,MarketCandidate>>(new Map()),[shareContext,setShareContext]=useState<ShareDisplayContext|undefined>();
 const candidateKey=JSON.stringify(marketCandidates);
 const [data,setData]=useState<ProfileSnapshot|null>(null),[ranking,setRanking]=useState<FinancialCollection|null>(null),[error,setError]=useState(false),[loading,setLoading]=useState(true),[refresh,setRefresh]=useState(0);
 const [revision,setRevision]=useState(0),[loginBusy,setLoginBusy]=useState(false),[authError,setAuthError]=useState(false),[share,setShare]=useState<SocialShareCard|null>(null),[shareError,setShareError]=useState(false),[shareBusy,setShareBusy]=useState(false);
 const mounted=useRef(true),authGeneration=useRef(0),latestAuth=useRef(auth),shareGeneration=useRef(0),shareAbort=useRef<AbortController|null>(null);latestAuth.current=auth;
 const state=auth?.state()??anonymous,key=state.status==='authenticated'?sessionKey(state.session):null;
 const options:SocialPeriod=period==='match'?{period,sourceId:source,fixtureId:fixture}:{period};
 useEffect(()=>{let active=true;setCandidateIndex(new Map());setShare(null);shareGeneration.current++;shareAbort.current?.abort();setShareBusy(false);void indexShareCandidates(marketCandidates).then(index=>{if(active)setCandidateIndex(index);}).catch(()=>{});return()=>{active=false;};},[candidateKey]);
 useEffect(()=>{mounted.current=true;return ()=>{mounted.current=false;authGeneration.current++;shareGeneration.current++;shareAbort.current?.abort();};},[]);
 // Profile rail: the same leaderboard read the Leaderboard route uses (profit, profile's period); failure only hides the rail.
 const [railRanking,setRailRanking]=useState<FinancialCollection|null>(null);
 useEffect(()=>{
  setRailRanking(null);if(route.kind!=='profile'||endpoint===null)return;
  const abort=new AbortController();let active=true;
  void loadSocialRanking(endpoint,options,'profit',abort.signal).then(value=>{if(active)setRailRanking(value);}).catch(()=>{});
  return ()=>{active=false;abort.abort();};
 },[endpoint,route.kind,period,source,fixture,refresh]);
 const railComplete=!!railRanking&&railRanking.page.coverage.complete&&railRanking.page.availability==='available'&&railRanking.page.metric==='profit';
 // The controller owns wallet/expiry; this timer only re-reads authenticated state at most once per second.
 useEffect(()=>{if(!auth||state.status!=='authenticated')return;const timer=setTimeout(()=>setRevision(v=>v+1),1000);return ()=>clearTimeout(timer);},[auth,key,revision,state.status]);
 useEffect(()=>{
  const abort=new AbortController();let active=true;
  setData(null);setRanking(null);setError(false);setLoading(true);setShare(null);setShareError(false);shareGeneration.current++;shareAbort.current?.abort();setShareBusy(false);
  if(endpoint===null){setLoading(false);setError(true);return ()=>{active=false;abort.abort();};}
  const call=route.kind==='profile'?loadProfileSnapshot(endpoint,route.wallet,options,abort.signal):loadSocialRanking(endpoint,options,metric,abort.signal);
  void call.then(value=>{if(!active)return;if('profile' in value)setData(value);else setRanking(value);}).catch(()=>{if(active)setError(true);}).finally(()=>{if(active)setLoading(false);});
  return ()=>{active=false;abort.abort();};
 },[endpoint,route.kind,route.kind==='profile'?route.wallet:null,period,source,fixture,metric,refresh]);
 useEffect(()=>{onPrivacyChange?.();authGeneration.current++;setLoginBusy(false);setShare(null);setShareError(false);shareGeneration.current++;shareAbort.current?.abort();setShareBusy(false);},[auth,key]);
 async function login() {
  if(!auth||loginBusy)return;const captured=++authGeneration.current;setLoginBusy(true);setAuthError(false);
  const eligible=()=>mounted.current&&latestAuth.current===auth&&captured===authGeneration.current;
  try {await auth.login();if(eligible())setRevision(v=>v+1);}catch {if(eligible())setAuthError(true);}finally {if(eligible())setLoginBusy(false);}
 }
 async function logout() {
  if(!auth)return;onLogout?.();authGeneration.current++;setLoginBusy(false);setShare(null);shareGeneration.current++;shareAbort.current?.abort();
  const cleanup=auth.logout();setRevision(v=>v+1);try {await cleanup;}catch {if(mounted.current&&latestAuth.current===auth)setAuthError(true);}
 }
 async function prepareShare(candidate:MarketCandidate) {
  const marketId=candidate.marketId;
  if(!endpoint||!data||data.metadataState==='unavailable'||shareBusy)return;const captured=++shareGeneration.current,context=data,capturedKey=key,controller=auth;
  const abort=new AbortController();shareAbort.current?.abort();shareAbort.current=abort;setShare(null);setShareBusy(true);setShareError(false);
  try {const card=await loadPinnedShare(endpoint,context,marketId,options,abort.signal);
   if(!mounted.current||captured!==shareGeneration.current||latestAuth.current!==controller||(controller?currentKey(controller):null)!==capturedKey)return;setShareContext(candidate.context);setShare(card);
  } catch {if(mounted.current&&captured===shareGeneration.current)setShareError(true);}finally {if(mounted.current&&captured===shareGeneration.current)setShareBusy(false);}
 }
 const owner=auth&&state.status==='authenticated'&&route.kind==='profile'&&state.session.wallet===route.wallet;
 const authControl=auth&&(state.status==='authenticated'||state.status==='pending'||loginBusy?<button type="button" className="lb-auth" onClick={()=>void logout()}>{copy.logout}</button>:<button type="button" className="lb-auth" onClick={()=>void login()}>{copy.walletLogin}</button>);
 if(route.kind==='leaderboard')return <section className="social-view social-leaderboard"><header className="lb-head"><h1>{copy.leaderboard}</h1>
  {authControl}
  {authError&&<p role="alert">{copy.walletLoginUnavailable}</p>}
  {model&&<p className="social-model-note">{model.notice}</p>}
 </header>
  <Leaderboard ranking={ranking} loading={loading} error={error} period={period} onPeriodChange={setPeriod} matchAvailable={!!currentMatch}
   metric={metric} onMetricChange={setMetric} onRefresh={()=>setRefresh(v=>v+1)} viewer={state.status==='authenticated'?state.session.wallet:null}
   multiples={multiples??model?.multiples(period)} link={withApi} navigate={navigate}
   {...(model?{names:model.names,marketLabel:model.marketLabel,follow:true,modelView:{volume:(wallet:string)=>model.volume(wallet,period)}}:{})}/>
 </section>;
 // operator 2026-10-14 round 3: MODEL drops the page title block (title, Leaderboard link, address, Log out, notice);
 // the prototype notice moves next to the profile name. Production keeps the currency line and header unchanged.
 // FP-060 step 6: production keeps the "Profile" heading, the currency and the login control in one DS3.5 title row (as the
 // leaderboard); the address and the Leaderboard link already live in the wallet header, the rail and the main navigation.
 return <section className={model?'social-view social-view--model':'social-view social-profile'}>{model?authError&&<p role="alert">{copy.walletLoginUnavailable}</p>:<header className="lb-head social-profile-head"><h1>{copy.profile}</h1>
  <p className="social-currency" aria-label="Currency">{receiptCurrency(demoMode)}</p>
  {authControl}
  {authError&&<p role="alert">{copy.walletLoginUnavailable}</p>}
 </header>}{loading&&<p role="status">{copy.loadingSocial}</p>}{error&&<p role="alert">{copy.socialUnavailable}</p>}
 {route.kind==='profile'&&<WalletProfile wallet={route.wallet} profile={data?.profile??null} metadataState={data?.metadataState??'unavailable'}
  financial={data?.financial??null} demoMode={demoMode} period={period} onPeriodChange={setPeriod} onRefresh={()=>setRefresh(v=>v+1)} loading={loading} error={error}
  navigate={navigate?path=>navigate(withApi(path)):undefined} currentMatch={currentMatch}
  {...(model?{}:{onShareMarket:(marketId:string)=>{const candidate=[...candidateIndex.values()].find(value=>value.marketId===marketId);if(candidate)void prepareShare(candidate);}})}
  shareableMarketIds={data?.metadataState!=='unavailable'?[...candidateIndex.values()].map(value=>value.marketId):[]} shareBusy={shareBusy}
  {...(railComplete?{rail:{ranking:railRanking!,period,viewer:state.status==='authenticated'?state.session.wallet:null,...(model?{names:model.names}:{})}}:{})}
  {...(model?{marketLabel:model.marketLabel,model:{notice:model.notice}}:{})}/>
 }
 {data&&<>
  {shareBusy&&<p role="status">{copy.preparingCard}</p>}{shareError&&<p role="alert">{copy.cardUnavailable}</p>}
  {share&&<ShareCard key={`${share.metadata.snapshot_id}:${share.metadata.profile_version}:${share.metadata.market_id}`} metadata={share.metadata} link={withApi(share.metadata.referrer_target)} navigate={navigate} context={shareContext} demoMode={demoMode}/>}
 </>}
 {owner&&endpoint&&!loading&&<OwnerControls key={`${key}:${data?.profile?.version??'new'}`} auth={auth} session={state.session} endpoint={endpoint} profile={data?.profile??null} onMutation={()=>{onPrivacyChange?.();setShare(null);shareGeneration.current++;shareAbort.current?.abort();setRefresh(v=>v+1);}}/>}
 </section>;
}
