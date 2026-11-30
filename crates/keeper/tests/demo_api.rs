//! Synthetic HTTP controls; RAM signers never leave this fixture.
use anchor_lang::{
    prelude::Pubkey,
    solana_program::{
        bpf_loader_upgradeable, clock::Clock, program_option::COption, program_pack::Pack,
    },
    AccountSerialize,
};
use anchor_spl::token::spl_token::state::{Account, AccountState, Mint};
use base64::{engine::general_purpose::STANDARD, Engine};
use flashpoint_keeper::{
    api::{DemoObservationSource, LocalApi, PublicBehindEdge},
    auth::{ServerAuthPolicy, VerifiedWalletPrincipal, VerifyProof},
    indexer::run::abi_digest,
    planner::PlannerPolicy,
    public_replay::{Catalog, Manifest},
    reconcile::{
        demo_snapshot_keys, prove_demo_context, prove_demo_snapshot, AdmittedDemoContext,
        AdmittedDemoSnapshot, DemoProfile, DevnetProfile, DevnetProfileBindings, ExpectedRoles,
        ReconcileError, ReconcileRequest,
    },
    rpc::{
        AccountSnapshot, Commitment, LatestBlockhash, RpcAccount, RpcError, SignatureSnapshot,
        SignatureStatus,
    },
    sender::SenderRpc,
    store::{digest_bytes, Observation, Store},
};
use market_client::state;
use serde_json::{json, Value};
use solana_keypair::Keypair;
use solana_signer::Signer;
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};
const PLANNER: PlannerPolicy = PlannerPolicy {
    admission_window_slots: 50,
};
const GENESIS: [u8; 32] = [9; 32];
const ORIGIN: &str = "https://demo.flashpoint.example";
const LOCAL_READ_ORIGIN: &str = "http://127.0.0.1:4173";
static NEXT: AtomicU64 = AtomicU64::new(0);
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "fp005-demo-api-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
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
fn catalog() -> Catalog {
    Catalog::from_bytes(include_bytes!("../../../research/fp005/catalog.json")).unwrap()
}
fn manifest() -> Manifest {
    Manifest::from_bytes(
        include_bytes!("../../../research/fp005/reconstructions/england-argentina-2026.json"),
        catalog().item("england-argentina-2026").unwrap(),
    )
    .unwrap()
}
/// Seconds after Start at which the approved Manifest delivers `modeled_s`.
/// Revision.ts and the observed native clock follow delivery, not the modeled
/// football clock; every goal TTL predicate is preserved by the schedule.
fn delivered_s(modeled_s: u64) -> u64 {
    manifest().delivery_elapsed_ms(modeled_s * 1_000).unwrap() / 1_000
}
fn bank(admin: [u8; 32], slot: u64, unix_seconds: i64) -> (DevnetProfile, AccountSnapshot) {
    bank_with_roles(admin, slot, unix_seconds, false)
}
fn bank_with_roles(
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

fn admitted(admin: [u8; 32], slot: u64, seconds: i64) -> (DevnetProfile, AdmittedDemoContext) {
    let (profile, snapshot) = bank(admin, slot, seconds);
    let context = prove_demo_context(&profile, GENESIS, abi_digest(), 10, 11, &snapshot).unwrap();
    (profile, context)
}

fn login(
    store: &mut Store,
    policy: &ServerAuthPolicy,
    wallet: &Keypair,
) -> (String, VerifiedWalletPrincipal) {
    let challenge = store
        .auth_challenge(policy, wallet.pubkey(), now())
        .unwrap();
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
            now(),
        )
        .unwrap();
    let token = grant.token().to_owned();
    let principal = store.authenticate_wallet(policy, &token, now()).unwrap();
    (token, principal)
}

struct SyntheticSource {
    admin: [u8; 32],
    profile: DevnetProfile,
    reads: AtomicU64,
    snapshots: AtomicU64,
    db: PathBuf,
    fail: bool,
    snapshots_good: AtomicBool,
    offset_seconds: AtomicU64,
    revoke_on_snapshot: AtomicBool,
    revoke: Option<Vec<u8>>,
}
impl DemoObservationSource for SyntheticSource {
    fn current_context(
        &self,
        profile: &DevnetProfile,
        minimum: u64,
    ) -> Result<AdmittedDemoContext, ReconcileError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        // A separate writer may commit while this read callback runs.
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        conn.busy_timeout(std::time::Duration::ZERO).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE; ROLLBACK;").unwrap();
        if let Some(bytes) = self
            .revoke
            .as_ref()
            .filter(|_| !self.revoke_on_snapshot.load(Ordering::Relaxed))
        {
            conn.execute("UPDATE meta SET value=?1 WHERE key='auth.v1'", [bytes])
                .unwrap();
        }
        if self.fail {
            return Err(ReconcileError::Chain);
        }
        let (p, c) = admitted(
            self.admin,
            minimum.max(100),
            (now() + self.offset_seconds.load(Ordering::Relaxed)) as i64,
        );
        assert_eq!(p.digest(), profile.digest());
        Ok(c)
    }
    fn finalized_snapshot(
        &self,
        profile: &DevnetProfile,
        request: &ReconcileRequest,
    ) -> Result<AdmittedDemoSnapshot, ReconcileError> {
        self.snapshots.fetch_add(1, Ordering::Relaxed);
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        conn.busy_timeout(std::time::Duration::ZERO).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE; ROLLBACK;").unwrap();
        if let Some(bytes) = self
            .revoke
            .as_ref()
            .filter(|_| self.revoke_on_snapshot.load(Ordering::Relaxed))
        {
            conn.execute("UPDATE meta SET value=?1 WHERE key='auth.v1'", [bytes])
                .unwrap();
        }
        if !self.snapshots_good.load(Ordering::Relaxed) {
            return Err(ReconcileError::Chain);
        }
        let slot = request.persisted_floor.max(request.observed_floor).max(100);
        let (_, mut snapshot) = bank(
            self.admin,
            slot,
            (now() + self.offset_seconds.load(Ordering::Relaxed)) as i64,
        );
        for _ in demo_snapshot_keys(profile, request)?.iter().skip(6) {
            snapshot.accounts.push(None);
        }
        prove_demo_snapshot(profile, GENESIS, abi_digest(), 10, slot, request, &snapshot)
    }
}
fn setup(
    scratch: &Scratch,
    wrong_role: bool,
    fail: bool,
    revoke: bool,
) -> (LocalApi, Store, String, Arc<SyntheticSource>) {
    let mut s = Store::open(scratch.db()).unwrap();
    s.bind_chain(GENESIS, market_client::ID.to_bytes()).unwrap();
    let policy = ServerAuthPolicy::public_behind_edge(
        ORIGIN,
        "demo.flashpoint.example",
        wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
        &s,
    )
    .unwrap();
    let wallet = Keypair::new();
    let (token, _) = login(&mut s, &policy, &wallet);
    // Generate the revocation afterimage through the sole native auth owner.
    // The callback injects these opaque synthetic bytes; it has no auth parser.
    let revoke_afterimage = if revoke {
        let conn = rusqlite::Connection::open(scratch.db()).unwrap();
        let active: Vec<u8> = conn
            .query_row("SELECT value FROM meta WHERE key='auth.v1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        s.logout_wallet(&policy, &token, now()).unwrap();
        let revoked: Vec<u8> = conn
            .query_row("SELECT value FROM meta WHERE key='auth.v1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        conn.execute("UPDATE meta SET value=?1 WHERE key='auth.v1'", [active])
            .unwrap();
        Some(revoked)
    } else {
        None
    };
    let admin = if wrong_role {
        [8; 32]
    } else {
        wallet.pubkey().to_bytes()
    };
    let (profile, _) = admitted(admin, 100, now() as i64);
    let source = Arc::new(SyntheticSource {
        admin,
        profile: profile.clone(),
        reads: AtomicU64::new(0),
        snapshots: AtomicU64::new(0),
        db: scratch.db(),
        fail,
        snapshots_good: AtomicBool::new(false),
        offset_seconds: AtomicU64::new(0),
        revoke_on_snapshot: AtomicBool::new(false),
        revoke: revoke_afterimage,
    });
    let api = base_api(&s)
        .with_demo_control(
            catalog(),
            vec![manifest()],
            profile,
            source.clone(),
            PLANNER,
        )
        .unwrap();
    (api, s, token, source)
}
fn base_api(store: &Store) -> LocalApi {
    let edge = PublicBehindEdge::new(
        "127.0.0.1:0",
        ORIGIN,
        "demo.flashpoint.example",
        wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
        "https://api.flashpoint.example",
        store,
    )
    .unwrap();
    LocalApi::bind_indexer_public_behind_edge(edge, &json!({"healthy":true})).unwrap()
}


// Owner regressions explicitly read the same borrowed Store through localhost.
// PublicBehindEdge retains its independent owned-view admission boundary.
fn local_read_base_api(store: &Store) -> LocalApi {
    LocalApi::bind_indexer_with_store(
        "127.0.0.1:0",
        &json!({"healthy":true}),
        LOCAL_READ_ORIGIN,
        store,
    )
    .unwrap()
}
fn synthetic_local_read_api(store: &Store, source: &Arc<SyntheticSource>) -> LocalApi {
    local_read_base_api(store)
        .with_demo_control(
            catalog(),
            vec![manifest()],
            source.profile.clone(),
            source.clone(),
            PLANNER,
        )
        .unwrap()
}
fn request_local_get(
    api: &LocalApi,
    store: &mut Store,
    method: &str,
    path: &str,
    body: Option<&Value>,
    token: Option<&str>,
    extra: &str,
) -> (u16, Value, String) {
    assert_eq!(method, "GET");
    assert!(body.is_none());
    assert!(token.is_none());
    let headers = format!("Origin: {LOCAL_READ_ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n{extra}");
    request(api, store, method, path, body, token, &headers)
}

fn request(
    api: &LocalApi,
    store: &mut Store,
    method: &str,
    path: &str,
    body: Option<&Value>,
    token: Option<&str>,
    extra: &str,
) -> (u16, Value, String) {
    let payload = body.map(Value::to_string).unwrap_or_default();
    let mut h = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\n",
        api.local_addr().unwrap()
    );
    if let Some(t) = token {
        h.push_str(&format!("Authorization: Bearer {t}\r\n"));
    }
    if body.is_some() {
        h.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            payload.len()
        ));
    }
    h.push_str(extra);
    h.push_str("\r\n");
    h.push_str(&payload);
    let raw = String::from_utf8(api.response_with_store(h.as_bytes(), store)).unwrap();
    let status = raw.split(' ').nth(1).unwrap().parse().unwrap();
    let value = serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap_or(Value::Null);
    (status, value, raw)
}
fn start() -> Value {
    json!({"match_id":"england-argentina-2026","source_digest":manifest().archive_digest.iter().map(|b|format!("{b:02x}")).collect::<String>(),"run_id":"1","request_id":"start-1","expected_cursor":"0","consent_version":1})
}
fn schema(value: &Value, name: &str) {
    let doc: Value =
        serde_json::from_slice(include_bytes!("../../../docs/api/openapi.json")).unwrap();
    validate(value, &doc["components"]["schemas"][name], &doc);
}
fn validate(value: &Value, s: &Value, doc: &Value) {
    if let Some(r) = s["$ref"].as_str() {
        return validate(value, doc.pointer(&r[1..]).unwrap(), doc);
    }
    if let Some(options) = s["oneOf"].as_array().or_else(|| s["anyOf"].as_array()) {
        let success = options
            .iter()
            .filter(|o| std::panic::catch_unwind(|| validate(value, o, doc)).is_ok())
            .count();
        assert!(success >= 1);
        return;
    }
    if value.is_null() {
        assert!(
            s["type"] == "null"
                || s["type"]
                    .as_array()
                    .is_some_and(|a| a.contains(&json!("null")))
        );
        return;
    }
    match s["type"]
        .as_str()
        .or_else(|| s["type"].as_array().and_then(|a| a[0].as_str()))
    {
        Some("object") => {
            let o = value.as_object().unwrap();
            for r in s["required"].as_array().unwrap() {
                assert!(o.contains_key(r.as_str().unwrap()), "missing {r}");
            }
            for (k, v) in o {
                assert!(s["properties"].get(k).is_some(), "unknown {k}");
                validate(v, &s["properties"][k], doc);
            }
        }
        Some("array") => {
            let a = value.as_array().unwrap();
            if let Some(n) = s["maxItems"].as_u64() {
                assert!(a.len() <= n as usize);
            }
            for v in a {
                validate(v, &s["items"], doc);
            }
        }
        Some("string") => {
            let v = value.as_str().unwrap();
            if let Some(n) = s["minLength"].as_u64() {
                assert!(v.chars().count() >= n as usize);
            }
            if let Some(n) = s["maxLength"].as_u64() {
                assert!(v.chars().count() <= n as usize);
            }
            if s.get("x-atomic-max").is_some() {
                let n = v.parse::<u64>().unwrap();
                assert_eq!(n.to_string(), v);
            }
        }
        Some("integer") => {
            let n = value.as_u64().unwrap();
            if let Some(m) = s["minimum"].as_u64() {
                assert!(n >= m);
            }
            if let Some(m) = s["maximum"].as_u64() {
                assert!(n <= m);
            }
        }
        Some("boolean") => assert!(value.is_boolean()),
        _ => panic!("unsupported schema {s}"),
    }
    if let Some(e) = s["enum"].as_array() {
        assert!(e.contains(value));
    }
}
#[test]
fn public_catalog_and_start_read_retry_conform_to_the_generated_contract() {
    let scratch = Scratch::new();
    let (api, mut s, token, source) = setup(&scratch, false, false, false);
    let read_api = synthetic_local_read_api(&s, &source);
    let (code, catalog, _) = request_local_get(&read_api, &mut s, "GET", "/v1/demo/catalog", None, None, "");
    assert_eq!(code, 200);
    schema(&catalog, "DemoCatalog");
    assert_eq!(source.reads.load(Ordering::Relaxed), 0);
    let first = request(
        &api,
        &mut s,
        "POST",
        "/v1/demo/runs",
        Some(&start()),
        Some(&token),
        "",
    );
    assert_eq!(first.0, 200);
    schema(&first.1, "DemoRunState");
    assert!(first.1["intents"].as_array().unwrap().is_empty());
    assert!(!first.2.contains(&token));
    let retry = request(
        &api,
        &mut s,
        "POST",
        "/v1/demo/runs",
        Some(&start()),
        Some(&token),
        "",
    );
    assert_eq!(retry.1, first.1);
    let read = request_local_get(&read_api, &mut s, "GET", "/v1/demo/runs/1", None, None, "");
    assert_eq!(read.1, first.1);
    assert_eq!(source.reads.load(Ordering::Relaxed), 2);
    assert_eq!(
        request_local_get(&read_api, &mut s, "GET", "/v1/demo/runs/2", None, None, "").0,
        404
    );
    assert_eq!(
        request_local_get(&read_api, &mut s, "GET", "/v1/demo/runs/01", None, None, "").0,
        400
    );
}
#[test]
fn invalid_transport_and_untrusted_body_never_allocate_or_read_rpc() {
    let scratch = Scratch::new();
    let (api, mut s, token, source) = setup(&scratch, false, false, false);
    for (k, v) in [
        ("operator_wallet", json!("forged")),
        ("expected_cursor", json!("00")),
        ("run_id", json!(1)),
        ("request_id", json!("bad!")),
        ("consent_version", json!(2)),
        ("through_seq", json!("1")),
    ] {
        let mut b = start();
        b[k] = v;
        assert_eq!(
            request(
                &api,
                &mut s,
                "POST",
                "/v1/demo/runs",
                Some(&b),
                Some(&token),
                ""
            )
            .0,
            400
        );
    }
    for extra in [
        "Origin: https://evil.example\r\n",
        "Cookie: session=forged\r\n",
        "X-Forwarded-Host: api.flashpoint.example\r\n",
    ] {
        assert_eq!(
            request(
                &api,
                &mut s,
                "POST",
                "/v1/demo/runs",
                Some(&start()),
                Some(&token),
                extra
            )
            .0,
            400
        );
    }
    assert_eq!(source.reads.load(Ordering::Relaxed), 0);
    assert!(s.demo_run(1).unwrap().is_none());
}
#[test]
fn authentication_precedes_rpc_and_current_role_and_logout_fences_refuse_commit() {
    let scratch = Scratch::new();
    let (api, mut s, token, source) = setup(&scratch, false, false, false);
    for t in [None, Some("bogus")] {
        assert_eq!(
            request(&api, &mut s, "POST", "/v1/demo/runs", Some(&start()), t, "").0,
            401
        );
    }
    assert_eq!(source.reads.load(Ordering::Relaxed), 0);
    let policy = ServerAuthPolicy::public_behind_edge(
        ORIGIN,
        "demo.flashpoint.example",
        wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
        &s,
    )
    .unwrap();
    s.logout_wallet(&policy, &token, now()).unwrap();
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs",
            Some(&start()),
            Some(&token),
            ""
        )
        .0,
        401
    );
    let scratch2 = Scratch::new();
    let (api, mut s, token, _) = setup(&scratch2, true, false, false);
    let r = request(
        &api,
        &mut s,
        "POST",
        "/v1/demo/runs",
        Some(&start()),
        Some(&token),
        "",
    );
    assert_eq!(r.0, 403);
    assert!(r.2.starts_with("HTTP/1.1 403 Forbidden"));
    assert!(s.demo_run(1).unwrap().is_none());
    let scratch3 = Scratch::new();
    let (api, mut s, token, _) = setup(&scratch3, false, false, true);
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs",
            Some(&start()),
            Some(&token),
            ""
        )
        .0,
        401
    );
    assert!(s.demo_run(1).unwrap().is_none());
}
#[test]
fn unavailable_readback_and_cross_run_request_leave_source_unchanged() {
    let scratch = Scratch::new();
    let (api, mut s, token, source) = setup(&scratch, false, true, false);
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs",
            Some(&start()),
            Some(&token),
            ""
        )
        .0,
        503
    );
    assert!(s.demo_run(1).unwrap().is_none());
    assert_eq!(source.snapshots.load(Ordering::Relaxed), 0);
    let scratch2 = Scratch::new();
    let (api, mut s, token, _) = setup(&scratch2, false, false, false);
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs",
            Some(&start()),
            Some(&token),
            ""
        )
        .0,
        200
    );
    let mut b = start();
    b["run_id"] = json!("2");
    let r = request(
        &api,
        &mut s,
        "POST",
        "/v1/demo/runs",
        Some(&b),
        Some(&token),
        "",
    );
    assert_eq!(r.0, 409);
    assert!(r.2.starts_with("HTTP/1.1 409 Conflict"));
    assert!(s.demo_run(2).unwrap().is_none());
    let b = json!({"request_id":"advance-1","expected_cursor":"0","through_seq":"1","consent_version":1});
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs/1/advance",
            Some(&b),
            Some(&token),
            ""
        )
        .0,
        503
    );
    assert_eq!(s.demo_run(1).unwrap().unwrap().cursor, 0);
}

