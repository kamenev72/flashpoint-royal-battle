//! Real Store subprocess durability with synthetic public receipts. This target
//! proves SQL recovery, not validator, CLI ingestion, origin or SPL acceptance.
use anchor_lang::{AnchorSerialize, Discriminator};
use flashpoint_keeper::auth::ServerAuthPolicy;
use flashpoint_keeper::indexer::store::{
    ExternalBlockChunk, ExternalBootstrapLocator, ExternalFrontierPhase, ExternalOriginDeclaration,
    ExternalOriginFrontier, IndexBatch, IndexBinding, IndexJob, IndexSnapshot, ReceiptInput,
};
use flashpoint_keeper::indexer::ReceiptContext;
use flashpoint_keeper::rpc::Commitment;
use flashpoint_keeper::social::profile::{Profile, ProfileConsent};
use flashpoint_keeper::store::{
    digest_bytes, ApplyEffects, IntentDraft, NormalizedRevision, RevisionKey, Store, TransportState,
};
use market_client::events::{MarketEnvelope, Paused};
use rusqlite::{params, Connection, ErrorCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const WALLET: [u8; 32] = [31; 32];
const INTENT: [u8; 32] = [33; 32];
const CHILD_LIMIT: Duration = Duration::from_secs(20);
static NEXT: AtomicU64 = AtomicU64::new(0);
type Rows = Vec<(String, Vec<u8>)>;

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "fp004-restart-{}-{}",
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

fn binding() -> IndexBinding {
    IndexBinding {
        genesis: [8; 32],
        program: market_client::ID.to_bytes(),
        abi_digest: [4; 32],
        manifest_digest: [5; 32],
    }
}

fn event_wire(seq: u8) -> Vec<u8> {
    let mut wire = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
    wire.extend(Paused::DISCRIMINATOR);
    Paused {
        envelope: MarketEnvelope {
            schema_version: 1,
            market: [7; 32].into(),
            event_seq: u64::from(seq),
            slot: 41 + u64::from(seq),
            unix_ts: 123,
        },
    }
    .serialize(&mut wire)
    .unwrap();
    wire
}

fn receipt(seq: u8) -> ReceiptInput {
    let program = market_client::ID.to_bytes();
    let authority = anchor_lang::prelude::Pubkey::find_program_address(
        &[b"__event_authority"],
        &market_client::ID,
    )
    .0
    .to_bytes();
    let enc = |bytes: &[u8]| bs58::encode(bytes).into_string();
    let slot = 41 + u64::from(seq);
    ReceiptInput {
        context: ReceiptContext {
            genesis: [8; 32],
            program,
            signature: [seq; 64],
            slot,
            block_hash: Some([9; 32]),
            context_slot: Some(slot + 1),
            commitment: Commitment::Finalized,
        },
        block_ordinal: u32::from(seq),
        raw: json!({
            "version":"legacy", "slot":slot, "blockTime":123,
            "transaction":{
                "signatures":[enc(&[seq;64])],
                "message":{
                    "header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":2},
                    "accountKeys":[enc(&[3;32]),enc(&program),enc(&authority)],
                    "recentBlockhash":enc(&[4;32]),
                    "instructions":[{"programIdIndex":1,"accounts":[2],"data":""}]
                }
            },
            "meta":{"err":null,"innerInstructions":[{"index":0,"instructions":[
                {"programIdIndex":1,"accounts":[2],"data":enc(&event_wire(seq)),"stackHeight":2}
            ]}]}
        }),
    }
}

fn prefix(count: u8) -> IndexBatch {
    let watermark = 41 + u64::from(count);
    IndexBatch {
        // The second page deliberately overlaps the already committed receipt.
        receipts: (1..=count).map(receipt).collect(),
        cursor: format!("public-cursor:{watermark}:tail").into_bytes(),
        watermark,
        coverage: serde_json::to_vec(&json!({
            "complete":false, "origin_admitted":false, "as_of":watermark.to_string()
        }))
        .unwrap(),
        jobs: vec![IndexJob {
            id: [count; 32],
            slot: watermark,
            finalized: true,
            resolved: true,
            payload: vec![count],
        }],
        ..Default::default()
    }
}

