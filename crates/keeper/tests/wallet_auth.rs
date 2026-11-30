use anchor_lang::prelude::Pubkey;
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use flashpoint_keeper::{
    api::{LocalApi, ProjectionCache, PublicBehindEdge, MAX_AUTH_BODY_BYTES},
    auth::{AuthError, ServerAuthPolicy, VerifyProof},
    store::{digest_bytes, Store},
};
use solana_keypair::Keypair;
use solana_signer::Signer;
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Barrier,
    },
};
use wallet_auth::Resource;

#[path = "common/web_projection.rs"]
#[allow(dead_code)]
mod web_projection;

const ORIGIN: &str = "http://127.0.0.1:4173";
const GENESIS: [u8; 32] = [7; 32];
const NOW: u64 = 1_000;
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "fp003-wallet-auth-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn db(&self) -> PathBuf {
        self.0.join("keeper.sqlite")
    }
    fn store(&self) -> Store {
        let mut store = Store::open(self.db()).unwrap();
        store
            .bind_chain(GENESIS, market_client::ID.to_bytes())
            .unwrap();
        store
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn signature(wallet: &Keypair, message: &[u8]) -> [u8; 64] {
    wallet.sign_message(message).as_ref().try_into().unwrap()
}
fn proof<'a>(
    challenge: &'a wallet_auth::Challenge,
    account: Pubkey,
    signature: &'a [u8; 64],
) -> VerifyProof<'a> {
    VerifyProof {
        challenge_id: nonce_hex(challenge),
        account,
        signed_message: challenge.as_bytes(),
        signature,
        signature_type: "ed25519",
    }
}
fn nonce_hex(challenge: &wallet_auth::Challenge) -> &str {
    challenge
        .message()
        .lines()
        .find_map(|line| line.strip_prefix("Nonce: "))
        .unwrap()
}

#[test]
fn actual_signed_bytes_issue_one_bound_session_and_restart_preserves_consumption() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let wallet = Keypair::new();
    let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
    assert_eq!(challenge.origin(), ORIGIN);
    assert_eq!(challenge.genesis(), GENESIS);
    assert_eq!(challenge.program(), market_client::ID.to_bytes());
    assert_eq!(challenge.wallet(), wallet.pubkey().to_bytes());
    assert_eq!(challenge.issued_at(), NOW);
    assert_eq!(challenge.expires_at(), 1_300);
    assert!(nonce_hex(&challenge)
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    assert_eq!(nonce_hex(&challenge).len(), 64);
    let sig = signature(&wallet, challenge.as_bytes());
    let grant = store
        .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW + 5)
        .unwrap();
    let token = grant.token().to_owned();
    assert_eq!(token.len(), 43);
    assert_eq!(URL_SAFE_NO_PAD.decode(&token).unwrap().len(), 32);
    assert_eq!(
        grant.principal().session_binding(),
        digest_bytes(token.as_bytes())
    );
    assert_eq!(grant.principal().session_version(), 1);
    assert_eq!(grant.principal().wallet(), wallet.pubkey());
    assert_eq!(grant.principal().genesis(), GENESIS);
    assert_eq!(grant.principal().program(), market_client::ID);
    assert_eq!(grant.principal().expires_at(), 4_605);
    assert_eq!(
        grant.resources(),
        &[Resource::Profile, Resource::Privacy, Resource::X]
    );
    drop(grant);
    assert_eq!(
        store
            .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW + 6)
            .err(),
        Some(AuthError::Refused)
    );
    drop(store);
    let mut store = Store::open(scratch.db()).unwrap();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    assert_eq!(
        store
            .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW + 7)
            .err(),
        Some(AuthError::Refused)
    );
    let principal = store.authenticate_wallet(&policy, &token, NOW + 8).unwrap();
    for resource in [Resource::Profile, Resource::Privacy, Resource::X] {
        store
            .revalidate_wallet(&policy, &principal, resource, NOW + 9)
            .unwrap();
    }
}

#[test]
fn public_auth_is_explicit_and_restart_keeps_nonce_origin_and_logout_fences() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let origin = "https://demo.flashpoint.example";
    let domain = "demo.flashpoint.example";
    let audience = "flashpoint-public-wallet-auth-v1";
    assert!(ServerAuthPolicy::from_store(origin, &store).is_err());
    let policy = ServerAuthPolicy::public_behind_edge(origin, domain, audience, &store).unwrap();
    let wallet = Keypair::new();
    let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
    assert_eq!(challenge.origin(), origin);
    assert_eq!(challenge.domain(), domain);
    assert_eq!(challenge.audience(), audience);
    let sig = signature(&wallet, challenge.as_bytes());
    let local = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    assert_eq!(
        store
            .auth_verify(&local, &proof(&challenge, wallet.pubkey(), &sig), NOW)
            .err(),
        Some(AuthError::Refused)
    );
    let grant = store
        .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW + 1)
        .unwrap();
    let token = grant.token().to_owned();
    drop(grant);
    drop(store);
    let mut store = Store::open(scratch.db()).unwrap();
    let policy = ServerAuthPolicy::public_behind_edge(origin, domain, audience, &store).unwrap();
    assert_eq!(
        store
            .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW + 2)
            .err(),
        Some(AuthError::Refused)
    );
    assert!(store.authenticate_wallet(&policy, &token, NOW + 2).is_ok());
    let principal = store.authenticate_wallet(&policy, &token, NOW + 2).unwrap();
    assert_eq!(
        store
            .revalidate_wallet(&local, &principal, Resource::Profile, NOW + 2)
            .err(),
        Some(AuthError::Refused)
    );
    let other = ServerAuthPolicy::public_behind_edge(
        "https://other.flashpoint.example",
        "other.flashpoint.example",
        audience,
        &store,
    )
    .unwrap();
    assert_eq!(
        store.authenticate_wallet(&other, &token, NOW + 2).err(),
        Some(AuthError::Refused)
    );
    store.logout_wallet(&policy, &token, NOW + 3).unwrap();
    assert_eq!(
        store.authenticate_wallet(&policy, &token, NOW + 4).err(),
        Some(AuthError::Refused)
    );
    assert_eq!(
        store
            .revalidate_wallet(&policy, &principal, Resource::Profile, NOW + 4)
            .err(),
        Some(AuthError::Refused)
    );
    drop(store);
    let mut store = Store::open(scratch.db()).unwrap();
    assert_eq!(
        store.authenticate_wallet(&policy, &token, NOW + 5).err(),
        Some(AuthError::Refused)
    );
}

