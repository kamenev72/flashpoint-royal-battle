use flashpoint_keeper::public_replay::{
    materialize, replay_preview, Catalog, Expectations, Manifest, PlaybackSchedule,
};
use serde_json::{json, Value};
const CATALOG: &[u8] = include_bytes!("../../../research/fp005/catalog.json");
const MANIFEST: &[u8] =
    include_bytes!("../../../research/fp005/reconstructions/england-argentina-2026.json");
const EXPECT: &[u8] = include_bytes!("../../../research/fp005/replay-expectations.json");
fn inputs() -> (Catalog, Manifest) {
    let c = Catalog::from_bytes(CATALOG).unwrap();
    let m = Manifest::from_bytes(MANIFEST, c.item("england-argentina-2026").unwrap()).unwrap();
    (c, m)
}
#[test]
fn independent_hero_oracle() {
    let (_, m) = inputs();
    let p = replay_preview(&m, 1 << 63).unwrap();
    Expectations::from_bytes(EXPECT).unwrap().check(&p).unwrap();
    assert_eq!(p.revisions.len(), 12);
}
#[test]
fn catalog_rejects_dates_paths_and_unknown_fields() {
    for (field, value) in [
        ("date", json!("2025-12-31")),
        ("date", json!("2026-02-30")),
        ("manifest", json!("../outside.json")),
        ("manifest", json!("https://example.com/x")),
        ("manifest", json!("/tmp/x")),
        ("future_score", json!([1, 2])),
    ] {
        let mut v: Value = serde_json::from_slice(CATALOG).unwrap();
        v["items"][0][field] = value;
        assert!(
            Catalog::from_bytes(&serde_json::to_vec(&v).unwrap()).is_err(),
            "{field}"
        );
    }
    let mut v: Value = serde_json::from_slice(CATALOG).unwrap();
    v["items"][0].as_object_mut().unwrap().remove("date");
    assert!(Catalog::from_bytes(&serde_json::to_vec(&v).unwrap()).is_err());
}
#[test]
fn digest_and_future_label_refused() {
    let (c, _) = inputs();
    let mut v: Value = serde_json::from_slice(MANIFEST).unwrap();
    v["expected_final_score"] = json!([1, 2]);
    assert!(Manifest::from_bytes(
        &serde_json::to_vec(&v).unwrap(),
        c.item("england-argentina-2026").unwrap()
    )
    .is_err());
    let mut bad = MANIFEST.to_vec();
    bad.push(b' ');
    assert!(Manifest::from_bytes(&bad, c.item("england-argentina-2026").unwrap()).is_err());
}
#[test]
fn playback_rebase_keeps_clock_ttl_once_key_and_prefix() {
    let m = changed_manifest(|v| v["policies"]["transport"] = json!("model elapsed clock_ms; no compression")).unwrap();
    let fixture = 1 << 63;
    let original = replay_preview(&m, fixture).unwrap();
    let schedule = PlaybackSchedule {
        start_ms: 100000,
        observed_ms: 5800000,
    };
    let rows = materialize(&m, fixture, schedule).unwrap();
    assert_eq!(rows[5].ts, 3400000);
    for (before, after) in original.revisions.iter().zip(&rows) {
        assert_eq!(after.ts - before.ts, schedule.start_ms);
        assert_eq!(after.clock, before.clock);
    }
    assert_eq!(rows[5].clock, original.revisions[5].clock);
    assert_eq!(m.config(fixture).ttl_ms, 300000);
    assert!(materialize(
        &m,
        fixture,
        PlaybackSchedule {
            observed_ms: 5799999,
            ..schedule
        }
    )
    .is_err());
    assert!(materialize(
        &m,
        fixture,
        PlaybackSchedule {
            start_ms: u64::MAX,
            ..schedule
        }
    )
    .is_err());
    assert_eq!(materialize(&m, fixture, schedule).unwrap(), rows);
    let mut previous = None;
    for row in &rows {
        let event = flashpoint_keeper::events::encode_revision(row).unwrap();
        let effects =
            flashpoint_keeper::reducer::reduce(previous.as_ref(), &event, &original.config)
                .unwrap();
        previous = Some(flashpoint_keeper::store::Projection {
            cursor: event.key,
            digest: flashpoint_keeper::store::digest_bytes(&effects.projection),
            bytes: effects.projection,
        });
    }
    let rebased =
        flashpoint_keeper::reducer::decode_projection(previous.as_ref().unwrap(), &original.config)
            .unwrap();
    for (before, after) in original.state.markets.iter().zip(&rebased.markets) {
        assert_eq!(before.question_key, after.question_key);
        assert_eq!(before.market_id, after.market_id);
        assert_eq!(before.original_terms, after.original_terms);
    }
    assert_eq!(rebased.goals[&100].first_ts, 3400000);
    assert_eq!(rebased.counters, original.state.counters);
}
#[test]
fn native_acceptance_unchanged() {
    assert_eq!(
        flashpoint_keeper::replay::NATIVE_ARCHIVE_DIGEST,
        "371faad8103a81b25b64f704aa24580beae48f4ac3fe55465b16f9b2e3d73f22"
    );
}

