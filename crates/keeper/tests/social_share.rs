use anchor_lang::prelude::Pubkey;
use flashpoint_keeper::indexer::accounting::{
    AccountingProjection, Availability, ExactRoi, MarketAccounting, OutcomeAccounting,
    PositionAccounting, SignedAmount, TerminalTransaction, UnavailableReason,
};
use flashpoint_keeper::indexer::read_api::{
    AnalyticsView, FinancialReadModel, ReadPeriod, ReadSnapshotCache,
};
use flashpoint_keeper::social::profile::PublicProfile;
use flashpoint_keeper::{indexer, social};
use market_client::state;
use serde_json::Value;
use std::collections::BTreeMap;

#[path = "../src/social/share.rs"]
mod share;
use share::{ShareError, ShareSelection, ShareSnapshot};

const NOW: i64 = 1_800_000_000;
const MARKET_ID: [u8; 32] = [17; 32];
const WALLET: [u8; 32] = [23; 32];

fn market_address(id: [u8; 32]) -> [u8; 32] {
    Pubkey::find_program_address(&[state::seeds::MARKET, &id], &market_client::ID)
        .0
        .to_bytes()
}
fn market(id: [u8; 32], status: u8) -> MarketAccounting {
    MarketAccounting {
        market_id: id,
        source_id: 7,
        fixture_id: u64::MAX,
        k: 2,
        template_id: 1,
        template_version: 1,
        question_key: [0; 32],
        birth_ref: [0; 32],
        terms_hash: [0; 32],
        admission_deadline_slot: 1,
        status,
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
        terminal: (status != state::status::OPEN).then_some(TerminalTransaction {
            slot: u64::MAX,
            signature: vec![3; 64],
            block_time: Some(NOW - 1),
        }),
        accruals: BTreeMap::new(),
        availability: Availability::Available,
    }
}
fn projection() -> AccountingProjection {
    let gross = 9_007_199_254_740_993u128;
    let entitlement = gross + 3;
    let profit = SignedAmount::difference(entitlement, gross);
    AccountingProjection {
        analytics: Default::default(),
        as_of: u64::MAX,
        availability: Availability::Available,
        markets: [(
            market_address(MARKET_ID),
            market(MARKET_ID, state::status::RESOLVED),
        )]
        .into(),
        positions: [(
            (market_address(MARKET_ID), WALLET),
            PositionAccounting {
                gross,
                winnings: entitlement,
                entitlement,
                profit: Some(profit),
                roi: ExactRoi::new(profit, gross),
                claimable: entitlement,
                buy_count: 1,
                ..PositionAccounting::default()
            },
        )]
        .into(),
        referrers: BTreeMap::new(),
        subjects: BTreeMap::new(),
        missing_prefix: BTreeMap::new(),
    }
}
fn model(projection: AccountingProjection) -> FinancialReadModel {
    FinancialReadModel::from_projection(projection, NOW).unwrap()
}
fn profile() -> PublicProfile {
    PublicProfile {
        wallet: WALLET,
        display_name: Some("Alice".into()),
        version: u64::MAX,
        x_link: None,
    }
}
fn selection() -> ShareSelection {
    ShareSelection {
        market_id: MARKET_ID,
        period: ReadPeriod::AllTime,
    }
}
fn pin(model: &FinancialReadModel, profile: &PublicProfile) -> ShareSnapshot {
    ShareSnapshot::pin(
        model,
        &mut ReadSnapshotCache::default(),
        profile,
        selection(),
        10,
    )
    .unwrap()
}
fn metadata(snapshot: &ShareSnapshot, profile: &PublicProfile) -> Value {
    serde_json::to_value(snapshot.render(profile, 11).unwrap().metadata).unwrap()
}
fn no_numbers(value: &Value) {
    match value {
        Value::Number(_) => panic!("lossy numeric wire value: {value}"),
        Value::Array(values) => values.iter().for_each(no_numbers),
        Value::Object(values) => {
            for (key, value) in values {
                if key == "schema_version" {
                    assert_eq!(value, &serde_json::json!(2));
                } else {
                    no_numbers(value);
                }
            }
        }
        _ => {}
    }
}

