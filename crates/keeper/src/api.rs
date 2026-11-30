//! Immutable projection cache and bounded read/wallet-auth transport.
//! The caller supplies finalized observations; public projection never accesses
//! RPC, raw provider rows or signing material. Auth uses the existing Store owner.

use crate::indexer::read_api::{
    AnalyticsProtocol, AnalyticsQuery, AnalyticsRoot, AnalyticsView, FinancialReadModel,
    LeaderboardMetric, MarketResultMetric, ReadKind, ReadPeriod, ReadQuery, ReadSnapshotCache,
};
use crate::social::{
    profile::{
        Profile, ProfileConsent, PublicProfile, XEvidenceClass, XLinkObservation,
        XObservationMethod,
    },
    share::{ShareSelection, ShareSnapshot},
    x_link::{Callback, OAuthConfig, OsRandomSource, XLinkError, XLinkProtocol},
    x_provider::XProvider,
};
use crate::{
    auth::{AuthError, Resource, ServerAuthPolicy, VerifyProof},
    store::{
        ApprovedImmutableReadView, DemoAdvanceRequest, DemoControlError, DemoLifecyclePreparation,
        DemoLifecyclePrepareRequest, DemoLifecycleTracking, DemoRunOutcome, DemoRunSnapshot,
        DemoStartRequest, SignedSubmission, Store, TransportState,
    },
};
use crate::{
    planner::{
        command_id, decode_command, encode_snapshot, ChainSnapshotV1, CommandActionV1, CommandV1,
        MarketIdentityV1, MarketStatusV1, ObservedMarketV1, PlannerPolicy,
    },
    reducer::{encode_state, DesiredSourceV1, PendingOutcomeV1},
};
use crate::{
    public_replay::{Catalog, Manifest},
    reconcile::{
        AdmittedDemoContext, AdmittedDemoSnapshot, DemoProfile, DemoTransportMode, DevnetProfile,
        ExpectedRoles, ReconcileRequest,
    },
    sender::{AccountEvidence, Sender, SenderError, SenderRpc},
};
use anchor_lang::prelude::Pubkey;
use base64::{engine::general_purpose::STANDARD, Engine};
use market_client::templates::FullTermsV1;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const MAX_HEADER_BYTES: usize = 8192;
pub const MAX_AUTH_HEADER_BYTES: usize = 16_384;
pub const MAX_AUTH_BODY_BYTES: usize = 16_384;
const MAX_CACHE_BYTES: usize = 1_048_576;
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_SHARE_ENTRIES: usize = 64;
const MAX_SHARE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug)]
pub enum ApiError {
    Projection,
    Snapshot,
    Binding,
    Coverage,
    FinancialIntegrity,
    Bounds,
    Address,
    Io(io::Error),
}
#[cfg(test)]
mod financial_tests {
    use super::*;
    use crate::indexer::{
        accounting::{AccountingProjection, Availability},
        read_api::FinancialReadModel,
    };
    use std::collections::BTreeMap;

    #[test]
    fn v1_v2_cursors_and_snapshots_are_not_interchangeable() {
        let api = api();
        let wallet = bs58::encode([7; 32]).into_string();
        let query = format!("wallet-analytics/{wallet}?view=summary&period=all-time");
        let (h1, v1) = get(&api, &format!("/v1/{query}"));
        assert!(h1.starts_with("HTTP/1.1 200"));
        let (h2, v2) = get(&api, &format!("/v2/{query}"));
        assert!(h2.starts_with("HTTP/1.1 200"), "v2 root missing: {h2}");
        assert_eq!(v1["schema_version"], 1);
        assert_eq!(v2["schema_version"], 2);
        assert_eq!(v2["model_version"], 2);
        assert_ne!(v1["snapshot_id"], v2["snapshot_id"]);
        for (version, foreign) in [(1, &v2), (2, &v1)] {
            let (headers, _) = get(
                &api,
                &format!(
                    "/v{version}/{query}&snapshot={}",
                    foreign["snapshot_id"].as_str().unwrap()
                ),
            );
            assert!(headers.starts_with("HTTP/1.1 400"));
        }
        let (headers, same) = get(
            &api,
            &format!(
                "/v2/{query}&snapshot={}",
                v2["snapshot_id"].as_str().unwrap()
            ),
        );
        assert!(headers.starts_with("HTTP/1.1 200"));
        assert_eq!(same["snapshot_id"], v2["snapshot_id"]);
        assert_eq!(same["expires_at"], v2["expires_at"]);
    }

    #[test]
    fn integrity_problem_never_becomes_empty_success() {
        let mut api = api();
        let wallet = bs58::encode([7; 32]).into_string();
        let path = format!("/v2/wallet-analytics/{wallet}?view=activity&period=all-time");
        assert!(get(&api, &path).0.starts_with("HTTP/1.1 200"));
        api.clear_integrity_financial_model();
        for _ in 0..2 {
            let (headers, body) = get(&api, &path);
            assert!(headers.starts_with("HTTP/1.1 503"));
            assert!(headers.contains("Content-Type: application/problem+json"));
            assert_eq!(
                body,
                json!({"type":"about:blank","title":"Service Unavailable","status":503,"code":"integrity_incident"})
            );
            assert!(body.get("rows").is_none());
            let owned = String::from_utf8(api.unavailable_read_wire(false, &path)).unwrap();
            let owned: Value =
                serde_json::from_str(owned.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(owned, body);
            if std::env::var_os("FP029_EXPORT_OUTCOME_WIRE").as_deref()
                == Some(std::ffi::OsStr::new("1"))
            {
                let request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
                let response = String::from_utf8(api.response(request.as_bytes())).unwrap();
                let (_, exact_body) = response.split_once("\r\n\r\n").unwrap();
                let directory = std::env::current_dir()
                    .unwrap()
                    .join(".local/fp029/b2/wire");
                std::fs::create_dir_all(&directory).unwrap();
                let destination = directory.join("integrity503.json");
                let bytes = serde_json::to_vec(&json!({
                    "evidence_class":"simulated","status":503,
                    "content_type":"application/problem+json","body":exact_body
                }))
                .unwrap();
                if destination.exists() {
                    assert_eq!(std::fs::read(destination).unwrap(), bytes);
                } else {
                    use std::io::Write;
                    std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(destination)
                        .unwrap()
                        .write_all(&bytes)
                        .unwrap();
                }
            }

            // Actual owned response wrappers perform this cleanup when no view
            // survives. It must not erase an already established typed cause.
            api.withdraw_public_read_view_in(true);
        }
        api.clear_financial_model();
        assert_eq!(get(&api, &path).1["code"], "integrity_incident");
        let mut unrelated = self::api();
        unrelated.clear_financial_model();
        assert_eq!(get(&unrelated, &path).1["code"], "unavailable");
    }

    #[test]
    fn owned_refresh_moves_data_without_restoring_a_current_witness() {
        let mut api = api();
        let wallet = bs58::encode([7; 32]).into_string();
        let path = format!("/v2/wallet-analytics/{wallet}?view=summary&period=all-time");
        let (_, first) = get(&api, &path);
        let retained = api.begin_owned_read_refresh().unwrap();
        let pinned = format!("{path}&snapshot={}", first["snapshot_id"].as_str().unwrap());
        // Repeated pending history ticks keep both public/current and the old
        // pinned snapshot withdrawn while the data-only refresh is retained.
        for _ in 0..2 {
            assert!(get(&api, &path).0.starts_with("HTTP/1.1 503"));
            assert!(get(&api, &pinned).0.starts_with("HTTP/1.1 503"));
        }
        // Data-only unit: this never fabricates or installs a native FULL view.
        let (financial, shares) = retained.into_rebound_financial_data(model(999));
        api.financial = Mutex::new(financial);
        api.shares = Mutex::new(shares);
        assert!(api.owned_public_read_view.is_none());
        let (headers, again) = get(&api, &pinned);
        assert!(headers.starts_with("HTTP/1.1 200"));
        assert_eq!(again["snapshot_id"], first["snapshot_id"]);
        assert_eq!(again["expires_at"], first["expires_at"]);
        assert_eq!(again["as_of"], first["as_of"]);
        assert_eq!(get(&api, &path).1["as_of"], "999");
        let retained = api.begin_owned_read_refresh().unwrap();
        drop(retained);
        assert!(get(&api, &pinned).0.starts_with("HTTP/1.1 503"));
        assert!(api.financial.lock().unwrap().current.is_none());
    }
    #[test]
    fn owned_refresh_refuses_poison_and_never_rebinds_foreign_cache() {
        for poison_financial in [false, true] {
            let mut api = api();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if poison_financial {
                    let _lock = api.financial.lock().unwrap();
                    panic!("synthetic financial poison");
                } else {
                    let _lock = api.shares.lock().unwrap();
                    panic!("synthetic share poison");
                }
            }));
            assert!(result.is_err());
            assert!(matches!(
                api.begin_owned_read_refresh(),
                Err(ApiError::Projection)
            ));
            assert!(api.financial.lock().unwrap().current.is_none());
            assert!(api.shares.lock().unwrap().is_empty());
            assert!(api.owned_public_read_view.is_none() && api.public_read_view.is_none());
        }
        let mut api = api();
        let wallet = bs58::encode([7; 32]).into_string();
        let path = format!("/v2/wallet-analytics/{wallet}?view=summary&period=all-time");
        let (_, first) = get(&api, &path);
        let retained = api.begin_owned_read_refresh().unwrap();
        let mut projection = AccountingProjection {
            as_of: 999,
            availability: Availability::Available,
            markets: BTreeMap::new(),
            positions: BTreeMap::new(),
            referrers: BTreeMap::new(),
            subjects: BTreeMap::new(),
            missing_prefix: BTreeMap::new(),
            analytics: Default::default(),
        };
        projection.analytics.genesis = Some([99; 32]);
        projection.analytics.program = Some(market_client::ID.to_bytes());
        let current = FinancialReadModel::from_projection(projection, 1_800_000_000).unwrap();
        let (financial, shares) = retained.into_rebound_financial_data(current);
        assert!(shares.is_empty());
        api.financial = Mutex::new(financial);
        assert!(get(
            &api,
            &format!("{path}&snapshot={}", first["snapshot_id"].as_str().unwrap())
        )
        .0
        .starts_with("HTTP/1.1 400"));
    }

    fn model(as_of: u64) -> FinancialReadModel {
        FinancialReadModel::from_projection(
            AccountingProjection {
                as_of,
                availability: Availability::Available,
                markets: BTreeMap::new(),
                positions: BTreeMap::new(),
                referrers: BTreeMap::new(),
                subjects: BTreeMap::new(),
                missing_prefix: BTreeMap::new(),
                analytics: Default::default(),
            },
            1_800_000_000,
        )
        .unwrap()
    }
    fn api() -> LocalApi {
        LocalApi::bind(
            "127.0.0.1:0",
            ProjectionCache {
                markets: b"{}".to_vec(),
                health: b"{}".to_vec(),
            },
        )
        .unwrap()
        .with_financial_model(model(u64::MAX))
    }
    fn get(api: &LocalApi, target: &str) -> (String, Value) {
        let request = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        let response = String::from_utf8(api.response(request.as_bytes())).unwrap();
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        (headers.to_owned(), serde_json::from_str(body).unwrap())
    }

    #[test]
    fn financial_http_uses_committed_model_and_explicit_periods() {
        let api = api();
        for path in [
            "/v1/history",
            "/v1/history?period=all-time",
            "/v1/history?period=match&source_id=7&fixture_id=18446744073709551615",
            "/v1/leaderboard?metric=roi&limit=100",
        ] {
            let (headers, body) = get(&api, path);
            assert!(headers.starts_with("HTTP/1.1 200"), "{path}: {headers}");
            assert_eq!(body["as_of"], u64::MAX.to_string());
            assert_eq!(body["commitment"], "finalized");
            assert!(body["rows"].as_array().unwrap().is_empty());
        }
        let wallet = bs58::encode([2; 32]).into_string();
        assert!(get(&api, &format!("/v1/wallets/{wallet}/portfolio"))
            .0
            .starts_with("HTTP/1.1 200"));
    }

    #[test]
    fn financial_http_rejects_unbounded_ambiguous_or_malformed_queries() {
        let api = api();
        for path in [
            "/v1/history?limit=0",
            "/v1/history?limit=101",
            "/v1/history?limit=01",
            "/v1/history?limit=2&limit=3",
            "/v1/history?period=unknown",
            "/v1/history?period=match",
            "/v1/history?period=7d&source_id=1",
            "/v1/history?wallet=bad",
            "/v1/leaderboard?metric=unknown",
            "/v1/history?cursor=bad%20cursor",
            "/v1/history?unknown=1",
            "/v1/wallets/invalid/portfolio",
            "/v1/history?period=match&source_id=256&fixture_id=1",
            "/v1/history?period=match&source_id=1&fixture_id=18446744073709551616",
        ] {
            let (headers, body) = get(&api, path);
            assert!(headers.starts_with("HTTP/1.1 400"), "{path}: {headers}");
            assert!(headers.contains("Content-Type: application/problem+json"));
            assert_eq!(body["type"], "about:blank");
            assert_eq!(body["status"], 400);
            assert!(body.get("raw_request").is_none());
        }
    }

    #[test]
    fn financial_http_refreshes_after_commit_without_rpc_on_read_path() {
        let mut api = api();
        assert_eq!(get(&api, "/v1/history").1["as_of"], u64::MAX.to_string());
        api.replace_financial_model(model(999)).unwrap();
        assert_eq!(get(&api, "/v1/history").1["as_of"], "999");
        // The HTTP owner is still the same listener and bounded parser.
        assert!(!api
            .response(b"GET /v1/history HTTP/1.1\r\nHost: evil.test\r\n\r\n")
            .starts_with(b"HTTP/1.1 200"));
    }

    #[test]
    fn nonblocking_api_poll_leaves_time_for_the_index_loop() {
        let api = api();
        let start = Instant::now();
        assert!(!api.serve_ready().unwrap());
        assert!(start.elapsed() < Duration::from_millis(100));
    }

    #[test]
    fn analytics_http_closed_context_and_default_selection() {
        let market = "ab".repeat(32);
        let path = format!("/v1/market-analytics/{market}?view=holders");
        let (query, snapshot, cursor) = analytics_query(&path).unwrap();
        assert_eq!(query.view, AnalyticsView::Holders);
        assert_eq!(query.outcome, Some(0));
        assert_eq!(query.limit, 50);
        assert!(snapshot.is_none() && cursor.is_none());
        let wallet = bs58::encode([2; 32]).into_string();
        for suffix in [
            "view=positions&period=7d",
            "view=activity&period=7d",
            "view=summary&period=match",
            "view=summary&outcome=0",
            "view=summary&limit=01",
            "view=summary&limit=101",
            "view=summary&view=history",
            "view=summary&unknown=1",
        ] {
            assert!(analytics_query(&format!("/v1/wallet-analytics/{wallet}?{suffix}")).is_err());
        }
        for suffix in [
            "view=history&period=7d",
            "view=activity&outcome=0",
            "view=positions&metric=profit",
            "view=results&metric=roi",
            "view=holders&outcome=8",
            "view=holders&cursor=bad%20cursor",
            "view=history&source_id=1",
            "view=history&snapshot=BAD",
        ] {
            assert!(analytics_query(&format!("/v1/market-analytics/{market}?{suffix}")).is_err());
        }
        assert!(is_financial_path(&format!(
            "/v1/market-analytics/{market}?view=history"
        )));
        assert!(is_financial_path(&format!(
            "/v1/wallet-analytics/{wallet}?view=summary"
        )));
    }
}
impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "local projection transport refused: {error}"),
            error => write!(f, "local projection refused: {error:?}"),
        }
    }
}
impl std::error::Error for ApiError {}

#[derive(Debug, Clone, Copy)]
pub struct CacheContext {
    pub genesis: [u8; 32],
    pub program: [u8; 32],
    pub slot_floor: u64,
    /// None means unknown; zero must be explicitly supplied by the caller.
    pub source_age_ms: Option<u64>,
    /// The caller marks either stale source history or stale chain observations.
    pub stale: bool,
}

fn match_context_json(source: &DesiredSourceV1) -> Value {
    let period = if source.ends.contains_key(&2) {
        Some("full_time")
    } else if source.phase == 2 {
        Some("second_half")
    } else if source.ends.contains_key(&1) {
        Some("half_time")
    } else if source.phase == 1 {
        Some("first_half")
    } else if source.started {
        None
    } else {
        Some("pre_match")
    };
    let mut goals: Vec<_> = source.goals.values().collect();
    goals.sort_by_key(|goal| goal.first_seq);
    let timeline: Vec<_> = goals
        .into_iter()
        .map(|goal| {
            json!({
                "side":goal.side,
                "period":goal.period,
                "clock_ms":goal.corrected_clock.to_string(),
                "confirmed":goal.confirmed,
                "valid":goal.valid,
            })
        })
        .collect();
    json!({
        "period":period,
        "clock_ms":source.current_clock.map(|clock| clock.to_string()),
        "score":source.corrected_score(),
        "timeline":timeline,
        "var_active":source.vars.values().any(|active| *active),
        "healthy":source.healthy(),
    })
}

#[derive(Debug, Clone)]
pub struct ProjectionCache {
    markets: Vec<u8>,
    health: Vec<u8>,
}
impl ProjectionCache {
    #[cfg(test)]
    pub(crate) fn empty_for_test() -> Self {
        Self {
            markets: b"[]".to_vec(),
            health: b"{}".to_vec(),
        }
    }
    pub fn new(
        source: &DesiredSourceV1,
        chain: Option<&ChainSnapshotV1>,
        context: CacheContext,
    ) -> Result<Self, ApiError> {
        // Reuse the owners' validation rather than exposing their raw codecs.
        if encode_state(source)
            .map_err(|_| ApiError::Projection)?
            .len()
            > MAX_CACHE_BYTES
        {
            return Err(ApiError::Bounds);
        }
        if context.program != market_client::ID.to_bytes() {
            return Err(ApiError::Binding);
        }
        if let Some(snapshot) = chain {
            encode_snapshot(snapshot).map_err(|_| ApiError::Snapshot)?;
            if snapshot.genesis != context.genesis
                || snapshot.program != context.program
                || snapshot.source != source.config.source
                || snapshot.fixture != source.config.fixture
                || snapshot.context_slot < context.slot_floor
            {
                return Err(ApiError::Binding);
            }
            if snapshot.facts.len() != source.markets.len() {
                return Err(ApiError::Coverage);
            }
        }
        let healthy = source.healthy();
        let freshness = if context.stale {
            "stale"
        } else if context.source_age_ms.is_none() {
            "unknown"
        } else {
            "fresh"
        };
        let mut markets = Vec::with_capacity(source.markets.len());
        for desired in &source.markets {
            let terms =
                FullTermsV1::decode(&desired.original_terms).map_err(|_| ApiError::Projection)?;
            let identity =
                MarketIdentityV1::from_terms(&terms).map_err(|_| ApiError::Projection)?;
            let observed = if let Some(snapshot) = chain {
                let fact = snapshot
                    .facts
                    .iter()
                    .find(|fact| fact.identity.market_id == desired.market_id)
                    .ok_or(ApiError::Coverage)?;
                if fact.identity != identity {
                    return Err(ApiError::Binding);
                }
                let market_pda = anchor_lang::prelude::Pubkey::find_program_address(
                    &[b"market", &identity.market_id],
                    &market_client::ID,
                )
                .0
                .to_bytes();
                match &fact.market {
                    None if fact.active_slot.is_none() => Value::Null,
                    Some(market)
                        if matches!(
                            market.status,
                            MarketStatusV1::Resolved | MarketStatusV1::Void
                        ) && fact.active_slot.is_none() =>
                    {
                        observed_json(market)
                    }
                    Some(market)
                        if matches!(
                            market.status,
                            MarketStatusV1::Open | MarketStatusV1::Paused
                        ) && fact.active_slot == Some(market_pda) =>
                    {
                        observed_json(market)
                    }
                    _ => return Err(ApiError::Snapshot),
                }
            } else {
                Value::Null
            };
            let desired_status = if !healthy {
                "paused"
            } else if matches!(desired.pending, PendingOutcomeV1::Unresolved) {
                "open"
            } else {
                "result_pending"
            };
            let pending = match desired.pending {
                PendingOutcomeV1::Unresolved => json!({"kind":"unresolved"}),
                PendingOutcomeV1::FalsePremise => json!({"kind":"false_premise"}),
                PendingOutcomeV1::Winner {
                    index,
                    reference_seq,
                } => json!({
                    "kind":"winner", "index":index, "reference_seq":reference_seq.to_string()
                }),
                PendingOutcomeV1::PendingEnd {
                    index,
                    reference_seq,
                } => json!({
                    "kind":"pending_end", "index":index, "reference_seq":reference_seq.to_string()
                }),
            };
            markets.push(json!({
                "market_id":hex(&identity.market_id),
                "question_key":hex(&identity.question_key),
                "terms_hash":hex(&identity.terms_hash),
                "original_terms":terms_json(&terms, &desired.original_terms),
                "desired_status":desired_status,
                "pending_outcome":pending,
                "observed":observed,
                "price_q64":Value::Null,
            }));
        }
        let health = json!({
            "schema_version":1,
            "read_only":true,
            "cache":true,
            "history_class":"local_archive",
            "source_id":source.config.source,
            "fixture_id":source.config.fixture.to_string(),
            "cursor":{"seq":source.cursor.to_string()},
            "source":{
                "reliability":source.reliability,
                "healthy":healthy,
                "error":source.fault.map(|_| "history_fault"),
            },
            "match":match_context_json(source),
            "source_age_ms":context.source_age_ms.map(|age| age.to_string()),
            "freshness":freshness,
            "chain_status":if chain.is_some() {"finalized_cache"} else {"unknown"},
            "context_slot":chain.map(|snapshot|snapshot.context_slot.to_string()),
            "finalized_current":chain.is_some() && freshness == "fresh" && healthy,
        });
        let mut projection = health.clone();
        projection
            .as_object_mut()
            .ok_or(ApiError::Projection)?
            .insert("markets".into(), Value::Array(markets));
        Ok(Self {
            markets: bounded_json(&projection)?,
            health: bounded_json(&health)?,
        })
    }

    pub fn markets_json(&self) -> &[u8] {
        &self.markets
    }

    pub fn health_json(&self) -> &[u8] {
        &self.health
    }
}

fn bounded_json(value: &Value) -> Result<Vec<u8>, ApiError> {
    let bytes = serde_json::to_vec(value).map_err(|_| ApiError::Projection)?;
    if bytes.len() > MAX_CACHE_BYTES {
        return Err(ApiError::Bounds);
    }
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    text
}

fn demo_intent_json(
    command: &CommandV1,
    id: &[u8; 32],
    operator: [u8; 32],
    roles: ExpectedRoles,
    config_seq: u64,
) -> Result<Value, u16> {
    let basis = &command.basis;
    let terms = FullTermsV1::decode(&command.original_terms).map_err(|_| 503u16)?;
    let identity = MarketIdentityV1::from_terms(&terms).map_err(|_| 503u16)?;
    let mut wallets = BTreeSet::from([Pubkey::from(operator).to_string()]);
    let action = match &command.action {
        CommandActionV1::CreateThenPause {
            admission_deadline_slot,
        } => {
            wallets.insert(Pubkey::from(roles.creator).to_string());
            wallets.insert(Pubkey::from(roles.pauser).to_string());
            json!({"kind":"create_then_pause","admission_deadline_slot":admission_deadline_slot.to_string()})
        }
        CommandActionV1::Pause => {
            wallets.insert(Pubkey::from(roles.pauser).to_string());
            json!({"kind":"pause"})
        }
        CommandActionV1::Fence => {
            wallets.insert(Pubkey::from(roles.pauser).to_string());
            json!({"kind":"fence"})
        }
        CommandActionV1::ExtendThenResume {
            admission_deadline_slot,
        } => {
            wallets.insert(Pubkey::from(roles.pauser).to_string());
            json!({"kind":"extend_then_resume","admission_deadline_slot":admission_deadline_slot.to_string()})
        }
        CommandActionV1::Resume => {
            wallets.insert(Pubkey::from(roles.pauser).to_string());
            json!({"kind":"resume"})
        }
        CommandActionV1::Resolve {
            index,
            resolution_ref,
        } => {
            wallets.insert(Pubkey::from(roles.resolver).to_string());
            json!({"kind":"resolve","index":index,"resolution_ref":hex(resolution_ref)})
        }
        CommandActionV1::Void {
            reason,
            resolution_ref,
        } => {
            wallets.insert(Pubkey::from(roles.resolver).to_string());
            json!({"kind":"void","reason":reason,"resolution_ref":hex(resolution_ref)})
        }
    };
    Ok(json!({
        "schema_version":1,"intent_id":hex(id),"market_id":hex(&identity.market_id),"question_key":hex(&identity.question_key),"terms_hash":hex(&identity.terms_hash),
        "original_terms":terms_json(&terms,&command.original_terms),"expected":command.expected.as_ref().map(observed_json),
        "basis":{"genesis":Pubkey::from(basis.genesis).to_string(),"program":Pubkey::from(basis.program).to_string(),"source_id":basis.source,"fixture_id":basis.fixture.to_string(),"seq":basis.seq.to_string(),"projection_digest":hex(&basis.projection_digest),"context_slot":basis.context_slot.to_string()},
        "action":action,"required_wallets":wallets.into_iter().collect::<Vec<_>>(),"admission_config_seq":config_seq.to_string(),
    }))
}

fn demo_preparation_json(preparation: &DemoLifecyclePreparation) -> Result<Value, u16> {
    let command = preparation.command();
    let context = preparation.public_context();
    let message = preparation.message().map_err(|_| 503u16)?;
    let budget = message.instructions.first().ok_or(503u16)?;
    if message
        .account_keys
        .get(usize::from(budget.program_id_index))
        .is_none_or(|program| program.to_string() != "ComputeBudget111111111111111111111111111111")
        || !budget.accounts.is_empty()
        || budget.data.len() != 5
        || budget.data[0] != 2
    {
        return Err(503);
    }
    let compute_unit_limit = u32::from_le_bytes(budget.data[1..].try_into().map_err(|_| 503u16)?);
    if compute_unit_limit == 0 {
        return Err(503);
    }
    let roles = ExpectedRoles {
        admin: context.admin,
        creator: context.creator,
        resolver: context.resolver,
        pauser: context.pauser,
        usdc_mint: context.usdc_mint,
        rent_refund_to: context.rent_refund_to,
    };
    Ok(json!({
        "schema_version":1,"packet_version":preparation.version(),"mode":preparation.transport_mode(),"endpoint":preparation.endpoint(),
        "run_id":preparation.run_id().to_string(),"intent_id":hex(&preparation.intent_id()),"preparation_id":hex(&preparation.id()),
        "fixture_id":preparation.fixture().to_string(),"source_digest":hex(&preparation.source_digest()),"profile_digest":hex(&preparation.profile_digest()),
        "genesis":Pubkey::from(command.basis.genesis).to_string(),"program":Pubkey::from(command.basis.program).to_string(),"operator_wallet":Pubkey::from(preparation.operator()).to_string(),
        "expected_cursor":preparation.expected_cursor().to_string(),
        "original_intent":demo_intent_json(command,&preparation.intent_id(),preparation.operator(),roles,preparation.config_seq())?,
        "admitted_context_slot":preparation.admission_context_slot().to_string(),"blockhash_context_slot":preparation.context_slot().to_string(),
        "config_seq":preparation.config_seq().to_string(),"blockhash":bs58::encode(preparation.blockhash()).into_string(),
        "last_valid_block_height":preparation.last_valid_block_height().to_string(),
        "compute_unit_limit":compute_unit_limit,"compute_unit_price_micro_lamports":context.compute_unit_price_micro_lamports.to_string(),
        "expected_message_sha256":hex(&preparation.message_digest()),
        "required_wallets":preparation.required_wallets().iter().map(|wallet|Pubkey::from(*wallet).to_string()).collect::<Vec<_>>(),
    }))
}
fn demo_run_json(run: &DemoRunOutcome, intents: Vec<Value>) -> Result<Vec<u8>, u16> {
    bounded_json(&json!({
            "schema_version":1,"label":"reconstruction","match_id":run.match_id,"run_id":run.run_id.to_string(),"fixture_id":run.fixture.to_string(),
            "source_digest":hex(&run.source_digest),"profile_digest":hex(&run.profile_digest),"genesis":Pubkey::from(run.genesis).to_string(),"program":Pubkey::from(run.program).to_string(),
            "operator_wallet":Pubkey::from(run.operator).to_string(),"consent_version":run.consent_version,"start_ms":run.start_ms.to_string(),"cursor":run.cursor.to_string(),
            "context_slot":run.context_slot.to_string(),"config_seq":run.config_seq.to_string(),"projection_digest":run.projection_digest.map(|digest|hex(&digest)),"intents":intents,
        })).map_err(|_| 503)
}

/// Crate-private serializers consume the census snapshots, never caller DTOs
/// as proof. The public view issuer is the only production caller.
pub(crate) fn planned_public_run_json(
    snapshot: &DemoRunSnapshot,
    roles: ExpectedRoles,
) -> Result<Vec<u8>, u16> {
    let run = snapshot.run();
    if snapshot.source_fault().is_some()
        || snapshot.fault_marker().is_some()
        || run.intent_ids.len() > 100
    {
        return Err(503);
    }
    let mut intents = Vec::new();
    for id in &run.intent_ids {
        let mut found = snapshot.intents().iter().filter(|intent| intent.id == *id);
        let intent = found.next().ok_or(503u16)?;
        if found.next().is_some()
            || intent.transport != TransportState::Planned
            || intent.attempted
            || intent.signed.is_some()
            || intent.finalized_accounts_satisfied
            || intent.observation_context_slot != 0
            || intent.failure.is_some()
        {
            return Err(503);
        }
        let command = decode_command(&intent.command).map_err(|_| 503u16)?;
        if command_id(&command).map_err(|_| 503u16)? != *id {
            return Err(503);
        }
        intents.push(demo_intent_json(
            &command,
            id,
            run.operator,
            roles,
            run.config_seq,
        )?);
    }
    demo_run_json(run, intents)
}

/// Keep the existing projection schema, with no current-chain/freshness claim.
pub(crate) fn restricted_planned_cache(
    cache: &ProjectionCache,
) -> Result<ProjectionCache, ApiError> {
    let mut health: Value =
        serde_json::from_slice(cache.health_json()).map_err(|_| ApiError::Projection)?;
    let mut markets: Value =
        serde_json::from_slice(cache.markets_json()).map_err(|_| ApiError::Projection)?;
    for document in [&mut health, &mut markets] {
        document["finalized_current"] = Value::Bool(false);
        document["chain_status"] = json!("unknown");
        document["freshness"] = json!("unknown");
        document["context_slot"] = Value::Null;
        document["source_age_ms"] = Value::Null;
    }
    Ok(ProjectionCache {
        health: bounded_json(&health)?,
        markets: bounded_json(&markets)?,
    })
}

/// Drop the TxLINE match context (optional in both schemas). FP-059: the
/// public edge shows it only after TxODDS permits a public display in writing.
fn without_match_context(cache: &ProjectionCache) -> Result<ProjectionCache, ApiError> {
    let mut health: Value =
        serde_json::from_slice(cache.health_json()).map_err(|_| ApiError::Projection)?;
    let mut markets: Value =
        serde_json::from_slice(cache.markets_json()).map_err(|_| ApiError::Projection)?;
    for document in [&mut health, &mut markets] {
        document
            .as_object_mut()
            .ok_or(ApiError::Projection)?
            .remove("match");
    }
    Ok(ProjectionCache {
        health: bounded_json(&health)?,
        markets: bounded_json(&markets)?,
    })
}

pub(crate) fn demo_tracking_json(tracking: &DemoLifecycleTracking) -> Result<Vec<u8>, u16> {
    let transport = match tracking.transport {
        TransportState::Planned => "Planned",
        TransportState::Signed => "Signed",
        TransportState::Unknown => "Unknown",
        TransportState::ObservedPending => "ObservedPending",
        TransportState::FinalizedSuccess => "FinalizedSuccess",
        TransportState::FinalizedError => "FinalizedError",
        TransportState::ExpiredUnresolved => "ExpiredUnresolved",
        TransportState::Conflict => "Conflict",
    };
    bounded_json(&json!({
        "schema_version":1,"label":"reconstruction","preparation":demo_preparation_json(&tracking.preparation)?,
        "signature":tracking.signature.map(|signature|bs58::encode(signature).into_string()),
        "wire_sha256":tracking.wire_digest.map(|digest|hex(&digest)),"transport":transport,"attempted":tracking.attempted,
        "accounts_satisfied":tracking.accounts_satisfied,"observation_context_slot":tracking.observation_context_slot.to_string(),
        "persisted_source_eligible":tracking.currently_eligible,
    })).map_err(|_|503)
}

fn terms_json(terms: &FullTermsV1, canonical: &[u8]) -> Value {
    json!({
        "schema_version":terms.schema_version,
        "rule_version":terms.rule_version,
        "local_finality_policy_version":terms.local_finality_policy_version,
        "source_id":terms.source_id,
        "fixture_id":terms.fixture_id.to_string(),
        "template_id":terms.template_id,
        "template_version":terms.template_version,
        "question":{
            "version":terms.question.version,
            "side":terms.question.side,
            "period":terms.question.period,
            "predicate":terms.question.predicate,
            "cutoff":terms.question.cutoff,
        },
        "k":terms.k,
        "outcome_order":terms.outcome_order,
        "birth_ref":hex(&terms.birth_ref),
        "opening_seq":terms.opening_seq.to_string(),
        "opening_clock_ms":terms.opening_clock.to_string(),
        "original_action_id":terms.original_action_id.to_string(),
        "observed_birth_score":terms.observed_birth_score,
        "canonical_hex":hex(canonical),
    })
}

fn observed_json(market: &ObservedMarketV1) -> Value {
    json!({
        "account_version":market.account_version,
        "status":market.status,
        "epoch":market.epoch.to_string(),
        "lifecycle_seq":market.lifecycle_seq.to_string(),
        "event_seq":market.event_seq.to_string(),
        "admission_deadline_slot":market.admission_deadline_slot.to_string(),
        "winning_outcome":market.winning_outcome,
        "void_reason":market.void_reason,
        "resolution_ref":hex(&market.resolution_ref),
        "winning_shares_q64":market.winning_shares.to_string(),
        "outcome_shares_q64":market.outcome_shares.iter().map(u128::to_string).collect::<Vec<_>>(),
        "paid_winnings_micro_usdc":market.paid_winnings.to_string(),
        "paid_cashback_micro_usdc":market.paid_cashback.to_string(),
        "paid_refunds_micro_usdc":market.paid_refunds.to_string(),
    })
}

// Only policy and a path (or caller-owned Store mode) live beyond one request.
struct WalletAuth {
    policy: ServerAuthPolicy,
    path: Option<PathBuf>,
    binding: ([u8; 32], [u8; 32]),
}

/// Native original capture versus legacy tracking-only DTO. No conversion from
/// a DTO to an original transport capability is provided.
pub enum DemoContextObservation {
    Original(crate::reconcile::OriginalDemoContext),
    Legacy(AdmittedDemoContext),
}
impl DemoContextObservation {
    pub fn context(&self) -> &AdmittedDemoContext {
        match self {
            Self::Original(original) => original.context(),
            Self::Legacy(context) => context,
        }
    }
}
/// An opaque original union or a legacy DTO. Persisted data cannot promote either.
pub enum DemoSnapshotObservation {
    Original(crate::reconcile::OriginalDemoSnapshot),
    Legacy(AdmittedDemoSnapshot),
}
impl DemoSnapshotObservation {
    pub fn snapshot(&self) -> &AdmittedDemoSnapshot {
        match self {
            Self::Original(original) => original.snapshot(),
            Self::Legacy(snapshot) => snapshot,
        }
    }
}
/// An owned original trio, or an explicit legacy DTO port. A persisted record
/// cannot construct these opaque native exchanges or promote a legacy source.
pub enum DemoPreparationObservation {
    Original {
        snapshot: crate::reconcile::OriginalDemoSnapshot,
        latest: crate::rpc::NativeOriginalLatestBlockhash,
        height: crate::rpc::NativeOriginalBlockHeight,
    },
    Legacy {
        snapshot: AdmittedDemoSnapshot,
        latest: crate::rpc::LatestBlockhash,
        height: u64,
    },
}

/// Server-owned observations; HTTP inputs cannot construct native admission.
/// Implementations perform bounded reads without a Store transaction or lease.
pub trait DemoObservationSource<P: DemoProfile = DevnetProfile>: Send + Sync {
    fn capture_preparation(
        &self,
        profile: &P,
        request: &ReconcileRequest,
    ) -> crate::reconcile::Result<DemoPreparationObservation> {
        let snapshot = self.finalized_snapshot(profile, request)?;
        let latest = self
            .latest_blockhash(profile, snapshot.context().context_slot())
            .map_err(|_| crate::reconcile::ReconcileError::Rpc)?;
        let height = self
            .sender_rpc(profile)?
            .block_height(latest.context_slot)
            .map_err(|_| crate::reconcile::ReconcileError::Rpc)?;
        Ok(DemoPreparationObservation::Legacy {
            snapshot,
            latest,
            height,
        })
    }

    fn capture_snapshot(
        &self,
        profile: &P,
        request: &ReconcileRequest,
    ) -> crate::reconcile::Result<DemoSnapshotObservation> {
        self.finalized_snapshot(profile, request)
            .map(DemoSnapshotObservation::Legacy)
    }
    fn capture_context(
        &self,
        profile: &P,
        minimum: u64,
    ) -> crate::reconcile::Result<DemoContextObservation> {
        self.current_context(profile, minimum)
            .map(DemoContextObservation::Legacy)
    }
    fn current_context(
        &self,
        profile: &P,
        minimum: u64,
    ) -> crate::reconcile::Result<AdmittedDemoContext>;
    fn finalized_snapshot(
        &self,
        profile: &P,
        request: &ReconcileRequest,
    ) -> crate::reconcile::Result<AdmittedDemoSnapshot>;
    fn latest_blockhash(
        &self,
        _profile: &P,
        _minimum: u64,
    ) -> Result<crate::rpc::LatestBlockhash, crate::rpc::RpcError> {
        Err(crate::rpc::RpcError::InvalidInput)
    }
    fn sender_rpc(&self, _profile: &P) -> crate::reconcile::Result<&dyn SenderRpc> {
        Err(crate::reconcile::ReconcileError::Rpc)
    }
    fn concrete_rpc(&self, _profile: &P) -> crate::reconcile::Result<&crate::rpc::RpcClient> {
        Err(crate::reconcile::ReconcileError::Rpc)
    }
}

