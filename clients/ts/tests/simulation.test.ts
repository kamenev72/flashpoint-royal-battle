import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { address, blockhash, createNoopSigner, getAddressEncoder, getBase58Decoder, getBase58Encoder, getProgramDerivedAddress, type ReadonlyUint8Array } from '@solana/kit';
import { getTokenEncoder, getTokenDecoder as getTokenDecoderForTestFactory, getMintEncoder, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import * as g from '../src/generated/index.js';
import { buildUnsignedBuy, simulateBuyQuote, simulateFinalBuy, loopbackSimulationTransport, type SimulationResponse } from '../src/simulation.js';
import * as simulation from '../src/simulation.js';
import { admitDevnetProfile, type DevnetProfile } from '../src/config.js';
import type { SimulationRequest, SimulationTransport } from '../src/simulation.js';
import { repoRoot } from '../tools/codegen.mjs';
import type { WireAccount } from '../src/accounts.js';
import * as accountAdmission from '../src/accounts.js';
import { fingerprint } from '../src/quote.js';
const key=(n:number)=>address(getBase58Decoder().decode(new Uint8Array(32).fill(n)));
const vectors=JSON.parse(readFileSync(repoRoot()+'/clients/ts/tests/fixtures/abi-vectors.json','utf8'));
const cases=JSON.parse(readFileSync(repoRoot()+'/clients/ts/tests/fixtures/simulation-cases.json','utf8'));
async function fixture(k=2,first=false,referral=false,version:'legacy'|0='legacy',program=key(1)) {
  const buyer=key(2),mint=key(3),buyerToken=key(4),payer=key(5),referrer=key(6);
  const base=g.getMarketDecoder().decode(Buffer.from(vectors.vectors.find((v:any)=>v.category==='account'&&v.name==='Market').hex,'hex'));
  const [market,marketBump]=await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('market'),base.marketId]});
  const [position,positionBump]=await g.findPositionPda({market,buyer},{programAddress:program});const [vault,vaultBump]=await g.findVaultPda({market},{programAddress:program});
  const [config,configBump]=await g.findConfigPda({programAddress:program});
  const authority=(await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('__event_authority')]}))[0];
  const [accrual,accrualBump]=await g.findReferralAccrualPda({market,referrer},{programAddress:program});
  const wire=(a:ReturnType<typeof key>,owner:ReturnType<typeof key>,data:ReadonlyUint8Array):WireAccount=>({address:a,owner,data});
  const pm={...base,version:1,bump:marketBump,vaultBump,k,status:0,epoch:2,admissionDeadlineSlot:0n,eventSeq:2n,reserveR:10n,feeLocked:0n,totalGross:10n,buyCount:1n,cashbackAccrued:0n,referralAccrued:0n,outcomes:Array.from({length:8},()=>({r:0n,s:0n,p:1n}))};
  const pp={version:1,bump:positionBump,market,authority:buyer,rentRefundTo:buyer,shares:Array<bigint>(8).fill(0n),grossPaid:0n,cashbackAccrued:0n,buyCount:0,settled:false,reserved:new Uint8Array(64)};
  const tc=(owner:ReturnType<typeof key>,amount:bigint)=>({mint,owner,amount,delegate:null,state:1,isNative:null,delegatedAmount:0n,closeAuthority:null});
  const configBase=g.getConfigDecoder().decode(Buffer.from(vectors.vectors.find((v:any)=>v.category==='account'&&v.name==='Config').hex,'hex'));
  const ra={version:1,bump:accrualBump,market,referrer,amount:0n,swept:false,rentRefundTo:payer,reserved:new Uint8Array(32)};
  const preState={market:wire(market,program,g.getMarketEncoder().encode(pm)),position:first?null:wire(position,program,g.getPositionEncoder().encode(pp)),buyerToken:wire(buyerToken,TOKEN_PROGRAM_ADDRESS,getTokenEncoder().encode(tc(buyer,10000n))),vault:wire(vault,TOKEN_PROGRAM_ADDRESS,getTokenEncoder().encode(tc(market,10n))),config:wire(config,program,g.getConfigEncoder().encode({...configBase,version:1,bump:configBump,usdcMint:mint})),mint:wire(mint,TOKEN_PROGRAM_ADDRESS,getMintEncoder().encode({mintAuthority:null,supply:10010n,decimals:6,isInitialized:true,freezeAuthority:null})),referralAccrual:referral?wire(accrual,program,g.getReferralAccrualEncoder().encode(ra)):null};
  const setup=first?[g.getOpenPositionInstruction({payer:createNoopSigner(payer),market,authority:buyer,position},{programAddress:program})]:[];
  const build=buildUnsignedBuy({buy:{config,market,position,buyer:createNoopSigner(buyer),buyerToken,vault,usdcMint:mint,eventAuthority:authority,program,outcome:0,gross:100n,minShares:0n,expectedEpoch:2,clientIntentId:new Uint8Array(16),referrer:referral?referrer:null,referralAccrual:referral?accrual:undefined},programAddress:program,setupInstructions:setup,version,blockhash:blockhash(key(7)),lastValidBlockHeight:200n,feePayer:payer});
  const part=referral?1n:0n;
  const event={envelope:{schemaVersion:1,market,eventSeq:3n,slot:10n,unixTs:1n},authority:buyer,outcome:0,gross:100n,fee:2n,net:98n,shares:1001n,cashback:part,referrer:referral?referrer:null,referralAmount:part,epoch:2,clientIntentId:new Uint8Array(16),postR:108n,postS:1001n,postP:7n};
  const encoded=g.getBoughtEventEncoder().encode(event);
  const returned=(owner:ReturnType<typeof key>,data:ReadonlyUint8Array)=>({owner,data:[Buffer.from(data).toString('base64'),'base64'] as [string,string]});
  const response:SimulationResponse={context:{slot:10},value:{err:null,innerInstructions:[{index:build.buyIndex,instructions:[{programIdIndex:build.accountKeys.indexOf(program),accounts:[build.accountKeys.indexOf(authority)],data:getBase58Decoder().decode(encoded),stackHeight:2}]}],accounts:[returned(program,g.getMarketEncoder().encode({...pm,reserveR:108n,feeLocked:2n,totalGross:110n,buyCount:2n,eventSeq:3n,cashbackAccrued:part,referralAccrued:part,outcomes:pm.outcomes.map((o,i)=>i===0?{r:98n,s:1001n,p:7n}:o)})),returned(program,g.getPositionEncoder().encode({...pp,shares:[1001n,...Array<bigint>(7).fill(0n)],grossPaid:100n,cashbackAccrued:part,buyCount:1})),returned(TOKEN_PROGRAM_ADDRESS,getTokenEncoder().encode(tc(buyer,9900n))),returned(TOKEN_PROGRAM_ADDRESS,getTokenEncoder().encode(tc(market,110n))),...(referral?[returned(program,g.getReferralAccrualEncoder().encode({...ra,amount:part}))]:[])]}};
  return {context:{build,preState,minContextSlot:9,genesis:'synthetic-genesis',snapshotFingerprint:'synthetic-verified-snapshot',toleranceBps:200},response,event};
}
test('missing_explicit_tolerance_does_not_return_authenticated_quote',async()=>{
  const {context,response}=await fixture();let transportCalls=0,quoteReturned=false;
  await assert.rejects(async()=>{
    await simulateBuyQuote({...context,toleranceBps:undefined},async()=>{transportCalls++;return response;});
    quoteReturned=true;
  },{message:'Tolerance must be an explicit integer in 0..2000 bps'});
  assert.equal(transportCalls,1);
  assert.equal(quoteReturned,false);
});
test('unsigned_rpc_quote_matches_sbf_poststate',async()=>{
  // These are synthetic ABI fixtures. Actual SBF evidence belongs to the localhost probe.
  for(const k of cases.k) for(const first of cases.first_buy) for(const ref of cases.referrer) for(const version of ['legacy',0] as const) {
    const {context,response}=await fixture(k,first,ref,version);
    const q=await simulateBuyQuote(context,async request=>{assert.equal(request.params[1].sigVerify,false);assert.equal(request.params[1].innerInstructions,true);assert.equal((request.params[1] as unknown as Record<string,unknown>).commitment,'finalized');assert.equal((request.params[1] as unknown as Record<string,unknown>).replaceRecentBlockhash,false);assert.equal(request.params[1].accounts.addresses.length,ref?5:4);return response;});
    assert.equal(q.shares,1001n);assert.equal(q.minShares,981n);
    assert.ok(Object.values(context.build.transaction.signatures).every(s=>s===null));
    const final=await simulateFinalBuy(context,q,async()=>response);assert.equal(final.quote.shares,1001n);
  }
});
test('failed_missing_foreign_or_duplicate_event_is_not_quote',async()=>{
  for(const kind of ['failed','missing','duplicate','foreign','truncated','wrong_parent','wrong_authority','wrong_schema','wrong_input','wrong_owner','wrong_poststate']) {
    const {context,response}=await fixture(); const inner=response.value.innerInstructions![0]!.instructions[0]!;
    if(kind==='failed') response.value.err={InstructionError:[0,'error']};
    if(kind==='missing') response.value.innerInstructions=[];
    if(kind==='duplicate') response.value.innerInstructions![0]!.instructions.push({...inner});
    if(kind==='foreign') inner.programIdIndex=context.build.accountKeys.indexOf(key(2));
    if(kind==='truncated') inner.data=getBase58Decoder().decode(g.BOUGHT_EVENT_DISCRIMINATOR);
    if(kind==='wrong_parent') response.value.innerInstructions![0]!.index=9;
    if(kind==='wrong_authority') inner.accounts=[context.build.accountKeys.indexOf(key(2))];
    if(kind==='wrong_schema'||kind==='wrong_input') {const event=g.parseBoughtEvent(getBase58Encoder().encode(inner.data!));inner.data=getBase58Decoder().decode(g.getBoughtEventEncoder().encode({...event,...(kind==='wrong_schema'?{envelope:{...event.envelope,schemaVersion:2}}:{gross:event.gross+1n})}));}
    if(kind==='wrong_owner') response.value.accounts![0]!.owner=key(2);
    if(kind==='wrong_poststate') response.value.accounts![2]!.data=response.value.accounts![3]!.data;
    await assert.rejects(()=>simulateBuyQuote(context,async()=>response),new RegExp("."),kind);
  }
});
test('stale_paused_or_bad_identity_cannot_quote',async()=>{
  for(const kind of ['stale','paused','expired','funds','changed']) {
    const {context,response}=await fixture();
    if(kind==='changed') (context.build.messageBytes as unknown as Uint8Array)[0]=255;
    else if(kind==='funds') (context.build.input.buy as {gross:bigint}).gross=10001n;
    else {const pm=g.getMarketDecoder().decode(context.preState.market.data);context.preState.market={...context.preState.market,data:g.getMarketEncoder().encode({...pm,...(kind==='stale'?{epoch:3}:kind==='paused'?{status:1}:{admissionDeadlineSlot:1n})})};}
    await assert.rejects(()=>simulateBuyQuote(context,async()=>response));
  }
  assert.throws(()=>loopbackSimulationTransport('https://example.com'));
});
test('review_survives_transient_slot_advance',async()=>{
  const {context,response}=await fixture(); const quote=await simulateBuyQuote(context,async()=>response);
  const later=structuredClone(response);later.context.slot=11;
  await simulateFinalBuy(context,quote,async()=>later);
});
test('fabricated_review_economics_and_minimum_are_rejected',async()=>{
  const {context,response}=await fixture();const quote=await simulateBuyQuote(context,async()=>response);
  await assert.rejects(()=>simulateFinalBuy(context,{...quote,minShares:0n},async()=>response));
  for (const field of ['shares','fee','net','cashback','referralAmount'] as const) await assert.rejects(()=>simulateFinalBuy(context,{...quote,[field]:quote[field]+1n},async()=>response));
});

