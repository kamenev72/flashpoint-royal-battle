import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {address,getProgramDerivedAddress} from '@solana/kit';
import * as api from '../src/index.js';
import * as wire from '../src/generated/api/index.js';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS} from '../src/generated/programs/index.js';
const endpoint='http://127.0.0.1:9911',wallet='11111111111111111111111111111111',other='So11111111111111111111111111111111111111112';
const token='A'.repeat(43),state='E'.repeat(42)+'A',marketId='a'.repeat(64),snapshot='b'.repeat(64),u64='18446744073709551615',u128='340282366920938463463374607431768211455';
const session=Object.freeze({wallet,token}),now=()=>1_700_000_000_000;
const invoke=(name:string,...args:any[])=>(api as any)[name](...args);
const observation=()=>({x_id:u64,handle:'test_handle',observed_at:'1700000000',method:'oauth2_pkce_s256',evidence_class:'simulated'});
const mutation=(version='1')=>({schema_version:1,wallet,display_name:'<tester>' as string|null,version,consent:{reveal_open_positions:false,x_public_link:false},x_link:null});
const profile=()=>({schema_version:2,wallet,display_name:null,version:u64,x_link:null});
const stats=()=>({kind:'portfolio',wallet,market:null,source_id:null,fixture_id:null,status:null,terminal_time:null,availability:'available',unknown_reasons:[],gross:u128,profit:'-340282366920938463463374607431768211454',roi:{numerator:'-340282366920938463463374607431768211454',denominator:u128},resolved_count:'1',void_refunded_volume:'0',buy_count:u64,winnings:'1',cashback:'0',entitlement:'1',paid:'0',claimable:'1',refund:'0',referral:{accrued:'0',unswept:'0',swept:'0',claimable:'0',paid:'0',claimed_total:'0'}});
const coverage=()=>({source:'committed_snapshot',complete:true,origin_admitted:true,as_of:'42',census_slot:'42',intervals:[{from:'0',to:'42'}],unknown_reasons:[] as string[]});
async function market(){return (await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[new TextEncoder().encode('market'),Uint8Array.from(Buffer.from(marketId,'hex'))]}))[0];}
async function position(){return {market:await market(),market_id:marketId,status:'open',gross:u128,buy_count:u64,shares_q64:[u128,'0'],availability:'available',unknown_reasons:[]};}
async function share(){return {metadata:{schema_version:2,profile_version:u64,financial_snapshot_id:snapshot,wallet,market:await market(),market_id:marketId,period:'7d',snapshot_id:snapshot,as_of:'42',as_of_unix:'1700000000',commitment:'finalized',expires_at:'1700000300',referrer_target:`/markets/${marketId}?referrer=${wallet}`,title:'<tester>',description:'Finalized portfolio',stats:stats(),position:null as any,position_context:null as any,coverage:coverage(),open_positions:[] as any[]},html:'<!doctype html><html><body>&lt;tester&gt;</body></html>'};}
async function completedPosition(){const profit='340282366920938463463374607431768211454';return {...stats(),kind:'history',market:await market(),source_id:'7',fixture_id:u64,status:'resolved',terminal_time:'1700000000',gross:'1',profit,roi:{numerator:profit,denominator:'1'},buy_count:'1',winnings:u128,entitlement:u128,claimable:u128,referral:null};}
function unavailable(row:any){row.availability='unavailable';row.unknown_reasons=['gap'];for(const key of ['gross','profit','roi','resolved_count','void_refunded_volume','buy_count','winnings','cashback','entitlement','paid','claimable','refund','referral'])row[key]=null;}
const fake=(raw:unknown)=>async()=>Response.json(raw);
async function contextualShare(side=1,period=1,selected='0',winner='0'){
 const raw=await share();raw.metadata.position=await completedPosition();
 raw.metadata.position_context={kind:'equalizer',wallet,market:raw.metadata.market,market_id:marketId,period:'7d',source_id:'7',fixture_id:u64,status:'resolved',k:'2',template_id:'1',template_version:'1',question_key:createHash('sha256').update('flashpoint:qkey:v1').update(Uint8Array.from([1,0,side,period,0,0])).digest('hex'),equalizer_side:String(side),equalizer_period:String(period),selected_outcome:selected,winning_outcome:winner};return raw;
}
test('share_position_context_is_required_nullable_and_keeps_neutral_receipts',async()=>{
 const raw=await share();assert.equal((await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now})).metadata.position_context,null);
 const missing:any=structuredClone(raw);delete missing.metadata.position_context;await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(missing),now}));
});
test('share_equalizer_context_admits_all_four_semantics_and_truthful_losing_or_negative_results',async()=>{
 for(const side of [1,2])for(const period of [1,2])for(const [selected,winner,profit] of [['0','0','1'],['0','1','-1'],['1','0','0'],['1','1','-1']]){
  const raw=await contextualShare(side,period,selected,winner);raw.metadata.position.profit=profit;raw.metadata.position.roi={numerator:profit,denominator:'1'};
  const value=await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now});assert.deepEqual(value.metadata.position_context,raw.metadata.position_context);assert.equal(value.metadata.position.profit,profit);
 }
});
test('share_context_refuses_missing_unavailable_void_incomplete_and_unknown_origin_positions',async()=>{
 for(const mutate of [(v:any)=>v.position=null,(v:any)=>{unavailable(v.position);unavailable(v.stats);v.coverage.complete=false;v.coverage.unknown_reasons=['gap'];},(v:any)=>Object.assign(v.position,{status:'void',profit:'0',roi:null}),(v:any)=>{unavailable(v.stats);v.coverage.complete=false;v.coverage.unknown_reasons=['gap'];},(v:any)=>v.coverage.origin_admitted=null]){
  const bad=await contextualShare();mutate(bad.metadata);assert.ok(wire.SocialShareCardSchema.safeParse(bad).success);await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(bad),now}));
 }
});
test('share_context_refuses_foreign_bindings_and_bad_canonical_semantic_question_key',async()=>{
 const mutations=[(v:any)=>v.wallet=other,(v:any)=>v.market=other,(v:any)=>v.market_id='f'.repeat(64),(v:any)=>v.period='all-time',(v:any)=>v.source_id='8',(v:any)=>v.fixture_id='1',(v:any)=>v.question_key='f'.repeat(64),(v:any)=>v.equalizer_side='2',(v:any)=>v.equalizer_period='2'];
 for(const mutate of mutations){const bad=await contextualShare();mutate(bad.metadata.position_context);assert.ok(wire.SocialShareCardSchema.safeParse(bad).success);await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(bad),now}));}
 for(const mutate of [(v:any)=>v.k=2,(v:any)=>v.k='02',(v:any)=>v.source_id='07',(v:any)=>v.fixture_id='18446744073709551616',(v:any)=>v.status='void',(v:any)=>v.template_id='2',(v:any)=>v.template_version='2',(v:any)=>v.equalizer_side='0',(v:any)=>v.equalizer_period='3',(v:any)=>v.selected_outcome='2',(v:any)=>v.winning_outcome='01',(v:any)=>v.extra=true,(v:any)=>delete v.kind]){
  const bad=await contextualShare();mutate(bad.metadata.position_context);await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(bad),now}));
 }
});
test('public_profile_is_exact_wallet_bound_precision_preserving_and_credential_free',async()=>{
 const raw=profile();const value=await invoke('readPublicProfile',endpoint,wallet,{fetch:async(url:any,init:any)=>{assert.equal(url,endpoint+'/v1/profiles/'+wallet);assert.equal(init.method,'GET');assert.equal(init.headers.authorization,undefined);assert.equal(init.credentials,'omit');assert.equal(init.redirect,'error');assert.equal(init.referrerPolicy,'no-referrer');return Response.json(raw);}});
 assert.equal(value.version,u64);assert.equal(value.x_link,null);
 for(const mutate of [(v:any)=>v.wallet=other,(v:any)=>v.version=1,(v:any)=>v.version='01',(v:any)=>v.version='18446744073709551616',(v:any)=>v.private_token=token,(v:any)=>v.x_link={...observation(),verified:true},(v:any)=>v.display_name='x'.repeat(65)]){const bad:any=structuredClone(raw);mutate(bad);await assert.rejects(invoke('readPublicProfile',endpoint,wallet,{fetch:fake(bad)}));}
});
test('public_profile_is_metadata_only_and_rejects_legacy_chain_visibility_fields',async()=>{
 assert.equal((await invoke('readPublicProfile',endpoint,wallet,{fetch:fake(profile())})).schema_version,2);
 for(const extra of [{schema_version:1},{reveal_open_positions:false},{open_positions:[await position()]}])await assert.rejects(invoke('readPublicProfile',endpoint,wallet,{fetch:fake({...profile(),...extra})}));
});

