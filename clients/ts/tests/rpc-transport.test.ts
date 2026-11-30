import assert from 'node:assert/strict';
import {test} from 'node:test';
import {address,blockhash,getBase58Decoder,createRpc,createSolanaRpcApi,createSolanaRpcFromTransport,getAddressEncoder,getProgramDerivedAddress,createTransactionMessage,setTransactionMessageFeePayer,setTransactionMessageLifetimeUsingBlockhash,appendTransactionMessageInstruction,compileTransaction,signature,isSolanaError} from '@solana/kit';
import {encodeBase64,hashBytes} from '../src/transaction.js';
import * as implementation from '../examples/direct.js';
import * as sdk from '../src/index.js';
import {getMarketSize,getActiveSlotSize,findConfigPda,findReferralVaultPda,getConfigEncoder,getConfigDecoder} from '../src/generated/index.js';
import {getTokenCodec,getMintEncoder,getTokenEncoder,TOKEN_PROGRAM_ADDRESS} from '@solana-program/token';

const ENDPOINT='http://127.0.0.1:8899',MAX=18446744073709551615n,SYSTEM='11111111111111111111111111111111';
const key=(n:number)=>address(getBase58Decoder().decode(new Uint8Array(32).fill(n)));
type Call={body:string;payload:{id:string;method:string;params:unknown[]};init:RequestInit};
function controlled(reply:(call:Call)=>string|Response|Promise<Response>,endpoint=ENDPOINT){
 const calls:Call[]=[];
 const fetcher:typeof fetch=async(url,init)=>{assert.equal(String(url),endpoint);assert.ok(init);const body=String(init.body),payload=JSON.parse(body);const call={body,payload,init};calls.push(call);const response=await reply(call);return typeof response==='string'?new Response(response,{headers:{'content-type':'application/json'}}):response;};
 return {calls,fetch:fetcher};
}
const result=(call:Call,value:string)=>`{"jsonrpc":"2.0","id":${JSON.stringify(call.payload.id)},"result":${value}}`;
const account=(lamports:string='100000000',data='')=>`{"owner":"${SYSTEM}","data":["${data}","base64"],"executable":false,"lamports":${lamports},"rentEpoch":${MAX}}`;
const receipt=(meta='{}',version='0')=>`{"slot":${MAX},"blockTime":null,"version":${version},"transaction":["AA==","base64"],"meta":${meta}}`;
async function requestFixture(){
 const tx=compileTransaction(appendTransactionMessageInstruction({programAddress:key(9),accounts:[],data:new Uint8Array([1])},setTransactionMessageLifetimeUsingBlockhash({blockhash:blockhash(key(7)),lastValidBlockHeight:100n},setTransactionMessageFeePayer(key(1),createTransactionMessage({version:0})))));
 return {messageBase64:encodeBase64(tx.messageBytes),messageSha256:await hashBytes(tx.messageBytes),payer:key(1),genesis:key(8),minContextSlot:40n,rentAccounts:[{kind:'position' as const,address:key(2),payer:key(1),space:319},{kind:'referralAccrual' as const,address:key(3),payer:key(1),space:147}]};
}
function debitReplies(overrides:Partial<Record<string,string>>={}){return controlled(call=>{
 const values={getGenesisHash:JSON.stringify(key(8)),getFeeForMessage:'{"context":{"slot":45},"value":5000}',getMultipleAccounts:`{"context":{"slot":46},"value":[${account()},null,${account('4000')}]}`,...overrides};
 if(call.payload.method==='getMinimumBalanceForRentExemption')return result(call,call.payload.params[0]===319?'10000':'20000');
 assert.ok(call.payload.method in values);return result(call,values[call.payload.method as keyof typeof values]!);
});}

async function lifecycleRequestFixture(){
 const request=await requestFixture();
 return {...request,rentAccounts:[
  {kind:'market' as const,address:key(2),payer:request.payer,space:getMarketSize()},
  {kind:'activeSlot' as const,address:key(3),payer:request.payer,space:getActiveSlotSize()},
  {kind:'marketVault' as const,address:key(4),payer:request.payer,space:getTokenCodec().fixedSize},
 ]};
}

test('sdk_public_entry_exports_existing_loopback_debit_factories_and_ata_helper',()=>{
 const api=sdk as unknown as {createLoopbackRpc?:unknown;getMandatoryDebits?:unknown;findAssociatedTokenPda?:unknown};
 assert.equal(api.createLoopbackRpc,implementation.createLoopbackRpc);
 assert.equal(api.getMandatoryDebits,implementation.getMandatoryDebits);
 assert.equal(typeof api.findAssociatedTokenPda,'function');
});

test('shared_bounded_wire_parser_preserves_safe_versions_and_exact_unsafe_u64',()=>{
 const parse=(implementation as any).parseBoundedWireJson;
 assert.equal(typeof parse,'function','single shared bounded JSON parser export is absent');
 assert.deepEqual(parse('{"schema_version":1,"version":1,"n":18446744073709551615,"nested":[null,true,0]}'),{schema_version:1,version:1,n:MAX,nested:[null,true,0]});
 assert.deepEqual(parse('[9007199254740991,9007199254740992]'),[Number.MAX_SAFE_INTEGER,9007199254740992n]);
 for(const raw of ['{"error":{"code":-1}}','{"preTokenBalances":[{"uiTokenAmount":{"uiAmount":0.1}}]}'])assert.throws(()=>parse(raw));
 for(const raw of ['{"wallet":"a","\\u0077allet":"b"}','{"nested":{"x":1,"\\u0078":2}}','1.0','1e0','-0','-1','18446744073709551616','['.repeat(65)+'0'+']'.repeat(65),'['+Array(4097).fill('0').join(',')+']','{'+Array.from({length:1025},(_,i)=>`"k${i}":0`).join(',')+'}','['+Array(4096).fill('['+Array(8).fill('0').join(',')+']').join(',')+']',JSON.stringify('é'.repeat(1024*1024)),'{}{}'])assert.throws(()=>parse(raw));
 const realm=JSON as any,old=realm.rawJSON;try{realm.rawJSON=undefined;assert.throws(()=>parse('0'),/capability/);}finally{realm.rawJSON=old;}
});

