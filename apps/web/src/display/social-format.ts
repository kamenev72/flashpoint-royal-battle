import type {FinancialRow} from '@flashpoint/client';
import {formatUsd,roiPercent} from './format';
import {accounting} from '../social/accounting';
/** Display only: admitted accounting and integer source values retain their owners. */
export function socialAmounts(row:FinancialRow,complete:boolean){
 const admitted=complete&&row.availability==='available',exact=accounting(row,complete);
 const money=(value:string|null)=>admitted&&value!==null?formatUsd(BigInt(value)):'Not ready yet';
 const profit=money(row.profit);
 return {profit:admitted&&row.profit!==null&&BigInt(row.profit)>0n?'+'+profit:profit,
  roi:admitted&&row.status!=='void'&&row.roi!==null?roiPercent(BigInt(row.roi.numerator),BigInt(row.roi.denominator)):'Not ready yet',
  gross:money(row.gross),paid:money(row.paid),claimable:money(row.claimable),refund:money(row.refund),
  markets:admitted&&row.resolved_count!==null?row.resolved_count:'Not ready yet',
  tone:admitted&&row.profit!==null?(BigInt(row.profit)<0n?'loss':'gain'):'',exact};
}
