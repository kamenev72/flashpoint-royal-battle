use flashpoint_keeper::{
    api::{LocalApi, ProjectionCache, MAX_HEADER_BYTES},
    events::{encode_revision, ActionV1, ClockV1, RevisionV1, StatsEvidenceV1},
    planner::MarketStatusV1,
    reducer::{reduce, PendingOutcomeV1, ReliabilityV1},
    store::digest_bytes,
};
use std::{
    io::{Read, Write},
    net::TcpStream,
    thread,
};

#[path = "common/web_projection.rs"]
mod web_projection;
use web_projection::{cache, fixture};
fn json(cache: &ProjectionCache) -> serde_json::Value {
    serde_json::from_slice(cache.markets_json()).unwrap()
}

#[test]
fn markets_projection_carries_match_context() {
    use flashpoint_keeper::{
        events::{CorrectionTargetV1, PatchV1},
        reducer::{decode_projection, encode_state, DesiredSourceV1},
        store::{Projection, RevisionKey},
    };
    use serde_json::{json, Value};

    fn revision(source: &DesiredSourceV1, id: u64, action: ActionV1) -> RevisionV1 {
        let seq = source.cursor + 1;
        RevisionV1 {
            version: 1,
            source: source.config.source,
            fixture: source.config.fixture,
            seq,
            action_id: id,
            ts: seq * 1000,
            clock: None,
            status_id: None,
            confirmed: None,
            scoring_side: None,
            stats: StatsEvidenceV1::Absent,
            action,
            witness: None,
        }
    }
    fn apply(source: &mut DesiredSourceV1, revision: RevisionV1) {
        let bytes = encode_state(source).unwrap();
        let previous = Projection {
            cursor: RevisionKey {
                source: source.config.source,
                fixture: source.config.fixture,
                seq: source.cursor,
            },
            digest: digest_bytes(&bytes),
            bytes,
        };
        let event = encode_revision(&revision).unwrap();
        let effects = reduce(Some(&previous), &event, &source.config).unwrap();
        *source = decode_projection(
            &Projection {
                cursor: event.key,
                digest: digest_bytes(&effects.projection),
                bytes: effects.projection,
            },
            &source.config,
        )
        .unwrap();
    }
    fn assert_match(source: &DesiredSourceV1, expected: &Value) {
        let (_, _, context) = fixture();
        let cache = ProjectionCache::new(source, None, context).unwrap();
        for bytes in [cache.markets_json(), cache.health_json()] {
            let projection: Value = serde_json::from_slice(bytes).unwrap();
            assert_eq!(projection["match"], *expected);
        }
    }

    let (mut source, _, _) = fixture();
    let mut expected = json!({
        "period":"first_half", "clock_ms":"4000", "score":[1,0],
        "timeline":[{"side":1,"period":1,"clock_ms":"4000","confirmed":true,"valid":true}],
        "var_active":false, "healthy":true,
    });
    assert_match(&source, &expected);

    // A lower action ID must still follow the earlier goal's source sequence.
    let mut goal = revision(&source, 5, ActionV1::Goal);
    goal.clock = Some(ClockV1 {
        milliseconds: 5000,
        running: Some(true),
    });
    goal.status_id = Some(2);
    goal.confirmed = Some(false);
    goal.scoring_side = Some(2);
    goal.stats = StatsEvidenceV1::Full { side1: 1, side2: 0 };
    apply(&mut source, goal);
    expected["clock_ms"] = json!("5000");
    expected["timeline"].as_array_mut().unwrap().push(json!({
        "side":2,"period":1,"clock_ms":"5000","confirmed":false,"valid":true,
    }));
    assert_match(&source, &expected);

    let mut confirmation = revision(&source, 5, ActionV1::Goal);
    confirmation.clock = Some(ClockV1 {
        milliseconds: 5000,
        running: Some(true),
    });
    confirmation.status_id = Some(2);
    confirmation.confirmed = Some(true);
    confirmation.scoring_side = Some(2);
    confirmation.stats = StatsEvidenceV1::Full { side1: 1, side2: 1 };
    apply(&mut source, confirmation);
    expected["score"] = json!([1, 1]);
    expected["timeline"][1]["confirmed"] = json!(true);
    assert_match(&source, &expected);

    let mut correction = revision(
        &source,
        5,
        ActionV1::Amend {
            target: CorrectionTargetV1::Goal,
            new: PatchV1 {
                clock: Some(ClockV1 {
                    milliseconds: 5500,
                    running: Some(true),
                }),
                status_id: None,
                scoring_side: None,
            },
            previous: PatchV1 {
                clock: Some(ClockV1 {
                    milliseconds: 5000,
                    running: Some(true),
                }),
                status_id: None,
                scoring_side: None,
            },
        },
    );
    correction.clock = Some(ClockV1 {
        milliseconds: 99000,
        running: Some(true),
    });
    apply(&mut source, correction);
    expected["timeline"][1]["clock_ms"] = json!("5500");
    assert_match(&source, &expected);

    let var = revision(&source, 3, ActionV1::Var);
    apply(&mut source, var);
    expected["var_active"] = json!(true);
    expected["healthy"] = json!(false);
    assert_match(&source, &expected);

    let mut discard = revision(&source, 5, ActionV1::Discard);
    discard.stats = StatsEvidenceV1::Full { side1: 1, side2: 0 };
    apply(&mut source, discard);
    expected["score"] = json!([1, 0]);
    expected["timeline"][1]["valid"] = json!(false);
    assert_match(&source, &expected);

    let var_end = revision(&source, 3, ActionV1::VarEnd);
    apply(&mut source, var_end);
    expected["var_active"] = json!(false);
    expected["healthy"] = json!(true);
    assert_match(&source, &expected);

    let mut status = revision(&source, 30, ActionV1::Status);
    status.status_id = Some(3);
    apply(&mut source, status);
    expected["period"] = Value::Null;
    assert_match(&source, &expected);

    let half_time = revision(&source, 31, ActionV1::HalfTimeFinalised);
    apply(&mut source, half_time);
    expected["period"] = json!("half_time");
    assert_match(&source, &expected);

    let mut second_half = revision(&source, 32, ActionV1::Status);
    second_half.status_id = Some(4);
    second_half.clock = Some(ClockV1 {
        milliseconds: u64::MAX,
        running: Some(true),
    });
    apply(&mut source, second_half);
    expected["period"] = json!("second_half");
    expected["clock_ms"] = json!(u64::MAX.to_string());
    assert_match(&source, &expected);

    let full_time = revision(&source, 33, ActionV1::GameFinalised);
    apply(&mut source, full_time);
    expected["period"] = json!("full_time");
    assert_match(&source, &expected);

    let mut connected = revision(&source, 1, ActionV1::Connected);
    connected.seq = source.config.first_seq;
    connected.ts = 0;
    let event = encode_revision(&connected).unwrap();
    let effects = reduce(None, &event, &source.config).unwrap();
    let pre_match = decode_projection(
        &Projection {
            cursor: event.key,
            digest: digest_bytes(&effects.projection),
            bytes: effects.projection,
        },
        &source.config,
    )
    .unwrap();
    assert_match(
        &pre_match,
        &json!({
            "period":"pre_match", "clock_ms":null, "score":[0,0],
            "timeline":[], "var_active":false, "healthy":false,
        }),
    );
}

