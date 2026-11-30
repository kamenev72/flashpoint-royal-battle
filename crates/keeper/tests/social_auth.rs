use flashpoint_keeper::{
    auth::{
        AuthError, AuthResult, ServerAuthPolicy, SessionGrant, VerifiedWalletPrincipal, VerifyProof,
    },
    indexer::store::{IndexBatch, IndexBinding},
    social::{
        profile::{Profile, ProfileConsent, XEvidenceClass, XObservationMethod},
        x_link::{
            Callback, EntropyError, OAuthConfig, PreparedXLink, ProtocolBinding, RandomSource,
            XLinkProtocol,
        },
        x_provider::{
            MeRequest, ProviderError, ProviderResponse, SyntheticXProvider, TokenExchangeRequest,
            XProvider,
        },
    },
    store::{digest_bytes, Store},
};
use rusqlite::Connection;
use solana_keypair::Keypair;
use solana_signer::Signer;
use std::{
    cell::Cell,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

const ORIGIN: &str = "http://127.0.0.1:4173";
const REDIRECT: &str = "http://127.0.0.1:4173/x/callback";
const GENESIS: [u8; 32] = [7; 32];
const NOW: u64 = 1_000;
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "fp004-social-auth-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn db(&self) -> PathBuf {
        self.0.join("keeper.sqlite")
    }
    fn store(&self) -> Store {
        let mut store = Store::open(self.db()).unwrap();
        store
            .bind_chain(GENESIS, market_client::ID.to_bytes())
            .unwrap();
        store.migrate_social().unwrap();
        store
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn login(store: &mut Store, policy: &ServerAuthPolicy, wallet: &Keypair) -> SessionGrant {
    let challenge = store.auth_challenge(policy, wallet.pubkey(), NOW).unwrap();
    let signature: [u8; 64] = wallet
        .sign_message(challenge.as_bytes())
        .as_ref()
        .try_into()
        .unwrap();
    store
        .auth_verify(
            policy,
            &VerifyProof {
                challenge_id: challenge
                    .message()
                    .lines()
                    .find_map(|line| line.strip_prefix("Nonce: "))
                    .unwrap(),
                account: wallet.pubkey(),
                signed_message: challenge.as_bytes(),
                signature: &signature,
                signature_type: "ed25519",
            },
            NOW,
        )
        .unwrap()
}
fn opt_in() -> ProfileConsent {
    ProfileConsent {
        reveal_open_positions: true,
        x_public_link: true,
    }
}
fn setup(
    store: &mut Store,
    policy: &ServerAuthPolicy,
    principal: &VerifiedWalletPrincipal,
) -> Profile {
    store
        .create_verified_social_profile(policy, principal, || Ok(NOW))
        .unwrap();
    store
        .update_verified_social_consent(policy, principal, 0, opt_in(), || Ok(NOW))
        .unwrap()
}
fn binding(
    store: &mut Store,
    policy: &ServerAuthPolicy,
    principal: &VerifiedWalletPrincipal,
) -> ProtocolBinding {
    store
        .verified_social_x_binding(policy, principal, || Ok(NOW))
        .unwrap()
}
struct Entropy(u8);
impl RandomSource for Entropy {
    fn fill_random(&mut self, bytes: &mut [u8]) -> Result<(), EntropyError> {
        bytes.fill(self.0);
        self.0 += 1;
        Ok(())
    }
}
fn protocol() -> XLinkProtocol {
    XLinkProtocol::new(
        OAuthConfig::new("synthetic-public-client", REDIRECT).unwrap(),
        4,
    )
    .unwrap()
}
fn provider(id: &str) -> SyntheticXProvider {
    SyntheticXProvider::new(
        ProviderResponse::synthetic(200, br#"{"token_type":"bearer","access_token":"fixture-ephemeral-token","scope":"tweet.read users.read"}"#.to_vec(), 1),
        ProviderResponse::synthetic(200, format!(r#"{{"data":{{"id":"{id}","username":"same_handle"}}}}"#).into_bytes(), 1),
    )
}
fn prepared(value: &ProtocolBinding, id: &str) -> PreparedXLink {
    prepared_at(value, id, NOW)
}
fn prepared_at(value: &ProtocolBinding, id: &str, observed_at: u64) -> PreparedXLink {
    let protocol = protocol();
    let begin = protocol.begin(value, NOW, &mut Entropy(1)).unwrap();
    protocol
        .consume_callback(
            Callback::authorized(begin.state(), REDIRECT, "fixture-code"),
            Some(value),
            NOW,
        )
        .unwrap()
        .exchange(&mut provider(id))
        .unwrap()
        .prepare_commit(Some(value), observed_at)
        .unwrap()
}
fn assert_unchanged(store: &Store, before: &Profile) {
    assert_eq!(
        store.social_profile(before.wallet).unwrap().as_ref(),
        Some(before)
    );
}
fn late_clock(result: AuthResult<u64>) -> impl FnMut() -> AuthResult<u64> {
    let calls = Cell::new(0);
    move || {
        let next = calls.get() + 1;
        calls.set(next);
        if next == 1 {
            Ok(NOW)
        } else {
            result
        }
    }
}

#[test]
fn verified_profile_mutations_reuse_the_native_principal_and_aggregate_cas() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let wallet = Keypair::new();
    let grant = login(&mut store, &policy, &wallet);
    let authenticated = store
        .authenticate_wallet(&policy, grant.token(), NOW)
        .unwrap();
    let profile = store
        .create_verified_social_profile(&policy, &authenticated, || Ok(NOW))
        .unwrap();
    assert_eq!(profile.wallet, wallet.pubkey().to_bytes());
    assert_eq!(profile.consent, ProfileConsent::default());
    let updated = store
        .update_verified_social_profile(
            &policy,
            &authenticated,
            0,
            Some("Алиса <profile>"),
            || Ok(NOW),
        )
        .unwrap();
    assert_eq!(updated.version, 1);
    assert!(store
        .update_verified_social_profile(&policy, &authenticated, 0, Some("stale"), || Ok(NOW))
        .is_err());
    assert_unchanged(&store, &updated);
    let consent = store
        .update_verified_social_consent(&policy, &authenticated, 1, opt_in(), || Ok(NOW))
        .unwrap();
    assert_eq!(consent.version, 2);
    assert!(consent.consent.reveal_open_positions);
    assert_eq!(
        store.chain_binding().unwrap(),
        Some((GENESIS, market_client::ID.to_bytes()))
    );
}

#[test]
fn same_x_identity_keeps_independently_authenticated_wallet_profiles_separate() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let first = login(&mut store, &policy, &Keypair::new());
    let second = login(&mut store, &policy, &Keypair::new());
    for grant in [&first, &second] {
        setup(&mut store, &policy, grant.principal());
        let expected = binding(&mut store, &policy, grant.principal());
        let linked = store
            .commit_verified_social_x(
                &policy,
                grant.principal(),
                &prepared(&expected, "18446744073709551615"),
                || Ok(NOW),
            )
            .unwrap();
        assert_eq!(linked.wallet, grant.principal().wallet().to_bytes());
        assert_eq!(linked.x_link.unwrap().x_id, "18446744073709551615");
    }
    assert_ne!(first.principal().wallet(), second.principal().wallet());
    assert_eq!(
        store
            .social_profile(first.principal().wallet().to_bytes())
            .unwrap()
            .unwrap()
            .version,
        2
    );
    assert_eq!(
        store
            .social_profile(second.principal().wallet().to_bytes())
            .unwrap()
            .unwrap()
            .version,
        2
    );
}

#[test]
fn persistent_logout_refuses_every_profile_consumer_after_restart() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let grant = login(&mut store, &policy, &Keypair::new());
    let before = setup(&mut store, &policy, grant.principal());
    let expected = binding(&mut store, &policy, grant.principal());
    let prepared = prepared(&expected, "42");
    store.logout_wallet(&policy, grant.token(), NOW).unwrap();
    drop(store);
    let mut store = Store::open(scratch.db()).unwrap();
    assert!(store
        .create_verified_social_profile(&policy, grant.principal(), || Ok(NOW))
        .is_err());
    assert!(store
        .update_verified_social_profile(&policy, grant.principal(), 1, Some("revoked"), || Ok(NOW))
        .is_err());
    assert!(store
        .update_verified_social_consent(
            &policy,
            grant.principal(),
            1,
            ProfileConsent::default(),
            || Ok(NOW)
        )
        .is_err());
    assert!(store
        .unlink_verified_social_x(&policy, grant.principal(), 1, || Ok(NOW))
        .is_err());
    assert!(store
        .verified_social_x_binding(&policy, grant.principal(), || Ok(NOW))
        .is_err());
    assert!(store
        .commit_verified_social_x(&policy, grant.principal(), &prepared, || Ok(NOW))
        .is_err());
    assert_unchanged(&store, &before);
}

#[test]
fn postcallback_expiry_and_clock_failure_roll_back_creation() {
    for result in [Ok(4_600), Err(AuthError::ClockUnavailable)] {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let grant = login(&mut store, &policy, &Keypair::new());
        assert!(store
            .create_verified_social_profile(&policy, grant.principal(), late_clock(result))
            .is_err());
        assert!(store
            .social_profile(grant.principal().wallet().to_bytes())
            .unwrap()
            .is_none());
    }
}

#[test]
fn postcallback_expiry_and_clock_failure_roll_back_all_payload_mutations() {
    for result in [Ok(4_600), Err(AuthError::ClockUnavailable)] {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let grant = login(&mut store, &policy, &Keypair::new());
        let before = setup(&mut store, &policy, grant.principal());
        assert!(store
            .update_verified_social_profile(
                &policy,
                grant.principal(),
                1,
                Some("must rollback"),
                late_clock(result)
            )
            .is_err());
        assert_unchanged(&store, &before);
        assert!(store
            .update_verified_social_consent(
                &policy,
                grant.principal(),
                1,
                ProfileConsent::default(),
                late_clock(result)
            )
            .is_err());
        assert_unchanged(&store, &before);
        assert!(store
            .unlink_verified_social_x(&policy, grant.principal(), 1, late_clock(result))
            .is_err());
        assert_unchanged(&store, &before);
        let expected = binding(&mut store, &policy, grant.principal());
        assert!(store
            .commit_verified_social_x(
                &policy,
                grant.principal(),
                &prepared(&expected, "42"),
                late_clock(result)
            )
            .is_err());
        assert_unchanged(&store, &before);
    }
}

#[test]
fn changed_chain_binding_refuses_payload_without_touching_it() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let grant = login(&mut store, &policy, &Keypair::new());
    let before = setup(&mut store, &policy, grant.principal());
    let conn = Connection::open(scratch.db()).unwrap();
    let genesis = [8; 32];
    let mut bytes = genesis.to_vec();
    bytes.extend_from_slice(&market_client::ID.to_bytes());
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key='chain_genesis'",
        [genesis.as_slice()],
    )
    .unwrap();
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key='chain_digest'",
        [digest_bytes(&bytes).as_slice()],
    )
    .unwrap();
    drop(conn);
    assert_eq!(
        store
            .update_verified_social_profile(
                &policy,
                grant.principal(),
                1,
                Some("wrong chain"),
                || Ok(NOW)
            )
            .err(),
        Some(AuthError::BindingUnavailable)
    );
    assert_unchanged(&store, &before);
}