test('share_open_positions_keep_legacy_pda_and_all_or_null_controls',async()=>{
 const legacy:any=profile();legacy.open_positions=[await position()];await assert.rejects(invoke('readPublicProfile',endpoint,wallet,{fetch:fake(legacy)}));legacy.reveal_open_positions=true;await assert.rejects(invoke('readPublicProfile',endpoint,wallet,{fetch:fake(legacy)}));
 const raw:any=await share();raw.metadata.open_positions=[await position()];
 assert.equal((await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now})).metadata.open_positions[0].gross,u128);
 for(const mutate of [(v:any)=>v.market=other,(v:any)=>v.market_id='f'.repeat(64),(v:any)=>v.status='resolved',(v:any)=>v.shares_q64=[u128],(v:any)=>v.gross='340282366920938463463374607431768211456',(v:any)=>v.unknown_reasons=['gap']]){const bad=structuredClone(raw);mutate(bad.metadata.open_positions[0]);await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(bad),now}));}
 const unknown=structuredClone(raw);Object.assign(unknown.metadata.open_positions[0],{availability:'unavailable',unknown_reasons:['gap'],gross:null,buy_count:null,shares_q64:null});assert.equal((await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(unknown),now})).metadata.open_positions[0].gross,null);
 for(const key of ['gross','buy_count','shares_q64']){const bad=structuredClone(unknown);bad.metadata.open_positions[0][key]=key==='shares_q64'?['0','0']:'0';await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(bad),now}));}
});
test('timestamped_synthetic_x_observation_rejects_bad_identity_badges_and_future_time',async()=>{
 const raw:any=profile();raw.x_link=observation();assert.equal((await invoke('readPublicProfile',endpoint,wallet,{fetch:fake(raw),now})).x_link.evidence_class,'simulated');
 for(const mutate of [(v:any)=>v.x_id='0',(v:any)=>v.x_id='01',(v:any)=>v.x_id='18446744073709551616',(v:any)=>v.handle='bad-handle',(v:any)=>v.observed_at='1700000001',(v:any)=>v.method='verified',(v:any)=>v.evidence_class='realized',(v:any)=>v.token=token]){const bad=structuredClone(raw);mutate(bad.x_link);await assert.rejects(invoke('readPublicProfile',endpoint,wallet,{fetch:fake(bad),now}));}
});
test('protected_mutations_use_ephemeral_bearer_only_and_checked_version_transition',async()=>{
 const cases=[['createSocialProfile',{},'0','/v1/profile/create'],['updateSocialProfile',{expected_version:'7',display_name:null},'8','/v1/profile'],['updateSocialPrivacy',{expected_version:'7',reveal_open_positions:false,x_public_link:false},'8','/v1/privacy'],['unlinkSocialX',{expected_version:'7'},'8','/v1/x/unlink']] as const;
 for(const [name,input,version,path] of cases){const raw=mutation(version);if(name==='createSocialProfile'||name==='updateSocialProfile')raw.display_name=null;const value=await invoke(name,endpoint,session,input,{fetch:async(url:any,init:any)=>{assert.equal(url,endpoint+path);assert.equal(init.method,'POST');assert.equal(init.headers.authorization,'Bearer '+token);assert.equal(init.headers['content-type'],'application/json');assert.deepEqual(JSON.parse(init.body),input);assert.equal(init.body.includes(wallet),false);assert.equal(init.body.includes(token),false);return Response.json(raw);}});assert.equal(value.version,version);}
 const raw=mutation('8');for(const mutate of [(v:any)=>v.wallet=other,(v:any)=>v.version='7',(v:any)=>v.version='9',(v:any)=>v.session_token=token]){const bad=structuredClone(raw);mutate(bad);await assert.rejects(invoke('updateSocialProfile',endpoint,session,{expected_version:'7',display_name:null},{fetch:fake(bad)}));}
});
test('mutation_input_and_session_rejected_before_fetch_and_error_never_echoes_credentials',async()=>{
 let calls=0;const f=async()=>{calls++;throw Error(token+' server secret');};
 for(const input of [{expected_version:'01',display_name:null},{expected_version:u64,display_name:null},{expected_version:1,display_name:null},{expected_version:'1',display_name:' x '},{expected_version:'1',display_name:'é'.repeat(33)},{expected_version:'1',display_name:'x\n'},{expected_version:'1',display_name:null,wallet:other}])await assert.rejects(invoke('updateSocialProfile',endpoint,session,input,{fetch:f}));
 for(const bad of [{wallet:'1',token},{wallet,token:token+'A'},{wallet,token:'A'.repeat(42)+'B'},{wallet,token,secret:'x'}])await assert.rejects(invoke('createSocialProfile',endpoint,bad,{}, {fetch:f}));
 assert.equal(calls,0);await assert.rejects(invoke('createSocialProfile',endpoint,session,{}, {fetch:f}),error=>error instanceof Error&&!error.message.includes(token)&&!error.message.includes('server secret'));
});
test('privacy_revoke_and_unlink_response_cannot_retain_public_x_link',async()=>{
 const raw:any=mutation('8');raw.x_link=observation();for(const name of ['updateSocialPrivacy','unlinkSocialX'])await assert.rejects(invoke(name,endpoint,session,name==='unlinkSocialX'?{expected_version:'7'}:{expected_version:'7',reveal_open_positions:false,x_public_link:false},{fetch:fake(raw),now}));
 const bad=mutation('8');bad.consent.reveal_open_positions=true;await assert.rejects(invoke('updateSocialPrivacy',endpoint,session,{expected_version:'7',reveal_open_positions:false,x_public_link:false},{fetch:fake(bad)}));
});
function begin(){const params=new URLSearchParams({response_type:'code',client_id:'simulated-client',redirect_uri:endpoint+'/v1/x/callback',scope:'tweet.read users.read',state,code_challenge:'A'.repeat(43),code_challenge_method:'S256'});return {state,authorization_url:'https://x.com/i/oauth2/authorize?'+params.toString(),evidence_class:'simulated'};}
test('x_begin_is_explicit_consent_binds_state_pkce_and_read_only_scopes_without_x_fetch',async()=>{
 let count=0;const raw=begin();const value=await invoke('beginSocialXLink',endpoint,session,{express_public_link_consent:true},{expectedRedirectUri:endpoint+'/v1/x/callback',fetch:async(url:any,init:any)=>{count++;assert.equal(url,endpoint+'/v1/x/begin');assert.deepEqual(JSON.parse(init.body),{express_public_link_consent:true});return Response.json(raw);}});assert.equal(value.state,state);assert.equal(count,1);
 for(const mutate of [(v:any)=>v.state='A'.repeat(42)+'B',(v:any)=>v.evidence_class='realized',(v:any)=>v.authorization_url=v.authorization_url.replace('x.com','evil.test'),(v:any)=>v.authorization_url+='&scope=offline.access',(v:any)=>v.authorization_url=v.authorization_url.replace('S256','plain'),(v:any)=>v.authorization_url=v.authorization_url.replace(encodeURIComponent(state),'A'.repeat(43)),(v:any)=>v.authorization_url=v.authorization_url.replace('tweet.read+users.read','tweet.write+users.read'),(v:any)=>v.authorization_url=v.authorization_url.replace('simulated-client',''),(v:any)=>v.authorization_url=v.authorization_url.replace('https://x.com','https://user@x.com')]){const bad=structuredClone(raw);mutate(bad);await assert.rejects(invoke('beginSocialXLink',endpoint,session,{express_public_link_consent:true},{fetch:fake(bad)}));}
 await assert.rejects(invoke('beginSocialXLink',endpoint,session,{express_public_link_consent:false},{fetch:async()=>{throw Error('must not fetch');}}));
 await assert.rejects(invoke('beginSocialXLink',endpoint,session,{express_public_link_consent:true},{expectedRedirectUri:endpoint+'/different',fetch:fake(raw)}));
});
test('x_callback_denial_is_explicit_and_state_code_not_retained_or_exposed',async()=>{
 const raw:any=mutation('8');raw.consent.x_public_link=true;raw.x_link=observation();let calls=0;
 assert.equal((await invoke('completeSocialXLink',endpoint,session,{state,code:'ephemeral-code'},{fetch:async(url:any,init:any)=>{calls++;assert.equal(url,endpoint+'/v1/x/callback');assert.deepEqual(JSON.parse(init.body),{state,code:'ephemeral-code'});return Response.json(raw);},now})).x_link.x_id,u64);
 const denied=mutation('7');await assert.rejects(invoke('completeSocialXLink',endpoint,session,{state,code:null},{fetch:async(url:any,init:any)=>{assert.equal(url,endpoint+'/v1/x/callback');assert.deepEqual(JSON.parse(init.body),{state,code:null});return Response.json({error:'auth_refused'},{status:401});},now}));await assert.rejects(invoke('completeSocialXLink',endpoint,session,{state,code:null},{fetch:fake(denied),now}));
 for(const input of [{state:'bad',code:null},{state,code:''},{state,code:'x'.repeat(4097)},{state,code:null,wallet}])await assert.rejects(invoke('completeSocialXLink',endpoint,session,input,{fetch:async()=>{calls++;return Response.json(raw);}}));assert.equal(calls,1);
});
test('share_card_binds_wallet_market_period_snapshot_referral_and_exact_stats',async()=>{
 const raw=await share();const value=await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot,period:'7d',snapshotId:snapshot},{fetch:async(url:any,init:any)=>{assert.equal(url,endpoint+'/v1/share/'+wallet+'?market_id='+marketId+'&period=7d&financial_snapshot='+snapshot+'&snapshot_id='+snapshot);assert.equal(init.headers.authorization,undefined);return Response.json(raw);},now});assert.equal(value.metadata.stats.gross,u128);assert.equal(value.metadata.stats.profit,stats().profit);
 for(const mutate of [(v:any)=>v.wallet=other,(v:any)=>v.market=other,(v:any)=>v.market_id='f'.repeat(64),(v:any)=>v.period='all-time',(v:any)=>v.snapshot_id='c'.repeat(64),(v:any)=>v.referrer_target='https://evil.test/',(v:any)=>v.referrer_target=`/markets/${marketId}?referrer=${other}`,(v:any)=>v.commitment='confirmed',(v:any)=>v.as_of='43',(v:any)=>v.stats.wallet=other,(v:any)=>v.stats.roi.numerator='0',(v:any)=>v.secret=token]){const bad=structuredClone(raw);mutate(bad.metadata);await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot,period:'7d',snapshotId:snapshot},{fetch:fake(bad),now}));}
});
test('share_match_selector_time_bounds_and_private_details_remain_bound',async()=>{
 const raw=await share();raw.metadata.period='match:7:18446744073709551615';raw.metadata.open_positions=[await position()];const selection={marketId,financialSnapshot:snapshot,period:'match',sourceId:'7',fixtureId:u64};assert.equal((await invoke('readShareCard',endpoint,wallet,selection,{fetch:fake(raw),now})).metadata.open_positions.length,1);
 for(const mutate of [(v:any)=>v.period='match:8:18446744073709551615',(v:any)=>v.expires_at='1700000000',(v:any)=>v.expires_at='1700000301',(v:any)=>v.as_of_unix='1700000001',(v:any)=>v.open_positions[0].market_id='f'.repeat(64),(v:any)=>v.stats.gross=Number.MAX_SAFE_INTEGER+1]){const bad=structuredClone(raw);mutate(bad.metadata);await assert.rejects(invoke('readShareCard',endpoint,wallet,selection,{fetch:fake(bad),now}));}
 let calls=0;for(const selection of [{marketId:'AA'.repeat(32),period:'7d'},{marketId,financialSnapshot:snapshot,period:'match',sourceId:'01',fixtureId:'1'},{marketId,financialSnapshot:snapshot,period:'match',sourceId:'256',fixtureId:'1'},{marketId,financialSnapshot:snapshot,period:'7d',sourceId:'7',fixtureId:'1'},{marketId,financialSnapshot:snapshot,period:'7d',snapshotId:'bad'},{marketId,financialSnapshot:snapshot,period:'all-time',extra:1}])await assert.rejects(invoke('readShareCard',endpoint,wallet,selection,{fetch:async()=>{calls++;return Response.json(raw);},now}));assert.equal(calls,0);
});
test('share_unknown_coverage_nulls_all_amounts_and_rejects_complete_flag_fiction',async()=>{
 const raw:any=await share();raw.metadata.coverage.complete=false;raw.metadata.coverage.unknown_reasons=['gap'];raw.metadata.stats.availability='unavailable';raw.metadata.stats.unknown_reasons=['gap'];for(const key of ['gross','profit','roi','resolved_count','void_refunded_volume','buy_count','winnings','cashback','entitlement','paid','claimable','refund','referral'])raw.metadata.stats[key]=null;
 assert.equal((await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now})).metadata.stats.gross,null);
 const bad=structuredClone(raw);bad.metadata.stats.gross='0';await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(bad),now}));const falseComplete=structuredClone(raw);falseComplete.metadata.coverage.complete=true;await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(falseComplete),now}));
});
test('social_transport_has_overall_timeout_abort_strict_mime_status_and_bounded_body',async()=>{
 for(const response of [new Response('{}',{status:201,headers:{'content-type':'application/json'}}),new Response('{}',{headers:{'content-type':'text/plain'}}),new Response('{"wallet":"'+token+'"}',{headers:{'content-type':'application/json','content-length':'1'}}),new Response('x'.repeat(65537),{headers:{'content-type':'application/json'}}),new Response('{"schema_version":1,"schema_version":1}',{headers:{'content-type':'application/json'}})])await assert.rejects(invoke('readPublicProfile',endpoint,wallet,{fetch:async()=>response}));
 const start=Date.now();await assert.rejects(invoke('createSocialProfile',endpoint,session,{}, {timeoutMs:20,fetch:async()=>new Promise(()=>{})}));assert.ok(Date.now()-start<500);
 const controller=new AbortController();const request=invoke('readPublicProfile',endpoint,wallet,{signal:controller.signal,fetch:async()=>new Promise(()=>{})});controller.abort(Error(token));await assert.rejects(request,error=>error instanceof Error&&!error.message.includes(token));
 let calls=0;await assert.rejects(invoke('readPublicProfile','http://localhost:9911',wallet,{fetch:async()=>{calls++;return Response.json(profile());}}));assert.equal(calls,0);
});
test('generated_social_schemas_are_closed_and_preserve_original_financial_owner',async()=>{
 const schema=(wire as any).SocialPublicProfileSchema;assert.ok(schema.safeParse(profile()).success);assert.equal(schema.safeParse({...profile(),token}).success,false);assert.equal(schema.safeParse({...profile(),version:1}).success,false);assert.equal(schema.safeParse({...profile(),version:'18446744073709551616'}).success,false);
 assert.ok((wire as any).SocialShareCardSchema.safeParse(await share()).success);assert.ok((wire as any).FinancialPageSchema);assert.ok((wire as any).AuthVerifyResponseSchema);assert.ok((wire as any).MarketsProjectionSchema);assert.equal(address(wallet),wallet);
});

