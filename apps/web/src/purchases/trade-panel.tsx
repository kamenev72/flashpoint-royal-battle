import {useEffect,useId,useRef,useState} from 'react';
import {parseUsdcInput,type ImmutableTerms,type JournalRecord} from '@flashpoint/client';
import type {PurchaseDraft,ReviewSnapshot} from './trade-types';
import {TradeSettings,useTradeSettings,useQuickAmounts,formatSlippagePercent} from './trade-settings';
import {lateBonusExplanation,payoutExplanation} from './payout-estimate';
import {fixed} from './your-position';
import {claimCelebration} from './celebrated-purchases';
import {admitReview,useDisplayedSnapshot,usePendingGuard,validSol} from '../flows/review-admission';
import {formatUsd,formatUsdEstimate} from '../display/format';
import {formatTokensFloorQ64,formatTokensQ64} from '../display/tokens';
import {formatMultiple,signedUsd} from '../display/roi-display';
import {MoneyValue} from '../components/money-value';
import {CogIcon} from '../components/icons';
import {Button} from '../components/ui/button';
import {Chip} from '../components/ui/chip';
import {DialogTrigger} from '../components/ui/dialog';
import {ToggleGroup,ToggleGroupItem} from '../components/ui/toggle-group';
import {copy} from '../copy';
import {outcomeRole} from '../markets/market-model';
import {behind,useTimeSelector} from '../markets/time-control';
import {futureModelReviewKey,MODEL_TICKET_COPY,type TicketTimeGate} from './model-ticket';

export type TradePanelProps=Readonly<{
 terms:ImmutableTerms|null;referrer?:string|null;disabledReason:string|null;
 review:ReviewSnapshot|null;currentFingerprint:string|null;
 onQuote:(draft:PurchaseDraft)=>Promise<void>;onChange:()=>void;
 onSign:(snapshot:ReviewSnapshot)=>Promise<void>;pending:boolean;
 displayQuestion?:string;outcomeLabels?:readonly Readonly<{index:number;label:string}>[];requestedOutcome?:number|null;
 walletConnected?:boolean;round?:string|number;quoteRevision?:string|number;marketState?:'open'|'paused'|'closed';
 /** Parent selects the native same-scope record; absence establishes no scope. */
 retainedOperation?:Pick<JournalRecord,'id'|'state'>|null;onTrack?:(id:string)=>Promise<unknown>;
 /** Verified stored curve price per outcome index (Q64 USDC per share = USDC per 1K tokens) from an existing chain/analytics owner. Absent → honest dash. */
 outcomePrices?:ReadonlyMap<number,bigint>|null;
 /** MODEL only: exact pool-to-curve multiple and committed-time admission. */
 outcomeMultiples?:ReadonlyMap<number,bigint|null>|null;timeGate?:TicketTimeGate|null;
 /** Ignored: the ticket estimate is a frozen quote snapshot and never says `updates live` (kept for call-site compatibility). */
 payoutLive?:boolean;
 /** Owner-confirmed purchase (journal `finalized`) for this payer and market. Celebrated once per new id while mounted; never for UNKNOWN. */
 confirmedPurchase?:Readonly<{id:string;outcomeLabel:string;shares?:bigint|null;minuteLabel?:string|null}>|null;
}>;
/** Exact micro-USDC as the shortest plain decimal (`15`, `15.5`, `0.000001`); no rounding, no grouping, round-trips through parseUsdcInput. */
export function canonicalUsdc(micro:bigint):string {
 if(micro<0n)throw new RangeError('Negative amount');
 const fraction=(micro%1_000_000n).toString().padStart(6,'0').replace(/0+$/,'');
 return (micro/1_000_000n).toString()+(fraction?'.'+fraction:'');
}
/** DS3.3 buy-only disclosure, one line under the CTA. */
export const TICKET_NOTE='No selling before resolution · payout comes from the resolved pool';
/** MODEL replay: one short muted line (operator 14.10 point 4); production keeps TICKET_NOTE. */
export const MODEL_TICKET_NOTE='No selling · paid from the final pool';
const DASH='—';
/** Exact micro-USDC per share (= per 1K tokens) as a fixed-precision decimal (truncated), never via Number. */
function pricePerShare(micro:bigint,digits=3):string {
 if(micro<0n)return DASH;
 const scale=10n**BigInt(digits),scaled=micro*scale/1_000_000n,whole=scaled/scale,fraction=(scaled%scale).toString().padStart(digits,'0');
 return whole.toString().replace(/\B(?=(\d{3})+(?!\d))/g,',')+'.'+fraction;
}
const staleAfterResume=(error:unknown)=>error instanceof Error&&(error.message==='Stale, paused, or invalid input'||/^(Stale|Market paused|paused)$/i.test(error.message));
function friendlyReason(reason:string|null):string|null {
 if(!reason)return null;
 if(/paused/i.test(reason))return copy.marketPaused;
 if(/closed|resolved|void/i.test(reason))return copy.tradeClosed;
 if(/referrer/i.test(reason))return 'Invalid referrer. Open a valid referral link or continue without it.';
 if(/wallet|sign-only|signing/i.test(reason))return 'Connect a wallet that supports separate signing';
 return 'Purchase unavailable. Refresh the market and try again.';
}
/** Payout multiple from the quote's exact bps by the one display rule (`formatMultiple`, FP-060 step 5): `×1.64`. */
const multipleText=(bps:bigint)=>formatMultiple(bps,10_000n);
/** Operator 2026-10-14 round 2: the MODEL side multiple reads `×1.24` after a compact `NOW` label; same rule as every multiple. */
const multipleNowText=multipleText;
export const MULTIPLE_NOW_TITLE='Payout multiple if the market were decided right now, before fee and price impact; the final payout depends on the pool at settlement';
/** Indicative estimate rounded half-up to cents, unit shown separately; never reused for debits. */
function estimateCents(micro:bigint):string {
 const absolute=micro<0n?-micro:micro,cents=(absolute+5_000n)/10_000n;
 return `${(cents/100n).toString().replace(/\B(?=(\d{3})+(?!\d))/g,',')}.${(cents%100n).toString().padStart(2,'0')}`;
}
/** DS3.3 payout estimate: this buy's ≈ payout now (delta vs prior), from the SDK quote's buy event (fee included: gain and
 *  multiple are vs gross). First buy: +$gain · ×multiple; repeat buy: from this buy · position total. Positive tone only above 1×.
 *  FP-064 rule 1: the same pool share before the late-buyer rule, neutral and without gain or multiple (neither is promised). */