test('lossless_literal_rpc_and_native_mandatory_debit_controls',async t=>{
 // RED used a dynamic import against the previous absent adapter; static import now includes it in the SDK build.
 const adapter=implementation as any;
 assert.ok(adapter,'reusable lossless literal-loopback RPC adapter is absent');
 const {createLosslessLoopbackTransport,createLoopbackRpc,getMandatoryDebits}=adapter;
 await t.test('MAX_U64_outbound_and_inbound_stay_exact_native_numeric_JSON',async()=>{
  const port=controlled(call=>result(call,`{"context":{"slot":${MAX}},"value":${MAX}}`));
  const value=await createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getBalance(key(1),{minContextSlot:MAX}).send();
  assert.equal(value.context.slot,MAX);assert.equal(value.value,MAX);
  assert.match(port.calls[0]!.body,/"minContextSlot":18446744073709551615(?:[,}])/);
  assert.ok(!port.calls[0]!.body.includes('"18446744073709551615"'));
  const defaultRpc=createSolanaRpcFromTransport(createLosslessLoopbackTransport(ENDPOINT,{fetch:port.fetch}));
  assert.throws(()=>defaultRpc.getBalance(key(1),{minContextSlot:MAX}),/integer|overflow|safely/i);
  assert.equal(port.calls.length,1);
 });
 await t.test('native_defaults_and_sender_preflight_commitment_remain_native',async()=>{
  const port=controlled(call=>result(call,call.payload.method==='sendTransaction'?JSON.stringify('x'):'{"context":{"slot":1},"value":0}'));
  const rpc=createLoopbackRpc(ENDPOINT,{fetch:port.fetch});
  await rpc.getBalance(key(1)).send();await rpc.getBalance(key(1),{commitment:'confirmed'}).send();
  const transport=createLosslessLoopbackTransport(ENDPOINT,{fetch:port.fetch});
  await transport({payload:{id:'preflight',jsonrpc:'2.0',method:'sendTransaction',params:['AA==',{preflightCommitment:'processed'}]}});
  assert.equal((port.calls[0]!.payload.params[1] as {commitment?:string}|undefined)?.commitment,undefined);
  assert.equal((port.calls[1]!.payload.params[1] as {commitment:string}).commitment,'confirmed');
  assert.equal((port.calls[2]!.payload.params[1] as {preflightCommitment:string}).preflightCommitment,'processed');
 });
 await t.test('unsupported_lossless_realms_fail_before_fetch',()=>{
  const originalRaw=Object.getOwnPropertyDescriptor(JSON,'rawJSON'),originalParse=JSON.parse;let calls=0;
  const fetcher:typeof fetch=async()=>{calls++;return new Response('{}');};
  try{
   Object.defineProperty(JSON,'rawJSON',{value:undefined,configurable:true,writable:true});
   assert.throws(()=>createLoopbackRpc(ENDPOINT,{fetch:fetcher}),/capability|lossless/i);
   if(originalRaw)Object.defineProperty(JSON,'rawJSON',originalRaw);
   JSON.parse=((text:string,reviver?:Parameters<typeof JSON.parse>[1])=>originalParse(text,reviver&&((key,value)=>reviver(key,value)))) as typeof JSON.parse;
   assert.throws(()=>createLoopbackRpc(ENDPOINT,{fetch:fetcher}),/capability|lossless/i);
  }finally{JSON.parse=originalParse;if(originalRaw)Object.defineProperty(JSON,'rawJSON',originalRaw);else Reflect.deleteProperty(JSON,'rawJSON');}
  assert.equal(calls,0);
 });
 await t.test('only_exact_literal_loopback_urls_are_admitted',()=>{
  for(const endpoint of ['https://example.com','http://localhost:8899','http://127.1:8899','http://2130706433:8899','http://127.0.0.1:0','http://127.0.0.1:65536','http://user@127.0.0.1:8899','http://127.0.0.1:8899/rpc','http://127.0.0.1:8899?x','http://127.0.0.1:8899#x','http://[0:0:0:0:0:0:0:1]:8899'])assert.throws(()=>createLoopbackRpc(endpoint));
  assert.ok(createLoopbackRpc('http://[::1]:8899'));
 });
 await t.test('HTTP_transport_has_no_redirect_credentials_or_referrer',async()=>{
  const port=controlled(call=>result(call,'null'));await createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getTransaction(signature('1'.repeat(64)),{encoding:'base64',maxSupportedTransactionVersion:0}).send();
  const init=port.calls[0]!.init;assert.equal(init.redirect,'error');assert.equal(init.credentials,'omit');assert.equal(init.referrerPolicy,'no-referrer');assert.equal(init.method,'POST');assert.ok(init.signal);
  const bad=controlled(()=>new Response('{}',{status:503}));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:bad.fetch}).getGenesisHash().send());
 });
 await t.test('decoded_duplicate_keys_and_Unicode_aliases_fail_before_parse',async()=>{
  for(const suffix of ['"slot":1,"slot":2','"slot":1,"\\u0073lot":2','"x":1,"\\u0078":2','"😀":1,"\\ud83d\\ude00":2']){
   const port=controlled(call=>result(call,`{"context":{${suffix}},"value":0}`));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getBalance(key(1)).send(),/duplicate/i);
  }
 });
 await t.test('money_and_slot_number_aliases_and_overflow_are_rejected',async()=>{
  for(const token of ['-1','-0','1.0','1e0','1E3','18446744073709551616']){
   const port=controlled(call=>result(call,`{"context":{"slot":1},"value":${token}}`));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getBalance(key(1)).send());
  }
  for(const value of [-1n,MAX+1n,Number.MAX_SAFE_INTEGER+1,-0,1.5]){
   const port=controlled(call=>result(call,'0'));const transport=createLosslessLoopbackTransport(ENDPOINT,{fetch:port.fetch});
   await assert.rejects(()=>transport({payload:{jsonrpc:'2.0',id:'bad',method:'getBalance',params:[key(1),{minContextSlot:value}]}}));assert.equal(port.calls.length,0);
  }
 });
 await t.test('native_null_and_signed_RPC_errors_are_preserved',async()=>{
  const absent=controlled(call=>result(call,'null'));assert.equal(await createLoopbackRpc(ENDPOINT,{fetch:absent.fetch}).getTransaction(signature('1'.repeat(64)),{encoding:'base64',maxSupportedTransactionVersion:0}).send(),null);
  const failure=controlled(call=>`{"jsonrpc":"2.0","id":${JSON.stringify(call.payload.id)},"error":{"code":-32002,"message":"simulation refused","data":{"err":{"InstructionError":[0,{"Custom":6400}]},"logs":[],"unitsConsumed":${MAX}}}}`);
  const transport=createLosslessLoopbackTransport(ENDPOINT,{fetch:failure.fetch});const raw=await transport({payload:{id:'error',jsonrpc:'2.0',method:'sendTransaction',params:['AA==']}});
  assert.equal(raw.error.code,-32002);assert.equal(raw.error.data.unitsConsumed,MAX);
  await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:failure.fetch}).getGenesisHash().send(),(error:unknown)=>isSolanaError(error,-32002)&&error.context.unitsConsumed===MAX);
  for(const code of ['-2147483649','2147483648','-32002.0','-3.2e4']){
   const port=controlled(call=>`{"jsonrpc":"2.0","id":${JSON.stringify(call.payload.id)},"error":{"code":${code},"message":"bad"}}`);await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getGenesisHash().send());
  }
 });
 await t.test('native_base64_transaction_transforms_preserve_float_metadata_and_bigints',async()=>{
  const meta=`{"err":null,"fee":${MAX},"preBalances":[${MAX}],"postBalances":[0],"preTokenBalances":[{"accountIndex":0,"uiTokenAmount":{"amount":"7","decimals":6,"uiAmount":0.000007,"uiAmountString":"0.000007"}}],"postTokenBalances":[{"accountIndex":0,"uiTokenAmount":{"amount":"0","decimals":6,"uiAmount":null,"uiAmountString":"0"}}],"innerInstructions":[{"index":0,"instructions":[{"programIdIndex":0,"accounts":[0],"data":"","stackHeight":2}]}]}`;
  const port=controlled(call=>result(call,receipt(meta)));
  const value=await createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getTransaction(signature('1'.repeat(64)),{commitment:'finalized',encoding:'base64',maxSupportedTransactionVersion:0}).send();
  assert.equal(value.slot,MAX);assert.equal(value.version,0);assert.deepEqual(value.transaction,['AA==','base64']);assert.equal(value.meta.fee,MAX);assert.equal(value.meta.preTokenBalances[0].accountIndex,0);assert.equal(value.meta.preTokenBalances[0].uiTokenAmount.decimals,6);assert.equal(value.meta.preTokenBalances[0].uiTokenAmount.uiAmount,0.000007);assert.equal(value.meta.postTokenBalances[0].uiTokenAmount.uiAmount,null);assert.equal(value.meta.innerInstructions[0].instructions[0].programIdIndex,0);
  assert.deepEqual(port.calls[0]!.payload.params[1],{encoding:'base64',maxSupportedTransactionVersion:0});
 });
 await t.test('unsafe_native_downcasts_are_refused_before_Kit_Number_transform',async()=>{
  for(const fragment of ['"preTokenBalances":[{"accountIndex":256}]','"preTokenBalances":[{"accountIndex":9007199254740993}]','"preTokenBalances":[{"uiTokenAmount":{"decimals":256}}]','"innerInstructions":[{"index":256}]','"innerInstructions":[{"index":0,"instructions":[{"programIdIndex":256}]}]','"innerInstructions":[{"index":0,"instructions":[{"accounts":[256]}]}]']){
   const port=controlled(call=>result(call,receipt(`{${fragment}}`)));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getTransaction(signature('1'.repeat(64)),{encoding:'base64',maxSupportedTransactionVersion:0}).send());
  }
  for(const version of ['1','256']){const port=controlled(call=>result(call,receipt('{}',version)));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getTransaction(signature('1'.repeat(64)),{encoding:'base64',maxSupportedTransactionVersion:0}).send());}
  const port=controlled(call=>result(call,'{"transaction":{"message":{"header":{"numRequiredSignatures":256}}}}'));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getTransaction(signature('1'.repeat(64)),{encoding:'json',maxSupportedTransactionVersion:0}).send());
 });
 await t.test('uiAmount_f64_is_finite_and_cannot_admit_money_floats',async()=>{
  for(const token of ['1e400']){const port=controlled(call=>result(call,receipt(`{"preTokenBalances":[{"uiTokenAmount":{"uiAmount":${token}}}]}`)));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getTransaction(signature('1'.repeat(64)),{encoding:'base64',maxSupportedTransactionVersion:0}).send());}
  const port=controlled(call=>result(call,receipt('{"fee":0.000007}')));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getTransaction(signature('1'.repeat(64)),{encoding:'base64',maxSupportedTransactionVersion:0}).send());
 });
 const parsedInner=(token:string)=>`{"program":"spl-token","programId":"TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA","stackHeight":2,"parsed":{"type":"transferChecked","info":{"tokenAmount":{"amount":"18446744073709551615","decimals":6,"uiAmount":${token},"uiAmountString":"display only"}}}}`;
 const innerSimulation=(token:string,group=2,instruction=0)=>`{"context":{"slot":${MAX}},"value":{"err":null,"fee":${MAX},"unitsConsumed":${MAX},"preBalances":[${MAX}],"postBalances":[0],"innerInstructions":[${Array.from({length:group+1},(_,index)=>`{"index":${index},"instructions":[${Array(instruction+1).fill(parsedInner(token)).join(',')}]}`).join(',')}]}}`;
 const transportReply=(method:string,value:string)=>{
  const port=controlled(call=>result(call,value));
  return createLosslessLoopbackTransport(ENDPOINT,{fetch:port.fetch})({payload:{jsonrpc:'2.0',id:'inner-display',method,params:[]}});
 };
 await t.test('simulation_parsed_inner_uiAmount_display_metadata_uses_exact_numeric_paths',async()=>{
  for(const group of [0,2])for(const instruction of [0,1])for(const token of ['0.000007','7e-6','7E-6','100.0','100','null']){
   const body=innerSimulation(token,group,instruction),raw=await transportReply('simulateTransaction',body);
   const rawAmount=raw.result.value.innerInstructions[group].instructions[instruction].parsed.info.tokenAmount;
   assert.equal(rawAmount.uiAmount,token==='null'?null:token==='100'?100n:Number(token));
   assert.equal(rawAmount.amount,MAX.toString());assert.equal(rawAmount.decimals,6n);
   assert.equal(raw.result.context.slot,MAX);assert.equal(raw.result.value.fee,MAX);
   const port=controlled(call=>result(call,body));
   const native=await createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).simulateTransaction('AA==',{encoding:'base64',innerInstructions:true}).send();
   const nativeGroup=native.value.innerInstructions[group],nativeInstruction=nativeGroup.instructions[instruction];
   // Installed Kit upcasts integer-valued parsed metadata; fractional display values stay Numbers.
   assert.equal(nativeInstruction.parsed.info.tokenAmount.uiAmount,token==='null'?null:Number.isInteger(Number(token))?BigInt(Number(token)):Number(token));
   assert.equal(nativeGroup.index,group);assert.equal(nativeInstruction.stackHeight,2);
   assert.equal(native.context.slot,MAX);assert.equal(native.value.fee,MAX);assert.equal(native.value.unitsConsumed,MAX);assert.equal(native.value.preBalances[0],MAX);
   assert.equal(port.calls[0]!.payload.method,'simulateTransaction');
   assert.equal((port.calls[0]!.payload.params[1] as {innerInstructions:boolean}).innerInstructions,true);
  }
 });
 await t.test('simulation_inner_uiAmount_requires_exact_method_root_leaf_and_array_indexes',async()=>{
  for(const method of ['getTransaction','getBalance','getGenesisHash','SimulateTransaction'])await assert.rejects(()=>transportReply(method,innerSimulation('0.000007')));
  const instruction=parsedInner('0.000007'),group=`{"index":0,"instructions":[${instruction}]}`;
  for(const body of [
   `{"innerInstructions":[${group}]}`,
   `{"value":{"extra":{"innerInstructions":[${group}]}}}`,
   `{"value":{"meta":{"innerInstructions":[${group}]}}}`,
   `{"value":{"innerInstructions":{"*":${group}}}}`,
   `{"value":{"innerInstructions":{"0":${group}}}}`,
   `{"value":{"innerInstructions":[{"instructions":{"*":${instruction}}}]}}`,
   `{"value":{"innerInstructions":[{"instructions":{"0":${instruction}}}]}}`,
   `{"value":{"innerInstructions":[{"instructions":[${instruction.replace('"tokenAmount"','"rentExemptReserve"')}]}]}}`,
   `{"value":{"innerInstructions":[{"instructions":[${instruction.replace('"tokenAmount"','"delegatedAmount"')}]}]}}`,
   `{"value":{"innerInstructions":[{"instructions":[${instruction.replace('"uiAmount"','"uiAmountAlias"')}]}]}}`,
   `{"value":{"innerInstructions":[{"instructions":[${instruction.replace('"parsed"','"parsedAlias"')}]}]}}`,
   `{"value":{"innerInstructions":[{"instructions":[{"extra":${instruction}}]}]}}`
  ])await assert.rejects(()=>transportReply('simulateTransaction',body));
  assert.throws(()=>implementation.parseBoundedWireJson(innerSimulation('0.000007')));
 });
 await t.test('simulation_inner_display_admission_preserves_nonfinite_integer_and_structural_refusals',async()=>{
  for(const token of ['1e400','-1e400','NaN','Infinity','01','1.'])await assert.rejects(()=>transportReply('simulateTransaction',innerSimulation(token)));
  for(const field of ['"slot"','"fee"','"unitsConsumed"','"preBalances"'])for(const token of ['-1','-0','1.0','1e0','18446744073709551616']){
   const original=field==='"preBalances"'?`${field}:[${MAX}]`:`${field}:${MAX}`,replacement=field==='"preBalances"'?`${field}:[${token}]`:`${field}:${token}`;
   await assert.rejects(()=>transportReply('simulateTransaction',innerSimulation('0.000007').replace(original,replacement)));
  }
  for(const [original,replacement] of [['"decimals":6','"decimals":256'],['"index":2','"index":256'],['"stackHeight":2','"stackHeight":65'],['"amount":"18446744073709551615"','"amount":0.1'],['"uiAmount":0.000007','"uiAmount":0.000007,"\\u0075iAmount":0.000008']])await assert.rejects(()=>transportReply('simulateTransaction',innerSimulation('0.000007').replace(original!,replacement!)));
 });
 await t.test('response_ID_and_closed_JSON_RPC_envelope_are_exact',async()=>{
  for(const reply of [(c:Call)=>`{"jsonrpc":"2.0","id":0,"result":null}`,(c:Call)=>`{"jsonrpc":"2.0","id":"other","result":null}`,(c:Call)=>`{"jsonrpc":"2.0","id":${JSON.stringify(c.payload.id)},"result":null,"error":{"code":1,"message":"x"}}`,(c:Call)=>`{"jsonrpc":"2.0","id":${JSON.stringify(c.payload.id)},"result":null,"extra":1}`]){const port=controlled(reply);await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getGenesisHash().send());}
  const port=controlled(call=>result(call,'null'));await assert.rejects(()=>createLosslessLoopbackTransport(ENDPOINT,{fetch:port.fetch})({payload:{jsonrpc:'2.0',id:1,method:'getGenesisHash',params:[]}}));assert.equal(port.calls.length,0);
 });
 await t.test('structural_depth_member_array_token_and_2MiB_limits_apply_both_ways',async()=>{
  const bodies=['['.repeat(65)+'0'+']'.repeat(65),'['+Array(4097).fill('0').join(',')+']','{'+Array.from({length:1025},(_,i)=>`"k${i}":0`).join(',')+'}','['+Array(4096).fill('['+Array(8).fill('0').join(',')+']').join(',')+']',JSON.stringify('x'.repeat(2*1024*1024))];
  for(const body of bodies){const port=controlled(call=>result(call,body));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:port.fetch}).getGenesisHash().send());}
  for(const params of [[Array(4097).fill(0)],[Object.fromEntries(Array.from({length:1025},(_,i)=>['k'+i,0]))],['x'.repeat(2*1024*1024)]]){const port=controlled(call=>result(call,'null'));await assert.rejects(()=>createLosslessLoopbackTransport(ENDPOINT,{fetch:port.fetch})({payload:{jsonrpc:'2.0',id:'bounds',method:'getGenesisHash',params}}));assert.equal(port.calls.length,0);}
 });
 await t.test('stream_limit_fatal_UTF8_deadline_and_caller_abort_are_enforced',async()=>{
  let canceled=0;const stream=new ReadableStream<Uint8Array>({start(c){c.enqueue(new Uint8Array(2*1024*1024));c.enqueue(new Uint8Array([0]));},cancel(){canceled++;}});
  const huge=controlled(()=>new Response(stream,{headers:{'content-type':'application/json'}}));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:huge.fetch}).getGenesisHash().send());assert.equal(canceled,1);
  const utf=controlled(()=>new Response(new Uint8Array([0xc3,0x28]),{headers:{'content-type':'application/json'}}));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:utf.fetch}).getGenesisHash().send());
  const hung=controlled(()=>new Promise<Response>(()=>{}));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:hung.fetch,timeoutMs:5}).getGenesisHash().send(),/deadline|timeout|abort/i);
  let streamCanceled=0;const stalled=controlled(()=>new Response(new ReadableStream({cancel(){streamCanceled++;}}),{headers:{'content-type':'application/json'}}));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:stalled.fetch,timeoutMs:5}).getGenesisHash().send());assert.equal(streamCanceled,1);
  const aborted=new AbortController();aborted.abort();const none=controlled(call=>result(call,'null'));await assert.rejects(()=>createLoopbackRpc(ENDPOINT,{fetch:none.fetch}).getGenesisHash().send({abortSignal:aborted.signal}));assert.equal(none.calls.length,0);
 });
 await t.test('mandatory_debits_bind_actual_final_message_payer_genesis_and_exact_rent_targets',async()=>{
  const request=await requestFixture(),port=debitReplies(),proof=await getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),request);
  assert.deepEqual({messageSha256:proof.messageSha256,payer:proof.payer,genesis:proof.genesis},{messageSha256:request.messageSha256,payer:request.payer,genesis:request.genesis});assert.deepEqual(proof.fee,{contextSlot:45n,value:5000n});assert.equal(proof.accounts.contextSlot,46n);assert.equal(proof.accounts.payerLamports,100000000n);
  assert.deepEqual(proof.accounts.rentAccounts,[{...request.rentAccounts[0],exists:false,owner:null,executable:false,dataLength:0,lamports:0n,rentMinimum:10000n},{...request.rentAccounts[1],exists:true,owner:SYSTEM,executable:false,dataLength:0,lamports:4000n,rentMinimum:20000n}]);
  const fee=port.calls.find(c=>c.payload.method==='getFeeForMessage')!,accounts=port.calls.find(c=>c.payload.method==='getMultipleAccounts')!;
  assert.deepEqual(fee.payload.params,[request.messageBase64,{minContextSlot:40}]);assert.deepEqual(accounts.payload.params,[[request.payer,...request.rentAccounts.map(a=>a.address)],{encoding:'base64',minContextSlot:45}]);
  const rent=port.calls.filter(c=>c.payload.method==='getMinimumBalanceForRentExemption');assert.deepEqual(rent.map(c=>c.payload.params),[[319],[147]]);assert.ok(rent.every(c=>!c.body.includes('minContextSlot')));
 });
 await t.test('mandatory_evidence_overrides_a_confirmed_native_default_without_changing_sender',async()=>{
  const port=debitReplies(),transport=createLosslessLoopbackTransport(ENDPOINT,{fetch:port.fetch}),rpc=createRpc({api:createSolanaRpcApi({defaultCommitment:'confirmed'}),transport});await getMandatoryDebits(rpc,await requestFixture());
  for(const call of port.calls.filter(c=>['getFeeForMessage','getMultipleAccounts','getMinimumBalanceForRentExemption'].includes(c.payload.method)))assert.ok(!call.body.includes('confirmed')&&!call.body.includes('processed'));
 });
 await t.test('unknown_native_fee_balance_and_rent_are_not_fabricated_zero',async()=>{
  const port=debitReplies({getFeeForMessage:'{"context":{"slot":45},"value":null}',getMultipleAccounts:`{"context":{"slot":46},"value":[null,null,null]}`}),proof=await getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),await requestFixture());assert.equal(proof.fee.value,null);assert.equal(proof.accounts.payerLamports,null);
  const rent=controlled(call=>call.payload.method==='getMinimumBalanceForRentExemption'?result(call,'null'):debitReplies().fetch(ENDPOINT,call.init));const unknown=await getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:rent.fetch}),await requestFixture());assert.equal(unknown.accounts.rentAccounts[0].rentMinimum,null);
 });
 await t.test('invalid_debit_requests_fail_before_any_fetch_and_snapshot_aliases',async()=>{
  const source=await requestFixture();
  for(const delta of [{messageSha256:'0'.repeat(64)},{payer:key(4)},{minContextSlot:MAX+1n},{rentAccounts:[{...source.rentAccounts[0],space:318}]},{rentAccounts:[source.rentAccounts[0],source.rentAccounts[0]]},{rentAccounts:[{...source.rentAccounts[0],payer:key(4)}]},{rentAccounts:[{...source.rentAccounts[0],extra:true}]},{extra:true}]){const port=debitReplies();await assert.rejects(()=>getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),{...source,...delta}));assert.equal(port.calls.length,0);}
  const port=debitReplies(),request=await requestFixture(),pending=getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),request);request.rentAccounts[0]!.address=key(4);request.messageBase64='AA==';const proof=await pending;assert.equal(proof.accounts.rentAccounts[0].address,key(2));
 });
 await t.test('native_context_regression_account_shape_and_genesis_changes_fail_closed',async()=>{
  for(const overrides of [{getGenesisHash:JSON.stringify(key(4))},{getFeeForMessage:'{"context":{"slot":39},"value":5000}'},{getMultipleAccounts:`{"context":{"slot":44},"value":[${account()},null,null]}`},{getMultipleAccounts:`{"context":{"slot":46},"value":[${account()},null]}`},{getMultipleAccounts:`{"context":{"slot":46},"value":[${account()},null,{"owner":"${SYSTEM}","data":["AB==","base64"],"executable":false,"lamports":1,"rentEpoch":0}]}`}]){const port=debitReplies(overrides);await assert.rejects(async()=>getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),await requestFixture()));}
  let genesisReads=0;const port=controlled(call=>call.payload.method==='getGenesisHash'?result(call,JSON.stringify(++genesisReads===1?key(8):key(4))):debitReplies().fetch(ENDPOINT,call.init));await assert.rejects(async()=>getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),await requestFixture()));
 });
 for(const read of [1,2])for(const fault of ['mismatch','rpc'])await t.test(`mandatory_debit_genesis_${read}_${fault}_${fault==='rpc'?'rejects_only_the_read':'notifies_the_captured_owner'}`,async()=>{
  let reads=0,notifications=0,replaced=0;
  const port=controlled(call=>{
   if(call.payload.method==='getGenesisHash'&&++reads===read)return fault==='rpc'?new Response('{}',{status:503}):result(call,JSON.stringify(key(4)));
   return debitReplies().fetch(ENDPOINT,call.init);
  });
  const options={onGenesisUnavailable:()=>{notifications++;}},request=await requestFixture();
  const pending=getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),request,options);
  options.onGenesisUnavailable=()=>{replaced++;};
  await assert.rejects(()=>pending);assert.equal(reads,read);assert.equal(notifications,fault==='rpc'?0:1);assert.equal(replaced,0);
  assert.equal(port.calls.filter(c=>c.payload.method==='getGenesisHash').length,read);
  if(fault==='rpc'){const retry=debitReplies(),proof=await getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:retry.fetch}),request,options);assert.equal(proof.genesis,request.genesis);assert.equal(retry.calls.filter(c=>c.payload.method==='getGenesisHash').length,2);assert.equal(notifications+replaced,0);}
 });
 await t.test('mandatory_debit_genesis_notification_throw_preserves_native_refusal',async()=>{
  const awaitedRequest=await requestFixture();
  for(const read of [1,2]){
   let reads=0,notifications=0;const port=controlled(call=>call.payload.method==='getGenesisHash'&&++reads===read?result(call,JSON.stringify(key(4))):debitReplies().fetch(ENDPOINT,call.init));
   await assert.rejects(()=>getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),awaitedRequest,{onGenesisUnavailable:()=>{notifications++;throw Error('Notification failure');}}),/Local RPC rejected: native genesis changed/);
   assert.equal(notifications,1);
  }
 });
 await t.test('mandatory_debit_invalid_callback_and_feature_failures_do_not_notify',async()=>{
  const request=await requestFixture();let notifications=0;
  const invalid=debitReplies();await assert.rejects(()=>getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:invalid.fetch}),request,{onGenesisUnavailable:1}));assert.equal(invalid.calls.length,0);
  for(const change of [{messageSha256:'0'.repeat(64)},{rentAccounts:[{...request.rentAccounts[0],space:318}]}]){
   const port=debitReplies();await assert.rejects(()=>getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),{...request,...change},{onGenesisUnavailable:()=>{notifications++;}}));assert.equal(port.calls.length,0);
  }
  for(const method of ['getFeeForMessage','getMultipleAccounts','getMinimumBalanceForRentExemption']){
   const port=controlled(call=>call.payload.method===method?new Response('{}',{status:503}):debitReplies().fetch(ENDPOINT,call.init));
   await assert.rejects(()=>getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),request,{onGenesisUnavailable:()=>{notifications++;}}));
  }
  assert.equal(notifications,0);
 });
 await t.test('occupied_target_observations_are_returned_honestly_for_existing_admission_owner',async()=>{
  const native=account('123','AA==').replace(SYSTEM,key(9)),port=debitReplies({getMultipleAccounts:`{"context":{"slot":46},"value":[${account()},${native},null]}`}),proof=await getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),await requestFixture());assert.equal(proof.accounts.rentAccounts[0].owner,key(9));assert.equal(proof.accounts.rentAccounts[0].dataLength,1);assert.equal(proof.accounts.rentAccounts[0].lamports,123n);
 });
 await t.test('lifecycle_debits_observe_three_exact_generated_market_active_slot_and_classic_vault_targets',async()=>{
  const request=await lifecycleRequestFixture(),port=controlled(call=>{
   if(call.payload.method==='getMinimumBalanceForRentExemption')return result(call,String(Number(call.payload.params[0])*10));
   return result(call,({getGenesisHash:JSON.stringify(key(8)),getFeeForMessage:'{"context":{"slot":45},"value":5000}',getMultipleAccounts:`{"context":{"slot":46},"value":[${account()},null,${account('123','AA==').replace(SYSTEM,key(9))},null]}`} as Record<string,string>)[call.payload.method]!);
  });
  const pending=getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),request);
  request.rentAccounts[0]!.address=key(5);request.messageBase64='AA==';
  const proof=await pending;
  assert.deepEqual(proof.accounts.rentAccounts.map((row:any)=>[row.kind,row.address,row.space,row.exists,row.rentMinimum]),[
   ['market',key(2),getMarketSize(),false,BigInt(getMarketSize()*10)],['activeSlot',key(3),getActiveSlotSize(),true,BigInt(getActiveSlotSize()*10)],['marketVault',key(4),getTokenCodec().fixedSize,false,1650n],
  ]);
  assert.equal(proof.accounts.rentAccounts[1].owner,key(9));assert.equal(proof.accounts.rentAccounts[1].dataLength,1);assert.equal(proof.accounts.rentAccounts[1].lamports,123n);
  const multiple=port.calls.find(call=>call.payload.method==='getMultipleAccounts')!;
  assert.deepEqual(multiple.payload.params,[[key(1),key(2),key(3),key(4)],{encoding:'base64',minContextSlot:45}]);
  assert.deepEqual(port.calls.filter(call=>call.payload.method==='getMinimumBalanceForRentExemption').map(call=>call.payload.params),[[getMarketSize()],[getActiveSlotSize()],[getTokenCodec().fixedSize]]);
  assert.equal(port.calls.filter(call=>call.payload.method==='getGenesisHash').length,2);
 });
 await t.test('lifecycle_debit_wrong_kind_size_four_targets_duplicates_and_payer_fail_before_fetch',async()=>{
  const request=await lifecycleRequestFixture();
  const invalid=[
   [{...request.rentAccounts[0],kind:'vault'}],
   ...request.rentAccounts.map(target=>[{...target,space:target.space+1}]),
   [...request.rentAccounts,{kind:'position',address:key(5),payer:key(1),space:319}],
   [request.rentAccounts[0],{...request.rentAccounts[0],address:key(5)}],
   [request.rentAccounts[0],{...request.rentAccounts[1],address:key(2)}],
   [{...request.rentAccounts[2],address:key(1)}],
   [{...request.rentAccounts[2],payer:key(5)}],
  ];
  for(const rentAccounts of invalid){const port=debitReplies();await assert.rejects(()=>getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),{...request,rentAccounts}));assert.equal(port.calls.length,0);}
 });
 await t.test('lifecycle_debit_unknown_fee_balance_and_rent_remain_unknown',async()=>{
  const request=await lifecycleRequestFixture(),port=controlled(call=>{
   if(call.payload.method==='getMinimumBalanceForRentExemption')return result(call,'null');
   return result(call,({getGenesisHash:JSON.stringify(key(8)),getFeeForMessage:'{"context":{"slot":45},"value":null}',getMultipleAccounts:'{"context":{"slot":46},"value":[null,null,null,null]}'} as Record<string,string>)[call.payload.method]!);
  });
  const proof=await getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:port.fetch}),request);
  assert.equal(proof.fee.value,null);assert.equal(proof.accounts.payerLamports,null);
  assert.deepEqual(proof.accounts.rentAccounts.map((row:any)=>row.rentMinimum),[null,null,null]);
 });
});

