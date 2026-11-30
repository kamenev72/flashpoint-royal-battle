import {useEffect,useRef,useState} from 'react';
import type {AnalyticsOutcomePosition,AnalyticsPositionRow} from '@flashpoint/client';
import type {MarketAnalyticsCollection} from '../api/market-queries';
import {roiPercent} from '../display/format';
import {formatMultiple,settledHeadline,signedUsd,usd} from '../display/roi-display';
import {formatTokensExactQ64,formatTokensQ64} from '../display/tokens';
import {admissionReason,outcomeRole,type ChainAdmission} from '../markets/market-model';
import type {MarketEconomics} from '../markets/market-economics';
import {positionPayoutIfWinsNow} from './payout-estimate';
import {claimCelebration} from './celebrated-purchases';
import {ModelPosition} from './model-position';
import type {YourPositionModel} from './model-ticket';
import {cents,fixed} from './position-text';
export {cents,fixed} from './position-text';
/** DS3.3 "Your position" card under the ticket: verified analytics position rows only. Owned by the FP-029 ticket worker. */
export type YourPositionProps=Readonly<{positions:MarketAnalyticsCollection|null;wallet:string|null;outcomes:readonly Readonly<{index:number;label:string}>[];
 /** Legacy wiring; the payout block needs `chain` (fresh, healthy admission) and ignores bare economics. */
 economics?:MarketEconomics|null;
 /** Verified chain admission; `If X wins · Payout now` is shown only while it is unexpired and its source healthy. */
 chain?:ChainAdmission|null;
 /** Parent asserts the pool data is live (not archive/stale/paused); only then Live tick effects run. */
 live?:boolean;
 /** Owner-confirmed purchase (journal finalized) for this wallet and market; celebrates once per id, never for UNKNOWN. */
 confirmedPurchase?:Readonly<{id:string;outcome:number;addedMicro?:bigint|null}>|null;
 /** Market-level terminal state (resolved/void/closed): overrides row status — no indicative value, change or payout. */
 terminal?:boolean;
 /** MODEL only: committed entries and a leaf time source; absent preserves production. */
 model?:YourPositionModel|null;
}>;
const Q64=1n<<64n,DASH='—',WINDOW_MS=4000,BURST_COOLDOWN_MS=20000;
/** Monotonic effect counter: its parity alternates two identical keyframes so a CSS animation restarts without re-layout. */
let fxCounter=0;
const markers={yes:'●',no:'■',a:'●',b:'■',c:'▲',d:'◆'} as const;
function integer(text:string|null):bigint|null {return text!==null&&/^-?\d+$/.test(text)?BigInt(text):null;}
/** Entry gross micro-USDC ÷ Q64 shares = USDC per share = USDC per 1K tokens (FP-060 step 5 unit). */
function averageEntry(item:AnalyticsOutcomePosition):string {
 const gross=integer(item.average_entry?.gross_micro??null),shares=integer(item.average_entry?.shares_q64??null);
 return gross===null||shares===null||gross<0n||shares<=0n?DASH:fixed(gross*Q64,shares*1_000_000n,3);
}
/** Signed change vs entry from the owner's exact ratio; `<0.1%` keeps its sign. */
function change(item:AnalyticsOutcomePosition):Readonly<{text:string;sign:'positive'|'negative'|'neutral'}>|null {
 const num=integer(item.reference_change_num),den=integer(item.reference_change_den_micro);
 if(num===null||den===null||den<=0n)return null;
 const sign=num>0n?'positive':num<0n?'negative':'neutral',absolute=num<0n?-num:num;
 const text=absolute!==0n&&absolute*1000n<den?`${num>0n?'+':'−'}<0.1%`:roiPercent(num,den);
 return {text,sign};
}
function valid(row:AnalyticsPositionRow,collection:MarketAnalyticsCollection,wallet:string):boolean {
 const binding=collection.page.binding;
 return row.kind==='position'&&row.wallet===wallet&&row.market_id===binding.market_id&&row.terms_hash===binding.terms_hash;
}
/** Live tick tier from the relative change over one window (basis points of the window start). */
export function tickTier(from:bigint,to:bigint,lastBurstAt:number|null,now:number):'t0'|'t1'|'t2'|'t3'|'down' {
 if(to<from)return 'down';
 if(from<=0n)return 't0';
 const bps=(to-from)*10_000n/from;
 if(bps<15n)return 't0';
 if(bps<75n)return 't1';
 if(bps<250n)return 't2';
 return lastBurstAt!==null&&now-lastBurstAt<BURST_COOLDOWN_MS?'t2':'t3';
}
type Fx=Readonly<{tier:'t1'|'t2'|'t3'|'down'|'buy';chip:string|null;seq:number}>;
const SPARKS=Array.from({length:10},(_,index)=>({x:`${Math.round(Math.cos(index*0.63)*44)}px`,y:`${Math.round(-18-Math.abs(Math.sin(index*0.9))*36)}px`,t:`${index*18}ms`}));

