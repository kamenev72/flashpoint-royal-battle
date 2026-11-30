//! Actual scheduled actions on the single retained NORMAL Page/Main/native pair.
//! Public records are DATA. Only successful concrete drivers issue the private
//! action result; missing semantic coverage refuses the final constructor.
use super::*;
use anchor_lang::AccountDeserialize;
use base64::{engine::general_purpose::STANDARD,Engine};
use flashpoint_keeper::store::{FixedPairStartMember,TransportState,SourceEligibility};
use market_client::templates::FullTermsV1;
use n2b_intent::{BuyDraft,ClaimDraft,Fences,SourceBinding};
use ram_signer::{KnownWallet,PublicPins,RamSignerKernel};
use signing_channel::{Outcome,RootExpectation,UserTransactionRoot};
use std::collections::{BTreeMap,BTreeSet};

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
enum ActionRefusal { IncompleteFamily, Recovery, Original, Order }
pub(super) enum DocumentNavigation<'a> { None, Market(&'a str), BuyMarket(&'a str) }
#[track_caller]
fn history<T,E>(value:Result<T,E>)->Result<T,root_setup::Refusal>{
    let site=std::panic::Location::caller();
    value.map_err(|_|{
        let _=std::io::Write::write_fmt(&mut std::io::stderr(),format_args!("FP005_NORMAL_ACTION_REFUSAL OWNER=history SOURCE={}:{}\n",site.file(),site.line()));
        root_setup::Refusal::History
    })
}
fn lifecycle_artifact_bytes(due:u64,tracking:&flashpoint_keeper::store::DemoLifecycleTracking,
    packet:&[u8],journal_before:&[u8],journal_after:&[u8])->serde_json::Result<Vec<u8>>{
    #[derive(serde::Serialize)]
    struct Envelope<'a> {
        schema:&'static str,due_seconds:u64,
        preparation:&'a flashpoint_keeper::store::DemoLifecyclePreparation,
        tracking:String,attempted:bool,accounts_satisfied:bool,
        wire_base64:String,journal_before_base64:String,journal_after_base64:String,
    }
    // Serialize the typed preparation directly: a JSON Value cannot hold its u128 shares.
    serde_json::to_vec(&Envelope{schema:"fp005.actual-lifecycle/v1",due_seconds:due,
        preparation:&tracking.preparation,tracking:format!("{:?}",tracking.transport),
        attempted:tracking.attempted,accounts_satisfied:tracking.accounts_satisfied,
        wire_base64:STANDARD.encode(packet),journal_before_base64:STANDARD.encode(journal_before),
        journal_after_base64:STANDARD.encode(journal_after)})
}
#[track_caller]
fn control<T,E>(value:Result<T,E>)->Result<T,owned_public_control::Refusal>{
    let site=std::panic::Location::caller();
    value.map_err(|_|{
        let _=std::io::Write::write_fmt(&mut std::io::stderr(),format_args!("FP005_NORMAL_ACTION_REFUSAL OWNER=control SOURCE={}:{}\n",site.file(),site.line()));
        owned_public_control::Refusal::Phase
    })
}
fn nonce(pins:&PublicPins,kind:&str,sequence:usize)->String{
    hex(&sha(format!("fp005/actions/{}/{kind}/{sequence}",hex(&pins.instance)).as_bytes()))
}
fn completed_refresh_id(run:u64,due:u64,fault_tracked:Option<[u8;32]>,
    candidates:impl IntoIterator<Item=([u8;32],u64)>)->Result<Option<[u8;32]>,root_setup::Refusal>{
    if due!=3301 {return Ok(None);}
    let mut latest=None;let mut tracked_present=false;
    for (id,slot) in candidates {
        if Some(id)==fault_tracked {tracked_present=true;}
        if latest.is_none_or(|(previous,_)|slot>previous){latest=Some((slot,id));}
    }
    if run==2 && due==3301 {
        // The finalized new Pause may tie the old Resume's observation slot.
        let id=fault_tracked.ok_or(root_setup::Refusal::History)?;
        return tracked_present.then_some(Some(id)).ok_or(root_setup::Refusal::History);
    }
    Ok(latest.map(|(_,id)|id))
}
fn same_listener_restart_receipt(receipt:&Value,before:std::net::SocketAddr,after:std::net::SocketAddr)->bool{
    let expected=before.to_string();
    before==after && receipt.get("same_listener_address").and_then(Value::as_str)==Some(expected.as_str())
}
// The callback completes finality and original journal recovery before returning.
pub(super) fn schedule_pair_lifecycle<E>(fault:bool,mut step:impl FnMut(FixedPairStartMember,bool)->Result<bool,E>)->Result<(),E>{
    let members=[FixedPairStartMember::Hero,FixedPairStartMember::Fault];
    let mut active=[true,fault];
    for round in 0..8 {
        for (index,member) in members.iter().copied().enumerate() {
            if !active[index] {continue;}
            if round==0 {step(member,true)?;}
            active[index]=step(member,false)?;
        }
    }
    Ok(())
}
// Admit both original Creates before either Resume can consume their source
// TTL. The selected equalizer still Creates first and Resumes last so the
// Fault member's final tracked packet remains the selected market's packet.
// Caller excludes consumed/noneligible intents; decode every candidate before
// choosing, including candidates that rank after the selected one.
fn selected_market_priority(fixture:u64,candidates:&[([u8;32],Vec<u8>)])
    ->Result<Option<[u8;32]>,ActionRefusal>{
    let mut selected=None;let mut selected_create=None;let mut other_create=None;
    let mut other_resume=None;let mut selected_resume=None;let mut only_create_or_resume=true;
    for (id,raw) in candidates {
        let command=flashpoint_keeper::planner::decode_command(raw).map_err(|_|ActionRefusal::Original)?;
        let terms=FullTermsV1::decode(&command.original_terms).map_err(|_|ActionRefusal::Original)?;
        if terms.source_id!=7 || terms.fixture_id!=fixture{return Err(ActionRefusal::Original);}
        let equalizer=terms.question.predicate==0 && terms.question.side==2 && terms.question.period==2
            && terms.original_action_id==100 && terms.opening_seq==6 && terms.opening_clock==3_300_000;
        if equalizer {
            if selected.replace(*id).is_some(){return Err(ActionRefusal::Order);}
        }
        match (&command.action,equalizer) {
            (flashpoint_keeper::planner::CommandActionV1::CreateThenPause{..},true)=>{selected_create=Some(*id);},
            (flashpoint_keeper::planner::CommandActionV1::CreateThenPause{..},false)=>{other_create.get_or_insert(*id);},
            (flashpoint_keeper::planner::CommandActionV1::Resume,false)=>{other_resume.get_or_insert(*id);},
            (flashpoint_keeper::planner::CommandActionV1::Resume,true)=>{selected_resume=Some(*id);},
            _=>{only_create_or_resume=false;},
        }
    }
    if only_create_or_resume {Ok(selected_create.or(other_create).or(other_resume).or(selected_resume))}
    else {Ok(selected.or_else(||candidates.first().map(|(id,_)|*id)))}
}
fn authentication_nonce(pins:&PublicPins,bootstrap_nonce:&str,sequence:usize)->String{
    if sequence==0 {bootstrap_nonce.to_owned()} else {nonce(pins,"auth",sequence)}
}
fn deadline(main:&NormalPairMain)->Result<Instant,root_setup::Refusal>{
    let whole=main.started.checked_add(normal_joined::NORMAL_WHOLE_BUDGET).ok_or(root_setup::Refusal::Budget)?;
    Ok(whole.min(Instant::now()+Duration::from_secs(180)))
}
/// FP-058 diagnostic DATA: wall time and poll count of one lifecycle phase.
/// Numbers only; no key, payload, signature or path.
fn lifecycle_phase(due:u64,run:u64,phase:&str,started:Instant,polls:u64,extra:std::fmt::Arguments<'_>){
    let _=std::io::Write::write_fmt(&mut std::io::stderr(),format_args!(
        "FP005_NORMAL_LIFECYCLE_PHASE DUE={due} RUN={run} PHASE={phase} MS={} POLLS={polls}{extra}\n",started.elapsed().as_millis()));
}
fn buy_age_phase(phase:&str,state:&str,original_ready:Instant,started:Instant){
    eprintln!("FP005_NORMAL_BUY_AGE_PHASE PHASE={phase} STATE={state} DURATION_MS={} SINCE_ORIGINAL_MS={}",
        started.elapsed().as_millis(),original_ready.elapsed().as_millis());
}
fn claim_age_phase(phase:&str,state:&str,original_ready:Instant,started:Instant){
    eprintln!("FP005_NORMAL_CLAIM_AGE_PHASE PHASE={phase} STATE={state} DURATION_MS={} SINCE_ORIGINAL_MS={}",
        started.elapsed().as_millis(),original_ready.elapsed().as_millis());
}
/// Finalized and processed SLOT of the held validator, for the phase lines.
fn lifecycle_slots(rpc:&RpcClient)->(u64,u64){
    (rpc.slot(0).unwrap_or(0),rpc.slot_at(&Commitment::Processed,0).unwrap_or(0))
}
fn record_value(bytes:&[u8])->Result<Value,ActionRefusal>{
    if bytes.is_empty() || bytes.len()>32768{return Err(ActionRefusal::Recovery);}
    serde_json::from_slice(bytes).map_err(|_|ActionRefusal::Recovery)
}
fn require_same_recovery(before:&[u8],checked:&[u8],after:&[u8],signing_before:usize,signing_after:usize)
    ->Result<(),ActionRefusal>{
    let a=record_value(before)?;let b=record_value(checked)?;let c=record_value(after)?;
    if signing_before!=signing_after{return Err(ActionRefusal::Recovery);}
    for key in ["id","scope","packet","messageSha256"] {
        let original=a.get(key).ok_or(ActionRefusal::Recovery)?;
        if original.is_null() || b.get(key)!=Some(original) || c.get(key)!=Some(original){return Err(ActionRefusal::Recovery);}
    }
    // The SDK journal's immutable signed packet is a serialized packet object;
    // its lifetime/signature fields are not top-level JournalRecord fields.
    let packets=[&a,&b,&c].map(|record|record.get("packet").and_then(Value::as_str)
        .ok_or(ActionRefusal::Recovery).and_then(|text|record_value(text.as_bytes())));
    let [pa,pb,pc]=packets;let pa=pa?;let pb=pb?;let pc=pc?;
    for key in ["signature","blockhash","lastValidBlockHeight"] {
        let original=pa.get(key).ok_or(ActionRefusal::Recovery)?;
        if original.is_null() || pb.get(key)!=Some(original) || pc.get(key)!=Some(original){return Err(ActionRefusal::Recovery);}
    }
    if !matches!(a["state"].as_str(),Some("UNKNOWN"|"RPCaccepted"|"processed"|"confirmed"|"finalized"))
        || c["state"]!="finalized" {return Err(ActionRefusal::Recovery);}
    Ok(())
}
fn recover_after_finalized_receipt<C,T>(context:&mut C,end:Instant,
    mut poll:impl FnMut(&mut C)->Result<Option<u64>,root_setup::Refusal>,
    recover:impl FnOnce(&mut C)->Result<T,root_setup::Refusal>)->Result<T,root_setup::Refusal>{
    let until=end.min(Instant::now().checked_add(Duration::from_secs(30)).ok_or(root_setup::Refusal::Budget)?);
    wait_finalized_receipt_until(context,until,&mut poll)?;
    recover(context)
}
/// FP-080 diagnostic DATA: poll count and wall times of one finalized-receipt
/// wait, numbers only. Printed when the wait fails or uses two thirds of its cap.
#[derive(Default)]
struct FinalityWaitTiming { polls:u64, poll_ms_max:u128, poll_ms_sum:u128 }
impl FinalityWaitTiming {
    fn poll(&mut self,ms:u128){self.polls+=1;self.poll_ms_max=self.poll_ms_max.max(ms);self.poll_ms_sum+=ms;}
    fn slow(wait:Duration,cap:Duration)->bool{wait.as_millis()*3>=cap.as_millis()*2}
    fn line(&self,class:&str,wait:Duration,cap:Duration)->String{
        format!("FP005_NORMAL_BROWSER_FINALITY_TIMING CLASS={class} POLLS={} POLL_MS_MAX={} POLL_MS_SUM={} WAIT_MS={} CAP_MS={}",
            self.polls,self.poll_ms_max,self.poll_ms_sum,wait.as_millis(),cap.as_millis())
    }
}
fn wait_finalized_receipt_until<C>(context:&mut C,until:Instant,
    mut poll:impl FnMut(&mut C)->Result<Option<u64>,root_setup::Refusal>)->Result<u64,root_setup::Refusal>{
    let begun=Instant::now();let cap=until.saturating_duration_since(begun);
    let mut timing=FinalityWaitTiming::default();
    let deadline=|timing:&FinalityWaitTiming|{
        eprintln!("{}",timing.line("deadline",begun.elapsed(),cap));
        eprintln!("FP005_NORMAL_BROWSER_FINALITY_WAIT CLASS=deadline");root_setup::Refusal::History
    };
    loop {
        if Instant::now()>=until {return Err(deadline(&timing));}
        let started=Instant::now();
        let finalized=poll(context);
        timing.poll(started.elapsed().as_millis());
        let finalized=finalized.map_err(|error|{
            eprintln!("{}",timing.line("poll",begun.elapsed(),cap));
            eprintln!("FP005_NORMAL_BROWSER_FINALITY_WAIT CLASS=poll");error
        })?;
        if Instant::now()>=until {return Err(deadline(&timing));}
        if let Some(slot)=finalized {
            let wait=begun.elapsed();
            if FinalityWaitTiming::slow(wait,cap) {eprintln!("{}",timing.line("slow",wait,cap));}
            return Ok(slot);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
/// Who reports a receipt that is not finalized yet. The lifecycle line keeps
/// its FP-058 shape; a browser action reports only after its failed wait.
#[derive(Clone,Copy)]
enum ReceiptReporter { Lifecycle{due:u64,run:u64}, Browser(&'static str) }
impl ReceiptReporter {
    fn prefix(self)->String{
        match self {
            Self::Lifecycle{due,run}=>format!("FP005_NORMAL_LIFECYCLE_RECEIPT_DIAGNOSTIC DUE={due} RUN={run}"),
            Self::Browser(kind)=>format!("FP005_NORMAL_BROWSER_RECEIPT_DIAGNOSTIC KIND={kind}"),
        }
    }
}
/// FP-080 diagnostic DATA after a failed finalized-receipt wait of a browser
/// action: one status line for the same signature, before the caller refuses.
fn browser_receipt_after_failed_wait(pair:&mut flashpoint_keeper::local_rehearsal::RetainedPairLocalMain,
    signature:&[u8;64],kind:&'static str){
    let mut reported=false;
    let who=ReceiptReporter::Browser(kind).prefix();
    match poll_original_finalized_receipt(pair,signature,Some((&mut reported,ReceiptReporter::Browser(kind)))) {
        Ok(Some(slot))=>eprintln!("{who} RECEIPT=finalized-late SLOT={slot}"),
        // The poll already printed its own line (not finalized, or finalized-error).
        Ok(None)=>{},Err(_) if reported=>{},
        Err(error)=>eprintln!("{who} RECEIPT=poll-refused CLASS={error:?}"),
    }
}
fn poll_original_finalized_receipt(pair:&mut flashpoint_keeper::local_rehearsal::RetainedPairLocalMain,
    signature:&[u8;64],diagnostic:Option<(&mut bool,ReceiptReporter)>)->Result<Option<u64>,root_setup::Refusal>{
    history(pair.serve_ready_for_browser_action())?;
    let(_,_,owner,profile)=history(pair.parts_mut())?;
    let receipt=history(owner.observe_original_index_transaction_receipt(profile,signature,&Commitment::Finalized))?;
    history(owner.validate_original_index_transaction_receipt(profile,&receipt))?;
    let Some(value)=receipt.original().receipt() else{
        if let Some((reported,reporter))=diagnostic {
            if !*reported {
                *reported=true;
                let who=reporter.prefix();
                let shape=match serde_json::from_slice::<Value>(receipt.original().response_body()) {
                    Ok(raw) if raw.get("result").is_some_and(Value::is_null)=>"result-null",
                    Ok(raw) if raw.get("result").and_then(|result|result.get("meta")).is_some_and(Value::is_null)=>"meta-null",
                    _=>"other-unavailable",
                };
                match owner.observe_index_signature_status_diagnostic(profile,signature) {
                    Ok(snapshot)=>{
                        let status=snapshot.statuses.first().and_then(Option::as_ref);
                        let class=match status.and_then(|row|row.commitment) {
                            None if status.is_none()=>"null",None=>"unknown",
                            Some(Commitment::Processed)=>"processed",Some(Commitment::Confirmed)=>"confirmed",
                            Some(Commitment::Finalized)=>"finalized",
                        };
                        let error=match status {None=>"null",Some(row) if row.error.is_some()=>"true",Some(_)=>"false"};
                        eprintln!("{who} RECEIPT={shape} STATUS={class} ERROR={error} CONTEXT_SLOT={} STATUS_SLOT={}",
                            snapshot.context_slot,status.map_or(0,|row|row.slot));
                    },
                    Err(_)=>eprintln!("{who} RECEIPT={shape} STATUS=unavailable ERROR=null CONTEXT_SLOT=0 STATUS_SLOT=0"),
                }
            }
        }
        return Ok(None);
    };
    if !value.get("meta").and_then(|meta|meta.get("err")).is_some_and(Value::is_null){
        // A finalized on-chain failure, told apart from an RPC or custody refusal.
        if let Some((reported,reporter))=diagnostic {
            *reported=true;eprintln!("{} RECEIPT=finalized-error",reporter.prefix());
        }
        return Err(root_setup::Refusal::History);
    }
    Ok(Some(value["slot"].as_u64().ok_or(root_setup::Refusal::History)?))
}
fn terminal_signature_bytes(signature:&str)->Result<[u8;64],root_setup::Refusal>{
    let bytes=history(STANDARD.decode(signature))?;
    if STANDARD.encode(&bytes)!=signature{return Err(root_setup::Refusal::History);}
    bytes.try_into().map_err(|_|root_setup::Refusal::History)
}
fn lifecycle_terminal_signature(signature:&str,saved:Option<[u8;64]>)->Result<[u8;64],root_setup::Refusal>{
    let exact=terminal_signature_bytes(signature)?;
    if saved!=Some(exact) {return Err(root_setup::Refusal::History);}
    Ok(exact)
}
#[derive(Debug,Clone,PartialEq,Eq)]
struct LifecycleArtifactBinding { id:String, run:u64, market_id:String }

fn lower_hex_64(value:&str)->bool{
    value.len()==64 && value.bytes().all(|byte|byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
/// The completed family is scoped to its two selected markets. Every other
/// lifecycle still executes; only its internally issued report row is omitted.
fn project_selected_lifecycle_artifacts(artifacts:Vec<Value>,issued:&[LifecycleArtifactBinding],
    semantic_ids:&[String],selected_bindings:&[Value])->Result<(Vec<Value>,Vec<String>),ActionRefusal>{
    if selected_bindings.len()!=2 || issued.is_empty() || issued.len()!=semantic_ids.len(){return Err(ActionRefusal::Original);}
    let mut selected:Vec<String>=Vec::with_capacity(2);
    for (index,binding) in selected_bindings.iter().enumerate(){
        let market=binding["market_id"].as_str().ok_or(ActionRefusal::Original)?;
        if binding["run_id"].as_str()!=Some(if index==0{"1"}else{"2"}) || !lower_hex_64(market)
            || selected.iter().any(|selected|selected.as_str()==market){return Err(ActionRefusal::Original);}
        selected.push(market.to_owned());
    }
    let mut by_id=BTreeMap::new();
    for (binding,semantic) in issued.iter().zip(semantic_ids){
        let fields=binding.id.split('-').collect::<Vec<_>>();
        let due=fields.get(2).and_then(|value|value.parse::<u64>().ok());
        if binding.id.as_str()!=semantic.as_str() || !matches!(binding.run,1|2) || !lower_hex_64(&binding.market_id)
            || fields.len()!=4 || fields[0]!="lifecycle" || fields[1]!=binding.run.to_string().as_str()
            || due.is_none_or(|value|!normal_joined::DUE_SECONDS.contains(&value) || fields[2]!=value.to_string().as_str())
            || !lower_hex_64(fields[3]) || by_id.insert(binding.id.as_str(),binding).is_some(){return Err(ActionRefusal::Original);}
    }
    let mut kept=Vec::with_capacity(artifacts.len());let mut refs=Vec::new();
    let mut seen=BTreeSet::new();let mut covered=[false;2];
    for artifact in artifacts{
        let id=artifact["id"].as_str().ok_or(ActionRefusal::Original)?;
        if let Some(binding)=by_id.get(id){
            let run=binding.run.to_string();
            if !seen.insert(id.to_owned()) || artifact["kind"]!="instruction"
                || artifact["source_owner"]!="same-retained-normal-actions"
                || artifact["run_id"].as_str()!=Some(run.as_str())
                || artifact["market_id"].as_str()!=Some(binding.market_id.as_str()){return Err(ActionRefusal::Original);}
            let index=(binding.run-1) as usize;
            if binding.market_id.as_str()==selected[index].as_str(){covered[index]=true;refs.push(id.to_owned());kept.push(artifact);}
        }else{
            if id.starts_with("lifecycle-"){return Err(ActionRefusal::Original);}
            kept.push(artifact);
        }
    }
    if seen.len()!=by_id.len() || covered.iter().any(|covered|!covered){return Err(ActionRefusal::Original);}
    Ok((kept,refs))
}

pub struct ActualNormalFamilyArtifacts {
    artifacts:Vec<Value>,families:Vec<Value>,svg_id:String,position_id:String,
}
impl ActualNormalFamilyArtifacts {
    pub fn into_parts(self)->(Vec<Value>,Vec<Value>,String,String){
        (self.artifacts,self.families,self.svg_id,self.position_id)
    }
}
pub struct RetainedNormalActions {
    pins:PublicPins,child_pid:u32,profile:[u8;32],next_due:usize,
    pub(super) active_wallet:Option<KnownWallet>,
    actions:usize,signing_calls:usize,artifacts:Vec<Value>,ids:BTreeSet<String>,
    lifecycle:BTreeMap<(u64,[u8;32]),Vec<u8>>,lifecycle_bindings:Vec<LifecycleArtifactBinding>,fault_tracked:Option<[u8;32]>,
    recovered_tenth:Option<String>,claim_position:Option<String>,export:Option<String>,
    fault_restart:Option<String>,model_capture:Option<Vec<u8>>,semantic:BTreeMap<&'static str,Vec<String>>,
}
impl RetainedNormalActions {
    pub fn from_retained(main:&mut NormalPairMain,pins:PublicPins,model:normal_model_capture::ModelCapture)
        ->Result<Self,root_setup::Refusal>{
        let (_,_,owner,profile)=history(main.main.parts_mut())?;
        if pins.admin!=main.admin.pubkey().to_bytes() || pins.buyer!=main.buyer.pubkey().to_bytes()
            || pins.program!=ID.to_bytes() || pins.genesis!=profile.bindings().genesis
            || pins.elf!=profile.bindings().elf_digest || main.starts[0].run_id!=1 || main.starts[1].run_id!=2 {
            return Err(root_setup::Refusal::History);
        }
        Ok(Self{pins,child_pid:owner.child_pid(),profile:profile.digest(),next_due:0,active_wallet:None,actions:0,signing_calls:0,
            artifacts:vec![],ids:BTreeSet::new(),lifecycle:BTreeMap::new(),lifecycle_bindings:vec![],fault_tracked:None,
            recovered_tenth:None,claim_position:None,export:None,fault_restart:None,
            model_capture:Some(model.into_public(&hex(&pins.instance))?),semantic:BTreeMap::new()})
    }
    fn same(&self,main:&mut NormalPairMain)->Result<(),root_setup::Refusal>{
        let (_,_,owner,profile)=history(main.main.parts_mut())?;
        if owner.child_pid()!=self.child_pid || profile.digest()!=self.profile{return Err(root_setup::Refusal::History);}
        Ok(())
    }
    fn add(&mut self,id:String,kind:&str,raw:&[u8],run:u64,market:Option<&str>,slot:u64,receipt:Option<String>)
        ->Result<String,root_setup::Refusal>{
        if raw.is_empty() || raw.len()>1_048_576 || !self.ids.insert(id.clone())
            || self.artifacts.len()>=128{return Err(root_setup::Refusal::History);}
        let encoded=STANDARD.encode(raw);let hash=hex(&sha(raw));
        if self.artifacts.iter().map(|v|v["raw_base64"].as_str().map(str::len).unwrap_or(0)).sum::<usize>()
            .checked_add(encoded.len()).is_none_or(|n|n>4*1024*1024){return Err(root_setup::Refusal::Budget);}
        self.artifacts.push(json!({"id":id,"kind":kind,"encoding":"base64","raw_base64":encoded,
            "sha256":hash,"length":raw.len(),"source_owner":"same-retained-normal-actions",
            "run_id":run.to_string(),"market_id":market,"context_slot":slot.to_string(),
            "receipt_sha256":if kind=="receipt"{Some(hash)}else{receipt}}));Ok(id)
    }
    pub(super) fn authenticate(&mut self,main:&mut NormalPairMain,wallet:KnownWallet,navigation:DocumentNavigation<'_>)
        ->Result<owned_public_control::CurrentFences,root_setup::Refusal>{
        let end=deadline(main)?;let NormalPairMain{main:pair,web,admin,buyer,..}=main;
        let browser=web.browser_mut()?;let mut signer=RamSignerKernel::new(admin,buyer,self.pins);
        let address=match wallet{KnownWallet::Admin=>admin.pubkey(),KnownWallet::Buyer=>buyer.pubkey()}.to_string();
        let mut fences=history(browser.select_wallet(&address,pair,end).map_err(|error|{
            let _=std::io::Write::write_fmt(&mut std::io::stderr(),format_args!("FP005_NORMAL_ACTION_REFUSAL PHASE=select-wallet ORIGINAL={:?}\n",error));error
        }))?;
        // Native setup completes after the retained Page first loads.
        // Reload once before first auth so profile admission sees that setup.
        if self.actions==0 {fences=history(browser.select_document(None,pair,end))?;}
        fences=match navigation {
            DocumentNavigation::None=>fences,
            DocumentNavigation::Market(market)=>history(browser.select_document(Some(market),pair,end))?,
            DocumentNavigation::BuyMarket(market)=>history(browser.select_buy_document(market,pair,end))?,
        };
        let auth_nonce=authentication_nonce(&self.pins,browser.bootstrap_root_nonce(),self.actions);
        let authentication=history(browser.authenticate(auth_nonce,wallet,&mut signer,pair,end).map_err(|error|{
            let _=std::io::Write::write_fmt(&mut std::io::stderr(),format_args!("FP005_NORMAL_ACTION_REFUSAL PHASE=auth-capture ORIGINAL={:?}\n",error));error
        }))?;
        let raw=authentication.public_bytes().to_vec();
        let id=self.add(format!("actual-auth-{}",self.actions),"store-json",&raw,1,None,0,None)?;
        self.semantic.entry("actual_authentication").or_default().push(id);
        self.signing_calls+=signer.signing_calls();self.actions+=1;self.active_wallet=Some(wallet);Ok(fences)
    }
    pub fn before_due(&mut self,main:&mut NormalPairMain,_collector:&mut normal_native_artifacts::NativeArtifactCollector,due:u64,member:FixedPairStartMember)
        ->Result<(),root_setup::Refusal>{
        self.same(main)?;
        if normal_joined::DUE_SECONDS.get(self.next_due)!=Some(&due){return Err(root_setup::Refusal::StageOrder);}
        if due==3301 {return Ok(());}
        self.lifecycle(main,match member{FixedPairStartMember::Hero=>1,FixedPairStartMember::Fault=>2},due)?;
        Ok(())
    }
    pub(super) fn before_due_step(&mut self,main:&mut NormalPairMain,due:u64,member:FixedPairStartMember)
        ->Result<bool,root_setup::Refusal>{
        self.same(main)?;
        if normal_joined::DUE_SECONDS.get(self.next_due)!=Some(&due){return Err(root_setup::Refusal::StageOrder);}
        if due==3301 {return Ok(false);}
        self.lifecycle_step(main,match member{FixedPairStartMember::Hero=>1,FixedPairStartMember::Fault=>2},due)
    }
    fn lifecycle(&mut self,main:&mut NormalPairMain,run:u64,due:u64)->Result<(),root_setup::Refusal>{
        for _ in 0..8 {if !self.lifecycle_step(main,run,due)? {return Ok(());}}
        Err(root_setup::Refusal::Budget)
    }
    fn refresh_completed_lifecycle(&self,main:&mut NormalPairMain,run:u64,due:u64)->Result<(),root_setup::Refusal>{
            // Before the Fault latch, reconcile its exact last signed packet
            // while that pre-fault Sender path is still admissible. Ordinary
            // successors already have retained finalized account proof.
            let refresh_end=deadline(main)?;
            let phase_started=Instant::now();
            {let NormalPairMain{main:pair,admin,buyer,..}=main;
                let(runner,cohort,owner,profile)=history(pair.parts_mut())?;
                let mut completed=Vec::new();
                for &(completed_run,id) in self.lifecycle.keys() {
                    if completed_run!=run {continue;}
                    let row=history(runner.store().intent(id))?.ok_or(root_setup::Refusal::History)?;
                    completed.push((id,row.observation_context_slot));
                }
                if let Some(id)=completed_refresh_id(run,due,self.fault_tracked,completed)? {
                    let prepared=history(runner.store_mut().capture_owned_demo_lifecycle_tracking(cohort,owner,profile,id))?
                        .ok_or(root_setup::Refusal::History)?;
                    let policy=history(flashpoint_keeper::auth::ServerAuthPolicy::from_store("http://127.0.0.1:4173",runner.store()))?;
                    let principal=Bootstrap::fresh_owned_history_principal_in(runner,profile.endpoint(),admin,buyer,&policy,profile);
                    let rpc=history(LoopbackRpc::new(profile.endpoint(),limits()))?.into_client();
                    let message=history(prepared.preparation.message())?;
                    let mut auth_clock=Bootstrap::genuine_history_auth_now;
                    let mut awaiting_finalized_bank=false;
                    let mut polls=0u64;
                    let flight=loop {
                        polls+=1;
                        let flight=flashpoint_keeper::sender::Sender::new(runner.store_mut(),ID.to_bytes())
                            .poll_owned_demo(id,&message,cohort,owner,&rpc,profile,
                                flashpoint_keeper::planner::PlannerPolicy{admission_window_slots:normal_joined::NORMAL_ADMISSION_WINDOW_SLOTS},
                                &policy,&principal,prepared.preparation.id(),0,&mut auth_clock);
                        if matches!(&flight.submitted,Ok(flashpoint_keeper::sender::SendOutcome::FinalizedSuccess))
                            && matches!(&flight.reconciled,Err(flashpoint_keeper::sender::SenderError::Demo(flashpoint_keeper::store::DemoControlError::Unavailable))) {
                            let floor=history(runner.store().context_floor())?;
                            let bank=history(rpc.slot(0))?;
                            if Instant::now()<refresh_end {
                                if !awaiting_finalized_bank {eprintln!("FP005_NORMAL_LIFECYCLE_FINALIZED_BANK_WAIT BANK_SLOT={} REQUIRED_SLOT={}",bank,floor);awaiting_finalized_bank=true;}
                                std::thread::sleep(Duration::from_millis(10));continue;
                            }
                        }
                        break flight;
                    };
                    lifecycle_phase(due,run,"refresh",phase_started,polls,format_args!(""));
                    if !matches!(&flight.submitted,Ok(flashpoint_keeper::sender::SendOutcome::FinalizedSuccess)) {
                        return Err(root_setup::Refusal::History);
                    }
                    history(flight.reconciled)?;
                }
            }
            Ok(())
    }
    fn lifecycle_step(&mut self,main:&mut NormalPairMain,run:u64,due:u64)->Result<bool,root_setup::Refusal>{
            let step_started=Instant::now();
            let phase_started=Instant::now();
            let selected={let(runner,cohort,owner,profile)=history(main.main.parts_mut())?;
                let snap=history(runner.store_mut().capture_owned_fixed_pair_member(cohort,owner,profile,run))?;
                let mut candidates=Vec::new();
                for id in &snap.run().intent_ids {
                    if self.lifecycle.contains_key(&(run,*id)){continue;}
                    let intent=history(runner.store().intent(*id))?.ok_or(root_setup::Refusal::History)?;
                    if !matches!(intent.transport,TransportState::Planned) || intent.eligibility!=SourceEligibility::Eligible{continue;}
                    candidates.push((*id,intent.command));
                }
                history(selected_market_priority(snap.run().fixture,&candidates))?};
            lifecycle_phase(due,run,"select",phase_started,0,format_args!(""));
            let Some(intent)=selected else {return Ok(false);};
            // Journal recovery reloads the Page. Its auth controller deliberately
            // retains no bearer across navigation; obtain a real fresh grant.
            let phase_started=Instant::now();
            if self.active_wallet!=Some(KnownWallet::Admin) {self.authenticate(main,KnownWallet::Admin,DocumentNavigation::None)?;}
            lifecycle_phase(due,run,"auth",phase_started,0,format_args!(""));
            let phase_started=Instant::now();
            let end=deadline(main)?;
            let parameters=json!({"run_id":run.to_string(),"intent_id":hex(&intent),"compute_unit_price":"17","response_fault":"none"});
            let mut journal_id=None;let mut original_unsigned=None;let action_nonce=nonce(&self.pins,"lifecycle",self.actions);
            let NormalPairMain{main:pair,web,admin,buyer,..}=main;
            let browser=web.browser_mut()?;let mut signer=RamSignerKernel::new(admin,buyer,self.pins);
            let terminal=history(browser.transact_action("lifecycle",&parameters,action_nonce,
                |observed,runner,cohort,owner,profile| {
                    let tracking=control(runner.store_mut().capture_owned_demo_lifecycle_tracking(cohort,owner,profile,intent))?
                        .ok_or(owned_public_control::Refusal::Phase)?;
                    let p=&tracking.preparation;
                    let action_deadline=match p.command().action {flashpoint_keeper::planner::CommandActionV1::CreateThenPause{admission_deadline_slot}|flashpoint_keeper::planner::CommandActionV1::ExtendThenResume{admission_deadline_slot}=>admission_deadline_slot,_=>0};
                    eprintln!("FP005_NORMAL_LIFECYCLE_PREPARED CONTEXT_SLOT={} DEADLINE_SLOT={} ACTION={:?}",p.context_slot(),action_deadline,p.command().action);
                    if p.run_id()!=run || p.intent_id()!=intent || p.operator()!=self.pins.admin
                        || p.profile_digest()!=profile.digest() || p.endpoint()!=profile.endpoint()
                        || tracking.signature.is_some() || tracking.attempted{return Err(owned_public_control::Refusal::Phase);}
                    let message=control(p.message())?;
                    let unsigned=control(bincode::serialize(&solana_transaction::Transaction::new_unsigned(message)))?;
                    if observed.packet!=unsigned{return Err(owned_public_control::Refusal::Pins);}
                    original_unsigned=Some(unsigned);
                    journal_id=Some(observed.journal.data().identity.id.clone());
                    // Root expectation is independently rebuilt from SAME saved
                    // HTTP preparation; incoming packet only compares its bytes.
                    let root_signer=RamSignerKernel::new(admin,buyer,self.pins);
                    Ok(RootExpectation::Lifecycle(control(root_signer.expect_lifecycle(KnownWallet::Admin,
                        p.command(),p.public_context(),p.blockhash()))?))
                },&mut signer,pair,end))?;
            lifecycle_phase(due,run,"browser-sign",phase_started,0,format_args!(""));
            let phase_started=Instant::now();
            self.signing_calls+=signer.signing_calls();self.actions+=1;
            let Outcome::Signed(signature)=terminal.outcome else{eprintln!("FP005_NORMAL_LIFECYCLE_TERMINAL OUTCOME={:?}",terminal.outcome);return Err(root_setup::Refusal::Terminal);};
            // C1 completion proves the wallet signature, while the original UI
            // POST still needs this SAME synchronous Main. Do not reload that
            // Page or poll an unsigned backend intent before its durable commit.
            loop {
                if Instant::now()>=end {browser.report_original_post_deadline();return Err(root_setup::Refusal::Budget);}
                history(pair.serve_ready_for_browser_action())?;
                if Instant::now()>=end {browser.report_original_post_deadline();return Err(root_setup::Refusal::Budget);}
                let stored={let(runner,_,_,_)=history(pair.parts_mut())?;
                    history(runner.store().intent(intent))?.is_some_and(|row|row.signed.is_some())};
                if stored {break;}
                std::thread::sleep(Duration::from_millis(1));
            }
            lifecycle_phase(due,run,"post",phase_started,0,format_args!(""));
            let phase_started=Instant::now();
            let saved={let(runner,_,_,_)=history(pair.parts_mut())?;
                history(runner.store().intent(intent))?.ok_or(root_setup::Refusal::History)?};
            let packet=saved.signed.as_ref().ok_or(root_setup::Refusal::History)?;
            let signature_bytes=lifecycle_terminal_signature(&signature,Some(packet.signature))?;
            eprintln!("FP005_NORMAL_LIFECYCLE_POST_STATE DUE={due} RUN={run} TRANSPORT={:?} ATTEMPTED={} ACCOUNTS_SATISFIED={} LAST_VALID_BLOCK_HEIGHT={} PACKET_CONTEXT_SLOT={} OBSERVATION_CONTEXT_SLOT={}",
                saved.transport,saved.attempted,saved.finalized_accounts_satisfied,
                packet.last_valid_block_height,packet.context_slot,saved.observation_context_slot);
            // The immutable packet is durable before this read-only wait. Do
            // not spend full native account captures on pending status polls;
            // the unchanged Sender still proves terminal and current accounts.
            let mut diagnosed=false;
            wait_finalized_receipt_until(pair,end,|pair|
                poll_original_finalized_receipt(pair,&signature_bytes,Some((&mut diagnosed,ReceiptReporter::Lifecycle{due,run}))))?;
            lifecycle_phase(due,run,"receipt-wait",phase_started,0,format_args!(""));
            let phase_started=Instant::now();
            let tracking={let(runner,cohort,owner,profile)=history(pair.parts_mut())?;
                let prepared=history(runner.store_mut().capture_owned_demo_lifecycle_tracking(cohort,owner,profile,intent))?
                    .ok_or(root_setup::Refusal::History)?;
                let policy=history(flashpoint_keeper::auth::ServerAuthPolicy::from_store("http://127.0.0.1:4173",runner.store()))?;
                let principal=Bootstrap::fresh_owned_history_principal_in(runner,profile.endpoint(),admin,buyer,&policy,profile);
                let rpc=history(LoopbackRpc::new(profile.endpoint(),limits()))?.into_client();
                let message=history(prepared.preparation.message())?;
                let mut auth_clock=Bootstrap::genuine_history_auth_now;
                // Finalize through the existing native poll-only owner while the
                // browser is idle, before starting its journal exchange.
                let mut awaiting_finalized_bank=false;
                // FP-058 diagnostic DATA: polls and poll time before and after
                // the first finalized signature status, with native slots.
                let (mut status_polls,mut bank_polls,mut poll_ns)=(0u64,0u64,0u128);
                let mut status_final:Option<Instant>=None;
                let (signed_finalized,signed_processed)=lifecycle_slots(&rpc);
                let flight=loop {let poll_started=Instant::now();
                    let flight=flashpoint_keeper::sender::Sender::new(runner.store_mut(),ID.to_bytes())
                    .poll_owned_demo(intent,&message,cohort,owner,&rpc,profile,
                        flashpoint_keeper::planner::PlannerPolicy{admission_window_slots:normal_joined::NORMAL_ADMISSION_WINDOW_SLOTS},
                        &policy,&principal,prepared.preparation.id(),0,&mut auth_clock);
                    poll_ns+=poll_started.elapsed().as_nanos();
                    if status_final.is_none() {status_polls+=1;} else {bank_polls+=1;}
                    if status_final.is_none() && matches!(&flight.submitted,Ok(flashpoint_keeper::sender::SendOutcome::FinalizedSuccess)) {
                        let (finalized,processed)=lifecycle_slots(&rpc);
                        let row=history(runner.store().intent(intent))?.ok_or(root_setup::Refusal::History)?;
                        let landed=row.signed.as_ref().and_then(|packet|rpc.signature_statuses(&[packet.signature]).ok())
                            .and_then(|snapshot|snapshot.statuses.first().cloned().flatten()).map_or(0,|status|status.slot);
                        lifecycle_phase(due,run,"status-wait",phase_started,status_polls,format_args!(
                            " POLL_MS={} SIGNED_FINALIZED_SLOT={signed_finalized} SIGNED_PROCESSED_SLOT={signed_processed} LANDED_SLOT={landed} FINALIZED_SLOT={finalized} PROCESSED_SLOT={processed} OBSERVATION_SLOT={} FLOOR={}",
                            poll_ns/1_000_000,row.observation_context_slot,history(runner.store().context_floor())?));
                        status_final=Some(Instant::now());poll_ns=0;
                    }
                    // Finalized signature status has a processed response context.
                    // Its immutable terminal receipt may therefore precede the
                    // finalized account bank reaching that retained context floor.
                    // Re-read through the same poll-only owner at the unchanged
                    // floor. The bank can catch up between capture and this probe.
                    if matches!(&flight.submitted,Ok(flashpoint_keeper::sender::SendOutcome::FinalizedSuccess))
                        && matches!(&flight.reconciled,Err(flashpoint_keeper::sender::SenderError::Demo(flashpoint_keeper::store::DemoControlError::Unavailable))) {
                        let floor=history(runner.store().context_floor())?;
                        let bank=history(rpc.slot(0))?;
                        if Instant::now()<end {
                            if !awaiting_finalized_bank {eprintln!("FP005_NORMAL_LIFECYCLE_FINALIZED_BANK_WAIT BANK_SLOT={} REQUIRED_SLOT={}",bank,floor);awaiting_finalized_bank=true;}
                            std::thread::sleep(Duration::from_millis(10));continue;
                        }
                    }
                    // Satisfied accounts can precede the original terminal receipt.
                    // Continue the existing poll-only owner; never send again.
                    if matches!(&flight.submitted, Ok(flashpoint_keeper::sender::SendOutcome::Pending | flashpoint_keeper::sender::SendOutcome::ReceiptAccepted | flashpoint_keeper::sender::SendOutcome::FinalizedAccountsSatisfied))
                        && flight.reconciled.is_ok() && Instant::now()<end {
                        std::thread::sleep(Duration::from_millis(10));continue;
                    }
                    break flight;
                };
                if let Some(started)=status_final {
                    let (finalized,processed)=lifecycle_slots(&rpc);
                    lifecycle_phase(due,run,"bank-wait",started,bank_polls,format_args!(
                        " POLL_MS={} FINALIZED_SLOT={finalized} PROCESSED_SLOT={processed} FLOOR={}",poll_ns/1_000_000,
                        history(runner.store().context_floor())?));
                }
                for (phase,error) in [("submitted",flight.submitted.as_ref().err()),("reconciled",flight.reconciled.as_ref().err())] {
                    if let Some(error)=error {
                        let class=match error {flashpoint_keeper::sender::SenderError::Store(_)=>"Store".to_owned(),
                            flashpoint_keeper::sender::SenderError::Packet(_)=>"Packet".to_owned(),
                            closed=>format!("{:?}",closed)};
                        let _=std::io::Write::write_fmt(&mut std::io::stderr(),format_args!("FP005_NORMAL_LIFECYCLE_POLL_REFUSAL PHASE={} CLASS={} SUBMITTED={:?} BEFORE_TRANSPORT={:?} BEFORE_ATTEMPTED={} BEFORE_ACCOUNTS_SATISFIED={}\n",phase,class,flight.submitted.as_ref().ok(),prepared.transport,prepared.attempted,prepared.accounts_satisfied));
                    }
                }
                history(flight.submitted)?;history(flight.reconciled)?;
                history(runner.store_mut().capture_owned_demo_lifecycle_tracking(cohort,owner,profile,intent))?
                    .ok_or(root_setup::Refusal::History)?};
            let phase_started=Instant::now();
            let recovered=history(browser.resume_journal(journal_id.as_deref().ok_or(root_setup::Refusal::History)?,
                nonce(&self.pins,"lifecycle-read",self.actions),pair,end))?;
            lifecycle_phase(due,run,"journal",phase_started,0,format_args!(""));
            lifecycle_phase(due,run,"total",step_started,0,format_args!(""));
            self.active_wallet=None;
            let packet=history(checked_signed_from_terminal(original_unsigned.as_deref().ok_or(root_setup::Refusal::History)?,
                &signature,recovered.signed_wire(),self.pins.admin))?;
            if tracking.transport!=TransportState::FinalizedSuccess || !tracking.attempted || !tracking.accounts_satisfied {
                let journal=history(serde_json::from_slice::<Value>(recovered.after()))?;
                let action_deadline=match tracking.preparation.command().action {flashpoint_keeper::planner::CommandActionV1::CreateThenPause{admission_deadline_slot}|flashpoint_keeper::planner::CommandActionV1::ExtendThenResume{admission_deadline_slot}=>admission_deadline_slot,_=>0};
                let _=std::io::Write::write_fmt(&mut std::io::stderr(),format_args!("FP005_NORMAL_LIFECYCLE_TRACKING TRANSPORT={:?} ATTEMPTED={} ACCOUNTS_SATISFIED={} OBSERVATION_SLOT={} DEADLINE_SLOT={} JOURNAL_FINALIZED={} JOURNAL_FAILED={}\n",tracking.transport,tracking.attempted,tracking.accounts_satisfied,tracking.observation_context_slot,action_deadline,journal["state"]=="finalized",journal["state"]=="failed"));
                return Err(root_setup::Refusal::History);
            }
            let market=hex(&history(FullTermsV1::decode(&tracking.preparation.command().original_terms))?
                .market_id().map_err(|_|root_setup::Refusal::History)?);
            let raw=history(lifecycle_artifact_bytes(due,&tracking,&packet,recovered.before(),recovered.after()))?;
            let id=self.add(format!("lifecycle-{run}-{due}-{}",hex(&intent)),"instruction",&raw,run,Some(&market),tracking.observation_context_slot,None)?;
            self.lifecycle_bindings.push(LifecycleArtifactBinding{id:id.clone(),run,market_id:market});
            self.semantic.entry("role_operator_intent").or_default().push(id);
            self.lifecycle.insert((run,intent),packet);
            if run==2 {self.fault_tracked=Some(intent);}
            // The existing scheduled collector indexes after lifecycle actions.
        Ok(true)
    }
    fn tenth_buy(&mut self,main:&mut NormalPairMain,collector:&mut normal_native_artifacts::NativeArtifactCollector)
        ->Result<(),root_setup::Refusal>{
        let mut phase="binding";
        let result=(||{
        if self.recovered_tenth.is_some(){return Err(root_setup::Refusal::StageOrder);}
        let binding=collector.market_bindings().iter().find(|row|row["run_id"]=="1").ok_or(root_setup::Refusal::History)?;
        let market_id=binding["market_id"].as_str().ok_or(root_setup::Refusal::History)?.to_owned();
        let market:Pubkey=history(binding["market_pda"].as_str().ok_or(root_setup::Refusal::History)?.parse())?;
        // Finish SAME FULL collection before authentication and sole Original.
        phase="current-view";
        history(main.main.collect_owned_public_read_view())?;
        phase="authentication";
        let fences=self.authenticate(main,KnownWallet::Buyer,DocumentNavigation::BuyMarket(&market_id))?;
        let end=deadline(main)?;let pins=self.pins;let buyer_key=main.buyer.pubkey();let token=main.buyer_token;
        let parameters=json!({"market_id":market_id,"outcome_label":"Yes","amount":"10","response_fault":"drop_once"});
        let intent=root_user_correlation(&pins,"tenth-buy",self.actions);
        let mut journal_id=None;
        let NormalPairMain{main:pair,web,admin,buyer,..}=main;
        let browser=web.browser_mut()?;let mut signer=RamSignerKernel::new(admin,buyer,pins);
        // Root selects the immutable draft and native lifetime while Page is idle.
        phase="prestate";
        let (draft,source_digest,preparation,numeric_before)={let(runner,cohort,owner,profile)=history(pair.parts_mut())?;
            let persisted_floor=history(runner.store().context_floor())?;
            let state=history(actual_market(owner,profile,market,persisted_floor))?;
            let source=history(selected_source(runner,cohort,profile,1,market,&state))?;
            let numeric_before=history(collector.capture_user_prestate(owner,profile,market,buyer_key,token,persisted_floor))?;
            let numeric_floor=persisted_floor.max(numeric_before.context_slot());
            // Choose the native quote floor after Store/numeric work, before sole Original.
            let fresh=history(owner.observe_original_user_lifetime(profile,numeric_floor))?;
            history(owner.validate_original_user_lifetime(profile,&fresh))?;
            let floor=fresh.latest().latest().context_slot;
            if floor<numeric_floor{return Err(root_setup::Refusal::History);}
            let source_digest=history(runner.store().demo_run(1))?.ok_or(root_setup::Refusal::History)?.source_digest;
            let position=Pubkey::find_program_address(&[state::seeds::POSITION,market.as_ref(),buyer_key.as_ref()],&ID).0;
            let current=history(current_fences(pins,&fences,runner,1,&state))?;
            let draft=BuyDraft{wallet:buyer_key,market,position,destination:token,outcome:0,gross:10_000_000,bps:1000,
                epoch:state.epoch,intent,referrer:None,open_position:false,open_referral:false,fences:current};
            eprintln!("FP005_NORMAL_BUY_AGE_PHASE PHASE=original STATE=begin MINIMUM_SLOT={floor}");
            let original_started=Instant::now();
            let preparation=history(n2b_intent::actual_owned::observe_buy_prestate(owner,profile,draft,source,floor))?;
            eprintln!("FP005_NORMAL_BUY_AGE_PHASE PHASE=original STATE=end MINIMUM_SLOT={floor} ORIGINAL_SLOT={} DURATION_MS={}",
                preparation.original_snapshot_slot(),original_started.elapsed().as_millis());
            (draft,source_digest,preparation,numeric_before)};
        let original_ready=Instant::now();
        // Release the native loan before pumping SAME Main for the Root SDK call.
        phase="sdk";
        let phase_started=Instant::now();buy_age_phase("sdk","begin",original_ready,phase_started);
        let sdk=history(browser.prepare_sdk_buy(&preparation,pair,end))?;
        buy_age_phase("sdk","end",original_ready,phase_started);
        phase="simulations";
        let phase_started=Instant::now();buy_age_phase("simulations","begin",original_ready,phase_started);
        let prepared={let(_,_,owner,profile)=history(pair.parts_mut())?;
            history(n2b_intent::actual_owned::finish_buy_preparation(owner,profile,preparation,sdk))?};
        buy_age_phase("simulations","end",original_ready,phase_started);
        let original_unsigned=prepared.original_packet().to_vec();
        phase="public-projection";
        let phase_started=Instant::now();buy_age_phase("public-projection","begin",original_ready,phase_started);
        let public={let(_,_,_,profile)=history(pair.parts_mut())?;
            public_user_preparation(&market_id,source_digest,profile,&prepared,n2b_intent::DraftEcho::Buy(draft))?};
        buy_age_phase("public-projection","end",original_ready,phase_started);
        // This public projection shares the held Original's lifetime and intent;
        // it contains no Root quantity, minimum shares or unsigned packet.
        phase="public-stage";
        let phase_started=Instant::now();buy_age_phase("public-stage","begin",original_ready,phase_started);
        let staged=pair.stage_public_user_preparation(&public,prepared.original_prestate(),prepared.original_lifetime());
        if staged.is_err(){history(pair.clear_public_user_preparation())?;return Err(root_setup::Refusal::History);}
        buy_age_phase("public-stage","end",original_ready,phase_started);
        eprintln!("FP005_NORMAL_PUBLIC_STAGE KIND=buy ID={} ORIGINAL_SLOT={}",
            public.id,prepared.original_prestate().original().snapshot().context_slot);
        let mut prepared=Some(prepared);
        let mut numeric_before=Some(numeric_before);
        let mut captured=None;
        phase="transaction";
        let phase_started=Instant::now();buy_age_phase("browser-transaction","begin",original_ready,phase_started);
        let terminal_result=browser.transact_user_action("buy",&parameters,nonce(&pins,"tenth-buy",self.actions),
            |observed,_browser,pair| {
                let prepared=prepared.take().ok_or(owned_public_control::Refusal::Phase)?;
                let (runner,_,owner,profile)=control(pair.parts_mut())?;
                // The actual Page unsigned quote has now been observed. Archive
                // the SAME Original and bind numeric proof before incoming/C1 arm.
                control(collector.capture_n2b_original("tenth-buy",owner,profile,&prepared,market))?;
                captured=Some(control(collector.bind_user_prestate(owner,profile,
                    numeric_before.take().ok_or(owned_public_control::Refusal::Phase)?,&prepared,&observed.packet))?);
                let state=actual_market(owner,profile,market,control(runner.store().context_floor())?)?;
                let current=current_fences(pins,&fences,runner,1,&state)?;
                let incoming=control(prepared.incoming_from_observed(&observed.packet,current,observed.journal.data()))?;
                journal_id=Some(observed.journal.data().identity.id.clone());
                Ok(RootExpectation::UserTransaction(UserTransactionRoot{prepared,incoming,current}))
            },&mut signer,pair,end);
        buy_age_phase("browser-transaction","end",original_ready,phase_started);
        // Clear SAME slot after both successful Terminal and transport/refusal.
        // An UNKNOWN journal still retains its immutable signed packet/lifetime.
        history(pair.clear_public_user_preparation())?;
        let terminal=history(terminal_result)?;
        self.signing_calls+=signer.signing_calls();self.actions+=1;
        let Outcome::Signed(signature)=terminal.outcome else{return Err(root_setup::Refusal::Terminal);};
        let signature_bytes=terminal_signature_bytes(&signature)?;
        let signing_before=signer.signing_calls();
        phase="receipt-wait";
        let read=recover_after_finalized_receipt(pair,end,|pair|poll_original_finalized_receipt(pair,&signature_bytes,None),
            |pair|{phase="journal-reload";history(browser.resume_journal(journal_id.as_deref().ok_or(root_setup::Refusal::History)?,
                nonce(&pins,"tenth-reload",self.actions),pair,end))});
        if read.is_err() && phase=="receipt-wait" {
            browser_receipt_after_failed_wait(pair,&signature_bytes,"tenth-buy");browser.report_receipt_wait_refusal();
        }
        let read=read?;
        phase="journal-unknown";
        if record_value(read.before()).map_err(|_|root_setup::Refusal::History)?["state"]!="UNKNOWN"{
            return Err(root_setup::Refusal::History);
        }
        history(require_same_recovery(read.before(),read.checked(),read.after(),signing_before,signer.signing_calls()))?;
        let signed=history(checked_signed_from_terminal(&original_unsigned,
            &signature,read.signed_wire(),pins.buyer))?;
        let raw=history(serde_json::to_vec(&json!({"schema":"fp005.actual-browser-unknown-recovery/v1",
            "before_base64":STANDARD.encode(read.before()),"checked_base64":STANDARD.encode(read.checked()),
            "after_base64":STANDARD.encode(read.after()),"wire_base64":STANDARD.encode(&signed),"signatures_before":signing_before,
            "signatures_after":signer.signing_calls()})))?;
        let id=self.add("tenth-buy-journal-recovery".into(),"store-json",&raw,1,Some(&market_id),0,None)?;
        self.semantic.insert("journal_unknown_reload",vec![id.clone()]);self.recovered_tenth=Some(id);
        phase="numeric-record";
        history(collector.record_tenth_browser_buy(main,captured.ok_or(root_setup::Refusal::History)?,&signed))?;
        eprintln!("FP005_NORMAL_PUBLIC_FINALIZED KIND=buy ID={} STATE=recorded",public.id);
        Ok(())
        })();
        if let Err(error)=&result {eprintln!("FP005_NORMAL_TENTH_REFUSAL PHASE={phase} CLASS={error:?}");}
        result
    }
    fn final_claim(&mut self,main:&mut NormalPairMain,collector:&mut normal_native_artifacts::NativeArtifactCollector)
        ->Result<(),root_setup::Refusal>{
        let binding=collector.market_bindings().iter().find(|row|row["run_id"]=="1").ok_or(root_setup::Refusal::History)?;
        let market_id=binding["market_id"].as_str().ok_or(root_setup::Refusal::History)?.to_owned();
        let market:Pubkey=history(binding["market_pda"].as_str().ok_or(root_setup::Refusal::History)?.parse())?;
        // The one existing action deadline covers the bounded finalized-prefix
        // catch-up too. No Claim quote, Original or signature exists before FULL.
        let end=deadline(main)?;
        history(main.main.collect_owned_public_read_view_until(end))?;
        let fences=self.authenticate(main,KnownWallet::Buyer,DocumentNavigation::Market(&market_id))?;
        let pins=self.pins;let wallet=main.buyer.pubkey();let destination=main.buyer_token;
        let position=Pubkey::find_program_address(&[state::seeds::POSITION,market.as_ref(),wallet.as_ref()],&ID).0;
        let intent=root_user_correlation(&pins,"claim",self.actions);
        let mut journal_id=None;
        let NormalPairMain{main:pair,web,admin,buyer,..}=main;
        let browser=web.browser_mut()?;let mut signer=RamSignerKernel::new(admin,buyer,pins);
        let (draft,source_digest,preparation)={let(runner,cohort,owner,profile)=history(pair.parts_mut())?;
            let persisted_floor=history(runner.store().context_floor())?;
            let state=history(actual_market(owner,profile,market,persisted_floor))?;
            let source=history(selected_source(runner,cohort,profile,1,market,&state))?;
            // Choose the native quote floor after Store work, before the immutable Original.
            let fresh=history(owner.observe_original_user_lifetime(profile,persisted_floor))?;
            history(owner.validate_original_user_lifetime(profile,&fresh))?;
            let floor=fresh.latest().latest().context_slot;
            if floor<persisted_floor{return Err(root_setup::Refusal::History);}
            let source_digest=history(runner.store().demo_run(1))?.ok_or(root_setup::Refusal::History)?.source_digest;
            let current=history(current_fences(pins,&fences,runner,1,&state))?;
            let draft=ClaimDraft{wallet,market,position,destination,intent,fences:current};
            eprintln!("FP005_NORMAL_CLAIM_AGE_PHASE PHASE=original STATE=begin MINIMUM_SLOT={floor}");
            let original_started=Instant::now();
            let preparation=history(n2b_intent::actual_owned::observe_claim_prestate(owner,profile,draft,source,floor))?;
            eprintln!("FP005_NORMAL_CLAIM_AGE_PHASE PHASE=original STATE=end MINIMUM_SLOT={floor} ORIGINAL_SLOT={} DURATION_MS={}",
                preparation.original_snapshot_slot(),original_started.elapsed().as_millis());
            (draft,source_digest,preparation)};
        let original_ready=Instant::now();
        let phase_started=Instant::now();claim_age_phase("sdk","begin",original_ready,phase_started);
        let packet=history(browser.prepare_sdk_claim(&preparation,pair,end))?;
        claim_age_phase("sdk","end",original_ready,phase_started);
        let phase_started=Instant::now();claim_age_phase("simulations","begin",original_ready,phase_started);
        let prepared={let(_,_,owner,profile)=history(pair.parts_mut())?;
            history(n2b_intent::actual_owned::finish_claim_preparation(owner,profile,preparation,packet))?};
        claim_age_phase("simulations","end",original_ready,phase_started);
        let original_unsigned=prepared.original_packet().to_vec();
        let phase_started=Instant::now();claim_age_phase("public-projection","begin",original_ready,phase_started);
        let public={let(_,_,_,profile)=history(pair.parts_mut())?;
            public_user_preparation(&market_id,source_digest,profile,&prepared,n2b_intent::DraftEcho::Claim(draft))?};
        claim_age_phase("public-projection","end",original_ready,phase_started);
        let phase_started=Instant::now();claim_age_phase("public-stage","begin",original_ready,phase_started);
        let staged=pair.stage_public_user_preparation(&public,prepared.original_prestate(),prepared.original_lifetime());
        if staged.is_err(){history(pair.clear_public_user_preparation())?;return Err(root_setup::Refusal::History);}
        claim_age_phase("public-stage","end",original_ready,phase_started);
        eprintln!("FP005_NORMAL_PUBLIC_STAGE KIND=claim ID={} ORIGINAL_SLOT={}",
            public.id,prepared.original_prestate().original().snapshot().context_slot);
        let mut prepared=Some(prepared);
        let mut claim_capture=None;
        let phase_started=Instant::now();claim_age_phase("browser-transaction","begin",original_ready,phase_started);
        let terminal_result=browser.transact_user_action("claim",&json!({"market_id":market_id,"response_fault":"none"}),
            nonce(&pins,"claim",self.actions),|observed,_browser,pair|{
                let prepared=prepared.take().ok_or(owned_public_control::Refusal::Phase)?;
                let(runner,cohort,owner,profile)=control(pair.parts_mut())?;
                // Both native GETs have completed. Keep independent Claim
                // accounting and held Original checks before Root arm and C1.
                control(collector.capture_n2b_original("final-claim",owner,profile,&prepared,market))?;
                claim_capture=Some(control(collector.prepare_claim_family(runner,cohort,owner,profile,
                    market,wallet,destination,prepared.original_packet()))?);
                let state=actual_market(owner,profile,market,control(runner.store().context_floor())?)?;
                let current=current_fences(pins,&fences,runner,1,&state)?;
                let incoming=control(prepared.incoming_from_observed(&observed.packet,current,observed.journal.data()))?;
                journal_id=Some(observed.journal.data().identity.id.clone());
                Ok(RootExpectation::UserTransaction(UserTransactionRoot{prepared,incoming,current}))
            },&mut signer,pair,end);
        claim_age_phase("browser-transaction","end",original_ready,phase_started);
        history(pair.clear_public_user_preparation())?;
        let terminal=history(terminal_result)?;
        self.signing_calls+=signer.signing_calls();self.actions+=1;
        let Outcome::Signed(signature)=terminal.outcome else{return Err(root_setup::Refusal::Terminal);};
        let signature_bytes=terminal_signature_bytes(&signature)?;
        let mut journal_reached=false;
        let read=recover_after_finalized_receipt(pair,end,|pair|poll_original_finalized_receipt(pair,&signature_bytes,None),
            |pair|{journal_reached=true;history(browser.resume_journal(journal_id.as_deref().ok_or(root_setup::Refusal::History)?,
                nonce(&pins,"claim-read",self.actions),pair,end))});
        if read.is_err() && !journal_reached {
            browser_receipt_after_failed_wait(pair,&signature_bytes,"final-claim");browser.report_receipt_wait_refusal();
        }
        let read=read?;
        let signed=history(checked_signed_from_terminal(&original_unsigned,
            &signature,read.signed_wire(),pins.buyer))?;
        if record_value(read.after()).map_err(|_|root_setup::Refusal::History)?["state"]!="finalized" {
            return Err(root_setup::Refusal::History);
        }
        let after={let(runner,_,owner,profile)=history(pair.parts_mut())?;
            let floor=history(runner.store().context_floor())?;
            let observation=history(owner.observe_original_user_accounts(profile,&[position.to_bytes(),destination.to_bytes()],floor))?;
            history(owner.validate_original_user_accounts(profile,&observation))?;
            let account=observation.original().snapshot().accounts[0].as_ref().ok_or(root_setup::Refusal::History)?;
            let state=history(state::Position::try_deserialize(&mut account.data.as_slice()))?;
            if !state.settled{return Err(root_setup::Refusal::History);}
            (observation.original().response_body().to_vec(),observation.original().snapshot().context_slot)};
        let id=self.add("final-claim-position".into(),"account-after",&after.0,1,Some(&market_id),after.1,None)?;
        self.claim_position=Some(id);
        // Finalized Claim is already immutable. The post-Claim accounting cut
        // gets its own existing action bound, still clipped by the whole run.
        history(collector.record_claim_family(main,claim_capture.ok_or(root_setup::Refusal::History)?,&signed,deadline(main)?))?;
        eprintln!("FP005_NORMAL_PUBLIC_FINALIZED KIND=claim ID={} STATE=recorded",public.id);
        history(collector.capture_accounting(main,"after-claim"))?;Ok(())
    }
    fn latch_fault(&mut self,main:&mut NormalPairMain)->Result<(),root_setup::Refusal>{
        let tracked=self.fault_tracked.ok_or(root_setup::Refusal::History)?;
        let(runner,cohort,owner,profile)=history(main.main.parts_mut())?;
        let run=history(runner.store().demo_run(2))?.ok_or(root_setup::Refusal::History)?;
        let rows=history(runner.store().revisions(7,run.fixture))?;
        let mut conflicting=history(flashpoint_keeper::events::decode_normalized(rows.last().ok_or(root_setup::Refusal::History)?))?;
        conflicting.ts=conflicting.ts.checked_add(1).ok_or(root_setup::Refusal::History)?;
        let conflict=history(flashpoint_keeper::events::encode_revision(&conflicting))?;
        let floor=history(runner.store().context_floor())?;
        let read=history(runner.store().demo_lifecycle_read_request(profile,2,tracked,floor))?;
        let original=history(owner.observe_original_demo_snapshot(profile,0,floor,&read))?;
        let policy=history(flashpoint_keeper::auth::ServerAuthPolicy::from_store("http://127.0.0.1:4173",runner.store()))?;
        let principal=Bootstrap::fresh_owned_history_principal_in(runner,profile.endpoint(),&main.admin,&main.buyer,&policy,profile);
        if !history(runner.store_mut().latch_owned_fixed_pair_revision_conflict(cohort,owner,original,&read,profile,
            &policy,&principal,&conflict,tracked,Bootstrap::genuine_history_auth_now))?{return Err(root_setup::Refusal::History);}
        Ok(())
    }
    pub fn after_due(&mut self,main:&mut NormalPairMain,collector:&mut normal_native_artifacts::NativeArtifactCollector,due:u64)
        ->Result<(),root_setup::Refusal>{
        if normal_joined::DUE_SECONDS.get(self.next_due)!=Some(&due){return Err(root_setup::Refusal::StageOrder);}
        match due {
            3300=>{
                self.tenth_buy(main,collector)?;
            },
            3301=>{
                // The previous Fault Resume remains pollable only before the
                // source-fault latch. After it, only the new canonical Pause
                // may enter the owned Sender path.
                self.refresh_completed_lifecycle(main,2,due)?;
                self.latch_fault(main)?;
                self.lifecycle(main,2,due)?;
                let retained=self.lifecycle.clone();let signing_before=self.signing_calls;
                let listener_before=history(main.main.address())?;
                let receipt=history(main.main.restart_same_store())?;
                let listener_after=history(main.main.address())?;
                if receipt["class"]!="actual_root_main_store_restart"
                    || receipt["protected_image_before"]!=receipt["protected_image_after"]
                    || receipt["run_ids"]!=json!([1,2]) || receipt["native_child_pid"].as_u64()!=Some(u64::from(self.child_pid))
                    || !same_listener_restart_receipt(&receipt,listener_before,listener_after)
                    || self.signing_calls!=signing_before || self.lifecycle!=retained {
                    return Err(root_setup::Refusal::History);
                }
                for field in ["sqlite_closed","writer_unlocked_and_dropped","same_database_reopened",
                    "fresh_store_incarnation","listener_closed_before_reopen",
                    "root_process_continuous","native_process_continuous"] {
                    if receipt[field]!=true{return Err(root_setup::Refusal::History);}
                }
                self.same(main)?;
                let raw=history(serde_json::to_vec(&receipt))?;
                self.fault_restart=Some(self.add("fault-same-store-restart".into(),"store-json",&raw,2,None,0,None)?);},
            5700=>self.final_claim(main,collector)?,
            _=>{},
        }
        self.next_due+=1;Ok(())
    }
    pub fn finish(mut self,main:&mut NormalPairMain,collector:&mut normal_native_artifacts::NativeArtifactCollector)
        ->Result<ActualNormalFamilyArtifacts,root_setup::Refusal>{
        self.same(main)?;
        if self.next_due!=normal_joined::DUE_SECONDS.len() || self.recovered_tenth.is_none()
            || self.claim_position.is_none() || self.fault_restart.is_none(){return Err(root_setup::Refusal::History);}
        let captured=history(collector.capture_family_components(main,deadline(main)?))?;
        let expected_position=captured.hero_position().clone();let mut components=captured.into_components();
        let binding=collector.market_bindings().iter().find(|row|row["run_id"]=="1").ok_or(root_setup::Refusal::History)?;
        let market_id=binding["market_id"].as_str().ok_or(root_setup::Refusal::History)?.to_owned();
        let market=binding["market_pda"].as_str().ok_or(root_setup::Refusal::History)?.to_owned();
        // The actual same-wallet authentication restores the Profile UI link
        // after Claim journal reload. Its public signature is retained below.
        self.authenticate(main,KnownWallet::Buyer,DocumentNavigation::None)?;
        let end=deadline(main)?;
        let export=history(main.web.browser_mut()?.export_result_svg(&market_id,&market,nonce(&self.pins,"svg",self.actions),&mut main.main,end))?;
        let metadata=history(svg_public_metadata(export.bytes()))?;
        history(checked_svg_position(&metadata,&market_id,&market,&main.buyer.pubkey().to_string(),&expected_position))?;
        let svg_id=self.add("final-result-svg".into(),"svg",export.bytes(),1,Some(&market_id),0,None)?;
        self.export=Some(svg_id.clone());
        let position_id=self.claim_position.take().ok_or(root_setup::Refusal::History)?;
        let card_raw=history(serde_json::to_vec(&metadata))?;
        let card_id=self.add("final-result-card-position".into(),"store-json",&card_raw,1,Some(&market_id),0,None)?;
        for required in ["same_finalized_position_snapshot","actual_downloaded_svg","explicit_opt_in","honest_native_yes_context"] {
            components.entry("contextual_export_privacy".into()).or_default().insert(required.into(),vec![svg_id.clone(),position_id.clone(),card_id.clone()]);
        }
        let journal=self.recovered_tenth.as_ref().ok_or(root_setup::Refusal::History)?;
        for required in ["actual_browser_journal","lost_response_unknown","same_original_packet_and_lifetime","zero_second_signing_or_buy"] {
            components.entry("journal_unknown_reload".into()).or_default().insert(required.into(),vec![journal.clone()]);
        }
        let restart=self.fault_restart.as_ref().ok_or(root_setup::Refusal::History)?;
        for required in ["same_store_and_run_restart","preserved_history"] {
            components.entry("source_fault_pause_restart".into()).or_default().insert(required.into(),vec![restart.clone()]);
        }
        let authentication=self.semantic.get("actual_authentication").cloned().ok_or(root_setup::Refusal::History)?;
        let lifecycle=self.semantic.get("role_operator_intent").cloned().ok_or(root_setup::Refusal::History)?;
        let (artifacts,lifecycle)=history(project_selected_lifecycle_artifacts(std::mem::take(&mut self.artifacts),
            &self.lifecycle_bindings,&lifecycle,collector.market_bindings()))?;
        self.artifacts=artifacts;
        for required in ["actual_authentication","native_role_binding","prepared_operator_intent","actual_role_wallet_signature"] {
            components.entry("role_operator_intent".into()).or_default().insert(required.into(),[authentication.clone(),lifecycle.clone()].concat());
        }
        let model=self.model_capture.take().ok_or(root_setup::Refusal::History)?;
        let model_id=self.add("actual-model-owner-assessment".into(),"store-json",&model,1,None,0,None)?;
        for required in ["four_normal_model_paths","all_declared_broken_branches","external_unknown_labels"] {
            components.entry("map_broken_branches".into()).or_default().insert(required.into(),vec![model_id.clone()]);
        }
        let(families,missing)=history(frozen_family_rows(&components))?;
        let known:BTreeSet<&str>=collector.retained_artifacts().iter().chain(&self.artifacts)
            .filter_map(|artifact|artifact["id"].as_str()).collect();
        if families.iter().flat_map(|row|row["artifact_ids"].as_array().into_iter().flatten())
            .any(|id|id.as_str().is_none_or(|id|!known.contains(id))){return Err(root_setup::Refusal::History);}
        if !missing.is_empty(){
            for(family,component)in missing {eprintln!("FP005_NORMAL_ACTIONS_MISSING_SEMANTIC_COMPONENT {family}/{component}");}
            return Err(root_setup::Refusal::History);
        }
        Ok(ActualNormalFamilyArtifacts{artifacts:self.artifacts,families,svg_id,position_id})
    }
}
fn frozen_family_rows(components:&BTreeMap<String,BTreeMap<String,Vec<String>>>)
    ->Result<(Vec<Value>,Vec<(String,String)>),ActionRefusal>{
    let frozen=normal_native_artifacts::frozen_family_requirements().map_err(|_|ActionRefusal::IncompleteFamily)?;
    let cases=frozen.as_array().ok_or(ActionRefusal::IncompleteFamily)?;
    if cases.len()!=12{return Err(ActionRefusal::IncompleteFamily);}
    let mut rows=Vec::new();let mut missing=Vec::new();
    for case in cases {
        let id=case["id"].as_str().ok_or(ActionRefusal::IncompleteFamily)?;
        let mut references=BTreeSet::new();let before=missing.len();
        for required in case["requires"].as_array().ok_or(ActionRefusal::IncompleteFamily)? {
            let required=required.as_str().ok_or(ActionRefusal::IncompleteFamily)?;
            // Only consuming SAME Store completion may add independent rebuild
            // equality. The joined assembler already owns that final step.
            if id=="indexer_completeness_rebuild" && required=="independent_rebuild_equality"{continue;}
            match components.get(id).and_then(|row|row.get(required)) {
                Some(refs) if !refs.is_empty() && refs.iter().all(|id|!id.is_empty())=>references.extend(refs.iter().cloned()),
                _=>missing.push((id.to_owned(),required.to_owned())),
            }
        }
        if missing.len()==before {
            rows.push(json!({"id":id,"status":if id=="indexer_completeness_rebuild"{"retained-index-captured"}else{"satisfied"},
                "artifact_ids":references.into_iter().collect::<Vec<_>>()}));
        }
    }Ok((rows,missing))
}
fn svg_public_metadata(bytes:&[u8])->Result<Value,ActionRefusal>{
    let text=std::str::from_utf8(bytes).map_err(|_|ActionRefusal::Original)?;
    if bytes.is_empty() || bytes.len()>262144 || text.matches("<metadata>").count()!=1 || text.matches("</metadata>").count()!=1 {
        return Err(ActionRefusal::Original);}
    let(_,tail)=text.split_once("<metadata>").ok_or(ActionRefusal::Original)?;
    let(raw,_)=tail.split_once("</metadata>").ok_or(ActionRefusal::Original)?;
    // The existing share owner escapes all five XML text entities. This
    // decoder accepts only that exact public JSON text, never scripts/DOM.
    let mut decoded=String::new();let mut remaining=raw;
    while let Some(at)=remaining.find('&') {
        decoded.push_str(&remaining[..at]);remaining=&remaining[at..];
        let mut known=false;
        for(entity,ch)in [("&amp;",'&'),("&lt;",'<'),("&gt;",'>'),("&quot;",'"'),("&apos;",'\'')] {
            if remaining.starts_with(entity){decoded.push(ch);remaining=&remaining[entity.len()..];known=true;break;}
        }
        if !known{return Err(ActionRefusal::Original);}
    }
    decoded.push_str(remaining);serde_json::from_str(&decoded).map_err(|_|ActionRefusal::Original)
}
fn checked_svg_position(metadata:&Value,market_id:&str,market:&str,wallet:&str,expected_position:&Value)->Result<(),ActionRefusal>{
    let position=&metadata["position"];let context=&metadata["position_context"];
    if metadata["wallet"]!=wallet || metadata["market"]!=market || metadata["market_id"]!=market_id
        || metadata["commitment"]!="finalized" || metadata["coverage"]["complete"]!=true
        || metadata["coverage"]["origin_admitted"]!=true || metadata["coverage"]["unknown_reasons"]!=json!([])
        || position["wallet"]!=wallet || position["market"]!=market || position["status"]!="resolved"
        || position["availability"]!="available" || position["unknown_reasons"]!=json!([])
        || context["kind"]!="equalizer" || context["selected_outcome"]!="0" || context["winning_outcome"]!="0"
        || context["market_id"]!=market_id || context["market"]!=market || context["wallet"]!=wallet
        || !metadata["snapshot_id"].as_str().is_some_and(|id|id.len()==64)
        || position!=expected_position{return Err(ActionRefusal::Original);}
    Ok(())
}
#[cfg(test)] mod selected_lifecycle_report_controls {
    use super::*;
    fn binding(run:u64,marker:char,market:char)->LifecycleArtifactBinding{
        LifecycleArtifactBinding{id:format!("lifecycle-{run}-3300-{}",marker.to_string().repeat(64)),
            run,market_id:market.to_string().repeat(64)}
    }
    fn artifact(binding:&LifecycleArtifactBinding)->Value{
        json!({"id":binding.id.clone(),"kind":"instruction","source_owner":"same-retained-normal-actions",
            "run_id":binding.run.to_string(),"market_id":binding.market_id.clone()})
    }
    fn selected()->Vec<Value>{vec![json!({"run_id":"1","market_id":"a".repeat(64)}),
        json!({"run_id":"2","market_id":"b".repeat(64)})]}
    fn project(artifacts:Vec<Value>,issued:&[LifecycleArtifactBinding])->Result<(Vec<Value>,Vec<String>),ActionRefusal>{
        let semantic=issued.iter().map(|binding|binding.id.clone()).collect::<Vec<_>>();
        project_selected_lifecycle_artifacts(artifacts,issued,&semantic,&selected())
    }
    #[test] fn selected_family_projects_both_runs_without_relabelling_other_lifecycle(){
        let issued=vec![binding(1,'1','a'),binding(1,'2','c'),binding(2,'3','b'),binding(2,'4','d')];
        let other=json!({"id":"other-native","kind":"instruction","market_id":"e".repeat(64)});
        let mut artifacts=issued.iter().map(artifact).collect::<Vec<_>>();artifacts.push(other.clone());
        let (kept,refs)=project(artifacts,&issued).unwrap();
        assert_eq!(refs,vec![issued[0].id.clone(),issued[2].id.clone()]);
        assert_eq!(kept,vec![artifact(&issued[0]),artifact(&issued[2]),other]);
    }
    #[test] fn selected_lifecycle_is_required_per_run(){
        let issued=vec![binding(1,'1','a'),binding(2,'2','d')];
        assert_eq!(project(issued.iter().map(artifact).collect(),&issued),Err(ActionRefusal::Original));
    }
    #[test] fn issued_lifecycle_and_semantic_ids_must_match_exactly(){
        let issued=vec![binding(1,'1','a'),binding(2,'2','b')];
        let rows=issued.iter().map(artifact).collect::<Vec<_>>();
        assert_eq!(project(vec![rows[0].clone()],&issued),Err(ActionRefusal::Original));
        assert_eq!(project_selected_lifecycle_artifacts(rows.clone(),&issued,&[issued[0].id.clone()],&selected()),Err(ActionRefusal::Original));
        assert_eq!(project(vec![rows[0].clone(),rows[0].clone(),rows[1].clone()],&issued),Err(ActionRefusal::Original));
        let mut extra=rows.clone();extra.push(json!({"id":format!("lifecycle-2-3300-{}","f".repeat(64))}));
        assert_eq!(project(extra,&issued),Err(ActionRefusal::Original));
    }
    #[test] fn lifecycle_metadata_cannot_disguise_kind_source_run_or_canonical_market(){
        let issued=vec![binding(1,'1','a'),binding(2,'2','b')];
        let rows=issued.iter().map(artifact).collect::<Vec<_>>();
        for (field,value) in [("kind",json!("store-json")),("source_owner",json!("other")),
            ("run_id",json!("2")),("market_id",json!("c".repeat(64)))] {
            let mut changed=rows.clone();changed[0][field]=value;
            assert_eq!(project(changed,&issued),Err(ActionRefusal::Original));
        }
        let mut bad_id=issued.clone();bad_id[0].id="foreign-id".into();
        assert_eq!(project(rows,&bad_id),Err(ActionRefusal::Original));
    }
}

#[cfg(test)] mod lifecycle_artifact_wire_controls {
    use super::*;
    use flashpoint_keeper::{planner::{CommandActionV1,CommandBasisV1,CommandV1,MarketStatusV1,
        ObservedMarketV1,VoidReasonV1},sender::PublicContext,
        store::{DemoLifecyclePreparation,DemoLifecycleTracking}};

    #[derive(serde::Serialize)]
    struct PreparationFixture {
        version:u16,id:[u8;32],run_id:u64,intent_id:[u8;32],fixture:u64,
        source_digest:[u8;32],profile_digest:[u8;32],transport_mode:String,endpoint:String,
        operator:[u8;32],expected_cursor:u64,command:CommandV1,public_context:PublicContext,
        config_seq:u64,admission_context_slot:u64,context_slot:u64,blockhash:[u8;32],
        last_valid_block_height:u64,required_wallets:Vec<[u8;32]>,message_digest:[u8;32],
        payload_digest:[u8;32],
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Envelope {
        schema:String,due_seconds:u64,preparation:DemoLifecyclePreparation,tracking:String,
        attempted:bool,accounts_satisfied:bool,wire_base64:String,
        journal_before_base64:String,journal_after_base64:String,
    }
    fn late_pause()->DemoLifecycleTracking {
        let expected=ObservedMarketV1{account_version:1,status:MarketStatusV1::Open,epoch:0,
            lifecycle_seq:1,event_seq:1,admission_deadline_slot:100,winning_outcome:0,
            void_reason:VoidReasonV1::None,resolution_ref:[0;32],winning_shares:0,
            // The public funded_direct20 case reaches this value before Fault Pause.
            outcome_shares:vec![723_112_367_689_414_423_347,u128::MAX],
            paid_winnings:0,paid_cashback:0,paid_refunds:0};
        let context=PublicContext{fee_payer:[1;32],creation_payer:[2;32],creator:[3;32],
            resolver:[4;32],pauser:[5;32],usdc_mint:[6;32],rent_refund_to:[7;32],
            admin:[8;32],compute_unit_price_micro_lamports:0};
        let fixture=PreparationFixture{version:1,id:[9;32],run_id:2,intent_id:[10;32],fixture:91,
            source_digest:[11;32],profile_digest:[12;32],transport_mode:"local".into(),
            endpoint:"http://127.0.0.1:8899".into(),operator:[8;32],expected_cursor:1,
            command:CommandV1{version:1,basis:CommandBasisV1{genesis:[13;32],program:ID.to_bytes(),
                source:7,fixture:91,seq:6,projection_digest:[14;32],context_slot:100},
                original_terms:vec![1,2,3],expected:Some(expected),action:CommandActionV1::Pause},
            public_context:context,config_seq:1,admission_context_slot:100,context_slot:100,
            blockhash:[15;32],last_valid_block_height:250,required_wallets:vec![[8;32]],
            message_digest:[16;32],payload_digest:[17;32]};
        let preparation:DemoLifecyclePreparation=serde_json::from_slice(&serde_json::to_vec(&fixture).unwrap()).unwrap();
        DemoLifecycleTracking{preparation,signature:None,wire_digest:None,
            transport:TransportState::FinalizedSuccess,attempted:true,accounts_satisfied:true,
            observation_context_slot:100,currently_eligible:false}
    }
    #[test]
    fn late_pause_artifact_preserves_exact_u128_and_schema_without_value_roundtrip(){
        let tracking=late_pause();
        let raw=lifecycle_artifact_bytes(3301,&tracking,&[1,2],b"before",b"after").unwrap();
        let text=std::str::from_utf8(&raw).unwrap();
        assert!(text.contains("723112367689414423347"));
        assert!(text.contains(&u128::MAX.to_string()));
        let decoded:Envelope=serde_json::from_slice(&raw).unwrap();
        assert_eq!(decoded.schema,"fp005.actual-lifecycle/v1");
        assert_eq!(decoded.due_seconds,3301);
        assert_eq!(decoded.preparation,tracking.preparation);
        assert_eq!(decoded.tracking,"FinalizedSuccess");
        assert!(decoded.attempted && decoded.accounts_satisfied);
        assert_eq!(decoded.wire_base64,STANDARD.encode([1,2]));
        assert_eq!(decoded.journal_before_base64,STANDARD.encode(b"before"));
        assert_eq!(decoded.journal_after_base64,STANDARD.encode(b"after"));
        let overflow=text.replace(&u128::MAX.to_string(),"340282366920938463463374607431768211456");
        assert!(serde_json::from_str::<Envelope>(&overflow).is_err());
        let malformed=text.replace("723112367689414423347","-1");
        assert!(serde_json::from_str::<Envelope>(&malformed).is_err());
    }
}

#[cfg(test)] mod family_finish_controls {
    use super::*;
    fn all()->BTreeMap<String,BTreeMap<String,Vec<String>>>{
        let cases=normal_native_artifacts::frozen_family_requirements().unwrap();
        cases.as_array().unwrap().iter().map(|case|(case["id"].as_str().unwrap().into(),case["requires"].as_array().unwrap().iter()
            .map(|required|(required.as_str().unwrap().into(),vec!["synthetic-component-reference".into()])).collect())).collect()
    }
    #[test] fn exact_missing_range_and_void_components_stay_open(){
        let mut components=all();components.get_mut("quote_minshares_range").unwrap().remove("actual_error_and_state_digests");
        components.get_mut("accounting_referral_void").unwrap().remove("void_refund_accounting");
        let(rows,missing)=frozen_family_rows(&components).unwrap();assert_eq!(rows.len(),10);
        assert_eq!(missing,vec![("quote_minshares_range".into(),"actual_error_and_state_digests".into()),("accounting_referral_void".into(),"void_refund_accounting".into())]);
    }
    #[test] fn retained_index_is_pending_independent_rebuild(){
        let mut components=all();components.get_mut("indexer_completeness_rebuild").unwrap().remove("independent_rebuild_equality");
        let(rows,missing)=frozen_family_rows(&components).unwrap();assert!(missing.is_empty());
        assert_eq!(rows.iter().find(|row|row["id"]=="indexer_completeness_rebuild").unwrap()["status"],"retained-index-captured");
    }
    #[test] fn empty_references_do_not_satisfy_native_component(){
        let mut components=all();components.get_mut("real_sbf_buy_lifecycle_claim").unwrap().insert("finalized_claim".into(),vec![]);
        let(rows,missing)=frozen_family_rows(&components).unwrap();assert_eq!(rows.len(),11);
        assert_eq!(missing,vec![("real_sbf_buy_lifecycle_claim".into(),"finalized_claim".into())]);
    }
    #[test] fn metadata_malformed_or_duplicate_entity_refuses(){
        assert!(svg_public_metadata(b"<svg><metadata>{&bogus;}</metadata></svg>").is_err());
        assert!(svg_public_metadata(b"<svg><metadata>{}</metadata><metadata>{}</metadata></svg>").is_err());
    }
    #[test] fn selected_result_svg_accepts_owner_receipt_without_consent_field_and_refuses_mismatches(){
        use flashpoint_keeper::indexer::read_api::{CompletedPositionContextDto,FinancialRowDto};
        use flashpoint_keeper::social::share::ShareMetadata;
        // The producer DTO has no consent_version. The browser owner gates the
        // download with explicit opt-in before this public receipt is checked.
        let market_id="a".repeat(64);let other_id="b".repeat(64);
        let market=Pubkey::new_from_array([7;32]).to_string();
        let wallet=Pubkey::new_from_array([8;32]).to_string();
        let owner=ShareMetadata{schema_version:2,profile_version:Some("1".into()),
            financial_snapshot_id:"d".repeat(64),wallet:wallet.clone(),market:market.clone(),
            market_id:market_id.clone(),period:"7d".into(),snapshot_id:"c".repeat(64),
            as_of:"42".into(),as_of_unix:"1700000000".into(),commitment:"finalized".into(),
            expires_at:"1700000300".into(),referrer_target:"/markets/selected".into(),
            title:"Selected".into(),description:"Finalized".into(),stats:json!({}),
            position:Some(FinancialRowDto{kind:"history",wallet:wallet.clone(),
                market:Some(market.clone()),source_id:Some("7".into()),fixture_id:Some("91".into()),
                status:Some("resolved"),terminal_time:Some("1700000000".into()),
                availability:"available",unknown_reasons:vec![],gross:Some("1000000".into()),
                profit:Some("1000000".into()),roi:None,resolved_count:None,
                void_refunded_volume:None,buy_count:None,winnings:None,cashback:None,
                entitlement:None,paid:None,claimable:None,refund:None,referral:None}),
            position_context:Some(CompletedPositionContextDto{kind:"equalizer",wallet:wallet.clone(),
                market:market.clone(),market_id:market_id.clone(),period:"7d".into(),
                source_id:"7".into(),fixture_id:"91".into(),status:"resolved",k:"2".into(),
                template_id:"1".into(),template_version:"1".into(),question_key:"key".into(),
                equalizer_side:"2".into(),equalizer_period:"2".into(),
                selected_outcome:"0".into(),winning_outcome:"0".into()}),
            coverage:json!({"complete":true,"origin_admitted":true,"unknown_reasons":[]}),
            open_positions:vec![]};
        let value=serde_json::to_value(owner).unwrap();
        let position=value["position"].clone();
        // The ShareCard SVG owner projects these public fields from ShareMetadata.
        let metadata=json!({"wallet":value["wallet"],"market":value["market"],
            "market_id":value["market_id"],"period":value["period"],
            "snapshot_id":value["snapshot_id"],"as_of":value["as_of"],
            "as_of_unix":value["as_of_unix"],"commitment":value["commitment"],
            "profile_version":value["profile_version"],
            "financial_snapshot_id":value["financial_snapshot_id"],
            "expires_at":value["expires_at"],"referrer_target":value["referrer_target"],
            "position":position,"position_context":value["position_context"],
            "coverage":value["coverage"]});
        let svg=format!("<svg><metadata>{metadata}</metadata></svg>");
        let admitted=svg_public_metadata(svg.as_bytes()).unwrap();
        assert_eq!(checked_svg_position(&admitted,&market_id,&market,&wallet,&position),Ok(()));
        let mut wrong_top=admitted.clone();wrong_top["market_id"]=json!(other_id);
        assert_eq!(checked_svg_position(&wrong_top,&market_id,&market,&wallet,&position),Err(ActionRefusal::Original));
        let mut wrong_context=admitted.clone();wrong_context["position_context"]["market_id"]=json!(other_id);
        assert_eq!(checked_svg_position(&wrong_context,&market_id,&market,&wallet,&position),Err(ActionRefusal::Original));
        let mut wrong_wallet=admitted.clone();wrong_wallet["wallet"]=json!(Pubkey::new_from_array([9;32]).to_string());
        assert_eq!(checked_svg_position(&wrong_wallet,&market_id,&market,&wallet,&position),Err(ActionRefusal::Original));
        let mut wrong_finality=admitted.clone();wrong_finality["commitment"]=json!("confirmed");
        assert_eq!(checked_svg_position(&wrong_finality,&market_id,&market,&wallet,&position),Err(ActionRefusal::Original));
        let mut wrong_coverage=admitted.clone();wrong_coverage["coverage"]["complete"]=json!(false);
        assert_eq!(checked_svg_position(&wrong_coverage,&market_id,&market,&wallet,&position),Err(ActionRefusal::Original));
        let mut wrong_position=admitted;wrong_position["position"]["profit"]=json!("999999");
        assert_eq!(checked_svg_position(&wrong_position,&market_id,&market,&wallet,&position),Err(ActionRefusal::Original));
    }
}