#[test]
fn api_unsigned_precision_and_unknown_states() {
    let (mut s, c, x) = fixture();
    s.markets[0].pending = PendingOutcomeV1::Winner {
        index: 0,
        reference_seq: 4,
    };
    let v = json(&ProjectionCache::new(&s, Some(&c), x).unwrap());
    assert_eq!(v["schema_version"], 1);
    assert_eq!(v["context_slot"], u64::MAX.to_string());
    assert_eq!(v["cursor"]["seq"], "4");
    assert_eq!(v["markets"][0]["original_terms"]["fixture_id"], "91");
    assert_eq!(
        v["markets"][0]["original_terms"]["opening_clock_ms"],
        "4000"
    );
    assert_eq!(v["markets"][0]["original_terms"]["k"], 3);
    assert_eq!(
        v["markets"][0]["original_terms"]["question"]["predicate"],
        1
    );
    assert_eq!(
        v["markets"][0]["original_terms"]["canonical_hex"]
            .as_str()
            .unwrap()
            .len(),
        186
    );
    assert_eq!(v["markets"][0]["observed"]["epoch"], u32::MAX.to_string());
    assert_eq!(
        v["markets"][0]["observed"]["outcome_shares_q64"][0],
        u128::MAX.to_string()
    );
    assert_eq!(v["markets"][0]["observed"]["status"], "paused");
    assert_eq!(v["markets"][0]["desired_status"], "result_pending");
    assert_eq!(v["freshness"], "stale");
    assert_eq!(v["finalized_current"], false);
    assert_eq!(v["markets"][0]["price_q64"], serde_json::Value::Null);
    let unknown = json(&ProjectionCache::new(&s, None, x).unwrap());
    assert_eq!(unknown["markets"][0]["observed"], serde_json::Value::Null);
    assert_eq!(unknown["chain_status"], "unknown");
}
#[test]
fn api_rejects_foreign_regressing_and_malformed_projection() {
    let (s, mut c, x) = fixture();
    c.genesis = [14; 32];
    assert!(ProjectionCache::new(&s, Some(&c), x).is_err());
    c.genesis = x.genesis;
    c.context_slot -= 1;
    assert!(ProjectionCache::new(&s, Some(&c), x).is_err());
    c.context_slot = u64::MAX;
    c.facts[0].identity.birth_ref = [9; 32];
    assert!(ProjectionCache::new(&s, Some(&c), x).is_err());
    let (mut s, c, x) = fixture();
    s.markets[0].original_terms[0] = 255;
    assert!(ProjectionCache::new(&s, Some(&c), x).is_err());
}
#[test]
fn api_rejects_nonloopback_and_mutation_routes() {
    for address in [
        "0.0.0.0:0",
        "192.0.2.1:80",
        "localhost:80",
        "http://127.0.0.1:80",
        "[::]:0",
        "127.0.0.2:0",
    ] {
        assert!(LocalApi::bind(address, cache()).is_err(), "{address}");
    }
    let api = LocalApi::bind("127.0.0.1:0", cache()).unwrap();
    for request in [
        "POST /markets HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        "GET /buy HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        "GET /markets?x=1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        "GET /markets#x HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        "GET http://127.0.0.1/health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        "GET /health HTTP/1.1\r\nHost: evil.example\r\n\r\n",
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: secret\r\n\r\n",
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\nContent-Length: 0\r\n\r\n",
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nTransfer-Encoding: chunked\r\n\r\n",
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 1\r\n\r\nx",
        "GET /health HTTP/1.1\nHost: 127.0.0.1\n\n",
    ] {
        assert!(
            !api.response(request.as_bytes())
                .starts_with(b"HTTP/1.1 200"),
            "{request:?}"
        );
    }
    assert!(!api
        .response(&vec![b'x'; MAX_HEADER_BYTES + 1])
        .starts_with(b"HTTP/1.1 200"));
}
#[test]
fn api_never_exposes_raw_feed_or_signers_and_serves_local_http() {
    let api = LocalApi::bind("127.0.0.1:0", cache()).unwrap();
    let body = String::from_utf8(api.response(b"GET /markets HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"))
        .unwrap();
    for forbidden in [
        "goals",
        "actions",
        "players",
        "signer",
        "private",
        "probability",
        "wallet",
        "raw_feed",
        "first_seq",
        "first_ts",
        "prefix_digest",
        "birth_trace",
        "corrected_clock",
    ] {
        assert!(!body.contains(forbidden));
    }
    let addr = api.local_addr().unwrap();
    let worker = thread::spawn(move || api.serve_one().unwrap());
    let mut client = TcpStream::connect(addr).unwrap();
    client
        .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
        .unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    worker.join().unwrap();
    assert!(response.starts_with("HTTP/1.1 200"));
    assert!(response.contains("\"read_only\":true"));
}

#[test]
fn api_cache_is_an_immutable_explicit_projection() {
    let (mut s, mut c, x) = fixture();
    let cache = ProjectionCache::new(&s, Some(&c), x).unwrap();
    let before = cache.markets_json().to_vec();
    s.connected = false;
    c.context_slot = 0;
    assert_eq!(cache.markets_json(), before.as_slice());
    let v = json(&cache);
    assert_eq!(v["cache"], true);
    assert_eq!(v["history_class"], "local_archive");
    assert_eq!(v["chain_status"], "finalized_cache");
}

#[test]
fn api_unknown_age_and_independent_source_obstacles_are_not_finalized_current() {
    let (s, c, mut x) = fixture();
    x.stale = false;
    let v = json(&ProjectionCache::new(&s, Some(&c), x).unwrap());
    assert_eq!(v["freshness"], "unknown");
    assert_eq!(v["source_age_ms"], serde_json::Value::Null);
    assert_eq!(v["finalized_current"], false);
    x.source_age_ms = Some(0);
    let v = json(&ProjectionCache::new(&s, Some(&c), x).unwrap());
    assert_eq!(v["freshness"], "fresh");
    assert_eq!(v["source_age_ms"], "0");
    assert_eq!(v["source"]["reliability"], "reliable");
    assert_eq!(v["source"]["healthy"], true);
    assert_eq!(v["finalized_current"], true);
    for reliability in [ReliabilityV1::Unknown, ReliabilityV1::Unreliable] {
        let mut unknown = s.clone();
        unknown.reliability = reliability;
        unknown.markets[0].pending = PendingOutcomeV1::Winner {
            index: 0,
            reference_seq: 4,
        };
        let v = json(&ProjectionCache::new(&unknown, Some(&c), x).unwrap());
        assert_eq!(v["finalized_current"], false);
        assert_eq!(v["source"]["healthy"], false);
        assert_eq!(v["markets"][0]["desired_status"], "paused");
    }
    for obstacle in 0..2 {
        let mut unhealthy = s.clone();
        if obstacle == 0 {
            unhealthy.connected = false;
        } else {
            unhealthy.stats_conflict = true;
        }
        let v = json(&ProjectionCache::new(&unhealthy, Some(&c), x).unwrap());
        assert_eq!(v["source"]["reliability"], "reliable");
        assert_eq!(v["source"]["healthy"], false);
        assert_eq!(v["markets"][0]["desired_status"], "paused");
        assert_eq!(v["finalized_current"], false);
    }
    let v = json(&ProjectionCache::new(&s, None, x).unwrap());
    assert_eq!(v["finalized_current"], false);
    assert_eq!(v["context_slot"], serde_json::Value::Null);
}

#[test]
fn api_reuses_source_and_snapshot_validation_and_exact_coverage() {
    let (s, c, x) = fixture();
    let mut malformed = s.clone();
    malformed.version = 99;
    assert!(ProjectionCache::new(&malformed, Some(&c), x).is_err());
    let mut malformed = s.clone();
    malformed.markets[0].market_id = [0; 32];
    assert!(ProjectionCache::new(&malformed, Some(&c), x).is_err());
    let mut malformed = c.clone();
    malformed.facts.pop();
    assert!(ProjectionCache::new(&s, Some(&malformed), x).is_err());
    let mut malformed = c.clone();
    malformed.facts.push(malformed.facts[0].clone());
    assert!(ProjectionCache::new(&s, Some(&malformed), x).is_err());
    let mut malformed = c.clone();
    malformed.facts[0].active_slot = Some([0; 32]);
    assert!(ProjectionCache::new(&s, Some(&malformed), x).is_err());
    let mut malformed = c.clone();
    malformed.facts[0]
        .market
        .as_mut()
        .unwrap()
        .outcome_shares
        .clear();
    assert!(ProjectionCache::new(&s, Some(&malformed), x).is_err());
    let mut malformed = c.clone();
    malformed.facts[0].market.as_mut().unwrap().paid_refunds = 1;
    assert!(ProjectionCache::new(&s, Some(&malformed), x).is_err());
    let mut foreign = x;
    foreign.program = [0; 32];
    assert!(ProjectionCache::new(&s, None, foreign).is_err());
}