test('create_profile_admits_only_initial_privacy_defaults',async()=>{
 const good=mutation('0');good.display_name=null;assert.equal((await invoke('createSocialProfile',endpoint,session,{}, {fetch:fake(good)})).consent.reveal_open_positions,false);
 for(const mutate of [(v:any)=>v.consent.reveal_open_positions=true,(v:any)=>v.consent.x_public_link=true,(v:any)=>v.display_name='unrequested']){const bad=structuredClone(good);mutate(bad);await assert.rejects(invoke('createSocialProfile',endpoint,session,{}, {fetch:fake(bad)}));}
});

test('share_completed_position_is_required_nullable_with_no_history_join',async()=>{
 const raw=await share();assert.equal((await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now})).metadata.position,null);
 const missing:any=structuredClone(raw);delete missing.metadata.position;
 assert.equal(wire.SocialShareCardSchema.safeParse(missing).success,false);
 await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(missing),now}));
});
test('share_selected_completed_position_keeps_exact_profit_separate_from_portfolio',async()=>{
 const raw=await share();raw.metadata.position=await completedPosition();let calls=0;
 const value=await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot,snapshotId:snapshot},{fetch:async(url:any)=>{calls++;assert.equal(url,endpoint+'/v1/share/'+wallet+'?market_id='+marketId+'&period=7d&financial_snapshot='+snapshot+'&snapshot_id='+snapshot);return Response.json(raw);},now});
 assert.equal(calls,1);assert.deepEqual(value.metadata.position,raw.metadata.position);assert.equal(value.metadata.position.profit,'340282366920938463463374607431768211454');assert.equal(value.metadata.stats.profit,stats().profit);assert.notEqual(value.metadata.position.profit,value.metadata.stats.profit);
});
test('share_completed_position_refuses_foreign_wallet_market_and_row_kind',async()=>{
 const raw=await share();raw.metadata.position=await completedPosition();
 for(const mutate of [(v:any)=>v.wallet=other,(v:any)=>v.market=other,(v:any)=>v.market=null,(v:any)=>v.kind='portfolio',(v:any)=>v.kind='leaderboard']){const bad=structuredClone(raw);mutate(bad.metadata.position);await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(bad),now}));}
});
test('share_unknown_completed_position_nulls_all_amounts_and_aggregate_coverage',async()=>{
 const raw:any=await share();raw.metadata.position=await completedPosition();unavailable(raw.metadata.position);unavailable(raw.metadata.stats);raw.metadata.coverage.complete=false;raw.metadata.coverage.unknown_reasons=['gap'];
 assert.equal((await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now})).metadata.position.profit,null);
 for(const key of ['gross','profit','roi','resolved_count','void_refunded_volume','buy_count','winnings','cashback','entitlement','paid','claimable','refund','referral']){const bad=structuredClone(raw);bad.metadata.position[key]=key==='roi'?{numerator:'0',denominator:'1'}:key==='referral'?stats().referral:'0';await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(bad),now}));}
 const fakeComplete=structuredClone(raw);fakeComplete.metadata.stats=stats();fakeComplete.metadata.coverage=coverage();fakeComplete.metadata.coverage.unknown_reasons=['gap'];await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(fakeComplete),now}));
});
test('share_completed_position_7d_window_uses_frozen_as_of_and_exact_boundary',async()=>{
 const raw=await share();raw.metadata.position=await completedPosition();raw.metadata.position.terminal_time='1699395200';
 assert.equal((await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now})).metadata.position.terminal_time,'1699395200');
 for(const time of ['1699395199','1700000001',null]){const bad=structuredClone(raw);bad.metadata.position.terminal_time=time;await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(bad),now}));}
 const allTime=structuredClone(raw);allTime.metadata.period='all-time';allTime.metadata.position.terminal_time='0';assert.equal((await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot,period:'all-time'},{fetch:fake(allTime),now})).metadata.position.terminal_time,'0');
});
test('share_completed_position_match_period_refuses_foreign_source_or_fixture',async()=>{
 const raw=await share();raw.metadata.position=await completedPosition();raw.metadata.period=`match:7:${u64}`;const selection={marketId,financialSnapshot:snapshot,period:'match',sourceId:'7',fixtureId:u64};
 assert.equal((await invoke('readShareCard',endpoint,wallet,selection,{fetch:fake(raw),now})).metadata.position.fixture_id,u64);
 for(const mutate of [(v:any)=>v.source_id='8',(v:any)=>v.fixture_id='1',(v:any)=>v.source_id=null,(v:any)=>v.fixture_id=null]){const bad=structuredClone(raw);mutate(bad.metadata.position);await assert.rejects(invoke('readShareCard',endpoint,wallet,selection,{fetch:fake(bad),now}));}
});
test('share_completed_position_void_and_unknown_time_preserve_history_guard',async()=>{
 const raw=await share();raw.metadata.position=await completedPosition();Object.assign(raw.metadata.position,{status:'void',profit:'0',roi:null,gross:'0',winnings:'0',cashback:'0',entitlement:'0',paid:'0',claimable:'0',refund:u128,void_refunded_volume:u128,resolved_count:'0'});
 assert.equal((await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now})).metadata.position.roi,null);
 for(const mutate of [(v:any)=>v.profit='1',(v:any)=>v.roi={numerator:'0',denominator:'1'},(v:any)=>v.status='open',(v:any)=>v.referral=stats().referral]){const bad=structuredClone(raw);mutate(bad.metadata.position);await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(bad),now}));}
 const unknown:any=await share();unknown.metadata.position=await completedPosition();unavailable(unknown.metadata.position);unknown.metadata.position.terminal_time=null;unavailable(unknown.metadata.stats);unknown.metadata.coverage.complete=false;unknown.metadata.coverage.unknown_reasons=['gap'];assert.equal((await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(unknown),now})).metadata.position.terminal_time,null);
});
test('share_completed_position_refuses_partial_available_values_and_numeric_precision_loss',async()=>{
 const raw=await share();raw.metadata.position=await completedPosition();
 for(const mutate of [(v:any)=>v.gross=null,(v:any)=>v.profit=Number.MAX_SAFE_INTEGER+1,(v:any)=>v.profit='340282366920938463463374607431768211456',(v:any)=>v.unknown_reasons=['gap'],(v:any)=>v.roi.numerator='0',(v:any)=>v.roi.denominator=u128,(v:any)=>v.roi=null]){const bad=structuredClone(raw);mutate(bad.metadata.position);await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(bad),now}));}
});


