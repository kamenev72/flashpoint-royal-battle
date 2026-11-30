use flashpoint_keeper::{
    planner::{self, ChainSnapshotV1, MarketFactV1, MarketIdentityV1, PlannerPolicy},
    rpc::*,
    sender::*,
    store::*,
};
use market_client::transaction::build_legacy_transaction;
use solana_hash::Hash;
use solana_keypair::Keypair;
use std::{
    cell::RefCell,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture {
    dir: PathBuf,
    store: Store,
    id: IntentId,
    message: solana_message::Message,
    packet: SignedSubmission,
}

mod command_constructor_controls {
    use anchor_lang::{
        prelude::Pubkey, solana_program::instruction::Instruction, InstructionData, ToAccountMetas,
    };
    use flashpoint_keeper::{
        planner::{
            self, CommandActionV1, CommandBasisV1, CommandV1, MarketStatusV1, ObservedMarketV1,
            VoidReasonV1,
        },
        sender::{command_message, PublicContext},
    };
    use market_client::{
        templates::{FullTermsV1, QuestionSpecV1},
        transaction::{build_legacy_transaction, restore_legacy_transaction, LegacyBuildError},
    };
    use solana_hash::Hash;
    use solana_keypair::Keypair;
    use solana_signer::Signer;
    use std::str::FromStr;

    struct Roles {
        fee: Keypair,
        creation: Keypair,
        creator: Keypair,
        pauser: Keypair,
        resolver: Keypair,
    }
    impl Roles {
        fn new() -> Self {
            Self {
                fee: Keypair::new(),
                creation: Keypair::new(),
                creator: Keypair::new(),
                pauser: Keypair::new(),
                resolver: Keypair::new(),
            }
        }
        fn context(&self) -> PublicContext {
            PublicContext {
                fee_payer: self.fee.pubkey().to_bytes(),
                creation_payer: self.creation.pubkey().to_bytes(),
                creator: self.creator.pubkey().to_bytes(),
                resolver: self.resolver.pubkey().to_bytes(),
                pauser: self.pauser.pubkey().to_bytes(),
                usdc_mint: [71; 32],
                rent_refund_to: self.creation.pubkey().to_bytes(),
                admin: [72; 32],
                compute_unit_price_micro_lamports: 17,
            }
        }
        fn signers(&self, action: &CommandActionV1) -> Vec<&dyn Signer> {
            match action {
                CommandActionV1::CreateThenPause { .. } => {
                    vec![&self.creation, &self.creator, &self.pauser]
                }
                CommandActionV1::Resolve { .. } | CommandActionV1::Void { .. } => {
                    vec![&self.resolver]
                }
                _ => vec![&self.pauser],
            }
        }
    }
    fn command(action: CommandActionV1) -> CommandV1 {
        let terms = FullTermsV1::new(
            7,
            91,
            QuestionSpecV1::equalizer(2, 1).unwrap(),
            104,
            4,
            4000,
            [1, 0],
        )
        .unwrap();
        let expected = if matches!(action, CommandActionV1::CreateThenPause { .. }) {
            None
        } else {
            Some(ObservedMarketV1 {
                account_version: 1,
                status: if matches!(action, CommandActionV1::Pause) {
                    MarketStatusV1::Open
                } else {
                    MarketStatusV1::Paused
                },
                epoch: 3,
                lifecycle_seq: 7,
                event_seq: 9,
                admission_deadline_slot: 50,
                winning_outcome: 0,
                void_reason: VoidReasonV1::None,
                resolution_ref: [0; 32],
                winning_shares: 0,
                outcome_shares: vec![0, 0],
                paid_winnings: 0,
                paid_cashback: 0,
                paid_refunds: 0,
            })
        };
        CommandV1 {
            version: 1,
            basis: CommandBasisV1 {
                genesis: [1; 32],
                program: market_client::ID.to_bytes(),
                source: 7,
                fixture: 91,
                seq: 4,
                projection_digest: [2; 32],
                context_slot: 100,
            },
            original_terms: terms.canonical_bytes().unwrap().to_vec(),
            expected,
            action,
        }
    }
    fn actions() -> Vec<CommandActionV1> {
        vec![
            CommandActionV1::CreateThenPause {
                admission_deadline_slot: 150,
            },
            CommandActionV1::Pause,
            CommandActionV1::Fence,
            CommandActionV1::ExtendThenResume {
                admission_deadline_slot: 150,
            },
            CommandActionV1::Resume,
            CommandActionV1::Resolve {
                index: 1,
                resolution_ref: [73; 32],
            },
            CommandActionV1::Void {
                reason: VoidReasonV1::FalsePremise,
                resolution_ref: [74; 32],
            },
        ]
    }
    // These expectations use the frozen generated ABI and literal request budgets.
    // They do not use command_message or FenceContext to select actions or CAS bytes.
    fn instructions(c: &CommandV1, p: &PublicContext) -> (Vec<Instruction>, u32) {
        let t = FullTermsV1::decode(&c.original_terms).unwrap();
        let config = Pubkey::find_program_address(&[b"config"], &market_client::ID).0;
        let market =
            Pubkey::find_program_address(&[b"market", &t.market_id().unwrap()], &market_client::ID)
                .0;
        let active_slot = t.active_slot_pda().unwrap().0;
        let event_authority =
            Pubkey::find_program_address(&[b"__event_authority"], &market_client::ID).0;
        let pauser = Pubkey::new_from_array(p.pauser);
        let ix = |accounts, data| Instruction {
            program_id: market_client::ID,
            accounts,
            data,
        };
        let pause = || {
            ix(
                market_client::accounts::Pause {
                    config,
                    market,
                    pauser,
                    event_authority,
                    program: market_client::ID,
                }
                .to_account_metas(None),
                market_client::instruction::Pause {}.data(),
            )
        };
        let resume = || {
            ix(
                market_client::accounts::Resume {
                    config,
                    market,
                    pauser,
                    event_authority,
                    program: market_client::ID,
                }
                .to_account_metas(None),
                market_client::instruction::Resume {
                    expected_lifecycle_seq: c.expected.as_ref().unwrap().lifecycle_seq,
                }
                .data(),
            )
        };
        match c.action {
            CommandActionV1::CreateThenPause {
                admission_deadline_slot,
            } => (
                vec![
                    ix(
                        market_client::accounts::CreateMarket {
                            config,
                            creator: Pubkey::new_from_array(p.creator),
                            payer: Pubkey::new_from_array(p.creation_payer),
                            usdc_mint: Pubkey::new_from_array(p.usdc_mint),
                            market,
                            active_slot,
                            vault: Pubkey::find_program_address(
                                &[b"vault", market.as_ref()],
                                &market_client::ID,
                            )
                            .0,
                            token_program: Pubkey::from_str(
                                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                            )
                            .unwrap(),
                            system_program: Pubkey::default(),
                            event_authority,
                            program: market_client::ID,
                        }
                        .to_account_metas(None),
                        market_client::instruction::CreateMarket {
                            args: market_client::CreateMarketArgs {
                                source_id: t.source_id,
                                fixture_id: t.fixture_id,
                                template_id: t.template_id,
                                template_version: t.template_version,
                                question_key: t.question_key().unwrap(),
                                birth_ref: t.birth_ref,
                                terms_hash: t.terms_hash().unwrap(),
                                k: t.k,
                                admission_deadline_slot,
                            },
                        }
                        .data(),
                    ),
                    pause(),
                ],
                135_000,
            ),
            CommandActionV1::Pause => (vec![pause()], 30_000),
            CommandActionV1::Fence => (vec![resume(), pause()], 60_000),
            CommandActionV1::ExtendThenResume {
                admission_deadline_slot,
            } => (
                vec![
                    ix(
                        market_client::accounts::ExtendAdmission {
                            config,
                            market,
                            pauser,
                            event_authority,
                            program: market_client::ID,
                        }
                        .to_account_metas(None),
                        market_client::instruction::ExtendAdmission {
                            new_deadline_slot: admission_deadline_slot,
                        }
                        .data(),
                    ),
                    resume(),
                ],
                60_000,
            ),
            CommandActionV1::Resume => (vec![resume()], 30_000),
            CommandActionV1::Resolve {
                index,
                resolution_ref,
            } => (
                vec![ix(
                    market_client::accounts::Resolve {
                        config,
                        market,
                        active_slot,
                        rent_refund_to: Pubkey::new_from_array(p.rent_refund_to),
                        resolver: Pubkey::new_from_array(p.resolver),
                        event_authority,
                        program: market_client::ID,
                    }
                    .to_account_metas(None),
                    market_client::instruction::Resolve {
                        expected_lifecycle_seq: c.expected.as_ref().unwrap().lifecycle_seq,
                        outcome: index,
                        resolution_ref,
                    }
                    .data(),
                )],
                35_000,
            ),
            CommandActionV1::Void { resolution_ref, .. } => (
                vec![ix(
                    market_client::accounts::Void {
                        config,
                        market,
                        active_slot,
                        rent_refund_to: Pubkey::new_from_array(p.rent_refund_to),
                        resolver: Pubkey::new_from_array(p.resolver),
                        event_authority,
                        program: market_client::ID,
                    }
                    .to_account_metas(None),
                    market_client::instruction::Void {
                        expected_lifecycle_seq: c.expected.as_ref().unwrap().lifecycle_seq,
                        reason: 2,
                        resolution_ref,
                    }
                    .data(),
                )],
                35_000,
            ),
        }
    }

    mod golden_corpus {
        use super::{
            actions, command, instructions, CommandActionV1, FullTermsV1, Pubkey, PublicContext,
        };
        use flashpoint_keeper::{planner, sender::command_message, store::digest_bytes};
        use market_client::transaction::expected_message;
        use serde_json::{json, Value};
        use solana_hash::Hash;
        use std::{fs, path::PathBuf};

        const BLOCKHASH: [u8; 32] = [75; 32];
        const WALLET: [u8; 32] = [99; 32];
        const FIXTURE_PATH: &str = "clients/ts/tests/fixtures/fp005-lifecycle-messages.json";
        const WRITE_FLAG: &str = "FP005_WRITE_NATIVE_MESSAGE_CORPUS";

        fn hex(bytes: &[u8]) -> String {
            bytes.iter().map(|byte| format!("{byte:02x}")).collect()
        }
        fn address(bytes: [u8; 32]) -> String {
            Pubkey::new_from_array(bytes).to_string()
        }
        fn fixture_path() -> PathBuf {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(FIXTURE_PATH)
        }
        fn context(price: u64) -> PublicContext {
            PublicContext {
                fee_payer: WALLET,
                creation_payer: WALLET,
                creator: WALLET,
                resolver: WALLET,
                pauser: WALLET,
                // In the readonly group this digit-leading base58 address sorts
                // before ComputeBudget under Kit's collator, but after its raw32.
                usdc_mint: [15; 32],
                rent_refund_to: WALLET,
                admin: WALLET,
                compute_unit_price_micro_lamports: price,
            }
        }

        // Test-only public formatting mirrors the existing private API serializer.
        // Identity hashes and canonical terms remain owned by the native types.
        fn original_intent(c: &planner::CommandV1, p: &PublicContext) -> Value {
            let t = FullTermsV1::decode(&c.original_terms).unwrap();
            let identity = planner::MarketIdentityV1::from_terms(&t).unwrap();
            let action = match c.action {
                CommandActionV1::CreateThenPause {
                    admission_deadline_slot,
                } => {
                    json!({"kind":"create_then_pause","admission_deadline_slot":admission_deadline_slot.to_string()})
                }
                CommandActionV1::Pause => json!({"kind":"pause"}),
                CommandActionV1::Fence => json!({"kind":"fence"}),
                CommandActionV1::ExtendThenResume {
                    admission_deadline_slot,
                } => {
                    json!({"kind":"extend_then_resume","admission_deadline_slot":admission_deadline_slot.to_string()})
                }
                CommandActionV1::Resume => json!({"kind":"resume"}),
                CommandActionV1::Resolve {
                    index,
                    resolution_ref,
                } => json!({"kind":"resolve","index":index,"resolution_ref":hex(&resolution_ref)}),
                CommandActionV1::Void {
                    reason,
                    resolution_ref,
                } => json!({"kind":"void","reason":reason,"resolution_ref":hex(&resolution_ref)}),
            };
            let expected = c.expected.as_ref().map(|m| json!({
                "account_version":m.account_version,"status":m.status,"epoch":m.epoch.to_string(),
                "lifecycle_seq":m.lifecycle_seq.to_string(),"event_seq":m.event_seq.to_string(),
                "admission_deadline_slot":m.admission_deadline_slot.to_string(),"winning_outcome":m.winning_outcome,
                "void_reason":m.void_reason,"resolution_ref":hex(&m.resolution_ref),
                "winning_shares_q64":m.winning_shares.to_string(),
                "outcome_shares_q64":m.outcome_shares.iter().map(u128::to_string).collect::<Vec<_>>(),
                "paid_winnings_micro_usdc":m.paid_winnings.to_string(),
                "paid_cashback_micro_usdc":m.paid_cashback.to_string(),"paid_refunds_micro_usdc":m.paid_refunds.to_string(),
            }));
            json!({
                "schema_version":1,"intent_id":hex(&planner::command_id(c).unwrap()),
                "market_id":hex(&identity.market_id),"question_key":hex(&identity.question_key),"terms_hash":hex(&identity.terms_hash),
                "original_terms":{
                    "schema_version":t.schema_version,"rule_version":t.rule_version,
                    "local_finality_policy_version":t.local_finality_policy_version,"source_id":t.source_id,
                    "fixture_id":t.fixture_id.to_string(),"template_id":t.template_id,"template_version":t.template_version,
                    "question":{"version":t.question.version,"side":t.question.side,"period":t.question.period,"predicate":t.question.predicate,"cutoff":t.question.cutoff},
                    "k":t.k,"outcome_order":t.outcome_order,"birth_ref":hex(&t.birth_ref),
                    "opening_seq":t.opening_seq.to_string(),"opening_clock_ms":t.opening_clock.to_string(),
                    "original_action_id":t.original_action_id.to_string(),"observed_birth_score":t.observed_birth_score,
                    "canonical_hex":hex(&c.original_terms),
                },
                "expected":expected,
                "basis":{"genesis":address(c.basis.genesis),"program":address(c.basis.program),"source_id":c.basis.source,
                    "fixture_id":c.basis.fixture.to_string(),"seq":c.basis.seq.to_string(),
                    "projection_digest":hex(&c.basis.projection_digest),"context_slot":c.basis.context_slot.to_string()},
                "action":action,"required_wallets":[address(p.fee_payer)],"admission_config_seq":"1",
            })
        }

        fn profile(p: &PublicContext) -> Value {
            let config = Pubkey::find_program_address(&[b"config"], &market_client::ID).0;
            let referral_vault = Pubkey::find_program_address(
                &[market_client::state::seeds::REFERRAL_VAULT],
                &market_client::ID,
            )
            .0;
            json!({
                "schemaVersion":1,"rpcUrl":"http://127.0.0.1:18999/",
                "expectedGenesisHash":address([1;32]),"programAddress":market_client::ID.to_string(),
                "configAddress":config.to_string(),"mintAddress":address(p.usdc_mint),
                "elfSha256":hex(&digest_bytes(b"fp005-simulated-elf-model")),"elfByteLength":128,
                "abiSha256":hex(&digest_bytes(include_bytes!("../../../idl/market.json"))),
                "roles":{"admin":address(p.admin),"creatorAuthority":address(p.creator),
                    "resolverAuthority":address(p.resolver),"pauserAuthority":address(p.pauser)},
                "treasuryDestination":address([7; 32]),"referralVault":referral_vault.to_string(),
                "upgradeAuthority":null,
            })
        }

        fn corpus() -> Value {
            let mut vectors = Vec::new();
            for action in actions() {
                for price in [0, 17] {
                    let c = command(action.clone());
                    let p = context(price);
                    let original = original_intent(&c, &p);
                    let (actions, limit) = instructions(&c, &p);
                    // Independent generated ABI accounts/CAS bytes and literal
                    // budgets must agree with the sender, before recording bytes.
                    let independent = expected_message(
                        Hash::new_from_array(BLOCKHASH),
                        &Pubkey::new_from_array(p.fee_payer),
                        &actions,
                        limit,
                        price,
                    );
                    let message = command_message(&c, &p, BLOCKHASH).unwrap();
                    assert_eq!(
                        message, independent,
                        "{} price {price}",
                        original["action"]["kind"]
                    );
                    assert_eq!(message.header.num_required_signatures, 1);
                    assert_eq!(message.account_keys[0], Pubkey::new_from_array(WALLET));
                    assert_eq!(
                        message.instructions[0].data,
                        [&[2][..], &limit.to_le_bytes()].concat()
                    );
                    assert_eq!(
                        message.instructions[1].data,
                        [&[3][..], &price.to_le_bytes()].concat()
                    );
                    assert!(message.instructions[..2]
                        .iter()
                        .all(|ix| ix.accounts.is_empty()));
                    assert_eq!(message.instructions.len(), actions.len() + 2);
                    if matches!(c.action, CommandActionV1::CreateThenPause { .. }) {
                        let compute = usize::from(message.instructions[0].program_id_index);
                        let mint = message
                            .account_keys
                            .iter()
                            .position(|key| *key == Pubkey::new_from_array(p.usdc_mint))
                            .unwrap();
                        assert!(
                            compute < mint,
                            "native raw32 order must expose the SDK collator divergence"
                        );
                        assert!(message.account_keys[mint]
                            .to_string()
                            .starts_with(|ch: char| ch.is_ascii_digit()));
                        assert!(message.account_keys[compute].to_string().starts_with('C'));
                    }
                    let bytes = message.serialize();
                    let digest = hex(&digest_bytes(&bytes));
                    let profile = profile(&p);
                    let profile_digest = hex(&digest_bytes(&serde_json::to_vec(&profile).unwrap()));
                    let preparation_id = hex(&digest_bytes(
                        &[
                            b"fp005-simulated-preparation/v1".as_slice(),
                            bytes.as_slice(),
                        ]
                        .concat(),
                    ));
                    let preparation = json!({
                        "schema_version":1,"packet_version":3,"mode":"local-rehearsal","endpoint":"http://127.0.0.1:18999/",
                        "run_id":"1","intent_id":original["intent_id"],"preparation_id":preparation_id,
                        "fixture_id":c.basis.fixture.to_string(),"source_digest":hex(&digest_bytes(b"fp005-simulated-public-source")),
                        "profile_digest":profile_digest,"genesis":address(c.basis.genesis),"program":address(c.basis.program),
                        "operator_wallet":address(WALLET),"expected_cursor":"4","original_intent":original,
                        "admitted_context_slot":"101","blockhash_context_slot":"102","config_seq":"1",
                        "blockhash":address(BLOCKHASH),"last_valid_block_height":"200",
                        "compute_unit_limit":limit,"compute_unit_price_micro_lamports":price.to_string(),
                        "expected_message_sha256":digest,"required_wallets":[address(WALLET)],
                    });
                    vectors.push(json!({
                        "id":format!("{}-cu-price-{price}",original["action"]["kind"].as_str().unwrap()),
                        "originalIntent":original,"nativeCommand":c,"nativePublicContext":p,
                        "expectedLifecycleProfile":profile,"nativePreparation":preparation,
                        "message_hex":hex(&bytes),"message_sha256":digest,"compute_unit_limit":limit,
                        "header":{"num_required_signatures":message.header.num_required_signatures,
                            "num_readonly_signed_accounts":message.header.num_readonly_signed_accounts,
                            "num_readonly_unsigned_accounts":message.header.num_readonly_unsigned_accounts},
                        "static_account_keys":message.account_keys.iter().map(ToString::to_string).collect::<Vec<_>>(),
                        "signer_prefix":message.account_keys[..usize::from(message.header.num_required_signatures)].iter().map(ToString::to_string).collect::<Vec<_>>(),
                        "compiled_instructions":message.instructions.iter().map(|ix| json!({
                            "program_id_index":ix.program_id_index,"account_indices":ix.accounts,"data_hex":hex(&ix.data),
                        })).collect::<Vec<_>>(),
                    }));
                }
            }
            assert_eq!(vectors.len(), 14);
            json!({
                "schema_version":1,"evidence_class":"simulated","n":14,
                "provenance":{
                    "owner":"flashpoint_keeper::sender::command_message",
                    "independent_owner":"command_constructor_controls::instructions + market_client::transaction::expected_message",
                    "message_codec":"solana-message 3.1.0 legacy Message::serialize",
                    "cargo_lock_sha256":hex(&digest_bytes(include_bytes!("../../../Cargo.lock"))),
                    "idl_path":"idl/market.json","idl_sha256":hex(&digest_bytes(include_bytes!("../../../idl/market.json"))),
                    "profile_digest_class":"model public profile JSON SHA256; no chain/source/runtime admission",
                    "preparation_class":"simulated public pins, original slots and block height; no signing input or bank proof",
                    "identities":"fixed public byte arrays only; no private key material, signatures, RPC or network",
                },
                "vectors":vectors,
            })
        }

        #[test]
        fn native_full_message_corpus_matches_frozen_golden_without_overwrite() {
            assert!(
                std::env::var_os(WRITE_FLAG).is_none(),
                "generator flag is forbidden in normal comparison"
            );
            let bytes = fs::read(fixture_path()).expect("native full-message golden corpus is absent; explicit root-approved generator required");
            let frozen: Value = serde_json::from_slice(&bytes).unwrap();
            check_frozen_corpus(&frozen)
                .expect("native full-message corpus drift; never regenerate automatically");
            assert_eq!(bytes, encoded_corpus(), "fixture formatting drift");
        }

        fn check_frozen_corpus(frozen: &Value) -> Result<(), &'static str> {
            if *frozen == corpus() {
                Ok(())
            } else {
                Err("native full-message corpus mismatch")
            }
        }

        fn encoded_corpus() -> Vec<u8> {
            [
                serde_json::to_vec_pretty(&corpus()).unwrap(),
                b"\n".to_vec(),
            ]
            .concat()
        }

        #[test]
        fn corpus_refuses_changed_bytes_header_action_cas_and_compute_limit() {
            let current = corpus();
            let mut changes = Vec::new();
            let mut changed = current.clone();
            changed["vectors"][0]["message_hex"] = json!("00");
            changes.push(changed);
            let mut changed = current.clone();
            changed["vectors"][0]["header"]["num_required_signatures"] = json!(2);
            changes.push(changed);
            let mut changed = current.clone();
            changed["vectors"][0]["originalIntent"]["action"]["kind"] = json!("pause");
            changes.push(changed);
            let mut changed = current.clone();
            changed["vectors"][8]["originalIntent"]["expected"]["lifecycle_seq"] = json!("8");
            changes.push(changed);
            let mut changed = current.clone();
            changed["vectors"][0]["compute_unit_limit"] = json!(134_999);
            changes.push(changed);
            for changed in changes {
                assert_eq!(
                    check_frozen_corpus(&changed),
                    Err("native full-message corpus mismatch")
                );
            }
        }

        #[test]
        #[ignore = "explicit root-approved local fixture write only"]
        fn write_native_full_message_corpus_once() {
            assert_eq!(std::env::var(WRITE_FLAG).as_deref(), Ok(FIXTURE_PATH));
            let path = fixture_path();
            let bytes = encoded_corpus();
            // create_new protects the frozen corpus against accidental replacement.
            use std::io::Write;
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .unwrap()
                .write_all(&bytes)
                .unwrap();
        }
    }

    #[test]
    fn every_command_reconstructs_exact_signed_builder_message_from_immutable_public_inputs() {
        let roles = Roles::new();
        let context = roles.context();
        for action in actions() {
            let c = command(action);
            let before = planner::encode_command(&c).unwrap();
            let (actions, limit) = instructions(&c, &context);
            let checked = build_legacy_transaction(
                Hash::new_from_array([75; 32]),
                &roles.fee,
                &roles.signers(&c.action),
                &actions,
                limit,
                17,
            )
            .unwrap();
            let expected = command_message(&c, &context, [75; 32]).unwrap();
            assert_eq!(expected, checked.transaction().message, "{:?}", c.action);
            assert_eq!(
                expected.header.num_required_signatures,
                if matches!(c.action, CommandActionV1::CreateThenPause { .. }) {
                    4
                } else {
                    2
                }
            );
            restore_legacy_transaction(checked.packet_bytes(), &expected).unwrap();
            assert_eq!(planner::encode_command(&c).unwrap(), before);
            assert!(checked.packet_bytes().len() <= 1232);
        }
    }

    #[test]
    fn restore_refuses_alternate_fee_role_mint_refund_price_and_hash() {
        let roles = Roles::new();
        let context = roles.context();
        for action in actions() {
            let c = command(action);
            let (actions, limit) = instructions(&c, &context);
            let packet = build_legacy_transaction(
                Hash::new_from_array([75; 32]),
                &roles.fee,
                &roles.signers(&c.action),
                &actions,
                limit,
                17,
            )
            .unwrap();
            let mut alternatives = vec![];
            let mut p = context;
            p.fee_payer = [76; 32];
            alternatives.push(p);
            let mut p = context;
            p.compute_unit_price_micro_lamports += 1;
            alternatives.push(p);
            match c.action {
                CommandActionV1::CreateThenPause { .. } => {
                    let mut p = context;
                    p.creation_payer = p.fee_payer;
                    alternatives.push(p);
                    let mut p = context;
                    p.creator = p.fee_payer;
                    alternatives.push(p);
                    let mut p = context;
                    p.usdc_mint = [76; 32];
                    alternatives.push(p);
                    let mut p = context;
                    p.pauser = p.fee_payer;
                    alternatives.push(p);
                }
                CommandActionV1::Resolve { .. } | CommandActionV1::Void { .. } => {
                    let mut p = context;
                    p.resolver = p.fee_payer;
                    alternatives.push(p);
                    let mut p = context;
                    p.rent_refund_to = p.fee_payer;
                    alternatives.push(p);
                }
                _ => {
                    let mut p = context;
                    p.pauser = p.fee_payer;
                    alternatives.push(p);
                }
            }
            for p in alternatives {
                assert!(matches!(
                    restore_legacy_transaction(
                        packet.packet_bytes(),
                        &command_message(&c, &p, [75; 32]).unwrap()
                    ),
                    Err(LegacyBuildError::MessageMismatch)
                ));
            }
            assert!(matches!(
                restore_legacy_transaction(
                    packet.packet_bytes(),
                    &command_message(&c, &context, [76; 32]).unwrap()
                ),
                Err(LegacyBuildError::MessageMismatch)
            ));
        }
    }

    #[test]
    fn restore_refuses_wrong_composite_budget_extra_or_reordered_actions() {
        let roles = Roles::new();
        let context = roles.context();
        for action in [
            actions()[0].clone(),
            CommandActionV1::Fence,
            actions()[3].clone(),
        ] {
            let c = command(action);
            let (actions, limit) = instructions(&c, &context);
            let expected = command_message(&c, &context, [75; 32]).unwrap();
            let mut reversed = actions.clone();
            reversed.reverse();
            let mut extra = actions.clone();
            extra.push(actions.last().unwrap().clone());
            for (mutated, cu) in [
                (actions.clone(), limit - 1),
                (reversed, limit),
                (extra, limit),
            ] {
                let packet = build_legacy_transaction(
                    Hash::new_from_array([75; 32]),
                    &roles.fee,
                    &roles.signers(&c.action),
                    &mutated,
                    cu,
                    17,
                )
                .unwrap();
                assert!(matches!(
                    restore_legacy_transaction(packet.packet_bytes(), &expected),
                    Err(LegacyBuildError::MessageMismatch)
                ));
            }
        }
    }

    #[test]
    fn malformed_commands_and_counter_overflow_are_refused_before_message_construction() {
        let context = Roles::new().context();
        let valid = command(CommandActionV1::Resume);
        let mut malformed = vec![];
        let mut c = valid.clone();
        c.version = 2;
        malformed.push(c);
        let mut c = valid.clone();
        c.basis.program = [9; 32];
        malformed.push(c);
        let mut c = valid.clone();
        c.basis.source = 1;
        malformed.push(c);
        let mut c = valid.clone();
        c.basis.fixture += 1;
        malformed.push(c);
        let mut c = valid.clone();
        c.basis.seq = 3;
        malformed.push(c);
        let mut c = valid.clone();
        c.original_terms.push(0);
        malformed.push(c);
        let mut c = valid.clone();
        c.expected = None;
        malformed.push(c);
        let mut c = valid.clone();
        c.expected.as_mut().unwrap().status = MarketStatusV1::Open;
        malformed.push(c);
        let mut c = valid.clone();
        c.expected.as_mut().unwrap().lifecycle_seq = u64::MAX;
        c.expected.as_mut().unwrap().event_seq = u64::MAX;
        malformed.push(c);
        let mut c = valid.clone();
        c.expected.as_mut().unwrap().event_seq = u64::MAX;
        malformed.push(c);
        let mut c = valid.clone();
        c.expected.as_mut().unwrap().epoch = u32::MAX;
        malformed.push(c);
        malformed.push(command(CommandActionV1::CreateThenPause {
            admission_deadline_slot: 100,
        }));
        malformed.push(command(CommandActionV1::ExtendThenResume {
            admission_deadline_slot: 100,
        }));
        malformed.push(command(CommandActionV1::Resolve {
            index: 2,
            resolution_ref: [73; 32],
        }));
        for reason in [
            VoidReasonV1::None,
            VoidReasonV1::WinnerNoShares,
            VoidReasonV1::EpisodeCancelled,
            VoidReasonV1::Unresolvable,
        ] {
            malformed.push(command(CommandActionV1::Void {
                reason,
                resolution_ref: [74; 32],
            }));
        }
        for c in malformed {
            assert!(command_message(&c, &context, [75; 32]).is_err(), "{:?}", c);
        }
        for action in [
            CommandActionV1::Resume,
            CommandActionV1::Pause,
            CommandActionV1::Fence,
            CommandActionV1::ExtendThenResume {
                admission_deadline_slot: 150,
            },
        ] {
            let mut c = command(action);
            let observed = c.expected.as_mut().unwrap();
            observed.epoch = if matches!(c.action, CommandActionV1::Pause) {
                u32::MAX
            } else {
                u32::MAX - 1
            };
            observed.lifecycle_seq = if matches!(c.action, CommandActionV1::Fence) {
                u64::MAX - 2
            } else {
                u64::MAX - 1
            };
            observed.event_seq = if matches!(
                c.action,
                CommandActionV1::Fence | CommandActionV1::ExtendThenResume { .. }
            ) {
                u64::MAX - 2
            } else {
                u64::MAX - 1
            };
            // Extend leaves lifecycle unchanged; keep its event counter >= lifecycle.
            if matches!(c.action, CommandActionV1::ExtendThenResume { .. }) {
                observed.lifecycle_seq = u64::MAX - 2;
            }
            let lifecycle_seq = observed.lifecycle_seq;
            let message = command_message(&c, &context, [75; 32]).unwrap();
            if !matches!(c.action, CommandActionV1::Pause) {
                let resume_index = if matches!(c.action, CommandActionV1::ExtendThenResume { .. }) {
                    3
                } else {
                    2
                };
                assert_eq!(
                    &message.instructions[resume_index].data[8..16],
                    &lifecycle_seq.to_le_bytes()
                );
            }
        }
    }

    #[test]
    fn next_goal_original_terms_allow_none_index_and_public_context_rejects_unknown_fields() {
        let roles = Roles::new();
        let context = roles.context();
        let mut c = command(CommandActionV1::Resolve {
            index: 2,
            resolution_ref: [73; 32],
        });
        c.original_terms = FullTermsV1::new(
            7,
            91,
            QuestionSpecV1::next_goal(2).unwrap(),
            104,
            4,
            4000,
            [1, 0],
        )
        .unwrap()
        .canonical_bytes()
        .unwrap()
        .to_vec();
        c.expected.as_mut().unwrap().outcome_shares = vec![0, 0, 0];
        let (actions, limit) = instructions(&c, &context);
        let signed = build_legacy_transaction(
            Hash::new_from_array([75; 32]),
            &roles.fee,
            &[&roles.resolver],
            &actions,
            limit,
            17,
        )
        .unwrap();
        assert_eq!(
            signed.transaction().message,
            command_message(&c, &context, [75; 32]).unwrap()
        );
        let mut serialized = serde_json::to_value(context).unwrap();
        serialized
            .as_object_mut()
            .unwrap()
            .insert("signed_message".into(), serde_json::json!([]));
        assert!(serde_json::from_value::<PublicContext>(serialized).is_err());
    }
}
impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "fp002-sender-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let mut store = Store::open(dir.join("db")).unwrap();
        store
            .bind_chain([1; 32], market_client::ID.to_bytes())
            .unwrap();
        let config = flashpoint_keeper::reducer::ReducerConfig {
            source: 7,
            fixture: 91,
            archive_digest: [17; 32],
            first_seq: 2,
            ttl_ms: 300_000,
        };
        let mut anchor = None;
        for (seq, action, side, score) in [
            (
                2,
                flashpoint_keeper::events::ActionV1::Connected,
                None,
                [0, 0],
            ),
            (3, flashpoint_keeper::events::ActionV1::Status, None, [0, 0]),
            (
                4,
                flashpoint_keeper::events::ActionV1::Goal,
                Some(1),
                [1, 0],
            ),
        ] {
            use flashpoint_keeper::events::*;
            let event = encode_revision(&RevisionV1 {
                version: 1,
                source: 7,
                fixture: 91,
                seq,
                action_id: seq + 100,
                ts: seq * 1000,
                clock: Some(ClockV1 {
                    milliseconds: seq * 1000,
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
                    flashpoint_keeper::reducer::reduce(old, &event, &config)
                        .map_err(|e| e.to_string())
                })
                .unwrap();
            anchor = Some(event);
        }
        let anchor = anchor.unwrap();
        let projection = store.projection(7, 91).unwrap().unwrap();
        let state = flashpoint_keeper::reducer::decode_projection(&projection, &config).unwrap();
        let mut facts = state
            .markets
            .iter()
            .map(|m| MarketFactV1 {
                identity: MarketIdentityV1::from_terms(
                    &market_client::templates::FullTermsV1::decode(&m.original_terms).unwrap(),
                )
                .unwrap(),
                market: None,
                active_slot: None,
            })
            .collect::<Vec<_>>();
        facts.sort_by_key(|f| f.identity.market_id);
        let snapshot = ChainSnapshotV1 {
            version: 1,
            genesis: [1; 32],
            program: market_client::ID.to_bytes(),
            source: 7,
            fixture: 91,
            context_slot: 10,
            facts,
        };
        let bytes = planner::encode_snapshot(&snapshot).unwrap();
        let feedback = FinalizedFeedback {
            genesis: [1; 32],
            program: market_client::ID.to_bytes(),
            source_anchor: SourceAnchor {
                cursor: projection.cursor,
                projection_digest: projection.digest,
            },
            context_slot: 10,
            snapshot_digest: digest_bytes(&bytes),
            snapshot: bytes,
        };
        store
            .apply_chain_feedback(&feedback, |ctx| {
                planner::plan_feedback(
                    ctx,
                    &feedback,
                    &config,
                    &anchor,
                    PlannerPolicy {
                        admission_window_slots: 50,
                    },
                )
                .map_err(|e| e.to_string())
            })
            .unwrap();
        let id = store.eligible_intents().unwrap()[0].id;
        let key = Keypair::new();
        let checked =
            build_legacy_transaction(Hash::new_from_array([3; 32]), &key, &[], &[], 60_000, 0)
                .unwrap();
        let message = checked.transaction().message.clone();
        let packet = SignedSubmission {
            bytes: checked.packet_bytes().to_vec(),
            signature: checked.signature().as_ref().try_into().unwrap(),
            blockhash: [3; 32],
            last_valid_block_height: 50,
            context_slot: 10,
        };
        Self {
            dir,
            store,
            id,
            message,
            packet,
        }
    }
    fn sender(&mut self) -> Sender<'_> {
        Sender::new(&mut self.store, market_client::ID.to_bytes())
    }
    fn persist(&mut self) {
        let id = self.id;
        let p = self.packet.clone();
        let m = self.message.clone();
        self.sender().persist(id, &p, &m).unwrap();
    }
    fn reopen(&mut self) {
        let replacement = Store::open(self.dir.join("other")).unwrap();
        drop(std::mem::replace(&mut self.store, replacement));
        self.store = Store::open(self.dir.join("db")).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
struct Fake {
    genesis: [u8; 32],
    height: u64,
    slot: u64,
    snapshot: RefCell<SignatureSnapshot>,
    sends: RefCell<Vec<Vec<u8>>>,
    receipt: Option<[u8; 64]>,
    db: PathBuf,
}
impl Fake {
    fn new(f: &Fixture) -> Self {
        Self {
            genesis: [1; 32],
            height: 20,
            slot: 10,
            snapshot: RefCell::new(SignatureSnapshot {
                context_slot: 10,
                statuses: vec![None],
            }),
            sends: RefCell::new(vec![]),
            receipt: None,
            db: f.dir.join("db"),
        }
    }
}
impl SenderRpc for Fake {
    fn genesis_hash(&self) -> std::result::Result<[u8; 32], RpcError> {
        Ok(self.genesis)
    }
    fn block_height(&self, _: u64) -> std::result::Result<u64, RpcError> {
        Ok(self.height)
    }
    fn slot(&self, _: u64) -> std::result::Result<u64, RpcError> {
        Ok(self.slot)
    }
    fn signature_statuses(
        &self,
        _: &[[u8; 64]],
    ) -> std::result::Result<SignatureSnapshot, RpcError> {
        Ok(self.snapshot.borrow().clone())
    }
    fn send_transaction(&self, p: &[u8], _: u64) -> std::result::Result<[u8; 64], RpcError> {
        let db = rusqlite::Connection::open_with_flags(
            &self.db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let (state,attempted,bytes):(u8,bool,Vec<u8>)=db.query_row("SELECT transport,attempted,signed_bytes FROM outbox WHERE signed_bytes IS NOT NULL",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!((state, attempted), (2, true));
        assert_eq!(bytes, p);
        self.sends.borrow_mut().push(p.to_vec());
        self.receipt.ok_or(RpcError::Io)
    }
}
fn no_accounts(
    _: &mut Store,
    _: &Intent,
    _: u64,
) -> std::result::Result<AccountEvidence, SenderError> {
    Ok(AccountEvidence::Pending)
}
#[test]
fn processed_status_context_does_not_raise_finalized_account_floor() {
    let mut f=Fixture::new();f.persist();
    let mut rpc=Fake::new(&f);rpc.receipt=Some(f.packet.signature);
    rpc.snapshot.borrow_mut().context_slot=50;
    let id=f.id;let message=f.message.clone();
    let mut finalized_accounts=|_:&mut Store,_:&Intent,floor:u64| {
        if floor>10 {return Err(SenderError::Rpc(RpcError::Remote(-32016)));}
        Ok(AccountEvidence::Pending)
    };
    assert_eq!(f.sender().submit(id,&message,&rpc,&mut finalized_accounts).unwrap(),SendOutcome::ReceiptAccepted);
    assert_eq!(rpc.sends.borrow().as_slice(),&[f.packet.bytes.clone()]);
    assert_eq!(f.store.context_floor().unwrap(),10);
    for status in [Some(SignatureStatus{slot:10,confirmations:Some(1),commitment:Some(Commitment::Confirmed),error:None}),None] {
        rpc.snapshot.borrow_mut().statuses=vec![status];
        assert_eq!(f.sender().poll(id,&message,&rpc,&mut finalized_accounts).unwrap(),SendOutcome::Pending);
        assert_eq!(f.store.context_floor().unwrap(),10);
        assert_eq!(f.store.intent(id).unwrap().unwrap().observation_context_slot,10);
    }
    // The original proved bank floor still rejects a regressing status reply.
    rpc.snapshot.borrow_mut().context_slot=9;
    assert!(matches!(f.sender().poll(id,&message,&rpc,&mut finalized_accounts),Err(SenderError::StaleContext)));
}
#[test]
fn submit_cannot_precede_signed_commit_and_unknown_rebroadcasts_identical_bytes() {
    let mut f = Fixture::new();
    f.persist();
    assert_eq!(
        f.store.intent(f.id).unwrap().unwrap().transport,
        TransportState::Signed
    );
    f.reopen();
    let rpc = Fake::new(&f);
    let id = f.id;
    let m = f.message.clone();
    assert!(f.sender().submit(id, &m, &rpc, &mut no_accounts).is_err());
    assert_eq!(
        f.store.intent(id).unwrap().unwrap().transport,
        TransportState::Unknown
    );
    f.reopen();
    assert!(f.sender().submit(id, &m, &rpc, &mut no_accounts).is_err());
    assert_eq!(rpc.sends.borrow().len(), 2);
    assert_eq!(rpc.sends.borrow()[0], rpc.sends.borrow()[1]);
}
#[test]
fn restored_packet_rejects_bad_signature_or_changed_message() {
    let mut f = Fixture::new();
    let mut p = f.packet.clone();
    p.bytes[1] ^= 1;
    let id = f.id;
    let m = f.message.clone();
    assert!(f.sender().persist(id, &p, &m).is_err());
    let mut m2 = m.clone();
    m2.recent_blockhash = Hash::new_from_array([8; 32]);
    let p = f.packet.clone();
    assert!(f.sender().persist(id, &p, &m2).is_err());
    let mut p = p.clone();
    p.signature[0] ^= 1;
    assert!(f.sender().persist(id, &p, &m).is_err());
    let mut p = p.clone();
    p.blockhash = [9; 32];
    assert!(f.sender().persist(id, &p, &m).is_err());
    assert_eq!(
        f.store.intent(id).unwrap().unwrap().transport,
        TransportState::Planned
    );
}
#[test]
fn source_invalid_signed_and_unknown_packets_are_not_rebroadcast() {
    for attempted in [false, true] {
        let mut f = Fixture::new();
        f.persist();
        if attempted {
            f.store.begin_attempt(f.id).unwrap();
        }
        f.store.latch_source_fault(7, 91, [5; 32], None).unwrap();
        let rpc = Fake::new(&f);
        let id = f.id;
        let m = f.message.clone();
        assert!(f.sender().submit(id, &m, &rpc, &mut no_accounts).is_err());
        assert!(rpc.sends.borrow().is_empty());
        let i = f.store.intent(id).unwrap().unwrap();
        assert_eq!(i.attempted, attempted);
        assert_eq!(i.signed, Some(f.packet.clone()));
    }
}
#[test]
fn expired_missing_status_never_resigns_and_late_finalized_is_observed() {
    let mut f = Fixture::new();
    f.persist();
    f.store.begin_attempt(f.id).unwrap();
    let mut rpc = Fake::new(&f);
    rpc.height = 51;
    let id = f.id;
    let m = f.message.clone();
    assert_eq!(
        f.sender().submit(id, &m, &rpc, &mut no_accounts).unwrap(),
        SendOutcome::ExpiredUnresolved
    );
    assert_eq!(
        f.store.intent(id).unwrap().unwrap().transport,
        TransportState::ExpiredUnresolved
    );
    assert!(rpc.sends.borrow().is_empty());
    rpc.snapshot.borrow_mut().statuses = vec![Some(SignatureStatus {
        slot: 10,
        confirmations: None,
        commitment: Some(Commitment::Finalized),
        error: None,
    })];
    assert_eq!(
        f.sender().poll(id, &m, &rpc, &mut no_accounts).unwrap(),
        SendOutcome::FinalizedSuccess
    );
    assert_eq!(
        f.store.intent(id).unwrap().unwrap().signed,
        Some(f.packet.clone())
    );
}
#[test]
fn confirmed_pending_null_and_receipt_are_not_finalized_success() {
    let mut f = Fixture::new();
    f.persist();
    let mut rpc = Fake::new(&f);
    rpc.receipt = Some(f.packet.signature);
    let id = f.id;
    let m = f.message.clone();
    assert_eq!(
        f.sender().submit(id, &m, &rpc, &mut no_accounts).unwrap(),
        SendOutcome::ReceiptAccepted
    );
    assert_eq!(
        f.store.intent(id).unwrap().unwrap().transport,
        TransportState::Unknown
    );
    rpc.snapshot.borrow_mut().statuses = vec![Some(SignatureStatus {
        slot: 10,
        confirmations: Some(1),
        commitment: Some(Commitment::Confirmed),
        error: None,
    })];
    assert_eq!(
        f.sender().poll(id, &m, &rpc, &mut no_accounts).unwrap(),
        SendOutcome::Pending
    );
    rpc.snapshot.borrow_mut().statuses = vec![None];
    assert_eq!(
        f.sender().poll(id, &m, &rpc, &mut no_accounts).unwrap(),
        SendOutcome::Pending
    );
}
#[test]
fn regression_genesis_and_receipt_mismatch_are_refused() {
    let mut f = Fixture::new();
    f.persist();
    let mut rpc = Fake::new(&f);
    let id = f.id;
    let m = f.message.clone();
    rpc.genesis = [9; 32];
    assert!(f.sender().submit(id, &m, &rpc, &mut no_accounts).is_err());
    rpc.genesis = [1; 32];
    rpc.snapshot.borrow_mut().context_slot = 9;
    assert!(f.sender().poll(id, &m, &rpc, &mut no_accounts).is_err());
    rpc.snapshot.borrow_mut().context_slot = 10;
    rpc.receipt = Some([8; 64]);
    assert!(f.sender().submit(id, &m, &rpc, &mut no_accounts).is_err());
    assert_eq!(
        f.store.intent(id).unwrap().unwrap().transport,
        TransportState::Unknown
    );
}
#[test]
fn finalized_accounts_satisfied_is_distinct_and_prevents_resend() {
    let mut f = Fixture::new();
    f.persist();
    f.store.begin_attempt(f.id).unwrap();
    let rpc = Fake::new(&f);
    let id = f.id;
    let m = f.message.clone();
    let mut accounts =
        |_: &mut Store, _: &Intent, _| Ok(AccountEvidence::Satisfied { context_slot: 10 });
    assert_eq!(
        f.sender().submit(id, &m, &rpc, &mut accounts).unwrap(),
        SendOutcome::FinalizedAccountsSatisfied
    );
    let i = f.store.intent(id).unwrap().unwrap();
    assert_eq!(i.transport, TransportState::Unknown);
    assert!(i.finalized_accounts_satisfied);
    assert!(rpc.sends.borrow().is_empty());
}

#[test]
fn never_attempted_expiry_survives_reopen_without_fabricating_attempt() {
    let mut f = Fixture::new();
    f.persist();
    let mut rpc = Fake::new(&f);
    rpc.height = 51;
    let id = f.id;
    let m = f.message.clone();
    assert_eq!(
        f.sender().submit(id, &m, &rpc, &mut no_accounts).unwrap(),
        SendOutcome::ExpiredUnresolved
    );
    let i = f.store.intent(id).unwrap().unwrap();
    assert_eq!(i.transport, TransportState::ExpiredUnresolved);
    assert!(!i.attempted);
    assert_eq!(i.signed, Some(f.packet.clone()));
    f.reopen();
    assert_eq!(f.store.intent(id).unwrap().unwrap(), i);
    assert!(!f
        .store
        .eligible_intents()
        .unwrap()
        .iter()
        .any(|i| i.id == id));
    assert!(f.store.begin_attempt(id).is_err());
    // Even a later height below expiry cannot revive durable custody state.
    rpc.height = 20;
    rpc.snapshot.borrow_mut().statuses = vec![Some(SignatureStatus {
        slot: 10,
        confirmations: Some(1),
        commitment: Some(Commitment::Confirmed),
        error: None,
    })];
    for _ in 0..2 {
        assert_eq!(
            f.sender().submit(id, &m, &rpc, &mut no_accounts).unwrap(),
            SendOutcome::ExpiredUnresolved
        );
    }
    assert_eq!(f.store.intent(id).unwrap().unwrap(), i);
    assert!(rpc.sends.borrow().is_empty());
    rpc.snapshot.borrow_mut().statuses = vec![Some(SignatureStatus {
        slot: 10,
        confirmations: None,
        commitment: Some(Commitment::Finalized),
        error: None,
    })];
    assert_eq!(
        f.sender().poll(id, &m, &rpc, &mut no_accounts).unwrap(),
        SendOutcome::FinalizedSuccess
    );
    f.reopen();
    let finalized = f.store.intent(id).unwrap().unwrap();
    assert_eq!(finalized.transport, TransportState::FinalizedSuccess);
    assert!(!finalized.attempted);
    assert_eq!(finalized.signed, Some(f.packet.clone()));
    assert_eq!(
        f.sender().poll(id, &m, &rpc, &mut no_accounts).unwrap(),
        SendOutcome::FinalizedSuccess
    );
    rpc.snapshot.borrow_mut().statuses = vec![None];
    assert_eq!(
        f.sender().poll(id, &m, &rpc, &mut no_accounts).unwrap(),
        SendOutcome::FinalizedSuccess
    );
    assert_eq!(f.store.intent(id).unwrap().unwrap(), finalized);
    assert!(rpc.sends.borrow().is_empty());
}
#[test]
fn block_height_and_admission_slot_have_distinct_limits() {
    let mut f = Fixture::new();
    f.persist();
    let mut rpc = Fake::new(&f);
    rpc.height = 50;
    rpc.slot = 50;
    rpc.receipt = Some(f.packet.signature);
    let id = f.id;
    let m = f.message.clone();
    assert_eq!(
        f.sender().submit(id, &m, &rpc, &mut no_accounts).unwrap(),
        SendOutcome::ReceiptAccepted
    );
    let mut f = Fixture::new();
    f.persist();
    let mut rpc = Fake::new(&f);
    rpc.height = 20;
    rpc.slot = 61;
    let id = f.id;
    let m = f.message.clone();
    assert!(f.sender().submit(id, &m, &rpc, &mut no_accounts).is_err());
    assert!(rpc.sends.borrow().is_empty());
    assert!(!f.store.intent(id).unwrap().unwrap().attempted);
}
#[test]
fn changed_canonical_source_without_quarantine_still_blocks_sign_and_retry() {
    for signed in [false, true] {
        let mut f = Fixture::new();
        if signed {
            f.persist();
            f.store.begin_attempt(f.id).unwrap();
        }
        use flashpoint_keeper::{events::*, reducer::*};
        let config = ReducerConfig {
            source: 7,
            fixture: 91,
            archive_digest: [17; 32],
            first_seq: 2,
            ttl_ms: 300_000,
        };
        let event = encode_revision(&RevisionV1 {
            version: 1,
            source: 7,
            fixture: 91,
            seq: 5,
            action_id: 105,
            ts: 5000,
            clock: Some(ClockV1 {
                milliseconds: 5000,
                running: Some(true),
            }),
            status_id: Some(2),
            confirmed: None,
            scoring_side: None,
            stats: StatsEvidenceV1::Full { side1: 1, side2: 0 },
            action: ActionV1::Inert(InertKindV1::Comment),
            witness: None,
        })
        .unwrap();
        f.store
            .apply_event(&event, |old| {
                reduce(old, &event, &config).map_err(|e| e.to_string())
            })
            .unwrap();
        let rpc = Fake::new(&f);
        let id = f.id;
        let m = f.message.clone();
        let p = f.packet.clone();
        if signed {
            assert!(f.sender().submit(id, &m, &rpc, &mut no_accounts).is_err());
            assert_eq!(
                f.store.intent(id).unwrap().unwrap().transport,
                TransportState::Unknown
            );
        } else {
            assert!(f.sender().persist(id, &p, &m).is_err());
        }
        assert!(rpc.sends.borrow().is_empty());
    }
}
#[test]
fn packet_floor_and_oversize_are_checked_before_persistence() {
    let mut f = Fixture::new();
    let id = f.id;
    let m = f.message.clone();
    let mut p = f.packet.clone();
    p.context_slot = 9;
    assert!(f.sender().persist(id, &p, &m).is_err());
    let mut p = f.packet.clone();
    p.bytes.resize(1233, 0);
    assert!(f.sender().persist(id, &p, &m).is_err());
    let mut p = f.packet.clone();
    p.bytes.push(0);
    assert!(f.sender().persist(id, &p, &m).is_err());
    assert_eq!(
        f.store.intent(id).unwrap().unwrap().transport,
        TransportState::Planned
    );
}
#[test]
fn quarantine_keeps_attempted_uncertainty_and_prevents_rebroadcast() {
    let mut f = Fixture::new();
    f.persist();
    f.store.begin_attempt(f.id).unwrap();
    let projection = f.store.projection(7, 91).unwrap().unwrap();
    f.store
        .latch_source_fault(
            7,
            91,
            [5; 32],
            Some(&ApplyEffects {
                projection: projection.bytes,
                intents: vec![],
                quarantine: vec![f.id],
            }),
        )
        .unwrap();
    let rpc = Fake::new(&f);
    let id = f.id;
    let m = f.message.clone();
    assert!(f.sender().submit(id, &m, &rpc, &mut no_accounts).is_err());
    let i = f.store.intent(id).unwrap().unwrap();
    assert!(matches!(
        i.eligibility,
        SourceEligibility::Quarantined { .. }
    ));
    assert_eq!(i.transport, TransportState::Unknown);
    assert_eq!(i.signed, Some(f.packet.clone()));
    assert!(rpc.sends.borrow().is_empty());
}
#[test]
fn finalized_account_conflict_stops_and_stale_account_context_is_refused() {
    let mut f = Fixture::new();
    f.persist();
    f.store.begin_attempt(f.id).unwrap();
    let rpc = Fake::new(&f);
    let id = f.id;
    let m = f.message.clone();
    let mut stale =
        |_: &mut Store, _: &Intent, _| Ok(AccountEvidence::Satisfied { context_slot: 9 });
    assert!(f.sender().submit(id, &m, &rpc, &mut stale).is_err());
    let mut conflict =
        |_: &mut Store, _: &Intent, _| Ok(AccountEvidence::Conflict { context_slot: 10 });
    assert_eq!(
        f.sender().submit(id, &m, &rpc, &mut conflict).unwrap(),
        SendOutcome::Conflict
    );
    assert_eq!(
        f.store.intent(id).unwrap().unwrap().transport,
        TransportState::Conflict
    );
    assert!(rpc.sends.borrow().is_empty());
}
#[test]
fn finalized_signature_remains_terminal_when_later_history_is_null() {
    let mut f = Fixture::new();
    f.persist();
    f.store.begin_attempt(f.id).unwrap();
    let rpc = Fake::new(&f);
    let id = f.id;
    let m = f.message.clone();
    rpc.snapshot.borrow_mut().statuses = vec![Some(SignatureStatus {
        slot: 10,
        confirmations: None,
        commitment: Some(Commitment::Finalized),
        error: None,
    })];
    assert_eq!(
        f.sender().poll(id, &m, &rpc, &mut no_accounts).unwrap(),
        SendOutcome::FinalizedSuccess
    );
    rpc.snapshot.borrow_mut().statuses = vec![None];
    assert_eq!(
        f.sender().submit(id, &m, &rpc, &mut no_accounts).unwrap(),
        SendOutcome::FinalizedSuccess
    );
    assert!(rpc.sends.borrow().is_empty());
}
#[test]
fn account_floor_survives_reopen_and_blocks_regressing_status() {
    let mut f = Fixture::new();
    f.persist();
    let rpc = Fake::new(&f);
    let id = f.id;
    let m = f.message.clone();
    let mut accounts =
        |_: &mut Store, _: &Intent, _| Ok(AccountEvidence::Satisfied { context_slot: 20 });
    assert_eq!(
        f.sender().poll(id, &m, &rpc, &mut accounts).unwrap(),
        SendOutcome::FinalizedAccountsSatisfied
    );
    f.reopen();
    assert_eq!(f.store.context_floor().unwrap(), 20);
    assert!(f.sender().poll(id, &m, &rpc, &mut no_accounts).is_err());
    assert!(rpc.sends.borrow().is_empty());
}
#[test]
fn genesis_program_and_status_shape_are_checked_before_send() {
    let mut f = Fixture::new();
    let id = f.id;
    let m = f.message.clone();
    let p = f.packet.clone();
    assert!(Sender::new(&mut f.store, [9; 32])
        .persist(id, &p, &m)
        .is_err());
    f.persist();
    let rpc = Fake::new(&f);
    rpc.snapshot.borrow_mut().statuses = vec![];
    assert!(f.sender().submit(id, &m, &rpc, &mut no_accounts).is_err());
    rpc.snapshot.borrow_mut().statuses = vec![Some(SignatureStatus {
        slot: 11,
        confirmations: Some(1),
        commitment: Some(Commitment::Confirmed),
        error: None,
    })];
    assert!(f.sender().submit(id, &m, &rpc, &mut no_accounts).is_err());
    assert!(rpc.sends.borrow().is_empty());
}

#[test]
fn contradictory_finalized_confirmation_count_is_not_success() {
    let mut f = Fixture::new();
    f.persist();
    f.store.begin_attempt(f.id).unwrap();
    let rpc = Fake::new(&f);
    let id = f.id;
    let m = f.message.clone();
    rpc.snapshot.borrow_mut().statuses = vec![Some(SignatureStatus {
        slot: 10,
        confirmations: Some(1),
        commitment: Some(Commitment::Finalized),
        error: None,
    })];
    assert!(f.sender().poll(id, &m, &rpc, &mut no_accounts).is_err());
    assert_eq!(
        f.store.intent(id).unwrap().unwrap().transport,
        TransportState::Unknown
    );
}
#[test]
fn persisted_finalized_error_is_not_overwritten_by_account_success_or_null() {
    let mut f = Fixture::new();
    f.persist();
    f.store.begin_attempt(f.id).unwrap();
    let id = f.id;
    let m = f.message.clone();
    f.store
        .record_observation(
            id,
            Observation::FinalizedError {
                context_slot: 10,
                error: "TransactionFailure".into(),
            },
        )
        .unwrap();
    let rpc = Fake::new(&f);
    let mut accounts = |_: &mut Store, _: &Intent, _| {
        panic!("terminal error must not be reclassified by accounts")
    };
    assert_eq!(
        f.sender().submit(id, &m, &rpc, &mut accounts).unwrap(),
        SendOutcome::FinalizedError
    );
    assert_eq!(
        f.store.intent(id).unwrap().unwrap().transport,
        TransportState::FinalizedError
    );
    assert!(rpc.sends.borrow().is_empty());
}

mod reconciler_controls {
    //! Synthetic Anchor accounts only: no validator, signing, or provider traffic.
    use anchor_lang::{prelude::Pubkey, AccountSerialize};
    use flashpoint_keeper::{
        planner::{CommandActionV1, CommandBasisV1, CommandV1, MarketStatusV1},
        reconcile::{
            account_keys, command_postcondition, prove_snapshot, ExpectedRoles, ReconcileRequest,
        },
        rpc::{AccountSnapshot, Commitment, RpcAccount},
    };
    use market_client::{
        state::{self, ActiveSlot, Config, Market, Outcome},
        templates::{FullTermsV1, QuestionSpecV1},
    };

    fn account<T: AccountSerialize>(value: &T) -> RpcAccount {
        let mut data = Vec::new();
        value.try_serialize(&mut data).unwrap();
        RpcAccount {
            owner: market_client::ID.to_bytes(),
            data,
            executable: false,
            lamports: 1,
            rent_epoch: 0,
            space: None,
        }
    }
    struct Fixture {
        request: ReconcileRequest,
        config: Config,
        market: Market,
        slot: ActiveSlot,
    }
    impl Fixture {
        fn new() -> Self {
            let terms = FullTermsV1::new(
                7,
                91,
                QuestionSpecV1::equalizer(1, 1).unwrap(),
                8,
                3,
                15,
                [0, 1],
            )
            .unwrap();
            let roles = ExpectedRoles {
                admin: [1; 32],
                creator: [2; 32],
                resolver: [3; 32],
                pauser: [4; 32],
                usdc_mint: [10; 32],
                rent_refund_to: [9; 32],
            };
            let request = ReconcileRequest {
                genesis: [5; 32],
                source: 7,
                fixture: 91,
                original_terms: vec![terms.canonical_bytes().unwrap().to_vec()],
                persisted_floor: 100,
                observed_floor: 102,
                roles,
            };
            let (_, bump) =
                Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID);
            let config = Config {
                version: 1,
                bump,
                admin: Pubkey::new_from_array(roles.admin),
                creator_authority: Pubkey::new_from_array(roles.creator),
                resolver_authority: Pubkey::new_from_array(roles.resolver),
                pauser_authority: Pubkey::new_from_array(roles.pauser),
                usdc_mint: Pubkey::new_from_array(roles.usdc_mint),
                seq: 1,
                ..Config::default()
            };
            let (pda, bump) = Pubkey::find_program_address(
                &[state::seeds::MARKET, &terms.market_id().unwrap()],
                &market_client::ID,
            );
            let (_, vault_bump) = Pubkey::find_program_address(
                &[state::seeds::VAULT, pda.as_ref()],
                &market_client::ID,
            );
            let market = Market {
                version: 1,
                bump,
                vault_bump,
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
                source_id: 7,
                fixture_id: 91,
                template_id: terms.template_id,
                template_version: terms.template_version,
                question_key: terms.question_key().unwrap(),
                birth_ref: terms.birth_ref,
                terms_hash: terms.terms_hash().unwrap(),
                admission_deadline_slot: 150,
                ..Market::default()
            };
            let slot = ActiveSlot {
                version: 1,
                bump: terms.active_slot_pda().unwrap().1,
                market: pda,
                rent_refund_to: Pubkey::new_from_array(roles.rent_refund_to),
                ..ActiveSlot::default()
            };
            Self {
                request,
                config,
                market,
                slot,
            }
        }
        fn snapshot(&self) -> AccountSnapshot {
            AccountSnapshot {
                context_slot: 102,
                accounts: vec![
                    Some(account(&self.config)),
                    Some(account(&self.market)),
                    Some(account(&self.slot)),
                ],
            }
        }
        fn proof(&self) -> flashpoint_keeper::planner::ChainSnapshotV1 {
            prove_snapshot(&self.request, Commitment::Finalized, self.snapshot()).unwrap()
        }
        fn command(&self, action: CommandActionV1) -> CommandV1 {
            CommandV1 {
                version: 1,
                basis: CommandBasisV1 {
                    genesis: self.request.genesis,
                    program: market_client::ID.to_bytes(),
                    source: 7,
                    fixture: 91,
                    seq: 3,
                    projection_digest: [6; 32],
                    context_slot: 102,
                },
                original_terms: self.request.original_terms[0].clone(),
                expected: Some(self.proof().facts[0].market.clone().unwrap()),
                action,
            }
        }
    }
    #[test]
    fn config_mint_must_match_original_public_context() {
        let mut f = Fixture::new();
        f.proof();
        f.config.usdc_mint = Pubkey::new_from_array([11; 32]);
        assert!(prove_snapshot(&f.request, Commitment::Finalized, f.snapshot()).is_err());
    }
    #[test]
    fn active_slot_refund_must_match_original_public_context() {
        let mut f = Fixture::new();
        // The creator/payer and original rent recipient are distinct public keys.
        assert_ne!(f.slot.rent_refund_to.to_bytes(), f.request.roles.creator);
        f.proof();
        f.slot.rent_refund_to = Pubkey::new_from_array(f.request.roles.creator);
        assert!(prove_snapshot(&f.request, Commitment::Finalized, f.snapshot()).is_err());
    }
    #[test]
    fn finalized_snapshot_and_monotonic_context_are_required() {
        let f = Fixture::new();
        let p = f.proof();
        assert_eq!(p.context_slot, 102);
        assert_eq!(p.facts[0].active_slot, Some(f.slot.market.to_bytes()));
        for slot in [99, 100, 101] {
            let mut s = f.snapshot();
            s.context_slot = slot;
            assert!(prove_snapshot(&f.request, Commitment::Finalized, s).is_err());
        }
        assert!(prove_snapshot(&f.request, Commitment::Confirmed, f.snapshot()).is_err());
    }
    #[test]
    fn missing_or_mixed_snapshot_is_rejected() {
        let f = Fixture::new();
        for index in [0, 1, 2] {
            let mut s = f.snapshot();
            s.accounts[index] = None;
            assert!(prove_snapshot(&f.request, Commitment::Finalized, s).is_err());
        }
        let mut s = f.snapshot();
        s.accounts.pop();
        assert!(prove_snapshot(&f.request, Commitment::Finalized, s).is_err());
        let mut s = f.snapshot();
        s.accounts.push(None);
        assert!(prove_snapshot(&f.request, Commitment::Finalized, s).is_err());
        let mut s = f.snapshot();
        s.accounts[1] = None;
        s.accounts[2] = None;
        assert!(prove_snapshot(&f.request, Commitment::Finalized, s)
            .unwrap()
            .facts[0]
            .market
            .is_none());
    }
    #[test]
    fn owner_discriminator_and_exact_length_are_required() {
        let f = Fixture::new();
        for index in 0..3 {
            for kind in 0..5 {
                let mut s = f.snapshot();
                let a = s.accounts[index].as_mut().unwrap();
                match kind {
                    0 => a.owner = [8; 32],
                    1 => a.data[0] ^= 1,
                    2 => {
                        a.data.pop();
                    }
                    3 => a.data.push(0),
                    _ => a.executable = true,
                };
                assert!(
                    prove_snapshot(&f.request, Commitment::Finalized, s).is_err(),
                    "index={index} kind={kind}"
                );
            }
        }
    }
    #[test]
    fn account_reconciliation_checks_full_identity() {
        for kind in 0..12 {
            let mut f = Fixture::new();
            match kind {
                0 => f.market.version = 2,
                1 => f.market.bump ^= 1,
                2 => f.market.market_id[0] ^= 1,
                3 => f.market.fixture_id += 1,
                4 => f.market.terms_hash[0] ^= 1,
                5 => f.market.question_key[0] ^= 1,
                6 => f.market.birth_ref[0] ^= 1,
                7 => f.market.k = 3,
                8 => f.market._reserved[0] = 2,
                9 => f.market.vault_bump ^= 1,
                10 => f.market.template_version += 1,
                _ => f.market.alpha_q64 = 0,
            };
            assert!(
                prove_snapshot(&f.request, Commitment::Finalized, f.snapshot()).is_err(),
                "kind={kind}"
            );
        }
    }
    #[test]
    fn config_roles_and_slot_pda_are_checked() {
        for kind in 0..9 {
            let mut f = Fixture::new();
            match kind {
                0 => f.config.admin = Pubkey::default(),
                1 => f.config.creator_authority = Pubkey::default(),
                2 => f.config.resolver_authority = Pubkey::default(),
                3 => f.config.pauser_authority = Pubkey::default(),
                4 => f.config.version = 0,
                5 => f.config.bump ^= 1,
                6 => f.slot.bump ^= 1,
                7 => f.slot.market = Pubkey::default(),
                _ => f.slot._reserved[0] = 1,
            };
            assert!(
                prove_snapshot(&f.request, Commitment::Finalized, f.snapshot()).is_err(),
                "kind={kind}"
            );
        }
    }
    #[test]
    fn original_terms_coverage_is_canonical_and_bounded() {
        let mut f = Fixture::new();
        assert_eq!(account_keys(&f.request).unwrap().len(), 3);
        f.request
            .original_terms
            .push(f.request.original_terms[0].clone());
        assert!(account_keys(&f.request).is_err());
        let mut f = Fixture::new();
        f.request.original_terms[0].push(0);
        assert!(account_keys(&f.request).is_err());
        let mut f = Fixture::new();
        f.request.fixture += 1;
        assert!(account_keys(&f.request).is_err());
        let mut f = Fixture::new();
        f.request.original_terms = (1..51)
            .map(|id| {
                FullTermsV1::new(
                    7,
                    91,
                    QuestionSpecV1::equalizer(1, 1).unwrap(),
                    id,
                    id,
                    15,
                    [0, 1],
                )
                .unwrap()
                .canonical_bytes()
                .unwrap()
                .to_vec()
            })
            .collect();
        assert!(account_keys(&f.request).is_err());
    }
    #[test]
    fn terminal_market_with_closed_active_slot_is_valid() {
        let mut f = Fixture::new();
        f.market.status = state::status::RESOLVED;
        f.market.lifecycle_seq = 2;
        f.market.event_seq = 3;
        f.market.outcomes[0].s = 5;
        f.market.s_winner = 5;
        f.market.resolution_ref = [12; 32];
        let mut s = f.snapshot();
        s.accounts[2] = None;
        let p = prove_snapshot(&f.request, Commitment::Finalized, s).unwrap();
        assert_eq!(
            p.facts[0].market.as_ref().unwrap().status,
            MarketStatusV1::Resolved
        );
        assert!(prove_snapshot(&f.request, Commitment::Finalized, f.snapshot()).is_err());
    }
    #[test]
    fn wrong_terminal_or_paid_counters_is_not_proof() {
        for kind in 0..7 {
            let mut f = Fixture::new();
            f.market.status = state::status::RESOLVED;
            f.market.lifecycle_seq = 2;
            f.market.event_seq = 3;
            f.market.outcomes[0].s = 5;
            f.market.s_winner = 5;
            f.market.resolution_ref = [12; 32];
            match kind {
                0 => f.market.winning_outcome = 2,
                1 => f.market.s_winner = 6,
                2 => f.market.void_reason = 2,
                3 => f.market.paid_winnings = 1,
                4 => f.market.paid_cashback = 1,
                5 => f.market.paid_refunds = 1,
                _ => f.market.event_seq = 1,
            };
            let mut s = f.snapshot();
            s.accounts[2] = None;
            assert!(
                prove_snapshot(&f.request, Commitment::Finalized, s).is_err(),
                "kind={kind}"
            );
        }
    }
    #[test]
    fn applied_extend_is_not_sent_again() {
        let mut f = Fixture::new();
        f.market.admission_deadline_slot = 100;
        let c = f.command(CommandActionV1::ExtendThenResume {
            admission_deadline_slot: 200,
        });
        f.market.status = state::status::OPEN;
        f.market.admission_deadline_slot = 200;
        f.market.epoch = 1;
        f.market.lifecycle_seq = 2;
        f.market.event_seq = 4;
        assert!(command_postcondition(&c, &f.proof()).unwrap());
        f.market.lifecycle_seq = 1;
        assert!(!command_postcondition(&c, &f.proof()).unwrap());
    }
    #[test]
    fn terminal_winner_reference_and_void_reason_use_owner_postcondition() {
        let mut f = Fixture::new();
        f.market.outcomes[0].s = 5;
        let c = f.command(CommandActionV1::Resolve {
            index: 0,
            resolution_ref: [12; 32],
        });
        f.market.status = state::status::RESOLVED;
        f.market.lifecycle_seq = 2;
        f.market.event_seq = 3;
        f.market.s_winner = 5;
        f.market.resolution_ref = [12; 32];
        let proof = |f: &Fixture| {
            let mut s = f.snapshot();
            s.accounts[2] = None;
            prove_snapshot(&f.request, Commitment::Finalized, s).unwrap()
        };
        assert!(command_postcondition(&c, &proof(&f)).unwrap());
        f.market.resolution_ref = [13; 32];
        assert!(!command_postcondition(&c, &proof(&f)).unwrap());
        let mut f = Fixture::new();
        let c = f.command(CommandActionV1::Void {
            reason: flashpoint_keeper::planner::VoidReasonV1::FalsePremise,
            resolution_ref: [12; 32],
        });
        f.market.status = state::status::VOID;
        f.market.lifecycle_seq = 2;
        f.market.event_seq = 3;
        f.market.void_reason = 2;
        f.market.resolution_ref = [12; 32];
        assert!(command_postcondition(&c, &proof(&f)).unwrap());
        f.market.void_reason = 3;
        assert!(!command_postcondition(&c, &proof(&f)).unwrap());
    }
    #[test]
    fn command_proof_cannot_cross_chain_source_or_context() {
        let f = Fixture::new();
        let c = f.command(CommandActionV1::ExtendThenResume {
            admission_deadline_slot: 200,
        });
        for kind in 0..5 {
            let mut p = f.proof();
            match kind {
                0 => p.genesis = [8; 32],
                1 => p.program = [8; 32],
                2 => p.fixture += 1,
                3 => p.context_slot = 101,
                _ => p.facts.clear(),
            };
            assert!(command_postcondition(&c, &p).is_err(), "kind={kind}");
        }
    }
    #[test]
    fn inactive_outcomes_and_closed_bounds_are_checked() {
        for kind in 0..9 {
            let mut f = Fixture::new();
            match kind {
                0 => f.market.outcomes[2].r = 1,
                1 => f.market.outcomes[2].s = 1,
                2 => f.market.outcomes[2].p = 0,
                3 => f.market.event_seq = 0,
                4 => f.market.total_gross = 1,
                5 => f.market.referral_swept = 1,
                6 => f.market.treasury_withdrawn = 1,
                7 => f.config._reserved[0] = 1,
                _ => f.config.seq = 0,
            };
            assert!(
                prove_snapshot(&f.request, Commitment::Finalized, f.snapshot()).is_err(),
                "kind={kind}"
            );
        }
    }
}

fn observed_feedback(
    store: &Store,
    context_slot: u64,
    open: bool,
) -> (
    FinalizedFeedback,
    flashpoint_keeper::reducer::ReducerConfig,
    NormalizedRevision,
) {
    use flashpoint_keeper::planner::{MarketStatusV1, ObservedMarketV1, VoidReasonV1};
    let projection = store.projection(7, 91).unwrap().unwrap();
    let config = flashpoint_keeper::reducer::ReducerConfig {
        source: 7,
        fixture: 91,
        archive_digest: [17; 32],
        first_seq: 2,
        ttl_ms: 300_000,
    };
    let state = flashpoint_keeper::reducer::decode_projection(&projection, &config).unwrap();
    let mut facts = state
        .markets
        .iter()
        .map(|m| {
            let terms = market_client::templates::FullTermsV1::decode(&m.original_terms).unwrap();
            let identity = MarketIdentityV1::from_terms(&terms).unwrap();
            let market = ObservedMarketV1 {
                account_version: 1,
                status: if open {
                    MarketStatusV1::Open
                } else {
                    MarketStatusV1::Paused
                },
                epoch: 0,
                lifecycle_seq: 0,
                event_seq: 1,
                admission_deadline_slot: 1_000,
                winning_outcome: 0,
                void_reason: VoidReasonV1::None,
                resolution_ref: [0; 32],
                winning_shares: 0,
                outcome_shares: vec![0; terms.k as usize],
                paid_winnings: 0,
                paid_cashback: 0,
                paid_refunds: 0,
            };
            let key = anchor_lang::prelude::Pubkey::find_program_address(
                &[b"market", &identity.market_id],
                &market_client::ID,
            )
            .0
            .to_bytes();
            MarketFactV1 {
                identity,
                market: Some(market),
                active_slot: Some(key),
            }
        })
        .collect::<Vec<_>>();
    facts.sort_by_key(|f| f.identity.market_id);
    let snapshot = ChainSnapshotV1 {
        version: 1,
        genesis: [1; 32],
        program: market_client::ID.to_bytes(),
        source: 7,
        fixture: 91,
        context_slot,
        facts,
    };
    let bytes = planner::encode_snapshot(&snapshot).unwrap();
    let feedback = FinalizedFeedback {
        genesis: [1; 32],
        program: market_client::ID.to_bytes(),
        source_anchor: SourceAnchor {
            cursor: projection.cursor,
            projection_digest: projection.digest,
        },
        context_slot,
        snapshot_digest: digest_bytes(&bytes),
        snapshot: bytes,
    };
    let anchor = store.revisions(7, 91).unwrap().pop().unwrap();
    (feedback, config, anchor)
}
fn commit_feedback(
    store: &mut Store,
    f: &(
        FinalizedFeedback,
        flashpoint_keeper::reducer::ReducerConfig,
        NormalizedRevision,
    ),
) {
    store
        .apply_chain_feedback(&f.0, |ctx| {
            planner::plan_feedback(
                ctx,
                &f.0,
                &f.1,
                &f.2,
                PlannerPolicy {
                    admission_window_slots: 50,
                },
            )
            .map_err(|e| e.to_string())
        })
        .unwrap();
}
#[test]
fn newly_observed_cas_is_applied_before_any_old_packet_submission() {
    let mut f = Fixture::new();
    f.persist();
    let id = f.id;
    let message = f.message.clone();
    let packet = f.packet.clone();
    let feedback = observed_feedback(&f.store, 11, true);
    let snapshot = planner::decode_snapshot(&feedback.0.snapshot).unwrap();
    let mut rpc = Fake::new(&f);
    rpc.slot = 11;
    rpc.snapshot.borrow_mut().context_slot = 11;
    let mut accounts = |store: &mut Store, intent: &Intent, _floor: u64| {
        let command = planner::decode_command(&intent.command).unwrap();
        assert!(!flashpoint_keeper::reconcile::command_postcondition(&command, &snapshot).unwrap());
        commit_feedback(store, &feedback);
        Ok(AccountEvidence::Pending)
    };
    assert!(f
        .sender()
        .submit(id, &message, &rpc, &mut accounts)
        .is_err());
    assert!(
        rpc.sends.borrow().is_empty(),
        "known changed CAS must not physically submit old bytes"
    );
    assert_eq!(f.store.intent(id).unwrap().unwrap().signed, Some(packet));
}
#[test]
fn signed_pause_remains_actionable_after_source_advances_with_same_open_cas() {
    let mut f = Fixture::new();
    let initial = observed_feedback(&f.store, 11, true);
    use flashpoint_keeper::events::*;
    let mut disconnected = decode_normalized(&initial.2).unwrap();
    disconnected.seq += 1;
    disconnected.action_id += 1;
    disconnected.ts += 1_000;
    disconnected.action = ActionV1::Disconnected;
    disconnected.scoring_side = None;
    disconnected.confirmed = None;
    let event = encode_revision(&disconnected).unwrap();
    f.store
        .apply_event(&event, |old| {
            flashpoint_keeper::reducer::reduce(old, &event, &initial.1).map_err(|e| e.to_string())
        })
        .unwrap();
    let feedback = observed_feedback(&f.store, 11, true);
    commit_feedback(&mut f.store, &feedback);
    let pause = f
        .store
        .eligible_intents()
        .unwrap()
        .into_iter()
        .find(|i| {
            matches!(
                planner::decode_command(&i.command).unwrap().action,
                planner::CommandActionV1::Pause
            )
        })
        .unwrap();
    f.id = pause.id;
    f.packet.context_slot = 11;
    f.persist();
    let packet = f.packet.clone();
    let mut revision = decode_normalized(&feedback.2).unwrap();
    revision.seq += 1;
    revision.action_id += 1;
    revision.ts += 1_000;
    revision.action = ActionV1::Disconnected;
    revision.scoring_side = None;
    revision.confirmed = None;
    let event = encode_revision(&revision).unwrap();
    f.store
        .apply_event(&event, |old| {
            flashpoint_keeper::reducer::reduce(old, &event, &feedback.1).map_err(|e| e.to_string())
        })
        .unwrap();
    let newer = observed_feedback(&f.store, 12, true);
    commit_feedback(&mut f.store, &newer);
    let mut rpc = Fake::new(&f);
    rpc.slot = 12;
    rpc.snapshot.borrow_mut().context_slot = 12;
    rpc.receipt = Some(packet.signature);
    let id = f.id;
    let message = f.message.clone();
    assert_eq!(
        f.sender()
            .submit(id, &message, &rpc, &mut no_accounts)
            .unwrap(),
        SendOutcome::ReceiptAccepted
    );
    assert_eq!(rpc.sends.borrow().as_slice(), [packet.bytes.clone()]);
    assert_eq!(f.store.intent(id).unwrap().unwrap().signed, Some(packet));
}

#[test]
fn protected_last_attempt_refusal_never_calls_physical_send_or_unknown_commit() {
    let mut f = Fixture::new();
    f.persist();
    let rpc = Fake::new(&f);
    let id = f.id;
    let message = f.message.clone();
    let mut calls = 0;
    let mut last = |_: &mut Store, _, slot, height| {
        calls += 1;
        assert_eq!((slot, height), (10, 20));
        Err(SenderError::Ineligible)
    };
    assert!(f
        .sender()
        .submit_with_last_attempt(id, &message, &rpc, &mut no_accounts, &mut last)
        .is_err());
    assert_eq!(calls, 1);
    assert!(rpc.sends.borrow().is_empty());
    let intent = f.store.intent(id).unwrap().unwrap();
    assert_eq!(intent.transport, TransportState::Signed);
    assert!(!intent.attempted);
}

#[test]
fn explicit_postpoll_accounts_reconcile_finalized_signature_without_rewriting_error() {
    let mut f = Fixture::new();
    f.persist();
    let id = f.id;
    let message = f.message.clone();
    f.store.begin_attempt(id).unwrap();
    let rpc = Fake::new(&f);
    rpc.snapshot.borrow_mut().statuses = vec![Some(SignatureStatus {
        slot: 10,
        confirmations: None,
        commitment: Some(Commitment::Finalized),
        error: None,
    })];
    assert_eq!(
        f.sender()
            .poll(id, &message, &rpc, &mut no_accounts)
            .unwrap(),
        SendOutcome::FinalizedSuccess
    );
    assert!(
        !f.store
            .intent(id)
            .unwrap()
            .unwrap()
            .finalized_accounts_satisfied
    );
    let mut calls = 0;
    let mut accounts = |_: &mut Store, _: &Intent, floor| {
        calls += 1;
        Ok(AccountEvidence::Satisfied {
            context_slot: floor,
        })
    };
    assert_eq!(
        f.sender().reconcile_after_poll(id, &mut accounts).unwrap(),
        AccountEvidence::Satisfied { context_slot: 10 }
    );
    assert_eq!(calls, 1);
    assert!(
        f.store
            .intent(id)
            .unwrap()
            .unwrap()
            .finalized_accounts_satisfied
    );
    assert_eq!(
        f.store.intent(id).unwrap().unwrap().transport,
        TransportState::FinalizedSuccess
    );
    let mut f = Fixture::new();
    f.persist();
    let id = f.id;
    f.store.begin_attempt(id).unwrap();
    f.store
        .record_observation(
            id,
            Observation::FinalizedError {
                context_slot: 10,
                error: "native instruction failure".into(),
            },
        )
        .unwrap();
    let mut accounts = |_: &mut Store, _: &Intent, floor| {
        Ok(AccountEvidence::Satisfied {
            context_slot: floor,
        })
    };
    f.sender().reconcile_after_poll(id, &mut accounts).unwrap();
    assert_eq!(
        f.store.intent(id).unwrap().unwrap().transport,
        TransportState::FinalizedError
    );
}