#[test]
fn preflight_is_closed_and_bound_to_the_existing_explicit_origin() {
    let scratch = Scratch::new();
    let (api, mut s, _, source) = setup(&scratch, false, false, false);
    let headers="Origin: https://demo.flashpoint.example\r\nAccess-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: authorization,content-type\r\n";
    let result = request(
        &api,
        &mut s,
        "OPTIONS",
        "/v1/demo/runs",
        None,
        None,
        headers,
    );
    assert_eq!(result.0, 204);
    assert!(result
        .2
        .contains("Access-Control-Allow-Origin: https://demo.flashpoint.example\r\n"));
    assert!(result
        .2
        .contains("Access-Control-Allow-Headers: content-type,authorization\r\n"));
    for bad in [
        headers.replace(
            "authorization,content-type",
            "authorization,cookie,content-type",
        ),
        headers.replace("https://demo.flashpoint.example", "https://evil.example"),
        headers.replace("POST", "GET"),
    ] {
        assert_eq!(
            request(&api, &mut s, "OPTIONS", "/v1/demo/runs", None, None, &bad).0,
            400
        );
    }
    assert_eq!(source.reads.load(Ordering::Relaxed), 0);
    assert!(s.demo_run(1).unwrap().is_none());
}
#[test]
fn expired_session_and_body_bound_refuse_before_any_source_read() {
    let scratch = Scratch::new();
    let (api, mut s, _, source) = setup(&scratch, false, false, false);
    let policy = ServerAuthPolicy::public_behind_edge(
        ORIGIN,
        "demo.flashpoint.example",
        wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
        &s,
    )
    .unwrap();
    let wallet = Keypair::new();
    let past = now() - 7200;
    let c = s.auth_challenge(&policy, wallet.pubkey(), past).unwrap();
    let sig: [u8; 64] = wallet
        .sign_message(c.as_bytes())
        .as_ref()
        .try_into()
        .unwrap();
    let nonce = c
        .message()
        .lines()
        .find_map(|l| l.strip_prefix("Nonce: "))
        .unwrap();
    let grant = s
        .auth_verify(
            &policy,
            &VerifyProof {
                challenge_id: nonce,
                account: wallet.pubkey(),
                signed_message: c.as_bytes(),
                signature: &sig,
                signature_type: "ed25519",
            },
            past,
        )
        .unwrap();
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs",
            Some(&start()),
            Some(grant.token()),
            ""
        )
        .0,
        401
    );
    let mut body = start();
    body["request_id"] = json!("a".repeat(16_384));
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs",
            Some(&body),
            Some("bogus"),
            ""
        )
        .0,
        413
    );
    assert_eq!(source.reads.load(Ordering::Relaxed), 0);
    assert!(s.demo_run(1).unwrap().is_none());
}

#[test]
fn joint_native_snapshot_yields_exact_typed_intents_and_immutable_retry() {
    let scratch = Scratch::new();
    let (api, mut s, token, source) = setup(&scratch, false, false, false);
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs",
            Some(&start()),
            Some(&token),
            ""
        )
        .0,
        200
    );
    source.snapshots_good.store(true, Ordering::Relaxed);
    source.offset_seconds.store(delivered_s(3301), Ordering::Relaxed);
    let b = json!({"request_id":"advance-6","expected_cursor":"0","through_seq":"6","consent_version":1});
    let first = request(
        &api,
        &mut s,
        "POST",
        "/v1/demo/runs/1/advance",
        Some(&b),
        Some(&token),
        "",
    );
    assert_eq!(first.0, 200, "{}", first.2);
    schema(&first.1, "DemoRunState");
    let intents = first.1["intents"].as_array().unwrap();
    assert!(!intents.is_empty());
    let outcome = s.demo_run(1).unwrap().unwrap();
    assert_eq!(intents.len(), outcome.intent_ids.len());
    for (wire, id) in intents.iter().zip(&outcome.intent_ids) {
        let stored = s.intent(*id).unwrap().unwrap();
        let command = flashpoint_keeper::planner::decode_command(&stored.command).unwrap();
        assert_eq!(
            flashpoint_keeper::planner::command_id(&command).unwrap(),
            *id
        );
        assert_eq!(
            wire["intent_id"],
            json!(id.iter().map(|b| format!("{b:02x}")).collect::<String>())
        );
        assert_eq!(wire["basis"]["seq"], json!(command.basis.seq.to_string()));
        assert_eq!(
            wire["original_terms"]["canonical_hex"],
            json!(command
                .original_terms
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>())
        );
        let wallets = wire["required_wallets"].as_array().unwrap();
        let mut sorted = wallets.clone();
        sorted.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        sorted.dedup();
        assert_eq!(*wallets, sorted);
    }
    let reads = source.snapshots.load(Ordering::Relaxed);
    let retry = request(
        &api,
        &mut s,
        "POST",
        "/v1/demo/runs/1/advance",
        Some(&b),
        Some(&token),
        "",
    );
    assert_eq!(retry.0, 200);
    assert_eq!(retry.1, first.1);
    assert_eq!(source.snapshots.load(Ordering::Relaxed), reads);
    let stale =
        json!({"request_id":"stale","expected_cursor":"0","through_seq":"7","consent_version":1});
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs/1/advance",
            Some(&stale),
            Some(&token),
            ""
        )
        .0,
        409
    );
    assert_eq!(s.demo_run(1).unwrap().unwrap(), outcome);
}
#[test]
fn earlier_empty_retry_after_progress_preserves_original_cursor_and_commands() {
    let scratch = Scratch::new();
    let (api, mut s, token, source) = setup(&scratch, false, false, false);
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs",
            Some(&start()),
            Some(&token),
            ""
        )
        .0,
        200
    );
    source.snapshots_good.store(true, Ordering::Relaxed);
    let first_body = json!({"request_id":"advance-1","expected_cursor":"0","through_seq":"1","consent_version":1});
    let first = request(
        &api,
        &mut s,
        "POST",
        "/v1/demo/runs/1/advance",
        Some(&first_body),
        Some(&token),
        "",
    );
    assert_eq!(first.0, 200);
    assert!(first.1["intents"].as_array().unwrap().is_empty());
    let later = json!({"request_id":"advance-3","expected_cursor":"1","through_seq":"3","consent_version":1});
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs/1/advance",
            Some(&later),
            Some(&token),
            ""
        )
        .0,
        200
    );
    let reads = source.snapshots.load(Ordering::Relaxed);
    let retry = request(
        &api,
        &mut s,
        "POST",
        "/v1/demo/runs/1/advance",
        Some(&first_body),
        Some(&token),
        "",
    );
    assert_eq!(retry.0, 200);
    assert_eq!(retry.1, first.1);
    assert_eq!(source.snapshots.load(Ordering::Relaxed), reads);
    assert_eq!(s.demo_run(1).unwrap().unwrap().cursor, 3);
}