// Type erasure captures one sealed profile with its typed native source. HTTP
// input cannot construct a profile or select another RPC owner after reload.
trait CapturedDemoSource: Send + Sync {
    fn capture_preparation(
        &self,
        request: &ReconcileRequest,
    ) -> crate::reconcile::Result<DemoPreparationObservation>;
    fn capture_snapshot(
        &self,
        request: &ReconcileRequest,
    ) -> crate::reconcile::Result<DemoSnapshotObservation>;
    fn capture_context(&self, minimum: u64) -> crate::reconcile::Result<DemoContextObservation>;
    fn current_context(&self, minimum: u64) -> crate::reconcile::Result<AdmittedDemoContext>;
    fn finalized_snapshot(
        &self,
        request: &ReconcileRequest,
    ) -> crate::reconcile::Result<AdmittedDemoSnapshot>;
    fn latest_blockhash(
        &self,
        minimum: u64,
    ) -> Result<crate::rpc::LatestBlockhash, crate::rpc::RpcError>;
    fn sender_rpc(&self) -> crate::reconcile::Result<&dyn SenderRpc>;
    fn concrete_rpc(&self) -> crate::reconcile::Result<&crate::rpc::RpcClient>;
}
struct CapturedSource<P: DemoProfile> {
    profile: Arc<P>,
    source: Arc<dyn DemoObservationSource<P>>,
}
impl<P: DemoProfile + Send + Sync> CapturedDemoSource for CapturedSource<P> {
    fn capture_preparation(
        &self,
        request: &ReconcileRequest,
    ) -> crate::reconcile::Result<DemoPreparationObservation> {
        self.source.capture_preparation(&self.profile, request)
    }

    fn capture_snapshot(
        &self,
        request: &ReconcileRequest,
    ) -> crate::reconcile::Result<DemoSnapshotObservation> {
        self.source.capture_snapshot(&self.profile, request)
    }
    fn capture_context(&self, minimum: u64) -> crate::reconcile::Result<DemoContextObservation> {
        self.source.capture_context(&self.profile, minimum)
    }
    fn current_context(&self, minimum: u64) -> crate::reconcile::Result<AdmittedDemoContext> {
        self.source.current_context(&self.profile, minimum)
    }
    fn finalized_snapshot(
        &self,
        request: &ReconcileRequest,
    ) -> crate::reconcile::Result<AdmittedDemoSnapshot> {
        self.source.finalized_snapshot(&self.profile, request)
    }
    fn latest_blockhash(
        &self,
        minimum: u64,
    ) -> Result<crate::rpc::LatestBlockhash, crate::rpc::RpcError> {
        self.source.latest_blockhash(&self.profile, minimum)
    }
    fn sender_rpc(&self) -> crate::reconcile::Result<&dyn SenderRpc> {
        self.source.sender_rpc(&self.profile)
    }
    fn concrete_rpc(&self) -> crate::reconcile::Result<&crate::rpc::RpcClient> {
        self.source.concrete_rpc(&self.profile)
    }
}

struct DemoSenderRpc<'a>(&'a dyn SenderRpc);
impl SenderRpc for DemoSenderRpc<'_> {
    fn native_terminal_observation(
        &self,
        read: crate::rpc::NativeTerminalRead<'_>,
    ) -> Result<crate::rpc::NativeTerminalPoll, crate::rpc::RpcError> {
        self.0.native_terminal_observation(read)
    }

    fn genesis_hash(&self) -> Result<[u8; 32], crate::rpc::RpcError> {
        self.0.genesis_hash()
    }
    fn block_height(&self, floor: u64) -> Result<u64, crate::rpc::RpcError> {
        self.0.block_height(floor)
    }
    fn slot(&self, floor: u64) -> Result<u64, crate::rpc::RpcError> {
        self.0.slot(floor)
    }
    fn signature_statuses(
        &self,
        signatures: &[[u8; 64]],
    ) -> Result<crate::rpc::SignatureSnapshot, crate::rpc::RpcError> {
        self.0.signature_statuses(signatures)
    }
    fn send_transaction(&self, wire: &[u8], floor: u64) -> Result<[u8; 64], crate::rpc::RpcError> {
        self.0.send_transaction(wire, floor)
    }
}

/// Existing RPC/reconciliation owners supply the native proof, never a flag.
pub struct RpcDemoObservationSource {
    rpc: crate::rpc::RpcClient,
    deploy_slot: u64,
}
impl RpcDemoObservationSource {
    pub fn new(rpc: crate::rpc::RpcClient, deploy_slot: u64) -> Self {
        Self { rpc, deploy_slot }
    }
}
impl<P: DemoProfile> DemoObservationSource<P> for RpcDemoObservationSource {
    fn concrete_rpc(&self, profile: &P) -> crate::reconcile::Result<&crate::rpc::RpcClient> {
        <Self as DemoObservationSource<P>>::sender_rpc(self, profile)?;
        Ok(&self.rpc)
    }
    fn capture_preparation(
        &self,
        profile: &P,
        request: &ReconcileRequest,
    ) -> crate::reconcile::Result<DemoPreparationObservation> {
        self.sender_rpc(profile)?;
        let snapshot = crate::reconcile::read_original_demo_snapshot(
            &self.rpc,
            profile,
            self.deploy_slot,
            request.persisted_floor.max(request.observed_floor),
            request,
        )?;
        let local = matches!(
            profile.mode(),
            crate::reconcile::DemoTransportMode::LocalRehearsal
        );
        let latest = if local {
            self.rpc
                .original_confirmed_user_latest(snapshot.snapshot().context().context_slot())
        } else {
            self.rpc
                .original_latest_blockhash(snapshot.snapshot().context().context_slot())
        }
        .map_err(|_| crate::reconcile::ReconcileError::Rpc)?;
        let height = if local {
            self.rpc
                .original_confirmed_user_height(latest.latest().context_slot)
        } else {
            self.rpc.original_block_height(latest.latest().context_slot)
        }
        .map_err(|_| crate::reconcile::ReconcileError::Rpc)?;
        Ok(DemoPreparationObservation::Original {
            snapshot,
            latest,
            height,
        })
    }

    fn capture_snapshot(
        &self,
        profile: &P,
        request: &ReconcileRequest,
    ) -> crate::reconcile::Result<DemoSnapshotObservation> {
        crate::reconcile::read_original_demo_snapshot(
            &self.rpc,
            profile,
            self.deploy_slot,
            request.persisted_floor.max(request.observed_floor),
            request,
        )
        .map(DemoSnapshotObservation::Original)
    }
    fn capture_context(
        &self,
        profile: &P,
        minimum: u64,
    ) -> crate::reconcile::Result<DemoContextObservation> {
        crate::reconcile::read_original_demo_context(&self.rpc, profile, self.deploy_slot, minimum)
            .map(DemoContextObservation::Original)
    }
    fn current_context(
        &self,
        profile: &P,
        minimum: u64,
    ) -> crate::reconcile::Result<AdmittedDemoContext> {
        crate::reconcile::read_demo_context(&self.rpc, profile, self.deploy_slot, minimum)
    }
    fn finalized_snapshot(
        &self,
        profile: &P,
        request: &ReconcileRequest,
    ) -> crate::reconcile::Result<AdmittedDemoSnapshot> {
        crate::reconcile::read_demo_snapshot(
            &self.rpc,
            profile,
            self.deploy_slot,
            request.persisted_floor.max(request.observed_floor),
            request,
        )
    }
    fn latest_blockhash(
        &self,
        profile: &P,
        minimum: u64,
    ) -> Result<crate::rpc::LatestBlockhash, crate::rpc::RpcError> {
        self.sender_rpc(profile)
            .map_err(|_| crate::rpc::RpcError::InvalidEndpoint)?;
        self.rpc.latest_blockhash(minimum)
    }
    fn sender_rpc(&self, profile: &P) -> crate::reconcile::Result<&dyn SenderRpc> {
        let transport = match profile.mode() {
            DemoTransportMode::Devnet => crate::rpc::RpcTransport::Devnet,
            DemoTransportMode::LocalRehearsal => crate::rpc::RpcTransport::Loopback,
        };
        if self.rpc.transport() != transport || self.rpc.endpoint() != profile.endpoint() {
            return Err(crate::reconcile::ReconcileError::Identity);
        }
        Ok(&self.rpc)
    }
}
struct DemoControl {
    catalog: Vec<u8>,
    manifests: BTreeMap<String, Manifest>,
    profile: Arc<dyn DemoProfile + Send + Sync>,
    source: Arc<dyn CapturedDemoSource>,
    planner: PlannerPolicy,
}

