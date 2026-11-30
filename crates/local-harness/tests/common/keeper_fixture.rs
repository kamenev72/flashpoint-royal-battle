//! Reusable test-only causal keeper -> real LiteSVM/SBF fixture.
//! All authorities are generated in RAM. Only ProgramData authority is seeded.
#![allow(dead_code)]
use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use flashpoint_keeper::{
    events::{
        self, ActionV1, ClockV1, EndActionV1, LocalFinalityWitnessV1, RevisionV1, StatsEvidenceV1,
    },
    planner::{self, ChainSnapshotV1, PlannerPolicy},
    reconcile::{self, ExpectedRoles, ReconcileRequest},
    reducer::{self, DesiredSourceV1, ReducerConfig},
    rpc::{AccountSnapshot, Commitment, RpcAccount},
    sender::{command_message, PublicContext},
    store::{
        digest_bytes, FinalizedFeedback, NormalizedRevision, Observation, SignedSubmission,
        SourceAnchor, Store,
    },
};
use flashpoint_market::{
    accounts, instruction,
    instructions::config::InitAuthorities,
    state::{self, Market, Position, ReferralAccrual, ReferrerLedger},
    ID,
};
use litesvm::{
    types::{FailedTransactionMetadata, TransactionMetadata},
    LiteSVM,
};
use local_harness::{
    build_legacy_transaction,
    program_fixture::{
        keeper_artifact_identity, load_market, set_upgrade_authority, KeeperArtifactIdentity,
    },
    send_legacy_transaction,
    token_fixture::{self, TOKEN},
    RoleKeys,
};
use market_client::{templates::FullTermsV1, transaction::restore_legacy_transaction};
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::Pubkey;
use solana_signer::Signer;
use solana_transaction::Transaction;
use solana_transaction_error::TransactionError;
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

// A corpus caller must never dump SBF event logs or raw source identities on
// failure. Preserve fixed categories; synthetic tests inspect typed errors only.
trait FixtureValue<T> {
    fn fixture_ok(self, category: &str) -> T;
}
impl<T, E> FixtureValue<T> for Result<T, E> {
    fn fixture_ok(self, category: &str) -> T {
        match self {
            Ok(value) => value,
            Err(_) => panic!("{category}"),
        }
    }
}
impl<T> FixtureValue<T> for Option<T> {
    fn fixture_ok(self, category: &str) -> T {
        match self {
            Some(value) => value,
            None => panic!("{category}"),
        }
    }
}
fn failed<T>(result: Result<T, FailedTransactionMetadata>) -> FailedTransactionMetadata {
    match result {
        Err(failure) => failure,
        Ok(_) => panic!("SBF negative control unexpectedly succeeded"),
    }
}

const GROSS: u64 = 100_001;
const INITIAL: u64 = 1_000_000_000;
const GENESIS: [u8; 32] = [17; 32];
static STORE_NONCE: AtomicU64 = AtomicU64::new(0);
struct TemporaryStoreDirectory(PathBuf);
impl TemporaryStoreDirectory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "fp002-sbf-store-{}-{}",
            std::process::id(),
            STORE_NONCE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).fixture_ok("synthetic Store directory unavailable");
        Self(path)
    }
}
impl Drop for TemporaryStoreDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default, Debug)]
pub struct Counters {
    pub commands: u64,
    pub buys: u64,
    pub paid_winnings: u64,
    pub paid_cashback: u64,
    pub paid_refunds: u64,
    pub referral_swept: u64,
    pub repeat_rejections: u64,
}
struct Wallet {
    signer: Keypair,
    token: Pubkey,
}

pub struct KeeperFixture {
    pub svm: LiteSVM,
    pub store: Store,
    pub config: ReducerConfig,
    pub counters: Counters,
    pub snapshots: Vec<ChainSnapshotV1>,
    artifact_identity: KeeperArtifactIdentity,
    roles: RoleKeys,
    mint: Pubkey,
    config_key: Pubkey,
    referral_vault: Pubkey,
    ledger: Pubkey,
    wallets: Vec<Wallet>,
    funded: BTreeSet<[u8; 32]>,
    settled: BTreeSet<[u8; 32]>,
    slot: u64,
    nonce: u64,
    seq: u64,
    // This harness has only synchronous finalized effects. Every source row is
    // committed, while unchanged decisions need no redundant chain observation.
    last_driven: Option<(bool, u8, Vec<reducer::DesiredMarketV1>)>,
    // Declared after Store so the connection/lease drops before its own files.
    temporary_store: TemporaryStoreDirectory,
}
fn pda(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &ID).0
}
fn event_authority() -> Pubkey {
    pda(&[b"__event_authority"])
}
fn ix(accounts: Vec<solana_instruction::AccountMeta>, data: Vec<u8>) -> Instruction {
    Instruction {
        program_id: ID,
        accounts,
        data,
    }
}
fn assert_custom(failure: FailedTransactionMetadata, expected: flashpoint_market::MarketError) {
    let code: u32 = expected.into();
    assert!(
        matches!(failure.err, TransactionError::InstructionError(_, InstructionError::Custom(actual)) if actual == code),
        "SBF control returned unexpected InstructionError"
    );
}

