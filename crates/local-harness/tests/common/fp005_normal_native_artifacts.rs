//! Bounded public DATA from one actual held NORMAL pair. No completion,
//! financial permission, source admission or signing capability is issued here.
use super::*;
use base64::{engine::general_purpose::STANDARD,Engine};
use completed_report::{FrozenNumericCase,RootExpected};
use flashpoint_keeper::{local_run::{ClosedOwnedRun,OwnedOriginalUserAccounts},
    rpc::{AccountSnapshot,NativeOriginalAccountExchange}};
use market_client::templates::FullTermsV1;
use solana_message::Message;
use std::collections::{BTreeMap,BTreeSet};
#[path="fp005_sbf_numeric.rs"] mod arithmetic_owner;
#[path="fp005_sbf_family_mechanisms.rs"] mod mechanism_owner;
const FROZEN: &[u8] = include_bytes!("../../../../research/fp005/acceptance-cases.json");
const FROZEN_SHA: &str = "6672877fefc14437586e3a6e8ae1aceb5cca6b647f6b1fb116423a6e1480e227";

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Refusal { Binding,Expectation,Native,MarketNotOpen,MissingMarket,Packet,
    Receipt,Conservation,Index,Limit,Order,MissingTenthBrowserBuy,IncompleteFamilies }
pub(super) fn finalized_receipt_slot(value:&Value)->Result<u64,Refusal>{
    if !value.get("meta").and_then(|meta|meta.get("err")).is_some_and(Value::is_null){return Err(Refusal::Receipt);}
    value["slot"].as_u64().ok_or(Refusal::Receipt)
}
// Selection is within the complete retained census, never a one-market assumption.
fn selected_hero_terms(terms:&[Vec<u8>],fixture:u64)->Result<&[u8],Refusal>{
    let mut selected=None;
    for raw in terms {
        let term=FullTermsV1::decode(raw).map_err(|_|Refusal::MissingMarket)?;
        if term.fixture_id!=fixture || term.source_id!=7{return Err(Refusal::Binding);}
        if term.question.predicate==0 && term.question.side==2 && term.question.period==2
            && term.original_action_id==100 && term.opening_seq==6 && term.opening_clock==3_300_000 {
            if selected.is_some(){return Err(Refusal::MissingMarket);}selected=Some(raw.as_slice());
        }
    }
    selected.ok_or(Refusal::MissingMarket)
}

#[derive(Clone)]
struct FrozenRow {pin:FrozenNumericCase,value:Value}
fn frozen_rows()->Result<Vec<FrozenRow>,Refusal>{
    if hex(&sha(FROZEN))!=FROZEN_SHA{return Err(Refusal::Expectation);}
    let value:Value=serde_json::from_slice(FROZEN).map_err(|_|Refusal::Expectation)?;
    let rows=value["numeric_expectations"]["rows"].as_array().ok_or(Refusal::Expectation)?;
    if rows.len()!=16{return Err(Refusal::Expectation);}
    rows.iter().map(|row|{
        let id=row["id"].as_str().ok_or(Refusal::Expectation)?;
        if row["expected_class"]!="arithmetic_mechanism" {return Err(Refusal::Expectation);}
        let input_sha256=match row["frozen_input_expectation_sha256"].as_str(){
            Some(pin)=>pin.to_owned(),None=>hex(&sha(&serde_json::to_vec(&json!({
                "id":id,"input":row["input"],"expected":row["expected"]})).map_err(|_|Refusal::Expectation)?))};
        Ok(FrozenRow{pin:FrozenNumericCase{id:id.into(),class:"arithmetic_mechanism".into(),input_sha256},value:row.clone()})
    }).collect()
}

#[cfg(test)]
mod native_collector_controls {
    use super::*;
    #[test] fn browser_receipt_requires_finalized_success_shape(){
        assert_eq!(finalized_receipt_slot(&json!({"slot":107,"meta":{"err":null}})),Ok(107));
        assert_eq!(finalized_receipt_slot(&json!({"slot":107,"meta":{"err":{"InstructionError":[0,"Custom"]}}})),Err(Refusal::Receipt));
        assert_eq!(finalized_receipt_slot(&json!({"slot":107,"meta":{}})),Err(Refusal::Receipt));
        assert_eq!(finalized_receipt_slot(&json!({"slot":"107","meta":{"err":null}})),Err(Refusal::Receipt));
    }
    fn authentic_first_goal_terms() -> Vec<Vec<u8>> {
        use market_client::templates::QuestionSpecV1;
        [QuestionSpecV1::next_goal(2).unwrap(),QuestionSpecV1::equalizer(2,2).unwrap()]
            .into_iter().map(|q|FullTermsV1::new(7,1u64<<63,q,100,6,3_300_000,[1,0]).unwrap().canonical_bytes().unwrap().to_vec()).collect()
    }
    #[test]
    fn collector_selects_equalizer_without_discarding_other_census_terms() {
        let terms=authentic_first_goal_terms();let original=terms.clone();
        assert_eq!(selected_hero_terms(&terms,1u64<<63).unwrap(),terms[1]);
        assert_eq!(terms,original);
    }
    #[test]
    fn collector_refuses_duplicate_equalizer_and_wrong_fixture() {
        let mut terms=authentic_first_goal_terms();terms.push(terms[1].clone());
        assert_eq!(selected_hero_terms(&terms,1u64<<63).err(),Some(Refusal::MissingMarket));
        assert_eq!(selected_hero_terms(&authentic_first_goal_terms(),(1u64<<63)+1).err(),Some(Refusal::Binding));
    }
    #[test]
    fn collector_refuses_unix_rebased_football_opening_clock() {
        let mut terms=authentic_first_goal_terms();let mut equalizer=FullTermsV1::decode(&terms[1]).unwrap();
        equalizer.opening_clock+=1_790_000_000_000;terms[1]=equalizer.canonical_bytes().unwrap().to_vec();
        assert_eq!(selected_hero_terms(&terms,1u64<<63).err(),Some(Refusal::MissingMarket));
    }
    #[test]
    fn frozen_inputs_are_selected_before_any_native_observation() {
        let rows=frozen_rows().unwrap();assert_eq!(rows.len(),16);
        for row in &rows {assert_eq!(row.pin.class,"arithmetic_mechanism");assert_eq!(parse_digest(&row.pin.input_sha256).unwrap().len(),32);check_frozen_quote(row).unwrap();}
    }
    #[test]
    fn frozen_fee_substitution_refuses() {
        let mut row=frozen_rows().unwrap().remove(5);row.value["input"]["fee_micro"]=json!("0");
        assert_eq!(check_frozen_quote(&row).err(),Some(Refusal::Expectation));
    }
    #[test]
    fn frozen_quantity_substitution_refuses() {
        let mut row=frozen_rows().unwrap().remove(5);row.value["expected"]["quantity_q64"]=json!("1");
        assert_eq!(check_frozen_quote(&row).err(),Some(Refusal::Expectation));
    }
    #[test]
    fn direct20_cannot_replace_the_ten_leg100_tape() {
        let rows=frozen_rows().unwrap();let direct=&rows[5];let tape=&rows[6..];
        assert_eq!(number::<u64>(&direct.value["input"]["gross_micro"]).unwrap(),20_000_000);
        assert_eq!(tape.iter().map(|row|number::<u64>(&row.value["input"]["gross_micro"]).unwrap()).sum::<u64>(),100_000_000);
        for(index,row)in tape.iter().enumerate(){assert_eq!(number::<u64>(&row.value["input"]["total_micro"]).unwrap(),index as u64*9_800_000);}
    }
    #[test]
    fn original1000_row_keeps_arithmetic_class() {
        let row=frozen_rows().unwrap().remove(4);assert_eq!(row.pin.id,"fresh_gross_1000_usdc");
        assert_eq!(row.pin.class,"arithmetic_mechanism");assert_eq!(number::<u64>(&row.value["input"]["gross_micro"]).unwrap(),1_000_000_000);
    }
    #[test]
    fn public_digest_rejects_aliases_before_capture() {
        assert_eq!(parse_digest(&"AA".repeat(32)).err(),Some(Refusal::Binding));
        assert_eq!(parse_digest("0").err(),Some(Refusal::Binding));assert_eq!(parse_digest(&"00".repeat(32)).unwrap(),[0;32]);
    }
    #[test]
    #[ignore = "Root-only actual market SBF arithmetic mechanism control"]
    fn actual_sbf_original_five_keep_independent_frozen_quantities() {
        for(index,row)in frozen_rows().unwrap().into_iter().take(5).enumerate(){
            let input=numeric_input(&row).unwrap();let expected=check_frozen_quote(&row).unwrap();
            let gross=number(&row.value["input"]["gross_micro"]).unwrap();let mut vm=arithmetic_owner::ParityVm::new();
            vm.seed_input(input,gross,true);let mut intent=[0;16];intent[0]=0xAC;intent[1]=index as u8;
            let receipt=vm.buy(gross,intent,"fp005-arithmetic",&row.pin.id);assert!(receipt.compute_units_consumed>0);
            let post:state::Market=arithmetic_owner::read(&vm.svm,vm.market);
            assert_eq!(post.reserve_r,input.total_micro+input.net_micro);
            assert_eq!(post.outcomes[0].s,input.supply_q64+expected.quantity_q64);assert_eq!(post.outcomes[0].p,expected.price_q64);
            assert!(vm.last_original_packet.as_ref().is_some_and(|packet|!packet.is_empty()));
        }
    }
}
/// Call before ANY SBF observation to capture the immutable independent inputs.
/// This returns public source data only, not a numerical or run witness.
pub fn frozen_numeric_cases()->Result<Vec<FrozenNumericCase>,Refusal>{
    Ok(frozen_rows()?.into_iter().map(|row|row.pin).collect())
}
fn parse_digest(text:&str)->Result<[u8;32],Refusal>{
    if text.len()!=64 || !text.bytes().all(|byte|byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)){return Err(Refusal::Binding);}
    let mut out=[0u8;32];for(index,byte)in out.iter_mut().enumerate(){*byte=u8::from_str_radix(&text[index*2..index*2+2],16).map_err(|_|Refusal::Binding)?;}Ok(out)
}
fn number<T:std::str::FromStr>(value:&Value)->Result<T,Refusal>{
    value.as_str().ok_or(Refusal::Expectation)?.parse().map_err(|_|Refusal::Expectation)
}
fn numeric_input(row:&FrozenRow)->Result<curve_math::QuoteInput,Refusal>{
    let i=&row.value["input"];
    Ok(curve_math::QuoteInput{total_micro:number(&i["total_micro"])?,own_micro:number(&i["own_micro"])?,
        supply_q64:number(&i["supply_q64"])?,price_q64:number(&i["price_q64"])?,
        alpha_q64:number(&i["alpha_q64"])?,net_micro:number(&i["net_micro"])?})
}
fn check_frozen_quote(row:&FrozenRow)->Result<curve_math::Quote,Refusal>{
    let input=numeric_input(row)?;let gross:u64=number(&row.value["input"]["gross_micro"])?;
    let (fee,net)=curve_math::fee_ceil(gross);
    if fee!=number::<u64>(&row.value["input"]["fee_micro"])? || net!=input.net_micro{return Err(Refusal::Expectation);}
    let quote=curve_math::quote(input).map_err(|_|Refusal::Expectation)?;
    if quote.quantity_q64!=number(&row.value["expected"]["quantity_q64"])?
        || quote.price_q64!=number(&row.value["expected"]["price_q64"])?
        || row.value["expected"]["branch"].as_u64()!=Some(u64::from(quote.branch)) {return Err(Refusal::Expectation);}
    Ok(quote)
}
fn raw_account(key:&Pubkey,account:Option<&solana_account::Account>)->Value{
    json!({"key":key.to_string(),"account":account.map(|a|json!({"owner":a.owner.to_string(),
        "data_base64":STANDARD.encode(&a.data),"lamports":a.lamports.to_string(),"executable":a.executable,
        "rent_epoch":a.rent_epoch.to_string()}))})
}
fn rpc_row<'a>(exchange:&'a NativeOriginalAccountExchange,key:Pubkey)->Result<&'a RpcAccount,Refusal>{
    let index=exchange.account_keys().iter().position(|candidate|*candidate==key.to_bytes()).ok_or(Refusal::Native)?;
    exchange.snapshot().accounts.get(index).and_then(Option::as_ref).ok_or(Refusal::Native)
}
#[derive(Clone)]
struct NumericKeys {market:Pubkey,position:Pubkey,vault:Pubkey,source:Pubkey,buyer:Pubkey,keys:Vec<[u8;32]>}
impl NumericKeys {
    fn from_market(_profile:&LocalRehearsalProfile,market:Pubkey,buyer:Pubkey,source:Pubkey)->Self{
        let position=Pubkey::find_program_address(&[state::seeds::POSITION,market.as_ref(),buyer.as_ref()],&ID).0;
        let vault=Pubkey::find_program_address(&[state::seeds::VAULT,market.as_ref()],&ID).0;
        let mut keys=Vec::new();
        for key in [market,position,vault,source,buyer] {if !keys.contains(&key.to_bytes()){keys.push(key.to_bytes());}}
        Self{market,position,vault,source,buyer,keys}
    }
}
// Compare every original row, including absent accounts and all account metadata.
// A newer full observation cannot silently substitute a changed money snapshot.
fn require_snapshot_coherence(original_keys:&[[u8;32]],original:&AccountSnapshot,
    full_keys:&[[u8;32]],full:&AccountSnapshot)->Result<(),Refusal>{
    if full.context_slot<original.context_slot || original.accounts.len()!=original_keys.len()
        || full.accounts.len()!=full_keys.len(){return Err(Refusal::Native);}
    for (key,row) in original_keys.iter().zip(&original.accounts) {
        let index=full_keys.iter().position(|candidate|candidate==key).ok_or(Refusal::Native)?;
        if full.accounts.get(index)!=Some(row){return Err(Refusal::Native);}
    }
    Ok(())
}
fn require_profile(owner:&mut ClosedOwnedRun,profile:&LocalRehearsalProfile,accounts:&OwnedOriginalUserAccounts,minimum:u64)->Result<(),Refusal>{
    owner.validate_original_user_accounts(profile,accounts).map_err(|_|Refusal::Native)?;
    let original=accounts.original();
    let full;
    let exchange=if profile.account_keys().iter().all(|key|original.account_keys().contains(key)) {original} else {
        let mut keys=profile.account_keys().to_vec();
        for key in original.account_keys(){if !keys.contains(key){keys.push(*key);}}
        full=owner.observe_original_user_accounts(profile,&keys,minimum.max(original.snapshot().context_slot))
            .map_err(|_|Refusal::Native)?;
        owner.validate_original_user_accounts(profile,&full).map_err(|_|Refusal::Native)?;
        let exchange=full.original();
        require_snapshot_coherence(original.account_keys(),original.snapshot(),exchange.account_keys(),exchange.snapshot())?;
        exchange
    };
    let selected=profile.account_keys().iter().map(|key|exchange.account_keys().iter().position(|observed|observed==key)
        .and_then(|index|exchange.snapshot().accounts.get(index)).cloned().ok_or(Refusal::Native)).collect::<Result<Vec<_>,_>>()?;
    let view=AccountSnapshot{context_slot:exchange.snapshot().context_slot,accounts:selected};
    reconcile::prove_user_profile_accounts(profile,minimum.max(original.snapshot().context_slot),&view).map_err(|_|Refusal::Native)
}
fn derived_context_metadata(slot:u64,unix_ms:u64,profile:[u8;32])->Value{
    json!({"schema":"fp005.derived-native-context/v1","evidence_class":"derived",
        "context_slot":slot.to_string(),"unix_ms":unix_ms.to_string(),"profile_digest":hex(&profile)})
}
fn compact_due_index(raw:&[u8],watermark:u64,canonical:u64,pending:u64)->Result<Vec<u8>,Refusal>{
    if raw.is_empty() || raw.len()>completed_report::MAX_RAW_ARTIFACT_BYTES{return Err(Refusal::Limit);}
    // This is called only after a full validated Store snapshot. Independent
    // final family/cleanup artifacts retain exact full images; repeating the
    // growing interim history at every due serves no family link.
    serde_json::to_vec(&json!({"schema":"fp005.derived-validated-index/v1","evidence_class":"derived",
        "original_sha256":hex(&sha(raw)),"original_length":raw.len(),"watermark":watermark.to_string(),
        "canonical_count":canonical.to_string(),"pending_count":pending.to_string()})).map_err(|_|Refusal::Index)
}
fn artifact_allowance(raw:usize,id:usize,source:usize,market:usize)->Result<usize,Refusal>{
    raw.checked_add(2).and_then(|n|n.checked_div(3)).and_then(|n|n.checked_mul(4))
        .and_then(|n|n.checked_add(id)).and_then(|n|n.checked_add(source))
        .and_then(|n|n.checked_add(market)).and_then(|n|n.checked_add(768)).ok_or(Refusal::Limit)
}
fn native_market(exchange:&NativeOriginalAccountExchange,keys:&NumericKeys)->Result<state::Market,Refusal>{
    reconcile::decode_user_market(rpc_row(exchange,keys.market)?).map_err(|_|Refusal::Native)
}
fn check_pre(row:&FrozenRow,before:&NativeOriginalAccountExchange,keys:&NumericKeys)->Result<(),Refusal>{
    let market=native_market(before,keys)?;let input=numeric_input(row)?;
    let outcome=row.value["input"]["outcome"].as_u64().ok_or(Refusal::Expectation)? as usize;
    if outcome>=usize::from(market.k) || market.status!=state::status::OPEN{return Err(Refusal::MarketNotOpen);}
    let selected=&market.outcomes[outcome];
    if market.reserve_r!=input.total_micro || selected.r!=input.own_micro || selected.s!=input.supply_q64
        || selected.p!=input.price_q64 || market.alpha_q64!=input.alpha_q64 {return Err(Refusal::Expectation);}
    if market.reserve_r>980_000_000{return Err(Refusal::Conservation);}
    check_frozen_quote(row)?;Ok(())
}
fn check_post(row:&FrozenRow,before:&NativeOriginalAccountExchange,after:&NativeOriginalAccountExchange,
    keys:&NumericKeys)->Result<(),Refusal>{
    let pre=native_market(before,keys)?;let post=native_market(after,keys)?;
    let gross:u64=number(&row.value["input"]["gross_micro"])?;
    let fee:u64=number(&row.value["input"]["fee_micro"])?;
    let quote=check_frozen_quote(row)?;let net=gross.checked_sub(fee).ok_or(Refusal::Conservation)?;
    let outcome=row.value["input"]["outcome"].as_u64().ok_or(Refusal::Expectation)? as usize;
    let pre_source=reconcile::decode_user_token(rpc_row(before,keys.source)?).map_err(|_|Refusal::Native)?;
    let post_source=reconcile::decode_user_token(rpc_row(after,keys.source)?).map_err(|_|Refusal::Native)?;
    let pre_vault=reconcile::decode_user_token(rpc_row(before,keys.vault)?).map_err(|_|Refusal::Native)?;
    let post_vault=reconcile::decode_user_token(rpc_row(after,keys.vault)?).map_err(|_|Refusal::Native)?;
    if pre_source.mint!=post_source.mint || pre_source.authority!=keys.buyer.to_bytes()
        || post_source.authority!=keys.buyer.to_bytes() || pre_vault.authority!=keys.market.to_bytes()
        || post_vault.authority!=keys.market.to_bytes() || pre_vault.mint!=pre_source.mint
        || post_vault.mint!=pre_source.mint || pre_source.amount.checked_sub(gross)!=Some(post_source.amount)
        || pre_vault.amount.checked_add(gross)!=Some(post_vault.amount)
        || pre.reserve_r.checked_add(net)!=Some(post.reserve_r)
        || pre.fee_locked.checked_add(fee)!=Some(post.fee_locked)
        || pre.total_gross.checked_add(gross)!=Some(post.total_gross)
        || pre.outcomes[outcome].s.checked_add(quote.quantity_q64)!=Some(post.outcomes[outcome].s)
        || pre.outcomes[outcome].r.checked_add(net)!=Some(post.outcomes[outcome].r)
        || post.outcomes[outcome].p!=quote.price_q64 || post.reserve_r>980_000_000
        || pre.event_seq.checked_add(1)!=Some(post.event_seq)
        || pre.buy_count.checked_add(1)!=Some(post.buy_count) {return Err(Refusal::Conservation);}
    let p=reconcile::decode_user_position(rpc_row(after,keys.position)?).map_err(|_|Refusal::Native)?;
    if p.market!=keys.market || p.authority!=keys.buyer{return Err(Refusal::Conservation);}
    Ok(())
}