#[derive(Debug, Serialize)]
pub enum DemoSourceMode {
    #[serde(rename = "local-rehearsal")]
    LocalRehearsal,
    #[serde(rename = "devnet")]
    Devnet,
}
#[derive(Debug, Serialize)]
pub enum DemoSourceLabel {
    #[serde(rename = "reconstruction")]
    Reconstruction,
}
#[derive(Debug, Serialize)]
pub enum DemoSourceId {
    #[serde(rename = "7")]
    Reconstruction,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum DemoSourceMarketStatus {
    Open,
    Paused,
    Resolved,
    Void,
}
impl From<MarketStatusV1> for DemoSourceMarketStatus {
    fn from(status: MarketStatusV1) -> Self {
        match status {
            MarketStatusV1::Open => Self::Open,
            MarketStatusV1::Paused => Self::Paused,
            MarketStatusV1::Resolved => Self::Resolved,
            MarketStatusV1::Void => Self::Void,
        }
    }
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DemoSourcePlannerReason {
    Ready,
    AwaitingObservation,
    SourceUnhealthy,
    WrongPeriod,
    StaleTrigger,
    OutcomeBeforeCreate,
    AwaitingWitness,
    AwaitingFence,
    Terminal,
    Incident,
}
impl From<crate::planner::PlanReasonV1> for DemoSourcePlannerReason {
    fn from(reason: crate::planner::PlanReasonV1) -> Self {
        use crate::planner::PlanReasonV1;
        match reason {
            PlanReasonV1::Ready => Self::Ready,
            PlanReasonV1::AwaitingObservation => Self::AwaitingObservation,
            PlanReasonV1::SourceUnhealthy => Self::SourceUnhealthy,
            PlanReasonV1::WrongPeriod => Self::WrongPeriod,
            PlanReasonV1::StaleTrigger => Self::StaleTrigger,
            PlanReasonV1::OutcomeBeforeCreate => Self::OutcomeBeforeCreate,
            PlanReasonV1::AwaitingWitness => Self::AwaitingWitness,
            PlanReasonV1::AwaitingFence => Self::AwaitingFence,
            PlanReasonV1::Terminal => Self::Terminal,
            PlanReasonV1::Incident => Self::Incident,
        }
    }
}

/// A coherent current observation, never a signing grant or a cached readiness.
#[derive(Debug, Serialize)]
pub struct DemoSourceObservation {
    pub schema_version: u16,
    pub quote_commitment: &'static str,
    pub mode: DemoSourceMode,
    pub label: DemoSourceLabel,
    pub run_id: String,
    pub fixture_id: String,
    pub cursor: String,
    pub context_slot: String,
    pub native_unix_ms: String,
    pub source_anchor_unix_ms: String,
    pub config_seq: String,
    pub admission_deadline_slot: String,
    pub profile_digest: String,
    pub source_digest: String,
    pub projection_digest: String,
    pub market_id: String,
    pub terms_hash: String,
    pub genesis: String,
    pub program: String,
    pub rpc_endpoint: String,
    pub source_id: DemoSourceId,
    pub market_status: DemoSourceMarketStatus,
    pub market_epoch: String,
    pub source_healthy: bool,
    pub purchase_source_eligible: bool,
    pub planner_reason: DemoSourcePlannerReason,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DemoStartInput {
    match_id: String,
    source_digest: String,
    run_id: String,
    request_id: String,
    expected_cursor: String,
    consent_version: u16,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DemoAdvanceInput {
    request_id: String,
    expected_cursor: String,
    through_seq: String,
    consent_version: u16,
}
enum DemoInput {
    Start(DemoStartRequest),
    Advance(DemoAdvanceRequest),
    Prepare(u64, [u8; 32], DemoLifecyclePrepareRequest),
    Submit(u64, [u8; 32], [u8; 32], Vec<u8>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DemoPrepareInput {
    consent_version: u16,
    expected_cursor: String,
    compute_unit_price_micro_lamports: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DemoSubmitInput {
    preparation_id: String,
    wire_base64: String,
}

struct SocialX {
    protocol: XLinkProtocol,
    redirect_uri: String,
    provider: Mutex<Box<dyn XProvider + Send>>,
}
struct CachedShare {
    snapshot: ShareSnapshot,
    expires_at: u64,
    bytes: usize,
}

struct PublicEdgeRouting {
    binding: ([u8; 32], [u8; 32]),
    origin: String,
    authority: String,
}

/// Explicit transport configuration, not edge TLS or deployment evidence.
/// The policy remains fixed independently of all incoming request headers.
pub struct PublicBehindEdge {
    bind: SocketAddr,
    policy: ServerAuthPolicy,
    routing: PublicEdgeRouting,
}
impl PublicBehindEdge {
    /// Admit the external IPv4 listener, or an exact loopback rehearsal listener.
    /// This performs no socket binding and retains no Store writer lease.
    pub fn new(
        address: &str,
        web_origin: &str,
        domain: &str,
        audience: &str,
        public_api_origin: &str,
        store: &Store,
    ) -> Result<Self, ApiError> {
        let bind: SocketAddr = address.parse().map_err(|_| ApiError::Address)?;
        if address != bind.to_string()
            || !(LocalApi::validate_bind(address).is_ok()
                || (bind.ip() == IpAddr::V4(Ipv4Addr::UNSPECIFIED) && bind.port() != 0))
        {
            return Err(ApiError::Address);
        }
        let policy = ServerAuthPolicy::public_behind_edge(web_origin, domain, audience, store)
            .map_err(|_| ApiError::Binding)?;
        let authority = public_api_origin
            .strip_prefix("https://")
            .ok_or(ApiError::Address)?;
        // Delegate canonical HTTPS/domain admission to the single policy owner.
        let api_policy =
            ServerAuthPolicy::public_behind_edge(public_api_origin, authority, audience, store)
                .map_err(|_| ApiError::Binding)?;
        Ok(Self {
            bind,
            policy,
            routing: PublicEdgeRouting {
                binding: store
                    .chain_binding()
                    .map_err(|_| ApiError::Binding)?
                    .ok_or(ApiError::Binding)?,
                origin: api_policy.origin().to_owned(),
                authority: authority.to_owned(),
            },
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FinancialRefusal {
    #[default]
    Unavailable,
    IntegrityIncident,
}
#[derive(Default)]
struct FinancialReadState {
    current: Option<(FinancialReadModel, ReadSnapshotCache)>,
    refusal: FinancialRefusal,
}
// Move-only historical DATA; no current native view or automatic restoration.
pub(crate) struct HeldOwnedReadRefresh {
    financial: FinancialReadState,
    shares: BTreeMap<String, CachedShare>,
}
impl HeldOwnedReadRefresh {
    fn into_rebound_financial_data(
        self,
        model: FinancialReadModel,
    ) -> (FinancialReadState, BTreeMap<String, CachedShare>) {
        let same = self
            .financial
            .current
            .as_ref()
            .is_some_and(|(old, _)| old.same_analytics_binding(&model));
        let snapshots = if same {
            self.financial
                .current
                .map(|(_, cache)| cache)
                .unwrap_or_default()
        } else {
            ReadSnapshotCache::default()
        };
        let shares = if same { self.shares } else { BTreeMap::new() };
        (
            FinancialReadState {
                current: Some((model, snapshots)),
                refusal: FinancialRefusal::Unavailable,
            },
            shares,
        )
    }
}
#[derive(Clone, Copy, Debug)]
struct FinancialResponseError {
    status: u16,
    refusal: FinancialRefusal,
}
impl From<u16> for FinancialResponseError {
    fn from(status: u16) -> Self {
        Self {
            status,
            refusal: FinancialRefusal::Unavailable,
        }
    }
}

pub struct LocalApi {
    listener: TcpListener,
    #[cfg(feature = "fp005-custody-controls")]
    owned_probe_last_accept: Option<(SocketAddr, Instant)>,
    #[cfg(feature = "fp005-custody-controls")]
    owned_probe_idle_signal: Option<std::sync::mpsc::Sender<()>>,
    #[cfg(feature = "fp005-custody-controls")]
    owned_probe_tick_begin: Option<Instant>,
    #[cfg(feature = "fp005-custody-controls")]
    owned_probe_tick_span: Option<(Instant, Instant)>,
    cache: ProjectionCache,
    financial: Mutex<FinancialReadState>,
    market_projection_available: bool,
    browser_origin: Option<String>,
    public_edge: Option<PublicEdgeRouting>,
    container_readiness: Option<(u64, Manifest)>,
    public_read_view: Option<ApprovedImmutableReadView>,
    owned_public_read_view: Option<crate::store::OwnedCurrentFullReadView>,
    // Set by the first owned view install; lets the idle Main tick rebuild a
    // view that a refused read withdrew (FP-058 step 4).
    owned_view_installed_once: bool,
    owned_preparations: Mutex<BTreeMap<(u64, [u8; 32]), OwnedHttpPreparation>>,
    public_user_preparation: Mutex<Option<StagedPublicUserPreparation>>,
    wallet_auth: Option<WalletAuth>,
    demo_control: Option<DemoControl>,
    social_x: Option<SocialX>,
    shares: Mutex<BTreeMap<String, CachedShare>>,
}

// Transport-only closed inputs implement the single OpenAPI request schemas.
// Deliberately no Debug, logging or independent authentication rules here.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChallengeInput {
    wallet: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyInput {
    challenge_id: String,
    account: String,
    signed_message: String,
    signature: String,
    signature_type: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LogoutInput {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileInput {
    expected_version: String,
    display_name: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PrivacyInput {
    expected_version: String,
    reveal_open_positions: bool,
    x_public_link: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnlinkInput {
    expected_version: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct XBeginInput {
    express_public_link_consent: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct XCallbackInput {
    state: String,
    code: Value,
}

enum SocialInput {
    ReadProfile,
    Create,
    Profile {
        version: u64,
        display: Option<String>,
    },
    Privacy {
        version: u64,
        consent: ProfileConsent,
    },
    Unlink {
        version: u64,
    },
    Begin,
    Callback {
        state: String,
        code: Option<String>,
    },
}

enum AuthInput<'a> {
    Challenge(Pubkey),
    Verify {
        challenge_id: String,
        account: Pubkey,
        message: Vec<u8>,
        signature: [u8; 64],
    },
    Logout(&'a str),
}
struct RequestHead<'a> {
    method: &'a str,
    path: &'a str,
    headers: BTreeMap<String, &'a str>,
    length: usize,
}
#[derive(Clone, Copy)]
enum Route {
    Read(bool),
    Auth(bool),
    Social(bool),
    Demo(bool),
    Preflight,
}

fn is_auth_path(path: &str) -> bool {
    matches!(
        path,
        "/v1/auth/challenge" | "/v1/auth/verify" | "/v1/auth/logout"
    )
}
fn is_social_mutation(path: &str) -> bool {
    matches!(
        path,
        "/v1/profile/create"
            | "/v1/profile"
            | "/v1/privacy"
            | "/v1/x/unlink"
            | "/v1/x/begin"
            | "/v1/x/callback"
    )
}
fn is_social_read(path: &str) -> bool {
    path.starts_with("/v1/profiles/") || path.starts_with("/v1/share/")
}
fn is_protected_path(path: &str) -> bool {
    is_auth_path(path)
        || is_social_mutation(path)
        || is_demo_mutation(path)
        || is_authenticated_demo_read(path)
}
fn is_demo_mutation(path: &str) -> bool {
    path == "/v1/demo/runs"
        || (path.starts_with("/v1/demo/runs/")
            && (path.ends_with("/advance")
                || (path.contains("/intents/")
                    && (path.contains("/prepare") || path.contains("/submit")))))
}
fn is_demo_read(path: &str) -> bool {
    path == "/v1/demo/catalog" || (path.starts_with("/v1/demo/runs/") && !is_demo_mutation(path))
}
fn demo_lifecycle_path(path: &str) -> Result<(u64, [u8; 32], &str), u16> {
    let tail = path.strip_prefix("/v1/demo/runs/").ok_or(404u16)?;
    let parts: Vec<_> = tail.split('/').collect();
    if !matches!(parts.len(), 3 | 4) || parts[1] != "intents" {
        return Err(404);
    }
    let run = canonical_decimal(parts[0])?;
    if run == 0 {
        return Err(400);
    }
    let intent = demo_digest(parts[2])?;
    let suffix = parts.get(3).copied().unwrap_or("");
    if !matches!(suffix, "" | "prepare" | "submit") {
        return Err(404);
    }
    Ok((run, intent, suffix))
}
fn demo_run_id(path: &str, advance: bool) -> Result<u64, u16> {
    let tail = path.strip_prefix("/v1/demo/runs/").ok_or(404u16)?;
    let text = if advance {
        tail.strip_suffix("/advance").ok_or(404u16)?
    } else {
        tail
    };
    let id = canonical_decimal(text)?;
    if id == 0 {
        Err(400)
    } else {
        Ok(id)
    }
}
/// Closed request class for the owned response and cost lines; never the path itself.
fn owned_request_kind(path: &str) -> &'static str {
    if path == "/markets" {
        "markets"
    } else if is_analytics_path(path) {
        "analytics"
    } else if is_financial_path(path) {
        "financial"
    } else if is_buy_quote_read(path) {
        "buy-quote"
    } else if is_claim_quote_read(path) {
        "claim-quote"
    } else if path.starts_with("/v1/demo/runs/") && path.contains("/user-preparation/") {
        "preparation"
    } else if path.starts_with("/v1/demo/runs/") && path.ends_with("/current-source") {
        "source"
    } else if let Ok((_, _, suffix)) = demo_lifecycle_path(path) {
        match suffix {
            "prepare" => "lifecycle-prepare",
            "submit" => "lifecycle-submit",
            _ => "lifecycle-read",
        }
    } else if path.starts_with("/v1/demo/") {
        "demo"
    } else if path.starts_with("/v1/") {
        "social"
    } else {
        "other"
    }
}
fn demo_source_path(path: &str) -> Result<(u64, [u8; 32]), u16> {
    if path.contains('?') {
        return Err(400);
    }
    let tail = path.strip_prefix("/v1/demo/runs/").ok_or(404u16)?;
    let parts: Vec<_> = tail.split('/').collect();
    if parts.len() != 4 || parts[1] != "markets" || parts[3] != "current-source" {
        return Err(404);
    }
    let run = canonical_decimal(parts[0])?;
    if run == 0 {
        return Err(400);
    }
    Ok((run, demo_digest(parts[2])?))
}
fn demo_request_id(value: &str) -> Result<(), u16> {
    if value.is_empty()
        || value.len() > 80
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        Err(400)
    } else {
        Ok(())
    }
}
fn demo_digest(value: &str) -> Result<[u8; 32], u16> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(400);
    }
    let mut digest = [0; 32];
    for (i, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[2 * i..2 * i + 2], 16).map_err(|_| 400u16)?;
    }
    Ok(digest)
}
fn demo_status(error: DemoControlError) -> u16 {
    match error {
        DemoControlError::Invalid => 400,
        DemoControlError::Forbidden => 403,
        DemoControlError::NotFound => 404,
        DemoControlError::Conflict => 409,
        DemoControlError::Unavailable | DemoControlError::FinancialIntegrity => 503,
        DemoControlError::Authentication(error) => auth_status(error),
    }
}
#[cfg(any(test, feature = "fp005-custody-controls"))]
fn demo_control_class(error: &DemoControlError) -> &'static str {
    match error {
        DemoControlError::Invalid => "invalid",
        DemoControlError::Forbidden => "forbidden",
        DemoControlError::NotFound => "not-found",
        DemoControlError::Conflict => "conflict",
        DemoControlError::Unavailable => "unavailable",
        DemoControlError::FinancialIntegrity => "financial-integrity",
        DemoControlError::Authentication(_) => "authentication",
    }
}
fn demo_sender_status(error: SenderError) -> u16 {
    match error {
        SenderError::Demo(error) => demo_status(error),
        _ => 503,
    }
}
fn browser_cache_header(name: &str, value: &str) -> bool {
    match name {
        "cache-control" => value
            .split(',')
            .all(|part| matches!(part.trim(), "no-cache" | "no-store" | "max-age=0")),
        "pragma" => value == "no-cache",
        _ => false,
    }
}
fn header_limit(bytes: &[u8]) -> usize {
    let first = bytes.split(|byte| *byte == b'\r').next().unwrap_or(bytes);
    let path = std::str::from_utf8(first)
        .ok()
        .and_then(|line| line.split(' ').nth(1));
    if path.is_some_and(is_protected_path) {
        MAX_AUTH_HEADER_BYTES
    } else {
        MAX_HEADER_BYTES
    }
}
fn canonical_length(value: &str) -> Result<usize, u16> {
    if value.is_empty()
        || !value.bytes().all(|b| b.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return Err(400);
    }
    value.parse().map_err(|_| 400)
}
fn public_key(value: &str) -> Result<Pubkey, u16> {
    if !(32..=44).contains(&value.len()) {
        return Err(400);
    }
    let key: Pubkey = value.parse().map_err(|_| 400u16)?;
    if key.to_string() != value {
        return Err(400);
    }
    Ok(key)
}
fn decoded(value: &str, maximum: usize) -> Result<Vec<u8>, u16> {
    if value.len() < 4 || value.len() > maximum.div_ceil(3) * 4 {
        return Err(400);
    }
    let bytes = STANDARD.decode(value).map_err(|_| 400u16)?;
    if bytes.is_empty() || bytes.len() > maximum || STANDARD.encode(&bytes) != value {
        return Err(400);
    }
    Ok(bytes)
}
fn resources(values: &[Resource]) -> Vec<&'static str> {
    values
        .iter()
        .map(|value| match value {
            Resource::Profile => "profile",
            Resource::Privacy => "privacy",
            Resource::X => "x",
        })
        .collect()
}
fn trusted_now() -> Result<u64, u16> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_secs())
        .map_err(|_| 503)
}
fn auth_status(error: AuthError) -> u16 {
    if error == AuthError::Refused {
        401
    } else {
        503
    }
}
fn auth_clock() -> Result<u64, AuthError> {
    trusted_now().map_err(|_| AuthError::ClockUnavailable)
}
fn x_status(error: XLinkError) -> u16 {
    match error {
        XLinkError::Capacity
        | XLinkError::EntropyUnavailable
        | XLinkError::LockUnavailable
        | XLinkError::Provider(_) => 503,
        _ => 401,
    }
}
fn x_observation(value: Option<&XLinkObservation>) -> Value {
    value.map(|value| {
        let method = match value.method { XObservationMethod::OAuth2PkceS256 => "oauth2_pkce_s256" };
        let evidence = match value.evidence { XEvidenceClass::Simulated => "simulated" };
        json!({"x_id":value.x_id,"handle":value.handle,"observed_at":value.observed_at.to_string(),"method":method,"evidence_class":evidence})
    }).unwrap_or(Value::Null)
}
fn profile_value(profile: &Profile) -> Value {
    json!({"schema_version":1,"wallet":bs58::encode(profile.wallet).into_string(),"display_name":profile.display_name,"version":profile.version.to_string(),"consent":{"reveal_open_positions":profile.consent.reveal_open_positions,"x_public_link":profile.consent.x_public_link},"x_link":x_observation(profile.x_link.as_ref())})
}

impl LocalApi {
    /// Capture an exact catalog/manifest closure and immutable planner policy.
    /// Demo controls require the caller's sole borrowed Store on every request.
    pub fn with_demo_control<P: DemoProfile + Send + Sync + 'static>(
        mut self,
        catalog: Catalog,
        manifests: Vec<Manifest>,
        profile: P,
        source: Arc<dyn DemoObservationSource<P>>,
        planner: PlannerPolicy,
    ) -> Result<Self, ApiError> {
        if self.demo_control.is_some()
            || self
                .wallet_auth
                .as_ref()
                .is_none_or(|auth| auth.path.is_some())
            || planner.admission_window_slots == 0
        {
            return Err(ApiError::Binding);
        }
        let catalog =
            Catalog::from_bytes(&serde_json::to_vec(&catalog).map_err(|_| ApiError::Bounds)?)
                .map_err(|_| ApiError::Binding)?;
        if manifests.len() != catalog.items.len() {
            return Err(ApiError::Coverage);
        }
        let mut admitted = BTreeMap::new();
        for manifest in manifests {
            let (id, digest) = manifest.control_binding().map_err(|_| ApiError::Binding)?;
            let item = catalog.item(id).map_err(|_| ApiError::Binding)?;
            if hex(&digest) != item.sha256 || admitted.contains_key(id) {
                return Err(ApiError::Binding);
            }
            admitted.insert(id.to_owned(), manifest);
        }
        let items: Vec<_> = catalog.items.iter().map(|item| json!({
            "match_id":item.match_id,"date":item.date,"source_id":7,"source_digest":item.sha256,
            "label":format!("{}–{}", item.sides[0], item.sides[1]),
            "evidence_class":"tracking-only","timing":"model",
        })).collect();
        let profile = Arc::new(profile);
        let source = Arc::new(CapturedSource {
            profile: profile.clone(),
            source,
        });
        self.demo_control = Some(DemoControl {
            catalog: bounded_json(&json!({"schema_version":1,"items":items}))?,
            manifests: admitted,
            profile,
            source,
            planner,
        });
        Ok(self)
    }

    fn demo_input(&self, head: &RequestHead<'_>, body: &[u8]) -> Result<DemoInput, u16> {
        let control = self.demo_control.as_ref().ok_or(503u16)?;
        if head.path.contains("/intents/") {
            let (run, intent, suffix) = demo_lifecycle_path(head.path)?;
            return match suffix {
                "prepare" => {
                    let input: DemoPrepareInput =
                        serde_json::from_slice(body).map_err(|_| 400u16)?;
                    if input.consent_version != 1 {
                        return Err(400);
                    }
                    Ok(DemoInput::Prepare(
                        run,
                        intent,
                        DemoLifecyclePrepareRequest {
                            consent_version: input.consent_version,
                            expected_cursor: canonical_decimal(&input.expected_cursor)?,
                            compute_unit_price_micro_lamports: canonical_decimal(
                                &input.compute_unit_price_micro_lamports,
                            )?,
                        },
                    ))
                }
                "submit" => {
                    let input: DemoSubmitInput =
                        serde_json::from_slice(body).map_err(|_| 400u16)?;
                    let preparation = demo_digest(&input.preparation_id)?;
                    if input.wire_base64.len() > 1644 {
                        return Err(400);
                    }
                    let wire = STANDARD.decode(&input.wire_base64).map_err(|_| 400u16)?;
                    if wire.is_empty()
                        || wire.len() > 1232
                        || STANDARD.encode(&wire) != input.wire_base64
                    {
                        return Err(400);
                    }
                    Ok(DemoInput::Submit(run, intent, preparation, wire))
                }
                _ => Err(404),
            };
        }
        if head.path == "/v1/demo/runs" {
            let input: DemoStartInput = serde_json::from_slice(body).map_err(|_| 400u16)?;
            demo_request_id(&input.request_id)?;
            let source_digest = demo_digest(&input.source_digest)?;
            let run_id = canonical_decimal(&input.run_id)?;
            let expected_cursor = canonical_decimal(&input.expected_cursor)?;
            let manifest = control.manifests.get(&input.match_id).ok_or(400u16)?;
            let (id, digest) = manifest.control_binding().map_err(|_| 503u16)?;
            if input.match_id != id
                || source_digest != digest
                || run_id == 0
                || expected_cursor != 0
                || input.consent_version != 1
            {
                return Err(400);
            }
            Ok(DemoInput::Start(DemoStartRequest {
                match_id: input.match_id,
                source_digest,
                run_id,
                request_id: input.request_id,
                expected_cursor,
                consent_version: input.consent_version,
            }))
        } else {
            let run_id = demo_run_id(head.path, true)?;
            let input: DemoAdvanceInput = serde_json::from_slice(body).map_err(|_| 400u16)?;
            demo_request_id(&input.request_id)?;
            let expected_cursor = canonical_decimal(&input.expected_cursor)?;
            let through_seq = canonical_decimal(&input.through_seq)?;
            if input.consent_version != 1
                || through_seq <= expected_cursor
                || through_seq - expected_cursor > 100
            {
                return Err(400);
            }
            Ok(DemoInput::Advance(DemoAdvanceRequest {
                run_id,
                request_id: input.request_id,
                expected_cursor,
                through_seq,
                consent_version: input.consent_version,
            }))
        }
    }

    fn demo_store_binding(&self, store: &Store) -> Result<&DemoControl, u16> {
        let control = self.demo_control.as_ref().ok_or(503u16)?;
        let binding = control.profile.bindings();
        if store.chain_binding().map_err(|_| 503u16)? != Some((binding.genesis, binding.program)) {
            return Err(503);
        }
        Ok(control)
    }

    fn execute_demo(
        &self,
        head: &RequestHead<'_>,
        body: &[u8],
        store: &mut Store,
    ) -> Result<Vec<u8>, u16> {
        self.execute_demo_in(head, body, store, None)
    }
    fn execute_demo_in(
        &self,
        head: &RequestHead<'_>,
        body: &[u8],
        store: &mut Store,
        owned: Option<&mut OwnedDemoHttpContext<'_>>,
    ) -> Result<Vec<u8>, u16> {
        let input = self.demo_input(head, body)?;
        let control = self.demo_store_binding(store)?;
        let policy = &self.wallet_auth.as_ref().ok_or(503u16)?.policy;
        let principal = store
            .authenticate_wallet(policy, self.social_bearer(head)?, trusted_now()?)
            .map_err(auth_status)?;
        // Profile is identification only. Native Config role is checked again
        // by admission and by the same-Store protected commit fences.
        if principal.wallet().to_bytes() != control.profile.bindings().roles.admin {
            return Err(403);
        }
        if let Some(owned) = owned {
            return self.execute_owned_demo_input(head, input, store, control, &principal, owned);
        }
        if matches!(input, DemoInput::Prepare(..) | DemoInput::Submit(..)) {
            return self.execute_demo_lifecycle(head, input, store, control, &principal);
        }
        let floor = store.context_floor().map_err(|_| 503u16)?;
        let observation = control.source.capture_context(floor).map_err(|_| 503u16)?;
        let context = observation.context();
        let outcome = match input {
            DemoInput::Start(request) => {
                let manifest = control.manifests.get(&request.match_id).ok_or(400u16)?;
                match &observation {
                    DemoContextObservation::Original(original) => store.start_demo_run_original(
                        policy,
                        &principal,
                        control.profile.as_ref(),
                        original,
                        manifest,
                        &request,
                        auth_clock,
                    ),
                    DemoContextObservation::Legacy(context) => store.start_demo_run(
                        policy,
                        &principal,
                        control.profile.as_ref(),
                        context,
                        manifest,
                        &request,
                        auth_clock,
                    ),
                }
                .map_err(demo_status)?
            }
            DemoInput::Advance(request) => {
                let run = store
                    .demo_run(request.run_id)
                    .map_err(demo_status)?
                    .ok_or(404u16)?;
                let manifest = control.manifests.get(&run.match_id).ok_or(503u16)?;
                let previous = match &observation {
                    DemoContextObservation::Original(_) => store.probe_demo_advance_retry_original(
                        policy,
                        &principal,
                        control.profile.as_ref(),
                        context,
                        manifest,
                        &request,
                        auth_clock,
                    ),
                    DemoContextObservation::Legacy(_) => store.probe_demo_advance_retry(
                        policy,
                        &principal,
                        control.profile.as_ref(),
                        context,
                        manifest,
                        &request,
                        auth_clock,
                    ),
                }
                .map_err(demo_status)?;
                if let Some(previous) = previous {
                    return self.demo_outcome(store, &previous);
                }
                if request.expected_cursor != run.cursor {
                    return Err(409);
                }
                let desired = store
                    .preview_demo_advance(
                        request.run_id,
                        manifest,
                        control.profile.as_ref(),
                        &context,
                        request.through_seq,
                    )
                    .map_err(demo_status)?;
                let read = ReconcileRequest {
                    genesis: control.profile.bindings().genesis,
                    source: 7,
                    fixture: run.fixture,
                    original_terms: desired
                        .markets
                        .iter()
                        .map(|market| market.original_terms.clone())
                        .collect(),
                    persisted_floor: store.context_floor().map_err(|_| 503u16)?,
                    observed_floor: context.context_slot(),
                    roles: crate::reconcile::demo_market_roles(control.profile.as_ref()),
                };
                // Both observation callbacks run outside every SQL transaction.
                // Recheck the prospective source against the exact joint bank.
                let capture = control.source.capture_snapshot(&read).map_err(|_| 503u16)?;
                let snapshot = capture.snapshot();
                let joint = store
                    .preview_demo_advance(
                        request.run_id,
                        manifest,
                        control.profile.as_ref(),
                        snapshot.context(),
                        request.through_seq,
                    )
                    .map_err(demo_status)?;
                if joint
                    .markets
                    .iter()
                    .map(|market| &market.original_terms)
                    .ne(read.original_terms.iter())
                {
                    return Err(503);
                }
                match &capture {
                    DemoSnapshotObservation::Original(original) => store.advance_demo_run_original(
                        policy,
                        &principal,
                        control.profile.as_ref(),
                        original,
                        &read,
                        manifest,
                        &request,
                        control.planner,
                        auth_clock,
                    ),
                    DemoSnapshotObservation::Legacy(snapshot) => store.advance_demo_run(
                        policy,
                        &principal,
                        control.profile.as_ref(),
                        snapshot.context(),
                        manifest,
                        &request,
                        snapshot.chain(),
                        control.planner,
                        auth_clock,
                    ),
                }
                .map_err(demo_status)?
            }
            DemoInput::Prepare(..) | DemoInput::Submit(..) => return Err(400),
        };
        self.demo_outcome(store, &outcome)
    }

    fn demo_lifecycle_request(
        &self,
        store: &Store,
        control: &DemoControl,
        run_id: u64,
        intent_id: [u8; 32],
        floor: u64,
    ) -> Result<ReconcileRequest, u16> {
        store
            .demo_lifecycle_read_request(control.profile.as_ref(), run_id, intent_id, floor)
            .map_err(demo_status)
    }

    fn demo_lifecycle_auth(
        &self,
        head: &RequestHead<'_>,
        store: &mut Store,
        control: &DemoControl,
    ) -> Result<(), SenderError> {
        let policy = &self
            .wallet_auth
            .as_ref()
            .ok_or(SenderError::InvalidIntent)?
            .policy;
        let bearer = self
            .social_bearer(head)
            .map_err(|_| SenderError::Demo(DemoControlError::Authentication(AuthError::Refused)))?;
        let seconds = auth_clock().map_err(DemoControlError::Authentication)?;
        let principal = store
            .authenticate_wallet(policy, bearer, seconds)
            .map_err(DemoControlError::Authentication)?;
        if principal.wallet().to_bytes() != control.profile.bindings().roles.admin {
            return Err(SenderError::Demo(DemoControlError::Forbidden));
        }
        Ok(())
    }

    fn execute_demo_lifecycle(
        &self,
        head: &RequestHead<'_>,
        input: DemoInput,
        store: &mut Store,
        control: &DemoControl,
        principal: &crate::auth::VerifiedWalletPrincipal,
    ) -> Result<Vec<u8>, u16> {
        let policy = &self.wallet_auth.as_ref().ok_or(503u16)?.policy;
        let (run_id, intent_id) = match &input {
            DemoInput::Prepare(run, id, _) | DemoInput::Submit(run, id, _, _) => (*run, *id),
            _ => return Err(400),
        };
        let run = store.demo_run(run_id).map_err(demo_status)?.ok_or(404u16)?;
        let manifest = control.manifests.get(&run.match_id).ok_or(503u16)?;
        match input {
            DemoInput::Prepare(_, _, request) => {
                let query = self.demo_lifecycle_request(store, control, run_id, intent_id, 0)?;
                let observation = control
                    .source
                    .capture_preparation(&query)
                    .map_err(|_| 503u16)?;
                let preparation = match observation {
                    DemoPreparationObservation::Original {
                        snapshot,
                        latest,
                        height,
                    } => store.prepare_demo_lifecycle_original(
                        policy,
                        principal,
                        control.profile.as_ref(),
                        manifest,
                        run_id,
                        intent_id,
                        &request,
                        &snapshot,
                        &query,
                        &latest,
                        &height,
                        control.planner,
                        auth_clock,
                    ),
                    DemoPreparationObservation::Legacy {
                        snapshot,
                        latest,
                        height,
                    } => store.prepare_demo_lifecycle(
                        policy,
                        principal,
                        control.profile.as_ref(),
                        manifest,
                        run_id,
                        intent_id,
                        &request,
                        &snapshot,
                        &latest,
                        height,
                        control.planner,
                        auth_clock,
                    ),
                }
                .map_err(demo_status)?;
                bounded_json(&demo_preparation_json(&preparation)?).map_err(|_| 503)
            }
            DemoInput::Submit(_, _, preparation_id, wire) => {
                let tracking = store
                    .demo_lifecycle_tracking(run_id, intent_id)
                    .map_err(demo_status)?
                    .ok_or(404u16)?;
                let preparation = tracking.preparation;
                if preparation.id() != preparation_id
                    || preparation.profile_digest() != control.profile.digest()
                    || preparation.transport_mode() != control.profile.mode().as_str()
                    || preparation.endpoint() != control.profile.endpoint()
                {
                    return Err(409);
                }
                let message = preparation.message().map_err(|_| 503u16)?;
                let checked =
                    market_client::transaction::restore_legacy_transaction(&wire, &message)
                        .map_err(|_| 400u16)?;
                let intent = store.intent(intent_id).map_err(|_| 503u16)?.ok_or(404u16)?;
                let rpc = DemoSenderRpc(control.source.sender_rpc().map_err(|_| 503u16)?);
                if let Some(packet) = intent.signed {
                    // Read-only recovery never demands the old precondition
                    // from accounts on which the original effect already ran.
                    if packet.bytes != wire {
                        return Err(409);
                    }
                } else {
                    let query = self.demo_lifecycle_request(
                        store,
                        control,
                        run_id,
                        intent_id,
                        preparation.context_slot(),
                    )?;
                    let bank = control
                        .source
                        .finalized_snapshot(&query)
                        .map_err(|_| 503u16)?;
                    let height = rpc
                        .block_height(bank.context().context_slot())
                        .map_err(|_| 503u16)?;
                    let packet = SignedSubmission {
                        bytes: wire.clone(),
                        signature: checked
                            .signature()
                            .as_ref()
                            .try_into()
                            .map_err(|_| 400u16)?,
                        blockhash: preparation.blockhash(),
                        context_slot: preparation.context_slot(),
                        last_valid_block_height: preparation.last_valid_block_height(),
                    };
                    crate::sender::validate_send_time(
                        preparation.command(),
                        &packet,
                        bank.context().context_slot(),
                        height,
                    )
                    .map_err(demo_sender_status)?;
                    store
                        .persist_demo_lifecycle_signed(
                            policy,
                            principal,
                            control.profile.as_ref(),
                            manifest,
                            run_id,
                            intent_id,
                            preparation_id,
                            &wire,
                            &bank,
                            control.planner,
                            auth_clock,
                        )
                        .map_err(demo_status)?;
                }
                let mut accounts = |store: &mut Store,
                                    intent: &crate::store::Intent,
                                    floor: u64|
                 -> Result<AccountEvidence, SenderError> {
                    self.demo_lifecycle_auth(head, store, control)?;
                    let query = self
                        .demo_lifecycle_request(store, control, run_id, intent.id, floor)
                        .map_err(|_| SenderError::InvalidIntent)?;
                    let bank = control
                        .source
                        .finalized_snapshot(&query)
                        .map_err(|_| SenderError::InvalidStatus)?;
                    store.refresh_demo_feedback(
                        policy,
                        principal,
                        control.profile.as_ref(),
                        manifest,
                        run_id,
                        &bank,
                        control.planner,
                        auth_clock,
                    )?;
                    let command =
                        decode_command(&intent.command).map_err(|_| SenderError::InvalidIntent)?;
                    let satisfied = crate::reconcile::command_postcondition(&command, bank.chain())
                        .map_err(|_| SenderError::InvalidStatus)?;
                    Ok(if satisfied {
                        AccountEvidence::Satisfied {
                            context_slot: bank.context().context_slot(),
                        }
                    } else {
                        AccountEvidence::Pending
                    })
                };
                let mut last_attempt =
                    |store: &mut Store,
                     id: [u8; 32],
                     slot: u64,
                     _height: u64|
                     -> Result<crate::store::ProtectedAttempt, SenderError> {
                        self.demo_lifecycle_auth(head, store, control)?;
                        let query = self
                            .demo_lifecycle_request(store, control, run_id, id, slot)
                            .map_err(|_| SenderError::InvalidIntent)?;
                        let bank = control
                            .source
                            .finalized_snapshot(&query)
                            .map_err(|_| SenderError::InvalidStatus)?;
                        let height = rpc.block_height(bank.context().context_slot())?;
                        Ok(store.begin_demo_lifecycle_attempt(
                            policy,
                            principal,
                            control.profile.as_ref(),
                            manifest,
                            run_id,
                            id,
                            preparation_id,
                            &bank,
                            height,
                            control.planner,
                            auth_clock,
                        )?)
                    };
                let (submitted, reconciled) = {
                    let mut sender = Sender::new(store, control.profile.bindings().program);
                    let submitted = sender.submit_with_last_attempt(
                        intent_id,
                        &message,
                        &rpc,
                        &mut accounts,
                        &mut last_attempt,
                    );
                    // Signature finality can bypass poll's account callback.
                    // Always use the same finalized feedback owner afterward.
                    let reconciled = sender.reconcile_after_poll(intent_id, &mut accounts);
                    (submitted, reconciled)
                };
                submitted.map_err(demo_sender_status)?;
                reconciled.map_err(demo_sender_status)?;
                let tracking = store
                    .demo_lifecycle_tracking(run_id, intent_id)
                    .map_err(demo_status)?
                    .ok_or(503u16)?;
                demo_tracking_json(&tracking)
            }
            _ => Err(400),
        }
    }

    fn demo_read(&self, path: &str, store: Option<&mut Store>) -> Result<Vec<u8>, u16> {
        let control = self.demo_control.as_ref().ok_or(503u16)?;
        if path == "/v1/demo/catalog" {
            return Ok(control.catalog.clone());
        }
        if is_authenticated_demo_read(path) {
            return Err(503);
        }
        if path.contains("/markets/") {
            let (run, market) = demo_source_path(path)?;
            return self.demo_current_source(store.ok_or(503u16)?, run, market);
        }
        if path.contains("/intents/") {
            let (run, intent, suffix) = demo_lifecycle_path(path)?;
            if !suffix.is_empty() {
                return Err(404);
            }
            let store = store.ok_or(503u16)?;
            let tracking = store
                .demo_lifecycle_tracking(run, intent)
                .map_err(demo_status)?
                .ok_or(404u16)?;
            return demo_tracking_json(&tracking);
        }
        let id = demo_run_id(path, false)?;
        let store = store.ok_or(503u16)?;
        self.demo_store_binding(store)?;
        let run = store.demo_run(id).map_err(demo_status)?.ok_or(404u16)?;
        self.demo_outcome(store, &run)
    }

    fn demo_current_source(
        &self,
        store: &mut Store,
        run_id: u64,
        market_id: [u8; 32],
    ) -> Result<Vec<u8>, u16> {
        let control = self.demo_store_binding(store)?;
        if control.profile.mode() != DemoTransportMode::LocalRehearsal {
            return Err(503);
        }
        let run = store.demo_run(run_id).map_err(demo_status)?.ok_or(404u16)?;
        let manifest = control.manifests.get(&run.match_id).ok_or(503u16)?;
        let captured = store
            .capture_demo_source(run_id, market_id, manifest, control.profile.as_ref())
            .map_err(demo_status)?;
        let request = captured.reconcile_request(control.profile.as_ref());
        // The capture owns its bytes; no SQLite transaction or mutable Store
        // borrow crosses this existing joint native RPC observation.
        let bank = control
            .source
            .finalized_snapshot(&request)
            .map_err(|_| 503u16)?;
        let after = store
            .capture_demo_source(run_id, market_id, manifest, control.profile.as_ref())
            .map_err(|_| 409u16)?;
        if captured != after {
            return Err(409);
        }
        let context = bank.context();
        let chain = bank.chain();
        let anchor = crate::events::decode_normalized(&captured.anchor).map_err(|_| 503u16)?;
        let bindings = control.profile.bindings();
        if context.profile_digest() != control.profile.digest()
            || context.bindings() != bindings
            || context.mode() != DemoTransportMode::LocalRehearsal
            || context.endpoint() != control.profile.endpoint()
            || context.context_slot() < captured.context_floor.max(captured.run.context_slot)
            || context.config_seq() < captured.run.config_seq
            || context.unix_ms() < captured.run.start_ms
            || anchor.ts > context.unix_ms()
            || chain.genesis != bindings.genesis
            || chain.program != bindings.program
            || chain.source != request.source
            || chain.fixture != request.fixture
            || chain.context_slot != context.context_slot()
        {
            return Err(503);
        }
        let bytes = encode_snapshot(chain).map_err(|_| 503u16)?;
        let feedback = crate::store::FinalizedFeedback {
            genesis: chain.genesis,
            program: chain.program,
            source_anchor: crate::store::SourceAnchor {
                cursor: captured.projection.cursor,
                projection_digest: captured.projection.digest,
            },
            context_slot: chain.context_slot,
            snapshot_digest: crate::store::digest_bytes(&bytes),
            snapshot: bytes,
        };
        let effects = crate::planner::plan_feedback_at(
            crate::store::FeedbackContext {
                projection: &captured.projection,
                previous: captured.previous.as_ref(),
                intents: &captured.intents,
                source_fault: captured.source_fault,
            },
            &feedback,
            &captured.desired.config,
            &captured.anchor,
            control.planner,
            context.unix_ms(),
        )
        .map_err(|_| 503u16)?;
        let fresh = crate::planner::decode_overlay(&effects.overlay).map_err(|_| 503u16)?;
        let fact = chain
            .facts
            .iter()
            .find(|fact| fact.identity == captured.identity)
            .ok_or(503u16)?;
        let actual = fact.market.as_ref().ok_or(503u16)?;
        let plan = fresh
            .plans
            .iter()
            .find(|plan| plan.market_id == market_id)
            .ok_or(503u16)?;
        let eligible = fresh.healthy
            && actual.status == MarketStatusV1::Open
            && plan.reason == crate::planner::PlanReasonV1::Ready
            && plan.intent.is_none();
        let observation = DemoSourceObservation {
            schema_version: 1,
            quote_commitment: "finalized",
            mode: DemoSourceMode::LocalRehearsal,
            label: DemoSourceLabel::Reconstruction,
            run_id: captured.run.run_id.to_string(),
            fixture_id: captured.run.fixture.to_string(),
            cursor: captured.projection.cursor.seq.to_string(),
            context_slot: context.context_slot().to_string(),
            native_unix_ms: context.unix_ms().to_string(),
            source_anchor_unix_ms: anchor.ts.to_string(),
            config_seq: context.config_seq().to_string(),
            admission_deadline_slot: actual.admission_deadline_slot.to_string(),
            profile_digest: hex(&control.profile.digest()),
            source_digest: hex(&captured.run.source_digest),
            projection_digest: hex(&captured.projection.digest),
            market_id: hex(&market_id),
            terms_hash: hex(&captured.identity.terms_hash),
            genesis: Pubkey::from(bindings.genesis).to_string(),
            program: Pubkey::from(bindings.program).to_string(),
            rpc_endpoint: control.profile.endpoint().to_owned(),
            source_id: DemoSourceId::Reconstruction,
            market_status: actual.status.into(),
            market_epoch: actual.epoch.to_string(),
            source_healthy: captured.desired.healthy(),
            purchase_source_eligible: eligible,
            planner_reason: plan.reason.into(),
        };
        let bytes = bounded_json(&serde_json::to_value(observation).map_err(|_| 503u16)?)
            .map_err(|_| 503u16)?;
        if bytes.len() > 64 * 1024 {
            return Err(503);
        }
        Ok(bytes)
    }

    fn demo_outcome(&self, store: &Store, run: &DemoRunOutcome) -> Result<Vec<u8>, u16> {
        let control = self.demo_store_binding(store)?;
        let binding = control.profile.bindings();
        let manifest = control.manifests.get(&run.match_id).ok_or(503u16)?;
        let (id, digest) = manifest.control_binding().map_err(|_| 503u16)?;
        if id != run.match_id
            || digest != run.source_digest
            || run.profile_digest != control.profile.digest()
            || run.genesis != binding.genesis
            || run.program != binding.program
            || run.operator != binding.roles.admin
            || run.intent_ids.len() > 100
        {
            return Err(503);
        }
        let eligible: BTreeSet<_> = store
            .eligible_intents()
            .map_err(|_| 503u16)?
            .iter()
            .map(|intent| intent.id)
            .collect();
        let fault = store
            .source_fault(7, run.fixture)
            .map_err(|_| 503u16)?
            .is_some();
        let mut intents = Vec::new();
        for id in &run.intent_ids {
            let intent = store.intent(*id).map_err(|_| 503u16)?.ok_or(503u16)?;
            let command = decode_command(&intent.command).map_err(|_| 503u16)?;
            let basis = &command.basis;
            if command_id(&command).map_err(|_| 503u16)? != *id
                || basis.genesis != run.genesis
                || basis.program != run.program
                || basis.source != 7
                || basis.fixture != run.fixture
                || basis.seq > run.cursor
                || basis.context_slot > run.context_slot
                || intent.source_revision.source != 7
                || intent.source_revision.fixture != run.fixture
                || intent.source_revision.seq != basis.seq
                || !run.desired.as_ref().is_some_and(|state| {
                    state
                        .markets
                        .iter()
                        .any(|market| market.original_terms == command.original_terms)
                })
            {
                return Err(503);
            }
            if !matches!(
                command.action,
                CommandActionV1::Pause | CommandActionV1::Fence
            ) && (fault || !eligible.contains(id))
            {
                return Err(503);
            }
            intents.push(demo_intent_json(
                &command,
                id,
                run.operator,
                binding.roles,
                run.config_seq,
            )?);
        }
        demo_run_json(run, intents)
    }

    fn demo_refusal(&self, status: u16, cors: bool) -> Vec<u8> {
        let category = match status {
            400 => "demo_invalid",
            401 => "auth_refused",
            403 => "demo_forbidden",
            404 => "demo_not_found",
            409 => "demo_conflict",
            _ => "demo_unavailable",
        };
        self.wire(
            status,
            format!("{{\"error\":\"{category}\"}}").as_bytes(),
            cors,
            false,
            "",
        )
    }

    /// Pure validation; callers use this before opening any input files.
    pub fn validate_bind(address: &str) -> Result<SocketAddr, ApiError> {
        let address: SocketAddr = address.parse().map_err(|_| ApiError::Address)?;
        if !matches!(
            address.ip(),
            IpAddr::V4(Ipv4Addr::LOCALHOST) | IpAddr::V6(Ipv6Addr::LOCALHOST)
        ) {
            return Err(ApiError::Address);
        }
        Ok(address)
    }
    pub fn bind(address: &str, cache: ProjectionCache) -> Result<Self, ApiError> {
        let address = Self::validate_bind(address)?;
        Self::bind_listener(address, cache)
    }
    fn bind_listener(address: SocketAddr, cache: ProjectionCache) -> Result<Self, ApiError> {
        Ok(Self {
            listener: TcpListener::bind(address).map_err(ApiError::Io)?,
            #[cfg(feature = "fp005-custody-controls")]
            owned_probe_last_accept: None,
            #[cfg(feature = "fp005-custody-controls")]
            owned_probe_idle_signal: None,
            #[cfg(feature = "fp005-custody-controls")]
            owned_probe_tick_begin: None,
            #[cfg(feature = "fp005-custody-controls")]
            owned_probe_tick_span: None,
            cache,
            financial: Mutex::new(FinancialReadState::default()),
            market_projection_available: true,
            browser_origin: None,
            public_edge: None,
            container_readiness: None,
            public_read_view: None,
            owned_public_read_view: None,
            owned_view_installed_once: false,
            owned_preparations: Mutex::new(BTreeMap::new()),
            public_user_preparation: Mutex::new(None),
            wallet_auth: None,
            demo_control: None,
            social_x: None,
            shares: Mutex::new(BTreeMap::new()),
        })
    }

    /// Activating an external listener requires separate operator deployment.
    /// Auth uses only the caller's Store through the existing borrowed adapter.
    pub fn bind_public_behind_edge(
        profile: PublicBehindEdge,
        cache: ProjectionCache,
    ) -> Result<Self, ApiError> {
        let mut api = Self::bind_listener(profile.bind, cache)?;
        api.browser_origin = Some(profile.policy.origin().to_owned());
        api.public_edge = Some(profile.routing);
        api.wallet_auth = Some(WalletAuth {
            policy: profile.policy,
            path: None,
            binding: api.public_edge.as_ref().ok_or(ApiError::Binding)?.binding,
        });
        Ok(api)
    }
    /// The index-only CLI has no source outcome projection to serve as markets.
    pub fn bind_indexer(address: &str, health: &Value) -> Result<Self, ApiError> {
        let mut api = Self::bind(
            address,
            ProjectionCache {
                markets: Vec::new(),
                health: bounded_json(health)?,
            },
        )?;
        api.market_projection_available = false;
        Ok(api)
    }

    /// Reuse the runner's writer for auth; the adapter owns no second lease.
    pub fn bind_indexer_with_store(
        address: &str,
        health: &Value,
        origin: &str,
        store: &Store,
    ) -> Result<Self, ApiError> {
        let mut api = Self::bind_wallet_auth_with_store(
            address,
            ProjectionCache {
                markets: Vec::new(),
                health: bounded_json(health)?,
            },
            origin,
            store,
        )?;
        api.market_projection_available = false;
        Ok(api)
    }

    /// Public edge variant of the index-only borrowed Store adapter.
    pub fn bind_indexer_public_behind_edge(
        profile: PublicBehindEdge,
        health: &Value,
    ) -> Result<Self, ApiError> {
        let mut api = Self::bind_public_behind_edge(
            profile,
            ProjectionCache {
                markets: Vec::new(),
                health: bounded_json(health)?,
            },
        )?;
        api.market_projection_available = false;
        Ok(api)
    }

    /// Consume an owner-issued historical view; any failed replacement leaves
    /// public reads unavailable. Auth/protected writes keep their own owners.
    pub fn install_public_read_view(
        &mut self,
        view: ApprovedImmutableReadView,
        store: &mut Store,
    ) -> Result<(), ApiError> {
        self.withdraw_public_read_view();
        let edge = self.public_edge.as_ref().ok_or(ApiError::Binding)?;
        if edge.binding != view.chain_binding() {
            return Err(ApiError::Binding);
        }
        store
            .verify_public_read_view(&view)
            .map_err(|_| ApiError::Coverage)?;
        self.public_read_view = Some(view);
        Ok(())
    }

    fn withdraw_public_read_view(&mut self) {
        self.withdraw_public_read_view_in(false);
    }
    fn withdraw_public_read_view_in(&mut self, owned: bool) {
        if owned || self.public_edge.is_some() || self.owned_public_read_view.is_some() {
            self.public_read_view = None;
            self.owned_public_read_view = None;
            let state = self
                .financial
                .get_mut()
                .unwrap_or_else(|poison| poison.into_inner());
            state.current = None; // Cleanup cannot erase an established typed cause.
            self.shares
                .get_mut()
                .unwrap_or_else(|poison| poison.into_inner())
                .clear();
        }
    }

    fn public_read_response(&self, path: &str, cors: bool, store: Option<&mut Store>) -> Vec<u8> {
        let response = (|| -> Result<&[u8], u16> {
            let view = self.public_read_view.as_ref().ok_or(503u16)?;
            let store = store.ok_or(503u16)?;
            let edge = self.public_edge.as_ref().ok_or(503u16)?;
            if edge.binding != view.chain_binding() {
                return Err(503);
            }
            store.verify_public_read_view(view).map_err(|_| 503u16)?;
            if path == "/health" {
                return Ok(view.health_json());
            }
            if path == "/markets" && self.market_projection_available {
                return Ok(view.markets_json());
            }
            // This cut has no preparation/terminal/index or current-chain proof.
            // Catalogue DTOs, social consent, financial pages, positions, shares
            // and current-source/lifecycle status never fall back to live caches.
            if path.starts_with("/v1/demo/runs/")
                && !path.contains("/markets/")
                && !path.contains("/intents/")
            {
                let run = demo_run_id(path, false)?;
                if run != view.run_id() {
                    return Err(404);
                }
                return Ok(view.run_json());
            }
            Err(503)
        })();
        match response {
            Ok(body) => self.wire(200, body, cors, false, path),
            Err(status) => self.problem_wire(status, cors),
        }
    }

    pub fn replace_indexer_health(&mut self, health: &Value) -> Result<(), ApiError> {
        self.withdraw_public_read_view();
        self.cache.health = bounded_json(health)?;
        Ok(())
    }

    pub fn with_financial_model(mut self, model: FinancialReadModel) -> Self {
        self.withdraw_public_read_view();
        self.financial = Mutex::new(FinancialReadState {
            current: Some((model, ReadSnapshotCache::default())),
            refusal: FinancialRefusal::Unavailable,
        });
        self.shares
            .get_mut()
            .unwrap_or_else(|poison| poison.into_inner())
            .clear();
        self
    }

    pub fn replace_financial_model(&mut self, model: FinancialReadModel) -> Result<(), ApiError> {
        self.withdraw_public_read_view();
        let state = self.financial.get_mut().map_err(|_| ApiError::Projection)?;
        let same = state
            .current
            .as_ref()
            .is_some_and(|(current, _)| current.same_analytics_binding(&model));
        if same {
            state.current.as_mut().ok_or(ApiError::Projection)?.0 = model;
        } else {
            state.current = Some((model, ReadSnapshotCache::default()));
            self.shares
                .get_mut()
                .map_err(|_| ApiError::Projection)?
                .clear();
        }
        state.refusal = FinancialRefusal::Unavailable;
        Ok(())
    }

    /// Withdraw an unproved current view while leaving durable history intact.
    pub fn clear_financial_model(&mut self) {
        self.clear_financial_model_in(FinancialRefusal::Unavailable);
    }
    pub(crate) fn clear_integrity_financial_model(&mut self) {
        self.clear_financial_model_in(FinancialRefusal::IntegrityIncident);
    }
    fn clear_financial_model_in(&mut self, refusal: FinancialRefusal) {
        self.withdraw_public_read_view();
        let state = self
            .financial
            .get_mut()
            .unwrap_or_else(|poison| poison.into_inner());
        if state.refusal != FinancialRefusal::IntegrityIncident {
            state.refusal = refusal;
        }
        state.current = None;
        self.shares
            .get_mut()
            .unwrap_or_else(|poison| poison.into_inner())
            .clear();
    }

    /// Pure admission for one exact, credential-free canonical HTTP origin.
    pub fn validate_web_origin(origin: &str) -> Result<(), ApiError> {
        let authority = origin.strip_prefix("http://").ok_or(ApiError::Address)?;
        let address = Self::validate_bind(authority)?;
        if address.port() == 0 || origin != format!("http://{address}") {
            return Err(ApiError::Address);
        }
        Ok(())
    }
    pub fn bind_browser(
        address: &str,
        cache: ProjectionCache,
        origin: &str,
    ) -> Result<Self, ApiError> {
        Self::validate_web_origin(origin)?;
        let mut api = Self::bind(address, cache)?;
        api.browser_origin = Some(origin.to_owned());
        Ok(api)
    }
    /// Freeze server policy once; every auth request gets a short Store operation.
    pub fn bind_wallet_auth(
        address: &str,
        cache: ProjectionCache,
        origin: &str,
        store_path: impl AsRef<Path>,
    ) -> Result<Self, ApiError> {
        Self::validate_bind(address)?;
        Self::validate_web_origin(origin)?;
        let path = store_path.as_ref().to_path_buf();
        let store = Store::open(&path).map_err(|_| ApiError::Binding)?;
        let mut api = Self::bind_wallet_auth_with_store(address, cache, origin, &store)?;
        drop(store);
        api.wallet_auth.as_mut().ok_or(ApiError::Binding)?.path = Some(path);
        Ok(api)
    }
    /// Borrowed adapter: no open, transaction or writer lease is retained here.
    pub fn bind_wallet_auth_with_store(
        address: &str,
        cache: ProjectionCache,
        origin: &str,
        store: &Store,
    ) -> Result<Self, ApiError> {
        Self::validate_bind(address)?;
        Self::validate_web_origin(origin)?;
        let policy = ServerAuthPolicy::from_store(origin, store).map_err(|_| ApiError::Binding)?;
        let mut api = Self::bind_browser(address, cache, origin)?;
        api.wallet_auth = Some(WalletAuth {
            policy,
            path: None,
            binding: store
                .chain_binding()
                .map_err(|_| ApiError::Binding)?
                .ok_or(ApiError::Binding)?,
        });
        Ok(api)
    }
    /// Enable only comparison readiness for an explicit container runtime.
    /// The manifest/run pair is DATA; Store still validates every response.
    pub fn with_container_readiness(
        mut self,
        run_id: u64,
        manifest: Manifest,
    ) -> Result<Self, ApiError> {
        if run_id == 0 {
            return Err(ApiError::Binding);
        }
        self.container_readiness = Some((run_id, manifest));
        Ok(self)
    }
    pub fn replace_cache(&mut self, cache: ProjectionCache) {
        self.withdraw_public_read_view();
        self.cache = cache;
        self.market_projection_available = true;
    }
    /// Explicit synthetic port admission; requests cannot supply provider config.
    pub fn with_social_x(
        mut self,
        client_id: &str,
        redirect_uri: &str,
        provider: Box<dyn XProvider + Send>,
    ) -> Result<Self, ApiError> {
        let config = OAuthConfig::new(client_id, redirect_uri).map_err(|_| ApiError::Binding)?;
        self.social_x = Some(SocialX {
            protocol: XLinkProtocol::new(config, 64).map_err(|_| ApiError::Bounds)?,
            redirect_uri: redirect_uri.to_owned(),
            provider: Mutex::new(provider),
        });
        Ok(self)
    }
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    // One header/framing owner for pure tests and both socket adapters.
    fn parse_head<'a>(&self, bytes: &'a [u8]) -> Result<RequestHead<'a>, u16> {
        if bytes.len() > header_limit(bytes) {
            return Err(431);
        }
        if !bytes.is_ascii() || !bytes.ends_with(b"\r\n\r\n") {
            return Err(400);
        }
        let text = std::str::from_utf8(&bytes[..bytes.len() - 4]).map_err(|_| 400u16)?;
        let mut lines = text.split("\r\n");
        let request_line = lines.next().ok_or(400u16)?;
        if request_line.bytes().any(|byte| byte < 32 || byte == 127) {
            return Err(400);
        }
        let mut first = request_line.split(' ');
        let method = first.next().ok_or(400u16)?;
        let path = first.next().ok_or(400u16)?;
        if first.next() != Some("HTTP/1.1")
            || first.next().is_some()
            || !path.starts_with('/')
            || (path.contains('?') && !is_financial_path(path) && !path.starts_with("/v1/share/"))
            || path.contains('#')
        {
            return Err(400);
        }
        let mut headers = BTreeMap::new();
        for line in lines {
            let (name, value) = line.split_once(':').ok_or(400u16)?;
            if name.is_empty()
                || !name.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')
                || value.bytes().any(|b| b < 32 || b == 127)
            {
                return Err(400);
            }
            let name = name.to_ascii_lowercase();
            let value = value.trim_matches(' ');
            if headers.insert(name, value).is_some() {
                return Err(400);
            }
        }
        if headers.contains_key("transfer-encoding") {
            return Err(400);
        }
        let host = *headers.get("host").ok_or(400u16)?;
        let bound = self.local_addr().map_err(|_| 400u16)?;
        let literal = if bound.is_ipv4() {
            "127.0.0.1"
        } else {
            "[::1]"
        };
        if let Some(edge) = &self.public_edge {
            let local_rehearsal = Self::validate_bind(&bound.to_string()).is_ok()
                && (host == literal || host == bound.to_string());
            if host != edge.authority && !local_rehearsal {
                return Err(400);
            }
        } else {
            if (host != literal && host.parse::<SocketAddr>().ok() != Some(bound))
                || (self.browser_origin.is_some() && host != literal && host != bound.to_string())
            {
                return Err(400);
            }
        }
        let length = headers
            .get("content-length")
            .map(|value| canonical_length(value))
            .transpose()?
            .unwrap_or(0);
        if self.container_readiness.is_some()
            && bytes
                .len()
                .checked_add(length)
                .is_none_or(|total| total > 16_384)
        {
            return Err(413);
        }
        if is_protected_path(path) && length > MAX_AUTH_BODY_BYTES {
            return Err(413);
        }
        Ok(RequestHead {
            method,
            path,
            headers,
            length,
        })
    }
    fn browser_metadata(&self, head: &RequestHead<'_>, required: bool) -> Result<(), u16> {
        let origin = self.browser_origin.as_deref().ok_or(400u16)?;
        if head.headers.get("origin") != Some(&origin) {
            return Err(400);
        }
        let site = if let Some(edge) = &self.public_edge {
            if origin == edge.origin {
                "same-origin"
            } else {
                "cross-site"
            }
        } else {
            let origin_address: SocketAddr = origin
                .strip_prefix("http://")
                .ok_or(400u16)?
                .parse()
                .map_err(|_| 400u16)?;
            if origin_address.ip() == self.local_addr().map_err(|_| 400u16)?.ip() {
                "same-site"
            } else {
                "cross-site"
            }
        };
        for (name, expected) in [
            ("sec-fetch-mode", "cors"),
            ("sec-fetch-dest", "empty"),
            ("sec-fetch-site", site),
        ] {
            // Distinct HTTPS origins may share an effective site. This metadata
            // does not confer authority; the exact configured Origin does.
            let public_same_site = name == "sec-fetch-site"
                && self.public_edge.is_some()
                && site == "cross-site"
                && head.headers.get(name) == Some(&"same-site");
            if (required || head.headers.contains_key(name))
                && head.headers.get(name) != Some(&expected)
                && !public_same_site
            {
                return Err(400);
            }
        }
        if head
            .headers
            .get("referer")
            .is_some_and(|value| *value != format!("{origin}/"))
        {
            return Err(400);
        }
        Ok(())
    }
    fn admit(&self, head: &RequestHead<'_>) -> Result<Route, u16> {
        if !is_protected_path(head.path) {
            if head.path.starts_with("/v1/auth") {
                return Err(404);
            }
            if head.method != "GET" {
                return Err(405);
            }
            if !(matches!(head.path, "/markets" | "/health")
                || (head.path == "/health/container" && self.container_readiness.is_some()))
                && !is_financial_path(head.path)
                && !is_social_read(head.path)
                && !is_demo_read(head.path)
            {
                return Err(if head.path.starts_with("/v1/demo") {
                    404
                } else {
                    400
                });
            }
            for (name, value) in &head.headers {
                if self.browser_origin.is_some() && value.is_empty() {
                    return Err(400);
                }
                match name.as_str() {
                    "host" | "accept" | "user-agent" | "connection" => (),
                    "content-length" if *value == "0" => (),
                    "origin" | "sec-fetch-mode" | "sec-fetch-dest" | "sec-fetch-site"
                    | "accept-encoding" | "accept-language" | "sec-ch-ua" | "sec-ch-ua-mobile"
                    | "sec-ch-ua-platform" | "referer"
                        if self.browser_origin.is_some() =>
                    {
                        ()
                    }
                    "cache-control" | "pragma"
                        if self.browser_origin.is_some() && browser_cache_header(name, value) =>
                    {
                        ()
                    }
                    _ => return Err(400),
                }
            }
            let browser = head.headers.keys().any(|name| {
                matches!(
                    name.as_str(),
                    "origin"
                        | "sec-fetch-mode"
                        | "sec-fetch-dest"
                        | "sec-fetch-site"
                        | "referer"
                        | "sec-ch-ua"
                        | "sec-ch-ua-mobile"
                        | "sec-ch-ua-platform"
                        | "accept-encoding"
                        | "accept-language"
                        | "cache-control"
                        | "pragma"
                )
            });
            if browser {
                self.browser_metadata(head, true)?;
            }
            return Ok(Route::Read(browser));
        }
        if self.wallet_auth.is_none() {
            return Err(
                if is_social_mutation(head.path) || is_demo_mutation(head.path) {
                    503
                } else {
                    404
                },
            );
        }
        if is_demo_mutation(head.path) && self.demo_control.is_none() {
            return Err(503);
        }
        if is_demo_mutation(head.path) && head.path.contains("/intents/") {
            let (_, _, suffix) = demo_lifecycle_path(head.path)?;
            if !matches!(suffix, "prepare" | "submit") {
                return Err(404);
            }
        }
        let own_profile_read = head.method == "GET" && head.path == "/v1/profile";
        let preparation_read = head.method == "GET" && is_authenticated_demo_read(head.path);
        if !matches!(head.method, "POST" | "OPTIONS") && !own_profile_read && !preparation_read {
            return Err(405);
        }
        let preflight = head.method == "OPTIONS";
        let browser = head.headers.contains_key("origin");
        for (name, value) in &head.headers {
            if value.is_empty() {
                return Err(400);
            }
            match name.as_str() {
                "host" | "content-length" | "accept" | "user-agent" | "accept-encoding"
                | "accept-language" => (),
                "connection" if matches!(*value, "close" | "keep-alive") => (),
                "origin" | "sec-fetch-mode" => (),
                "sec-fetch-dest" | "sec-fetch-site" | "referer" | "sec-ch-ua"
                | "sec-ch-ua-mobile" | "sec-ch-ua-platform"
                    if browser =>
                {
                    ()
                }
                "cache-control" | "pragma" if browser && browser_cache_header(name, value) => (),
                "content-type" if !preflight && *value == "application/json" => (),
                "authorization"
                    if !preflight
                        && (head.path == "/v1/auth/logout"
                            || is_social_mutation(head.path)
                            || is_demo_mutation(head.path)
                            || is_authenticated_demo_read(head.path)) =>
                {
                    ()
                }
                "access-control-request-method" | "access-control-request-headers" if preflight => {
                    ()
                }
                _ => return Err(400),
            }
        }
        if preflight {
            self.browser_metadata(head, false)?;
            let requested_method = head.headers.get("access-control-request-method");
            let get_profile = head.path == "/v1/profile" && requested_method == Some(&"GET");
            let get_preparation =
                is_authenticated_demo_read(head.path) && requested_method == Some(&"GET");
            let get_read = get_profile || get_preparation;
            if head.length != 0
                || (!get_read
                    && (requested_method != Some(&"POST") || is_authenticated_demo_read(head.path)))
            {
                return Err(400);
            }
            let values = head
                .headers
                .get("access-control-request-headers")
                .ok_or(400u16)?;
            let requested: Vec<_> = values
                .split(',')
                .map(|v| v.trim().to_ascii_lowercase())
                .collect();
            let allowed = (get_read && requested == ["authorization"])
                || (!get_read
                    && !is_authenticated_demo_read(head.path)
                    && (requested == ["content-type"]
                        || ((head.path == "/v1/auth/logout"
                            || is_social_mutation(head.path)
                            || is_demo_mutation(head.path))
                            && (requested == ["authorization", "content-type"]
                                || requested == ["content-type", "authorization"]))));
            if !allowed {
                return Err(400);
            }
            return Ok(Route::Preflight);
        }
        if is_authenticated_demo_read(head.path) {
            if is_buy_quote_read(head.path) || is_claim_quote_read(head.path) {
                demo_user_quote_path(
                    head.path,
                    if is_buy_quote_read(head.path) {
                        "buy"
                    } else {
                        "claim"
                    },
                )?;
            } else {
                demo_user_preparation_path(head.path)?;
            }
            if head.method != "GET" {
                return Err(405);
            }
            if head.length != 0 {
                return Err(400);
            }
            if browser {
                self.browser_metadata(head, true)?;
            }
            return Ok(Route::Read(browser));
        }
        if own_profile_read {
            if head.length != 0 || head.headers.contains_key("content-type") {
                return Err(400);
            }
        } else if !head.headers.contains_key("content-length")
            || head.headers.get("content-type") != Some(&"application/json")
        {
            return Err(400);
        }
        if browser {
            self.browser_metadata(head, true)?;
        } else if head
            .headers
            .get("sec-fetch-mode")
            .is_some_and(|mode| *mode != "cors")
        {
            return Err(400);
        }
        Ok(if is_demo_mutation(head.path) {
            Route::Demo(browser)
        } else if is_social_mutation(head.path) {
            Route::Social(browser)
        } else {
            Route::Auth(browser)
        })
    }
    fn auth_input<'a>(&self, head: &RequestHead<'a>, body: &[u8]) -> Result<AuthInput<'a>, u16> {
        match head.path {
            "/v1/auth/challenge" => {
                let value: ChallengeInput = serde_json::from_slice(body).map_err(|_| 400u16)?;
                Ok(AuthInput::Challenge(public_key(&value.wallet)?))
            }
            "/v1/auth/verify" => {
                let value: VerifyInput = serde_json::from_slice(body).map_err(|_| 400u16)?;
                if value.challenge_id.len() != 64
                    || !value
                        .challenge_id
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    || value.signature_type != "ed25519"
                {
                    return Err(400);
                }
                let account = public_key(&value.account)?;
                let message = decoded(&value.signed_message, 4096)?;
                let signature = decoded(&value.signature, 64)?
                    .try_into()
                    .map_err(|_| 400u16)?;
                Ok(AuthInput::Verify {
                    challenge_id: value.challenge_id,
                    account,
                    message,
                    signature,
                })
            }
            "/v1/auth/logout" => {
                let _: LogoutInput = serde_json::from_slice(body).map_err(|_| 400u16)?;
                let authorization = head.headers.get("authorization").ok_or(401u16)?;
                let bearer = authorization
                    .strip_prefix("Bearer ")
                    .filter(|value| !value.is_empty() && !value.contains(' '))
                    .ok_or(400u16)?;
                Ok(AuthInput::Logout(bearer))
            }
            _ => Err(404),
        }
    }
    fn execute_auth(
        &self,
        input: AuthInput<'_>,
        store: &mut Store,
        now: u64,
    ) -> Result<Vec<u8>, u16> {
        let policy = &self.wallet_auth.as_ref().ok_or(404u16)?.policy;
        let value = match input {
            AuthInput::Challenge(wallet) => {
                let challenge = store
                    .auth_challenge(policy, wallet, now)
                    .map_err(auth_status)?;
                json!({"schema_version":1,"challenge_id":hex(&challenge.nonce()),"wallet":bs58::encode(challenge.wallet()).into_string(),"domain":challenge.domain(),"audience":challenge.audience(),"origin":challenge.origin(),"genesis":bs58::encode(challenge.genesis()).into_string(),"program":bs58::encode(challenge.program()).into_string(),"issued_at":challenge.issued_at().to_string(),"expires_at":challenge.expires_at().to_string(),"resources":resources(challenge.resources()),"message":challenge.message()})
            }
            AuthInput::Verify {
                challenge_id,
                account,
                message,
                signature,
            } => {
                let proof = VerifyProof {
                    challenge_id: &challenge_id,
                    account,
                    signed_message: &message,
                    signature: &signature,
                    signature_type: "ed25519",
                };
                let grant = store
                    .auth_verify(policy, &proof, now)
                    .map_err(auth_status)?;
                let principal = grant.principal();
                json!({"schema_version":1,"token":grant.token(),"wallet":principal.wallet().to_string(),"session_binding":hex(&principal.session_binding()),"session_version":principal.session_version().to_string(),"expires_at":principal.expires_at().to_string(),"resources":resources(grant.resources())})
            }
            AuthInput::Logout(bearer) => {
                store
                    .logout_wallet(policy, bearer, now)
                    .map_err(auth_status)?;
                json!({"schema_version":1,"logged_out":true})
            }
        };
        serde_json::to_vec(&value).map_err(|_| 503)
    }
    fn auth_body(
        &self,
        head: &RequestHead<'_>,
        body: &[u8],
        store: Option<&mut Store>,
    ) -> Result<Vec<u8>, u16> {
        // Decode and validate every field before opening the writer or selecting now.
        let input = self.auth_input(head, body)?;
        let now = trusted_now()?;
        if let Some(store) = store {
            return self.execute_auth(input, store, now);
        }
        let path = self
            .wallet_auth
            .as_ref()
            .and_then(|auth| auth.path.as_ref())
            .ok_or(503u16)?;
        let mut store = Store::open(path).map_err(|_| 503u16)?;
        self.execute_auth(input, &mut store, now)
    }