test('post_token_and_position_metadata_cannot_change',async()=>{
  for(const kind of ['delegate','native','close','position_reserved','rent']) {
    const {context,response}=await fixture(2,kind==='rent');
    const a=response.value.accounts![kind.startsWith('position')||kind==='rent'?1:2]!;
    const bytes=Buffer.from(a.data[0],'base64');
    if(kind==='delegate'||kind==='native'||kind==='close') {const token=getTokenDecoderForTestFactory().decode(bytes);a.data[0]=Buffer.from(getTokenEncoder().encode({...token,...(kind==='delegate'?{delegate:key(6)}:kind==='native'?{isNative:1n}:{closeAuthority:key(6)})})).toString('base64');}
    else {const position=g.getPositionDecoder().decode(bytes);a.data[0]=Buffer.from(g.getPositionEncoder().encode({...position,...(kind==='rent'?{rentRefundTo:key(6)}:{reserved:new Uint8Array(64).fill(1)})})).toString('base64');}
    await assert.rejects(()=>simulateBuyQuote(context,async()=>response),/./,kind);
  }
});
test('bounded_transport_cancels_overflow_and_normalizes_provider_errors',async()=>{
  const original=globalThis.fetch;let cancelled=false;let reads=0;
  try {
    globalThis.fetch=async()=>new Response(new ReadableStream({pull(controller){if(reads>=3){controller.close();return;}reads++;controller.enqueue(new Uint8Array(1_000_001));},cancel(){cancelled=true;}}));
    await assert.rejects(()=>loopbackSimulationTransport('http://127.0.0.1:8899')({method:'simulateTransaction',params:['',{encoding:'base64',sigVerify:false,innerInstructions:true,commitment:'finalized',replaceRecentBlockhash:false,minContextSlot:0,accounts:{encoding:'base64',addresses:[]}}]}),/RPC response too large/);
    assert.equal(cancelled,true);assert.ok(reads<=3);
    globalThis.fetch=async()=>{throw new Error('sensitive arbitrary provider text');};
    await assert.rejects(()=>loopbackSimulationTransport('http://127.0.0.1:8899')({method:'simulateTransaction',params:['',{encoding:'base64',sigVerify:false,innerInstructions:true,commitment:'finalized',replaceRecentBlockhash:false,minContextSlot:0,accounts:{encoding:'base64',addresses:[]}}]}),/^Error: RPC transport failed$/);
    globalThis.fetch=async()=>{throw new DOMException('private','AbortError');};
    await assert.rejects(()=>loopbackSimulationTransport('http://127.0.0.1:8899')({method:'simulateTransaction',params:['',{encoding:'base64',sigVerify:false,innerInstructions:true,commitment:'finalized',replaceRecentBlockhash:false,minContextSlot:0,accounts:{encoding:'base64',addresses:[]}}]}),/^Error: RPC transport aborted$/);
  } finally {globalThis.fetch=original;}
});

