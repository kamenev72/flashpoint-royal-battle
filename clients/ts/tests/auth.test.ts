import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFileSync} from 'node:fs';
import {createHash} from 'node:crypto';
import {getBase58Decoder} from '@solana/kit';
import * as generated from '../src/generated/api/index.js';
import {createWalletAuthClient} from '../src/index.js';
import {renderWire} from '../tools/generate-wire.mjs';
const ENDPOINT='http://127.0.0.1:9911',ORIGIN='http://127.0.0.1:4173',MAX=18446744073709551615n;
const key=(n:number)=>getBase58Decoder().decode(new Uint8Array(32).fill(n));
const WALLET=key(1),GENESIS=key(8),PROGRAM=key(9),NONCE='ab'.repeat(32),RESOURCES=['profile','privacy','x'];
const policy=()=>({origin:ORIGIN,genesis:GENESIS,program:PROGRAM,now:()=>1000n});
function message(wallet=WALLET,nonce=NONCE,issued='1000',expires='1300'){
 return `Flashpoint local wallet authentication v1\nDomain: 127.0.0.1:4173\nAudience: flashpoint-local-wallet-auth-v1\nOrigin: ${ORIGIN}\nGenesis: ${GENESIS}\nProgram: ${PROGRAM}\nWallet: ${wallet}\nNonce: ${nonce}\nIssued-At: ${issued}\nExpires-At: ${expires}\nResources: profile privacy x\nThis signature authorizes local profile access, not spending or withdrawal.\n`;
}
const challenge=()=>({schema_version:1,challenge_id:NONCE,wallet:WALLET,domain:'127.0.0.1:4173',audience:'flashpoint-local-wallet-auth-v1',origin:ORIGIN,genesis:GENESIS,program:PROGRAM,issued_at:'1000',expires_at:'1300',resources:[...RESOURCES],message:message()});
const proof=()=>({challenge_id:NONCE,account:WALLET,signed_message:Buffer.from(message()).toString('base64'),signature:Buffer.alloc(64,7).toString('base64'),signature_type:'ed25519'});
const token=Buffer.alloc(32,3).toString('base64url'),binding=createHash('sha256').update(token,'utf8').digest('hex');
const grant=()=>({schema_version:1,token,wallet:WALLET,session_binding:binding,session_version:'1',expires_at:'4600',resources:[...RESOURCES]});
type Call={url:string;init:RequestInit;body:any};
function port(reply:any){
 const calls:Call[]=[];
 const fetcher:typeof fetch=async(url,init)=>{assert.ok(init);const call={url:String(url),init,body:JSON.parse(String(init.body))};calls.push(call);const value=typeof reply==='function'?await reply(call):reply;return value instanceof Response?value:Response.json(value);};
 return {calls,fetch:fetcher};
}
const load=async()=>{
 // Absence in the old tree is an assertion failure, not a compiler error.
 const source=await import('../src/'+'auth.js').catch(()=>undefined);
 assert.equal(typeof source?.createWalletAuthClient,'function','stateless generated wallet-auth client is absent');
 return source!.createWalletAuthClient as (endpoint:string,policy:any,options?:any)=>any;
};
test('public_auth_explicit_policy_checks_exact_server_message_and_never_uses_echoed_authority',async()=>{
 const create=await load(),origin='https://demo.flashpoint.example',domain='demo.flashpoint.example',audience='flashpoint-public-wallet-auth-v1';
 const publicPolicy={mode:'public-behind-edge',origin,domain,audience,genesis:GENESIS,program:PROGRAM,now:()=>1000n};
 const publicMessage=`Flashpoint public wallet authentication v1\nDomain: ${domain}\nAudience: ${audience}\nOrigin: ${origin}\nGenesis: ${GENESIS}\nProgram: ${PROGRAM}\nWallet: ${WALLET}\nNonce: ${NONCE}\nIssued-At: 1000\nExpires-At: 1300\nResources: profile privacy x\nThis signature authorizes profile access, not spending, withdrawal or lifecycle operations.\n`;
 const reply={...challenge(),origin,domain,audience,message:publicMessage};
 const transport=port(reply),client=create('https://api.flashpoint.example',publicPolicy,{fetch:transport.fetch});
 assert.equal((await client.challenge(WALLET)).message,publicMessage);
 assert.equal(transport.calls[0]!.url,'https://api.flashpoint.example/v1/auth/challenge');
 assert.equal(transport.calls[0]!.init.redirect,'error');
 assert.equal(transport.calls[0]!.init.credentials,'omit');
 for(const delta of [{origin:'https://evil.example'},{domain:'evil.example'},{audience:'spend'},{message:message()}]){
  await assert.rejects(()=>create('https://api.flashpoint.example',publicPolicy,{fetch:port({...reply,...delta}).fetch}).challenge(WALLET));
 }
 for(const endpoint of ['http://api.flashpoint.example','https://user@api.flashpoint.example','https://api.flashpoint.example/','https://api.flashpoint.example?token=x','https://API.flashpoint.example','https://127.0.0.1']){
  assert.throws(()=>create(endpoint,publicPolicy,{fetch:transport.fetch}));
 }
 for(const delta of [{domain:'evil.example'},{audience:'flashpoint-local-wallet-auth-v1'},{origin:'http://127.0.0.1:4173'}]){
  assert.throws(()=>create('https://api.flashpoint.example',{...publicPolicy,...delta},{fetch:transport.fetch}));
 }
 assert.throws(()=>create('https://api.flashpoint.example',policy(),{fetch:transport.fetch}));
});
test('auth_OAS_preserves_public_contract_and_generates_closed_bounded_schemas',()=>{
 assert.equal(typeof createWalletAuthClient,'function');
 const oas=JSON.parse(readFileSync(new URL('../../../../docs/api/openapi.json',import.meta.url),'utf8'));
 const names=['Question','NativeTerms','PendingOutcome','MarketProjection','HealthProjection','MarketsProjection','SyntheticTerms'];
 const hash=(v:unknown)=>createHash('sha256').update(JSON.stringify(v)).digest('hex');
 // The lifecycle API factors the same nullable observation into one shared DTO.
 // Unfold only that exact reference; the original public shape stays frozen.
 const publicSchemas=structuredClone(Object.fromEntries(names.map(n=>[n,oas.components.schemas[n]])));
 assert.deepEqual(publicSchemas.MarketProjection.properties.observed,{anyOf:[{$ref:'#/components/schemas/LifecycleObserved'},{type:'null'}]});
 publicSchemas.MarketProjection.properties.observed={...oas.components.schemas.LifecycleObserved,type:['object','null']};
 assert.equal(hash(publicSchemas),'fb668869bfcbed859cece79fa7e4807de45e81d70eeccad1d5aeb8bfab7fe3a4');
 const publicPaths=structuredClone(Object.fromEntries(['/markets','/health'].map(n=>[n,oas.paths[n]])));
 for(const route of ['/markets','/health']){
  assert.deepEqual(publicPaths[route].get.responses['503'],{description:'Public immutable read view unavailable; local read owners retain their existing refusal body.',content:{'application/problem+json':{schema:{$ref:'#/components/schemas/Problem'}},...(route==='/markets'?{'application/json':{schema:{$ref:'#/components/schemas/AuthErrorResponse'}}}:{})}});
  delete publicPaths[route].get.responses['503'];
 }
 assert.equal(hash(publicPaths),'8357d05e862d3ebab1628efc447ac5bc53e4eaaa8daa3ffec2b32e10e7973c0e');
 const wire=generated as any;
 for(const [name,value] of [['AuthChallengeRequest',{wallet:WALLET}],['AuthChallengeResponse',challenge()],['AuthVerifyRequest',proof()],['AuthVerifyResponse',grant()],['AuthLogoutRequest',{}],['AuthLogoutResponse',{schema_version:1,logged_out:true}]] as const){
  assert.ok(wire[name+'Schema'],name+' schema missing');assert.deepEqual(wire[name+'Schema'].parse(value),value);assert.throws(()=>wire[name+'Schema'].parse({...value,unknown:true}));
  const schema=oas.components.schemas[name];assert.equal(schema.additionalProperties,false);assert.deepEqual(schema.required,Object.keys(schema.properties));
 }
 for(const [schema,value] of [['AuthChallengeResponse',{...challenge(),schema_version:2}],['AuthChallengeResponse',{...challenge(),challenge_id:NONCE.toUpperCase()}],['AuthChallengeResponse',{...challenge(),expires_at:(MAX+1n).toString()}],['AuthChallengeResponse',{...challenge(),message:'x'.repeat(4097)}],['AuthVerifyRequest',{...proof(),signature_type:'other'}],['AuthVerifyResponse',{...grant(),session_version:'0'}],['AuthVerifyResponse',{...grant(),token:token+'='}],['AuthLogoutRequest',{token}]] as const)assert.throws(()=>wire[schema+'Schema'].parse(value));
 for(const route of ['challenge','verify','logout']){const path=oas.paths['/v1/auth/'+route];assert.deepEqual(Object.keys(path),['post','options']);assert.deepEqual(Object.keys(path.post.requestBody.content),['application/json']);assert.deepEqual(Object.keys(path.post.responses['200'].content),['application/json']);assert.deepEqual(path.post.security,route==='logout'?[{WalletAuthBearer:[]}]:[]);assert.deepEqual(path.options.security,[]);assert.equal(path.options.responses['204'].content,undefined);}
 for(const error of ['invalid_request','request_bounds','unsupported_route','auth_refused','auth_unavailable'])assert.deepEqual(wire.AuthErrorResponseSchema.parse({error}),{error});
 for(const value of [{error:token},{error:'auth_refused',detail:message()}])assert.throws(()=>wire.AuthErrorResponseSchema.parse(value));
 assert.match(renderWire(oas),/AuthChallengeResponseSchema/);for(const keyword of ['const','prefixItems','format'])assert.throws(()=>renderWire({...oas,components:{schemas:{Bad:{type:'string',[keyword]:true}}}}));
});
test('stateless_wallet_auth_wire_controls',async t=>{
 const create=await load();
 await t.test('exact_generated_transport_is_stateless_credential_free_and_no_redirect',async()=>{
  const transport=port((c:Call)=>c.url.endsWith('/challenge')?challenge():c.url.endsWith('/verify')?grant():{schema_version:1,logged_out:true}),client=create(ENDPOINT,policy(),{fetch:transport.fetch});
  assert.deepEqual(await client.challenge(WALLET),challenge());assert.deepEqual(await client.verify(proof()),grant());assert.deepEqual(await client.logout(token),{schema_version:1,logged_out:true});
  assert.deepEqual(transport.calls.map(c=>c.url),['challenge','verify','logout'].map(r=>ENDPOINT+'/v1/auth/'+r));assert.deepEqual(transport.calls.map(c=>c.body),[{wallet:WALLET},proof(),{}]);
  for(const c of transport.calls){assert.equal(c.init.method,'POST');assert.equal(c.init.credentials,'omit');assert.equal(c.init.redirect,'error');assert.equal(c.init.referrerPolicy,'no-referrer');assert.ok(c.init.signal);const h=new Headers(c.init.headers);assert.equal(h.get('content-type'),'application/json');assert.equal(h.get('accept'),'application/json');assert.equal(h.get('authorization'),c.url.endsWith('/logout')?'Bearer '+token:null);}
  assert.deepEqual(Object.keys(client).sort(),['challenge','logout','verify']);await client.challenge(WALLET);assert.equal(new Headers(transport.calls.at(-1)!.init.headers).get('authorization'),null);
 });
 await t.test('endpoint_policy_clock_wallet_and_token_refuse_before_fetch',async()=>{
  const transport=port(challenge());
  for(const url of ['http://localhost:9911','https://127.0.0.1:9911','http://127.0.0.2:9911','http://127.0.0.1:9911/','http://127.0.0.1:9911/x','http://user@127.0.0.1:9911','http://127.0.0.1:9911?token=x','http://127.0.0.1:65536','http://127.0.0.1:09911'])assert.throws(()=>create(url,policy(),{fetch:transport.fetch}));
  for(const delta of [{origin:ORIGIN+'/'},{origin:'http://localhost:4173'},{origin:'https://127.0.0.1:4173'},{origin:'http://127.0.0.1:04173'},{genesis:'x'},{program:key(9)+'1'},{now:()=>1000},{now:()=>-1n},{now:()=>MAX+1n}])assert.throws(()=>create(ENDPOINT,{...policy(),...delta},{fetch:transport.fetch}));
  for(const opts of [{timeoutMs:0},{timeoutMs:60001},{timeoutMs:1.5},{fetch:null}])assert.throws(()=>create(ENDPOINT,policy(),opts));
  const client=create(ENDPOINT,policy(),{fetch:transport.fetch});for(const wallet of ['x','0'.repeat(32),'1'.repeat(33),WALLET+' '])await assert.rejects(()=>client.challenge(wallet));for(const bad of [token+'=',token+'x','!'+token.slice(1)])await assert.rejects(()=>client.logout(bad));assert.equal(transport.calls.length,0);
 });
 await t.test('challenge_policy_scope_exact_canonical_bytes_and_closed_shape_are_checked',async()=>{
  for(const change of [(v:any)=>v.schema_version=2,(v:any)=>v.challenge_id=NONCE.toUpperCase(),(v:any)=>v.wallet=key(2),(v:any)=>v.domain='evil:4173',(v:any)=>v.audience='spend',(v:any)=>v.origin='http://127.0.0.1:4174',(v:any)=>v.genesis=key(7),(v:any)=>v.program=key(7),(v:any)=>v.resources.reverse(),(v:any)=>v.resources=['profile','privacy','spend'],(v:any)=>v.resources.push('x'),(v:any)=>v.message+=' ',(v:any)=>v.message=v.message.replace(/\n/g,'\r\n'),(v:any)=>v.message='\ufeff'+v.message,(v:any)=>v.message=v.message.replace('Nonce:','nonce:'),(v:any)=>v.message=v.message.slice(0,-1),(v:any)=>v.message=v.message.replace('local profile','local\0profile'),(v:any)=>v.message='é'.repeat(2049),(v:any)=>v.extra=token]){const value=challenge();change(value);await assert.rejects(()=>create(ENDPOINT,policy(),{fetch:port(value).fetch}).challenge(WALLET));}
 });
 await t.test('challenge_u64_TTL_expiry_future_skew_and_post_response_clock_edges',async()=>{
  for(const [issued,expires,accepted] of [['1030','1330',true],['1031','1331',false],['700','1000',false],['701','1001',true],['1000','1301',false],['1000','1299',false],['01000','1300',false],['1000',1300,false],[(MAX-200n).toString(),MAX.toString(),false],[MAX.toString(),(MAX+300n).toString(),false]] as const){const value={...challenge(),issued_at:issued,expires_at:expires,message:message(WALLET,NONCE,issued,String(expires))},run=()=>create(ENDPOINT,policy(),{fetch:port(value).fetch}).challenge(WALLET);if(accepted)await run();else await assert.rejects(run);}
  let now=1000n;const transport=port(()=>{now=1300n;return challenge();});await assert.rejects(()=>create(ENDPOINT,{...policy(),now:()=>now},{fetch:transport.fetch}).challenge(WALLET));
 });
 await t.test('actual_signed_bytes_canonical_base64_account_type_and_size_refuse_before_fetch',async()=>{
  const transport=port(grant()),client=create(ENDPOINT,policy(),{fetch:transport.fetch});
  for(const change of [(v:any)=>v.signature_type='ED25519',(v:any)=>v.signature=Buffer.alloc(63).toString('base64'),(v:any)=>v.signature=Buffer.alloc(65).toString('base64'),(v:any)=>v.signature=v.signature.slice(0,-2)+'B=',(v:any)=>v.signature+='\n',(v:any)=>v.signed_message=Buffer.from(message()+' ').toString('base64'),(v:any)=>v.signed_message=Buffer.from(message().replace(GENESIS,key(7))).toString('base64'),(v:any)=>v.signed_message=Buffer.from([0xc3,0x28]).toString('base64'),(v:any)=>v.signed_message=Buffer.alloc(4097).toString('base64'),(v:any)=>v.signed_message+='\n',(v:any)=>v.account=key(2),(v:any)=>v.challenge_id='cd'.repeat(32),(v:any)=>v.extra=true]){const value=proof();change(value);await assert.rejects(()=>client.verify(value));}assert.equal(transport.calls.length,0);
 });
 await t.test('session_wallet_digest_version_expiry_scope_and_logout_are_closed_and_checked',async()=>{
  for(const change of [(v:any)=>v.schema_version=2,(v:any)=>v.wallet=key(2),(v:any)=>v.token+='=',(v:any)=>v.session_binding='00'.repeat(32),(v:any)=>v.session_binding=createHash('sha256').update(Buffer.alloc(32,3)).digest('hex'),(v:any)=>v.session_binding=binding.toUpperCase(),(v:any)=>v.session_version='0',(v:any)=>v.session_version='01',(v:any)=>v.session_version=(MAX+1n).toString(),(v:any)=>v.expires_at='1000',(v:any)=>v.expires_at='4601',(v:any)=>v.expires_at=(MAX+1n).toString(),(v:any)=>v.resources.reverse(),(v:any)=>v.resources=['profile','privacy','withdraw'],(v:any)=>v.extra=true]){const value=grant();change(value);await assert.rejects(()=>create(ENDPOINT,policy(),{fetch:port(value).fetch}).verify(proof()));}
  for(const value of [{schema_version:1,logged_out:false},{schema_version:2,logged_out:true},{schema_version:1,logged_out:true,token}])await assert.rejects(()=>create(ENDPOINT,policy(),{fetch:port(value).fetch}).logout(token));
  const accepted={...grant(),session_version:MAX.toString()};assert.deepEqual(await create(ENDPOINT,policy(),{fetch:port(accepted).fetch}).verify(proof()),accepted);
 });
 await t.test('HTTP_content_type_length_framing_UTF8_duplicates_and_numeric_grammar_refuse',async()=>{
  const valid=JSON.stringify(challenge()),headers={'content-type':'application/json'};
  const replies=[new Response(valid,{status:401,headers}),new Response(valid,{headers:{'content-type':'text/plain'}}),new Response(valid,{headers:{'content-type':'application/jsonp'}}),...['01','16385','1'].map(length=>new Response(valid,{headers:{...headers,'content-length':length}})),new Response(valid,{headers:{...headers,'transfer-encoding':'chunked'}}),new Response(new Uint8Array([0xc3,0x28]),{headers}),new Response(valid.slice(0,-1)+',"\\u0077allet":"'+WALLET+'"}',{headers}),...['1.0','1e0','-0','18446744073709551615'].map(value=>new Response(valid.replace('"schema_version":1','"schema_version":'+value),{headers})),new Response(valid+'{}',{headers}),new Response('['.repeat(65)+'0'+']'.repeat(65),{headers})];
  const redirected=new Response(valid,{headers});Object.defineProperty(redirected,'redirected',{value:true});replies.push(redirected);for(const reply of replies)await assert.rejects(()=>create(ENDPOINT,policy(),{fetch:port(reply).fetch}).challenge(WALLET));
 });
 await t.test('stream_cap_deadline_abort_and_static_errors_cancel_without_sensitive_text',async()=>{
  let canceled=0;const huge=new Response(new ReadableStream<Uint8Array>({start(c){c.enqueue(new Uint8Array(16384));c.enqueue(new Uint8Array([1]));},cancel(){canceled++;}}),{headers:{'content-type':'application/json'}});await assert.rejects(()=>create(ENDPOINT,policy(),{fetch:port(huge).fetch}).challenge(WALLET));assert.equal(canceled,1);
  const hung:typeof fetch=()=>new Promise(()=>{});await assert.rejects(()=>create(ENDPOINT,policy(),{fetch:hung,timeoutMs:5}).challenge(WALLET),/^Error: Wallet auth refused$/);
  let streamCanceled=0;const stalled=new Response(new ReadableStream({cancel(){streamCanceled++;}}),{headers:{'content-type':'application/json'}});await assert.rejects(()=>create(ENDPOINT,policy(),{fetch:port(stalled).fetch,timeoutMs:5}).challenge(WALLET));assert.equal(streamCanceled,1);
  const controller=new AbortController();controller.abort(Error(token));const transport=port(grant());await assert.rejects(()=>create(ENDPOINT,policy(),{fetch:transport.fetch}).verify(proof(),{abortSignal:controller.signal}),/^Error: Wallet auth refused$/);assert.equal(transport.calls.length,0);
  const leaking:typeof fetch=async()=>{throw Error(token+' '+message());};await assert.rejects(()=>create(ENDPOINT,policy(),{fetch:leaking}).logout(token),/^Error: Wallet auth refused$/);
 });
 await t.test('trusted_policy_and_request_are_snapshotted_and_ipv6_domain_is_exact',async()=>{
  const source=policy(),input=proof(),transport=port(grant()),client=create(ENDPOINT,source,{fetch:transport.fetch});source.origin='http://127.0.0.1:4174';const pending=client.verify(input);input.account=key(2);input.signature='AA==';assert.deepEqual(await pending,grant());assert.equal(transport.calls[0]!.body.account,WALLET);
  const ipv6={origin:'http://[::1]:4173',genesis:GENESIS,program:PROGRAM,now:()=>1000n},value={...challenge(),domain:'[::1]:4173',origin:ipv6.origin,message:message().replaceAll('127.0.0.1:4173','[::1]:4173')};assert.deepEqual(await create('http://[::1]:9911',ipv6,{fetch:port(value).fetch}).challenge(WALLET),value);
  const defaultPort={...policy(),origin:'http://127.0.0.1:80'},defaultValue={...challenge(),domain:'127.0.0.1:80',origin:defaultPort.origin,message:message().replaceAll('127.0.0.1:4173','127.0.0.1:80')};assert.deepEqual(await create('http://127.0.0.1:80',defaultPort,{fetch:port(defaultValue).fetch}).challenge(WALLET),defaultValue);
 });
 await t.test('unsupported_lossless_realm_refuses_before_issuing_nonce',async()=>{
  const transport=port(challenge()),client=create(ENDPOINT,policy(),{fetch:transport.fetch}),realm=JSON as any,old=realm.rawJSON;
  try{realm.rawJSON=undefined;await assert.rejects(()=>client.challenge(WALLET),/^Error: Wallet auth refused$/);assert.equal(transport.calls.length,0);}finally{realm.rawJSON=old;}
 });
 await t.test('caller_abort_cancels_a_late_response_from_a_noncooperative_fetch_port',async()=>{
  let resolveFetch:(response:Response)=>void=()=>{},requestSignal:AbortSignal|undefined,canceled=0;
  const fetcher:typeof fetch=(_url,init)=>{requestSignal=init?.signal??undefined;return new Promise(resolve=>{resolveFetch=resolve;});};
  const controller=new AbortController(),pending=create(ENDPOINT,policy(),{fetch:fetcher}).challenge(WALLET,{abortSignal:controller.signal});
  controller.abort(Error(token));await assert.rejects(()=>pending,/^Error: Wallet auth refused$/);assert.equal(requestSignal?.aborted,true);
  resolveFetch(new Response(new ReadableStream({cancel(){canceled++;}}),{headers:{'content-type':'application/json'}}));
  await new Promise(resolve=>setTimeout(resolve,0));assert.equal(canceled,1);
  let errorCanceled=0;const rejected=new Response(new ReadableStream({cancel(){errorCanceled++;}}),{status:401,headers:{'content-type':'application/json'}});
  await assert.rejects(()=>create(ENDPOINT,policy(),{fetch:port(rejected).fetch}).challenge(WALLET));assert.equal(errorCanceled,1);
 });
});
