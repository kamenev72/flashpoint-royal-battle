import {createContext,useContext} from 'react';
import type {MarketsProjection} from '@flashpoint/client';
import {minuteLabel} from '../display/format';
type Match=NonNullable<MarketsProjection['match']>;
export type MatchClockProps=Readonly<{match:Match|undefined;freshness:MarketsProjection['freshness'];finalized:boolean;ageMs:string|null;replay:boolean}>;
/** One source-owned minute formatter shared by the scoreboard and timeline. */
export function sourceMinute(match:Match|undefined):string|null {
 if(!match||(match.period!=='first_half'&&match.period!=='second_half'))return null;
 const minute=minuteLabel(match.clock_ms,match.period);return minute==='Unknown'?null:minute;
}
/** Set by MatchScoreboard: its single as-of line already states stale/freshness/source/age facts once. */
export const ScoreboardAsOfLine=createContext(false);
/** The projection currently proves minute observation, not a ticking seconds clock. */
export function MatchClock({match,freshness,finalized,ageMs,replay}:MatchClockProps){
 const inline=useContext(ScoreboardAsOfLine);
 const period=match?.period;
 const periodLabel=period==='first_half'?'1st half':period==='second_half'?'2nd half':period==='pre_match'?'Pre-match':period==='half_time'?'Half-time':period==='full_time'?'Full-time':'Period unavailable';
 const playing=period==='first_half'||period==='second_half';
 const observed=sourceMinute(match);
 const label=period==='half_time'||period==='full_time'?periodLabel:observed&&observed!=='Unknown'?observed:'Waiting for match clock';
 const live=!replay&&freshness==='fresh'&&finalized&&match?.healthy===true&&!match.var_active&&playing;
 const state=live?'live':match?.var_active?'paused':replay?'replay':freshness==='stale'?'stale':'off';
 // DS3.3: the plate reads `58′ 2ND HALF` (or `58′ REPLAY` for archive); other non-live qualifiers stay visible on their own line.
 return <div className="match-clock" role="group" aria-label="Match clock" data-state={state}>
  <span className="match-clock-plate"><i className="match-clock-dot" aria-hidden="true"/><strong className="match-clock-value" aria-label="Current minute">{label.endsWith('′')?<>{label.slice(0,-1)}<span className="match-clock-prime">′</span></>:label}</strong>
   {(playing||period==='pre_match')&&<span className="match-clock-period">{periodLabel}</span>}
   {live&&<span className="clock-live">LIVE</span>}{replay&&<span className="clock-replay">Replay</span>}{inline&&match?.var_active&&<span className="clock-paused">Paused · VAR</span>}
   {playing&&<span className="match-clock-precision ui-visually-hidden">{observed&&observed!=='Unknown'?'Observed minute':'Source clock unavailable'}</span>}</span>
  {!inline&&(match?.var_active||!match?.healthy||freshness!=='fresh'||ageMs===null||(playing&&!observed))&&<span className="match-clock-indicators">{match?.var_active&&<span className="clock-paused">Paused · VAR</span>}{!match?.healthy&&<span>Source unavailable</span>}{freshness==='stale'&&<span>Stale source</span>}{freshness==='unknown'&&<span>Freshness unknown</span>}{playing&&!observed&&<span aria-hidden="true">Source clock unavailable</span>}{ageMs===null&&<span className="match-clock-age">Source age unknown</span>}</span>}
 </div>;
}