#[test]
fn api_chain_terminal_and_absence_are_observations_not_source_outcomes() {
    let (s, mut c, x) = fixture();
    let observed = c.facts[0].market.as_mut().unwrap();
    observed.status = MarketStatusV1::Resolved;
    observed.winning_shares = u128::MAX;
    observed.resolution_ref = [27; 32];
    observed.paid_winnings = u64::MAX;
    observed.paid_cashback = u64::MAX;
    c.facts[0].active_slot = None;
    let v = json(&ProjectionCache::new(&s, Some(&c), x).unwrap());
    let resolved = v["markets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["observed"]["status"] == "resolved")
        .unwrap();
    assert_eq!(
        resolved["observed"]["winning_shares_q64"],
        u128::MAX.to_string()
    );
    assert_eq!(
        resolved["observed"]["paid_winnings_micro_usdc"],
        u64::MAX.to_string()
    );
    assert_eq!(
        resolved["observed"]["paid_cashback_micro_usdc"],
        u64::MAX.to_string()
    );
    assert_eq!(resolved["observed"]["resolution_ref"], "1b".repeat(32));
    c.facts[0].market = None;
    let v = json(&ProjectionCache::new(&s, Some(&c), x).unwrap());
    assert!(v["markets"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["observed"].is_null()));
}

#[test]
fn api_http_rejects_smuggling_control_headers_and_accepts_literal_ipv6() {
    let api = LocalApi::bind("127.0.0.1:0", cache()).unwrap();
    for request in [
        "GET /health HTTP/1.1\r\n\r\n",
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nHost: 127.0.0.1\r\n\r\n",
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: token=synthetic\r\n\r\n",
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n X-Folded: synthetic\r\n\r\n",
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\nGET /markets HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1.evil.example\r\n\r\n",
    ] { assert!(!api.response(request.as_bytes()).starts_with(b"HTTP/1.1 200")); }
    let api = LocalApi::bind("[::1]:0", cache()).unwrap();
    assert!(api
        .response(b"GET /health HTTP/1.1\r\nHost: [::1]\r\n\r\n")
        .starts_with(b"HTTP/1.1 200"));
}

struct ApiFixture {
    dir: std::path::PathBuf,
    db: std::path::PathBuf,
    context: std::path::PathBuf,
}
impl Drop for ApiFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
struct ApiChild(std::process::Child);
impl Drop for ApiChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn process_fixture(overlay: bool, stale: bool) -> ApiFixture {
    use flashpoint_keeper::{
        planner::encode_snapshot,
        store::{FeedbackEffects, FinalizedFeedback, SourceAnchor, Store},
    };
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "fp002-api-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let f = ApiFixture {
        db: dir.join("cache.sqlite"),
        context: dir.join("public.json"),
        dir,
    };
    let (source, mut snapshot, _) = fixture();
    snapshot.context_slot = 100;
    let config = source.config;
    let mut store = Store::open(&f.db).unwrap();
    store
        .bind_chain(snapshot.genesis, snapshot.program)
        .unwrap();
    for (seq, action, side, score) in [
        (2, ActionV1::Connected, None, [0, 0]),
        (3, ActionV1::Status, None, [0, 0]),
        (4, ActionV1::Goal, Some(1), [1, 0]),
    ] {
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
            .apply_event(&event, |p| {
                reduce(p, &event, &config).map_err(|e| e.to_string())
            })
            .unwrap();
    }
    if overlay {
        let p = store.projection(7, 91).unwrap().unwrap();
        let bytes = encode_snapshot(&snapshot).unwrap();
        let feedback = FinalizedFeedback {
            genesis: snapshot.genesis,
            program: snapshot.program,
            source_anchor: SourceAnchor {
                cursor: p.cursor,
                projection_digest: p.digest,
            },
            context_slot: snapshot.context_slot,
            snapshot_digest: digest_bytes(&bytes),
            snapshot: bytes,
        };
        store
            .apply_chain_feedback(&feedback, |_| {
                Ok(FeedbackEffects {
                    overlay: vec![1],
                    overlay_digest: digest_bytes(&[1]),
                    intents: vec![],
                    quarantine: vec![],
                    observations: vec![],
                })
            })
            .unwrap();
        if stale {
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
                action: ActionV1::Status,
                witness: None,
            })
            .unwrap();
            store
                .apply_event(&event, |p| {
                    reduce(p, &event, &config).map_err(|e| e.to_string())
                })
                .unwrap();
        }
    }
    drop(store);
    let public = flashpoint_keeper::sender::PublicContext {
        fee_payer: [1; 32],
        creation_payer: [2; 32],
        creator: [3; 32],
        resolver: [4; 32],
        pauser: [5; 32],
        usdc_mint: [6; 32],
        rent_refund_to: [7; 32],
        admin: [8; 32],
        compute_unit_price_micro_lamports: 0,
    };
    std::fs::write(&f.context, serde_json::to_vec(&serde_json::json!({"version":1,"public":public,"reducer":config,"admission_window_slots":10})).unwrap()).unwrap();
    f
}
fn api_command(f: &ApiFixture, bind: &str) -> std::process::Command {
    let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_flashpoint-keeper"));
    c.args(["api", "--db"])
        .arg(&f.db)
        .arg("--context")
        .arg(&f.context)
        .args(["--bind", bind]);
    c
}
fn start_api(f: &ApiFixture) -> (ApiChild, std::net::SocketAddr) {
    start_api_mode(f, None)
}
fn start_api_mode(f: &ApiFixture, origin: Option<&str>) -> (ApiChild, std::net::SocketAddr) {
    use std::io::BufRead;
    let mut command = api_command(f, "127.0.0.1:0");
    if let Some(origin) = origin {
        command.args(["--web-origin", origin]);
    }
    let mut child = ApiChild(
        command
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    let stdout = child.0.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = thread::spawn(move || {
        let mut line = String::new();
        let _ = std::io::BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });
    let line = rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("API startup is bounded");
    reader.join().unwrap();
    let addr = line
        .strip_prefix("keeper api historical cache: ")
        .expect("explicit historical-cache startup label")
        .trim()
        .parse()
        .unwrap();
    (child, addr)
}
fn http(addr: std::net::SocketAddr, request: &str) -> String {
    let mut client = TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(2)).unwrap();
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(3)))
        .unwrap();
    client.write_all(request.as_bytes()).unwrap();
    let mut out = String::new();
    client.read_to_string(&mut out).unwrap();
    out
}
#[test]
fn api_cli_serves_historical_store_cache_and_releases_writer() {
    for (overlay, stale) in [(true, false), (false, false), (true, true)] {
        let f = process_fixture(overlay, stale);
        let (_child, addr) = start_api(&f);
        let _writer = flashpoint_keeper::store::Store::open(&f.db)
            .expect("HTTP must not retain Store writer lock");
        let response = http(addr, "GET /markets HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        assert!(response.starts_with("HTTP/1.1 200"));
        let v: serde_json::Value =
            serde_json::from_str(response.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(v["cache"], true);
        assert_eq!(v["freshness"], "stale");
        assert_eq!(v["source_age_ms"], serde_json::Value::Null);
        assert_eq!(v["finalized_current"], false);
        assert_eq!(
            v["chain_status"],
            if overlay && !stale {
                "finalized_cache"
            } else {
                "unknown"
            }
        );
        assert_eq!(v["markets"][0]["price_q64"], serde_json::Value::Null);
        for forbidden in [
            "raw_feed",
            "signer",
            "private",
            "wallet",
            "players",
            "probability",
            "projection_digest",
        ] {
            assert!(!response.contains(forbidden));
        }
        assert!(
            http(addr, "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .contains("\"read_only\":true")
        );
        for request in [
            "POST /markets HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            "GET /buy HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            "GET /auth HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            "bad\r\n\r\n",
        ] {
            assert!(!http(addr, request).starts_with("HTTP/1.1 200"));
        }
    }
}
#[test]
fn api_cli_validates_literal_bind_before_missing_input_files() {
    let f = process_fixture(false, false);
    std::fs::remove_file(&f.context).unwrap();
    std::fs::remove_file(&f.db).unwrap();
    for bind in [
        "0.0.0.0:80",
        "localhost:80",
        "127.0.0.2:80",
        "[::]:80",
        "http://127.0.0.1:80",
    ] {
        let out = api_command(&f, bind).output().unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("keeper api refused: Arguments"));
        assert!(!f.db.exists());
    }
}
#[test]
fn api_cli_refuses_invalid_public_context_and_nonregular_database() {
    let f = process_fixture(true, false);
    std::fs::write(&f.context, vec![b' '; 8193]).unwrap();
    let out = api_command(&f, "127.0.0.1:0").output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("keeper api refused: Context"));
    #[cfg(unix)]
    {
        std::fs::remove_file(&f.context).unwrap();
        std::os::unix::fs::symlink(&f.db, &f.context).unwrap();
        let out = api_command(&f, "127.0.0.1:0").output().unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("keeper api refused: Context"));
        std::fs::remove_file(&f.context).unwrap();
    }
    let other = process_fixture(false, false);
    std::fs::copy(&other.context, &f.context).unwrap();
    std::fs::remove_file(&f.db).unwrap();
    std::fs::create_dir(&f.db).unwrap();
    let out = api_command(&f, "127.0.0.1:0").output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("keeper api refused: Storage"));
}