#[test]
fn public_policy_rejects_wrong_domain_audience_origin_and_store_chain() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    let origin = "https://demo.flashpoint.example";
    let domain = "demo.flashpoint.example";
    let audience = "flashpoint-public-wallet-auth-v1";
    assert_eq!(
        ServerAuthPolicy::public_behind_edge(origin, domain, audience, &store).err(),
        Some(AuthError::BindingUnavailable)
    );
    store
        .bind_chain(GENESIS, market_client::ID.to_bytes())
        .unwrap();
    for (origin, domain, audience) in [
        (origin, "other.flashpoint.example", audience),
        (origin, domain, "flashpoint-local-wallet-auth-v1"),
        ("http://demo.flashpoint.example", domain, audience),
        ("https://demo.flashpoint.example/", domain, audience),
        (ORIGIN, "127.0.0.1:4173", audience),
    ] {
        assert_eq!(
            ServerAuthPolicy::public_behind_edge(origin, domain, audience, &store).err(),
            Some(AuthError::Refused)
        );
    }
    let policy = ServerAuthPolicy::public_behind_edge(origin, domain, audience, &store).unwrap();
    let other_scratch = Scratch::new();
    let mut other = Store::open(other_scratch.db()).unwrap();
    other
        .bind_chain([8; 32], market_client::ID.to_bytes())
        .unwrap();
    assert_eq!(
        other
            .auth_challenge(&policy, Keypair::new().pubkey(), NOW)
            .err(),
        Some(AuthError::BindingUnavailable)
    );
    let wrong_program_scratch = Scratch::new();
    let mut wrong_program = Store::open(wrong_program_scratch.db()).unwrap();
    wrong_program.bind_chain(GENESIS, [9; 32]).unwrap();
    assert_eq!(
        ServerAuthPolicy::public_behind_edge(origin, domain, audience, &wrong_program).err(),
        Some(AuthError::BindingUnavailable)
    );
}

#[test]
fn mutated_actual_message_signature_account_and_type_do_not_consume_nonce() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let wallet = Keypair::new();
    let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
    let sig = signature(&wallet, challenge.as_bytes());
    for field in [
        "Domain:",
        "Audience:",
        "Origin:",
        "Genesis:",
        "Program:",
        "Wallet:",
        "Nonce:",
        "Issued-At:",
        "Expires-At:",
        "Resources:",
    ] {
        let mut changed = challenge.as_bytes().to_vec();
        let offset = challenge.message().find(field).unwrap() + field.len() + 1;
        changed[offset] ^= 1;
        let changed_sig = signature(&wallet, &changed);
        let mutant = VerifyProof {
            signed_message: &changed,
            signature: &changed_sig,
            ..proof(&challenge, wallet.pubkey(), &sig)
        };
        assert_eq!(
            store.auth_verify(&policy, &mutant, NOW).err(),
            Some(AuthError::Refused)
        );
    }
    let mut changed_sig = sig;
    changed_sig[0] ^= 1;
    for mutant in [
        VerifyProof {
            account: Keypair::new().pubkey(),
            ..proof(&challenge, wallet.pubkey(), &sig)
        },
        VerifyProof {
            signature: &changed_sig,
            ..proof(&challenge, wallet.pubkey(), &sig)
        },
        VerifyProof {
            signature_type: "Ed25519",
            ..proof(&challenge, wallet.pubkey(), &sig)
        },
        VerifyProof {
            challenge_id: "00",
            ..proof(&challenge, wallet.pubkey(), &sig)
        },
    ] {
        assert_eq!(
            store.auth_verify(&policy, &mutant, NOW).err(),
            Some(AuthError::Refused)
        );
    }
    assert!(store
        .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW)
        .is_ok());
}

#[test]
fn exact_local_origin_and_actual_chain_are_the_policy_authority() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    assert_eq!(
        ServerAuthPolicy::from_store(ORIGIN, &store).err(),
        Some(AuthError::BindingUnavailable)
    );
    store
        .bind_chain(GENESIS, market_client::ID.to_bytes())
        .unwrap();
    for origin in [
        "http://localhost:4173",
        "http://127.0.0.1:4173/",
        "https://127.0.0.1:4173",
        "http://127.0.0.1:0",
        "http://127.0.0.1:04173",
        "http://user@127.0.0.1:4173",
        "http://127.0.0.1:4173?q=1",
    ] {
        assert!(ServerAuthPolicy::from_store(origin, &store).is_err());
    }
    assert!(ServerAuthPolicy::from_store("http://[::1]:4173", &store).is_ok());
}

