/** FP-064 rule-1 claims: the SDK plan, one reviewed transaction per step, money checked against the plan. */
import {afterEach,expect,test} from 'vitest';
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {appendTransactionMessageInstructions,compileTransaction,createNoopSigner,createTransactionMessage,getCompiledTransactionMessageDecoder,getProgramDerivedAddress,setTransactionMessageFeePayer,setTransactionMessageLifetimeUsingBlockhash} from '@solana/kit';
import * as sdk from '@flashpoint/client';
import {ClaimReview} from '../src/claims/claim-review';
import {createClaimRuntime,type ClaimDraft} from '../src/claims/claim-runtime';
import {BONUS_RESOLVED_TS,bonusClaimFixture,claimFixture,claimKey,wire} from './fixtures/positions';
afterEach(cleanup);
const I=sdk.FlashpointMarketInstruction;
const compiled=(messageBase64:string)=>{const c=getCompiledTransactionMessageDecoder().decode(sdk.decodeBase64(messageBase64));if(c.version!==0&&c.version!=='legacy')throw Error('legacy or v0 claim');return c;};
const kinds=(messageBase64:string)=>compiled(messageBase64).instructions.map(ix=>sdk.identifyFlashpointMarketInstruction(ix.data!));
type Bonus=Awaited<ReturnType<typeof bonusClaimFixture>>;
const market=(g:Bonus)=>sdk.getMarketDecoder().decode(g.settleSnapshot().marketAccount.data);
const planned=async(g:Bonus)=>sdk.bonusRecordsClaim(g.records,sdk.bonusFrozen(market(g)),sdk.marketBonus(market(g)).scalars);
const none={signs:0,reserves:0,commits:0,sends:0};

test('a_rule1_winner_with_matching_records_claims_through_settle_bonus_at_the_planned_payout',async()=>{
 const g=await bonusClaimFixture(2),winnings=await planned(g),q=await g.runtime.prepare(g.draft);
 const status=sdk.bonusClaimFloor(g.pm.rFinal,g.pp.shares[0]!,g.pm.sWinner);expect(winnings).not.toBe(status);
 expect(kinds(q.prepared.messageBase64)).toEqual([I.SettleBonus]);
 expect(q.review).toMatchObject({kind:'settle_position',winnings,cashback:g.pp.cashbackAccrued,refund:0n,amount:winnings+g.pp.cashbackAccrued,rent:0n,solTotal:5000n});
 expect(q.review.bonus).toEqual({path:'records',step:1,steps:1,final:true,createsCursor:false,planned:winnings+g.pp.cashbackAccrued});
 expect(g.requests[0]!.params[1].accounts.addresses).toEqual([...g.accounts.map(a=>a.address),g.cursor]);
 expect(g.debitRequests[0]!.rentAccounts).toEqual([]);expect(g.counts()).toEqual(none);
 expect((await g.runtime.submit('id',q.review.scope,q.prepared)).state).toBe('RPCaccepted');expect(g.counts().signs).toBe(1);
});

test.each(['no-source','empty','other-wallet','other-market','tampered','partial','extra','extra-field','throws'] as const)('rule1_records_%s_are_refused_before_simulation_and_wallet',async fault=>{
 const g=await bonusClaimFixture(3);let runtime=g.runtime;
 // The same position is claimable without the fault.
 expect((await g.runtime.prepare(g.draft)).review.bonus?.path).toBe('records');expect(g.requests).toHaveLength(1);g.runtime.invalidate();
 if(fault==='no-source')runtime=createClaimRuntime(g.ports,g.expected);
 if(fault==='empty')g.setRecords(async(market,authority)=>({market,authority,records:[]}));
 if(fault==='other-wallet')g.setRecords(async market=>({market,authority:claimKey(90),records:g.records}));
 if(fault==='other-market')g.setRecords(async(_,authority)=>({market:claimKey(91),authority,records:g.records}));
 if(fault==='tampered')g.setRecords(async(market,authority)=>({market,authority,records:g.records.map((r,i)=>i===0?{...r,since:r.since+1}:r)}));
 if(fault==='partial')g.setRecords(async(market,authority)=>({market,authority,records:g.records.slice(1)}));
 if(fault==='extra')g.setRecords(async(market,authority)=>({market,authority,records:[...g.records,g.records[0]!]}));
 if(fault==='extra-field')g.setRecords(async(market,authority)=>({market,authority,records:g.records.map(r=>({...r,bonus:1n}))}));
 if(fault==='throws')g.setRecords(async()=>{throw Error('records source unavailable');});
 await expect(runtime.prepare(g.draft)).rejects.toThrow();expect(g.requests).toHaveLength(1);expect(g.counts()).toEqual(none);expect(runtime.read()).toBeNull();
});