#[test]
fn begin_binding_requires_current_express_x_consent() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let grant = login(&mut store, &policy, &Keypair::new());
    assert!(store
        .verified_social_x_binding(&policy, grant.principal(), || Ok(NOW))
        .is_err());
    store
        .create_verified_social_profile(&policy, grant.principal(), || Ok(NOW))
        .unwrap();
    assert!(store
        .verified_social_x_binding(&policy, grant.principal(), || Ok(NOW))
        .is_err());
    store
        .update_verified_social_consent(&policy, grant.principal(), 0, opt_in(), || Ok(NOW))
        .unwrap();
    let value = binding(&mut store, &policy, grant.principal());
    assert_eq!(*value.wallet(), grant.principal().wallet().to_bytes());
    assert_eq!(value.session_version(), grant.principal().session_version());
    assert_eq!(
        *value.session_binding(),
        grant.principal().session_binding()
    );
    assert_eq!(*value.genesis(), grant.principal().genesis());
    assert_eq!(*value.program(), grant.principal().program().to_bytes());
    assert_eq!(value.expires_at_unix_s(), grant.principal().expires_at());
    assert_eq!((value.consent_version(), value.link_version()), (1, 1));
    assert!(value.public_link_consent());
}

#[test]
fn x_commit_persists_only_minimal_simulated_observation_and_consumes_cas() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let grant = login(&mut store, &policy, &Keypair::new());
    setup(&mut store, &policy, grant.principal());
    let expected = binding(&mut store, &policy, grant.principal());
    let prepared = prepared(&expected, "9007199254740993");
    let linked = store
        .commit_verified_social_x(&policy, grant.principal(), &prepared, || Ok(NOW))
        .unwrap();
    let observation = linked.x_link.as_ref().unwrap();
    assert_eq!(observation.x_id, "9007199254740993");
    assert_eq!(observation.observed_at, NOW);
    assert_eq!(observation.method, XObservationMethod::OAuth2PkceS256);
    assert_eq!(observation.evidence, XEvidenceClass::Simulated);
    assert!(store
        .commit_verified_social_x(&policy, grant.principal(), &prepared, || Ok(NOW))
        .is_err());
    assert_unchanged(&store, &linked);
    drop(store);
    let conn = Connection::open(scratch.db()).unwrap();
    let bytes: Vec<u8> = conn
        .query_row(
            "SELECT value FROM meta WHERE key=?1",
            [format!("social_profile/{}", grant.principal().wallet())],
            |row| row.get(0),
        )
        .unwrap();
    for forbidden in [
        b"fixture-code".as_slice(),
        b"fixture-ephemeral-token".as_slice(),
        b"synthetic-public-client".as_slice(),
        grant.token().as_bytes(),
    ] {
        assert!(!bytes
            .windows(forbidden.len())
            .any(|window| window == forbidden));
    }
    drop(conn);
    let store = Store::open(scratch.db()).unwrap();
    assert_unchanged(&store, &linked);
}