#[test]
fn new_origin_refuses_existing_challenge_and_session_without_reinterpreting_them() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let first = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let wallet = Keypair::new();
    let challenge = store.auth_challenge(&first, wallet.pubkey(), NOW).unwrap();
    let sig = signature(&wallet, challenge.as_bytes());
    let second = ServerAuthPolicy::from_store("http://127.0.0.1:5173", &store).unwrap();
    assert_eq!(
        store
            .auth_verify(&second, &proof(&challenge, wallet.pubkey(), &sig), NOW)
            .err(),
        Some(AuthError::Refused)
    );
    let grant = store
        .auth_verify(&first, &proof(&challenge, wallet.pubkey(), &sig), NOW)
        .unwrap();
    assert_eq!(
        store.authenticate_wallet(&second, grant.token(), NOW).err(),
        Some(AuthError::Refused)
    );
    assert_eq!(
        store
            .revalidate_wallet(&second, grant.principal(), Resource::Profile, NOW)
            .err(),
        Some(AuthError::Refused)
    );
    assert!(store
        .authenticate_wallet(&first, grant.token(), NOW)
        .is_ok());
}

#[test]
fn logout_is_persistent_idempotent_and_a_new_login_has_a_new_binding() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let wallet = Keypair::new();
    let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
    let sig = signature(&wallet, challenge.as_bytes());
    let old = store
        .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW)
        .unwrap();
    store.logout_wallet(&policy, old.token(), NOW + 1).unwrap();
    store.logout_wallet(&policy, old.token(), NOW + 2).unwrap();
    assert_eq!(
        store
            .authenticate_wallet(&policy, old.token(), NOW + 3)
            .err(),
        Some(AuthError::Refused)
    );
    assert_eq!(
        store
            .revalidate_wallet(&policy, old.principal(), Resource::X, NOW + 3)
            .err(),
        Some(AuthError::Refused)
    );
    drop(store);
    let mut store = Store::open(scratch.db()).unwrap();
    store.logout_wallet(&policy, old.token(), NOW + 4).unwrap();
    assert_eq!(
        store
            .authenticate_wallet(&policy, old.token(), NOW + 4)
            .err(),
        Some(AuthError::Refused)
    );
    let challenge = store
        .auth_challenge(&policy, wallet.pubkey(), NOW + 5)
        .unwrap();
    let sig = signature(&wallet, challenge.as_bytes());
    let new = store
        .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW + 5)
        .unwrap();
    assert_ne!(
        old.principal().session_binding(),
        new.principal().session_binding()
    );
    assert_eq!(new.principal().session_version(), 1);
    assert_eq!(
        store
            .revalidate_wallet(&policy, old.principal(), Resource::Profile, NOW + 5)
            .err(),
        Some(AuthError::Refused)
    );
}

#[test]
fn expiry_is_strict_and_unknown_or_noncanonical_bearers_never_authenticate() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let wallet = Keypair::new();
    let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
    let sig = signature(&wallet, challenge.as_bytes());
    assert_eq!(
        store
            .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW - 31)
            .err(),
        Some(AuthError::Refused)
    );
    let grant = store
        .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW)
        .unwrap();
    assert!(store
        .authenticate_wallet(&policy, grant.token(), 4_599)
        .is_ok());
    assert_eq!(
        store
            .authenticate_wallet(&policy, grant.token(), 4_600)
            .err(),
        Some(AuthError::Refused)
    );
    assert_eq!(
        store
            .revalidate_wallet(&policy, grant.principal(), Resource::Privacy, 4_600)
            .err(),
        Some(AuthError::Refused)
    );
    for token in [
        "",
        "abc",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA ",
    ] {
        assert_eq!(
            store.authenticate_wallet(&policy, token, NOW).err(),
            Some(AuthError::Refused)
        );
    }
    let challenge = store
        .auth_challenge(&policy, wallet.pubkey(), NOW + 400)
        .unwrap();
    let sig = signature(&wallet, challenge.as_bytes());
    assert_eq!(
        store
            .auth_verify(
                &policy,
                &proof(&challenge, wallet.pubkey(), &sig),
                NOW + 700
            )
            .err(),
        Some(AuthError::Refused)
    );
}

#[test]
fn live_challenge_quota_refuses_without_eviction_and_expired_records_prune() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let wallet = Keypair::new();
    let first = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
    for _ in 1..256 {
        store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
    }
    assert_eq!(
        store.auth_challenge(&policy, wallet.pubkey(), NOW).err(),
        Some(AuthError::QuotaUnavailable)
    );
    let sig = signature(&wallet, first.as_bytes());
    assert!(store
        .auth_verify(&policy, &proof(&first, wallet.pubkey(), &sig), NOW)
        .is_ok());
    assert!(store.auth_challenge(&policy, wallet.pubkey(), NOW).is_ok());
    assert!(store
        .auth_challenge(&policy, wallet.pubkey(), NOW + 300)
        .is_ok());
}

#[test]
fn two_wallet_sessions_remain_separate_and_logout_does_not_revoke_the_other() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let wallets = [Keypair::new(), Keypair::new()];
    let mut grants = Vec::new();
    for wallet in &wallets {
        let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
        let sig = signature(wallet, challenge.as_bytes());
        grants.push(
            store
                .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW)
                .unwrap(),
        );
    }
    assert_ne!(
        grants[0].principal().session_binding(),
        grants[1].principal().session_binding()
    );
    store
        .logout_wallet(&policy, grants[0].token(), NOW)
        .unwrap();
    let remaining = store
        .authenticate_wallet(&policy, grants[1].token(), NOW)
        .unwrap();
    assert_eq!(remaining.wallet(), wallets[1].pubkey());
}

