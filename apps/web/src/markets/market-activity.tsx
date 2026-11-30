import {Fragment,useState,type CSSProperties,type ReactNode} from 'react';
import type {AnalyticsActivityRow,AnalyticsRow,AnalyticsRowV2,AnalyticsOutcomePosition,AnalyticsPositionRow} from '@flashpoint/client';
import type {MarketAnalyticsCollection} from '../api/market-queries';
import {formatChange,formatPriceQ64,formatSharesQ64,formatUsd,walletLabel} from '../display/format';
import {formatTokensExactQ64,formatTokensFixedQ64,formatTokensQ64} from '../display/tokens';
import {DataState} from '../components/data-state';
import {CopyIcon} from '../components/icons';
import {causalKey} from './market-chart';
import {outcomeRole} from './market-model';
import {roiDisplay} from '../display/roi-display';
type Outcome=Readonly<{index:number;label:string}>;
const Q64=1n<<64n,U128_MAX=(1n<<128n)-1n;
/** Existing Q64 formatters throw outside [0, u128]: out-of-range values stay unavailable, never a crash or a clamp. */
const inQ64Range=(value:bigint|null):value is bigint=>value!==null&&value>=0n&&value<=U128_MAX;
function q64Display(value:bigint|null,digits:number):string|null {return inQ64Range(value)?formatSharesQ64(value,digits):null;}
export const INDICATIVE_NOTE='Indicative curve value is a reference estimate, not a sellable balance or payout. Change vs entry incl. Flashpoint fee.';
/** Real-data settled tables (FP-060 step 4): ROI only for RESOLVED; the VOID disclosure matches the wallet profile's. */
export const VOID_NOTE='VOID refunds · excluded from ROI';
export const SETTLED_NOTE=`Payout from native accounting (winnings plus cashback); ROI vs entry incl. Flashpoint fee. ${VOID_NOTE}.`;
/** Top Holders splits a wallet by outcome; cashback has no per-outcome field, so that payout is winnings only. */
export const HOLDERS_SETTLED_NOTE=`Payout from native winnings per outcome; cashback is counted in Positions. ROI vs entry incl. Flashpoint fee. ${VOID_NOTE}.`;
/** As-of and coverage are service text (DS3.3 principle 6): drawn only when the snapshot is partial or carries a reason. */
export function AnalyticsAsOf({collection}:{collection:MarketAnalyticsCollection}) {
 const page=collection.page,reasons=page.coverage.unknown_reasons;
 if(page.coverage.complete&&reasons.length===0&&page.availability==='available')return null;
 return <div className="market-as-of"><p>Finalized slot {page.as_of} · {page.coverage.complete?'Complete coverage':'Partial coverage'}</p>{reasons.length>0&&<p>Unavailable: {reasons.join(', ')}</p>}</div>;
}
/** Signed reference change: true minus, `<0.1%` keeps its sign; the exact ratio stays in title and accessible text. */
export function ReferenceChange({numerator,denominator,available}:{numerator:string|null;denominator:string|null;available:boolean}) {
 const change=formatChange(available&&numerator!==null&&denominator!==null?{numerator,denominator}:null);
 const text=change.text.startsWith('Gain ')?'+'+change.text.slice(5):change.text.startsWith('Loss ')?'−'+change.text.slice(5):change.text;
 return <span className={`change-${change.sign}`} title={change.exact?`Exact change vs entry ${change.exact}`:undefined}>{text}{change.exact&&<span className="ui-visually-hidden"> · exact {change.exact}</span>}</span>;
}
/** MODEL compact display name: "MODEL trader 417" → "T-417"; the honesty label lives once in the tab header, the full name stays in the title. */
const MODEL_TRADER=/^MODEL trader (\d{1,9})$/;
export function shortTraderLabel(label:string):string {const match=MODEL_TRADER.exec(label);return match?`T-${match[1]}`:label;}
/** Trader cell: avatar initial, verified nickname or `…` + suffix; the canonical address is only linked, titled and copied. */
export function AnalyticsWallet({wallet,names,peers,you=false,short=false}:{wallet:string;names?:ReadonlyMap<string,string|null>;peers:readonly string[];you?:boolean;short?:boolean}) {
 const [copyState,setCopyState]=useState<'idle'|'copied'|'denied'>('idle');
 async function copy(){try{if(!navigator.clipboard)throw Error('Clipboard unavailable');await navigator.clipboard.writeText(wallet);setCopyState('copied');}catch{setCopyState('denied');}}
 const nickname=names?.get(wallet)?.trim()??null,label=walletLabel(wallet,nickname,peers),named=nickname!==null&&nickname!==''&&label===nickname;
 const initial=(Array.from(label.replace(/^…/,''))[0]??'?').toUpperCase(),shown=short?shortTraderLabel(label):label;
 return <div className="analytics-wallet" data-you={you?'true':undefined}>
  <span className="dt-avatar" aria-hidden="true">{initial}</span>
  <a data-nickname={named} data-short={shown!==label?'true':undefined} href={`/profiles/${wallet}`} title={shown!==label?`${label} · ${wallet}`:wallet}>{shown}</a>
  {you&&<span className="dt-you">You</span>}
  <button type="button" className="dt-copy" aria-label={`Copy address ${wallet}`} title="Copy full address" onClick={()=>void copy()}><CopyIcon width="15" height="15"/></button>
  {copyState!=='idle'&&<span role="status" className="dt-copy-status">{copyState==='copied'?'Address copied':<>Copy unavailable · select the full address: <code>{wallet}</code></>}</span>}
 </div>;
}
/** Outcome marker + label in the outcome's canonical colour/shape. */
export function OutcomeTag({id,outcomes,action,unit}:{id:string|null;outcomes:readonly Outcome[];action?:string;unit?:string}) {
 const outcome=id===null?undefined:outcomes.find(item=>String(item.index)===id);
 if(!outcome)return <span className="dt-outcome">{action&&<span className="dt-action">{action}</span>}<span className="dt-outcome-label">{id===null?'Market event':'Outcome unavailable'}</span></span>;
 return <span className="dt-outcome" data-outcome-role={outcomeRole(outcome.index,outcomes)}><i className="dt-mk" aria-hidden="true"/>{action&&<span className="dt-action">{action}</span>}<span className="dt-outcome-label">{outcome.label}</span>{unit&&<>{' '}<span className="dt-unit">{unit}</span></>}</span>;
}
/** Exact micro-USDC through the existing formatter, shown as Test USDC (no dollar sign); negatives use a true minus. */
export function usdc(micro:bigint):string {const text=formatUsd(micro<0n?-micro:micro).replace(/^\$/,'');return micro<0n?'−'+text:text;}
/** Table cells carry the unit in the column header (`… USDC`). */
function amount(value:string|null):string {return value===null?'Unavailable':usdc(BigInt(value));}
/** FP-060 step 5: real-route tables count tokens (1 curve share = 1,000 tokens), 3 decimals truncated (= the former 6 share decimals). */
function shares(value:string|null):string {if(value===null)return 'Unavailable';const q=BigInt(value);return inQ64Range(q)?formatTokensFixedQ64(q,3):'Unavailable';}
function exactShares(value:string|null|undefined):string|undefined {if(!value)return undefined;const q=BigInt(value);return inQ64Range(q)?`${formatTokensExactQ64(q)} tokens`:undefined;}
function currentPrice(value:AnalyticsOutcomePosition,terminal:boolean):string {if(terminal||value.current_price_q64===null)return 'Unavailable';const price=BigInt(value.current_price_q64);return inQ64Range(price)?formatPriceQ64(price):'Unavailable';}
/** One visible curve price for the selected holder outcome: drawn only when every available row agrees and the market is not terminal. */
export function holderCurvePrice(collection:MarketAnalyticsCollection|null,outcome:number,terminal:boolean):string|null {
 if(terminal||!collection||collectionIssue(collection,'holders')!==null)return null;
 const prices=new Set((collection.rows as readonly AnalyticsPositionRow[]).flatMap(row=>{if(row.status==='resolved'||row.status==='void'||row.availability!=='available')return [];const item=row.outcomes.find(entry=>entry.outcome_id===String(outcome));return item&&item.availability==='available'?[currentPrice(item,false)]:[];}));
 return prices.size===1&&!prices.has('Unavailable')?[...prices][0]!:null;
}
/** Gross USDC per share (= per 1K tokens) incl. fee, as a Q64 price for the existing formatter; never a quote. */
function averagePriceQ64(gross:string|null,sharesQ64:string|null):bigint|null {if(gross===null||sharesQ64===null)return null;const q=BigInt(sharesQ64);return q>0n?BigInt(gross)*Q64*Q64/(1_000_000n*q):null;}
function utcTime(value:string|null):{time:string;iso:string}|null {if(value===null||!/^\d{1,12}$/.test(value))return null;const date=new Date(Number(value)*1000);if(Number.isNaN(date.getTime()))return null;const iso=date.toISOString();return {time:iso.slice(11,19),iso};}
const ROW_LIMIT=10;
/** Lists show the first 10 rows and "Show all N". MODEL compact lists also split into two columns on wide desktops;
 *  the real-data tabs (`paged`, FP-060 step 4) page one table; with neither, every row is returned unchanged. */
