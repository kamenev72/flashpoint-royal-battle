import React from 'react';
import {test,expect,afterEach,vi} from 'vitest';
import {render,screen,cleanup,fireEvent,waitFor,within} from '@testing-library/react';
function ReviewPanel({review,currentFingerprint,onSign}:{review:ReviewSnapshot;currentFingerprint:string|null;onSign:(review:ReviewSnapshot)=>Promise<void>}){
 return <TradePanel terms={null} referrer={review.referrer} disabledReason={null} review={review} currentFingerprint={currentFingerprint} onQuote={async()=>{}} onChange={()=>{}} onSign={onSign} pending={false}/>;
}
function tradeCta(){return screen.getByRole('region',{name:'Purchase'}).querySelector<HTMLButtonElement>('button.glass-cta')!;}
function transactionDetails(){return screen.getByText('Transaction details').closest('details')!;}

import {TradePanel} from '../src/purchases/trade-panel';
import type {ReviewSnapshot} from '../src/purchases/trade-types';
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();localStorage.clear();});
const review:ReviewSnapshot={fingerprint:'a'.repeat(64),question:'Synthetic local question',outcomeLabel:'Yes',referrer:null,gross:400001n,fee:4001n,net:396000n,quotedShares:1n<<64n,minShares:18000000000000000000n,averagePrice:null,impactBps:null,solFee:5000n,rent:0n,solTotal:5000n,solCap:5000n,payerLamports:100000n,wallet:'wallet',network:'local',mint:'mint',terms:'terms',asOf:'finalized slot 10',toleranceBps:200};
test('unknown_debit_disables_sign',()=>{render(<ReviewPanel review={{...review,solFee:null}} currentFingerprint={review.fingerprint} onSign={async()=>{}}/>);expect(tradeCta().hasAttribute('disabled')).toBe(true);});
test('changed_review_cannot_sign',()=>{let signs=0;const ui=render(<ReviewPanel review={review} currentFingerprint={review.fingerprint} onSign={async()=>{signs++;}}/>);ui.rerender(<ReviewPanel review={review} currentFingerprint={'b'.repeat(64)} onSign={async()=>{signs++;}}/>);expect(tradeCta().hasAttribute('disabled')).toBe(true);expect(signs).toBe(0);});
test('review_shows_exact_debits_unknown_impact_and_separate_units',()=>{render(<ReviewPanel review={review} currentFingerprint={review.fingerprint} onSign={async()=>{}}/>);expect(transactionDetails().hasAttribute('open')).toBe(false);expect(screen.queryByRole('dialog')).toBeNull();expect(screen.getByText('0.400001 USDC')).toBeTruthy();expect(screen.getByText('0.004001 USDC')).toBeTruthy();expect(screen.getByText('0.396000 USDC')).toBeTruthy();expect(within(transactionDetails()).getAllByText('0.000005000 SOL')).toHaveLength(3);expect(screen.getByText('Total SOL')).toBeTruthy();expect(screen.getByText('SOL cap for this purchase')).toBeTruthy();expect(screen.getByText('Payer balance')).toBeTruthy();expect(screen.getByText('Price impact: unknown')).toBeTruthy();});

test('same_fingerprint_changed_debit_cannot_sign',()=>{const ui=render(<ReviewPanel review={review} currentFingerprint={review.fingerprint} onSign={async()=>{}}/>);ui.rerender(<ReviewPanel review={{...review,gross:500001n,net:496000n}} currentFingerprint={review.fingerprint} onSign={async()=>{}}/>);expect(tradeCta().hasAttribute('disabled')).toBe(true);});

test('same_fingerprint_changed_referrer_cannot_sign_the_open_review',()=>{
 const first={...review,referrer:'11111111111111111111111111111111'},signed=vi.fn(async()=>{});
 const ui=render(<ReviewPanel review={first} currentFingerprint={review.fingerprint} onSign={signed}/>);
 expect(screen.getByText(`Referrer: ${first.referrer}`)).toBeTruthy();
 ui.rerender(<ReviewPanel review={{...first,referrer:'So11111111111111111111111111111111111111112'}} currentFingerprint={review.fingerprint} onSign={signed}/>);
 expect(tradeCta().hasAttribute('disabled')).toBe(true);fireEvent.click(tradeCta());expect(signed).not.toHaveBeenCalled();
});

test('runtime_rejects_quote_without_wallet_before_rpc_or_signing',async()=>{const {createPurchaseRuntime}=await import('../src/purchases/purchase-runtime');let calls=0;const runtime=createPurchaseRuntime({journal:{} as never,rpc:{} as never,getWallet:()=>null,getChain:async()=>{throw Error('unused');},getMandatoryDebits:async()=>{throw Error('unreachable');},quoteContext:async()=>{calls++;throw Error('unreachable');}});await expect(runtime.quote({gross:1n,outcome:0,toleranceBps:200,referrer:null},{} as never)).rejects.toThrow('Sign-only wallet required');expect(calls).toBe(0);});