fn checked_signed_from_terminal(unsigned:&[u8],signature:&str,signed:&[u8],wallet:[u8;32])
    ->Result<Vec<u8>,ActionRefusal>{
    // C1 returns exactly a signature, never a full transaction packet. Recover
    // the durable actual Page wire and compare it with Root's admitted Original.
    let decoded=STANDARD.decode(signature).map_err(|_|ActionRefusal::Original)?;
    if decoded.len()!=64 || STANDARD.encode(&decoded)!=signature{return Err(ActionRefusal::Original);}
    let original=market_client::transaction::check_unsigned_legacy_transaction(unsigned,&Pubkey::new_from_array(wallet))
        .map_err(|_|ActionRefusal::Original)?;
    let restored=market_client::transaction::restore_legacy_transaction(signed,&original.transaction().message)
        .map_err(|_|ActionRefusal::Original)?;
    if restored.signature().as_ref()!=decoded.as_slice()
        || !restored.signature().verify(&wallet,&original.transaction().message.serialize()){
        return Err(ActionRefusal::Original);
    }
    Ok(restored.packet_bytes().to_vec())
}
fn actual_market(owner:&mut flashpoint_keeper::local_run::ClosedOwnedRun,profile:&LocalRehearsalProfile,market:Pubkey,floor:u64)
    ->Result<state::Market,owned_public_control::Refusal>{
    let original=control(owner.observe_original_user_accounts(profile,&[market.to_bytes()],floor))?;
    control(owner.validate_original_user_accounts(profile,&original))?;
    let account=original.original().snapshot().accounts[0].as_ref().ok_or(owned_public_control::Refusal::Phase)?;
    if account.owner!=ID.to_bytes() || account.executable{return Err(owned_public_control::Refusal::Pins);}
    control(state::Market::try_deserialize(&mut account.data.as_slice()))
}
fn selected_source(runner:&Runner,cohort:&mut flashpoint_keeper::store::FixedPairStartCohort,profile:&LocalRehearsalProfile,
    run:u64,market:Pubkey,state:&state::Market)->Result<SourceBinding,owned_public_control::Refusal>{
    let selector=control(cohort.retained_main_selector(run))?;
    let actual=control(runner.store().demo_run(run))?.ok_or(owned_public_control::Refusal::Phase)?;
    if state.source_id!=7 || state.fixture_id!=actual.fixture || selector.source_digest!=actual.source_digest
        || profile.bindings().program!=ID.to_bytes(){return Err(owned_public_control::Refusal::Pins);}
    let reads=control(runner.store().retained_pair_native_census_requests(cohort,profile))?;
    let read=reads.iter().find(|r|r.fixture==actual.fixture).ok_or(owned_public_control::Refusal::Phase)?;
    if !read.original_terms.iter().any(|raw|FullTermsV1::decode(raw).ok().is_some_and(|terms|
        terms.market_id().ok().is_some_and(|id|Pubkey::find_program_address(&[state::seeds::MARKET,&id],&ID).0==market)
        && terms.source_id==state.source_id && terms.fixture_id==state.fixture_id
        && terms.question_key().ok()==Some(state.question_key) && terms.birth_ref==state.birth_ref
        && terms.terms_hash().ok()==Some(state.terms_hash))) {
        return Err(owned_public_control::Refusal::Pins);
    }
    Ok(SourceBinding{source_id:state.source_id,fixture_id:state.fixture_id,question_key:state.question_key,
        birth_ref:state.birth_ref,terms_hash:state.terms_hash,resolution_ref:state.resolution_ref})
}
fn current_fences(pins:PublicPins,browser:&owned_public_control::CurrentFences,runner:&Runner,run:u64,state:&state::Market)
    ->Result<Fences,owned_public_control::Refusal>{
    let actual=control(runner.store().demo_run(run))?.ok_or(owned_public_control::Refusal::Phase)?;
    Ok(Fences{pins,run,wallet:control(browser.wallet_epoch.parse())?,replay:actual.cursor,
        draft:control(browser.navigation_generation.parse())?,lifecycle:state.lifecycle_seq})
}
fn root_user_correlation(pins:&PublicPins,kind:&str,sequence:usize)->[u8;16]{
    // Correlation DATA chosen by Root; it is not a randomness/admission claim.
    let mut intent=[0u8;16];intent.copy_from_slice(&sha(nonce(pins,kind,sequence).as_bytes())[..16]);intent
}
fn public_user_preparation(market_id:&str,source_digest:[u8;32],profile:&LocalRehearsalProfile,
    prepared:&n2b_intent::actual_owned::PreparedUserIntent,draft:n2b_intent::DraftEcho)
    ->Result<flashpoint_keeper::api::PublicUserPreparation,root_setup::Refusal>{
    let (kind,wallet,market,intent,run,gross,outcome,bps,referrer)=match draft {
        n2b_intent::DraftEcho::Buy(d)=>("buy",d.wallet,d.market,d.intent,d.fences.run,
            Some(d.gross.to_string()),Some(d.outcome.to_string()),Some(d.bps.to_string()),d.referrer.map(|key|key.to_string())),
        n2b_intent::DraftEcho::Claim(d)=>("claim",d.wallet,d.market,d.intent,d.fences.run,None,None,None,None),
    };
    let original=prepared.original_prestate().original();
    let account=|key:[u8;32]|->Result<&flashpoint_keeper::rpc::RpcAccount,root_setup::Refusal>{
        let index=original.account_keys().iter().position(|candidate|*candidate==key).ok_or(root_setup::Refusal::History)?;
        original.snapshot().accounts.get(index).and_then(Option::as_ref).ok_or(root_setup::Refusal::History)
    };
    let market_account=account(market.to_bytes())?;let config_account=account(profile.bindings().config)?;
    if market_account.owner!=ID.to_bytes() || market_account.executable
        || config_account.owner!=ID.to_bytes() || config_account.executable{return Err(root_setup::Refusal::History);}
    // Existing Anchor account decoders read the exact held prestate, never a
    // later capture, a Page quote or a caller-provided financial projection.
    let state=history(state::Market::try_deserialize(&mut market_account.data.as_slice()))?;
    let config=history(state::Config::try_deserialize(&mut config_account.data.as_slice()))?;
    if market_id!=hex(&state.market_id){return Err(root_setup::Refusal::History);}
    let lifetime=prepared.original_lifetime().latest().latest();
    let mut public=flashpoint_keeper::api::PublicUserPreparation {
        schema:"fp005.public-user-preparation/v1".into(),id:String::new(),kind:kind.into(),run_id:run.to_string(),
        market_id:market_id.into(),market_pda:market.to_string(),wallet:wallet.to_string(),program:ID.to_string(),
        genesis:bs58::encode(profile.bindings().genesis).into_string(),profile_digest:hex(&profile.digest()),
        source_digest:hex(&source_digest),terms_hash:hex(&state.terms_hash),market_epoch:state.epoch.to_string(),
        config_seq:config.seq.to_string(),minimum_context_slot:prepared.minimum_context_slot().to_string(),
        blockhash:bs58::encode(lifetime.blockhash).into_string(),last_valid_block_height:lifetime.last_valid_block_height.to_string(),
        intent_id:hex(&intent),version:"legacy".into(),gross_micro:gross,outcome,tolerance_bps:bps,referrer,
    };
    let bytes=history(serde_json::to_vec(&public))?;
    public.id=hex(&sha(&[b"fp005/root-public-user-preparation/v1\0".as_slice(),bytes.as_slice()].concat()));
    Ok(public)
}