test('market_pda_is_bound_to_encoded_market_id',async()=>{
  const {context,response}=await fixture();const pm=g.getMarketDecoder().decode(context.preState.market.data);
  context.preState.market={...context.preState.market,data:g.getMarketEncoder().encode({...pm,marketId:new Uint8Array(32).fill(8)})};
  const post=response.value.accounts![0]!;const decoded=g.getMarketDecoder().decode(Buffer.from(post.data[0],'base64'));
  post.data[0]=Buffer.from(g.getMarketEncoder().encode({...decoded,marketId:new Uint8Array(32).fill(8)})).toString('base64');
  await assert.rejects(()=>simulateBuyQuote(context,async()=>response),/Market PDA/);
});

function nativeMetadata(response:SimulationResponse, context:Awaited<ReturnType<typeof fixture>>['context']) {
  const inner=response.value.innerInstructions![0]!.instructions[0]!;
  const native={programId:context.build.accountKeys[inner.programIdIndex!]!,accounts:inner.accounts!.map(i=>context.build.accountKeys[i as number]!),data:inner.data!,stackHeight:2};
  response.value.innerInstructions=[...(context.build.buyIndex?[{index:0,instructions:[{programId:'11111111111111111111111111111111',program:'system',parsed:{type:'createAccount',info:{}},stackHeight:2}]}]:[]),{index:context.build.buyIndex,instructions:[{programId:TOKEN_PROGRAM_ADDRESS,program:'spl-token',parsed:{type:'transfer',info:{}},stackHeight:2},native]}] as unknown as NonNullable<SimulationResponse['value']['innerInstructions']>;
}
test('native_rpc_metadata_has_compiled_quote_parity',async()=>{
  for(const k of cases.k) for(const first of cases.first_buy) for(const ref of cases.referrer) for(const version of ['legacy',0] as const) {
    const {context,response}=await fixture(k,first,ref,version);const compiled=await simulateBuyQuote(context,async()=>response);
    nativeMetadata(response,context);const native=await simulateBuyQuote(context,async()=>response);
    assert.equal(native.reviewFingerprint,compiled.reviewFingerprint);
    await simulateFinalBuy(context,native,async()=>response);
  }
});
test('native_rpc_metadata_rejects_ambiguous_or_foreign_shapes',async()=>{
  for(const kind of ['parsed_market','unknown_parsed','mixed','bad_accounts','bad_index','foreign','authority','parent','height','duplicate','truncated','malformed_parsed']) {
    const {context,response}=await fixture();nativeMetadata(response,context);
    const groups=response.value.innerInstructions!;const entries=groups[0]!.instructions as unknown as Record<string,any>[];const event=entries[1]!;
    if(kind==='parsed_market') entries[0]!.programId=context.build.input.programAddress;
    if(kind==='unknown_parsed') entries[0]!.programId=key(8);
    if(kind==='mixed') event.programIdIndex=0;
    if(kind==='bad_accounts') event.accounts=[0];
    if(kind==='bad_index') groups[0]!.index=-1;
    if(kind==='foreign') event.programId=key(8);
    if(kind==='authority') event.accounts=[key(8)];
    if(kind==='parent') groups[0]!.index=1;
    if(kind==='height') event.stackHeight=3;
    if(kind==='duplicate') entries.push({...event});
    if(kind==='truncated') event.data=getBase58Decoder().decode(g.BOUGHT_EVENT_DISCRIMINATOR);
    if(kind==='malformed_parsed') entries[0]!.parsed={type:9,info:null};
    await assert.rejects(()=>simulateBuyQuote(context,async()=>response),/./,kind);
  }
});