function Paged<T>({items,compact,paged=false,columns,render}:{items:readonly T[];compact:boolean;paged?:boolean;columns:boolean;render:(list:readonly T[],offset:number)=>ReactNode}) {
 const [all,setAll]=useState(false);
 if(!compact&&!paged)return <>{render(items,0)}</>;
 const more=items.length>ROW_LIMIT&&<button type="button" className="dt-more" aria-expanded={all} onClick={()=>setAll(value=>!value)}>{all?`Show top ${ROW_LIMIT}`:`Show all ${items.length}`}</button>;
 if(!compact)return <>{render(all?items:items.slice(0,ROW_LIMIT),0)}{more}</>;
 const shown=all?items:items.slice(0,ROW_LIMIT),half=columns&&shown.length>5?Math.ceil(shown.length/2):shown.length;
 const parts:readonly (readonly [readonly T[],number])[]=half<shown.length?[[shown.slice(0,half),0],[shown.slice(half),half]]:[[shown,0]];
 // operator 2026-10-14 round 2: the host is a size container (two columns only when they fit, else one); "Show all" scrolls vertically inside a ~400px box.
 return <><div className="dt-split-host"><div className="dt-split" data-columns={parts.length} data-expanded={all?'true':undefined}>{parts.map(([list,offset])=><Fragment key={offset}>{render(list,offset)}</Fragment>)}</div></div>{more}</>;
}
/** `terminal`: market-level resolved/void status; it overrides any row that still says open (no estimate after the market ended). */
/** `settled`/`winner` (MODEL compact only): market-level settlement kind and winning outcome index; null = not settled / unknown.
 *  'decided' = answer known, pool frozen until settlement; `payoutPerShareQ64` is then the frozen pool payout per winning share. */
