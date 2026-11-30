use flashpoint_keeper::store::{digest_bytes, encode_u64, Store};
use rusqlite::{params, Connection};
#[path = "common/external_origin.rs"]
mod external_origin;
#[test]
fn recognized_current_schema_reopens_without_implicit_migration() {
    let path = std::env::temp_dir().join(format!("fp004-schema-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    drop(Store::open(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE index_state (key TEXT PRIMARY KEY NOT NULL, value BLOB NOT NULL CHECK(typeof(value)='blob')) WITHOUT ROWID;").unwrap();
    // A changed shape must fail closed, including when somebody asserts version4.
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key='schema_version'",
        params![encode_u64(4).as_slice()],
    )
    .unwrap();
    let mut statement=conn.prepare("SELECT type,name,tbl_name,coalesce(sql,'') FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY type,name").unwrap();
    let rows = statement
        .query_map([], |r| {
            Ok((0..4)
                .map(|i| r.get::<_, String>(i).unwrap())
                .collect::<Vec<_>>())
        })
        .unwrap();
    let mut bytes = Vec::new();
    for row in rows {
        for text in row.unwrap() {
            bytes.extend(encode_u64(text.len() as u64));
            bytes.extend(text.as_bytes());
        }
    }
    drop(statement);
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key='schema_manifest'",
        params![digest_bytes(&bytes).as_slice()],
    )
    .unwrap();
    drop(conn);
    assert!(
        Store::open(&path).is_ok(),
        "recognized schema4 namespace not yet supported"
    );
    let _ = digest_bytes(&[]);
    let _ = std::fs::remove_file(path);
}
use anchor_lang::{AnchorSerialize, Discriminator};
use flashpoint_keeper::indexer::{store::*, ReceiptContext};
use flashpoint_keeper::rpc::Commitment;
use market_client::events::{MarketEnvelope, Paused};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "fp004-index-{}-{}.sqlite",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("sqlite.writer-lock"));
    }
}
fn binding() -> IndexBinding {
    IndexBinding {
        genesis: [8; 32],
        program: [2; 32],
        abi_digest: [4; 32],
        manifest_digest: [5; 32],
    }
}
fn receipt(sig: u8, slot: u64, seq: u64, commitment: Commitment) -> ReceiptInput {
    let program = [2; 32];
    let authority = anchor_lang::prelude::Pubkey::find_program_address(
        &[b"__event_authority"],
        &program.into(),
    )
    .0
    .to_bytes();
    let event = Paused {
        envelope: MarketEnvelope {
            schema_version: 1,
            market: [7; 32].into(),
            event_seq: seq,
            slot,
            unix_ts: 123,
        },
    };
    let mut wire = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
    wire.extend(Paused::DISCRIMINATOR);
    event.serialize(&mut wire).unwrap();
    let enc = |bytes: &[u8]| bs58::encode(bytes).into_string();
    ReceiptInput {
        context: ReceiptContext {
            genesis: [8; 32],
            program,
            signature: [sig; 64],
            slot,
            block_hash: Some([9; 32]),
            context_slot: Some(slot + 1),
            commitment,
        },
        block_ordinal: sig as u32,
        raw: json!({"version":"legacy","slot":slot,"blockTime":123,"transaction":{"signatures":[enc(&[sig;64])],"message":{"header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":2},"accountKeys":[enc(&[3;32]),enc(&program),enc(&authority)],"recentBlockhash":enc(&[4;32]),"instructions":[{"programIdIndex":1,"accounts":[2],"data":""}]}},"meta":{"err":null,"innerInstructions":[{"index":0,"instructions":[{"programIdIndex":1,"accounts":[2],"data":enc(&wire),"stackHeight":2}]}]}}),
    }
}
fn batch(r: ReceiptInput) -> IndexBatch {
    IndexBatch {
        watermark: r.context.slot,
        cursor: vec![42],
        receipts: vec![r],
        ..Default::default()
    }
}

// The existing API's complete empty local-history fixture, exercised through
// Store publication with its canonical Config receipt and zero-balance vault.
fn complete_local_batch() -> (IndexBinding, IndexBatch) {
    use anchor_lang::{prelude::Pubkey, solana_program::program_pack::Pack, AccountSerialize};
    use anchor_spl::token::{self, spl_token::state::AccountState};
    use flashpoint_keeper::indexer::{history::OriginWitness, read_api::CoverageOrigin};
    use flashpoint_keeper::rpc::{AccountSnapshot, RpcAccount};
    use market_client::{
        events::{ConfigChanged, GlobalEnvelope},
        state,
    };

    let program = market_client::ID;
    let (config, bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &program);
    let (vault, vault_bump) =
        Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &program);
    let account = state::Config {
        version: 1,
        bump,
        seq: 1,
        usdc_mint: [7; 32].into(),
        referral_vault: vault,
        referral_vault_bump: vault_bump,
        ..Default::default()
    };
    let mut data = Vec::new();
    account.try_serialize(&mut data).unwrap();
    let census = serde_json::to_vec(&json!({"context_slot":"10","usdc_mint":vec![7;32],
        "accounts":[{"pubkey":config.to_bytes(),"owner":program.to_bytes(),"data":data,
        "executable":false,"lamports":"1","rent_epoch":"0","space":data.len().to_string()}]}))
    .unwrap();
    let binding = IndexBinding {
        genesis: [8; 32],
        program: program.to_bytes(),
        abi_digest: flashpoint_keeper::indexer::run::abi_digest(),
        manifest_digest: [9; 32],
    };
    let witness = OriginWitness {
        genesis: binding.genesis,
        program: binding.program,
        abi_digest: binding.abi_digest,
        elf_digest: [10; 32],
        slot: 0,
        signature: None,
        genesis_config_digest: [11; 32],
        initial_census_digest: [12; 32],
    };
    let origin = CoverageOrigin::from_local(&witness, &binding, 10, &census).unwrap();
    let mut event = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
    event.extend(ConfigChanged::DISCRIMINATOR);
    ConfigChanged {
        envelope: GlobalEnvelope {
            schema_version: 1,
            subject: config,
            subject_seq: 1,
            slot: 1,
            unix_ts: 1,
        },
    }
    .serialize(&mut event)
    .unwrap();
    let mut input = receipt(3, 1, 1, Commitment::Finalized);
    input.context.program = binding.program;
    input.context.context_slot = Some(10);
    input.block_ordinal = 0;
    let authority = Pubkey::find_program_address(&[b"__event_authority"], &program).0;
    input.raw["transaction"]["message"]["accountKeys"][1] = json!(program.to_string());
    input.raw["transaction"]["message"]["accountKeys"][2] = json!(authority.to_string());
    input.raw["meta"]["innerInstructions"][0]["instructions"][0]["data"] =
        json!(bs58::encode(event).into_string());
    let mut token_data = vec![0; token::spl_token::state::Account::LEN];
    token::spl_token::state::Account::pack(
        token::spl_token::state::Account {
            mint: account.usdc_mint,
            owner: config,
            state: AccountState::Initialized,
            ..Default::default()
        },
        &mut token_data,
    )
    .unwrap();
    let vaults = flashpoint_keeper::indexer::reconcile::encode_vault_snapshot(
        &[vault.to_bytes()],
        &AccountSnapshot {
            context_slot: 10,
            accounts: vec![Some(RpcAccount {
                owner: token::ID.to_bytes(),
                data: token_data,
                executable: false,
                lamports: 1,
                rent_epoch: 0,
                space: Some(165),
            })],
        },
    )
    .unwrap();
    (
        binding,
        IndexBatch {
            watermark: 10,
            receipts: vec![input],
            census,
            vaults,
            cursor: serde_json::to_vec(&json!({"finalized":{"origin_scanned":true},
            "witness":{"genesis":witness.genesis,"program":witness.program,
            "abi_digest":witness.abi_digest,"elf_digest":witness.elf_digest,
            "genesis_config_digest":witness.genesis_config_digest,
            "initial_census_digest":witness.initial_census_digest}}))
            .unwrap(),
            coverage: serde_json::to_vec(&json!({"complete":true,"origin_admitted":true,
            "as_of":"10","census_slot":"10","origin":origin}))
            .unwrap(),
            ..Default::default()
        },
    )
}

fn complete_read_page(snapshot: &IndexSnapshot) -> serde_json::Value {
    use flashpoint_keeper::indexer::read_api::{FinancialReadModel, ReadQuery, ReadSnapshotCache};
    let model = FinancialReadModel::from_snapshot(snapshot, 1_800_000_000).unwrap();
    ReadSnapshotCache::default()
        .query(&model, &ReadQuery::history(), None, 10)
        .unwrap()
}

fn declared_external_coverage(local: &[u8]) -> Vec<u8> {
    let mut coverage: serde_json::Value = serde_json::from_slice(local).unwrap();
    // Structurally consistent public bytes cannot authenticate an archive or
    // runtime. No private history/admission is supplied to commit_index_batch.
    coverage["origin"]["proof"] = json!({"kind":"external-genesis",
        "native_artifact_digest":vec![21;32],"source_contract_digest":vec![22;32],
        "runtime_semantics_digest":vec![23;32],"slot_zero_anchor":vec![24;32],
        "pinned_blockhash":vec![25;32],"deploy_slot":"1","config_sequence":"1",
        "produced_blocks":"1","checked_transactions":"1"});
    serde_json::to_vec(&coverage).unwrap()
}

#[test]
fn generic_batch_cannot_publish_serialized_external_complete_without_frontier() {
    let (binding, mut forged) = complete_local_batch();
    // Establish that the same receipt/census/conservation is a valid local
    // prefix before changing only the serialized provenance.
    let local_path = Scratch::new();
    let mut local = Store::open(&local_path.0).unwrap();
    local.migrate_index(&binding).unwrap();
    local.commit_index_batch(&binding, &forged).unwrap();
    assert!(local
        .index_accounting()
        .unwrap()
        .availability
        .is_available());
    assert_eq!(
        complete_read_page(&local.index_snapshot().unwrap())["coverage"]["complete"],
        true
    );

    forged.coverage = declared_external_coverage(&forged.coverage);
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding).unwrap();
    assert!(s.external_origin_frontier(&binding).unwrap().is_none());
    let before = s.index_snapshot().unwrap();
    let c = Connection::open(&p.0).unwrap();
    remember_index(&c);
    let result = s.commit_index_batch(&binding, &forged);
    let after = s.index_snapshot().unwrap();
    assert!(result.is_err(),
        "serialized external declaration was published: watermark={}, money_available={}, read_complete={}, canonical_receipts={}",
        after.watermark, s.index_accounting().unwrap().availability.is_available(),
        complete_read_page(&after)["coverage"]["complete"], after.canonical_count);
    index_unchanged(&c);
    assert_eq!(after, before);
    assert!(s.external_origin_frontier(&binding).unwrap().is_none());

    let local_before = local.index_snapshot().unwrap();
    let local_sql = Connection::open(&local_path.0).unwrap();
    remember_index(&local_sql);
    assert!(local.commit_index_batch(&binding, &forged).is_err());
    index_unchanged(&local_sql);
    assert_eq!(local.index_snapshot().unwrap(), local_before);
    assert!(local
        .index_accounting()
        .unwrap()
        .availability
        .is_available());
}