fn add_position(
    projection: &mut AccountingProjection,
    id: [u8; 32],
    wallet: [u8; 32],
    gross: u128,
    entitlement: u128,
) {
    projection
        .markets
        .entry(market_address(id))
        .or_insert_with(|| market(id, state::status::RESOLVED));
    let profit = SignedAmount::difference(entitlement, gross);
    projection.positions.insert(
        (market_address(id), wallet),
        PositionAccounting {
            gross,
            winnings: entitlement,
            entitlement,
            profit: Some(profit),
            roi: ExactRoi::new(profit, gross),
            claimable: entitlement,
            buy_count: 1,
            ..PositionAccounting::default()
        },
    );
}

#[test]
fn selected_completed_position_does_not_inherit_other_market_or_wallet_profit() {
    let profile = profile();
    let mut projection = projection();
    add_position(&mut projection, MARKET_ID, WALLET, 100, 100);
    add_position(&mut projection, [18; 32], WALLET, 1, 1001);
    add_position(&mut projection, MARKET_ID, [24; 32], 1, 9999);
    let value = metadata(&pin(&model(projection), &profile), &profile);
    assert_eq!(value["stats"]["profit"], "1000");
    assert_eq!(value["stats"]["gross"], "101");
    assert_eq!(value["position"]["kind"], "history");
    assert_eq!(value["position"]["wallet"], value["wallet"]);
    assert_eq!(value["position"]["market"], value["market"]);
    assert_eq!(value["position"]["gross"], "100");
    assert_eq!(value["position"]["profit"], "0");
    assert_eq!(value["position"]["roi"]["numerator"], "0");
    no_numbers(&value);
}

#[test]
fn open_paused_or_absent_completed_position_is_explicitly_null() {
    let profile = profile();
    for status in [
        state::status::OPEN,
        state::status::PAUSED,
        state::status::RESOLVED,
    ] {
        let mut projection = projection();
        projection
            .markets
            .insert(market_address(MARKET_ID), market(MARKET_ID, status));
        if status == state::status::RESOLVED {
            projection
                .positions
                .remove(&(market_address(MARKET_ID), WALLET));
        }
        add_position(&mut projection, [18; 32], WALLET, 1, 1001);
        let value = metadata(&pin(&model(projection), &profile), &profile);
        assert_eq!(value["stats"]["profit"], "1000");
        assert_eq!(value.get("position"), Some(&Value::Null));
    }
}

#[test]
fn selected_position_uses_the_requested_terminal_period() {
    let profile = profile();
    for period in [
        ReadPeriod::SevenDays,
        ReadPeriod::Match {
            source_id: 8,
            fixture_id: 9,
        },
    ] {
        let mut projection = projection();
        projection
            .markets
            .get_mut(&market_address(MARKET_ID))
            .unwrap()
            .terminal
            .as_mut()
            .unwrap()
            .block_time = Some(NOW - 7 * 86_400 - 1);
        add_position(&mut projection, [18; 32], WALLET, 1, 1001);
        let other = projection
            .markets
            .get_mut(&market_address([18; 32]))
            .unwrap();
        other.source_id = 8;
        other.fixture_id = 9;
        let snapshot = ShareSnapshot::pin(
            &model(projection),
            &mut ReadSnapshotCache::default(),
            &profile,
            ShareSelection {
                period,
                ..selection()
            },
            10,
        )
        .unwrap();
        let value = metadata(&snapshot, &profile);
        assert_eq!(value["stats"]["profit"], "1000");
        assert_eq!(value.get("position"), Some(&Value::Null));
    }
}

#[test]
fn incomplete_selected_position_keeps_every_amount_unknown() {
    let profile = profile();
    for missing_time in [false, true] {
        let mut projection = projection();
        let period = if missing_time {
            projection
                .markets
                .get_mut(&market_address(MARKET_ID))
                .unwrap()
                .terminal
                .as_mut()
                .unwrap()
                .block_time = None;
            ReadPeriod::SevenDays
        } else {
            projection.availability = Availability::Unavailable(vec![UnavailableReason::Coverage]);
            ReadPeriod::AllTime
        };
        let snapshot = ShareSnapshot::pin(
            &model(projection),
            &mut ReadSnapshotCache::default(),
            &profile,
            ShareSelection {
                period,
                ..selection()
            },
            10,
        )
        .unwrap();
        let value = metadata(&snapshot, &profile);
        let position = &value["position"];
        assert_eq!(position["availability"], "unavailable");
        assert!(!position["unknown_reasons"].as_array().unwrap().is_empty());
        for field in [
            "gross",
            "profit",
            "roi",
            "resolved_count",
            "void_refunded_volume",
            "buy_count",
            "winnings",
            "cashback",
            "entitlement",
            "paid",
            "claimable",
            "refund",
            "referral",
        ] {
            assert_eq!(position.get(field), Some(&Value::Null), "partial {field}");
        }
        no_numbers(&value);
    }
}