function devnetProfile(): DevnetProfile {
  return admitDevnetProfile({
    schemaVersion: 1, rpcUrl: 'https://api.devnet.solana.com', expectedGenesisHash: key(1),
    programAddress: g.FLASHPOINT_MARKET_PROGRAM_ADDRESS, configAddress: key(2), mintAddress: key(3),
    elfSha256: 'a'.repeat(64), elfByteLength: 262144, abiSha256: 'b'.repeat(64),
    roles: { admin: key(4), creatorAuthority: key(5), resolverAuthority: key(6), pauserAuthority: key(7) },
    treasuryDestination: key(8), referralVault: key(9), upgradeAuthority: key(10),
  });
}

function devnetFactory(): (profile: DevnetProfile) => SimulationTransport {
  const create = (simulation as unknown as { devnetSimulationTransport?: (profile: DevnetProfile) => SimulationTransport }).devnetSimulationTransport;
  assert.equal(typeof create, 'function', 'Explicit devnet simulation transport is absent');
  return create!;
}

async function admittedQuoteFixture(retained = false) {
  const value = await fixture(2, false, false, 'legacy', g.FLASHPOINT_MARKET_PROGRAM_ADDRESS);
  const { context } = value, config = g.getConfigDecoder().decode(context.preState.config.data);
  const [referralVault, referralVaultBump] = await g.findReferralVaultPda();
  context.preState.config = { ...context.preState.config, data: g.getConfigEncoder().encode({ ...config, referralVault, referralVaultBump, seq: 1n, koraPaymentDestination: key(0), maxNetworkFeeMicro: 0n, reserved: new Uint8Array(128) }) };
  context.preState.mint = { ...context.preState.mint, data: getMintEncoder().encode({ mintAuthority: null, supply: 1_000_000_000n, decimals: 6, isInitialized: true, freezeAuthority: null }) };
  const elf = new Uint8Array(64); elf.set([0x7f, 69, 76, 70, 2, 1, 1]);
  const profile = admitDevnetProfile({ schemaVersion: 1, rpcUrl: 'https://api.devnet.solana.com', expectedGenesisHash: key(7), programAddress: g.FLASHPOINT_MARKET_PROGRAM_ADDRESS, configAddress: context.preState.config.address, mintAddress: context.preState.mint.address, elfSha256: await fingerprint(elf), elfByteLength: elf.length, abiSha256: 'b'.repeat(64), roles: { admin: config.admin, creatorAuthority: config.creatorAuthority, resolverAuthority: config.resolverAuthority, pauserAuthority: config.pauserAuthority }, treasuryDestination: config.treasuryDestination, referralVault, upgradeAuthority: key(10) });
  const loader = address('BPFLoaderUpgradeab1e11111111111111111111111');
  const [programData] = await getProgramDerivedAddress({ programAddress: loader, seeds: [getAddressEncoder().encode(g.FLASHPOINT_MARKET_PROGRAM_ADDRESS)] });
  const programBytes = new Uint8Array(36); new DataView(programBytes.buffer).setUint32(0, 2, true); programBytes.set(getAddressEncoder().encode(programData), 4);
  const pd = new Uint8Array(45 + elf.length); const view = new DataView(pd.buffer); view.setUint32(0, 3, true); view.setBigUint64(4, 7n, true); pd[12] = 1; pd.set(getAddressEncoder().encode(key(10)), 13); pd.set(elf, 45);
  const row = (wire: WireAccount, executable = false) => ({ ...wire, executable, lamports: 1n, space: wire.data.length });
  const snapshot = { commitment: 'finalized' as const, contextSlot: 9, genesisHash: profile.expectedGenesisHash, abiSha256: profile.abiSha256, deploymentSlot: 7n, program: row({ address: g.FLASHPOINT_MARKET_PROGRAM_ADDRESS, owner: loader, data: programBytes }, true), programData: row({ address: programData, owner: loader, data: pd }), config: row(context.preState.config), mint: row(context.preState.mint), referralVault: row({ address: referralVault, owner: TOKEN_PROGRAM_ADDRESS, data: getTokenEncoder().encode({ mint: context.preState.mint.address, owner: context.preState.config.address, amount: 0n, delegate: null, state: 1, isNative: null, delegatedAmount: 0n, closeAuthority: null }) }) };
  const admit = (accountAdmission as unknown as { admitDevnetAccounts?: (p: DevnetProfile, s: unknown) => Promise<unknown> }).admitDevnetAccounts;
  assert.equal(typeof admit, 'function', 'Current devnet account admission is absent');
  if (retained) {
    context.preState.mint = { ...context.preState.mint, data: retainNoneBodies(context.preState.mint.data, 'mint') };
    snapshot.mint = row(context.preState.mint);
    snapshot.referralVault = { ...snapshot.referralVault, data: retainNoneBodies(snapshot.referralVault.data, 'token') };
  }
  const proof = await admit!(profile, snapshot);
  return { ...value, profile, proof, snapshot, context: { ...context, genesis: profile.expectedGenesisHash, devnetProfile: profile, devnetAdmission: proof } };
}

test('devnet_quote_requires_current_profile_proof_before_invoking_transport', async () => {
  const { context, response } = await fixture(); const profile = devnetProfile(); let calls = 0;
  const missing = { ...context, devnetProfile: profile };
  await assert.rejects(() => simulateBuyQuote(missing, async () => { calls++; return response; }), /Devnet quote admission/);
  assert.equal(calls, 0);
  const original = globalThis.fetch;
  try {
    globalThis.fetch = async () => { calls++; throw new Error('must not fetch'); };
    await assert.rejects(() => simulateBuyQuote(context, devnetFactory()(profile)), /Devnet quote admission/);
    assert.equal(calls, 0);
  } finally { globalThis.fetch = original; }
});

