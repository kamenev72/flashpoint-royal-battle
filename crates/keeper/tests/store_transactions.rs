use flashpoint_keeper::store::{
    decode_u128, decode_u64, digest_bytes, encode_u128, encode_u64, ApplyEffects, FeedbackEffects,
    FinalizedFeedback, IntentDraft, NormalizedRevision, Observation, RevisionKey, SignedSubmission,
    SourceAnchor, SourceEligibility, Store, TransportState,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "fp002-store-{}-{}",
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
fn revision(seq: u64, action: u64, value: u8) -> NormalizedRevision {
    let normalized = vec![1, value];
    NormalizedRevision {
        key: RevisionKey {
            source: 1,
            fixture: u64::MAX,
            seq,
        },
        action_id: action,
        codec_version: 1,
        digest: digest_bytes(&normalized),
        normalized,
    }
}
fn effects(value: u8) -> ApplyEffects {
    ApplyEffects {
        projection: vec![value],
        intents: vec![IntentDraft {
            id: [value; 32],
            command: vec![2, value],
            causal_digest: [value; 32],
        }],
        quarantine: vec![],
    }
}
fn packet(value: u8) -> SignedSubmission {
    SignedSubmission {
        bytes: vec![value; 32],
        signature: [value; 64],
        blockhash: [value; 32],
        last_valid_block_height: u64::MAX,
        context_slot: u64::MAX - 1,
    }
}

fn feedback(store: &Store, slot: u64, snapshot: u8) -> FinalizedFeedback {
    let projection = store.projection(1, u64::MAX).unwrap().unwrap();
    FinalizedFeedback {
        genesis: [1; 32],
        program: [2; 32],
        source_anchor: SourceAnchor {
            cursor: projection.cursor,
            projection_digest: projection.digest,
        },
        context_slot: slot,
        snapshot: vec![snapshot],
        snapshot_digest: digest_bytes(&[snapshot]),
    }
}
fn feedback_effects(value: u8) -> FeedbackEffects {
    FeedbackEffects {
        overlay: vec![value],
        overlay_digest: digest_bytes(&[value]),
        intents: vec![],
        quarantine: vec![],
        observations: vec![],
    }
}
fn feedback_store(scratch: &Scratch) -> Store {
    let mut store = Store::open(scratch.db()).unwrap();
    store.bind_chain([1; 32], [2; 32]).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    store
}

#[test]
fn feedback_atomically_records_observation_overlay_and_followup_without_native_counters() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    let native = store.projection(1, u64::MAX).unwrap().unwrap();
    store.persist_signed([1; 32], &packet(7)).unwrap();
    store.begin_attempt([1; 32]).unwrap();
    let basis = feedback(&store, u64::MAX, 8);
    assert!(store
        .apply_chain_feedback(&basis, |context| {
            assert_eq!(context.projection, &native);
            assert!(context.previous.is_none());
            assert_eq!(context.intents.len(), 1);
            assert_eq!(context.intents[0].transport, TransportState::Unknown);
            let mut next = feedback_effects(8);
            next.intents = effects(2).intents;
            next.observations.push((
                [1; 32],
                Observation::FinalizedAccountsSatisfied {
                    context_slot: u64::MAX,
                },
            ));
            Ok(next)
        })
        .unwrap());
    assert_eq!(store.projection(1, u64::MAX).unwrap().unwrap(), native);
    assert_eq!(
        store.revisions(1, u64::MAX).unwrap(),
        vec![revision(1, 99, 1)]
    );
    let original = store.intent([1; 32]).unwrap().unwrap();
    assert_eq!(original.transport, TransportState::Unknown);
    assert!(original.finalized_accounts_satisfied);
    assert_eq!(original.signed, Some(packet(7)));
    assert_eq!(
        store.intent([2; 32]).unwrap().unwrap().source_revision,
        native.cursor
    );
    let overlay = store.runtime_overlay(1, u64::MAX).unwrap().unwrap();
    assert_eq!(overlay.basis, basis);
    assert_eq!(overlay.bytes, vec![8]);
    assert!(overlay.is_anchored_to(&native));
    drop(store);
    let reopened = Store::open(scratch.db()).unwrap();
    assert_eq!(
        reopened.runtime_overlay(1, u64::MAX).unwrap(),
        Some(overlay)
    );
    assert_eq!(reopened.context_floor().unwrap(), u64::MAX);
}

#[test]
fn feedback_refuses_stale_source_digest_chain_slot_and_invalid_snapshot_before_callback() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    store.advance_context_floor(50).unwrap();
    let valid = feedback(&store, 50, 8);
    for changed in 0..7 {
        let mut basis = valid.clone();
        match changed {
            0 => basis.source_anchor.cursor.seq = 0,
            1 => basis.source_anchor.projection_digest[0] ^= 1,
            2 => basis.genesis[0] ^= 1,
            3 => basis.program[0] ^= 1,
            4 => basis.context_slot = 49,
            5 => basis.snapshot_digest[0] ^= 1,
            _ => basis.source_anchor.cursor.fixture = 9,
        }
        assert!(store
            .apply_chain_feedback(&basis, |_| panic!("invalid basis reached callback"))
            .is_err());
    }
    assert!(store.runtime_overlay(1, u64::MAX).unwrap().is_none());
    assert_eq!(store.context_floor().unwrap(), 50);
}

#[test]
fn feedback_requires_preexisting_chain_binding() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    let basis = feedback(&store, 1, 8);
    assert!(store
        .apply_chain_feedback(&basis, |_| panic!("unbound feedback callback"))
        .is_err());
}

#[test]
fn feedback_duplicate_is_noop_but_conflicting_same_slot_snapshot_is_refused() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    let basis = feedback(&store, 50, 8);
    store
        .apply_chain_feedback(&basis, |_| Ok(feedback_effects(8)))
        .unwrap();
    assert!(!store
        .apply_chain_feedback(&basis, |_| panic!("duplicate planner"))
        .unwrap());
    let conflict = feedback(&store, 50, 9);
    assert!(store
        .apply_chain_feedback(&conflict, |_| panic!("conflicting planner"))
        .is_err());
    store.advance_context_floor(51).unwrap();
    assert!(store
        .apply_chain_feedback(&basis, |_| panic!("old duplicate bypassed floor"))
        .is_err());
    assert_eq!(
        store.runtime_overlay(1, u64::MAX).unwrap().unwrap().basis,
        basis
    );
}

#[test]
fn feedback_new_slot_same_state_invokes_planner_without_duplicate_operation() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    for slot in [50, 51] {
        let basis = feedback(&store, slot, 8);
        store
            .apply_chain_feedback(&basis, |context| {
                assert_eq!(context.previous.is_some(), slot == 51);
                let mut next = feedback_effects(8);
                next.intents = effects(2).intents;
                Ok(next)
            })
            .unwrap();
    }
    assert_eq!(store.eligible_intents().unwrap().len(), 2);
    assert_eq!(
        store
            .runtime_overlay(1, u64::MAX)
            .unwrap()
            .unwrap()
            .basis
            .context_slot,
        51
    );
}

#[test]
fn feedback_conflicting_intent_rolls_back_overlay_floor_quarantine_and_observation() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    store.persist_signed([1; 32], &packet(7)).unwrap();
    store.begin_attempt([1; 32]).unwrap();
    let before = store.intent([1; 32]).unwrap().unwrap();
    let basis = feedback(&store, u64::MAX, 8);
    assert!(store
        .apply_chain_feedback(&basis, |_| {
            let mut next = feedback_effects(8);
            next.quarantine.push([1; 32]);
            next.observations.push((
                [1; 32],
                Observation::FinalizedAccountsSatisfied {
                    context_slot: u64::MAX,
                },
            ));
            next.intents = effects(1).intents;
            next.intents[0].command.push(9);
            Ok(next)
        })
        .is_err());
    assert_eq!(store.intent([1; 32]).unwrap().unwrap(), before);
    assert_eq!(store.context_floor().unwrap(), u64::MAX - 1);
    assert!(store.runtime_overlay(1, u64::MAX).unwrap().is_none());
}