#[test]
fn generic_batch_preserves_legacy_local_complete_and_incomplete_external_observations() {
    let (binding, mut b) = complete_local_batch();
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding).unwrap();
    let mut coverage: serde_json::Value = serde_json::from_slice(&b.coverage).unwrap();
    coverage.as_object_mut().unwrap().remove("origin");
    b.coverage = serde_json::to_vec(&coverage).unwrap();
    s.commit_index_batch(&binding, &b).unwrap();
    assert!(s.index_accounting().unwrap().availability.is_available());
    assert_eq!(
        complete_read_page(&s.index_snapshot().unwrap())["coverage"]["complete"],
        true
    );

    let (binding, mut b) = complete_local_batch();
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding).unwrap();
    b.watermark = 0;
    let mut coverage: serde_json::Value =
        serde_json::from_slice(&declared_external_coverage(&b.coverage)).unwrap();
    coverage["complete"] = json!(false);
    coverage["origin_admitted"] = json!(false);
    coverage["as_of"] = json!("0");
    coverage["reason"] = json!("external_activation_pending");
    b.coverage = serde_json::to_vec(&coverage).unwrap();
    s.commit_index_batch(&binding, &b).unwrap();
    let after = s.index_snapshot().unwrap();
    assert_eq!(after.watermark, 0);
    assert_eq!(after.canonical_count, 1);
    assert!(!s.index_accounting().unwrap().availability.is_available());
    assert_eq!(complete_read_page(&after)["coverage"]["complete"], false);
}

#[test]
fn generic_batch_rejects_corrupt_and_duplicate_complete_origin_tags_atomically() {
    let (binding, b) = complete_local_batch();
    let original = String::from_utf8(b.coverage.clone()).unwrap();
    let malformed = original.replace(
        "\"kind\":\"local-genesis\"",
        "\"kind\":\"external-genesis-corrupt\"",
    );
    // Value's last-field semantics would hide the external tag; the existing
    // byte decoder must reject the contradictory tag before publication.
    let duplicate = original.replace(
        "\"kind\":\"local-genesis\"",
        "\"kind\":\"external-genesis\",\"kind\":\"local-genesis\"",
    );
    for coverage in [malformed, duplicate] {
        let p = Scratch::new();
        let mut s = Store::open(&p.0).unwrap();
        s.migrate_index(&binding).unwrap();
        let before = s.index_snapshot().unwrap();
        let c = Connection::open(&p.0).unwrap();
        remember_index(&c);
        let mut changed = b.clone();
        changed.coverage = coverage.into_bytes();
        assert!(s.commit_index_batch(&binding, &changed).is_err());
        index_unchanged(&c);
        assert_eq!(s.index_snapshot().unwrap(), before);
    }
}
#[test]
fn migration_is_explicit_binding_is_immutable_and_reopens() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    assert!(s.index_snapshot().is_err());
    s.migrate_index(&binding()).unwrap();
    let mut changed = binding();
    changed.abi_digest = [0; 32];
    assert!(s.migrate_index(&changed).is_err());
    drop(s);
    let s = Store::open(&p.0).unwrap();
    assert_eq!(s.index_snapshot().unwrap().binding, Some(binding()));
}
#[test]
fn physical_duplicate_noop_semantic_collision_and_payload_conflict_atomic() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    s.commit_index_batch(&binding(), &batch(receipt(1, 42, 1, Commitment::Finalized)))
        .unwrap();
    let before = s.index_snapshot().unwrap();
    s.commit_index_batch(&binding(), &batch(receipt(1, 42, 1, Commitment::Finalized)))
        .unwrap();
    assert_eq!(before, s.index_snapshot().unwrap());
    assert!(s
        .commit_index_batch(&binding(), &batch(receipt(2, 42, 1, Commitment::Finalized)))
        .is_err());
    assert_eq!(before, s.index_snapshot().unwrap());
    assert!(s
        .commit_index_batch(&binding(), &batch(receipt(1, 43, 2, Commitment::Finalized)))
        .is_err());
    assert_eq!(before, s.index_snapshot().unwrap());
}
#[test]
fn confirmed_fork_promotes_changed_slot_sequence_once_and_retracts_audit() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    let mut pending = batch(receipt(1, 42, 1, Commitment::Confirmed));
    pending.watermark = 0;
    s.commit_index_batch(&binding(), &pending).unwrap();
    assert_eq!(s.index_snapshot().unwrap().events.len(), 0);
    s.commit_index_batch(&binding(), &batch(receipt(1, 43, 2, Commitment::Finalized)))
        .unwrap();
    let state = s.index_snapshot().unwrap();
    assert_eq!(state.events.len(), 1);
    assert_eq!(state.events[0].seq, 2);
    assert_eq!(state.pending_count, 0);
    assert_eq!(state.retractions.len(), 1);
    s.retract_index_observation(&binding(), [1; 64], 43, [9; 32])
        .unwrap();
    assert_eq!(state, s.index_snapshot().unwrap());
}
#[test]
fn unresolved_job_blocks_cursor_and_resolved_job_never_downgrades() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    let mut b = IndexBatch {
        watermark: 41,
        jobs: vec![IndexJob {
            id: [1; 32],
            slot: 42,
            finalized: true,
            resolved: false,
            payload: vec![1],
        }],
        ..Default::default()
    };
    s.commit_index_batch(&binding(), &b).unwrap();
    let before = s.index_snapshot().unwrap();
    b.watermark = 42;
    assert!(s.commit_index_batch(&binding(), &b).is_err());
    assert_eq!(before, s.index_snapshot().unwrap());
    b.jobs[0].resolved = true;
    s.commit_index_batch(&binding(), &b).unwrap();
    b.jobs[0].resolved = false;
    s.commit_index_batch(&binding(), &b).unwrap();
    assert!(s.index_snapshot().unwrap().jobs[0].resolved);
}
#[test]
fn sqlite_failure_rolls_back_entire_prefix_and_after_commit_reopens() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    let before = s.index_snapshot().unwrap();
    let c = Connection::open(&p.0).unwrap();
    c.execute_batch("CREATE TEMP TABLE unused(x);").unwrap(); // real SQLite lock forces BEGIN IMMEDIATE to fail
    c.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(s
        .commit_index_batch(&binding(), &batch(receipt(1, 42, 1, Commitment::Finalized)))
        .is_err());
    assert_eq!(before, s.index_snapshot().unwrap());
    c.execute_batch("ROLLBACK").unwrap();
    drop(c);
    s.commit_index_batch(&binding(), &batch(receipt(1, 42, 1, Commitment::Finalized)))
        .unwrap();
    let committed = s.index_snapshot().unwrap();
    drop(s);
    let s = Store::open(&p.0).unwrap();
    assert_eq!(committed, s.index_snapshot().unwrap());
}
#[test]
fn rebuild_redecodes_public_receipts_and_preserves_feed_auth_meta_outbox() {
    use flashpoint_keeper::store::{ApplyEffects, NormalizedRevision, RevisionKey};
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let normalized = vec![1];
    let rev = NormalizedRevision {
        key: RevisionKey {
            source: 1,
            fixture: 1,
            seq: 1,
        },
        action_id: 1,
        codec_version: 1,
        digest: digest_bytes(&normalized),
        normalized,
    };
    s.apply_event(&rev, |_| {
        Ok(ApplyEffects {
            projection: vec![9],
            intents: vec![flashpoint_keeper::store::IntentDraft {
                id: [3; 32],
                command: vec![1, 2],
                causal_digest: [4; 32],
            }],
            quarantine: vec![],
        })
    })
    .unwrap();
    let feed = s.projection(1, 1).unwrap();
    s.migrate_index(&binding()).unwrap();
    s.commit_index_batch(&binding(), &batch(receipt(1, 42, 1, Commitment::Finalized)))
        .unwrap();
    let c = Connection::open(&p.0).unwrap();
    c.execute(
        "INSERT INTO meta(key,value) VALUES('auth:synthetic-public-fixture',?1)",
        params![vec![9u8; 32]],
    )
    .unwrap();
    let meta_before: Vec<(String, Vec<u8>)> = c
        .prepare("SELECT key,value FROM meta ORDER BY key")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    drop(c);
    let intent_before = s.intent([3; 32]).unwrap();
    let before = s.index_snapshot().unwrap();
    s.rebuild_index(&binding()).unwrap();
    assert_eq!(before, s.index_snapshot().unwrap());
    assert_eq!(feed, s.projection(1, 1).unwrap());
    assert_eq!(intent_before, s.intent([3; 32]).unwrap());
    let c = Connection::open(&p.0).unwrap();
    let meta_after: Vec<(String, Vec<u8>)> = c
        .prepare("SELECT key,value FROM meta ORDER BY key")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(meta_before, meta_after);
}
#[test]
fn finalized_receipt_conflict_without_events_is_atomic() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    let mut r = receipt(1, 42, 1, Commitment::Finalized);
    r.raw["meta"]["err"] = json!({"InstructionError":[0,{"Custom":1}]});
    s.commit_index_batch(&binding(), &batch(r.clone())).unwrap();
    let before = s.index_snapshot().unwrap();
    r.raw["blockTime"] = json!(999);
    assert!(s.commit_index_batch(&binding(), &batch(r)).is_err());
    assert_eq!(before, s.index_snapshot().unwrap());
}
#[test]
fn sqlite_failure_after_receipt_write_rolls_back_every_index_document() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    let before = s.index_snapshot().unwrap();
    let c = Connection::open(&p.0).unwrap();
    c.execute_batch("CREATE TRIGGER index_test_abort BEFORE INSERT ON index_state WHEN NEW.key='snapshot' BEGIN SELECT RAISE(ABORT,'synthetic transaction failure'); END;").unwrap();
    assert!(s
        .commit_index_batch(&binding(), &batch(receipt(1, 42, 1, Commitment::Finalized)))
        .is_err());
    assert_eq!(before, s.index_snapshot().unwrap());
    let receipts: Vec<u8> = c
        .query_row(
            "SELECT value FROM index_state WHERE key='receipts'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(receipts, b"[]");
    c.execute_batch("DROP TRIGGER index_test_abort;").unwrap();
    drop(c);
    s.commit_index_batch(&binding(), &batch(receipt(1, 42, 1, Commitment::Finalized)))
        .unwrap();
    assert_eq!(s.index_snapshot().unwrap().events.len(), 1);
}
#[test]
fn confirmed_disappearance_retracts_and_updates_snapshot_count() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    let mut b = batch(receipt(1, 42, 1, Commitment::Confirmed));
    b.watermark = 0;
    s.commit_index_batch(&binding(), &b).unwrap();
    assert_eq!(s.index_snapshot().unwrap().pending_count, 1);
    s.retract_index_observation(&binding(), [1; 64], 42, [9; 32])
        .unwrap();
    let state = s.index_snapshot().unwrap();
    assert_eq!(state.pending_count, 0);
    assert_eq!(state.retractions.len(), 1);
}
#[test]
fn confirmed_fork_replaces_prior_observation_with_audit() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    let mut b = batch(receipt(1, 42, 1, Commitment::Confirmed));
    b.watermark = 0;
    s.commit_index_batch(&binding(), &b).unwrap();
    b.receipts[0] = receipt(1, 43, 2, Commitment::Confirmed);
    s.commit_index_batch(&binding(), &b).unwrap();
    let state = s.index_snapshot().unwrap();
    assert_eq!(state.pending_count, 1);
    assert_eq!(state.retractions.len(), 1);
}
#[test]
fn existing_native_chain_binding_refuses_index_chain_change() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.bind_chain([1; 32], [2; 32]).unwrap();
    assert!(s.migrate_index(&binding()).is_err());
}
#[test]
fn rebuild_refuses_tampered_retained_raw_receipt() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    s.commit_index_batch(&binding(), &batch(receipt(1, 42, 1, Commitment::Finalized)))
        .unwrap();
    let c = Connection::open(&p.0).unwrap();
    let bytes: Vec<u8> = c
        .query_row(
            "SELECT value FROM index_state WHERE key='receipts'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    v[0]["raw"]["blockTime"] = json!(999);
    c.execute(
        "UPDATE index_state SET value=?1 WHERE key='receipts'",
        params![serde_json::to_vec(&v).unwrap()],
    )
    .unwrap();
    drop(c);
    assert!(s.rebuild_index(&binding()).is_err());
}
#[test]
fn index_unsigned_storage_is_decimal_string_and_max_roundtrips() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    let b = IndexBatch {
        watermark: u64::MAX,
        jobs: vec![IndexJob {
            id: [1; 32],
            slot: u64::MAX,
            finalized: true,
            resolved: true,
            payload: vec![],
        }],
        ..Default::default()
    };
    s.commit_index_batch(&binding(), &b).unwrap();
    let c = Connection::open(&p.0).unwrap();
    let bytes: Vec<u8> = c
        .query_row(
            "SELECT value FROM index_state WHERE key='snapshot'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["watermark"], json!(u64::MAX.to_string()));
    drop(c);
    drop(s);
    assert_eq!(
        Store::open(&p.0)
            .unwrap()
            .index_snapshot()
            .unwrap()
            .watermark,
        u64::MAX
    );
}