#[test]
fn selected_void_position_preserves_refund_and_excludes_roi() {
    let profile = profile();
    let mut projection = projection();
    projection.markets.insert(
        market_address(MARKET_ID),
        market(MARKET_ID, state::status::VOID),
    );
    projection.positions.insert(
        (market_address(MARKET_ID), WALLET),
        PositionAccounting {
            gross: 42,
            refund: 42,
            entitlement: 42,
            claimable: 42,
            ..PositionAccounting::default()
        },
    );
    let value = metadata(&pin(&model(projection), &profile), &profile);
    assert_eq!(value["position"]["status"], "void");
    assert_eq!(value["position"]["gross"], "42");
    assert_eq!(value["position"]["profit"], "0");
    assert_eq!(value["position"]["refund"], "42");
    assert_eq!(value["position"]["void_refunded_volume"], "42");
    assert_eq!(value["position"]["resolved_count"], "0");
    assert!(value["position"]["roi"].is_null());
}

#[test]
fn selected_position_preserves_full_u128_and_signed_decimal_strings() {
    let profile = profile();
    for (gross, entitlement, expected_profit) in [
        (u128::MAX, 0, format!("-{}", u128::MAX)),
        (1, u128::MAX, (u128::MAX - 1).to_string()),
    ] {
        let mut projection = projection();
        add_position(&mut projection, MARKET_ID, WALLET, gross, entitlement);
        let value = metadata(&pin(&model(projection), &profile), &profile);
        assert_eq!(value["position"]["gross"], gross.to_string());
        assert_eq!(value["position"]["profit"], expected_profit);
        assert_eq!(value["position"]["entitlement"], entitlement.to_string());
        no_numbers(&value);
    }
}

#[test]
fn selected_position_is_immutable_after_a_new_model_generation() {
    let profile = profile();
    let snapshot = pin(&model(projection()), &profile);
    let before = metadata(&snapshot, &profile);
    assert_eq!(before["position"]["profit"], "3");
    let mut changed = projection();
    changed.as_of = 42;
    add_position(&mut changed, MARKET_ID, WALLET, 42, 84);
    let newer = metadata(&pin(&model(changed), &profile), &profile);
    assert_eq!(newer["position"]["profit"], "42");
    assert_ne!(before["snapshot_id"], newer["snapshot_id"]);
    assert_eq!(
        metadata(&snapshot, &profile)["position"],
        before["position"]
    );
    assert_eq!(metadata(&snapshot, &profile)["as_of"], before["as_of"]);
}

#[test]
fn selected_position_is_not_truncated_by_history_page_size() {
    let profile = profile();
    let mut projection = projection();
    projection.markets.clear();
    projection.positions.clear();
    let mut ids: Vec<_> = (30u8..70).map(|byte| [byte; 32]).collect();
    ids.sort_by_key(|id| market_address(*id));
    let selected = *ids.last().unwrap();
    for id in ids {
        add_position(&mut projection, id, WALLET, 1, 2);
    }
    let snapshot = ShareSnapshot::pin(
        &model(projection),
        &mut ReadSnapshotCache::default(),
        &profile,
        ShareSelection {
            market_id: selected,
            ..selection()
        },
        10,
    )
    .unwrap();
    let value = metadata(&snapshot, &profile);
    assert_eq!(value["stats"]["profit"], "40");
    assert_eq!(
        value["position"]["market"],
        bs58::encode(market_address(selected)).into_string()
    );
    assert_eq!(value["position"]["profit"], "1");
}

