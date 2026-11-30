/** DS3.5 MODEL catalog (FP-039): real time-control components on one illustrative control, TEST USDC, no
 * provider or wallet. Its own page, so the DS3 catalog gate (ds3-catalog.spec.ts) keeps main's sections only. */
import {useState} from 'react';
import {createRoot} from 'react-dom/client';
import type {AnalyticsHistoryRow,AnalyticsPositionRow,AnalyticsRow,ImmutableTerms,MarketAnalyticsSnapshot,NativeTermsInput} from '@flashpoint/client';
import {Button} from '../../src/components/ui/button';
import {TimeControlClock,TimeControlScore} from '../../src/home/live-hub';
import type {MarketAnalyticsCollection,MarketAnalyticsData} from '../../src/api/market-queries';
import type {MarketDisplay} from '../../src/display/teams';
import type {ChainAdmission} from '../../src/markets/market-model';
import {MarketAnalyticsChart} from '../../src/markets/market-view';
import {MarketChipsRow} from '../../src/markets/market-chips';
import {MatchScrubber} from '../../src/markets/match-scrubber';
import {useTimeSelector} from '../../src/markets/time-control';
import {TradePanel} from '../../src/purchases/trade-panel';
import {YourPosition} from '../../src/purchases/your-position';
import {ticketTimeGate,useModelTicketGate,type YourPositionModel} from '../../src/purchases/model-ticket';
import {createIllustrativeTimeControl,ILLUSTRATIVE_MARKETS,ILLUSTRATIVE_NAMES} from './scrub-illustrative-control';
import '../../src/styles/app.css';
import '../../src/styles/ds33.css';

