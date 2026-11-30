import type {AnalyticsResultRow} from '@flashpoint/client';
import {useState} from 'react';
import type {MarketAnalyticsCollection} from '../api/market-queries';
import {formatRatio} from '../display/format';
import {DataState} from '../components/data-state';
import {AnalyticsAsOf,AnalyticsWallet,usdc} from './market-activity';
import {behind,useTimeSelector} from './time-control';
import type {TicketTimeSource} from '../purchases/model-ticket';
import '../styles/ds35-results.css';
const MIN_GROSS=10_000_000n;
function results(collection:MarketAnalyticsCollection|null,metric:'multiple'|'profit'):readonly AnalyticsResultRow[]|null {
 if(!collection||collection.page.view!=='results'||collection.page.metric!==metric)return null;
 if(collection.rows.some(row=>row.kind!=='result'||row.market_id!==collection.page.binding.market_id||row.terms_hash!==collection.page.binding.terms_hash))return null;
 return collection.rows.filter((row):row is AnalyticsResultRow=>row.kind==='result');
}
/** Exact Test USDC with its unit; profit is signed with + / true minus. */
const money=(value:string|null)=>value===null?'Unavailable':`${usdc(BigInt(value))} USDC`;
const signedProfit=(value:string|null)=>value===null?'Unavailable':BigInt(value)>0n?'+'+money(value):money(value);
const profitClass=(value:string|null)=>value===null?'change-unavailable':BigInt(value)>0n?'change-positive':BigInt(value)<0n?'change-negative':'change-neutral';
type Names=ReadonlyMap<string,string|null>|undefined;
/** Visual rank uses the native list order; formatted ratios never participate in ranking. */
function ResultsPodium({rows,names,wallet}:{rows:readonly AnalyticsResultRow[];names:Names;wallet:string|null}) {
 return <ol className="results-podium" aria-label="Highest multiples podium">{rows.map((row,index)=><li className="result-card" data-rank={index+1} key={row.wallet}>
  {index===0&&<svg className="result-stars" width="92" height="40" viewBox="0 0 92 40" aria-hidden="true"><path d="M12 0 15 12 27 15 15 18 12 30 9 18 0 15 9 12Z M75 10 77 18 85 20 77 22 75 30 73 22 65 20 73 18Z" fill="var(--ds-star)"/></svg>}
  <span className="result-rank">#{index+1}</span><AnalyticsWallet wallet={row.wallet} names={names} peers={rows.map(item=>item.wallet)} you={wallet!==null&&row.wallet===wallet}/>
  <p className="result-multiple"><span>Result multiple · E/G</span><strong>{formatRatio(row.result_multiple)}</strong></p>
  <dl className="result-card-values"><dt>Profit · E − G</dt><dd className={profitClass(row.profit_micro)}>{signedProfit(row.profit_micro)}</dd><dt>Whole entry</dt><dd>{money(row.gross_micro)}</dd><dt>Entitlement</dt><dd>{money(row.entitlement_micro)}</dd><dt>Claimable</dt><dd>{money(row.claimable_micro)}</dd></dl>
 </li>)}</ol>;
}
function ResultsTable({rows,label,multiple,names,wallet,offset=0}:{rows:readonly AnalyticsResultRow[]|null|undefined;label:string;multiple:boolean;names:Names;wallet:string|null;offset?:number}) {
 if(!rows)return <DataState kind="unknown">{label} are unavailable. Refresh the market.</DataState>;
 if(!rows.length)return <DataState kind="empty">No verified results in this snapshot.</DataState>;
 const metric=multiple?'Result multiple · E/G':'Profit · E − G';
 return <div className="dt-wrap"><table className="dt dt-results"><caption className="ui-visually-hidden">{label}</caption><thead><tr><th scope="col" className="dt-rank">#</th><th scope="col" className="dt-who">Trader</th><th scope="col" className="num">Whole entry</th><th scope="col" className="num dt-main">{metric}</th><th scope="col" className="num">Entitlement</th><th scope="col" className="num">Claimable</th></tr></thead><tbody>{rows.map((row,index)=>{const you=wallet!==null&&row.wallet===wallet;return <tr key={row.wallet} className={you?'is-you':undefined}>
  <td data-label="#" className="dt-rank">{offset+index+1}</td>
  <td data-label="Trader" className="dt-who"><AnalyticsWallet wallet={row.wallet} names={names} peers={rows.map(item=>item.wallet)} you={you}/></td>
  <td data-label="Whole entry" className="num dt-sub">{money(row.gross_micro)}</td>
  <td data-label={metric} className={`num dt-main ${multiple?'':profitClass(row.profit_micro)}`}>{multiple?formatRatio(row.result_multiple):signedProfit(row.profit_micro)}</td>
  <td data-label="Entitlement" className="num dt-sub">{money(row.entitlement_micro)}</td>
  <td data-label="Claimable" className="num dt-chg">{money(row.claimable_micro)}</td>
 </tr>;})}</tbody></table></div>;
}
/* MODEL settlement (operator 2026-10-14 round 3): winners only, ranked by payout/paid, plain $ with 2 decimals; no raw micro integers, fractions or E/G labels. */
type ModelWinner=Readonly<{row:AnalyticsResultRow;paid:bigint;payout:bigint;profit:bigint}>;
const grouped=(value:bigint)=>value.toString().replace(/\B(?=(\d{3})+(?!\d))/g,',');
/** Micro-USDC → `$1,234.56` (half-up cents); signed adds `+`, negatives use U+2212. */
export function modelUsd(micro:bigint,signed=false):string {
 const abs=micro<0n?-micro:micro,cents=(abs+5_000n)/10_000n,text=`$${grouped(cents/100n)}.${(cents%100n).toString().padStart(2,'0')}`;
 return micro<0n&&cents>0n?'−'+text:signed&&micro>0n?'+'+text:text;
}
/** Payout ÷ paid, truncated: `×4.7`, `×143` from 100×. */
export function modelMultiple(paid:bigint,payout:bigint):string {
 if(paid<=0n||payout<0n)return 'Unavailable';
 const tenths=payout*10n/paid;return tenths>=1_000n?`×${grouped(payout/paid)}`:`×${tenths/10n}.${tenths%10n}`;
}
/** ROI rule: up to +100% → signed percent with 2 decimals; above +100% → the payout multiple. */
export function modelRoi(paid:bigint,payout:bigint):string {
 if(paid<=0n||payout<0n)return 'Unavailable';
 const profit=payout-paid;if(profit>paid)return modelMultiple(paid,payout);
 const abs=profit<0n?-profit:profit,hundredths=abs*10_000n/paid,text=`${grouped(hundredths/100n)}.${(hundredths%100n).toString().padStart(2,'0')}%`;
 return hundredths===0n?text:(profit<0n?'−':'+')+text;
}
function modelWinners(rows:readonly AnalyticsResultRow[]|undefined,order:'multiple'|'profit'):{winners:readonly ModelWinner[];losers:number}|undefined {
 if(!rows)return undefined;
 const entries=rows.flatMap(row=>row.gross_micro===null||row.entitlement_micro===null?[]:[{row,paid:BigInt(row.gross_micro),payout:BigInt(row.entitlement_micro),profit:BigInt(row.entitlement_micro)-BigInt(row.gross_micro)}]).filter(item=>item.paid>0n);
 const winners=entries.filter(item=>item.payout>0n);
 const sorted=[...winners].sort((a,b)=>{if(order==='profit')return a.profit===b.profit?0:a.profit>b.profit?-1:1;const left=a.payout*b.paid,right=b.payout*a.paid;return left===right?0:left>right?-1:1;});
 return {winners:sorted,losers:rows.length-winners.length};
}
const traderNames=(names:Names,wallet:string|null)=>{if(wallet===null)return names;const next=new Map(names??[]);next.set(wallet,'You');return next;};
function ModelTrader({winner,peers,names,wallet}:{winner:ModelWinner;peers:readonly string[];names:Names;wallet:string|null}) {
 return <AnalyticsWallet wallet={winner.row.wallet} names={traderNames(names,wallet)} peers={peers} short/>;
}
function ModelPodium({rows,names,wallet}:{rows:readonly ModelWinner[];names:Names;wallet:string|null}) {
 const peers=rows.map(item=>item.row.wallet);
 return <ol className="results-podium ds35-results-podium" data-count={rows.length} aria-label="Highest multiples podium">{rows.map((item,index)=>{const roi=modelRoi(item.paid,item.payout),multiple=modelMultiple(item.paid,item.payout);return <li className="result-card ds35-result-card" data-rank={index+1} data-you={wallet!==null&&item.row.wallet===wallet?'true':undefined} key={item.row.wallet}>
  {index===0&&<svg className="result-stars" width="92" height="40" viewBox="0 0 92 40" aria-hidden="true"><path d="M12 0 15 12 27 15 15 18 12 30 9 18 0 15 9 12Z M75 10 77 18 85 20 77 22 75 30 73 22 65 20 73 18Z" fill="var(--ds-star)"/></svg>}
  <span className="result-rank">#{index+1}</span><ModelTrader winner={item} peers={peers} names={names} wallet={wallet}/>
  <p className="ds35-result-hero" title={`Multiple ${multiple} · ROI ${roi}`}><span className="ds35-result-kicker">{roi===multiple?'Multiple':'ROI'}</span><strong className="change-positive">{roi}</strong></p>
  <p className="ds35-result-profit change-positive">{modelUsd(item.profit,true)} profit</p>
  <p className="ds35-result-flow">Paid {modelUsd(item.paid)} → Payout {modelUsd(item.payout)}</p>
 </li>;})}</ol>;
}
function ModelTable({rows,label,names,wallet,offset=0,pinned=null}:{rows:readonly ModelWinner[];label:string;names:Names;wallet:string|null;offset?:number;pinned?:{winner:ModelWinner;rank:number}|null}) {
 const visible=rows.map((winner,index)=>({winner,rank:offset+index+1,pinned:false}));
 if(pinned)visible.push({...pinned,pinned:true});
 const peers=visible.map(item=>item.winner.row.wallet);
 return <div className="dt-wrap"><table className="dt dt-results ds35-results-table"><caption className="ui-visually-hidden">{label}</caption><thead><tr><th scope="col" className="dt-rank">#</th><th scope="col" className="dt-who">Trader</th><th scope="col" className="num">Paid</th><th scope="col" className="num">Payout</th><th scope="col" className="num dt-main">Profit</th><th scope="col" className="num">ROI</th></tr></thead><tbody>{visible.map(({winner:item,rank,pinned:ownRank})=>{const you=wallet!==null&&item.row.wallet===wallet;return <tr key={item.row.wallet} className={you?'is-you':undefined} data-pinned-you={ownRank?'true':undefined}>
  <td data-label="#" className="dt-rank" aria-label={ownRank?`Your rank ${rank}`:undefined}>{rank}</td>
  <td data-label="Trader" className="dt-who"><ModelTrader winner={item} peers={peers} names={names} wallet={wallet}/></td>
  <td data-label="Paid" className="num dt-sub">{modelUsd(item.paid)}</td>
  <td data-label="Payout" className="num dt-sub">{modelUsd(item.payout)}</td>
  <td data-label="Profit" className={`num dt-main ${item.profit>0n?'change-positive':item.profit<0n?'change-negative':'change-neutral'}`}>{modelUsd(item.profit,true)}</td>
  <td data-label="ROI" className="num dt-chg">{modelRoi(item.paid,item.payout)}</td>
 </tr>;})}</tbody></table></div>;
}
const losersNote=(count:number)=>count>0?<p className="ds35-results-losers">{count} losing {count===1?'entry':'entries'} not shown</p>:null;
const MODEL_RESULTS_LIMIT=10;
function ModelResolved({multiples,profits,names,wallet,winningOutcomeLabel}:{multiples:MarketAnalyticsCollection|null;profits:MarketAnalyticsCollection|null;names:Names;wallet:string|null;winningOutcomeLabel:string|null}) {
 const [allMultiples,setAllMultiples]=useState(false),[allProfits,setAllProfits]=useState(false);
 const ranked=modelWinners(results(multiples,'multiple')?.filter(row=>row.status==='resolved'&&row.availability==='available'&&row.gross_micro!==null&&BigInt(row.gross_micro)>=MIN_GROSS),'multiple');
 const byProfit=modelWinners(results(profits,'profit')?.filter(row=>row.status==='resolved'&&row.availability==='available'),'profit');
 /* Podium: up to three highest multiples with positive profit only; ranked order puts every profit > 0 winner first. */
 const firstNonPositive=ranked?.winners.findIndex(item=>item.profit<=0n)??-1,podiumCount=Math.min(3,firstNonPositive<0?ranked?.winners.length??0:firstNonPositive);
 const podium=ranked?.winners.slice(0,podiumCount)??[],rest=ranked?.winners.slice(podiumCount)??[];
 const multipleRows=allMultiples?rest:rest.slice(0,MODEL_RESULTS_LIMIT-podiumCount);
 const profitRows=allProfits?byProfit?.winners??[]:byProfit?.winners.slice(0,MODEL_RESULTS_LIMIT)??[];
 const multipleOwnRank=wallet===null?-1:ranked?.winners.findIndex(item=>item.row.wallet===wallet)??-1;
 const profitOwnRank=wallet===null?-1:byProfit?.winners.findIndex(item=>item.row.wallet===wallet)??-1;
 const multiplePinned=!allMultiples&&multipleOwnRank>=MODEL_RESULTS_LIMIT?{winner:ranked!.winners[multipleOwnRank]!,rank:multipleOwnRank+1}:null;
 const profitPinned=!allProfits&&profitOwnRank>=MODEL_RESULTS_LIMIT?{winner:byProfit!.winners[profitOwnRank]!,rank:profitOwnRank+1}:null;
 return <section className="market-result ds35-results" aria-label="Market results"><h2>Market resolved · MODEL settlement</h2><p className="market-result-winner">{winningOutcomeLabel===null?'Verified winning outcome is unavailable.':'Winning outcome · '+winningOutcomeLabel}</p>
  <div className="market-result-head"><h2>Highest multiples</h2><p className="market-result-threshold">Winners · at least $10 total entry</p></div>{multiples&&<AnalyticsAsOf collection={multiples}/>}
  {!ranked?<DataState kind="unknown">Highest multiples are unavailable. Refresh the market.</DataState>:!ranked.winners.length?<DataState kind="empty">No winning entries in this snapshot.</DataState>:<>{podium.length>0&&<ModelPodium rows={podium} names={names} wallet={wallet}/>}{multipleRows.length>0&&<ModelTable rows={multipleRows} label="Highest multiples" names={names} wallet={wallet} offset={podium.length} pinned={multiplePinned}/>}</>}
  {ranked&&ranked.winners.length>MODEL_RESULTS_LIMIT&&<button type="button" className="dt-more" aria-label={allMultiples?`Show top ${MODEL_RESULTS_LIMIT} highest multiples`:`Show all ${ranked.winners.length} highest multiples`} aria-expanded={allMultiples} onClick={()=>setAllMultiples(value=>!value)}>{allMultiples?`Show top ${MODEL_RESULTS_LIMIT}`:`Show all ${ranked.winners.length}`}</button>}
  {ranked&&losersNote(ranked.losers)}
  <div className="market-result-head"><h2>Largest profit</h2></div>{profits&&<AnalyticsAsOf collection={profits}/>}
  {!byProfit?<DataState kind="unknown">Largest profit is unavailable. Refresh the market.</DataState>:!byProfit.winners.length?<DataState kind="empty">No winning entries in this snapshot.</DataState>:<ModelTable rows={profitRows} label="Largest profit" names={names} wallet={wallet} pinned={profitPinned}/>}
  {byProfit&&byProfit.winners.length>MODEL_RESULTS_LIMIT&&<button type="button" className="dt-more" aria-label={allProfits?`Show top ${MODEL_RESULTS_LIMIT} largest profit`:`Show all ${byProfit.winners.length} largest profit`} aria-expanded={allProfits} onClick={()=>setAllProfits(value=>!value)}>{allProfits?`Show top ${MODEL_RESULTS_LIMIT}`:`Show all ${byProfit.winners.length}`}</button>}
  {byProfit&&losersNote(byProfit.losers)}
  <p className="dt-foot">Multiple is payout divided by the amount paid; profit is payout minus the amount paid. Losing entries are not listed.</p>
 </section>;
}
export function MarketResults({status,multiples,profits,names,winningOutcomeLabel=null,wallet=null,evidence,timeSource}:{status:string;winningOutcomeLabel?:string|null;multiples:MarketAnalyticsCollection|null;profits:MarketAnalyticsCollection|null;names?:ReadonlyMap<string,string|null>;wallet?:string|null;evidence?:'model';timeSource?:TicketTimeSource}) {
 const timeBehind=useTimeSelector(timeSource,behind,false);
 if(timeBehind)return <section className="market-result" aria-label="Market data"><p>Release to update</p></section>;
 if(status==='void') {
  const rows=results(profits,'profit')?.filter(row=>row.status==='void'&&row.availability==='available');
  return <section className="market-result market-result-void" aria-label="Market cancelled"><h2>Cancelled · full refund{evidence==='model'?' · MODEL':''}</h2><p className="market-result-note">Refunds are separate from winning profit and multiples.</p>{profits&&<AnalyticsAsOf collection={profits}/>}{rows?.length?<ul className="dt-list">{rows.map(row=><li key={row.wallet} className={wallet!==null&&row.wallet===wallet?'is-you':undefined}><AnalyticsWallet wallet={row.wallet} names={names} peers={rows.map(item=>item.wallet)} you={wallet!==null&&row.wallet===wallet}/><span className="dt-refund">Refund {money(row.refund_micro)}</span></li>)}</ul>:<DataState kind="unknown">Verified refunds are unavailable right now.</DataState>}</section>;
 }
 if(status!=='resolved')return null;
 if(evidence==='model'){
  const marketKey=[multiples,profits].map(collection=>{
   const binding=collection?.page.binding;
   return binding?`${binding.market_id}:${binding.terms_hash}`:'pending';
  }).join('|');
  return <ModelResolved key={marketKey} multiples={multiples} profits={profits} names={names} wallet={wallet} winningOutcomeLabel={winningOutcomeLabel}/>;
 }
 const multipleRows=results(multiples,'multiple')?.filter(row=>row.status==='resolved'&&row.availability==='available'&&row.gross_micro!==null&&BigInt(row.gross_micro)>=MIN_GROSS&&row.result_multiple!==null),profitRows=results(profits,'profit')?.filter(row=>row.status==='resolved'&&row.availability==='available');
 return <section className="market-result" aria-label="Market results"><h2>Market resolved{evidence==='model'?' · MODEL settlement':''}</h2><p className="market-result-winner">{winningOutcomeLabel===null?'Verified winning outcome is unavailable.':'Winning outcome · '+winningOutcomeLabel}</p>
  <div className="market-result-head"><h2>Highest multiples</h2><p className="market-result-threshold">At least $10 total entry</p></div>{multiples&&<AnalyticsAsOf collection={multiples}/>}
  {multipleRows?.length?<><ResultsPodium rows={multipleRows.slice(0,3)} names={names} wallet={wallet}/>{multipleRows.length>3&&<ResultsTable rows={multipleRows.slice(3)} label="Highest multiples" multiple names={names} wallet={wallet} offset={3}/>}</>:<ResultsTable rows={multipleRows} label="Highest multiples" multiple names={names} wallet={wallet}/>}
  <div className="market-result-head"><h2>Largest profit</h2></div>{profits&&<AnalyticsAsOf collection={profits}/>}
  <ResultsTable rows={profitRows} label="Largest profit" multiple={false} names={names} wallet={wallet}/>
  <p className="dt-foot">Result multiple is entitlement divided by whole entry. Profit excludes that original entry; claimed status does not change the result.</p>
 </section>;
}
