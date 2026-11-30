//! Signerless process entry controls; real Agave restart cases extend this suite.
use std::{
    fs,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn drain_refuses_nonloopback_before_opening_store_or_context() {
    let dir = std::env::temp_dir().join(format!(
        "fp002-drain-refusal-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let db = dir.join("outbox.sqlite");
    let context = dir.join("public-context.json");
    let output = Command::new(env!("CARGO_BIN_EXE_flashpoint-keeper"))
        .args(["drain", "--db"])
        .arg(&db)
        .args(["--rpc", "http://example.com:8899/", "--context"])
        .arg(&context)
        .args(["--intent", &"00".repeat(32)])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim(),
        "keeper drain refused: Arguments"
    );
    assert!(!db.exists());
    fs::remove_dir(dir).unwrap();
}

#[test]
fn drain_requires_explicit_existing_public_inputs() {
    let output = Command::new(env!("CARGO_BIN_EXE_flashpoint-keeper"))
        .args(["drain", "--rpc", "http://127.0.0.1:1/"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim(),
        "keeper drain refused: Arguments"
    );
}

#[path = "common/localhost_validator.rs"]
mod localhost_validator;
#[test]
fn actual_validator_launch_with_occupied_default_gossip_port() {
    use solana_keypair::Keypair;
    use solana_signer::Signer;
    // Pinned Agave 3.1.10 non-debug default; the old-launcher RED must report
    // this exact port through the bounded startup diagnostic before repair.
    let occupied = match std::net::UdpSocket::bind("127.0.0.1:8000") {
        Ok(socket) => Some(socket),
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => None,
        Err(_) => panic!("default gossip port occupancy control failed"),
    };
    let payer = Keypair::new();
    let mut validator = localhost_validator::Validator::start(
        &payer.pubkey().to_string(),
        &payer.pubkey().to_string(),
    );
    assert_ne!(validator.rpc.genesis_hash().unwrap(), [0; 32]);
    validator.socket_census();
    drop(validator);
    // Keep an owned binder alive through readiness and the actual census.
    drop(occupied);
}

#[test]
fn actual_validator_launch_binds_only_loopback() {
    use solana_keypair::Keypair;
    use solana_signer::Signer;
    let payer = Keypair::new();
    let mut validator = localhost_validator::Validator::start(
        &payer.pubkey().to_string(),
        &payer.pubkey().to_string(),
    );
    assert_ne!(validator.rpc.genesis_hash().unwrap(), [0; 32]);
    validator.socket_census();
}

#[test]
fn native_token_setup_uses_measured_rent_and_existing_classic_codec() {
    use local_harness::token_fixture::{
        create_account_with_rent_ix, init_account3_ix, init_mint2_ix,
    };
    use solana_keypair::Keypair;
    use solana_signer::Signer;
    let payer = Keypair::new();
    let mint = Keypair::new();
    let treasury = Keypair::new();
    let ix = create_account_with_rent_ix(&payer.pubkey(), &mint.pubkey(), 82, 1_234_567);
    assert_eq!(&ix.data[4..12], &1_234_567u64.to_le_bytes());
    assert_eq!(&ix.data[12..20], &82u64.to_le_bytes());
    assert_eq!(
        init_mint2_ix(&mint.pubkey(), &payer.pubkey(), None).data[0..2],
        [20, 6]
    );
    assert_eq!(
        init_account3_ix(&treasury.pubkey(), &mint.pubkey(), &payer.pubkey()).data[0],
        18
    );
}

mod native_recovery {
    use super::localhost_validator::Validator;
    use anchor_lang::{
        prelude::Pubkey, solana_program::instruction::Instruction, InstructionData, ToAccountMetas,
    };
    use flashpoint_keeper::{
        events::*,
        planner::{self, PlannerPolicy},
        reconcile::{self, ExpectedRoles, ReconcileRequest},
        reducer::{self, ReducerConfig},
        rpc::{Commitment, LatestBlockhash, LoopbackRpc, RpcError},
        sender::{command_message, PublicContext, Sender},
        store::*,
    };
    use local_harness::token_fixture::{
        create_account_with_rent_ix, init_account3_ix, init_mint2_ix, TOKEN,
    };
    use market_client::{accounts, instruction, InitAuthorities};
    use solana_hash::Hash;
    use solana_keypair::Keypair;
    use solana_signer::Signer;
    use solana_transaction::Transaction;
    use std::{
        fs,
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        path::PathBuf,
        process::Command,
        sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc,
        },
        thread,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };
    const FINALITY_HORIZON: Duration = Duration::from_secs(180);
    fn wait_finalized(rpc: &LoopbackRpc, signature: [u8; 64]) {
        wait_finalized_since(rpc, signature, Instant::now());
    }
    fn wait_finalized_since(rpc: &LoopbackRpc, signature: [u8; 64], start: Instant) {
        loop {
            assert!(
                start.elapsed() < FINALITY_HORIZON,
                "actual transaction finality timeout"
            );
            if let Ok(status) = rpc.signature_statuses(&[signature]) {
                if let Some(Some(s)) = status.statuses.first() {
                    if s.commitment == Some(Commitment::Finalized) {
                        assert!(s.error.is_none(), "actual transaction finalized error");
                        assert!(
                            start.elapsed() < FINALITY_HORIZON,
                            "actual transaction finality timeout"
                        );
                        return;
                    }
                }
            }
            assert!(
                start.elapsed() < FINALITY_HORIZON,
                "actual transaction finality timeout"
            );
            thread::sleep(
                Duration::from_millis(150).min(FINALITY_HORIZON.saturating_sub(start.elapsed())),
            );
        }
    }
    fn wait_finalized_accounts<T>(
        start: Instant,
        mut read: impl FnMut() -> reconcile::Result<T>,
    ) -> reconcile::Result<T> {
        loop {
            if start.elapsed() >= FINALITY_HORIZON {
                return Err(reconcile::ReconcileError::ContextPending);
            }
            match read() {
                Err(reconcile::ReconcileError::ContextPending) => {
                    let remaining = FINALITY_HORIZON.saturating_sub(start.elapsed());
                    if remaining.is_zero() {
                        return Err(reconcile::ReconcileError::ContextPending);
                    }
                    thread::sleep(Duration::from_millis(150).min(remaining));
                }
                // A response that arrives after the shared horizon proves too late.
                Ok(_) if start.elapsed() >= FINALITY_HORIZON => {
                    return Err(reconcile::ReconcileError::ContextPending);
                }
                result => return result,
            }
        }
    }
    #[derive(Default, PartialEq, Eq)]
    struct ChainProgress {
        processed_slot: Option<u64>,
        confirmed_slot: Option<u64>,
        finalized_slot: Option<u64>,
        finalized_height: Option<u64>,
        finalized_gap_to_tx: Option<u64>,
    }
    impl std::fmt::Debug for ChainProgress {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            fn number(value: Option<u64>) -> String {
                value.map_or_else(|| "UNKNOWN".into(), |value| value.to_string())
            }
            write!(f, "processed_slot={} confirmed_slot={} finalized_slot={} finalized_height={} finalized_gap_to_tx={}",
                number(self.processed_slot), number(self.confirmed_slot),
                number(self.finalized_slot), number(self.finalized_height),
                number(self.finalized_gap_to_tx))
        }
    }
    // Independent bounded numeric reads: failures never expose remote payloads
    // and never change the caller's finality, retry or reconciliation decision.
    fn chain_progress(rpc: &LoopbackRpc, transaction_slot: Option<u64>) -> ChainProgress {
        // Processed is intentionally outside the existing RPC owner.
        let processed_slot = None;
        let confirmed_slot = rpc.slot_at(&Commitment::Confirmed, 0).ok();
        let finalized_slot = rpc.slot_at(&Commitment::Finalized, 0).ok();
        let finalized_height = rpc.block_height(0).ok();
        let finalized_gap_to_tx = transaction_slot
            .zip(finalized_slot)
            .and_then(|(transaction, finalized)| transaction.checked_sub(finalized));
        ChainProgress {
            processed_slot,
            confirmed_slot,
            finalized_slot,
            finalized_height,
            finalized_gap_to_tx,
        }
    }

    #[derive(Debug, Default)]
    struct SetupFinalityEvidence {
        sends: usize,
        polls: usize,
        absent: usize,
        rpc_errors: usize,
        last_rpc_error: Option<RpcError>,
        commitment: Option<Commitment>,
        context_slot: Option<u64>,
        transaction_slot: Option<u64>,
        block_height: Option<u64>,
        timeout_progress: Option<ChainProgress>,
    }
    #[derive(Debug, PartialEq, Eq)]
    enum SetupFailureKind {
        Timeout,
        Expired,
        FinalizedError,
        Rpc(RpcError),
        SignatureMismatch,
    }
    #[derive(Debug)]
    struct SetupFailure {
        kind: SetupFailureKind,
        evidence: SetupFinalityEvidence,
    }
    #[derive(Clone, Copy)]
    struct SetupWait {
        budget: Duration,
        poll: Duration,
        rebroadcast: Duration,
    }
    impl Default for SetupWait {
        fn default() -> Self {
            Self {
                budget: Duration::from_secs(60),
                poll: Duration::from_millis(150),
                rebroadcast: Duration::from_secs(1),
            }
        }
    }
    // Test funding/setup owns this retry. Real UNKNOWN/restart effects use the
    // poll-only wait_finalized above and the production sender's packet custody.
    fn submit_setup(
        rpc: &LoopbackRpc,
        packet: &[u8],
        signature: [u8; 64],
        latest: &LatestBlockhash,
        wait: SetupWait,
    ) -> std::result::Result<SetupFinalityEvidence, SetupFailure> {
        const MAX_SENDS: usize = 8;
        let start = Instant::now();
        let mut evidence = SetupFinalityEvidence::default();
        let mut last_send = start;
        loop {
            if evidence.sends == 0 {
                evidence.sends += 1;
                match rpc.send_transaction(packet, latest.context_slot) {
                    Ok(receipt) if receipt == signature => {}
                    Ok(_) => {
                        return Err(SetupFailure {
                            kind: SetupFailureKind::SignatureMismatch,
                            evidence,
                        })
                    }
                    Err(error) => {
                        return Err(SetupFailure {
                            kind: SetupFailureKind::Rpc(error),
                            evidence,
                        })
                    }
                }
            }
            evidence.polls += 1;
            let mut absent = false;
            match rpc.signature_statuses(&[signature]) {
                Ok(snapshot) => {
                    evidence.context_slot = Some(snapshot.context_slot);
                    match snapshot.statuses.first().unwrap() {
                        Some(status) => {
                            evidence.commitment = status.commitment;
                            evidence.transaction_slot = Some(status.slot);
                            if status.commitment == Some(Commitment::Finalized) {
                                if status.error.is_some() {
                                    return Err(SetupFailure {
                                        kind: SetupFailureKind::FinalizedError,
                                        evidence,
                                    });
                                }
                                evidence.block_height = rpc.block_height(latest.context_slot).ok();
                                return Ok(evidence);
                            }
                        }
                        None => {
                            evidence.absent += 1;
                            absent = true;
                        }
                    }
                }
                Err(error) => {
                    evidence.rpc_errors += 1;
                    evidence.last_rpc_error = Some(error);
                }
            }
            if start.elapsed() >= wait.budget {
                evidence.timeout_progress = Some(chain_progress(rpc, evidence.transaction_slot));
                return Err(SetupFailure {
                    kind: SetupFailureKind::Timeout,
                    evidence,
                });
            }
            if absent && last_send.elapsed() >= wait.rebroadcast {
                match rpc.block_height(latest.context_slot) {
                    Ok(height) => {
                        evidence.block_height = Some(height);
                        if height > latest.last_valid_block_height {
                            return Err(SetupFailure {
                                kind: SetupFailureKind::Expired,
                                evidence,
                            });
                        }
                        if evidence.sends < MAX_SENDS {
                            evidence.sends += 1;
                            last_send = Instant::now();
                            match rpc.send_transaction(packet, latest.context_slot) {
                                Ok(receipt) if receipt == signature => {}
                                Ok(_) => {
                                    return Err(SetupFailure {
                                        kind: SetupFailureKind::SignatureMismatch,
                                        evidence,
                                    })
                                }
                                Err(error) => {
                                    return Err(SetupFailure {
                                        kind: SetupFailureKind::Rpc(error),
                                        evidence,
                                    })
                                }
                            }
                        }
                    }
                    Err(error) => {
                        evidence.rpc_errors += 1;
                        evidence.last_rpc_error = Some(error);
                    }
                }
            }
            thread::sleep(wait.poll);
        }
    }
    fn send(rpc: &LoopbackRpc, payer: &Keypair, others: &[&dyn Signer], ixs: &[Instruction]) {
        let latest = rpc.latest_blockhash(0).unwrap();
        let checked = market_client::transaction::build_legacy_transaction(
            Hash::new_from_array(latest.blockhash),
            payer,
            others,
            ixs,
            1_400_000,
            0,
        )
        .unwrap();
        let signature: [u8; 64] = checked.signature().as_ref().try_into().unwrap();
        println!(
            "native_setup instructions={} final_program={}",
            ixs.len(),
            ixs.last().unwrap().program_id
        );
        let simulation = rpc
            .simulate_transaction(checked.packet_bytes(), latest.context_slot)
            .unwrap();
        if simulation.error.is_some() {
            let category = simulation.logs.iter().find(|line| {
                line.contains("Program is not")
                    || line.contains("loader")
                    || line.contains("Error")
                    || line.contains("failed")
            });
            panic!(
                "setup simulation refused: {:?}; {:?}",
                simulation.error.as_ref().map(|e| e.value()),
                category
            );
        }
        match submit_setup(
            rpc,
            checked.packet_bytes(),
            signature,
            &latest,
            SetupWait::default(),
        ) {
            Ok(evidence) => println!("native_setup_finality {evidence:?}"),
            Err(failure) => panic!(
                "native_setup_finality {:?} {:?}",
                failure.kind, failure.evidence
            ),
        }
    }
    fn setup(rpc: &LoopbackRpc, payer: &Keypair) -> PublicContext {
        let mint = Keypair::new();
        let treasury = Keypair::new();
        let rent_mint = rpc.minimum_balance_for_rent_exemption(82).unwrap();
        let rent_token = rpc.minimum_balance_for_rent_exemption(165).unwrap();
        send(
            rpc,
            payer,
            &[&mint],
            &[
                create_account_with_rent_ix(&payer.pubkey(), &mint.pubkey(), 82, rent_mint),
                init_mint2_ix(&mint.pubkey(), &payer.pubkey(), None),
            ],
        );
        send(
            rpc,
            payer,
            &[&treasury],
            &[
                create_account_with_rent_ix(&payer.pubkey(), &treasury.pubkey(), 165, rent_token),
                init_account3_ix(&treasury.pubkey(), &mint.pubkey(), &payer.pubkey()),
            ],
        );
        let config = Pubkey::find_program_address(&[b"config"], &market_client::ID).0;
        let referral_vault = Pubkey::find_program_address(
            &[market_client::state::seeds::REFERRAL_VAULT],
            &market_client::ID,
        )
        .0;
        let loader: Pubkey = "BPFLoaderUpgradeab1e11111111111111111111111"
            .parse()
            .unwrap();
        let program_data = Pubkey::find_program_address(&[market_client::ID.as_ref()], &loader).0;
        let event_authority =
            Pubkey::find_program_address(&[b"__event_authority"], &market_client::ID).0;
        let p = payer.pubkey();
        send(
            rpc,
            payer,
            &[],
            &[Instruction {
                program_id: market_client::ID,
                accounts: accounts::InitConfig {
                    config,
                    referral_vault,
                    payer: p,
                    upgrade_authority: p,
                    program_data,
                    usdc_mint: mint.pubkey(),
                    treasury_destination: treasury.pubkey(),
                    token_program: TOKEN,
                    system_program: Pubkey::default(),
                    event_authority,
                    program: market_client::ID,
                }
                .to_account_metas(None),
                data: instruction::InitConfig {
                    authorities: InitAuthorities {
                        admin: p,
                        creator_authority: p,
                        resolver_authority: p,
                        pauser_authority: p,
                    },
                }
                .data(),
            }],
        );
        PublicContext {
            fee_payer: p.to_bytes(),
            creation_payer: p.to_bytes(),
            creator: p.to_bytes(),
            resolver: p.to_bytes(),
            pauser: p.to_bytes(),
            usdc_mint: mint.pubkey().to_bytes(),
            rent_refund_to: p.to_bytes(),
            admin: p.to_bytes(),
            compute_unit_price_micro_lamports: 0,
        }
    }
    fn prepare(
        db: &PathBuf,
        context: &PathBuf,
        rpc: &LoopbackRpc,
        payer: &Keypair,
        public: PublicContext,
        fixture: u64,
    ) -> (IntentId, SignedSubmission, ReconcileRequest) {
        let mut store = Store::open(db).unwrap();
        let genesis = rpc.genesis_hash().unwrap();
        store
            .bind_chain(genesis, market_client::ID.to_bytes())
            .unwrap();
        let config = ReducerConfig {
            source: 7,
            fixture,
            archive_digest: [17; 32],
            first_seq: 2,
            ttl_ms: 300_000,
        };
        let mut anchor = None;
        for (seq, action, side, score) in [
            (2, ActionV1::Connected, None, [0, 0]),
            (3, ActionV1::Status, None, [0, 0]),
            (4, ActionV1::Goal, Some(1), [1, 0]),
        ] {
            let event = encode_revision(&RevisionV1 {
                version: 1,
                source: 7,
                fixture,
                seq,
                action_id: seq + 100,
                ts: seq * 1_000,
                clock: Some(ClockV1 {
                    milliseconds: seq * 1_000,
                    running: Some(true),
                }),
                status_id: Some(2),
                confirmed: side.map(|_| true),
                scoring_side: side,
                stats: StatsEvidenceV1::Full {
                    side1: score[0],
                    side2: score[1],
                },
                action,
                witness: None,
            })
            .unwrap();
            store
                .apply_event(&event, |old| {
                    reducer::reduce(old, &event, &config).map_err(|e| e.to_string())
                })
                .unwrap();
            anchor = Some(event);
        }
        let projection = store.projection(7, fixture).unwrap().unwrap();
        let state = reducer::decode_projection(&projection, &config).unwrap();
        let req = ReconcileRequest {
            genesis,
            source: 7,
            fixture,
            original_terms: state
                .markets
                .iter()
                .map(|m| m.original_terms.clone())
                .collect(),
            persisted_floor: 0,
            observed_floor: 0,
            roles: ExpectedRoles {
                admin: public.admin,
                creator: public.creator,
                resolver: public.resolver,
                pauser: public.pauser,
                usdc_mint: public.usdc_mint,
                rent_refund_to: public.rent_refund_to,
            },
        };
        let snapshot = reconcile::read_finalized(rpc, &req).unwrap();
        let bytes = planner::encode_snapshot(&snapshot).unwrap();
        let feedback = FinalizedFeedback {
            genesis,
            program: market_client::ID.to_bytes(),
            source_anchor: SourceAnchor {
                cursor: projection.cursor,
                projection_digest: projection.digest,
            },
            context_slot: snapshot.context_slot,
            snapshot_digest: digest_bytes(&bytes),
            snapshot: bytes,
        };
        let anchor = anchor.unwrap();
        store
            .apply_chain_feedback(&feedback, |ctx| {
                planner::plan_feedback(
                    ctx,
                    &feedback,
                    &config,
                    &anchor,
                    PlannerPolicy {
                        admission_window_slots: 500,
                    },
                )
                .map_err(|e| e.to_string())
            })
            .unwrap();
        let intent = store.eligible_intents().unwrap().remove(0);
        let command = planner::decode_command(&intent.command).unwrap();
        let latest = rpc.latest_blockhash(snapshot.context_slot).unwrap();
        let message = command_message(&command, &public, latest.blockhash).unwrap();
        let tx = Transaction::new(
            &[payer],
            message.clone(),
            Hash::new_from_array(latest.blockhash),
        );
        let wire = bincode::serialize(&tx).unwrap();
        let checked =
            market_client::transaction::restore_legacy_transaction(&wire, &message).unwrap();
        let packet = SignedSubmission {
            bytes: wire,
            signature: checked.signature().as_ref().try_into().unwrap(),
            blockhash: latest.blockhash,
            last_valid_block_height: latest.last_valid_block_height,
            context_slot: latest.context_slot,
        };
        Sender::new(&mut store, market_client::ID.to_bytes())
            .persist(intent.id, &packet, &message)
            .unwrap();
        fs::write(context,serde_json::to_vec(&serde_json::json!({"version":1,"public":public,"reducer":config,"admission_window_slots":500})).unwrap()).unwrap();
        drop(store);
        (intent.id, packet, req)
    }
    fn drain(db: &PathBuf, context: &PathBuf, url: &str, id: IntentId) -> std::process::Output {
        let hex = id.iter().map(|b| format!("{b:02x}")).collect::<String>();
        Command::new(env!("CARGO_BIN_EXE_flashpoint-keeper"))
            .args(["drain", "--db"])
            .arg(db)
            .args(["--context"])
            .arg(context)
            .args(["--rpc", url, "--intent", &hex])
            .output()
            .unwrap()
    }
    #[derive(Clone, Copy, Debug)]
    enum RecoveryStage {
        UnknownRestart,
        PreparedRestart,
    }
    fn recovery_evidence(
        stage: RecoveryStage,
        drains: usize,
        intent: &Intent,
        packet: &SignedSubmission,
        floor: u64,
    ) -> String {
        let signed = intent.signed.as_ref();
        format!(
            "recovery_evidence stage={stage:?} drains={drains} transport={:?} attempted={} eligible={} accounts_satisfied={} observation_slot={} floor={floor} packet_bytes={} packet_equal={} signature_equal={} last_valid_height={} packet_context_slot={} failure_present={} current_height=UNKNOWN signature_status=UNKNOWN",
            intent.transport,
            intent.attempted,
            matches!(intent.eligibility, SourceEligibility::Eligible),
            intent.finalized_accounts_satisfied,
            intent.observation_context_slot,
            packet.bytes.len(),
            signed == Some(packet),
            signed.is_some_and(|stored| stored.signature == packet.signature),
            packet.last_valid_block_height,
            packet.context_slot,
            intent.failure.is_some(),
        )
    }
    fn recovery_evidence_snapshot(
        stage: RecoveryStage,
        drains: usize,
        db: &PathBuf,
        id: IntentId,
        packet: &SignedSubmission,
    ) -> String {
        let snapshot = (|| {
            // Diagnostics may reopen custody, but never bootstrap a missing DB.
            let metadata = fs::symlink_metadata(db).ok()?;
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                return None;
            }
            let store = Store::open(db).ok()?;
            let evidence = store.intent(id).ok().flatten().and_then(|intent| {
                store
                    .context_floor()
                    .ok()
                    .map(|floor| recovery_evidence(stage, drains, &intent, packet, floor))
            });
            // Release the existing writer before any bounded chain diagnostics.
            drop(store);
            evidence
        })();
        snapshot.unwrap_or_else(|| {
            format!("recovery_evidence stage={stage:?} drains={drains} store_snapshot=UNKNOWN")
        })
    }
    fn recovery_refusal(
        output: &std::process::Output,
        snapshot: &str,
        progress: &ChainProgress,
    ) -> String {
        format!(
            "restart drain refused: status={} {} {snapshot} chain_progress={progress:?}",
            output.status,
            String::from_utf8_lossy(&output.stderr),
        )
    }
    #[test]
    fn recovery_evidence_control_classifies_without_private_payloads() {
        let packet = SignedSubmission {
            bytes: b"PRIVATE_PACKET_SENTINEL".to_vec(),
            signature: [83; 64],
            blockhash: [84; 32],
            last_valid_block_height: 99,
            context_slot: 12,
        };
        let mut intent = Intent {
            id: [85; 32],
            command: b"PRIVATE_COMMAND_SENTINEL".to_vec(),
            causal_digest: [86; 32],
            source_revision: RevisionKey {
                source: 7,
                fixture: 123456789,
                seq: 2,
            },
            transport: TransportState::ExpiredUnresolved,
            eligibility: SourceEligibility::Quarantined {
                reason: "PRIVATE_REASON_SENTINEL".into(),
                revision: RevisionKey {
                    source: 7,
                    fixture: 123456789,
                    seq: 2,
                },
            },
            signed: Some(packet.clone()),
            attempted: true,
            finalized_accounts_satisfied: false,
            observation_context_slot: 44,
            failure: Some("PRIVATE_FAILURE_SENTINEL".into()),
        };
        let evidence = recovery_evidence(RecoveryStage::PreparedRestart, 3, &intent, &packet, 45);
        assert!(evidence.contains("stage=PreparedRestart drains=3"));
        assert!(evidence.contains("transport=ExpiredUnresolved attempted=true eligible=false"));
        assert!(evidence.contains("accounts_satisfied=false observation_slot=44 floor=45"));
        assert!(evidence.contains("packet_equal=true signature_equal=true"));
        assert!(evidence.contains("last_valid_height=99 packet_context_slot=12"));
        assert!(evidence
            .contains("failure_present=true current_height=UNKNOWN signature_status=UNKNOWN"));
        for private in ["PRIVATE", "123456789", "[83", "[84", "[85", "[86"] {
            assert!(!evidence.contains(private));
        }
        intent.transport = TransportState::Unknown;
        intent.eligibility = SourceEligibility::Eligible;
        intent.signed.as_mut().unwrap().signature = [87; 64];
        let evidence = recovery_evidence(RecoveryStage::UnknownRestart, 1, &intent, &packet, 0);
        assert!(evidence.contains("stage=UnknownRestart"));
        assert!(evidence.contains("transport=Unknown attempted=true eligible=true"));
        assert!(evidence.contains("packet_equal=false signature_equal=false"));
    }
    fn recovery_evidence_scratch() -> Scratch {
        let path = std::env::temp_dir().join(format!(
            "fp003-recovery-evidence-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Scratch(path)
    }
    fn recovery_evidence_packet() -> SignedSubmission {
        SignedSubmission {
            bytes: b"PRIVATE_PACKET_SENTINEL".to_vec(),
            signature: [83; 64],
            blockhash: [84; 32],
            last_valid_block_height: 99,
            context_slot: 12,
        }
    }
    #[test]
    fn recovery_evidence_unavailable_store_preserves_original_child_refusal() {
        let scratch = recovery_evidence_scratch();
        let missing = scratch.0.join("PRIVATE_MISSING_DATABASE_SENTINEL.sqlite");
        let busy = scratch.0.join("PRIVATE_BUSY_DATABASE_SENTINEL.sqlite");
        let owner = Store::open(&busy).unwrap();
        let packet = recovery_evidence_packet();
        // A missing public context refuses before any RPC call or Store open.
        let output = drain(
            &missing,
            &scratch.0.join("missing-context.json"),
            "http://127.0.0.1:1/",
            [85; 32],
        );
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(stderr.trim(), "keeper drain refused: Context");
        for db in [&missing, &busy] {
            let snapshot = std::panic::catch_unwind(|| {
                recovery_evidence_snapshot(RecoveryStage::PreparedRestart, 1, db, [85; 32], &packet)
            });
            assert!(
                snapshot.is_ok(),
                "failure snapshot masked original child refusal: status={} {stderr}",
                output.status
            );
            let snapshot = snapshot.unwrap();
            assert_eq!(
                snapshot,
                "recovery_evidence stage=PreparedRestart drains=1 store_snapshot=UNKNOWN"
            );
            let refusal = recovery_refusal(&output, &snapshot, &ChainProgress::default());
            assert!(refusal.contains(&format!("status={}", output.status)));
            assert!(refusal.contains(&stderr));
            assert!(refusal.contains("store_snapshot=UNKNOWN"));
            assert!(!refusal.contains("PRIVATE"));
        }
        assert!(
            !missing.exists(),
            "a failure snapshot created a new database"
        );
        assert!(!missing
            .with_file_name("PRIVATE_MISSING_DATABASE_SENTINEL.sqlite.writer-lock")
            .exists());
        assert_eq!(owner.context_floor().unwrap(), 0);
    }
    #[test]
    fn recovery_evidence_snapshot_preserves_packet_floor_and_releases_store() {
        let scratch = recovery_evidence_scratch();
        let db = scratch.0.join("public-synthetic.sqlite");
        let packet = recovery_evidence_packet();
        let id = [85; 32];
        let normalized = b"PRIVATE_SOURCE_SENTINEL".to_vec();
        let revision = NormalizedRevision {
            key: RevisionKey {
                source: 7,
                fixture: 123456789,
                seq: 1,
            },
            action_id: 1,
            codec_version: 1,
            digest: digest_bytes(&normalized),
            normalized,
        };
        let mut store = Store::open(&db).unwrap();
        store
            .bind_chain([1; 32], market_client::ID.to_bytes())
            .unwrap();
        store
            .apply_event(&revision, |_| {
                Ok(ApplyEffects {
                    projection: b"PRIVATE_PROJECTION_SENTINEL".to_vec(),
                    intents: vec![IntentDraft {
                        id,
                        command: b"PRIVATE_COMMAND_SENTINEL".to_vec(),
                        causal_digest: [86; 32],
                    }],
                    quarantine: vec![],
                })
            })
            .unwrap();
        store.persist_signed(id, &packet).unwrap();
        store.begin_attempt(id).unwrap();
        store
            .record_observation(
                id,
                Observation::FinalizedError {
                    context_slot: 44,
                    error: "PRIVATE_FAILURE_SENTINEL".into(),
                },
            )
            .unwrap();
        let original = store.intent(id).unwrap().unwrap();
        let floor = store.context_floor().unwrap();
        drop(store);
        let snapshot =
            recovery_evidence_snapshot(RecoveryStage::UnknownRestart, 2, &db, id, &packet);
        assert_eq!(
            snapshot,
            recovery_evidence(RecoveryStage::UnknownRestart, 2, &original, &packet, floor)
        );
        assert!(snapshot.contains("observation_slot=44 floor=44"));
        assert!(snapshot.contains("last_valid_height=99 packet_context_slot=12"));
        assert!(snapshot.contains("packet_equal=true signature_equal=true"));
        for private in ["PRIVATE", "123456789", "[83", "[84", "[85", "[86"] {
            assert!(!snapshot.contains(private));
        }
        // Reopening proves the snapshot released its writer before chain reads.
        let store = Store::open(&db).unwrap();
        assert_eq!(store.intent(id).unwrap().unwrap(), original);
        assert_eq!(store.context_floor().unwrap(), floor);
        drop(store);
        assert_eq!(
            recovery_evidence_snapshot(RecoveryStage::UnknownRestart, 2, &db, [0; 32], &packet),
            "recovery_evidence stage=UnknownRestart drains=2 store_snapshot=UNKNOWN"
        );
    }
    fn packet_effect(
        stage: RecoveryStage,
        db: &PathBuf,
        context: &PathBuf,
        url: &str,
        id: IntentId,
        packet: &SignedSubmission,
        rpc: &LoopbackRpc,
        req: &ReconcileRequest,
    ) {
        let start = Instant::now();
        let mut drains = 0;
        loop {
            let output = drain(db, context, url, id);
            drains += 1;
            assert!(output.status.success(), "{}", {
                let snapshot = recovery_evidence_snapshot(stage, drains, db, id, packet);
                // A persisted observation slot is not a transaction slot.
                let progress = chain_progress(rpc, None);
                recovery_refusal(&output, &snapshot, &progress)
            });
            let store = Store::open(db).unwrap();
            let intent = store.intent(id).unwrap().unwrap();
            assert_eq!(intent.signed.as_ref(), Some(packet));
            if intent.finalized_accounts_satisfied {
                println!(
                    "{}",
                    recovery_evidence(
                        stage,
                        drains,
                        &intent,
                        packet,
                        store.context_floor().unwrap()
                    )
                );
                break;
            }
            let floor = store.context_floor().unwrap();
            drop(store);
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "{}",
                format!(
                    "{} timeout_progress={:?}",
                    recovery_evidence(stage, drains, &intent, packet, floor),
                    // Persisted observation_context_slot is not a transaction slot.
                    chain_progress(rpc, None)
                )
            );
            thread::sleep(Duration::from_millis(200));
        }
        let finality_start = Instant::now();
        wait_finalized_since(rpc, packet.signature, finality_start);
        let store = Store::open(db).unwrap();
        let command = planner::decode_command(&store.intent(id).unwrap().unwrap().command).unwrap();
        let mut current = req.clone();
        current.persisted_floor = store.context_floor().unwrap();
        drop(store);
        let snapshot =
            wait_finalized_accounts(finality_start, || reconcile::read_finalized(rpc, &current))
                .unwrap();
        assert!(reconcile::command_postcondition(&command, &snapshot).unwrap());
        let fact = snapshot
            .facts
            .iter()
            .find(|f| {
                f.identity.terms_hash
                    == market_client::templates::FullTermsV1::decode(&command.original_terms)
                        .unwrap()
                        .terms_hash()
                        .unwrap()
            })
            .unwrap();
        let market = fact.market.as_ref().unwrap();
        assert_eq!(
            (
                market.status,
                market.lifecycle_seq,
                market.epoch,
                market.event_seq
            ),
            (planner::MarketStatusV1::Paused, 1, 0, 2)
        );
        assert!(fact.active_slot.is_some());
        let details = rpc
            .finalized_transaction_details(&packet.signature)
            .unwrap()
            .unwrap();
        assert!(details.error.is_none());
        assert!(details.compute_units_consumed.unwrap() > 0);
        println!(
            "native_create_pause bytes={} signatures=1 units={}",
            packet.bytes.len(),
            details.compute_units_consumed.unwrap()
        );
    }
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    struct DropFirstProxy {
        url: String,
        stop: Arc<AtomicBool>,
        sends: Arc<AtomicUsize>,
        thread: Option<thread::JoinHandle<()>>,
    }
    fn read_http(stream: &mut TcpStream) -> Vec<u8> {
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut bytes = Vec::new();
        let mut target = None;
        loop {
            let mut chunk = [0; 4096];
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0, "bounded request EOF");
            bytes.extend_from_slice(&chunk[..n]);
            assert!(bytes.len() < 1_100_000);
            if target.is_none() {
                if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    let header = std::str::from_utf8(&bytes[..end]).unwrap();
                    let length = header
                        .lines()
                        .find_map(|l| {
                            l.strip_prefix("Content-Length: ")
                                .or_else(|| l.strip_prefix("content-length: "))
                        })
                        .unwrap()
                        .parse::<usize>()
                        .unwrap();
                    target = Some(end + 4 + length);
                }
            }
            if target.is_some_and(|target| bytes.len() >= target) {
                return bytes;
            }
        }
    }
    #[derive(Clone, Copy)]
    enum SetupControlMode {
        ReceiptOnly,
        ConfirmedThenFinalized,
        FinalizedError,
        StatusRpcError,
        Expired,
        NeverLands,
        ProgressError,
        ProgressMalformed,
        Drain(DrainRecoveryMode),
        PacketProof(PacketProofMode),
    }
    #[derive(Clone, Copy, Debug)]
    enum DrainRecoveryMode {
        SignatureSuccess,
        AccountsSatisfied,
        SignatureError,
        DurableError,
        DurableConflict,
        NullPending,
        ConfirmedPending,
        Expired,
        StalePoll,
        PollError,
        ReceiptMismatch,
    }
    #[derive(Clone, Copy, Debug)]
    enum PacketProofMode {
        PendingThenFresh,
        PermanentPending,
        LateFresh,
        RpcError,
        Chain,
        Identity,
        FinalizedError,
    }
    struct SetupRpcControl {
        url: String,
        stop: Arc<AtomicBool>,
        packets: Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
        latest_calls: Arc<AtomicUsize>,
        status_calls: Arc<AtomicUsize>,
        progress_requests: Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        finalized_accounts: Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        account_proof_requests: Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        transaction_calls: Arc<AtomicUsize>,
        proof_store: Arc<std::sync::Mutex<Option<(PathBuf, IntentId)>>>,
        proof_store_snapshot: Arc<std::sync::Mutex<Option<(Intent, u64)>>>,
        thread: Option<thread::JoinHandle<()>>,
    }
    impl SetupRpcControl {
        fn receipt_without_first_execution() -> Self {
            Self::new(SetupControlMode::ReceiptOnly)
        }
        fn new(mode: SetupControlMode) -> Self {
            Self::scripted(mode, None)
        }
        fn scripted(mode: SetupControlMode, public: Option<PublicContext>) -> Self {
            use base64::{engine::general_purpose::STANDARD, Engine};
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let address = listener.local_addr().unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let packets = Arc::new(std::sync::Mutex::new(Vec::<Vec<u8>>::new()));
            let latest_calls = Arc::new(AtomicUsize::new(0));
            let status_calls = Arc::new(AtomicUsize::new(0));
            let progress_requests = Arc::new(std::sync::Mutex::new(Vec::new()));
            let finalized_accounts = Arc::new(std::sync::Mutex::new(Vec::new()));
            let account_proof_requests = Arc::new(std::sync::Mutex::new(Vec::new()));
            let transaction_calls = Arc::new(AtomicUsize::new(0));
            let proof_store = Arc::new(std::sync::Mutex::new(None::<(PathBuf, IntentId)>));
            let proof_store_snapshot = Arc::new(std::sync::Mutex::new(None::<(Intent, u64)>));
            let task_proof_store = proof_store.clone();
            let task_proof_store_snapshot = proof_store_snapshot.clone();
            let task_proof_requests = account_proof_requests.clone();
            let task_transaction_calls = transaction_calls.clone();
            let task_accounts = finalized_accounts.clone();
            let task_progress_requests = progress_requests.clone();
            let task_stop = stop.clone();
            let task_packets = packets.clone();
            let task_latest_calls = latest_calls.clone();
            let task_status_calls = status_calls.clone();
            let thread = thread::spawn(move || {
                while !task_stop.load(Ordering::SeqCst) {
                    let (mut stream, _) = match listener.accept() {
                        Ok(value) => value,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                            continue;
                        }
                        Err(e) => panic!("setup control accept {e}"),
                    };
                    let request = read_http(&mut stream);
                    let end = request.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                    let value: serde_json::Value = serde_json::from_slice(&request[end..]).unwrap();
                    let result = match value["method"].as_str().unwrap() {
                        "getGenesisHash" => serde_json::json!(bs58::encode(
                            if matches!(mode, SetupControlMode::PacketProof(PacketProofMode::Chain))
                                && task_status_calls.load(Ordering::SeqCst) >= 3
                            {
                                [6; 32]
                            } else {
                                [5; 32]
                            }
                        )
                        .into_string()),
                        "getMultipleAccounts" => {
                            let public = public.expect("drain control public roles");
                            assert_eq!(value["params"][1]["commitment"], "finalized");
                            let advanced = !task_packets.lock().unwrap().is_empty()
                                || matches!(
                                    mode,
                                    SetupControlMode::Drain(
                                        DrainRecoveryMode::DurableError
                                            | DrainRecoveryMode::DurableConflict
                                    )
                                ) && task_status_calls.load(Ordering::SeqCst) > 0;
                            let satisfied = advanced
                                && !matches!(
                                    mode,
                                    SetupControlMode::Drain(
                                        DrainRecoveryMode::NullPending
                                            | DrainRecoveryMode::ConfirmedPending
                                            | DrainRecoveryMode::Expired
                                    )
                                );
                            let final_proof = matches!(mode, SetupControlMode::PacketProof(_))
                                && task_status_calls.load(Ordering::SeqCst) >= 3;
                            if final_proof {
                                let guard = task_proof_store.lock().unwrap();
                                let (db, id) = guard.as_ref().unwrap();
                                // Opening the existing Store proves the proof wait released its writer.
                                let store = Store::open(db).unwrap();
                                let snapshot = (
                                    store.intent(*id).unwrap().unwrap(),
                                    store.context_floor().unwrap(),
                                );
                                assert_eq!(
                                    task_proof_store_snapshot.lock().unwrap().as_ref(),
                                    Some(&snapshot)
                                );
                                drop(store);
                                drop(guard);
                                task_proof_requests.lock().unwrap().push(value.clone());
                                if matches!(
                                    mode,
                                    SetupControlMode::PacketProof(PacketProofMode::LateFresh)
                                ) {
                                    thread::sleep(Duration::from_millis(40));
                                }
                            }
                            let mut accounts = if satisfied {
                                task_accounts.lock().unwrap().clone()
                            } else {
                                let mut accounts = vec![drain_config_account(public)];
                                accounts.resize(
                                    value["params"][0].as_array().unwrap().len(),
                                    serde_json::Value::Null,
                                );
                                accounts
                            };
                            if final_proof
                                && matches!(
                                    mode,
                                    SetupControlMode::PacketProof(PacketProofMode::Identity)
                                )
                            {
                                use anchor_lang::AccountDeserialize;
                                let bytes = STANDARD
                                    .decode(accounts[1]["data"][0].as_str().unwrap())
                                    .unwrap();
                                let mut market = market_client::state::Market::try_deserialize(
                                    &mut bytes.as_slice(),
                                )
                                .unwrap();
                                market.terms_hash[0] ^= 1;
                                accounts[1] = drain_account(&market);
                            }
                            let floor = value["params"][1]["minContextSlot"].as_u64().unwrap();
                            // A changed finalized view must be strictly later than
                            // the pending view already committed by Sender.poll.
                            serde_json::json!({"context":{"slot":floor.max(if advanced { 14 } else { 10 })},"value":accounts})
                        }
                        "getLatestBlockhash" => {
                            task_latest_calls.fetch_add(1, Ordering::SeqCst);
                            serde_json::json!({"context":{"slot":10},"value":{
                                "blockhash":bs58::encode([7;32]).into_string(),
                                "lastValidBlockHeight":160
                            }})
                        }
                        "simulateTransaction" => serde_json::json!({
                            "context":{"slot":10},"value":{"err":null,"logs":[]}
                        }),
                        "sendTransaction" => {
                            assert_eq!(value["params"][1]["maxRetries"], 0);
                            assert_eq!(
                                value["params"][1]["minContextSlot"],
                                if public.is_some() { 12 } else { 10 }
                            );
                            assert_eq!(value["params"][1]["skipPreflight"], false);
                            let packet = STANDARD
                                .decode(value["params"][0].as_str().unwrap())
                                .unwrap();
                            let tx: Transaction = bincode::deserialize(&packet).unwrap();
                            task_packets.lock().unwrap().push(packet);
                            serde_json::json!(if matches!(
                                mode,
                                SetupControlMode::Drain(DrainRecoveryMode::ReceiptMismatch)
                            ) {
                                bs58::encode([99; 64]).into_string()
                            } else {
                                tx.signatures[0].to_string()
                            })
                        }
                        "getSignatureStatuses" => {
                            let poll = task_status_calls.fetch_add(1, Ordering::SeqCst);
                            if poll == 2 && matches!(mode, SetupControlMode::PacketProof(_)) {
                                let guard = task_proof_store.lock().unwrap();
                                let (db, id) = guard.as_ref().unwrap();
                                let store = Store::open(db).unwrap();
                                *task_proof_store_snapshot.lock().unwrap() = Some((
                                    store.intent(*id).unwrap().unwrap(),
                                    store.context_floor().unwrap(),
                                ));
                                drop(store);
                            }
                            if poll >= 2
                                && matches!(
                                    mode,
                                    SetupControlMode::PacketProof(
                                        PacketProofMode::PermanentPending
                                            | PacketProofMode::LateFresh
                                    )
                                )
                            {
                                thread::sleep(Duration::from_millis(20));
                            }
                            let status = match mode {
                                SetupControlMode::PacketProof(packet_mode) if poll > 0 => {
                                    serde_json::json!({
                                        "slot":12,"confirmations":null,"confirmationStatus":"finalized",
                                        "err": if poll >= 2 && matches!(packet_mode, PacketProofMode::FinalizedError) {
                                            serde_json::json!({"InstructionError":[0,{"Custom":1}]})
                                        } else { serde_json::Value::Null }
                                    })
                                }
                                SetupControlMode::Drain(drain) if poll > 0 => match drain {
                                    DrainRecoveryMode::SignatureSuccess => serde_json::json!({
                                        "slot":12,"confirmations":null,"confirmationStatus":"finalized","err":null
                                    }),
                                    DrainRecoveryMode::SignatureError => serde_json::json!({
                                        "slot":12,"confirmations":null,"confirmationStatus":"finalized",
                                        "err":{"InstructionError":[0,{"Custom":1}]}
                                    }),
                                    DrainRecoveryMode::ConfirmedPending => serde_json::json!({
                                        "slot":12,"confirmations":1,"confirmationStatus":"confirmed","err":null
                                    }),
                                    _ => serde_json::Value::Null,
                                },
                                SetupControlMode::ReceiptOnly
                                    if task_packets.lock().unwrap().len() >= 2 =>
                                {
                                    serde_json::json!({
                                        "slot":11,"confirmations":null,"confirmationStatus":"finalized","err":null
                                    })
                                }
                                SetupControlMode::ConfirmedThenFinalized if poll == 0 => {
                                    serde_json::json!({
                                        "slot":11,"confirmations":1,"confirmationStatus":"confirmed","err":null
                                    })
                                }
                                SetupControlMode::ConfirmedThenFinalized => serde_json::json!({
                                    "slot":11,"confirmations":null,"confirmationStatus":"finalized","err":null
                                }),
                                SetupControlMode::FinalizedError => serde_json::json!({
                                    "slot":11,"confirmations":null,"confirmationStatus":"finalized",
                                    "err":{"InstructionError":[0,{"Custom":1}]}
                                }),
                                _ => serde_json::Value::Null,
                            };
                            let slot =
                                if poll > 0 && matches!(mode, SetupControlMode::PacketProof(_)) {
                                    215
                                } else if poll > 0
                                    && matches!(
                                        mode,
                                        SetupControlMode::Drain(DrainRecoveryMode::StalePoll)
                                    )
                                {
                                    11
                                } else if poll > 0 && matches!(mode, SetupControlMode::Drain(_)) {
                                    14
                                } else {
                                    12
                                };
                            serde_json::json!({"context":{"slot":slot},"value":[status]})
                        }
                        "getTransaction" => {
                            assert!(matches!(mode, SetupControlMode::PacketProof(_)));
                            assert_eq!(value["params"][1]["commitment"], "finalized");
                            let packets = task_packets.lock().unwrap();
                            let tx: Transaction = bincode::deserialize(&packets[0]).unwrap();
                            assert_eq!(value["params"][0], tx.signatures[0].to_string());
                            task_transaction_calls.fetch_add(1, Ordering::SeqCst);
                            serde_json::json!({"slot":12,"version":"legacy","meta":{"err":null,"computeUnitsConsumed":12345}})
                        }
                        "getSlot" => {
                            task_progress_requests.lock().unwrap().push(value.clone());
                            serde_json::json!(match value["params"][0]["commitment"]
                                .as_str()
                                .unwrap()
                            {
                                "confirmed" => 25,
                                "finalized" => 12,
                                _ => panic!("unexpected commitment"),
                            })
                        }
                        "getBlockHeight" => {
                            task_progress_requests.lock().unwrap().push(value.clone());
                            serde_json::json!(if matches!(mode, SetupControlMode::Expired)
                                || matches!(
                                    mode,
                                    SetupControlMode::Drain(DrainRecoveryMode::Expired)
                                ) && !task_packets.lock().unwrap().is_empty()
                            {
                                161
                            } else {
                                12
                            })
                        }
                        _ => panic!("unexpected setup control method"),
                    };
                    let drain_remote = matches!(mode, SetupControlMode::Drain(drain) if
                    value["method"] == "sendTransaction" && !matches!(drain, DrainRecoveryMode::ReceiptMismatch)
                    || value["method"] == "getSignatureStatuses" && (
                        matches!(drain, DrainRecoveryMode::PollError) && task_status_calls.load(Ordering::SeqCst) > 1
                    ));
                    let proof_remote =
                        if value["method"] == "getMultipleAccounts"
                            && task_status_calls.load(Ordering::SeqCst) >= 3
                        {
                            match mode {
                                SetupControlMode::PacketProof(
                                    PacketProofMode::PendingThenFresh,
                                ) if task_proof_requests.lock().unwrap().len() == 1 => Some(-32016),
                                SetupControlMode::PacketProof(
                                    PacketProofMode::PermanentPending,
                                ) => Some(-32016),
                                SetupControlMode::PacketProof(PacketProofMode::RpcError) => {
                                    Some(-32005)
                                }
                                _ => None,
                            }
                        } else {
                            None
                        };
                    let response = if let Some(code) = proof_remote {
                        serde_json::json!({"jsonrpc":"2.0","id":1,"error":{"code":code,"message":"synthetic account proof refusal"}})
                    } else if drain_remote || value["method"] == "sendTransaction" && matches!(mode, SetupControlMode::PacketProof(_)) {
                        serde_json::json!({"jsonrpc":"2.0","id":1,"error":{"code":-32002,"message":"synthetic remote refusal"}})
                    } else if matches!(mode, SetupControlMode::ProgressError) {
                        serde_json::json!({"jsonrpc":"2.0","id":1,"error":{"code":-32005,"message":"PRIVATE_REASON_SIGNATURE_PACKET_SOURCE_LOG"}})
                    } else if matches!(mode, SetupControlMode::ProgressMalformed) {
                        serde_json::json!({"jsonrpc":"2.0","id":1,"result":"PRIVATE_REASON_SIGNATURE_PACKET_SOURCE_LOG"})
                    } else if value["method"] == "getSignatureStatuses" && matches!(mode, SetupControlMode::StatusRpcError) {
                        serde_json::json!({"jsonrpc":"2.0","id":1,"error":{"code":-32005,"message":"synthetic status refusal"}})
                    } else {
                        serde_json::json!({"jsonrpc":"2.0","id":1,"result":result})
                    }.to_string();
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        response.len()
                    );
                    stream.write_all(header.as_bytes()).unwrap();
                    stream.write_all(response.as_bytes()).unwrap();
                }
            });
            Self {
                url: format!("http://{address}/"),
                stop,
                packets,
                latest_calls,
                status_calls,
                progress_requests,
                finalized_accounts,
                account_proof_requests,
                transaction_calls,
                proof_store,
                proof_store_snapshot,
                thread: Some(thread),
            }
        }
    }
    impl Drop for SetupRpcControl {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(task) = self.thread.take() {
                if task.join().is_err() && !std::thread::panicking() {
                    panic!("setup control worker failed");
                }
            }
            let address = self
                .url
                .strip_prefix("http://")
                .unwrap()
                .trim_end_matches('/');
            let released = TcpListener::bind(address).is_ok();
            println!("setup_control_cleanup address={address} released={released}");
            if !std::thread::panicking() {
                assert!(released, "owned setup RPC listener remains open");
            }
        }
    }
    fn drain_account<T: anchor_lang::AccountSerialize>(account: &T) -> serde_json::Value {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let mut bytes = Vec::new();
        account.try_serialize(&mut bytes).unwrap();
        serde_json::json!({
            "owner":market_client::ID.to_string(),"data":[STANDARD.encode(&bytes),"base64"],
            "executable":false,"lamports":1,"rentEpoch":0,"space":bytes.len()
        })
    }
    fn drain_config_account(public: PublicContext) -> serde_json::Value {
        use market_client::state::{self, Config};
        drain_account(&Config {
            version: 1,
            bump: Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID).1,
            admin: Pubkey::new_from_array(public.admin),
            creator_authority: Pubkey::new_from_array(public.creator),
            resolver_authority: Pubkey::new_from_array(public.resolver),
            pauser_authority: Pubkey::new_from_array(public.pauser),
            usdc_mint: Pubkey::new_from_array(public.usdc_mint),
            seq: 1,
            ..Config::default()
        })
    }
    fn drain_finalized_accounts(
        public: PublicContext,
        request: &ReconcileRequest,
        deadline: u64,
    ) -> Vec<serde_json::Value> {
        use market_client::{
            state::{self, ActiveSlot, Market, Outcome},
            templates::FullTermsV1,
        };
        let mut terms = request
            .original_terms
            .iter()
            .map(|bytes| FullTermsV1::decode(bytes).unwrap())
            .collect::<Vec<_>>();
        terms.sort_by_key(|terms| terms.market_id().unwrap());
        let mut accounts = vec![drain_config_account(public)];
        for terms in terms {
            let (pda, bump) = Pubkey::find_program_address(
                &[state::seeds::MARKET, &terms.market_id().unwrap()],
                &market_client::ID,
            );
            accounts.push(drain_account(&Market {
                version: 1,
                bump,
                vault_bump: Pubkey::find_program_address(
                    &[state::seeds::VAULT, pda.as_ref()],
                    &market_client::ID,
                )
                .1,
                market_id: terms.market_id().unwrap(),
                status: state::status::PAUSED,
                lifecycle_seq: 1,
                event_seq: 2,
                k: terms.k,
                alpha_q64: state::ALPHA_Q64,
                outcomes: [Outcome {
                    r: 0,
                    s: 0,
                    p: state::P0_Q64,
                }; 8],
                source_id: terms.source_id,
                fixture_id: terms.fixture_id,
                template_id: terms.template_id,
                template_version: terms.template_version,
                question_key: terms.question_key().unwrap(),
                birth_ref: terms.birth_ref,
                terms_hash: terms.terms_hash().unwrap(),
                admission_deadline_slot: deadline,
                ..Market::default()
            }));
            accounts.push(drain_account(&ActiveSlot {
                version: 1,
                bump: terms.active_slot_pda().unwrap().1,
                market: pda,
                rent_refund_to: Pubkey::new_from_array(public.rent_refund_to),
                ..ActiveSlot::default()
            }));
        }
        accounts
    }
    fn drain_recovery_control(mode: DrainRecoveryMode) -> std::process::Output {
        let scratch = recovery_evidence_scratch();
        let payer = Keypair::new();
        let key = payer.pubkey().to_bytes();
        let public = PublicContext {
            fee_payer: key,
            creation_payer: key,
            creator: key,
            resolver: key,
            pauser: key,
            admin: key,
            usdc_mint: [71; 32],
            rent_refund_to: key,
            compute_unit_price_micro_lamports: 0,
        };
        let control = SetupRpcControl::scripted(SetupControlMode::Drain(mode), Some(public));
        let rpc = LoopbackRpc::new(&control.url, Default::default()).unwrap();
        let db = scratch.0.join("outbox.sqlite");
        let context = scratch.0.join("public-context.json");
        let (id, packet, request) = prepare(&db, &context, &rpc, &payer, public, 91);
        let mut store = Store::open(&db).unwrap();
        let command = planner::decode_command(&store.intent(id).unwrap().unwrap().command).unwrap();
        let planner::CommandActionV1::CreateThenPause {
            admission_deadline_slot,
        } = command.action
        else {
            panic!("control command must create then pause")
        };
        *control.finalized_accounts.lock().unwrap() =
            drain_finalized_accounts(public, &request, admission_deadline_slot);
        if matches!(
            mode,
            DrainRecoveryMode::DurableError | DrainRecoveryMode::DurableConflict
        ) {
            store.begin_attempt(id).unwrap();
            store
                .record_observation(
                    id,
                    if matches!(mode, DrainRecoveryMode::DurableError) {
                        Observation::FinalizedError {
                            context_slot: 10,
                            error: "synthetic durable failure".into(),
                        }
                    } else {
                        Observation::Conflict {
                            context_slot: 10,
                            reason: "synthetic durable conflict".into(),
                        }
                    },
                )
                .unwrap();
        }
        drop(store);
        control.latest_calls.store(0, Ordering::SeqCst);
        let output = drain(&db, &context, &control.url, id);
        let packets = control.packets.lock().unwrap();
        let expected_sends = usize::from(!matches!(
            mode,
            DrainRecoveryMode::DurableError | DrainRecoveryMode::DurableConflict
        ));
        assert_eq!(
            packets.len(),
            expected_sends,
            "{mode:?} physical send count"
        );
        for sent in packets.iter() {
            assert!(*sent == packet.bytes, "{mode:?} packet bytes changed");
            let tx: Transaction = bincode::deserialize(sent).unwrap();
            assert_eq!(tx.signatures.len(), 1);
            assert!(
                tx.signatures[0].as_ref() == packet.signature,
                "{mode:?} signature changed"
            );
        }
        drop(packets);
        assert_eq!(
            control.latest_calls.load(Ordering::SeqCst),
            0,
            "drain refreshed blockhash"
        );
        let polls = control.status_calls.load(Ordering::SeqCst);
        assert!((1..=2).contains(&polls), "{mode:?} unbounded status polls");
        let store = Store::open(&db).unwrap();
        let intent = store.intent(id).unwrap().unwrap();
        assert!(
            intent.signed.as_ref() == Some(&packet),
            "{mode:?} persisted packet changed"
        );
        let satisfied = !matches!(
            mode,
            DrainRecoveryMode::NullPending
                | DrainRecoveryMode::ConfirmedPending
                | DrainRecoveryMode::Expired
        );
        assert_eq!(
            intent.finalized_accounts_satisfied,
            satisfied,
            "{mode:?} finalized account proof: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        if output.status.success()
            && matches!(
                mode,
                DrainRecoveryMode::SignatureSuccess | DrainRecoveryMode::AccountsSatisfied
            )
        {
            assert_eq!(polls, 2, "success requires one fresh poll after refusal");
        }
        println!("drain_recovery mode={mode:?} success={} sends={expected_sends} polls={polls} accounts_satisfied={} packet_equal=true signature_equal=true latest_blockhash_calls=0", output.status.success(), intent.finalized_accounts_satisfied);
        output
    }
    #[test]
    fn drain_recovery_remote_refusal_accepts_distinct_fresh_finalized_proofs() {
        let mut refusals = Vec::new();
        for (mode, expected) in [
            (
                DrainRecoveryMode::SignatureSuccess,
                "keeper drain: FinalizedSuccess",
            ),
            (
                DrainRecoveryMode::AccountsSatisfied,
                "keeper drain: FinalizedAccountsSatisfied",
            ),
        ] {
            let output = drain_recovery_control(mode);
            if !output.status.success() {
                refusals.push(format!(
                    "{mode:?}: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            } else {
                assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), expected);
                assert!(output.stderr.is_empty());
            }
        }
        assert!(
            refusals.is_empty(),
            "stale send errors masked finalized proof: {refusals:?}"
        );
    }
    #[test]
    fn drain_recovery_never_masks_terminal_pending_expired_stale_or_safety_refusals() {
        for mode in [
            DrainRecoveryMode::SignatureError,
            DrainRecoveryMode::NullPending,
            DrainRecoveryMode::ConfirmedPending,
            DrainRecoveryMode::Expired,
            DrainRecoveryMode::StalePoll,
            DrainRecoveryMode::PollError,
            DrainRecoveryMode::ReceiptMismatch,
        ] {
            let output = drain_recovery_control(mode);
            assert!(
                !output.status.success(),
                "{mode:?} insufficient proof became success"
            );
            assert!(output.stdout.is_empty());
            let expected = if matches!(mode, DrainRecoveryMode::ReceiptMismatch) {
                "keeper drain refused: Sender(ReceiptMismatch)"
            } else {
                "keeper drain refused: Sender(Rpc(Remote(-32002)))"
            };
            assert_eq!(
                String::from_utf8(output.stderr).unwrap().trim(),
                expected,
                "{mode:?} original refusal lost"
            );
        }
        // These pre-seeded terminal observations never attempt a send. Existing
        // terminal verdicts remain distinct from either financial-success proof.
        for (mode, expected) in [
            (
                DrainRecoveryMode::DurableError,
                "keeper drain: FinalizedError",
            ),
            (DrainRecoveryMode::DurableConflict, "keeper drain: Conflict"),
        ] {
            let output = drain_recovery_control(mode);
            assert!(
                output.status.success(),
                "{mode:?} existing terminal verdict changed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), expected);
            assert!(output.stderr.is_empty());
        }
    }
    fn packet_finality_fixture(
        mode: PacketProofMode,
        run: impl FnOnce(
            &PathBuf,
            &PathBuf,
            IntentId,
            &SignedSubmission,
            &LoopbackRpc,
            &ReconcileRequest,
            &SetupRpcControl,
        ),
    ) {
        let scratch = recovery_evidence_scratch();
        let payer = Keypair::new();
        let key = payer.pubkey().to_bytes();
        let public = PublicContext {
            fee_payer: key,
            creation_payer: key,
            creator: key,
            resolver: key,
            pauser: key,
            admin: key,
            usdc_mint: [71; 32],
            rent_refund_to: key,
            compute_unit_price_micro_lamports: 0,
        };
        let control = SetupRpcControl::scripted(SetupControlMode::PacketProof(mode), Some(public));
        let rpc = LoopbackRpc::new(&control.url, Default::default()).unwrap();
        let db = scratch.0.join("outbox.sqlite");
        let context = scratch.0.join("public-context.json");
        let (id, packet, request) = prepare(&db, &context, &rpc, &payer, public, 91);
        let store = Store::open(&db).unwrap();
        let command = planner::decode_command(&store.intent(id).unwrap().unwrap().command).unwrap();
        let planner::CommandActionV1::CreateThenPause {
            admission_deadline_slot,
        } = command.action
        else {
            panic!("control command must create then pause")
        };
        *control.finalized_accounts.lock().unwrap() =
            drain_finalized_accounts(public, &request, admission_deadline_slot);
        drop(store);
        control.latest_calls.store(0, Ordering::SeqCst);
        *control.proof_store.lock().unwrap() = Some((db.clone(), id));
        run(&db, &context, id, &packet, &rpc, &request, &control);
        let packets = control.packets.lock().unwrap();
        assert_eq!(packets.as_slice(), [packet.bytes.clone()]);
        let tx: Transaction = bincode::deserialize(&packets[0]).unwrap();
        assert_eq!(tx.signatures.len(), 1);
        assert_eq!(tx.signatures[0].as_ref(), packet.signature);
        drop(packets);
        assert_eq!(control.latest_calls.load(Ordering::SeqCst), 0);
        assert_eq!(control.status_calls.load(Ordering::SeqCst), 3);
        let store = Store::open(&db).unwrap();
        let intent = store.intent(id).unwrap().unwrap();
        assert_eq!(intent.signed.as_ref(), Some(&packet));
        assert!(intent.finalized_accounts_satisfied);
        assert_eq!(store.context_floor().unwrap(), 215);
        assert_eq!(
            control.proof_store_snapshot.lock().unwrap().as_ref(),
            Some(&(intent, store.context_floor().unwrap())),
            "account proof mutated durable Store state"
        );
        println!("packet_finality_control mode={mode:?} sends=1 polls=3 account_reads={} latest_blockhash_calls=0 floor=215 packet_equal=true signature_equal=true accounts_satisfied=true store_unchanged=true writer_released=true",
            control.account_proof_requests.lock().unwrap().len());
    }
    #[test]
    fn packet_finality_control_pending_then_fresh_uses_original_packet_effect() {
        packet_finality_fixture(
            PacketProofMode::PendingThenFresh,
            |db, context, id, packet, rpc, request, control| {
                packet_effect(
                    RecoveryStage::UnknownRestart,
                    db,
                    context,
                    &control.url,
                    id,
                    packet,
                    rpc,
                    request,
                );
                let requests = control.account_proof_requests.lock().unwrap();
                assert_eq!(
                    requests.len(),
                    2,
                    "same final proof must survive one ContextPending"
                );
                assert_eq!(
                    requests[0], requests[1],
                    "immutable account proof request changed"
                );
                assert_eq!(requests[0]["params"][1]["minContextSlot"], 215);
                assert_eq!(control.transaction_calls.load(Ordering::SeqCst), 1);
            },
        );
    }
    fn packet_finality_drain_request(
        db: &PathBuf,
        context: &PathBuf,
        id: IntentId,
        request: &ReconcileRequest,
        control: &SetupRpcControl,
    ) -> ReconcileRequest {
        let output = drain(db, context, &control.url, id);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let store = Store::open(db).unwrap();
        assert!(
            store
                .intent(id)
                .unwrap()
                .unwrap()
                .finalized_accounts_satisfied
        );
        let mut current = request.clone();
        current.persisted_floor = store.context_floor().unwrap();
        assert_eq!(current.persisted_floor, 215);
        drop(store);
        current
    }
    fn panic_message(error: Box<dyn std::any::Any + Send>) -> String {
        if let Some(message) = error.downcast_ref::<String>() {
            message.clone()
        } else if let Some(message) = error.downcast_ref::<&str>() {
            message.to_string()
        } else {
            panic!("unexpected panic payload")
        }
    }
    #[test]
    fn packet_finality_control_pending_exhausts_shared_horizon_and_late_fresh_refuses() {
        for mode in [
            PacketProofMode::PermanentPending,
            PacketProofMode::LateFresh,
        ] {
            packet_finality_fixture(mode, |db, context, id, packet, rpc, request, control| {
                let current = packet_finality_drain_request(db, context, id, request, control);
                let budget_left = if matches!(mode, PacketProofMode::LateFresh) {
                    50
                } else {
                    80
                };
                let started = Instant::now();
                let original_start =
                    started - (FINALITY_HORIZON - Duration::from_millis(budget_left));
                wait_finalized_since(rpc, packet.signature, original_start);
                let result = wait_finalized_accounts(original_start, || {
                    reconcile::read_finalized(rpc, &current)
                });
                assert_eq!(
                    result.unwrap_err(),
                    reconcile::ReconcileError::ContextPending
                );
                assert!(original_start.elapsed() >= FINALITY_HORIZON);
                assert!(
                    started.elapsed() < Duration::from_secs(1),
                    "account stage started a second horizon"
                );
                let requests = control.account_proof_requests.lock().unwrap();
                assert_eq!(
                    requests.len(),
                    1,
                    "expired budget must not start another read"
                );
                assert_eq!(requests[0]["params"][1]["minContextSlot"], 215);
                drop(requests);
                let reads_before = control.account_proof_requests.lock().unwrap().len();
                let expired = wait_finalized_accounts(original_start, || {
                    reconcile::read_finalized(rpc, &current)
                });
                assert_eq!(
                    expired.unwrap_err(),
                    reconcile::ReconcileError::ContextPending
                );
                assert_eq!(
                    control.account_proof_requests.lock().unwrap().len(),
                    reads_before
                );
                assert_eq!(control.transaction_calls.load(Ordering::SeqCst), 0);
                println!("packet_finality_deadline mode={mode:?} budget_remaining_ms={budget_left} signature_and_accounts_shared=true late_or_pending_refused=true expired_reads=0 duration_ms={}", started.elapsed().as_millis());
            });
        }
    }
    #[test]
    fn packet_finality_control_nonpending_rpc_chain_identity_fail_immediately() {
        for (mode, expected, reads) in [
            (PacketProofMode::RpcError, "Rpc", 1),
            (PacketProofMode::Chain, "Chain", 0),
            (PacketProofMode::Identity, "Identity", 1),
        ] {
            packet_finality_fixture(mode, |db, context, id, packet, rpc, request, control| {
                let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    packet_effect(
                        RecoveryStage::UnknownRestart,
                        db,
                        context,
                        &control.url,
                        id,
                        packet,
                        rpc,
                        request,
                    );
                }))
                .unwrap_err();
                let message = panic_message(refused);
                assert!(
                    message.contains(&format!("Err` value: {expected}")),
                    "wrong refusal: {message}"
                );
                assert_eq!(control.account_proof_requests.lock().unwrap().len(), reads);
                assert_eq!(control.transaction_calls.load(Ordering::SeqCst), 0);
            });
        }
        // The RPC owner rejects a regressed context before reconcile sees it.
        // Exercise reconcile's distinct Regression proof with the same synthetic accounts.
        packet_finality_fixture(
            PacketProofMode::PendingThenFresh,
            |db, context, id, packet, rpc, request, control| {
                let mut current = packet_finality_drain_request(db, context, id, request, control);
                wait_finalized(rpc, packet.signature);
                let keys = reconcile::account_keys(&current).unwrap();
                assert_eq!(
                    rpc.multiple_accounts(&keys, 215).unwrap_err(),
                    RpcError::Remote(-32016)
                );
                let snapshot = rpc.multiple_accounts(&keys, 215).unwrap();
                current.persisted_floor = 216;
                let mut snapshot = Some(snapshot);
                let mut calls = 0;
                let started = Instant::now();
                let result = wait_finalized_accounts(started, || {
                    calls += 1;
                    reconcile::prove_snapshot(
                        &current,
                        Commitment::Finalized,
                        snapshot.take().expect("Regression must never retry"),
                    )
                });
                assert_eq!(result.unwrap_err(), reconcile::ReconcileError::Regression);
                assert_eq!(calls, 1);
                assert!(started.elapsed() < Duration::from_millis(150));
                assert_eq!(control.transaction_calls.load(Ordering::SeqCst), 0);
                println!(
                    "packet_finality_control Regression reads=1 retries=0 floor_unchanged=true"
                );
            },
        );
    }
    #[test]
    fn packet_finality_control_finalized_error_and_late_signature_reject_before_accounts() {
        packet_finality_fixture(
            PacketProofMode::FinalizedError,
            |db, context, id, packet, rpc, request, control| {
                let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    packet_effect(
                        RecoveryStage::UnknownRestart,
                        db,
                        context,
                        &control.url,
                        id,
                        packet,
                        rpc,
                        request,
                    );
                }))
                .unwrap_err();
                assert_eq!(panic_message(refused), "actual transaction finalized error");
                assert!(control.account_proof_requests.lock().unwrap().is_empty());
                assert_eq!(control.transaction_calls.load(Ordering::SeqCst), 0);
            },
        );
        packet_finality_fixture(
            PacketProofMode::LateFresh,
            |db, context, id, packet, rpc, request, control| {
                packet_finality_drain_request(db, context, id, request, control);
                let original_start =
                    Instant::now() - (FINALITY_HORIZON - Duration::from_millis(10));
                let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    wait_finalized_since(rpc, packet.signature, original_start);
                }))
                .unwrap_err();
                assert_eq!(
                    panic_message(refused),
                    "actual transaction finality timeout"
                );
                assert!(control.account_proof_requests.lock().unwrap().is_empty());
                assert_eq!(control.transaction_calls.load(Ordering::SeqCst), 0);
            },
        );
    }
    #[test]
    fn progress_control_commitments_checked_gap_and_unknown_are_safe() {
        let control = SetupRpcControl::new(SetupControlMode::NeverLands);
        let rpc = LoopbackRpc::new(&control.url, Default::default()).unwrap();
        let progress = chain_progress(&rpc, Some(20));
        assert_eq!(progress.confirmed_slot, Some(25));
        assert_eq!(progress.processed_slot, None);
        assert_eq!(progress.finalized_slot, Some(12));
        assert_eq!(progress.finalized_height, Some(12));
        assert_eq!(progress.finalized_gap_to_tx, Some(8));
        let requests = control.progress_requests.lock().unwrap();
        assert_eq!(requests.len(), 3);
        for (request, commitment) in requests[..2].iter().zip(["confirmed", "finalized"]) {
            assert_eq!(request["method"], "getSlot");
            assert_eq!(
                request["params"],
                serde_json::json!([{"commitment":commitment,"minContextSlot":0}])
            );
        }
        assert_eq!(requests[2]["method"], "getBlockHeight");
        assert_eq!(
            requests[2]["params"],
            serde_json::json!([{"commitment":"finalized","minContextSlot":0}])
        );
        drop(requests);
        assert_eq!(chain_progress(&rpc, Some(10)).finalized_gap_to_tx, None);
        assert_eq!(chain_progress(&rpc, None).finalized_gap_to_tx, None);
        for mode in [
            SetupControlMode::ProgressError,
            SetupControlMode::ProgressMalformed,
        ] {
            let control = SetupRpcControl::new(mode);
            let rpc = LoopbackRpc::new(&control.url, Default::default()).unwrap();
            let progress = chain_progress(&rpc, Some(20));
            assert_eq!(progress, ChainProgress::default());
            let safe = format!("{progress:?}");
            assert_eq!(safe, "processed_slot=UNKNOWN confirmed_slot=UNKNOWN finalized_slot=UNKNOWN finalized_height=UNKNOWN finalized_gap_to_tx=UNKNOWN");
            for private in ["PRIVATE", "SIGNATURE", "PACKET", "SOURCE", "LOG", "REASON"] {
                assert!(!safe.contains(private));
            }
            assert_eq!(control.progress_requests.lock().unwrap().len(), 3);
        }
    }

    #[test]
    fn setup_finality_control_receipt_only_rebroadcasts_identical_signed_bytes() {
        let control = SetupRpcControl::receipt_without_first_execution();
        let rpc = LoopbackRpc::new(&control.url, Default::default()).unwrap();
        let payer = Keypair::new();
        let mint = Keypair::new();
        send(
            &rpc,
            &payer,
            &[&mint],
            &[create_account_with_rent_ix(
                &payer.pubkey(),
                &mint.pubkey(),
                82,
                100,
            )],
        );
        let packets = control.packets.lock().unwrap();
        assert_eq!(packets.len(), 2);
        assert_eq!(packets[0], packets[1]);
        assert_eq!(control.latest_calls.load(Ordering::SeqCst), 1);
    }
    fn controlled_setup(
        mode: SetupControlMode,
    ) -> (
        std::result::Result<SetupFinalityEvidence, SetupFailure>,
        SetupRpcControl,
    ) {
        let control = SetupRpcControl::new(mode);
        let rpc = LoopbackRpc::new(&control.url, Default::default()).unwrap();
        let latest = rpc.latest_blockhash(0).unwrap();
        let payer = Keypair::new();
        let mint = Keypair::new();
        let checked = market_client::transaction::build_legacy_transaction(
            Hash::new_from_array(latest.blockhash),
            &payer,
            &[&mint],
            &[create_account_with_rent_ix(
                &payer.pubkey(),
                &mint.pubkey(),
                82,
                100,
            )],
            1_400_000,
            0,
        )
        .unwrap();
        let signature = checked.signature().as_ref().try_into().unwrap();
        let result = submit_setup(
            &rpc,
            checked.packet_bytes(),
            signature,
            &latest,
            SetupWait {
                budget: Duration::from_millis(500),
                poll: Duration::from_millis(2),
                rebroadcast: Duration::from_millis(2),
            },
        );
        (result, control)
    }
    #[test]
    fn setup_finality_control_confirmed_is_not_finalized() {
        let (result, control) = controlled_setup(SetupControlMode::ConfirmedThenFinalized);
        let evidence = result.unwrap();
        assert_eq!(evidence.commitment, Some(Commitment::Finalized));
        assert_eq!(evidence.polls, 2);
        assert_eq!(control.status_calls.load(Ordering::SeqCst), 2);
        assert_eq!(control.packets.lock().unwrap().len(), 1);
    }
    #[test]
    fn setup_finality_control_finalized_error_is_red_without_retry() {
        let (result, control) = controlled_setup(SetupControlMode::FinalizedError);
        let failure = result.unwrap_err();
        assert_eq!(failure.kind, SetupFailureKind::FinalizedError);
        assert_eq!(failure.evidence.sends, 1);
        assert_eq!(control.packets.lock().unwrap().len(), 1);
    }
    #[test]
    fn setup_finality_control_expiry_never_refreshes_or_resigns() {
        let (result, control) = controlled_setup(SetupControlMode::Expired);
        let failure = result.unwrap_err();
        assert_eq!(failure.kind, SetupFailureKind::Expired);
        assert_eq!(failure.evidence.block_height, Some(161));
        assert_eq!(control.latest_calls.load(Ordering::SeqCst), 1);
        assert_eq!(control.packets.lock().unwrap().len(), 1);
    }
    #[test]
    fn setup_finality_control_rpc_errors_are_timeout_evidence() {
        let (result, control) = controlled_setup(SetupControlMode::StatusRpcError);
        let failure = result.unwrap_err();
        assert_eq!(failure.kind, SetupFailureKind::Timeout);
        assert!(failure.evidence.rpc_errors > 0);
        assert_eq!(
            failure.evidence.last_rpc_error,
            Some(RpcError::Remote(-32005))
        );
        assert_eq!(failure.evidence.absent, 0);
        assert_eq!(control.packets.lock().unwrap().len(), 1);
    }
    #[test]
    fn setup_finality_control_rebroadcast_is_bounded_without_false_success() {
        let (result, control) = controlled_setup(SetupControlMode::NeverLands);
        let failure = result.unwrap_err();
        assert_eq!(failure.kind, SetupFailureKind::Timeout);
        let packets = control.packets.lock().unwrap();
        assert_eq!(packets.len(), 8);
        assert!(packets.iter().all(|packet| packet == &packets[0]));
        assert_eq!(control.latest_calls.load(Ordering::SeqCst), 1);
        assert_eq!(failure.evidence.context_slot, Some(12));
        assert_eq!(failure.evidence.block_height, Some(12));
    }
    #[test]
    fn proxy_accepted_nonblocking_socket_waits_for_delayed_request() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
        let task = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_nonblocking(true).unwrap();
            accepted_tx.send(()).unwrap();
            read_http(&mut stream)
        });
        let mut client = TcpStream::connect(address).unwrap();
        accepted_rx.recv().unwrap();
        thread::sleep(Duration::from_millis(40));
        let request = b"POST / HTTP/1.1\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
        client.write_all(request).unwrap();
        assert_eq!(task.join().unwrap(), request);
    }
    impl DropFirstProxy {
        fn new(upstream: &str) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let upstream = upstream
                .trim_start_matches("http://")
                .trim_end_matches('/')
                .to_owned();
            let stop = Arc::new(AtomicBool::new(false));
            let sends = Arc::new(AtomicUsize::new(0));
            let thread_stop = stop.clone();
            let thread_sends = sends.clone();
            let thread = thread::spawn(move || {
                while !thread_stop.load(Ordering::SeqCst) {
                    let (mut client, _) = match listener.accept() {
                        Ok(value) => value,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                            continue;
                        }
                        Err(e) => panic!("proxy accept {e}"),
                    };
                    let request = read_http(&mut client);
                    let end = request.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                    let value: serde_json::Value = serde_json::from_slice(&request[end..]).unwrap();
                    let send = value["method"] == "sendTransaction";
                    let mut node = TcpStream::connect(&upstream).unwrap();
                    node.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    node.write_all(&request).unwrap();
                    let mut response = Vec::new();
                    node.read_to_end(&mut response).unwrap();
                    if !send || thread_sends.fetch_add(1, Ordering::SeqCst) > 0 {
                        client.write_all(&response).unwrap();
                    }
                }
            });
            Self {
                url: format!("http://127.0.0.1:{port}/"),
                stop,
                sends,
                thread: Some(thread),
            }
        }
    }
    impl Drop for DropFirstProxy {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(thread) = self.thread.take() {
                if thread.join().is_err() && !std::thread::panicking() {
                    panic!("proxy worker failed");
                }
            }
        }
    }
    #[test]
    fn localhost_unknown_restart_preserves_signature_and_single_effect() {
        let payer = Keypair::new();
        let mut validator =
            Validator::start(&payer.pubkey().to_string(), &payer.pubkey().to_string());
        let public = setup(&validator.rpc, &payer);
        let scratch = Scratch(std::env::temp_dir().join(format!(
                "fp002-restart-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            )));
        fs::create_dir(&scratch.0).unwrap();
        let db = scratch.0.join("unknown.db");
        let context = scratch.0.join("public.json");
        let (id, packet, req) = prepare(&db, &context, &validator.rpc, &payer, public, 91);
        let proxy = DropFirstProxy::new(&validator.url);
        let first = drain(&db, &context, &proxy.url, id);
        assert!(
            !first.status.success(),
            "dropped send receipt must stay uncertain"
        );
        assert_eq!(
            proxy.sends.load(Ordering::SeqCst),
            1,
            "first drain did not reach send: {}",
            String::from_utf8_lossy(&first.stderr)
        );
        {
            let store = Store::open(&db).unwrap();
            let i = store.intent(id).unwrap().unwrap();
            assert!(i.attempted);
            assert_eq!(i.signed.as_ref(), Some(&packet));
            assert!(i.transport != TransportState::FinalizedError);
        }
        packet_effect(
            RecoveryStage::UnknownRestart,
            &db,
            &context,
            &validator.url,
            id,
            &packet,
            &validator.rpc,
            &req,
        );
        assert_eq!(proxy.sends.load(Ordering::SeqCst), 1);
        drop(proxy);
        validator.socket_census();
        let prepared_db = scratch.0.join("prepared.db");
        let prepared_context = scratch.0.join("prepared-public.json");
        let (id, packet, req) = prepare(
            &prepared_db,
            &prepared_context,
            &validator.rpc,
            &payer,
            public,
            92,
        );
        {
            let store = Store::open(&prepared_db).unwrap();
            assert!(!store.intent(id).unwrap().unwrap().attempted);
        }
        packet_effect(
            RecoveryStage::PreparedRestart,
            &prepared_db,
            &prepared_context,
            &validator.url,
            id,
            &packet,
            &validator.rpc,
            &req,
        );
        validator.socket_census();
        let old_genesis = validator.rpc.genesis_hash().unwrap();
        drop(validator);
        let fresh = Keypair::new();
        let mut reset = Validator::start(&fresh.pubkey().to_string(), &fresh.pubkey().to_string());
        assert_ne!(reset.rpc.genesis_hash().unwrap(), old_genesis);
        let before = fs::read(&prepared_db).unwrap();
        let refused = drain(&prepared_db, &prepared_context, &reset.url, id);
        assert!(!refused.status.success());
        assert_eq!(
            String::from_utf8(refused.stderr).unwrap().trim(),
            "keeper drain refused: Chain"
        );
        assert_eq!(fs::read(&prepared_db).unwrap(), before);
        {
            let store = Store::open(&prepared_db).unwrap();
            assert_eq!(store.intent(id).unwrap().unwrap().signed, Some(packet));
        }
        reset.socket_census();
    }
}
