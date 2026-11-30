use flashpoint_keeper::{
    events::{
        advance_prefix, canonical_feed_bytes, decode_normalized, decode_revision, encode_revision,
        prefix_seed, ActionV1, ControlKindV1, CorrectionTargetV1, EndActionV1, InertKindV1,
        LocalFinalityWitnessV1, StatsEvidenceV1, UnsupportedCodeV1,
    },
    store::digest_bytes,
    txline::{normalize_txline, SourceContext},
};
use serde_json::{json, Value};

fn envelope(action: &str) -> Value {
    json!({"FixtureId":10,"Id":20,"Seq":2,"Ts":1000,"Type":"Soccer",
        "Action":action,"StatusId":2,"Confirmed":true,"Participant":1,
        "Clock":{"Seconds":30,"Running":true},"Stats":{"1":0,"2":0},
        "Data":null,"GameState":"scheduled","Score":{"1":9}})
}
fn normalize(
    value: &Value,
) -> flashpoint_keeper::events::Result<flashpoint_keeper::events::RevisionV1> {
    normalize_txline(
        &serde_json::to_vec(value).unwrap(),
        &SourceContext {
            source: 7,
            fixture: 10,
        },
    )
}
fn end() -> flashpoint_keeper::events::RevisionV1 {
    let mut value = envelope("halftime_finalised");
    value["StatusId"] = json!(3);
    normalize(&value).unwrap()
}
fn witness(revision: &flashpoint_keeper::events::RevisionV1) -> LocalFinalityWitnessV1 {
    LocalFinalityWitnessV1 {
        version: 1,
        source: revision.source,
        fixture: revision.fixture,
        period: 1,
        archive_digest: [3; 32],
        end_action: EndActionV1::HalfTimeFinalised,
        end_seq: revision.seq,
        through_seq: revision.seq,
        corrected_score: [0, 0],
        prefix_digest: [4; 32],
    }
}

#[test]
fn integer_maxima_and_exact_clock_are_retained() {
    let mut value = envelope("goal");
    for field in ["Id", "Seq", "Ts"] {
        value[field] = json!(u64::MAX);
    }
    value["Clock"]["Seconds"] = json!(u64::MAX / 1000);
    value["Stats"] = json!({"1":u32::MAX,"2":u32::MAX});
    let revision = normalize(&value).unwrap();
    assert_eq!(
        (revision.action_id, revision.seq, revision.ts),
        (u64::MAX, u64::MAX, u64::MAX)
    );
    assert_eq!(
        revision.clock.unwrap().milliseconds,
        (u64::MAX / 1000) * 1000
    );
    assert_eq!(
        revision.stats,
        StatsEvidenceV1::Full {
            side1: u32::MAX,
            side2: u32::MAX
        }
    );
    assert_eq!(
        decode_normalized(&encode_revision(&revision).unwrap()).unwrap(),
        revision
    );
}

#[test]
fn clock_overflow_fraction_negative_and_bad_bool_are_refused() {
    for bad in [
        json!(u64::MAX / 1000 + 1),
        json!(1.5),
        json!(-1),
        json!("2"),
    ] {
        let mut value = envelope("goal");
        value["Clock"]["Seconds"] = bad;
        assert!(normalize(&value).is_err());
    }
    let mut value = envelope("goal");
    value["Clock"]["Running"] = json!(1);
    assert!(normalize(&value).is_err());
}

#[test]
fn required_unsigned_fields_and_checked_stats_reject_lossy_inputs() {
    for field in ["FixtureId", "Id", "Seq", "Ts"] {
        for bad in [
            json!(-1),
            json!(1.5),
            json!("9007199254740993"),
            Value::Null,
        ] {
            let mut value = envelope("goal");
            value[field] = bad;
            assert!(normalize(&value).is_err());
        }
    }
    for bad in [
        json!(u64::from(u32::MAX) + 1),
        json!(-1),
        json!(0.5),
        json!("1"),
    ] {
        let mut value = envelope("goal");
        value["Stats"]["1"] = bad;
        assert!(normalize(&value).is_err());
    }
}