function payoutView(snapshot:ReviewSnapshot,compact=false):Readonly<{value:string;sub:string;tone:'positive'|'negative'|'neutral'}>|null {
 if(snapshot.payoutIfWinsNow===undefined)return null;
 const delta=snapshot.payoutDelta??snapshot.payoutIfWinsNow,value=`≈ ${delta<0n?'−':''}${estimateCents(delta)}`;
 if(snapshot.lateBonus)return {value,sub:snapshot.multiplierBps!==null&&snapshot.multiplierBps!==undefined?'Before late-buyer rule':`${compact?'':'from this buy · '}Your total ≈ ${estimateCents(snapshot.payoutIfWinsNow)} · before late-buyer rule`,tone:'neutral'};
 if(snapshot.multiplierBps!==null&&snapshot.multiplierBps!==undefined){
  const gain=delta-snapshot.gross;
  return {value,sub:`${signedUsd(gain)} · ${multipleText(snapshot.multiplierBps)}`,tone:snapshot.multiplierBps>10_000n?'positive':snapshot.multiplierBps<10_000n?'negative':'neutral'};
 }
 return {value,sub:`${compact?'':'from this buy · '}Your total ≈ ${estimateCents(snapshot.payoutIfWinsNow)}`,tone:'neutral'};
}

/** Lossless short SOL text; higher precision stays in the existing exact Details. */
function compactSol(value:bigint):string {
 const tail=(value%1_000_000_000n).toString().padStart(9,'0').replace(/0+$/,'');
 if(tail.length>6)return 'See exact amount in Transaction details';
 return (value/1_000_000_000n).toString().replace(/\B(?=(\d{3})+(?!\d))/g,',')+(tail?'.'+tail:'')+' SOL';
}

