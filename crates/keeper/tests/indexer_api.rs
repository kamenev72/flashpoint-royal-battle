use flashpoint_keeper::indexer::accounting::{
    AccountingProjection, Availability, ExactRoi, MarketAccounting, OutcomeAccounting,
    PositionAccounting, ReferrerAccounting, SignedAmount, TerminalTransaction, UnavailableReason,
};
use flashpoint_keeper::indexer::read_api::{
    FinancialReadModel, LeaderboardMetric, ReadApiError, ReadPeriod, ReadQuery, ReadSnapshotCache,
    MAX_SNAPSHOTS,
};
use market_client::state;
use serde_json::Value;
use std::collections::BTreeMap;

const NOW: i64 = 1_800_000_000;
fn market(id: u8, time: Option<i64>, status: u8) -> MarketAccounting {
    MarketAccounting {
        market_id: [id; 32],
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
        event_seq: u64::MAX,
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
        terminal: (status == state::status::RESOLVED || status == state::status::VOID).then_some(
            TerminalTransaction {
                slot: u64::MAX,
                signature: vec![3; 64],
                block_time: time,
            },
        ),
        accruals: BTreeMap::new(),
        availability: Availability::Available,
    }
}
fn projection() -> AccountingProjection {
    AccountingProjection {
        as_of: u64::MAX,
        availability: Availability::Available,
        markets: BTreeMap::new(),
        positions: BTreeMap::new(),
        referrers: BTreeMap::new(),
        subjects: BTreeMap::new(),
        missing_prefix: BTreeMap::new(),
        analytics: Default::default(),
    }
}
fn add(p: &mut AccountingProjection, market_id: u8, wallet: u8, gross: u128, entitlement: u128) {
    p.markets.insert(
        [market_id; 32],
        market(market_id, Some(NOW - 1), state::status::RESOLVED),
    );
    let profit = SignedAmount::difference(entitlement, gross);
    p.positions.insert(
        ([market_id; 32], [wallet; 32]),
        PositionAccounting {
            gross,
            entitlement,
            winnings: entitlement,
            profit: Some(profit),
            roi: ExactRoi::new(profit, gross),
            claimable: entitlement,
            buy_count: 1,
            ..PositionAccounting::default()
        },
    );
}
fn model(p: AccountingProjection) -> FinancialReadModel {
    FinancialReadModel::from_projection(p, NOW).unwrap()
}
fn page(m: &FinancialReadModel, q: &ReadQuery) -> Value {
    ReadSnapshotCache::default().query(m, q, None, 10).unwrap()
}
fn no_numbers(v: &Value) {
    match v {
        Value::Number(_) => panic!("numeric JSON wire value: {v}"),
        Value::Array(a) => a.iter().for_each(no_numbers),
        Value::Object(o) => o.values().for_each(no_numbers),
        _ => {}
    }
}
fn money_null(row: &Value) {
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
    ] {
        if let Some(value) = row.get(field) {
            assert!(value.is_null(), "{field} leaked {value}");
        }
    }
}