impl KeeperFixture {
    pub fn artifact_identity(&self) -> &KeeperArtifactIdentity {
        &self.artifact_identity
    }

    pub fn synthetic() -> Self {
        Self::new(ReducerConfig {
            source: 7,
            fixture: 10,
            archive_digest: [3; 32],
            first_seq: 2,
            ttl_ms: 300_000,
        })
    }
    pub fn new(config: ReducerConfig) -> Self {
        let (mut svm, elf) = load_market();
        let artifact_identity =
            keeper_artifact_identity(&elf).fixture_ok("dispatch SBF artifact refused");
        let roles = RoleKeys::new();
        for key in [
            &roles.payer,
            &roles.admin,
            &roles.creator,
            &roles.resolver,
            &roles.pauser,
            &roles.random,
        ] {
            svm.airdrop(&key.pubkey(), 10_000_000_000)
                .fixture_ok("fixture operation refused");
        }
        let first = Keypair::new();
        svm.airdrop(&first.pubkey(), 10_000_000_000)
            .fixture_ok("fixture operation refused");
        let tokens = token_fixture::create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &first,
            Some(&roles.payer.pubkey()),
            &roles.admin.pubkey(),
            INITIAL,
        );
        let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
        let temporary_store = TemporaryStoreDirectory::new();
        let mut store = Store::open(temporary_store.0.join("keeper.sqlite3"))
            .fixture_ok("fixture operation refused");
        store
            .bind_chain(GENESIS, ID.to_bytes())
            .fixture_ok("fixture operation refused");
        let mut f = Self {
            svm,
            store,
            seq: config.first_seq - 1,
            config,
            counters: Counters::default(),
            snapshots: Vec::new(),
            artifact_identity,
            roles,
            mint: tokens.mint,
            config_key: pda(&[state::seeds::CONFIG]),
            referral_vault: pda(&[state::seeds::REFERRAL_VAULT]),
            ledger: Pubkey::default(),
            wallets: vec![Wallet {
                signer: first,
                token: tokens.source,
            }],
            funded: BTreeSet::new(),
            settled: BTreeSet::new(),
            slot: 1,
            nonce: 0,
            last_driven: None,
            temporary_store,
        };
        let init = ix(
            accounts::InitConfig {
                config: f.config_key,
                referral_vault: f.referral_vault,
                payer: f.roles.payer.pubkey(),
                upgrade_authority: f.roles.admin.pubkey(),
                program_data,
                usdc_mint: f.mint,
                treasury_destination: tokens.destination,
                token_program: TOKEN,
                system_program: Pubkey::default(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            instruction::InitConfig {
                authorities: InitAuthorities {
                    admin: f.roles.admin.pubkey(),
                    creator_authority: f.roles.creator.pubkey(),
                    resolver_authority: f.roles.resolver.pubkey(),
                    pauser_authority: f.roles.pauser.pubkey(),
                },
            }
            .data(),
        );
        let admin = f.roles.admin.insecure_clone();
        f.send(&admin, &[init])
            .fixture_ok("fixture operation refused");
        for _ in 1..3 {
            let signer = Keypair::new();
            f.svm
                .airdrop(&signer.pubkey(), 10_000_000_000)
                .fixture_ok("fixture operation refused");
            let token = f.create_token_account(signer.pubkey());
            let payer = f.roles.payer.insecure_clone();
            let mint = token_fixture::mint_to_ix(&f.mint, &token, &payer.pubkey(), INITIAL);
            f.send(&payer, &[mint])
                .fixture_ok("fixture operation refused");
            f.wallets.push(Wallet { signer, token });
        }
        f.ledger = pda(&[
            state::seeds::REFERRER_LEDGER,
            f.roles.random.pubkey().as_ref(),
        ]);
        let open = ix(
            accounts::OpenReferrerLedger {
                payer: f.roles.payer.pubkey(),
                referrer: f.roles.random.pubkey(),
                referrer_ledger: f.ledger,
                system_program: Pubkey::default(),
            }
            .to_account_metas(None),
            instruction::OpenReferrerLedger {}.data(),
        );
        let payer = f.roles.payer.insecure_clone();
        f.send(&payer, &[open])
            .fixture_ok("fixture operation refused");
        f
    }
    fn advance_slot(&mut self) {
        self.slot += 1;
        self.svm.warp_to_slot(self.slot);
        self.svm.expire_blockhash();
    }
    fn send(
        &mut self,
        signer: &Keypair,
        instructions: &[Instruction],
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        self.advance_slot();
        self.nonce += 1;
        let signers = if signer.pubkey() == self.roles.payer.pubkey() {
            vec![]
        } else {
            vec![signer]
        };
        let packet = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &signers,
            instructions,
            1_400_000,
            self.nonce,
        )
        .fixture_ok("fixture operation refused");
        send_legacy_transaction(&mut self.svm, packet)
    }
    fn create_token_account(&mut self, owner: Pubkey) -> Pubkey {
        let key = Keypair::new();
        let create = token_fixture::create_account_with_rent_ix(
            &self.roles.payer.pubkey(),
            &key.pubkey(),
            165,
            3_000_000,
        );
        let init = token_fixture::init_account3_ix(&key.pubkey(), &self.mint, &owner);
        self.send(&key, &[create, init])
            .fixture_ok("fixture operation refused");
        key.pubkey()
    }
    pub fn source(&self) -> DesiredSourceV1 {
        let p = self
            .store
            .projection(self.config.source, self.config.fixture)
            .fixture_ok("fixture operation refused")
            .fixture_ok("fixture operation refused");
        reducer::decode_projection(&p, &self.config).fixture_ok("fixture operation refused")
    }
    pub fn terminal_incident_seen(&self) -> bool {
        let Some(overlay) = self
            .store
            .runtime_overlay(self.config.source, self.config.fixture)
            .fixture_ok("incident overlay refused")
        else {
            return false;
        };
        !planner::decode_overlay(&overlay.bytes)
            .fixture_ok("incident overlay refused")
            .incidents
            .is_empty()
    }
    pub fn ingest(&mut self, event: NormalizedRevision) {
        assert!(
            (event.key.source, event.key.fixture) == (self.config.source, self.config.fixture),
            "foreign normalized revision"
        );
        let config = self.config.clone();
        self.store
            .apply_event(&event, |previous| {
                reducer::reduce(previous, &event, &config).map_err(|e| e.to_string())
            })
            .fixture_ok("fixture operation refused");
        self.seq = event.key.seq;
        if self.last_driven.as_ref() != Some(&self.decision()) {
            self.drive_until_quiescent();
        }
    }
    fn decision(&self) -> (bool, u8, Vec<reducer::DesiredMarketV1>) {
        let source = self.source();
        (source.healthy(), source.phase, source.markets)
    }
    fn revision(&mut self, id: u64, action: ActionV1) -> RevisionV1 {
        self.seq += 1;
        RevisionV1 {
            version: 1,
            source: self.config.source,
            fixture: self.config.fixture,
            seq: self.seq,
            action_id: id,
            ts: self.seq * 1000,
            clock: Some(ClockV1 {
                milliseconds: self.seq * 1000,
                running: Some(true),
            }),
            status_id: Some(2),
            confirmed: Some(true),
            scoring_side: None,
            stats: StatsEvidenceV1::Absent,
            action,
            witness: None,
        }
    }
    fn push(&mut self, event: RevisionV1) {
        self.ingest(events::encode_revision(&event).fixture_ok("fixture operation refused"));
    }
    pub fn boot(&mut self) {
        let mut connected = self.revision(1, ActionV1::Connected);
        connected.status_id = Some(1);
        connected
            .clock
            .as_mut()
            .fixture_ok("fixture operation refused")
            .milliseconds = 0;
        self.push(connected);
        let status = self.revision(2, ActionV1::Status);
        self.push(status);
    }
    pub fn goal(&mut self, id: u64, side: u8) {
        let mut goal = self.revision(id, ActionV1::Goal);
        goal.scoring_side = Some(side);
        self.push(goal);
    }
    pub fn discard(&mut self, id: u64) {
        let event = self.revision(id, ActionV1::Discard);
        self.push(event);
    }
    pub fn var(&mut self) {
        let event = self.revision(30, ActionV1::Var);
        self.push(event);
    }
    pub fn var_end(&mut self) {
        let event = self.revision(30, ActionV1::VarEnd);
        self.push(event);
    }
    pub fn suspend_reliability(&mut self, reliable: Option<bool>) {
        let event = self.revision(31, ActionV1::Suspend { reliable });
        self.push(event);
    }
    pub fn end_period(&mut self, attach: bool) {
        let mut end = self.revision(501, ActionV1::HalfTimeFinalised);
        let state = self.source();
        let score = state.corrected_score();
        end.stats = StatsEvidenceV1::Full {
            side1: score[0],
            side2: score[1],
        };
        if attach {
            end.witness = Some(LocalFinalityWitnessV1 {
                version: 1,
                source: self.config.source,
                fixture: self.config.fixture,
                period: 1,
                archive_digest: self.config.archive_digest,
                end_action: EndActionV1::HalfTimeFinalised,
                end_seq: end.seq,
                through_seq: end.seq,
                corrected_score: score,
                prefix_digest: events::advance_prefix(state.prefix_digest, &end)
                    .fixture_ok("fixture operation refused"),
            });
        }
        self.push(end);
    }
    fn request(&self) -> ReconcileRequest {
        ReconcileRequest {
            genesis: GENESIS,
            source: self.config.source,
            fixture: self.config.fixture,
            original_terms: self
                .source()
                .markets
                .iter()
                .map(|m| m.original_terms.clone())
                .collect(),
            persisted_floor: self
                .store
                .context_floor()
                .fixture_ok("fixture operation refused"),
            observed_floor: self.slot,
            roles: ExpectedRoles {
                admin: self.roles.admin.pubkey().to_bytes(),
                creator: self.roles.creator.pubkey().to_bytes(),
                resolver: self.roles.resolver.pubkey().to_bytes(),
                pauser: self.roles.pauser.pubkey().to_bytes(),
                usdc_mint: self.mint.to_bytes(),
                rent_refund_to: self.roles.payer.pubkey().to_bytes(),
            },
        }
    }
    pub fn snapshot(&self) -> ChainSnapshotV1 {
        let request = self.request();
        let accounts = reconcile::account_keys(&request)
            .fixture_ok("fixture operation refused")
            .iter()
            .map(|key| {
                self.svm
                    .get_account(&Pubkey::new_from_array(*key))
                    .map(|a| RpcAccount {
                        owner: a.owner.to_bytes(),
                        space: Some(a.data.len() as u64),
                        data: a.data,
                        executable: a.executable,
                        lamports: a.lamports,
                        rent_epoch: a.rent_epoch,
                    })
            })
            .collect();
        reconcile::prove_snapshot(
            &request,
            Commitment::Finalized,
            AccountSnapshot {
                context_slot: self.slot,
                accounts,
            },
        )
        .fixture_ok("fixture operation refused")
    }
    fn public_context(&self) -> PublicContext {
        PublicContext {
            fee_payer: self.roles.payer.pubkey().to_bytes(),
            creation_payer: self.roles.payer.pubkey().to_bytes(),
            creator: self.roles.creator.pubkey().to_bytes(),
            resolver: self.roles.resolver.pubkey().to_bytes(),
            pauser: self.roles.pauser.pubkey().to_bytes(),
            usdc_mint: self.mint.to_bytes(),
            rent_refund_to: self.roles.payer.pubkey().to_bytes(),
            admin: self.roles.admin.pubkey().to_bytes(),
            compute_unit_price_micro_lamports: self.nonce,
        }
    }
    pub fn drive_until_quiescent(&mut self) {
        for _ in 0..128 {
            self.advance_slot();
            let snapshot = self.snapshot();
            self.snapshots.push(snapshot.clone());
            let projection = self
                .store
                .projection(self.config.source, self.config.fixture)
                .fixture_ok("fixture operation refused")
                .fixture_ok("fixture operation refused");
            let bytes = planner::encode_snapshot(&snapshot).fixture_ok("fixture operation refused");
            let feedback = FinalizedFeedback {
                genesis: GENESIS,
                program: ID.to_bytes(),
                source_anchor: SourceAnchor {
                    cursor: projection.cursor,
                    projection_digest: projection.digest,
                },
                context_slot: self.slot,
                snapshot_digest: digest_bytes(&bytes),
                snapshot: bytes,
            };
            let anchor = self
                .store
                .revisions(self.config.source, self.config.fixture)
                .fixture_ok("fixture operation refused")
                .pop()
                .fixture_ok("fixture operation refused");
            let config = self.config.clone();
            self.store
                .apply_chain_feedback(&feedback, |ctx| {
                    planner::plan_feedback(
                        ctx,
                        &feedback,
                        &config,
                        &anchor,
                        PlannerPolicy {
                            admission_window_slots: 1000,
                        },
                    )
                    .map_err(|e| e.to_string())
                })
                .fixture_ok("fixture operation refused");
            let eligible = self
                .store
                .eligible_intents()
                .fixture_ok("fixture operation refused");
            let Some(intent) = eligible.first() else {
                self.last_driven = Some(self.decision());
                return;
            };
            let command =
                planner::decode_command(&intent.command).fixture_ok("fixture operation refused");
            self.nonce += 1;
            let message = command_message(
                &command,
                &self.public_context(),
                self.svm.latest_blockhash().to_bytes(),
            )
            .fixture_ok("fixture operation refused");
            let required =
                &message.account_keys[..usize::from(message.header.num_required_signatures)];
            let all = [
                &self.roles.payer,
                &self.roles.creator,
                &self.roles.resolver,
                &self.roles.pauser,
                &self.roles.admin,
            ];
            let signers: Vec<&Keypair> = required
                .iter()
                .map(|key| {
                    *all.iter()
                        .find(|s| s.pubkey() == *key)
                        .fixture_ok("RAM signer unavailable")
                })
                .collect();
            let mut tx = Transaction::new_unsigned(message.clone());
            tx.try_sign(&signers, message.recent_blockhash)
                .fixture_ok("fixture operation refused");
            let packet = restore_legacy_transaction(
                &bincode::serialize(&tx).fixture_ok("fixture operation refused"),
                &message,
            )
            .fixture_ok("fixture operation refused");
            let signed = SignedSubmission {
                bytes: packet.packet_bytes().to_vec(),
                signature: packet
                    .signature()
                    .as_ref()
                    .try_into()
                    .fixture_ok("fixture operation refused"),
                blockhash: message.recent_blockhash.to_bytes(),
                last_valid_block_height: self.slot + 150,
                context_slot: self.slot,
            };
            self.store
                .persist_signed(intent.id, &signed)
                .fixture_ok("fixture operation refused");
            self.store
                .begin_attempt(intent.id)
                .fixture_ok("fixture operation refused");
            send_legacy_transaction(&mut self.svm, packet).fixture_ok("SBF command refused");
            self.counters.commands += 1;
            let fresh = self.snapshot();
            assert!(reconcile::command_postcondition(&command, &fresh)
                .fixture_ok("fixture operation refused"));
            self.store
                .record_observation(
                    intent.id,
                    Observation::FinalizedSuccess {
                        context_slot: self.slot,
                    },
                )
                .fixture_ok("fixture operation refused");
        }
        panic!("keeper did not quiesce within 128 physical transitions");
    }
    pub fn markets(&self) -> Vec<[u8; 32]> {
        self.source()
            .markets
            .iter()
            .map(|m| {
                FullTermsV1::decode(&m.original_terms)
                    .fixture_ok("fixture operation refused")
                    .market_id()
                    .fixture_ok("fixture operation refused")
            })
            .collect()
    }
    pub fn markets_for_predicate(&self, predicate: u8) -> Vec<[u8; 32]> {
        self.source()
            .markets
            .iter()
            .filter_map(|m| {
                let t =
                    FullTermsV1::decode(&m.original_terms).fixture_ok("fixture operation refused");
                (t.question.predicate == predicate)
                    .then(|| t.market_id().fixture_ok("fixture operation refused"))
            })
            .collect()
    }
    pub fn original_terms(&self, id: [u8; 32]) -> Vec<u8> {
        self.source()
            .markets
            .iter()
            .find(|m| {
                FullTermsV1::decode(&m.original_terms)
                    .fixture_ok("fixture operation refused")
                    .market_id()
                    .fixture_ok("fixture operation refused")
                    == id
            })
            .fixture_ok("fixture operation refused")
            .original_terms
            .clone()
    }
    pub fn market(&self, id: [u8; 32]) -> Market {
        self.read(pda(&[state::seeds::MARKET, &id]))
    }
    fn read<T: AccountDeserialize>(&self, key: Pubkey) -> T {
        let a = self
            .svm
            .get_account(&key)
            .fixture_ok("fixture operation refused");
        T::try_deserialize(&mut a.data.as_slice()).fixture_ok("fixture operation refused")
    }
    fn market_key(id: [u8; 32]) -> Pubkey {
        pda(&[state::seeds::MARKET, &id])
    }
    fn position(&self, id: [u8; 32], wallet: usize) -> Pubkey {
        pda(&[
            state::seeds::POSITION,
            Self::market_key(id).as_ref(),
            self.wallets[wallet].signer.pubkey().as_ref(),
        ])
    }
    fn accrual(&self, id: [u8; 32]) -> Pubkey {
        pda(&[
            state::seeds::REFERRAL_ACCRUAL,
            Self::market_key(id).as_ref(),
            self.roles.random.pubkey().as_ref(),
        ])
    }
    fn vault(id: [u8; 32]) -> Pubkey {
        pda(&[state::seeds::VAULT, Self::market_key(id).as_ref()])
    }
    fn buy_ix(&self, id: [u8; 32], wallet: usize, outcome: u8, epoch: u32) -> Instruction {
        let mut intent = [0; 16];
        intent[..8].copy_from_slice(&(self.nonce + 1).to_le_bytes());
        ix(
            accounts::Buy {
                config: self.config_key,
                market: Self::market_key(id),
                position: self.position(id, wallet),
                buyer: self.wallets[wallet].signer.pubkey(),
                buyer_token: self.wallets[wallet].token,
                vault: Self::vault(id),
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: Some(self.accrual(id)),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            instruction::Buy {
                outcome,
                gross: GROSS,
                min_shares: 1,
                expected_epoch: epoch,
                client_intent_id: intent,
                referrer: Some(self.roles.random.pubkey()),
            }
            .data(),
        )
    }
    pub fn fund_all_outcomes_once(&mut self) {
        self.fund(None, None);
    }
    pub fn fund_equalizer_outcomes_once(&mut self) {
        self.fund(None, Some(0));
    }
    pub fn fund_only_outcome(&mut self, outcome: u8) {
        self.fund(Some(outcome), None);
    }
    pub fn created_markets(&self) -> Vec<[u8; 32]> {
        self.markets()
            .into_iter()
            .filter(|id| self.svm.get_account(&Self::market_key(*id)).is_some())
            .collect()
    }
    fn fund(&mut self, only: Option<u8>, predicate: Option<u8>) {
        let before = self.counters.buys;
        for id in self.created_markets() {
            if predicate.is_some_and(|predicate| {
                FullTermsV1::decode(&self.original_terms(id))
                    .fixture_ok("fixture operation refused")
                    .question
                    .predicate
                    != predicate
            }) {
                continue;
            }
            let market = self.market(id);
            if market.status != state::status::OPEN || self.funded.contains(&id) {
                continue;
            }
            let open = ix(
                accounts::OpenReferralAccrual {
                    payer: self.roles.payer.pubkey(),
                    market: Self::market_key(id),
                    referrer: self.roles.random.pubkey(),
                    referral_accrual: self.accrual(id),
                    system_program: Pubkey::default(),
                }
                .to_account_metas(None),
                instruction::OpenReferralAccrual {}.data(),
            );
            let payer = self.roles.payer.insecure_clone();
            self.send(&payer, &[open])
                .fixture_ok("fixture operation refused");
            for wallet in 0..3 {
                let open = ix(
                    accounts::OpenPosition {
                        payer: self.roles.payer.pubkey(),
                        market: Self::market_key(id),
                        authority: self.wallets[wallet].signer.pubkey(),
                        position: self.position(id, wallet),
                        system_program: Pubkey::default(),
                    }
                    .to_account_metas(None),
                    instruction::OpenPosition {}.data(),
                );
                self.send(&payer, &[open])
                    .fixture_ok("fixture operation refused");
                for outcome in 0..market.k {
                    if only.is_some_and(|o| o != outcome) {
                        continue;
                    }
                    let signer = self.wallets[wallet].signer.insecure_clone();
                    let before =
                        token_fixture::token_amount(&self.svm, &self.wallets[wallet].token);
                    let old = self.market(id);
                    let old_position: Position = self.read(self.position(id, wallet));
                    let o = &old.outcomes[usize::from(outcome)];
                    let (fee, net) = curve_math::fee_ceil(GROSS);
                    let quote = curve_math::quote(curve_math::QuoteInput {
                        total_micro: old.reserve_r,
                        own_micro: o.r,
                        supply_q64: o.s,
                        price_q64: o.p,
                        net_micro: net,
                        alpha_q64: old.alpha_q64,
                    })
                    .fixture_ok("fixture operation refused");
                    let part = curve_math::referral_part(GROSS);
                    let buy = self.buy_ix(id, wallet, outcome, market.epoch);
                    self.send(&signer, &[buy])
                        .fixture_ok("fixture operation refused");
                    assert_eq!(
                        before
                            - token_fixture::token_amount(&self.svm, &self.wallets[wallet].token),
                        GROSS
                    );
                    let fresh = self.market(id);
                    let position: Position = self.read(self.position(id, wallet));
                    assert_eq!(
                        (fresh.total_gross, fresh.reserve_r, fresh.fee_locked),
                        (
                            old.total_gross + GROSS,
                            old.reserve_r + net,
                            old.fee_locked + fee
                        )
                    );
                    assert_eq!(
                        (fresh.cashback_accrued, fresh.referral_accrued),
                        (old.cashback_accrued + part, old.referral_accrued + part)
                    );
                    assert_eq!(
                        (
                            fresh.outcomes[usize::from(outcome)].r,
                            fresh.outcomes[usize::from(outcome)].s,
                            fresh.outcomes[usize::from(outcome)].p
                        ),
                        (o.r + net, o.s + quote.quantity_q64, quote.price_q64)
                    );
                    assert_eq!(
                        position.shares[usize::from(outcome)],
                        old_position.shares[usize::from(outcome)] + quote.quantity_q64
                    );
                    assert_eq!(
                        position.cashback_accrued,
                        old_position.cashback_accrued + part
                    );
                    self.counters.buys += 1;
                }
            }
            let fresh = self.market(id);
            assert_eq!(fresh.reserve_r + fresh.fee_locked, fresh.total_gross);
            assert_eq!(
                token_fixture::token_amount(&self.svm, &Self::vault(id)),
                fresh.total_gross
            );
            self.funded.insert(id);
        }
        if self.counters.buys != before || self.last_driven.as_ref() != Some(&self.decision()) {
            self.drive_until_quiescent();
        }
    }
    fn settle_ix(&self, id: [u8; 32], wallet: usize) -> Instruction {
        ix(
            accounts::SettlePosition {
                config: self.config_key,
                market: Self::market_key(id),
                position: self.position(id, wallet),
                authority: self.wallets[wallet].signer.pubkey(),
                vault: Self::vault(id),
                destination: self.wallets[wallet].token,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            instruction::SettlePosition {}.data(),
        )
    }
    fn sweep_ix(&self, id: [u8; 32]) -> Instruction {
        ix(
            accounts::SweepReferral {
                config: self.config_key,
                market: Self::market_key(id),
                referrer: self.roles.random.pubkey(),
                referral_accrual: self.accrual(id),
                referrer_ledger: self.ledger,
                vault: Self::vault(id),
                referral_vault: self.referral_vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            instruction::SweepReferral {}.data(),
        )
    }
    pub fn settle_and_assert(&mut self) {
        let before = self.settled.len();
        for id in self.created_markets() {
            let market = self.market(id);
            if !self.funded.contains(&id) || self.settled.contains(&id) {
                continue;
            }
            // A caller can measure a healthy terminal subset alongside PAUSED
            // markets. This driver never fabricates a terminal for that subset.
            if !matches!(market.status, state::status::RESOLVED | state::status::VOID) {
                continue;
            }
            let mut winnings = 0;
            let mut cashback = 0;
            let mut refunds = 0;
            for wallet in 0..3 {
                let position: Position = self.read(self.position(id, wallet));
                let (win, cash, refund) = if market.status == state::status::VOID {
                    (0, 0, position.gross_paid)
                } else {
                    assert!(market.s_winner > 0);
                    (
                        curve_math::claim_floor(
                            market.r_final,
                            position.shares[usize::from(market.winning_outcome)],
                            market.s_winner,
                        )
                        .fixture_ok("fixture operation refused"),
                        position.cashback_accrued,
                        0,
                    )
                };
                let before = token_fixture::token_amount(&self.svm, &self.wallets[wallet].token);
                let signer = self.wallets[wallet].signer.insecure_clone();
                let settle = self.settle_ix(id, wallet);
                self.send(&signer, &[settle.clone()])
                    .fixture_ok("fixture operation refused");
                assert_eq!(
                    token_fixture::token_amount(&self.svm, &self.wallets[wallet].token) - before,
                    win + cash + refund
                );
                assert_custom(
                    failed(self.send(&signer, &[settle])),
                    flashpoint_market::MarketError::AlreadySettled,
                );
                assert_eq!(
                    token_fixture::token_amount(&self.svm, &self.wallets[wallet].token) - before,
                    win + cash + refund
                );
                let after: Position = self.read(self.position(id, wallet));
                assert!(after.settled);
                winnings += win;
                cashback += cash;
                refunds += refund;
                self.counters.repeat_rejections += 1;
            }
            let fresh = self.market(id);
            assert_eq!(
                (fresh.paid_winnings, fresh.paid_cashback, fresh.paid_refunds),
                (winnings, cashback, refunds)
            );
            self.counters.paid_winnings += winnings;
            self.counters.paid_cashback += cashback;
            self.counters.paid_refunds += refunds;
            if market.status == state::status::RESOLVED {
                let before = token_fixture::token_amount(&self.svm, &self.referral_vault);
                let payer = self.roles.payer.insecure_clone();
                let sweep = self.sweep_ix(id);
                self.send(&payer, &[sweep])
                    .fixture_ok("fixture operation refused");
                assert_eq!(
                    token_fixture::token_amount(&self.svm, &self.referral_vault) - before,
                    market.referral_accrued
                );
                assert_eq!(self.market(id).referral_swept, market.referral_accrued);
                self.counters.referral_swept += market.referral_accrued;
                assert_eq!(
                    token_fixture::token_amount(&self.svm, &Self::vault(id)),
                    market.total_gross - winnings - cashback - market.referral_accrued
                );
            } else {
                assert_eq!(refunds, market.total_gross);
                assert_eq!(token_fixture::token_amount(&self.svm, &Self::vault(id)), 0);
                let payer = self.roles.payer.insecure_clone();
                let sweep = self.sweep_ix(id);
                assert!(self.send(&payer, &[sweep]).is_err());
                assert_eq!(self.market(id).referral_swept, 0);
            }
            self.settled.insert(id);
        }
        let ledger: ReferrerLedger = self.read(self.ledger);
        assert_eq!(ledger.balance, self.counters.referral_swept);
        if self.settled.len() != before || self.last_driven.as_ref() != Some(&self.decision()) {
            self.drive_until_quiescent();
        }
    }
    pub fn assert_referral_cancelled(&self) {
        assert_eq!(
            token_fixture::token_amount(&self.svm, &self.referral_vault),
            0
        );
        let ledger: ReferrerLedger = self.read(self.ledger);
        assert_eq!(ledger.balance, 0);
        for id in &self.funded {
            let accrual: ReferralAccrual = self.read(self.accrual(*id));
            assert!(accrual.amount > 0);
            assert!(!accrual.swept);
            assert_eq!(self.market(*id).referral_swept, 0);
        }
    }
    pub fn assert_stale_epoch_and_deadline_rejected(&mut self) {
        let id = self.markets_for_predicate(0)[0];
        let market = self.market(id);
        let signer = self.wallets[0].signer.insecure_clone();
        let before = token_fixture::token_amount(&self.svm, &self.wallets[0].token);
        let stale = self.buy_ix(id, 0, 0, market.epoch - 1);
        assert_custom(
            failed(self.send(&signer, &[stale])),
            flashpoint_market::MarketError::StaleEpoch,
        );
        self.slot = self.slot.max(market.admission_deadline_slot + 1);
        self.svm.warp_to_slot(self.slot);
        let late = self.buy_ix(id, 0, 0, market.epoch);
        assert_custom(
            failed(self.send(&signer, &[late])),
            flashpoint_market::MarketError::AdmissionExpired,
        );
        assert_eq!(
            token_fixture::token_amount(&self.svm, &self.wallets[0].token),
            before
        );
        assert_eq!(self.market(id).total_gross, market.total_gross);
    }
}
