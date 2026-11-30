use flashpoint_keeper::{
    events::{
        advance_prefix, encode_revision, ActionV1, ClockV1, ControlKindV1, CorrectionTargetV1,
        EndActionV1, InertKindV1, LocalFinalityWitnessV1, PatchV1, RevisionV1, StatsEvidenceV1,
    },
    reducer::{
        decode_projection, reduce, DesiredSourceV1, HistoryFaultV1, PendingOutcomeV1,
        ReducerConfig, ReliabilityV1,
    },
    store::{digest_bytes, Projection},
    txline::{normalize_txline, SourceContext},
};
use market_client::templates::FullTermsV1;
use serde_json::json;

#[test]
fn public_prefix_uses_existing_store_and_planner_without_model_settlement() {
    use flashpoint_keeper::{
        planner::{
            self, ChainSnapshotV1, CommandActionV1, MarketFactV1, MarketIdentityV1, PlannerPolicy,
        },
        public_replay::{materialize_prefix, Catalog, Manifest, PlaybackSchedule},
        store::{FinalizedFeedback, SourceAnchor, Store},
    };
    let catalog =
        Catalog::from_bytes(include_bytes!("../../../research/fp005/catalog.json")).unwrap();
    let manifest = Manifest::from_bytes(
        include_bytes!("../../../research/fp005/reconstructions/england-argentina-2026.json"),
        catalog.item("england-argentina-2026").unwrap(),
    )
    .unwrap();
    let path = std::env::temp_dir().join(format!(
        "fp005-planner-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&path).unwrap();
    let mut store = Store::open(path.join("run.db")).unwrap();
    store
        .bind_chain([17; 32], market_client::ID.to_bytes())
        .unwrap();
    let fixture = store
        .reserve_demo_run(&manifest.match_id, manifest.archive_digest, 1)
        .unwrap();
    let config = manifest.config(fixture);
    let rows = materialize_prefix(
        &manifest,
        fixture,
        PlaybackSchedule {
            start_ms: 0,
            observed_ms: 55 * 60_000,
        },
        6,
    )
    .unwrap();
    for row in &rows {
        let event = encode_revision(row).unwrap();
        store
            .apply_event(&event, |previous| {
                reduce(previous, &event, &config).map_err(|_| "reducer".to_owned())
            })
            .unwrap();
    }
    assert!(store.eligible_intents().unwrap().is_empty());
    let projection = store.projection(7, fixture).unwrap().unwrap();
    let state = decode_projection(&projection, &config).unwrap();
    assert_eq!(state.markets.len(), 2);
    assert!(state.markets.iter().all(|m| !m.eligible_to_settle));
    let mut facts: Vec<_> = state
        .markets
        .iter()
        .map(|m| MarketFactV1 {
            identity: MarketIdentityV1::from_terms(
                &FullTermsV1::decode(&m.original_terms).unwrap(),
            )
            .unwrap(),
            market: None,
            active_slot: None,
        })
        .collect();
    facts.sort_by_key(|f| f.identity.market_id);
    // A synthetic chain observation exercises the existing planner port only.
    let snapshot = ChainSnapshotV1 {
        version: 1,
        genesis: [17; 32],
        program: market_client::ID.to_bytes(),
        source: 7,
        fixture,
        context_slot: 100,
        facts,
    };
    let bytes = planner::encode_snapshot(&snapshot).unwrap();
    let feedback = FinalizedFeedback {
        genesis: snapshot.genesis,
        program: snapshot.program,
        source_anchor: SourceAnchor {
            cursor: projection.cursor,
            projection_digest: projection.digest,
        },
        context_slot: 100,
        snapshot_digest: digest_bytes(&bytes),
        snapshot: bytes,
    };
    let anchor = encode_revision(rows.last().unwrap()).unwrap();
    let mut planned = Vec::new();
    store
        .apply_chain_feedback(&feedback, |ctx| {
            let effects = planner::plan_feedback(
                ctx,
                &feedback,
                &config,
                &anchor,
                PlannerPolicy {
                    admission_window_slots: 50,
                },
            )
            .map_err(|_| "planner".to_owned())?;
            planned.extend(
                effects
                    .intents
                    .iter()
                    .map(|i| planner::decode_command(&i.command).unwrap().action),
            );
            Ok(effects)
        })
        .unwrap();
    assert_eq!(planned.len(), 2);
    assert!(planned
        .iter()
        .all(|a| matches!(a, CommandActionV1::CreateThenPause { .. })));
    let before = store.eligible_intents().unwrap();
    store
        .apply_chain_feedback(&feedback, |ctx| {
            planner::plan_feedback(
                ctx,
                &feedback,
                &config,
                &anchor,
                PlannerPolicy {
                    admission_window_slots: 50,
                },
            )
            .map_err(|_| "planner".to_owned())
        })
        .unwrap();
    assert_eq!(store.eligible_intents().unwrap(), before);
    drop(store);
    std::fs::remove_dir_all(path).unwrap();
}

struct History {
    config: ReducerConfig,
    projection: Option<Projection>,
    journal: Vec<RevisionV1>,
    seq: u64,
}
impl History {
    fn new() -> Self {
        Self {
            config: ReducerConfig {
                source: 7,
                fixture: 10,
                archive_digest: [3; 32],
                first_seq: 2,
                ttl_ms: 300_000,
            },
            projection: None,
            journal: Vec::new(),
            seq: 1,
        }
    }
    fn event(&mut self, id: u64, action: ActionV1) -> RevisionV1 {
        self.seq += 1;
        RevisionV1 {
            version: 1,
            source: self.config.source,
            fixture: self.config.fixture,
            seq: self.seq,
            action_id: id,
            ts: self.seq * 1000,
            clock: Some(ClockV1 {
                milliseconds: self.seq * 1000,
                running: Some(true),
            }),
            status_id: Some(2),
            confirmed: Some(true),
            scoring_side: None,
            stats: StatsEvidenceV1::Absent,
            action,
            witness: None,
        }
    }
    fn push(&mut self, event: RevisionV1) -> DesiredSourceV1 {
        let revision = encode_revision(&event).unwrap();
        let effects = reduce(self.projection.as_ref(), &revision, &self.config).unwrap();
        assert!(effects.intents.is_empty());
        assert!(effects.quarantine.is_empty());
        self.projection = Some(Projection {
            cursor: revision.key,
            digest: digest_bytes(&effects.projection),
            bytes: effects.projection,
        });
        self.journal.push(event);
        self.state()
    }
    fn state(&self) -> DesiredSourceV1 {
        decode_projection(self.projection.as_ref().unwrap(), &self.config).unwrap()
    }
    fn boot(&mut self) {
        let mut connected = self.event(1, ActionV1::Connected);
        connected.status_id = Some(1);
        connected.clock.as_mut().unwrap().milliseconds = 0;
        self.push(connected);
        let status = self.event(2, ActionV1::Status);
        self.push(status);
    }
    fn goal(&mut self, id: u64, side: u8, confirmed: bool) -> RevisionV1 {
        let mut goal = self.event(id, ActionV1::Goal);
        goal.scoring_side = Some(side);
        goal.confirmed = Some(confirmed);
        goal
    }
    fn witness(&mut self, period: u8, attach: bool) -> RevisionV1 {
        let action = if period == 1 {
            ActionV1::HalfTimeFinalised
        } else {
            ActionV1::GameFinalised
        };
        let mut end = self.event(500 + u64::from(period), action);
        let state = self.state();
        let score = state.corrected_score();
        end.stats = StatsEvidenceV1::Full {
            side1: score[0],
            side2: score[1],
        };
        if attach {
            end.witness = Some(LocalFinalityWitnessV1 {
                version: 1,
                source: self.config.source,
                fixture: self.config.fixture,
                period,
                archive_digest: self.config.archive_digest,
                end_action: if period == 1 {
                    EndActionV1::HalfTimeFinalised
                } else {
                    EndActionV1::GameFinalised
                },
                end_seq: end.seq,
                through_seq: end.seq,
                corrected_score: score,
                prefix_digest: advance_prefix(state.prefix_digest, &end).unwrap(),
            });
        }
        end
    }
}
fn amendment(clock: u64) -> ActionV1 {
    ActionV1::Amend {
        target: CorrectionTargetV1::Goal,
        new: PatchV1 {
            clock: Some(ClockV1 {
                milliseconds: clock,
                running: None,
            }),
            status_id: None,
            scoring_side: None,
        },
        previous: PatchV1 {
            clock: None,
            status_id: None,
            scoring_side: None,
        },
    }
}
fn terms(state: &DesiredSourceV1, predicate: u8) -> FullTermsV1 {
    state
        .markets
        .iter()
        .map(|market| FullTermsV1::decode(&market.original_terms).unwrap())
        .find(|terms| terms.question.predicate == predicate)
        .unwrap()
}

#[test]
fn reject_all_admission_is_red() {
    let mut h = History::new();
    h.boot();
    let goal = h.goal(100, 1, true);
    let state = h.push(goal);
    assert_eq!(
        state.birth_trace,
        vec![
            (10, "next-goal".into(), 0, 1, 100, 4, 1, 0),
            (10, "equalizer".into(), 2, 1, 100, 4, 1, 0)
        ]
    );
    assert_eq!(state.markets.len(), 2);
    assert_eq!(state.counters.candidate, 1);
}
#[test]
fn stale_confirmation_cannot_refresh_trigger_ttl() {
    let mut h = History::new();
    h.boot();
    let goal = h.goal(100, 1, false);
    h.push(goal);
    let mut confirmed = h.goal(100, 1, true);
    confirmed.ts = 304_001;
    let state = h.push(confirmed);
    assert!(state.markets.is_empty());
    assert_eq!(state.counters.stale, 1);
    assert_eq!(state.goals[&100].first_ts, 4000);
}
#[test]
fn ttl_boundary_is_inclusive_and_repeated_candidates_count_duplicates() {
    let mut h = History::new();
    h.boot();
    let goal = h.goal(100, 1, false);
    h.push(goal);
    let mut confirmed = h.goal(100, 1, true);
    confirmed.ts = 304_000;
    h.push(confirmed);
    let mut inert = h.event(20, ActionV1::Inert(InertKindV1::Shot));
    inert.ts = 304_000;
    let state = h.push(inert);
    assert_eq!(state.markets.len(), 2);
    assert_eq!(state.counters.duplicate, 2);
}
#[test]
fn provisional_confirmation_is_one_logical_goal() {
    let mut h = History::new();
    h.boot();
    let first = h.goal(100, 1, false);
    h.push(first);
    let confirmed = h.goal(100, 1, true);
    h.push(confirmed);
    let repeated = h.goal(100, 1, false);
    let state = h.push(repeated);
    assert_eq!(state.goals.len(), 1);
    assert_eq!(state.corrected_score(), [1, 0]);
    assert_eq!(state.goals[&100].first_seq, 4);
    assert_eq!(state.markets.len(), 2);
}
#[test]
fn old_period_amendment_does_not_rewind_current_phase() {
    let mut h = History::new();
    h.boot();
    let goal = h.goal(100, 1, true);
    h.push(goal);
    let mut status = h.event(3, ActionV1::Status);
    status.status_id = Some(4);
    h.push(status);
    let mut amend = h.event(100, amendment(3500));
    amend.status_id = Some(2);
    let state = h.push(amend);
    assert_eq!(state.phase, 2);
}
#[test]
fn crossing_clock_correction_requires_repair() {
    let mut h = History::new();
    h.boot();
    let goal = h.goal(100, 1, true);
    h.push(goal);
    let later = h.goal(101, 2, true);
    h.push(later);
    let amend = h.event(100, amendment(6000));
    let state = h.push(amend);
    assert_eq!(state.fault, Some(HistoryFaultV1::PrefixRepairRequired));
    assert!(state
        .markets
        .iter()
        .all(|market| !market.eligible_to_settle));
}
#[test]
fn amend_and_discard_target_envelope_id() {
    let mut h = History::new();
    h.boot();
    let goal = h.goal(100, 1, true);
    h.push(goal);
    let amend = h.event(100, amendment(3500));
    h.push(amend);
    let discard = h.event(100, ActionV1::Discard);
    h.push(discard);
    let repeat = h.goal(100, 1, true);
    let state = h.push(repeat);
    assert!(!state.goals[&100].valid);
    assert_eq!(state.corrected_score(), [0, 0]);
    let unknown = h.event(999, ActionV1::Discard);
    let state = h.push(unknown);
    assert_eq!(state.fault, Some(HistoryFaultV1::UnreferencedCorrection));
}
#[test]
fn static_game_state_does_not_override_phase() {
    let raw = json!({"FixtureId":10,"Id":1,"Seq":2,"Ts":1,"Action":"status",
        "Type":"Soccer","StatusId":4,"GameState":"scheduled","Stats":{"1":0,"2":0}});
    let revision = normalize_txline(
        &serde_json::to_vec(&raw).unwrap(),
        &SourceContext {
            source: 7,
            fixture: 10,
        },
    )
    .unwrap();
    let mut h = History::new();
    let state = h.push(revision);
    assert_eq!(state.phase, 2);
}
#[test]
fn empty_stats_require_start_witness() {
    let mut h = History::new();
    let connected = h.event(1, ActionV1::Connected);
    h.push(connected);
    let status = h.event(2, ActionV1::Status);
    h.push(status);
    let goal = h.goal(100, 1, true);
    let state = h.push(goal);
    assert!(!state.started);
    assert!(state.markets.is_empty());
    assert_eq!(state.counters.unhealthy, 1);
    let mut zero = History::new();
    let connected = zero.event(1, ActionV1::Connected);
    zero.push(connected);
    let mut status = zero.event(2, ActionV1::Status);
    status.stats = StatsEvidenceV1::Full { side1: 0, side2: 0 };
    zero.push(status);
    let goal = zero.goal(100, 1, true);
    assert_eq!(zero.push(goal).markets.len(), 2);
}
#[test]
fn gap_or_conflicting_revision_pauses() {
    let mut h = History::new();
    h.boot();
    h.seq += 1;
    let goal = h.goal(100, 1, true);
    let mut altered = goal.clone();
    let state = h.push(goal);
    assert_eq!(state.fault, Some(HistoryFaultV1::Sequence));
    assert!(state.markets.is_empty());
    altered.ts += 1;
    assert!(reduce(
        h.projection.as_ref(),
        &encode_revision(&altered).unwrap(),
        &h.config
    )
    .is_err());
    let connected = h.event(1, ActionV1::Connected);
    assert_eq!(h.push(connected).fault, Some(HistoryFaultV1::Sequence));
}
#[test]
fn var_episode_identity_not_count_pairing() {
    let mut h = History::new();
    h.boot();
    let var = h.event(30, ActionV1::Var);
    h.push(var);
    let repeat = h.event(30, ActionV1::Var);
    h.push(repeat);
    let goal = h.goal(100, 1, true);
    h.push(goal);
    let close = h.event(30, ActionV1::VarEnd);
    let state = h.push(close);
    assert_eq!(state.markets.len(), 2);
    let unmatched = h.event(31, ActionV1::VarEnd);
    assert_eq!(
        h.push(unmatched).fault,
        Some(HistoryFaultV1::UnreferencedCorrection)
    );
}
#[test]
fn own_goal_attribution_is_validated_not_inverted() {
    let mut h = History::new();
    h.boot();
    let goal = h.goal(100, 2, true);
    let state = h.push(goal);
    assert_eq!(state.corrected_score(), [0, 1]);
    assert_eq!(terms(&state, 0).question.side, 1);
    let mut amend = h.event(100, amendment(4000));
    if let ActionV1::Amend { new, .. } = &mut amend.action {
        new.scoring_side = Some(1);
    }
    assert_eq!(h.push(amend).fault, Some(HistoryFaultV1::AmbiguousGoal));
}
#[test]
fn changing_deficit_keeps_original_market() {
    let mut h = History::new();
    h.boot();
    let first = h.goal(100, 1, true);
    let before = h.push(first);
    let second = h.goal(101, 1, true);
    let after = h.push(second);
    assert_eq!(terms(&before, 0), terms(&after, 0));
    assert_eq!(after.markets.len(), 2);
    assert!(!matches!(
        after.markets[1].pending,
        PendingOutcomeV1::FalsePremise
    ));
}
#[test]
fn cancelled_birth_with_later_deficit_is_false_premise() {
    let mut h = History::new();
    h.boot();
    let first = h.goal(100, 1, true);
    h.push(first);
    let second = h.goal(101, 1, true);
    h.push(second);
    let discard = h.event(100, ActionV1::Discard);
    let state = h.push(discard);
    assert_eq!(state.corrected_score(), [1, 0]);
    assert_eq!(state.markets[1].pending, PendingOutcomeV1::FalsePremise);
    assert!(!state.markets[1].eligible_to_settle);
}
#[test]
fn historical_amendment_cannot_create_future_goal() {
    let mut h = History::new();
    h.boot();
    let first = h.goal(100, 1, true);
    h.push(first);
    let amend = h.event(100, amendment(3500));
    let state = h.push(amend);
    assert_eq!(state.markets[0].pending, PendingOutcomeV1::Unresolved);
    assert_eq!(state.goals[&100].first_seq, 4);
}
#[test]
fn late_historical_goal_requires_prefix_repair() {
    let mut h = History::new();
    h.boot();
    let first = h.goal(100, 1, true);
    h.push(first);
    let mut late = h.goal(101, 2, true);
    late.clock.as_mut().unwrap().milliseconds = 1000;
    assert_eq!(
        h.push(late).fault,
        Some(HistoryFaultV1::PrefixRepairRequired)
    );
}
#[test]
fn corrected_resolving_goal_does_not_pay_early() {
    let mut h = History::new();
    h.boot();
    let first = h.goal(100, 1, true);
    h.push(first);
    let second = h.goal(101, 2, true);
    let state = h.push(second);
    assert!(matches!(
        state.markets[1].pending,
        PendingOutcomeV1::Winner { index: 0, .. }
    ));
    assert!(state
        .markets
        .iter()
        .all(|market| !market.eligible_to_settle));
    let discard = h.event(101, ActionV1::Discard);
    let state = h.push(discard);
    assert_eq!(state.markets[1].pending, PendingOutcomeV1::Unresolved);
    let end = h.witness(1, true);
    let state = h.push(end);
    assert!(state.markets.iter().all(|market| market.eligible_to_settle));
}
#[test]
fn period_and_source_namespaces_are_distinct() {
    let mut h = History::new();
    h.boot();
    let first = h.goal(100, 1, true);
    h.push(first);
    let mut status = h.event(3, ActionV1::Status);
    status.status_id = Some(4);
    h.push(status);
    let mut second = h.goal(101, 2, true);
    second.status_id = Some(4);
    let state = h.push(second);
    assert_eq!(state.markets.len(), 3); // tied full-match score gives only next-goal.
    assert_ne!(state.markets[0].question_key, state.markets[2].question_key);
    let mut foreign = h.config.clone();
    foreign.source = 1;
    assert!(decode_projection(h.projection.as_ref().unwrap(), &foreign).is_err());
}
#[test]
fn foreign_or_incomplete_witness_cannot_resolve() {
    let mut h = History::new();
    h.boot();
    let first = h.goal(100, 1, true);
    h.push(first);
    let mut end = h.witness(1, true);
    end.witness.as_mut().unwrap().archive_digest = [9; 32];
    assert!(h
        .push(end)
        .markets
        .iter()
        .all(|market| !market.eligible_to_settle));
    let mut missing = History::new();
    missing.boot();
    let goal = missing.goal(100, 1, true);
    missing.push(goal);
    let end = missing.witness(1, false);
    let state = missing.push(end);
    assert!(matches!(
        state.markets[0].pending,
        PendingOutcomeV1::PendingEnd { index: 2, .. }
    ));
    let repeated = missing.witness(1, true);
    assert!(missing
        .push(repeated)
        .markets
        .iter()
        .all(|market| !market.eligible_to_settle));
}
#[test]
fn future_labels_do_not_change_admission() {
    let raw = json!({"FixtureId":10,"Id":100,"Seq":4,"Ts":4000,"Action":"goal",
        "Type":"Soccer","StatusId":2,"Confirmed":true,"Participant":1,
        "Clock":{"Seconds":4},"Stats":{"1":1,"2":0}});
    let mut future = raw.clone();
    future["expected_outcome"] = json!("YES");
    future["score_after"] = json!([999, 999]);
    future["Player"] = json!({"OwnGoal":true});
    let ctx = SourceContext {
        source: 7,
        fixture: 10,
    };
    let first = normalize_txline(&serde_json::to_vec(&raw).unwrap(), &ctx).unwrap();
    let second = normalize_txline(&serde_json::to_vec(&future).unwrap(), &ctx).unwrap();
    assert_eq!(first, second);
    let mut h = History::new();
    h.boot();
    let state = h.push(first);
    assert_eq!(state.birth_trace.len(), 2);
}
#[test]
fn restart_rebuild_preserves_birth_fence() {
    let mut h = History::new();
    h.boot();
    let first = h.goal(100, 1, true);
    h.push(first);
    let saved = h.projection.clone();
    let amend = h.event(100, amendment(3500));
    let normalized = encode_revision(&amend).unwrap();
    let before = terms(&h.state(), 0);
    assert_eq!(
        reduce(saved.as_ref(), &normalized, &h.config).unwrap(),
        reduce(h.projection.as_ref(), &normalized, &h.config).unwrap()
    );
    let state = h.push(amend);
    assert_eq!(terms(&state, 0), before);
    let mut rebuilt = History::new();
    for event in h.journal.clone() {
        rebuilt.push(event);
    }
    assert_eq!(rebuilt.projection, h.projection);
    let mut corrupt = h.projection.clone().unwrap();
    corrupt.bytes.push(b' ');
    corrupt.digest = digest_bytes(&corrupt.bytes);
    assert!(decode_projection(&corrupt, &h.config).is_err());
}
#[test]
fn stats_conflict_needs_complete_consistent_repair() {
    let mut h = History::new();
    h.boot();
    let mut goal = h.goal(100, 1, true);
    goal.stats = StatsEvidenceV1::Full { side1: 2, side2: 0 };
    h.push(goal);
    let absent = h.event(20, ActionV1::Inert(InertKindV1::Shot));
    h.push(absent);
    let mut partial = h.event(21, ActionV1::Inert(InertKindV1::Shot));
    partial.stats = StatsEvidenceV1::Partial {
        side1: Some(1),
        side2: None,
    };
    assert!(h.push(partial).stats_conflict);
    let mut complete = h.event(22, ActionV1::Inert(InertKindV1::Shot));
    complete.stats = StatsEvidenceV1::Full { side1: 1, side2: 0 };
    assert_eq!(h.push(complete).markets.len(), 2);
}
#[test]
fn suspend_unknown_cannot_be_healed_by_active_coherent_status() {
    let mut h = History::new();
    h.boot();
    let suspend = h.event(20, ActionV1::Suspend { reliable: None });
    h.push(suspend);
    let connected = h.event(1, ActionV1::Connected);
    assert_eq!(h.push(connected).reliability, ReliabilityV1::Unknown);
    let mut status = h.event(2, ActionV1::Status);
    status.stats = StatsEvidenceV1::Full { side1: 0, side2: 0 };
    assert!(!h.push(status).healthy());
}
#[test]
fn score_adjustment_cannot_invent_anonymous_goal() {
    let mut h = History::new();
    h.boot();
    let mut adjust = h.event(20, ActionV1::Control(ControlKindV1::ScoreAdjustment));
    adjust.stats = StatsEvidenceV1::Full { side1: 1, side2: 0 };
    let state = h.push(adjust);
    assert_eq!(state.corrected_score(), [0, 0]);
    assert!(state.stats_conflict);
    assert!(state.markets.is_empty());
}

#[test]
fn second_half_goal_preserves_first_end_basis_and_old_period_correction_revokes_it() {
    let mut h = History::new();
    h.boot();
    let goal = h.goal(100, 1, true);
    h.push(goal);
    let end = h.witness(1, true);
    h.push(end);
    let end_basis = h.state().ends[&1].clone();
    let mut status = h.event(3, ActionV1::Status);
    status.status_id = Some(4);
    h.push(status);
    let mut goal = h.goal(101, 2, true);
    goal.status_id = Some(4);
    let state = h.push(goal);
    assert_eq!(state.ends[&1], end_basis);
    assert!(state.markets[0].eligible_to_settle);
    let discard = h.event(100, ActionV1::Discard);
    let state = h.push(discard);
    assert!(!state.ends[&1].validated);
    assert!(state.ends[&1].invalidated_by_correction);
    assert!(!state.markets[0].eligible_to_settle);
}

#[test]
fn provisional_goal_and_foreign_witness_never_settle() {
    let mut h = History::new();
    h.boot();
    let goal = h.goal(100, 1, true);
    h.push(goal);
    let pending = h.goal(101, 2, false);
    h.push(pending);
    let end = h.witness(1, true);
    let state = h.push(end);
    assert!(!state.ends[&1].validated);
    assert!(state
        .markets
        .iter()
        .all(|market| !market.eligible_to_settle));
    let mut other = History::new();
    other.boot();
    let goal = other.goal(100, 1, true);
    other.push(goal);
    let mut end = other.witness(1, true);
    end.witness.as_mut().unwrap().source = 1;
    assert!(encode_revision(&end).is_err());
}

#[test]
fn unreferenced_closed_inert_amendment_does_not_change_money_history() {
    let mut h = History::new();
    h.boot();
    let g = h.goal(100, 1, true);
    h.push(g);
    let before = h.state();
    let action = ActionV1::Amend {
        target: CorrectionTargetV1::Inert(InertKindV1::Substitution),
        new: PatchV1 {
            clock: Some(ClockV1 {
                milliseconds: 100,
                running: None,
            }),
            status_id: None,
            scoring_side: None,
        },
        previous: PatchV1 {
            clock: Some(ClockV1 {
                milliseconds: 200,
                running: None,
            }),
            status_id: None,
            scoring_side: None,
        },
    };
    let mut inert_amendment = h.event(999, action);
    inert_amendment.clock = Some(ClockV1 {
        milliseconds: 1,
        running: None,
    });
    inert_amendment.status_id = Some(4);
    let after = h.push(inert_amendment);
    assert!(after.healthy());
    assert_eq!(after.fault, None);
    assert_eq!(after.phase, before.phase);
    assert_eq!(after.current_clock, before.current_clock);
    assert_eq!(after.goals, before.goals);
    assert_eq!(after.ends, before.ends);
    assert_eq!(after.birth_trace, before.birth_trace);
    assert_eq!(after.markets, before.markets);
    assert!(!after.actions.contains_key(&999));
    let unsafe_amend = h.event(999, amendment(300));
    assert_eq!(
        h.push(unsafe_amend).fault,
        Some(HistoryFaultV1::UnreferencedCorrection)
    );
}

#[test]
fn closed_inert_type_change_cannot_alias_goal_or_var() {
    let mut h = History::new();
    h.boot();
    let goal = h.goal(100, 1, true);
    h.push(goal);
    let throw_in = h.event(700, ActionV1::Inert(InertKindV1::ThrowIn));
    h.push(throw_in);
    let before = h.state();
    let mut comment = h.event(700, ActionV1::Inert(InertKindV1::Comment));
    comment.clock.as_mut().unwrap().milliseconds = before.current_clock.unwrap();
    let after = h.push(comment);
    assert!(after.healthy());
    assert_eq!(after.goals, before.goals);
    assert_eq!(after.markets, before.markets);
    assert_eq!(after.birth_trace, before.birth_trace);
    assert_eq!(after.ends, before.ends);
    let money_alias = h.goal(700, 2, true);
    assert_eq!(
        h.push(money_alias).fault,
        Some(HistoryFaultV1::ActionIdentity)
    );
    let mut v = History::new();
    v.boot();
    let var = v.event(800, ActionV1::Var);
    v.push(var);
    let inert_alias = v.event(800, ActionV1::Inert(InertKindV1::Comment));
    assert_eq!(
        v.push(inert_alias).fault,
        Some(HistoryFaultV1::ActionIdentity)
    );
}

#[test]
fn explicit_reliability_is_the_only_healing_and_does_not_invent_start() {
    for (reliable, expected) in [
        (Some(false), ReliabilityV1::Unreliable),
        (None, ReliabilityV1::Unknown),
        (Some(true), ReliabilityV1::Reliable),
    ] {
        let mut h = History::new();
        let mut pre = h.event(10, ActionV1::Suspend { reliable });
        pre.status_id = Some(1);
        pre.clock.as_mut().unwrap().milliseconds = 0;
        assert!(!h.push(pre).healthy());
        h.boot();
        assert_eq!(h.state().reliability, expected);
        assert_eq!(h.state().healthy(), reliable == Some(true));
        let mut status = h.event(12, ActionV1::Status);
        status.stats = StatsEvidenceV1::Full { side1: 0, side2: 0 };
        assert_eq!(h.push(status).reliability, expected);
        let resume = h.event(
            13,
            ActionV1::Suspend {
                reliable: Some(true),
            },
        );
        assert!(h.push(resume).healthy());
    }
    let mut h = History::new();
    let connected = h.event(1, ActionV1::Connected);
    h.push(connected);
    let mut resume = h.event(
        2,
        ActionV1::Suspend {
            reliable: Some(true),
        },
    );
    resume.stats = StatsEvidenceV1::Full { side1: 0, side2: 0 };
    let state = h.push(resume);
    assert!(!state.started);
    assert!(!state.healthy());
}

#[test]
fn reliable_true_preserves_var_stats_and_history_obstacles() {
    for obstacle in 0..3 {
        let mut h = History::new();
        h.boot();
        let off = h.event(
            10,
            ActionV1::Suspend {
                reliable: Some(false),
            },
        );
        h.push(off);
        let mut bad = h.event(
            11,
            if obstacle == 0 {
                ActionV1::Var
            } else {
                ActionV1::Inert(InertKindV1::Shot)
            },
        );
        if obstacle == 1 {
            bad.stats = StatsEvidenceV1::Full { side1: 1, side2: 0 };
        }
        if obstacle == 2 {
            h.seq += 1;
            bad.seq += 1;
        }
        h.push(bad);
        let mut on = h.event(
            12,
            ActionV1::Suspend {
                reliable: Some(true),
            },
        );
        on.stats = StatsEvidenceV1::Partial {
            side1: Some(0),
            side2: None,
        };
        let state = h.push(on);
        assert_eq!(state.reliability, ReliabilityV1::Reliable);
        assert!(!state.healthy());
        assert_eq!(state.stats_conflict, obstacle == 1);
        assert_eq!(state.fault.is_some(), obstacle == 2);
        assert_eq!(state.vars.values().any(|active| *active), obstacle == 0);
    }
}

#[test]
fn unknown_end_witness_never_settles_and_duplicate_rebuild_preserves_prefix() {
    let mut h = History::new();
    h.boot();
    let goal = h.goal(100, 1, true);
    h.push(goal);
    let birth = terms(&h.state(), 0);
    let suspend = h.event(20, ActionV1::Suspend { reliable: None });
    h.push(suspend.clone());
    let before = h.projection.clone();
    let duplicate = encode_revision(&suspend).unwrap();
    let effects = reduce(before.as_ref(), &duplicate, &h.config).unwrap();
    assert_eq!(effects.projection, before.unwrap().bytes);
    let end = h.witness(1, true);
    let state = h.push(end);
    assert_eq!(state.reliability, ReliabilityV1::Unknown);
    assert!(state
        .markets
        .iter()
        .all(|market| !market.eligible_to_settle));
    assert_eq!(terms(&state, 0), birth);
    let mut rebuilt = History::new();
    for event in h.journal.clone() {
        rebuilt.push(event);
    }
    assert_eq!(rebuilt.projection, h.projection);

    let path = std::env::temp_dir().join(format!("fp002-reliability-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    {
        let mut store = flashpoint_keeper::store::Store::open(path.join("state.sqlite")).unwrap();
        for event in &h.journal {
            let normalized = encode_revision(event).unwrap();
            assert!(store
                .apply_event(&normalized, |previous| reduce(
                    previous,
                    &normalized,
                    &h.config
                )
                .map_err(|e| e.to_string()))
                .unwrap());
        }
        assert!(!store
            .apply_event(&duplicate, |_| panic!("duplicate must not reduce"))
            .unwrap());
        let original = store.projection(7, 10).unwrap().unwrap();
        assert_eq!(original, h.projection.unwrap());
        store
            .rebuild_projection(7, 10, |previous, event| {
                reduce(previous, event, &h.config).map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(store.projection(7, 10).unwrap().unwrap(), original);
        assert_eq!(store.revisions(7, 10).unwrap().len(), h.journal.len());
    }
    std::fs::remove_dir_all(path).unwrap();
}
