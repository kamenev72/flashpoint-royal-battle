import React from 'react';
import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {getWallets} from '@wallet-standard/app';
import type {Wallet,WalletAccount} from '@wallet-standard/base';
import {address,blockhash,signatureBytes,getAddressDecoder,getAddressEncoder,getBase58Decoder,getProgramDerivedAddress,getCompiledTransactionMessageDecoder,getCompiledTransactionMessageEncoder,getTransactionDecoder,getTransactionEncoder,type ReadonlyUint8Array} from '@solana/kit';
import * as sdk from '@flashpoint/client';
import {App,type AcceptedMarketContext} from '../src/app';
import {capturePublicBootstrap,readPublicBootstrap,loadProductionHost,ProductionHost} from '../src/runtime/production-host';
import projectionJson from '../../../clients/ts/tests/fixtures/market-projection.json';
import vectors from '../../../clients/ts/tests/fixtures/abi-vectors.json';
import lifecycleCorpus from '../../../clients/ts/tests/fixtures/fp005-lifecycle-messages.json';

// This is the installed browser WalletStandard owner, not a fake wallet client.
vi.mock('@solana/kit-plugin-wallet',async()=>vi.importActual('../../../node_modules/@solana/kit-plugin-wallet/dist/index.browser.mjs'));
const cleanups:(()=>void)[]=[];
const key=(n:number)=>getAddressDecoder().decode(new Uint8Array(32).fill(n));
const LOADER=address('BPFLoaderUpgradeab1e11111111111111111111111'),SYSTEM=address('11111111111111111111111111111111');
const CLOCK=address('SysvarC1ock11111111111111111111111111111111'),SYSVAR=address('Sysvar1111111111111111111111111111111111111');
const ORIGIN='http://127.0.0.1:4199';
// The mounted ProductionHost flows sign in with WebCrypto Ed25519 and render the whole App; in a
// parallel full run one of their steps can take longer than Testing Library's 1 s default.
const MOUNTED={timeout:10_000};
const rawJSON=(JSON as unknown as {rawJSON:(value:string)=>unknown}).rawJSON;
const json=(value:unknown)=>JSON.stringify(value,(_,v)=>typeof v==='bigint'?rawJSON(v.toString()):v);
const response=(value:unknown)=>new Response(json(value),{headers:{'content-type':'application/json'}});
beforeEach(()=>{vi.stubGlobal('crypto',webcrypto);history.replaceState(null,'','/');});
afterEach(()=>{cleanup();for(const dispose of cleanups.splice(0).reverse())dispose();vi.restoreAllMocks();vi.unstubAllGlobals();});

/** Synthetic IDB events preserve the production adapter's actual transactions/CAS. */
function idbFixture(){
 const rows=new Map<string,unknown>(),transactions:any[]=[];let opens=0,closed=false,holdOpen=false,completeOpen:(()=>void)|null=null;
 const db:any={objectStoreNames:{contains:()=>true},close(){closed=true;},transaction(_name:string,mode:string,options:unknown){
  const tx:any={mode,options,durability:mode==='readwrite'?'strict':'default',error:null,pending:new Map(rows),aborted:false,abort(){tx.aborted=true;tx.onabort?.();},objectStore(){return {
   getAll(){return request(()=>[...tx.pending.values()]);},get(id:string){return request(()=>tx.pending.get(id));},put(row:any){return request(()=>{tx.pending.set(row.id,structuredClone(row));return row.id;});}
  };}};
  function request(work:()=>unknown){const r:any={};queueMicrotask(()=>{try{r.result=work();r.onsuccess?.();}catch(e){r.error=e;r.onerror?.();}});return r;}
  transactions.push(tx);setTimeout(()=>{if(tx.aborted)return;if(mode==='readwrite'){rows.clear();for(const [id,row] of tx.pending)rows.set(id,row);}tx.oncomplete?.();},0);return tx;
 }};
 const factory={open(){opens++;const r:any={};queueMicrotask(()=>{r.result=db;const complete=()=>r.onsuccess?.();if(holdOpen)completeOpen=complete;else complete();});return r;}} as unknown as IDBFactory;
 return {rows,transactions,factory,opens:()=>opens,closed:()=>closed,holdOpen:()=>{holdOpen=true;},releaseOpen:()=>{holdOpen=false;const complete=completeOpen;completeOpen=null;complete?.();}};
}