import {webcrypto} from 'node:crypto';
import {AccountRole,address,getTransactionDecoder,getTransactionEncoder,type Instruction} from '@solana/kit';
import * as g from '@flashpoint/client';
import {nativeRuntimeFixture,key} from './fixtures/synthetic-wallet';
import type {ChainAdmission} from '../src/markets/market-model';
function deferred<T>(){let resolve!:(value:T)=>void;const promise=new Promise<T>(r=>{resolve=r;});return {promise,resolve};}
async function admittedRuntime(...args:Parameters<typeof nativeRuntimeFixture>){vi.stubGlobal('crypto',webcrypto);return nativeRuntimeFixture(...args);}
test('runtime_estimate_uses_authenticated_prestate_and_event_without_extra_transport',async()=>{
 for(const first of [true,false]){
  const f=await admittedRuntime(false,{first}),transport=f.loaded.transport;let simulations=0;
  f.loaded.transport=async()=>{simulations++;return transport();};
  const q=await f.runtime.quote(f.draft,f.chain);
  expect(q.review).toMatchObject({payoutIfWinsNow:108n,payoutDelta:108n,multiplierBps:10800n,averagePriceMicroPerShare:1842831575795160001n,averagePrice:1842831575795160001n,impactBps:60000n,coldOutcome:true});
  expect(q.review.fingerprint).toBe(q.prepared.reviewFingerprint);expect(Object.isFrozen(q.review)).toBe(true);
  expect(simulations).toBe(3);expect(f.requests).toHaveLength(1);expect(f.counts()).toEqual({signs:0,reserves:0});expect(f.effects()).toEqual({commits:0,sends:0});
 }
});
test('runtime_review_cashback_is_authenticated_final_quote_display_field',async()=>{
 for(const referral of [true,false]){
  const f=await admittedRuntime(false,{referral}),transport=f.loaded.transport;let simulations=0;f.loaded.transport=async()=>{simulations++;return transport();};
  const q=await f.runtime.quote(f.draft,f.chain);expect(q.review).toMatchObject({referrer:referral?String(key(6)):null,cashback:referral?1n:0n});
  expect(q.review.fingerprint).toBe(q.prepared.reviewFingerprint);expect(Object.isFrozen(q.review)).toBe(true);expect(simulations).toBe(3);expect(f.requests).toHaveLength(1);expect(f.counts()).toEqual({signs:0,reserves:0});expect(f.effects()).toEqual({commits:0,sends:0});
 }
});
test('computed_review_display_preserves_exact_debits_and_rejects_changed_estimate',()=>{
 const computed={...review,averagePrice:18446744073709551616n,averagePriceMicroPerShare:18446744073709551616n,impactBps:9007199254740993n,payoutIfWinsNow:500000n,payoutDelta:500000n,multiplierBps:12499n,coldOutcome:false},signed=vi.fn(async()=>{});
 const ui=render(<ReviewPanel review={computed} currentFingerprint={review.fingerprint} onSign={signed}/>);

 expect(screen.getByText('$18,446,744,073,709.551616 USDC')).toBeTruthy();expect(screen.getByText('Price impact: 9007199254740993 bps')).toBeTruthy();
 expect(screen.getByText('0.400001 USDC')).toBeTruthy();expect(within(transactionDetails()).getAllByText('0.000005000 SOL')).toHaveLength(3);expect(screen.getByText('Avg price per 1K tokens (incl. fee)')).toBeTruthy();
 ui.rerender(<ReviewPanel review={{...computed,payoutDelta:500001n}} currentFingerprint={review.fingerprint} onSign={signed}/>);
 expect(tradeCta().hasAttribute('disabled')).toBe(true);fireEvent.click(tradeCta());expect(signed).not.toHaveBeenCalled();
});
test('runtime_rechecks_admission_before_signing',async()=>{
 for(const delta of [{expiresAt:0},{status:1},{sourceHealthy:false},{epoch:3},{genesis:'changed'},{terms:null}]) {
  const f=await admittedRuntime(),q=await f.runtime.quote(f.draft,f.chain);
  f.setLive({...f.chain,...delta,terms:'terms' in delta?{...f.chain.terms,termsHash:'f'.repeat(64)}:f.chain.terms});
  await expect(f.runtime.submit('id','scope',q.prepared)).rejects.toThrow();
  expect(f.counts()).toEqual({signs:0,reserves:0});
 }
});
test('runtime_expiry_during_reserve_rejects_without_wallet_prompt',async()=>{
 const f=await admittedRuntime(),q=await f.runtime.quote(f.draft,f.chain);
 vi.spyOn(Date,'now').mockReturnValue(Date.now());
 f.onReserve(()=>{vi.mocked(Date.now).mockReturnValue(f.chain.expiresAt);});
 await expect(f.runtime.submit('id','scope',q.prepared)).rejects.toThrow();expect(f.counts().signs).toBe(0);
});
test('runtime_unknown_debits_display_but_cannot_sign',async()=>{
 for(const debit of ['solFee','rent'] as const) {
 const f=await admittedRuntime();f.loaded[debit]=null;f.setDebitChange(p=>{if(debit==='solFee')p.fee.value=null;else p.accounts.payerLamports=null;});
 const q=await f.runtime.quote(f.draft,f.chain);expect(q.review.solTotal).toBeNull();
 await expect(f.runtime.submit('id','scope',q.prepared)).rejects.toThrow();expect(f.counts().signs).toBe(0);
 }
});
test('runtime_binds_referrer_mint_and_valid_debits',async()=>{
 for(const change of ['referrer','mint','negative','malformed']) {
  const f=await admittedRuntime();
  if(change==='referrer')f.draft={...f.draft,referrer:String(key(6))} as typeof f.draft;
  if(change==='mint')f.loaded.mint=String(key(9));
  if(change==='negative')f.setDebitChange(p=>{p.fee.value=-1n;});
  if(change==='malformed')f.setDebitChange(p=>{p.fee.value=5 as never;});
  await expect(f.runtime.quote(f.draft,f.chain)).rejects.toThrow();expect(f.counts().signs).toBe(0);
 }
});

test('runtime_valid_review_reaches_existing_controller_wallet_prompt',async()=>{
 const f=await admittedRuntime(),q=await f.runtime.quote(f.draft,f.chain);
 await expect(f.runtime.submit('id','scope',q.prepared)).rejects.toThrow('synthetic prompt');
 expect(f.counts()).toEqual({signs:1,reserves:1});
});
test('runtime_invalid_admission_rejects_before_quote_context',async()=>{
 for(const delta of [{expiresAt:0},{expiresAt:NaN},{status:1},{sourceHealthy:false}]) {
  const f=await admittedRuntime();
  await expect(f.runtime.quote(f.draft,{...f.chain,...delta})).rejects.toThrow('Market admission required');
  expect(f.counts()).toEqual({signs:0,reserves:0});
 }
});

