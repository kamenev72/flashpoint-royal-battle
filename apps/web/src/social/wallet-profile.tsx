import {isOutcomeActivity,outcomeMatchesWallet,OutcomeActivity} from '../markets/market-activity';
import type {FinancialPeriod,SocialPublicProfile,WalletAnalyticsSnapshot,AnalyticsSnapshotV2,AnalyticsPositionRow,AnalyticsResultRow,AnalyticsSummaryRow,AnalyticsActivityRow} from '@flashpoint/client';
import {useEffect,useId,useRef,useState,type KeyboardEvent,type ReactNode} from 'react';
import {address} from '@solana/kit';
import {Button} from '../components/ui/button';
import {Tabs,TabsList,TabsTrigger,TabsContent} from '../components/ui/tabs';
import {formatChange,formatUsdExact2,shortAddress,walletLabel,type ExactRatio} from '../display/format';
import {formatTokensExactQ64,formatTokensFixedQ64} from '../display/tokens';
import {fixed} from '../purchases/your-position';
import {ProfileRail,type ProfileRailData} from './profile-rail';
import {DataState} from '../components/data-state';
import {formatMoney,formatRoi,type DemoDisplayMode} from './accounting';
import type {SocialMarketLabel} from './social-view';
import {modelRoi} from './leaderboard-view';

