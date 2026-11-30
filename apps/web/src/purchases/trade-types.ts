/** Shared immutable purchase display and draft contracts. */
export type PurchaseDraft=Readonly<{outcome:number;gross:bigint;toleranceBps:number;referrer:string|null}>;
export type ReviewSnapshot=Readonly<{fingerprint:string;question:string;outcomeLabel:string;referrer:string|null;gross:bigint;fee:bigint;cashback?:bigint;net:bigint;quotedShares:bigint;minShares:bigint;averagePrice:bigint|null;impactBps:bigint|null;payoutIfWinsNow?:bigint;payoutDelta?:bigint;multiplierBps?:bigint|null;averagePriceMicroPerShare?:bigint;coldOutcome?:boolean;solFee:bigint|null;rent:bigint|null;solTotal:bigint|null;solCap:bigint|null;payerLamports:bigint|null;wallet:string;network:string;mint:string;terms:string;asOf:string;toleranceBps:number;
 /** FP-064: the quoted market runs rule 1 (late-buyer bonus), so the payout estimate is its pool share before that rule; absent for rule 0. */
 lateBonus?:true;
 /** MODEL only: exact engine state this quote was priced at; absent in production. */
 modelStateKey?:string}>;
