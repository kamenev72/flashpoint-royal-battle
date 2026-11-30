import {afterEach,beforeAll,expect,test,vi} from 'vitest';
import {webcrypto} from 'node:crypto';
import {cleanup,render} from '@testing-library/react';
import type {AnalyticsPositionRow,ImmutableTerms} from '@flashpoint/client';
import type {MarketAnalyticsCollection} from '../src/api/market-queries';
import type {ChainAdmission} from '../src/markets/market-model';
import type {TimeSnapshot} from '../src/markets/time-control';
import {YourPosition} from '../src/purchases/your-position';
import {modelAnswerIndex,modelSettleOverlay,positionModel,type ModelTicketGate,type YourPositionModel} from '../src/purchases/model-ticket';
import {payoutPerShareQ64,positionPayoutIfWinsNow} from '../src/purchases/payout-estimate';
import {createTimelineState,type TimelineState} from '../e2e/fixtures/fp039-timeline';

afterEach(()=>{cleanup();vi.restoreAllMocks();});
const Q=1n<<64n,A='a'.repeat(64),B='b'.repeat(64),wallet='MODEL-WALLET',outcomes=[{index:0,label:'Yes'},{index:1,label:'No'}];
const snapshot=(minute:number):TimeSnapshot=>({minute,sub:null,committed:{minute,sub:null},period:'first_half',score:[1,1],varActive:false,dragging:false,playing:false,follow:true,held:false,speed:1,selectedMarketId:A,projectionSeq:'1'});
const control={subscribe:()=>()=>{},getSnapshot:()=>snapshot(41),getEntries:()=>({revision:0,entries:[]}),resetEntries:()=>{}};
function row(extra:Record<string,unknown>={}):AnalyticsPositionRow {
 return {kind:'position',wallet,market_id:A,terms_hash:B,status:'paused',availability:'available',gross_micro:'10000000',buy_count:'1',outcomes:[{outcome_id:'0',shares_q64:(10n*Q).toString(),entry_gross_micro:'10000000',average_entry:{gross_micro:'10000000',shares_q64:(10n*Q).toString()},availability:'available',indicative_curve_value_micro:'12000000'}],indicative_availability:'available',indicative_curve_value_micro:'12000000',winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,result_multiple:null,refund_micro:null,...extra} as unknown as AnalyticsPositionRow;
}
const collection=(item:AnalyticsPositionRow):MarketAnalyticsCollection=>({page:{view:'positions',availability:'available',binding:{market_id:A,terms_hash:B},coverage:{complete:true}} as MarketAnalyticsCollection['page'],rows:[item]});
const chain=(status:number):ChainAdmission=>({terms:{marketId:A,termsHash:B} as ImmutableTerms,status,contextSlot:1n,epoch:1,genesis:'MODEL',sourceHealthy:true,expiresAt:Infinity,modelStateKey:'41#0',economics:{reserveR:50000000n,totalGross:0n,buyCount:1n,outcomes:[{r:0n,s:40n*Q,p:Q},{r:0n,s:10n*Q,p:Q}]}});
const model=(minute:number,extra:Partial<YourPositionModel>={}):YourPositionModel=>({source:control,committed:{minute,sub:null},stateKey:`${minute}#0`,dragging:false,playing:false,held:false,atLabel:`${minute}′`,entries:[{id:'entry',outcome:0,grossMicro:10000000n,sharesQ64:10n*Q,curvePriceQ64:Q,minuteLabel:'30′',active:true}],totalEntries:1,invalid:false,winningLabel:null,resetDisabled:false,onReset:()=>{},payoutDelta5:new Map([[0,BigInt(minute)*10_000n]]),settleLabel:'HT',...extra});
const card=(props:{status:number;minute:number;extra?:Partial<YourPositionModel>;positions?:MarketAnalyticsCollection;terminal?:boolean})=><YourPosition positions={props.positions??collection(row())} wallet={wallet} outcomes={outcomes} chain={chain(props.status)} terminal={props.terminal??false} model={model(props.minute,props.extra)}/>;