fn changed_manifest(
    mutator: impl FnOnce(&mut Value),
) -> Result<Manifest, flashpoint_keeper::public_replay::PublicReplayError> {
    let (c, _) = inputs();
    let mut v: Value = serde_json::from_slice(MANIFEST).unwrap();
    mutator(&mut v);
    let facts: flashpoint_keeper::public_replay::Facts =
        serde_json::from_value(v["facts"].clone()).unwrap();
    v["facts_sha256"] = json!(hex(&flashpoint_keeper::store::digest_bytes(
        &serde_json::to_vec(&facts).unwrap()
    )));
    let bytes = serde_json::to_vec(&v).unwrap();
    let mut item = c.item("england-argentina-2026").unwrap().clone();
    item.sha256 = hex(&flashpoint_keeper::store::digest_bytes(&bytes));
    Manifest::from_bytes(&bytes, &item)
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn accelerated_delivery_preserves_goal_ttl_decisions_and_money_terms() {
    let reference = changed_manifest(|v| v["policies"]["transport"] = json!("model elapsed clock_ms; no compression")).unwrap();
    let accelerated = changed_manifest(|v| {
        v["policies"]["transport"] =
            json!("model ttl-preserving accelerated delivery v1");
    }).unwrap();
    let before = replay_preview(&reference, 1 << 63).unwrap();
    let after = replay_preview(&accelerated, 1 << 63).unwrap();
    assert_eq!(accelerated.delivery_elapsed_ms(5_700_000).unwrap(), 606_000);
    assert_eq!(after.config.ttl_ms, 300_000);
    assert_eq!(after.state.counters, before.state.counters);
    assert_eq!(after.state.birth_trace, before.state.birth_trace);
    assert_eq!(after.state.markets, before.state.markets);
    println!("FP005_ACCELERATED_DERIVED manifest={} prefix={} projection={}", hex(&accelerated.archive_digest), hex(&after.state.prefix_digest), hex(&after.projection.digest));
    for (old, new) in before.revisions.iter().zip(&after.revisions) {
        assert_eq!(old.clock, new.clock);
        assert_eq!(old.seq, new.seq);
        assert_eq!(old.action_id, new.action_id);
        for goal in reference.rows().iter().filter(|goal| {
            matches!(goal.action, flashpoint_keeper::events::ActionV1::Goal)
                && goal.seq <= old.seq
        }) {
            let old_first = before.revisions[(goal.seq - 1) as usize].ts;
            let new_first = after.revisions[(goal.seq - 1) as usize].ts;
            assert_eq!(old.ts - old_first > 300_000,
                new.ts - new_first > 300_000, "seq {} / goal {}", old.seq, goal.action_id);
        }
    }
}

#[test]
fn accelerated_delivery_keeps_native_availability_and_original_prefix() {
    let accelerated = changed_manifest(|v| {
        v["policies"]["transport"] =
            json!("model ttl-preserving accelerated delivery v1");
    }).unwrap();
    let schedule = PlaybackSchedule { start_ms: 100_000, observed_ms: 705_999 };
    assert!(materialize(&accelerated, 1 << 63, schedule).is_err());
    let rows = materialize(&accelerated, 1 << 63,
        PlaybackSchedule { observed_ms: 706_000, ..schedule }).unwrap();
    let elapsed: Vec<_> = rows.iter().map(|row| row.ts - schedule.start_ms).collect();
    assert_eq!(elapsed, vec![0, 0, 0, 1_000, 1_000, 2_000, 3_000,
        303_000, 304_000, 604_000, 605_000, 606_000]);
    assert!(accelerated.delivery_elapsed_ms(5_700_001).is_err());
    assert!(materialize(&accelerated, 1 << 63,
        PlaybackSchedule { start_ms: u64::MAX, observed_ms: u64::MAX }).is_err());
    assert!(flashpoint_keeper::public_replay::materialize_prefix(&accelerated, 1 << 63,
        PlaybackSchedule { start_ms: 100_000, observed_ms: 101_999 }, 6).is_err());
    assert_eq!(flashpoint_keeper::public_replay::materialize_prefix(&accelerated, 1 << 63,
        PlaybackSchedule { start_ms: 100_000, observed_ms: 102_000 }, 6).unwrap().len(), 6);
}
#[test]
fn accelerated_delivery_refuses_incompatible_fresh_and_stale_bounds() {
    let manifest = changed_manifest(|v| {
        v["policies"]["transport"] = json!("model ttl-preserving accelerated delivery v1");
        v["facts"]["goals"][1]["minute"] = json!("56");
        v["rows"][7]["clock_ms"] = json!(3_360_000);
        v["rows"][8]["clock_ms"] = json!(3_600_001);
        let rows = v["rows"].as_array_mut().unwrap();
        let mut extra = rows[8].clone();
        extra["clock_ms"] = json!(3_600_002);
        extra["action_id"] = json!(90);
        rows.insert(9, extra.clone());
        extra["clock_ms"] = json!(3_600_003);
        extra["action_id"] = json!(91);
        rows.insert(10, extra);
        for (index, row) in rows.iter_mut().enumerate() { row["seq"] = json!(index + 1); }
    }).unwrap();
    assert!(manifest.delivery_elapsed_ms(5_700_000).is_err());
    assert!(replay_preview(&manifest, 1 << 63).is_err());
}

#[test]
fn r2_elapsed_time_keeps_ttl_and_uses_the_new_goal_trigger() {
    let m = changed_manifest(|v| v["policies"]["transport"] = json!("model elapsed clock_ms; no compression")).unwrap();
    let p = replay_preview(&m, 1 << 63).unwrap();
    for (row, revision) in m.rows().iter().zip(&p.revisions) {
        assert_eq!(
            revision.ts, row.clock_ms,
            "elapsed source time at seq {}",
            row.seq
        );
    }
    assert_eq!(p.state.goals[&100].first_ts, 55 * 60_000);
    assert!(p.revisions[7].ts - p.state.goals[&100].first_ts > p.config.ttl_ms);
    assert!(p.revisions[9].ts - p.state.goals[&100].first_ts > p.config.ttl_ms);
    assert!(p.revisions[9].ts - p.state.goals[&101].first_ts > p.config.ttl_ms);
    assert_eq!(p.state.counters.stale, 8);
    assert_eq!(p.state.birth_trace[2].4, 102);
}

#[test]
fn r2_catalog_replays_a_second_synthetic_match_from_data() {
    // This is a synthetic parser/reducer fixture, not another historical source claim.
    let mut document: Value = serde_json::from_slice(MANIFEST).unwrap();
    document["policies"]["transport"] = json!("model elapsed clock_ms; no compression");
    document["match_id"] = json!("synthetic-blue-red-2026");
    document["date"] = json!("2026-08-01");
    document["sides"] = json!(["Blue City", "Red United"]);
    document["sources"][0]["url"] = json!("https://www.fifa.com/synthetic-blue-red");
    document["sources"][1]["url"] = json!("https://www.uefa.com/synthetic-blue-red");
    document["policies"]["minute_conflict"] =
        json!("Synthetic test minutes; not historical evidence.");
    document["policies"]["rights"] = json!("Synthetic test fixture; no article or media.");
    for (fact_index, goal_index, inert_index, minute, clock_ms) in [
        (0, 5, 6, "57", 57 * 60_000),
        (1, 7, 8, "73", 73 * 60_000),
        (2, 9, 10, "90+2", 92 * 60_000),
    ] {
        document["facts"]["goals"][fact_index]["minute"] = json!(minute);
        document["rows"][goal_index]["clock_ms"] = json!(clock_ms);
        document["rows"][inert_index]["clock_ms"] = json!(clock_ms + 1_000);
    }
    document["rows"][11]["clock_ms"] = json!(94 * 60_000);
    let facts: flashpoint_keeper::public_replay::Facts =
        serde_json::from_value(document["facts"].clone()).unwrap();
    document["facts_sha256"] = json!(hex(&flashpoint_keeper::store::digest_bytes(
        &serde_json::to_vec(&facts).unwrap()
    )));
    let bytes = serde_json::to_vec(&document).unwrap();
    let mut catalog: Value = serde_json::from_slice(CATALOG).unwrap();
    let mut item = catalog["items"][0].clone();
    item["match_id"] = document["match_id"].clone();
    item["date"] = document["date"].clone();
    item["sides"] = document["sides"].clone();
    item["manifest"] = json!("reconstructions/synthetic-blue-red-2026.json");
    item["sha256"] = json!(hex(&flashpoint_keeper::store::digest_bytes(&bytes)));
    catalog["items"].as_array_mut().unwrap().push(item);
    let catalog = Catalog::from_bytes(&serde_json::to_vec(&catalog).unwrap()).unwrap();
    assert_eq!(catalog.items.len(), 2);
    let manifest =
        Manifest::from_bytes(&bytes, catalog.item("synthetic-blue-red-2026").unwrap()).unwrap();
    let p = replay_preview(&manifest, (1 << 63) + 1).unwrap();
    assert_eq!(p.state.corrected_score(), [1, 2]);
    assert_eq!(p.state.markets.len(), 3);
    assert_eq!(p.revisions[5].ts, 57 * 60_000);
}
#[test]
fn generic_catalog_rejects_ambiguous_sides_minutes_and_unsafe_provenance() {
    for sides in [
        json!(["", "Blue"]),
        json!(["Blue", "Blue"]),
        json!(["Blue", "blue"]),
        json!([" Blue", "Red"]),
        json!(["Blue\n", "Red"]),
        json!(["x".repeat(81), "Red"]),
    ] {
        let mut c: Value = serde_json::from_slice(CATALOG).unwrap();
        c["items"][0]["sides"] = sides;
        assert!(Catalog::from_bytes(&serde_json::to_vec(&c).unwrap()).is_err());
    }
    for minute in [
        "0",
        "01",
        "121",
        "90+0",
        "90+16",
        "90+01",
        "90+3+1",
        "+3",
        "-1",
        "45.5",
        "999999999999999999999",
    ] {
        assert!(
            changed_manifest(|v| v["facts"]["goals"][0]["minute"] = json!(minute)).is_err(),
            "{minute}"
        );
    }
    for url in [
        "http://www.englandfootball.com/report",
        "https://user@www.englandfootball.com/report",
        "https://www.englandfootball.com/report?token=not-a-secret",
        "https://www.englandfootball.com/report#fragment",
        "https://www.englandfootball.com/../report",
        "https://www.englandfootball.com/%2e%2e/report",
        "https://www.englandfootball.com/\\report",
        "https://127.0.0.1/report",
        "https://10.0.0.1/report",
        "https://[::1]/report",
        "https://localhost/report",
        "https://keeper.local/report",
        "https://www.englandfootball.com:443/report",
        "https://www.englandfootball.com/report\n",
        "https://www.englandfootball.com/<report>",
        "https://www.englandfootball.com/\"report\"",
    ] {
        assert!(
            changed_manifest(|v| v["sources"][0]["url"] = json!(url)).is_err(),
            "{url}"
        );
    }
    assert!(changed_manifest(|v| v["sources"][1]["url"] = v["sources"][0]["url"].clone()).is_err());
    assert!(changed_manifest(|v| v["rows"][5]["clock_ms"] = json!(44 * 60_000)).is_err());
    assert!(changed_manifest(|v| v["rows"][11]["clock_ms"] = json!(136 * 60_000)).is_err());
    assert!(
        changed_manifest(|v| v["policies"]["transport"] = json!("model seq*1000 milliseconds"))
            .is_err()
    );
}

#[test]
fn minute_notation_accepts_bounded_added_time_from_manifest_data() {
    for (minute, elapsed) in [("120", 120 * 60_000), ("120+15", 135 * 60_000)] {
        let m = changed_manifest(|v| {
            v["policies"]["transport"] = json!("model elapsed clock_ms; no compression");
            v["facts"]["goals"][2]["minute"] = json!(minute);
            for row in [9, 10, 11] {
                v["rows"][row]["clock_ms"] = json!(elapsed);
            }
        })
        .unwrap();
        let p = replay_preview(&m, 1 << 63).unwrap();
        assert_eq!(p.revisions[9].ts, elapsed);
        assert_eq!(p.state.corrected_score(), [1, 2]);
    }
}

#[test]
fn missing_prefix_or_end_witness_stays_unknown() {
    let missing_h2 =
        changed_manifest(|v| v["rows"][4]["action"] = json!({"kind":"inert","value":"shot"}))
            .unwrap();
    let p = replay_preview(&missing_h2, 1 << 63).unwrap();
    assert!(p.state.markets.is_empty());
    assert!(p.state.birth_trace.is_empty());
    let missing_end = changed_manifest(|v| v["rows"][11]["attach_witness"] = json!(false)).unwrap();
    let p = replay_preview(&missing_end, 1 << 63).unwrap();
    assert!(p.state.markets.iter().all(|x| !x.eligible_to_settle));
}
#[test]
fn prefix_materializer_does_not_emit_future_rows_or_finality() {
    use flashpoint_keeper::public_replay::materialize_prefix;
    let m = changed_manifest(|v| v["policies"]["transport"] = json!("model elapsed clock_ms; no compression")).unwrap();
    let schedule = PlaybackSchedule {
        start_ms: 100000,
        observed_ms: 3400000,
    };
    let first = materialize_prefix(&m, 1 << 63, schedule, 6).unwrap();
    assert_eq!(first.len(), 6);
    assert_eq!(first.last().unwrap().seq, 6);
    assert!(first.last().unwrap().witness.is_none());
    assert!(materialize_prefix(&m, 1 << 63, schedule, 7).is_err());
    assert!(materialize_prefix(&m, 1 << 63, schedule, 0).is_err());
    assert!(materialize_prefix(&m, 1 << 63, schedule, 13).is_err());
    let resumed = materialize_prefix(
        &m,
        1 << 63,
        PlaybackSchedule {
            observed_ms: 5800000,
            ..schedule
        },
        12,
    )
    .unwrap();
    assert_eq!(&resumed[..6], &first);
    let original = replay_preview(&m, 1 << 63).unwrap();
    assert_eq!(resumed[5].action_id, original.revisions[5].action_id);
}
#[test]
fn schemas_limits_sequence_and_source_are_enforced() {
    for field in ["schema", "source", "first_seq", "ttl_ms"] {
        assert!(changed_manifest(|v| v[field] = json!("wrong")).is_err());
    }
    assert!(changed_manifest(|v| v["expected_final_score"] = json!([1, 2])).is_err());
    assert!(changed_manifest(|v| v["rows"][6]["seq"] = json!(8)).is_err());
    assert!(changed_manifest(|v| v["rows"][6]["clock_ms"] = json!(1)).is_err());
    assert!(changed_manifest(|v| v["rows"][0]["future_result"] = json!("YES")).is_err());
    assert!(changed_manifest(|v| v["rows"] = json!(vec![v["rows"][0].clone(); 4097])).is_err());
    let mut c: Value = serde_json::from_slice(CATALOG).unwrap();
    c["items"] = json!(vec![c["items"][0].clone(); 101]);
    assert!(Catalog::from_bytes(&serde_json::to_vec(&c).unwrap()).is_err());
    let (c, _) = inputs();
    assert!(Manifest::from_bytes(
        &vec![b' '; 65537],
        c.item("england-argentina-2026").unwrap()
    )
    .is_err());
    let mut item = c.item("england-argentina-2026").unwrap().clone();
    item.sha256 = "0".repeat(64);
    assert!(Manifest::from_bytes(MANIFEST, &item).is_err());
}
#[test]
fn starting_score_alone_cannot_birth_a_market() {
    let m = changed_manifest(|v| {
        v["facts"]["starting_score"] = json!([1, 0]);
        v["facts"]["goals"] = json!([]);
        v["rows"].as_array_mut().unwrap().truncate(5);
    })
    .unwrap();
    let p = replay_preview(&m, 1 << 63).unwrap();
    assert!(p.state.markets.is_empty());
    assert!(p.state.birth_trace.is_empty());
    assert!(p.state.stats_conflict);
}
#[test]
fn missing_witness_stays_unknown_and_unknown_reliability_is_not_admitted() {
    let m = changed_manifest(|v| v["rows"][11]["attach_witness"] = json!(false)).unwrap();
    let p = replay_preview(&m, 1 << 63).unwrap();
    assert!(p.state.markets.iter().all(|x| !x.eligible_to_settle));
    assert!(
        changed_manifest(|v| v["rows"][1]["action"]["value"]["reliable"] = Value::Null).is_err()
    );
    assert!(
        changed_manifest(|v| v["rows"][1]["action"]["value"]["reliable"] = json!(false)).is_err()
    );
    assert!(changed_manifest(|v| v["rows"][3]["attach_witness"] = json!(false)).is_ok());
}
#[test]
fn report_prefix_and_expectation_drift_are_refused() {
    let (_, m) = inputs();
    let p = replay_preview(&m, 1 << 63).unwrap();
    let mut e = Expectations::from_bytes(EXPECT).unwrap();
    e.counters.candidate += 1;
    assert!(e.check(&p).is_err());
    let e = Expectations::from_bytes(EXPECT).unwrap();
    let mut corrupt = p.clone();
    corrupt.revisions[11]
        .witness
        .as_mut()
        .unwrap()
        .prefix_digest[0] ^= 1;
    assert!(e.check(&corrupt).is_err());
    let mut corrupt = p.clone();
    corrupt.state.prefix_digest[0] ^= 1;
    assert!(e.check(&corrupt).is_err());
    let mut v: Value = serde_json::from_slice(EXPECT).unwrap();
    v["future_input"] = json!(true);
    assert!(Expectations::from_bytes(&serde_json::to_vec(&v).unwrap()).is_err());
}

#[test]
fn frozen_canonical_digests_bind_the_independent_feed_transcript() {
    use sha2::{Digest, Sha256};
    let (_, m) = inputs();
    let p = replay_preview(&m, 1 << 63).unwrap();
    let e = Expectations::from_bytes(EXPECT).unwrap();
    // Independently encode the documented feed transcript, excluding local witness fields.
    let mut seed = Sha256::new();
    seed.update(b"FP002:feed-prefix-seed:v1\0");
    seed.update([7]);
    seed.update((1u64 << 63).to_be_bytes());
    seed.update(m.archive_digest);
    let mut prefix: [u8; 32] = seed.finalize().into();
    for row in &p.revisions {
        let mut feed = row.clone();
        feed.witness = None;
        let bytes = serde_json::to_vec(&feed).unwrap();
        let mut next = Sha256::new();
        next.update(b"FP002:feed-prefix-step:v1\0");
        next.update(prefix);
        next.update((bytes.len() as u64).to_be_bytes());
        next.update(bytes);
        prefix = next.finalize().into();
        if row.seq == 6 {
            assert_eq!(
                hex(&prefix),
                "1eee6fce29f84d7255f6b3a554bab712f595ffa07819e2d73a6424359179cf79"
            );
        }
    }
    assert_eq!(hex(&prefix), e.canonical_prefix_digest);
    assert_eq!(
        hex(&Sha256::digest(&p.projection.bytes)),
        e.canonical_projection_digest
    );
    let mut wrong = e.clone();
    wrong.canonical_prefix_digest = "0".repeat(64);
    assert!(wrong.check(&p).is_err());
    let mut wrong = e.clone();
    wrong.canonical_projection_digest = "0".repeat(64);
    assert!(wrong.check(&p).is_err());
    e.check(&replay_preview(&m, (1 << 63) + 1).unwrap())
        .unwrap();
}

#[test]
fn approved_repository_artifacts_preserve_native_hero_oracle() {
    use flashpoint_keeper::public_replay::ApprovedPublicArtifacts;
    let approved = ApprovedPublicArtifacts::repository().expect("APPROVED_PUBLIC_ARTIFACTS_REQUIRED");
    let manifest = approved.manifest("england-argentina-2026").unwrap();
    let preview = replay_preview(manifest, 1 << 63).unwrap();
    Expectations::from_bytes(EXPECT).unwrap().check(&preview).unwrap();
    assert_eq!(preview.revisions.len(), 12);
    assert!(approved.manifest("unapproved-match-2026").is_err());
}

#[test]
fn approved_copy_requires_exact_catalog_and_manifest_bytes() {
    use flashpoint_keeper::public_replay::ApprovedPublicArtifacts;
    assert!(ApprovedPublicArtifacts::from_exact_bytes(CATALOG, MANIFEST).is_ok(), "APPROVED_PUBLIC_ARTIFACTS_REQUIRED");
    // Whitespace is valid JSON but is not the accepted repository artifact.
    let mut other_catalog = CATALOG.to_vec();
    other_catalog.push(b' ');
    assert!(Catalog::from_bytes(&other_catalog).is_ok());
    assert!(ApprovedPublicArtifacts::from_exact_bytes(&other_catalog, MANIFEST).is_err());
    let mut other_manifest = MANIFEST.to_vec();
    other_manifest.push(b' ');
    assert!(ApprovedPublicArtifacts::from_exact_bytes(CATALOG, &other_manifest).is_err());
    assert!(ApprovedPublicArtifacts::from_exact_bytes(b"{}", MANIFEST).is_err());
}

#[test]
fn source_seven_and_self_consistent_rights_hash_do_not_approve_artifacts() {
    use flashpoint_keeper::public_replay::ApprovedPublicArtifacts;
    let mut document: Value = serde_json::from_slice(MANIFEST).unwrap();
    document["policies"]["rights"] = json!("caller asserts public redistribution");
    let bytes = serde_json::to_vec(&document).unwrap();
    let mut catalog: Value = serde_json::from_slice(CATALOG).unwrap();
    catalog["items"][0]["sha256"] = json!(hex(&flashpoint_keeper::store::digest_bytes(&bytes)));
    let catalog_bytes = serde_json::to_vec(&catalog).unwrap();
    let caller_catalog = Catalog::from_bytes(&catalog_bytes).unwrap();
    // Control: legacy schema/digest validation accepts this forged approval.
    let legacy = Manifest::from_bytes(&bytes, caller_catalog.item("england-argentina-2026").unwrap()).unwrap();
    assert_eq!(legacy.config(1 << 63).source, 7);
    assert!(legacy.control_binding().is_ok());
    assert!(ApprovedPublicArtifacts::from_exact_bytes(&catalog_bytes, &bytes).is_err());
}

#[test]
fn relabeled_manifest_clone_cannot_mutate_approved_source() {
    use flashpoint_keeper::public_replay::ApprovedPublicArtifacts;
    let approved = ApprovedPublicArtifacts::repository().expect("APPROVED_PUBLIC_ARTIFACTS_REQUIRED");
    let mut caller_copy = approved.manifest("england-argentina-2026").unwrap().clone();
    caller_copy.archive_digest = [17; 32];
    caller_copy.match_id = "caller-label".into();
    assert!(caller_copy.control_binding().is_err());
    let source = approved.manifest("england-argentina-2026").unwrap();
    assert_eq!(source.control_binding().unwrap().0, "england-argentina-2026");
    Expectations::from_bytes(EXPECT).unwrap().check(&replay_preview(source, 1 << 63).unwrap()).unwrap();
}