#[test]
fn api_cli_rejects_foreign_config_chain_and_treats_obsolete_floor_as_unknown() {
    let f = process_fixture(true, false);
    let original = std::fs::read(&f.context).unwrap();
    for (field, value) in [
        ("archive_digest", serde_json::json!([18; 32].to_vec())),
        ("fixture", serde_json::json!(92)),
        ("ttl_ms", serde_json::json!(120_000)),
    ] {
        let mut v: serde_json::Value = serde_json::from_slice(&original).unwrap();
        v["reducer"][field] = value;
        std::fs::write(&f.context, serde_json::to_vec(&v).unwrap()).unwrap();
        let out = api_command(&f, "127.0.0.1:0").output().unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("keeper api refused:"));
    }
    std::fs::write(&f.context, &original).unwrap();
    let mut store = flashpoint_keeper::store::Store::open(&f.db).unwrap();
    store.advance_context_floor(101).unwrap();
    drop(store);
    let (_child, addr) = start_api(&f);
    let response = http(addr, "GET /markets HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    let v: serde_json::Value =
        serde_json::from_str(response.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(v["chain_status"], "unknown");
    drop(_child);
    let foreign = process_fixture(false, false);
    // Changing the public source configuration cannot select an unrelated journal.
    let mut v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&foreign.context).unwrap()).unwrap();
    v["version"] = serde_json::json!(2);
    std::fs::write(&foreign.context, serde_json::to_vec(&v).unwrap()).unwrap();
    let out = api_command(&foreign, "127.0.0.1:0").output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("keeper api refused: Context"));
}

#[test]
fn api_cli_refuses_marker_only_fault_instead_of_presenting_healthy_source() {
    let f = process_fixture(true, false);
    let mut store = flashpoint_keeper::store::Store::open(&f.db).unwrap();
    store.latch_source_fault(7, 91, [33; 32], None).unwrap();
    drop(store);
    let out = api_command(&f, "127.0.0.1:0").output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("keeper api refused: Context"));
}

fn browser_request(api: &LocalApi, path: &str, origin: &str, site: &str, extra: &str) -> String {
    format!("GET {path} HTTP/1.1\r\nHost: {}\r\nOrigin: {origin}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: {site}\r\n{extra}\r\n", api.local_addr().unwrap())
}

#[test]
fn browser_exact_origin_and_fetch_metadata_required() {
    let api = LocalApi::bind_browser("127.0.0.1:0", cache(), "http://127.0.0.1:4173").unwrap();
    let request = browser_request(&api, "/markets", "http://127.0.0.1:4173", "same-site", "");
    assert!(api
        .response(request.as_bytes())
        .starts_with(b"HTTP/1.1 200"));
}

#[test]
fn browser_cors_is_exact_opt_in_and_native_get_stays_available() {
    for (bind, origin, site) in [
        ("127.0.0.1:0", "http://127.0.0.1:4173", "same-site"),
        ("[::1]:0", "http://[::1]:4173", "same-site"),
        ("127.0.0.1:0", "http://[::1]:4173", "cross-site"),
        ("[::1]:0", "http://127.0.0.1:4173", "cross-site"),
    ] {
        let api = LocalApi::bind_browser(bind, cache(), origin).unwrap();
        for path in ["/markets", "/health"] {
            let extra = format!("Accept: */*\r\nAccept-Encoding: gzip, deflate, br\r\nAccept-Language: en-US\r\nUser-Agent: Synthetic browser\r\nConnection: keep-alive\r\nSec-CH-UA: \"Chromium\";v=\"140\"\r\nSec-CH-UA-Mobile: ?0\r\nSec-CH-UA-Platform: \"Linux\"\r\nReferer: {origin}/\r\nCache-Control: no-cache, no-store, max-age=0\r\nPragma: no-cache\r\n");
            let response = String::from_utf8(
                api.response(browser_request(&api, path, origin, site, &extra).as_bytes()),
            )
            .unwrap();
            assert!(response.starts_with("HTTP/1.1 200"), "{response}");
            assert!(response.contains(&format!(
                "Access-Control-Allow-Origin: {origin}\r\nVary: Origin\r\n"
            )));
            assert!(!response.contains("Allow-Credentials"));
        }
        let native = format!(
            "GET /health HTTP/1.1\r\nHost: {}\r\n\r\n",
            api.local_addr().unwrap()
        );
        let response = String::from_utf8(api.response(native.as_bytes())).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
        assert!(!response.contains("Access-Control-"));
        let native_api = LocalApi::bind(bind, cache()).unwrap();
        assert!(!native_api
            .response(browser_request(&native_api, "/health", origin, site, "").as_bytes())
            .starts_with(b"HTTP/1.1 200"));
    }
}

