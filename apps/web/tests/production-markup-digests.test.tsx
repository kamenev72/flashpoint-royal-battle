/** R13 characterization: production markup (no timeControl) is pinned. W39 digests, except `live-hub` and
 * `actual-app`, which are pinned on unmodified main (FP-060 1c, before the merge): main's hub and App differ from W39-BASE.
 * FP-060 step 3 re-pinned `live-hub` and `actual-app` deliberately: the production market screen is now the DS3.5
 * composition on real data (scoreboard row, read-only time bar, DS3.5 rows); ticket, position, results and tab digests
 * are unchanged, so the purchase and money markup is the same.
 * FP-060 step 5 re-pinned the ticket, position and `actual-app` digests deliberately: tokens instead of shares (1 share =
 * 1,000 tokens, prices in USDC / 1K tokens), `If X wins now +$ · ×N` with the one multiple rule, and the settled line of a
 * terminal position (here `Result unavailable`: the fixture has no native settlement fields). Old/new markup was diffed:
 * only those texts changed. */
import {createHash,webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import type {AnalyticsPositionRow,AnalyticsResultRow,ImmutableTerms,MarketAnalyticsSnapshot,MarketsProjection} from '@flashpoint/client';
import {App,type PurchaseRuntime} from '../src/app';
import {AppShell} from '../src/components/app-shell';
import {LiveHub} from '../src/home/live-hub';
import {marketDisplay} from '../src/display/teams';
import {MarketAnalyticsTabs} from '../src/markets/market-view';
import {MarketResults} from '../src/markets/market-results';
import type {MarketAnalyticsCollection} from '../src/api/market-queries';
import {TradePanel,type TradePanelProps} from '../src/purchases/trade-panel';
import type {ReviewSnapshot} from '../src/purchases/trade-types';
import {YourPosition} from '../src/purchases/your-position';
import {wasCelebrated} from '../src/purchases/celebrated-purchases';
import {nativeProjection,simulatedChain,simulatedQuote} from './fixtures/synthetic-wallet';
import {operationFixture} from './fixtures/operations';

const NOW=1_700_000_000_000,Q64=1n<<64n;
const PINNED:Readonly<Record<string,string>>={
 'trade-empty':'8faca8edf2489d562920230fa19dc8f7c84754d76160ce21994f57df4000c1b0',
 'trade-quoting':'0346444dc9d8b22a182e530015a40a74e2203b011ccb3148e2311577106fed57',
 'trade-admitted-review':'33d2a35a453c38f1b5b4545c302fbbc429e7062bca3d8c98317bbf218e2b9993',
 'trade-paused':'fcad44b08db76c94ef042576367d2d867219c9c3d59863947ffa71972f342b36',
 'trade-closed':'baab86c8b2592977fa2774cb8c01c8853b9d4bff4a4d4adf58b827b9d4736dc1',
 'trade-retained-operation':'71a7fabd9d2ad8b6c1a44ca7e851917d474a6473700a995770bc7da8a35607e6',
 'trade-done':'adbb69991ee2dab81e3735b91e1bb1e6c064d1755791351e270204c271cb5128',
 'position-single':'ee7cbc7e3d617ee238aeac227344190cdbc860bd793a6e291b89a1e39967204d',
 'position-multi':'2bf39fbe744b800b628f475e9a364fd454ec50551c4c4c8c6e3aa0cf623547b3',
 'position-terminal':'437763393dd827a363a2ac80a0ff370f77c397b34fdc6fcc161b07fdd9a978c8',
 'position-live':'70028a28ea843638706ea21d1d716a9f5ec4e23b7624ee8f27a6c9d3292971cd',
 'results-resolved':'689eeb507c6d38ae753bf151d6e67ac1e741e212667c6657de0d53daed670cec',
 'results-void':'8b16323a4a26a8080bde4af2a3871ed29340c92416c8cd8d0091dc11e3dc2629',
 'market-tabs':'2758836e68410ddb1a0b79dac0f2d10e09932537345644361dacca305c1d2d5d',
 'live-hub':'0069a5a5c8c7e23fefad5c26dd1c7f82807bb510ffc2a82ee2d4eef188665b38',
 'app-shell-defaults':'8abecb73d26b07343030fac1b93a77c684c5d227a4d7fdd31f5b08dab84c3d70',
 'actual-app':'edee091dc6b5f27411772d6b676bf3527b575637a4e96073c850f194502de9df',
};
function normalizedMarkup(html:string):string {
 const ids=new Map<string,string>();
 return html.replace(/_r_[0-9a-z]+_/gi,id=>{
  let normalized=ids.get(id);
  if(normalized===undefined){normalized=`_r_${ids.size}_`;ids.set(id,normalized);}
  return normalized;
 });
}
function capture(name:string,container:HTMLElement):void {
 const digest=createHash('sha256').update(normalizedMarkup(container.innerHTML)).digest('hex');
 expect({[name]:digest},`CAPTURE ${name}=${digest}`).toEqual({[name]:PINNED[name]});
}
beforeEach(()=>{
 localStorage.clear();history.replaceState(null,'','/');
 vi.spyOn(Date,'now').mockReturnValue(NOW);
 vi.stubGlobal('crypto',webcrypto);
 vi.stubGlobal('fetch',vi.fn(async()=>{throw Error('Characterization must not use the network');}));
});
afterEach(()=>{cleanup();vi.useRealTimers();vi.restoreAllMocks();vi.unstubAllGlobals();localStorage.clear();history.replaceState(null,'','/');});

// Exact props from trade-panel.test.tsx, including its first admitted review.
const terms:ImmutableTerms={question:'Will England win?',period:'full',rules:'Synthetic rules',outcomes:[{index:0,label:'England'},{index:1,label:'France'}],score:null,evidence:'simulated',termsHash:'terms',marketId:'market'};
const first:ReviewSnapshot={fingerprint:'a',question:terms.question,outcomeLabel:'England',referrer:null,gross:2_000_001n,fee:20_001n,net:1_980_000n,quotedShares:2n<<64n,minShares:1n<<64n,averagePrice:1_000_000n,impactBps:100n,payoutIfWinsNow:3_960_000n,payoutDelta:3_960_000n,multiplierBps:19799n,averagePriceMicroPerShare:1_000_000n,coldOutcome:true,solFee:5000n,rent:20000n,solTotal:25000n,solCap:25000n,payerLamports:100000n,wallet:'wallet',network:'local',mint:'mint',terms:'terms',asOf:'finalized slot 10',toleranceBps:1000};
const tradeProps=(extra:Partial<TradePanelProps>={}):TradePanelProps=>({terms,disabledReason:null,review:first,currentFingerprint:'a',onQuote:async()=>{},onChange:()=>{},onSign:async()=>{},pending:false,...extra});
const DONE_ID='production-characterization-done';
const tradeCases:readonly (readonly [string,Partial<TradePanelProps>])[]=[
 ['trade-empty',{review:null,currentFingerprint:null}],
 ['trade-admitted-review',{}],
 ['trade-paused',{marketState:'paused',disabledReason:'Market paused'}],
 ['trade-closed',{marketState:'closed',disabledReason:'Market closed'}],
 ['trade-retained-operation',{retainedOperation:{id:'original',state:'UNKNOWN'},onTrack:async()=>{}}],
 ['trade-done',{confirmedPurchase:{id:DONE_ID,outcomeLabel:'England',shares:1301n*Q64/100n+1n}}],
];
test.each(tradeCases)('%s preserves production markup',(name,extra)=>{
 if(name==='trade-done')expect(wasCelebrated('ticket',DONE_ID)).toBe(false);
 const ui=render(<TradePanel {...tradeProps(extra)}/>);
 capture(name,ui.container);
});
test('trade-quoting preserves production markup',async()=>{
 vi.useFakeTimers({toFake:['setTimeout','clearTimeout']});
 const quote=vi.fn(()=>new Promise<void>(()=>{}));
 const ui=render(<TradePanel {...tradeProps({review:null,currentFingerprint:null,onQuote:quote})}/>);
 fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'2.000001'}});
 await act(async()=>{vi.advanceTimersByTime(400);});
 expect(quote).toHaveBeenCalledTimes(1);
 expect(screen.getByRole('button',{name:'Getting price…'})).toHaveProperty('disabled',true);
 capture('trade-quoting',ui.container);
});

