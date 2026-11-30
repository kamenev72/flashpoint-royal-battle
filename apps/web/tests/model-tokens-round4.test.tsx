// operator 2026-10-14 round 4: MODEL shows TOKENS (1 curve share = 1,000 tokens), never "shares"; exact BigInt display math.
import {afterEach,expect,test} from 'vitest';
import {cleanup,render,screen} from '@testing-library/react';
import type {ImmutableTerms} from '@flashpoint/client';
import {TOKENS_PER_SHARE,bareMinute,formatTokensQ64,tokensPerDollar} from '../src/display/tokens';
import {TradePanel,type TradePanelProps} from '../src/purchases/trade-panel';
import type {ReviewSnapshot} from '../src/purchases/trade-types';
import {pnlSummary,type PnlResult} from '../src/purchases/pnl-card';
afterEach(()=>cleanup());
const Q=1n<<64n;
test('tokens_scale_shares_by_1000_with_separators_and_no_decimals_from_100',()=>{
 expect(TOKENS_PER_SHARE).toBe(1000n);
 expect(formatTokensQ64(609n*Q/100n)).toBe('6,090');expect(formatTokensQ64(1565n*Q/100n)).toBe('15,650');expect(formatTokensQ64(142n*Q/100n)).toBe('1,420');
 expect(formatTokensQ64(Q/10n)).toBe('100');expect(formatTokensQ64(Q/20n)).toBe('50.00');expect(formatTokensQ64(Q/80_000n)).toBe('0.01');expect(formatTokensQ64(1n)).toBe('<0.01');expect(formatTokensQ64(0n)).toBe('0.00');
 // Half-up on whole tokens: just above 1,420.5 → 1,421; just below (floored Q64) → 1,420.
 expect(formatTokensQ64((14205n*Q+9_999n)/10_000n)).toBe('1,421');expect(formatTokensQ64(14205n*Q/10_000n)).toBe('1,420');
 // Token/1$ = tokens ÷ paid: 6,090 tokens for $25 → 243.6 → 244; 500 tokens for $25 → 20.00.
 expect(tokensPerDollar(25_000_000n,609n*Q/100n)).toBe('244');expect(tokensPerDollar(25_000_000n,Q/2n)).toBe('20.00');expect(tokensPerDollar(0n,Q)).toBe('—');
 expect(bareMinute('38′ (before)')).toBe('38′');expect(bareMinute('41′')).toBe('41′');
});
const terms={marketId:'a'.repeat(64),termsHash:'b'.repeat(64),question:'Will England score?',period:'first_half',rules:'MODEL',score:null,evidence:'simulated',outcomes:[{index:0,label:'Yes'},{index:1,label:'No'}]} as ImmutableTerms;
const review={fingerprint:'c'.repeat(64),question:terms.question,outcomeLabel:'Yes',referrer:null,gross:25000000n,fee:500000n,net:24500000n,quotedShares:10n*Q,minShares:9n*Q,averagePrice:2500000n,impactBps:null,solFee:0n,rent:0n,solTotal:0n,solCap:0n,payerLamports:0n,wallet:'MODEL',network:'MODEL',mint:'TEST USDC',terms:terms.termsHash,asOf:'MODEL 41′',toleranceBps:200,modelStateKey:'41#0'} as ReviewSnapshot;
const props=(extra:Record<string,unknown>={}):TradePanelProps=>({terms,disabledReason:null,review,currentFingerprint:review.fingerprint,onQuote:async()=>{},onChange:()=>{},onSign:async()=>{},pending:false,marketState:'open',outcomePrices:new Map([[0,Q],[1,2n*Q]]),...extra});
test('model_ticket_shows_tokens_and_price_per_1k_tokens_with_no_share_wording',()=>{
 render(<TradePanel {...props({timeGate:{stateKey:'41#0',minuteLabel:'41′',reason:null,syncing:false,dragging:false}})}/>);
 const panel=screen.getByRole('region',{name:'Purchase'}),quote=panel.querySelector('.ticket-quote')!;
 expect([...quote.querySelectorAll('dt')].map(dt=>dt.textContent)).toEqual(['Tokens','Avg price']);
 expect([...quote.querySelectorAll('dd')].map(dd=>dd.textContent)).toEqual(['10,000','$2.500 / 1K tokens']);
 expect(screen.getByRole('radio',{name:'Yes'}).querySelector('.ticket-outcome-price small')!.textContent).toBe(' USDC / 1K tokens');
 expect(panel.textContent).not.toMatch(/share/i);
 expect([...panel.querySelectorAll('[title]')].map(node=>node.getAttribute('title')).join(' ')).not.toMatch(/share/i);
});
// FP-060 step 5: the production ticket counts tokens too (plan Decisions 2026-10-24: 1 share = 1,000 tokens).
test('production_ticket_counts_tokens_like_model',()=>{
 render(<TradePanel {...props()}/>);
 expect([...screen.getByRole('region',{name:'Purchase'}).querySelectorAll('.ticket-quote dt')].map(dt=>dt.textContent)).toEqual(['Tokens','Avg price']);
});
test('pnl_summary_drops_before_from_entry_minutes',()=>{
 const result:PnlResult={question:'Will England score?',match:'ENG v FRA',side:'Yes',paidMicro:75_000_000n,payoutMicro:150_370_000n,entries:[{minute:'30′',paidMicro:25_000_000n},{minute:'38′ (before)',paidMicro:25_000_000n}],settledLabel:'final',kind:'won'};
 expect(pnlSummary(result)).toContain('38′');expect(pnlSummary(result)).not.toContain('(before)');
});