fn rows(conn: &Connection, table: &str) -> Rows {
    assert!(matches!(table, "meta" | "index_state"));
    conn.prepare(&format!("SELECT key,value FROM {table} ORDER BY key"))
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Evidence {
    snapshot: IndexSnapshot,
    rows: Rows,
    digest: [u8; 32],
}
fn evidence(store: &Store, db: &Path) -> Evidence {
    let rows = rows(&Connection::open(db).unwrap(), "index_state");
    let digest = digest_bytes(&serde_json::to_vec(&rows).unwrap());
    Evidence {
        snapshot: store.index_snapshot().unwrap(),
        rows,
        digest,
    }
}

fn seed(db: &Path) -> (Evidence, Rows) {
    let mut store = Store::open(db).unwrap();
    let normalized = vec![11, 12];
    store
        .apply_event(
            &NormalizedRevision {
                key: RevisionKey {
                    source: 1,
                    fixture: 77,
                    seq: 1,
                },
                action_id: 99,
                codec_version: 1,
                digest: digest_bytes(&normalized),
                normalized,
            },
            |_| {
                Ok(ApplyEffects {
                    projection: vec![21, 22],
                    intents: vec![IntentDraft {
                        id: INTENT,
                        command: vec![34, 35],
                        causal_digest: [36; 32],
                    }],
                    quarantine: vec![],
                })
            },
        )
        .unwrap();
    store.migrate_index(&binding()).unwrap();
    store.commit_index_batch(&binding(), &prefix(1)).unwrap();
    let policy = ServerAuthPolicy::from_store("http://127.0.0.1:3000", &store).unwrap();
    store
        .auth_challenge(&policy, WALLET.into(), 1_800_000_000)
        .unwrap();
    store.migrate_social().unwrap();
    store.create_social_profile(WALLET).unwrap();
    store
        .update_social_profile(WALLET, 0, Some("Crash survivor"))
        .unwrap();
    let meta = rows(&Connection::open(db).unwrap(), "meta");
    let auth: serde_json::Value =
        serde_json::from_slice(&meta.iter().find(|(key, _)| key == "auth.v1").unwrap().1).unwrap();
    assert_eq!(auth["challenges"].as_array().unwrap().len(), 1);
    (evidence(&store, db), meta)
}

fn assert_unrelated(store: &Store, db: &Path, meta: &Rows) {
    assert_eq!(&rows(&Connection::open(db).unwrap(), "meta"), meta);
    let feed = store.projection(1, 77).unwrap().unwrap();
    assert_eq!(feed.cursor.seq, 1);
    assert_eq!(feed.bytes, vec![21, 22]);
    assert_eq!(feed.digest, digest_bytes(&[21, 22]));
    let intent = store.intent(INTENT).unwrap().unwrap();
    assert_eq!(intent.command, vec![34, 35]);
    assert_eq!(intent.causal_digest, [36; 32]);
    assert_eq!(intent.transport, TransportState::Planned);
    assert!(!intent.attempted);
    assert_eq!(store.eligible_intents().unwrap().len(), 1);
    assert_eq!(
        store.social_profile(WALLET).unwrap(),
        Some(Profile {
            wallet: WALLET,
            display_name: Some("Crash survivor".into()),
            version: 1,
            consent: ProfileConsent::default(),
            x_link: None,
        })
    );
}

fn assert_prefix(snapshot: &IndexSnapshot, count: u8) {
    let watermark = 41 + u64::from(count);
    assert_eq!(snapshot.binding, Some(binding()));
    assert_eq!(snapshot.watermark, watermark);
    assert_eq!(
        snapshot.cursor,
        format!("public-cursor:{watermark}:tail").into_bytes()
    );
    assert_eq!(snapshot.coverage, prefix(count).coverage);
    assert_eq!(snapshot.canonical_count, u64::from(count));
    assert_eq!(snapshot.canonical_receipts.len(), usize::from(count));
    assert_eq!(snapshot.events.len(), usize::from(count));
    assert_eq!(snapshot.pending_count, 0);
    assert!(snapshot.pending_receipts.is_empty());
    assert!(snapshot.retractions.is_empty());
    assert_eq!(snapshot.streams.len(), 1);
    assert_eq!(
        snapshot.streams.values().copied().collect::<Vec<_>>(),
        vec![u64::from(count)]
    );
    for (offset, event) in snapshot.events.iter().enumerate() {
        let seq = offset as u8 + 1;
        assert_eq!(event.seq, u64::from(seq));
        assert_eq!(event.slot, 41 + u64::from(seq));
        assert_eq!(event.wire, event_wire(seq));
        assert_eq!(event.digest, digest_bytes(&event_wire(seq)));
        let retained = &snapshot.canonical_receipts[offset].context;
        assert_eq!(retained.signature, vec![seq; 64]);
        assert_eq!(retained.raw, receipt(seq).raw);
        assert_eq!(
            retained.raw_digest,
            digest_bytes(&serde_json::to_vec(&receipt(seq).raw).unwrap())
        );
    }
    assert_eq!(snapshot.jobs.len(), usize::from(count));
    assert!(snapshot
        .jobs
        .iter()
        .all(|job| job.finalized && job.resolved));
}

fn marker(dir: &Path, name: &str, bytes: &[u8]) {
    let temporary = dir.join(format!("{name}.tmp"));
    fs::write(&temporary, bytes).unwrap();
    fs::rename(temporary, dir.join(name)).unwrap();
}

struct Sacrificial {
    child: Child,
    stderr: PathBuf,
    reaped: bool,
}
impl Sacrificial {
    fn spawn(scratch: &Scratch, phase: &str) -> Self {
        let stderr = scratch.0.join("child.stderr");
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "crash_child", "--ignored", "--nocapture"])
            .env("FP004_RESTART_TEST_DIR", &scratch.0)
            .env("FP004_RESTART_TEST_PHASE", phase)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(File::create(&stderr).unwrap()))
            .spawn()
            .unwrap();
        Self {
            child,
            stderr,
            reaped: false,
        }
    }
    fn wait_for(&mut self, label: &str, mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready() {
            if let Some(status) = self.child.try_wait().unwrap() {
                self.reaped = true;
                panic!(
                    "child exited before {label}: {status}; {}",
                    fs::read_to_string(&self.stderr).unwrap()
                );
            }
            assert!(Instant::now() < deadline, "child timeout at {label}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn hard_kill(&mut self) {
        self.child.kill().unwrap();
        let status = self.child.wait().unwrap();
        self.reaped = true;
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(status.signal(), Some(9));
        }
        assert!(!status.success());
    }
}
impl Drop for Sacrificial {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[test]
#[ignore = "sacrificial subprocess selected only by the parent durability test"]
fn crash_child() {
    let dir = PathBuf::from(std::env::var_os("FP004_RESTART_TEST_DIR").unwrap());
    let phase = std::env::var("FP004_RESTART_TEST_PHASE").unwrap();
    // Even a killed parent cannot leave the SQL barrier running indefinitely.
    std::thread::spawn(|| {
        std::thread::sleep(CHILD_LIMIT);
        std::process::exit(124);
    });
    let db = dir.join("keeper.sqlite");
    if phase.starts_with("runner-") {
        use flashpoint_keeper::indexer::run::{read_manifest, Runner};
        use flashpoint_keeper::rpc::{LoopbackRpc, RpcLimits};
        let manifest = read_manifest(&dir.join("public.origin.json")).unwrap();
        let url = fs::read_to_string(dir.join("public.loopback-url")).unwrap();
        let mut runner = Runner::open_external_observation(
            LoopbackRpc::new(&url, RpcLimits::default()).unwrap(),
            &db,
            manifest,
        )
        .unwrap();
        for _ in 0..12 {
            if runner.tick().unwrap()["external_preparation"]["restoring"] == false {
                break;
            }
        }
        marker(&dir, "ready", b"Runner proof reconstructed, writer held");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !dir.join("go").exists() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let report = runner.tick().unwrap();
        assert_eq!(phase, "runner-after", "uncommitted Runner barrier returned");
        assert_eq!(report["canonical_receipts"], 4);
        let committed = rows(&Connection::open(&db).unwrap(), "index_state");
        marker(&dir, "committed", &serde_json::to_vec(&committed).unwrap());
        loop {
            std::hint::black_box(&runner);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let mut store = Store::open(&db).unwrap();
    marker(&dir, "ready", b"Store writer lease held");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dir.join("go").exists() {
        assert!(Instant::now() < deadline, "parent did not release child");
        std::thread::sleep(Duration::from_millis(5));
    }
    if phase.starts_with("frontier-") {
        let binding = store.index_snapshot().unwrap().binding.unwrap();
        let frontier = store.external_origin_frontier(&binding).unwrap().unwrap();
        let update = frontier
            .observe_blocks(&[ExternalBlockChunk {
                slot: 12,
                block_hash: [21; 32],
                parent_slot: 7,
                previous_block_hash: [31; 32],
                raw_digest: [22; 32],
                transaction_count: 101,
                first_ordinal: 0,
                next_ordinal: 100,
                relevant_receipts: 0,
            }])
            .unwrap();
        let snapshot = store.index_snapshot().unwrap();
        store
            .commit_index_batch(
                &binding,
                &IndexBatch {
                    cursor: snapshot.cursor,
                    watermark: snapshot.watermark,
                    coverage: snapshot.coverage,
                    census: snapshot.census,
                    vaults: snapshot.vaults,
                    external_frontier: Some(update),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            phase, "frontier-after",
            "precommit frontier barrier returned unexpectedly"
        );
        marker(
            &dir,
            "committed",
            &serde_json::to_vec(&evidence(&store, &db)).unwrap(),
        );
        loop {
            std::hint::black_box(&store);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    store.commit_index_batch(&binding(), &prefix(2)).unwrap();
    assert_eq!(
        phase, "after",
        "precommit SQL barrier returned unexpectedly"
    );
    marker(
        &dir,
        "committed",
        &serde_json::to_vec(&evidence(&store, &db)).unwrap(),
    );
    loop {
        // Keep the actual Store and its permanent writer lease until SIGKILL.
        std::hint::black_box(&store);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn seed_external_frontier(db: &Path) -> (Evidence, IndexBinding) {
    use flashpoint_keeper::indexer::origin_artifact::verify_external_genesis;
    let mut cfg = solana_genesis_config::GenesisConfig::default();
    cfg.creation_time = 1_700_000_000;
    cfg.ticks_per_slot = 1;
    cfg.poh_config.hashes_per_tick = None;
    let raw = bincode::serialize(&cfg).unwrap();
    let mut proof = verify_external_genesis(
        &raw,
        digest_bytes(&raw),
        cfg.hash().to_bytes(),
        market_client::ID.to_bytes(),
    )
    .unwrap();
    let binding = IndexBinding {
        genesis: proof.genesis(),
        ..binding()
    };
    let declaration = ExternalOriginDeclaration {
        source_digest: [11; 32],
        runtime_digest: [12; 32],
        elf_digest: [13; 32],
        bootstrap_locators: vec![ExternalBootstrapLocator::new(
            [14; 64], 3, [15; 32], 1, 2, None,
        )],
        pinned_slot: 12,
        pinned_block_hash: [21; 32],
        census_digest: [22; 32],
    };
    let mut store = Store::open(db).unwrap();
    store.migrate_index(&binding).unwrap();
    let prefix = store.index_snapshot().unwrap();
    let start = ExternalOriginFrontier::start(&binding, declaration, &proof, &prefix).unwrap();
    store
        .commit_index_batch(
            &binding,
            &IndexBatch {
                external_frontier: Some(start),
                ..Default::default()
            },
        )
        .unwrap();
    let frontier = store.external_origin_frontier(&binding).unwrap().unwrap();
    let hashing = frontier.advance_genesis(&mut proof).unwrap();
    store
        .commit_index_batch(
            &binding,
            &IndexBatch {
                external_frontier: Some(hashing),
                ..Default::default()
            },
        )
        .unwrap();
    (evidence(&store, db), binding)
}

#[test]
fn crash_before_after_origin_commit_is_atomic_and_resumes_exact_block_ordinal() {
    for phase in ["frontier-before", "frontier-after"] {
        let scratch = Scratch::new();
        let db = scratch.db();
        let (previous, binding) = seed_external_frontier(&db);
        let mut child = Sacrificial::spawn(&scratch, phase);
        child.wait_for("opened Store", || scratch.0.join("ready").exists());
        assert!(Store::open(&db).is_err());
        let conn = Connection::open(&db).unwrap();
        conn.busy_timeout(Duration::ZERO).unwrap();
        if phase == "frontier-before" {
            conn.execute_batch(
                "CREATE TRIGGER frontier_crash_barrier AFTER UPDATE OF value ON index_state
                WHEN NEW.key='external_origin_frontier' BEGIN
                  SELECT count(*) FROM (WITH RECURSIVE barrier(n) AS
                    (SELECT 1 UNION ALL SELECT n+1 FROM barrier) SELECT n FROM barrier);
                END;",
            )
            .unwrap();
            conn.execute_batch("BEGIN").unwrap();
            let _: Vec<u8> = conn
                .query_row(
                    "SELECT value FROM index_state WHERE key='snapshot'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
        }
        marker(&scratch.0, "go", b"persist unfinished external block");
        let expected = if phase == "frontier-before" {
            child.wait_for("uncommitted frontier rollback journal", || {
                fs::metadata(scratch.0.join("keeper.sqlite-journal")).is_ok_and(|m| m.len() > 512)
            });
            assert_eq!(rows(&conn, "index_state"), previous.rows);
            previous
        } else {
            child.wait_for("committed frontier", || {
                scratch.0.join("committed").exists()
            });
            serde_json::from_slice::<Evidence>(&fs::read(scratch.0.join("committed")).unwrap())
                .unwrap()
        };
        child.hard_kill();
        if phase == "frontier-before" {
            conn.execute_batch("ROLLBACK; DROP TRIGGER frontier_crash_barrier")
                .unwrap();
        }
        drop(conn);
        let mut store = Store::open(&db).unwrap();
        assert_eq!(evidence(&store, &db), expected);
        let frontier = store.external_origin_frontier(&binding).unwrap().unwrap();
        assert_eq!(frontier.phase(), ExternalFrontierPhase::WalkBlocks);
        if phase == "frontier-after" {
            assert_eq!(frontier.partial_block().unwrap().next_ordinal(), 100);
            let digest = frontier.digest();
            store.rebuild_index(&binding).unwrap();
            assert_eq!(
                store
                    .external_origin_frontier(&binding)
                    .unwrap()
                    .unwrap()
                    .digest(),
                digest
            );
        } else {
            assert!(frontier.partial_block().is_none());
        }
        assert_eq!(store.index_snapshot().unwrap().watermark, 0);
        assert!(!store
            .index_accounting()
            .unwrap()
            .availability
            .is_available());
    }
}

#[test]
fn restart_before_after_commit_preserves_prefix() {
    for phase in ["before", "after"] {
        let scratch = Scratch::new();
        let db = scratch.db();
        let (previous, meta) = seed(&db);
        assert_prefix(&previous.snapshot, 1);
        let mut child = Sacrificial::spawn(&scratch, phase);
        child.wait_for("opened Store", || scratch.0.join("ready").exists());
        assert!(
            Store::open(&db).is_err(),
            "live child must own writer lease"
        );
        let conn = Connection::open(&db).unwrap();
        conn.busy_timeout(Duration::ZERO).unwrap();
        if phase == "before" {
            // This fixture-only trigger is installed after Store::open. The
            // receipts UPDATE journals a real Store write before entering an
            // endless, streaming SQL read. No production fault hook is added.
            conn.execute_batch(
                "CREATE TRIGGER restart_fixture_barrier AFTER UPDATE OF value ON index_state
                 WHEN NEW.key='receipts' BEGIN
                   SELECT count(*) FROM (
                     WITH RECURSIVE barrier(n) AS
                       (SELECT 1 UNION ALL SELECT n+1 FROM barrier)
                     SELECT n FROM barrier
                   );
                 END;",
            )
            .unwrap();
            assert!(!scratch.0.join("keeper.sqlite-journal").exists());
            // An independent reader also fences COMMIT, even if the barrier
            // unexpectedly ends. It does not write a second Store namespace.
            conn.execute_batch("BEGIN").unwrap();
            let _: Vec<u8> = conn
                .query_row(
                    "SELECT value FROM index_state WHERE key='snapshot'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
        }
        marker(&scratch.0, "go", b"commit the overlapping next page");
        let expected = if phase == "before" {
            child.wait_for("uncommitted rollback journal", || {
                fs::metadata(scratch.0.join("keeper.sqlite-journal"))
                    .is_ok_and(|metadata| metadata.len() > 512)
            });
            let probe = Connection::open(&db).unwrap();
            probe.busy_timeout(Duration::ZERO).unwrap();
            let error = probe.execute_batch("BEGIN IMMEDIATE").unwrap_err();
            assert_eq!(error.sqlite_error_code(), Some(ErrorCode::DatabaseBusy));
            assert_eq!(rows(&conn, "index_state"), previous.rows);
            previous
        } else {
            child.wait_for("completed atomic Store commit", || {
                scratch.0.join("committed").exists()
            });
            let committed: Evidence =
                serde_json::from_slice(&fs::read(scratch.0.join("committed")).unwrap()).unwrap();
            assert_prefix(&committed.snapshot, 2);
            committed
        };
        child.hard_kill();
        if phase == "before" {
            conn.execute_batch("ROLLBACK; DROP TRIGGER restart_fixture_barrier")
                .unwrap();
        }
        drop(conn);
        assert!(scratch.0.join("keeper.sqlite.writer-lock").exists());
        let mut store = Store::open(&db).unwrap();
        assert_eq!(
            evidence(&store, &db),
            expected,
            "{phase} kill changed committed prefix or digest"
        );
        assert_unrelated(&store, &db, &meta);
        // Recover by re-reading the overlapping page, then replay it again.
        store.commit_index_batch(&binding(), &prefix(2)).unwrap();
        assert_prefix(&store.index_snapshot().unwrap(), 2);
        let recovered = evidence(&store, &db);
        store.commit_index_batch(&binding(), &prefix(2)).unwrap();
        assert_eq!(
            evidence(&store, &db),
            recovered,
            "overlap replay duplicated state"
        );
        store.rebuild_index(&binding()).unwrap();
        assert_eq!(evidence(&store, &db), recovered);
        assert_unrelated(&store, &db, &meta);
    }
}

#[test]
fn reopen_refuses_changed_chain_binding() {
    let scratch = Scratch::new();
    let db = scratch.db();
    let (before, meta) = seed(&db);
    let mut store = Store::open(&db).unwrap();
    let mut changed = binding();
    changed.genesis = [88; 32];
    assert!(store.migrate_index(&changed).is_err());
    assert_eq!(evidence(&store, &db), before);
    assert_unrelated(&store, &db, &meta);
    drop(store);
    let conn = Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key='chain_genesis'",
        params![vec![88u8; 32]],
    )
    .unwrap();
    let corrupted = rows(&conn, "meta");
    assert!(
        Store::open(&db).is_err(),
        "changed chain digest must refuse reopen"
    );
    assert_eq!(
        rows(&conn, "meta"),
        corrupted,
        "refusal must not repair chain identity"
    );
    assert_eq!(rows(&conn, "index_state"), before.rows);
}

#[test]
fn reopen_refuses_schema_drift_without_repair() {
    let scratch = Scratch::new();
    let db = scratch.db();
    let (before, meta) = seed(&db);
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch("CREATE TABLE unknown_schema_shape(value BLOB NOT NULL)")
        .unwrap();
    assert!(
        Store::open(&db).is_err(),
        "unrecognized schema must refuse reopen"
    );
    assert_eq!(rows(&conn, "index_state"), before.rows);
    assert_eq!(rows(&conn, "meta"), meta);
    let retained: u32 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name='unknown_schema_shape'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(retained, 1, "refusal must not delete unknown schema");
}

mod common {
    pub mod external_origin;
}
use common::external_origin::ExternalRpcCorpus;

#[test]
fn actual_external_runner_restart_recreates_hash_walk_and_awaiting_handles() {
    for saved_ticks in [1, 2, 3, 8] {
        let corpus = ExternalRpcCorpus::with_hashes(Some(40_000));
        let mut runner = corpus.open_runner();
        for _ in 0..saved_ticks {
            runner.tick().unwrap();
        }
        drop(runner);
        let store = Store::open(&corpus.db()).unwrap();
        let before = store.index_snapshot().unwrap();
        let frontier = store
            .external_origin_frontier(&corpus.fixture.binding)
            .unwrap()
            .unwrap();
        if saved_ticks == 2 {
            assert_eq!(frontier.slot_zero_cursor().hash_steps_done(), 100_000);
        }
        drop(store);
        let mut runner = corpus.open_runner();
        let mut report = json!(null);
        for _ in 0..22 {
            report = runner.tick().unwrap();
        }
        assert_eq!(
            report["external_preparation"]["disposition"], "model_candidate",
            "{saved_ticks}: {report}"
        );
        assert_eq!(report["external_preparation"]["phase"], "awaiting_proof");
        drop(runner);
        let store = Store::open(&corpus.db()).unwrap();
        let after = store.index_snapshot().unwrap();
        assert_eq!(after.canonical_count, 5);
        assert_eq!(
            (
                after.cursor,
                after.watermark,
                after.coverage,
                after.census,
                after.vaults
            ),
            (
                before.cursor,
                before.watermark,
                before.coverage,
                before.census,
                before.vaults
            )
        );
    }
}

#[test]
fn actual_external_runner_partial_block_restart_does_not_repeat_sql_receipts() {
    let corpus = ExternalRpcCorpus::new();
    corpus.inflate_block(11, 101);
    let mut runner = corpus.open_runner();
    for _ in 0..5 {
        runner.tick().unwrap();
    }
    drop(runner);
    let store = Store::open(&corpus.db()).unwrap();
    let before = store.index_snapshot().unwrap();
    let frontier = store
        .external_origin_frontier(&corpus.fixture.binding)
        .unwrap()
        .unwrap();
    assert_eq!(frontier.partial_block().unwrap().next_ordinal(), 100);
    assert_eq!(before.canonical_count, 4);
    let durable = frontier.digest();
    drop(store);
    let mut runner = corpus.open_runner();
    // Bounded reconstruction must crossmatch all four retained observations;
    // until exact durable digest match, none may be reinserted or advanced.
    for _ in 0..5 {
        runner.tick().unwrap();
    }
    drop(runner);
    let store = Store::open(&corpus.db()).unwrap();
    assert_eq!(store.index_snapshot().unwrap(), before);
    assert_eq!(
        store
            .external_origin_frontier(&corpus.fixture.binding)
            .unwrap()
            .unwrap()
            .digest(),
        durable
    );
    drop(store);
    let mut runner = corpus.open_runner();
    let mut report = json!(null);
    for _ in 0..18 {
        report = runner.tick().unwrap();
    }
    assert_eq!(
        report["external_preparation"]["disposition"],
        "model_candidate"
    );
    assert_eq!(report["canonical_receipts"], 5);
    assert_eq!(report["external_preparation"]["transactions"], "106");
    assert_eq!(report["as_of"], "0");
}

#[test]
fn actual_external_runner_kill_before_after_commit_replays_durable_frontier() {
    for phase in ["runner-before", "runner-after"] {
        let corpus = ExternalRpcCorpus::new();
        let scratch = Scratch::new();
        let db = scratch.db();
        corpus.write_manifest(&scratch.0.join("public.origin.json"));
        fs::write(scratch.0.join("public.loopback-url"), &corpus.url).unwrap();
        let mut runner = flashpoint_keeper::indexer::run::Runner::open_external_observation(
            flashpoint_keeper::rpc::LoopbackRpc::new(
                &corpus.url,
                flashpoint_keeper::rpc::RpcLimits::default(),
            )
            .unwrap(),
            &db,
            corpus.fixture.manifest.clone(),
        )
        .unwrap();
        for _ in 0..4 {
            runner.tick().unwrap();
        }
        drop(runner);
        let store = Store::open(&db).unwrap();
        let previous = evidence(&store, &db);
        drop(store);
        let mut child = Sacrificial::spawn(&scratch, phase);
        child.wait_for("reconstructed Runner handles", || {
            scratch.0.join("ready").exists()
        });
        let conn = Connection::open(&db).unwrap();
        conn.busy_timeout(Duration::ZERO).unwrap();
        if phase == "runner-before" {
            conn.execute_batch("CREATE TRIGGER runner_crash_barrier AFTER UPDATE OF value ON index_state
                WHEN NEW.key='external_origin_frontier' BEGIN
                SELECT count(*) FROM (WITH RECURSIVE barrier(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM barrier) SELECT n FROM barrier); END;").unwrap();
            conn.execute_batch("BEGIN").unwrap();
            let _: Vec<u8> = conn
                .query_row(
                    "SELECT value FROM index_state WHERE key='snapshot'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
        }
        marker(&scratch.0, "go", b"persist next actual Runner block");
        let expected = if phase == "runner-before" {
            child.wait_for("Runner uncommitted journal", || {
                fs::metadata(scratch.0.join("keeper.sqlite-journal")).is_ok_and(|m| m.len() > 512)
            });
            assert_eq!(rows(&conn, "index_state"), previous.rows);
            previous.rows.clone()
        } else {
            child.wait_for("Runner atomic commit", || {
                scratch.0.join("committed").exists()
            });
            serde_json::from_slice::<Rows>(&fs::read(scratch.0.join("committed")).unwrap()).unwrap()
        };
        child.hard_kill();
        if phase == "runner-before" {
            conn.execute_batch("ROLLBACK; DROP TRIGGER runner_crash_barrier")
                .unwrap();
        }
        drop(conn);
        let store = Store::open(&db).unwrap();
        assert_eq!(
            rows(&Connection::open(&db).unwrap(), "index_state"),
            expected
        );
        assert_eq!(store.index_snapshot().unwrap().watermark, 0);
        drop(store);
        let mut runner = flashpoint_keeper::indexer::run::Runner::open_external_observation(
            flashpoint_keeper::rpc::LoopbackRpc::new(
                &corpus.url,
                flashpoint_keeper::rpc::RpcLimits::default(),
            )
            .unwrap(),
            &db,
            corpus.fixture.manifest.clone(),
        )
        .unwrap();
        let mut report = json!(null);
        for _ in 0..16 {
            report = runner.tick().unwrap();
        }
        assert_eq!(
            report["external_preparation"]["disposition"],
            "model_candidate"
        );
        assert_eq!(report["canonical_receipts"], 5);
        assert_eq!(report["as_of"], "0");
    }
}