test('metadata_404_only_is_distinguishable_from_refusal_malformed_or_unavailable',async()=>{
 await assert.rejects(invoke('readPublicProfile',endpoint,wallet,{fetch:async()=>Response.json({error:'unsupported_route'},{status:404})}),error=>error instanceof Error&&(error as any).status===404);
 for(const status of [403,503])await assert.rejects(invoke('readPublicProfile',endpoint,wallet,{fetch:async()=>Response.json({error:'auth_refused'},{status})}),error=>error instanceof Error&&(error as any).status!==404);
 await assert.rejects(invoke('readPublicProfile',endpoint,wallet,{fetch:async()=>new Response('bad',{status:404,headers:{'content-type':'application/json'}})}),error=>error instanceof Error&&(error as any).status!==404);
});
test('authenticated_profile_read_preserves_legacy_bit_and_owns_current_wallet',async()=>{
 const raw=mutation('7');raw.consent.reveal_open_positions=true;let calls=0;
 const got=await invoke('readSocialProfile',endpoint,session,{fetch:async(url:any,init:any)=>{calls++;assert.equal(url,endpoint+'/v1/profile');assert.equal(init.method,'GET');assert.equal(init.headers.authorization,'Bearer '+token);return Response.json(raw);}});
 assert.equal(got.consent.reveal_open_positions,true);assert.equal(calls,1);
 await assert.rejects(invoke('readSocialProfile',endpoint,session,{fetch:fake({...raw,wallet:other})}));
 for(const status of [401,403,503])await assert.rejects(invoke('readSocialProfile',endpoint,session,{fetch:async()=>Response.json({error:'auth_refused'},{status})}));
});
test('share_profile_absence_null_is_distinct_from_metadata_version_zero',async()=>{
 const raw=await share();for(const version of [null,'0']){(raw.metadata as any).profile_version=version;assert.equal((await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now})).metadata.profile_version,version);}
 const legacy:any=structuredClone(raw);delete legacy.metadata.profile_version;legacy.metadata.consent_version='0';await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(legacy),now}));
});