#[cfg(test)]
mod scheduled_actions_controls {
    use super::*;
    #[test] fn scheduled_authentication_nonce_preserves_bootstrap_then_action_sequences(){
        let pins=PublicPins{candidate:[1;32],elf:[2;32],genesis:[3;32],program:[4;32],
            instance:[5;32],admin:[6;32],buyer:[7;32]};
        // A fixed public bootstrap value independent of the action hash seed.
        let bootstrap="ab".repeat(32);
        assert_ne!(bootstrap,nonce(&pins,"auth",0));
        assert_eq!(authentication_nonce(&pins,&bootstrap,0),bootstrap);
        let other_bootstrap="cd".repeat(32);
        assert_eq!(authentication_nonce(&pins,&other_bootstrap,0),other_bootstrap);
        for (sequence,expected) in [
            (1,"e48dac5f26160c0180baae40f20a88173d519399a1c7c52b0b816314b07f01bc"),
            (2,"0120eca37ff25bc7ec441c2e22fdb59c73ed74ace39236349db31ca3379a0b9b"),
            (7,"4e0363e39385d1630f62bb695398bad2179bdf561935006885181a2bad12d5ba"),
        ] {
            assert_eq!(authentication_nonce(&pins,&bootstrap,sequence),expected);
            assert_eq!(authentication_nonce(&pins,&other_bootstrap,sequence),expected);
        }
        let mut other=pins;other.instance=[8;32];
        assert_eq!(authentication_nonce(&other,&bootstrap,0),bootstrap);
        assert_ne!(authentication_nonce(&other,&bootstrap,1),authentication_nonce(&pins,&bootstrap,1));
    }
    fn record()->Value{json!({"id":"original","scope":"same","packet":serde_json::to_string(&json!({"signature":"signed","blockhash":"original-bank","lastValidBlockHeight":"77"})).unwrap(),"messageSha256":"hash","state":"finalized"})}
    #[test] fn root_correlation_is_stable_and_separates_kind_action_and_instance(){
        let pins=PublicPins{candidate:[1;32],elf:[2;32],genesis:[3;32],program:[4;32],
            instance:[5;32],admin:[6;32],buyer:[7;32]};
        let original=root_user_correlation(&pins,"tenth-buy",4);
        assert_eq!(original,root_user_correlation(&pins,"tenth-buy",4));
        assert_ne!(original,root_user_correlation(&pins,"claim",4));
        assert_ne!(original,root_user_correlation(&pins,"tenth-buy",5));
        let mut other=pins;other.instance=[8;32];
        assert_ne!(original,root_user_correlation(&other,"tenth-buy",4));
    }
    #[test] fn recovered_original_packet_and_lifetime_are_immutable(){
        let original=serde_json::to_vec(&record()).unwrap();
        require_same_recovery(&original,&original,&original,1,1).unwrap();
        for field in ["id","scope","packet","messageSha256"]{
            let mut changed=record();changed[field]=json!("replacement");let bytes=serde_json::to_vec(&changed).unwrap();
            assert_eq!(require_same_recovery(&original,&original,&bytes,1,1),Err(ActionRefusal::Recovery));
        }
    }
    #[test] fn second_signature_and_nonfinalized_recovery_refuse(){
        let original=serde_json::to_vec(&record()).unwrap();
        assert_eq!(require_same_recovery(&original,&original,&original,1,2),Err(ActionRefusal::Recovery));
        let mut pending=record();pending["state"]=json!("UNKNOWN");let bytes=serde_json::to_vec(&pending).unwrap();
        assert_eq!(require_same_recovery(&original,&original,&bytes,1,1),Err(ActionRefusal::Recovery));
    }
    #[test] fn delayed_original_finality_precedes_journal_recovery(){
        let mut order=Vec::new();
        let recovered=recover_after_finalized_receipt(&mut order,Instant::now()+Duration::from_secs(1),
            |events|{events.push("receipt");Ok(if events.len()==2 {Some(107)} else {None})},
            |events|{events.push("journal");Ok(events.clone())}).unwrap();
        assert_eq!(recovered,["receipt","receipt","journal"]);
        assert_eq!(order,recovered);
    }
    #[test] fn failed_or_persistently_pending_receipt_never_opens_journal(){
        for failed in [false,true] {
            let mut order=Vec::new();
            let result=recover_after_finalized_receipt(&mut order,Instant::now()+Duration::from_millis(10),|events|{
                events.push("receipt");
                if failed {Err(root_setup::Refusal::History)} else {Ok(None)}
            },|events|{events.push("journal");Ok(())});
            assert!(result.is_err());
            assert_eq!(order,["receipt"]);
        }
    }
    #[test] fn finalized_receipt_does_not_admit_changed_recovered_packet(){
        let mut before=record();before["state"]=json!("UNKNOWN");
        let mut changed=record();changed["packet"]=json!("different signed packet");
        let before=serde_json::to_vec(&before).unwrap();
        let after=serde_json::to_vec(&changed).unwrap();
        let mut order=Vec::new();
        let result=recover_after_finalized_receipt(&mut order,Instant::now()+Duration::from_secs(1),
            |events|{events.push("receipt");Ok(Some(107))},
            |events|{events.push("journal");history(require_same_recovery(&before,&before,&after,1,1))});
        assert!(result.is_err());
        assert_eq!(order,["receipt","journal"]);
    }
    #[test] fn receipt_success_after_deadline_cannot_open_journal(){
        let mut order=Vec::new();
        let result=recover_after_finalized_receipt(&mut order,Instant::now()+Duration::from_millis(10),|events|{
            events.push("receipt");std::thread::sleep(Duration::from_millis(15));Ok(Some(107))
        },|events|{events.push("journal");Ok(())});
        assert!(result.is_err());
        assert_eq!(order,["receipt"]);
    }
    #[test] fn receipt_wait_uses_exact_c1_signature_encoding(){
        let signature=[7u8;64];
        assert_eq!(terminal_signature_bytes(&STANDARD.encode(signature)).unwrap(),signature);
        assert!(terminal_signature_bytes(&bs58::encode(signature).into_string()).is_err());
        assert!(terminal_signature_bytes("AA==").is_err());
    }
    #[test] fn lifecycle_waits_for_finalized_receipt_before_sender_accounts(){
        let mut steps=Vec::new();
        let slot=wait_finalized_receipt_until(&mut steps,Instant::now()+Duration::from_secs(1),|steps|{
            steps.push("receipt");Ok((steps.len()==3).then_some(107))
        }).unwrap();
        steps.push("sender-accounts");
        assert_eq!(slot,107);
        assert_eq!(steps,["receipt","receipt","receipt","sender-accounts"]);
    }
    #[test] fn finality_wait_timing_is_numbers_only_and_slow_at_two_thirds_of_cap(){
        let cap=Duration::from_secs(30);
        assert!(!FinalityWaitTiming::slow(Duration::from_millis(19_999),cap));
        assert!(FinalityWaitTiming::slow(Duration::from_secs(20),cap));
        assert!(FinalityWaitTiming::slow(Duration::from_secs(31),cap));
        let mut timing=FinalityWaitTiming::default();
        assert_eq!(timing.line("deadline",Duration::ZERO,cap),
            "FP005_NORMAL_BROWSER_FINALITY_TIMING CLASS=deadline POLLS=0 POLL_MS_MAX=0 POLL_MS_SUM=0 WAIT_MS=0 CAP_MS=30000");
        timing.poll(7);timing.poll(2003);timing.poll(15);
        assert_eq!(timing.line("slow",Duration::from_millis(20_500),cap),
            "FP005_NORMAL_BROWSER_FINALITY_TIMING CLASS=slow POLLS=3 POLL_MS_MAX=2003 POLL_MS_SUM=2025 WAIT_MS=20500 CAP_MS=30000");
    }
    #[test] fn lifecycle_failed_pending_or_late_receipt_never_reaches_sender(){
        for failed in [false,true] {
            let mut calls=0;
            let result=wait_finalized_receipt_until(&mut calls,Instant::now()+Duration::from_millis(10),|calls|{
                *calls+=1;
                if failed {Err(root_setup::Refusal::History)} else {Ok(None)}
            });
            assert!(result.is_err());assert_eq!(calls,1);
        }
        let mut calls=0;
        let late=wait_finalized_receipt_until(&mut calls,Instant::now()+Duration::from_millis(10),|calls|{
            *calls+=1;std::thread::sleep(Duration::from_millis(15));Ok(Some(107))
        });
        assert!(late.is_err());assert_eq!(calls,1);
    }
    #[test] fn lifecycle_receipt_signature_must_match_durable_packet(){
        let signature=[7u8;64];let terminal=STANDARD.encode(signature);
        assert_eq!(lifecycle_terminal_signature(&terminal,Some(signature)),Ok(signature));
        assert!(lifecycle_terminal_signature(&terminal,Some([8;64])).is_err());
        assert!(lifecycle_terminal_signature(&terminal,None).is_err());
        assert!(lifecycle_terminal_signature("AA==",Some(signature)).is_err());
    }
}