#[test]
fn source_context_binds_fixture_and_namespace() {
    let input = serde_json::to_vec(&envelope("goal")).unwrap();
    for source in [1, 2, 7] {
        assert_eq!(
            normalize_txline(
                &input,
                &SourceContext {
                    source,
                    fixture: 10
                }
            )
            .unwrap()
            .source,
            source
        );
    }
    assert!(normalize_txline(
        &input,
        &SourceContext {
            source: 9,
            fixture: 10
        }
    )
    .is_err());
    assert!(normalize_txline(
        &input,
        &SourceContext {
            source: 7,
            fixture: 11
        }
    )
    .is_err());
}

#[test]
fn player_details_and_static_game_state_are_not_durable_fields() {
    let mut value = envelope("shot");
    value["Participant"] = json!("synthetic-player");
    value["Data"] = json!({"PlayerName":"synthetic-player-secret","Nested":{"command":"DROP"}});
    let revision = normalize(&value).unwrap();
    assert_eq!(revision.scoring_side, None);
    assert_eq!(revision.action, ActionV1::Inert(InertKindV1::Shot));
    let encoded = encode_revision(&revision).unwrap();
    let text = String::from_utf8(encoded.normalized).unwrap();
    for forbidden in [
        "synthetic-player",
        "DROP",
        "scheduled",
        "Score",
        "PlayerName",
    ] {
        assert!(!text.contains(forbidden));
    }
    assert_eq!(revision.status_id, Some(2));
}

#[test]
fn goal_requires_supported_scoring_side_and_confirmation_is_typed() {
    for bad in [json!(0), json!(3), json!("1"), Value::Null] {
        let mut value = envelope("goal");
        value["Participant"] = bad;
        assert!(normalize(&value).is_err());
    }
    let mut value = envelope("goal");
    value["Confirmed"] = json!(1);
    assert!(normalize(&value).is_err());
    value["Confirmed"] = Value::Null;
    assert_eq!(normalize(&value).unwrap().confirmed, None);
    value["StatusId"] = json!(256);
    assert!(normalize(&value).is_err());
}

#[test]
fn amend_preserves_envelope_target_and_only_supported_patch_fields() {
    let mut value = envelope("action_amend");
    value["Id"] = json!(99);
    value["Seq"] = json!(900);
    value["StatusId"] = json!(2);
    value["Data"] = json!({"Action":"goal",
        "New":{"Clock":{"Seconds":100,"Running":false},"Participant":2,"StatusId":4,"Player":"strip-new"},
        "Previous":{"Clock":{"Seconds":99,"Running":true},"Participant":1,"StatusId":2,"Player":"strip-old"}});
    let revision = normalize(&value).unwrap();
    assert_eq!(
        (revision.action_id, revision.seq, revision.status_id),
        (99, 900, Some(2))
    );
    match &revision.action {
        ActionV1::Amend {
            target,
            new,
            previous,
        } => {
            assert_eq!(*target, CorrectionTargetV1::Goal);
            assert_eq!(new.clock.as_ref().unwrap().milliseconds, 100000);
            assert_eq!(new.status_id, Some(4));
            assert_eq!(new.scoring_side, Some(2));
            assert_eq!(previous.status_id, Some(2));
        }
        other => panic!("wrong typed action: {other:?}"),
    }
    let text = String::from_utf8(encode_revision(&revision).unwrap().normalized).unwrap();
    assert!(!text.contains("strip-"));
}

#[test]
fn recognized_inert_amendment_keeps_provenance_without_player_details() {
    let mut value = envelope("action_amend");
    value["Data"] = json!({"Action":"injury","New":{"Clock":{"Seconds":3},"Participant":"player"},"Previous":{"Clock":{"Seconds":2},"Participant":"old-player"}});
    match normalize(&value).unwrap().action {
        ActionV1::Amend {
            target,
            new,
            previous,
        } => {
            assert_eq!(target, CorrectionTargetV1::Inert(InertKindV1::Injury));
            assert_eq!((new.scoring_side, previous.scoring_side), (None, None));
        }
        _ => panic!("expected inert correction"),
    }
}