#[test]
fn x_commit_checks_every_protocol_binding_against_current_opaque_principal() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let grant = login(&mut store, &policy, &Keypair::new());
    let before = setup(&mut store, &policy, grant.principal());
    let value = binding(&mut store, &policy, grant.principal());
    for changed in 0..8 {
        let invalid = ProtocolBinding::new(
            if changed == 0 {
                [9; 32]
            } else {
                *value.wallet()
            },
            value.session_version() + u64::from(changed == 1),
            if changed == 2 {
                [9; 32]
            } else {
                *value.session_binding()
            },
            if changed == 3 {
                [9; 32]
            } else {
                *value.genesis()
            },
            if changed == 4 {
                [9; 32]
            } else {
                *value.program()
            },
            value.expires_at_unix_s() + u64::from(changed == 5),
            value.consent_version() + u64::from(changed == 6),
            value.link_version() + u64::from(changed == 7),
            true,
        );
        assert!(
            store
                .commit_verified_social_x(
                    &policy,
                    grant.principal(),
                    &prepared(&invalid, "42"),
                    || Ok(NOW)
                )
                .is_err(),
            "binding field {changed}"
        );
        assert_unchanged(&store, &before);
    }
}

#[test]
fn callback_after_unlink_or_consent_revocation_cannot_restore_the_public_link() {
    for unlink in [false, true] {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let grant = login(&mut store, &policy, &Keypair::new());
        setup(&mut store, &policy, grant.principal());
        let value = binding(&mut store, &policy, grant.principal());
        let prepared = prepared(&value, "42");
        let before = if unlink {
            store
                .unlink_verified_social_x(&policy, grant.principal(), 1, || Ok(NOW))
                .unwrap()
        } else {
            store
                .update_verified_social_consent(
                    &policy,
                    grant.principal(),
                    1,
                    ProfileConsent::default(),
                    || Ok(NOW),
                )
                .unwrap()
        };
        assert!(store
            .commit_verified_social_x(&policy, grant.principal(), &prepared, || Ok(NOW))
            .is_err());
        assert_unchanged(&store, &before);
        assert!(before.public().x_link.is_none());
    }
}