test('share_global_admission_fence_refuses_complete_root_with_unavailable_period_stats_and_selected_row',async()=>{
 const raw=await share();raw.metadata.position=await completedPosition();unavailable(raw.metadata.stats);unavailable(raw.metadata.position);raw.metadata.position.terminal_time=null;
 await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now}));
 const incomplete=structuredClone(raw);incomplete.metadata.coverage.complete=false;incomplete.metadata.coverage.unknown_reasons=['gap'];
 const value=await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(incomplete),now});
 assert.deepEqual(value.metadata.coverage,incomplete.metadata.coverage);assert.equal(value.metadata.stats.profit,null);assert.equal(value.metadata.position.terminal_time,null);assert.equal(value.metadata.position.gross,null);
});
test('share_global_admission_fence_preserves_main_refusals_and_available_children',async()=>{
 for(const complete of [true,false])for(const kind of ['stats','position','open']){
  const raw=await share();raw.metadata.position=await completedPosition();raw.metadata.coverage.complete=complete;raw.metadata.coverage.unknown_reasons=complete?[]:['gap'];
  if(kind==='stats')unavailable(raw.metadata.position);
  else if(kind==='position')unavailable(raw.metadata.stats);
  else {unavailable(raw.metadata.stats);unavailable(raw.metadata.position);raw.metadata.open_positions=[await position()];}
  if(complete||kind==='stats'){await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now}));continue;}
  const value=await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now});
  assert.deepEqual(value.metadata.coverage,raw.metadata.coverage);assert.equal(kind==='stats'?value.metadata.stats.gross:kind==='position'?value.metadata.position.gross:value.metadata.open_positions[0].gross,kind==='position'?'1':u128);
 }
});
test('share_every_available_money_row_requires_full_committed_root_proof_even_when_root_incomplete',async()=>{
 const mutations=[
  (v:any)=>v.source='accounting_projection',(v:any)=>v.origin_admitted=false,(v:any)=>v.origin_admitted=null,
  (v:any)=>v.census_slot=null,(v:any)=>v.census_slot='41',(v:any)=>v.intervals=[],
  (v:any)=>v.intervals=[{from:'1',to:'42'}],(v:any)=>v.intervals=[{from:'0',to:'41'}],
  (v:any)=>v.intervals=[{from:'0',to:'20'},{from:'21',to:'42'}],
 ];
 for(const complete of [true,false])for(const kind of ['stats','position','open'])for(const mutate of mutations){
  const raw=await share();unavailable(raw.metadata.stats);raw.metadata.position=await completedPosition();unavailable(raw.metadata.position);
  if(kind==='stats')raw.metadata.stats=stats();else if(kind==='position')raw.metadata.position=await completedPosition();else raw.metadata.open_positions=[await position()];
  raw.metadata.coverage.complete=complete;raw.metadata.coverage.unknown_reasons=complete?[]:['gap'];mutate(raw.metadata.coverage);
  await assert.rejects(invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now}),kind+' '+complete+' '+JSON.stringify(raw.metadata.coverage));
 }
});
test('share_unavailable_root_with_full_proof_keeps_available_child_exact_zero',async()=>{
 const raw=await share();raw.metadata.coverage.complete=false;raw.metadata.coverage.unknown_reasons=['gap'];unavailable(raw.metadata.stats);
 raw.metadata.position=await completedPosition();Object.assign(raw.metadata.position,{gross:'0',profit:'0',roi:null,resolved_count:'1',void_refunded_volume:'0',buy_count:'0',winnings:'0',cashback:'0',entitlement:'0',paid:'0',claimable:'0',refund:'0'});
 const value=await invoke('readShareCard',endpoint,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(raw),now});
 assert.equal(value.metadata.stats.gross,null);assert.equal(value.metadata.position.gross,'0');assert.equal(value.metadata.position.profit,'0');assert.equal(value.metadata.coverage.complete,false);
});