#[test]
fn feedback_terminal_observation_conflict_rolls_back_all_effects() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    store.persist_signed([1; 32], &packet(7)).unwrap();
    store.begin_attempt([1; 32]).unwrap();
    store
        .record_observation(
            [1; 32],
            Observation::FinalizedError {
                context_slot: u64::MAX - 1,
                error: "synthetic failure".into(),
            },
        )
        .unwrap();
    let before = store.intent([1; 32]).unwrap().unwrap();
    let basis = feedback(&store, u64::MAX, 8);
    assert!(store
        .apply_chain_feedback(&basis, |_| {
            let mut next = feedback_effects(8);
            next.intents = effects(2).intents;
            next.observations.push((
                [1; 32],
                Observation::FinalizedSuccess {
                    context_slot: u64::MAX,
                },
            ));
            Ok(next)
        })
        .is_err());
    assert_eq!(store.intent([1; 32]).unwrap().unwrap(), before);
    assert!(store.intent([2; 32]).unwrap().is_none());
    assert!(store.runtime_overlay(1, u64::MAX).unwrap().is_none());
    assert_eq!(store.context_floor().unwrap(), u64::MAX - 1);
}

#[test]
fn feedback_preserves_unknown_signed_packet_through_quarantine() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    store.persist_signed([1; 32], &packet(7)).unwrap();
    store.begin_attempt([1; 32]).unwrap();
    let basis = feedback(&store, u64::MAX, 8);
    store
        .apply_chain_feedback(&basis, |_| {
            let mut next = feedback_effects(8);
            next.quarantine.push([1; 32]);
            Ok(next)
        })
        .unwrap();
    let intent = store.intent([1; 32]).unwrap().unwrap();
    assert_eq!(intent.signed, Some(packet(7)));
    assert_eq!(intent.transport, TransportState::Unknown);
    assert!(intent.attempted);
    assert!(!intent.finalized_accounts_satisfied);
    assert!(matches!(
        intent.eligibility,
        SourceEligibility::Quarantined { .. }
    ));
    assert!(store.begin_attempt([1; 32]).is_err());
}

#[test]
fn feedback_callback_error_bad_overlay_digest_and_foreign_observation_are_atomic() {
    for case in 0..4 {
        let scratch = Scratch::new();
        let mut store = feedback_store(&scratch);
        let mut foreign = revision(1, 99, 3);
        foreign.key.source = 2;
        store.apply_event(&foreign, |_| Ok(effects(3))).unwrap();
        let mut signed = packet(7);
        signed.context_slot = 40;
        store.persist_signed([3; 32], &signed).unwrap();
        store.begin_attempt([3; 32]).unwrap();
        let before = store.intent([3; 32]).unwrap().unwrap();
        let basis = feedback(&store, 50, 8);
        assert!(store
            .apply_chain_feedback(&basis, |context| {
                assert_eq!(context.intents.len(), 1);
                if case == 0 {
                    return Err("synthetic callback failure".into());
                }
                let mut next = feedback_effects(8);
                next.intents = effects(2).intents;
                match case {
                    1 => next.overlay_digest[0] ^= 1,
                    2 => next
                        .observations
                        .push(([3; 32], Observation::NullStatus { context_slot: 50 })),
                    _ => next
                        .observations
                        .push(([1; 32], Observation::NullStatus { context_slot: 49 })),
                }
                Ok(next)
            })
            .is_err());
        assert_eq!(store.intent([3; 32]).unwrap().unwrap(), before);
        assert!(store.intent([2; 32]).unwrap().is_none());
        assert!(store.runtime_overlay(1, u64::MAX).unwrap().is_none());
        assert_eq!(store.context_floor().unwrap(), 40);
    }
}

#[test]
fn feedback_rebuild_preserves_overlay_with_explicit_stale_anchor() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    let basis = feedback(&store, 50, 8);
    store
        .apply_chain_feedback(&basis, |_| Ok(feedback_effects(8)))
        .unwrap();
    let overlay = store.runtime_overlay(1, u64::MAX).unwrap().unwrap();
    store
        .rebuild_projection(1, u64::MAX, |_, _| {
            let mut rebuilt = effects(1);
            rebuilt.projection = vec![9];
            Ok(rebuilt)
        })
        .unwrap();
    assert_eq!(
        store.runtime_overlay(1, u64::MAX).unwrap(),
        Some(overlay.clone())
    );
    assert!(!overlay.is_anchored_to(&store.projection(1, u64::MAX).unwrap().unwrap()));
    assert!(store
        .apply_chain_feedback(&basis, |_| panic!("stale rebuild anchor callback"))
        .is_err());
    drop(store);
    let reopened = Store::open(scratch.db()).unwrap();
    assert_eq!(
        reopened.runtime_overlay(1, u64::MAX).unwrap(),
        Some(overlay)
    );
}

#[test]
fn feedback_overlay_previous_source_cursor_is_valid_but_needs_reanchor() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    let basis = feedback(&store, 50, 8);
    store
        .apply_chain_feedback(&basis, |_| Ok(feedback_effects(8)))
        .unwrap();
    store
        .apply_event(&revision(2, 99, 2), |_| Ok(effects(2)))
        .unwrap();
    let overlay = store.runtime_overlay(1, u64::MAX).unwrap().unwrap();
    assert!(!overlay.is_anchored_to(&store.projection(1, u64::MAX).unwrap().unwrap()));
    assert!(store
        .apply_chain_feedback(&basis, |_| panic!("stale source callback"))
        .is_err());
    drop(store);
    let mut reopened = Store::open(scratch.db()).unwrap();
    let fresh = feedback(&reopened, 51, 8);
    reopened
        .apply_chain_feedback(&fresh, |context| {
            assert_eq!(context.previous, Some(&overlay));
            Ok(feedback_effects(9))
        })
        .unwrap();
}

#[test]
fn feedback_source_fault_is_supplied_without_healing_or_fabricating_revision() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    let basis = feedback(&store, 50, 8);
    store
        .apply_chain_feedback(&basis, |_| Ok(feedback_effects(8)))
        .unwrap();
    store
        .latch_source_fault(1, u64::MAX, [9; 32], None)
        .unwrap();
    assert!(store
        .apply_chain_feedback(&basis, |context| {
            assert_eq!(context.source_fault, Some([9; 32]));
            assert_eq!(context.previous.unwrap().source_fault, None);
            let mut next = feedback_effects(9);
            next.quarantine.push([1; 32]);
            next.intents = effects(2).intents; // Synthetic caller-selected safety command.
            Ok(next)
        })
        .unwrap());
    assert!(!store
        .apply_chain_feedback(&basis, |_| panic!("duplicate fault planner"))
        .unwrap());
    assert_eq!(store.source_fault(1, u64::MAX).unwrap(), Some([9; 32]));
    assert_eq!(
        store.revisions(1, u64::MAX).unwrap(),
        vec![revision(1, 99, 1)]
    );
    assert_eq!(
        store
            .runtime_overlay(1, u64::MAX)
            .unwrap()
            .unwrap()
            .source_fault,
        Some([9; 32])
    );
    assert!(store
        .apply_event(&revision(2, 99, 2), |_| panic!("healed source"))
        .is_err());
}