export type WalletAnalyticsCollection=Readonly<{page:WalletAnalyticsSnapshot|AnalyticsSnapshotV2;rows:readonly (WalletAnalyticsSnapshot['rows'][number]|AnalyticsSnapshotV2['rows'][number])[]}>;
export type WalletProfileFinancial=Readonly<{summary:WalletAnalyticsCollection;history:WalletAnalyticsCollection;positions:WalletAnalyticsCollection;activity:WalletAnalyticsCollection}>;
export type WalletProfileProps=Readonly<{
 wallet:string;
 demoMode?:DemoDisplayMode;
 profile:Readonly<Pick<SocialPublicProfile,'wallet'|'display_name'|'version'|'x_link'>>|null;
 metadataState:'available'|'absent'|'unavailable';
 financial:WalletProfileFinancial|null;
 period:FinancialPeriod;
 onPeriodChange:(period:FinancialPeriod)=>void;
 onRefresh?:()=>void;
 loading?:boolean;
 error?:boolean;
 navigate?:(path:string)=>void;
 currentMatch?:Readonly<{sourceId:string;fixtureId:string}>;
 onShareMarket?:(marketId:string)=>void;
 shareableMarketIds?:readonly string[];
 shareBusy?:boolean;
 /** Verified all-time rank from an existing ranking owner; the chip is omitted when absent. */
 rank?:Readonly<{position:string;scope:'all-time'}>|null;
 /** Existing owner edit flow for the connected wallet; the action is omitted when absent. */
 onEditProfile?:()=>void;
 /** Optional leaderboard rail fed by the existing leaderboard read (no fetch here); hidden ≤1024px. */
 rail?:ProfileRailData|null;
 /** operator 2026-10-14 round 2 (MODEL only): fictional market question/outcome labels; absent → market id suffix. */
 marketLabel?:(marketId:string)=>SocialMarketLabel|null;
 /** operator 2026-10-14 round 3 (MODEL only): small prototype notice beside the name, no 'Match' period,
  * ×multiplier ROI above +100% and a compact profit chart. Absent in production (markup unchanged). */
 model?:Readonly<{notice:string}>;
}>;
type MarketLabelProps=Readonly<{marketLabel?:WalletProfileProps['marketLabel'];modelRoi?:boolean}>;
/** MODEL ROI text (see leaderboard modelRoi); unavailable stays the shared Change owner's dash. */
function ModelRoi({value}:{value:ExactRatio|null}){
 const text=modelRoi(value);if(text===null)return <Change compact value={null}/>;
 const sign=text.startsWith('\u2212')?'negative':text==='0%'?'neutral':'positive';
 return <span className={`change-${sign}`} title={formatChange(value).exact??undefined}>{text}</span>;
}
const marketName=(marketId:string,marketLabel?:WalletProfileProps['marketLabel'])=>marketLabel?.(marketId)?.question??`Market ${marketId.slice(-6)}`;
function ProfileLink({path,navigate,children,label}:{path:string;navigate?:WalletProfileProps['navigate'];children:ReactNode;label?:string}) {
 return <a href={path} aria-label={label} onClick={event=>{if(navigate&&event.button===0&&!event.ctrlKey&&!event.metaKey&&!event.shiftKey&&!event.altKey){event.preventDefault();navigate(path);}}}>{children}</a>;
}
function observedTime(seconds:string):string {
 const milliseconds=BigInt(seconds)*1000n;
 return milliseconds>=-8640000000000000n&&milliseconds<=8640000000000000n?new Date(Number(milliseconds)).toISOString():'Observed time unavailable';
}
function money(value:string|null,signed=false):string {
 return value===null?'Unavailable':formatUsdExact2(BigInt(value),signed);
}
const Q64=1n<<64n;
/** FP-060 step 6: tokens on real routes (1 share = 1,000 tokens): exact-to-the-digit truncated text, the exact count in the title. */
const tokens=(value:string)=>formatTokensFixedQ64(BigInt(value),3),exactTokens=(value:string)=>`Exact ${formatTokensExactQ64(BigInt(value))} tokens`;
/** Avg entry price (USDC per share = USDC per 1K tokens) exactly as the ticket's Your position computes it: entry gross micro ÷ Q64 shares, truncated to 3 digits. */
function averageEntry(outcome:AnalyticsPositionRow['outcomes'][number]):string {
 const gross=outcome.average_entry?.gross_micro,shares=outcome.average_entry?.shares_q64;
 if(!gross||!shares||!/^\d+$/.test(gross)||!/^\d+$/.test(shares)||BigInt(shares)===0n)return '—';
 return fixed(BigInt(gross)*Q64,BigInt(shares)*1_000_000n,3);
}
function change(num:string|null,den:string|null):ExactRatio|null {return num===null||den===null?null:{numerator:num,denominator:den};}
function Change({value,compact=false}:{value:ExactRatio|null;compact?:boolean}){
 const display=formatChange(value);
 return <><span className={`change-${display.sign}`} title={display.exact??undefined}>{display.text}</span>{!compact&&display.exact!==null&&<details className="wallet-exact"><summary>Exact ratio</summary>{display.exact}</details>}</>;
}
function profitTone(value:string|null):string {
 return value===null?'change-unavailable':BigInt(value)>0n?'change-positive':BigInt(value)<0n?'change-negative':'change-neutral';
}
function referenceReason(reasons:readonly string[]):string {
 if(reasons.some(reason=>reason==='missing_price'||reason==='zero_price'))return 'Current curve price unavailable.';
 if(reasons.includes('price_snapshot_mismatch'))return 'Current price snapshot is unconfirmed.';
 if(reasons.some(reason=>reason==='missing_entry_basis'||reason==='zero_entry_basis'))return 'Entry history is incomplete.';
 return 'Reference estimate unavailable.';
}
function snapshotFence(page:WalletAnalyticsSnapshot|AnalyticsSnapshotV2):string {
 const b=page.binding,c=page.coverage;
 return JSON.stringify([page.schema_version,'model_version' in page?page.model_version:null,page.snapshot_id,page.expires_at,page.as_of,page.as_of_unix,page.commitment,b.genesis,b.program,b.wallet,b.market,b.market_id,b.terms_hash,b.outcome_ids,c.source,c.complete,c.origin_admitted,c.as_of,c.census_slot,c.intervals.map(interval=>[interval.from,interval.to]),c.unknown_reasons]);
}
function rootProofComplete(page:WalletAnalyticsSnapshot|AnalyticsSnapshotV2):boolean {
 const coverage=page.coverage;
 return coverage.complete&&coverage.origin_admitted===true&&coverage.source==='committed_snapshot'&&coverage.as_of===page.as_of&&coverage.census_slot===page.as_of&&coverage.unknown_reasons.length===0&&coverage.intervals.length===1&&coverage.intervals[0]?.from==='0'&&coverage.intervals[0]?.to===page.as_of;
}
function rowPartial(row:WalletAnalyticsSnapshot['rows'][number]|AnalyticsSnapshotV2['rows'][number]):boolean {
 return row.availability!=='available'||row.kind==='position'&&(row.status==='open'||row.status==='paused')&&(row.indicative_availability!=='available'||row.outcomes.some(outcome=>outcome.availability!=='available'));
}
/** UI context defence only: the SDK owns decimal admission, arithmetic and pagination. */
function financialState(financial:WalletProfileFinancial,wallet:string,period:FinancialPeriod,currentMatch:WalletProfileProps['currentMatch']):'ready'|'mixed'|'partial'|'expired' {
 const completedPeriod=period==='match'&&currentMatch?`match:${currentMatch.sourceId}:${currentMatch.fixtureId}`:period;
 const lifetimePeriod=period==='match'?completedPeriod:'all-time',fence=snapshotFence(financial.summary.page);
 for(const [view,collection] of Object.entries(financial)) {
  const page=collection.page,expected=view==='summary'||view==='history'?completedPeriod:lifetimePeriod;
  if(page.view!==view||page.period!==expected||page.binding.wallet!==wallet||page.commitment!=='finalized'||snapshotFence(page)!==fence)return 'mixed';
  if(BigInt(page.expires_at)<=BigInt(Math.floor(Date.now()/1000)))return 'expired';
  if(collection.rows.some(row=>view==='activity'?(isOutcomeActivity(row)?page.schema_version!==2||!outcomeMatchesWallet(row,wallet):page.schema_version===2||row.kind!=='activity'||(row.authority!==wallet&&!(row.availability==='unavailable'&&row.authority===null))||!['Bought','Settled'].includes(row.event_kind)):view==='summary'?row.kind!=='summary'||row.wallet!==wallet:view==='positions'?row.kind!=='position'||row.wallet!==wallet:(row.kind!=='result'&&row.kind!=='position')||row.wallet!==wallet||!['resolved','void'].includes(row.status)))return 'mixed';
  for(const row of collection.rows)if(row.kind==='position'||row.kind==='result'){
   if(row.outcomes.length<2||row.outcomes.length>8||row.outcomes.some((outcome,index)=>outcome.outcome_id!==String(index)))return 'mixed';
  }
 }
 return Object.values(financial).some(collection=>collection.page.availability!=='available'||!rootProofComplete(collection.page)||collection.rows.some(rowPartial))?'partial':'ready';
}
export type SettledCurvePoint=Readonly<{time:bigint;cumulative:bigint;settled:number}>;
const sameRows=(page:WalletAnalyticsSnapshot|AnalyticsSnapshotV2,rows:readonly unknown[]):boolean=>{try{return BigInt(page.total_rows)===BigInt(rows.length);}catch{return false;}};
/**
 * Cumulative settled Profit by verified resolution time. Built only from the complete,
 * root-proven completed-position history; the last point must reproduce the summary
 * Profit (and resolved count) exactly, otherwise no curve is drawn.
 */