#[test]
fn discard_targets_envelope_id_without_data_replacement() {
    let mut value = envelope("action_discarded");
    value["Id"] = json!(77);
    value["Data"] = json!({"Id":999,"Participant":"must-strip"});
    let revision = normalize(&value).unwrap();
    assert_eq!(revision.action, ActionV1::Discard);
    assert_eq!(revision.action_id, 77);
    assert_eq!(revision.scoring_side, None);
}

#[test]
fn unknown_action_and_correction_have_fixed_codes_without_payload() {
    let revision = normalize(&envelope("unsafe-synthetic-new-score")).unwrap();
    assert_eq!(
        revision.action,
        ActionV1::Unsupported {
            code: UnsupportedCodeV1::Action
        }
    );
    assert!(
        !String::from_utf8(encode_revision(&revision).unwrap().normalized)
            .unwrap()
            .contains("unsafe-synthetic")
    );
    let mut value = envelope("action_amend");
    value["Data"] =
        json!({"Action":"unsafe-synthetic-phase","New":{"text":"never-store"},"Previous":{}});
    let revision = normalize(&value).unwrap();
    assert_eq!(
        revision.action,
        ActionV1::Unsupported {
            code: UnsupportedCodeV1::Correction
        }
    );
    assert!(
        !String::from_utf8(encode_revision(&revision).unwrap().normalized)
            .unwrap()
            .contains("never-store")
    );
}

#[test]
fn semantic_controls_are_distinct_from_inert_catalog() {
    for (name, kind) in [
        ("clock_adjustment", ControlKindV1::ClockAdjustment),
        ("score_adjustment", ControlKindV1::ScoreAdjustment),
        ("standby", ControlKindV1::Standby),
        ("possible", ControlKindV1::Possible),
        ("penalty_outcome", ControlKindV1::PenaltyOutcome),
    ] {
        assert_eq!(
            normalize(&envelope(name)).unwrap().action,
            ActionV1::Control(kind)
        );
    }
    for (name, action) in [
        ("var", ActionV1::Var),
        ("var_end", ActionV1::VarEnd),
        ("connected", ActionV1::Connected),
        ("disconnected", ActionV1::Disconnected),
        ("status", ActionV1::Status),
        ("halftime_finalised", ActionV1::HalfTimeFinalised),
        ("game_finalised", ActionV1::GameFinalised),
    ] {
        assert_eq!(normalize(&envelope(name)).unwrap().action, action);
    }
}

#[test]
fn whole_native_inert_catalog_is_explicitly_recognized() {
    for name in [
        "additional_time",
        "attack_possession",
        "comment",
        "corner",
        "danger_possession",
        "free_kick",
        "goal_kick",
        "high_danger_possession",
        "injury",
        "jersey",
        "kickoff",
        "kickoff_team",
        "lineup",
        "lineups",
        "pitch",
        "players_on_the_pitch",
        "players_on_the_pitch_adjustment",
        "players_warming_up",
        "possession",
        "red_card",
        "safe_possession",
        "shot",
        "substitution",
        "throw_in",
        "unreliable_corners",
        "unreliable_yellow_cards",
        "venue",
        "weather",
        "yellow_card",
        "penalty",
    ] {
        assert!(
            matches!(
                normalize(&envelope(name)).unwrap().action,
                ActionV1::Inert(_)
            ),
            "unrecognized catalog label {name}"
        );
    }
}