test('confirmed_quote_debits_keep_actual_message_and_common_context_floor_without_changing_finalized_default',async()=>{
 const {getMandatoryDebits,createLoopbackRpc}=implementation;
 const request=await requestFixture(),confirmed=debitReplies();await getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:confirmed.fetch}),request,{quoteCommitment:'confirmed'});
 const quoteCalls=confirmed.calls.filter(c=>['getFeeForMessage','getMultipleAccounts','getMinimumBalanceForRentExemption'].includes(c.payload.method));
 assert.ok(quoteCalls.length>=3);assert.ok(quoteCalls.every(c=>c.body.includes('"commitment":"confirmed"')));
 assert.equal((confirmed.calls.find(c=>c.payload.method==='getFeeForMessage')!.payload.params[1] as any).minContextSlot,40);
 assert.equal((confirmed.calls.find(c=>c.payload.method==='getMultipleAccounts')!.payload.params[1] as any).minContextSlot,45);
 const finalized=debitReplies();await getMandatoryDebits(createLoopbackRpc(ENDPOINT,{fetch:finalized.fetch}),request);
 assert.ok(finalized.calls.every(c=>!c.body.includes('confirmed')));
});

const DEVNET_ENDPOINT='https://api.devnet.solana.com';
function devnetProfilePins(){return {
 schemaVersion:1,rpcUrl:DEVNET_ENDPOINT,expectedGenesisHash:key(8),
 programAddress:sdk.FLASHPOINT_MARKET_PROGRAM_ADDRESS,configAddress:key(2),mintAddress:key(3),
 elfSha256:'a'.repeat(64),elfByteLength:262144,abiSha256:'b'.repeat(64),
 roles:{admin:key(4),creatorAuthority:key(5),resolverAuthority:key(6),pauserAuthority:key(7)},
 treasuryDestination:key(9),referralVault:key(10),upgradeAuthority:key(11),
};}