/** `paged` (real-data tabs): first 10 rows and "Show all N"; production columns are unchanged. */
export type MarketActivityProps=Readonly<{collection:MarketAnalyticsCollection|null;view:'holders'|'positions'|'activity';outcomes:readonly Outcome[];outcome?:number;names?:ReadonlyMap<string,string|null>;wallet?:string|null;terminal?:boolean;compact?:boolean;paged?:boolean;settled?:'resolved'|'void'|'decided'|null;winner?:number|null;payoutPerShareQ64?:bigint|null}>;
/** Shared identity fence for rows and tab counters: a mixed or foreign row invalidates the whole view. */
export function collectionIssue(collection:MarketAnalyticsCollection|null,view:MarketActivityProps['view']):'missing'|'identity'|null {
 if(!collection||collection.page.view!==view)return 'missing';
 const page=collection.page;
 return collection.rows.some(row=>view==='activity'&&page.schema_version===2
  ? !isOutcomeActivity(row)||!outcomeMatchesMarket(row,page.binding.market_id,page.binding.market,page.binding.terms_hash)
  : row.kind!==(view==='activity'?'activity':'position')||'market_id' in row&&row.market_id!==page.binding.market_id||'terms_hash' in row&&row.terms_hash!==page.binding.terms_hash)?'identity':null;
}
const VIEW_NAMES={holders:'holders',positions:'positions',activity:'activity'} as const;
// ── MODEL compact tables (operator 2026-10-14 round 2): # | Trader | Shares | Value | ROI, no horizontal scroll, settled ROI signs. ──
export const MODEL_VALUE_NOTE='Value est. (USDC) = tokens ÷ 1,000 × curve price (USDC / 1K tokens) until settlement';
/** Compact column templates; each row is a subgrid of the table grid, so `auto` numeric columns align and the name column never eats the space. */
export const COMPACT_GRID={
 holders:'minmax(1.5rem,auto) minmax(5.5rem,1fr) auto auto auto',
 positions:(outcomeCount:number)=>`minmax(5.5rem,1fr) repeat(${outcomeCount},auto) auto auto auto`,
 activity:'auto minmax(5.5rem,1fr) auto auto auto',
} as const;
/** Fixed 2 decimals, thousands separators, half-up on the magnitude, true minus. */
function fixed2(value:bigint,scale:bigint):string {const negative=value<0n,cents=((negative?-value:value)*100n+scale/2n)/scale;return (negative?'−':'')+(cents/100n).toLocaleString('en-US')+'.'+String(cents%100n).padStart(2,'0');}
/** Operator 2026-10-14 round 4: MODEL tables show TOKENS (1 curve share = 1,000 tokens), never shares. */
function compactShares(value:string|null|undefined):string {if(value===null||value===undefined)return '—';const q=BigInt(value);if(!inQ64Range(q)||q<0n)return '—';return formatTokensQ64(q);}
function exactTokens(value:string|null|undefined):string|undefined {if(!value)return undefined;const q=BigInt(value);return inQ64Range(q)&&q>=0n?`${formatTokensQ64(q)} tokens`:undefined;}
function compactUsdc(value:bigint|string|null|undefined):string {return value===null||value===undefined?'—':fixed2(BigInt(value),1_000_000n);}
type SettledValue=Readonly<{value:bigint;entry:bigint}>;
/** Per-outcome settled result from native fields only: winner = native `winnings_micro` (program claim floor(rFinal × winning shares ÷ winning supply));
 *  a losing outcome pays 0; void refunds that outcome's own entry. Unknown winner or missing native winnings stay unavailable (never estimated). */
export function settledOutcomeValue(row:AnalyticsPositionRow,selected:AnalyticsOutcomePosition|undefined,outcome:number,settled:Settlement,winner:number|null,pps:bigint|null=null):SettledValue|null {
 if(row.availability!=='available'||!selected||selected.entry_gross_micro===null)return null;
 const entry=BigInt(selected.entry_gross_micro);
 if(settled==='void')return {value:entry,entry};
 if(winner===null)return null;
 if(outcome!==winner)return {value:0n,entry};
 if(settled==='decided')return pps===null||selected.shares_q64===null?null:{value:frozenPayout(BigInt(selected.shares_q64),pps),entry};
 return row.winnings_micro===null?null:{value:BigInt(row.winnings_micro),entry};
}
type Settlement='resolved'|'void'|'decided';
/** Frozen pool payout in micro-USDC for Q64 shares at a Q64 USDC/share payout (R·2^128/(S·10^6)), truncated like the program claim. */
function frozenPayout(sharesQ64:bigint,pps:bigint):bigint {return sharesQ64*pps*1_000_000n/(Q64*Q64);}
/** MODEL compact tables: whole wallet-market settled result, payout = native winnings; void = native refund. Real-data rows use
 * `keeperSettledValue`. */
export function settledWalletValue(row:AnalyticsPositionRow,settled:Settlement,winner:number|null,pps:bigint|null=null):SettledValue|null {
 if(row.availability!=='available'||row.gross_micro===null)return null;
 const entry=BigInt(row.gross_micro);
 if(settled==='void')return {value:row.refund_micro===null?entry:BigInt(row.refund_micro),entry};
 if(settled==='resolved'&&row.winnings_micro!==null)return {value:BigInt(row.winnings_micro),entry};
 const held=winner===null?undefined:row.outcomes.find(item=>item.outcome_id===String(winner)),heldShares=held?.shares_q64?BigInt(held.shares_q64):0n;
 if(winner===null)return null;
 if(heldShares===0n)return {value:0n,entry};
 return settled==='decided'&&pps!==null?{value:frozenPayout(heldShares,pps),entry}:null;
}
/** Real-data whole wallet-market RESOLVED result from the keeper's own accounting (FP-060 Done-when 6): payout = entitlement
 * (winnings plus cashback, as the keeper and Your position count it), ROI numerator = the keeper's profit. The keeper serves
 * entitlement and profit together and the SDK refuses a terminal available row without them (an unfixed result arrives as an
 * unavailable row), so the profit-null branch is only a guard. No field is estimated. */
