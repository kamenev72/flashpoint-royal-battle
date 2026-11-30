import {afterEach,expect,test} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {getCompiledTransactionMessageDecoder,getCompiledTransactionMessageEncoder} from '@solana/kit';
import * as sdk from '@flashpoint/client';
import {ClaimReview} from '../src/claims/claim-review';
import {ClaimPanel} from '../src/claims/claim-panel';
import {claimFixture,claimKey,deferred,returned,wire} from './fixtures/positions';
afterEach(cleanup);
test.each(['winner','cashback','zero','void','referral'] as const)('native_%s_review_uses_poststate_and_exact_final_message',async kind=>{
 const f=await claimFixture(kind),q=await f.runtime.prepare(f.draft);
 expect(q.review.amount).toBe(f.total);expect(q.review.winnings).toBe(f.winnings);expect(q.review.cashback).toBe(f.cashback);expect(q.review.refund).toBe(f.refund);
 expect(q.review.solFee).toBe(5000n);expect(q.review.rent).toBe(0n);expect(q.review.solCap).toBe(5000n);
 const request=f.requests[0]!;expect(request.params[1]).toMatchObject({sigVerify:false,commitment:'finalized',replaceRecentBlockhash:false,innerInstructions:true,minContextSlot:9});expect(request.params[1].accounts.addresses).toEqual(f.accounts.map(a=>a.address));
 const tx=sdk.decodeBase64(request.params[0]),compiled=getCompiledTransactionMessageDecoder().decode(sdk.decodeBase64(q.prepared.messageBase64));
 if(compiled.version!==0)throw Error('expected canonical v0 claim');
 expect(request.params[0]).toBe(q.prepared.wireBase64);expect(tx.length).toBeLessThanOrEqual(1232);expect(compiled.instructions).toHaveLength(1);expect(compiled.header.numSignerAccounts).toBe(1);expect(compiled.staticAccounts[0]).toBe(f.payer);expect(compiled.version).toBe(0);expect(compiled.addressTableLookups??[]).toHaveLength(0);
 expect(f.debitRequests[0]!.rentAccounts).toEqual([]);expect(f.counts().signs).toBe(0);expect(f.runtime.read()).toEqual(q.review);
});
test.each(['winner','referral'] as const)('revoked_classic_mint_%s_prepares_with_retained_inactive_authority_bytes',async kind=>{
 const f=await claimFixture(kind),data=new Uint8Array(f.snapshot.mintAccount.data);
 // SPL SetAuthority(None) clears the option tag but retains the prior authority body.
 data.fill(0xa5,4,36);data.fill(0x5a,50,82);
 expect(data[0]).toBe(0);expect(data[46]).toBe(0);
 f.setSnapshot({...f.snapshot,mintAccount:wire(f.expected.mint,sdk.TOKEN_PROGRAM_ADDRESS,data)});
 const prepared=await f.runtime.prepare(f.draft);
 expect(prepared.review.amount).toBe(f.total);expect(f.requests).toHaveLength(1);
 expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
});
test.each(['winner','referral'] as const)('classic_token_%s_prepares_with_retained_inactive_optional_bodies',async kind=>{
 const f=await claimFixture(kind);
 const retained=(account:sdk.WireAccount)=>{const data=new Uint8Array(account.data);data.fill(0xa5,76,108);data.fill(0x5a,113,121);data.fill(0x3c,133,165);return {...account,data};};
 if('destination' in f.snapshot)f.setSnapshot({...f.snapshot,destination:retained(f.snapshot.destination),vault:retained(f.snapshot.vault)});
 else f.setSnapshot({...f.snapshot,recipient:retained(f.snapshot.recipient),referralVault:retained(f.snapshot.referralVault)});
 for(const index of kind==='referral'?[1,2]:[2,3])f.response.value.accounts![index]=returned(retained(f.accounts[index]!));
 const prepared=await f.runtime.prepare(f.draft);
 expect(prepared.review.amount).toBe(f.total);expect(f.requests).toHaveLength(1);
 expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
});
test.each(['mint-tag','mint-trailing','mint-decimals','token-tag','token-trailing','token-owner'] as const)('revoked_classic_mint_%s_still_refuses_before_wallet',async fault=>{
 const f=await claimFixture(),mintBytes=new Uint8Array(f.snapshot.mintAccount.data);
 mintBytes.fill(0xa5,4,36);
 if(fault==='mint-tag')mintBytes[0]=2;
 if(fault==='mint-trailing')f.setSnapshot({...f.snapshot,mintAccount:{...f.snapshot.mintAccount,data:new Uint8Array([...mintBytes,0])}});
 else if(fault==='mint-decimals'){mintBytes[44]=9;f.setSnapshot({...f.snapshot,mintAccount:{...f.snapshot.mintAccount,data:mintBytes}});}
 else if(fault==='token-tag'||fault==='token-trailing'||fault==='token-owner'){
  if(!('destination' in f.snapshot))throw Error('fixture');
  const tokenBytes=new Uint8Array(f.snapshot.destination.data);tokenBytes.fill(0x5a,76,108);
  if(fault==='token-tag')tokenBytes[72]=2;
  if(fault==='token-owner')tokenBytes.set(new Uint8Array(32).fill(0x5a),32);
  f.setSnapshot({...f.snapshot,mintAccount:{...f.snapshot.mintAccount,data:mintBytes},destination:{...f.snapshot.destination,data:fault==='token-trailing'?new Uint8Array([...tokenBytes,0]):tokenBytes}});
 }else f.setSnapshot({...f.snapshot,mintAccount:{...f.snapshot.mintAccount,data:mintBytes}});
 await expect(f.runtime.prepare(f.draft)).rejects.toThrow();
 expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
});
test.each(['legacy',0] as const)('canonical_%s_claim_signs_once_persist_before_send',async version=>{
 const f=await claimFixture('winner',version),q=await f.runtime.prepare(f.draft),result=await f.runtime.submit('claim-id',q.review.scope,q.prepared);
 expect(result.state).toBe('RPCaccepted');expect(f.counts()).toEqual({signs:1,reserves:1,commits:1,sends:1});expect(f.rows.get('claim-id')!.packet).not.toBeNull();
});
test.each(['owner','executable','discriminator','version','market-pda','market-bump','vault-bump','position-pda','position-bump','authority','terminal','settled','destination-owner','destination-mint','vault-owner','config','mint-decimals','mint-canonical','genesis','context','height','expiry'] as const)('native_%s_refuses_before_wallet',async fault=>{
 const f=await claimFixture();if(!('marketAccount' in f.snapshot))throw Error('fixture');const s={...f.snapshot};
 const market=(delta:object)=>{s.marketAccount=wire(s.marketAccount.address,s.marketAccount.owner,sdk.getMarketEncoder().encode({...f.pm,...delta}));};
 const position=(delta:object)=>{s.position=wire(s.position.address,s.position.owner,sdk.getPositionEncoder().encode({...f.pp,...delta}));};
 if(fault==='owner')s.position={...s.position,owner:claimKey(90)};
 if(fault==='executable')s.position={...s.position,executable:true};
 if(fault==='discriminator'){const bytes=new Uint8Array(s.position.data);bytes[0]^=1;s.position={...s.position,data:bytes};}
 if(fault==='version')position({version:2});if(fault==='market-pda')s.marketAccount={...s.marketAccount,address:claimKey(91)};if(fault==='market-bump')market({bump:0});if(fault==='vault-bump')market({vaultBump:0});if(fault==='position-pda')s.position={...s.position,address:claimKey(91)};if(fault==='position-bump')position({bump:0});if(fault==='authority')position({authority:claimKey(91)});if(fault==='terminal')market({status:0});if(fault==='settled')position({settled:true});
 if(fault==='destination-owner')s.destination=wire(s.destination.address,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(f.token(claimKey(91),123n)));
 if(fault==='destination-mint')s.destination=wire(s.destination.address,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode({...f.token(f.payer,123n),mint:claimKey(91)}));
 if(fault==='vault-owner')s.vault=wire(s.vault.address,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(f.token(f.payer,1_000_000_000n)));
 if(fault==='config'){const c=sdk.getConfigDecoder().decode(s.config.data);s.config=wire(s.config.address,s.config.owner,sdk.getConfigEncoder().encode({...c,usdcMint:claimKey(91)}));}
 if(fault==='mint-decimals'){const m=sdk.getMintCodec().decode(s.mintAccount.data);s.mintAccount=wire(s.mint,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getMintCodec().encode({...m,decimals:9}));}
 if(fault==='mint-canonical')s.mintAccount={...s.mintAccount,data:new Uint8Array([...s.mintAccount.data,0])};if(fault==='genesis')s.genesis=claimKey(91);if(fault==='context')s.contextSlot=9007199254740992n;if(fault==='height')s.blockHeight=201n;if(fault==='expiry')s.expiresAt=Date.now()-1;
 f.setSnapshot(s);await expect(f.runtime.prepare(f.draft)).rejects.toThrow();expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
});
test.each(['minimum','overbalance','wrong-ledger','ledger-bump','referrer','vault-pda','vault-authority','recipient-vault'] as const)('global_referral_%s_refuses_without_market_prerequisite',async fault=>{
 const f=await claimFixture('referral');if(!('ledger' in f.snapshot)||f.draft.kind!=='claim_referral')throw Error('fixture');const s={...f.snapshot};let draft={...f.draft};
 if(fault==='minimum')draft.amount=9_999_999n;if(fault==='overbalance')draft.amount=10_000_001n;if(fault==='wrong-ledger')s.ledger={...s.ledger,address:claimKey(90)};
 if(fault==='ledger-bump'||fault==='referrer')s.ledger=wire(s.ledger.address,s.ledger.owner,sdk.getReferrerLedgerEncoder().encode({...f.ld,...(fault==='ledger-bump'?{bump:0}:{referrer:claimKey(90)})}));
 if(fault==='vault-pda')s.referralVault={...s.referralVault,address:claimKey(90)};if(fault==='vault-authority')s.referralVault=wire(s.referralVault.address,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(f.token(f.payer,1_000_000_000n)));if(fault==='recipient-vault'){draft.recipient=s.referralVault.address;s.recipient=s.referralVault;}
 f.setSnapshot(s);await expect(f.runtime.prepare(draft)).rejects.toThrow();expect(f.counts().signs).toBe(0);
});
test.each(['missing','null','owner','position-field','market-field','counter','eventSeq','spl','token-field','refund'] as const)('simulation_%s_rejects_native_poststate',async fault=>{
 const f=await claimFixture();let a=f.response.value.accounts!;
 if(fault==='missing')a.pop();if(fault==='null')a[1]=null;if(fault==='owner')a[1]={...a[1]!,owner:claimKey(90)};
 if(fault==='position-field')a[1]=returned(wire(f.accounts[1]!.address,f.expected.program,sdk.getPositionEncoder().encode({...f.pp,settled:true,grossPaid:9n})));
 if(['market-field','counter','eventSeq','refund'].includes(fault)){const post=sdk.getMarketDecoder().decode(f.accounts[0]!.data);const delta=fault==='market-field'?{epoch:99}:fault==='counter'?{paidWinnings:10n}:fault==='eventSeq'?{eventSeq:4n}:{paidRefunds:4n};a[0]=returned(wire(f.accounts[0]!.address,f.expected.program,sdk.getMarketEncoder().encode({...post,...delta})));}
 if(fault==='spl'||fault==='token-field'){const post=sdk.getTokenCodec().decode(f.accounts[2]!.data);a[2]=returned(wire(f.accounts[2]!.address,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode({...post,...(fault==='spl'?{amount:124n}:{closeAuthority:claimKey(90)})})));}
 await expect(f.runtime.prepare(f.draft)).rejects.toThrow();expect(f.counts().signs).toBe(0);
});
test.each([null,undefined])('simulation_accounts_%s_rejected_before_wallet',async accounts=>{
 const f=await claimFixture();f.response.value.accounts=accounts;
 await expect(f.runtime.prepare(f.draft)).rejects.toThrow('Claim admission rejected: simulation context/accounts/error');expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
});
test.each([['pre','winner'],['post','winner'],['pre','referral'],['post','referral']] as const)('trailing_token_bytes_%s_%s_refuse_before_wallet',async(phase,kind)=>{
 const f=await claimFixture(kind);
 if(phase==='pre'){
  if('destination' in f.snapshot){const account=f.snapshot.destination;f.setSnapshot({...f.snapshot,destination:{...account,data:new Uint8Array([...account.data,0])}});}
  else{const account=f.snapshot.recipient;f.setSnapshot({...f.snapshot,recipient:{...account,data:new Uint8Array([...account.data,0])}});}
 }else{const index=kind==='referral'?1:2,account=f.accounts[index]!;f.response.value.accounts![index]=returned({...account,data:new Uint8Array([...account.data,0])});}
 await expect(f.runtime.prepare(f.draft)).rejects.toThrow(/canonical.*bytes/i);expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
});
test.each(['ledger-field','claimed','seq','spl'] as const)('referral_poststate_%s_rejected',async fault=>{
 const f=await claimFixture('referral'),a=f.response.value.accounts!;
 if(fault==='spl'){const token=sdk.getTokenCodec().decode(f.accounts[1]!.data);a[1]=returned(wire(f.accounts[1]!.address,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode({...token,amount:123n})));}
 else{const ledger=sdk.getReferrerLedgerDecoder().decode(f.accounts[0]!.data);a[0]=returned(wire(f.accounts[0]!.address,f.expected.program,sdk.getReferrerLedgerEncoder().encode({...ledger,...(fault==='ledger-field'?{rentRefundTo:claimKey(90)}:fault==='claimed'?{claimedTotal:19n}:{seq:5n})})));}
 await expect(f.runtime.prepare(f.draft)).rejects.toThrow();expect(f.counts().signs).toBe(0);
});
test.each(['fee','balance','cap-change','overflow'] as const)('mandatory_%s_disables_claim_prompt',async fault=>{
 const f=await claimFixture();f.setDebitChange(p=>{if(fault==='fee')p.fee.value=null;if(fault==='balance')p.accounts.payerLamports=null;if(fault==='overflow')p.fee.value=1n<<64n;});
 if(fault==='overflow')await expect(f.runtime.prepare(f.draft)).rejects.toThrow();else{const q=await f.runtime.prepare(f.draft);if(fault==='cap-change')f.setDebitChange(p=>{p.fee.value=5001n;});await expect(f.runtime.submit('id',q.review.scope,q.prepared)).rejects.toThrow();}
 expect(f.counts().signs).toBe(0);
});
test.each(['native','debits','reserve','wallet'] as const)('generation_fence_at_%s_prevents_late_signed_persist_send',async phase=>{
 const f=await claimFixture(),wait=deferred<void>();
 if(phase==='native')f.setNativeWait(wait.promise);if(phase==='debits')f.setDebitWait(wait.promise);
 let pending:Promise<unknown>;
 if(phase==='native'||phase==='debits')pending=f.runtime.prepare(f.draft);else{const q=await f.runtime.prepare(f.draft);if(phase==='reserve'){f.setReserveWait(wait.promise);f.setDuringReserve(()=>f.runtime.invalidate());}else{f.setSignWait(wait.promise);f.setDuringSign(()=>f.runtime.invalidate());}pending=f.runtime.submit('id',q.review.scope,q.prepared);}
 const refusal=expect(pending).rejects.toThrow();if(phase==='debits')await waitFor(()=>expect(f.debitRequests).toHaveLength(1));if(phase==='native'||phase==='debits')f.runtime.invalidate();wait.resolve();await refusal;expect(f.counts().commits).toBe(0);expect(f.counts().sends).toBe(0);expect(f.runtime.read()).toBeNull();
});
test('selected_wallet_object_replacement_during_native_read_refuses',async()=>{const f=await claimFixture(),wait=deferred<void>();f.setNativeWait(wait.promise);const p=f.runtime.prepare(f.draft),refusal=expect(p).rejects.toThrow();f.setWallet({...f.wallet});wait.resolve();await refusal;expect(f.counts().signs).toBe(0);});
test('full_packet_is_captured_before_refresh_and_alternate_fingerprint_refused',async()=>{
 const f=await claimFixture(),q=await f.runtime.prepare(f.draft),wait=deferred<void>();const packet={...q.prepared,requiredSigners:[...q.prepared.requiredSigners]};f.setNativeWait(wait.promise);const submit=f.runtime.submit('id',q.review.scope,packet);packet.blockhash=claimKey(90);packet.requiredSigners[0]=claimKey(90);wait.resolve();await submit;expect(f.counts().signs).toBe(1);
 const g=await claimFixture(),review=await g.runtime.prepare(g.draft);await expect(g.runtime.submit('id',review.review.scope,{...review.prepared,reviewFingerprint:'b'.repeat(64)})).rejects.toThrow();expect(g.counts().signs).toBe(0);
});
test.each(['hidden-instruction','extra-key','role','recipient','amount'] as const)('caller_%s_cannot_change_canonical_packet',async fault=>{
 const f=await claimFixture('referral'),q=await f.runtime.prepare(f.draft);let p={...q.prepared};
 if(fault==='extra-key')p={...p,extra:'instruction'} as typeof p;
 else if(fault==='recipient'||fault==='amount'){const next={...f.draft,...(fault==='recipient'?{recipient:claimKey(90)}:{amount:11_000_000n})};await expect(f.runtime.prepare(next)).rejects.toThrow();return;}
 else{const c=getCompiledTransactionMessageDecoder().decode(sdk.decodeBase64(p.messageBase64));if(c.version!==0&&c.version!=='legacy')throw Error('expected canonical legacy/v0 claim');const altered=fault==='role'?{...c,header:{...c.header,numReadonlyNonSignerAccounts:c.header.numReadonlyNonSignerAccounts-1}}:{...c,instructions:[...c.instructions,c.instructions[0]!]};const bytes=getCompiledTransactionMessageEncoder().encode(altered);p.messageBase64=sdk.encodeBase64(bytes);p.messageSha256=await sdk.hashBytes(bytes);}
 await expect(f.runtime.submit('id',q.review.scope,p)).rejects.toThrow();expect(f.counts().signs).toBe(0);
});
test('UNKNOWN_reload_doubleclick_scope_preserves_original_packet_and_resend',async()=>{
 const f=await claimFixture(),q=await f.runtime.prepare(f.draft);f.loseSend();await Promise.all([f.runtime.submit('id',q.review.scope,q.prepared),f.runtime.submit('id',q.review.scope,q.prepared)]);expect(f.counts().signs).toBe(1);expect(f.rows.get('id')!.state).toBe('UNKNOWN');
 const original=f.rows.get('id')!.packet;const reloaded=(await import('../src/claims/claim-runtime')).createClaimRuntime(f.ports,f.expected);await reloaded.track('id');await reloaded.resend('id');expect(f.rows.get('id')!.packet).toBe(original);expect(f.sent[1]).toEqual(f.sent[0]);expect(f.counts().signs).toBe(1);
 await expect(f.runtime.submit('other',q.review.scope,q.prepared)).rejects.toThrow();expect(f.counts().signs).toBe(1);
});
test('fresh_native_bytes_and_monotone_lifetime_must_match_review_before_prompt',async()=>{
 const f=await claimFixture(),q=await f.runtime.prepare(f.draft);f.setSnapshot({...f.snapshot,blockHeight:201n});await expect(f.runtime.submit('id',q.review.scope,q.prepared)).rejects.toThrow();expect(f.counts().signs).toBe(0);
 const g=await claimFixture(),r=await g.runtime.prepare(g.draft);if(!('position' in g.snapshot))throw Error('fixture');g.setSnapshot({...g.snapshot,position:wire(g.snapshot.position.address,g.expected.program,sdk.getPositionEncoder().encode({...g.pp,grossPaid:3n}))});await expect(g.runtime.submit('id',r.review.scope,r.prepared)).rejects.toThrow();expect(g.counts().signs).toBe(0);
});
test('review_exact_USDC_SOL_zero_allowed_focus_and_frozen_full_object',async()=>{
 const f=await claimFixture('zero'),q=await f.runtime.prepare(f.draft);let signed=0;const onSign=async()=>{signed++;};const view=render(<ClaimReview review={q.review} currentFingerprint={q.review.fingerprint} onSign={onSign}/>);
 fireEvent.click(screen.getByRole('button',{name:'Review claim'}));const button=screen.getByRole('button',{name:'Sign claim'}) as HTMLButtonElement;expect(button.disabled).toBe(false);fireEvent.click(screen.getByText('Transaction details'));expect(screen.getAllByText('0.000000 USDC').length).toBeGreaterThan(0);expect(screen.getAllByText('0.000005000 SOL').length).toBeGreaterThan(0);
 await waitFor(()=>expect(document.activeElement).not.toBe(document.body));view.rerender(<ClaimReview review={{...q.review,recipient:claimKey(90)}} currentFingerprint={q.review.fingerprint} onSign={onSign}/>);expect(button.disabled).toBe(true);fireEvent.click(button);expect(signed).toBe(0);
});
test('unknown_debits_and_sign_error_are_visible_without_new_prompt',async()=>{
 const f=await claimFixture(),q=await f.runtime.prepare(f.draft);const view=render(<ClaimReview review={{...q.review,solFee:null}} currentFingerprint={q.review.fingerprint} onSign={async()=>{throw Error('synthetic refused');}}/>);fireEvent.click(screen.getByRole('button',{name:'Review claim'}));expect((screen.getByRole('button',{name:'Sign claim'}) as HTMLButtonElement).disabled).toBe(true);
 cleanup();render(<ClaimReview review={q.review} currentFingerprint={q.review.fingerprint} onSign={async()=>{throw Error('synthetic refused');}}/>);fireEvent.click(screen.getByRole('button',{name:'Review claim'}));fireEvent.click(screen.getByRole('button',{name:'Sign claim'}));await screen.findByText('Signing did not complete. Check the details before trying again.');fireEvent.click(screen.getByText('Transaction details'));await screen.findByText('synthetic refused');view.unmount();
});
test('claim_panel_loading_unavailable_settled_and_manual_global_referral',async()=>{
 const received:unknown[]=[];const onPrepare=async(draft:unknown)=>{received.push(draft);};const view=render(<ClaimPanel status="loading" onPrepare={onPrepare}/>);expect(screen.getByRole('status').textContent).toContain('Loading');view.rerender(<ClaimPanel status="unavailable" reason="No native state" onPrepare={onPrepare}/>);expect(screen.getByRole('alert').textContent).toContain('No native state');view.rerender(<ClaimPanel status="settled" referralBalance={10_000_000n} pendingUnswept={1_000_000n} onPrepare={onPrepare}/>);expect(screen.getByText('Position already claimed')).toBeTruthy();fireEvent.click(screen.getByText('Transaction details'));expect(screen.getAllByText(/Not yet swept into ledger/).length).toBe(2);
 fireEvent.change(screen.getByLabelText('Recipient token account'),{target:{value:claimKey(4)}});fireEvent.change(screen.getByLabelText('Referral amount, USDC'),{target:{value:'10.000000'}});fireEvent.click(screen.getByRole('button',{name:'Review referral'}));await waitFor(()=>expect(received).toEqual([{kind:'claim_referral',recipient:claimKey(4),amount:10_000_000n}]));
});


