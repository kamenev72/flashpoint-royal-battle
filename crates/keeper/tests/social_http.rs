use anchor_lang::prelude::Pubkey;
use base64::{engine::general_purpose::STANDARD, Engine};
use flashpoint_keeper::{
    api::LocalApi,
    auth::{ServerAuthPolicy, VerifyProof},
    indexer::{
        accounting::{
            AccountingProjection, Availability, MarketAccounting, OutcomeAccounting,
            PositionAccounting, TerminalTransaction,
        },
        read_api::FinancialReadModel,
    },
    social::x_provider::{ProviderResponse, SyntheticXProvider},
    store::Store,
};
use market_client::state;
use serde_json::{json, Value};
use solana_keypair::Keypair;
use solana_signer::Signer;
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const ORIGIN: &str = "http://127.0.0.1:4173";
const REDIRECT: &str = "http://127.0.0.1:4173/x/callback";
const MARKET_ID: [u8; 32] = [17; 32];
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
        let path = std::env::temp_dir().join(format!(
            "fp004-social-http-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn store(&self) -> Store {
        let mut store = Store::open(self.0.join("keeper.sqlite")).unwrap();
        store
            .bind_chain([7; 32], market_client::ID.to_bytes())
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
struct Fixture {
    _scratch: Scratch,
    store: Store,
    api: LocalApi,
    wallet: Keypair,
    token: String,
}
fn request(
    method: &str,
    path: &str,
    body: Option<&Value>,
    token: Option<&str>,
    extra: &str,
) -> Vec<u8> {
    let bytes = body
        .map(|v| serde_json::to_vec(v).unwrap())
        .unwrap_or_default();
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n");
    if body.is_some() {
        head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            bytes.len()
        ));
    }
    if let Some(token) = token {
        head.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    head.push_str(extra);
    head.push_str("\r\n");
    let mut out = head.into_bytes();
    out.extend(bytes);
    out
}
fn response(api: &LocalApi, store: &mut Store, bytes: &[u8]) -> (u16, String, Value) {
    let wire = String::from_utf8(api.response_with_store(bytes, store)).unwrap();
    let (head, body) = wire.split_once("\r\n\r\n").unwrap();
    (
        head.split(' ').nth(1).unwrap().parse().unwrap(),
        head.to_owned(),
        if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(body).unwrap()
        },
    )
}
fn login(api: &LocalApi, store: &mut Store, wallet: &Keypair) -> String {
    let (status, _, challenge) = response(
        api,
        store,
        &request(
            "POST",
            "/v1/auth/challenge",
            Some(&json!({"wallet":wallet.pubkey().to_string()})),
            None,
            "",
        ),
    );
    assert_eq!(status, 200);
    let message = challenge["message"].as_str().unwrap().as_bytes();
    let proof = json!({"challenge_id":challenge["challenge_id"],"account":wallet.pubkey().to_string(),"signed_message":STANDARD.encode(message),"signature":STANDARD.encode(wallet.sign_message(message).as_ref()),"signature_type":"ed25519"});
    let (status, _, grant) = response(
        api,
        store,
        &request("POST", "/v1/auth/verify", Some(&proof), None, ""),
    );
    assert_eq!(status, 200);
    grant["token"].as_str().unwrap().to_owned()
}
impl Fixture {
    fn new() -> Self {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        // Freeze the actual shared Store policy on its normal browser API.
        let api = LocalApi::bind_wallet_auth_with_store(
            "127.0.0.1:0",
            projection_cache(),
            ORIGIN,
            &store,
        )
        .unwrap();
        let wallet = Keypair::new();
        let token = login(&api, &mut store, &wallet);
        Self {
            _scratch: scratch,
            store,
            api,
            wallet,
            token,
        }
    }
    fn call(&mut self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let (status, _, value) = response(
            &self.api,
            &mut self.store,
            &request(method, path, body.as_ref(), Some(&self.token), ""),
        );
        (status, value)
    }
    fn create(&mut self) {
        assert_eq!(
            self.call("POST", "/v1/profile/create", Some(json!({}))).0,
            200
        );
    }
    fn public(&mut self) -> (u16, Value) {
        let path = format!("/v1/profiles/{}", self.wallet.pubkey());
        let (status, _, value) = response(
            &self.api,
            &mut self.store,
            &request("GET", &path, None, None, ""),
        );
        (status, value)
    }
    fn consent(&mut self, version: u64, open: bool, x: bool) -> (u16, Value) {
        self.call("POST", "/v1/privacy", Some(json!({"expected_version":version.to_string(),"reveal_open_positions":open,"x_public_link":x})))
    }
    fn x(&mut self, token_response: ProviderResponse) {
        let provider = SyntheticXProvider::new(
            token_response,
            ProviderResponse::synthetic(
                200,
                br#"{"data":{"id":"18446744073709551615","username":"same_handle"}}"#.to_vec(),
                1,
            ),
        );
        // The configuration stays server-owned; no request chooses a redirect.
        let old = std::mem::replace(
            &mut self.api,
            LocalApi::bind_indexer("127.0.0.1:0", &json!({})).unwrap(),
        );
        self.api = old
            .with_social_x("synthetic-public-client", REDIRECT, Box::new(provider))
            .unwrap();
    }
    fn begin(&mut self) -> String {
        let (status, value) = self.call(
            "POST",
            "/v1/x/begin",
            Some(json!({"express_public_link_consent":true})),
        );
        assert_eq!(status, 200, "{value}");
        assert_eq!(value["evidence_class"], "simulated");
        assert!(value["authorization_url"]
            .as_str()
            .unwrap()
            .contains("code_challenge_method=S256"));
        value["state"].as_str().unwrap().to_owned()
    }
    fn callback(&mut self, state: &str, code: Value) -> (u16, Value) {
        self.call(
            "POST",
            "/v1/x/callback",
            Some(json!({"state":state,"code":code})),
        )
    }
    fn share(&mut self, suffix: &str) -> (u16, Value) {
        let financial = if suffix.contains("snapshot_id=") {
            String::new()
        } else {
            let path = format!(
                "/v1/wallet-analytics/{}?view=summary&period=all-time",
                self.wallet.pubkey()
            );
            let (status, _, value) = response(
                &self.api,
                &mut self.store,
                &request("GET", &path, None, None, ""),
            );
            assert_eq!(status, 200, "{value}");
            format!(
                "&financial_snapshot={}",
                value["snapshot_id"].as_str().unwrap()
            )
        };
        let path = format!(
            "/v1/share/{}?market_id={}&period=all-time{financial}{suffix}",
            self.wallet.pubkey(),
            "11".repeat(32)
        );
        let (status, _, value) = response(
            &self.api,
            &mut self.store,
            &request("GET", &path, None, None, ""),
        );
        (status, value)
    }
}
fn projection_cache() -> flashpoint_keeper::api::ProjectionCache {
    use flashpoint_keeper::{
        events::{encode_revision, ActionV1, RevisionV1, StatsEvidenceV1},
        reducer::{decode_projection, reduce, ReducerConfig},
        store::{digest_bytes, Projection},
    };
    let config = ReducerConfig {
        source: 7,
        fixture: 91,
        archive_digest: [0; 32],
        first_seq: 1,
        ttl_ms: 300_000,
    };
    let revision = RevisionV1 {
        version: 1,
        source: 7,
        fixture: 91,
        seq: 1,
        action_id: 1,
        ts: 1000,
        clock: None,
        status_id: None,
        confirmed: None,
        scoring_side: None,
        stats: StatsEvidenceV1::Full { side1: 0, side2: 0 },
        action: ActionV1::Connected,
        witness: None,
    };
    let event = encode_revision(&revision).unwrap();
    let effects = reduce(None, &event, &config).unwrap();
    let projection = Projection {
        cursor: event.key,
        digest: digest_bytes(&effects.projection),
        bytes: effects.projection,
    };
    let source = decode_projection(&projection, &config).unwrap();
    flashpoint_keeper::api::ProjectionCache::new(
        &source,
        None,
        flashpoint_keeper::api::CacheContext {
            genesis: [7; 32],
            program: market_client::ID.to_bytes(),
            slot_floor: 0,
            source_age_ms: None,
            stale: true,
        },
    )
    .unwrap()
}
fn success_token() -> ProviderResponse {
    ProviderResponse::synthetic(200, br#"{"token_type":"bearer","access_token":"fixture-ephemeral-token","scope":"tweet.read users.read"}"#.to_vec(), 1)
}
fn model(wallet: [u8; 32], open: bool, as_of: u64) -> FinancialReadModel {
    model_with_binding(wallet, open, as_of, None, None)
}
fn model_with_binding(
    wallet: [u8; 32],
    open: bool,
    as_of: u64,
    genesis: Option<[u8; 32]>,
    program: Option<[u8; 32]>,
) -> FinancialReadModel {
    let address =
        Pubkey::find_program_address(&[state::seeds::MARKET, &MARKET_ID], &market_client::ID)
            .0
            .to_bytes();
    let market = MarketAccounting {
        market_id: MARKET_ID,
        source_id: 7,
        fixture_id: u64::MAX,
        k: 2,
        template_id: 1,
        template_version: 1,
        question_key: [0; 32],
        birth_ref: [0; 32],
        terms_hash: [0; 32],
        admission_deadline_slot: 1,
        status: if open {
            state::status::OPEN
        } else {
            state::status::RESOLVED
        },
        epoch: 0,
        event_seq: 2,
        lifecycle_seq: 1,
        outcomes: [OutcomeAccounting::default(); 8],
        reserve_r: 0,
        fee_locked: 0,
        total_gross: 0,
        buy_count: 0,
        cashback_accrued: 0,
        referral_accrued: 0,
        referral_swept: 0,
        treasury_withdrawn: 0,
        paid_winnings: 0,
        paid_cashback: 0,
        paid_refunds: 0,
        r_final: 0,
        s_winner: 1,
        winning_outcome: 0,
        void_reason: 0,
        resolution_ref: [0; 32],
        terminal: (!open).then_some(TerminalTransaction {
            slot: as_of,
            signature: vec![3; 64],
            block_time: Some(now() as i64 - 1),
        }),
        accruals: BTreeMap::new(),
        availability: Availability::Available,
    };
    FinancialReadModel::from_projection(
        AccountingProjection {
            analytics: flashpoint_keeper::indexer::accounting::AnalyticsAccounting {
                genesis,
                program,
                ..Default::default()
            },
            as_of,
            availability: Availability::Available,
            markets: [(address, market)].into(),
            positions: [(
                (address, wallet),
                PositionAccounting {
                    gross: 9_007_199_254_740_993,
                    gross_by_outcome: [9_007_199_254_740_993, 0, 0, 0, 0, 0, 0, 0],
                    buy_count: 1,
                    ..PositionAccounting::default()
                },
            )]
            .into(),
            referrers: BTreeMap::new(),
            subjects: BTreeMap::new(),
            missing_prefix: BTreeMap::new(),
        },
        now() as i64,
    )
    .unwrap()
}

#[test]
fn profile_creation_requires_native_auth_and_never_accepts_a_body_wallet() {
    let mut f = Fixture::new();
    assert_eq!(
        response(
            &f.api,
            &mut f.store,
            &request("POST", "/v1/profile/create", Some(&json!({})), None, "")
        )
        .0,
        401
    );
    assert_eq!(
        f.call(
            "POST",
            "/v1/profile/create",
            Some(json!({"wallet":Keypair::new().pubkey().to_string()}))
        )
        .0,
        400
    );
    f.create();
    assert_eq!(
        f.store
            .social_profile(f.wallet.pubkey().to_bytes())
            .unwrap()
            .unwrap()
            .version,
        0
    );
}
#[test]
fn public_profile_is_closed_metadata_only_schema2() {
    let mut f = Fixture::new();
    f.create();
    let (status, value) = f.public();
    assert_eq!(status, 200);
    assert_eq!(value.as_object().unwrap().len(), 5);
    assert_eq!(value["wallet"], f.wallet.pubkey().to_string());
    assert_eq!(value["version"], "0");
    assert_eq!(value["schema_version"], 2);
    assert!(value.get("reveal_open_positions").is_none());
    assert!(value.get("open_positions").is_none());
    assert!(value["x_link"].is_null());
    assert!(value.get("consent").is_none());
}
#[test]
fn missing_public_profile_does_not_create_store_state() {
    let mut f = Fixture::new();
    assert_eq!(f.public().0, 404);
    assert!(f
        .store
        .social_profile(f.wallet.pubkey().to_bytes())
        .unwrap()
        .is_none());
}
#[test]
fn authenticated_profile_updates_use_wallet_and_checked_decimal_cas() {
    let mut f = Fixture::new();
    f.create();
    let (status, value) = f.call(
        "POST",
        "/v1/profile",
        Some(json!({"expected_version":"0","display_name":"Алиса <script>"})),
    );
    assert_eq!(status, 200);
    assert_eq!(value["version"], "1");
    assert_eq!(
        value["consent"],
        json!({"reveal_open_positions":false,"x_public_link":false})
    );
    assert_eq!(
        f.call(
            "POST",
            "/v1/profile",
            Some(json!({"expected_version":"0","display_name":"stale"}))
        )
        .0,
        401
    );
    for version in [json!(1), json!("01"), json!("18446744073709551616")] {
        assert_eq!(
            f.call(
                "POST",
                "/v1/profile",
                Some(json!({"expected_version":version,"display_name":null}))
            )
            .0,
            400
        );
    }
    assert_eq!(f.public().1["display_name"], "Алиса <script>");
}
#[test]
fn independently_verified_wallets_keep_separate_profiles() {
    let mut f = Fixture::new();
    f.create();
    let other = Keypair::new();
    let token = login(&f.api, &mut f.store, &other);
    assert_eq!(
        response(
            &f.api,
            &mut f.store,
            &request(
                "POST",
                "/v1/profile/create",
                Some(&json!({})),
                Some(&token),
                ""
            )
        )
        .0,
        200
    );
    assert_eq!(
        f.call(
            "POST",
            "/v1/profile",
            Some(json!({"expected_version":"0","display_name":"only first"}))
        )
        .0,
        200
    );
    assert!(f
        .store
        .social_profile(other.pubkey().to_bytes())
        .unwrap()
        .unwrap()
        .display_name
        .is_none());
}
#[test]
fn deprecated_privacy_bit_roundtrips_without_changing_public_metadata_contract() {
    let mut f = Fixture::new();
    f.create();
    f.api
        .replace_financial_model(model(f.wallet.pubkey().to_bytes(), true, 42))
        .unwrap();
    for (version, bit) in [(0, true), (1, false)] {
        assert_eq!(f.consent(version, bit, false).0, 200);
        let public = f.public();
        assert_eq!(public.0, 200);
        assert_eq!(public.1["schema_version"], 2);
        assert!(public.1.get("open_positions").is_none());
        assert!(public.1.get("reveal_open_positions").is_none());
        let own = f.call("GET", "/v1/profile", None);
        assert_eq!(own.0, 200);
        assert_eq!(own.1["consent"]["reveal_open_positions"], bit);
        let share = f.share("");
        assert_eq!(share.0, 200, "{}", share.1);
        assert_eq!(
            share.1["metadata"]["open_positions"][0]["gross"],
            "9007199254740993"
        );
    }
}
#[test]
fn metadata_profile_does_not_require_a_financial_model() {
    let mut f = Fixture::new();
    f.create();
    assert_eq!(f.consent(0, true, false).0, 200);
    assert_eq!(f.public().0, 200);
    assert!(f.public().1.get("open_positions").is_none());
}
#[test]
fn social_mutations_reject_queries_unknown_fields_and_duplicate_framing() {
    let mut f = Fixture::new();
    f.create();
    assert_eq!(
        f.call(
            "POST",
            "/v1/privacy?wallet=other",
            Some(
                json!({"expected_version":"0","reveal_open_positions":true,"x_public_link":false})
            )
        )
        .0,
        400
    );
    assert_eq!(f.call("POST","/v1/privacy",Some(json!({"expected_version":"0","reveal_open_positions":true,"x_public_link":false,"wallet":"other"}))).0,400);
    assert_eq!(
        response(
            &f.api,
            &mut f.store,
            &request(
                "POST",
                "/v1/profile/create",
                Some(&json!({})),
                Some(&f.token),
                "Content-Length: 2\r\n"
            )
        )
        .0,
        400
    );
    assert_eq!(
        response(
            &f.api,
            &mut f.store,
            &request(
                "POST",
                "/v1/profile/create",
                Some(&json!({})),
                Some(&f.token),
                "Transfer-Encoding: chunked\r\n"
            )
        )
        .0,
        400
    );
}
#[test]
fn social_preflight_admits_only_authorization_content_type_and_exact_origin() {
    let mut f = Fixture::new();
    let extra=format!("Origin: {ORIGIN}\r\nAccess-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: authorization,content-type\r\n");
    let (status, head, _) = response(
        &f.api,
        &mut f.store,
        &request("OPTIONS", "/v1/privacy", None, None, &extra),
    );
    assert_eq!(status, 204);
    assert!(head.contains("Access-Control-Allow-Headers: content-type,authorization"));
    for bad in [
        extra.replace(ORIGIN, "http://127.0.0.1:6666"),
        extra.replace(
            "authorization,content-type",
            "authorization,content-type,x-wallet",
        ),
    ] {
        assert_eq!(
            response(
                &f.api,
                &mut f.store,
                &request("OPTIONS", "/v1/privacy", None, None, &bad)
            )
            .0,
            400
        );
    }
}
#[test]
fn browser_social_writes_validate_fetch_metadata_before_mutation() {
    let mut f = Fixture::new();
    let extra=format!("Origin: {ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n");
    let (status, head, _) = response(
        &f.api,
        &mut f.store,
        &request(
            "POST",
            "/v1/profile/create",
            Some(&json!({})),
            Some(&f.token),
            &extra,
        ),
    );
    assert_eq!(status, 200);
    assert!(head.contains(&format!("Access-Control-Allow-Origin: {ORIGIN}")));
    assert_eq!(
        response(
            &f.api,
            &mut f.store,
            &request(
                "POST",
                "/v1/profile",
                Some(&json!({"expected_version":"0","display_name":"evil"})),
                Some(&f.token),
                &extra.replace("same-site", "cross-site")
            )
        )
        .0,
        400
    );
    assert!(f.public().1["display_name"].is_null());
}

#[test]
fn browser_social_mutations_accept_finite_cache_headers() {
    let mut f = Fixture::new();
    let browser = format!("Origin: {ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n");
    for (path, body, cache, version) in [
        (
            "/v1/profile/create",
            json!({}),
            "Cache-Control: no-cache\r\nPragma: no-cache\r\n",
            "0",
        ),
        (
            "/v1/profile",
            json!({"expected_version":"0","display_name":"Chromium"}),
            "Cache-Control: no-store, max-age=0\r\n",
            "1",
        ),
        (
            "/v1/privacy",
            json!({"expected_version":"1","reveal_open_positions":false,"x_public_link":true}),
            "Cache-Control: max-age=0, no-cache, no-store\r\n",
            "2",
        ),
    ] {
        let (status, head, value) = response(
            &f.api,
            &mut f.store,
            &request(
                "POST",
                path,
                Some(&body),
                Some(&f.token),
                &format!("{browser}{cache}"),
            ),
        );
        assert_eq!(status, 200, "{path}: {value}");
        assert_eq!(value["version"], version);
        assert!(head.contains(&format!("Access-Control-Allow-Origin: {ORIGIN}")));
    }
    let stored = f
        .store
        .social_profile(f.wallet.pubkey().to_bytes())
        .unwrap()
        .unwrap();
    assert_eq!(stored.version, 2);
    assert_eq!(stored.display_name.as_deref(), Some("Chromium"));
    assert!(stored.consent.x_public_link);
    assert!(!stored.consent.reveal_open_positions);
}

#[test]
fn social_preflight_accepts_finite_browser_cache_headers_without_mutation() {
    let mut f = Fixture::new();
    f.create();
    let before = f
        .store
        .social_profile(f.wallet.pubkey().to_bytes())
        .unwrap();
    let extra = format!("Origin: {ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\nAccess-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: authorization,content-type\r\nCache-Control: no-cache, max-age=0\r\nPragma: no-cache\r\n");
    let (status, head, body) = response(
        &f.api,
        &mut f.store,
        &request("OPTIONS", "/v1/privacy", None, None, &extra),
    );
    assert_eq!(status, 204);
    assert!(body.is_null());
    assert!(head.contains("Access-Control-Allow-Headers: content-type,authorization"));
    assert_eq!(
        f.store
            .social_profile(f.wallet.pubkey().to_bytes())
            .unwrap(),
        before
    );
    assert_eq!(
        f.call(
            "POST",
            "/v1/profile",
            Some(json!({"expected_version":"0","display_name":"still authenticated"}))
        )
        .0,
        200
    );
}

#[test]
fn social_cache_header_refusals_leave_profile_and_session_unchanged() {
    let mut f = Fixture::new();
    f.create();
    let browser = format!("Origin: {ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n");
    let before = f
        .store
        .social_profile(f.wallet.pubkey().to_bytes())
        .unwrap();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &f.store).unwrap();
    let session_version = f
        .store
        .authenticate_wallet(&policy, &f.token, now())
        .unwrap()
        .session_version();
    let mut refused: Vec<_> = [
        "Cache-Control: public\r\n",
        "Cache-Control: max-age=1\r\n",
        "Cache-Control: no-cache,\r\n",
        "Cache-Control: ,no-store\r\n",
        "Cache-Control: no-cache,,no-store\r\n",
        "Cache-Control: \r\n",
        "Pragma: no-store\r\n",
        "Pragma: \r\n",
    ]
    .into_iter()
    .map(|cache| format!("{browser}{cache}"))
    .collect();
    refused.push(format!(
        "{}Cache-Control: no-cache\r\n",
        browser.replace(ORIGIN, "http://127.0.0.1:6666")
    ));
    refused.push(format!(
        "{}Cache-Control: no-cache\r\n",
        browser.replace("Sec-Fetch-Mode: cors\r\n", "")
    ));
    refused.push("Cache-Control: no-cache\r\nPragma: no-cache\r\n".into());
    for extra in refused {
        let (status, _, _) = response(
            &f.api,
            &mut f.store,
            &request(
                "POST",
                "/v1/profile",
                Some(&json!({"expected_version":"0","display_name":"refused"})),
                Some(&f.token),
                &extra,
            ),
        );
        assert_eq!(status, 400, "{extra}");
        assert_eq!(
            f.store
                .social_profile(f.wallet.pubkey().to_bytes())
                .unwrap(),
            before
        );
        assert_eq!(
            f.store
                .authenticate_wallet(&policy, &f.token, now())
                .unwrap()
                .session_version(),
            session_version
        );
    }
}

