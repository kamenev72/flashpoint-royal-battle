// FP-060 step 6: step-5 review minors. (1) The minimum-tokens guarantee is never rounded up; (2) the P&L card label never
// reads a tier threshold its tier denies; (3) a winning outcome that pays back less than the entry is "Settled", never
// "You won −$X"; (4) a MODEL Buy press that cannot be honoured is dropped visibly, never silently.
import {afterEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import type {AnalyticsPositionRow,ImmutableTerms} from '@flashpoint/client';
import {TradePanel,type TradePanelProps} from '../src/purchases/trade-panel';
import type {ReviewSnapshot} from '../src/purchases/trade-types';
import {YourPosition} from '../src/purchases/your-position';
import {pnlFigures} from '../src/purchases/pnl-card';
import {formatTokensFloorQ64,formatTokensQ64} from '../src/display/tokens';
import {settledHeadline,settledSummary,summaryTone} from '../src/display/roi-display';
import type {MarketAnalyticsCollection} from '../src/api/market-queries';
afterEach(()=>{cleanup();vi.useRealTimers();});
const Q=1n<<64n;
const terms={marketId:'a'.repeat(64),termsHash:'b'.repeat(64),question:'Will England score?',period:'first_half',rules:'R',score:null,evidence:'simulated',outcomes:[{index:0,label:'Yes'},{index:1,label:'No'}]} as ImmutableTerms;
const review=(minShares:bigint,extra:Partial<ReviewSnapshot>={})=>({fingerprint:'c'.repeat(64),question:terms.question,outcomeLabel:'Yes',referrer:null,gross:25000000n,fee:500000n,net:24500000n,quotedShares:10n*Q,minShares,averagePrice:2500000n,impactBps:null,solFee:0n,rent:0n,solTotal:0n,solCap:0n,payerLamports:0n,wallet:'W',network:'N',mint:'USDC',terms:terms.termsHash,asOf:'42',toleranceBps:200,...extra}) as ReviewSnapshot;
const props=(extra:Partial<TradePanelProps>={}):TradePanelProps=>({terms,disabledReason:null,review:null,currentFingerprint:null,onQuote:async()=>{},onChange:()=>{},onSign:async()=>{},pending:false,marketState:'open',outcomePrices:new Map([[0,Q],[1,2n*Q]]),...extra});

test('minimum_tokens_guarantee_is_truncated_never_rounded_up',()=>{
 // 99.999 tokens (just under 100): the rounding rule reads "100" — a guarantee the chain does not give.
 const under100=Q*99_999n/1_000_000n+1n,under1235=Q*1_234_999n/1_000_000n+1n;
 expect(formatTokensQ64(under100)).toBe('100');expect(formatTokensFloorQ64(under100)).toBe('99.99');
 expect(formatTokensFloorQ64(under1235)).toBe('1,234');expect(formatTokensFloorQ64(9n*Q)).toBe('9,000');
 expect(formatTokensFloorQ64(1n)).toBe('0.00');expect(formatTokensFloorQ64(0n)).toBe('0.00');expect(formatTokensFloorQ64(-1n)).toBe('—');
 // Property: the shown minimum never exceeds the exact token count.
 for(let i=1n;i<400n;i++){const shares=Q*i*i*7919n/1_000_003n+i,shown=Number(formatTokensFloorQ64(shares).replace(/,/g,''));expect(shown*Number(Q)).toBeLessThanOrEqual(Number(shares*1000n));}
 // The ticket's settings show the truncated minimum.
 const r=review(under100);render(<TradePanel {...props({review:r,currentFingerprint:r.fingerprint})}/>);
 fireEvent.click(screen.getByRole('button',{name:'Trade settings'}));
 expect(screen.getByText('Min. tokens').nextElementSibling!.textContent).toBe('99.99');
});

test('pnl_card_label_never_reads_a_threshold_its_tier_denies',()=>{
 const card=(payout:bigint,paid=1_000_000n)=>{const f=pnlFigures({paidMicro:paid,payoutMicro:payout});return [f.multipleLabel,f.tier];};
 expect(card(9_996_000n)).toEqual(['×9.99','high']);expect(card(9_995_000n)).toEqual(['×9.99','high']);
 expect(card(9_994_000n)).toEqual(['×9.99','high']);expect(card(10_000_000n)).toEqual(['×10.0','ultra']);
 expect(card(2_996_000n)).toEqual(['×2.99','normal']);expect(card(3_000_000n)).toEqual(['×3.00','high']);
 expect(card(4_725_000n)).toEqual(['×4.73','high']);expect(card(14_175_000n,3_000_000n)).toEqual(['×4.73','high']);
 // Property: whatever the label, ×10.0/×3.00 (or more) appear only with the tier that grants them.
 for(let payout=2_990_000n;payout<=3_010_000n;payout+=137n){const [label,tier]=card(payout);if(tier==='normal')expect(Number(label!.slice(1))).toBeLessThan(3);}
 for(let payout=9_990_000n;payout<=10_010_000n;payout+=137n){const [label,tier]=card(payout);if(tier!=='ultra')expect(Number(label!.slice(1))).toBeLessThan(10);}
});

test('a_winning_outcome_paying_back_less_than_the_entry_reads_settled_not_you_won',()=>{
 expect(settledHeadline('won',-5_000_000n)).toBe('Settled');expect(settledHeadline('won',0n)).toBe('Settled');
 expect(settledHeadline('won',1n)).toBe('You won');expect(settledHeadline('lost',-1n)).toBe('You lost');expect(settledHeadline('void',null)).toBe('Refunded');
 const text=settledSummary({kind:'won',amountMicro:15_000_000n,grossMicro:20_000_000n,profitMicro:-5_000_000n})!;
 expect(text).toBe('Settled −$5.00 · −25%');expect(summaryTone(text)).toBe('neg');
 expect(summaryTone(settledSummary({kind:'won',amountMicro:20_000_000n,grossMicro:20_000_000n,profitMicro:0n})!)).toBe('flat');
 // Real route: the keeper row (winnings 12 + cashback 3 = entitlement 15 < gross 20) reads "Settled", not "You won".
 const outcome={outcome_id:'0',shares_q64:String(20n*Q),entry_gross_micro:'20000000',average_entry:null,current_price_q64:null,price_as_of_slot:null,price_as_of_unix:null,indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,availability:'unavailable',unknown_reasons:['terminal_lifecycle']};
 const row={kind:'position',wallet:'W',market:'m',market_id:'market',terms_hash:'terms',source_id:'0',fixture_id:'0',status:'resolved',availability:'available',unknown_reasons:[],gross_micro:'20000000',buy_count:'2',outcomes:[outcome],
  indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,indicative_availability:'unavailable',indicative_unknown_reasons:[],terminal_time:'1800000000',
  winnings_micro:'12000000',cashback_micro:'3000000',entitlement_micro:'15000000',profit_micro:'-5000000',roi:{numerator:'-5000000',denominator:'20000000'},result_multiple:{numerator:'15000000',denominator:'20000000'},refund_micro:'0',paid_micro:'0',claimable_micro:'15000000'} as AnalyticsPositionRow;
 const positions={page:{view:'positions',availability:'available',coverage:{complete:true},binding:{market_id:'market',terms_hash:'terms'}},rows:[row]} as unknown as MarketAnalyticsCollection;
 render(<YourPosition positions={positions} wallet="W" outcomes={[{index:0,label:'Yes'},{index:1,label:'No'}]} terminal/>);
 const line=document.querySelector('.your-position-settled')!;
 expect(line.textContent).toMatch(/^Settled −\$5\.00 · ROI /);expect(line.textContent).not.toMatch(/You won/);expect(line.getAttribute('data-result')).toBe('settled');
});

test('a_model_buy_press_that_cannot_be_honoured_is_dropped_visibly_never_silently',async()=>{
 vi.useFakeTimers();
 const sign=vi.fn<TradePanelProps['onSign']>(async()=>{}),gate={stateKey:'41.3#0',minuteLabel:'41′',reason:null,syncing:false,dragging:false,playing:true};
 const stale=review(9n*Q,{modelStateKey:'41.2#0'});
 const ui=render(<TradePanel {...props({review:stale,currentFingerprint:stale.fingerprint,onSign:sign,timeGate:gate})}/>);
 const cta=()=>screen.getByRole('region',{name:'Purchase'}).querySelector<HTMLButtonElement>('button.glass-cta')!;
 expect(cta().getAttribute('aria-disabled')).toBe('true');
 fireEvent.click(cta());expect(sign).not.toHaveBeenCalled();expect(screen.queryByText(/Press Buy again/)).toBeNull();
 // No fresh admitted quote within 500 ms (a busy device): the press is dropped and the ticket says so.
 await act(async()=>{vi.advanceTimersByTime(600);});
 expect(sign).not.toHaveBeenCalled();
 expect(screen.getByText('Price moved before your buy went through. Press Buy again.').getAttribute('role')).toBe('status');
 expect(cta().getAttribute('aria-describedby')).toBeTruthy();
 // The late fresh quote never signs the dropped press.
 const fresh=review(9n*Q,{fingerprint:'d'.repeat(64),modelStateKey:'41.3#0'});
 ui.rerender(<TradePanel {...props({review:fresh,currentFingerprint:fresh.fingerprint,onSign:sign,timeGate:gate})}/>);
 await act(async()=>{});expect(sign).not.toHaveBeenCalled();
 // Pressing again on the current price signs it and clears the notice.
 fireEvent.click(cta());await act(async()=>{});
 expect(sign).toHaveBeenCalledTimes(1);expect(screen.queryByText(/Press Buy again/)).toBeNull();
});