#[test]
fn share_identity_is_distinct_for_selected_market_and_profile_version() {
    let mut profile = profile();
    let mut projection = projection();
    add_position(&mut projection, [18; 32], WALLET, 1, 2);
    let model = model(projection);
    let first = metadata(&pin(&model, &profile), &profile);
    let other = ShareSnapshot::pin(
        &model,
        &mut ReadSnapshotCache::default(),
        &profile,
        ShareSelection {
            market_id: [18; 32],
            ..selection()
        },
        10,
    )
    .unwrap();
    assert_ne!(
        first["snapshot_id"],
        metadata(&other, &profile)["snapshot_id"]
    );
    profile.version = 1;
    assert_ne!(
        first["snapshot_id"],
        metadata(&pin(&model, &profile), &profile)["snapshot_id"]
    );
}

#[test]
fn share_pins_exact_completed_stats_asof_coverage_and_consent() {
    let profile = profile();
    let snapshot = pin(&model(projection()), &profile);
    let value = metadata(&snapshot, &profile);
    assert_eq!(value["wallet"], bs58::encode(WALLET).into_string());
    assert_eq!(value["period"], "all-time");
    assert_eq!(value["as_of"], "18446744073709551615");
    assert_eq!(value["as_of_unix"], "1800000000");
    assert_eq!(value["profile_version"], "18446744073709551615");
    assert_eq!(value["expires_at"], "310");
    assert_eq!(value["commitment"], "finalized");
    assert_eq!(value["coverage"]["source"], "accounting_projection");
    assert_eq!(value["stats"]["gross"], "9007199254740993");
    assert_eq!(value["stats"]["profit"], "3");
    assert_eq!(value["stats"]["roi"]["numerator"], "3");
    assert_eq!(value["stats"]["roi"]["denominator"], "9007199254740993");
    assert_eq!(value["open_positions"], serde_json::json!([]));
    no_numbers(&value);
}

#[test]
fn reflink_preserves_immutable_market_and_wallet_identity() {
    let profile = profile();
    let snapshot = pin(&model(projection()), &profile);
    let value = metadata(&snapshot, &profile);
    let expected = format!(
        "/markets/1111111111111111111111111111111111111111111111111111111111111111?referrer={}",
        bs58::encode(WALLET).into_string()
    );
    assert_eq!(value["referrer_target"], expected);
    assert_eq!(
        value["market_id"],
        "1111111111111111111111111111111111111111111111111111111111111111"
    );
    assert_eq!(
        value["market"],
        bs58::encode(market_address(MARKET_ID)).into_string()
    );
    assert!(snapshot
        .render(&profile, 11)
        .unwrap()
        .html
        .contains(&format!("href=\"{expected}\"")));
}

#[test]
fn untrusted_unicode_markup_is_escaped_in_text_and_metadata_attributes() {
    let mut profile = profile();
    profile.display_name = Some("Юля <img src=x onerror='boom'> & \"x\"".into());
    let snapshot = pin(&model(projection()), &profile);
    let card = snapshot.render(&profile, 11).unwrap();
    assert!(card
        .html
        .contains("Юля &lt;img src=x onerror=&#39;boom&#39;&gt; &amp; &quot;x&quot;"));
    assert!(!card.html.contains("<img"));
    assert!(!card.html.contains("<script"));
    assert!(!card.html.contains("javascript:"));
    assert!(!card.html.contains("type=\"application/json\""));
}

#[test]
fn completed_public_stats_do_not_require_open_position_consent() {
    let profile = profile();
    let mut projection = projection();
    let open_id = [19; 32];
    projection.markets.insert(
        market_address(open_id),
        market(open_id, state::status::OPEN),
    );
    projection.positions.insert(
        (market_address(open_id), WALLET),
        PositionAccounting {
            gross: 42,
            shares: [99; 8],
            ..PositionAccounting::default()
        },
    );
    let snapshot = pin(&model(projection), &profile);
    let card = snapshot.render(&profile, 11).unwrap();
    let value = serde_json::to_value(card.metadata).unwrap();
    assert_eq!(value["stats"]["gross"], "9007199254740993");
    assert_eq!(value["open_positions"], serde_json::json!([]));
    assert!(!card.html.contains("Open position"));
}