test('admitted_devnet_quote_binds_profile_config_mint_slot_and_genesis', async () => {
  const { context, response, profile, proof } = await admittedQuoteFixture();
  const quote = await simulateBuyQuote(context as Parameters<typeof simulateBuyQuote>[0], async () => response);
  assert.equal(quote.shares, 1001n); assert.equal(quote.minShares, 981n);
  const local = await simulateBuyQuote({ build: context.build, preState: context.preState, minContextSlot: context.minContextSlot, genesis: context.genesis, snapshotFingerprint: context.snapshotFingerprint, toleranceBps: context.toleranceBps }, async () => response);
  assert.notEqual(quote.reviewFingerprint, local.reviewFingerprint);
  await simulateFinalBuy(context as Parameters<typeof simulateBuyQuote>[0], quote, async () => response);
  const mutations = [
    { ...context, devnetAdmission: undefined }, { ...context, devnetProfile: undefined },
    { ...context, devnetAdmission: { ...(proof as object) } }, { ...context, devnetProfile: { ...profile } },
    { ...context, genesis: key(11) }, { ...context, minContextSlot: 10 },
    { ...context, preState: { ...context.preState, config: { ...context.preState.config, data: g.getConfigEncoder().encode({ ...g.getConfigDecoder().decode(context.preState.config.data), seq: 2n }) } } },
    { ...context, preState: { ...context.preState, mint: { ...context.preState.mint, data: getMintEncoder().encode({ mintAuthority: null, supply: 999_999_999n, decimals: 6, isInitialized: true, freezeAuthority: null }) } } },
  ];
  for (const changed of mutations) {
    let calls = 0;
    await assert.rejects(() => simulateBuyQuote(changed as Parameters<typeof simulateBuyQuote>[0], async () => { calls++; return response; }), /Devnet quote admission/);
    assert.equal(calls, 0);
  }
  let calls = 0;
  const original = globalThis.fetch;
  try {
    globalThis.fetch = async () => { calls++; throw new Error('must not fetch'); };
    const otherProfile = (await admittedQuoteFixture()).profile;
    await assert.rejects(() => simulateBuyQuote(context as Parameters<typeof simulateBuyQuote>[0], devnetFactory()(otherProfile)), /Devnet quote admission/);
    assert.equal(calls, 0);
  } finally { globalThis.fetch = original; }
});

test('changed_devnet_current_accounts_and_configured_profile_invalidate_review', async () => {
  const first = await admittedQuoteFixture();
  const quote = await simulateBuyQuote(first.context as Parameters<typeof simulateBuyQuote>[0], async () => first.response);
  const changed = await admittedQuoteFixture(); const config = g.getConfigDecoder().decode(changed.context.preState.config.data);
  const profile = admitDevnetProfile({ schemaVersion: changed.profile.schemaVersion, rpcUrl: changed.profile.rpcUrl, expectedGenesisHash: changed.profile.expectedGenesisHash, programAddress: changed.profile.programAddress, configAddress: changed.profile.configAddress, mintAddress: changed.profile.mintAddress, elfSha256: changed.profile.elfSha256, elfByteLength: changed.profile.elfByteLength, abiSha256: changed.profile.abiSha256, roles: { ...changed.profile.roles, admin: key(11) }, treasuryDestination: changed.profile.treasuryDestination, referralVault: changed.profile.referralVault, upgradeAuthority: changed.profile.upgradeAuthority });
  changed.context.preState.config = { ...changed.context.preState.config, data: g.getConfigEncoder().encode({ ...config, admin: key(11), seq: 2n }) };
  changed.snapshot.config = { ...changed.snapshot.config, data: changed.context.preState.config.data };
  const admit = (accountAdmission as unknown as { admitDevnetAccounts: (p: DevnetProfile, s: unknown) => Promise<unknown> }).admitDevnetAccounts;
  const proof = await admit(profile, changed.snapshot);
  const current = { ...changed.context, devnetProfile: profile, devnetAdmission: proof };
  await assert.rejects(() => simulateFinalBuy(current as Parameters<typeof simulateBuyQuote>[0], quote, async () => changed.response), /Review invalidated/);
});

test('devnet_quote_cannot_complete_after_context_changes_during_simulation', async () => {
  for (const kind of ['genesis', 'profile', 'proof', 'config', 'mint']) {
    const { context, response, profile, proof } = await admittedQuoteFixture();
    await assert.rejects(() => simulateBuyQuote(context as Parameters<typeof simulateBuyQuote>[0], async () => {
      if (kind === 'genesis') context.genesis = key(11);
      if (kind === 'profile') context.devnetProfile = { ...profile };
      if (kind === 'proof') context.devnetAdmission = { ...(proof as object) };
      if (kind === 'config') context.preState.config = { ...context.preState.config, data: g.getConfigEncoder().encode({ ...g.getConfigDecoder().decode(context.preState.config.data), seq: 2n }) };
      if (kind === 'mint') context.preState.mint = { ...context.preState.mint, data: getMintEncoder().encode({ mintAuthority: null, supply: 999_999_999n, decimals: 6, isInitialized: true, freezeAuthority: null }) };
      return response;
    }), /Devnet quote admission/, kind);
  }
});

const transportRequest: SimulationRequest = {
  method: 'simulateTransaction', params: ['', {
    encoding: 'base64', sigVerify: false, innerInstructions: true, commitment: 'finalized',
    replaceRecentBlockhash: false, minContextSlot: 0, accounts: { encoding: 'base64', addresses: [] },
  }],
};
const transportResult = { context: { slot: 10 }, value: { err: null } };
const envelope = () => ({ jsonrpc: '2.0', id: 1, result: transportResult });