    fn social_input(&self, head: &RequestHead<'_>, body: &[u8]) -> Result<SocialInput, u16> {
        if head.method == "GET" && head.path == "/v1/profile" {
            if !body.is_empty() {
                return Err(400);
            }
            return Ok(SocialInput::ReadProfile);
        }
        match head.path {
            "/v1/profile/create" => {
                let _: LogoutInput = serde_json::from_slice(body).map_err(|_| 400u16)?;
                Ok(SocialInput::Create)
            }
            "/v1/profile" => {
                let value: ProfileInput = serde_json::from_slice(body).map_err(|_| 400u16)?;
                let display = match value.display_name {
                    Value::Null => None,
                    Value::String(value) => Some(value),
                    _ => return Err(400),
                };
                Ok(SocialInput::Profile {
                    version: canonical_decimal(&value.expected_version)?,
                    display,
                })
            }
            "/v1/privacy" => {
                let value: PrivacyInput = serde_json::from_slice(body).map_err(|_| 400u16)?;
                Ok(SocialInput::Privacy {
                    version: canonical_decimal(&value.expected_version)?,
                    consent: ProfileConsent {
                        reveal_open_positions: value.reveal_open_positions,
                        x_public_link: value.x_public_link,
                    },
                })
            }
            "/v1/x/unlink" => {
                let value: UnlinkInput = serde_json::from_slice(body).map_err(|_| 400u16)?;
                Ok(SocialInput::Unlink {
                    version: canonical_decimal(&value.expected_version)?,
                })
            }
            "/v1/x/begin" => {
                let value: XBeginInput = serde_json::from_slice(body).map_err(|_| 400u16)?;
                if !value.express_public_link_consent {
                    return Err(400);
                }
                Ok(SocialInput::Begin)
            }
            "/v1/x/callback" => {
                let value: XCallbackInput = serde_json::from_slice(body).map_err(|_| 400u16)?;
                if value.state.len() != 43
                    || !value
                        .state
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                {
                    return Err(400);
                }
                let code = match value.code {
                    Value::Null => None,
                    // The protocol validates strings after atomically consuming
                    // state; transport only owns the closed JSON field type.
                    Value::String(value) => Some(value),
                    _ => return Err(400),
                };
                Ok(SocialInput::Callback {
                    state: value.state,
                    code,
                })
            }
            _ => Err(404),
        }
    }
    fn social_bearer<'a>(&self, head: &RequestHead<'a>) -> Result<&'a str, u16> {
        head.headers
            .get("authorization")
            .ok_or(401u16)?
            .strip_prefix("Bearer ")
            .filter(|value| !value.is_empty() && !value.contains(' '))
            .ok_or(400u16)
    }
    fn execute_social(
        &self,
        input: SocialInput,
        head: &RequestHead<'_>,
        store: &mut Store,
    ) -> Result<Vec<u8>, u16> {
        let policy = &self.wallet_auth.as_ref().ok_or(503u16)?.policy;
        let now = trusted_now()?;
        if matches!(&input, SocialInput::ReadProfile) && !head.headers.contains_key("authorization")
        {
            return Err(401);
        }
        let principal = self.social_bearer(head).and_then(|bearer| {
            store
                .authenticate_wallet(policy, bearer, now)
                .map_err(auth_status)
        });
        // Consuming happens before refusing a stale/logout principal. There is
        // no SQL transaction during the provider call and no code reuse after it.
        if let SocialInput::Callback { state, code } = input {
            let x = self.social_x.as_ref().ok_or(503u16)?;
            let current = principal
                .as_ref()
                .ok()
                .map(|principal| store.verified_social_x_binding(policy, principal, auth_clock));
            let callback = match code {
                Some(code) => Callback::authorized(&state, &x.redirect_uri, &code),
                None => Callback::denied(&state, &x.redirect_uri),
            };
            let pending = x.protocol.consume_callback(
                callback,
                current.as_ref().and_then(|value| value.as_ref().ok()),
                now,
            );
            let principal = principal?;
            current.ok_or(401u16)?.map_err(auth_status)?;
            let pending = pending.map_err(x_status)?;
            let completed = {
                let mut provider = x.provider.lock().map_err(|_| 503u16)?;
                pending.exchange(&mut **provider).map_err(|_| 503u16)?
            };
            let current = store
                .verified_social_x_binding(policy, &principal, auth_clock)
                .map_err(auth_status)?;
            let prepared = completed
                .prepare_commit(Some(&current), trusted_now()?)
                .map_err(x_status)?;
            let profile = store
                .commit_verified_social_x(policy, &principal, &prepared, auth_clock)
                .map_err(auth_status)?;
            return serde_json::to_vec(&profile_value(&profile)).map_err(|_| 503u16);
        }
        let principal = principal?;
        let value = match input {
            SocialInput::ReadProfile => profile_value(
                &store
                    .read_verified_social_profile(policy, &principal, auth_clock)
                    .map_err(auth_status)?
                    .ok_or(404u16)?,
            ),
            SocialInput::Create => profile_value(
                &store
                    .create_verified_social_profile(policy, &principal, auth_clock)
                    .map_err(auth_status)?,
            ),
            SocialInput::Profile { version, display } => profile_value(
                &store
                    .update_verified_social_profile(
                        policy,
                        &principal,
                        version,
                        display.as_deref(),
                        auth_clock,
                    )
                    .map_err(auth_status)?,
            ),
            SocialInput::Privacy { version, consent } => profile_value(
                &store
                    .update_verified_social_consent(
                        policy, &principal, version, consent, auth_clock,
                    )
                    .map_err(auth_status)?,
            ),
            SocialInput::Unlink { version } => profile_value(
                &store
                    .unlink_verified_social_x(policy, &principal, version, auth_clock)
                    .map_err(auth_status)?,
            ),
            SocialInput::Begin => {
                let x = self.social_x.as_ref().ok_or(503u16)?;
                let binding = store
                    .verified_social_x_binding(policy, &principal, auth_clock)
                    .map_err(auth_status)?;
                let begin = x
                    .protocol
                    .begin(&binding, trusted_now()?, &mut OsRandomSource)
                    .map_err(x_status)?;
                json!({"state":begin.state(),"authorization_url":begin.authorization_url(),"evidence_class":"simulated"})
            }
            SocialInput::Callback { .. } => unreachable!(),
        };
        serde_json::to_vec(&value).map_err(|_| 503u16)
    }
    fn social_body(
        &self,
        head: &RequestHead<'_>,
        body: &[u8],
        store: Option<&mut Store>,
    ) -> Result<Vec<u8>, u16> {
        let input = self.social_input(head, body)?;
        if let Some(store) = store {
            return self.execute_social(input, head, store);
        }
        let path = self
            .wallet_auth
            .as_ref()
            .and_then(|auth| auth.path.as_ref())
            .ok_or(503u16)?;
        let mut store = Store::open(path).map_err(|_| 503u16)?;
        self.execute_social(input, head, &mut store)
    }
    fn public_profile(&self, store: &Store, wallet: [u8; 32]) -> Result<PublicProfile, u16> {
        Ok(store
            .social_profile(wallet)
            .map_err(|_| 503u16)?
            .ok_or(404u16)?
            .public())
    }
    fn social_read_in(&self, path: &str, store: &Store) -> Result<Vec<u8>, u16> {
        if let Some(wallet) = path.strip_prefix("/v1/profiles/") {
            let profile = self.public_profile(store, public_key(wallet)?.to_bytes())?;
            return serde_json::to_vec(&json!({"schema_version":2,"wallet":bs58::encode(profile.wallet).into_string(),"display_name":profile.display_name,"version":profile.version.to_string(),"x_link":x_observation(profile.x_link.as_ref())})).map_err(|_| 503u16);
        }
        let (wallet, selection, requested_id, financial_id) = share_query(path)?;
        // Optional metadata is fenced independently of canonical public financial rows.
        // Absence differs from version0 and storage failure is never absence.
        let profile = store
            .social_profile(wallet)
            .map_err(|_| 503u16)?
            .map(|value| value.public());
        let now = trusted_now()?;
        let context = format!(
            "{}/{}/{:?}",
            bs58::encode(wallet).into_string(),
            hex(&selection.market_id),
            selection.period
        );
        let mut shares = self.shares.lock().map_err(|_| 503u16)?;
        shares.retain(|_, value| now < value.expires_at);
        // Preserve the existing shares -> financial lock order on both paths.
        // The current model validates binding; financial content stays pinned.
        let state = &self.financial;
        let mut state = state.lock().map_err(|_| 503u16)?;
        let (current_model, snapshots) = state.current.as_mut().ok_or(503u16)?;
        if let Some(id) = requested_id {
            let entry = shares.get(&format!("{context}/{id}")).ok_or(400u16)?;
            let card = entry
                .snapshot
                .render_public(wallet, profile.as_ref(), now)
                .map_err(|_| 400u16)?;
            if financial_id.is_some_and(|id| id != card.metadata.financial_snapshot_id) {
                return Err(400);
            }
            // Continuations may omit financial_snapshot; the card's original
            // root still needs the same wallet, period, expiry and binding checks.
            snapshots
                .wallet_analytics_root(
                    current_model,
                    &card.metadata.financial_snapshot_id,
                    wallet,
                    selection.period,
                    now,
                )
                .map_err(|_| 400u16)?;
            return serde_json::to_vec(&json!({"metadata":card.metadata,"html":card.html}))
                .map_err(|_| 503u16);
        }
        let financial_id = financial_id.ok_or(400u16)?;
        let (model, root_expires_at) = snapshots
            .wallet_analytics_root(current_model, financial_id, wallet, selection.period, now)
            .map_err(|_| 400u16)?;
        let snapshot =
            ShareSnapshot::pin_public(&model, snapshots, wallet, profile.as_ref(), selection, now)
                .and_then(|snapshot| {
                    snapshot.bind_financial_snapshot(financial_id, root_expires_at)
                })
                .map_err(|_| 503u16)?;
        let card = snapshot
            .render_public(wallet, profile.as_ref(), now)
            .map_err(|_| 503u16)?;
        let key = format!("{context}/{}", card.metadata.snapshot_id);
        let expires_at = canonical_decimal(&card.metadata.expires_at)?;
        let body = serde_json::to_vec(&json!({"metadata":card.metadata,"html":card.html}))
            .map_err(|_| 503u16)?;
        if body.len() > MAX_SHARE_BYTES {
            return Err(503);
        }
        shares.remove(&key);
        while shares.len() >= MAX_SHARE_ENTRIES
            || shares.values().map(|value| value.bytes).sum::<usize>() + body.len()
                > MAX_SHARE_BYTES
        {
            let oldest = shares.keys().next().cloned().ok_or(503u16)?;
            shares.remove(&oldest);
        }
        shares.insert(
            key,
            CachedShare {
                snapshot,
                expires_at,
                bytes: body.len(),
            },
        );
        Ok(body)
    }
    fn social_read(&self, path: &str, store: Option<&mut Store>) -> Result<Vec<u8>, u16> {
        if let Some(store) = store {
            return self.social_read_in(path, store);
        }
        let path_db = self
            .wallet_auth
            .as_ref()
            .and_then(|auth| auth.path.as_ref())
            .ok_or(503u16)?;
        let store = Store::open(path_db).map_err(|_| 503u16)?;
        self.social_read_in(path, &store)
    }
    fn wire(&self, status: u16, body: &[u8], cors: bool, preflight: bool, path: &str) -> Vec<u8> {
        self.wire_with_preflight_method(status, body, cors, preflight, path, None)
    }
    fn wire_with_preflight_method(
        &self,
        status: u16,
        body: &[u8],
        cors: bool,
        preflight: bool,
        path: &str,
        preflight_method: Option<&str>,
    ) -> Vec<u8> {
        let label = match status {
            200 => "OK",
            204 => "No Content",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            409 => "Conflict",
            413 => "Payload Too Large",
            431 => "Request Header Fields Too Large",
            _ => "Service Unavailable",
        };
        let mut headers = String::new();
        if cors {
            if let Some(origin) = self.browser_origin.as_deref() {
                headers = format!("Access-Control-Allow-Origin: {origin}\r\nVary: Origin\r\n");
            }
            if preflight {
                let allowed = if path == "/v1/auth/logout"
                    || is_social_mutation(path)
                    || is_demo_mutation(path)
                {
                    "content-type,authorization"
                } else {
                    "content-type"
                };
                let (methods, allowed) = if is_authenticated_demo_read(path) {
                    ("GET", "authorization")
                } else if path == "/v1/profile" {
                    (
                        "GET, POST",
                        if preflight_method == Some("GET") {
                            "authorization"
                        } else {
                            allowed
                        },
                    )
                } else {
                    ("POST", allowed)
                };
                headers.push_str(&format!("Access-Control-Allow-Methods: {methods}\r\nAccess-Control-Allow-Headers: {allowed}\r\n"));
            }
        }
        let mut response=format!("HTTP/1.1 {status} {label}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n{headers}\r\n",body.len()).into_bytes();
        response.extend_from_slice(body);
        response
    }
    fn refusal(&self, status: u16, cors: bool, public_method: bool) -> Vec<u8> {
        let category = match status {
            401 => "auth_refused",
            503 => "auth_unavailable",
            413 | 431 => "request_bounds",
            404 => "unsupported_route",
            405 if public_method => "read_only",
            405 => "unsupported_route",
            _ => "invalid_request",
        };
        self.wire(
            status,
            format!("{{\"error\":\"{category}\"}}").as_bytes(),
            cors,
            false,
            "",
        )
    }
    fn container_readiness_response(&self, cors: bool, store: Option<&mut Store>) -> Vec<u8> {
        let result = (|| -> Result<Vec<u8>, u16> {
            let (run_id, manifest) = self.container_readiness.as_ref().ok_or(503u16)?;
            let store = store.ok_or(503u16)?;
            let snapshot = store
                .container_readiness_snapshot(*run_id, manifest)
                .map_err(|_| 503u16)?;
            let bytes = serde_json::to_vec(&snapshot).map_err(|_| 503u16)?;
            if bytes.len() > 65_536 {
                return Err(503);
            }
            Ok(bytes)
        })();
        match result {
            Ok(bytes) => self.wire(200, &bytes, cors, false, "/health/container"),
            Err(status) => self.problem_wire(status, cors),
        }
    }
    fn dispatch(
        &self,
        head: &RequestHead<'_>,
        body: &[u8],
        route: Route,
        store: Option<&mut Store>,
    ) -> Vec<u8> {
        if body.len() != head.length {
            return self.refusal(400, false, false);
        }
        match route {
            Route::Read(cors) => {
                if head.path == "/health/container" && self.container_readiness.is_some() {
                    return self.container_readiness_response(cors, store);
                }
                if self.public_edge.is_some() {
                    return self.public_read_response(head.path, cors, store);
                }
                if is_demo_read(head.path) {
                    return match self.demo_read(head.path, store) {
                        Ok(body) => self.wire(200, &body, cors, false, head.path),
                        Err(status) => self.demo_refusal(status, cors),
                    };
                }
                if is_social_read(head.path) {
                    return match self.social_read(head.path, store) {
                        Ok(body) => self.wire(200, &body, cors, false, head.path),
                        Err(status) => self.refusal(status, cors, false),
                    };
                }
                if is_financial_path(head.path) {
                    return match self.financial_response(head.path) {
                        Ok(body) => self.wire(200, &body, cors, false, head.path),
                        Err(error) => self.financial_problem_wire(error, cors, head.path),
                    };
                }
                if head.path == "/markets" && !self.market_projection_available {
                    return self.refusal(503, cors, false);
                }
                self.wire(
                    200,
                    if head.path == "/health" {
                        self.cache.health_json()
                    } else {
                        self.cache.markets_json()
                    },
                    cors,
                    false,
                    head.path,
                )
            }
            Route::Preflight => self.wire_with_preflight_method(
                204,
                &[],
                true,
                true,
                head.path,
                head.headers.get("access-control-request-method").copied(),
            ),
            Route::Auth(cors) => match self.auth_body(head, body, store) {
                Ok(body) => self.wire(200, &body, cors, false, head.path),
                Err(status) => self.refusal(
                    status,
                    cors && (matches!(status, 401 | 503)
                        || (head.method == "GET" && head.path == "/v1/profile" && status == 404)),
                    false,
                ),
            },
            Route::Social(cors) => match self.social_body(head, body, store) {
                Ok(body) => self.wire(200, &body, cors, false, head.path),
                Err(status) => self.refusal(
                    status,
                    cors && (matches!(status, 401 | 503)
                        || (head.method == "GET" && head.path == "/v1/profile" && status == 404)),
                    false,
                ),
            },
            Route::Demo(cors) => match store
                .ok_or(503u16)
                .and_then(|store| self.execute_demo(head, body, store))
            {
                Ok(body) => self.wire(200, &body, cors, false, head.path),
                Err(status) => self.demo_refusal(status, cors),
            },
        }
    }
    fn response_core(&self, request: &[u8], store: Option<&mut Store>) -> Vec<u8> {
        self.response_core_dispatch(request, store, |head, body, route, store| {
            self.dispatch(head, body, route, store)
        })
    }
    fn response_core_dispatch<F>(
        &self,
        request: &[u8],
        store: Option<&mut Store>,
        dispatch: F,
    ) -> Vec<u8>
    where
        F: FnOnce(&RequestHead<'_>, &[u8], Route, Option<&mut Store>) -> Vec<u8>,
    {
        let Some(end) = request
            .windows(4)
            .position(|part| part == b"\r\n\r\n")
            .map(|end| end + 4)
        else {
            return self.refusal(
                if request.len() > header_limit(request) {
                    431
                } else {
                    400
                },
                false,
                false,
            );
        };
        let head = match self.parse_head(&request[..end]) {
            Ok(head) => head,
            Err(status) => return self.refusal(status, false, false),
        };
        let route = match self.admit(&head) {
            Ok(route) => route,
            Err(status) => return self.refusal(status, false, !is_auth_path(head.path)),
        };
        dispatch(&head, &request[end..], route, store)
    }
    pub fn response(&self, request: &[u8]) -> Vec<u8> {
        self.response_core(request, None)
    }
    pub fn response_with_store(&self, request: &[u8], store: &mut Store) -> Vec<u8> {
        self.response_core(request, Some(store))
    }

    pub(crate) fn remaining_owned_local_read(
        start: Instant,
        retained_pair: bool,
    ) -> io::Result<Duration> {
        // Ingress framing keeps REQUEST_TIMEOUT. A held Local Pair can complete
        // its verified read within the same finite local-client budget.
        if !retained_pair {
            return Self::remaining(start);
        }
        Duration::from_secs(60)
            .checked_sub(start.elapsed())
            .filter(|time| !time.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "local read deadline"))
    }
    fn remaining(start: Instant) -> io::Result<Duration> {
        REQUEST_TIMEOUT
            .checked_sub(start.elapsed())
            .filter(|time| !time.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "request deadline"))
    }
    fn read_frame(
        &self,
        stream: &mut TcpStream,
        start: Instant,
        store: Option<&mut Store>,
    ) -> io::Result<Vec<u8>> {
        self.read_frame_dispatch(stream, start, store, |head, body, route, store| {
            self.dispatch(head, body, route, store)
        })
    }
    fn read_frame_dispatch<F>(
        &self,
        stream: &mut TcpStream,
        start: Instant,
        store: Option<&mut Store>,
        dispatch: F,
    ) -> io::Result<Vec<u8>>
    where
        F: FnOnce(&RequestHead<'_>, &[u8], Route, Option<&mut Store>) -> Vec<u8>,
    {
        let mut bytes = Vec::with_capacity(MAX_AUTH_HEADER_BYTES + 1);
        let mut buffer = [0; 1024];
        let end = loop {
            if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                break end + 4;
            }
            if bytes.len() > header_limit(&bytes) {
                return Ok(self.refusal(431, false, false));
            }
            stream.set_read_timeout(Some(Self::remaining(start)?))?;
            let available = buffer.len().min(MAX_AUTH_HEADER_BYTES + 1 - bytes.len());
            let read = stream.read(&mut buffer[..available])?;
            if read == 0 {
                return Ok(self.refusal(400, false, false));
            }
            bytes.extend_from_slice(&buffer[..read]);
        };
        let head = match self.parse_head(&bytes[..end]) {
            Ok(head) => head,
            Err(status) => return Ok(self.refusal(status, false, false)),
        };
        let route = match self.admit(&head) {
            Ok(route) => route,
            Err(status) => return Ok(self.refusal(status, false, !is_auth_path(head.path))),
        };
        let mut body = bytes[end..].to_vec();
        if body.len() > head.length {
            return Ok(self.refusal(400, false, false));
        }
        while body.len() < head.length {
            stream.set_read_timeout(Some(Self::remaining(start)?))?;
            let available = buffer.len().min(head.length - body.len());
            let read = stream.read(&mut buffer[..available])?;
            if read == 0 {
                return Ok(self.refusal(400, false, false));
            }
            body.extend_from_slice(&buffer[..read]);
        }
        // Only observed/queued surplus can be refused without requiring browser EOF.
        stream.set_nonblocking(true)?;
        let surplus = stream.peek(&mut buffer[..1]);
        stream.set_nonblocking(false)?;
        match surplus {
            Ok(count) if count > 0 => return Ok(self.refusal(400, false, false)),
            Ok(_) => (),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => (),
            Err(error) => return Err(error),
        }
        Self::remaining(start)?;
        Ok(dispatch(&head, &body, route, store))
    }
    fn connection(&self, mut stream: TcpStream, store: Option<&mut Store>) -> io::Result<()> {
        let start = Instant::now();
        stream.set_nonblocking(false)?;
        let response = self
            .read_frame(&mut stream, start, store)
            .unwrap_or_else(|_| self.refusal(400, false, false));
        self.write_response(&mut stream, start, &response)
    }
    fn write_response(
        &self,
        stream: &mut TcpStream,
        start: Instant,
        response: &[u8],
    ) -> io::Result<()> {
        self.write_response_in(stream, start, response, false)
    }
    fn write_response_in(
        &self,
        stream: &mut TcpStream,
        start: Instant,
        response: &[u8],
        retained_pair: bool,
    ) -> io::Result<()> {
        // At deadline, a static refusal gets one immediate, nonblocking best-effort
        // write. No renewed read or write wait is permitted after the total budget.
        if let Ok(remaining) = Self::remaining_owned_local_read(start, retained_pair) {
            stream.set_write_timeout(Some(remaining))?;
            let mut written = 0;
            while written < response.len() {
                stream.set_write_timeout(Some(Self::remaining_owned_local_read(
                    start,
                    retained_pair,
                )?))?;
                let count = stream.write(&response[written..])?;
                if count == 0 {
                    return Err(io::Error::new(io::ErrorKind::WriteZero, "response closed"));
                }
                written += count;
            }
        } else {
            stream.set_nonblocking(true)?;
            let _ = stream.write(&response);
        }
        Ok(())
    }
    /// Client framing/deadline/write failures close one connection, not the listener.
    pub fn serve_one(&self) -> io::Result<()> {
        let (stream, _) = self.listener.accept()?;
        let _ = self.connection(stream, None);
        Ok(())
    }
    /// Poll one ready connection while the caller retains its own Store ownership.
    pub fn serve_ready_with_store(&self, store: &mut Store) -> io::Result<bool> {
        self.listener.set_nonblocking(true)?;
        let accepted = self.listener.accept();
        self.listener.set_nonblocking(false)?;
        match accepted {
            Ok((stream, _)) => {
                let _ = self.connection(stream, Some(store));
                Ok(true)
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(error) => Err(error),
        }
    }
    fn financial_response(&self, path: &str) -> Result<Vec<u8>, FinancialResponseError> {
        let bonus = is_bonus_records_path(path)
            .then(|| bonus_records_query(path))
            .transpose()?;
        let analytics = is_analytics_path(path)
            .then(|| analytics_query(path))
            .transpose()?;
        let financial = (analytics.is_none() && bonus.is_none())
            .then(|| financial_query(path))
            .transpose()?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| 503u16)?
            .as_secs();
        let mut state = self.financial.lock().map_err(|_| 503u16)?;
        let refusal = state.refusal;
        let (model, snapshots) = state.current.as_mut().ok_or(FinancialResponseError {
            status: 503,
            refusal,
        })?;
        let result = if let Some((market, wallet)) = bonus {
            model
                .wallet_bonus_records(market, wallet)
                .and_then(|records| {
                    serde_json::to_value(records)
                        .map_err(|_| crate::indexer::read_api::ReadApiError::Accounting)
                })
        } else if let Some((query, snapshot, cursor)) = analytics {
            let protocol = if path.starts_with("/v2/") {
                AnalyticsProtocol::V2
            } else {
                AnalyticsProtocol::V1
            };
            snapshots.analytics_query_versioned(model, &query, snapshot, cursor, now, protocol)
        } else {
            let (query, cursor) = financial.ok_or(400u16)?;
            snapshots.query(model, &query, cursor, now)
        };
        let body = match result {
            Ok(body) => body,
            Err(crate::indexer::read_api::ReadApiError::Integrity) => {
                state.current = None;
                state.refusal = FinancialRefusal::IntegrityIncident;
                drop(state);
                self.shares.lock().map_err(|_| 503u16)?.clear();
                return Err(FinancialResponseError {
                    status: 503,
                    refusal: FinancialRefusal::IntegrityIncident,
                });
            }
            Err(error) => {
                use crate::indexer::read_api::ReadApiError::*;
                return Err(match error {
                    InvalidLimit | InvalidQuery | InvalidCursor | CursorContext | ExpiredCursor => {
                        400u16.into()
                    }
                    _ => 503u16.into(),
                });
            }
        };
        serde_json::to_vec(&body).map_err(|_| 503u16.into())
    }
    fn unavailable_read_wire(&self, cors: bool, path: &str) -> Vec<u8> {
        if is_financial_path(path) {
            let refusal = self
                .financial
                .lock()
                .map(|state| state.refusal)
                .unwrap_or(FinancialRefusal::Unavailable);
            self.financial_problem_wire(
                FinancialResponseError {
                    status: 503,
                    refusal,
                },
                cors,
                path,
            )
        } else {
            self.problem_wire(503, cors)
        }
    }
    fn financial_problem_wire(
        &self,
        error: FinancialResponseError,
        cors: bool,
        path: &str,
    ) -> Vec<u8> {
        let code = (path.starts_with("/v2/") && is_analytics_path(path)).then_some(
            if error.status != 503 {
                "invalid_request"
            } else {
                match error.refusal {
                    FinancialRefusal::IntegrityIncident => "integrity_incident",
                    FinancialRefusal::Unavailable => "unavailable",
                }
            },
        );
        self.problem_wire_in(error.status, cors, code)
    }
    fn problem_wire(&self, status: u16, cors: bool) -> Vec<u8> {
        self.problem_wire_in(status, cors, None)
    }
    fn problem_wire_in(&self, status: u16, cors: bool, code: Option<&str>) -> Vec<u8> {
        let title = match status {
            400 => "Bad Request",
            404 => "Not Found",
            _ => "Service Unavailable",
        };
        let mut body = json!({"type":"about:blank","title":title,"status":status});
        if let Some(code) = code {
            body["code"] = Value::String(code.to_owned());
        }
        let body = serde_json::to_vec(&body).unwrap();
        let response = self.wire(status, &body, cors, false, "");
        String::from_utf8(response)
            .unwrap()
            .replacen(
                "Content-Type: application/json",
                "Content-Type: application/problem+json",
                1,
            )
            .into_bytes()
    }
    pub fn serve_ready(&self) -> io::Result<bool> {
        self.listener.set_nonblocking(true)?;
        let accepted = self.listener.accept();
        self.listener.set_nonblocking(false)?;
        match accepted {
            Ok((stream, _)) => {
                let _ = self.connection(stream, None);
                Ok(true)
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(e) => Err(e),
        }
    }
}

fn is_financial_path(path: &str) -> bool {
    let route = path.split_once('?').map_or(path, |(route, _)| route);
    is_analytics_path(path)
        || is_bonus_records_path(path)
        || matches!(route, "/v1/history" | "/v1/leaderboard")
        || (route.starts_with("/v1/wallets/") && route.ends_with("/portfolio"))
}
/// FP-064 rule-1 records, `/v1/wallets/{wallet}/bonus-records/{market}`; any
/// other shape under this prefix is refused by `bonus_records_query`.
fn is_bonus_records_path(path: &str) -> bool {
    let route = path.split_once('?').map_or(path, |(route, _)| route);
    route
        .strip_prefix("/v1/wallets/")
        .and_then(|rest| rest.split('/').nth(1))
        == Some("bonus-records")
}
/// (market, wallet) of a records path: no query, exact segments, canonical keys.
fn bonus_records_query(path: &str) -> Result<([u8; 32], [u8; 32]), u16> {
    if path.contains('?') {
        return Err(400);
    }
    let rest = path.strip_prefix("/v1/wallets/").ok_or(404u16)?;
    let [wallet, "bonus-records", market] = rest.split('/').collect::<Vec<_>>()[..] else {
        return Err(404);
    };
    Ok((
        public_key(market)?.to_bytes(),
        public_key(wallet)?.to_bytes(),
    ))
}
fn is_analytics_path(path: &str) -> bool {
    let route = path.split_once('?').map_or(path, |(route, _)| route);
    route.starts_with("/v1/market-analytics/")
        || route.starts_with("/v1/wallet-analytics/")
        || route.starts_with("/v2/market-analytics/")
        || route.starts_with("/v2/wallet-analytics/")
}
fn analytics_query(path: &str) -> Result<(AnalyticsQuery, Option<&str>, Option<&str>), u16> {
    let (route, text) = path.split_once('?').unwrap_or((path, ""));
    let root = if let Some(market) = route
        .strip_prefix("/v1/market-analytics/")
        .or_else(|| route.strip_prefix("/v2/market-analytics/"))
    {
        if market.len() != 64
            || !market
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(400);
        }
        let mut key = [0u8; 32];
        for (value, part) in key.iter_mut().zip(market.as_bytes().chunks_exact(2)) {
            *value = u8::from_str_radix(std::str::from_utf8(part).map_err(|_| 400u16)?, 16)
                .map_err(|_| 400u16)?;
        }
        AnalyticsRoot::Market(key)
    } else {
        AnalyticsRoot::Wallet(
            public_key(
                route
                    .strip_prefix("/v1/wallet-analytics/")
                    .or_else(|| route.strip_prefix("/v2/wallet-analytics/"))
                    .ok_or(404u16)?,
            )?
            .to_bytes(),
        )
    };
    let mut fields = BTreeMap::new();
    if !text.is_empty() {
        for field in text.split('&') {
            let (key, value) = field.split_once('=').ok_or(400u16)?;
            if !matches!(
                key,
                "view"
                    | "outcome"
                    | "metric"
                    | "period"
                    | "limit"
                    | "source_id"
                    | "fixture_id"
                    | "snapshot"
                    | "cursor"
            ) || value.is_empty()
                || fields.insert(key, value).is_some()
            {
                return Err(400);
            }
        }
    }
    let view = match fields.remove("view").ok_or(400u16)? {
        "history" => AnalyticsView::History,
        "holders" => AnalyticsView::Holders,
        "positions" => AnalyticsView::Positions,
        "activity" => AnalyticsView::Activity,
        "results" => AnalyticsView::Results,
        "summary" => AnalyticsView::Summary,
        _ => return Err(400),
    };
    let period = match fields.remove("period").unwrap_or("all-time") {
        "all-time" => ReadPeriod::AllTime,
        "7d" => ReadPeriod::SevenDays,
        "match" => ReadPeriod::Match {
            source_id: canonical_decimal(fields.remove("source_id").ok_or(400u16)?)?
                .try_into()
                .map_err(|_| 400u16)?,
            fixture_id: canonical_decimal(fields.remove("fixture_id").ok_or(400u16)?)?,
        },
        _ => return Err(400),
    };
    if fields.remove("source_id").is_some() || fields.remove("fixture_id").is_some() {
        return Err(400);
    }
    let outcome = fields
        .remove("outcome")
        .map(canonical_decimal)
        .transpose()?
        .map(|value| u8::try_from(value).map_err(|_| 400u16))
        .transpose()?;
    if outcome.is_some_and(|value| value > 7) {
        return Err(400);
    }
    let metric = fields
        .remove("metric")
        .map(|value| match value {
            "multiple" => Ok(MarketResultMetric::Multiple),
            "profit" => Ok(MarketResultMetric::Profit),
            _ => Err(400u16),
        })
        .transpose()?;
    let limit = fields
        .remove("limit")
        .map(canonical_decimal)
        .transpose()?
        .unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(400);
    }
    let market = matches!(root, AnalyticsRoot::Market(_));
    if market && (period != ReadPeriod::AllTime || view == AnalyticsView::Summary)
        || !market
            && (outcome.is_some()
                || metric.is_some()
                || matches!(view, AnalyticsView::Holders | AnalyticsView::Results)
                || period == ReadPeriod::SevenDays
                    && matches!(view, AnalyticsView::Positions | AnalyticsView::Activity))
        || outcome.is_some() && !matches!(view, AnalyticsView::Holders | AnalyticsView::History)
        || metric.is_some() && view != AnalyticsView::Results
    {
        return Err(400);
    }
    let snapshot = fields.remove("snapshot");
    let cursor = fields.remove("cursor");
    for token in [snapshot, cursor].into_iter().flatten() {
        if token.len() != 64
            || !token
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(400);
        }
    }
    if !fields.is_empty() {
        return Err(400);
    }
    Ok((
        AnalyticsQuery {
            root,
            view,
            period,
            outcome: outcome.or((view == AnalyticsView::Holders).then_some(0)),
            metric: metric
                .or((view == AnalyticsView::Results).then_some(MarketResultMetric::Multiple)),
            limit: limit as usize,
        },
        snapshot,
        cursor,
    ))
}
fn canonical_decimal(value: &str) -> Result<u64, u16> {
    if value.is_empty()
        || value.len() > 20
        || (value.len() > 1 && value.starts_with('0'))
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(400);
    }
    value.parse().map_err(|_| 400)
}

fn share_query(path: &str) -> Result<([u8; 32], ShareSelection, Option<&str>, Option<&str>), u16> {
    let (route, query) = path.split_once('?').ok_or(400u16)?;
    let wallet = public_key(route.strip_prefix("/v1/share/").ok_or(400u16)?)?.to_bytes();
    let mut fields = BTreeMap::new();
    for field in query.split('&') {
        let (key, value) = field.split_once('=').ok_or(400u16)?;
        if !matches!(
            key,
            "market_id"
                | "period"
                | "source_id"
                | "fixture_id"
                | "snapshot_id"
                | "financial_snapshot"
        ) || value.is_empty()
            || fields.insert(key, value).is_some()
        {
            return Err(400);
        }
    }
    fn lower_hex(value: &str) -> bool {
        value.len() == 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    }
    let market = fields.remove("market_id").ok_or(400u16)?;
    if !lower_hex(market) {
        return Err(400);
    }
    let mut market_id = [0; 32];
    for (destination, bytes) in market_id.iter_mut().zip(market.as_bytes().chunks_exact(2)) {
        *destination = u8::from_str_radix(std::str::from_utf8(bytes).map_err(|_| 400u16)?, 16)
            .map_err(|_| 400u16)?;
    }
    let period = match fields.remove("period").ok_or(400u16)? {
        "7d" => ReadPeriod::SevenDays,
        "all-time" => ReadPeriod::AllTime,
        "match" => ReadPeriod::Match {
            source_id: canonical_decimal(fields.remove("source_id").ok_or(400u16)?)?
                .try_into()
                .map_err(|_| 400u16)?,
            fixture_id: canonical_decimal(fields.remove("fixture_id").ok_or(400u16)?)?,
        },
        _ => return Err(400),
    };
    if fields.remove("source_id").is_some() || fields.remove("fixture_id").is_some() {
        return Err(400);
    }
    let snapshot_id = fields.remove("snapshot_id");
    if snapshot_id.is_some_and(|id| !lower_hex(id)) {
        return Err(400);
    }
    let financial_id = fields.remove("financial_snapshot");
    if financial_id.is_some_and(|id| !lower_hex(id))
        || (snapshot_id.is_none() && financial_id.is_none())
        || !fields.is_empty()
    {
        return Err(400);
    }
    Ok((
        wallet,
        ShareSelection { market_id, period },
        snapshot_id,
        financial_id,
    ))
}