/** Real decoders see synthetic public account bytes through only the fetch port. */
async function fixture(buyer=key(4),mode:'local-rehearsal'|'devnet'='local-rehearsal',operatorRoles=false,tokenAccountOverride?:string){
 // A devnet profile pins the real devnet genesis: wallets are admitted as `solana:devnet` only for it.
 const program=sdk.FLASHPOINT_MARKET_PROGRAM_ADDRESS,genesis=(mode==='devnet'?sdk.DEVNET_GENESIS_HASH:key(6)) as ReturnType<typeof key>,mint=key(3);
 const [[config,configBump],[referralVault,referralVaultBump],[programData]]=await Promise.all([sdk.findConfigPda(),sdk.findReferralVaultPda(),getProgramDerivedAddress({programAddress:LOADER,seeds:[getAddressEncoder().encode(program)]})]);
 const elf=new Uint8Array(64);elf.set([0x7f,69,76,70,2,1,1]);elf[63]=11;
 const profile:sdk.LocalRehearsalProfileInput={schemaVersion:1,rpcUrl:mode==='devnet'?sdk.DEVNET_RPC_URL:'http://127.0.0.1:8899',expectedGenesisHash:genesis,programAddress:program,configAddress:config,mintAddress:mint,elfSha256:await sdk.hashBytes(elf),elfByteLength:elf.length,abiSha256:'ab'.repeat(32),roles:{admin:key(11),creatorAuthority:key(operatorRoles?11:12),resolverAuthority:key(operatorRoles?11:13),pauserAuthority:key(operatorRoles?11:14)},treasuryDestination:key(15),referralVault,upgradeAuthority:mode==='devnet'?key(16):null};
 const bootstrap={...(mode==='devnet'?{schema_version:2,mode:'devnet' as const}:{schema_version:1}),profile,api_endpoint:'http://127.0.0.1:4198',native_profile_digest:'aa'.repeat(32),run_selection:{run_id:'1',match_id:'eng-arg-2026',source_digest:'bb'.repeat(32)}};
 type Row={owner:string;executable:boolean;lamports:bigint;rentEpoch:bigint;data:[string,'base64'];space:bigint};
 const rows=new Map<string,Row>(),calls:{url:string;init:RequestInit|undefined;method:string|null;params:any[]}[]=[];
 const put=(a:string,owner:string,data:Uint8Array|sdk.WireAccount['data'],executable=false,lamports=1n)=>rows.set(a,{owner,executable,lamports,rentEpoch:sdk.U64_MAX,data:[sdk.encodeBase64(new Uint8Array(data)),'base64'],space:BigInt(data.length)});
 const prog=new Uint8Array(36);new DataView(prog.buffer).setUint32(0,2,true);prog.set(getAddressEncoder().encode(programData),4);put(program,LOADER,prog,true);
 const pd=new Uint8Array(109);new DataView(pd.buffer).setUint32(0,3,true);pd.set(elf,45);if(mode==='devnet'){new DataView(pd.buffer).setBigUint64(4,7n,true);pd[12]=1;pd.set(getAddressEncoder().encode(key(16)),13);}put(programData,LOADER,pd);
 put(config,program,sdk.getConfigEncoder().encode({version:1,bump:configBump,admin:address(profile.roles.admin),creatorAuthority:address(profile.roles.creatorAuthority),resolverAuthority:address(profile.roles.resolverAuthority),pauserAuthority:address(profile.roles.pauserAuthority),treasuryDestination:address(profile.treasuryDestination),usdcMint:mint,referralVault,referralVaultBump,seq:2n,koraPaymentDestination:SYSTEM,maxNetworkFeeMicro:0n,reserved:new Uint8Array(128)}));
 put(mint,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getMintCodec().encode({mintAuthority:null,supply:1_000_000_000n,decimals:6,isInitialized:true,freezeAuthority:null}));
 const token=(owner:string)=>({mint,owner:address(owner),amount:500_000_000n,delegate:null,state:1,isNative:null,delegatedAmount:0n,closeAuthority:null});
 put(referralVault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(config)));
 const clock=new Uint8Array(40),view=new DataView(clock.buffer);view.setBigUint64(0,90n,true);view.setBigInt64(32,1000n,true);put(CLOCK,SYSVAR,clock);
 const row=projectionJson.markets[1]!;
 const nativeTerms=structuredClone({market_id:row.market_id,question_key:row.question_key,terms_hash:row.terms_hash,original_terms:row.original_terms}) as sdk.NativeTermsInput,terms=await sdk.verifyNativeTerms(nativeTerms,{mode:'direct'});
 const [market,bump]=await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('market'),Uint8Array.from(nativeTerms.market_id.match(/../g)!,b=>parseInt(b,16))]});
 const [vault,vaultBump]=await sdk.findVaultPda({market});
 const [position,positionBump]=await sdk.findPositionPda({market,buyer},{programAddress:program});
 const [buyerToken]=tokenAccountOverride===undefined
  ?await sdk.findAssociatedTokenPda({mint,owner:buyer,tokenProgram:sdk.TOKEN_PROGRAM_ADDRESS})
  :[address(tokenAccountOverride)];
 if(tokenAccountOverride!==undefined)Object.assign(bootstrap,{token_account:buyerToken});
 const [ledger,ledgerBump]=await sdk.findReferrerLedgerPda({referrer:buyer});
 const original=sdk.getMarketDecoder().decode(new Uint8Array(Buffer.from(vectors.vectors.find(v=>v.category==='account'&&v.name==='Market')!.hex,'hex')));
 const hex=(s:string)=>Uint8Array.from(s.match(/../g)!,b=>parseInt(b,16));
 put(market,program,sdk.getMarketEncoder().encode({...original,version:1,bump,vaultBump,marketId:hex(nativeTerms.market_id),termsHash:hex(nativeTerms.terms_hash),k:2,sourceId:7,fixtureId:91n,status:0,epoch:4,admissionDeadlineSlot:100n}));
 put(vault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(market)));
 const run:sdk.DemoRunState={schema_version:1,label:'reconstruction',...bootstrap.run_selection,fixture_id:'91',profile_digest:bootstrap.native_profile_digest,genesis,program,operator_wallet:profile.roles.admin,consent_version:1,start_ms:'1000',cursor:'4',context_slot:'90',config_seq:'2',projection_digest:'cc'.repeat(32),intents:[]};
 const source:sdk.DemoSourceObservation={schema_version:1,quote_commitment:'confirmed',mode,label:'reconstruction',run_id:'1',fixture_id:'91',cursor:'4',context_slot:'90',config_seq:'2',native_unix_ms:'1000000',source_anchor_unix_ms:'999000',admission_deadline_slot:'100',market_epoch:'4',profile_digest:run.profile_digest,source_digest:run.source_digest,projection_digest:run.projection_digest!,market_id:terms.marketId,terms_hash:terms.termsHash,genesis,program,rpc_endpoint:mode==='devnet'?profile.rpcUrl:sdk.localhostRpc(profile.rpcUrl),source_id:'7',market_status:'OPEN',source_healthy:true,purchase_source_eligible:true,planner_reason:'ready'};
 const buyPreparation:sdk.PublicUserPreparation={schema:'fp005.public-user-preparation/v1',id:'dd'.repeat(32),kind:'buy',run_id:'1',market_id:terms.marketId,market_pda:market,wallet:buyer,program,genesis,profile_digest:run.profile_digest,source_digest:run.source_digest,terms_hash:terms.termsHash,market_epoch:'4',config_seq:'2',minimum_context_slot:'90',blockhash:key(9),last_valid_block_height:'200',intent_id:'ee'.repeat(16),version:'legacy',gross_micro:'41',outcome:'0',tolerance_bps:'200',referrer:null};
 const originalRows=structuredClone(rows),authToken='AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8',sessionBinding=await sdk.hashBytes(new TextEncoder().encode(authToken));
 let failProof=false,rpcFailure=false,sourceWait:Promise<void>|null=null,bankWait:Promise<void>|null=null,verifyWait:Promise<void>|null=null,bundleWait:Promise<void>|null=null,bundleUnavailable=false;
 let slot=90n,claimMinimumSlot:bigint|null=null,preparation:sdk.DemoLifecyclePreparation|null=null,prepareUnavailable=false,existingBuy=false;
 let genesisReads=0,genesisFault:{at:number;fault:'mismatch'|'rpc'}|null=null,feeFailure=false;
 const fetcher:typeof fetch=async(url,init)=>{
  const u=String(url),body=init?.body?JSON.parse(String(init.body)):null;calls.push({url:u,init,method:body?.method??null,params:body?.params??[]});
  if(u===ORIGIN+'/fp005-public-config.json')return response(bootstrap);
  if(u===bootstrap.api_endpoint+'/v1/demo/runs/1')return response(run);
  if(u.includes('/buy-quote/')){if(bundleWait)await bundleWait;return bundleUnavailable?new Response('',{status:503}):response({schema_version:1,run,source,preparation:buyPreparation});}
  if(u.includes('/claim-quote/'))return response({schema_version:1,run,preparation:{...buyPreparation,id:'ff'.repeat(32),kind:'claim',minimum_context_slot:String(claimMinimumSlot??slot),gross_micro:null,outcome:null,tolerance_bps:null,referrer:null}});
  if(u.includes('/user-preparation/claim/'))return response({...buyPreparation,id:'ff'.repeat(32),kind:'claim',minimum_context_slot:String(slot),gross_micro:null,outcome:null,tolerance_bps:null,referrer:null});
   if(u.endsWith('/prepare'))return prepareUnavailable?new Response('',{status:503}):response(preparation);
   if(u.includes('/intents/')&&preparation)return response({schema_version:1,label:'reconstruction',preparation,signature:null,wire_sha256:null,transport:'Planned',attempted:false,accounts_satisfied:false,observation_context_slot:String(slot),persisted_source_eligible:true});
  if(u.endsWith('/current-source')){if(sourceWait)await sourceWait;return response(source);}
  if(u.endsWith('/v1/demo/catalog'))return response({schema_version:1,items:[]});
  if(u.endsWith('/v1/markets'))return response(projectionJson);
  if(u.endsWith('/v1/auth/challenge')){
   const issued=BigInt(Math.floor(Date.now()/1000)),expires=issued+300n,nonce='ab'.repeat(32),wallet=body.wallet;
   const message=`Flashpoint local wallet authentication v1\nDomain: 127.0.0.1:4199\nAudience: flashpoint-local-wallet-auth-v1\nOrigin: ${ORIGIN}\nGenesis: ${genesis}\nProgram: ${program}\nWallet: ${wallet}\nNonce: ${nonce}\nIssued-At: ${issued}\nExpires-At: ${expires}\nResources: profile privacy x\nThis signature authorizes local profile access, not spending or withdrawal.\n`;
   return response({schema_version:1,challenge_id:nonce,wallet,domain:'127.0.0.1:4199',audience:'flashpoint-local-wallet-auth-v1',origin:ORIGIN,genesis,program,issued_at:String(issued),expires_at:String(expires),resources:['profile','privacy','x'],message});
  }
  if(u.endsWith('/v1/auth/verify')){
   const grant={schema_version:1,token:authToken,wallet:body.account,session_binding:sessionBinding,session_version:'1',expires_at:String(BigInt(Math.floor(Date.now()/1000))+3600n),resources:['profile','privacy','x']};
   if(verifyWait)await verifyWait;return response(grant);
  }
  if(u.endsWith('/v1/auth/logout'))return response({schema_version:1,logged_out:true});
  if(u===(mode==='devnet'?profile.rpcUrl:sdk.localhostRpc(profile.rpcUrl))){
   let result:unknown;if(body.method==='getGenesisHash'){
    genesisReads++;if(genesisFault?.at===genesisReads&&genesisFault.fault==='rpc')throw Error('Synthetic genesis RPC refusal');
    result=failProof||genesisFault?.at===genesisReads?key(99):genesis;
   }
   else if(body.method==='getMultipleAccounts'){
    if(rpcFailure)throw Error('Synthetic bank RPC unavailable');
    result=structuredClone({context:{slot},value:body.params[0].map((a:string)=>rows.get(a)??null)});
    const wait=bankWait;bankWait=null;if(wait)await wait;
   }
   else if(body.method==='getLatestBlockhash')result={context:{slot},value:{blockhash:key(9),lastValidBlockHeight:200n}};
   else if(body.method==='getBlockHeight')result=100n;
   else if(body.method==='getSlot')result=slot;
   else if(body.method==='isBlockhashValid')result={context:{slot},value:true};
   else if(body.method==='getFeeForMessage'){if(feeFailure)throw Error('Synthetic fee RPC refusal');result={context:{slot},value:5000n};}
   else if(body.method==='getSignatureStatuses')result={context:{slot},value:[null]};
   else if(body.method==='getTransaction')result=null;
   else if(body.method==='simulateTransaction'){
    if(!existingBuy)result={context:{slot},value:{err:{InstructionError:[0,'Custom']},accounts:[],innerInstructions:[]}};
    else {
     const keys=body.params[1].accounts.addresses as string[];
     if(keys.length!==4||keys[0]!==market||keys[1]!==position||keys[2]!==buyerToken||keys[3]!==vault)throw Error('Unexpected existing-position simulation accounts');
     const preMarket=sdk.getMarketDecoder().decode(sdk.decodeBase64(rows.get(market)!.data[0]));
     const prePosition=sdk.getPositionDecoder().decode(sdk.decodeBase64(rows.get(position)!.data[0]));
     const preBuyer=sdk.getTokenCodec().decode(sdk.decodeBase64(rows.get(buyerToken)!.data[0]));
     const preVault=sdk.getTokenCodec().decode(sdk.decodeBase64(rows.get(vault)!.data[0]));
     if(preMarket.status===2||preMarket.status===3){
      const payout=prePosition.grossPaid;
      const encoded=(data:ReadonlyUint8Array)=>[sdk.encodeBase64(new Uint8Array(data)),'base64'] as [string,'base64'];
      result={context:{slot},value:{err:null,innerInstructions:[],accounts:[
       {owner:program,data:encoded(sdk.getMarketEncoder().encode({...preMarket,eventSeq:preMarket.eventSeq+1n,...(preMarket.status===2?{paidWinnings:preMarket.paidWinnings+payout}:{paidRefunds:preMarket.paidRefunds+payout})}))},
       {owner:program,data:encoded(sdk.getPositionEncoder().encode({...prePosition,settled:true}))},
       {owner:sdk.TOKEN_PROGRAM_ADDRESS,data:encoded(sdk.getTokenCodec().encode({...preBuyer,amount:preBuyer.amount+payout}))},
       {owner:sdk.TOKEN_PROGRAM_ADDRESS,data:encoded(sdk.getTokenCodec().encode({...preVault,amount:preVault.amount-payout}))}
      ]}};
     }else{
     const gross=10_000_000n,fee=100_000n,net=gross-fee,shares=1n<<64n,postP=preMarket.outcomes[0]!.p+1n;
     const [eventAuthority]=await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('__event_authority')]});
     const event=sdk.getBoughtEventEncoder().encode({envelope:{schemaVersion:1,market,eventSeq:preMarket.eventSeq+1n,slot,unixTs:1000n},authority:buyer,outcome:0,gross,fee,net,shares,cashback:0n,referrer:null,referralAmount:0n,epoch:preMarket.epoch,clientIntentId:new Uint8Array(16).fill(0xee),postR:preMarket.reserveR+net,postS:preMarket.outcomes[0]!.s+shares,postP});
     const encoded=(data:ReadonlyUint8Array)=>[sdk.encodeBase64(new Uint8Array(data)),'base64'] as [string,'base64'];
     result={context:{slot},value:{err:null,innerInstructions:[{index:0,instructions:[{programId:program,accounts:[eventAuthority],data:getBase58Decoder().decode(event),stackHeight:2}]}],accounts:[
      {owner:program,data:encoded(sdk.getMarketEncoder().encode({...preMarket,reserveR:preMarket.reserveR+net,feeLocked:preMarket.feeLocked+fee,totalGross:preMarket.totalGross+gross,buyCount:preMarket.buyCount+1n,eventSeq:preMarket.eventSeq+1n,outcomes:preMarket.outcomes.map((outcome,i)=>i===0?{r:outcome.r+net,s:outcome.s+shares,p:postP}:outcome)}))},
      {owner:program,data:encoded(sdk.getPositionEncoder().encode({...prePosition,shares:prePosition.shares.map((amount,i)=>i===0?amount+shares:amount),grossPaid:prePosition.grossPaid+gross,buyCount:prePosition.buyCount+1}))},
      {owner:sdk.TOKEN_PROGRAM_ADDRESS,data:encoded(sdk.getTokenCodec().encode({...preBuyer,amount:preBuyer.amount-gross}))},
      {owner:sdk.TOKEN_PROGRAM_ADDRESS,data:encoded(sdk.getTokenCodec().encode({...preVault,amount:preVault.amount+gross}))}
     ]}};
     }
    }
   }
   else throw Error('Unexpected synthetic RPC '+body.method);
   return response({jsonrpc:'2.0',id:body.id,result});
  }
  throw Error('Unexpected synthetic URL '+u);
 };
 const idb=idbFixture();
 return {bootstrap,profile,genesis,buyer,rows,put,programData,config,mint,market,position,buyerToken,calls,fetcher,idb,nativeTerms,terms,run,source,buyPreparation,ledger,setPreparation:(next:sdk.DemoLifecyclePreparation)=>{preparation=next;},refusePreparation:()=>{prepareUnavailable=true;},refuseBundle:()=>{bundleUnavailable=true;},holdBundle:(wait:Promise<void>)=>{bundleWait=wait;},fundBuyer:()=>{put(buyerToken,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(buyer)));},existingBuy:()=>{
  existingBuy=true;put(buyerToken,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(buyer)));
  put(buyer,SYSTEM,new Uint8Array(),false,1_000_000_000n);
  put(position,program,sdk.getPositionEncoder().encode({version:1,bump:positionBump,market,authority:buyer,rentRefundTo:buyer,shares:[1n,...Array<bigint>(7).fill(0n)],grossPaid:100n,cashbackAccrued:0n,buyCount:1,settled:false,reserved:new Uint8Array(64)}));
  Object.assign(buyPreparation,{gross_micro:'10000000',tolerance_bps:'1000'});
 },setSlot:(next:bigint)=>{slot=next;view.setBigUint64(0,next,true);put(CLOCK,SYSVAR,clock);},setClaimMinimumSlot:(next:bigint)=>{claimMinimumSlot=next;},addReferral:(balance:bigint)=>{
  put(buyerToken,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(buyer)));
  put(ledger,program,sdk.getReferrerLedgerEncoder().encode({version:1,bump:ledgerBump,referrer:buyer,rentRefundTo:buyer,balance,claimedTotal:0n,seq:1n,autoPolicy:new Uint8Array(96),reserved:new Uint8Array(32)}));
 },failProof:()=>{failProof=true;},holdSource:(wait:Promise<void>)=>{sourceWait=wait;},holdBank:(wait:Promise<void>)=>{bankWait=wait;},holdVerify:(wait:Promise<void>)=>{verifyWait=wait;},
 terminalMarket:(admissionDeadlineSlot=100n,status:2|3=3)=>{const row=rows.get(market)!;put(market,program,sdk.getMarketEncoder().encode({...sdk.getMarketDecoder().decode(sdk.decodeBase64(row.data[0])),status,admissionDeadlineSlot}));},
 breakProfile:(fault:string)=>{
  if(fault==='genesis')failProof=true;
  if(fault==='rpc')rpcFailure=true;
  if(fault==='elf'){const row=rows.get(programData)!,bytes=sdk.decodeBase64(row.data[0]);bytes[45]=0;put(programData,row.owner,bytes);}
  if(fault==='roles'){const row=rows.get(config)!;put(config,program,sdk.getConfigEncoder().encode({...sdk.getConfigDecoder().decode(sdk.decodeBase64(row.data[0])),admin:key(99)}));}
  if(fault==='supply')put(mint,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getMintCodec().encode({mintAuthority:null,supply:1_000_000_001n,decimals:6,isInitialized:true,freezeAuthority:null}));
  if(fault==='clock')put(CLOCK,SYSTEM,new Uint8Array(40));
 },debitGenesisFault:(read:number,fault:'mismatch'|'rpc')=>{genesisFault={at:genesisReads+read,fault};},feeFailure:()=>{feeFailure=true;},restoreProfile:()=>{failProof=false;rpcFailure=false;genesisFault=null;feeFailure=false;rows.clear();for(const [key,row] of originalRows)rows.set(key,structuredClone(row));}};
}
function registerWallet(genesis:string,buyer:string,signingKey?:CryptoKey,supportedVersions:readonly (0|'legacy')[]=[0,'legacy']){
 // Real devnet wallets (Phantom, Solflare) list the cluster name, not the genesis hash.
 const chain=(genesis===sdk.DEVNET_GENESIS_HASH?'solana:devnet':`solana:${genesis}`) as `solana:${string}`,changes=new Set<(value:any)=>void>();let accounts:readonly WalletAccount[]=[{address:buyer,publicKey:getAddressEncoder().encode(address(buyer)) as Uint8Array,chains:[chain],features:['solana:signMessage','solana:signTransaction']}];
 const originalAccounts=accounts;let discoveryReads=0;
 const connect=vi.fn(async()=>({accounts})),signMessage=vi.fn(async(...inputs:{message:Uint8Array}[])=>Promise.all(inputs.map(async input=>({signedMessage:new Uint8Array(input.message),signature:signingKey?new Uint8Array(await crypto.subtle.sign('Ed25519',signingKey,new Uint8Array(input.message))):new Uint8Array(64)})))),signTransaction=vi.fn(async(...inputs:{transaction:Uint8Array}[])=>Promise.all(inputs.map(async input=>{
  if(!signingKey)return {signedTransaction:new Uint8Array(input.transaction)};
  const transaction=getTransactionDecoder().decode(input.transaction),signature=new Uint8Array(await crypto.subtle.sign('Ed25519',signingKey,new Uint8Array(transaction.messageBytes)));
  return {signedTransaction:new Uint8Array(getTransactionEncoder().encode({...transaction,signatures:{[address(buyer)]:signatureBytes(signature)}}))};
 })));
 const wallet:Wallet={version:'1.0.0',name:'Production host RAM wallet',icon:'data:image/svg+xml;base64,PHN2Zy8+',chains:[chain],get accounts(){discoveryReads++;return accounts;},features:{'standard:connect':{version:'1.0.0',connect},'standard:disconnect':{version:'1.0.0',disconnect:async()=>{}},'standard:events':{version:'1.0.0',on:(_event:string,fn:(value:any)=>void)=>{changes.add(fn);return ()=>changes.delete(fn);}},'solana:signMessage':{version:'1.0.0',signMessage},'solana:signTransaction':{version:'1.0.0',supportedTransactionVersions:[...supportedVersions],signTransaction}}};
 const unregister=getWallets().register(wallet);cleanups.push(unregister);return {connect,signMessage,signTransaction,discoveryReads:()=>discoveryReads,change:()=>{accounts=[];for(const fn of changes)fn({accounts});},restore:()=>{accounts=originalAccounts;for(const fn of changes)fn({accounts});}};
}
async function connectHost(host:Awaited<ReturnType<typeof loadProductionHost>>){
 await host.walletClient.wallet.connect(host.walletClient.wallet.getState().wallets.find(w=>w.name==='Production host RAM wallet')!);
}