export function keeperSettledValue(row:AnalyticsPositionRow):(SettledValue&{profit:bigint|null})|null {
 if(row.availability!=='available'||row.status!=='resolved'||row.gross_micro===null||row.entitlement_micro===null)return null;
 return {value:BigInt(row.entitlement_micro),entry:BigInt(row.gross_micro),profit:row.profit_micro===null?null:BigInt(row.profit_micro)};
}
/** Winning outcome derived from native winnings when the label is not wired: the one outcome every paid wallet holds. */
export function derivedWinner(collection:MarketAnalyticsCollection|null|undefined):number|null {
 if(!collection)return null;let candidates:Set<string>|null=null;
 for(const row of collection.rows){if(row.kind!=='position'||row.status!=='resolved'||row.availability!=='available'||row.winnings_micro===null||BigInt(row.winnings_micro)<=0n)continue;
  const held=new Set(row.outcomes.filter(item=>item.shares_q64!==null&&BigInt(item.shares_q64)>0n).map(item=>item.outcome_id));
  const previous:Set<string>|null=candidates;candidates=previous===null?held:new Set([...previous].filter((id:string)=>held.has(id)));}
 return candidates!==null&&candidates.size===1?Number([...candidates][0]):null;
}
function rowSettlement(row:AnalyticsPositionRow,settled:Settlement|null):Settlement|null {return row.status==='void'||settled==='void'?'void':row.status==='resolved'||settled==='resolved'?'resolved':settled==='decided'?'decided':null;}
function roiCell(result:SettledValue|null,fallback:{num:string|null;den:string|null;available:boolean},reason:string|undefined) {
 const exact=result===null?null:{numerator:String(result.value-result.entry),denominator:String(result.entry)};
 const available=result===null?fallback.available:result.entry>0n;
 return <td data-label="ROI" className="num dt-chg" title={!available&&reason?(reason==='terminal_lifecycle'?'Market ended':reason):undefined}><CompactRoi numerator={exact?exact.numerator:fallback.num} denominator={exact?exact.denominator:fallback.den} available={available}/></td>;
}
/** Operator 2026-10-14 round 3: ROI ≤ +100% as a percent, above it the payout multiple (×4.72), losses as a percent (roiDisplay). */
function CompactRoi({numerator,denominator,available}:{numerator:string|null;denominator:string|null;available:boolean}) {
 const num=numerator!==null&&/^-?\d+$/.test(numerator)?BigInt(numerator):null,den=denominator!==null&&/^\d+$/.test(denominator)?BigInt(denominator):null;
 if(!available||num===null||den===null||den<=0n)return <ReferenceChange numerator={numerator} denominator={denominator} available={false}/>;
 const roi=roiDisplay(num,den);
 return <span className={`change-${roi.tone==='pos'?'positive':roi.tone==='neg'?'negative':'neutral'}`} title={`Exact change vs entry ${num}/${den}`}>{roi.text}</span>;
}
function CompactMarketActivity({collection,view,outcomes,outcome,names,wallet,terminal:marketTerminal,settled,winner,payoutPerShareQ64:pps,wallets}:{collection:MarketAnalyticsCollection;view:MarketActivityProps['view'];outcomes:readonly Outcome[];outcome:number;names?:ReadonlyMap<string,string|null>;wallet:string|null;terminal:boolean;settled:Settlement|null;winner:number|null;payoutPerShareQ64:bigint|null;wallets:readonly string[]}) {
 const rows=collection.rows;
 if(view==='activity') {
  const events=rows.filter((row):row is AnalyticsActivityRow=>row.kind==='activity');
  return <section className="market-activity" aria-label="Market activity"><AnalyticsAsOf collection={collection}/>{events.length===0?<DataState kind="empty">No verified market activity in this snapshot.</DataState>:<Paged items={events} compact columns render={list=><div className="dt-wrap"><table className="dt dt-activity dt-compact" data-grid="activity" style={{'--dt-cols':COMPACT_GRID.activity} as CSSProperties}><caption className="ui-visually-hidden">Activity · finalized events</caption><thead><tr><th scope="col" className="dt-time">Time UTC</th><th scope="col" className="dt-who">Trader</th><th scope="col" className="dt-act">Side</th><th scope="col" className="num dt-main">USDC</th><th scope="col" className="num">Tokens</th></tr></thead><tbody>{list.map(row=>{
   const time=utcTime(row.block_time),you=wallet!==null&&row.authority===wallet,buy=/^bought$|^buy$/i.test(row.event_kind);
   return <tr key={`${causalKey(row)}:${row.event_kind}:${row.outcome_id??'market'}`} className={you?'is-you':undefined}>
    <td data-label="Time UTC" className="dt-time" title={`${time?time.iso:'Time unavailable'} · finalized slot ${row.causal_id.slot} · event ${causalKey(row)}`}>{time?time.time:`Slot ${row.causal_id.slot}`}</td>
    <td data-label="Trader" className="dt-who">{row.authority?<AnalyticsWallet wallet={row.authority} names={names} peers={wallets} you={you} short/>:<span className="dt-muted">Market</span>}</td>
    <td data-label="Side" className="dt-act" title={row.availability==='unavailable'?`Unavailable: ${row.unknown_reasons.join(', ')}`:row.event_kind}><OutcomeTag id={row.outcome_id} outcomes={outcomes} action={buy?undefined:row.event_kind}/></td>
    <td data-label="USDC" className="num dt-main">{compactUsdc(row.gross_micro)}</td>
    <td data-label="Tokens" className="num dt-sh" data-unit={row.shares_q64===null?undefined:'tokens'} title={exactTokens(row.shares_q64)}>{compactShares(row.shares_q64)}</td>
   </tr>;})}</tbody></table></div>}/>}</section>;
 }
 const positions=rows as readonly AnalyticsPositionRow[],holders=view==='holders',selectedLabel=outcomes.find(item=>item.index===outcome)?.label??'Outcome unavailable';
 const tableSettled=settled??(positions.some(row=>row.status==='void')?'void':positions.some(row=>row.status==='resolved')?'resolved':null);
 const valueLabel=tableSettled==='void'?'Refund':tableSettled==='resolved'||tableSettled==='decided'?'Payout':'Value est.';
 const valueTitle=tableSettled==='void'?'Void: entry refunded':tableSettled==='resolved'?'Settled payout from native winnings (losing outcome pays 0)':tableSettled==='decided'?'Answer known · pool frozen: payout = tokens ÷ 1,000 × pool reserve ÷ winning supply (losing outcome pays 0)':MODEL_VALUE_NOTE;
 const grid=holders?COMPACT_GRID.holders:COMPACT_GRID.positions(outcomes.length);
 return <section className="market-positions" aria-label={holders?'Top holders':'Positions'}><AnalyticsAsOf collection={collection}/>
  {positions.length===0?<DataState kind="empty">No verified positions in this snapshot.</DataState>:<Paged items={positions} compact columns={holders} render={(list,offset)=><div className="dt-wrap"><table className={`dt ${holders?'dt-holders':'dt-positions'} dt-compact`} data-grid={holders?'holders':'positions'} style={{'--dt-cols':grid} as CSSProperties}><caption className="ui-visually-hidden">{holders?`Top holders · ${selectedLabel}`:'Positions · whole wallet-market'}</caption>
   <thead><tr>{holders?<><th scope="col" className="dt-rank">#</th><th scope="col" className="dt-who">Trader</th><th scope="col" className="num">Tokens</th><th scope="col" className="num dt-main" title={valueTitle}>{valueLabel}</th><th scope="col" className="num">ROI</th></>:<><th scope="col" className="dt-who">Trader</th>{outcomes.map(item=><th scope="col" className="num" key={item.index}><OutcomeTag id={String(item.index)} outcomes={outcomes} unit="tokens"/></th>)}<th scope="col" className="num">Entry</th><th scope="col" className="num dt-main" title={valueTitle}>{valueLabel}</th><th scope="col" className="num">ROI</th></>}</tr></thead>
   <tbody>{list.map((row,index)=>{
    const selected=row.outcomes.find(item=>item.outcome_id===String(outcome)),kind=rowSettlement(row,settled),terminal=marketTerminal||kind!==null,you=wallet!==null&&row.wallet===wallet;
    const result=kind===null?null:holders?settledOutcomeValue(row,selected,outcome,kind,winner,pps):settledWalletValue(row,kind,winner,pps);
    const available=row.availability==='available'&&!terminal&&(holders?selected?.availability==='available':row.indicative_availability==='available');
    const estimate=holders?selected?.indicative_curve_value_micro??null:row.indicative_curve_value_micro;
    const fallback={num:holders?selected?.reference_change_num??null:row.reference_change_num,den:holders?selected?.reference_change_den_micro??null:row.reference_change_den_micro,available};
    const reasons=(holders?selected?.unknown_reasons:row.indicative_unknown_reasons)?.join(', ')||(terminal?'terminal_lifecycle':undefined);
    const valueText=result!==null?compactUsdc(result.value):available?compactUsdc(estimate):'—';
    const value=<td data-label={valueLabel} className="num dt-main" title={result!==null?valueTitle:available?'Indicative curve value':'Unavailable'}>{valueText}</td>;
    const trader=<td data-label="Trader" className="dt-who"><AnalyticsWallet wallet={row.wallet} names={names} peers={wallets} you={you} short/></td>;
    if(holders)return <tr key={row.wallet} className={you?'is-you':undefined} data-settled={result===null?undefined:kind??undefined}>
     <td data-label="#" className="dt-rank">{offset+index+1}</td>{trader}
     <td data-label="Tokens" className="num dt-sh" data-unit={row.availability==='available'&&selected?.shares_q64?'tokens':undefined} title={exactTokens(selected?.shares_q64)}>{row.availability==='available'?compactShares(selected?.shares_q64??null):'—'}</td>
     {value}{roiCell(result,fallback,reasons)}
    </tr>;
    const held=row.outcomes.filter(item=>item.shares_q64!==null&&BigInt(item.shares_q64)>0n).map(item=>`${outcomes.find(o=>String(o.index)===item.outcome_id)?.label??'Outcome unavailable'} ${compactShares(item.shares_q64)}`).join(' · ');
    return <tr key={row.wallet} className={you?'is-you':undefined} data-settled={result===null?undefined:kind??undefined}>{trader}
     <td data-label="Held" className="dt-held">{row.availability==='available'?(held?`${held} tokens`:'—'):'—'}</td>
     {outcomes.map(item=>{const position=row.outcomes.find(entry=>entry.outcome_id===String(item.index)),q=position?.shares_q64??null;
      return <td key={item.index} data-label={`${item.label} tokens`} className="num dt-osh" title={exactTokens(q)}>{row.availability!=='available'||q===null||BigInt(q)===0n?'—':compactShares(q)}</td>;})}
     <td data-label="Entry" className="num dt-entry">{row.availability==='available'?compactUsdc(row.gross_micro):'—'}</td>
     {value}{roiCell(result,fallback,reasons)}
    </tr>;
   })}</tbody></table></div>}/>}
  {positions.length>0&&tableSettled===null&&!marketTerminal&&<p className="dt-foot dt-foot-model">{MODEL_VALUE_NOTE}</p>}
 </section>;
}
/** Native order and exact per-outcome/whole bases are preserved, never averaged here. */
export function MarketActivity({collection,view,outcomes,outcome=0,names,wallet=null,terminal:marketTerminal=false,compact=false,paged=false,settled=null,winner=null,payoutPerShareQ64=null}:MarketActivityProps) {
 const issue=collectionIssue(collection,view);
 if(issue==='missing'||!collection)return <DataState kind="unknown">Market {VIEW_NAMES[view]} are unavailable. Refresh the market.</DataState>;
 if(issue==='identity')return <DataState kind="unknown">Market data identity changed. Refresh the market.</DataState>;
 const rows=collection.rows,wallets=rows.flatMap(row=>'wallet' in row?[row.wallet]:'authority' in row&&row.authority?[row.authority]:[]);
 if(view==='activity'&&collection.page.schema_version===2)return <section className="market-activity" aria-label="Market activity"><AnalyticsAsOf collection={collection}/>{(()=>{const events=rows.filter(isOutcomeActivity);return events.length===0?<OutcomeActivity rows={events} outcomes={outcomes} names={names} wallet={wallet}/>:<Paged items={events} compact={false} paged={paged} columns={false} render={list=><OutcomeActivity rows={list} outcomes={outcomes} names={names} wallet={wallet}/>}/>;})()}</section>;
 // MODEL replay only (evidence 'model', v1 fixture rows): the DS3.5 compact tables.
 if(compact)return <CompactMarketActivity collection={collection} view={view} outcomes={outcomes} outcome={outcome} names={names} wallet={wallet} terminal={marketTerminal} settled={settled} winner={winner} payoutPerShareQ64={payoutPerShareQ64} wallets={wallets}/>;
 if(view==='activity') {
  const events=rows.filter((row):row is AnalyticsActivityRow=>row.kind==='activity');
  return <section className="market-activity" aria-label="Market activity"><AnalyticsAsOf collection={collection}/>{events.length===0?<DataState kind="empty">No verified market activity in this snapshot.</DataState>:<Paged items={events} compact={compact} paged={paged} columns render={list=><div className="dt-wrap"><table className="dt dt-activity"><caption className="ui-visually-hidden">Activity · finalized events</caption><thead><tr><th scope="col" className="dt-time">Time UTC</th><th scope="col" className="dt-who">Trader</th><th scope="col" className="dt-act">Action</th><th scope="col" className="num dt-main">Amount USDC</th><th scope="col" className="num">Tokens</th><th scope="col" className="num" title="Gross USDC per 1K tokens, incl. fee">Avg price</th></tr></thead><tbody>{list.map(row=>{
   const time=utcTime(row.block_time),price=averagePriceQ64(row.gross_micro,row.shares_q64),averageShown=q64Display(price,3),you=wallet!==null&&row.authority===wallet;
   return <tr key={`${causalKey(row)}:${row.event_kind}:${row.outcome_id??'market'}`} className={you?'is-you':undefined}>
    <td data-label="Time UTC" className="dt-time" title={`${time?time.iso:'Time unavailable'} · finalized slot ${row.causal_id.slot} · event ${causalKey(row)}`}>{time?time.time:`Slot ${row.causal_id.slot}`}</td>
    <td data-label="Trader" className="dt-who">{row.authority?<AnalyticsWallet wallet={row.authority} names={names} peers={wallets} you={you}/>:<span className="dt-muted">Market</span>}</td>
    <td data-label="Action" className="dt-act"><OutcomeTag id={row.outcome_id} outcomes={outcomes} action={row.event_kind}/>{row.availability==='unavailable'&&<small className="dt-reason">Unavailable: {row.unknown_reasons.join(', ')}</small>}</td>
    <td data-label="Amount USDC" className="num dt-main">{row.gross_micro===null?'—':amount(row.gross_micro)}</td>
    <td data-label="Tokens" className="num dt-sh" data-unit={row.shares_q64===null?undefined:'tokens'} title={exactShares(row.shares_q64)}>{row.shares_q64===null?'—':shares(row.shares_q64)}</td>
    <td data-label="Avg price" className="num" title={price===null?undefined:averageShown===null?'Average price unavailable · outside the displayable range':`${formatPriceQ64(price,6)} · gross incl. fee`}>{averageShown??'—'}</td>
   </tr>;})}</tbody></table></div>}/>}</section>;
 }
 const positions=rows as readonly AnalyticsPositionRow[],holders=view==='holders',settledNote=holders?HOLDERS_SETTLED_NOTE:SETTLED_NOTE,selectedLabel=outcomes.find(item=>item.index===outcome)?.label??'Outcome unavailable';
 // ROI only for RESOLVED (DECISIONS 2026-10-01, plan Decisions 2026-10-24 and 2026-11-11): Positions take the keeper's
 // entitlement and profit, Top Holders the native winnings per outcome; a VOID refund is shown as a refund and excluded from
 // ROI; an open position keeps the indicative change, never called ROI.
 const marketSettled:Settlement|null=settled==='resolved'||settled==='void'?settled:null;
 const tableSettled=marketSettled??(positions.some(row=>row.status==='void')?'void':positions.some(row=>row.status==='resolved')?'resolved':null);
 const valueHead=tableSettled==='resolved'?<th scope="col" className="num dt-main" title={settledNote}>Payout <span className="dt-est">USDC</span></th>:tableSettled==='void'?<th scope="col" className="num dt-main" title={VOID_NOTE}>Refund <span className="dt-est">USDC</span></th>:<th scope="col" className="num dt-main" title={INDICATIVE_NOTE}>Value <span className="dt-est">est. · USDC</span></th>;
 const changeHead=tableSettled===null?'Change':'ROI',valueCellLabel=tableSettled==='resolved'?'Payout':tableSettled==='void'?'Refund':'Value est.';
 return <section className="market-positions" aria-label={holders?'Top holders':'Positions'}><AnalyticsAsOf collection={collection}/>
  {positions.length===0?<DataState kind="empty">No verified positions in this snapshot.</DataState>:<Paged items={positions} compact={compact} paged={paged} columns={holders} render={(list,offset)=><div className="dt-wrap"><table className={`dt ${holders?'dt-holders':'dt-positions'}`}><caption className="ui-visually-hidden">{holders?`Top holders · ${selectedLabel}`:'Positions · whole wallet-market'}</caption>
   <thead><tr>{holders?<><th scope="col" className="dt-rank">#</th><th scope="col" className="dt-who">Trader</th><th scope="col" className="dt-oc">Outcome</th><th scope="col" className="num">Tokens</th>{valueHead}<th scope="col" className="num">{changeHead}</th></>:<><th scope="col" className="dt-who">Trader</th>{outcomes.map(item=><th scope="col" className="num" key={item.index}><OutcomeTag id={String(item.index)} outcomes={outcomes} unit="tokens"/></th>)}<th scope="col" className="num">Total entry <span className="dt-est">USDC</span></th>{valueHead}<th scope="col" className="num">{changeHead}</th></>}</tr></thead>
   <tbody>{list.map((row,index)=>{
    const selected=row.outcomes.find(item=>item.outcome_id===String(outcome)),terminal=marketTerminal||row.status==='resolved'||row.status==='void',you=wallet!==null&&row.wallet===wallet;
    const available=row.availability==='available'&&!terminal&&(holders?selected?.availability==='available':row.indicative_availability==='available');
    const value=holders?selected?.indicative_curve_value_micro??null:row.indicative_curve_value_micro,num=holders?selected?.reference_change_num??null:row.reference_change_num,den=holders?selected?.reference_change_den_micro??null:row.reference_change_den_micro;
    const rowReasons=(holders?selected?.unknown_reasons:row.indicative_unknown_reasons)?.join(', ');
    const reasons=rowReasons||(terminal?'terminal_lifecycle':rowReasons);
    // Settled rows: keeper accounting or per-outcome winnings (resolved), or the refund (void). A row the snapshot still shows
    // open or paused under a resolved market, an unknown winner or a missing native field stays unavailable.
    const kind=row.status==='void'||marketSettled==='void'?'void':row.status==='resolved'||marketSettled==='resolved'?'resolved':null;
    // VOID: only the native whole-wallet refund is shown; a per-outcome refund has no native field and is not estimated.
    const result=kind===null?null:kind==='void'?(holders||row.availability!=='available'||row.gross_micro===null||row.refund_micro===null?null:{value:BigInt(row.refund_micro),entry:BigInt(row.gross_micro)}):holders?settledOutcomeValue(row,selected,outcome,kind,winner):keeperSettledValue(row);
    const settledValue=kind===null?null:<td data-label={valueCellLabel} className="num dt-main" title={result===null?'Unavailable':kind==='void'?VOID_NOTE:settledNote}>{result===null?'Unavailable':amount(result.value.toString())}</td>;
    const change=kind==='void'?<td data-label={changeHead} className="num dt-chg"><span className="change-unavailable" title={VOID_NOTE}>Excluded</span><small className="dt-reason">VOID refund</small></td>
     :kind==='resolved'?<td data-label={changeHead} className="num dt-chg"><ReferenceChange numerator={result===null?null:'profit' in result?(result.profit===null?null:String(result.profit)):String(result.value-result.entry)} denominator={result===null?null:String(result.entry)} available={result!==null&&result.entry>0n&&(!('profit' in result)||result.profit!==null)}/></td>
     :<td data-label={changeHead} className="num dt-chg"><ReferenceChange numerator={num} denominator={den} available={available}/>{!available&&reasons&&<small className="dt-reason" title={reasons}>{reasons==='terminal_lifecycle'?'Market ended':reasons}</small>}</td>;
    const trader=<td data-label="Trader" className="dt-who"><AnalyticsWallet wallet={row.wallet} names={names} peers={wallets} you={you}/></td>;
    if(holders) {
     const price=selected?currentPrice(selected,terminal):'Unavailable';
     return <tr key={row.wallet} className={you?'is-you':undefined}>
      <td data-label="#" className="dt-rank">{offset+index+1}</td>{trader}
      <td data-label="Outcome" className="dt-oc"><OutcomeTag id={String(outcome)} outcomes={outcomes}/></td>
      <td data-label="Tokens" className="num dt-sh" data-unit={row.availability==='available'&&selected?.shares_q64?'tokens':undefined} title={exactShares(selected?.shares_q64)}>{row.availability==='available'?shares(selected?.shares_q64??null):'Unavailable'}</td>
      {settledValue??<td data-label={valueCellLabel} className="num dt-main" title={!available?'Indicative curve value unavailable':price==='Unavailable'?'Indicative curve value · curve price unavailable':`Indicative curve value · curve price ${price}`}>{available?amount(value):'Unavailable'}{available&&price!=='Unavailable'&&<><span className="ui-visually-hidden"> · curve price </span><span className="ui-visually-hidden">{price}</span></>}</td>}
      {change}
     </tr>;
    }
    const held=row.outcomes.filter(item=>item.shares_q64!==null&&BigInt(item.shares_q64)>0n).map(item=>`${outcomes.find(o=>String(o.index)===item.outcome_id)?.label??'Outcome unavailable'} ${shares(item.shares_q64)}`).join(' · ');
    return <tr key={row.wallet} className={you?'is-you':undefined}>{trader}
     <td data-label="Held" className="dt-held">{row.availability==='available'?(held?`${held} tokens`:'—'):'Unavailable'}</td>
     {outcomes.map(item=>{const position=row.outcomes.find(entry=>entry.outcome_id===String(item.index)),q=position?.shares_q64??null;
      return <td key={item.index} data-label={`${item.label} tokens`} className="num dt-osh" title={position?`${item.label} · ${currentPrice(position,terminal)}`:undefined}>{row.availability!=='available'?'Unavailable':q===null||BigInt(q)===0n?'—':shares(q)}</td>;})}
     <td data-label="Total entry" className="num dt-entry">{row.availability==='available'?amount(row.gross_micro):'Unavailable'}</td>
     {settledValue??<td data-label={valueCellLabel} className="num dt-main">{available?amount(value):'Unavailable'}</td>}
     {change}
    </tr>;
   })}</tbody></table></div>}/>}
  {positions.length>0&&<p className="dt-foot">{tableSettled===null?INDICATIVE_NOTE:tableSettled==='resolved'?settledNote:VOID_NOTE}</p>}
 </section>;
}

export type OutcomeActivityRow=Extract<AnalyticsRowV2,{kind:'successful_effects'|'failed_attempt'|'incomplete_evidence'}>;
export function isOutcomeActivity(row:AnalyticsRow|AnalyticsRowV2):row is OutcomeActivityRow {
 return row.kind==='successful_effects'||row.kind==='failed_attempt'||row.kind==='incomplete_evidence';
}
export function outcomeActors(row:OutcomeActivityRow):readonly string[]{
 if(row.kind==='successful_effects')return row.payload.kind==='event'?(row.payload.event.authority?[row.payload.event.authority]:[]):[row.payload.opening.requestor];
 return [...new Set([...row.requested_buys.map(buy=>buy.buyer),...(row.kind==='incomplete_evidence'?row.requested_openings.map(opening=>opening.requestor):[])])];
}
function outcomeMatchesMarket(row:OutcomeActivityRow,id:string|null,market:string|null,terms:string|null):boolean {
 const same=(value:{market_id:string|null;market:string|null})=>value.market_id===id&&value.market===market;
 if(row.kind==='successful_effects')return row.payload.kind==='event'?same(row.payload.event)&&row.payload.event.terms_hash===terms:same(row.payload.opening);
 const linked=[...row.requested_buys,...(row.kind==='incomplete_evidence'?row.requested_openings:[])];
 return linked.length>0&&linked.every(same);
}
export function outcomeMatchesWallet(row:OutcomeActivityRow,wallet:string):boolean {
 if(row.kind==='successful_effects'&&row.payload.kind==='event'){
  const event=row.payload.event;return ['Bought','Settled'].includes(event.event_kind)&&(event.authority===wallet||event.availability==='unavailable'&&event.authority===null);
 }
 const actors=outcomeActors(row);return actors.length>0&&actors.every(actor=>actor===wallet);
}
function solFee(value:string):string {
 const n=BigInt(value),whole=n/1_000_000_000n,fraction=(n%1_000_000_000n).toString().padStart(9,'0').replace(/0+$/,'');
 return whole.toString()+(fraction?'.'+fraction:'')+' SOL';
}
/** Receipt facts are read-only presentation. They never complete a local operation. */
export function OutcomeActivity({rows,outcomes=[],names,wallet=null,admitted=true,caption='Activity · transaction outcomes'}:{rows:readonly OutcomeActivityRow[];outcomes?:readonly Outcome[];names?:ReadonlyMap<string,string|null>;wallet?:string|null;admitted?:boolean;caption?:string}){
 if(rows.length===0)return <DataState kind="empty">No verified activity in this snapshot.</DataState>;
 const peers=[...new Set(rows.flatMap(outcomeActors))],shownFees=new Set<string>();
 return <div className="dt-wrap"><table className="dt dt-activity"><caption className="ui-visually-hidden">{caption}</caption><thead><tr><th scope="col" className="dt-time">Time UTC</th><th scope="col" className="dt-who">Actor</th><th scope="col" className="dt-act">Action</th><th scope="col" className="num dt-main">Amount USDC</th><th scope="col" className="num">Tokens</th><th scope="col" className="num" title="Gross USDC per 1K tokens, incl. fee">Avg price</th><th scope="col" className="num">Network fee</th></tr></thead><tbody>{rows.map(row=>{
  const payload=row.kind==='successful_effects'?row.payload:null,receipt=payload?.receipt??(row.kind!=='successful_effects'?row.receipt:null)!;
  const event=payload?.kind==='event'?payload.event:null,opening=payload?.kind==='eventless_opening'?payload.opening:null,actors=outcomeActors(row),time=utcTime(receipt.block_time);
  const outer=event?.causal_id.outer_index??opening?.outer_index??'0',inner=event?.causal_id.inner_ordinal??'0',key=[receipt.signature,receipt.slot,receipt.block_ordinal,outer,inner].join(':');
  const price=event&&admitted&&event.availability==='available'?averagePriceQ64(event.gross_micro,event.shares_q64):null;
  const feeAlreadyShown=shownFees.has(receipt.signature);shownFees.add(receipt.signature);
  return <tr key={key} data-outcome={row.kind}>
   <td data-label="Time UTC" className="dt-time" title={receipt.signature}>{time?time.time:'Slot '+receipt.slot}<small className="dt-reason">{receipt.finality==='finalized'?'Finalized':'Confirmed'}</small></td>
   <td data-label="Actor" className="dt-who">{actors.length?actors.map(actor=><AnalyticsWallet key={actor} wallet={actor} names={names} peers={peers} you={wallet===actor}/>):<span className="dt-muted">Market</span>}{opening&&<small className="dt-reason" title={opening.beneficiary}>Beneficiary {walletLabel(opening.beneficiary,null,peers)}</small>}</td>
   <td data-label="Action" className="dt-act">{event?<>{outcomes.length>0?<OutcomeTag id={event.outcome_id} outcomes={outcomes} action={event.event_kind}/>:<span>{event.event_kind}</span>}<a href={'/markets/'+event.market_id+(event.outcome_id===null?'':'?o='+event.outcome_id)}>Market {event.market_id.slice(-6)}{outcomes.length===0&&event.outcome_id!==null?' · Outcome '+event.outcome_id:''}</a></>:opening?<><span>{opening.opening_type==='position'?'Opened position':opening.opening_type==='referral_accrual'?'Opened referral accrual':'Opened referrer ledger'}</span>{opening.market_id&&<a href={'/markets/'+opening.market_id}>Market {opening.market_id.slice(-6)}</a>}</>:<><span>{row.kind==='failed_attempt'?'Transaction failed':'Evidence incomplete'}</span>{row.kind!=='successful_effects'&&row.requested_buys.map(buy=><small className="dt-reason" key={buy.outer_index}><a href={'/markets/'+buy.market_id+'?o='+buy.outcome_id}>Requested Buy · {buy.reached==='after_failure'?'not reached':buy.reached==='before_failure'||buy.reached==='at_failure'?'reached; transaction failed':'execution not proven'}</a></small>)}{row.kind==='incomplete_evidence'&&row.requested_openings.map(opening=><small className="dt-reason" key={'opening:'+opening.outer_index} title={opening.beneficiary}>Requested opening · Beneficiary {walletLabel(opening.beneficiary,null,peers)}</small>)}</>}{row.availability==='unavailable'&&<small className="dt-reason">Unavailable: {row.unknown_reasons.join(', ')}</small>}</td>
   <td data-label="Amount USDC" className="num dt-main">{event?.event_kind==='Bought'?amount(admitted&&event.availability==='available'?event.gross_micro:null):'—'}</td>
   <td data-label="Tokens" className="num dt-sh">{event?.event_kind==='Bought'?shares(admitted&&event.availability==='available'?event.shares_q64:null):'—'}</td>
   <td data-label="Avg price" className="num">{q64Display(price,3)??'—'}</td>
   <td data-label="Network fee" className="num">{feeAlreadyShown?'Included above':receipt.network_fee_lamports===null?'Network fee unavailable':solFee(receipt.network_fee_lamports)}<small className="dt-reason" title={receipt.fee_payer}>Fee payer {walletLabel(receipt.fee_payer,null,peers)}</small></td>
  </tr>;
 })}</tbody></table></div>;
}