test('runtime_invalidation_during_pending_reserve_keeps_reservation_without_wallet',async()=>{
 const f=await admittedRuntime(true),q=await f.runtime.quote(f.draft,f.chain),pending=deferred<void>();f.waitReserve(pending.promise);
 const submission=f.runtime.submit('id','scope',q.prepared),rejected=expect(submission).rejects.toThrow('review changed');
 await waitFor(()=>expect(f.rows.size).toBe(1));f.runtime.invalidate?.();pending.resolve();await rejected;
 expect(f.counts()).toEqual({signs:0,reserves:1});expect(f.effects()).toEqual({commits:0,sends:0});
 expect(f.rows.get('id')?.state).toBe('reserved');expect(await f.runtime.list()).toEqual([f.rows.get('id')]);await f.runtime.track('id');
 expect(f.rows.get('id')?.packet).toBeNull();
});
test('runtime_invalidation_during_valid_wallet_await_prevents_signed_persistence_and_send',async()=>{
 const f=await admittedRuntime(true),q=await f.runtime.quote(f.draft,f.chain),pending=deferred<void>();f.waitSign(pending.promise);
 const submission=f.runtime.submit('id','scope',q.prepared),rejected=expect(submission).rejects.toThrow('review changed');
 await waitFor(()=>expect(f.counts().signs).toBe(1));f.runtime.invalidate?.();pending.resolve();await rejected;
 expect(f.effects()).toEqual({commits:0,sends:0});expect(f.rows.get('id')?.state).toBe('reserved');expect(f.rows.get('id')?.packet).toBeNull();
});
test('runtime_unchanged_admission_accepts_valid_RAM_signature_and_existing_journal_sender',async()=>{
 const f=await admittedRuntime(true),q=await f.runtime.quote(f.draft,f.chain);
 expect((await f.runtime.submit('id','scope',q.prepared)).state).toBe('RPCaccepted');expect(f.counts()).toEqual({signs:1,reserves:1});expect(f.effects()).toEqual({commits:1,sends:1});
 const original=f.rows.get('id')?.packet;f.runtime.invalidate?.();await f.runtime.track('id');expect(f.rows.get('id')?.packet).toBe(original);expect(f.counts().signs).toBe(1);expect(f.effects().sends).toBe(1);
});
test('runtime_late_quote_cannot_restore_identity_after_invalidation',async()=>{
 const f=await admittedRuntime(),pending=deferred<typeof f.loaded>();f.setQuoteContext(()=>pending.promise);
 const quote=f.runtime.quote(f.draft,f.chain),rejected=expect(quote).rejects.toThrow('Review invalidated');f.runtime.invalidate?.();pending.resolve(f.loaded);await rejected;
 expect(f.counts()).toEqual({signs:0,reserves:0});
});
test('runtime_overlapping_quote_cannot_replace_newer_admission',async()=>{
 const f=await admittedRuntime(),pending=deferred<typeof f.loaded>();let calls=0;f.setQuoteContext(()=>++calls===1?pending.promise:Promise.resolve(f.loaded));
 const older=f.runtime.quote(f.draft,f.chain),rejected=expect(older).rejects.toThrow('Review invalidated'),newer=await f.runtime.quote(f.draft,f.chain);pending.resolve(f.loaded);await rejected;
 await expect(f.runtime.submit('id','scope',newer.prepared)).rejects.toThrow('synthetic prompt');expect(f.counts()).toEqual({signs:1,reserves:1});
});