test('the_valve_needs_its_own_allow_opens_after_thirty_days_and_pays_the_valve_amount',async()=>{
 const g=await bonusClaimFixture(2,{clockUnix:BONUS_RESOLVED_TS+sdk.BONUS_VALVE_SECS}),runtime=createClaimRuntime(g.ports,g.expected);
 await expect(runtime.prepare(g.draft)).rejects.toThrow(/records required/);expect(g.requests).toHaveLength(0);
 const q=await runtime.prepare({...g.draft,allow:{valve:true}} as ClaimDraft),m=market(g);
 const valve=sdk.bonusValveWinnings(g.pp.shares[0]!,g.pp.buyCount,sdk.bonusFrozen(m),sdk.marketBonus(m).scalars.tau);
 expect(kinds(q.prepared.messageBase64)).toEqual([I.SettleBonusValve]);expect(q.review).toMatchObject({winnings:valve,amount:valve+g.pp.cashbackAccrued});
 expect(q.review.bonus).toEqual({path:'valve',step:1,steps:1,final:true,createsCursor:false,planned:valve+g.pp.cashbackAccrued});
 expect(valve).toBeLessThan(await planned(g));
 const early=await bonusClaimFixture(2);await expect(createClaimRuntime(early.ports,early.expected).prepare({...early.draft,allow:{valve:true}} as ClaimDraft)).rejects.toThrow(/records required/);expect(early.counts()).toEqual(none);
});

test('the_valve_is_refused_while_the_records_claim_works_and_offered_when_the_source_fails',async()=>{
 const g=await bonusClaimFixture(2,{clockUnix:BONUS_RESOLVED_TS+sdk.BONUS_VALVE_SECS});
 await expect(g.runtime.prepare({...g.draft,allow:{valve:true}} as ClaimDraft)).rejects.toThrow('Buy records are available');expect(g.counts()).toEqual(none);
 expect((await g.runtime.prepare(g.draft)).review.bonus?.path).toBe('records');g.runtime.invalidate();
 const down=createClaimRuntime({...g.ports,bonusRecords:{walletRecords:async()=>{throw Error('keeper down');}}},g.expected);
 expect(kinds((await down.prepare({...g.draft,allow:{valve:true}} as ClaimDraft)).prepared.messageBase64)).toEqual([I.SettleBonusValve]);
});

test('the_web_never_plans_the_fallback_and_waits_for_the_bonus_pass',async()=>{
 const g=await bonusClaimFixture(2,{finalState:sdk.BONUS_FINAL_OPEN,clockUnix:BONUS_RESOLVED_TS+sdk.BONUS_VALVE_SECS});
 for(const draft of [g.draft,{...g.draft,allow:{valve:true}},{...g.draft,allow:{fallback:true}},{...g.draft,allow:{valve:true,fallback:true}}])await expect(g.runtime.prepare(draft as ClaimDraft)).rejects.toThrow();
 await expect(g.runtime.prepare(g.draft)).rejects.toThrow(/bonus pass not final/);expect(g.requests).toHaveLength(0);expect(g.counts()).toEqual(none);
 const r=await bonusClaimFixture(2);expect((await r.runtime.prepare(r.draft)).review.bonus?.path).toBe('records');r.runtime.invalidate();
 for(const allow of [{fallback:true},{valve:false},{valve:'true'},{},{valve:true,fallback:false}])await expect(r.runtime.prepare({...r.draft,allow} as unknown as ClaimDraft)).rejects.toThrow('closed fields');
 expect(r.requests).toHaveLength(1);
});

