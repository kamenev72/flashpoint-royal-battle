/** DS3.3 profile leaderboard rail (desktop/04, left column). Owned by the FP-029 profile worker.
 * Pure view over the EXISTING leaderboard read (`loadSocialRanking` → FinancialCollection): no fetch, no route,
 * no re-ranking. Rank = position in the owner's ordered rows, shown only when the page is complete and available. */
import {useState,type ReactNode} from 'react';
import type {FinancialPeriod} from '@flashpoint/client';
import type {FinancialCollection} from '../api/social-queries';
import {Button} from '../components/ui/button';
import {formatUsdExact2,walletLabel} from '../display/format';

export type ProfileRailData=Readonly<{
 /** Rows of the existing leaderboard read, in the owner's order; the rail renders only for metric `profit`. */
 ranking:FinancialCollection;
 /** Period the ranking was read for (label only). */
 period:FinancialPeriod;
 /** Connected viewer's wallet, if any: its owner position becomes "Your rank". */
 viewer?:string|null;
 /** operator 2026-10-14 round 2 (MODEL only): fictional display names keyed by wallet. */
 names?:ReadonlyMap<string,string>;
}>;
const PERIOD:Record<FinancialPeriod,string>={'7d':'Last 7 days','all-time':'All time',match:'This match'};
const LIMIT=12;
function RailLink({path,navigate,className,current,children}:{path:string;navigate?:(path:string)=>void;className:string;current?:boolean;children:ReactNode}) {
 return <a href={path} className={className} aria-current={current?'page':undefined} onClick={event=>{if(navigate&&event.button===0&&!event.ctrlKey&&!event.metaKey&&!event.shiftKey&&!event.altKey){event.preventDefault();navigate(path);}}}>{children}</a>;
}
function profit(value:string|null,available:boolean):Readonly<{text:string;tone:string}> {
 if(!available||value===null||!/^-?\d+$/.test(value))return {text:'Unavailable',tone:'change-unavailable'};
 const amount=BigInt(value);
 return {text:formatUsdExact2(amount,true),tone:amount>0n?'change-positive':amount<0n?'change-negative':'change-neutral'};
}
function TrophyIcon(){return <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true" focusable="false"><path d="M8 21h8M12 17v4M7 4h10v5a5 5 0 01-10 0zM17 5h3v2a3 3 0 01-3 3M7 5H4v2a3 3 0 003 3"/></svg>;}
export function ProfileRail({data,current,navigate}:{data:ProfileRailData;current:string;navigate?:(path:string)=>void}) {
 const [collapsed,setCollapsed]=useState(false);
 const {ranking,period,viewer,names}=data;
 if(ranking.page.metric!=='profit')return null;
 const available=ranking.page.coverage.complete&&ranking.page.availability==='available';
 const ranked=available?ranking.rows.map((row,index)=>({row,rank:index+1})):[];
 const peers=ranked.map(entry=>entry.row.wallet);
 const me=viewer?ranked.find(entry=>entry.row.wallet===viewer)??null:null;
 if(collapsed)return <aside className="profile-rail" aria-label="Leaderboard" data-collapsed="true">
  <Button variant="ghost" className="profile-rail-mini" aria-label={me?`Expand leaderboard · your rank #${me.rank}`:'Expand leaderboard'} aria-expanded={false} onClick={()=>setCollapsed(false)}>
   <TrophyIcon/>{me&&<b className="profile-rail-big">#{me.rank}</b>}<span aria-hidden="true">»</span>
  </Button>
 </aside>;
 return <aside className="profile-rail" aria-label="Leaderboard" data-collapsed="false">
  <div className="profile-rail-head">
   <RailLink path="/leaderboard" navigate={navigate} className="profile-rail-title">Leaderboard</RailLink>
   <Button variant="icon" className="profile-rail-toggle" aria-label="Collapse leaderboard" aria-expanded={true} onClick={()=>setCollapsed(true)}><span aria-hidden="true">«</span></Button>
  </div>
  <p className="profile-rail-period">{PERIOD[period]} · Profit</p>
  {me&&(()=>{const value=profit(me.row.profit,me.row.availability==='available');return <RailLink path={`/profiles/${me.row.wallet}`} navigate={navigate} className="profile-rail-you" current={me.row.wallet===current}>
   <span className="profile-rail-avatar" aria-hidden="true">{walletLabel(me.row.wallet,names?.get(me.row.wallet)??null,peers).replace('…','').slice(0,1)}</span>
   <span className="profile-rail-you-who"><span className="profile-rail-micro">Your rank</span><span className="profile-rail-name">{walletLabel(me.row.wallet,names?.get(me.row.wallet)??null,peers)}</span></span>
   <span className="profile-rail-you-val"><b className="profile-rail-big">#{me.rank}</b><span className={value.tone}>{value.text}</span></span>
  </RailLink>;})()}
  {!available&&<p className="profile-rail-empty">Ranking unavailable</p>}
  {available&&ranked.length===0&&<p className="profile-rail-empty">No ranked wallets for this period</p>}
  {ranked.length>0&&<ol className="profile-rail-list">{ranked.slice(0,LIMIT).map(({row,rank})=>{const value=profit(row.profit,row.availability==='available'),label=walletLabel(row.wallet,names?.get(row.wallet)??null,peers);return <li key={row.wallet}>
   <RailLink path={`/profiles/${row.wallet}`} navigate={navigate} className={`profile-rail-row${row.wallet===viewer?' is-viewer':''}`} current={row.wallet===current}>
    <span className="profile-rail-rank">{rank}</span><span className="profile-rail-avatar" aria-hidden="true">{label.replace('…','').slice(0,1)}</span>
    <span className="profile-rail-name">{label}{row.wallet===viewer&&<span className="profile-rail-youtag">You</span>}</span>
    <span className={`profile-rail-value ${value.tone}`}>{value.text}</span>
   </RailLink></li>;})}</ol>}
  <RailLink path="/leaderboard" navigate={navigate} className="profile-rail-full">Full leaderboard <span aria-hidden="true">→</span></RailLink>
 </aside>;
}
