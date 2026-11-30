import {marketBonus,RULE_LATE_BONUS,type Market} from '@flashpoint/client';
/** Contingent shared-pool estimate from an authenticated buy event, in integer units. */
export type PayoutEstimate=Readonly<{payoutIfWinsNow:bigint;payoutDelta:bigint;multiplierBps:bigint|null;averagePriceMicroPerShare:bigint;impactBps:bigint|null;coldOutcome:boolean}>;
export function estimatePayout({gross,prev,preP,event}:{gross:bigint;prev:bigint;preP:bigint;event:Readonly<{postR:bigint;net:bigint;postS:bigint;shares:bigint;postP:bigint}>}):PayoutEstimate {
 if(gross<=0n||event.shares<=0n||event.postS<=0n)throw new RangeError('Estimate divisor');
 const preR=event.postR-event.net,preS=event.postS-event.shares;
 const payoutIfWinsNow=event.postR*(prev+event.shares)/event.postS;
 const prior=preS>0n?preR*prev/preS:0n;
 return Object.freeze({payoutIfWinsNow,payoutDelta:payoutIfWinsNow-prior,multiplierBps:prev===0n?payoutIfWinsNow*10000n/gross:null,averagePriceMicroPerShare:gross*(1n<<64n)/event.shares,impactBps:preP===0n?null:(event.postP-preP)*10000n/preP,coldOutcome:preS===0n&&preR>0n});
}
export function payoutExplanation(outcome:string,coldOutcome:boolean):string {
 return `What this buy pays if ${outcome} wins and the market settled now. Buys on other outcomes raise it; buys on yours dilute it; the final payout is set at settlement.${coldOutcome?" You'd be first on this outcome.":''}`;
}
/** FP-064: a quote on a rule-1 market (late-buyer bonus) carries `lateBonus`; rule 0 adds no key, so its review stays as it was.
 *  The rule comes from the authenticated market bytes; an unknown or inconsistent rule throws (the SDK refuses it before simulation). */
export function lateBonusFlag(market:Market):Readonly<{lateBonus?:true}> {
 return marketBonus(market).rule===RULE_LATE_BONUS?{lateBonus:true}:{};
}
/** Rule-1 ticket explanation, matching programs/market/src/bonus.rs: the pot is 20% of the winning buys' profit (more, up to all
 *  of it, when the 1x floor needs it), only what the floor and the bonuses pay out is taxed, and a bonus needs the buy to precede
 *  the market's last pause by more than HOLD_SECS (195) open seconds. Promises neither the floor nor a bonus. */
export function lateBonusExplanation(outcome:string):string {
 return `What this buy gets from the pool if ${outcome} wins and the market settled now, before this market's late-buyer rule. At settlement up to 20% of each winning buy's profit (more, up to all of it, when needed) goes first to winning buys that would get back less than they paid, then as a bonus, at most its own profit, to profitable winning buys made more than 195 seconds of open market before the market's last pause. The final payout can be lower or higher; getting back what you paid and the bonus are not guaranteed.`;
}
/** Current pool payout of an existing position if its outcome won now: R·shares/S (integer micro-USDC, truncated). Not a minimum, not a quote. */
export function positionPayoutIfWinsNow({reserveR,shares,supply}:{reserveR:bigint;shares:bigint;supply:bigint}):bigint|null {
 if(reserveR<0n||shares<=0n||supply<=0n||shares>supply)return null;
 return reserveR*shares/supply;
}
/** MODEL pool payout per share divided by its curve price, in truncated bps; before fee and impact. */
export function winsNowMultipleBps({reserveR,supply,price}:Readonly<{reserveR:bigint;supply:bigint;price:bigint}>):bigint|null {
 if(reserveR<=0n||supply<=0n||price<=0n)return null;
 return reserveR*(1n<<128n)*10_000n/(supply*price*1_000_000n);
}
/** Pool payout per share of one outcome if it won now, as a Q64 USDC/share price: R·2^128/(S·10^6), truncated. */
export function payoutPerShareQ64({reserveR,supply}:Readonly<{reserveR:bigint;supply:bigint}>):bigint|null {
 if(reserveR<0n||supply<=0n)return null;
 return (reserveR<<128n)/(supply*1_000_000n);
}