// Exact position display helpers from your-position.test.tsx.
const wallet='wallet-a',outcomes=[{index:0,label:'Yes'},{index:1,label:'No'}] as const;
type OutcomeRow=AnalyticsPositionRow['outcomes'][number];
const item=(id:number,sharesHundredths:bigint,gross:bigint,value:bigint|null,extra:Partial<OutcomeRow>={}):OutcomeRow=>({outcome_id:String(id),shares_q64:(sharesHundredths*Q64/100n).toString(),entry_gross_micro:gross.toString(),average_entry:{gross_micro:gross.toString(),shares_q64:(sharesHundredths*Q64/100n).toString()},current_price_q64:Q64.toString(),price_as_of_slot:'42',price_as_of_unix:'0',indicative_curve_value_micro:value===null?null:value.toString(),reference_change_num:value===null?null:(value-gross).toString(),reference_change_den_micro:value===null?null:gross.toString(),availability:'available',unknown_reasons:[],...extra} as OutcomeRow);
const positionRow=(items:OutcomeRow[],extra:Record<string,unknown>={})=>({kind:'position',wallet,market:'m',market_id:'market',terms_hash:'terms',source_id:'0',fixture_id:'0',status:'open',availability:'available',unknown_reasons:[],gross_micro:'0',buy_count:'1',outcomes:items,indicative_availability:'available',indicative_unknown_reasons:[],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null,...extra}) as unknown as AnalyticsPositionRow;
const positions=(rows:AnalyticsPositionRow[])=>({page:{view:'positions',availability:'available',coverage:{complete:true},binding:{market_id:'market',terms_hash:'terms'}},rows}) as unknown as MarketAnalyticsCollection;
const liveChain=()=>({terms:{} as never,status:0,contextSlot:1n,epoch:0,genesis:'g',sourceHealthy:true,expiresAt:NOW+60_000,economics:{reserveR:50_000_000n,totalGross:0n,buyCount:1n,outcomes:[{r:0n,s:40n*Q64,p:Q64},{r:0n,s:10n*Q64,p:Q64}]}});
test('position-single preserves production markup',()=>{
 const ui=render(<YourPosition positions={positions([positionRow([item(0,5250n,70_533_000n,96_520_000n)])])} wallet={wallet} outcomes={outcomes}/>);
 capture('position-single',ui.container);
});
test('position-multi preserves production markup',()=>{
 const three=[{index:0,label:'North'},{index:1,label:'River'},{index:2,label:'No goal'}];
 const ui=render(<YourPosition positions={positions([positionRow([item(0,1000n,10_000_000n,12_000_000n),item(2,500n,5_000_000n,4_000_000n)])])} wallet={wallet} outcomes={three}/>);
 capture('position-multi',ui.container);
});
test('position-terminal preserves production markup',()=>{
 const ui=render(<YourPosition positions={positions([positionRow([item(0,1000n,10_000_000n,12_000_000n)],{status:'resolved'})])} wallet={wallet} outcomes={outcomes}/>);
 capture('position-terminal',ui.container);
});
test('position-live preserves production markup',()=>{
 const ui=render(<YourPosition positions={positions([positionRow([item(0,1000n,10_000_000n,12_000_000n)])])} wallet={wallet} outcomes={outcomes} chain={liveChain()} live/>);
 capture('position-live',ui.container);
});