#[test]
fn feedback_overlay_digest_tamper_is_refused_on_getter_and_reopen() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    let basis = feedback(&store, 50, 8);
    store
        .apply_chain_feedback(&basis, |_| Ok(feedback_effects(8)))
        .unwrap();
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    let mut bytes: Vec<u8> = conn
        .query_row(
            "SELECT value FROM meta WHERE key LIKE 'runtime_overlay:%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key LIKE 'runtime_overlay:%'",
        [bytes],
    )
    .unwrap();
    drop(conn);
    assert!(store.runtime_overlay(1, u64::MAX).is_err());
    drop(store);
    assert!(Store::open(scratch.db()).is_err());
}

#[test]
fn feedback_overlay_chain_floor_namespace_and_dangling_anchor_are_checked_on_reopen() {
    for case in 0..4 {
        let scratch = Scratch::new();
        let mut store = feedback_store(&scratch);
        let basis = feedback(&store, 50, 8);
        store
            .apply_chain_feedback(&basis, |_| Ok(feedback_effects(8)))
            .unwrap();
        if case == 3 {
            store
                .apply_event(&revision(2, 99, 2), |_| Ok(effects(2)))
                .unwrap();
        }
        drop(store);
        let conn = rusqlite::Connection::open(scratch.db()).unwrap();
        match case {
            0 => {
                let mut chain = Vec::from([3u8; 32]);
                chain.extend_from_slice(&[2; 32]);
                conn.execute(
                    "UPDATE meta SET value=?1 WHERE key='chain_genesis'",
                    [[3u8; 32].to_vec()],
                )
                .unwrap();
                conn.execute(
                    "UPDATE meta SET value=?1 WHERE key='chain_digest'",
                    [digest_bytes(&chain).to_vec()],
                )
                .unwrap();
            }
            1 => {
                conn.execute(
                    "UPDATE meta SET value=?1 WHERE key='context_floor'",
                    [encode_u64(49).to_vec()],
                )
                .unwrap();
            }
            2 => {
                conn.execute("UPDATE meta SET key='runtime_overlay:01:0000000000000009' WHERE key LIKE 'runtime_overlay:%'", []).unwrap();
            }
            _ => {
                conn.execute_batch("PRAGMA foreign_keys=OFF; DELETE FROM outbox WHERE seq=x'0000000000000001'; DELETE FROM events WHERE seq=x'0000000000000001';").unwrap();
            }
        }
        drop(conn);
        assert!(
            Store::open(scratch.db()).is_err(),
            "accepted overlay corruption case {case}"
        );
    }
}

#[test]
fn feedback_roundtrips_maximal_source_seq_and_context_slot() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store.bind_chain([1; 32], [2; 32]).unwrap();
    store
        .apply_event(&revision(u64::MAX, u64::MAX, 1), |_| Ok(effects(1)))
        .unwrap();
    let basis = feedback(&store, u64::MAX, 8);
    store
        .apply_chain_feedback(&basis, |_| Ok(feedback_effects(8)))
        .unwrap();
    drop(store);
    let reopened = Store::open(scratch.db()).unwrap();
    assert_eq!(
        reopened
            .runtime_overlay(1, u64::MAX)
            .unwrap()
            .unwrap()
            .basis,
        basis
    );
    assert_eq!(reopened.context_floor().unwrap(), u64::MAX);
}

#[test]
fn failed_reducer_rolls_back_event_projection_and_intents() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    let event = revision(1, 99, 1);
    assert!(store
        .apply_event(&event, |_| Err("synthetic reducer failure".into()))
        .is_err());
    assert!(store.revisions(1, u64::MAX).unwrap().is_empty());
    assert!(store.projection(1, u64::MAX).unwrap().is_none());
    assert!(store.eligible_intents().unwrap().is_empty());
    assert!(store.apply_event(&event, |_| Ok(effects(1))).unwrap());
}

#[test]
fn signed_packet_survives_reopen_unchanged() {
    let scratch = Scratch::new();
    {
        let mut store = Store::open(scratch.db()).unwrap();
        store
            .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
            .unwrap();
        store.persist_signed([1; 32], &packet(7)).unwrap();
    }
    let store = Store::open(scratch.db()).unwrap();
    assert_eq!(
        store.intent([1; 32]).unwrap().unwrap().signed,
        Some(packet(7))
    );
}

#[test]
fn same_action_id_successive_revisions_are_accepted() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    store
        .apply_event(&revision(2, 99, 2), |previous| {
            assert_eq!(previous.unwrap().bytes, vec![1]);
            Ok(effects(2))
        })
        .unwrap();
    let revisions = store.revisions(1, u64::MAX).unwrap();
    assert_eq!(revisions.len(), 2);
    assert_eq!(revisions[0].action_id, revisions[1].action_id);
    assert_eq!(
        store.projection(1, u64::MAX).unwrap().unwrap().cursor.seq,
        2
    );
}

#[test]
fn duplicate_event_is_noop() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    let event = revision(1, 99, 1);
    assert!(store.apply_event(&event, |_| Ok(effects(1))).unwrap());
    assert!(!store
        .apply_event(&event, |_| panic!("duplicate reducer invoked"))
        .unwrap());
    assert_eq!(store.eligible_intents().unwrap().len(), 1);
}

#[test]
fn same_event_key_different_digest_is_conflict() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    assert!(store
        .apply_event(&revision(1, 99, 2), |_| panic!("conflict reducer invoked"))
        .is_err());
    assert_eq!(
        store.projection(1, u64::MAX).unwrap().unwrap().bytes,
        vec![1]
    );
    assert_eq!(store.revisions(1, u64::MAX).unwrap().len(), 1);
}

#[test]
fn incorrect_normalized_digest_and_retrograde_revision_are_refused() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    let mut corrupt = revision(1, 99, 1);
    corrupt.digest[0] ^= 1;
    assert!(store.apply_event(&corrupt, |_| Ok(effects(1))).is_err());
    store
        .apply_event(&revision(2, 99, 2), |_| Ok(effects(2)))
        .unwrap();
    assert!(store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .is_err());
}

#[test]
fn unsigned_max_values_roundtrip_without_signed_conversion() {
    assert_eq!(decode_u64(&encode_u64(u64::MAX)).unwrap(), u64::MAX);
    assert_eq!(decode_u128(&encode_u128(u128::MAX)).unwrap(), u128::MAX);
    assert!(decode_u64(&[255; 7]).is_err());
    assert!(decode_u128(&[255; 17]).is_err());
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(u64::MAX, u64::MAX, 1), |_| Ok(effects(1)))
        .unwrap();
    let revision = store.revisions(1, u64::MAX).unwrap().remove(0);
    assert_eq!(revision.key.seq, u64::MAX);
    assert_eq!(revision.action_id, u64::MAX);
    store.advance_context_floor(u64::MAX).unwrap();
    drop(store);
    assert_eq!(
        Store::open(scratch.db()).unwrap().context_floor().unwrap(),
        u64::MAX
    );
}