#[test]
fn permanent_writer_lease_and_persistent_nonce_produce_one_concurrent_winner() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let wallet = Keypair::new();
    let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
    let account = wallet.pubkey();
    let sig = signature(&wallet, challenge.as_bytes());
    drop(store);
    let barrier = Arc::new(Barrier::new(2));
    let workers: Vec<_> = (0..2)
        .map(|_| {
            let path = scratch.db();
            let barrier = Arc::clone(&barrier);
            let challenge = challenge.clone();
            std::thread::spawn(move || {
                barrier.wait();
                let Ok(mut store) = Store::open(path) else {
                    return false;
                };
                let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
                store
                    .auth_verify(&policy, &proof(&challenge, account, &sig), NOW)
                    .is_ok()
            })
        })
        .collect();
    assert_eq!(
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .filter(|won| *won)
            .count(),
        1
    );
    let mut store = Store::open(scratch.db()).unwrap();
    assert_eq!(
        store
            .auth_verify(&policy, &proof(&challenge, account, &sig), NOW)
            .err(),
        Some(AuthError::Refused)
    );
}

#[test]
fn durable_auth_state_contains_binding_but_never_raw_bearer() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let wallet = Keypair::new();
    let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
    let sig = signature(&wallet, challenge.as_bytes());
    let grant = store
        .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW)
        .unwrap();
    let token = grant.token().to_owned();
    drop(store);
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    let bytes: Vec<u8> = conn
        .query_row("SELECT value FROM meta WHERE key='auth.v1'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(!bytes
        .windows(token.len())
        .any(|window| window == token.as_bytes()));
    let decoded = URL_SAFE_NO_PAD.decode(token).unwrap();
    assert!(!bytes.windows(decoded.len()).any(|window| window == decoded));
}

#[test]
fn malformed_oversized_and_wrong_storage_type_refuse_before_auth_materialization() {
    for value in [
        vec![b'{'],
        vec![0; 1_048_577],
        br#"{"version":1,"version":1,"challenges":[],"sessions":[]}"#.to_vec(),
        br#"{"version":1,"challenges":[],"sessions":[],"unexpected":true}"#.to_vec(),
        br#"{"version":2,"challenges":[],"sessions":[]}"#.to_vec(),
        br#"{"version":1,"challenges":[],"sessions":[]} trailing"#.to_vec(),
    ] {
        let scratch = Scratch::new();
        let store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        drop(store);
        let conn = rusqlite::Connection::open(scratch.db()).unwrap();
        conn.execute("INSERT INTO meta(key,value) VALUES('auth.v1',?1)", [&value])
            .unwrap();
        drop(conn);
        let mut store = Store::open(scratch.db()).unwrap();
        assert_eq!(
            store
                .auth_challenge(&policy, Pubkey::new_unique(), NOW)
                .err(),
            Some(AuthError::StorageUnavailable)
        );
        assert_eq!(
            store
                .authenticate_wallet(&policy, "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", NOW)
                .err(),
            Some(AuthError::StorageUnavailable)
        );
    }
    let scratch = Scratch::new();
    let store = scratch.store();
    drop(store);
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints=ON; INSERT INTO meta(key,value) VALUES('auth.v1','not a BLOB');").unwrap();
    drop(conn);
    // The existing owner detects the CHECK violation even before auth reads it.
    let error = Store::open(scratch.db()).err().unwrap();
    assert_eq!(error.0, "SQLite integrity failure");
}

#[test]
fn changed_chain_binding_refuses_a_previous_policy_and_principal() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
    let wallet = Keypair::new();
    let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
    let sig = signature(&wallet, challenge.as_bytes());
    let grant = store
        .auth_verify(&policy, &proof(&challenge, wallet.pubkey(), &sig), NOW)
        .unwrap();
    drop(store);
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    let new_genesis = [9; 32];
    let mut bytes = new_genesis.to_vec();
    bytes.extend(market_client::ID.to_bytes());
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key='chain_genesis'",
        [new_genesis.as_slice()],
    )
    .unwrap();
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key='chain_digest'",
        [digest_bytes(&bytes).as_slice()],
    )
    .unwrap();
    drop(conn);
    let mut store = Store::open(scratch.db()).unwrap();
    assert_eq!(
        store.authenticate_wallet(&policy, grant.token(), NOW).err(),
        Some(AuthError::BindingUnavailable)
    );
    assert_eq!(
        store
            .revalidate_wallet(&policy, grant.principal(), Resource::Profile, NOW)
            .err(),
        Some(AuthError::BindingUnavailable)
    );
}

#[test]
fn errors_format_only_static_categories() {
    for error in [
        AuthError::Refused,
        AuthError::EntropyUnavailable,
        AuthError::ClockUnavailable,
        AuthError::QuotaUnavailable,
        AuthError::StorageUnavailable,
        AuthError::BindingUnavailable,
    ] {
        let expected = if error == AuthError::Refused {
            "auth_refused"
        } else {
            "auth_unavailable"
        };
        assert_eq!(error.to_string(), expected);
        assert_eq!(error.wire_category(), expected);
    }
}

const PUBLIC_ORIGIN: &str = "https://demo.flashpoint.example";
const PUBLIC_DOMAIN: &str = "demo.flashpoint.example";
const PUBLIC_API_ORIGIN: &str = "https://api.flashpoint.example:8443";
const PUBLIC_API_HOST: &str = "api.flashpoint.example:8443";
const PUBLIC_AUDIENCE: &str = "flashpoint-public-wallet-auth-v1";

