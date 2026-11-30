import type {MarketEconomics} from './market-economics';
import {formatUsd} from '../display/format';
import {outcomeRole} from './market-model';
import {copy} from '../copy';
/** Verified stake amounts retain atomic precision; they do not imply a probability. */
export function PoolSummary({economics,outcomeLabels}:{economics?:MarketEconomics|null;outcomeLabels?:readonly string[]}) {
 if(!economics)return null;
 if(economics.reserveR===0n)return <p>No buys yet</p>;
 const outcomes=economics.outcomes.map((_,index)=>({index,label:outcomeLabels?.[index]??`Outcome ${index+1}`}));
 return <section className="pool-summary" aria-label="Pool summary"><p>Pool {formatUsd(economics.reserveR)}</p><p>{economics.buyCount.toString()} buys</p><p>Stakes by outcome · USDC</p>{economics.outcomes.map((outcome,index)=><div className="pool-outcome" data-outcome-role={outcomeRole(index,outcomes)} key={index}><p>{outcomes[index]!.label}<span>{formatUsd(outcome.r)}</span></p></div>)}<p>{copy.poolStakesExplanation}</p></section>;
}
