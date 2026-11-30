// FP-060 step 5 (money review): every money number the real-route ticket and position show is checked against the SDK
// quote snapshot (as purchase-runtime.ts builds it from the quote's buy event) and the keeper position row
// (crates/keeper/src/indexer/read_api.rs: entitlement = winnings + cashback, profit = entitlement − gross, roi = profit/gross,
// result_multiple = entitlement/gross only for RESOLVED). Units follow plan Decisions 2026-10-24: tokens (1 share = 1,000
// tokens), prices in USDC / 1K tokens; a price is never shown as a probability.
import {afterEach,expect,test} from 'vitest';
import {cleanup,render,screen,within} from '@testing-library/react';
import type {AnalyticsPositionRow,ImmutableTerms} from '@flashpoint/client';
import type {MarketAnalyticsCollection} from '../src/api/market-queries';
import {TradePanel,type TradePanelProps} from '../src/purchases/trade-panel';
import type {ReviewSnapshot} from '../src/purchases/trade-types';
import {estimatePayout,positionPayoutIfWinsNow} from '../src/purchases/payout-estimate';
import {YourPosition} from '../src/purchases/your-position';
import {pnlFigures} from '../src/purchases/pnl-card';
import {formatMultiple,formatRoiPercent,roiDisplay} from '../src/display/roi-display';
import {roiPercent} from '../src/display/format';
import {formatTokensQ64} from '../src/display/tokens';
afterEach(()=>cleanup());
const Q=1n<<64n,U64_MAX=(1n<<64n)-1n,U128_MAX=(1n<<128n)-1n;

// ── SDK quote fixture: the review snapshot exactly as purchase-runtime.ts assembles it from `final.quote`. ──
const terms:ImmutableTerms={question:'Will England win?',period:'full',rules:'Synthetic rules',outcomes:[{index:0,label:'England'},{index:1,label:'France'}],score:null,evidence:'simulated',termsHash:'terms',marketId:'market'};
function sdkReview({gross,fee,shares,minShares,postR,postS,prev=0n}:{gross:bigint;fee:bigint;shares:bigint;minShares:bigint;postR:bigint;postS:bigint;prev?:bigint}):ReviewSnapshot {
 const net=gross-fee,estimate=estimatePayout({gross,prev,preP:Q,event:{postR,net,postS,shares,postP:Q}});
 return Object.freeze({fingerprint:'f',question:terms.question,outcomeLabel:'England',referrer:null,gross,fee,cashback:0n,net,quotedShares:shares,minShares,...estimate,averagePrice:estimate.averagePriceMicroPerShare,solFee:5000n,rent:0n,solTotal:5000n,solCap:5000n,payerLamports:1_000_000n,wallet:'wallet',network:'local',mint:'mint',terms:'terms',asOf:'finalized slot 7',toleranceBps:1000});
}
const ticket=(review:ReviewSnapshot,extra:Partial<TradePanelProps>={})=>render(<TradePanel terms={terms} disabledReason={null} review={review} currentFingerprint={review.fingerprint} onQuote={async()=>{}} onChange={()=>{}} onSign={async()=>{}} pending={false} marketState="open" outcomePrices={new Map([[0,Q*3n/2n],[1,Q/2n]])} {...extra}/>);
const quoteCell=(name:string)=>within(document.querySelector('.ticket-quote') as HTMLElement).getByText(name).nextElementSibling!.textContent;
const detail=(name:string)=>[...document.querySelectorAll('.ticket-details dt')].find(dt=>dt.textContent===name)!.nextElementSibling!.textContent;
const payoutSub=()=>document.querySelector('.ticket-payout-sub')!.textContent;