async function replaceBuild(f:Awaited<ReturnType<typeof admittedRuntime>>,input:typeof f.loaded.context.build.input){
 const build=g.buildUnsignedBuy(input),response=await f.loaded.transport();f.loaded.context.build=build;
 const group=response.value.innerInstructions![0]!,ix=group.instructions[0]!;
 group.index=build.buyIndex;ix.programIdIndex=build.accountKeys.indexOf(input.programAddress);ix.accounts=[build.accountKeys.indexOf(g.getBuyInstruction(input.buy,{programAddress:input.programAddress}).accounts[9]!.address)];
}
const transfer=(payer:string):Instruction=>({programAddress:address('11111111111111111111111111111111'),accounts:[{address:address(payer),role:AccountRole.WRITABLE_SIGNER},{address:key(19),role:AccountRole.WRITABLE}],data:Uint8Array.of(2,0,0,0,1,0,0,0,0,0,0,0)});
test('runtime_hidden_compiled_System_transfer_refused_before_valid_RAM_wallet_persistence_send',async()=>{
 const f=await admittedRuntime(true),input=f.loaded.context.build.input;await replaceBuild(f,{...input,setupInstructions:[transfer(f.wallet.address)]});
 let refusal:unknown;try{const q=await f.runtime.quote(f.draft,f.chain);await f.runtime.submit('hidden','scope',q.prepared);}catch(e){refusal=e;}
 expect(f.effects()).toEqual({commits:0,sends:0});expect(f.counts()).toEqual({signs:0,reserves:0});expect(refusal).toBeTruthy();
});
test.each(['foreign','budget','extra-buy','duplicate-open','superfluous-open','order','account-role','buyer-role','payer','data','compiled'] as const)('runtime_canonical_instruction_refuses_%s_before_wallet',async family=>{
 const f=await admittedRuntime(true,{first:family==='duplicate-open'||family==='order',referral:family==='order',newReferral:family==='order'}),input=f.loaded.context.build.input;
 let buy=input.buy,setup=[...(input.setupInstructions??[])],feePayer=input.feePayer;
 if(family==='foreign'||family==='budget')setup.push({programAddress:family==='foreign'?key(19):address('ComputeBudget111111111111111111111111111111'),data:Uint8Array.of(2,0,0,0,0)});
 if(family==='extra-buy')setup.push(g.getBuyInstruction(buy,{programAddress:input.programAddress}));
 if(family==='duplicate-open')setup.push(setup[0]!);
 if(family==='superfluous-open')setup.push(g.getOpenPositionInstruction({payer:gSigner(f.wallet.address),market:buy.market,authority:buy.buyer.address,position:buy.position},{programAddress:input.programAddress}));
 if(family==='order')setup.reverse();
 if(family==='account-role')buy={...buy,market:{address:address(String(buy.market)),role:AccountRole.READONLY}};
 if(family==='buyer-role')buy={...buy,buyer:{address:address(f.wallet.address),role:AccountRole.WRITABLE_SIGNER}} as typeof buy;
 if(family==='payer')feePayer=key(20);
 await replaceBuild(f,{...input,buy,feePayer,setupInstructions:setup});
 if(family==='data'&&setup[0]?.data)(setup[0].data as Uint8Array)[0]^=1;
 if(family==='data'){const open=g.getOpenPositionInstruction({payer:gSigner(f.wallet.address),market:buy.market,authority:buy.buyer.address,position:buy.position},{programAddress:input.programAddress});setup=[{...open,data:Uint8Array.of(0,1,2)}];await replaceBuild(f,{...input,setupInstructions:setup});}
 if(family==='compiled')(f.loaded.context.build.messageBytes as unknown as Uint8Array)[5]^=1;
 await expect(f.runtime.quote(f.draft,f.chain)).rejects.toThrow();expect(f.counts()).toEqual({signs:0,reserves:0});expect(f.effects()).toEqual({commits:0,sends:0});
});
import {createNoopSigner as gSigner} from '@solana/kit';
const canonicalCases=[{first:false,referral:false,newReferral:false},{first:true,referral:false,newReferral:false},{first:false,referral:true,newReferral:true},{first:true,referral:true,newReferral:true},{first:false,referral:true,newReferral:false},{first:true,referral:true,newReferral:false}];
for(const version of ['legacy',0] as const)test.each(canonicalCases)('runtime_canonical_'+String(version)+'_sole_signer_setup_%j',async options=>{
 const f=await admittedRuntime(true,{...options,version}),q=await f.runtime.quote(f.draft,f.chain);
 const footprint=Number(options.first)+Number(options.referral&&options.newReferral);
 expect(q.prepared.requiredSigners).toEqual([f.wallet.address]);expect(q.review.rent).toBe(BigInt(footprint)*20000n);expect(q.review.solTotal).toBe(5000n+BigInt(footprint)*20000n);expect(q.review.solCap).toBe(q.review.solTotal);expect(q.review.payerLamports).toBe(100000n);
 expect(f.requests).toHaveLength(1);expect(f.requests[0]!.messageBase64).toBe(q.prepared.messageBase64);expect(f.requests[0]!.messageBase64).not.toBe(g.encodeBase64(f.loaded.context.build.messageBytes));expect(f.requests[0]!.messageSha256).toBe(q.prepared.messageSha256);expect(f.requests[0]!.minContextSlot).toBe(10n);expect(f.requests[0]!.rentAccounts.map(a=>a.space)).toEqual([...(options.first?[319]:[]),...(options.referral&&options.newReferral?[147]:[])]);
 expect((await f.runtime.submit('canonical','scope',q.prepared)).state).toBe('RPCaccepted');expect(f.effects()).toEqual({commits:1,sends:1});
});
test.each([10000n,20000n,25000n])('runtime_prefunded_System_empty_target_native_topup_%s',async lamports=>{
 const f=await admittedRuntime(true,{first:true});f.setDebitChange(p=>{Object.assign(p.accounts.rentAccounts[0]!,{exists:true,owner:'11111111111111111111111111111111',lamports});});
 const q=await f.runtime.quote(f.draft,f.chain);expect(f.loaded.context.preState.position).toBeNull();expect(q.review.rent).toBe(lamports<20000n?20000n-lamports:0n);expect(f.requests[0]!.rentAccounts).toHaveLength(1);expect((await f.runtime.submit('prefunded','scope',q.prepared)).state).toBe('RPCaccepted');
});
const invalidProofs:Record<string,(p:import('../src/purchases/purchase-runtime').MandatoryDebitsResponse)=>void>={
 extra:p=>{Object.assign(p,{unadmitted:1});},symbol:p=>{Object.assign(p,{[Symbol('unadmitted')]:1});},nonenumerable:p=>{Object.defineProperty(p,'unadmitted',{value:1});},accessor:p=>{Object.defineProperty(p.fee,'value',{enumerable:true,get:()=>5000n});},missing:p=>{delete (p as Partial<typeof p>).genesis;},unbound:p=>{p.messageSha256='f'.repeat(64);},payer:p=>{p.payer=key(9);},genesis:p=>{p.genesis=key(9);},stale_fee:p=>{p.fee.contextSlot=9n;},stale_accounts:p=>{p.accounts.contextSlot=9n;},unsafe_slot:p=>{p.fee.contextSlot=Number.MAX_SAFE_INTEGER+1 as never;},negative:p=>{p.fee.value=-1n;},overflow:p=>{p.fee.value=1n<<64n;},unsafe_amount:p=>{p.fee.value=9007199254740993 as never;},negative_balance:p=>{p.accounts.payerLamports=-1n;},overflow_balance:p=>{p.accounts.payerLamports=1n<<64n;},extra_fee:p=>{Object.assign(p.fee,{rent:0n});},missing_account:p=>{p.accounts.rentAccounts=[];},duplicate:p=>{p.accounts.rentAccounts.push({...p.accounts.rentAccounts[0]!});},identity:p=>{p.accounts.rentAccounts[0]!.address=key(9);},kind:p=>{p.accounts.rentAccounts[0]!.kind='referralAccrual';},space:p=>{p.accounts.rentAccounts[0]!.space=147;},rent_negative:p=>{p.accounts.rentAccounts[0]!.rentMinimum=-1n;},rent_overflow:p=>{p.accounts.rentAccounts[0]!.rentMinimum=1n<<64n;},target_negative:p=>{p.accounts.rentAccounts[0]!.lamports=-1n;},missing_prefund:p=>{p.accounts.rentAccounts[0]!.lamports=1n;},foreign:p=>{Object.assign(p.accounts.rentAccounts[0]!,{exists:true,owner:key(9)});},initialized:p=>{Object.assign(p.accounts.rentAccounts[0]!,{exists:true,owner:key(1),dataLength:319});},executable:p=>{p.accounts.rentAccounts[0]!.executable=true;},target_extra:p=>{Object.assign(p.accounts.rentAccounts[0]!,{data:'unbound'});},sum_overflow:p=>{p.fee.value=(1n<<64n)-1n;},malformed:p=>{p.accounts.rentAccounts[0]!.exists='false' as never;},data_length:p=>{p.accounts.rentAccounts[0]!.dataLength=-1;}
};
test.each(Object.keys(invalidProofs))('runtime_closed_native_debit_proof_rejects_%s',async name=>{
 const f=await admittedRuntime(true,{first:true});f.setDebitChange(invalidProofs[name]!);await expect(f.runtime.quote(f.draft,f.chain)).rejects.toThrow();expect(f.counts()).toEqual({signs:0,reserves:0});
});
test.each(['fee','rent','balance'] as const)('runtime_native_unknown_%s_review_disabled',async kind=>{
 const f=await admittedRuntime(true,{first:true});f.setDebitChange(p=>{if(kind==='fee')p.fee.value=null;if(kind==='rent')p.accounts.rentAccounts[0]!.rentMinimum=null;if(kind==='balance')p.accounts.payerLamports=null;});
 const q=await f.runtime.quote(f.draft,f.chain);expect(q.review.solTotal).toBeNull();expect(q.review.solCap).toBeNull();render(<ReviewPanel review={q.review} currentFingerprint={q.review.fingerprint} onSign={async()=>{}}/>);expect(tradeCta().hasAttribute('disabled')).toBe(true);await expect(f.runtime.submit('unknown','scope',q.prepared)).rejects.toThrow();expect(f.counts().signs).toBe(0);
});
test.each(['fee','rent','footprint','balance','unknown','overflow'] as const)('runtime_native_changed_%s_at_submit_withdraws_without_wallet',async kind=>{
 const f=await admittedRuntime(true,{first:true}),q=await f.runtime.quote(f.draft,f.chain);f.setDebitChange(p=>{if(kind==='fee')p.fee.value=6000n;if(kind==='rent')p.accounts.rentAccounts[0]!.rentMinimum=21000n;if(kind==='footprint')Object.assign(p.accounts.rentAccounts[0]!,{exists:true,owner:'11111111111111111111111111111111',lamports:1n});if(kind==='balance')p.accounts.payerLamports=24999n;if(kind==='unknown')p.fee.value=null;if(kind==='overflow')p.fee.value=1n<<64n;});
 await expect(f.runtime.submit('changed','scope',q.prepared)).rejects.toThrow();expect(f.counts()).toEqual({signs:0,reserves:0});f.setDebitChange(()=>{});await expect(f.runtime.submit('changed','scope',q.prepared)).rejects.toThrow();expect(f.counts().signs).toBe(0);
});
test('runtime_native_balance_and_context_are_volatile_but_cap_is_fixed',async()=>{
 const f=await admittedRuntime(true,{first:true}),q=await f.runtime.quote(f.draft,f.chain);f.setDebitChange(p=>{p.fee.contextSlot+=10n;p.accounts.contextSlot+=10n;p.accounts.payerLamports=25000n;});expect((await f.runtime.submit('balance','scope',q.prepared)).state).toBe('RPCaccepted');expect(f.effects()).toEqual({commits:1,sends:1});
});
test('runtime_submitted_prepared_snapshot_before_chain_await_cannot_change_reviewed_message',async()=>{
 const f=await admittedRuntime(true),q=await f.runtime.quote(f.draft,f.chain),pending=deferred<void>(),prepared={...q.prepared,requiredSigners:[...q.prepared.requiredSigners]};f.waitChain(pending.promise);
 const submitted=f.runtime.submit('snapshot','scope',prepared);prepared.messageSha256='f'.repeat(64);prepared.messageBase64='AAAA';prepared.wireBase64='AAAA';prepared.requiredSigners.push(key(9));pending.resolve();expect((await submitted).state).toBe('RPCaccepted');expect(f.rows.get('snapshot')!.messageSha256).toBe(q.prepared.messageSha256);expect(f.requests[1]!.messageBase64).toBe(q.prepared.messageBase64);
});
test('runtime_submitted_alternate_valid_packet_cannot_reuse_reviewed_fingerprint',async()=>{
 const f=await admittedRuntime(true),q=await f.runtime.quote(f.draft,f.chain),input=f.loaded.context.build.input,other=g.buildUnsignedBuy({...input,setupInstructions:[transfer(f.wallet.address)]}),prepared=await g.prepareOperation({payer:q.prepared.payer,genesisHash:q.prepared.genesisHash,reviewFingerprint:q.prepared.reviewFingerprint,transaction:other.transaction,reviewedMessageBytes:other.messageBytes,requiredSigners:[f.wallet.address],programAddress:input.programAddress,blockhash:input.blockhash,lastValidBlockHeight:input.lastValidBlockHeight});
 await expect(f.runtime.submit('alternate','scope',prepared)).rejects.toThrow();expect(f.effects()).toEqual({commits:0,sends:0});expect(f.counts().signs).toBe(0);
});
test.each([{solTotal:6000n},{solCap:6000n},{payerLamports:4999n},{solTotal:-1n},{solCap:null},{payerLamports:null}])('review_consistent_total_cap_and_native_balance_required_case_%#',delta=>{
 render(<ReviewPanel review={{...review,...delta}} currentFingerprint={review.fingerprint} onSign={async()=>{}}/>);expect(tradeCta().hasAttribute('disabled')).toBe(true);
});

