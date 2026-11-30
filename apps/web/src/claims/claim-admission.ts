/** Claims use generated native accounts/instructions and actual simulation post-state. */
import {address,blockhash,appendTransactionMessageInstructions,compileTransaction,createNoopSigner,createTransactionMessage,getProgramDerivedAddress,setTransactionMessageFeePayer,setTransactionMessageLifetimeUsingBlockhash,type Address,type Instruction} from '@solana/kit';
import {requireLifecycleProfile,requireDevnetQuoteAccounts,requireLocalRehearsalQuoteAccounts,canonicalClassicSplBytes,decodeCanonical,encodeBase64,findConfigPda,findPositionPda,findVaultPda,findReferrerLedgerPda,findReferralVaultPda,getConfigCodec,getMarketCodec,getPositionCodec,getReferrerLedgerCodec,getMintCodec,getTokenCodec,getSettlePositionInstruction,getClaimReferralInstruction,owned,rpcAccount,TOKEN_PROGRAM_ADDRESS,type WireAccount,type SimulationResponse,type SimulationRequest,
 BONUS_CLAIM_RECORDS,BONUS_FINAL_FALLBACK,BONUS_FINAL_PASS,BONUS_VALVE_SECS,RULE_LATE_BONUS,FlashpointMarketInstruction,bonusFrozen,claimCursorAccount,emptyBonusClaim,feedBonusClaim,findClaimCursorPda,getClaimCursorSize,getFeedClaimCursorInstructionDataDecoder,identifyFlashpointMarketInstruction,marketBonus,planBonusClaim,
 type BonusClaimProgress,type BuyRecord,type Market,type Position} from '@flashpoint/client';