test('configured_devnet_rpc_uses_existing_lossless_transport_and_original_profile',async t=>{
 const adapter=implementation as any;
 assert.equal(typeof adapter.createDevnetRpc,'function','admitted devnet RPC constructor is absent');
 assert.equal(typeof adapter.createLosslessDevnetTransport,'function','admitted devnet transport constructor is absent');
 const profile=sdk.admitDevnetProfile(devnetProfilePins());
 await t.test('public_entry_exports_the_same_devnet_factories',()=>{
  assert.equal((sdk as any).createDevnetRpc,adapter.createDevnetRpc);
  assert.equal((sdk as any).createLosslessDevnetTransport,adapter.createLosslessDevnetTransport);
 });
 await t.test('configuration_is_retained_immutable_and_has_no_implicit_network_or_proof',()=>{
  const port=controlled(call=>result(call,JSON.stringify(key(4))),DEVNET_ENDPOINT);
  const rpc=adapter.createDevnetRpc(profile,{fetch:port.fetch});
  assert.equal(port.calls.length,0);
  assert.equal(rpc.configuredProfile,profile);
  const descriptor=Object.getOwnPropertyDescriptor(rpc,'configuredProfile');
  assert.ok(descriptor&&'value' in descriptor&&descriptor.enumerable);
  assert.equal(descriptor.value,profile);assert.equal(descriptor.writable,false);assert.equal(descriptor.configurable,false);
  assert.equal(Object.isFrozen(rpc),true);
  assert.throws(()=>{rpc.configuredProfile=sdk.admitDevnetProfile(devnetProfilePins());},TypeError);
  for(const label of ['verified','complete','witness','historicalBankProven','localReady'])assert.equal(Object.hasOwn(rpc,label),false);
 });
 await t.test('casts_clones_accessors_proxies_and_local_profiles_refuse_before_fetch_or_field_reads',()=>{
  let fieldReads=0,optionReads=0,calls=0;
  const fetcher:typeof fetch=async()=>{calls++;throw Error('No live fetch permitted');};
  const options={get fetch(){optionReads++;return fetcher;}};
  const accessor=Object.defineProperty({},'rpcUrl',{enumerable:true,get(){fieldReads++;throw Error('Caller getter');}});
  const proxy=new Proxy(profile,{get(){fieldReads++;throw Error('Caller proxy get');},getPrototypeOf(){fieldReads++;throw Error('Caller proxy prototype');},ownKeys(){fieldReads++;throw Error('Caller proxy keys');}});
  const revoked=Proxy.revocable(profile,{});revoked.revoke();
  const local=sdk.admitLocalRehearsalProfile({...devnetProfilePins(),rpcUrl:ENDPOINT});
  const values=[null,undefined,'devnet',devnetProfilePins(),{...profile},JSON.parse(JSON.stringify(profile)),Object.create(profile),accessor,proxy,revoked.proxy,local];
  for(const value of values)for(const constructor of [adapter.createDevnetRpc,adapter.createLosslessDevnetTransport])assert.throws(()=>constructor(value,options),/profile/i);
  assert.equal(fieldReads,0);assert.equal(optionReads,0);assert.equal(calls,0);
 });
 await t.test('devnet_is_fixed_https_and_does_not_expand_loopback_admission',async()=>{
  const port=controlled(call=>result(call,'null'),DEVNET_ENDPOINT);
  const rpc=adapter.createDevnetRpc(profile,{fetch:port.fetch,endpoint:'https://api.mainnet-beta.solana.com'});
  assert.equal(await rpc.getTransaction(signature('1'.repeat(64)),{encoding:'base64',maxSupportedTransactionVersion:0}).send(),null);
  const init=port.calls[0]!.init;
  assert.equal(init.redirect,'error');assert.equal(init.credentials,'omit');assert.equal(init.referrerPolicy,'no-referrer');assert.equal(init.method,'POST');assert.ok(init.signal);
  for(const endpoint of [DEVNET_ENDPOINT,'https://api.devnet.solana.com/','https://api.mainnet-beta.solana.com'])for(const constructor of [adapter.createLoopbackRpc,adapter.createLosslessLoopbackTransport])assert.throws(()=>constructor(endpoint,{fetch:port.fetch}),/loopback/i);
  assert.equal(port.calls.length,1);
 });
 await t.test('devnet_native_u64_and_commitment_use_the_shared_owner',async()=>{
  const port=controlled(call=>result(call,`{"context":{"slot":${MAX}},"value":${MAX}}`),DEVNET_ENDPOINT);
  const rpc=adapter.createDevnetRpc(profile,{fetch:port.fetch});
  const value=await rpc.getBalance(key(1),{minContextSlot:MAX}).send();
  assert.equal(value.context.slot,MAX);assert.equal(value.value,MAX);
  assert.match(port.calls[0]!.body,/"minContextSlot":18446744073709551615(?:[,}])/);
  assert.ok(!port.calls[0]!.body.includes('"18446744073709551615"'));
  assert.ok(!port.calls[0]!.body.includes('confirmed')&&!port.calls[0]!.body.includes('processed'));
  await rpc.getBalance(key(1),{commitment:'confirmed'}).send();
  assert.equal((port.calls[1]!.payload.params[1] as any).commitment,'confirmed');
  const transport=adapter.createLosslessDevnetTransport(profile,{fetch:port.fetch});
  await transport({payload:{jsonrpc:'2.0',id:'devnet-preflight',method:'sendTransaction',params:['AA==',{preflightCommitment:'processed'}]}});
  assert.equal((port.calls[2]!.payload.params[1] as any).preflightCommitment,'processed');
 });
 await t.test('devnet_duplicate_keys_overflow_identity_and_caps_refuse_without_lossy_fallback',async()=>{
  for(const value of [
   '{"context":{"slot":1,"\\u0073lot":2},"value":0}',
   '{"context":{"slot":1},"value":18446744073709551616}',
   '{"context":{"slot":1},"value":1e0}',
  ]){
   const port=controlled(call=>result(call,value),DEVNET_ENDPOINT);
   await assert.rejects(()=>adapter.createDevnetRpc(profile,{fetch:port.fetch}).getBalance(key(1)).send());
   assert.equal(port.calls.length,1);
  }
  const identity=controlled(()=>'{"jsonrpc":"2.0","id":"wrong","result":null}',DEVNET_ENDPOINT);
  await assert.rejects(()=>adapter.createDevnetRpc(profile,{fetch:identity.fetch}).getGenesisHash().send());
  const outbound=controlled(call=>result(call,'null'),DEVNET_ENDPOINT),transport=adapter.createLosslessDevnetTransport(profile,{fetch:outbound.fetch});
  await assert.rejects(()=>transport({payload:{jsonrpc:'2.0',id:'devnet-cap',method:'getGenesisHash',params:['x'.repeat(2*1024*1024)]}}));
  assert.equal(outbound.calls.length,0);
  let canceled=0;
  const huge=controlled(()=>new Response(new ReadableStream<Uint8Array>({start(c){c.enqueue(new Uint8Array(2*1024*1024));c.enqueue(new Uint8Array([0]));},cancel(){canceled++;}}),{headers:{'content-type':'application/json'}}),DEVNET_ENDPOINT);
  await assert.rejects(()=>adapter.createDevnetRpc(profile,{fetch:huge.fetch}).getGenesisHash().send());assert.equal(canceled,1);
 });
 await t.test('devnet_preserves_realm_refusal_deadline_and_caller_abort',async()=>{
  const originalRaw=Object.getOwnPropertyDescriptor(JSON,'rawJSON');let calls=0;
  const fetcher:typeof fetch=async()=>{calls++;throw Error('No live fetch permitted');};
  try{
   Object.defineProperty(JSON,'rawJSON',{value:undefined,configurable:true,writable:true});
   for(const constructor of [adapter.createDevnetRpc,adapter.createLosslessDevnetTransport])assert.throws(()=>constructor(profile,{fetch:fetcher}),/capability|lossless/i);
  }finally{if(originalRaw)Object.defineProperty(JSON,'rawJSON',originalRaw);else Reflect.deleteProperty(JSON,'rawJSON');}
  assert.equal(calls,0);
  const aborted=new AbortController();aborted.abort();
  const none=controlled(call=>result(call,'null'),DEVNET_ENDPOINT);
  await assert.rejects(()=>adapter.createDevnetRpc(profile,{fetch:none.fetch}).getGenesisHash().send({abortSignal:aborted.signal}));assert.equal(none.calls.length,0);
  const hung=controlled(()=>new Promise<Response>(()=>{}),DEVNET_ENDPOINT);
  await assert.rejects(()=>adapter.createDevnetRpc(profile,{fetch:hung.fetch,timeoutMs:5}).getGenesisHash().send(),/deadline|timeout|abort/i);assert.equal(hung.calls.length,1);
 });
 await t.test('retained_profile_flows_to_existing_sender_and_genesis_owners_without_bank_proof',async()=>{
  const port=controlled(call=>result(call,JSON.stringify(key(4))),DEVNET_ENDPOINT);
  const rpc=adapter.createDevnetRpc(profile,{fetch:port.fetch});
  const operation:sdk.OperationRpcPort=Object.freeze({
   configuredProfile:rpc.configuredProfile,
   getGenesisHash:async()=>rpc.getGenesisHash().send(),
   sendTransaction:async()=>{throw Error('No broadcast in this transport control');},
   getSignatureStatus:async()=>null,
  });
  const packet={packetVersion:2,configuredProfile:devnetProfilePins(),genesisHash:profile.expectedGenesisHash} as any;
  sdk.requireOperationRpcProfile(operation,packet);assert.equal(port.calls.length,0);
  assert.throws(()=>sdk.requireOperationRpcProfile(operation,{...packet,configuredProfile:{...devnetProfilePins(),elfSha256:'c'.repeat(64)}}),/mismatch/i);
  assert.throws(()=>sdk.requireOperationRpcProfile({...operation,configuredProfile:{...profile}},packet),/profile/i);
  assert.throws(()=>sdk.requireOperationRpcProfile(operation,{} as any),/Local packet/i);
  await assert.rejects(()=>sdk.requireOperationGenesis(operation,packet),/RPC genesis mismatch/);assert.equal(port.calls.length,1);
  await assert.rejects(async()=>adapter.getMandatoryDebits(rpc,await requestFixture()),/native genesis changed/);assert.equal(port.calls.length,2);
  assert.ok(port.calls.every(call=>call.payload.method==='getGenesisHash'));
 });
});