#[test]
fn browser_cache_headers_do_not_admit_credentials_or_framing() {
    let mut f = Fixture::new();
    f.create();
    let browser = format!("Origin: {ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\nCache-Control: no-cache\r\nPragma: no-cache\r\n");
    let before = f
        .store
        .social_profile(f.wallet.pubkey().to_bytes())
        .unwrap();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &f.store).unwrap();
    let session_version = f
        .store
        .authenticate_wallet(&policy, &f.token, now())
        .unwrap()
        .session_version();
    for extra in [
        "Cookie: ambient=credential\r\n",
        "X-Wallet: other\r\n",
        "Transfer-Encoding: chunked\r\n",
        "Content-Length: 2\r\n",
        "Authorization: Bearer duplicate\r\n",
    ] {
        let (status, _, _) = response(
            &f.api,
            &mut f.store,
            &request(
                "POST",
                "/v1/auth/logout",
                Some(&json!({})),
                Some(&f.token),
                &format!("{browser}{extra}"),
            ),
        );
        assert_eq!(status, 400, "{extra}");
        assert_eq!(
            f.store
                .social_profile(f.wallet.pubkey().to_bytes())
                .unwrap(),
            before
        );
        assert_eq!(
            f.store
                .authenticate_wallet(&policy, &f.token, now())
                .unwrap()
                .session_version(),
            session_version
        );
    }
}