#[test]
fn a_foreign_store_binding_cannot_reuse_the_server_policy_or_trigger_readback() {
    let scratch = Scratch::new();
    let (api, _, token, source) = setup(&scratch, false, false, false);
    let foreign = Scratch::new();
    let mut store = Store::open(foreign.db()).unwrap();
    store
        .bind_chain([8; 32], market_client::ID.to_bytes())
        .unwrap();
    let r = request(
        &api,
        &mut store,
        "POST",
        "/v1/demo/runs",
        Some(&start()),
        Some(&token),
        "",
    );
    assert_eq!(r.0, 503);
    assert_eq!(source.reads.load(Ordering::Relaxed), 0);
    assert!(store.demo_run(1).unwrap().is_none());
    assert!(!r.2.contains(&token));
}

#[test]
fn quarantine_keeps_history_but_never_offers_unsafe_lifecycle_authority() {
    let scratch = Scratch::new();
    let (api, mut s, token, source) = setup(&scratch, false, false, false);
    let read_api = synthetic_local_read_api(&s, &source);
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs",
            Some(&start()),
            Some(&token),
            ""
        )
        .0,
        200
    );
    source.snapshots_good.store(true, Ordering::Relaxed);
    source.offset_seconds.store(delivered_s(3301), Ordering::Relaxed);
    let b = json!({"request_id":"advance-6","expected_cursor":"0","through_seq":"6","consent_version":1});
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs/1/advance",
            Some(&b),
            Some(&token),
            ""
        )
        .0,
        200
    );
    let outcome = s.demo_run(1).unwrap().unwrap();
    assert!(!outcome.intent_ids.is_empty());
    let projection = s.projection(7, outcome.fixture).unwrap().unwrap();
    s.latch_source_fault(
        7,
        outcome.fixture,
        [13; 32],
        Some(&flashpoint_keeper::store::ApplyEffects {
            projection: projection.bytes,
            intents: vec![],
            quarantine: outcome.intent_ids.clone(),
        }),
    )
    .unwrap();
    for (method, path, body, auth) in [
        ("GET", "/v1/demo/runs/1", None, None),
        (
            "POST",
            "/v1/demo/runs/1/advance",
            Some(&b),
            Some(token.as_str()),
        ),
    ] {
        let r = if method == "GET" {
            request_local_get(&read_api, &mut s, method, path, body, auth, "")
        } else {
            request(&api, &mut s, method, path, body, auth, "")
        };
        assert_eq!(r.0, 503);
        assert_eq!(r.1.as_object().unwrap().len(), 1);
        assert!(!r.2.contains(&token));
    }
    assert_eq!(s.demo_run(1).unwrap().unwrap(), outcome);
}
#[test]
fn logout_during_joint_read_rolls_back_all_event_and_intent_changes() {
    let scratch = Scratch::new();
    let (api, mut s, token, source) = setup(&scratch, false, false, true);
    source.revoke_on_snapshot.store(true, Ordering::Relaxed);
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs",
            Some(&start()),
            Some(&token),
            ""
        )
        .0,
        200
    );
    source.snapshots_good.store(true, Ordering::Relaxed);
    source.offset_seconds.store(delivered_s(3301), Ordering::Relaxed);
    let outcome = s.demo_run(1).unwrap().unwrap();
    let b = json!({"request_id":"advance-6","expected_cursor":"0","through_seq":"6","consent_version":1});
    assert_eq!(
        request(
            &api,
            &mut s,
            "POST",
            "/v1/demo/runs/1/advance",
            Some(&b),
            Some(&token),
            ""
        )
        .0,
        401
    );
    assert_eq!(s.demo_run(1).unwrap().unwrap(), outcome);
    assert!(s.revisions(7, outcome.fixture).unwrap().is_empty());
    assert!(s.eligible_intents().unwrap().is_empty());
}

#[test]
fn constructor_captures_only_closed_owner_validated_manifest_admissions() {
    let scratch = Scratch::new();
    let (api, s, _, source) = setup(&scratch, false, false, false);
    let (profile, _) = admitted(source.admin, 100, now() as i64);
    let mut changed = manifest();
    changed.archive_digest[0] ^= 1;
    assert!(base_api(&s)
        .with_demo_control(
            catalog(),
            vec![changed],
            profile.clone(),
            source.clone(),
            PLANNER
        )
        .is_err());
    assert!(base_api(&s)
        .with_demo_control(catalog(), vec![], profile.clone(), source.clone(), PLANNER)
        .is_err());
    assert!(base_api(&s)
        .with_demo_control(
            catalog(),
            vec![manifest(), manifest()],
            profile.clone(),
            source.clone(),
            PLANNER
        )
        .is_err());
    assert!(base_api(&s)
        .with_demo_control(
            catalog(),
            vec![manifest()],
            profile.clone(),
            source.clone(),
            PlannerPolicy {
                admission_window_slots: 0
            }
        )
        .is_err());
    let mut changed = catalog();
    changed.schema = "unadmitted".into();
    assert!(base_api(&s)
        .with_demo_control(changed, vec![manifest()], profile, source.clone(), PLANNER)
        .is_err());
    let raw = format!(
        "GET /v1/demo/runs/1 HTTP/1.1\r\nHost: {}\r\n\r\n",
        api.local_addr().unwrap()
    );
    let response = String::from_utf8(api.response(raw.as_bytes())).unwrap();
    assert!(response.starts_with("HTTP/1.1 503"));
    assert_eq!(source.reads.load(Ordering::Relaxed), 0);
}

#[test]
fn lifecycle_paths_require_admin_auth_before_any_native_observation() {
    let scratch = Scratch::new();
    let (api, mut store, _, source) = setup(&scratch, false, false, false);
    let intent = "ab".repeat(32);
    for (suffix, body) in [
        (
            "prepare",
            json!({"consent_version":1,"expected_cursor":"6","compute_unit_price_micro_lamports":"0"}),
        ),
        (
            "submit",
            json!({"preparation_id":"cd".repeat(32),"wire_base64":"AQ=="}),
        ),
    ] {
        let path = format!("/v1/demo/runs/1/intents/{intent}/{suffix}");
        let response = request(&api, &mut store, "POST", &path, Some(&body), None, "");
        assert_eq!(response.0, 401, "{}", response.2);
        assert_eq!(response.1.as_object().unwrap().len(), 1);
    }
    assert_eq!(source.reads.load(Ordering::Relaxed), 0);
    assert_eq!(source.snapshots.load(Ordering::Relaxed), 0);

    let other = Scratch::new();
    let (api, mut store, token, source) = setup(&other, true, false, false);
    let response = request(
        &api,
        &mut store,
        "POST",
        &format!("/v1/demo/runs/1/intents/{intent}/prepare"),
        Some(
            &json!({"consent_version":1,"expected_cursor":"6","compute_unit_price_micro_lamports":"0"}),
        ),
        Some(&token),
        "",
    );
    assert_eq!(response.0, 403, "{}", response.2);
    assert_eq!(source.reads.load(Ordering::Relaxed), 0);
    assert_eq!(source.snapshots.load(Ordering::Relaxed), 0);
}

#[test]
fn lifecycle_wire_is_closed_canonical_and_bounded_before_rpc() {
    let scratch = Scratch::new();
    let (api, mut store, token, source) = setup(&scratch, false, false, false);
    let prefix = format!("/v1/demo/runs/1/intents/{}", "ab".repeat(32));
    let prepare =
        json!({"consent_version":1,"expected_cursor":"6","compute_unit_price_micro_lamports":"0"});
    for (key, value) in [
        ("consent_version", json!(2)),
        ("expected_cursor", json!("06")),
        (
            "compute_unit_price_micro_lamports",
            json!("18446744073709551616"),
        ),
        ("profile", json!("devnet")),
        ("observed_block_height", json!("1")),
        ("message", json!("arbitrary")),
    ] {
        let mut body = prepare.clone();
        body[key] = value;
        assert_eq!(
            request(
                &api,
                &mut store,
                "POST",
                &format!("{prefix}/prepare"),
                Some(&body),
                Some(&token),
                ""
            )
            .0,
            400
        );
    }
    for wire in ["", "AQ", "AR==", "AQ==\n", "_Q=="] {
        let body = json!({"preparation_id":"cd".repeat(32),"wire_base64":wire});
        assert_eq!(
            request(
                &api,
                &mut store,
                "POST",
                &format!("{prefix}/submit"),
                Some(&body),
                Some(&token),
                ""
            )
            .0,
            400
        );
    }
    let too_long =
        json!({"preparation_id":"cd".repeat(32),"wire_base64":STANDARD.encode(vec![0u8;1233])});
    assert_eq!(
        request(
            &api,
            &mut store,
            "POST",
            &format!("{prefix}/submit"),
            Some(&too_long),
            Some(&token),
            ""
        )
        .0,
        400
    );
    let cors="Origin: https://demo.flashpoint.example\r\nAccess-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: authorization,content-type\r\n";
    let response = request(
        &api,
        &mut store,
        "OPTIONS",
        &format!("{prefix}/submit"),
        None,
        None,
        cors,
    );
    assert_eq!(response.0, 204);
    assert!(response
        .2
        .contains("Access-Control-Allow-Origin: https://demo.flashpoint.example\r\n"));
    let invalid_preflight = format!("/v1/demo/runs/1/intents/{}/submit", "AB".repeat(32));
    assert_eq!(
        request(
            &api,
            &mut store,
            "OPTIONS",
            &invalid_preflight,
            None,
            None,
            cors
        )
        .0,
        400
    );
    for path in [
        format!("/v1/demo/runs/01/intents/{}/prepare", "ab".repeat(32)),
        format!("/v1/demo/runs/1/intents/{}/prepare", "AB".repeat(32)),
        format!("/v1/demo/runs/1/intents/{}/prepare", "ab".repeat(31)),
        format!("{prefix}/prepare/"),
    ] {
        let status = request(
            &api,
            &mut store,
            "POST",
            &path,
            Some(&prepare),
            Some(&token),
            "",
        )
        .0;
        assert!(matches!(status, 400 | 404), "path={path}, status={status}");
    }
    let oversized = json!({"preparation_id":"cd".repeat(32),"wire_base64":"A".repeat(16_384)});
    assert_eq!(
        request(
            &api,
            &mut store,
            "POST",
            &format!("{prefix}/submit"),
            Some(&oversized),
            Some(&token),
            ""
        )
        .0,
        413
    );
    assert_eq!(source.reads.load(Ordering::Relaxed), 0);
    assert_eq!(source.snapshots.load(Ordering::Relaxed), 0);
}