#[test]
fn blob_sort_preserves_unsigned_order() {
    let values = [0, 1, i64::MAX as u64, 1u64 << 63, u64::MAX];
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE unsigned(value BLOB NOT NULL CHECK(typeof(value)='blob' AND length(value)=8));").unwrap();
    for value in values.iter().rev() {
        conn.execute(
            "INSERT INTO unsigned VALUES(?1)",
            [encode_u64(*value).to_vec()],
        )
        .unwrap();
    }
    let mut stmt = conn
        .prepare("SELECT value FROM unsigned ORDER BY value")
        .unwrap();
    let ordered: Vec<u64> = stmt
        .query_map([], |row| row.get::<_, Vec<u8>>(0))
        .unwrap()
        .map(|row| decode_u64(&row.unwrap()).unwrap())
        .collect();
    assert_eq!(ordered, values);
    assert!(conn
        .execute("INSERT INTO unsigned VALUES(?1)", [i64::MAX])
        .is_err());
    let mut wide = [
        encode_u128(u128::MAX),
        encode_u128(1u128 << 127),
        encode_u128(0),
    ];
    wide.sort();
    assert_eq!(
        wide.map(|value| decode_u128(&value).unwrap()),
        [0, 1u128 << 127, u128::MAX]
    );
}

#[test]
fn signed_packet_cannot_be_replaced() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    assert!(store.persist_signed([1; 32], &packet(7)).unwrap());
    assert!(!store.persist_signed([1; 32], &packet(7)).unwrap());
    let mut replacement = packet(7);
    replacement.last_valid_block_height -= 1;
    assert!(store.persist_signed([1; 32], &replacement).is_err());
    assert!(store.persist_signed([1; 32], &packet(8)).is_err());
    assert_eq!(
        store.intent([1; 32]).unwrap().unwrap().signed,
        Some(packet(7))
    );
}

#[test]
fn second_writer_is_refused() {
    let scratch = Scratch::new();
    let store = Store::open(scratch.db()).unwrap();
    assert!(Store::open(scratch.db()).is_err());
    drop(store);
    assert!(Store::open(scratch.db()).is_ok());
}

#[test]
fn unknown_schema_version_is_refused() {
    let scratch = Scratch::new();
    drop(Store::open(scratch.db()).unwrap());
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key='schema_version'",
        [encode_u64(99).to_vec()],
    )
    .unwrap();
    drop(conn);
    assert!(Store::open(scratch.db()).is_err());
}

#[test]
fn schema_manifest_and_schema_shape_mismatch_are_refused() {
    let scratch = Scratch::new();
    drop(Store::open(scratch.db()).unwrap());
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    conn.execute_batch("CREATE TABLE unauthorized(extra BLOB);")
        .unwrap();
    drop(conn);
    let before = fs::read(scratch.db()).unwrap();
    assert!(Store::open(scratch.db()).is_err());
    assert_eq!(fs::read(scratch.db()).unwrap(), before);
}

#[test]
fn chain_genesis_change_is_refused() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    assert!(store.bind_chain([1; 32], [2; 32]).unwrap());
    assert!(!store.bind_chain([1; 32], [2; 32]).unwrap());
    assert!(store.bind_chain([3; 32], [2; 32]).is_err());
    assert!(store.bind_chain([1; 32], [3; 32]).is_err());
    drop(store);
    let mut reopened = Store::open(scratch.db()).unwrap();
    assert_eq!(reopened.chain_binding().unwrap(), Some(([1; 32], [2; 32])));
    assert!(reopened.bind_chain([3; 32], [2; 32]).is_err());
}

#[test]
fn corrupt_projection_digest_is_detected() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    drop(store);
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    conn.execute("UPDATE projections SET bytes=?1", [vec![9u8]])
        .unwrap();
    drop(conn);
    assert!(Store::open(scratch.db()).is_err());
}

#[test]
fn intent_conflict_rolls_back_new_event_and_projection() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    let mut invalid = effects(1);
    invalid.projection = vec![2];
    invalid.intents[0].command = vec![8];
    assert!(store
        .apply_event(&revision(2, 99, 2), |_| Ok(invalid))
        .is_err());
    assert_eq!(store.revisions(1, u64::MAX).unwrap().len(), 1);
    assert_eq!(
        store.projection(1, u64::MAX).unwrap().unwrap().bytes,
        vec![1]
    );
}

#[test]
fn rebuild_preserves_signed_packet_and_refuses_changed_intent() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    store.persist_signed([1; 32], &packet(7)).unwrap();
    store
        .rebuild_projection(1, u64::MAX, |previous, event| {
            assert!(previous.is_none());
            assert_eq!(event.action_id, 99);
            Ok(effects(1))
        })
        .unwrap();
    assert_eq!(
        store.intent([1; 32]).unwrap().unwrap().signed,
        Some(packet(7))
    );
    assert!(store
        .rebuild_projection(1, u64::MAX, |_, _| {
            let mut invalid = effects(1);
            invalid.intents[0].command = vec![9];
            Ok(invalid)
        })
        .is_err());
    assert_eq!(
        store.intent([1; 32]).unwrap().unwrap().signed,
        Some(packet(7))
    );
}

#[test]
fn source_invalid_signed_and_unknown_packets_are_not_rebroadcast() {
    for attempted in [false, true] {
        let scratch = Scratch::new();
        let mut store = Store::open(scratch.db()).unwrap();
        store
            .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
            .unwrap();
        store.persist_signed([1; 32], &packet(7)).unwrap();
        if attempted {
            assert_eq!(store.begin_attempt([1; 32]).unwrap(), packet(7));
        }
        let mut invalidation = effects(2);
        invalidation.quarantine.push([1; 32]);
        store
            .apply_event(&revision(2, 99, 2), |_| Ok(invalidation))
            .unwrap();
        assert!(store.begin_attempt([1; 32]).is_err());
        let intent = store.intent([1; 32]).unwrap().unwrap();
        assert_eq!(intent.signed, Some(packet(7)));
        assert_eq!(intent.attempted, attempted);
        assert_eq!(
            intent.transport,
            if attempted {
                TransportState::Unknown
            } else {
                TransportState::Signed
            }
        );
        assert!(matches!(
            intent.eligibility,
            SourceEligibility::Quarantined {
                revision: RevisionKey { seq: 2, .. },
                ..
            }
        ));
        assert!(store
            .eligible_intents()
            .unwrap()
            .iter()
            .all(|intent| intent.id != [1; 32]));
    }
}

#[test]
fn begin_attempt_commits_unknown_before_returning_packet() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    assert!(store.begin_attempt([1; 32]).is_err());
    store.persist_signed([1; 32], &packet(7)).unwrap();
    assert_eq!(store.begin_attempt([1; 32]).unwrap(), packet(7));
    drop(store);
    let mut reopened = Store::open(scratch.db()).unwrap();
    assert_eq!(
        reopened.intent([1; 32]).unwrap().unwrap().transport,
        TransportState::Unknown
    );
    assert_eq!(reopened.begin_attempt([1; 32]).unwrap(), packet(7));
}

#[test]
fn confirmed_and_null_observations_do_not_invent_signature_success() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    store.persist_signed([1; 32], &packet(7)).unwrap();
    store.begin_attempt([1; 32]).unwrap();
    store
        .record_observation(
            [1; 32],
            Observation::Pending {
                context_slot: u64::MAX - 1,
            },
        )
        .unwrap();
    store
        .record_observation(
            [1; 32],
            Observation::NullStatus {
                context_slot: u64::MAX - 1,
            },
        )
        .unwrap();
    assert_eq!(
        store.intent([1; 32]).unwrap().unwrap().transport,
        TransportState::ObservedPending
    );
    store
        .record_observation(
            [1; 32],
            Observation::FinalizedAccountsSatisfied {
                context_slot: u64::MAX,
            },
        )
        .unwrap();
    let intent = store.intent([1; 32]).unwrap().unwrap();
    assert!(intent.finalized_accounts_satisfied);
    assert_eq!(intent.transport, TransportState::ObservedPending);
    store
        .record_observation(
            [1; 32],
            Observation::FinalizedError {
                context_slot: u64::MAX,
                error: "synthetic failure".into(),
            },
        )
        .unwrap();
    assert_eq!(
        store.intent([1; 32]).unwrap().unwrap().transport,
        TransportState::FinalizedError
    );
    assert!(store
        .record_observation(
            [1; 32],
            Observation::FinalizedSuccess {
                context_slot: u64::MAX
            }
        )
        .is_err());
}