#[test]
fn browser_refusals_never_receive_cors_headers() {
    let origin = "http://127.0.0.1:4173";
    let api = LocalApi::bind_browser("127.0.0.1:0", cache(), origin).unwrap();
    let valid = browser_request(&api, "/markets", origin, "same-site", "");
    let mut invalid = Vec::new();
    for line in [
        format!("Origin: {origin}\r\n"),
        "Sec-Fetch-Mode: cors\r\n".into(),
        "Sec-Fetch-Dest: empty\r\n".into(),
        "Sec-Fetch-Site: same-site\r\n".into(),
    ] {
        invalid.push(valid.replace(&line, ""));
    }
    for (old, new) in [
        (origin, "http://127.0.0.1:4174"),
        (origin, "null"),
        (origin, "*"),
        (origin, "http://localhost:4173"),
        ("Mode: cors", "Mode: navigate"),
        ("Dest: empty", "Dest: document"),
        ("Site: same-site", "Site: cross-site"),
        ("Site: same-site", "Site: same-origin"),
        ("GET /", "OPTIONS /"),
        ("GET /", "POST /"),
        ("/markets HTTP", "/markets?x=1 HTTP"),
    ] {
        invalid.push(valid.replace(old, new));
    }
    invalid.push(valid.replace(
        &format!("Host: {}", api.local_addr().unwrap()),
        "Host: 127.0.0.1:1",
    ));
    for extra in [
        "Cookie: synthetic=1\r\n",
        "Authorization: synthetic\r\n",
        "X-Private: synthetic\r\n",
        "Transfer-Encoding: chunked\r\n",
        "Content-Length: 1\r\n",
        "Origin: http://127.0.0.1:4173\r\n",
        "oRiGiN: http://127.0.0.1:4173\r\n",
        "Referer: http://127.0.0.1:4173/path\r\n",
        "Referer: http://127.0.0.1:4174/\r\n",
        "Cache-Control: max-age=1\r\n",
        "Pragma: cache\r\n",
        "Accept: a\tb\r\n",
        "Accept: syntheticé\r\n",
        " Bad: folded\r\n",
    ] {
        invalid.push(browser_request(
            &api,
            "/markets",
            origin,
            "same-site",
            extra,
        ));
    }
    invalid.push(format!("{valid}body"));
    invalid.push(browser_request(
        &api,
        "/markets",
        origin,
        "same-site",
        &format!("User-Agent: {}\r\n", "a".repeat(MAX_HEADER_BYTES)),
    ));
    let native_with_browser_header = format!(
        "GET /health HTTP/1.1\r\nHost: {}\r\nAccept-Encoding: gzip\r\n\r\n",
        api.local_addr().unwrap()
    );
    invalid.push(native_with_browser_header);
    for request in invalid {
        let response = String::from_utf8(api.response(request.as_bytes())).unwrap();
        assert!(
            !response.starts_with("HTTP/1.1 200"),
            "accepted {request:?}"
        );
        assert!(!response.contains("Access-Control-"), "{response}");
    }
}

#[test]
fn browser_origin_is_only_canonical_literal_http_loopback() {
    for origin in [
        "http://127.0.0.1:1",
        "http://127.0.0.1:65535",
        "http://[::1]:4173",
    ] {
        assert!(LocalApi::validate_web_origin(origin).is_ok(), "{origin}");
    }
    for origin in [
        "null",
        "*",
        "http://127.0.0.1",
        "http://127.0.0.1:0",
        "http://127.0.0.1:65536",
        "http://127.0.0.1:04173",
        "http://localhost:4173",
        "http://127.0.0.2:4173",
        "https://127.0.0.1:4173",
        "http://127.0.0.1:4173/",
        "http://u:p@127.0.0.1:4173",
        "http://127.0.0.1:4173?q=1",
        "http://127.0.0.1:4173#x",
        "http://[0:0:0:0:0:0:0:1]:4173",
        "http://[::ffff:127.0.0.1]:4173",
        "http://127.000.000.001:4173",
    ] {
        assert!(LocalApi::validate_web_origin(origin).is_err(), "{origin}");
        assert!(LocalApi::bind_browser("127.0.0.1:0", cache(), origin).is_err());
    }
}

#[test]
fn browser_cli_uses_the_same_actual_historical_projection_cache() {
    let f = process_fixture(true, false);
    let origin = "http://127.0.0.1:4173";
    let (_child, addr) = start_api_mode(&f, Some(origin));
    let _writer = flashpoint_keeper::store::Store::open(&f.db).unwrap();
    let request = format!("GET /markets HTTP/1.1\r\nHost: {addr}\r\nOrigin: {origin}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n\r\n");
    let response = http(addr, &request);
    assert!(response.starts_with("HTTP/1.1 200"));
    assert!(response.contains(&format!("Access-Control-Allow-Origin: {origin}\r\n")));
    assert!(response.contains("\"chain_status\":\"finalized_cache\""));
    assert!(response.contains("\"finalized_current\":false"));
}

#[test]
fn tracked_browser_fixture_is_actual_rust_projection() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../clients/ts/tests/fixtures/market-projection.json");
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(value, json(&cache()));
}

const AUTH_ORIGIN: &str = "http://127.0.0.1:4173";

fn auth_frame(addr: std::net::SocketAddr, path: &str, body: &str, headers: &str) -> String {
    format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{headers}\r\n{body}", body.len())
}

fn auth_http(addr: std::net::SocketAddr, request: &str) -> String {
    let mut client = TcpStream::connect(addr).unwrap();
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(3)))
        .unwrap();
    client.write_all(request.as_bytes()).unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();
    let mut response = String::new();
    // A refused pipelined request may close with unread TCP bytes.
    match client.read_to_string(&mut response) {
        Ok(_) => (),
        Err(error)
            if error.kind() == std::io::ErrorKind::ConnectionReset && !response.is_empty() =>
        {
            ()
        }
        Err(error) => panic!("bounded synthetic HTTP read: {error}"),
    }
    response
}

fn auth_status(response: &str, status: u16) {
    assert!(
        response.starts_with(&format!("HTTP/1.1 {status} ")),
        "expected static status {status}, received {}",
        response.lines().next().unwrap_or("empty")
    );
}

fn auth_json(response: &str) -> serde_json::Value {
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

fn auth_challenge(addr: std::net::SocketAddr, wallet: &str) -> serde_json::Value {
    let body = serde_json::json!({"wallet":wallet}).to_string();
    let response = auth_http(addr, &auth_frame(addr, "/v1/auth/challenge", &body, ""));
    auth_status(&response, 200);
    auth_json(&response)
}

fn signed_proof(challenge: &serde_json::Value, wallet: &solana_keypair::Keypair) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use solana_signer::Signer;
    let message = challenge["message"].as_str().unwrap().as_bytes();
    serde_json::json!({
        "challenge_id":challenge["challenge_id"], "account":wallet.pubkey().to_string(),
        "signed_message":STANDARD.encode(message),
        "signature":STANDARD.encode(wallet.sign_message(message).as_ref()), "signature_type":"ed25519"
    }).to_string()
}