#[test]
fn migration_claims_shared_native_binding_atomically() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    let before = s.index_snapshot().unwrap();
    assert_eq!(
        s.chain_binding().unwrap(),
        Some((binding().genesis, binding().program))
    );
    assert!(s.bind_chain([1; 32], [2; 32]).is_err());
    assert_eq!(s.index_snapshot().unwrap(), before);
}
#[test]
fn pending_unknown_job_preserves_finalized_prefix_and_typed_commitment() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    s.commit_index_batch(&binding(), &batch(receipt(1, 42, 1, Commitment::Finalized)))
        .unwrap();
    let job: IndexJob = serde_json::from_value(
        json!({"id":vec![2;32],"slot":"41","resolved":false,"finalized":false,"payload":[]}),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&job).unwrap()["finalized"],
        json!(false)
    );
    s.commit_index_batch(
        &binding(),
        &IndexBatch {
            watermark: 42,
            jobs: vec![job],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(s.index_snapshot().unwrap().events.len(), 1);
}
fn tamper(p: &Scratch, key: &str, change: impl FnOnce(&mut serde_json::Value)) {
    let c = Connection::open(&p.0).unwrap();
    let bytes: Vec<u8> = c
        .query_row("SELECT value FROM index_state WHERE key=?1", [key], |r| {
            r.get(0)
        })
        .unwrap();
    let mut v = serde_json::from_slice(&bytes).unwrap();
    change(&mut v);
    c.execute(
        "UPDATE index_state SET value=?1 WHERE key=?2",
        params![serde_json::to_vec(&v).unwrap(), key],
    )
    .unwrap();
}
#[test]
fn snapshot_read_refuses_corruption_and_explicit_rebuild_repairs_projection_only() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    s.commit_index_batch(&binding(), &batch(receipt(1, 42, 1, Commitment::Finalized)))
        .unwrap();
    let before = s.index_snapshot().unwrap();
    tamper(&p, "snapshot", |v| v["events"] = json!([]));
    assert!(s.index_snapshot().is_err());
    s.rebuild_index(&binding()).unwrap();
    assert_eq!(s.index_snapshot().unwrap(), before);
    tamper(&p, "receipts", |v| v[0]["raw"]["blockTime"] = json!(999));
    assert!(s.index_snapshot().is_err());
    assert!(s.rebuild_index(&binding()).is_err());
}

#[test]
fn canonical_resolved_job_identity_is_immutable() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    let mut b = IndexBatch {
        watermark: 42,
        jobs: vec![IndexJob {
            id: [1; 32],
            slot: 42,
            finalized: true,
            resolved: true,
            payload: vec![1],
        }],
        ..Default::default()
    };
    s.commit_index_batch(&binding(), &b).unwrap();
    let before = s.index_snapshot().unwrap();
    b.jobs[0].slot = 43;
    assert!(s.commit_index_batch(&binding(), &b).is_err());
    assert_eq!(before, s.index_snapshot().unwrap());
    b.jobs[0].slot = 42;
    b.jobs[0].payload = vec![2];
    assert!(s.commit_index_batch(&binding(), &b).is_err());
}

#[test]
fn pending_job_fork_replaces_resolved_pending_then_promotes() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    let mut b = IndexBatch {
        watermark: 42,
        jobs: vec![IndexJob {
            id: [1; 32],
            slot: 41,
            finalized: false,
            resolved: true,
            payload: vec![1],
        }],
        ..Default::default()
    };
    s.commit_index_batch(&binding(), &b).unwrap();
    b.jobs[0].slot = 43;
    b.jobs[0].payload = vec![2];
    b.jobs[0].resolved = false;
    s.commit_index_batch(&binding(), &b).unwrap();
    assert_eq!(s.index_snapshot().unwrap().jobs, b.jobs);
    b.jobs[0].finalized = true;
    b.jobs[0].resolved = true;
    b.watermark = 43;
    s.commit_index_batch(&binding(), &b).unwrap();
    let canonical = s.index_snapshot().unwrap();
    b.jobs[0].finalized = false;
    b.jobs[0].slot = 44;
    s.commit_index_batch(&binding(), &b).unwrap();
    assert_eq!(s.index_snapshot().unwrap().jobs, canonical.jobs);
}
#[test]
fn snapshot_read_validates_each_projection_and_receipt_context() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    s.commit_index_batch(&binding(), &batch(receipt(1, 42, 1, Commitment::Finalized)))
        .unwrap();
    for key in [
        "canonical_count",
        "pending_count",
        "streams",
        "canonical_receipts",
        "pending_receipts",
    ] {
        tamper(&p, "snapshot", |v| {
            v[key] = match key {
                "canonical_count" | "pending_count" => json!("99"),
                "streams" => json!({}),
                _ => json!([{}]),
            };
        });
        assert!(s.index_snapshot().is_err(), "{key}");
        if matches!(key, "canonical_receipts" | "pending_receipts") {
            // Restore a decodable damaged projection; rebuild owns content repair, not malformed documents.
            tamper(&p, "snapshot", |v| v[key] = json!([]));
        }
        s.rebuild_index(&binding()).unwrap();
    }
    let c = Connection::open(&p.0).unwrap();
    let original: Vec<u8> = c
        .query_row(
            "SELECT value FROM index_state WHERE key='receipts'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    drop(c);
    for (key, value) in [
        ("context_slot", json!("0")),
        ("signature", json!([1])),
        ("genesis", json!(vec![1; 32])),
    ] {
        tamper(&p, "receipts", |v| v[0][key] = value);
        assert!(s.index_snapshot().is_err(), "{key}");
        assert!(s.rebuild_index(&binding()).is_err(), "{key}");
        Connection::open(&p.0)
            .unwrap()
            .execute(
                "UPDATE index_state SET value=?1 WHERE key='receipts'",
                params![&original],
            )
            .unwrap();
    }
}
#[test]
fn job_wire_refuses_wrong_boolean_and_id_width() {
    for value in [
        json!({"id":vec![1;32],"slot":"1","resolved":false,"finalized":"false","payload":[]}),
        json!({"id":[1],"slot":"1","resolved":false,"finalized":false,"payload":[]}),
    ] {
        assert!(serde_json::from_value::<IndexJob>(value).is_err());
    }
}

