import assert from 'node:assert/strict';
import { test } from 'node:test';
import { reserveJournal, reserveJournalAdmission, commitJournalSigned, transitionJournal, validateJournalRecord, type JournalRecord, type JournalIdentity } from '../src/journal.ts';
import {admitDevnetProfile,DEVNET_RPC_URL} from '../src/config.js';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS} from '../src/generated/programs/flashpointMarket.js';
const identity: JournalIdentity = {id:'operation-1',scope:'purchase-1',payer:'11111111111111111111111111111111',genesisHash:'11111111111111111111111111111111',reviewFingerprint:'a'.repeat(64),messageSha256:'b'.repeat(64)};
const packet = '{"signature":"synthetic"}';
const digest = 'c'.repeat(64);
test('only_the_atomic_reservation_creator_may_prompt_wallet',()=>{
 const first=reserveJournalAdmission(identity,[]);
 const duplicate=reserveJournalAdmission(identity,[first.record]);
 assert.equal(first.created,true);assert.equal(duplicate.created,false);
 assert.deepEqual(duplicate.record,first.record);assert.ok(Object.isFrozen(first));
});
class Memory {
 records: JournalRecord[]=[];
 reserve(i:JournalIdentity) { return Promise.resolve().then(()=> {const r=reserveJournal(i,this.records);this.records=this.records.filter(x=>x.id!==r.id).concat(r);return r;}); }
}
test('two_tabs_have_one_reserved_operation',async()=>{
 const db=new Memory();const results=await Promise.allSettled([db.reserve(identity),db.reserve({...identity,id:'other'})]);assert.equal(results.filter(x=>x.status==='fulfilled').length,1);
 assert.equal((await db.reserve(identity)).revision,0); await assert.rejects(db.reserve({...identity,payer:'22222222222222222222222222222222'}));
});
test('signed_bytes_immutable_before_send_and_stale_revisions_reject',()=>{
 const r=reserveJournal(identity,[]);const s=commitJournalSigned(r,0,packet,digest);assert.equal(s.state,'signed');assert.equal(s.revision,1);
 assert.throws(()=>commitJournalSigned(s,1,'{}',digest));assert.throws(()=>transitionJournal(s,0,'UNKNOWN'));assert.equal(r.packet,null);assert.ok(Object.isFrozen(s));
});
test('reload_timeout_expiry_do_not_resign',()=>{
 const s=commitJournalSigned(reserveJournal(identity,[]),0,packet,digest);const u=transitionJournal(s,1,'UNKNOWN');const reload=validateJournalRecord(JSON.parse(JSON.stringify(u)));
 assert.equal(reserveJournal(identity,[reload]).packet,packet);assert.throws(()=>reserveJournal({...identity,id:'retry'},[reload]));assert.throws(()=>commitJournalSigned(reload,2,packet,digest));
});
test('schema_corrupt_and_unknown_fields_rejected',()=>{
 const r=reserveJournal(identity,[]);for(const bad of [{...r,session:'secret'},{...r,revision:-1},{...r,packet:'{}'},{...r,messageSha256:'bad'},{...r,state:'invented'}])assert.throws(()=>validateJournalRecord(bad));
 assert.throws(()=>reserveJournal({...identity,scope:''},[]));assert.throws(()=>commitJournalSigned(r,0,'[]',digest));
});
test('status_lifecycle_retains_packet_and_finalized_failure_only_releases',()=>{
 let r=commitJournalSigned(reserveJournal(identity,[]),0,packet,digest);
 r=transitionJournal(r,1,'confirmed',{commitment:'confirmed',slot:'42',error:null});r=transitionJournal(r,2,'UNKNOWN');
 assert.throws(()=>transitionJournal(r,3,'processed',{commitment:'processed',slot:'43',error:null}));
 r=transitionJournal(r,3,'confirmed',{commitment:'confirmed',slot:'43',error:null});
 assert.throws(()=>transitionJournal(r,4,'failed',{commitment:'confirmed',slot:'44',error:'program failure'}));
 r=transitionJournal(r,4,'failed',{commitment:'finalized',slot:'44',error:'program failure'});assert.equal(r.packet,packet);
 assert.throws(()=>transitionJournal(r,5,'UNKNOWN'));assert.equal(reserveJournal({...identity,id:'new'},[r]).state,'reserved');
});
test('bounded_identity_and_observation_snapshots_reject_corruption',()=>{
 assert.throws(()=>reserveJournal({...identity,payer:'z'.repeat(44)},[]));
 let r=commitJournalSigned(reserveJournal(identity,[]),0,packet,digest);
 const status={commitment:'processed' as const,slot:'9',error:null};
 r=transitionJournal(r,1,'processed',status);status.slot='8';assert.equal(r.status?.slot,'9');assert.ok(Object.isFrozen(r.status));
 for(const bad of [{...r,status:{...r.status,session:'private'}},{...r,status:{...r.status,slot:'01'}},{...r,status:{...r.status,slot:'18446744073709551616'}},{...r,progress:'signed'},{...r,packetSha256:null}])assert.throws(()=>validateJournalRecord(bad));
 assert.throws(()=>transitionJournal(r,2,'processed',{commitment:'processed',slot:'8',error:null}));
 assert.equal(transitionJournal(r,2,'finalized',{commitment:'finalized',slot:'10',error:null}).state,'finalized');
});