#[test]
fn social_body_bounds_and_public_authorization_header_are_refused() {
    let mut f = Fixture::new();
    let body = json!({"display_name":"x".repeat(16_384)});
    assert_eq!(f.call("POST", "/v1/profile", Some(body)).0, 413);
    assert_eq!(
        f.call("GET", &format!("/v1/profiles/{}", f.wallet.pubkey()), None)
            .0,
        400
    );
}
#[test]
fn x_routes_without_an_admitted_provider_return_unavailable() {
    let mut f = Fixture::new();
    f.create();
    assert_eq!(
        f.call(
            "POST",
            "/v1/x/begin",
            Some(json!({"express_public_link_consent":true}))
        )
        .0,
        503
    );
    assert!(f.public().1["x_link"].is_null());
}
#[test]
fn x_begin_requires_both_stored_and_express_consent() {
    let mut f = Fixture::new();
    f.create();
    f.x(success_token());
    assert_eq!(
        f.call(
            "POST",
            "/v1/x/begin",
            Some(json!({"express_public_link_consent":true}))
        )
        .0,
        401
    );
    assert_eq!(f.consent(0, false, true).0, 200);
    for body in [json!({"express_public_link_consent":false}), json!({})] {
        assert_eq!(f.call("POST", "/v1/x/begin", Some(body)).0, 400);
    }
}
#[test]
fn x_callback_commits_only_simulated_observation_without_ephemeral_secrets() {
    let mut f = Fixture::new();
    f.create();
    f.x(success_token());
    assert_eq!(f.consent(0, false, true).0, 200);
    let state = f.begin();
    let (status, value) = f.callback(&state, json!("fixture-code"));
    assert_eq!(status, 200);
    assert_eq!(value["x_link"]["x_id"], "18446744073709551615");
    assert_eq!(value["x_link"]["evidence_class"], "simulated");
    assert_eq!(value["x_link"]["method"], "oauth2_pkce_s256");
    assert!(
        value["x_link"]["observed_at"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            <= now()
    );
    let serialized = serde_json::to_string(&value).unwrap();
    for secret in [
        "fixture-code",
        "fixture-ephemeral-token",
        "code_verifier",
        "access_token",
    ] {
        assert!(!serialized.contains(secret));
    }
    assert_ne!(f.callback(&state, json!("fixture-code")).0, 200);
    assert_eq!(f.public().1["x_link"], value["x_link"]);
}
#[test]
fn x_denial_and_provider_failure_consume_the_attempt_without_touching_chain() {
    for (token, code) in [
        (success_token(), Value::Null),
        (
            ProviderResponse::synthetic(503, b"provider secret error".to_vec(), 1),
            json!("fixture-code"),
        ),
    ] {
        let mut f = Fixture::new();
        f.create();
        f.x(token);
        assert_eq!(f.consent(0, false, true).0, 200);
        let state = f.begin();
        assert_ne!(f.callback(&state, code).0, 200);
        assert_ne!(f.callback(&state, json!("fixture-code")).0, 200);
        assert!(f.public().1["x_link"].is_null());
        assert_eq!(
            f.store.chain_binding().unwrap(),
            Some(([7; 32], market_client::ID.to_bytes()))
        );
    }
}
#[test]
fn logout_consumes_callback_and_a_new_session_cannot_replay_it() {
    let mut f = Fixture::new();
    f.create();
    f.x(success_token());
    assert_eq!(f.consent(0, false, true).0, 200);
    let state = f.begin();
    assert_eq!(f.call("POST", "/v1/auth/logout", Some(json!({}))).0, 200);
    assert_eq!(f.callback(&state, json!("fixture-code")).0, 401);
    f.token = login(&f.api, &mut f.store, &f.wallet);
    assert_ne!(f.callback(&state, json!("fixture-code")).0, 200);
    assert!(f.public().1["x_link"].is_null());
}

#[test]
fn invalid_string_callback_code_is_consumed_by_the_protocol_owner_before_retry() {
    for code in [String::new(), "bad\ncode".to_owned(), "x".repeat(2049)] {
        let mut f = Fixture::new();
        f.create();
        f.x(success_token());
        assert_eq!(f.consent(0, false, true).0, 200);
        let state = f.begin();
        assert_ne!(f.callback(&state, json!(code)).0, 200);
        assert_ne!(f.callback(&state, json!("fixture-code")).0, 200);
        assert!(f.public().1["x_link"].is_null());
    }
}
#[test]
fn unlink_during_pending_x_exchange_invalidates_callback_and_is_immediate() {
    let mut f = Fixture::new();
    f.create();
    f.x(success_token());
    assert_eq!(f.consent(0, false, true).0, 200);
    let state = f.begin();
    assert_eq!(
        f.call(
            "POST",
            "/v1/x/unlink",
            Some(json!({"expected_version":"1"}))
        )
        .0,
        200
    );
    assert_ne!(f.callback(&state, json!("fixture-code")).0, 200);
    assert!(f.public().1["x_link"].is_null());
}
#[test]
fn revoked_x_consent_hides_an_existing_observation_without_provider_call() {
    let mut f = Fixture::new();
    f.create();
    f.x(success_token());
    assert_eq!(f.consent(0, false, true).0, 200);
    let state = f.begin();
    assert_eq!(f.callback(&state, json!("fixture-code")).0, 200);
    assert_eq!(f.consent(2, false, false).0, 200);
    assert!(f.public().1["x_link"].is_null());
}
#[test]
fn share_pins_exact_financial_snapshot_and_escapes_the_profile_title() {
    let mut f = Fixture::new();
    f.create();
    assert_eq!(
        f.call(
            "POST",
            "/v1/profile",
            Some(json!({"expected_version":"0","display_name":"<script> & \"Alice\""}))
        )
        .0,
        200
    );
    f.api
        .replace_financial_model(model(f.wallet.pubkey().to_bytes(), false, 42))
        .unwrap();
    let (status, value) = f.share("");
    assert_eq!(status, 200, "{value}");
    assert_eq!(value["metadata"]["as_of"], "42");
    assert_eq!(value["metadata"]["wallet"], f.wallet.pubkey().to_string());
    assert_eq!(value["metadata"]["profile_version"], "1");
    assert_eq!(
        value["metadata"]["referrer_target"],
        format!(
            "/markets/{}?referrer={}",
            "11".repeat(32),
            f.wallet.pubkey()
        )
    );
    assert!(value["html"]
        .as_str()
        .unwrap()
        .contains("&lt;script&gt; &amp; &quot;Alice&quot;"));
    assert!(!value["html"].as_str().unwrap().contains("<script>"));
    let id = value["metadata"]["snapshot_id"].as_str().unwrap();
    f.api
        .replace_financial_model(model(f.wallet.pubkey().to_bytes(), false, 43))
        .unwrap();
    assert_eq!(
        f.share(&format!("&snapshot_id={id}")).1["metadata"]["as_of"],
        "42"
    );
}
#[test]
fn metadata_version_change_refuses_old_share_but_public_position_remains() {
    let mut f = Fixture::new();
    f.create();
    f.api
        .replace_financial_model(model(f.wallet.pubkey().to_bytes(), true, 42))
        .unwrap();
    assert_eq!(f.consent(0, true, false).0, 200);
    let (status, value) = f.share("");
    assert_eq!(status, 200);
    assert_eq!(
        value["metadata"]["open_positions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let id = value["metadata"]["snapshot_id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(f.consent(1, false, false).0, 200);
    assert_ne!(f.share(&format!("&snapshot_id={id}")).0, 200);
    assert_eq!(
        f.share("").1["metadata"]["open_positions"][0]["gross"],
        "9007199254740993"
    );
}
#[test]
fn share_rejects_foreign_snapshot_query_market_or_period() {
    let mut f = Fixture::new();
    f.create();
    f.api
        .replace_financial_model(model(f.wallet.pubkey().to_bytes(), false, 42))
        .unwrap();
    let (status, value) = f.share("");
    assert_eq!(status, 200);
    let id = value["metadata"]["snapshot_id"].as_str().unwrap();
    for path in [
        format!(
            "/v1/share/{}?market_id={}&period=7d&snapshot_id={id}",
            f.wallet.pubkey(),
            "11".repeat(32)
        ),
        format!(
            "/v1/share/{}?market_id={}&period=all-time&snapshot_id={id}",
            f.wallet.pubkey(),
            "12".repeat(32)
        ),
        format!(
            "/v1/share/{}?market_id={}&period=all-time&referrer=evil",
            f.wallet.pubkey(),
            "11".repeat(32)
        ),
    ] {
        assert_eq!(
            response(&f.api, &mut f.store, &request("GET", &path, None, None, "")).0,
            400
        );
    }
}
#[test]
fn missing_financial_share_is_unavailable_and_no_store_borrow_never_reopens_writer() {
    let mut f = Fixture::new();
    f.create();
    let wallet_path = format!(
        "/v1/wallet-analytics/{}?view=summary&period=all-time",
        f.wallet.pubkey()
    );
    assert_eq!(
        response(
            &f.api,
            &mut f.store,
            &request("GET", &wallet_path, None, None, "")
        )
        .0,
        503
    );
    // Mint a real data-only root, then withdraw its model; never invent a token.
    f.api
        .replace_financial_model(model_with_binding(
            f.wallet.pubkey().to_bytes(),
            false,
            42,
            Some([7; 32]),
            Some(market_client::ID.to_bytes()),
        ))
        .unwrap();
    let (status, _, root) = response(
        &f.api,
        &mut f.store,
        &request("GET", &wallet_path, None, None, ""),
    );
    assert_eq!(status, 200);
    let financial_id = root["snapshot_id"].as_str().unwrap();
    let share_path = format!(
        "/v1/share/{}?market_id={}&period=all-time&financial_snapshot={financial_id}",
        f.wallet.pubkey(),
        "11".repeat(32)
    );
    f.api.clear_financial_model();
    for path in [wallet_path, share_path] {
        let (status, _, _) = response(&f.api, &mut f.store, &request("GET", &path, None, None, ""));
        assert_eq!(status, 503, "{path}");
    }
    let bytes = request(
        "POST",
        "/v1/profile",
        Some(&json!({"expected_version":"0","display_name":"no writer"})),
        Some(&f.token),
        "",
    );
    assert!(f.api.response(&bytes).starts_with(b"HTTP/1.1 503"));
    assert!(f.public().1["display_name"].is_null());
}
#[test]
fn expired_native_session_cannot_read_or_mutate_profile() {
    let mut f = Fixture::new();
    f.create();
    let policy = ServerAuthPolicy::from_store(ORIGIN, &f.store).unwrap();
    let old = now() - 100_000;
    let challenge = f
        .store
        .auth_challenge(&policy, f.wallet.pubkey(), old)
        .unwrap();
    let signature = f.wallet.sign_message(challenge.as_bytes());
    let proof = VerifyProof {
        challenge_id: challenge
            .message()
            .lines()
            .find_map(|v| v.strip_prefix("Nonce: "))
            .unwrap(),
        account: f.wallet.pubkey(),
        signed_message: challenge.as_bytes(),
        signature: &signature.as_ref().try_into().unwrap(),
        signature_type: "ed25519",
    };
    f.token = f
        .store
        .auth_verify(&policy, &proof, old)
        .unwrap()
        .token()
        .to_owned();
    assert_eq!(
        f.call(
            "POST",
            "/v1/profile",
            Some(json!({"expected_version":"0","display_name":"expired"}))
        )
        .0,
        401
    );
    assert_eq!(f.call("GET", "/v1/profile", None).0, 401);
    assert!(f.public().1["display_name"].is_null());
}

#[test]
fn native_socket_social_write_borrows_the_existing_writer_and_survives_bad_client() {
    use std::{
        io::{Read, Write},
        net::TcpStream,
        thread,
        time::{Duration, Instant},
    };
    let f = Fixture::new();
    let address = f.api.local_addr().unwrap();
    let bytes = request(
        "POST",
        "/v1/profile/create",
        Some(&json!({})),
        Some(&f.token),
        "",
    );
    let server = thread::spawn(move || {
        let mut store = f.store;
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut count = 0;
        while count < 2 {
            assert!(Instant::now() < deadline);
            if f.api.serve_ready_with_store(&mut store).unwrap() {
                count += 1;
            } else {
                thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(store
            .social_profile(f.wallet.pubkey().to_bytes())
            .unwrap()
            .is_some());
        drop(store);
        drop(f._scratch);
    });
    let mut malformed = TcpStream::connect(address).unwrap();
    malformed
        .write_all(b"POST /v1/profile/create HTTP/1.1\r\nHost: evil.test\r\n\r\n")
        .unwrap();
    let mut refused = Vec::new();
    malformed.read_to_end(&mut refused).unwrap();
    assert!(refused.starts_with(b"HTTP/1.1 400"));
    let mut client = TcpStream::connect(address).unwrap();
    client.write_all(&bytes).unwrap();
    let mut out = Vec::new();
    client.read_to_end(&mut out).unwrap();
    assert!(out.starts_with(b"HTTP/1.1 200"));
    server.join().unwrap();
}

#[test]
fn share_optional_metadata_version_fence_does_not_require_profile() {
    let mut f = Fixture::new();
    f.api
        .replace_financial_model(model(f.wallet.pubkey().to_bytes(), false, 42))
        .unwrap();
    let (status, value) = f.share("");
    assert_eq!(status, 200, "{value}");
    assert_eq!(value["metadata"]["schema_version"], 2);
    assert!(value["metadata"]["profile_version"].is_null());
    assert!(f
        .store
        .social_profile(f.wallet.pubkey().to_bytes())
        .unwrap()
        .is_none());
    let id = value["metadata"]["snapshot_id"].as_str().unwrap();
    f.create();
    assert_eq!(f.share(&format!("&snapshot_id={id}")).0, 400);
}
#[test]
fn authenticated_profile_read_uses_own_principal_and_preserves_deprecated_bit() {
    let mut f = Fixture::new();
    f.create();
    assert_eq!(f.consent(0, true, false).0, 200);
    let (status, value) = f.call("GET", "/v1/profile", None);
    assert_eq!(status, 200, "{value}");
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["wallet"], f.wallet.pubkey().to_string());
    assert_eq!(value["consent"]["reveal_open_positions"], true);
    assert_ne!(f.call("GET", "/v1/profile?wallet=other", None).0, 200);
    assert_eq!(f.call("POST", "/v1/auth/logout", Some(json!({}))).0, 200);
    assert_eq!(f.call("GET", "/v1/profile", None).0, 401);
}

#[test]
fn own_profile_get_requires_auth_and_never_selects_another_wallet() {
    let mut f = Fixture::new();
    f.create();
    assert_eq!(
        response(
            &f.api,
            &mut f.store,
            &request("GET", "/v1/profile", None, None, "")
        )
        .0,
        401
    );
    let other = Keypair::new();
    let token = login(&f.api, &mut f.store, &other);
    assert_eq!(
        response(
            &f.api,
            &mut f.store,
            &request("GET", "/v1/profile", None, Some(&token), "")
        )
        .0,
        404
    );
    let foreign = format!("/v1/profile?wallet={}", f.wallet.pubkey());
    assert_ne!(
        response(
            &f.api,
            &mut f.store,
            &request("GET", &foreign, None, Some(&token), "")
        )
        .0,
        200
    );
    let (status, head, value) = response(
        &f.api,
        &mut f.store,
        &request(
            "GET",
            "/v1/profile",
            None,
            Some(&f.token),
            &format!("Origin: {ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n"),
        ),
    );
    assert_eq!(status, 200, "{value}");
    assert!(head.contains(&format!("Access-Control-Allow-Origin: {ORIGIN}")));
    assert_eq!(value["wallet"], f.wallet.pubkey().to_string());
}

fn pin_wallet_financial_root(f: &mut Fixture) -> String {
    let path = format!(
        "/v1/wallet-analytics/{}?view=summary&period=all-time",
        f.wallet.pubkey()
    );
    let (status, _, value) = response(&f.api, &mut f.store, &request("GET", &path, None, None, ""));
    assert_eq!(status, 200, "{value}");
    value["snapshot_id"].as_str().unwrap().to_owned()
}

fn selected_share_path(f: &Fixture, financial_id: &str) -> String {
    format!(
        "/v1/share/{}?market_id={}&period=all-time&financial_snapshot={financial_id}",
        f.wallet.pubkey(),
        "11".repeat(32)
    )
}

#[test]
fn initial_share_rejects_root_after_genesis_or_program_replacement() {
    for changed_genesis in [true, false] {
        let mut f = Fixture::new();
        let wallet = f.wallet.pubkey().to_bytes();
        f.api
            .replace_financial_model(model_with_binding(
                wallet,
                false,
                42,
                Some([7; 32]),
                Some(market_client::ID.to_bytes()),
            ))
            .unwrap();
        let financial_id = pin_wallet_financial_root(&mut f);
        let path = selected_share_path(&f, &financial_id);
        let (genesis, program) = if changed_genesis {
            (Some([8; 32]), Some(market_client::ID.to_bytes()))
        } else {
            (Some([7; 32]), Some([8; 32]))
        };
        f.api
            .replace_financial_model(model_with_binding(wallet, false, 43, genesis, program))
            .unwrap();
        let (status, _, value) =
            response(&f.api, &mut f.store, &request("GET", &path, None, None, ""));
        assert_eq!(status, 400, "{value}");
        assert!(value.get("metadata").is_none());
    }
}

#[test]
fn cached_share_rechecks_original_root_after_genesis_or_program_replacement() {
    for changed_genesis in [true, false] {
        let mut f = Fixture::new();
        let wallet = f.wallet.pubkey().to_bytes();
        f.api
            .replace_financial_model(model_with_binding(
                wallet,
                false,
                42,
                Some([7; 32]),
                Some(market_client::ID.to_bytes()),
            ))
            .unwrap();
        let (status, value) = f.share("");
        assert_eq!(status, 200, "{value}");
        let id = value["metadata"]["snapshot_id"].as_str().unwrap();
        let financial_id = value["metadata"]["financial_snapshot_id"].as_str().unwrap();
        let (genesis, program) = if changed_genesis {
            (Some([8; 32]), Some(market_client::ID.to_bytes()))
        } else {
            (Some([7; 32]), Some([8; 32]))
        };
        f.api
            .replace_financial_model(model_with_binding(wallet, false, 43, genesis, program))
            .unwrap();
        for suffix in [
            format!("&snapshot_id={id}"),
            format!("&snapshot_id={id}&financial_snapshot={financial_id}"),
        ] {
            let (status, value) = f.share(&suffix);
            assert_eq!(status, 400, "{value}");
            assert!(value.get("metadata").is_none());
        }
    }
}

#[test]
fn share_same_binding_refresh_keeps_retained_money_as_of_and_ttl() {
    let mut f = Fixture::new();
    let wallet = f.wallet.pubkey().to_bytes();
    f.api
        .replace_financial_model(model_with_binding(
            wallet,
            false,
            42,
            Some([7; 32]),
            Some(market_client::ID.to_bytes()),
        ))
        .unwrap();
    let (status, old) = f.share("");
    assert_eq!(status, 200, "{old}");
    let id = old["metadata"]["snapshot_id"].as_str().unwrap();
    let financial_id = old["metadata"]["financial_snapshot_id"].as_str().unwrap();
    f.api
        .replace_financial_model(model_with_binding(
            wallet,
            true,
            43,
            Some([7; 32]),
            Some(market_client::ID.to_bytes()),
        ))
        .unwrap();
    for suffix in [
        format!("&snapshot_id={id}"),
        format!("&snapshot_id={id}&financial_snapshot={financial_id}"),
    ] {
        let (status, current) = f.share(&suffix);
        assert_eq!(status, 200, "{current}");
        assert_eq!(current["metadata"], old["metadata"]);
        assert_eq!(current["html"], old["html"]);
    }
    let path = selected_share_path(&f, financial_id);
    let (status, _, initial) =
        response(&f.api, &mut f.store, &request("GET", &path, None, None, ""));
    assert_eq!(status, 200, "{initial}");
    assert_eq!(initial["metadata"]["as_of"], "42");
    assert_eq!(initial["metadata"]["financial_snapshot_id"], financial_id);
    assert_eq!(
        initial["metadata"]["expires_at"],
        old["metadata"]["expires_at"]
    );
    assert_eq!(initial["metadata"]["position"], old["metadata"]["position"]);
}

#[test]
fn public_chain_does_not_require_social_profile() {
    let mut fixture = Fixture::new();
    let wallet = fixture.wallet.pubkey();
    fixture
        .api
        .replace_financial_model(model_with_binding(
            wallet.to_bytes(),
            false,
            42,
            Some([7; 32]),
            Some(market_client::ID.to_bytes()),
        ))
        .unwrap();
    assert!(fixture
        .store
        .social_profile(wallet.to_bytes())
        .unwrap()
        .is_none());
    assert_eq!(fixture.public().0, 404);
    let paths = [
        format!("/v1/wallets/{wallet}/portfolio?period=all-time"),
        "/v1/history?period=all-time".to_owned(),
        format!("/v1/wallet-analytics/{wallet}?view=summary&period=all-time"),
    ];
    let mut before = Vec::new();
    for path in &paths {
        // No bearer token: chain reads do not inherit private profile auth.
        let (status, _, value) = response(
            &fixture.api,
            &mut fixture.store,
            &request("GET", path, None, None, ""),
        );
        assert_eq!(
            status, 200,
            "public chain read without metadata: {path}: {value}"
        );
        assert_eq!(value["as_of"], "42");
        assert_eq!(value["commitment"], "finalized");
        assert_eq!(value["rows"].as_array().unwrap().len(), 1);
        assert_eq!(value["rows"][0]["wallet"], wallet.to_string());
        let gross = if path.contains("wallet-analytics") {
            "gross_micro"
        } else {
            "gross"
        };
        assert_eq!(value["rows"][0][gross], "9007199254740993");
        assert_eq!(value["rows"][0]["availability"], "available");
        before.push((
            value["rows"].clone(),
            value["as_of"].clone(),
            value["as_of_unix"].clone(),
            value["coverage"].clone(),
        ));
    }
    assert!(fixture
        .store
        .social_profile(wallet.to_bytes())
        .unwrap()
        .is_none());
    fixture.create();
    assert_eq!(fixture.consent(0, false, false).0, 200);
    for (path, expected) in paths.iter().zip(before) {
        let (status, _, value) = response(
            &fixture.api,
            &mut fixture.store,
            &request("GET", path, None, None, ""),
        );
        assert_eq!(status, 200, "{path}: {value}");
        assert_eq!(
            (
                value["rows"].clone(),
                value["as_of"].clone(),
                value["as_of_unix"].clone(),
                value["coverage"].clone()
            ),
            expected
        );
    }
}

#[test]
fn cors_get_with_authorization_only_on_profile_and_preparation_reads() {
    let mut f = Fixture::new();
    f.create();
    f.api
        .replace_financial_model(model_with_binding(
            f.wallet.pubkey().to_bytes(),
            false,
            42,
            Some([7; 32]),
            Some(market_client::ID.to_bytes()),
        ))
        .unwrap();
    let before = f
        .store
        .social_profile(f.wallet.pubkey().to_bytes())
        .unwrap();
    let preparation = format!(
        "/v1/demo/runs/1/markets/{}/user-preparation/buy/{}",
        "11".repeat(32),
        f.wallet.pubkey()
    );
    for (path, methods, get_status) in [
        ("/v1/profile", "GET, POST", 200),
        (preparation.as_str(), "GET", 503),
    ] {
        let (status, head, _) = response(&f.api, &mut f.store, &request("OPTIONS", path, None, None,
            &format!("Origin: {ORIGIN}\r\nAccess-Control-Request-Method: GET\r\nAccess-Control-Request-Headers: authorization\r\n")));
        assert_eq!(status, 204, "{path}: {head}");
        assert!(head.contains(&format!("Access-Control-Allow-Methods: {methods}\r\n")));
        assert!(head
            .lines()
            .any(|line| line == "Access-Control-Allow-Headers: authorization"));
        let (status, head, _) = response(
            &f.api,
            &mut f.store,
            &request(
                "GET",
                path,
                None,
                Some(&f.token),
                &format!("Origin: {ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n"),
            ),
        );
        assert_eq!(status, get_status, "{path}");
        assert!(head.contains(&format!("Access-Control-Allow-Origin: {ORIGIN}\r\n")));
        for (method, headers) in [
            ("PUT", "authorization"),
            ("GET", "content-type"),
            ("GET", "authorization,content-type"),
            ("GET", "authorization,x-wallet"),
        ] {
            let (status, head, _) = response(&f.api, &mut f.store, &request("OPTIONS", path, None, None,
                &format!("Origin: {ORIGIN}\r\nAccess-Control-Request-Method: {method}\r\nAccess-Control-Request-Headers: {headers}\r\n")));
            assert_ne!(status, 204, "{path} {method} {headers}");
            assert!(!head.contains("Access-Control-Allow-Origin:"));
        }
    }
    assert_eq!(
        response(
            &f.api,
            &mut f.store,
            &request("GET", "/v1/profile", None, None, "")
        )
        .0,
        401
    );
    for path in [
        format!("/v1/profiles/{}", f.wallet.pubkey()),
        format!("/v1/market-analytics/{}?view=positions", "11".repeat(32)),
        format!("/v2/market-analytics/{}?view=positions", "11".repeat(32)),
        format!(
            "/v1/wallet-analytics/{}?view=positions&period=all-time",
            f.wallet.pubkey()
        ),
        format!(
            "/v2/wallet-analytics/{}?view=positions&period=all-time",
            f.wallet.pubkey()
        ),
        "/v1/unknown".into(),
    ] {
        let browser = format!("Origin: {ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n");
        let (public_status, _, _) = response(
            &f.api,
            &mut f.store,
            &request("GET", &path, None, None, &browser),
        );
        assert_eq!(
            public_status,
            if path == "/v1/unknown" { 400 } else { 200 },
            "{path}"
        );
        let (status, head, _) = response(
            &f.api,
            &mut f.store,
            &request("GET", &path, None, Some(&f.token), &browser),
        );
        assert_eq!(status, 400, "{path}");
        assert!(!head.contains("Access-Control-Allow-Origin:"));
    }
    for extra in [
        "Origin: http://127.0.0.1:4174\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n",
        "Origin: http://127.0.0.1:4173\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\nX-Wallet: foreign\r\n",
    ] {
        let (status, head, _) = response(
            &f.api,
            &mut f.store,
            &request("GET", "/v1/profile", None, Some(&f.token), extra),
        );
        assert_eq!(status, 400);
        assert!(!head.contains("Access-Control-Allow-Origin:"));
    }
    let foreign_host = request("GET", "/v1/profile", None, Some(&f.token), "")
        .into_iter()
        .collect::<Vec<_>>();
    let foreign_host = String::from_utf8(foreign_host)
        .unwrap()
        .replace("Host: 127.0.0.1\r\n", "Host: example.invalid\r\n");
    assert_eq!(
        response(&f.api, &mut f.store, foreign_host.as_bytes()).0,
        400
    );
    assert_eq!(
        f.store
            .social_profile(f.wallet.pubkey().to_bytes())
            .unwrap(),
        before
    );
    assert_eq!(f.call("GET", "/v1/profile", None).0, 200);
}