const MODEL_Q=1n<<64n,MODEL_MARKET='a'.repeat(64),MODEL_TERMS='b'.repeat(64),MODEL_ACCOUNT='1'.repeat(32),MODEL_WALLET='2'.repeat(32);
const MODEL_OUTCOMES=Object.freeze([{index:0,label:'Yes · MODEL'},{index:1,label:'No · MODEL'}]);
const MODEL_TERMS_DISPLAY:ImmutableTerms=Object.freeze({marketId:MODEL_MARKET,termsHash:MODEL_TERMS,question:'Will Team B equalize before half-time?',period:'first_half',rules:'Illustrative MODEL states only. No provider or wallet.',score:[1,0] as const,evidence:'simulated',outcomes:MODEL_OUTCOMES});
const MODEL_ROWS=ILLUSTRATIVE_MARKETS.map(m=>m.terms);
// Display admission here is illustrative, not SDK verification or live provenance.
const MODEL_DISPLAYS=new Map<string,MarketDisplay>(ILLUSTRATIVE_MARKETS.map(m=>[m.marketId,{question:m.question,outcomes:m.kind==='equalizer'?MODEL_OUTCOMES:[{index:0,label:'Team A'},{index:1,label:'Team B'},{index:2,label:'No goal'}],verified:true}]));
const modelDisplay=(row:NativeTermsInput)=>MODEL_DISPLAYS.get(row.market_id);
const unavailablePurchase=async()=>{throw Error('Illustrative catalog has no provider or wallet');};
function modelCollection(view:MarketAnalyticsSnapshot['view'],rows:AnalyticsRow[]):MarketAnalyticsCollection {
 const page:MarketAnalyticsSnapshot={schema_version:1,snapshot_id:'c'.repeat(64),expires_at:'9999999999',binding:{genesis:MODEL_ACCOUNT,program:MODEL_WALLET,wallet:null,market:MODEL_ACCOUNT,market_id:MODEL_MARKET,terms_hash:MODEL_TERMS,outcome_ids:['0','1']},view,period:'all-time',metric:null,outcome:null,as_of:'100',as_of_unix:'2700',commitment:'finalized',availability:'available',coverage:{source:'accounting_projection',complete:true,origin_admitted:true,as_of:'100',census_slot:'100',intervals:[],unknown_reasons:[]},rows,total_rows:String(rows.length),next_cursor:null};
 return {page,rows};
}
// Public fixed display samples. No engine, price calculator or transaction runtime.
const MODEL_HISTORY:AnalyticsHistoryRow[]=[
 [28,0,50],[28,1,60],[30,0,55],[30,1,58],[35,0,70],[35,1,45],[38,0,85],[38,1,30],[45,0,90],[45,1,25],
].map(([minute,outcome,hundredths],index)=>({kind:'history',market:MODEL_ACCOUNT,market_id:MODEL_MARKET,terms_hash:MODEL_TERMS,outcome_id:String(outcome),causal_id:{slot:String(index+1),block_ordinal:'0',outer_index:'0',inner_ordinal:'0'},event_kind:index<2?'MarketCreated':'Bought',block_time:String(minute!*60),stored_p_q64:(BigInt(hundredths!)*MODEL_Q/100n).toString(),authority:index===4?MODEL_WALLET:null,gross_micro:index===4?'25000000':null,shares_q64:index===4?(25n*MODEL_Q).toString():null,availability:'available',unknown_reasons:[]}));
const MODEL_EMPTY=modelCollection('positions',[]);
const MODEL_CHART:MarketAnalyticsData={history:modelCollection('history',MODEL_HISTORY),positions:MODEL_EMPTY,activity:modelCollection('activity',[]),multiples:modelCollection('results',[]),profits:modelCollection('results',[]),holdersByOutcome:new Map(),names:new Map(),metadataUnavailable:[],metadataLimited:false};
function modelPositionRow(state:'active'|'won'|'lost'|'refund'):AnalyticsPositionRow {
 const resolved=state==='won'||state==='lost',entitlement=state==='won'?'57535165':'0',profit=state==='won'?'32535165':'-25000000';
 return {kind:'position',wallet:MODEL_WALLET,market:MODEL_ACCOUNT,market_id:MODEL_MARKET,terms_hash:MODEL_TERMS,source_id:'0',fixture_id:'0',status:state==='refund'?'void':resolved?'resolved':'open',availability:'available',unknown_reasons:[],gross_micro:'25000000',buy_count:'1',outcomes:[{outcome_id:'0',shares_q64:(25n*MODEL_Q).toString(),entry_gross_micro:'25000000',average_entry:{gross_micro:'25000000',shares_q64:(25n*MODEL_Q).toString()},current_price_q64:MODEL_Q.toString(),price_as_of_slot:'100',price_as_of_unix:'2460',indicative_curve_value_micro:'30000000',reference_change_num:'5000000',reference_change_den_micro:'25000000',availability:'available',unknown_reasons:[]}],indicative_curve_value_micro:'30000000',reference_change_num:'5000000',reference_change_den_micro:'25000000',terminal_time:resolved||state==='refund'?'2700':null,winnings_micro:resolved?entitlement:null,cashback_micro:resolved?'0':null,entitlement_micro:resolved?entitlement:null,profit_micro:state==='refund'?'0':resolved?profit:null,roi:resolved?{numerator:profit,denominator:'25000000'}:null,result_multiple:resolved?{numerator:entitlement,denominator:'25000000'}:null,refund_micro:state==='refund'?'25000000':null,paid_micro:null,claimable_micro:null,indicative_availability:'available',indicative_unknown_reasons:[]};
}
const MODEL_CHAIN:ChainAdmission={terms:MODEL_TERMS_DISPLAY,status:0,contextSlot:100n,epoch:1,genesis:'ILLUSTRATIVE MODEL',sourceHealthy:true,expiresAt:Infinity,economics:{reserveR:150000000n,totalGross:25000000n,buyCount:1n,outcomes:[{r:75000000n,s:100n*MODEL_Q,p:MODEL_Q},{r:75000000n,s:100n*MODEL_Q,p:MODEL_Q}]}};
function PositionExample({state}:{state:'ghost'|'active'|'won'|'lost'|'refund'}) {
 const [removed,setRemoved]=useState(false),active=state!=='ghost',terminal=state==='won'||state==='lost'||state==='refund';
 const model:YourPositionModel={atLabel:state==='ghost'?'29′':terminal?'45′':'41′',entries:removed?[]:[{id:'catalog-'+state,outcome:0,grossMicro:25000000n,sharesQ64:active?25n*MODEL_Q:null,curvePriceQ64:active?MODEL_Q:null,minuteLabel:'30′',active}],totalEntries:removed?0:1,invalid:false,winningLabel:state==='refund'?null:state==='lost'?'No · MODEL':'Yes · MODEL',resetDisabled:false,onReset:()=>setRemoved(true),payoutDelta5:new Map([[0,2250000n]])};
 return <div className="ds35-catalog-position-example"><h3>{state==='ghost'?'Before entry':state==='active'?'Open position':state==='won'?'Won':state==='lost'?'Lost':'Refund'} · illustrative MODEL</h3><YourPosition positions={state==='ghost'?null:modelCollection('positions',[modelPositionRow(state)])} wallet={MODEL_WALLET} outcomes={MODEL_OUTCOMES} chain={MODEL_CHAIN} terminal={terminal} model={model}/></div>;
}
function DS35Catalog() {
 const [control]=useState(()=>createIllustrativeTimeControl({minute:30,selectedMarketId:ILLUSTRATIVE_MARKETS[0]!.marketId}));
 const selectedId=useTimeSelector(control,s=>s.selectedMarketId,null),playing=useTimeSelector(control,s=>s.playing,false),gate=useModelTicketGate(control)!;
 const [timeline]=useState(()=>({subscribe:control.subscribe,getSnapshot:control.getSnapshot,kickoffUnix:control.kickoffUnix,marketWindow:()=>({fromMinute:28,toMinute:45})}));
 return <div className="ds35-catalog">
  <style>{`
   .ds35-catalog section:not(.ds35-catalog-example){margin-block:0;}
   .ds35-catalog .ds35-scrub-controls{flex-wrap:wrap;}
   .ds35-catalog .ds35-follow{max-inline-size:100%;}
   .ds35-catalog .ds35-follow>.ui-button-label{flex-wrap:wrap;max-inline-size:100%;white-space:normal;}
   .ds35-catalog .market-chart{border:0;padding:0;}
   .ds35-catalog .market-chart-legend-item{flex-wrap:wrap;white-space:normal;max-inline-size:100%;}
   .ds35-catalog .trade-panel{position:static;}
   .ds35-catalog .ds35-catalog-score{display:flex;flex-wrap:wrap;align-items:center;gap:var(--ds-space-4);min-inline-size:0;}
   .ds35-catalog .ds35-scoreboard-teams{flex-wrap:wrap;}
   .ds35-catalog .ds35-catalog-positions{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,24rem),1fr));gap:var(--ds-space-4);}
   .ds35-catalog .ds35-catalog-position-example{min-inline-size:0;}
   .ds35-catalog .ds35-catalog-position-example>h3{font:600 var(--ds-fs-body-sm)/var(--ds-lh-body) var(--ds-font-body);}
   .ds35-catalog .your-position[data-model]{margin:0;}
   .ds35-catalog .ds35-catalog-ticket{max-inline-size:var(--ds-ticket-w);margin-block-end:var(--ds-space-6);}
  `}</style>
  <section className="ds35-catalog-example" aria-label="Match scrubber · illustrative MODEL"><h2>Match scrubber · illustrative MODEL</h2><p>Team A v Team B · four illustrative markets · TEST USDC · no funds move. Drag, tap or use the arrow keys.</p><MatchScrubber control={control} names={ILLUSTRATIVE_NAMES}/></section>
  <section className="ds35-catalog-example" aria-label="Market navigation · MODEL"><h2>Market navigation · MODEL</h2><MarketChipsRow control={control} projection={null} rows={MODEL_ROWS} display={modelDisplay} selectedId={selectedId} onSelect={id=>{control.selectMarket(id);}}/></section>
  <section className="ds35-catalog-example" aria-label="Compact scoreboard · MODEL"><h2>Compact scoreboard · MODEL</h2><div className="ds35-catalog-score"><span className="ds35-model-label">ILLUSTRATIVE MODEL · scripted match · TEST USDC</span><div className="ds35-scoreboard-teams"><span className="ds35-team">Team A</span><TimeControlScore control={control} verified/><span className="ds35-team">Team B</span></div><TimeControlClock control={control}/></div><Button variant="secondary" disabled={!playing} onClick={()=>control.set({minute:38,sub:'post',committed:{minute:38,sub:'post'},playing:true,dragging:false})}>Next illustrative Play frame</Button><p>Seek changes the score instantly. This explicit Play step demonstrates the MODEL-only score effect.</p></section>
  <section className="ds35-catalog-example" aria-label="Replay price chart · MODEL"><h2>Replay price chart · MODEL</h2><p>Illustrative fixed history, 28′–45′ · TEST USDC/share. A future buy at 35′ remains a neutral You marker until reached.</p><MarketAnalyticsChart data={MODEL_CHART} marketId={MODEL_MARKET} termsHash={MODEL_TERMS} outcomes={MODEL_OUTCOMES} wallet={MODEL_WALLET} outcome={0} timeline={timeline}/></section>
  <section className="ds35-catalog-example" aria-label="Ticket and position · MODEL"><h2>Ticket and position · MODEL</h2><p>Independent illustrative states · MODEL · TEST USDC. The catalog has no provider or wallet; Buy remains unavailable.</p><div className="ds35-catalog-ticket"><TradePanel terms={MODEL_TERMS_DISPLAY} disabledReason="Illustrative catalog has no provider" review={null} currentFingerprint={null} onQuote={unavailablePurchase} onChange={()=>{}} onSign={unavailablePurchase} pending={false} marketState="open" outcomePrices={new Map([[0,MODEL_Q],[1,MODEL_Q]])} outcomeMultiples={new Map([[0,15000n],[1,15000n]])} timeGate={ticketTimeGate(gate,{chainStateKey:gate.stateKey,hasMarket:true})}/></div><div className="ds35-catalog-positions">{(['ghost','active','won','lost','refund'] as const).map(state=><PositionExample key={state} state={state}/>)}</div></section>
 </div>;
}
export function mount(){createRoot(document.getElementById('root')!).render(<main className="ds-catalog"><h1>DS3.5 MODEL · illustrative catalog</h1><DS35Catalog/></main>);}
