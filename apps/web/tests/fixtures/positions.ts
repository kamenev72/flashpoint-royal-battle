/** Synthetic canonical native accounts and RAM-only signer; no RPC or program formula. */
import {address,blockhash,getBase58Decoder,getCompiledTransactionMessageDecoder,getProgramDerivedAddress,getTransactionDecoder,getTransactionEncoder,signBytes,type Address,type ReadonlyUint8Array} from '@solana/kit';
import * as sdk from '@flashpoint/client';
import vectors from '../../../../clients/ts/tests/fixtures/abi-vectors.json';
import {createClaimRuntime,type ClaimDraft,type ClaimPorts,type NativeClaimSnapshot} from '../../src/claims/claim-runtime';
import type {MandatoryDebitsRequest,MandatoryDebitsResponse} from '../../src/purchases/purchase-admission';
export const claimKey=(n:number)=>address(getBase58Decoder().decode(new Uint8Array(32).fill(n)));
const vector=(name:string)=>Uint8Array.from(Buffer.from(vectors.vectors.find(v=>v.category==='account'&&v.name===name)!.hex,'hex'));
export const wire=(address:Address,owner:Address,data:ReadonlyUint8Array):sdk.WireAccount=>({address,owner,data:new Uint8Array(data),executable:false});
export const returned=(a:sdk.WireAccount)=>({owner:a.owner,data:[Buffer.from(a.data).toString('base64'),'base64'] as [string,string],executable:false});
export function deferred<T>(){let resolve!:(value:T)=>void;const promise=new Promise<T>(yes=>{resolve=yes;});return {promise,resolve};}
export async function claimFixture(kind:'winner'|'cashback'|'zero'|'void'|'referral'='winner',version:'legacy'|0=0){
 const pair=await crypto.subtle.generateKey({name:'Ed25519'},false,['sign','verify']);
 const payer=address(getBase58Decoder().decode(new Uint8Array(await crypto.subtle.exportKey('raw',pair.publicKey))));
 const program=claimKey(1),mint=claimKey(3),destination=claimKey(4),genesis=claimKey(8);
 const marketBase=sdk.getMarketDecoder().decode(vector('Market'));
 const [market,marketBump]=await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('market'),marketBase.marketId]});
 const [position,positionBump]=await sdk.findPositionPda({market,buyer:payer},{programAddress:program});
 const [vault,vaultBump]=await sdk.findVaultPda({market},{programAddress:program});
 const [config,configBump]=await sdk.findConfigPda({programAddress:program});
 const [ledger,ledgerBump]=await sdk.findReferrerLedgerPda({referrer:payer},{programAddress:program});
 const [referralVault,referralVaultBump]=await sdk.findReferralVaultPda({programAddress:program});
 const token=(owner:Address,amount:bigint)=>({mint,owner,amount,delegate:null,state:1,isNative:null,delegatedAmount:0n,closeAuthority:null});
 const configData={...sdk.getConfigDecoder().decode(vector('Config')),version:1,bump:configBump,usdcMint:mint,referralVault,referralVaultBump};
 const pm={...marketBase,version:1,bump:marketBump,vaultBump,status:kind==='void'?3:2,k:2,eventSeq:4n,paidWinnings:11n,paidCashback:2n,paidRefunds:3n,winningOutcome:0,sWinner:50n};
 const pp={version:1,bump:positionBump,market,authority:payer,rentRefundTo:payer,shares:[25n,0n,0n,0n,0n,0n,0n,0n],grossPaid:200_000_001n,cashbackAccrued:1_000_001n,buyCount:2,settled:false,reserved:new Uint8Array(64)};
 const ld={version:1,bump:ledgerBump,referrer:payer,balance:10_000_000n,claimedTotal:19n,seq:5n,rentRefundTo:payer,autoPolicy:new Uint8Array(96),reserved:new Uint8Array(32)};
 const context={genesis,program,mint,contextSlot:9n,blockhash:blockhash(claimKey(7)),lastValidBlockHeight:200n,blockHeight:100n,expiresAt:Date.now()+30_000,config:wire(config,program,sdk.getConfigEncoder().encode(configData)),mintAccount:wire(mint,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getMintCodec().encode({mintAuthority:null,supply:4_000_000_000n,decimals:6,isInitialized:true,freezeAuthority:null}))};
 let snapshot:NativeClaimSnapshot=kind==='referral'?{...context,ledger:wire(ledger,program,sdk.getReferrerLedgerEncoder().encode(ld)),recipient:wire(destination,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(claimKey(99),123n))),referralVault:wire(referralVault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(config,1_000_000_000n)))}:{...context,marketAccount:wire(market,program,sdk.getMarketEncoder().encode(pm)),position:wire(position,program,sdk.getPositionEncoder().encode(pp)),destination:wire(destination,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(payer,123n))),vault:wire(vault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(market,1_000_000_000n)))};
 const winnings=kind==='winner'?100_000_003n:0n,cashback=kind==='winner'||kind==='cashback'?1_000_001n:0n,refund=kind==='void'?200_000_001n:0n;
 const total=kind==='referral'?10_000_000n:winnings+cashback+refund;
 const accounts=kind==='referral'?[wire(ledger,program,sdk.getReferrerLedgerEncoder().encode({...ld,balance:0n,claimedTotal:10_000_019n,seq:6n})),wire(destination,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(claimKey(99),10_000_123n))),wire(referralVault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(config,990_000_000n)))]:[wire(market,program,sdk.getMarketEncoder().encode({...pm,paidWinnings:11n+winnings,paidCashback:2n+cashback,paidRefunds:3n+refund,eventSeq:5n})),wire(position,program,sdk.getPositionEncoder().encode({...pp,settled:true})),wire(destination,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(payer,123n+total))),wire(vault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(market,1_000_000_000n-total)))];
 const response:sdk.SimulationResponse={context:{slot:10},value:{err:null,accounts:accounts.map(returned),innerInstructions:[]}};
 const draft:ClaimDraft=kind==='referral'?{kind:'claim_referral',recipient:destination,amount:10_000_000n}:{kind:'settle_position',market};
 let signs=0,reserves=0,commits=0,sends=0;
 let nativeWait:Promise<void>|undefined,debitWait:Promise<void>|undefined,reserveWait:Promise<void>|undefined,signWait:Promise<void>|undefined;
 let duringReserve=()=>{},duringSign=()=>{};let sendThrows=false;
 const sent:Uint8Array[]=[],requests:sdk.SimulationRequest[]=[],debitRequests:MandatoryDebitsRequest[]=[];
 const rows=new Map<string,sdk.JournalRecord>();
 const wallet:sdk.SignOnlyWallet={address:payer,signTransaction:async bytes=>{signs++;duringSign();if(signWait)await signWait;const tx=getTransactionDecoder().decode(bytes);return new Uint8Array(getTransactionEncoder().encode({...tx,signatures:{[payer]:await signBytes(pair.privateKey,tx.messageBytes)}}));}};
 let selected:sdk.SignOnlyWallet|null=wallet;
 const journal:sdk.JournalPort={reserve:async binding=>{reserves++;const result=sdk.reserveJournalAdmission(binding,[...rows.values()]);rows.set(result.record.id,result.record);duringReserve();if(reserveWait)await reserveWait;return result;},get:async id=>rows.get(id)??null,list:async()=>[...rows.values()],commitSigned:async(id,revision,packet,digest)=>{commits++;const result=sdk.commitJournalSigned(rows.get(id)!,revision,packet,digest);rows.set(id,result);return result;},transition:async(id,revision,state,status)=>{const result=sdk.transitionJournal(rows.get(id)!,revision,state,status);rows.set(id,result);return result;}};
 const rpc:sdk.OperationRpcPort={getGenesisHash:async()=>genesis,sendTransaction:async bytes=>{if(!rows.size||![...rows.values()].some(r=>r.packet))throw Error('send before durable packet');sends++;sent.push(new Uint8Array(bytes));if(sendThrows)throw Error('lost response');const tx=getTransactionDecoder().decode(bytes);return getBase58Decoder().decode(tx.signatures[payer]!);},getSignatureStatus:async()=>null};
 let debitChange=(proof:MandatoryDebitsResponse)=>{};let simulate:((request:sdk.SimulationRequest)=>Promise<sdk.SimulationResponse>)|undefined;
 // Rent targets come back vacant at a synthetic rent minimum; claims without rent targets see none.
 const ports:ClaimPorts={journal,rpc,getWallet:()=>selected,getNativeState:async()=>{if(nativeWait)await nativeWait;return snapshot;},simulation:async request=>{requests.push(structuredClone(request));return simulate?simulate(request):response;},getMandatoryDebits:async request=>{debitRequests.push(structuredClone(request));const proof:MandatoryDebitsResponse={messageSha256:request.messageSha256,payer:request.payer,genesis:request.genesis,fee:{contextSlot:request.minContextSlot,value:5000n},accounts:{contextSlot:request.minContextSlot,payerLamports:100000n,rentAccounts:request.rentAccounts.map(target=>({...target,exists:false,owner:null,executable:false,dataLength:0,lamports:0n,rentMinimum:50_000n}))}};debitChange(proof);if(debitWait)await debitWait;return proof;},version};
 const expected={genesis,program,mint};
 const runtime=createClaimRuntime(ports,expected);
 return {runtime,ports,expected,draft,snapshot,response,accounts,pm,pp,ld,token,payer,wallet,requests,debitRequests,rows,sent,total,winnings,cashback,refund,counts:()=>({signs,reserves,commits,sends}),snapshotNow:()=>snapshot,setSnapshot:(value:NativeClaimSnapshot)=>{snapshot=value;},setSimulate:(value:typeof simulate)=>{simulate=value;},setWallet:(value:sdk.SignOnlyWallet|null)=>{selected=value;},setNativeWait:(value:Promise<void>)=>{nativeWait=value;},setDebitWait:(value:Promise<void>)=>{debitWait=value;},setReserveWait:(value:Promise<void>)=>{reserveWait=value;},setSignWait:(value:Promise<void>)=>{signWait=value;},setDuringReserve:(value:()=>void)=>{duringReserve=value;},setDuringSign:(value:()=>void)=>{duringSign=value;},setDebitChange:(value:typeof debitChange)=>{debitChange=value;},loseSend:()=>{sendThrows=true;}};
}
export const BONUS_RESOLVED_TS=1_800_001_600n;
/**
 * FP-064: a resolved rule-1 market and the fixture wallet's winning position with `count`
 * buy records. The simulation applies the message's own rule-1 instructions with the SDK
 * formulas, as the program would; `land` makes the last simulated post-state the chain.
 */
