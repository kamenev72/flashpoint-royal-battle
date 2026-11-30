// FP-064 step 5 (quote text): on a rule-1 market (late-buyer bonus) the buy ticket's estimate is the rule-0 pool share
// before the rule. It must not promise 1x (getting back what you paid) or the bonus: no multiple, no +$gain, neutral tone,
// and an explanation that names the rule. Rule 0 keeps its exact strings (production markup digests pin them).
import {afterEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {webcrypto} from 'node:crypto';
import * as g from '@flashpoint/client';
import type {ReadonlyUint8Array} from '@solana/kit';
import type {ImmutableTerms} from '@flashpoint/client';
import vectors from '../../../clients/ts/tests/fixtures/abi-vectors.json';
import {TradePanel,type TradePanelProps} from '../src/purchases/trade-panel';
import type {ReviewSnapshot} from '../src/purchases/trade-types';
import {lateBonusExplanation,lateBonusFlag,payoutExplanation} from '../src/purchases/payout-estimate';
import {admitReview} from '../src/flows/review-admission';
import {nativeRuntimeFixture} from './fixtures/synthetic-wallet';
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();});

// The admitted first-buy review of trade-panel.test.tsx: $2.000001 gross, ≈ $3.96 if England wins now (×1.98).
const terms:ImmutableTerms={question:'Will England win?',period:'full',rules:'Synthetic rules',outcomes:[{index:0,label:'England'},{index:1,label:'France'}],score:null,evidence:'simulated',termsHash:'terms',marketId:'market'};
const first:ReviewSnapshot={fingerprint:'a',question:terms.question,outcomeLabel:'England',referrer:null,gross:2_000_001n,fee:20_001n,net:1_980_000n,quotedShares:2n<<64n,minShares:1n<<64n,averagePrice:1_000_000n,impactBps:100n,payoutIfWinsNow:3_960_000n,payoutDelta:3_960_000n,multiplierBps:19799n,averagePriceMicroPerShare:1_000_000n,coldOutcome:true,solFee:5000n,rent:20000n,solTotal:25000n,solCap:25000n,payerLamports:100000n,wallet:'wallet',network:'local',mint:'mint',terms:'terms',asOf:'finalized slot 10',toleranceBps:1000};
const repeat:ReviewSnapshot={...first,multiplierBps:null,payoutIfWinsNow:9_000_000n,payoutDelta:2_500_000n};
const props=(review:ReviewSnapshot,extra:Partial<TradePanelProps>={}):TradePanelProps=>({terms,disabledReason:null,review,currentFingerprint:review.fingerprint,onQuote:async()=>{},onChange:()=>{},onSign:async()=>{},pending:false,marketState:'open',...extra});
const block=()=>within(screen.getByRole('region',{name:'Purchase summary'})).getByText(/If England wins/).closest('.ticket-payout')!;
const parts=()=>{const b=block();return {text:b.textContent!,title:b.getAttribute('title')!,hidden:b.querySelector('.ui-visually-hidden')!.textContent!,note:b.querySelector('small')!.textContent,value:b.querySelector('.ticket-payout-value')!,sub:b.querySelector('.ticket-payout-sub')!};};
const cta=()=>screen.getByRole('region',{name:'Purchase'}).querySelector<HTMLButtonElement>('button.glass-cta')!;
const PROMISE=/×|\b1x\b|1×|\+\$/;