import {checkedAdd,stable,u64,type RentAccount} from '../purchases/purchase-admission';
import type {ClaimDraft,NativeClaimSnapshot,ClaimPins} from './claim-runtime';
const reject=(reason:string):never=>{throw Error('Claim admission rejected: '+reason);};
function fields(value:unknown,names:readonly string[],optional:readonly string[]=[]):asserts value is Record<string,unknown>{
 if(!value||typeof value!=='object'||Array.isArray(value)||Object.getPrototypeOf(value)!==Object.prototype)throw Error('Claim admission rejected: closed fields');
 const keys=Reflect.ownKeys(value);if(keys.some(key=>typeof key!=='string'||!names.includes(key)&&!optional.includes(key))||names.some(name=>!keys.includes(name))||Object.values(Object.getOwnPropertyDescriptors(value)).some(field=>!field.enumerable||!('value' in field)))reject('closed fields');
}
export function captureDraft(draft:ClaimDraft):ClaimDraft{
 if(draft?.kind==='settle_position'){
  fields(draft,['kind','market'],['allow']);
  // The valve is the only path a draft may allow; the web never offers the market-wide fallback.
  if(draft.allow===undefined)return Object.freeze({kind:draft.kind,market:address(draft.market)});
  fields(draft.allow,['valve']);if(draft.allow.valve!==true)reject('closed fields');
  return Object.freeze({kind:draft.kind,market:address(draft.market),allow:Object.freeze({valve:true as const})});
 }
 if(draft?.kind==='claim_referral'){fields(draft,['kind','recipient','amount']);u64(draft.amount);return Object.freeze({kind:draft.kind,recipient:address(draft.recipient),amount:draft.amount});}
 return reject('draft kind');
}
function copyAccount(account:WireAccount):WireAccount{
 fields(account,['address','owner','data'],['executable']);if(account.executable!==undefined&&account.executable!==false)reject('executable account');
 if(!(account.data instanceof Uint8Array)||account.data.length>16_384)reject('account bytes');
 return Object.freeze({address:address(account.address),owner:address(account.owner),data:new Uint8Array(account.data),executable:false});
}
/** Reuse the SDK proof owners; select a domain only after private profile admission. */
function requireConfirmedQuote(snapshot:NativeClaimSnapshot){
 if(snapshot.quoteCommitment!=='confirmed'||!snapshot.quoteProfile||!snapshot.quoteAdmission)return reject('confirmed quote proof');
 const profile=requireLifecycleProfile(snapshot.quoteProfile);
 if(profile.mode==='devnet')requireDevnetQuoteAccounts(snapshot.quoteAdmission,profile,Number(snapshot.contextSlot),snapshot.config,snapshot.mintAccount);
 else requireLocalRehearsalQuoteAccounts(snapshot.quoteAdmission,profile,Number(snapshot.contextSlot),snapshot.config,snapshot.mintAccount);
 if(snapshot.genesis!==profile.expectedGenesisHash||snapshot.program!==profile.programAddress||snapshot.mint!==profile.mintAddress)reject('confirmed quote pins');
 return profile;
}
export function captureNative(snapshot:NativeClaimSnapshot,draft:ClaimDraft):NativeClaimSnapshot{
 const context=['genesis','program','mint','contextSlot','blockhash','lastValidBlockHeight','blockHeight','expiresAt','config','mintAccount'];
 const names=draft.kind==='settle_position'?['marketAccount','position','destination','vault']:['ledger','recipient','referralVault'],bonus=draft.kind==='settle_position'?['claimCursor','clockUnix']:[];fields(snapshot,[...context,...names],['quoteCommitment','quoteProfile','quoteAdmission',...bonus]);
 if(snapshot.quoteCommitment!==undefined||snapshot.quoteProfile!==undefined||snapshot.quoteAdmission!==undefined)requireConfirmedQuote(snapshot);
 const copy={...snapshot,genesis:address(snapshot.genesis),program:address(snapshot.program),mint:address(snapshot.mint),blockhash:blockhash(snapshot.blockhash),config:copyAccount(snapshot.config),mintAccount:copyAccount(snapshot.mintAccount)};
 for(const name of names)(copy as unknown as Record<string,unknown>)[name]=copyAccount((snapshot as unknown as Record<string,WireAccount>)[name]!);
 if('claimCursor' in snapshot&&snapshot.claimCursor!==undefined&&snapshot.claimCursor!==null)(copy as Record<string,unknown>).claimCursor=copyAccount(snapshot.claimCursor);
 if('clockUnix' in snapshot&&snapshot.clockUnix!==undefined&&(typeof snapshot.clockUnix!=='bigint'||snapshot.clockUnix<0n||snapshot.clockUnix>=1n<<63n))reject('chain clock');
 return Object.freeze(copy);
}
export function requireLifetime(snapshot:NativeClaimSnapshot,pins:ClaimPins){
 if(snapshot.genesis!==pins.genesis||snapshot.program!==pins.program||snapshot.mint!==pins.mint)reject('chain pins');
 u64(snapshot.contextSlot);u64(snapshot.blockHeight);u64(snapshot.lastValidBlockHeight);
 if(snapshot.contextSlot===0n||snapshot.contextSlot>BigInt(Number.MAX_SAFE_INTEGER)||snapshot.blockHeight>snapshot.lastValidBlockHeight||!Number.isFinite(snapshot.expiresAt)||snapshot.expiresAt<=Date.now()||snapshot.expiresAt>Date.now()+30_000)reject('context or lifetime');
 if(snapshot.quoteCommitment!==undefined||snapshot.quoteProfile!==undefined||snapshot.quoteAdmission!==undefined)requireConfirmedQuote(snapshot);
}
/** Volatile lifetime and chain clock may advance (the program and the simulation check the clock again), but the reviewed economic bytes cannot change. */
export function economicSnapshot(snapshot:NativeClaimSnapshot){const {contextSlot,blockhash,lastValidBlockHeight,blockHeight,expiresAt,quoteProfile,quoteAdmission,...economic}=snapshot;if('clockUnix' in economic)delete (economic as {clockUnix?:bigint}).clockUnix;
 // A vacant cursor PDA (anyone can send it lamports) is no cursor: it never forces a new review.
 if('claimCursor' in economic&&economic.claimCursor!==undefined&&vacant(economic.claimCursor))(economic as {claimCursor:WireAccount|null}).claimCursor=null;return stable(economic);}
