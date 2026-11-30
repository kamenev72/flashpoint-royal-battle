import type {MarketsProjection,NativeTermsInput} from '@flashpoint/client';
import type {MarketDisplay} from '../display/teams';
import type {MarketEconomics} from '../markets/market-economics';
import {outcomeRole} from '../markets/market-model';
import {PoolSummary} from '../markets/pool-summary';
import {CheckIcon,InfoIcon,ClockIcon,XIcon} from '../components/icons';
type Observed=MarketsProjection['markets'][number]['observed'];
export function MarketRow({row,display,observed,economics,selected,style}:{row:NativeTermsInput;display?:MarketDisplay;observed?:Observed;economics?:MarketEconomics|null;selected:boolean;style?:React.CSSProperties}){
 const winner=display?.outcomes.find(o=>o.index===observed?.winning_outcome)?.label;
 const status=observed?.status==='open'?'Market open':observed?.status==='paused'?'Market paused':observed?.status==='resolved'?`Settled: ${winner??'Result confirmed'}`:observed?.status==='void'?'Cancelled — full refund':'Awaiting market status';
 return <article className="market-row" aria-label={display?.question??'Awaiting verification'} aria-current={selected?'true':undefined} style={style}>
  <header>{selected?<h1 id={`question-${row.market_id}`}><a href={`/markets/${row.market_id}`}>{display?.question??'Awaiting verification'}</a></h1>:<h2><a href={`/markets/${row.market_id}`}>{display?.question??'Awaiting verification'}</a></h2>}<p className="market-status" data-state={observed?.status??'unknown'} title="Market status from the latest read-only update">{observed?.status==='open'?<span className="market-status-dot" aria-hidden="true"/>:observed?.status==='resolved'?<CheckIcon/>:observed?.status==='void'?<XIcon/>:<ClockIcon/>}{status}<InfoIcon/></p></header>
  {observed&&<p className="market-round">Round {observed.epoch.replace(/\B(?=(\d{3})+(?!\d))/g,',')}</p>}
  {observed?.status==='paused'&&<p>Goal under review — buying paused. Your amount is kept.</p>}
  {observed?.status==='resolved'&&<p>Settled: {winner??'The winning outcome'} won</p>}
  <PoolSummary economics={economics} outcomeLabels={display?.outcomes.map(o=>o.label)}/>
  <div className="market-row-outcomes">{display?.outcomes.map(o=><a key={o.index} href={`/markets/${row.market_id}?o=${o.index}`} aria-label={`Buy ${o.label}`} aria-disabled={observed?.status==='paused'} data-outcome-role={outcomeRole(o.index,display.outcomes)}>Buy {o.label}</a>)}</div>
 </article>;
}