#[test]
fn new_session_for_the_same_wallet_cannot_commit_an_old_session_callback() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let wallet = Keypair::new();
    let first = login(&mut store, &policy, &wallet);
    let before = setup(&mut store, &policy, first.principal());
    let value = binding(&mut store, &policy, first.principal());
    let prepared = prepared(&value, "42");
    store.logout_wallet(&policy, first.token(), NOW).unwrap();
    let second = login(&mut store, &policy, &wallet);
    assert!(store
        .commit_verified_social_x(&policy, second.principal(), &prepared, || Ok(NOW))
        .is_err());
    assert_unchanged(&store, &before);
}

#[test]
fn x_observation_cannot_claim_a_future_trusted_commit_time() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let grant = login(&mut store, &policy, &Keypair::new());
    let before = setup(&mut store, &policy, grant.principal());
    let value = binding(&mut store, &policy, grant.principal());
    let prepared = prepared_at(&value, "42", NOW + 1);
    assert!(store
        .commit_verified_social_x(&policy, grant.principal(), &prepared, || Ok(NOW))
        .is_err());
    assert_unchanged(&store, &before);
}

#[test]
fn prepared_callback_past_original_attempt_deadline_is_refused_even_with_live_session() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let grant = login(&mut store, &policy, &Keypair::new());
    let before = setup(&mut store, &policy, grant.principal());
    let value = binding(&mut store, &policy, grant.principal());
    let prepared = prepared(&value, "42");
    assert!(NOW + 300 < grant.principal().expires_at());
    assert!(store
        .commit_verified_social_x(&policy, grant.principal(), &prepared, || Ok(NOW + 300))
        .is_err());
    assert_unchanged(&store, &before);
}