fn financial_query(path: &str) -> Result<(ReadQuery, Option<&str>), u16> {
    let (route, text) = path.split_once('?').unwrap_or((path, ""));
    let mut query = match route {
        "/v1/history" => ReadQuery::history(),
        "/v1/leaderboard" => ReadQuery::leaderboard(LeaderboardMetric::Profit),
        _ => {
            let wallet = route
                .strip_prefix("/v1/wallets/")
                .and_then(|value| value.strip_suffix("/portfolio"))
                .ok_or(404u16)?;
            if wallet.len() > 44 {
                return Err(400);
            }
            let key: [u8; 32] = bs58::decode(wallet)
                .into_vec()
                .map_err(|_| 400u16)?
                .try_into()
                .map_err(|_| 400u16)?;
            if bs58::encode(key).into_string() != wallet {
                return Err(400);
            }
            ReadQuery::portfolio(key)
        }
    };
    let mut fields = BTreeMap::new();
    if !text.is_empty() {
        for field in text.split('&') {
            let (name, value) = field.split_once('=').ok_or(400u16)?;
            if !matches!(
                name,
                "period" | "metric" | "limit" | "source_id" | "fixture_id" | "cursor"
            ) || value.is_empty()
                || fields.insert(name, value).is_some()
            {
                return Err(400);
            }
        }
    }
    query.period = match fields.remove("period").unwrap_or("7d") {
        "7d" => ReadPeriod::SevenDays,
        "all-time" => ReadPeriod::AllTime,
        "match" => ReadPeriod::Match {
            source_id: canonical_decimal(fields.remove("source_id").ok_or(400u16)?)?
                .try_into()
                .map_err(|_| 400u16)?,
            fixture_id: canonical_decimal(fields.remove("fixture_id").ok_or(400u16)?)?,
        },
        _ => return Err(400),
    };
    if fields.remove("source_id").is_some() || fields.remove("fixture_id").is_some() {
        return Err(400);
    }
    if let Some(metric) = fields.remove("metric") {
        if query.kind != ReadKind::Leaderboard {
            return Err(400);
        }
        query.metric = match metric {
            "profit" => LeaderboardMetric::Profit,
            "roi" => LeaderboardMetric::Roi,
            _ => return Err(400),
        };
    }
    if let Some(limit) = fields.remove("limit") {
        query.limit = canonical_decimal(limit)?.try_into().map_err(|_| 400u16)?;
        if !(1..=100).contains(&query.limit) {
            return Err(400);
        }
    }
    let cursor = fields.remove("cursor");
    Ok((query, cursor))
}

// BEGIN FP005 OWNED FULL CURRENT API CONSUMER.
pub(crate) fn full_public_run_json(
    snapshot: &DemoRunSnapshot,
    roles: ExpectedRoles,
) -> Result<Vec<u8>, u16> {
    let run = snapshot.run();
    if snapshot.source_fault().is_some()
        || snapshot.fault_marker().is_some()
        || run.intent_ids.len() > 100
    {
        return Err(503);
    }
    let mut intents = Vec::new();
    for id in &run.intent_ids {
        let mut rows = snapshot.intents().iter().filter(|intent| intent.id == *id);
        let intent = rows.next().ok_or(503u16)?;
        if rows.next().is_some() {
            return Err(503);
        }
        let command = decode_command(&intent.command).map_err(|_| 503u16)?;
        if command_id(&command).map_err(|_| 503u16)? != *id {
            return Err(503);
        }
        intents.push(demo_intent_json(
            &command,
            id,
            run.operator,
            roles,
            run.config_seq,
        )?);
    }
    demo_run_json(run, intents)
}
impl LocalApi {
    /// An owned view was installed once and is now withdrawn (DATA only).
    pub(crate) fn owned_read_view_lapsed(&self) -> bool {
        self.owned_view_installed_once && self.owned_public_read_view.is_none()
    }
    /// Optional owner-configured library adapter; no listener or live source is
    /// created here. The ordinary Main has no closed owner and cannot activate it.
    pub(crate) fn begin_owned_read_refresh(&mut self) -> Result<HeldOwnedReadRefresh, ApiError> {
        let financial = self
            .financial
            .get_mut()
            .map(std::mem::take)
            .map_err(|_| ApiError::Projection);
        let shares = self
            .shares
            .get_mut()
            .map(std::mem::take)
            .map_err(|_| ApiError::Projection);
        let refusal = financial
            .as_ref()
            .map(|state| state.refusal)
            .unwrap_or(FinancialRefusal::Unavailable);
        // Always withdraw, including poisoned mutexes and early caller errors.
        self.withdraw_public_read_view_in(true);
        self.financial = Mutex::new(FinancialReadState {
            current: None,
            refusal,
        });
        self.shares = Mutex::new(BTreeMap::new());
        Ok(HeldOwnedReadRefresh {
            financial: financial?,
            shares: shares?,
        })
    }
    pub fn install_owned_public_read_view(
        &mut self,
        full: crate::store::OwnedFullHistoryCut,
        store: &mut Store,
        history: &mut impl crate::store::OwnedDemoHistory,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
    ) -> Result<(), ApiError> {
        let retained = self.begin_owned_read_refresh()?;
        self.install_owned_public_read_view_after_refresh(
            full, store, history, owner, profile, retained,
        )
    }
    pub(crate) fn install_owned_public_read_view_after_refresh(
        &mut self,
        full: crate::store::OwnedFullHistoryCut,
        store: &mut Store,
        history: &mut impl crate::store::OwnedDemoHistory,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        retained: HeldOwnedReadRefresh,
    ) -> Result<(), ApiError> {
        let binding = self.owned_read_binding()?;
        let view = store
            .capture_owned_current_full_read_view(full, history, owner, profile)
            .map_err(|error| {
                if error == DemoControlError::FinancialIntegrity {
                    self.clear_integrity_financial_model();
                    ApiError::FinancialIntegrity
                } else {
                    eprintln!(
                        "FP005_OWNED_CURRENT_VIEW_REFUSAL STAGE=install-capture CLASS=Coverage"
                    );
                    ApiError::Coverage
                }
            })?;
        if binding != view.chain_binding() {
            return Err(ApiError::Binding);
        }
        let (financial, shares) = retained.into_rebound_financial_data(view.financial().clone());
        // Native capture/verify and every fallible step precede publication.
        self.financial = Mutex::new(financial);
        self.shares = Mutex::new(shares);
        self.market_projection_available = true;
        self.owned_public_read_view = Some(view);
        self.owned_view_installed_once = true;
        Ok(())
    }
    /// Copy public DATA from the already installed view for the retained Root
    /// observer. This neither refreshes nor installs a current/spending witness.
    pub(crate) fn retained_current_read_data(&self, wallet: [u8; 32]) -> Result<Value, ApiError> {
        let view = self
            .owned_public_read_view
            .as_ref()
            .ok_or(ApiError::Coverage)?;
        if self.owned_read_binding()? != view.chain_binding() {
            return Err(ApiError::Binding);
        }
        let health: Value =
            serde_json::from_slice(view.health_json()).map_err(|_| ApiError::Projection)?;
        let markets: Value =
            serde_json::from_slice(view.markets_json()).map_err(|_| ApiError::Projection)?;
        let mut history = ReadQuery::history();
        history.period = ReadPeriod::AllTime;
        let mut portfolio = ReadQuery::portfolio(wallet);
        portfolio.period = ReadPeriod::AllTime;
        let now = trusted_now().map_err(|_| ApiError::Projection)?;
        let mut snapshots = ReadSnapshotCache::default();
        // Existing financial projector owns every amount/coverage/finality
        // value. A new ephemeral cursor never replaces an HTTP observation.
        let history = snapshots
            .query(view.financial(), &history, None, now)
            .map_err(|_| ApiError::Projection)?;
        let portfolio = snapshots
            .query(view.financial(), &portfolio, None, now)
            .map_err(|_| ApiError::Projection)?;
        Ok(json!({"health":health,"markets":markets,"history":history,"portfolio":portfolio}))
    }
    fn owned_public_read_response(
        &self,
        path: &str,
        cors: bool,
        store: &Store,
        view: &crate::store::OwnedCurrentFullReadView,
    ) -> Vec<u8> {
        if is_financial_path(path) {
            if self
                .owned_read_binding()
                .map_or(true, |binding| binding != view.chain_binding())
            {
                return self.financial_problem_wire(503u16.into(), cors, path);
            }
            return match self.financial_response(path) {
                Ok(body) => self.wire(200, &body, cors, false, path),
                Err(error) => self.financial_problem_wire(error, cors, path),
            };
        }
        let body = (|| -> Result<Vec<u8>, u16> {
            let binding = self.owned_read_binding().map_err(|_| 503u16)?;
            if binding != view.chain_binding() {
                return Err(503);
            }
            if path == "/health" {
                return Ok(view.health_json().to_vec());
            }
            if path == "/markets" && self.market_projection_available {
                return Ok(view.markets_json().to_vec());
            }
            if is_social_read(path) {
                return self.social_read_in(path, store);
            }
            if path.starts_with("/v1/demo/runs/") && !path.contains("/markets/") {
                if path.contains("/intents/") {
                    let (run, id, suffix) = demo_lifecycle_path(path)?;
                    if run != view.run_id() {
                        return Err(404);
                    }
                    if !suffix.is_empty() {
                        return Err(404);
                    }
                    return view.tracking_json(id).map(<[u8]>::to_vec).ok_or(404);
                }
                if demo_run_id(path, false)? != view.run_id() {
                    return Err(404);
                }
                return Ok(view.run_json().to_vec());
            }
            // Current-source eligibility retains its separate native planner
            // owner; FULL financial/current census is not a purchase grant.
            Err(503)
        })();
        match body {
            Ok(body) => self.wire(200, &body, cors, false, path),
            Err(status) => self.owned_read_refusal(status, cors, path),
        }
    }
    /// Social reads keep the ordinary route's `{"error":...}` wire, which the
    /// SDK requires to tell an absent profile from an unavailable one.
    fn owned_read_refusal(&self, status: u16, cors: bool, path: &str) -> Vec<u8> {
        if is_social_read(path) {
            self.refusal(status, cors, false)
        } else {
            self.problem_wire(status, cors)
        }
    }
    fn dispatch_owned_request(
        &self,
        head: &RequestHead<'_>,
        body: &[u8],
        route: Route,
        store: Option<&mut Store>,
        view: &mut Option<crate::store::OwnedCurrentFullReadView>,
        history: &mut impl crate::store::OwnedDemoHistory,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        start: Instant,
    ) -> Vec<u8> {
        let market_read = head.path == "/markets";
        let current_begin = start.elapsed();
        if market_read {
            eprintln!(
                "FP005_OWNED_MARKETS_READ STAGE=current-begin ELAPSED_MS={}",
                current_begin.as_millis()
            );
        }
        // Origin/Host/framing/admission already ran through the sole parser.
        // Auth, nonce, roles and last HEIGHT/CTX for mutations use their unchanged
        // native owners, with no additional authority from this read capability.
        let Route::Read(cors) = route else {
            return self.dispatch(head, body, route, store);
        };
        if body.len() != head.length {
            return self.refusal(400, false, false);
        }
        let Some(store) = store else {
            view.take();
            return self.unavailable_read_wire(cors, head.path);
        };
        let Some(current) = view.as_mut() else {
            eprintln!("FP005_OWNED_PUBLIC_VIEW_REFUSAL CHECK=absent");
            return self.unavailable_read_wire(cors, head.path);
        };
        if self
            .owned_read_binding()
            .map_or(true, |binding| binding != current.chain_binding())
            || Self::remaining_owned_local_read(start, current.retained_pair()).is_err()
            || owner
                .with_owned_read_pair(profile, |owner| {
                    store.refresh_owned_current_full_read_view(current, history, owner, profile)
                })
                .map_or(true, |refreshed| refreshed.is_err())
        {
            eprintln!("FP005_OWNED_PUBLIC_VIEW_REFUSAL CHECK=refresh");
            view.take();
            return self.unavailable_read_wire(cors, head.path);
        }
        let current_ready = start.elapsed();
        if market_read {
            eprintln!(
                "FP005_OWNED_MARKETS_READ STAGE=current-ready ELAPSED_MS={}",
                current_ready.as_millis()
            );
        }
        let response = self.owned_public_read_response(head.path, cors, store, current);
        let response_built = start.elapsed();
        // `/markets` is built only from the view sealed inside the read pair
        // above (FP-058 step 4). Reads built from SQL (social) and demo-run
        // reads keep their post-response recheck.
        if (!market_read
            && store
                .verify_owned_current_full_read_view(current, history, owner, profile)
                .is_err())
            || Self::remaining_owned_local_read(start, current.retained_pair()).is_err()
        {
            eprintln!("FP005_OWNED_PUBLIC_VIEW_REFUSAL CHECK=verify");
            view.take();
            return self.unavailable_read_wire(cors, head.path);
        }
        if market_read {
            let ready = start.elapsed();
            eprintln!(
                "FP005_OWNED_MARKETS_READ STAGE=response-ready ELAPSED_MS={}",
                ready.as_millis()
            );
            // One closed numeric breakdown per owned read (diagnostic build only).
            #[cfg(feature = "fp005-custody-controls")]
            if let Some(cost) = crate::local_run::owned_read_cost::take() {
                let ms = |ns: u128| ns / 1_000_000;
                eprintln!(
                    "FP005_OWNED_MARKETS_COST TOTAL_MS={} PRE_MS={} REFRESH_MS={} RESPONSE_MS={} VERIFY_MS={} WINDOWS={} LSOF_N={} LSOF_MS={} PIN_N={} PIN_MS={} PIN_EXECUTABLE_MS={} RPC_N={} RPC_MS={} SQL_VERIFY_N={} SQL_VERIFY_MS={} SQL_PARTS_MS={}",
                    ready.as_millis(), current_begin.as_millis(),
                    (current_ready - current_begin).as_millis(),
                    (response_built - current_ready).as_millis(),
                    (ready - response_built).as_millis(), cost.windows,
                    cost.lsof_n, ms(cost.lsof_ns), cost.pin_n, ms(cost.pin_ns),
                    ms(cost.pin_executable_ns), cost.rpc_n, ms(cost.rpc_ns),
                    cost.sql_verify_n, ms(cost.sql_verify_ns),
                    cost.sql_parts_ns.map(|ns| ms(ns).to_string()).join("/")
                );
            }
        }
        response
    }
    pub fn response_with_owned_full_history(
        &mut self,
        request: &[u8],
        store: &mut Store,
        history: &mut impl crate::store::OwnedDemoHistory,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
    ) -> Vec<u8> {
        let start = Instant::now();
        let mut view = self.owned_public_read_view.take();
        let response =
            self.response_core_dispatch(request, Some(store), |head, body, route, store| {
                self.dispatch_owned_request(
                    head, body, route, store, &mut view, history, owner, profile, start,
                )
            });
        if view.is_some() {
            self.owned_public_read_view = view;
        } else {
            self.withdraw_public_read_view_in(true);
        }
        response
    }
    /// Same existing listener, framing budget and writer, with an explicitly held
    /// owner. The current witness is withdrawn before any failed body is sent.
    pub fn serve_ready_with_owned_full_history(
        &mut self,
        store: &mut Store,
        history: &mut impl crate::store::OwnedDemoHistory,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
    ) -> io::Result<bool> {
        self.listener.set_nonblocking(true)?;
        let accepted = self.listener.accept();
        self.listener.set_nonblocking(false)?;
        let (mut stream, _) = match accepted {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(error) => return Err(error),
        };
        let start = Instant::now();
        stream.set_nonblocking(false)?;
        let mut view = self.owned_public_read_view.take();
        let retained_pair = view.as_ref().is_some_and(|current| current.retained_pair());
        let response = self
            .read_frame_dispatch(
                &mut stream,
                start,
                Some(store),
                |head, body, route, store| {
                    self.dispatch_owned_request(
                        head, body, route, store, &mut view, history, owner, profile, start,
                    )
                },
            )
            .unwrap_or_else(|_| self.refusal(400, false, false));
        if view.is_some() {
            self.owned_public_read_view = view;
        } else {
            self.withdraw_public_read_view_in(true);
        }
        // Reuse the existing bounded writer; failure closes this one client.
        let _ = self.write_response_in(&mut stream, start, &response, retained_pair);
        Ok(true)
    }
}
#[cfg(test)]
mod owned_current_api_guard_tests {
    use super::*;
    #[test]
    fn ordinary_api_does_not_activate_owned_full_view() {
        let api = LocalApi::bind(
            "127.0.0.1:0",
            ProjectionCache {
                markets: b"{}".to_vec(),
                health: b"{}".to_vec(),
            },
        )
        .unwrap();
        assert!(api.owned_public_read_view.is_none());
    }
    #[test]
    fn malformed_owned_request_uses_existing_framing_owner() {
        let api = LocalApi::bind(
            "127.0.0.1:0",
            ProjectionCache {
                markets: b"{}".to_vec(),
                health: b"{}".to_vec(),
            },
        )
        .unwrap();
        let request = format!(
            "GET /health HTTP/1.1\r\nHost: {}\r\nContent-Length: 00\r\n\r\n",
            api.local_addr().unwrap()
        );
        let response = api.response_core_dispatch(request.as_bytes(), None, |_, _, _, _| {
            panic!("invalid framing must not enter owned native capture")
        });
        assert!(response.starts_with(b"HTTP/1.1 400 "));
    }
    #[test]
    fn owned_social_read_refusals_keep_the_ordinary_error_wire() {
        let api = LocalApi::bind(
            "127.0.0.1:0",
            ProjectionCache {
                markets: b"{}".to_vec(),
                health: b"{}".to_vec(),
            },
        )
        .unwrap();
        let profile = format!("/v1/profiles/{}", Pubkey::new_unique());
        for (status, category) in [(404, "unsupported_route"), (503, "auth_unavailable")] {
            let wire = api.owned_read_refusal(status, false, &profile);
            assert_eq!(wire, api.refusal(status, false, false));
            assert!(wire.ends_with(format!("{{\"error\":\"{category}\"}}").as_bytes()));
        }
        assert_eq!(
            api.owned_read_refusal(503, false, "/health"),
            api.problem_wire(503, false)
        );
    }
}
// END FP005 OWNED FULL CURRENT API CONSUMER.

// BEGIN FP005 RETAINED MAIN HISTORY BORROW.
// One actual runtime borrows either its original Single slot or its fixed
// complete Pair. There is no move/Clone/swap of primary history state.
pub(crate) enum OwnedLocalDemoHistory<'a> {
    Single(&'a mut Option<crate::store::SameRunOriginalHistory>),
    Pair(&'a mut crate::store::FixedPairStartCohort),
}
impl OwnedLocalDemoHistory<'_> {
    pub(crate) fn is_started(&self) -> bool {
        match self {
            Self::Single(slot) => slot.is_some(),
            Self::Pair(_) => true,
        }
    }
    pub(crate) fn borrow(
        &mut self,
    ) -> crate::store::DemoControlResult<crate::store::OwnedDemoHistoryView<'_>> {
        use crate::store::OwnedDemoHistory;
        match self {
            Self::Single(slot) => slot
                .as_mut()
                .ok_or(crate::store::DemoControlError::Unavailable)?
                .borrow_owned_history(),
            Self::Pair(pair) => pair.borrow_owned_history(),
        }
    }
    fn single_slot_mut(
        &mut self,
    ) -> crate::store::DemoControlResult<&mut Option<crate::store::SameRunOriginalHistory>> {
        match self {
            Self::Single(slot) => Ok(&mut **slot),
            Self::Pair(_) => Err(crate::store::DemoControlError::Conflict),
        }
    }
    fn validate_selection(
        &self,
        selected: &OwnedDemoRunSelection<'_>,
        run_id: u64,
    ) -> crate::store::DemoControlResult<()> {
        match self {
            Self::Single(_) => {
                if selected.run_id != run_id {
                    return Err(crate::store::DemoControlError::Conflict);
                }
            }
            Self::Pair(pair) => {
                let primary = pair.retained_main_hero()?;
                if selected.run_id != primary.run_id
                    || selected.match_id != primary.match_id
                    || selected.source_digest != primary.source_digest
                {
                    return Err(crate::store::DemoControlError::Unavailable);
                }
                pair.retained_main_selector(run_id)?;
            }
        }
        Ok(())
    }
    fn capture_run(
        &mut self,
        store: &mut Store,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        run_id: u64,
    ) -> crate::store::DemoControlResult<crate::store::DemoRunSnapshot> {
        match self {
            Self::Single(slot) => store.capture_owned_demo_run(
                slot.as_mut()
                    .ok_or(crate::store::DemoControlError::Unavailable)?,
                owner,
                profile,
            ),
            Self::Pair(pair) => {
                let selected =
                    store.capture_owned_fixed_pair_member(pair, owner, profile, run_id)?;
                if selected.source_fault().is_some() {
                    return Err(crate::store::DemoControlError::Unavailable);
                }
                Ok(selected)
            }
        }
    }
    fn capture_lifecycle_run(
        &mut self,
        store: &mut Store,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        run_id: u64,
        intent_id: [u8; 32],
    ) -> crate::store::DemoControlResult<crate::store::DemoRunSnapshot> {
        match self {
            Self::Single(slot) => store.capture_owned_demo_run(
                slot.as_mut()
                    .ok_or(crate::store::DemoControlError::Unavailable)?,
                owner,
                profile,
            ),
            Self::Pair(pair) => store
                .capture_owned_fixed_pair_lifecycle_member(pair, owner, profile, run_id, intent_id),
        }
    }
    fn advance_read(
        &self,
        store: &Store,
        profile: &crate::reconcile::LocalRehearsalProfile,
        context: &crate::reconcile::AdmittedDemoContext,
        request: &crate::store::DemoAdvanceRequest,
    ) -> crate::store::DemoControlResult<ReconcileRequest> {
        match self {
            Self::Single(slot) => store.owned_demo_advance_read_request(
                slot.as_ref()
                    .ok_or(crate::store::DemoControlError::Unavailable)?,
                profile,
                context,
                request,
            ),
            Self::Pair(pair) => store.owned_fixed_pair_advance_read_request(
                pair,
                pair.retained_main_member(request.run_id)?,
                profile,
                context,
                request,
            ),
        }
    }
    fn advance<C: FnMut() -> crate::auth::AuthResult<u64>>(
        &mut self,
        store: &mut Store,
        owner: &mut crate::local_run::ClosedOwnedRun,
        original: crate::local_run::OwnedOriginalDemoSnapshot,
        read: &ReconcileRequest,
        profile: &crate::reconcile::LocalRehearsalProfile,
        planner: PlannerPolicy,
        policy: &crate::auth::ServerAuthPolicy,
        principal: &crate::auth::VerifiedWalletPrincipal,
        request: &crate::store::DemoAdvanceRequest,
        clock: C,
    ) -> crate::store::DemoControlResult<DemoRunOutcome> {
        match self {
            Self::Single(slot) => store.advance_owned_demo_history_continuation(
                slot.as_mut()
                    .ok_or(crate::store::DemoControlError::Unavailable)?,
                owner,
                original,
                read,
                profile,
                planner,
                policy,
                principal,
                request,
                clock,
            ),
            Self::Pair(pair) => {
                let member = pair.retained_main_member(request.run_id)?;
                store.advance_owned_fixed_pair_member(
                    pair, member, owner, original, read, profile, planner, policy, principal,
                    request, clock,
                )
            }
        }
    }
    fn prepare<C: FnMut() -> crate::auth::AuthResult<u64>>(
        &mut self,
        store: &mut Store,
        run: u64,
        owner: &mut crate::local_run::ClosedOwnedRun,
        original: &crate::local_run::OwnedOriginalDemoPreparation,
        read: &ReconcileRequest,
        profile: &crate::reconcile::LocalRehearsalProfile,
        planner: PlannerPolicy,
        policy: &crate::auth::ServerAuthPolicy,
        principal: &crate::auth::VerifiedWalletPrincipal,
        id: [u8; 32],
        request: &crate::store::DemoLifecyclePrepareRequest,
        clock: C,
    ) -> crate::store::DemoControlResult<crate::store::DemoLifecyclePreparation> {
        match self {
            Self::Single(slot) => store.prepare_owned_demo_history(
                slot.as_mut()
                    .ok_or(crate::store::DemoControlError::Unavailable)?,
                owner,
                original,
                read,
                profile,
                planner,
                policy,
                principal,
                id,
                request,
                clock,
            ),
            Self::Pair(pair) => {
                let member = pair.retained_main_member(run)?;
                store.prepare_owned_fixed_pair_member(
                    pair, member, run, owner, original, read, profile, planner, policy, principal,
                    id, request, clock,
                )
            }
        }
    }
    fn persist_signed<C: FnMut() -> crate::auth::AuthResult<u64>>(
        &mut self,
        store: &mut Store,
        run: u64,
        owner: &mut crate::local_run::ClosedOwnedRun,
        original: crate::local_run::OwnedOriginalDemoSnapshot,
        read: &ReconcileRequest,
        profile: &crate::reconcile::LocalRehearsalProfile,
        planner: PlannerPolicy,
        policy: &crate::auth::ServerAuthPolicy,
        principal: &crate::auth::VerifiedWalletPrincipal,
        id: [u8; 32],
        preparation: [u8; 32],
        wire: &[u8],
        clock: C,
    ) -> crate::store::DemoControlResult<bool> {
        match self {
            Self::Single(slot) => store.persist_owned_demo_history_signed(
                slot.as_mut()
                    .ok_or(crate::store::DemoControlError::Unavailable)?,
                owner,
                original,
                read,
                profile,
                planner,
                policy,
                principal,
                id,
                preparation,
                wire,
                clock,
            ),
            Self::Pair(pair) => {
                let member = pair.retained_main_member(run)?;
                store.persist_owned_fixed_pair_member_signed(
                    pair,
                    member,
                    run,
                    owner,
                    original,
                    read,
                    profile,
                    planner,
                    policy,
                    principal,
                    id,
                    preparation,
                    wire,
                    clock,
                )
            }
        }
    }
    fn retry_signed<C: FnMut() -> crate::auth::AuthResult<u64>>(
        &mut self,
        store: &mut Store,
        run: u64,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        planner: PlannerPolicy,
        policy: &crate::auth::ServerAuthPolicy,
        principal: &crate::auth::VerifiedWalletPrincipal,
        id: [u8; 32],
        preparation: [u8; 32],
        wire: &[u8],
        clock: C,
    ) -> crate::store::DemoControlResult<bool> {
        match self {
            Self::Single(slot) => store.retry_owned_demo_history_signed(
                slot.as_mut()
                    .ok_or(crate::store::DemoControlError::Unavailable)?,
                owner,
                profile,
                planner,
                policy,
                principal,
                id,
                preparation,
                wire,
                clock,
            ),
            Self::Pair(pair) => {
                let member = pair.retained_main_member(run)?;
                store.retry_owned_fixed_pair_member_signed(
                    pair,
                    member,
                    run,
                    owner,
                    profile,
                    planner,
                    policy,
                    principal,
                    id,
                    preparation,
                    wire,
                    clock,
                )
            }
        }
    }
}
// END FP005 RETAINED MAIN HISTORY BORROW.