#[test]
fn absent_type_is_only_the_bounded_lineups_bootstrap_shape() {
    let mut value = envelope("lineups");
    value.as_object_mut().unwrap().remove("Type");
    value["StatusId"] = Value::Null;
    value["Clock"] = Value::Null;
    value["Stats"] = json!({});
    value["Seq"] = json!(901);
    assert!(normalize(&value).is_ok());
    for field in ["StatusId", "Clock", "Stats", "Action"] {
        let mut bad = value.clone();
        bad[field] = match field {
            "StatusId" => json!(1),
            "Clock" => json!({"Seconds":0}),
            "Stats" => json!({"1":0,"2":0}),
            _ => json!("goal"),
        };
        assert!(normalize(&bad).is_err());
    }
}

#[test]
fn foreign_sport_and_malformed_envelopes_fail_without_input_text() {
    let mut value = envelope("goal");
    value["Type"] = json!("Tennis");
    assert!(normalize(&value).is_err());
    for raw in [b"[]".as_slice(), b"null", b"{\"secret-payload\":"] {
        let error = normalize_txline(
            raw,
            &SourceContext {
                source: 7,
                fixture: 10,
            },
        )
        .unwrap_err();
        assert!(!error.to_string().contains("secret-payload"));
    }
    let mut value = envelope("action_amend");
    value["Data"] = json!({"Action":"goal","New":[],"Previous":{}});
    assert!(normalize(&value).is_err());
}

#[test]
fn full_partial_and_absent_stats_do_not_use_static_score() {
    let mut value = envelope("shot");
    for (stats, expected) in [
        (json!({}), StatsEvidenceV1::Absent),
        (
            json!({"1":0}),
            StatsEvidenceV1::Partial {
                side1: Some(0),
                side2: None,
            },
        ),
        (
            json!({"2":2}),
            StatsEvidenceV1::Partial {
                side1: None,
                side2: Some(2),
            },
        ),
        (
            json!({"1":0,"2":1,"extra":"strip"}),
            StatsEvidenceV1::Full { side1: 0, side2: 1 },
        ),
    ] {
        value["Stats"] = stats;
        assert_eq!(normalize(&value).unwrap().stats, expected);
    }
}

#[test]
fn canonical_codec_roundtrips_and_refuses_field_order_whitespace_and_extras() {
    let revision = normalize(&envelope("goal")).unwrap();
    let encoded = encode_revision(&revision).unwrap();
    assert_eq!(decode_revision(&encoded.normalized).unwrap(), revision);
    let mut spaced = encoded.normalized.clone();
    spaced.push(b' ');
    assert!(decode_revision(&spaced).is_err());
    let mut value: Value = serde_json::from_slice(&encoded.normalized).unwrap();
    value["player"] = json!("must-not-store");
    assert!(decode_revision(&serde_json::to_vec(&value).unwrap()).is_err());
    value.as_object_mut().unwrap().remove("player");
    assert!(decode_revision(&serde_json::to_vec(&value).unwrap()).is_err());
    let mut bad = revision.clone();
    bad.version = 2;
    assert!(encode_revision(&bad).is_err());
    let mut bad = revision.clone();
    bad.stats = StatsEvidenceV1::Partial {
        side1: Some(1),
        side2: Some(2),
    };
    assert!(encode_revision(&bad).is_err());
}

#[test]
fn outer_key_action_codec_and_digest_all_bind_the_canonical_revision() {
    let encoded = encode_revision(&normalize(&envelope("goal")).unwrap()).unwrap();
    for field in 0..6 {
        let mut bad = encoded.clone();
        match field {
            0 => bad.key.source = 1,
            1 => bad.key.fixture += 1,
            2 => bad.key.seq += 1,
            3 => bad.action_id += 1,
            4 => bad.codec_version += 1,
            _ => bad.digest[0] ^= 1,
        }
        assert!(decode_normalized(&bad).is_err());
    }
    let mut bad = encoded.clone();
    bad.normalized.push(b' ');
    bad.digest = digest_bytes(&bad.normalized);
    assert!(decode_normalized(&bad).is_err());
}

