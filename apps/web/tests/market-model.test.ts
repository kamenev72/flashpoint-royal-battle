import {test,expect} from 'vitest';
import {admissionReason,acceptSnapshot,marketModel,admitChainMarket} from '../src/markets/market-model';
import {getMarketDecoder,getMarketEncoder,type ImmutableTerms} from '@flashpoint/client';
import {address,getProgramDerivedAddress} from '@solana/kit';
import vectors from '../../../clients/ts/tests/fixtures/abi-vectors.json';
const terms:ImmutableTerms={question:'Question',period:'Half 1',rules:'Rules',outcomes:[{index:0,label:'Yes'},{index:1,label:'No'}],score:[1,0],evidence:'tracking-only',termsHash:'aa'.repeat(32),marketId:'bb'.repeat(32)};
test('unknown_not_zero_and_chain_admission_survives_service_outage',()=>{
 expect(admissionReason(null)).toBeTruthy();
 const chain={terms,status:0,contextSlot:10n,epoch:0,genesis:'genesis',sourceHealthy:true,expiresAt:Date.now()+10_000};
 expect(admissionReason(chain)).toBeNull();expect(marketModel(terms,null,chain).admissionReason).toBeNull();
 expect(marketModel(null,null,null).status).toBe('UNKNOWN');expect(marketModel(null,null,null).score).toBeNull();
 expect(admissionReason({...chain,status:1})).toBeTruthy();expect(admissionReason({...chain,expiresAt:0})).toBeTruthy();
});
test('late_old_snapshot_ignored',()=>{
 const request={marketId:'new',generation:2};
 expect(acceptSnapshot(request,{marketId:'old',generation:1})).toBe(false);
 expect(acceptSnapshot(request,{marketId:'new',generation:1})).toBe(false);
 expect(acceptSnapshot(request,{marketId:'new',generation:2})).toBe(true);
});
test('native_deadline_allows_equality_and_closes_only_the_next_slot',async()=>{
 const program=address('2Z8MztqSvMRviBUCsKcPWWbiGvtjeLhnNZ9QuzPVVbat');
 const vector=vectors.vectors.find(v=>v.category==='account'&&v.name==='Market')!;
 const base=getMarketDecoder().decode(new Uint8Array(Buffer.from(vector.hex,'hex')));
 const [market,bump]=await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('market'),base.marketId]});
 const selected={...terms,marketId:Buffer.from(base.marketId).toString('hex'),termsHash:Buffer.from(base.termsHash).toString('hex')};
 const read=(contextSlot:bigint,status:0|1|2|3=0,admissionDeadlineSlot=100n)=>{
  const account={address:market,owner:program,data:new Uint8Array(getMarketEncoder().encode({...base,version:1,k:2,bump,status,admissionDeadlineSlot}))};
  return admitChainMarket({account,program,terms:selected,genesis:'local',contextSlot,sourceHealthy:true,expiresAt:Date.now()+10000});
 };
 expect((await read(100n)).status).toBe(0);
 expect((await read(101n)).status).toBe(1);
 expect((await read(4702n,0,0n)).status).toBe(0);
 expect((await read(4702n,1,4341n)).status).toBe(1);
 const resolved=await read(4702n,2,4341n),voided=await read(4702n,3,4341n);
 expect(resolved.status).toBe(2);expect(marketModel(selected,null,resolved).status).toBe('RESOLVED');
 expect(voided.status).toBe(3);expect(marketModel(selected,null,voided).status).toBe('VOID');
 expect(admissionReason(resolved)).toBeTruthy();expect(admissionReason(voided)).toBeTruthy();
});
