use anchor_lang::{
    prelude::Pubkey,
    solana_program::{
        bpf_loader_upgradeable, clock::Clock, program_option::COption, program_pack::Pack,
    },
    AccountSerialize,
};
use anchor_spl::token::spl_token::state::{Account, AccountState, Mint};
use flashpoint_keeper::{
    auth::{ServerAuthPolicy, VerifiedWalletPrincipal, VerifyProof},
    indexer::run::abi_digest,
    planner::{ChainSnapshotV1, MarketFactV1, MarketIdentityV1, PlannerPolicy},
    public_replay::{materialize_prefix, Catalog, Manifest, PlaybackSchedule},
    reconcile::{
        prove_demo_context, AdmittedDemoContext, DevnetProfile, DevnetProfileBindings,
        ExpectedRoles,
    },
    reducer::{decode_projection, reduce},
    rpc::{AccountSnapshot, RpcAccount},
    store::{
        digest_bytes, DemoAdvanceRequest, DemoControlError, DemoStartRequest, Projection, Store,
    },
};
use market_client::{state, templates::FullTermsV1};
use solana_keypair::Keypair;
use solana_signer::Signer;
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Barrier, Mutex,
    },
};

const NOW: u64 = 1_000;
const GENESIS: [u8; 32] = [9; 32];
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "fp005-demo-control-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn db(&self) -> PathBuf {
        self.0.join("keeper.sqlite")
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn manifest() -> Manifest {
    let catalog =
        Catalog::from_bytes(include_bytes!("../../../research/fp005/catalog.json")).unwrap();
    Manifest::from_bytes(
        include_bytes!("../../../research/fp005/reconstructions/england-argentina-2026.json"),
        catalog.item("england-argentina-2026").unwrap(),
    )
    .unwrap()
}
/// Seconds after Start at which the approved Manifest delivers `modeled_s`.
/// Revision.ts and the observed native clock follow delivery, not the modeled
/// football clock; every goal TTL predicate is preserved by the schedule.
fn delivered_s(modeled_s: u64) -> i64 {
    (manifest().delivery_elapsed_ms(modeled_s * 1_000).unwrap() / 1_000) as i64
}

fn admitted_rows(
    admin: [u8; 32],
    slot: u64,
    unix_seconds: i64,
    single_wallet: bool,
) -> (DevnetProfile, AccountSnapshot) {
    let program = market_client::ID.to_bytes();
    let (config, bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID);
    let (referral, referral_bump) =
        Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &market_client::ID);
    let pd = Pubkey::find_program_address(&[&program], &bpf_loader_upgradeable::ID).0;
    let mut elf = vec![0; 64];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    let b = DevnetProfileBindings {
        genesis: GENESIS,
        program,
        config: config.to_bytes(),
        program_data: pd.to_bytes(),
        mint: [5; 32],
        referral_vault: referral.to_bytes(),
        upgrade_authority: [6; 32],
        elf_digest: digest_bytes(&elf),
        elf_byte_length: 64,
        abi_digest: abi_digest(),
        roles: ExpectedRoles {
            admin,
            creator: if single_wallet { admin } else { [2; 32] },
            resolver: if single_wallet { admin } else { [3; 32] },
            pauser: if single_wallet { admin } else { [4; 32] },
            usdc_mint: [5; 32],
            rent_refund_to: [7; 32],
        },
    };
    let c = state::Config {
        version: 1,
        bump,
        seq: 1,
        admin: admin.into(),
        creator_authority: b.roles.creator.into(),
        resolver_authority: b.roles.resolver.into(),
        pauser_authority: b.roles.pauser.into(),
        usdc_mint: b.mint.into(),
        referral_vault: referral,
        referral_vault_bump: referral_bump,
        treasury_destination: b.roles.rent_refund_to.into(),
        ..state::Config::default()
    };
    let mut config_bytes = Vec::new();
    c.try_serialize(&mut config_bytes).unwrap();
    let mut mint_bytes = vec![0; Mint::LEN];
    Mint::pack(
        Mint {
            mint_authority: COption::None,
            supply: 1_000_000_000,
            decimals: 6,
            is_initialized: true,
            freeze_authority: COption::None,
        },
        &mut mint_bytes,
    )
    .unwrap();
    let mut token_bytes = vec![0; Account::LEN];
    Account::pack(
        Account {
            mint: b.mint.into(),
            owner: config,
            state: AccountState::Initialized,
            ..Account::default()
        },
        &mut token_bytes,
    )
    .unwrap();
    let mut program_bytes = 2u32.to_le_bytes().to_vec();
    program_bytes.extend(pd.as_ref());
    let mut pd_bytes = 3u32.to_le_bytes().to_vec();
    pd_bytes.extend(10u64.to_le_bytes());
    pd_bytes.push(1);
    pd_bytes.extend(b.upgrade_authority);
    pd_bytes.extend(elf);
    let row = |owner, data: Vec<u8>, executable| {
        Some(RpcAccount {
            owner,
            data,
            executable,
            lamports: 1,
            rent_epoch: 0,
            space: None,
        })
    };
    let clock = Clock {
        slot,
        epoch_start_timestamp: 0,
        epoch: 0,
        leader_schedule_epoch: 0,
        unix_timestamp: unix_seconds,
    };
    let snapshot = AccountSnapshot {
        context_slot: slot,
        accounts: vec![
            row(bpf_loader_upgradeable::ID.to_bytes(), program_bytes, true),
            row(bpf_loader_upgradeable::ID.to_bytes(), pd_bytes, false),
            row(program, config_bytes, false),
            row(anchor_spl::token::ID.to_bytes(), mint_bytes, false),
            row(anchor_spl::token::ID.to_bytes(), token_bytes, false),
            row(
                "Sysvar1111111111111111111111111111111111111"
                    .parse::<Pubkey>()
                    .unwrap()
                    .to_bytes(),
                bincode::serialize(&clock).unwrap(),
                false,
            ),
        ],
    };
    let profile = DevnetProfile::new(b).unwrap();
    (profile, snapshot)
}

fn admitted(admin: [u8; 32], slot: u64, unix_seconds: i64) -> (DevnetProfile, AdmittedDemoContext) {
    let (profile, snapshot) = admitted_rows(admin, slot, unix_seconds, false);
    let context = prove_demo_context(&profile, GENESIS, abi_digest(), 10, 11, &snapshot).unwrap();
    (profile, context)
}

fn login(
    store: &mut Store,
    policy: &ServerAuthPolicy,
    wallet: &Keypair,
) -> (String, VerifiedWalletPrincipal) {
    let challenge = store.auth_challenge(policy, wallet.pubkey(), NOW).unwrap();
    let signature: [u8; 64] = wallet
        .sign_message(challenge.as_bytes())
        .as_ref()
        .try_into()
        .unwrap();
    let nonce = challenge
        .message()
        .lines()
        .find_map(|line| line.strip_prefix("Nonce: "))
        .unwrap();
    let grant = store
        .auth_verify(
            policy,
            &VerifyProof {
                challenge_id: nonce,
                account: wallet.pubkey(),
                signed_message: challenge.as_bytes(),
                signature: &signature,
                signature_type: "ed25519",
            },
            NOW,
        )
        .unwrap();
    let token = grant.token().to_owned();
    let principal = store.authenticate_wallet(policy, &token, NOW).unwrap();
    (token, principal)
}

fn setup(
    scratch: &Scratch,
) -> (
    Store,
    ServerAuthPolicy,
    Keypair,
    String,
    VerifiedWalletPrincipal,
    DevnetProfile,
    AdmittedDemoContext,
    Manifest,
) {
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .bind_chain(GENESIS, market_client::ID.to_bytes())
        .unwrap();
    let policy = ServerAuthPolicy::public_behind_edge(
        "https://demo.flashpoint.example",
        "demo.flashpoint.example",
        wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
        &store,
    )
    .unwrap();
    let wallet = Keypair::new();
    let (token, principal) = login(&mut store, &policy, &wallet);
    let (profile, context) = admitted(wallet.pubkey().to_bytes(), 100, NOW as i64);
    (
        store,
        policy,
        wallet,
        token,
        principal,
        profile,
        context,
        manifest(),
    )
}

fn start(manifest: &Manifest, run_id: u64, request_id: &str) -> DemoStartRequest {
    DemoStartRequest {
        match_id: manifest.match_id.clone(),
        source_digest: manifest.archive_digest,
        run_id,
        request_id: request_id.into(),
        expected_cursor: 0,
        consent_version: 1,
    }
}
fn advance(run_id: u64, request_id: &str, cursor: u64, through_seq: u64) -> DemoAdvanceRequest {
    DemoAdvanceRequest {
        run_id,
        request_id: request_id.into(),
        expected_cursor: cursor,
        through_seq,
        consent_version: 1,
    }
}
fn observed(
    manifest: &Manifest,
    fixture: u64,
    start_ms: u64,
    through_seq: u64,
    slot: u64,
) -> ChainSnapshotV1 {
    let config = manifest.config(fixture);
    let mut projection = None;
    for revision in materialize_prefix(
        manifest,
        fixture,
        PlaybackSchedule {
            start_ms,
            observed_ms: u64::MAX,
        },
        through_seq,
    )
    .unwrap()
    {
        let normalized = flashpoint_keeper::events::encode_revision(&revision).unwrap();
        let effects = reduce(projection.as_ref(), &normalized, &config).unwrap();
        projection = Some(Projection {
            cursor: normalized.key,
            digest: digest_bytes(&effects.projection),
            bytes: effects.projection,
        });
    }
    let desired = decode_projection(projection.as_ref().unwrap(), &config).unwrap();
    ChainSnapshotV1 {
        version: 1,
        genesis: GENESIS,
        program: market_client::ID.to_bytes(),
        source: 7,
        fixture,
        context_slot: slot,
        facts: desired
            .markets
            .iter()
            .map(|market| MarketFactV1 {
                identity: MarketIdentityV1::from_terms(
                    &FullTermsV1::decode(&market.original_terms).unwrap(),
                )
                .unwrap(),
                market: None,
                active_slot: None,
            })
            .collect(),
    }
}
const PLANNER: PlannerPolicy = PlannerPolicy {
    admission_window_slots: 50,
};

#[test]
fn allocation_and_exact_retry_persist_one_namespace_without_future_birth() {
    let scratch = Scratch::new();
    let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
    let request = start(&manifest, 1, "start-1");
    let first = store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &request,
            || Ok(NOW),
        )
        .unwrap();
    assert_eq!(first.fixture, 1 << 63);
    assert_eq!(first.cursor, 0);
    assert_eq!(first.start_ms, NOW * 1_000);
    assert!(first.desired.is_none());
    assert!(first.intent_ids.is_empty());
    assert!(store.revisions(7, first.fixture).unwrap().is_empty());
    assert_eq!(
        store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &request,
                || Ok(NOW)
            )
            .unwrap(),
        first
    );
    drop(store);
    let mut store = Store::open(scratch.db()).unwrap();
    assert_eq!(
        store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &request,
                || Ok(NOW)
            )
            .unwrap(),
        first
    );
    let second = store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 2, "start-2"),
            || Ok(NOW),
        )
        .unwrap();
    assert_eq!(second.fixture, first.fixture + 1);
}

#[test]
fn advance_cas_has_one_winner_and_retry_returns_original_outcome() {
    let scratch = Scratch::new();
    let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
    let run = store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 1, "start"),
            || Ok(NOW),
        )
        .unwrap();
    let request = advance(1, "advance-1", 0, 3);
    let snapshot = observed(&manifest, run.fixture, run.start_ms, 3, 100);
    let first = store
        .advance_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &request,
            &snapshot,
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    assert_eq!(first.cursor, 3);
    assert!(first.desired.as_ref().unwrap().markets.is_empty());
    assert_eq!(store.revisions(7, run.fixture).unwrap().len(), 3);
    assert_eq!(
        store
            .advance_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &request,
                &snapshot,
                PLANNER,
                || Ok(NOW)
            )
            .unwrap(),
        first
    );
    let competing = advance(1, "advance-2", 0, 3);
    assert_eq!(
        store.advance_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &competing,
            &snapshot,
            PLANNER,
            || Ok(NOW)
        ),
        Err(DemoControlError::Conflict)
    );
    assert_eq!(store.revisions(7, run.fixture).unwrap().len(), 3);
}

#[test]
fn protected_retry_probe_returns_original_without_replaying_old_prefix() {
    let scratch = Scratch::new();
    let (mut store, policy, wallet, _, principal, profile, context, manifest) = setup(&scratch);
    let run = store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 1, "start"),
            || Ok(NOW),
        )
        .unwrap();
    let first_request = advance(1, "old-advance", 0, 3);
    let first = store
        .advance_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &first_request,
            &observed(&manifest, run.fixture, run.start_ms, 3, 100),
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    let (profile, context) = admitted(wallet.pubkey().to_bytes(), 101, NOW as i64 + delivered_s(3_301));
    let latest = store
        .advance_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &advance(1, "new-advance", 3, 7),
            &observed(&manifest, run.fixture, run.start_ms, 7, 101),
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    assert!(store
        .preview_demo_advance(1, &manifest, &profile, &context, 3)
        .is_err());
    assert_eq!(
        store
            .probe_demo_advance_retry(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &first_request,
                || Ok(NOW)
            )
            .unwrap(),
        Some(first)
    );
    assert_eq!(
        store
            .probe_demo_advance_retry(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &advance(1, "not-saved", 7, 8),
                || Ok(NOW)
            )
            .unwrap(),
        None
    );
    assert_eq!(store.demo_run(1).unwrap().unwrap(), latest);
    assert_eq!(store.revisions(7, run.fixture).unwrap().len(), 7);
    assert_eq!(
        store.eligible_intents().unwrap().len(),
        latest.intent_ids.len()
    );
    let mut changed = first_request.clone();
    changed.through_seq = 4;
    assert_eq!(
        store.probe_demo_advance_retry(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &changed,
            || Ok(NOW)
        ),
        Err(DemoControlError::Conflict)
    );
    assert_eq!(store.demo_run(1).unwrap().unwrap(), latest);
}

#[test]
fn protected_retry_probe_keeps_role_source_and_postcallback_auth_fences() {
    let scratch = Scratch::new();
    let (mut store, policy, _, token, principal, profile, context, manifest) = setup(&scratch);
    let run = store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 1, "start"),
            || Ok(NOW),
        )
        .unwrap();
    let request = advance(1, "probe", 0, 3);
    let first = store
        .advance_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &request,
            &observed(&manifest, run.fixture, run.start_ms, 3, 100),
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    let mut reads = 0;
    assert!(store
        .probe_demo_advance_retry(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &request,
            || {
                reads += 1;
                Ok(if reads == 1 {
                    NOW
                } else {
                    principal.expires_at()
                })
            }
        )
        .is_err());
    assert_eq!(reads, 2);
    let mut changed = manifest.clone();
    changed.archive_digest[0] ^= 1;
    assert!(store
        .probe_demo_advance_retry(
            &policy,
            &principal,
            &profile,
            &context,
            &changed,
            &request,
            || Ok(NOW)
        )
        .is_err());
    let viewer = Keypair::new();
    let (_, viewer_principal) = login(&mut store, &policy, &viewer);
    assert_eq!(
        store.probe_demo_advance_retry(
            &policy,
            &viewer_principal,
            &profile,
            &context,
            &manifest,
            &request,
            || Ok(NOW)
        ),
        Err(DemoControlError::Forbidden)
    );
    store.logout_wallet(&policy, &token, NOW).unwrap();
    assert!(store
        .probe_demo_advance_retry(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &request,
            || Ok(NOW)
        )
        .is_err());
    assert_eq!(store.demo_run(1).unwrap().unwrap(), first);
    assert_eq!(store.revisions(7, run.fixture).unwrap().len(), 3);
}