#[test]
fn context_floor_is_persisted_monotonic_and_rejects_old_observations() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    store.persist_signed([1; 32], &packet(7)).unwrap();
    assert_eq!(store.context_floor().unwrap(), u64::MAX - 1);
    assert!(store.advance_context_floor(1).is_err());
    assert!(store
        .record_observation([1; 32], Observation::NullStatus { context_slot: 1 })
        .is_err());
    store.advance_context_floor(u64::MAX).unwrap();
    drop(store);
    assert_eq!(
        Store::open(scratch.db()).unwrap().context_floor().unwrap(),
        u64::MAX
    );
}

#[test]
fn sqlite_runtime_and_durability_pragmas_are_recorded() {
    let scratch = Scratch::new();
    let store = Store::open(scratch.db()).unwrap();
    let info = store.runtime_info().unwrap();
    println!("sqlite_version={} source_id={} options={:?} journal={} synchronous={} foreign_keys={} fullfsync={}", info.version, info.source_id, info.compile_options, info.journal_mode, info.synchronous, info.foreign_keys, info.fullfsync);
    assert_eq!(info.version, "3.53.2");
    assert_eq!(info.journal_mode, "delete");
    assert_eq!(info.synchronous, 3);
    assert!(info.foreign_keys);
    if cfg!(target_os = "macos") {
        assert!(info.fullfsync);
    }
}

#[test]
fn duplicate_event_compares_action_and_codec_even_when_payload_digest_matches() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    let event = revision(1, 99, 1);
    store.apply_event(&event, |_| Ok(effects(1))).unwrap();
    for action_changed in [false, true] {
        let mut changed = event.clone();
        if action_changed {
            changed.action_id += 1;
        } else {
            changed.codec_version += 1;
        }
        assert!(store
            .apply_event(&changed, |_| panic!("conflicting metadata reducer"))
            .is_err());
    }
    assert_eq!(store.revisions(1, u64::MAX).unwrap(), vec![event]);
}

#[test]
fn causal_digest_conflict_rolls_back_quarantine_and_duplicate_preserves_history() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    store.persist_signed([1; 32], &packet(7)).unwrap();
    store.begin_attempt([1; 32]).unwrap();
    let original = store.intent([1; 32]).unwrap().unwrap();
    let mut duplicate = effects(1);
    duplicate.projection = vec![2];
    store
        .apply_event(&revision(2, 99, 2), |_| Ok(duplicate))
        .unwrap();
    assert_eq!(store.intent([1; 32]).unwrap().unwrap(), original);
    let mut conflict = effects(1);
    conflict.intents[0].causal_digest = [9; 32];
    conflict.quarantine.push([1; 32]);
    assert!(store
        .apply_event(&revision(3, 99, 3), |_| Ok(conflict))
        .is_err());
    assert_eq!(store.intent([1; 32]).unwrap().unwrap(), original);
    assert_eq!(store.revisions(1, u64::MAX).unwrap().len(), 2);
}

#[test]
fn source_and_fixture_namespaces_are_independent() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    for (source, fixture, value) in [(1, 1, 1), (2, 1, 2), (1, 2, 3)] {
        let mut event = revision(1, 99, value);
        event.key.source = source;
        event.key.fixture = fixture;
        store.apply_event(&event, |_| Ok(effects(value))).unwrap();
    }
    for (source, fixture, value) in [(1, 1, 1), (2, 1, 2), (1, 2, 3)] {
        assert_eq!(
            store.projection(source, fixture).unwrap().unwrap().bytes,
            vec![value]
        );
        assert_eq!(store.revisions(source, fixture).unwrap().len(), 1);
    }
}

#[test]
fn reopening_and_rebuilding_preserve_unknown_quarantine_and_account_satisfaction() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    store.persist_signed([1; 32], &packet(7)).unwrap();
    store.begin_attempt([1; 32]).unwrap();
    store
        .record_observation(
            [1; 32],
            Observation::FinalizedAccountsSatisfied {
                context_slot: u64::MAX,
            },
        )
        .unwrap();
    let mut invalidation = effects(2);
    invalidation.quarantine.push([1; 32]);
    store
        .apply_event(&revision(2, 99, 2), |_| Ok(invalidation))
        .unwrap();
    let original = store.intent([1; 32]).unwrap().unwrap();
    drop(store);
    let mut reopened = Store::open(scratch.db()).unwrap();
    reopened
        .rebuild_projection(1, u64::MAX, |_, event| {
            let value = event.normalized[1];
            let mut result = effects(value);
            if value == 2 {
                result.quarantine.push([1; 32]);
            }
            Ok(result)
        })
        .unwrap();
    assert_eq!(reopened.intent([1; 32]).unwrap().unwrap(), original);
    assert_eq!(original.transport, TransportState::Unknown);
    assert!(original.finalized_accounts_satisfied);
    assert!(reopened.begin_attempt([1; 32]).is_err());
    assert!(!reopened
        .eligible_intents()
        .unwrap()
        .iter()
        .any(|intent| intent.id == [1; 32]));
}

#[test]
fn actual_schema_enforces_unsigned_blob_type_width_and_maxima() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(u64::MAX, u64::MAX, 1), |_| Ok(effects(1)))
        .unwrap();
    store.persist_signed([1; 32], &packet(7)).unwrap();
    drop(store);
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    for (table, column) in [
        ("events", "fixture"),
        ("events", "seq"),
        ("events", "action_id"),
        ("projections", "fixture"),
        ("projections", "seq"),
        ("outbox", "fixture"),
        ("outbox", "seq"),
        ("outbox", "last_valid_block_height"),
        ("outbox", "context_slot"),
        ("outbox", "observation_slot"),
    ] {
        for bytes in [vec![255u8; 7], vec![255u8; 9]] {
            assert!(conn
                .execute(&format!("UPDATE {table} SET {column}=?1"), [bytes])
                .is_err());
        }
        assert!(conn
            .execute(&format!("UPDATE {table} SET {column}=?1"), [i64::MAX])
            .is_err());
        let kind: String = conn
            .query_row(
                &format!("SELECT typeof({column}) FROM {table}"),
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(kind, "blob");
    }
    for key in ["schema_version", "context_floor"] {
        for bytes in [vec![255u8; 7], vec![255u8; 9]] {
            assert!(conn
                .execute(
                    "UPDATE meta SET value=?1 WHERE key=?2",
                    rusqlite::params![bytes, key]
                )
                .is_err());
        }
        assert!(conn
            .execute(
                "UPDATE meta SET value=?1 WHERE key=?2",
                rusqlite::params![i64::MAX, key]
            )
            .is_err());
    }
}

#[test]
fn manifest_event_and_cursor_corruption_are_refused() {
    for sql in [
        "UPDATE meta SET value=zeroblob(32) WHERE key='schema_manifest'",
        "UPDATE events SET normalized=x'0909'",
        "UPDATE projections SET seq=x'0000000000000000'",
        "DELETE FROM projections",
    ] {
        let scratch = Scratch::new();
        let mut store = Store::open(scratch.db()).unwrap();
        store
            .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
            .unwrap();
        drop(store);
        let conn = rusqlite::Connection::open(scratch.db()).unwrap();
        conn.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
        conn.execute_batch(sql).unwrap();
        drop(conn);
        assert!(
            Store::open(scratch.db()).is_err(),
            "accepted corruption: {sql}"
        );
    }
}