struct LifecycleSource {
    db: PathBuf,
    initial: AccountSnapshot,
    genesis: [u8; 32],
    deploy_slot: u64,
    unix_seconds: AtomicU64,
    height: AtomicU64,
    slot: AtomicU64,
    latest_seed: AtomicU64,
    latest_reads: AtomicU64,
    snapshots: AtomicU64,
    partial: AtomicBool,
    wrong_role: AtomicBool,
    satisfied_at: AtomicU64,
    revoke_at: AtomicU64,
    revoked_auth: Vec<u8>,
    lost_response: AtomicBool,
    requests: Mutex<Vec<Vec<Vec<u8>>>>,
    sends: Mutex<Vec<Vec<u8>>>,
    status: Mutex<Option<SignatureStatus>>,
    config_seq: AtomicU64,
    market_status: AtomicU64,
    market_epoch: AtomicU64,
    admission_deadline: AtomicU64,
    wrong_terms: AtomicBool,
    source_drift: Mutex<Option<Box<dyn FnOnce(&rusqlite::Connection) + Send>>>,
}
impl LifecycleSource {
    fn sql_available(&self) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        conn.busy_timeout(std::time::Duration::ZERO).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE; ROLLBACK;").unwrap();
        conn
    }
    fn rows(&self, minimum: u64) -> AccountSnapshot {
        self.sql_available();
        let slot = minimum.max(self.slot.load(Ordering::Relaxed));
        let mut snapshot = self.initial.clone();
        snapshot.context_slot = slot;
        snapshot.accounts[5].as_mut().unwrap().data = bincode::serialize(&Clock {
            slot,
            unix_timestamp: self.unix_seconds.load(Ordering::Relaxed) as i64,
            ..Clock::default()
        })
        .unwrap();
        {
            use anchor_lang::AccountDeserialize;
            let row = snapshot.accounts[2].as_mut().unwrap();
            let mut config = state::Config::try_deserialize(&mut row.data.as_slice()).unwrap();
            config.seq = self.config_seq.load(Ordering::Relaxed);
            if self.wrong_role.load(Ordering::Relaxed) {
                config.admin = [17; 32].into();
            }
            row.data.clear();
            config.try_serialize(&mut row.data).unwrap();
        }
        snapshot
    }
    fn context<P: DemoProfile>(
        &self,
        profile: &P,
        minimum: u64,
    ) -> Result<AdmittedDemoContext, ReconcileError> {
        let snapshot = self.rows(minimum);
        prove_demo_context(
            profile,
            self.genesis,
            abi_digest(),
            self.deploy_slot,
            minimum,
            &snapshot,
        )
    }
    fn snapshot<P: DemoProfile + ?Sized>(
        &self,
        profile: &P,
        request: &ReconcileRequest,
    ) -> Result<AdmittedDemoSnapshot, ReconcileError> {
        let ordinal = self.snapshots.fetch_add(1, Ordering::Relaxed) + 1;
        self.requests
            .lock()
            .unwrap()
            .push(request.original_terms.clone());
        let conn = self.sql_available();
        if let Some(drift) = self.source_drift.lock().unwrap().take() {
            drift(&conn);
        }
        if ordinal == self.revoke_at.load(Ordering::Relaxed) {
            conn.execute(
                "UPDATE meta SET value=?1 WHERE key='auth.v1'",
                [&self.revoked_auth],
            )
            .unwrap();
        }
        let mut snapshot = self.rows(request.persisted_floor.max(request.observed_floor));
        let keys = demo_snapshot_keys(profile, request)?;
        snapshot.accounts.resize(keys.len(), None);
        if ordinal >= self.satisfied_at.load(Ordering::Relaxed) {
            for canonical in &request.original_terms {
                let terms = market_client::templates::FullTermsV1::decode(canonical).unwrap();
                let (address, bump) = Pubkey::find_program_address(
                    &[state::seeds::MARKET, &terms.market_id().unwrap()],
                    &market_client::ID,
                );
                let market = state::Market {
                    version: 1,
                    bump,
                    vault_bump: Pubkey::find_program_address(
                        &[state::seeds::VAULT, address.as_ref()],
                        &market_client::ID,
                    )
                    .1,
                    market_id: terms.market_id().unwrap(),
                    status: self.market_status.load(Ordering::Relaxed) as u8,
                    epoch: self.market_epoch.load(Ordering::Relaxed) as u32,
                    lifecycle_seq: self.market_epoch.load(Ordering::Relaxed) + 1,
                    event_seq: self.market_epoch.load(Ordering::Relaxed) + 2,
                    k: terms.k,
                    alpha_q64: state::ALPHA_Q64,
                    outcomes: [state::Outcome {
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
                    terms_hash: if self.wrong_terms.load(Ordering::Relaxed) {
                        [99; 32]
                    } else {
                        terms.terms_hash().unwrap()
                    },
                    admission_deadline_slot: self.admission_deadline.load(Ordering::Relaxed),
                    void_reason: if self.market_status.load(Ordering::Relaxed) as u8
                        == state::status::VOID
                    {
                        state::void_reason::UNRESOLVABLE
                    } else {
                        state::void_reason::NONE
                    },
                    ..state::Market::default()
                };
                let (slot_key, slot_bump) = terms.active_slot_pda().unwrap();
                let active = state::ActiveSlot {
                    version: 1,
                    bump: slot_bump,
                    market: address,
                    rent_refund_to: request.roles.rent_refund_to.into(),
                    ..state::ActiveSlot::default()
                };
                let mut market_bytes = Vec::new();
                market.try_serialize(&mut market_bytes).unwrap();
                let mut active_bytes = Vec::new();
                active.try_serialize(&mut active_bytes).unwrap();
                for (key, data) in [
                    (address.to_bytes(), market_bytes),
                    (slot_key.to_bytes(), active_bytes),
                ] {
                    if key == slot_key.to_bytes()
                        && self.market_status.load(Ordering::Relaxed) as u8 == state::status::VOID
                    {
                        continue;
                    }
                    let index = keys.iter().position(|candidate| *candidate == key).unwrap();
                    snapshot.accounts[index] = Some(RpcAccount {
                        owner: market_client::ID.to_bytes(),
                        data,
                        executable: false,
                        lamports: 1,
                        rent_epoch: 0,
                        space: None,
                    });
                }
            }
        }
        if self.partial.load(Ordering::Relaxed) {
            snapshot.accounts.pop();
        }
        prove_demo_snapshot(
            profile,
            self.genesis,
            abi_digest(),
            self.deploy_slot,
            snapshot.context_slot,
            request,
            &snapshot,
        )
    }
    fn latest(&self, minimum: u64) -> Result<LatestBlockhash, RpcError> {
        self.sql_available();
        self.latest_reads.fetch_add(1, Ordering::Relaxed);
        Ok(LatestBlockhash {
            context_slot: minimum.max(self.slot.load(Ordering::Relaxed)),
            blockhash: [self.latest_seed.load(Ordering::Relaxed) as u8; 32],
            last_valid_block_height: 150,
        })
    }
}
impl<P: DemoProfile> DemoObservationSource<P> for LifecycleSource {
    fn current_context(
        &self,
        profile: &P,
        minimum: u64,
    ) -> Result<AdmittedDemoContext, ReconcileError> {
        self.context(profile, minimum)
    }
    fn finalized_snapshot(
        &self,
        profile: &P,
        request: &ReconcileRequest,
    ) -> Result<AdmittedDemoSnapshot, ReconcileError> {
        self.snapshot(profile, request)
    }
    fn latest_blockhash(&self, _: &P, minimum: u64) -> Result<LatestBlockhash, RpcError> {
        self.latest(minimum)
    }
    fn sender_rpc(&self, _: &P) -> Result<&dyn SenderRpc, ReconcileError> {
        Ok(self)
    }
}
impl SenderRpc for LifecycleSource {
    fn genesis_hash(&self) -> Result<[u8; 32], RpcError> {
        self.sql_available();
        Ok(self.genesis)
    }
    fn block_height(&self, _: u64) -> Result<u64, RpcError> {
        self.sql_available();
        Ok(self.height.load(Ordering::Relaxed))
    }
    fn slot(&self, minimum: u64) -> Result<u64, RpcError> {
        self.sql_available();
        Ok(minimum.max(self.slot.load(Ordering::Relaxed)))
    }
    fn signature_statuses(&self, signatures: &[[u8; 64]]) -> Result<SignatureSnapshot, RpcError> {
        self.sql_available();
        assert_eq!(signatures.len(), 1);
        Ok(SignatureSnapshot {
            context_slot: self.slot.load(Ordering::Relaxed),
            statuses: vec![self.status.lock().unwrap().clone()],
        })
    }
    fn send_transaction(&self, wire: &[u8], _: u64) -> Result<[u8; 64], RpcError> {
        let conn = self.sql_available();
        let (transport, attempted, stored): (u8, bool, Vec<u8>) = conn
            .query_row(
                "SELECT transport,attempted,signed_bytes FROM outbox WHERE signed_bytes=?1",
                [wire],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(transport, 2);
        assert!(attempted);
        assert_eq!(stored, wire);
        self.sends.lock().unwrap().push(wire.to_vec());
        if self.lost_response.load(Ordering::Relaxed) {
            return Err(RpcError::Timeout);
        }
        let transaction: solana_transaction::Transaction = bincode::deserialize(wire).unwrap();
        Ok(transaction.signatures[0].as_ref().try_into().unwrap())
    }
}

enum LifecycleReadProfile {
    Devnet(DevnetProfile),
    Local(flashpoint_keeper::reconcile::LocalRehearsalProfile),
}
impl LifecycleReadProfile {
    fn bind(&self, store: &Store, source: Arc<LifecycleSource>) -> LocalApi {
        match self {
            Self::Devnet(profile) => local_read_base_api(store)
                .with_demo_control(catalog(), vec![manifest()], profile.clone(), source, PLANNER)
                .unwrap(),
            Self::Local(profile) => local_read_base_api(store)
                .with_demo_control(catalog(), vec![manifest()], profile.clone(), source, PLANNER)
                .unwrap(),
        }
    }
}

struct LifecycleHttp {
    scratch: Scratch,
    api: LocalApi,
    read_api: LocalApi,
    read_profile: LifecycleReadProfile,
    store: Store,
    wallet: Keypair,
    token: String,
    source: Arc<LifecycleSource>,
    profile: Arc<dyn DemoProfile + Send + Sync>,
    intent: [u8; 32],
}
impl LifecycleHttp {
    fn new() -> Self {
        Self::new_profile(false)
    }
    fn new_profile(local: bool) -> Self {
        Self::new_profile_through(local, 7)
    }
    fn new_profile_through(local: bool, through_seq: u64) -> Self {
        let scratch = Scratch::new();
        let wallet = Keypair::new();
        let (profile, mut initial) =
            bank_with_roles(wallet.pubkey().to_bytes(), 100, now() as i64, true);
        let local_profile = if local {
            use flashpoint_keeper::{
                indexer::origin_artifact::verify_public_genesis,
                reconcile::{
                    DemoProfileBindings, LocalRehearsalProfile, LocalRehearsalProfileBindings,
                },
            };
            let pd = initial.accounts[1].as_mut().unwrap();
            pd.data[4..12].copy_from_slice(&0u64.to_le_bytes());
            pd.data[12] = 0;
            pd.data[13..45].fill(0);
            let mut genesis = solana_genesis_config::GenesisConfig::default();
            genesis.creation_time = 1_700_000_000;
            for index in 0..2 {
                let row = initial.accounts[index].as_ref().unwrap();
                let account = genesis
                    .accounts
                    .entry(
                        bs58::encode(profile.account_keys()[index])
                            .into_string()
                            .parse()
                            .unwrap(),
                    )
                    .or_default();
                account.owner = bs58::encode(row.owner).into_string().parse().unwrap();
                account.lamports = row.lamports;
                account.executable = row.executable;
                account.data = row.data.clone();
            }
            let bytes = bincode::serialize(&genesis).unwrap();
            let digest = digest_bytes(&bytes);
            let proof = verify_public_genesis(
                &bytes,
                digest,
                genesis.hash().to_bytes(),
                market_client::ID.to_bytes(),
                profile.bindings().elf_digest,
            )
            .unwrap();
            let mut bindings = DemoProfileBindings::from(profile.bindings());
            bindings.genesis = genesis.hash().to_bytes();
            bindings.upgrade_authority = None;
            Some(
                LocalRehearsalProfile::new(
                    "http://127.0.0.1:18999/",
                    LocalRehearsalProfileBindings {
                        accounts: bindings,
                        genesis_artifact_digest: digest,
                    },
                    &proof,
                )
                .unwrap(),
            )
        } else {
            None
        };
        let genesis = local_profile
            .as_ref()
            .map_or(GENESIS, |profile| profile.bindings().genesis);
        let mut store = Store::open(scratch.db()).unwrap();
        store
            .bind_chain(genesis, market_client::ID.to_bytes())
            .unwrap();
        let policy = ServerAuthPolicy::public_behind_edge(
            ORIGIN,
            "demo.flashpoint.example",
            wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
            &store,
        )
        .unwrap();
        let (token, _) = login(&mut store, &policy, &wallet);
        let conn = rusqlite::Connection::open(scratch.db()).unwrap();
        let active: Vec<u8> = conn
            .query_row("SELECT value FROM meta WHERE key='auth.v1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        store.logout_wallet(&policy, &token, now()).unwrap();
        let revoked_auth: Vec<u8> = conn
            .query_row("SELECT value FROM meta WHERE key='auth.v1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        conn.execute("UPDATE meta SET value=?1 WHERE key='auth.v1'", [active])
            .unwrap();
        let source = Arc::new(LifecycleSource {
            db: scratch.db(),
            initial,
            genesis,
            deploy_slot: if local { 0 } else { 10 },
            unix_seconds: AtomicU64::new(now()),
            height: AtomicU64::new(20),
            slot: AtomicU64::new(100),
            latest_seed: AtomicU64::new(21),
            latest_reads: AtomicU64::new(0),
            snapshots: AtomicU64::new(0),
            partial: AtomicBool::new(false),
            wrong_role: AtomicBool::new(false),
            satisfied_at: AtomicU64::new(u64::MAX),
            revoke_at: AtomicU64::new(u64::MAX),
            revoked_auth,
            lost_response: AtomicBool::new(false),
            requests: Mutex::new(Vec::new()),
            sends: Mutex::new(Vec::new()),
            status: Mutex::new(None),
            config_seq: AtomicU64::new(1),
            market_status: AtomicU64::new(state::status::PAUSED as u64),
            market_epoch: AtomicU64::new(0),
            admission_deadline: AtomicU64::new(150),
            wrong_terms: AtomicBool::new(false),
            source_drift: Mutex::new(None),
        });
        let captured_profile: Arc<dyn DemoProfile + Send + Sync> =
            if let Some(profile) = local_profile.as_ref() {
                Arc::new(profile.clone())
            } else {
                Arc::new(profile.clone())
            };
        let read_profile = if let Some(profile) = local_profile.as_ref() {
            LifecycleReadProfile::Local(profile.clone())
        } else {
            LifecycleReadProfile::Devnet(profile.clone())
        };
        let read_api = read_profile.bind(&store, source.clone());
        let api = if let Some(profile) = local_profile {
            base_api(&store)
                .with_demo_control(
                    catalog(),
                    vec![manifest()],
                    profile,
                    source.clone(),
                    PLANNER,
                )
                .unwrap()
        } else {
            base_api(&store)
                .with_demo_control(
                    catalog(),
                    vec![manifest()],
                    profile,
                    source.clone(),
                    PLANNER,
                )
                .unwrap()
        };
        let response = request(
            &api,
            &mut store,
            "POST",
            "/v1/demo/runs",
            Some(&start()),
            Some(&token),
            "",
        );
        assert_eq!(response.0, 200, "{}", response.2);
        let start_ms = store.demo_run(1).unwrap().unwrap().start_ms;
        source
            .unix_seconds
            .store(start_ms / 1000 + delivered_s(3301), Ordering::Relaxed);
        let response = request(
            &api,
            &mut store,
            "POST",
            "/v1/demo/runs/1/advance",
            Some(
                &json!({"request_id":"lifecycle-advance","expected_cursor":"0","through_seq":through_seq.to_string(),"consent_version":1}),
            ),
            Some(&token),
            "",
        );
        assert_eq!(response.0, 200, "{}", response.2);
        let intent = store.demo_run(1).unwrap().unwrap().intent_ids[0];
        Self {
            scratch,
            api,
            read_api,
            read_profile,
            store,
            wallet,
            token,
            source,
            profile: captured_profile,
            intent,
        }
    }
    fn path(&self, suffix: &str) -> String {
        let prefix = format!(
            "/v1/demo/runs/1/intents/{}",
            self.intent
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        if suffix.is_empty() {
            prefix
        } else {
            format!("{prefix}/{suffix}")
        }
    }
    fn preparation(&mut self) -> Value {
        let path = self.path("prepare");
        let cursor = self.store.demo_run(1).unwrap().unwrap().cursor.to_string();
        let response = request(
            &self.api,
            &mut self.store,
            "POST",
            &path,
            Some(
                &json!({"consent_version":1,"expected_cursor":cursor,"compute_unit_price_micro_lamports":"17"}),
            ),
            Some(&self.token),
            "",
        );
        assert_eq!(response.0, 200, "{}", response.2);
        response.1
    }
    fn signed_wire(&self) -> Vec<u8> {
        let preparation = self
            .store
            .demo_lifecycle_tracking(1, self.intent)
            .unwrap()
            .unwrap()
            .preparation;
        let transaction = solana_transaction::Transaction::new(
            &[&self.wallet],
            preparation.message().unwrap(),
            solana_hash::Hash::new_from_array(preparation.blockhash()),
        );
        bincode::serialize(&transaction).unwrap()
    }
    fn submit(&mut self, preparation: &Value, wire: &[u8]) -> (u16, Value, String) {
        let path = self.path("submit");
        request(
            &self.api,
            &mut self.store,
            "POST",
            &path,
            Some(
                &json!({"preparation_id":preparation["preparation_id"],"wire_base64":STANDARD.encode(wire)}),
            ),
            Some(&self.token),
            "",
        )
    }
    fn local_tracking(&mut self) -> Value {
        let path = self.path("");
        let response = request_local_get(&self.read_api, &mut self.store, "GET", &path, None, None, "");
        assert_eq!(response.0, 200, "{}", response.2);
        response.1
    }

    fn source_path(&self) -> String {
        let run = self.store.demo_run(1).unwrap().unwrap();
        let market = run.desired.unwrap().markets[0].market_id;
        format!(
            "/v1/demo/runs/1/markets/{}/current-source",
            market
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    }
    fn local_current_source(&mut self) -> (u16, Value, String) {
        let path = self.source_path();
        request_local_get(&self.read_api, &mut self.store, "GET", &path, None, None, "")
    }
    fn open_source(&self) {
        self.source.satisfied_at.store(0, Ordering::Relaxed);
        self.source
            .market_status
            .store(state::status::OPEN as u64, Ordering::Relaxed);
    }
}

fn demo_database_rows(path: &PathBuf) -> Vec<(String, Vec<Vec<rusqlite::types::Value>>)> {
    let conn = rusqlite::Connection::open(path).unwrap();
    ["meta", "events", "projections", "outbox", "demo_runs"]
        .into_iter()
        .map(|table| {
            let mut statement = conn
                .prepare(&format!("SELECT * FROM {table} ORDER BY 1,2"))
                .unwrap();
            let columns = statement.column_count();
            let rows = statement
                .query_map([], |row| (0..columns).map(|i| row.get(i)).collect())
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            (table.to_owned(), rows)
        })
        .collect()
}

#[test]
fn current_source_uses_fresh_joint_bank_and_old_quiet_open_without_any_writes() {
    let mut f = LifecycleHttp::new_profile(true);
    f.open_source();
    f.source.market_epoch.store(3, Ordering::Relaxed);
    f.source.unix_seconds.fetch_add(600, Ordering::Relaxed);
    let before = demo_database_rows(&f.scratch.db());
    let response = f.local_current_source();
    assert_eq!(response.0, 200, "{}", response.2);
    assert_eq!(response.1["schema_version"], 1);
    assert_eq!(response.1["mode"], "local-rehearsal");
    assert_eq!(response.1["label"], "reconstruction");
    assert_eq!(response.1["source_id"], "7");
    assert_eq!(response.1["market_status"], "OPEN");
    assert_eq!(response.1["market_epoch"], "3");
    assert_eq!(response.1["planner_reason"], "ready");
    assert_eq!(response.1["source_healthy"], true);
    assert_eq!(response.1["purchase_source_eligible"], true);
    assert_eq!(response.1["rpc_endpoint"], "http://127.0.0.1:18999/");
    assert_eq!(response.1["quote_commitment"], "finalized");
    assert_eq!(response.1.as_object().unwrap().len(), 26);
    schema(&response.1, "DemoSourceObservation");
    assert!(response.2.len() < 64 * 1024);
    assert_eq!(demo_database_rows(&f.scratch.db()), before);
    let requested = f.source.requests.lock().unwrap();
    let desired = f.store.demo_run(1).unwrap().unwrap().desired.unwrap();
    assert_eq!(
        requested.last().unwrap(),
        &desired
            .markets
            .iter()
            .map(|market| market.original_terms.clone())
            .collect::<Vec<_>>()
    );
    drop(requested);
    assert!(f.source.sends.lock().unwrap().is_empty());
    assert_eq!(f.source.latest_reads.load(Ordering::Relaxed), 0);
    // A stored overlay attesting absent/Create does not override this fresh OPEN.
    assert_eq!(
        f.store
            .runtime_overlay(7, f.store.demo_run(1).unwrap().unwrap().fixture)
            .unwrap()
            .unwrap()
            .basis
            .context_slot,
        100
    );
    f.source
        .market_status
        .store(state::status::PAUSED as u64, Ordering::Relaxed);
    let paused = f.local_current_source();
    assert_eq!(paused.0, 200, "{}", paused.2);
    assert_eq!(paused.1["purchase_source_eligible"], false);
    assert_eq!(paused.1["source_healthy"], true);
    assert_eq!(demo_database_rows(&f.scratch.db()), before);
}

#[test]
fn current_source_refuses_devnet_invalid_selected_bank_terms_profile_and_future_clock() {
    let mut external = LifecycleHttp::new();
    let reads = external.source.snapshots.load(Ordering::Relaxed);
    assert_eq!(external.local_current_source().0, 503);
    assert_eq!(external.source.snapshots.load(Ordering::Relaxed), reads);
    let mut f = LifecycleHttp::new_profile(true);
    assert_eq!(f.local_current_source().0, 503); // genuine absent account/Create stage
    f.open_source();
    let path = f.source_path();
    for invalid in [
        path.replace("/1/", "/01/"),
        path.replace("/1/", "/0/"),
        path.replace("current-source", "current-source?x=1"),
    ] {
        assert_eq!(
            request_local_get(&f.read_api, &mut f.store, "GET", &invalid, None, None, "").0,
            400
        );
    }
    let missing = format!("/v1/demo/runs/1/markets/{}/current-source", "00".repeat(32));
    assert_eq!(
        request_local_get(&f.read_api, &mut f.store, "GET", &missing, None, None, "").0,
        404
    );
    f.source.wrong_terms.store(true, Ordering::Relaxed);
    assert_eq!(f.local_current_source().0, 503);
    f.source.wrong_terms.store(false, Ordering::Relaxed);
    f.source.wrong_role.store(true, Ordering::Relaxed);
    assert_eq!(f.local_current_source().0, 503);
    f.source.wrong_role.store(false, Ordering::Relaxed);
    f.source.partial.store(true, Ordering::Relaxed);
    assert_eq!(f.local_current_source().0, 503);
    f.source.partial.store(false, Ordering::Relaxed);
    f.source.unix_seconds.fetch_sub(2, Ordering::Relaxed);
    assert_eq!(f.local_current_source().0, 503);
    assert!(f.source.sends.lock().unwrap().is_empty());
}

#[test]
fn current_source_healthy_is_not_permission_when_deadline_or_durable_fault_requires_pause() {
    let mut f = LifecycleHttp::new_profile(true);
    f.open_source();
    f.source.admission_deadline.store(99, Ordering::Relaxed);
    let expired = f.local_current_source();
    assert_eq!(expired.0, 200, "{}", expired.2);
    assert_eq!(expired.1["source_healthy"], true);
    assert_eq!(expired.1["purchase_source_eligible"], false);
    f.source.admission_deadline.store(150, Ordering::Relaxed);
    let fixture = f.store.demo_run(1).unwrap().unwrap().fixture;
    f.store
        .latch_source_fault(7, fixture, [71; 32], None)
        .unwrap();
    let before = demo_database_rows(&f.scratch.db());
    let fault = f.local_current_source();
    assert_eq!(fault.0, 200, "{}", fault.2);
    assert_eq!(fault.1["source_healthy"], true);
    assert_eq!(fault.1["purchase_source_eligible"], false);
    assert_eq!(demo_database_rows(&f.scratch.db()), before);
}

#[test]
fn current_source_recapture_detects_same_cursor_fault_overlay_floor_run_and_projection_drift() {
    for case in 0..6 {
        let mut f = LifecycleHttp::new_profile(true);
        f.open_source();
        let run = f.store.demo_run(1).unwrap().unwrap();
        let fixture = run.fixture;
        *f.source.source_drift.lock().unwrap() = Some(Box::new(move |conn| match case {
            0 => {
                conn.execute(
                    "INSERT INTO meta(key,value) VALUES(?1,?2)",
                    rusqlite::params![format!("source_fault:07:{fixture:016x}"), vec![71u8; 64]],
                )
                .unwrap();
            }
            1 => {
                conn.execute(
                    "UPDATE meta SET value=?1 WHERE key='context_floor'",
                    [flashpoint_keeper::store::encode_u64(101).as_slice()],
                )
                .unwrap();
            }
            2 => {
                conn.execute("DELETE FROM meta WHERE key LIKE 'runtime_overlay:%'", [])
                    .unwrap();
            }
            3 => {
                let key = format!("demo_control.v1:run:{:016x}", 1);
                let bytes: Vec<u8> = conn
                    .query_row("SELECT value FROM meta WHERE key=?1", [&key], |r| r.get(0))
                    .unwrap();
                let mut value: Value = serde_json::from_slice(&bytes).unwrap();
                value["request_count"] = json!(3);
                conn.execute(
                    "UPDATE meta SET value=?1 WHERE key=?2",
                    rusqlite::params![serde_json::to_vec(&value).unwrap(), key],
                )
                .unwrap();
            }
            4 => {
                conn.execute(
                    "UPDATE projections SET digest=?1 WHERE source=7 AND fixture=?2",
                    rusqlite::params![
                        [88u8; 32].as_slice(),
                        flashpoint_keeper::store::encode_u64(fixture).as_slice()
                    ],
                )
                .unwrap();
            }
            _ => {
                let key = format!("demo_control.v1:run:{:016x}", 1);
                let bytes: Vec<u8> = conn
                    .query_row("SELECT value FROM meta WHERE key=?1", [&key], |r| r.get(0))
                    .unwrap();
                let before = serde_json::to_string(&run.profile_digest).unwrap();
                let after = serde_json::to_string(&[19u8; 32]).unwrap();
                let encoded = String::from_utf8(bytes).unwrap().replace(
                    &format!("\"profile_digest\":{before}"),
                    &format!("\"profile_digest\":{after}"),
                );
                conn.execute(
                    "UPDATE meta SET value=?1 WHERE key=?2",
                    rusqlite::params![encoded.into_bytes(), key],
                )
                .unwrap();
            }
        }));
        let response = f.local_current_source();
        assert_eq!(response.0, 409, "case {case}: {}", response.2);
        assert!(f.source.sends.lock().unwrap().is_empty());
    }
}

fn demo_outbox_row(conn: &rusqlite::Connection, id: [u8; 32]) -> Vec<rusqlite::types::Value> {
    let mut statement = conn.prepare("SELECT * FROM outbox WHERE id=?1").unwrap();
    let columns = statement.column_count();
    statement
        .query_row([id.as_slice()], |row| {
            (0..columns).map(|i| row.get(i)).collect()
        })
        .unwrap()
}
fn demo_restore_outbox(conn: &rusqlite::Connection, row: &[rusqlite::types::Value]) {
    let placeholders = (1..=row.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(",");
    conn.execute(
        &format!("INSERT OR REPLACE INTO outbox VALUES({placeholders})"),
        rusqlite::params_from_iter(row),
    )
    .unwrap();
}

#[test]
fn current_source_recapture_includes_signed_eligibility_and_transport_observations() {
    for case in 0..3 {
        let mut f = LifecycleHttp::new_profile(true);
        f.preparation();
        let preparation = f
            .store
            .demo_lifecycle_tracking(1, f.intent)
            .unwrap()
            .unwrap()
            .preparation;
        let wire = f.signed_wire();
        let transaction: solana_transaction::Transaction = bincode::deserialize(&wire).unwrap();
        let conn = rusqlite::Connection::open(f.scratch.db()).unwrap();
        let original = demo_outbox_row(&conn, f.intent);
        let packet = flashpoint_keeper::store::SignedSubmission {
            bytes: wire,
            signature: transaction.signatures[0].as_ref().try_into().unwrap(),
            blockhash: transaction.message.recent_blockhash.to_bytes(),
            last_valid_block_height: preparation.last_valid_block_height(),
            context_slot: preparation.context_slot(),
        };
        f.store.persist_signed(f.intent, &packet).unwrap();
        if case == 1 {
            conn.execute("UPDATE outbox SET quarantine_reason='synthetic-control',quarantine_source=7,quarantine_fixture=fixture,quarantine_seq=seq WHERE id=?1", [f.intent.as_slice()]).unwrap();
        }
        if case == 2 {
            f.store.begin_attempt(f.intent).unwrap();
            f.store
                .record_observation(f.intent, Observation::Pending { context_slot: 100 })
                .unwrap();
        }
        let afterimage = demo_outbox_row(&conn, f.intent);
        demo_restore_outbox(&conn, &original);
        f.open_source();
        *f.source.source_drift.lock().unwrap() =
            Some(Box::new(move |conn| demo_restore_outbox(conn, &afterimage)));
        let response = f.local_current_source();
        assert_eq!(response.0, 409, "case {case}: {}", response.2);
        assert!(f.source.sends.lock().unwrap().is_empty());
    }
}

fn demo_replace_desired(
    f: &mut LifecycleHttp,
    mutate: impl FnOnce(&mut flashpoint_keeper::reducer::DesiredSourceV1),
) {
    let conn = rusqlite::Connection::open(f.scratch.db()).unwrap();
    let key = "demo_control.v1:run:0000000000000001";
    let bytes: Vec<u8> = conn
        .query_row("SELECT value FROM meta WHERE key=?1", [key], |row| {
            row.get(0)
        })
        .unwrap();
    let record: Value = serde_json::from_slice(&bytes).unwrap();
    let mut outcome: flashpoint_keeper::store::DemoRunOutcome =
        serde_json::from_value(record["outcome"].clone()).unwrap();
    let mut desired = outcome.desired.take().unwrap();
    mutate(&mut desired);
    let projection = flashpoint_keeper::reducer::encode_state(&desired).unwrap();
    let digest = digest_bytes(&projection);
    outcome.desired = Some(desired);
    outcome.projection_digest = Some(digest);
    let encoded = format!(
        "{{\"version\":{},\"request_count\":{},\"outcome\":{}}}",
        record["version"],
        record["request_count"],
        serde_json::to_string(&outcome).unwrap()
    );
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key=?2",
        rusqlite::params![encoded.into_bytes(), key],
    )
    .unwrap();
    conn.execute(
        "UPDATE projections SET bytes=?1,digest=?2 WHERE source=7",
        rusqlite::params![projection, digest.as_slice()],
    )
    .unwrap();
    // Previous immutable overlay remains a capture/regression input, never current health.
}

#[test]
fn current_source_replans_healthy_wrong_period_pending_answer_and_terminal_incident() {
    for case in 0..4 {
        let mut f = LifecycleHttp::new_profile(true);
        f.open_source();
        if case == 0 {
            demo_replace_desired(&mut f, |desired| desired.phase = 1);
        }
        if case == 1 {
            demo_replace_desired(&mut f, |desired| {
                desired.markets[0].pending = flashpoint_keeper::reducer::PendingOutcomeV1::Winner {
                    index: 0,
                    reference_seq: 7,
                }
            });
        }
        if case >= 2 {
            f.source
                .market_status
                .store(state::status::VOID as u64, Ordering::Relaxed);
        }
        if case == 3 {
            demo_replace_desired(&mut f, |desired| {
                desired.markets[0].pending =
                    flashpoint_keeper::reducer::PendingOutcomeV1::FalsePremise
            });
        }
        let before = demo_database_rows(&f.scratch.db());
        let response = f.local_current_source();
        assert_eq!(response.0, 200, "case {case}: {}", response.2);
        assert_eq!(response.1["source_healthy"], true);
        assert_eq!(response.1["purchase_source_eligible"], false);
        assert_eq!(demo_database_rows(&f.scratch.db()), before);
    }
}

#[test]
fn current_source_full_history_retains_signed_resume_uncertainty_as_fence_without_writes() {
    use flashpoint_keeper::{
        planner::{decode_command, decode_overlay, CommandActionV1},
        store::{DemoAdvanceRequest, SignedSubmission, TransportState},
    };
    let mut f = LifecycleHttp::new_profile_through(true, 6);
    let original_run = f.store.demo_run(1).unwrap().unwrap();
    let create_id = f.intent;
    let selected_terms = decode_command(&f.store.intent(create_id).unwrap().unwrap().command)
        .unwrap()
        .original_terms;
    let desired_markets = &original_run.desired.as_ref().unwrap().markets;
    let selected_market = desired_markets
        .iter()
        .find(|market| market.original_terms == selected_terms)
        .unwrap()
        .market_id;
    let expected_markets = desired_markets
        .iter()
        .map(|market| market.market_id)
        .collect::<Vec<_>>();
    assert_eq!(expected_markets.len(), 2);
    let intent_hex = |id: &[u8; 32]| {
        id.iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let create_preparation = f.preparation();
    let create_wire = f.signed_wire();
    assert_eq!(f.submit(&create_preparation, &create_wire).0, 200);
    let create_tracking = f
        .store
        .demo_lifecycle_tracking(1, create_id)
        .unwrap()
        .unwrap();
    assert_eq!(f.source.sends.lock().unwrap().as_slice(), &[create_wire]);

    // Finalized Create+Pause belongs to a later bank than the admitted absence.
    f.source.satisfied_at.store(0, Ordering::Relaxed);
    f.source.slot.store(101, Ordering::Relaxed);
    f.source.config_seq.store(2, Ordering::Relaxed);
    let query = ReconcileRequest {
        genesis: original_run.genesis,
        source: 7,
        fixture: original_run.fixture,
        original_terms: original_run
            .desired
            .as_ref()
            .unwrap()
            .markets
            .iter()
            .map(|market| market.original_terms.clone())
            .collect(),
        persisted_floor: f.store.context_floor().unwrap(),
        observed_floor: original_run.context_slot,
        roles: flashpoint_keeper::reconcile::demo_market_roles(f.profile.as_ref()),
    };
    let bank = f.source.snapshot(f.profile.as_ref(), &query).unwrap();
    let policy = ServerAuthPolicy::public_behind_edge(
        ORIGIN,
        "demo.flashpoint.example",
        wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
        &f.store,
    )
    .unwrap();
    let principal = f
        .store
        .authenticate_wallet(&policy, &f.token, now())
        .unwrap();
    assert!(f
        .store
        .refresh_demo_feedback(
            &policy,
            &principal,
            f.profile.as_ref(),
            &manifest(),
            1,
            &bank,
            PLANNER,
            || Ok(now())
        )
        .unwrap());
    let overlay = f
        .store
        .runtime_overlay(7, original_run.fixture)
        .unwrap()
        .unwrap();
    let plan = decode_overlay(&overlay.bytes).unwrap();
    assert_eq!(
        plan.plans
            .iter()
            .map(|plan| plan.market_id)
            .collect::<Vec<_>>(),
        expected_markets
    );
    let selected_ids = plan
        .plans
        .iter()
        .filter_map(|plan| plan.intent)
        .collect::<Vec<_>>();
    assert_eq!(selected_ids.len(), expected_markets.len());
    let resume_id = plan
        .plans
        .iter()
        .find(|plan| plan.market_id == selected_market)
        .unwrap()
        .intent
        .unwrap();
    assert_ne!(resume_id, create_id);
    let resume = decode_command(&f.store.intent(resume_id).unwrap().unwrap().command).unwrap();
    assert_eq!(resume.action, CommandActionV1::Resume);
    assert_eq!(resume.original_terms, selected_terms);
    let discovered = request_local_get(
        &f.read_api,
        &mut f.store,
        "GET",
        "/v1/demo/runs/1",
        None,
        None,
        "",
    );
    assert_eq!(discovered.0, 200, "{}", discovered.2);
    assert_eq!(discovered.1["context_slot"], "101");
    assert_eq!(discovered.1["cursor"], "6");
    assert_eq!(
        discovered.1["intents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|intent| intent["intent_id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>(),
        selected_ids.iter().map(intent_hex).collect::<Vec<_>>()
    );
    let current = f.store.demo_run(1).unwrap().unwrap();
    assert_eq!(current.intent_ids, selected_ids);
    assert_eq!(current.context_slot, 101);
    assert_eq!(current.config_seq, 2);
    assert_eq!(discovered.1["config_seq"], "2");
    // An identical feedback turn must retain the selected existing intent.
    assert!(!f
        .store
        .refresh_demo_feedback(
            &policy,
            &principal,
            f.profile.as_ref(),
            &manifest(),
            1,
            &bank,
            PLANNER,
            || Ok(now())
        )
        .unwrap());
    assert_eq!(f.store.demo_run(1).unwrap().unwrap(), current);
    assert_eq!(
        f.store
            .demo_lifecycle_tracking(1, create_id)
            .unwrap()
            .unwrap()
            .preparation,
        create_tracking.preparation
    );
    assert_eq!(
        f.store
            .demo_lifecycle_tracking(1, create_id)
            .unwrap()
            .unwrap()
            .wire_digest,
        create_tracking.wire_digest
    );
    // Stored request outcomes keep the original Create/context, independently of current discovery.
    let retry = f
        .store
        .advance_demo_run(
            &policy,
            &principal,
            f.profile.as_ref(),
            bank.context(),
            &manifest(),
            &DemoAdvanceRequest {
                run_id: 1,
                request_id: "lifecycle-advance".into(),
                expected_cursor: 0,
                through_seq: 6,
                consent_version: 1,
            },
            bank.chain(),
            PLANNER,
            || Ok(now()),
        )
        .unwrap();
    assert_eq!(retry, original_run);
    assert_eq!(f.store.demo_run(1).unwrap().unwrap(), current);

    f.source.slot.store(102, Ordering::Relaxed);
    f.source.config_seq.store(1, Ordering::Relaxed);
    let regressive_bank = f.source.snapshot(f.profile.as_ref(), &query).unwrap();
    let before = demo_database_rows(&f.scratch.db());
    assert!(f
        .store
        .refresh_demo_feedback(
            &policy,
            &principal,
            f.profile.as_ref(),
            &manifest(),
            1,
            &regressive_bank,
            PLANNER,
            || Ok(now())
        )
        .is_err());
    assert_eq!(demo_database_rows(&f.scratch.db()), before);
    f.source.slot.store(101, Ordering::Relaxed);
    f.source.config_seq.store(2, Ordering::Relaxed);

    f.intent = resume_id;
    f.preparation();
    let wire = f.signed_wire();
    let preparation = f
        .store
        .demo_lifecycle_tracking(1, resume_id)
        .unwrap()
        .unwrap()
        .preparation;
    assert!(f
        .store
        .persist_demo_lifecycle_signed(
            &policy,
            &principal,
            f.profile.as_ref(),
            &manifest(),
            1,
            resume_id,
            preparation.id(),
            &wire,
            &bank,
            PLANNER,
            || Ok(now())
        )
        .unwrap());
    let attempt = f
        .store
        .begin_demo_lifecycle_attempt(
            &policy,
            &principal,
            f.profile.as_ref(),
            &manifest(),
            1,
            resume_id,
            preparation.id(),
            &bank,
            f.source.height.load(Ordering::Relaxed),
            PLANNER,
            || Ok(now()),
        )
        .unwrap();
    assert_eq!(attempt.packet().bytes, wire);
    assert_eq!(attempt.min_context_slot(), 101);
    let original_resume = f.store.intent(resume_id).unwrap().unwrap();
    assert_eq!(original_resume.transport, TransportState::Unknown);
    assert!(original_resume.attempted);
    let transaction: solana_transaction::Transaction = bincode::deserialize(&wire).unwrap();
    assert_eq!(
        original_resume.signed,
        Some(SignedSubmission {
            bytes: wire,
            signature: transaction.signatures[0].as_ref().try_into().unwrap(),
            blockhash: preparation.blockhash(),
            last_valid_block_height: preparation.last_valid_block_height(),
            context_slot: preparation.context_slot(),
        })
    );
    let signed_tracking = f
        .store
        .demo_lifecycle_tracking(1, resume_id)
        .unwrap()
        .unwrap();

    // A genuine public shot row advances source identity while old Resume remains uncertain.
    f.source.slot.store(102, Ordering::Relaxed);
    let advanced = request(
        &f.api,
        &mut f.store,
        "POST",
        "/v1/demo/runs/1/advance",
        Some(
            &json!({"request_id":"fence-advance","expected_cursor":"6","through_seq":"7","consent_version":1}),
        ),
        Some(&f.token),
        "",
    );
    assert_eq!(advanced.0, 200, "{}", advanced.2);
    let current = f.store.demo_run(1).unwrap().unwrap();
    assert!(!current.intent_ids.contains(&resume_id));
    let overlay = f
        .store
        .runtime_overlay(7, original_run.fixture)
        .unwrap()
        .unwrap();
    let plan = decode_overlay(&overlay.bytes).unwrap();
    assert_eq!(
        plan.plans
            .iter()
            .map(|plan| plan.market_id)
            .collect::<Vec<_>>(),
        expected_markets
    );
    let selected_ids = plan
        .plans
        .iter()
        .filter_map(|plan| plan.intent)
        .collect::<Vec<_>>();
    assert_eq!(selected_ids.len(), expected_markets.len());
    assert_eq!(current.intent_ids, selected_ids);
    let fence_id = plan
        .plans
        .iter()
        .find(|plan| plan.market_id == selected_market)
        .unwrap()
        .intent
        .unwrap();
    let fence = decode_command(&f.store.intent(fence_id).unwrap().unwrap().command).unwrap();
    assert_eq!(fence.action, CommandActionV1::Fence);
    assert_eq!(fence.original_terms, resume.original_terms);
    let discovered = request_local_get(
        &f.read_api,
        &mut f.store,
        "GET",
        "/v1/demo/runs/1",
        None,
        None,
        "",
    );
    assert_eq!(discovered.0, 200, "{}", discovered.2);
    assert_eq!(
        discovered.1["intents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|intent| intent["intent_id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>(),
        selected_ids.iter().map(intent_hex).collect::<Vec<_>>()
    );
    let current_tracking = f
        .store
        .demo_lifecycle_tracking(1, resume_id)
        .unwrap()
        .unwrap();
    assert_eq!(current_tracking.preparation, signed_tracking.preparation);
    assert_eq!(current_tracking.signature, signed_tracking.signature);
    assert_eq!(current_tracking.wire_digest, signed_tracking.wire_digest);
    assert_eq!(current_tracking.transport, TransportState::Unknown);
    assert!(current_tracking.attempted);
    let before = demo_database_rows(&f.scratch.db());
    let sends = f.source.sends.lock().unwrap().clone();
    let path = format!(
        "/v1/demo/runs/1/markets/{}/current-source",
        intent_hex(&selected_market)
    );
    let response = request_local_get(&f.read_api, &mut f.store, "GET", &path, None, None, "");
    assert_eq!(response.0, 200, "{}", response.2);
    assert_eq!(response.1["market_id"], intent_hex(&selected_market));
    assert_eq!(response.1["source_healthy"], true);
    assert_eq!(response.1["purchase_source_eligible"], false);
    assert_eq!(response.1["planner_reason"], "awaiting_observation");
    assert_eq!(demo_database_rows(&f.scratch.db()), before);
    assert_eq!(*f.source.sends.lock().unwrap(), sends);
    assert_eq!(
        f.store
            .demo_lifecycle_tracking(1, resume_id)
            .unwrap()
            .unwrap(),
        current_tracking
    );
}

#[test]
fn feedback_discovers_reused_intents_and_ready_run_has_no_fake_command() {
    use flashpoint_keeper::planner::{decode_command, CommandActionV1};
    let mut f = LifecycleHttp::new_profile(true);
    f.source.satisfied_at.store(0, Ordering::Relaxed);
    f.source.slot.store(101, Ordering::Relaxed);
    let run = f.store.demo_run(1).unwrap().unwrap();
    let query = ReconcileRequest {
        genesis: run.genesis,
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
        persisted_floor: f.store.context_floor().unwrap(),
        observed_floor: run.context_slot,
        roles: flashpoint_keeper::reconcile::demo_market_roles(f.profile.as_ref()),
    };
    let policy = ServerAuthPolicy::public_behind_edge(
        ORIGIN,
        "demo.flashpoint.example",
        wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
        &f.store,
    )
    .unwrap();
    let principal = f
        .store
        .authenticate_wallet(&policy, &f.token, now())
        .unwrap();
    let bank = f.source.snapshot(f.profile.as_ref(), &query).unwrap();
    assert!(f
        .store
        .refresh_demo_feedback(
            &policy,
            &principal,
            f.profile.as_ref(),
            &manifest(),
            1,
            &bank,
            PLANNER,
            || Ok(now())
        )
        .unwrap());
    let resumed = f.store.demo_run(1).unwrap().unwrap();
    assert!(!resumed.intent_ids.is_empty());
    for id in &resumed.intent_ids {
        assert_eq!(
            decode_command(&f.store.intent(*id).unwrap().unwrap().command)
                .unwrap()
                .action,
            CommandActionV1::Resume
        );
    }
    let count = demo_database_rows(&f.scratch.db())
        .into_iter()
        .find(|(table, _)| table == "outbox")
        .unwrap()
        .1
        .len();
    // The next native bank reuses intents rather than producing new drafts.
    f.source.slot.store(102, Ordering::Relaxed);
    let bank = f.source.snapshot(f.profile.as_ref(), &query).unwrap();
    assert!(f
        .store
        .refresh_demo_feedback(
            &policy,
            &principal,
            f.profile.as_ref(),
            &manifest(),
            1,
            &bank,
            PLANNER,
            || Ok(now())
        )
        .unwrap());
    let reused = f.store.demo_run(1).unwrap().unwrap();
    assert_eq!(reused.intent_ids, resumed.intent_ids);
    assert_eq!(reused.context_slot, 102);
    assert_eq!(
        demo_database_rows(&f.scratch.db())
            .into_iter()
            .find(|(table, _)| table == "outbox")
            .unwrap()
            .1
            .len(),
        count
    );
    let current = request_local_get(
        &f.read_api,
        &mut f.store,
        "GET",
        "/v1/demo/runs/1",
        None,
        None,
        "",
    );
    assert_eq!(current.0, 200, "{}", current.2);
    assert_eq!(
        current.1["intents"].as_array().unwrap().len(),
        reused.intent_ids.len()
    );

    // A genuine OPEN post-state satisfies Resume; Ready has no lifecycle intent.
    f.source.slot.store(103, Ordering::Relaxed);
    f.source
        .market_status
        .store(state::status::OPEN as u64, Ordering::Relaxed);
    f.source.market_epoch.store(1, Ordering::Relaxed);
    let bank = f.source.snapshot(f.profile.as_ref(), &query).unwrap();
    assert!(f
        .store
        .refresh_demo_feedback(
            &policy,
            &principal,
            f.profile.as_ref(),
            &manifest(),
            1,
            &bank,
            PLANNER,
            || Ok(now())
        )
        .unwrap());
    let ready = f.store.demo_run(1).unwrap().unwrap();
    assert!(ready.intent_ids.is_empty());
    assert_eq!(ready.context_slot, 103);
    let before = demo_database_rows(&f.scratch.db());
    let current = request_local_get(
        &f.read_api,
        &mut f.store,
        "GET",
        "/v1/demo/runs/1",
        None,
        None,
        "",
    );
    assert_eq!(current.0, 200, "{}", current.2);
    assert_eq!(current.1["intents"], json!([]));
    let source = f.local_current_source();
    assert_eq!(source.0, 200, "{}", source.2);
    assert_eq!(source.1["source_healthy"], true);
    assert_eq!(source.1["purchase_source_eligible"], true);
    assert_eq!(source.1["planner_reason"], "ready");
    assert_eq!(demo_database_rows(&f.scratch.db()), before);
    assert!(f.source.sends.lock().unwrap().is_empty());
}

#[test]
fn e9_http_preparation_preserves_separate_treasury_and_admin_signer() {
    for local in [false, true] {
        let mut f = LifecycleHttp::new_profile(local);
        assert_ne!(
            f.profile.bindings().roles.rent_refund_to,
            f.wallet.pubkey().to_bytes()
        );
        let preparation = f.preparation();
        assert_eq!(
            preparation["required_wallets"],
            serde_json::json!([f.wallet.pubkey().to_string()])
        );
        assert_eq!(
            preparation["operator_wallet"],
            f.wallet.pubkey().to_string()
        );
        let wire = f.signed_wire();
        assert_eq!(f.submit(&preparation, &wire).0, 200);
    }
}

#[test]
fn lifecycle_preparation_is_typed_original_and_never_refreshes_lifetime() {
    let mut f = LifecycleHttp::new();
    let preparation = f.preparation();
    let stored = f
        .store
        .demo_lifecycle_tracking(1, f.intent)
        .unwrap()
        .unwrap()
        .preparation;
    assert_eq!(preparation["schema_version"], 1);
    assert_eq!(preparation["packet_version"], 3);
    assert!(preparation["compute_unit_limit"]
        .as_u64()
        .is_some_and(|limit| limit > 0));
    assert_eq!(preparation["mode"], "devnet");
    assert_eq!(preparation["admitted_context_slot"], "100");
    assert_eq!(preparation["blockhash_context_slot"], "100");
    assert_eq!(preparation["last_valid_block_height"], "150");
    assert_eq!(
        preparation["expected_message_sha256"],
        stored
            .message_digest()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    assert_eq!(
        preparation["required_wallets"],
        json!([f.wallet.pubkey().to_string()])
    );
    assert!(preparation.get("message").is_none());
    assert_eq!(
        preparation["original_intent"]["original_terms"]["canonical_hex"],
        stored
            .command()
            .original_terms
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    f.source.latest_seed.store(22, Ordering::Relaxed);
    assert_eq!(f.preparation(), preparation);
    for (cursor, cu) in [("7", "18"), ("6", "17")] {
        let path = f.path("prepare");
        let response = request(
            &f.api,
            &mut f.store,
            "POST",
            &path,
            Some(
                &json!({"consent_version":1,"expected_cursor":cursor,"compute_unit_price_micro_lamports":cu}),
            ),
            Some(&f.token),
            "",
        );
        assert_eq!(response.0, 409, "{}", response.2);
    }
    assert_eq!(f.local_tracking()["preparation"], preparation);
    let desired = f.store.demo_run(1).unwrap().unwrap().desired.unwrap();
    assert!(desired.markets.len() > 1);
    for terms in f.source.requests.lock().unwrap().iter() {
        assert_eq!(terms.len(), desired.markets.len());
        for market in &desired.markets {
            assert!(terms.contains(&market.original_terms));
        }
    }
}

#[test]
fn lifecycle_lost_response_and_resend_preserve_native_unknown_exact_wire() {
    let mut f = LifecycleHttp::new();
    let preparation = f.preparation();
    let wire = f.signed_wire();
    f.source.lost_response.store(true, Ordering::Relaxed);
    let first = f.submit(&preparation, &wire);
    assert_eq!(first.0, 503, "{}", first.2);
    let before = f.local_tracking();
    assert_eq!(before["transport"], "Unknown");
    assert_eq!(before["attempted"], true);
    assert_eq!(
        before["wire_sha256"],
        digest_bytes(&wire)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    assert!(before["signature"].is_string());
    assert_eq!(before["accounts_satisfied"], false);
    assert_eq!(f.source.sends.lock().unwrap().as_slice(), [wire.clone()]);
    f.source.lost_response.store(false, Ordering::Relaxed);
    let second = f.submit(&preparation, &wire);
    assert_eq!(second.0, 200, "{}", second.2);
    assert_eq!(
        f.source.sends.lock().unwrap().as_slice(),
        [wire.clone(), wire.clone()]
    );
    assert_eq!(f.local_tracking()["preparation"], preparation);
    let mut changed = wire.clone();
    changed[1] ^= 1;
    assert!(matches!(f.submit(&preparation, &changed).0, 400 | 409));
    assert_eq!(f.source.sends.lock().unwrap().len(), 2);
}

#[test]
fn lifecycle_last_attempt_rechecks_auth_role_ttl_height_and_full_bank() {
    for refusal in 0..6 {
        let mut f = LifecycleHttp::new();
        let preparation = f.preparation();
        let wire = f.signed_wire();
        match refusal {
            0 => f.source.partial.store(true, Ordering::Relaxed),
            1 => f.source.wrong_role.store(true, Ordering::Relaxed),
            2 => {
                f.source.unix_seconds.fetch_add(301, Ordering::Relaxed);
            }
            3 => f.source.height.store(151, Ordering::Relaxed),
            4 => f.source.revoke_at.store(
                f.source.snapshots.load(Ordering::Relaxed) + 3,
                Ordering::Relaxed,
            ),
            _ => f.source.satisfied_at.store(
                f.source.snapshots.load(Ordering::Relaxed) + 3,
                Ordering::Relaxed,
            ),
        };
        let result = f.submit(&preparation, &wire);
        assert!(
            matches!(result.0, 401 | 409 | 503),
            "refusal={refusal}: {}",
            result.2
        );
        assert!(f.source.sends.lock().unwrap().is_empty());
        assert_eq!(f.local_tracking()["preparation"], preparation);
    }
}

#[test]
fn lifecycle_original_tracking_survives_quarantine_logout_restart_and_unavailable_profile() {
    let mut f = LifecycleHttp::new();
    let preparation = f.preparation();
    let wire = f.signed_wire();
    f.source.lost_response.store(true, Ordering::Relaxed);
    assert_eq!(f.submit(&preparation, &wire).0, 503);
    let original = f.local_tracking();
    let run = f.store.demo_run(1).unwrap().unwrap();
    let projection = f.store.projection(7, run.fixture).unwrap().unwrap();
    f.store
        .latch_source_fault(
            7,
            run.fixture,
            [13; 32],
            Some(&flashpoint_keeper::store::ApplyEffects {
                projection: projection.bytes,
                intents: vec![],
                quarantine: run.intent_ids,
            }),
        )
        .unwrap();
    let policy = ServerAuthPolicy::public_behind_edge(
        ORIGIN,
        "demo.flashpoint.example",
        wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
        &f.store,
    )
    .unwrap();
    f.store.logout_wallet(&policy, &f.token, now()).unwrap();
    f.source.partial.store(true, Ordering::Relaxed);
    f.source.height.store(151, Ordering::Relaxed);
    let snapshots = f.source.snapshots.load(Ordering::Relaxed);
    let after = f.local_tracking();
    assert_eq!(after["preparation"], original["preparation"]);
    assert_eq!(after["signature"], original["signature"]);
    assert_eq!(after["wire_sha256"], original["wire_sha256"]);
    assert_eq!(after["persisted_source_eligible"], false);
    assert_eq!(after["label"], "reconstruction");
    assert_eq!(f.submit(&preparation, &wire).0, 401);
    assert_eq!(f.source.snapshots.load(Ordering::Relaxed), snapshots);
    let path = f.path("");
    drop(f.store);
    let mut store = Store::open(f.scratch.db()).unwrap();
    let read_api = f.read_profile.bind(&store, f.source.clone());
    let response = request_local_get(&read_api, &mut store, "GET", &path, None, None, "");
    assert_eq!(response.0, 200);
    assert_eq!(response.1, after);
}

#[test]
fn lifecycle_finalized_status_without_native_receipt_refuses_scalar_terminal_and_resend() {
    let mut f = LifecycleHttp::new();
    let preparation=f.preparation(); let wire=f.signed_wire();
    assert_eq!(f.submit(&preparation,&wire).0,200);
    let before=f.store.intent(f.intent).unwrap().unwrap();
    let floor=f.store.context_floor().unwrap();
    for observation in [Observation::FinalizedSuccess{context_slot:100},
        Observation::FinalizedError{context_slot:100,error:"synthetic failure".into()}] {
        assert!(f.store.record_observation(f.intent,observation).is_err());
        assert_eq!(f.store.intent(f.intent).unwrap().unwrap(),before);
    }
    *f.source.status.lock().unwrap()=Some(SignatureStatus{slot:100,confirmations:None,
        commitment:Some(Commitment::Finalized),error:None});
    assert_eq!(f.submit(&preparation,&wire).0,503);
    assert_eq!(f.store.intent(f.intent).unwrap().unwrap(),before);
    assert_eq!(f.store.context_floor().unwrap(),floor);
    assert_eq!(f.source.sends.lock().unwrap().len(),1);
}

#[test]
fn local_rehearsal_routes_preserve_native_slot_zero_and_none_authority() {
    let mut f = LifecycleHttp::new_profile(true);
    let preparation = f.preparation();
    assert_eq!(preparation["mode"], "local-rehearsal");
    assert_eq!(preparation["endpoint"], "http://127.0.0.1:18999/");
    let wire = f.signed_wire();
    let result = f.submit(&preparation, &wire);
    assert_eq!(result.0, 200, "{}", result.2);
    assert_eq!(f.local_tracking()["preparation"], preparation);
    let scratch = Scratch::new();
    let mut api_store = Store::open(scratch.db()).unwrap();
    api_store
        .bind_chain(f.source.genesis, market_client::ID.to_bytes())
        .unwrap();
    let (wrong_profile, _) = bank_with_roles(f.wallet.pubkey().to_bytes(), 100, now() as i64, true);
    let wrong_read_api = local_read_base_api(&api_store)
        .with_demo_control(
            catalog(),
            vec![manifest()],
            wrong_profile.clone(),
            f.source.clone(),
            PLANNER,
        )
        .unwrap();
    let wrong_api = base_api(&api_store)
        .with_demo_control(
            catalog(),
            vec![manifest()],
            wrong_profile,
            f.source.clone(),
            PLANNER,
        )
        .unwrap();
    let path = f.path("submit");
    // Captured mode/profile mismatch never routes local custody through devnet.
    let reads = f.source.snapshots.load(Ordering::Relaxed);
    let response = request(
        &wrong_api,
        &mut f.store,
        "POST",
        &path,
        Some(
            &json!({"preparation_id":preparation["preparation_id"],"wire_base64":STANDARD.encode(&wire)}),
        ),
        Some(&f.token),
        "",
    );
    assert_eq!(response.0, 503);
    assert_eq!(f.source.snapshots.load(Ordering::Relaxed), reads);
    let path = f.path("");
    let response = request_local_get(&wrong_read_api, &mut f.store, "GET", &path, None, None, "");
    assert_eq!(response.0, 200);
    assert_eq!(response.1["preparation"], preparation);
}

#[test]
fn lifecycle_unknown_stale_clock_cursor_and_height_never_resend_or_resign() {
    for change in 0..3 {
        let mut f = LifecycleHttp::new();
        let preparation = f.preparation();
        let wire = f.signed_wire();
        assert_eq!(f.submit(&preparation, &wire).0, 200);
        let before = f.local_tracking();
        assert_eq!(before["transport"], "Unknown");
        f.source.slot.store(101, Ordering::Relaxed);
        match change {
            0 => {
                f.source.unix_seconds.fetch_add(301, Ordering::Relaxed);
            }
            1 => {
                let run = f.store.demo_run(1).unwrap().unwrap();
                f.source
                    .unix_seconds
                    .store(run.start_ms / 1000 + delivered_s(5100), Ordering::Relaxed);
                let response = request(
                    &f.api,
                    &mut f.store,
                    "POST",
                    "/v1/demo/runs/1/advance",
                    Some(
                        &json!({"request_id":"changed-source","expected_cursor":"7","through_seq":"8","consent_version":1}),
                    ),
                    Some(&f.token),
                    "",
                );
                assert_eq!(response.0, 200, "{}", response.2);
            }
            _ => f.source.height.store(151, Ordering::Relaxed),
        }
        let response = f.submit(&preparation, &wire);
        if change == 2 {
            assert_eq!(response.0, 200);
            assert_eq!(response.1["transport"], "ExpiredUnresolved");
        } else {
            assert_eq!(response.0, 503, "{}", response.2);
        }
        let after = f.local_tracking();
        assert_eq!(after["preparation"], before["preparation"]);
        assert_eq!(after["signature"], before["signature"]);
        assert_eq!(after["wire_sha256"], before["wire_sha256"]);
        assert_eq!(f.source.sends.lock().unwrap().len(), 1);
    }
}

#[test]
fn protected_signed_status_tracking_does_not_require_terminal_issuer() {
    let mut f=LifecycleHttp::new(); let preparation=f.preparation(); let wire=f.signed_wire();
    let _response=f.submit(&preparation,&wire);
    let message=f.store.demo_lifecycle_tracking(1,f.intent).unwrap().unwrap().preparation.message().unwrap();
    let outcome=flashpoint_keeper::sender::Sender::new(&mut f.store, market_client::ID.to_bytes())
        .poll(f.intent,&message,f.source.as_ref(),&mut |_,_,_|Ok(flashpoint_keeper::sender::AccountEvidence::Pending));
    assert!(outcome.is_ok(), "SIGNED_NONTERMINAL_TRACKING_REQUIRES_NO_ISSUER: {outcome:?}");
}

// BEGIN FP005 PUBLIC DEMO READ VIEW REFUSAL CONTROLS.
#[test]
fn public_demo_reads_require_owned_census_and_keep_protected_start_available() {
    let scratch = Scratch::new();
    let (api, mut store, token, source) = setup(&scratch, false, false, false);
    for path in ["/v1/demo/catalog".to_owned(), "/v1/demo/runs/1".to_owned(),
        format!("/v1/demo/runs/1/intents/{}", "00".repeat(32)),
        format!("/v1/demo/runs/1/markets/{}/current-source", "00".repeat(32))] {
        let before = demo_database_rows(&scratch.db());
        let response = request(&api, &mut store, "GET", &path, None, None, "");
        assert_eq!(response.0, 503, "PUBLIC_READ_VIEW_REQUIRED: {}", response.2);
        assert_eq!(response.1["status"], 503);
        assert!(response.2.contains("Content-Type: application/problem+json"));
        assert_eq!(demo_database_rows(&scratch.db()), before);
        assert_eq!(source.reads.load(Ordering::Relaxed), 0);
        assert_eq!(source.snapshots.load(Ordering::Relaxed), 0);
    }
    let started = request(&api, &mut store, "POST", "/v1/demo/runs", Some(&start()), Some(&token), "");
    assert_eq!(started.0, 200, "{}", started.2);
    schema(&started.1, "DemoRunState");
    let before = demo_database_rows(&scratch.db());
    assert_eq!(request(&api, &mut store, "GET", "/v1/demo/runs/1", None, None, "").0, 503);
    assert_eq!(demo_database_rows(&scratch.db()), before);
}
// END FP005 PUBLIC DEMO READ VIEW REFUSAL CONTROLS.

#[test]
fn public_missing_view_precedes_semantic_get_without_store_source_or_sender_effects() {
    let mut f = LifecycleHttp::new_profile(true);
    let before = demo_database_rows(&f.scratch.db());
    let snapshots = f.source.snapshots.load(Ordering::Relaxed);
    let latest_reads = f.source.latest_reads.load(Ordering::Relaxed);
    let requests = f.source.requests.lock().unwrap().len();
    let sends = f.source.sends.lock().unwrap().clone();
    let source_path = f.source_path();
    for path in [
        "/v1/demo/catalog".to_owned(),
        "/v1/demo/runs/1".to_owned(),
        "/v1/demo/runs/01".to_owned(),
        f.path(""),
        source_path.clone(),
        source_path.replace("/1/", "/01/"),
    ] {
        let response = request(&f.api, &mut f.store, "GET", &path, None, None, "");
        assert_eq!(response.0, 503, "PUBLIC_MISSING_VIEW_BEFORE_SEMANTICS: {}", response.2);
        schema(&response.1, "Problem");
        assert_eq!(response.1["status"], 503);
        assert!(response.2.contains("Content-Type: application/problem+json"));
        assert!(!response.2.contains(&f.token));
        assert_eq!(demo_database_rows(&f.scratch.db()), before);
        assert_eq!(f.source.snapshots.load(Ordering::Relaxed), snapshots);
        assert_eq!(f.source.latest_reads.load(Ordering::Relaxed), latest_reads);
        assert_eq!(f.source.requests.lock().unwrap().len(), requests);
        assert_eq!(*f.source.sends.lock().unwrap(), sends);
    }
}


#[test]
fn current_source_wire_modes_are_closed_and_preserve_reconstruction_contract() {
    let mut f=LifecycleHttp::new_profile(true);f.open_source();
    let (status,mut value,_)=f.local_current_source();assert_eq!(status,200);
    schema(&value,"DemoSourceObservation");
    value["mode"]=json!("devnet");schema(&value,"DemoSourceObservation");
    assert_eq!(value["schema_version"],1);assert_eq!(value["source_id"],"7");
    assert_eq!(value["label"],"reconstruction");assert_eq!(value.as_object().unwrap().len(),26);
    let doc:Value=serde_json::from_slice(include_bytes!("../../../docs/api/openapi.json")).unwrap();
    assert_eq!(doc["components"]["schemas"]["DemoSourceObservation"]["properties"]["mode"]["enum"],
        json!(["local-rehearsal","devnet"]));
    assert_eq!(doc["components"]["schemas"]["DemoSourceObservation"]["additionalProperties"],false);
}

#[test]
fn lifecycle_submit_closed_body_refuses_unknown_fields_without_source_or_send() {
    let scratch=Scratch::new();let (api,mut store,token,source)=setup(&scratch,false,false,false);
    // demo_business_state_digest is the owned (indexed) history image and
    // refuses a Store without index_state; this un-indexed fixture compares
    // every demo business table directly (a superset: auth/social meta too).
    let before=demo_database_rows(&scratch.db());
    let body=json!({"preparation_id":"01".repeat(32),"wire_base64":"AQ==","ready":true});
    let response=request(&api,&mut store,"POST",&format!("/v1/demo/runs/1/intents/{}/submit","01".repeat(32)),
        Some(&body),Some(&token),"");
    assert_eq!(response.0,400);assert_eq!(source.reads.load(Ordering::SeqCst),0);
    assert_eq!(source.snapshots.load(Ordering::SeqCst),0);assert_eq!(demo_database_rows(&scratch.db()),before);
}