#[cfg(test)] mod pair_round_robin_controls {
    use super::*;
    #[test] fn pair_round_robin_preserves_fresh_fault_and_eight_action_bound(){
        // Scheduling model only: four completed Hero actions cost 100 seconds
        // each; immutable source delivery starts at time zero, TTL is 300 seconds.
        let mut clock=0u64;let mut completed=[0usize;2];let mut advances=[0usize;2];let mut events=Vec::new();
        schedule_pair_lifecycle(true,|member,advance|->Result<bool,()> {
            let i=if member==FixedPairStartMember::Hero {0}else{1};
            events.push((i,advance));
            if advance {advances[i]+=1;assert!(clock<300,"Fault first Advance missed original source TTL: {clock}");return Ok(false);}
            if completed[i]==4 {return Ok(false);}
            completed[i]+=1;clock+=100;Ok(true)
        }).unwrap();
        assert_eq!(advances,[1,1]);assert_eq!(completed,[4,4]);
        assert_eq!(&events[..4],&[(0,true),(0,false),(1,true),(1,false)]);
        let mut counts=[0usize;2];let mut empty_calls=0;
        schedule_pair_lifecycle(true,|member,advance|->Result<bool,()> {
            if advance {return Ok(false);}
            if member==FixedPairStartMember::Hero {counts[0]+=1;Ok(true)}else{empty_calls+=1;Ok(false)}
        }).unwrap();
        assert_eq!(counts,[8,0]);assert_eq!(empty_calls,1);
    }
}