#[test]
fn changed_payload_and_cross_run_request_reuse_conflict() {
    let scratch = Scratch::new();
    let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
    let request = start(&manifest, 1, "same-request");
    store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &request,
            || Ok(NOW),
        )
        .unwrap();
    let mut changed = request.clone();
    changed.run_id = 2;
    assert_eq!(
        store.start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &changed,
            || Ok(NOW)
        ),
        Err(DemoControlError::Conflict)
    );
    let mut changed = request.clone();
    changed.source_digest[0] ^= 1;
    assert!(store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &changed,
            || Ok(NOW)
        )
        .is_err());
    let mut changed = request.clone();
    changed.consent_version = 2;
    assert!(store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &changed,
            || Ok(NOW)
        )
        .is_err());
    let run = store.demo_run(1).unwrap().unwrap();
    assert_eq!(run.cursor, 0);
    assert!(store.demo_run(2).unwrap().is_none());
}

#[test]
fn viewer_logout_expiry_and_changed_profile_never_allocate() {
    let scratch = Scratch::new();
    let (mut store, policy, _, token, principal, profile, context, manifest) = setup(&scratch);
    let viewer = Keypair::new();
    let (_, viewer_principal) = login(&mut store, &policy, &viewer);
    assert_eq!(
        store.start_demo_run(
            &policy,
            &viewer_principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 1, "viewer"),
            || Ok(NOW)
        ),
        Err(DemoControlError::Forbidden)
    );
    assert!(store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 1, "expired"),
            || Ok(principal.expires_at())
        )
        .is_err());
    let (other_profile, other_context) = admitted(viewer.pubkey().to_bytes(), 100, NOW as i64);
    assert!(store
        .start_demo_run(
            &policy,
            &principal,
            &other_profile,
            &other_context,
            &manifest,
            &start(&manifest, 1, "role-changed"),
            || Ok(NOW)
        )
        .is_err());
    store.logout_wallet(&policy, &token, NOW).unwrap();
    assert!(store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 1, "logged-out"),
            || Ok(NOW)
        )
        .is_err());
    assert!(store.demo_run(1).unwrap().is_none());
}

#[test]
fn wallet_expiry_at_commit_rolls_back_allocator_and_request_record() {
    let scratch = Scratch::new();
    let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
    let mut reads = 0;
    assert!(store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 1, "expiry"),
            || {
                reads += 1;
                Ok(if reads == 1 {
                    NOW
                } else {
                    principal.expires_at()
                })
            }
        )
        .is_err());
    assert!(store.demo_run(1).unwrap().is_none());
    assert_eq!(
        store.reserve_demo_run("other", [1; 32], 99).unwrap(),
        1 << 63
    );
}

#[test]
fn future_clock_and_wrong_planner_facts_rollback_source_cursor_and_effects() {
    let scratch = Scratch::new();
    let (mut store, policy, wallet, _, principal, profile, context, manifest) = setup(&scratch);
    let run = store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 1, "start"),
            || Ok(NOW),
        )
        .unwrap();
    let request = advance(1, "advance", 0, 7);
    let snapshot = observed(&manifest, run.fixture, run.start_ms, 7, 100);
    assert!(store
        .advance_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &request,
            &snapshot,
            PLANNER,
            || Ok(NOW)
        )
        .is_err());
    let (profile, context) = admitted(wallet.pubkey().to_bytes(), 101, NOW as i64 + delivered_s(3_301));
    let mut bad = observed(&manifest, run.fixture, run.start_ms, 7, 101);
    bad.facts.clear();
    assert!(store
        .advance_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &request,
            &bad,
            PLANNER,
            || Ok(NOW)
        )
        .is_err());
    assert_eq!(store.demo_run(1).unwrap().unwrap().cursor, 0);
    assert!(store.revisions(7, run.fixture).unwrap().is_empty());
    assert!(store.eligible_intents().unwrap().is_empty());
    let snapshot = observed(&manifest, run.fixture, run.start_ms, 7, 101);
    let done = store
        .advance_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &request,
            &snapshot,
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    assert_eq!(done.cursor, 7);
    assert!(!done.intent_ids.is_empty());
    for id in &done.intent_ids {
        let intent = store.intent(*id).unwrap().unwrap();
        assert!(intent.signed.is_none());
        assert_eq!(intent.source_revision.seq, 7);
    }
    let revisions = store.revisions(7, run.fixture).unwrap();
    let row = flashpoint_keeper::events::decode_normalized(&revisions[5]).unwrap();
    assert_eq!(row.ts, run.start_ms + manifest.delivery_elapsed_ms(3_300_000).unwrap());
    assert_eq!(manifest.config(run.fixture).ttl_ms, 300_000);
}

#[test]
fn admission_and_manifest_aliases_cannot_relabel_a_run() {
    let scratch = Scratch::new();
    let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
    let mut changed_manifest = manifest.clone();
    changed_manifest.archive_digest[0] ^= 1;
    assert!(store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &changed_manifest,
            &start(&changed_manifest, 1, "digest-alias"),
            || Ok(NOW)
        )
        .is_err());
    let mut changed_manifest = manifest.clone();
    changed_manifest.match_id = "different-match".into();
    assert!(store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &changed_manifest,
            &start(&changed_manifest, 1, "match-alias"),
            || Ok(NOW)
        )
        .is_err());
    let mut changed_bindings = profile.bindings().clone();
    changed_bindings.genesis[0] ^= 1;
    let changed_profile = DevnetProfile::new(changed_bindings).unwrap();
    assert!(store
        .start_demo_run(
            &policy,
            &principal,
            &changed_profile,
            &context,
            &manifest,
            &start(&manifest, 1, "chain-alias"),
            || Ok(NOW)
        )
        .is_err());
    assert!(store.demo_run(1).unwrap().is_none());
}

#[test]
fn request_grammar_and_run_quota_are_bounded_before_allocation() {
    let scratch = Scratch::new();
    let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
    for request_id in [
        "",
        "bad/request",
        "white space",
        "request\n",
        &"x".repeat(81),
    ] {
        assert!(store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &start(&manifest, 1, request_id),
                || Ok(NOW)
            )
            .is_err());
    }
    for changed in 0..3 {
        let mut request = start(&manifest, 1, "invalid");
        match changed {
            0 => request.run_id = 0,
            1 => request.expected_cursor = 1,
            _ => request.consent_version = 2,
        }
        assert!(store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &request,
                || Ok(NOW)
            )
            .is_err());
    }
    assert!(store.demo_run(1).unwrap().is_none());
    for run_id in 1..=100 {
        store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &start(&manifest, run_id, &format!("start-{run_id}")),
                || Ok(NOW),
            )
            .unwrap();
    }
    assert_eq!(
        store.start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 101, "over-quota"),
            || Ok(NOW)
        ),
        Err(DemoControlError::Unavailable)
    );
    assert!(store.demo_run(101).unwrap().is_none());
}

#[test]
fn concurrent_same_cursor_requests_commit_exactly_one_prefix() {
    let scratch = Scratch::new();
    let (mut store, policy, _, token, principal, profile, context, manifest) = setup(&scratch);
    let run = store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 1, "start"),
            || Ok(NOW),
        )
        .unwrap();
    let principals = [
        store.authenticate_wallet(&policy, &token, NOW).unwrap(),
        store.authenticate_wallet(&policy, &token, NOW).unwrap(),
    ];
    let store = Arc::new(Mutex::new(store));
    let policy = Arc::new(policy);
    let profile = Arc::new(profile);
    let context = Arc::new(context);
    let manifest = Arc::new(manifest);
    let barrier = Arc::new(Barrier::new(2));
    let snapshot = Arc::new(observed(&manifest, run.fixture, run.start_ms, 3, 100));
    let workers: Vec<_> = principals
        .into_iter()
        .enumerate()
        .map(|(index, principal)| {
            let store = Arc::clone(&store);
            let policy = Arc::clone(&policy);
            let profile = Arc::clone(&profile);
            let context = Arc::clone(&context);
            let manifest = Arc::clone(&manifest);
            let barrier = Arc::clone(&barrier);
            let snapshot = Arc::clone(&snapshot);
            std::thread::spawn(move || {
                barrier.wait();
                store.lock().unwrap().advance_demo_run(
                    &policy,
                    &principal,
                    profile.as_ref(),
                    &context,
                    &manifest,
                    &advance(1, &format!("concurrent-{index}"), 0, 3),
                    &snapshot,
                    PLANNER,
                    || Ok(NOW),
                )
            })
        })
        .collect();
    let outcomes: Vec<_> = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect();
    assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| **outcome == Err(DemoControlError::Conflict))
            .count(),
        1
    );
    let store = store.lock().unwrap();
    assert_eq!(store.demo_run(1).unwrap().unwrap().cursor, 3);
    assert_eq!(store.revisions(7, run.fixture).unwrap().len(), 3);
}

#[test]
fn retry_metadata_cannot_invent_a_typed_outbox_intent() {
    let scratch = Scratch::new();
    let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
    let request = start(&manifest, 1, "start");
    let original = store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &request,
            || Ok(NOW),
        )
        .unwrap();
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    let (key, bytes): (String, Vec<u8>) = conn
        .query_row(
            "SELECT key,value FROM meta WHERE key GLOB 'demo_control.v1:request:*'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains("\"intent_ids\":[]"));
    let invented = format!(
        "\"intent_ids\":[{}]",
        serde_json::to_string(&[42u8; 32]).unwrap()
    );
    let altered = text.replace("\"intent_ids\":[]", &invented);
    conn.execute(
        "UPDATE meta SET value=?2 WHERE key=?1",
        rusqlite::params![key, altered.as_bytes()],
    )
    .unwrap();
    drop(conn);
    assert_eq!(
        store.start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &request,
            || Ok(NOW)
        ),
        Err(DemoControlError::Unavailable)
    );
    assert_eq!(store.demo_run(1).unwrap().unwrap(), original);
    assert!(store.eligible_intents().unwrap().is_empty());
}

#[test]
fn preflight_uses_same_causal_owner_clock_and_profile_without_writes() {
    let scratch = Scratch::new();
    let (mut store, policy, wallet, _, principal, profile, context, manifest) = setup(&scratch);
    let run = store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 1, "start"),
            || Ok(NOW),
        )
        .unwrap();
    assert!(store
        .preview_demo_advance(1, &manifest, &profile, &context, 7)
        .is_err());
    assert!(store
        .preview_demo_advance(1, &manifest, &profile, &context, 0)
        .is_err());
    assert!(store
        .preview_demo_advance(1, &manifest, &profile, &context, 13)
        .is_err());
    let (profile, context) = admitted(wallet.pubkey().to_bytes(), 101, NOW as i64 + delivered_s(3_301));
    let prospective = store
        .preview_demo_advance(1, &manifest, &profile, &context, 7)
        .unwrap();
    assert_eq!(prospective.cursor, 7);
    assert!(!prospective.markets.is_empty());
    assert_eq!(store.demo_run(1).unwrap().unwrap(), run);
    assert!(store.revisions(7, run.fixture).unwrap().is_empty());
    let mut bindings = profile.bindings().clone();
    bindings.elf_digest[0] ^= 1;
    let changed_profile = DevnetProfile::new(bindings).unwrap();
    assert!(store
        .preview_demo_advance(1, &manifest, &changed_profile, &context, 7)
        .is_err());
    let snapshot = observed(&manifest, run.fixture, run.start_ms, 7, 101);
    let output = store
        .advance_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &advance(1, "advance", 0, 7),
            &snapshot,
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    assert_eq!(output.desired, Some(prospective));
}

struct LifecycleFixture {
    scratch: Scratch,
    store: Store,
    policy: ServerAuthPolicy,
    wallet: Keypair,
    token: String,
    principal: VerifiedWalletPrincipal,
    profile: DevnetProfile,
    manifest: Manifest,
    bank: flashpoint_keeper::reconcile::AdmittedDemoSnapshot,
    intent: [u8; 32],
}

#[test]
fn original_planning_input_is_atomic_with_new_demo_outbox() {
    let f = LifecycleFixture::new(true);
    let db = rusqlite::Connection::open(f.scratch.db()).unwrap();
    let key = format!(
        "planning_input:{}",
        f.intent
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    let retained: i64 = db
        .query_row(
            "SELECT count(*) FROM meta WHERE key=?1 AND typeof(value)='blob' AND length(value)>0",
            [key],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(retained, 1, "ORIGINAL_PLANNING_INPUT_REQUIRED");
}
impl LifecycleFixture {
    fn new(single_wallet: bool) -> Self {
        use flashpoint_keeper::reconcile::{
            demo_snapshot_keys, prove_demo_snapshot, ReconcileRequest,
        };
        let scratch = Scratch::new();
        let mut store = Store::open(scratch.db()).unwrap();
        store
            .bind_chain(GENESIS, market_client::ID.to_bytes())
            .unwrap();
        let policy = ServerAuthPolicy::public_behind_edge(
            "https://demo.flashpoint.example",
            "demo.flashpoint.example",
            wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
            &store,
        )
        .unwrap();
        let wallet = Keypair::new();
        let (token, principal) = login(&mut store, &policy, &wallet);
        let (profile, mut rows) =
            admitted_rows(wallet.pubkey().to_bytes(), 100, NOW as i64, single_wallet);
        let context = prove_demo_context(&profile, GENESIS, abi_digest(), 10, 11, &rows).unwrap();
        let manifest = manifest();
        let run = store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &start(&manifest, 1, "lifecycle-start"),
                || Ok(NOW),
            )
            .unwrap();
        rows.accounts[5].as_mut().unwrap().data = bincode::serialize(&Clock {
            slot: 100,
            epoch_start_timestamp: 0,
            epoch: 0,
            leader_schedule_epoch: 0,
            unix_timestamp: NOW as i64 + delivered_s(3_301),
        })
        .unwrap();
        let context = prove_demo_context(&profile, GENESIS, abi_digest(), 10, 100, &rows).unwrap();
        let snapshot = observed(&manifest, run.fixture, run.start_ms, 7, 100);
        let run = store
            .advance_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &advance(1, "lifecycle-advance", 0, 7),
                &snapshot,
                PLANNER,
                || Ok(NOW),
            )
            .unwrap();
        let intent = run.intent_ids[0];
        let request = ReconcileRequest {
            genesis: GENESIS,
            source: 7,
            fixture: run.fixture,
            original_terms: run
                .desired
                .as_ref()
                .unwrap()
                .markets
                .iter()
                .map(|market| market.original_terms.clone())
                .collect(),
            persisted_floor: 100,
            observed_floor: 100,
            roles: flashpoint_keeper::reconcile::demo_market_roles(&profile),
        };
        rows.accounts
            .resize(demo_snapshot_keys(&profile, &request).unwrap().len(), None);
        let bank =
            prove_demo_snapshot(&profile, GENESIS, abi_digest(), 10, 100, &request, &rows).unwrap();
        Self {
            scratch,
            store,
            policy,
            wallet,
            token,
            principal,
            profile,
            manifest,
            bank,
            intent,
        }
    }
    fn bank_at(
        &self,
        slot: u64,
        unix_seconds: i64,
    ) -> flashpoint_keeper::reconcile::AdmittedDemoSnapshot {
        use flashpoint_keeper::reconcile::{
            demo_snapshot_keys, prove_demo_snapshot, ReconcileRequest,
        };
        let (_, mut rows) =
            admitted_rows(self.wallet.pubkey().to_bytes(), slot, unix_seconds, true);
        let command = flashpoint_keeper::planner::decode_command(
            &self.store.intent(self.intent).unwrap().unwrap().command,
        )
        .unwrap();
        let request = ReconcileRequest {
            genesis: GENESIS,
            source: 7,
            fixture: command.basis.fixture,
            original_terms: self
                .store
                .demo_run(1)
                .unwrap()
                .unwrap()
                .desired
                .as_ref()
                .unwrap()
                .markets
                .iter()
                .map(|market| market.original_terms.clone())
                .collect(),
            persisted_floor: slot,
            observed_floor: slot,
            roles: flashpoint_keeper::reconcile::demo_market_roles(&self.profile),
        };
        rows.accounts.resize(
            demo_snapshot_keys(&self.profile, &request).unwrap().len(),
            None,
        );
        prove_demo_snapshot(
            &self.profile,
            GENESIS,
            abi_digest(),
            10,
            slot,
            &request,
            &rows,
        )
        .unwrap()
    }
    fn request(&self) -> flashpoint_keeper::store::DemoLifecyclePrepareRequest {
        flashpoint_keeper::store::DemoLifecyclePrepareRequest {
            consent_version: 1,
            expected_cursor: 7,
            compute_unit_price_micro_lamports: 17,
        }
    }
    fn latest(&self) -> flashpoint_keeper::rpc::LatestBlockhash {
        flashpoint_keeper::rpc::LatestBlockhash {
            context_slot: 100,
            blockhash: [21; 32],
            last_valid_block_height: 150,
        }
    }
    fn prepare(&mut self) -> flashpoint_keeper::store::DemoLifecyclePreparation {
        self.store
            .prepare_demo_lifecycle(
                &self.policy,
                &self.principal,
                &self.profile,
                &self.manifest,
                1,
                self.intent,
                &self.request(),
                &self.bank,
                &self.latest(),
                20,
                PLANNER,
                || Ok(NOW),
            )
            .unwrap()
    }
    fn wire(&self, preparation: &flashpoint_keeper::store::DemoLifecyclePreparation) -> Vec<u8> {
        let message = preparation.message().unwrap();
        let transaction = solana_transaction::Transaction::new(
            &[&self.wallet],
            message,
            solana_hash::Hash::new_from_array(preparation.blockhash()),
        );
        bincode::serialize(&transaction).unwrap()
    }
}