export function settledProfitCurve(history:WalletAnalyticsCollection,summary:AnalyticsSummaryRow|undefined,summaryProven:boolean):readonly SettledCurvePoint[]|null {
 if(!summaryProven||summary?.availability!=='available'||summary.profit_micro===null)return null;
 const page=history.page;
 if(page.view!=='history'||page.availability!=='available'||!rootProofComplete(page)||!sameRows(page,history.rows))return null;
 const totals=new Map<bigint,{profit:bigint;settled:number}>();let resolved=0;
 try {
  for(const row of history.rows){
   if(row.kind!=='result'&&row.kind!=='position')return null;
   if(row.availability!=='available')return null;
   if(row.status==='void')continue;
   if(row.status!=='resolved'||row.terminal_time===null||row.profit_micro===null)return null;
   const time=BigInt(row.terminal_time),entry=totals.get(time);resolved++;
   totals.set(time,{profit:(entry?.profit??0n)+BigInt(row.profit_micro),settled:(entry?.settled??0)+1});
  }
  if(totals.size===0)return null;
  if(summary.resolved_count!==null&&BigInt(summary.resolved_count)!==BigInt(resolved))return null;
  let cumulative=0n;
  const points=[...totals.entries()].sort(([a],[b])=>a<b?-1:a>b?1:0).map(([time,value])=>{cumulative+=value.profit;return {time,cumulative,settled:value.settled};});
  return cumulative===BigInt(summary.profit_micro)?points:null;
 } catch {return null;}
}
/** Monotone cubic (Fritsch–Carlson) path strictly through every point; no overshoot between points. */
export function monotonePath(points:readonly (readonly [number,number])[]):string {
 const n=points.length,f=(value:number)=>Number(value.toFixed(2)).toString();
 if(n===0)return '';
 let path=`M${f(points[0]![0])} ${f(points[0]![1])}`;
 if(n===1)return path;
 const d:number[]=[],m:number[]=[];
 for(let k=0;k<n-1;k++){const dx=points[k+1]![0]-points[k]![0];d.push(dx===0?0:(points[k+1]![1]-points[k]![1])/dx);}
 m.push(d[0]!);for(let k=1;k<n-1;k++)m.push(d[k-1]!*d[k]!<=0?0:(d[k-1]!+d[k]!)/2);m.push(d[n-2]!);
 for(let k=0;k<n-1;k++){
  if(d[k]===0){m[k]=0;m[k+1]=0;continue;}
  const a=m[k]!/d[k]!,b=m[k+1]!/d[k]!,r=a*a+b*b;
  if(r>9){const t=3/Math.sqrt(r);m[k]=t*a*d[k]!;m[k+1]=t*b*d[k]!;}
 }
 for(let k=0;k<n-1;k++){
  const [x0,y0]=points[k]!,[x1,y1]=points[k+1]!,h=(x1-x0)/3;
  path+=` C${f(x0+h)} ${f(y0+m[k]!*h)} ${f(x1-h)} ${f(y1-m[k+1]!*h)} ${f(x1)} ${f(y1)}`;
 }
 return path;
}
function curveDate(seconds:bigint):string {
 const milliseconds=seconds*1000n;
 if(milliseconds<-8640000000000000n||milliseconds>8640000000000000n)return 'Date unavailable';
 return new Intl.DateTimeFormat('en-US',{month:'short',day:'numeric',year:'numeric',timeZone:'UTC'}).format(new Date(Number(milliseconds)));
}
function shortTime(seconds:string):string {
 const milliseconds=BigInt(seconds)*1000n;
 if(milliseconds<-8640000000000000n||milliseconds>8640000000000000n)return 'time unavailable';
 const date=new Date(Number(milliseconds));
 return `${new Intl.DateTimeFormat('en-US',{month:'short',day:'numeric',year:'numeric',timeZone:'UTC'}).format(date)} · ${date.toISOString().slice(11,16)} UTC`;
}
function inRange(seconds:string):Date|null {
 if(!/^-?\d+$/.test(seconds))return null;const milliseconds=BigInt(seconds)*1000n;
 return milliseconds<-8640000000000000n||milliseconds>8640000000000000n?null:new Date(Number(milliseconds));
}
function shortDate(seconds:string):string {
 const date=inRange(seconds);return date?new Intl.DateTimeFormat('en-US',{month:'short',day:'numeric',timeZone:'UTC'}).format(date):'time unavailable';
}
function activityTime(seconds:string):string {
 const date=inRange(seconds);return date?new Intl.DateTimeFormat('en-US',{month:'short',day:'numeric',hour:'2-digit',minute:'2-digit',second:'2-digit',hourCycle:'h23',timeZone:'UTC'}).format(date):'Verified block time unavailable';
}
const W=1000,H=240;
function SettledCurve({points,active,onActive}:{points:readonly SettledCurvePoint[];active:number|null;onActive:(index:number|null)=>void}) {
 const gradient='wallet-curve-'+useId().replace(/[^\w-]/g,'');
 const first=points[0]!.time,last=points[points.length-1]!.time,span=last-first;
 // The 0 origin sits just before the first verified settlement; it is not a data point.
 const start=first-(span>0n?span/24n:1n),range=Number(last-start)||1;
 const values=[0,...points.map(point=>Number(point.cumulative))],low=Math.min(...values),high=Math.max(...values),spread=(high-low)||1,pad=spread*.12;
 const y=(value:number)=>(high+pad-value)/(spread+2*pad)*H,x=(time:bigint)=>Number(time-start)/range*W;
 const coords:[number,number][]=[[0,y(0)],...points.map(point=>[x(point.time),y(Number(point.cumulative))] as [number,number])];
 const line=monotonePath(coords),end=coords[coords.length-1]!,tone=points[points.length-1]!.cumulative<0n?'negative':'positive';
 const shown=active===null?points.length-1:active,at=coords[shown+1]!,point=points[shown]!;
 function nearest(clientX:number,rect:DOMRect){
  const target=(clientX-rect.left)/(rect.width||1)*W;let best=0;
  for(let index=1;index<points.length;index++)if(Math.abs(coords[index+1]![0]-target)<Math.abs(coords[best+1]![0]-target))best=index;
  return best;
 }
 function onKey(event:KeyboardEvent<HTMLDivElement>){
  const current=active??points.length-1,next=event.key==='ArrowLeft'||event.key==='ArrowDown'?Math.max(0,current-1):event.key==='ArrowRight'||event.key==='ArrowUp'?Math.min(points.length-1,current+1):event.key==='Home'?0:event.key==='End'||event.key==='Escape'?points.length-1:null;
  if(next===null)return;event.preventDefault();onActive(next);
 }
 const left=(value:number)=>`${(value/W*100).toFixed(3)}%`,top=(value:number)=>`${(value/H*100).toFixed(3)}%`;
 return <div className={`wallet-curve wallet-curve--${tone}`} role="slider" tabIndex={0} aria-label="Cumulative settled profit by resolution time"
  aria-valuemin={1} aria-valuemax={points.length} aria-valuenow={shown+1} aria-valuetext={`${curveDate(point.time)}: ${money(point.cumulative.toString(),true)} cumulative settled profit`}
  onPointerMove={event=>onActive(nearest(event.clientX,event.currentTarget.getBoundingClientRect()))} onPointerLeave={()=>onActive(null)}
  onFocus={()=>onActive(active??points.length-1)} onBlur={()=>onActive(null)} onKeyDown={onKey}>
  <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" aria-hidden="true" focusable="false">
   <defs><linearGradient id={gradient} x1="0" y1="0" x2="0" y2="1"><stop offset="0" className="wallet-curve-stop"/><stop offset="1" className="wallet-curve-stop wallet-curve-stop--end"/></linearGradient></defs>
   <path className="wallet-curve-zero" d={`M0 ${y(0).toFixed(2)} H${W}`} vectorEffect="non-scaling-stroke"/>
   <path className="wallet-curve-area" d={`${line} L${end[0].toFixed(2)} ${H} L0 ${H} Z`} fill={`url(#${gradient})`}/>
   <path className="wallet-curve-line" d={line} vectorEffect="non-scaling-stroke"/>
  </svg>
  <i className="wallet-curve-end" aria-hidden="true" style={{left:left(end[0]),top:top(end[1])}}/>
  {active!==null&&<><span className="wallet-curve-guide" aria-hidden="true" style={{left:left(at[0])}}/><i className="wallet-curve-ring" aria-hidden="true" style={{left:left(at[0]),top:top(at[1])}}/></>}
 </div>;
}
function Outcome({path,navigate,id,name}:{path:string;navigate?:WalletProfileProps['navigate'];id:string;name?:string|undefined}) {
 return <span className="wallet-outcome"><i className={`wallet-marker wallet-marker--${Number(id)%5}`} aria-hidden="true"/><ProfileLink path={path} navigate={navigate}>{name??`Outcome ${id}`}</ProfileLink></span>;
}
function Positions({rows,navigate,match,admitted,listed}:{rows:readonly AnalyticsPositionRow[];navigate?:WalletProfileProps['navigate'];match:boolean;admitted:boolean;listed:boolean}) {
 return <section aria-label="Public wallet positions">
  <div className="social-table-scroll wallet-table"><table className="wallet-positions"><caption className="ui-visually-hidden">Public positions · {match?'match, lifetime entry basis':'lifetime basis'}</caption>
   <thead><tr><th scope="col" className="wallet-m-a">Market</th><th scope="col" className="wallet-m-hide">Outcome</th><th scope="col" className="wallet-number wallet-m-hide">Tokens</th><th scope="col" className="wallet-number wallet-m-hide" title="Gross USDC per 1K tokens, incl. fee">Avg entry <span className="wallet-est">USDC / 1K tokens</span></th><th scope="col" className="wallet-number wallet-m-b"><span aria-hidden="true">Value <span className="wallet-est">est.</span></span><span className="ui-visually-hidden">Indicative value</span></th><th scope="col" className="wallet-number wallet-m-hide">Change</th></tr></thead>
   {rows.map(row=>{
    const terminal=row.status==='resolved'||row.status==='void',available=admitted&&row.availability==='available',indicative=available&&row.indicative_availability==='available';
    const shown=row.outcomes.filter(outcome=>!available||outcome.shares_q64!=='0'||outcome.entry_gross_micro!=='0');
    const market=<><ProfileLink path={`/markets/${row.market_id}`} navigate={navigate}>Market {row.market_id.slice(-6)}</ProfileLink><small>{row.status==='paused'?'Paused':row.status==='open'?'Open':row.status==='resolved'?'Resolved':'Cancelled'}{shown.length>1?` · ${shown.length} outcomes`:''}</small></>;
    const value=terminal?'Terminal · see settled result':money(indicative?row.indicative_curve_value_micro:null);
    const held=(outcome:AnalyticsPositionRow['outcomes'][number])=><>
     <td data-label="Tokens" className="wallet-number wallet-shares wallet-m-c" title={available&&outcome.shares_q64!==null?exactTokens(outcome.shares_q64):undefined}>{available&&outcome.shares_q64!==null?`${tokens(outcome.shares_q64)} tokens`:'Unavailable'}</td>
     <td data-label="Avg entry" className="wallet-number wallet-entry wallet-m-c" title={available?`Entry ${money(outcome.entry_gross_micro)} incl. fee · USDC per 1K tokens`:undefined}>{available?averageEntry(outcome):'Unavailable'}</td></>;
    const single=shown.length===1?shown[0]!:null;
    // One held outcome: the market-level owner values are the row values (no UI arithmetic).
    if(single)return <tbody key={row.market_id}><tr className="wallet-position-single">
     <th scope="row" className="wallet-market wallet-m-a">{market}</th>
     <td data-label="Outcome" className="wallet-outcome-cell wallet-m-c"><Outcome path={`/markets/${row.market_id}?o=${single.outcome_id}`} navigate={navigate} id={single.outcome_id}/></td>
     {held(single)}
     <td data-label="Value est." className="wallet-number wallet-value wallet-m-b">{value}{!terminal&&!indicative&&single.unknown_reasons.length>0&&<small>{referenceReason(single.unknown_reasons)}</small>}</td>
     <td data-label="Change" className="wallet-number wallet-change wallet-m-d">{terminal?'Unavailable':<Change compact value={indicative?change(row.reference_change_num,row.reference_change_den_micro):null}/>}</td>
    </tr></tbody>;
    return <tbody key={row.market_id} className="wallet-position-group">
    <tr className="wallet-position-market">
     <th scope="rowgroup" colSpan={4} className="wallet-market wallet-m-a">{market}</th>
     <td data-label="Value est." className="wallet-number wallet-value wallet-m-b">{value}</td>
     <td data-label="Change" className="wallet-number wallet-change wallet-m-d">{terminal?'Unavailable':<Change value={indicative?change(row.reference_change_num,row.reference_change_den_micro):null}/>}</td>
    </tr>
    {shown.map(outcome=>{const valued=available&&outcome.availability==='available';return <tr key={outcome.outcome_id} className="wallet-position-outcome">
     <td className="wallet-gap wallet-m-hide"/>
     <th scope="row" className="wallet-outcome-cell wallet-m-a wallet-m-sub"><Outcome path={`/markets/${row.market_id}?o=${outcome.outcome_id}`} navigate={navigate} id={outcome.outcome_id}/></th>
     {held(outcome)}
     <td data-label="Value est." className="wallet-number wallet-value wallet-m-b">{terminal?'—':money(valued?outcome.indicative_curve_value_micro:null)}{!terminal&&outcome.unknown_reasons.length>0&&<small>{referenceReason(outcome.unknown_reasons)}</small>}</td>
     <td data-label="Change" className="wallet-number wallet-change wallet-m-d">{terminal?'—':<Change compact value={valued?change(outcome.reference_change_num,outcome.reference_change_den_micro):null}/>}</td>
    </tr>;})}
   </tbody>;})}
  </table>{rows.length===0&&(listed?<p className="wallet-empty">No public positions in this snapshot.</p>:<DataState kind="unknown">Public positions unavailable.</DataState>)}</div>
 </section>;
}
type CompletedRow=AnalyticsResultRow|AnalyticsPositionRow;
type ShareProps=Pick<WalletProfileProps,'onShareMarket'|'shareableMarketIds'|'shareBusy'>;
function CompletedHistory({rows,navigate,onShareMarket,shareableMarketIds,shareBusy,admitted,listed,demoMode,marketLabel,modelRoi:roiModel}:{rows:readonly CompletedRow[];demoMode?:DemoDisplayMode;navigate?:WalletProfileProps['navigate'];admitted:boolean;listed:boolean}&ShareProps&MarketLabelProps) {
 return <div className="social-table-scroll wallet-table"><table className="wallet-history"><caption className="ui-visually-hidden">Completed positions</caption><thead><tr><th scope="col" className="wallet-m-a">Market</th><th scope="col" className="wallet-m-hide">Outcome</th><th scope="col" className="wallet-m-hide">Result</th><th scope="col" className="wallet-number wallet-m-hide">Entry</th><th scope="col" className="wallet-number wallet-m-hide">Payout</th><th scope="col" className="wallet-number wallet-m-b">Profit</th><th scope="col" className="wallet-number wallet-m-hide">Claimable</th>{onShareMarket&&<th scope="col" className="wallet-m-hide"><span className="ui-visually-hidden">Share</span></th>}</tr></thead><tbody>
  {rows.map(row=>{const available=admitted&&row.availability==='available',resolved=row.status==='resolved';return <tr key={row.market_id}>
   <th scope="row" className="wallet-m-a"><ProfileLink path={`/markets/${row.market_id}`} navigate={navigate}>{marketName(row.market_id,marketLabel)}</ProfileLink><div className="wallet-row-meta"><small title={row.terminal_time===null?undefined:shortTime(row.terminal_time)}>Settled {row.terminal_time===null?'time unavailable':shortDate(row.terminal_time)}</small>
    <details className="wallet-exact"><summary>Position details</summary><dl>{([['Gross entry',row.gross_micro],['Profit',row.profit_micro],['Entitlement',row.entitlement_micro],['Already paid',row.paid_micro],['Claimable',row.claimable_micro],['Refund',row.refund_micro]] as const).map(([label,value])=><div key={label}><dt>{label}</dt><dd>{formatMoney(available?value:null,demoMode)}</dd></div>)}<div><dt>Exact ROI</dt><dd>{formatRoi(available&&resolved?row.roi:null)}</dd></div></dl></details></div>
   </th>
   <td data-label="Outcome" className="wallet-outcomes wallet-m-c"><ul>{row.outcomes.filter(outcome=>!available||outcome.shares_q64!=='0'||outcome.entry_gross_micro!=='0').map(outcome=><li key={outcome.outcome_id}><Outcome path={`/markets/${row.market_id}?o=${outcome.outcome_id}`} navigate={navigate} id={outcome.outcome_id} name={marketLabel?.(row.market_id)?.outcomes[Number(outcome.outcome_id)]}/></li>)}</ul></td>
   <td data-label="Result" className="wallet-m-c">{/* Won/Lost reads the native winnings field only; no UI arithmetic. */}<span className={`wallet-result wallet-result--${resolved?'resolved':'void'}`}>{resolved?(available&&row.winnings_micro!==null?(row.winnings_micro!=='0'?'Won':'Lost'):'Resolved'):'Cancelled · refund'}</span></td>
   <td data-label="Entry" className="wallet-number wallet-m-hide">{money(available?row.gross_micro:null)}</td>
   <td data-label="Payout" className="wallet-number wallet-m-d">{resolved?money(available?row.entitlement_micro:null):'—'}</td>
   <td data-label="Profit" className={`wallet-number wallet-profit wallet-m-b ${profitTone(available&&resolved?row.profit_micro:null)}`}>{resolved?money(available?row.profit_micro:null,true):'—'}{resolved&&<small>{roiModel?<ModelRoi value={available?row.roi:null}/>:<Change compact value={available?row.roi:null}/>}</small>}</td>
   <td className="wallet-number wallet-m-e"><span className="wallet-m-label">Claimable </span>{money(available?row.claimable_micro:null)}</td>
   {onShareMarket&&<td data-label="Share" className="wallet-share-cell wallet-m-f"><Button disabled={shareBusy||!shareableMarketIds?.includes(row.market_id)} onClick={()=>onShareMarket(row.market_id)}>Share</Button>{!shareableMarketIds?.includes(row.market_id)&&<small>Link not ready</small>}</td>}
  </tr>;})}
 </tbody></table>{rows.length===0&&(listed?<p className="wallet-empty">No completed positions in this period.</p>:<DataState kind="unknown">Completed positions unavailable.</DataState>)}</div>;
}
function WalletActivity({rows,navigate,match,admitted,listed}:{rows:WalletAnalyticsCollection['rows'];navigate?:WalletProfileProps['navigate'];match:boolean;admitted:boolean;listed:boolean}) {
 const outcomes=rows.filter(isOutcomeActivity);if(outcomes.length>0)return <OutcomeActivity rows={outcomes} admitted={admitted} caption={'Public wallet activity · '+(match?'match':'lifetime')}/>;
 const events=rows.filter((row):row is AnalyticsActivityRow=>row.kind==='activity');
 return <div className="social-table-scroll wallet-table"><table className="wallet-activity"><caption className="ui-visually-hidden">Public wallet activity · {match?'match':'lifetime'}</caption><thead><tr><th scope="col" className="wallet-m-hide">Time (UTC)</th><th scope="col" className="wallet-m-a">Market</th><th scope="col" className="wallet-m-hide">Action</th><th scope="col" className="wallet-number wallet-m-b">Amount</th><th scope="col" className="wallet-number wallet-m-hide">Tokens</th></tr></thead><tbody>
  {events.map(row=><tr key={`${row.causal_id.slot}:${row.causal_id.block_ordinal}:${row.causal_id.outer_index}:${row.causal_id.inner_ordinal}`}>
   <td data-label="Time" className="wallet-as-of wallet-m-c" title={`Slot ${row.causal_id.slot} · block ${row.causal_id.block_ordinal} · outer ${row.causal_id.outer_index} · inner ${row.causal_id.inner_ordinal}`}>{row.block_time===null?'Verified block time unavailable':activityTime(row.block_time)}</td>
   <th scope="row" className="wallet-m-a"><ProfileLink path={`/markets/${row.market_id}`} navigate={navigate}>Market {row.market_id.slice(-6)}</ProfileLink></th>
   <td data-label="Action" className="wallet-m-c wallet-action-cell">{row.event_kind}{row.outcome_id!==null&&<Outcome path={`/markets/${row.market_id}?o=${row.outcome_id}`} navigate={navigate} id={row.outcome_id}/>}</td>
   <td data-label="Amount" className="wallet-number wallet-m-b">{row.event_kind==='Bought'?money(admitted&&row.availability==='available'?row.gross_micro:null):'—'}</td>
   <td data-label="Tokens" className="wallet-number wallet-m-d" title={admitted&&row.availability==='available'&&row.shares_q64!==null?exactTokens(row.shares_q64):undefined}>{admitted&&row.availability==='available'&&row.shares_q64!==null?tokens(row.shares_q64):'Unavailable'}</td>
  </tr>)}
 </tbody></table>{rows.length===0&&(listed?<p className="wallet-empty">No public wallet activity in this snapshot.</p>:<DataState kind="unknown">Public wallet activity unavailable.</DataState>)}</div>;
}
/** Count of open/paused positions only: no wallet-level mark-to-market sum (native owners are the only money source). */
function openPositionCount(collection:WalletAnalyticsCollection):number|null {
 if(!verifiedList(collection))return null;
 return collection.rows.filter(row=>row.kind==='position'&&(row.status==='open'||row.status==='paused')).length;
}
const PERIOD_LABEL:Record<FinancialPeriod,string>={'7d':'Last 7 days','all-time':'All time',match:'This match'};
const NO_RESULTS:Record<FinancialPeriod,string>={'7d':'No settled results in the last 7 days','all-time':'No settled results yet',match:'No settled results in this match'};
/** A list is verified (counts and empty claims allowed) only when available, root-proven and fully paged — as the market tabs' verifiedCount. */
function verifiedList(collection:WalletAnalyticsCollection):boolean {return collection.page.availability==='available'&&rootProofComplete(collection.page)&&sameRows(collection.page,collection.rows);}
function count(collection:WalletAnalyticsCollection):string|null {return verifiedList(collection)&&/^\d{1,6}$/.test(collection.page.total_rows)?collection.page.total_rows:null;}
type WalletTab='open'|'history'|'activity';
function WalletFinancial({data,navigate,onShareMarket,shareableMarketIds,shareBusy,periodControl,period,tab,onTab,demoMode,marketLabel,modelRoi:roiModel}:{data:WalletProfileFinancial;demoMode?:DemoDisplayMode;navigate?:WalletProfileProps['navigate'];periodControl:ReactNode;period:FinancialPeriod;tab:WalletTab;onTab:(tab:WalletTab)=>void}&ShareProps&MarketLabelProps) {
 const summary=data.summary.rows.find((row):row is AnalyticsSummaryRow=>row.kind==='summary'),page=data.summary.page;
 const proven=rootProofComplete(page),available=proven&&summary?.availability==='available',match=page.period.startsWith('match:');
 const curve=settledProfitCurve(data.history,summary,proven),[active,setActive]=useState<number|null>(null);
 const hovered=curve&&active!==null?curve[active]??null:null,openCount=openPositionCount(data.positions);
 const profit=hovered?hovered.cumulative.toString():available?summary.profit_micro:null;
 // A period with no settled results is not a zero result: say so instead of showing $0.
 const none=!hovered&&available&&summary.resolved_count==='0';
 const tabCount=(collection:WalletAnalyticsCollection)=>{const value=count(collection);return value===null?null:<span className="wallet-tab-count" aria-hidden="true">{value}</span>;};
 return <>
  <section className="wallet-settled" aria-label="Settled profit">
   <div className="wallet-settled-accounting" role="group" aria-label="Completed RESOLVED accounting">
    <div className="wallet-settled-head">
     <dl className="wallet-settled-hero"><div><dt>Profit</dt><dd className={none?'change-unavailable wallet-settled-none':profitTone(profit)}>{none?NO_RESULTS[period]:money(profit,true)}</dd></div></dl>
     <p className="wallet-settled-caption">{hovered?<span className="wallet-settled-when">{curveDate(hovered.time)} · cumulative after {hovered.settled===1?'1 settlement':`${hovered.settled} settlements`}</span>:<span>{PERIOD_LABEL[period]}</span>}</p>
     {periodControl}
    </div>
    {curve?<SettledCurve points={curve} active={active} onActive={setActive}/>:!none&&<p className="wallet-curve-none">No verified settlement history to chart for this period.</p>}
    <dl className="wallet-stats">
     <div><dt>ROI</dt><dd>{roiModel?<ModelRoi value={available&&!none?summary.roi:null}/>:<Change compact value={available&&!none?summary.roi:null}/>}</dd></div>
     <div><dt>Resolved entry</dt><dd>{none?'—':money(available?summary.gross_micro:null)}</dd></div>
    </dl>
    <div className="wallet-settled-secondary">
     <dl><div><dt>Resolved markets</dt><dd>{none?'—':available?summary.resolved_count??'Unavailable':'Unavailable'}</dd></div><div><dt>VOID refunds <span className="wallet-est">· excluded from ROI</span></dt><dd>{money(available?summary.void_refunded_volume_micro:null)}</dd></div></dl>
     <p className="wallet-settled-label">Settled accounting · RESOLVED markets only.</p>
    </div>
   </div>
   <div className="wallet-indicative" role="group" aria-label="Open positions · not settled"><dl><div><dt>Open positions</dt><dd>{openCount===null?'Unavailable':openCount}</dd><dd className="wallet-indicative-note">Value est. per position · indicative</dd></div></dl></div>
  </section>
  {/* The selected tab is owned by the screen, so a period change or refresh keeps it. */}
  <Tabs value={tab} onValueChange={value=>onTab(value as WalletTab)} className="wallet-tabs">
   <TabsList aria-label="Public wallet data"><TabsTrigger value="open">Open positions{tabCount(data.positions)}</TabsTrigger><TabsTrigger value="history">History{none?null:tabCount(data.history)}</TabsTrigger><TabsTrigger value="activity">Activity{tabCount(data.activity)}</TabsTrigger></TabsList>
   <TabsContent value="open"><Positions rows={data.positions.rows.filter((row):row is AnalyticsPositionRow=>row.kind==='position')} navigate={navigate} match={match} admitted={rootProofComplete(data.positions.page)} listed={verifiedList(data.positions)}/></TabsContent>
   <TabsContent value="history"><CompletedHistory demoMode={demoMode} rows={data.history.rows.filter((row):row is CompletedRow=>row.kind==='result'||row.kind==='position')} navigate={navigate} onShareMarket={onShareMarket} shareableMarketIds={shareableMarketIds} shareBusy={shareBusy} admitted={rootProofComplete(data.history.page)} listed={verifiedList(data.history)}{...(marketLabel?{marketLabel}:{})}{...(roiModel?{modelRoi:true}:{})}/></TabsContent>
   <TabsContent value="activity"><WalletActivity rows={data.activity.rows} navigate={navigate} match={match} admitted={rootProofComplete(data.activity.page)} listed={verifiedList(data.activity)}/></TabsContent>
  </Tabs>
  <details className="wallet-exact wallet-financial-fence"><summary>Data details</summary><p className="wallet-as-of">Value est. is an indicative curve reference, not settled Profit. Positions are held to settlement; change is versus entry including the Flashpoint fee.</p><p className="wallet-as-of">Financial snapshot {page.snapshot_id} · finalized · as of slot {page.as_of} · Financial observation UTC {page.as_of_unix!==null?observedTime(page.as_of_unix):'unavailable'} · Source {page.coverage.source} · root coverage {rootProofComplete(page)?'complete':'incomplete'}</p></details>
 </>;
}
function CopyIcon(){return <svg className="wallet-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true" focusable="false"><rect x="9" y="9" width="11" height="11" rx="1"/><path d="M5 15V5a1 1 0 011-1h10"/></svg>;}
function ShareIcon(){return <svg className="wallet-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true" focusable="false"><path d="M4 12v7a1 1 0 001 1h14a1 1 0 001-1v-7"/><path d="M16 6l-4-4-4 4"/><path d="M12 2v13"/></svg>;}
/** Route identity remounts ephemeral actions; the query owner fences financial requests. */
export function WalletProfile(props:WalletProfileProps){
 try{address(props.wallet);}catch{return <p role="alert">Wallet address unavailable. Open a profile using a full valid public address.</p>;}
 return <WalletProfileScreen key={props.wallet} {...props}/>;
}
type CopyState='copied'|'denied'|'link-copied'|'link-denied'|null;
function WalletProfileScreen({wallet,profile,metadataState,financial,period,onPeriodChange,onRefresh,loading,error,navigate,currentMatch,onShareMarket,shareableMarketIds,shareBusy,rank,onEditProfile,rail,demoMode,marketLabel,model}:WalletProfileProps) {
 const [copied,setCopied]=useState<CopyState>(null),[tab,setTab]=useState<WalletTab>(marketLabel?'history':'open'),mounted=useRef(true),periodId=useId();
 useEffect(()=>{mounted.current=true;return()=>{mounted.current=false;};},[]);
 const shownProfile=metadataState==='available'&&profile?.wallet===wallet?profile:null;
 const state=metadataState==='available'&&shownProfile===null?'unavailable':metadataState;
 const financialStatus=financial===null?null:financialState(financial,wallet,period,currentMatch);
 const label=walletLabel(wallet,shownProfile?.display_name??null),x=shownProfile?.x_link??null;
 async function copyText(text:string,done:CopyState,denied:CopyState){
  setCopied(null);
  try{if(!navigator.clipboard?.writeText)throw Error('Clipboard unavailable');await navigator.clipboard.writeText(text);if(mounted.current)setCopied(done);}
  catch{if(mounted.current)setCopied(denied);}
 }
 const periodControl=<div className="wallet-periods" role="group" aria-labelledby={periodId}>
  <span id={periodId} className="ui-visually-hidden">Completed result period</span>
  {([['7d','1W','1W · Last 7 days'],['all-time','All','All time'],['match','Match','This match']] as const).filter(([value])=>!model||value!=='match').map(([value,text,name])=><Button key={value} variant="ghost" className="wallet-period" aria-label={name} aria-pressed={period===value} disabled={value==='match'&&!currentMatch} onClick={()=>onPeriodChange(value)}>{text}</Button>)}
 </div>;
 const showFinancial=(financialStatus==='ready'||financialStatus==='partial')&&financial!==null&&!loading&&!error;
 return <section className={`wallet-profile${rail?' wallet-profile--rail':''}${model?' wallet-profile--model':''}`} aria-label="Public wallet profile">
  {rail&&<ProfileRail data={rail} current={wallet} navigate={navigate}/>}
  <div className="wallet-profile-main">
  <header className="wallet-profile-header">
   <span className="social-avatar wallet-avatar" aria-hidden="true">{shownProfile?.display_name?.slice(0,1)??wallet.slice(-2)}</span>
   <div className="wallet-identity">
    <div className="wallet-name-row">
     <h2 className={shownProfile?.display_name?'wallet-name':'wallet-name wallet-name-address'}>{label}</h2>
     {model&&<span className="wallet-model-note">{model.notice.charAt(0).toUpperCase()+model.notice.slice(1).toLowerCase()}</span>}
     {x&&<p className="wallet-x-line"><a className="wallet-x-chip" href={`https://x.com/${x.handle}`} aria-label={`@${x.handle} on X`} rel="noreferrer"><span aria-hidden="true">X</span><span className="ui-visually-hidden">@{x.handle}</span></a><span className="ui-visually-hidden"> · Verified on X{x.evidence_class==='simulated'?' · Test evidence':''}</span></p>}
    </div>
    <div className="wallet-address-row">
     <ProfileLink path={`/profiles/${wallet}`} navigate={navigate} label="Canonical wallet profile"><span className="social-address" title={wallet}>{shortAddress(wallet)}</span></ProfileLink>
     <Button variant="ghost" className="wallet-copy" onClick={()=>void copyText(wallet,'copied','denied')} aria-label="Copy full wallet address"><CopyIcon/><span className="wallet-copy-text">Copy</span></Button>
     {rank&&<span className="wallet-rank">#{rank.position}<span>all time</span></span>}
     {x?.evidence_class==='simulated'&&<span className="wallet-fixture-badge">Fixture / not live</span>}
    </div>
   </div>
   <div className="wallet-actions">
    <Button className="wallet-action" aria-label="Share profile link" onClick={()=>void copyText(new URL(`/profiles/${wallet}`,location.origin).href,'link-copied','link-denied')}><ShareIcon/><span className="wallet-action-text">Share</span></Button>
    {onEditProfile&&<Button className="wallet-action" onClick={onEditProfile}>Edit profile</Button>}
   </div>
   {(copied!==null||state==='absent'||state==='unavailable')&&<div className="wallet-metadata">
     {copied==='copied'&&<p role="status">Wallet address copied.</p>}
     {copied==='denied'&&<p role="status" className="wallet-copy-fallback">Copy unavailable · select the full address: <code>{wallet}</code></p>}
     {copied==='link-copied'&&<p role="status">Profile link copied.</p>}
     {copied==='link-denied'&&<p role="status">Copy unavailable. Use the canonical profile link above.</p>}
     {state==='absent'&&<p>No profile metadata yet. Public on-chain positions remain visible.</p>}
     {state==='unavailable'&&<p role="status">Profile metadata unavailable. Public on-chain positions remain visible.</p>}
   </div>}
  </header>
  {!showFinancial&&<div className="wallet-period-bar">{periodControl}</div>}
  {onRefresh&&<Button variant="quiet" className="wallet-refresh" onClick={onRefresh}>Refresh public data</Button>}
  {loading&&<p role="status">Loading public wallet data…</p>}
  {(error||financial===null)&&!loading&&<p role="alert">Public financial data unavailable.</p>}
  {financialStatus==='mixed'&&!loading&&<p role="alert">Public financial snapshot changed. Refresh public data.</p>}
  {financialStatus==='expired'&&!loading&&<p role="alert">Public financial snapshot expired. Refresh public data.</p>}
  {financialStatus==='partial'&&!loading&&<p role="status">Public financial data is partial. Unavailable values remain hidden.</p>}
  {showFinancial&&<WalletFinancial demoMode={demoMode} data={financial} navigate={navigate} onShareMarket={onShareMarket} shareableMarketIds={shareableMarketIds} shareBusy={shareBusy} periodControl={periodControl} period={period} tab={tab} onTab={setTab}{...(marketLabel?{marketLabel}:{})}{...(model?{modelRoi:true}:{})}/>}
     {shownProfile&&<details className="wallet-exact wallet-profile-meta"><summary>Profile metadata</summary><p className="wallet-as-of">Metadata version {shownProfile.version}</p>{x&&<p className="wallet-as-of">Metadata observation: <time>{observedTime(x.observed_at)}</time> · {x.method}</p>}</details>}
  </div>
 </section>;
}