async function debitRequest(f:Awaited<ReturnType<typeof fixture>>){
 const message=new Uint8Array(getCompiledTransactionMessageEncoder().encode({version:'legacy',header:{numSignerAccounts:1,numReadonlySignerAccounts:0,numReadonlyNonSignerAccounts:1},staticAccounts:[address(f.buyer),address(f.profile.programAddress)],lifetimeToken:blockhash(f.genesis),instructions:[{programAddressIndex:1,accountIndices:[0],data:new Uint8Array([1])}]}));
 return {message,messageBase64:sdk.encodeBase64(message),messageSha256:await sdk.hashBytes(message),payer:f.buyer,genesis:f.genesis,minContextSlot:90n,rentAccounts:[]};
}
test.each([[1,'mismatch'],[2,'mismatch']] as const)('mandatory-debit received genesis read %s %s revokes auth and preserves genuine UNKNOWN',async(read,fault)=>{
 const keys=await crypto.subtle.generateKey({name:'Ed25519'},true,['sign','verify']),buyer=getAddressDecoder().decode(new Uint8Array(await crypto.subtle.exportKey('raw',keys.publicKey)));
 const f=await fixture(buyer),wallet=registerWallet(f.genesis,f.buyer,keys.privateKey),host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);await host.auth.login();
 const {message,...request}=await debitRequest(f),identity={payer:buyer,genesisHash:f.genesis,reviewFingerprint:'a'.repeat(64)};
 const prepared=await sdk.prepareOperation({...identity,transaction:{messageBytes:message as any,signatures:{[buyer]:null}},reviewedMessageBytes:message,requiredSigners:[buyer],programAddress:address(f.profile.programAddress),blockhash:f.genesis,lastValidBlockHeight:'200'});
 const signed=await sdk.signReviewedOperation(host.walletAccess.getWallet()!,prepared,identity),reservation=await host.journal.reserve({id:'retained-debit',scope:'test',...identity,messageSha256:prepared.messageSha256});
 const committed=await sdk.persistSignedOperation(host.journal,reservation.record.id,reservation.record.revision,signed),original=await host.journal.transition(committed.id,committed.revision,'UNKNOWN');
 f.debitGenesisFault(read,fault);await expect(host.chain.getMandatoryDebits(request)).rejects.toThrow();
 expect(host.auth.state().session).toBeNull();expect(host.walletAccess.getWallet()).toBeNull();expect(host.walletAccess.getAuthWallet()).toBeNull();expect(host.walletAccess.getVersion()).toBeNull();expect(host.lifecycle.read().review).toBeNull();expect(host.view().claims).toBeUndefined();
 expect(f.idb.closed()).toBe(false);expect(await host.journal.get(original.id)).toEqual(original);
 for(const runtime of [host.purchase,host.claim,host.lifecycle])expect(await runtime.list()).toEqual([original]);
 f.restoreProfile();await expect(host.chain.admitProfile()).resolves.toBeTruthy();wallet.change();wallet.restore();expect(host.walletAccess.getWallet()).toBeNull();
 await expect(host.auth.login()).rejects.toThrow('Local setup unavailable');await expect(host.purchase.getChain(f.terms)).rejects.toThrow('Local setup unavailable');
 const count=f.calls.length;await expect(host.lifecycle.startRun({...host.config.runSelection,request_id:'after-debit',expected_cursor:'0',consent_version:1})).rejects.toThrow();expect(f.calls).toHaveLength(count);
 await expect(host.chain.chainReads.getSignatureStatus(signed.signature,{searchTransactionHistory:true})).resolves.toBeNull();await expect(host.chain.chainReads.getTransaction!(signed.signature,{encoding:'base64',commitment:'finalized',maxSupportedTransactionVersion:0})).resolves.toBeNull();
 expect((await host.journal.get(original.id))?.packet).toBe(original.packet);expect(wallet.signTransaction).toHaveBeenCalledTimes(1);expect(f.calls.some(c=>c.method==='sendTransaction')).toBe(false);
});
test.each(['verify','bank'])('late valid %s completion cannot resurrect the host after debit genesis refusal',async pendingKind=>{
 const f=await fixture();registerWallet(f.genesis,f.buyer);const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);await host.auth.login();
 let release!:()=>void;const wait=new Promise<void>(resolve=>{release=resolve;});
 if(pendingKind==='verify')f.holdVerify(wait);else{host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});await waitFor(()=>expect(host.view().claims?.status).toBe('unavailable'));f.holdBank(wait);}
 const count=f.calls.filter(c=>pendingKind==='verify'?c.url.endsWith('/v1/auth/verify'):c.method==='getMultipleAccounts').length;
 const pending=pendingKind==='verify'?host.auth.login():host.purchase.getChain(f.terms),rejected=expect(pending).rejects.toThrow(pendingKind==='verify'?'Wallet auth refused':'Local setup unavailable');
 await waitFor(()=>expect(f.calls.filter(c=>pendingKind==='verify'?c.url.endsWith('/v1/auth/verify'):c.method==='getMultipleAccounts')).toHaveLength(count+1));
 const {message,...request}=await debitRequest(f);f.debitGenesisFault(1,'mismatch');await expect(host.chain.getMandatoryDebits(request)).rejects.toThrow();f.restoreProfile();release();await rejected;
 expect(host.auth.state().session).toBeNull();expect(host.walletAccess.getWallet()).toBeNull();
});
test.each([1,2])('mandatory-debit unreceived genesis read %s rejects only that read and preserves authenticated host access',async read=>{
 const f=await fixture();registerWallet(f.genesis,f.buyer);const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);const session=await host.auth.login(),wallet=host.walletAccess.getWallet(),{message,...request}=await debitRequest(f),generation=host.view().walletGeneration;
 f.debitGenesisFault(read,'rpc');await expect(host.chain.getMandatoryDebits(request)).rejects.toThrow();
 expect(host.auth.state().session).toBe(session);expect(host.walletAccess.getWallet()).toBe(wallet);expect(wallet).not.toBeNull();expect(host.walletAccess.getAuthWallet()).not.toBeNull();expect(host.view().walletGeneration).toBe(generation);
 f.restoreProfile();await expect(host.chain.getMandatoryDebits(request)).resolves.toMatchObject({fee:{value:5000n}});await expect(host.auth.access(async()=>true)).resolves.toBe(true);
});
test('mandatory-debit feature failures preserve authenticated host access',async()=>{
 const f=await fixture();registerWallet(f.genesis,f.buyer);const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);const session=await host.auth.login(),wallet=host.walletAccess.getWallet(),{message,...request}=await debitRequest(f),count=f.calls.length;
 await expect(host.chain.getMandatoryDebits({...request,genesis:key(99)})).rejects.toThrow();expect(f.calls).toHaveLength(count);expect(host.auth.state().session).toBe(session);
 f.feeFailure();await expect(host.chain.getMandatoryDebits(request)).rejects.toThrow();expect(host.auth.state().session).toBe(session);expect(host.walletAccess.getWallet()).toBe(wallet);await expect(host.auth.access(async()=>true)).resolves.toBe(true);
});