#[test]
fn e9_separate_config_treasury_uses_admin_creation_and_refund_context() {
    let mut f = LifecycleFixture::new(true);
    let admin = f.wallet.pubkey().to_bytes();
    let treasury = f.profile.bindings().roles.rent_refund_to;
    assert_ne!(treasury, admin);
    let profile_digest = f.profile.digest();
    let preparation = f.prepare();
    let context = preparation.public_context();
    assert_eq!(context.fee_payer, admin);
    assert_eq!(context.creation_payer, admin);
    assert_eq!(context.rent_refund_to, admin);
    assert_eq!(preparation.required_wallets(), &[admin]);
    assert_eq!(
        preparation.message().unwrap().account_keys[0].to_bytes(),
        admin
    );
    assert_eq!(f.profile.bindings().roles.rent_refund_to, treasury);
    assert_eq!(f.profile.digest(), profile_digest);
}

#[test]
fn lifecycle_preparation_is_native_immutable_and_exact_retry_never_refreshes_lifetime() {
    let mut f = LifecycleFixture::new(true);
    let preparation = f.prepare();
    assert_eq!(preparation.version(), 3);
    assert_eq!(preparation.intent_id(), f.intent);
    assert_eq!(preparation.run_id(), 1);
    assert_eq!(preparation.context_slot(), 100);
    assert_eq!(preparation.last_valid_block_height(), 150);
    assert_eq!(
        preparation.message_digest(),
        digest_bytes(&preparation.message().unwrap().serialize())
    );
    let mut latest = f.latest();
    latest.blockhash = [22; 32];
    latest.last_valid_block_height = 999;
    assert_eq!(
        f.store
            .prepare_demo_lifecycle(
                &f.policy,
                &f.principal,
                &f.profile,
                &f.manifest,
                1,
                f.intent,
                &f.request(),
                &f.bank,
                &latest,
                20,
                PLANNER,
                || Ok(NOW)
            )
            .unwrap(),
        preparation
    );
    let mut request = f.request();
    request.compute_unit_price_micro_lamports += 1;
    assert_eq!(
        f.store.prepare_demo_lifecycle(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            &request,
            &f.bank,
            &latest,
            20,
            PLANNER,
            || Ok(NOW)
        ),
        Err(DemoControlError::Conflict)
    );
    assert_eq!(
        f.store
            .demo_lifecycle_tracking(1, f.intent)
            .unwrap()
            .unwrap()
            .preparation,
        preparation
    );
    assert_eq!(
        f.store.prepare_demo_lifecycle(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            &f.request(),
            &f.bank,
            &latest,
            151,
            PLANNER,
            || Ok(NOW)
        ),
        Err(DemoControlError::Unavailable)
    );
}

#[test]
fn lifecycle_single_wallet_roles_and_postcallback_expiry_refuse_before_custody() {
    let mut f = LifecycleFixture::new(false);
    assert_eq!(
        f.store.prepare_demo_lifecycle(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            &f.request(),
            &f.bank,
            &f.latest(),
            20,
            PLANNER,
            || Ok(NOW)
        ),
        Err(DemoControlError::Forbidden)
    );
    let mut f = LifecycleFixture::new(true);
    let expiry = f.principal.expires_at();
    let mut calls = 0;
    assert!(f
        .store
        .prepare_demo_lifecycle(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            &f.request(),
            &f.bank,
            &f.latest(),
            20,
            PLANNER,
            || {
                calls += 1;
                Ok(if calls == 1 { NOW } else { expiry })
            }
        )
        .is_err());
    assert!(f
        .store
        .demo_lifecycle_tracking(1, f.intent)
        .unwrap()
        .is_none());
    assert_eq!(
        f.store.intent(f.intent).unwrap().unwrap().transport,
        flashpoint_keeper::store::TransportState::Planned
    );
}

