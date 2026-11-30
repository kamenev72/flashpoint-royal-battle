import {memo,useEffect,useState,type CSSProperties} from 'react';
import type {MarketsProjection} from '@flashpoint/client';
import {createLiveTimeSource,type LiveTimeSource} from './live-time-source';
import {minutePosition} from './match-timeline';
import {useTimeReading,type MatchTimeSource,type TimeReading} from './time-control';

/** Minute as the source states it: "45+2′" in first-half stoppage, whole minutes only, never seconds. */
export function readingMinuteText(reading:TimeReading):string|null {
 if(reading.minute===null)return null;
 if(reading.period==='half_time')return 'HT';
 if(reading.period==='full_time')return 'FT';
 const end=reading.period==='second_half'?90:45;
 return reading.minute>end&&(reading.period==='first_half'||reading.period==='second_half')?`${end}+${reading.minute-end}′`:`${reading.minute}′`;
}
/** One visible line: the minute, plus the reason it stands still when it does. */
export function readingText(reading:TimeReading):string {
 const minute=readingMinuteText(reading);
 if(minute===null)return reading.state==='stale'?'Stale source · match clock unavailable':'Waiting for match clock';
 if(reading.state==='stale')return `Stale · as of ${minute}`;
 if(reading.state==='unknown')return `Freshness unknown · as of ${minute}`;
 if(reading.state==='paused'&&reading.period!=='half_time')return `Paused · ${minute}`;
 return minute;
}
/**
 * Live match time on the scrubber axis, read-only: it takes a `MatchTimeSource`, which has no seek or play, and renders
 * no replay controls, no slider and no pointer handlers. The MODEL replay keeps `MatchScrubber`.
 */
export const LiveTimeBar=memo(function LiveTimeBar({source}:{source:MatchTimeSource}){
 const reading=useTimeReading(source),text=readingText(reading),minute=reading.minute;
 return <section className="ds35-scrub" aria-label="Match time" data-readonly="" data-state={reading.state} data-freshness={reading.freshness}>
  <div className="ds35-scrub-body"><div className="ds35-scrub-track"><div className="ds35-scrub-rail">
   <div className="ds35-scrub-base" aria-hidden="true"><span className="ds35-scrub-axis"/><span className="ds35-scrub-half"/><span className="ds35-scrub-tk" data-edge="start">KO</span><span className="ds35-scrub-tk" style={{left:'50%'}}>HT</span><span className="ds35-scrub-tk" data-edge="end">FT</span></div>
   {minute!==null&&<div className="ds35-scrub-carriage" style={{'--scr-x':minutePosition(minute).toFixed(3)} as CSSProperties}>
    <span className="ds35-scrub-line" aria-hidden="true"/>
    <span className="ds35-scrub-label" role="meter" aria-label="Match minute" aria-valuemin={0} aria-valuemax={90} aria-valuenow={Math.min(90,minute)} aria-valuetext={text}>{readingMinuteText(reading)}</span>
   </div>}
  </div></div></div>
  <p className="ds35-scrub-reason" aria-live="polite">{text}{reading.ageMs!==null&&reading.state==='stale'?` · source age ${BigInt(reading.ageMs)/1000n} s`:''}</p>
 </section>;
});
/**
 * One live time source per mounted owner, fed with the `/markets` projection it is given (pass `null` when the
 * projection is not bound to the shown fixture) and the time that projection was fetched. Unmount leaves no timer behind; it never seeks or plays.
 */
export function useLiveTimeSource(projection:MarketsProjection|null,receivedAtMs?:number):LiveTimeSource {
 const [source]=useState(()=>createLiveTimeSource());
 // `receivedAtMs` (the query's fetch time) re-feeds an unchanged, structurally shared projection on every poll and keeps a
 // cached projection's real age; cleanup forgets the observation (and its timer) so a StrictMode remount still reads.
 useEffect(()=>{source.update(projection,receivedAtMs);},[source,projection,receivedAtMs]);
 useEffect(()=>()=>source.update(null),[source]);
 return source;
}
