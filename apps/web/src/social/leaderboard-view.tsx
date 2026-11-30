/** DS3.3 leaderboard presentation. Ranking order, money and ratios stay with the SDK-admitted owner rows. */
import {useEffect,useId,useMemo,useRef,useState,type KeyboardEvent,type MouseEvent,type ReactNode} from 'react';
import type {AnalyticsRow,FinancialMetric,FinancialPeriod,FinancialRow} from '@flashpoint/client';
import type {FinancialCollection} from '../api/social-queries';
import type {MarketAnalyticsCollection} from '../api/market-queries';
import {Button} from '../components/ui/button';
import {ToggleGroup,ToggleGroupItem} from '../components/ui/toggle-group';
import {ArrowRightIcon,ChevronDownIcon,CopyIcon,SearchIcon} from '../components/icons';
import {formatRatio,formatUsdExact2,shortAddress,walletLabel} from '../display/format';
import {socialAmounts} from '../display/social-format';
import {formatMultiple} from '../display/roi-display';
import {copy} from '../copy';
import type {SocialMarketLabel} from './social-view';

/** Showcase threshold for result multiples only (whole wallet-market entry ≥ 10 USDC). */
export const MULTIPLE_MIN_ENTRY_MICRO=10_000_000n;
const PERIODS=[['7d',copy.sevenDays],['all-time',copy.allTime],['match','This match']] as const;
const METRICS=[['profit','Profit','Payout minus entry'],['roi','ROI','Profit ÷ entry']] as const;
type ResultRow=Extract<AnalyticsRow,{kind:'result'}>;
export type LeaderboardProps=Readonly<{
 ranking:FinancialCollection|null;loading:boolean;error:boolean;
 period:FinancialPeriod;onPeriodChange:(period:FinancialPeriod)=>void;matchAvailable:boolean;
 metric:FinancialMetric;onMetricChange:(metric:FinancialMetric)=>void;onRefresh:()=>void;
 /** Authenticated wallet only; never inferred from a connected-but-unauthenticated signer. */
 viewer:string|null;
 /** Optional results(metric=multiple) collection from the market analytics owner; absent → honest unavailable. */
 multiples?:MarketAnalyticsCollection|null;
 link:(path:string)=>string;navigate?:(path:string)=>void;
 /** operator 2026-10-14 round 2 (MODEL only): fictional display names, market labels and local Follow toggles. */
 names?:ReadonlyMap<string,string>;marketLabel?:(marketId:string)=>SocialMarketLabel|null;follow?:boolean;
 /** operator 2026-10-14 round 3 (MODEL only): Volume is total traded volume (all buys), ROI above +100% reads as a
  * ×multiplier, and the 'This match' period is not offered. Absent in production (markup unchanged). */
 modelView?:Readonly<{volume:(wallet:string)=>string|null}>;
}>;
/** operator 2026-10-14 round 3 (MODEL only): ROI ≤ +100% → percent ("+96%"); ROI > +100% → multiplier 1 + ROI
 * ("×6.12" below 10×, "×12.5" from 10×); losses stay percent. Exact BigInt, half-up rounding; null → null. */
export function modelRoi(roi:Readonly<{numerator:string;denominator:string}>|null):string|null {
 if(roi===null)return null;let num:bigint,den:bigint;
 try{num=BigInt(roi.numerator);den=BigInt(roi.denominator);}catch{return null;}
 if(den<=0n)return null;
 const round=(value:bigint,scale:bigint)=>{const n=value*scale,q=n/den,r=n%den;return (r<0n?-r:r)*2n>=den?q+(n<0n?-1n:1n):q;};
 const dec=(value:bigint,places:number)=>{const s=(value<0n?-value:value).toString().padStart(places+1,'0');return places?`${s.slice(0,-places)}.${s.slice(-places)}`:s;};
 if(num>den){
  const total=num+den,two=round(total,100n);
  return two<1000n?`×${dec(two,2)}`:`×${dec(round(total,10n),1)}`;
 }
 const tenths=round(num,1000n);if(tenths===0n)return '0%';
 const text=dec(tenths,1).replace(/\.0$/,'');
 return `${tenths<0n?'−':'+'}${text}%`;
}
/** MODEL Follow is local presentation state only (no network); it survives route changes within the page. */
const followed=new Set<string>();
function FollowButton({wallet,label,mine,onChange}:{wallet:string;label:string;mine:boolean;onChange:()=>void}) {
 const on=followed.has(wallet);
 return <button type="button" className="lb-follow" aria-pressed={on} disabled={mine} aria-label={mine?'You cannot follow yourself':`${on?'Unfollow':'Follow'} ${label}`}
  onClick={()=>{if(on)followed.delete(wallet);else followed.add(wallet);onChange();}}>{on?'Following':'Follow'}</button>;
}