function token(account:WireAccount,key:Address,mint:Address,authority?:Address){
 owned(account,key,TOKEN_PROGRAM_ADDRESS);const codec=getTokenCodec(),value=codec.decode(account.data),encoded=codec.encode(value);
 if(!canonicalClassicSplBytes(account.data,encoded))reject('noncanonical token bytes');
 if(value.state!==1||value.mint!==mint||authority!==undefined&&value.owner!==authority)reject('classic token identity');return value;
}
const SYSTEM=address('11111111111111111111111111111111');
/** A claim cursor address the program treats as free: absent, or an empty system account. */
const vacant=(account:WireAccount|null)=>account===null||account.owner===SYSTEM&&account.data.length===0&&!account.executable;
/** FP-064: a rule-1 winner on a resolved market claims through the SDK plan; every other claim settles as today. */
function bonusRoute(market:Market,position:Position):'today'|'waiting'|'plan'{
 const value=marketBonus(market);
 if(market.status!==2||value.rule!==RULE_LATE_BONUS||value.finalState===BONUS_FINAL_FALLBACK||market.winningOutcome>=market.k||(position.shares[market.winningOutcome]??0n)===0n)return 'today';
 return value.finalState===BONUS_FINAL_PASS?'plan':'waiting';
}
/** Whether a settle claim needs rule-1 records: null for every claim that settles as today. */
export function bonusClaimNeed(draft:ClaimDraft,s:NativeClaimSnapshot):null|'waiting'|Readonly<{valveOpen:boolean;buyCount:number}>{
 if(draft.kind!=='settle_position'||!('marketAccount' in s))return null;
 const market=decodeCanonical<Market>(getMarketCodec(),s.marketAccount.data),position=decodeCanonical<Position>(getPositionCodec(),s.position.data),route=bonusRoute(market,position);
 if(route!=='plan')return route==='waiting'?route:null;
 if(typeof s.clockUnix!=='bigint')return reject('chain clock');
 return Object.freeze({valveOpen:s.clockUnix>=marketBonus(market).resolvedTs+BONUS_VALVE_SECS,buyCount:position.buyCount});
}
/** Records from the injected source: closed shapes for this market and wallet, copied before the next await. */
export function captureBonusRecords(value:unknown,market:Address,authority:Address,buyCount:number):readonly BuyRecord[]{
 fields(value,['market','authority','records']);
 if(value.market!==market||value.authority!==authority)reject('records of another market or wallet');
 const list=value.records;
 if(!Array.isArray(list)||Object.getPrototypeOf(list)!==Array.prototype||list.length>buyCount||Reflect.ownKeys(list).length!==list.length+1)reject('record list');
 return Object.freeze(Array.from(list as unknown[],record=>{
  fields(record,['outcome','since','shares','gross']);
  if(!Number.isSafeInteger(record.outcome)||!Number.isSafeInteger(record.since)||typeof record.shares!=='bigint'||typeof record.gross!=='bigint')reject('record fields');
  return Object.freeze({outcome:record.outcome as number,since:record.since as number,shares:record.shares as bigint,gross:record.gross as bigint});
 }));
}
/**
 * One step of a rule-1 claim: the first transaction of the SDK plan. A feed or a stale
 * cursor's close pays nothing; the final step pays exactly what the plan computed.
 */