// BEGIN FP005 OWNED HTTP LIFECYCLE.
/// The configured run selector is public data, never native custody or proof.
pub struct OwnedDemoRunSelection<'a> {
    pub run_id: u64,
    pub match_id: &'a str,
    pub source_digest: [u8; 32],
}
// These borrows are runtime custody, never a reconstructed public proof DTO.
struct OwnedLocalDemoHttpContext<'a> {
    history: OwnedLocalDemoHistory<'a>,
    owner: &'a mut crate::local_run::ClosedOwnedRun,
    profile: &'a crate::reconcile::LocalRehearsalProfile,
    expected_index: &'a crate::indexer::store::IndexBinding,
    deploy_slot: u64,
    selection: OwnedDemoRunSelection<'a>,
}
enum OwnedDemoHttpContext<'a> {
    Local(OwnedLocalDemoHttpContext<'a>),
    UnsignedDevnet(&'a mut crate::store::DevnetUnsignedHttpRuntime),
    #[cfg(test)]
    Selected {
        session: &'a mut crate::store::SelectedMainAdvance,
        profile: &'a crate::reconcile::LocalRehearsalProfile,
        expected_index: &'a crate::indexer::store::IndexBinding,
        selection: OwnedDemoRunSelection<'a>,
        publish: &'a mut dyn FnMut(
            crate::store::SelectedMainCommit,
        ) -> crate::store::DemoControlResult<()>,
    },
}
// Reconstruction DATA for the exact held pair, before public FULL admission.
// Fault commands remain Pause-only. No source health or money readiness is issued.
pub(crate) fn retained_pair_reconstruction_run_json(
    snapshot: &DemoRunSnapshot,
    roles: ExpectedRoles,
) -> Result<Vec<u8>, u16> {
    let run = snapshot.run();
    if run.intent_ids.len() > 100 {
        return Err(503);
    }
    let mut intents = Vec::new();
    let mut seen = BTreeSet::new();
    for id in &run.intent_ids {
        let mut rows = snapshot.intents().iter().filter(|i| i.id == *id);
        let intent = rows.next().ok_or(503u16)?;
        if rows.next().is_some() || !seen.insert(*id) {
            return Err(503);
        }
        let command = decode_command(&intent.command).map_err(|_| 503u16)?;
        if command_id(&command).map_err(|_| 503u16)? != *id
            || command.basis.source != 7
            || command.basis.fixture != run.fixture
            || command.basis.genesis != run.genesis
            || command.basis.program != run.program
            || command.basis.seq > run.cursor
            || (snapshot.source_fault().is_some()
                && !matches!(command.action, CommandActionV1::Pause))
        {
            return Err(503);
        }
        intents.push(demo_intent_json(
            &command,
            id,
            run.operator,
            roles,
            run.config_seq,
        )?);
    }
    demo_run_json(run, intents)
}
impl LocalApi {
    fn owned_demo_http_binding(
        &self,
        store: &Store,
        control: &DemoControl,
        owned: &OwnedDemoHttpContext<'_>,
    ) -> Result<(), u16> {
        match owned {
            OwnedDemoHttpContext::Local(local) => {
                self.owned_local_demo_http_binding(store, control, local)
            }
            OwnedDemoHttpContext::UnsignedDevnet(runtime) => {
                self.unsigned_devnet_demo_http_binding(store, control, runtime)
            }
            #[cfg(test)]
            OwnedDemoHttpContext::Selected {
                session,
                profile,
                expected_index,
                selection,
                ..
            } => {
                let b = profile.bindings();
                let run = store
                    .demo_run(selection.run_id)
                    .map_err(demo_status)?
                    .ok_or(503u16)?;
                if selection.run_id == 0
                    || selection.match_id.is_empty()
                    || run.match_id != selection.match_id
                    || run.source_digest != selection.source_digest
                    || session.request().run_id != selection.run_id
                    || control.profile.mode() != DemoTransportMode::LocalRehearsal
                    || control.profile.digest() != profile.digest()
                    || control.profile.endpoint() != profile.endpoint()
                    || control.profile.bindings() != b
                    || !owned_http_chain_binding_matches(
                        store.chain_binding().map_err(|_| 503u16)?.ok_or(503u16)?,
                        self.owned_read_binding().map_err(|_| 503u16)?,
                        (b.genesis, b.program),
                    )
                    || expected_index.genesis != b.genesis
                    || expected_index.program != b.program
                {
                    return Err(503);
                }
                session
                    .verify_binding(store, profile, expected_index)
                    .map_err(demo_status)
            }
        }
    }
    fn execute_owned_demo_input(
        &self,
        head: &RequestHead<'_>,
        input: DemoInput,
        store: &mut Store,
        control: &DemoControl,
        principal: &crate::auth::VerifiedWalletPrincipal,
        owned: &mut OwnedDemoHttpContext<'_>,
    ) -> Result<Vec<u8>, u16> {
        #[cfg(test)]
        if matches!(&owned, OwnedDemoHttpContext::Selected { .. }) {
            self.owned_demo_http_binding(store, control, owned)?;
        }
        match owned {
            OwnedDemoHttpContext::Local(local) => {
                self.execute_owned_demo_local(head, input, store, control, principal, local)
            }
            OwnedDemoHttpContext::UnsignedDevnet(runtime) => {
                self.execute_owned_devnet_unsigned(input, store, control, principal, runtime)
            }
            #[cfg(test)]
            OwnedDemoHttpContext::Selected {
                session,
                profile,
                expected_index,
                selection,
                publish,
            } => {
                // Selection precedes history capture and every B/ALL read. Start,
                // Prepare, Signed, FULL/current have no selected admission.
                let DemoInput::Advance(request) = input else {
                    session.poison();
                    return Err(503);
                };
                if request.run_id != selection.run_id || request != *session.request() {
                    session.poison();
                    return Err(409);
                }
                session
                    .verify_binding(store, profile, expected_index)
                    .map_err(demo_status)?;
                let policy = &self.wallet_auth.as_ref().ok_or(503u16)?.policy;
                let manifest = control.manifests.get(selection.match_id).ok_or(503u16)?;
                let commit = store
                    .advance_selected_main(
                        session, profile, manifest, policy, principal, &request, auth_clock,
                    )
                    .map_err(demo_status)?;
                let outcome = commit.outcome().clone();
                let mut intents = Vec::new();
                for id in &outcome.intent_ids {
                    let intent = store.intent(*id).map_err(|_| 503u16)?.ok_or(503u16)?;
                    let command = decode_command(&intent.command).map_err(|_| 503u16)?;
                    if intent.transport != TransportState::Planned
                        || intent.signed.is_some()
                        || intent.attempted
                        || intent.finalized_accounts_satisfied
                        || command_id(&command).map_err(|_| 503u16)? != *id
                        || command.basis.seq > outcome.cursor
                    {
                        session.poison();
                        return Err(503);
                    }
                    intents.push(demo_intent_json(
                        &command,
                        id,
                        outcome.operator,
                        profile.bindings().roles,
                        outcome.config_seq,
                    )?);
                }
                let body = demo_run_json(&outcome, intents)?;
                // HTTP success is impossible until actual Root RAM publication
                // returns its physical peer-checked ACK within the same 2s frame.
                (publish)(commit).map_err(demo_status)?;
                Ok(body)
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn serve_ready_with_selected_main(
        &mut self,
        store: &mut Store,
        session: &mut crate::store::SelectedMainAdvance,
        profile: &crate::reconcile::LocalRehearsalProfile,
        expected_index: &crate::indexer::store::IndexBinding,
        selection: OwnedDemoRunSelection<'_>,
        publish: &mut dyn FnMut(
            crate::store::SelectedMainCommit,
        ) -> crate::store::DemoControlResult<()>,
    ) -> io::Result<bool> {
        self.listener.set_nonblocking(true)?;
        let accepted = self.listener.accept();
        self.listener.set_nonblocking(false)?;
        let (mut stream, _) = match accepted {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(error) => return Err(error),
        };
        let start = Instant::now();
        stream.set_nonblocking(false)?;
        // Spend on accepted connection BEFORE any malformed frame/auth/EOF can
        // fail. It is impossible to reuse a lease from a rejected request.
        if session.spend_before_frame().is_err() {
            return Ok(true);
        }
        let mut view = None;
        let mut owned = OwnedDemoHttpContext::Selected {
            session,
            profile,
            expected_index,
            selection,
            publish,
        };
        let response = self
            .read_frame_dispatch(
                &mut stream,
                start,
                Some(store),
                |head, body, route, store| {
                    self.dispatch_owned_demo_request(
                        head, body, route, store, &mut view, &mut owned, start,
                    )
                },
            )
            .unwrap_or_else(|_| self.refusal(400, false, false));
        let OwnedDemoHttpContext::Selected { session, .. } = owned else {
            unreachable!()
        };
        session.poison();
        self.withdraw_public_read_view_in(true);
        let _ = self.write_response(&mut stream, start, &response);
        Ok(true)
    }
}
struct OwnedHttpPreparation {
    original: crate::local_run::OwnedOriginalDemoPreparation,
    read: ReconcileRequest,
    request: DemoLifecyclePrepareRequest,
    preparation_id: [u8; 32],
}
fn owned_http_chain_binding_matches(
    actual: ([u8; 32], [u8; 32]),
    configured: ([u8; 32], [u8; 32]),
    admitted: ([u8; 32], [u8; 32]),
) -> bool {
    actual == configured && actual == admitted
}
fn owned_http_retention_fits(
    count: usize,
    bytes: usize,
    added: usize,
    maximum_count: usize,
    maximum_bytes: usize,
) -> bool {
    count < maximum_count
        && bytes
            .checked_add(added)
            .is_some_and(|total| total <= maximum_bytes)
}
impl LocalApi {
    // One selector for the two already admitted auth transports. A Host/Origin
    // header cannot create either binding; this private metadata came from bind.
    fn owned_read_binding(&self) -> Result<([u8; 32], [u8; 32]), ApiError> {
        if let Some(edge) = &self.public_edge {
            return Ok(edge.binding);
        }
        let auth = self.wallet_auth.as_ref().ok_or(ApiError::Binding)?;
        if auth.path.is_some()
            || self.browser_origin.as_deref() != Some(auth.policy.origin())
            || LocalApi::validate_web_origin(auth.policy.origin()).is_err()
            || !self.local_addr().map_err(ApiError::Io)?.ip().is_loopback()
        {
            return Err(ApiError::Binding);
        }
        Ok(auth.binding)
    }
    fn owned_local_demo_http_binding(
        &self,
        store: &Store,
        control: &DemoControl,
        owned: &OwnedLocalDemoHttpContext<'_>,
    ) -> Result<(), u16> {
        let profile = owned.profile;
        let binding = profile.bindings();
        if owned.selection.run_id == 0 || owned.selection.match_id.is_empty() {
            return Err(503);
        }
        if let Some(run) = store
            .demo_run(owned.selection.run_id)
            .map_err(demo_status)?
        {
            if run.match_id != owned.selection.match_id
                || run.source_digest != owned.selection.source_digest
            {
                return Err(503);
            }
        }
        let configured = self.owned_read_binding().map_err(|_| 503u16)?;
        let actual = store.chain_binding().map_err(|_| 503u16)?.ok_or(503u16)?;
        if control.profile.mode() != DemoTransportMode::LocalRehearsal
            || control.profile.digest() != profile.digest()
            || control.profile.endpoint() != profile.endpoint()
            || control.profile.bindings() != binding
            || !owned_http_chain_binding_matches(
                actual,
                configured,
                (binding.genesis, binding.program),
            )
            || owned.expected_index.genesis != binding.genesis
            || owned.expected_index.program != binding.program
            || store.index_snapshot().map_err(|_| 503u16)?.binding.as_ref()
                != Some(owned.expected_index)
        {
            return Err(503);
        }
        Ok(())
    }
    fn execute_owned_demo_local(
        &self,
        head: &RequestHead<'_>,
        input: DemoInput,
        store: &mut Store,
        control: &DemoControl,
        principal: &crate::auth::VerifiedWalletPrincipal,
        owned: &mut OwnedLocalDemoHttpContext<'_>,
    ) -> Result<Vec<u8>, u16> {
        self.owned_local_demo_http_binding(store, control, owned)?;
        let policy = &self.wallet_auth.as_ref().ok_or(503u16)?.policy;
        let requested_run = match &input {
            DemoInput::Start(r) => r.run_id,
            DemoInput::Advance(r) => r.run_id,
            DemoInput::Prepare(run, ..) | DemoInput::Submit(run, ..) => *run,
        };
        owned
            .history
            .validate_selection(&owned.selection, requested_run)
            .map_err(demo_status)?;
        match input {
            DemoInput::Start(request) => {
                if request.match_id != owned.selection.match_id
                    || request.source_digest != owned.selection.source_digest
                {
                    return Err(409);
                }
                let manifest = control.manifests.get(&request.match_id).ok_or(400u16)?;
                // Existing histories are never replaced by a new Start/DTO.
                if let Some(history) = owned
                    .history
                    .single_slot_mut()
                    .map_err(demo_status)?
                    .as_mut()
                {
                    let cut = store
                        .capture_owned_demo_run(history, owned.owner, owned.profile)
                        .map_err(demo_status)?;
                    if cut.run().run_id != request.run_id
                        || cut.run().match_id != request.match_id
                        || cut.run().source_digest != request.source_digest
                    {
                        return Err(409);
                    }
                    let floor = store.context_floor().map_err(|_| 503u16)?;
                    let native = owned
                        .owner
                        .observe_original_demo_context(owned.profile, owned.deploy_slot, floor)
                        .map_err(|_| 503u16)?;
                    // The unchanged Start owner checks exact request/payload and
                    // fresh native role under its auth transaction; it writes nothing.
                    let outcome = store
                        .start_demo_run_original(
                            policy,
                            principal,
                            owned.profile,
                            native.original(),
                            manifest,
                            &request,
                            auth_clock,
                        )
                        .map_err(demo_status)?;
                    return self.owned_demo_outcome(
                        store,
                        &outcome,
                        history,
                        owned.owner,
                        owned.profile,
                    );
                }
                if store
                    .demo_run(request.run_id)
                    .map_err(demo_status)?
                    .is_some()
                {
                    return Err(409);
                }
                let floor = store.context_floor().map_err(|_| 503u16)?;
                let native = owned
                    .owner
                    .observe_original_demo_context(owned.profile, owned.deploy_slot, floor)
                    .map_err(|_| 503u16)?;
                let approved = crate::public_replay::ApprovedPublicArtifacts::repository()
                    .map_err(|_| 503u16)?;
                if approved
                    .manifest(&request.match_id)
                    .map_err(|_| 400u16)?
                    .control_binding()
                    .map_err(|_| 503u16)?
                    != manifest.control_binding().map_err(|_| 503u16)?
                {
                    return Err(503);
                }
                let (outcome, history) = store
                    .start_owned_demo_history(
                        owned.owner,
                        native,
                        approved,
                        owned.profile,
                        owned.expected_index,
                        control.planner,
                        policy,
                        principal,
                        &request,
                        auth_clock,
                    )
                    .map_err(demo_status)?;
                *owned.history.single_slot_mut().map_err(demo_status)? = Some(history);
                let history = &mut owned.history;
                self.owned_selected_demo_outcome(
                    store,
                    &outcome,
                    history,
                    owned.owner,
                    owned.profile,
                )
            }
            DemoInput::Advance(request) => {
                #[cfg(test)]
                struct Fp005AdvanceElapsed {
                    started: std::time::Instant,
                    stage: &'static str,
                }
                #[cfg(test)]
                impl Drop for Fp005AdvanceElapsed {
                    fn drop(&mut self) {
                        let _ = std::io::Write::write_fmt(
                            &mut std::io::stderr().lock(),
                            format_args!(
                                "FP005_ELAPSED STAGE={} ELAPSED_MS={}\n",
                                self.stage,
                                self.started.elapsed().as_millis()
                            ),
                        );
                    }
                }
                #[cfg(test)]
                let _fp005_advance_total = Fp005AdvanceElapsed {
                    started: std::time::Instant::now(),
                    stage: "ADVANCE_TOTAL",
                };
                let history = &mut owned.history;
                #[cfg(test)]
                let _fp005_advance_stage = Fp005AdvanceElapsed {
                    started: std::time::Instant::now(),
                    stage: "ADVANCE_CAPTURE_RUN",
                };
                let cut = history
                    .capture_run(store, owned.owner, owned.profile, requested_run)
                    .map_err(demo_status)?;
                #[cfg(test)]
                drop(_fp005_advance_stage);
                if cut.run().run_id != request.run_id {
                    return Err(409);
                }
                let run = cut.run();
                let manifest = control.manifests.get(&run.match_id).ok_or(503u16)?;
                let floor = store.context_floor().map_err(|_| 503u16)?;
                #[cfg(test)]
                let _fp005_advance_stage = Fp005AdvanceElapsed {
                    started: std::time::Instant::now(),
                    stage: "ADVANCE_NATIVE_CONTEXT",
                };
                let context = owned
                    .owner
                    .observe_original_demo_context(owned.profile, owned.deploy_slot, floor)
                    .map_err(|_| 503u16)?;
                #[cfg(test)]
                drop(_fp005_advance_stage);
                #[cfg(test)]
                let _fp005_advance_stage = Fp005AdvanceElapsed {
                    started: std::time::Instant::now(),
                    stage: "ADVANCE_RETRY_PROBE",
                };
                // Exact protected retry precedes the larger native ALL capture.
                if let Some(outcome) = store
                    .probe_demo_advance_retry_original(
                        policy,
                        principal,
                        owned.profile,
                        context.original().context(),
                        manifest,
                        &request,
                        auth_clock,
                    )
                    .map_err(demo_status)?
                {
                    #[cfg(test)]
                    drop(_fp005_advance_stage);
                    #[cfg(test)]
                    let _fp005_final_outcome = Fp005AdvanceElapsed {
                        started: std::time::Instant::now(),
                        stage: "ADVANCE_FINAL_OUTCOME",
                    };
                    return self.owned_selected_demo_outcome(
                        store,
                        &outcome,
                        history,
                        owned.owner,
                        owned.profile,
                    );
                }
                #[cfg(test)]
                drop(_fp005_advance_stage);
                if request.expected_cursor != run.cursor {
                    return Err(409);
                }
                #[cfg(test)]
                let _fp005_advance_stage = Fp005AdvanceElapsed {
                    started: std::time::Instant::now(),
                    stage: "ADVANCE_READ",
                };
                let read = history
                    .advance_read(store, owned.profile, context.original().context(), &request)
                    .map_err(demo_status)?;
                #[cfg(test)]
                drop(_fp005_advance_stage);
                #[cfg(test)]
                let _fp005_advance_stage = Fp005AdvanceElapsed {
                    started: std::time::Instant::now(),
                    stage: "ADVANCE_NATIVE_ALL_SNAPSHOT",
                };
                let original = owned
                    .owner
                    .observe_original_demo_snapshot(
                        owned.profile,
                        owned.deploy_slot,
                        read.persisted_floor.max(read.observed_floor),
                        &read,
                    )
                    .map_err(|_| 503u16)?;
                #[cfg(test)]
                drop(_fp005_advance_stage);
                #[cfg(test)]
                let _fp005_advance_stage = Fp005AdvanceElapsed {
                    started: std::time::Instant::now(),
                    stage: "ADVANCE_STORE_ADVANCE",
                };
                let outcome = history
                    .advance(
                        store,
                        owned.owner,
                        original,
                        &read,
                        owned.profile,
                        control.planner,
                        policy,
                        principal,
                        &request,
                        auth_clock,
                    )
                    .map_err(demo_status)?;
                #[cfg(test)]
                drop(_fp005_advance_stage);
                #[cfg(test)]
                let _fp005_final_outcome = Fp005AdvanceElapsed {
                    started: std::time::Instant::now(),
                    stage: "ADVANCE_FINAL_OUTCOME",
                };
                self.owned_selected_demo_outcome(
                    store,
                    &outcome,
                    history,
                    owned.owner,
                    owned.profile,
                )
            }
            DemoInput::Prepare(run, id, request) => {
                self.prepare_owned_demo_http(store, control, principal, owned, run, id, request)
            }
            DemoInput::Submit(run, id, preparation, wire) => self.submit_owned_demo_http(
                head,
                store,
                control,
                principal,
                owned,
                run,
                id,
                preparation,
                &wire,
            ),
        }
    }
    fn prepare_owned_demo_http(
        &self,
        store: &mut Store,
        control: &DemoControl,
        principal: &crate::auth::VerifiedWalletPrincipal,
        owned: &mut OwnedLocalDemoHttpContext<'_>,
        run_id: u64,
        intent_id: [u8; 32],
        request: DemoLifecyclePrepareRequest,
    ) -> Result<Vec<u8>, u16> {
        let diagnostic_start = std::time::Instant::now();
        eprintln!("FP005_OWNED_PREPARE PHASE=entry RUN={}", run_id);
        let policy = &self.wallet_auth.as_ref().ok_or(503u16)?.policy;
        let history = &mut owned.history;
        let profile = owned.profile;
        let deploy_slot = owned.deploy_slot;
        let mut retained = self.owned_preparations.lock().map_err(|_| 503u16)?;
        let observed = owned
            .owner
            .with_owned_read_pair(profile, |owner| {
                let cut = history
                    .capture_lifecycle_run(store, owner, profile, run_id, intent_id)
                    .map_err(demo_status)?;
                eprintln!(
                    "FP005_OWNED_PREPARE PHASE=history ELAPSED_MS={}",
                    diagnostic_start.elapsed().as_millis()
                );
                if cut.run().run_id != run_id {
                    return Err(409u16);
                }
                if let Some(cached) = retained.get(&(run_id, intent_id)) {
                    if cached.request != request {
                        return Err(409u16);
                    }
                    let tracking = store
                        .capture_owned_demo_lifecycle_tracking(
                            &mut history.borrow().map_err(demo_status)?,
                            owner,
                            profile,
                            intent_id,
                        )
                        .map_err(demo_status)?
                        .ok_or(503u16)?;
                    if tracking.preparation.id() != cached.preparation_id {
                        return Err(503u16);
                    }
                    return Ok(None);
                }
                // A previous SQL preparation without the actual held input cannot
                // be adopted by a new server/cache; it is historical tracking only.
                if store
                    .capture_owned_demo_lifecycle_tracking(
                        &mut history.borrow().map_err(demo_status)?,
                        owner,
                        profile,
                        intent_id,
                    )
                    .map_err(demo_status)?
                    .is_some()
                {
                    return Err(503u16);
                }
                let read = self.demo_lifecycle_request(store, control, run_id, intent_id, 0)?;
                eprintln!(
                    "FP005_OWNED_PREPARE PHASE=request ELAPSED_MS={}",
                    diagnostic_start.elapsed().as_millis()
                );
                let original = owner
                    .observe_original_demo_pre_first(profile, deploy_slot, &read)
                    .map_err(|_| 503u16)?;
                eprintln!(
                    "FP005_OWNED_PREPARE PHASE=original ELAPSED_MS={}",
                    diagnostic_start.elapsed().as_millis()
                );
                let (maximum_count, maximum_bytes) =
                    crate::store::SameRunOriginalHistory::http_preparation_retention_limits();
                let bytes = retained
                    .values()
                    .try_fold(0usize, |total, cached| {
                        total.checked_add(owned_http_raw_bytes(&cached.original)?)
                    })
                    .ok_or(503u16)?;
                let added = owned_http_raw_bytes(&original).ok_or(503u16)?;
                if !owned_http_retention_fits(
                    retained.len(),
                    bytes,
                    added,
                    maximum_count,
                    maximum_bytes,
                ) {
                    return Err(503u16);
                }
                Ok(Some((read, original)))
            })
            .map_err(|_| 503u16)
            .and_then(|result| result)?;
        eprintln!(
            "FP005_OWNED_PREPARE PHASE=read-pair-ready ELAPSED_MS={}",
            diagnostic_start.elapsed().as_millis()
        );
        if observed.is_none() {
            let cached = retained.get(&(run_id, intent_id)).ok_or(503u16)?;
            // The actual original FIRST/latest/read remain held. The Store
            // refreshes HEIGHT and auth on each call, including identical retry.
            let preparation = history
                .prepare(
                    store,
                    run_id,
                    owned.owner,
                    &cached.original,
                    &cached.read,
                    profile,
                    control.planner,
                    policy,
                    principal,
                    intent_id,
                    &request,
                    auth_clock,
                )
                .map_err(|error| {
                    #[cfg(any(test, feature = "fp005-custody-controls"))]
                    eprintln!(
                        "FP005_OWNED_PREPARE PHASE=history-prepare-error CLASS={}",
                        demo_control_class(&error)
                    );
                    demo_status(error)
                })?;
            return bounded_json(&demo_preparation_json(&preparation)?).map_err(|_| 503);
        }
        let (read, original) = observed.ok_or(503u16)?;
        // Capacity/auth/custody/SQL all succeed before retaining the object.
        let preparation = history
            .prepare(
                store,
                run_id,
                owned.owner,
                &original,
                &read,
                profile,
                control.planner,
                policy,
                principal,
                intent_id,
                &request,
                auth_clock,
            )
            .map_err(|error| {
                #[cfg(any(test, feature = "fp005-custody-controls"))]
                eprintln!(
                    "FP005_OWNED_PREPARE PHASE=history-prepare-error CLASS={}",
                    demo_control_class(&error)
                );
                demo_status(error)
            })?;
        eprintln!(
            "FP005_OWNED_PREPARE PHASE=prepared ELAPSED_MS={}",
            diagnostic_start.elapsed().as_millis()
        );
        retained.insert(
            (run_id, intent_id),
            OwnedHttpPreparation {
                original,
                read,
                request,
                preparation_id: preparation.id(),
            },
        );
        bounded_json(&demo_preparation_json(&preparation)?).map_err(|_| 503)
    }
    fn submit_owned_demo_http(
        &self,
        head: &RequestHead<'_>,
        store: &mut Store,
        control: &DemoControl,
        principal: &crate::auth::VerifiedWalletPrincipal,
        owned: &mut OwnedLocalDemoHttpContext<'_>,
        run_id: u64,
        intent_id: [u8; 32],
        preparation_id: [u8; 32],
        wire: &[u8],
    ) -> Result<Vec<u8>, u16> {
        let post_started = Instant::now();
        let policy = &self.wallet_auth.as_ref().ok_or(503u16)?.policy;
        let history = &mut owned.history;
        let profile = owned.profile;
        let deploy_slot = owned.deploy_slot;
        let read_started = Instant::now();
        let (message, unsigned) = owned
            .owner
            .with_owned_read_pair(profile, |owner| {
                let cut = history
                    .capture_lifecycle_run(store, owner, profile, run_id, intent_id)
                    .map_err(|error| {
                        eprintln!("FP005_OWNED_SUBMIT_REFUSAL PHASE=history CLASS={:?}", error);
                        demo_status(error)
                    })?;
                if cut.run().run_id != run_id {
                    return Err(409u16);
                }
                let tracking = store
                    .capture_owned_demo_lifecycle_tracking(
                        &mut history.borrow().map_err(demo_status)?,
                        owner,
                        profile,
                        intent_id,
                    )
                    .map_err(|error| {
                        eprintln!(
                            "FP005_OWNED_SUBMIT_REFUSAL PHASE=tracking CLASS={:?}",
                            error
                        );
                        demo_status(error)
                    })?
                    .ok_or(404u16)?;
                let preparation = tracking.preparation;
                if preparation.id() != preparation_id
                    || preparation.profile_digest() != profile.digest()
                    || preparation.transport_mode() != DemoTransportMode::LocalRehearsal.as_str()
                    || preparation.endpoint() != profile.endpoint()
                {
                    return Err(409u16);
                }
                let message = preparation.message().map_err(|_| 503u16)?;
                let intent = store.intent(intent_id).map_err(|_| 503u16)?.ok_or(404u16)?;
                if let Some(packet) = intent.signed {
                    if packet.bytes != wire {
                        return Err(409u16);
                    }
                    return Ok((message, None));
                }
                let read = self
                    .demo_lifecycle_request(
                        store,
                        control,
                        run_id,
                        intent_id,
                        preparation.context_slot(),
                    )
                    .map_err(|status| {
                        eprintln!("FP005_OWNED_SUBMIT_REFUSAL PHASE=request STATUS={}", status);
                        status
                    })?;
                let original = owner
                    .observe_original_demo_snapshot(
                        profile,
                        deploy_slot,
                        read.persisted_floor.max(read.observed_floor),
                        &read,
                    )
                    .map_err(|error| {
                        eprintln!(
                            "FP005_OWNED_SUBMIT_REFUSAL PHASE=original CLASS={:?}",
                            error.kind()
                        );
                        503u16
                    })?;
                Ok((message, Some((read, original))))
            })
            .map_err(|_| 503u16)
            .and_then(|result| result)?;
        eprintln!(
            "FP005_OWNED_POST_PHASE PHASE=owned-read-pair MS={} SINCE_POST_MS={}",
            read_started.elapsed().as_millis(),
            post_started.elapsed().as_millis()
        );
        let signed_started = Instant::now();
        let signed_mode = if unsigned.is_some() { "new" } else { "retry" };
        if let Some((read, original)) = unsigned {
            history
                .persist_signed(
                    store,
                    run_id,
                    owned.owner,
                    original,
                    &read,
                    profile,
                    control.planner,
                    policy,
                    principal,
                    intent_id,
                    preparation_id,
                    wire,
                    auth_clock,
                )
                .map_err(|error| {
                    eprintln!(
                        "FP005_OWNED_SUBMIT_REFUSAL PHASE=persist-signed CLASS={:?}",
                        error
                    );
                    demo_status(error)
                })?;
        } else {
            // The existing Signed retry verifies packet/FIRST/lifetime using
            // its actual held Signed-time bank before any new native capture.
            history
                .retry_signed(
                    store,
                    run_id,
                    owned.owner,
                    profile,
                    control.planner,
                    policy,
                    principal,
                    intent_id,
                    preparation_id,
                    wire,
                    auth_clock,
                )
                .map_err(demo_status)?;
        }
        eprintln!(
            "FP005_OWNED_POST_PHASE PHASE=persist-signed MODE={signed_mode} MS={} SINCE_POST_MS={}",
            signed_started.elapsed().as_millis(),
            post_started.elapsed().as_millis()
        );
        let rpc = control.source.concrete_rpc().map_err(|_| 503u16)?;
        if rpc.endpoint() != owned.profile.endpoint()
            || rpc.transport() != crate::rpc::RpcTransport::Loopback
        {
            return Err(503);
        }
        // The original request authenticated once. Every actual Sender cut
        // refreshes the Clock and revalidates that principal's live session and
        // native role under the existing Store commit owner.
        let _ = head;
        let mut fresh_auth = auth_clock;
        // Store/Sender's commit cuts bind this fresh Clock to the original
        // principal's current session generation, resource and native role.
        let flight_started = Instant::now();
        let flight = Sender::new(store, owned.profile.bindings().program).submit_owned_demo(
            intent_id,
            &message,
            &mut history.borrow().map_err(demo_status)?,
            owned.owner,
            rpc,
            owned.profile,
            control.planner,
            policy,
            principal,
            preparation_id,
            owned.deploy_slot,
            &mut fresh_auth,
        );
        eprintln!("FP005_OWNED_POST_PHASE PHASE=sender-flight MS={} SINCE_POST_MS={} SUBMITTED={} RECONCILED={}",
            flight_started.elapsed().as_millis(), post_started.elapsed().as_millis(),
            flight.submitted.is_ok(), flight.reconciled.is_ok());
        // Both results were already produced; submit refusal never skips the
        // actual Accounts/terminal reconciliation owner.
        for (phase, error) in [
            ("submitted", flight.submitted.as_ref().err()),
            ("reconciled", flight.reconciled.as_ref().err()),
        ] {
            if let Some(error) = error {
                let class = match error {
                    crate::sender::SenderError::Store(_) => "Store".to_owned(),
                    crate::sender::SenderError::Packet(_) => "Packet".to_owned(),
                    closed => format!("{:?}", closed),
                };
                eprintln!("FP005_OWNED_SUBMIT_REFUSAL PHASE={} CLASS={}", phase, class);
            }
        }
        flight.submitted.map_err(demo_sender_status)?;
        flight.reconciled.map_err(demo_sender_status)?;
        let tracking_started = Instant::now();
        let tracking = store
            .capture_owned_demo_lifecycle_tracking(
                &mut history.borrow().map_err(demo_status)?,
                owned.owner,
                owned.profile,
                intent_id,
            )
            .map_err(demo_status)?
            .ok_or(503u16)?;
        let body = demo_tracking_json(&tracking)?;
        eprintln!(
            "FP005_OWNED_POST_PHASE PHASE=final-tracking MS={} SINCE_POST_MS={}",
            tracking_started.elapsed().as_millis(),
            post_started.elapsed().as_millis()
        );
        Ok(body)
    }
    fn owned_demo_outcome(
        &self,
        store: &mut Store,
        outcome: &DemoRunOutcome,
        history: &mut crate::store::SameRunOriginalHistory,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
    ) -> Result<Vec<u8>, u16> {
        let cut = store
            .capture_owned_demo_run(history, owner, profile)
            .map_err(demo_status)?;
        self.owned_demo_outcome_cut(outcome, cut, profile)
    }
    fn owned_demo_outcome_cut(
        &self,
        outcome: &DemoRunOutcome,
        cut: crate::store::DemoRunSnapshot,
        profile: &crate::reconcile::LocalRehearsalProfile,
    ) -> Result<Vec<u8>, u16> {
        let run = cut.run();
        if run.run_id != outcome.run_id
            || run.fixture != outcome.fixture
            || run.match_id != outcome.match_id
            || run.source_digest != outcome.source_digest
            || run.profile_digest != outcome.profile_digest
            || run.genesis != outcome.genesis
            || run.program != outcome.program
            || run.operator != outcome.operator
            || run.start_ms != outcome.start_ms
            || outcome.cursor > run.cursor
            || outcome.context_slot > run.context_slot
            || outcome.config_seq > run.config_seq
            || outcome.intent_ids.len() > 100
        {
            return Err(503);
        }
        let mut intents = Vec::new();
        for id in &outcome.intent_ids {
            let intent = cut
                .intents()
                .iter()
                .find(|intent| intent.id == *id)
                .ok_or(503u16)?;
            let command = decode_command(&intent.command).map_err(|_| 503u16)?;
            if command_id(&command).map_err(|_| 503u16)? != *id
                || command.basis.seq > outcome.cursor
            {
                return Err(503);
            }
            intents.push(demo_intent_json(
                &command,
                id,
                outcome.operator,
                profile.bindings().roles,
                outcome.config_seq,
            )?);
        }
        // A saved command is historical data, not renewed send eligibility.
        demo_run_json(outcome, intents)
    }
    fn dispatch_owned_demo_request(
        &self,
        head: &RequestHead<'_>,
        body: &[u8],
        route: Route,
        store: Option<&mut Store>,
        view: &mut Option<crate::store::OwnedCurrentFullReadView>,
        owned: &mut OwnedDemoHttpContext<'_>,
        start: Instant,
    ) -> Vec<u8> {
        if body.len() != head.length {
            return self.refusal(400, false, false);
        }
        if matches!(&owned, OwnedDemoHttpContext::UnsignedDevnet(_)) {
            view.take();
            return self.dispatch_devnet_unsigned_request(head, body, route, store, owned, start);
        }
        #[cfg(test)]
        if matches!(&owned, OwnedDemoHttpContext::Selected { .. })
            && !matches!(&route, Route::Demo(_))
        {
            view.take();
            return self.refusal(503, false, false);
        }
        match route {
            Route::Demo(cors) => {
                view.take();
                let result = store
                    .ok_or(503u16)
                    .and_then(|store| self.execute_demo_in(head, body, store, Some(owned)));
                match result {
                    Ok(body) => self.wire(200, &body, cors, false, head.path),
                    Err(status) => self.demo_refusal(status, cors),
                }
            }
            Route::Read(cors) if head.path == "/v1/demo/catalog" => {
                self.dispatch(head, body, Route::Read(cors), store)
            }
            Route::Read(cors) => {
                if head.path == "/markets" {
                    #[cfg(feature = "fp005-custody-controls")]
                    if !crate::local_run::owned_read_cost::open() {
                        crate::local_run::owned_read_cost::begin();
                    }
                    eprintln!(
                        "FP005_OWNED_MARKETS_READ STAGE=dispatch-begin ELAPSED_MS={}",
                        start.elapsed().as_millis()
                    );
                }
                let Some(store) = store else {
                    view.take();
                    return self.unavailable_read_wire(cors, head.path);
                };
                let Some(control) = self.demo_control.as_ref() else {
                    view.take();
                    return self.unavailable_read_wire(cors, head.path);
                };
                if self.owned_demo_http_binding(store, control, owned).is_err() {
                    view.take();
                    return self.unavailable_read_wire(cors, head.path);
                }
                let owned = match owned {
                    OwnedDemoHttpContext::Local(local) => local,
                    OwnedDemoHttpContext::UnsignedDevnet(_) => {
                        view.take();
                        return self.unavailable_read_wire(cors, head.path);
                    }
                    #[cfg(test)]
                    OwnedDemoHttpContext::Selected { .. } => {
                        view.take();
                        return self.unavailable_read_wire(cors, head.path);
                    }
                };
                if view
                    .as_ref()
                    .is_some_and(|current| current.run_id() != owned.selection.run_id)
                {
                    view.take();
                    return self.unavailable_read_wire(cors, head.path);
                }
                if is_buy_quote_read(head.path) || is_claim_quote_read(head.path) {
                    let result = self.confirmed_demo_user_quote(head, store, owned, start);
                    return match result {
                        Ok(body) => self.wire(200, &body, cors, false, head.path),
                        Err(status) => self.problem_wire(status, cors),
                    };
                }
                if is_public_user_preparation_read(head.path) {
                    let result = self.public_user_preparation_response(head, store, owned, start);
                    return match result {
                        Ok(body) => self.wire(200, &body, cors, false, head.path),
                        Err(status) => self.problem_wire(status, cors),
                    };
                }
                if head.path.ends_with("/current-source") {
                    let result = self.confirmed_demo_current_source(head.path, store, owned, start);
                    return match result {
                        Ok(body) => self.wire(200, &body, cors, false, head.path),
                        Err(status) => self.problem_wire(status, cors),
                    };
                }
                if matches!(&owned.history, OwnedLocalDemoHistory::Pair(_))
                    && head.path.starts_with("/v1/demo/runs/")
                    && !head.path.contains("/markets/")
                {
                    let result = (|| -> Result<Vec<u8>, u16> {
                        if Self::remaining_owned_local_read(start, true).is_err() {
                            return Err(503);
                        }
                        if head.path.contains("/intents/") {
                            let (run, id, suffix) = demo_lifecycle_path(head.path)?;
                            if !suffix.is_empty() {
                                return Err(404);
                            }
                            owned
                                .history
                                .validate_selection(&owned.selection, run)
                                .map_err(demo_status)?;
                            // A latched Fault may expose only its exact prepared
                            // safety Pause. Tracking never renews send eligibility.
                            owned
                                .history
                                .capture_lifecycle_run(store, owned.owner, owned.profile, run, id)
                                .map_err(demo_status)?;
                            let tracking = store
                                .capture_owned_demo_lifecycle_tracking(
                                    &mut owned.history.borrow().map_err(demo_status)?,
                                    owned.owner,
                                    owned.profile,
                                    id,
                                )
                                .map_err(demo_status)?
                                .ok_or(404u16)?;
                            return demo_tracking_json(&tracking);
                        }
                        let run = demo_run_id(head.path, false)?;
                        owned
                            .history
                            .validate_selection(&owned.selection, run)
                            .map_err(demo_status)?;
                        let OwnedLocalDemoHistory::Pair(pair) = &mut owned.history else {
                            return Err(503);
                        };
                        let snapshot = store
                            .capture_owned_fixed_pair_operator_reconstruction(
                                pair,
                                owned.owner,
                                owned.profile,
                                run,
                            )
                            .map_err(|error| {
                                eprintln!(
                                    "FP005_OWNED_RUN_READ PHASE=capture-refused ELAPSED_MS={}",
                                    start.elapsed().as_millis()
                                );
                                demo_status(error)
                            })?;
                        let result = retained_pair_reconstruction_run_json(
                            &snapshot,
                            owned.profile.bindings().roles,
                        );
                        eprintln!(
                            "FP005_OWNED_RUN_READ PHASE={} ELAPSED_MS={}",
                            if result.is_ok() {
                                "serialized"
                            } else {
                                "serialize-refused"
                            },
                            start.elapsed().as_millis()
                        );
                        result
                    })();
                    if Self::remaining_owned_local_read(start, true).is_err() {
                        eprintln!(
                            "FP005_OWNED_RUN_READ PHASE=deadline-refused ELAPSED_MS={}",
                            start.elapsed().as_millis()
                        );
                        return self.problem_wire(503, cors);
                    }
                    return match result {
                        Ok(body) => self.wire(200, &body, cors, false, head.path),
                        Err(status) => self.problem_wire(status, cors),
                    };
                }
                let Ok(mut history) = owned.history.borrow() else {
                    view.take();
                    return self.unavailable_read_wire(cors, head.path);
                };
                self.dispatch_owned_request(
                    head,
                    body,
                    Route::Read(cors),
                    Some(store),
                    view,
                    &mut history,
                    owned.owner,
                    owned.profile,
                    start,
                )
            }
            other => self.dispatch(head, body, other, store),
        }
    }
    /// Borrow the actual fresh runtime owned by Main; no owner is reconstructed
    /// from SQL, PID, DTO or a request. The ordinary adapters remain unchanged.
    pub fn response_with_owned_demo(
        &mut self,
        request: &[u8],
        store: &mut Store,
        history: &mut Option<crate::store::SameRunOriginalHistory>,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        expected_index: &crate::indexer::store::IndexBinding,
        selection: OwnedDemoRunSelection<'_>,
        deploy_slot: u64,
    ) -> Vec<u8> {
        let start = Instant::now();
        let mut view = self.owned_public_read_view.take();
        let mut owned = OwnedDemoHttpContext::Local(OwnedLocalDemoHttpContext {
            history: OwnedLocalDemoHistory::Single(history),
            owner,
            profile,
            expected_index,
            deploy_slot,
            selection,
        });
        let response =
            self.response_core_dispatch(request, Some(store), |head, body, route, store| {
                self.dispatch_owned_demo_request(
                    head, body, route, store, &mut view, &mut owned, start,
                )
            });
        if view.is_some() {
            self.owned_public_read_view = view;
        } else {
            self.withdraw_public_read_view_in(true);
        }
        response
    }
    pub fn serve_ready_with_owned_demo(
        &mut self,
        store: &mut Store,
        history: &mut Option<crate::store::SameRunOriginalHistory>,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        expected_index: &crate::indexer::store::IndexBinding,
        selection: OwnedDemoRunSelection<'_>,
        deploy_slot: u64,
    ) -> io::Result<bool> {
        self.listener.set_nonblocking(true)?;
        let accepted = self.listener.accept();
        self.listener.set_nonblocking(false)?;
        let (mut stream, _) = match accepted {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(error) => return Err(error),
        };
        let start = Instant::now();
        stream.set_nonblocking(false)?;
        let mut view = self.owned_public_read_view.take();
        let mut owned = OwnedDemoHttpContext::Local(OwnedLocalDemoHttpContext {
            history: OwnedLocalDemoHistory::Single(history),
            owner,
            profile,
            expected_index,
            deploy_slot,
            selection,
        });
        let response = self
            .read_frame_dispatch(
                &mut stream,
                start,
                Some(store),
                |head, body, route, store| {
                    self.dispatch_owned_demo_request(
                        head, body, route, store, &mut view, &mut owned, start,
                    )
                },
            )
            .unwrap_or_else(|_| self.refusal(400, false, false));
        if view.is_some() {
            self.owned_public_read_view = view;
        } else {
            self.withdraw_public_read_view_in(true);
        }
        let _ = self.write_response(&mut stream, start, &response);
        Ok(true)
    }
}
fn owned_http_raw_bytes(
    original: &crate::local_run::OwnedOriginalDemoPreparation,
) -> Option<usize> {
    let accounts = original.snapshot().original().exchange();
    [
        accounts.request_body(),
        accounts.response_body(),
        original.latest().request_body(),
        original.latest().response_body(),
        original.height().request_body(),
        original.height().response_body(),
    ]
    .into_iter()
    .try_fold(0usize, |total, raw| total.checked_add(raw.len()))
}
#[cfg(test)]
mod owned_http_lifecycle_guard_tests {
    use super::*;
    #[test]
    fn retained_pair_read_accepts_verified_work_after_ingress_deadline() {
        let started = Instant::now() - Duration::from_secs(3);
        assert!(
            LocalApi::remaining(started).is_err(),
            "ordinary API retains two-second limit"
        );
        assert!(
            LocalApi::remaining_owned_local_read(started, false).is_err(),
            "unretained local read keeps ordinary deadline"
        );
        assert!(
            LocalApi::remaining_owned_local_read(started, true).is_ok(),
            "RETAINED_PAIR_COMPLETED_READ_BUDGET_REQUIRED"
        );
    }
    #[test]
    fn retained_pair_read_deadline_is_finite_and_not_renewed() {
        let started = Instant::now() - Duration::from_secs(61);
        assert!(
            LocalApi::remaining_owned_local_read(started, true).is_err(),
            "late read must refuse"
        );
        assert!(LocalApi::remaining(started).is_err());
    }
    #[test]
    fn retained_pair_response_completes_large_body_after_ingress_deadline() {
        let api = LocalApi::bind(
            "127.0.0.1:0",
            ProjectionCache {
                markets: b"{}".to_vec(),
                health: b"{}".to_vec(),
            },
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        let bytes = vec![42u8; 1_048_576];
        let expected = bytes.clone();
        let reader = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(25));
            let mut actual = Vec::new();
            client.read_to_end(&mut actual).unwrap();
            actual
        });
        api.write_response_in(
            &mut server,
            Instant::now() - Duration::from_secs(3),
            &bytes,
            true,
        )
        .unwrap();
        drop(server);
        assert_eq!(
            reader.join().unwrap(),
            expected,
            "RETAINED_PAIR_RESPONSE_BODY_MUST_COMPLETE"
        );
    }

    #[test]
    fn owned_http_chain_binding_requires_all_three_exact_bindings() {
        let actual = ([1; 32], [2; 32]);
        let marker = "OWNED_HTTP_CHAIN_BINDING_REQUIRED";
        assert!(
            owned_http_chain_binding_matches(actual, actual, actual),
            "{marker}"
        );
        assert!(!owned_http_chain_binding_matches(
            actual,
            ([3; 32], [2; 32]),
            actual
        ));
        assert!(!owned_http_chain_binding_matches(
            actual,
            actual,
            ([1; 32], [3; 32])
        ));
    }
    #[test]
    fn owned_http_preparation_retention_refuses_count_bytes_and_overflow() {
        assert!(owned_http_retention_fits(1, 4, 6, 2, 10));
        assert!(!owned_http_retention_fits(2, 4, 6, 2, 10));
        assert!(!owned_http_retention_fits(1, 4, 7, 2, 10));
        assert!(!owned_http_retention_fits(1, usize::MAX, 1, 2, usize::MAX));
    }
    #[test]
    fn ordinary_api_has_no_owned_history_or_preparation_capability() {
        let api = LocalApi::bind(
            "127.0.0.1:0",
            ProjectionCache {
                markets: b"{}".to_vec(),
                health: b"{}".to_vec(),
            },
        )
        .unwrap();
        assert!(api.owned_preparations.lock().unwrap().is_empty());
        assert!(api.owned_public_read_view.is_none());
        assert!(api.owned_read_binding().is_err());
    }
}
impl LocalApi {
    #[cfg(feature = "fp005-custody-controls")]
    pub(crate) fn arm_owned_idle_probe(&mut self, signal: std::sync::mpsc::Sender<()>) {
        self.owned_probe_tick_begin = None;
        self.owned_probe_tick_span = None;
        self.owned_probe_idle_signal = Some(signal);
    }
    #[cfg(feature = "fp005-custody-controls")]
    pub(crate) fn signal_owned_idle_probe(&mut self) {
        if let Some(signal) = self.owned_probe_idle_signal.take() {
            let began = Instant::now();
            if signal.send(()).is_ok() {
                self.owned_probe_tick_begin = Some(began);
            }
        }
    }
    #[cfg(feature = "fp005-custody-controls")]
    pub(crate) fn finish_owned_idle_probe(&mut self) {
        if let Some(began) = self.owned_probe_tick_begin.take() {
            self.owned_probe_tick_span = Some((began, Instant::now()));
        }
    }
    #[cfg(feature = "fp005-custody-controls")]
    pub(crate) fn take_owned_probe_tick_span(&mut self) -> Option<(Instant, Instant)> {
        self.owned_probe_tick_span.take()
    }
    #[cfg(feature = "fp005-custody-controls")]
    pub(crate) fn take_owned_probe_accept(&mut self) -> Option<(SocketAddr, Instant)> {
        self.owned_probe_last_accept.take()
    }
    fn owned_selected_demo_outcome(
        &self,
        store: &mut Store,
        outcome: &DemoRunOutcome,
        history: &mut OwnedLocalDemoHistory<'_>,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
    ) -> Result<Vec<u8>, u16> {
        let cut = history
            .capture_run(store, owner, profile, outcome.run_id)
            .map_err(demo_status)?;
        self.owned_demo_outcome_cut(outcome, cut, profile)
    }
    pub(crate) fn response_with_retained_owned_demo(
        &mut self,
        request: &[u8],
        store: &mut Store,
        history: OwnedLocalDemoHistory<'_>,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        expected_index: &crate::indexer::store::IndexBinding,
        selection: OwnedDemoRunSelection<'_>,
        deploy_slot: u64,
    ) -> Vec<u8> {
        let start = Instant::now();
        let mut view = self.owned_public_read_view.take();
        let mut owned = OwnedDemoHttpContext::Local(OwnedLocalDemoHttpContext {
            history,
            owner,
            profile,
            expected_index,
            deploy_slot,
            selection,
        });
        let response =
            self.response_core_dispatch(request, Some(store), |head, body, route, store| {
                self.dispatch_owned_demo_request(
                    head, body, route, store, &mut view, &mut owned, start,
                )
            });
        if view.is_some() {
            self.owned_public_read_view = view;
        } else {
            self.withdraw_public_read_view_in(true);
        }
        response
    }
    pub(crate) fn serve_ready_with_retained_owned_demo(
        &mut self,
        store: &mut Store,
        history: OwnedLocalDemoHistory<'_>,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        expected_index: &crate::indexer::store::IndexBinding,
        selection: OwnedDemoRunSelection<'_>,
        deploy_slot: u64,
    ) -> io::Result<(bool, bool)> {
        let was_started = history.is_started();
        let retained_pair = matches!(&history, OwnedLocalDemoHistory::Pair(_));
        #[cfg(feature = "fp005-custody-controls")]
        {
            self.owned_probe_last_accept = None;
        }
        self.listener.set_nonblocking(true)?;
        let accepted = self.listener.accept();
        self.listener.set_nonblocking(false)?;
        let (mut stream, peer) = match accepted {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                return Ok((false, was_started))
            }
            Err(error) => return Err(error),
        };
        #[cfg(feature = "fp005-custody-controls")]
        {
            self.owned_probe_last_accept = Some((peer, Instant::now()));
        }
        #[cfg(not(feature = "fp005-custody-controls"))]
        let _ = peer;
        let start = Instant::now();
        stream.set_nonblocking(false)?;
        // One closed numeric cost summary per owned request (diagnostic build).
        #[cfg(feature = "fp005-custody-controls")]
        crate::local_run::owned_read_cost::begin();
        let mut request_kind = "unread";
        let mut view = self.owned_public_read_view.take();
        let mut owned = OwnedDemoHttpContext::Local(OwnedLocalDemoHttpContext {
            history,
            owner,
            profile,
            expected_index,
            deploy_slot,
            selection,
        });
        let response = self
            .read_frame_dispatch(
                &mut stream,
                start,
                Some(store),
                |head, body, route, store| {
                    request_kind = owned_request_kind(head.path);
                    self.dispatch_owned_demo_request(
                        head, body, route, store, &mut view, &mut owned, start,
                    )
                },
            )
            .unwrap_or_else(|_| self.refusal(400, false, false));
        if view.is_some() {
            self.owned_public_read_view = view;
        } else {
            self.withdraw_public_read_view_in(true);
        }
        let is_started = match &owned {
            OwnedDemoHttpContext::Local(local) => local.history.is_started(),
            OwnedDemoHttpContext::UnsignedDevnet(_) => false,
            #[cfg(test)]
            OwnedDemoHttpContext::Selected { .. } => false,
        };
        let write = self.write_response_in(&mut stream, start, &response, retained_pair);
        if retained_pair {
            eprintln!(
                "FP005_OWNED_LOCAL_RESPONSE STAGE={} ROUTE={} ELAPSED_MS={}",
                if write.is_ok() {
                    "write-complete"
                } else {
                    "write-refused"
                },
                request_kind,
                start.elapsed().as_millis()
            );
        }
        #[cfg(feature = "fp005-custody-controls")]
        if let Some(cost) = crate::local_run::owned_read_cost::take() {
            let ms = |ns: u128| ns / 1_000_000;
            eprintln!(
                concat!(
                    "FP005_OWNED_REQUEST_COST KIND={} TOTAL_MS={} WINDOWS={} LSOF_MS={} PIN_MS={} ",
                    "RPC_N={} RPC_MS={} SQL_VERIFY_N={} SQL_VERIFY_HITS={} SQL_VERIFY_MS={}"
                ),
                request_kind,
                start.elapsed().as_millis(),
                cost.windows,
                ms(cost.lsof_ns),
                ms(cost.pin_ns),
                cost.rpc_n,
                ms(cost.rpc_ns),
                cost.sql_verify_n,
                cost.sql_verify_hits,
                ms(cost.sql_verify_ns)
            );
        }
        Ok((true, is_started))
    }
}