test('ticket_numbers_equal_the_sdk_quote_in_tokens_and_usdc_per_1k_tokens',()=>{
 // $25 gross, $0.50 fee, 10.5 shares (= 10,500 tokens), min 9.5 shares; the pool after the buy holds R=$60, S=40 shares.
 const review=sdkReview({gross:25_000_000n,fee:500_000n,shares:Q*21n/2n,minShares:Q*19n/2n,postR:60_000_000n,postS:40n*Q});
 ticket(review);
 expect(quoteCell('Tokens')).toBe('10,500');
 // gross ÷ shares = 2.380952… USDC per share = per 1K tokens, truncated to 3 dp.
 expect(review.averagePrice).toBe(2_380_952n);expect(quoteCell('Avg price')).toBe('2.380 USDC / 1K tokens');
 expect(detail('Quoted tokens')).toBe('10500 tokens');expect(detail('Minimum tokens')).toBe('9500 tokens');
 expect(detail('Fee')).toBe('0.500000 USDC');expect(detail('Net purchase')).toBe('24.500000 USDC');
 // Payout if England wins now = R·shares/S = 60 × 10.5 / 40 = $15.75 (SDK event, truncated micro); vs $25 gross.
 expect(review.payoutIfWinsNow).toBe(15_750_000n);
 expect(document.querySelector('.ticket-payout-value')!.textContent).toBe('≈ 15.75');expect(document.querySelector('.ticket-payout-value')!.getAttribute('data-tone')).toBe('negative');
 expect(payoutSub()).toBe(`−$9.25 · ${formatMultiple(review.payoutIfWinsNow!,review.gross)}`);expect(payoutSub()).toBe('−$9.25 · ×0.63');
 // Never a probability: no %, no "chance"/"odds", no share wording on the real-route ticket.
 const panel=screen.getByRole('region',{name:'Purchase'});
 expect(panel.textContent).not.toMatch(/share|chance|odds|probab/i);
 expect([...panel.querySelectorAll('[title]')].map(node=>node.getAttribute('title')).join(' ')).not.toMatch(/share\b|shares|\/share|probab/i);
 expect(screen.getByRole('radio',{name:'England'}).getAttribute('title')).toBe('Curve price 1.500 USDC per 1K tokens');
});
test('ticket_multiple_rounds_by_the_one_rule_not_truncated',()=>{
 // Payout $3.999 for $2 gross: 1.9995× exactly; the SDK estimate truncates to 19995 bps; shown ×2.00 (half-up), never 1.99×.
 const review=sdkReview({gross:2_000_000n,fee:20_000n,shares:Q,minShares:Q*9n/10n,postR:3_999_000n,postS:Q});
 expect(review.multiplierBps).toBe(19_995n);ticket(review);
 expect(payoutSub()).toBe('+$2.00 · ×2.00');expect(document.querySelector('.ticket-payout-value')!.getAttribute('data-tone')).toBe('positive');
});
test('ticket_edge_inputs_zero_repeat_and_max_stay_exact_or_dash',()=>{
 // Zero pool payout: ≈ 0.00 and −$gross · ×0.00, negative tone.
 const zero=sdkReview({gross:1_000_000n,fee:10_000n,shares:Q,minShares:Q,postR:0n,postS:Q});ticket(zero);
 expect(document.querySelector('.ticket-payout-value')!.textContent).toBe('≈ 0.00');expect(payoutSub()).toBe('−$1.00 · ×0.00');cleanup();
 // Repeat buy (prior position): the SDK estimate has no multiple, only this buy's delta and the position total.
 const repeat=sdkReview({gross:1_000_000n,fee:10_000n,shares:Q,minShares:Q,postR:4_000_000n,postS:4n*Q,prev:Q});ticket(repeat);
 expect(repeat.multiplierBps).toBeNull();expect(payoutSub()).toBe('from this buy · Your total ≈ 2.00');cleanup();
 // Max widths: u64 gross, u128 shares; the token text is exact BigInt, nothing crosses Number.
 const max=sdkReview({gross:U64_MAX,fee:0n,shares:U128_MAX,minShares:U128_MAX,postR:U64_MAX,postS:U128_MAX});ticket(max);
 expect(quoteCell('Tokens')).toBe(formatTokensQ64(U128_MAX));expect(quoteCell('Tokens')).toMatch(/^[\d,]+$/);
 expect(detail('Quoted tokens')).toBe(`${(U128_MAX*1000n/Q)}.${((U128_MAX*1000n%Q)*5n**64n).toString().padStart(64,'0').replace(/0+$/,'')} tokens`);
 expect(quoteCell('Avg price')).toBe('0.000 USDC / 1K tokens');cleanup();
 // No average price from the owner: an honest dash, never 0.
 ticket({...zero,averagePrice:null});expect(quoteCell('Avg price')).toBe('—');
});