#[test]
fn selected_share_is_not_lost_to_101_unrelated_open_positions() {
    let profile = profile();
    let mut projection = projection();
    for suffix in 30u8..=130 {
        let id = [suffix; 32];
        projection
            .markets
            .insert(market_address(id), market(id, state::status::OPEN));
        projection.positions.insert(
            (market_address(id), WALLET),
            PositionAccounting {
                gross: 42,
                shares: [99; 8],
                ..PositionAccounting::default()
            },
        );
    }
    projection.markets.insert(
        market_address(MARKET_ID),
        market(MARKET_ID, state::status::OPEN),
    );
    projection.positions.insert(
        (market_address(MARKET_ID), WALLET),
        PositionAccounting {
            gross: 42,
            shares: [99, 0, 0, 0, 0, 0, 0, 0],
            ..PositionAccounting::default()
        },
    );
    let model = model(projection);
    assert!(model.open_positions(WALLET).is_err());
    let value = metadata(&pin(&model, &profile), &profile);
    assert_eq!(value["open_positions"].as_array().unwrap().len(), 1);
    assert_eq!(value["open_positions"][0]["market_id"], "11".repeat(32));
    assert_eq!(value["open_positions"][0]["gross"], "42");
}

#[test]
fn public_open_details_are_bound_to_actual_selected_market_and_wallet() {
    let mut profile = profile();
    let mut projection = projection();
    projection.markets.insert(
        market_address(MARKET_ID),
        market(MARKET_ID, state::status::OPEN),
    );
    projection.positions.insert(
        (market_address(MARKET_ID), WALLET),
        PositionAccounting {
            gross: 9_007_199_254_740_993,
            shares: [u128::MAX, 3, 0, 0, 0, 0, 0, 0],
            buy_count: u64::MAX,
            ..PositionAccounting::default()
        },
    );
    projection.positions.insert(
        (market_address(MARKET_ID), [24; 32]),
        PositionAccounting {
            gross: 666,
            shares: [777; 8],
            ..PositionAccounting::default()
        },
    );
    let snapshot = pin(&model(projection), &profile);
    let value = metadata(&snapshot, &profile);
    assert_eq!(value["open_positions"].as_array().unwrap().len(), 1);
    assert_eq!(value["open_positions"][0]["gross"], "9007199254740993");
    assert_eq!(
        value["open_positions"][0]["buy_count"],
        "18446744073709551615"
    );
    assert_eq!(
        value["open_positions"][0]["shares_q64"][0],
        "340282366920938463463374607431768211455"
    );
    assert_eq!(
        value["open_positions"][0]["market_id"],
        "1111111111111111111111111111111111111111111111111111111111111111"
    );
    no_numbers(&value);
}

#[test]
fn metadata_version_drift_refuses_old_snapshot() {
    let mut profile = profile();
    let snapshot = pin(&model(projection()), &profile);
    let mut revoked = profile.clone();
    revoked.version = profile.version - 1;
    assert!(matches!(
        snapshot.render(&revoked, 11),
        Err(ShareError::ConsentChanged)
    ));
    let mut changed = profile.clone();
    changed.version = 1;
    assert!(matches!(
        snapshot.render(&changed, 11),
        Err(ShareError::ConsentChanged)
    ));
}

#[test]
fn cross_wallet_latest_profile_cannot_render_pinned_snapshot() {
    let profile = profile();
    let snapshot = pin(&model(projection()), &profile);
    let mut other = profile.clone();
    other.wallet = [24; 32];
    assert!(matches!(
        snapshot.render(&other, 11),
        Err(ShareError::WalletChanged)
    ));
}

#[test]
fn expiry_is_exact_and_clock_overflow_refuses_pin() {
    let profile = profile();
    let model = model(projection());
    let snapshot = pin(&model, &profile);
    assert!(snapshot.render(&profile, 309).is_ok());
    assert!(matches!(
        snapshot.render(&profile, 310),
        Err(ShareError::Expired)
    ));
    assert!(ShareSnapshot::pin(
        &model,
        &mut ReadSnapshotCache::default(),
        &profile,
        selection(),
        u64::MAX
    )
    .is_err());
}

#[test]
fn unavailable_money_remains_null_and_is_never_rendered_as_zero() {
    let profile = profile();
    let mut projection = projection();
    projection.availability = Availability::Unavailable(vec![UnavailableReason::Coverage]);
    let snapshot = pin(&model(projection), &profile);
    let card = snapshot.render(&profile, 11).unwrap();
    let value = serde_json::to_value(card.metadata).unwrap();
    assert_eq!(value["stats"]["availability"], "unavailable");
    assert!(value["stats"]["gross"].is_null());
    assert!(value["stats"]["profit"].is_null());
    assert!(value["stats"]["roi"].is_null());
    assert!(card.html.contains("Unavailable"));
    assert!(!card.html.contains("Profit (USDC atomic): 0"));
}