async function confirmedDevnetClaimFixture(kind:Parameters<typeof claimFixture>[0]='winner'){
 const f=await claimFixture(kind),kit=await import('@solana/kit'),program=sdk.FLASHPOINT_MARKET_PROGRAM_ADDRESS;
 const [config,configBump]=await sdk.findConfigPda(),[referralVault,referralVaultBump]=await sdk.findReferralVaultPda();
 const [market,marketBump]=await kit.getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('market'),f.pm.marketId]});
 const [position,positionBump]=await sdk.findPositionPda({market,buyer:f.payer}),[vault,vaultBump]=await sdk.findVaultPda({market}),[ledger,ledgerBump]=await sdk.findReferrerLedgerPda({referrer:f.payer});
 const c={...sdk.getConfigDecoder().decode(f.snapshot.config.data),bump:configBump,seq:1n,referralVault,referralVaultBump,koraPaymentDestination:claimKey(0),maxNetworkFeeMicro:0n,reserved:new Uint8Array(128)};
 const configAccount=wire(config,program,sdk.getConfigEncoder().encode(c)),mintAccount=wire(f.snapshot.mint,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getMintCodec().encode({mintAuthority:null,supply:1_000_000_000n,decimals:6,isInitialized:true,freezeAuthority:null}));
 const elf=new Uint8Array(64);elf.set([0x7f,69,76,70,2,1,1]);const loader=kit.address('BPFLoaderUpgradeab1e11111111111111111111111');
 const profileInput={schemaVersion:1,rpcUrl:'https://api.devnet.solana.com',expectedGenesisHash:f.snapshot.genesis,programAddress:program,configAddress:config,mintAddress:f.snapshot.mint,elfSha256:await sdk.hashBytes(elf),elfByteLength:64,abiSha256:'b'.repeat(64),roles:{admin:c.admin,creatorAuthority:c.creatorAuthority,resolverAuthority:c.resolverAuthority,pauserAuthority:c.pauserAuthority},treasuryDestination:c.treasuryDestination,referralVault,upgradeAuthority:claimKey(10)},profile=sdk.admitDevnetProfile(profileInput);
 const [programData]=await kit.getProgramDerivedAddress({programAddress:loader,seeds:[kit.getAddressEncoder().encode(program)]}),pb=new Uint8Array(36),pd=new Uint8Array(109);
 new DataView(pb.buffer).setUint32(0,2,true);pb.set(kit.getAddressEncoder().encode(programData),4);new DataView(pd.buffer).setUint32(0,3,true);new DataView(pd.buffer).setBigUint64(4,7n,true);pd[12]=1;pd.set(kit.getAddressEncoder().encode(claimKey(10)),13);pd.set(elf,45);
 const row=(a:sdk.WireAccount,executable=false)=>({...a,executable,lamports:1n,space:a.data.length});
 const observation={commitment:'confirmed' as const,contextSlot:9,genesisHash:profile.expectedGenesisHash,abiSha256:profile.abiSha256,deploymentSlot:7n,program:row(wire(program,loader,pb),true),programData:row(wire(programData,loader,pd)),config:row(configAccount),mint:row(mintAccount),referralVault:row(wire(referralVault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(f.token(config,1_000_000_000n))))};
 const api=sdk as unknown as {admitDevnetQuoteAccounts?:(p:sdk.DevnetProfile,s:unknown)=>Promise<sdk.AdmittedLocalRehearsalQuoteAccounts>};
 expect(typeof api.admitDevnetQuoteAccounts).toBe('function');const proof=await api.admitDevnetQuoteAccounts!(profile,observation);
 const context={...f.snapshot,program,config:configAccount,mintAccount,quoteCommitment:'confirmed' as const,quoteProfile:profile,quoteAdmission:proof};
 let latest=(kind==='referral'?{...context,ledger:wire(ledger,program,sdk.getReferrerLedgerEncoder().encode({...f.ld,bump:ledgerBump})),referralVault:wire(referralVault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(f.token(config,1_000_000_000n)))}:{...context,marketAccount:wire(market,program,sdk.getMarketEncoder().encode({...f.pm,bump:marketBump,vaultBump})),position:wire(position,program,sdk.getPositionEncoder().encode({...f.pp,bump:positionBump,market})),vault:wire(vault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(f.token(market,1_000_000_000n)))}) as unknown as import('../src/claims/claim-runtime').NativeClaimSnapshot;
 const post=f.accounts.map((a,i)=>{
  if(kind==='referral'){if(i===0)return wire(ledger,program,sdk.getReferrerLedgerEncoder().encode({...sdk.getReferrerLedgerDecoder().decode(a.data),bump:ledgerBump}));if(i===2)return wire(referralVault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(f.token(config,990_000_000n)));return a;}
  if(i===0)return wire(market,program,sdk.getMarketEncoder().encode({...sdk.getMarketDecoder().decode(a.data),bump:marketBump,vaultBump}));
  if(i===1)return wire(position,program,sdk.getPositionEncoder().encode({...sdk.getPositionDecoder().decode(a.data),bump:positionBump,market}));
  if(i===3)return wire(vault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(f.token(market,1_000_000_000n-f.total)));return a;
 });
 f.response.value.accounts=post.map(returned);
 const draft=f.draft.kind==='settle_position'?{...f.draft,market}:f.draft,expected={...f.expected,program};
 const debitCalls:{request:import('../src/purchases/purchase-runtime').MandatoryDebitsRequest;binding?:import('../src/purchases/purchase-runtime').DevnetDebitBinding}[]=[],originalNative=f.ports.getNativeState,originalDebits=f.ports.getMandatoryDebits,ports={...f.ports,getNativeState:async(...args:Parameters<typeof originalNative>)=>{await originalNative(...args);return latest;},getMandatoryDebits:async(request:import('../src/purchases/purchase-runtime').MandatoryDebitsRequest,binding?:import('../src/purchases/purchase-runtime').DevnetDebitBinding)=>{debitCalls.push({request,binding});return originalDebits(request);}};
 Object.defineProperty(ports.rpc,'configuredProfile',{value:profile,enumerable:true,configurable:true});
 const runtime=(await import('../src/claims/claim-runtime')).createClaimRuntime(ports,expected);
 return {...f,runtime,ports,draft,expected,profile,proof,profileInput,observation,debitCalls,snapshot:latest,setSnapshot:(s:typeof latest)=>{latest=s;}};
}
test.each(['winner','cashback','zero','void','referral'] as const)('confirmed_devnet_claim_%s_preserves_economics_and_profile_through_v2_reservation',async kind=>{
 const f=await confirmedDevnetClaimFixture(kind),q=await f.runtime.prepare(f.draft);
 expect(q.review).toMatchObject({amount:f.total,winnings:f.winnings,cashback:f.cashback,refund:f.refund,solFee:5000n,rent:0n,solCap:5000n});
 expect(f.requests[0]!.params[1].commitment).toBe('confirmed');expect(q.prepared.packetVersion).toBe(2);expect(q.prepared.configuredProfile?.rpcUrl).toBe('https://api.devnet.solana.com');
 expect(sdk.admitDevnetProfile(q.prepared.configuredProfile).canonicalIdentity).toBe(f.profile.canonicalIdentity);
 expect((await f.runtime.submit('confirmed-id',q.review.scope,q.prepared)).state).toBe('RPCaccepted');
 expect(f.counts()).toEqual({signs:1,reserves:1,commits:1,sends:1});expect(f.rows.get('confirmed-id')!.configuredProfile).toEqual(q.prepared.configuredProfile);
});
test.each(['proof-clone','proof-proxy','profile-clone','profile-proxy','profile-revoked','other-profile','finalized','stale','config','mint'] as const)('confirmed_devnet_claim_%s_refuses_before_simulation_or_wallet',async fault=>{
 const f=await confirmedDevnetClaimFixture(),s={...f.snapshot};
 if(fault==='proof-clone')s.quoteAdmission={...f.proof};if(fault==='profile-clone')s.quoteProfile={...f.profile} as never;
 if(fault==='proof-proxy')s.quoteAdmission=new Proxy(f.proof,{});if(fault==='profile-proxy')s.quoteProfile=new Proxy(f.profile,{get(){throw Error('must not read');}}) as never;
 if(fault==='profile-revoked'){const r=Proxy.revocable(f.profile,{});r.revoke();s.quoteProfile=r.proxy as never;}
 if(fault==='other-profile')s.quoteProfile=(await confirmedDevnetClaimFixture()).profile as never;
 if(fault==='finalized')s.quoteCommitment='finalized' as never;if(fault==='stale')s.contextSlot=10n;
 if(fault==='config')s.config={...s.config,data:new Uint8Array(s.config.data)};if(fault==='config')(s.config.data as Uint8Array)[4]^=1;
 if(fault==='mint')s.mintAccount={...s.mintAccount,data:new Uint8Array(s.mintAccount.data)};if(fault==='mint')(s.mintAccount.data as Uint8Array)[44]^=1;
 f.setSnapshot(s);await expect(f.runtime.prepare(f.draft)).rejects.toThrow();expect(f.requests).toHaveLength(0);expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
});
test('confirmed_devnet_claim_original_profile_cannot_change_on_fresh_review_or_sender_port',async()=>{
 const f=await confirmedDevnetClaimFixture(),q=await f.runtime.prepare(f.draft),sdkApi=sdk as unknown as {admitDevnetQuoteAccounts:(p:sdk.DevnetProfile,s:unknown)=>Promise<unknown>};
 const input=q.prepared.configuredProfile!,other=sdk.admitDevnetProfile(input),proof=await sdkApi.admitDevnetQuoteAccounts(other,f.observation);
 f.setSnapshot({...f.snapshot,quoteProfile:other as never,quoteAdmission:proof as never});
 await expect(f.runtime.submit('id',q.review.scope,q.prepared)).rejects.toThrow();expect(f.counts().signs).toBe(0);expect(f.counts().reserves).toBe(0);
 const g=await confirmedDevnetClaimFixture(),r=await g.runtime.prepare(g.draft);
 Object.defineProperty(g.ports.rpc,'configuredProfile',{value:sdk.admitDevnetProfile({...r.prepared.configuredProfile!,roles:{...g.profile.roles,admin:claimKey(90)}}),enumerable:true,configurable:true});
 await expect(g.runtime.submit('id',r.review.scope,r.prepared)).rejects.toThrow();expect(g.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
});
test('confirmed_devnet_claim_await_tampering_refuses_and_UNKNOWN_reload_resends_original_v2_packet',async()=>{
 const f=await confirmedDevnetClaimFixture(),wait=deferred<void>();f.setNativeWait(wait.promise);
 const pending=f.runtime.prepare(f.draft),refused=expect(pending).rejects.toThrow();f.setSnapshot({...f.snapshot,quoteAdmission:{...f.proof}});wait.resolve();await refused;expect(f.counts().signs).toBe(0);
 const g=await confirmedDevnetClaimFixture(),q=await g.runtime.prepare(g.draft);g.loseSend();
 await Promise.all([g.runtime.submit('id',q.review.scope,q.prepared),g.runtime.submit('id',q.review.scope,q.prepared)]);expect(g.rows.get('id')!.state).toBe('UNKNOWN');
 const original=g.rows.get('id')!.packet,reloaded=(await import('../src/claims/claim-runtime')).createClaimRuntime(g.ports,g.expected);
 await reloaded.track('id');await reloaded.resend('id');expect(g.rows.get('id')!.packet).toBe(original);expect(g.sent[1]).toEqual(g.sent[0]);expect(g.counts().signs).toBe(1);expect(JSON.parse(original!).packetVersion).toBe(2);
});


test('confirmed_devnet_debit_binding_claim_keeps_original_proof_when_latest_claim_bank_advances',async()=>{
 const f=await confirmedDevnetClaimFixture(),q=await f.runtime.prepare(f.draft),original=f.debitCalls[0]!.binding;
 expect(original?.profile).toBe(f.profile);expect(original?.quoteAccounts).toBe(f.proof);expect(Object.isFrozen(original)).toBe(true);
 const fresh=await sdk.admitDevnetQuoteAccounts(f.profile,{...f.observation,contextSlot:11});
 f.setSnapshot({...f.snapshot,contextSlot:11n,quoteAdmission:fresh});
 expect((await f.runtime.submit('original-claim',q.review.scope,q.prepared)).state).toBe('RPCaccepted');
 expect(f.debitCalls).toHaveLength(2);expect(f.debitCalls[0]!.request.minContextSlot).toBe(10n);expect(f.debitCalls[1]!.request.minContextSlot).toBe(11n);
 expect(f.debitCalls[1]!.binding).toBe(original);expect(original!.quoteAccounts.contextSlot).toBe(9);expect(original!.quoteAccounts).not.toBe(fresh);
});
test('confirmed_devnet_debit_binding_claim_foreign_sender_refuses_before_simulation_and_debit',async()=>{
 const f=await confirmedDevnetClaimFixture();Object.defineProperty(f.ports.rpc,'configuredProfile',{value:sdk.admitDevnetProfile(f.profileInput),enumerable:true,configurable:true});
 await expect(f.runtime.prepare(f.draft)).rejects.toThrow();expect(f.requests).toHaveLength(0);expect(f.debitCalls).toHaveLength(0);expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
});
test('confirmed_devnet_debit_binding_claim_quote_accessor_refuses_without_reading_or_debit',async()=>{
 const f=await confirmedDevnetClaimFixture();let reads=0;
 const snapshot=Object.defineProperty({...f.snapshot},'quoteAdmission',{enumerable:true,get(){reads++;throw Error('untrusted quote accessor');}});
 f.setSnapshot(snapshot);await expect(f.runtime.prepare(f.draft)).rejects.toThrow();expect(reads).toBe(0);expect(f.requests).toHaveLength(0);expect(f.debitCalls).toHaveLength(0);
});
test('confirmed_devnet_debit_binding_claim_sender_drift_during_native_await_refuses_before_debit',async()=>{
 const f=await confirmedDevnetClaimFixture(),q=await f.runtime.prepare(f.draft),wait=deferred<void>();f.setNativeWait(wait.promise);
 const pending=f.runtime.submit('claim-drift',q.review.scope,q.prepared),refused=expect(pending).rejects.toThrow();
 Object.defineProperty(f.ports.rpc,'configuredProfile',{value:sdk.admitDevnetProfile(f.profileInput),enumerable:true,configurable:true});wait.resolve();await refused;
 expect(f.debitCalls).toHaveLength(1);expect(f.counts()).toEqual({signs:0,reserves:0,commits:0,sends:0});
});