#[test]
fn attempt_deadline_crossed_after_social_write_rolls_back_callback_payload() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let grant = login(&mut store, &policy, &Keypair::new());
    let before = setup(&mut store, &policy, grant.principal());
    let value = binding(&mut store, &policy, grant.principal());
    let prepared = prepared(&value, "42");
    assert!(store
        .commit_verified_social_x(
            &policy,
            grant.principal(),
            &prepared,
            late_clock(Ok(NOW + 300))
        )
        .is_err());
    assert_unchanged(&store, &before);
}

#[test]
fn expired_principal_and_invalid_payload_leave_current_profile_unchanged() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let grant = login(&mut store, &policy, &Keypair::new());
    let before = setup(&mut store, &policy, grant.principal());
    assert!(store
        .update_verified_social_profile(&policy, grant.principal(), 1, Some("expired"), || Ok(
            grant.principal().expires_at()
        ))
        .is_err());
    assert!(store
        .update_verified_social_profile(&policy, grant.principal(), 1, Some(" bad name "), || Ok(
            NOW
        ))
        .is_err());
    assert!(store
        .create_verified_social_profile(&policy, grant.principal(), || Ok(NOW))
        .is_err());
    assert_unchanged(&store, &before);
}

#[test]
fn provider_exchange_is_outside_sql_and_a_concurrent_profile_change_refuses_commit() {
    struct ChangingProvider<'a> {
        store: &'a mut Store,
        policy: &'a ServerAuthPolicy,
        principal: &'a VerifiedWalletPrincipal,
        inner: SyntheticXProvider,
        updated: Option<Profile>,
    }
    impl XProvider for ChangingProvider<'_> {
        fn exchange_code(
            &mut self,
            request: &TokenExchangeRequest,
        ) -> Result<ProviderResponse, ProviderError> {
            self.inner.exchange_code(request)
        }
        fn get_me(&mut self, request: &MeRequest) -> Result<ProviderResponse, ProviderError> {
            self.updated = Some(
                self.store
                    .update_verified_social_profile(
                        self.policy,
                        self.principal,
                        1,
                        Some("changed during exchange"),
                        || Ok(NOW),
                    )
                    .unwrap(),
            );
            self.inner.get_me(request)
        }
    }
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let grant = login(&mut store, &policy, &Keypair::new());
    setup(&mut store, &policy, grant.principal());
    let value = binding(&mut store, &policy, grant.principal());
    let protocol = protocol();
    let begin = protocol.begin(&value, NOW, &mut Entropy(1)).unwrap();
    let pending = protocol
        .consume_callback(
            Callback::authorized(begin.state(), REDIRECT, "fixture-code"),
            Some(&value),
            NOW,
        )
        .unwrap();
    let mut provider = ChangingProvider {
        store: &mut store,
        policy: &policy,
        principal: grant.principal(),
        inner: provider("42"),
        updated: None,
    };
    let prepared = pending
        .exchange(&mut provider)
        .unwrap()
        .prepare_commit(Some(&value), NOW)
        .unwrap();
    let before = provider.updated.take().unwrap();
    drop(provider);
    assert!(store
        .commit_verified_social_x(&policy, grant.principal(), &prepared, || Ok(NOW))
        .is_err());
    assert_unchanged(&store, &before);
}