// ── Keeper position fixtures (read_api.rs AnalyticsPositionRowDto). ──
const wallet='wallet-a',outcomes=[{index:0,label:'Yes'},{index:1,label:'No'}] as const;
function keeperRow(status:'open'|'resolved'|'void',shares:bigint,gross:bigint,settled:Partial<Record<'winnings_micro'|'cashback_micro'|'entitlement_micro'|'profit_micro'|'refund_micro',string|null>>&{roi?:{numerator:string;denominator:string}|null;result_multiple?:{numerator:string;denominator:string}|null}={}):AnalyticsPositionRow {
 const outcome={outcome_id:'0',shares_q64:shares.toString(),entry_gross_micro:gross.toString(),average_entry:{gross_micro:gross.toString(),shares_q64:shares.toString()},current_price_q64:Q.toString(),price_as_of_slot:'42',price_as_of_unix:'0',indicative_curve_value_micro:status==='open'?(gross+1_000_000n).toString():null,reference_change_num:status==='open'?'1000000':null,reference_change_den_micro:status==='open'?gross.toString():null,availability:status==='open'?'available':'unavailable',unknown_reasons:status==='open'?[]:['terminal_lifecycle']};
 return {kind:'position',wallet,market:'m',market_id:'market',terms_hash:'terms',source_id:'0',fixture_id:'0',status,availability:'available',unknown_reasons:[],gross_micro:gross.toString(),buy_count:'1',outcomes:[outcome],indicative_availability:status==='open'?'available':'unavailable',indicative_unknown_reasons:[],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,terminal_time:status==='open'?null:'1800000000',winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null,...settled} as unknown as AnalyticsPositionRow;
}
const collection=(row:AnalyticsPositionRow)=>({page:{view:'positions',availability:'available',coverage:{complete:true},binding:{market_id:'market',terms_hash:'terms'}},rows:[row]}) as unknown as MarketAnalyticsCollection;
const chain=(reserveR:bigint,supply:bigint)=>({terms:{} as never,status:0,contextSlot:1n,epoch:0,genesis:'g',sourceHealthy:true,expiresAt:Date.now()+60_000,economics:{reserveR,totalGross:0n,buyCount:1n,outcomes:[{r:0n,s:supply,p:Q},{r:0n,s:supply,p:Q}]}}) as never;
const card=()=>screen.getByRole('region',{name:'Your position'});
const cell=(name:string)=>[...card().querySelectorAll('dt')].find(dt=>dt.textContent!.startsWith(name))!.nextElementSibling!.textContent;
/** Keeper resolved row with its derived fields exactly as read_api.rs folds them. */
function resolvedRow(gross:bigint,winnings:bigint,cashback:bigint):AnalyticsPositionRow {
 const entitlement=winnings+cashback,profit=entitlement-gross;
 return keeperRow('resolved',20n*Q,gross,{winnings_micro:winnings.toString(),cashback_micro:cashback.toString(),entitlement_micro:entitlement.toString(),profit_micro:profit.toString(),roi:{numerator:profit.toString(),denominator:gross.toString()},result_multiple:{numerator:entitlement.toString(),denominator:gross.toString()},refund_micro:'0'});
}