#[test]
fn unknown_or_forged_market_cannot_supply_referral_target() {
    let profile = profile();
    let read_model = model(projection());
    let selected = ShareSelection {
        market_id: [55; 32],
        ..selection()
    };
    assert!(matches!(
        ShareSnapshot::pin(
            &read_model,
            &mut ReadSnapshotCache::default(),
            &profile,
            selected,
            10
        ),
        Err(ShareError::UnknownMarket)
    ));
    let mut projection = projection();
    let market = projection
        .markets
        .remove(&market_address(MARKET_ID))
        .unwrap();
    projection.markets.insert([55; 32], market);
    let model = model(projection);
    assert!(ShareSnapshot::pin(
        &model,
        &mut ReadSnapshotCache::default(),
        &profile,
        selection(),
        10
    )
    .is_err());
}

#[test]
fn match_selection_pins_the_exact_requested_period() {
    let profile = profile();
    let model = model(projection());
    let valid = ShareSelection {
        period: ReadPeriod::Match {
            source_id: 7,
            fixture_id: u64::MAX,
        },
        ..selection()
    };
    let snapshot = ShareSnapshot::pin(
        &model,
        &mut ReadSnapshotCache::default(),
        &profile,
        valid,
        10,
    )
    .unwrap();
    assert_eq!(
        metadata(&snapshot, &profile)["period"],
        "match:7:18446744073709551615"
    );
    let empty = ShareSelection {
        period: ReadPeriod::Match {
            source_id: 8,
            fixture_id: u64::MAX,
        },
        ..selection()
    };
    let empty_snapshot = ShareSnapshot::pin(
        &model,
        &mut ReadSnapshotCache::default(),
        &profile,
        empty,
        10,
    )
    .unwrap();
    let empty_value = metadata(&empty_snapshot, &profile);
    assert_eq!(empty_value["period"], "match:8:18446744073709551615");
    assert!(empty_value["stats"]["profit"].is_null());
}

#[test]
fn two_wallet_profiles_never_merge_financial_stats_or_referrers() {
    let profile = profile();
    let mut projection = projection();
    projection.positions.insert(
        (market_address(MARKET_ID), [24; 32]),
        PositionAccounting {
            gross: 42,
            entitlement: 43,
            winnings: 43,
            profit: Some(SignedAmount::difference(43, 42)),
            roi: ExactRoi::new(SignedAmount::difference(43, 42), 42),
            claimable: 43,
            ..PositionAccounting::default()
        },
    );
    let model = model(projection);
    let first = metadata(&pin(&model, &profile), &profile);
    let other = PublicProfile {
        wallet: [24; 32],
        ..profile.clone()
    };
    let second = metadata(&pin(&model, &other), &other);
    assert_eq!(first["stats"]["profit"], "3");
    assert_eq!(second["stats"]["profit"], "1");
    assert_eq!(second["stats"]["gross"], "42");
    assert_ne!(first["referrer_target"], second["referrer_target"]);
}

#[test]
fn optional_metadata_absence_is_distinct_from_version_zero_and_rechecked() {
    let model = model(projection());
    let mut cache = ReadSnapshotCache::default();
    let snapshot =
        ShareSnapshot::pin_public(&model, &mut cache, WALLET, None, selection(), 10).unwrap();
    let card = snapshot.render_public(WALLET, None, 11).unwrap();
    assert_eq!(card.metadata.schema_version, 2);
    assert!(card.metadata.profile_version.is_none());
    let mut created = profile();
    created.version = 0;
    assert!(matches!(
        snapshot.render_public(WALLET, Some(&created), 11),
        Err(ShareError::ConsentChanged)
    ));
    let with_profile =
        ShareSnapshot::pin_public(&model, &mut cache, WALLET, Some(&created), selection(), 10)
            .unwrap();
    assert_ne!(
        snapshot
            .render_public(WALLET, None, 11)
            .unwrap()
            .metadata
            .snapshot_id,
        with_profile
            .render(&created, 11)
            .unwrap()
            .metadata
            .snapshot_id
    );
    assert!(matches!(
        with_profile.render_public(WALLET, None, 11),
        Err(ShareError::ConsentChanged)
    ));
}