#[test]
fn provider_outage_does_not_write_social_payload_or_change_chain_tracking() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let index_binding = IndexBinding {
        genesis: GENESIS,
        program: market_client::ID.to_bytes(),
        abi_digest: [4; 32],
        manifest_digest: [5; 32],
    };
    store.migrate_index(&index_binding).unwrap();
    store
        .commit_index_batch(
            &index_binding,
            &IndexBatch {
                cursor: vec![1, 2, 3],
                watermark: 7,
                ..IndexBatch::default()
            },
        )
        .unwrap();
    let index_before = store.index_snapshot().unwrap();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let grant = login(&mut store, &policy, &Keypair::new());
    let before = setup(&mut store, &policy, grant.principal());
    let value = binding(&mut store, &policy, grant.principal());
    let protocol = protocol();
    let begin = protocol.begin(&value, NOW, &mut Entropy(1)).unwrap();
    let pending = protocol
        .consume_callback(
            Callback::authorized(begin.state(), REDIRECT, "fixture-code"),
            Some(&value),
            NOW,
        )
        .unwrap();
    let mut failed = SyntheticXProvider::new(
        ProviderResponse::synthetic(503, Vec::new(), 1),
        ProviderResponse::synthetic(503, Vec::new(), 1),
    );
    assert!(pending.exchange(&mut failed).is_err());
    assert_unchanged(&store, &before);
    assert_eq!(store.context_floor().unwrap(), 0);
    assert_eq!(
        store.chain_binding().unwrap(),
        Some((GENESIS, market_client::ID.to_bytes()))
    );
    let conn = Connection::open(scratch.db()).unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT count(*) FROM meta WHERE key LIKE 'social_profile/%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(store.index_snapshot().unwrap(), index_before);
}