#[test]
fn auth_production_signature_replay_restart_and_persistent_logout() {
    use solana_signer::Signer;
    let f = process_fixture(true, false);
    let (child, addr) = start_api_mode(&f, Some(AUTH_ORIGIN));
    let wallet = solana_keypair::Keypair::new();
    let challenge = auth_challenge(addr, &wallet.pubkey().to_string());
    assert_eq!(challenge.as_object().unwrap().len(), 12);
    assert_eq!(challenge["schema_version"], 1);
    assert_eq!(challenge["origin"], AUTH_ORIGIN);
    assert_eq!(challenge["domain"], "127.0.0.1:4173");
    assert_eq!(challenge["audience"], "flashpoint-local-wallet-auth-v1");
    assert_eq!(challenge["program"], market_client::ID.to_string());
    assert_eq!(
        challenge["resources"],
        serde_json::json!(["profile", "privacy", "x"])
    );
    let issued: u64 = challenge["issued_at"].as_str().unwrap().parse().unwrap();
    let expires: u64 = challenge["expires_at"].as_str().unwrap().parse().unwrap();
    assert_eq!(expires - issued, 300);
    let policy = wallet_auth::Policy::new(
        AUTH_ORIGIN,
        fixture().2.genesis,
        market_client::ID.to_bytes(),
    )
    .unwrap();
    assert!(wallet_auth::parse_challenge(
        challenge["message"].as_str().unwrap().as_bytes(),
        &policy,
        issued
    )
    .is_ok());
    let proof = signed_proof(&challenge, &wallet);
    let response = auth_http(addr, &auth_frame(addr, "/v1/auth/verify", &proof, ""));
    auth_status(&response, 200);
    let grant = auth_json(&response);
    assert_eq!(grant.as_object().unwrap().len(), 7);
    assert_eq!(grant["session_version"], "1");
    assert_eq!(grant["wallet"], wallet.pubkey().to_string());
    assert_eq!(
        grant["resources"],
        serde_json::json!(["profile", "privacy", "x"])
    );
    let token = grant["token"].as_str().unwrap();
    assert_eq!(token.len(), 43);
    assert_eq!(grant["session_binding"].as_str().unwrap().len(), 64);
    // Opening the real Store proves HTTP does not retain its writer lease.
    let mut store = flashpoint_keeper::store::Store::open(&f.db).unwrap();
    let policy =
        flashpoint_keeper::auth::ServerAuthPolicy::from_store(AUTH_ORIGIN, &store).unwrap();
    assert!(store.authenticate_wallet(&policy, token, issued).is_ok());
    drop(store);
    auth_status(
        &auth_http(addr, &auth_frame(addr, "/v1/auth/verify", &proof, "")),
        401,
    );
    drop(child);
    let (_child, addr) = start_api_mode(&f, Some(AUTH_ORIGIN));
    auth_status(
        &auth_http(addr, &auth_frame(addr, "/v1/auth/verify", &proof, "")),
        401,
    );
    let authorization = format!("Authorization: Bearer {token}\r\n");
    for _ in 0..2 {
        let out = auth_http(
            addr,
            &auth_frame(addr, "/v1/auth/logout", "{}", &authorization),
        );
        auth_status(&out, 200);
        assert_eq!(
            auth_json(&out),
            serde_json::json!({"schema_version":1,"logged_out":true})
        );
    }
    let mut store = flashpoint_keeper::store::Store::open(&f.db).unwrap();
    let policy =
        flashpoint_keeper::auth::ServerAuthPolicy::from_store(AUTH_ORIGIN, &store).unwrap();
    assert!(store.authenticate_wallet(&policy, token, issued).is_err());
    drop(store);
    auth_status(
        &auth_http(
            addr,
            &format!("GET /markets HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
        ),
        200,
    );
}

#[test]
fn auth_browser_preflight_and_headless_share_the_server_policy() {
    let f = process_fixture(true, false);
    let (_child, addr) = start_api_mode(&f, Some(AUTH_ORIGIN));
    let wallet = market_client::ID.to_string();
    let body = serde_json::json!({"wallet":wallet}).to_string();
    let browser = format!("Origin: {AUTH_ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\nReferer: {AUTH_ORIGIN}/\r\n");
    for headers in ["", "User-Agent: Synthetic native\r\nAccept: */*\r\nAccept-Encoding: gzip, deflate\r\nAccept-Language: en-US\r\nSec-Fetch-Mode: cors\r\n", &browser] {
        let response = auth_http(addr, &auth_frame(addr, "/v1/auth/challenge", &body, headers));
        auth_status(&response, 200);
        assert_eq!(auth_json(&response)["origin"], AUTH_ORIGIN);
        assert_eq!(response.contains("Access-Control-Allow-Origin:"), !headers.is_empty() && headers.contains("Origin:"));
        assert!(!response.contains("Allow-Credentials"));
    }
    for (path, requested, expected) in [
        ("/v1/auth/challenge", "content-type", 204),
        ("/v1/auth/verify", "content-type", 204),
        ("/v1/auth/logout", "authorization,content-type", 204),
        ("/v1/auth/logout", "content-type, authorization", 204),
        ("/v1/auth/challenge", "authorization,content-type", 400),
        ("/v1/auth/logout", "content-type,x-extra", 400),
        ("/v1/auth/logout", "content-type,content-type", 400),
        ("/v1/auth/unknown", "content-type", 404),
        ("/markets", "content-type", 405),
    ] {
        let request = format!("OPTIONS {path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: {AUTH_ORIGIN}\r\nAccess-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: {requested}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n\r\n");
        let response = auth_http(addr, &request);
        auth_status(&response, expected);
        if expected == 204 {
            assert!(response.ends_with("\r\n\r\n"));
            assert!(response.contains("Access-Control-Allow-Methods: POST\r\n"));
            assert!(!response.contains("Allow-Credentials"));
        } else {
            assert!(!response.contains("Access-Control-"));
        }
    }
    for header in [
        "Origin: http://127.0.0.1:4174\r\n",
        "Origin: null\r\n",
        "Sec-Fetch-Mode: navigate\r\n",
        "Sec-Fetch-Dest: empty\r\n",
        "Cookie: synthetic=1\r\n",
        "X-Extra: synthetic\r\n",
        "Authorization: Bearer synthetic\r\n",
    ] {
        let response = auth_http(addr, &auth_frame(addr, "/v1/auth/challenge", &body, header));
        auth_status(&response, 400);
        assert!(!response.contains("Access-Control-"));
    }
    auth_status(&auth_http(addr, &format!("OPTIONS /v1/auth/challenge HTTP/1.1\r\nHost: {addr}\r\nAccess-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: content-type\r\n\r\n")), 400);
}

#[test]
fn auth_browser_cache_metadata_preserves_exact_origin_login() {
    use solana_signer::Signer;
    let f = process_fixture(true, false);
    let (_child, addr) = start_api_mode(&f, Some(AUTH_ORIGIN));
    let wallet = solana_keypair::Keypair::new();
    let browser = format!("Origin: {AUTH_ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\nReferer: {AUTH_ORIGIN}/\r\nCache-Control: no-cache\r\nPragma: no-cache\r\n");
    let body = serde_json::json!({"wallet":wallet.pubkey().to_string()}).to_string();
    let response = auth_http(
        addr,
        &auth_frame(addr, "/v1/auth/challenge", &body, &browser),
    );
    auth_status(&response, 200);
    assert!(response.contains(&format!("Access-Control-Allow-Origin: {AUTH_ORIGIN}\r\n")));
    assert!(!response.contains("Allow-Credentials"));
    let challenge = auth_json(&response);
    assert_eq!(challenge["origin"], AUTH_ORIGIN);
    let response = auth_http(
        addr,
        &auth_frame(
            addr,
            "/v1/auth/verify",
            &signed_proof(&challenge, &wallet),
            &browser,
        ),
    );
    auth_status(&response, 200);
    assert!(response.contains(&format!("Access-Control-Allow-Origin: {AUTH_ORIGIN}\r\n")));
    let grant = auth_json(&response);
    assert_eq!(grant["wallet"], wallet.pubkey().to_string());
    let headers = format!(
        "{browser}Authorization: Bearer {}\r\n",
        grant["token"].as_str().unwrap()
    );
    let response = auth_http(addr, &auth_frame(addr, "/v1/auth/logout", "{}", &headers));
    auth_status(&response, 200);
    assert_eq!(
        auth_json(&response),
        serde_json::json!({"schema_version":1,"logged_out":true})
    );
    assert!(response.contains(&format!("Access-Control-Allow-Origin: {AUTH_ORIGIN}\r\n")));
    assert!(!response.contains("Allow-Credentials"));
}

#[test]
fn auth_browser_cache_metadata_uses_the_finite_read_policy() {
    let f = process_fixture(true, false);
    let (_child, addr) = start_api_mode(&f, Some(AUTH_ORIGIN));
    let body = serde_json::json!({"wallet":market_client::ID.to_string()}).to_string();
    let browser = format!("Origin: {AUTH_ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n");
    for metadata in [
        "Cache-Control: no-cache\r\n",
        "Cache-Control: no-store\r\n",
        "Cache-Control: max-age=0\r\n",
        "Cache-Control: no-cache, no-store, max-age=0\r\n",
        "Pragma: no-cache\r\n",
    ] {
        let headers = format!("{browser}{metadata}");
        let response = auth_http(
            addr,
            &auth_frame(addr, "/v1/auth/challenge", &body, &headers),
        );
        auth_status(&response, 200);
        assert_eq!(auth_json(&response)["origin"], AUTH_ORIGIN);
        assert!(response.contains(&format!("Access-Control-Allow-Origin: {AUTH_ORIGIN}\r\n")));
        assert!(!response.contains("Allow-Credentials"));
    }
}

#[test]
fn auth_browser_cache_metadata_refuses_unsupported_foreign_and_headless_requests() {
    let f = process_fixture(true, false);
    let (_child, addr) = start_api_mode(&f, Some(AUTH_ORIGIN));
    let body = serde_json::json!({"wallet":market_client::ID.to_string()}).to_string();
    let browser = format!("Origin: {AUTH_ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\n");
    for metadata in [
        "Cache-Control: public\r\n",
        "Cache-Control: max-age=1\r\n",
        "Cache-Control: no-cache, public\r\n",
        "Cache-Control: no-cache,\r\n",
        "Cache-Control: \r\n",
        "Pragma: no-store\r\n",
        "Pragma: no-cache, no-cache\r\n",
    ] {
        let headers = format!("{browser}{metadata}");
        let response = auth_http(
            addr,
            &auth_frame(addr, "/v1/auth/challenge", &body, &headers),
        );
        auth_status(&response, 400);
        assert!(!response.contains("Access-Control-"));
    }
    let observed = "Cache-Control: no-cache\r\nPragma: no-cache\r\n";
    let foreign = browser.replace(AUTH_ORIGIN, "http://127.0.0.1:4174");
    for headers in [
        observed.to_string(),
        format!("Sec-Fetch-Mode: cors\r\n{observed}"),
        format!("{foreign}{observed}"),
        format!("Origin: {AUTH_ORIGIN}\r\n{observed}"),
        format!("{browser}{observed}Cookie: synthetic=1\r\n"),
    ] {
        let response = auth_http(
            addr,
            &auth_frame(addr, "/v1/auth/challenge", &body, &headers),
        );
        auth_status(&response, 400);
        assert!(!response.contains("Access-Control-"));
    }
    let request = format!("OPTIONS /v1/auth/challenge HTTP/1.1\r\nHost: {addr}\r\n{browser}Access-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: content-type,cache-control,pragma\r\n\r\n");
    let response = auth_http(addr, &request);
    auth_status(&response, 400);
    assert!(!response.contains("Access-Control-"));
}

#[test]
fn auth_closed_json_and_canonical_wallet_output_refusals_are_static() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use solana_signer::Signer;
    let f = process_fixture(true, false);
    let (_child, addr) = start_api_mode(&f, Some(AUTH_ORIGIN));
    let wallet = solana_keypair::Keypair::new();
    let key = wallet.pubkey().to_string();
    for body in [
        format!("{{\"wallet\":\"{key}\",\"wallet\":\"{key}\"}}"),
        format!("{{\"wallet\":\"{key}\",\"w\\u0061llet\":\"{key}\"}}"),
        format!("{{\"wallet\":\"{key}\",\"scope\":\"spend\"}}"),
        "{\"wallet\":null}".into(),
        "{\"wallet\":1}".into(),
        "{\"wallet\":\"not-base58\"}".into(),
        "{\"wallet\":\"1111\"}".into(),
        "[]".into(),
        "{}".into(),
        "{".into(),
    ] {
        let out = auth_http(addr, &auth_frame(addr, "/v1/auth/challenge", &body, ""));
        auth_status(&out, 400);
        assert_eq!(
            auth_json(&out),
            serde_json::json!({"error":"invalid_request"})
        );
    }
    let challenge = auth_challenge(addr, &key);
    let good: serde_json::Value = serde_json::from_str(&signed_proof(&challenge, &wallet)).unwrap();
    for (field, value, status) in [
        ("challenge_id", serde_json::json!("A".repeat(64)), 400),
        ("signature_type", serde_json::json!("secp256k1"), 400),
        ("signature", serde_json::json!("A".repeat(86) + "=="), 401),
        ("signature", serde_json::json!("A".repeat(85) + "B=="), 400),
        ("signature", serde_json::json!("A".repeat(86)), 400),
        ("signed_message", serde_json::json!("Zh=="), 400),
        ("signed_message", serde_json::json!("Zg==\n"), 400),
        (
            "signed_message",
            serde_json::json!(STANDARD.encode(vec![b'x'; 4097])),
            400,
        ),
        (
            "signed_message",
            serde_json::json!(STANDARD.encode(b"wrong actual returned message")),
            401,
        ),
        (
            "account",
            serde_json::json!(market_client::ID.to_string()),
            401,
        ),
    ] {
        let mut bad = good.clone();
        bad[field] = value;
        let out = auth_http(
            addr,
            &auth_frame(addr, "/v1/auth/verify", &bad.to_string(), ""),
        );
        auth_status(&out, status);
        assert_eq!(
            auth_json(&out),
            serde_json::json!({"error":if status==401 {"auth_refused"} else {"invalid_request"}})
        );
    }
    let duplicate = good
        .to_string()
        .replacen('{', &format!("{{\"account\":\"{key}\","), 1);
    auth_status(
        &auth_http(addr, &auth_frame(addr, "/v1/auth/verify", &duplicate, "")),
        400,
    );
    auth_status(
        &auth_http(
            addr,
            &auth_frame(addr, "/v1/auth/verify", &good.to_string(), ""),
        ),
        200,
    );
    for (body, header, status) in [
        ("{}", "", 401),
        ("{\"wallet\":\"synthetic\"}", "", 400),
        ("{}", "Authorization: Basic synthetic\r\n", 400),
        ("{}", "Authorization: Bearer synthetic\r\n", 401),
    ] {
        auth_status(
            &auth_http(addr, &auth_frame(addr, "/v1/auth/logout", body, header)),
            status,
        );
    }
}