#[test]
fn lifecycle_signed_unknown_recovery_tracks_original_and_never_replaces_packet() {
    use flashpoint_keeper::store::TransportState;
    let mut f = LifecycleFixture::new(true);
    let preparation = f.prepare();
    let wire = f.wire(&preparation);
    assert!(f
        .store
        .persist_demo_lifecycle_signed(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &wire,
            &f.bank,
            PLANNER,
            || Ok(NOW)
        )
        .unwrap());
    assert!(!f
        .store
        .persist_demo_lifecycle_signed(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &wire,
            &f.bank,
            PLANNER,
            || Ok(NOW)
        )
        .unwrap());
    let attempt = f
        .store
        .begin_demo_lifecycle_attempt(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &f.bank,
            149,
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    assert_eq!(attempt.packet().bytes, wire);
    assert_eq!(
        f.store.intent(f.intent).unwrap().unwrap().transport,
        TransportState::Unknown
    );
    let db = f.scratch.db();
    drop(f.store);
    f.store = Store::open(db).unwrap();
    let tracking = f
        .store
        .demo_lifecycle_tracking(1, f.intent)
        .unwrap()
        .unwrap();
    assert_eq!(tracking.preparation, preparation);
    assert_eq!(tracking.wire_digest, Some(digest_bytes(&wire)));
    assert_eq!(tracking.transport, TransportState::Unknown);
    assert!(tracking.attempted);
    let mut mutated = wire.clone();
    mutated[1] ^= 1;
    assert!(f
        .store
        .persist_demo_lifecycle_signed(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &mutated,
            &f.bank,
            PLANNER,
            || Ok(NOW)
        )
        .is_err());
    assert_eq!(
        f.store
            .intent(f.intent)
            .unwrap()
            .unwrap()
            .signed
            .unwrap()
            .bytes,
        wire
    );
    assert!(f
        .store
        .begin_demo_lifecycle_attempt(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &f.bank,
            151,
            PLANNER,
            || Ok(NOW)
        )
        .is_err());
    f.store.logout_wallet(&f.policy, &f.token, NOW).unwrap();
    assert!(f
        .store
        .begin_demo_lifecycle_attempt(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &f.bank,
            149,
            PLANNER,
            || Ok(NOW)
        )
        .is_err());
    assert_eq!(
        f.store
            .demo_lifecycle_tracking(1, f.intent)
            .unwrap()
            .unwrap()
            .transport,
        TransportState::Unknown
    );
}

#[test]
fn lifecycle_source_advance_retains_original_signed_unknown_tracking_and_refuses_attempt() {
    let mut f = LifecycleFixture::new(true);
    let preparation = f.prepare();
    let wire = f.wire(&preparation);
    f.store
        .persist_demo_lifecycle_signed(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &wire,
            &f.bank,
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    f.store
        .begin_demo_lifecycle_attempt(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &f.bank,
            149,
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    let (_, rows) = admitted_rows(f.wallet.pubkey().to_bytes(), 101, NOW as i64 + delivered_s(5_100), true);
    let context = prove_demo_context(&f.profile, GENESIS, abi_digest(), 10, 101, &rows).unwrap();
    let current = f.store.demo_run(1).unwrap().unwrap();
    let snapshot = observed(&f.manifest, current.fixture, current.start_ms, 8, 101);
    f.store
        .advance_demo_run(
            &f.policy,
            &f.principal,
            &f.profile,
            &context,
            &f.manifest,
            &advance(1, "after-signed", 7, 8),
            &snapshot,
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    let original = f
        .store
        .demo_lifecycle_tracking(1, f.intent)
        .unwrap()
        .unwrap();
    assert_eq!(original.preparation, preparation);
    assert_eq!(
        original.transport,
        flashpoint_keeper::store::TransportState::Unknown
    );
    assert_eq!(original.wire_digest, Some(digest_bytes(&wire)));
    assert!(!original.currently_eligible);
    assert!(f
        .store
        .begin_demo_lifecycle_attempt(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &f.bank,
            149,
            PLANNER,
            || Ok(NOW)
        )
        .is_err());
    assert_eq!(
        f.store
            .intent(f.intent)
            .unwrap()
            .unwrap()
            .signed
            .unwrap()
            .bytes,
        wire
    );
}

#[test]
fn lifecycle_postcallback_expiry_rolls_back_signed_custody_and_attempt() {
    let mut f = LifecycleFixture::new(true);
    let preparation = f.prepare();
    let wire = f.wire(&preparation);
    let expiry = f.principal.expires_at();
    let mut calls = 0;
    assert!(f
        .store
        .persist_demo_lifecycle_signed(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &wire,
            &f.bank,
            PLANNER,
            || {
                calls += 1;
                Ok(if calls == 1 { NOW } else { expiry })
            }
        )
        .is_err());
    assert!(f.store.intent(f.intent).unwrap().unwrap().signed.is_none());
    f.store
        .persist_demo_lifecycle_signed(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &wire,
            &f.bank,
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    let mut calls = 0;
    assert!(f
        .store
        .begin_demo_lifecycle_attempt(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &f.bank,
            149,
            PLANNER,
            || {
                calls += 1;
                Ok(if calls == 1 { NOW } else { expiry })
            }
        )
        .is_err());
    let intent = f.store.intent(f.intent).unwrap().unwrap();
    assert_eq!(
        intent.transport,
        flashpoint_keeper::store::TransportState::Signed
    );
    assert!(!intent.attempted);
}

#[test]
fn lifecycle_preparation_quota_does_not_evict_or_allocate_another_journal() {
    let mut f = LifecycleFixture::new(true);
    let conn = rusqlite::Connection::open(f.scratch.db()).unwrap();
    for n in 0..100u64 {
        conn.execute(
            "INSERT INTO meta(key,value) VALUES(?1,?2)",
            rusqlite::params![
                format!("demo_control.v1:preparation:{:016x}:{:064x}", 1, n),
                b"{}".as_slice()
            ],
        )
        .unwrap();
    }
    assert_eq!(
        f.store.prepare_demo_lifecycle(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            &f.request(),
            &f.bank,
            &f.latest(),
            20,
            PLANNER,
            || Ok(NOW)
        ),
        Err(DemoControlError::Unavailable)
    );
    assert_eq!(
        conn.query_row(
            "SELECT count(*) FROM meta WHERE key GLOB 'demo_control.v1:preparation:*'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        100
    );
    assert!(f.store.intent(f.intent).unwrap().unwrap().signed.is_none());
}

#[test]
fn lifecycle_wallet_wait_new_bank_preserves_original_blockhash_context_and_wire() {
    let mut f = LifecycleFixture::new(true);
    let preparation = f.prepare();
    let wire = f.wire(&preparation);
    f.store.advance_context_floor(101).unwrap();
    let bank = f.bank_at(101, NOW as i64 + delivered_s(3_301) + 1);
    assert!(f
        .store
        .persist_demo_lifecycle_signed(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &wire,
            &bank,
            PLANNER,
            || Ok(NOW)
        )
        .unwrap());
    let stored = f.store.intent(f.intent).unwrap().unwrap().signed.unwrap();
    assert_eq!(stored.context_slot, preparation.context_slot());
    assert_eq!(stored.context_slot, 100);
    assert_eq!(stored.bytes, wire);
    assert_eq!(f.store.context_floor().unwrap(), 101);
    let attempt = f
        .store
        .begin_demo_lifecycle_attempt(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &bank,
            149,
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    assert_eq!(attempt.min_context_slot(), 101);
    assert_eq!(attempt.packet().context_slot, 100);
    assert_eq!(
        f.store
            .demo_lifecycle_tracking(1, f.intent)
            .unwrap()
            .unwrap()
            .preparation,
        preparation
    );
}

#[test]
fn lifecycle_create_preparation_uses_native_clock_inclusive_first_cause_ttl() {
    for (elapsed_seconds, allowed) in [(delivered_s(3_300) + 300, true), (delivered_s(3_300) + 301, false)] {
        let mut f = LifecycleFixture::new(true);
        let bank = f.bank_at(101, NOW as i64 + elapsed_seconds);
        let latest = flashpoint_keeper::rpc::LatestBlockhash {
            context_slot: 101,
            ..f.latest()
        };
        let result = f.store.prepare_demo_lifecycle(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            &f.request(),
            &bank,
            &latest,
            20,
            PLANNER,
            || Ok(NOW),
        );
        assert_eq!(result.is_ok(), allowed, "elapsed seconds {elapsed_seconds}");
        if !allowed {
            assert!(f
                .store
                .demo_lifecycle_tracking(1, f.intent)
                .unwrap()
                .is_none());
            assert!(f.store.intent(f.intent).unwrap().unwrap().signed.is_none());
            assert_eq!(f.store.context_floor().unwrap(), 100);
        }
    }
}

#[test]
fn lifecycle_wallet_delay_cannot_persist_stale_create_with_unchanged_cursor() {
    let mut f = LifecycleFixture::new(true);
    let preparation = f.prepare();
    let wire = f.wire(&preparation);
    let bank = f.bank_at(101, NOW as i64 + delivered_s(3_300) + 301);
    assert!(f
        .store
        .persist_demo_lifecycle_signed(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &wire,
            &bank,
            PLANNER,
            || Ok(NOW),
        )
        .is_err());
    assert!(f.store.intent(f.intent).unwrap().unwrap().signed.is_none());
    assert_eq!(f.store.context_floor().unwrap(), 100);
    assert_eq!(
        f.store
            .demo_lifecycle_tracking(1, f.intent)
            .unwrap()
            .unwrap()
            .preparation,
        preparation
    );
}

#[test]
fn lifecycle_stale_signed_and_unknown_create_preserve_custody_without_attempt() {
    for previously_attempted in [false, true] {
        let mut f = LifecycleFixture::new(true);
        let preparation = f.prepare();
        let wire = f.wire(&preparation);
        f.store
            .persist_demo_lifecycle_signed(
                &f.policy,
                &f.principal,
                &f.profile,
                &f.manifest,
                1,
                f.intent,
                preparation.id(),
                &wire,
                &f.bank,
                PLANNER,
                || Ok(NOW),
            )
            .unwrap();
        if previously_attempted {
            f.store
                .begin_demo_lifecycle_attempt(
                    &f.policy,
                    &f.principal,
                    &f.profile,
                    &f.manifest,
                    1,
                    f.intent,
                    preparation.id(),
                    &f.bank,
                    149,
                    PLANNER,
                    || Ok(NOW),
                )
                .unwrap();
        }
        let original = f.store.intent(f.intent).unwrap().unwrap();
        let bank = f.bank_at(101, NOW as i64 + delivered_s(3_300) + 301);
        assert!(f
            .store
            .begin_demo_lifecycle_attempt(
                &f.policy,
                &f.principal,
                &f.profile,
                &f.manifest,
                1,
                f.intent,
                preparation.id(),
                &bank,
                149,
                PLANNER,
                || Ok(NOW),
            )
            .is_err());
        assert_eq!(f.store.intent(f.intent).unwrap().unwrap(), original);
        assert_eq!(f.store.context_floor().unwrap(), 100);
        let tracking = f
            .store
            .demo_lifecycle_tracking(1, f.intent)
            .unwrap()
            .unwrap();
        assert_eq!(tracking.preparation, preparation);
        assert_eq!(tracking.wire_digest, Some(digest_bytes(&wire)));
        assert_eq!(tracking.attempted, previously_attempted);
    }
}

#[test]
fn advance_uses_native_clock_without_refreshing_old_creation_cause() {
    let scratch = Scratch::new();
    let (mut store, policy, wallet, _, principal, profile, context, manifest) = setup(&scratch);
    let run = store
        .start_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &start(&manifest, 1, "native-clock-start"),
            || Ok(NOW),
        )
        .unwrap();
    let (_, rows) = admitted_rows(wallet.pubkey().to_bytes(), 101, NOW as i64 + delivered_s(3_300) + 301, false);
    let context = prove_demo_context(&profile, GENESIS, abi_digest(), 10, 101, &rows).unwrap();
    let snapshot = observed(&manifest, run.fixture, run.start_ms, 7, 101);
    let outcome = store
        .advance_demo_run(
            &policy,
            &principal,
            &profile,
            &context,
            &manifest,
            &advance(1, "native-clock-late", 0, 7),
            &snapshot,
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    assert_eq!(outcome.cursor, 7);
    assert!(outcome.intent_ids.is_empty());
    assert!(store.eligible_intents().unwrap().is_empty());
}

#[test]
fn protected_feedback_refresh_rolls_back_expired_auth_and_retains_stale_signed_custody() {
    use flashpoint_keeper::store::SourceEligibility;
    let mut f = LifecycleFixture::new(true);
    let preparation = f.prepare();
    let wire = f.wire(&preparation);
    f.store
        .persist_demo_lifecycle_signed(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            f.intent,
            preparation.id(),
            &wire,
            &f.bank,
            PLANNER,
            || Ok(NOW),
        )
        .unwrap();
    let original = f.store.intent(f.intent).unwrap().unwrap();
    let run = f.store.demo_run(1).unwrap().unwrap();
    let overlay = f.store.runtime_overlay(7, run.fixture).unwrap();
    let bank = f.bank_at(101, NOW as i64 + delivered_s(3_300) + 301);
    let expiry = f.principal.expires_at();
    let mut calls = 0;
    assert!(f
        .store
        .refresh_demo_feedback(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            &bank,
            PLANNER,
            || {
                calls += 1;
                Ok(if calls == 1 { NOW } else { expiry })
            },
        )
        .is_err());
    assert_eq!(f.store.intent(f.intent).unwrap().unwrap(), original);
    assert_eq!(f.store.runtime_overlay(7, run.fixture).unwrap(), overlay);
    assert_eq!(f.store.context_floor().unwrap(), 100);
    assert_eq!(f.store.demo_run(1).unwrap().unwrap(), run);
    assert_eq!(f.store.source_fault(7, run.fixture).unwrap(), None);
    assert!(f
        .store
        .refresh_demo_feedback(
            &f.policy,
            &f.principal,
            &f.profile,
            &f.manifest,
            1,
            &bank,
            PLANNER,
            || Ok(NOW),
        )
        .unwrap());
    let stale = f.store.intent(f.intent).unwrap().unwrap();
    assert!(matches!(
        stale.eligibility,
        SourceEligibility::Quarantined { .. }
    ));
    assert_eq!(stale.command, original.command);
    assert_eq!(stale.signed, original.signed);
    assert_eq!(stale.transport, original.transport);
    assert_eq!(stale.attempted, original.attempted);
    assert!(f.store.eligible_intents().unwrap().is_empty());
    assert_eq!(f.store.context_floor().unwrap(), 101);
    let tracking = f
        .store
        .demo_lifecycle_tracking(1, f.intent)
        .unwrap()
        .unwrap();
    assert_eq!(tracking.preparation, preparation);
    assert_eq!(tracking.wire_digest, Some(digest_bytes(&wire)));
    assert!(!tracking.currently_eligible);
    assert_eq!(f.store.source_fault(7, run.fixture).unwrap(), None);
}
// BEGIN FP005 C6BN RUN SNAPSHOT INTEGRATION CONTROLS.
mod c6bn_capture_controls {
    use super::*;
    use flashpoint_keeper::{
        reconcile::DemoProfile,
        store::{
            DemoControlResult, DemoRunOutcome, FeedbackEffects, FinalizedFeedback, Intent,
            IntentDraft, NormalizedRevision, Observation, SignedSubmission, SourceAnchor,
            SourceEligibility, TransportState,
        },
    };
    const REQUIRED: &str = "SOURCE_STORE_CAPTURE_REQUIRED";
    #[derive(Debug, Clone, PartialEq)]
    struct MissingSnapshot;
    impl MissingSnapshot {
        fn run(&self) -> &DemoRunOutcome {
            unreachable!()
        }
        fn projection(&self) -> Option<&Projection> {
            unreachable!()
        }
        fn revisions(&self) -> &[NormalizedRevision] {
            unreachable!()
        }
        fn intents(&self) -> &[Intent] {
            unreachable!()
        }
    }
    trait CaptureFallback {
        fn capture_demo_run(
            &mut self,
            _: u64,
            _: &Manifest,
            _: &(impl DemoProfile + ?Sized),
        ) -> DemoControlResult<MissingSnapshot> {
            Err(DemoControlError::Unavailable)
        }
    }
    impl CaptureFallback for Store {}
    fn hidden(store: &mut Store, fixture: u64) -> [u8; 32] {
        let projection = store.projection(7, fixture).unwrap().unwrap();
        let original = store
            .eligible_intents()
            .unwrap()
            .into_iter()
            .find(|i| i.source_revision.fixture == fixture)
            .unwrap();
        let mut command = flashpoint_keeper::planner::decode_command(&original.command).unwrap();
        command.basis.context_slot = 101;
        let id = flashpoint_keeper::planner::command_id(&command).unwrap();
        assert_ne!(id, original.id);
        let command = flashpoint_keeper::planner::encode_command(&command).unwrap();
        let runtime = store.runtime_overlay(7, fixture).unwrap().unwrap();
        let mut selected = flashpoint_keeper::planner::decode_overlay(&runtime.bytes).unwrap();
        assert_eq!(
            selected.snapshot,
            flashpoint_keeper::planner::decode_snapshot(&runtime.basis.snapshot).unwrap()
        );
        assert_eq!(selected.snapshot.context_slot, runtime.basis.context_slot);
        selected.snapshot.context_slot = 101;
        let snapshot = flashpoint_keeper::planner::encode_snapshot(&selected.snapshot).unwrap();
        let overlay = serde_json::to_vec(&selected).unwrap();
        assert_eq!(
            flashpoint_keeper::planner::decode_overlay(&overlay).unwrap(),
            selected
        );
        let mut feedback = FinalizedFeedback {
            genesis: GENESIS,
            program: market_client::ID.to_bytes(),
            source_anchor: SourceAnchor {
                cursor: projection.cursor,
                projection_digest: projection.digest,
            },
            context_slot: 101,
            snapshot_digest: digest_bytes(&snapshot),
            snapshot,
        };
        assert!(store
            .apply_chain_feedback(&feedback, |_| Ok(FeedbackEffects {
                overlay: overlay.clone(),
                overlay_digest: digest_bytes(&overlay),
                intents: vec![IntentDraft {
                    id,
                    command,
                    causal_digest: projection.digest
                }],
                quarantine: vec![],
                observations: vec![]
            }))
            .unwrap());
        feedback.context_slot = 102;
        selected.snapshot.context_slot = 102;
        feedback.snapshot =
            flashpoint_keeper::planner::encode_snapshot(&selected.snapshot).unwrap();
        feedback.snapshot_digest = digest_bytes(&feedback.snapshot);
        let overlay = serde_json::to_vec(&selected).unwrap();
        assert_eq!(
            flashpoint_keeper::planner::decode_overlay(&overlay).unwrap(),
            selected
        );
        assert!(store
            .apply_chain_feedback(&feedback, |_| Ok(FeedbackEffects {
                overlay: overlay.clone(),
                overlay_digest: digest_bytes(&overlay),
                intents: vec![],
                quarantine: vec![id],
                observations: vec![]
            }))
            .unwrap());
        assert!(matches!(
            store.intent(id).unwrap().unwrap().eligibility,
            SourceEligibility::Quarantined { .. }
        ));
        id
    }
    fn shared(
        scratch: &Scratch,
        wallet: &Keypair,
    ) -> (
        Store,
        ServerAuthPolicy,
        VerifiedWalletPrincipal,
        DevnetProfile,
        AdmittedDemoContext,
        Manifest,
    ) {
        let mut store = Store::open(scratch.db()).unwrap();
        store
            .bind_chain(GENESIS, market_client::ID.to_bytes())
            .unwrap();
        let policy = ServerAuthPolicy::public_behind_edge(
            "https://demo.flashpoint.example",
            "demo.flashpoint.example",
            wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
            &store,
        )
        .unwrap();
        let (_, principal) = login(&mut store, &policy, wallet);
        let (profile, context) = admitted(wallet.pubkey().to_bytes(), 100, NOW as i64);
        let manifest = manifest();
        let run = store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &start(&manifest, 1, "start"),
                || Ok(NOW),
            )
            .unwrap();
        let (_, context) = admitted(wallet.pubkey().to_bytes(), 100, NOW as i64 + delivered_s(3_301));
        store
            .advance_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &advance(1, "advance", 0, 7),
                &observed(&manifest, run.fixture, run.start_ms, 7, 100),
                PLANNER,
                || Ok(NOW),
            )
            .unwrap();
        (store, policy, principal, profile, context, manifest)
    }
    #[test]
    fn source_capture_cursor_zero() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        let run = store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &start(&manifest, 1, "zero"),
                || Ok(NOW),
            )
            .unwrap();
        let snapshot = store
            .capture_demo_run(1, &manifest, &profile)
            .expect(REQUIRED);
        assert_eq!(snapshot.run(), &run);
        assert!(snapshot.projection().is_none());
        assert!(snapshot.revisions().is_empty());
        assert!(snapshot.intents().is_empty());
        assert_eq!(
            snapshot,
            store.capture_demo_run(1, &manifest, &profile).unwrap()
        );
        drop(store);
        let mut store = Store::open(scratch.db()).unwrap();
        assert_eq!(
            snapshot,
            store.capture_demo_run(1, &manifest, &profile).unwrap()
        );
    }
    #[test]
    fn source_capture_full_prefix_without_market() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        let run = store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &start(&manifest, 1, "prefix"),
                || Ok(NOW),
            )
            .unwrap();
        let before = store
            .capture_demo_run(1, &manifest, &profile)
            .expect(REQUIRED);
        let outcome = store
            .advance_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &advance(1, "first-three", 0, 3),
                &observed(&manifest, run.fixture, run.start_ms, 3, 100),
                PLANNER,
                || Ok(NOW),
            )
            .unwrap();
        assert!(outcome.desired.as_ref().unwrap().markets.is_empty());
        let snapshot = store.capture_demo_run(1, &manifest, &profile).unwrap();
        assert_ne!(before, snapshot);
        assert_eq!(snapshot.run(), &outcome);
        assert_eq!(
            snapshot.revisions(),
            store.revisions(7, run.fixture).unwrap().as_slice()
        );
        assert_eq!(snapshot.revisions().len(), 3);
        assert_eq!(
            snapshot.projection(),
            store.projection(7, run.fixture).unwrap().as_ref()
        );
        assert!(snapshot.intents().is_empty());
    }
    #[test]
    fn source_capture_namespace_isolation() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &start(&manifest, 1, "one"),
                || Ok(NOW),
            )
            .unwrap();
        let first = store
            .capture_demo_run(1, &manifest, &profile)
            .expect(REQUIRED);
        let other_start = start(&manifest, 2, "two");
        let other_advance = advance(2, "other-prefix", 0, 3);
        // Derive the two identities and payloads from public inputs before either action.
        let hex = |bytes: &[u8]| {
            bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>()
        };
        let request_identity = |run_id: u64, request_id: &str| {
            let mut exclusion = b"flashpoint-demo-request-exclusion/v1\0".to_vec();
            exclusion.extend_from_slice(&principal.wallet().to_bytes());
            exclusion.extend_from_slice(&principal.genesis());
            exclusion.extend_from_slice(&principal.program().to_bytes());
            exclusion.extend_from_slice(request_id.as_bytes());
            let exclusion = digest_bytes(&exclusion);
            let mut exact = b"flashpoint-demo-request-key/v1\0".to_vec();
            exact.extend_from_slice(&exclusion);
            exact.extend_from_slice(&run_id.to_be_bytes());
            let exact = digest_bytes(&exact);
            (
                format!("demo_control.v1:request:{}", hex(&exact)),
                format!("demo_control.v1:guard:{}", hex(&exclusion)),
                exact,
            )
        };
        let expected_new = [
            (
                request_identity(2, &other_start.request_id),
                digest_bytes(
                    &serde_json::to_vec(&(1u16, "start", profile.digest(), &other_start)).unwrap(),
                ),
                0u64,
            ),
            (
                request_identity(2, &other_advance.request_id),
                digest_bytes(
                    &serde_json::to_vec(&(1u16, "advance", profile.digest(), &other_advance)).unwrap(),
                ),
                3u64,
            ),
        ];
        let other = store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &other_start,
                || Ok(NOW),
            )
            .unwrap();
        let floor = store.context_floor().unwrap();
        store
            .advance_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &other_advance,
                &observed(&manifest, other.fixture, other.start_ms, 3, 100),
                PLANNER,
                || Ok(NOW),
            )
            .unwrap();
        assert_eq!(store.context_floor().unwrap(), floor);
        let current = store.capture_demo_run(1, &manifest, &profile).unwrap();
        assert_eq!(first.run(), current.run());
        assert_eq!(first.projection(), current.projection());
        assert_eq!(first.revisions(), current.revisions());
        assert_eq!(first.intents(), current.intents());
        assert_eq!(first.stored_run_bytes(), current.stored_run_bytes());
        assert_eq!(first.runtime_overlay(), current.runtime_overlay());
        assert_eq!(first.fault_marker(), current.fault_marker());
        assert_eq!(first.source_fault(), current.source_fault());
        assert_eq!(first.context_floor(), current.context_floor());
        assert_eq!(first.intent_rows(), current.intent_rows());
        assert_eq!(first.intent_column_names(), current.intent_column_names());
        assert_eq!(first.planning_inputs(), current.planning_inputs());

        // The global census changes by exactly these foreign requests, preserving old bytes.
        assert_eq!(
            current.request_records().len(),
            first.request_records().len() + 2
        );
        assert_eq!(
            current.guard_records().len(),
            first.guard_records().len() + 2
        );
        for record in first.request_records() {
            assert!(current.request_records().contains(record));
        }
        let mut request_keys = first
            .request_records()
            .iter()
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        let mut guards = first.guard_records().to_vec();
        for ((request_key, guard_key, exact), payload_digest, cursor) in &expected_new {
            request_keys.push(request_key.clone());
            guards.push((guard_key.clone(), exact.to_vec()));
            let (_, bytes) = current
                .request_records()
                .iter()
                .find(|(key, _)| key == request_key)
                .unwrap();
            let record: serde_json::Value = serde_json::from_slice(bytes).unwrap();
            assert_eq!(record["version"], serde_json::json!(1));
            assert_eq!(
                record["payload_digest"],
                serde_json::to_value(payload_digest).unwrap()
            );
            let outcome: flashpoint_keeper::store::DemoRunOutcome =
                serde_json::from_value(record["outcome"].clone()).unwrap();
            assert_eq!(outcome.run_id, 2);
            assert_eq!(outcome.fixture, other.fixture);
            assert_eq!(outcome.source_digest, manifest.archive_digest);
            assert_eq!(outcome.profile_digest, profile.digest());
            assert_eq!(outcome.cursor, *cursor);
        }
        request_keys.sort();
        guards.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            current.request_records().iter()
                .map(|(key, _)| key.clone()).collect::<Vec<_>>(),
            request_keys
        );
        assert_eq!(current.guard_records(), guards.as_slice());
        for records in [current.request_records(), current.guard_records()] {
            assert!(records.windows(2).all(|pair| pair[0].0 < pair[1].0));
        }
        assert_ne!(first, current);
        let second = store.capture_demo_run(2, &manifest, &profile).unwrap();
        assert_ne!(first, second);
        assert_eq!(second.run().run_id, 2);
        assert_eq!(second.run().fixture, other.fixture);
        assert_eq!(second.revisions().len(), 3);
        assert_eq!(current.request_records(), second.request_records());
        assert_eq!(current.guard_records(), second.guard_records());
    }
    #[test]
    fn source_capture_all_hidden_intents() {
        let mut f = LifecycleFixture::new(true);
        let before = f
            .store
            .capture_demo_run(1, &f.manifest, &f.profile)
            .expect(REQUIRED);
        assert!(!before.intents().is_empty());
        let id = hidden(&mut f.store, before.run().fixture);
        assert!(!f
            .store
            .demo_run(1)
            .unwrap()
            .unwrap()
            .intent_ids
            .contains(&id));
        assert!(!f
            .store
            .eligible_intents()
            .unwrap()
            .iter()
            .any(|i| i.id == id));
        let snapshot = f
            .store
            .capture_demo_run(1, &f.manifest, &f.profile)
            .unwrap();
        assert_eq!(snapshot.intents().len(), before.intents().len() + 1);
        assert_eq!(
            snapshot.intents().iter().find(|i| i.id == id),
            f.store.intent(id).unwrap().as_ref()
        );
        assert_ne!(before, snapshot);
        let packet = SignedSubmission {
            bytes: vec![71],
            signature: [72; 64],
            blockhash: [73; 32],
            last_valid_block_height: 150,
            context_slot: 102,
        };
        f.store.persist_signed(f.intent, &packet).unwrap();
        f.store.begin_attempt(f.intent).unwrap();
        let attempted = f
            .store
            .capture_demo_run(1, &f.manifest, &f.profile)
            .unwrap();
        assert!(f.store
            .record_observation(
                f.intent,
                Observation::FinalizedSuccess { context_slot: 102 },
            )
            .is_err(), "PROTECTED_SCALAR_FINALIZED_REQUIRES_NATIVE_RECEIPT");
        assert_eq!(attempted, f.store
            .capture_demo_run(1, &f.manifest, &f.profile).unwrap());
        f.store.record_observation(
            f.intent, Observation::Pending { context_slot: 102 },
        ).unwrap();
        let observed = f
            .store
            .capture_demo_run(1, &f.manifest, &f.profile)
            .unwrap();
        assert!(observed
            .intents()
            .iter()
            .any(|i| i.id == f.intent && i.transport == TransportState::ObservedPending));
        assert_eq!(observed.intents().len(), snapshot.intents().len());
        assert!(observed.intents().iter().any(|i| i.id == id));
        assert_ne!(attempted, observed);
    }
    #[test]
    fn source_capture_private_expiry_history() {
        let a = Scratch::new();
        let b = Scratch::new();
        let wallet = Keypair::new();
        let (mut left, _, _, profile, _, manifest) = shared(&a, &wallet);
        let (mut right, _, _, right_profile, _, right_manifest) = shared(&b, &wallet);
        let baseline = left
            .capture_demo_run(1, &manifest, &profile)
            .expect(REQUIRED);
        assert_eq!(
            baseline,
            right
                .capture_demo_run(1, &right_manifest, &right_profile)
                .expect(REQUIRED)
        );
        let id = baseline.run().intent_ids[0];
        let packet = SignedSubmission {
            bytes: vec![41],
            signature: [42; 64],
            blockhash: [43; 32],
            last_valid_block_height: 150,
            context_slot: 100,
        };
        left.persist_signed(id, &packet).unwrap();
        right.persist_signed(id, &packet).unwrap();
        left.record_observation(
            id,
            Observation::Conflict {
                context_slot: 101,
                reason: "same conflict".into(),
            },
        )
        .unwrap();
        right
            .record_observation(id, Observation::ExpiredUnresolved { context_slot: 100 })
            .unwrap();
        right
            .record_observation(
                id,
                Observation::Conflict {
                    context_slot: 101,
                    reason: "same conflict".into(),
                },
            )
            .unwrap();
        assert_eq!(left.intent(id).unwrap(), right.intent(id).unwrap());
        assert_eq!(
            left.context_floor().unwrap(),
            right.context_floor().unwrap()
        );
        let left = left.capture_demo_run(1, &manifest, &profile).unwrap();
        let right = right
            .capture_demo_run(1, &right_manifest, &right_profile)
            .unwrap();
        assert_eq!(left.run(), right.run());
        assert_eq!(left.revisions(), right.revisions());
        assert_eq!(left.intents(), right.intents());
        assert_ne!(left, right);
    }
    #[test]
    fn source_capture_binding_refusals() {
        let scratch = Scratch::new();
        let (mut store, policy, wallet, _, principal, profile, context, manifest) = setup(&scratch);
        store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &start(&manifest, 1, "binding"),
                || Ok(NOW),
            )
            .unwrap();
        let before = store
            .capture_demo_run(1, &manifest, &profile)
            .expect(REQUIRED);
        let mut changed = manifest.clone();
        changed.archive_digest[0] ^= 1;
        assert!(store.capture_demo_run(1, &changed, &profile).is_err());
        let (wrong, _) = admitted([77; 32], 100, NOW as i64);
        assert!(store.capture_demo_run(1, &manifest, &wrong).is_err());
        assert!(store.capture_demo_run(999, &manifest, &profile).is_err());
        assert!(store.capture_demo_run(0, &manifest, &profile).is_err());
        let (same, _) = admitted(wallet.pubkey().to_bytes(), 100, NOW as i64);
        assert_eq!(same.bindings(), profile.bindings());
        assert_eq!(
            before,
            store.capture_demo_run(1, &manifest, &profile).unwrap()
        );
    }
    #[test]
    fn source_capture_cursor_zero_rollback() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        let run = store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &start(&manifest, 1, "rollback-zero"),
                || Ok(NOW),
            )
            .unwrap();
        let before = store
            .capture_demo_run(1, &manifest, &profile)
            .expect(REQUIRED);
        let request = advance(1, "failed-zero", 0, 3);
        let mut clocks = 0;
        assert!(store
            .advance_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &request,
                &observed(&manifest, run.fixture, run.start_ms, 3, 100),
                PLANNER,
                || {
                    clocks += 1;
                    Ok(if clocks == 1 {
                        NOW
                    } else {
                        principal.expires_at()
                    })
                }
            )
            .is_err());
        assert_eq!(clocks, 2);
        assert_eq!(
            before,
            store.capture_demo_run(1, &manifest, &profile).unwrap()
        );
        assert_eq!(
            store
                .probe_demo_advance_retry(
                    &policy,
                    &principal,
                    &profile,
                    &context,
                    &manifest,
                    &request,
                    || Ok(NOW)
                )
                .unwrap(),
            None
        );
    }
    #[test]
    fn source_capture_populated_rollback() {
        let mut f = LifecycleFixture::new(true);
        let initial = f
            .store
            .capture_demo_run(1, &f.manifest, &f.profile)
            .expect(REQUIRED);
        let id = hidden(&mut f.store, initial.run().fixture);
        f.store.advance_context_floor(102).unwrap();
        let before = f
            .store
            .capture_demo_run(1, &f.manifest, &f.profile)
            .unwrap();
        assert!(before.intents().iter().any(|i| i.id == id));
        assert!(f
            .store
            .runtime_overlay(7, before.run().fixture)
            .unwrap()
            .is_some());
        let (_, rows) = admitted_rows(f.wallet.pubkey().to_bytes(), 102, NOW as i64 + delivered_s(5_101), true);
        let context =
            prove_demo_context(&f.profile, GENESIS, abi_digest(), 10, 102, &rows).unwrap();
        let request = advance(1, "failed-populated", 7, 8);
        let mut clocks = 0;
        assert!(f
            .store
            .advance_demo_run(
                &f.policy,
                &f.principal,
                &f.profile,
                &context,
                &f.manifest,
                &request,
                &observed(
                    &f.manifest,
                    before.run().fixture,
                    before.run().start_ms,
                    8,
                    102
                ),
                PLANNER,
                || {
                    clocks += 1;
                    Ok(if clocks == 1 {
                        NOW
                    } else {
                        f.principal.expires_at()
                    })
                }
            )
            .is_err());
        assert_eq!(clocks, 2);
        assert_eq!(
            before,
            f.store
                .capture_demo_run(1, &f.manifest, &f.profile)
                .unwrap()
        );
        assert_eq!(
            f.store
                .probe_demo_advance_retry(
                    &f.policy,
                    &f.principal,
                    &f.profile,
                    &context,
                    &f.manifest,
                    &request,
                    || Ok(NOW)
                )
                .unwrap(),
            None
        );
    }
    #[test]
    fn source_capture_reopen_fresh_session_original_retry() {
        let scratch = Scratch::new();
        let (mut store, policy, wallet, _, principal, profile, context, manifest) = setup(&scratch);
        let run = store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &start(&manifest, 1, "reopen"),
                || Ok(NOW),
            )
            .unwrap();
        let zero = store
            .capture_demo_run(1, &manifest, &profile)
            .expect(REQUIRED);
        let request = advance(1, "original-prefix", 0, 3);
        let original = store
            .advance_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &request,
                &observed(&manifest, run.fixture, run.start_ms, 3, 100),
                PLANNER,
                || Ok(NOW),
            )
            .unwrap();
        let after = store.capture_demo_run(1, &manifest, &profile).unwrap();
        assert_ne!(zero, after);
        drop(store);
        let mut store = Store::open(scratch.db()).unwrap();
        let (_, fresh) = login(&mut store, &policy, &wallet);
        assert_eq!(
            after,
            store.capture_demo_run(1, &manifest, &profile).unwrap()
        );
        assert_eq!(
            store
                .probe_demo_advance_retry(
                    &policy,
                    &fresh,
                    &profile,
                    &context,
                    &manifest,
                    &request,
                    || Ok(NOW)
                )
                .unwrap(),
            Some(original.clone())
        );
        assert_eq!(
            after,
            store.capture_demo_run(1, &manifest, &profile).unwrap()
        );
        let (_, later) = admitted(wallet.pubkey().to_bytes(), 101, NOW as i64 + delivered_s(3_301));
        store
            .advance_demo_run(
                &policy,
                &fresh,
                &profile,
                &later,
                &manifest,
                &advance(1, "later-prefix", 3, 7),
                &observed(&manifest, run.fixture, run.start_ms, 7, 101),
                PLANNER,
                || Ok(NOW),
            )
            .unwrap();
        let current = store.capture_demo_run(1, &manifest, &profile).unwrap();
        assert_ne!(after, current);
        assert_eq!(
            store
                .probe_demo_advance_retry(
                    &policy,
                    &fresh,
                    &profile,
                    &later,
                    &manifest,
                    &request,
                    || Ok(NOW)
                )
                .unwrap(),
            Some(original)
        );
        assert_eq!(
            current,
            store.capture_demo_run(1, &manifest, &profile).unwrap()
        );
    }

    // BEGIN FP005 WHOLE STORE CENSUS RESTRICTED CUT CONTROLS.
    fn census_binding(profile: &DevnetProfile) -> flashpoint_keeper::indexer::store::IndexBinding {
        let b = profile.bindings();
        flashpoint_keeper::indexer::store::IndexBinding {
            genesis: b.genesis, program: b.program, abi_digest: b.abi_digest,
            // Empty-index fixture binding only. This is not origin approval.
            manifest_digest: [31; 32],
        }
    }
    fn approved() -> flashpoint_keeper::public_replay::ApprovedPublicArtifacts {
        flashpoint_keeper::public_replay::ApprovedPublicArtifacts::repository().unwrap()
    }
    #[test]
    fn census_genuine_start_and_native_advance_empty_bound_index() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        let binding = census_binding(&profile);
        store.migrate_index(&binding).unwrap();
        let run = store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
            &start(&manifest, 1, "census-start"), || Ok(NOW)).unwrap();
        let zero = store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).unwrap();
        assert_eq!(zero.run_count(), 1);
        assert!(zero.belongs_to(&store));
        store.advance_demo_run(&policy, &principal, &profile, &context, &manifest,
            &advance(1, "census-three", 0, 3),
            &observed(&manifest, run.fixture, run.start_ms, 3, 100), PLANNER, || Ok(NOW)).unwrap();
        let native = store.capture_demo_run(1, &manifest, &profile).unwrap();
        assert_eq!(native.revisions().len(), 3);
        assert!(native.intents().is_empty());
        assert_eq!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64)
            .unwrap().run_count(), 1);
    }
    #[test]
    fn census_two_historical_approved_runs_are_enumerated() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        let binding = census_binding(&profile);
        store.migrate_index(&binding).unwrap();
        for id in [1, 2] {
            let run = store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
                &start(&manifest, id, &format!("census-start-{id}")), || Ok(NOW)).unwrap();
            store.advance_demo_run(&policy, &principal, &profile, &context, &manifest,
                &advance(id, &format!("census-advance-{id}"), 0, 3),
                &observed(&manifest, run.fixture, run.start_ms, 3, 100), PLANNER, || Ok(NOW)).unwrap();
        }
        assert_eq!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64)
            .unwrap().run_count(), 2);
    }
    #[test]
    fn census_same_database_reopen_requires_fresh_incarnation() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        let binding = census_binding(&profile);
        store.migrate_index(&binding).unwrap();
        store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
            &start(&manifest, 1, "census-reopen"), || Ok(NOW)).unwrap();
        let before = store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).unwrap();
        assert!(before.belongs_to(&store));
        drop(store);
        let mut store = Store::open(scratch.db()).unwrap();
        assert!(!before.belongs_to(&store));
        let fresh = store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).unwrap();
        assert!(fresh.belongs_to(&store));
        assert_eq!(fresh.run_count(), before.run_count());
    }
    #[test]
    fn census_other_database_is_not_the_same_store() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        let binding = census_binding(&profile);
        store.migrate_index(&binding).unwrap();
        store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
            &start(&manifest, 1, "census-db"), || Ok(NOW)).unwrap();
        let witness = store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).unwrap();
        let other = Scratch::new();
        let second = Store::open(other.db()).unwrap();
        assert!(!witness.belongs_to(&second));
    }
    #[test]
    fn census_second_unknown_namespace_refuses_without_hiding_selected_run() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        let binding = census_binding(&profile);
        store.migrate_index(&binding).unwrap();
        store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
            &start(&manifest, 1, "census-one"), || Ok(NOW)).unwrap();
        assert!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).is_ok());
        store.reserve_demo_run("private-second-source", [99; 32], 2).unwrap();
        // Positive control: selected-run S1 remains successful and unchanged.
        assert!(store.capture_demo_run(1, &manifest, &profile).is_ok());
        assert!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).is_err());
    }
    #[test]
    fn census_orphan_prefix_and_extra_revision_refuse() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        let binding = census_binding(&profile);
        store.migrate_index(&binding).unwrap();
        store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
            &start(&manifest, 1, "census-orphan"), || Ok(NOW)).unwrap();
        assert!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).is_ok());
        let fixture = (1u64 << 63) + 99;
        let config = manifest.config(fixture);
        let revision = materialize_prefix(&manifest, fixture,
            PlaybackSchedule { start_ms: NOW * 1000, observed_ms: u64::MAX }, 1).unwrap().remove(0);
        let event = flashpoint_keeper::events::encode_revision(&revision).unwrap();
        store.apply_event(&event, |p| reduce(p, &event, &config).map_err(|e| e.to_string())).unwrap();
        assert!(store.capture_demo_run(1, &manifest, &profile).is_ok());
        assert!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).is_err());
    }
    #[test]
    fn census_native_unresolved_index_job_refuses_even_without_canonical_events() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        let binding = census_binding(&profile);
        store.migrate_index(&binding).unwrap();
        store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
            &start(&manifest, 1, "census-job"), || Ok(NOW)).unwrap();
        assert!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).is_ok());
        store.commit_index_batch(&binding, &flashpoint_keeper::indexer::store::IndexBatch {
            jobs: vec![flashpoint_keeper::indexer::store::IndexJob {
                id: [8; 32], slot: 101, resolved: false, finalized: false, payload: b"pending".to_vec(),
            }], ..Default::default()
        }).unwrap();
        assert_eq!(store.index_snapshot().unwrap().canonical_count, 0);
        assert!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).is_err());
    }
    fn census_foreign_pending_receipt() -> flashpoint_keeper::indexer::store::ReceiptInput {
        use anchor_lang::{AnchorSerialize, Discriminator};
        use market_client::events::{MarketEnvelope, Paused};
        let program = market_client::ID.to_bytes();
        let authority = Pubkey::find_program_address(&[b"__event_authority"], &market_client::ID).0;
        let event = Paused { envelope: MarketEnvelope {
            schema_version: 1, market: [77; 32].into(), event_seq: 1, slot: 101, unix_ts: 1001,
        }};
        let mut wire = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
        wire.extend(Paused::DISCRIMINATOR);
        event.serialize(&mut wire).unwrap();
        let enc = |b: &[u8]| bs58::encode(b).into_string();
        flashpoint_keeper::indexer::store::ReceiptInput {
            context: flashpoint_keeper::indexer::ReceiptContext {
                genesis: GENESIS, program, signature: [12; 64], slot: 101,
                block_hash: Some([13; 32]), context_slot: Some(102),
                commitment: flashpoint_keeper::rpc::Commitment::Confirmed,
            }, block_ordinal: 0,
            raw: serde_json::json!({"version":"legacy","slot":101,"blockTime":1001,
                "transaction":{"signatures":[enc(&[12;64])],"message":{
                    "header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":2},
                    "accountKeys":[enc(&[3;32]),enc(&program),enc(authority.as_ref())],
                    "recentBlockhash":enc(&[4;32]),
                    "instructions":[{"programIdIndex":1,"accounts":[2],"data":""}]}},
                "meta":{"err":null,"innerInstructions":[{"index":0,"instructions":[{
                    "programIdIndex":1,"accounts":[2],"data":enc(&wire),"stackHeight":2}]}]}}),
        }
    }
    #[test]
    fn census_pending_and_retracted_foreign_market_are_not_canonical_count_proof() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        let binding = census_binding(&profile);
        store.migrate_index(&binding).unwrap();
        store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
            &start(&manifest, 1, "census-pending"), || Ok(NOW)).unwrap();
        assert!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).is_ok());
        store.commit_index_batch(&binding, &flashpoint_keeper::indexer::store::IndexBatch {
            receipts: vec![census_foreign_pending_receipt()], ..Default::default()
        }).unwrap();
        let pending = store.index_snapshot().unwrap();
        assert_eq!(pending.canonical_count, 0);
        assert_eq!(pending.pending_count, 1);
        assert!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).is_err());
        store.retract_index_observation(&binding, [12; 64], 101, [13; 32]).unwrap();
        let retracted = store.index_snapshot().unwrap();
        assert_eq!(retracted.canonical_count, 0);
        assert_eq!(retracted.pending_count, 0);
        assert_eq!(retracted.retractions.len(), 1);
        assert!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).is_err());
    }
    #[test]
    fn census_foreign_index_census_refuses_even_without_receipts() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        let binding = census_binding(&profile);
        store.migrate_index(&binding).unwrap();
        store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
            &start(&manifest, 1, "census-census"), || Ok(NOW)).unwrap();
        assert!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).is_ok());
        store.commit_index_batch(&binding, &flashpoint_keeper::indexer::store::IndexBatch {
            census: serde_json::to_vec(&serde_json::json!({"foreign_market":vec![77;32]})).unwrap(),
            ..Default::default()
        }).unwrap();
        assert_eq!(store.index_snapshot().unwrap().canonical_count, 0);
        assert!(store.capture_reconstruction_census(&approved(), &profile, &binding, NOW as i64).is_err());
    }
    // END FP005 WHOLE STORE CENSUS RESTRICTED CUT CONTROLS.
}
// END FP005 C6BN RUN SNAPSHOT INTEGRATION CONTROLS.

