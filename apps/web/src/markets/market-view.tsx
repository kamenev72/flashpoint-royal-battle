import {copy} from '../copy';
import type { ReactNode } from 'react';
import { DataState } from '../components/data-state';
import { MoneyValue } from '../components/money-value';
export type MarketPresentation = Readonly<{
  id:string;question:string;participants:readonly [string,string];score:readonly [number,number]|null;
  period:string;rules:string;outcomes:readonly Readonly<{index:number;label:string}>[];status:string;
  sourceLabel:string;asOf:string;termsKnown:boolean;freshness:'fresh'|'stale'|'unknown';admissionReason:string|null;
}>;
export type MarketViewProps = Readonly<{model:MarketPresentation;children?:ReactNode}>;
/** Rendering only: admission and immutable terms are owned by the model. */
export function MarketView({model,children}:MarketViewProps) {
  return <article className="market-view" aria-labelledby={`question-${model.id}`}>
    <div className="market-body"><section className="market-context">
      <header className="market-heading"><span>{model.period}</span><strong className="market-status" aria-label={copy.admission}>{model.status}</strong></header>
      <h1 id={`question-${model.id}`}>{model.question}</h1>
      {model.freshness !== 'fresh' && <DataState kind={model.freshness}>{model.freshness === 'stale' ? copy.staleData : copy.freshnessUnknown}</DataState>}
      {!model.termsKnown && <DataState kind="unknown">{copy.termsUnknown}</DataState>}
      <p className="score-label">{copy.openingScore}</p>
      <div className="scoreboard"><span>{model.participants[0]}</span><strong aria-label={copy.openingScore}>{model.score === null ? copy.scoreUnknown : `${model.score[0]} : ${model.score[1]}`}</strong><span>{model.participants[1]}</span></div>
      <div className="market-source"><p>{copy.source}: <span>{model.sourceLabel}</span></p><time>{model.asOf}</time></div>
      <p className="ticket-hint">{copy.sharePrice}: <MoneyValue label={copy.sharePrice} amount={null} unit="USDC"/></p>
      {model.admissionReason !== null && <div className="admission-explanation"><DataState kind="unknown">{model.admissionReason}</DataState><button type="button" disabled>{copy.purchaseUnavailable}</button></div>}
    </section><div className="purchase-slot">{children}</div></div>      <details className="market-details"><summary>{copy.rulesAndDetails}</summary><dl className="market-provenance"><dt>{copy.rules}</dt><dd>{model.rules}</dd><dt>{copy.marketId}</dt><dd>{model.id}</dd></dl>
      <ol className="market-outcomes" aria-label={copy.outcomes}>{model.outcomes.map(outcome=><li key={outcome.index} data-outcome-index={outcome.index} data-testid="outcome-label">{outcome.label}</li>)}</ol></details>

  </article>;
}

import {useCallback,useMemo,useState} from 'react';
import type {MarketAnalyticsData} from '../api/market-queries';
import {MarketChart,matchCutoffSecond,type ChartOverlays,type MatchAxis} from './market-chart';
import {MarketTools,defaultChartSettings,type ChartSettings} from './market-tools';
import {tickOffsetSeconds,useTimeSelector,type MatchTimeControl,type TimeSnapshot,type TimeAt} from './time-control';
type AnalyticsOutcome=Readonly<{index:number;label:string}>;
export type ChartTimeline=Pick<MatchTimeControl,'subscribe'|'getSnapshot'|'kickoffUnix'|'playbackStepMs'>&Readonly<{marketWindow:(marketId:string)=>Readonly<{fromMinute:number;toMinute:number;closedAt?:TimeAt|null}>|null}>;
export type MarketAnalyticsChartProps=Readonly<{data:MarketAnalyticsData|null;marketId:string|null;termsHash:string|null;outcomes:readonly AnalyticsOutcome[];wallet?:string|null;outcome:number;archive?:boolean;timeline?:ChartTimeline;emptyLabel?:string;overlays?:ChartOverlays}>;
const playbackSelection=(snapshot:TimeSnapshot)=>snapshot.playing&&!snapshot.dragging&&!snapshot.held?snapshot.speed:0;
// MODEL sub-minute ticks (operator 2026-10-25) move the cut-off within the committed minute; drag frames stay on whole stops.
const cutoffSelection=(snapshot:TimeSnapshot)=>matchCutoffSecond(snapshot.minute,snapshot.sub)+(snapshot.dragging?0:tickOffsetSeconds(snapshot.tick));
/** Separate read-only slot; time mode adds no access to purchase state. */
export function MarketAnalyticsChart({data,marketId,termsHash,outcomes,wallet=null,outcome,archive=false,timeline,emptyLabel,overlays}:MarketAnalyticsChartProps) {
 const ids=outcomes.map(item=>item.index).join(','),settingsKey=`${marketId}|${ids}`;
 const defaults=useMemo(()=>defaultChartSettings(outcomes.map(item=>item.index)),[settingsKey]);
 const [stored,setStored]=useState<Readonly<{key:string;settings:ChartSettings}>|null>(null);
 const settings=stored?.key===settingsKey?stored.settings:defaults;
 const onSettings=useCallback((next:ChartSettings)=>setStored({key:settingsKey,settings:next}),[settingsKey]);
 const cutoffSecond=useTimeSelector(timeline,cutoffSelection,NaN),window=timeline&&marketId!==null?timeline.marketWindow(marketId):null;
 const playback=useTimeSelector(timeline?.playbackStepMs?timeline:undefined,playbackSelection,0),replayDuration=playback===1||playback===4?timeline?.playbackStepMs?.[playback]??0:0;
 const closedSecond=window?.closedAt?matchCutoffSecond(window.closedAt.minute,window.closedAt.sub):undefined;
 const axis=useMemo<MatchAxis|undefined>(()=>timeline?{evidence:'model',kickoffUnix:timeline.kickoffUnix,fromMinute:window?.fromMinute??NaN,toMinute:window?.toMinute??NaN,cutoffSecond,closedSecond}:undefined,[timeline,window?.fromMinute,window?.toMinute,cutoffSecond,closedSecond]);
 // Share/save remain in the question row. Terminal data labels prices as last verified.
 const terminal=[data?.profits,data?.multiples].some(collection=>collection?.rows.some(row=>row.kind==='result'&&row.market_id===marketId&&(row.status==='resolved'||row.status==='void'))??false);
 const genesis=data?.history.page.binding.genesis??'',program=data?.history.page.binding.program??'';
 const tools=useMemo(()=>marketId===null?null:<MarketTools marketId={marketId} outcome={outcome} genesis={genesis} program={program} outcomes={outcomes} walletConnected={wallet!==null} settings={settings} onSettings={onSettings} shareActions={false}/>,[marketId,outcome,genesis,program,outcomes,wallet,settings,onSettings]);
 return <div className="market-analytics-chart"><MarketChart history={marketId===null?null:data?.history??null} positions={data?.positions??null} marketId={marketId??''} termsHash={termsHash??''} outcomes={outcomes} wallet={wallet} settings={settings} selectedOutcome={outcome} tools={tools} archive={archive||terminal} matchAxis={axis} replayDuration={replayDuration} pendingLabel={marketId===null?emptyLabel:undefined} overlays={timeline?overlays:undefined}/></div>;
}
export {MarketAnalyticsTabs} from './market-tabs';