#[test]
fn share_expiry_is_capped_by_the_original_financial_root() {
    let profile = profile();
    let snapshot = pin(&model(projection()), &profile)
        .bind_financial_snapshot(&"a".repeat(64), 15)
        .unwrap();
    let card = snapshot.render(&profile, 14).unwrap();
    assert_eq!(card.metadata.financial_snapshot_id, "a".repeat(64));
    assert_eq!(card.metadata.expires_at, "15");
    assert!(matches!(
        snapshot.render(&profile, 15),
        Err(ShareError::Expired)
    ));
}

#[test]
fn share_coverage_is_the_existing_lifetime_root_fence_for_partial_seven_days() {
    let profile = profile();
    let mut projection = projection();
    projection
        .markets
        .get_mut(&market_address(MARKET_ID))
        .unwrap()
        .terminal
        .as_mut()
        .unwrap()
        .block_time = None;
    let model = model(projection);
    let root_coverage = serde_json::to_value(
        model
            .wallet_analytics(WALLET, AnalyticsView::Summary, ReadPeriod::AllTime)
            .unwrap()
            .coverage,
    )
    .unwrap();
    for period in [ReadPeriod::SevenDays, ReadPeriod::AllTime] {
        let snapshot = ShareSnapshot::pin(
            &model,
            &mut ReadSnapshotCache::default(),
            &profile,
            ShareSelection {
                period,
                ..selection()
            },
            10,
        )
        .unwrap();
        let value = metadata(&snapshot, &profile);
        assert_eq!(value["coverage"], root_coverage);
        assert_eq!(
            value["period"],
            if period == ReadPeriod::SevenDays {
                "7d"
            } else {
                "all-time"
            }
        );
        if period == ReadPeriod::SevenDays {
            assert_eq!(value["stats"]["availability"], "unavailable");
            assert_eq!(value["stats"]["profit"], Value::Null);
            assert_eq!(value["position"]["availability"], "unavailable");
            assert_eq!(value["position"]["gross"], Value::Null);
        }
    }
}