// A complete empty accounting history: one canonical Config sequence, its
// same-bank census and native referral vault, with no alternative money owner.
fn coverage_snapshot() -> flashpoint_keeper::indexer::store::IndexSnapshot {
    use anchor_lang::solana_program::program_pack::Pack;
    use anchor_lang::{prelude::Pubkey, AccountSerialize, AnchorSerialize, Discriminator};
    use anchor_spl::token::spl_token::state::{Account, AccountState};
    use flashpoint_keeper::indexer::reconcile;
    use flashpoint_keeper::indexer::store::{
        CanonicalReceipt, IndexBinding, IndexSnapshot, StoredReceipt,
    };
    use flashpoint_keeper::rpc::{AccountSnapshot, RpcAccount};
    use flashpoint_keeper::store::digest_bytes;
    use market_client::events::{ConfigChanged, GlobalEnvelope};
    use serde_json::json;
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
    let census = json!({"context_slot":"10","usdc_mint":vec![7;32],"accounts":[{
        "pubkey":config.to_bytes(),"owner":program.to_bytes(),"data":data,
        "executable":false,"lamports":"1","rent_epoch":"0","space":data.len().to_string()
    }]});
    let event = ConfigChanged {
        envelope: GlobalEnvelope {
            schema_version: 1,
            subject: config,
            subject_seq: 1,
            slot: 1,
            unix_ts: 0,
        },
    };
    let authority = Pubkey::find_program_address(&[b"__event_authority"], &program).0;
    let mut wire = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
    wire.extend(ConfigChanged::DISCRIMINATOR);
    event.serialize(&mut wire).unwrap();
    let b58 = |bytes: &[u8]| bs58::encode(bytes).into_string();
    let raw = json!({"version":"legacy","slot":1,"blockTime":1,"transaction":{
        "signatures":[b58(&[3;64])],"message":{"header":{"numRequiredSignatures":1,
        "numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":2},
        "accountKeys":[b58(&[4;32]),program.to_string(),authority.to_string()],
        "recentBlockhash":b58(&[5;32]),"instructions":[{"programIdIndex":1,"accounts":[2],"data":""}]}},
        "meta":{"err":null,"innerInstructions":[{"index":0,"instructions":[{
        "programIdIndex":1,"accounts":[2],"data":b58(&wire),"stackHeight":2}]}]}});
    let binding = IndexBinding {
        genesis: [8; 32],
        program: program.to_bytes(),
        abi_digest: flashpoint_keeper::indexer::run::abi_digest(),
        manifest_digest: [9; 32],
    };
    let witness = json!({"genesis":binding.genesis,"program":binding.program,
        "abi_digest":binding.abi_digest,"elf_digest":vec![10;32],
        "genesis_config_digest":vec![11;32],"initial_census_digest":vec![12;32]});
    let mut token_data = vec![0; Account::LEN];
    Account::pack(
        Account {
            mint: account.usdc_mint,
            owner: config,
            amount: 0,
            state: AccountState::Initialized,
            ..Default::default()
        },
        &mut token_data,
    )
    .unwrap();
    let vaults = AccountSnapshot {
        context_slot: 10,
        accounts: vec![Some(RpcAccount {
            owner: anchor_spl::token::ID.to_bytes(),
            space: Some(token_data.len() as u64),
            data: token_data,
            executable: false,
            lamports: 1,
            rent_epoch: 0,
        })],
    };
    let snapshot = IndexSnapshot {
        watermark: 10,
        binding: Some(binding),
        cursor: serde_json::to_vec(&json!({"witness":witness,"finalized":{"origin_scanned":true}}))
            .unwrap(),
        coverage: serde_json::to_vec(&json!({"complete":true,"origin_admitted":true,
            "as_of":"10","census_slot":"10"}))
        .unwrap(),
        census: serde_json::to_vec(&census).unwrap(),
        vaults: reconcile::encode_vault_snapshot(&[vault.to_bytes()], &vaults).unwrap(),
        canonical_receipts: vec![CanonicalReceipt {
            context: StoredReceipt {
                genesis: [8; 32],
                program: program.to_bytes(),
                signature: vec![3; 64],
                slot: 1,
                block_hash: [6; 32],
                context_slot: 10,
                finalized: true,
                raw_digest: digest_bytes(&serde_json::to_vec(&raw).unwrap()),
                raw,
                block_ordinal: 0,
            },
        }],
        ..Default::default()
    };
    reconcile::prove_conservation(
        &flashpoint_keeper::indexer::accounting::project_accounting(&snapshot).unwrap(),
        &flashpoint_keeper::indexer::run::decode_census(&snapshot.census).unwrap(),
        &vaults,
    )
    .unwrap();
    snapshot
}
fn snapshot_page(snapshot: &flashpoint_keeper::indexer::store::IndexSnapshot) -> Value {
    let model = FinancialReadModel::from_snapshot(snapshot, NOW).unwrap();
    page(
        &model,
        &ReadQuery {
            period: ReadPeriod::AllTime,
            ..ReadQuery::history()
        },
    )
}
fn refuse_coverage(snapshot: &flashpoint_keeper::indexer::store::IndexSnapshot) {
    let result = snapshot_page(snapshot);
    assert_eq!(result["coverage"]["complete"], false);
    assert!(result["coverage"]["intervals"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(result["coverage"]["unknown_reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|reason| reason == "invalid_coverage_origin"));
}

#[test]
fn coverage_interval_requires_typed_full_origin() {
    let mut snapshot = coverage_snapshot();
    let mut cursor: Value = serde_json::from_slice(&snapshot.cursor).unwrap();
    cursor["witness"] = serde_json::json!({});
    snapshot.cursor = serde_json::to_vec(&cursor).unwrap();
    refuse_coverage(&snapshot);
}
#[test]
fn legacy_local_coverage_requires_exact_bound_witness() {
    let original = coverage_snapshot();
    let result = snapshot_page(&original);
    assert_eq!(result["coverage"]["complete"], true);
    assert_eq!(
        result["coverage"]["intervals"],
        serde_json::json!([{"from":"0","to":"10"}])
    );
    for field in ["genesis", "program", "abi_digest"] {
        let mut snapshot = original.clone();
        let mut cursor: Value = serde_json::from_slice(&snapshot.cursor).unwrap();
        cursor["witness"][field] = serde_json::json!(vec![99; 32]);
        snapshot.cursor = serde_json::to_vec(&cursor).unwrap();
        refuse_coverage(&snapshot);
    }
}
#[test]
fn external_cursor_not_local_slot0_witness() {
    let original = coverage_snapshot();
    for field in ["kind", "external", "slot"] {
        let mut snapshot = original.clone();
        let mut cursor: Value = serde_json::from_slice(&snapshot.cursor).unwrap();
        cursor["witness"][field] = serde_json::json!("external-genesis");
        snapshot.cursor = serde_json::to_vec(&cursor).unwrap();
        refuse_coverage(&snapshot);
    }
}
#[test]
fn missing_origin_never_labels_all_time_complete() {
    let mut snapshot = coverage_snapshot();
    snapshot.cursor = b"{}".to_vec();
    refuse_coverage(&snapshot);
}
#[test]
fn coverage_census_context_must_match_committed_prefix() {
    let mut snapshot = coverage_snapshot();
    let mut coverage: Value = serde_json::from_slice(&snapshot.coverage).unwrap();
    coverage["census_slot"] = serde_json::json!("11");
    snapshot.coverage = serde_json::to_vec(&coverage).unwrap();
    refuse_coverage(&snapshot);
}
#[test]
fn external_declaration_and_nonzero_continuity_cannot_mint_coverage() {
    let original = coverage_snapshot();
    for declaration in [
        serde_json::json!({"kind":"external-genesis","complete":true,"origin_slot":"0"}),
        serde_json::json!({"schema":"flashpoint.coverage-origin/v1","kind":"continuity",
            "origin_slot":"5","to":"10","census_slot":"10"}),
    ] {
        let mut snapshot = original.clone();
        let mut coverage: Value = serde_json::from_slice(&snapshot.coverage).unwrap();
        coverage["origin"] = declaration;
        snapshot.coverage = serde_json::to_vec(&coverage).unwrap();
        refuse_coverage(&snapshot);
    }
}
#[test]
fn legacy_witness_arrays_and_digests_are_not_generic_flags() {
    let original = coverage_snapshot();
    for value in [
        serde_json::json!(vec![10; 31]),
        serde_json::json!(vec![0; 32]),
        serde_json::json!(true),
    ] {
        let mut snapshot = original.clone();
        let mut cursor: Value = serde_json::from_slice(&snapshot.cursor).unwrap();
        cursor["witness"]["elf_digest"] = value;
        snapshot.cursor = serde_json::to_vec(&cursor).unwrap();
        refuse_coverage(&snapshot);
    }
}
fn local_coverage_origin(
    snapshot: &flashpoint_keeper::indexer::store::IndexSnapshot,
) -> flashpoint_keeper::indexer::read_api::CoverageOrigin {
    use flashpoint_keeper::indexer::{history::OriginWitness, read_api::CoverageOrigin};
    let binding = snapshot.binding.as_ref().unwrap();
    CoverageOrigin::from_local(
        &OriginWitness {
            genesis: binding.genesis,
            program: binding.program,
            abi_digest: binding.abi_digest,
            elf_digest: [10; 32],
            slot: 0,
            signature: None,
            genesis_config_digest: [11; 32],
            initial_census_digest: [12; 32],
        },
        binding,
        snapshot.watermark,
        &snapshot.census,
    )
    .unwrap()
}
#[test]
fn versioned_local_coverage_roundtrip_preserves_actual_origin_context() {
    let mut snapshot = coverage_snapshot();
    let origin = local_coverage_origin(&snapshot);
    assert_eq!(origin.origin_slot(), 0);
    assert_eq!(origin.census_slot(), 10);
    assert_eq!(origin.to(), 10);
    let mut coverage: Value = serde_json::from_slice(&snapshot.coverage).unwrap();
    coverage["origin"] = origin.to_value().unwrap();
    snapshot.coverage = serde_json::to_vec(&coverage).unwrap();
    snapshot.cursor = b"{}".to_vec();
    let result = snapshot_page(&snapshot);
    assert_eq!(result["coverage"]["complete"], true);
    assert_eq!(
        result["coverage"]["intervals"],
        serde_json::json!([{"from":"0","to":"10"}])
    );
    no_numbers(&result);
}
#[test]
fn versioned_coverage_origin_rejects_schema_binding_digest_and_prefix_drift() {
    let original = coverage_snapshot();
    let wire = local_coverage_origin(&original).to_value().unwrap();
    for (path, value) in [
        (
            vec!["schema"],
            serde_json::json!("flashpoint.coverage-origin/v2"),
        ),
        (
            vec!["binding", "manifest_digest"],
            serde_json::json!(vec![99; 32]),
        ),
        (vec!["census_digest"], serde_json::json!(vec![99; 32])),
        (vec!["census_slot"], serde_json::json!("9")),
        (vec!["to"], serde_json::json!("11")),
        (vec!["origin_slot"], serde_json::json!("5")),
        (vec!["origin_slot"], serde_json::json!("00")),
        (vec!["proof", "kind"], serde_json::json!("external-genesis")),
        (vec!["proof", "elf_digest"], serde_json::json!(vec![0; 32])),
        (vec!["proof", "extra"], serde_json::json!(true)),
        (vec!["binding", "extra"], serde_json::json!(true)),
        (vec!["extra"], serde_json::json!(true)),
    ] {
        let mut snapshot = original.clone();
        let mut origin = wire.clone();
        let mut target = &mut origin;
        for field in path {
            target = &mut target[field];
        }
        *target = value;
        let mut coverage: Value = serde_json::from_slice(&snapshot.coverage).unwrap();
        coverage["origin"] = origin;
        snapshot.coverage = serde_json::to_vec(&coverage).unwrap();
        refuse_coverage(&snapshot);
    }
    let mut snapshot = original.clone();
    let mut coverage: Value = serde_json::from_slice(&snapshot.coverage).unwrap();
    coverage["origin"] = wire;
    snapshot.coverage = serde_json::to_vec(&coverage).unwrap();
    let mut census: Value = serde_json::from_slice(&snapshot.census).unwrap();
    census["accounts"][0]["lamports"] = serde_json::json!("2");
    snapshot.census = serde_json::to_vec(&census).unwrap();
    refuse_coverage(&snapshot);
}
#[test]
fn local_coverage_constructor_rejects_continuity_and_declarations() {
    use flashpoint_keeper::indexer::{history::OriginWitness, read_api::CoverageOrigin};
    let snapshot = coverage_snapshot();
    let binding = snapshot.binding.as_ref().unwrap();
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
    let mut changed = witness.clone();
    changed.slot = 5;
    assert!(CoverageOrigin::from_local(&changed, binding, 10, &snapshot.census).is_err());
    changed = witness.clone();
    changed.signature = Some([1; 64]);
    assert!(CoverageOrigin::from_local(&changed, binding, 10, &snapshot.census).is_err());
    changed = witness.clone();
    changed.abi_digest = [99; 32];
    assert!(CoverageOrigin::from_local(&changed, binding, 10, &snapshot.census).is_err());
    assert!(CoverageOrigin::from_local(&witness, binding, 11, &snapshot.census).is_err());
}
#[test]
fn coverage_origin_parser_has_a_closed_byte_budget() {
    for field in ["cursor", "coverage"] {
        let mut snapshot = coverage_snapshot();
        let bytes = vec![b' '; 65_537];
        if field == "cursor" {
            snapshot.cursor = bytes;
        } else {
            snapshot.coverage = bytes;
        }
        assert!(matches!(
            FinancialReadModel::from_snapshot(&snapshot, NOW),
            Err(ReadApiError::SnapshotCapacity)
        ));
    }
}
#[test]
fn duplicate_origin_fields_cannot_hide_a_continuity_claim() {
    let mut snapshot = coverage_snapshot();
    let mut coverage: Value = serde_json::from_slice(&snapshot.coverage).unwrap();
    coverage["origin"] = local_coverage_origin(&snapshot).to_value().unwrap();
    let raw = serde_json::to_string(&coverage).unwrap();
    snapshot.coverage = raw
        .replace(
            "\"origin_slot\":\"0\"",
            "\"origin_slot\":\"5\",\"origin_slot\":\"0\"",
        )
        .into_bytes();
    refuse_coverage(&snapshot);
}

#[test]
fn wire_preserves_signed_unsigned_precision() {
    let mut p = projection();
    add(&mut p, 1, 2, u128::MAX, 0);
    p.positions.get_mut(&([1; 32], [2; 32])).unwrap().buy_count = u64::MAX;
    p.referrers.insert(
        [2; 32],
        ReferrerAccounting {
            accrued: u128::MAX,
            claimable: u64::MAX.into(),
            ..ReferrerAccounting::default()
        },
    );
    let m = model(p);
    let history = page(&m, &ReadQuery::history());
    let row = &history["rows"][0];
    assert_eq!(history["as_of"], u64::MAX.to_string());
    assert_eq!(row["gross"], u128::MAX.to_string());
    assert_eq!(row["profit"], format!("-{}", u128::MAX));
    assert_eq!(row["buy_count"], u64::MAX.to_string());
    assert_eq!(row["roi"]["numerator"], format!("-{}", u128::MAX));
    assert_eq!(row["roi"]["denominator"], u128::MAX.to_string());
    assert_eq!(row["terminal_time"], (NOW - 1).to_string());
    let portfolio = page(&m, &ReadQuery::portfolio([2; 32]));
    assert_eq!(
        portfolio["rows"][0]["referral"]["accrued"],
        u128::MAX.to_string()
    );
    assert_eq!(history["commitment"], "finalized");
    assert_eq!(history["units"]["amount"], "usdc_atomic");
    no_numbers(&history);
    no_numbers(&portfolio);
}

#[test]
fn incomplete_not_ranked_zero() {
    let mut p = projection();
    add(&mut p, 1, 2, 100, 0);
    p.availability = Availability::Unavailable(vec![UnavailableReason::MissingConservation]);
    let m = model(p);
    let history = page(&m, &ReadQuery::history());
    money_null(&history["rows"][0]);
    assert_eq!(history["rows"][0]["availability"], "unavailable");
    let portfolio = page(&m, &ReadQuery::portfolio([2; 32]));
    money_null(&portfolio["rows"][0]);
    assert!(portfolio["rows"][0]["referral"].is_null());
    let board = page(&m, &ReadQuery::leaderboard(LeaderboardMetric::Profit));
    assert!(board["rows"].as_array().unwrap().is_empty());
    assert_eq!(board["excluded_wallets"], "1");
    assert_eq!(board["availability"], "unavailable");
}

#[test]
fn market_unavailability_guards_every_position_field() {
    let mut p = projection();
    add(&mut p, 1, 2, 100, 30);
    p.markets.get_mut(&[1; 32]).unwrap().availability =
        Availability::Unavailable(vec![UnavailableReason::MissingPrefix {
            expected: 9,
            found: 7,
        }]);
    let m = model(p);
    money_null(&page(&m, &ReadQuery::history())["rows"][0]);
    money_null(&page(&m, &ReadQuery::portfolio([2; 32]))["rows"][0]);
    assert!(
        page(&m, &ReadQuery::leaderboard(LeaderboardMetric::Profit))["rows"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn roi_exact_order_no_overflow() {
    let mut p = projection();
    add(&mut p, 1, 2, u128::MAX, 2);
    add(&mut p, 1, 3, u128::MAX - 1, 2);
    add(&mut p, 1, 4, u128::MAX - 1, 2);
    add(&mut p, 1, 5, 0, 0);
    let m = model(p);
    let board = page(&m, &ReadQuery::leaderboard(LeaderboardMetric::Roi));
    let wallets: Vec<_> = board["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["wallet"].as_str().unwrap())
        .collect();
    let expected: Vec<_> = [3, 4, 2]
        .iter()
        .map(|n| bs58::encode([*n; 32]).into_string())
        .collect();
    assert_eq!(wallets, expected);
    assert_eq!(board["excluded_wallets"], "1");
}

#[test]
fn cursor_filter_snapshot_expiry_refused() {
    let mut p = projection();
    for w in 2..5 {
        add(&mut p, 1, w, 100, w.into());
    }
    let m = model(p);
    let mut q = ReadQuery::history();
    q.limit = 1;
    let mut cache = ReadSnapshotCache::default();
    let first = cache.query(&m, &q, None, 10).unwrap();
    let cursor = first["next_cursor"].as_str().unwrap();
    assert_eq!(
        cache.query(&m, &q, Some("bad cursor"), 11),
        Err(ReadApiError::InvalidCursor)
    );
    let mut changed = q.clone();
    changed.period = ReadPeriod::AllTime;
    assert_eq!(
        cache.query(&m, &changed, Some(cursor), 11),
        Err(ReadApiError::CursorContext)
    );
    changed = q.clone();
    changed.wallet = Some([2; 32]);
    assert_eq!(
        cache.query(&m, &changed, Some(cursor), 11),
        Err(ReadApiError::CursorContext)
    );
    changed = q.clone();
    changed.metric = LeaderboardMetric::Roi;
    assert_eq!(
        cache.query(&m, &changed, Some(cursor), 11),
        Err(ReadApiError::CursorContext)
    );
    assert_eq!(
        cache.query(&m, &q, Some(cursor), 310),
        Err(ReadApiError::ExpiredCursor)
    );
}

#[test]
fn next_page_is_pinned_after_new_terminal_data() {
    let mut p = projection();
    add(&mut p, 1, 2, 100, 2);
    add(&mut p, 1, 3, 100, 3);
    let old = model(p.clone());
    let mut q = ReadQuery::history();
    q.limit = 1;
    let mut cache = ReadSnapshotCache::default();
    let first = cache.query(&old, &q, None, 10).unwrap();
    add(&mut p, 9, 4, 100, 999);
    let current = model(p);
    let next = cache
        .query(&current, &q, first["next_cursor"].as_str(), 11)
        .unwrap();
    assert_eq!(next["snapshot_id"], first["snapshot_id"]);
    assert_eq!(
        next["rows"][0]["wallet"],
        bs58::encode([3; 32]).into_string()
    );
    let fresh = cache.query(&current, &q, None, 11).unwrap();
    assert_ne!(fresh["snapshot_id"], first["snapshot_id"]);
    assert_eq!(fresh["total_rows"], "3");
}

#[test]
fn bounded_snapshot_eviction_refuses_old_cursor() {
    let mut p = projection();
    add(&mut p, 1, 2, 100, 2);
    add(&mut p, 1, 3, 100, 3);
    let m = model(p);
    let mut q = ReadQuery::history();
    q.limit = 1;
    let mut cache = ReadSnapshotCache::default();
    let first = cache.query(&m, &q, None, 10).unwrap();
    for _ in 0..MAX_SNAPSHOTS {
        cache.query(&m, &q, None, 11).unwrap();
    }
    assert_eq!(cache.retained_snapshots(), MAX_SNAPSHOTS);
    assert_eq!(
        cache.query(&m, &q, first["next_cursor"].as_str(), 11),
        Err(ReadApiError::InvalidCursor)
    );
}

#[test]
fn period_uses_full_cost_basis() {
    let mut p = projection();
    add(&mut p, 1, 2, 1_000, 1_500);
    add(&mut p, 9, 2, 900, 0);
    p.markets
        .get_mut(&[9; 32])
        .unwrap()
        .terminal
        .as_mut()
        .unwrap()
        .block_time = Some(NOW - 8 * 86_400);
    let m = model(p);
    let mut q = ReadQuery::portfolio([2; 32]);
    let recent = page(&m, &q);
    assert_eq!(recent["rows"][0]["gross"], "1000");
    assert_eq!(recent["rows"][0]["profit"], "500");
    q.period = ReadPeriod::AllTime;
    assert_eq!(page(&m, &q)["rows"][0]["gross"], "1900");
    q.period = ReadPeriod::Match {
        source_id: 7,
        fixture_id: u64::MAX,
    };
    assert_eq!(page(&m, &q)["rows"][0]["gross"], "1900");
}

#[test]
fn missing_terminal_time_unavailable_for_seven_days() {
    let mut p = projection();
    add(&mut p, 1, 2, 100, 200);
    p.markets
        .get_mut(&[1; 32])
        .unwrap()
        .terminal
        .as_mut()
        .unwrap()
        .block_time = None;
    p.markets.get_mut(&[1; 32]).unwrap().availability =
        Availability::Unavailable(vec![UnavailableReason::MissingTerminalTime]);
    p.availability = Availability::Unavailable(vec![UnavailableReason::MissingTerminalTime]);
    let m = model(p);
    let mut q = ReadQuery::portfolio([2; 32]);
    let recent = page(&m, &q);
    money_null(&recent["rows"][0]);
    assert_eq!(recent["rows"][0]["availability"], "unavailable");
    q.period = ReadPeriod::AllTime;
    assert_eq!(page(&m, &q)["rows"][0]["profit"], "100");
}

#[test]
fn public_dto_no_privateprofile_or_rawreceipt() {
    let mut p = projection();
    add(&mut p, 1, 2, 100, 200);
    add(&mut p, 8, 2, 999, 999);
    p.markets
        .insert([8; 32], market(8, None, state::status::OPEN));
    let m = model(p);
    let history = page(&m, &ReadQuery::history());
    assert_eq!(history["rows"].as_array().unwrap().len(), 1);
    let wire = serde_json::to_string(&history).unwrap();
    for forbidden in [
        "raw_receipt",
        "signature",
        "private_profile",
        "profile",
        "oauth",
        "token",
        "shares",
    ] {
        assert!(!wire.contains(forbidden), "private field {forbidden}");
    }
    assert!(history["rows"][0]["terminal_time"].is_string());
}

#[test]
fn void_and_referral_do_not_change_trader_roi() {
    let mut p = projection();
    add(&mut p, 1, 2, 100, 150);
    add(&mut p, 9, 2, 900, 900);
    p.markets.get_mut(&[9; 32]).unwrap().status = state::status::VOID;
    let pos = p.positions.get_mut(&([9; 32], [2; 32])).unwrap();
    pos.profit = Some(SignedAmount::ZERO);
    pos.roi = None;
    pos.refund = 900;
    pos.paid = 900;
    p.referrers.insert(
        [2; 32],
        ReferrerAccounting {
            accrued: 9_000,
            swept: 8_000,
            claimable: 7_000,
            paid: 1_000,
            ..ReferrerAccounting::default()
        },
    );
    let m = model(p);
    let row = &page(&m, &ReadQuery::portfolio([2; 32]))["rows"][0];
    assert_eq!(row["profit"], "50");
    assert_eq!(row["roi"]["denominator"], "100");
    assert_eq!(row["resolved_count"], "1");
    assert_eq!(row["void_refunded_volume"], "900");
    assert_eq!(row["referral"]["paid"], "1000");
}

#[test]
fn page_limits_and_aggregate_overflow_are_explicit() {
    let mut p = projection();
    add(&mut p, 1, 2, u128::MAX, 0);
    add(&mut p, 9, 2, 1, 0);
    let m = model(p);
    let mut q = ReadQuery::history();
    assert_eq!(q.limit, 25);
    q.limit = 101;
    assert_eq!(
        ReadSnapshotCache::default().query(&m, &q, None, 10),
        Err(ReadApiError::InvalidLimit)
    );
    q.limit = 0;
    assert_eq!(
        ReadSnapshotCache::default().query(&m, &q, None, 10),
        Err(ReadApiError::InvalidLimit)
    );
    assert!(page(&m, &ReadQuery::portfolio([2; 32]))["rows"][0]["profit"].is_null());
    assert!(
        page(&m, &ReadQuery::leaderboard(LeaderboardMetric::Profit))["rows"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn excluded_incomplete_wallet_keeps_page_unavailability_and_reason() {
    let mut p = projection();
    add(&mut p, 1, 2, 100, 200);
    p.markets.get_mut(&[1; 32]).unwrap().availability =
        Availability::Unavailable(vec![UnavailableReason::MissingPrefix {
            expected: 9,
            found: 7,
        }]);
    let board = page(
        &model(p),
        &ReadQuery::leaderboard(LeaderboardMetric::Profit),
    );
    assert_eq!(board["availability"], "unavailable");
    assert_eq!(board["coverage"]["complete"], false);
    assert!(board["coverage"]["unknown_reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|reason| reason == "missing_prefix:9:7"));
}

#[test]
fn aggregate_count_overflow_hides_all_financial_fields() {
    let mut p = projection();
    add(&mut p, 1, 2, 100, 200);
    add(&mut p, 9, 2, 100, 200);
    p.positions.get_mut(&([1; 32], [2; 32])).unwrap().buy_count = u64::MAX;
    let row = &page(&model(p), &ReadQuery::portfolio([2; 32]))["rows"][0];
    assert_eq!(row["availability"], "unavailable");
    money_null(row);
    assert!(row["referral"].is_null());
}

#[test]
fn unknown_wallet_is_unavailable_and_snapshot_rows_are_bounded() {
    let empty = model(projection());
    let row = &page(&empty, &ReadQuery::portfolio([9; 32]))["rows"][0];
    assert_eq!(row["availability"], "unavailable");
    money_null(row);
    let mut p = projection();
    p.markets
        .insert([1; 32], market(1, Some(NOW - 1), state::status::RESOLVED));
    for n in 0..=flashpoint_keeper::indexer::read_api::MAX_ROWS {
        let mut wallet = [0; 32];
        wallet[..8].copy_from_slice(&(n as u64).to_be_bytes());
        p.positions.insert(
            ([1; 32], wallet),
            PositionAccounting {
                gross: 1,
                entitlement: 2,
                ..PositionAccounting::default()
            },
        );
    }
    let mut cache = ReadSnapshotCache::default();
    assert_eq!(
        cache.query(&model(p), &ReadQuery::history(), None, 10),
        Err(ReadApiError::SnapshotCapacity)
    );
    assert_eq!(cache.retained_snapshots(), 0);
}

#[test]
fn share_market_identity_is_derived_from_existing_committed_model() {
    let immutable_id = [91; 32];
    let key = anchor_lang::prelude::Pubkey::find_program_address(
        &[b"market", &immutable_id],
        &market_client::ID,
    )
    .0
    .to_bytes();
    let mut p = projection();
    let mut m = market(91, None, state::status::OPEN);
    m.market_id = immutable_id;
    p.markets.insert(key, m.clone());
    assert_eq!(model(p.clone()).market_address(immutable_id), Some(key));
    assert_eq!(model(p.clone()).market_address([92; 32]), None);
    p.markets.clear();
    p.markets.insert([91; 32], m);
    assert_eq!(model(p).market_address(immutable_id), None);
}

#[test]
fn open_share_values_keep_wallet_identity_precision_and_unavailability() {
    let immutable_id = [93; 32];
    let key = anchor_lang::prelude::Pubkey::find_program_address(
        &[b"market", &immutable_id],
        &market_client::ID,
    )
    .0
    .to_bytes();
    let mut p = projection();
    p.markets.insert(key, market(93, None, state::status::OPEN));
    p.positions.insert(
        (key, [1; 32]),
        PositionAccounting {
            gross: u128::MAX,
            buy_count: u64::MAX,
            shares: [u128::MAX; 8],
            ..PositionAccounting::default()
        },
    );
    let current = model(p.clone());
    assert!(current.open_positions([2; 32]).unwrap().is_empty());
    let rows = current.open_positions([1; 32]).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].gross.as_deref(),
        Some(u128::MAX.to_string().as_str())
    );
    assert_eq!(
        rows[0].buy_count.as_deref(),
        Some(u64::MAX.to_string().as_str())
    );
    assert_eq!(
        rows[0].shares_q64.as_ref().unwrap(),
        &vec![u128::MAX.to_string(); 2]
    );
    p.availability = Availability::Unavailable(vec![UnavailableReason::Coverage]);
    let rows = model(p).open_positions([1; 32]).unwrap();
    assert_eq!(rows[0].availability, "unavailable");
    assert!(rows[0].gross.is_none());
    assert!(rows[0].buy_count.is_none());
    assert!(rows[0].shares_q64.is_none());
}

// CP5 reuses the native receipt/genesis/conservation owners from
// indexer_accounting. Public synthetic bytes prove the local mechanism only.
mod cp5_native {
    use super::*;
    use anchor_lang::{prelude::Pubkey, AccountSerialize, AnchorSerialize, Discriminator};
    use flashpoint_keeper::indexer::accounting::project_accounting;
    use flashpoint_keeper::indexer::store::{
        CanonicalReceipt, IndexBinding, IndexSnapshot, StoredReceipt,
    };
    use flashpoint_keeper::store::digest_bytes;
    use market_client::events::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_SCRATCH_NONCE: AtomicU64 = AtomicU64::new(0);

    fn scratch_dir_at(timestamp: u128) -> std::io::Result<std::path::PathBuf> {
        for _ in 0..16 {
            let nonce = NEXT_SCRATCH_NONCE
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |nonce| {
                    nonce.checked_add(1)
                })
                .map_err(|_| std::io::Error::other("scratch nonce exhausted"))?;
            let dir = std::env::temp_dir().join(format!(
                "fp005-indexer-{}-{timestamp}-{nonce}",
                std::process::id()
            ));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(dir),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "scratch allocation collision limit reached",
        ))
    }

    pub(super) fn scratch_dir() -> std::path::PathBuf {
        scratch_dir_at(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        )
        .unwrap()
    }

    #[test]
    fn scratch_allocations_with_same_timestamp_keep_live_stores_independent() {
        use flashpoint_keeper::store::Store;

        let timestamp = 1_800_000_000_000_000_000;
        let first = scratch_dir_at(timestamp).unwrap();
        let first_store = Store::open(first.join("index.sqlite")).unwrap();
        let sentinel = first.join("public-sentinel");
        std::fs::write(&sentinel, b"first live fixture").unwrap();
        let second = match scratch_dir_at(timestamp) {
            Ok(dir) => dir,
            Err(error) => {
                drop(first_store);
                std::fs::remove_dir_all(&first).unwrap();
                panic!("second scratch allocation failed: {error:?}");
            }
        };
        let second_store = Store::open(second.join("index.sqlite")).unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"first live fixture");
        assert!(!second.join("public-sentinel").exists());
        drop(second_store);
        std::fs::remove_dir_all(&second).unwrap();
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"first live fixture");
        drop(first_store);
        std::fs::remove_dir_all(first).unwrap();
    }

    fn key(n: u8) -> Pubkey {
        Pubkey::new_from_array([n; 32])
    }
    fn env(m: Pubkey, n: u64, slot: u64) -> MarketEnvelope {
        MarketEnvelope {
            schema_version: 1,
            market: m,
            event_seq: n,
            slot,
            unix_ts: -999,
        }
    }
    fn push<T: AnchorSerialize + Discriminator>(
        s: &mut IndexSnapshot,
        event: T,
        slot: u64,
        time: Option<i64>,
    ) {
        let program = market_client::ID;
        let auth = Pubkey::find_program_address(&[b"__event_authority"], &program).0;
        let mut wire = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
        wire.extend(T::DISCRIMINATOR);
        event.serialize(&mut wire).unwrap();
        let sig = [(s.canonical_receipts.len() + 1) as u8; 64];
        let enc = |b: &[u8]| bs58::encode(b).into_string();
        let raw = json!({"version":"legacy","slot":slot,"blockTime":time,"transaction":{"signatures":[enc(&sig)],"message":{"header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":2},"accountKeys":[enc(key(3).as_ref()),enc(program.as_ref()),enc(auth.as_ref())],"recentBlockhash":enc(&[4;32]),"instructions":[{"programIdIndex":1,"accounts":[2],"data":""}]}},"meta":{"err":null,"innerInstructions":[{"index":0,"instructions":[{"programIdIndex":1,"accounts":[2],"data":enc(&wire),"stackHeight":2}]}]}});
        let digest = digest_bytes(&serde_json::to_vec(&raw).unwrap());
        s.canonical_receipts.push(CanonicalReceipt {
            context: StoredReceipt {
                genesis: [8; 32],
                program: program.to_bytes(),
                signature: sig.to_vec(),
                slot,
                block_hash: [9; 32],
                context_slot: slot,
                finalized: true,
                raw,
                raw_digest: digest,
                block_ordinal: s.canonical_receipts.len() as u32,
            },
        });
        s.watermark = s.watermark.max(slot);
    }
    fn account<T: AccountSerialize>(key: Pubkey, a: &T) -> Value {
        let mut b = Vec::new();
        a.try_serialize(&mut b).unwrap();
        json!({"pubkey":key.to_bytes(),"owner":market_client::ID.to_bytes(),"data":b,"executable":false,"lamports":"1","rent_epoch":"0","space":b.len().to_string()})
    }
    // Public synthetic native bytes, following indexer_origin_artifact's loader-v3
    // fixture. The existing verifier owns the genesis/preload/empty-census proof;
    // this does not execute the synthetic ELF or admit an actual runtime/source.
    pub(super) fn local_store_fixture(s: &mut IndexSnapshot) -> IndexBinding {
        use flashpoint_keeper::indexer::{
            history::{manifest_digest, OriginManifest, OriginProof, OriginWitness},
            origin_artifact::verify_public_genesis,
            read_api::CoverageOrigin,
        };
        use solana_genesis_config::GenesisConfig;

        let loader: Pubkey = "BPFLoaderUpgradeab1e11111111111111111111111"
            .parse()
            .unwrap();
        let program = market_client::ID;
        let programdata = Pubkey::find_program_address(&[program.as_ref()], &loader).0;
        let mut elf = vec![0; 128];
        elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        elf[127] = 42;
        let mut config = GenesisConfig::default();
        config.creation_time = 1_700_000_000;
        let account = config
            .accounts
            .entry(program.to_string().parse().unwrap())
            .or_default();
        account.lamports = 1;
        account.owner = loader.to_string().parse().unwrap();
        account.executable = true;
        account.data = [2u32.to_le_bytes().as_slice(), programdata.as_ref()].concat();
        let data = config
            .accounts
            .entry(programdata.to_string().parse().unwrap())
            .or_default();
        data.lamports = 1;
        data.owner = loader.to_string().parse().unwrap();
        data.data = vec![0; 45];
        data.data[..4].copy_from_slice(&3u32.to_le_bytes());
        data.data.extend(&elf);
        let bytes = bincode::serialize(&config).unwrap();
        let proof = verify_public_genesis(
            &bytes,
            digest_bytes(&bytes),
            config.hash().to_bytes(),
            program.to_bytes(),
            digest_bytes(&elf),
        )
        .unwrap();
        let manifest = OriginManifest {
            version: 1,
            genesis: proof.genesis(),
            program: proof.program(),
            usdc_mint: key(7).to_bytes(),
            abi_digest: flashpoint_keeper::indexer::run::abi_digest(),
            origin_slot: 0,
            origin_signature: None,
            proof: OriginProof::ControlledLocalGenesis {
                elf_digest: proof.elf_digest(),
                genesis_config_digest: proof.genesis_config_digest(),
                initial_census_digest: proof.initial_census_digest(),
            },
        };
        let binding = IndexBinding {
            genesis: proof.genesis(),
            program: proof.program(),
            abi_digest: manifest.abi_digest,
            manifest_digest: manifest_digest(&manifest),
        };
        // The same proof-to-witness mapping is used by history::probe_local_origin.
        let witness = OriginWitness {
            genesis: proof.genesis(),
            program: proof.program(),
            abi_digest: manifest.abi_digest,
            elf_digest: proof.elf_digest(),
            slot: 0,
            signature: None,
            genesis_config_digest: proof.genesis_config_digest(),
            initial_census_digest: proof.initial_census_digest(),
        };
        for receipt in &mut s.canonical_receipts {
            receipt.context.genesis = binding.genesis;
        }
        let origin =
            CoverageOrigin::from_local(&witness, &binding, s.watermark, &s.census).unwrap();
        let mut coverage: Value = serde_json::from_slice(&s.coverage).unwrap();
        coverage["census_slot"] = json!(s.watermark.to_string());
        coverage["origin"] = origin.to_value().unwrap();
        s.coverage = serde_json::to_vec(&coverage).unwrap();
        binding
    }

    #[derive(Clone)]
    pub struct Case {
        pub side: u8,
        pub question_period: u8,
        pub question_key: Option<[u8; 32]>,
        pub k: u8,
        pub template_id: u16,
        pub template_version: u16,
        pub holdings: Vec<u8>,
        pub counterparty_gross: Option<u64>,
        pub winner: u8,
        pub status: u8,
        pub terminal_time: Option<i64>,
        pub source_id: u8,
        pub fixture_id: u64,
    }
    impl Default for Case {
        fn default() -> Self {
            Self {
                side: 2,
                question_period: 2,
                question_key: None,
                k: 2,
                template_id: 1,
                template_version: 1,
                holdings: vec![0],
                counterparty_gross: Some(2_000_000_000),
                winner: 0,
                status: state::status::RESOLVED,
                terminal_time: Some(NOW - 1),
                source_id: 7,
                fixture_id: u64::MAX,
            }
        }
    }
    pub fn fixture(case: Case) -> (IndexSnapshot, [u8; 32]) {
        use anchor_lang::solana_program::program_pack::Pack;
        use anchor_spl::token::spl_token::state::{Account, AccountState};
        use flashpoint_keeper::indexer::{reconcile, run, store::IndexBatch};
        use flashpoint_keeper::rpc::{AccountSnapshot, RpcAccount};
        use flashpoint_keeper::store::Store;
        let mut s = coverage_snapshot();
        // Match the reused receipt helper's unique signature sequence: Config is 1.
        let config_receipt = &mut s.canonical_receipts[0].context;
        config_receipt.signature = vec![1; 64];
        config_receipt.raw["transaction"]["signatures"][0] =
            json!(bs58::encode([1; 64]).into_string());
        config_receipt.raw_digest = digest_bytes(&serde_json::to_vec(&config_receipt.raw).unwrap());
        let question_key = case.question_key.unwrap_or_else(|| {
            market_client::question_key(
                &market_client::templates::QuestionSpecV1::equalizer(
                    case.side,
                    case.question_period,
                )
                .unwrap()
                .canonical_bytes()
                .unwrap(),
            )
        });
        let id = market_client::market_id(
            case.source_id,
            case.fixture_id,
            case.template_id,
            case.template_version,
            &question_key,
            &[6; 32],
        );
        let (mk, bump) =
            Pubkey::find_program_address(&[state::seeds::MARKET, &id], &market_client::ID);
        push(
            &mut s,
            MarketCreated {
                envelope: env(mk, 1, 2),
                market_id: id,
                source_id: case.source_id,
                fixture_id: case.fixture_id,
                k: case.k,
                template_id: case.template_id,
                template_version: case.template_version,
                question_key,
                birth_ref: [6; 32],
                terms_hash: [8; 32],
                admission_deadline_slot: 0,
            },
            2,
            Some(2),
        );
        let mut reserve = 0;
        let mut own = [0u64; 8];
        let mut supply = [0u128; 8];
        let mut price = [state::P0_Q64; 8];
        let mut seq = 1;
        let primary = case.holdings.first().copied().unwrap_or(0);
        let buys = case
            .holdings
            .iter()
            .copied()
            .map(|outcome| (key(20), outcome, 2_000_000_000))
            .chain(case.counterparty_gross.map(|gross| {
                (
                    key(21),
                    if case.holdings.is_empty() {
                        case.winner
                    } else if primary == 0 {
                        1
                    } else {
                        0
                    },
                    gross,
                )
            }));
        for (authority, outcome, gross) in buys {
            let (fee, net) = curve_math::fee_ceil(gross);
            let i = usize::from(outcome);
            let quote = curve_math::quote(curve_math::QuoteInput {
                total_micro: reserve,
                own_micro: own[i],
                supply_q64: supply[i],
                price_q64: price[i],
                net_micro: net,
                alpha_q64: state::ALPHA_Q64,
            })
            .unwrap();
            reserve += net;
            own[i] += net;
            supply[i] += quote.quantity_q64;
            price[i] = quote.price_q64;
            seq += 1;
            push(
                &mut s,
                Bought {
                    envelope: env(mk, seq, 3),
                    authority,
                    outcome,
                    gross,
                    fee,
                    net,
                    shares: quote.quantity_q64,
                    cashback: 0,
                    referrer: None,
                    referral_amount: 0,
                    epoch: 0,
                    client_intent_id: [0; 16],
                    post_r: reserve,
                    post_s: supply[i],
                    post_p: price[i],
                },
                3,
                Some(3),
            );
        }
        if case.status != state::status::OPEN {
            seq += 1;
            push(
                &mut s,
                Paused {
                    envelope: env(mk, seq, 4),
                },
                4,
                Some(4),
            );
        }
        seq += 1;
        if case.status == state::status::RESOLVED {
            push(
                &mut s,
                Resolved {
                    envelope: env(mk, seq, 10),
                    outcome: case.winner,
                    r_final: reserve,
                    s_winner: supply[usize::from(case.winner)],
                    resolution_ref: [1; 32],
                },
                10,
                case.terminal_time,
            );
        } else if case.status == state::status::VOID {
            push(
                &mut s,
                Voided {
                    envelope: env(mk, seq, 10),
                    reason: 2,
                    resolution_ref: [1; 32],
                },
                10,
                case.terminal_time,
            );
        }
        // Build complete protocol accounts from the existing accounting owner.
        s.census.clear();
        let projection = project_accounting(&s).unwrap();
        let a = &projection.markets[&mk.to_bytes()];
        let (vk, vault_bump) =
            Pubkey::find_program_address(&[state::seeds::VAULT, mk.as_ref()], &market_client::ID);
        let mut m = state::Market {
            version: 1,
            bump,
            vault_bump,
            market_id: id,
            status: a.status,
            epoch: a.epoch,
            lifecycle_seq: a.lifecycle_seq,
            event_seq: a.event_seq,
            k: a.k,
            alpha_q64: state::ALPHA_Q64,
            source_id: a.source_id,
            fixture_id: a.fixture_id,
            template_id: a.template_id,
            template_version: a.template_version,
            question_key: a.question_key,
            birth_ref: a.birth_ref,
            terms_hash: a.terms_hash,
            admission_deadline_slot: a.admission_deadline_slot,
            reserve_r: a.reserve_r.try_into().unwrap(),
            fee_locked: a.fee_locked.try_into().unwrap(),
            total_gross: a.total_gross.try_into().unwrap(),
            buy_count: a.buy_count,
            r_final: a.r_final,
            s_winner: a.s_winner,
            winning_outcome: a.winning_outcome,
            void_reason: a.void_reason,
            resolution_ref: a.resolution_ref,
            ..Default::default()
        };
        for (o, b) in m.outcomes.iter_mut().zip(a.outcomes) {
            o.r = b.r.try_into().unwrap();
            o.s = b.s;
            o.p = b.p;
        }
        let original: Value = serde_json::from_slice(&coverage_snapshot().census).unwrap();
        let mut rows = original["accounts"].as_array().unwrap().clone();
        rows.push(account(mk, &m));
        if m.status <= state::status::PAUSED {
            let (active, bump) = Pubkey::find_program_address(
                &[
                    state::seeds::ACTIVE_SLOT,
                    &[m.source_id],
                    &m.fixture_id.to_le_bytes(),
                    &m.template_id.to_le_bytes(),
                    &m.question_key,
                ],
                &market_client::ID,
            );
            rows.push(account(
                active,
                &state::ActiveSlot {
                    version: 1,
                    bump,
                    market: mk,
                    ..Default::default()
                },
            ));
        }
        for ((market, wallet), p) in &projection.positions {
            let authority = Pubkey::new_from_array(*wallet);
            let (pk, bump) = Pubkey::find_program_address(
                &[state::seeds::POSITION, market, wallet],
                &market_client::ID,
            );
            rows.push(account(
                pk,
                &state::Position {
                    version: 1,
                    bump,
                    market: mk,
                    authority,
                    rent_refund_to: authority,
                    shares: p.shares,
                    gross_paid: p.gross.try_into().unwrap(),
                    cashback_accrued: p.cashback_accrued.try_into().unwrap(),
                    buy_count: p.buy_count.try_into().unwrap(),
                    settled: p.delivered,
                    ..Default::default()
                },
            ));
        }
        s.census = serde_json::to_vec(
            &json!({"context_slot":"10","usdc_mint":key(7).to_bytes(),"accounts":rows}),
        )
        .unwrap();
        let config = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID).0;
        let rv =
            Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &market_client::ID).0;
        let balances: BTreeMap<_, _> = [
            (vk.to_bytes(), (mk, m.total_gross)),
            (rv.to_bytes(), (config, 0)),
        ]
        .into();
        let keys: Vec<_> = balances.keys().copied().collect();
        let accounts = balances
            .values()
            .map(|(owner, amount)| {
                let mut data = vec![0; Account::LEN];
                Account::pack(
                    Account {
                        mint: key(7),
                        owner: *owner,
                        amount: *amount,
                        state: AccountState::Initialized,
                        ..Default::default()
                    },
                    &mut data,
                )
                .unwrap();
                Some(RpcAccount {
                    owner: anchor_spl::token::ID.to_bytes(),
                    space: Some(data.len() as u64),
                    data,
                    executable: false,
                    lamports: 1,
                    rent_epoch: 0,
                })
            })
            .collect();
        s.vaults = reconcile::encode_vault_snapshot(
            &keys,
            &AccountSnapshot {
                context_slot: 10,
                accounts,
            },
        )
        .unwrap();
        let binding = local_store_fixture(&mut s);
        s.binding = Some(binding.clone());
        let p = project_accounting(&s).unwrap();
        let census = run::decode_census(&s.census).unwrap();
        let (_, vaults) = reconcile::decode_vault_snapshot(&s.vaults).unwrap();
        if p.availability.is_available() {
            reconcile::prove_conservation(&p, &census, &vaults).unwrap();
        } else {
            // The Store's existing proof owner normalizes only absent UTC; it
            // must still prove all money before accepting this negative fixture.
            assert!(matches!(&p.availability, Availability::Unavailable(reasons)
                if reasons == &[UnavailableReason::MissingTerminalTime]));
        }
        let dir = scratch_dir();
        let mut db = Store::open(dir.join("index.sqlite")).unwrap();
        db.migrate_index(&binding).unwrap();
        db.commit_index_batch(
            &binding,
            &IndexBatch {
                receipts: s
                    .canonical_receipts
                    .iter()
                    .map(|r| r.context.input().unwrap())
                    .collect(),
                watermark: s.watermark,
                coverage: s.coverage,
                census: s.census,
                vaults: s.vaults,
                ..Default::default()
            },
        )
        .unwrap();
        let availability = db.index_accounting().unwrap().availability;
        assert!(
            availability.is_available()
                || matches!(availability,
            Availability::Unavailable(ref reasons) if reasons == &[UnavailableReason::MissingTerminalTime])
        );
        let saved = db.index_snapshot().unwrap();
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
        (saved, id)
    }

    pub fn conservation_snapshot(
        case: Case,
        reason: UnavailableReason,
    ) -> (IndexSnapshot, [u8; 32]) {
        use flashpoint_keeper::indexer::{reconcile, store::IndexBatch};
        use flashpoint_keeper::store::Store;

        let (mut snapshot, id) = fixture(case);
        match reason {
            UnavailableReason::MissingConservation => snapshot.vaults.clear(),
            UnavailableReason::AccountConservation => {
                let (keys, mut vaults) =
                    reconcile::decode_vault_snapshot(&snapshot.vaults).unwrap();
                vaults.context_slot += 1;
                snapshot.vaults = reconcile::encode_vault_snapshot(&keys, &vaults).unwrap();
            }
            _ => panic!("unsupported conservation fixture"),
        }
        let binding = snapshot.binding.as_ref().unwrap();
        let dir = scratch_dir();
        let mut db = Store::open(dir.join("index.sqlite")).unwrap();
        db.migrate_index(binding).unwrap();
        db.commit_index_batch(
            binding,
            &IndexBatch {
                receipts: snapshot
                    .canonical_receipts
                    .iter()
                    .map(|receipt| receipt.context.input().unwrap())
                    .collect(),
                watermark: snapshot.watermark,
                coverage: snapshot.coverage.clone(),
                census: snapshot.census.clone(),
                vaults: snapshot.vaults.clone(),
                ..Default::default()
            },
        )
        .unwrap();
        // Establish the existing Store verdict before exercising the raw snapshot consumer.
        assert_eq!(
            db.index_accounting().unwrap().availability,
            Availability::Unavailable(vec![reason])
        );
        let saved = db.index_snapshot().unwrap();
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
        (saved, id)
    }
}

fn native_share(
    snapshot: &flashpoint_keeper::indexer::store::IndexSnapshot,
    id: [u8; 32],
    wallet: [u8; 32],
    period: ReadPeriod,
) -> Value {
    use flashpoint_keeper::social::{
        profile::PublicProfile,
        share::{ShareSelection, ShareSnapshot},
    };
    let m = FinancialReadModel::from_snapshot(snapshot, NOW).unwrap();
    let p = PublicProfile {
        wallet,
        display_name: None,
        version: 1,
        x_link: None,
    };
    let pinned = ShareSnapshot::pin(
        &m,
        &mut ReadSnapshotCache::default(),
        &p,
        ShareSelection {
            market_id: id,
            period,
        },
        10,
    )
    .unwrap();
    serde_json::to_value(pinned.render(&p, 11).unwrap().metadata).unwrap()
}

fn assert_snapshot_conservation_reads(reason: UnavailableReason, wire_reason: &str, open: bool) {
    use flashpoint_keeper::social::{
        profile::PublicProfile,
        share::{ShareSelection, ShareSnapshot},
    };
    let (snapshot, id) = cp5_native::conservation_snapshot(
        cp5_native::Case {
            status: if open {
                state::status::OPEN
            } else {
                state::status::RESOLVED
            },
            ..Default::default()
        },
        reason,
    );
    let model = FinancialReadModel::from_snapshot(&snapshot, NOW).unwrap();
    if open {
        let rows = model.open_positions([20; 32]).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].status, "open");
        assert!(model.open_positions([22; 32]).unwrap().is_empty());
        let row = &rows[0];
        assert_eq!(row.availability, "unavailable");
        assert_eq!(row.unknown_reasons, vec![wire_reason]);
        assert!(row.gross.is_none());
        assert!(row.buy_count.is_none());
        assert!(row.shares_q64.is_none());
    }
    for period in [
        ReadPeriod::AllTime,
        ReadPeriod::SevenDays,
        ReadPeriod::Match {
            source_id: 7,
            fixture_id: u64::MAX,
        },
    ] {
        let portfolio = page(
            &model,
            &ReadQuery {
                period,
                ..ReadQuery::portfolio([20; 32])
            },
        );
        assert_eq!(portfolio["availability"], "unavailable");
        assert_eq!(portfolio["coverage"]["complete"], false);
        assert_eq!(portfolio["coverage"]["origin_admitted"], true);
        assert_eq!(
            portfolio["coverage"]["unknown_reasons"],
            if open {
                serde_json::json!([wire_reason, "no_completed_history"])
            } else {
                serde_json::json!([wire_reason])
            }
        );
        let row = &portfolio["rows"][0];
        assert_eq!(row["availability"], "unavailable");
        money_null(row);
        assert!(row["referral"].is_null());
        for metric in [LeaderboardMetric::Profit, LeaderboardMetric::Roi] {
            let board = page(
                &model,
                &ReadQuery {
                    period,
                    ..ReadQuery::leaderboard(metric)
                },
            );
            assert_eq!(board["availability"], "unavailable");
            assert!(board["rows"].as_array().unwrap().is_empty());
            assert_eq!(board["excluded_wallets"], if open { "0" } else { "2" });
        }
        let history = page(
            &model,
            &ReadQuery {
                period,
                ..ReadQuery::history()
            },
        );
        assert_eq!(history["availability"], "unavailable");
        let rows = history["rows"].as_array().unwrap();
        assert_eq!(rows.len(), if open { 0 } else { 2 });
        for row in rows {
            assert_eq!(row["availability"], "unavailable");
            money_null(row);
        }
        let completed = model.completed_position([20; 32], id, period).unwrap();
        if open {
            assert!(completed.is_none());
        } else {
            let row = serde_json::to_value(completed.unwrap()).unwrap();
            assert_eq!(row["availability"], "unavailable");
            money_null(&row);
        }
        assert!(model
            .completed_position_context([20; 32], id, period)
            .unwrap()
            .is_none());
        // An unavailable financial row still permits a truthful neutral export.
        let share = native_share(&snapshot, id, [20; 32], period);
        assert!(share["position_context"].is_null());
        assert_eq!(share["stats"]["availability"], "unavailable");
        money_null(&share["stats"]);
        assert!(share["stats"]["referral"].is_null());
        if !open {
            assert_eq!(share["position"]["availability"], "unavailable");
            money_null(&share["position"]);
        }
        let profile = PublicProfile {
            wallet: [20; 32],
            display_name: None,
            version: 1,
            x_link: None,
        };
        let pinned = ShareSnapshot::pin(
            &model,
            &mut ReadSnapshotCache::default(),
            &profile,
            ShareSelection {
                market_id: id,
                period,
            },
            10,
        )
        .unwrap();
        let card = pinned.render(&profile, 11).unwrap();
        assert!(card
            .metadata
            .description
            .contains("Unavailable completed financial stats."));
        let share = serde_json::to_value(card.metadata).unwrap();
        assert_eq!(share["stats"]["availability"], "unavailable");
        money_null(&share["stats"]);
        assert!(share["stats"]["referral"].is_null());
        if open {
            assert!(share["position"].is_null());
            assert_eq!(share["open_positions"].as_array().unwrap().len(), 1);
            assert_eq!(share["open_positions"][0]["availability"], "unavailable");
            assert!(share["open_positions"][0]["gross"].is_null());
            assert!(share["open_positions"][0]["shares_q64"].is_null());
            assert!(card.html.contains("Unavailable open position."));
        } else {
            assert_eq!(share["position"]["availability"], "unavailable");
            money_null(&share["position"]);
        }
    }
}

#[test]
fn snapshot_conservation_missing_vaults_suppresses_completed_money_and_context() {
    assert_snapshot_conservation_reads(
        UnavailableReason::MissingConservation,
        "missing_conservation",
        false,
    );
}

#[test]
fn snapshot_conservation_wrong_bank_suppresses_completed_money_and_context() {
    assert_snapshot_conservation_reads(
        UnavailableReason::AccountConservation,
        "account_conservation",
        false,
    );
}

#[test]
fn snapshot_conservation_missing_vaults_suppresses_actual_open_holdings() {
    assert_snapshot_conservation_reads(
        UnavailableReason::MissingConservation,
        "missing_conservation",
        true,
    );
}

#[test]
fn snapshot_conservation_wrong_bank_suppresses_actual_open_holdings() {
    assert_snapshot_conservation_reads(
        UnavailableReason::AccountConservation,
        "account_conservation",
        true,
    );
}

#[test]
fn native_context_binds_canonical_identity_and_selected_outcome_without_profit_inference() {
    for side in 1..=2 {
        for question_period in 1..=2 {
            for selected in 0..=1 {
                for winner in 0..=1 {
                    let (s, id) = cp5_native::fixture(cp5_native::Case {
                        side,
                        question_period,
                        holdings: vec![selected],
                        winner,
                        ..Default::default()
                    });
                    let v = native_share(&s, id, [20; 32], ReadPeriod::AllTime);
                    assert_eq!(v["coverage"]["origin_admitted"], true);
                    let c = &v["position_context"];
                    assert_eq!(c["kind"], "equalizer");
                    assert_eq!(c["wallet"], v["wallet"]);
                    assert_eq!(c["market"], v["market"]);
                    assert_eq!(c["market_id"], v["market_id"]);
                    assert_eq!(c["period"], v["period"]);
                    assert_eq!(c["source_id"], "7");
                    assert_eq!(c["fixture_id"], u64::MAX.to_string());
                    assert_eq!(c["status"], "resolved");
                    assert_eq!(c["k"], "2");
                    assert_eq!(c["template_id"], "1");
                    assert_eq!(c["template_version"], "1");
                    assert_eq!(c["equalizer_side"], side.to_string());
                    assert_eq!(c["equalizer_period"], question_period.to_string());
                    assert_eq!(c["selected_outcome"], selected.to_string());
                    assert_eq!(c["winning_outcome"], winner.to_string());
                    let key = market_client::question_key(
                        &market_client::templates::QuestionSpecV1::equalizer(side, question_period)
                            .unwrap()
                            .canonical_bytes()
                            .unwrap(),
                    );
                    let key: String = key.iter().map(|b| format!("{b:02x}")).collect();
                    assert_eq!(c["question_key"], key);
                    assert_eq!(c.as_object().unwrap().len(), 16);
                    // The schema2 discriminator is the sole numeric metadata field.
                    assert_eq!(v["schema_version"], serde_json::json!(2));
                    let mut monetary_and_context = v.clone();
                    assert_eq!(
                        monetary_and_context
                            .as_object_mut()
                            .unwrap()
                            .remove("schema_version"),
                        Some(serde_json::json!(2))
                    );
                    no_numbers(&monetary_and_context);
                }
            }
        }
    }
}

#[test]
fn native_context_refuses_mixed_void_open_paused_and_unsupported_semantics() {
    let mut cases = vec![
        cp5_native::Case {
            holdings: vec![0, 1],
            ..Default::default()
        },
        cp5_native::Case {
            holdings: vec![],
            ..Default::default()
        },
        cp5_native::Case {
            question_key: Some([0; 32]),
            ..Default::default()
        },
        cp5_native::Case {
            template_id: 2,
            ..Default::default()
        },
        cp5_native::Case {
            template_version: 2,
            ..Default::default()
        },
        cp5_native::Case {
            k: 8,
            holdings: vec![7],
            ..Default::default()
        },
    ];
    for status in [
        state::status::VOID,
        state::status::OPEN,
        state::status::PAUSED,
    ] {
        cases.push(cp5_native::Case {
            status,
            ..Default::default()
        });
    }
    cases.push(cp5_native::Case {
        question_key: Some(market_client::question_key(
            &market_client::templates::QuestionSpecV1::next_goal(2)
                .unwrap()
                .canonical_bytes()
                .unwrap(),
        )),
        ..Default::default()
    });
    for case in cases {
        let (s, id) = cp5_native::fixture(case);
        assert!(native_share(&s, id, [20; 32], ReadPeriod::AllTime)["position_context"].is_null());
    }
}

#[test]
fn native_context_retains_money_owner_period_and_origin_gates() {
    let (s, id) = cp5_native::fixture(Default::default());
    for period in [
        ReadPeriod::AllTime,
        ReadPeriod::SevenDays,
        ReadPeriod::Match {
            source_id: 7,
            fixture_id: u64::MAX,
        },
    ] {
        let v = native_share(&s, id, [20; 32], period);
        assert!(v["position_context"].is_object());
        let m = FinancialReadModel::from_snapshot(&s, NOW).unwrap();
        assert_eq!(
            v["position"],
            serde_json::to_value(m.completed_position([20; 32], id, period).unwrap()).unwrap()
        );
    }
    for (wallet, period) in [
        ([22; 32], ReadPeriod::AllTime),
        (
            [20; 32],
            ReadPeriod::Match {
                source_id: 8,
                fixture_id: u64::MAX,
            },
        ),
    ] {
        assert!(native_share(&s, id, wallet, period)["position_context"].is_null());
    }
    for mode in 0..3 {
        let mut bad = s.clone();
        let mut coverage: Value = serde_json::from_slice(&bad.coverage).unwrap();
        match mode {
            0 => {
                coverage["origin_admitted"] = serde_json::json!(false);
            }
            1 => {
                coverage["reason"] = serde_json::json!("source_incomplete");
            }
            _ => {
                coverage["origin"] = Value::Null;
            }
        }
        bad.coverage = serde_json::to_vec(&coverage).unwrap();
        assert!(
            native_share(&bad, id, [20; 32], ReadPeriod::AllTime)["position_context"].is_null()
        );
    }
    let p = flashpoint_keeper::indexer::accounting::project_accounting(&s).unwrap();
    let m = FinancialReadModel::from_projection(p, NOW).unwrap();
    // A projection alone must never promote known economic rows to admitted context.
    use flashpoint_keeper::social::{
        profile::PublicProfile,
        share::{ShareSelection, ShareSnapshot},
    };
    let profile = PublicProfile {
        wallet: [20; 32],
        display_name: None,
        version: 1,
        x_link: None,
    };
    let pinned = ShareSnapshot::pin(
        &m,
        &mut ReadSnapshotCache::default(),
        &profile,
        ShareSelection {
            market_id: id,
            period: ReadPeriod::AllTime,
        },
        10,
    )
    .unwrap();
    let value = serde_json::to_value(pinned.render(&profile, 11).unwrap().metadata).unwrap();
    assert_eq!(value.get("position_context"), Some(&Value::Null));
    let mut nonfinal = s.clone();
    nonfinal
        .canonical_receipts
        .last_mut()
        .unwrap()
        .context
        .finalized = false;
    assert!(FinancialReadModel::from_snapshot(&nonfinal, NOW).is_err());
    for time in [None, Some(NOW - 7 * 86_400 - 1), Some(NOW + 1)] {
        let (s, id) = cp5_native::fixture(cp5_native::Case {
            terminal_time: time,
            ..Default::default()
        });
        assert!(
            native_share(&s, id, [20; 32], ReadPeriod::SevenDays)["position_context"].is_null()
        );
    }
}

#[test]
fn native_context_snapshot_freezes_position_and_semantic_context() {
    use flashpoint_keeper::social::{
        profile::PublicProfile,
        share::{ShareSelection, ShareSnapshot},
    };
    let (s, id) = cp5_native::fixture(Default::default());
    let m = FinancialReadModel::from_snapshot(&s, NOW).unwrap();
    let p = PublicProfile {
        wallet: [20; 32],
        display_name: None,
        version: 1,
        x_link: None,
    };
    let pinned = ShareSnapshot::pin(
        &m,
        &mut ReadSnapshotCache::default(),
        &p,
        ShareSelection {
            market_id: id,
            period: ReadPeriod::AllTime,
        },
        10,
    )
    .unwrap();
    let before = serde_json::to_value(pinned.render(&p, 11).unwrap().metadata).unwrap();
    assert!(before["position_context"].is_object());
    let (newer, new_id) = cp5_native::fixture(cp5_native::Case {
        side: 1,
        ..Default::default()
    });
    let after = native_share(&newer, new_id, [20; 32], ReadPeriod::AllTime);
    assert_ne!(before["position_context"], after["position_context"]);
    assert_ne!(before["snapshot_id"], after["snapshot_id"]);
    assert_eq!(
        serde_json::to_value(pinned.render(&p, 12).unwrap().metadata).unwrap(),
        before
    );
}

#[test]
fn native_equalizer_yes_context_accepts_exact_zero_and_negative_position_profit() {
    for (counterparty_gross, profit) in [(None, "-40000000"), (Some(40_816_327), "0")] {
        let (s, id) = cp5_native::fixture(cp5_native::Case {
            counterparty_gross,
            ..Default::default()
        });
        let v = native_share(&s, id, [20; 32], ReadPeriod::AllTime);
        assert_eq!(v["position"]["profit"], profit);
        assert_eq!(v["position_context"]["selected_outcome"], "0");
        assert_eq!(v["position_context"]["winning_outcome"], "0");
    }
}

#[test]
fn unused_shares_in_every_slot_fail_native_census_and_context_admission() {
    use anchor_lang::{AccountDeserialize, AccountSerialize, Discriminator};
    let (original, id) = cp5_native::fixture(Default::default());
    for unused in 2..8 {
        let mut s = original.clone();
        let mut census: Value = serde_json::from_slice(&s.census).unwrap();
        for row in census["accounts"].as_array_mut().unwrap() {
            let data: Vec<u8> = serde_json::from_value(row["data"].clone()).unwrap();
            if data.starts_with(state::Position::DISCRIMINATOR) {
                let mut p = state::Position::try_deserialize(&mut data.as_slice()).unwrap();
                if p.authority.to_bytes() == [20; 32] {
                    p.shares[unused] = 1;
                    let mut changed = Vec::new();
                    p.try_serialize(&mut changed).unwrap();
                    row["data"] = serde_json::json!(changed);
                }
            }
        }
        s.census = serde_json::to_vec(&census).unwrap();
        assert!(flashpoint_keeper::indexer::run::decode_census(&s.census).is_err());
        assert_eq!(
            native_share(&s, id, [20; 32], ReadPeriod::AllTime).get("position_context"),
            Some(&Value::Null)
        );
    }
    let m = FinancialReadModel::from_snapshot(&original, NOW).unwrap();
    assert!(m
        .completed_position_context([20; 32], [0; 32], ReadPeriod::AllTime)
        .unwrap()
        .is_none());
}

#[test]
fn snapshot_conservation_missing_vaults_suppresses_completed_money() {
    assert_snapshot_conservation_reads(
        UnavailableReason::MissingConservation,
        "missing_conservation",
        false,
    );
}

#[test]
fn snapshot_conservation_wrong_bank_suppresses_completed_money() {
    assert_snapshot_conservation_reads(
        UnavailableReason::AccountConservation,
        "account_conservation",
        false,
    );
}

#[test]
fn snapshot_conservation_missing_vaults_suppresses_open_money() {
    assert_snapshot_conservation_reads(
        UnavailableReason::MissingConservation,
        "missing_conservation",
        true,
    );
}

#[test]
fn snapshot_conservation_wrong_bank_suppresses_open_money() {
    assert_snapshot_conservation_reads(
        UnavailableReason::AccountConservation,
        "account_conservation",
        true,
    );
}

use flashpoint_keeper::indexer::accounting::{AnalyticsAccounting, AnalyticsPrice, CausalEventId};
use flashpoint_keeper::indexer::read_api::{
    AnalyticsQuery, AnalyticsRoot, AnalyticsView, MarketResultMetric,
};
fn analytics_fixture(status: u8) -> (AccountingProjection, [u8; 32], [u8; 32]) {
    let id = [99; 32];
    let key = anchor_lang::prelude::Pubkey::find_program_address(
        &[state::seeds::MARKET, &id],
        &market_client::ID,
    )
    .0
    .to_bytes();
    let wallet = [21; 32];
    let mut p = projection();
    p.as_of = 10;
    p.analytics = AnalyticsAccounting {
        genesis: Some([8; 32]),
        program: Some(market_client::ID.to_bytes()),
        ..Default::default()
    };
    let mut m = market(99, Some(NOW - 1), status);
    m.outcomes[0].p = 1u128 << 64;
    m.outcomes[1].p = 1u128 << 64;
    let price = AnalyticsPrice {
        q64: 1u128 << 64,
        id: CausalEventId {
            slot: 10,
            block_ordinal: 0,
            outer_index: 0,
            inner_ordinal: 0,
        },
        block_time: Some(NOW - 1),
    };
    p.analytics.prices.insert((key, 0), price);
    p.analytics.prices.insert((key, 1), price);
    p.markets.insert(key, m);
    let mut position = PositionAccounting {
        gross: 1_200_000,
        buy_count: 2,
        ..Default::default()
    };
    position.gross_by_outcome[0] = 600_000;
    position.gross_by_outcome[1] = 600_000;
    position.shares[0] = 1u128 << 64;
    position.shares[1] = (1u128 << 64) / 2;
    if status == state::status::RESOLVED {
        position.entitlement = 2_000_000;
        position.winnings = 2_000_000;
    }
    if status == state::status::VOID {
        position.entitlement = position.gross;
        position.refund = position.gross;
    }
    p.positions.insert((key, wallet), position);
    (p, id, wallet)
}
fn analytics_page(p: AccountingProjection, id: [u8; 32]) -> Value {
    serde_json::to_value(
        model(p)
            .market_analytics(id, AnalyticsView::Positions, None, None)
            .unwrap(),
    )
    .unwrap()
}
#[test]
fn indicative_per_outcome_gross_and_mixed_buys_are_exact() {
    let (p, id, _) = analytics_fixture(state::status::OPEN);
    let page = analytics_page(p, id);
    let row = &page["rows"][0];
    assert_eq!(row["gross_micro"], "1200000");
    assert_eq!(row["indicative_curve_value_micro"], "1500000");
    assert_eq!(row["reference_change_num"], "300000");
    assert_eq!(row["reference_change_den_micro"], "1200000");
    assert_eq!(row["outcomes"][0]["reference_change_num"], "400000");
    assert_eq!(row["outcomes"][1]["reference_change_num"], "-100000");
    assert_eq!(row["outcomes"][1]["entry_gross_micro"], "600000");
}
#[test]
fn indicative_missing_price_basis_conservation_unavailable() {
    let (p, id, _) = analytics_fixture(state::status::OPEN);
    let mut missing = p.clone();
    let key = model(p.clone()).market_address(id).unwrap();
    missing.analytics.prices.remove(&(key, 0));
    let row = analytics_page(missing, id)["rows"][0].clone();
    assert!(row["indicative_curve_value_micro"].is_null());
    assert!(row["reference_change_num"].is_null());
    assert!(row["indicative_unknown_reasons"]
        .as_array()
        .unwrap()
        .contains(&Value::String("missing_price".into())));
    let mut partial = p.clone();
    partial
        .positions
        .values_mut()
        .next()
        .unwrap()
        .gross_by_outcome[1] += 1;
    let row = analytics_page(partial, id)["rows"][0].clone();
    assert!(row["indicative_curve_value_micro"].is_null());
    assert!(row["outcomes"][0]["average_entry"].is_null());
    let mut no_conservation = p;
    no_conservation.availability =
        Availability::Unavailable(vec![UnavailableReason::MissingConservation]);
    let row = analytics_page(no_conservation, id)["rows"][0].clone();
    assert!(row["gross_micro"].is_null());
    assert!(row["indicative_curve_value_micro"].is_null());
    assert!(row["outcomes"][0]["current_price_q64"].is_null());
    assert_eq!(row["availability"], "unavailable");
}
#[test]
fn indicative_snapshot_and_terminal_lifecycle() {
    let (mut p, id, _) = analytics_fixture(state::status::OPEN);
    p.analytics.prices.values_mut().next().unwrap().id.slot = 11;
    let row = analytics_page(p, id)["rows"][0].clone();
    assert!(row["indicative_curve_value_micro"].is_null());
    for status in [state::status::RESOLVED, state::status::VOID] {
        let (p, id, _) = analytics_fixture(status);
        let row = analytics_page(p, id)["rows"][0].clone();
        assert!(row["indicative_curve_value_micro"].is_null());
        assert!(row["reference_change_num"].is_null());
        assert!(row["outcomes"][0]["current_price_q64"].is_null());
        assert!(!row["profit_micro"].is_null());
        if status == state::status::VOID {
            assert_eq!(row["profit_micro"], "0");
            assert!(row["result_multiple"].is_null());
        }
    }
}
#[test]
fn analytics_canonical_fills_without_conservation_are_unavailable() {
    for reason in [
        UnavailableReason::MissingConservation,
        UnavailableReason::AccountConservation,
    ] {
        let (snapshot, id) = cp5_native::conservation_snapshot(
            cp5_native::Case {
                status: state::status::OPEN,
                ..Default::default()
            },
            reason,
        );
        let page = FinancialReadModel::from_snapshot(&snapshot, NOW)
            .unwrap()
            .market_analytics(id, AnalyticsView::History, None, None)
            .unwrap();
        let page = serde_json::to_value(page).unwrap();
        assert_eq!(page["availability"], "unavailable");
        for row in page["rows"].as_array().unwrap() {
            assert!(row["stored_p_q64"].is_null());
            assert!(row["gross_micro"].is_null());
            assert!(row["shares_q64"].is_null());
        }
    }
}
#[test]
fn analytics_cursor_binds_full_context() {
    use flashpoint_keeper::indexer::read_api::AnalyticsProtocol;
    let (mut p, id, wallet) = analytics_fixture(state::status::RESOLVED);
    let key = model(p.clone()).market_address(id).unwrap();
    let mut position = p.positions.values().next().unwrap().clone();
    position.gross = 10_000_000;
    position.entitlement = 20_000_000;
    p.positions.insert((key, wallet), position.clone());
    p.positions.insert((key, [22; 32]), position.clone());
    let second_id = [98; 32];
    let second_key = anchor_lang::prelude::Pubkey::find_program_address(
        &[state::seeds::MARKET, &second_id],
        &market_client::ID,
    )
    .0
    .to_bytes();
    let mut second = p.markets[&key].clone();
    second.market_id = second_id;
    p.markets.insert(second_key, second);
    for owner in [wallet, [22; 32]] {
        p.positions.insert((second_key, owner), position.clone());
    }
    let m = model(p.clone());
    let mut cache = ReadSnapshotCache::default();
    let q = AnalyticsQuery {
        root: AnalyticsRoot::Market(id),
        view: AnalyticsView::Positions,
        period: ReadPeriod::AllTime,
        outcome: None,
        metric: None,
        limit: 1,
    };
    // Every changed query succeeds independently before its foreign cursor is rejected.
    let check_changed =
        |cache: &mut ReadSnapshotCache, base: &AnalyticsQuery, changed: &AnalyticsQuery| {
            let first = cache.analytics_query(&m, base, None, None, 10).unwrap();
            let token = first["snapshot_id"].as_str().unwrap();
            let cursor = first["next_cursor"]
                .as_str()
                .expect("base needs a second real row");
            assert!(
                cache.analytics_query(&m, changed, None, None, 11).is_ok(),
                "{changed:?}"
            );
            assert!(
                cache
                    .analytics_query(&m, changed, Some(token), Some(cursor), 11)
                    .is_err(),
                "{changed:?}"
            );
            assert!(cache
                .analytics_query(&m, base, Some(token), Some(cursor), 11)
                .is_ok());
        };
    let mut changed = q.clone();
    changed.limit = 2;
    check_changed(&mut cache, &q, &changed);
    changed = q.clone();
    changed.root = AnalyticsRoot::Market(second_id);
    check_changed(&mut cache, &q, &changed);
    changed = q.clone();
    changed.root = AnalyticsRoot::Wallet(wallet);
    check_changed(&mut cache, &q, &changed);
    changed = q.clone();
    changed.view = AnalyticsView::Results;
    changed.metric = Some(MarketResultMetric::Profit);
    check_changed(&mut cache, &q, &changed);
    let mut result = changed.clone();
    result.metric = Some(MarketResultMetric::Multiple);
    check_changed(&mut cache, &changed, &result);
    let holders = AnalyticsQuery {
        view: AnalyticsView::Holders,
        outcome: Some(0),
        ..q.clone()
    };
    let mut other_outcome = holders.clone();
    other_outcome.outcome = Some(1);
    check_changed(&mut cache, &holders, &other_outcome);
    let history = AnalyticsQuery {
        root: AnalyticsRoot::Wallet(wallet),
        view: AnalyticsView::History,
        ..q.clone()
    };
    let mut other_wallet = history.clone();
    other_wallet.root = AnalyticsRoot::Wallet([22; 32]);
    check_changed(&mut cache, &history, &other_wallet);
    for period in [
        ReadPeriod::SevenDays,
        ReadPeriod::Match {
            source_id: 7,
            fixture_id: u64::MAX,
        },
        ReadPeriod::Match {
            source_id: 8,
            fixture_id: u64::MAX,
        },
        ReadPeriod::Match {
            source_id: 7,
            fixture_id: u64::MAX - 1,
        },
    ] {
        let changed = AnalyticsQuery {
            period,
            ..history.clone()
        };
        check_changed(&mut cache, &history, &changed);
    }
    let first = cache.analytics_query(&m, &q, None, None, 10).unwrap();
    let token = first["snapshot_id"].as_str().unwrap();
    let cursor = first["next_cursor"].as_str().unwrap();
    let independent = cache.analytics_query(&m, &q, None, None, 11).unwrap();
    assert_ne!(independent["snapshot_id"], token);
    assert!(cache
        .analytics_query(
            &m,
            &q,
            independent["snapshot_id"].as_str(),
            Some(cursor),
            12
        )
        .is_err());
    // A fresh model at the same binding continues the old data and original TTL.
    let mut refreshed = p.clone();
    refreshed.as_of += 1;
    let continued = cache
        .analytics_query(&model(refreshed), &q, Some(token), Some(cursor), 12)
        .unwrap();
    assert_eq!(continued["snapshot_id"], first["snapshot_id"]);
    assert_eq!(continued["as_of"], first["as_of"]);
    assert_eq!(continued["expires_at"], first["expires_at"]);
    for genesis in [true, false] {
        let mut foreign = p.clone();
        if genesis {
            foreign.analytics.genesis = Some([9; 32]);
        } else {
            foreign.analytics.program = Some([9; 32]);
        }
        // The foreign model itself remains a valid independent source.
        assert!(ReadSnapshotCache::default()
            .analytics_query(&model(foreign.clone()), &q, None, None, 12)
            .is_ok());
        assert!(matches!(
            cache.analytics_query(&model(foreign), &q, Some(token), Some(cursor), 12),
            Err(ReadApiError::CursorContext)
        ));
    }
    for (from, to) in [
        (AnalyticsProtocol::V1, AnalyticsProtocol::V2),
        (AnalyticsProtocol::V2, AnalyticsProtocol::V1),
    ] {
        let first = cache
            .analytics_query_versioned(&m, &q, None, None, 10, from)
            .unwrap();
        assert!(cache
            .analytics_query_versioned(&m, &q, None, None, 11, to)
            .is_ok());
        assert!(cache
            .analytics_query_versioned(
                &m,
                &q,
                first["snapshot_id"].as_str(),
                first["next_cursor"].as_str(),
                11,
                to
            )
            .is_err());
    }
    let first = cache.analytics_query(&m, &q, None, None, 10).unwrap();
    assert!(cache
        .analytics_query(&m, &q, first["snapshot_id"].as_str(), None, 310)
        .is_err());
    assert!(cache
        .analytics_query(&m, &q, None, first["next_cursor"].as_str(), 11)
        .is_err());
}
#[test]
fn wallet_analytics_filters_before_pagination() {
    for selected_after_others in [false, true] {
        let (mut p, id, original_wallet) = analytics_fixture(state::status::OPEN);
        let wallet = if selected_after_others {
            [250; 32]
        } else {
            original_wallet
        };
        let key = model(p.clone()).market_address(id).unwrap();
        let position = p.positions.remove(&(key, original_wallet)).unwrap();
        p.positions.insert((key, wallet), position.clone());
        if selected_after_others {
            assert!((30..=140).all(|n| [n; 32] < wallet));
        }
        for n in 30..=140 {
            p.positions.insert((key, [n; 32]), position.clone());
        }
        let m = model(p);
        let query = AnalyticsQuery {
            root: AnalyticsRoot::Wallet(wallet),
            view: AnalyticsView::Positions,
            period: ReadPeriod::AllTime,
            outcome: None,
            metric: None,
            limit: 1,
        };
        let page = ReadSnapshotCache::default()
            .analytics_query(&m, &query, None, None, 10)
            .unwrap();
        assert_eq!(page["total_rows"], "1");
        assert_eq!(
            page["rows"][0]["wallet"],
            bs58::encode(wallet).into_string()
        );
        assert!(page["next_cursor"].is_null());
    }
}
#[test]
fn wallet_analytics_share_resolves_same_root_fence_and_expiry() {
    let (p, id, wallet) = analytics_fixture(state::status::OPEN);
    let mut m = model(p);
    let mut cache = ReadSnapshotCache::default();
    let query = AnalyticsQuery {
        root: AnalyticsRoot::Wallet(wallet),
        view: AnalyticsView::Summary,
        period: ReadPeriod::SevenDays,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let first = cache.analytics_query(&m, &query, None, None, 10).unwrap();
    let token = first["snapshot_id"].as_str().unwrap();
    m = model(analytics_fixture(state::status::RESOLVED).0);
    let pinned = cache
        .wallet_analytics_model(&m, token, wallet, ReadPeriod::SevenDays, 11)
        .unwrap();
    assert_eq!(
        pinned.open_position(wallet, id).unwrap().unwrap().status,
        "open"
    );
    let mut positions = query.clone();
    positions.period = ReadPeriod::AllTime;
    positions.view = AnalyticsView::Positions;
    assert_eq!(
        cache
            .analytics_query(&m, &positions, Some(token), None, 11)
            .unwrap()["snapshot_id"],
        token
    );
    assert!(cache
        .wallet_analytics_model(&m, token, [22; 32], ReadPeriod::SevenDays, 11)
        .is_err());
    assert!(cache
        .wallet_analytics_model(&m, token, wallet, ReadPeriod::AllTime, 310)
        .is_err());
}

#[test]
fn wallet_analytics_root_preserves_original_expiry_near_end() {
    let (p, id, wallet) = analytics_fixture(state::status::OPEN);
    let m = model(p);
    let mut cache = ReadSnapshotCache::default();
    let query = AnalyticsQuery {
        root: AnalyticsRoot::Wallet(wallet),
        view: AnalyticsView::Summary,
        period: ReadPeriod::SevenDays,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let first = cache.analytics_query(&m, &query, None, None, 10).unwrap();
    let token = first["snapshot_id"].as_str().unwrap();
    let (pinned, expires_at) = cache
        .wallet_analytics_root(&m, token, wallet, ReadPeriod::SevenDays, 309)
        .unwrap();
    assert_eq!(expires_at, 310);
    assert_eq!(
        expires_at.to_string(),
        first["expires_at"].as_str().unwrap()
    );
    assert_eq!(
        pinned.open_position(wallet, id).unwrap().unwrap().status,
        "open"
    );
    // Retrieving a root must not refresh its TTL or allocate another snapshot.
    assert_eq!(cache.retained_snapshots(), 1);
    assert_eq!(
        cache
            .wallet_analytics_model(&m, token, wallet, ReadPeriod::SevenDays, 309)
            .unwrap()
            .open_position(wallet, id)
            .unwrap()
            .unwrap()
            .status,
        "open"
    );
}

#[test]
fn wallet_analytics_root_rejects_exact_expiry_boundary() {
    let (p, _, wallet) = analytics_fixture(state::status::OPEN);
    let m = model(p);
    let mut cache = ReadSnapshotCache::default();
    let query = AnalyticsQuery {
        root: AnalyticsRoot::Wallet(wallet),
        view: AnalyticsView::Summary,
        period: ReadPeriod::SevenDays,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let first = cache.analytics_query(&m, &query, None, None, 10).unwrap();
    let token = first["snapshot_id"].as_str().unwrap();
    assert!(cache
        .wallet_analytics_root(&m, token, wallet, ReadPeriod::AllTime, 309)
        .is_ok());
    for now in [310, 311] {
        assert!(matches!(
            cache.wallet_analytics_root(&m, token, wallet, ReadPeriod::AllTime, now),
            Err(ReadApiError::ExpiredCursor)
        ));
        assert!(matches!(
            cache.wallet_analytics_model(&m, token, wallet, ReadPeriod::AllTime, now),
            Err(ReadApiError::ExpiredCursor)
        ));
    }
}

#[test]
fn wallet_analytics_root_rejects_wrong_wallet_and_root_context() {
    let (p, id, wallet) = analytics_fixture(state::status::OPEN);
    let m = model(p);
    let mut cache = ReadSnapshotCache::default();
    let mut query = AnalyticsQuery {
        root: AnalyticsRoot::Wallet(wallet),
        view: AnalyticsView::Summary,
        period: ReadPeriod::SevenDays,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let first = cache.analytics_query(&m, &query, None, None, 10).unwrap();
    let token = first["snapshot_id"].as_str().unwrap();
    assert!(matches!(
        cache.wallet_analytics_root(&m, token, [22; 32], ReadPeriod::SevenDays, 11),
        Err(ReadApiError::CursorContext)
    ));
    assert!(matches!(
        cache.wallet_analytics_model(&m, token, [22; 32], ReadPeriod::SevenDays, 11),
        Err(ReadApiError::CursorContext)
    ));
    query.root = AnalyticsRoot::Market(id);
    query.view = AnalyticsView::Positions;
    query.period = ReadPeriod::AllTime;
    let market_page = cache.analytics_query(&m, &query, None, None, 11).unwrap();
    assert!(matches!(
        cache.wallet_analytics_root(
            &m,
            market_page["snapshot_id"].as_str().unwrap(),
            wallet,
            ReadPeriod::AllTime,
            12
        ),
        Err(ReadApiError::CursorContext)
    ));
    for token in ["A".repeat(64), "0".repeat(64), "invalid".into()] {
        assert!(matches!(
            cache.wallet_analytics_root(&m, &token, wallet, ReadPeriod::AllTime, 11),
            Err(ReadApiError::InvalidCursor)
        ));
    }
}

#[test]
fn wallet_analytics_root_preserves_period_and_legacy_model_context() {
    let (p, _, wallet) = analytics_fixture(state::status::RESOLVED);
    let m = model(p);
    let mut cache = ReadSnapshotCache::default();
    let query = AnalyticsQuery {
        root: AnalyticsRoot::Wallet(wallet),
        view: AnalyticsView::Summary,
        period: ReadPeriod::SevenDays,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let first = cache.analytics_query(&m, &query, None, None, 10).unwrap();
    let token = first["snapshot_id"].as_str().unwrap();
    for period in [
        ReadPeriod::SevenDays,
        ReadPeriod::AllTime,
        ReadPeriod::Match {
            source_id: 7,
            fixture_id: u64::MAX,
        },
    ] {
        let (root, expiry) = cache
            .wallet_analytics_root(&m, token, wallet, period, 11)
            .unwrap();
        let legacy = cache
            .wallet_analytics_model(&m, token, wallet, period, 11)
            .unwrap();
        assert_eq!(expiry, 310);
        assert_eq!(
            serde_json::to_value(
                root.wallet_analytics(wallet, AnalyticsView::Summary, period)
                    .unwrap()
            )
            .unwrap(),
            serde_json::to_value(
                legacy
                    .wallet_analytics(wallet, AnalyticsView::Summary, period)
                    .unwrap()
            )
            .unwrap()
        );
    }
}

#[test]
fn wallet_analytics_7d_observation_time_survives_filtered_event_watermark() {
    use flashpoint_keeper::indexer::accounting::{AnalyticsEvent, AnalyticsEventKind};
    let (mut p, id, wallet) = analytics_fixture(state::status::RESOLVED);
    let key = model(p.clone()).market_address(id).unwrap();
    p.markets
        .get_mut(&key)
        .unwrap()
        .terminal
        .as_mut()
        .unwrap()
        .block_time = Some(NOW - 7 * 86_400);
    p.analytics.events.push(AnalyticsEvent {
        id: CausalEventId {
            slot: 5,
            block_ordinal: 0,
            outer_index: 0,
            inner_ordinal: 0,
        },
        market: key,
        kind: AnalyticsEventKind::Bought,
        block_time: Some(NOW - 8 * 86_400),
        authority: Some(wallet),
        outcome: Some(0),
        gross_micro: Some(600_000),
        shares_q64: Some(1u128 << 64),
        stored_prices_q64: [None; 8],
    });
    let mut later = p.analytics.events[0].clone();
    later.id.slot = 10;
    later.block_time = Some(NOW);
    later.authority = Some([22; 32]);
    p.analytics.events.push(later);
    let m = model(p.clone());
    let mut cache = ReadSnapshotCache::default();
    let query = AnalyticsQuery {
        root: AnalyticsRoot::Wallet(wallet),
        view: AnalyticsView::History,
        period: ReadPeriod::SevenDays,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let history = cache.analytics_query(&m, &query, None, None, 10).unwrap();
    let token = history["snapshot_id"].as_str().unwrap();
    assert_eq!(history["as_of"], "10");
    assert_eq!(history["as_of_unix"], NOW.to_string());
    assert_eq!(history["availability"], "available");
    assert_eq!(history["total_rows"], "1");
    assert_eq!(
        history["rows"][0]["terminal_time"],
        (NOW - 7 * 86_400).to_string()
    );
    let legacy = page(
        &m,
        &ReadQuery {
            wallet: Some(wallet),
            limit: 50,
            ..ReadQuery::history()
        },
    );
    assert_eq!(history["as_of_unix"], legacy["as_of_unix"]);
    let mut activity_query = query.clone();
    activity_query.view = AnalyticsView::Activity;
    activity_query.period = ReadPeriod::AllTime;
    let activity = cache
        .analytics_query(&m, &activity_query, Some(token), None, 11)
        .unwrap();
    assert_eq!(activity["as_of_unix"], NOW.to_string());
    // The common observation clock never fabricates an event's verified UTC.
    assert_eq!(
        activity["rows"][0]["block_time"],
        (NOW - 8 * 86_400).to_string()
    );
    p.markets
        .get_mut(&key)
        .unwrap()
        .terminal
        .as_mut()
        .unwrap()
        .block_time = Some(NOW - 7 * 86_400 - 1);
    let excluded = cache
        .analytics_query(&model(p), &query, None, None, 12)
        .unwrap();
    assert_eq!(excluded["as_of_unix"], NOW.to_string());
    assert_eq!(excluded["total_rows"], "0");
}

#[test]
fn unavailable_market_amounts_sort_wallet_bytes_before_pagination() {
    let (mut p, id, wallet) = analytics_fixture(state::status::OPEN);
    let key = model(p.clone()).market_address(id).unwrap();
    let mut larger = p.positions[&(key, wallet)].clone();
    larger.gross *= 2;
    larger.gross_by_outcome[0] *= 2;
    larger.gross_by_outcome[1] *= 2;
    larger.shares[0] *= 2;
    larger.shares[1] *= 2;
    p.positions.insert((key, [22; 32]), larger);
    p.markets.get_mut(&key).unwrap().availability =
        Availability::Unavailable(vec![UnavailableReason::Coverage]);
    let m = model(p);
    for view in [AnalyticsView::Holders, AnalyticsView::Positions] {
        let mut cache = ReadSnapshotCache::default();
        let query = AnalyticsQuery {
            root: AnalyticsRoot::Market(id),
            view,
            period: ReadPeriod::AllTime,
            outcome: (view == AnalyticsView::Holders).then_some(0),
            metric: None,
            limit: 1,
        };
        let first = cache.analytics_query(&m, &query, None, None, 10).unwrap();
        let token = first["snapshot_id"].as_str().unwrap();
        let cursor = first["next_cursor"].as_str().unwrap();
        assert_eq!(first["total_rows"], "2");
        assert_eq!(
            first["rows"][0]["wallet"],
            bs58::encode(wallet).into_string()
        );
        assert!(first["rows"][0]["gross_micro"].is_null());
        assert!(first["rows"][0]["outcomes"][0]["shares_q64"].is_null());
        let second = cache
            .analytics_query(&m, &query, Some(token), Some(cursor), 11)
            .unwrap();
        assert_eq!(second["snapshot_id"], token);
        assert_eq!(
            second["rows"][0]["wallet"],
            bs58::encode([22; 32]).into_string()
        );
        assert!(second["rows"][0]["gross_micro"].is_null());
        assert!(second["rows"][0]["outcomes"][0]["shares_q64"].is_null());
        assert!(second["next_cursor"].is_null());
    }
}

#[test]
fn results_threshold_only_multiple() {
    let (mut p, id, wallet) = analytics_fixture(state::status::RESOLVED);
    let key = model(p.clone()).market_address(id).unwrap();
    let mut position = p.positions.remove(&(key, wallet)).unwrap();
    position.gross = 9_999_999;
    position.entitlement = 20_000_000;
    p.positions.insert((key, wallet), position.clone());
    position.gross = 10_000_000;
    p.positions.insert((key, [22; 32]), position.clone());
    position.gross = 10_000_001;
    p.positions.insert((key, [23; 32]), position);
    let m = model(p);
    let multiple = m
        .market_analytics(
            id,
            AnalyticsView::Results,
            None,
            Some(MarketResultMetric::Multiple),
        )
        .unwrap();
    assert_eq!(multiple.rows.len(), 2);
    assert_eq!(
        m.market_analytics(
            id,
            AnalyticsView::Results,
            None,
            Some(MarketResultMetric::Profit)
        )
        .unwrap()
        .rows
        .len(),
        3
    );
    assert_eq!(
        m.market_analytics(id, AnalyticsView::Positions, None, None)
            .unwrap()
            .rows
            .len(),
        3
    );
}
#[test]
fn results_exact_rank_and_claim_invariance() {
    let (mut p, id, wallet) = analytics_fixture(state::status::RESOLVED);
    let key = model(p.clone()).market_address(id).unwrap();
    let mut position = p.positions.remove(&(key, wallet)).unwrap();
    position.gross = 10_000_000;
    position.entitlement = 20_000_000;
    position.claimable = position.entitlement;
    p.positions.insert((key, wallet), position.clone());
    position.entitlement += 1;
    position.claimable = position.entitlement;
    p.positions.insert((key, [22; 32]), position);
    // Both multiples display as 2.00; the better exact wallet sorts last by key.
    assert_eq!(
        20_000_000u128 * 100 / 10_000_000,
        20_000_001u128 * 100 / 10_000_000
    );
    let read = |p: AccountingProjection, metric| {
        serde_json::to_value(
            model(p)
                .market_analytics(id, AnalyticsView::Results, None, Some(metric))
                .unwrap(),
        )
        .unwrap()
    };
    let mut before = Vec::new();
    for metric in [MarketResultMetric::Multiple, MarketResultMetric::Profit] {
        let page = read(p.clone(), metric);
        assert_eq!(page["rows"].as_array().unwrap().len(), 2);
        assert_eq!(
            page["rows"][0]["wallet"],
            bs58::encode([22; 32]).into_string()
        );
        assert_eq!(
            page["rows"][1]["wallet"],
            bs58::encode(wallet).into_string()
        );
        assert_eq!(page["rows"][0]["profit_micro"], "10000001");
        assert_eq!(page["rows"][1]["profit_micro"], "10000000");
        for (index, entitlement) in [(0, "20000001"), (1, "20000000")] {
            assert_eq!(
                page["rows"][index]["result_multiple"]["numerator"],
                entitlement
            );
            assert_eq!(
                page["rows"][index]["result_multiple"]["denominator"],
                "10000000"
            );
        }
        before.push((metric, page));
    }
    for claimed in p.positions.values_mut() {
        claimed.delivered = true;
        claimed.paid = claimed.entitlement;
        claimed.claimable = 0;
    }
    for (metric, before) in before {
        let after = read(p.clone(), metric);
        for index in 0..2 {
            for field in [
                "wallet",
                "result_multiple",
                "profit_micro",
                "entitlement_micro",
            ] {
                assert_eq!(
                    before["rows"][index][field], after["rows"][index][field],
                    "{field}"
                );
            }
            assert_eq!(before["rows"][index]["paid_micro"], "0");
            assert_eq!(
                after["rows"][index]["paid_micro"],
                after["rows"][index]["entitlement_micro"]
            );
            assert_ne!(
                before["rows"][index]["claimable_micro"],
                after["rows"][index]["claimable_micro"]
            );
            assert_eq!(after["rows"][index]["claimable_micro"], "0");
        }
    }
}
#[test]
fn results_void_has_no_victory_multiple() {
    let (p, id, _) = analytics_fixture(state::status::VOID);
    let m = model(p);
    assert!(m
        .market_analytics(
            id,
            AnalyticsView::Results,
            None,
            Some(MarketResultMetric::Multiple)
        )
        .unwrap()
        .rows
        .is_empty());
    let page = serde_json::to_value(
        m.market_analytics(
            id,
            AnalyticsView::Results,
            None,
            Some(MarketResultMetric::Profit),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(page["rows"][0]["profit_micro"], "0");
    assert!(page["rows"][0]["result_multiple"].is_null());
}

#[test]
fn analytics_capacity_is_unavailable() {
    let (mut p, id, _) = analytics_fixture(state::status::OPEN);
    p.analytics.capacity_exceeded = true;
    let page = analytics_page(p, id);
    assert_eq!(page["availability"], "unavailable");
    assert!(page["rows"][0]["gross_micro"].is_null());
}
#[test]
fn analytics_same_root_cache_budget_and_family_separation() {
    let (p, id, wallet) = analytics_fixture(state::status::OPEN);
    let m = model(p);
    let mut cache = ReadSnapshotCache::default();
    let query = AnalyticsQuery {
        root: AnalyticsRoot::Wallet(wallet),
        view: AnalyticsView::Positions,
        period: ReadPeriod::AllTime,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let first = cache.analytics_query(&m, &query, None, None, 10).unwrap();
    let token = first["snapshot_id"].as_str().unwrap();
    let market_query = AnalyticsQuery {
        root: AnalyticsRoot::Market(id),
        view: AnalyticsView::Positions,
        ..query.clone()
    };
    assert!(cache
        .analytics_query(&m, &market_query, Some(token), None, 11)
        .is_err());
    for n in 0..=MAX_SNAPSHOTS {
        cache
            .analytics_query(&m, &query, None, None, 11 + n as u64)
            .unwrap();
    }
    assert_eq!(cache.retained_snapshots(), MAX_SNAPSHOTS);
    assert!(cache
        .wallet_analytics_model(&m, token, wallet, ReadPeriod::AllTime, 30)
        .is_err());
}
#[test]
fn analytics_indicative_product_and_sum_overflow_are_unavailable() {
    let (mut p, id, wallet) = analytics_fixture(state::status::OPEN);
    let key = model(p.clone()).market_address(id).unwrap();
    p.positions.get_mut(&(key, wallet)).unwrap().shares[0] = u128::MAX;
    let row = analytics_page(p, id)["rows"][0].clone();
    assert!(row["indicative_curve_value_micro"].is_null());
    assert!(row["outcomes"][0]["indicative_curve_value_micro"].is_null());

    let (mut p, id, wallet) = analytics_fixture(state::status::OPEN);
    let key = model(p.clone()).market_address(id).unwrap();
    let q = ((u128::from(u64::MAX) * 3 / 4) / 1_000_000) * (1u128 << 64);
    p.positions.get_mut(&(key, wallet)).unwrap().shares[0] = q;
    p.positions.get_mut(&(key, wallet)).unwrap().shares[1] = q;
    let row = analytics_page(p, id)["rows"][0].clone();
    assert!(row["indicative_curve_value_micro"].is_null());
    assert!(!row["outcomes"][0]["indicative_curve_value_micro"].is_null());
    assert!(!row["outcomes"][1]["indicative_curve_value_micro"].is_null());
    assert!(row["indicative_unknown_reasons"]
        .as_array()
        .unwrap()
        .contains(&Value::String("indicative_sum_overflow".into())));
}

#[test]
fn selected_open_position_precedes_101_unrelated_rows() {
    let (mut p, id, wallet) = analytics_fixture(state::status::OPEN);
    let original_key = model(p.clone()).market_address(id).unwrap();
    let original_market = p.markets[&original_key].clone();
    let original_position = p.positions[&(original_key, wallet)].clone();
    for n in 0..101u8 {
        let other_id = [n; 32];
        if other_id == id {
            continue;
        }
        let key = anchor_lang::prelude::Pubkey::find_program_address(
            &[state::seeds::MARKET, &other_id],
            &market_client::ID,
        )
        .0
        .to_bytes();
        let mut market = original_market.clone();
        market.market_id = other_id;
        p.markets.insert(key, market);
        p.positions.insert((key, wallet), original_position.clone());
    }
    let m = model(p);
    assert!(m.open_positions(wallet).is_err());
    assert_eq!(
        m.open_position(wallet, id).unwrap().unwrap().market_id,
        "63".repeat(32)
    );
}

#[test]
fn wallet_analytics_preserves_terminal_period_and_lifetime_basis() {
    let (mut p, id, wallet) = analytics_fixture(state::status::RESOLVED);
    let key = model(p.clone()).market_address(id).unwrap();
    let original = p.markets[&key].clone();
    let position = p.positions[&(key, wallet)].clone();
    let other_id = [98; 32];
    let other_key = anchor_lang::prelude::Pubkey::find_program_address(
        &[state::seeds::MARKET, &other_id],
        &market_client::ID,
    )
    .0
    .to_bytes();
    let mut other = original.clone();
    other.market_id = other_id;
    other.fixture_id = 42;
    other.terminal.as_mut().unwrap().block_time = Some(NOW - 8 * 86_400);
    p.markets.insert(other_key, other);
    p.positions.insert((other_key, wallet), position);
    let m = model(p.clone());
    let mut cache = ReadSnapshotCache::default();
    let q = AnalyticsQuery {
        root: AnalyticsRoot::Wallet(wallet),
        view: AnalyticsView::Summary,
        period: ReadPeriod::SevenDays,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let summary = cache.analytics_query(&m, &q, None, None, 10).unwrap();
    let token = summary["snapshot_id"].as_str().unwrap();
    assert_eq!(summary["rows"][0]["gross_micro"], "1200000");
    assert_eq!(summary["rows"][0]["profit_micro"], "800000");
    let mut lifetime = q.clone();
    lifetime.period = ReadPeriod::AllTime;
    lifetime.view = AnalyticsView::Positions;
    let positions = cache
        .analytics_query(&m, &lifetime, Some(token), None, 11)
        .unwrap();
    assert_eq!(positions["total_rows"], "2");
    assert_eq!(positions["snapshot_id"], token);
    let history = serde_json::to_value(
        m.wallet_analytics(wallet, AnalyticsView::History, ReadPeriod::SevenDays)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(history["total_rows"], "1");
    assert_eq!(history["rows"][0]["gross_micro"], "1200000");
    let match_page = m
        .wallet_analytics(
            wallet,
            AnalyticsView::History,
            ReadPeriod::Match {
                source_id: 7,
                fixture_id: u64::MAX,
            },
        )
        .unwrap();
    assert_eq!(match_page.rows.len(), 1);
    p.markets
        .get_mut(&key)
        .unwrap()
        .terminal
        .as_mut()
        .unwrap()
        .block_time = None;
    let missing = serde_json::to_value(
        model(p)
            .wallet_analytics(wallet, AnalyticsView::History, ReadPeriod::SevenDays)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(missing["availability"], "available");
    assert_eq!(missing["rows"][0]["availability"], "unavailable");
    assert!(missing["rows"][0]["profit_micro"].is_null());
}

fn assert_analytics_root_fence(left: &Value, right: &Value) {
    for field in [
        "schema_version",
        "snapshot_id",
        "expires_at",
        "binding",
        "as_of",
        "as_of_unix",
        "commitment",
        "availability",
        "coverage",
    ] {
        assert_eq!(left[field], right[field], "root fence changed: {field}");
    }
}

#[test]
fn analytics_root_fence_preserves_partial_seven_day_terminal_refusal() {
    let (mut p, id, wallet) = analytics_fixture(state::status::RESOLVED);
    let key = model(p.clone()).market_address(id).unwrap();
    p.markets
        .get_mut(&key)
        .unwrap()
        .terminal
        .as_mut()
        .unwrap()
        .block_time = None;
    // This observation is insufficient for a 7d terminal window, while the
    // lifetime projection's origin/conservation admission remains unchanged.
    p.availability = Availability::Unavailable(vec![UnavailableReason::MissingTerminalTime]);
    let m = model(p);
    let mut cache = ReadSnapshotCache::default();
    let query = AnalyticsQuery {
        root: AnalyticsRoot::Wallet(wallet),
        view: AnalyticsView::Summary,
        period: ReadPeriod::SevenDays,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let summary = cache.analytics_query(&m, &query, None, None, 10).unwrap();
    let token = summary["snapshot_id"].as_str().unwrap();
    assert_eq!(summary["availability"], "available");
    assert_eq!(summary["coverage"]["complete"], true);
    assert_eq!(
        summary["coverage"]["unknown_reasons"],
        serde_json::json!([])
    );
    assert_eq!(summary["rows"][0]["availability"], "unavailable");
    assert!(summary["rows"][0]["unknown_reasons"]
        .as_array()
        .unwrap()
        .contains(&Value::String("missing_terminal_time".into())));
    for field in ["gross_micro", "profit_micro", "roi", "resolved_count"] {
        assert!(summary["rows"][0][field].is_null(), "{field} leaked");
    }
    for (view, period) in [
        (AnalyticsView::History, ReadPeriod::SevenDays),
        (AnalyticsView::Positions, ReadPeriod::AllTime),
        (AnalyticsView::Activity, ReadPeriod::AllTime),
        (AnalyticsView::Summary, ReadPeriod::AllTime),
        (AnalyticsView::History, ReadPeriod::AllTime),
    ] {
        let next_query = AnalyticsQuery {
            view,
            period,
            ..query.clone()
        };
        let page = cache
            .analytics_query(&m, &next_query, Some(token), None, 11)
            .unwrap();
        assert_analytics_root_fence(&summary, &page);
        if view == AnalyticsView::History && period == ReadPeriod::SevenDays {
            assert_eq!(page["rows"][0]["availability"], "unavailable");
            assert!(page["rows"][0]["gross_micro"].is_null());
            assert!(page["rows"][0]["profit_micro"].is_null());
        }
        if view == AnalyticsView::Positions {
            assert_eq!(page["rows"][0]["availability"], "available");
            assert_eq!(page["rows"][0]["gross_micro"], "1200000");
            assert_eq!(page["rows"][0]["profit_micro"], "800000");
            assert!(page["rows"][0]["indicative_curve_value_micro"].is_null());
        }
    }
}

#[test]
fn analytics_root_fence_preserves_missing_price_and_entry_basis_refusals() {
    for missing_price in [true, false] {
        let (mut p, id, wallet) = analytics_fixture(state::status::OPEN);
        let key = model(p.clone()).market_address(id).unwrap();
        if missing_price {
            p.analytics.prices.remove(&(key, 0));
        } else {
            p.positions
                .get_mut(&(key, wallet))
                .unwrap()
                .gross_by_outcome[1] += 1;
        }
        let m = model(p);
        let mut cache = ReadSnapshotCache::default();
        let query = AnalyticsQuery {
            root: AnalyticsRoot::Market(id),
            view: AnalyticsView::Positions,
            period: ReadPeriod::AllTime,
            outcome: None,
            metric: None,
            limit: 50,
        };
        let positions = cache.analytics_query(&m, &query, None, None, 10).unwrap();
        let token = positions["snapshot_id"].as_str().unwrap();
        assert_eq!(positions["availability"], "available");
        assert_eq!(positions["rows"][0]["gross_micro"], "1200000");
        assert_eq!(
            positions["rows"][0]["indicative_availability"],
            "unavailable"
        );
        assert!(positions["rows"][0]["indicative_curve_value_micro"].is_null());
        assert!(positions["rows"][0]["reference_change_num"].is_null());
        let expected = if missing_price {
            "missing_price"
        } else {
            "incomplete_entry_basis"
        };
        assert!(positions["rows"][0]["indicative_unknown_reasons"]
            .as_array()
            .unwrap()
            .contains(&Value::String(expected.into())));
        if missing_price {
            assert!(positions["rows"][0]["outcomes"][0]["current_price_q64"].is_null());
        } else {
            assert!(positions["rows"][0]["outcomes"][0]["entry_gross_micro"].is_null());
            assert!(positions["rows"][0]["outcomes"][0]["average_entry"].is_null());
        }
        for (view, outcome, metric) in [
            (AnalyticsView::History, None, None),
            (AnalyticsView::Holders, Some(0), None),
            (AnalyticsView::Activity, None, None),
            (
                AnalyticsView::Results,
                None,
                Some(MarketResultMetric::Profit),
            ),
        ] {
            let next_query = AnalyticsQuery {
                view,
                outcome,
                metric,
                ..query.clone()
            };
            let page = cache
                .analytics_query(&m, &next_query, Some(token), None, 11)
                .unwrap();
            assert_analytics_root_fence(&positions, &page);
        }
    }
}

#[test]
fn analytics_root_fence_does_not_promote_refused_market_rows() {
    let (mut p, id, _) = analytics_fixture(state::status::RESOLVED);
    let key = model(p.clone()).market_address(id).unwrap();
    p.markets.get_mut(&key).unwrap().availability =
        Availability::Unavailable(vec![UnavailableReason::MissingConservation]);
    let m = model(p);
    let mut cache = ReadSnapshotCache::default();
    let query = AnalyticsQuery {
        root: AnalyticsRoot::Market(id),
        view: AnalyticsView::Positions,
        period: ReadPeriod::AllTime,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let positions = cache.analytics_query(&m, &query, None, None, 10).unwrap();
    let token = positions["snapshot_id"].as_str().unwrap();
    assert_eq!(positions["availability"], "available");
    assert_eq!(positions["rows"][0]["availability"], "unavailable");
    assert!(positions["rows"][0]["unknown_reasons"]
        .as_array()
        .unwrap()
        .contains(&Value::String("missing_conservation".into())));
    for field in [
        "gross_micro",
        "profit_micro",
        "entitlement_micro",
        "roi",
        "result_multiple",
        "indicative_curve_value_micro",
    ] {
        assert!(positions["rows"][0][field].is_null(), "{field} leaked");
    }
    for (view, outcome, metric) in [
        (AnalyticsView::History, None, None),
        (AnalyticsView::Holders, Some(0), None),
        (AnalyticsView::Activity, None, None),
        (
            AnalyticsView::Results,
            None,
            Some(MarketResultMetric::Profit),
        ),
    ] {
        let next_query = AnalyticsQuery {
            view,
            outcome,
            metric,
            ..query.clone()
        };
        let page = cache
            .analytics_query(&m, &next_query, Some(token), None, 11)
            .unwrap();
        assert_analytics_root_fence(&positions, &page);
        if view == AnalyticsView::Results {
            assert_eq!(page["total_rows"], "0");
        }
    }
}

#[test]
fn analytics_root_fence_retains_global_conservation_refusal_for_empty_views() {
    let (mut p, id, _) = analytics_fixture(state::status::RESOLVED);
    p.availability = Availability::Unavailable(vec![UnavailableReason::MissingConservation]);
    let m = model(p);
    let mut cache = ReadSnapshotCache::default();
    let query = AnalyticsQuery {
        root: AnalyticsRoot::Market(id),
        view: AnalyticsView::Positions,
        period: ReadPeriod::AllTime,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let positions = cache.analytics_query(&m, &query, None, None, 10).unwrap();
    assert_eq!(positions["availability"], "unavailable");
    assert_eq!(positions["coverage"]["complete"], false);
    assert!(positions["coverage"]["unknown_reasons"]
        .as_array()
        .unwrap()
        .contains(&Value::String("missing_conservation".into())));
    assert!(positions["rows"][0]["gross_micro"].is_null());
    let token = positions["snapshot_id"].as_str().unwrap();
    let results = cache
        .analytics_query(
            &m,
            &AnalyticsQuery {
                view: AnalyticsView::Results,
                metric: Some(MarketResultMetric::Profit),
                ..query
            },
            Some(token),
            None,
            11,
        )
        .unwrap();
    assert_analytics_root_fence(&positions, &results);
    assert_eq!(results["total_rows"], "0");
}

fn assert_wallet_analytics_share_root_rejects_rebound_model(changed_genesis: bool) {
    let (p, _, wallet) = analytics_fixture(state::status::OPEN);
    let m = model(p.clone());
    let query = AnalyticsQuery {
        root: AnalyticsRoot::Wallet(wallet),
        view: AnalyticsView::Summary,
        period: ReadPeriod::AllTime,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let mut cache = ReadSnapshotCache::default();
    let first = cache.analytics_query(&m, &query, None, None, 10).unwrap();
    let token = first["snapshot_id"].as_str().unwrap();
    let mut rebound = p;
    rebound.as_of = 11;
    if changed_genesis {
        rebound.analytics.genesis = Some([9; 32]);
    } else {
        rebound.analytics.program = Some([9; 32]);
    }
    let current = model(rebound);
    assert!(matches!(
        cache.analytics_query(&current, &query, Some(token), None, 11),
        Err(ReadApiError::CursorContext)
    ));
    assert!(matches!(
        cache.wallet_analytics_root(&current, token, wallet, ReadPeriod::AllTime, 11),
        Err(ReadApiError::CursorContext)
    ));
    assert!(matches!(
        cache.wallet_analytics_model(&current, token, wallet, ReadPeriod::AllTime, 11),
        Err(ReadApiError::CursorContext)
    ));
    assert_eq!(cache.retained_snapshots(), 1);
}

#[test]
fn wallet_analytics_share_root_rejects_changed_genesis() {
    assert_wallet_analytics_share_root_rejects_rebound_model(true);
}

#[test]
fn wallet_analytics_share_root_rejects_changed_program() {
    assert_wallet_analytics_share_root_rejects_rebound_model(false);
}

#[test]
fn wallet_analytics_share_root_preserves_same_binding_refresh() {
    let (p, id, wallet) = analytics_fixture(state::status::OPEN);
    let m = model(p);
    let query = AnalyticsQuery {
        root: AnalyticsRoot::Wallet(wallet),
        view: AnalyticsView::Summary,
        period: ReadPeriod::AllTime,
        outcome: None,
        metric: None,
        limit: 50,
    };
    let mut cache = ReadSnapshotCache::default();
    let first = cache.analytics_query(&m, &query, None, None, 10).unwrap();
    let token = first["snapshot_id"].as_str().unwrap();
    let mut next = analytics_fixture(state::status::RESOLVED).0;
    next.as_of = 11;
    let current = model(next);
    let (root, expires_at) = cache
        .wallet_analytics_root(&current, token, wallet, ReadPeriod::SevenDays, 309)
        .unwrap();
    assert_eq!(expires_at, 310);
    assert_eq!(
        root.open_position(wallet, id).unwrap().unwrap().status,
        "open"
    );
    assert_eq!(
        cache
            .analytics_query(&current, &query, Some(token), None, 309)
            .unwrap()["as_of"],
        "10"
    );
    assert_eq!(cache.retained_snapshots(), 1);
}

pub(crate) mod outcomes_b2 {
    use super::*;
    use anchor_lang::{prelude::Pubkey, InstructionData, ToAccountMetas};
    use flashpoint_keeper::indexer::{
        accounting::project_accounting,
        read_api::{AnalyticsProtocol, AnalyticsQuery, AnalyticsRoot, AnalyticsView},
        store::{IndexBatch, IndexSnapshot, ReceiptInput, StoredReceipt},
        ReceiptContext,
    };
    use flashpoint_keeper::{
        rpc::Commitment,
        store::{digest_bytes, Store},
    };
    use serde_json::json;

    pub(super) fn base() -> (IndexSnapshot, [u8; 32]) {
        cp5_native::fixture(cp5_native::Case {
            status: state::status::OPEN,
            holdings: vec![],
            counterparty_gross: None,
            ..Default::default()
        })
    }
    fn receipt(
        snapshot: &IndexSnapshot,
        ordinal: u32,
        keys: Vec<Pubkey>,
        writable: usize,
        signers: usize,
        accounts: Vec<usize>,
        data: Vec<u8>,
        failure: Value,
        finalized: bool,
    ) -> ReceiptInput {
        let binding = snapshot.binding.as_ref().unwrap();
        let mut signature = [71; 64];
        signature[..4].copy_from_slice(&ordinal.to_le_bytes());
        let raw = json!({"version":"legacy","slot":5,"blockTime":NOW-1,
            "transaction":{"signatures":(0..signers).map(|n|bs58::encode(if n==0 {signature} else {[11;64]}).into_string()).collect::<Vec<_>>(),
            "message":{"header":{"numRequiredSignatures":signers,"numReadonlySignedAccounts":0,
                "numReadonlyUnsignedAccounts":keys.len()-writable},
                "accountKeys":keys.iter().map(ToString::to_string).collect::<Vec<_>>(),
                "recentBlockhash":bs58::encode([5;32]).into_string(),
                "instructions":[{"programIdIndex":keys.iter().position(|key|*key==market_client::ID).unwrap(),
                    "accounts":accounts,"data":bs58::encode(data).into_string()}]}},
            "meta":{"err":failure,"fee":5000,"innerInstructions":[]}});
        ReceiptInput {
            context: ReceiptContext {
                genesis: binding.genesis,
                program: binding.program,
                signature,
                slot: 5,
                block_hash: Some([6; 32]),
                context_slot: Some(snapshot.watermark),
                commitment: if finalized {
                    Commitment::Finalized
                } else {
                    Commitment::Confirmed
                },
            },
            raw,
            block_ordinal: ordinal,
        }
    }
    pub(super) fn failed_buy(snapshot: &IndexSnapshot, id: [u8; 32], ordinal: u32) -> ReceiptInput {
        failed_buy_with_referrer(snapshot, id, ordinal, None)
    }
    fn failed_buy_with_referrer(
        snapshot: &IndexSnapshot,
        id: [u8; 32],
        ordinal: u32,
        referrer: Option<Pubkey>,
    ) -> ReceiptInput {
        let program = market_client::ID;
        let pda = |seeds: &[&[u8]]| Pubkey::find_program_address(seeds, &program).0;
        let market = pda(&[state::seeds::MARKET, &id]);
        let buyer = Pubkey::new_from_array([3; 32]);
        let metas = market_client::accounts::Buy {
            config: pda(&[state::seeds::CONFIG]),
            market,
            position: pda(&[state::seeds::POSITION, market.as_ref(), buyer.as_ref()]),
            buyer,
            buyer_token: Pubkey::new_from_array([21; 32]),
            vault: pda(&[state::seeds::VAULT, market.as_ref()]),
            usdc_mint: Pubkey::new_from_array([22; 32]),
            token_program: anchor_spl::token::ID,
            referral_accrual: referrer
                .map(|r| pda(&[state::seeds::REFERRAL_ACCRUAL, market.as_ref(), r.as_ref()])),
            event_authority: pda(&[b"__event_authority"]),
            program,
        }
        .to_account_metas(None);
        let mut keys = vec![Pubkey::new_from_array([1; 32]), buyer];
        keys.extend(
            metas
                .iter()
                .filter(|m| m.is_writable && m.pubkey != buyer)
                .map(|m| m.pubkey),
        );
        let writable = keys.len();
        keys.extend(
            metas
                .iter()
                .filter(|m| !m.is_writable && m.pubkey != buyer)
                .map(|m| m.pubkey),
        );
        let mut unique = std::collections::HashSet::new();
        keys.retain(|key| unique.insert(*key));
        let accounts = metas
            .iter()
            .map(|m| keys.iter().position(|key| *key == m.pubkey).unwrap())
            .collect();
        receipt(
            snapshot,
            ordinal,
            keys,
            writable,
            2,
            accounts,
            market_client::instruction::Buy {
                outcome: 1,
                gross: 123,
                min_shares: 456,
                expected_epoch: 7,
                client_intent_id: [8; 16],
                referrer,
            }
            .data(),
            json!({"InstructionError":[0,{"Custom":7}]}),
            true,
        )
    }
    pub(super) fn opening(
        snapshot: &IndexSnapshot,
        id: [u8; 32],
        ordinal: u32,
        finalized: bool,
        beneficiary: u8,
    ) -> ReceiptInput {
        let program = market_client::ID;
        let market = Pubkey::find_program_address(&[state::seeds::MARKET, &id], &program).0;
        let beneficiary = Pubkey::new_from_array([beneficiary; 32]);
        let position = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                beneficiary.as_ref(),
            ],
            &program,
        )
        .0;
        receipt(
            snapshot,
            ordinal,
            vec![
                Pubkey::new_from_array([1; 32]),
                Pubkey::new_from_array([3; 32]),
                position,
                market,
                beneficiary,
                anchor_lang::system_program::ID,
                program,
            ],
            3,
            2,
            vec![1, 3, 4, 2, 5],
            market_client::instruction::OpenPosition {}.data(),
            Value::Null,
            finalized,
        )
    }
    pub(super) fn persisted(snapshot: &IndexSnapshot, extra: Vec<ReceiptInput>) -> IndexSnapshot {
        let dir = std::env::temp_dir().join(format!(
            "fp029-b2-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("index.sqlite");
        let binding = snapshot.binding.as_ref().unwrap();
        let mut all: Vec<_> = snapshot
            .canonical_receipts
            .iter()
            .map(|r| r.context.input().unwrap())
            .chain(snapshot.pending_receipts.iter().map(|r| r.input().unwrap()))
            .collect();
        all.extend(extra);
        {
            let mut db = Store::open(&path).unwrap();
            db.migrate_index(binding).unwrap();
            // The existing source admission allows at most 100 receipts per batch.
            for chunk in all.chunks(100) {
                db.commit_index_batch(
                    binding,
                    &IndexBatch {
                        receipts: chunk.to_vec(),
                        watermark: snapshot.watermark,
                        coverage: snapshot.coverage.clone(),
                        census: snapshot.census.clone(),
                        vaults: snapshot.vaults.clone(),
                        ..Default::default()
                    },
                )
                .unwrap();
            }
        }
        let db = Store::open(&path).unwrap();
        let result = db.index_snapshot().unwrap();
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
        result
    }
    fn query(wallet: [u8; 32]) -> AnalyticsQuery {
        AnalyticsQuery {
            root: AnalyticsRoot::Wallet(wallet),
            view: AnalyticsView::Activity,
            period: ReadPeriod::AllTime,
            outcome: None,
            metric: None,
            limit: 1,
        }
    }
    fn v2(m: &FinancialReadModel, q: &AnalyticsQuery, cache: &mut ReadSnapshotCache) -> Value {
        cache
            .analytics_query_versioned(m, q, None, None, 10, AnalyticsProtocol::V2)
            .unwrap()
    }
    #[test]
    fn failed_only_wallet_activity_survives_root_freeze() {
        let (s, id) = base();
        let before = project_accounting(&s).unwrap();
        use anchor_lang::{AnchorSerialize, Discriminator};
        use flashpoint_keeper::indexer::{
            codec::{decode_event, ProgramEvent},
            outcome::ValidationMode,
            outcome::{
                classify_receipt, requested_buys, AdmittedMarketIdentity, TransactionOutcome,
            },
        };
        let referrer = Pubkey::new_from_array([71; 32]);
        let forged = Pubkey::new_from_array([72; 32]);
        let mut attempted = failed_buy_with_referrer(&s, id, 100, Some(referrer));
        let market =
            Pubkey::find_program_address(&[state::seeds::MARKET, &id], &market_client::ID).0;
        let bought = market_client::events::Bought {
            envelope: market_client::events::MarketEnvelope {
                schema_version: 1,
                market,
                event_seq: 1,
                slot: 5,
                unix_ts: NOW - 1,
            },
            authority: forged,
            outcome: 1,
            gross: 123,
            fee: 1,
            net: 122,
            shares: 456,
            cashback: 0,
            referrer: Some(referrer),
            referral_amount: 0,
            epoch: 7,
            client_intent_id: [8; 16],
            post_r: 122,
            post_s: 456,
            post_p: 1,
        };
        let mut frame = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
        frame.extend(market_client::events::Bought::DISCRIMINATOR);
        bought.serialize(&mut frame).unwrap();
        assert!(
            matches!(decode_event(&frame).unwrap().event, ProgramEvent::Bought(ref b) if b.authority == forged)
        );
        let keys = attempted.raw["transaction"]["message"]["accountKeys"]
            .as_array()
            .unwrap();
        let program_index = keys
            .iter()
            .position(|k| *k == market_client::ID.to_string())
            .unwrap();
        let event_authority =
            Pubkey::find_program_address(&[b"__event_authority"], &market_client::ID).0;
        let auth_index = keys
            .iter()
            .position(|k| *k == event_authority.to_string())
            .unwrap();
        attempted.raw["meta"]["innerInstructions"] = json!([{"index":0,"instructions":[{"programIdIndex":program_index,"accounts":[auth_index],"data":bs58::encode(frame).into_string(),"stackHeight":2}]}]);
        let classified = classify_receipt(
            &attempted.raw,
            &attempted.context,
            ValidationMode::StrictFlashpoint,
        )
        .unwrap();
        assert!(matches!(
            classified.outcome,
            TransactionOutcome::FailedAttempt { .. }
        ));
        assert!(classified.decoded.events.is_empty());
        assert!(classified.parsed.events.is_empty());
        let buys = requested_buys(
            &classified,
            &[AdmittedMarketIdentity {
                market: market.to_bytes(),
                market_id: id,
                k: 2,
            }],
            attempted.context.program,
        );
        assert_eq!(buys.len(), 1);
        assert_eq!(buys[0].buyer, [3; 32]);
        assert_eq!(buys[0].referrer, Some(referrer.to_bytes()));
        let actors = [[1; 32], [3; 32], referrer.to_bytes(), forged.to_bytes()];
        for (i, actor) in actors.iter().enumerate() {
            assert!(!actors[..i].contains(actor));
        }
        let attempted_signature = attempted.context.signature;
        let saved = persisted(&s, vec![attempted, failed_buy(&s, id, 101)]);
        assert!(saved
            .canonical_receipts
            .iter()
            .any(|r| r.context.signature == attempted_signature));
        let after = project_accounting(&saved).unwrap();
        assert_eq!(
            format!("{before:?}"),
            format!("{after:?}"),
            "failed receipts changed money/events"
        );
        let m = FinancialReadModel::from_snapshot(&saved, NOW).unwrap();
        let mut cache = ReadSnapshotCache::default();
        let q = query([3; 32]);
        let first = v2(&m, &q, &mut cache);
        assert_eq!(first["total_rows"], "2");
        let row = &first["rows"][0];
        assert_eq!(row["kind"], "failed_attempt");
        assert_eq!(
            row["receipt"]["fee_payer"],
            bs58::encode([1; 32]).into_string()
        );
        assert_eq!(row["receipt"]["network_fee_lamports"], "5000");
        assert_eq!(
            row["requested_buys"][0]["buyer"],
            bs58::encode([3; 32]).into_string()
        );
        assert_eq!(row["requested_buys"][0]["reached"], "at_failure");
        assert!(row.get("gross_micro").is_none());
        let token = first["snapshot_id"].as_str().unwrap();
        let cursor = first["next_cursor"].as_str().unwrap();
        let newer = persisted(&saved, vec![failed_buy(&saved, id, 102)]);
        let current = FinancialReadModel::from_snapshot(&newer, NOW).unwrap();
        let second = cache
            .analytics_query_versioned(
                &current,
                &q,
                Some(token),
                Some(cursor),
                11,
                AnalyticsProtocol::V2,
            )
            .unwrap();
        let reload = cache
            .analytics_query_versioned(&current, &q, Some(token), None, 12, AnalyticsProtocol::V2)
            .unwrap();
        assert_eq!(reload, first);
        assert_eq!(second["snapshot_id"], first["snapshot_id"]);
        assert_eq!(second["expires_at"], first["expires_at"]);
        assert_eq!(second["total_rows"], "2");
        assert_ne!(
            second["rows"][0]["receipt"]["signature"],
            row["receipt"]["signature"]
        );
        assert!(v2(&m, &query([1; 32]), &mut cache)["rows"]
            .as_array()
            .unwrap()
            .is_empty());
        for actor in [referrer.to_bytes(), forged.to_bytes()] {
            let foreign = v2(&m, &query(actor), &mut cache);
            assert_eq!(foreign["total_rows"], "0");
            assert!(foreign["rows"].as_array().unwrap().is_empty());
        }
    }
    #[test]
    fn receipt_bounds_do_not_narrow_v1_or_unrelated_roots() {
        let (s, id) = base();
        // Exercise the read-model boundary over a valid retained synthetic corpus.
        // Store batch/reopen is covered above; its aggregate writer boundaries are
        // independently exercised by indexer::store::retention_tests. Replaying
        // 101 full Store reconstructions here is quadratic test setup, not B2.
        let mut saved = s.clone();
        for ordinal in 100..10101 {
            let input = failed_buy(&s, id, ordinal);
            let stored = StoredReceipt {
                genesis: input.context.genesis,
                program: input.context.program,
                signature: input.context.signature.to_vec(),
                slot: input.context.slot,
                block_hash: input.context.block_hash.unwrap(),
                context_slot: input.context.context_slot.unwrap(),
                finalized: true,
                raw_digest: digest_bytes(&serde_json::to_vec(&input.raw).unwrap()),
                raw: input.raw,
                block_ordinal: input.block_ordinal,
            };
            saved
                .canonical_receipts
                .push(flashpoint_keeper::indexer::store::CanonicalReceipt { context: stored });
        }
        saved.canonical_count = saved.canonical_receipts.len() as u64;
        let retained: Vec<&StoredReceipt> = saved
            .canonical_receipts
            .iter()
            .map(|r| &r.context)
            .chain(&saved.pending_receipts)
            .collect();
        assert!(retained.len() <= 20_000);
        assert!(serde_json::to_vec(&retained).unwrap().len() <= 64 * 1024 * 1024);
        let m = FinancialReadModel::from_snapshot(&saved, NOW)
            .expect("valid source corpus must not receive derived-global limit");
        let mut cache = ReadSnapshotCache::default();
        let unrelated = query([99; 32]);
        let legacy = cache
            .analytics_query(&m, &unrelated, None, None, 10)
            .unwrap();
        assert_eq!(legacy["schema_version"], 1);
        assert!(v2(&m, &unrelated, &mut cache)["rows"]
            .as_array()
            .unwrap()
            .is_empty());
        assert!(matches!(
            cache.analytics_query_versioned(
                &m,
                &query([3; 32]),
                None,
                None,
                10,
                AnalyticsProtocol::V2
            ),
            Err(ReadApiError::SnapshotCapacity)
        ));
    }
    #[test]
    fn confirmed_opening_is_incomplete_only_for_its_requestor() {
        let (s, id) = base();
        let saved = persisted(&s, vec![opening(&s, id, 100, false, 4)]);
        let m = FinancialReadModel::from_snapshot(&saved, NOW).unwrap();
        let mut cache = ReadSnapshotCache::default();
        let row = v2(&m, &query([3; 32]), &mut cache);
        assert_eq!(
            row["total_rows"], "1",
            "requestor's incomplete opening disappeared"
        );
        let row = &row["rows"][0];
        assert_eq!(row["kind"], "incomplete_evidence");
        assert_eq!(row["reason"], "insufficient_finality");
        assert_eq!(row["availability"], "unavailable");
        assert!(row["requested_buys"].as_array().unwrap().is_empty());
        let opening = &row["requested_openings"][0];
        assert_eq!(opening["requestor"], bs58::encode([3; 32]).into_string());
        assert_eq!(opening["beneficiary"], bs58::encode([4; 32]).into_string());
        assert_eq!(
            row["receipt"]["fee_payer"],
            bs58::encode([1; 32]).into_string()
        );
        for wallet in [[1; 32], [4; 32]] {
            assert!(v2(&m, &query(wallet), &mut cache)["rows"]
                .as_array()
                .unwrap()
                .is_empty());
        }
    }

    fn two_markets() -> (IndexSnapshot, [[u8; 32]; 2]) {
        use flashpoint_keeper::indexer::reconcile::{decode_vault_snapshot, encode_vault_snapshot};
        use flashpoint_keeper::rpc::AccountSnapshot;
        let make = |fixture_id| {
            cp5_native::fixture(cp5_native::Case {
                fixture_id,
                status: state::status::OPEN,
                holdings: vec![],
                counterparty_gross: None,
                ..Default::default()
            })
        };
        let (mut a, id_a) = make(41);
        let (b, id_b) = make(42);
        assert_eq!(a.binding, b.binding);
        let mut ca: Value = serde_json::from_slice(&a.census).unwrap();
        let cb: Value = serde_json::from_slice(&b.census).unwrap();
        let mut accounts = BTreeMap::new();
        for row in ca["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .chain(cb["accounts"].as_array().unwrap())
        {
            let key = serde_json::to_vec(&row["pubkey"]).unwrap();
            if let Some(old) = accounts.insert(key, row.clone()) {
                assert_eq!(old, *row, "shared census account changed");
            }
        }
        ca["accounts"] = json!(accounts.into_values().collect::<Vec<_>>());
        a.census = serde_json::to_vec(&ca).unwrap();
        let (ka, va) = decode_vault_snapshot(&a.vaults).unwrap();
        let (kb, vb) = decode_vault_snapshot(&b.vaults).unwrap();
        assert_eq!(va.context_slot, vb.context_slot);
        let mut vaults = BTreeMap::new();
        for (key, account) in ka
            .into_iter()
            .zip(va.accounts)
            .chain(kb.into_iter().zip(vb.accounts))
        {
            if let Some(old) = vaults.insert(key, account.clone()) {
                assert_eq!(
                    format!("{old:?}"),
                    format!("{account:?}"),
                    "shared vault changed"
                );
            }
        }
        let (keys, accounts): (Vec<_>, Vec<_>) = vaults.into_iter().unzip();
        a.vaults = encode_vault_snapshot(
            &keys,
            &AccountSnapshot {
                context_slot: va.context_slot,
                accounts,
            },
        )
        .unwrap();
        // Retain one shared Config, regenerate unique physical identity for B.
        for (i, mut row) in b.canonical_receipts.into_iter().skip(1).enumerate() {
            let mut signature = [77; 64];
            signature[..4].copy_from_slice(&(1000 + i as u32).to_le_bytes());
            row.context.signature = signature.to_vec();
            row.context.block_ordinal = 1000 + i as u32;
            row.context.raw["transaction"]["signatures"][0] =
                json!(bs58::encode(signature).into_string());
            row.context.raw_digest = digest_bytes(&serde_json::to_vec(&row.context.raw).unwrap());
            a.canonical_receipts.push(row);
        }
        a.binding = Some(cp5_native::local_store_fixture(&mut a));
        let saved = persisted(&a, vec![]);
        (saved, [id_a, id_b])
    }
    #[test]
    fn match_filters_all_outcome_kinds_without_renewing_root() {
        let (s, ids) = two_markets();
        let mut inputs = Vec::new();
        for (n, id) in ids.iter().enumerate() {
            let ordinal = 200 + n as u32 * 10;
            inputs.push(failed_buy(&s, *id, ordinal));
            let mut incomplete = failed_buy(&s, *id, ordinal + 1);
            incomplete.raw["meta"]["err"] = Value::Null;
            inputs.push(incomplete);
            inputs.push(opening(&s, *id, ordinal + 2, true, 4));
            inputs.push(opening(&s, *id, ordinal + 3, false, 5));
        }
        let saved = persisted(&s, inputs);
        let m = FinancialReadModel::from_snapshot(&saved, NOW).unwrap();
        let mut cache = ReadSnapshotCache::default();
        let mut q = query([3; 32]);
        q.limit = 100;
        let all = v2(&m, &q, &mut cache);
        assert_eq!(all["total_rows"], "8");
        let token = all["snapshot_id"].as_str().unwrap();
        for (fixture_id, id) in [41, 42].into_iter().zip(ids) {
            q.period = ReadPeriod::Match {
                source_id: 7,
                fixture_id,
            };
            q.limit = 2;
            let first = cache
                .analytics_query_versioned(&m, &q, Some(token), None, 11, AnalyticsProtocol::V2)
                .unwrap();
            assert_eq!(first["total_rows"], "4");
            assert_eq!(first["snapshot_id"], all["snapshot_id"]);
            assert_eq!(first["expires_at"], all["expires_at"]);
            let second = cache
                .analytics_query_versioned(
                    &m,
                    &q,
                    Some(token),
                    first["next_cursor"].as_str(),
                    12,
                    AnalyticsProtocol::V2,
                )
                .unwrap();
            assert!(second["next_cursor"].is_null());
            let rows: Vec<_> = first["rows"]
                .as_array()
                .unwrap()
                .iter()
                .chain(second["rows"].as_array().unwrap())
                .collect();
            let mut kinds = BTreeMap::<String, usize>::new();
            for row in rows {
                *kinds
                    .entry(row["kind"].as_str().unwrap().into())
                    .or_default() += 1;
                let details: Vec<_> = if row["kind"] == "successful_effects" {
                    vec![&row["payload"]["opening"]]
                } else {
                    row["requested_buys"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .chain(
                            row.get("requested_openings")
                                .and_then(Value::as_array)
                                .into_iter()
                                .flatten(),
                        )
                        .collect()
                };
                assert!(!details.is_empty());
                for detail in details {
                    assert_eq!(
                        detail["market_id"],
                        id.iter().map(|b| format!("{b:02x}")).collect::<String>()
                    );
                }
            }
            assert_eq!(kinds["failed_attempt"], 1);
            assert_eq!(kinds["incomplete_evidence"], 2);
            assert_eq!(kinds["successful_effects"], 1);
        }
    }
}

/// Shared simulated source corpus for the actual browser transport example.
/// This data-only model grants no current native view or signing capability.
pub(crate) fn outcome_wire_model() -> (FinancialReadModel, String, String) {
    outcome_wire_model_at(NOW, false)
}

/// Keep the fixed-clock OPEN wrapper for all existing outcome controls.
pub(crate) fn outcome_wire_model_at(
    now: i64,
    refreshed: bool,
) -> (FinancialReadModel, String, String) {
    outcome_wire_case_at(
        now,
        refreshed,
        cp5_native::Case {
            status: state::status::OPEN,
            ..Default::default()
        },
    )
}

/// Use completed history so the unchanged Share SDK admission can succeed.
pub(crate) fn outcome_wire_conformance_model_at(
    now: i64,
    refreshed: bool,
) -> (FinancialReadModel, String, String) {
    outcome_wire_case_at(
        now,
        refreshed,
        cp5_native::Case {
            terminal_time: Some(now - 1),
            ..Default::default()
        },
    )
}

// This is a same-binding model replacement, not an append-only ingestion proof.
fn outcome_wire_case_at(
    now: i64,
    refreshed: bool,
    mut case: cp5_native::Case,
) -> (FinancialReadModel, String, String) {
    case.holdings = if refreshed { vec![0, 0] } else { vec![0] };
    let (snapshot, id) = cp5_native::fixture(case);
    let failed = outcomes_b2::failed_buy(&snapshot, id, 100);
    let mut incomplete = outcomes_b2::failed_buy(&snapshot, id, 101);
    incomplete.raw["meta"]["err"] = Value::Null;
    let finalized_opening = outcomes_b2::opening(&snapshot, id, 102, true, 4);
    let confirmed_opening = outcomes_b2::opening(&snapshot, id, 103, false, 5);
    let mut extra = vec![failed, incomplete, finalized_opening, confirmed_opening];
    // Set receipt time before Store admission computes the canonical raw digest.
    for receipt in &mut extra {
        receipt.raw["blockTime"] = serde_json::json!(now - 1);
    }
    let saved = outcomes_b2::persisted(&snapshot, extra);
    (
        FinancialReadModel::from_snapshot(&saved, now).unwrap(),
        id.iter().map(|byte| format!("{byte:02x}")).collect(),
        bs58::encode([3; 32]).into_string(),
    )
}

#[test]
fn analytics_sequence_axis_preserves_gaps() {
    use flashpoint_keeper::indexer::accounting::{AnalyticsEvent, AnalyticsEventKind};
    let (mut projection, market_id, wallet) = analytics_fixture(state::status::OPEN);
    let market = model(projection.clone()).market_address(market_id).unwrap();
    let identities = [(2, 1, 0, 1), (5, 7, 2, 3), (9, 3, 1, 2)];
    let times = [Some(NOW - 3), None, Some(NOW - 1)];
    for (index, (slot, block_ordinal, outer_index, inner_ordinal)) in
        identities.into_iter().enumerate()
    {
        let mut prices = [None; 8];
        prices[0] = Some((1u128 << 64) + index as u128);
        projection.analytics.events.push(AnalyticsEvent {
            id: CausalEventId {
                slot,
                block_ordinal,
                outer_index,
                inner_ordinal,
            },
            market,
            kind: AnalyticsEventKind::Bought,
            block_time: times[index],
            authority: Some(wallet),
            outcome: Some(0),
            gross_micro: Some(600_000),
            shares_q64: Some(1u128 << 64),
            stored_prices_q64: prices,
        });
    }
    for missing_prefix in [false, true] {
        let mut candidate = projection.clone();
        if missing_prefix {
            candidate.markets.get_mut(&market).unwrap().availability =
                Availability::Unavailable(vec![UnavailableReason::MissingPrefix {
                    expected: 2,
                    found: 3,
                }]);
        }
        let page = serde_json::to_value(
            model(candidate)
                .market_analytics(market_id, AnalyticsView::History, Some(0), None)
                .unwrap(),
        )
        .unwrap();
        let rows = page["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(page["as_of"], "10");
        assert_eq!(page["as_of_unix"], NOW.to_string());
        for (index, row) in rows.iter().enumerate() {
            let (slot, block_ordinal, outer_index, inner_ordinal) = identities[index];
            assert_eq!(
                row["causal_id"],
                serde_json::json!({
                    "slot":slot.to_string(), "block_ordinal":block_ordinal.to_string(),
                    "outer_index":outer_index.to_string(), "inner_ordinal":inner_ordinal.to_string()
                })
            );
            assert_eq!(
                row["block_time"],
                times[index]
                    .map(|time| Value::String(time.to_string()))
                    .unwrap_or(Value::Null),
                "an unknown verified UTC must never become the observation clock"
            );
            if missing_prefix {
                assert_eq!(row["availability"], "unavailable");
                assert_eq!(
                    row["unknown_reasons"],
                    serde_json::json!(["missing_prefix:2:3"])
                );
                for name in ["stored_p_q64", "authority", "gross_micro", "shares_q64"] {
                    assert_eq!(row[name], Value::Null, "prefix gap must suppress {name}");
                }
            } else {
                assert_eq!(row["availability"], "available");
                assert_eq!(
                    row["stored_p_q64"],
                    ((1u128 << 64) + index as u128).to_string()
                );
            }
        }
    }
}

// Deliberately narrow schema check: native top-level required/closed objects.
// Scalar, numeric/pattern and oneOf semantics belong to generated SDK controls.
fn closed_openapi_shape(spec: &Value, schema: &Value, value: &Value) -> Result<(), String> {
    let mut schema = schema;
    for _ in 0..8 {
        let Some(reference) = schema.get("$ref").and_then(Value::as_str) else {
            break;
        };
        let local = reference
            .strip_prefix("#/components/schemas/")
            .ok_or("non-local schema")?;
        schema = spec["components"]["schemas"]
            .get(local)
            .ok_or("missing local schema")?;
    }
    if schema.get("$ref").is_some() {
        return Err("schema alias depth".into());
    }
    if schema["additionalProperties"] != false {
        return Err("schema is not closed".into());
    }
    let object = value.as_object().ok_or("not an object")?;
    let properties = schema["properties"]
        .as_object()
        .ok_or("missing properties")?;
    let required = schema["required"].as_array().ok_or("missing required")?;
    for field in required {
        let name = field.as_str().ok_or("non-string required")?;
        if !object.contains_key(name) {
            return Err(format!("missing required {name}"));
        }
    }
    if object.keys().any(|name| !properties.contains_key(name)) {
        return Err("extra property".into());
    }
    Ok(())
}
fn assert_closed_native_shape(spec: &Value, schema: &Value, value: &Value) {
    assert_eq!(closed_openapi_shape(spec, schema, value), Ok(()), "{value}");
    let mut resolved = schema;
    for _ in 0..8 {
        let Some(reference) = resolved.get("$ref").and_then(Value::as_str) else {
            break;
        };
        resolved = &spec["components"]["schemas"]
            [reference.strip_prefix("#/components/schemas/").unwrap()];
    }
    for field in resolved["required"].as_array().unwrap() {
        let mut missing = value.clone();
        missing
            .as_object_mut()
            .unwrap()
            .remove(field.as_str().unwrap());
        assert!(
            closed_openapi_shape(spec, schema, &missing).is_err(),
            "missing {field} accepted"
        );
    }
    let mut extra = value.clone();
    extra
        .as_object_mut()
        .unwrap()
        .insert("unexpected_native_field".into(), Value::Null);
    assert!(closed_openapi_shape(spec, schema, &extra).is_err());
}
#[test]
fn analytics_and_profile_responses_conform_to_openapi() {
    use flashpoint_keeper::{api::LocalApi, store::Store};
    use serde_json::json;
    let spec: Value =
        serde_json::from_slice(include_bytes!("../../../docs/api/openapi.json")).unwrap();
    let (model, market, _) = outcome_wire_model();
    let wallet = [20; 32];
    let wallet_text = bs58::encode(wallet).into_string();
    let dir = cp5_native::scratch_dir();
    let mut store = Store::open(dir.join("social.sqlite")).unwrap();
    store
        .bind_chain([8; 32], market_client::ID.to_bytes())
        .unwrap();
    store.migrate_social().unwrap();
    store.create_social_profile(wallet).unwrap();
    let api = LocalApi::bind_indexer("127.0.0.1:0", &json!({}))
        .unwrap()
        .with_financial_model(model);
    let get = |path: &str, store: &mut Store| {
        let request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        let wire = String::from_utf8(api.response_with_store(request.as_bytes(), store)).unwrap();
        let (head, body) = wire.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("HTTP/1.1 200 "), "{path}: {wire}");
        serde_json::from_str::<Value>(body).unwrap()
    };
    let schema = |route: &str| {
        spec["paths"][route]["get"]["responses"]["200"]["content"]["application/json"]["schema"]
            .clone()
    };
    let profile = get(&format!("/v1/profiles/{wallet_text}"), &mut store);
    assert_closed_native_shape(&spec, &schema("/v1/profiles/{wallet}"), &profile);
    for version in ["v1", "v2"] {
        let market_page = get(
            &format!("/{version}/market-analytics/{market}?view=activity&limit=100"),
            &mut store,
        );
        assert_closed_native_shape(
            &spec,
            &schema(&format!("/{version}/market-analytics/{{market_id}}")),
            &market_page,
        );
        let wallet_page = get(
            &format!("/{version}/wallet-analytics/{wallet_text}?view=summary&period=all-time"),
            &mut store,
        );
        assert_closed_native_shape(
            &spec,
            &schema(&format!("/{version}/wallet-analytics/{{wallet}}")),
            &wallet_page,
        );
        let root = wallet_page["snapshot_id"].as_str().unwrap();
        let card = get(&format!("/v1/share/{wallet_text}?market_id={market}&period=all-time&financial_snapshot={root}"), &mut store);
        let share_schema = schema("/v1/share/{wallet}");
        assert_closed_native_shape(&spec, &share_schema, &card);
        assert_closed_native_shape(
            &spec,
            &spec["components"]["schemas"]["SocialShareMetadata"],
            &card["metadata"],
        );
        assert_eq!(card["metadata"]["financial_snapshot_id"], root);
    }
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}