// Exact result helpers from market-results.test.tsx.
const resultMarket='1'.repeat(32),resultId='a'.repeat(64),resultTerms='b'.repeat(64),resultWallet='2'.repeat(32);
function resultRow(gross='10000000',status:'resolved'|'void'='resolved'):AnalyticsResultRow{return {kind:'result',wallet:resultWallet,market:resultMarket,market_id:resultId,terms_hash:resultTerms,source_id:'0',fixture_id:'0',status,availability:'available',unknown_reasons:[],gross_micro:gross,buy_count:'1',outcomes:[],indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,terminal_time:'1',winnings_micro:'20000000',cashback_micro:'0',entitlement_micro:status==='void'?gross:'20000000',profit_micro:status==='void'?'0':(20000000n-BigInt(gross)).toString(),roi:status==='void'?null:{numerator:(20000000n-BigInt(gross)).toString(),denominator:gross},result_multiple:status==='void'?null:{numerator:'20000000',denominator:gross},refund_micro:status==='void'?gross:'0',paid_micro:'0',claimable_micro:status==='void'?gross:'20000000'};}
function results(rows:AnalyticsResultRow[],metric:'multiple'|'profit'){
 const page:MarketAnalyticsSnapshot={schema_version:1,snapshot_id:'c'.repeat(64),expires_at:'9999999999',binding:{genesis:resultMarket,program:resultMarket,wallet:null,market:resultMarket,market_id:resultId,terms_hash:resultTerms,outcome_ids:['0','1']},view:'results',period:'all-time',metric,outcome:null,as_of:'10',as_of_unix:null,commitment:'finalized',availability:'available',coverage:{source:'accounting_projection',complete:true,origin_admitted:true,as_of:'10',census_slot:'10',intervals:[],unknown_reasons:[]},rows,total_rows:String(rows.length),next_cursor:null};
 return {page,rows};
}
test('results-resolved preserves production markup',()=>{
 const ui=render(<MarketResults status="resolved" winningOutcomeLabel="No" multiples={results([resultRow()],'multiple')} profits={results([resultRow()],'profit')}/>);
 capture('results-resolved',ui.container);
});
test('results-void preserves production markup',()=>{
 const ui=render(<MarketResults status="void" multiples={results([],'multiple')} profits={results([resultRow('10000000','void')],'profit')}/>);
 capture('results-void',ui.container);
});
test('market-tabs preserves production markup',()=>{
 // Existing default tab fixture (market-activity.test.tsx): null data, closed counters. Re-pinned in FP-060 step 4:
 // Positions is the first, selected tab on real data (DS3.5 order); actual-app changes only through this tab strip.
 const ui=render(<MarketAnalyticsTabs data={null} outcomes={outcomes} outcome={0} status="open"/>);
 capture('market-tabs',ui.container);
});