mod original_planning_controls {
    use super::*;
    use flashpoint_keeper::{
        planner,
        store::{
            encode_u64, PlanningClockBasis, SignedSubmission, SourceEligibility, TransportState,
        },
    };

    fn key(id: [u8; 32]) -> String {
        format!(
            "planning_input:{}",
            id.iter().map(|b| format!("{b:02x}")).collect::<String>()
        )
    }
    fn raw(f: &LifecycleFixture) -> Vec<u8> {
        rusqlite::Connection::open(f.scratch.db())
            .unwrap()
            .query_row(
                "SELECT value FROM meta WHERE key=?1",
                [key(f.intent)],
                |row| row.get(0),
            )
            .unwrap()
    }
    fn replace_raw(f: &LifecycleFixture, bytes: &[u8]) {
        rusqlite::Connection::open(f.scratch.db())
            .unwrap()
            .execute(
                "UPDATE meta SET value=?2 WHERE key=?1",
                rusqlite::params![key(f.intent), bytes],
            )
            .unwrap();
    }
    fn next_context(f: &LifecycleFixture, slot: u64) -> AdmittedDemoContext {
        let (_, rows) = admitted_rows(f.wallet.pubkey().to_bytes(), slot, NOW as i64 + delivered_s(5_100), true);
        prove_demo_context(&f.profile, GENESIS, abi_digest(), 10, slot, &rows).unwrap()
    }
    fn next_advance(f: &mut LifecycleFixture) -> flashpoint_keeper::store::DemoRunOutcome {
        let current = f.store.demo_run(1).unwrap().unwrap();
        let context = next_context(f, 101);
        let snapshot = observed(&f.manifest, current.fixture, current.start_ms, 8, 101);
        f.store
            .advance_demo_run(
                &f.policy,
                &f.principal,
                &f.profile,
                &context,
                &f.manifest,
                &advance(1, "retention-next", 7, 8),
                &snapshot,
                PLANNER,
                || Ok(NOW),
            )
            .unwrap()
    }