const publicEndpoint='https://api.flashpoint.example';
function publicProfile(){
 const constructor=(api as any).createPublicApiProfile;
 assert.equal(typeof constructor,'function','The public profile constructor must be exported by the SDK');
 return constructor(publicEndpoint);
}
test('public_social_consumers_share_admitted_profile_and_preserve_ephemeral_session_transport',async()=>{
 const admitted=publicProfile(),card=await share(),beginResponse=begin(),callback=publicEndpoint+'/v1/x/callback';
 const authorization=new URL(beginResponse.authorization_url);authorization.searchParams.set('redirect_uri',callback);beginResponse.authorization_url=authorization.toString();
 const created=mutation('0');created.display_name=null;
 const linked:any=mutation('8');linked.consent.x_public_link=true;linked.x_link=observation();
 const cases:[string,any[],unknown,string,boolean][]=[
  ['readPublicProfile',[wallet],profile(),'/v1/profiles/'+wallet,false],
  ['createSocialProfile',[session,{}],created,'/v1/profile/create',true],
  ['updateSocialProfile',[session,{expected_version:'7',display_name:'<tester>'}],mutation('8'),'/v1/profile',true],
  ['updateSocialPrivacy',[session,{expected_version:'7',reveal_open_positions:false,x_public_link:false}],mutation('8'),'/v1/privacy',true],
  ['unlinkSocialX',[session,{expected_version:'7'}],mutation('8'),'/v1/x/unlink',true],
  ['beginSocialXLink',[session,{express_public_link_consent:true}],beginResponse,'/v1/x/begin',true],
  ['completeSocialXLink',[session,{state,code:'ephemeral-code'}],linked,'/v1/x/callback',true],
  ['readShareCard',[wallet,{marketId,snapshotId:snapshot}],card,'/v1/share/'+wallet+'?market_id='+marketId+'&period=7d&snapshot_id='+snapshot,false],
 ];
 for(const [name,args,raw,path,authenticated] of cases){
  let calls=0;const options={now,...(name==='beginSocialXLink'?{expectedRedirectUri:callback}:{}),fetch:async(url:any,init:any)=>{
   calls++;assert.equal(url,publicEndpoint+path);assert.equal(init.method,authenticated?'POST':'GET');
   assert.equal(init.credentials,'omit');assert.equal(init.redirect,'error');assert.equal(init.referrerPolicy,'no-referrer');assert.ok(init.signal instanceof AbortSignal);
   assert.equal(init.headers.authorization,authenticated?'Bearer '+token:undefined);
   if(authenticated){assert.deepEqual(JSON.parse(init.body),args[1]);assert.equal(init.body.includes(token),false);assert.equal(init.body.includes(wallet),false);}
   return Response.json(raw);
  }};
  assert.deepEqual(await invoke(name,admitted,...args,options),raw);assert.equal(calls,1);
 }
});
test('social_consumers_refuse_https_strings_forged_profiles_and_profile_rebinding_before_fetch',async()=>{
 const admitted=publicProfile();let calls=0;const fetcher=async()=>{calls++;throw Error(token);};
 const cases:[string,any[]][]=[
  ['readPublicProfile',[wallet]],['createSocialProfile',[session,{}]],
  ['updateSocialProfile',[session,{expected_version:'7',display_name:null}]],
  ['updateSocialPrivacy',[session,{expected_version:'7',reveal_open_positions:false,x_public_link:false}]],
  ['unlinkSocialX',[session,{expected_version:'7'}]],['beginSocialXLink',[session,{express_public_link_consent:true}]],
  ['completeSocialXLink',[session,{state,code:'ephemeral-code'}]],['readShareCard',[wallet,{marketId,financialSnapshot:snapshot}]],
 ];
 for(const forged of [publicEndpoint,{mode:'public-behind-edge',endpoint:publicEndpoint},Object.freeze({...admitted}),structuredClone(admitted),Object.create(admitted),new Proxy(admitted,{})])for(const [name,args] of cases)await assert.rejects(invoke(name,forged,...args,{fetch:fetcher,now}),error=>error instanceof Error&&error.message==='Social API refused');
 assert.equal(calls,0);
});
test('public_profile_does_not_grant_social_principal_or_bypass_snapshot_and_transport_guards',async()=>{
 const admitted=publicProfile();let calls=0;const fetcher=async()=>{calls++;return Response.json(mutation('0'));};
 for(const context of [{wallet,token:''},{wallet:other,token,principal:wallet},{wallet:'1',token}])await assert.rejects(invoke('createSocialProfile',admitted,context,{}, {fetch:fetcher}));
 assert.equal(calls,0);
 const foreign=mutation('0');foreign.wallet=other;foreign.display_name=null;
 await assert.rejects(invoke('createSocialProfile',admitted,session,{}, {fetch:fake(foreign)}));
 const stale=await share();stale.metadata.expires_at='1700000000';
 await assert.rejects(invoke('readShareCard',admitted,wallet,{marketId,financialSnapshot:snapshot},{fetch:fake(stale),now}));
 for(const response of [new Response('{}',{status:302,headers:{location:'https://other.example'}}),new Response('x'.repeat(65537),{headers:{'content-type':'application/json'}})])await assert.rejects(invoke('readPublicProfile',admitted,wallet,{fetch:async()=>response}));
 const start=Date.now();await assert.rejects(invoke('readPublicProfile',admitted,wallet,{timeoutMs:20,fetch:async()=>new Promise(()=>{})}));assert.ok(Date.now()-start<500);
});