fn public_api(store: &Store, api_origin: &str) -> LocalApi {
    let profile = PublicBehindEdge::new(
        "127.0.0.1:0",
        PUBLIC_ORIGIN,
        PUBLIC_DOMAIN,
        PUBLIC_AUDIENCE,
        api_origin,
        store,
    )
    .unwrap();
    let (source, mut chain, mut context) = web_projection::fixture();
    chain.genesis = GENESIS;
    context.genesis = GENESIS;
    let cache = ProjectionCache::new(&source, Some(&chain), context).unwrap();
    LocalApi::bind_public_behind_edge(profile, cache).unwrap()
}

fn browser_post(
    path: &str,
    host: &str,
    origin: &str,
    site: &str,
    body: &serde_json::Value,
    extra: &str,
) -> Vec<u8> {
    let body = serde_json::to_vec(body).unwrap();
    let mut request = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: {site}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}\r\n",
        body.len()
    ).into_bytes();
    request.extend(body);
    request
}

#[track_caller]
fn wire_json(response: &[u8], status: u16) -> serde_json::Value {
    assert!(
        response.starts_with(format!("HTTP/1.1 {status} ").as_bytes()),
        "{}",
        String::from_utf8_lossy(response)
    );
    let end = response
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .unwrap()
        + 4;
    serde_json::from_slice(&response[end..]).unwrap()
}

#[test]
fn public_api_profile_is_explicit_canonical_and_preserves_local_admission() {
    let scratch = Scratch::new();
    let store = scratch.store();
    for address in ["0.0.0.0:8080", "0.0.0.0:65535", "127.0.0.1:0", "[::1]:0"] {
        assert!(
            PublicBehindEdge::new(
                address,
                PUBLIC_ORIGIN,
                PUBLIC_DOMAIN,
                PUBLIC_AUDIENCE,
                PUBLIC_API_ORIGIN,
                &store
            )
            .is_ok(),
            "{address}"
        );
    }
    for address in [
        "0.0.0.0:0",
        "0.0.0.0:08080",
        "127.0.0.2:8080",
        "192.0.2.1:8080",
        "[::]:8080",
        "localhost:8080",
        "*:8080",
    ] {
        assert!(
            PublicBehindEdge::new(
                address,
                PUBLIC_ORIGIN,
                PUBLIC_DOMAIN,
                PUBLIC_AUDIENCE,
                PUBLIC_API_ORIGIN,
                &store
            )
            .is_err(),
            "{address}"
        );
    }
    assert!(LocalApi::validate_bind("0.0.0.0:8080").is_err());
    assert!(LocalApi::validate_bind("192.0.2.1:8080").is_err());
    assert!(LocalApi::validate_web_origin(PUBLIC_ORIGIN).is_err());
    for (origin, domain, audience, api_origin) in [
        (
            "http://demo.flashpoint.example",
            PUBLIC_DOMAIN,
            PUBLIC_AUDIENCE,
            PUBLIC_API_ORIGIN,
        ),
        (
            PUBLIC_ORIGIN,
            "other.flashpoint.example",
            PUBLIC_AUDIENCE,
            PUBLIC_API_ORIGIN,
        ),
        (
            PUBLIC_ORIGIN,
            PUBLIC_DOMAIN,
            "flashpoint-local-wallet-auth-v1",
            PUBLIC_API_ORIGIN,
        ),
        (
            PUBLIC_ORIGIN,
            PUBLIC_DOMAIN,
            PUBLIC_AUDIENCE,
            "https://api.flashpoint.example/",
        ),
        (
            PUBLIC_ORIGIN,
            PUBLIC_DOMAIN,
            PUBLIC_AUDIENCE,
            "https://127.0.0.1:8080",
        ),
        (
            PUBLIC_ORIGIN,
            PUBLIC_DOMAIN,
            PUBLIC_AUDIENCE,
            "https://api.flashpoint.example:443",
        ),
        (
            PUBLIC_ORIGIN,
            PUBLIC_DOMAIN,
            PUBLIC_AUDIENCE,
            "https://user@api.flashpoint.example",
        ),
    ] {
        assert!(
            PublicBehindEdge::new("127.0.0.1:0", origin, domain, audience, api_origin, &store)
                .is_err()
        );
    }
    let unbound_scratch = Scratch::new();
    let unbound = Store::open(unbound_scratch.db()).unwrap();
    assert!(PublicBehindEdge::new(
        "127.0.0.1:0",
        PUBLIC_ORIGIN,
        PUBLIC_DOMAIN,
        PUBLIC_AUDIENCE,
        PUBLIC_API_ORIGIN,
        &unbound
    )
    .is_err());
}

