/** MODEL-only ticket states for FP-029 visual acceptance (ticket owner). No provider, signing, transfer or money execution. */
import {createRoot} from 'react-dom/client';
import {useEffect,useState} from 'react';
import type {AnalyticsPositionRow,ImmutableTerms} from '@flashpoint/client';
import {TradePanel} from '../../src/purchases/trade-panel';
import {YourPosition} from '../../src/purchases/your-position';
import type {MarketAnalyticsCollection} from '../../src/api/market-queries';
import type {ChainAdmission} from '../../src/markets/market-model';
import {modelReview,typeAmount,useModelQuote} from './fp029-ticket-model';
import '../../src/styles/app.css';
import '../../src/styles/ds33.css';
const Q64=1n<<64n;
const params=new URLSearchParams(location.search),state=params.get('state')??'paused',multi=params.get('market')==='multi';
const wallet='MODEL1111111111111111111111111111111111111';
const binary:ImmutableTerms={question:'MODEL question',period:'full',rules:'MODEL rules',outcomes:[{index:0,label:'Yes'},{index:1,label:'No'}],score:null,evidence:'simulated',termsHash:'model-terms',marketId:'model-market'};
const three:ImmutableTerms={...binary,outcomes:[{index:0,label:'Team 1'},{index:1,label:'Team 2'},{index:2,label:'No goal'}]};
const terms=multi?three:binary;
const labels=multi?[{index:0,label:'North'},{index:1,label:'River'},{index:2,label:'No goal'}]:[{index:0,label:'YES'},{index:1,label:'NO'}];
// Illustrative MODEL curve prices; production passes only verified owner values.
const up=(thousandths:bigint)=>(Q64*thousandths+999n)/1000n;
const prices=new Map<number,bigint>(multi?[[0,up(2318n)],[1,up(1902n)],[2,up(1287n)]]:[[0,up(1842n)],[1,up(1214n)]]);
const review=modelReview(terms,wallet);
const outcome=(id:number,shares:bigint,gross:bigint,value:bigint):AnalyticsPositionRow['outcomes'][number]=>({outcome_id:String(id),shares_q64:up(shares*10n).toString(),entry_gross_micro:gross.toString(),average_entry:{gross_micro:gross.toString(),shares_q64:up(shares*10n).toString()},current_price_q64:prices.get(id)!.toString(),price_as_of_slot:'42',price_as_of_unix:'0',indicative_curve_value_micro:value.toString(),reference_change_num:(value-gross).toString(),reference_change_den_micro:gross.toString(),availability:'available',unknown_reasons:[]});
const row={kind:'position',wallet,market:'model',market_id:terms.marketId,terms_hash:terms.termsHash,source_id:'0',fixture_id:'0',status:'open',availability:'available',unknown_reasons:[],gross_micro:'70533000',buy_count:'2',outcomes:[outcome(0,5240n,70_533_000n,96_520_000n)],indicative_availability:'available',indicative_unknown_reasons:[],indicative_curve_value_micro:'96520000',reference_change_num:'25987000',reference_change_den_micro:'70533000',terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null} as unknown as AnalyticsPositionRow;
const positions={page:{view:'positions',availability:'available',coverage:{complete:true},binding:{market_id:terms.marketId,terms_hash:terms.termsHash}},rows:[row]} as unknown as MarketAnalyticsCollection;
// MODEL chain admission (fresh, healthy, open) so the position payout block can be previewed; never a live source.
const modelChain=(reserveR:bigint):ChainAdmission=>({terms,status:state==='paused'?1:0,contextSlot:42n,epoch:0,genesis:'MODEL',sourceHealthy:true,expiresAt:Date.now()+3_600_000,economics:{reserveR,totalGross:0n,buyCount:214n,outcomes:labels.map((_,i)=>({r:0n,s:(i===0?6480n:i===1?8120n:2100n)*Q64,p:prices.get(i)!}))}});
// Simulated pool flow steps (micro-USDC added to the pool): quiet, soft, pop and burst tiers in turn.
const FLOW=[9_000_000n,60_000_000n,250_000_000n,15_000_000n,900_000_000n,4_000_000n];
function Fixture(){
 const quote=useModelQuote(terms);
 const [reserve,setReserve]=useState(18_420_550_000n),[flow,setFlow]=useState(params.get('flow')==='1'),[retained,setRetained]=useState<{id:string;state:'confirmed'|'UNKNOWN'}|null>(state==='unknown'?{id:'model',state:'UNKNOWN'}:null),[confirmed,setConfirmed]=useState<{id:string;n:number}|null>(null);
 const quoting=state==='quote'||state==='settings'||state==='paused'||state==='nowallet';
 useEffect(()=>{
  if(quoting)setTimeout(()=>typeAmount('25.00'),30);
  if(state==='settings')setTimeout(()=>document.querySelector<HTMLButtonElement>('button[aria-label="Trade settings"]')?.click(),700);
 },[]);
 useEffect(()=>{if(!flow)return;let step=0;const timer=setInterval(()=>setReserve(value=>value+FLOW[step++%FLOW.length]!),1500);return()=>clearInterval(timer);},[flow]);
 function previewConfirm(){const n=(confirmed?.n??0)+1;setRetained({id:'model-buy-'+n,state:'confirmed'});setTimeout(()=>{setRetained(null);setConfirmed({id:'model-buy-'+n,n});},1500);}
 const live=state!=='paused';
 return <div className="fp029-ticket-fixture" style={{display:'grid',justifyContent:'end',padding:'2.5rem 2rem',minHeight:'100vh'}}>
  <div style={{width:'min(var(--ds-ticket-w),calc(100vw - 2rem))',display:'flex',flexDirection:'column',gap:'1rem'}}>
   <p className="fixture-evidence">MODEL · illustrative ticket state “{state}”. The Buy button is a MODEL no-op: no wallet, no signature.</p>
   <TradePanel terms={terms} outcomeLabels={labels} outcomePrices={prices} payoutLive={live} disabledReason={state==='signing'?'Wallet signing is unavailable in this design fixture':null} {...quote}
    pending={false}
    walletConnected={state!=='nowallet'} marketState={state==='paused'?'paused':'open'} retainedOperation={retained} confirmedPurchase={confirmed?{id:confirmed.id,outcomeLabel:labels[0]!.label,shares:review.quotedShares}:null}/>
   <YourPosition positions={positions} wallet={wallet} outcomes={labels} chain={modelChain(reserve)} live={live} confirmedPurchase={confirmed?{id:confirmed.id,outcome:0,addedMicro:36_870_000n}:null}/>
   <div className="fixture-evidence" style={{display:'flex',flexWrap:'wrap',gap:'.5rem',alignItems:'center'}}>
    <span>MODEL PREVIEW · simulated pool flow</span>
    <button type="button" aria-pressed={flow} onClick={()=>setFlow(value=>!value)}>{flow?'Stop simulated pool flow':'Start simulated pool flow'}</button>
    <button type="button" onClick={previewConfirm}>MODEL PREVIEW · confirm purchase</button>
   </div>
  </div>
 </div>;
}
createRoot(document.getElementById('root')!).render(<Fixture/>);