#[test]
fn auth_exact_framing_bounds_and_route_controls() {
    let f = process_fixture(true, false);
    let (_child, addr) = start_api_mode(&f, Some(AUTH_ORIGIN));
    let body = serde_json::json!({"wallet":market_client::ID.to_string()}).to_string();
    let valid = auth_frame(addr, "/v1/auth/challenge", &body, "");
    for request in [
        valid.replace("POST ", "PO\0ST "),
        valid.replace("Content-Length: ", "Content-Length: 0"),
        valid.replace("Content-Length: ", "Content-Length: +"),
        valid.replace("application/json", "text/plain"),
        valid.replace("Content-Type: application/json\r\n", ""),
        valid.replace(&format!("Content-Length: {}\r\n", body.len()), ""),
        valid.replace("\r\n\r\n", "\r\nTransfer-Encoding: chunked\r\n\r\n"),
        valid.replace("\r\n\r\n", "\r\ncontent-length: 0\r\n\r\n"),
        valid.replace("\r\n\r\n", "\r\nHost: 127.0.0.1\r\n\r\n"),
        valid.replace("\r\n\r\n", "\r\nAccept: a\tb\r\n\r\n"),
        valid.replace("\r\n\r\n", "\r\nAccept: syntheticé\r\n\r\n"),
        format!("{valid}x"),
        format!("{valid}{valid}"),
        valid[..valid.len() - 1].into(),
        valid.replace(
            "/v1/auth/challenge HTTP",
            "/v1/auth/challenge?wallet=synthetic HTTP",
        ),
        valid.replace(
            "/v1/auth/challenge HTTP",
            "http://127.0.0.1/v1/auth/challenge HTTP",
        ),
    ] {
        auth_status(&auth_http(addr, &request), 400);
    }
    auth_status(&auth_http(addr, &valid.replace("POST ", "PUT ")), 405);
    auth_status(
        &auth_http(
            addr,
            &valid.replace("/v1/auth/challenge", "/v1/auth/unknown"),
        ),
        404,
    );
    let oversized = valid.replace(
        &format!("Content-Length: {}", body.len()),
        "Content-Length: 16385",
    );
    auth_status(&auth_http(addr, &oversized), 413);
    auth_status(
        &auth_http(
            addr,
            &auth_frame(addr, "/v1/auth/challenge", &"x".repeat(16385), ""),
        ),
        413,
    );
    auth_status(
        &auth_http(
            addr,
            &auth_frame(
                addr,
                "/v1/auth/challenge",
                &body,
                &format!("User-Agent: {}\r\n", "x".repeat(16384)),
            ),
        ),
        431,
    );
    // Header and body budgets are separate, not one request cap.
    let padded = format!("{body}{}", " ".repeat(15000));
    auth_status(
        &auth_http(
            addr,
            &auth_frame(
                addr,
                "/v1/auth/challenge",
                &padded,
                &format!("User-Agent: {}\r\n", "x".repeat(9000)),
            ),
        ),
        200,
    );
    // Surplus beyond a large exact body remains queued when the reader takes
    // only Content-Length bytes, so this exercises the bounded socket peek.
    let queued = format!(
        "{}GET /health HTTP/1.1\r\nHost: {addr}\r\n\r\n",
        auth_frame(addr, "/v1/auth/challenge", &padded, "")
    );
    auth_status(&auth_http(addr, &queued), 400);
    let f2 = process_fixture(true, false);
    let (_child2, addr2) = start_api(&f2);
    auth_status(
        &auth_http(addr2, &auth_frame(addr2, "/v1/auth/challenge", &body, "")),
        404,
    );
}