test('explicit_devnet_and_loopback_share_bounded_credential_free_simulation_transport', async () => {
  const createDevnet = devnetFactory(), original = globalThis.fetch;
  try {
    for (const [url, transport] of [
      ['https://api.devnet.solana.com', createDevnet(devnetProfile())],
      ['http://127.0.0.1:8899/', loopbackSimulationTransport('http://127.0.0.1:8899')],
    ] as const) {
      let calls = 0;
      globalThis.fetch = async (input, options) => {
        calls++; assert.equal(input, url); assert.equal(options?.method, 'POST');
        assert.equal(options?.redirect, 'error'); assert.equal(options?.credentials, 'omit');
        assert.ok(options?.signal instanceof AbortSignal);
        assert.equal(new Headers(options.headers).get('content-type'), 'application/json');
        assert.deepEqual(JSON.parse(options.body as string), { jsonrpc: '2.0', id: 1, ...transportRequest });
        return Response.json(envelope());
      };
      assert.deepEqual(await transport(transportRequest), transportResult);
      assert.equal(calls, 1);
    }
  } finally { globalThis.fetch = original; }
});

test('devnet_transport_refuses_casts_clones_and_proxies_before_fetch', () => {
  const createDevnet = devnetFactory(), profile = devnetProfile(), original = globalThis.fetch;
  let calls = 0, reads = 0;
  try {
    globalThis.fetch = async () => { calls++; return Response.json(envelope()); };
    const proxy = new Proxy(profile, { get() { reads++; throw new Error('Untrusted profile getter'); } });
    const revoked = Proxy.revocable(profile, {}); revoked.revoke();
    for (const forged of [
      { ...profile }, Object.freeze({ ...profile }), structuredClone(profile),
      { ...profile, rpcUrl: 'https://api.mainnet-beta.solana.com' }, Object.create(profile),
      proxy, new Proxy(profile, {}), revoked.proxy, undefined, null, 'https://api.devnet.solana.com',
    ]) assert.throws(() => createDevnet(forged as DevnetProfile), /^Error: Configured devnet profile refused$/);
    assert.equal(calls, 0); assert.equal(reads, 0);
    assert.throws(() => loopbackSimulationTransport('https://api.devnet.solana.com'));
  } finally { globalThis.fetch = original; }
});

test('simulation_transport_rejects_wrong_jsonrpc_identity_and_ambiguous_result_error', async () => {
  const original = globalThis.fetch;
  try {
    const transport = loopbackSimulationTransport('http://127.0.0.1:8899');
    for (const invalid of [
      { ...envelope(), id: 2 }, { ...envelope(), id: '1' }, { ...envelope(), id: null },
      { ...envelope(), jsonrpc: '1.0' }, { id: 1, result: transportResult },
      { jsonrpc: '2.0', result: transportResult },
      { ...envelope(), result: null }, { ...envelope(), result: [] }, { ...envelope(), result: 'private text' },
      { ...envelope(), error: null }, { ...envelope(), error: false },
      { ...envelope(), error: { code: -1, message: 'private text' } },
      { jsonrpc: '2.0', id: 1 }, null, [],
    ]) {
      globalThis.fetch = async () => Response.json(invalid);
      await assert.rejects(() => transport(transportRequest), /^Error: RPC malformed response$/);
    }
    globalThis.fetch = async () => Response.json({ jsonrpc: '2.0', id: 1, error: { code: -1, message: 'private provider text', data: { detail: 'private' } } });
    await assert.rejects(() => transport(transportRequest), /^Error: RPC simulation error$/);
    globalThis.fetch = async () => new Response('{not json');
    await assert.rejects(() => transport(transportRequest), /^Error: RPC malformed response$/);
    globalThis.fetch = async () => new Response(Uint8Array.from([0xff, 0xfe]));
    await assert.rejects(() => transport(transportRequest), /^Error: RPC malformed response$/);
  } finally { globalThis.fetch = original; }
});

test('simulation_transport_refuses_redirects_failed_status_and_oversize_without_retry', async () => {
  const createDevnet = devnetFactory(), original = globalThis.fetch;
  try {
    const transport = createDevnet(devnetProfile());
    const redirected = Response.json(envelope()); Object.defineProperty(redirected, 'redirected', { value: true });
    for (const failed of [redirected, new Response('private status body', { status: 503 }), new Response(null)]) {
      let calls = 0;
      globalThis.fetch = async () => { calls++; return failed; };
      await assert.rejects(() => transport(transportRequest), /^Error: RPC transport failed$/);
      assert.equal(calls, 1);
    }
    const json = JSON.stringify(envelope()), cap = 1_048_576;
    globalThis.fetch = async () => new Response(json + ' '.repeat(cap - json.length));
    assert.deepEqual(await transport(transportRequest), transportResult);
    let canceled = false;
    globalThis.fetch = async () => new Response(new ReadableStream({
      start(controller) { controller.enqueue(new Uint8Array(cap + 1)); },
      cancel() { canceled = true; },
    }));
    await assert.rejects(() => transport(transportRequest), /^Error: RPC response too large$/);
    assert.equal(canceled, true);
    globalThis.fetch = async () => { throw new Error('private redirected provider text'); };
    await assert.rejects(() => transport(transportRequest), /^Error: RPC transport failed$/);
  } finally { globalThis.fetch = original; }
});

test('simulation_transport_deadline_covers_pending_fetch_and_stalled_body', async () => {
  const originalFetch = globalThis.fetch, originalTimeout = AbortSignal.timeout;
  try {
    for (const phase of ['fetch', 'body']) {
      const controller = new AbortController(); let timeout = 0, canceled = false, calls = 0;
      AbortSignal.timeout = milliseconds => { timeout = milliseconds; return controller.signal; };
      globalThis.fetch = async () => {
        calls++;
        if (phase === 'fetch') {
          queueMicrotask(() => controller.abort(new DOMException('private timeout reason', 'TimeoutError')));
          return new Promise<Response>(resolve => setTimeout(() => resolve(Response.json(envelope())), 25));
        }
        return new Response(new ReadableStream({
          pull(stream) {
            queueMicrotask(() => controller.abort(new DOMException('private timeout reason', 'TimeoutError')));
            setTimeout(() => {
              if (!canceled) { stream.enqueue(new TextEncoder().encode(JSON.stringify(envelope()))); stream.close(); }
            }, 25);
          },
          cancel() { canceled = true; },
        }, { highWaterMark: 0 }));
      };
      await assert.rejects(() => loopbackSimulationTransport('http://127.0.0.1:8899')(transportRequest), /^Error: RPC transport aborted$/);
      assert.equal(timeout, 10_000); assert.equal(calls, 1);
      if (phase === 'body') assert.equal(canceled, true);
    }
  } finally { globalThis.fetch = originalFetch; AbortSignal.timeout = originalTimeout; }
});