test('rule1_first_buy_shows_the_pool_share_before_the_rule_without_gain_multiple_or_tone',()=>{
 render(<TradePanel {...props({...first,lateBonus:true})}/>);
 const p=parts();
 expect(p.note).toBe('Estimate now');expect(p.text).not.toContain('Payout now');
 expect(p.value.textContent).toBe('≈ 3.96');expect(p.sub.textContent).toBe('Before late-buyer rule');
 expect(p.value.getAttribute('data-tone')).toBe('neutral');expect(p.sub.className).toBe('ticket-payout-sub change-neutral');
 for(const text of [p.text,p.title,p.hidden])expect(text).not.toMatch(PROMISE);
 expect(p.title).toBe(lateBonusExplanation('England'));expect(p.hidden).toBe(p.title);expect(p.title).toContain('not guaranteed');
 // Nowhere in the ticket: the rule-1 market has no rule-0 multiple or gain left in any title either.
 const panel=screen.getByRole('region',{name:'Purchase'});
 expect(panel.textContent).not.toMatch(PROMISE);expect([...panel.querySelectorAll('[title]')].map(node=>node.getAttribute('title')).join(' ')).not.toMatch(PROMISE);
 // FP-060's real-route rule holds for rule 1 too: no probability and no share wording (fp060-step5-money.test.tsx).
 expect(panel.textContent).not.toMatch(/share|chance|odds|probab/i);
 expect([...panel.querySelectorAll('[title]')].map(node=>node.getAttribute('title')).join(' ')).not.toMatch(/share\b|shares|\/share|probab/i);
});
test('rule1_repeat_buy_keeps_the_position_total_and_says_it_is_before_the_rule',()=>{
 render(<TradePanel {...props({...repeat,lateBonus:true})}/>);
 const p=parts();
 expect(p.note).toBe('Estimate now');expect(p.text).not.toContain('Payout now');
 expect(p.value.textContent).toBe('≈ 2.50');expect(p.sub.textContent).toBe('from this buy · Your total ≈ 9.00 · before late-buyer rule');
 expect(p.value.getAttribute('data-tone')).toBe('neutral');
 for(const text of [p.text,p.title,p.hidden])expect(text).not.toMatch(PROMISE);
 expect(p.title).toContain('not guaranteed');
});
test('rule1_explanation_states_what_the_program_does_and_promises_nothing',()=>{
 const text=lateBonusExplanation('England');
 expect(text).toBe("What this buy gets from the pool if England wins and the market settled now, before this market's late-buyer rule. At settlement up to 20% of each winning buy's profit (more, up to all of it, when needed) goes first to winning buys that would get back less than they paid, then as a bonus, at most its own profit, to profitable winning buys made more than 195 seconds of open market before the market's last pause. The final payout can be lower or higher; getting back what you paid and the bonus are not guaranteed.");
 // programs/market/src/bonus.rs: TAX_Q is the pot rate before the floor raises it, the unpaid pot is never taxed
 // (so the tax is at most 20% unless the floor needs more); HOLD_SECS = 195 counted to the last pause.
 expect(g.BONUS_HOLD_SECS).toBe(195);
 expect(text).not.toMatch(PROMISE);expect(text).not.toMatch(/at least 20%|keep/i);
});
test('rule0_review_without_the_flag_renders_exactly_the_old_strings',()=>{
 const ui=render(<TradePanel {...props(first)}/>);
 let p=parts();
 expect(p.note).toBe('Payout now');expect(p.value.textContent).toBe('≈ 3.96');expect(p.sub.textContent).toBe('+$1.96 · ×1.98');expect(p.value.getAttribute('data-tone')).toBe('positive');
 expect(p.title).toBe(payoutExplanation('England',true));expect(p.hidden).toBe(p.title);expect(p.text).not.toMatch(/Estimate now|late-buyer/);
 ui.rerender(<TradePanel {...props({...repeat,fingerprint:'b'})}/>);p=parts();
 expect(p.note).toBe('Payout now');expect(p.sub.textContent).toBe('from this buy · Your total ≈ 9.00');expect(p.value.getAttribute('data-tone')).toBe('neutral');
});
test('flipping_the_rule_flag_after_display_refuses_the_review',()=>{
 for(const [shown,flipped] of [[{...first,lateBonus:true as const},first],[first,{...first,lateBonus:true as const}]] as const){
  // The flag is part of the displayed identity: the same fingerprint with the other rule is a changed review.
  expect(admitReview(shown,shown,'a')).toBe(true);expect(admitReview(flipped,shown,'a')).toBe(false);
  const signed=vi.fn(async()=>{}),ui=render(<TradePanel {...props(shown,{onSign:signed})}/>);
  expect(cta().disabled).toBe(false);
  ui.rerender(<TradePanel {...props(flipped,{onSign:signed})}/>);
  expect(cta().disabled).toBe(true);fireEvent.click(cta());expect(signed).not.toHaveBeenCalled();
  cleanup();
 }
});

