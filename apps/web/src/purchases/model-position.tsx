import {useEffect,useRef,useState,type ReactNode} from 'react';
import type {AnalyticsPositionRow} from '@flashpoint/client';
import type {MarketAnalyticsCollection} from '../api/market-queries';
import {formatUsd} from '../display/format';
import {roiDisplay,settledHeadline,signedUsd,usd} from '../display/roi-display';
import {bareMinute,formatTokensQ64,tokensPerDollar} from '../display/tokens';
import {outcomeRole,type ChainAdmission} from '../markets/market-model';
import {behind,positionRank,useTimeSelector} from '../markets/time-control';
import {Button} from '../components/ui/button';
import {claimCelebration} from './celebrated-purchases';
import {MODEL_TICKET_COPY,type PositionModelEntry,type YourPositionModel} from './model-ticket';
import {positionPayoutIfWinsNow} from './payout-estimate';
import {cents,modelSettlement} from './your-position';
import {SharePnlButton,type PnlResult} from './pnl-card';

const Q=1n<<64n,MICRO=1_000_000n;
type Outcome=Readonly<{index:number;label:string}>;
type Confirmed=Readonly<{id:string;outcome:number;addedMicro?:bigint|null}>;
export type ModelPositionProps=Readonly<{positions:MarketAnalyticsCollection|null;wallet:string|null;outcomes:readonly Outcome[];chain:ChainAdmission|null;now:number;confirmedPurchase:Confirmed|null;terminal:boolean;model:YourPositionModel}>;
const unsigned=(text:string|null|undefined):bigint|null=>typeof text==='string'&&/^(0|[1-9]\d*)$/.test(text)?BigInt(text):null;
const amount=(micro:bigint)=>cents(micro);
const signed=(micro:bigint)=>`${micro<0n?'−':'+'}${amount(micro)}`;
function verifiedRow(positions:MarketAnalyticsCollection|null,wallet:string|null):AnalyticsPositionRow|null {
 if(!positions||!wallet||positions.page.view!=='positions'||positions.page.availability!=='available')return null;
 const row=positions.rows.find((item):item is AnalyticsPositionRow=>item.kind==='position'&&item.wallet===wallet);
 return row&&row.market_id===positions.page.binding.market_id&&row.terms_hash===positions.page.binding.terms_hash&&row.availability==='available'?row:null;
}
function consistent(row:AnalyticsPositionRow|null,entries:readonly PositionModelEntry[]):boolean {
 if(!row)return entries.length===0;
 const gross=entries.reduce((sum,entry)=>sum+entry.grossMicro,0n);
 if(unsigned(row.gross_micro)!==gross)return false;
 const expected=new Map<number,bigint>();
 for(const entry of entries){if(entry.sharesQ64===null)return false;expected.set(entry.outcome,(expected.get(entry.outcome)??0n)+entry.sharesQ64);}
 const seen=new Set<number>();
 for(const item of row.outcomes){const index=Number(item.outcome_id),shares=unsigned(item.shares_q64);if(!Number.isInteger(index)||index<0||index>7||seen.has(index)||shares===null||shares!==(expected.get(index)??0n))return false;seen.add(index);}
 return [...expected.keys()].every(index=>seen.has(index));
}
function useReducedMotion():boolean {
 const [reduced,setReduced]=useState(()=>typeof window.matchMedia==='function'&&window.matchMedia('(prefers-reduced-motion: reduce)').matches);
 useEffect(()=>{if(typeof window.matchMedia!=='function')return;const query=window.matchMedia('(prefers-reduced-motion: reduce)'),update=()=>setReduced(query.matches);query.addEventListener?.('change',update);return()=>query.removeEventListener?.('change',update);},[]);
 return reduced;
}
type Fx=Readonly<{tier:'t1'|'t2'|'t3'|'down'|'buy';chip:string;seq:number}>;
let modelFxSequence=0;
function useCommittedFx(model:YourPositionModel,identity:string,payout:bigint|null,buy:Confirmed|null,hidden:boolean,reduced:boolean):Fx|null {
 const [fx,setFx]=useState<Fx|null>(null),snapshot=model.source?.getSnapshot();
 const dragging=model.dragging??snapshot?.dragging??false,playing=model.playing??snapshot?.playing??false;
 let rank=-1;try{const at=model.committed??snapshot?.committed;if(at)rank=positionRank(at);}catch{/* Unknown time never fires motion. */}
 const key=model.stateKey??null,previous=useRef({identity,key,rank,payout});
 useEffect(()=>{
  const before=previous.current;previous.current={identity,key,rank,payout};
  if(reduced||hidden||dragging||payout===null||before.identity!==identity){setFx(null);return;}
  if(buy&&buy.addedMicro!==undefined&&buy.addedMicro!==null&&buy.addedMicro>0n&&claimCelebration('position',buy.id)){setFx({tier:'buy',chip:`+${amount(buy.addedMicro)} added`,seq:++modelFxSequence});return;}
  if(key===null||key===before.key||before.payout===null||payout===before.payout)return;
  const delta=payout-before.payout,bps=before.payout>0n?delta*10000n/before.payout:0n;
  if(delta>0n&&bps<15n){setFx(null);return;}
  const tier=delta<0n?'down':bps>=250n&&playing&&rank>before.rank?'t3':bps>=75n?'t2':'t1';
  setFx({tier,chip:signed(delta),seq:++modelFxSequence});
 },[identity,key,rank,payout,buy?.id,buy?.addedMicro,hidden,reduced,dragging,playing]);
 useEffect(()=>{if(!fx)return;const timer=setTimeout(()=>setFx(null),2000);return()=>clearTimeout(timer);},[fx]);
 return reduced||hidden||dragging?null:fx;
}
function ResetBuys({model}:{model:YourPositionModel}) {
 const [confirming,setConfirming]=useState(false);
 return confirming?<div className="your-position-reset" role="group" aria-label="Confirm reset"><p>Remove all your MODEL buys in every market?</p><Button variant="secondary" disabled={model.resetDisabled} onClick={()=>{setConfirming(false);model.onReset();}}>Remove all</Button><Button variant="quiet" onClick={()=>setConfirming(false)}>Keep</Button></div>:<Button variant="quiet" className="your-position-reset-link" aria-label="Reset my buys" disabled={model.resetDisabled} onClick={()=>setConfirming(true)}>Reset</Button>;
}
/** Decided card: answer known (pending settlement) or settled. Amounts come from a frozen pool or the settlement row, never a forecast. */
type Decided=Readonly<{kind:'won'|'lost'|'void';amountMicro:bigint;grossMicro:bigint;profitMicro:bigint|null;final:boolean}>;
/** Operator 2026-10-14 round 3: badge + MODEL tag, one result row (P&L + ROI | Share or side chip), then "Payout $X · final". */
function ModelResult({decided,winner,settleLabel,share,chip}:{decided:Decided;winner:string|null;settleLabel:string|null;share?:PnlResult|null;chip?:ReactNode}) {
 const {kind,amountMicro,grossMicro,profitMicro,final}=decided;
 // Decided-but-unsettled only: once the settlement row lands the card reads `final` (the engine may settle on the deciding goal).
 const when=final?'final':settleLabel?`settles at ${settleLabel}`:'awaiting settlement';
 const roi=kind!=='void'&&profitMicro!==null?roiDisplay(profitMicro,grossMicro):null;
 const tone=kind==='void'||profitMicro===null?'flat':profitMicro<0n?'neg':profitMicro>0n?'pos':'flat';
 return <div className="your-position-result" data-result={settledHeadline(kind,profitMicro)==='Settled'?'settled':kind} data-phase={final?'final':'pending'}>
  <p className="your-position-result-head"><b className="your-position-badge">{settledHeadline(kind,profitMicro)}</b><span className="your-position-model-tag">MODEL</span><span className="your-position-result-when">{kind==='void'?'Market cancelled':winner?`${winner} won`:'Winner unavailable'}</span></p>
  <div className="your-position-result-row">
   <p className="your-position-result-figure" data-tone={tone} title={`Exact ${formatUsd(amountMicro)} TEST USDC`}><b>{kind==='void'||profitMicro===null?usd(amountMicro):signedUsd(profitMicro)}</b>{roi&&<span className="your-position-roi" data-tone={roi.tone}>{roi.text}</span>}</p>
   {share?<SharePnlButton result={share} size="compact" className="your-position-share"/>:chip??null}
  </div>
  <p className="your-position-result-sub">{kind==='void'?'Refund':'Payout'} {usd(amountMicro)} · {when}</p>
 </div>;
}
/** USDC per share = gross ÷ shares, 3 dp half-up: the chart's `displayPrice` of the same basis, so card and chart agree. */
export function modelPerShare(grossMicro:bigint,sharesQ64:bigint):string {
 if(sharesQ64<=0n)return '—';
 const priceQ64=grossMicro*Q*Q/(MICRO*sharesQ64),scaled=(priceQ64*1000n+Q/2n)/Q;
 return `${scaled/1000n}.${(scaled%1000n).toString().padStart(3,'0')}`;
}
/** Shares bought per $1 paid = shares ÷ paid, 2 dp half-up (kept for callers; the MODEL card shows tokens ÷ paid). */
export function sharesPerDollar(grossMicro:bigint,sharesQ64:bigint):string {
 if(grossMicro<=0n)return '—';
 const scaled=(sharesQ64*MICRO*100n*2n+Q*grossMicro)/(Q*grossMicro*2n);
 return `${scaled/100n}.${(scaled%100n).toString().padStart(2,'0')}`;
}
/** Per-side payout basis for the buys table: `open` = "if this side wins now" (R·shares/S), `decided` = frozen/settled payout. */
export type BuysBasis=Readonly<{decided:boolean;side:ReadonlyMap<number,bigint>;overall:bigint|null}>;
const tone=(profit:bigint)=>profit<0n?'neg':profit>0n?'pos':'flat';
function PnlCells({payout,paid}:{payout:bigint|null;paid:bigint}) {
 if(payout===null)return <><td className="num your-position-buy-pnl">—</td><td className="num your-position-buy-roi">—</td></>;
 const profit=payout-paid,roi=roiDisplay(profit,paid);
 return <><td className="num your-position-buy-pnl" data-tone={tone(profit)} title={`Payout ${usd(payout)} − paid ${usd(paid)}`}>{signedUsd(profit)}</td><td className="num your-position-buy-roi" data-tone={roi.tone}>{roi.text}</td></>;
}
/** Operator 2026-10-14 round 4: "Your buys" Min | Side | Paid | Tokens | Token/1$ | P&L | ROI, a Total row per side with
 *  P&L and ROI, an overall Total when both sides are held; no per-share note. Row payout = side payout × row shares ÷ side shares. */
