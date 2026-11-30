//! Synthetic causal histories reach actual SBF token endpoints; no provider data.
#[path = "common/keeper_fixture.rs"]
mod keeper_fixture;
use flashpoint_market::state;
use keeper_fixture::KeeperFixture;

#[path = "common/corpus_acceptance.rs"]
mod corpus_acceptance;

#[test]
fn equalizer_yes_claims_real_tokens() {
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_all_outcomes_once();
    f.goal(101, 2);
    f.end_period(true);
    let markets = f.markets_for_predicate(0);
    assert_eq!(markets.len(), 1);
    assert_eq!(f.market(markets[0]).status, state::status::RESOLVED);
    assert!(f.market(markets[0]).s_winner > 0);
    assert_eq!(f.market(markets[0]).winning_outcome, 0);
    f.settle_and_assert();
    assert!(f.counters.paid_winnings > 0);
}

#[test]
fn equalizer_no_requires_period_witness() {
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_all_outcomes_once();
    f.end_period(false);
    assert!(f
        .markets_for_predicate(0)
        .iter()
        .all(|id| f.market(*id).status == state::status::PAUSED));
    assert_eq!(f.counters.paid_winnings, 0);
    // An observed end without witness cannot be healed retroactively.
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_all_outcomes_once();
    f.end_period(true);
    let id = f.markets_for_predicate(0)[0];
    assert_eq!(f.market(id).status, state::status::RESOLVED);
    assert_eq!(f.market(id).winning_outcome, 1);
    f.settle_and_assert();
    assert!(f.counters.paid_winnings > 0);
}

#[test]
fn false_premise_void_returns_gross_and_cancels_referral() {
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_equalizer_outcomes_once();
    f.discard(100);
    f.end_period(true);
    assert!(f
        .markets()
        .iter()
        .all(|id| f.market(*id).status == state::status::VOID));
    for id in f.markets_for_predicate(0) {
        assert_eq!(f.market(id).void_reason, state::void_reason::FALSE_PREMISE);
        assert!(f.market(id).total_gross > 0);
    }
    f.settle_and_assert();
    assert!(f.counters.paid_refunds > 0);
    assert_eq!(f.counters.paid_winnings, 0);
    f.assert_referral_cancelled();
}

#[test]
fn changed_deficit_keeps_one_sbf_pool() {
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_all_outcomes_once();
    let id = f.markets_for_predicate(0)[0];
    let terms = f.original_terms(id);
    let gross = f.market(id).total_gross;
    assert!(gross > 0);
    f.goal(101, 1);
    assert_eq!(f.markets_for_predicate(0), vec![id]);
    assert_eq!(f.original_terms(id), terms);
    assert_eq!(f.market(id).total_gross, gross);
    f.end_period(true);
    assert_eq!(f.market(id).status, state::status::RESOLVED);
    f.settle_and_assert();
    assert!(f.market(id).paid_winnings > 0);
}

#[test]
fn cancelled_resolving_goal_cannot_settle_early() {
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_all_outcomes_once();
    f.var();
    f.goal(101, 2);
    f.discard(101);
    f.var_end();
    let id = f.markets_for_predicate(0)[0];
    assert_ne!(f.market(id).status, state::status::RESOLVED);
    assert_eq!(f.market(id).paid_winnings, 0);
    f.end_period(true);
    assert_eq!(f.market(id).status, state::status::RESOLVED);
    assert_eq!(f.market(id).winning_outcome, 1);
    f.settle_and_assert();
}

#[test]
fn next_goal_a_b_none_endpoints() {
    for side in [None, Some(1), Some(2)] {
        let mut f = KeeperFixture::synthetic();
        f.boot();
        f.goal(100, 1);
        f.fund_all_outcomes_once();
        let id = f.markets_for_predicate(1)[0];
        if let Some(side) = side {
            f.goal(101, side);
        }
        f.end_period(true);
        assert_eq!(f.market(id).status, state::status::RESOLVED);
        assert!(f.market(id).s_winner > 0);
        assert_eq!(f.market(id).winning_outcome, side.map_or(2, |s| s - 1));
        f.settle_and_assert();
        assert!(f.counters.paid_winnings > 0);
    }
}