test.each(['winnings','cashback','cursor-left','event-seq'] as const)('a_final_rule1_poststate_with_%s_off_the_plan_is_refused',async fault=>{
 const g=await bonusClaimFixture(2);
 expect((await g.runtime.prepare(g.draft)).review.bonus?.final).toBe(true);g.runtime.invalidate();
 g.setTamper(accounts=>{
  const m=sdk.getMarketDecoder().decode(accounts[0]!.data),d=sdk.getTokenCodec().decode(accounts[2]!.data),v=sdk.getTokenCodec().decode(accounts[3]!.data);
  const moved=(next:object)=>[wire(accounts[0]!.address,g.expected.program,sdk.getMarketEncoder().encode({...m,...next})),accounts[1]!,wire(accounts[2]!.address,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode({...d,amount:d.amount+1n})),wire(accounts[3]!.address,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode({...v,amount:v.amount-1n})),accounts[4]!];
  if(fault==='winnings')return moved({paidWinnings:m.paidWinnings+1n});
  if(fault==='cashback')return moved({paidCashback:m.paidCashback+1n});
  if(fault==='event-seq')return [wire(accounts[0]!.address,g.expected.program,sdk.getMarketEncoder().encode({...m,eventSeq:m.eventSeq+1n})),...accounts.slice(1)];
  return [...accounts.slice(0,4),g.cursorAccount(sdk.emptyBonusClaim())];
 });
 await expect(g.runtime.prepare(g.draft)).rejects.toThrow('Claim admission rejected');expect(g.counts()).toEqual(none);expect(g.runtime.read()).toBeNull();
});

test.each(['count','adjustment','chain','winning-shares','missing','closed-system','authority','funds','position','event-seq'] as const)('a_feed_poststate_with_cursor_%s_mismatch_is_refused',async fault=>{
 const g=await bonusClaimFixture(50);
 expect((await g.runtime.prepare(g.draft)).review.bonus?.step).toBe(1);g.runtime.invalidate();
 g.setTamper(accounts=>{
  const fed=sdk.getClaimCursorDecoder().decode(accounts[4]!.data),progress={chain:new Uint8Array(fed.chain),count:fed.count,adjustment:fed.adjustment,winningShares:fed.winningShares};
  const cursor=(next:object)=>[...accounts.slice(0,4),g.cursorAccount({...progress,...next})];
  if(fault==='count')return cursor({count:fed.count-1});
  if(fault==='adjustment')return cursor({adjustment:fed.adjustment+1n});
  if(fault==='chain')return cursor({chain:new Uint8Array(32).fill(7)});
  if(fault==='winning-shares')return cursor({winningShares:fed.winningShares+1n});
  if(fault==='missing')return [...accounts.slice(0,4),null];
  if(fault==='closed-system')return [...accounts.slice(0,4),wire(g.cursor,claimKey(0),new Uint8Array())];
  if(fault==='authority')return [...accounts.slice(0,4),wire(g.cursor,g.expected.program,sdk.getClaimCursorEncoder().encode({...fed,authority:claimKey(90)}))];
  if(fault==='funds'){const d=sdk.getTokenCodec().decode(accounts[2]!.data),v=sdk.getTokenCodec().decode(accounts[3]!.data);return [accounts[0]!,accounts[1]!,wire(accounts[2]!.address,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode({...d,amount:d.amount+1n})),wire(accounts[3]!.address,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode({...v,amount:v.amount-1n})),accounts[4]!];}
  if(fault==='position')return [accounts[0]!,wire(accounts[1]!.address,g.expected.program,sdk.getPositionEncoder().encode({...sdk.getPositionDecoder().decode(accounts[1]!.data),settled:true})),...accounts.slice(2)];
  const m=sdk.getMarketDecoder().decode(accounts[0]!.data);return [wire(accounts[0]!.address,g.expected.program,sdk.getMarketEncoder().encode({...m,eventSeq:m.eventSeq+1n})),...accounts.slice(1)];
 });
 await expect(g.runtime.prepare(g.draft)).rejects.toThrow();expect(g.counts()).toEqual(none);expect(g.runtime.read()).toBeNull();
});