    #[test]
    fn retain_reopen_exact_replay_and_invocation_facts() {
        let mut f = LifecycleFixture::new(true);
        let bytes = raw(&f);
        let input = f.store.original_planning_input(f.intent).unwrap();
        assert_eq!(input.canonical_bytes(), bytes);
        assert_eq!(
            input.draft().command,
            f.store.intent(f.intent).unwrap().unwrap().command
        );
        assert_eq!(
            input.clock_basis(),
            PlanningClockBasis::ObservedUnixMs {
                unix_ms: (NOW + delivered_s(3_301) as u64) * 1_000
            }
        );
        assert!(input.original_intents().is_empty());
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["invocation"]["run_id"], 1);
        assert_eq!(json["invocation"]["context_slot"], 100);
        assert_eq!(json["invocation"]["mode"], "devnet");
        assert!(json["invocation"]["endpoint"]
            .as_str()
            .unwrap()
            .starts_with("https://"));
        let path = f.scratch.db();
        drop(f.store);
        let mut store = Store::open(path).unwrap();
        assert_eq!(
            store
                .original_planning_input(f.intent)
                .unwrap()
                .canonical_bytes(),
            bytes
        );
    }

    #[test]
    fn prior_signed_unknown_is_captured_before_quarantine_and_observation() {
        let mut f = LifecycleFixture::new(true);
        let packet = SignedSubmission {
            bytes: vec![71; 123],
            signature: [72; 64],
            blockhash: [73; 32],
            last_valid_block_height: 149,
            context_slot: 100,
        };
        f.store.persist_signed(f.intent, &packet).unwrap();
        f.store.begin_attempt(f.intent).unwrap();
        let original = f.store.intent(f.intent).unwrap().unwrap();
        assert_eq!(original.transport, TransportState::Unknown);
        assert!(matches!(original.eligibility, SourceEligibility::Eligible));
        assert!(!original.finalized_accounts_satisfied);
        let run = f.store.demo_run(1).unwrap().unwrap();
        let config = f.manifest.config(run.fixture);
        let anchor = f.store.revisions(7, run.fixture).unwrap().pop().unwrap();
        let mut feedback = f
            .store
            .runtime_overlay(7, run.fixture)
            .unwrap()
            .unwrap()
            .basis;
        let mut snapshot = planner::decode_snapshot(&feedback.snapshot).unwrap();
        let command = planner::decode_command(&original.command).unwrap();
        assert!(matches!(
            command.action,
            planner::CommandActionV1::CreateThenPause {
                admission_deadline_slot: 150
            }
        ));
        let identity =
            MarketIdentityV1::from_terms(&FullTermsV1::decode(&command.original_terms).unwrap())
                .unwrap();
        let market =
            Pubkey::find_program_address(&[b"market", &identity.market_id], &market_client::ID)
                .0
                .to_bytes();
        // Synthetic coherent observations satisfy the original Create and
        // leave a live Paused CAS. They do not authenticate a historical Bank.
        for fact in &mut snapshot.facts {
            if fact.identity.question_key == identity.question_key
                && fact.identity.template_id == identity.template_id
            {
                fact.active_slot = Some(market);
            }
            if fact.identity == identity {
                fact.market = Some(planner::ObservedMarketV1 {
                    account_version: 1,
                    status: planner::MarketStatusV1::Paused,
                    epoch: 0,
                    lifecycle_seq: 1,
                    event_seq: 2,
                    admission_deadline_slot: 150,
                    winning_outcome: 0,
                    void_reason: planner::VoidReasonV1::None,
                    resolution_ref: [0; 32],
                    winning_shares: 0,
                    outcome_shares: vec![0; usize::from(identity.k)],
                    paid_winnings: 0,
                    paid_cashback: 0,
                    paid_refunds: 0,
                });
            }
        }
        snapshot.context_slot = 101;
        feedback.context_slot = 101;
        feedback.snapshot = planner::encode_snapshot(&snapshot).unwrap();
        feedback.snapshot_digest = digest_bytes(&feedback.snapshot);
        let before_resume = f
            .store
            .capture_demo_run(1, &f.manifest, &f.profile)
            .unwrap()
            .intents()
            .to_vec();
        assert_eq!(before_resume.len(), 2);
        let before_resume_ids: Vec<_> = before_resume.iter().map(|intent| intent.id).collect();
        assert_eq!(
            before_resume
                .iter()
                .find(|intent| intent.id == original.id)
                .unwrap(),
            &original
        );
        f.store
            .plan_and_apply_feedback(
                &feedback,
                &config,
                &anchor,
                PLANNER,
                PlanningClockBasis::ObservedUnixMs {
                    unix_ms: (NOW + delivered_s(3_301) as u64) * 1_000,
                },
            )
            .unwrap();
        let resumes: Vec<_> = f
            .store
            .eligible_intents()
            .unwrap()
            .into_iter()
            .filter(|intent| !before_resume_ids.contains(&intent.id))
            .filter(|intent| {
                let candidate = planner::decode_command(&intent.command).unwrap();
                candidate.original_terms == command.original_terms
                    && matches!(candidate.action, planner::CommandActionV1::Resume)
            })
            .collect();
        assert_eq!(resumes.len(), 1, "exactly one NEW Resume draft required");
        let resume = &resumes[0];
        assert!(matches!(
            planner::decode_command(&resume.command).unwrap().action,
            planner::CommandActionV1::Resume
        ));
        let input = f.store.original_planning_input(resume.id).unwrap();
        assert_eq!(input.original_intents(), before_resume);
        let retained_original = input
            .original_intents()
            .iter()
            .find(|intent| intent.id == original.id)
            .unwrap();
        assert_eq!(retained_original, &original);
        assert_eq!(retained_original.signed, Some(packet.clone()));
        assert!(!retained_original.finalized_accounts_satisfied);
        assert!(
            f.store
                .intent(original.id)
                .unwrap()
                .unwrap()
                .finalized_accounts_satisfied
        );

        let resume_packet = SignedSubmission {
            context_slot: 101,
            ..packet.clone()
        };
        f.store.persist_signed(resume.id, &resume_packet).unwrap();
        f.store.begin_attempt(resume.id).unwrap();
        let prior_resume = f.store.intent(resume.id).unwrap().unwrap();
        assert_eq!(prior_resume.transport, TransportState::Unknown);
        assert!(matches!(
            prior_resume.eligibility,
            SourceEligibility::Eligible
        ));
        f.store
            .latch_source_fault(7, run.fixture, [88; 32], None)
            .unwrap();
        snapshot.context_slot = 102;
        feedback.context_slot = 102;
        feedback.snapshot = planner::encode_snapshot(&snapshot).unwrap();
        feedback.snapshot_digest = digest_bytes(&feedback.snapshot);
        let before_fence = f
            .store
            .capture_demo_run(1, &f.manifest, &f.profile)
            .unwrap()
            .intents()
            .to_vec();
        let before_fence_ids: Vec<_> = before_fence.iter().map(|intent| intent.id).collect();
        assert_eq!(before_fence.len(), before_resume.len() + 1);
        assert_eq!(
            before_fence
                .iter()
                .find(|intent| intent.id == resume.id)
                .unwrap(),
            &prior_resume
        );
        f.store
            .plan_and_apply_feedback(
                &feedback,
                &config,
                &anchor,
                PLANNER,
                PlanningClockBasis::ObservedUnixMs {
                    unix_ms: (NOW + delivered_s(3_301) as u64) * 1_000,
                },
            )
            .unwrap();
        let fences: Vec<_> = f
            .store
            .eligible_intents()
            .unwrap()
            .into_iter()
            .filter(|intent| !before_fence_ids.contains(&intent.id))
            .filter(|intent| {
                let candidate = planner::decode_command(&intent.command).unwrap();
                candidate.original_terms == command.original_terms
                    && matches!(candidate.action, planner::CommandActionV1::Fence)
            })
            .collect();
        assert_eq!(
            fences.len(),
            1,
            "exactly one NEW Fence draft required for signed uncertain Resume"
        );
        let fence = &fences[0];
        assert!(matches!(
            planner::decode_command(&fence.command).unwrap().action,
            planner::CommandActionV1::Fence
        ));
        let input = f.store.original_planning_input(fence.id).unwrap();
        assert_eq!(input.original_intents(), before_fence);
        let retained_resume = input
            .original_intents()
            .iter()
            .find(|intent| intent.id == resume.id)
            .unwrap();
        assert_eq!(retained_resume, &prior_resume);
        assert_eq!(retained_resume.signed, Some(resume_packet.clone()));
        assert!(matches!(
            f.store.intent(resume.id).unwrap().unwrap().eligibility,
            SourceEligibility::Quarantined { .. }
        ));
        assert_eq!(
            f.store.intent(resume.id).unwrap().unwrap().transport,
            TransportState::Unknown
        );
        assert_eq!(
            f.store.intent(resume.id).unwrap().unwrap().signed,
            Some(resume_packet)
        );
    }

    #[test]
    fn metadata_insert_failure_rolls_back_entire_demo_transaction() {
        let scratch = Scratch::new();
        let (mut store, policy, wallet, token, principal, profile, context, manifest) =
            setup(&scratch);
        let run = store
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &start(&manifest, 1, "rollback-start"),
                || Ok(NOW),
            )
            .unwrap();
        let before = store.capture_demo_run(1, &manifest, &profile).unwrap();
        let db = rusqlite::Connection::open(scratch.db()).unwrap();
        db.execute_batch("CREATE TRIGGER synthetic_planning_failure BEFORE INSERT ON meta WHEN substr(NEW.key,1,15)='planning_input:' BEGIN SELECT RAISE(ABORT,'synthetic planning insert failure'); END;").unwrap();
        let (_, rows) = admitted_rows(wallet.pubkey().to_bytes(), 101, NOW as i64 + delivered_s(3_301), false);
        let context = prove_demo_context(&profile, GENESIS, abi_digest(), 10, 101, &rows).unwrap();
        let snapshot = observed(&manifest, run.fixture, run.start_ms, 7, 101);
        assert_eq!(
            store.advance_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &manifest,
                &advance(1, "rollback-advance", 0, 7),
                &snapshot,
                PLANNER,
                || Ok(NOW)
            ),
            Err(DemoControlError::Unavailable)
        );
        db.execute_batch("DROP TRIGGER synthetic_planning_failure")
            .unwrap();
        assert_eq!(
            store.capture_demo_run(1, &manifest, &profile).unwrap(),
            before
        );
        assert_eq!(store.context_floor().unwrap(), 100);
        let n: i64 = db
            .query_row("SELECT count(*) FROM outbox", [], |row| row.get(0))
            .unwrap();
        assert_eq!(n, 0);
        let n: i64 = db
            .query_row(
                "SELECT count(*) FROM meta WHERE substr(key,1,15)='planning_input:'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(n, 0);
        drop(store);
        let mut store = Store::open(scratch.db()).unwrap();
        assert_eq!(
            store.capture_demo_run(1, &manifest, &profile).unwrap(),
            before
        );
        assert_eq!(store.context_floor().unwrap(), 100);
        // Removing only the trigger makes the same request succeed: the
        // preceding refusal reached metadata INSERT, not a role/planner gate.
        let fresh = store.authenticate_wallet(&policy, &token, NOW).unwrap();
        let committed = store
            .advance_demo_run(
                &policy,
                &fresh,
                &profile,
                &context,
                &manifest,
                &advance(1, "rollback-advance", 0, 7),
                &snapshot,
                PLANNER,
                || Ok(NOW),
            )
            .unwrap();
        assert!(!committed.intent_ids.is_empty());
        for id in committed.intent_ids {
            store.original_planning_input(id).unwrap();
        }
    }

    #[test]
    fn first_input_survives_repeat_and_rebuild_while_legacy_is_never_backfilled() {
        let mut f = LifecycleFixture::new(true);
        let original = raw(&f);
        let run = f.store.demo_run(1).unwrap().unwrap();
        let config = f.manifest.config(run.fixture);
        let anchor = f.store.revisions(7, run.fixture).unwrap().pop().unwrap();
        let mut feedback = f
            .store
            .runtime_overlay(7, run.fixture)
            .unwrap()
            .unwrap()
            .basis;
        // Force the same original pure draft from a fresh pre-effect context.
        let db = rusqlite::Connection::open(f.scratch.db()).unwrap();
        db.execute(
            "DELETE FROM meta WHERE key=?1",
            [format!("runtime_overlay:{:02x}:{:016x}", 7, run.fixture)],
        )
        .unwrap();
        feedback.context_slot = 101;
        let mut snapshot = planner::decode_snapshot(&feedback.snapshot).unwrap();
        snapshot.context_slot = 101;
        feedback.snapshot = planner::encode_snapshot(&snapshot).unwrap();
        feedback.snapshot_digest = digest_bytes(&feedback.snapshot);
        f.store
            .plan_and_apply_feedback(
                &feedback,
                &config,
                &anchor,
                PLANNER,
                PlanningClockBasis::ObservedUnixMs {
                    unix_ms: (NOW + delivered_s(3_301) as u64) * 1_000,
                },
            )
            .unwrap();
        assert_eq!(raw(&f), original);
        f.store
            .rebuild_projection(7, run.fixture, |previous, event| {
                reduce(previous, event, &config).map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(raw(&f), original);
        db.execute("DELETE FROM meta WHERE key=?1", [key(f.intent)])
            .unwrap();
        db.execute(
            "DELETE FROM meta WHERE key=?1",
            [format!("runtime_overlay:{:02x}:{:016x}", 7, run.fixture)],
        )
        .unwrap();
        f.store
            .plan_and_apply_feedback(
                &feedback,
                &config,
                &anchor,
                PLANNER,
                PlanningClockBasis::ObservedUnixMs {
                    unix_ms: (NOW + delivered_s(3_301) as u64) * 1_000,
                },
            )
            .unwrap();
        assert!(f.store.original_planning_input(f.intent).is_err());
        let n: i64 = db
            .query_row(
                "SELECT count(*) FROM meta WHERE key=?1",
                [key(f.intent)],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(n, 0);
        drop(f.store);
        Store::open(f.scratch.db()).unwrap();
    }

    #[test]
    fn complete_snapshot_compares_all_metadata_without_current_intent_selection() {
        let mut f = LifecycleFixture::new(true);
        let before = f
            .store
            .capture_demo_run(1, &f.manifest, &f.profile)
            .unwrap();
        let bytes = raw(&f);
        let mut changed = bytes.clone();
        changed.push(b' ');
        replace_raw(&f, &changed);
        let after = f
            .store
            .capture_demo_run(1, &f.manifest, &f.profile)
            .unwrap();
        assert_ne!(
            after, before,
            "opaque S1 must include retained planning bytes"
        );
        replace_raw(&f, &bytes);
        next_advance(&mut f);
        let current = f.store.demo_run(1).unwrap().unwrap();
        assert!(
            !current.intent_ids.contains(&f.intent),
            "old command is outside current selection"
        );
        let before = f
            .store
            .capture_demo_run(1, &f.manifest, &f.profile)
            .unwrap();
        replace_raw(&f, &changed);
        assert_ne!(
            f.store
                .capture_demo_run(1, &f.manifest, &f.profile)
                .unwrap(),
            before
        );
    }

    #[test]
    fn codec_namespace_corruption_and_oversize_refuse_before_replay() {
        let mut f = LifecycleFixture::new(true);
        let bytes = raw(&f);
        let text = String::from_utf8(bytes.clone()).unwrap();
        let mutations = [
            text.replacen("\"version\":1", "\"version\":99", 1)
                .into_bytes(),
            [bytes.clone(), b" ".to_vec()].concat(),
            b"{}".to_vec(),
            b"[".to_vec(),
            text.replacen(
                "\"admission_window_slots\":50",
                "\"admission_window_slots\":0",
                1,
            )
            .into_bytes(),
        ];
        for changed in mutations {
            assert_ne!(changed, bytes, "each corruption must change the record");
            replace_raw(&f, &changed);
            assert!(f.store.original_planning_input(f.intent).is_err());
        }
        replace_raw(&f, &bytes);
        let db = rusqlite::Connection::open(f.scratch.db()).unwrap();
        db.execute(
            "UPDATE meta SET value=zeroblob(67108865) WHERE key=?1",
            [key(f.intent)],
        )
        .unwrap();
        assert!(f.store.original_planning_input(f.intent).is_err());
        assert!(f
            .store
            .capture_demo_run(1, &f.manifest, &f.profile)
            .is_err());
        replace_raw(&f, &bytes);
        for bad in [
            "planning_input:BAD".to_owned(),
            format!("planning_input:{}", "a".repeat(64)),
            "planning_input".to_owned(),
        ] {
            db.execute(
                "INSERT INTO meta(key,value) VALUES(?1,?2)",
                rusqlite::params![bad, bytes],
            )
            .unwrap();
            assert!(f.store.original_planning_input(f.intent).is_err());
            assert!(f
                .store
                .capture_demo_run(1, &f.manifest, &f.profile)
                .is_err());
            db.execute("DELETE FROM meta WHERE key=?1", [bad]).unwrap();
        }
        assert!(f.store.original_planning_input(f.intent).is_ok());
    }

    #[test]
    fn recorded_clock_basis_distinguishes_revision_and_observed_arguments() {
        let scratch = Scratch::new();
        let mut store = Store::open(scratch.db()).unwrap();
        store
            .bind_chain(GENESIS, market_client::ID.to_bytes())
            .unwrap();
        let manifest = manifest();
        let fixture = store
            .reserve_demo_run(&manifest.match_id, manifest.archive_digest, 1)
            .unwrap();
        let config = manifest.config(fixture);
        let rows = materialize_prefix(
            &manifest,
            fixture,
            PlaybackSchedule {
                start_ms: NOW * 1_000,
                observed_ms: (NOW + delivered_s(3_301) as u64) * 1_000,
            },
            7,
        )
        .unwrap();
        let mut anchor = None;
        for row in rows {
            let event = flashpoint_keeper::events::encode_revision(&row).unwrap();
            store
                .apply_event(&event, |previous| {
                    reduce(previous, &event, &config).map_err(|e| e.to_string())
                })
                .unwrap();
            anchor = Some(event);
        }
        let projection = store.projection(7, fixture).unwrap().unwrap();
        let snapshot = observed(&manifest, fixture, NOW * 1_000, 7, 100);
        let bytes = planner::encode_snapshot(&snapshot).unwrap();
        let feedback = flashpoint_keeper::store::FinalizedFeedback {
            genesis: GENESIS,
            program: market_client::ID.to_bytes(),
            source_anchor: flashpoint_keeper::store::SourceAnchor {
                cursor: projection.cursor,
                projection_digest: projection.digest,
            },
            context_slot: 100,
            snapshot_digest: digest_bytes(&bytes),
            snapshot: bytes,
        };
        store
            .plan_and_apply_feedback(
                &feedback,
                &config,
                &anchor.unwrap(),
                PLANNER,
                PlanningClockBasis::RevisionClock,
            )
            .unwrap();
        let intents = store.eligible_intents().unwrap();
        assert!(!intents.is_empty());
        for intent in intents {
            assert_eq!(
                store
                    .original_planning_input(intent.id)
                    .unwrap()
                    .clock_basis(),
                PlanningClockBasis::RevisionClock
            );
        }
    }
}

#[test]
fn original_planning_input_exact_id_command_and_causal_joins_refuse_corruption() {
    let mut f = LifecycleFixture::new(true);
    let db = rusqlite::Connection::open(f.scratch.db()).unwrap();
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT value FROM meta WHERE key=?1",
            [format!(
                "planning_input:{}",
                f.intent
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            )],
            |r| r.get(0),
        )
        .unwrap();
    let columns: Vec<String> = db
        .prepare("PRAGMA table_info(outbox)")
        .unwrap()
        .query_map([], |r| r.get(1))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(columns.len(), 23);
    let other = [81u8; 32];
    let sql = format!(
        "INSERT INTO outbox SELECT ?1,{} FROM outbox WHERE id=?2",
        columns[1..].join(",")
    );
    db.execute(
        &sql,
        rusqlite::params![other.as_slice(), f.intent.as_slice()],
    )
    .unwrap();
    let key = format!(
        "planning_input:{}",
        other.iter().map(|b| format!("{b:02x}")).collect::<String>()
    );
    db.execute(
        "INSERT INTO meta(key,value) VALUES(?1,?2)",
        rusqlite::params![key, bytes],
    )
    .unwrap();
    assert!(f.store.original_planning_input(other).is_err());
    db.execute("DELETE FROM meta WHERE key=?1", [key]).unwrap();
    db.execute("DELETE FROM outbox WHERE id=?1", [other.as_slice()])
        .unwrap();
    let original = f.store.intent(f.intent).unwrap().unwrap();
    db.execute(
        "UPDATE outbox SET causal_digest=?2 WHERE id=?1",
        rusqlite::params![f.intent.as_slice(), [82u8; 32].as_slice()],
    )
    .unwrap();
    assert!(f.store.original_planning_input(f.intent).is_err());
    db.execute(
        "UPDATE outbox SET causal_digest=?2,command=?3,command_digest=?4 WHERE id=?1",
        rusqlite::params![
            f.intent.as_slice(),
            original.causal_digest.as_slice(),
            vec![2u8, 99],
            digest_bytes(&[2, 99]).as_slice()
        ],
    )
    .unwrap();
    assert!(f.store.original_planning_input(f.intent).is_err());
}


mod snapshot_request_guard_controls {
    use super::*;

    const REQUEST: &str = "demo_control.v1:request:";
    const GUARD: &str = "demo_control.v1:guard:";
    const REQUIRED: &str = "S1_REQUEST_GUARD_CENSUS_REQUIRED";

    fn isolated_change(prefix: &str, operation: &str) {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
            &start(&manifest, 1, "snapshot-census"), || Ok(NOW)).unwrap();
        let db = rusqlite::Connection::open(scratch.db()).unwrap();
        let key = format!("{prefix}{}", "a".repeat(64));
        let original: Vec<u8> = if prefix == GUARD { vec![1; 32] } else { vec![1; 17] };
        let changed: Vec<u8> = if prefix == GUARD { vec![2; 32] } else { vec![2; 19] };
        if operation != "insert" {
            db.execute("INSERT INTO meta(key,value) VALUES(?1,?2)",
                rusqlite::params![key, original]).unwrap();
        }
        let before = store.capture_demo_run(1, &manifest, &profile).unwrap();
        match operation {
            "insert" => { db.execute("INSERT INTO meta(key,value) VALUES(?1,?2)",
                rusqlite::params![key, original]).unwrap(); }
            "change" => { db.execute("UPDATE meta SET value=?2 WHERE key=?1",
                rusqlite::params![key, changed]).unwrap(); }
            "delete" => { db.execute("DELETE FROM meta WHERE key=?1", [key]).unwrap(); }
            _ => panic!("unknown synthetic operation"),
        }
        let after = store.capture_demo_run(1, &manifest, &profile).unwrap();
        assert_eq!(before.run(), after.run());
        assert_eq!(before.projection(), after.projection());
        assert_eq!(before.revisions(), after.revisions());
        assert_eq!(before.intents(), after.intents());
        assert_ne!(before, after, "{REQUIRED}:{prefix}:{operation}");
    }
    #[test] fn snapshot_request_insert_changes_equality() { isolated_change(REQUEST, "insert"); }
    #[test] fn snapshot_request_change_changes_equality() { isolated_change(REQUEST, "change"); }
    #[test] fn snapshot_request_delete_changes_equality() { isolated_change(REQUEST, "delete"); }
    #[test] fn snapshot_guard_insert_changes_equality() { isolated_change(GUARD, "insert"); }
    #[test] fn snapshot_guard_change_changes_equality() { isolated_change(GUARD, "change"); }
    #[test] fn snapshot_guard_delete_changes_equality() { isolated_change(GUARD, "delete"); }

    fn zero() -> (Scratch, Store, DevnetProfile, Manifest) {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
            &start(&manifest, 1, "snapshot-read-surface"), || Ok(NOW)).unwrap();
        (scratch, store, profile, manifest)
    }

    #[test]
    fn snapshot_borrowed_getters_expose_exact_existing_owner_bytes() {
        let mut f = LifecycleFixture::new(true);
        let db = rusqlite::Connection::open(f.scratch.db()).unwrap();
        let snapshot = f.store.capture_demo_run(1, &f.manifest, &f.profile).unwrap();
        let stored_run: Vec<u8> = db.query_row(
            "SELECT value FROM meta WHERE key='demo_control.v1:run:0000000000000001'",
            [], |row| row.get(0)).unwrap();
        assert_eq!(snapshot.stored_run_bytes(), stored_run.as_slice());
        assert_eq!(snapshot.runtime_overlay(),
            f.store.runtime_overlay(7, snapshot.run().fixture).unwrap().as_ref());
        assert_eq!(snapshot.source_fault(),
            f.store.source_fault(7, snapshot.run().fixture).unwrap().as_ref());
        assert_eq!(snapshot.context_floor(), f.store.context_floor().unwrap());
        assert!(snapshot.fault_marker().is_none());
        let mut schema_names: Vec<String> = db.prepare("SELECT * FROM outbox").unwrap()
            .column_names().iter().map(|name| (*name).to_owned()).collect();
        let mut captured_names = snapshot.intent_column_names().to_vec();
        schema_names.sort();
        captured_names.sort();
        assert_eq!(captured_names, schema_names, "every current native custody column is present");
        assert!(snapshot.intent_column_names().iter().any(|name| name == "expired_without_attempt"));
        assert!(snapshot.intent_rows().iter().all(|row| row.len() == snapshot.intent_column_names().len()));
        let sql = format!("SELECT {} FROM outbox WHERE source=7 AND fixture=?1 ORDER BY id",
            snapshot.intent_column_names().join(","));
        let mut statement = db.prepare(&sql).unwrap();
        let columns = statement.column_count();
        let expected_rows: Vec<Vec<rusqlite::types::Value>> = statement.query_map(
            [flashpoint_keeper::store::encode_u64(snapshot.run().fixture).as_slice()],
            |row| (0..columns).map(|column| row.get(column)).collect()).unwrap()
            .collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(snapshot.intent_rows(), expected_rows.as_slice());
        assert_eq!(snapshot.intent_rows().len(), snapshot.intents().len());
        for (key, bytes) in snapshot.planning_inputs() {
            let expected: Vec<u8> = db.query_row("SELECT value FROM meta WHERE key=?1", [key],
                |row| row.get(0)).unwrap();
            assert_eq!(bytes, &expected);
            let intent = snapshot.intents().iter().find(|intent|
                key == &format!("planning_input:{}", intent.id.iter()
                    .map(|byte| format!("{byte:02x}")).collect::<String>())).unwrap();
            assert_eq!(bytes.as_slice(), f.store.original_planning_input(intent.id).unwrap().canonical_bytes());
        }
        assert_eq!(snapshot.planning_inputs().len(), snapshot.intents().len());
        f.store.latch_source_fault(7, snapshot.run().fixture, [53; 32], None).unwrap();
        let marker: Vec<u8> = db.query_row("SELECT value FROM meta WHERE key=?1",
            [format!("source_fault:{:02x}:{:016x}", 7, snapshot.run().fixture)], |row| row.get(0)).unwrap();
        let with_fault = f.store.capture_demo_run(1, &f.manifest, &f.profile).unwrap();
        assert_eq!(with_fault.fault_marker().unwrap().as_slice(), marker.as_slice());
        assert_eq!(with_fault.source_fault().unwrap(), &[53; 32]);
    }

    #[test]
    fn snapshot_global_census_is_sorted_and_keeps_opaque_unattached_records() {
        let (scratch, mut store, profile, manifest) = zero();
        let db = rusqlite::Connection::open(scratch.db()).unwrap();
        for prefix in [REQUEST, GUARD] {
            for suffix in ['f', 'a'] {
                let key = format!("{prefix}{}", suffix.to_string().repeat(64));
                // These deliberately unattached bytes are not semantic proof.
                let bytes: Vec<u8> = if prefix == REQUEST { b"legacy opaque request".to_vec() } else { vec![suffix as u8; 32] };
                db.execute("INSERT INTO meta(key,value) VALUES(?1,?2)", rusqlite::params![key, bytes]).unwrap();
            }
        }
        let snapshot = store.capture_demo_run(1, &manifest, &profile).unwrap();
        for (prefix, records) in [(REQUEST, snapshot.request_records()), (GUARD, snapshot.guard_records())] {
            let mut statement = db.prepare("SELECT key,value FROM meta WHERE key GLOB ?1 ORDER BY key").unwrap();
            let expected: Vec<(String, Vec<u8>)> = statement.query_map([format!("{prefix}*")],
                |row| Ok((row.get(0)?, row.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
            assert_eq!(records, expected.as_slice());
            assert!(records.windows(2).all(|pair| pair[0].0 < pair[1].0));
            assert!(records.iter().any(|(key, _)| key == &format!("{prefix}{}", "a".repeat(64))));
        }
        // Additional unattached bytes change the global equality witness;
        // their arbitrary body is not decoded or attributed to the selected run.
        let foreign = format!("{REQUEST}{}", "b".repeat(64));
        db.execute("INSERT INTO meta(key,value) VALUES(?1,?2)",
            rusqlite::params![foreign, b"foreign run bytes".as_slice()]).unwrap();
        let after = store.capture_demo_run(1, &manifest, &profile).unwrap();
        assert_eq!(after.run(), snapshot.run());
        assert_eq!(after.projection(), snapshot.projection());
        assert_eq!(after.intents(), snapshot.intents());
        assert_ne!(after, snapshot);
        assert!(after.request_records().iter().any(|(key, bytes)| key == &foreign && bytes == b"foreign run bytes"));
    }

    #[test]
    fn snapshot_global_census_includes_a_different_started_run() {
        let scratch = Scratch::new();
        let (mut store, policy, _, _, principal, profile, context, manifest) = setup(&scratch);
        store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
            &start(&manifest, 1, "selected-run"), || Ok(NOW)).unwrap();
        let before = store.capture_demo_run(1, &manifest, &profile).unwrap();
        let other = store.start_demo_run(&policy, &principal, &profile, &context, &manifest,
            &start(&manifest, 2, "different-run"), || Ok(NOW)).unwrap();
        assert_ne!(before.run().fixture, other.fixture);
        let after = store.capture_demo_run(1, &manifest, &profile).unwrap();
        assert_eq!(after.run(), before.run());
        assert_eq!(after.stored_run_bytes(), before.stored_run_bytes());
        assert_eq!(after.projection(), before.projection());
        assert_eq!(after.revisions(), before.revisions());
        assert_eq!(after.intents(), before.intents());
        assert_eq!(after.intent_rows(), before.intent_rows());
        assert_eq!(after.planning_inputs(), before.planning_inputs());
        assert_eq!(after.request_records().len(), before.request_records().len() + 1);
        assert_eq!(after.guard_records().len(), before.guard_records().len() + 1);
        assert_ne!(after, before);
    }

    #[test]
    fn snapshot_namespace_malformed_keys_types_and_widths_fail_closed() {
        use rusqlite::types::Value;
        let (scratch, mut store, profile, manifest) = zero();
        let db = rusqlite::Connection::open(scratch.db()).unwrap();
        db.execute_batch("PRAGMA ignore_check_constraints=ON").unwrap();
        for prefix in [REQUEST, GUARD] {
            let good_key = format!("{prefix}{}", "e".repeat(64));
            let good_value = Value::Blob(if prefix == REQUEST { vec![1] } else { vec![1; 32] });
            let bad_keys = [
                Value::Text(prefix.to_owned()),
                Value::Text(prefix.trim_end_matches(':').to_owned()),
                Value::Text(format!("{prefix}legacy-request")),
                Value::Text(format!("{prefix}{}", "a".repeat(63))),
                Value::Text(format!("{prefix}{}", "a".repeat(65))),
                Value::Text(format!("{prefix}{}", "A".repeat(64))),
                Value::Text(format!("{prefix}{}é", "a".repeat(63))),
                Value::Text(format!("{prefix}{}\0", "a".repeat(63))),
                Value::Blob(good_key.as_bytes().to_vec()),
            ];
            for key in bad_keys {
                db.execute("INSERT INTO meta(key,value) VALUES(?1,?2)", rusqlite::params![key, good_value]).unwrap();
                assert_eq!(store.capture_demo_run(1, &manifest, &profile), Err(DemoControlError::Unavailable), "malformed namespace key {key:?}");
                db.execute("DELETE FROM meta WHERE key=?1", [key]).unwrap();
            }
            let invalid_values = if prefix == REQUEST {
                vec![Value::Integer(1), Value::Real(1.0), Value::Text("x".into()), Value::Blob(vec![]), Value::Blob(vec![0; 65537])]
            } else {
                vec![Value::Integer(1), Value::Real(1.0), Value::Text("x".into()), Value::Blob(vec![]), Value::Blob(vec![0; 31]), Value::Blob(vec![0; 33])]
            };
            for value in invalid_values {
                db.execute("INSERT INTO meta(key,value) VALUES(?1,?2)", rusqlite::params![good_key, value]).unwrap();
                assert_eq!(store.capture_demo_run(1, &manifest, &profile), Err(DemoControlError::Unavailable), "invalid namespace payload {prefix}");
                db.execute("DELETE FROM meta WHERE key=?1", [&good_key]).unwrap();
            }
            for width in if prefix == REQUEST { vec![1, 65536] } else { vec![32] } {
                let bytes = vec![0_u8; width];
                db.execute("INSERT INTO meta(key,value) VALUES(?1,?2)", rusqlite::params![good_key, bytes]).unwrap();
                assert!(store.capture_demo_run(1, &manifest, &profile).is_ok());
                db.execute("DELETE FROM meta WHERE key=?1", [&good_key]).unwrap();
            }
        }
        db.execute_batch("PRAGMA ignore_check_constraints=OFF").unwrap();
    }

    #[test]
    fn snapshot_each_global_namespace_count_is_bounded() {
        let (scratch, mut store, profile, manifest) = zero();
        let db = rusqlite::Connection::open(scratch.db()).unwrap();
        for prefix in [REQUEST, GUARD] {
            db.execute("DELETE FROM meta WHERE key GLOB ?1", [format!("{prefix}*")]).unwrap();
            db.execute("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<10001)
                INSERT INTO meta(key,value) SELECT ?1||printf('%064x',i),zeroblob(?2) FROM n",
                rusqlite::params![prefix, if prefix == REQUEST { 1 } else { 32 }]).unwrap();
            assert_eq!(store.capture_demo_run(1, &manifest, &profile), Err(DemoControlError::Unavailable));
            db.execute("DELETE FROM meta WHERE key=?1", [format!("{prefix}{:064x}", 10001)]).unwrap();
            let snapshot = store.capture_demo_run(1, &manifest, &profile).unwrap();
            assert_eq!(if prefix == REQUEST { snapshot.request_records().len() } else { snapshot.guard_records().len() }, 10000);
            db.execute("DELETE FROM meta WHERE key GLOB ?1", [format!("{prefix}*")]).unwrap();
        }
    }

    #[test]
    fn snapshot_census_uses_shared_aggregate_with_tags_and_selected_state() {
        const CAP: i64 = 64 * 1024 * 1024;
        let (scratch, mut store, profile, manifest) = zero();
        let db = rusqlite::Connection::open(scratch.db()).unwrap();
        for prefix in [REQUEST, GUARD] {
            db.execute("DELETE FROM meta WHERE key GLOB ?1", [format!("{prefix}*")]).unwrap();
        }
        db.execute("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<1023)
            INSERT INTO meta(key,value) SELECT ?1||printf('%064x',i),zeroblob(65536) FROM n", [REQUEST]).unwrap();
        let total: i64 = db.query_row("SELECT sum(16+length(CAST(key AS BLOB))+length(value)) FROM meta WHERE key GLOB ?1",
            [format!("{REQUEST}*")], |row| row.get(0)).unwrap();
        let last_size = 65536 - (total - (CAP - 32));
        assert!((1..=65536).contains(&last_size));
        db.execute("UPDATE meta SET value=zeroblob(?2) WHERE key=?1",
            rusqlite::params![format!("{REQUEST}{:064x}", 1023), last_size]).unwrap();
        let (accounted, payload, count): (i64, i64, i64) = db.query_row(
            "SELECT sum(16+length(CAST(key AS BLOB))+length(value)),sum(length(value)),count(*) FROM meta WHERE key GLOB ?1",
            [format!("{REQUEST}*")], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
        assert_eq!(accounted, CAP - 32);
        assert!(payload < CAP);
        assert!(count < 10000);
        // The census alone is below the cap; existing selected-run bytes make
        // the shared aggregate exceed it. No new payload should be allocated.
        assert_eq!(store.capture_demo_run(1, &manifest, &profile), Err(DemoControlError::Unavailable));
        db.execute("DELETE FROM meta WHERE key GLOB ?1", [format!("{REQUEST}*")]).unwrap();
        let guard = format!("{GUARD}{}", "c".repeat(64));
        db.execute("INSERT INTO meta(key,value) VALUES(?1,?2)", rusqlite::params![guard, vec![0_u8; 32]]).unwrap();
        assert!(store.capture_demo_run(1, &manifest, &profile).is_ok());
    }
}