#[test]
fn public_api_challenge_uses_fixed_frontend_policy_and_exact_cors_without_cookie() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let api = public_api(&store, PUBLIC_API_ORIGIN);
    for site in ["cross-site", "same-site"] {
        let request = format!("GET /health HTTP/1.1\r\nHost: {PUBLIC_API_HOST}\r\nOrigin: {PUBLIC_ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: {site}\r\n\r\n");
        let response = api.response_with_store(request.as_bytes(), &mut store);
        wire_json(&response, 503);
        assert!(String::from_utf8(response)
            .unwrap()
            .contains(&format!("Access-Control-Allow-Origin: {PUBLIC_ORIGIN}\r\n")));
    }
    let wallet = Keypair::new();
    for host in [
        PUBLIC_API_HOST.to_owned(),
        api.local_addr().unwrap().to_string(),
    ] {
        let request = browser_post(
            "/v1/auth/challenge",
            &host,
            PUBLIC_ORIGIN,
            "cross-site",
            &serde_json::json!({"wallet":wallet.pubkey().to_string()}),
            "",
        );
        let response = api.response_with_store(&request, &mut store);
        let challenge = wire_json(&response, 200);
        assert_eq!(challenge["origin"], PUBLIC_ORIGIN);
        assert_eq!(challenge["domain"], PUBLIC_DOMAIN);
        assert_eq!(challenge["audience"], PUBLIC_AUDIENCE);
        assert_eq!(challenge["genesis"], bs58::encode(GENESIS).into_string());
        assert_eq!(challenge["program"], market_client::ID.to_string());
        assert_eq!(challenge["wallet"], wallet.pubkey().to_string());
        let message = challenge["message"].as_str().unwrap();
        let rules = wallet_auth::Policy::public_behind_edge(
            PUBLIC_ORIGIN,
            PUBLIC_DOMAIN,
            PUBLIC_AUDIENCE,
            GENESIS,
            market_client::ID.to_bytes(),
        )
        .unwrap();
        let issued_at = challenge["issued_at"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap();
        let canonical =
            wallet_auth::parse_challenge(message.as_bytes(), &rules, issued_at).unwrap();
        assert_eq!(canonical.as_bytes(), message.as_bytes());
        assert_eq!(canonical.wallet(), wallet.pubkey().to_bytes());
        assert_eq!(
            nonce_hex(&canonical),
            challenge["challenge_id"].as_str().unwrap()
        );
        assert_eq!(
            canonical.expires_at().to_string(),
            challenge["expires_at"].as_str().unwrap()
        );
        assert!(message.starts_with("Flashpoint public wallet authentication v1\n"));
        assert!(message.contains("This signature authorizes profile access, not spending, withdrawal or lifecycle operations."));
        assert!(message.contains(&format!("Origin: {PUBLIC_ORIGIN}\n")));
        assert!(!message.contains(PUBLIC_API_HOST));
        let wire = String::from_utf8(response).unwrap();
        assert!(wire.contains(&format!(
            "Access-Control-Allow-Origin: {PUBLIC_ORIGIN}\r\nVary: Origin\r\n"
        )));
        assert!(!wire.contains("Access-Control-Allow-Origin: *"));
        assert!(!wire.to_ascii_lowercase().contains("cookie"));
        assert!(!wire.contains("Access-Control-Allow-Credentials"));
    }
}

#[test]
fn public_api_does_not_admit_origin_host_forwarded_or_cookie_authority() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let api = public_api(&store, PUBLIC_API_ORIGIN);
    let wallet = Keypair::new();
    let body = serde_json::json!({"wallet":wallet.pubkey().to_string()});
    for (host, origin, site, extra) in [
        (PUBLIC_API_HOST, "https://evil.example", "cross-site", ""),
        (PUBLIC_API_HOST, PUBLIC_API_ORIGIN, "cross-site", ""),
        ("evil.example", PUBLIC_ORIGIN, "cross-site", ""),
        (PUBLIC_DOMAIN, PUBLIC_ORIGIN, "cross-site", ""),
        (
            "api.flashpoint.example:08443",
            PUBLIC_ORIGIN,
            "cross-site",
            "",
        ),
        (PUBLIC_API_HOST, PUBLIC_ORIGIN, "same-origin", ""),
        (PUBLIC_API_HOST, PUBLIC_ORIGIN, "none", ""),
        (
            PUBLIC_API_HOST,
            PUBLIC_ORIGIN,
            "cross-site",
            "Forwarded: host=evil.example;proto=https\r\n",
        ),
        (
            PUBLIC_API_HOST,
            PUBLIC_ORIGIN,
            "cross-site",
            "X-Forwarded-Host: demo.flashpoint.example\r\n",
        ),
        (
            PUBLIC_API_HOST,
            PUBLIC_ORIGIN,
            "cross-site",
            "X-Forwarded-Proto: https\r\n",
        ),
        (
            PUBLIC_API_HOST,
            PUBLIC_ORIGIN,
            "cross-site",
            "Cookie: bearer=fake\r\n",
        ),
    ] {
        let request = browser_post("/v1/auth/challenge", host, origin, site, &body, extra);
        let response = api.response_with_store(&request, &mut store);
        assert_eq!(wire_json(&response, 400)["error"], "invalid_request");
        assert!(!String::from_utf8(response)
            .unwrap()
            .contains("Access-Control-Allow-Origin"));
    }
    let api = public_api(&store, PUBLIC_ORIGIN);
    for site in ["cross-site", "same-site"] {
        let request = browser_post(
            "/v1/auth/challenge",
            PUBLIC_DOMAIN,
            PUBLIC_ORIGIN,
            site,
            &body,
            "",
        );
        wire_json(&api.response_with_store(&request, &mut store), 400);
    }
    let request = browser_post(
        "/v1/auth/challenge",
        PUBLIC_DOMAIN,
        PUBLIC_ORIGIN,
        "same-origin",
        &body,
        "",
    );
    wire_json(&api.response_with_store(&request, &mut store), 200);
}