test('answer_known_shows_won_payout_and_pnl_without_forecast_wording',()=>{
 const ui=render(card({status:1,minute:38,extra:{answerIndex:0}})),text=ui.container.textContent!;
 /* operator 2026-10-14 round 3: badge "You won", "<winner> won", P&L + ROI row, "Payout $X · settles at HT" below. */expect(ui.container.querySelector('[data-result=won][data-phase=pending] .your-position-badge')!.textContent).toBe('You won');
 /* operator 2026-10-14 round 3 */expect(ui.container.querySelector('.your-position-result-when')!.textContent).toBe('Yes won');expect(ui.container.querySelector('.your-position-result-sub')!.textContent).toBe('Payout $12.50 · settles at HT');expect(ui.container.querySelector('.your-position-result-figure')!.textContent).toBe('+$2.50+25%');expect(text).not.toContain('Your position · MODEL');
 expect(text).not.toMatch(/If Yes wins|payout now|≈|in 5′|Value est\./);expect(ui.container.querySelector('.your-position-pay,.your-position-delta5')).toBeNull();
});
test('answer_known_numbers_are_frozen_while_the_scrubber_moves_later',()=>{
 const ui=render(card({status:1,minute:38,extra:{answerIndex:0}})),first=ui.container.querySelector('.your-position-result')!.textContent;
 for(const minute of [40,41,44,45]){ui.rerender(card({status:1,minute,extra:{answerIndex:0}}));expect(ui.container.querySelector('.your-position-result')!.textContent).toBe(first);expect(ui.container.querySelector('.your-position-pay')).toBeNull();}
});
test('answer_known_on_the_other_side_is_lost_with_minus_100_percent',()=>{
 const ui=render(card({status:1,minute:41,extra:{answerIndex:1}})),text=ui.container.textContent!;
 /* operator 2026-10-14 round 3: badge "You lost", P&L −$10.00 with ROI −100%, "Payout $0.00 · settles at HT". */expect(ui.container.querySelector('[data-result=lost] .your-position-badge')!.textContent).toBe('You lost');expect(ui.container.querySelector('.your-position-result-when')!.textContent).toBe('No won');expect(ui.container.querySelector('.your-position-result-sub')!.textContent).toBe('Payout $0.00 · settles at HT');expect(ui.container.querySelector('.your-position-result-figure')!.textContent).toBe('−$10.00−100%');expect(text).not.toMatch(/If Yes wins|≈/);
});
test('paused_without_a_decided_answer_keeps_the_forecast_but_drops_the_five_minute_delta',()=>{
 const ui=render(card({status:1,minute:41}));/* operator 2026-10-14 round 3: "$" amounts */expect(ui.container.querySelector('.your-position-pay b')!.textContent).toBe('≈ $12.50');expect(ui.container.querySelector('.your-position-delta5')).toBeNull();expect(ui.container.querySelector('.your-position-result')).toBeNull();
 ui.rerender(card({status:0,minute:41}));/* operator 2026-10-14 round 3 */expect(ui.container.querySelector('.your-position-delta5')!.textContent).toBe('▲ +$0.41 in 5′');
});
test('settled_numbers_are_frozen_and_never_forecast',()=>{
 const settled=collection(row({status:'resolved',winnings_micro:'12500000',cashback_micro:'0',entitlement_micro:'12500000',profit_micro:'2500000',result_multiple:{numerator:'12500000',denominator:'10000000'}}));
 const ui=render(card({status:2,minute:46,positions:settled,terminal:true,extra:{answerIndex:0,winningLabel:'Yes'}})),first=ui.container.querySelector('.your-position-result')!.textContent;
 /* operator 2026-10-14 round 3: badge + MODEL tag + "<winner> won", P&L + ROI, side chip, "Payout $X · final"; no forecast wording. */expect(first).toBe('You wonMODELYes won+$2.50+25%YesPayout $12.50 · final');expect(first).not.toMatch(/If Yes wins|payout now|≈|in 5′|Value est\./);
 for(const minute of [60,75,90]){ui.rerender(card({status:2,minute,positions:settled,terminal:true,extra:{answerIndex:0,winningLabel:'Yes'}}));expect(ui.container.querySelector('.your-position-result')!.textContent).toBe(first);}
 const voided=collection(row({status:'void',refund_micro:'10000000',profit_micro:'0'}));ui.rerender(card({status:3,minute:46,positions:voided,terminal:true}));/* operator 2026-10-14 round 3 */expect(ui.container.querySelector('[data-result=void] .your-position-badge')!.textContent).toBe('Refunded');expect(ui.container.querySelector('[data-result=void] .your-position-result-sub')!.textContent).toBe('Refund $10.00 · final');
});
test('position_model_sanitizes_answer_and_derives_settle_label_from_market_period',()=>{
 const gate=(period:1|2):ModelTicketGate=>({source:{...control,markets:[{marketId:A,period} as never]},committed:{minute:41,sub:null},minute:41,sub:null,rank:124,stateKey:'41#0',minuteLabel:'41′',dragging:false,playing:false,held:false,entries:{revision:0,entries:[]},invalid:false});
 expect(positionModel(gate(1),A,{winningLabel:null,resetDisabled:false,onReset:()=>{},answerIndex:0})).toMatchObject({answerIndex:0,settleLabel:'HT'});
 expect(positionModel(gate(2),A,{winningLabel:null,resetDisabled:false,onReset:()=>{},answerIndex:9})).toMatchObject({answerIndex:null,settleLabel:'FT'});
 expect(positionModel(gate(2),A).answerIndex).toBeNull();
});