test('a_cursor_claim_is_one_reviewed_transaction_per_step_fenced_by_the_journal_and_only_the_first_feed_pays_rent',async()=>{
 const g=await bonusClaimFixture(50),total=await planned(g)+g.pp.cashbackAccrued;
 const first=await g.runtime.prepare(g.draft);
 expect(kinds(first.prepared.messageBase64)).toEqual([I.FeedClaimCursor]);
 expect(first.review.bonus).toEqual({path:'cursor',step:1,steps:3,final:false,createsCursor:true,planned:total});
 expect(first.review).toMatchObject({amount:0n,winnings:0n,cashback:0n,refund:0n,rent:50_000n,solFee:5000n,solTotal:55_000n,solCap:55_000n});
 expect(g.debitRequests.at(-1)!.rentAccounts).toEqual([{kind:'claimCursor',address:g.cursor,payer:g.payer,space:sdk.getClaimCursorSize()}]);
 expect((await g.runtime.submit('step-1',first.review.scope,first.prepared)).state).toBe('RPCaccepted');
 // Until the first step is final the chain has not moved and the same scope refuses a second row.
 const early=await g.runtime.prepare(g.draft);expect(early.review.bonus?.step).toBe(1);
 await expect(g.runtime.submit('step-1-again',early.review.scope,early.prepared)).rejects.toThrow();expect(g.counts().signs).toBe(1);
 g.land('step-1');
 const second=await g.runtime.prepare(g.draft);
 expect(kinds(second.prepared.messageBase64)).toEqual([I.FeedClaimCursor]);expect(sdk.getFeedClaimCursorInstructionDataDecoder().decode(compiled(second.prepared.messageBase64).instructions[0]!.data!).expectedCount).toBe(sdk.BONUS_CLAIM_RECORDS);
 expect(second.review.bonus).toEqual({path:'cursor',step:2,steps:3,final:false,createsCursor:false,planned:total});
 expect(second.review).toMatchObject({amount:0n,rent:0n,solTotal:5000n});expect(g.debitRequests.at(-1)!.rentAccounts).toEqual([]);
 await g.runtime.submit('step-2',second.review.scope,second.prepared);g.land('step-2');
 const last=await g.runtime.prepare(g.draft);
 expect(kinds(last.prepared.messageBase64)).toEqual([I.SettleBonus]);
 expect(last.review.bonus).toEqual({path:'cursor',step:3,steps:3,final:true,createsCursor:false,planned:total});
 expect(last.review).toMatchObject({amount:total,rent:0n});expect(g.debitRequests.at(-1)!.rentAccounts).toEqual([]);
 await g.runtime.submit('step-3',last.review.scope,last.prepared);expect(g.counts().signs).toBe(3);
});

test('the_chain_clock_may_advance_before_signing_but_a_changed_claim_cursor_needs_a_new_review',async()=>{
 const g=await bonusClaimFixture(2),q=await g.runtime.prepare(g.draft),s=g.settleSnapshot();
 g.setSnapshot({...s,clockUnix:s.clockUnix!+5n,claimCursor:g.cursorAccount(sdk.emptyBonusClaim())});
 await expect(g.runtime.submit('id',q.review.scope,q.prepared)).rejects.toThrow('Native review changed');expect(g.counts()).toEqual(none);
 const h=await bonusClaimFixture(2),r=await h.runtime.prepare(h.draft),t=h.settleSnapshot();
 h.setSnapshot({...t,clockUnix:t.clockUnix!+5n});
 expect((await h.runtime.submit('id',r.review.scope,r.prepared)).state).toBe('RPCaccepted');expect(h.counts().signs).toBe(1);
 // Lamports sent to the vacant cursor PDA leave an empty system account: still no cursor, no new review.
 const v=await bonusClaimFixture(2),w=await v.runtime.prepare(v.draft),u=v.settleSnapshot();
 v.setSnapshot({...u,claimCursor:wire(v.cursor,claimKey(0),new Uint8Array())});
 expect((await v.runtime.submit('id',w.review.scope,w.prepared)).state).toBe('RPCaccepted');expect(v.counts().signs).toBe(1);
});
test('a_stale_cursor_is_closed_in_the_records_claim_and_the_close_is_counted_in_the_event_sequence',async()=>{
 const g=await bonusClaimFixture(2);g.setSnapshot({...g.settleSnapshot(),claimCursor:g.cursorAccount({...sdk.emptyBonusClaim(),count:1,adjustment:5n})});
 const q=await g.runtime.prepare(g.draft);
 expect(kinds(q.prepared.messageBase64)).toEqual([I.CloseClaimCursor,I.SettleBonus]);expect(q.review.bonus).toMatchObject({path:'records',step:1,steps:1,final:true});expect(q.review.amount).toBe(await planned(g)+g.pp.cashbackAccrued);
 const pre=sdk.getMarketDecoder().decode(g.settleSnapshot().marketAccount.data);
 g.setTamper(accounts=>{const m=sdk.getMarketDecoder().decode(accounts[0]!.data);return [wire(accounts[0]!.address,g.expected.program,sdk.getMarketEncoder().encode({...m,eventSeq:pre.eventSeq+1n})),...accounts.slice(1)];});
 await expect(g.runtime.prepare(g.draft)).rejects.toThrow('event sequence');expect(g.counts()).toEqual(none);
});