function ModelBuys({entries,outcomes,basis}:{entries:readonly PositionModelEntry[];outcomes:readonly Outcome[];basis:BuysBasis|null}) {
 const label=(index:number)=>outcomes.find(outcome=>outcome.index===index)?.label??`Outcome ${index+1}`;
 const filled=entries.filter(entry=>entry.active&&entry.sharesQ64!==null&&entry.sharesQ64>0n),ghosts=entries.length-filled.length;
 const sides=[...new Set(filled.map(entry=>entry.outcome))].map(outcome=>{const leg=filled.filter(entry=>entry.outcome===outcome);return {outcome,count:leg.length,gross:leg.reduce((sum,entry)=>sum+entry.grossMicro,0n),shares:leg.reduce((sum,entry)=>sum+entry.sharesQ64!,0n)};});
 const sidePayout=(outcome:number)=>basis?.side.get(outcome)??null;
 const rowPayout=(outcome:number,shares:bigint)=>{const side=sides.find(item=>item.outcome===outcome),total=sidePayout(outcome);return side&&total!==null&&side.shares>0n?total*shares/side.shares:null;};
 const pnlHead=basis?.decided?'P&L':'P&L now',pnlTitle=basis?.decided?'Profit or loss: payout − paid':'Profit or loss if this side wins now: payout − paid';
 const allGross=sides.reduce((sum,side)=>sum+side.gross,0n),allShares=sides.reduce((sum,side)=>sum+side.shares,0n);
 return <div className="your-position-buys" role="group" aria-label="Your buys">
  <p className="your-position-buys-title">Your buys</p>
  <table className="your-position-buys-table">
   <thead><tr><th scope="col" title="Minute">Min</th><th scope="col" title="Side">Side</th><th scope="col" className="num" title="Paid, USDC incl. fee">Paid</th><th scope="col" className="num" title="Tokens">Tokens</th><th scope="col" className="num" title="Tokens per $1 paid">Token/1$</th><th scope="col" className="num" title={pnlTitle}>{pnlHead}</th><th scope="col" className="num" title="Return on paid">ROI</th></tr></thead>
   <tbody>{entries.map(entry=>{const filledEntry=entry.active&&entry.sharesQ64!==null&&entry.sharesQ64>0n;if(!filledEntry)return <tr key={entry.id} data-state="ghost"><td className="your-position-buy-at">{bareMinute(entry.minuteLabel)}</td><td className="your-position-buy-ghost" colSpan={6}>Buy · not filled yet</td></tr>;return <tr key={entry.id} data-state="filled" data-outcome-role={outcomeRole(entry.outcome,outcomes)}>
    <td className="your-position-buy-at">{bareMinute(entry.minuteLabel)}</td><td className="your-position-buy-side">{label(entry.outcome)}</td><td className="num" title={`Paid ${formatUsd(entry.grossMicro)} TEST USDC incl. fee`}>{usd(entry.grossMicro)}</td>
    <td className="num" title={`${formatTokensQ64(entry.sharesQ64!)} tokens · $${modelPerShare(entry.grossMicro,entry.sharesQ64!)} per 1K tokens`}>{formatTokensQ64(entry.sharesQ64!)}</td><td className="num">{tokensPerDollar(entry.grossMicro,entry.sharesQ64!)}</td><PnlCells payout={rowPayout(entry.outcome,entry.sharesQ64!)} paid={entry.grossMicro}/>
   </tr>;})}</tbody>
   <tfoot>{sides.map(side=><tr key={side.outcome} className="your-position-buys-total" data-outcome-role={outcomeRole(side.outcome,outcomes)} title={`Exact ${side.gross} micro USDC · ${side.shares} Q64 curve units`}><th scope="row">Total</th><td className="your-position-buy-side">{sides.length>1?label(side.outcome):''}</td><td className="num">{usd(side.gross)}</td><td className="num">{formatTokensQ64(side.shares)}</td><td className="num">{tokensPerDollar(side.gross,side.shares)}</td><PnlCells payout={sidePayout(side.outcome)} paid={side.gross}/></tr>)}
   {sides.length>1&&<tr className="your-position-buys-total your-position-buys-overall" title={basis&&!basis.decided?'Only one side can win: see each side’s total':undefined}><th scope="row">Total</th><td className="your-position-buy-side">All</td><td className="num">{usd(allGross)}</td><td className="num">{formatTokensQ64(allShares)}</td><td className="num">{tokensPerDollar(allGross,allShares)}</td><PnlCells payout={basis?.overall??null} paid={allGross}/></tr>}</tfoot>
  </table>
  {ghosts>0&&<p className="your-position-buys-ghosts">+{ghosts} not filled yet at this minute</p>}
 </div>;
}
/** Instant committed MODEL figures. Ghost/behind branches never materialize ahead prices or shares. */
export function ModelPosition({positions,wallet,outcomes,chain,now,confirmedPurchase,terminal,model}:ModelPositionProps) {
 const timeBehind=useTimeSelector(model.source,behind,false),reduced=useReducedMotion();
 const active=model.entries.filter(entry=>entry.active),row=verifiedRow(positions,wallet),matches=consistent(row,active),rowTerminal=row?.status==='resolved'||row?.status==='void';
 const settlement=matches&&terminal&&rowTerminal&&row?modelSettlement(row):null;
 const held=outcomes.flatMap(outcome=>{const entries=active.filter(entry=>entry.outcome===outcome.index),shares=entries.reduce((sum,entry)=>sum+(entry.sharesQ64??0n),0n),gross=entries.reduce((sum,entry)=>sum+entry.grossMicro,0n);return shares>0n?[{outcome,shares,gross}]:[];});
 const hero=held[0]??null,gross=active.reduce((sum,entry)=>sum+entry.grossMicro,0n);
 const admitted=!!row&&!!chain&&chain.terms.marketId===row.market_id&&chain.terms.termsHash===row.terms_hash&&chain.expiresAt>now&&chain.sourceHealthy&&!!chain.economics&&(chain.status===0||chain.status===1);
 const usable=!model.invalid&&!timeBehind&&matches&&!terminal&&!rowTerminal&&admitted&&hero!==null;
 // Answer known before settlement: the engine pauses the market at the answer stop and admits no buys until it settles,
 // so R and S are frozen and R·shares/S is the settlement winnings (cashback, if any, is added at settlement).
 const answer=model.answerIndex??null,answerOutcome=answer===null?null:outcomes.find(outcome=>outcome.index===answer)??null;
 const answerKnown=usable&&answerOutcome!==null&&chain!.status===1;
 let decided:Decided|null=null;
 if(settlement)decided={kind:settlement.kind,amountMicro:settlement.amountMicro,grossMicro:settlement.grossMicro,profitMicro:settlement.profitMicro,final:true};
 else if(answerKnown){
  const winning=held.find(item=>item.outcome.index===answer),supply=chain!.economics!.outcomes[answer!]?.s??null;
  const payout=winning?supply===null?null:positionPayoutIfWinsNow({reserveR:chain!.economics!.reserveR,shares:winning.shares,supply}):0n;
  if(payout!==null&&gross>0n)decided={kind:payout>0n?'won':'lost',amountMicro:payout,grossMicro:gross,profitMicro:payout-gross,final:false};
 }
 const supply=hero?chain?.economics?.outcomes[hero.outcome.index]?.s??null:null;
 const payout=usable&&!answerKnown&&supply!==null?positionPayoutIfWinsNow({reserveR:chain!.economics!.reserveR,shares:hero!.shares,supply}):null;
 const identity=`${row?.market_id??''}:${hero?.outcome.index??''}`;
 const fx=useCommittedFx(model,identity,payout,hero&&confirmedPurchase?.outcome===hero.outcome.index?confirmedPurchase:null,timeBehind||terminal||decided!==null,reduced);
 if(model.invalid)return <section className="your-position" data-model="" aria-label="Your position"><p className="your-position-sync">MODEL position unavailable</p></section>;
 if(model.totalEntries===0&&model.entries.length===0)return null;
 const firstGhost=model.entries.find(entry=>!entry.active);
 // The five-minute delta is a live-pool hint: only while the market is OPEN.
 const delta5=hero&&chain?.status===0?model.payoutDelta5?.get(hero.outcome.index)??null:null;
 const gain=payout!==null&&hero?payout-hero.gross:null;
 const chip=hero&&!timeBehind?<span className="your-position-chip" data-outcome-role={outcomeRole(hero.outcome.index,outcomes)}>{hero.outcome.label}{held.length>1?` +${held.length-1}`:''}</span>:null;
 const winner=settlement?model.winningLabel??answerOutcome?.label??null:answerOutcome?.label??null;
 // Share P&L only for a won, profitable decision with the verified context (pnl-card refuses anything else too).
 const share:PnlResult|null=decided?.kind==='won'&&decided.profitMicro!==null&&decided.profitMicro>0n&&model.share?{question:model.share.question,match:model.share.match,side:winner??'—',paidMicro:decided.grossMicro,payoutMicro:decided.amountMicro,entries:active.map(entry=>({minute:entry.minuteLabel,paidMicro:entry.grossMicro})),settledLabel:decided.final?'final':`at ${model.settleLabel??'settlement'}`,kind:'won'}:null;
 const holding=held.map(item=>`${held.length>1?item.outcome.label+' ':''}${formatTokensQ64(item.shares)} tokens · avg $${modelPerShare(item.gross,item.shares)} / 1K tokens`).join(' · ');
 const buys=!timeBehind&&model.entries.length>0&&active.length>0;
 // Round 4: per-side payout basis for the buys table (decided → frozen/settled amount on the winner, 0 elsewhere; open → if-wins-now).
 const winnerIndex=settlement?outcomes.find(outcome=>outcome.label===model.winningLabel)?.index??answer:answer;
 let basis:BuysBasis|null=null;
 if(decided){
  const side=new Map<number,bigint>(),winHeld=held.some(item=>item.outcome.index===winnerIndex);
  for(const item of held)side.set(item.outcome.index,decided.kind==='void'?item.gross:winHeld?item.outcome.index===winnerIndex?decided.amountMicro:0n:held.length===1?decided.amountMicro:0n);
  basis={decided:true,side,overall:decided.amountMicro};
 }else if(usable&&!answerKnown&&chain?.economics){
  const side=new Map<number,bigint>();
  for(const item of held){const s=chain.economics.outcomes[item.outcome.index]?.s??null,value=s===null?null:positionPayoutIfWinsNow({reserveR:chain.economics.reserveR,shares:item.shares,supply:s});if(value!==null)side.set(item.outcome.index,value);}
  basis={decided:false,side,overall:null};
 }
 return <section className="your-position" data-model="" aria-label="Your position">
  {timeBehind?<p className="your-position-note">{MODEL_TICKET_COPY.behind}</p>:model.entries.length===0?<p className="your-position-note">Your MODEL buys: {model.totalEntries} in other markets</p>:active.length===0?<p className="your-position-note">Not filled yet at {model.atLabel} · your first buy fills at {firstGhost?.minuteLabel??'—'}</p>:!matches||rowTerminal!==terminal?<p className="your-position-sync">Updating position at {model.atLabel}…</p>:terminal&&!settlement?<p className="your-position-sync">MODEL settlement amounts unavailable</p>:decided?<ModelResult decided={decided} winner={winner} settleLabel={model.settleLabel??null} share={share} chip={chip}/>:
   <div className="your-position-pay" data-fx={fx?.tier} data-fx-seq={fx?fx.seq%2:undefined}>
    <p className="your-position-pay-head"><span>If {hero?.outcome.label??'outcome'} wins now</span><span className="your-position-model-tag">MODEL</span>{chip}</p>
    <div className="your-position-pay-row">
    <p className="your-position-pay-figure" title={`Pool payout if ${hero?.outcome.label??'this outcome'} won at ${model.atLabel}, TEST USDC; not a sellable balance.`}><b className={fx&&fx.tier!=='down'?`up-${fx.tier}`:undefined}>{payout===null?'—':`≈ ${usd(payout)}`}</b>{fx&&<span key={fx.seq} className={`your-position-chip-fx ${fx.tier==='down'?'dn':'up'} c-${fx.tier}`} aria-hidden="true">{fx.chip}</span>}{fx?.tier==='t3'&&<span className="your-position-sparks" aria-hidden="true">{Array.from({length:8},(_,index)=><i key={index} style={{['--x' as string]:`${(index-4)*10}px`,['--y' as string]:`${-20-(index%3)*10}px`,['--t' as string]:`${index*15}ms`}}/>)}</span>}</p>
    <p className="your-position-pay-sub">{gain!==null&&hero?<span className={gain<0n?'change-negative':gain>0n?'change-positive':undefined}>{signedUsd(gain)} · {roiDisplay(gain,hero.gross).text}</span>:<span>—</span>}</p>
    </div>
    {payout!==null&&delta5!==null&&delta5>0n&&<p className="your-position-delta5">▲ +{usd(delta5)} in 5′</p>}
   </div>}
  {buys&&<ModelBuys entries={model.entries} outcomes={outcomes} basis={basis}/>}
  <div className="your-position-model-foot">{!timeBehind&&!buys&&holding&&<span title={held.map(item=>`${item.outcome.label}: ${formatTokensQ64(item.shares)} tokens`).join(' · ')}>{holding}</span>}<ResetBuys model={model}/></div>
 </section>;
}