#[test]
fn share_root_coverage_does_not_fabricate_missing_analytics_admission() {
    let profile = profile();
    let model = model(projection());
    let value = metadata(&pin(&model, &profile), &profile);
    assert_eq!(value["coverage"]["complete"], false);
    assert!(value["coverage"]["unknown_reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|reason| reason == "missing_or_wrong_binding"));
    assert_eq!(value["coverage"]["origin_admitted"], Value::Null);
    assert_eq!(value["coverage"]["census_slot"], Value::Null);
    assert_eq!(value["coverage"]["intervals"], serde_json::json!([]));
}

#[test]
fn projection_only_context_is_explicitly_null_and_openapi_context_is_closed() {
    let profile = profile();
    let value = metadata(&pin(&model(projection()), &profile), &profile);
    assert_eq!(value.get("position_context"), Some(&Value::Null));
    let api: Value = serde_json::from_str(include_str!("../../../docs/api/openapi.json")).unwrap();
    let schemas = &api["components"]["schemas"];
    let context = &schemas["CompletedPositionContext"];
    assert_eq!(context["type"], "object");
    assert_eq!(context["additionalProperties"], false);
    let properties = context["properties"].as_object().unwrap();
    let required = context["required"].as_array().unwrap();
    assert_eq!(properties.len(), 16);
    assert_eq!(required.len(), properties.len());
    for (field, schema) in properties {
        assert!(required.iter().any(|v| v == field));
        assert_eq!(schema["type"], "string");
    }
    let share = &schemas["SocialShareMetadata"];
    assert!(share["required"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "position_context"));
    assert_eq!(
        share["properties"]["position_context"]["anyOf"],
        serde_json::json!([
        {"$ref":"#/components/schemas/CompletedPositionContext"}, {"type":"null"}])
    );
}

#[test]
fn share_snapshot_digest_binds_optional_profile_and_position_context() {
    share::snapshot_tests::snapshot_v3_binds_the_complete_context_and_existing_profile_market_time_inputs();
}

#[test]
fn share_period_and_fixture_bind_same_financial_fence() {
    use flashpoint_keeper::indexer::accounting::AnalyticsAccounting;
    use flashpoint_keeper::indexer::read_api::{AnalyticsQuery, AnalyticsRoot};
    let profile = profile();
    for unknown_terminal_time in [false, true] {
        let mut projection = projection();
        add_position(&mut projection, MARKET_ID, WALLET, 100, 130);
        add_position(&mut projection, [18; 32], WALLET, 200, 1200);
        let other = projection
            .markets
            .get_mut(&market_address([18; 32]))
            .unwrap();
        other.fixture_id = 42;
        other.terminal.as_mut().unwrap().block_time = Some(NOW - 8 * 86_400);
        if unknown_terminal_time {
            projection
                .markets
                .get_mut(&market_address(MARKET_ID))
                .unwrap()
                .terminal
                .as_mut()
                .unwrap()
                .block_time = None;
        }
        projection.analytics = AnalyticsAccounting {
            genesis: Some([8; 32]),
            program: Some(market_client::ID.to_bytes()),
            ..Default::default()
        };
        let model = model(projection);
        let mut cache = ReadSnapshotCache::default();
        let query = AnalyticsQuery {
            root: AnalyticsRoot::Wallet(WALLET),
            view: AnalyticsView::Summary,
            period: ReadPeriod::AllTime,
            outcome: None,
            metric: None,
            limit: 50,
        };
        let root = cache
            .analytics_query(&model, &query, None, None, 10)
            .unwrap();
        let token = root["snapshot_id"].as_str().unwrap();
        let periods = [
            (ReadPeriod::AllTime, "all-time", "300", "1030", true),
            (ReadPeriod::SevenDays, "7d", "100", "30", true),
            (
                ReadPeriod::Match {
                    source_id: 7,
                    fixture_id: u64::MAX,
                },
                "match:7:18446744073709551615",
                "100",
                "30",
                true,
            ),
            (
                ReadPeriod::Match {
                    source_id: 7,
                    fixture_id: 42,
                },
                "match:7:42",
                "200",
                "1000",
                false,
            ),
        ];
        for (period, wire_period, gross, profit, selected) in periods {
            let (frozen, original_expiry) = cache
                .wallet_analytics_root(&model, token, WALLET, period, 309)
                .unwrap();
            assert_eq!(original_expiry, 310);
            let snapshot = ShareSnapshot::pin(
                &frozen,
                &mut ReadSnapshotCache::default(),
                &profile,
                ShareSelection {
                    period,
                    ..selection()
                },
                309,
            )
            .unwrap()
            .bind_financial_snapshot(token, original_expiry)
            .unwrap();
            let value =
                serde_json::to_value(snapshot.render(&profile, 309).unwrap().metadata).unwrap();
            for field in [
                "as_of",
                "as_of_unix",
                "commitment",
                "coverage",
                "expires_at",
            ] {
                assert_eq!(
                    value[field], root[field],
                    "{wire_period}: common root field {field}"
                );
            }
            assert_eq!(value["financial_snapshot_id"], token);
            assert_eq!(value["period"], wire_period);
            if unknown_terminal_time && period == ReadPeriod::SevenDays {
                assert_eq!(value["stats"]["availability"], "unavailable");
                assert_eq!(value["stats"]["gross"], Value::Null);
                assert_eq!(value["stats"]["profit"], Value::Null);
                assert_eq!(value["position"]["availability"], "unavailable");
                assert_eq!(value["position"]["gross"], Value::Null);
                assert!(value["stats"]["unknown_reasons"]
                    .as_array()
                    .unwrap()
                    .contains(&Value::String("missing_terminal_time".into())));
            } else {
                assert_eq!(value["stats"]["availability"], "available");
                assert_eq!(value["stats"]["gross"], gross);
                assert_eq!(value["stats"]["profit"], profit);
                if selected {
                    assert_eq!(value["position"]["gross"], "100");
                    assert_eq!(value["position"]["profit"], "30");
                } else {
                    assert_eq!(value["position"], Value::Null);
                }
            }
            assert!(matches!(
                snapshot.render(&profile, original_expiry),
                Err(ShareError::Expired)
            ));
        }
        assert_eq!(cache.retained_snapshots(), 1);
    }
}