test('a_stale_cursor_with_more_records_than_one_claim_is_closed_in_its_own_step_that_pays_nothing',async()=>{
 const g=await bonusClaimFixture(50),stale=g.cursorAccount({...sdk.emptyBonusClaim(),count:1,adjustment:5n});g.setSnapshot({...g.settleSnapshot(),claimCursor:stale});
 const q=await g.runtime.prepare(g.draft);
 expect(kinds(q.prepared.messageBase64)).toEqual([I.CloseClaimCursor]);expect(q.review.bonus).toMatchObject({path:'cursor',step:1,final:false,createsCursor:false});
 expect(q.review.amount).toBe(0n);expect(q.review.rent).toBe(0n);
 // The close must leave no cursor behind.
 g.runtime.invalidate();g.setTamper(accounts=>[...accounts.slice(0,-1),stale]);
 await expect(g.runtime.prepare(g.draft)).rejects.toThrow('claim cursor not closed');expect(g.counts()).toEqual(none);
});
test.each(['rule-0','rule-0-native','rule-1-loser','rule-1-void','rule-1-fallback'] as const)('%s_claims_keep_the_settle_position_message_review_and_debits',async kind=>{
 const f=await claimFixture(kind==='rule-1-void'?'void':kind==='rule-1-loser'?'cashback':'winner');if(!('marketAccount' in f.snapshot))throw Error('fixture');
 const s=f.snapshot,program=f.expected.program;
 if(kind!=='rule-0'){
  const finalState=kind==='rule-1-fallback'?sdk.BONUS_FINAL_FALLBACK:kind==='rule-1-loser'?sdk.BONUS_FINAL_PASS:sdk.BONUS_FINAL_OPEN,rule=kind==='rule-0-native'?0:1;
  const reserved=rule===0?new Uint8Array(128):sdk.encodeMarketBonus({rule,finalState,openSecs:900,lastResumeTs:0n,resolvedTs:BONUS_RESOLVED_TS,buyChain:new Uint8Array(32).fill(3),scalars:finalState===sdk.BONUS_FINAL_PASS?{tau:sdk.BONUS_ONE/5n,k:0n,lam:1n}:{tau:0n,k:0n,lam:0n}});
  const pp={...f.pp,...(kind==='rule-1-loser'?{shares:[0n,25n,0n,0n,0n,0n,0n,0n]}:{}),reserved:rule===0?new Uint8Array(64):sdk.encodePositionChain(new Uint8Array(32).fill(4))};
  f.setSnapshot({...s,marketAccount:wire(s.marketAccount.address,program,sdk.getMarketEncoder().encode({...f.pm,buyCount:2n,reserved})),position:wire(s.position.address,program,sdk.getPositionEncoder().encode(pp)),claimCursor:null,clockUnix:BONUS_RESOLVED_TS+sdk.BONUS_VALVE_SECS});
  f.response.value.accounts=f.response.value.accounts!.map((a,i)=>{
   if(!a||i>1)return a;const bytes=sdk.decodeBase64(a.data[0]);
   const next=i===0?sdk.getMarketEncoder().encode({...sdk.getMarketDecoder().decode(bytes),buyCount:2n,reserved}):sdk.getPositionEncoder().encode({...sdk.getPositionDecoder().decode(bytes),shares:pp.shares,reserved:pp.reserved});
   return {...a,data:[sdk.encodeBase64(new Uint8Array(next)),'base64']};
  });
 }
 const q=await f.runtime.prepare(f.draft),payer=f.payer,market=s.marketAccount.address;
 // The builder as it was before rule 1: one settle_position, the wallet pays and signs alone.
 const [[config],[eventAuthority],[position],[vault]]=await Promise.all([sdk.findConfigPda({programAddress:program}),getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('__event_authority')]}),sdk.findPositionPda({market,buyer:payer},{programAddress:program}),sdk.findVaultPda({market},{programAddress:program})]);
 const instruction=sdk.getSettlePositionInstruction({config,market,position,authority:createNoopSigner(payer),vault,destination:s.destination.address,usdcMint:f.expected.mint,eventAuthority,program,tokenProgram:sdk.TOKEN_PROGRAM_ADDRESS},{programAddress:program});
 const before=compileTransaction(appendTransactionMessageInstructions([instruction],setTransactionMessageLifetimeUsingBlockhash({blockhash:s.blockhash,lastValidBlockHeight:s.lastValidBlockHeight},setTransactionMessageFeePayer(payer,createTransactionMessage({version:0})))));
 expect(q.prepared.messageBase64).toBe(sdk.encodeBase64(new Uint8Array(before.messageBytes)));
 expect(f.requests[0]!.params[1].accounts.addresses).toEqual(f.accounts.map(a=>a.address));expect(f.debitRequests[0]!.rentAccounts).toEqual([]);
 expect('bonus' in q.review).toBe(false);expect(q.review).toMatchObject({amount:f.total,winnings:f.winnings,cashback:f.cashback,refund:f.refund,rent:0n,solTotal:5000n});
});