fn external_fixture() -> (
    IndexBinding,
    flashpoint_keeper::indexer::origin_artifact::VerifiedExternalGenesis,
    ExternalOriginDeclaration,
) {
    use flashpoint_keeper::indexer::origin_artifact::verify_external_genesis;
    let mut genesis = solana_genesis_config::GenesisConfig::default();
    genesis.creation_time = 1_700_000_000;
    genesis.ticks_per_slot = 1;
    genesis.poh_config.hashes_per_tick = None;
    let raw = bincode::serialize(&genesis).unwrap();
    let genesis_hash = genesis.hash().to_bytes();
    let program = market_client::ID.to_bytes();
    let proof = verify_external_genesis(&raw, digest_bytes(&raw), genesis_hash, program).unwrap();
    let binding = IndexBinding {
        genesis: genesis_hash,
        program,
        abi_digest: [4; 32],
        manifest_digest: [5; 32],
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
    (binding, proof, declaration)
}

fn bridge_fixture(
    hashes_per_tick: Option<u64>,
) -> (
    IndexBinding,
    flashpoint_keeper::indexer::origin_artifact::VerifiedExternalGenesis,
    ExternalOriginDeclaration,
    flashpoint_keeper::indexer::history::ExternalArchiveDeclaration,
) {
    use anchor_lang::{prelude::Pubkey, solana_program::bpf_loader_upgradeable};
    use flashpoint_keeper::indexer::{history::*, origin_artifact::verify_external_genesis};
    let mut genesis = solana_genesis_config::GenesisConfig::default();
    genesis.creation_time = 1_700_000_000;
    genesis.ticks_per_slot = 64;
    genesis.poh_config.hashes_per_tick = hashes_per_tick;
    let raw = bincode::serialize(&genesis).unwrap();
    let program = market_client::ID;
    let proof = verify_external_genesis(
        &raw,
        digest_bytes(&raw),
        genesis.hash().to_bytes(),
        program.to_bytes(),
    )
    .unwrap();
    let loc = |n, slot, transaction_ordinal, outer_index| BootstrapLocator {
        signature: [n; 64],
        slot,
        blockhash: [slot as u8; 32],
        transaction_ordinal,
        outer_index,
        inner_ordinal: None,
    };
    let roles = BootstrapConfig {
        admin: [40; 32],
        creator: [41; 32],
        resolver: [42; 32],
        pauser: [43; 32],
        treasury: [44; 32],
    };
    let bootstrap = ExternalBootstrapBindings {
        program: program.to_bytes(),
        program_data: bpf_loader_upgradeable::get_program_data_address(&program).to_bytes(),
        config: Pubkey::find_program_address(&[b"config"], &program)
            .0
            .to_bytes(),
        referral_vault: Pubkey::find_program_address(&[b"ref_vault"], &program)
            .0
            .to_bytes(),
        buffer: [31; 32],
        upgrade_authority: [32; 32],
        mint: [33; 32],
        mint_authority: [34; 32],
        elf_byte_length: 128,
        initial_config: roles.clone(),
        final_config: roles,
        program_create: loc(1, 10, 0, 0),
        deploy: loc(1, 10, 0, 1),
        mint_create: loc(2, 11, 0, 0),
        mint_initialize: loc(2, 11, 0, 1),
        mint_issuance: vec![loc(3, 11, 1, 0)],
        mint_revoke: loc(4, 11, 2, 0),
        config_initialize: loc(5, 12, 0, 0),
        config_transitions: vec![],
    };
    let archive = ExternalArchiveDeclaration {
        genesis: proof.genesis(),
        program: program.to_bytes(),
        native_artifact_digest: proof.artifact_digest(),
        abi_digest: flashpoint_keeper::indexer::run::abi_digest(),
        source_contract_digest: [11; 32],
        runtime_semantics_digest: [12; 32],
        pinned_slot: 20,
        pinned_blockhash: [20; 32],
        census_digest: [22; 32],
        bootstrap,
    };
    let b = &archive.bootstrap;
    let bootstrap_locators = [
        &b.program_create,
        &b.deploy,
        &b.mint_create,
        &b.mint_initialize,
    ]
    .into_iter()
    .chain(b.mint_issuance.iter())
    .chain([&b.mint_revoke, &b.config_initialize])
    .chain(b.config_transitions.iter().map(|t| &t.locator))
    .map(|l| {
        ExternalBootstrapLocator::new(
            l.signature,
            l.slot,
            l.blockhash,
            l.transaction_ordinal,
            l.outer_index,
            l.inner_ordinal,
        )
    })
    .collect();
    let declaration = ExternalOriginDeclaration {
        source_digest: archive.source_contract_digest,
        runtime_digest: archive.runtime_semantics_digest,
        elf_digest: [13; 32],
        bootstrap_locators,
        pinned_slot: archive.pinned_slot,
        pinned_block_hash: archive.pinned_blockhash,
        census_digest: archive.census_digest,
    };
    let binding = IndexBinding {
        genesis: proof.genesis(),
        program: program.to_bytes(),
        abi_digest: archive.abi_digest,
        manifest_digest: flashpoint_keeper::indexer::history::manifest_digest(&bridge_manifest(
            &archive, &proof,
        )),
    };
    (binding, proof, declaration, archive)
}

fn bridge_manifest(
    archive: &flashpoint_keeper::indexer::history::ExternalArchiveDeclaration,
    native: &flashpoint_keeper::indexer::origin_artifact::VerifiedExternalGenesis,
) -> flashpoint_keeper::indexer::history::OriginManifest {
    use flashpoint_keeper::{
        indexer::history::*,
        reconcile::{DevnetProfileBindings, ExpectedRoles},
    };
    let b = &archive.bootstrap;
    let roles = &b.final_config;
    let mut config = solana_genesis_config::GenesisConfig::default();
    config.creation_time = 1_700_000_000;
    config.ticks_per_slot = native.ticks_per_slot();
    config.poh_config.hashes_per_tick =
        (native.hashes_per_tick() != 0).then_some(native.hashes_per_tick());
    OriginManifest {
        version: 2,
        genesis: archive.genesis,
        program: archive.program,
        usdc_mint: b.mint,
        abi_digest: archive.abi_digest,
        origin_slot: 0,
        origin_signature: None,
        proof: OriginProof::ExternalArchiveGenesis {
            public_genesis: PublicGenesisArtifact {
                path: "/public/genesis.public-genesis.bin".into(),
                raw_sha256: archive.native_artifact_digest,
                byte_length: bincode::serialize(&config).unwrap().len() as u64,
            },
            native_codec: "solana-genesis-config/3.0.0+bincode/1.3.3".into(),
            declaration: archive.clone(),
            profile: DevnetProfileBindings {
                genesis: archive.genesis,
                program: archive.program,
                config: b.config,
                program_data: b.program_data,
                mint: b.mint,
                referral_vault: b.referral_vault,
                upgrade_authority: b.upgrade_authority,
                elf_digest: [13; 32],
                elf_byte_length: b.elf_byte_length,
                abi_digest: archive.abi_digest,
                roles: ExpectedRoles {
                    admin: roles.admin,
                    creator: roles.creator,
                    resolver: roles.resolver,
                    pauser: roles.pauser,
                    usdc_mint: b.mint,
                    rent_refund_to: roles.treasury,
                },
            },
        },
    }
}
fn bound_bridge(
    archive: flashpoint_keeper::indexer::history::ExternalArchiveDeclaration,
    native: flashpoint_keeper::indexer::origin_artifact::VerifiedExternalGenesis,
) -> flashpoint_keeper::indexer::history::ExternalArchiveBridge {
    flashpoint_keeper::indexer::history::ExternalArchiveBridge::from_manifest(
        &bridge_manifest(&archive, &native),
        native,
    )
    .unwrap()
}

#[test]
fn bridge_genesis_observation_copies_one_hash_budget_without_advancing_it() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, proof, declaration, archive) = bridge_fixture(Some(6250));
    assert_eq!(proof.hash_steps_total(), 400_000);
    s.migrate_index(&binding).unwrap();
    let prefix = s.index_snapshot().unwrap();
    s.commit_index_batch(
        &binding,
        &frozen_frontier_batch(
            &prefix,
            ExternalOriginFrontier::start(&binding, declaration, &proof, &prefix).unwrap(),
        ),
    )
    .unwrap();
    let mut bridge = bound_bridge(archive, proof);
    for tick in 1..=4 {
        assert_eq!(bridge.advance_genesis().unwrap(), tick == 4);
        let before = serde_json::to_vec(bridge.slot_zero_cursor()).unwrap();
        let frontier = s.external_origin_frontier(&binding).unwrap().unwrap();
        let update = frontier.observe_genesis(&bridge).unwrap();
        assert_eq!(
            serde_json::to_vec(bridge.slot_zero_cursor()).unwrap(),
            before
        );
        s.commit_index_batch(&binding, &frozen_frontier_batch(&prefix, update))
            .unwrap();
        let observed = s.external_origin_frontier(&binding).unwrap().unwrap();
        assert_eq!(
            observed.slot_zero_cursor().hash_steps_done(),
            tick * 100_000
        );
        assert_eq!(
            serde_json::to_vec(&observed.slot_zero_cursor()).unwrap(),
            before
        );
        assert_eq!(observed.genesis_anchor(), bridge.derived_anchor());
        assert_eq!(
            observed.phase(),
            if tick == 4 {
                ExternalFrontierPhase::WalkBlocks
            } else {
                ExternalFrontierPhase::HashGenesis
            }
        );
        assert_eq!(s.index_snapshot().unwrap(), prefix);
    }
    let observed = s.external_origin_frontier(&binding).unwrap().unwrap();
    let digest = observed.digest();
    assert!(
        observed.observe_genesis(&bridge).is_err(),
        "phase cannot switch back to hashing"
    );
    assert_eq!(observed.digest(), digest);
}

#[test]
fn bridge_genesis_observation_rejects_foreign_expected_identities_and_locator_changes() {
    use flashpoint_keeper::indexer::history::ExternalArchiveBridge;
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, proof, declaration, archive) = bridge_fixture(None);
    s.migrate_index(&binding).unwrap();
    let prefix = s.index_snapshot().unwrap();
    s.commit_index_batch(
        &binding,
        &frozen_frontier_batch(
            &prefix,
            ExternalOriginFrontier::start(&binding, declaration, &proof, &prefix).unwrap(),
        ),
    )
    .unwrap();
    let frontier = s.external_origin_frontier(&binding).unwrap().unwrap();
    let digest = frontier.digest();
    for change in 0..8 {
        let mut altered = archive.clone();
        match change {
            0 => altered.abi_digest = [99; 32],
            1 => altered.source_contract_digest = [99; 32],
            2 => altered.runtime_semantics_digest = [99; 32],
            3 => altered.pinned_slot += 1,
            4 => altered.pinned_blockhash = [99; 32],
            5 => altered.census_digest = [99; 32],
            6 => {
                altered.bootstrap.mint_issuance[0].signature = [99; 64];
            }
            _ => {
                altered.bootstrap.mint_revoke.outer_index += 1;
            }
        }
        let m = bridge_manifest(&altered, &proof);
        let Ok(mut foreign) = ExternalArchiveBridge::from_manifest(&m, proof.clone()) else {
            assert_eq!(change, 0, "only invalid host ABI is refused at constructor");
            continue;
        };
        foreign.advance_genesis().unwrap();
        assert!(
            frontier.observe_genesis(&foreign).is_err(),
            "identity change {change}"
        );
        assert_eq!(frontier.digest(), digest);
    }
    let (_, other_native, _, mut other_archive) = bridge_fixture(Some(1));
    other_archive.source_contract_digest = archive.source_contract_digest;
    let mut foreign = bound_bridge(other_archive, other_native);
    foreign.advance_genesis().unwrap();
    assert!(
        frontier.observe_genesis(&foreign).is_err(),
        "different native artifact/genesis"
    );
    assert_eq!(frontier.digest(), digest);
}

#[test]
fn durable_genesis_requires_a_manifest_bound_bridge_with_exact_profile_and_artifact() {
    use flashpoint_keeper::indexer::history::{ExternalArchiveBridge, OriginProof};
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, proof, declaration, archive) = bridge_fixture(None);
    s.migrate_index(&binding).unwrap();
    let prefix = s.index_snapshot().unwrap();
    s.commit_index_batch(
        &binding,
        &frozen_frontier_batch(
            &prefix,
            ExternalOriginFrontier::start(&binding, declaration, &proof, &prefix).unwrap(),
        ),
    )
    .unwrap();
    let frontier = s.external_origin_frontier(&binding).unwrap().unwrap();
    let digest = frontier.digest();
    let mut unbound = ExternalArchiveBridge::new(archive.clone(), proof.clone()).unwrap();
    unbound.advance_genesis().unwrap();
    assert!(frontier.observe_genesis(&unbound).is_err());
    for change in 0..12 {
        let mut m = bridge_manifest(&archive, &proof);
        let OriginProof::ExternalArchiveGenesis {
            public_genesis,
            native_codec,
            declaration,
            profile,
        } = &mut m.proof
        else {
            unreachable!()
        };
        match change {
            0 => profile.elf_digest = [99; 32],
            1 => {
                profile.roles.creator = [99; 32];
                declaration.bootstrap.initial_config.creator = [99; 32];
                declaration.bootstrap.final_config.creator = [99; 32];
            }
            2 => {
                profile.mint = [99; 32];
                profile.roles.usdc_mint = [99; 32];
                declaration.bootstrap.mint = [99; 32];
                m.usdc_mint = [99; 32];
            }
            3 => {
                profile.elf_byte_length += 1;
                declaration.bootstrap.elf_byte_length += 1;
            }
            4 => {
                profile.upgrade_authority = [99; 32];
                declaration.bootstrap.upgrade_authority = [99; 32];
            }
            5 => public_genesis.path = "/other/genesis.public-genesis.bin".into(),
            6 => profile.roles.creator = [99; 32],
            7 => *native_codec = "unknown".into(),
            8 => m.origin_signature = Some([99; 64]),
            9 => public_genesis.raw_sha256 = [99; 32],
            10 => m.version = 1,
            _ => m.proof = OriginProof::ExternalUnknown,
        }
        match ExternalArchiveBridge::from_manifest(&m, proof.clone()) {
            Ok(mut foreign) => {
                assert!(
                    change < 6,
                    "malformed manifest {change} cannot construct a bound bridge"
                );
                foreign.advance_genesis().unwrap();
                assert!(
                    frontier.observe_genesis(&foreign).is_err(),
                    "changed complete profile {change}"
                );
            }
            Err(_) => assert!(
                change >= 6,
                "coherent foreign manifest {change} should remain a declaration"
            ),
        }
        assert_eq!(frontier.digest(), digest);
    }
}

