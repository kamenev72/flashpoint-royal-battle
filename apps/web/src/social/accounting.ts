import {copy} from '../copy';
import type {FinancialRow,FinancialRoi} from '@flashpoint/client';
const unavailable=copy.unavailable;
/** The production host supplies this only after profile/account admission. */
export type DemoDisplayMode='local-rehearsal'|'devnet';
export function receiptCurrency(mode?:DemoDisplayMode):string {
 return mode==='local-rehearsal'?'tUSDC · local rehearsal':mode==='devnet'?'tUSDC · devnet':'USDC';
}
/** SDK-admitted atomic USDC remains a signed integer throughout. */
export function formatMoney(value:string|null,mode?:DemoDisplayMode):string {
 if(value===null)return unavailable;const signed=BigInt(value),absolute=signed<0n?-signed:signed;
 return `${signed<0n?'-':''}${absolute/1000000n}.${(absolute%1000000n).toString().padStart(6,'0')} ${receiptCurrency(mode)}`;
}
function gcd(a:bigint,b:bigint):bigint {while(b!==0n){const rest=a%b;a=b;b=rest;}return a;}
/** Exact percentage and the source ratio; no rounded ranking or tier decisions. */
export function formatRoi(value:FinancialRoi|null):string {
 if(value===null)return unavailable;const numerator=BigInt(value.numerator),denominator=BigInt(value.denominator);
 if(denominator<=0n)return unavailable;
 const percent=numerator*100n,divisor=gcd(percent<0n?-percent:percent,denominator),reduced=percent/divisor,base=denominator/divisor;
 return `${base===1n?reduced:reduced+'/'+base}% (${value.numerator}/${value.denominator})`;
}
export function accounting(row:FinancialRow,complete:boolean,mode?:DemoDisplayMode) {
 const admitted=complete&&row.availability==='available',money=(value:string|null)=>admitted?formatMoney(value,mode):unavailable;
 return {profit:money(row.profit),gross:money(row.gross),roi:admitted&&row.status!=='void'?formatRoi(row.roi):unavailable,
  entitlement:money(row.entitlement),paid:money(row.paid),claimable:money(row.claimable),voidVolume:money(row.void_refunded_volume),referralClaimable:money(row.referral?.claimable??null)};
}