test.each([['bank',1],['genesis',1],['genesis',2]] as const)('unreceived base-profile %s read %s rejects only that read and preserves an authenticated host',async(kind,nth)=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer),host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 await connectHost(host);const session=await host.auth.login(),selected=host.walletAccess.getWallet();
 host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});await waitFor(()=>expect(host.view().claims?.status).toBe('unavailable'));
 const view=host.view();
 if(kind==='bank')f.breakProfile('rpc');else f.debitGenesisFault(nth,'rpc');
 await expect(host.purchase.getChain(f.terms)).rejects.toThrow();
 expect(host.auth.state().session).toBe(session);expect(host.walletAccess.getWallet()).toBe(selected);expect(selected).not.toBeNull();expect(host.walletAccess.getAuthWallet()).not.toBeNull();
 expect(host.view().walletGeneration).toBe(view.walletGeneration);expect(host.view().claims).toBe(view.claims);expect(host.lifecycle.read().review).toBeNull();
 f.restoreProfile();await expect(host.purchase.getChain(f.terms)).resolves.toMatchObject({genesis:f.genesis,contextSlot:90n});
 await expect(host.chain.admitProfile()).resolves.toBeTruthy();await expect(host.auth.access(async()=>true)).resolves.toBe(true);expect(wallet.signTransaction).not.toHaveBeenCalled();
 // A later received mismatch still revokes permanently.
 f.breakProfile('genesis');await expect(host.purchase.getChain(f.terms)).rejects.toThrow();
 expect(host.auth.state().session).toBeNull();expect(host.walletAccess.getWallet()).toBeNull();
 f.restoreProfile();await expect(host.purchase.getChain(f.terms)).rejects.toThrow('Local setup unavailable');await expect(host.auth.login()).rejects.toThrow('Local setup unavailable');
});
test.each(['elf','roles','supply','genesis','clock'])('detected base-profile %s refusal permanently revokes an authenticated host',async fault=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer),host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 await connectHost(host);const session=await host.auth.login();expect(host.auth.state().session).toBe(session);
 host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});await waitFor(()=>expect(host.view().claims?.status).toBe('unavailable'));
 const access=vi.fn(async()=>true);await expect(host.auth.access(access)).resolves.toBe(true);
 f.breakProfile(fault);await expect(host.chain.admitProfile()).rejects.toThrow();
 expect(host.auth.state().session).toBeNull();expect(host.view().claims).toBeUndefined();expect(host.lifecycle.read().review).toBeNull();
 expect(host.walletAccess.getWallet()).toBeNull();expect(host.walletAccess.getAuthWallet()).toBeNull();expect(host.walletAccess.getVersion()).toBeNull();
 access.mockClear();await expect(host.auth.access(access)).rejects.toThrow('Wallet auth refused');expect(access).not.toHaveBeenCalled();
 f.restoreProfile();await expect(host.chain.admitProfile()).resolves.toBeTruthy();wallet.change();wallet.restore();
 expect(host.walletAccess.getWallet()).toBeNull();await expect(host.auth.login()).rejects.toThrow('Local setup unavailable');
 host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});await expect(host.purchase.getChain(f.terms)).rejects.toThrow('Local setup unavailable');
 await expect(host.lifecycle.readRun(host.config.runSelection)).resolves.toEqual(f.run);
 const calls=f.calls.length;await expect(host.lifecycle.startRun({...host.config.runSelection,request_id:'after-refusal',expected_cursor:'0',consent_version:1})).rejects.toThrow();expect(f.calls).toHaveLength(calls);expect(f.idb.closed()).toBe(false);
});
test('late valid auth verification cannot resurrect a host after detected profile refusal',async()=>{
 const f=await fixture();registerWallet(f.genesis,f.buyer);const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);await host.auth.login();
 let release!:()=>void;f.holdVerify(new Promise<void>(resolve=>{release=resolve;}));const count=f.calls.filter(c=>c.url.endsWith('/v1/auth/verify')).length;
 const pending=host.auth.login(),rejected=expect(pending).rejects.toThrow('Wallet auth refused');
 await waitFor(()=>expect(f.calls.filter(c=>c.url.endsWith('/v1/auth/verify'))).toHaveLength(count+1));
 f.breakProfile('elf');await expect(host.chain.admitProfile()).rejects.toThrow();release();await rejected;
 f.restoreProfile();await new Promise(resolve=>setTimeout(resolve,0));expect(host.auth.state().session).toBeNull();expect(host.walletAccess.getAuthWallet()).toBeNull();
});
test('held valid bank response is fenced after a parallel profile refusal and after context replacement',async()=>{
 for(const reason of ['profile','context']){
  const f=await fixture(),host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
  host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});let release!:()=>void;f.holdBank(new Promise<void>(resolve=>{release=resolve;}));
  const count=f.calls.filter(c=>c.method==='getMultipleAccounts').length,pending=host.purchase.getChain(f.terms),rejected=expect(pending).rejects.toThrow('Local setup unavailable');
  await waitFor(()=>expect(f.calls.filter(c=>c.method==='getMultipleAccounts')).toHaveLength(count+1));
  if(reason==='profile'){f.breakProfile('elf');await expect(host.chain.admitProfile()).rejects.toThrow();f.restoreProfile();}
  else host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
  release();await rejected;
 }
});
test.each(['rule-0','rule-1','rule-1-valve','rule-1-waiting'] as const)('resolved %s winner readiness never marks a rule-1 winner without records ready',async kind=>{
 const f=await fixture();f.existingBuy();registerWallet(f.genesis,f.buyer);const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);
 const program=f.profile.programAddress,row=(a:string)=>sdk.decodeBase64(f.rows.get(a)!.data[0]),PASS=kind!=='rule-1-waiting';
 // Rule 1, resolved: the pass is final (or still open), the valve opens 30 days after the result.
 const reserved=kind==='rule-0'?new Uint8Array(128):sdk.encodeMarketBonus({rule:1,finalState:PASS?sdk.BONUS_FINAL_PASS:sdk.BONUS_FINAL_OPEN,openSecs:900,lastResumeTs:0n,resolvedTs:kind==='rule-1-valve'?1000n-sdk.BONUS_VALVE_SECS:900n,buyChain:new Uint8Array(32).fill(3),scalars:PASS?{tau:sdk.BONUS_ONE/5n,k:0n,lam:1n}:{tau:0n,k:0n,lam:0n}});
 f.put(f.market,program,sdk.getMarketEncoder().encode({...sdk.getMarketDecoder().decode(row(f.market)),status:2,winningOutcome:0,sWinner:10n,rFinal:1_000_000n,buyCount:1n,reserved}));
 f.put(f.position,program,sdk.getPositionEncoder().encode({...sdk.getPositionDecoder().decode(row(f.position)),reserved:kind==='rule-0'?new Uint8Array(64):sdk.encodePositionChain(new Uint8Array(32).fill(4))}));
 host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});await waitFor(()=>expect(['ready','unavailable','settled']).toContain(host.view().claims?.status));
 const claims=host.view().claims!;
 if(kind==='rule-0'){expect(claims.status).toBe('ready');expect(claims.bonus).toBeUndefined();return;}
 expect(claims.status).toBe('unavailable');
 expect(claims.reason).toBe(kind==='rule-1-waiting'?'Waiting for the bonus pass. Claims on this market open once the late-buyer bonus is final.':'Your buy records are not available yet, so this claim cannot be checked. Try again later.');
 expect(claims.bonus).toEqual(kind==='rule-1-valve'?{valve:true}:undefined);
 expect(f.calls.some(c=>c.method==='simulateTransaction'||c.method==='sendTransaction')).toBe(false);
});
test.each(['records','mismatch','unavailable','foreign-cursor'] as const)('resolved rule-1 winner is ready only with keeper records that match its position (%s)',async kind=>{
 const f=await fixture();f.existingBuy();registerWallet(f.genesis,f.buyer);
 const program=f.profile.programAddress,row=(a:string)=>sdk.decodeBase64(f.rows.get(a)!.data[0]),hex=(b:ReadonlyUint8Array)=>[...b].map(x=>x.toString(16).padStart(2,'0')).join('');
 // The position's one buy; `mismatch` serves a self-consistent answer for a different buy, which the on-chain chain refutes.
 const record={outcome:0,since:10,shares:1n,gross:100n},served=kind==='mismatch'?{...record,gross:99n}:record,chain=await sdk.bonusChainOf([record]),market=sdk.getMarketDecoder().decode(row(f.market));
 const route=`${f.bootstrap.api_endpoint}/v1/wallets/${f.buyer}/bonus-records/${f.market}`,answer=async()=>kind==='unavailable'?new Response('',{status:503}):response({version:'1',commitment:'finalized',as_of:'90',market:f.market,market_id:hex(market.marketId),wallet:f.buyer,buy_count:'1',position_chain:hex(await sdk.bonusChainOf([served])),records:[{outcome:String(served.outcome),since:String(served.since),shares:String(served.shares),gross:String(served.gross)}]});
 let reads=0;const fetcher:typeof fetch=async(url,init)=>String(url)===route?(reads++,answer()):f.fetcher(url,init);
 const host=await loadProductionHost(ORIGIN,{fetch:fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);
 // The valve is open: it is offered only when the records are missing or refuted, never for another refusal.
 const reserved=sdk.encodeMarketBonus({rule:1,finalState:sdk.BONUS_FINAL_PASS,openSecs:900,lastResumeTs:0n,resolvedTs:1000n-sdk.BONUS_VALVE_SECS,buyChain:chain,scalars:{tau:sdk.BONUS_ONE/5n,k:0n,lam:1n}});
 f.put(f.market,program,sdk.getMarketEncoder().encode({...market,status:2,winningOutcome:0,sWinner:10n,rFinal:1_000_000n,buyCount:1n,reserved}));
 f.put(f.position,program,sdk.getPositionEncoder().encode({...sdk.getPositionDecoder().decode(row(f.position)),reserved:sdk.encodePositionChain(chain)}));
 if(kind==='foreign-cursor'){
  const [cursor,bump]=await sdk.findClaimCursorPda({position:address(f.position)},{programAddress:address(program)});
  f.put(cursor,program,sdk.getClaimCursorEncoder().encode({version:1,bump,position:address(f.position),authority:address(key(91)),chain:new Uint8Array(32),count:0,adjustment:0n,winningShares:0n,reserved:new Uint8Array(32)}));
 }
 host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});await waitFor(()=>expect(['ready','unavailable','settled']).toContain(host.view().claims?.status));
 const claims=host.view().claims!;expect(reads).toBeGreaterThan(0);
 if(kind==='records'){expect(claims.status).toBe('ready');expect(claims.bonus).toBeUndefined();}
 else if(kind==='foreign-cursor'){expect(claims.status).toBe('unavailable');expect(claims.reason).toBe('Claim data unavailable');expect(claims.bonus).toBeUndefined();}
 else{expect(claims.status).toBe('unavailable');expect(claims.reason).toBe('Your buy records are not available yet, so this claim cannot be checked. Try again later.');expect(claims.bonus).toEqual({valve:true});}
 expect(f.calls.some(c=>c.method==='simulateTransaction'||c.method==='sendTransaction')).toBe(false);
});
test('login refreshes a terminal Claim after invalidating an earlier native bank read',async()=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer);f.existingBuy();f.terminalMarket();
 const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);
 let release!:()=>void;f.holdBank(new Promise<void>(resolve=>{release=resolve;}));
 host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 await waitFor(()=>expect(host.view().claims?.status).toBe('loading'));
 await waitFor(()=>expect(f.calls.some(call=>call.method==='getMultipleAccounts'&&call.params[0].includes(f.position))).toBe(true));
 try{
  expect((await host.auth.login()).wallet).toBe(f.buyer);
  await waitFor(()=>expect(host.view().claims?.status).toBe('ready'));
  const current=host.view().claims,afterCurrent=f.calls.filter(call=>call.method==='getLatestBlockhash').length;
  expect(current?.marketId).toBe(f.terms.marketId);
  release();await waitFor(()=>expect(f.calls.filter(call=>call.method==='getLatestBlockhash').length).toBeGreaterThan(afterCurrent));
  await new Promise<void>(resolve=>setImmediate(resolve));
  expect(host.view().claims).toBe(current);
 }finally{release();}
 expect(wallet.signTransaction).not.toHaveBeenCalled();
 expect(f.calls.some(call=>call.method==='sendTransaction')).toBe(false);
});
test('settled or mismatched Claim context stays closed across login and late native completion',async()=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer);f.existingBuy();f.terminalMarket();
 const position=f.rows.get(f.position)!;
 f.put(f.position,f.profile.programAddress,sdk.getPositionEncoder().encode({...sdk.getPositionDecoder().decode(sdk.decodeBase64(position.data[0])),settled:true}));
 const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);
 await host.auth.login();host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 await waitFor(()=>expect(host.view().claims?.status).toBe('settled'));
 const other=projectionJson.markets[0]!,different=structuredClone({market_id:other.market_id,question_key:other.question_key,terms_hash:other.terms_hash,original_terms:other.original_terms}),differentTerms=await sdk.verifyNativeTerms(different,{mode:'direct'});
 let release!:()=>void;f.holdBank(new Promise<void>(resolve=>{release=resolve;}));
 const heldBefore=f.calls.filter(call=>call.method==='getMultipleAccounts'&&call.params[0].includes(f.position)).length;
 host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 await waitFor(()=>expect(f.calls.filter(call=>call.method==='getMultipleAccounts'&&call.params[0].includes(f.position))).toHaveLength(heldBefore+1));
 try{
  host.acceptContext(null);host.acceptContext({nativeTerms:different,terms:differentTerms});
  await waitFor(()=>expect(host.view().claims?.status).toBe('unavailable'));
  const current=host.view().claims;
  expect(current?.marketId).toBe(differentTerms.marketId);
  release();await new Promise<void>(resolve=>setImmediate(resolve));
  expect(host.view().claims).toBe(current);
 }finally{release();}
 let releaseWallet!:()=>void;f.holdBank(new Promise<void>(resolve=>{releaseWallet=resolve;}));
 const walletBefore=f.calls.filter(call=>call.method==='getMultipleAccounts'&&call.params[0].includes(f.position)).length;
 host.acceptContext(null);host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 await waitFor(()=>expect(f.calls.filter(call=>call.method==='getMultipleAccounts'&&call.params[0].includes(f.position))).toHaveLength(walletBefore+1));
 try{
  wallet.change();expect(host.walletAccess.getWallet()).toBeNull();expect(host.view().claims).toBeUndefined();
  releaseWallet();await new Promise<void>(resolve=>setImmediate(resolve));
  expect(host.view().claims).toBeUndefined();
 }finally{releaseWallet();}
 expect(wallet.signTransaction).not.toHaveBeenCalled();
 expect(f.calls.some(call=>call.method==='sendTransaction')).toBe(false);
});
test('mounted ProductionHost keeps terminal Claim visible after the admission deadline',async()=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer);f.existingBuy();f.terminalMarket(4341n);f.setSlot(4702n);
 Object.assign(f.source,{market_status:'VOID',purchase_source_eligible:false,planner_reason:'terminal',admission_deadline_slot:'4341',context_slot:'4702'});
 const selected=projectionJson.markets[1]!,projection={...projectionJson,context_slot:'4702',markets:[projectionJson.markets[0]!,{...selected,observed:{...selected.observed,status:'void',admission_deadline_slot:'4341'}}]};
 const fetcher:typeof fetch=async(url,init)=>{
  const target=String(url);
  if(target===f.bootstrap.api_endpoint+'/markets'||target===f.bootstrap.api_endpoint+'/v1/markets')return response(projection);
  if(target.startsWith(f.bootstrap.api_endpoint+'/v2/market-analytics/'))return new Response('',{status:503});
  return f.fetcher(url,init);
 };
 vi.stubGlobal('fetch',fetcher);history.replaceState(null,'','/markets/'+f.terms.marketId);
 const query=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});cleanups.push(()=>query.clear());
 render(<QueryClientProvider client={query}><ProductionHost origin={ORIGIN} platform={{fetch:fetcher,factory:f.idb.factory}}/></QueryClientProvider>);
 fireEvent.click(await screen.findByRole('button',{name:'Connect Production host RAM wallet'},MOUNTED));
 const signIn=await screen.findByRole('button',{name:'Sign in with wallet'},MOUNTED);
 await waitFor(()=>expect(signIn.hasAttribute('disabled')).toBe(false),MOUNTED);fireEvent.click(signIn);
 await screen.findByRole('button',{name:'Sign out'},MOUNTED);
 await waitFor(()=>expect(screen.getByLabelText('Purchase market status').textContent).toBe('Closed'),MOUNTED);
 expect(await screen.findByRole('button',{name:'Check your payout'},MOUNTED)).toBeTruthy();
 expect(f.calls.some(call=>call.method==='getMultipleAccounts'&&call.params[0].includes(f.position))).toBe(true);
 expect(wallet.signMessage).toHaveBeenCalledTimes(1);expect(wallet.signTransaction).not.toHaveBeenCalled();
 expect(f.calls.some(call=>call.method==='sendTransaction')).toBe(false);
});
test('mounted ProductionHost prepares resolved Claim with revoked mint and non-ATA destination',async()=>{
 const f=await fixture(key(4),'local-rehearsal',false,key(75)),wallet=registerWallet(f.genesis,f.buyer,undefined,['legacy']);
 f.existingBuy();f.terminalMarket(4341n,2);f.setSlot(4702n);
 const mintBytes=sdk.decodeBase64(f.rows.get(f.mint)!.data[0]);
 mintBytes.fill(0xa5,4,36);mintBytes.fill(0x5a,50,82);
 f.put(f.mint,sdk.TOKEN_PROGRAM_ADDRESS,mintBytes);
 Object.assign(f.source,{market_status:'RESOLVED',purchase_source_eligible:false,planner_reason:'terminal',admission_deadline_slot:'4341',context_slot:'4702'});
 const selected=projectionJson.markets[1]!,projection={...projectionJson,context_slot:'4702',markets:[projectionJson.markets[0]!,{...selected,observed:{...selected.observed,status:'resolved',admission_deadline_slot:'4341'}}]};
 const fetcher:typeof fetch=async(url,init)=>{
  const target=String(url);
  if(target===f.bootstrap.api_endpoint+'/markets'||target===f.bootstrap.api_endpoint+'/v1/markets')return response(projection);
  if(target.startsWith(f.bootstrap.api_endpoint+'/v2/market-analytics/'))return new Response('',{status:503});
  return f.fetcher(url,init);
 };
 vi.stubGlobal('fetch',fetcher);history.replaceState(null,'','/markets/'+f.terms.marketId);
 const query=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});cleanups.push(()=>query.clear());
 render(<QueryClientProvider client={query}><ProductionHost origin={ORIGIN} platform={{fetch:fetcher,factory:f.idb.factory}}/></QueryClientProvider>);
 fireEvent.click(await screen.findByRole('button',{name:'Connect Production host RAM wallet'},MOUNTED));
 const signIn=await screen.findByRole('button',{name:'Sign in with wallet'},MOUNTED);
 await waitFor(()=>expect(signIn.hasAttribute('disabled')).toBe(false),MOUNTED);fireEvent.click(signIn);
 await screen.findByRole('button',{name:'Sign out'},MOUNTED);
 await waitFor(()=>expect(screen.getByLabelText('Purchase market status').textContent).toBe('Closed'),MOUNTED);
 const requestsBeforeClaim=f.calls.length;
 fireEvent.click(await screen.findByRole('button',{name:'Check your payout'},MOUNTED));
 expect(await screen.findByRole('button',{name:'Review claim'},MOUNTED)).toBeTruthy();
 const claimReads=f.calls.slice(requestsBeforeClaim).filter(call=>call.url.startsWith(f.bootstrap.api_endpoint+'/v1/demo/runs/'));
 expect(claimReads.map(call=>call.url)).toEqual([f.bootstrap.api_endpoint+'/v1/demo/runs/1/markets/'+f.terms.marketId+'/claim-quote/'+f.buyer]);
 expect(claimReads[0]?.init?.headers).toEqual(expect.objectContaining({authorization:expect.stringMatching(/^Bearer /)}));
 expect(f.calls.some(call=>call.method==='simulateTransaction'&&call.params[1].accounts.addresses[2]===f.buyerToken)).toBe(true);
 expect(wallet.signMessage).toHaveBeenCalledTimes(1);expect(wallet.signTransaction).not.toHaveBeenCalled();
 expect(f.calls.some(call=>call.method==='sendTransaction')).toBe(false);
 fireEvent.click(screen.getByRole('button',{name:'Review claim'}));
 const sign=await screen.findByRole('button',{name:'Sign claim'},MOUNTED);
 expect(sign.hasAttribute('disabled')).toBe(false);
 const secondReadStart=f.calls.length;f.setClaimMinimumSlot(4702n);f.setSlot(4723n);
 fireEvent.click(sign);
 expect(await screen.findByText('Signing did not complete. Check the details before trying again.',undefined,MOUNTED)).toBeTruthy();
 expect(screen.getByText(/public preparation slot age/)).toBeTruthy();
 const secondReads=f.calls.slice(secondReadStart).filter(call=>call.url.startsWith(f.bootstrap.api_endpoint+'/v1/demo/runs/'));
 expect(secondReads.map(call=>call.url)).toEqual([f.bootstrap.api_endpoint+'/v1/demo/runs/1/markets/'+f.terms.marketId+'/claim-quote/'+f.buyer]);
 expect(wallet.signTransaction).not.toHaveBeenCalled();
 expect(f.calls.some(call=>call.method==='sendTransaction')).toBe(false);
});
test('ProductionHost Claim preserves Original blockhash and refuses the second operation at age 21',async()=>{
 const f=await fixture(key(4),'local-rehearsal',false,key(75)),wallet=registerWallet(f.genesis,f.buyer,undefined,['legacy']);
 f.existingBuy();f.terminalMarket(4341n,2);f.setSlot(4702n);
 const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 await connectHost(host);await host.auth.login();host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 await waitFor(()=>expect(host.view().claims?.status).toBe('ready'));
 const {prepared,review}=await host.claim.prepare({kind:'settle_position',market:f.market});
 expect(prepared.blockhash).toBe(key(9));expect(prepared.lastValidBlockHeight).toBe('200');
 const before=f.calls.length;f.setClaimMinimumSlot(4702n);f.setSlot(4723n);
 await expect(host.claim.submit('claim-age21',review.scope,prepared)).rejects.toThrow('public preparation slot age');
 const reads=f.calls.slice(before).filter(call=>call.url.startsWith(f.bootstrap.api_endpoint+'/v1/demo/runs/'));
 expect(reads.map(call=>call.url)).toEqual([f.bootstrap.api_endpoint+'/v1/demo/runs/1/markets/'+f.terms.marketId+'/claim-quote/'+f.buyer]);
 expect(wallet.signTransaction).not.toHaveBeenCalled();expect(f.calls.some(call=>call.method==='sendTransaction')).toBe(false);
});
test.each(['source','market','position','simulation'])('feature-only %s refusal preserves the authenticated profile',async fault=>{
 const f=await fixture();if(fault==='position')f.addReferral(20_000_000n);registerWallet(f.genesis,f.buyer);const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);
 const session=await host.auth.login(),wallet=host.walletAccess.getWallet();host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 await waitFor(()=>expect(host.view().claims?.status).toBe('unavailable'));
 if(fault==='source'){f.source.purchase_source_eligible=false;f.source.planner_reason='awaiting_fence';expect((await host.purchase.getChain(f.terms)).sourceHealthy).toBe(false);}
 if(fault==='market'){const row=f.rows.get(f.market)!;f.put(f.market,f.profile.programAddress,sdk.getMarketEncoder().encode({...sdk.getMarketDecoder().decode(sdk.decodeBase64(row.data[0])),epoch:5}));await expect(host.purchase.getChain(f.terms)).rejects.toThrow();}
 if(fault==='position'){await expect(host.chain.getNativeState({kind:'settle_position',market:f.market},f.buyer)).rejects.toThrow('missing joint account');expect(host.view().claims?.referralBalance).toBe(20_000_000n);}
 if(fault==='simulation'){
  const request:sdk.SimulationRequest={method:'simulateTransaction',params:['AA==',{encoding:'base64',sigVerify:false,innerInstructions:true,commitment:'finalized',replaceRecentBlockhash:false,minContextSlot:90,accounts:{encoding:'base64',addresses:[]}}]};
  expect((await host.chain.simulation(request)).value.err).not.toBeNull();
 }
 expect(host.auth.state().session).toBe(session);expect(host.walletAccess.getWallet()).toBe(wallet);await expect(host.auth.access(async()=>true)).resolves.toBe(true);await expect(host.chain.admitProfile()).resolves.toBeTruthy();
});
test.each(['local-rehearsal','devnet'] as const)('%s profile revocation preserves genuine signed UNKNOWN bytes and read-only tracking in the open journal',async mode=>{
 const keys=await crypto.subtle.generateKey({name:'Ed25519'},true,['sign','verify']),buyer=getAddressDecoder().decode(new Uint8Array(await crypto.subtle.exportKey('raw',keys.publicKey)));
 const f=await fixture(buyer,mode),wallet=registerWallet(f.genesis,f.buyer,keys.privateKey),host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);await host.auth.login();
 const program=address(f.profile.programAddress),message=new Uint8Array(getCompiledTransactionMessageEncoder().encode({version:'legacy',header:{numSignerAccounts:1,numReadonlySignerAccounts:0,numReadonlyNonSignerAccounts:1},staticAccounts:[buyer,program],lifetimeToken:f.genesis as any,instructions:[{programAddressIndex:1,accountIndices:[0],data:new Uint8Array([1])}]}));
 const identity={payer:buyer,genesisHash:f.genesis,reviewFingerprint:'a'.repeat(64)},prepared=await sdk.prepareOperation({...identity,transaction:{messageBytes:message as any,signatures:{[buyer]:null}},reviewedMessageBytes:message,requiredSigners:[buyer],programAddress:program,blockhash:f.genesis,lastValidBlockHeight:'200'});
 const signed=await sdk.signReviewedOperation(host.walletAccess.getWallet()!,prepared,identity),reservation=await host.journal.reserve({id:'retained-native',scope:'test',...identity,messageSha256:prepared.messageSha256});
 const committed=await sdk.persistSignedOperation(host.journal,reservation.record.id,reservation.record.revision,signed);
 const original=await host.journal.transition(committed.id,committed.revision,'UNKNOWN');expect(original.packet).not.toBeNull();expect(original.progress).toBe('signed');
 f.breakProfile('elf');await expect(host.chain.admitProfile()).rejects.toThrow();expect(host.auth.state().session).toBeNull();
 expect(f.idb.closed()).toBe(false);expect(await host.journal.get(original.id)).toEqual(original);
 for(const runtime of [host.purchase,host.claim,host.lifecycle])expect(await runtime.list()).toEqual([original]);
 await expect(host.chain.chainReads.getSignatureStatus(signed.signature,{searchTransactionHistory:true})).resolves.toBeNull();
 await expect(host.chain.chainReads.getTransaction!(signed.signature,{encoding:'base64',commitment:'finalized',maxSupportedTransactionVersion:0})).resolves.toBeNull();
 expect((await host.journal.get(original.id))?.packet).toBe(original.packet);expect(wallet.signTransaction).toHaveBeenCalledTimes(1);expect(f.calls.some(c=>c.method==='sendTransaction')).toBe(false);
});