// END FP005 OWNED HTTP LIFECYCLE.

// BEGIN FP005 DEVNET UNSIGNED HTTP BORROW.
// The selected historical/prepared run and fresh confirmed source are DATA.
// Held lifecycle Signed/Relay remains distinct from financial FULL/current and user preparation.
fn unsigned_devnet_http_route_allowed(path: &str, route: &Route) -> bool {
    match route {
        Route::Demo(_) => {
            path == "/v1/demo/runs"
                || demo_run_id(path, true).is_ok()
                || demo_lifecycle_path(path)
                    .is_ok_and(|(_, _, suffix)| matches!(suffix, "prepare" | "submit"))
        }
        Route::Read(_) => {
            // FP-059 2b: the retained run's restricted planned projection.
            matches!(path, "/markets" | "/health")
                || path == "/v1/demo/catalog"
                || demo_run_id(path, false).is_ok()
                || demo_source_path(path).is_ok()
                || demo_lifecycle_path(path).is_ok_and(|(_, _, suffix)| suffix.is_empty())
        }
        Route::Auth(_) | Route::Preflight => true,
        Route::Social(_) => false,
    }
}
pub(crate) fn devnet_unsigned_http_outcome_json(
    snapshot: &DemoRunSnapshot,
    outcome: &DemoRunOutcome,
    roles: ExpectedRoles,
) -> Result<Vec<u8>, u16> {
    // Validate every retained historical row before selecting immutable retry data.
    retained_pair_reconstruction_run_json(snapshot, roles)?;
    let run = snapshot.run();
    if run.run_id != outcome.run_id
        || run.fixture != outcome.fixture
        || run.match_id != outcome.match_id
        || run.source_digest != outcome.source_digest
        || run.profile_digest != outcome.profile_digest
        || run.genesis != outcome.genesis
        || run.program != outcome.program
        || run.operator != outcome.operator
        || run.start_ms != outcome.start_ms
        || run.consent_version != outcome.consent_version
        || outcome.cursor > run.cursor
        || outcome.context_slot > run.context_slot
        || outcome.config_seq > run.config_seq
        || outcome.intent_ids.len() > 100
    {
        return Err(503);
    }
    let mut intents = Vec::new();
    let mut seen = BTreeSet::new();
    for id in &outcome.intent_ids {
        let mut rows = snapshot.intents().iter().filter(|i| i.id == *id);
        let intent = rows.next().ok_or(503u16)?;
        if rows.next().is_some() || !seen.insert(*id) {
            return Err(503);
        }
        let command = decode_command(&intent.command).map_err(|_| 503u16)?;
        if command_id(&command).map_err(|_| 503u16)? != *id || command.basis.seq > outcome.cursor {
            return Err(503);
        }
        intents.push(demo_intent_json(
            &command,
            id,
            outcome.operator,
            roles,
            outcome.config_seq,
        )?);
    }
    demo_run_json(outcome, intents)
}
impl LocalApi {
    fn unsigned_devnet_demo_http_binding(
        &self,
        store: &Store,
        control: &DemoControl,
        runtime: &crate::store::DevnetUnsignedHttpRuntime,
    ) -> Result<(), u16> {
        runtime
            .validate(store, control.planner)
            .map_err(demo_status)?;
        let profile = runtime.profile().map_err(demo_status)?;
        let b = DemoProfile::bindings(profile);
        if control.profile.mode() != DemoTransportMode::Devnet
            || control.profile.digest() != profile.digest()
            || control.profile.endpoint() != profile.endpoint()
            || control.profile.bindings() != b
            || !owned_http_chain_binding_matches(
                store.chain_binding().map_err(|_| 503u16)?.ok_or(503u16)?,
                self.owned_read_binding().map_err(|_| 503u16)?,
                (b.genesis, b.program),
            )
        {
            return Err(503);
        }
        Ok(())
    }
    fn execute_owned_devnet_unsigned(
        &self,
        input: DemoInput,
        store: &mut Store,
        control: &DemoControl,
        principal: &crate::auth::VerifiedWalletPrincipal,
        runtime: &mut crate::store::DevnetUnsignedHttpRuntime,
    ) -> Result<Vec<u8>, u16> {
        self.unsigned_devnet_demo_http_binding(store, control, runtime)?;
        let policy = &self.wallet_auth.as_ref().ok_or(503u16)?.policy;
        if let DemoInput::Prepare(run, id, request) = input {
            let preparation = store
                .prepare_retained_devnet_http(
                    runtime,
                    control.planner,
                    policy,
                    principal,
                    run,
                    id,
                    &request,
                    auth_clock,
                )
                .map_err(demo_status)?;
            let selected = (|| -> Result<Vec<u8>, u16> {
                let tracking = store
                    .capture_retained_devnet_prepared_intent(runtime, control.planner, run, id)
                    .map_err(demo_status)?;
                if tracking.preparation != preparation {
                    return Err(503);
                }
                bounded_json(&demo_preparation_json(&tracking.preparation)?).map_err(|_| 503)
            })();
            if selected.is_err() {
                runtime.poison();
            }
            return selected;
        }
        if let DemoInput::Submit(run, id, preparation_id, wire) = input {
            let flight = store
                .submit_retained_devnet_http(
                    runtime,
                    control.planner,
                    policy,
                    principal,
                    run,
                    id,
                    preparation_id,
                    &wire,
                    auth_clock,
                )
                .map_err(demo_status)?;
            // Both have already run. Submit refusal never bypasses Accounts.
            flight.submitted.map_err(demo_sender_status)?;
            flight.reconciled.map_err(demo_sender_status)?;
            let tracking = store
                .capture_retained_devnet_prepared_intent(runtime, control.planner, run, id)
                .map_err(demo_status)?;
            return demo_tracking_json(&tracking);
        }
        let out = match input {
            DemoInput::Start(request) => store.start_retained_devnet_unsigned_http(
                runtime,
                control.planner,
                policy,
                principal,
                &request,
                auth_clock,
            ),
            DemoInput::Advance(request) => store.advance_retained_devnet_unsigned_http(
                runtime,
                control.planner,
                policy,
                principal,
                &request,
                auth_clock,
            ),
            DemoInput::Prepare(..) | DemoInput::Submit(..) => return Err(503),
        }
        .map_err(demo_status)?;
        let selected = (|| -> Result<Vec<u8>, u16> {
            let cut = store
                .capture_retained_devnet_unsigned_http(runtime, control.planner)
                .map_err(demo_status)?;
            devnet_unsigned_http_outcome_json(
                &cut,
                &out,
                runtime.profile().map_err(demo_status)?.bindings().roles,
            )
        })();
        if selected.is_err() {
            runtime.poison();
        }
        selected
    }
    fn dispatch_devnet_unsigned_request(
        &self,
        head: &RequestHead<'_>,
        body: &[u8],
        route: Route,
        store: Option<&mut Store>,
        owned: &mut OwnedDemoHttpContext<'_>,
        start: Instant,
    ) -> Vec<u8> {
        if !unsigned_devnet_http_route_allowed(head.path, &route) {
            return self.refusal(503, false, false);
        }
        match route {
            Route::Demo(cors) => {
                if Self::remaining(start).is_err() {
                    return self.demo_refusal(503, cors);
                }
                let result = store
                    .ok_or(503u16)
                    .and_then(|store| self.execute_demo_in(head, body, store, Some(owned)));
                if result.is_ok() && Self::remaining(start).is_err() {
                    // A late response is delivery UNKNOWN, not proof loss.
                    // Retain exact native Signed/Relay custody for explicit retry.
                    return self.demo_refusal(503, cors);
                }
                match result {
                    Ok(body) => self.wire(200, &body, cors, false, head.path),
                    Err(status) => self.demo_refusal(status, cors),
                }
            }
            Route::Read(cors) if head.path == "/v1/demo/catalog" => {
                match self.demo_read(head.path, store) {
                    Ok(body) => self.wire(200, &body, cors, false, head.path),
                    Err(status) => self.demo_refusal(status, cors),
                }
            }
            Route::Read(cors) if matches!(head.path, "/markets" | "/health") => {
                // Any refusal, including before the first Advance, is 503.
                match self.devnet_unsigned_projection_read(head.path, store, owned, start) {
                    Ok(body) => self.wire(200, &body, cors, false, head.path),
                    Err(_) => self.problem_wire(503, cors),
                }
            }
            Route::Read(cors) => {
                let result = (|| -> Result<Vec<u8>, u16> {
                    if Self::remaining(start).is_err() {
                        return Err(503);
                    }
                    let store = store.ok_or(503u16)?;
                    let control = self.demo_control.as_ref().ok_or(503u16)?;
                    let OwnedDemoHttpContext::UnsignedDevnet(runtime) = owned else {
                        return Err(503);
                    };
                    self.unsigned_devnet_demo_http_binding(store, control, runtime)?;
                    if let Ok((run, market)) = demo_source_path(head.path) {
                        if run != runtime.run_id().map_err(demo_status)? {
                            return Err(404);
                        }
                        let observation = store
                            .observe_retained_devnet_source(runtime, control.planner, run, market)
                            .map_err(demo_status)?;
                        let bytes = confirmed_source_observation_json(
                            runtime.profile().map_err(demo_status)?,
                            observation.capture(),
                            observation.bank(),
                            control.planner,
                        )?;
                        store
                            .validate_retained_devnet_source(runtime, control.planner, &observation)
                            .map_err(demo_status)?;
                        Self::remaining(start).map_err(|_| 503u16)?;
                        return Ok(bytes);
                    }
                    if let Ok((run, id, suffix)) = demo_lifecycle_path(head.path) {
                        if !suffix.is_empty() {
                            return Err(503);
                        }
                        let tracking = store
                            .capture_retained_devnet_prepared_intent(
                                runtime,
                                control.planner,
                                run,
                                id,
                            )
                            .map_err(demo_status)?;
                        Self::remaining(start).map_err(|_| 503u16)?;
                        return demo_tracking_json(&tracking);
                    }
                    if demo_run_id(head.path, false)? != runtime.run_id().map_err(demo_status)? {
                        return Err(404);
                    }
                    let cut = store
                        .capture_retained_devnet_unsigned_http(runtime, control.planner)
                        .map_err(demo_status)?;
                    if Self::remaining(start).is_err() {
                        return Err(503);
                    }
                    retained_pair_reconstruction_run_json(
                        &cut,
                        runtime.profile().map_err(demo_status)?.bindings().roles,
                    )
                })();
                match result {
                    Ok(body) => self.wire(200, &body, cors, false, head.path),
                    Err(status) => self.demo_refusal(status, cors),
                }
            }
            Route::Auth(cors) => self.dispatch(head, body, Route::Auth(cors), store),
            Route::Preflight => self.dispatch(head, body, Route::Preflight, store),
            Route::Social(_) => self.refusal(503, false, false),
        }
    }
    /// FP-059 2b: `/markets` or `/health` from the retained run's planned cut.
    /// No provider call, no financial or current-chain claim, no owner move.
    fn devnet_unsigned_projection_read(
        &self,
        path: &str,
        store: Option<&mut Store>,
        owned: &mut OwnedDemoHttpContext<'_>,
        start: Instant,
    ) -> Result<Vec<u8>, u16> {
        Self::remaining(start).map_err(|_| 503u16)?;
        let store = store.ok_or(503u16)?;
        let control = self.demo_control.as_ref().ok_or(503u16)?;
        let OwnedDemoHttpContext::UnsignedDevnet(runtime) = owned else {
            return Err(503);
        };
        self.unsigned_devnet_demo_http_binding(store, control, runtime)?;
        let cache = store
            .capture_retained_devnet_planned_projection(runtime, control.planner)
            .map_err(|_| 503u16)?;
        let cache = if self.public_edge.is_some() {
            without_match_context(&cache).map_err(|_| 503u16)?
        } else {
            cache
        };
        Self::remaining(start).map_err(|_| 503u16)?;
        Ok(if path == "/health" {
            cache.health_json().to_vec()
        } else {
            cache.markets_json().to_vec()
        })
    }
    /// Borrow the configured same-Store lifecycle runtime; no SQL restoration.
    /// This library adapter performs no startup, deployment or source admission.
    pub fn response_with_devnet_unsigned_demo(
        &mut self,
        request: &[u8],
        store: &mut Store,
        runtime: &mut crate::store::DevnetUnsignedHttpRuntime,
    ) -> Vec<u8> {
        self.withdraw_public_read_view_in(true);
        let start = Instant::now();
        let mut view = None;
        let mut owned = OwnedDemoHttpContext::UnsignedDevnet(runtime);
        self.response_core_dispatch(request, Some(store), |head, body, route, store| {
            self.dispatch_owned_demo_request(head, body, route, store, &mut view, &mut owned, start)
        })
    }
    pub fn serve_ready_with_devnet_unsigned_demo(
        &mut self,
        store: &mut Store,
        runtime: &mut crate::store::DevnetUnsignedHttpRuntime,
    ) -> io::Result<bool> {
        self.withdraw_public_read_view_in(true);
        self.listener.set_nonblocking(true)?;
        let accepted = self.listener.accept();
        self.listener.set_nonblocking(false)?;
        let (mut stream, _) = match accepted {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(error) => return Err(error),
        };
        let start = Instant::now();
        stream.set_nonblocking(false)?;
        let mut view = None;
        let mut owned = OwnedDemoHttpContext::UnsignedDevnet(runtime);
        let response = self
            .read_frame_dispatch(
                &mut stream,
                start,
                Some(store),
                |head, body, route, store| {
                    self.dispatch_owned_demo_request(
                        head, body, route, store, &mut view, &mut owned, start,
                    )
                },
            )
            .unwrap_or_else(|_| self.refusal(400, false, false));
        let _ = self.write_response(&mut stream, start, &response);
        Ok(true)
    }
}
#[cfg(test)]
mod devnet_http_route_controls {
    use super::*;
    #[test]
    fn retained_routes_accept_only_catalog_selected_run_start_advance_prepare_source_intent_auth() {
        let id = "01".repeat(32);
        assert!(unsigned_devnet_http_route_allowed(
            &format!("/v1/demo/runs/1/intents/{id}/prepare"),
            &Route::Demo(true)
        ));
        assert!(unsigned_devnet_http_route_allowed(
            &format!("/v1/demo/runs/1/intents/{id}"),
            &Route::Read(true)
        ));
        assert!(unsigned_devnet_http_route_allowed(
            &format!("/v1/demo/runs/1/markets/{id}/current-source"),
            &Route::Read(true)
        ));
        for (path, route) in [
            ("/v1/demo/catalog", Route::Read(false)),
            ("/v1/demo/runs/1", Route::Read(true)),
            ("/v1/demo/runs", Route::Demo(true)),
            ("/v1/demo/runs/1/advance", Route::Demo(false)),
            ("/v1/auth/logout", Route::Auth(true)),
        ] {
            assert!(unsigned_devnet_http_route_allowed(path, &route));
        }
    }
    #[test]
    fn retained_routes_admit_lifecycle_submit_but_refuse_current_financial_user_preparation() {
        let id = "01".repeat(32);
        assert!(
            unsigned_devnet_http_route_allowed(
                &format!("/v1/demo/runs/1/intents/{id}/submit"),
                &Route::Demo(true)
            ),
            "DEVNET_HTTP_HELD_SUBMIT_ROUTE_REQUIRED"
        );
        for path in [
            "/health/container",
            "/v1/positions",
            "/v1/history",
            "/v1/leaderboard",
            "/v1/demo/runs/1/intents/01",
            "/v1/demo/runs/1/markets/01/current-source",
            "/v1/demo/runs/1/markets/01/buy-preparation",
            "/v1/demo/runs/1/markets/01/claim-preparation",
        ] {
            assert!(
                !unsigned_devnet_http_route_allowed(path, &Route::Read(true)),
                "{path}"
            );
        }
        assert!(!unsigned_devnet_http_route_allowed(
            "/v1/profile",
            &Route::Social(true)
        ));
    }
    #[test]
    fn retained_routes_admit_exact_planned_markets_and_health_reads_only() {
        // FP-059 2b: the retained run's planned projection, nothing financial.
        for path in ["/markets", "/health"] {
            for cors in [false, true] {
                assert!(
                    unsigned_devnet_http_route_allowed(path, &Route::Read(cors)),
                    "DEVNET_PLANNED_PROJECTION_READ_REQUIRED {path}"
                );
            }
            assert!(!unsigned_devnet_http_route_allowed(
                path,
                &Route::Social(false)
            ));
        }
        for path in [
            "/markets/",
            "/markets?x=1",
            "/health/",
            "/health?x=1",
            "/health/container",
            "/v1/markets",
        ] {
            assert!(
                !unsigned_devnet_http_route_allowed(path, &Route::Read(false)),
                "{path}"
            );
        }
    }
    #[test]
    fn devnet_public_projection_drops_only_the_match_context() {
        let cache = ProjectionCache {
            markets:
                br#"{"cursor":{"seq":"7"},"match":{"period":"1H"},"markets":[{"price_q64":null}]}"#
                    .to_vec(),
            health: br#"{"cursor":{"seq":"7"},"match":{"period":"1H"}}"#.to_vec(),
        };
        let public = without_match_context(&cache).unwrap();
        let health: Value = serde_json::from_slice(public.health_json()).unwrap();
        let markets: Value = serde_json::from_slice(public.markets_json()).unwrap();
        assert_eq!(health, json!({"cursor":{"seq":"7"}}));
        assert_eq!(
            markets,
            json!({"cursor":{"seq":"7"},"markets":[{"price_q64":null}]})
        );
        for broken in [&b"[]"[..], b"{", b"null"] {
            let cache = ProjectionCache {
                markets: broken.to_vec(),
                health: b"{}".to_vec(),
            };
            assert!(without_match_context(&cache).is_err());
        }
    }
    #[test]
    fn unsigned_routes_preserve_existing_canonical_decimal_path_refusals() {
        for path in [
            "/v1/demo/runs/0",
            "/v1/demo/runs/01",
            "/v1/demo/runs/1?x=1",
            "/v1/demo/runs/1/other",
        ] {
            assert!(!unsigned_devnet_http_route_allowed(
                path,
                &Route::Read(false)
            ));
        }
    }
}
// END FP005 DEVNET UNSIGNED HTTP BORROW.

#[cfg(test)]
mod container_readiness_transport_controls {
    use super::*;
    fn manifest() -> Manifest {
        let catalog =
            Catalog::from_bytes(include_bytes!("../../../research/fp005/catalog.json")).unwrap();
        let item = catalog.item("england-argentina-2026").unwrap();
        Manifest::from_bytes(
            include_bytes!("../../../research/fp005/reconstructions/england-argentina-2026.json"),
            item,
        )
        .unwrap()
    }
    fn api() -> LocalApi {
        LocalApi::bind_browser(
            "127.0.0.1:0",
            ProjectionCache {
                markets: b"[]".to_vec(),
                health: b"{\"cache\":true}".to_vec(),
            },
            "http://127.0.0.1:4173",
        )
        .unwrap()
        .with_container_readiness(1, manifest())
        .unwrap()
    }
    fn head(api: &LocalApi, origin: &str) -> Vec<u8> {
        format!("GET /health/container HTTP/1.1\r\nHost: {}\r\nOrigin: {origin}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n\r\n",api.local_addr().unwrap()).into_bytes()
    }
    #[test]
    fn readiness_cannot_fallback_to_cache_or_missing_store() {
        let api = api();
        let bytes = head(&api, "http://127.0.0.1:4173");
        let head = api.parse_head(&bytes).unwrap();
        let route = api.admit(&head).unwrap();
        let wire = api.dispatch(&head, &[], route, None);
        assert!(wire.starts_with(b"HTTP/1.1 503"));
        assert!(!wire.windows(5).any(|w| w == b"cache"));
    }
    #[test]
    fn readiness_wrong_origin_and_header_authority_refuse() {
        let api = api();
        for origin in ["http://127.0.0.1:4174", "https://wrong.example", "*"] {
            let bytes = head(&api, origin);
            let head = api.parse_head(&bytes).unwrap();
            assert!(api.admit(&head).is_err());
        }
        let bytes = String::from_utf8(head(&api, "http://127.0.0.1:4173"))
            .unwrap()
            .replace(
                "\r\n\r\n",
                "\r\nForwarded: host=trusted.example;proto=https\r\n\r\n",
            )
            .into_bytes();
        let head = api.parse_head(&bytes).unwrap();
        assert!(api.admit(&head).is_err());
    }
    #[test]
    fn container_total_header_plus_body_is_16k_before_body_read() {
        let api = api();
        let bytes = format!(
            "POST /v1/auth/challenge HTTP/1.1\r\nHost: {}\r\nContent-Length: 16384\r\n\r\n",
            api.local_addr().unwrap()
        )
        .into_bytes();
        assert_eq!(api.parse_head(&bytes).err(), Some(413));
        let ordinary = LocalApi::bind(
            "127.0.0.1:0",
            ProjectionCache {
                markets: b"[]".to_vec(),
                health: b"{}".to_vec(),
            },
        )
        .unwrap();
        let ordinary_bytes = format!(
            "POST /v1/auth/challenge HTTP/1.1\r\nHost: {}\r\nContent-Length: 16384\r\n\r\n",
            ordinary.local_addr().unwrap()
        )
        .into_bytes();
        assert!(ordinary.parse_head(&ordinary_bytes).is_ok());
    }
}

