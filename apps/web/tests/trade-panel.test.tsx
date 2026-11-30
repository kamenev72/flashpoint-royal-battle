import React,{useState} from 'react';
import {test,expect,afterEach,beforeEach,vi} from 'vitest';
import {render,screen,cleanup,fireEvent,act,within} from '@testing-library/react';
import type {ImmutableTerms} from '@flashpoint/client';
import {TradePanel,canonicalUsdc,type TradePanelProps} from '../src/purchases/trade-panel';
import type {PurchaseDraft,ReviewSnapshot} from '../src/purchases/trade-types';

const terms:ImmutableTerms={question:'Will England win?',period:'full',rules:'Synthetic rules',outcomes:[{index:0,label:'England'},{index:1,label:'France'}],score:null,evidence:'simulated',termsHash:'terms',marketId:'market'};
const first:ReviewSnapshot={fingerprint:'a',question:terms.question,outcomeLabel:'England',referrer:null,gross:2_000_001n,fee:20_001n,net:1_980_000n,quotedShares:2n<<64n,minShares:1n<<64n,averagePrice:1_000_000n,impactBps:100n,payoutIfWinsNow:3_960_000n,payoutDelta:3_960_000n,multiplierBps:19799n,averagePriceMicroPerShare:1_000_000n,coldOutcome:true,solFee:5000n,rent:20000n,solTotal:25000n,solCap:25000n,payerLamports:100000n,wallet:'wallet',network:'local',mint:'mint',terms:'terms',asOf:'finalized slot 10',toleranceBps:1000};
const props=(extra:Partial<TradePanelProps>={}):TradePanelProps=>({terms,disabledReason:null,review:first,currentFingerprint:'a',onQuote:async()=>{},onChange:()=>{},onSign:async()=>{},pending:false,...extra});
const buy=()=>screen.getByRole('button',{name:/^Buy England/});
const amount=()=>screen.getByRole('textbox',{name:'Amount USDC'});
const tick=async(ms:number)=>{await act(async()=>{vi.advanceTimersByTime(ms);});};
beforeEach(()=>{vi.useFakeTimers();localStorage.clear();});
afterEach(()=>{cleanup();vi.useRealTimers();vi.restoreAllMocks();});