/** Owner-verified payout now per held outcome, windowed for Live tick: one visible update per 4 s window. */
function useWindowedPayout(key:string,value:bigint|null,live:boolean):Readonly<{shown:bigint|null;fx:Fx|null}> {
 const [state,setState]=useState<{shown:bigint|null;fx:Fx|null}>({shown:value,fx:null});
 const latest=useRef(value),windowStart=useRef<bigint|null>(null),timer=useRef<ReturnType<typeof setTimeout>|null>(null),lastBurst=useRef<number|null>(null),identity=useRef(key);
 latest.current=value;
 useEffect(()=>()=>{if(timer.current)clearTimeout(timer.current);},[]);
 useEffect(()=>{
  // Identity change (other wallet/market/outcome) or non-live data: replace at once, no effect.
  if(identity.current!==key||!live||value===null||state.shown===null){
   identity.current=key;if(timer.current){clearTimeout(timer.current);timer.current=null;}windowStart.current=null;
   if(state.shown!==value||state.fx)setState({shown:value,fx:null});return;
  }
  if(value===state.shown&&windowStart.current===null)return;
  if(value<state.shown&&windowStart.current===null){setState({shown:value,fx:{tier:'down',chip:`−${cents(state.shown-value)}`,seq:++fxCounter}});return;}
  if(windowStart.current!==null)return;
  windowStart.current=state.shown;
  timer.current=setTimeout(()=>{
   timer.current=null;const from=windowStart.current!,to=latest.current;windowStart.current=null;
   if(to===null){setState({shown:null,fx:null});return;}
   const now=Date.now(),tier=tickTier(from,to,lastBurst.current,now);if(tier==='t3')lastBurst.current=now;
   setState({shown:to,fx:tier==='t0'?null:{tier,chip:tier==='down'?`−${cents(from-to)}`:`+${cents(to-from)}`,seq:++fxCounter}});
  },WINDOW_MS);
 },[key,value,live]);
 return state;
}

function PayoutNow({outcome,payout,entry,entryLabel,live,celebrate,identity}:{outcome:string;payout:bigint;entry:bigint|null;entryLabel:string;live:boolean;celebrate:Readonly<{id:string;addedMicro?:bigint|null}>|null;identity:string}) {
 const windowed=useWindowedPayout(identity,payout,live),shown=windowed.shown??payout;
 const [buy,setBuy]=useState<Fx|null>(null);
 useEffect(()=>{
  // Session-wide set: remounts, market switches and payout null→value never replay a celebration.
  if(!celebrate||!claimCelebration('position',celebrate.id))return;
  setBuy({tier:'buy',chip:celebrate.addedMicro!==null&&celebrate.addedMicro!==undefined&&celebrate.addedMicro>0n?`+${cents(celebrate.addedMicro)} added`:null,seq:++fxCounter});
 },[celebrate?.id]);
 const fx=buy&&(!windowed.fx||buy.seq>windowed.fx.seq)?buy:windowed.fx;
 // Plan Decisions 2026-10-24: an open position reads `If X wins now +$ · ×N` (indicative, never ROI); the multiple uses the one rule.
 const gain=entry!==null&&entry>0n?shown-entry:null,multiple=entry!==null&&entry>0n?formatMultiple(shown,entry):null;
 return <div className="your-position-pay" data-fx={fx?.tier} data-fx-seq={fx?(fx.seq%2):undefined}>
  <div className="your-position-pay-head"><span>If {outcome} wins now</span><span className="your-position-live">{live&&<i aria-hidden="true"/>}Payout now</span></div>
  <p className="your-position-pay-figure" title={`What your ${outcome} tokens would receive if ${outcome} won and the market settled now. Buys on other outcomes raise it; buys on yours dilute it; the final payout is set at settlement.`}>
   <b className={fx&&fx.tier!=='down'?`up-${fx.tier}`:undefined}>≈ {cents(shown)}</b><i>USDC</i>
   {fx?.chip&&<span key={`chip-${fx.seq}`} className={`your-position-chip-fx ${fx.tier==='down'?'dn':'up'} c-${fx.tier}`} aria-hidden="true">{fx.chip}</span>}
   {fx?.tier==='t3'&&<span key={`sparks-${fx.seq}`} className="your-position-sparks" aria-hidden="true">{SPARKS.map((spark,index)=><i key={index} style={{['--x' as string]:spark.x,['--y' as string]:spark.y,['--t' as string]:spark.t}}/>)}</span>}
  </p>
  {gain!==null&&multiple!==null&&<p className="your-position-pay-sub"><span className={gain>0n?'change-positive':gain<0n?'change-negative':undefined}>{signedUsd(gain)} {entryLabel} · {multiple}</span></p>}
 </div>;
}