test('bootstrap captures only the closed public contract and freezes caller mutations',async()=>{
 const f=await fixture(),captured=capturePublicBootstrap(f.bootstrap);f.bootstrap.run_selection.run_id='2';(f.profile.roles as {admin:string}).admin=key(99);
 expect(captured.runSelection.run_id).toBe('1');expect(captured.profile.roles.admin).toBe(key(11));expect(Object.isFrozen(captured.runSelection)).toBe(true);
});
test.each(['extra','schema','remote_api','dns_rpc','overflow_run','uppercase_match','role_extra','token_extra'])('bootstrap refuses %s before native reads',async fault=>{
 const f=await fixture(),input=structuredClone(f.bootstrap) as any;
 if(fault==='extra')input.bearer='not allowed';if(fault==='schema')input.schema_version=2;if(fault==='remote_api')input.api_endpoint='https://api.devnet.solana.com';if(fault==='dns_rpc')input.profile.rpcUrl='http://localhost:8899';if(fault==='overflow_run')input.run_selection.run_id='18446744073709551616';if(fault==='uppercase_match')input.run_selection.match_id='MATCH';if(fault==='role_extra')input.profile.roles.resolver='extra';if(fault==='token_extra')input.token_account={address:key(4)};
 expect(()=>capturePublicBootstrap(input)).toThrow();expect(f.calls).toEqual([]);
});
test('accessors are rejected without invocation, including nested profile and selection',async()=>{
 for(const path of ['top','profile','selection']){const f=await fixture(),getter=vi.fn(()=>1),input=f.bootstrap as any,target=path==='top'?input:path==='profile'?input.profile:input.run_selection,field=path==='top'?'schema_version':path==='profile'?'schemaVersion':'run_id';Object.defineProperty(target,field,{enumerable:true,get:getter});expect(()=>capturePublicBootstrap(input)).toThrow();expect(getter).not.toHaveBeenCalled();}
});
test('fixed same-origin bounded read omits credentials and ignores URL query/storage',async()=>{
 const f=await fixture();const captured=await readPublicBootstrap(ORIGIN,{fetch:f.fetcher});expect(captured.apiEndpoint).toBe(f.bootstrap.api_endpoint);
 expect(f.calls).toHaveLength(1);expect(f.calls[0]).toMatchObject({url:ORIGIN+'/fp005-public-config.json',init:{method:'GET',credentials:'omit',redirect:'error',referrerPolicy:'no-referrer'}});expect(f.calls[0]!.init?.headers).toEqual({accept:'application/json'});
});
test.each(['missing','large_header','large_stream','abort'])('bounded bootstrap read refuses %s',async fault=>{
 const f=await fixture(),abort=new AbortController();if(fault==='abort')abort.abort();
 const fetcher=vi.fn(async()=>fault==='missing'?new Response('',{status:404}):fault==='large_header'?new Response('{}',{headers:{'content-type':'application/json','content-length':'65537'}}):new Response(' '.repeat(65537),{headers:{'content-type':'application/json'}}));
 await expect(readPublicBootstrap(ORIGIN,{fetch:fetcher,signal:abort.signal})).rejects.toThrow();if(fault==='abort')expect(fetcher).not.toHaveBeenCalled();expect(f.calls).toEqual([]);
});
test('failed native proof exposes no wallet, journal or auth prompt',async()=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer);f.failProof();await expect(loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory})).rejects.toThrow();
 expect(f.idb.opens()).toBe(0);expect(wallet.connect).not.toHaveBeenCalled();expect(wallet.signMessage).not.toHaveBeenCalled();expect(wallet.signTransaction).not.toHaveBeenCalled();expect(f.calls.some(call=>call.url.includes('/v1/auth'))).toBe(false);
});
test('admitted host composes one actual journal and Ready run reload uses accepted native terms',async()=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer),host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 expect(f.idb.opens()).toBe(1);expect(host.demoMode).toBe('local-rehearsal');expect(wallet.connect).not.toHaveBeenCalled();expect(host.walletAccess.getWallet()).toBeNull();expect(host.auth.state().status).toBe('anonymous');
 host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});expect((await host.purchase.getChain(f.terms)).sourceHealthy).toBe(true);
 expect(f.calls.filter(c=>c.url.includes('/current-source'))).toHaveLength(1);expect(f.run.intents).toEqual([]);expect(Object.keys(host.chain.chainReads).sort()).toEqual(['getGenesisHash','getLifecycleReadiness','getSignatureStatus','getTransaction']);
 await expect(host.chain.chainReads.getLifecycleReadiness(90n)).resolves.toEqual({confirmedHeight:100n,finalizedSlot:90n});
 const row=await host.journal.reserve({id:'retained',scope:'test',payer:f.buyer,genesisHash:f.genesis,reviewFingerprint:'a'.repeat(64),messageSha256:'b'.repeat(64)});await host.journal.commitSigned('retained',row.record.revision,'{"synthetic_signed_wire":"original bytes"}','c'.repeat(64));await host.journal.transition('retained',1,'UNKNOWN');
 await host.walletClient.wallet.connect(host.walletClient.wallet.getState().wallets.find(w=>w.name==='Production host RAM wallet')!);const original=await host.journal.get('retained');wallet.change();
 expect(host.walletAccess.getWallet()).toBeNull();expect(host.auth.state().status).toBe('anonymous');expect(await host.purchase.list()).toEqual([original]);expect(await host.claim.list()).toEqual([original]);expect(await host.lifecycle.list()).toEqual([original]);expect(f.idb.opens()).toBe(1);
});
test('selected context changing while source read is pending refuses completion',async()=>{
 const f=await fixture(),host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);let release!:()=>void;f.holdSource(new Promise<void>(resolve=>{release=resolve;}));
 host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});const pending=host.purchase.getChain(f.terms),check=expect(pending).rejects.toThrow();await waitFor(()=>expect(f.calls.some(c=>c.url.endsWith('/current-source'))).toBe(true));host.acceptContext(null);release();await check;
});
test('purchase context refresh preserves an independently selected lifecycle run read',async()=>{
 const f=await fixture();let release!:()=>void,reading=false;
 const gate=new Promise<void>(resolve=>{release=resolve;});
 const fetcher:typeof fetch=async(url,init)=>{
  if(String(url)===f.bootstrap.api_endpoint+'/v1/demo/runs/1'){reading=true;await gate;}
  return f.fetcher(url,init);
 };
 const host=await loadProductionHost(ORIGIN,{fetch:fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 const pending=host.lifecycle.readRun(f.bootstrap.run_selection);
 const checked=expect(pending).resolves.toEqual(f.run);
 await waitFor(()=>expect(reading).toBe(true));
 host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 release();await checked;
 expect(host.lifecycle.read().run).toEqual(f.run);
});
test('local_buy_quote_uses_one_authenticated_bundle_and_keeps_later_native_bank',async()=>{
 const f=await fixture();f.fundBuyer();registerWallet(f.genesis,f.buyer,undefined,['legacy']);
 const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 await connectHost(host);await host.auth.login();host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 const selected=await host.purchase.getChain(f.terms),before=f.calls.length;
 const quote=await host.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},selected);
 const quoted=f.calls.slice(before),bundle=quoted.filter(call=>call.url.includes('/buy-quote/'));
 expect(bundle).toHaveLength(1);expect(new Headers(bundle[0]!.init?.headers).has('authorization')).toBe(true);
 expect(quoted.some(call=>call.url.endsWith('/current-source')||call.url.endsWith('/v1/demo/runs/1'))).toBe(false);
 expect(quote.context.minContextSlot).toBe(90);expect(quote.context.build.input.blockhash).toBe(f.buyPreparation.blockhash);
 expect(quoted.some(call=>call.method==='getMultipleAccounts')).toBe(true);
 expect(quoted.some(call=>call.method==='sendTransaction')).toBe(false);
});
test('existing_position_buy_bundle_reaches_an_admitted_purchase_review',async()=>{
 const tokenAccount=key(77),f=await fixture(key(4),'local-rehearsal',false,tokenAccount);
 f.existingBuy();const wallet=registerWallet(f.genesis,f.buyer,undefined,['legacy']);
 const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 await connectHost(host);await host.auth.login();host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 const selected=await host.purchase.getChain(f.terms);
 const quoted=await host.purchase.quote({gross:10_000_000n,outcome:0,toleranceBps:1000,referrer:null},selected);
 expect(quoted.review.gross).toBe(10_000_000n);
 expect(quoted.review.rent).toBe(0n);
 expect(quoted.review.solFee).toBe(5000n);
 expect(quoted.review.payerLamports).toBe(1_000_000_000n);
 expect(quoted.review.solTotal).toBe(5000n);
 expect(f.calls.some(call=>call.method==='getMultipleAccounts'&&call.params[0].includes(tokenAccount))).toBe(true);
 expect(wallet.signTransaction).not.toHaveBeenCalled();
 expect(f.calls.filter(call=>call.method==='simulateTransaction')).toHaveLength(3);
 expect(f.calls.some(call=>call.method==='sendTransaction')).toBe(false);
});
test('existing_position_non_ata_buyer_refuses_quote_without_public_token_hint',async()=>{
 const f=await fixture(key(4),'local-rehearsal',false,key(77));f.existingBuy();
 delete (f.bootstrap as typeof f.bootstrap&{token_account?:string}).token_account;
 const wallet=registerWallet(f.genesis,f.buyer,undefined,['legacy']);
 const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 await connectHost(host);await host.auth.login();host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 const selected=await host.purchase.getChain(f.terms);
 await expect(host.purchase.quote({gross:10_000_000n,outcome:0,toleranceBps:1000,referrer:null},selected)).rejects.toThrow('missing joint account');
 expect(f.calls.some(call=>call.method==='simulateTransaction'||call.method==='sendTransaction')).toBe(false);
 expect(wallet.signTransaction).not.toHaveBeenCalled();
});
test('existing_position_buy_bundle_amount_mismatch_refuses_before_joint_bank_simulation_and_debits',async()=>{
 const f=await fixture();f.existingBuy();const wallet=registerWallet(f.genesis,f.buyer,undefined,['legacy']);
 const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 await connectHost(host);await host.auth.login();host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 const selected=await host.purchase.getChain(f.terms),before=f.calls.length;
 Object.assign(f.buyPreparation,{gross_micro:'10000001'});
 await expect(host.purchase.quote({gross:10_000_000n,outcome:0,toleranceBps:1000,referrer:null},selected)).rejects.toThrow('public preparation purchase parameters');
 const after=f.calls.slice(before);
 expect(after.filter(call=>call.url.includes('/buy-quote/'))).toHaveLength(1);
 expect(after.some(call=>call.method==='getMultipleAccounts'&&(call.params[0].includes(f.market)||call.params[0].includes(f.position)))).toBe(false);
 expect(after.some(call=>call.method==='simulateTransaction'||call.method==='getFeeForMessage'||call.method==='sendTransaction')).toBe(false);
 expect(wallet.signTransaction).not.toHaveBeenCalled();expect(await host.journal.list()).toEqual([]);
});
test('existing_position_buy_bundle_reaches_enabled_App_CTA_without_signing',async()=>{
 const f=await fixture();f.existingBuy();const wallet=registerWallet(f.genesis,f.buyer,undefined,['legacy']);
 const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 await connectHost(host);await host.auth.login();
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});cleanups.push(()=>client.clear());
 render(<QueryClientProvider client={client}><App endpoint={null} catalogue={[f.nativeTerms]} runtime={host.purchase} onAcceptedContext={host.acceptContext}/></QueryClientProvider>);
 const panel=await screen.findByRole('region',{name:'Purchase'});
 await waitFor(()=>expect(within(panel).getByRole('textbox',{name:'Amount USDC'}).hasAttribute('disabled')).toBe(false));
 fireEvent.change(within(panel).getByRole('textbox',{name:'Amount USDC'}),{target:{value:'10'}});
 const cta=await within(panel).findByRole('button',{name:/^Buy /});
 await waitFor(()=>expect(cta.hasAttribute('disabled')).toBe(false));
 expect(within(panel).getByRole('region',{name:'Purchase summary'})).toBeTruthy();
 expect(f.calls.filter(call=>call.url.includes('/buy-quote/'))).toHaveLength(1);
 expect(f.calls.filter(call=>call.method==='simulateTransaction')).toHaveLength(3);
 expect(wallet.signTransaction).not.toHaveBeenCalled();
 expect(f.calls.some(call=>call.method==='sendTransaction')).toBe(false);
});
test.each(['selection','session','wallet'] as const)('pending_local_buy_bundle_%s_revocation_refuses_without_source_fallback',async cause=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer,undefined,['legacy']);
 const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 await connectHost(host);await host.auth.login();host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 const selected=await host.purchase.getChain(f.terms),beforeSource=f.calls.filter(call=>call.url.endsWith('/current-source')).length;
 let release!:()=>void;f.holdBundle(new Promise<void>(resolve=>{release=resolve;}));
 const pending=host.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},selected);
 await waitFor(()=>expect(f.calls.filter(call=>call.url.includes('/buy-quote/'))).toHaveLength(1));
 if(cause==='selection')host.acceptContext(null);
 else if(cause==='session')await host.auth.logout();
 else wallet.change();
 release();await expect(pending).rejects.toThrow();
 expect(f.calls.filter(call=>call.url.endsWith('/current-source'))).toHaveLength(beforeSource);
 expect(f.calls.some(call=>call.method==='sendTransaction')).toBe(false);
});
test('refused_local_buy_bundle_has_no_anonymous_or_preparation_fallback',async()=>{
 const f=await fixture();registerWallet(f.genesis,f.buyer,undefined,['legacy']);
 const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 await connectHost(host);await host.auth.login();host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 // The background claim refresh reads its own lifetime; it settles before the quote's calls are counted.
 await waitFor(()=>expect(host.view().claims?.status).toBe('unavailable'));
 const selected=await host.purchase.getChain(f.terms),before=f.calls.length;f.refuseBundle();
 await expect(host.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},selected)).rejects.toThrow();
 const quoted=f.calls.slice(before);expect(quoted.filter(call=>call.url.includes('/buy-quote/'))).toHaveLength(1);
 expect(quoted.some(call=>call.url.endsWith('/current-source')||call.url.includes('/user-preparation/'))).toBe(false);
 expect(quoted.some(call=>call.method==='sendTransaction'||call.method==='getLatestBlockhash')).toBe(false);
});
test.each(['elf','clock','mint'])('host refuses genuine joint-account %s mismatch before wallet discovery',async fault=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer);
 if(fault==='elf'){const row=f.rows.get(f.programData)!,bytes=sdk.decodeBase64(row.data[0]);bytes[45]=0;f.put(f.programData,row.owner,bytes);}
 if(fault==='clock')f.put(CLOCK,SYSTEM,new Uint8Array(40));
 if(fault==='mint')f.put(f.profile.mintAddress,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getMintCodec().encode({mintAuthority:f.buyer,supply:1_000_000_000n,decimals:6,isInitialized:true,freezeAuthority:null}));
 await expect(loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory})).rejects.toThrow();expect(f.idb.opens()).toBe(0);expect(wallet.connect).not.toHaveBeenCalled();expect(wallet.signMessage).not.toHaveBeenCalled();
});
test('missing Position and false purchase eligibility preserve independently proved native referral balance',async()=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer);f.addReferral(20_000_000n);f.source.purchase_source_eligible=false;f.source.planner_reason='awaiting_fence';
 const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await host.walletClient.wallet.connect(host.walletClient.wallet.getState().wallets.find(w=>w.name==='Production host RAM wallet')!);
 host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});await waitFor(()=>expect(host.view().claims?.referralBalance).toBe(20_000_000n));expect(host.view().claims?.status).toBe('unavailable');expect(f.calls.some(call=>call.url.endsWith('/current-source'))).toBe(false);
 f.rows.delete(f.ledger);host.acceptContext(null);host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});await waitFor(()=>expect(host.view().claims?.status).toBe('unavailable'));expect(host.view().claims?.referralBalance).toBeNull();expect(wallet.signTransaction).not.toHaveBeenCalled();
});
test('dispose withdraws unsigned/source completion and closes the only journal',async()=>{
 const f=await fixture(),host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});let release!:()=>void;f.holdSource(new Promise<void>(resolve=>{release=resolve;}));host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 const pending=host.purchase.getChain(f.terms),check=expect(pending).rejects.toThrow();await waitFor(()=>expect(f.calls.some(c=>c.url.endsWith('/current-source'))).toBe(true));host.dispose();release();await check;expect(f.idb.closed()).toBe(true);expect(host.walletAccess.getWallet()).toBeNull();await expect(host.purchase.list()).rejects.toThrow('closed');expect(f.idb.opens()).toBe(1);
});
test('App publishes only its verified selected native input and clears it on mismatch/unmount',async()=>{
 const f=await fixture(),query=new QueryClient({defaultOptions:{queries:{retry:false}}});cleanups.push(()=>query.clear());const accepted: (AcceptedMarketContext|null)[]=[];
 const onAcceptedContext=(value:AcceptedMarketContext|null)=>accepted.push(value),view=render(<QueryClientProvider client={query}><App endpoint={null} catalogue={[f.nativeTerms]} onAcceptedContext={onAcceptedContext}/></QueryClientProvider>);
 await waitFor(()=>expect(accepted.some(value=>value?.terms.marketId===f.terms.marketId)).toBe(true));const current=accepted.at(-1)!;expect(current?.nativeTerms.market_id).toBe(f.nativeTerms.market_id);expect(current?.nativeTerms.terms_hash).toBe(current?.terms.termsHash);expect(Object.keys(current!.nativeTerms).sort()).toEqual(['market_id','original_terms','question_key','terms_hash']);
 view.rerender(<QueryClientProvider client={query}><App endpoint={null} catalogue={[{...f.nativeTerms,terms_hash:'d'.repeat(64)}]} onAcceptedContext={onAcceptedContext}/></QueryClientProvider>);await waitFor(()=>expect(accepted.at(-1)).toBeNull());view.unmount();expect(accepted.at(-1)).toBeNull();
});
test('App keeps one accepted context across same-terms REST ticks and withdraws it only when the selected terms change',async()=>{
 const base={...projectionJson,context_slot:'42'},endpoint=sdk.readEndpoint('http://127.0.0.1:4198'),[first,second]=projectionJson.markets;vi.stubGlobal('fetch',vi.fn(async()=>response(base)));
 const query=new QueryClient({defaultOptions:{queries:{retry:false}}});cleanups.push(()=>query.clear());const accepted:(AcceptedMarketContext|null)[]=[];let published=0;
 render(<QueryClientProvider client={query}><App endpoint={endpoint} onAcceptedContext={value=>accepted.push(value)} onSnapshotMetrics={metrics=>{published=metrics.published;}}/></QueryClientProvider>);
 await waitFor(()=>expect(accepted.at(-1)?.terms.marketId).toBe(first!.market_id));expect(published).toBe(1);const context=accepted.at(-1),seen=accepted.length;
 // An accepted archive tick (new slot/age, identical immutable terms) must not withdraw the host's purchase context.
 await act(async()=>{query.setQueryData(['markets',endpoint],{...base,context_slot:'43',source_age_ms:'1000'});});
 await waitFor(()=>expect(published).toBe(2));await act(()=>new Promise(resolve=>setTimeout(resolve,50)));
 expect(accepted.slice(seen)).toEqual([]);expect(accepted.at(-1)).toBe(context);
 // Changed selected terms still withdraw first, then publish only the newly verified context.
 await act(async()=>{query.setQueryData(['markets',endpoint],{...base,context_slot:'44',markets:[second,first]});});
 await waitFor(()=>expect(accepted.at(-1)?.terms.marketId).toBe(second!.market_id));
 const after=accepted.slice(seen);expect(after[0]).toBeNull();expect(after.filter(value=>value!==null)).toEqual([accepted.at(-1)]);expect(after.at(-1)?.nativeTerms.terms_hash).toBe(second!.terms_hash);
});
test('missing bootstrap renders ordinary read-only App with plain copy',async()=>{
 const query=new QueryClient({defaultOptions:{queries:{retry:false}}});cleanups.push(()=>query.clear());const fetcher=vi.fn(async()=>new Response('',{status:404}));
 render(<QueryClientProvider client={query}><ProductionHost origin={ORIGIN} platform={{fetch:fetcher}}/></QueryClientProvider>);await screen.findByText('Not connected to a local chain. Markets are unavailable in this preview.');expect(screen.queryByText('Sign in with wallet')).toBeNull();expect(screen.getByText('Wallet disconnected')).toBeTruthy();
});