export type BonusStep=Readonly<{path:'records'|'cursor'|'valve';step:number;steps:number;kind:'feed'|'close'|'final';cursor:Address;closes:boolean;winnings:bigint;cashback:bigint;planned:bigint;fed:BonusClaimProgress|null;rent:readonly Readonly<RentAccount>[]}>;
export async function admitClaim(draft:ClaimDraft,s:NativeClaimSnapshot,payer:Address,pins:ClaimPins,version:'legacy'|0,records:readonly BuyRecord[]|null=null){
 requireLifetime(s,pins);if(version!==0&&version!=='legacy')reject('message version');
 const [configPda,referralVaultPda,eventAuthority]=await Promise.all([findConfigPda({programAddress:s.program}),findReferralVaultPda({programAddress:s.program}),getProgramDerivedAddress({programAddress:s.program,seeds:[new TextEncoder().encode('__event_authority')]})]);
 owned(s.config,configPda[0],s.program);const config=decodeCanonical(getConfigCodec(),s.config.data);
 if(config.version!==1||config.bump!==configPda[1]||config.usdcMint!==s.mint||config.referralVault!==referralVaultPda[0]||config.referralVaultBump!==referralVaultPda[1])reject('Config binding');
 owned(s.mintAccount,s.mint,TOKEN_PROGRAM_ADDRESS);const mintCodec=getMintCodec(),mint=mintCodec.decode(s.mintAccount.data);if(!canonicalClassicSplBytes(s.mintAccount.data,mintCodec.encode(mint))||!mint.isInitialized||mint.decimals!==6)reject('classic mint');
 const signer=createNoopSigner(payer),common={config:configPda[0],usdcMint:s.mint,eventAuthority:eventAuthority[0],program:s.program,tokenProgram:TOKEN_PROGRAM_ADDRESS};
 let instruction,instructions:readonly Instruction[]|undefined,accounts:WireAccount[],pre,bonus:BonusStep|null=null;
 if(draft.kind==='settle_position'&&'marketAccount' in s){
  owned(s.marketAccount,draft.market,s.program);const market=decodeCanonical<Market>(getMarketCodec(),s.marketAccount.data);
  const [marketPda,positionPda,vaultPda]=await Promise.all([getProgramDerivedAddress({programAddress:s.program,seeds:[new TextEncoder().encode('market'),market.marketId]}),findPositionPda({market:draft.market,buyer:payer},{programAddress:s.program}),findVaultPda({market:draft.market},{programAddress:s.program})]);
  if(market.version!==1||market.k<2||market.k>8||marketPda[0]!==draft.market||market.bump!==marketPda[1]||market.vaultBump!==vaultPda[1]||market.status!==2&&market.status!==3)reject('terminal Market/PDA');
  owned(s.position,positionPda[0],s.program);const position=decodeCanonical<Position>(getPositionCodec(),s.position.data);
  if(position.version!==1||position.bump!==positionPda[1]||position.market!==draft.market||position.authority!==payer||position.settled)reject('original unsettled Position');
  if(s.destination.address===vaultPda[0])reject('self destination');
  const destination=token(s.destination,s.destination.address,s.mint,payer),vault=token(s.vault,vaultPda[0],s.mint,draft.market);
  const route=bonusRoute(market,position);
  if(route==='waiting')reject('bonus pass not final');
  if(route==='today')instruction=getSettlePositionInstruction({...common,market:marketPda[0],position:positionPda[0],authority:signer,vault:vaultPda[0],destination:s.destination.address},{programAddress:s.program});
  else{
   if(!('claimCursor' in s)||s.claimCursor===undefined||typeof s.clockUnix!=='bigint')return reject('claim cursor and chain clock');
   const [cursorKey]=await findClaimCursorPda({position:positionPda[0]},{programAddress:s.program}),observed=s.claimCursor;
   if(observed!==null&&observed.address!==cursorKey)reject('claim cursor address');
   const cursor=vacant(observed)?null:await claimCursorAccount(observed!,s.program,positionPda[0],payer);
   const plan=await planBonusClaim({accounts:{programAddress:s.program,config:configPda[0],market:draft.market,position:positionPda[0],authority:signer,vault:vaultPda[0],destination:s.destination.address,usdcMint:s.mint,eventAuthority:eventAuthority[0]},market,position,now:s.clockUnix,records,cursor,allow:draft.allow?.valve===true?{valve:true}:{}});
   const first=plan.transactions[0];
   if(plan.path!=='records'&&plan.path!=='cursor'&&plan.path!=='valve'||!first)return reject('rule-1 claim path');
   // Only this plan's own step shapes are admitted: a close, a feed, or a settle after at most one close.
   const kinds=first.map(ix=>ix.programAddress===s.program&&ix.data?identifyFlashpointMarketInstruction(ix.data):reject('rule-1 claim instruction')),last=kinds.at(-1);
   const closes=kinds.length===2&&kinds[0]===FlashpointMarketInstruction.CloseClaimCursor;
   let kind:BonusStep['kind'],done=0,fed:BonusClaimProgress|null=null;
   if(kinds.length===1&&last===FlashpointMarketInstruction.CloseClaimCursor)kind='close';
   else if(kinds.length===1&&last===FlashpointMarketInstruction.FeedClaimCursor){
    const feed=getFeedClaimCursorInstructionDataDecoder().decode(first[0]!.data!);kind='feed';done=Math.ceil(feed.expectedCount/BONUS_CLAIM_RECORDS);
    // The cursor after this feed: the claim over the record prefix it completes.
    fed=await feedBonusClaim(emptyBonusClaim(),records!.slice(0,feed.expectedCount+feed.records.length),bonusFrozen(market),marketBonus(market).scalars,position.buyCount);
   }else if((kinds.length===1||closes)&&(last===FlashpointMarketInstruction.SettleBonus||last===FlashpointMarketInstruction.SettleBonusValve)){kind='final';if(plan.path==='cursor'&&cursor)done=Math.ceil(cursor.count/BONUS_CLAIM_RECORDS);}
   else return reject('rule-1 claim step');
   const final=kind==='final';
   bonus=Object.freeze({path:plan.path,step:done+1,steps:done+plan.transactions.length,kind,cursor:cursorKey,closes,winnings:final?plan.winnings:0n,cashback:final?plan.cashback:0n,planned:checkedAdd(plan.winnings,plan.cashback),fed,
    rent:Object.freeze(kind==='feed'&&cursor===null?[Object.freeze({kind:'claimCursor' as const,address:cursorKey,payer,space:getClaimCursorSize()})]:[])});
   instructions=first;
  }
  accounts=[s.marketAccount,s.position,s.destination,s.vault];pre={kind:'settle_position' as const,market,position,destination,vault};
 }else if(draft.kind==='claim_referral'&&'ledger' in s){
  const ledgerPda=await findReferrerLedgerPda({referrer:payer},{programAddress:s.program});owned(s.ledger,ledgerPda[0],s.program);const ledger=decodeCanonical(getReferrerLedgerCodec(),s.ledger.data);
  if(ledger.version!==1||ledger.bump!==ledgerPda[1]||ledger.referrer!==payer||draft.amount<10_000_000n||draft.amount>ledger.balance||draft.recipient===referralVaultPda[0])reject('global referral ledger/amount');
  const recipient=token(s.recipient,draft.recipient,s.mint),vault=token(s.referralVault,referralVaultPda[0],s.mint,configPda[0]);
  instruction=getClaimReferralInstruction({...common,referrerLedger:ledgerPda[0],referrer:signer,referralVault:referralVaultPda[0],recipient:draft.recipient,amount:draft.amount},{programAddress:s.program});
  accounts=[s.ledger,s.recipient,s.referralVault];pre={kind:'claim_referral' as const,ledger,recipient,vault};
 }else return reject('snapshot kind');
 const message=appendTransactionMessageInstructions(instructions??[instruction!],setTransactionMessageLifetimeUsingBlockhash({blockhash:s.blockhash,lastValidBlockHeight:s.lastValidBlockHeight},setTransactionMessageFeePayer(payer,createTransactionMessage({version}))));
 const transaction=compileTransaction(message);
 if(Object.keys(transaction.signatures).join('|')!==payer||transaction.signatures[payer]!==null)reject('sole original signer');
 return {transaction,messageBytes:transaction.messageBytes,accounts,pre,bonus};
}
type Admitted=Awaited<ReturnType<typeof admitClaim>>;
const sameExcept=(a:object,b:object,names:readonly string[])=>{const omit=(v:object)=>Object.fromEntries(Object.entries(v).filter(([key])=>!names.includes(key)));if(stable(omit(a))!==stable(omit(b)))reject('unexpected post-state field');};
const delta=(after:bigint,before:bigint)=>{u64(after);u64(before);if(after<before)reject('negative counter delta');return after-before;};
export function simulationRequest(admitted:Admitted,snapshot:NativeClaimSnapshot,wireBase64:string):SimulationRequest{
 if(snapshot.quoteCommitment!==undefined)requireConfirmedQuote(snapshot);
 return {method:'simulateTransaction',params:[wireBase64,{encoding:'base64',sigVerify:false,innerInstructions:true,commitment:snapshot.quoteCommitment??'finalized',replaceRecentBlockhash:false,minContextSlot:Number(snapshot.contextSlot),accounts:{encoding:'base64',addresses:[...admitted.accounts.map(a=>a.address),...(admitted.bonus?[admitted.bonus.cursor]:[])]}}]};
}
export async function claimPoststate(admitted:Admitted,draft:ClaimDraft,snapshot:NativeClaimSnapshot,response:SimulationResponse){
 const returnedAccounts=response?.value?.accounts,bonus=admitted.bonus;
 if(!Number.isSafeInteger(response?.context?.slot)||response.context.slot<Number(snapshot.contextSlot)||response.value?.err!==null||!Array.isArray(returnedAccounts)||returnedAccounts.length!==admitted.accounts.length+(bonus?1:0))throw Error('Claim admission rejected: simulation context/accounts/error');
 // A rule-1 step also simulates its claim cursor; a closed one may come back as null or an empty system account.
 let cursorAfter:WireAccount|null=null;
 if(bonus){const value=returnedAccounts[admitted.accounts.length]!;if(value!==null){cursorAfter=rpcAccount(bonus.cursor,value);if(encodeBase64(cursorAfter.data)!==value.data[0])reject('returned canonical bytes');}}
 const accounts=returnedAccounts.slice(0,admitted.accounts.length).map((value,i)=>{const expected=admitted.accounts[i]!;const parsed=rpcAccount(expected.address,value);if(!value||encodeBase64(parsed.data)!==value.data[0])reject('returned canonical bytes');owned(parsed,expected.address,expected.owner);return parsed;});
 const pre=admitted.pre;let winnings=0n,cashback=0n,refund=0n,amount=0n,recipient:string,account:string,ledgerBalance:bigint|null=null;
 if(pre.kind==='settle_position'&&draft.kind==='settle_position'){
  const market=decodeCanonical(getMarketCodec(),accounts[0]!.data),position=decodeCanonical(getPositionCodec(),accounts[1]!.data),destination=token(accounts[2]!,admitted.accounts[2]!.address,snapshot.mint),vault=token(accounts[3]!,admitted.accounts[3]!.address,snapshot.mint);
  if(bonus&&bonus.kind!=='final'){
   // A feed or a stale cursor's close pays nothing: only the cursor and the market's event sequence move.
   sameExcept(pre.position,position,[]);sameExcept(pre.destination,destination,[]);sameExcept(pre.vault,vault,[]);sameExcept(pre.market,market,['eventSeq']);
   if(market.eventSeq!==checkedAdd(pre.market.eventSeq,1n))reject('event sequence');
   if(bonus.kind==='close'){if(!vacant(cursorAfter))reject('claim cursor not closed');}
   else{
    if(vacant(cursorAfter)||cursorAfter!.data.length!==getClaimCursorSize())reject('claim cursor not fed');
    const fed=await claimCursorAccount(cursorAfter!,snapshot.program,admitted.accounts[1]!.address,position.authority),expected=bonus.fed!;
    if(fed.count!==expected.count||fed.adjustment!==expected.adjustment||fed.winningShares!==expected.winningShares||fed.chain.length!==32||fed.chain.some((byte,i)=>byte!==expected.chain[i]))reject('claim cursor differs from the plan');
   }
  }else{
  sameExcept(pre.position,position,['settled']);if(!position.settled)reject('settled transition');sameExcept(pre.market,market,['paidWinnings','paidCashback','paidRefunds','eventSeq']);
  // A close of a stale cursor in the same transaction is one more event.
  if(market.eventSeq!==checkedAdd(pre.market.eventSeq,bonus?.closes?2n:1n))reject('event sequence');
  winnings=delta(market.paidWinnings,pre.market.paidWinnings);cashback=delta(market.paidCashback,pre.market.paidCashback);refund=delta(market.paidRefunds,pre.market.paidRefunds);
  if(pre.market.status===2?refund!==0n:winnings!==0n||cashback!==0n||refund!==pre.position.grossPaid)reject('terminal payout kind');amount=checkedAdd(checkedAdd(winnings,cashback),refund);
  sameExcept(pre.destination,destination,['amount']);sameExcept(pre.vault,vault,['amount']);if(delta(destination.amount,pre.destination.amount)!==amount||delta(pre.vault.amount,vault.amount)!==amount)reject('settlement SPL delta');
  // A rule-1 claim pays exactly what the SDK plan computed and leaves no cursor behind.
  if(bonus&&(winnings!==bonus.winnings||cashback!==bonus.cashback||!vacant(cursorAfter)))reject('rule-1 payout differs from the plan');
  }
  recipient=admitted.accounts[2]!.address;account=admitted.accounts[1]!.address;
 }else if(pre.kind==='claim_referral'&&draft.kind==='claim_referral'){
  const ledger=decodeCanonical(getReferrerLedgerCodec(),accounts[0]!.data),recipientToken=token(accounts[1]!,draft.recipient,snapshot.mint),vault=token(accounts[2]!,admitted.accounts[2]!.address,snapshot.mint);
  sameExcept(pre.ledger,ledger,['balance','claimedTotal','seq']);if(delta(pre.ledger.balance,ledger.balance)!==draft.amount||delta(ledger.claimedTotal,pre.ledger.claimedTotal)!==draft.amount||ledger.seq!==checkedAdd(pre.ledger.seq,1n))reject('referral ledger delta');
  sameExcept(pre.recipient,recipientToken,['amount']);sameExcept(pre.vault,vault,['amount']);if(delta(recipientToken.amount,pre.recipient.amount)!==draft.amount||delta(pre.vault.amount,vault.amount)!==draft.amount)reject('referral SPL delta');
  amount=draft.amount;recipient=draft.recipient;account=admitted.accounts[0]!.address;ledgerBalance=pre.ledger.balance;
 }else return reject('post-state kind');
 return Object.freeze({kind:draft.kind,amount,winnings,cashback,refund,recipient,account,ledgerBalance,contextSlot:BigInt(response.context.slot),poststate:bonus?[...accounts,cursorAfter]:accounts});
}