#[cfg(test)] mod due_fault_refresh_controls {
    use super::*;
    #[test]
    fn completed_fault_refresh_tracks_exact_new_pause_even_at_equal_slot(){
        let old_resume=[1;32];let new_pause=[2;32];
        assert_eq!(completed_refresh_id(2,3301,Some(old_resume),[(old_resume,652)]).unwrap(),Some(old_resume));
        assert_eq!(completed_refresh_id(2,3301,Some(new_pause),[(old_resume,652),(new_pause,652)]).unwrap(),Some(new_pause));
        assert!(completed_refresh_id(2,3301,Some([3;32]),[(old_resume,652),(new_pause,652)]).is_err());
        assert!(completed_refresh_id(2,3301,None,[(old_resume,652)]).is_err());
        assert_eq!(completed_refresh_id(1,3301,None,[(old_resume,652),(new_pause,653)]).unwrap(),Some(new_pause));
    }
    #[test]
    fn completed_packets_do_not_add_routine_native_refresh_captures(){
        let completed=[1;32];
        for due in [0,2700,3300,5100,5700] {
            assert_eq!(completed_refresh_id(1,due,None,[(completed,652)]).unwrap(),None,
                "FINALIZED_ACCOUNT_PROOF_IS_ALREADY_RETAINED");
        }
        assert_eq!(completed_refresh_id(2,3301,Some(completed),[(completed,652)]).unwrap(),
            Some(completed),"FAULT_PRE_LATCH_EXACT_POLL_REMAINS_REQUIRED");
    }
    #[test]
    fn restart_listener_receipt_requires_exact_address_and_type(){
        let before="127.0.0.1:4173".parse().unwrap();
        let changed="127.0.0.1:4174".parse().unwrap();
        let receipt=json!({"same_listener_address":"127.0.0.1:4173"});
        assert!(same_listener_restart_receipt(&receipt,before,before));
        assert!(!same_listener_restart_receipt(&receipt,before,changed));
        for invalid in [json!({"same_listener_address":true}),
            json!({"same_listener_address":"127.0.0.1:4174"}),json!({})] {
            assert!(!same_listener_restart_receipt(&invalid,before,before));
        }
    }
}