#[test]
fn bridge_genesis_observation_rejects_cursor_regression_and_equal_counter_hash_drift() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, proof, declaration, archive) = bridge_fixture(Some(6250));
    s.migrate_index(&binding).unwrap();
    let prefix = s.index_snapshot().unwrap();
    s.commit_index_batch(
        &binding,
        &frozen_frontier_batch(
            &prefix,
            ExternalOriginFrontier::start(&binding, declaration, &proof, &prefix).unwrap(),
        ),
    )
    .unwrap();
    let mut bridge = bound_bridge(archive.clone(), proof.clone());
    bridge.advance_genesis().unwrap();
    let frontier = s.external_origin_frontier(&binding).unwrap().unwrap();
    s.commit_index_batch(
        &binding,
        &frozen_frontier_batch(&prefix, frontier.observe_genesis(&bridge).unwrap()),
    )
    .unwrap();
    let frontier = s.external_origin_frontier(&binding).unwrap().unwrap();
    let before = frontier.digest();
    let replay = bound_bridge(archive, proof);
    assert!(frontier.observe_genesis(&replay).is_err());
    assert_eq!(frontier.digest(), before);
    tamper(&p, "external_origin_frontier", |v| {
        v["slot_zero"]["state"] = json!([99; 32].to_vec())
    });
    let damaged = s.external_origin_frontier(&binding).unwrap().unwrap();
    let digest = damaged.digest();
    assert!(damaged.observe_genesis(&bridge).is_err());
    assert_eq!(damaged.digest(), digest);
}

#[test]
fn bridge_genesis_observation_rejects_a_walked_bridge_and_rejected_tick_changes_neither_owner() {
    use flashpoint_keeper::indexer::history::ExternalBlockInput;
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, proof, declaration, archive) = bridge_fixture(None);
    s.migrate_index(&binding).unwrap();
    let prefix = s.index_snapshot().unwrap();
    s.commit_index_batch(
        &binding,
        &frozen_frontier_batch(
            &prefix,
            ExternalOriginFrontier::start(&binding, declaration, &proof, &prefix).unwrap(),
        ),
    )
    .unwrap();
    let frontier = s.external_origin_frontier(&binding).unwrap().unwrap();
    let mut bridge = bound_bridge(archive, proof);
    bridge.advance_genesis().unwrap();
    let block = json!({"blockhash":bs58::encode([20;32]).into_string(),
        "previousBlockhash":bs58::encode([12;32]).into_string(), "parentSlot":12,
        "blockTime":null, "blockHeight":20, "transactions":[], "rewards":[]});
    let mut wrong = block.clone();
    wrong["blockhash"] = json!(bs58::encode([99; 32]).into_string());
    let before = (
        bridge.next_slot(),
        bridge.expected_blockhash(),
        bridge.next_transaction_ordinal(),
        bridge.produced_blocks(),
        bridge.checked_transactions(),
        frontier.digest(),
    );
    assert!(bridge
        .advance_tick(&[ExternalBlockInput {
            slot: 20,
            value: &wrong
        }])
        .is_err());
    assert_eq!(
        (
            bridge.next_slot(),
            bridge.expected_blockhash(),
            bridge.next_transaction_ordinal(),
            bridge.produced_blocks(),
            bridge.checked_transactions(),
            frontier.digest()
        ),
        before
    );
    assert!(frontier.observe_genesis(&bridge).is_ok());
    s.commit_index_batch(
        &binding,
        &frozen_frontier_batch(&prefix, frontier.observe_genesis(&bridge).unwrap()),
    )
    .unwrap();
    let walking = s.external_origin_frontier(&binding).unwrap().unwrap();
    let tick = bridge
        .advance_tick(&[ExternalBlockInput {
            slot: 20,
            value: &block,
        }])
        .unwrap();
    assert_eq!(tick.chunks.len(), 1);
    s.commit_index_batch(
        &binding,
        &frozen_frontier_batch(&prefix, walking.observe_blocks(&tick.chunks).unwrap()),
    )
    .unwrap();
    let next = s.external_origin_frontier(&binding).unwrap().unwrap();
    assert_eq!(next.next_slot(), bridge.next_slot());
    assert_eq!(
        next.expected_block_hash(),
        Some(bridge.expected_blockhash())
    );
    assert_eq!(next.blocks_observed(), bridge.produced_blocks());
    assert_eq!(next.transactions_observed(), bridge.checked_transactions());
    assert_eq!(s.index_snapshot().unwrap(), prefix);
    assert!(
        frontier.observe_genesis(&bridge).is_err(),
        "a walked bridge cannot supply genesis progress"
    );
    assert_eq!(frontier.digest(), before.5);
}

fn frozen_frontier_batch(snapshot: &IndexSnapshot, update: ExternalFrontierUpdate) -> IndexBatch {
    IndexBatch {
        cursor: snapshot.cursor.clone(),
        watermark: snapshot.watermark,
        coverage: snapshot.coverage.clone(),
        census: snapshot.census.clone(),
        vaults: snapshot.vaults.clone(),
        external_frontier: Some(update),
        ..Default::default()
    }
}

#[test]
fn external_frontier_is_atomic_bounded_continuation_not_coverage_or_witness() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, mut proof, declaration) = external_fixture();
    s.migrate_index(&binding).unwrap();
    let before = s.index_snapshot().unwrap();
    let start = ExternalOriginFrontier::start(&binding, declaration, &proof, &before).unwrap();
    s.commit_index_batch(&binding, &frozen_frontier_batch(&before, start))
        .unwrap();
    let frontier = s.external_origin_frontier(&binding).unwrap().unwrap();
    assert_eq!(frontier.phase(), ExternalFrontierPhase::HashGenesis);
    assert!(serde_json::to_vec(&frontier).unwrap().len() <= 65_536);
    let hashing = frontier.advance_genesis(&mut proof).unwrap();
    s.commit_index_batch(&binding, &frozen_frontier_batch(&before, hashing))
        .unwrap();
    let frontier = s.external_origin_frontier(&binding).unwrap().unwrap();
    assert_eq!(frontier.phase(), ExternalFrontierPhase::WalkBlocks);
    assert_eq!(frontier.genesis_anchor(), Some(binding.genesis));
    assert_eq!(frontier.next_slot(), Some(12));
    assert_eq!(s.index_snapshot().unwrap(), before);
    assert!(!s.index_accounting().unwrap().availability.is_available());
    // Even a well-framed continuation must not admit a caller's forged completion.
    let forged = IndexBatch {
        watermark: 12,
        coverage: br#"{"complete":true,"origin_admitted":true,"as_of":"12"}"#.to_vec(),
        ..Default::default()
    };
    assert!(s.commit_index_batch(&binding, &forged).is_err());
    assert_eq!(s.index_snapshot().unwrap(), before);
}

fn external_chunk(
    slot: u64,
    hash: u8,
    parent: u64,
    previous: [u8; 32],
    total: u32,
) -> ExternalBlockChunk {
    ExternalBlockChunk {
        slot,
        block_hash: [hash; 32],
        parent_slot: parent,
        previous_block_hash: previous,
        raw_digest: [hash + 1; 32],
        transaction_count: total,
        first_ordinal: 0,
        next_ordinal: total,
        relevant_receipts: 0,
    }
}

fn walking_frontier(
    s: &mut Store,
    binding: &IndexBinding,
    proof: &mut flashpoint_keeper::indexer::origin_artifact::VerifiedExternalGenesis,
    declaration: ExternalOriginDeclaration,
) -> (IndexSnapshot, ExternalOriginFrontier) {
    s.migrate_index(binding).unwrap();
    let prefix = s.index_snapshot().unwrap();
    let start = ExternalOriginFrontier::start(binding, declaration, proof, &prefix).unwrap();
    s.commit_index_batch(binding, &frozen_frontier_batch(&prefix, start))
        .unwrap();
    let current = s.external_origin_frontier(binding).unwrap().unwrap();
    s.commit_index_batch(
        binding,
        &frozen_frontier_batch(&prefix, current.advance_genesis(proof).unwrap()),
    )
    .unwrap();
    (
        prefix,
        s.external_origin_frontier(binding).unwrap().unwrap(),
    )
}

#[test]
fn external_block_cap_resumes_ordinal_and_digest_drift_cannot_skip_tail() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, mut proof, declaration) = external_fixture();
    let (prefix, frontier) = walking_frontier(&mut s, &binding, &mut proof, declaration);
    let mut first = external_chunk(12, 21, 7, [31; 32], 201);
    first.next_ordinal = 100;
    let advance = frontier.observe_blocks(&[first.clone()]).unwrap();
    s.commit_index_batch(&binding, &frozen_frontier_batch(&prefix, advance))
        .unwrap();
    let persisted = s.external_origin_frontier(&binding).unwrap().unwrap();
    assert_eq!(persisted.next_slot(), Some(12));
    assert_eq!(persisted.partial_block().unwrap().next_ordinal(), 100);
    assert_eq!(persisted.blocks_observed(), 0);
    let mut tail = first.clone();
    tail.first_ordinal = 100;
    tail.next_ordinal = 201;
    let mut drift = tail.clone();
    drift.raw_digest = [99; 32];
    assert!(persisted.observe_blocks(&[drift]).is_err());
    let mut skipped = tail.clone();
    skipped.first_ordinal = 101;
    assert!(persisted.observe_blocks(&[skipped]).is_err());
    let before = persisted.digest();
    drop(s);
    let mut s = Store::open(&p.0).unwrap();
    let reopened = s.external_origin_frontier(&binding).unwrap().unwrap();
    assert_eq!(reopened.digest(), before);
    s.commit_index_batch(
        &binding,
        &frozen_frontier_batch(&prefix, reopened.observe_blocks(&[tail]).unwrap()),
    )
    .unwrap();
    let complete = s.external_origin_frontier(&binding).unwrap().unwrap();
    assert_eq!(complete.next_slot(), Some(7));
    assert_eq!(complete.expected_block_hash(), Some([31; 32]));
    assert!(complete.partial_block().is_none());
    assert_eq!(complete.blocks_observed(), 1);
    assert_eq!(complete.transactions_observed(), 201);
    assert_eq!(s.index_snapshot().unwrap(), prefix);
}

#[test]
fn external_walk_rejects_hash_gaps_order_budget_and_never_mints_complete() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, mut proof, declaration) = external_fixture();
    let (prefix, frontier) = walking_frontier(&mut s, &binding, &mut proof, declaration);
    let mut first = external_chunk(12, 21, 7, [31; 32], 1);
    let mut wrong = first.clone();
    wrong.block_hash = [22; 32];
    assert!(frontier.observe_blocks(&[wrong]).is_err());
    let mut wrong = first.clone();
    wrong.parent_slot = 12;
    assert!(frontier.observe_blocks(&[wrong]).is_err());
    let chain = [
        first.clone(),
        external_chunk(7, 31, 3, [41; 32], 0),
        external_chunk(3, 41, 1, [51; 32], 0),
        external_chunk(1, 51, 0, binding.genesis, 0),
    ];
    assert!(
        frontier.observe_blocks(&chain).is_err(),
        "four full blocks exceed one tick"
    );
    first.relevant_receipts = 101;
    first.transaction_count = 101;
    first.next_ordinal = 101;
    assert!(frontier.observe_blocks(&[first]).is_err());
    s.commit_index_batch(
        &binding,
        &frozen_frontier_batch(&prefix, frontier.observe_blocks(&chain[..3]).unwrap()),
    )
    .unwrap();
    let pending = s.external_origin_frontier(&binding).unwrap().unwrap();
    let mut wrong_boundary = chain[3].clone();
    wrong_boundary.previous_block_hash = [3; 32];
    assert!(pending.observe_blocks(&[wrong_boundary]).is_err());
    s.commit_index_batch(
        &binding,
        &frozen_frontier_batch(&prefix, pending.observe_blocks(&chain[3..]).unwrap()),
    )
    .unwrap();
    let finished = s.external_origin_frontier(&binding).unwrap().unwrap();
    assert_eq!(finished.phase(), ExternalFrontierPhase::AwaitingProof);
    assert_eq!(finished.next_slot(), None);
    assert_eq!(finished.blocks_observed(), 4);
    assert_eq!(s.index_snapshot().unwrap(), prefix);
    assert!(!s.index_accounting().unwrap().availability.is_available());
    assert!(finished.observe_blocks(&chain[..1]).is_err());
}