// R140: real SDK/native decoder composition over synthetic public fetch + IDB.
// These controls do not admit a public provider, FULL, real wallet or backend send.
async function devnetHostFixture(){
 const f=await fixture(key(11),'devnet',true),vector=lifecycleCorpus.vectors.find(v=>v.id==='pause-cu-price-0')!,payer=f.profile.roles.admin;
 const template=getCompiledTransactionMessageDecoder().decode(Uint8Array.from(vector.message_hex.match(/../g)!,byte=>parseInt(byte,16)));
 const message=new Uint8Array(getCompiledTransactionMessageEncoder().encode({...template,staticAccounts:[address(payer),...template.staticAccounts.slice(1)]}));
 const original={...structuredClone(vector.originalIntent),admission_config_seq:'2',required_wallets:[payer],basis:{...vector.originalIntent.basis,genesis:f.genesis,program:f.profile.programAddress}};
 const preparation={...structuredClone(vector.nativePreparation),original_intent:original,required_wallets:[payer],operator_wallet:payer,mode:'devnet',endpoint:f.profile.rpcUrl,genesis:f.genesis,program:f.profile.programAddress,config_seq:'2',profile_digest:f.bootstrap.native_profile_digest,expected_message_sha256:await sdk.hashBytes(message)} as sdk.DemoLifecyclePreparation;
 f.bootstrap.run_selection.source_digest=preparation.source_digest;
 Object.assign(f.run,{source_digest:preparation.source_digest,context_slot:'101',projection_digest:original.basis.projection_digest,intents:[original]});
 f.put(payer,SYSTEM,new Uint8Array(),false,10000000n);f.setSlot(110n);f.setPreparation(preparation);
 return {...f,preparation,message,original};
}
test('production_host_devnet_admission_causal_reaches_finalized_native_before_browser_owners',async()=>{
 const f=await fixture(key(4),'devnet'),wallet=registerWallet(f.genesis,f.buyer),host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 expect(host.demoMode).toBe('devnet');expect(sdk.requireDevnetProfile(host.config.profile)).toBe(host.config.profile);expect(host.config.profile.rpcUrl).toBe(sdk.DEVNET_RPC_URL);
 // Installed Kit removes finalized because it is the server default; confirmed/processed remain explicit.
 const banks=f.calls.filter(call=>call.method==='getMultipleAccounts');expect(banks).toHaveLength(1);expect(banks[0]!.params[1]).toEqual({encoding:'base64',minContextSlot:0});
 expect(f.calls.filter(call=>call.method==='getGenesisHash')).toHaveLength(2);expect(f.idb.opens()).toBe(1);expect(wallet.connect).not.toHaveBeenCalled();expect(wallet.signMessage).not.toHaveBeenCalled();expect(wallet.signTransaction).not.toHaveBeenCalled();
 expect(host.auth.state().status).toBe('anonymous');expect(host.view().claims).toBeUndefined();expect(f.calls.some(call=>call.url.includes('/v1/auth'))).toBe(false);
});
test('production_host_devnet_bootstrap_v2_captures_only_devnet_pins_and_preserves_v1_shape',async()=>{
 const f=await fixture(key(4),'devnet'),captured=capturePublicBootstrap(f.bootstrap),local=await fixture(),legacy=capturePublicBootstrap(local.bootstrap);
 expect(captured.profile.mode).toBe('devnet');expect(Object.keys(captured)).toEqual(Object.keys(legacy));expect(legacy.profile.mode).toBe('local-rehearsal');
 (f.bootstrap.profile.roles as {admin:string}).admin=key(99);f.bootstrap.run_selection.run_id='2';expect(captured.profile.roles.admin).toBe(key(11));expect(captured.runSelection.run_id).toBe('1');expect(Object.isFrozen(captured.profile.roles)).toBe(true);
});
test.each(['v2_local','v1_devnet','version','mode','missing_mode','extra','remote_api_alias','rpc_alias','leading_run','uppercase_match','source_digest','role_extra'] as const)('production_host_devnet_bootstrap_refuses_%s_before_native_reads',async fault=>{
 const f=await fixture(key(4),'devnet'),input=structuredClone(f.bootstrap) as any;
 if(fault==='v2_local'){const local=await fixture();input.profile=local.profile;input.mode='local-rehearsal';}if(fault==='v1_devnet')input.schema_version=1;if(fault==='version')input.schema_version=3;if(fault==='mode')input.mode='mainnet';if(fault==='missing_mode')delete input.mode;
 if(fault==='extra')input.ready=true;if(fault==='remote_api_alias')input.api_endpoint='https://api.devnet.solana.com/';if(fault==='rpc_alias')input.profile.rpcUrl=sdk.DEVNET_RPC_URL+'/';if(fault==='leading_run')input.run_selection.run_id='01';if(fault==='uppercase_match')input.run_selection.match_id='MATCH';if(fault==='source_digest')input.run_selection.source_digest='B'.repeat(64);if(fault==='role_extra')input.profile.roles.owner=key(4);
 expect(()=>capturePublicBootstrap(input)).toThrow();expect(f.calls).toEqual([]);expect(f.idb.opens()).toBe(0);
});
test.each(['mode','rpcUrl','roles','run_id'] as const)('production_host_devnet_config_accessor_%s_is_never_invoked',async field=>{
 const f=await fixture(key(4),'devnet'),input=f.bootstrap as any,getter=vi.fn(()=>{throw Error('Accessor must not run');}),target=field==='mode'?input:field==='run_id'?input.run_selection:input.profile;
 Object.defineProperty(target,field,{enumerable:true,get:getter});expect(()=>capturePublicBootstrap(input)).toThrow();expect(getter).not.toHaveBeenCalled();expect(f.calls).toEqual([]);
});
test.each(['genesis','deployment_zero','elf','roles','mint','clock'] as const)('production_host_devnet_native_%s_refusal_precedes_idb_discovery_auth',async fault=>{
 const f=await fixture(key(4),'devnet'),wallet=registerWallet(f.genesis,f.buyer),discoveryBefore=wallet.discoveryReads();
 if(fault==='deployment_zero'){const row=f.rows.get(f.programData)!,bytes=sdk.decodeBase64(row.data[0]);new DataView(bytes.buffer,bytes.byteOffset,bytes.byteLength).setBigUint64(4,0n,true);f.put(f.programData,row.owner,bytes);}
 else if(fault==='mint')f.breakProfile('supply');else f.breakProfile(fault);
 await expect(loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory})).rejects.toThrow();expect(f.idb.opens()).toBe(0);expect(wallet.discoveryReads()).toBe(discoveryBefore);expect(wallet.connect).not.toHaveBeenCalled();expect(wallet.signMessage).not.toHaveBeenCalled();expect(wallet.signTransaction).not.toHaveBeenCalled();expect(f.calls.some(call=>call.url.includes('/v1/auth'))).toBe(false);
});
test.each(['abort','genesis_drift'] as const)('production_host_devnet_awaited_%s_refuses_before_browser_owners',async fault=>{
 const f=await fixture(key(4),'devnet'),wallet=registerWallet(f.genesis,f.buyer),abort=new AbortController();let release!:()=>void;f.holdBank(new Promise<void>(resolve=>{release=resolve;}));
 const pending=loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory,signal:abort.signal}),rejected=expect(pending).rejects.toThrow();await waitFor(()=>expect(f.calls.some(call=>call.method==='getMultipleAccounts')).toBe(true));if(fault==='abort')abort.abort();else f.failProof();release();await rejected;
 expect(f.idb.opens()).toBe(0);expect(wallet.connect).not.toHaveBeenCalled();expect(wallet.signMessage).not.toHaveBeenCalled();
});
test('production_host_devnet_financial_facade_refuses_before_argument_reads_rpc_reservation_or_send',async()=>{
 const f=await fixture(key(4),'devnet'),wallet=registerWallet(f.genesis,f.buyer),host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});
 const before=f.calls.length,getter=vi.fn(()=>{throw Error('Untrusted argument was read');}),input=Object.defineProperty({},'payer',{enumerable:true,get:getter});
 for(const operation of [()=>host.chain.getChain(input as any),()=>host.chain.quoteContext(input as any,input as any),()=>host.chain.getNativeState(input as any,f.buyer),()=>host.chain.getMandatoryDebits(input as any),()=>host.chain.simulation(input as any),()=>host.chain.operationRpc.sendTransaction(input as any)])await expect(operation()).rejects.toThrow('Local setup unavailable');
 await expect(host.purchase.getChain(f.terms)).rejects.toThrow('Local setup unavailable');await expect(host.claim.prepare({kind:'settle_position',market:f.market})).rejects.toThrow('Local setup unavailable');
 await new Promise(resolve=>setTimeout(resolve,0));expect(getter).not.toHaveBeenCalled();expect(f.calls).toHaveLength(before);expect(host.view().claims).toBeUndefined();expect(await host.journal.list()).toEqual([]);expect(wallet.signTransaction).not.toHaveBeenCalled();expect(f.calls.some(call=>call.method==='sendTransaction')).toBe(false);
});
test('production_host_devnet_prepare_503_keeps_review_null_and_never_signs',async()=>{
 const f=await devnetHostFixture(),wallet=registerWallet(f.genesis,f.buyer);f.refusePreparation();const host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);await host.auth.login();await host.lifecycle.readRun(host.config.runSelection);
 await expect(host.lifecycle.prepare({intentId:f.original.intent_id,computeUnitPriceMicroLamports:'0'})).rejects.toThrow();expect(host.lifecycle.read().review).toBeNull();expect(await host.journal.list()).toEqual([]);expect(wallet.signTransaction).not.toHaveBeenCalled();expect(f.calls.some(call=>call.url.endsWith('/submit')||call.method==='sendTransaction')).toBe(false);
});
test('production_host_devnet_review_uses_same_original_profile_and_checked_preparation_for_debits',async()=>{
 const f=await devnetHostFixture(),wallet=registerWallet(f.genesis,f.buyer),host=await loadProductionHost(ORIGIN,{fetch:f.fetcher,factory:f.idb.factory});cleanups.push(host.dispose);await connectHost(host);await host.auth.login();await host.lifecycle.readRun(host.config.runSelection);
 const review=await host.lifecycle.prepare({intentId:f.original.intent_id,computeUnitPriceMicroLamports:'0'});expect(review.mode).toBe('devnet');expect(review.endpoint).toBe(host.config.profile.rpcUrl);expect(review.preparationId).toBe(f.preparation.preparation_id);expect(review.profile.roles).toEqual(host.config.profile.roles);expect(review.genesis).toBe(host.config.profile.expectedGenesisHash);expect(review.solFee).toBe(5000n);expect(review.rent).toBe(0n);expect(review.canSign).toBe(true);
 const fee=f.calls.find(call=>call.method==='getFeeForMessage')!;expect(fee.params[0]).toBe(sdk.encodeBase64(f.message));expect(f.calls.filter(call=>call.method==='getMultipleAccounts'&&call.params[1].commitment==='confirmed')).toHaveLength(2);
 expect(wallet.signTransaction).not.toHaveBeenCalled();expect(await host.journal.list()).toEqual([]);expect(f.calls.some(call=>call.url.endsWith('/submit')||call.method==='sendTransaction')).toBe(false);expect(host.view().claims).toBeUndefined();
});

