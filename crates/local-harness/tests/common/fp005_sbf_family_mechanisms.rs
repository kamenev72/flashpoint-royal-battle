//! Fresh SBF family mechanisms, issued only inside the current NORMAL collector.
//! Independent LiteSVM banks never become selected pair or finalized evidence.
use super::arithmetic_owner;
#[path="fp005_sbf_void.rs"] mod void_owner;
use base64::{engine::general_purpose::STANDARD,Engine};
use curve_math::QuoteInput;
use litesvm::types::TransactionMetadata;
use serde_json::{json,Value};
use solana_account::Account;
use solana_instruction_error::InstructionError;
use solana_pubkey::Pubkey;
use solana_signer::Signer;
use solana_transaction::Transaction;
use solana_transaction_error::TransactionError;
use local_harness::token_fixture::TOKEN;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(crate) enum Refusal { Binding,Range,Receipt,Rollback,Fee,Packet,Limit }
/// No Clone, public fields, JSON factory or caller-supplied completion flag.
/// These bytes are issued only after the actual local program effects below.
pub(crate) struct MechanismFamilyEvidence {
    elf:[u8;32],candidate:String,range:Vec<u8>,void:Vec<u8>,
}
impl MechanismFamilyEvidence {
    pub(crate) fn range_bytes(&self)->&[u8]{&self.range}
    pub(crate) fn void_bytes(&self)->&[u8]{&self.void}
    pub(crate) fn require_binding(&self,elf:[u8;32],candidate:&str)->Result<(),Refusal>{
        if self.elf!=elf || self.candidate!=candidate{return Err(Refusal::Binding);}Ok(())
    }
}
fn hex(bytes:&[u8])->String {bytes.iter().map(|byte|format!("{byte:02x}")).collect()}
fn account_rows(rows:&[(Pubkey,Option<Account>)])->Value {
    Value::Array(rows.iter().map(|(key,account)|json!({"key":key.to_string(),"account":account.as_ref().map(|a|json!({
        "owner":a.owner.to_string(),"lamports":a.lamports.to_string(),"data_base64":STANDARD.encode(&a.data),
        "executable":a.executable,"rent_epoch":a.rent_epoch.to_string()}))})).collect())
}
fn require_failed_rollback(before:&[(Pubkey,Option<Account>)],after:&[(Pubkey,Option<Account>)],payer:Pubkey,fee:u64)
    ->Result<(),Refusal>{
    if before.len()!=after.len() || before.is_empty(){return Err(Refusal::Rollback);}
    let mut payer_count=0;
    for((key,original),(observed_key,observed))in before.iter().zip(after){
        if key!=observed_key{return Err(Refusal::Rollback);}
        if *key!=payer {if original!=observed{return Err(Refusal::Rollback);}continue;}
        payer_count+=1;
        let(original,observed)=(original.as_ref().ok_or(Refusal::Fee)?,observed.as_ref().ok_or(Refusal::Fee)?);
        if fee==0 || original.lamports.checked_sub(fee)!=Some(observed.lamports)
            || original.data!=observed.data || original.owner!=observed.owner
            || original.executable!=observed.executable || original.rent_epoch!=observed.rent_epoch{return Err(Refusal::Fee);}
    }
    if payer_count!=1{return Err(Refusal::Fee);}Ok(())
}
fn metadata(meta:&TransactionMetadata)->Value {
    json!({"signature":meta.signature.to_string(),"compute_units_consumed":meta.compute_units_consumed.to_string(),
        "fee":meta.fee.to_string(),"logs":meta.logs,"return_data_program":meta.return_data.program_id.to_string(),
        "return_data_base64":STANDARD.encode(&meta.return_data.data),"inner_instructions":meta.inner_instructions.iter()
            .map(|group|group.iter().map(|inner|json!({"stack_height":inner.stack_height,
                "program_id_index":inner.instruction.program_id_index,"accounts":inner.instruction.accounts,
                "data_base64":STANDARD.encode(&inner.instruction.data)})).collect::<Vec<_>>()).collect::<Vec<_>>()})
}
fn original_writable_keys_present(transaction:&Transaction,before:&[(Pubkey,Option<Account>)])->Result<(),Refusal>{
    let m=&transaction.message;let signed=usize::from(m.header.num_required_signatures);
    let signed_writable=signed.checked_sub(usize::from(m.header.num_readonly_signed_accounts)).ok_or(Refusal::Packet)?;
    let unsigned_end=m.account_keys.len().checked_sub(usize::from(m.header.num_readonly_unsigned_accounts)).ok_or(Refusal::Packet)?;
    if signed>m.account_keys.len() || transaction.signatures.len()!=signed{return Err(Refusal::Packet);}
    for(index,key)in m.account_keys.iter().enumerate(){
        if (index<signed_writable || index>=signed && index<unsigned_end)
            && !before.iter().any(|(present,_)|present==key){return Err(Refusal::Rollback);}
    }Ok(())
}
/// Input frozen by curve-math/tests/parity.rs before any VM observation. This
/// range boundary is outside the selected issued1000 bank and stays explicit.
fn range_input()->QuoteInput {
    QuoteInput{total_micro:1_000_000_000_000_000,own_micro:0,supply_q64:0,
        price_q64:curve_math::Q/2,net_micro:1_232_592_539_666_288,alpha_q64:2*curve_math::Q}
}
fn actual_range(elf:[u8;32],candidate:&str,selected_market_ids:&[String])->Result<Vec<u8>,Refusal>{
    let input=range_input();let gross=1_257_747_489_455_396u64;
    if curve_math::fee_ceil(gross).1!=input.net_micro
        || curve_math::quote(input)!=Err(curve_math::Error::Range){return Err(Refusal::Range);}
    let mut vm=arithmetic_owner::ParityVm::new();
    if vm.market_elf_digest!=elf || selected_market_ids.contains(&hex(&vm.market_id)){return Err(Refusal::Binding);}
    vm.seed_input(input,gross,true);
    let keys=[vm.market,vm.position,vm.source,vm.vault,vm.buyer.pubkey(),vm.config,vm.mint,vm.payer.pubkey()];
    let before=keys.iter().map(|key|(*key,vm.svm.get_account(key))).collect::<Vec<_>>();
    let failure=vm.buy_result(gross,[0xD7;16],"fp005-normal-family","genuine-range")
        .err().ok_or(Refusal::Range)?;
    if failure.err!=TransactionError::InstructionError(2,InstructionError::Custom(6412))
        || failure.meta.compute_units_consumed==0{return Err(Refusal::Receipt);}
    let packet=vm.last_original_packet.as_ref().ok_or(Refusal::Packet)?;
    if packet.is_empty() || packet.len()>1232{return Err(Refusal::Packet);}
    let transaction:Transaction=bincode::deserialize(packet).map_err(|_|Refusal::Packet)?;
    transaction.verify().map_err(|_|Refusal::Packet)?;
    if bincode::serialize(&transaction).map_err(|_|Refusal::Packet)?!=*packet
        || transaction.signatures.first()!=Some(&failure.meta.signature){return Err(Refusal::Packet);}
    original_writable_keys_present(&transaction,&before)?;
    for inner in failure.meta.inner_instructions.iter().flatten(){
        let program=transaction.message.account_keys.get(usize::from(inner.instruction.program_id_index)).ok_or(Refusal::Receipt)?;
        if *program==TOKEN{return Err(Refusal::Rollback);}
    }
    let after=keys.iter().map(|key|(*key,vm.svm.get_account(key))).collect::<Vec<_>>();
    require_failed_rollback(&before,&after,vm.payer.pubkey(),failure.meta.fee)?;
    let pre=account_rows(&before);let post=account_rows(&after);
    use sha2::{Digest,Sha256};
    let raw=serde_json::to_vec(&json!({"schema":"fp005.sbf-range-family-mechanism/v1",
        "evidence_class":"arithmetic_mechanism","n":1,"runtime":"LiteSVM","genesis":Value::Null,
        "selected_admission":false,"finalized_chain_receipt":false,"own_market_id":hex(&vm.market_id),
        "own_market_pda":vm.market.to_string(),"elf_digest":hex(&elf),"candidate_code_digest":candidate,
        "input":{"total_micro":input.total_micro.to_string(),"own_micro":input.own_micro.to_string(),
            "supply_q64":input.supply_q64.to_string(),"price_q64":input.price_q64.to_string(),
            "net_micro":input.net_micro.to_string(),"alpha_q64":input.alpha_q64.to_string(),"gross_micro":gross.to_string()},
        "original_packet_base64":STANDARD.encode(packet),"account_keys":transaction.message.account_keys.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "actual_error":{"instruction_index":2,"custom_code":6412},"raw_metadata":metadata(&failure.meta),
        "pre_state_sha256":hex(&Sha256::digest(serde_json::to_vec(&pre).map_err(|_|Refusal::Packet)?)),
        "post_state_sha256":hex(&Sha256::digest(serde_json::to_vec(&post).map_err(|_|Refusal::Packet)?)),
        "pre_accounts":pre,"post_accounts":post,"payer_fee_lamports":failure.meta.fee.to_string()})).map_err(|_|Refusal::Packet)?;
    if raw.len()>1_048_576{return Err(Refusal::Limit);}Ok(raw)
}
/// Sole issuer: real SBF sends in two fresh, explicit independent banks; this
/// invocation passes the collector's exact frozen candidate and ELF only.
pub(crate) fn execute(elf:[u8;32],candidate:&str,selected_market_ids:&[String])->Result<MechanismFamilyEvidence,Refusal>{
    if candidate.len()!=64 || selected_market_ids.len()!=2 || selected_market_ids[0]==selected_market_ids[1]{return Err(Refusal::Binding);}
    let range=actual_range(elf,candidate,selected_market_ids)?;
    let observed=void_owner::execute_void_refund(Some(elf));
    let void:Value=serde_json::from_slice(observed.bytes()).map_err(|_|Refusal::Packet)?;
    let market=void["own_market_id"].as_str().ok_or(Refusal::Binding)?;
    if void["elf_digest"]!=hex(&elf) || selected_market_ids.iter().any(|selected|selected==market)
        || void["evidence_class"]!="simulated_mechanism" || !void["genesis"].is_null()
        || void["selected_admission"]!=false || void["finalized_chain_receipt"]!=false{return Err(Refusal::Binding);}
    let mut void=void;void["candidate_code_digest"]=json!(candidate);
    let void=serde_json::to_vec(&void).map_err(|_|Refusal::Packet)?;
    if void.len()>1_048_576{return Err(Refusal::Limit);}
    Ok(MechanismFamilyEvidence{elf,candidate:candidate.into(),range,void})
}
#[cfg(test)] mod mechanism_family_controls {
    use super::*;
    fn account(lamports:u64)->Account{Account{lamports,data:vec![1,2,3],owner:Pubkey::new_unique(),executable:false,rent_epoch:0}}
    #[test] fn failed_money_state_and_real_fee_remain_separate(){
        let payer=Pubkey::new_unique();let money=Pubkey::new_unique();let mut fee=account(100);let cash=account(900);
        let before=vec![(money,Some(cash.clone())),(payer,Some(fee.clone()))];fee.lamports-=5;
        let after=vec![(money,Some(cash)),(payer,Some(fee))];assert_eq!(require_failed_rollback(&before,&after,payer,5),Ok(()));
    }
    #[test] fn changing_one_money_byte_refuses(){
        let payer=Pubkey::new_unique();let money=Pubkey::new_unique();let fee=account(100);let cash=account(900);
        let before=vec![(money,Some(cash.clone())),(payer,Some(fee.clone()))];let mut after=before.clone();
        after[0].1.as_mut().unwrap().data[0]^=1;after[1].1.as_mut().unwrap().lamports-=5;
        assert_eq!(require_failed_rollback(&before,&after,payer,5),Err(Refusal::Rollback));
    }
    #[test] fn omitted_payer_fee_refuses(){let key=Pubkey::new_unique();let rows=vec![(key,Some(account(100)))];
        assert_eq!(require_failed_rollback(&rows,&rows,key,5),Err(Refusal::Fee));}
    #[test] fn original_range_input_is_the_frozen_explicit_boundary(){
        assert_eq!(curve_math::quote(range_input()),Err(curve_math::Error::Range));
        assert_eq!(curve_math::fee_ceil(1_257_747_489_455_396).1,range_input().net_micro);
    }
    #[test] #[ignore="Root-only fresh actual SBF Range and VOID/refund on exact current candidate"]
    fn actual_sbf_family_range_and_void_are_separate_checked_mechanisms(){
        let(_,elf)=local_harness::program_fixture::load_market();use sha2::{Digest,Sha256};
        let selected=vec!["a".repeat(64),"b".repeat(64)];
        let evidence=execute(Sha256::digest(&elf).into(),&"c".repeat(64),&selected).unwrap();
        let range:Value=serde_json::from_slice(evidence.range_bytes()).unwrap();let void:Value=serde_json::from_slice(evidence.void_bytes()).unwrap();
        assert_eq!(range["actual_error"]["custom_code"],6412);assert_eq!(void["accounting"]["paid_refunds"],"400001");
        assert_eq!(range["n"],1);assert_eq!(void["n"],1);assert!(range["genesis"].is_null());assert!(void["genesis"].is_null());
        assert_eq!(range["selected_admission"],false);assert_eq!(void["selected_admission"],false);
    }
}
