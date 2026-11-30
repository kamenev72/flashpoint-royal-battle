import {copy} from '../copy';
import {useRef,useState} from 'react';
import {address,type Address} from '@solana/kit';
import {parseUsdcInput} from '@flashpoint/client';
import {MoneyValue} from '../components/money-value';
import type {ClaimDraft} from './claim-runtime';
import {referralClaimEnabled} from '../flows/claim-flow';
import {formatUsd} from '../display/format';
/** `bonus.valve`: a rule-1 winner without records may claim through the valve, as its own warned action. */
export type ClaimPanelProps=Readonly<{status:'loading'|'unavailable'|'ready'|'settled';reason?:string;bonus?:Readonly<{valve:boolean}>;market?:Address;position?:Readonly<{amount:bigint;winnings:bigint;refund:bigint}>;referralBalance?:bigint|null;pendingUnswept?:bigint|null;onPrepare:(draft:ClaimDraft)=>Promise<void>}>;
export function ClaimPanel({status,reason,bonus,market,position,referralBalance=null,pendingUnswept=null,onPrepare}:ClaimPanelProps){
 const [recipient,setRecipient]=useState(''),[amount,setAmount]=useState('10'),[busy,setBusy]=useState(false),[error,setError]=useState<string|null>(null),pending=useRef(false);
 let referral:ClaimDraft|null=null;try{const atomic=parseUsdcInput(amount,'en');referral={kind:'claim_referral',recipient:address(recipient),amount:atomic};}catch{/* Incomplete manual draft cannot request a review. */}
 const referralEnabled=referralClaimEnabled({status,referralBalance},referral);
 async function prepare(draft:ClaimDraft){if(pending.current||draft.kind==='claim_referral'&&!referralClaimEnabled({status,referralBalance},draft))return;pending.current=true;setBusy(true);setError(null);try{await onPrepare(draft);}catch(e){setError(e instanceof Error?e.message:copy.claimDataUnavailable);}finally{pending.current=false;setBusy(false);}}
 return <section className="claim-section" aria-label={copy.claimFunds}><h2>{copy.claimFunds}</h2>{status==='loading'&&<p role="status">{copy.loadingNative}</p>}{status==='unavailable'&&<p role="alert">{reason??copy.claimUnavailable}</p>}{status==='settled'&&<p>{copy.positionClaimed}</p>}
 <div className="claim-card">{position&&status==='ready'&&market&&<h3>{position.refund>0n?'Refund '+formatUsd(position.refund):position.winnings>0n?'You won '+formatUsd(position.winnings):'Payout '+formatUsd(position.amount)}</h3>}{status==='ready'&&market&&<button type="button" disabled={busy} onClick={()=>void prepare({kind:'settle_position',market})}>{copy.claimPosition}</button>}{status==='unavailable'&&bonus?.valve===true&&market&&<><p role="note">{copy.claimValveWarning}</p><button type="button" disabled={busy} onClick={()=>void prepare({kind:'settle_position',market,allow:{valve:true}})}>{copy.claimWithValve}</button></>}</div>
 <div className="claim-card"><h3>{referralBalance===null?'Referral earnings':'Referral earnings '+formatUsd(referralBalance)}</h3>{referralBalance===null&&<p>{copy.notReadyYet}</p>}<p>{copy.referralUnswept} {pendingUnswept===null?<span>{copy.notReadyYet}</span>:formatUsd(pendingUnswept)}{copy.referralUnwithdrawable}</p><label>{copy.recipientAccount}<input value={recipient} onChange={event=>setRecipient(event.target.value)} autoComplete="off"/></label><label>{copy.referralAmount}<input value={amount} onChange={event=>setAmount(event.target.value)} inputMode="decimal"/></label>{amount.includes(',')&&<p role="alert">{copy.dotDecimalCorrection}</p>}<button type="button" disabled={busy||!referralEnabled} onClick={()=>{if(referral)void prepare(referral);}}>{copy.reviewReferral}</button><p>{copy.referralMinimum}</p></div>
 {error&&<p role="alert">{copy.claimPrepareError}</p>}<details><summary>{copy.transactionDetails}</summary><p>{copy.referralAvailable} <MoneyValue amount={referralBalance} unit="USDC"/></p><p>{copy.referralUnswept} <MoneyValue amount={pendingUnswept} unit="USDC"/>{copy.referralUnwithdrawable}</p>{error&&<p>{error}</p>}</details></section>;
}
