import {useId,type ReactNode} from 'react';
import type {MarketsProjection,NativeTermsInput} from '@flashpoint/client';
import {matchTeams,type MarketDisplay} from '../display/teams';
import {EnglandFlag,ArgentinaFlag,NeutralFlag} from '../display/flags';
import {MatchScoreboard} from './live-hub';
import {MatchClock,sourceMinute} from './match-clock';
import {MatchTimeline} from '../markets/match-timeline';
import {MatchMarkets} from '../markets/match-markets';
import type {MarketEconomics} from '../markets/market-economics';
import {HowItWorksSteps} from '../components/how-it-works';
import {Badge} from '../components/ui/badge';

const flags={EnglandFlag,ArgentinaFlag,NeutralFlag};
type Match=NonNullable<MarketsProjection['match']>;
export type HubFeed='live'|'archive'|'stale'|'unknown';

export type HubViewProps=Readonly<{
 projection:MarketsProjection|null;
 rows:readonly NativeTermsInput[];
 displays:ReadonlyMap<string,MarketDisplay>;
 /** Featured market (timeline anchor, first accordion card, open by default); defaults to the first row. */
 selectedId?:string|null;
 /** Verified on-chain economics per row (stored curve price p); rows without it show no prices. */
 economics?:(row:NativeTermsInput)=>MarketEconomics|null|undefined;
 /** Wallet state from the wallet owner: false → "connect" prompt; undefined (unknown) → neutral unavailable.
  * Verified positions for the connected wallet come from their read owner and are ignored without a wallet. */
 walletConnected?:boolean;
 positionsSlot?:ReactNode;
 positionsHref?:string;
 /** Verified sibling matches / schedule from a future read owner; honest empty states otherwise. */
 otherMatchesSlot?:ReactNode;
 upcomingSlot?:ReactNode;
}>;

/** LIVE needs the same proof as MatchClock plus non-archive history; the current DTO proves only local_archive. */
export function hubFeed(projection:MarketsProjection|null,match:Match|undefined,replay:boolean):HubFeed {
 const freshness=projection?.freshness??'unknown';
 if(freshness==='stale')return 'stale';
 if(replay||projection?.history_class==='local_archive')return 'archive';
 const playing=match?.period==='first_half'||match?.period==='second_half';
 const live=freshness==='fresh'&&projection?.finalized_current===true&&projection.source.healthy&&projection.source.reliability==='reliable'&&projection.source.error===null&&match?.healthy===true&&!match.var_active&&playing&&sourceMinute(match)!==null;
 return live?'live':'unknown';
}

/** DS3.3 DataState, compact form for the side column: mono state label, one reason line (role=status, never 0 or fake cards).
 * `unknown` when no read owner supplies the data; `empty` is reserved for a verified empty result from an owner. */
function SideState({kind,children}:{kind:'empty'|'unknown';children:ReactNode}){
 return <div className="hub-view-state" role="status" data-kind={kind}><span className="hub-view-state-label">{kind==='empty'?'Empty':'Unavailable'}</span><p className="hub-view-state-line">{children}</p></div>;
}