#[test]
fn zero_winning_shares_auto_void() {
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_only_outcome(1);
    f.goal(101, 2);
    f.end_period(true);
    let id = f.markets_for_predicate(0)[0];
    assert_eq!(f.market(id).status, state::status::VOID);
    assert_eq!(
        f.market(id).void_reason,
        state::void_reason::WINNER_NO_SHARES
    );
    f.settle_and_assert();
    assert!(f.counters.paid_refunds > 0);
}

#[test]
fn stale_epoch_and_deadline_are_rejected() {
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_all_outcomes_once();
    f.assert_stale_epoch_and_deadline_rejected();
}

#[test]
fn repeat_claim_and_refund_are_rejected() {
    for refund in [false, true] {
        let mut f = KeeperFixture::synthetic();
        f.boot();
        f.goal(100, 1);
        f.fund_all_outcomes_once();
        if refund {
            f.discard(100);
        } else {
            f.goal(101, 2);
        }
        f.end_period(true);
        f.settle_and_assert();
        assert!(f.counters.repeat_rejections > 0);
    }
}

#[test]
fn unknown_reliability_remains_paused_without_forced_no() {
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_all_outcomes_once();
    f.suspend_reliability(None);
    f.end_period(true);
    f.settle_and_assert();
    assert!(!f.markets().is_empty());
    for id in f.markets() {
        let market = f.market(id);
        assert_eq!(market.status, state::status::PAUSED);
        assert_eq!(
            (
                market.paid_winnings,
                market.paid_cashback,
                market.paid_refunds
            ),
            (0, 0, 0)
        );
    }
    assert_eq!(f.counters.paid_winnings + f.counters.paid_refunds, 0);
}

#[test]
fn uncreated_desired_market_is_not_assumed_buyable() {
    use flashpoint_keeper::{
        events::{self, ActionV1, ClockV1, RevisionV1, StatsEvidenceV1},
        reducer,
    };
    let mut f = KeeperFixture::synthetic();
    f.boot();
    let event = events::encode_revision(&RevisionV1 {
        version: 1,
        source: f.config.source,
        fixture: f.config.fixture,
        seq: 4,
        action_id: 100,
        ts: 4000,
        clock: Some(ClockV1 {
            milliseconds: 4000,
            running: Some(true),
        }),
        status_id: Some(2),
        confirmed: Some(true),
        scoring_side: Some(1),
        stats: StatsEvidenceV1::Absent,
        action: ActionV1::Goal,
        witness: None,
    })
    .unwrap();
    let config = f.config.clone();
    f.store
        .apply_event(&event, |previous| {
            reducer::reduce(previous, &event, &config)
                .map_err(|_| "synthetic reducer refused".to_owned())
        })
        .unwrap();
    assert!(!f.markets().is_empty());
    f.fund_all_outcomes_once();
    assert_eq!(f.counters.buys, 0);
    f.fund_all_outcomes_once();
    assert!(f.counters.buys > 0);
}

#[test]
fn nonmoney_prefix_commits_without_repeating_chain_feedback() {
    use flashpoint_keeper::{
        events::{self, ActionV1, ClockV1, RevisionV1, StatsEvidenceV1},
        planner,
    };
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_all_outcomes_once();
    let old = f.source();
    let id = f.markets_for_predicate(0)[0];
    let gross = f.market(id).total_gross;
    let snapshots = f.snapshots.len();
    let seq = old.cursor + 1;
    let event = events::encode_revision(&RevisionV1 {
        version: 1,
        source: f.config.source,
        fixture: f.config.fixture,
        seq,
        action_id: 1_000_000 + seq,
        ts: seq * 1000,
        clock: Some(ClockV1 {
            milliseconds: seq * 1000,
            running: Some(true),
        }),
        status_id: Some(2),
        confirmed: Some(true),
        scoring_side: None,
        stats: StatsEvidenceV1::Absent,
        action: ActionV1::Status,
        witness: None,
    })
    .unwrap();
    f.ingest(event);
    assert_eq!(f.source().cursor, seq);
    assert_ne!(f.source().prefix_digest, old.prefix_digest);
    assert_eq!(
        f.snapshots.len(),
        snapshots,
        "unchanged source repeated chain feedback"
    );
    f.drive_until_quiescent();
    assert_eq!(f.market(id).total_gross, gross);
    let projection = f
        .store
        .projection(f.config.source, f.config.fixture)
        .unwrap()
        .unwrap();
    let overlay = f
        .store
        .runtime_overlay(f.config.source, f.config.fixture)
        .unwrap()
        .unwrap();
    assert!(overlay.is_anchored_to(&projection));
    assert!(planner::decode_snapshot(&overlay.basis.snapshot).is_ok());
}