#[test]
fn external_frontier_rejects_stale_binding_source_drift_and_oversized_declaration() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, mut proof, declaration) = external_fixture();
    let (prefix, frontier) = walking_frontier(&mut s, &binding, &mut proof, declaration.clone());
    let first = frontier
        .observe_blocks(&[external_chunk(12, 21, 7, [31; 32], 1)])
        .unwrap();
    let stale = frontier
        .observe_blocks(&[external_chunk(12, 21, 8, [32; 32], 1)])
        .unwrap();
    s.commit_index_batch(&binding, &frozen_frontier_batch(&prefix, first))
        .unwrap();
    let before = s
        .external_origin_frontier(&binding)
        .unwrap()
        .unwrap()
        .digest();
    assert!(s
        .commit_index_batch(&binding, &frozen_frontier_batch(&prefix, stale))
        .is_err());
    let mut drift = declaration.clone();
    drift.runtime_digest = [99; 32];
    let restart = ExternalOriginFrontier::start(&binding, drift, &proof, &prefix).unwrap();
    assert!(s
        .commit_index_batch(&binding, &frozen_frontier_batch(&prefix, restart))
        .is_err());
    let mut other = binding.clone();
    other.manifest_digest = [99; 32];
    assert!(s.external_origin_frontier(&other).is_err());
    other = binding.clone();
    other.genesis = [99; 32];
    assert!(ExternalOriginFrontier::start(&other, declaration.clone(), &proof, &prefix).is_err());
    let mut too_big = declaration;
    too_big.bootstrap_locators = vec![too_big.bootstrap_locators[0].clone(); 1000];
    assert!(ExternalOriginFrontier::start(&binding, too_big, &proof, &prefix).is_err());
    assert_eq!(
        s.external_origin_frontier(&binding)
            .unwrap()
            .unwrap()
            .digest(),
        before
    );
}

#[test]
fn external_frontier_sql_abort_rolls_back_then_rebuild_preserves_continuation() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, mut proof, declaration) = external_fixture();
    let (prefix, frontier) = walking_frontier(&mut s, &binding, &mut proof, declaration);
    let update = frontier
        .observe_blocks(&[external_chunk(12, 21, 7, [31; 32], 1)])
        .unwrap();
    let c = Connection::open(&p.0).unwrap();
    c.execute_batch("CREATE TRIGGER frontier_abort BEFORE INSERT ON index_state WHEN NEW.key='external_origin_frontier' BEGIN SELECT RAISE(ABORT,'synthetic frontier failure'); END;").unwrap();
    assert!(s
        .commit_index_batch(&binding, &frozen_frontier_batch(&prefix, update.clone()))
        .is_err());
    assert_eq!(
        s.external_origin_frontier(&binding)
            .unwrap()
            .unwrap()
            .digest(),
        frontier.digest()
    );
    assert_eq!(s.index_snapshot().unwrap(), prefix);
    c.execute_batch("DROP TRIGGER frontier_abort").unwrap();
    s.commit_index_batch(&binding, &frozen_frontier_batch(&prefix, update))
        .unwrap();
    let after = s
        .external_origin_frontier(&binding)
        .unwrap()
        .unwrap()
        .digest();
    s.rebuild_index(&binding).unwrap();
    assert_eq!(
        s.external_origin_frontier(&binding)
            .unwrap()
            .unwrap()
            .digest(),
        after
    );
    assert_eq!(s.index_snapshot().unwrap(), prefix);
}

fn external_receipt(binding: &IndexBinding, ordinal: u32, seq: u64) -> ReceiptInput {
    let mut input = receipt((ordinal + 1) as u8, 12, seq, Commitment::Finalized);
    input.context.genesis = binding.genesis;
    input.context.program = binding.program;
    input.context.block_hash = Some([21; 32]);
    input.context.context_slot = Some(12);
    input.block_ordinal = ordinal;
    input.raw["transaction"]["message"]["accountKeys"][1] =
        json!(bs58::encode(binding.program).into_string());
    let authority = anchor_lang::prelude::Pubkey::find_program_address(
        &[b"__event_authority"],
        &binding.program.into(),
    )
    .0
    .to_bytes();
    input.raw["transaction"]["message"]["accountKeys"][2] =
        json!(bs58::encode(authority).into_string());
    input
}

#[test]
fn external_hundred_receipts_and_tail_commit_with_frontier_without_early_money() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, mut proof, declaration) = external_fixture();
    let (prefix, frontier) = walking_frontier(&mut s, &binding, &mut proof, declaration);
    let mut first = external_chunk(12, 21, 7, [31; 32], 101);
    first.next_ordinal = 100;
    first.relevant_receipts = 100;
    let update = frontier.observe_blocks(&[first.clone()]).unwrap();
    let mut b = frozen_frontier_batch(&prefix, update.clone());
    assert!(
        s.commit_index_batch(&binding, &b).is_err(),
        "claimed receipt count must match retained batch"
    );
    b.receipts = (0..100)
        .map(|n| external_receipt(&binding, n, u64::from(n) + 1))
        .collect();
    b.jobs = vec![IndexJob {
        id: [77; 32],
        slot: 12,
        resolved: false,
        finalized: true,
        payload: vec![77],
    }];
    s.commit_index_batch(&binding, &b).unwrap();
    let snap = s.index_snapshot().unwrap();
    assert_eq!(snap.watermark, 0);
    assert_eq!(snap.canonical_count, 100);
    assert_eq!(snap.jobs.len(), 1);
    assert!(!s.index_accounting().unwrap().availability.is_available());
    let frontier = s.external_origin_frontier(&binding).unwrap().unwrap();
    assert_eq!(frontier.relevant_receipts_observed(), 100);
    assert_eq!(frontier.partial_block().unwrap().next_ordinal(), 100);
    let mut tail = first;
    tail.first_ordinal = 100;
    tail.next_ordinal = 101;
    tail.relevant_receipts = 1;
    let mut b = frozen_frontier_batch(&snap, frontier.observe_blocks(&[tail]).unwrap());
    b.receipts = vec![external_receipt(&binding, 100, 101)];
    s.commit_index_batch(&binding, &b).unwrap();
    let snap = s.index_snapshot().unwrap();
    assert_eq!(snap.canonical_count, 101);
    assert_eq!(snap.watermark, 0);
    assert_eq!(
        s.external_origin_frontier(&binding)
            .unwrap()
            .unwrap()
            .relevant_receipts_observed(),
        101
    );
    assert!(!s.index_accounting().unwrap().availability.is_available());
}

#[test]
fn external_frontier_corrupt_version_binding_phase_and_ordinal_refuse_read_without_repair() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, mut proof, declaration) = external_fixture();
    let (prefix, frontier) = walking_frontier(&mut s, &binding, &mut proof, declaration);
    let mut chunk = external_chunk(12, 21, 7, [31; 32], 101);
    chunk.next_ordinal = 100;
    s.commit_index_batch(
        &binding,
        &frozen_frontier_batch(&prefix, frontier.observe_blocks(&[chunk]).unwrap()),
    )
    .unwrap();
    let c = Connection::open(&p.0).unwrap();
    let original: Vec<u8> = c
        .query_row(
            "SELECT value FROM index_state WHERE key='external_origin_frontier'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    for mutation in 0..4 {
        let mut wire: serde_json::Value = serde_json::from_slice(&original).unwrap();
        match mutation {
            0 => wire["version"] = json!(9),
            1 => wire["binding"]["manifest_digest"] = json!(vec![99; 32]),
            2 => wire["phase"] = json!("complete"),
            _ => wire["partial_block"]["next_ordinal"] = json!(102),
        }
        let changed = serde_json::to_vec(&wire).unwrap();
        c.execute(
            "UPDATE index_state SET value=?1 WHERE key='external_origin_frontier'",
            params![&changed],
        )
        .unwrap();
        assert!(
            s.external_origin_frontier(&binding).is_err(),
            "mutation {mutation}"
        );
        let retained: Vec<u8> = c
            .query_row(
                "SELECT value FROM index_state WHERE key='external_origin_frontier'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(retained, changed, "read refusal must never repair metadata");
    }
    c.execute(
        "UPDATE index_state SET value=?1 WHERE key='external_origin_frontier'",
        params![original],
    )
    .unwrap();
    assert!(s.external_origin_frontier(&binding).is_ok());
}

const RETENTION_ROWS: usize = 20_000;
const RETENTION_BYTES: usize = 64 * 1024 * 1024;

fn structural_candidate(
    store: &Store,
    fixture: &external_origin::ExternalOriginFixture,
    scan: &external_origin::ExternalOriginScan,
) -> flashpoint_keeper::store::Result<ExternalStructuralCandidate> {
    store.prepare_external_candidate(
        &fixture.binding,
        &scan.frontier,
        &scan.history,
        &fixture.profile,
        &fixture.admitted_profile,
        &fixture.census,
        &fixture.census_bytes,
        &fixture.vault_bytes,
    )
}

#[test]
fn external_structural_candidate_rebuilds_empty_market_money_without_activation() {
    let p = Scratch::new();
    let mut store = Store::open(&p.0).unwrap();
    let fixture = external_origin::fixture();
    let scan = fixture.scan(&mut store);
    let before = store.index_snapshot().unwrap();
    assert_eq!(before.watermark, 0);
    assert!(!store
        .index_accounting()
        .unwrap()
        .availability
        .is_available());
    let c = Connection::open(&p.0).unwrap();
    remember_index(&c);

    let candidate = structural_candidate(&store, &fixture, &scan).unwrap();
    assert_eq!(candidate.pinned_slot(), 20);
    assert_eq!(candidate.retained_count(), 5);
    assert_eq!(candidate.accounting().as_of, 20);
    assert!(candidate.accounting().availability.is_available());
    assert!(candidate.accounting().markets.is_empty());
    assert_eq!(candidate.accounting().subjects.len(), 1);
    assert_eq!(
        candidate
            .accounting()
            .subjects
            .get(&fixture.profile.bindings().config),
        Some(&1)
    );
    index_unchanged(&c);
    assert_eq!(store.index_snapshot().unwrap(), before);
    assert_eq!(
        store
            .external_origin_frontier(&fixture.binding)
            .unwrap()
            .unwrap()
            .digest(),
        scan.frontier.digest()
    );
    assert!(!store
        .index_accounting()
        .unwrap()
        .availability
        .is_available());
}