// Configured transport controls over synthetic public bytes; no public provider,
// financial/source admission, live wallet or deployment is admitted by these tests.
const PUBLIC_WEB='https://demo.flashpoint.example:8443',PUBLIC_API='https://api.flashpoint.example:8443';
test('production_host_devnet_public_api_capture_mints_transport_and_preserves_local_shape',async()=>{
 const f=await fixture(key(4),'devnet'),local=await fixture();f.bootstrap.api_endpoint=PUBLIC_API;
 const captured=capturePublicBootstrap(f.bootstrap),legacy=capturePublicBootstrap(local.bootstrap);
 expect(Object.keys(captured)).toEqual(Object.keys(legacy));expect(captured.profile.mode).toBe('devnet');expect(legacy.apiEndpoint).toBe(local.bootstrap.api_endpoint);
 expect(typeof captured.apiEndpoint).toBe('object');expect(sdk.resolveApiEndpoint(captured.apiEndpoint)).toBe(PUBLIC_API);expect(Object.isFrozen(captured.apiEndpoint)).toBe(true);
 f.bootstrap.api_endpoint='https://other.example';(f.bootstrap.profile.roles as {admin:string}).admin=key(99);expect(sdk.resolveApiEndpoint(captured.apiEndpoint)).toBe(PUBLIC_API);expect(captured.profile.roles.admin).toBe(key(11));
 expect(()=>sdk.resolveApiEndpoint({...(captured.apiEndpoint as sdk.PublicApiProfile)} as any)).toThrow();expect(f.calls).toEqual([]);expect(f.idb.opens()).toBe(0);
});
test.each(['http_dns','https_loopback','localhost','uppercase','default_port','overflow_port','leading_port','path','slash','query','fragment','credentials','forged','accessor','oversize','v1','local_profile'] as const)('production_host_devnet_public_api_refuses_bad_config_%s',async fault=>{
 const f=await fixture(key(4),'devnet'),input=structuredClone(f.bootstrap) as any,getter=vi.fn(()=>PUBLIC_API);
 const bad={http_dns:'http://api.flashpoint.example:8443',https_loopback:'https://127.0.0.1:8443',localhost:'https://api.localhost',uppercase:'https://API.flashpoint.example',default_port:'https://api.flashpoint.example:443',overflow_port:'https://api.flashpoint.example:65536',leading_port:'https://api.flashpoint.example:08443',path:PUBLIC_API+'/v1',slash:PUBLIC_API+'/',query:PUBLIC_API+'?origin=other',fragment:PUBLIC_API+'#origin',credentials:'https://user@api.flashpoint.example',oversize:'https://'+'a'.repeat(250)+'.example'};
 input.api_endpoint=fault in bad?bad[fault as keyof typeof bad]:PUBLIC_API;
 if(fault==='forged')input.api_endpoint={mode:'public-behind-edge',endpoint:PUBLIC_API};
 if(fault==='accessor')input.api_endpoint=Object.defineProperty({mode:'public-behind-edge'},'endpoint',{enumerable:true,get:getter});
 if(fault==='v1'){input.schema_version=1;delete input.mode;input.profile=(await fixture()).profile;}
 if(fault==='local_profile'){input.mode='local-rehearsal';input.profile=(await fixture()).profile;}
 expect(()=>capturePublicBootstrap(input)).toThrow();expect(getter).not.toHaveBeenCalled();expect(f.calls).toEqual([]);expect(f.idb.opens()).toBe(0);
});
test.each(['local_web_public_api','public_web_local_api','public_web_v1'] as const)('production_host_devnet_public_api_refuses_mixed_mode_before_native_reads_%s',async fault=>{
 const f=await fixture(key(4),fault==='public_web_v1'?'local-rehearsal':'devnet'),wallet=registerWallet(f.genesis,f.buyer);
 if(fault==='local_web_public_api')f.bootstrap.api_endpoint=PUBLIC_API;
 const fetcher=vi.fn(async()=>response(f.bootstrap)),origin=fault==='local_web_public_api'?ORIGIN:PUBLIC_WEB;
 await expect(loadProductionHost(origin,{fetch:fetcher,factory:f.idb.factory})).rejects.toThrow();expect(fetcher).toHaveBeenCalledTimes(1);expect(f.calls).toEqual([]);expect(f.idb.opens()).toBe(0);
 expect(wallet.connect).not.toHaveBeenCalled();expect(wallet.signMessage).not.toHaveBeenCalled();expect(wallet.signTransaction).not.toHaveBeenCalled();
});
test('production_host_devnet_public_api_reads_only_configured_origins_and_ignores_headers',async()=>{
 const f=await fixture(key(4),'devnet');f.bootstrap.api_endpoint=PUBLIC_API;
 const fetcher=vi.fn(async()=>new Response(json(f.bootstrap),{headers:{'content-type':'application/json','location':'https://unconfigured.example/','x-api-origin':'https://unconfigured.example','x-forwarded-host':'unconfigured.example'}}));
 const captured=await readPublicBootstrap(PUBLIC_WEB,{fetch:fetcher});expect(sdk.resolveApiEndpoint(captured.apiEndpoint)).toBe(PUBLIC_API);
 expect(fetcher).toHaveBeenCalledTimes(1);expect(fetcher.mock.calls[0]).toMatchObject([PUBLIC_WEB+'/fp005-public-config.json',{method:'GET',credentials:'omit',redirect:'error',referrerPolicy:'no-referrer',headers:{accept:'application/json'}}]);
 const local=await fixture(),repair=vi.fn(async()=>new Response(json(local.bootstrap),{headers:{'content-type':'application/json','x-api-origin':PUBLIC_API}}));
 await expect(readPublicBootstrap(PUBLIC_WEB,{fetch:repair})).rejects.toThrow();expect(repair).toHaveBeenCalledTimes(1);
 const forged=Object.defineProperty({mode:'public-behind-edge'},'endpoint',{get(){throw Error('Unconfigured object must never be read');}});
 const noFetch=vi.fn(async()=>response(f.bootstrap));await expect(readPublicBootstrap(forged as any,{fetch:noFetch})).rejects.toThrow();expect(noFetch).not.toHaveBeenCalled();
});
test('production_host_devnet_public_api_host_keeps_native_admission_and_financial_refusal',async()=>{
 const f=await fixture(key(4),'devnet'),wallet=registerWallet(f.genesis,f.buyer);f.bootstrap.api_endpoint=PUBLIC_API;
 const fetcher:typeof fetch=async(url,init)=>String(url)===PUBLIC_WEB+'/fp005-public-config.json'?response(f.bootstrap):f.fetcher(url,init);
 const host=await loadProductionHost(PUBLIC_WEB,{fetch:fetcher,factory:f.idb.factory});cleanups.push(host.dispose);
 expect(sdk.resolveApiEndpoint(host.config.apiEndpoint)).toBe(PUBLIC_API);expect(sdk.requireDevnetProfile(host.config.profile)).toBe(host.config.profile);
 expect(f.calls.filter(c=>c.method==='getMultipleAccounts')).toHaveLength(1);expect(f.idb.opens()).toBe(1);expect(wallet.connect).not.toHaveBeenCalled();
 await expect(host.lifecycle.catalog()).resolves.toEqual({schema_version:1,items:[]});await expect(host.lifecycle.readRun(host.config.runSelection)).resolves.toEqual(f.run);
 expect(f.calls.some(c=>c.url===PUBLIC_API+'/v1/demo/runs/1')).toBe(true);expect(f.calls.some(c=>c.url===PUBLIC_API+'/v1/demo/catalog')).toBe(true);
 const before=f.calls.length,getter=vi.fn(()=>{throw Error('Financial caller input must not run');}),draft=Object.defineProperty({},'kind',{get:getter});
 host.acceptContext({nativeTerms:f.nativeTerms,terms:f.terms});await expect(host.chain.getNativeState(draft as any,address(f.buyer))).rejects.toThrow('Local setup unavailable');await expect(host.purchase.getChain(f.terms)).rejects.toThrow('Local setup unavailable');
 await expect(host.chain.operationRpc.sendTransaction(new Uint8Array())).rejects.toThrow('Local setup unavailable');expect(getter).not.toHaveBeenCalled();expect(f.calls).toHaveLength(before);expect(host.view().claims).toBeUndefined();expect(await host.journal.list()).toEqual([]);expect(wallet.signTransaction).not.toHaveBeenCalled();
});
test('production_host_devnet_public_api_app_preserves_branded_transport_and_refuses_forged_profiles',async()=>{
 const f=await fixture(key(4),'devnet');f.bootstrap.api_endpoint=PUBLIC_API;const captured=capturePublicBootstrap(f.bootstrap);
 const fetcher=vi.fn(async()=>response(projectionJson));vi.stubGlobal('fetch',fetcher);
 const query=new QueryClient({defaultOptions:{queries:{retry:false}}});cleanups.push(()=>query.clear());
 render(<QueryClientProvider client={query}><App endpoint={captured.apiEndpoint} socialEndpoint={captured.apiEndpoint}/></QueryClientProvider>);
 await waitFor(()=>expect(fetcher).toHaveBeenCalledTimes(1));expect(fetcher.mock.calls[0]).toMatchObject([PUBLIC_API+'/markets',{credentials:'omit',redirect:'error',referrerPolicy:'no-referrer'}]);
 const unconfigured=vi.fn(async()=>response(projectionJson)),profile=captured.apiEndpoint as sdk.PublicApiProfile;
 for(const forged of [PUBLIC_API,{mode:'public-behind-edge',endpoint:PUBLIC_API},{...profile},structuredClone(profile),new Proxy(profile,{})])await expect(sdk.readMarkets(forged as any,{fetch:unconfigured})).rejects.toThrow();
 expect(unconfigured).not.toHaveBeenCalled();
});