#[test]
fn public_api_same_store_login_social_write_logout_and_chain_fences_are_retained() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.migrate_social().unwrap();
    let api = public_api(&store, PUBLIC_API_ORIGIN);
    assert!(
        Store::open(scratch.db()).is_err(),
        "the original Store still owns the only writer lease"
    );
    let wallet = Keypair::new();
    let request = browser_post(
        "/v1/auth/challenge",
        PUBLIC_API_HOST,
        PUBLIC_ORIGIN,
        "cross-site",
        &serde_json::json!({"wallet":wallet.pubkey().to_string()}),
        "",
    );
    wire_json(&api.response(&request), 503);
    let challenge = wire_json(&api.response_with_store(&request, &mut store), 200);
    let message = challenge["message"].as_str().unwrap();
    let sig = signature(&wallet, message.as_bytes());
    let verify = serde_json::json!({
        "challenge_id":challenge["challenge_id"], "account":wallet.pubkey().to_string(),
        "signed_message":STANDARD.encode(message), "signature":STANDARD.encode(sig), "signature_type":"ed25519"
    });
    let request = browser_post(
        "/v1/auth/verify",
        PUBLIC_API_HOST,
        PUBLIC_ORIGIN,
        "cross-site",
        &verify,
        "",
    );
    let grant = wire_json(&api.response_with_store(&request, &mut store), 200);
    let bearer = format!(
        "Authorization: Bearer {}\r\n",
        grant["token"].as_str().unwrap()
    );
    wire_json(&api.response_with_store(&request, &mut store), 401);
    let create = browser_post(
        "/v1/profile/create",
        PUBLIC_API_HOST,
        PUBLIC_ORIGIN,
        "cross-site",
        &serde_json::json!({}),
        &bearer,
    );
    assert_eq!(
        wire_json(&api.response_with_store(&create, &mut store), 200)["wallet"],
        wallet.pubkey().to_string()
    );
    let logout = browser_post(
        "/v1/auth/logout",
        PUBLIC_API_HOST,
        PUBLIC_ORIGIN,
        "cross-site",
        &serde_json::json!({}),
        &bearer,
    );
    assert_eq!(
        wire_json(&api.response_with_store(&logout, &mut store), 200)["logged_out"],
        true
    );
    wire_json(&api.response_with_store(&create, &mut store), 401);
    let other_scratch = Scratch::new();
    let mut other = Store::open(other_scratch.db()).unwrap();
    other
        .bind_chain([8; 32], market_client::ID.to_bytes())
        .unwrap();
    wire_json(&api.response_with_store(&request, &mut other), 503);
    assert!(Store::open(scratch.db()).is_err());
}

#[test]
fn public_api_preflight_and_request_bounds_keep_closed_inputs() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let api = public_api(&store, PUBLIC_API_ORIGIN);
    let request = format!("OPTIONS /v1/auth/challenge HTTP/1.1\r\nHost: {PUBLIC_API_HOST}\r\nOrigin: {PUBLIC_ORIGIN}\r\nAccess-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: content-type\r\n\r\n");
    let response = api.response_with_store(request.as_bytes(), &mut store);
    assert!(response.starts_with(b"HTTP/1.1 204 "));
    let response = String::from_utf8(response).unwrap();
    assert!(response.contains(&format!("Access-Control-Allow-Origin: {PUBLIC_ORIGIN}\r\n")));
    assert!(response.contains("Access-Control-Allow-Headers: content-type\r\n"));
    assert!(!response.contains("Credentials"));
    for request in [
        request.replace(PUBLIC_ORIGIN, "https://evil.example"),
        request.replace("Headers: content-type", "Headers: content-type,cookie"),
        request.replace("Method: POST", "Method: GET"),
    ] {
        wire_json(
            &api.response_with_store(request.as_bytes(), &mut store),
            400,
        );
    }
    let oversized = browser_post(
        "/v1/auth/challenge",
        PUBLIC_API_HOST,
        PUBLIC_ORIGIN,
        "cross-site",
        &serde_json::json!({"wallet":"x".repeat(MAX_AUTH_BODY_BYTES)}),
        "",
    );
    wire_json(&api.response_with_store(&oversized, &mut store), 413);
}

#[test]
fn public_index_only_adapter_reuses_health_cache_and_refuses_market_projection() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let profile = PublicBehindEdge::new(
        "127.0.0.1:0",
        PUBLIC_ORIGIN,
        PUBLIC_DOMAIN,
        PUBLIC_AUDIENCE,
        PUBLIC_API_ORIGIN,
        &store,
    )
    .unwrap();
    let health = serde_json::json!({"schema_version":1, "coverage":"unavailable", "genesis":bs58::encode(GENESIS).into_string()});
    let api = LocalApi::bind_indexer_public_behind_edge(profile, &health).unwrap();
    assert!(Store::open(scratch.db()).is_err());
    for (path, status) in [("/health", 503), ("/markets", 503)] {
        let request = format!("GET {path} HTTP/1.1\r\nHost: {PUBLIC_API_HOST}\r\nOrigin: {PUBLIC_ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: cross-site\r\n\r\n");
        let response = api.response_with_store(request.as_bytes(), &mut store);
        let value = wire_json(&response, status);
        assert_eq!(value["status"], 503);
        assert_eq!(value["title"], "Service Unavailable");
        assert_ne!(value, health);
        assert!(String::from_utf8(response)
            .unwrap()
            .contains(&format!("Access-Control-Allow-Origin: {PUBLIC_ORIGIN}\r\n")));
    }
}

