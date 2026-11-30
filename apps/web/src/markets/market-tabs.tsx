import {useEffect,useState} from 'react';
import type {MarketAnalyticsCollection,MarketAnalyticsData} from '../api/market-queries';
import {MarketActivity,collectionIssue,derivedWinner,holderCurvePrice,type MarketActivityProps} from './market-activity';
import {MarketResults} from './market-results';
import {MarketComments} from './market-comments';
import {Tabs,TabsList,TabsTrigger,TabsContent,TabsCount} from '../components/ui/tabs';
import {ToggleGroup,ToggleGroupItem} from '../components/ui/toggle-group';
import {outcomeRole} from './market-model';
import {behind,useTimeSelector} from './time-control';
import type {TicketTimeSource} from '../purchases/model-ticket';
type AnalyticsOutcome=Readonly<{index:number;label:string}>;
/** Counter only from a complete, identity-checked snapshot total; anything else draws no number. */
export function verifiedCount(collection:MarketAnalyticsCollection|null|undefined,view:MarketActivityProps['view']):string|null {
 if(!collection||collectionIssue(collection,view)!==null)return null;
 const page=collection.page,total=page.total_rows;
 if(page.availability!=='available'||!page.coverage.complete||!/^(0|[1-9]\d{0,14})$/.test(total)||collection.rows.length>Number(total))return null;
 return Number(total).toLocaleString('en-US');
}
/** `winningOutcome` (optional, MODEL): settled winner index from the caller; otherwise the verified label, then native winnings, decide it.
 *  `decided` (optional, MODEL): answer known before settlement (pool frozen) — app.tsx passes `modelSettleOverlay(modelAnswer,chain,terms)`. */
export function MarketAnalyticsTabs({data,outcomes,outcome,status,winningOutcomeLabel=null,winningOutcome=null,decided=null,wallet=null,evidence,timeSource}:{winningOutcomeLabel?:string|null;winningOutcome?:number|null;decided?:Readonly<{winner:number;payoutPerShareQ64:bigint}>|null;data:MarketAnalyticsData|null;outcomes:readonly AnalyticsOutcome[];outcome:number;status:string;wallet?:string|null;evidence?:'model';timeSource?:TicketTimeSource}) {
 const timeBehind=useTimeSelector(timeSource,behind,false),compact=evidence==='model',firstTab='positions';
 // operator 2026-10-14 round 2: MODEL opens on Positions (first tab); FP-060 step 4: the DS3.5 order on real data too.
 const [holderOutcome,setHolderOutcome]=useState(outcome),[tab,setTab]=useState(firstTab),market=data?.history.page.binding.market_id??null;
 useEffect(()=>{setHolderOutcome(outcome);setTab(firstTab);},[market,outcome,firstTab]);
 const holders=data?.holdersByOutcome.get(holderOutcome)??null,terminal=['resolved','void'].includes(status.toLowerCase());
 const curvePrice=holderCurvePrice(holders,holderOutcome,terminal),holderLabel=outcomes.find(item=>item.index===holderOutcome)?.label??'Outcome unavailable';
 const counts={holders:verifiedCount(holders,'holders'),positions:verifiedCount(data?.positions,'positions'),activity:verifiedCount(data?.activity,'activity')};
 // Real data settles only on RESOLVED/VOID; 'decided' (answer known, pool frozen) is MODEL only.
 const lower=status.toLowerCase(),settled=lower==='resolved'?'resolved':lower==='void'?'void':compact&&decided?'decided':null;
 const winner=settled==='decided'?decided!.winner:settled!=='resolved'?null:winningOutcome??outcomes.find(item=>item.label===winningOutcomeLabel)?.index??derivedWinner(data?.positions);
 const pps=settled==='decided'?decided!.payoutPerShareQ64:null;
 if(timeBehind)return <div className="market-data"><p>Release to update</p></div>;
 return <div className="market-data"><Tabs value={tab} onValueChange={setTab}>
  <div className="market-data-bar"><TabsList aria-label="Market data"><TabsTrigger value="positions">Positions<TabsCount value={counts.positions}/></TabsTrigger><TabsTrigger value="holders">Top Holders<TabsCount value={counts.holders}/></TabsTrigger><TabsTrigger value="activity">Activity<TabsCount value={counts.activity}/></TabsTrigger><TabsTrigger value="comments">Comments</TabsTrigger></TabsList>
   {compact&&tab!=='holders'&&<div className="market-data-tools"><p className="market-model-note">MODEL traders</p></div>}
   {tab==='holders'&&<div className="market-holder-tools">{compact&&<p className="market-model-note">MODEL traders</p>}<p className="market-holder-price" title={curvePrice===null?'Curve price unavailable':`Stored curve price for ${holderLabel}; not a probability or a buy quote`}><span className="market-holder-price-label">Curve price</span> <span className="market-holder-price-value">{curvePrice??'—'}</span></p>
   {outcomes.length>1&&<ToggleGroup type="single" className="market-holder-outcomes" aria-label="Holders of outcome" value={String(holderOutcome)} onValueChange={value=>{if(value!=='')setHolderOutcome(Number(value));}}>{outcomes.map(item=><ToggleGroupItem key={item.index} value={String(item.index)} data-outcome-role={outcomeRole(item.index,outcomes)} aria-label={`${item.label} holders`}>{item.label}</ToggleGroupItem>)}</ToggleGroup>}</div>}
  </div>
  <TabsContent value="holders"><MarketActivity collection={holders} view="holders" outcome={holderOutcome} outcomes={outcomes} names={data?.names} wallet={wallet} terminal={terminal} compact={compact} paged={!compact} settled={settled} winner={winner} payoutPerShareQ64={pps}/></TabsContent>
  <TabsContent value="positions"><MarketActivity collection={data?.positions??null} view="positions" outcomes={outcomes} names={data?.names} wallet={wallet} terminal={terminal} compact={compact} paged={!compact} settled={settled} winner={winner} payoutPerShareQ64={pps}/></TabsContent>
  <TabsContent value="activity"><MarketActivity collection={data?.activity??null} view="activity" outcomes={outcomes} names={data?.names} wallet={wallet} compact={compact} paged={!compact}/></TabsContent>
  <TabsContent value="comments"><MarketComments/></TabsContent>
 </Tabs>{data?.metadataUnavailable.length?<p className="dt-foot">Optional profile names are unavailable for some wallets; public financial rows remain visible.</p>:null}{data?.metadataLimited&&<p className="dt-foot">Profile names are loaded for the first 100 wallets; other rows use their public address.</p>}
 <MarketResults winningOutcomeLabel={winningOutcomeLabel} status={status.toLowerCase()} multiples={data?.multiples??null} profits={data?.profits??null} names={data?.names} wallet={wallet} evidence={evidence} timeSource={timeSource}/></div>;
}