test('runtime_native_proof_property_order_is_not_a_changed_debit',async()=>{
 const f=await admittedRuntime(true,{first:true}),q=await f.runtime.quote(f.draft,f.chain);f.setDebitChange(p=>{const a=p.accounts.rentAccounts[0]!;p.accounts.rentAccounts[0]={rentMinimum:a.rentMinimum,lamports:a.lamports,dataLength:a.dataLength,executable:a.executable,owner:a.owner,exists:a.exists,space:a.space,payer:a.payer,address:a.address,kind:a.kind};});expect((await f.runtime.submit('ordered-proof','scope',q.prepared)).state).toBe('RPCaccepted');
});
test('runtime_asserted_quoteContext_SOL_fields_have_no_authority',async()=>{
 const f=await admittedRuntime(true);f.loaded.solFee=-5000n;f.loaded.rent=1n<<64n;const q=await f.runtime.quote(f.draft,f.chain);expect(q.review.solFee).toBe(5000n);expect(q.review.rent).toBe(0n);expect(q.review.solTotal).toBe(5000n);expect((await f.runtime.submit('native-only','scope',q.prepared)).state).toBe('RPCaccepted');
});

test('buy-only disclosure is shown in the captured purchase review before signing',()=>{
 const onSign=vi.fn(async()=>{});
 render(<ReviewPanel review={review} currentFingerprint={review.fingerprint} onSign={onSign}/>);

 const disclosure=screen.getByText('No selling before resolution · payout comes from the resolved pool'),sign=tradeCta();
 expect(disclosure.compareDocumentPosition(sign)&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
 expect(onSign).not.toHaveBeenCalled();
});


async function confirmedDevnetPurchaseFixture(){
 const f=await admittedRuntime(true),kit=await import('@solana/kit'),program=g.FLASHPOINT_MARKET_PROGRAM_ADDRESS,old=f.loaded.context,pre=old.preState;
 const pm=g.getMarketDecoder().decode(pre.market.data),pp=g.getPositionDecoder().decode(pre.position!.data),c=g.getConfigDecoder().decode(pre.config.data);
 const [market,marketBump]=await kit.getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('market'),pm.marketId]});
 const [position,positionBump]=await g.findPositionPda({market,buyer:f.wallet.address}),[vault,vaultBump]=await g.findVaultPda({market}),[config,configBump]=await g.findConfigPda(),[referralVault,referralVaultBump]=await g.findReferralVaultPda();
 const [eventAuthority]=await kit.getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('__event_authority')]});
 const row=(a:g.WireAccount,executable=false)=>({...a,executable,lamports:1n,space:a.data.length});
 const configRow={address:config,owner:program,data:g.getConfigEncoder().encode({...c,bump:configBump,seq:1n,referralVault,referralVaultBump,koraPaymentDestination:key(0),maxNetworkFeeMicro:0n,reserved:new Uint8Array(128)})};
 const mint={...pre.mint,data:g.getMintCodec().encode({mintAuthority:null,supply:1_000_000_000n,decimals:6,isInitialized:true,freezeAuthority:null})};
 const elf=new Uint8Array(64);elf.set([0x7f,69,76,70,2,1,1]);const loader=kit.address('BPFLoaderUpgradeab1e11111111111111111111111');
 const profileInput={schemaVersion:1,rpcUrl:'https://api.devnet.solana.com',expectedGenesisHash:f.chain.genesis,programAddress:program,configAddress:config,mintAddress:mint.address,elfSha256:await g.hashBytes(elf),elfByteLength:64,abiSha256:'b'.repeat(64),roles:{admin:c.admin,creatorAuthority:c.creatorAuthority,resolverAuthority:c.resolverAuthority,pauserAuthority:c.pauserAuthority},treasuryDestination:c.treasuryDestination,referralVault,upgradeAuthority:key(10)},profile=g.admitDevnetProfile(profileInput);
 const [programData]=await kit.getProgramDerivedAddress({programAddress:loader,seeds:[kit.getAddressEncoder().encode(program)]}),pb=new Uint8Array(36),pd=new Uint8Array(109);
 new DataView(pb.buffer).setUint32(0,2,true);pb.set(kit.getAddressEncoder().encode(programData),4);new DataView(pd.buffer).setUint32(0,3,true);new DataView(pd.buffer).setBigUint64(4,7n,true);pd[12]=1;pd.set(kit.getAddressEncoder().encode(key(10)),13);pd.set(elf,45);
 const tc=g.getTokenCodec().decode(pre.vault.data),observation={commitment:'confirmed' as const,contextSlot:9,genesisHash:profile.expectedGenesisHash,abiSha256:profile.abiSha256,deploymentSlot:7n,program:row({address:program,owner:loader,data:pb},true),programData:row({address:programData,owner:loader,data:pd}),config:row(configRow),mint:row(mint),referralVault:row({address:referralVault,owner:g.TOKEN_PROGRAM_ADDRESS,data:g.getTokenCodec().encode({...tc,owner:config,amount:0n})})};
 const api=g as unknown as {admitDevnetQuoteAccounts?:(p:g.DevnetProfile,s:unknown)=>Promise<unknown>};expect(typeof api.admitDevnetQuoteAccounts).toBe('function');const proof=await api.admitDevnetQuoteAccounts!(profile,observation);
 const build=g.buildUnsignedBuy({...old.build.input,programAddress:program,buy:{...old.build.input.buy,config,market,position,vault,eventAuthority,program}});
 const context={...old,build,preState:{...pre,market:{address:market,owner:program,data:g.getMarketEncoder().encode({...pm,bump:marketBump,vaultBump})},position:{address:position,owner:program,data:g.getPositionEncoder().encode({...pp,bump:positionBump,market})},vault:{address:vault,owner:g.TOKEN_PROGRAM_ADDRESS,data:g.getTokenCodec().encode({...tc,owner:market})},config:configRow,mint},quoteCommitment:'confirmed' as const,devnetProfile:profile,devnetAdmission:proof} as unknown as g.QuoteContext;
 const response=await f.loaded.transport(),a=response.value.accounts!;
 const decoded=(i:number)=>g.decodeBase64(a[i]!.data[0]);
 a[0]={...a[0]!,owner:program,data:[g.encodeBase64(g.getMarketEncoder().encode({...g.getMarketDecoder().decode(decoded(0)),bump:marketBump,vaultBump})),'base64']};
 a[1]={...a[1]!,owner:program,data:[g.encodeBase64(g.getPositionEncoder().encode({...g.getPositionDecoder().decode(decoded(1)),bump:positionBump,market})),'base64']};
 a[3]={...a[3]!,data:[g.encodeBase64(g.getTokenCodec().encode({...g.getTokenCodec().decode(decoded(3)),owner:market})),'base64']};
 const inner=response.value.innerInstructions![0]!,event=g.getBoughtEventDecoder().decode(kit.getBase58Encoder().encode(inner.instructions[0]!.data!));
 inner.index=build.buyIndex;inner.instructions=[{programIdIndex:build.accountKeys.indexOf(program),accounts:[build.accountKeys.indexOf(eventAuthority)],data:kit.getBase58Decoder().decode(g.getBoughtEventEncoder().encode({...event,envelope:{...event.envelope,market}})),stackHeight:2}];
 let loaded=context,live=f.chain,reserves=0,commits=0,sends=0,lost=false;const sent:Uint8Array[]=[],debitCalls:{request:import('../src/purchases/purchase-runtime').MandatoryDebitsRequest;binding?:import('../src/purchases/purchase-runtime').DevnetDebitBinding}[]=[];
 const journal:g.JournalPort={reserve:async b=>{reserves++;const r=g.reserveJournalAdmission(b,[...f.rows.values()]);f.rows.set(r.record.id,r.record);return r;},get:async id=>f.rows.get(id)??null,list:async()=>[...f.rows.values()],commitSigned:async(id,revision,packet,digest)=>{commits++;const r=g.commitJournalSigned(f.rows.get(id)!,revision,packet,digest);f.rows.set(id,r);return r;},transition:async(id,revision,state,status)=>{const r=g.transitionJournal(f.rows.get(id)!,revision,state,status);f.rows.set(id,r);return r;}};
 const rpc:g.OperationRpcPort={configuredProfile:profile,getGenesisHash:async()=>f.chain.genesis,sendTransaction:async bytes=>{sends++;sent.push(new Uint8Array(bytes));if(lost)throw Error('lost response');return kit.getBase58Decoder().decode(kit.getTransactionDecoder().decode(bytes).signatures[f.wallet.address]!);},getSignatureStatus:async()=>null};
 const ports={journal,rpc,getWallet:()=>f.wallet,getChain:async()=>live,quoteContext:async()=>({context:loaded,mint:f.loaded.mint,transport:async(request:g.SimulationRequest)=>{expect(request.params[1].commitment).toBe('confirmed');return response;}}),getMandatoryDebits:async(request:import('../src/purchases/purchase-runtime').MandatoryDebitsRequest,binding?:import('../src/purchases/purchase-runtime').DevnetDebitBinding)=>{debitCalls.push({request,binding});return {messageSha256:request.messageSha256,payer:request.payer,genesis:request.genesis,fee:{contextSlot:request.minContextSlot,value:5000n},accounts:{contextSlot:request.minContextSlot,payerLamports:100000n,rentAccounts:[]}};}};
 const runtime=(await import('../src/purchases/purchase-runtime')).createPurchaseRuntime(ports);
 return {...f,runtime,ports,profile,proof,profileInput,context,observation,sent,debitCalls,setLive:(next:ChainAdmission)=>{live=next;},counts:()=>({signs:f.counts().signs,reserves,commits,sends}),setContext:(next:g.QuoteContext)=>{loaded=next;},loseSend:()=>{lost=true;}};
}
test('confirmed_devnet_purchase_keeps_economics_and_original_profile_in_v2_packet_and_reservation',async()=>{
 const f=await confirmedDevnetPurchaseFixture(),q=await f.runtime.quote(f.draft,f.chain);
 expect(q.review).toMatchObject({gross:100n,fee:2n,net:98n,cashback:0n,quotedShares:1001n,minShares:981n,payoutIfWinsNow:108n,payoutDelta:108n,solFee:5000n,rent:0n,solCap:5000n});
 expect(q.prepared.packetVersion).toBe(2);expect(g.admitDevnetProfile(q.prepared.configuredProfile).canonicalIdentity).toBe(f.profile.canonicalIdentity);
 expect((await f.runtime.submit('id','scope',q.prepared)).state).toBe('RPCaccepted');expect(f.counts()).toEqual({signs:1,reserves:1,commits:1,sends:1});expect(f.rows.get('id')!.configuredProfile).toEqual(q.prepared.configuredProfile);
});
test('confirmed_devnet_purchase_sender_mismatch_refuses_before_reserve_or_wallet_and_packet_tampering_refuses',async()=>{
 const f=await confirmedDevnetPurchaseFixture(),q=await f.runtime.quote(f.draft,f.chain);
 Object.defineProperty(f.ports.rpc,'configuredProfile',{value:g.admitDevnetProfile({...q.prepared.configuredProfile!,roles:{...f.profile.roles,admin:key(90)}}),enumerable:true,configurable:true});
 await expect(f.runtime.submit('id','scope',q.prepared)).rejects.toThrow();expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
 const h=await confirmedDevnetPurchaseFixture(),r=await h.runtime.quote(h.draft,h.chain);
 await expect(h.runtime.submit('id','scope',{...r.prepared,configuredProfile:{...r.prepared.configuredProfile!,elfSha256:'c'.repeat(64)}})).rejects.toThrow();expect(h.counts().signs).toBe(0);
});
test('confirmed_devnet_purchase_cloned_or_substituted_quote_proof_and_profile_refuse_before_review',async()=>{
 for(const fault of ['profile','proof','commitment','slot'] as const){const f=await confirmedDevnetPurchaseFixture();
  const context={...f.context};if(fault==='profile')context.devnetProfile={...f.profile};if(fault==='proof')context.devnetAdmission={...(f.proof as object)} as never;if(fault==='commitment')context.quoteCommitment=undefined;if(fault==='slot')context.minContextSlot=10;
  f.setContext(context);await expect(f.runtime.quote(f.draft,f.chain)).rejects.toThrow();expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
 }
 const f=await confirmedDevnetPurchaseFixture();let reads=0;
 const getter=Object.defineProperty({...f.context},'devnetProfile',{enumerable:true,get(){reads++;throw Error('untrusted profile getter');}});
 f.setContext(getter);await expect(f.runtime.quote(f.draft,f.chain)).rejects.toThrow();expect(reads).toBe(0);expect(f.counts().signs).toBe(0);
});
test('confirmed_devnet_purchase_UNKNOWN_reload_resend_keeps_the_original_v2_signed_packet',async()=>{
 const f=await confirmedDevnetPurchaseFixture(),q=await f.runtime.quote(f.draft,f.chain);f.loseSend();await Promise.all([f.runtime.submit('id','scope',q.prepared),f.runtime.submit('id','scope',q.prepared)]);
 expect(f.rows.get('id')!.state).toBe('UNKNOWN');const original=f.rows.get('id')!.packet;
 const reloaded=(await import('../src/purchases/purchase-runtime')).createPurchaseRuntime(f.ports);await reloaded.track('id');
 await g.broadcastOperation(f.ports.journal,f.ports.rpc,'id');expect(f.rows.get('id')!.packet).toBe(original);expect(f.sent[1]).toEqual(f.sent[0]);expect(f.counts().signs).toBe(1);expect(JSON.parse(original!).packetVersion).toBe(2);
});


