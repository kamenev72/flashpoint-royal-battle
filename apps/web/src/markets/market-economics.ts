import type {Market} from '@flashpoint/client';
export type MarketEconomics=Readonly<{reserveR:bigint;totalGross:bigint;buyCount:bigint;outcomes:readonly Readonly<{r:bigint;s:bigint;p:bigint}>[]}>;
/** Snapshot only the active decoded outcomes; never retain mutable SDK arrays. */
export function marketEconomics(market:Market):MarketEconomics {
 return Object.freeze({reserveR:market.reserveR,totalGross:market.totalGross,buyCount:market.buyCount,outcomes:Object.freeze(market.outcomes.slice(0,market.k).map(({r,s,p})=>Object.freeze({r,s,p})))});
}