#[test]
fn external_structural_candidate_rejects_another_private_history_with_identical_pins() {
    let p = Scratch::new();
    let other = Scratch::new();
    let mut store = Store::open(&p.0).unwrap();
    let fixture = external_origin::fixture();
    let scan = fixture.scan(&mut store);
    let mut changed = external_origin::fixture();
    changed
        .blocks
        .iter_mut()
        .find(|(slot, _)| *slot == 12)
        .unwrap()
        .1["transactions"][0]["meta"]["logMessages"] = json!(["different observed archive"]);
    let mut other_store = Store::open(&other.0).unwrap();
    let foreign = changed.scan(&mut other_store);
    let c = Connection::open(&p.0).unwrap();
    remember_index(&c);
    assert!(store
        .prepare_external_candidate(
            &fixture.binding,
            &scan.frontier,
            &foreign.history,
            &fixture.profile,
            &fixture.admitted_profile,
            &fixture.census,
            &fixture.census_bytes,
            &fixture.vault_bytes,
        )
        .is_err());
    index_unchanged(&c);
}

#[test]
fn external_structural_candidate_rejects_current_profile_bank_census_and_vault_drift() {
    use flashpoint_keeper::reconcile::{prove_devnet_admission, DevnetProfile};
    let p = Scratch::new();
    let mut store = Store::open(&p.0).unwrap();
    let fixture = external_origin::fixture();
    let scan = fixture.scan(&mut store);
    let c = Connection::open(&p.0).unwrap();
    remember_index(&c);
    let mut bindings = fixture.profile.bindings().clone();
    bindings.roles.rent_refund_to = [97; 32];
    let changed_profile = DevnetProfile::new(bindings).unwrap();
    let mut newer = fixture.profile_snapshot.clone();
    newer.context_slot = 21;
    let changed_bank = prove_devnet_admission(
        &fixture.profile,
        fixture.binding.genesis,
        fixture.binding.abi_digest,
        scan.history.bootstrap().deploy().slot,
        20,
        &newer,
    )
    .unwrap();
    let mut changed_census = fixture.census.clone();
    changed_census.targets.clear();
    let mut changed_bytes = fixture.census_bytes.clone();
    changed_bytes.push(b' ');
    let mut missing_vaults = fixture.vault_snapshot.clone();
    missing_vaults.accounts[0] = None;
    let missing_vaults = flashpoint_keeper::indexer::reconcile::encode_vault_snapshot(
        &flashpoint_keeper::indexer::reconcile::vault_keys(&fixture.census).unwrap(),
        &missing_vaults,
    )
    .unwrap();
    let mut missing_space = fixture.vault_snapshot.clone();
    missing_space.accounts[0].as_mut().unwrap().space = None;
    let missing_space = flashpoint_keeper::indexer::reconcile::encode_vault_snapshot(
        &flashpoint_keeper::indexer::reconcile::vault_keys(&fixture.census).unwrap(),
        &missing_space,
    )
    .unwrap();
    for (profile, admitted, census, census_bytes, vaults) in [
        (
            &changed_profile,
            &fixture.admitted_profile,
            &fixture.census,
            fixture.census_bytes.as_slice(),
            fixture.vault_bytes.as_slice(),
        ),
        (
            &fixture.profile,
            &changed_bank,
            &fixture.census,
            fixture.census_bytes.as_slice(),
            fixture.vault_bytes.as_slice(),
        ),
        (
            &fixture.profile,
            &fixture.admitted_profile,
            &changed_census,
            fixture.census_bytes.as_slice(),
            fixture.vault_bytes.as_slice(),
        ),
        (
            &fixture.profile,
            &fixture.admitted_profile,
            &fixture.census,
            changed_bytes.as_slice(),
            fixture.vault_bytes.as_slice(),
        ),
        (
            &fixture.profile,
            &fixture.admitted_profile,
            &fixture.census,
            fixture.census_bytes.as_slice(),
            missing_vaults.as_slice(),
        ),
        (
            &fixture.profile,
            &fixture.admitted_profile,
            &fixture.census,
            fixture.census_bytes.as_slice(),
            missing_space.as_slice(),
        ),
    ] {
        assert!(store
            .prepare_external_candidate(
                &fixture.binding,
                &scan.frontier,
                &scan.history,
                profile,
                admitted,
                census,
                census_bytes,
                vaults,
            )
            .is_err());
        index_unchanged(&c);
    }
}

#[test]
fn external_structural_candidate_requires_current_binding_and_exact_awaiting_frontier() {
    let p = Scratch::new();
    let other = Scratch::new();
    let mut store = Store::open(&p.0).unwrap();
    let fixture = external_origin::fixture();
    let scan = fixture.scan(&mut store);
    let c = Connection::open(&p.0).unwrap();
    remember_index(&c);
    let mut changed = fixture.binding.clone();
    changed.manifest_digest = [99; 32];
    assert!(store
        .prepare_external_candidate(
            &changed,
            &scan.frontier,
            &scan.history,
            &fixture.profile,
            &fixture.admitted_profile,
            &fixture.census,
            &fixture.census_bytes,
            &fixture.vault_bytes,
        )
        .is_err());
    index_unchanged(&c);
    let mut other_store = Store::open(&other.0).unwrap();
    other_store.migrate_index(&fixture.binding).unwrap();
    let prefix = other_store.index_snapshot().unwrap();
    let start = ExternalOriginFrontier::start(
        &fixture.binding,
        fixture.frontier_declaration.clone(),
        &fixture.native,
        &prefix,
    )
    .unwrap();
    other_store
        .commit_index_batch(&fixture.binding, &frozen_frontier_batch(&prefix, start))
        .unwrap();
    let early = other_store
        .external_origin_frontier(&fixture.binding)
        .unwrap()
        .unwrap();
    assert!(store
        .prepare_external_candidate(
            &fixture.binding,
            &early,
            &scan.history,
            &fixture.profile,
            &fixture.admitted_profile,
            &fixture.census,
            &fixture.census_bytes,
            &fixture.vault_bytes,
        )
        .is_err());
    index_unchanged(&c);
    // This stored state remains structurally valid, but has a stale transcript count.
    drop(c);
    tamper(&p, "external_origin_frontier", |v| {
        v["transactions_observed"] = json!("6");
    });
    let c = Connection::open(&p.0).unwrap();
    remember_index(&c);
    let current = store
        .external_origin_frontier(&fixture.binding)
        .unwrap()
        .unwrap();
    assert!(structural_candidate(&store, &fixture, &scan).is_err());
    assert!(store
        .prepare_external_candidate(
            &fixture.binding,
            &current,
            &scan.history,
            &fixture.profile,
            &fixture.admitted_profile,
            &fixture.census,
            &fixture.census_bytes,
            &fixture.vault_bytes,
        )
        .is_err());
    index_unchanged(&c);
}

#[test]
fn external_structural_candidate_rejects_retained_count_and_raw_transcript_drift() {
    for missing in [false, true] {
        let p = Scratch::new();
        let mut store = Store::open(&p.0).unwrap();
        let fixture = external_origin::fixture();
        let scan = fixture.scan(&mut store);
        tamper(&p, "receipts", |v| {
            if missing {
                v.as_array_mut().unwrap().pop();
            } else {
                v[0]["raw"]["meta"]["logMessages"] = json!(["tampered persisted observation"]);
                v[0]["raw_digest"] =
                    json!(digest_bytes(&serde_json::to_vec(&v[0]["raw"]).unwrap()));
            }
        });
        store.rebuild_index(&fixture.binding).unwrap();
        let c = Connection::open(&p.0).unwrap();
        remember_index(&c);
        assert!(structural_candidate(&store, &fixture, &scan).is_err());
        index_unchanged(&c);
    }
}

#[test]
fn external_structural_candidate_keeps_capacity_refusal_read_only() {
    let p = Scratch::new();
    let mut store = Store::open(&p.0).unwrap();
    let fixture = external_origin::fixture();
    let scan = fixture.scan(&mut store);
    let c = Connection::open(&p.0).unwrap();
    c.execute(
        "UPDATE index_state SET value=zeroblob(?1) WHERE key='receipts'",
        [RETENTION_BYTES as i64 + 1],
    )
    .unwrap();
    remember_index(&c);
    assert_eq!(
        structural_candidate(&store, &fixture, &scan)
            .unwrap_err()
            .to_string(),
        "retained receipt byte bound"
    );
    index_unchanged(&c);
}

fn capacity_bridge(pinned_slot: u64) -> flashpoint_keeper::indexer::history::ExternalArchiveBridge {
    use flashpoint_keeper::indexer::history::{ExternalArchiveBridge, OriginProof};
    let fixture = external_origin::fixture();
    let mut manifest = fixture.manifest;
    let OriginProof::ExternalArchiveGenesis { declaration, .. } = &mut manifest.proof else {
        unreachable!()
    };
    declaration.pinned_slot = pinned_slot;
    declaration.pinned_blockhash = [pinned_slot as u8; 32];
    let mut bridge = ExternalArchiveBridge::from_manifest(&manifest, fixture.native).unwrap();
    assert!(bridge.advance_genesis().unwrap());
    bridge
}

#[test]
fn live_external_bridge_retained_row_boundary_refuses_next_tick_without_progress() {
    use flashpoint_keeper::indexer::history::{ExternalArchiveError, ExternalBlockInput};
    let fixture = external_origin::fixture();
    let template = &fixture
        .blocks
        .iter()
        .find(|(slot, _)| *slot == 10)
        .unwrap()
        .1["transactions"][0];
    let mut bridge = capacity_bridge(1000);
    for tick in 0..200u64 {
        let slot = 1000 - tick;
        let rows: Vec<_> = (0..100u32)
            .map(|ordinal| {
                let mut raw = template.clone();
                let mut signature = [7; 64];
                signature[..8].copy_from_slice(&(tick * 100 + u64::from(ordinal)).to_be_bytes());
                raw["transaction"]["signatures"][0] = json!(bs58::encode(signature).into_string());
                raw
            })
            .collect();
        let block = external_origin::archive::block(slot, slot - 1, [(slot - 1) as u8; 32], rows);
        assert_eq!(
            bridge
                .advance_tick(&[ExternalBlockInput {
                    slot,
                    value: &block
                }])
                .unwrap()
                .transactions
                .len(),
            100
        );
    }
    assert_eq!(bridge.checked_transactions(), 20_000);
    assert_eq!(bridge.produced_blocks(), 200);
    let before = (
        bridge.next_slot(),
        bridge.expected_blockhash(),
        bridge.next_transaction_ordinal(),
        bridge.partial_block_digest(),
    );
    let block =
        external_origin::archive::block(800, 799, [799u64 as u8; 32], vec![template.clone()]);
    assert_eq!(
        bridge
            .advance_tick(&[ExternalBlockInput {
                slot: 800,
                value: &block
            }])
            .unwrap_err(),
        ExternalArchiveError::Limit
    );
    assert_eq!(
        (
            bridge.next_slot(),
            bridge.expected_blockhash(),
            bridge.next_transaction_ordinal(),
            bridge.partial_block_digest()
        ),
        before
    );
    assert_eq!(bridge.checked_transactions(), 20_000);
    assert_eq!(bridge.produced_blocks(), 200);
}