#[test]
fn auth_busy_quota_and_corrupt_state_fail_closed_without_writer_retention() {
    let f = process_fixture(true, false);
    let (_child, addr) = start_api_mode(&f, Some(AUTH_ORIGIN));
    let body = serde_json::json!({"wallet":market_client::ID.to_string()}).to_string();
    let request = auth_frame(addr, "/v1/auth/challenge", &body, "");
    let store = flashpoint_keeper::store::Store::open(&f.db).unwrap();
    let before = std::time::Instant::now();
    let out = auth_http(addr, &request);
    auth_status(&out, 503);
    assert_eq!(
        auth_json(&out),
        serde_json::json!({"error":"auth_unavailable"})
    );
    assert!(before.elapsed() < std::time::Duration::from_secs(1));
    drop(store);
    for _ in 0..256 {
        auth_status(&auth_http(addr, &request), 200);
    }
    auth_status(&auth_http(addr, &request), 503);
    assert!(flashpoint_keeper::store::Store::open(&f.db).is_ok());
    let conn = rusqlite::Connection::open(&f.db).unwrap();
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key='auth.v1'",
        [b"{bad-state".as_slice()],
    )
    .unwrap();
    drop(conn);
    let out = auth_http(addr, &request);
    auth_status(&out, 503);
    assert_eq!(
        auth_json(&out),
        serde_json::json!({"error":"auth_unavailable"})
    );
    auth_status(
        &auth_http(
            addr,
            &format!("GET /health HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
        ),
        200,
    );
}

#[test]
fn auth_total_body_deadline_and_aborted_clients_do_not_kill_production_service() {
    let f = process_fixture(true, false);
    let (mut child, addr) = start_api_mode(&f, Some(AUTH_ORIGIN));
    for request in [
        "bad\r\n\r\n",
        "GET /health HTTP/1.1\r\n",
        "POST /v1/auth/challenge HTTP/1.1\r\n\r\n",
    ] {
        let _ = auth_http(addr, request);
        assert!(child.0.try_wait().unwrap().is_none());
    }
    let mut client = TcpStream::connect(addr).unwrap();
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(1)))
        .unwrap();
    let started = std::time::Instant::now();
    client.write_all(format!("POST /v1/auth/challenge HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{{").as_bytes()).unwrap();
    // Multiple body fragments must not renew the one total two-second deadline.
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(550));
        client.write_all(b" ").unwrap();
    }
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    auth_status(&response, 400);
    assert!(started.elapsed() < std::time::Duration::from_millis(2700));
    assert!(child.0.try_wait().unwrap().is_none());
    let aborted = TcpStream::connect(addr).unwrap();
    drop(aborted);
    auth_status(
        &auth_http(
            addr,
            &format!("GET /health HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
        ),
        200,
    );
}

#[test]
fn auth_borrowed_store_uses_one_writer_and_refuses_foreign_binding() {
    use solana_signer::Signer;
    let f = process_fixture(true, false);
    let mut store = flashpoint_keeper::store::Store::open(&f.db).unwrap();
    let mut api =
        LocalApi::bind_wallet_auth_with_store("127.0.0.1:0", cache(), AUTH_ORIGIN, &store).unwrap();
    let addr = api.local_addr().unwrap();
    assert!(!api.serve_ready_with_store(&mut store).unwrap());
    let wallet = solana_keypair::Keypair::new();
    let body = serde_json::json!({"wallet":wallet.pubkey().to_string()}).to_string();
    let request = auth_frame(addr, "/v1/auth/challenge", &body, "");
    let no_store = String::from_utf8(api.response(request.as_bytes())).unwrap();
    auth_status(&no_store, 503);
    let response =
        String::from_utf8(api.response_with_store(request.as_bytes(), &mut store)).unwrap();
    auth_status(&response, 200);
    let proof = signed_proof(&auth_json(&response), &wallet);
    let verify = auth_frame(addr, "/v1/auth/verify", &proof, "");
    let response =
        String::from_utf8(api.response_with_store(verify.as_bytes(), &mut store)).unwrap();
    auth_status(&response, 200);
    let grant = auth_json(&response);
    let authorization = format!(
        "Authorization: Bearer {}\r\n",
        grant["token"].as_str().unwrap()
    );
    let logout = auth_frame(addr, "/v1/auth/logout", "{}", &authorization);
    let response =
        String::from_utf8(api.response_with_store(logout.as_bytes(), &mut store)).unwrap();
    auth_status(&response, 200);
    let foreign = process_fixture(true, false);
    // Use an independently fresh Store with an explicit foreign chain binding.
    let other_db = foreign.dir.join("foreign.sqlite");
    let mut foreign_store = flashpoint_keeper::store::Store::open(other_db).unwrap();
    foreign_store
        .bind_chain([99; 32], market_client::ID.to_bytes())
        .unwrap();
    let response =
        String::from_utf8(api.response_with_store(request.as_bytes(), &mut foreign_store)).unwrap();
    auth_status(&response, 503);
    api.replace_cache(cache());
    let read = format!("GET /health HTTP/1.1\r\nHost: {addr}\r\n\r\n");
    auth_status(
        &String::from_utf8(api.response_with_store(read.as_bytes(), &mut store)).unwrap(),
        200,
    );
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let client = std::thread::spawn(move || {
        let mut client = TcpStream::connect(addr).unwrap();
        client.write_all(request.as_bytes()).unwrap();
        ready_tx.send(std::time::Instant::now()).unwrap();
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(3)))
            .unwrap();
        let mut out = String::new();
        client.read_to_string(&mut out).unwrap();
        out
    });
    let ready_started_at = ready_rx.recv().unwrap();
    // A completed client write does not guarantee accept readiness.
    let mut ready = api.serve_ready_with_store(&mut store).unwrap();
    if !ready {
        eprintln!("first ready poll returned false after client write");
    }
    while !ready && ready_started_at.elapsed() < std::time::Duration::from_secs(3) {
        std::thread::yield_now();
        ready = api.serve_ready_with_store(&mut store).unwrap();
    }
    assert!(
        ready,
        "client request was not ready within the existing 3s timeout"
    );
    auth_status(&client.join().unwrap(), 200);
}

#[test]
fn auth_constructor_validates_public_policy_before_opening_path() {
    let f = process_fixture(true, false);
    let missing = f.dir.join("must-not-be-created.sqlite");
    for (address, origin) in [
        ("0.0.0.0:0", AUTH_ORIGIN),
        ("127.0.0.1:0", "http://127.0.0.1:4173/"),
        ("localhost:80", AUTH_ORIGIN),
    ] {
        assert!(LocalApi::bind_wallet_auth(address, cache(), origin, &missing).is_err());
        assert!(!missing.exists());
    }
    let api = LocalApi::bind_wallet_auth("127.0.0.1:0", cache(), AUTH_ORIGIN, &f.db).unwrap();
    assert!(flashpoint_keeper::store::Store::open(&f.db).is_ok());
    let request = auth_frame(
        api.local_addr().unwrap(),
        "/v1/auth/challenge",
        &serde_json::json!({"wallet":market_client::ID.to_string()}).to_string(),
        "",
    );
    auth_status(
        &String::from_utf8(api.response(request.as_bytes())).unwrap(),
        200,
    );
}