// BEGIN FP005 CONFIRMED USER PREPARATION DATA.
/// Closed public DATA staged by Root from held native Originals. A repeated GET
/// does not mint a signing token, replace the quote or consume Root's one use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PublicUserPreparation {
    pub schema: String,
    pub id: String,
    pub kind: String,
    pub run_id: String,
    pub market_id: String,
    pub market_pda: String,
    pub wallet: String,
    pub program: String,
    pub genesis: String,
    pub profile_digest: String,
    pub source_digest: String,
    pub terms_hash: String,
    pub market_epoch: String,
    pub config_seq: String,
    pub minimum_context_slot: String,
    pub blockhash: String,
    pub last_valid_block_height: String,
    pub intent_id: String,
    pub version: String,
    pub gross_micro: Option<String>,
    pub outcome: Option<String>,
    pub tolerance_bps: Option<String>,
    pub referrer: Option<String>,
}
#[derive(Clone)]
pub(crate) struct StagedPublicUserPreparation {
    draft: PublicUserPreparation,
    market_digest: [u8; 32],
}
struct PublicUserSelection {
    run: u64,
    market: [u8; 32],
    wallet: [u8; 32],
    minimum: u64,
    last_valid: u64,
    epoch: u32,
    seq: u64,
}
fn is_public_user_preparation_read(path: &str) -> bool {
    path.starts_with("/v1/demo/runs/") && path.contains("/user-preparation/")
}
fn is_buy_quote_read(path: &str) -> bool {
    path.starts_with("/v1/demo/runs/") && path.contains("/buy-quote/")
}
fn is_claim_quote_read(path: &str) -> bool {
    path.starts_with("/v1/demo/runs/") && path.contains("/claim-quote/")
}
fn is_authenticated_demo_read(path: &str) -> bool {
    is_public_user_preparation_read(path) || is_buy_quote_read(path) || is_claim_quote_read(path)
}
fn demo_buy_quote_path(path: &str) -> Result<(u64, [u8; 32], [u8; 32]), u16> {
    demo_user_quote_path(path, "buy")
}
fn demo_user_quote_path(path: &str, kind: &str) -> Result<(u64, [u8; 32], [u8; 32]), u16> {
    if path.contains('?') {
        return Err(400);
    }
    let parts: Vec<_> = path
        .strip_prefix("/v1/demo/runs/")
        .ok_or(404u16)?
        .split('/')
        .collect();
    if parts.len() != 5 || parts[1] != "markets" || parts[3] != format!("{kind}-quote") {
        return Err(404);
    }
    let run = canonical_decimal(parts[0])?;
    if run == 0 {
        return Err(400);
    }
    Ok((
        run,
        demo_digest(parts[2])?,
        public_key(parts[4])?.to_bytes(),
    ))
}
fn demo_user_preparation_path(path: &str) -> Result<(u64, [u8; 32], &str, [u8; 32]), u16> {
    if path.contains('?') {
        return Err(400);
    }
    let parts: Vec<_> = path
        .strip_prefix("/v1/demo/runs/")
        .ok_or(404u16)?
        .split('/')
        .collect();
    if parts.len() != 6
        || parts[1] != "markets"
        || parts[3] != "user-preparation"
        || !matches!(parts[4], "buy" | "claim")
    {
        return Err(404);
    }
    let run = canonical_decimal(parts[0])?;
    if run == 0 {
        return Err(400);
    }
    Ok((
        run,
        demo_digest(parts[2])?,
        parts[4],
        public_key(parts[5])?.to_bytes(),
    ))
}
fn public_user_preparation_selection(
    draft: &PublicUserPreparation,
) -> Result<PublicUserSelection, u16> {
    if draft.schema != "fp005.public-user-preparation/v1"
        || draft.version != "legacy"
        || !matches!(draft.kind.as_str(), "buy" | "claim")
        || draft.intent_id.len() != 32
        || !draft
            .intent_id
            .bytes()
            .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
    {
        return Err(400);
    }
    for field in [
        &draft.id,
        &draft.profile_digest,
        &draft.source_digest,
        &draft.terms_hash,
    ] {
        demo_digest(field)?;
    }
    for field in [&draft.program, &draft.genesis, &draft.blockhash] {
        public_key(field)?;
    }
    let market = demo_digest(&draft.market_id)?;
    let expected = Pubkey::find_program_address(
        &[market_client::state::seeds::MARKET, &market],
        &market_client::ID,
    )
    .0;
    if public_key(&draft.market_pda)? != expected {
        return Err(400);
    }
    let run = canonical_decimal(&draft.run_id)?;
    let minimum = canonical_decimal(&draft.minimum_context_slot)?;
    let last_valid = canonical_decimal(&draft.last_valid_block_height)?;
    let seq = canonical_decimal(&draft.config_seq)?;
    let epoch: u32 = canonical_decimal(&draft.market_epoch)?
        .try_into()
        .map_err(|_| 400u16)?;
    if run == 0 || minimum == 0 || last_valid == 0 || seq == 0 {
        return Err(400);
    }
    if draft.kind == "buy" {
        let gross = canonical_decimal(draft.gross_micro.as_deref().ok_or(400u16)?)?;
        let outcome = canonical_decimal(draft.outcome.as_deref().ok_or(400u16)?)?;
        let tolerance = canonical_decimal(draft.tolerance_bps.as_deref().ok_or(400u16)?)?;
        if gross == 0 || outcome >= u64::from(market_client::state::K_MAX) || tolerance > 2000 {
            return Err(400);
        }
        if let Some(referrer) = &draft.referrer {
            public_key(referrer)?;
        }
    } else if draft.gross_micro.is_some()
        || draft.outcome.is_some()
        || draft.tolerance_bps.is_some()
        || draft.referrer.is_some()
    {
        return Err(400);
    }
    if serde_json::to_vec(draft).map_err(|_| 503u16)?.len() > 4096 {
        return Err(503);
    }
    Ok(PublicUserSelection {
        run,
        market,
        wallet: public_key(&draft.wallet)?.to_bytes(),
        minimum,
        last_valid,
        epoch,
        seq,
    })
}
#[derive(Clone, Copy)]
enum PublicUserPreparationRefusal {
    NativeProfileSourceContext,
    ConfigSequence,
    PositionState,
    WalletEpochStatusOutcome,
    SlotBeforeMinimum,
    SlotAgeExceeded,
    HeldHeightExpired,
    BuyAdmissionDeadline,
    MarketDigest,
    SourceWitness,
    HistorySelection,
    SourceCapture,
    SourceSelection,
    SourceRecheckCapture,
    SourceRecheckSelection,
}
impl PublicUserPreparationRefusal {
    fn line(self) -> &'static str {
        match self {
            Self::NativeProfileSourceContext => {
                "FP005_PUBLIC_PREPARATION_REFUSAL REASON=native-profile-source-context"
            }
            Self::ConfigSequence => "FP005_PUBLIC_PREPARATION_REFUSAL REASON=config-sequence",
            Self::PositionState => "FP005_PUBLIC_PREPARATION_REFUSAL REASON=position-state",
            Self::WalletEpochStatusOutcome => {
                "FP005_PUBLIC_PREPARATION_REFUSAL REASON=wallet-epoch-status-outcome"
            }
            Self::SlotBeforeMinimum => {
                "FP005_PUBLIC_PREPARATION_REFUSAL REASON=slot-before-minimum"
            }
            Self::SlotAgeExceeded => "FP005_PUBLIC_PREPARATION_REFUSAL REASON=slot-age-exceeded",
            Self::HeldHeightExpired => {
                "FP005_PUBLIC_PREPARATION_REFUSAL REASON=held-height-expired"
            }
            Self::BuyAdmissionDeadline => {
                "FP005_PUBLIC_PREPARATION_REFUSAL REASON=buy-admission-deadline"
            }
            Self::MarketDigest => "FP005_PUBLIC_PREPARATION_REFUSAL REASON=market-digest",
            Self::SourceWitness => "FP005_PUBLIC_PREPARATION_REFUSAL REASON=source-witness",
            Self::HistorySelection => "FP005_PUBLIC_PREPARATION_REFUSAL REASON=history-selection",
            Self::SourceCapture => "FP005_PUBLIC_PREPARATION_REFUSAL REASON=source-capture",
            Self::SourceSelection => "FP005_PUBLIC_PREPARATION_REFUSAL REASON=source-selection",
            Self::SourceRecheckCapture => {
                "FP005_PUBLIC_PREPARATION_REFUSAL REASON=source-recheck-capture"
            }
            Self::SourceRecheckSelection => {
                "FP005_PUBLIC_PREPARATION_REFUSAL REASON=source-recheck-selection"
            }
        }
    }
    fn emit(self) {
        eprintln!("{}", self.line());
    }
    fn demo_status(self, error: DemoControlError) -> u16 {
        let status = demo_status(error);
        if status == 409 {
            self.emit();
        }
        status
    }
}
fn public_user_preparation_fresh(
    minimum: u64,
    current_slot: u64,
    current_height: u64,
    last_valid: u64,
    admission_deadline: u64,
    buy: bool,
) -> Result<(), u16> {
    // Preserve the original short-circuit order; only the refusal label is new.
    let refusal = match current_slot.checked_sub(minimum) {
        None => Some(PublicUserPreparationRefusal::SlotBeforeMinimum),
        Some(age) if age > 20 => Some(PublicUserPreparationRefusal::SlotAgeExceeded),
        _ if current_height > last_valid => Some(PublicUserPreparationRefusal::HeldHeightExpired),
        _ if buy && current_slot > admission_deadline => {
            Some(PublicUserPreparationRefusal::BuyAdmissionDeadline)
        }
        _ => None,
    };
    if let Some(reason) = refusal {
        reason.emit();
        return Err(409);
    }
    Ok(())
}
fn user_preparation_row<'a>(
    original: &'a crate::local_run::OwnedOriginalUserAccounts,
    key: [u8; 32],
) -> Result<&'a crate::rpc::RpcAccount, u16> {
    let keys = original.original().account_keys();
    let snapshot = original.original().snapshot();
    let index = keys
        .iter()
        .position(|candidate| *candidate == key)
        .ok_or(503u16)?;
    snapshot
        .accounts
        .get(index)
        .and_then(Option::as_ref)
        .ok_or(503)
}
fn public_user_preparation_native(
    draft: &PublicUserPreparation,
    selected: &PublicUserSelection,
    original: &crate::local_run::OwnedOriginalUserAccounts,
    lifetime: &crate::local_run::OwnedOriginalUserLifetime,
    profile: &crate::reconcile::LocalRehearsalProfile,
    captured: &crate::store::DemoSourceCapture,
    original_lifetime: bool,
) -> Result<[u8; 32], u16> {
    let b = profile.bindings();
    let read = original.original();
    if draft.program != Pubkey::from(b.program).to_string()
        || draft.genesis != Pubkey::from(b.genesis).to_string()
        || draft.profile_digest != hex(&profile.digest())
        || draft.source_digest != hex(&captured.run.source_digest)
        || draft.terms_hash != hex(&captured.identity.terms_hash)
        || read.endpoint() != profile.endpoint()
        || read.transport() != crate::rpc::RpcTransport::Loopback
        || original.bindings().profile_digest() != profile.digest()
        || lifetime.bindings() != original.bindings()
        || read.min_context_slot() != selected.minimum
        || lifetime.latest().min_context_slot() != selected.minimum
        || lifetime.height().min_context_slot() != selected.minimum
        || (original_lifetime
            && (draft.blockhash != Pubkey::from(lifetime.latest().latest().blockhash).to_string()
                || selected.last_valid != lifetime.latest().latest().last_valid_block_height))
        || read.snapshot().context_slot < captured.context_floor.max(captured.run.context_slot)
        || lifetime.latest().latest().context_slot
            < captured.context_floor.max(captured.run.context_slot)
        || captured.source_fault.is_some()
        || (draft.kind == "buy" && !captured.desired.healthy())
    {
        PublicUserPreparationRefusal::NativeProfileSourceContext.emit();
        return Err(409);
    }
    let accounts = profile
        .account_keys()
        .iter()
        .map(|key| user_preparation_row(original, *key).cloned().map(Some))
        .collect::<Result<Vec<_>, _>>()?;
    crate::reconcile::prove_user_profile_accounts(
        profile,
        selected.minimum,
        &crate::rpc::AccountSnapshot {
            context_slot: read.snapshot().context_slot,
            accounts,
        },
    )
    .map_err(|_| 503u16)?;
    let config = crate::reconcile::decode_user_config(user_preparation_row(original, b.config)?)
        .map_err(|_| 503u16)?;
    if config.seq != selected.seq || config.seq < captured.run.config_seq {
        PublicUserPreparationRefusal::ConfigSequence.emit();
        return Err(409);
    }
    let market_key = public_key(&draft.market_pda)?.to_bytes();
    let row = user_preparation_row(original, market_key)?;
    let market = crate::reconcile::decode_user_market(row).map_err(|_| 503u16)?;
    let terms = captured
        .desired
        .markets
        .iter()
        .find(|v| v.market_id == selected.market)
        .ok_or(404u16)?;
    crate::reconcile::prove_user_market_identity(row, &terms.original_terms).map_err(|_| 503u16)?;
    let position_key = Pubkey::find_program_address(
        &[
            market_client::state::seeds::POSITION,
            &market_key,
            &selected.wallet,
        ],
        &market_client::ID,
    )
    .0
    .to_bytes();
    let index = read
        .account_keys()
        .iter()
        .position(|key| *key == position_key)
        .ok_or(503u16)?;
    let position = read
        .snapshot()
        .accounts
        .get(index)
        .ok_or(503u16)?
        .as_ref()
        .map(crate::reconcile::decode_user_position)
        .transpose()
        .map_err(|_| 503u16)?;
    if position.as_ref().is_some_and(|position| {
        position.market.to_bytes() != market_key
            || position.authority.to_bytes() != selected.wallet
            || position.rent_refund_to.to_bytes() != selected.wallet
            || position.settled
    }) || (draft.kind == "claim" && position.is_none())
    {
        PublicUserPreparationRefusal::PositionState.emit();
        return Err(409);
    }
    let wallet = user_preparation_row(original, selected.wallet)?;
    if wallet.owner != [0; 32]
        || wallet.executable
        || !wallet.data.is_empty()
        || market.epoch != selected.epoch
        || (draft.kind == "buy"
            && (market.status != market_client::state::status::OPEN
                || canonical_decimal(draft.outcome.as_deref().ok_or(400u16)?)?
                    >= u64::from(market.k)))
        || (draft.kind == "claim" && market.status != market_client::state::status::RESOLVED)
    {
        PublicUserPreparationRefusal::WalletEpochStatusOutcome.emit();
        return Err(409);
    }
    public_user_preparation_fresh(
        selected.minimum,
        read.snapshot()
            .context_slot
            .max(lifetime.latest().latest().context_slot),
        lifetime.height().height(),
        selected.last_valid,
        market.admission_deadline_slot,
        draft.kind == "buy",
    )?;
    Ok(crate::store::digest_bytes(&row.data))
}
impl LocalApi {
    pub(crate) fn clear_public_user_preparation(&self) {
        *self
            .public_user_preparation
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
    }
    pub(crate) fn held_public_user_preparation(&self) -> Result<StagedPublicUserPreparation, u16> {
        self.public_user_preparation
            .lock()
            .map_err(|_| 503u16)?
            .clone()
            .ok_or(503)
    }
    // This is the actual stage admission boundary. The read callback in the
    // route below performs every Original, SQL and freshness check.
    pub(crate) fn stage_public_user_preparation_with_read(
        &self,
        draft: &PublicUserPreparation,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        read: impl FnOnce(&mut crate::local_run::ClosedOwnedRun) -> Result<[u8; 32], u16>,
    ) -> Result<(), u16> {
        let digest = match owner
            .with_owned_read_pair(profile, read)
            .map_err(|_| 503u16)
            .and_then(|result| result)
        {
            Ok(digest) => digest,
            Err(status) => {
                self.clear_public_user_preparation();
                return Err(status);
            }
        };
        let staged = StagedPublicUserPreparation {
            draft: draft.clone(),
            market_digest: digest,
        };
        let published = (|| {
            let mut held = self.public_user_preparation.lock().map_err(|_| 503u16)?;
            if held.as_ref().is_some_and(|old| {
                old.draft != staged.draft || old.market_digest != staged.market_digest
            }) {
                return Err(409);
            }
            *held = Some(staged);
            Ok(())
        })();
        if let Err(status) = published {
            self.clear_public_user_preparation();
            return Err(status);
        }
        Ok(())
    }
    pub(crate) fn stage_public_user_preparation(
        &self,
        draft: &PublicUserPreparation,
        original: &crate::local_run::OwnedOriginalUserAccounts,
        lifetime: &crate::local_run::OwnedOriginalUserLifetime,
        store: &mut Store,
        history: &mut crate::store::FixedPairStartCohort,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
    ) -> Result<(), u16> {
        let mut phase = "selection";
        let selected = match public_user_preparation_selection(draft) {
            Ok(selected) => selected,
            Err(status) => {
                eprintln!(
                    "FP005_PUBLIC_PREPARATION_STAGE_REFUSAL PHASE={phase} HTTP_STATUS={status}"
                );
                self.clear_public_user_preparation();
                return Err(status);
            }
        };
        let result = self.stage_public_user_preparation_with_read(draft, owner, profile, |owner| {
            phase = "original-custody";
            owner
                .validate_original_user_accounts(profile, original)
                .map_err(|_| 503u16)?;
            owner
                .validate_original_user_lifetime(profile, lifetime)
                .map_err(|_| 503u16)?;
            phase = "source-capture";
            let run = store
                .capture_owned_fixed_pair_member(history, owner, profile, selected.run)
                .map_err(demo_status)?;
            if run.source_fault().is_some() {
                return Err(503);
            }
            let control = self.demo_store_binding(store)?;
            let manifest = control.manifests.get(&run.run().match_id).ok_or(503u16)?;
            let captured = Store::demo_source_capture_from_run(run, selected.market, manifest)
                .map_err(demo_status)?;
            phase = "native-original";
            let digest = public_user_preparation_native(
                draft, &selected, original, lifetime, profile, &captured, true,
            )?;
            phase = "fresh-lifetime";
            let fresh = owner
                .observe_original_user_lifetime(profile, selected.minimum)
                .map_err(|_| 503u16)?;
            let market = crate::reconcile::decode_user_market(user_preparation_row(
                original,
                public_key(&draft.market_pda)?.to_bytes(),
            )?)
            .map_err(|_| 503u16)?;
            phase = "freshness";
            public_user_preparation_fresh(selected.minimum,fresh.latest().latest().context_slot,fresh.height().height(),
                selected.last_valid,market.admission_deadline_slot,draft.kind=="buy").map_err(|status|{
                    eprintln!("FP005_PUBLIC_PREPARATION_FRESHNESS_REFUSAL HTTP_STATUS={status} MINIMUM_SLOT={} CURRENT_SLOT={} CURRENT_HEIGHT={} LAST_VALID_HEIGHT={} ADMISSION_SLOT={}",
                        selected.minimum,fresh.latest().latest().context_slot,fresh.height().height(),selected.last_valid,market.admission_deadline_slot);
                    status
                })?;
            phase = "source-recheck";
            owner
                .validate_original_user_accounts(profile, original)
                .map_err(|_| 503u16)?;
            owner
                .validate_original_user_lifetime(profile, lifetime)
                .map_err(|_| 503u16)?;
            let after = store
                .capture_owned_fixed_pair_member(history, owner, profile, selected.run)
                .map_err(demo_status)?;
            let after = Store::demo_source_capture_from_run(after, selected.market, manifest)
                .map_err(demo_status)?;
            if captured != after {
                return Err(409);
            }
            Ok(digest)
        });
        if let Err(status) = result {
            eprintln!("FP005_PUBLIC_PREPARATION_STAGE_REFUSAL PHASE={phase} HTTP_STATUS={status}");
        }
        result
    }
    fn public_user_preparation_current_read(
        held: &StagedPublicUserPreparation,
        selected: &PublicUserSelection,
        captured: &crate::store::DemoSourceCapture,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
    ) -> Result<(crate::local_run::OwnedOriginalUserAccounts, u64), u16> {
        let mut keys = profile.account_keys().to_vec();
        let market_key = public_key(&held.draft.market_pda)?.to_bytes();
        let position_key = Pubkey::find_program_address(
            &[
                market_client::state::seeds::POSITION,
                &market_key,
                &selected.wallet,
            ],
            &market_client::ID,
        )
        .0
        .to_bytes();
        for key in [selected.wallet, market_key, position_key] {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        let original = owner
            .observe_original_user_accounts(profile, &keys, selected.minimum)
            .map_err(|_| 503u16)?;
        let lifetime = owner
            .observe_original_user_lifetime(profile, selected.minimum)
            .map_err(|_| 503u16)?;
        // This age is recorded before freshness refusal, including its native
        // read. The immutable held Original still supplies the minimum.
        let current = original
            .original()
            .snapshot()
            .context_slot
            .max(lifetime.latest().latest().context_slot);
        eprintln!(
            concat!(
                "FP005_PUBLIC_PREPARATION_AGE KIND={} MINIMUM_SLOT={} ",
                "CURRENT_SLOT={} AGE_SLOTS={}"
            ),
            if held.draft.kind == "buy" {
                "buy"
            } else {
                "claim"
            },
            selected.minimum,
            current,
            current.saturating_sub(selected.minimum)
        );
        let digest = public_user_preparation_native(
            &held.draft,
            selected,
            &original,
            &lifetime,
            profile,
            captured,
            false,
        )?;
        // A fresh HEIGHT checks the held blockhash's lifetime; it never
        // replaces the held blockhash or extends the original preparation.
        if digest != held.market_digest {
            PublicUserPreparationRefusal::MarketDigest.emit();
            return Err(409);
        }
        Ok((original, current))
    }
    fn public_user_preparation_response(
        &self,
        head: &RequestHead<'_>,
        store: &mut Store,
        owned: &mut OwnedLocalDemoHttpContext<'_>,
        start: Instant,
    ) -> Result<Vec<u8>, u16> {
        let (run, market, kind, wallet) = demo_user_preparation_path(head.path)?;
        let policy = &self.wallet_auth.as_ref().ok_or(503u16)?.policy;
        let principal = store
            .authenticate_wallet_read(policy, self.social_bearer(head)?, trusted_now()?)
            .map_err(auth_status)?;
        let held = self.held_public_user_preparation()?;
        let selected = public_user_preparation_selection(&held.draft)?;
        if selected.run != run
            || selected.market != market
            || held.draft.kind != kind
            || selected.wallet != wallet
        {
            return Err(404);
        }
        if principal.wallet().to_bytes() != selected.wallet {
            return Err(403);
        }
        owned
            .history
            .validate_selection(&owned.selection, run)
            .map_err(|error| PublicUserPreparationRefusal::HistorySelection.demo_status(error))?;
        eprintln!(
            "FP005_PUBLIC_PREPARATION_GET_PHASE ID={} KIND={} STATE=begin",
            held.draft.id, held.draft.kind
        );
        let profile = owned.profile;
        let history = &mut owned.history;
        let result = owned
            .owner
            .with_owned_read_pair(profile, |owner| {
                Self::remaining_owned_local_read(
                    start,
                    matches!(&*history, OwnedLocalDemoHistory::Pair(_)),
                )
                .map_err(|_| 503u16)?;
                let OwnedLocalDemoHistory::Pair(pair) = &mut *history else {
                    return Err(503);
                };
                let cut = store
                    .capture_owned_fixed_pair_member(pair, owner, profile, run)
                    .map_err(|error| {
                        PublicUserPreparationRefusal::SourceCapture.demo_status(error)
                    })?;
                if cut.source_fault().is_some() {
                    return Err(503);
                }
                let control = self.demo_store_binding(store)?;
                let manifest = control.manifests.get(&cut.run().match_id).ok_or(503u16)?;
                let captured = Store::demo_source_capture_from_run(cut, market, manifest).map_err(
                    |error| PublicUserPreparationRefusal::SourceSelection.demo_status(error),
                )?;
                let (original, current) = Self::public_user_preparation_current_read(
                    &held, &selected, &captured, owner, profile,
                )?;
                let after = store
                    .capture_owned_fixed_pair_member(pair, owner, profile, run)
                    .map_err(|error| {
                        PublicUserPreparationRefusal::SourceRecheckCapture.demo_status(error)
                    })?;
                let after = Store::demo_source_capture_from_run(after, market, manifest).map_err(
                    |error| PublicUserPreparationRefusal::SourceRecheckSelection.demo_status(error),
                )?;
                if captured != after {
                    PublicUserPreparationRefusal::SourceWitness.emit();
                    return Err(409);
                }
                owner
                    .validate_original_user_accounts(profile, &original)
                    .map_err(|_| 503u16)?;
                Self::remaining_owned_local_read(
                    start,
                    matches!(&*history, OwnedLocalDemoHistory::Pair(_)),
                )
                .map_err(|_| 503u16)?;
                serde_json::to_vec(&held.draft)
                    .map(|body| (body, current))
                    .map_err(|_| 503)
            })
            .map_err(|_| 503u16)
            .and_then(|result| result);
        match result {
            Ok((body, current)) => {
                eprintln!(
                    "FP005_PUBLIC_PREPARATION_GET_ACCEPTED ID={} KIND={} CURRENT_SLOT={}",
                    held.draft.id, held.draft.kind, current
                );
                eprintln!(
                    "FP005_PUBLIC_PREPARATION_GET_PHASE ID={} KIND={} STATE=accepted ELAPSED_MS={}",
                    held.draft.id,
                    held.draft.kind,
                    start.elapsed().as_millis()
                );
                Ok(body)
            }
            Err(status) => {
                eprintln!(
                    "FP005_PUBLIC_PREPARATION_GET_PHASE ID={} KIND={} STATE=refused HTTP_STATUS={} ELAPSED_MS={}",
                    held.draft.id, held.draft.kind, status, start.elapsed().as_millis()
                );
                self.clear_public_user_preparation();
                Err(status)
            }
        }
    }
    fn confirmed_demo_user_quote(
        &self,
        head: &RequestHead<'_>,
        store: &mut Store,
        owned: &mut OwnedLocalDemoHttpContext<'_>,
        start: Instant,
    ) -> Result<Vec<u8>, u16> {
        let kind = if is_buy_quote_read(head.path) {
            "buy"
        } else {
            "claim"
        };
        let phase = if kind == "buy" {
            "FP005_OWNED_BUY_QUOTE_PHASE"
        } else {
            "FP005_OWNED_CLAIM_QUOTE_PHASE"
        };
        let (run, market, wallet) = demo_user_quote_path(head.path, kind)?;
        let policy = &self.wallet_auth.as_ref().ok_or(503u16)?.policy;
        let principal = store
            .authenticate_wallet_read(policy, self.social_bearer(head)?, trusted_now()?)
            .map_err(auth_status)?;
        let held = self.held_public_user_preparation()?;
        let selected = public_user_preparation_selection(&held.draft)?;
        if selected.run != run
            || selected.market != market
            || selected.wallet != wallet
            || held.draft.kind != kind
        {
            return Err(404);
        }
        if principal.wallet().to_bytes() != selected.wallet {
            return Err(403);
        }
        owned
            .history
            .validate_selection(&owned.selection, run)
            .map_err(|error| PublicUserPreparationRefusal::HistorySelection.demo_status(error))?;
        eprintln!(
            "FP005_PUBLIC_PREPARATION_GET_PHASE ID={} KIND={} STATE=begin",
            held.draft.id, kind
        );
        eprintln!(
            "{phase} STATE=begin ELAPSED_MS={}",
            start.elapsed().as_millis()
        );
        let profile = owned.profile;
        let OwnedLocalDemoHistory::Pair(pair) = &mut owned.history else {
            self.clear_public_user_preparation();
            return Err(503);
        };
        let mut source_fault = false;
        let mut result = self.admit_buy_quote_with_read(
            store,
            owned.owner,
            profile,
            policy,
            &principal,
            &held,
            start,
            |_| trusted_now(),
            |store, owner| {
                Self::remaining_owned_local_read(start, true).map_err(|_| 503u16)?;
                let cut = store
                    .capture_owned_fixed_pair_member(pair, owner, profile, run)
                    .map_err(demo_status)?;
                if cut.source_fault().is_some() {
                    source_fault = true;
                    return Err(503);
                }
                // The selected run is the one consumed by both native reads.
                // A later source bank may advance beyond the held Original,
                // but a newer run basis cannot retroactively replace it.
                if cut.run().context_slot > selected.minimum {
                    return Err(409);
                }
                let run_body =
                    retained_pair_reconstruction_run_json(&cut, profile.bindings().roles)?;
                let control = self.demo_store_binding(store)?;
                let manifest = control.manifests.get(&cut.run().match_id).ok_or(503u16)?;
                let captured = Store::demo_source_capture_from_run(cut, market, manifest)
                    .map_err(demo_status)?;
                eprintln!(
                    "{phase} STATE=run-admitted ELAPSED_MS={}",
                    start.elapsed().as_millis()
                );
                let (source_body, source_original) = if kind == "buy" {
                    let (body, original) = Self::confirmed_demo_source_current_read(
                        &captured,
                        owner,
                        profile,
                        control.planner,
                    )?;
                    eprintln!(
                        "{phase} STATE=source-admitted ELAPSED_MS={}",
                        start.elapsed().as_millis()
                    );
                    (Some(body), Some(original))
                } else {
                    (None, None)
                };
                let (preparation_original, current) = Self::public_user_preparation_current_read(
                    &held, &selected, &captured, owner, profile,
                )?;
                eprintln!(
                    "{phase} STATE=preparation-admitted ELAPSED_MS={}",
                    start.elapsed().as_millis()
                );
                let after = store
                    .capture_owned_fixed_pair_member(pair, owner, profile, run)
                    .map_err(demo_status)?;
                if after.source_fault().is_some() {
                    source_fault = true;
                    return Err(503);
                }
                let after = Store::demo_source_capture_from_run(after, market, manifest)
                    .map_err(demo_status)?;
                if captured != after {
                    PublicUserPreparationRefusal::SourceWitness.emit();
                    return Err(409);
                }
                if let Some(source_original) = source_original.as_ref() {
                    owner
                        .validate_original_user_accounts(profile, source_original)
                        .map_err(|_| 503u16)?;
                }
                owner
                    .validate_original_user_accounts(profile, &preparation_original)
                    .map_err(|_| 503u16)?;
                Ok((run_body, source_body, current))
            },
        );
        if source_fault {
            // This validates the already held safety Pause. It is read-only
            // and must remain outside the full read pair even if post refused.
            let checked = store
                .capture_owned_fixed_pair_operator_reconstruction(pair, owned.owner, profile, run)
                .is_ok();
            eprintln!(
                "{phase} STATE=source-fault CHECK={}",
                if checked { "ok" } else { "refused" }
            );
            result = Err(503);
        }
        match result {
            Ok((body, current)) => {
                eprintln!(
                    "FP005_PUBLIC_PREPARATION_GET_ACCEPTED ID={} KIND={} CURRENT_SLOT={}",
                    held.draft.id, kind, current
                );
                eprintln!(
                    "FP005_PUBLIC_PREPARATION_GET_PHASE ID={} KIND={} STATE=accepted ELAPSED_MS={}",
                    held.draft.id,
                    kind,
                    start.elapsed().as_millis()
                );
                eprintln!(
                    "{phase} STATE=accepted ELAPSED_MS={}",
                    start.elapsed().as_millis()
                );
                Ok(body)
            }
            Err(status) => {
                eprintln!(
                    "FP005_PUBLIC_PREPARATION_GET_PHASE ID={} KIND={} STATE=refused HTTP_STATUS={} ELAPSED_MS={}",
                    held.draft.id,
                    kind,
                    status,
                    start.elapsed().as_millis()
                );
                eprintln!("{phase} STATE=refused HTTP_STATUS={status}");
                self.clear_public_user_preparation();
                Err(status)
            }
        }
    }
    // This is the BUY/CLAIM bundle's sole byte-release boundary. Its callback only
    // reads the selected Store/source/Original; no body escapes before the
    // same owner's full post, current session, deadline and closed bounds.
    pub(crate) fn admit_buy_quote_with_read(
        &self,
        store: &mut Store,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        policy: &ServerAuthPolicy,
        principal: &crate::auth::VerifiedWalletPrincipal,
        held: &StagedPublicUserPreparation,
        start: Instant,
        now: impl FnOnce(&mut Store) -> Result<u64, u16>,
        read: impl FnOnce(
            &mut Store,
            &mut crate::local_run::ClosedOwnedRun,
        ) -> Result<(Vec<u8>, Option<Vec<u8>>, u64), u16>,
    ) -> Result<(Vec<u8>, u64), u16> {
        let result = owner
            .with_owned_read_pair(profile, |owner| read(store, owner))
            .map_err(|_| 503u16)
            .and_then(|result| result)
            .and_then(|(run_body, source_body, current)| {
                eprintln!("FP005_OWNED_USER_QUOTE_PHASE KIND={} STATE=pair-admitted ELAPSED_MS={}", held.draft.kind, start.elapsed().as_millis());
                let post_now = now(store)?;
                store
                    .revalidate_wallet(policy, principal, Resource::Profile, post_now)
                    .map_err(auth_status)?;
                Self::remaining_owned_local_read(start, true).map_err(|_| 503u16)?;
                if run_body.len() > MAX_CACHE_BYTES || source_body.as_ref().is_some_and(|body| body.len() > 64 * 1024) {
                    return Err(503);
                }
                let run: Value = serde_json::from_slice(&run_body).map_err(|_| 503u16)?;
                let source: Option<Value> = source_body.as_ref().map(|body| serde_json::from_slice(body).map_err(|_|503u16)).transpose()?;
                if (held.draft.kind == "buy") != source.is_some() {
                    return Err(503);
                }
                let preparation = serde_json::to_vec(&held.draft).map_err(|_| 503u16)?;
                if preparation.len() > 4096 {
                    return Err(503);
                }
                let body = serde_json::to_vec(&if let Some(source) = source {
                    json!({"schema_version": 1, "run": run, "source": source, "preparation": &held.draft})
                } else {
                    json!({"schema_version": 1, "run": run, "preparation": &held.draft})
                })
                .map_err(|_| 503u16)?;
                if body.len() > 2 * 1024 * 1024 {
                    return Err(503);
                }
                Self::remaining_owned_local_read(start, true).map_err(|_| 503u16)?;
                Ok((body, current))
            });
        if result.is_err() {
            self.clear_public_user_preparation();
        }
        result
    }
    fn confirmed_demo_source_current_read(
        captured: &crate::store::DemoSourceCapture,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        planner: PlannerPolicy,
    ) -> Result<(Vec<u8>, crate::local_run::OwnedOriginalUserAccounts), u16> {
        let request = captured.reconcile_request(profile);
        let floor = request.persisted_floor.max(request.observed_floor);
        let keys = crate::reconcile::demo_snapshot_keys(profile, &request).map_err(|_| 503u16)?;
        let original = owner
            .observe_original_user_accounts(profile, &keys, floor)
            .map_err(|_| 503u16)?;
        let bank = crate::reconcile::prove_confirmed_user_quote_snapshot(
            profile,
            &request,
            original.original(),
        )
        .map_err(|_| 503u16)?;
        let bytes = confirmed_source_observation_json(profile, captured, &bank, planner)?;
        Ok((bytes, original))
    }
    fn confirmed_demo_current_source(
        &self,
        path: &str,
        store: &mut Store,
        owned: &mut OwnedLocalDemoHttpContext<'_>,
        start: Instant,
    ) -> Result<Vec<u8>, u16> {
        let (run_id, market_id) = demo_source_path(path)?;
        owned
            .history
            .validate_selection(&owned.selection, run_id)
            .map_err(demo_status)?;
        let profile = owned.profile;
        let history = &mut owned.history;
        let retained_pair = matches!(&*history, OwnedLocalDemoHistory::Pair(_));
        Self::confirmed_source_with_read_pair(owned.owner, profile, start, retained_pair, |owner| {
            let run = history
                .capture_run(store, owner, profile, run_id)
                .map_err(demo_status)?;
            let control = self.demo_store_binding(store)?;
            let manifest = control.manifests.get(&run.run().match_id).ok_or(503u16)?;
            let captured = Store::demo_source_capture_from_run(run, market_id, manifest)
                .map_err(demo_status)?;
            Self::remaining_owned_local_read(start, retained_pair).map_err(|_| 503u16)?;
            let (bytes, original) = Self::confirmed_demo_source_current_read(
                &captured,
                owner,
                profile,
                control.planner,
            )?;
            let after = history
                .capture_run(store, owner, profile, run_id)
                .map_err(demo_status)?;
            let after = Store::demo_source_capture_from_run(after, market_id, manifest)
                .map_err(demo_status)?;
            if captured != after {
                return Err(409);
            }
            owner
                .validate_original_user_accounts(profile, &original)
                .map_err(|_| 503u16)?;
            Ok(bytes)
        })
    }
    // This is the actual source-byte admission boundary used by the route.
    pub(crate) fn confirmed_source_with_read_pair(
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile,
        start: Instant,
        retained_pair: bool,
        read: impl FnOnce(&mut crate::local_run::ClosedOwnedRun) -> Result<Vec<u8>, u16>,
    ) -> Result<Vec<u8>, u16> {
        let bytes = owner
            .with_owned_read_pair(profile, read)
            .map_err(|_| 503u16)
            .and_then(|result| result)?;
        Self::remaining_owned_local_read(start, retained_pair).map_err(|_| 503u16)?;
        Ok(bytes)
    }
}
pub(crate) fn confirmed_source_observation_json(
    profile: &(impl DemoProfile + ?Sized),
    captured: &crate::store::DemoSourceCapture,
    bank: &crate::reconcile::ConfirmedUserQuoteSnapshot,
    planner: crate::planner::PlannerPolicy,
) -> Result<Vec<u8>, u16> {
    let context = bank.context();
    let chain = bank.chain();
    let actual = chain
        .facts
        .iter()
        .find(|fact| fact.identity == captured.identity)
        .and_then(|fact| fact.market.as_ref())
        .ok_or(503u16)?;
    let anchor = crate::events::decode_normalized(&captured.anchor).map_err(|_| 503u16)?;
    let previous = captured.previous.as_ref().ok_or(503u16)?;
    if !previous.is_anchored_to(&captured.projection)
        || context.config_seq() < captured.run.config_seq
        || context.unix_ms() < captured.run.start_ms
        || anchor.ts > context.unix_ms()
    {
        return Err(503);
    }
    // Only unchanged admitted FINALIZED feedback reaches the existing pure
    // planner. Confirmed market DATA is an additional quote refusal fence.
    let effects = crate::planner::plan_feedback_at(
        crate::store::FeedbackContext {
            projection: &captured.projection,
            previous: Some(previous),
            intents: &captured.intents,
            source_fault: captured.source_fault,
        },
        &previous.basis,
        &captured.desired.config,
        &captured.anchor,
        planner,
        context.unix_ms(),
    )
    .map_err(|_| 503u16)?;
    let fresh = crate::planner::decode_overlay(&effects.overlay).map_err(|_| 503u16)?;
    let plan = fresh
        .plans
        .iter()
        .find(|plan| plan.market_id == captured.identity.market_id)
        .ok_or(503u16)?;
    let final_market = fresh
        .snapshot
        .facts
        .iter()
        .find(|fact| fact.identity == captured.identity)
        .and_then(|fact| fact.market.as_ref());
    let eligible = fresh.healthy
        && captured.source_fault.is_none()
        && actual.status == MarketStatusV1::Open
        && plan.reason == crate::planner::PlanReasonV1::Ready
        && plan.intent.is_none()
        && context.context_slot() <= actual.admission_deadline_slot
        && final_market.is_some_and(|old| {
            old.status == actual.status
                && old.epoch == actual.epoch
                && old.lifecycle_seq == actual.lifecycle_seq
                && old.admission_deadline_slot == actual.admission_deadline_slot
        });
    let b = profile.bindings();
    let observation = DemoSourceObservation {
        schema_version: 1,
        quote_commitment: "confirmed",
        mode: match profile.mode() {
            DemoTransportMode::LocalRehearsal => DemoSourceMode::LocalRehearsal,
            DemoTransportMode::Devnet => DemoSourceMode::Devnet,
        },
        label: DemoSourceLabel::Reconstruction,
        run_id: captured.run.run_id.to_string(),
        fixture_id: captured.run.fixture.to_string(),
        cursor: captured.projection.cursor.seq.to_string(),
        context_slot: context.context_slot().to_string(),
        native_unix_ms: context.unix_ms().to_string(),
        source_anchor_unix_ms: anchor.ts.to_string(),
        config_seq: context.config_seq().to_string(),
        admission_deadline_slot: actual.admission_deadline_slot.to_string(),
        profile_digest: hex(&profile.digest()),
        source_digest: hex(&captured.run.source_digest),
        projection_digest: hex(&captured.projection.digest),
        market_id: hex(&captured.identity.market_id),
        terms_hash: hex(&captured.identity.terms_hash),
        genesis: Pubkey::from(b.genesis).to_string(),
        program: Pubkey::from(b.program).to_string(),
        rpc_endpoint: profile.endpoint().to_owned(),
        source_id: DemoSourceId::Reconstruction,
        market_status: actual.status.into(),
        market_epoch: actual.epoch.to_string(),
        source_healthy: captured.desired.healthy(),
        purchase_source_eligible: eligible,
        planner_reason: plan.reason.into(),
    };
    let bytes = bounded_json(&serde_json::to_value(observation).map_err(|_| 503u16)?)
        .map_err(|_| 503u16)?;
    if bytes.len() > 64 * 1024 {
        return Err(503);
    }
    Ok(bytes)
}
// END FP005 CONFIRMED USER PREPARATION DATA.

#[cfg(test)]
pub(crate) mod public_user_preparation_controls {
    use super::*;

    #[test]
    fn public_user_preparation_refusal_classes_and_conflict_statuses_are_closed() {
        use PublicUserPreparationRefusal::*;
        let reasons = [
            (NativeProfileSourceContext, "native-profile-source-context"),
            (ConfigSequence, "config-sequence"),
            (PositionState, "position-state"),
            (WalletEpochStatusOutcome, "wallet-epoch-status-outcome"),
            (SlotBeforeMinimum, "slot-before-minimum"),
            (SlotAgeExceeded, "slot-age-exceeded"),
            (HeldHeightExpired, "held-height-expired"),
            (BuyAdmissionDeadline, "buy-admission-deadline"),
            (MarketDigest, "market-digest"),
            (SourceWitness, "source-witness"),
            (HistorySelection, "history-selection"),
            (SourceCapture, "source-capture"),
            (SourceSelection, "source-selection"),
            (SourceRecheckCapture, "source-recheck-capture"),
            (SourceRecheckSelection, "source-recheck-selection"),
        ];
        for (reason, literal) in reasons {
            assert_eq!(
                reason.line(),
                format!("FP005_PUBLIC_PREPARATION_REFUSAL REASON={literal}")
            );
            reason.emit();
        }
        eprintln!("H11_NONCONFLICT_BEGIN");
        for reason in [
            HistorySelection,
            SourceCapture,
            SourceSelection,
            SourceRecheckCapture,
            SourceRecheckSelection,
        ] {
            for (error, status) in [
                (DemoControlError::Invalid, 400),
                (DemoControlError::Forbidden, 403),
                (DemoControlError::NotFound, 404),
                (DemoControlError::Unavailable, 503),
                (DemoControlError::FinancialIntegrity, 503),
            ] {
                assert_eq!(reason.demo_status(error), status);
            }
        }
        eprintln!("H11_NONCONFLICT_END");
        for reason in [
            HistorySelection,
            SourceCapture,
            SourceSelection,
            SourceRecheckCapture,
            SourceRecheckSelection,
        ] {
            assert_eq!(reason.demo_status(DemoControlError::Conflict), 409);
        }
    }

    #[test]
    fn public_user_preparation_get_refusal_diagnostic_control() {
        eprintln!("H11_SUCCESS_BEGIN");
        assert_eq!(
            public_user_preparation_fresh(10, 30, 30, 30, 30, true),
            Ok(())
        );
        assert_eq!(
            public_user_preparation_fresh(10, 20, 30, 30, 19, false),
            Ok(())
        );
        assert_eq!(
            public_user_preparation_fresh(u64::MAX, u64::MAX, 30, 30, 0, false),
            Ok(())
        );
        eprintln!("H11_SUCCESS_END");
        for args in [
            (10, 9, 31, 30, 0, true),
            (10, 31, 31, 30, 0, true),
            (10, 20, 31, 30, 0, true),
            (10, 20, 30, 30, 19, true),
            (9007199254740993, 9007199254740992, 1, 2, u64::MAX, false),
        ] {
            assert_eq!(
                public_user_preparation_fresh(args.0, args.1, args.2, args.3, args.4, args.5),
                Err(409)
            );
        }
    }
    pub(crate) fn draft() -> PublicUserPreparation {
        let market = [7u8; 32];
        let key = Pubkey::new_from_array([4; 32]).to_string();
        PublicUserPreparation {
            schema: "fp005.public-user-preparation/v1".into(),
            id: "12".repeat(32),
            kind: "buy".into(),
            run_id: "1".into(),
            market_id: hex(&market),
            market_pda: Pubkey::find_program_address(
                &[market_client::state::seeds::MARKET, &market],
                &market_client::ID,
            )
            .0
            .to_string(),
            wallet: key.clone(),
            program: market_client::ID.to_string(),
            genesis: key.clone(),
            profile_digest: "13".repeat(32),
            source_digest: "14".repeat(32),
            terms_hash: "15".repeat(32),
            market_epoch: "2".into(),
            config_seq: "3".into(),
            minimum_context_slot: "10".into(),
            blockhash: key,
            last_valid_block_height: "30".into(),
            intent_id: "16".repeat(16),
            version: "legacy".into(),
            gross_micro: Some("1000000".into()),
            outcome: Some("1".into()),
            tolerance_bps: Some("1000".into()),
            referrer: None,
        }
    }
    #[test]
    fn public_user_preparation_rejects_draft_and_selector_substitution() {
        let valid = draft();
        assert!(public_user_preparation_selection(&valid).is_ok());
        let path = format!(
            "/v1/demo/runs/1/markets/{}/user-preparation/buy/{}",
            valid.market_id, valid.wallet
        );
        let selected = demo_user_preparation_path(&path).unwrap();
        assert_eq!(selected.0, 1);
        assert_eq!(selected.2, "buy");
        for suffix in ["?latest=1", "/", "/packet"] {
            assert!(demo_user_preparation_path(&format!("{path}{suffix}")).is_err());
        }
        for value in ["01", "0", "18446744073709551616"] {
            let mut d = valid.clone();
            d.run_id = value.into();
            assert!(public_user_preparation_selection(&d).is_err());
        }
        let mut foreign = valid.clone();
        foreign.market_pda = foreign.wallet.clone();
        assert!(public_user_preparation_selection(&foreign).is_err());
        let mut foreign = valid.clone();
        foreign.intent_id = "00".repeat(32);
        assert!(public_user_preparation_selection(&foreign).is_err());
        let mut foreign = valid.clone();
        foreign.profile_digest = "AA".repeat(32);
        assert!(public_user_preparation_selection(&foreign).is_err());
    }
    #[test]
    fn public_user_preparation_freshness_uses_slots_and_height_separately() {
        assert!(public_user_preparation_fresh(10, 30, 30, 30, 30, true).is_ok());
        for args in [
            (10, 9, 1, 30, 30, true),
            (10, 31, 1, 30, 31, true),
            (10, 20, 31, 30, 30, true),
            (10, 20, 30, 30, 19, true),
        ] {
            assert_eq!(
                public_user_preparation_fresh(args.0, args.1, args.2, args.3, args.4, args.5),
                Err(409)
            );
        }
        assert!(public_user_preparation_fresh(10, 20, 30, 30, 19, false).is_ok());
        assert_eq!(
            public_user_preparation_fresh(u64::MAX, u64::MAX - 1, 1, 2, u64::MAX, false),
            Err(409)
        );
    }
    #[test]
    fn public_user_preparation_kind_specific_shape() {
        let valid = draft();
        for (gross, outcome, tolerance) in [
            ("0", "1", "1000"),
            ("1", "8", "1000"),
            ("1", "1", "2001"),
            ("1", "1", "01"),
        ] {
            let mut d = valid.clone();
            d.gross_micro = Some(gross.into());
            d.outcome = Some(outcome.into());
            d.tolerance_bps = Some(tolerance.into());
            assert!(public_user_preparation_selection(&d).is_err());
        }
        let mut claim = valid.clone();
        claim.kind = "claim".into();
        assert!(public_user_preparation_selection(&claim).is_err());
        claim.gross_micro = None;
        claim.outcome = None;
        claim.tolerance_bps = None;
        claim.referrer = None;
        assert!(public_user_preparation_selection(&claim).is_ok());
        claim.referrer = Some(valid.wallet);
        assert!(public_user_preparation_selection(&claim).is_err());
    }
    #[test]
    fn public_user_preparation_closed_wire_and_clear() {
        let valid = draft();
        let wire = serde_json::to_vec(&valid).unwrap();
        let value: Value = serde_json::from_slice(&wire).unwrap();
        assert_eq!(value.as_object().unwrap().len(), 23);
        for forbidden in [
            "packet",
            "min_shares",
            "native_quantity",
            "nativeQuantity",
            "minimumShares",
        ] {
            assert!(value.get(forbidden).is_none());
        }
        let api = LocalApi::bind(
            "127.0.0.1:0",
            ProjectionCache {
                markets: b"[]".to_vec(),
                health: b"{}".to_vec(),
            },
        )
        .unwrap();
        *api.public_user_preparation.lock().unwrap() = Some(StagedPublicUserPreparation {
            draft: valid,
            market_digest: [9; 32],
        });
        let first = serde_json::to_vec(
            &api.public_user_preparation
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .draft,
        )
        .unwrap();
        let second = serde_json::to_vec(
            &api.public_user_preparation
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .draft,
        )
        .unwrap();
        assert_eq!(first, second);
        api.clear_public_user_preparation();
        assert!(api.public_user_preparation.lock().unwrap().is_none());
    }
    #[test]
    fn public_user_preparation_read_auth_role_and_methods() {
        let d = draft();
        let path = format!(
            "/v1/demo/runs/1/markets/{}/user-preparation/buy/{}",
            d.market_id, d.wallet
        );
        assert!(is_protected_path(&path));
        assert!(is_demo_read(&path));
        assert!(!is_demo_mutation(&path));
        let ordinary = LocalApi::bind(
            "127.0.0.1:0",
            ProjectionCache {
                markets: b"[]".to_vec(),
                health: b"{}".to_vec(),
            },
        )
        .unwrap();
        for method in ["GET", "POST", "PUT"] {
            let bytes=format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nContent-Length: 0\r\nAuthorization: Bearer synthetic\r\n\r\n",ordinary.local_addr().unwrap());
            let head = ordinary.parse_head(bytes.as_bytes()).unwrap();
            assert!(ordinary.admit(&head).is_err());
        }
        let foreign = format!("{path}/foreign");
        assert!(demo_user_preparation_path(&foreign).is_err());
    }
    #[test]
    fn buy_quote_bundle_requires_the_existing_authenticated_read_boundary() {
        let d = draft();
        let path = format!(
            "/v1/demo/runs/1/markets/{}/buy-quote/{}",
            d.market_id, d.wallet
        );
        assert!(
            is_protected_path(&path),
            "BUY_BUNDLE_MUST_NOT_USE_ANONYMOUS_READ"
        );
        assert!(is_demo_read(&path));
        assert!(!is_demo_mutation(&path));
        assert!(!unsigned_devnet_http_route_allowed(
            &path,
            &Route::Read(false)
        ));
        assert_eq!(demo_buy_quote_path(&path).unwrap().0, 1);
        for bad in [
            format!("{path}?latest=1"),
            format!("{path}/"),
            format!("{path}/packet"),
            path.replace("/runs/1/", "/runs/01/"),
            path.replace(&d.market_id, &d.wallet),
        ] {
            assert!(is_protected_path(&bad));
            assert!(demo_buy_quote_path(&bad).is_err());
        }
    }
    #[test]
    fn claim_quote_bundle_requires_exact_authenticated_local_read_boundary() {
        let d = draft();
        let path = format!(
            "/v1/demo/runs/1/markets/{}/claim-quote/{}",
            d.market_id, d.wallet
        );
        assert!(is_protected_path(&path));
        assert!(is_demo_read(&path));
        assert!(!is_demo_mutation(&path));
        assert!(!unsigned_devnet_http_route_allowed(
            &path,
            &Route::Read(false)
        ));
        assert_eq!(demo_user_quote_path(&path, "claim").unwrap().0, 1);
        assert!(demo_user_quote_path(&path, "buy").is_err());
        for bad in [
            format!("{path}?latest=1"),
            format!("{path}/"),
            format!("{path}/packet"),
            path.replace("/runs/1/", "/runs/01/"),
            path.replace(&d.market_id, &d.wallet),
        ] {
            assert!(is_protected_path(&bad));
            assert!(demo_user_quote_path(&bad, "claim").is_err());
        }
        assert_eq!(
            public_user_preparation_fresh(100, 120, 120, 200, 0, false),
            Ok(())
        );
        assert_eq!(
            public_user_preparation_fresh(100, 121, 121, 200, 0, false),
            Err(409)
        );
    }
}