test('authoritative_finality_survives_provisional_fork_slot_regression',()=>{
 let r=commitJournalSigned(reserveJournal(identity,[]),0,packet,digest);
 r=transitionJournal(r,1,'processed',{commitment:'processed',slot:'50',error:null});
 r=transitionJournal(r,2,'UNKNOWN');
 const final=transitionJournal(r,3,'finalized',{commitment:'finalized',slot:'49',error:null});
 assert.equal(final.state,'finalized');assert.equal(final.packet,packet);
 assert.throws(()=>transitionJournal(final,4,'UNKNOWN'));
});
function profilePins(elfSha256='a'.repeat(64)) {
 const k='11111111111111111111111111111111';
 return {schemaVersion:1 as const,rpcUrl:DEVNET_RPC_URL,expectedGenesisHash:k,programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,configAddress:k,mintAddress:k,elfSha256,elfByteLength:100,abiSha256:'b'.repeat(64),roles:{admin:k,creatorAuthority:k,resolverAuthority:k,pauserAuthority:k},treasuryDestination:k,referralVault:k,upgradeAuthority:k};
}
test('version_two_journal_restores_all_configured_profile_pins_and_refuses_changed_reservation',()=>{
 const pins=profilePins(),i={...identity,configuredProfile:pins},record=reserveJournal(i as any,[]) as any;
 assert.equal(record.version,2);assert.deepEqual(record.configuredProfile,pins);assert.ok(Object.isFrozen(record.configuredProfile.roles));
 pins.roles.admin='22222222222222222222222222222222';assert.notEqual(record.configuredProfile.roles.admin,pins.roles.admin);
 const restored=validateJournalRecord(JSON.parse(JSON.stringify(record))) as any;
 assert.equal(admitDevnetProfile(restored.configuredProfile).canonicalIdentity,admitDevnetProfile(profilePins()).canonicalIdentity);
 assert.deepEqual(reserveJournal({...identity,configuredProfile:profilePins()} as any,[restored]),restored);
 assert.throws(()=>reserveJournal({...identity,configuredProfile:profilePins('c'.repeat(64))} as any,[restored]));
 for(const bad of [{...restored,version:1},{...restored,version:3},{...restored,configuredProfile:{...profilePins(),proof:'complete'}},{...restored,configuredProfile:{...profilePins(),expectedGenesisHash:'22222222222222222222222222222222'}}])assert.throws(()=>validateJournalRecord(bad));
 const local=reserveJournal(identity,[]);assert.throws(()=>validateJournalRecord({...local,configuredProfile:profilePins()}));
});