test('the_review_shows_the_step_that_a_feed_pays_nothing_and_admits_rent_only_for_the_cursor_it_opens',async()=>{
 const g=await bonusClaimFixture(50),q=await g.runtime.prepare(g.draft),onSign=async()=>{};
 const view=render(<ClaimReview review={q.review} currentFingerprint={q.review.fingerprint} onSign={onSign}/>);
 fireEvent.click(screen.getByRole('button',{name:'Review claim'}));
 expect(screen.getByText(/Step 1 of 3/)).toBeTruthy();expect(screen.getByText(/This step pays 0/)).toBeTruthy();expect(screen.getByText(/rent comes back/)).toBeTruthy();
 expect((screen.getByRole('button',{name:'Sign claim'}) as HTMLButtonElement).disabled).toBe(false);view.unmount();
 for(const review of [{...q.review,bonus:{...q.review.bonus!,createsCursor:false}},{...q.review,bonus:undefined},{...q.review,amount:1n,cashback:1n},{...q.review,bonus:{...q.review.bonus!,step:3}},{...q.review,bonus:{...q.review.bonus!,final:true}}]){
  const next=render(<ClaimReview review={review} currentFingerprint={review.fingerprint} onSign={onSign}/>);fireEvent.click(screen.getByRole('button',{name:'Review claim'}));
  expect((screen.getByRole('button',{name:'Sign claim'}) as HTMLButtonElement).disabled).toBe(true);next.unmount();
 }
 const v=await bonusClaimFixture(2,{clockUnix:BONUS_RESOLVED_TS+sdk.BONUS_VALVE_SECS}),valve=await createClaimRuntime(v.ports,v.expected).prepare({...v.draft,allow:{valve:true}} as ClaimDraft);
 render(<ClaimReview review={valve.review} currentFingerprint={valve.review.fingerprint} onSign={onSign}/>);fireEvent.click(screen.getByRole('button',{name:'Review claim'}));
 expect(screen.getByText(/The valve pays without your buy records/)).toBeTruthy();expect(screen.queryByText(/Step 1 of 1/)).toBeNull();
});