/** Renders nothing without a verified position row for this wallet and market. Value est. is indicative, never a sellable balance. */
export function YourPosition({positions,wallet,outcomes,chain,live=false,confirmedPurchase,terminal:marketTerminal=false,model}:YourPositionProps) {
 const [now,setNow]=useState(()=>Date.now());
 useEffect(()=>{
  if(!chain||!Number.isFinite(chain.expiresAt))return;
  const wait=chain.expiresAt-Date.now();if(wait<=0)return;
  const timer=setTimeout(()=>setNow(Date.now()),Math.min(wait+1,2_147_000_000));return()=>clearTimeout(timer);
 },[chain]);
 if(model)return <ModelPosition positions={positions} wallet={wallet} outcomes={outcomes} chain={chain??null} now={now} confirmedPurchase={confirmedPurchase??null} terminal={marketTerminal} model={model}/>;
 if(!positions||!wallet||positions.page.view!=='positions'||positions.page.availability!=='available')return null;
 const row=positions.rows.find((item):item is AnalyticsPositionRow=>item.kind==='position'&&item.wallet===wallet);
 if(!row||!valid(row,positions,wallet)||row.availability!=='available')return null;
 const rowSettled=row.status==='resolved'||row.status==='void',terminal=marketTerminal||rowSettled;
 const held=row.outcomes.flatMap(item=>{
  const shares=integer(item.shares_q64),index=Number(item.outcome_id),outcome=outcomes.find(o=>o.index===index);
  return shares!==null&&shares>0n&&outcome?[{item,shares,outcome}]:[];
 });
 if(held.length===0)return null;
 const single=held.length===1,partial=!positions.page.coverage?.complete;
 // Freshness gate (money review): payout now only from an unexpired, healthy chain admission.
 const admitted=!!chain&&chain.expiresAt>now&&chain.sourceHealthy&&!!chain.economics,liveNow=live&&admitted&&admissionReason(chain,now)===null;
 const chip=(outcome:Readonly<{index:number;label:string}>)=>{const role=outcomeRole(outcome.index,outcomes);return <span className="your-position-chip" data-outcome-role={role}><span className="your-position-marker" aria-hidden="true">{markers[role]}</span>{outcome.label}</span>;};
 return <section className="your-position" aria-label="Your position">
  <header className="your-position-head"><h2>Your position</h2>{single&&chip(held[0]!.outcome)}</header>
  {partial&&<p className="your-position-partial">Partial coverage · this position may be incomplete</p>}
  {rowSettled&&<SettledLine settlement={positionSettlement(row)}/>}
  {held.map(({item,shares,outcome})=>{
   const indicative=!terminal&&item.availability==='available'&&row.indicative_availability==='available';
   const value=indicative?integer(item.indicative_curve_value_micro):null,delta=indicative?change(item):null;
   const supply=chain?.economics?.outcomes[outcome.index]?.s??null;
   const payout=!terminal&&admitted&&supply!==null?positionPayoutIfWinsNow({reserveR:chain!.economics!.reserveR,shares,supply}):null;
   const celebrate=confirmedPurchase&&confirmedPurchase.outcome===outcome.index?confirmedPurchase:null;
   return <div className="your-position-outcome" key={item.outcome_id}>
    {!single&&chip(outcome)}
    <dl className="your-position-grid">
     <div><dt>Tokens</dt><dd title={`Exact ${formatTokensExactQ64(shares)} tokens`}>{formatTokensQ64(shares)}</dd></div>
     <div><dt>Avg entry</dt><dd title="USDC per 1,000 tokens, fee included">{averageEntry(item)}{averageEntry(item)!==DASH&&<small className="your-position-unit"> USDC / 1K tokens</small>}</dd></div>
     <div title="Indicative curve value: a reference estimate, not a sellable balance or payout."><dt>Value <small>est.</small><span className="ui-visually-hidden"> (indicative curve value, not a sellable balance or payout)</span></dt><dd>{value===null||value<0n?DASH:<>{fixed(value,1_000_000n,2)}<small className="your-position-unit"> USDC</small></>}{delta&&<em className={`your-position-change change-${delta.sign}`}>{delta.text}</em>}</dd></div>
    </dl>
    {payout!==null&&payout>0n&&<PayoutNow outcome={outcome.label} payout={payout} entry={single?integer(item.entry_gross_micro):integer(row.gross_micro)} entryLabel={single?'vs entry':'vs total entry'} live={liveNow} celebrate={celebrate} identity={`${row.wallet}:${row.market_id}:${item.outcome_id}`}/>}
   </div>;
  })}
 </section>;
}
/** Settled position from the keeper row only (FP-060 step 5): ROI only for RESOLVED, by the product rule shared with the
 *  market tabs (`roiPercent`, profit ÷ entry incl. fee); VOID is a refund excluded from ROI; inconsistent or missing native
 *  fields (unknown winner, unavailable row) are "Result unavailable", never estimated. */