/** A MODEL Play tick's chain read normally lands within a frame; only a lag past this budget shows as disabled controls. */
const SYNC_LAG_MS=600;
/** True once `on` has stayed true for `ms` without a break; false at once when `on` drops. */
function useLateFlag(on:boolean,ms:number):boolean {
 const [late,setLate]=useState(false);
 useEffect(()=>{setLate(false);if(!on)return;const timer=setTimeout(()=>setLate(true),ms);return()=>clearTimeout(timer);},[on,ms]);
 return on&&late;
}
/** Presentation only: runtime, projection admission and native journal remain parent owners. */
export function TradePanel({terms,referrer=null,disabledReason,review,currentFingerprint,onQuote,onChange,onSign,pending,quoteRevision,marketState,walletConnected,retainedOperation,onTrack,outcomeLabels,requestedOutcome,outcomePrices,outcomeMultiples,timeGate,confirmedPurchase=null}:TradePanelProps){
 const timeBehind=useTimeSelector(timeGate?.source,behind,false);
 const reasonId=useId(),priceId=useId(),amountId=useId(),amountLabelId=useId(),amountUnitId=useId(),panelRef=useRef<HTMLElement|null>(null),[stickyFits,setStickyFits]=useState(false);
 const [amount,setAmount]=useState(''),[outcome,setOutcome]=useState(()=>requestedOutcome!==null&&requestedOutcome!==undefined&&terms?.outcomes.some(o=>o.index===requestedOutcome)?requestedOutcome:terms?.outcomes[0]?.index??0);
 const [version,setVersion]=useState(0),[retry,setRetry]=useState(0),[quoting,setQuoting]=useState(false),[updating,setUpdating]=useState(false),[error,setError]=useState<string|null>(null),[cooldown,setCooldown]=useState<Readonly<{fingerprint:string;until:number}>|null>(null),[invalidated,setInvalidated]=useState(false);
 const settings=useTradeSettings(),quick=useQuickAmounts(),guard=usePendingGuard(),locked=pending||guard.busy;
 const captured=useDisplayedSnapshot(review),dirty=useRef(false),quoteToken=useRef(0),ownQuote=useRef(false),editedSinceQuote=useRef(false),editorQuote=useRef(false),lastFingerprint=useRef<string|null>(null),previousState=useRef(marketState),resumed=useRef(false),lastDraft=useRef(''),pressedAt=useRef<number|null>(null),pressTimer=useRef<ReturnType<typeof setTimeout>|null>(null),[,setNudge]=useState(0),[missed,setMissed]=useState(false);
 const callbacks=useRef({onQuote,onChange,onSign});callbacks.current={onQuote,onChange,onSign};
 const retained=retainedOperation&&retainedOperation.state!=='finalized'&&retainedOperation.state!=='failed'?retainedOperation:null;
 const last=lastFingerprint.current;
 const externalChange=!!review&&last!==null&&last!==review.fingerprint&&!(ownQuote.current&&editorQuote.current);
 const cooling=!!review&&cooldown?.fingerprint===review.fingerprint&&cooldown.until>Date.now();
 // Keep the external review's original deadline through a transient missing review; a draft edit or MODEL Play owns cancellation.
 useEffect(()=>{if(!cooldown)return;const timer=setTimeout(()=>setCooldown(current=>current===cooldown?null:current),Math.max(0,cooldown.until-Date.now()));return()=>clearTimeout(timer);},[cooldown]);
 useEffect(()=>{
  if(previousState.current==='paused'&&marketState==='open')resumed.current=true;
  previousState.current=marketState;
 },[marketState]);
 useEffect(()=>{
  if(!review)return;
  const changed=lastFingerprint.current!==null&&lastFingerprint.current!==review.fingerprint;
  const edited=ownQuote.current&&editorQuote.current;
  lastFingerprint.current=review.fingerprint;
  if(ownQuote.current){ownQuote.current=false;setInvalidated(false);}
  // MODEL Play (operator 2026-10-25): prices move every sub-minute tick; the quote refreshes with them instead of cooling.
  // Re-render after the fingerprint ref catches up, including an unpressed Play tick. A pending Buy can then use
  // the fresh admitted review; a paused external review still keeps its cooldown below.
  if(changed)setNudge(v=>v+1);
  if(changed&&!edited&&!timeGate?.playing)setCooldown({fingerprint:review.fingerprint,until:Date.now()+500});
  else if(edited||changed&&timeGate?.playing)setCooldown(null);
 },[review]);
 function change(action:()=>void){
  if(locked||retained)return;
  pressedAt.current=null;setMissed(false);quoteToken.current++;ownQuote.current=false;editedSinceQuote.current=true;dirty.current=true;setInvalidated(true);setError(null);setUpdating(false);setQuoting(false);setCooldown(null);action();setVersion(v=>v+1);callbacks.current.onChange();
 }
 const requestedKey=`${terms?.marketId??''}:${requestedOutcome??''}`;
 const previousRequested=useRef(requestedKey);
 useEffect(()=>{
  if(previousRequested.current===requestedKey)return;
  previousRequested.current=requestedKey;
  if(requestedOutcome!==null&&requestedOutcome!==undefined&&terms?.outcomes.some(o=>o.index===requestedOutcome)&&requestedOutcome!==outcome)change(()=>setOutcome(requestedOutcome));
 },[requestedKey]);
 // Review is deliberately absent: publishing a quote cannot start another quote.
 useEffect(()=>{
  const token=++quoteToken.current;
  if(!dirty.current||locked||retained||disabledReason||marketState==='paused'||marketState==='closed'||walletConnected===false||!terms||timeBehind||timeGate&&(timeGate.reason!==null||timeGate.syncing))return;
  // A MODEL requote for an unchanged draft (only the replay frame moved) runs at once; typing keeps its debounce.
  const draftKey=JSON.stringify([amount,outcome,settings.bps,referrer,terms.marketId]),timeOnly=!!timeGate&&lastDraft.current===draftKey;lastDraft.current=draftKey;
  const timer=setTimeout(async()=>{
   let draft:PurchaseDraft;
   try{
    if(amount.includes(','))throw Error(copy.dotDecimalCorrection);
    const gross=parseUsdcInput(amount,'en');
    if(gross<=0n||!terms.outcomes.some(o=>o.index===outcome))throw Error(copy.checkDraft);
    draft=Object.freeze({gross,outcome,toleranceBps:settings.bps,referrer});
   }catch(e){if(token===quoteToken.current)setError(amount.includes(',')?copy.dotDecimalCorrection:copy.checkDraft);return;}
   setQuoting(true);setError(null);ownQuote.current=true;editorQuote.current=editedSinceQuote.current;editedSinceQuote.current=false;
   try{await callbacks.current.onQuote(draft);if(token===quoteToken.current){setUpdating(false);resumed.current=false;}}
   catch(e){
    if(token!==quoteToken.current)return;
    ownQuote.current=false;
    if(resumed.current&&staleAfterResume(e)){setUpdating(true);setRetry(v=>v+1);}
    else {setUpdating(false);setError(copy.tradePriceUnavailable);}
   }finally{if(token===quoteToken.current)setQuoting(false);}
  // MODEL quotes are local and the replay keeps moving while the ticket is open (operator 2026-10-25).
  },timeGate?(timeOnly?0:150):400);
  return()=>{clearTimeout(timer);quoteToken.current++;};
 },[amount,outcome,settings.bps,referrer,version,retry,quoteRevision,locked,disabledReason,marketState,walletConnected,terms,retained?.id,timeBehind,timeGate?.reason,timeGate?.syncing,timeGate?.stateKey]);
 const gated=!!timeGate&&(timeGate.reason!==null||timeGate.syncing)||timeBehind;
 const shown=review&&!invalidated&&!timeBehind&&(!timeGate||review.terms===terms?.termsHash&&!futureModelReviewKey(review.modelStateKey,timeGate.stateKey))?review:null;
 const modelStale=!!timeGate&&shown!==null&&shown.modelStateKey!==timeGate.stateKey;
 const admitted=shown!==null&&!modelStale&&admitReview(shown,captured,currentFingerprint);
 let reason=walletConnected===false?copy.tradeConnectWallet:friendlyReason(disabledReason);
 if(marketState==='paused')reason=copy.marketPaused;
 if(marketState==='closed')reason=copy.tradeClosed;
 if(shown&&!validSol(shown.solFee)||shown&&!validSol(shown.rent)||shown&&!validSol(shown.solTotal)||shown&&!validSol(shown.solCap)||shown&&!validSol(shown.payerLamports))reason=copy.tradeFeeUnavailable;
 else if(shown&&shown.payerLamports!==null&&shown.solCap!==null&&shown.payerLamports<shown.solCap)reason='Not enough SOL for fees';
 if(timeGate?.reason)reason=timeGate.reason;
 if(timeBehind)reason=MODEL_TICKET_COPY.behind;
 const blocked=locked||!!retained||!!reason||!admitted||cooling||externalChange||quoting||updating||gated;
 const displayLabel=(index:number,fallback:string)=>timeBehind?`Outcome ${index+1}`:outcomeLabels?.find(o=>o.index===index)?.label??fallback;
 const selected=timeBehind?copy.outcome:outcomeLabels?.find(o=>o.index===outcome)?.label??terms?.outcomes.find(o=>o.index===outcome)?.label??copy.outcome;
 // MODEL Play: between a sub-minute tick and its fresh quote (a few ms) the CTA keeps its label and look; it is only
 // aria-disabled and sign() still refuses, so a stale tick's quote never signs (operator 2026-10-25).
 const steady=!!timeGate?.playing&&!!shown&&!locked&&!retained&&!reason&&!updating&&!error&&!cooling&&(modelStale||quoting||externalChange||!!timeGate.syncing);
 const label=locked?'Waiting for wallet…':reason?`Buy ${selected}`:steady?`Buy ${displayLabel(outcome,shown!.outcomeLabel)}`:(cooling||externalChange?copy.tradePriceChanged:updating?copy.tradeUpdating:quoting?copy.tradeGettingPrice:modelStale?copy.tradeUpdating:shown?`Buy ${displayLabel(outcome,shown.outcomeLabel)}`:amount?copy.tradeGettingPrice:copy.tradeEnterAmount);
 // A Buy pressed in the few ms between a MODEL tick and its fresh quote signs that fresh, admitted quote (the wallet
 // still asks to confirm it); a press older than 500 ms, an edit or any refusal drops it.
 useEffect(()=>{
  if(pressedAt.current===null)return;
  if(Date.now()-pressedAt.current>500||!steady&&blocked){pressedAt.current=null;setMissed(true);return;}
  if(!blocked&&admitted){pressedAt.current=null;void sign();}
 });
 // FP-060 step 6: a pending press is never dropped silently. If no fresh admitted quote arrives within 500 ms (a slow
 // device, a busy tab), the press is dropped and the ticket says so; the user presses Buy again on the current price.
 useEffect(()=>()=>{if(pressTimer.current!==null)clearTimeout(pressTimer.current);},[]);
 function press(){
  pressedAt.current=Date.now();setMissed(false);
  if(pressTimer.current!==null)clearTimeout(pressTimer.current);
  pressTimer.current=setTimeout(()=>{pressTimer.current=null;if(pressedAt.current!==null){pressedAt.current=null;setMissed(true);}},520);
 }
 async function sign(){
  if(blocked||!shown||!captured||!admitReview(shown,captured,currentFingerprint)||!guard.acquire())return;
  quoteToken.current++;setError(null);
  try{await callbacks.current.onSign(captured);}catch(e){setError(e instanceof Error&&(e.message===copy.reviewChanged||e.message==='Review invalidated'||e.message==='Review admission changed'||e.message==='Mandatory debits changed; new review required')?copy.reviewChanged:copy.signatureIncomplete);}finally{guard.release();}
 }
 function add(dollars:bigint){change(()=>{
  try{setAmount(canonicalUsdc((amount?parseUsdcInput(amount,'en'):0n)+dollars*1_000_000n));}catch{setError(amount.includes(',')?copy.dotDecimalCorrection:copy.checkDraft);}
 });}
 useEffect(()=>{
  const panel=panelRef.current;if(!panel)return;
  const measure=()=>{const viewport=window.visualViewport?.height??window.innerHeight;const editing=panel.contains(document.activeElement)&&document.activeElement?.matches('input,textarea,select');setStickyFits(window.innerWidth>=1024&&!editing&&panel.getBoundingClientRect().height+48<viewport);};
  measure();const resize=typeof ResizeObserver==='undefined'?null:new ResizeObserver(measure);resize?.observe(panel);window.addEventListener('resize',measure);window.visualViewport?.addEventListener('resize',measure);panel.addEventListener('focusin',measure);panel.addEventListener('focusout',measure);
  return()=>{resize?.disconnect();window.removeEventListener('resize',measure);window.visualViewport?.removeEventListener('resize',measure);panel.removeEventListener('focusin',measure);panel.removeEventListener('focusout',measure);};
 },[]);
 // Purchase confirm: only a new owner-confirmed id seen while mounted; 2 s, then the ordinary CTA returns.
 const [done,setDone]=useState<Readonly<{id:string;text:string}>|null>(null);
 useEffect(()=>{
  // Session-wide: an id is celebrated once; remounts and market switches never replay it.
  if(!confirmedPurchase||timeGate&&!confirmedPurchase.minuteLabel||!claimCelebration('ticket',confirmedPurchase.id))return;
  const has=confirmedPurchase.shares!==null&&confirmedPurchase.shares!==undefined&&confirmedPurchase.shares>0n;
  // Operator 2026-10-14 round 4 (MODEL), FP-060 step 5 (every route): tokens (1 share = 1,000 tokens), never shares.
  const shares=has?`${formatTokensQ64(confirmedPurchase.shares!)} `:'';
  setDone({id:confirmedPurchase.id,text:`✓ Bought ${shares}${confirmedPurchase.outcomeLabel}${has?' tokens':''}${confirmedPurchase.minuteLabel?` at ${confirmedPurchase.minuteLabel} (MODEL)`:''}`});
 },[confirmedPurchase?.id,confirmedPurchase?.minuteLabel]);
 useEffect(()=>{if(!done)return;const timer=setTimeout(()=>setDone(null),2000);return()=>clearTimeout(timer);},[done]);
 const visibleDone=done&&!timeBehind&&(!timeGate||confirmedPurchase?.id===done.id&&!!confirmedPurchase.minuteLabel)?done:null;
 // MODEL Play (operator 2026-10-25, «эти кнопки моргают … при каждом обновлении цифр»): the chain read of each sub-minute
 // tick lands a few ms after the time source moves (`syncing`). That lag still blocks quote and sign (`gated`, `blocked`),
 // but the controls only turn disabled when it outlasts SYNC_LAG_MS, so the outcome buttons do not blink on every tick.
 const lateSync=useLateFlag(!!timeGate?.playing&&!!timeGate.syncing,SYNC_LAG_MS);
 const frozenGate=!!timeGate&&(timeGate.reason!==null||timeGate.syncing&&(!timeGate.playing||lateSync))||timeBehind;
 const frozen=locked||!!retained||frozenGate,outcomes=terms?.outcomes??[];
 const priceText=(index:number)=>{const price=timeBehind?undefined:outcomePrices?.get(index);return price===undefined||price<0n?DASH:fixed(price,1n<<64n,3);};
 const multiple=(index:number)=>timeBehind?null:outcomeMultiples?.get(index);
 const multipleTitle=(index:number)=>timeBehind?MODEL_TICKET_COPY.behind:multiple(index)===null||multiple(index)===undefined?`no tokens on this side yet${timeGate?' (MODEL)':''}`:`if decided now ${multipleNowText(multiple(index)!)} (${timeGate?'MODEL, ':''}before fee)`;
 const shownSlippage=shown?shown.toleranceBps:settings.bps;
 const winsLabel=(name:string)=>name.trim().toLowerCase()==='no goal'?'If no goal':`If ${name} wins`;
 // The ticket shows a frozen quote snapshot: it never claims to update live (live wording lives only in Your position).
 // FP-064: on a rule-1 market the quoted figure is an estimate before the late-buyer rule, not a payout
 // (no "share" wording on the real-route ticket: fp060-step5-money.test.tsx).
 const payoutNote=shown?.lateBonus?'Estimate now':'Payout now';
 const payout=shown?payoutView(shown,!!timeGate):null;
 const payoutTitle=shown?shown.lateBonus?lateBonusExplanation(displayLabel(outcome,shown.outcomeLabel)):payoutExplanation(displayLabel(outcome,shown.outcomeLabel),shown.coldOutcome??false):'';
 return <section ref={panelRef} className="purchase-slot trade-panel ds33-ticket" data-sticky={stickyFits?'fit':'flow'} data-model-time={timeGate?'':undefined} aria-label={copy.purchase}>
  <TradeSettings value={settings.bps} onChange={bps=>change(()=>settings.setBps(bps))} disabled={frozen} anchorRef={panelRef} minShares={timeGate?undefined:shown?formatTokensFloorQ64(shown.minShares):null} quick={quick}>
   <header className="trade-heading"><h2>Buy{' '}<span className="ui-visually-hidden">{selected}</span></h2>{marketState&&!timeBehind&&<p className="trade-market-status ui-visually-hidden" data-state={marketState} aria-label="Purchase market status">{marketState==='open'?'Open':marketState==='paused'?'Paused':'Closed'}</p>}<DialogTrigger asChild><Button variant="quiet" className="ticket-slippage" disabled={frozen}><span>Max slippage</span> <span>{formatSlippagePercent(shownSlippage)} %</span></Button></DialogTrigger><DialogTrigger asChild><Button variant="icon" className="ticket-settings-trigger" disabled={frozen} aria-label="Trade settings"><CogIcon aria-hidden="true"/></Button></DialogTrigger></header>
   {timeGate&&<p className="ticket-model-at" data-dragging={timeGate.dragging?'':undefined}>{timeBehind?MODEL_TICKET_COPY.behind:`At ${timeGate.minuteLabel} · MODEL`}</p>}
   <ToggleGroup type="single" className="ticket-outcomes" data-count={outcomes.length===2?2:3} aria-label={copy.outcomes} value={String(outcome)} disabled={frozen} onValueChange={value=>{if(value)change(()=>setOutcome(Number(value)));}}>{outcomes.map(o=><ToggleGroupItem key={o.index} value={String(o.index)} aria-label={displayLabel(o.index,o.label)} aria-describedby={`${priceId}-${o.index}${outcomeMultiples?` ${priceId}-multiple-${o.index}`:''}`} title={`${priceText(o.index)===DASH?'Curve price unavailable':`Curve price ${priceText(o.index)} ${timeGate?'TEST USDC':'USDC'} per 1K tokens`}${outcomeMultiples?` · ${multipleTitle(o.index)}`:''}`} disabled={frozen} data-outcome-role={outcomeRole(o.index,outcomes)}><span className="ticket-outcome-name">{displayLabel(o.index,o.label)}</span><span className="ticket-outcome-price" id={`${priceId}-${o.index}`}>{priceText(o.index)}{priceText(o.index)!==DASH?<><span className="ui-visually-hidden"> curve price</span><small> USDC / 1K tokens</small></>:<span className="ui-visually-hidden"> curve price unavailable</span>}</span>{outcomeMultiples&&<span className="ticket-outcome-multiple" id={`${priceId}-multiple-${o.index}`} title={MULTIPLE_NOW_TITLE}><span className="ui-visually-hidden">If decided </span>NOW {multiple(o.index)===null||multiple(o.index)===undefined?DASH:multipleNowText(multiple(o.index)!)}<span className="ui-visually-hidden">, before fee</span></span>}</ToggleGroupItem>)}</ToggleGroup>
   <div className="ticket-amount">
    <div className="ticket-amount-head"><label id={amountLabelId} htmlFor={amountId}>{copy.amount}</label></div>
    <span className="trade-amount-input"><input id={amountId} aria-labelledby={`${amountLabelId} ${amountUnitId}`} aria-invalid={error?true:undefined} aria-describedby={error?reasonId:undefined} inputMode="decimal" autoComplete="off" placeholder="0.00" value={amount} disabled={frozen} onChange={e=>change(()=>setAmount(e.target.value))}/><span id={amountUnitId} className="ticket-amount-unit">{timeGate?'TEST USDC':'USDC'}</span></span>
    <div className="trade-amount-chips">{quick.values.map((n,index)=><Chip key={index} disabled={frozen} onClick={()=>add(BigInt(n))}>+{n}</Chip>)}</div>
   </div>
   <dl className="ticket-quote">
    <div><dt>Tokens</dt><dd>{shown?formatTokensQ64(shown.quotedShares):DASH}</dd></div>
    {timeGate?<div><dt>Avg price</dt><dd title="USDC per 1,000 tokens, fee included">{shown&&shown.averagePrice!==null?<>${pricePerShare(shown.averagePrice)}<small className="ticket-unit"> / 1K tokens</small></>:DASH}</dd></div>:<div><dt>Avg price</dt><dd title="USDC per 1,000 tokens, fee included">{shown&&shown.averagePrice!==null?<>{pricePerShare(shown.averagePrice)}<small className="ticket-unit"> USDC / 1K tokens</small></>:DASH}</dd></div>}
   </dl>
   {shown&&<>
    <dl role="region" aria-label="Purchase summary" className="trade-summary" data-stale={(gated||modelStale)&&!steady?'':undefined}>
     <dt>You pay</dt><dd>{formatUsd(shown.gross)}</dd><dt>{copy.fee}</dt><dd>{formatUsd(shown.fee)}{shown.referrer!==null&&validSol(shown.cashback)?` · ${formatUsd(shown.cashback)} cashback`:''}</dd>
     {!timeGate&&validSol(shown.solFee)&&<><dt>{copy.networkFee}</dt><dd>{compactSol(shown.solFee)}</dd></>}
     {validSol(shown.rent)&&shown.rent>0n&&<><dt>{copy.rent}</dt><dd>{compactSol(shown.rent)}</dd></>}
     {payout&&<div className="ticket-payout" title={payoutTitle}>
      <dt className="ticket-payout-label">{winsLabel(displayLabel(outcome,shown.outcomeLabel))}<small aria-hidden="true">{payoutNote}</small><span className="ui-visually-hidden">{payoutTitle}</span></dt>
      <dd className="ticket-payout-figure"><span className="ticket-payout-value" data-tone={payout.tone}>{payout.value}</span> <small>USDC</small><span className={`ticket-payout-sub change-${payout.tone}`}>{payout.sub}</span></dd>
     </div>}
    </dl>
   </>}
   {!shown&&<div className="ticket-payout ticket-payout--empty"><div className="ticket-payout-label">{winsLabel(selected)}<small>{payoutNote}</small></div><div className="ticket-payout-figure"><span className="ticket-payout-value">{!reason&&!error&&(quoting||updating||!!amount)?'…':DASH}</span></div></div>}
  </TradeSettings>
  <div className="ticket-action">
   {/* Reading order keeps the buy-only disclosure before the action; CSS order places it under the CTA (DS3.3). */}
   <p className="buy-only ticket-note">{timeGate?MODEL_TICKET_NOTE:TICKET_NOTE}</p>
  {retained?<div className="ticket-retained">{retained.state==='RPCaccepted'||retained.state==='processed'||retained.state==='confirmed'?<Button variant="primary" className="ticket-confirming" loading>Confirming…</Button>:<p>{retained.state==='reserved'?copy.walletUnresolved:copy.unknownOperation}</p>}<Button disabled={!onTrack||locked} onClick={()=>{if(onTrack)void onTrack(retained.id).catch(()=>setError(copy.statusCheckFailed));}}>{copy.checkStatus}</Button></div>:<Button variant="primary" className="trade-buy-action glass-cta" loading={locked} aria-label={visibleDone?.text} aria-describedby={reason||error||missed||shown&&!admitted&&!modelStale?reasonId:undefined} disabled={(blocked&&!steady)||!!visibleDone} {...(steady&&blocked&&!visibleDone?{'aria-disabled':true}:{})} data-done={visibleDone?'':undefined} onClick={()=>{if(steady&&blocked){press();return;}setMissed(false);void sign();}}>{visibleDone?'✓ Bought':label}</Button>}
   <div className="trade-feedback">{reason?<p id={reasonId} role="status" data-tone="warning">{reason}</p>:error?<p id={reasonId} role="alert" data-tone="error">{error}</p>:missed?<p id={reasonId} role="status" data-tone="warning">{MODEL_TICKET_COPY.missed}</p>:shown&&!admitted&&!modelStale?<p id={reasonId} role="status" data-tone="warning">Price changed. Review a fresh price before buying.</p>:visibleDone?<p role="status" data-tone="success">Purchase confirmed. {visibleDone.text.replace('✓ ','')}</p>:null}</div>
  </div>
  <details className="ticket-details"><summary>{copy.tradeDetails}</summary><p>{copy.referrer}: {shown?.referrer??referrer??copy.none}</p>{shown&&<><p>{shown.question}</p><p>{copy.outcome}: {shown.outcomeLabel}</p><dl>
   <dt>{copy.amount}</dt><dd><MoneyValue amount={shown.gross} unit="USDC"/></dd><dt>{copy.fee}</dt><dd><MoneyValue amount={shown.fee} unit="USDC"/></dd><dt>{copy.netPurchase}</dt><dd><MoneyValue amount={shown.net} unit="USDC"/></dd>
   {timeGate?<><dt>Quoted tokens</dt><dd>{formatTokensQ64(shown.quotedShares)} tokens</dd><dt>Minimum tokens</dt><dd>{formatTokensFloorQ64(shown.minShares)} tokens</dd></>:<><dt>{copy.quotedShares}</dt><dd><MoneyValue amount={shown.quotedShares} unit="tokens"/></dd><dt>{copy.minimumShares}</dt><dd><MoneyValue amount={shown.minShares} unit="tokens"/></dd></>}<dt>{copy.tolerance}</dt><dd>{shown.toleranceBps} bps</dd>
   <dt>{copy.averageSharePrice} (incl. fee)</dt><dd>{shown.averagePrice===null?<MoneyValue amount={null} unit="USDC"/>:`${formatUsd(shown.averagePrice)} USDC`}</dd>
   {([['networkFee','solFee'],['rent','rent'],['solTotal','solTotal'],['purchaseSolCap','solCap'],['payerBalance','payerLamports']] as const).map(([label,field])=><div key={field}><dt>{copy[label]}</dt><dd><MoneyValue amount={validSol(shown[field])?shown[field]:null} unit="SOL"/></dd></div>)}
   {(['wallet','network','mint','terms','asOf'] as const).map(field=><div key={field}><dt>{copy[field]}</dt><dd>{field==='asOf'?`As of ${shown[field]}`:shown[field]}</dd></div>)}
   </dl><p>{copy.priceImpact} {shown.impactBps===null?copy.unknown:`${shown.impactBps} bps`}</p></>}</details>
  <footer className="ticket-footer">By buying you agree to the <a href="#terms">Terms</a> · Test USDC</footer>
 </section>;
}
