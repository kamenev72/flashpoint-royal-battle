//! Pure desired source state. This module never predicts or records chain effects.

use crate::{
    events::{
        advance_prefix, decode_normalized, prefix_seed, ActionV1, ControlKindV1,
        CorrectionTargetV1, EndActionV1, InertKindV1, LocalFinalityWitnessV1, RevisionV1,
        StatsEvidenceV1,
    },
    store::{digest_bytes, ApplyEffects, NormalizedRevision, Projection},
};
use market_client::templates::{FullTermsV1, QuestionSpecV1};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

pub const PROJECTION_VERSION: u16 = 1;
pub type Result<T> = std::result::Result<T, ReducerError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReducerError {
    Codec,
    Config,
    Projection,
    ForeignRevision,
    RevisionConflict,
    Overflow,
    Terms,
}
impl fmt::Display for ReducerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "causal reducer refused: {self:?}")
    }
}
impl std::error::Error for ReducerError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReducerConfig {
    pub source: u8,
    pub fixture: u64,
    pub archive_digest: [u8; 32],
    pub first_seq: u64,
    pub ttl_ms: u64,
}
impl ReducerConfig {
    fn validate(&self) -> Result<()> {
        if !matches!(self.source, 1 | 2 | 7) || self.first_seq == 0 || self.ttl_ms != 300_000 {
            return Err(ReducerError::Config);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryFaultV1 {
    Sequence,
    UnreferencedCorrection,
    AmbiguousGoal,
    Unsupported,
    PrefixRepairRequired,
    InvalidWitness,
    ActionIdentity,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogicalGoalV1 {
    pub first_seq: u64,
    pub first_ts: u64,
    pub first_clock: u64,
    pub corrected_clock: u64,
    pub period: u8,
    pub side: u8,
    pub confirmed: bool,
    pub valid: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum KnownActionV1 {
    Goal,
    Var,
    Inert(InertKindV1),
    Other,
}

/// A pending source answer is not a paid or observed chain terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PendingOutcomeV1 {
    Unresolved,
    Winner {
        index: u8,
        reference_seq: u64,
    },
    FalsePremise,
    /// End observed, but this answer still needs the original valid witness.
    PendingEnd {
        index: u8,
        reference_seq: u64,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesiredMarketV1 {
    pub original_terms: Vec<u8>,
    pub question_key: [u8; 32],
    pub market_id: [u8; 32],
    pub pending: PendingOutcomeV1,
    pub eligible_to_settle: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndSignalV1 {
    pub end_action: EndActionV1,
    pub first_seq: u64,
    pub prefix_digest: [u8; 32],
    pub corrected_score: [u32; 2],
    pub witness: Option<LocalFinalityWitnessV1>,
    pub validated: bool,
    pub invalidated_by_correction: bool,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdmissionCountersV1 {
    pub candidate: u64,
    pub stale: u64,
    pub unhealthy: u64,
    pub duplicate: u64,
}
pub type BirthTraceV1 = (u64, String, u8, u8, u64, u64, u32, u32);

/// Reliability is independent of phase, transport, VAR and score coherence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReliabilityV1 {
    Reliable,
    Unreliable,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesiredSourceV1 {
    pub version: u16,
    pub config: ReducerConfig,
    pub cursor: u64,
    pub last_revision_digest: [u8; 32],
    pub prefix_digest: [u8; 32],
    pub phase: u8,
    pub current_clock: Option<u64>,
    pub prestart: bool,
    pub zero_baseline: bool,
    pub started: bool,
    pub connected: bool,
    pub reliability: ReliabilityV1,
    pub fault: Option<HistoryFaultV1>,
    pub stats_conflict: bool,
    pub last_full_stats: Option<[u32; 2]>,
    pub goals: BTreeMap<u64, LogicalGoalV1>,
    pub actions: BTreeMap<u64, KnownActionV1>,
    /// A false entry retains the closed episode identity; redelivery cannot reopen it.
    pub vars: BTreeMap<u64, bool>,
    pub ends: BTreeMap<u8, EndSignalV1>,
    pub markets: Vec<DesiredMarketV1>,
    pub birth_trace: Vec<BirthTraceV1>,
    pub counters: AdmissionCountersV1,
}
impl DesiredSourceV1 {
    fn initial(config: &ReducerConfig) -> Result<Self> {
        Ok(Self {
            version: PROJECTION_VERSION,
            config: config.clone(),
            cursor: config.first_seq - 1,
            last_revision_digest: [0; 32],
            prefix_digest: prefix_seed(config.source, config.fixture, config.archive_digest)
                .map_err(|_| ReducerError::Config)?,
            phase: 0,
            current_clock: None,
            prestart: false,
            zero_baseline: false,
            started: false,
            connected: false,
            reliability: ReliabilityV1::Reliable,
            fault: None,
            stats_conflict: false,
            last_full_stats: None,
            goals: BTreeMap::new(),
            actions: BTreeMap::new(),
            vars: BTreeMap::new(),
            ends: BTreeMap::new(),
            markets: Vec::new(),
            birth_trace: Vec::new(),
            counters: AdmissionCountersV1::default(),
        })
    }
    pub fn corrected_score(&self) -> [u32; 2] {
        let mut score = [0, 0];
        for goal in self
            .goals
            .values()
            .filter(|goal| goal.valid && goal.confirmed)
        {
            // At most u32::MAX goals are admitted by the checked reducer/decoder.
            score[usize::from(goal.side - 1)] += 1;
        }
        score
    }
    pub fn healthy(&self) -> bool {
        self.fault.is_none()
            && self.started
            && self.connected
            && self.reliability == ReliabilityV1::Reliable
            && !self.stats_conflict
            && !self.vars.values().any(|active| *active)
    }
    fn unresolved_scoring(&self) -> bool {
        self.goals
            .values()
            .any(|goal| goal.valid && !goal.confirmed)
    }
    fn latch(&mut self, fault: HistoryFaultV1) {
        self.fault.get_or_insert(fault);
    }
    fn invalidate_end(&mut self, period: u8) {
        for (end_period, end) in &mut self.ends {
            if period <= *end_period {
                end.validated = false;
                end.invalidated_by_correction = true;
            }
        }
    }
}
fn period(status: Option<u8>) -> u8 {
    match status {
        Some(2) => 1,
        Some(4) => 2,
        _ => 0,
    }
}
fn increment(value: &mut u64) -> Result<()> {
    *value = value.checked_add(1).ok_or(ReducerError::Overflow)?;
    Ok(())
}
fn ordered_goals(state: &DesiredSourceV1) -> Vec<(u64, LogicalGoalV1)> {
    let mut goals: Vec<_> = state
        .goals
        .iter()
        .filter(|(_, goal)| goal.valid && goal.confirmed)
        .map(|(id, goal)| (*id, goal.clone()))
        .collect();
    goals.sort_by_key(|(id, goal)| (goal.first_seq, *id));
    goals
}

fn validate_state(state: &DesiredSourceV1) -> Result<()> {
    state.config.validate()?;
    if state.version != PROJECTION_VERSION
        || state.phase > 2
        || state.cursor < state.config.first_seq
        || state.goals.len() > u32::MAX as usize
        || state.markets.len() != state.birth_trace.len()
    {
        return Err(ReducerError::Projection);
    }
    for (id, goal) in &state.goals {
        if !matches!(goal.side, 1 | 2)
            || !matches!(goal.period, 1 | 2)
            || goal.first_seq < state.config.first_seq
            || goal.first_seq > state.cursor
            || state.actions.get(id) != Some(&KnownActionV1::Goal)
        {
            return Err(ReducerError::Projection);
        }
    }
    if state
        .vars
        .keys()
        .any(|id| state.actions.get(id) != Some(&KnownActionV1::Var))
    {
        return Err(ReducerError::Projection);
    }
    let mut questions = BTreeSet::new();
    for (market, trace) in state.markets.iter().zip(&state.birth_trace) {
        let terms = FullTermsV1::decode(&market.original_terms).map_err(|_| ReducerError::Terms)?;
        if terms
            .canonical_bytes()
            .map_err(|_| ReducerError::Terms)?
            .as_slice()
            != market.original_terms
            || terms.source_id != state.config.source
            || terms.fixture_id != state.config.fixture
            || terms.opening_seq > state.cursor
            || terms.opening_seq < state.config.first_seq
            || terms.question_key().map_err(|_| ReducerError::Terms)? != market.question_key
            || terms.market_id().map_err(|_| ReducerError::Terms)? != market.market_id
            || !questions.insert(market.question_key)
            || *trace
                != (
                    terms.fixture_id,
                    if terms.question.predicate == 1 {
                        "next-goal".into()
                    } else {
                        "equalizer".into()
                    },
                    terms.question.side,
                    terms.question.period,
                    terms.original_action_id,
                    terms.opening_seq,
                    terms.observed_birth_score[0],
                    terms.observed_birth_score[1],
                )
        {
            return Err(ReducerError::Projection);
        }
        let index = match market.pending {
            PendingOutcomeV1::Winner {
                index,
                reference_seq,
            }
            | PendingOutcomeV1::PendingEnd {
                index,
                reference_seq,
            } => {
                if reference_seq > state.cursor {
                    return Err(ReducerError::Projection);
                }
                Some(index)
            }
            _ => None,
        };
        if index.is_some_and(|index| index >= terms.k)
            || (market.eligible_to_settle
                && (matches!(market.pending, PendingOutcomeV1::Unresolved)
                    || !state.healthy()
                    || state.unresolved_scoring()
                    || !state
                        .ends
                        .get(&terms.question.period)
                        .is_some_and(|end| end.validated)))
        {
            return Err(ReducerError::Projection);
        }
    }
    for (p, end) in &state.ends {
        if !matches!(p, 1 | 2)
            || end.first_seq > state.cursor
            || end.end_action
                != if *p == 1 {
                    EndActionV1::HalfTimeFinalised
                } else {
                    EndActionV1::GameFinalised
                }
            || (end.validated
                && (end.invalidated_by_correction
                    || !end
                        .witness
                        .as_ref()
                        .is_some_and(|witness| witness_matches(state, *p, end, witness))))
        {
            return Err(ReducerError::Projection);
        }
    }
    Ok(())
}
pub fn encode_state(state: &DesiredSourceV1) -> Result<Vec<u8>> {
    validate_state(state)?;
    serde_json::to_vec(state).map_err(|_| ReducerError::Projection)
}
pub fn decode_projection(
    projection: &Projection,
    config: &ReducerConfig,
) -> Result<DesiredSourceV1> {
    config.validate()?;
    if projection.cursor.source != config.source
        || projection.cursor.fixture != config.fixture
        || digest_bytes(&projection.bytes) != projection.digest
    {
        return Err(ReducerError::Projection);
    }
    let state: DesiredSourceV1 =
        serde_json::from_slice(&projection.bytes).map_err(|_| ReducerError::Projection)?;
    if state.config != *config
        || state.cursor != projection.cursor.seq
        || encode_state(&state)? != projection.bytes
    {
        return Err(ReducerError::Projection);
    }
    Ok(state)
}
fn witness_matches(
    state: &DesiredSourceV1,
    p: u8,
    end: &EndSignalV1,
    w: &LocalFinalityWitnessV1,
) -> bool {
    w.version == 1
        && w.source == state.config.source
        && w.fixture == state.config.fixture
        && w.archive_digest == state.config.archive_digest
        && w.period == p
        && w.end_action == end.end_action
        && w.end_seq == end.first_seq
        && w.through_seq == end.first_seq
        && w.corrected_score == end.corrected_score
        && w.prefix_digest == end.prefix_digest
}
fn crosses(old: u64, new: u64, boundary: u64) -> bool {
    (old < boundary && new >= boundary)
        || (old > boundary && new <= boundary)
        || (old == boundary && new > boundary)
}

fn apply_action(state: &mut DesiredSourceV1, r: &RevisionV1) -> Result<()> {
    if r.status_id == Some(1) && r.clock.is_some_and(|clock| clock.milliseconds == 0) {
        state.prestart = true;
    }
    // Historical correction envelopes never change present phase or clock.
    if !matches!(r.action, ActionV1::Amend { .. } | ActionV1::Discard) {
        if let Some(clock) = r.clock {
            state.current_clock = Some(clock.milliseconds);
        }
    }
    match &r.action {
        ActionV1::Connected => state.connected = true,
        ActionV1::Disconnected => state.connected = false,
        ActionV1::Status => {
            state.phase = period(r.status_id);
            if (r.status_id == Some(2) && state.prestart)
                || (state.phase != 0 && state.zero_baseline)
            {
                state.started = true;
            }
        }
        ActionV1::Goal => {
            let side = r.scoring_side.ok_or(ReducerError::Codec)?;
            let p = period(r.status_id);
            let Some(clock) = r.clock else {
                state.latch(HistoryFaultV1::AmbiguousGoal);
                return Ok(());
            };
            if p == 0 {
                state.latch(HistoryFaultV1::AmbiguousGoal);
                return Ok(());
            }
            if let Some(goal) = state.goals.get(&r.action_id) {
                if goal.side != side || goal.period != p {
                    state.latch(HistoryFaultV1::AmbiguousGoal);
                } else if r.confirmed == Some(true) && !goal.confirmed {
                    state.invalidate_end(p);
                    state.goals.get_mut(&r.action_id).unwrap().confirmed = true;
                }
            } else {
                if state.actions.contains_key(&r.action_id) {
                    state.latch(HistoryFaultV1::ActionIdentity);
                    return Ok(());
                }
                if state.markets.iter().any(|market| {
                    FullTermsV1::decode(&market.original_terms).is_ok_and(|terms| {
                        terms.question.period == p && clock.milliseconds < terms.opening_clock
                    })
                }) {
                    state.latch(HistoryFaultV1::PrefixRepairRequired);
                }
                state.invalidate_end(p);
                state.goals.insert(
                    r.action_id,
                    LogicalGoalV1 {
                        first_seq: r.seq,
                        first_ts: r.ts,
                        first_clock: clock.milliseconds,
                        corrected_clock: clock.milliseconds,
                        period: p,
                        side,
                        confirmed: r.confirmed == Some(true),
                        valid: true,
                    },
                );
                state.actions.insert(r.action_id, KnownActionV1::Goal);
            }
        }
        ActionV1::Amend {
            target,
            new,
            previous,
        } => match target {
            CorrectionTargetV1::Goal => {
                let Some(goal) = state.goals.get(&r.action_id).cloned() else {
                    state.latch(HistoryFaultV1::UnreferencedCorrection);
                    return Ok(());
                };
                if [new.scoring_side, previous.scoring_side, r.scoring_side]
                    .into_iter()
                    .flatten()
                    .any(|side| side != goal.side)
                    || [new.status_id, previous.status_id]
                        .into_iter()
                        .flatten()
                        .any(|status| period(Some(status)) != goal.period)
                    || previous
                        .clock
                        .is_some_and(|clock| clock.milliseconds != goal.corrected_clock)
                {
                    state.latch(HistoryFaultV1::AmbiguousGoal);
                    return Ok(());
                }
                if let Some(clock) = new.clock {
                    let crossing_goal = state.goals.iter().any(|(id, other)| {
                        *id != r.action_id
                            && other.period == goal.period
                            && other.valid
                            && crosses(
                                goal.corrected_clock,
                                clock.milliseconds,
                                other.corrected_clock,
                            )
                    });
                    let crossing_birth = state.markets.iter().any(|market| {
                        FullTermsV1::decode(&market.original_terms).is_ok_and(|terms| {
                            terms.question.period == goal.period
                                && crosses(
                                    goal.corrected_clock,
                                    clock.milliseconds,
                                    terms.opening_clock,
                                )
                        })
                    });
                    if crossing_goal || crossing_birth {
                        state.latch(HistoryFaultV1::PrefixRepairRequired);
                    }
                    if clock.milliseconds != goal.corrected_clock {
                        state.invalidate_end(goal.period);
                        state.goals.get_mut(&r.action_id).unwrap().corrected_clock =
                            clock.milliseconds;
                    }
                }
            }
            CorrectionTargetV1::Inert(kind) => {
                // Closed non-money amendments may arrive without their original
                // inert action. They neither reconstruct history nor change any
                // score, clock, phase, goal or market premise.
                if let Some(known) = state.actions.get(&r.action_id) {
                    if known != &KnownActionV1::Inert(*kind) {
                        state.latch(HistoryFaultV1::UnreferencedCorrection);
                    }
                }
            }
        },
        ActionV1::Discard => match state.actions.get(&r.action_id).copied() {
            Some(KnownActionV1::Goal) => {
                let goal = state.goals[&r.action_id].clone();
                if goal.valid {
                    state.invalidate_end(goal.period);
                    state.goals.get_mut(&r.action_id).unwrap().valid = false;
                }
            }
            Some(KnownActionV1::Var) => {
                state.vars.insert(r.action_id, false);
            }
            Some(_) => {}
            None => state.latch(HistoryFaultV1::UnreferencedCorrection),
        },
        ActionV1::Var => {
            if state
                .actions
                .get(&r.action_id)
                .is_some_and(|kind| *kind != KnownActionV1::Var)
            {
                state.latch(HistoryFaultV1::ActionIdentity);
            } else {
                state.actions.insert(r.action_id, KnownActionV1::Var);
                state.vars.entry(r.action_id).or_insert(true);
            }
        }
        ActionV1::VarEnd => {
            if state.vars.contains_key(&r.action_id) {
                state.vars.insert(r.action_id, false);
            } else {
                state.latch(HistoryFaultV1::UnreferencedCorrection);
            }
        }
        ActionV1::Suspend { reliable } => {
            state.reliability = match reliable {
                Some(true) => ReliabilityV1::Reliable,
                Some(false) => ReliabilityV1::Unreliable,
                None => ReliabilityV1::Unknown,
            };
        }
        ActionV1::Unsupported { .. } => state.latch(HistoryFaultV1::Unsupported),
        _ => {}
    }
    let kind = match r.action {
        ActionV1::Inert(kind) => KnownActionV1::Inert(kind),
        ActionV1::Goal => KnownActionV1::Goal,
        ActionV1::Var | ActionV1::VarEnd => KnownActionV1::Var,
        ActionV1::Amend { .. } | ActionV1::Discard => return Ok(()),
        _ => KnownActionV1::Other,
    };
    if state.actions.get(&r.action_id).is_some_and(|old| {
        *old != kind
            && !matches!(
                (old, kind),
                (KnownActionV1::Inert(_), KnownActionV1::Inert(_))
            )
    }) {
        state.latch(HistoryFaultV1::ActionIdentity);
    } else {
        state.actions.entry(r.action_id).or_insert(kind);
    }
    Ok(())
}

fn apply_stats(state: &mut DesiredSourceV1, r: &RevisionV1) {
    if let StatsEvidenceV1::Full { side1, side2 } = r.stats {
        let score = [side1, side2];
        state.last_full_stats = Some(score);
        state.stats_conflict = score != state.corrected_score();
        if state.goals.is_empty() && score == [0, 0] && !state.stats_conflict {
            state.zero_baseline = true;
            if state.phase != 0 {
                state.started = true;
            }
        }
    }
    if matches!(r.action, ActionV1::Control(ControlKindV1::ScoreAdjustment))
        && !matches!(r.stats, StatsEvidenceV1::Full { .. })
    {
        state.stats_conflict = true;
    }
}
fn apply_end(state: &mut DesiredSourceV1, r: &RevisionV1) {
    let (p, action) = match r.action {
        ActionV1::HalfTimeFinalised => (1, EndActionV1::HalfTimeFinalised),
        ActionV1::GameFinalised => (2, EndActionV1::GameFinalised),
        _ => return,
    };
    if state.ends.contains_key(&p) {
        if r.witness.is_some() {
            state.latch(HistoryFaultV1::InvalidWitness);
        }
        return;
    }
    let mut end = EndSignalV1 {
        end_action: action,
        first_seq: r.seq,
        prefix_digest: state.prefix_digest,
        corrected_score: state.corrected_score(),
        witness: r.witness.clone(),
        validated: false,
        invalidated_by_correction: false,
    };
    if let Some(witness) = &end.witness {
        let matches = witness_matches(state, p, &end, witness);
        if !matches {
            state.latch(HistoryFaultV1::InvalidWitness);
        }
        end.validated = matches
            && state.healthy()
            && !state.unresolved_scoring()
            && matches!(r.stats, StatsEvidenceV1::Full { .. })
            && !state.stats_conflict;
    }
    state.ends.insert(p, end);
}

fn admit(state: &mut DesiredSourceV1, r: &RevisionV1) -> Result<()> {
    if state.phase == 0 {
        return Ok(());
    }
    let score = state.corrected_score();
    for (id, goal) in ordered_goals(state) {
        if goal.period != state.phase {
            continue;
        }
        increment(&mut state.counters.candidate)?;
        if r.ts < goal.first_ts || r.ts - goal.first_ts > state.config.ttl_ms {
            increment(&mut state.counters.stale)?;
            continue;
        }
        if !state.healthy() {
            increment(&mut state.counters.unhealthy)?;
            continue;
        }
        let mut questions =
            vec![QuestionSpecV1::next_goal(state.phase).map_err(|_| ReducerError::Terms)?];
        if score[0] != score[1] {
            questions.push(
                QuestionSpecV1::equalizer(if score[0] < score[1] { 1 } else { 2 }, state.phase)
                    .map_err(|_| ReducerError::Terms)?,
            );
        }
        for question in questions {
            let terms = FullTermsV1::new(
                state.config.source,
                state.config.fixture,
                question,
                id,
                r.seq,
                state.current_clock.ok_or(ReducerError::Terms)?,
                score,
            )
            .map_err(|_| ReducerError::Terms)?;
            let question_key = terms.question_key().map_err(|_| ReducerError::Terms)?;
            if state
                .markets
                .iter()
                .any(|market| market.question_key == question_key)
            {
                increment(&mut state.counters.duplicate)?;
                continue;
            }
            state.markets.push(DesiredMarketV1 {
                original_terms: terms
                    .canonical_bytes()
                    .map_err(|_| ReducerError::Terms)?
                    .to_vec(),
                question_key,
                market_id: terms.market_id().map_err(|_| ReducerError::Terms)?,
                pending: PendingOutcomeV1::Unresolved,
                eligible_to_settle: false,
            });
            state.birth_trace.push((
                state.config.fixture,
                if question.predicate == 1 {
                    "next-goal".into()
                } else {
                    "equalizer".into()
                },
                question.side,
                question.period,
                id,
                r.seq,
                score[0],
                score[1],
            ));
        }
    }
    Ok(())
}
fn update_pending(state: &mut DesiredSourceV1) -> Result<()> {
    let goals = ordered_goals(state);
    let healthy = state.healthy() && !state.unresolved_scoring();
    for market in &mut state.markets {
        let terms = FullTermsV1::decode(&market.original_terms).map_err(|_| ReducerError::Terms)?;
        let end = state.ends.get(&terms.question.period);
        let mut score = [0u32, 0u32];
        for (_, goal) in &goals {
            if goal.first_seq <= terms.opening_seq {
                score[usize::from(goal.side - 1)] += 1;
            }
        }
        let later: Vec<_> = goals
            .iter()
            .filter(|(_, goal)| {
                goal.period == terms.question.period && goal.first_seq > terms.opening_seq
            })
            .collect();
        market.pending = if terms.question.predicate == 1 {
            if let Some((_, goal)) = later.first() {
                PendingOutcomeV1::Winner {
                    index: goal.side - 1,
                    reference_seq: goal.first_seq,
                }
            } else if let Some(end) = end {
                if end.validated {
                    PendingOutcomeV1::Winner {
                        index: 2,
                        reference_seq: end.first_seq,
                    }
                } else {
                    PendingOutcomeV1::PendingEnd {
                        index: 2,
                        reference_seq: end.first_seq,
                    }
                }
            } else {
                PendingOutcomeV1::Unresolved
            }
        } else {
            let side = usize::from(terms.question.side - 1);
            if score[side] >= score[1 - side] {
                PendingOutcomeV1::FalsePremise
            } else {
                let mut tie = None;
                for (_, goal) in later {
                    score[usize::from(goal.side - 1)] += 1;
                    if score[0] == score[1] {
                        tie = Some(goal.first_seq);
                        break;
                    }
                }
                if let Some(reference_seq) = tie {
                    PendingOutcomeV1::Winner {
                        index: 0,
                        reference_seq,
                    }
                } else if let Some(end) = end {
                    if end.validated {
                        PendingOutcomeV1::Winner {
                            index: 1,
                            reference_seq: end.first_seq,
                        }
                    } else {
                        PendingOutcomeV1::PendingEnd {
                            index: 1,
                            reference_seq: end.first_seq,
                        }
                    }
                } else {
                    PendingOutcomeV1::Unresolved
                }
            }
        };
        market.eligible_to_settle = healthy
            && end.is_some_and(|end| end.validated)
            && !matches!(
                market.pending,
                PendingOutcomeV1::Unresolved | PendingOutcomeV1::PendingEnd { .. }
            );
    }
    Ok(())
}

pub fn reduce(
    previous: Option<&Projection>,
    revision: &NormalizedRevision,
    config: &ReducerConfig,
) -> Result<ApplyEffects> {
    config.validate()?;
    let r = decode_normalized(revision).map_err(|_| ReducerError::Codec)?;
    if r.source != config.source || r.fixture != config.fixture {
        return Err(ReducerError::ForeignRevision);
    }
    let mut state = if let Some(previous) = previous {
        decode_projection(previous, config)?
    } else {
        DesiredSourceV1::initial(config)?
    };
    if previous.is_some() && r.seq == state.cursor {
        if revision.digest != state.last_revision_digest {
            return Err(ReducerError::RevisionConflict);
        }
        return Ok(ApplyEffects {
            projection: encode_state(&state)?,
            intents: vec![],
            quarantine: vec![],
        });
    }
    if r.seq != state.cursor.checked_add(1).ok_or(ReducerError::Overflow)? {
        state.latch(HistoryFaultV1::Sequence);
    }
    if r.seq < config.first_seq || r.seq < state.cursor {
        return Err(ReducerError::RevisionConflict);
    }
    state.cursor = r.seq;
    state.last_revision_digest = revision.digest;
    state.prefix_digest =
        advance_prefix(state.prefix_digest, &r).map_err(|_| ReducerError::Codec)?;
    apply_action(&mut state, &r)?;
    if state.goals.len() > u32::MAX as usize {
        return Err(ReducerError::Overflow);
    }
    apply_stats(&mut state, &r);
    apply_end(&mut state, &r);
    admit(&mut state, &r)?;
    update_pending(&mut state)?;
    Ok(ApplyEffects {
        projection: encode_state(&state)?,
        intents: vec![],
        quarantine: vec![],
    })
}
