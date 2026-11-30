/** One actual SDK/headless + App/IndexedDB corpus, sharing one native SBF fixture. */
import {test,expect,type Page,type BrowserContext} from '@playwright/test';
import {createHash} from 'node:crypto';
import {readFileSync,writeFileSync,mkdirSync} from 'node:fs';
import {dirname,join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {getTransactionDecoder,getBase58Encoder} from '@solana/kit';
import * as sdk from '@flashpoint/client';
import {createLoopbackRpc,parseBoundedWireJson,getMandatoryDebits} from '../../../clients/ts/examples/direct.ts';
import {startNativeMoneyFixture,localhostFamilies} from '../../../clients/ts/tools/run-tests.mjs';
import {createNativeMoneyChain,prepareHeadlessClaim,decodeEconomic,accountDigest,economicAccounts,type MoneySnapshot,type NativeMoneyChain,type AccountSet} from './fixtures/loopback-chain';
import type {BrowserBoot} from './fixtures/ram-wallet';
import {copy} from '../src/copy';

test.use({trace:'off'});

const root=resolve(dirname(fileURLToPath(import.meta.url)),'../../..');
const sha=(value:Uint8Array|string)=>createHash('sha256').update(value).digest('hex');
const stable=(value:unknown)=>JSON.stringify(value,(_key,v)=>typeof v==='bigint'?v.toString():v);
const delay=(ms:number)=>new Promise(resolveDelay=>setTimeout(resolveDelay,ms));
const corpus=[
 ['equalizer_yes',2,[0,1,1],0],['equalizer_no',2,[1,0,0],1],
 ['next_goal_a',3,[0,1,2],0],['next_goal_b',3,[1,2,0],1],
 ['next_goal_none',3,[2,0,1],2],['void_false_premise',2,[0,1,0],null]
] as const;
const EXPECTED_CASES=["equalizer_yes","equalizer_no","next_goal_a","next_goal_b","next_goal_none","void_false_premise"] as const;
const EXPECTED_FAULTS=["money.paused_signed_buy","money.position_repeat_settle","money.position_wrong_authority","money.position_wrong_mint","money.position_wrong_recipient","money.referral_amount_below_threshold","money.referral_ledger_below_threshold","money.referral_overbalance","money.referral_repeat","money.referral_repeat_sweep","money.referral_wrong_authority","money.referral_wrong_mint","money.void_sweep"] as const;
const EXPECTED_FAMILIES=["finalized_balances_match_receipt_and_claim_once","void_refunds_gross_without_social_api","position_cannot_redirect","referral_manual_threshold_recipient","browser_position_claimed_by_injected_cli","unknown_reload_no_second_buy"] as const;
type Receipt=Readonly<{scenario:string;wallet:string;kind:string;messageDigest:string;signatureDigest:string;signatureLength:number;wireDigest:string;receiptDigest:string;slot:string;accountDigest:string;route:'browser'|'headless';amount:string}>;

/** Synthetic headless journal delegates admission/CAS/packet validation to the SDK owner. */
function ramJournal():sdk.JournalPort{
 const rows=new Map<string,sdk.JournalRecord>();
 return {reserve:async identity=>{const r=sdk.reserveJournalAdmission(identity,[...rows.values()]);rows.set(r.record.id,r.record);return r;},get:async id=>rows.get(id)??null,list:async()=>[...rows.values()],commitSigned:async(id,revision,packet,digest)=>{const row=sdk.commitJournalSigned(rows.get(id)!,revision,packet,digest);rows.set(id,row);return row;},transition:async(id,revision,state,status)=>{const row=sdk.transitionJournal(rows.get(id)!,revision,state,status);rows.set(id,row);return row;}};
}
async function finalized(chain:NativeMoneyChain,journal:sdk.JournalPort,id:string){
 const start=Date.now();for(;;){const row=await sdk.reconcileOperation(journal,chain.operationRpc,id);if(row.state==='finalized')return row;if(row.state==='failed')throw Error('Actual native user execution failed');if(Date.now()-start>180000)throw Error('Actual native user finality deadline');await delay(100);}
}
async function headlessPrepareBuy(chain:NativeMoneyChain,s:MoneySnapshot){
 const draft={gross:s.gross,outcome:s.outcome,toleranceBps:200,referrer:s.referrer},loaded=await chain.buyContext(s,draft),quote=await sdk.simulateBuyQuote(loaded.context,loaded.transport),final=await sdk.simulateFinalBuy(loaded.context,quote,loaded.transport);
 const prepared=await sdk.prepareOperation({transaction:final.build.transaction,reviewedMessageBytes:final.build.messageBytes,payer:s.buyer,genesisHash:s.pins.genesis,reviewFingerprint:final.quote.reviewFingerprint,requiredSigners:[s.buyer],programAddress:s.pins.program,blockhash:s.blockhash,lastValidBlockHeight:s.lastValidBlockHeight});
 const rentAccounts=[];if(!s.accounts.position)rentAccounts.push({kind:'position' as const,address:s.position,payer:s.buyer,space:sdk.getPositionSize()});if(s.referrer&&!s.accounts.referralAccrual)rentAccounts.push({kind:'referralAccrual' as const,address:s.referralAccrual!,payer:s.buyer,space:sdk.getReferralAccrualSize()});
 const proof=await chain.debits({messageBase64:prepared.messageBase64,messageSha256:prepared.messageSha256,payer:s.buyer,genesis:s.pins.genesis,minContextSlot:BigInt(final.quote.context.slot),rentAccounts});
 const fee=proof.fee.value,balance=proof.accounts.payerLamports;
 if(fee===null||balance===null||proof.fee.contextSlot<BigInt(final.quote.context.slot)||proof.accounts.contextSlot<proof.fee.contextSlot)throw Error('Headless native debit unavailable');
 let rent=0n;for(const account of proof.accounts.rentAccounts){if(!account.exists){if(account.rentMinimum===null)throw Error('Headless native rent unavailable');rent+=account.rentMinimum;}}
 expect(balance>=fee+rent).toBe(true);
 return {prepared,quote:final.quote};
}
async function executeHeadless(chain:NativeMoneyChain,s:MoneySnapshot,prepared:sdk.PreparedOperation,id:string){
 const journal=ramJournal(),identity={payer:prepared.payer,genesisHash:prepared.genesisHash,reviewFingerprint:prepared.reviewFingerprint},reservation=await journal.reserve({id,scope:id,...identity,messageSha256:prepared.messageSha256});
 expect(reservation.created).toBe(true);
 const signed=await sdk.signReviewedOperation(chain.signer(s),prepared,identity);
 await sdk.persistSignedOperation(journal,id,reservation.record.revision,signed);
 const persisted=await sdk.readPersistedOperation(journal,id);expect(persisted.packet.wireSha256===signed.wireSha256).toBe(true);
 await sdk.broadcastOperation(journal,chain.operationRpc,id);const row=await finalized(chain,journal,id);return {journal,row,packet:signed};
}
async function receipt(chain:NativeMoneyChain,s:MoneySnapshot,packet:sdk.SignedPacket,slot:string,route:Receipt['route'],amount:bigint):Promise<Receipt>{
 const native=await chain.operationRpc.getTransaction!(packet.signature,{commitment:'finalized',encoding:'base64',maxSupportedTransactionVersion:0});
 if(!native||typeof native!=='object')throw Error('Missing actual native receipt');const r=native as Record<string,unknown>;
 expect(String(r.slot)).toBe(slot);expect(Array.isArray(r.transaction)&&r.transaction[0]===packet.wireBase64&&r.transaction[1]==='base64').toBe(true);
 const tx=getTransactionDecoder().decode(sdk.decodeBase64(packet.wireBase64)),signature=tx.signatures[s.buyer];if(!signature)throw Error('Missing RAM signature');
 expect(signature.length).toBe(64);expect(await sdk.hashBytes(tx.messageBytes)).toBe(packet.messageSha256);
 const read=await chain.readAccounts(s,BigInt(slot)),signatureDigest=await sdk.hashBytes(signature);
 expect(read.signatures.some(observation=>observation.digest===signatureDigest&&observation.finalized&&observation.error===null&&observation.slot===BigInt(slot))).toBe(true);
 return Object.freeze({scenario:s.scenarioId,wallet:s.walletId,kind:s.operation,messageDigest:packet.messageSha256,signatureDigest,signatureLength:64,wireDigest:packet.wireSha256,receiptDigest:sha(stable(native)),slot,accountDigest:await accountDigest(read.accounts),route,amount:amount.toString()});
}
async function browserFinalized(page:Page,id:string){const start=Date.now();for(;;){const state=await page.evaluate(id=>window.fp003Consumer.track(id),id);if(state.state==='finalized')return state;if(state.state==='failed')throw Error('Actual browser native execution failed');if(Date.now()-start>180000)throw Error('Actual browser finality deadline');await delay(100);}}
async function browserBuyBroadcastObserved(page:Page){
 await expect.poll(async()=>await page.evaluate(async()=>{const rows=await window.fp003Consumer.records();return window.fp003Observed.sends===1&&rows.length===1&&['UNKNOWN','RPCaccepted'].includes(rows[0]!.state);}),{timeout:180000,intervals:[100]}).toBe(true);
}
async function browserAppReady(page:Page){
 await expect.poll(()=>page.evaluate(()=>Boolean(window.fp003Observed)),{message:'Native App fixture entry started'}).toBe(true);
 await page.waitForFunction(()=>window.fp003Observed?.ready||window.fp003Observed?.error);
 const error=await page.evaluate(()=>window.fp003Observed.error);expect(error).toBeNull();
 await expect(page.getByText('Actual native App fixture — simulated')).toBeVisible();
}

test('control: ordinary App refuses native fixture readiness within the mount budget',async({page})=>{
 test.setTimeout(10000);
 await page.route('**/fp005-public-config.json',route=>route.fulfill({status:503,body:'{}',contentType:'application/json'}));
 await page.goto('/');
 await expect(page.getByRole('main')).toBeVisible();
 await expect(page.getByRole('alert')).toHaveText('ERROR · '+copy.localSetupUnavailable);
 expect(await page.evaluate(()=>Reflect.has(window,'fp003Observed'))).toBe(false);
 await expect(browserAppReady(page)).rejects.toThrow('Native App fixture entry started');
 expect(await page.evaluate(()=>Reflect.has(window,'fp003Observed'))).toBe(false);
});

test('browser buy observation awaits async records before completion',async({page})=>{
 test.setTimeout(10000);
 expect(test.info().timeout).toBe(10000);
 // Isolated observation control: no App, journal, signing, native fixture, or money evidence.
 await page.route('**/e2e/browser-wait-control.html',route=>route.fulfill({contentType:'text/html',body:'<!doctype html><title>Async observation control</title>'}));
 await page.goto('/e2e/browser-wait-control.html');
 await page.evaluate(()=>{
  let release!:()=>void;const gate=new Promise<void>(resolveGate=>{release=resolveGate;});
  const control={reads:0,rows:[] as {state:string}[],release:()=>{control.rows=[{state:'UNKNOWN'}];window.fp003Observed.sends=1;release();}};
  Object.assign(window,{fp003WaitControl:control,fp003Observed:{sends:0},fp003Consumer:{records:async()=>{control.reads++;await Promise.resolve();if(control.reads>1)await gate;return control.rows;}}});
 });
 let completed=false;
 const observed=browserBuyBroadcastObserved(page).then(()=>{completed=true;});
 const repolled=page.waitForFunction(()=>Reflect.get(window,'fp003WaitControl').reads>=2,undefined,{timeout:3000}).then(()=>'repolled' as const);
 void repolled.catch(()=>{});
 try{
  const first=await Promise.race([observed.then(()=>'completed' as const),repolled]);
  const before=await page.evaluate(()=>({sends:window.fp003Observed.sends,rows:Reflect.get(window,'fp003WaitControl').rows}));
  expect({...before,completed,first}).toEqual({sends:0,rows:[],completed:false,first:'repolled'});
  await page.evaluate(()=>Reflect.get(window,'fp003WaitControl').release());await observed;
  expect(completed).toBe(true);
  expect(await page.evaluate(async()=>({sends:window.fp003Observed.sends,states:(await window.fp003Consumer.records()).map(row=>row.state)}))).toEqual({sends:1,states:['UNKNOWN']});
 }finally{await page.evaluate(()=>Reflect.get(window,'fp003WaitControl').release());await observed;}
});

test('actual six-market App and headless money corpus',async({browser})=>{
 test.setTimeout(850000);
 const nonce=process.env.FP003_RUN_NONCE,sourceDigest=process.env.FP003_SOURCE_DIGEST,binaryDigest=process.env.FP003_BINARY_DIGEST,elfDigest=process.env.FP003_ELF_DIGEST,binary=process.env.FP003_NATIVE_BINARY;
 if(!nonce||!sourceDigest||!binaryDigest||!elfDigest||!binary)throw Error('Fresh SDK corpus admission required');
 const manifest:Record<string,string>=JSON.parse(process.env.FP003_SOURCE_MANIFEST??'null');
 expect(sha(JSON.stringify(manifest))).toBe(sourceDigest);for(const [path,digest] of Object.entries(manifest))expect(sha(readFileSync(join(root,path)))).toBe(digest);
 expect(sha(readFileSync(binary))).toBe(binaryDigest);expect(sha(readFileSync(join(process.env.SBF_OUT_DIR!,'flashpoint_market.so')))).toBe(elfDigest);
 const fixture=await startNativeMoneyFixture({root,target:binary,env:{...process.env}}),contexts:BrowserContext[]=[],receipts:Receipt[]=[],faults:unknown[]=[],caseRows:unknown[]=[],browserEvidence:unknown[]=[];
 let initializedText='',normal=false,initialization:string|undefined;
 const request=async(input:Record<string,string>)=>{const result=await fixture.request(input);if(input.op==='money_init')initializedText=result;return result;};
 const chain=createNativeMoneyChain(request,{parse:parseBoundedWireJson,rpc:createLoopbackRpc,debits:getMandatoryDebits});
 async function browserPage(s:MoneySnapshot,options:{db?:string;lose?:boolean;context?:BrowserContext}={}){
  const context=options.context??await browser.newContext();if(!options.context)contexts.push(context);const page=await context.newPage(),boot:BrowserBoot={ready:fixture.ready,initialized:initializedText,scenarioId:s.scenarioId,walletId:s.walletId,operation:s.operation,db:options.db??'fp003_'+nonce+'_'+s.scenarioId+'_'+s.walletId,loseResponse:options.lose??false};
  await page.exposeFunction('fp003Boot',()=>boot);await page.exposeFunction('fp003BeforeSign',async()=>{});
  await page.exposeFunction('fp003SelectedRequest',async(input:Record<string,string>)=>{
   const expected=input.op==='money_snapshot'?['schema','op','scenario_id','wallet_id']:input.op==='money_readback'?['schema','op','scenario_id','wallet_id','min_context_slot']:input.op==='sign_only'?['schema','op','scenario_id','wallet_id','operation_kind','wireBase64','message_sha256']:[];
   if(!expected.length||Object.keys(input).sort().join('|')!==expected.sort().join('|')||Object.values(input).some(value=>typeof value!=='string')||input.schema!=='flashpoint.fp003.money/v1'||input.scenario_id!==s.scenarioId||input.wallet_id!==s.walletId||input.op==='sign_only'&&input.operation_kind!==s.operation)throw Error('Host fixed signing binding refused');return fixture.request({...input});
  });
  await page.route(url=>url.pathname==='/src/main.tsx',route=>route.fulfill({contentType:'application/javascript',body:"import {mount} from '/e2e/fixtures/ram-wallet.ts'; await mount();"}));
  // No social, REST, X, auth bearer, Kora, or provider is available to this direct flow.
  await page.route('**/markets',route=>route.abort());await page.route('**/auth/**',route=>route.abort());
  await page.goto('/');await browserAppReady(page);return {page,context,boot};
 }
 async function quotePage(page:Page,s:MoneySnapshot){
  const panel=page.getByRole('region',{name:'Purchase',exact:true}),amount=page.getByRole('textbox',{name:'Amount USDC',exact:true});
  await panel.getByRole('button',{name:'Trade settings',exact:true}).click();await page.getByRole('textbox',{name:'Custom max slippage (%)',exact:true}).fill('2');await page.getByRole('button',{name:'Done',exact:true}).click();
  await expect(panel.getByRole('button',{name:'Max slippage 2 %',exact:true})).toBeVisible();await amount.fill('100');
  const labels=s.k===2?['Yes','No']:['Team 1','Team 2','No goal'],radio=page.getByRole('radio',{name:labels[s.outcome]!,exact:true});await radio.click();await expect(radio).toHaveAttribute('aria-checked','true');await expect(panel.getByRole('button',{name:/^Buy /})).toBeEnabled();
 }
 async function retainedUnknown(page:Page,record:sdk.JournalRecord,id:string,marketId:string){
  const panel=page.getByRole('region',{name:'Purchase',exact:true});await expect(panel.getByRole('button',{name:'Check status',exact:true})).toBeEnabled();await expect(panel.getByRole('button',{name:/^Buy /})).toHaveCount(0);await expect(page.getByRole('textbox',{name:'Amount USDC',exact:true})).toBeDisabled();
  const original=(await page.evaluate(()=>window.fp003Consumer.records())).find(row=>row.id===record.id);expect(original?.id).toBe(record.id);expect(original?.scope).toBe(record.scope);expect(original?.packet).toBe(record.packet);
  expect(id).not.toBe(record.id);
  const rejection=await page.evaluate(async id=>{try{await window.fp003Consumer.submitPrepared(id);return null;}catch(error){return error instanceof Error?error.message:String(error);}},id);
  // Exact SDK journal denial after fresh preparation, not a missing preparation or scope mismatch.
  expect(rejection).toBe('invalid journal operation');const prepared=await page.evaluate(()=>window.fp003Consumer.prepared());expect(prepared).not.toBeNull();expect(prepared!.payer).toBe(record.payer);expect('buy-'+prepared!.payer+'-'+marketId).toBe(record.scope);
  const observed=await page.evaluate(()=>window.fp003Observed);expect(observed.signPrompts).toBe(0);expect(observed.sends).toBe(0);const rows=await page.evaluate(()=>window.fp003Consumer.records());expect(rows).toHaveLength(1);expect(rows[0]!.id).toBe(record.id);expect(rows[0]!.packet).toBe(record.packet);
 }

 try{
  const init=await chain.init(fixture.ready);initialization=initializedText;expect(init.pins.binary).toBe(binaryDigest);expect(init.pins.elf).toBe(elfDigest);
  expect(init.scenarios.map(s=>[s.id,s.k,s.outcomes,s.winner])).toEqual(corpus);expect(new Set(init.scenarios.map(s=>s.market)).size).toBe(6);
  let zeroSettles=0,buys=0,settlements=0,positions=0,unknownProof=false,cliProof=false,pauseProof=false;
  for(let index=0;index<corpus.length;index++){
   const scenario=init.scenarios[index]!;
   for(let wallet=0;wallet<3;wallet++){
    for(let repeat=0;repeat<2;repeat++){
     const s=await chain.snapshot(scenario.id,String(wallet)),before=await chain.readAccounts(s),pre=decodeEconomic(before.accounts);
     expect(s.operation).toBe('buy');expect(s.phase).toBe(BigInt(repeat));if(index===0&&repeat===0)expect(pre.buyer.amount).toBe(2_000_000_000n);expect(pre.buyer.amount>=s.gross).toBe(true);if(repeat===0){expect(pre.position).toBeNull();positions++;}
     let completed:sdk.JournalRecord,packet:sdk.SignedPacket,route:Receipt['route']='headless';
     if(index===0&&wallet===2&&repeat===0||index===1&&wallet===2&&repeat===0){
      route='browser';const isUnknown=index===1,opened=await browserPage(s,{lose:isUnknown});await quotePage(opened.page,s);
      const sign=opened.page.getByRole('region',{name:'Purchase',exact:true}).getByRole('button',{name:/^Buy /});await sign.evaluate((button:HTMLButtonElement)=>{button.click();button.click();});
      await browserBuyBroadcastObserved(opened.page);const rows=await opened.page.evaluate(()=>window.fp003Consumer.records());expect(rows.length).toBe(1);const id=rows[0]!.id;
      const observed=await opened.page.evaluate(()=>window.fp003Observed);expect(observed.signPrompts).toBe(1);expect(observed.sends).toBe(1);expect(observed.persistedBeforeSend).toBe(true);
      if(isUnknown){
       expect(observed.lostResponses).toBe(1);expect(rows[0]!.state).toBe('UNKNOWN');const original=await opened.page.evaluate(id=>window.fp003Consumer.assertPersisted(id),id),originalPacket=await sdk.verifyPersistedPacket(JSON.parse(rows[0]!.packet!) as sdk.SignedPacket);
       const start=Date.now();while((await chain.operationRpc.getSignatureStatus(originalPacket.signature,{searchTransactionHistory:true}))?.commitment!=='finalized'){if(Date.now()-start>180000)throw Error('Lost response original finality deadline');await delay(100);}
       await opened.page.reload();await opened.page.waitForFunction(()=>window.fp003Observed?.ready||window.fp003Observed?.error);expect(await opened.page.evaluate(()=>window.fp003Observed.error)).toBeNull();
       // Original UNKNOWN disables the UI; a freshly prepared native attempt still hits the same journal fence.
       const next=await chain.snapshot(scenario.id,String(wallet));await retainedUnknown(opened.page,rows[0]!,`blocked_${nonce}_reload`,next.terms.market_id);
       const second=await browserPage(next,{context:opened.context,db:opened.boot.db});await retainedUnknown(second.page,rows[0]!,`blocked_${nonce}_second_tab`,next.terms.market_id);
       expect((await opened.page.evaluate(()=>window.fp003Observed)).signPrompts).toBe(0);expect((await second.page.evaluate(()=>window.fp003Observed)).signPrompts).toBe(0);
       expect(await opened.page.evaluate(id=>window.fp003Consumer.assertPersisted(id),id)).toEqual(original);
       const preResend=await chain.readAccounts(s);await opened.page.evaluate(id=>window.fp003Consumer.resend(id),id);completed=await browserFinalized(opened.page,id);const postResend=await chain.readAccounts(s);expect(economicAccounts(preResend.accounts)).toEqual(economicAccounts(postResend.accounts));
       const pendingRows=await opened.page.evaluate(()=>window.fp003Consumer.records());expect(pendingRows.length).toBe(1);expect(pendingRows[0]!.packetSha256).toBe(rows[0]!.packetSha256);unknownProof=true;
      }else completed=await browserFinalized(opened.page,id);
      const row=(await opened.page.evaluate(()=>window.fp003Consumer.records())).find(row=>row.id===id)!;packet=await sdk.verifyPersistedPacket(JSON.parse(row.packet!) as sdk.SignedPacket);
      browserEvidence.push({scenario:scenario.id,wallet:String(wallet),operation:'buy',doubleClick:true,indexedDB:true,lostResponse:isUnknown,reload:isUnknown,twoTabs:isUnknown,persistedBeforeSend:true,signatureDigest:sha(getBase58Encoder().encode(packet.signature))});
      await opened.context.close();
     }else{
      const prepared=await headlessPrepareBuy(chain,s);
      // Preserve an actual App review while the same final Buy executes through headless.
      const pausePage=index===5&&wallet===2&&repeat===1?await browserPage(s):null;if(pausePage)await quotePage(pausePage.page,s);
      const executed=await executeHeadless(chain,s,prepared.prepared,`buy_${index}_${wallet}_${repeat}`);completed=executed.row;packet=executed.packet;
      if(pausePage){await chain.admin(scenario.id,'pause');const beforePrompt=await pausePage.page.evaluate(()=>window.fp003Observed);await pausePage.page.getByRole('region',{name:'Purchase',exact:true}).getByRole('button',{name:/^Buy /}).click();await expect(pausePage.page.getByRole('alert').filter({hasText:/changed|invalid|admission/i}).first()).toBeVisible();const afterPrompt=await pausePage.page.evaluate(()=>window.fp003Observed);expect(afterPrompt.signPrompts).toBe(beforePrompt.signPrompts);expect(afterPrompt.sends).toBe(0);expect(await pausePage.page.evaluate(()=>window.fp003Consumer.records())).toHaveLength(0);pauseProof=true;await pausePage.context.close();}
     }
     const after=await chain.readAccounts(s,BigInt(completed.status!.slot)),post=decodeEconomic(after.accounts);expect(post.position?.authority===s.buyer&&post.position.market===s.market&&post.position.rentRefundTo===s.buyer).toBe(true);expect(post.position!.buyCount).toBe(repeat+1);expect(post.position!.grossPaid).toBe(BigInt(repeat+1)*s.gross);expect(post.position!.cashbackAccrued).toBe(wallet<2?BigInt(repeat+1)*500_000n:0n);expect(post.position!.settled).toBe(false);expect(pre.buyer.amount-post.buyer.amount).toBe(s.gross);expect(post.vault.amount-pre.vault.amount).toBe(s.gross);
     expect(post.position!.shares.filter((_,i)=>i!==s.outcome).every(value=>value===0n)).toBe(true);expect(post.position!.shares[s.outcome]!>(pre.position?.shares[s.outcome]??0n)).toBe(true);
     receipts.push(await receipt(chain,s,packet,completed.status!.slot,route,s.gross));buys++;
    }
   }
   const prior=await chain.readAccounts({scenarioId:scenario.id,walletId:'0',contextSlot:1n}),market=decodeEconomic(prior.accounts).market;
   expect([market.buyCount,market.totalGross,market.reserveR,market.feeLocked,market.cashbackAccrued,market.referralAccrued]).toEqual([6n,600_000_000n,588_000_000n,12_000_000n,2_000_000n,2_000_000n]);expect(decodeEconomic(prior.accounts).vault.amount).toBe(600_000_000n);
   if(index===0){const before=decodeEconomic(prior.accounts);faults.push(await chain.negative(scenario.id,'0','money.paused_signed_buy',6400n));const after=decodeEconomic((await chain.readAccounts({scenarioId:scenario.id,walletId:'0',contextSlot:prior.contextSlot})).accounts);expect(after.market.status).toBe(1);expect([after.market.buyCount,after.market.totalGross,after.market.reserveR,after.market.feeLocked,after.market.cashbackAccrued,after.market.referralAccrued]).toEqual([before.market.buyCount,before.market.totalGross,before.market.reserveR,before.market.feeLocked,before.market.cashbackAccrued,before.market.referralAccrued]);expect(after.position).toEqual(before.position);expect(after.buyer).toEqual(before.buyer);expect(after.vault).toEqual(before.vault);}else if(index!==5)await chain.admin(scenario.id,'pause');
   await chain.admin(scenario.id,scenario.winner===null?'void':'resolve');
   if(index===0)for(const [name,code] of [['money.position_wrong_recipient',6603n],['money.position_wrong_mint',6604n],['money.position_wrong_authority',2006n]] as const){const pre=await chain.readAccounts({scenarioId:scenario.id,walletId:'0',contextSlot:1n});faults.push(await chain.negative(scenario.id,'0',name,code));const post=await chain.readAccounts({scenarioId:scenario.id,walletId:'0',contextSlot:pre.contextSlot});expect(economicAccounts(pre.accounts)).toEqual(economicAccounts(post.accounts));}
   for(let wallet=0;wallet<3;wallet++){
    const s=await chain.snapshot(scenario.id,String(wallet));expect(s.operation).toBe('settle_position');const before=await chain.readAccounts(s),pre=decodeEconomic(before.accounts);expect(before.accounts.activeSlot).toBeNull();expect(pre.position!.settled).toBe(false);
    // This independent test oracle is never used by a quote, runtime, or signer.
    const winnings=scenario.winner===null?0n:pre.market.rFinal*pre.position!.shares[scenario.winner]!/pre.market.sWinner,cashback=scenario.winner===null?0n:pre.position!.cashbackAccrued,refund=scenario.winner===null?pre.position!.grossPaid:0n,expectedAmount=winnings+cashback+refund;
    const prepared=await prepareHeadlessClaim(chain,s),executed=await executeHeadless(chain,s,prepared.prepared,`settle_${index}_${wallet}`),after=await chain.readAccounts(s,BigInt(executed.row.status!.slot)),post=decodeEconomic(after.accounts);
    expect(post.position!.settled).toBe(true);expect(post.position!.shares).toEqual(pre.position!.shares);expect(post.buyer.amount-pre.buyer.amount).toBe(expectedAmount);expect(pre.vault.amount-post.vault.amount).toBe(expectedAmount);expect(post.market.eventSeq-pre.market.eventSeq).toBe(1n);expect(post.market.paidWinnings-pre.market.paidWinnings).toBe(winnings);expect(post.market.paidCashback-pre.market.paidCashback).toBe(cashback);expect(post.market.paidRefunds-pre.market.paidRefunds).toBe(refund);
    if(expectedAmount===0n)zeroSettles++;receipts.push(await receipt(chain,s,executed.packet,executed.row.status!.slot,'headless',expectedAmount));settlements++;
    caseRows.push({scenario:scenario.id,wallet:String(wallet),k:scenario.k,outcome:scenario.outcomes[wallet],terminal:scenario.winner===null?'VOID':'RESOLVED',gross:'200000000',winnings:winnings.toString(),cashback:cashback.toString(),refund:refund.toString(),amount:expectedAmount.toString(),settled:true});
    if(index===0&&wallet===2){cliProof=true;expect(receipts.some(row=>row.scenario===scenario.id&&row.wallet==='2'&&row.kind==='buy'&&row.route==='browser')).toBe(true);browserEvidence.push({scenario:scenario.id,wallet:'2',samePositionAuthority:true,browserCreated:true,headlessSettled:true,amount:expectedAmount.toString()});}
    if(index===0&&wallet===0){const beforeFault=await chain.readAccounts(s);faults.push(await chain.negative(scenario.id,String(wallet),'money.position_repeat_settle',6601n));const afterFault=await chain.readAccounts(s,beforeFault.contextSlot);expect(economicAccounts(beforeFault.accounts)).toEqual(economicAccounts(afterFault.accounts));}
   }
   if(scenario.winner!==null){
    const read=await chain.readAccounts({scenarioId:scenario.id,walletId:'2',contextSlot:1n}),pre=decodeEconomic(read.accounts);await chain.admin(scenario.id,'sweep_referral');const after=await chain.readAccounts({scenarioId:scenario.id,walletId:'2',contextSlot:read.contextSlot}),post=decodeEconomic(after.accounts);expect(pre.vault.amount-post.vault.amount).toBe(2_000_000n);expect(post.referralVault.amount-pre.referralVault.amount).toBe(2_000_000n);expect(post.ledger.balance).toBe(BigInt(index+1)*2_000_000n);expect(post.ledger.claimedTotal).toBe(0n);expect(post.accrual?.swept).toBe(true);
    if(index===0){const before=await chain.readAccounts({scenarioId:scenario.id,walletId:'2',contextSlot:1n});faults.push(await chain.negative(scenario.id,'2','money.referral_repeat_sweep',6801n));expect(economicAccounts((await chain.readAccounts({scenarioId:scenario.id,walletId:'2',contextSlot:before.contextSlot})).accounts)).toEqual(economicAccounts(before.accounts));}
    if(index===3){const before=await chain.readAccounts({scenarioId:scenario.id,walletId:'2',contextSlot:1n});faults.push(await chain.negative(scenario.id,'2','money.referral_ledger_below_threshold',6901n));expect(economicAccounts((await chain.readAccounts({scenarioId:scenario.id,walletId:'2',contextSlot:before.contextSlot})).accounts)).toEqual(economicAccounts(before.accounts));}
   }else{
    const before=await chain.readAccounts({scenarioId:scenario.id,walletId:'2',contextSlot:1n});faults.push(await chain.negative(scenario.id,'2','money.void_sweep',6800n));const after=await chain.readAccounts({scenarioId:scenario.id,walletId:'2',contextSlot:before.contextSlot});expect(economicAccounts(after.accounts)).toEqual(economicAccounts(before.accounts));const end=decodeEconomic(after.accounts);expect([end.market.paidRefunds,end.market.paidCashback,end.market.referralSwept,end.vault.amount]).toEqual([600_000_000n,0n,0n,0n]);
   }
  }
  expect([buys,positions,settlements,zeroSettles,unknownProof,cliProof,pauseProof]).toEqual([36,18,18,5,true,true,true]);
  for(const [name,code] of [['money.referral_amount_below_threshold',6900n],['money.referral_overbalance',6901n],['money.referral_wrong_mint',6903n],['money.referral_wrong_authority',2006n]] as const){const before=await chain.readAccounts({scenarioId:'next_goal_none',walletId:'2',contextSlot:1n});faults.push(await chain.negative('next_goal_none','2',name,code));expect(economicAccounts((await chain.readAccounts({scenarioId:'next_goal_none',walletId:'2',contextSlot:before.contextSlot})).accounts)).toEqual(economicAccounts(before.accounts));}
  const claim=await chain.snapshot('next_goal_none','2');expect(claim.operation).toBe('claim_referral');const before=await chain.readAccounts(claim),pre=decodeEconomic(before.accounts);expect(pre.ledger.balance).toBe(10_000_000n);expect(pre.recipient.mint===claim.mint&&pre.recipient.owner!==claim.buyer).toBe(true);
  // The actual manual referral UI uses the same global ledger and custom same-mint recipient.
  const opened=await browserPage(claim);await opened.page.getByRole('textbox',{name:'Recipient token account',exact:true}).fill(claim.recipient);await opened.page.getByRole('textbox',{name:'Referral amount, USDC',exact:true}).fill('10');await opened.page.getByRole('button',{name:'Review referral',exact:true}).click();await opened.page.getByRole('button',{name:'Review claim',exact:true}).click();await opened.page.getByRole('button',{name:'Sign claim',exact:true}).click();await opened.page.waitForFunction(()=>window.fp003Observed.sends===1);const rows=await opened.page.evaluate(()=>window.fp003Consumer.records());expect(rows.length).toBe(1);const claimed=await browserFinalized(opened.page,rows[0]!.id),record=(await opened.page.evaluate(()=>window.fp003Consumer.records()))[0]!,packet=await sdk.verifyPersistedPacket(JSON.parse(record.packet!) as sdk.SignedPacket);const after=await chain.readAccounts(claim,BigInt(claimed.status!.slot)),post=decodeEconomic(after.accounts);expect(post.recipient.amount-pre.recipient.amount).toBe(10_000_000n);expect(pre.referralVault.amount-post.referralVault.amount).toBe(10_000_000n);expect([post.ledger.balance,post.ledger.claimedTotal,post.ledger.seq]).toEqual([0n,10_000_000n,1n]);receipts.push(await receipt(chain,claim,packet,claimed.status!.slot,'browser',10_000_000n));await opened.context.close();
  const beforeRepeat=await chain.readAccounts(claim);faults.push(await chain.negative('next_goal_none','2','money.referral_repeat',6901n));expect(economicAccounts((await chain.readAccounts(claim,beforeRepeat.contextSlot)).accounts)).toEqual(economicAccounts(beforeRepeat.accounts));
  const counters=await chain.counters();for(const [key,want] of [['actual_buys','36'],['actual_positions','18'],['actual_settlements','18'],['actual_referral_claims','1'],['ram_signs','55'],['fault_signs','13']] as const)expect(counters[key]).toBe(want);expect(counters.fault_ids).toHaveLength(13);expect(faults).toHaveLength(13);expect(receipts).toHaveLength(55);expect(new Set(receipts.map(row=>row.signatureDigest)).size).toBe(55);expect(new Set(receipts.map(row=>row.messageDigest)).size).toBe(55);
  for(const [path,digest] of Object.entries(manifest))expect(sha(readFileSync(join(root,path)))).toBe(digest);expect(sha(readFileSync(binary))).toBe(binaryDigest);expect(sha(readFileSync(join(process.env.SBF_OUT_DIR!,'flashpoint_market.so')))).toBe(elfDigest);
  const close=await fixture.close({schema:'flashpoint.fp003.money/v1',op:'close'}),closed=chain.parse(close.response,'closed');expect(closed.cleanup).toBe(true);expect(close.exitCode).toBe(0);expect(close.cleanup).toBe(true);normal=true;
  const report={schema:'flashpoint.fp003.local-money/v1',evidence_class:'simulated',n:6,live_n:0,real_wallet_n:0,nonce,source_digest:sourceDigest,source_digests:manifest,binary_sha256:binaryDigest,elf_sha256:elfDigest,genesis:init.pins.genesis,program:init.pins.program,sbf_compiler:init.pins.compiler,cases:caseRows,receipts,faults,browser:browserEvidence,counters,cleanup:true,exit_code:0,stderr_sha256:sha(close.stderr),families:[...localhostFamilies]};
  expect(new Set((caseRows as {scenario:string}[]).map(row=>row.scenario)).size).toBe(6);
  expect([...new Set((caseRows as {scenario:string}[]).map(row=>row.scenario))].sort()).toEqual(EXPECTED_CASES.slice().sort());
  expect((faults as {name:string}[]).map(row=>row.name).sort()).toEqual(EXPECTED_FAULTS.slice().sort());expect(counters.fault_ids.slice().sort()).toEqual(EXPECTED_FAULTS.slice().sort());
  expect([...localhostFamilies].sort()).toEqual(EXPECTED_FAMILIES.slice().sort());
  const reportPath=join(root,'.local/fp020/local-money.json');mkdirSync(dirname(reportPath),{recursive:true});writeFileSync(reportPath,JSON.stringify(report,null,2)+'\n');
  const receiptDigest=sha(stable({receipts,faults,caseRows,browserEvidence,counters}));
  for(const family of localhostFamilies)console.log('FP003_ASSERTION '+JSON.stringify({nonce,sourceDigest,binaryDigest,elfDigest,evidenceClass:'simulated',family,n:6,receiptDigest,cleanup:true}));
 }finally{
  for(const context of contexts)await context.close().catch(()=>{});
  if(!normal){
   const aborted=await fixture.abort({schema:'flashpoint.fp003.money/v1',op:'close'}),ownedGroupAbsent='ownedGroupAbsent' in aborted?aborted.ownedGroupAbsent:aborted.cleanup;
   let cleanup=false;
   if(aborted.cleanup===true&&aborted.exitCode===0&&ownedGroupAbsent===true&&'response' in aborted){try{cleanup=chain.parse(aborted.response,'closed').cleanup===true;}catch{}}
   console.error('FP003_NATIVE_FAILURE '+JSON.stringify({cleanup,ownedGroupAbsent,exitCode:aborted.exitCode,stderrDigest:sha(aborted.stderr),initialized:initialization!==undefined}));
  }
 }
});