test('one_click_from_summary_to_wallet_signs_first_captured_object_without_auto_sign',async()=>{
 const signed:ReviewSnapshot[]=[];render(<TradePanel {...props({onSign:async r=>{signed.push(r);}})}/>);await tick(1000);expect(signed).toHaveLength(0);
 fireEvent.click(buy());await act(async()=>{});expect(signed).toHaveLength(1);expect(signed[0]).toEqual(first);expect(Object.isFrozen(signed[0])).toBe(true);
});
test('summary_has_at_most_six_rows_and_exact_gross_contingent_copy_closed_details',()=>{
 render(<TradePanel {...props()}/>);const summary=screen.getByRole('region',{name:'Purchase summary'});expect(summary.querySelectorAll('dt').length).toBe(5);expect(screen.getByRole('button',{name:'Max slippage 10 %'})).toBeTruthy();expect(within(summary).getByText('$2.000001')).toBeTruthy();expect(within(summary).getByText(/If England wins/)).toBeTruthy();expect(screen.getByText(/You'd be first/)).toBeTruthy();expect(screen.queryByText(/To win/)).toBeNull();expect(screen.getByText('Transaction details').closest('details')?.open).toBe(false);expect(screen.getByText('No selling before resolution · payout comes from the resolved pool')).toBeTruthy();
});
test.each([{gross:3_000_001n,net:2_980_000n},{solFee:6000n,solTotal:26000n,solCap:26000n},{payoutIfWinsNow:4_000_000n}])('same_fingerprint_changed_summary_cannot_sign_case_%#',delta=>{
 const signed=vi.fn(async(_r:ReviewSnapshot)=>{}),ui=render(<TradePanel {...props({onSign:signed})}/>);ui.rerender(<TradePanel {...props({review:{...first,...delta},onSign:signed})}/>);fireEvent.click(buy());expect(signed).not.toHaveBeenCalled();expect(buy().hasAttribute('disabled')).toBe(true);
});
test('same_fingerprint_changed_referrer_cannot_sign_displayed_summary',()=>{
 const signed=vi.fn(async(_r:ReviewSnapshot)=>{}),ui=render(<TradePanel {...props({onSign:signed})}/>);ui.rerender(<TradePanel {...props({review:{...first,referrer:'other'},onSign:signed})}/>);fireEvent.click(buy());expect(signed).not.toHaveBeenCalled();
});
test('external_requote_requires_fresh_click_after_at_least_500ms',async()=>{
 const signed=vi.fn(async(_r:ReviewSnapshot)=>{}),ui=render(<TradePanel {...props({onSign:signed})}/>);const next={...first,fingerprint:'b',gross:3_000_001n,net:2_980_000n};ui.rerender(<TradePanel {...props({review:next,currentFingerprint:'b',onSign:signed})}/>);
 const button=screen.getByRole('button',{name:'Price changed — review'});fireEvent.click(button);await tick(499);expect(button.hasAttribute('disabled')).toBe(true);expect(signed).not.toHaveBeenCalled();await tick(1);expect(buy().hasAttribute('disabled')).toBe(false);expect(signed).not.toHaveBeenCalled();fireEvent.click(buy());await act(async()=>{});expect(signed.mock.calls[0]?.[0]).toEqual(next);
});
test('inputs_and_autoquote_locked_while_wallet_pending_and_doubleclick_once',async()=>{
 let release!:()=>void;const wait=new Promise<void>(r=>{release=r;}),signed=vi.fn(async(_r:ReviewSnapshot)=>wait),quote=vi.fn(async()=>{});render(<TradePanel {...props({onSign:signed,onQuote:quote})}/>);
 const button=buy();fireEvent.click(button);fireEvent.click(button);expect(signed).toHaveBeenCalledTimes(1);expect(amount().hasAttribute('disabled')).toBe(true);expect(screen.getByRole('radio',{name:'France'}).hasAttribute('disabled')).toBe(true);expect(screen.getByRole('button',{name:'+5'}).hasAttribute('disabled')).toBe(true);expect(screen.getByRole('button',{name:'Trade settings'}).hasAttribute('disabled')).toBe(true);fireEvent.change(amount(),{target:{value:'9'}});await tick(800);expect(quote).not.toHaveBeenCalled();await act(async()=>{release();});
});
function Harness({quotes,signs}:{quotes:PurchaseDraft[];signs:ReviewSnapshot[]}){
 const [review,setReview]=useState<ReviewSnapshot|null>(null);
 return <TradePanel {...props({review,currentFingerprint:review?.fingerprint??null,onChange:()=>setReview(null),onQuote:async draft=>{quotes.push(draft);setReview({...first,fingerprint:String(quotes.length),gross:draft.gross,fee:1n,net:draft.gross-1n,outcomeLabel:terms.outcomes[draft.outcome]!.label,toleranceBps:draft.toleranceBps});},onSign:async r=>{signs.push(r);}})}/>;
}
test('amount_outcome_slippage_invalidate_and_requote_after_400ms_without_review_loop',async()=>{
 const quotes:PurchaseDraft[]=[],signs:ReviewSnapshot[]=[];render(<Harness quotes={quotes} signs={signs}/>);await tick(1000);expect(quotes).toHaveLength(0);fireEvent.change(amount(),{target:{value:'2.000001'}});await tick(399);expect(quotes).toHaveLength(0);await tick(1);expect(quotes[0]?.gross).toBe(2_000_001n);await tick(1000);expect(quotes).toHaveLength(1);
 fireEvent.click(screen.getByRole('radio',{name:'France'}));expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();await tick(400);expect(quotes[1]?.outcome).toBe(1);
 fireEvent.click(screen.getByRole('button',{name:'Trade settings'}));fireEvent.click(screen.getByRole('button',{name:'5 %'}));fireEvent.click(screen.getByRole('button',{name:'Done'}));await tick(400);expect(quotes[2]?.toleranceBps).toBe(500);expect(signs).toHaveLength(0);
});
test('obsolete_quote_rejection_is_silent',async()=>{
 let reject!:(e:Error)=>void;const quote=vi.fn(()=>new Promise<void>((_,r)=>{reject=r;}));render(<TradePanel {...props({review:null,currentFingerprint:null,onQuote:quote})}/>);fireEvent.change(amount(),{target:{value:'2'}});await tick(400);fireEvent.change(amount(),{target:{value:'3'}});await act(async()=>{reject(Error('obsolete identity'));});expect(screen.queryByRole('alert')).toBeNull();
});
test('comma_correction_and_quick_amount_are_exact',async()=>{
 const quotes:PurchaseDraft[]=[];render(<Harness quotes={quotes} signs={[]}/>);fireEvent.change(amount(),{target:{value:'2,5'}});await tick(400);expect(screen.getByRole('alert').textContent).toMatch(/Use a dot/);expect(quotes).toHaveLength(0);fireEvent.change(amount(),{target:{value:'0.000001'}});fireEvent.click(screen.getByRole('button',{name:'+25'}));await tick(400);expect(quotes[0]?.gross).toBe(25_000_001n);
});
test('missing_fees_disable_buy_with_human_reason',()=>{render(<TradePanel {...props({review:{...first,solFee:null}})}/>);const button=screen.getByRole('button',{name:'Buy England'});expect(button.hasAttribute('disabled')).toBe(true);expect(screen.getByRole('status').textContent).toBe('Network fee unavailable — retry');});
test('paused_preserves_draft_and_focus_then_observed_resume_retries_stale_quote',async()=>{
 let attempts=0;const quote=async()=>{attempts++;if(attempts===1)throw Error('Stale');};const ui=render(<TradePanel {...props({review:null,currentFingerprint:null,marketState:'paused',disabledReason:'Market paused',onQuote:quote})}/>);amount().focus();fireEvent.change(amount(),{target:{value:'2'}});await tick(400);expect(attempts).toBe(0);expect((amount() as HTMLInputElement).value).toBe('2');expect(document.activeElement).toBe(amount());
 ui.rerender(<TradePanel {...props({review:null,currentFingerprint:null,marketState:'open',onQuote:quote})}/>);await tick(400);expect(screen.getByRole('button',{name:'Updating price…'})).toBeTruthy();expect(screen.queryByRole('alert')).toBeNull();await tick(400);expect(attempts).toBe(2);
});
test('unsafe_quote_error_is_not_resume_retry_or_raw_identity',async()=>{
 const quote=vi.fn(async()=>{throw Error('unsafe raw wallet identity');});render(<TradePanel {...props({review:null,currentFingerprint:null,onQuote:quote})}/>);fireEvent.change(amount(),{target:{value:'2'}});await tick(400);await tick(1000);expect(quote).toHaveBeenCalledTimes(1);expect(screen.getByRole('alert').textContent).toBe('Price unavailable. Check your purchase and try again.');expect(screen.queryByText(/raw wallet/)).toBeNull();
});
test('unknown_and_retained_reservation_project_check_status_without_buy',()=>{
 const track=vi.fn(async(_id:string)=>{});render(<TradePanel {...props({retainedOperation:{id:'original',state:'UNKNOWN'},onTrack:track})}/>);expect(screen.queryByRole('button',{name:/^Buy /})).toBeNull();fireEvent.click(screen.getByRole('button',{name:'Check status'}));expect(track).toHaveBeenCalledWith('original');
});
test('both_settings_triggers_share_dialog_and_return_focus',async()=>{
 render(<TradePanel {...props()}/>);for(const name of ['Trade settings','Max slippage 10 %']){const trigger=screen.getByRole('button',{name});trigger.focus();fireEvent.click(trigger);expect(screen.getAllByRole('dialog')).toHaveLength(1);fireEvent.click(screen.getByRole('button',{name:'Done'}));await tick(0);expect(document.activeElement).toBe(trigger);}
});
test.each(['null','another_fingerprint'] as const)('panel_first_snapshot_survives_%s_and_refuses_altered_same_fingerprint',async interruption=>{
 const signed=vi.fn(async(_r:ReviewSnapshot)=>{}),ui=render(<TradePanel {...props({onSign:signed})}/>);
 const next=interruption==='null'?null:{...first,fingerprint:'b'};ui.rerender(<TradePanel {...props({review:next,currentFingerprint:next?.fingerprint??null,onSign:signed})}/>);
 if(next===null)expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();
 ui.rerender(<TradePanel {...props({review:{...first,gross:3_000_001n,net:2_980_000n},onSign:signed})}/>);await tick(500);
 expect(buy().hasAttribute('disabled')).toBe(true);fireEvent.click(buy());expect(signed).not.toHaveBeenCalled();
});
test('panel_summary_renders_authenticated_cashback_beside_fee_and_signs_exact_snapshot',async()=>{
 const referred={...first,referrer:'11111111111111111111111111111111',cashback:1234n},signed=vi.fn(async(_r:ReviewSnapshot)=>{});
 render(<TradePanel {...props({review:referred,onSign:signed})}/>);const summary=screen.getByRole('region',{name:'Purchase summary'});
 expect(within(summary).getByText('Fee').nextElementSibling?.textContent).toBe('$0.020001 · $0.001234 cashback');expect(summary.querySelectorAll('dt')).toHaveLength(5);
 fireEvent.click(buy());await act(async()=>{});expect(signed).toHaveBeenCalledTimes(1);expect(signed.mock.calls[0]?.[0]).toEqual(referred);expect(Object.isFrozen(signed.mock.calls[0]?.[0])).toBe(true);
});
test.each([{referrer:null,cashback:1234n},{referrer:'11111111111111111111111111111111'}])('panel_summary_omits_cashback_without_referrer_and_authenticated_field_case_%#',delta=>{
 render(<TradePanel {...props({review:{...first,...delta}})}/>);expect(screen.getByRole('region',{name:'Purchase summary'}).textContent).not.toMatch(/cashback/);
});
test('panel_same_fingerprint_changed_cashback_cannot_sign',()=>{
 const referred={...first,referrer:'11111111111111111111111111111111',cashback:1234n},signed=vi.fn(async(_r:ReviewSnapshot)=>{}),ui=render(<TradePanel {...props({review:referred,onSign:signed})}/>);
 ui.rerender(<TradePanel {...props({review:{...referred,cashback:1235n},onSign:signed})}/>);expect(buy().hasAttribute('disabled')).toBe(true);fireEvent.click(buy());expect(signed).not.toHaveBeenCalled();
});
test('panel_exact_sdk_stale_literal_after_observed_resume_shows_updating_and_retries',async()=>{
 let attempts=0;const quote=async()=>{attempts++;if(attempts===1)throw Error('Stale, paused, or invalid input');};
 const ui=render(<TradePanel {...props({review:null,currentFingerprint:null,marketState:'paused',disabledReason:'Market paused',onQuote:quote})}/>);fireEvent.change(amount(),{target:{value:'2'}});await tick(400);expect(attempts).toBe(0);
 ui.rerender(<TradePanel {...props({review:null,currentFingerprint:null,marketState:'open',onQuote:quote})}/>);await tick(400);expect(screen.getByRole('button',{name:'Updating price…'})).toBeTruthy();expect(screen.queryByRole('alert')).toBeNull();expect(attempts).toBe(1);await tick(400);expect(attempts).toBe(2);
});
test.each([undefined,'open'] as const)('panel_exact_sdk_stale_literal_without_resume_remains_error_case_%#',async marketState=>{
 const quote=vi.fn(async()=>{throw Error('Stale, paused, or invalid input');});render(<TradePanel {...props({review:null,currentFingerprint:null,marketState,onQuote:quote})}/>);fireEvent.change(amount(),{target:{value:'2'}});await tick(400);await tick(1000);
 expect(quote).toHaveBeenCalledTimes(1);expect(screen.getByRole('alert').textContent).toBe('Price unavailable. Check your purchase and try again.');expect(screen.queryByRole('button',{name:'Updating price…'})).toBeNull();
});
test('panel_unsafe_quote_error_after_resume_is_not_retried',async()=>{
 const quote=vi.fn(async()=>{throw Error('unsafe raw wallet identity');}),ui=render(<TradePanel {...props({review:null,currentFingerprint:null,marketState:'paused',disabledReason:'Market paused',onQuote:quote})}/>);fireEvent.change(amount(),{target:{value:'2'}});
 ui.rerender(<TradePanel {...props({review:null,currentFingerprint:null,marketState:'open',onQuote:quote})}/>);await tick(400);await tick(1000);expect(quote).toHaveBeenCalledTimes(1);expect(screen.getByRole('alert').textContent).toBe('Price unavailable. Check your purchase and try again.');expect(screen.queryByText(/raw wallet/)).toBeNull();
});

test('external_quote_revision_autoquote_cools_without_losing_reactive_review',async()=>{
 const signed=vi.fn(async(_r:ReviewSnapshot)=>{});let quotes=0;
 function RevisionHarness(){
  const [review,setReview]=useState<ReviewSnapshot|null>(null),[revision,setRevision]=useState(0);
  return <><button onClick={()=>{setReview(null);setRevision(v=>v+1);}}>External context</button><TradePanel {...props({review,currentFingerprint:review?.fingerprint??null,quoteRevision:revision,onChange:()=>{setReview(null);setRevision(v=>v+1);},onQuote:async draft=>{quotes++;setReview({...first,fingerprint:String(quotes),gross:draft.gross,fee:1n,net:draft.gross-1n});},onSign:signed})}/></>;
 }
 render(<RevisionHarness/>);fireEvent.change(amount(),{target:{value:'2.000001'}});await tick(400);expect(buy().hasAttribute('disabled')).toBe(false);expect(quotes).toBe(1);
 fireEvent.click(screen.getByRole('button',{name:'External context'}));expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();await tick(400);
 const cooling=screen.getByRole('button',{name:'Price changed — review'});expect(cooling.hasAttribute('disabled')).toBe(true);expect(screen.getByRole('region',{name:'Purchase summary'})).toBeTruthy();fireEvent.click(cooling);await tick(499);expect(cooling.hasAttribute('disabled')).toBe(true);expect(signed).not.toHaveBeenCalled();await tick(1);expect(buy().hasAttribute('disabled')).toBe(false);expect(signed).not.toHaveBeenCalled();fireEvent.click(buy());await act(async()=>{});expect(signed).toHaveBeenCalledTimes(1);expect(signed.mock.calls[0]?.[0].fingerprint).toBe('2');
});

test('display_labels_never_rewrite_first_captured_canonical_summary',async()=>{
 const canonical={...terms,question:'Canonical Participant question',outcomes:[{index:0,label:'Participant 1'},{index:1,label:'Participant 2'}]},snapshot={...first,question:canonical.question,outcomeLabel:'Participant 1'},signed=vi.fn(async(_snapshot:ReviewSnapshot)=>{});
 render(<TradePanel {...props({terms:canonical,review:snapshot,onSign:signed,displayQuestion:'Who scores next?',outcomeLabels:[{index:0,label:'Team 1'},{index:1,label:'Team 2'}]})}/>);
 expect(screen.getByRole('heading',{name:'Buy Team 1'})).toBeTruthy();expect(screen.getByRole('radio',{name:'Team 1'})).toBeTruthy();expect(screen.getByRole('button',{name:'Buy Team 1'})).toBeTruthy();
 expect(screen.getByText('Transaction details').closest('details')?.textContent).toContain('Participant 1');fireEvent.click(screen.getByRole('button',{name:'Buy Team 1'}));await act(async()=>{});
 expect(signed).toHaveBeenCalledTimes(1);expect(signed.mock.calls[0]![0]).toEqual(snapshot);expect(Object.isFrozen(signed.mock.calls[0]![0])).toBe(true);expect(canonical.outcomes[0]!.label).toBe('Participant 1');
});
test('requested_outcome_uses_existing_change_and_quote_invalidation',async()=>{
 const quote=vi.fn(async(_draft:PurchaseDraft)=>{}),change=vi.fn(),ui=render(<TradePanel {...props({review:null,currentFingerprint:null,onQuote:quote,onChange:change,requestedOutcome:0})}/>);
 fireEvent.change(amount(),{target:{value:'2.000001'}});await tick(400);expect(quote.mock.calls[0]![0].outcome).toBe(0);
 ui.rerender(<TradePanel {...props({review:null,currentFingerprint:null,onQuote:quote,onChange:change,requestedOutcome:1})}/>);expect(screen.getByRole('radio',{name:'France'}).getAttribute('aria-checked')).toBe('true');await tick(400);expect(quote.mock.calls[1]![0].outcome).toBe(1);expect(change).toHaveBeenCalledTimes(2);
});
test('pending_requested_outcome_is_discarded_without_deferred_replay',async()=>{
 const change=vi.fn(),quote=vi.fn(async()=>{}),ui=render(<TradePanel {...props({requestedOutcome:0,onChange:change,onQuote:quote,pending:true})}/>);
 ui.rerender(<TradePanel {...props({requestedOutcome:1,onChange:change,onQuote:quote,pending:true})}/>);ui.rerender(<TradePanel {...props({requestedOutcome:1,onChange:change,onQuote:quote,pending:false})}/>);await tick(1000);
 expect(screen.getByRole('radio',{name:'England'}).getAttribute('aria-checked')).toBe('true');expect(change).not.toHaveBeenCalled();expect(quote).not.toHaveBeenCalled();
});

test('excess_precision_requires_explicit_correction_then_draft_edit_revokes_summary',async()=>{
 const quotes:PurchaseDraft[]=[],signs:ReviewSnapshot[]=[];render(<Harness quotes={quotes} signs={signs}/>);
 fireEvent.change(amount(),{target:{value:'0.0000001'}});await tick(400);
 expect(screen.getByRole('alert').textContent).toBe('Check amount, outcome and tolerance');expect(quotes).toHaveLength(0);expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();expect(screen.queryByRole('button',{name:/^Buy /})).toBeNull();
 fireEvent.change(amount(),{target:{value:'0.400001'}});await tick(400);
 expect(screen.queryByRole('alert')).toBeNull();expect(quotes[0]?.gross).toBe(400001n);expect(within(screen.getByRole('region',{name:'Purchase summary'})).getByText('$0.400001')).toBeTruthy();expect((amount() as HTMLInputElement).value).toBe('0.400001');
 fireEvent.change(amount(),{target:{value:'0.500001'}});expect(screen.queryByRole('region',{name:'Purchase summary'})).toBeNull();expect(signs).toHaveLength(0);
});


test('refusal_keeps_short_buy_action_and_adjacent_reason_without_signing',()=>{
 const signed=vi.fn(async(_snapshot:ReviewSnapshot)=>{});render(<TradePanel {...props({disabledReason:'Wallet signing unavailable',onSign:signed})}/>);
 const button=screen.getByRole('button',{name:'Buy England'});expect(button.hasAttribute('disabled')).toBe(true);const reason=screen.getByRole('status');expect(reason.textContent).toBe('Connect a wallet that supports separate signing');expect(button.getAttribute('aria-describedby')).toBe(reason.id);
 fireEvent.click(button);expect(signed).not.toHaveBeenCalled();
});

test('ds33_quote_rows_show_dash_without_verified_quote_and_exact_values_with_one',()=>{
 const ui=render(<TradePanel {...props({review:null,currentFingerprint:null})}/>);const quote=document.querySelector('.ticket-quote')!;
 expect(within(quote as HTMLElement).getByText('Tokens').nextElementSibling?.textContent).toBe('—');expect(within(quote as HTMLElement).getByText('Avg price').nextElementSibling?.textContent).toBe('—');expect(quote.textContent).not.toMatch(/\b0(\.0+)?\b/);
 ui.rerender(<TradePanel {...props()}/>);
 expect(within(quote as HTMLElement).getByText('Tokens').nextElementSibling?.textContent).toBe('2,000');expect(within(quote as HTMLElement).getByText('Avg price').nextElementSibling?.textContent).toBe('1.000 USDC / 1K tokens');
});
test('ds33_outcome_prices_only_from_supplied_verified_map_else_dash',()=>{
 const ui=render(<TradePanel {...props()}/>);expect(screen.getByRole('radio',{name:'England'}).textContent).toContain('—');expect(screen.getByRole('radio',{name:'France'}).textContent).toContain('—');
 ui.rerender(<TradePanel {...props({outcomePrices:new Map([[0,(1n<<64n)*1842n/1000n+1n]])})}/>);expect(screen.getByRole('radio',{name:'England'}).textContent).toContain('1.842');expect(screen.getByRole('radio',{name:'France'}).textContent).toContain('—');
});
test('ds33_no_max_chip_without_verified_balance_and_header_has_no_question_repeat',()=>{
 render(<TradePanel {...props({displayQuestion:'Will England win?'})}/>);expect(screen.queryByRole('button',{name:/^Max$/})).toBeNull();expect(screen.queryByText(/Balance/)).toBeNull();
 expect(screen.getByRole('region',{name:'Purchase'}).querySelector('fieldset')!.textContent).not.toContain('Will England win?');
 expect(['+5','+10','+25'].map(name=>screen.getByRole('button',{name}).textContent)).toEqual(['+5','+10','+25']);
});
test('ds33_settings_overlay_shows_min_shares_from_verified_quote_fee_and_quick_amounts_that_add_exactly',async()=>{
 const quotes:PurchaseDraft[]=[];render(<Harness quotes={quotes} signs={[]}/>);
 fireEvent.click(screen.getByRole('button',{name:'Trade settings'}));let dialog=screen.getByRole('dialog',{name:'Trade settings'});
 expect(within(dialog).getByText('Min. tokens').nextElementSibling?.textContent).toBe('—');expect(within(dialog).getByText('Fee 2%')).toBeTruthy();
 fireEvent.change(within(dialog).getByRole('textbox',{name:'Quick amount 1'}),{target:{value:'7'}});
 fireEvent.change(within(dialog).getByRole('textbox',{name:'Quick amount 2'}),{target:{value:'0.5'}});expect(within(dialog).getByRole('textbox',{name:'Quick amount 2'}).getAttribute('aria-invalid')).toBe('true');
 fireEvent.click(within(dialog).getByRole('button',{name:'Done'}));await tick(0);
 expect(screen.getByRole('button',{name:'+7'})).toBeTruthy();expect(screen.getByRole('button',{name:'+10'})).toBeTruthy();
 fireEvent.change(amount(),{target:{value:'0.000001'}});fireEvent.click(screen.getByRole('button',{name:'+7'}));await tick(400);expect(quotes[0]?.gross).toBe(7_000_001n);
 fireEvent.click(screen.getByRole('button',{name:'Trade settings'}));dialog=screen.getByRole('dialog',{name:'Trade settings'});
 expect(within(dialog).getByText('Min. tokens').nextElementSibling?.textContent).toBe('1,000');
 fireEvent.click(within(dialog).getByRole('button',{name:'Reset to defaults'}));fireEvent.click(within(dialog).getByRole('button',{name:'Done'}));await tick(0);
 expect(screen.queryByRole('button',{name:'+7'})).toBeNull();expect(screen.getByRole('button',{name:'+5'})).toBeTruthy();
});
test('ds33_blocked_ticket_has_exactly_one_live_reason_and_note_precedes_cta_in_reading_order',()=>{
 render(<TradePanel {...props({review:null,currentFingerprint:null,marketState:'paused',disabledReason:'Market paused'})}/>);
 const region=screen.getByRole('region',{name:'Purchase'});expect(within(region).getAllByRole('status')).toHaveLength(1);expect(within(region).queryAllByRole('alert')).toHaveLength(0);
 const note=screen.getByText('No selling before resolution · payout comes from the resolved pool'),cta=region.querySelector('button.glass-cta')!;
 expect(note.compareDocumentPosition(cta)&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();expect(cta.hasAttribute('disabled')).toBe(true);
});
test('ds33_payout_estimate_above_cta_from_payout_owner_fields_only',()=>{
 const ui=render(<TradePanel {...props({review:null,currentFingerprint:null})}/>);const empty=document.querySelector('.ticket-payout')!;expect(empty.textContent).toContain('If England wins');expect(empty.textContent).toContain('Payout now');expect(empty.textContent).not.toMatch(/updates live|minimum|nobody else/);expect(empty.querySelector('.ticket-payout-value')?.textContent).toBe('—');
 ui.rerender(<TradePanel {...props()}/>);let block=within(screen.getByRole('region',{name:'Purchase summary'})).getByText(/If England wins/).closest('.ticket-payout')!;
 // first buy: ≈ payout, +$gain · ×multiple by the one multiple rule (half-up of the quote's bps; FP-060 step 5)
 expect(block.querySelector('.ticket-payout-value')?.textContent).toBe('≈ 3.96');expect(block.querySelector('.ticket-payout-value')?.getAttribute('data-tone')).toBe('positive');expect(block.getAttribute('title')).toMatch(/dilute it; the final payout is set at settlement/);expect(block.querySelector('.ticket-payout-sub')?.textContent).toBe('+$1.96 · ×1.98');
 ui.rerender(<TradePanel {...props({review:{...first,multiplierBps:null,payoutIfWinsNow:9_000_000n,payoutDelta:2_500_000n}})}/>);block=within(screen.getByRole('region',{name:'Purchase summary'})).getByText(/If England wins/).closest('.ticket-payout')!;
 expect(block.querySelector('.ticket-payout-value')?.textContent).toBe('≈ 2.50');expect(block.querySelector('.ticket-payout-sub')?.textContent).toBe('from this buy · Your total ≈ 9.00');expect(block.querySelector('.ticket-payout-value')?.getAttribute('data-tone')).toBe('neutral');
 const cta=screen.getByRole('region',{name:'Purchase'}).querySelector('button.glass-cta')!;expect(block.compareDocumentPosition(cta)&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});
test('ds34_ticket_never_says_updates_live_and_prices_carry_their_unit',()=>{
 const ui=render(<TradePanel {...props({payoutLive:true,outcomePrices:new Map([[0,(1n<<64n)*1842n/1000n+1n]])})}/>);
 expect(document.querySelector('.ticket-payout')!.textContent).toContain('Payout now');expect(document.querySelector('.ticket-payout')!.textContent).not.toContain('updates live');
 expect(within(document.querySelector('.ticket-quote') as HTMLElement).getByText('Avg price').nextElementSibling?.textContent).toBe('1.000 USDC / 1K tokens');
 const england=screen.getByRole('radio',{name:'England'});expect(england.getAttribute('title')).toBe('Curve price 1.842 USDC per 1K tokens');expect(document.getElementById(england.getAttribute('aria-describedby')!)?.textContent).toBe('1.842 curve price USDC / 1K tokens');
 expect(document.getElementById(screen.getByRole('radio',{name:'France'}).getAttribute('aria-describedby')!)?.textContent).toBe('— curve price unavailable');
 ui.rerender(<TradePanel {...props({payoutLive:true,marketState:'paused'})}/>);expect(document.querySelector('.ticket-payout')!.textContent).not.toContain('updates live');
 ui.rerender(<TradePanel {...props({payoutLive:false})}/>);expect(document.querySelector('.ticket-payout')!.textContent).not.toContain('updates live');
});
test('ds34_confirming_then_bought_only_after_owner_confirmation_and_never_for_unknown',async()=>{
 const signed=vi.fn(async(_r:ReviewSnapshot)=>{});
 const ui=render(<TradePanel {...props({retainedOperation:{id:'op',state:'processed'},onTrack:async()=>{}})}/>);
 const confirming=screen.getByRole('button',{name:'Confirming…'});expect(confirming.hasAttribute('disabled')).toBe(true);expect(confirming.getAttribute('aria-busy')).toBe('true');expect(screen.getByRole('button',{name:'Check status'})).toBeTruthy();
 ui.rerender(<TradePanel {...props({retainedOperation:{id:'op',state:'UNKNOWN'},onTrack:async()=>{}})}/>);expect(screen.queryByRole('button',{name:'Confirming…'})).toBeNull();expect(screen.queryByText(/Bought/)).toBeNull();
 ui.rerender(<TradePanel {...props({onSign:signed,confirmedPurchase:{id:'op',outcomeLabel:'England',shares:1301n*(1n<<64n)/100n+1n}})}/>);
 const cta=screen.getByRole('region',{name:'Purchase'}).querySelector('button.glass-cta')!;expect(cta.textContent).toBe('✓ Bought');expect(cta.getAttribute('aria-label')).toBe('✓ Bought 13,010 England tokens');expect(cta.hasAttribute('data-done')).toBe(true);expect(cta.hasAttribute('disabled')).toBe(true);
 expect(screen.getByRole('status').textContent).toBe('Purchase confirmed. Bought 13,010 England tokens');expect(screen.getByRole('status').classList.contains('ui-visually-hidden')).toBe(false);
 fireEvent.click(cta);expect(signed).not.toHaveBeenCalled();expect(screen.getAllByRole('status')).toHaveLength(1);
 await tick(2000);expect(cta.textContent).toBe('Buy England');expect(cta.hasAttribute('data-done')).toBe(false);
 ui.rerender(<TradePanel {...props({onSign:signed,confirmedPurchase:{id:'op',outcomeLabel:'England',shares:null}})}/>);expect(cta.textContent).toBe('Buy England');
});
test('ds34_celebrated_purchase_never_replays_on_remount_or_market_switch',()=>{
 const first=render(<TradePanel {...props({confirmedPurchase:{id:'remount-x',outcomeLabel:'England'}})}/>);expect(screen.getByRole('region',{name:'Purchase'}).querySelector('button.glass-cta')!.textContent).toBe('✓ Bought');first.unmount();
 render(<TradePanel {...props({confirmedPurchase:{id:'remount-x',outcomeLabel:'England'}})}/>);expect(screen.getByRole('region',{name:'Purchase'}).querySelector('button.glass-cta')!.textContent).toBe('Buy England');expect(screen.queryByRole('status')).toBeNull();
});
test('ds34_signed_record_keeps_retained_copy_without_confirming_spinner',()=>{
 render(<TradePanel {...props({retainedOperation:{id:'signed-op',state:'signed'},onTrack:async()=>{}})}/>);expect(screen.queryByRole('button',{name:'Confirming…'})).toBeNull();expect(screen.getByText(/Previous progress is retained/)).toBeTruthy();expect(screen.getByRole('button',{name:'Check status'})).toBeTruthy();
});
test('wave3_quick_amounts_write_the_canonical_exact_string',async()=>{
 const quotes:PurchaseDraft[]=[];render(<Harness quotes={quotes} signs={[]}/>);
 fireEvent.click(screen.getByRole('button',{name:'+5'}));fireEvent.click(screen.getByRole('button',{name:'+10'}));expect((amount() as HTMLInputElement).value).toBe('15');
 fireEvent.change(amount(),{target:{value:'0.5'}});fireEvent.click(screen.getByRole('button',{name:'+25'}));expect((amount() as HTMLInputElement).value).toBe('25.5');
 fireEvent.change(amount(),{target:{value:'0.000001'}});fireEvent.click(screen.getByRole('button',{name:'+5'}));expect((amount() as HTMLInputElement).value).toBe('5.000001');await tick(400);expect(quotes.at(-1)?.gross).toBe(5_000_001n);
 expect(canonicalUsdc(0n)).toBe('0');expect(canonicalUsdc(15_500_000n)).toBe('15.5');expect(canonicalUsdc(1_234_567_000_001n)).toBe('1234567.000001');
});
test('wave3_slippage_chip_sits_in_the_header_next_to_the_gear',()=>{
 render(<TradePanel {...props()}/>);const header=screen.getByRole('heading',{name:/^Buy/}).closest('header')!;
 expect(within(header).getByRole('button',{name:'Max slippage 10 %'})).toBeTruthy();expect(within(header).getByRole('button',{name:'Trade settings'}).querySelector('circle')).toBeTruthy();
});
