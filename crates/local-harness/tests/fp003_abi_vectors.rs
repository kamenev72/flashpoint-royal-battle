//! Public codec vectors from real Anchor constructors; no SBF/signers/network.
use anchor_lang::{
    event::EVENT_IX_TAG_LE, AccountSerialize, AnchorSerialize, Event, InstructionData,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use solana_pubkey::Pubkey;
use std::path::PathBuf;
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn body<T: AnchorSerialize>(value: &T) -> Vec<u8> {
    let mut out = Vec::new();
    value.serialize(&mut out).unwrap();
    out
}
fn account<T: AccountSerialize>(value: &T) -> Vec<u8> {
    let mut out = Vec::new();
    value.try_serialize(&mut out).unwrap();
    out
}
fn normalize(value: &mut Value) {
    match value {
        Value::String(s) if s.starts_with("address:") => {
            let tag: u8 = s[8..].parse().unwrap();
            *s = Pubkey::new_from_array([tag; 32]).to_string();
        }
        Value::Array(a) => {
            for v in a {
                normalize(v);
            }
        }
        Value::Object(o) => {
            for v in o.values_mut() {
                normalize(v);
            }
        }
        _ => {}
    }
}
fn push(
    v: &mut Vec<Value>,
    category: &str,
    name: &str,
    case: u8,
    bytes: Vec<u8>,
    mut input: Value,
) {
    normalize(&mut input);
    v.push(json!({"category":category,"name":name,"case":case,"hex":hex(&bytes),"input":input}));
}
fn account_meta_vectors() -> Value {
    let mut rows = Vec::new();
    rows.push(json!({"name":"buy","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Buy{config:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),position:Pubkey::new_from_array([62u8;32]),buyer:Pubkey::new_from_array([63u8;32]),buyer_token:Pubkey::new_from_array([64u8;32]),vault:Pubkey::new_from_array([65u8;32]),usdc_mint:Pubkey::new_from_array([66u8;32]),token_program:Pubkey::new_from_array([67u8;32]),referral_accrual:None,event_authority:Pubkey::new_from_array([69u8;32]),program:Pubkey::new_from_array([70u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"claim_referral","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::ClaimReferral{config:Pubkey::new_from_array([60u8;32]),referrer_ledger:Pubkey::new_from_array([61u8;32]),referrer:Pubkey::new_from_array([62u8;32]),referral_vault:Pubkey::new_from_array([63u8;32]),recipient:Pubkey::new_from_array([64u8;32]),usdc_mint:Pubkey::new_from_array([65u8;32]),token_program:Pubkey::new_from_array([66u8;32]),event_authority:Pubkey::new_from_array([67u8;32]),program:Pubkey::new_from_array([68u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"create_market","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::CreateMarket{config:Pubkey::new_from_array([60u8;32]),creator:Pubkey::new_from_array([61u8;32]),payer:Pubkey::new_from_array([62u8;32]),usdc_mint:Pubkey::new_from_array([63u8;32]),market:Pubkey::new_from_array([64u8;32]),active_slot:Pubkey::new_from_array([65u8;32]),vault:Pubkey::new_from_array([66u8;32]),token_program:Pubkey::new_from_array([67u8;32]),system_program:Pubkey::new_from_array([68u8;32]),event_authority:Pubkey::new_from_array([69u8;32]),program:Pubkey::new_from_array([70u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"extend_admission","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::ExtendAdmission{config:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),pauser:Pubkey::new_from_array([62u8;32]),event_authority:Pubkey::new_from_array([63u8;32]),program:Pubkey::new_from_array([64u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"init_config","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::InitConfig{config:Pubkey::new_from_array([60u8;32]),referral_vault:Pubkey::new_from_array([61u8;32]),payer:Pubkey::new_from_array([62u8;32]),upgrade_authority:Pubkey::new_from_array([63u8;32]),program_data:Pubkey::new_from_array([64u8;32]),usdc_mint:Pubkey::new_from_array([65u8;32]),treasury_destination:Pubkey::new_from_array([66u8;32]),token_program:Pubkey::new_from_array([67u8;32]),system_program:Pubkey::new_from_array([68u8;32]),event_authority:Pubkey::new_from_array([69u8;32]),program:Pubkey::new_from_array([70u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"open_position","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::OpenPosition{payer:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),authority:Pubkey::new_from_array([62u8;32]),position:Pubkey::new_from_array([63u8;32]),system_program:Pubkey::new_from_array([64u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"open_referral_accrual","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::OpenReferralAccrual{payer:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),referrer:Pubkey::new_from_array([62u8;32]),referral_accrual:Pubkey::new_from_array([63u8;32]),system_program:Pubkey::new_from_array([64u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"open_referrer_ledger","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::OpenReferrerLedger{payer:Pubkey::new_from_array([60u8;32]),referrer:Pubkey::new_from_array([61u8;32]),referrer_ledger:Pubkey::new_from_array([62u8;32]),system_program:Pubkey::new_from_array([63u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"pause","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Pause{config:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),pauser:Pubkey::new_from_array([62u8;32]),event_authority:Pubkey::new_from_array([63u8;32]),program:Pubkey::new_from_array([64u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"probe_program_data","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::ProbeProgramData{program:Pubkey::new_from_array([60u8;32]),program_data:Pubkey::new_from_array([61u8;32]),authority:Pubkey::new_from_array([62u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"resolve","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Resolve{config:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),active_slot:Pubkey::new_from_array([62u8;32]),rent_refund_to:Pubkey::new_from_array([63u8;32]),resolver:Pubkey::new_from_array([64u8;32]),event_authority:Pubkey::new_from_array([65u8;32]),program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"resume","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Resume{config:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),pauser:Pubkey::new_from_array([62u8;32]),event_authority:Pubkey::new_from_array([63u8;32]),program:Pubkey::new_from_array([64u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"set_authorities","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SetAuthorities{config:Pubkey::new_from_array([60u8;32]),admin:Pubkey::new_from_array([61u8;32]),new_admin:Pubkey::new_from_array([62u8;32]),treasury_destination:Pubkey::new_from_array([63u8;32]),token_program:Pubkey::new_from_array([64u8;32]),event_authority:Pubkey::new_from_array([65u8;32]),program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"settle_position","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SettlePosition{config:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),position:Pubkey::new_from_array([62u8;32]),authority:Pubkey::new_from_array([63u8;32]),vault:Pubkey::new_from_array([64u8;32]),destination:Pubkey::new_from_array([65u8;32]),usdc_mint:Pubkey::new_from_array([66u8;32]),token_program:Pubkey::new_from_array([67u8;32]),event_authority:Pubkey::new_from_array([68u8;32]),program:Pubkey::new_from_array([69u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"smoke","case":0,"accounts":Vec::<Value>::new()}));
    rows.push(json!({"name":"sweep_referral","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SweepReferral{config:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),referrer:Pubkey::new_from_array([62u8;32]),referral_accrual:Pubkey::new_from_array([63u8;32]),referrer_ledger:Pubkey::new_from_array([64u8;32]),vault:Pubkey::new_from_array([65u8;32]),referral_vault:Pubkey::new_from_array([66u8;32]),usdc_mint:Pubkey::new_from_array([67u8;32]),token_program:Pubkey::new_from_array([68u8;32]),event_authority:Pubkey::new_from_array([69u8;32]),program:Pubkey::new_from_array([70u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"void","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Void{config:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),active_slot:Pubkey::new_from_array([62u8;32]),rent_refund_to:Pubkey::new_from_array([63u8;32]),resolver:Pubkey::new_from_array([64u8;32]),event_authority:Pubkey::new_from_array([65u8;32]),program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"withdraw_treasury","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::WithdrawTreasury{config:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),admin:Pubkey::new_from_array([62u8;32]),vault:Pubkey::new_from_array([63u8;32]),destination:Pubkey::new_from_array([64u8;32]),usdc_mint:Pubkey::new_from_array([65u8;32]),token_program:Pubkey::new_from_array([66u8;32]),event_authority:Pubkey::new_from_array([67u8;32]),program:Pubkey::new_from_array([68u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"buy","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Buy{config:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),position:Pubkey::new_from_array([63u8;32]),buyer:Pubkey::new_from_array([64u8;32]),buyer_token:Pubkey::new_from_array([65u8;32]),vault:Pubkey::new_from_array([66u8;32]),usdc_mint:Pubkey::new_from_array([67u8;32]),token_program:Pubkey::new_from_array([68u8;32]),referral_accrual:Some(Pubkey::new_from_array([69u8;32])),event_authority:Pubkey::new_from_array([70u8;32]),program:Pubkey::new_from_array([71u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"claim_referral","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::ClaimReferral{config:Pubkey::new_from_array([61u8;32]),referrer_ledger:Pubkey::new_from_array([62u8;32]),referrer:Pubkey::new_from_array([63u8;32]),referral_vault:Pubkey::new_from_array([64u8;32]),recipient:Pubkey::new_from_array([65u8;32]),usdc_mint:Pubkey::new_from_array([66u8;32]),token_program:Pubkey::new_from_array([67u8;32]),event_authority:Pubkey::new_from_array([68u8;32]),program:Pubkey::new_from_array([69u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"create_market","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::CreateMarket{config:Pubkey::new_from_array([61u8;32]),creator:Pubkey::new_from_array([62u8;32]),payer:Pubkey::new_from_array([63u8;32]),usdc_mint:Pubkey::new_from_array([64u8;32]),market:Pubkey::new_from_array([65u8;32]),active_slot:Pubkey::new_from_array([66u8;32]),vault:Pubkey::new_from_array([67u8;32]),token_program:Pubkey::new_from_array([68u8;32]),system_program:Pubkey::new_from_array([69u8;32]),event_authority:Pubkey::new_from_array([70u8;32]),program:Pubkey::new_from_array([71u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"extend_admission","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::ExtendAdmission{config:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),pauser:Pubkey::new_from_array([63u8;32]),event_authority:Pubkey::new_from_array([64u8;32]),program:Pubkey::new_from_array([65u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"init_config","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::InitConfig{config:Pubkey::new_from_array([61u8;32]),referral_vault:Pubkey::new_from_array([62u8;32]),payer:Pubkey::new_from_array([63u8;32]),upgrade_authority:Pubkey::new_from_array([64u8;32]),program_data:Pubkey::new_from_array([65u8;32]),usdc_mint:Pubkey::new_from_array([66u8;32]),treasury_destination:Pubkey::new_from_array([67u8;32]),token_program:Pubkey::new_from_array([68u8;32]),system_program:Pubkey::new_from_array([69u8;32]),event_authority:Pubkey::new_from_array([70u8;32]),program:Pubkey::new_from_array([71u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"open_position","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::OpenPosition{payer:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),authority:Pubkey::new_from_array([63u8;32]),position:Pubkey::new_from_array([64u8;32]),system_program:Pubkey::new_from_array([65u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"open_referral_accrual","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::OpenReferralAccrual{payer:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),referrer:Pubkey::new_from_array([63u8;32]),referral_accrual:Pubkey::new_from_array([64u8;32]),system_program:Pubkey::new_from_array([65u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"open_referrer_ledger","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::OpenReferrerLedger{payer:Pubkey::new_from_array([61u8;32]),referrer:Pubkey::new_from_array([62u8;32]),referrer_ledger:Pubkey::new_from_array([63u8;32]),system_program:Pubkey::new_from_array([64u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"pause","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Pause{config:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),pauser:Pubkey::new_from_array([63u8;32]),event_authority:Pubkey::new_from_array([64u8;32]),program:Pubkey::new_from_array([65u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"probe_program_data","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::ProbeProgramData{program:Pubkey::new_from_array([61u8;32]),program_data:Pubkey::new_from_array([62u8;32]),authority:Pubkey::new_from_array([63u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"resolve","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Resolve{config:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),active_slot:Pubkey::new_from_array([63u8;32]),rent_refund_to:Pubkey::new_from_array([64u8;32]),resolver:Pubkey::new_from_array([65u8;32]),event_authority:Pubkey::new_from_array([66u8;32]),program:Pubkey::new_from_array([67u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"resume","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Resume{config:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),pauser:Pubkey::new_from_array([63u8;32]),event_authority:Pubkey::new_from_array([64u8;32]),program:Pubkey::new_from_array([65u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"set_authorities","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SetAuthorities{config:Pubkey::new_from_array([61u8;32]),admin:Pubkey::new_from_array([62u8;32]),new_admin:Pubkey::new_from_array([63u8;32]),treasury_destination:Pubkey::new_from_array([64u8;32]),token_program:Pubkey::new_from_array([65u8;32]),event_authority:Pubkey::new_from_array([66u8;32]),program:Pubkey::new_from_array([67u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"settle_position","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SettlePosition{config:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),position:Pubkey::new_from_array([63u8;32]),authority:Pubkey::new_from_array([64u8;32]),vault:Pubkey::new_from_array([65u8;32]),destination:Pubkey::new_from_array([66u8;32]),usdc_mint:Pubkey::new_from_array([67u8;32]),token_program:Pubkey::new_from_array([68u8;32]),event_authority:Pubkey::new_from_array([69u8;32]),program:Pubkey::new_from_array([70u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"smoke","case":1,"accounts":Vec::<Value>::new()}));
    rows.push(json!({"name":"sweep_referral","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SweepReferral{config:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),referrer:Pubkey::new_from_array([63u8;32]),referral_accrual:Pubkey::new_from_array([64u8;32]),referrer_ledger:Pubkey::new_from_array([65u8;32]),vault:Pubkey::new_from_array([66u8;32]),referral_vault:Pubkey::new_from_array([67u8;32]),usdc_mint:Pubkey::new_from_array([68u8;32]),token_program:Pubkey::new_from_array([69u8;32]),event_authority:Pubkey::new_from_array([70u8;32]),program:Pubkey::new_from_array([71u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"void","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Void{config:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),active_slot:Pubkey::new_from_array([63u8;32]),rent_refund_to:Pubkey::new_from_array([64u8;32]),resolver:Pubkey::new_from_array([65u8;32]),event_authority:Pubkey::new_from_array([66u8;32]),program:Pubkey::new_from_array([67u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"withdraw_treasury","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::WithdrawTreasury{config:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),admin:Pubkey::new_from_array([63u8;32]),vault:Pubkey::new_from_array([64u8;32]),destination:Pubkey::new_from_array([65u8;32]),usdc_mint:Pubkey::new_from_array([66u8;32]),token_program:Pubkey::new_from_array([67u8;32]),event_authority:Pubkey::new_from_array([68u8;32]),program:Pubkey::new_from_array([69u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"buy","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Buy{config:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),position:Pubkey::new_from_array([64u8;32]),buyer:Pubkey::new_from_array([65u8;32]),buyer_token:Pubkey::new_from_array([66u8;32]),vault:Pubkey::new_from_array([67u8;32]),usdc_mint:Pubkey::new_from_array([68u8;32]),token_program:Pubkey::new_from_array([69u8;32]),referral_accrual:Some(Pubkey::new_from_array([70u8;32])),event_authority:Pubkey::new_from_array([71u8;32]),program:Pubkey::new_from_array([72u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"claim_referral","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::ClaimReferral{config:Pubkey::new_from_array([62u8;32]),referrer_ledger:Pubkey::new_from_array([63u8;32]),referrer:Pubkey::new_from_array([64u8;32]),referral_vault:Pubkey::new_from_array([65u8;32]),recipient:Pubkey::new_from_array([66u8;32]),usdc_mint:Pubkey::new_from_array([67u8;32]),token_program:Pubkey::new_from_array([68u8;32]),event_authority:Pubkey::new_from_array([69u8;32]),program:Pubkey::new_from_array([70u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"create_market","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::CreateMarket{config:Pubkey::new_from_array([62u8;32]),creator:Pubkey::new_from_array([63u8;32]),payer:Pubkey::new_from_array([64u8;32]),usdc_mint:Pubkey::new_from_array([65u8;32]),market:Pubkey::new_from_array([66u8;32]),active_slot:Pubkey::new_from_array([67u8;32]),vault:Pubkey::new_from_array([68u8;32]),token_program:Pubkey::new_from_array([69u8;32]),system_program:Pubkey::new_from_array([70u8;32]),event_authority:Pubkey::new_from_array([71u8;32]),program:Pubkey::new_from_array([72u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"extend_admission","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::ExtendAdmission{config:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),pauser:Pubkey::new_from_array([64u8;32]),event_authority:Pubkey::new_from_array([65u8;32]),program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"init_config","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::InitConfig{config:Pubkey::new_from_array([62u8;32]),referral_vault:Pubkey::new_from_array([63u8;32]),payer:Pubkey::new_from_array([64u8;32]),upgrade_authority:Pubkey::new_from_array([65u8;32]),program_data:Pubkey::new_from_array([66u8;32]),usdc_mint:Pubkey::new_from_array([67u8;32]),treasury_destination:Pubkey::new_from_array([68u8;32]),token_program:Pubkey::new_from_array([69u8;32]),system_program:Pubkey::new_from_array([70u8;32]),event_authority:Pubkey::new_from_array([71u8;32]),program:Pubkey::new_from_array([72u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"open_position","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::OpenPosition{payer:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),authority:Pubkey::new_from_array([64u8;32]),position:Pubkey::new_from_array([65u8;32]),system_program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"open_referral_accrual","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::OpenReferralAccrual{payer:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),referrer:Pubkey::new_from_array([64u8;32]),referral_accrual:Pubkey::new_from_array([65u8;32]),system_program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"open_referrer_ledger","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::OpenReferrerLedger{payer:Pubkey::new_from_array([62u8;32]),referrer:Pubkey::new_from_array([63u8;32]),referrer_ledger:Pubkey::new_from_array([64u8;32]),system_program:Pubkey::new_from_array([65u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"pause","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Pause{config:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),pauser:Pubkey::new_from_array([64u8;32]),event_authority:Pubkey::new_from_array([65u8;32]),program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"probe_program_data","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::ProbeProgramData{program:Pubkey::new_from_array([62u8;32]),program_data:Pubkey::new_from_array([63u8;32]),authority:Pubkey::new_from_array([64u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"resolve","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Resolve{config:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),active_slot:Pubkey::new_from_array([64u8;32]),rent_refund_to:Pubkey::new_from_array([65u8;32]),resolver:Pubkey::new_from_array([66u8;32]),event_authority:Pubkey::new_from_array([67u8;32]),program:Pubkey::new_from_array([68u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"resume","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Resume{config:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),pauser:Pubkey::new_from_array([64u8;32]),event_authority:Pubkey::new_from_array([65u8;32]),program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"set_authorities","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SetAuthorities{config:Pubkey::new_from_array([62u8;32]),admin:Pubkey::new_from_array([63u8;32]),new_admin:Pubkey::new_from_array([64u8;32]),treasury_destination:Pubkey::new_from_array([65u8;32]),token_program:Pubkey::new_from_array([66u8;32]),event_authority:Pubkey::new_from_array([67u8;32]),program:Pubkey::new_from_array([68u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"settle_position","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SettlePosition{config:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),position:Pubkey::new_from_array([64u8;32]),authority:Pubkey::new_from_array([65u8;32]),vault:Pubkey::new_from_array([66u8;32]),destination:Pubkey::new_from_array([67u8;32]),usdc_mint:Pubkey::new_from_array([68u8;32]),token_program:Pubkey::new_from_array([69u8;32]),event_authority:Pubkey::new_from_array([70u8;32]),program:Pubkey::new_from_array([71u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"smoke","case":2,"accounts":Vec::<Value>::new()}));
    rows.push(json!({"name":"sweep_referral","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SweepReferral{config:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),referrer:Pubkey::new_from_array([64u8;32]),referral_accrual:Pubkey::new_from_array([65u8;32]),referrer_ledger:Pubkey::new_from_array([66u8;32]),vault:Pubkey::new_from_array([67u8;32]),referral_vault:Pubkey::new_from_array([68u8;32]),usdc_mint:Pubkey::new_from_array([69u8;32]),token_program:Pubkey::new_from_array([70u8;32]),event_authority:Pubkey::new_from_array([71u8;32]),program:Pubkey::new_from_array([72u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"void","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::Void{config:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),active_slot:Pubkey::new_from_array([64u8;32]),rent_refund_to:Pubkey::new_from_array([65u8;32]),resolver:Pubkey::new_from_array([66u8;32]),event_authority:Pubkey::new_from_array([67u8;32]),program:Pubkey::new_from_array([68u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"withdraw_treasury","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::WithdrawTreasury{config:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),admin:Pubkey::new_from_array([64u8;32]),vault:Pubkey::new_from_array([65u8;32]),destination:Pubkey::new_from_array([66u8;32]),usdc_mint:Pubkey::new_from_array([67u8;32]),token_program:Pubkey::new_from_array([68u8;32]),event_authority:Pubkey::new_from_array([69u8;32]),program:Pubkey::new_from_array([70u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    // FP-064 rule-1 units, appended so the earlier corpus stays a byte-identical prefix.
    rows.push(json!({"name":"bonus_batch","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::BonusBatch{market:Pubkey::new_from_array([60u8;32]),pass:Pubkey::new_from_array([61u8;32]),cranker:Pubkey::new_from_array([62u8;32]),system_program:Pubkey::new_from_array([63u8;32]),event_authority:Pubkey::new_from_array([64u8;32]),program:Pubkey::new_from_array([65u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"bonus_fallback","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::BonusFallbackAccounts{market:Pubkey::new_from_array([60u8;32]),event_authority:Pubkey::new_from_array([61u8;32]),program:Pubkey::new_from_array([62u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"close_bonus_pass","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::CloseBonusPass{market:Pubkey::new_from_array([60u8;32]),pass:Pubkey::new_from_array([61u8;32]),cranker:Pubkey::new_from_array([62u8;32]),event_authority:Pubkey::new_from_array([63u8;32]),program:Pubkey::new_from_array([64u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"close_claim_cursor","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::CloseClaimCursor{market:Pubkey::new_from_array([60u8;32]),position:Pubkey::new_from_array([61u8;32]),authority:Pubkey::new_from_array([62u8;32]),claim_cursor:Pubkey::new_from_array([63u8;32]),event_authority:Pubkey::new_from_array([64u8;32]),program:Pubkey::new_from_array([65u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"enable_late_bonus","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::EnableLateBonus{config:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),creator:Pubkey::new_from_array([62u8;32]),event_authority:Pubkey::new_from_array([63u8;32]),program:Pubkey::new_from_array([64u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"feed_claim_cursor","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::FeedClaimCursor{market:Pubkey::new_from_array([60u8;32]),position:Pubkey::new_from_array([61u8;32]),authority:Pubkey::new_from_array([62u8;32]),claim_cursor:Pubkey::new_from_array([63u8;32]),system_program:Pubkey::new_from_array([64u8;32]),event_authority:Pubkey::new_from_array([65u8;32]),program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"settle_bonus","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SettleBonus{config:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),position:Pubkey::new_from_array([62u8;32]),authority:Pubkey::new_from_array([63u8;32]),vault:Pubkey::new_from_array([64u8;32]),destination:Pubkey::new_from_array([65u8;32]),usdc_mint:Pubkey::new_from_array([66u8;32]),token_program:Pubkey::new_from_array([67u8;32]),claim_cursor:None,event_authority:Pubkey::new_from_array([69u8;32]),program:Pubkey::new_from_array([70u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"settle_bonus_valve","case":0,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SettlePosition{config:Pubkey::new_from_array([60u8;32]),market:Pubkey::new_from_array([61u8;32]),position:Pubkey::new_from_array([62u8;32]),authority:Pubkey::new_from_array([63u8;32]),vault:Pubkey::new_from_array([64u8;32]),destination:Pubkey::new_from_array([65u8;32]),usdc_mint:Pubkey::new_from_array([66u8;32]),token_program:Pubkey::new_from_array([67u8;32]),event_authority:Pubkey::new_from_array([68u8;32]),program:Pubkey::new_from_array([69u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"bonus_batch","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::BonusBatch{market:Pubkey::new_from_array([61u8;32]),pass:Pubkey::new_from_array([62u8;32]),cranker:Pubkey::new_from_array([63u8;32]),system_program:Pubkey::new_from_array([64u8;32]),event_authority:Pubkey::new_from_array([65u8;32]),program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"bonus_fallback","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::BonusFallbackAccounts{market:Pubkey::new_from_array([61u8;32]),event_authority:Pubkey::new_from_array([62u8;32]),program:Pubkey::new_from_array([63u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"close_bonus_pass","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::CloseBonusPass{market:Pubkey::new_from_array([61u8;32]),pass:Pubkey::new_from_array([62u8;32]),cranker:Pubkey::new_from_array([63u8;32]),event_authority:Pubkey::new_from_array([64u8;32]),program:Pubkey::new_from_array([65u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"close_claim_cursor","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::CloseClaimCursor{market:Pubkey::new_from_array([61u8;32]),position:Pubkey::new_from_array([62u8;32]),authority:Pubkey::new_from_array([63u8;32]),claim_cursor:Pubkey::new_from_array([64u8;32]),event_authority:Pubkey::new_from_array([65u8;32]),program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"enable_late_bonus","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::EnableLateBonus{config:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),creator:Pubkey::new_from_array([63u8;32]),event_authority:Pubkey::new_from_array([64u8;32]),program:Pubkey::new_from_array([65u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"feed_claim_cursor","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::FeedClaimCursor{market:Pubkey::new_from_array([61u8;32]),position:Pubkey::new_from_array([62u8;32]),authority:Pubkey::new_from_array([63u8;32]),claim_cursor:Pubkey::new_from_array([64u8;32]),system_program:Pubkey::new_from_array([65u8;32]),event_authority:Pubkey::new_from_array([66u8;32]),program:Pubkey::new_from_array([67u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"settle_bonus","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SettleBonus{config:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),position:Pubkey::new_from_array([63u8;32]),authority:Pubkey::new_from_array([64u8;32]),vault:Pubkey::new_from_array([65u8;32]),destination:Pubkey::new_from_array([66u8;32]),usdc_mint:Pubkey::new_from_array([67u8;32]),token_program:Pubkey::new_from_array([68u8;32]),claim_cursor:Some(Pubkey::new_from_array([69u8;32])),event_authority:Pubkey::new_from_array([70u8;32]),program:Pubkey::new_from_array([71u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"settle_bonus_valve","case":1,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SettlePosition{config:Pubkey::new_from_array([61u8;32]),market:Pubkey::new_from_array([62u8;32]),position:Pubkey::new_from_array([63u8;32]),authority:Pubkey::new_from_array([64u8;32]),vault:Pubkey::new_from_array([65u8;32]),destination:Pubkey::new_from_array([66u8;32]),usdc_mint:Pubkey::new_from_array([67u8;32]),token_program:Pubkey::new_from_array([68u8;32]),event_authority:Pubkey::new_from_array([69u8;32]),program:Pubkey::new_from_array([70u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"bonus_batch","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::BonusBatch{market:Pubkey::new_from_array([62u8;32]),pass:Pubkey::new_from_array([63u8;32]),cranker:Pubkey::new_from_array([64u8;32]),system_program:Pubkey::new_from_array([65u8;32]),event_authority:Pubkey::new_from_array([66u8;32]),program:Pubkey::new_from_array([67u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"bonus_fallback","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::BonusFallbackAccounts{market:Pubkey::new_from_array([62u8;32]),event_authority:Pubkey::new_from_array([63u8;32]),program:Pubkey::new_from_array([64u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"close_bonus_pass","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::CloseBonusPass{market:Pubkey::new_from_array([62u8;32]),pass:Pubkey::new_from_array([63u8;32]),cranker:Pubkey::new_from_array([64u8;32]),event_authority:Pubkey::new_from_array([65u8;32]),program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"close_claim_cursor","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::CloseClaimCursor{market:Pubkey::new_from_array([62u8;32]),position:Pubkey::new_from_array([63u8;32]),authority:Pubkey::new_from_array([64u8;32]),claim_cursor:Pubkey::new_from_array([65u8;32]),event_authority:Pubkey::new_from_array([66u8;32]),program:Pubkey::new_from_array([67u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"enable_late_bonus","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::EnableLateBonus{config:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),creator:Pubkey::new_from_array([64u8;32]),event_authority:Pubkey::new_from_array([65u8;32]),program:Pubkey::new_from_array([66u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"feed_claim_cursor","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::FeedClaimCursor{market:Pubkey::new_from_array([62u8;32]),position:Pubkey::new_from_array([63u8;32]),authority:Pubkey::new_from_array([64u8;32]),claim_cursor:Pubkey::new_from_array([65u8;32]),system_program:Pubkey::new_from_array([66u8;32]),event_authority:Pubkey::new_from_array([67u8;32]),program:Pubkey::new_from_array([68u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"settle_bonus","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SettleBonus{config:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),position:Pubkey::new_from_array([64u8;32]),authority:Pubkey::new_from_array([65u8;32]),vault:Pubkey::new_from_array([66u8;32]),destination:Pubkey::new_from_array([67u8;32]),usdc_mint:Pubkey::new_from_array([68u8;32]),token_program:Pubkey::new_from_array([69u8;32]),claim_cursor:Some(Pubkey::new_from_array([70u8;32])),event_authority:Pubkey::new_from_array([71u8;32]),program:Pubkey::new_from_array([72u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    rows.push(json!({"name":"settle_bonus_valve","case":2,"accounts":anchor_lang::ToAccountMetas::to_account_metas(&(flashpoint_market::accounts::SettlePosition{config:Pubkey::new_from_array([62u8;32]),market:Pubkey::new_from_array([63u8;32]),position:Pubkey::new_from_array([64u8;32]),authority:Pubkey::new_from_array([65u8;32]),vault:Pubkey::new_from_array([66u8;32]),destination:Pubkey::new_from_array([67u8;32]),usdc_mint:Pubkey::new_from_array([68u8;32]),token_program:Pubkey::new_from_array([69u8;32]),event_authority:Pubkey::new_from_array([70u8;32]),program:Pubkey::new_from_array([71u8;32])}),None).iter().map(|a| json!({"address":a.pubkey.to_string(),"signer":a.is_signer,"writable":a.is_writable})).collect::<Vec<_>>()}));
    json!(rows)
}
fn vectors() -> Value {
    let mut v = Vec::new();
    push(
        &mut v,
        "instruction",
        "buy",
        0,
        (flashpoint_market::instruction::Buy {
            outcome: 0u8,
            gross: 0u64,
            min_shares: 0u128,
            expected_epoch: 0u32,
            client_intent_id: [
                0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
            ],
            referrer: None,
        })
        .data(),
        json!({"outcome": 0, "gross": "0", "min_shares": "0", "expected_epoch": 0, "client_intent_id": {"$bytes": "00000000000000000000000000000000"}, "referrer": null}),
    );
    push(
        &mut v,
        "instruction",
        "claim_referral",
        0,
        (flashpoint_market::instruction::ClaimReferral { amount: 0u64 }).data(),
        json!({"amount": "0"}),
    );
    push(
        &mut v,
        "instruction",
        "create_market",
        0,
        (flashpoint_market::instruction::CreateMarket {
            args: flashpoint_market::CreateMarketArgs {
                source_id: 0u8,
                fixture_id: 0u64,
                template_id: 0u16,
                template_version: 0u16,
                question_key: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                birth_ref: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                terms_hash: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                k: 0u8,
                admission_deadline_slot: 0u64,
            },
        })
        .data(),
        json!({"args": {"source_id": 0, "fixture_id": "0", "template_id": 0, "template_version": 0, "question_key": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "birth_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "terms_hash": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "k": 0, "admission_deadline_slot": "0"}}),
    );
    push(
        &mut v,
        "instruction",
        "extend_admission",
        0,
        (flashpoint_market::instruction::ExtendAdmission {
            new_deadline_slot: 0u64,
        })
        .data(),
        json!({"new_deadline_slot": "0"}),
    );
    push(
        &mut v,
        "instruction",
        "init_config",
        0,
        (flashpoint_market::instruction::InitConfig {
            authorities: flashpoint_market::InitAuthorities {
                admin: Pubkey::new_from_array([11u8; 32]),
                creator_authority: Pubkey::new_from_array([12u8; 32]),
                resolver_authority: Pubkey::new_from_array([13u8; 32]),
                pauser_authority: Pubkey::new_from_array([14u8; 32]),
            },
        })
        .data(),
        json!({"authorities": {"admin": "address:11", "creator_authority": "address:12", "resolver_authority": "address:13", "pauser_authority": "address:14"}}),
    );
    push(
        &mut v,
        "instruction",
        "open_position",
        0,
        (flashpoint_market::instruction::OpenPosition {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "open_referral_accrual",
        0,
        (flashpoint_market::instruction::OpenReferralAccrual {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "open_referrer_ledger",
        0,
        (flashpoint_market::instruction::OpenReferrerLedger {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "pause",
        0,
        (flashpoint_market::instruction::Pause {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "probe_program_data",
        0,
        (flashpoint_market::instruction::ProbeProgramData {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "resolve",
        0,
        (flashpoint_market::instruction::Resolve {
            expected_lifecycle_seq: 0u64,
            outcome: 0u8,
            resolution_ref: [
                0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
            ],
        })
        .data(),
        json!({"expected_lifecycle_seq": "0", "outcome": 0, "resolution_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "instruction",
        "resume",
        0,
        (flashpoint_market::instruction::Resume {
            expected_lifecycle_seq: 0u64,
        })
        .data(),
        json!({"expected_lifecycle_seq": "0"}),
    );
    push(
        &mut v,
        "instruction",
        "set_authorities",
        0,
        (flashpoint_market::instruction::SetAuthorities {
            args: flashpoint_market::SetAuthoritiesArgs {
                admin: Pubkey::new_from_array([11u8; 32]),
                creator_authority: Pubkey::new_from_array([12u8; 32]),
                resolver_authority: Pubkey::new_from_array([13u8; 32]),
                pauser_authority: Pubkey::new_from_array([14u8; 32]),
            },
        })
        .data(),
        json!({"args": {"admin": "address:11", "creator_authority": "address:12", "resolver_authority": "address:13", "pauser_authority": "address:14"}}),
    );
    push(
        &mut v,
        "instruction",
        "settle_position",
        0,
        (flashpoint_market::instruction::SettlePosition {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "smoke",
        0,
        (flashpoint_market::instruction::Smoke {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "sweep_referral",
        0,
        (flashpoint_market::instruction::SweepReferral {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "void",
        0,
        (flashpoint_market::instruction::Void {
            expected_lifecycle_seq: 0u64,
            reason: 0u8,
            resolution_ref: [
                0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
            ],
        })
        .data(),
        json!({"expected_lifecycle_seq": "0", "reason": 0, "resolution_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "instruction",
        "withdraw_treasury",
        0,
        (flashpoint_market::instruction::WithdrawTreasury { amount: 0u64 }).data(),
        json!({"amount": "0"}),
    );
    push(
        &mut v,
        "account",
        "ActiveSlot",
        0,
        account(
            &(flashpoint_market::state::ActiveSlot {
                version: 0u8,
                bump: 0u8,
                market: Pubkey::new_from_array([13u8; 32]),
                rent_refund_to: Pubkey::new_from_array([14u8; 32]),
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "market": "address:13", "rent_refund_to": "address:14", "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "account",
        "Config",
        0,
        account(
            &(flashpoint_market::state::Config {
                version: 0u8,
                bump: 0u8,
                admin: Pubkey::new_from_array([13u8; 32]),
                creator_authority: Pubkey::new_from_array([14u8; 32]),
                resolver_authority: Pubkey::new_from_array([15u8; 32]),
                pauser_authority: Pubkey::new_from_array([16u8; 32]),
                treasury_destination: Pubkey::new_from_array([17u8; 32]),
                usdc_mint: Pubkey::new_from_array([18u8; 32]),
                referral_vault: Pubkey::new_from_array([19u8; 32]),
                referral_vault_bump: 0u8,
                seq: 0u64,
                kora_payment_destination: Pubkey::new_from_array([13u8; 32]),
                max_network_fee_micro: 0u64,
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "admin": "address:13", "creator_authority": "address:14", "resolver_authority": "address:15", "pauser_authority": "address:16", "treasury_destination": "address:17", "usdc_mint": "address:18", "referral_vault": "address:19", "referral_vault_bump": 0, "seq": "0", "kora_payment_destination": "address:13", "max_network_fee_micro": "0", "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "account",
        "Market",
        0,
        account(
            &(flashpoint_market::state::Market {
                version: 0u8,
                bump: 0u8,
                vault_bump: 0u8,
                market_id: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                status: 0u8,
                epoch: 0u32,
                lifecycle_seq: 0u64,
                event_seq: 0u64,
                k: 0u8,
                alpha_q64: 0u128,
                outcomes: [
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                ],
                reserve_r: 0u64,
                fee_locked: 0u64,
                total_gross: 0u64,
                cashback_accrued: 0u64,
                referral_accrued: 0u64,
                referral_swept: 0u64,
                treasury_withdrawn: 0u64,
                paid_winnings: 0u64,
                paid_cashback: 0u64,
                paid_refunds: 0u64,
                buy_count: 0u64,
                r_final: 0u64,
                s_winner: 0u128,
                winning_outcome: 0u8,
                void_reason: 0u8,
                source_id: 0u8,
                fixture_id: 0u64,
                template_id: 0u16,
                template_version: 0u16,
                question_key: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                birth_ref: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                terms_hash: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                resolution_ref: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                admission_deadline_slot: 0u64,
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "vault_bump": 0, "market_id": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "status": 0, "epoch": 0, "lifecycle_seq": "0", "event_seq": "0", "k": 0, "alpha_q64": "0", "outcomes": [{"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}], "reserve_r": "0", "fee_locked": "0", "total_gross": "0", "cashback_accrued": "0", "referral_accrued": "0", "referral_swept": "0", "treasury_withdrawn": "0", "paid_winnings": "0", "paid_cashback": "0", "paid_refunds": "0", "buy_count": "0", "r_final": "0", "s_winner": "0", "winning_outcome": 0, "void_reason": 0, "source_id": 0, "fixture_id": "0", "template_id": 0, "template_version": 0, "question_key": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "birth_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "terms_hash": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "resolution_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "admission_deadline_slot": "0", "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "account",
        "Position",
        0,
        account(
            &(flashpoint_market::state::Position {
                version: 0u8,
                bump: 0u8,
                market: Pubkey::new_from_array([13u8; 32]),
                authority: Pubkey::new_from_array([14u8; 32]),
                rent_refund_to: Pubkey::new_from_array([15u8; 32]),
                shares: [0u128, 0u128, 0u128, 0u128, 0u128, 0u128, 0u128, 0u128],
                gross_paid: 0u64,
                cashback_accrued: 0u64,
                buy_count: 0u32,
                settled: false,
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "market": "address:13", "authority": "address:14", "rent_refund_to": "address:15", "shares": ["0", "0", "0", "0", "0", "0", "0", "0"], "gross_paid": "0", "cashback_accrued": "0", "buy_count": 0, "settled": false, "_reserved": {"$bytes": "00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "account",
        "ReferralAccrual",
        0,
        account(
            &(flashpoint_market::state::ReferralAccrual {
                version: 0u8,
                bump: 0u8,
                market: Pubkey::new_from_array([13u8; 32]),
                referrer: Pubkey::new_from_array([14u8; 32]),
                amount: 0u64,
                swept: false,
                rent_refund_to: Pubkey::new_from_array([17u8; 32]),
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "market": "address:13", "referrer": "address:14", "amount": "0", "swept": false, "rent_refund_to": "address:17", "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "account",
        "ReferrerLedger",
        0,
        account(
            &(flashpoint_market::state::ReferrerLedger {
                version: 0u8,
                bump: 0u8,
                referrer: Pubkey::new_from_array([13u8; 32]),
                balance: 0u64,
                claimed_total: 0u64,
                seq: 0u64,
                rent_refund_to: Pubkey::new_from_array([17u8; 32]),
                auto_policy: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "referrer": "address:13", "balance": "0", "claimed_total": "0", "seq": "0", "rent_refund_to": "address:17", "auto_policy": {"$bytes": "000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"}, "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "event",
        "AdmissionExtended",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::AdmissionExtended {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    slot: 0u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "slot": "0"}),
    );
    push(
        &mut v,
        "event",
        "Bought",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Bought {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    authority: Pubkey::new_from_array([12u8; 32]),
                    outcome: 0u8,
                    gross: 0u64,
                    fee: 0u64,
                    net: 0u64,
                    shares: 0u128,
                    cashback: 0u64,
                    referrer: None,
                    referral_amount: 0u64,
                    epoch: 0u32,
                    client_intent_id: [
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8,
                    ],
                    post_r: 0u64,
                    post_s: 0u128,
                    post_p: 0u128,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "authority": "address:12", "outcome": 0, "gross": "0", "fee": "0", "net": "0", "shares": "0", "cashback": "0", "referrer": null, "referral_amount": "0", "epoch": 0, "client_intent_id": {"$bytes": "00000000000000000000000000000000"}, "post_r": "0", "post_s": "0", "post_p": "0"}),
    );
    push(
        &mut v,
        "event",
        "ConfigChanged",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ConfigChanged {
                    envelope: flashpoint_market::events::GlobalEnvelope {
                        schema_version: 0u8,
                        subject: Pubkey::new_from_array([12u8; 32]),
                        subject_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "subject": "address:12", "subject_seq": "0", "slot": "0", "unix_ts": "0"}}),
    );
    push(
        &mut v,
        "event",
        "MarketCreated",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::MarketCreated {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    market_id: [
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8, 0u8,
                    ],
                    source_id: 0u8,
                    fixture_id: 0u64,
                    k: 0u8,
                    template_id: 0u16,
                    template_version: 0u16,
                    question_key: [
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8, 0u8,
                    ],
                    birth_ref: [
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8, 0u8,
                    ],
                    terms_hash: [
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8, 0u8,
                    ],
                    admission_deadline_slot: 0u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "market_id": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "source_id": 0, "fixture_id": "0", "k": 0, "template_id": 0, "template_version": 0, "question_key": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "birth_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "terms_hash": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "admission_deadline_slot": "0"}),
    );
    push(
        &mut v,
        "event",
        "Paused",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Paused {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}}),
    );
    push(
        &mut v,
        "event",
        "ReferralClaimed",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ReferralClaimed {
                    envelope: flashpoint_market::events::GlobalEnvelope {
                        schema_version: 0u8,
                        subject: Pubkey::new_from_array([12u8; 32]),
                        subject_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    referrer: Pubkey::new_from_array([12u8; 32]),
                    recipient: Pubkey::new_from_array([13u8; 32]),
                    amount: 0u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "subject": "address:12", "subject_seq": "0", "slot": "0", "unix_ts": "0"}, "referrer": "address:12", "recipient": "address:13", "amount": "0"}),
    );
    push(
        &mut v,
        "event",
        "ReferralSwept",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ReferralSwept {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    referrer: Pubkey::new_from_array([12u8; 32]),
                    amount: 0u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "referrer": "address:12", "amount": "0"}),
    );
    push(
        &mut v,
        "event",
        "Resolved",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Resolved {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    outcome: 0u8,
                    r_final: 0u64,
                    s_winner: 0u128,
                    resolution_ref: [
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8, 0u8,
                    ],
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "outcome": 0, "r_final": "0", "s_winner": "0", "resolution_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "event",
        "Resumed",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Resumed {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    new_epoch: 0u32,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "new_epoch": 0}),
    );
    push(
        &mut v,
        "event",
        "Settled",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Settled {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    kind: flashpoint_market::events::SettlementKind::Win,
                    authority: Pubkey::new_from_array([13u8; 32]),
                    destination: Pubkey::new_from_array([14u8; 32]),
                    winnings: 0u64,
                    cashback: 0u64,
                    refund: 0u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "kind": "Win", "authority": "address:13", "destination": "address:14", "winnings": "0", "cashback": "0", "refund": "0"}),
    );
    push(
        &mut v,
        "event",
        "TreasuryWithdrawn",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::TreasuryWithdrawn {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    destination: Pubkey::new_from_array([12u8; 32]),
                    amount: 0u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "destination": "address:12", "amount": "0"}),
    );
    push(
        &mut v,
        "event",
        "Voided",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Voided {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    reason: 0u8,
                    resolution_ref: [
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                        0u8, 0u8,
                    ],
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "reason": 0, "resolution_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "type",
        "ActiveSlot",
        0,
        body(
            &(flashpoint_market::state::ActiveSlot {
                version: 0u8,
                bump: 0u8,
                market: Pubkey::new_from_array([13u8; 32]),
                rent_refund_to: Pubkey::new_from_array([14u8; 32]),
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "market": "address:13", "rent_refund_to": "address:14", "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "type",
        "AdmissionExtended",
        0,
        body(
            &(flashpoint_market::events::AdmissionExtended {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                slot: 0u64,
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "slot": "0"}),
    );
    push(
        &mut v,
        "type",
        "Bought",
        0,
        body(
            &(flashpoint_market::events::Bought {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                authority: Pubkey::new_from_array([12u8; 32]),
                outcome: 0u8,
                gross: 0u64,
                fee: 0u64,
                net: 0u64,
                shares: 0u128,
                cashback: 0u64,
                referrer: None,
                referral_amount: 0u64,
                epoch: 0u32,
                client_intent_id: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                post_r: 0u64,
                post_s: 0u128,
                post_p: 0u128,
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "authority": "address:12", "outcome": 0, "gross": "0", "fee": "0", "net": "0", "shares": "0", "cashback": "0", "referrer": null, "referral_amount": "0", "epoch": 0, "client_intent_id": {"$bytes": "00000000000000000000000000000000"}, "post_r": "0", "post_s": "0", "post_p": "0"}),
    );
    push(
        &mut v,
        "type",
        "Config",
        0,
        body(
            &(flashpoint_market::state::Config {
                version: 0u8,
                bump: 0u8,
                admin: Pubkey::new_from_array([13u8; 32]),
                creator_authority: Pubkey::new_from_array([14u8; 32]),
                resolver_authority: Pubkey::new_from_array([15u8; 32]),
                pauser_authority: Pubkey::new_from_array([16u8; 32]),
                treasury_destination: Pubkey::new_from_array([17u8; 32]),
                usdc_mint: Pubkey::new_from_array([18u8; 32]),
                referral_vault: Pubkey::new_from_array([19u8; 32]),
                referral_vault_bump: 0u8,
                seq: 0u64,
                kora_payment_destination: Pubkey::new_from_array([13u8; 32]),
                max_network_fee_micro: 0u64,
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "admin": "address:13", "creator_authority": "address:14", "resolver_authority": "address:15", "pauser_authority": "address:16", "treasury_destination": "address:17", "usdc_mint": "address:18", "referral_vault": "address:19", "referral_vault_bump": 0, "seq": "0", "kora_payment_destination": "address:13", "max_network_fee_micro": "0", "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "type",
        "ConfigChanged",
        0,
        body(
            &(flashpoint_market::events::ConfigChanged {
                envelope: flashpoint_market::events::GlobalEnvelope {
                    schema_version: 0u8,
                    subject: Pubkey::new_from_array([12u8; 32]),
                    subject_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
            }),
        ),
        json!({"envelope": {"schema_version": 0, "subject": "address:12", "subject_seq": "0", "slot": "0", "unix_ts": "0"}}),
    );
    push(
        &mut v,
        "type",
        "CreateMarketArgs",
        0,
        body(
            &(flashpoint_market::CreateMarketArgs {
                source_id: 0u8,
                fixture_id: 0u64,
                template_id: 0u16,
                template_version: 0u16,
                question_key: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                birth_ref: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                terms_hash: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                k: 0u8,
                admission_deadline_slot: 0u64,
            }),
        ),
        json!({"source_id": 0, "fixture_id": "0", "template_id": 0, "template_version": 0, "question_key": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "birth_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "terms_hash": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "k": 0, "admission_deadline_slot": "0"}),
    );
    push(
        &mut v,
        "type",
        "GlobalEnvelope",
        0,
        body(
            &(flashpoint_market::events::GlobalEnvelope {
                schema_version: 0u8,
                subject: Pubkey::new_from_array([12u8; 32]),
                subject_seq: 0u64,
                slot: 0u64,
                unix_ts: 0i64,
            }),
        ),
        json!({"schema_version": 0, "subject": "address:12", "subject_seq": "0", "slot": "0", "unix_ts": "0"}),
    );
    push(
        &mut v,
        "type",
        "InitAuthorities",
        0,
        body(
            &(flashpoint_market::InitAuthorities {
                admin: Pubkey::new_from_array([11u8; 32]),
                creator_authority: Pubkey::new_from_array([12u8; 32]),
                resolver_authority: Pubkey::new_from_array([13u8; 32]),
                pauser_authority: Pubkey::new_from_array([14u8; 32]),
            }),
        ),
        json!({"admin": "address:11", "creator_authority": "address:12", "resolver_authority": "address:13", "pauser_authority": "address:14"}),
    );
    push(
        &mut v,
        "type",
        "Market",
        0,
        body(
            &(flashpoint_market::state::Market {
                version: 0u8,
                bump: 0u8,
                vault_bump: 0u8,
                market_id: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                status: 0u8,
                epoch: 0u32,
                lifecycle_seq: 0u64,
                event_seq: 0u64,
                k: 0u8,
                alpha_q64: 0u128,
                outcomes: [
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 0u64,
                        s: 0u128,
                        p: 0u128,
                    },
                ],
                reserve_r: 0u64,
                fee_locked: 0u64,
                total_gross: 0u64,
                cashback_accrued: 0u64,
                referral_accrued: 0u64,
                referral_swept: 0u64,
                treasury_withdrawn: 0u64,
                paid_winnings: 0u64,
                paid_cashback: 0u64,
                paid_refunds: 0u64,
                buy_count: 0u64,
                r_final: 0u64,
                s_winner: 0u128,
                winning_outcome: 0u8,
                void_reason: 0u8,
                source_id: 0u8,
                fixture_id: 0u64,
                template_id: 0u16,
                template_version: 0u16,
                question_key: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                birth_ref: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                terms_hash: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                resolution_ref: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                admission_deadline_slot: 0u64,
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "vault_bump": 0, "market_id": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "status": 0, "epoch": 0, "lifecycle_seq": "0", "event_seq": "0", "k": 0, "alpha_q64": "0", "outcomes": [{"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}, {"r": "0", "s": "0", "p": "0"}], "reserve_r": "0", "fee_locked": "0", "total_gross": "0", "cashback_accrued": "0", "referral_accrued": "0", "referral_swept": "0", "treasury_withdrawn": "0", "paid_winnings": "0", "paid_cashback": "0", "paid_refunds": "0", "buy_count": "0", "r_final": "0", "s_winner": "0", "winning_outcome": 0, "void_reason": 0, "source_id": 0, "fixture_id": "0", "template_id": 0, "template_version": 0, "question_key": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "birth_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "terms_hash": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "resolution_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "admission_deadline_slot": "0", "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "type",
        "MarketCreated",
        0,
        body(
            &(flashpoint_market::events::MarketCreated {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                market_id: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                source_id: 0u8,
                fixture_id: 0u64,
                k: 0u8,
                template_id: 0u16,
                template_version: 0u16,
                question_key: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                birth_ref: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                terms_hash: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                admission_deadline_slot: 0u64,
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "market_id": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "source_id": 0, "fixture_id": "0", "k": 0, "template_id": 0, "template_version": 0, "question_key": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "birth_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "terms_hash": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "admission_deadline_slot": "0"}),
    );
    push(
        &mut v,
        "type",
        "MarketEnvelope",
        0,
        body(
            &(flashpoint_market::events::MarketEnvelope {
                schema_version: 0u8,
                market: Pubkey::new_from_array([12u8; 32]),
                event_seq: 0u64,
                slot: 0u64,
                unix_ts: 0i64,
            }),
        ),
        json!({"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}),
    );
    push(
        &mut v,
        "type",
        "Outcome",
        0,
        body(
            &(flashpoint_market::state::Outcome {
                r: 0u64,
                s: 0u128,
                p: 0u128,
            }),
        ),
        json!({"r": "0", "s": "0", "p": "0"}),
    );
    push(
        &mut v,
        "type",
        "Paused",
        0,
        body(
            &(flashpoint_market::events::Paused {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}}),
    );
    push(
        &mut v,
        "type",
        "Position",
        0,
        body(
            &(flashpoint_market::state::Position {
                version: 0u8,
                bump: 0u8,
                market: Pubkey::new_from_array([13u8; 32]),
                authority: Pubkey::new_from_array([14u8; 32]),
                rent_refund_to: Pubkey::new_from_array([15u8; 32]),
                shares: [0u128, 0u128, 0u128, 0u128, 0u128, 0u128, 0u128, 0u128],
                gross_paid: 0u64,
                cashback_accrued: 0u64,
                buy_count: 0u32,
                settled: false,
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "market": "address:13", "authority": "address:14", "rent_refund_to": "address:15", "shares": ["0", "0", "0", "0", "0", "0", "0", "0"], "gross_paid": "0", "cashback_accrued": "0", "buy_count": 0, "settled": false, "_reserved": {"$bytes": "00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "type",
        "ReferralAccrual",
        0,
        body(
            &(flashpoint_market::state::ReferralAccrual {
                version: 0u8,
                bump: 0u8,
                market: Pubkey::new_from_array([13u8; 32]),
                referrer: Pubkey::new_from_array([14u8; 32]),
                amount: 0u64,
                swept: false,
                rent_refund_to: Pubkey::new_from_array([17u8; 32]),
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "market": "address:13", "referrer": "address:14", "amount": "0", "swept": false, "rent_refund_to": "address:17", "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "type",
        "ReferralClaimed",
        0,
        body(
            &(flashpoint_market::events::ReferralClaimed {
                envelope: flashpoint_market::events::GlobalEnvelope {
                    schema_version: 0u8,
                    subject: Pubkey::new_from_array([12u8; 32]),
                    subject_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                referrer: Pubkey::new_from_array([12u8; 32]),
                recipient: Pubkey::new_from_array([13u8; 32]),
                amount: 0u64,
            }),
        ),
        json!({"envelope": {"schema_version": 0, "subject": "address:12", "subject_seq": "0", "slot": "0", "unix_ts": "0"}, "referrer": "address:12", "recipient": "address:13", "amount": "0"}),
    );
    push(
        &mut v,
        "type",
        "ReferralSwept",
        0,
        body(
            &(flashpoint_market::events::ReferralSwept {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                referrer: Pubkey::new_from_array([12u8; 32]),
                amount: 0u64,
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "referrer": "address:12", "amount": "0"}),
    );
    push(
        &mut v,
        "type",
        "ReferrerLedger",
        0,
        body(
            &(flashpoint_market::state::ReferrerLedger {
                version: 0u8,
                bump: 0u8,
                referrer: Pubkey::new_from_array([13u8; 32]),
                balance: 0u64,
                claimed_total: 0u64,
                seq: 0u64,
                rent_refund_to: Pubkey::new_from_array([17u8; 32]),
                auto_policy: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "referrer": "address:13", "balance": "0", "claimed_total": "0", "seq": "0", "rent_refund_to": "address:17", "auto_policy": {"$bytes": "000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"}, "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "type",
        "Resolved",
        0,
        body(
            &(flashpoint_market::events::Resolved {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                outcome: 0u8,
                r_final: 0u64,
                s_winner: 0u128,
                resolution_ref: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "outcome": 0, "r_final": "0", "s_winner": "0", "resolution_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "type",
        "Resumed",
        0,
        body(
            &(flashpoint_market::events::Resumed {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                new_epoch: 0u32,
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "new_epoch": 0}),
    );
    push(
        &mut v,
        "type",
        "SetAuthoritiesArgs",
        0,
        body(
            &(flashpoint_market::SetAuthoritiesArgs {
                admin: Pubkey::new_from_array([11u8; 32]),
                creator_authority: Pubkey::new_from_array([12u8; 32]),
                resolver_authority: Pubkey::new_from_array([13u8; 32]),
                pauser_authority: Pubkey::new_from_array([14u8; 32]),
            }),
        ),
        json!({"admin": "address:11", "creator_authority": "address:12", "resolver_authority": "address:13", "pauser_authority": "address:14"}),
    );
    push(
        &mut v,
        "type",
        "Settled",
        0,
        body(
            &(flashpoint_market::events::Settled {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                kind: flashpoint_market::events::SettlementKind::Win,
                authority: Pubkey::new_from_array([13u8; 32]),
                destination: Pubkey::new_from_array([14u8; 32]),
                winnings: 0u64,
                cashback: 0u64,
                refund: 0u64,
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "kind": "Win", "authority": "address:13", "destination": "address:14", "winnings": "0", "cashback": "0", "refund": "0"}),
    );
    push(
        &mut v,
        "type",
        "SettlementKind",
        0,
        body(&(flashpoint_market::events::SettlementKind::Win)),
        json!("Win"),
    );
    push(
        &mut v,
        "type",
        "TreasuryWithdrawn",
        0,
        body(
            &(flashpoint_market::events::TreasuryWithdrawn {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                destination: Pubkey::new_from_array([12u8; 32]),
                amount: 0u64,
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "destination": "address:12", "amount": "0"}),
    );
    push(
        &mut v,
        "type",
        "Voided",
        0,
        body(
            &(flashpoint_market::events::Voided {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                reason: 0u8,
                resolution_ref: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "reason": 0, "resolution_ref": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "instruction",
        "buy",
        1,
        (flashpoint_market::instruction::Buy {
            outcome: 255u8,
            gross: 18446744073709551615u64,
            min_shares: 340282366920938463463374607431768211455u128,
            expected_epoch: 4294967295u32,
            client_intent_id: [
                255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                255u8, 255u8, 255u8, 255u8,
            ],
            referrer: Some(Pubkey::new_from_array([17u8; 32])),
        })
        .data(),
        json!({"outcome": 255, "gross": "18446744073709551615", "min_shares": "340282366920938463463374607431768211455", "expected_epoch": 4294967295u32, "client_intent_id": {"$bytes": "ffffffffffffffffffffffffffffffff"}, "referrer": "address:17"}),
    );
    push(
        &mut v,
        "instruction",
        "claim_referral",
        1,
        (flashpoint_market::instruction::ClaimReferral {
            amount: 18446744073709551615u64,
        })
        .data(),
        json!({"amount": "18446744073709551615"}),
    );
    push(
        &mut v,
        "instruction",
        "create_market",
        1,
        (flashpoint_market::instruction::CreateMarket {
            args: flashpoint_market::CreateMarketArgs {
                source_id: 255u8,
                fixture_id: 18446744073709551615u64,
                template_id: 65535u16,
                template_version: 65535u16,
                question_key: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                birth_ref: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                terms_hash: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                k: 255u8,
                admission_deadline_slot: 18446744073709551615u64,
            },
        })
        .data(),
        json!({"args": {"source_id": 255, "fixture_id": "18446744073709551615", "template_id": 65535, "template_version": 65535, "question_key": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "birth_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "terms_hash": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "k": 255, "admission_deadline_slot": "18446744073709551615"}}),
    );
    push(
        &mut v,
        "instruction",
        "extend_admission",
        1,
        (flashpoint_market::instruction::ExtendAdmission {
            new_deadline_slot: 18446744073709551615u64,
        })
        .data(),
        json!({"new_deadline_slot": "18446744073709551615"}),
    );
    push(
        &mut v,
        "instruction",
        "init_config",
        1,
        (flashpoint_market::instruction::InitConfig {
            authorities: flashpoint_market::InitAuthorities {
                admin: Pubkey::new_from_array([12u8; 32]),
                creator_authority: Pubkey::new_from_array([13u8; 32]),
                resolver_authority: Pubkey::new_from_array([14u8; 32]),
                pauser_authority: Pubkey::new_from_array([15u8; 32]),
            },
        })
        .data(),
        json!({"authorities": {"admin": "address:12", "creator_authority": "address:13", "resolver_authority": "address:14", "pauser_authority": "address:15"}}),
    );
    push(
        &mut v,
        "instruction",
        "open_position",
        1,
        (flashpoint_market::instruction::OpenPosition {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "open_referral_accrual",
        1,
        (flashpoint_market::instruction::OpenReferralAccrual {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "open_referrer_ledger",
        1,
        (flashpoint_market::instruction::OpenReferrerLedger {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "pause",
        1,
        (flashpoint_market::instruction::Pause {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "probe_program_data",
        1,
        (flashpoint_market::instruction::ProbeProgramData {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "resolve",
        1,
        (flashpoint_market::instruction::Resolve {
            expected_lifecycle_seq: 18446744073709551615u64,
            outcome: 255u8,
            resolution_ref: [
                255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
            ],
        })
        .data(),
        json!({"expected_lifecycle_seq": "18446744073709551615", "outcome": 255, "resolution_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "instruction",
        "resume",
        1,
        (flashpoint_market::instruction::Resume {
            expected_lifecycle_seq: 18446744073709551615u64,
        })
        .data(),
        json!({"expected_lifecycle_seq": "18446744073709551615"}),
    );
    push(
        &mut v,
        "instruction",
        "set_authorities",
        1,
        (flashpoint_market::instruction::SetAuthorities {
            args: flashpoint_market::SetAuthoritiesArgs {
                admin: Pubkey::new_from_array([12u8; 32]),
                creator_authority: Pubkey::new_from_array([13u8; 32]),
                resolver_authority: Pubkey::new_from_array([14u8; 32]),
                pauser_authority: Pubkey::new_from_array([15u8; 32]),
            },
        })
        .data(),
        json!({"args": {"admin": "address:12", "creator_authority": "address:13", "resolver_authority": "address:14", "pauser_authority": "address:15"}}),
    );
    push(
        &mut v,
        "instruction",
        "settle_position",
        1,
        (flashpoint_market::instruction::SettlePosition {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "smoke",
        1,
        (flashpoint_market::instruction::Smoke {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "sweep_referral",
        1,
        (flashpoint_market::instruction::SweepReferral {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "void",
        1,
        (flashpoint_market::instruction::Void {
            expected_lifecycle_seq: 18446744073709551615u64,
            reason: 255u8,
            resolution_ref: [
                255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
            ],
        })
        .data(),
        json!({"expected_lifecycle_seq": "18446744073709551615", "reason": 255, "resolution_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "instruction",
        "withdraw_treasury",
        1,
        (flashpoint_market::instruction::WithdrawTreasury {
            amount: 18446744073709551615u64,
        })
        .data(),
        json!({"amount": "18446744073709551615"}),
    );
    push(
        &mut v,
        "account",
        "ActiveSlot",
        1,
        account(
            &(flashpoint_market::state::ActiveSlot {
                version: 255u8,
                bump: 255u8,
                market: Pubkey::new_from_array([14u8; 32]),
                rent_refund_to: Pubkey::new_from_array([15u8; 32]),
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "market": "address:14", "rent_refund_to": "address:15", "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "account",
        "Config",
        1,
        account(
            &(flashpoint_market::state::Config {
                version: 255u8,
                bump: 255u8,
                admin: Pubkey::new_from_array([14u8; 32]),
                creator_authority: Pubkey::new_from_array([15u8; 32]),
                resolver_authority: Pubkey::new_from_array([16u8; 32]),
                pauser_authority: Pubkey::new_from_array([17u8; 32]),
                treasury_destination: Pubkey::new_from_array([18u8; 32]),
                usdc_mint: Pubkey::new_from_array([19u8; 32]),
                referral_vault: Pubkey::new_from_array([20u8; 32]),
                referral_vault_bump: 255u8,
                seq: 18446744073709551615u64,
                kora_payment_destination: Pubkey::new_from_array([14u8; 32]),
                max_network_fee_micro: 18446744073709551615u64,
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "admin": "address:14", "creator_authority": "address:15", "resolver_authority": "address:16", "pauser_authority": "address:17", "treasury_destination": "address:18", "usdc_mint": "address:19", "referral_vault": "address:20", "referral_vault_bump": 255, "seq": "18446744073709551615", "kora_payment_destination": "address:14", "max_network_fee_micro": "18446744073709551615", "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "account",
        "Market",
        1,
        account(
            &(flashpoint_market::state::Market {
                version: 255u8,
                bump: 255u8,
                vault_bump: 255u8,
                market_id: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                status: 255u8,
                epoch: 4294967295u32,
                lifecycle_seq: 18446744073709551615u64,
                event_seq: 18446744073709551615u64,
                k: 255u8,
                alpha_q64: 340282366920938463463374607431768211455u128,
                outcomes: [
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                ],
                reserve_r: 18446744073709551615u64,
                fee_locked: 18446744073709551615u64,
                total_gross: 18446744073709551615u64,
                cashback_accrued: 18446744073709551615u64,
                referral_accrued: 18446744073709551615u64,
                referral_swept: 18446744073709551615u64,
                treasury_withdrawn: 18446744073709551615u64,
                paid_winnings: 18446744073709551615u64,
                paid_cashback: 18446744073709551615u64,
                paid_refunds: 18446744073709551615u64,
                buy_count: 18446744073709551615u64,
                r_final: 18446744073709551615u64,
                s_winner: 340282366920938463463374607431768211455u128,
                winning_outcome: 255u8,
                void_reason: 255u8,
                source_id: 255u8,
                fixture_id: 18446744073709551615u64,
                template_id: 65535u16,
                template_version: 65535u16,
                question_key: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                birth_ref: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                terms_hash: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                resolution_ref: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                admission_deadline_slot: 18446744073709551615u64,
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "vault_bump": 255, "market_id": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "status": 255, "epoch": 4294967295u32, "lifecycle_seq": "18446744073709551615", "event_seq": "18446744073709551615", "k": 255, "alpha_q64": "340282366920938463463374607431768211455", "outcomes": [{"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}], "reserve_r": "18446744073709551615", "fee_locked": "18446744073709551615", "total_gross": "18446744073709551615", "cashback_accrued": "18446744073709551615", "referral_accrued": "18446744073709551615", "referral_swept": "18446744073709551615", "treasury_withdrawn": "18446744073709551615", "paid_winnings": "18446744073709551615", "paid_cashback": "18446744073709551615", "paid_refunds": "18446744073709551615", "buy_count": "18446744073709551615", "r_final": "18446744073709551615", "s_winner": "340282366920938463463374607431768211455", "winning_outcome": 255, "void_reason": 255, "source_id": 255, "fixture_id": "18446744073709551615", "template_id": 65535, "template_version": 65535, "question_key": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "birth_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "terms_hash": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "resolution_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "admission_deadline_slot": "18446744073709551615", "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "account",
        "Position",
        1,
        account(
            &(flashpoint_market::state::Position {
                version: 255u8,
                bump: 255u8,
                market: Pubkey::new_from_array([14u8; 32]),
                authority: Pubkey::new_from_array([15u8; 32]),
                rent_refund_to: Pubkey::new_from_array([16u8; 32]),
                shares: [
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                ],
                gross_paid: 18446744073709551615u64,
                cashback_accrued: 18446744073709551615u64,
                buy_count: 4294967295u32,
                settled: true,
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "market": "address:14", "authority": "address:15", "rent_refund_to": "address:16", "shares": ["340282366920938463463374607431768211455", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455"], "gross_paid": "18446744073709551615", "cashback_accrued": "18446744073709551615", "buy_count": 4294967295u32, "settled": true, "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "account",
        "ReferralAccrual",
        1,
        account(
            &(flashpoint_market::state::ReferralAccrual {
                version: 255u8,
                bump: 255u8,
                market: Pubkey::new_from_array([14u8; 32]),
                referrer: Pubkey::new_from_array([15u8; 32]),
                amount: 18446744073709551615u64,
                swept: true,
                rent_refund_to: Pubkey::new_from_array([18u8; 32]),
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "market": "address:14", "referrer": "address:15", "amount": "18446744073709551615", "swept": true, "rent_refund_to": "address:18", "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "account",
        "ReferrerLedger",
        1,
        account(
            &(flashpoint_market::state::ReferrerLedger {
                version: 255u8,
                bump: 255u8,
                referrer: Pubkey::new_from_array([14u8; 32]),
                balance: 18446744073709551615u64,
                claimed_total: 18446744073709551615u64,
                seq: 18446744073709551615u64,
                rent_refund_to: Pubkey::new_from_array([18u8; 32]),
                auto_policy: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "referrer": "address:14", "balance": "18446744073709551615", "claimed_total": "18446744073709551615", "seq": "18446744073709551615", "rent_refund_to": "address:18", "auto_policy": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "event",
        "AdmissionExtended",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::AdmissionExtended {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    slot: 18446744073709551615u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "slot": "18446744073709551615"}),
    );
    push(
        &mut v,
        "event",
        "Bought",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Bought {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    authority: Pubkey::new_from_array([13u8; 32]),
                    outcome: 255u8,
                    gross: 18446744073709551615u64,
                    fee: 18446744073709551615u64,
                    net: 18446744073709551615u64,
                    shares: 340282366920938463463374607431768211455u128,
                    cashback: 18446744073709551615u64,
                    referrer: Some(Pubkey::new_from_array([20u8; 32])),
                    referral_amount: 18446744073709551615u64,
                    epoch: 4294967295u32,
                    client_intent_id: [
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    ],
                    post_r: 18446744073709551615u64,
                    post_s: 340282366920938463463374607431768211455u128,
                    post_p: 340282366920938463463374607431768211455u128,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "authority": "address:13", "outcome": 255, "gross": "18446744073709551615", "fee": "18446744073709551615", "net": "18446744073709551615", "shares": "340282366920938463463374607431768211455", "cashback": "18446744073709551615", "referrer": "address:20", "referral_amount": "18446744073709551615", "epoch": 4294967295u32, "client_intent_id": {"$bytes": "ffffffffffffffffffffffffffffffff"}, "post_r": "18446744073709551615", "post_s": "340282366920938463463374607431768211455", "post_p": "340282366920938463463374607431768211455"}),
    );
    push(
        &mut v,
        "event",
        "ConfigChanged",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ConfigChanged {
                    envelope: flashpoint_market::events::GlobalEnvelope {
                        schema_version: 255u8,
                        subject: Pubkey::new_from_array([13u8; 32]),
                        subject_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "subject": "address:13", "subject_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}}),
    );
    push(
        &mut v,
        "event",
        "MarketCreated",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::MarketCreated {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    market_id: [
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8,
                    ],
                    source_id: 255u8,
                    fixture_id: 18446744073709551615u64,
                    k: 255u8,
                    template_id: 65535u16,
                    template_version: 65535u16,
                    question_key: [
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8,
                    ],
                    birth_ref: [
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8,
                    ],
                    terms_hash: [
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8,
                    ],
                    admission_deadline_slot: 18446744073709551615u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "market_id": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "source_id": 255, "fixture_id": "18446744073709551615", "k": 255, "template_id": 65535, "template_version": 65535, "question_key": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "birth_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "terms_hash": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "admission_deadline_slot": "18446744073709551615"}),
    );
    push(
        &mut v,
        "event",
        "Paused",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Paused {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}}),
    );
    push(
        &mut v,
        "event",
        "ReferralClaimed",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ReferralClaimed {
                    envelope: flashpoint_market::events::GlobalEnvelope {
                        schema_version: 255u8,
                        subject: Pubkey::new_from_array([13u8; 32]),
                        subject_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    referrer: Pubkey::new_from_array([13u8; 32]),
                    recipient: Pubkey::new_from_array([14u8; 32]),
                    amount: 18446744073709551615u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "subject": "address:13", "subject_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "referrer": "address:13", "recipient": "address:14", "amount": "18446744073709551615"}),
    );
    push(
        &mut v,
        "event",
        "ReferralSwept",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ReferralSwept {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    referrer: Pubkey::new_from_array([13u8; 32]),
                    amount: 18446744073709551615u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "referrer": "address:13", "amount": "18446744073709551615"}),
    );
    push(
        &mut v,
        "event",
        "Resolved",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Resolved {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    outcome: 255u8,
                    r_final: 18446744073709551615u64,
                    s_winner: 340282366920938463463374607431768211455u128,
                    resolution_ref: [
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8,
                    ],
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "outcome": 255, "r_final": "18446744073709551615", "s_winner": "340282366920938463463374607431768211455", "resolution_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "event",
        "Resumed",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Resumed {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    new_epoch: 4294967295u32,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "new_epoch": 4294967295u32}),
    );
    push(
        &mut v,
        "event",
        "Settled",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Settled {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    kind: flashpoint_market::events::SettlementKind::CashbackOnly,
                    authority: Pubkey::new_from_array([14u8; 32]),
                    destination: Pubkey::new_from_array([15u8; 32]),
                    winnings: 18446744073709551615u64,
                    cashback: 18446744073709551615u64,
                    refund: 18446744073709551615u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "kind": "CashbackOnly", "authority": "address:14", "destination": "address:15", "winnings": "18446744073709551615", "cashback": "18446744073709551615", "refund": "18446744073709551615"}),
    );
    push(
        &mut v,
        "event",
        "TreasuryWithdrawn",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::TreasuryWithdrawn {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    destination: Pubkey::new_from_array([13u8; 32]),
                    amount: 18446744073709551615u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "destination": "address:13", "amount": "18446744073709551615"}),
    );
    push(
        &mut v,
        "event",
        "Voided",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Voided {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    reason: 255u8,
                    resolution_ref: [
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                        255u8, 255u8,
                    ],
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "reason": 255, "resolution_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "type",
        "ActiveSlot",
        1,
        body(
            &(flashpoint_market::state::ActiveSlot {
                version: 255u8,
                bump: 255u8,
                market: Pubkey::new_from_array([14u8; 32]),
                rent_refund_to: Pubkey::new_from_array([15u8; 32]),
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "market": "address:14", "rent_refund_to": "address:15", "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "type",
        "AdmissionExtended",
        1,
        body(
            &(flashpoint_market::events::AdmissionExtended {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                slot: 18446744073709551615u64,
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "slot": "18446744073709551615"}),
    );
    push(
        &mut v,
        "type",
        "Bought",
        1,
        body(
            &(flashpoint_market::events::Bought {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                authority: Pubkey::new_from_array([13u8; 32]),
                outcome: 255u8,
                gross: 18446744073709551615u64,
                fee: 18446744073709551615u64,
                net: 18446744073709551615u64,
                shares: 340282366920938463463374607431768211455u128,
                cashback: 18446744073709551615u64,
                referrer: Some(Pubkey::new_from_array([20u8; 32])),
                referral_amount: 18446744073709551615u64,
                epoch: 4294967295u32,
                client_intent_id: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                post_r: 18446744073709551615u64,
                post_s: 340282366920938463463374607431768211455u128,
                post_p: 340282366920938463463374607431768211455u128,
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "authority": "address:13", "outcome": 255, "gross": "18446744073709551615", "fee": "18446744073709551615", "net": "18446744073709551615", "shares": "340282366920938463463374607431768211455", "cashback": "18446744073709551615", "referrer": "address:20", "referral_amount": "18446744073709551615", "epoch": 4294967295u32, "client_intent_id": {"$bytes": "ffffffffffffffffffffffffffffffff"}, "post_r": "18446744073709551615", "post_s": "340282366920938463463374607431768211455", "post_p": "340282366920938463463374607431768211455"}),
    );
    push(
        &mut v,
        "type",
        "Config",
        1,
        body(
            &(flashpoint_market::state::Config {
                version: 255u8,
                bump: 255u8,
                admin: Pubkey::new_from_array([14u8; 32]),
                creator_authority: Pubkey::new_from_array([15u8; 32]),
                resolver_authority: Pubkey::new_from_array([16u8; 32]),
                pauser_authority: Pubkey::new_from_array([17u8; 32]),
                treasury_destination: Pubkey::new_from_array([18u8; 32]),
                usdc_mint: Pubkey::new_from_array([19u8; 32]),
                referral_vault: Pubkey::new_from_array([20u8; 32]),
                referral_vault_bump: 255u8,
                seq: 18446744073709551615u64,
                kora_payment_destination: Pubkey::new_from_array([14u8; 32]),
                max_network_fee_micro: 18446744073709551615u64,
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "admin": "address:14", "creator_authority": "address:15", "resolver_authority": "address:16", "pauser_authority": "address:17", "treasury_destination": "address:18", "usdc_mint": "address:19", "referral_vault": "address:20", "referral_vault_bump": 255, "seq": "18446744073709551615", "kora_payment_destination": "address:14", "max_network_fee_micro": "18446744073709551615", "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "type",
        "ConfigChanged",
        1,
        body(
            &(flashpoint_market::events::ConfigChanged {
                envelope: flashpoint_market::events::GlobalEnvelope {
                    schema_version: 255u8,
                    subject: Pubkey::new_from_array([13u8; 32]),
                    subject_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
            }),
        ),
        json!({"envelope": {"schema_version": 255, "subject": "address:13", "subject_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}}),
    );
    push(
        &mut v,
        "type",
        "CreateMarketArgs",
        1,
        body(
            &(flashpoint_market::CreateMarketArgs {
                source_id: 255u8,
                fixture_id: 18446744073709551615u64,
                template_id: 65535u16,
                template_version: 65535u16,
                question_key: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                birth_ref: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                terms_hash: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                k: 255u8,
                admission_deadline_slot: 18446744073709551615u64,
            }),
        ),
        json!({"source_id": 255, "fixture_id": "18446744073709551615", "template_id": 65535, "template_version": 65535, "question_key": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "birth_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "terms_hash": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "k": 255, "admission_deadline_slot": "18446744073709551615"}),
    );
    push(
        &mut v,
        "type",
        "GlobalEnvelope",
        1,
        body(
            &(flashpoint_market::events::GlobalEnvelope {
                schema_version: 255u8,
                subject: Pubkey::new_from_array([13u8; 32]),
                subject_seq: 18446744073709551615u64,
                slot: 18446744073709551615u64,
                unix_ts: -9223372036854775808i64,
            }),
        ),
        json!({"schema_version": 255, "subject": "address:13", "subject_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}),
    );
    push(
        &mut v,
        "type",
        "InitAuthorities",
        1,
        body(
            &(flashpoint_market::InitAuthorities {
                admin: Pubkey::new_from_array([12u8; 32]),
                creator_authority: Pubkey::new_from_array([13u8; 32]),
                resolver_authority: Pubkey::new_from_array([14u8; 32]),
                pauser_authority: Pubkey::new_from_array([15u8; 32]),
            }),
        ),
        json!({"admin": "address:12", "creator_authority": "address:13", "resolver_authority": "address:14", "pauser_authority": "address:15"}),
    );
    push(
        &mut v,
        "type",
        "Market",
        1,
        body(
            &(flashpoint_market::state::Market {
                version: 255u8,
                bump: 255u8,
                vault_bump: 255u8,
                market_id: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                status: 255u8,
                epoch: 4294967295u32,
                lifecycle_seq: 18446744073709551615u64,
                event_seq: 18446744073709551615u64,
                k: 255u8,
                alpha_q64: 340282366920938463463374607431768211455u128,
                outcomes: [
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 18446744073709551615u64,
                        s: 340282366920938463463374607431768211455u128,
                        p: 340282366920938463463374607431768211455u128,
                    },
                ],
                reserve_r: 18446744073709551615u64,
                fee_locked: 18446744073709551615u64,
                total_gross: 18446744073709551615u64,
                cashback_accrued: 18446744073709551615u64,
                referral_accrued: 18446744073709551615u64,
                referral_swept: 18446744073709551615u64,
                treasury_withdrawn: 18446744073709551615u64,
                paid_winnings: 18446744073709551615u64,
                paid_cashback: 18446744073709551615u64,
                paid_refunds: 18446744073709551615u64,
                buy_count: 18446744073709551615u64,
                r_final: 18446744073709551615u64,
                s_winner: 340282366920938463463374607431768211455u128,
                winning_outcome: 255u8,
                void_reason: 255u8,
                source_id: 255u8,
                fixture_id: 18446744073709551615u64,
                template_id: 65535u16,
                template_version: 65535u16,
                question_key: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                birth_ref: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                terms_hash: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                resolution_ref: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                admission_deadline_slot: 18446744073709551615u64,
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "vault_bump": 255, "market_id": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "status": 255, "epoch": 4294967295u32, "lifecycle_seq": "18446744073709551615", "event_seq": "18446744073709551615", "k": 255, "alpha_q64": "340282366920938463463374607431768211455", "outcomes": [{"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}, {"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}], "reserve_r": "18446744073709551615", "fee_locked": "18446744073709551615", "total_gross": "18446744073709551615", "cashback_accrued": "18446744073709551615", "referral_accrued": "18446744073709551615", "referral_swept": "18446744073709551615", "treasury_withdrawn": "18446744073709551615", "paid_winnings": "18446744073709551615", "paid_cashback": "18446744073709551615", "paid_refunds": "18446744073709551615", "buy_count": "18446744073709551615", "r_final": "18446744073709551615", "s_winner": "340282366920938463463374607431768211455", "winning_outcome": 255, "void_reason": 255, "source_id": 255, "fixture_id": "18446744073709551615", "template_id": 65535, "template_version": 65535, "question_key": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "birth_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "terms_hash": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "resolution_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "admission_deadline_slot": "18446744073709551615", "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "type",
        "MarketCreated",
        1,
        body(
            &(flashpoint_market::events::MarketCreated {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                market_id: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                source_id: 255u8,
                fixture_id: 18446744073709551615u64,
                k: 255u8,
                template_id: 65535u16,
                template_version: 65535u16,
                question_key: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                birth_ref: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                terms_hash: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                admission_deadline_slot: 18446744073709551615u64,
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "market_id": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "source_id": 255, "fixture_id": "18446744073709551615", "k": 255, "template_id": 65535, "template_version": 65535, "question_key": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "birth_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "terms_hash": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "admission_deadline_slot": "18446744073709551615"}),
    );
    push(
        &mut v,
        "type",
        "MarketEnvelope",
        1,
        body(
            &(flashpoint_market::events::MarketEnvelope {
                schema_version: 255u8,
                market: Pubkey::new_from_array([13u8; 32]),
                event_seq: 18446744073709551615u64,
                slot: 18446744073709551615u64,
                unix_ts: -9223372036854775808i64,
            }),
        ),
        json!({"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}),
    );
    push(
        &mut v,
        "type",
        "Outcome",
        1,
        body(
            &(flashpoint_market::state::Outcome {
                r: 18446744073709551615u64,
                s: 340282366920938463463374607431768211455u128,
                p: 340282366920938463463374607431768211455u128,
            }),
        ),
        json!({"r": "18446744073709551615", "s": "340282366920938463463374607431768211455", "p": "340282366920938463463374607431768211455"}),
    );
    push(
        &mut v,
        "type",
        "Paused",
        1,
        body(
            &(flashpoint_market::events::Paused {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}}),
    );
    push(
        &mut v,
        "type",
        "Position",
        1,
        body(
            &(flashpoint_market::state::Position {
                version: 255u8,
                bump: 255u8,
                market: Pubkey::new_from_array([14u8; 32]),
                authority: Pubkey::new_from_array([15u8; 32]),
                rent_refund_to: Pubkey::new_from_array([16u8; 32]),
                shares: [
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                    340282366920938463463374607431768211455u128,
                ],
                gross_paid: 18446744073709551615u64,
                cashback_accrued: 18446744073709551615u64,
                buy_count: 4294967295u32,
                settled: true,
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "market": "address:14", "authority": "address:15", "rent_refund_to": "address:16", "shares": ["340282366920938463463374607431768211455", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455"], "gross_paid": "18446744073709551615", "cashback_accrued": "18446744073709551615", "buy_count": 4294967295u32, "settled": true, "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "type",
        "ReferralAccrual",
        1,
        body(
            &(flashpoint_market::state::ReferralAccrual {
                version: 255u8,
                bump: 255u8,
                market: Pubkey::new_from_array([14u8; 32]),
                referrer: Pubkey::new_from_array([15u8; 32]),
                amount: 18446744073709551615u64,
                swept: true,
                rent_refund_to: Pubkey::new_from_array([18u8; 32]),
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "market": "address:14", "referrer": "address:15", "amount": "18446744073709551615", "swept": true, "rent_refund_to": "address:18", "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "type",
        "ReferralClaimed",
        1,
        body(
            &(flashpoint_market::events::ReferralClaimed {
                envelope: flashpoint_market::events::GlobalEnvelope {
                    schema_version: 255u8,
                    subject: Pubkey::new_from_array([13u8; 32]),
                    subject_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                referrer: Pubkey::new_from_array([13u8; 32]),
                recipient: Pubkey::new_from_array([14u8; 32]),
                amount: 18446744073709551615u64,
            }),
        ),
        json!({"envelope": {"schema_version": 255, "subject": "address:13", "subject_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "referrer": "address:13", "recipient": "address:14", "amount": "18446744073709551615"}),
    );
    push(
        &mut v,
        "type",
        "ReferralSwept",
        1,
        body(
            &(flashpoint_market::events::ReferralSwept {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                referrer: Pubkey::new_from_array([13u8; 32]),
                amount: 18446744073709551615u64,
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "referrer": "address:13", "amount": "18446744073709551615"}),
    );
    push(
        &mut v,
        "type",
        "ReferrerLedger",
        1,
        body(
            &(flashpoint_market::state::ReferrerLedger {
                version: 255u8,
                bump: 255u8,
                referrer: Pubkey::new_from_array([14u8; 32]),
                balance: 18446744073709551615u64,
                claimed_total: 18446744073709551615u64,
                seq: 18446744073709551615u64,
                rent_refund_to: Pubkey::new_from_array([18u8; 32]),
                auto_policy: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "referrer": "address:14", "balance": "18446744073709551615", "claimed_total": "18446744073709551615", "seq": "18446744073709551615", "rent_refund_to": "address:18", "auto_policy": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "type",
        "Resolved",
        1,
        body(
            &(flashpoint_market::events::Resolved {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                outcome: 255u8,
                r_final: 18446744073709551615u64,
                s_winner: 340282366920938463463374607431768211455u128,
                resolution_ref: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "outcome": 255, "r_final": "18446744073709551615", "s_winner": "340282366920938463463374607431768211455", "resolution_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "type",
        "Resumed",
        1,
        body(
            &(flashpoint_market::events::Resumed {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                new_epoch: 4294967295u32,
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "new_epoch": 4294967295u32}),
    );
    push(
        &mut v,
        "type",
        "SetAuthoritiesArgs",
        1,
        body(
            &(flashpoint_market::SetAuthoritiesArgs {
                admin: Pubkey::new_from_array([12u8; 32]),
                creator_authority: Pubkey::new_from_array([13u8; 32]),
                resolver_authority: Pubkey::new_from_array([14u8; 32]),
                pauser_authority: Pubkey::new_from_array([15u8; 32]),
            }),
        ),
        json!({"admin": "address:12", "creator_authority": "address:13", "resolver_authority": "address:14", "pauser_authority": "address:15"}),
    );
    push(
        &mut v,
        "type",
        "Settled",
        1,
        body(
            &(flashpoint_market::events::Settled {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                kind: flashpoint_market::events::SettlementKind::CashbackOnly,
                authority: Pubkey::new_from_array([14u8; 32]),
                destination: Pubkey::new_from_array([15u8; 32]),
                winnings: 18446744073709551615u64,
                cashback: 18446744073709551615u64,
                refund: 18446744073709551615u64,
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "kind": "CashbackOnly", "authority": "address:14", "destination": "address:15", "winnings": "18446744073709551615", "cashback": "18446744073709551615", "refund": "18446744073709551615"}),
    );
    push(
        &mut v,
        "type",
        "SettlementKind",
        1,
        body(&(flashpoint_market::events::SettlementKind::CashbackOnly)),
        json!("CashbackOnly"),
    );
    push(
        &mut v,
        "type",
        "TreasuryWithdrawn",
        1,
        body(
            &(flashpoint_market::events::TreasuryWithdrawn {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                destination: Pubkey::new_from_array([13u8; 32]),
                amount: 18446744073709551615u64,
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "destination": "address:13", "amount": "18446744073709551615"}),
    );
    push(
        &mut v,
        "type",
        "Voided",
        1,
        body(
            &(flashpoint_market::events::Voided {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                reason: 255u8,
                resolution_ref: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "reason": 255, "resolution_ref": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "instruction",
        "buy",
        2,
        (flashpoint_market::instruction::Buy {
            outcome: 7u8,
            gross: 9007199254740993u64,
            min_shares: 18446744073709551618u128,
            expected_epoch: 10u32,
            client_intent_id: [
                11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                11u8,
            ],
            referrer: Some(Pubkey::new_from_array([18u8; 32])),
        })
        .data(),
        json!({"outcome": 7, "gross": "9007199254740993", "min_shares": "18446744073709551618", "expected_epoch": 10, "client_intent_id": {"$bytes": "0b0708090a0b0708090a0b0708090a0b"}, "referrer": "address:18"}),
    );
    push(
        &mut v,
        "instruction",
        "claim_referral",
        2,
        (flashpoint_market::instruction::ClaimReferral {
            amount: 9007199254740993u64,
        })
        .data(),
        json!({"amount": "9007199254740993"}),
    );
    push(
        &mut v,
        "instruction",
        "create_market",
        2,
        (flashpoint_market::instruction::CreateMarket {
            args: flashpoint_market::CreateMarketArgs {
                source_id: 7u8,
                fixture_id: 9007199254740993u64,
                template_id: 9u16,
                template_version: 10u16,
                question_key: [
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8,
                ],
                birth_ref: [
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8,
                ],
                terms_hash: [
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8,
                ],
                k: 9u8,
                admission_deadline_slot: 9007199254740994u64,
            },
        })
        .data(),
        json!({"args": {"source_id": 7, "fixture_id": "9007199254740993", "template_id": 9, "template_version": 10, "question_key": {"$bytes": "0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b07"}, "birth_ref": {"$bytes": "0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708"}, "terms_hash": {"$bytes": "08090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b070809"}, "k": 9, "admission_deadline_slot": "9007199254740994"}}),
    );
    push(
        &mut v,
        "instruction",
        "extend_admission",
        2,
        (flashpoint_market::instruction::ExtendAdmission {
            new_deadline_slot: 9007199254740993u64,
        })
        .data(),
        json!({"new_deadline_slot": "9007199254740993"}),
    );
    push(
        &mut v,
        "instruction",
        "init_config",
        2,
        (flashpoint_market::instruction::InitConfig {
            authorities: flashpoint_market::InitAuthorities {
                admin: Pubkey::new_from_array([13u8; 32]),
                creator_authority: Pubkey::new_from_array([14u8; 32]),
                resolver_authority: Pubkey::new_from_array([15u8; 32]),
                pauser_authority: Pubkey::new_from_array([16u8; 32]),
            },
        })
        .data(),
        json!({"authorities": {"admin": "address:13", "creator_authority": "address:14", "resolver_authority": "address:15", "pauser_authority": "address:16"}}),
    );
    push(
        &mut v,
        "instruction",
        "open_position",
        2,
        (flashpoint_market::instruction::OpenPosition {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "open_referral_accrual",
        2,
        (flashpoint_market::instruction::OpenReferralAccrual {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "open_referrer_ledger",
        2,
        (flashpoint_market::instruction::OpenReferrerLedger {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "pause",
        2,
        (flashpoint_market::instruction::Pause {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "probe_program_data",
        2,
        (flashpoint_market::instruction::ProbeProgramData {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "resolve",
        2,
        (flashpoint_market::instruction::Resolve {
            expected_lifecycle_seq: 9007199254740993u64,
            outcome: 8u8,
            resolution_ref: [
                9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                9u8, 10u8,
            ],
        })
        .data(),
        json!({"expected_lifecycle_seq": "9007199254740993", "outcome": 8, "resolution_ref": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}}),
    );
    push(
        &mut v,
        "instruction",
        "resume",
        2,
        (flashpoint_market::instruction::Resume {
            expected_lifecycle_seq: 9007199254740993u64,
        })
        .data(),
        json!({"expected_lifecycle_seq": "9007199254740993"}),
    );
    push(
        &mut v,
        "instruction",
        "set_authorities",
        2,
        (flashpoint_market::instruction::SetAuthorities {
            args: flashpoint_market::SetAuthoritiesArgs {
                admin: Pubkey::new_from_array([13u8; 32]),
                creator_authority: Pubkey::new_from_array([14u8; 32]),
                resolver_authority: Pubkey::new_from_array([15u8; 32]),
                pauser_authority: Pubkey::new_from_array([16u8; 32]),
            },
        })
        .data(),
        json!({"args": {"admin": "address:13", "creator_authority": "address:14", "resolver_authority": "address:15", "pauser_authority": "address:16"}}),
    );
    push(
        &mut v,
        "instruction",
        "settle_position",
        2,
        (flashpoint_market::instruction::SettlePosition {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "smoke",
        2,
        (flashpoint_market::instruction::Smoke {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "sweep_referral",
        2,
        (flashpoint_market::instruction::SweepReferral {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "void",
        2,
        (flashpoint_market::instruction::Void {
            expected_lifecycle_seq: 9007199254740993u64,
            reason: 8u8,
            resolution_ref: [
                9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                9u8, 10u8,
            ],
        })
        .data(),
        json!({"expected_lifecycle_seq": "9007199254740993", "reason": 8, "resolution_ref": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}}),
    );
    push(
        &mut v,
        "instruction",
        "withdraw_treasury",
        2,
        (flashpoint_market::instruction::WithdrawTreasury {
            amount: 9007199254740993u64,
        })
        .data(),
        json!({"amount": "9007199254740993"}),
    );
    push(
        &mut v,
        "account",
        "ActiveSlot",
        2,
        account(
            &(flashpoint_market::state::ActiveSlot {
                version: 7u8,
                bump: 8u8,
                market: Pubkey::new_from_array([15u8; 32]),
                rent_refund_to: Pubkey::new_from_array([16u8; 32]),
                _reserved: [
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "market": "address:15", "rent_refund_to": "address:16", "_reserved": {"$bytes": "0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b07"}}),
    );
    push(
        &mut v,
        "account",
        "Config",
        2,
        account(
            &(flashpoint_market::state::Config {
                version: 7u8,
                bump: 8u8,
                admin: Pubkey::new_from_array([15u8; 32]),
                creator_authority: Pubkey::new_from_array([16u8; 32]),
                resolver_authority: Pubkey::new_from_array([17u8; 32]),
                pauser_authority: Pubkey::new_from_array([18u8; 32]),
                treasury_destination: Pubkey::new_from_array([19u8; 32]),
                usdc_mint: Pubkey::new_from_array([20u8; 32]),
                referral_vault: Pubkey::new_from_array([21u8; 32]),
                referral_vault_bump: 11u8,
                seq: 9007199254740993u64,
                kora_payment_destination: Pubkey::new_from_array([15u8; 32]),
                max_network_fee_micro: 9007199254740994u64,
                _reserved: [
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "admin": "address:15", "creator_authority": "address:16", "resolver_authority": "address:17", "pauser_authority": "address:18", "treasury_destination": "address:19", "usdc_mint": "address:20", "referral_vault": "address:21", "referral_vault_bump": 11, "seq": "9007199254740993", "kora_payment_destination": "address:15", "max_network_fee_micro": "9007199254740994", "_reserved": {"$bytes": "0a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b07"}}),
    );
    push(
        &mut v,
        "account",
        "Market",
        2,
        account(
            &(flashpoint_market::state::Market {
                version: 7u8,
                bump: 8u8,
                vault_bump: 9u8,
                market_id: [
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8,
                ],
                status: 11u8,
                epoch: 7u32,
                lifecycle_seq: 9007199254740993u64,
                event_seq: 9007199254740994u64,
                k: 10u8,
                alpha_q64: 18446744073709551619u128,
                outcomes: [
                    flashpoint_market::state::Outcome {
                        r: 9007199254740996u64,
                        s: 18446744073709551621u128,
                        p: 18446744073709551622u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254740999u64,
                        s: 18446744073709551624u128,
                        p: 18446744073709551625u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254741002u64,
                        s: 18446744073709551627u128,
                        p: 18446744073709551628u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254741005u64,
                        s: 18446744073709551630u128,
                        p: 18446744073709551631u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254741008u64,
                        s: 18446744073709551633u128,
                        p: 18446744073709551634u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254741011u64,
                        s: 18446744073709551636u128,
                        p: 18446744073709551637u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254741014u64,
                        s: 18446744073709551639u128,
                        p: 18446744073709551640u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254741017u64,
                        s: 18446744073709551642u128,
                        p: 18446744073709551643u128,
                    },
                ],
                reserve_r: 9007199254741020u64,
                fee_locked: 9007199254741021u64,
                total_gross: 9007199254741022u64,
                cashback_accrued: 9007199254741023u64,
                referral_accrued: 9007199254741024u64,
                referral_swept: 9007199254741025u64,
                treasury_withdrawn: 9007199254741026u64,
                paid_winnings: 9007199254741027u64,
                paid_cashback: 9007199254741028u64,
                paid_refunds: 9007199254741029u64,
                buy_count: 9007199254741030u64,
                r_final: 9007199254741031u64,
                s_winner: 18446744073709551656u128,
                winning_outcome: 11u8,
                void_reason: 7u8,
                source_id: 8u8,
                fixture_id: 9007199254741033u64,
                template_id: 10u16,
                template_version: 11u16,
                question_key: [
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8,
                ],
                birth_ref: [
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8,
                ],
                terms_hash: [
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8,
                ],
                resolution_ref: [
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8,
                ],
                admission_deadline_slot: 9007199254741034u64,
                _reserved: [
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "vault_bump": 9, "market_id": {"$bytes": "0a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b"}, "status": 11, "epoch": 7, "lifecycle_seq": "9007199254740993", "event_seq": "9007199254740994", "k": 10, "alpha_q64": "18446744073709551619", "outcomes": [{"r": "9007199254740996", "s": "18446744073709551621", "p": "18446744073709551622"}, {"r": "9007199254740999", "s": "18446744073709551624", "p": "18446744073709551625"}, {"r": "9007199254741002", "s": "18446744073709551627", "p": "18446744073709551628"}, {"r": "9007199254741005", "s": "18446744073709551630", "p": "18446744073709551631"}, {"r": "9007199254741008", "s": "18446744073709551633", "p": "18446744073709551634"}, {"r": "9007199254741011", "s": "18446744073709551636", "p": "18446744073709551637"}, {"r": "9007199254741014", "s": "18446744073709551639", "p": "18446744073709551640"}, {"r": "9007199254741017", "s": "18446744073709551642", "p": "18446744073709551643"}], "reserve_r": "9007199254741020", "fee_locked": "9007199254741021", "total_gross": "9007199254741022", "cashback_accrued": "9007199254741023", "referral_accrued": "9007199254741024", "referral_swept": "9007199254741025", "treasury_withdrawn": "9007199254741026", "paid_winnings": "9007199254741027", "paid_cashback": "9007199254741028", "paid_refunds": "9007199254741029", "buy_count": "9007199254741030", "r_final": "9007199254741031", "s_winner": "18446744073709551656", "winning_outcome": 11, "void_reason": 7, "source_id": 8, "fixture_id": "9007199254741033", "template_id": 10, "template_version": 11, "question_key": {"$bytes": "0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708"}, "birth_ref": {"$bytes": "08090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b070809"}, "terms_hash": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}, "resolution_ref": {"$bytes": "0a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b"}, "admission_deadline_slot": "9007199254741034", "_reserved": {"$bytes": "0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b070809"}}),
    );
    push(
        &mut v,
        "account",
        "Position",
        2,
        account(
            &(flashpoint_market::state::Position {
                version: 7u8,
                bump: 8u8,
                market: Pubkey::new_from_array([15u8; 32]),
                authority: Pubkey::new_from_array([16u8; 32]),
                rent_refund_to: Pubkey::new_from_array([17u8; 32]),
                shares: [
                    18446744073709551617u128,
                    18446744073709551618u128,
                    18446744073709551619u128,
                    18446744073709551620u128,
                    18446744073709551621u128,
                    18446744073709551622u128,
                    18446744073709551623u128,
                    18446744073709551624u128,
                ],
                gross_paid: 9007199254741001u64,
                cashback_accrued: 9007199254741002u64,
                buy_count: 10u32,
                settled: false,
                _reserved: [
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "market": "address:15", "authority": "address:16", "rent_refund_to": "address:17", "shares": ["18446744073709551617", "18446744073709551618", "18446744073709551619", "18446744073709551620", "18446744073709551621", "18446744073709551622", "18446744073709551623", "18446744073709551624"], "gross_paid": "9007199254741001", "cashback_accrued": "9007199254741002", "buy_count": 10, "settled": false, "_reserved": {"$bytes": "0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}}),
    );
    push(
        &mut v,
        "account",
        "ReferralAccrual",
        2,
        account(
            &(flashpoint_market::state::ReferralAccrual {
                version: 7u8,
                bump: 8u8,
                market: Pubkey::new_from_array([15u8; 32]),
                referrer: Pubkey::new_from_array([16u8; 32]),
                amount: 9007199254740993u64,
                swept: false,
                rent_refund_to: Pubkey::new_from_array([19u8; 32]),
                _reserved: [
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "market": "address:15", "referrer": "address:16", "amount": "9007199254740993", "swept": false, "rent_refund_to": "address:19", "_reserved": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}}),
    );
    push(
        &mut v,
        "account",
        "ReferrerLedger",
        2,
        account(
            &(flashpoint_market::state::ReferrerLedger {
                version: 7u8,
                bump: 8u8,
                referrer: Pubkey::new_from_array([15u8; 32]),
                balance: 9007199254740993u64,
                claimed_total: 9007199254740994u64,
                seq: 9007199254740995u64,
                rent_refund_to: Pubkey::new_from_array([19u8; 32]),
                auto_policy: [
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                ],
                _reserved: [
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "referrer": "address:15", "balance": "9007199254740993", "claimed_total": "9007199254740994", "seq": "9007199254740995", "rent_refund_to": "address:19", "auto_policy": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b070809"}, "_reserved": {"$bytes": "0a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b"}}),
    );
    push(
        &mut v,
        "event",
        "AdmissionExtended",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::AdmissionExtended {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    slot: 9007199254740996u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "slot": "9007199254740996"}),
    );
    push(
        &mut v,
        "event",
        "Bought",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Bought {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    authority: Pubkey::new_from_array([14u8; 32]),
                    outcome: 9u8,
                    gross: 9007199254740996u64,
                    fee: 9007199254740997u64,
                    net: 9007199254740998u64,
                    shares: 18446744073709551623u128,
                    cashback: 9007199254741000u64,
                    referrer: Some(Pubkey::new_from_array([21u8; 32])),
                    referral_amount: 9007199254741001u64,
                    epoch: 7u32,
                    client_intent_id: [
                        8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                        7u8, 8u8,
                    ],
                    post_r: 9007199254741002u64,
                    post_s: 18446744073709551627u128,
                    post_p: 18446744073709551628u128,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "authority": "address:14", "outcome": 9, "gross": "9007199254740996", "fee": "9007199254740997", "net": "9007199254740998", "shares": "18446744073709551623", "cashback": "9007199254741000", "referrer": "address:21", "referral_amount": "9007199254741001", "epoch": 7, "client_intent_id": {"$bytes": "08090a0b0708090a0b0708090a0b0708"}, "post_r": "9007199254741002", "post_s": "18446744073709551627", "post_p": "18446744073709551628"}),
    );
    push(
        &mut v,
        "event",
        "ConfigChanged",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ConfigChanged {
                    envelope: flashpoint_market::events::GlobalEnvelope {
                        schema_version: 7u8,
                        subject: Pubkey::new_from_array([14u8; 32]),
                        subject_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "subject": "address:14", "subject_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}}),
    );
    push(
        &mut v,
        "event",
        "MarketCreated",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::MarketCreated {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    market_id: [
                        8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                        7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                        11u8, 7u8, 8u8, 9u8,
                    ],
                    source_id: 9u8,
                    fixture_id: 9007199254740996u64,
                    k: 11u8,
                    template_id: 7u16,
                    template_version: 8u16,
                    question_key: [
                        9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                        8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                        7u8, 8u8, 9u8, 10u8,
                    ],
                    birth_ref: [
                        10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                        9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                        8u8, 9u8, 10u8, 11u8,
                    ],
                    terms_hash: [
                        11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                        10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                        9u8, 10u8, 11u8, 7u8,
                    ],
                    admission_deadline_slot: 9007199254740997u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "market_id": {"$bytes": "08090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b070809"}, "source_id": 9, "fixture_id": "9007199254740996", "k": 11, "template_id": 7, "template_version": 8, "question_key": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}, "birth_ref": {"$bytes": "0a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b"}, "terms_hash": {"$bytes": "0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b07"}, "admission_deadline_slot": "9007199254740997"}),
    );
    push(
        &mut v,
        "event",
        "Paused",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Paused {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}}),
    );
    push(
        &mut v,
        "event",
        "ReferralClaimed",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ReferralClaimed {
                    envelope: flashpoint_market::events::GlobalEnvelope {
                        schema_version: 7u8,
                        subject: Pubkey::new_from_array([14u8; 32]),
                        subject_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    referrer: Pubkey::new_from_array([14u8; 32]),
                    recipient: Pubkey::new_from_array([15u8; 32]),
                    amount: 9007199254740996u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "subject": "address:14", "subject_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "referrer": "address:14", "recipient": "address:15", "amount": "9007199254740996"}),
    );
    push(
        &mut v,
        "event",
        "ReferralSwept",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ReferralSwept {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    referrer: Pubkey::new_from_array([14u8; 32]),
                    amount: 9007199254740996u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "referrer": "address:14", "amount": "9007199254740996"}),
    );
    push(
        &mut v,
        "event",
        "Resolved",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Resolved {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    outcome: 8u8,
                    r_final: 9007199254740996u64,
                    s_winner: 18446744073709551621u128,
                    resolution_ref: [
                        11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                        10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                        9u8, 10u8, 11u8, 7u8,
                    ],
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "outcome": 8, "r_final": "9007199254740996", "s_winner": "18446744073709551621", "resolution_ref": {"$bytes": "0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b07"}}),
    );
    push(
        &mut v,
        "event",
        "Resumed",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Resumed {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    new_epoch: 8u32,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "new_epoch": 8}),
    );
    push(
        &mut v,
        "event",
        "Settled",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Settled {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    kind: flashpoint_market::events::SettlementKind::Refund,
                    authority: Pubkey::new_from_array([15u8; 32]),
                    destination: Pubkey::new_from_array([16u8; 32]),
                    winnings: 9007199254740996u64,
                    cashback: 9007199254740997u64,
                    refund: 9007199254740998u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "kind": "Refund", "authority": "address:15", "destination": "address:16", "winnings": "9007199254740996", "cashback": "9007199254740997", "refund": "9007199254740998"}),
    );
    push(
        &mut v,
        "event",
        "TreasuryWithdrawn",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::TreasuryWithdrawn {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    destination: Pubkey::new_from_array([14u8; 32]),
                    amount: 9007199254740996u64,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "destination": "address:14", "amount": "9007199254740996"}),
    );
    push(
        &mut v,
        "event",
        "Voided",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::Voided {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    reason: 8u8,
                    resolution_ref: [
                        9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                        8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                        7u8, 8u8, 9u8, 10u8,
                    ],
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "reason": 8, "resolution_ref": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}}),
    );
    push(
        &mut v,
        "type",
        "ActiveSlot",
        2,
        body(
            &(flashpoint_market::state::ActiveSlot {
                version: 7u8,
                bump: 8u8,
                market: Pubkey::new_from_array([15u8; 32]),
                rent_refund_to: Pubkey::new_from_array([16u8; 32]),
                _reserved: [
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "market": "address:15", "rent_refund_to": "address:16", "_reserved": {"$bytes": "0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b07"}}),
    );
    push(
        &mut v,
        "type",
        "AdmissionExtended",
        2,
        body(
            &(flashpoint_market::events::AdmissionExtended {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                slot: 9007199254740996u64,
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "slot": "9007199254740996"}),
    );
    push(
        &mut v,
        "type",
        "Bought",
        2,
        body(
            &(flashpoint_market::events::Bought {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                authority: Pubkey::new_from_array([14u8; 32]),
                outcome: 9u8,
                gross: 9007199254740996u64,
                fee: 9007199254740997u64,
                net: 9007199254740998u64,
                shares: 18446744073709551623u128,
                cashback: 9007199254741000u64,
                referrer: Some(Pubkey::new_from_array([21u8; 32])),
                referral_amount: 9007199254741001u64,
                epoch: 7u32,
                client_intent_id: [
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8,
                ],
                post_r: 9007199254741002u64,
                post_s: 18446744073709551627u128,
                post_p: 18446744073709551628u128,
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "authority": "address:14", "outcome": 9, "gross": "9007199254740996", "fee": "9007199254740997", "net": "9007199254740998", "shares": "18446744073709551623", "cashback": "9007199254741000", "referrer": "address:21", "referral_amount": "9007199254741001", "epoch": 7, "client_intent_id": {"$bytes": "08090a0b0708090a0b0708090a0b0708"}, "post_r": "9007199254741002", "post_s": "18446744073709551627", "post_p": "18446744073709551628"}),
    );
    push(
        &mut v,
        "type",
        "Config",
        2,
        body(
            &(flashpoint_market::state::Config {
                version: 7u8,
                bump: 8u8,
                admin: Pubkey::new_from_array([15u8; 32]),
                creator_authority: Pubkey::new_from_array([16u8; 32]),
                resolver_authority: Pubkey::new_from_array([17u8; 32]),
                pauser_authority: Pubkey::new_from_array([18u8; 32]),
                treasury_destination: Pubkey::new_from_array([19u8; 32]),
                usdc_mint: Pubkey::new_from_array([20u8; 32]),
                referral_vault: Pubkey::new_from_array([21u8; 32]),
                referral_vault_bump: 11u8,
                seq: 9007199254740993u64,
                kora_payment_destination: Pubkey::new_from_array([15u8; 32]),
                max_network_fee_micro: 9007199254740994u64,
                _reserved: [
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "admin": "address:15", "creator_authority": "address:16", "resolver_authority": "address:17", "pauser_authority": "address:18", "treasury_destination": "address:19", "usdc_mint": "address:20", "referral_vault": "address:21", "referral_vault_bump": 11, "seq": "9007199254740993", "kora_payment_destination": "address:15", "max_network_fee_micro": "9007199254740994", "_reserved": {"$bytes": "0a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b07"}}),
    );
    push(
        &mut v,
        "type",
        "ConfigChanged",
        2,
        body(
            &(flashpoint_market::events::ConfigChanged {
                envelope: flashpoint_market::events::GlobalEnvelope {
                    schema_version: 7u8,
                    subject: Pubkey::new_from_array([14u8; 32]),
                    subject_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
            }),
        ),
        json!({"envelope": {"schema_version": 7, "subject": "address:14", "subject_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}}),
    );
    push(
        &mut v,
        "type",
        "CreateMarketArgs",
        2,
        body(
            &(flashpoint_market::CreateMarketArgs {
                source_id: 7u8,
                fixture_id: 9007199254740993u64,
                template_id: 9u16,
                template_version: 10u16,
                question_key: [
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8,
                ],
                birth_ref: [
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8,
                ],
                terms_hash: [
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8,
                ],
                k: 9u8,
                admission_deadline_slot: 9007199254740994u64,
            }),
        ),
        json!({"source_id": 7, "fixture_id": "9007199254740993", "template_id": 9, "template_version": 10, "question_key": {"$bytes": "0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b07"}, "birth_ref": {"$bytes": "0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708"}, "terms_hash": {"$bytes": "08090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b070809"}, "k": 9, "admission_deadline_slot": "9007199254740994"}),
    );
    push(
        &mut v,
        "type",
        "GlobalEnvelope",
        2,
        body(
            &(flashpoint_market::events::GlobalEnvelope {
                schema_version: 7u8,
                subject: Pubkey::new_from_array([14u8; 32]),
                subject_seq: 9007199254740993u64,
                slot: 9007199254740994u64,
                unix_ts: 9007199254740995i64,
            }),
        ),
        json!({"schema_version": 7, "subject": "address:14", "subject_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}),
    );
    push(
        &mut v,
        "type",
        "InitAuthorities",
        2,
        body(
            &(flashpoint_market::InitAuthorities {
                admin: Pubkey::new_from_array([13u8; 32]),
                creator_authority: Pubkey::new_from_array([14u8; 32]),
                resolver_authority: Pubkey::new_from_array([15u8; 32]),
                pauser_authority: Pubkey::new_from_array([16u8; 32]),
            }),
        ),
        json!({"admin": "address:13", "creator_authority": "address:14", "resolver_authority": "address:15", "pauser_authority": "address:16"}),
    );
    push(
        &mut v,
        "type",
        "Market",
        2,
        body(
            &(flashpoint_market::state::Market {
                version: 7u8,
                bump: 8u8,
                vault_bump: 9u8,
                market_id: [
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8,
                ],
                status: 11u8,
                epoch: 7u32,
                lifecycle_seq: 9007199254740993u64,
                event_seq: 9007199254740994u64,
                k: 10u8,
                alpha_q64: 18446744073709551619u128,
                outcomes: [
                    flashpoint_market::state::Outcome {
                        r: 9007199254740996u64,
                        s: 18446744073709551621u128,
                        p: 18446744073709551622u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254740999u64,
                        s: 18446744073709551624u128,
                        p: 18446744073709551625u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254741002u64,
                        s: 18446744073709551627u128,
                        p: 18446744073709551628u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254741005u64,
                        s: 18446744073709551630u128,
                        p: 18446744073709551631u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254741008u64,
                        s: 18446744073709551633u128,
                        p: 18446744073709551634u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254741011u64,
                        s: 18446744073709551636u128,
                        p: 18446744073709551637u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254741014u64,
                        s: 18446744073709551639u128,
                        p: 18446744073709551640u128,
                    },
                    flashpoint_market::state::Outcome {
                        r: 9007199254741017u64,
                        s: 18446744073709551642u128,
                        p: 18446744073709551643u128,
                    },
                ],
                reserve_r: 9007199254741020u64,
                fee_locked: 9007199254741021u64,
                total_gross: 9007199254741022u64,
                cashback_accrued: 9007199254741023u64,
                referral_accrued: 9007199254741024u64,
                referral_swept: 9007199254741025u64,
                treasury_withdrawn: 9007199254741026u64,
                paid_winnings: 9007199254741027u64,
                paid_cashback: 9007199254741028u64,
                paid_refunds: 9007199254741029u64,
                buy_count: 9007199254741030u64,
                r_final: 9007199254741031u64,
                s_winner: 18446744073709551656u128,
                winning_outcome: 11u8,
                void_reason: 7u8,
                source_id: 8u8,
                fixture_id: 9007199254741033u64,
                template_id: 10u16,
                template_version: 11u16,
                question_key: [
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8,
                ],
                birth_ref: [
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8,
                ],
                terms_hash: [
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8,
                ],
                resolution_ref: [
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8,
                ],
                admission_deadline_slot: 9007199254741034u64,
                _reserved: [
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "vault_bump": 9, "market_id": {"$bytes": "0a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b"}, "status": 11, "epoch": 7, "lifecycle_seq": "9007199254740993", "event_seq": "9007199254740994", "k": 10, "alpha_q64": "18446744073709551619", "outcomes": [{"r": "9007199254740996", "s": "18446744073709551621", "p": "18446744073709551622"}, {"r": "9007199254740999", "s": "18446744073709551624", "p": "18446744073709551625"}, {"r": "9007199254741002", "s": "18446744073709551627", "p": "18446744073709551628"}, {"r": "9007199254741005", "s": "18446744073709551630", "p": "18446744073709551631"}, {"r": "9007199254741008", "s": "18446744073709551633", "p": "18446744073709551634"}, {"r": "9007199254741011", "s": "18446744073709551636", "p": "18446744073709551637"}, {"r": "9007199254741014", "s": "18446744073709551639", "p": "18446744073709551640"}, {"r": "9007199254741017", "s": "18446744073709551642", "p": "18446744073709551643"}], "reserve_r": "9007199254741020", "fee_locked": "9007199254741021", "total_gross": "9007199254741022", "cashback_accrued": "9007199254741023", "referral_accrued": "9007199254741024", "referral_swept": "9007199254741025", "treasury_withdrawn": "9007199254741026", "paid_winnings": "9007199254741027", "paid_cashback": "9007199254741028", "paid_refunds": "9007199254741029", "buy_count": "9007199254741030", "r_final": "9007199254741031", "s_winner": "18446744073709551656", "winning_outcome": 11, "void_reason": 7, "source_id": 8, "fixture_id": "9007199254741033", "template_id": 10, "template_version": 11, "question_key": {"$bytes": "0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708"}, "birth_ref": {"$bytes": "08090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b070809"}, "terms_hash": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}, "resolution_ref": {"$bytes": "0a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b"}, "admission_deadline_slot": "9007199254741034", "_reserved": {"$bytes": "0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b070809"}}),
    );
    push(
        &mut v,
        "type",
        "MarketCreated",
        2,
        body(
            &(flashpoint_market::events::MarketCreated {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                market_id: [
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8,
                ],
                source_id: 9u8,
                fixture_id: 9007199254740996u64,
                k: 11u8,
                template_id: 7u16,
                template_version: 8u16,
                question_key: [
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8,
                ],
                birth_ref: [
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8,
                ],
                terms_hash: [
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8,
                ],
                admission_deadline_slot: 9007199254740997u64,
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "market_id": {"$bytes": "08090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b070809"}, "source_id": 9, "fixture_id": "9007199254740996", "k": 11, "template_id": 7, "template_version": 8, "question_key": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}, "birth_ref": {"$bytes": "0a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b"}, "terms_hash": {"$bytes": "0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b07"}, "admission_deadline_slot": "9007199254740997"}),
    );
    push(
        &mut v,
        "type",
        "MarketEnvelope",
        2,
        body(
            &(flashpoint_market::events::MarketEnvelope {
                schema_version: 7u8,
                market: Pubkey::new_from_array([14u8; 32]),
                event_seq: 9007199254740993u64,
                slot: 9007199254740994u64,
                unix_ts: 9007199254740995i64,
            }),
        ),
        json!({"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}),
    );
    push(
        &mut v,
        "type",
        "Outcome",
        2,
        body(
            &(flashpoint_market::state::Outcome {
                r: 9007199254740993u64,
                s: 18446744073709551618u128,
                p: 18446744073709551619u128,
            }),
        ),
        json!({"r": "9007199254740993", "s": "18446744073709551618", "p": "18446744073709551619"}),
    );
    push(
        &mut v,
        "type",
        "Paused",
        2,
        body(
            &(flashpoint_market::events::Paused {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}}),
    );
    push(
        &mut v,
        "type",
        "Position",
        2,
        body(
            &(flashpoint_market::state::Position {
                version: 7u8,
                bump: 8u8,
                market: Pubkey::new_from_array([15u8; 32]),
                authority: Pubkey::new_from_array([16u8; 32]),
                rent_refund_to: Pubkey::new_from_array([17u8; 32]),
                shares: [
                    18446744073709551617u128,
                    18446744073709551618u128,
                    18446744073709551619u128,
                    18446744073709551620u128,
                    18446744073709551621u128,
                    18446744073709551622u128,
                    18446744073709551623u128,
                    18446744073709551624u128,
                ],
                gross_paid: 9007199254741001u64,
                cashback_accrued: 9007199254741002u64,
                buy_count: 10u32,
                settled: false,
                _reserved: [
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "market": "address:15", "authority": "address:16", "rent_refund_to": "address:17", "shares": ["18446744073709551617", "18446744073709551618", "18446744073709551619", "18446744073709551620", "18446744073709551621", "18446744073709551622", "18446744073709551623", "18446744073709551624"], "gross_paid": "9007199254741001", "cashback_accrued": "9007199254741002", "buy_count": 10, "settled": false, "_reserved": {"$bytes": "0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}}),
    );
    push(
        &mut v,
        "type",
        "ReferralAccrual",
        2,
        body(
            &(flashpoint_market::state::ReferralAccrual {
                version: 7u8,
                bump: 8u8,
                market: Pubkey::new_from_array([15u8; 32]),
                referrer: Pubkey::new_from_array([16u8; 32]),
                amount: 9007199254740993u64,
                swept: false,
                rent_refund_to: Pubkey::new_from_array([19u8; 32]),
                _reserved: [
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "market": "address:15", "referrer": "address:16", "amount": "9007199254740993", "swept": false, "rent_refund_to": "address:19", "_reserved": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}}),
    );
    push(
        &mut v,
        "type",
        "ReferralClaimed",
        2,
        body(
            &(flashpoint_market::events::ReferralClaimed {
                envelope: flashpoint_market::events::GlobalEnvelope {
                    schema_version: 7u8,
                    subject: Pubkey::new_from_array([14u8; 32]),
                    subject_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                referrer: Pubkey::new_from_array([14u8; 32]),
                recipient: Pubkey::new_from_array([15u8; 32]),
                amount: 9007199254740996u64,
            }),
        ),
        json!({"envelope": {"schema_version": 7, "subject": "address:14", "subject_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "referrer": "address:14", "recipient": "address:15", "amount": "9007199254740996"}),
    );
    push(
        &mut v,
        "type",
        "ReferralSwept",
        2,
        body(
            &(flashpoint_market::events::ReferralSwept {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                referrer: Pubkey::new_from_array([14u8; 32]),
                amount: 9007199254740996u64,
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "referrer": "address:14", "amount": "9007199254740996"}),
    );
    push(
        &mut v,
        "type",
        "ReferrerLedger",
        2,
        body(
            &(flashpoint_market::state::ReferrerLedger {
                version: 7u8,
                bump: 8u8,
                referrer: Pubkey::new_from_array([15u8; 32]),
                balance: 9007199254740993u64,
                claimed_total: 9007199254740994u64,
                seq: 9007199254740995u64,
                rent_refund_to: Pubkey::new_from_array([19u8; 32]),
                auto_policy: [
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                ],
                _reserved: [
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "referrer": "address:15", "balance": "9007199254740993", "claimed_total": "9007199254740994", "seq": "9007199254740995", "rent_refund_to": "address:19", "auto_policy": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b070809"}, "_reserved": {"$bytes": "0a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b"}}),
    );
    push(
        &mut v,
        "type",
        "Resolved",
        2,
        body(
            &(flashpoint_market::events::Resolved {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                outcome: 8u8,
                r_final: 9007199254740996u64,
                s_winner: 18446744073709551621u128,
                resolution_ref: [
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8,
                ],
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "outcome": 8, "r_final": "9007199254740996", "s_winner": "18446744073709551621", "resolution_ref": {"$bytes": "0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b07"}}),
    );
    push(
        &mut v,
        "type",
        "Resumed",
        2,
        body(
            &(flashpoint_market::events::Resumed {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                new_epoch: 8u32,
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "new_epoch": 8}),
    );
    push(
        &mut v,
        "type",
        "SetAuthoritiesArgs",
        2,
        body(
            &(flashpoint_market::SetAuthoritiesArgs {
                admin: Pubkey::new_from_array([13u8; 32]),
                creator_authority: Pubkey::new_from_array([14u8; 32]),
                resolver_authority: Pubkey::new_from_array([15u8; 32]),
                pauser_authority: Pubkey::new_from_array([16u8; 32]),
            }),
        ),
        json!({"admin": "address:13", "creator_authority": "address:14", "resolver_authority": "address:15", "pauser_authority": "address:16"}),
    );
    push(
        &mut v,
        "type",
        "Settled",
        2,
        body(
            &(flashpoint_market::events::Settled {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                kind: flashpoint_market::events::SettlementKind::Refund,
                authority: Pubkey::new_from_array([15u8; 32]),
                destination: Pubkey::new_from_array([16u8; 32]),
                winnings: 9007199254740996u64,
                cashback: 9007199254740997u64,
                refund: 9007199254740998u64,
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "kind": "Refund", "authority": "address:15", "destination": "address:16", "winnings": "9007199254740996", "cashback": "9007199254740997", "refund": "9007199254740998"}),
    );
    push(
        &mut v,
        "type",
        "SettlementKind",
        2,
        body(&(flashpoint_market::events::SettlementKind::Refund)),
        json!("Refund"),
    );
    push(
        &mut v,
        "type",
        "TreasuryWithdrawn",
        2,
        body(
            &(flashpoint_market::events::TreasuryWithdrawn {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                destination: Pubkey::new_from_array([14u8; 32]),
                amount: 9007199254740996u64,
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "destination": "address:14", "amount": "9007199254740996"}),
    );
    push(
        &mut v,
        "type",
        "Voided",
        2,
        body(
            &(flashpoint_market::events::Voided {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                reason: 8u8,
                resolution_ref: [
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8,
                ],
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "reason": 8, "resolution_ref": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}}),
    );
    // FP-064 rule-1 units, appended so the earlier corpus stays a byte-identical prefix.
    push(
        &mut v,
        "instruction",
        "bonus_batch",
        0,
        (flashpoint_market::instruction::BonusBatch {
            lam: 0u128,
            expected_count: 0u64,
            records: vec![],
        })
        .data(),
        json!({"lam": "0", "expected_count": "0", "records": []}),
    );
    push(
        &mut v,
        "instruction",
        "bonus_fallback",
        0,
        (flashpoint_market::instruction::BonusFallback {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "close_bonus_pass",
        0,
        (flashpoint_market::instruction::CloseBonusPass {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "close_claim_cursor",
        0,
        (flashpoint_market::instruction::CloseClaimCursor {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "enable_late_bonus",
        0,
        (flashpoint_market::instruction::EnableLateBonus {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "feed_claim_cursor",
        0,
        (flashpoint_market::instruction::FeedClaimCursor {
            expected_count: 0u32,
            records: vec![],
        })
        .data(),
        json!({"expected_count": 0, "records": []}),
    );
    push(
        &mut v,
        "instruction",
        "settle_bonus",
        0,
        (flashpoint_market::instruction::SettleBonus { records: vec![] }).data(),
        json!({"records": []}),
    );
    push(
        &mut v,
        "instruction",
        "settle_bonus_valve",
        0,
        (flashpoint_market::instruction::SettleBonusValve {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "account",
        "BonusPass",
        0,
        account(
            &(flashpoint_market::state::BonusPass {
                version: 0u8,
                bump: 0u8,
                market: Pubkey::new_from_array([13u8; 32]),
                cranker: Pubkey::new_from_array([14u8; 32]),
                lam: 0u128,
                chain: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                count: 0u64,
                profit: 0u128,
                need: 0u128,
                give: 0u128,
                give_hi: 0u128,
                give_max: 0u128,
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "market": "address:13", "cranker": "address:14", "lam": "0", "chain": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "count": "0", "profit": "0", "need": "0", "give": "0", "give_hi": "0", "give_max": "0", "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "account",
        "ClaimCursor",
        0,
        account(
            &(flashpoint_market::state::ClaimCursor {
                version: 0u8,
                bump: 0u8,
                position: Pubkey::new_from_array([13u8; 32]),
                authority: Pubkey::new_from_array([14u8; 32]),
                chain: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                count: 0u32,
                adjustment: 0i128,
                winning_shares: 0u128,
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "position": "address:13", "authority": "address:14", "chain": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "count": 0, "adjustment": "0", "winning_shares": "0", "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "event",
        "BonusBatchApplied",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::BonusBatchApplied {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    pass: Pubkey::new_from_array([16u8; 32]),
                    cranker: Pubkey::new_from_array([17u8; 32]),
                    lam: 0u128,
                    count: 0u64,
                    finalized: false,
                    tau: 0u128,
                    k: 0u128,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "pass": "address:16", "cranker": "address:17", "lam": "0", "count": "0", "finalized": false, "tau": "0", "k": "0"}),
    );
    push(
        &mut v,
        "event",
        "BonusFallback",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::BonusFallback {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}}),
    );
    push(
        &mut v,
        "event",
        "BonusPassClosed",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::BonusPassClosed {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    pass: Pubkey::new_from_array([16u8; 32]),
                    cranker: Pubkey::new_from_array([17u8; 32]),
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "pass": "address:16", "cranker": "address:17"}),
    );
    push(
        &mut v,
        "event",
        "ClaimCursorClosed",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ClaimCursorClosed {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    cursor: Pubkey::new_from_array([16u8; 32]),
                    authority: Pubkey::new_from_array([17u8; 32]),
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "cursor": "address:16", "authority": "address:17"}),
    );
    push(
        &mut v,
        "event",
        "ClaimCursorFed",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ClaimCursorFed {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    cursor: Pubkey::new_from_array([16u8; 32]),
                    authority: Pubkey::new_from_array([17u8; 32]),
                    count: 0u32,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "cursor": "address:16", "authority": "address:17", "count": 0}),
    );
    push(
        &mut v,
        "event",
        "LateBonusEnabled",
        0,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::LateBonusEnabled {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 0u8,
                        market: Pubkey::new_from_array([12u8; 32]),
                        event_seq: 0u64,
                        slot: 0u64,
                        unix_ts: 0i64,
                    },
                    rule: 0u8,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "rule": 0}),
    );
    push(
        &mut v,
        "type",
        "BonusBatchApplied",
        0,
        body(
            &(flashpoint_market::events::BonusBatchApplied {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                pass: Pubkey::new_from_array([16u8; 32]),
                cranker: Pubkey::new_from_array([17u8; 32]),
                lam: 0u128,
                count: 0u64,
                finalized: false,
                tau: 0u128,
                k: 0u128,
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "pass": "address:16", "cranker": "address:17", "lam": "0", "count": "0", "finalized": false, "tau": "0", "k": "0"}),
    );
    push(
        &mut v,
        "type",
        "BonusFallback",
        0,
        body(
            &(flashpoint_market::events::BonusFallback {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}}),
    );
    push(
        &mut v,
        "type",
        "BonusPass",
        0,
        body(
            &(flashpoint_market::state::BonusPass {
                version: 0u8,
                bump: 0u8,
                market: Pubkey::new_from_array([13u8; 32]),
                cranker: Pubkey::new_from_array([14u8; 32]),
                lam: 0u128,
                chain: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                count: 0u64,
                profit: 0u128,
                need: 0u128,
                give: 0u128,
                give_hi: 0u128,
                give_max: 0u128,
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "market": "address:13", "cranker": "address:14", "lam": "0", "chain": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "count": "0", "profit": "0", "need": "0", "give": "0", "give_hi": "0", "give_max": "0", "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "type",
        "BonusPassClosed",
        0,
        body(
            &(flashpoint_market::events::BonusPassClosed {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                pass: Pubkey::new_from_array([16u8; 32]),
                cranker: Pubkey::new_from_array([17u8; 32]),
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "pass": "address:16", "cranker": "address:17"}),
    );
    push(
        &mut v,
        "type",
        "BuyRecord",
        0,
        body(
            &(flashpoint_market::bonus::BuyRecord {
                outcome: 0u8,
                since: 0u32,
                shares: 0u128,
                gross: 0u64,
            }),
        ),
        json!({"outcome": 0, "since": 0, "shares": "0", "gross": "0"}),
    );
    push(
        &mut v,
        "type",
        "ClaimCursor",
        0,
        body(
            &(flashpoint_market::state::ClaimCursor {
                version: 0u8,
                bump: 0u8,
                position: Pubkey::new_from_array([13u8; 32]),
                authority: Pubkey::new_from_array([14u8; 32]),
                chain: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
                count: 0u32,
                adjustment: 0i128,
                winning_shares: 0u128,
                _reserved: [
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                    0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
                ],
            }),
        ),
        json!({"version": 0, "bump": 0, "position": "address:13", "authority": "address:14", "chain": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}, "count": 0, "adjustment": "0", "winning_shares": "0", "_reserved": {"$bytes": "0000000000000000000000000000000000000000000000000000000000000000"}}),
    );
    push(
        &mut v,
        "type",
        "ClaimCursorClosed",
        0,
        body(
            &(flashpoint_market::events::ClaimCursorClosed {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                cursor: Pubkey::new_from_array([16u8; 32]),
                authority: Pubkey::new_from_array([17u8; 32]),
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "cursor": "address:16", "authority": "address:17"}),
    );
    push(
        &mut v,
        "type",
        "ClaimCursorFed",
        0,
        body(
            &(flashpoint_market::events::ClaimCursorFed {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                cursor: Pubkey::new_from_array([16u8; 32]),
                authority: Pubkey::new_from_array([17u8; 32]),
                count: 0u32,
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "cursor": "address:16", "authority": "address:17", "count": 0}),
    );
    push(
        &mut v,
        "type",
        "LateBonusEnabled",
        0,
        body(
            &(flashpoint_market::events::LateBonusEnabled {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 0u8,
                    market: Pubkey::new_from_array([12u8; 32]),
                    event_seq: 0u64,
                    slot: 0u64,
                    unix_ts: 0i64,
                },
                rule: 0u8,
            }),
        ),
        json!({"envelope": {"schema_version": 0, "market": "address:12", "event_seq": "0", "slot": "0", "unix_ts": "0"}, "rule": 0}),
    );
    push(
        &mut v,
        "instruction",
        "bonus_batch",
        1,
        (flashpoint_market::instruction::BonusBatch {
            lam: 340282366920938463463374607431768211455u128,
            expected_count: 18446744073709551615u64,
            records: vec![flashpoint_market::bonus::BuyRecord {
                outcome: 255u8,
                since: 4294967295u32,
                shares: 340282366920938463463374607431768211455u128,
                gross: 18446744073709551615u64,
            }],
        })
        .data(),
        json!({"lam": "340282366920938463463374607431768211455", "expected_count": "18446744073709551615", "records": [{"outcome": 255, "since": 4294967295u32, "shares": "340282366920938463463374607431768211455", "gross": "18446744073709551615"}]}),
    );
    push(
        &mut v,
        "instruction",
        "bonus_fallback",
        1,
        (flashpoint_market::instruction::BonusFallback {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "close_bonus_pass",
        1,
        (flashpoint_market::instruction::CloseBonusPass {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "close_claim_cursor",
        1,
        (flashpoint_market::instruction::CloseClaimCursor {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "enable_late_bonus",
        1,
        (flashpoint_market::instruction::EnableLateBonus {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "feed_claim_cursor",
        1,
        (flashpoint_market::instruction::FeedClaimCursor {
            expected_count: 4294967295u32,
            records: vec![flashpoint_market::bonus::BuyRecord {
                outcome: 255u8,
                since: 4294967295u32,
                shares: 340282366920938463463374607431768211455u128,
                gross: 18446744073709551615u64,
            }],
        })
        .data(),
        json!({"expected_count": 4294967295u32, "records": [{"outcome": 255, "since": 4294967295u32, "shares": "340282366920938463463374607431768211455", "gross": "18446744073709551615"}]}),
    );
    push(
        &mut v,
        "instruction",
        "settle_bonus",
        1,
        (flashpoint_market::instruction::SettleBonus {
            records: vec![flashpoint_market::bonus::BuyRecord {
                outcome: 255u8,
                since: 4294967295u32,
                shares: 340282366920938463463374607431768211455u128,
                gross: 18446744073709551615u64,
            }],
        })
        .data(),
        json!({"records": [{"outcome": 255, "since": 4294967295u32, "shares": "340282366920938463463374607431768211455", "gross": "18446744073709551615"}]}),
    );
    push(
        &mut v,
        "instruction",
        "settle_bonus_valve",
        1,
        (flashpoint_market::instruction::SettleBonusValve {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "account",
        "BonusPass",
        1,
        account(
            &(flashpoint_market::state::BonusPass {
                version: 255u8,
                bump: 255u8,
                market: Pubkey::new_from_array([14u8; 32]),
                cranker: Pubkey::new_from_array([15u8; 32]),
                lam: 340282366920938463463374607431768211455u128,
                chain: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                count: 18446744073709551615u64,
                profit: 340282366920938463463374607431768211455u128,
                need: 340282366920938463463374607431768211455u128,
                give: 340282366920938463463374607431768211455u128,
                give_hi: 340282366920938463463374607431768211455u128,
                give_max: 340282366920938463463374607431768211455u128,
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "market": "address:14", "cranker": "address:15", "lam": "340282366920938463463374607431768211455", "chain": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "count": "18446744073709551615", "profit": "340282366920938463463374607431768211455", "need": "340282366920938463463374607431768211455", "give": "340282366920938463463374607431768211455", "give_hi": "340282366920938463463374607431768211455", "give_max": "340282366920938463463374607431768211455", "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "account",
        "ClaimCursor",
        1,
        account(
            &(flashpoint_market::state::ClaimCursor {
                version: 255u8,
                bump: 255u8,
                position: Pubkey::new_from_array([14u8; 32]),
                authority: Pubkey::new_from_array([15u8; 32]),
                chain: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                count: 4294967295u32,
                adjustment: -170141183460469231731687303715884105728i128,
                winning_shares: 340282366920938463463374607431768211455u128,
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "position": "address:14", "authority": "address:15", "chain": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "count": 4294967295u32, "adjustment": "-170141183460469231731687303715884105728", "winning_shares": "340282366920938463463374607431768211455", "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "event",
        "BonusBatchApplied",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::BonusBatchApplied {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    pass: Pubkey::new_from_array([17u8; 32]),
                    cranker: Pubkey::new_from_array([18u8; 32]),
                    lam: 340282366920938463463374607431768211455u128,
                    count: 18446744073709551615u64,
                    finalized: true,
                    tau: 340282366920938463463374607431768211455u128,
                    k: 340282366920938463463374607431768211455u128,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "pass": "address:17", "cranker": "address:18", "lam": "340282366920938463463374607431768211455", "count": "18446744073709551615", "finalized": true, "tau": "340282366920938463463374607431768211455", "k": "340282366920938463463374607431768211455"}),
    );
    push(
        &mut v,
        "event",
        "BonusFallback",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::BonusFallback {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}}),
    );
    push(
        &mut v,
        "event",
        "BonusPassClosed",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::BonusPassClosed {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    pass: Pubkey::new_from_array([17u8; 32]),
                    cranker: Pubkey::new_from_array([18u8; 32]),
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "pass": "address:17", "cranker": "address:18"}),
    );
    push(
        &mut v,
        "event",
        "ClaimCursorClosed",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ClaimCursorClosed {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    cursor: Pubkey::new_from_array([17u8; 32]),
                    authority: Pubkey::new_from_array([18u8; 32]),
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "cursor": "address:17", "authority": "address:18"}),
    );
    push(
        &mut v,
        "event",
        "ClaimCursorFed",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ClaimCursorFed {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    cursor: Pubkey::new_from_array([17u8; 32]),
                    authority: Pubkey::new_from_array([18u8; 32]),
                    count: 4294967295u32,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "cursor": "address:17", "authority": "address:18", "count": 4294967295u32}),
    );
    push(
        &mut v,
        "event",
        "LateBonusEnabled",
        1,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::LateBonusEnabled {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 255u8,
                        market: Pubkey::new_from_array([13u8; 32]),
                        event_seq: 18446744073709551615u64,
                        slot: 18446744073709551615u64,
                        unix_ts: -9223372036854775808i64,
                    },
                    rule: 255u8,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "rule": 255}),
    );
    push(
        &mut v,
        "type",
        "BonusBatchApplied",
        1,
        body(
            &(flashpoint_market::events::BonusBatchApplied {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                pass: Pubkey::new_from_array([17u8; 32]),
                cranker: Pubkey::new_from_array([18u8; 32]),
                lam: 340282366920938463463374607431768211455u128,
                count: 18446744073709551615u64,
                finalized: true,
                tau: 340282366920938463463374607431768211455u128,
                k: 340282366920938463463374607431768211455u128,
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "pass": "address:17", "cranker": "address:18", "lam": "340282366920938463463374607431768211455", "count": "18446744073709551615", "finalized": true, "tau": "340282366920938463463374607431768211455", "k": "340282366920938463463374607431768211455"}),
    );
    push(
        &mut v,
        "type",
        "BonusFallback",
        1,
        body(
            &(flashpoint_market::events::BonusFallback {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}}),
    );
    push(
        &mut v,
        "type",
        "BonusPass",
        1,
        body(
            &(flashpoint_market::state::BonusPass {
                version: 255u8,
                bump: 255u8,
                market: Pubkey::new_from_array([14u8; 32]),
                cranker: Pubkey::new_from_array([15u8; 32]),
                lam: 340282366920938463463374607431768211455u128,
                chain: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                count: 18446744073709551615u64,
                profit: 340282366920938463463374607431768211455u128,
                need: 340282366920938463463374607431768211455u128,
                give: 340282366920938463463374607431768211455u128,
                give_hi: 340282366920938463463374607431768211455u128,
                give_max: 340282366920938463463374607431768211455u128,
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "market": "address:14", "cranker": "address:15", "lam": "340282366920938463463374607431768211455", "chain": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "count": "18446744073709551615", "profit": "340282366920938463463374607431768211455", "need": "340282366920938463463374607431768211455", "give": "340282366920938463463374607431768211455", "give_hi": "340282366920938463463374607431768211455", "give_max": "340282366920938463463374607431768211455", "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "type",
        "BonusPassClosed",
        1,
        body(
            &(flashpoint_market::events::BonusPassClosed {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                pass: Pubkey::new_from_array([17u8; 32]),
                cranker: Pubkey::new_from_array([18u8; 32]),
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "pass": "address:17", "cranker": "address:18"}),
    );
    push(
        &mut v,
        "type",
        "BuyRecord",
        1,
        body(
            &(flashpoint_market::bonus::BuyRecord {
                outcome: 255u8,
                since: 4294967295u32,
                shares: 340282366920938463463374607431768211455u128,
                gross: 18446744073709551615u64,
            }),
        ),
        json!({"outcome": 255, "since": 4294967295u32, "shares": "340282366920938463463374607431768211455", "gross": "18446744073709551615"}),
    );
    push(
        &mut v,
        "type",
        "ClaimCursor",
        1,
        body(
            &(flashpoint_market::state::ClaimCursor {
                version: 255u8,
                bump: 255u8,
                position: Pubkey::new_from_array([14u8; 32]),
                authority: Pubkey::new_from_array([15u8; 32]),
                chain: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
                count: 4294967295u32,
                adjustment: -170141183460469231731687303715884105728i128,
                winning_shares: 340282366920938463463374607431768211455u128,
                _reserved: [
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                    255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8, 255u8,
                ],
            }),
        ),
        json!({"version": 255, "bump": 255, "position": "address:14", "authority": "address:15", "chain": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}, "count": 4294967295u32, "adjustment": "-170141183460469231731687303715884105728", "winning_shares": "340282366920938463463374607431768211455", "_reserved": {"$bytes": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}}),
    );
    push(
        &mut v,
        "type",
        "ClaimCursorClosed",
        1,
        body(
            &(flashpoint_market::events::ClaimCursorClosed {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                cursor: Pubkey::new_from_array([17u8; 32]),
                authority: Pubkey::new_from_array([18u8; 32]),
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "cursor": "address:17", "authority": "address:18"}),
    );
    push(
        &mut v,
        "type",
        "ClaimCursorFed",
        1,
        body(
            &(flashpoint_market::events::ClaimCursorFed {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                cursor: Pubkey::new_from_array([17u8; 32]),
                authority: Pubkey::new_from_array([18u8; 32]),
                count: 4294967295u32,
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "cursor": "address:17", "authority": "address:18", "count": 4294967295u32}),
    );
    push(
        &mut v,
        "type",
        "LateBonusEnabled",
        1,
        body(
            &(flashpoint_market::events::LateBonusEnabled {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 255u8,
                    market: Pubkey::new_from_array([13u8; 32]),
                    event_seq: 18446744073709551615u64,
                    slot: 18446744073709551615u64,
                    unix_ts: -9223372036854775808i64,
                },
                rule: 255u8,
            }),
        ),
        json!({"envelope": {"schema_version": 255, "market": "address:13", "event_seq": "18446744073709551615", "slot": "18446744073709551615", "unix_ts": "-9223372036854775808"}, "rule": 255}),
    );
    push(
        &mut v,
        "instruction",
        "bonus_batch",
        2,
        (flashpoint_market::instruction::BonusBatch {
            lam: 9007199254740993u128,
            expected_count: 9007199254740994u64,
            records: vec![
                flashpoint_market::bonus::BuyRecord {
                    outcome: 9u8,
                    since: 10u32,
                    shares: 9007199254740995u128,
                    gross: 9007199254740996u64,
                },
                flashpoint_market::bonus::BuyRecord {
                    outcome: 8u8,
                    since: 9u32,
                    shares: 9007199254740997u128,
                    gross: 9007199254740998u64,
                },
            ],
        })
        .data(),
        json!({"lam": "9007199254740993", "expected_count": "9007199254740994", "records": [{"outcome": 9, "since": 10, "shares": "9007199254740995", "gross": "9007199254740996"}, {"outcome": 8, "since": 9, "shares": "9007199254740997", "gross": "9007199254740998"}]}),
    );
    push(
        &mut v,
        "instruction",
        "bonus_fallback",
        2,
        (flashpoint_market::instruction::BonusFallback {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "close_bonus_pass",
        2,
        (flashpoint_market::instruction::CloseBonusPass {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "close_claim_cursor",
        2,
        (flashpoint_market::instruction::CloseClaimCursor {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "enable_late_bonus",
        2,
        (flashpoint_market::instruction::EnableLateBonus {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "instruction",
        "feed_claim_cursor",
        2,
        (flashpoint_market::instruction::FeedClaimCursor {
            expected_count: 7u32,
            records: vec![
                flashpoint_market::bonus::BuyRecord {
                    outcome: 8u8,
                    since: 9u32,
                    shares: 9007199254740993u128,
                    gross: 9007199254740994u64,
                },
                flashpoint_market::bonus::BuyRecord {
                    outcome: 7u8,
                    since: 8u32,
                    shares: 9007199254740995u128,
                    gross: 9007199254740996u64,
                },
            ],
        })
        .data(),
        json!({"expected_count": 7, "records": [{"outcome": 8, "since": 9, "shares": "9007199254740993", "gross": "9007199254740994"}, {"outcome": 7, "since": 8, "shares": "9007199254740995", "gross": "9007199254740996"}]}),
    );
    push(
        &mut v,
        "instruction",
        "settle_bonus",
        2,
        (flashpoint_market::instruction::SettleBonus {
            records: vec![
                flashpoint_market::bonus::BuyRecord {
                    outcome: 7u8,
                    since: 8u32,
                    shares: 9007199254740993u128,
                    gross: 9007199254740994u64,
                },
                flashpoint_market::bonus::BuyRecord {
                    outcome: 11u8,
                    since: 7u32,
                    shares: 9007199254740995u128,
                    gross: 9007199254740996u64,
                },
            ],
        })
        .data(),
        json!({"records": [{"outcome": 7, "since": 8, "shares": "9007199254740993", "gross": "9007199254740994"}, {"outcome": 11, "since": 7, "shares": "9007199254740995", "gross": "9007199254740996"}]}),
    );
    push(
        &mut v,
        "instruction",
        "settle_bonus_valve",
        2,
        (flashpoint_market::instruction::SettleBonusValve {}).data(),
        json!({}),
    );
    push(
        &mut v,
        "account",
        "BonusPass",
        2,
        account(
            &(flashpoint_market::state::BonusPass {
                version: 7u8,
                bump: 8u8,
                market: Pubkey::new_from_array([15u8; 32]),
                cranker: Pubkey::new_from_array([16u8; 32]),
                lam: 9007199254740993u128,
                chain: [
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8,
                ],
                count: 9007199254740994u64,
                profit: 9007199254740995u128,
                need: 9007199254740996u128,
                give: 9007199254740997u128,
                give_hi: 9007199254740998u128,
                give_max: 9007199254740999u128,
                _reserved: [
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "market": "address:15", "cranker": "address:16", "lam": "9007199254740993", "chain": {"$bytes": "0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708"}, "count": "9007199254740994", "profit": "9007199254740995", "need": "9007199254740996", "give": "9007199254740997", "give_hi": "9007199254740998", "give_max": "9007199254740999", "_reserved": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}}),
    );
    push(
        &mut v,
        "account",
        "ClaimCursor",
        2,
        account(
            &(flashpoint_market::state::ClaimCursor {
                version: 7u8,
                bump: 8u8,
                position: Pubkey::new_from_array([15u8; 32]),
                authority: Pubkey::new_from_array([16u8; 32]),
                chain: [
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8,
                ],
                count: 7u32,
                adjustment: 9007199254740993i128,
                winning_shares: 9007199254740994u128,
                _reserved: [
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "position": "address:15", "authority": "address:16", "chain": {"$bytes": "0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b07"}, "count": 7, "adjustment": "9007199254740993", "winning_shares": "9007199254740994", "_reserved": {"$bytes": "0a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b"}}),
    );
    push(
        &mut v,
        "event",
        "BonusBatchApplied",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::BonusBatchApplied {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    pass: Pubkey::new_from_array([18u8; 32]),
                    cranker: Pubkey::new_from_array([19u8; 32]),
                    lam: 9007199254740996u128,
                    count: 9007199254740997u64,
                    finalized: true,
                    tau: 9007199254740998u128,
                    k: 9007199254740999u128,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "pass": "address:18", "cranker": "address:19", "lam": "9007199254740996", "count": "9007199254740997", "finalized": true, "tau": "9007199254740998", "k": "9007199254740999"}),
    );
    push(
        &mut v,
        "event",
        "BonusFallback",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::BonusFallback {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}}),
    );
    push(
        &mut v,
        "event",
        "BonusPassClosed",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::BonusPassClosed {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    pass: Pubkey::new_from_array([18u8; 32]),
                    cranker: Pubkey::new_from_array([19u8; 32]),
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "pass": "address:18", "cranker": "address:19"}),
    );
    push(
        &mut v,
        "event",
        "ClaimCursorClosed",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ClaimCursorClosed {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    cursor: Pubkey::new_from_array([18u8; 32]),
                    authority: Pubkey::new_from_array([19u8; 32]),
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "cursor": "address:18", "authority": "address:19"}),
    );
    push(
        &mut v,
        "event",
        "ClaimCursorFed",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::ClaimCursorFed {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    cursor: Pubkey::new_from_array([18u8; 32]),
                    authority: Pubkey::new_from_array([19u8; 32]),
                    count: 9u32,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "cursor": "address:18", "authority": "address:19", "count": 9}),
    );
    push(
        &mut v,
        "event",
        "LateBonusEnabled",
        2,
        [
            EVENT_IX_TAG_LE,
            Event::data(
                &(flashpoint_market::events::LateBonusEnabled {
                    envelope: flashpoint_market::events::MarketEnvelope {
                        schema_version: 7u8,
                        market: Pubkey::new_from_array([14u8; 32]),
                        event_seq: 9007199254740993u64,
                        slot: 9007199254740994u64,
                        unix_ts: 9007199254740995i64,
                    },
                    rule: 7u8,
                }),
            )
            .as_slice(),
        ]
        .concat(),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "rule": 7}),
    );
    push(
        &mut v,
        "type",
        "BonusBatchApplied",
        2,
        body(
            &(flashpoint_market::events::BonusBatchApplied {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                pass: Pubkey::new_from_array([18u8; 32]),
                cranker: Pubkey::new_from_array([19u8; 32]),
                lam: 9007199254740996u128,
                count: 9007199254740997u64,
                finalized: true,
                tau: 9007199254740998u128,
                k: 9007199254740999u128,
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "pass": "address:18", "cranker": "address:19", "lam": "9007199254740996", "count": "9007199254740997", "finalized": true, "tau": "9007199254740998", "k": "9007199254740999"}),
    );
    push(
        &mut v,
        "type",
        "BonusFallback",
        2,
        body(
            &(flashpoint_market::events::BonusFallback {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}}),
    );
    push(
        &mut v,
        "type",
        "BonusPass",
        2,
        body(
            &(flashpoint_market::state::BonusPass {
                version: 7u8,
                bump: 8u8,
                market: Pubkey::new_from_array([15u8; 32]),
                cranker: Pubkey::new_from_array([16u8; 32]),
                lam: 9007199254740993u128,
                chain: [
                    7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8,
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8,
                ],
                count: 9007199254740994u64,
                profit: 9007199254740995u128,
                need: 9007199254740996u128,
                give: 9007199254740997u128,
                give_hi: 9007199254740998u128,
                give_max: 9007199254740999u128,
                _reserved: [
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8,
                    7u8, 8u8, 9u8, 10u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "market": "address:15", "cranker": "address:16", "lam": "9007199254740993", "chain": {"$bytes": "0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708"}, "count": "9007199254740994", "profit": "9007199254740995", "need": "9007199254740996", "give": "9007199254740997", "give_hi": "9007199254740998", "give_max": "9007199254740999", "_reserved": {"$bytes": "090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a"}}),
    );
    push(
        &mut v,
        "type",
        "BonusPassClosed",
        2,
        body(
            &(flashpoint_market::events::BonusPassClosed {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                pass: Pubkey::new_from_array([18u8; 32]),
                cranker: Pubkey::new_from_array([19u8; 32]),
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "pass": "address:18", "cranker": "address:19"}),
    );
    push(
        &mut v,
        "type",
        "BuyRecord",
        2,
        body(
            &(flashpoint_market::bonus::BuyRecord {
                outcome: 7u8,
                since: 8u32,
                shares: 9007199254740993u128,
                gross: 9007199254740994u64,
            }),
        ),
        json!({"outcome": 7, "since": 8, "shares": "9007199254740993", "gross": "9007199254740994"}),
    );
    push(
        &mut v,
        "type",
        "ClaimCursor",
        2,
        body(
            &(flashpoint_market::state::ClaimCursor {
                version: 7u8,
                bump: 8u8,
                position: Pubkey::new_from_array([15u8; 32]),
                authority: Pubkey::new_from_array([16u8; 32]),
                chain: [
                    11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8,
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8,
                ],
                count: 7u32,
                adjustment: 9007199254740993i128,
                winning_shares: 9007199254740994u128,
                _reserved: [
                    10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8,
                    9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8, 8u8, 9u8, 10u8, 11u8, 7u8,
                    8u8, 9u8, 10u8, 11u8,
                ],
            }),
        ),
        json!({"version": 7, "bump": 8, "position": "address:15", "authority": "address:16", "chain": {"$bytes": "0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b07"}, "count": 7, "adjustment": "9007199254740993", "winning_shares": "9007199254740994", "_reserved": {"$bytes": "0a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b0708090a0b"}}),
    );
    push(
        &mut v,
        "type",
        "ClaimCursorClosed",
        2,
        body(
            &(flashpoint_market::events::ClaimCursorClosed {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                cursor: Pubkey::new_from_array([18u8; 32]),
                authority: Pubkey::new_from_array([19u8; 32]),
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "cursor": "address:18", "authority": "address:19"}),
    );
    push(
        &mut v,
        "type",
        "ClaimCursorFed",
        2,
        body(
            &(flashpoint_market::events::ClaimCursorFed {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                cursor: Pubkey::new_from_array([18u8; 32]),
                authority: Pubkey::new_from_array([19u8; 32]),
                count: 9u32,
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "cursor": "address:18", "authority": "address:19", "count": 9}),
    );
    push(
        &mut v,
        "type",
        "LateBonusEnabled",
        2,
        body(
            &(flashpoint_market::events::LateBonusEnabled {
                envelope: flashpoint_market::events::MarketEnvelope {
                    schema_version: 7u8,
                    market: Pubkey::new_from_array([14u8; 32]),
                    event_seq: 9007199254740993u64,
                    slot: 9007199254740994u64,
                    unix_ts: 9007199254740995i64,
                },
                rule: 7u8,
            }),
        ),
        json!({"envelope": {"schema_version": 7, "market": "address:14", "event_seq": "9007199254740993", "slot": "9007199254740994", "unix_ts": "9007199254740995"}, "rule": 7}),
    );
    json!({"schema":"flashpoint.abi-vectors/v1","evidence_class":"simulated","idl_sha256":hex(&Sha256::digest(include_bytes!("../../../idl/market.json"))),"cpi_tag_hex":hex(EVENT_IX_TAG_LE),"inventory":{"instructions":26,"accounts":8,"events":18,"types":34},"vectors":v,"account_meta_vectors":account_meta_vectors()})
}
// inventory: positive
#[test]
fn all_abi_units_match_rust_vectors() {
    let actual = vectors();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../clients/ts/tests/fixtures/abi-vectors.json");
    if std::env::var("FP003_WRITE_VECTORS").as_deref() == Ok("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string_pretty(&actual).unwrap() + "\n").unwrap();
    }
    let stored: Value = serde_json::from_slice(
        &std::fs::read(path).expect("public ABI fixture must be generated explicitly before gate"),
    )
    .unwrap();
    assert!(
        stored == actual,
        "changed Rust bytes or input corpus cannot silently drift"
    );
    let idl: Value = serde_json::from_slice(include_bytes!("../../../idl/market.json")).unwrap();
    for (category, key, count) in [
        ("instruction", "instructions", 26),
        ("account", "accounts", 8),
        ("event", "events", 18),
        ("type", "types", 34),
    ] {
        assert_eq!(idl[key].as_array().unwrap().len(), count);
        for item in idl[key].as_array().unwrap() {
            let name = item["name"].as_str().unwrap();
            assert_eq!(
                actual["vectors"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|v| v["category"] == category && v["name"] == name)
                    .count(),
                3,
                "missing category/name case"
            );
        }
    }
}