/** DS3.3 Live hub composition. Display only: App and its read owners keep data, admission and money. */
export function HubView({projection,rows,displays,selectedId=null,economics,walletConnected,positionsSlot,positionsHref,otherMatchesSlot,upcomingSlot}:HubViewProps){
 const ids=useId();
 const selected=rows.find(row=>row.market_id===selectedId)??rows[0];
 const display=(row:NativeTermsInput)=>displays.get(JSON.stringify([row.market_id,row.terms_hash,row.question_key,row.original_terms]));
 const source=selected?.original_terms??projection??{source_id:0,fixture_id:'0'};
 const teams=matchTeams(source);
 const verified=Boolean(selected&&display(selected)?.verified);
 const match=verified&&projection?.source_id===source.source_id&&projection?.fixture_id===source.fixture_id?projection.match:undefined;
 const feed=hubFeed(projection,match,teams.publicReplay);
 const archived=teams.publicReplay||projection?.history_class==='local_archive';
 return <section className="hub-view" aria-label="Live hub" data-feed={feed}>
  <div className="hub-view-grid">
   <div className="hub-view-main">
    <header className="hub-view-head">
     {/* Only a proven live feed may say "Live now"; archive/stale keep a neutral title plus their status badge. */}
     <h1>{feed==='live'?'Live now':'Latest match'}</h1>
     {/* One status badge (stale wins over archive); the scoreboard's single as-of line carries the details. */}
     {feed==='live'?<Badge status="live" className="hub-view-badge hub-view-badge--live"/>:<Badge className={`hub-view-badge hub-view-badge--${feed}`}>{feed==='stale'?'Stale':feed==='archive'?'Archive':'Freshness unknown'}</Badge>}
    </header>
   {/* FP-060: real routes carry no MODEL preview; the replay-goal strike stays a MODEL/catalog component. */}
   <section className="hub-view-match" aria-label="Featured match">
    <div className="hub-view-scoreboard">
     <svg className="hub-view-pitch" viewBox="0 0 1000 200" preserveAspectRatio="none" aria-hidden="true" focusable="false"><line x1="500" y1="0" x2="500" y2="200" vectorEffect="non-scaling-stroke"/><circle cx="500" cy="100" r="70" vectorEffect="non-scaling-stroke"/></svg>
     {teams.names.slice(0,2).map((name,index)=>{const Flag=flags[teams.flags[index]??'NeutralFlag'];return <div className={`hub-view-team hub-view-team--${index}`} key={index}><span className="hub-view-crest"><Flag aria-hidden="true"/></span><span className="hub-view-team-name">{name}</span></div>;})}
     <div className="hub-view-mid">
      <MatchScoreboard projection={projection} selected={selected} verified={verified} replay={teams.publicReplay} clock={<MatchClock match={match} freshness={projection?.freshness??'unknown'} finalized={projection?.finalized_current??false} ageMs={projection?.source_age_ms??null} replay={teams.publicReplay||projection?.history_class==='local_archive'}/>}/>
     </div>
    </div>
    <div className="hub-view-row-head">
     <h2 className="hub-view-label">Match timeline</h2>
    </div>
    <div className="hub-view-timeline"><MatchTimeline match={match} projection={projection} rows={rows} selected={selected} names={teams.names} display={display} title={null} archive={archived} linkSelected economics={economics} strike={null} stateLabel={false}/></div>
    <div className="hub-view-markets"><MatchMarkets projection={projection} rows={rows} display={display} selectedId={selected?.market_id??null} includeSelected names={teams.names} defaultOpenId={selected?.market_id??null} title="Markets in this match" economics={economics} archive={archived} strike={null}/></div>
   </section>
   </div>
   <aside className="hub-view-side" aria-label="More matches and your positions">
    <section className="hub-view-block" aria-labelledby={`${ids}-other`}>
     <div className="hub-view-block-head"><h2 id={`${ids}-other`}>Other matches</h2></div>
     {otherMatchesSlot??<SideState kind="unknown">Other matches are not available yet.</SideState>}
    </section>
    <section className="hub-view-block hub-view-positions" aria-labelledby={`${ids}-positions`}>
     <div className="hub-view-block-head"><h2 id={`${ids}-positions`}>Your open positions</h2>{walletConnected&&positionsHref&&<a className="hub-view-all" href={positionsHref}>All</a>}</div>
     {walletConnected===true&&positionsSlot?positionsSlot:walletConnected===false?<SideState kind="unknown">Connect wallet to see your positions.</SideState>:<SideState kind="unknown">Open positions are not available here yet.</SideState>}
    </section>
    <section className="hub-view-block" aria-labelledby={`${ids}-upcoming`}>
     <div className="hub-view-block-head"><h2 id={`${ids}-upcoming`}>Upcoming</h2></div>
     {upcomingSlot??<SideState kind="unknown">Upcoming matches are not available yet.</SideState>}
    </section>
   </aside>
  </div>
  <HowItWorksSteps/>
 </section>;
}