/** Exact USDC from atomic micro (never rounded, ≥ 2 decimals, U+2212 minus) via the shared display owner; unavailable is a dash, never 0. */
function money(value:string|null,signed=false):string {return value===null?'—':formatUsdExact2(BigInt(value),signed);}
/** MODEL volume column: whole dollars (the exact value stays in the profile). */
function wholeUsd(value:string|null):string {return value===null?'—':'$'+(BigInt(value)/1_000_000n).toLocaleString('en-US');}
/** Signed ROI for display: exact tenths via the shared owner, but a non-zero |ROI| < 0.1% is '+<0.1%' / '−<0.1%', never '+0%'. */
export function leaderboardRoi(row:FinancialRow,fallback:string):string {
 if(row.availability!=='available'||row.status==='void'||row.roi===null)return fallback;
 const numerator=BigInt(row.roi.numerator),denominator=BigInt(row.roi.denominator);
 if(denominator<=0n)return fallback;const absolute=numerator<0n?-numerator:numerator;
 return absolute!==0n&&absolute*1000n<denominator?`${numerator<0n?'\u2212':'+'}<0.1%`:fallback;
}
function tone(value:string|null):string {if(value===null)return '';const n=BigInt(value);return n>0n?'gain':n<0n?'loss':'';}
function initial(label:string):string {return label.replace(/^…/,'').charAt(0).toUpperCase();}
/** FP-060 step 6: the one multiple rule (`formatMultiple`, as ticket, position and P&L card); the exact ratio stays in the title. */
function multipleText(row:ResultRow):{text:string;exact:string} {
 const ratio=row.result_multiple!;return {text:formatMultiple(BigInt(ratio.numerator),BigInt(ratio.denominator)),exact:formatRatio(ratio)};
}
function periodLabel(period:string):string {return period==='7d'?copy.sevenDays:period==='all-time'?copy.allTime:period.startsWith('match:')?'This match':period;}
function samePeriod(data:string,selected:FinancialPeriod):boolean {return selected==='match'?data.startsWith('match:'):data===selected;}
/** Results rows qualify only when resolved, available and ≥ $10 whole entry; unavailable never becomes 0×. */
export function qualifyingMultiples(collection:MarketAnalyticsCollection|null|undefined):readonly ResultRow[]|null {
 if(!collection||collection.page.availability!=='available'||!collection.page.coverage.complete||collection.page.metric!=='multiple')return null;
 const rows=collection.rows.filter((row):row is ResultRow=>row.kind==='result'&&row.status==='resolved'&&row.availability==='available'&&row.result_multiple!==null&&row.gross_micro!==null&&BigInt(row.gross_micro)>=MULTIPLE_MIN_ENTRY_MICRO&&BigInt(row.result_multiple.denominator)>0n);
 return [...rows].sort((a,b)=>{
  const x=BigInt(a.result_multiple!.numerator)*BigInt(b.result_multiple!.denominator),y=BigInt(b.result_multiple!.numerator)*BigInt(a.result_multiple!.denominator);
  return x>y?-1:x<y?1:0;
 });
}