// BEGIN FP005 PUBLIC READ VIEW REFUSAL CONTROLS.
fn public_unproved_read(api: &LocalApi, path: &str, store: Option<&mut Store>) -> serde_json::Value {
    let request = format!("GET {path} HTTP/1.1\r\nHost: {PUBLIC_API_HOST}\r\n\r\n");
    let response = match store {
        Some(store) => api.response_with_store(request.as_bytes(), store),
        None => api.response(request.as_bytes()),
    };
    assert!(response.starts_with(b"HTTP/1.1 503 "), "PUBLIC_READ_VIEW_REQUIRED: {}", String::from_utf8_lossy(&response));
    assert!(String::from_utf8_lossy(&response).contains("Content-Type: application/problem+json"));
    let body = wire_json(&response, 503);
    assert_eq!(body["status"], 503);
    body
}
fn unproved_financial_model() -> flashpoint_keeper::indexer::read_api::FinancialReadModel {
    use flashpoint_keeper::indexer::{accounting::{AccountingProjection, Availability}, read_api::FinancialReadModel};
    FinancialReadModel::from_projection(AccountingProjection {
        as_of: 100, availability: Availability::Available,
        markets: Default::default(), positions: Default::default(), referrers: Default::default(),
        subjects: Default::default(), missing_prefix: Default::default(), analytics: Default::default(),
    }, 1_800_000_000).unwrap()
}
#[test]
fn public_arbitrary_healthy_cache_and_models_do_not_admit_any_read_route() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let api = public_api(&store, PUBLIC_API_ORIGIN).with_financial_model(unproved_financial_model());
    let wallet = Pubkey::new_unique().to_string();
    let routes = ["/health".to_owned(), "/markets".to_owned(), "/v1/history".to_owned(),
        "/v1/leaderboard".to_owned(), format!("/v1/wallets/{wallet}/portfolio"),
        format!("/v1/profiles/{wallet}"),
        format!("/v1/share/{wallet}?source_id=7&fixture_id=1&market_id={}&period=all-time", "00".repeat(32)),
        "/v1/demo/catalog".to_owned(), "/v1/demo/runs/1".to_owned(),
        format!("/v1/demo/runs/1/intents/{}", "00".repeat(32)),
        format!("/v1/demo/runs/1/markets/{}/current-source", "00".repeat(32))];
    for path in routes {
        public_unproved_read(&api, &path, Some(&mut store));
        public_unproved_read(&api, &path, None);
    }
    // Missing read evidence grants no authority and removes no private owner.
    let wallet = Keypair::new();
    let request = browser_post("/v1/auth/challenge", PUBLIC_API_HOST, PUBLIC_ORIGIN,
        "cross-site", &serde_json::json!({"wallet":wallet.pubkey().to_string()}), "");
    wire_json(&api.response_with_store(&request, &mut store), 200);
}
#[test]
fn public_generic_setter_matrix_cannot_promote_unproved_inputs() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let mut api = public_api(&store, PUBLIC_API_ORIGIN);
    let (source, mut chain, mut context) = web_projection::fixture();
    chain.genesis = GENESIS; context.genesis = GENESIS;
    public_unproved_read(&api, "/health", Some(&mut store));
    api.replace_cache(ProjectionCache::new(&source, Some(&chain), context).unwrap());
    public_unproved_read(&api, "/health", Some(&mut store));
    api.replace_indexer_health(&serde_json::json!({"healthy":true,"finalized_current":true})).unwrap();
    public_unproved_read(&api, "/health", Some(&mut store));
    api = api.with_financial_model(unproved_financial_model());
    public_unproved_read(&api, "/v1/history", Some(&mut store));
    api.replace_financial_model(unproved_financial_model()).unwrap();
    public_unproved_read(&api, "/v1/history", Some(&mut store));
    api.clear_financial_model();
    public_unproved_read(&api, "/health", Some(&mut store));
    // Invalid replacement cannot reopen a formerly admitted read path.
    assert!(api.replace_indexer_health(&serde_json::json!({"overflow":"x".repeat(1_048_577)})).is_err());
    public_unproved_read(&api, "/health", Some(&mut store));
}
#[test]
fn public_missing_evidence_refuses_foreign_and_reopened_stores() {
    let scratch = Scratch::new(); let mut store = scratch.store();
    let api = public_api(&store, PUBLIC_API_ORIGIN);
    public_unproved_read(&api, "/health", Some(&mut store));
    let foreign = Scratch::new(); let mut other = foreign.store();
    public_unproved_read(&api, "/health", Some(&mut other));
    drop(store); let mut reopened = Store::open(scratch.db()).unwrap();
    public_unproved_read(&api, "/health", Some(&mut reopened));
}
#[test]
fn public_socket_adapters_refuse_missing_evidence_and_local_cache_stays_available() {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::Duration;
    for borrowed in [false, true] {
        let scratch = Scratch::new(); let mut store = scratch.store();
        let api = public_api(&store, PUBLIC_API_ORIGIN); let address = api.local_addr().unwrap();
        let mut client = TcpStream::connect(address).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        client.write_all(format!("GET /health HTTP/1.1\r\nHost: {PUBLIC_API_HOST}\r\n\r\n").as_bytes()).unwrap();
        if borrowed { assert!(api.serve_ready_with_store(&mut store).unwrap()); }
        else { api.serve_one().unwrap(); }
        let mut response = Vec::new(); client.read_to_end(&mut response).unwrap();
        assert!(response.starts_with(b"HTTP/1.1 503 "), "PUBLIC_READ_VIEW_REQUIRED");
        assert_eq!(wire_json(&response, 503)["status"], 503);
    }
    let scratch = Scratch::new(); let mut store = scratch.store();
    let health = serde_json::json!({"healthy":true});
    let local = LocalApi::bind_indexer_with_store("127.0.0.1:0", &health, ORIGIN, &store).unwrap();
    let request = format!("GET /health HTTP/1.1\r\nHost: {}\r\n\r\n", local.local_addr().unwrap());
    assert_eq!(wire_json(&local.response_with_store(request.as_bytes(), &mut store), 200), health);
}
// END FP005 PUBLIC READ VIEW REFUSAL CONTROLS.