#[test]
fn sql_extension_loading_is_not_authorized() {
    let scratch = Scratch::new();
    drop(Store::open(scratch.db()).unwrap());
    // This independent default connection checks the upstream default. Store's
    // owned connection is checked again by its private unit test.
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    let error = conn
        .query_row::<String, _, _>(
            "SELECT load_extension('synthetic_missing_extension')",
            [],
            |row| row.get(0),
        )
        .unwrap_err();
    assert!(error.to_string().contains("not authorized"), "{error}");
}

#[test]
fn conflicting_revision_then_explicit_source_fault_is_durable_without_fake_event() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    store.persist_signed([1; 32], &packet(7)).unwrap();
    store.begin_attempt([1; 32]).unwrap();
    assert!(store
        .apply_event(&revision(1, 99, 2), |_| panic!("conflict reducer"))
        .is_err());
    assert_eq!(store.source_fault(1, u64::MAX).unwrap(), None);
    let mut control = effects(3);
    control.quarantine.push([1; 32]);
    assert!(store
        .latch_source_fault(1, u64::MAX, [8; 32], Some(&control))
        .unwrap());
    assert!(!store
        .latch_source_fault(1, u64::MAX, [8; 32], Some(&control))
        .unwrap());
    assert!(store
        .latch_source_fault(1, u64::MAX, [9; 32], Some(&control))
        .is_err());
    let mut changed = control.clone();
    changed.projection = vec![4];
    assert!(store
        .latch_source_fault(1, u64::MAX, [8; 32], Some(&changed))
        .is_err());
    let uncertain = store.intent([1; 32]).unwrap().unwrap();
    assert_eq!(uncertain.transport, TransportState::Unknown);
    assert!(uncertain.attempted);
    assert_eq!(uncertain.signed, Some(packet(7)));
    assert!(matches!(
        uncertain.eligibility,
        SourceEligibility::Quarantined { .. }
    ));
    assert_eq!(
        store
            .eligible_intents()
            .unwrap()
            .iter()
            .map(|intent| intent.id)
            .collect::<Vec<_>>(),
        vec![[3; 32]]
    );
    drop(store);
    let mut reopened = Store::open(scratch.db()).unwrap();
    assert_eq!(reopened.source_fault(1, u64::MAX).unwrap(), Some([8; 32]));
    assert_eq!(
        reopened.revisions(1, u64::MAX).unwrap(),
        vec![revision(1, 99, 1)]
    );
    assert_eq!(
        reopened.projection(1, u64::MAX).unwrap().unwrap().bytes,
        vec![3]
    );
    assert_eq!(reopened.intent([1; 32]).unwrap().unwrap(), uncertain);
    assert!(reopened
        .apply_event(&revision(2, 99, 2), |_| panic!("fault reducer"))
        .is_err());
    assert!(reopened
        .rebuild_projection(1, u64::MAX, |_, _| panic!("fault rebuild"))
        .is_err());
    assert!(reopened.begin_attempt([1; 32]).is_err());
}

#[test]
fn source_fault_without_cursor_is_marker_only_and_failed_control_rolls_back() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    assert!(store
        .latch_source_fault(2, 1, [4; 32], Some(&effects(1)))
        .is_err());
    assert_eq!(store.source_fault(2, 1).unwrap(), None);
    assert!(store.latch_source_fault(2, 1, [4; 32], None).unwrap());
    assert!(store.projection(2, 1).unwrap().is_none());
    assert!(store.revisions(2, 1).unwrap().is_empty());
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    let original = store.intent([1; 32]).unwrap().unwrap();
    let mut bad_control = effects(1);
    bad_control.quarantine.push([1; 32]);
    bad_control.intents[0].causal_digest = [9; 32];
    assert!(store
        .latch_source_fault(1, u64::MAX, [4; 32], Some(&bad_control))
        .is_err());
    assert_eq!(store.source_fault(1, u64::MAX).unwrap(), None);
    assert_eq!(store.intent([1; 32]).unwrap().unwrap(), original);
    assert_eq!(
        store.projection(1, u64::MAX).unwrap().unwrap().bytes,
        vec![1]
    );
    drop(store);
    let mut reopened = Store::open(scratch.db()).unwrap();
    assert_eq!(reopened.source_fault(2, 1).unwrap(), Some([4; 32]));
    assert!(reopened
        .rebuild_projection(2, 1, |_, _| panic!("marker-only rebuild"))
        .is_err());
}

#[cfg(unix)]
#[test]
fn database_alias_cannot_acquire_a_second_writer_inode() {
    let scratch = Scratch::new();
    let store = Store::open(scratch.db()).unwrap();
    let alias = scratch.0.join("alias.sqlite");
    fs::hard_link(scratch.db(), &alias).unwrap();
    assert!(
        Store::open(&alias).is_err(),
        "hard-link alias acquired a second writer"
    );
    assert!(Store::open(scratch.db()).is_err());
    drop(store);
}