function SortIcon() {return <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true" focusable="false"><path d="M4 6h10M4 12h7M4 18h4M18 5v14M15 16l3 3 3-3"/></svg>;}
function Star({className}:{className:string}) {return <svg className={className} viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="M12 0 L14.6 9.4 L24 12 L14.6 14.6 L12 24 L9.4 14.6 L0 12 L9.4 9.4 Z" fill="currentColor"/></svg>;}

function ProfileLink({wallet,link,navigate,className,children,label}:{wallet:string;link:LeaderboardProps['link'];navigate?:LeaderboardProps['navigate'];className?:string;children:ReactNode;label?:string}) {
 const href=link(`/profiles/${wallet}`);
 return <a className={className} href={href} aria-label={label} onClick={e=>{if(navigate&&!e.ctrlKey&&!e.metaKey&&!e.shiftKey&&!e.altKey&&e.button===0){e.preventDefault();navigate(href);}}}>{children}</a>;
}

export function Leaderboard({ranking,loading,error,period,onPeriodChange,matchAvailable,metric,onMetricChange,onRefresh,viewer,multiples,link,navigate,names,marketLabel,follow,modelView}:LeaderboardProps) {
 // MODEL (FP-039 round 2–3) rows link the avatar and drop the expandable detail; production keeps main's detail row.
 const model=modelView!==undefined||follow===true;
 const periods=modelView?PERIODS.filter(([value])=>value!=='match'):PERIODS;
 const [,setFollowRevision]=useState(0),refollow=()=>setFollowRevision(value=>value+1);
 const [query,setQuery]=useState(''),[open,setOpen]=useState(false),[expanded,setExpanded]=useState<string|null>(null),[copied,setCopied]=useState('');
 const sortButton=useRef<HTMLButtonElement>(null),sortBox=useRef<HTMLDivElement>(null),panelId=useId(),mounted=useRef(true);
 useEffect(()=>{mounted.current=true;return ()=>{mounted.current=false;};},[]);
 useEffect(()=>{setExpanded(null);},[ranking]);
 useEffect(()=>{
  if(!open)return;
  const away=(event:PointerEvent)=>{if(!sortBox.current?.contains(event.target as Node))setOpen(false);};
  document.addEventListener('pointerdown',away);return ()=>document.removeEventListener('pointerdown',away);
 },[open]);
 const available=!!ranking&&ranking.page.coverage.complete&&ranking.page.availability==='available';
 const ranked=useMemo(()=>available?ranking!.rows.map((row,index)=>({row,rank:index+1})):[],[ranking,available]);
 const peers=useMemo(()=>ranked.map(entry=>entry.row.wallet),[ranked]);
 const needle=query.trim().toLowerCase();
 const shown=needle?ranked.filter(entry=>entry.row.wallet.toLowerCase().includes(needle)||walletLabel(entry.row.wallet,names?.get(entry.row.wallet)??null,peers).toLowerCase().includes(needle)):ranked;
 const openWallet=model?null:expanded;
 const me=viewer?ranked.find(entry=>entry.row.wallet===viewer)??null:null;
 const metricLabel=METRICS.find(([value])=>value===metric)![1];
 const cells=(row:FinancialRow)=>{
  const v=socialAmounts(row,true);
  const admitted=row.availability==='available';
  const roi=modelView&&admitted&&row.status!=='void'?modelRoi(row.roi)??v.roi:leaderboardRoi(row,v.roi);
  const volume=admitted?(modelView?wholeUsd(modelView.volume(row.wallet)):follow?wholeUsd(row.gross):money(row.gross)):v.gross;
  return {v,roi,profit:admitted?money(row.profit,true):v.profit,volume,payout:`${money(row.gross)} → ${money(row.entitlement)}`,voids:money(row.void_refunded_volume),tone:tone(row.profit)};
 };
 const metricValue=(row:FinancialRow)=>{const c=cells(row);return metric==='profit'?c.profit:c.roi;};
 function periodKeys(event:KeyboardEvent<HTMLDivElement>) {
  const order=periods.map(([value])=>value).filter(value=>value!=='match'||matchAvailable),at=order.indexOf(period as typeof order[number]);
  const next=event.key==='ArrowRight'?order[(at+1)%order.length]:event.key==='ArrowLeft'?order[(at-1+order.length)%order.length]:event.key==='Home'?order[0]:event.key==='End'?order.at(-1):undefined;
  if(next===undefined)return;event.preventDefault();onPeriodChange(next);const list=event.currentTarget;
  queueMicrotask(()=>(list.querySelector(`[role=tab]:nth-child(${PERIODS.findIndex(([value])=>value===next)+1})`) as HTMLElement|null)?.focus());
 }
 function choose(next:FinancialMetric) {setOpen(false);if(next!==metric)onMetricChange(next);queueMicrotask(()=>sortButton.current?.focus());}
 async function copyAddress(wallet:string) {
  try{if(!navigator.clipboard?.writeText)throw Error('Clipboard unavailable');await navigator.clipboard.writeText(wallet);if(mounted.current)setCopied(`Copied ${shortAddress(wallet)}`);}
  catch{if(mounted.current)setCopied('Copy unavailable. Open the profile to read the full address.');}
 }
 function rowClick(event:MouseEvent<HTMLTableRowElement>,wallet:string) {
  if(model||(event.target as Element).closest('a,button'))return;setExpanded(openWallet===wallet?null:wallet);
 }
 const who=(wallet:string,list:readonly string[])=>walletLabel(wallet,names?.get(wallet)??null,list);
 const top=ranked.length>=3?[ranked[1]!,ranked[0]!,ranked[2]!]:[];
 const mults=qualifyingMultiples(multiples);
 const multPeers=mults?.map(row=>row.wallet)??[];
 return <div className="lb">
  <div className="lb-grid">
   <div className="lb-main">
    <div className="lb-bar">
     <div className="lb-per" role="tablist" aria-label={copy.period} onKeyDown={periodKeys}>{periods.map(([value,label])=><button type="button" role="tab" className="lb-per-b" key={value} aria-selected={period===value} tabIndex={period===value?0:-1} disabled={value==='match'&&!matchAvailable} onClick={()=>onPeriodChange(value)}>{label}</button>)}</div>
     <label className="lb-search"><SearchIcon width="18" height="18"/><input type="search" placeholder="Search wallet" aria-label="Search traders by wallet" value={query} onChange={e=>setQuery(e.target.value)}/></label>
     <div className="lb-sort" ref={sortBox} onKeyDown={e=>{if(e.key==='Escape'&&open){e.stopPropagation();setOpen(false);sortButton.current?.focus();}}}>
      <button ref={sortButton} type="button" className="lb-sort-b" aria-label={`Rank by · ${metricLabel}`} aria-expanded={open} aria-controls={open?panelId:undefined} onClick={()=>setOpen(value=>!value)}><SortIcon/><span><span className="lb-m-hide">Rank by · </span>{metricLabel}</span></button>
      {open&&<div className="lb-pop" id={panelId} role="group" aria-label="Rank by">
       <span className="lb-pop-h" aria-hidden="true">Rank by</span>
       <ToggleGroup type="single" orientation="vertical" value={metric} aria-label={copy.rankingMetric} onValueChange={value=>choose(value as FinancialMetric)}>
        {METRICS.map(([value,label,hint])=><ToggleGroupItem key={value} value={value} className="lb-pop-o"><span className="lb-pop-t"><b>{label}</b><small>{hint}</small></span><i className="lb-radio" aria-hidden="true"/></ToggleGroupItem>)}
       </ToggleGroup>
      </div>}
     </div>
    </div>
    {loading&&<p role="status" className="lb-note">{copy.loadingSocial}</p>}
    {error&&<p role="alert">{copy.socialUnavailable}</p>}
    {ranking&&!available&&<p role="status" className="lb-note">{copy.rankingUnavailable}</p>}
    {top.length===3&&<section className="lb-podium" aria-label="Top three">
     {top.map(({row,rank})=>{const label=who(row.wallet,peers),c=cells(row);
      const card=<ProfileLink key={row.wallet} wallet={row.wallet} link={link} navigate={navigate} className={`lb-pod lb-pod-${rank}`}>
       {rank===1&&<><Star className="lb-star lb-star-a"/><Star className="lb-star lb-star-b"/></>}
       <span className="lb-pod-top"><span className="lb-pod-rank">#{rank}</span><span className="lb-av lb-av-l" aria-hidden="true">{initial(label)}</span></span>
       <span className="lb-pod-who">{label}{row.wallet===viewer&&<span className="lb-you-tag">You</span>}</span>
       <span className={`lb-pod-val ${c.tone}`}>{metricValue(row)}</span>
       <span className="lb-pod-sub">{metric==='profit'?`ROI ${c.roi}`:c.profit} · {c.v.markets} resolved</span>
      </ProfileLink>;
      return card;})}
    </section>}
    {ranking&&<div className="lb-list">
     <div className="lb-scroll"><table className="lb-table">
      <caption className="ui-visually-hidden">{copy.walletRanking}</caption>
      <thead><tr>
       <th scope="col" className="lb-c-rank">{copy.rank}</th><th scope="col" className="lb-c-who">Trader</th>
       <th scope="col" className={`lb-c-num${metric==='profit'?' lb-on':' lb-hide-m'}`} aria-sort={metric==='profit'?'descending':undefined}>Profit</th>
       <th scope="col" className={`lb-c-num${metric==='roi'?' lb-on':' lb-hide-m'}`} aria-sort={metric==='roi'?'descending':undefined}>{copy.roi}</th>
       <th scope="col" className="lb-c-num lb-hide-m">Resolved</th><th scope="col" className="lb-c-num lb-hide-m">Volume</th>
       {model?follow&&<th scope="col" className="lb-c-x lb-c-xf"><span className="ui-visually-hidden">Follow</span></th>:<th scope="col" className="lb-c-x"><span className="ui-visually-hidden">Details</span></th>}
      </tr></thead>
      <tbody>{shown.map(({row,rank})=>{
       const label=who(row.wallet,peers),c=cells(row),isOpen=openWallet===row.wallet,mine=row.wallet===viewer,detail=`lb-x-${rank}`;
       return [<tr key={row.wallet} className={`lb-row${mine?' lb-me':''}${isOpen?' lb-open':''}`} onClick={model?undefined:e=>rowClick(e,row.wallet)}>
        <td className="lb-c-rank lb-rank">{rank}</td>
        <th scope="row" className="lb-c-who"><span className="lb-who">
         {model?<ProfileLink wallet={row.wallet} link={link} navigate={navigate} className="lb-av" label={`Open profile ${label}`}><span aria-hidden="true">{initial(label)}</span></ProfileLink>:<span className="lb-av" aria-hidden="true">{initial(label)}</span>}
         <span className="lb-who-t"><span className="lb-who-n"><ProfileLink wallet={row.wallet} link={link} navigate={navigate} className="lb-name">{label}</ProfileLink>{mine&&<span className="lb-you-tag">You</span>}
          <Button variant="icon" className="lb-copy" aria-label={`Copy full address ${row.wallet}`} onClick={()=>void copyAddress(row.wallet)}><CopyIcon width="14" height="14"/></Button></span>
          <span className="lb-addr-s">{shortAddress(row.wallet)}</span></span>
        </span></th>
        <td className={`lb-c-num ${c.tone}${metric==='profit'?' lb-on':' lb-hide-m lb-meta'}`}><span className="lb-unit">Profit </span>{c.profit}</td>
        <td className={`lb-c-num ${c.tone}${metric==='roi'?' lb-on':' lb-hide-m lb-meta'}`} title={c.v.exact.roi}><span className="lb-unit">ROI </span>{c.roi}</td>
        <td className="lb-c-num lb-hide-m lb-meta">{c.v.markets}<span className="lb-unit"> resolved</span></td>
        <td className="lb-c-num lb-hide-m lb-meta"><span className="lb-unit">Vol </span>{c.volume}</td>
        {model?follow&&<td className="lb-c-x lb-c-xf"><FollowButton wallet={row.wallet} label={label} mine={mine} onChange={refollow}/></td>:<td className="lb-c-x"><Button variant="icon" className="lb-chev" aria-label={`Details for ${label}`} aria-expanded={isOpen} aria-controls={isOpen?detail:undefined} onClick={()=>setExpanded(isOpen?null:row.wallet)}><ChevronDownIcon width="18" height="18"/></Button></td>}
       </tr>,isOpen&&<tr key={row.wallet+':x'} className={`lb-x${mine?' lb-me':''}`}><td colSpan={7}><div className="lb-x-in" id={detail}>
        <div className="lb-box lb-only-m"><span>{metric==='profit'?copy.roi:'Profit'}</span><b className={c.tone}>{metric==='profit'?c.roi:c.profit}</b></div>
        <div className="lb-box lb-only-m"><span>Volume</span><b>{c.volume}</b></div>
        <div className="lb-box lb-only-m"><span>Resolved</span><b>{c.v.markets}</b></div>
        <div className="lb-box lb-box-wide"><span>Entry → payout</span><b>{c.payout}</b></div>
        <div className="lb-box"><span>VOID refunds · excluded from ROI</span><b>{c.voids}</b></div>
        <Button variant="quiet" className="lb-copy-m lb-only-m" aria-label={`Copy full address ${row.wallet}`} onClick={()=>void copyAddress(row.wallet)}><CopyIcon width="14" height="14"/>Copy address</Button>
        <ProfileLink wallet={row.wallet} link={link} navigate={navigate} className="lb-box lb-lnk" label={`Open profile ${label}`}><span>Profile</span><b>Open <ArrowRightIcon width="14" height="14"/></b></ProfileLink>
       </div></td></tr>];})}</tbody>
     </table></div>
     {available&&shown.length===0&&<p className="lb-empty">{needle?`No trader matches “${query.trim()}”`:'Nobody ranked in this period yet'}</p>}
     {me&&<div className="lb-you" role="group" aria-label="Your position in this ranking">
      <span className="lb-rank">#{me.rank}</span>
      {model?<span className="lb-who"><ProfileLink wallet={me.row.wallet} link={link} navigate={navigate} className="lb-av" label={`Open profile ${who(me.row.wallet,peers)}`}><span aria-hidden="true">{initial(who(me.row.wallet,peers))}</span></ProfileLink><span className="lb-who-t"><span className="lb-who-n"><ProfileLink wallet={me.row.wallet} link={link} navigate={navigate} className="lb-name">{who(me.row.wallet,peers)}</ProfileLink><span className="lb-you-tag">You</span></span><span className="lb-addr-s">{shortAddress(me.row.wallet)}</span></span></span>
      :<span className="lb-who"><span className="lb-av" aria-hidden="true">{initial(who(me.row.wallet,peers))}</span><span className="lb-who-t"><span className="lb-who-n"><span className="lb-name">{who(me.row.wallet,peers)}</span><span className="lb-you-tag">You</span></span><span className="lb-addr-s">{shortAddress(me.row.wallet)}</span></span></span>}
      <span className={`lb-you-v ${cells(me.row).tone}`}>{metricValue(me.row)}</span>
      <span className="lb-you-s">of {ranked.length}</span>
     </div>}
    </div>}
   </div>
   <aside className="lb-side" aria-label="Biggest multiples">
    <div className="lb-side-h"><h2>Biggest multiples</h2>{mults&&multiples&&<span className="lb-side-per" aria-label={`Period: ${periodLabel(multiples.page.period)}`}>{periodLabel(multiples.page.period)}</span>}</div>
    <p className="lb-side-rule">Payout ÷ entry · min. $10{mults&&multiples&&!samePeriod(multiples.page.period,period)&&<><br/><span className="lb-side-note">{periodLabel(multiples.page.period)} · not filtered by the period above</span></>}</p>
    {mults===null?<p className="lb-side-empty">Unavailable · no verified multiples ranking for this view</p>:mults.length===0?<p className="lb-side-empty">No qualifying wins yet</p>:
     <ol className="lb-mults">{mults.slice(0,7).map((row,index)=>{const label=who(row.wallet,multPeers),m=multipleText(row),mine=row.wallet===viewer;
      return <li key={`${row.wallet}:${row.market}`} className={mine?'lb-me':undefined}>
       <ProfileLink wallet={row.wallet} link={link} navigate={navigate} className="lb-mrow">
        <span className="lb-rank">{index+1}</span>
        <span className="lb-mrow-t"><span className="lb-who-n"><span className="lb-av lb-av-s" aria-hidden="true">{initial(label)}</span><span className="lb-name">{label}</span>{mine&&<span className="lb-you-tag">You</span>}</span>
         <span className="lb-mq">{(()=>{const known=marketLabel?.(row.market_id),held=row.outcomes[0]?.outcome_id;return known?`${known.question}${held!==undefined&&known.outcomes[Number(held)]?` · ${known.outcomes[Number(held)]}`:''}`:`Market ${row.market_id.slice(-6)}`;})()}</span>
         <span className="lb-mline">{money(row.gross_micro)} → <b>{money(row.entitlement_micro)}</b></span></span>
        <span className="lb-mx" title={m.exact}>{m.text}</span>
       </ProfileLink>
      </li>;})}</ol>}
   </aside>
  </div>
  {ranking&&<p className="lb-foot">{copy.rankingBasis}{ranking.page.excluded_wallets!=='0'&&<span> {copy.excludedWallets} {ranking.page.excluded_wallets}</span>} <button type="button" className="lb-refresh" onClick={onRefresh}>{copy.refresh}</button></p>}
  <span className="ui-visually-hidden" aria-live="polite">{copied}</span>
 </div>;
}