#[test]
fn witness_is_excluded_from_feed_prefix_but_included_in_durable_digest() {
    let revision = end();
    let mut witnessed = revision.clone();
    witnessed.witness = Some(witness(&revision));
    assert_eq!(
        canonical_feed_bytes(&revision).unwrap(),
        canonical_feed_bytes(&witnessed).unwrap()
    );
    let seed = prefix_seed(7, 10, [3; 32]).unwrap();
    assert_eq!(
        advance_prefix(seed, &revision).unwrap(),
        advance_prefix(seed, &witnessed).unwrap()
    );
    assert_ne!(
        encode_revision(&revision).unwrap().digest,
        encode_revision(&witnessed).unwrap().digest
    );
    assert_eq!(
        decode_normalized(&encode_revision(&witnessed).unwrap()).unwrap(),
        witnessed
    );
    assert_ne!(seed, prefix_seed(1, 10, [3; 32]).unwrap());
    assert_ne!(seed, prefix_seed(7, 11, [3; 32]).unwrap());
    assert_ne!(seed, prefix_seed(7, 10, [4; 32]).unwrap());
    let mut changed = revision.clone();
    changed.seq += 1;
    assert_ne!(
        advance_prefix(seed, &revision).unwrap(),
        advance_prefix(seed, &changed).unwrap()
    );
}

#[test]
fn witness_structurally_binds_real_end_identity_not_history_semantics() {
    let revision = end();
    for field in 0..8 {
        let mut bad = revision.clone();
        let mut w = witness(&revision);
        match field {
            0 => w.version = 2,
            1 => w.source = 1,
            2 => w.fixture += 1,
            3 => w.period = 2,
            4 => w.end_action = EndActionV1::GameFinalised,
            5 => w.end_seq += 1,
            6 => w.through_seq += 1,
            _ => bad.action = ActionV1::Goal,
        }
        bad.witness = Some(w);
        assert!(encode_revision(&bad).is_err());
    }
    let mut value = envelope("game_finalised");
    value["StatusId"] = json!(5);
    let mut revision = normalize(&value).unwrap();
    let mut w = witness(&revision);
    w.period = 2;
    w.end_action = EndActionV1::GameFinalised;
    revision.witness = Some(w);
    assert!(encode_revision(&revision).is_ok());
}

#[test]
fn prefix_chain_is_length_bound_domain_separated_and_deterministic() {
    let revision = normalize(&envelope("goal")).unwrap();
    let seed = prefix_seed(7, 10, [3; 32]).unwrap();
    let first = advance_prefix(seed, &revision).unwrap();
    assert_eq!(first, advance_prefix(seed, &revision).unwrap());
    assert_ne!(first, advance_prefix(first, &revision).unwrap());
    assert_ne!(
        first,
        digest_bytes(&canonical_feed_bytes(&revision).unwrap())
    );
    assert!(prefix_seed(3, 10, [3; 32]).is_err());
}

#[test]
fn suspend_rejects_bad_reliability_types_and_nonobject_data() {
    for data in [
        json!({"Reliable":1}),
        json!({"Reliable":"true"}),
        json!({"Reliable":[]}),
        json!([]),
        json!(true),
    ] {
        let mut value = envelope("suspend");
        value["Data"] = data;
        assert!(normalize(&value).is_err());
    }
}

#[test]
fn suspend_retains_only_typed_optional_reliability_and_roundtrips() {
    for (data, reliable) in [
        (json!({"Reliable":true}), Some(true)),
        (json!({"Reliable":false}), Some(false)),
        (json!({}), None),
        (json!({"Reliable":null}), None),
        (Value::Null, None),
    ] {
        let mut value = envelope("suspend");
        value["Data"] = data;
        let revision = normalize(&value).unwrap();
        assert_eq!(revision.action, ActionV1::Suspend { reliable });
        assert_eq!(
            decode_normalized(&encode_revision(&revision).unwrap()).unwrap(),
            revision
        );
    }
    let mut value = envelope("suspend");
    value.as_object_mut().unwrap().remove("Data");
    assert_eq!(
        normalize(&value).unwrap().action,
        ActionV1::Suspend { reliable: None }
    );
}
