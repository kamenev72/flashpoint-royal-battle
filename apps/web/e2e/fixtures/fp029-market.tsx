import {readEndpoint,readMarketAnalyticsV2,readWalletAnalyticsV2,readShareCardV2,AnalyticsApiError} from '@flashpoint/client';
import {MarketActivity,OutcomeActivity,isOutcomeActivity} from '../../src/markets/market-activity';
/** MODEL-only visual acceptance. No provider, signing, transfer or money execution. */
import {createRoot} from 'react-dom/client';
import {useEffect,useMemo,useState,type MouseEvent} from 'react';
import {WalletProfile,type WalletProfileFinancial} from '../../src/social/wallet-profile';
import type {FinancialPeriod,WalletAnalyticsSnapshot} from '@flashpoint/client';
import '../../src/social/social.css';
import {getAddressDecoder} from '@solana/kit';
import {verifyNativeTerms,type ImmutableTerms,type AnalyticsHistoryRow,type AnalyticsPositionRow,type AnalyticsResultRow,type AnalyticsRow,type AnalyticsSnapshot} from '@flashpoint/client';
import {AppShell} from '../../src/components/app-shell';
import {LiveHub} from '../../src/home/live-hub';
import {TradePanel} from '../../src/purchases/trade-panel';
import {YourPosition} from '../../src/purchases/your-position';
import {MarketShareActions} from '../../src/markets/market-tools';
import {Disclosure} from '../../src/components/ui/disclosure';
import {MarketAnalyticsChart,MarketAnalyticsTabs} from '../../src/markets/market-view';
import {marketDisplay} from '../../src/display/teams';
import type {MarketAnalyticsCollection,MarketAnalyticsData} from '../../src/api/market-queries';
import type {ChainAdmission} from '../../src/markets/market-model';
import type {PurchaseDraft,ReviewSnapshot} from '../../src/purchases/trade-types';
import {useModelQuote} from './fp029-ticket-model';
import {nativeProjection} from '../../tests/fixtures/synthetic-wallet';
import '../../src/styles/app.css';
import '../../src/styles/ds33.css';
const Q64=1n<<64n;
const wallet=getAddressDecoder().decode(new Uint8Array(32).fill(8));
const other=getAddressDecoder().decode(new Uint8Array(32).fill(9));
const third=getAddressDecoder().decode(new Uint8Array(32).fill(11));
const market=getAddressDecoder().decode(new Uint8Array(32).fill(10));
declare global{interface Window{fp029Visual:{ready:boolean;quotes:number;signatures:number};}}
/** Real Rust HTTP -> this SDK module's private root registry -> Chromium.
 * The Node bridge returns only a correlated control ACK, never a financial DTO.
 */