/// Public exact bytes and links, never admission. All constructor fields remain
/// private so no caller can label an arbitrary family satisfied.
pub struct CollectedNativeArtifacts {expected:RootExpected,artifacts:Vec<Value>,numeric_rows:Vec<Value>,observations:Vec<Value>,market_bindings:Vec<Value>}
impl CollectedNativeArtifacts {
    pub fn artifacts(&self)->&[Value]{&self.artifacts}
    pub fn numeric_rows(&self)->&[Value]{&self.numeric_rows}
    pub fn observations(&self)->&[Value]{&self.observations}
    pub fn market_bindings(&self)->&[Value]{&self.market_bindings}
    pub fn expected(&self)->&RootExpected {&self.expected}
    pub fn into_parts(self)->(RootExpected,Vec<Value>,Vec<Value>,Vec<Value>,Vec<Value>){
        (self.expected,self.artifacts,self.numeric_rows,self.observations,self.market_bindings)
    }
}
pub struct NumericUserPrestate {before:OwnedOriginalUserAccounts,keys:NumericKeys,row:FrozenRow}
impl NumericUserPrestate {
    pub fn context_slot(&self)->u64 {self.before.original().snapshot().context_slot}
}
fn checked_user_unsigned(original:&[u8],observed:&[u8],buyer:Pubkey)->Result<Message,Refusal>{
    if original!=observed{return Err(Refusal::Packet);}
    let checked=market_client::transaction::check_unsigned_legacy_transaction(original,&buyer)
        .map_err(|_|Refusal::Packet)?;
    Ok(checked.transaction().message.clone())
}
pub struct PreparedUserCapture {before:OwnedOriginalUserAccounts,keys:NumericKeys,row:FrozenRow,
    original_unsigned:Vec<u8>,message:solana_message::Message,lifetime:Vec<Value>}