// ── The flag comes from the decoded market rule (purchase-runtime.ts), never from the caller. ──
const vector=(name:string)=>Uint8Array.from(Buffer.from(vectors.vectors.find(v=>v.category==='account'&&v.name===name)!.hex,'hex'));
const ruleOne=(buyChain:Uint8Array,openSecs=0,lastResumeTs=0n)=>g.encodeMarketBonus({rule:g.RULE_LATE_BONUS,finalState:g.BONUS_FINAL_OPEN,openSecs,lastResumeTs,resolvedTs:0n,buyChain,scalars:{tau:0n,k:0n,lam:0n}});
const withReserved=(data:ReadonlyUint8Array,reserved:Uint8Array)=>g.getMarketEncoder().encode({...g.getMarketDecoder().decode(Uint8Array.from(data)),reserved});

test('late_bonus_flag_is_set_only_for_rule_one_and_refuses_an_unknown_rule',()=>{
 const market=g.getMarketDecoder().decode(vector('Market'));
 expect(market.reserved.every(byte=>byte===0)).toBe(true);
 expect(lateBonusFlag(market)).toEqual({});expect('lateBonus' in lateBonusFlag(market)).toBe(false);
 expect(lateBonusFlag({...market,buyCount:1n,reserved:ruleOne(new Uint8Array(32).fill(7))})).toEqual({lateBonus:true});
 const unknown=new Uint8Array(128);unknown[0]=2;
 expect(()=>lateBonusFlag({...market,reserved:unknown})).toThrow();
 // An inconsistent rule-1 layout (buys but an empty chain) is refused too, never shown as rule 0.
 expect(()=>lateBonusFlag({...market,buyCount:1n,reserved:ruleOne(new Uint8Array(32))})).toThrow();
});
test('runtime_review_carries_the_flag_for_a_rule_one_market_and_omits_it_for_rule_zero',async()=>{
 vi.stubGlobal('crypto',webcrypto);
 const zero=await nativeRuntimeFixture(),plain=await zero.runtime.quote(zero.draft,zero.chain);
 expect('lateBonus' in plain.review).toBe(false);expect(plain.review).toMatchObject({payoutIfWinsNow:108n,multiplierBps:10800n});
 // Rule 1: the pre-state market holds one buy (a nonzero chain); the simulated buy appends its record to both chains.
 const f=await nativeRuntimeFixture(),context=f.loaded.context,preChain=new Uint8Array(32).fill(7);
 context.preState={...context.preState,market:{...context.preState.market,data:withReserved(context.preState.market.data,ruleOne(preChain,40,0n))}};
 const record={outcome:0,since:g.openSecsAt(40,0n,1n),shares:1001n,gross:100n};
 const marketReserved=ruleOne(await g.bonusChainStep(preChain,record),40,0n),positionReserved=g.encodePositionChain(await g.bonusChainStep(new Uint8Array(32),record));
 const transport=f.loaded.transport;
 f.loaded.transport=async()=>{
  const response=structuredClone(await transport()),[market,position]=response.value.accounts!;
  if(!market||!position)throw Error('Missing simulated market or position');
  market.data=[Buffer.from(withReserved(Uint8Array.from(Buffer.from(market.data[0],'base64')),marketReserved)).toString('base64'),'base64'];
  const decoded=g.getPositionDecoder().decode(Uint8Array.from(Buffer.from(position.data[0],'base64')));
  position.data=[Buffer.from(g.getPositionEncoder().encode({...decoded,reserved:positionReserved})).toString('base64'),'base64'];
  return response;
 };
 const q=await f.runtime.quote(f.draft,f.chain);
 expect(q.review.lateBonus).toBe(true);expect(q.review).toMatchObject({payoutIfWinsNow:108n,payoutDelta:108n});
 expect(q.review.fingerprint).toBe(q.prepared.reviewFingerprint);expect(Object.isFrozen(q.review)).toBe(true);expect(f.counts()).toEqual({signs:0,reserves:0});
});
test('runtime_gives_no_review_for_an_unknown_rule_byte',async()=>{
 vi.stubGlobal('crypto',webcrypto);
 const f=await nativeRuntimeFixture(),context=f.loaded.context,unknown=new Uint8Array(128);unknown[0]=2;
 context.preState={...context.preState,market:{...context.preState.market,data:withReserved(context.preState.market.data,unknown)}};
 let simulations=0;const transport=f.loaded.transport;f.loaded.transport=async()=>{simulations++;return transport();};
 await expect(f.runtime.quote(f.draft,f.chain)).rejects.toThrow('Unsupported market');
 expect(simulations).toBe(0);expect(f.requests).toHaveLength(0);expect(f.counts()).toEqual({signs:0,reserves:0});
});