// Existing verified-display fixture from live-hub.test.tsx; no timeControl/timeline prop.
function hubProjection():MarketsProjection {
 const projection=structuredClone(nativeProjection),source=7,id='9223372036854775808';
 projection.source_id=source;projection.fixture_id=id;
 projection.match={period:'second_half',clock_ms:'3300000',score:[1,0],timeline:[{side:1,period:2,clock_ms:'3240000',confirmed:true,valid:true},{side:2,period:2,clock_ms:'3260000',confirmed:true,valid:false}],var_active:false,healthy:true};
 projection.markets=projection.markets.map(row=>({...row,original_terms:{...row.original_terms,source_id:source,fixture_id:id}}));
 return projection;
}
test('live-hub preserves production markup without timeControl',()=>{
 const projection=hubProjection(),displays=new Map<string,ReturnType<typeof marketDisplay>>();
 for(const row of projection.markets){const immutable={marketId:row.market_id,termsHash:row.terms_hash} as ImmutableTerms;displays.set(JSON.stringify([row.market_id,row.terms_hash,row.question_key,row.original_terms]),marketDisplay(row,immutable));}
 const ui=render(<LiveHub projection={projection} rows={projection.markets} displays={displays} selectedId={projection.markets[0]?.market_id??null} panel={<div>Panel owner</div>} chartSlot={<div>Chart owner</div>} dataSlot={<div>Tabs owner</div>} shareSlot={<button>Share owner</button>} positionSlot={<div>Position owner</div>} rules={<details><summary>Resolution rules</summary><p>Rule text</p></details>}/>);
 capture('live-hub',ui.container);
});
test('app-shell-defaults preserves production markup',()=>{
 const ui=render(<AppShell walletSlot={<span>Wallet</span>}><p>Content</p></AppShell>);
 capture('app-shell-defaults',ui.container);
});
test('actual-app preserves production markup without timeControl',async()=>{
 const payer='11111111111111111111111111111111';
 const catalogue=nativeProjection.markets.map(({market_id,terms_hash,question_key,original_terms})=>({market_id,terms_hash,question_key,original_terms}));
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 const runtime:PurchaseRuntime={invalidate:vi.fn(),getChain:vi.fn(async immutable=>simulatedChain(immutable)),quote:vi.fn(async(draft,chain)=>simulatedQuote(draft,chain)),submit:vi.fn(async()=>operationFixture('reserved')),list:async()=>[],track:vi.fn(async()=>{}),getPayer:()=>payer};
 try {
  const ui=render(<QueryClientProvider client={client}><App endpoint={null} catalogue={catalogue} runtime={runtime}/></QueryClientProvider>);
  await screen.findByText('Open');
  const purchase=within(screen.getByRole('region',{name:'Purchase'}));
  fireEvent.change(purchase.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0.400001'}});
  await waitFor(()=>expect(purchase.getByRole('button',{name:/^Buy /})).toHaveProperty('disabled',false));
  expect(runtime.quote).toHaveBeenCalledTimes(1);
  expect(globalThis.fetch).not.toHaveBeenCalled();
  capture('actual-app',ui.container);
 } finally {cleanup();client.clear();}
});