function retainNoneBodies(data: ReadonlyUint8Array, kind: 'mint' | 'token'): Uint8Array {
  const retained = new Uint8Array(data);
  for (const [tag, end] of kind === 'mint' ? [[0, 36], [46, 82]] : [[72, 108], [109, 121], [129, 165]]) {
    assert.equal(new DataView(retained.buffer).getUint32(tag!, true), 0);
    retained.fill(8, tag! + 4, end!);
  }
  return retained;
}
function retainSimulationTokenBodies(context: Awaited<ReturnType<typeof fixture>>['context'], response: SimulationResponse) {
  for (const row of ['buyerToken', 'vault'] as const) context.preState[row] = { ...context.preState[row], data: retainNoneBodies(context.preState[row].data, 'token') };
  for (const index of [2, 3]) {
    const returned = response.value.accounts![index]!;
    returned.data[0] = Buffer.from(retainNoneBodies(Buffer.from(returned.data[0], 'base64'), 'token')).toString('base64');
  }
}
for (const admitted of [false, true]) {
  test(`${admitted ? 'admitted_devnet' : 'local'}_quote_retains_none_mint_and_token_bytes_through_three_simulations`, async () => {
    const value = admitted ? await admittedQuoteFixture(true) : await fixture();
    const { context, response } = value;
    if (!admitted) context.preState.mint = { ...context.preState.mint, data: retainNoneBodies(context.preState.mint.data, 'mint') };
    retainSimulationTokenBodies(context, response); nativeMetadata(response, context);
    const raw = structuredClone(context.preState), post = structuredClone(response); let calls = 0;
    const transport: SimulationTransport = async request => {
      calls++; assert.equal(request.params[1].sigVerify, false); assert.equal(request.params[1].commitment, 'finalized');
      assert.equal(request.params[1].replaceRecentBlockhash, false); return response;
    };
    const quote = await simulateBuyQuote(context as Parameters<typeof simulateBuyQuote>[0], transport);
    const final = await simulateFinalBuy(context as Parameters<typeof simulateBuyQuote>[0], quote, transport);
    assert.equal(calls, 3); assert.equal(quote.shares, 1001n); assert.equal(final.quote.minShares, 981n);
    assert.deepEqual(context.preState, raw); assert.deepEqual(response, post);
    assert.ok(Object.values(final.build.transaction.signatures).every(signature => signature === null));
    if (admitted) {
      context.preState.mint = { ...context.preState.mint, data: new Uint8Array(context.preState.mint.data) };
      (context.preState.mint.data as Uint8Array)[4] = 9;
      await assert.rejects(() => simulateBuyQuote(context as Parameters<typeof simulateBuyQuote>[0], transport), /Devnet quote admission refused/);
      assert.equal(calls, 3);
    }
  });
}
test('quote_refuses_malformed_raw_option_tags_and_flags_in_pre_and_returned_accounts', async () => {
  for (const [row, tag] of [['mint', 0], ['mint', 46], ['buyerToken', 72], ['buyerToken', 109], ['buyerToken', 129]] as const) {
    for (const value of [2, 256, 1 << 24]) {
      const { context, response } = await fixture(); let calls = 0;
      const data = retainNoneBodies(context.preState[row].data, row === 'mint' ? 'mint' : 'token');
      new DataView(data.buffer).setUint32(tag, value, true); context.preState[row] = { ...context.preState[row], data };
      await assert.rejects(() => simulateBuyQuote(context, async () => { calls++; return response; })); assert.equal(calls, 0);
      if (row === 'buyerToken') {
        const next = await fixture(); const post = retainNoneBodies(Buffer.from(next.response.value.accounts![2]!.data[0], 'base64'), 'token');
        new DataView(post.buffer).setUint32(tag, value, true); next.response.value.accounts![2]!.data[0] = Buffer.from(post).toString('base64');
        await assert.rejects(() => simulateBuyQuote(next.context, async () => next.response));
      }
    }
  }
  for (const [row, offset, value] of [['mint', 45, 2], ['buyerToken', 108, 3]] as const) {
    const { context, response } = await fixture(), data = new Uint8Array(context.preState[row].data);
    data[offset] = value; context.preState[row] = { ...context.preState[row], data };
    await assert.rejects(() => simulateBuyQuote(context, async () => response));
  }
});