/** Synthetic confirmed bank, through the existing bounded native RPC transport. */
async function devnetDebitBankFixture(){
 const loader=address('BPFLoaderUpgradeab1e11111111111111111111111'),program=sdk.FLASHPOINT_MARKET_PROGRAM_ADDRESS;
 const [config,configBump]=await findConfigPda(),[referralVault,referralVaultBump]=await findReferralVaultPda();
 const [programData]=await getProgramDerivedAddress({programAddress:loader,seeds:[getAddressEncoder().encode(program)]});
 const elf=new Uint8Array(64);elf.set([0x7f,69,76,70,2,1,1]);elf[63]=11;
 const pins={...devnetProfilePins(),configAddress:config,referralVault,elfByteLength:elf.length,elfSha256:await hashBytes(elf)};
 const profile=sdk.admitDevnetProfile(pins),programBytes=new Uint8Array(36),programDataBytes=new Uint8Array(45+elf.length);
 new DataView(programBytes.buffer).setUint32(0,2,true);programBytes.set(getAddressEncoder().encode(programData),4);
 const view=new DataView(programDataBytes.buffer);view.setUint32(0,3,true);view.setBigUint64(4,7n,true);programDataBytes[12]=1;programDataBytes.set(getAddressEncoder().encode(address(pins.upgradeAuthority)),13);programDataBytes.set(elf,45);
 const row=(accountAddress:string,owner:string,data:Uint8Array,executable=false)=>({address:address(accountAddress),owner:address(owner),data,executable,lamports:1n,space:data.length});
 const configBytes=new Uint8Array(getConfigEncoder().encode({version:1,bump:configBump,admin:address(pins.roles.admin),creatorAuthority:address(pins.roles.creatorAuthority),resolverAuthority:address(pins.roles.resolverAuthority),pauserAuthority:address(pins.roles.pauserAuthority),treasuryDestination:address(pins.treasuryDestination),usdcMint:address(pins.mintAddress),referralVault,referralVaultBump,seq:1n,koraPaymentDestination:address(SYSTEM),maxNetworkFeeMicro:0n,reserved:new Uint8Array(128)}));
 const mintBytes=new Uint8Array(getMintEncoder().encode({mintAuthority:null,supply:1_000_000_000n,decimals:6,isInitialized:true,freezeAuthority:null}));
 const tokenBytes=new Uint8Array(getTokenEncoder().encode({mint:address(pins.mintAddress),owner:config,amount:0n,delegate:null,state:1,isNative:null,delegatedAmount:0n,closeAuthority:null}));
 const snapshot={commitment:'confirmed' as const,contextSlot:43,genesisHash:pins.expectedGenesisHash,abiSha256:pins.abiSha256,deploymentSlot:7n,program:row(program,loader,programBytes,true),programData:row(programData,loader,programDataBytes),config:row(config,program,configBytes),mint:row(pins.mintAddress,TOKEN_PROGRAM_ADDRESS,mintBytes),referralVault:row(referralVault,TOKEN_PROGRAM_ADDRESS,tokenBytes)};
 const quoteAccounts=await sdk.admitDevnetQuoteAccounts(profile,snapshot);
 const request=await requestFixture();request.rentAccounts=request.rentAccounts.map((target,index)=>({...target,address:key(10+index)}));
 return {profile,pins,snapshot,quoteAccounts,request,binding:{profile,quoteAccounts}};
}
type DebitBankFixture=Awaited<ReturnType<typeof devnetDebitBankFixture>>;
const bankAccount=(row:DebitBankFixture['snapshot']['program'])=>`{"owner":${JSON.stringify(row.owner)},"data":[${JSON.stringify(encodeBase64(row.data))},"base64"],"executable":${row.executable},"lamports":${row.lamports},"rentEpoch":0,"space":${row.space}}`;
function confirmedDebitReplies(f:DebitBankFixture,overrides:Partial<Record<string,string>>={},onCall?:(call:Call,number:number)=>void){
 let number=0;
 return controlled(call=>{
  const rows=[f.snapshot.program,f.snapshot.programData,f.snapshot.config,f.snapshot.mint,f.snapshot.referralVault];
  const values={getGenesisHash:JSON.stringify(f.profile.expectedGenesisHash),getFeeForMessage:'{"context":{"slot":45},"value":5000}',getMultipleAccounts:`{"context":{"slot":46},"value":[${rows.map(bankAccount).join(',')},${account()},null,${account('4000')}]}`,...overrides};
  const value=call.payload.method==='getMinimumBalanceForRentExemption'?(call.payload.params[0]===319?'10000':'20000'):values[call.payload.method as keyof typeof values]!;
  assert.ok(value);onCall?.(call,++number);return result(call,value);
 },DEVNET_ENDPOINT);
}
const boundDebits=implementation.getMandatoryDebits as unknown as (rpc:unknown,input:unknown,options:unknown,binding?:unknown)=>Promise<implementation.NativeDebitProof>;
test('confirmed_devnet_debit_bank_controls',async t=>{
 await t.test('full_bank_binds_quote_originals_and_keeps_old_native_result',async()=>{
  const f=await devnetDebitBankFixture(),port=confirmedDebitReplies(f),rpc=implementation.createDevnetRpc(f.profile,{fetch:port.fetch});
  const proof=await boundDebits(rpc,f.request,{quoteCommitment:'confirmed'},f.binding);
  const fee=port.calls.find(c=>c.payload.method==='getFeeForMessage')!,banks=port.calls.filter(c=>c.payload.method==='getMultipleAccounts');
  assert.equal(banks.length,1);assert.deepEqual(banks[0]!.payload.params,[[f.snapshot.program.address,f.snapshot.programData.address,f.snapshot.config.address,f.snapshot.mint.address,f.snapshot.referralVault.address,f.request.payer,...f.request.rentAccounts.map(x=>x.address)],{commitment:'confirmed',encoding:'base64',minContextSlot:45}]);
  assert.deepEqual(fee.payload.params,[f.request.messageBase64,{commitment:'confirmed',minContextSlot:43}]);
  assert.deepEqual(proof,{messageSha256:f.request.messageSha256,payer:f.request.payer,genesis:f.request.genesis,fee:{contextSlot:45n,value:5000n},accounts:{contextSlot:46n,payerLamports:100000000n,rentAccounts:[{...f.request.rentAccounts[0],exists:false,owner:null,executable:false,dataLength:0,lamports:0n,rentMinimum:10000n},{...f.request.rentAccounts[1],exists:true,owner:SYSTEM,executable:false,dataLength:0,lamports:4000n,rentMinimum:20000n}]}});
  assert.ok(port.calls.filter(c=>c.payload.method==='getMinimumBalanceForRentExemption').every(c=>!c.body.includes('minContextSlot')));
 });
 await t.test('common_profile_address_cannot_alias_a_rent_target',async()=>{
  const f=await devnetDebitBankFixture();f.request.rentAccounts[0]!.address=f.snapshot.mint.address;
  const port=confirmedDebitReplies(f);await assert.rejects(()=>boundDebits(implementation.createDevnetRpc(f.profile,{fetch:port.fetch}),f.request,{quoteCommitment:'confirmed'},f.binding),/confirmed devnet bank duplicate address/);assert.equal(port.calls.length,0);
 });
 await t.test('original_profiles_refuse_before_input_options_getters_and_fetch',async()=>{
  const f=await devnetDebitBankFixture();let getters=0;
  const input=Object.defineProperty({},'messageBase64',{get(){getters++;throw Error('Input getter');},enumerable:true}),options=Object.defineProperty({},'quoteCommitment',{get(){getters++;throw Error('Options getter');},enumerable:true});
  const accessor=Object.defineProperty({},'mode',{get(){getters++;throw Error('Profile getter');}}),proxy=new Proxy(f.profile,{get(){getters++;throw Error('Profile proxy');},getPrototypeOf(){getters++;throw Error('Profile prototype');},ownKeys(){getters++;throw Error('Profile keys');}});
  const values=[undefined,null,{...f.profile},JSON.parse(JSON.stringify(f.profile)),accessor,proxy,sdk.admitLocalRehearsalProfile({...f.pins,rpcUrl:ENDPOINT})];
  for(const profile of values){const port=confirmedDebitReplies(f);await assert.rejects(()=>boundDebits(implementation.createDevnetRpc(f.profile,{fetch:port.fetch}),input,options,{profile,quoteAccounts:f.quoteAccounts}),/profile/i);assert.equal(port.calls.length,0);}
  assert.equal(getters,0);
 });
 await t.test('original_proofs_refuse_clone_proxy_finalized_and_cross_profile_before_getters',async()=>{
  const f=await devnetDebitBankFixture();let getters=0;
  const input=Object.defineProperty({},'messageBase64',{get(){getters++;throw Error('Input getter');},enumerable:true}),options=Object.defineProperty({},'quoteCommitment',{get(){getters++;throw Error('Options getter');},enumerable:true});
  const finalized=await sdk.admitDevnetAccounts(f.profile,{...f.snapshot,commitment:'finalized'}),proxy=new Proxy(f.quoteAccounts,{get(){getters++;throw Error('Proof proxy');}});
  const other=sdk.admitDevnetProfile(f.pins),otherProof=await sdk.admitDevnetQuoteAccounts(other,f.snapshot);
  const local=sdk.admitLocalRehearsalProfile({...f.pins,rpcUrl:ENDPOINT}),localSnapshot=structuredClone(f.snapshot);localSnapshot.deploymentSlot=0n;new DataView(localSnapshot.programData.data.buffer).setBigUint64(4,0n,true);
  const localProof=await sdk.admitLocalRehearsalQuoteAccounts(local,localSnapshot);
  for(const quoteAccounts of [undefined,null,{...f.quoteAccounts},proxy,finalized,otherProof,localProof]){const port=confirmedDebitReplies(f);await assert.rejects(()=>boundDebits(implementation.createDevnetRpc(f.profile,{fetch:port.fetch}),input,options,{profile:f.profile,quoteAccounts}),/quote account admission refused/i);assert.equal(port.calls.length,0);}
  assert.equal(getters,0);
 });
 await t.test('binding_data_properties_and_confirmed_mode_are_closed',async()=>{
  const f=await devnetDebitBankFixture();let getters=0;const accessor=Object.defineProperty({profile:f.profile},'quoteAccounts',{get(){getters++;throw Error('Binding getter');},enumerable:true});
  for(const binding of [null,accessor,{...f.binding,extra:true},Object.create(f.binding)]){const port=confirmedDebitReplies(f);await assert.rejects(()=>boundDebits(implementation.createDevnetRpc(f.profile,{fetch:port.fetch}),f.request,{quoteCommitment:'confirmed'},binding));assert.equal(port.calls.length,0);}
  const port=confirmedDebitReplies(f);await assert.rejects(()=>boundDebits(implementation.createDevnetRpc(f.profile,{fetch:port.fetch}),f.request,{},f.binding));assert.equal(port.calls.length,0);assert.equal(getters,0);
 });
 await t.test('configured_rpc_profile_and_request_genesis_are_exact',async()=>{
  const f=await devnetDebitBankFixture(),other=sdk.admitDevnetProfile(f.pins);
  for(const rpc of [implementation.createLoopbackRpc(ENDPOINT,{fetch:debitReplies().fetch}),implementation.createDevnetRpc(other,{fetch:confirmedDebitReplies(f).fetch})])await assert.rejects(()=>boundDebits(rpc,f.request,{quoteCommitment:'confirmed'},f.binding),/configured devnet RPC profile/);
  const port=confirmedDebitReplies(f);await assert.rejects(()=>boundDebits(implementation.createDevnetRpc(f.profile,{fetch:port.fetch}),{...f.request,genesis:key(4)},{quoteCommitment:'confirmed'},f.binding),/native genesis binding/);assert.equal(port.calls.length,0);
 });
 await t.test('floor_joins_request_original_quote_and_observed_fee',async()=>{
  const f=await devnetDebitBankFixture(),port=confirmedDebitReplies(f,{getFeeForMessage:'{"context":{"slot":60},"value":5000}',getMultipleAccounts:confirmedBankBody(f,61)});
  const proof=await boundDebits(implementation.createDevnetRpc(f.profile,{fetch:port.fetch}),{...f.request,minContextSlot:55n},{quoteCommitment:'confirmed'},f.binding);
  assert.equal((port.calls.find(c=>c.payload.method==='getFeeForMessage')!.payload.params[1] as any).minContextSlot,55);assert.equal((port.calls.find(c=>c.payload.method==='getMultipleAccounts')!.payload.params[1] as any).minContextSlot,60);assert.equal(proof.accounts.contextSlot,61n);
 });
 await t.test('stale_fee_bank_and_unsafe_common_context_refuse',async()=>{
  const f=await devnetDebitBankFixture();
  for(const overrides of [{getFeeForMessage:'{"context":{"slot":42},"value":5000}'},{getMultipleAccounts:confirmedBankBody(f,44)},{getMultipleAccounts:confirmedBankBody(f,MAX)}]){const port=confirmedDebitReplies(f,overrides);await assert.rejects(()=>boundDebits(implementation.createDevnetRpc(f.profile,{fetch:port.fetch}),f.request,{quoteCommitment:'confirmed'},f.binding));assert.ok(!port.calls.some(c=>c.payload.method==='getMinimumBalanceForRentExemption'));}
 });
 await t.test('common_batch_count_order_size_and_null_are_load_bearing',async()=>{
  const f=await devnetDebitBankFixture(),base=JSON.parse(confirmedBankBody(f,46));
  const bodies=[{...base,value:base.value.slice(1)},{...base,value:[...base.value,null]},{...base,value:[base.value[1],base.value[0],...base.value.slice(2)]},{...base,value:[null,...base.value.slice(1)]}];
  const badSize=structuredClone(base);badSize.value[1].space++;bodies.push(badSize);
  for(const body of bodies){const port=confirmedDebitReplies(f,{getMultipleAccounts:JSON.stringify(body)});await assert.rejects(()=>boundDebits(implementation.createDevnetRpc(f.profile,{fetch:port.fetch}),f.request,{quoteCommitment:'confirmed'},f.binding));assert.ok(!port.calls.some(c=>c.payload.method==='getMinimumBalanceForRentExemption'));}
 });
 await t.test('fresh_valid_config_and_inactive_mint_bytes_still_bind_original_quote',async()=>{
  for(const target of ['config','mint'] as const){const f=await devnetDebitBankFixture();if(target==='config'){const config=getConfigDecoder().decode(f.snapshot.config.data);f.snapshot.config.data=new Uint8Array(getConfigEncoder().encode({...config,seq:2n}));}else f.snapshot.mint.data[4]=7;
   await sdk.admitDevnetQuoteAccounts(f.profile,{...f.snapshot,contextSlot:46});
   const port=confirmedDebitReplies(f);await assert.rejects(()=>boundDebits(implementation.createDevnetRpc(f.profile,{fetch:port.fetch}),f.request,{quoteCommitment:'confirmed'},f.binding),/quote account admission refused/i);assert.ok(!port.calls.some(c=>c.payload.method==='getMinimumBalanceForRentExemption'));
  }
 });
 await t.test('fresh_program_elf_roles_mint_and_referral_owner_are_revalidated',async()=>{
  for(const target of ['program','programData','config','mint','referralVault'] as const){const f=await devnetDebitBankFixture();if(target==='program')f.snapshot.program.owner=address(SYSTEM);else if(target==='programData')f.snapshot.programData.data[f.snapshot.programData.data.length-1]=f.snapshot.programData.data[f.snapshot.programData.data.length-1]!^1;else if(target==='config'){const config=getConfigDecoder().decode(f.snapshot.config.data);f.snapshot.config.data=new Uint8Array(getConfigEncoder().encode({...config,admin:key(12)}));}else if(target==='mint')f.snapshot.mint.data[44]=9;else f.snapshot.referralVault.owner=address(SYSTEM);
   const port=confirmedDebitReplies(f);await assert.rejects(()=>boundDebits(implementation.createDevnetRpc(f.profile,{fetch:port.fetch}),f.request,{quoteCommitment:'confirmed'},f.binding));assert.ok(!port.calls.some(c=>c.payload.method==='getMinimumBalanceForRentExemption'));
  }
 });
 await t.test('binding_epoch_rechecks_after_each_native_await_without_genesis_notification',async()=>{
  for(const stop of [1,2,3,4,5,6]){const f=await devnetDebitBankFixture();let notifications=0;const port=confirmedDebitReplies(f,{},(_call,n)=>{if(n===stop)f.binding.quoteAccounts={...f.quoteAccounts};});
   await assert.rejects(()=>boundDebits(implementation.createDevnetRpc(f.profile,{fetch:port.fetch}),f.request,{quoteCommitment:'confirmed',onGenesisUnavailable:()=>{notifications++;}},f.binding),/binding epoch changed/);assert.equal(port.calls.length,stop);assert.equal(notifications,0);
  }
 });
 await t.test('local_default_and_unbound_confirmed_requests_and_results_remain_unchanged',async()=>{
  const request=await requestFixture(),a=debitReplies(),b=debitReplies();const x=await boundDebits(implementation.createLoopbackRpc(ENDPOINT,{fetch:a.fetch}),request,{}),y=await boundDebits(implementation.createLoopbackRpc(ENDPOINT,{fetch:b.fetch}),request,{quoteCommitment:'confirmed'});
  assert.deepEqual(x,y);assert.deepEqual(a.calls.map(c=>c.payload.params),[[ ],[request.messageBase64,{minContextSlot:40}],[[request.payer,...request.rentAccounts.map(r=>r.address)],{encoding:'base64',minContextSlot:45}],[319],[147],[ ]]);assert.equal(b.calls.filter(c=>c.body.includes('"commitment":"confirmed"')).length,4);
 });
});
function confirmedBankBody(f:DebitBankFixture,slot:number|bigint){return `{"context":{"slot":${slot}},"value":[${[f.snapshot.program,f.snapshot.programData,f.snapshot.config,f.snapshot.mint,f.snapshot.referralVault].map(bankAccount).join(',')},${account()},null,${account('4000')}]}`;}