/// One concrete collector bound to the actual retained pair before observations.
pub struct NativeArtifactCollector {
    expected:RootExpected,child_pid:u32,profile:[u8;32],genesis:[u8;32],
    invocation_root:PathBuf,
    artifacts:Vec<Value>,numeric_rows:Vec<Value>,ids:BTreeSet<String>,bytes:usize,
    numeric:BTreeMap<String,FrozenRow>,observations:Vec<Value>,next_due:usize,
    numeric_window_done:bool,tenth_done:bool,market_bindings:Vec<Value>,claim_family_refs:Option<Vec<String>>,
    mechanism_families:Option<CollectedMechanismFamilies>,
}
impl NativeArtifactCollector {
    pub fn from_retained(main:&mut NormalPairMain,expected:RootExpected,invocation_root:&Path)->Result<Self,Refusal>{
        let (_,_,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;
        let numeric=frozen_rows()?;
        if expected.profile_digest!=hex(&profile.digest()) || expected.elf_digest!=hex(&profile.bindings().elf_digest)
            || expected.genesis!=b58(&profile.bindings().genesis) || expected.run_id!=main.starts[0].run_id.to_string()
            || completed_report::candidate_digest(&expected.inventory).map_err(|_|Refusal::Binding)?!=expected.candidate_code_digest
            || expected.cohort_run_ids!=main.starts.iter().map(|start|start.run_id.to_string()).collect::<Vec<_>>()
            || expected.input_sha256!=FROZEN_SHA || expected.numeric_cases.len()!=numeric.len()
            || expected.numeric_cases.iter().zip(&numeric).any(|(a,b)|a.id!=b.pin.id||a.class!=b.pin.class||a.input_sha256!=b.pin.input_sha256)
            {return Err(Refusal::Binding);}
        Ok(Self{expected,child_pid:owner.child_pid(),profile:profile.digest(),genesis:profile.bindings().genesis,
            invocation_root:invocation_root.to_owned(),
            artifacts:vec![],numeric_rows:vec![],ids:BTreeSet::new(),bytes:0,
            numeric:numeric.into_iter().map(|row|(row.pin.id.clone(),row)).collect(),
            observations:vec![],next_due:0,numeric_window_done:false,tenth_done:false,market_bindings:vec![],claim_family_refs:None,mechanism_families:None})
    }
    fn same(&self,owner:&ClosedOwnedRun,profile:&LocalRehearsalProfile)->Result<(),Refusal>{
        if owner.child_pid()!=self.child_pid || profile.digest()!=self.profile || profile.bindings().genesis!=self.genesis {
            return Err(Refusal::Binding);} Ok(())
    }
    pub fn budget_bytes(&self)->usize {self.bytes}
    fn add(&mut self,id:String,kind:&str,raw:&[u8],source:&str,market:&str,slot:u64,receipt:Option<&str>)
        ->Result<String,Refusal>{
        if raw.is_empty() || raw.len()>completed_report::MAX_RAW_ARTIFACT_BYTES || self.ids.contains(&id)
            || !market.is_empty() && (market.len()!=64 || !market.bytes().all(|b|b.is_ascii_digit() || (b'a'..=b'f').contains(&b))) {return Err(Refusal::Binding);}
        // Check encoded upper bound BEFORE base64 or JSON allocation.
        let allowance=artifact_allowance(raw.len(),id.len(),source.len(),market.len())?;
        let next=self.bytes.checked_add(allowance).ok_or(Refusal::Limit)?;
        if next>completed_report::MAX_ENCODED_BUNDLE {
            // Fixed identifier and numeric sizes only; caller IDs and raw DATA stay private.
            eprintln!("FP005_NORMAL_ARTIFACT_BUDGET_REFUSAL ID=artifact-budget RAW={} ALLOWANCE={} USED={} NEXT={} LIMIT={}",
                raw.len(),allowance,self.bytes,next,completed_report::MAX_ENCODED_BUNDLE);
            return Err(Refusal::Limit);
        }
        let digest=hex(&sha(raw));let linked=if matches!(kind,"receipt"|"cleanup-receipt") {Some(digest.as_str())}else{receipt};
        self.artifacts.push(json!({"id":id,"kind":kind,"encoding":"base64","raw_base64":STANDARD.encode(raw),
            "sha256":digest,"length":raw.len(),"source_owner":source,"run_id":self.market_bindings.iter().find(|binding|binding["market_id"]==market)
                .map(|binding|binding["run_id"].clone()).unwrap_or_else(||if source=="existing-LiteSVM-arithmetic-owner" {Value::Null}else{Value::String(self.expected.run_id.clone())}),
            "market_id":if market.is_empty(){Value::Null}else{Value::String(market.into())},"context_slot":slot.to_string(),"receipt_sha256":linked}));
        self.ids.insert(id.clone());self.bytes=next;Ok(id)
    }
    fn add_for_run(&mut self,id:String,kind:&str,raw:&[u8],source:&str,run_id:u64,market:&str,slot:u64,receipt:Option<&str>)
        ->Result<String,Refusal>{
        let run=run_id.to_string();
        if !self.expected.cohort_run_ids.contains(&run){return Err(Refusal::Binding);}
        let id=self.add(id,kind,raw,source,market,slot,receipt)?;
        self.artifacts.last_mut().ok_or(Refusal::Binding)?["run_id"]=json!(run);Ok(id)
    }
    fn exchange(&mut self,label:&str,kind:&str,exchange:&NativeOriginalAccountExchange,market:&str,receipt:Option<&str>)
        ->Result<String,Refusal>{
        self.add(format!("{label}-request"),"http-entity-body",exchange.request_body(),"same-native-RPC",market,
            exchange.min_context_slot(),receipt)?;
        self.add(format!("{label}-response"),kind,exchange.response_body(),"same-native-RPC",market,
            exchange.snapshot().context_slot,receipt)
    }
    fn collect_store(&mut self,main:&mut NormalPairMain,label:&str)->Result<(),Refusal>{
        let (runner,_,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;self.same(owner,profile)?;
        let floor=runner.store().context_floor().map_err(|_|Refusal::Index)?;
        let original=owner.observe_original_demo_context(profile,0,floor).map_err(|_|Refusal::Native)?;
        owner.validate_original_demo_context(profile,&original).map_err(|_|Refusal::Native)?;
        let exchange=original.original().exchange();let slot=exchange.snapshot().context_slot;
        let market=String::new();
        if self.next_due==0 {
            self.exchange(label,"http-entity-body",exchange,&market,None)?;
        } else {
            // Fresh full native context is validated above on EVERY due. This
            // compact export is derived metadata, never an original RPC body.
            let context=original.original().context();
            let metadata=derived_context_metadata(slot,context.unix_ms(),context.profile_digest());
            self.add(format!("{label}-derived-context"),"store-json",
                &serde_json::to_vec(&metadata).map_err(|_|Refusal::Index)?,
                "DERIVED-same-native-context",&market,slot,None)?;
        }
        let snapshot=runner.store().index_snapshot().map_err(|_|Refusal::Index)?;
        let state=serde_json::to_vec(&snapshot).map_err(|_|Refusal::Index)?;
        let summary=compact_due_index(&state,snapshot.watermark,snapshot.canonical_count,snapshot.pending_count)?;
        self.add(format!("{label}-index"),"store-json",&summary,"DERIVED-validated-Store-index",&market,slot,None)?;
        for start in &main.starts {
            let actual=runner.store().demo_run(start.run_id).map_err(|_|Refusal::Index)?.ok_or(Refusal::Index)?;
            if actual.genesis!=self.genesis || actual.profile_digest!=self.profile || actual.start_ms!=start.start_ms {
                return Err(Refusal::Binding);}
            let fault=runner.store().source_fault(7,start.fixture).map_err(|_|Refusal::Index)?;
            let revisions=runner.store().revisions(7,start.fixture).map_err(|_|Refusal::Index)?;
            let data=json!({"run":actual,"source_fault":fault,"revisions":revisions});
            let own_market=self.market_bindings.iter().find(|binding|binding["run_id"]==start.run_id.to_string())
                .and_then(|binding|binding["market_id"].as_str()).unwrap_or("").to_owned();
            self.add_for_run(format!("{label}-run{}",start.run_id),"store-json",&serde_json::to_vec(&data).map_err(|_|Refusal::Index)?,
                "existing-Store-replay",start.run_id,&own_market,slot,None)?;
        }
        self.observations.push(json!({"label":label,"context_slot":slot.to_string(),"index_watermark":snapshot.watermark.to_string(),
            "monotonic_elapsed_ms":main.origin.elapsed().as_millis().to_string()}));Ok(())
    }
    /// Call AFTER genuine scheduled Advance and native operator Create/Resume.
    /// At55 execute Fault direct20 + Hero first9 measured legs; the tenth is the
    /// actual Browser Buy through C1/N2B, preserving the per-run aggregate100 cap.
    pub fn on_due(&mut self,main:&mut NormalPairMain,due:u64)->Result<(),Refusal>{
        let dues=[0,2700,3300,3301,5100,5101,5580,5581,5700];
        let approved=flashpoint_keeper::public_replay::ApprovedPublicArtifacts::repository().map_err(|_|Refusal::Binding)?;
        let manifest=approved.manifest(&main.starts[0].match_id).map_err(|_|Refusal::Binding)?;
        let required=manifest.delivery_elapsed_ms(due.checked_mul(1000).ok_or(Refusal::Order)?).map_err(|_|Refusal::Order)?;
        if main.starts[0].source_digest!=manifest.archive_digest || dues.get(self.next_due)!=Some(&due)
            || main.origin.elapsed()<Duration::from_millis(required){return Err(Refusal::Order);}
        // Refusal has closed, data-free variants; preserve its existing leaf
        // without logging account, RPC, SQL or exception payloads.
        self.collect_store(main,&format!("due-{due}")).map_err(|error| {
            eprintln!("FP005_NORMAL_COLLECTOR_REFUSAL PHASE=store CLASS={error:?}");error
        })?;
        if due==3300 {
            self.bind_created_markets(main).map_err(|error| {
                eprintln!("FP005_NORMAL_COLLECTOR_REFUSAL PHASE=market-bindings CLASS={error:?}");error
            })?;
            self.run_numeric_window(main).map_err(|error| {
                eprintln!("FP005_NORMAL_COLLECTOR_REFUSAL PHASE=numeric-window CLASS={error:?}");error
            })?;
            self.capture_family_mechanisms().map_err(|error| {
                eprintln!("FP005_NORMAL_COLLECTOR_REFUSAL PHASE=family-mechanisms CLASS={error:?}");error
            })?;
        }
        self.next_due+=1;Ok(())
    }
    /// Freeze exact public terms IDs and PDAs at actual Create, BEFORE any
    /// numerical/user Buy. Earlier context-only artifacts stay market_id:null.
    pub fn bind_created_markets(&mut self,main:&mut NormalPairMain)->Result<(),Refusal>{
        if !self.market_bindings.is_empty() {return Err(Refusal::Order);}
        let (runner,cohort,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;self.same(owner,profile)?;
        let reads=runner.store().retained_pair_native_census_requests(cohort,profile).map_err(|_|Refusal::MissingMarket)?;
        let floor=runner.store().context_floor().map_err(|_|Refusal::Index)?;
        let mut bindings=Vec::with_capacity(2);
        for start in &main.starts {
            let read=reads.iter().find(|read|read.fixture==start.fixture).ok_or(Refusal::MissingMarket)?;
            let selected=selected_hero_terms(&read.original_terms,start.fixture)?;
            let original=owner.observe_original_demo_snapshot(profile,0,floor,read).map_err(|_|Refusal::Native)?;
            owner.validate_original_demo_snapshot(profile,&original).map_err(|_|Refusal::Native)?;
            let terms=FullTermsV1::decode(selected).map_err(|_|Refusal::MissingMarket)?;
            let market_id=terms.market_id().map_err(|_|Refusal::MissingMarket)?;
            let market=Pubkey::find_program_address(&[state::seeds::MARKET,&market_id],&ID).0;
            bindings.push(json!({"run_id":start.run_id.to_string(),"fixture_id":start.fixture.to_string(),
                "market_id":hex(&market_id),"market_pda":market.to_string(),"source_id":7,
                "terms_base64":STANDARD.encode(selected),"before_first_buy":true,
                "context_slot":original.original().exchange().snapshot().context_slot.to_string()}));
        }
        if bindings.len()!=2 || bindings[0]["market_id"]==bindings[1]["market_id"] {return Err(Refusal::Binding);}
        self.expected.market_ids=bindings.iter().map(|binding|binding["market_id"].as_str().unwrap().to_owned()).collect();
        self.expected.market_runs=bindings.iter().map(|binding|json!({"run_id":binding["run_id"],"market_id":binding["market_id"]})).collect();
        // The independent reporter receives exact Create terms before any
        // collector or browser Buy. It cannot infer expectations from results.
        normal_inventory::write_created_bindings(&self.invocation_root,&bindings).map_err(|_|Refusal::Binding)?;
        self.market_bindings=bindings;Ok(())
    }
    pub fn market_bindings(&self)->&[Value]{&self.market_bindings}

    /// Mandatory fresh SBF controls in this same NORMAL numerical phase. Outer
    /// run1/null-market is capture association only, never a third pair market.
    fn capture_family_mechanisms(&mut self)->Result<(),Refusal>{
        if self.mechanism_families.is_some() || !self.numeric_window_done || self.market_bindings.len()!=2{return Err(Refusal::Order);}
        let evidence=mechanism_owner::execute(parse_digest(&self.expected.elf_digest)?,
            &self.expected.candidate_code_digest,&self.expected.market_ids).map_err(|_|Refusal::Native)?;
        let range_id=self.add_for_run("same-normal-sbf-range-mechanism".into(),"store-json",evidence.range_bytes(),
            "same-NORMAL-independent-SBF-family-mechanism",1,"",0,None)?;
        let void_id=self.add_for_run("same-normal-sbf-void-refund-mechanism".into(),"store-json",evidence.void_bytes(),
            "same-NORMAL-independent-SBF-family-mechanism",1,"",0,None)?;
        self.mechanism_families=Some(CollectedMechanismFamilies{evidence,range_id,void_id});Ok(())
    }
    fn market_id(&self,key:Pubkey)->Result<String,Refusal>{
        self.market_bindings.iter().find(|binding|binding["market_pda"]==key.to_string())
            .and_then(|binding|binding["market_id"].as_str()).map(str::to_owned).ok_or(Refusal::Binding)
    }
    fn selected_market(main:&mut NormalPairMain,position:usize)->Result<Pubkey,Refusal>{
        let (runner,cohort,_,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;
        let reads=runner.store().retained_pair_native_census_requests(cohort,profile).map_err(|_|Refusal::MissingMarket)?;
        let selected=reads.iter().find(|r|r.fixture==main.starts[position].fixture).ok_or(Refusal::MissingMarket)?;
        let raw=selected_hero_terms(&selected.original_terms,main.starts[position].fixture)?;
        let terms=FullTermsV1::decode(raw).map_err(|_|Refusal::MissingMarket)?;
        let id=terms.market_id().map_err(|_|Refusal::MissingMarket)?;
        Ok(Pubkey::find_program_address(&[state::seeds::MARKET,&id],&ID).0)
    }
    fn run_numeric_window(&mut self,main:&mut NormalPairMain)->Result<(),Refusal>{
        if self.numeric_window_done{return Err(Refusal::Order);}
        let fault=Self::selected_market(main,1)?;let hero=Self::selected_market(main,0)?;
        if fault==hero{return Err(Refusal::Binding);}
        let row=self.numeric.get("funded_direct20").ok_or(Refusal::Expectation)?.clone();
        self.numeric_native_buy(main,fault,row,0x20)?;
        for step in 1..=9 {
            let row=self.numeric.get(&format!("ten_buys_aggregate100_step_{step}")).ok_or(Refusal::Expectation)?.clone();
            self.numeric_native_buy(main,hero,row,step)?;
        }
        // Admit the SAME full prefix once after all ten direct transactions.
        // Each transaction already passed its original receipt and money checks.
        main.main.collect_owned_public_read_view().map_err(|_|Refusal::Index)?;
        self.numeric_window_done=true;Ok(())
    }
    fn numeric_native_buy(&mut self,main:&mut NormalPairMain,market:Pubkey,row:FrozenRow,tag:u8)->Result<(),Refusal>{
        let keys=NumericKeys::from_market(&main.profile,market,main.buyer.pubkey(),main.buyer_token);
        // OpenPosition uses the existing separately measured setup shape. It is
        // independent of both App original ABI and the actual Buy result.
        let (runner,_,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;self.same(owner,profile)?;
        let floor=runner.store().context_floor().map_err(|_|Refusal::Index)?;
        let first=owner.observe_original_user_accounts(profile,&keys.keys,floor).map_err(|_|Refusal::Native)?;
        require_profile(owner,profile,&first,floor)?;
        if first.original().snapshot().accounts[keys.keys.iter().position(|k|*k==keys.position.to_bytes()).ok_or(Refusal::Native)?].is_none(){
            let ix=Instruction{program_id:ID,accounts:accounts::OpenPosition{payer:keys.buyer,market,authority:keys.buyer,
                position:keys.position,system_program:Pubkey::default()}.to_account_metas(None),data:instruction::OpenPosition{}.data()};
            let lifetime=owner.observe_original_user_lifetime(profile,first.original().snapshot().context_slot).map_err(|_|Refusal::Native)?;
            let packet=market_client::transaction::build_measured_legacy_transaction(lifetime.latest().latest().blockhash.into(),
                &main.buyer,&[],&[ix],"first_buy_split_open",0).map_err(|_|Refusal::Packet)?;
            Self::send_and_wait(main,packet.packet_bytes(),lifetime.latest().latest().context_slot.max(first.original().snapshot().context_slot),packet.signature().as_ref().try_into().map_err(|_|Refusal::Packet)?)
                .map_err(|error|{eprintln!("FP005_NUMERIC_REFUSAL OP=open-position CLASS={error:?}");error})?;
        }
        if tag==0x20 {self.capture_native_zero_net_controls(main,&keys)?;}
        let (runner,_,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;
        let floor=runner.store().context_floor().map_err(|_|Refusal::Index)?;
        let before=owner.observe_original_user_accounts(profile,&keys.keys,floor).map_err(|_|Refusal::Native)?;
        require_profile(owner,profile,&before,before.original().min_context_slot())?;
        check_pre(&row,before.original(),&keys)?;
        let lifetime=owner.observe_original_user_lifetime(profile,before.original().snapshot().context_slot).map_err(|_|Refusal::Native)?;
        let gross=number(&row.value["input"]["gross_micro"])?;let mut intent=[0u8;16];intent[0]=0xF5;intent[1]=tag;
        let ix=Instruction{program_id:ID,accounts:accounts::Buy{config:profile.bindings().config.into(),market,
            position:keys.position,buyer:keys.buyer,buyer_token:keys.source,vault:keys.vault,usdc_mint:main.mint,
            token_program:TOKEN,referral_accrual:None,event_authority:pda(&[b"__event_authority"]),program:ID}.to_account_metas(None),
            data:instruction::Buy{outcome:0,gross,min_shares:check_frozen_quote(&row)?.quantity_q64,
                expected_epoch:native_market(before.original(),&keys)?.epoch,client_intent_id:intent,referrer:None}.data()};
        let packet=market_client::transaction::build_measured_legacy_transaction(lifetime.latest().latest().blockhash.into(),
            &main.buyer,&[],&[ix],"repeat_buy_no_referrer",0).map_err(|_|Refusal::Packet)?;
        let message=packet.transaction().message.clone();let signed=packet.packet_bytes().to_vec();let signature=packet.signature().as_ref().try_into().map_err(|_|Refusal::Packet)?;
        let before_floor=before.original().snapshot().context_slot;
        let lifetime_data=vec![json!({"request":STANDARD.encode(lifetime.latest().request_body()),"response":STANDARD.encode(lifetime.latest().response_body())}),
            json!({"request":STANDARD.encode(lifetime.height().request_body()),"response":STANDARD.encode(lifetime.height().response_body())})];
        let slot=Self::send_and_wait(main,&signed,lifetime.latest().latest().context_slot.max(before_floor),signature)
            .map_err(|error|{eprintln!("FP005_NUMERIC_REFUSAL OP=numeric-buy TAG={tag} CLASS={error:?}");error})?;
        self.record_native_row(main,row,keys,before,&message,&signed,signature,slot,Some(market_client::cu::REPEAT_BUY_NO_REFERRER),lifetime_data)
            .map_err(|error|{eprintln!("FP005_NUMERIC_REFUSAL OP=numeric-record TAG={tag} CLASS={error:?}");error})?;Ok(())
    }
    fn send_and_wait(main:&mut NormalPairMain,packet:&[u8],floor:u64,signature:[u8;64])->Result<u64,Refusal>{
        Self::send_and_wait_code(main,packet,floor,signature,None)
    }
    fn send_and_wait_code(main:&mut NormalPairMain,packet:&[u8],floor:u64,signature:[u8;64],expected_error:Option<u32>)->Result<u64,Refusal>{
        let rpc=native_setup::setup_rpc(main.profile.endpoint());
        // The unchanged submitter preflights at finalized. Accounts and the
        // retained blockhash were observed at confirmed: wait for that exact
        // bank before sending the immutable packet, without refreshing it.
        let bank_started=Instant::now();
        // Finite local observation budget, not a bank/finality or signing grant.
        // The SAME confirmed floor and immutable packet must still qualify.
        let bank_deadline=bank_started.checked_add(Duration::from_secs(120)).ok_or(Refusal::Limit)?;
        loop {
            let bank=rpc.slot_at(&Commitment::Finalized,0).map_err(|error|{
                eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=finalized-bank CLASS={error:?}");Refusal::Receipt})?;
            if bank>=floor {eprintln!("FP005_NUMERIC_BANK_READY BANK={bank} FLOOR={floor} WAIT_MS={}",bank_started.elapsed().as_millis());break;}
            if Instant::now()>=bank_deadline {eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=finalized-bank-timeout");return Err(Refusal::Receipt);}
            main.main.serve_ready_for_browser_action().map_err(|_|Refusal::Native)?;
            std::thread::sleep(Duration::from_millis(20));
        }
        let submitted=if expected_error.is_some(){rpc.send_transaction_failure_probe(packet,floor)}
            else{rpc.send_transaction(packet,floor)};
        if submitted.map_err(|error|{
            eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=submit CLASS={error:?}");
            // Existing diagnostic RPC, same immutable signed bytes and bank
            // floor. Emit only closed tags/numbers, never provider logs/body.
            // This later simulation diagnoses a refusal; it admits no receipt.
            match rpc.simulate_transaction(packet,floor) {
                Ok(detail)=>{
                    let value=detail.error.as_ref().map(|failure|failure.value());
                    let tag=match value.and_then(Value::as_str) {
                        Some("BlockhashNotFound")=>"blockhash-not-found",
                        Some("InsufficientFundsForFee")=>"insufficient-fee",
                        Some("AlreadyProcessed")=>"already-processed",
                        _ if value.is_none()=>"simulation-success",
                        _ if value.is_some_and(|v|v["InstructionError"][1]=="ComputationalBudgetExceeded")=>"compute-budget",
                        _ if value.is_some_and(|v|v["InstructionError"][1]["Custom"].as_u64().is_some())=>"custom",
                        _ if value.is_some_and(|v|v.get("InsufficientFundsForRent").is_some())=>"insufficient-rent",
                        _=>"unknown",
                    };
                    let index=value.and_then(|v|v["InstructionError"][0].as_u64());
                    let code=value.and_then(|v|v["InstructionError"][1]["Custom"].as_u64());
                    eprintln!("FP005_NUMERIC_PREFLIGHT_DIAGNOSTIC CLASS={tag} INDEX={index:?} CODE={code:?} CU={:?} BANK={}",detail.compute_units_consumed,detail.context_slot);
                },
                Err(error)=>eprintln!("FP005_NUMERIC_PREFLIGHT_DIAGNOSTIC CLASS=rpc-refusal RPC={error:?}"),
            }
            Refusal::Receipt
        })?!=signature {
            eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=submit-signature");return Err(Refusal::Receipt);}
        // Host load may delay finalization beyond thirty seconds. Observe only
        // the submitted signature; never rebuild, re-sign or accept confirmed.
        let deadline=Instant::now().checked_add(Duration::from_secs(120)).ok_or(Refusal::Limit)?;
        loop {
            main.main.serve_ready_for_browser_action().map_err(|_|Refusal::Native)?;
            let (_,_,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;
            let observation=owner.observe_original_index_transaction_receipt(profile,&signature,&Commitment::Finalized).map_err(|error|{
                eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=receipt-observe CLASS={:?}",error.kind());Refusal::Receipt})?;
            owner.validate_original_index_transaction_receipt(profile,&observation).map_err(|_|Refusal::Native)?;
            if let Some(receipt)=observation.original().receipt(){
                match expected_error {None if !receipt["meta"]["err"].is_null()=>{
                    eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=receipt-error CUSTOM_CODE={:?}",receipt["meta"]["err"]["InstructionError"][1]["Custom"].as_u64());return Err(Refusal::Receipt);},
                    Some(code) if receipt["meta"]["err"]!=json!({"InstructionError":[2,{"Custom":code}]})=>{
                        eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=expected-error EXPECTED={code} CUSTOM_CODE={:?}",receipt["meta"]["err"]["InstructionError"][1]["Custom"].as_u64());return Err(Refusal::Receipt);},_=>{}}
                return receipt["slot"].as_u64().ok_or(Refusal::Receipt);
            }
            if Instant::now()>=deadline{eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=receipt-timeout");return Err(Refusal::Receipt);}
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    /// Genuine selected ZeroNet failures are finalized separately. Payer SOL
    /// may pay a fee; all raw writable money accounts must remain byte-identical.
    /// No insufficient-funds CPI or seeded Range is relabelled as this control.
    fn capture_native_zero_net_controls(&mut self,main:&mut NormalPairMain,keys:&NumericKeys)->Result<(),Refusal>{
        for gross in [0u64,1] {
            let (runner,_,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;self.same(owner,profile)?;
            let floor=runner.store().context_floor().map_err(|_|Refusal::Index)?;
            let before=owner.observe_original_user_accounts(profile,&keys.keys,floor).map_err(|_|Refusal::Native)?;
            require_profile(owner,profile,&before,floor)?;
            let lifetime=owner.observe_original_user_lifetime(profile,before.original().snapshot().context_slot).map_err(|_|Refusal::Native)?;
            let mut intent=[0u8;16];intent[0]=0xE0;intent[1]=gross as u8;
            let ix=Instruction{program_id:ID,accounts:accounts::Buy{config:profile.bindings().config.into(),market:keys.market,
                position:keys.position,buyer:keys.buyer,buyer_token:keys.source,vault:keys.vault,usdc_mint:main.mint,token_program:TOKEN,
                referral_accrual:None,event_authority:pda(&[b"__event_authority"]),program:ID}.to_account_metas(None),
                data:instruction::Buy{outcome:0,gross,min_shares:0,expected_epoch:native_market(before.original(),keys)?.epoch,
                    client_intent_id:intent,referrer:None}.data()};
            let packet=market_client::transaction::build_measured_legacy_transaction(lifetime.latest().latest().blockhash.into(),
                &main.buyer,&[],&[ix],"repeat_buy_no_referrer",0).map_err(|_|Refusal::Packet)?;
            let signature=packet.signature().as_ref().try_into().map_err(|_|Refusal::Packet)?;
            let original=packet.packet_bytes().to_vec();let floor=before.original().snapshot().context_slot;
            let slot=Self::send_and_wait_code(main,&original,lifetime.latest().latest().context_slot.max(floor),signature,Some(6405))
                .map_err(|error|{eprintln!("FP005_NUMERIC_REFUSAL OP=zero-net GROSS={gross} CLASS={error:?}");error})?;
            let (_,_,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;
            let after=owner.observe_original_user_accounts(profile,&keys.keys,slot.max(floor)).map_err(|_|Refusal::Native)?;
            // BEFORE was fully checked while current, before submission. After
            // submission retain its custody; the payer has now paid a SOL fee.
            owner.validate_original_user_accounts(profile,&before).map_err(|_|Refusal::Native)?;
            require_profile(owner,profile,&after,slot)?;
            for key in [keys.market,keys.position,keys.source,keys.vault] {
                if rpc_row(before.original(),key)?!=rpc_row(after.original(),key)? {return Err(Refusal::Conservation);}
            }
            let receipt=owner.observe_original_index_transaction_receipt(profile,&signature,&Commitment::Finalized).map_err(|_|Refusal::Receipt)?;
            owner.validate_original_index_transaction_receipt(profile,&receipt).map_err(|_|Refusal::Native)?;
            let value=receipt.original().receipt().ok_or(Refusal::Receipt)?;
            if value["meta"]["err"]!=json!({"InstructionError":[2,{"Custom":6405}]}) {return Err(Refusal::Receipt);}
            let fee=value["meta"]["fee"].as_u64().ok_or(Refusal::Receipt)?;
            if rpc_row(before.original(),keys.buyer)?.lamports.checked_sub(fee)!=Some(rpc_row(after.original(),keys.buyer)?.lamports){return Err(Refusal::Conservation);}
            let market=self.market_id(keys.market)?;let hash=hex(&sha(receipt.original().response_body()));let stem=format!("zero-net-{gross}");
            self.add(format!("{stem}-receipt"),"receipt",receipt.original().response_body(),"same-native-finalized-ZeroNet",&market,slot,None)?;
            self.add(format!("{stem}-instruction"),"instruction",&original,"actual-native-ZeroNet-original",&market,slot,Some(&hash))?;
            self.exchange(&format!("{stem}-pre"),"account-before",before.original(),&market,Some(&hash))?;
            self.exchange(&format!("{stem}-post"),"account-after",after.original(),&market,Some(&hash))?;
        }Ok(())
    }
    fn record_native_row(&mut self,main:&mut NormalPairMain,row:FrozenRow,keys:NumericKeys,before:OwnedOriginalUserAccounts,
        message:&Message,signed:&[u8],signature:[u8;64],slot:u64,limit:Option<u32>,lifetime:Vec<Value>)->Result<(),Refusal>{
        let (runner,cohort,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;self.same(owner,profile)?;
        // Both private callers validated FULL profile+money before send or
        // preparation. Recheck custody without replacing historical BEFORE rows.
        owner.validate_original_user_accounts(profile,&before).map_err(|_|Refusal::Native)?;
        let receipt=owner.observe_original_index_transaction_receipt(profile,&signature,&Commitment::Finalized).map_err(|_|Refusal::Receipt)?;
        owner.validate_original_index_transaction_receipt(profile,&receipt).map_err(|_|Refusal::Native)?;
        let value=receipt.original().receipt().ok_or(Refusal::Receipt)?;
        if value["slot"].as_u64()!=Some(slot) || !value["meta"]["err"].is_null(){
            eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=record-slot-or-error");return Err(Refusal::Receipt);}
        let decoded=flashpoint_keeper::indexer::transaction::decode_transaction(value,&signature,slot,&ID.to_bytes())
            .map_err(|error|{eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=decode CLASS={error:?}");Refusal::Receipt})?;
        let checked=market_client::transaction::restore_legacy_transaction(signed,message).map_err(|_|Refusal::Packet)?;
        let expected=checked.transaction();
        let outer:Vec<_>=decoded.instructions.iter().filter(|ix|ix.inner_ordinal.is_none()).collect();
        if !decoded.success || decoded.version!=flashpoint_keeper::indexer::transaction::TransactionVersion::Legacy
            || decoded.recent_blockhash!=message.recent_blockhash.to_bytes()
            || decoded.account_keys.iter().map(|key|key.pubkey).collect::<Vec<_>>()
                !=message.account_keys.iter().map(|key|key.to_bytes()).collect::<Vec<_>>()
            || outer.len()!=message.instructions.len()
            || outer.iter().zip(&message.instructions).any(|(actual,ix)|actual.program_index!=ix.program_id_index
                || actual.account_indices!=ix.accounts || actual.data!=ix.data)
            || expected.signatures[0].as_ref()!=signature {eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=packet-match");return Err(Refusal::Receipt);}
        let consumed=value["meta"]["computeUnitsConsumed"].as_u64().ok_or_else(||{
            eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=missing-cu");Refusal::Receipt})?;
        if limit.is_some_and(|limit|consumed>u64::from(limit)){eprintln!("FP005_NUMERIC_RECEIPT_REFUSAL STAGE=cu-limit CONSUMED={consumed} LIMIT={limit:?}");return Err(Refusal::Receipt);}
        let after=owner.observe_original_user_accounts(profile,&keys.keys,slot.max(before.original().snapshot().context_slot)).map_err(|_|Refusal::Native)?;
        require_profile(owner,profile,&after,slot)?;
        check_post(&row,before.original(),after.original(),&keys)?;
        let network_fee=value["meta"]["fee"].as_u64().ok_or(Refusal::Receipt)?;
        if rpc_row(before.original(),keys.buyer)?.lamports.checked_sub(network_fee)
            !=Some(rpc_row(after.original(),keys.buyer)?.lamports){return Err(Refusal::Conservation);}

        let market=self.market_id(keys.market)?;
        let hash=hex(&sha(receipt.original().response_body()));let stem=format!("numeric-{}",row.pin.id);
        let receipt_id=self.add(format!("{stem}-receipt"),"receipt",receipt.original().response_body(),"same-native-finalized-RPC",&market,slot,None)?;
        self.add(format!("{stem}-receipt-request"),"http-entity-body",receipt.original().request_body(),"same-native-finalized-RPC",&market,slot,Some(&hash))?;
        let instruction_id=self.add(format!("{stem}-instruction"),"instruction",signed,"actual-original-signed-wire",&market,slot,Some(&hash))?;
        let pre=self.exchange(&format!("{stem}-pre"),"account-before",before.original(),&market,Some(&hash))?;
        let post=self.exchange(&format!("{stem}-post"),"account-after",after.original(),&market,Some(&hash))?;
        let method=json!({"schema":"fp005.actual-numeric-method/v1","class":"arithmetic_mechanism",
            "selected_native_execution":true,"source_expectation_sha256":row.pin.input_sha256,"requested_cu_limit":limit,
            "cu_price_micro_lamports":limit.map(|_|"0"),"consumed_cu":consumed.to_string(),"lifetime_original_exchanges":lifetime,
            "app_budget_sufficiency":if limit.is_none(){"UNKNOWN; original App ABI preserved"}else{"not-App native measured owner"}});
        self.add(format!("{stem}-method"),"store-json",&serde_json::to_vec(&method).map_err(|_|Refusal::Packet)?,
            "existing-native-numeric-owner",&market,slot,Some(&hash))?;
        self.numeric_rows.push(json!({"id":stem,"expected_case_id":row.pin.id,"expected_class":row.pin.class,
            "expected_input_sha256":row.pin.input_sha256,"instruction_artifact_id":instruction_id,"receipt_artifact_id":receipt_id,
            "pre_artifact_ids":[pre],"post_artifact_ids":[post]}));
        // The existing direct collector ingests each actual original receipt.
        // A missing prefix remains an Index refusal; JSON coverage is no proof.
        if self.numeric_window_done {
            main.main.collect_owned_public_read_view().map_err(|_|Refusal::Index)?;
        }
        Ok(())
    }
    /// Independent numeric prestate is captured before the sole immutable Original.
    pub fn capture_user_prestate(&mut self,owner:&mut ClosedOwnedRun,profile:&LocalRehearsalProfile,
        market:Pubkey,buyer:Pubkey,source:Pubkey,minimum_floor:u64)->Result<NumericUserPrestate,Refusal>{
        self.same(owner,profile)?;
        if !self.numeric_window_done || self.tenth_done{return Err(Refusal::Order);}
        let row=self.numeric.get("ten_buys_aggregate100_step_10").ok_or(Refusal::Expectation)?.clone();
        let keys=NumericKeys::from_market(profile,market,buyer,source);
        let before=owner.observe_original_user_accounts(profile,&keys.keys,minimum_floor).map_err(|_|Refusal::Native)?;
        require_profile(owner,profile,&before,before.original().min_context_slot())?;check_pre(&row,before.original(),&keys)?;
        Ok(NumericUserPrestate{before,keys,row})
    }
    /// Bind retained observations after Page quote observation, before C1 arm.
    /// Validation uses the held originals only: no new account or lifetime read.
    pub fn bind_user_prestate(&mut self,owner:&mut ClosedOwnedRun,profile:&LocalRehearsalProfile,
        numeric:NumericUserPrestate,prepared:&n2b_intent::actual_owned::PreparedUserIntent,
        observed_unsigned:&[u8])->Result<PreparedUserCapture,Refusal>{
        self.same(owner,profile)?;
        if !self.numeric_window_done || self.tenth_done{return Err(Refusal::Order);}
        owner.validate_original_user_accounts(profile,&numeric.before).map_err(|_|Refusal::Native)?;
        owner.validate_original_user_accounts(profile,prepared.original_prestate()).map_err(|_|Refusal::Native)?;
        let before=numeric.before.original();let original=prepared.original_prestate().original();
        require_snapshot_coherence(before.account_keys(),before.snapshot(),original.account_keys(),original.snapshot())?;
        check_pre(&numeric.row,before,&numeric.keys)?;
        let message=checked_user_unsigned(prepared.original_packet(),observed_unsigned,numeric.keys.buyer)?;
        Ok(PreparedUserCapture{before:numeric.before,keys:numeric.keys,row:numeric.row,
            original_unsigned:prepared.original_packet().to_vec(),message,lifetime:vec![]})
    }
    /// No send, sign, re-buy, refreshed lifetime or replacement message here.
    /// Call after actual C5 UNKNOWN reload recovers the SAME finalized packet.
    pub fn record_tenth_browser_buy(&mut self,main:&mut NormalPairMain,prepared:PreparedUserCapture,
        signed:&[u8])->Result<(),Refusal>{
        if self.tenth_done || prepared.original_unsigned.is_empty(){return Err(Refusal::Order);}
        let checked=market_client::transaction::restore_legacy_transaction(signed,&prepared.message).map_err(|_|Refusal::Packet)?;
        let signature=checked.signature().as_ref().try_into().map_err(|_|Refusal::Packet)?;
        // The same finalized signature was awaited before journal recovery.
        // Recheck its owned receipt here before admitting numeric evidence.
        let slot={
            let (_,_,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;
            let receipt=owner.observe_original_index_transaction_receipt(profile,&signature,&Commitment::Finalized).map_err(|_|Refusal::Receipt)?;
            owner.validate_original_index_transaction_receipt(profile,&receipt).map_err(|_|Refusal::Native)?;
            let value=receipt.original().receipt().ok_or(Refusal::Receipt)?;
            finalized_receipt_slot(value)?
        };
        let market=self.market_id(prepared.keys.market)?;
        self.add("numeric-tenth-original-unsigned".into(),"instruction",&prepared.original_unsigned,
            "same-Page-C1-N2B-original-unsigned",&market,prepared.before.original().snapshot().context_slot,None)?;
        self.record_native_row(main,prepared.row,prepared.keys,prepared.before,&prepared.message,signed,signature,slot,None,prepared.lifetime)?;
        self.tenth_done=true;Ok(())
    }
    /// Arithmetic-only legacy seeded controls reuse the extracted ParityVm.
    /// They cannot satisfy current chain/direct-ingestion or selected Range.
    pub fn capture_arithmetic_rows(&mut self)->Result<(),Refusal>{
        for row in frozen_rows()?.into_iter().take(5) {
            let input=numeric_input(&row)?;let quote=check_frozen_quote(&row)?;
            let gross:u64=number(&row.value["input"]["gross_micro"])?;
            let mut vm=arithmetic_owner::ParityVm::new();if vm.market_elf_digest!=parse_digest(&self.expected.elf_digest)? {return Err(Refusal::Binding);}
            vm.seed_input(input,gross,true);
            // Existing parity's outcome0 convention is retained. The opposite
            // frozen side is mapped to selected outcome0, explicitly mechanism.
            let before=[vm.market,vm.position,vm.source,vm.vault].iter().map(|key|raw_account(key,vm.svm.get_account(key).as_ref())).collect::<Vec<_>>();
            let mut intent=[0u8;16];intent[0]=0xAC;
            let meta=vm.buy(gross,intent,"fp005-arithmetic",&row.pin.id);
            let post:state::Market=arithmetic_owner::read(&vm.svm,vm.market);
            if post.reserve_r!=input.total_micro.checked_add(input.net_micro).ok_or(Refusal::Conservation)?
                || post.outcomes[0].s!=input.supply_q64.checked_add(quote.quantity_q64).ok_or(Refusal::Conservation)?
                || post.outcomes[0].p!=quote.price_q64{return Err(Refusal::Conservation);}
            let after=[vm.market,vm.position,vm.source,vm.vault].iter().map(|key|raw_account(key,vm.svm.get_account(key).as_ref())).collect::<Vec<_>>();
            let raw=serde_json::to_vec(&json!({"schema":"fp005.sbf-arithmetic-observation/v1","class":"arithmetic_mechanism",
                "selected_admission":false,"runtime":"LiteSVM","finalized_chain_receipt":false,"signature":meta.signature.to_string(),
                "compute_units_consumed":meta.compute_units_consumed.to_string(),"logs":meta.logs,
                "fee":meta.fee.to_string(),"return_data_base64":STANDARD.encode(&meta.return_data.data)})).map_err(|_|Refusal::Receipt)?;
            let market=hex(&vm.market_id);let hash=hex(&sha(&raw));let stem=format!("arithmetic-{}",row.pin.id);
            let receipt=self.add(format!("{stem}-receipt"),"receipt",&raw,"existing-LiteSVM-arithmetic-owner",&market,0,None)?;
            // Original instruction is retained by the same numeric owner below;
            // the freeze bytes are never substituted for actual SBF packet bytes.
            let packet=vm.last_original_packet.as_ref().ok_or(Refusal::Packet)?;
            let instruction=self.add(format!("{stem}-instruction"),"instruction",packet,"existing-LiteSVM-arithmetic-owner",&market,0,Some(&hash))?;
            let pre=self.add(format!("{stem}-pre"),"account-before",&serde_json::to_vec(&before).map_err(|_|Refusal::Native)?,"existing-LiteSVM-arithmetic-owner",&market,0,Some(&hash))?;
            let post=self.add(format!("{stem}-post"),"account-after",&serde_json::to_vec(&after).map_err(|_|Refusal::Native)?,"existing-LiteSVM-arithmetic-owner",&market,0,Some(&hash))?;
            self.numeric_rows.push(json!({"id":stem,"expected_case_id":row.pin.id,"expected_class":row.pin.class,
                "expected_input_sha256":row.pin.input_sha256,"instruction_artifact_id":instruction,"receipt_artifact_id":receipt,
                "pre_artifact_ids":[pre],"post_artifact_ids":[post]}));
        }Ok(())
    }
    /// Four actual TCP responses after the same selected Buy/Claim, compared
    /// with installed source/current DATA and the existing money projector.
    pub fn capture_http_current(&mut self,main:&mut NormalPairMain,label:&str)->Result<(),Refusal>{
        let buyer=main.buyer.pubkey();
        let mut recaptured=false;
        'capture: loop {
        for(index,path)in current_routes(&buyer.to_string()).iter().enumerate(){
            let exchange=actual_http_exchange(main,path).map_err(|error|current_capture_refusal(index,CurrentCaptureStage::Wire,error))?;
            if exchange.status!=200{
                // A fail-closed current view answers 503 and is rebuilt once by the
                // explicit Root collection before any route of this capture is
                // retained; every check then runs again. Any other status refuses.
                // Since FP-080 a single forward Clock in the census anchor is
                // recaptured by the keeper itself; this stays a consumer-side net.
                if index==0 && exchange.status==503 && !recaptured {
                    recaptured=true;eprintln!("FP005_NORMAL_CURRENT_RECAPTURE ROUTE=health");
                    main.main.collect_owned_public_read_view_until(Instant::now()+Duration::from_secs(60))
                        .map_err(|_|current_capture_refusal(index,CurrentCaptureStage::Status,Refusal::Receipt))?;
                    continue 'capture;
                }
                return Err(current_capture_refusal(index,CurrentCaptureStage::Status,Refusal::Receipt));
            }
            let data=main.main.current_read_data(buyer.to_bytes())
                .map_err(|_|current_capture_refusal(index,CurrentCaptureStage::CurrentData,Refusal::Native))?;
            self.check_current_data(&data,&buyer.to_string())
                .map_err(|error|current_capture_refusal(index,CurrentCaptureStage::Binding,error))?;
            checked_http_body(path,exchange.body(),&data)
                .map_err(|error|current_capture_refusal(index,CurrentCaptureStage::Body,error))?;
            let slot=number::<u64>(&data["watermark"])?;
            self.add(format!("{label}-http-{index}"),"http-entity-body",exchange.body(),"same-actual-Main-TCP-response","",slot,None)?;
            let raw=serde_json::to_vec(&json!({"schema":"fp005.actual-http-exchange/v1","path":path,
                "request_base64":STANDARD.encode(&exchange.request),"response_wire_base64":STANDARD.encode(&exchange.wire),
                "elapsed_ms":exchange.elapsed.as_millis().to_string(),"monotonic_elapsed_ms":main.origin.elapsed().as_millis().to_string(),
                "semantic_owner_data":data})).map_err(|_|Refusal::Receipt)?;
            self.add(format!("{label}-http-{index}-exchange"),"store-json",&raw,"actual-Root-HTTP-observer","",slot,None)?;
        }
        return Ok(());
        }
    }
    fn check_current_data(&self,data:&Value,wallet:&str)->Result<(),Refusal>{
        if data["schema"]!="fp005.retained-current-read-data/v1" || data["class"]!="data-only"
            || data["native_child_pid"].as_u64()!=Some(u64::from(self.child_pid))
            || data["profile_digest"]!=self.expected.profile_digest || data["elf_digest"]!=self.expected.elf_digest
            || data["genesis"]!=self.expected.genesis || data["program"]!=ID.to_string()
            || data["run_id"]!=self.expected.run_id || data["wallet"]!=wallet
            || data["bodies"]["health"]["source_id"]!=7
            || data["bodies"]["health"]["fixture_id"]!=main_hero_fixture()
            || checked_current_health_slot(data).is_err() {return Err(Refusal::Binding);}
        Ok(())
    }
    /// A later owned Clock than the installed current bank requires either an
    /// HTTP refusal or another validated current read. It does not imply a new
    /// historical FULL cut or that the later read bank equals the Clock slot.
    pub fn capture_advanced_t_http(&mut self,main:&mut NormalPairMain,label:&str)->Result<(),Refusal>{
        let begin=Instant::now();let deadline=begin.checked_add(Duration::from_secs(30)).ok_or(Refusal::Limit)?;
        let buyer=main.buyer.pubkey();
        let before=main.main.current_read_data(buyer.to_bytes()).map_err(|_|Refusal::Native)?;
        self.check_current_data(&before,&buyer.to_string())?;
        let historical_before=number::<u64>(&before["watermark"])?;
        let current_before=number::<u64>(&before["bodies"]["health"]["context_slot"])?;
        let observed=loop {
            if Instant::now()>=deadline{return Err(Refusal::Limit);}
            let observed=main.main.observe_retained_current_context(current_before).map_err(|_|Refusal::Native)?;
            if Instant::now()>=deadline{return Err(Refusal::Limit);}
            if observed["native_child_pid"].as_u64()!=Some(u64::from(self.child_pid))
                || observed["profile_digest"]!=self.expected.profile_digest{return Err(Refusal::Binding);}
            if number::<u64>(&observed["context_slot"])? >current_before{break observed;}
            std::thread::sleep(Duration::from_millis(50));
        };
        let path="/v1/history?period=all-time";
        let exchange=actual_http_exchange(main,path)?;
        if Instant::now()>=deadline{return Err(Refusal::Limit);}
        let after=if exchange.status==200{
            let data=main.main.current_read_data(buyer.to_bytes()).map_err(|_|Refusal::Native)?;
            self.check_current_data(&data,&buyer.to_string())?;checked_http_body(path,exchange.body(),&data)?;Some(data)
        }else{None};
        let observed_slot=number::<u64>(&observed["context_slot"])?;
        let after_slots=after.as_ref().map(|data|Ok::<_,Refusal>((number::<u64>(&data["watermark"])?,
            number::<u64>(&data["bodies"]["health"]["context_slot"])?))).transpose()?;
        checked_advanced_t(exchange.status,historical_before,current_before,observed_slot,after_slots)?;
        let raw=serde_json::to_vec(&json!({"schema":"fp005.actual-main-advanced-t/v2",
            "historical_watermark_before":historical_before.to_string(),"current_context_slot_before":current_before.to_string(),
            "observed_native_clock":observed,"http_status":exchange.status,
            "historical_watermark_after":after_slots.map(|(historical,_)|historical.to_string()),
            "current_context_slot_after":after_slots.map(|(_,current)|current.to_string()),
            "held_current_view_after_http200":exchange.status==200,"clock_advanced_http503_n":usize::from(exchange.status==503),
            "request_base64":STANDARD.encode(&exchange.request),"response_wire_base64":STANDARD.encode(&exchange.wire),
            "http_elapsed_ms":exchange.elapsed.as_millis().to_string(),"observation_elapsed_ms":begin.elapsed().as_millis().to_string(),
            "monotonic_elapsed_ms":main.origin.elapsed().as_millis().to_string(),"before":before,"after":after})).map_err(|_|Refusal::Receipt)?;
        self.add(format!("{label}-advanced-t-http"),"store-json",&raw,"same-actual-Main-advanced-T-observer","",historical_before,None)?;
        Ok(())
    }
    /// After all NORMAL receipt/Page/SVG captures, keep the SAME installed
    /// financial view and listener across the actual native stop. Only a real
    /// TCP503 from its unchanged API dispatcher satisfies this control.
    pub fn capture_stopped_native_http(&mut self,main:&mut NormalPairMain)->Result<(),Refusal>{
        let buyer=main.buyer.pubkey();let path="/v1/history?period=all-time";
        let live=actual_http_exchange(main,path)?;
        if live.status!=200{return Err(Refusal::Receipt);}
        let before=main.main.current_read_data(buyer.to_bytes()).map_err(|_|Refusal::Native)?;
        self.check_current_data(&before,&buyer.to_string())?;checked_http_body(path,live.body(),&before)?;
        let address=main.main.address().map_err(|_|Refusal::Native)?;
        let receipt=main.main.stop_retained_native_with_api_held().map_err(|_|Refusal::Native)?;
        let held=main.main.current_read_data(buyer.to_bytes()).map_err(|_|Refusal::Native)?;
        checked_same_installed_view(&before,&held)?;
        let stopped=actual_http_exchange(main,path)?;
        checked_stopped_native(stopped.status,&receipt,self.child_pid,&self.expected.profile_digest,address)?;
        if main.main.current_read_data(buyer.to_bytes()).is_ok(){return Err(Refusal::Receipt);}
        let raw=serde_json::to_vec(&json!({"schema":"fp005.actual-main-stopped-native/v1",
            "before":before,"same_installed_view_held_after_stop":true,"native_stop":receipt,
            "live_http_status":live.status,"live_request_base64":STANDARD.encode(&live.request),
            "live_response_wire_base64":STANDARD.encode(&live.wire),"live_http_elapsed_ms":live.elapsed.as_millis().to_string(),
            "http_status":stopped.status,"request_base64":STANDARD.encode(&stopped.request),
            "response_wire_base64":STANDARD.encode(&stopped.wire),"http_elapsed_ms":stopped.elapsed.as_millis().to_string(),
            "monotonic_elapsed_ms":main.origin.elapsed().as_millis().to_string(),"financial_current200_n":0,
            "http503_n":1,"api_current_view_withdrawn":true})).map_err(|_|Refusal::Receipt)?;
        self.add("after-all-normal-captures-stopped-native-http".into(),"store-json",&raw,
            "same-actual-Main-native-stop-and-HTTP-observer","",number::<u64>(&before["watermark"])?,None)?;
        Ok(())
    }
    /// Values come from the independently existing monetary projector. The
    /// collector copies exact amounts; it never recalculates payout or ROI.
    pub fn capture_accounting(&mut self,main:&mut NormalPairMain,label:&str)->Result<(),Refusal>{
        let (runner,_,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;self.same(owner,profile)?;
        let accounting=runner.store().index_accounting().map_err(|_|Refusal::Index)?;
        let positions=accounting.positions.iter().map(|((market,buyer),position)|json!({
            "market":hex(market),"buyer":b58(buyer),"gross":position.gross.to_string(),"paid":position.paid.to_string(),
            "entitlement":position.entitlement.to_string(),"claimable":position.claimable.to_string(),
            "cashback":position.cashback_accrued.to_string(),"winnings":position.winnings.to_string(),
            "refund":position.refund.to_string(),"delivered":position.delivered,
            "profit":position.profit.map(|amount|json!({"negative":amount.negative,"magnitude":amount.magnitude.to_string()})),
            "roi":position.roi.as_ref().map(|roi|json!({"negative":roi.numerator.negative,
                "numerator":roi.numerator.magnitude.to_string(),"denominator":roi.denominator.to_string()}))})).collect::<Vec<_>>();
        let referrers=accounting.referrers.iter().map(|(wallet,amount)|json!({"wallet":b58(wallet),"accrued":amount.accrued.to_string(),
            "paid":amount.paid.to_string(),"claimable":amount.claimable.to_string(),"separate_from_position_profit":true})).collect::<Vec<_>>();
        let raw=serde_json::to_vec(&json!({"schema":"fp005.actual-independent-accounting/v1","as_of":accounting.as_of.to_string(),
            "coverage_available":accounting.availability.is_available(),"positions":positions,"referrers":referrers})).map_err(|_|Refusal::Index)?;
        self.add(format!("{label}-accounting"),"store-json",&raw,"existing-accounting-projector","",accounting.as_of,None)?;Ok(())
    }
    /// Consume collected public DATA after the same95min instance. Finalizer
    /// must add actual typed family/export/cleanup evidence and validate_model;
    /// these parts cannot issue OwnedCompletionWitness or local readiness.
    pub fn finish(self)->Result<CollectedNativeArtifacts,Refusal>{
        if self.next_due!=9 || !self.numeric_window_done || !self.tenth_done{return Err(Refusal::MissingTenthBrowserBuy);}
        if self.numeric_rows.len()!=16 || self.mechanism_families.is_none(){return Err(Refusal::Expectation);}
        if ["after-buy-full55","after-claim-final"].iter().any(|label|
            (0..4).any(|index|!self.ids.contains(&format!("{label}-http-{index}-exchange"))))
            || !self.ids.contains("after-buy-full55-advanced-t-http")
            || !self.ids.contains("after-all-normal-captures-stopped-native-http"){return Err(Refusal::Receipt);}
        Ok(CollectedNativeArtifacts{expected:self.expected,artifacts:self.artifacts,numeric_rows:self.numeric_rows,observations:self.observations,market_bindings:self.market_bindings})
    }
}

/// NORMAL S1: `reads` actual `/markets` TCP reads through the existing
/// collector observer. Each read follows its own explicit Root collection, as
/// every collector HTTP capture does: an idle Main tick withdraws the public
/// view and reinstalls it only once the collector is activated (after the
/// first signed FIRST), so before that a plain wait would read HTTP 503.
/// Returns client elapsed DATA only; keeper prints its own per-read breakdown.
/// One explicit Root collection, then `reads` browser-like polls through the
/// SAME Main with at least one due idle tick between them, as for a browser
/// before the first buy: no tick may withdraw the view (FP-058 step 4).
pub(crate) fn probe_markets(main:&mut NormalPairMain,reads:usize)->Result<Vec<Duration>,Refusal>{
    let mut elapsed=Vec::with_capacity(reads);
    let collect=Instant::now();
    main.main.collect_owned_public_read_view().map_err(|_|Refusal::Index)?;
    eprintln!("FP005_NORMAL_MARKETS_PROBE_COLLECT COLLECT_MS={}",collect.elapsed().as_millis());
    for index in 0..reads {
        let exchange=actual_http_exchange_within(main,"/markets",NORMAL_S1_PROBE_OBSERVATION_TIMEOUT)?;
        eprintln!("FP005_NORMAL_MARKETS_PROBE INDEX={index} STATUS={} CLIENT_MS={} MONOTONIC_MS={}",
            exchange.status,exchange.elapsed.as_millis(),main.origin.elapsed().as_millis());
        if exchange.status!=200{return Err(Refusal::Receipt);}
        elapsed.push(exchange.elapsed);
        let pause=Instant::now();
        while pause.elapsed()<NORMAL_S1_PROBE_IDLE_PUMP {
            main.main.serve_ready().map_err(|_|Refusal::Native)?;
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    Ok(elapsed)
}
/// One diagnostic outside the n=20 latency cohort. A connected local socket
/// waits while the SAME Main executes an actual collector tick.
#[cfg(feature="fp005-custody-controls")]
pub(crate) struct MarketsOverlapSample {
    pub(crate) port:u16,
    pub(crate) client:Duration,
    pub(crate) tick:Duration,
    pub(crate) post_connect_accept:Duration,
    pub(crate) post_write_accept:Duration,
    pub(crate) tick_begin_from_origin:Duration,
    pub(crate) connect_done_from_origin:Duration,
    pub(crate) write_done_from_origin:Duration,
    pub(crate) tick_done_from_origin:Duration,
    pub(crate) accept_from_origin:Duration,
}
#[cfg(feature="fp005-custody-controls")]
pub(crate) enum MarketsOverlapOutcome {
    Qualified(MarketsOverlapSample),
    Unknown(&'static str),
}
#[cfg(feature="fp005-custody-controls")]
fn qualified_overlap_intervals(tick_begin:Instant,tick_done:Instant,connect_done:Instant,
    write_done:Instant,accept_at:Instant,peer:std::net::SocketAddr,client:std::net::SocketAddr)
    ->Option<(Duration,Duration)> {
    if peer!=client || !(tick_begin<=connect_done && connect_done<=write_done
        && write_done<tick_done && tick_done<=accept_at) {return None;}
    Some((accept_at.checked_duration_since(connect_done)?,
        accept_at.checked_duration_since(write_done)?))
}
#[cfg(feature="fp005-custody-controls")]
fn spawn_then_arm_overlap<T>(
    spawn:impl FnOnce()->std::io::Result<std::thread::JoinHandle<T>>,
    arm:impl FnOnce()->Result<(),Refusal>,
    cleanup:impl FnOnce(std::thread::JoinHandle<T>),
)->Result<Result<std::thread::JoinHandle<T>,MarketsOverlapOutcome>,Refusal> {
    let worker=match spawn(){
        Ok(worker)=>worker,
        Err(_)=>return Ok(Err(MarketsOverlapOutcome::Unknown("worker-spawn"))),
    };
    if let Err(error)=arm(){cleanup(worker);return Err(error);}
    Ok(Ok(worker))
}
#[cfg(feature="fp005-custody-controls")]
pub(crate) fn probe_markets_collector_overlap(main:&mut NormalPairMain)
    ->Result<MarketsOverlapOutcome,Refusal> {
    use std::io::{Read,Write};
    use std::net::TcpStream;
    use std::sync::{Arc,mpsc,atomic::{AtomicBool,Ordering}};
    enum ProbeDriveError {Main(Refusal),Observer(&'static str)}
    let address=main.main.address().map_err(|_|Refusal::Native)?;
    if !address.ip().is_loopback(){return Ok(MarketsOverlapOutcome::Unknown("non-loopback"));}
    let (signal_tx,signal_rx)=mpsc::channel();
    let (stamp_tx,stamp_rx)=mpsc::channel();
    let cancel=Arc::new(AtomicBool::new(false));
    let worker_cancel=cancel.clone();
    let worker=match spawn_then_arm_overlap(||std::thread::Builder::new()
        .name("fp005-markets-overlap".into()).spawn(move ||->Result<ActualHttpExchange,Refusal> {
        signal_rx.recv_timeout(Duration::from_secs(10)).map_err(|_|Refusal::Limit)?;
        if worker_cancel.load(Ordering::Relaxed){return Err(Refusal::Limit);}
        let timeout=NORMAL_S1_PROBE_OBSERVATION_TIMEOUT;
        let begin=Instant::now();
        let deadline=begin.checked_add(timeout).ok_or(Refusal::Limit)?;
        let request=actual_get_request(address,"/markets");
        let mut client=TcpStream::connect_timeout(&address,Duration::from_secs(2)).map_err(|_|Refusal::Native)?;
        let connect_done=Instant::now();
        let client_address=client.local_addr().map_err(|_|Refusal::Native)?;
        client.set_write_timeout(Some(Duration::from_secs(2))).map_err(|_|Refusal::Native)?;
        client.write_all(&request).map_err(|_|Refusal::Native)?;
        let write_done=Instant::now();
        stamp_tx.send((client_address,connect_done,write_done)).map_err(|_|Refusal::Order)?;
        client.set_nonblocking(true).map_err(|_|Refusal::Native)?;
        let mut wire=Vec::new();let mut chunk=[0u8;8192];
        loop {
            if worker_cancel.load(Ordering::Relaxed) || Instant::now()>=deadline{return Err(Refusal::Limit);}
            match client.read(&mut chunk){
                Ok(0)=>break,
                Ok(n)=>{if wire.len().checked_add(n).is_none_or(|n|n>1_048_576){return Err(Refusal::Limit);}
                    wire.extend_from_slice(&chunk[..n]);},
                Err(e)if e.kind()==std::io::ErrorKind::WouldBlock=>std::thread::sleep(Duration::from_millis(2)),
                Err(_)=>return Err(Refusal::Native),
            }
        }
        checked_actual_http_wire(begin,request,wire,timeout)
    }),||main.main.arm_normal_idle_probe(signal_tx).map_err(|_|Refusal::Native),
        |worker|{let _=worker.join();})? {
        Ok(worker)=>worker,
        Err(outcome)=>return Ok(outcome),
    };
    let Some(deadline)=Instant::now().checked_add(NORMAL_S1_PROBE_OBSERVATION_TIMEOUT) else {
        cancel.store(true,Ordering::Relaxed);
        let _=worker.join();
        return Ok(MarketsOverlapOutcome::Unknown("clock"));
    };
    let driven=(||->Result<((Instant,Instant),(std::net::SocketAddr,Instant),(std::net::SocketAddr,Instant,Instant)),ProbeDriveError>{
        let mut span=None;
        let mut unrelated=0usize;
        let mut client_stamp=None;
        loop {
            if Instant::now()>=deadline{return Err(ProbeDriveError::Observer("deadline"));}
            let handled=main.main.serve_ready().map_err(|_|ProbeDriveError::Main(Refusal::Native))?;
            if let Some(value)=main.main.take_normal_tick_span().map_err(|_|ProbeDriveError::Main(Refusal::Native))? {span=Some(value);}
            if handled {
                let accepted=main.main.take_normal_accept_stamp().map_err(|_|ProbeDriveError::Main(Refusal::Native))?
                    .ok_or(ProbeDriveError::Observer("missing-accept"))?;
                // An unrelated request can arrive before the first tick. Do
                // not wait for the worker stamp here: the worker is still
                // waiting for that tick's one-shot signal.
                if span.is_none() {
                    unrelated+=1;
                    if unrelated>4{return Err(ProbeDriveError::Observer("unrelated-requests"));}
                    continue;
                }
                if client_stamp.is_none(){
                    client_stamp=Some(stamp_rx.recv_timeout(Duration::from_secs(2))
                        .map_err(|_|ProbeDriveError::Observer("worker-stamp"))?);
                }
                let stamp=client_stamp.ok_or(ProbeDriveError::Observer("worker-stamp"))?;
                if accepted.0!=stamp.0 {
                    unrelated+=1;
                    if unrelated>4{return Err(ProbeDriveError::Observer("peer-mismatch"));}
                    continue;
                }
                return Ok((span.ok_or(ProbeDriveError::Observer("missing-tick"))?,accepted,stamp));
            }
            if worker.is_finished(){return Err(ProbeDriveError::Observer("worker-finished"));}
            std::thread::sleep(Duration::from_millis(2));
        }
    })();
    if driven.is_err(){cancel.store(true,Ordering::Relaxed);}
    let worker_result=worker.join();
    let ((tick_begin,tick_done),(peer,accept_at),(client_address,connect_done,write_done))=match driven {
        Ok(value)=>value,
        Err(ProbeDriveError::Main(error))=>return Err(error),
        Err(ProbeDriveError::Observer(reason))=>return Ok(MarketsOverlapOutcome::Unknown(reason)),
    };
    let exchange=match worker_result {
        Ok(Ok(exchange))=>exchange,
        _=>return Ok(MarketsOverlapOutcome::Unknown("worker-result")),
    };
    if exchange.status!=200 {return Ok(MarketsOverlapOutcome::Unknown("status"));}
    let Some((post_connect_accept,post_write_accept))=qualified_overlap_intervals(
        tick_begin,tick_done,connect_done,write_done,accept_at,peer,client_address) else {
        return Ok(MarketsOverlapOutcome::Unknown("timeline-or-peer"));
    };
    let Some((tick_begin_from_origin,connect_done_from_origin,write_done_from_origin,tick_done_from_origin,accept_from_origin))=
        tick_begin.checked_duration_since(main.origin).zip(connect_done.checked_duration_since(main.origin))
            .zip(write_done.checked_duration_since(main.origin)).zip(tick_done.checked_duration_since(main.origin))
            .zip(accept_at.checked_duration_since(main.origin))
            .map(|((((tick,connect),write),done),accept)|(tick,connect,write,done,accept)) else {
        return Ok(MarketsOverlapOutcome::Unknown("origin"));
    };
    Ok(MarketsOverlapOutcome::Qualified(MarketsOverlapSample {
        port:client_address.port(),client:exchange.elapsed,tick:tick_done.duration_since(tick_begin),
        post_connect_accept,post_write_accept,
        tick_begin_from_origin,connect_done_from_origin,write_done_from_origin,
        tick_done_from_origin,accept_from_origin,
    }))
}
#[cfg(all(test,feature="fp005-custody-controls"))]
mod overlap_qualification_tests {
    use super::*;
    #[test]
    fn failed_worker_spawn_never_arms_the_probe() {
        let armed=std::cell::Cell::new(false);
        let outcome=spawn_then_arm_overlap(
            ||Err::<std::thread::JoinHandle<()>,_>(std::io::Error::from(std::io::ErrorKind::Other)),
            ||{armed.set(true);Ok(())},
            |_|panic!("no worker exists to clean up"),
        ).unwrap();
        assert!(matches!(outcome,Err(MarketsOverlapOutcome::Unknown("worker-spawn"))));
        assert!(!armed.get(),"observer-only spawn failure must leave Main unchanged");
    }
    #[test]
    fn failed_arm_joins_an_already_started_worker() {
        let finished=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_finished=finished.clone();
        let joined=std::cell::Cell::new(false);
        let outcome=spawn_then_arm_overlap(
            ||std::thread::Builder::new().spawn(move ||worker_finished.store(true,std::sync::atomic::Ordering::SeqCst)),
            ||Err(Refusal::Native),
            |worker|{worker.join().unwrap();joined.set(true);},
        );
        assert!(matches!(outcome,Err(Refusal::Native)));
        assert!(joined.get(),"failed arm must invoke worker cleanup exactly once");
        assert!(finished.load(std::sync::atomic::Ordering::SeqCst),"failed arm must reap diagnostic worker");
    }
    #[test]
    fn accepts_only_exact_peer_and_post_write_tick_overlap() {
        let base=Instant::now();
        let at=|ms|base+Duration::from_millis(ms);
        let client="127.0.0.1:43111".parse().unwrap();
        let foreign="127.0.0.2:43111".parse().unwrap();
        assert_eq!(qualified_overlap_intervals(at(0),at(20),at(1),at(2),at(21),client,client),
            Some((Duration::from_millis(20),Duration::from_millis(19))));
        assert_eq!(qualified_overlap_intervals(at(0),at(20),at(1),at(2),at(21),foreign,client),None);
        assert_eq!(qualified_overlap_intervals(at(0),at(20),at(21),at(22),at(23),client,client),None);
        assert_eq!(qualified_overlap_intervals(at(0),at(20),at(1),at(2),at(19),client,client),None);
        assert_eq!(qualified_overlap_intervals(at(0),at(20),at(1),at(2),at(1),client,client),None);
    }
}
/// Longer than the Main's one-second idle tick period.
const NORMAL_S1_PROBE_IDLE_PUMP:Duration=Duration::from_millis(1200);

fn main_hero_fixture()->String {(1u64<<63).to_string()}
fn checked_current_health_slot(data:&Value)->Result<(),Refusal>{
    let historical=number::<u64>(&data["watermark"]).map_err(|_|Refusal::Binding)?;
    let current=number::<u64>(&data["bodies"]["health"]["context_slot"]).map_err(|_|Refusal::Binding)?;
    if current<historical || data["bodies"]["health"]["finalized_current"]!=true {return Err(Refusal::Binding);}
    Ok(())
}
#[derive(Clone,Copy)]
enum CurrentCaptureStage {Wire,Status,CurrentData,Binding,Body}
impl CurrentCaptureStage {
    fn label(self)->&'static str {match self {
        Self::Wire=>"wire",Self::Status=>"status",Self::CurrentData=>"current-data",
        Self::Binding=>"binding",Self::Body=>"body",
    }}
}
fn current_capture_refusal(index:usize,stage:CurrentCaptureStage,error:Refusal)->Refusal {
    let route=["health","markets","history","portfolio"][index];
    eprintln!("FP005_NORMAL_CURRENT_REFUSAL ROUTE={route} STAGE={} CLASS={error:?}",stage.label());
    error
}
fn current_routes(wallet:&str)->[String;4] {
    ["/health".into(),"/markets".into(),"/v1/history?period=all-time".into(),
        format!("/v1/wallets/{wallet}/portfolio?period=all-time")]
}
struct ActualHttpExchange {status:u16,request:Vec<u8>,wire:Vec<u8>,body_offset:usize,elapsed:Duration}
impl ActualHttpExchange {fn body(&self)->&[u8]{&self.wire[self.body_offset..]}}
// Test-only capture cap; elapsed DATA never qualifies the production two-second budget.
const NORMAL_HTTP_TEST_OBSERVATION_TIMEOUT:Duration=Duration::from_secs(10);
/// Existing collector TCP/framing path, shared by positive and advanced-T.
/// No in-process response or synthetic transport can enter this observer.
fn actual_http_exchange(main:&mut NormalPairMain,path:&str)->Result<ActualHttpExchange,Refusal>{
    actual_http_exchange_within(main,path,NORMAL_HTTP_TEST_OBSERVATION_TIMEOUT)
}
/// The S1 probe MEASURES the read; its cap only bounds a hung observer and
/// must not refuse a slow but complete response (baseline 19 s at nofile 1M).
const NORMAL_S1_PROBE_OBSERVATION_TIMEOUT:Duration=Duration::from_secs(120);
fn actual_get_request(address:std::net::SocketAddr,path:&str)->Vec<u8> {
    format!("GET {path} HTTP/1.1\r\nHost: {address}\r\nOrigin: http://127.0.0.1:4173\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\nConnection: close\r\n\r\n").into_bytes()
}
fn actual_http_exchange_within(main:&mut NormalPairMain,path:&str,timeout:Duration)->Result<ActualHttpExchange,Refusal>{
    use std::io::{Read,Write};use std::net::TcpStream;
    let address=main.main.address().map_err(|_|Refusal::Native)?;
    if !address.ip().is_loopback(){return Err(Refusal::Binding);}
    let begin=Instant::now();let deadline=begin.checked_add(timeout).ok_or(Refusal::Limit)?;
    let request_transport_deadline=begin.checked_add(Duration::from_secs(2)).ok_or(Refusal::Limit)?;
    let request=actual_get_request(address,path);
    let mut client=TcpStream::connect_timeout(&address,Duration::from_secs(2).min(request_transport_deadline.saturating_duration_since(Instant::now()))).map_err(|_|Refusal::Native)?;
    client.set_nonblocking(true).map_err(|_|Refusal::Native)?;
    let mut sent=0;let mut wire=Vec::new();let mut chunk=[0u8;8192];
    loop {
        if Instant::now()>=deadline{return Err(Refusal::Limit);}
        if sent<request.len() && Instant::now()>=request_transport_deadline{return Err(Refusal::Limit);}
        if sent<request.len(){match client.write(&request[sent..]) {Ok(0)=>return Err(Refusal::Native),Ok(n)=>sent+=n,
            Err(e)if e.kind()==std::io::ErrorKind::WouldBlock=>{},Err(_)=>return Err(Refusal::Native)}}
        // Once this response has bytes, only drain its stream. Another Main
        // tick could replace the installed cut before semantic DATA is copied.
        if wire.is_empty(){main.main.serve_ready().map_err(|_|Refusal::Native)?;}
        match client.read(&mut chunk){Ok(0)=>break,Ok(n)=>{if wire.len().checked_add(n).is_none_or(|n|n>1_048_576){return Err(Refusal::Limit);}wire.extend_from_slice(&chunk[..n]);},
            Err(e)if e.kind()==std::io::ErrorKind::WouldBlock=>std::thread::sleep(Duration::from_millis(2)),Err(_)=>return Err(Refusal::Native)}
    }
    checked_actual_http_wire(begin,request,wire,timeout)
}
fn checked_actual_http_wire(begin:Instant,request:Vec<u8>,wire:Vec<u8>,timeout:Duration)
    ->Result<ActualHttpExchange,Refusal>{
    let elapsed=begin.elapsed();
    let end=wire.windows(4).position(|bytes|bytes==b"\r\n\r\n").ok_or(Refusal::Receipt)?;
    let head=std::str::from_utf8(&wire[..end]).map_err(|_|Refusal::Receipt)?;
    let status=head.lines().next().and_then(|line|line.strip_prefix("HTTP/1.1 "))
        .and_then(|line|line.split_once(' ')).and_then(|(code,_)|code.parse::<u16>().ok()).ok_or(Refusal::Receipt)?;
    let lengths=head.lines().skip(1).filter_map(|line|line.split_once(':')).filter(|(name,_)|name.eq_ignore_ascii_case("Content-Length"))
        .map(|(_,value)|value.trim().parse::<usize>().map_err(|_|Refusal::Receipt)).collect::<Result<Vec<_>,_>>()?;
    if lengths.len()!=1 || lengths[0]!=wire.len()-end-4 || elapsed>=timeout{return Err(Refusal::Receipt);}
    Ok(ActualHttpExchange{status,request,wire,body_offset:end+4,elapsed})
}
/// Compare DATA with the already admitted existing source/money consumers;
/// only read-snapshot cursor identity/expiry are ephemeral transport fields.
fn checked_http_body(path:&str,raw:&[u8],data:&Value)->Result<(),Refusal>{
    let key=if path=="/health"{"health"}else if path=="/markets"{"markets"}
        else if path=="/v1/history?period=all-time"{"history"}
        else if path==format!("/v1/wallets/{}/portfolio?period=all-time",data["wallet"].as_str().ok_or(Refusal::Binding)?) {"portfolio"}
        else{return Err(Refusal::Binding)};
    let mut actual:Value=serde_json::from_slice(raw).map_err(|_|Refusal::Receipt)?;
    let mut expected=data["bodies"].get(key).cloned().ok_or(Refusal::Binding)?;
    if matches!(key,"history"|"portfolio") {
        for page in [&mut actual,&mut expected] {
            if page["commitment"]!="finalized" || page["as_of"]!=data["watermark"] {return Err(Refusal::Receipt);}
            parse_digest(page["snapshot_id"].as_str().ok_or(Refusal::Receipt)?)?;
            number::<u64>(&page["expires_at"])?;
            let fields=page.as_object_mut().ok_or(Refusal::Receipt)?;
            fields.remove("snapshot_id");fields.remove("expires_at");
        }
    }
    if actual!=expected{return Err(Refusal::Receipt);}Ok(())
}
/// Repeated reads of the SAME installed view regenerate only cursor identity
/// and expiry. Reuse the existing HTTP-page checker before comparing all DATA.
fn checked_same_installed_view(before:&Value,held:&Value)->Result<(),Refusal>{
    let wallet=before["wallet"].as_str().ok_or(Refusal::Binding)?;
    let mut same=held.clone();
    for (key,path) in [("history","/v1/history?period=all-time".to_owned()),
        ("portfolio",format!("/v1/wallets/{wallet}/portfolio?period=all-time"))] {
        let raw=serde_json::to_vec(&held["bodies"][key]).map_err(|_|Refusal::Receipt)?;
        checked_http_body(&path,&raw,before)?;
        for field in ["snapshot_id","expires_at"] {
            same["bodies"][key][field]=before["bodies"][key][field].clone();
        }
    }
    if same!=*before{return Err(Refusal::Binding);}Ok(())
}
fn checked_advanced_t(status:u16,historical_before:u64,current_before:u64,
    observed_slot:u64,after:Option<(u64,u64)>)->Result<(),Refusal>{
    if current_before<historical_before || observed_slot<=current_before{return Err(Refusal::Receipt);}
    match (status,after) {
        (503,None)=>Ok(()),
        (200,Some((historical,current))) if historical>=historical_before && current>=historical=>Ok(()),
        _=>Err(Refusal::Receipt),
    }
}
fn checked_stopped_native(status:u16,receipt:&Value,child:u32,profile:&str,address:std::net::SocketAddr)->Result<(),Refusal>{
    if status!=503 || receipt["schema"]!="fp005.retained-native-stop-data/v1" || receipt["class"]!="data-only"
        || receipt["native_child_pid"].as_u64()!=Some(u64::from(child)) || receipt["profile_digest"]!=profile
        || receipt["api_address"]!=address.to_string() || receipt["native_stop_completed"]!=true
        || receipt["native_waited"]!=true || receipt["registered_group_closed"]!=true
        || receipt["observer_probes_closed"]!=true || receipt["api_listener_held"]!=true{return Err(Refusal::Receipt);}
    Ok(())
}
#[cfg(test)]
mod stopped_native_http_controls {
    use super::*;
    fn receipt()->Value {json!({"schema":"fp005.retained-native-stop-data/v1","class":"data-only",
        "native_child_pid":42,"profile_digest":"11".repeat(32),"api_address":"127.0.0.1:8090",
        "native_stop_completed":true,"native_waited":true,"registered_group_closed":true,
        "observer_probes_closed":true,"api_listener_held":true})}
    #[test] fn stopped_native_503_requires_original_closure_data(){
        assert!(checked_stopped_native(503,&receipt(),42,&"11".repeat(32),"127.0.0.1:8090".parse().unwrap()).is_ok());
    }
    #[test] fn stopped_native_stale200_or_incomplete_receipt_refuses(){
        for status in [200,404,500] {assert_eq!(checked_stopped_native(status,&receipt(),42,&"11".repeat(32),
            "127.0.0.1:8090".parse().unwrap()),Err(Refusal::Receipt));}
        for field in ["native_stop_completed","native_waited","registered_group_closed","observer_probes_closed","api_listener_held"] {
            for value in [Value::Null,json!(false),json!("true")] {let mut wrong=receipt();wrong[field]=value;
                assert_eq!(checked_stopped_native(503,&wrong,42,&"11".repeat(32),"127.0.0.1:8090".parse().unwrap()),Err(Refusal::Receipt));}
        }
    }
    #[test] fn stopped_native_foreign_holder_refuses(){
        for (field,value) in [("native_child_pid",json!(43)),("profile_digest",json!("22".repeat(32))),
            ("api_address",json!("127.0.0.1:8091")),("schema",json!("caller-json")),("class",json!("capability"))] {
            let mut wrong=receipt();wrong[field]=value;
            assert_eq!(checked_stopped_native(503,&wrong,42,&"11".repeat(32),"127.0.0.1:8090".parse().unwrap()),Err(Refusal::Receipt));
        }
    }
}
#[cfg(test)]
mod http_current_controls {
    use super::*;
    fn fixture()->Value {
        let page=json!({"snapshot_id":"11".repeat(32),"expires_at":"900","commitment":"finalized","as_of":"42",
            "coverage":{"complete":true,"origin_admitted":true,"unknown_reasons":[]},"rows":[{"paid":"3","entitlement":"4"}]});
        let health=json!({"schema_version":1,"source_id":7,"fixture_id":main_hero_fixture(),"cursor":{"seq":"7"},
            "context_slot":"42","finalized_current":true});
        json!({"wallet":"public-wallet","watermark":"42","bodies":{"health":health,"markets":{"markets":[]},"history":page,"portfolio":page}})
    }
    #[test] fn current_bank_covers_historical_watermark_without_rewriting_financial_as_of(){
        let mut data=fixture();
        data["bodies"]["health"]["context_slot"]=json!("43");
        assert_eq!(data["bodies"]["history"]["as_of"],"42");
        assert!(checked_current_health_slot(&data).is_ok());
        assert!(checked_http_body("/v1/history?period=all-time",
            &serde_json::to_vec(&data["bodies"]["history"]).unwrap(),&data).is_ok());
        data["bodies"]["health"]["context_slot"]=json!("41");
        assert_eq!(checked_current_health_slot(&data),Err(Refusal::Binding));
        data["bodies"]["health"]["context_slot"]=json!("bad");
        assert_eq!(checked_current_health_slot(&data),Err(Refusal::Binding));
        data["bodies"]["health"]["context_slot"]=json!("43");
        data["bodies"]["health"]["finalized_current"]=json!(false);
        assert_eq!(checked_current_health_slot(&data),Err(Refusal::Binding));
    }
    #[test] fn current_routes_include_all_four_owners(){
        assert_eq!(current_routes("public-wallet"),["/health","/markets","/v1/history?period=all-time",
            "/v1/wallets/public-wallet/portfolio?period=all-time"].map(str::to_owned));
    }
    #[test] fn semantic_money_and_finality_substitution_refuses(){
        let data=fixture();let expected=&data["bodies"]["history"];
        assert!(checked_http_body("/v1/history?period=all-time",&serde_json::to_vec(expected).unwrap(),&data).is_ok());
        for field in ["commitment","as_of","rows","coverage"] {
            let mut wrong=expected.clone();wrong[field]=match field {"commitment"=>json!("confirmed"),"as_of"=>json!("41"),
                "rows"=>json!([{"paid":"4","entitlement":"4"}]),_=>json!({"complete":false})};
            assert!(checked_http_body("/v1/history?period=all-time",&serde_json::to_vec(&wrong).unwrap(),&data).is_err());
        }
    }
    #[test] fn semantic_source_substitution_refuses(){
        let data=fixture();let expected=&data["bodies"]["health"];
        assert!(checked_http_body("/health",&serde_json::to_vec(expected).unwrap(),&data).is_ok());
        for field in ["source_id","fixture_id","context_slot","finalized_current"] {
            let mut wrong=expected.clone();wrong[field]=Value::Null;
            assert!(checked_http_body("/health",&serde_json::to_vec(&wrong).unwrap(),&data).is_err());
        }
    }
    #[test] fn only_snapshot_cursor_fields_may_differ(){
        let data=fixture();let mut body=data["bodies"]["portfolio"].clone();
        body["snapshot_id"]=json!("22".repeat(32));body["expires_at"]=json!("901");
        let path="/v1/wallets/public-wallet/portfolio?period=all-time";
        assert!(checked_http_body(path,&serde_json::to_vec(&body).unwrap(),&data).is_ok());
        body["paid"]=json!("invented");assert!(checked_http_body(path,&serde_json::to_vec(&body).unwrap(),&data).is_err());
    }
    #[test] fn retained_read_regenerated_metadata_preserves_same_installed_view(){
        let before=fixture();let mut held=fixture();
        held["bodies"]["history"]["snapshot_id"]=json!("22".repeat(32));
        held["bodies"]["history"]["expires_at"]=json!("901");
        held["bodies"]["portfolio"]["snapshot_id"]=json!("33".repeat(32));
        held["bodies"]["portfolio"]["expires_at"]=json!("902");
        assert!(checked_same_installed_view(&before,&held).is_ok());
        assert!(checked_same_installed_view(&before,&before).is_ok());
    }
    #[test] fn retained_read_body_and_holder_substitution_refuses(){
        let before=fixture();
        for (field,value) in [("wallet",json!("other-wallet")),("watermark",json!("43")),
            ("native_child_pid",json!(43)),("profile_digest",json!("22".repeat(32))),
            ("class",json!("capability")),("unexpected_root_field",json!(true))] {
            let mut held=fixture();held[field]=value;
            assert!(checked_same_installed_view(&before,&held).is_err(),"{field}");
        }
        for (key,field,value) in [("health","source_id",json!(8)),("health","finalized_current",json!(false)),
            ("markets","markets",json!([{"unknown":true}])),("history","rows",json!([{"paid":"4","entitlement":"4"}])),
            ("portfolio","rows",json!([{"paid":"3","entitlement":"5"}])),("history","commitment",json!("confirmed")),
            ("portfolio","commitment",json!("confirmed")),("history","as_of",json!("41")),
            ("portfolio","as_of",json!("41")),("history","coverage",json!({"complete":false})),
            ("portfolio","coverage",json!({"complete":false})),("history","unexpected_page_field",json!(true))] {
            let mut held=fixture();held["bodies"][key][field]=value;
            assert!(checked_same_installed_view(&before,&held).is_err(),"{key}/{field}");
        }
    }
    #[test] fn retained_read_malformed_metadata_refuses(){
        let before=fixture();
        for key in ["history","portfolio"] {
            for field in ["snapshot_id","expires_at"] {
                let values=if field=="snapshot_id" {vec![Value::Null,json!(42),json!("11".repeat(31)),
                    json!("AB".repeat(32)),json!("gg".repeat(32))]}
                    else {vec![Value::Null,json!(900),json!("-1"),json!("18446744073709551616"),json!("NaN")]};
                for value in values {
                    let mut wrong=fixture();wrong["bodies"][key][field]=value;
                    assert!(checked_same_installed_view(&before,&wrong).is_err(),"held {key}/{field}");
                    assert!(checked_same_installed_view(&wrong,&before).is_err(),"before {key}/{field}");
                    assert!(checked_same_installed_view(&wrong,&wrong).is_err(),"both {key}/{field}");
                }
            }
        }
    }
    #[test] fn advanced_clock_requires_validated_current_or_refusal(){
        assert!(checked_advanced_t(503,42,43,44,None).is_ok());
        // Native current may remain 43 while the observed finalized Clock is 44;
        // the historical FULL remains 42 and all existing read checks still run.
        assert!(checked_advanced_t(200,42,43,44,Some((42,43))).is_ok());
        assert!(checked_advanced_t(200,42,43,44,Some((43,43))).is_ok());
        for (historical_before,current_before,observed,status,after) in [
            (42,43,43,200,Some((42,43))), // Clock did not advance past current.
            (42,43,42,503,None),
            (44,43,45,200,Some((44,45))), // Before bank is below historical FULL.
            (42,43,44,200,Some((41,43))), // Historical watermark regressed.
            (42,43,44,200,Some((44,43))), // After bank is below historical FULL.
            (42,43,44,200,None),(42,43,44,503,Some((42,43))),(42,43,44,404,None),
        ] {
            assert_eq!(checked_advanced_t(status,historical_before,current_before,observed,after),Err(Refusal::Receipt));
        }
    }
    #[test] fn advanced_clock_can_keep_valid_historical_financial_cut(){
        let mut data=fixture();
        data["bodies"]["health"]["context_slot"]=json!("43");
        assert!(checked_current_health_slot(&data).is_ok());
        assert!(checked_http_body("/v1/history?period=all-time",
            &serde_json::to_vec(&data["bodies"]["history"]).unwrap(),&data).is_ok());
        let observed_clock=44;
        assert!(checked_advanced_t(200,42,43,observed_clock,Some((42,43))).is_ok());
    }
}

/// Read-only semantic DATA issued by this existing held collector. Component
/// keys never stand for source, money, signing or completion capabilities.
struct CollectedMechanismFamilies {evidence:mechanism_owner::MechanismFamilyEvidence,range_id:String,void_id:String}
pub struct RetainedFamilyComponents { components:BTreeMap<String,BTreeMap<String,Vec<String>>>,hero_position:Value }
pub fn frozen_family_requirements()->Result<Value,Refusal>{
    if hex(&sha(FROZEN))!=FROZEN_SHA{return Err(Refusal::Expectation);}
    let input:Value=serde_json::from_slice(FROZEN).map_err(|_|Refusal::Expectation)?;
    if input["cases"].as_array().is_none_or(|rows|rows.len()!=12){return Err(Refusal::Expectation);}
    Ok(input["cases"].clone())
}
impl RetainedFamilyComponents {
    pub fn into_components(self)->BTreeMap<String,BTreeMap<String,Vec<String>>>{self.components}
    pub fn hero_position(&self)->&Value{&self.hero_position}
}
pub struct PreparedClaimFamily {before:OwnedOriginalUserAccounts,keys:NumericKeys,
    message:Message,projected:u64,market_id:String}
fn check_claim_spl_delta(source_before:u64,source_after:u64,vault_before:u64,vault_after:u64,
    projected:u64,winnings:u64,cashback:u64,refund:u64)->Result<(),Refusal>{
    let total=winnings.checked_add(cashback).and_then(|n|n.checked_add(refund)).ok_or(Refusal::Conservation)?;
    if total!=projected || source_before.checked_add(total)!=Some(source_after)
        || vault_before.checked_sub(total)!=Some(vault_after){return Err(Refusal::Conservation);}
    Ok(())
}
impl NativeArtifactCollector {
    pub fn retained_artifacts(&self)->&[Value]{&self.artifacts}
    /// Capture the exact N2B exchanges while the opaque preparation is still
    /// held BEFORE C1 arm. Copy public raw bytes; never refresh its lifetime.
    pub fn capture_n2b_original(&mut self,label:&str,owner:&mut ClosedOwnedRun,profile:&LocalRehearsalProfile,
        prepared:&n2b_intent::actual_owned::PreparedUserIntent,market:Pubkey)->Result<(),Refusal>{
        self.same(owner,profile)?;
        owner.validate_original_user_accounts(profile,prepared.original_prestate()).map_err(|_|Refusal::Native)?;
        let market=self.market_id(market)?;
        self.exchange(&format!("{label}-n2b-pre"),"account-before",prepared.original_prestate().original(),&market,None)?;
        let lifetime=prepared.original_lifetime();
        let raw=serde_json::to_vec(&json!({"schema":"fp005.actual-n2b-original/v1",
            "minimum_context_slot":prepared.minimum_context_slot().to_string(),
            "latest_request":STANDARD.encode(lifetime.latest().request_body()),"latest_response":STANDARD.encode(lifetime.latest().response_body()),
            "height_request":STANDARD.encode(lifetime.height().request_body()),"height_response":STANDARD.encode(lifetime.height().response_body())}))
            .map_err(|_|Refusal::Packet)?;
        self.add(format!("{label}-n2b-lifetime"),"store-json",&raw,"same-held-N2B-Original",&market,
            prepared.original_prestate().original().snapshot().context_slot,None)?;
        for(index,simulation)in prepared.original_simulations().iter().enumerate(){
            owner.validate_original_user_simulation(profile,simulation).map_err(|_|Refusal::Native)?;
            let raw=serde_json::to_vec(&json!({"schema":"fp005.actual-n2b-simulation/v1",
                "request":STANDARD.encode(simulation.original().request_body()),"response":STANDARD.encode(simulation.original().response_body()),
                "cost_exchanges":simulation.costs().exchanges().iter().map(|(request,response)|json!({"request":STANDARD.encode(request),"response":STANDARD.encode(response)})).collect::<Vec<_>>(),
                "height_request":STANDARD.encode(simulation.height().request_body()),"height_response":STANDARD.encode(simulation.height().response_body())}))
                .map_err(|_|Refusal::Packet)?;
            self.add(format!("{label}-n2b-simulation-{index}"),"store-json",&raw,"same-held-N2B-Original",&market,
                simulation.original().snapshot().context_slot,None)?;
        }Ok(())
    }
    /// The existing finalized projector selects entitlement independently of
    /// the Page and simulation. Its exact projected amount is checked against
    /// actual Settled event and raw classic SPL pre/post balances below.
    pub fn prepare_claim_family(&mut self,runner:&mut flashpoint_keeper::indexer::run::Runner,
        _cohort:&mut flashpoint_keeper::store::FixedPairStartCohort,owner:&mut ClosedOwnedRun,
        profile:&LocalRehearsalProfile,market:Pubkey,buyer:Pubkey,destination:Pubkey,unsigned:&[u8])->Result<PreparedClaimFamily,Refusal>{
        let keys=NumericKeys::from_market(profile,market,buyer,destination);self.same(owner,profile)?;
        // The sole final_claim caller completed the full prefix before building this Original.
        let accounting=runner.store().index_accounting().map_err(|_|Refusal::Index)?;
        if !accounting.availability.is_available(){return Err(Refusal::Index);}
        let position=accounting.positions.get(&(market.to_bytes(),keys.buyer.to_bytes())).ok_or(Refusal::Index)?;
        let projected=position.claimable.try_into().map_err(|_|Refusal::Conservation)?;
        let floor=runner.store().context_floor().map_err(|_|Refusal::Index)?;
        let before=owner.observe_original_user_accounts(profile,&keys.keys,floor).map_err(|_|Refusal::Native)?;
        require_profile(owner,profile,&before,floor)?;
        let original=market_client::transaction::check_unsigned_legacy_transaction(unsigned,&keys.buyer).map_err(|_|Refusal::Packet)?;
        let m=native_market(before.original(),&keys)?;
        let p=reconcile::decode_user_position(rpc_row(before.original(),keys.position)?).map_err(|_|Refusal::Native)?;
        if m.status!=state::status::RESOLVED || p.settled || p.authority!=keys.buyer || p.market!=keys.market {
            return Err(Refusal::Conservation);}
        Ok(PreparedClaimFamily{before,keys,message:original.transaction().message.clone(),projected,market_id:self.market_id(market)?})
    }
    pub fn record_claim_family(&mut self,main:&mut NormalPairMain,prepared:PreparedClaimFamily,signed:&[u8],deadline:std::time::Instant)->Result<(),Refusal>{
        let checked=market_client::transaction::restore_legacy_transaction(signed,&prepared.message).map_err(|_|Refusal::Packet)?;
        let signature:[u8;64]=checked.signature().as_ref().try_into().map_err(|_|Refusal::Packet)?;
        let(runner,cohort,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;self.same(owner,profile)?;
        // prepare_claim_family fully checked this snapshot before submission.
        owner.validate_original_user_accounts(profile,&prepared.before).map_err(|_|Refusal::Native)?;
        let receipt=owner.observe_original_index_transaction_receipt(profile,&signature,&Commitment::Finalized).map_err(|_|Refusal::Receipt)?;
        owner.validate_original_index_transaction_receipt(profile,&receipt).map_err(|_|Refusal::Native)?;
        let value=receipt.original().receipt().ok_or(Refusal::Receipt)?;
        let slot=value["slot"].as_u64().ok_or(Refusal::Receipt)?;
        let tx=flashpoint_keeper::indexer::transaction::decode_transaction(value,&signature,slot,&ID.to_bytes()).map_err(|_|Refusal::Receipt)?;
        if !tx.success || tx.version!=flashpoint_keeper::indexer::transaction::TransactionVersion::Legacy
            || tx.recent_blockhash!=prepared.message.recent_blockhash.to_bytes()
            || tx.account_keys.iter().map(|key|key.pubkey).collect::<Vec<_>>()!=prepared.message.account_keys.iter().map(|key|key.to_bytes()).collect::<Vec<_>>() {
            return Err(Refusal::Receipt);}
        let outer:Vec<_>=tx.instructions.iter().filter(|ix|ix.inner_ordinal.is_none()).collect();
        if outer.len()!=prepared.message.instructions.len() || outer.iter().zip(&prepared.message.instructions)
            .any(|(a,b)|a.program_index!=b.program_id_index || a.account_indices!=b.accounts || a.data!=b.data){return Err(Refusal::Receipt);}
        let mut settled=None;
        for event in &tx.events {
            let decoded=flashpoint_keeper::indexer::codec::decode_event(&event.data).map_err(|_|Refusal::Receipt)?;
            if let flashpoint_keeper::indexer::codec::ProgramEvent::Settled(event)=decoded.event {
                if settled.is_some() || event.envelope.market!=prepared.keys.market || event.envelope.slot!=slot
                    || event.authority!=prepared.keys.buyer || event.destination!=prepared.keys.source
                    || event.kind==market_client::events::SettlementKind::Refund{return Err(Refusal::Receipt);}
                settled=Some((event.winnings,event.cashback,event.refund));
            }
        }
        let(winnings,cashback,refund)=settled.ok_or(Refusal::Receipt)?;
        let after=owner.observe_original_user_accounts(profile,&prepared.keys.keys,slot.max(prepared.before.original().snapshot().context_slot)).map_err(|_|Refusal::Native)?;
        require_profile(owner,profile,&after,slot)?;
        let token=|observation:&NativeOriginalAccountExchange,key|reconcile::decode_user_token(rpc_row(observation,key)?).map_err(|_|Refusal::Native);
        let pre_source=token(prepared.before.original(),prepared.keys.source)?;let post_source=token(after.original(),prepared.keys.source)?;
        let pre_vault=token(prepared.before.original(),prepared.keys.vault)?;let post_vault=token(after.original(),prepared.keys.vault)?;
        if pre_source.mint!=post_source.mint || pre_vault.mint!=pre_source.mint || post_vault.mint!=pre_source.mint
            || pre_source.authority!=prepared.keys.buyer.to_bytes() || post_source.authority!=prepared.keys.buyer.to_bytes()
            || pre_vault.authority!=prepared.keys.market.to_bytes() || post_vault.authority!=prepared.keys.market.to_bytes(){return Err(Refusal::Conservation);}
        check_claim_spl_delta(pre_source.amount,post_source.amount,pre_vault.amount,post_vault.amount,prepared.projected,winnings,cashback,refund)?;
        let position=reconcile::decode_user_position(rpc_row(after.original(),prepared.keys.position)?).map_err(|_|Refusal::Native)?;
        if !position.settled || position.authority!=prepared.keys.buyer || position.market!=prepared.keys.market{return Err(Refusal::Conservation);}
        let hash=hex(&sha(receipt.original().response_body()));let market=&prepared.market_id;
        let mut refs=vec![self.add("final-claim-receipt".into(),"receipt",receipt.original().response_body(),"same-native-finalized-RPC",market,slot,None)?,
            self.add("final-claim-original-wire".into(),"instruction",signed,"actual-original-signed-wire",market,slot,Some(&hash))?];
        refs.push(self.exchange("final-claim-pre","account-before",prepared.before.original(),market,Some(&hash))?);
        refs.push(self.exchange("final-claim-post","account-after",after.original(),market,Some(&hash))?);
        main.main.collect_owned_public_read_view_until(deadline).map_err(|_|Refusal::Index)?;
        let(runner,_,_,_)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;
        let accounting=runner.store().index_accounting().map_err(|_|Refusal::Index)?;
        let position=accounting.positions.get(&(prepared.keys.market.to_bytes(),prepared.keys.buyer.to_bytes())).ok_or(Refusal::Index)?;
        if !accounting.availability.is_available() || !position.delivered || position.claimable!=0
            || position.paid!=position.entitlement || position.entitlement!=u128::from(prepared.projected){return Err(Refusal::Conservation);}
        self.claim_family_refs=Some(refs);Ok(())
    }
    /// Reconcile the whole held pair and inspect actual protected Store/native
    /// captures. This returns semantic component DATA only. Missing Range/VOID
    /// or independent model execution remains an explicit missing component.
    /// The final capture names its closed step on refusal; no data is printed.
    pub fn capture_family_components(&mut self,main:&mut NormalPairMain,deadline:std::time::Instant)->Result<RetainedFamilyComponents,Refusal>{
        let mut step="order";
        let result=self.capture_family_components_steps(main,deadline,&mut step);
        if let Err(refusal)=&result{eprintln!("FP005_FAMILY_CAPTURE_REFUSAL STEP={step} CLASS={refusal:?}");}
        result
    }
    fn capture_family_components_steps(&mut self,main:&mut NormalPairMain,deadline:std::time::Instant,step:&mut &'static str)->Result<RetainedFamilyComponents,Refusal>{
        if self.next_due!=9 || !self.tenth_done{return Err(Refusal::Order);}
        *step="index-view";
        main.main.collect_owned_public_read_view_until(deadline).map_err(|_|Refusal::Index)?;
        *step="parts";
        let(runner,cohort,owner,profile)=main.main.parts_mut().map_err(|_|Refusal::Binding)?;self.same(owner,profile)?;
        *step="index-snapshot";
        let snapshot=runner.store().index_snapshot().map_err(|_|Refusal::Index)?;
        let accounting=runner.store().index_accounting().map_err(|_|Refusal::Index)?;
        *step="clock";
        let original_clock=owner.observe_original_demo_context(profile,0,snapshot.watermark).map_err(|_|Refusal::Native)?;
        owner.validate_original_demo_context(profile,&original_clock).map_err(|_|Refusal::Native)?;
        let native_unix=i64::try_from(original_clock.original().context().unix_ms()/1000).map_err(|_|Refusal::Native)?;
        *step="read-model";
        let read_model=flashpoint_keeper::indexer::read_api::FinancialReadModel::from_snapshot(&snapshot,native_unix).map_err(|_|Refusal::Index)?;
        let mut hero_position=None;
        *step="index-availability";
        if !accounting.availability.is_available() || snapshot.pending_count!=0 || snapshot.binding.as_ref().is_none_or(|binding|
            binding.genesis!=self.genesis || binding.program!=ID.to_bytes() || binding.abi_digest!=profile.bindings().abi_digest){return Err(Refusal::Index);}
        let raw=serde_json::to_vec(&snapshot).map_err(|_|Refusal::Index)?;
        let index_id=self.add("family-final-index".into(),"store-json",&raw,"existing-Store-index","",snapshot.watermark,None)?;
        let mut indexed=BTreeMap::<[u8;32],BTreeSet<&'static str>>::new();
        let mut signatures=BTreeSet::new();
        *step="receipts";
        for canonical in &snapshot.canonical_receipts {
            let input=canonical.context.input().map_err(|_|Refusal::Index)?;
            if input.context.genesis!=self.genesis || input.context.program!=ID.to_bytes()
                || input.context.commitment!=Commitment::Finalized || input.context.slot>snapshot.watermark{return Err(Refusal::Index);}
            let receipt=flashpoint_keeper::indexer::decode_receipt(&input.raw,&input.context).map_err(|_|Refusal::Index)?;
            if !receipt.success{continue;}
            signatures.insert(input.context.signature);
            for event in receipt.events {
                if let flashpoint_keeper::indexer::codec::EventEnvelope::Market{market,..}=event.decoded.envelope {
                    use flashpoint_keeper::indexer::codec::EventKind;
                    let kind=match event.decoded.kind{EventKind::MarketCreated=>"Create",EventKind::Bought=>"Buy",EventKind::Resolved=>"Resolve",
                        EventKind::Settled=>"Claim",EventKind::Paused=>"Pause",EventKind::Voided=>"Void",_=>continue};
                    indexed.entry(market).or_default().insert(kind);
                }
            }
        }
        let mut components=BTreeMap::<String,BTreeMap<String,Vec<String>>>::new();
        let mut insert=|family:&str,component:&str,refs:Vec<String>|{components.entry(family.into()).or_default().insert(component.into(),refs);};
        *step="approved";
        let approved=flashpoint_keeper::public_replay::ApprovedPublicArtifacts::repository().map_err(|_|Refusal::Binding)?;
        for(position,start)in main.starts.iter().enumerate(){
            *step="member-capture";
            let run=runner.store_mut().capture_owned_fixed_pair_member(cohort,owner,profile,start.run_id).map_err(|_|Refusal::Index)?;
            *step="member-binding";
            let manifest=approved.manifest(&start.match_id).map_err(|_|Refusal::Binding)?;
            let config=manifest.config(start.fixture);
            let desired=run.run().desired.as_ref().ok_or(Refusal::Index)?;
            if run.run().run_id!=position as u64+1 || run.run().fixture!=start.fixture || run.run().genesis!=self.genesis
                || run.run().profile_digest!=self.profile || run.run().source_digest!=manifest.archive_digest
                || desired.config!=config || desired.cursor!=run.run().cursor || run.original_start_records().len()!=2
                || run.original_advance_records().is_empty() || run.planning_inputs().is_empty(){return Err(Refusal::Binding);}
            *step="member-terms";
            let binding=self.market_bindings.get(position).ok_or(Refusal::Binding)?;
            let terms=FullTermsV1::decode(&STANDARD.decode(binding["terms_base64"].as_str().ok_or(Refusal::Binding)?).map_err(|_|Refusal::Binding)?).map_err(|_|Refusal::Binding)?;
            let market_id=terms.market_id().map_err(|_|Refusal::Binding)?;
            if terms.source_id!=7 || terms.fixture_id!=start.fixture || terms.opening_seq!=6 || terms.original_action_id!=100
                || terms.opening_clock!=3_300_000 || config.ttl_ms!=300_000
                || binding["market_id"]!=hex(&market_id)
                || !desired.markets.iter().any(|market|market.market_id==market_id && market.original_terms==terms.canonical_bytes().map(|raw|raw.to_vec()).unwrap_or_default()){return Err(Refusal::Binding);}
            let market:Pubkey=binding["market_pda"].as_str().ok_or(Refusal::Binding)?.parse().map_err(|_|Refusal::Binding)?;
            *step="member-accounts";
            let keys=NumericKeys::from_market(profile,market,main.buyer.pubkey(),main.buyer_token);
            let observation=owner.observe_original_user_accounts(profile,&keys.keys,snapshot.watermark).map_err(|_|Refusal::Native)?;
            require_profile(owner,profile,&observation,snapshot.watermark)?;
            *step="member-native";
            let native=native_market(observation.original(),&keys)?;
            if native.market_id!=market_id || native.fixture_id!=start.fixture || native.source_id!=7{return Err(Refusal::Binding);}
            *step="member-events";
            let events=indexed.get(&market.to_bytes()).ok_or(Refusal::Index)?;
            if !events.contains("Create") || !events.contains("Buy"){return Err(Refusal::Index);}
            *step="member-history";
            // Exact protected cells stay in the same Store; each is exported as
            // its key, SHA-256 and length. Their bytes carry the ProgramData ELF
            // and as JSON number arrays exceed the 8 MiB raw artifact bound.
            let raw=serde_json::to_vec(&json!({"schema":"fp005.retained-family-pair/v2","run":run.run(),
                "revisions":run.revisions(),"original_start_records":cell_digests(run.original_start_records()),
                "original_advances":cell_digests(run.original_advance_records()),
                "original_preparations":cell_digests(run.original_preparation_records()),"terminal_records":cell_digests(run.terminal_records()),
                "source_fault":run.source_fault(),"fault_marker":run.fault_marker().map(|marker|STANDARD.encode(marker)),"terms_base64":binding["terms_base64"]})).map_err(|_|Refusal::Index)?;
            let history_id=self.add_for_run(format!("family-run{}-history",start.run_id),"store-json",&raw,"same-protected-pair-history",start.run_id,&hex(&market_id),observation.original().snapshot().context_slot,None)?;
            let state_id=self.exchange(&format!("family-run{}-native",start.run_id),"account-after",observation.original(),&hex(&market_id),None)?;
            if position==0 {
                *step="hero-status";
                if run.source_fault().is_some() || native.status!=state::status::RESOLVED || native.winning_outcome!=0
                    || !events.contains("Resolve") || !events.contains("Claim"){return Err(Refusal::Conservation);}
                for component in ["new_admitted_2026_run","native_causal_prefix"] {insert("replay_2026_date_prefix",component,vec![history_id.clone()]);}
                for component in ["opening_at_55_minutes","ttl_300_seconds","single_market_identity"] {insert("model_clock_ttl_once",component,vec![history_id.clone(),state_id.clone()]);}
                *step="hero-receipts";
                let receipts=self.numeric_rows.iter().filter(|row|row["expected_case_id"].as_str().is_some_and(|id|id.starts_with("ten_buys_aggregate100_step_")))
                    .filter_map(|row|row["receipt_artifact_id"].as_str().map(str::to_owned)).collect::<Vec<_>>();
                if receipts.len()!=10{return Err(Refusal::Expectation);}
                insert("real_sbf_buy_lifecycle_claim","genuine_sbf",receipts.clone());
                insert("real_sbf_buy_lifecycle_claim","finalized_bought",receipts);
                insert("real_sbf_buy_lifecycle_claim","finalized_resolve",vec![history_id.clone(),state_id,index_id.clone()]);
                *step="hero-conservation";
                let native_position=reconcile::decode_user_position(rpc_row(observation.original(),keys.position)?).map_err(|_|Refusal::Native)?;
                let projected=accounting.positions.get(&(market.to_bytes(),keys.buyer.to_bytes())).ok_or(Refusal::Index)?;
                let projected_market=accounting.markets.get(&market.to_bytes()).ok_or(Refusal::Index)?;
                if projected.gross!=u128::from(native_position.gross_paid) || projected.shares!=native_position.shares
                    || projected.profit.is_none() || projected.roi.is_none() || projected_market.reserve_r!=u128::from(native.reserve_r)
                    || projected_market.fee_locked!=u128::from(native.fee_locked) || projected_market.total_gross!=u128::from(native.total_gross)
                    || projected_market.referral_accrued!=u128::from(native.referral_accrued){return Err(Refusal::Conservation);}
                insert("accounting_referral_void","exact_position_profit_and_roi",vec![index_id.clone(),"after-claim-accounting".into()]);
                // This selected no-referrer tape has actual zero referral; the
                // existing monetary projector retains it separately. It never
                // gets added to Position profit or exported as claimant money.
                insert("accounting_referral_void","referral_separate",vec![index_id.clone(),"after-claim-accounting".into()]);
                *step="hero-read-model";
                let position_dto=read_model.completed_position(keys.buyer.to_bytes(),market_id,
                    flashpoint_keeper::indexer::read_api::ReadPeriod::SevenDays).map_err(|_|Refusal::Index)?.ok_or(Refusal::Index)?;
                hero_position=Some(serde_json::to_value(position_dto).map_err(|_|Refusal::Index)?);
            }else {
                *step="fault-status";
                if run.source_fault().is_none() || run.fault_marker().is_none() || native.status!=state::status::PAUSED
                    || !events.contains("Pause"){return Err(Refusal::Conservation);}
                for component in ["actual_source_fault","paused_financial_action"] {insert("source_fault_pause_restart",component,vec![history_id.clone(),state_id.clone()]);}
            }
        }
        *step="direct";
        let direct=self.numeric_rows.iter().find(|row|row["expected_case_id"]=="funded_direct20").ok_or(Refusal::Expectation)?;
        let direct_refs=["instruction_artifact_id","receipt_artifact_id"].iter().map(|key|direct[key].as_str().map(str::to_owned).ok_or(Refusal::Expectation)).collect::<Result<Vec<_>,_>>()?;
        let instruction=self.artifacts.iter().find(|a|a["id"]==direct_refs[0]).ok_or(Refusal::Index)?;
        let signed=STANDARD.decode(instruction["raw_base64"].as_str().ok_or(Refusal::Packet)?).map_err(|_|Refusal::Packet)?;
        let transaction:solana_transaction::Transaction=bincode::deserialize(&signed).map_err(|_|Refusal::Packet)?;
        let signature:[u8;64]=transaction.signatures.first().ok_or(Refusal::Packet)?.as_ref().try_into().map_err(|_|Refusal::Packet)?;
        if !signatures.contains(&signature){return Err(Refusal::Index);}
        for component in ["native_direct_transaction_ingested","actual_supported_version_receipt"] {insert("direct_ingestion_version",component,[direct_refs.clone(),vec![index_id.clone()]].concat());}
        for component in ["native_origin","all_required_streams","complete_pinned_snapshot"] {insert("indexer_completeness_rebuild",component,vec![index_id.clone()]);}
        if let Some(refs)=&self.claim_family_refs {
            for component in ["entitlement","finalized_claim","independent_spl_delta"] {insert("real_sbf_buy_lifecycle_claim",component,refs.clone());}
            insert("accounting_referral_void","native_conservation",refs.clone());
        }
        *step="n2b";
        let n2b_refs=self.artifacts.iter().filter(|a|a["id"].as_str().is_some_and(|id|id.starts_with("tenth-buy-n2b-")))
            .filter_map(|a|a["id"].as_str().map(str::to_owned)).collect::<Vec<_>>();
        if n2b_refs.len()!=6{return Err(Refusal::Expectation);}
        for component in ["exact_native_quote","original_min_shares"] {insert("quote_minshares_range",component,n2b_refs.clone());}
        // This typed evidence was freshly issued by actual SBF in this SAME
        // collector's55min numerical phase, with its own class/n/market IDs.
        // It proves supplemental mechanisms, never selected history or RPC.
        *step="mechanism";
        let mechanism=self.mechanism_families.as_ref().ok_or(Refusal::Expectation)?;
        mechanism.evidence.require_binding(parse_digest(&self.expected.elf_digest)?,&self.expected.candidate_code_digest)
            .map_err(|_|Refusal::Binding)?;
        let range_id=&mechanism.range_id;let void_id=&mechanism.void_id;
        if !self.ids.contains(range_id) || !self.ids.contains(void_id){return Err(Refusal::Binding);}
        insert("quote_minshares_range","actual_error_and_state_digests",vec![range_id.clone()]);
        insert("accounting_referral_void","void_refund_accounting",vec![void_id.clone()]);
        *step="final-clock";
        let original=owner.observe_original_demo_context(profile,0,snapshot.watermark).map_err(|_|Refusal::Native)?;
        owner.validate_original_demo_context(profile,&original).map_err(|_|Refusal::Native)?;
        let clock_id=self.exchange("family-final-clock","http-entity-body",original.original().exchange(),"",None)?;
        insert("model_clock_ttl_once","actual_native_clock",vec![clock_id]);
        Ok(RetainedFamilyComponents{components,hero_position:hero_position.ok_or(Refusal::Index)?})
    }
}
/// Compact public binding of exact protected Store cells: key, SHA-256, length.
fn cell_digests(rows:&[(String,Vec<u8>)])->Vec<Value>{
    rows.iter().map(|(key,raw)|json!({"key":key,"sha256":hex(&sha(raw)),"length":raw.len()})).collect()
}
#[cfg(test)] mod family_claim_delta_controls {
    use super::*;
    #[test] fn family_history_cells_export_fixed_size_digests(){
        let rows=vec![("demo_control.v1:original_start:aa".to_owned(),vec![7u8;2*1024*1024])];
        let compact=cell_digests(&rows);
        assert_eq!(compact,vec![json!({"key":"demo_control.v1:original_start:aa","sha256":hex(&sha(&rows[0].1)),"length":2*1024*1024})]);
        assert!(serde_json::to_vec(&compact).unwrap().len()<256);
    }
    #[test] fn exact_native_claim_spl_conservation(){assert!(check_claim_spl_delta(880_000_000,978_000_000,100_000_000,2_000_000,98_000_000,98_000_000,0,0).is_ok());}
    #[test] fn receipt_balance_mismatch_refuses(){assert_eq!(check_claim_spl_delta(880_000_000,978_000_001,100_000_000,2_000_000,98_000_000,98_000_000,0,0),Err(Refusal::Conservation));}
    #[test] fn referral_cannot_inflate_position_claim(){assert_eq!(check_claim_spl_delta(880_000_000,979_000_000,100_000_000,1_000_000,98_000_000,98_000_000,1_000_000,0),Err(Refusal::Conservation));}
    #[test] fn native_unsigned_balance_overflow_refuses(){assert_eq!(check_claim_spl_delta(u64::MAX,u64::MAX,1,0,1,1,0,0),Err(Refusal::Conservation));}
}

#[cfg(test)]
mod compact_capture_controls {
    use super::*;
    fn row()->RpcAccount {RpcAccount{owner:[3;32],data:vec![1,2],executable:false,
        lamports:7,rent_epoch:0,space:Some(2)}}
    #[test] fn fresh_full_snapshot_preserves_all_original_money_rows(){
        let money=AccountSnapshot{context_slot:9,accounts:vec![Some(row()),None]};
        let full=AccountSnapshot{context_slot:10,accounts:vec![Some(row()),Some(row()),None]};
        assert_eq!(require_snapshot_coherence(&[[1;32],[2;32]],&money,&[[3;32],[1;32],[2;32]],&full),Ok(()));
    }
    #[test] fn stale_missing_or_changed_money_snapshot_refuses(){
        let money=AccountSnapshot{context_slot:9,accounts:vec![Some(row()),None]};
        let full=AccountSnapshot{context_slot:10,accounts:vec![Some(row()),Some(row()),None]};
        let keys=[[3;32],[1;32],[2;32]];
        let mut changed=full.clone();changed.context_slot=8;
        assert_eq!(require_snapshot_coherence(&[[1;32],[2;32]],&money,&keys,&changed),Err(Refusal::Native));
        assert_eq!(require_snapshot_coherence(&[[1;32],[4;32]],&money,&keys,&full),Err(Refusal::Native));
        for variant in 0..7 {
            let mut changed=full.clone();let account=changed.accounts[1].as_mut().unwrap();
            match variant {0=>account.lamports+=1,1=>account.data.push(3),2=>account.owner=[4;32],
                3=>account.executable=true,4=>account.rent_epoch+=1,5=>account.space=None,_=>changed.accounts[2]=Some(row())}
            assert_eq!(require_snapshot_coherence(&[[1;32],[2;32]],&money,&keys,&changed),Err(Refusal::Native));
        }
        let mut short=full.clone();short.accounts.pop();
        assert_eq!(require_snapshot_coherence(&[[1;32],[2;32]],&money,&keys,&short),Err(Refusal::Native));
    }
    #[test] fn numeric_binding_keeps_exact_unsigned_and_wallet_identity(){
        let buyer=Pubkey::new_from_array([90;32]);
        let message=Message::new(&[solana_instruction::Instruction::new_with_bytes(ID,&[1],vec![])],Some(&buyer));
        let unsigned=bincode::serialize(&solana_transaction::Transaction::new_unsigned(message.clone())).unwrap();
        assert_eq!(checked_user_unsigned(&unsigned,&unsigned,buyer).unwrap(),message);
        assert_eq!(checked_user_unsigned(&unsigned,&unsigned,Pubkey::new_from_array([91;32])).err(),Some(Refusal::Packet));
        let mut changed=unsigned.clone();let last=changed.len()-1;changed[last]^=1;
        assert_eq!(checked_user_unsigned(&unsigned,&changed,buyer).err(),Some(Refusal::Packet));
        assert_eq!(checked_user_unsigned(&[],&[],buyer).err(),Some(Refusal::Packet));
    }
    #[test] fn derived_context_is_labeled_and_contains_no_original_rpc_bytes(){
        let data=derived_context_metadata(42,1234,[5;32]);
        assert_eq!(data["evidence_class"],"derived");assert_eq!(data["context_slot"],"42");
        assert_eq!(data["unix_ms"],"1234");assert_eq!(data["profile_digest"],hex(&[5;32]));
        assert_eq!(data.as_object().unwrap().len(),5);
    }
    #[test] fn artifact_budget_keeps_raw_eight_mib_and_refuses_overflow(){
        assert_eq!(completed_report::MAX_ENCODED_BUNDLE,16*1024*1024);
        assert_eq!(completed_report::MAX_RAW_ARTIFACT_BYTES,8*1024*1024);
        assert_eq!(artifact_allowance(3,1,2,0),Ok(775));
        assert_eq!(artifact_allowance(usize::MAX,0,0,0),Err(Refusal::Limit));
        assert_eq!(artifact_allowance(1,usize::MAX,0,0),Err(Refusal::Limit));
        assert!(artifact_allowance(750896*2,20,20,0).unwrap()*9>completed_report::MAX_ENCODED_BUNDLE);
    }
    #[test] fn repeated_due_index_is_bounded_metadata_of_the_exact_validated_bytes(){
        let raw=vec![b'x';686_631];
        let compact=compact_due_index(&raw,42,7,0).unwrap();
        assert!(compact.len()<512);
        let value:Value=serde_json::from_slice(&compact).unwrap();
        assert_eq!(value["schema"],"fp005.derived-validated-index/v1");
        assert_eq!(value["evidence_class"],"derived");
        assert_eq!(value["original_sha256"],hex(&sha(&raw)));
        assert_eq!(value["original_length"],raw.len());
        assert_eq!(value["watermark"],"42");
        assert_eq!(value["canonical_count"],"7");
        assert_eq!(value["pending_count"],"0");
        let mut changed=raw.clone();changed[0]^=1;
        assert_ne!(compact_due_index(&changed,42,7,0).unwrap(),compact);
        assert_eq!(compact_due_index(&[],42,7,0),Err(Refusal::Limit));
        assert_eq!(compact_due_index(&vec![0;completed_report::MAX_RAW_ARTIFACT_BYTES+1],42,7,0),Err(Refusal::Limit));
    }
    #[test] fn nine_due_summaries_leave_room_for_two_full_final_index_proofs(){
        // Bounded model only: reserve 5 MiB for all other family, HTTP,
        // action and cleanup artifacts. Actual sizes require genuine S4; the
        // Preserve the old 8 MiB comparison as a savings model. The actual
        // completed envelope has a separate 16 MiB overflow gate.
        let summary=compact_due_index(&vec![b'x';686_631],42,7,0).unwrap();
        let due=[0,2700,3300,3301,5100,5101,5580,5581,5700].into_iter()
            .map(|second|artifact_allowance(summary.len(),format!("due-{second}-index").len(),
                "DERIVED-validated-Store-index".len(),0).unwrap()).sum::<usize>();
        let final_raw=1024*1024;
        let family=artifact_allowance(final_raw,"family-final-index".len(),"existing-Store-index".len(),0).unwrap();
        let owned=artifact_allowance(final_raw,"owned-index-snapshot".len(),"same-owned-normal-consuming-close".len(),0).unwrap();
        let prior_cap=8*1024*1024;
        assert!(due+family+owned+5*1024*1024<prior_cap);
        assert!(due+family+owned*2+5*1024*1024>prior_cap);
    }
}