test('open_position_reads_if_x_wins_now_plus_dollars_times_n_from_the_pool_and_is_never_roi',()=>{
 // 20 shares (20,000 tokens) for $15; pool R=$50, S=40 shares → R·shares/S = $25.00 (program claim floor).
 render(<YourPosition positions={collection(keeperRow('open',20n*Q,15_000_000n))} wallet={wallet} outcomes={outcomes} chain={chain(50_000_000n,40n*Q)} live/>);
 const payout=positionPayoutIfWinsNow({reserveR:50_000_000n,shares:20n*Q,supply:40n*Q})!;expect(payout).toBe(25_000_000n);
 expect(cell('Tokens')).toBe('20,000');expect(cell('Avg entry')).toBe('0.750 USDC / 1K tokens');
 const pay=card().querySelector('.your-position-pay')!;
 expect(pay.textContent).toContain('If Yes wins now');expect(pay.querySelector('b')!.textContent).toBe('≈ 25.00');
 // $25 ÷ $15 = 1.6667× → ×1.67 by the one rule (the old truncation read 1.66×).
 expect(pay.querySelector('.your-position-pay-sub')!.textContent).toBe(`+$10.00 vs entry · ${formatMultiple(payout,15_000_000n)}`);expect(pay.textContent).toContain('×1.67');
 // Indicative change stays; an open position never says ROI and has no settled line.
 expect(card().querySelector('.your-position-change')!.textContent).toBe('+6.6%');expect(card().textContent).not.toMatch(/ROI|You won|You lost/);
 expect(card().textContent).not.toMatch(/share|probab/i);
});
test('resolved_position_shows_roi_from_the_keeper_row_won_and_lost',()=>{
 const won=resolvedRow(15_000_000n,25_000_000n,100_000n),ui=render(<YourPosition positions={collection(won)} wallet={wallet} outcomes={outcomes} terminal/>);
 const line=()=>card().querySelector('.your-position-settled')!;
 expect(line().getAttribute('data-result')).toBe('won');
 // ROI = keeper roi field (profit ÷ gross), by the product rule the market tabs use.
 const roi=roiPercent(BigInt(won.roi!.numerator),BigInt(won.roi!.denominator));expect(roi).toBe('+67.3%');
 expect(line().textContent).toBe(`You won +$10.10 · ROI ${roi}Payout $25.10 · entry $15.00`);
 expect(cell('Value')).toBe('—');expect(card().querySelector('.your-position-pay')).toBeNull();ui.unmount();
 const lost=resolvedRow(15_000_000n,0n,0n);render(<YourPosition positions={collection(lost)} wallet={wallet} outcomes={outcomes} terminal/>);
 expect(line().getAttribute('data-result')).toBe('lost');expect(line().textContent).toBe('You lost −$15.00 · ROI −100%Payout $0.00 · entry $15.00');
});
test('void_refund_is_excluded_from_roi_and_unknown_or_inconsistent_rows_are_unavailable',()=>{
 const line=()=>card().querySelector('.your-position-settled')!;
 const refund=keeperRow('void',20n*Q,15_000_000n,{winnings_micro:'0',cashback_micro:'0',entitlement_micro:'15000000',profit_micro:'0',refund_micro:'15000000'});
 let ui=render(<YourPosition positions={collection(refund)} wallet={wallet} outcomes={outcomes} terminal/>);
 expect(line().getAttribute('data-result')).toBe('void');expect(line().textContent).toBe('Refunded $15.00 · excluded from ROIRefund $15.00 · entry $15.00');expect(line().textContent).not.toMatch(/ROI [+−\d]/);ui.unmount();
 // Unknown winner (keeper withholds the native fields), partial refund, broken conservation, zero gross: no estimate.
 const broken=[
  keeperRow('resolved',20n*Q,15_000_000n),
  keeperRow('void',20n*Q,15_000_000n,{profit_micro:'0',refund_micro:'14999999'}),
  {...resolvedRow(15_000_000n,25_000_000n,0n),entitlement_micro:'25000001'},
  {...resolvedRow(15_000_000n,25_000_000n,0n),profit_micro:'10000001'},
  {...resolvedRow(15_000_000n,25_000_000n,0n),result_multiple:{numerator:'25000000',denominator:'14999999'}},
  {...resolvedRow(15_000_000n,25_000_000n,0n),gross_micro:'0'},
 ] as AnalyticsPositionRow[];
 for(const row of broken){ui=render(<YourPosition positions={collection(row)} wallet={wallet} outcomes={outcomes} terminal/>);expect(line().getAttribute('data-result')).toBe('unavailable');expect(line().textContent).toBe('Result unavailable');expect(card().textContent).not.toMatch(/\$|ROI [+−\d]/);ui.unmount();}
 // Max: a u64 entitlement on a 1-micro entry stays exact BigInt.
 render(<YourPosition positions={collection(resolvedRow(1n,U64_MAX,0n))} wallet={wallet} outcomes={outcomes} terminal/>);expect(line().textContent).toContain(`ROI ${roiPercent(U64_MAX-1n,1n)}`);
});
test('pnl_card_and_roi_display_share_one_rounding_rule',()=>{
 // 14.175 / 3 = 4.725×: the decided card (roiDisplay) and the P&L card must read the same multiple (was ×4.73 vs ×4.72).
 expect(roiDisplay(11_175_000n,3_000_000n).text).toBe('×4.73');expect(pnlFigures({paidMicro:3_000_000n,payoutMicro:14_175_000n}).multipleLabel).toBe('×4.73');
 // Property over exact pairs: ROI > +100% → both show the same multiple; ROI ≤ +100% → the card's ROI equals the percent.
 const paids=[1n,3n,7n,999_999n,1_000_000n,3_000_000n,25_000_000n,U64_MAX];let cases=0;
 for(const paid of paids)for(const num of [1n,3n,7n,10n,19n,99n,995n,1000n,1005n,9995n])for(const den of [1n,3n,7n,100n,1000n]){
  const payout=paid*num/den;if(payout<=paid)continue;
  const profit=payout-paid,shown=roiDisplay(profit,paid).text,figures=pnlFigures({paidMicro:paid,payoutMicro:payout});
  // FP-060 step 6: just below a tier threshold (2.995×–3×, 9.995×–10×) the card label is truncated so it never reads ×3.00/×10.0
  // under a tier that denies it; everywhere else it is the shared rule.
  const band=[30_000n,100_000n].find(t=>payout*10_000n<t*paid&&(payout*200n+paid)/(paid*2n)>=t/100n);
  expect(figures.multipleLabel).toBe(band===undefined?formatMultiple(payout,paid):band===30_000n?'×2.99':'×9.99');expect(figures.roiLabel).toBe(formatRoiPercent(profit,paid));
  if(profit>paid)expect(shown).toBe(band===undefined?figures.multipleLabel:formatMultiple(payout,paid));else expect(shown).toBe(figures.roiLabel);
  cases++;
 }
 expect(cases).toBeGreaterThan(200);
 // Edges: zero or negative entry never fabricates a ratio; boundaries round into the next band.
 expect(formatMultiple(5n,0n)).toBe('—');expect(formatMultiple(-1n,5n)).toBe('—');expect(formatRoiPercent(1n,0n)).toBe('—');
 expect(formatMultiple(99_995n,10_000n)).toBe('×10.0');expect(formatMultiple(999_950n,10_000n)).toBe('×100');expect(formatMultiple(0n,7n)).toBe('×0.00');
});
