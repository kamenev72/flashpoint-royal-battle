/** Web Buy admission: native generated instructions and final-message SOL debits. */
import {address,createNoopSigner,getProgramDerivedAddress,type Instruction,type ReadonlyUint8Array} from '@solana/kit';
import {buildUnsignedBuy,getBuyInstruction,getBuyInstructionDataDecoder,getMarketDecoder,getOpenPositionInstruction,getOpenReferralAccrualInstruction,findConfigPda,findPositionPda,findVaultPda,findReferralAccrualPda,getPositionSize,getReferralAccrualSize,type BuiltBuy,type BuyPreState} from '@flashpoint/client';

export type RentAccount={kind:'position'|'referralAccrual'|'market'|'activeSlot'|'marketVault'|'claimCursor';address:string;payer:string;space:number};
export type MandatoryDebitsRequest=Readonly<{messageBase64:string;messageSha256:string;payer:string;genesis:string;minContextSlot:bigint;rentAccounts:readonly Readonly<RentAccount>[]}>;
export type RentAccountProof=RentAccount&{exists:boolean;owner:string|null;executable:boolean;dataLength:number;lamports:bigint;rentMinimum:bigint|null};
export type MandatoryDebitsResponse={messageSha256:string;payer:string;genesis:string;fee:{contextSlot:bigint;value:bigint|null};accounts:{contextSlot:bigint;payerLamports:bigint|null;rentAccounts:RentAccountProof[]}};
export const U64_MAX=(1n<<64n)-1n;
const SYSTEM='11111111111111111111111111111111';
// Object field order is not economics; instruction/account array order remains significant.
export const stable=(value:unknown):string=>JSON.stringify(value,(_,v)=>typeof v==='bigint'?v.toString():v&&typeof v==='object'&&!Array.isArray(v)?Object.fromEntries(Object.entries(v).sort(([a],[b])=>a<b?-1:a>b?1:0)):v);
function reject(reason:string):never{throw Error('Purchase admission rejected: '+reason);}
const bytesEqual=(a:ReadonlyUint8Array,b:ReadonlyUint8Array)=>a.length===b.length&&a.every((v,i)=>v===b[i]);
function plainAddress(value:unknown):ReturnType<typeof address>{
 const candidate=typeof value==='string'?value:value&&typeof value==='object'&&'address' in value?value.address:null;
 if(typeof candidate!=='string')reject('account address');return address(candidate);
}
function instructionSnapshot(ix:Instruction){return {programAddress:ix.programAddress,accounts:ix.accounts?.map(a=>({address:a.address,role:a.role})),data:ix.data?new Uint8Array(ix.data):undefined};}
function sameInstruction(actual:ReturnType<typeof instructionSnapshot>,expected:Instruction):boolean {
 return actual.programAddress===expected.programAddress&&stable(actual.accounts)===stable(expected.accounts?.map(a=>({address:a.address,role:a.role})))&&!!actual.data&&!!expected.data&&bytesEqual(actual.data,expected.data);
}
/** Snapshot caller data before deriving PDAs; never reuse caller AccountMeta roles. */
export async function canonicalBuy(build:BuiltBuy,preState:BuyPreState,selected:string):Promise<{build:BuiltBuy;rentAccounts:RentAccount[]}> {
 const input=build.input,program=plainAddress(input.programAddress),payer=plainAddress(selected),ix=getBuyInstruction(input.buy,{programAddress:program});
 const actualBuy=instructionSnapshot(ix),setup=(input.setupInstructions??[]).map(instructionSnapshot),args=getBuyInstructionDataDecoder().decode(ix.data);
 const keys=ix.accounts.map(a=>plainAddress(a.address)),referrer=args.referrer.__option==='Some'?plainAddress(args.referrer.value):null;
 const captured={message:new Uint8Array(build.messageBytes),transactionMessage:new Uint8Array(build.transaction.messageBytes),wire:build.wireBase64,buyIndex:build.buyIndex,accountKeys:[...build.accountKeys],signatures:Object.entries(build.transaction.signatures).map(([a,s])=>[a,s===null?null:new Uint8Array(s)]),version:input.version,blockhash:input.blockhash,lastValidBlockHeight:input.lastValidBlockHeight};
 if(plainAddress(input.feePayer)!==payer||keys[3]!==payer||keys[10]!==program||keys[7]!=='TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA')reject('selected wallet roles');
 if(captured.version!=='legacy'&&captured.version!==0)reject('message version');
 const market=getMarketDecoder().decode(preState.market.data),marketId=new Uint8Array(market.marketId);
 const [marketPda,config,position,vault,eventAuthority,referral]=await Promise.all([
  getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('market'),marketId]}),findConfigPda({programAddress:program}),findPositionPda({market:keys[1]!,buyer:payer},{programAddress:program}),findVaultPda({market:keys[1]!},{programAddress:program}),getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('__event_authority')]}),referrer?findReferralAccrualPda({market:keys[1]!,referrer},{programAddress:program}):Promise.resolve(null)
 ]);
 if(keys[0]!==config[0]||keys[1]!==marketPda[0]||keys[2]!==position[0]||keys[5]!==vault[0]||keys[9]!==eventAuthority[0]||keys[8]!== (referral?.[0]??program)||preState.market.address!==keys[1]||preState.market.owner!==program)reject('canonical PDA');
 const signer=createNoopSigner(payer),instructions:Instruction[]=[],rentAccounts:RentAccount[]=[];
 if(preState.position===null){instructions.push(getOpenPositionInstruction({payer:signer,market:keys[1]!,authority:payer,position:position[0]},{programAddress:program}));rentAccounts.push({kind:'position',address:position[0],payer,space:getPositionSize()});}
 if(referral&&!preState.referralAccrual){instructions.push(getOpenReferralAccrualInstruction({payer:signer,market:keys[1]!,referrer:referrer!,referralAccrual:referral[0]},{programAddress:program}));rentAccounts.push({kind:'referralAccrual',address:referral[0],payer,space:getReferralAccrualSize()});}
 const buy={config:config[0],market:marketPda[0],position:position[0],buyer:signer,buyerToken:keys[4]!,vault:vault[0],usdcMint:keys[6]!,eventAuthority:eventAuthority[0],program,outcome:args.outcome,gross:args.gross,minShares:args.minShares,expectedEpoch:args.expectedEpoch,clientIntentId:new Uint8Array(args.clientIntentId),referrer,referralAccrual:referral?.[0]};
 const expected=getBuyInstruction(buy,{programAddress:program});
 if(setup.length!==instructions.length||setup.some((instruction,i)=>!sameInstruction(instruction,instructions[i]!))||!sameInstruction(actualBuy,expected))reject('canonical instruction list');
 const rebuilt=buildUnsignedBuy({buy,programAddress:program,setupInstructions:instructions,version:captured.version,blockhash:captured.blockhash,lastValidBlockHeight:captured.lastValidBlockHeight,feePayer:payer});
 if(!bytesEqual(captured.message,rebuilt.messageBytes)||!bytesEqual(captured.transactionMessage,rebuilt.messageBytes)||captured.wire!==rebuilt.wireBase64||captured.buyIndex!==rebuilt.buyIndex||stable(captured.accountKeys)!==stable(rebuilt.accountKeys)||captured.signatures.length!==1||captured.signatures[0]?.[0]!==payer||captured.signatures[0]?.[1]!==null)reject('canonical compiled message');
 return {build:rebuilt,rentAccounts};
}
function fields(value:unknown,names:readonly string[]):asserts value is Record<string,unknown>{
 if(!value||typeof value!=='object'||Array.isArray(value)||Object.getPrototypeOf(value)!==Object.prototype)reject('closed debit fields');
 const keys=Reflect.ownKeys(value);
 if(keys.some(key=>typeof key!=='string')||keys.map(String).sort().join('|')!==[...names].sort().join('|')||Object.values(Object.getOwnPropertyDescriptors(value)).some(field=>!field.enumerable||!('value' in field)))reject('closed debit fields');
}
export function u64(value:unknown):asserts value is bigint {if(typeof value!=='bigint'||value<0n||value>U64_MAX)reject('u64 debit or context');}
function nullableU64(value:unknown):asserts value is bigint|null {if(value!==null)u64(value);}
export function checkedAdd(a:bigint,b:bigint){u64(a);u64(b);const total=a+b;u64(total);return total;}
/** Slot/balance are volatile; all native rent footprint and economic fields are reviewed. */
export function mandatoryDebits(request:MandatoryDebitsRequest,response:unknown){
 fields(response,['messageSha256','payer','genesis','fee','accounts']);
 if(response.messageSha256!==request.messageSha256||response.payer!==request.payer||response.genesis!==request.genesis)reject('native debit binding');
 fields(response.fee,['contextSlot','value']);fields(response.accounts,['contextSlot','payerLamports','rentAccounts']);
 for(const slot of [response.fee.contextSlot,response.accounts.contextSlot]){u64(slot);if(slot<request.minContextSlot)reject('native debit context');}
 nullableU64(response.fee.value);nullableU64(response.accounts.payerLamports);
 const accounts=response.accounts.rentAccounts;if(!Array.isArray(accounts)||accounts.length!==request.rentAccounts.length)reject('rent footprint');
 let rent:bigint|null=0n;
 for(let i=0;i<accounts.length;i++){
  const a=accounts[i],expected=request.rentAccounts[i]!;
  fields(a,['kind','address','payer','space','exists','owner','executable','dataLength','lamports','rentMinimum']);
  if(a.kind!==expected.kind||a.address!==expected.address||a.payer!==expected.payer||a.space!==expected.space||!Number.isSafeInteger(a.space))reject('rent identity');
  if(typeof a.exists!=='boolean'||typeof a.executable!=='boolean'||!Number.isSafeInteger(a.dataLength)||a.dataLength!==0||a.executable!==false)reject('vacant rent target');
  u64(a.lamports);nullableU64(a.rentMinimum);
  if(a.exists?(a.owner!==SYSTEM):(a.owner!==null||a.lamports!==0n))reject('missing or prefunded rent target');
  if(a.rentMinimum===null)rent=null;else if(rent!==null)rent=checkedAdd(rent,a.rentMinimum>a.lamports?a.rentMinimum-a.lamports:0n);
 }
 const fee=response.fee.value as bigint|null,balance=response.accounts.payerLamports as bigint|null;
 const total=fee===null||rent===null||balance===null?null:checkedAdd(fee,rent);
 return {fee,rent,balance,total,economics:stable({fee,rent,footprint:accounts,total})};
}