#[test]
fn external_reader_refusal_rolls_back_then_same_revision_can_commit() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    let first = revision(1, 100, 1);
    store.apply_event(&first, |_| Ok(effects(1))).unwrap();
    let reader = rusqlite::Connection::open_with_flags(
        scratch.db(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let count: i64 = reader
        .query_row("SELECT count(*) FROM events", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
    let second = revision(2, 100, 2);
    let failure = store.apply_event(&second, |_| Ok(effects(2))).unwrap_err();
    assert!(
        failure.0.contains("database is locked"),
        "unexpected refusal category"
    );
    assert_eq!(
        store.projection(1, u64::MAX).unwrap().unwrap().cursor.seq,
        1
    );
    assert_eq!(store.revisions(1, u64::MAX).unwrap(), vec![first]);
    reader.execute_batch("ROLLBACK").unwrap();
    drop(reader);
    assert!(store.apply_event(&second, |_| Ok(effects(2))).unwrap());
    drop(store);
    let reopened = Store::open(scratch.db()).unwrap();
    assert_eq!(
        reopened
            .projection(1, u64::MAX)
            .unwrap()
            .unwrap()
            .cursor
            .seq,
        2
    );
    assert_eq!(
        reopened.revisions(1, u64::MAX).unwrap().last(),
        Some(&second)
    );
}

#[test]
fn never_attempted_expiry_is_durable_and_unsigned_expiry_is_refused() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .apply_event(&revision(1, 99, 1), |_| Ok(effects(1)))
        .unwrap();
    let original = store.intent([1; 32]).unwrap().unwrap();
    assert!(store
        .record_observation(
            [1; 32],
            Observation::ExpiredUnresolved {
                context_slot: u64::MAX
            }
        )
        .is_err());
    assert_eq!(store.intent([1; 32]).unwrap().unwrap(), original);
    assert_eq!(store.context_floor().unwrap(), 0);
    store.persist_signed([1; 32], &packet(7)).unwrap();
    assert!(store
        .record_observation(
            [1; 32],
            Observation::FinalizedSuccess {
                context_slot: u64::MAX
            }
        )
        .is_err());
    store
        .record_observation(
            [1; 32],
            Observation::ExpiredUnresolved {
                context_slot: u64::MAX,
            },
        )
        .unwrap();
    let expired = store.intent([1; 32]).unwrap().unwrap();
    assert_eq!(expired.transport, TransportState::ExpiredUnresolved);
    assert!(!expired.attempted);
    assert_eq!(expired.signed, Some(packet(7)));
    drop(store);
    let mut store = Store::open(scratch.db()).unwrap();
    assert_eq!(store.intent([1; 32]).unwrap().unwrap(), expired);
    assert_eq!(store.context_floor().unwrap(), u64::MAX);
    assert!(store.begin_attempt([1; 32]).is_err());
    assert!(!store.persist_signed([1; 32], &packet(7)).unwrap());
    assert!(store.persist_signed([1; 32], &packet(8)).is_err());
    assert!(store
        .record_observation(
            [1; 32],
            Observation::Pending {
                context_slot: u64::MAX
            }
        )
        .is_err());
    store
        .record_observation(
            [1; 32],
            Observation::NullStatus {
                context_slot: u64::MAX,
            },
        )
        .unwrap();
    assert_eq!(store.intent([1; 32]).unwrap().unwrap(), expired);
    assert!(store.eligible_intents().unwrap().is_empty());
    store
        .record_observation(
            [1; 32],
            Observation::FinalizedError {
                context_slot: u64::MAX,
                error: "late external signature failure".into(),
            },
        )
        .unwrap();
    drop(store);
    let store = Store::open(scratch.db()).unwrap();
    let finalized = store.intent([1; 32]).unwrap().unwrap();
    assert_eq!(finalized.transport, TransportState::FinalizedError);
    assert!(!finalized.attempted);
    assert_eq!(finalized.signed, Some(packet(7)));
}

#[test]
fn actual_v1_schema_with_valid_manifest_is_refused_without_modifying_data() {
    use sha2::{Digest, Sha256};
    let scratch = Scratch::new();
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    conn.execute_batch(include_str!("fixtures/store_schema_v1.sql"))
        .unwrap();
    let mut hasher = Sha256::new();
    {
        let mut statement = conn.prepare("SELECT type,name,tbl_name,coalesce(sql,'') FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY type,name").unwrap();
        let mut rows = statement.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for column in 0..4 {
                let text: String = row.get(column).unwrap();
                hasher.update(encode_u64(text.len() as u64));
                hasher.update(text.as_bytes());
            }
        }
    }
    let manifest: [u8; 32] = hasher.finalize().into();
    for (key, value) in [
        ("schema_version", encode_u64(1).to_vec()),
        ("schema_manifest", manifest.to_vec()),
        ("context_floor", encode_u64(0).to_vec()),
    ] {
        conn.execute(
            "INSERT INTO meta(key,value) VALUES(?1,?2)",
            rusqlite::params![key, value],
        )
        .unwrap();
    }
    let event = revision(1, 99, 1);
    conn.execute("INSERT INTO events(source,fixture,seq,action_id,codec_version,normalized,digest) VALUES(?1,?2,?3,?4,?5,?6,?7)", rusqlite::params![event.key.source,encode_u64(event.key.fixture),encode_u64(event.key.seq),encode_u64(event.action_id),event.codec_version,event.normalized,event.digest.as_slice()]).unwrap();
    conn.execute(
        "INSERT INTO projections(source,fixture,seq,bytes,digest) VALUES(?1,?2,?3,?4,?5)",
        rusqlite::params![
            event.key.source,
            encode_u64(event.key.fixture),
            encode_u64(event.key.seq),
            vec![1u8],
            digest_bytes(&[1]).as_slice()
        ],
    )
    .unwrap();
    drop(conn);
    let before = fs::read(scratch.db()).unwrap();
    assert!(
        Store::open(scratch.db()).is_err(),
        "actual schema1 was silently accepted"
    );
    assert_eq!(fs::read(scratch.db()).unwrap(), before);
}

#[test]
fn expiry_history_sql_constraints_preserve_attempt_evidence() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    store.persist_signed([1; 32], &packet(7)).unwrap();
    drop(store);
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    let version: Vec<u8> = conn
        .query_row(
            "SELECT value FROM meta WHERE key='schema_version'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(decode_u64(&version).unwrap(), 3);
    for sql in [
        "UPDATE outbox SET expired_without_attempt=2",
        "UPDATE outbox SET expired_without_attempt=1",
        "UPDATE outbox SET transport=2,expired_without_attempt=1",
        "UPDATE outbox SET transport=3,expired_without_attempt=1",
        "UPDATE outbox SET transport=4",
        "UPDATE outbox SET transport=5,failure='external failure'",
        "UPDATE outbox SET transport=6",
        "UPDATE outbox SET transport=6,attempted=1,expired_without_attempt=1",
    ] {
        assert!(
            conn.execute_batch(sql).is_err(),
            "accepted invalid history: {sql}"
        );
    }
    for (state, failure) in [
        (6, None),
        (4, None),
        (5, Some("external failure")),
        (7, Some("conflict")),
    ] {
        conn.execute(
            "UPDATE outbox SET transport=?1,failure=?2,expired_without_attempt=1",
            rusqlite::params![state, failure],
        )
        .unwrap();
    }
    drop(conn);
    let intent = Store::open(scratch.db())
        .unwrap()
        .intent([1; 32])
        .unwrap()
        .unwrap();
    assert_eq!(intent.transport, TransportState::Conflict);
    assert!(!intent.attempted);
}

#[test]
fn expiry_history_tamper_is_refused_on_getters_and_reopen() {
    for sql in [
        "UPDATE outbox SET expired_without_attempt=2",
        "UPDATE outbox SET expired_without_attempt=1",
        "UPDATE outbox SET transport=2,expired_without_attempt=1",
        "UPDATE outbox SET transport=3,expired_without_attempt=1",
        "UPDATE outbox SET transport=4",
        "UPDATE outbox SET transport=5,failure='failure'",
        "UPDATE outbox SET transport=6",
        "UPDATE outbox SET transport=6,attempted=1,expired_without_attempt=1",
    ] {
        let scratch = Scratch::new();
        let mut store = feedback_store(&scratch);
        store.persist_signed([1; 32], &packet(7)).unwrap();
        let conn = rusqlite::Connection::open(scratch.db()).unwrap();
        conn.execute_batch("PRAGMA ignore_check_constraints=ON")
            .unwrap();
        conn.execute_batch(sql).unwrap();
        drop(conn);
        assert!(store.intent([1; 32]).is_err(), "getter accepted: {sql}");
        assert!(
            store.eligible_intents().is_err(),
            "eligible list accepted: {sql}"
        );
        drop(store);
        assert!(Store::open(scratch.db()).is_err(), "reopen accepted: {sql}");
    }
}

#[test]
fn never_attempted_expiry_preserves_history_through_late_success() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    store.persist_signed([1; 32], &packet(7)).unwrap();
    store
        .record_observation(
            [1; 32],
            Observation::ExpiredUnresolved {
                context_slot: u64::MAX,
            },
        )
        .unwrap();
    store
        .record_observation(
            [1; 32],
            Observation::FinalizedSuccess {
                context_slot: u64::MAX,
            },
        )
        .unwrap();
    drop(store);
    let mut store = Store::open(scratch.db()).unwrap();
    store
        .record_observation(
            [1; 32],
            Observation::FinalizedSuccess {
                context_slot: u64::MAX,
            },
        )
        .unwrap();
    store
        .record_observation(
            [1; 32],
            Observation::NullStatus {
                context_slot: u64::MAX,
            },
        )
        .unwrap();
    let intent = store.intent([1; 32]).unwrap().unwrap();
    assert_eq!(intent.transport, TransportState::FinalizedSuccess);
    assert_eq!(intent.signed, Some(packet(7)));
    assert!(!intent.attempted);
    assert!(store.begin_attempt([1; 32]).is_err());
}