async function confirmedDevnetQuoteFixture(){
 const f=await admittedQuoteFixture(),api=accountAdmission as unknown as {admitDevnetQuoteAccounts?:(p:DevnetProfile,s:unknown)=>Promise<unknown>};
 assert.equal(typeof api.admitDevnetQuoteAccounts,'function','Confirmed devnet account admission is absent');
 const proof=await api.admitDevnetQuoteAccounts!(f.profile,{...f.snapshot,commitment:'confirmed'});
 return {...f,proof,context:{...f.context,quoteCommitment:'confirmed' as const,devnetAdmission:proof}};
}
test('confirmed_devnet_quote_preserves_existing_finalized_unprofiled_and_local_confirmed_fingerprints',async()=>{
 const f=await admittedQuoteFixture();
 const {devnetProfile,devnetAdmission,...bare}=f.context;
 const localApi=await import('../src/config.js'),p=f.profile;
 const local=localApi.admitLocalRehearsalProfile({schemaVersion:1,rpcUrl:'http://127.0.0.1:8899',expectedGenesisHash:p.expectedGenesisHash,programAddress:p.programAddress,configAddress:p.configAddress,mintAddress:p.mintAddress,elfSha256:p.elfSha256,elfByteLength:p.elfByteLength,abiSha256:p.abiSha256,roles:p.roles,treasuryDestination:p.treasuryDestination,referralVault:p.referralVault,upgradeAuthority:p.upgradeAuthority});
 const observation=structuredClone(f.snapshot);observation.deploymentSlot=0n;new DataView(observation.programData.data.buffer,observation.programData.data.byteOffset,observation.programData.data.byteLength).setBigUint64(4,0n,true);
 const localProof=await accountAdmission.admitLocalRehearsalQuoteAccounts(local,{...observation,commitment:'confirmed'});
 const choices=[['finalized',f.context,'finalized'],['unprofiled',bare,'finalized'],['local-confirmed',{...bare,quoteCommitment:'confirmed',localRehearsalProfile:local,localRehearsalQuoteAdmission:localProof},'confirmed']] as const;
 for(const [label,context,commitment] of choices){const q=await simulateBuyQuote(context as never,async request=>{assert.equal(request.params[1].commitment,commitment);return f.response;});assert.equal(q.shares,1001n);assert.equal(q.minShares,981n);assert.match(q.reviewFingerprint,/^[a-f0-9]{64}$/);process.stderr.write('FP005_LEGACY_QUOTE_FINGERPRINT '+label+' '+q.reviewFingerprint+'\n');}
});
test('confirmed_devnet_quote_simulates_three_times_with_exact_existing_economics_and_distinct_domain',async()=>{
 const f=await confirmedDevnetQuoteFixture();let calls=0;
 const transport:SimulationTransport=async request=>{calls++;assert.equal(request.params[1].commitment,'confirmed');assert.equal(request.params[1].sigVerify,false);assert.equal(request.params[1].replaceRecentBlockhash,false);return f.response;};
 const quote=await simulateBuyQuote(f.context as never,transport),final=await simulateFinalBuy(f.context as never,quote,transport);
 assert.equal(calls,3);assert.equal(quote.shares,1001n);assert.equal(final.quote.minShares,981n);
 assert.equal(quote.fee,2n);assert.equal(quote.net,98n);assert.equal(quote.cashback,0n);assert.equal(quote.event.gross,100n);
 const finalized=await accountAdmission.admitDevnetAccounts(f.profile,f.snapshot);
 const oldContext={...f.context,devnetAdmission:finalized};delete (oldContext as {quoteCommitment?:string}).quoteCommitment;
 const old=await simulateBuyQuote(oldContext as never,async request=>{assert.equal(request.params[1].commitment,'finalized');return f.response;});
 assert.notEqual(quote.reviewFingerprint,old.reviewFingerprint);
 const local={build:f.context.build,preState:f.context.preState,minContextSlot:f.context.minContextSlot,genesis:f.context.genesis,snapshotFingerprint:f.context.snapshotFingerprint,toleranceBps:f.context.toleranceBps};
 assert.notEqual(quote.reviewFingerprint,(await simulateBuyQuote(local,async()=>f.response)).reviewFingerprint);
});
test('confirmed_devnet_quote_rejects_commitment_profile_proof_and_prestate_substitutions_before_transport',async()=>{
 const f=await confirmedDevnetQuoteFixture(),finalized=await accountAdmission.admitDevnetAccounts(f.profile,f.snapshot);let reads=0;
 const proxy=new Proxy(f.profile,{get(){reads++;throw Error('must not read');}}),revoked=Proxy.revocable(f.profile,{});revoked.revoke();
 const badConfig={...f.context.preState.config,data:g.getConfigEncoder().encode({...g.getConfigDecoder().decode(f.context.preState.config.data),seq:2n})};
 const badMint={...f.context.preState.mint,data:getMintEncoder().encode({mintAuthority:null,supply:999_999_999n,decimals:6,isInitialized:true,freezeAuthority:null})};
 const changes=[{quoteCommitment:undefined},{quoteCommitment:'finalized'},{devnetAdmission:finalized},{devnetAdmission:{...(f.proof as object)}},{devnetAdmission:new Proxy(f.proof as object,{})},{devnetProfile:{...f.profile}},{devnetProfile:proxy},{devnetProfile:revoked.proxy},{devnetProfile:(await admittedQuoteFixture()).profile},{minContextSlot:10},{genesis:key(90)},{localRehearsalProfile:f.profile},{preState:{...f.context.preState,config:badConfig}},{preState:{...f.context.preState,mint:badMint}}];
 for(const delta of changes){let calls=0;await assert.rejects(()=>simulateBuyQuote({...f.context,...delta} as never,async()=>{calls++;return f.response;}),/admission refused/);assert.equal(calls,0);}
 const getter=Object.defineProperty({...f.context},'quoteCommitment',{enumerable:true,get(){reads++;throw Error('must not read');}});
 await assert.rejects(()=>simulateBuyQuote(getter as never,async()=>{throw Error('must not call');}));assert.equal(reads,0);
 const other=(await admittedQuoteFixture()).profile;
 await assert.rejects(()=>simulateBuyQuote(f.context as never,devnetFactory()(other)),/Devnet quote admission/);
});
test('confirmed_devnet_quote_rechecks_original_profile_proof_and_current_bytes_after_transport_await',async()=>{
 for(const kind of ['profile','proof','commitment','config','mint'] as const){
  const f=await confirmedDevnetQuoteFixture();let calls=0;
  await assert.rejects(()=>simulateBuyQuote(f.context as never,async()=>{calls++;if(kind==='profile')f.context.devnetProfile={...f.profile};if(kind==='proof')f.context.devnetAdmission={...(f.proof as object)};if(kind==='commitment')(f.context as {quoteCommitment?:string}).quoteCommitment=undefined;if(kind==='config')f.context.preState.config={...f.context.preState.config,data:new Uint8Array(f.context.preState.config.data)};if(kind==='config')(f.context.preState.config.data as Uint8Array)[4]=f.context.preState.config.data[4]!^1;if(kind==='mint')(f.context.preState.mint.data as Uint8Array)[44]=f.context.preState.mint.data[44]!^1;return f.response;}),/admission refused/);
  assert.equal(calls,1,kind);
 }
});