async function nativeRootConformance(url:string,marketId:string){
 const endpoint=readEndpoint(url),buyer=getAddressDecoder().decode(new Uint8Array(32).fill(20));
 const first=await readWalletAnalyticsV2(endpoint,buyer,{view:'positions',period:'all-time',limit:100});
 const root=first.page.snapshot_id;
 const summary=await readWalletAnalyticsV2(endpoint,buyer,{view:'summary',period:'7d',snapshot:root,limit:100});
 const activity=await readWalletAnalyticsV2(endpoint,buyer,{view:'activity',period:'all-time',snapshot:root,limit:100});
 const match=await readWalletAnalyticsV2(endpoint,buyer,{view:'positions',period:'match',sourceId:'7',fixtureId:'18446744073709551615',snapshot:root,limit:100});
 const share=await readShareCardV2(endpoint,buyer,{marketId,period:'all-time',financialSnapshot:root});
 const ack=await (window as unknown as {fp029RefreshNative:()=>Promise<unknown>}).fp029RefreshNative();
 const fresh=await readWalletAnalyticsV2(endpoint,buyer,{view:'positions',period:'all-time',limit:100});
 const retained=await readWalletAnalyticsV2(endpoint,buyer,{view:'positions',period:'all-time',snapshot:root,limit:100});
 const retainedShare=await readShareCardV2(endpoint,buyer,{marketId,period:'all-time',financialSnapshot:root,snapshotId:share.metadata.snapshot_id});
 let calls=0,analyticsRefused=false,shareRefused=false;
 const fetchSpy:typeof fetch=async()=>{calls++;throw Error('Expired SDK boundary reached transport');};
 const now=()=>Number(BigInt(first.page.expires_at)*1000n);
 try{await readWalletAnalyticsV2(endpoint,buyer,{view:'positions',period:'all-time',snapshot:root,limit:100,now,fetch:fetchSpy});}catch{analyticsRefused=true;}
 try{await readShareCardV2(endpoint,buyer,{marketId,period:'all-time',financialSnapshot:root,snapshotId:share.metadata.snapshot_id},{now,fetch:fetchSpy});}catch{shareRefused=true;}
 return {buyer,first:first.page,summary:summary.page,activity:activity.page,match:match.page,share,ack,fresh:fresh.page,retained:retained.page,retainedShare,expired:{boundary:'SDK',analyticsRefused,shareRefused,calls}};
}
export async function mount(){
 const wire=new URLSearchParams(location.search);
 if(wire.has('nativeConformance')){
  window.fp029Visual={ready:true,quotes:0,signatures:0};
  (window as unknown as {fp029Conformance:ReturnType<typeof nativeRootConformance>}).fp029Conformance=nativeRootConformance(wire.get('api')??'',wire.get('identity')??'');
  createRoot(document.getElementById('root')!).render(<p>Simulated native root conformance · no purchase or signing.</p>);
  return;
 }
 if(wire.has('nativeOutcomes')){
  const endpoint=readEndpoint(wire.get('api')??''),kind=wire.get('root')==='wallet'?'wallet':'market',identity=wire.get('identity')??'';
  try{
   const result=kind==='market'?await readMarketAnalyticsV2(endpoint,identity,{view:'activity',limit:100}):await readWalletAnalyticsV2(endpoint,identity,{view:'activity',limit:100});
   const rows=result.page.rows.filter(isOutcomeActivity);
   if(rows.length!==result.page.rows.length)throw Error('Unexpected native outcome family');
   (window as any).fp029Outcomes={status:'ready',schema:result.page.schema_version,model:result.page.model_version,asOf:result.page.as_of,snapshot:result.page.snapshot_id,expires:result.page.expires_at,total:result.page.total_rows,kinds:rows.map(row=>row.kind),payloads:rows.flatMap(row=>row.kind==='successful_effects'?[row.payload.kind]:[])};
   window.fp029Visual={ready:true,quotes:0,signatures:0};
   createRoot(document.getElementById('root')!).render(kind==='market'?<MarketActivity collection={{page:result.page,rows}} view="activity" outcomes={[{index:0,label:'Yes'},{index:1,label:'No'}]}/>:<OutcomeActivity rows={rows} wallet={identity} caption="Public wallet activity · lifetime"/>);
  }catch(error){
   const integrity=error instanceof AnalyticsApiError&&error.code==='integrity_incident';
   (window as any).fp029Outcomes={status:'refused',code:integrity?'integrity_incident':'unavailable'};
   window.fp029Visual={ready:true,quotes:0,signatures:0};
   createRoot(document.getElementById('root')!).render(<div role="alert">{integrity?'Activity data could not be verified. Refresh to try again.':'Activity is unavailable. Refresh to try again.'}</div>);
  }
  return;
 }

 // `?market=multi` selects the synthetic three-outcome next-goal market (Team 1 / Team 2 / No goal).
 const multi=new URLSearchParams(location.search).get('market')==='multi';
 const projection=structuredClone(nativeProjection),template=projection.markets.find(row=>row.original_terms.question.predicate===(multi?1:0))!,terms=await verifyNativeTerms(template);
 // MODEL match (same builder as e2e/fixtures/fp029-timeline.tsx): goals 23′/39′/52′, five markets opened at
 // different minutes. Synthetic only: sibling terms are NOT hash-verified and are bound for display by id.
 // The selected market keeps the verified id/hash so the ticket, chart and tabs bind to verified terms.
 const MIN=60_000;
 // `?state=stale` shows the stale-source presentation of the same MODEL data.
 projection.freshness=new URLSearchParams(location.search).get('state')==='stale'?'stale':'fresh';projection.finalized_current=true;
 projection.match={period:'second_half',clock_ms:String(58*MIN),score:[1,2],healthy:true,var_active:false,timeline:[{side:1,period:1,clock_ms:String(23*MIN),confirmed:true,valid:true},{side:2,period:1,clock_ms:String(39*MIN),confirmed:true,valid:true},{side:2,period:2,clock_ms:String(52*MIN),confirmed:true,valid:true}]};
 type Spec={id:string;template:0|1;side:number;period:1|2;open:number;birth:[number,number];status:'open'|'resolved'|'void'|'paused';winner?:number};
 const specs:Spec[]=[
  {id:'1',template:1,side:0,period:1,open:23,birth:[1,0],status:'resolved',winner:1},
  {id:'2',template:0,side:2,period:1,open:23,birth:[1,0],status:'resolved',winner:0},
  {id:'3',template:1,side:0,period:1,open:39,birth:[1,1],status:'resolved',winner:2},
  {id:'4',template:1,side:0,period:2,open:52,birth:[1,2],status:'open'},
  {id:'5',template:0,side:1,period:2,open:52,birth:[1,2],status:'open'},
 ];
 const selectedSpec=multi?'4':'5';
 projection.markets=specs.map(spec=>{const row=structuredClone(nativeProjection.markets.find(item=>item.original_terms.question.predicate===spec.template)!);
  if(spec.id===selectedSpec){row.market_id=template.market_id;row.terms_hash=template.terms_hash;}else{row.market_id=spec.id.repeat(64);row.terms_hash=(Number(spec.id)+5).toString(16).repeat(64);}
  row.original_terms.question.period=spec.period;row.original_terms.question.side=spec.side;row.original_terms.opening_clock_ms=String(spec.open*MIN);row.original_terms.observed_birth_score=[...spec.birth];
  if(!row.observed)throw Error('MODEL observation fixture missing');
  row.observed.status=spec.status;row.observed.winning_outcome=spec.winner??0;row.observed.epoch='0';return row;});
 const input=projection.markets.find(row=>row.market_id===template.market_id)!,display=marketDisplay(input,terms);
 const siblings=projection.markets.filter(row=>row.market_id!==input.market_id),siblingDisplays=siblings.map(row=>[JSON.stringify([row.market_id,row.terms_hash,row.question_key,row.original_terms]),marketDisplay(row,{marketId:row.market_id,termsHash:row.terms_hash} as ImmutableTerms)] as const);
 if(!input.observed)throw Error('MODEL observation fixture missing');
 const context={market,market_id:terms.marketId,terms_hash:terms.termsHash};
 const now=String(Math.floor(Date.now()/1000)),snapshot='f'.repeat(64);
 const binding={genesis:wallet,program:other,wallet:null,market,market_id:terms.marketId,terms_hash:terms.termsHash,outcome_ids:terms.outcomes.map(item=>String(item.index))};
 const coverage={source:'committed_snapshot' as const,complete:true,origin_admitted:true,as_of:'42',census_slot:'42',intervals:[{from:'0',to:'42'}],unknown_reasons:[]};
 const collection=(view:AnalyticsSnapshot['view'],rows:AnalyticsRow[],outcome:string|null=null):MarketAnalyticsCollection=>({page:{schema_version:1,snapshot_id:snapshot,expires_at:String(BigInt(now)+300n),binding,view,period:'all-time',metric:view==='results'?'multiple':null,as_of:'42',as_of_unix:now,commitment:'finalized',availability:'available',coverage,rows,total_rows:String(rows.length),next_cursor:null,outcome},rows});
 const historyRow=(slot:string,outcome_id:string,event_kind:AnalyticsHistoryRow['event_kind'],p:bigint,buyer:string|null=null,gross='0',shares=0n):AnalyticsHistoryRow=>({kind:'history',...context,causal_id:{slot,block_ordinal:'0',outer_index:'0',inner_ordinal:'0'},event_kind,block_time:String(BigInt(now)-(42n-BigInt(slot))*60n),authority:buyer,gross_micro:buyer?gross:null,shares_q64:buyer?(shares*Q64).toString():null,stored_p_q64:p.toString(),availability:'available',unknown_reasons:[],outcome_id});
 // MODEL buy-only curve: every stored price only rises from ≈1.00 over ~12 minutes; the wallet buys the
 // selected outcome twice (10 shares each), so its average entry sits mid-curve.
 // Same ceil'd Q64 as the MODEL chain prices, so ticket, legend and tables all read e.g. 1.842.
 const price=(milli:bigint)=>(milli*Q64+999n)/1000n;
 const series=(outcome:string,points:readonly (readonly [string,bigint])[])=>points.map(([slot,milli],index)=>historyRow(slot,outcome,index===0?'MarketCreated':'Bought',price(milli)));
 const history=collection('history',(multi?[
  ...series('0',[['30',1000n],['32',1090n],['36',1300n],['41',1512n]]),historyRow('34','0','Bought',price(1210n),wallet,'12100000',10n),historyRow('38','0','Bought',price(1400n),wallet,'14000000',10n),
  ...series('1',[['30',1000n],['33',1100n],['37',1240n],['40',1338n]]),
  ...series('2',[['30',1000n],['35',1050n],['39',1080n],['42',1106n]]),
 ]:[
  ...series('0',[['30',1000n],['32',1080n],['36',1330n],['40',1660n],['42',1842n]]),historyRow('34','0','Bought',price(1210n),wallet,'12100000',10n),historyRow('38','0','Bought',price(1500n),wallet,'15000000',10n),
  ...series('1',[['30',1000n],['33',1050n],['37',1120n],['41',1214n]]),
 ]).sort((x,y)=>Number(x.kind==='history'&&y.kind==='history'?BigInt(x.causal_id.slot)-BigInt(y.causal_id.slot):0n)));
 // MODEL position basis matches the wallet's two buys (10 shares each): [average entry, current stored price] in milli-USDC.
 const basis:readonly (readonly [bigint,bigint])[]=multi?[[1305n,1512n],[1100n,1338n],[1050n,1106n]]:[[1355n,1842n],[1050n,1214n]];
 const position=(who:string,multiplier:bigint):AnalyticsPositionRow=>{
  const legs=basis.map(([avg,now_],index)=>({index,shares:10n*multiplier,entry:10n*multiplier*avg*1000n,value:10n*multiplier*now_*1000n,price:(now_*Q64+999n)/1000n}));
  const entry=legs.reduce((sum,leg)=>sum+leg.entry,0n),value=legs.reduce((sum,leg)=>sum+leg.value,0n);
  return {kind:'position',wallet:who,...context,source_id:String(input.original_terms.source_id),fixture_id:input.original_terms.fixture_id,status:'open',availability:'available',unknown_reasons:[],gross_micro:entry.toString(),buy_count:'2',
   outcomes:legs.map(leg=>({outcome_id:String(leg.index),shares_q64:(leg.shares*Q64).toString(),entry_gross_micro:leg.entry.toString(),average_entry:{gross_micro:leg.entry.toString(),shares_q64:(leg.shares*Q64).toString()},current_price_q64:leg.price.toString(),price_as_of_slot:'42',price_as_of_unix:now,indicative_curve_value_micro:leg.value.toString(),reference_change_num:(leg.value-leg.entry).toString(),reference_change_den_micro:leg.entry.toString(),availability:'available',unknown_reasons:[]})),
   indicative_availability:'available',indicative_unknown_reasons:[],indicative_curve_value_micro:value.toString(),reference_change_num:(value-entry).toString(),reference_change_den_micro:entry.toString(),terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null};
 };
 const positions=collection('positions',[position(wallet,2n),position(other,1n)]);
 const activity=collection('activity',history.rows.filter((row):row is AnalyticsHistoryRow=>row.kind==='history'&&row.event_kind==='Bought').map(row=>({...row,kind:'activity' as const})));
 let data:MarketAnalyticsData={history,positions,activity,holdersByOutcome:new Map(terms.outcomes.map(item=>[item.index,collection('holders',[...positions.rows],String(item.index))])),multiples:collection('results',[]),profits:{...collection('results',[]),page:{...collection('results',[]).page,metric:'profit'}},names:new Map([[wallet,'Early supporter'],[other,null]]),metadataUnavailable:[],metadataLimited:false};
 const resultMode=new URLSearchParams(location.search).get('result'),terminalStatus=resultMode==='resolved'?'resolved':resultMode==='void'?'void':'open';
 if(terminalStatus!=='open') {
  input.observed.status=terminalStatus;
  const terminalRows:AnalyticsResultRow[]=[wallet,other,third].map((who,index)=>({
   ...position(who,1n),kind:'result',status:terminalStatus,gross_micro:'10000000',outcomes:[],terminal_time:now,
   indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,
   winnings_micro:terminalStatus==='void'?'0':['32000000','24000000','18000000'][index]!,cashback_micro:'0',
   entitlement_micro:terminalStatus==='void'?'10000000':['32000000','24000000','18000000'][index]!,
   profit_micro:terminalStatus==='void'?'0':['22000000','14000000','8000000'][index]!,
   result_multiple:terminalStatus==='void'?null:{numerator:['32000000','24000000','18000000'][index]!,denominator:'10000000'},
   roi:terminalStatus==='void'?null:{numerator:['22000000','14000000','8000000'][index]!,denominator:'10000000'},
   refund_micro:terminalStatus==='void'?'10000000':'0',paid_micro:'0',claimable_micro:terminalStatus==='void'?'10000000':['32000000','24000000','18000000'][index]!,
  }));
  // Terminal market: open-position estimates are not shown — rows carry the terminal status and no indicative value.
  const terminalize=(row:AnalyticsPositionRow):AnalyticsPositionRow=>({...row,status:terminalStatus,indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,
   outcomes:row.outcomes.map(item=>({...item,current_price_q64:null,indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,availability:'unavailable',unknown_reasons:['terminal_lifecycle']}))} as AnalyticsPositionRow);
  const terminalPositions=collection('positions',(positions.rows as AnalyticsPositionRow[]).map(terminalize));
  data={...data,positions:terminalPositions,holdersByOutcome:new Map(terms.outcomes.map(item=>[item.index,collection('holders',[...terminalPositions.rows],String(item.index))])),multiples:collection('results',terminalStatus==='resolved'?terminalRows:[]),profits:{...collection('results',terminalRows),page:{...collection('results',terminalRows).page,metric:'profit'}}};
 }
 window.fp029Visual={ready:true,quotes:0,signatures:0};
 const unknown=new URLSearchParams(location.search).get('lock')==='unknown';
 type ModelPanel=Readonly<{retained:{id:string;state:'confirmed'|'UNKNOWN'}|null;confirmed:{id:string}|null;live:boolean;review:ReviewSnapshot|null;onQuote:(draft:PurchaseDraft)=>Promise<void>;onChange:()=>void}>;
 // `?ticket=quote`: MODEL quote only (same mechanism as fp029-ticket.tsx ?state=quote). Signing stays impossible: onSign refuses.
 const ticketQuote=new URLSearchParams(location.search).get('ticket')==='quote'&&terminalStatus==='open'&&!unknown;
 const makePanel=(requestedOutcome:number,model:ModelPanel)=><TradePanel requestedOutcome={requestedOutcome} outcomePrices={terminalStatus==='open'?outcomePrices:undefined} payoutLive={model.live} confirmedPurchase={model.confirmed?{id:model.confirmed.id,outcomeLabel:display.outcomes[requestedOutcome]?.label??display.outcomes[0]!.label}:null} terms={terms} displayQuestion={display.question} outcomeLabels={display.outcomes} disabledReason={ticketQuote?null:"Wallet signing is unavailable in this design fixture"} review={model.review} currentFingerprint={model.review?.fingerprint??null} onQuote={model.onQuote} onChange={model.onChange} onSign={async()=>{window.fp029Visual.signatures++;throw Error('No signatures in a design fixture');}} pending={false} walletConnected={true} marketState={terminalStatus==='open'?'open':'closed'} round={0} retainedOperation={unknown?{id:'model-unknown',state:'UNKNOWN'}:model.retained}/>;
 const displays=new Map([[JSON.stringify([input.market_id,input.terms_hash,input.question_key,input.original_terms]),display],...siblingDisplays]);
 const rows=projection.markets;
 // MODEL pool for the question meta row only; never a quote, debit or admission input.
 // MODEL outcome supplies (illustrative, non-zero) so the Your position payout estimate has a target; never live data.
 const modelSupply=multi?[6480n,8120n,2100n]:[6480n,8120n];
 const modelEconomics=(reserveR:bigint)=>({reserveR,totalGross:reserveR,buyCount:214n,outcomes:basis.map(([,now_],index)=>({r:0n,s:(modelSupply[index]??1000n)*Q64,p:(now_*Q64+999n)/1000n}))});
 const economics=modelEconomics(18_420_550_000n);
 // Closed MODEL pool display variants only; quote, chain and native conformance owners stay unchanged.
 const poolMode=wire.get('pool'),displayedEconomics=poolMode==='missing'?null:poolMode==='zero'?modelEconomics(0n):economics;
 // MODEL chain admission for the Your position payout block: synthetic, labelled; never a live source.
 const modelChain=(reserveR:bigint):ChainAdmission=>({terms,status:terminalStatus==='open'?0:terminalStatus==='void'?3:2,contextSlot:42n,epoch:0,genesis:'MODEL',sourceHealthy:true,expiresAt:Date.now()+3_600_000,economics:modelEconomics(reserveR)});
 const FLOW=[120_000_000n,45_000_000n,310_000_000n,80_000_000n];
 const outcomePrices=new Map(economics.outcomes.map((outcome,index)=>[index,outcome.p] as const));
 function VisualFixture(){
  const initial=new URLSearchParams(location.search).get('wallet');
  // MODEL PREVIEW controls: simulated pool flow (the only time payout counts as "live" here) and a synthetic confirmation.
  const [reserve,setReserve]=useState(economics.reserveR),[flow,setFlow]=useState(false),[retained,setRetained]=useState<{id:string;state:'confirmed'|'UNKNOWN'}|null>(null),[confirmed,setConfirmed]=useState<{id:string;n:number}|null>(null);
  useEffect(()=>{if(!flow)return;let step=0;const timer=setInterval(()=>setReserve(value=>value+FLOW[step++%FLOW.length]!),1500);return()=>clearInterval(timer);},[flow]);
  // `?ticket=quote`: shared MODEL quote (e2e/fixtures/fp029-ticket-model.ts) — a quote only; onSign still refuses.
  const modelQuote=useModelQuote(terms,{autoAmount:ticketQuote?'25.00':undefined});
  const quote=ticketQuote?{review:modelQuote.review,onQuote:async(draft:PurchaseDraft)=>{window.fp029Visual.quotes++;await modelQuote.onQuote(draft);},onChange:modelQuote.onChange}:{review:null,onQuote:async()=>{window.fp029Visual.quotes++;},onChange:()=>{}};
  function previewConfirm(){const n=(confirmed?.n??0)+1;setRetained({id:'model-buy-'+n,state:'confirmed'});setTimeout(()=>{setRetained(null);setConfirmed({id:'model-buy-'+n,n});},1500);}
  // The simulated reserve feeds only the MODEL chain (payout block); the question meta keeps the baseline pool.
  // Live ticks only for fresh data without an UNKNOWN lock (stale data never ticks).
  const flowAllowed=terminalStatus==='open'&&projection.freshness==='fresh'&&!unknown;
  const live=flow&&flowAllowed,chain=useMemo(()=>modelChain(reserve),[reserve]);
  const [selectedWallet,setWallet]=useState<string|null>(initial===wallet||initial===other?initial:null),[period,setPeriod]=useState<FinancialPeriod>('all-time'),[selectedOutcome,setOutcome]=useState(0);
  function navigate(path:string){
   const target=new URL(path,location.origin),profileMatch=target.pathname.match(/^\/profiles\/([^/]+)$/),marketMatch=target.pathname===`/markets/${terms.marketId}`;
   if(profileMatch&&(profileMatch[1]===wallet||profileMatch[1]===other)){setWallet(profileMatch[1]!);const url=new URL(location.href);url.pathname='/e2e/fixtures/fp029-market.html';url.searchParams.set('wallet',profileMatch[1]!);window.history.pushState(null,'',url);}
   else if(marketMatch){setWallet(null);setOutcome(Number(target.searchParams.get('o')??'0'));const url=new URL(location.href);url.pathname='/e2e/fixtures/fp029-market.html';url.searchParams.delete('wallet');url.searchParams.set('o',target.searchParams.get('o')??'0');window.history.pushState(null,'',url);}
  }
  function follow(event:MouseEvent<HTMLDivElement>){const link=(event.target as Element).closest('a');if(link&&event.button===0&&!event.ctrlKey&&!event.metaKey&&!event.shiftKey&&!event.altKey&&(/^\/(profiles|markets)\//).test(link.getAttribute('href')??'')){event.preventDefault();navigate(link.getAttribute('href')!);}}
  const completedPeriod=period==='match'?`match:${input.original_terms.source_id}:${input.original_terms.fixture_id}`:period;
  function walletCollection(view:WalletAnalyticsSnapshot['view'],rows:AnalyticsRow[],rowPeriod:string){return {page:{...collection(view,rows).page,binding:{...binding,wallet:selectedWallet!,market:null,market_id:null,terms_hash:null,outcome_ids:[]},view,period:rowPeriod} as WalletAnalyticsSnapshot,rows};}
  const financial:WalletProfileFinancial={
   summary:walletCollection('summary',[{kind:'summary',wallet:selectedWallet!,availability:'available',unknown_reasons:[],gross_micro:'0',profit_micro:'0',roi:null,resolved_count:'0',void_refunded_volume_micro:'0'}],completedPeriod),
   history:walletCollection('history',[],completedPeriod),positions:walletCollection('positions',positions.rows.filter(row=>'wallet' in row&&row.wallet===selectedWallet),period==='match'?completedPeriod:'all-time'),
   activity:walletCollection('activity',activity.rows.filter(row=>'authority' in row&&row.authority===selectedWallet),period==='match'?completedPeriod:'all-time')};
  return <div className="fixture-market-root" onClick={follow}><p className="fixture-evidence">MODEL · Illustrative prices and positions. Purchases are unavailable.</p><AppShell walletSlot={<span>Design fixture</span>} profileHref={`/profiles/${wallet}`} activeSection={selectedWallet?'profile':'markets'} demoMode="local-rehearsal">{selectedWallet?<div className="social-view"><h1>Wallet positions</h1><WalletProfile wallet={selectedWallet} profile={selectedWallet===wallet?{wallet,display_name:'Early supporter',version:'1',x_link:null}:null} metadataState={selectedWallet===wallet?'available':'absent'} financial={financial} period={period} onPeriodChange={setPeriod} currentMatch={{sourceId:String(input.original_terms.source_id),fixtureId:input.original_terms.fixture_id}} navigate={navigate}/></div>:<LiveHub projection={projection} rows={rows} displays={displays} economics={displayedEconomics} selectedId={input.market_id} panel={makePanel(selectedOutcome,{retained,confirmed,live,...quote})} chartSlot={<MarketAnalyticsChart data={data} marketId={terms.marketId} termsHash={terms.termsHash} outcomes={display.outcomes} wallet={wallet} outcome={selectedOutcome} archive={projection.history_class==='local_archive'||projection.freshness!=='fresh'}/>} dataSlot={<MarketAnalyticsTabs data={data} wallet={wallet} outcomes={display.outcomes} outcome={selectedOutcome} status={terminalStatus} winningOutcomeLabel={terminalStatus==='resolved'?display.outcomes[0]?.label??null:null}/>} shareSlot={<MarketShareActions marketId={terms.marketId} outcome={selectedOutcome} genesis={wallet} program={other} outcomes={display.outcomes}/>} positionSlot={<YourPosition terminal={terminalStatus!=='open'} positions={data.positions} wallet={wallet} outcomes={display.outcomes} chain={chain} live={live} confirmedPurchase={confirmed?{id:confirmed.id,outcome:selectedOutcome}:null}/>} rules={<><Disclosure id="fixture-rules" summary="Resolution rules"><h3>{display.question}</h3><p>Rules: {terms.rules}</p><p>MODEL fixture · rule text comes from the verified template market; the question, opening score and match shown here are illustrative.</p></Disclosure><Disclosure summary="Source & timing"><p aria-label="Score at opening">Score at opening · {input.original_terms.observed_birth_score.join(' – ')}</p><p>MODEL fixture · illustrative local archive observation; no live source.</p></Disclosure><Disclosure summary="Payout & fees"><p>Choose an outcome and buy shares. You cannot sell your position; it is held until settlement.</p></Disclosure><Disclosure summary="Market terms"><dl><dt>Market ID</dt><dd>{terms.marketId}</dd><dt>Outcomes</dt><dd>{display.outcomes.map(item=>item.label).join(' · ')}</dd></dl></Disclosure></>}/>}</AppShell>{!selectedWallet&&terminalStatus==='open'&&<div className="fixture-model-toolbar" role="group" aria-label="MODEL preview controls"><span className="fixture-evidence">MODEL PREVIEW · simulated</span>{flowAllowed&&<button type="button" aria-pressed={flow} onClick={()=>setFlow(value=>!value)}>{flow?'Stop simulated pool flow':'Start simulated pool flow'}</button>}<button type="button" onClick={previewConfirm}>MODEL PREVIEW · confirm purchase</button></div>}{new URLSearchParams(location.search).get('comments')==='prototype'&&<section className="fixture-comments-prototype" aria-label="MODEL comment composer"><p>MODEL · Prototype composer. Comments cannot be posted.</p><label>Prototype comment draft<textarea placeholder="Discuss the match"/></label><button type="button" disabled>Post unavailable</button><p>Production comments remain unavailable.</p></section>}</div>;
 }
 createRoot(document.getElementById('root')!).render(<VisualFixture/>);
}