function SettledLine({settlement}:{settlement:ModelSettlement|null}) {
 if(!settlement)return <p className="your-position-settled" data-result="unavailable">Result unavailable</p>;
 const {kind,amountMicro,grossMicro,profitMicro}=settlement;
 return <p className="your-position-settled" data-result={settledHeadline(kind,profitMicro)==='Settled'?'settled':kind} title={`Exact ${kind==='void'?'refund':'payout'} `+amountMicro.toString()+' micro-USDC'}>
  <b>{settledHeadline(kind,profitMicro)}</b>{' '}
  {kind==='void'?<>{usd(amountMicro)} · <span className="change-unavailable">excluded from ROI</span></>:<><span className={profitMicro!>0n?'change-positive':profitMicro!<0n?'change-negative':undefined}>{signedUsd(profitMicro!)}</span> · ROI {roiPercent(profitMicro!,grossMicro)}</>}
  <small>{kind==='void'?'Refund':'Payout'} {usd(amountMicro)} · entry {usd(grossMicro)}</small>
 </p>;
}
export type ModelSettlement=Readonly<{kind:'won'|'lost'|'void';amountMicro:bigint;grossMicro:bigint;profitMicro:bigint|null;multiple:string|null}>;
/** Terminal display (MODEL and real routes) refuses inconsistent entitlement, profit, refund or ratio: the keeper row's
 *  `entitlement = winnings + cashback`, `profit = entitlement − gross`, `result_multiple = entitlement / gross` (read_api.rs). */
export function positionSettlement(row:AnalyticsPositionRow):ModelSettlement|null {
 const gross=integer(row.gross_micro);if(gross===null||gross<=0n)return null;
 if(row.status==='void'){
  const refund=integer(row.refund_micro);
  if(refund===null||refund!==gross||row.profit_micro!=='0'||row.result_multiple!==null)return null;
  return Object.freeze({kind:'void',amountMicro:refund,grossMicro:gross,profitMicro:null,multiple:null});
 }
 if(row.status!=='resolved')return null;
 const winnings=integer(row.winnings_micro),cashback=integer(row.cashback_micro),entitlement=integer(row.entitlement_micro),profit=integer(row.profit_micro);
 if(winnings===null||cashback===null||entitlement===null||profit===null||winnings<0n||cashback<0n||entitlement<0n||entitlement!==winnings+cashback||profit!==entitlement-gross)return null;
 const numerator=integer(row.result_multiple?.numerator??null),denominator=integer(row.result_multiple?.denominator??null);
 if(numerator===null||denominator===null||numerator!==entitlement||denominator!==gross)return null;
 return Object.freeze({kind:winnings>0n?'won':'lost',amountMicro:entitlement,grossMicro:gross,profitMicro:profit,multiple:formatMultiple(numerator,denominator)});
}
/** MODEL name kept for its callers. */
export const modelSettlement=positionSettlement;