let base:TimelineState;
beforeAll(async()=>{vi.stubGlobal('crypto',webcrypto);base=await createTimelineState();});
test('engine_settles_on_the_deciding_goal_at_the_frozen_pool_payout',()=>{
 // operator 2026-10-14 round 2: MODEL settles immediately on the deciding goal, so there is no paused answer-known window any more.
 const key='eq-arg-h1',{state}=base.withEntry({market:key,outcome:0,grossMicro:25000000n,stop:base.stopAt(33)});
 const plan=state.markets.find(market=>market.key===key)!,settleStop=plan.settleStop!;
 expect(settleStop).toBe(state.stopAt(38,'post'));
 const at=state.market(key,settleStop),shares=state.position(key,settleStop)!.legs[0]!.shares,payout=positionPayoutIfWinsNow({reserveR:at.reserveR,shares,supply:at.outcomes[0]!.s})!;
 const settled=state.position(key,settleStop)!.settlement!;expect(settled.kind).toBe('won');expect(settled.winnings).toBe(payout);
 for(let stop=settleStop;stop<state.stops.length;stop++){const m=state.market(key,stop);expect([m.reserveR,m.outcomes[0]!.s]).toEqual([at.reserveR,at.outcomes[0]!.s]);expect(state.position(key,stop)!.settlement!.total).toBe(settled.total);}
 // Settle line value: payout per share equals the side's cap price at the settlement stop.
 expect(payoutPerShareQ64({reserveR:at.reserveR,supply:at.outcomes[0]!.s})).toBe(state.sides(key,settleStop)[0]!.capQ64);
});
test('projection_answer_is_bound_to_terms_and_never_reported_for_void_or_undecided_rows',()=>{
 const terms={marketId:A,termsHash:B},projected=(pending:unknown,status='paused')=>({market_id:A,terms_hash:B,pending_outcome:pending,observed:{status}}) as never;
 expect(modelAnswerIndex(projected({kind:'pending_end',index:0,reference_seq:'1'}),terms)).toBe(0);
 expect(modelAnswerIndex(projected({kind:'winner',index:1,reference_seq:'1'},'resolved'),terms)).toBe(1);
 expect(modelAnswerIndex(projected({kind:'unresolved'}),terms)).toBeNull();
 expect(modelAnswerIndex(projected({kind:'pending_end',index:0,reference_seq:'1'},'void'),terms)).toBeNull();
 expect(modelAnswerIndex(projected({kind:'winner',index:0,reference_seq:'1'}),{marketId:A,termsHash:'c'.repeat(64)})).toBeNull();
 expect(modelSettleOverlay(0,chain(1),terms)).toEqual({winner:0,payoutPerShareQ64:(50000000n<<128n)/(40n*Q*1_000_000n)});
 expect(modelSettleOverlay(null,chain(1),terms)).toBeNull();expect(modelSettleOverlay(0,chain(1),{marketId:'d'.repeat(64),termsHash:B})).toBeNull();
});