#[test]
fn demo_allocator_binding_is_durable_and_conflicts_refuse() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    let first = store.reserve_demo_run("eng-arg-2026", [1; 32], 1).unwrap();
    assert_eq!(first, 1u64 << 63);
    assert_eq!(
        store.reserve_demo_run("eng-arg-2026", [1; 32], 1).unwrap(),
        first
    );
    assert!(store.reserve_demo_run("eng-arg-2026", [2; 32], 1).is_err());
    for id in ["", "../match", "a/b", "a\\b", "a\n", "é", ".", "..", "a b"] {
        assert!(store.reserve_demo_run(id, [1; 32], 1).is_err(), "{id}");
    }
    assert!(store
        .reserve_demo_run(&"a".repeat(129), [1; 32], 1)
        .is_err());
    assert!(store.reserve_demo_run("valid", [1; 32], 0).is_err());
    drop(store);
    let mut store = Store::open(scratch.db()).unwrap();
    assert_eq!(
        store.reserve_demo_run("eng-arg-2026", [1; 32], 1).unwrap(),
        first
    );
    assert_eq!(
        store.reserve_demo_run("eng-arg-2026", [1; 32], 2).unwrap(),
        first + 1
    );
}

#[test]
fn demo_allocator_skips_source7_and_exhaustion_does_not_wrap() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    let mut occupied = revision(1, 99, 6);
    occupied.key.source = 7;
    occupied.key.fixture = 1 << 63;
    store.apply_event(&occupied, |_| Ok(effects(6))).unwrap();
    assert_eq!(
        store.reserve_demo_run("match", [1; 32], 1).unwrap(),
        (1 << 63) + 1
    );
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key='demo_fixture_counter'",
        [encode_u64(u64::MAX - 1).as_slice()],
    )
    .unwrap();
    assert_eq!(
        store.reserve_demo_run("match", [1; 32], 2).unwrap(),
        u64::MAX
    );
    assert!(store.reserve_demo_run("match", [1; 32], 3).is_err());
    assert_eq!(
        store.reserve_demo_run("match", [1; 32], 2).unwrap(),
        u64::MAX
    );
    let count: u32 = conn
        .query_row("SELECT count(*) FROM demo_runs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 2);
}

#[test]
fn demo_allocator_refuses_schema2_without_migration() {
    let scratch = Scratch::new();
    drop(Store::open(scratch.db()).unwrap());
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key='schema_version'",
        [encode_u64(2).as_slice()],
    )
    .unwrap();
    drop(conn);
    assert!(Store::open(scratch.db()).is_err());
    let conn = rusqlite::Connection::open(scratch.db()).unwrap();
    let version: Vec<u8> = conn
        .query_row(
            "SELECT value FROM meta WHERE key='schema_version'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(decode_u64(&version).unwrap(), 2);
}

#[test]
fn opaque_and_legacy_outbox_have_no_original_planner_proof() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    assert!(store.original_planning_input([1; 32]).is_err());
    let basis = feedback(&store, 9, 9);
    store
        .apply_chain_feedback(&basis, |_| {
            let mut result = feedback_effects(9);
            result.intents = vec![IntentDraft {
                id: [2; 32],
                command: vec![2, 2],
                causal_digest: [2; 32],
            }];
            Ok(result)
        })
        .unwrap();
    assert!(store.original_planning_input([2; 32]).is_err());
    let db = rusqlite::Connection::open(scratch.db()).unwrap();
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM meta WHERE substr(key,1,14)='planning_input'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    drop(store);
    let mut store = Store::open(scratch.db()).unwrap();
    assert!(store.original_planning_input([1; 32]).is_err());
    assert!(store.original_planning_input([2; 32]).is_err());
}

#[test]
fn first_outbox_insert_cannot_adopt_orphan_planning_input_in_any_issuer() {
    for issuer in ["event", "feedback", "fault"] {
        let scratch = Scratch::new();
        let mut store = feedback_store(&scratch);
        let before_projection = store.projection(1, u64::MAX).unwrap();
        let before_revisions = store.revisions(1, u64::MAX).unwrap();
        let before_intent = store.intent([1; 32]).unwrap();
        let db = rusqlite::Connection::open(scratch.db()).unwrap();
        let key = format!("planning_input:{}", "02".repeat(32));
        db.execute(
            "INSERT INTO meta(key,value) VALUES(?1,?2)",
            rusqlite::params![key, [9u8, 8, 7].as_slice()],
        )
        .unwrap();
        let result = match issuer {
            "event" => store.apply_event(&revision(2, 100, 2), |_| Ok(effects(2))),
            "feedback" => store.apply_chain_feedback(&feedback(&store, 9, 9), |_| {
                let mut next = feedback_effects(9);
                next.intents = effects(2).intents;
                Ok(next)
            }),
            "fault" => store.latch_source_fault(1, u64::MAX, [8; 32], Some(&effects(2))),
            _ => unreachable!(),
        };
        assert!(
            result.is_err(),
            "PLANNING_ORPHAN_ADOPTION_FORBIDDEN: {issuer}"
        );
        assert_eq!(store.projection(1, u64::MAX).unwrap(), before_projection);
        assert_eq!(store.revisions(1, u64::MAX).unwrap(), before_revisions);
        assert_eq!(store.intent([1; 32]).unwrap(), before_intent);
        assert!(store.intent([2; 32]).unwrap().is_none());
        assert_eq!(store.context_floor().unwrap(), 0);
        assert_eq!(store.source_fault(1, u64::MAX).unwrap(), None);
        assert_eq!(store.runtime_overlay(1, u64::MAX).unwrap(), None);
        let retained: Vec<u8> = db
            .query_row("SELECT value FROM meta WHERE key=?1", [key], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(retained, [9, 8, 7]);
    }
}

#[test]
fn malformed_planning_namespace_refuses_even_for_unrelated_legacy_row() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    let db = rusqlite::Connection::open(scratch.db()).unwrap();
    db.execute(
        "INSERT INTO meta(key,value) VALUES('planning_input:orphan',x'01')",
        [],
    )
    .unwrap();
    assert!(store.original_planning_input([1; 32]).is_err());
    drop(store);
    assert!(Store::open(scratch.db()).is_err());
}

#[test]
fn original_planning_prior_context_count_is_bounded_before_planner_decode() {
    let scratch = Scratch::new();
    let mut store = feedback_store(&scratch);
    let db = rusqlite::Connection::open(scratch.db()).unwrap();
    let columns: Vec<String> = db
        .prepare("PRAGMA table_info(outbox)")
        .unwrap()
        .query_map([], |r| r.get(1))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let sql = format!(
        "INSERT INTO outbox SELECT ?1,{} FROM outbox WHERE id=?2",
        columns[1..].join(",")
    );
    let tx = db.unchecked_transaction().unwrap();
    for i in 0u64..10_000 {
        let mut id = [0u8; 32];
        id[..8].copy_from_slice(&i.to_be_bytes());
        tx.execute(&sql, rusqlite::params![id.as_slice(), [1u8; 32].as_slice()])
            .unwrap();
    }
    tx.commit().unwrap();
    let config = flashpoint_keeper::reducer::ReducerConfig {
        source: 1,
        fixture: u64::MAX,
        archive_digest: [0; 32],
        first_seq: 1,
        ttl_ms: 300_000,
    };
    let error = store
        .plan_and_apply_feedback(
            &feedback(&store, 10, 9),
            &config,
            &revision(1, 99, 1),
            flashpoint_keeper::planner::PlannerPolicy {
                admission_window_slots: 50,
            },
            flashpoint_keeper::store::PlanningClockBasis::RevisionClock,
        )
        .unwrap_err();
    assert!(
        error.0.contains("context intent budget"),
        "must refuse before opaque command decode: {error}"
    );
    assert_eq!(store.context_floor().unwrap(), 0);
}