#[test]
fn live_external_bridge_retained_byte_overflow_refuses_without_progress() {
    use flashpoint_keeper::indexer::history::{ExternalArchiveError, ExternalBlockInput};
    let fixture = external_origin::fixture();
    let mut template = fixture
        .blocks
        .iter()
        .find(|(slot, _)| *slot == 10)
        .unwrap()
        .1["transactions"][0]
        .clone();
    template["meta"]["logMessages"] = json!(["x".repeat(7 * 1024 * 1024)]);
    let mut bridge = capacity_bridge(100);
    // Nine canonical 7MiB observations fit; the tenth exceeds the existing
    // 64MiB aggregate limit although every individual block remains under 8MiB.
    for slot in (92..=100).rev() {
        let block = external_origin::archive::block(
            slot,
            slot - 1,
            [(slot - 1) as u8; 32],
            vec![template.clone()],
        );
        assert_eq!(
            bridge
                .advance_tick(&[ExternalBlockInput {
                    slot,
                    value: &block
                }])
                .unwrap()
                .transactions
                .len(),
            1
        );
    }
    assert_eq!(bridge.checked_transactions(), 9);
    let before = (
        bridge.next_slot(),
        bridge.expected_blockhash(),
        bridge.next_transaction_ordinal(),
        bridge.partial_block_digest(),
    );
    let block = external_origin::archive::block(91, 90, [90; 32], vec![template]);
    assert_eq!(
        bridge
            .advance_tick(&[ExternalBlockInput {
                slot: 91,
                value: &block
            }])
            .unwrap_err(),
        ExternalArchiveError::Limit
    );
    assert_eq!(
        (
            bridge.next_slot(),
            bridge.expected_blockhash(),
            bridge.next_transaction_ordinal(),
            bridge.partial_block_digest()
        ),
        before
    );
    assert_eq!(bridge.checked_transactions(), 9);
    assert_eq!(bridge.produced_blocks(), 9);
}

fn retention_receipt(binding: &IndexBinding, ordinal: u32) -> StoredReceipt {
    let mut signature = [3; 64];
    signature[..4].copy_from_slice(&ordinal.to_le_bytes());
    let raw = json!({
        "version":"legacy", "slot":12, "blockTime":null,
        "transaction":{
            "signatures":[bs58::encode(signature).into_string()],
            "message":{
                "header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":0},
                "accountKeys":[bs58::encode([1;32]).into_string()],
                "recentBlockhash":bs58::encode([4;32]).into_string(), "instructions":[]
            }
        },
        "meta":{"err":null,"innerInstructions":[]}
    });
    StoredReceipt {
        genesis: binding.genesis,
        program: binding.program,
        signature: signature.to_vec(),
        slot: 12,
        block_hash: [21; 32],
        context_slot: 12,
        finalized: true,
        raw_digest: digest_bytes(&serde_json::to_vec(&raw).unwrap()),
        raw,
        block_ordinal: ordinal,
    }
}

fn retain_fixture(c: &Connection, rows: &[StoredReceipt]) {
    c.execute(
        "UPDATE index_state SET value=?1 WHERE key='receipts'",
        [serde_json::to_vec(rows).unwrap()],
    )
    .unwrap();
}

fn remember_index(c: &Connection) {
    c.execute_batch("CREATE TEMP TABLE retention_before AS SELECT key,value FROM index_state;")
        .unwrap();
}

fn index_unchanged(c: &Connection) {
    for sql in [
        "SELECT count(*) FROM (SELECT key,value FROM index_state EXCEPT SELECT key,value FROM retention_before)",
        "SELECT count(*) FROM (SELECT key,value FROM retention_before EXCEPT SELECT key,value FROM index_state)",
    ] {
        assert_eq!(c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }
}

#[test]
fn retained_row_overflow_refuses_before_projection_without_repair() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let binding = binding();
    s.migrate_index(&binding).unwrap();
    let c = Connection::open(&p.0).unwrap();
    let rows: Vec<_> = (0..=RETENTION_ROWS)
        .map(|n| retention_receipt(&binding, n as u32))
        .collect();
    retain_fixture(&c, &rows);
    remember_index(&c);
    assert_eq!(
        s.index_snapshot().unwrap_err().to_string(),
        "retained receipt row bound"
    );
    assert_eq!(
        s.rebuild_index(&binding).unwrap_err().to_string(),
        "retained receipt row bound"
    );
    index_unchanged(&c);
}

#[test]
fn stored_receipt_byte_boundary_and_oversize_are_checked_before_json() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let binding = binding();
    s.migrate_index(&binding).unwrap();
    let c = Connection::open(&p.0).unwrap();
    // Whitespace exercises the inclusive persisted-BLOB boundary independently
    // of canonical receipt size; this is still the empty aggregate.
    let mut boundary = b"[]".to_vec();
    boundary.resize(RETENTION_BYTES, b' ');
    c.execute(
        "UPDATE index_state SET value=?1 WHERE key='receipts'",
        [&boundary],
    )
    .unwrap();
    drop(boundary);
    assert_eq!(s.index_snapshot().unwrap().canonical_count, 0);
    c.execute(
        "UPDATE index_state SET value=zeroblob(?1) WHERE key='receipts'",
        [RETENTION_BYTES as i64 + 1],
    )
    .unwrap();
    remember_index(&c);
    for result in [
        s.index_snapshot().map(|_| ()),
        s.rebuild_index(&binding),
        s.commit_index_batch(&binding, &IndexBatch::default()),
    ] {
        assert_eq!(
            result.unwrap_err().to_string(),
            "retained receipt byte bound"
        );
    }
    index_unchanged(&c);
}

#[test]
fn retained_row_overflow_preflight_preserves_every_frontier_document() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, mut proof, declaration) = external_fixture();
    let (prefix, frontier) = walking_frontier(&mut s, &binding, &mut proof, declaration);
    let c = Connection::open(&p.0).unwrap();
    let rows: Vec<_> = (1..=RETENTION_ROWS)
        .map(|n| retention_receipt(&binding, n as u32))
        .collect();
    retain_fixture(&c, &rows);
    // The projection is deliberately not rebuilt: capacity refusal must happen
    // before expensive history replay, and must never repair or evict source.
    let mut chunk = external_chunk(12, 21, 7, [31; 32], 2);
    chunk.next_ordinal = 1;
    chunk.relevant_receipts = 1;
    let mut b = frozen_frontier_batch(&prefix, frontier.observe_blocks(&[chunk]).unwrap());
    b.receipts = vec![external_receipt(&binding, 0, 1)];
    remember_index(&c);
    assert_eq!(
        s.commit_index_batch(&binding, &b).unwrap_err().to_string(),
        "retained receipt row bound"
    );
    index_unchanged(&c);
}

#[test]
fn bounded_retention_preserves_small_exact_duplicate_idempotency() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let binding = binding();
    s.migrate_index(&binding).unwrap();
    let b = batch(receipt(1, 42, 1, Commitment::Finalized));
    s.commit_index_batch(&binding, &b).unwrap();
    let c = Connection::open(&p.0).unwrap();
    remember_index(&c);
    s.commit_index_batch(&binding, &b).unwrap();
    index_unchanged(&c);
}

#[test]
fn incoming_canonical_receipt_byte_overflow_rolls_back_frontier_and_prefix() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    let (binding, mut proof, declaration) = external_fixture();
    let (prefix, frontier) = walking_frontier(&mut s, &binding, &mut proof, declaration);
    let mut chunk = external_chunk(12, 21, 7, [31; 32], 2);
    chunk.next_ordinal = 1;
    chunk.relevant_receipts = 1;
    let mut b = frozen_frontier_batch(&prefix, frontier.observe_blocks(&[chunk]).unwrap());
    let mut input = external_receipt(&binding, 0, 1);
    input.raw["meta"]["logMessages"] = json!(["x".repeat(RETENTION_BYTES)]);
    b.receipts = vec![input];
    b.jobs = vec![IndexJob {
        id: [79; 32],
        slot: 12,
        resolved: false,
        finalized: true,
        payload: vec![79],
    }];
    let c = Connection::open(&p.0).unwrap();
    remember_index(&c);
    assert_eq!(
        s.commit_index_batch(&binding, &b).unwrap_err().to_string(),
        "retained receipt byte bound"
    );
    index_unchanged(&c);
}

#[test]
fn failed_and_successful_generic_store_binding_controls() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    for failed in [false, true] {
        let mut r = receipt(if failed { 2 } else { 1 }, 42, 1, Commitment::Finalized);
        if failed {
            r.raw["meta"]["err"] = json!({"UnknownFutureError":{"private":"do not expose"}});
        }
        let before = s.index_snapshot().unwrap();
        for wrong_genesis in [true, false] {
            let mut bad = r.clone();
            if wrong_genesis {
                bad.context.genesis[0] ^= 1;
            } else {
                bad.context.program[0] ^= 1;
            }
            assert!(s.commit_index_batch(&binding(), &batch(bad)).is_err());
            assert_eq!(s.index_snapshot().unwrap(), before);
        }
        s.commit_index_batch(&binding(), &batch(r)).unwrap();
    }
    let snapshot = s.index_snapshot().unwrap();
    assert_eq!(snapshot.canonical_count, 2);
    assert_eq!(snapshot.events.len(), 1);
    assert_eq!(snapshot.binding.as_ref().unwrap().program, [2; 32]);
    assert!(!s.index_accounting().unwrap().availability.is_available());
}
#[test]
fn finalized_success_failed_conflict_rolls_back_all_cells_and_rebuild_preserves_raw() {
    let p = Scratch::new();
    let mut s = Store::open(&p.0).unwrap();
    s.migrate_index(&binding()).unwrap();
    let r = receipt(1, 42, 1, Commitment::Finalized);
    s.commit_index_batch(&binding(), &batch(r.clone())).unwrap();
    let cells = || {
        let c = Connection::open(&p.0).unwrap();
        let mut stmt = c
            .prepare("SELECT key,value FROM index_state ORDER BY key")
            .unwrap();
        stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect::<Vec<_>>()
    };
    let before = cells();
    s.commit_index_batch(&binding(), &batch(r.clone())).unwrap();
    assert_eq!(cells(), before);
    let mut conflict = r.clone();
    conflict.raw["meta"]["err"] = json!({"InstructionError":[0,{"Custom":7}]});
    let bad = IndexBatch {
        receipts: vec![receipt(3, 43, 2, Commitment::Finalized), conflict],
        cursor: vec![99],
        watermark: 43,
        ..Default::default()
    };
    assert!(s.commit_index_batch(&binding(), &bad).is_err());
    assert_eq!(cells(), before);
    let mut failed = receipt(2, 42, 2, Commitment::Finalized);
    failed.raw["meta"]["err"] = json!({"InstructionError":[0,{"Custom":7}]});
    s.commit_index_batch(&binding(), &batch(failed.clone()))
        .unwrap();
    let with_failed = cells();
    s.commit_index_batch(&binding(), &batch(failed.clone()))
        .unwrap();
    assert_eq!(cells(), with_failed);
    failed.raw["meta"]["err"] = serde_json::Value::Null;
    let failed_conflict = batch(failed);
    assert!(s.commit_index_batch(&binding(), &failed_conflict).is_err());
    assert_eq!(cells(), with_failed);
    drop(s);
    let mut s = Store::open(&p.0).unwrap();
    assert_eq!(cells(), with_failed);
    s.rebuild_index(&binding()).unwrap();
    assert_eq!(cells(), with_failed);
    assert!(s.commit_index_batch(&binding(), &bad).is_err());
    assert_eq!(
        cells(),
        with_failed,
        "restarted successful/failed conflict changed durable cells"
    );
    assert!(s.commit_index_batch(&binding(), &failed_conflict).is_err());
    assert_eq!(
        cells(),
        with_failed,
        "restarted failed/successful conflict changed durable cells"
    );
}