test('production_host_devnet_public_api_app_refuses_accessor_before_cache_key_or_catalogue',async()=>{
 const f=await fixture(),getter=vi.fn(()=>PUBLIC_API),unconfigured=Object.defineProperty({mode:'public-behind-edge'},'endpoint',{enumerable:true,get:getter});
 const fetcher=vi.fn(async()=>response(projectionJson));vi.stubGlobal('fetch',fetcher);const query=new QueryClient({defaultOptions:{queries:{retry:false}}});cleanups.push(()=>query.clear());
 render(<QueryClientProvider client={query}><App endpoint={unconfigured as any} catalogue={[f.nativeTerms]}/></QueryClientProvider>);
 await new Promise(resolve=>setTimeout(resolve,0));expect(getter).not.toHaveBeenCalled();expect(fetcher).not.toHaveBeenCalled();
 expect(query.getQueryCache().findAll().every(row=>!JSON.stringify(row.queryKey).includes('public-behind-edge'))).toBe(true);
});

/** Explicit read-only selection must never create financial or browser owners. */
function mountReadonlyBoundary(props:React.ComponentProps<typeof ProductionHost>){
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 const view=(next:React.ComponentProps<typeof ProductionHost>)=><QueryClientProvider client={client}><ProductionHost {...next}/></QueryClientProvider>;
 return {...render(view(props)),view};
}
test('readonly_boundary_explicit_endpoint_never_bootstraps_native_owners',async()=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer),calls:{url:URL;options:RequestInit}[]=[];
 vi.stubGlobal('fetch',vi.fn(async(input,options)=>{calls.push({url:new URL(String(input)),options:options??{}});return response(projectionJson);}));
 mountReadonlyBoundary({origin:ORIGIN,readOnlyEndpoint:f.bootstrap.api_endpoint,platform:{fetch:f.fetcher,factory:f.idb.factory}});
 await screen.findByRole('region',{name:'Live hub'});
 await waitFor(()=>expect(calls.some(({url})=>url.pathname==='/markets')).toBe(true));
 await waitFor(()=>expect(calls.some(({url})=>url.pathname.startsWith('/v2/market-analytics/'))).toBe(true));
 for(const {url,options} of calls){
  expect(url.origin).toBe(f.bootstrap.api_endpoint);expect(options.method).toBe('GET');expect(options.credentials).toBe('omit');expect(options.redirect).toBe('error');expect(options.referrerPolicy).toBe('no-referrer');
  expect(new Headers(options.headers).has('authorization')).toBe(false);expect(options.body).toBeUndefined();
  if(url.pathname==='/markets')expect(url.search).toBe('');
  else {
   expect(url.pathname).toBe('/v2/market-analytics/'+projectionJson.markets[0]!.market_id);
   expect([...url.searchParams.entries()]).toEqual([['view','history'],['period','all-time'],['limit','100']]);
  }
 }
 expect(f.calls).toEqual([]);expect(f.idb.opens()).toBe(0);expect(wallet.discoveryReads()).toBe(0);
 expect(wallet.connect).not.toHaveBeenCalled();expect(wallet.signMessage).not.toHaveBeenCalled();expect(wallet.signTransaction).not.toHaveBeenCalled();
});
test.each(['','https://unconfigured.example','http://localhost:4198','http://127.0.0.1:4198/path'])('readonly_boundary_invalid_explicit_endpoint_%s_never_falls_back',async endpoint=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer),fetcher=vi.fn(async()=>response(projectionJson));vi.stubGlobal('fetch',fetcher);
 mountReadonlyBoundary({origin:ORIGIN,readOnlyEndpoint:endpoint,platform:{fetch:f.fetcher,factory:f.idb.factory}});
 await screen.findByText('Not connected to a local chain. Markets are unavailable in this preview.');
 expect(f.calls).toEqual([]);expect(fetcher).not.toHaveBeenCalled();expect(f.idb.opens()).toBe(0);
 expect(wallet.discoveryReads()).toBe(0);expect(wallet.connect).not.toHaveBeenCalled();expect(wallet.signMessage).not.toHaveBeenCalled();expect(wallet.signTransaction).not.toHaveBeenCalled();
});
test('readonly_boundary_switch_disposes_mounted_native_owner',async()=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer),platform={fetch:f.fetcher,factory:f.idb.factory};
 vi.stubGlobal('fetch',vi.fn(async()=>response(projectionJson)));
 const mounted=mountReadonlyBoundary({origin:ORIGIN,platform});
 await waitFor(()=>expect(f.idb.opens()).toBe(1));await waitFor(()=>expect(wallet.discoveryReads()).toBeGreaterThan(0));await screen.findByRole('region',{name:'Sign in with wallet'});
 mounted.rerender(mounted.view({origin:ORIGIN,platform,readOnlyEndpoint:f.bootstrap.api_endpoint}));
 await waitFor(()=>expect(f.idb.closed()).toBe(true));
 const count=f.calls.length;await screen.findByRole('region',{name:'Live hub'});expect(f.calls).toHaveLength(count);
 expect(wallet.signMessage).not.toHaveBeenCalled();expect(wallet.signTransaction).not.toHaveBeenCalled();
});
test('readonly_boundary_switch_aborts_pending_native_bootstrap',async()=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer);let release!:()=>void;
 const wait=new Promise<void>(resolve=>{release=resolve;});let bootstrapSignal:AbortSignal|undefined;
 const fetcher:typeof fetch=async(url,init)=>{bootstrapSignal=init?.signal??undefined;await wait;return f.fetcher(url,init);};
 const platform={fetch:fetcher,factory:f.idb.factory};vi.stubGlobal('fetch',vi.fn(async()=>response(projectionJson)));
 const mounted=mountReadonlyBoundary({origin:ORIGIN,platform});
 await waitFor(()=>expect(bootstrapSignal).toBeDefined());
 mounted.rerender(mounted.view({origin:ORIGIN,platform,readOnlyEndpoint:f.bootstrap.api_endpoint}));
 expect(bootstrapSignal!.aborted).toBe(true);await act(async()=>{release();await wait;});
 expect(f.calls.filter(c=>c.method!==null)).toEqual([]);expect(f.idb.opens()).toBe(0);expect(wallet.discoveryReads()).toBe(0);
 expect(wallet.signMessage).not.toHaveBeenCalled();expect(wallet.signTransaction).not.toHaveBeenCalled();
});


test('readonly_boundary_late_IDB_completion_closes_journal_without_creating_wallet_owners',async()=>{
 const f=await fixture(),wallet=registerWallet(f.genesis,f.buyer),platform={fetch:f.fetcher,factory:f.idb.factory};
 f.idb.holdOpen();vi.stubGlobal('fetch',vi.fn(async()=>response(projectionJson)));
 const mounted=mountReadonlyBoundary({origin:ORIGIN,platform});
 await waitFor(()=>expect(f.idb.opens()).toBe(1));
 mounted.rerender(mounted.view({origin:ORIGIN,platform,readOnlyEndpoint:f.bootstrap.api_endpoint}));
 const before=f.calls.length;
 await act(async()=>{f.idb.releaseOpen();});
 await waitFor(()=>expect(f.idb.closed()).toBe(true));
 expect(f.idb.opens()).toBe(1);expect(f.calls).toHaveLength(before);expect(wallet.discoveryReads()).toBe(0);
 await screen.findByRole('region',{name:'Live hub'});
 expect(screen.queryByRole('region',{name:'Sign in with wallet'})).toBeNull();
 expect(wallet.connect).not.toHaveBeenCalled();expect(wallet.signMessage).not.toHaveBeenCalled();expect(wallet.signTransaction).not.toHaveBeenCalled();
});

test.each(['failed config/null endpoint','failed config/working reader','pending bootstrap','failed reader'] as const)('bootstrap_has_one_actionable_status_%s',async kind=>{
 const setup=vi.fn(async()=>new Response('',{status:503}));
 const pending=new Promise<Response>(()=>{}),platform={fetch:kind==='pending bootstrap'?vi.fn(()=>pending):setup};
 const fetcher=vi.fn(async()=>{if(kind==='failed reader')throw Error('Synthetic reader outage');return response(projectionJson);});vi.stubGlobal('fetch',fetcher);
 mountReadonlyBoundary({origin:ORIGIN,platform,...(kind==='failed config/working reader'||kind==='failed reader'?{readOnlyEndpoint:'http://127.0.0.1:4198'}:{})});
 if(kind==='failed config/working reader'){
  await screen.findByRole('region',{name:'Live hub'});expect(setup).not.toHaveBeenCalled();
  expect(screen.queryByText('Not connected to a local chain. Markets are unavailable in this preview.')).toBeNull();
  expect(screen.queryByText("Can't load markets right now. Your activity is kept.")).toBeNull();
 }else{
  await screen.findByText(kind==='failed config/null endpoint'?'Not connected to a local chain. Markets are unavailable in this preview.':"Can't load markets right now. Your activity is kept.");
  expect(screen.getAllByRole('alert')).toHaveLength(1);expect(screen.queryByText('Local setup is unavailable. You can still view markets.')).toBeNull();
  expect(screen.queryByRole('region',{name:'Live hub'})).toBeNull();
 }
});