test('public_social_problem_503_remains_redacted_refusal_without_retry',async()=>{
 const configured=(api as any).createPublicApiProfile('https://api.flashpoint.example');
 const problem={type:'about:blank',title:'Service Unavailable',status:503};let calls=0;
 const rejected:typeof fetch=async()=>{calls++;return Response.json(problem,{status:503,headers:{'content-type':'application/problem+json'}});};
 const safe=(error:unknown)=>error instanceof Error&&error.message==='Social API refused';
 await assert.rejects(invoke('readPublicProfile',configured,wallet,{fetch:rejected,now}),safe);
 await assert.rejects(invoke('readShareCard',configured,wallet,{marketId,financialSnapshot:snapshot},{fetch:rejected,now}),safe);
 assert.equal(calls,2);
});

test('share_v2_requires_same_issued_wallet_root_before_and_after_transport',async()=>{
 const profile=publicProfile(),raw=await share(),root='e7'.repeat(32);raw.metadata.financial_snapshot_id=root;
 const stat=raw.metadata.stats,page={schema_version:2,model_version:2,snapshot_id:root,expires_at:raw.metadata.expires_at,
  binding:{genesis:wallet,program:FLASHPOINT_MARKET_PROGRAM_ADDRESS,wallet,market:null,market_id:null,terms_hash:null,outcome_ids:[]},
  view:'summary',period:'7d',metric:null,outcome:null,as_of:raw.metadata.as_of,as_of_unix:raw.metadata.as_of_unix,commitment:'finalized',
  availability:'available',coverage:coverage(),rows:[{kind:'summary',wallet,availability:'available',unknown_reasons:[],gross_micro:stat.gross,profit_micro:stat.profit,roi:stat.roi,resolved_count:stat.resolved_count,void_refunded_volume_micro:stat.void_refunded_volume}],total_rows:'1',next_cursor:null};
 await invoke('readWalletAnalyticsV2',profile,wallet,{view:'summary',period:'7d',fetch:fake(page),now});
 const result=await invoke('readShareCardV2',profile,wallet,{marketId,financialSnapshot:root},{fetch:fake(raw),now});assert.equal(result.metadata.financial_snapshot_id,root);assert.equal(result.metadata.expires_at,page.expires_at);
 let calls=0;const fetch=async()=>{calls++;return Response.json(raw);};
 for(const [selected,selection,clock] of [[publicProfile(),{marketId,financialSnapshot:root},now],[profile,{marketId,financialSnapshot:'e8'.repeat(32)},now],[profile,{marketId,snapshotId:root},now],[profile,{marketId,financialSnapshot:root},()=>1_700_000_300_000]]){
  await assert.rejects(invoke('readShareCardV2',selected,wallet,selection,{fetch,now:clock}));
 }assert.equal(calls,0);
 for(const mutate of [(m:any)=>m.as_of='41',(m:any)=>m.coverage.census_slot='41',(m:any)=>m.expires_at='1700000299']){
  const bad=structuredClone(raw);mutate(bad.metadata);await assert.rejects(invoke('readShareCardV2',profile,wallet,{marketId,financialSnapshot:root},{fetch:fake(bad),now}));
 }
 let receipt=1_700_000_000_000;
 await assert.rejects(invoke('readShareCardV2',profile,wallet,{marketId,financialSnapshot:root},{fetch:async()=>{receipt=1_700_000_300_000;return Response.json(raw);},now:()=>receipt}));
 const partial=structuredClone(raw),partialPage=structuredClone(page),partialRoot='ea'.repeat(32);
 partial.metadata.financial_snapshot_id=partialRoot;partial.metadata.coverage.complete=false;partial.metadata.coverage.unknown_reasons=['gap'];unavailable(partial.metadata.stats);
 partialPage.snapshot_id=partialRoot;partialPage.availability='unavailable';partialPage.coverage=partial.metadata.coverage;
 Object.assign(partialPage.rows[0]!,{availability:'unavailable',unknown_reasons:['gap'],gross_micro:null,profit_micro:null,roi:null,resolved_count:null,void_refunded_volume_micro:null});
 await invoke('readWalletAnalyticsV2',profile,wallet,{view:'summary',period:'7d',fetch:fake(partialPage),now});
 const unknown=await invoke('readShareCardV2',profile,wallet,{marketId,financialSnapshot:partialRoot},{fetch:fake(partial),now});assert.equal(unknown.metadata.stats.gross,null);assert.equal(unknown.metadata.stats.profit,null);
 const legacy={...page,schema_version:1,snapshot_id:'e9'.repeat(32)} as any;delete legacy.model_version;
 await invoke('readWalletAnalytics',profile,wallet,{view:'summary',period:'7d',fetch:fake(legacy),now});
 await assert.rejects(invoke('readShareCardV2',profile,wallet,{marketId,financialSnapshot:legacy.snapshot_id},{fetch,now}));assert.equal(calls,0);
});