#[cfg(test)] mod selected_market_priority_controls {
    use super::*;
    use flashpoint_keeper::planner::{CommandV1,CommandBasisV1,CommandActionV1,ObservedMarketV1,MarketStatusV1,VoidReasonV1,encode_command};
    use market_client::templates::QuestionSpecV1;
    fn candidate(id:u8,equalizer:bool,resume:bool)->([u8;32],Vec<u8>){
        let question=if equalizer {QuestionSpecV1::equalizer(2,2).unwrap()}else{QuestionSpecV1::next_goal(2).unwrap()};
        let terms=FullTermsV1::new(7,91,question,100,6,3_300_000,[1,0]).unwrap();
        let expected=resume.then(||ObservedMarketV1{account_version:1,status:MarketStatusV1::Paused,
            epoch:0,lifecycle_seq:1,event_seq:1,admission_deadline_slot:100,winning_outcome:0,
            void_reason:VoidReasonV1::None,resolution_ref:[0;32],winning_shares:0,
            outcome_shares:vec![0;terms.k as usize],paid_winnings:0,paid_cashback:0,paid_refunds:0});
        let command=CommandV1{version:1,basis:CommandBasisV1{genesis:[3;32],program:ID.to_bytes(),
            source:7,fixture:91,seq:6,projection_digest:[4;32],context_slot:10},
            original_terms:terms.canonical_bytes().unwrap().to_vec(),expected,
            action:if resume {CommandActionV1::Resume}else{CommandActionV1::CreateThenPause{admission_deadline_slot:100}}};
        ([id;32],encode_command(&command).unwrap())
    }
    #[test] fn permutations_prioritize_selected_create_and_other_resume(){
        for resume in [false,true] {
            let other=candidate(1,false,resume);let target=candidate(2,true,resume);
            for rows in [vec![other.clone(),target.clone()],vec![target.clone(),other.clone()]] {
                assert_eq!(selected_market_priority(91,&rows),Ok(Some([if resume {1}else{2};32])));
            }
        }
    }
    #[test] fn both_members_create_both_markets_before_resuming_and_leave_equalizer_last(){
        let mut pending=[vec![candidate(1,true,false),candidate(2,false,false)],
            vec![candidate(1,true,false),candidate(2,false,false)]];
        let mut completed=[Vec::new(),Vec::new()];
        schedule_pair_lifecycle(true,|member,advance|->Result<bool,ActionRefusal>{
            if advance {return Ok(false);}
            let index=if member==FixedPairStartMember::Hero {0}else{1};
            let Some(id)=selected_market_priority(91,&pending[index])? else {return Ok(false);};
            let position=pending[index].iter().position(|(candidate,_)|*candidate==id).unwrap();
            pending[index].remove(position);
            if id==[1;32] {pending[index].push(candidate(3,true,true));}
            if id==[2;32] {pending[index].push(candidate(4,false,true));}
            completed[index].push(id[0]);
            Ok(true)
        }).unwrap();
        assert_eq!(completed,[vec![1,2,4,3],vec![1,2,4,3]]);
        assert!(pending.iter().all(Vec::is_empty));
    }
    #[test] fn fault_pause_keeps_selected_equalizer_first(){
        let pause=|id,equalizer|{
            let (id,raw)=candidate(id,equalizer,true);
            let mut command=flashpoint_keeper::planner::decode_command(&raw).unwrap();
            command.action=CommandActionV1::Pause;
            command.expected.as_mut().unwrap().status=MarketStatusV1::Open;
            (id,encode_command(&command).unwrap())
        };
        let other=pause(1,false);let target=pause(2,true);
        for rows in [vec![other.clone(),target.clone()],vec![target.clone(),other.clone()]] {
            assert_eq!(selected_market_priority(91,&rows),Ok(Some([2;32])));
        }
        // The Create/Resume order applies only to that action family. A
        // selected safety Pause keeps its original priority even if another
        // market still has a Create candidate.
        assert_eq!(selected_market_priority(91,&[candidate(1,false,false),target]),Ok(Some([2;32])));
        assert_eq!(selected_market_priority(91,&[candidate(1,false,false),candidate(3,false,true)]),Ok(Some([1;32])));
    }
    #[test] fn invalid_and_duplicate_selected_candidates_refuse(){
        let target=candidate(2,true,false);
        assert_eq!(selected_market_priority(91,&[target.clone(),([3;32],vec![0])]),Err(ActionRefusal::Original));
        assert_eq!(selected_market_priority(91,&[target,candidate(3,true,false)]),Err(ActionRefusal::Order));
        assert_eq!(selected_market_priority(92,&[candidate(2,true,false)]),Err(ActionRefusal::Original));
    }
    #[test] fn fallback_order_and_original_commands_are_retained(){
        let rows=vec![candidate(1,false,false),candidate(3,false,false)];let original=rows.clone();
        assert_eq!(selected_market_priority(91,&rows),Ok(Some([1;32])));assert_eq!(rows,original);
        assert_eq!(selected_market_priority(91,&[]),Ok(None));
        // The lifecycle owner excludes the consumed Create before this census.
        assert_eq!(selected_market_priority(91,&[candidate(2,true,true)]),Ok(Some([2;32])));
    }
}