#[test]
fn repeated_funding_and_settlement_do_not_repeat_chain_feedback() {
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_all_outcomes_once();
    let before = f.snapshots.len();
    f.fund_all_outcomes_once();
    assert_eq!(
        f.snapshots.len(),
        before,
        "already funded repeated chain feedback"
    );
    f.settle_and_assert();
    assert_eq!(
        f.snapshots.len(),
        before,
        "nonterminal repeated chain feedback"
    );
    f.end_period(true);
    f.settle_and_assert();
    let before = f.snapshots.len();
    f.settle_and_assert();
    assert_eq!(
        f.snapshots.len(),
        before,
        "already settled repeated chain feedback"
    );
}

#[test]
fn late_paid_correction_is_an_incident_even_when_no_actions_remain() {
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_all_outcomes_once();
    f.goal(101, 2);
    f.end_period(true);
    f.settle_and_assert();
    let paid = f.counters.paid_winnings;
    assert!(paid > 0);
    f.discard(101);
    assert_eq!(f.counters.paid_winnings, paid);
    assert!(
        f.terminal_incident_seen(),
        "paid contradiction was not exposed"
    );
}

#[test]
fn api_http_uses_actual_sbf_terminal_snapshot_as_historical_cache() {
    use flashpoint_keeper::api::{CacheContext, LocalApi, ProjectionCache};
    use std::{
        io::{Read, Write},
        net::TcpStream,
        thread,
    };
    let mut f = KeeperFixture::synthetic();
    f.boot();
    f.goal(100, 1);
    f.fund_all_outcomes_once();
    f.goal(101, 2);
    f.end_period(true);
    f.settle_and_assert();
    let snapshot = f.snapshot();
    let cache = ProjectionCache::new(
        &f.source(),
        Some(&snapshot),
        CacheContext {
            genesis: snapshot.genesis,
            program: snapshot.program,
            slot_floor: snapshot.context_slot,
            source_age_ms: None,
            stale: true,
        },
    )
    .unwrap();
    let api = LocalApi::bind("127.0.0.1:0", cache).unwrap();
    let address = api.local_addr().unwrap();
    let server = thread::spawn(move || api.serve_one().unwrap());
    let mut client = TcpStream::connect(address).unwrap();
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(4)))
        .unwrap();
    client
        .write_all(b"GET /markets HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut response = Vec::new();
    client.read_to_end(&mut response).unwrap();
    server.join().unwrap();
    assert!(response.starts_with(b"HTTP/1.1 200 OK\r\n"));
    let end = response
        .windows(4)
        .position(|part| part == b"\r\n\r\n")
        .unwrap()
        + 4;
    let value: serde_json::Value = serde_json::from_slice(&response[end..]).unwrap();
    assert_eq!(value["chain_status"], "finalized_cache");
    assert_eq!(value["freshness"], "stale");
    assert_eq!(value["finalized_current"], false);
    for row in value["markets"].as_array().unwrap() {
        assert_eq!(row["observed"]["status"], "resolved");
        assert!(
            row["observed"]["paid_winnings_micro_usdc"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
                > 0
        );
        assert!(row["price_q64"].is_null());
    }
}

#[path = "common/public_corpus.rs"]
mod public_corpus;

#[test]
#[ignore = "root-only operator-authorized pinned private corpus; mandatory CP7 gate invokes explicitly"]
fn native_eight_and_public_fifty_one_causal_sbf_replay() {
    corpus_acceptance::run_authorized_corpora();
}