test('confirmed_devnet_debit_binding_purchase_keeps_exact_original_pair_through_later_review_floor',async()=>{
 const f=await confirmedDevnetPurchaseFixture(),q=await f.runtime.quote(f.draft,f.chain),original=f.debitCalls[0]!.binding;
 expect(original?.profile).toBe(f.profile);expect(original?.quoteAccounts).toBe(f.proof);expect(Object.isFrozen(original)).toBe(true);
 const oldProof=g.requireDevnetQuoteAccounts(f.proof,f.profile,0),floor=BigInt(oldProof.contextSlot)+2n;
 const fresh=await g.admitDevnetQuoteAccounts(f.profile,{...f.observation,contextSlot:Number(floor)});
 f.setContext({...f.context,devnetAdmission:fresh,minContextSlot:Number(floor)});f.setLive({...f.chain,contextSlot:floor});
 expect((await f.runtime.submit('original-binding','scope',q.prepared)).state).toBe('RPCaccepted');
 expect(f.debitCalls).toHaveLength(2);expect(f.debitCalls[1]!.binding).toBe(original);expect(f.debitCalls[1]!.binding?.quoteAccounts).toBe(f.proof);expect(f.debitCalls[1]!.request.minContextSlot).toBe(floor);expect(oldProof.contextSlot).toBe(9);
});
test('confirmed_devnet_debit_binding_purchase_foreign_sender_refuses_before_debit_port',async()=>{
 const f=await confirmedDevnetPurchaseFixture();Object.defineProperty(f.ports.rpc,'configuredProfile',{value:g.admitDevnetProfile(f.profileInput),enumerable:true,configurable:true});
 await expect(f.runtime.quote(f.draft,f.chain)).rejects.toThrow();expect(f.debitCalls).toHaveLength(0);expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
});
test('confirmed_devnet_debit_binding_purchase_config_accessor_is_not_read_before_private_binding',async()=>{
 const f=await confirmedDevnetPurchaseFixture();let reads=0;
 const preState=Object.defineProperty({...f.context.preState},'config',{enumerable:true,get(){reads++;throw Error('untrusted Config accessor');}});
 f.setContext({...f.context,preState});await expect(f.runtime.quote(f.draft,f.chain)).rejects.toThrow();expect(reads).toBe(0);expect(f.debitCalls).toHaveLength(0);expect(f.counts().signs).toBe(0);
});
test('confirmed_devnet_debit_binding_purchase_sender_drift_during_chain_await_refuses_before_debit',async()=>{
 const f=await confirmedDevnetPurchaseFixture(),q=await f.runtime.quote(f.draft,f.chain),wait=deferred<void>();
 f.ports.getChain=async()=>{await wait.promise;return f.chain;};const pending=f.runtime.submit('drift','scope',q.prepared),refused=expect(pending).rejects.toThrow();
 Object.defineProperty(f.ports.rpc,'configuredProfile',{value:g.admitDevnetProfile(f.profileInput),enumerable:true,configurable:true});wait.resolve();await refused;
 expect(f.debitCalls).toHaveLength(1);expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
});