export async function bonusClaimFixture(count=2,options:Readonly<{finalState?:number;clockUnix?:bigint}>={}){
 const f=await claimFixture('winner');if(!('marketAccount' in f.snapshot))throw Error('fixture');
 const program=f.expected.program,base=f.snapshot;
 const records:sdk.BuyRecord[]=Array.from({length:count},(_,i)=>({outcome:i%3===2?1:0,since:10+i*7,shares:1_000_000n+BigInt(i)*1_000n,gross:400_000n+BigInt(i)*100n}));
 const other:sdk.BuyRecord={outcome:0,since:5,shares:5_000_000n,gross:2_000_000n};
 const sum=(outcome:number)=>records.filter(r=>r.outcome===outcome).reduce((total,r)=>total+r.shares,0n);
 const finalState=options.finalState??sdk.BONUS_FINAL_PASS,scalars=finalState===sdk.BONUS_FINAL_PASS?{tau:sdk.BONUS_ONE/5n,k:0n,lam:sdk.BONUS_ONE/2000n}:{tau:0n,k:0n,lam:0n};
 const pm={...f.pm,rFinal:900_000_000n,sWinner:sum(0)+other.shares,cashbackAccrued:10_000_000n,buyCount:BigInt(count+1),reserved:sdk.encodeMarketBonus({rule:1,finalState,openSecs:1000,lastResumeTs:0n,resolvedTs:BONUS_RESOLVED_TS,buyChain:await sdk.bonusChainOf([...records,other]),scalars})};
 const pp={...f.pp,shares:[sum(0),sum(1),0n,0n,0n,0n,0n,0n],grossPaid:records.reduce((total,r)=>total+r.gross,0n),buyCount:count,reserved:sdk.encodePositionChain(await sdk.bonusChainOf(records))};
 const [cursor,cursorBump]=await sdk.findClaimCursorPda({position:base.position.address},{programAddress:program});
 f.setSnapshot({...base,marketAccount:wire(base.marketAccount.address,program,sdk.getMarketEncoder().encode(pm)),position:wire(base.position.address,program,sdk.getPositionEncoder().encode(pp)),claimCursor:null,clockUnix:options.clockUnix??BONUS_RESOLVED_TS+100n});
 const settleSnapshot=()=>{const s=f.snapshotNow();if(!('marketAccount' in s))throw Error('fixture');return s;};
 let source:sdk.BonusRecordsSource['walletRecords']=async(market,authority)=>({market,authority,records});
 let landing:readonly (sdk.WireAccount|null)[]|null=null;
 const cursorAccount=(value:sdk.BonusClaimProgress)=>wire(cursor,program,sdk.getClaimCursorEncoder().encode({version:1,bump:cursorBump,position:base.position.address,authority:f.payer,chain:value.chain,count:value.count,adjustment:value.adjustment,winningShares:value.winningShares,reserved:new Uint8Array(32)}));
 // The program, in miniature: the message's rule-1 instructions in order, with the SDK's formulas.
 async function apply(request:sdk.SimulationRequest){
  const s=settleSnapshot(),message=getCompiledTransactionMessageDecoder().decode(getTransactionDecoder().decode(sdk.decodeBase64(request.params[0])).messageBytes);
  if(message.version!==0&&message.version!=='legacy')throw Error('legacy or v0 claim');
  let market=sdk.getMarketDecoder().decode(s.marketAccount.data),position=sdk.getPositionDecoder().decode(s.position.data),destination=sdk.getTokenCodec().decode(s.destination.data),vault=sdk.getTokenCodec().decode(s.vault.data);
  const open=s.claimCursor&&s.claimCursor.owner===program?sdk.getClaimCursorDecoder().decode(s.claimCursor.data):null;
  let progress:sdk.BonusClaimProgress|null=open&&{chain:new Uint8Array(open.chain),count:open.count,adjustment:open.adjustment,winningShares:open.winningShares};
  const frozen=sdk.bonusFrozen(market),value=sdk.marketBonus(market),winning=position.shares[market.winningOutcome]!;
  const pay=(winnings:bigint)=>{const total=winnings+position.cashbackAccrued;market={...market,paidWinnings:market.paidWinnings+winnings,paidCashback:market.paidCashback+position.cashbackAccrued,eventSeq:market.eventSeq+1n};position={...position,settled:true};destination={...destination,amount:destination.amount+total};vault={...vault,amount:vault.amount-total};progress=null;};
  for(const instruction of message.instructions){
   if(message.staticAccounts[instruction.programAddressIndex]!==program||!instruction.data)throw Error('unexpected instruction');
   const kind=sdk.identifyFlashpointMarketInstruction(instruction.data);
   if(kind===sdk.FlashpointMarketInstruction.CloseClaimCursor){progress=null;market={...market,eventSeq:market.eventSeq+1n};}
   else if(kind===sdk.FlashpointMarketInstruction.FeedClaimCursor){progress=await sdk.feedBonusClaim(progress??sdk.emptyBonusClaim(),sdk.getFeedClaimCursorInstructionDataDecoder().decode(instruction.data).records,frozen,value.scalars,position.buyCount);market={...market,eventSeq:market.eventSeq+1n};}
   else if(kind===sdk.FlashpointMarketInstruction.SettleBonus){const fed=await sdk.feedBonusClaim(progress??sdk.emptyBonusClaim(),sdk.getSettleBonusInstructionDataDecoder().decode(instruction.data).records,frozen,value.scalars,position.buyCount);pay(sdk.finishBonusClaim(fed,sdk.positionChain(1,position),position.buyCount,winning,frozen));}
   else if(kind===sdk.FlashpointMarketInstruction.SettleBonusValve)pay(sdk.bonusValveWinnings(winning,position.buyCount,frozen,value.scalars.tau));
   else throw Error('unexpected rule-1 instruction '+kind);
  }
  return [wire(s.marketAccount.address,program,sdk.getMarketEncoder().encode(market)),wire(s.position.address,program,sdk.getPositionEncoder().encode(position)),wire(s.destination.address,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(destination)),wire(s.vault.address,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(vault)),progress?cursorAccount(progress):null] as const;
 }
 let tamper=(accounts:(sdk.WireAccount|null)[]):(sdk.WireAccount|null)[]=>accounts;
 f.setSimulate(async request=>{const accounts=tamper([...await apply(request)]);landing=accounts;return {context:{slot:10},value:{err:null,accounts:accounts.map(a=>a?returned(a):null),innerInstructions:[]}};});
 const runtime=createClaimRuntime({...f.ports,bonusRecords:{walletRecords:(market,authority)=>source(market,authority)}},f.expected);
 const finalize=(id:string)=>{const row=f.rows.get(id)!;f.rows.set(id,sdk.validateJournalRecord({...row,revision:row.revision+1,state:'finalized',progress:'finalized',status:{commitment:'finalized',slot:'11',error:null}}));};
 return {...f,runtime,records,pm,pp,cursor,cursorBump,cursorAccount,settleSnapshot,
  setRecords:(value:typeof source)=>{source=value;},setTamper:(value:typeof tamper)=>{tamper=value;},
  /** The last simulated step landed and its journal row is final. */
  land:(id?:string)=>{const [market,position,destination,vault,claimCursor]=landing!;f.setSnapshot({...settleSnapshot(),marketAccount:market!,position:position!,destination:destination!,vault:vault!,claimCursor:claimCursor??null});if(id)finalize(id);}};
}
