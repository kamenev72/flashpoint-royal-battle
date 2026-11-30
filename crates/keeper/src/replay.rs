//! Bounded local archive replay. Raw input is never journaled or reported.

use crate::{
    events::{encode_revision, ActionV1, EndActionV1, LocalFinalityWitnessV1, StatsEvidenceV1},
    reducer::{
        decode_projection, reduce, AdmissionCountersV1, BirthTraceV1, DesiredSourceV1,
        PendingOutcomeV1, ReducerConfig, ReliabilityV1,
    },
    store::{digest_bytes, NormalizedRevision, Projection, Store},
    txline::{normalize_txline, SourceContext},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fmt,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub const EXPECT_SCHEMA: &str = "fp002-runtime-expectations-v1";
pub const REPORT_SCHEMA: &str = "fp002-native-replay-v2";
pub const NATIVE_ARCHIVE_DIGEST: &str =
    "371faad8103a81b25b64f704aa24580beae48f4ac3fe55465b16f9b2e3d73f22";
const NATIVE_CLASS: &str = "tracking-only historical source; strict reliability admission model";
const MAX_MANIFEST_BYTES: usize = 16 * 1024;
const MAX_EXPECT_BYTES: usize = 64 * 1024;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub type Result<T> = std::result::Result<T, ReplayError>;

/// No variant contains a private path, source value, SQL or parser diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayError {
    Arguments,
    Io,
    Limit,
    Digest,
    Manifest,
    Envelope,
    History,
    Conflict,
    Storage,
    Acceptance,
    Coverage,
    ReportPolicy,
}
impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "native replay refused: {self:?}")
    }
}
impl std::error::Error for ReplayError {}

#[derive(Clone, Copy)]
pub struct ReplayLimits {
    pub max_archive_bytes: usize,
    pub max_row_bytes: usize,
    pub max_rows: u64,
    pub max_fixtures: usize,
}
impl Default for ReplayLimits {
    fn default() -> Self {
        Self {
            max_archive_bytes: 128 * 1024 * 1024,
            max_row_bytes: 1024 * 1024,
            max_rows: 100_000,
            max_fixtures: 1024,
        }
    }
}
impl ReplayLimits {
    fn validate(self) -> Result<()> {
        let cap = Self::default();
        if self.max_archive_bytes == 0
            || self.max_archive_bytes > cap.max_archive_bytes
            || self.max_row_bytes == 0
            || self.max_row_bytes > cap.max_row_bytes
            || self.max_rows == 0
            || self.max_rows > cap.max_rows
            || self.max_fixtures == 0
            || self.max_fixtures > cap.max_fixtures
        {
            return Err(ReplayError::Limit);
        }
        Ok(())
    }
}
#[derive(Clone)]
pub struct ReplayConfig {
    pub source: u8,
    pub archive_digest: [u8; 32],
    pub first_seq: u64,
    pub ttl_ms: u64,
    pub limits: ReplayLimits,
}
impl ReplayConfig {
    fn fixture_config(&self, fixture: u64) -> ReducerConfig {
        ReducerConfig {
            source: self.source,
            fixture,
            archive_digest: self.archive_digest,
            first_seq: self.first_seq,
            ttl_ms: self.ttl_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeAcceptance {
    pub admitted: u64,
    pub class: String,
    pub counters: AdmissionCountersV1,
    pub equalizer: u64,
    pub final_score_agreement: u64,
    pub fixtures_with_explicit_ends: u64,
    pub fixtures_with_openings: u64,
    pub n_fixtures: u64,
    pub n_rows: u64,
    pub next_goal: u64,
    pub surviving_goals: u64,
    pub trace_sha256: String,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeReliabilitySummary {
    pub reliable: u64,
    pub unknown: u64,
    pub unreliable: u64,
    pub healthy: u64,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplayExpectations {
    pub schema: String,
    pub ttl_ms: u64,
    pub native_archive_sha256: String,
    pub native: NativeAcceptance,
    pub reliability: RuntimeReliabilitySummary,
    pub policy: String,
    pub public: Option<Value>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplayAggregates {
    pub actions: BTreeMap<String, u64>,
    pub amendments: u64,
    pub discards: u64,
    pub unsupported: u64,
    pub unhealthy_revisions: u64,
    pub history_faults: u64,
    pub stats_conflicts: u64,
    pub duplicate_revisions: u64,
    pub validated_witnesses: u64,
    pub fixtures_with_validated_game_end: u64,
    pub pending_unresolved: u64,
    pub pending_end: u64,
    pub pending_winner: u64,
    pub pending_false_premise: u64,
    pub eligible_to_settle: u64,
    pub markets_with_surviving_settlement_prefix: u64,
    pub pending_reliability: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplayReport {
    pub schema: String,
    pub native_archive_sha256: String,
    pub source: u8,
    pub ttl_ms: u64,
    pub native: NativeAcceptance,
    pub reliability: RuntimeReliabilitySummary,
    pub aggregates: ReplayAggregates,
    pub unknowns: Vec<String>,
}

/// These fields are for local callers only. This type intentionally has no
/// Debug, Display or Serialize implementation; only `report` may be printed.
pub struct ReplayOutput {
    pub states: BTreeMap<u64, DesiredSourceV1>,
    pub projections: BTreeMap<u64, Projection>,
    pub birth_trace: Vec<BirthTraceV1>,
    pub report: ReplayReport,
}

pub fn hex_digest(digest: [u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(64);
    for byte in digest {
        result.push(HEX[(byte >> 4) as usize] as char);
        result.push(HEX[(byte & 15) as usize] as char);
    }
    result
}
fn parse_digest(text: &str) -> Result<[u8; 32]> {
    if text.len() != 64 {
        return Err(ReplayError::Digest);
    }
    let mut digest = [0; 32];
    for (i, pair) in text.as_bytes().chunks_exact(2).enumerate() {
        let nibble = |b: u8| match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            _ => None,
        };
        digest[i] = (nibble(pair[0]).ok_or(ReplayError::Digest)? << 4)
            | nibble(pair[1]).ok_or(ReplayError::Digest)?;
    }
    Ok(digest)
}

fn verify_manifest(bytes: &[u8], basename: &str, digest: [u8; 32]) -> Result<()> {
    if bytes.len() > MAX_MANIFEST_BYTES
        || basename.is_empty()
        || basename.len() > 255
        || basename
            .bytes()
            .any(|b| b.is_ascii_control() || matches!(b, b'/' | b'\\'))
    {
        return Err(ReplayError::Manifest);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ReplayError::Manifest)?;
    let mut found = false;
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let raw = line.as_bytes();
        if raw.len() < 67 || raw[64] != b' ' || !matches!(raw[65], b' ' | b'*') {
            return Err(ReplayError::Manifest);
        }
        let hash = std::str::from_utf8(&raw[..64]).map_err(|_| ReplayError::Manifest)?;
        let entry = parse_digest(hash).map_err(|_| ReplayError::Manifest)?;
        let name = std::str::from_utf8(&raw[66..]).map_err(|_| ReplayError::Manifest)?;
        // A manifest label is syntax only: never open or resolve this path.
        // The caller's actual input has already passed the pinned digest check.
        if name.is_empty()
            || name.len() > 4096
            || name.starts_with('/')
            || name
                .bytes()
                .any(|b| b.is_ascii_control() || matches!(b, b'\\' | b':'))
        {
            return Err(ReplayError::Manifest);
        }
        let components: Vec<_> = name.split('/').collect();
        if components.len() > 32
            || components
                .iter()
                .any(|part| matches!(*part, "" | "." | ".."))
        {
            return Err(ReplayError::Manifest);
        }
        if components.last().copied() == Some(basename) {
            if found || entry != digest {
                return Err(ReplayError::Manifest);
            }
            found = true;
        }
    }
    if !found {
        return Err(ReplayError::Manifest);
    }
    Ok(())
}

// Reject ambiguous duplicate keys before minimal fixture extraction. The
// normalizer remains the sole owner of feed semantics.
struct UniqueValue(Value);
impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = UniqueValue;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("unambiguous JSON")
            }
            fn visit_bool<E: serde::de::Error>(
                self,
                v: bool,
            ) -> std::result::Result<Self::Value, E> {
                Ok(UniqueValue(Value::Bool(v)))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> std::result::Result<Self::Value, E> {
                Ok(UniqueValue(Value::from(v)))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> std::result::Result<Self::Value, E> {
                Ok(UniqueValue(Value::from(v)))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> std::result::Result<Self::Value, E> {
                serde_json::Number::from_f64(v)
                    .map(|n| UniqueValue(Value::Number(n)))
                    .ok_or_else(|| E::custom("number refused"))
            }
            fn visit_str<E: serde::de::Error>(
                self,
                v: &str,
            ) -> std::result::Result<Self::Value, E> {
                Ok(UniqueValue(Value::String(v.into())))
            }
            fn visit_string<E: serde::de::Error>(
                self,
                v: String,
            ) -> std::result::Result<Self::Value, E> {
                Ok(UniqueValue(Value::String(v)))
            }
            fn visit_none<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(UniqueValue(Value::Null))
            }
            fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(UniqueValue(Value::Null))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut array = Vec::new();
                while let Some(v) = seq.next_element::<UniqueValue>()? {
                    array.push(v.0);
                }
                Ok(UniqueValue(Value::Array(array)))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut object = serde_json::Map::new();
                while let Some((key, value)) = map.next_entry::<String, UniqueValue>()? {
                    if object.insert(key, value.0).is_some() {
                        return Err(serde::de::Error::custom("duplicate key refused"));
                    }
                }
                Ok(UniqueValue(Value::Object(object)))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}
fn unique_json(bytes: &[u8]) -> Result<Value> {
    serde_json::from_slice::<UniqueValue>(bytes)
        .map(|v| v.0)
        .map_err(|_| ReplayError::Envelope)
}

fn action_code(action: &ActionV1) -> &'static str {
    match action {
        ActionV1::Goal => "goal",
        ActionV1::Amend { .. } => "amend",
        ActionV1::Discard => "discard",
        ActionV1::Var => "var",
        ActionV1::VarEnd => "var_end",
        ActionV1::Status => "status",
        ActionV1::Connected => "connected",
        ActionV1::Disconnected => "disconnected",
        ActionV1::HalfTimeFinalised => "halftime_finalised",
        ActionV1::GameFinalised => "game_finalised",
        ActionV1::Suspend { .. } => "suspend",
        ActionV1::Control(_) => "control",
        ActionV1::Inert(_) => "inert",
        ActionV1::Unsupported { .. } => "unsupported",
    }
}
fn increment(value: &mut u64) -> Result<()> {
    *value = value.checked_add(1).ok_or(ReplayError::Limit)?;
    Ok(())
}
fn projection(event: &NormalizedRevision, bytes: Vec<u8>) -> Projection {
    Projection {
        cursor: event.key,
        digest: digest_bytes(&bytes),
        bytes,
    }
}

pub(crate) fn revision_conflict_digest(event: &NormalizedRevision) -> [u8; 32] {
    let mut marker = Vec::from(b"FP002:revision-conflict:v1\0".as_slice());
    marker.extend_from_slice(&event.digest);
    digest_bytes(&marker)
}
fn latch_conflict(store: &mut Store, event: &NormalizedRevision) -> Result<()> {

    store
        .latch_source_fault(
            event.key.source,
            event.key.fixture,
            revision_conflict_digest(event),
            None,
        )
        .map_err(|_| ReplayError::Storage)?;
    Err(ReplayError::Conflict)
}

/// Verify raw bytes first, then process each envelope in global archive order.
/// A caller may reuse an identical journal; conflicting revisions are latched
/// separately from the immutable source journal. No source sequence is invented.
pub fn replay_bytes(
    raw: &[u8],
    manifest: &[u8],
    basename: &str,
    config: &ReplayConfig,
    store: &mut Store,
) -> Result<ReplayOutput> {
    replay_bytes_with_observer(raw, manifest, basename, config, store, |_, _, _, _| Ok(()))
}

/// Observe each newly committed, validated causal prefix before the next row.
/// Identical journal reuse does not repeat external effects. Observer failure
/// leaves that prefix committed and stops replay; it never rolls back a chain.
pub fn replay_bytes_with_observer(
    raw: &[u8],
    manifest: &[u8],
    basename: &str,
    config: &ReplayConfig,
    store: &mut Store,
    mut observer: impl FnMut(
        &mut Store,
        &ReducerConfig,
        &NormalizedRevision,
        &DesiredSourceV1,
    ) -> Result<()>,
) -> Result<ReplayOutput> {
    config.limits.validate()?;
    if raw.len() > config.limits.max_archive_bytes {
        return Err(ReplayError::Limit);
    }
    if digest_bytes(raw) != config.archive_digest {
        return Err(ReplayError::Digest);
    }
    verify_manifest(manifest, basename, config.archive_digest)?;
    if !matches!(config.source, 1 | 2 | 7) || config.first_seq == 0 || config.ttl_ms != 300_000 {
        return Err(ReplayError::Arguments);
    }
    let mut projections = BTreeMap::<u64, Projection>::new();
    let mut states = BTreeMap::<u64, DesiredSourceV1>::new();
    let mut revisions = BTreeMap::<(u64, u64), NormalizedRevision>::new();
    let mut birth_trace = Vec::new();
    let mut aggregates = ReplayAggregates::default();
    let mut settlement_prefixes = BTreeMap::<(u64, [u8; 32]), PendingOutcomeV1>::new();
    let mut n_rows = 0;
    let mut lines = raw.split(|b| *b == b'\n').peekable();
    while let Some(line) = lines.next() {
        if line.is_empty() && lines.peek().is_none() {
            break;
        }
        if line.is_empty() {
            return Err(ReplayError::Envelope);
        }
        if line.len() > config.limits.max_row_bytes {
            return Err(ReplayError::Limit);
        }
        increment(&mut n_rows)?;
        if n_rows > config.limits.max_rows {
            return Err(ReplayError::Limit);
        }
        let value = unique_json(line)?;
        let fixture = value
            .as_object()
            .and_then(|v| v.get("FixtureId"))
            .and_then(Value::as_u64)
            .ok_or(ReplayError::Envelope)?;
        if !states.contains_key(&fixture) && states.len() >= config.limits.max_fixtures {
            return Err(ReplayError::Limit);
        }
        let mut revision = normalize_txline(
            line,
            &SourceContext {
                source: config.source,
                fixture,
            },
        )
        .map_err(|_| ReplayError::Envelope)?;
        let reducer_config = config.fixture_config(fixture);
        let previous = projections.get(&fixture);
        let before_births = states
            .get(&fixture)
            .map_or(0, |state| state.birth_trace.len());
        let plain = encode_revision(&revision).map_err(|_| ReplayError::Envelope)?;
        if let Some(old) = revisions.get(&(fixture, revision.seq)) {
            // A duplicate raw end has no supplied witness. Compare the canonical
            // feed form, then reuse the exact already committed normalized bytes.
            let old_revision =
                crate::events::decode_normalized(old).map_err(|_| ReplayError::Storage)?;
            if crate::events::canonical_feed_bytes(&old_revision)
                .map_err(|_| ReplayError::Storage)?
                != crate::events::canonical_feed_bytes(&revision)
                    .map_err(|_| ReplayError::Envelope)?
            {
                return latch_conflict(store, &plain).and_then(|_| Err(ReplayError::Conflict));
            }
            increment(&mut aggregates.duplicate_revisions)?;
            continue;
        }
        let provisional =
            reduce(previous, &plain, &reducer_config).map_err(|_| ReplayError::History)?;
        let provisional_projection = projection(&plain, provisional.projection);
        let provisional_state = decode_projection(&provisional_projection, &reducer_config)
            .map_err(|_| ReplayError::History)?;
        let end = match revision.action {
            ActionV1::HalfTimeFinalised => Some((1, EndActionV1::HalfTimeFinalised)),
            ActionV1::GameFinalised => Some((2, EndActionV1::GameFinalised)),
            _ => None,
        };
        if let Some((period, end_action)) = end {
            let first = states
                .get(&fixture)
                .is_none_or(|state| !state.ends.contains_key(&period));
            let confirmed_goals = provisional_state
                .goals
                .values()
                .all(|goal| !goal.valid || goal.confirmed);
            let coherent = matches!(revision.stats,StatsEvidenceV1::Full{side1,side2}
                if [side1,side2]==provisional_state.corrected_score());
            if first
                && revision.confirmed != Some(false)
                && provisional_state.healthy()
                && confirmed_goals
                && coherent
            {
                revision.witness = Some(LocalFinalityWitnessV1 {
                    version: 1,
                    source: config.source,
                    fixture,
                    period,
                    archive_digest: config.archive_digest,
                    end_action,
                    end_seq: revision.seq,
                    through_seq: revision.seq,
                    corrected_score: provisional_state.corrected_score(),
                    prefix_digest: provisional_state.prefix_digest,
                });
            }
        }
        let event = encode_revision(&revision).map_err(|_| ReplayError::Envelope)?;
        // Check any pre-existing journal before applying. Source conflict never
        // rewrites the event at its original key or masquerades as another Seq.
        if let Some(old) = store
            .revisions(config.source, fixture)
            .map_err(|_| ReplayError::Storage)?
            .iter()
            .find(|old| old.key.seq == event.key.seq)
        {
            if *old != event {
                return latch_conflict(store, &event).and_then(|_| Err(ReplayError::Conflict));
            }
        }
        let effects =
            reduce(previous, &event, &reducer_config).map_err(|_| ReplayError::History)?;
        let next = projection(&event, effects.projection);
        let state = decode_projection(&next, &reducer_config).map_err(|_| ReplayError::History)?;
        let committed = store
            .apply_event(&event, |stored_previous| {
                let effects = reduce(stored_previous, &event, &reducer_config)
                    .map_err(|_| "reducer refused".to_owned())?;
                if effects.projection != next.bytes {
                    return Err("projection basis refused".into());
                }
                Ok(effects)
            })
            .map_err(|_| ReplayError::Storage)?;
        if state.fault.is_some() {
            return Err(ReplayError::History);
        }
        if committed {
            observer(store, &reducer_config, &event, &state)?;
            let preserved = store
                .projection(config.source, fixture)
                .map_err(|_| ReplayError::Storage)?
                .ok_or(ReplayError::Storage)?;
            if preserved != next {
                return Err(ReplayError::Storage);
            }
        }
        *aggregates
            .actions
            .entry(action_code(&revision.action).into())
            .or_default() += 1;
        if matches!(revision.action, ActionV1::Amend { .. }) {
            increment(&mut aggregates.amendments)?;
        }
        if matches!(revision.action, ActionV1::Discard) {
            increment(&mut aggregates.discards)?;
        }
        if matches!(revision.action, ActionV1::Unsupported { .. }) {
            increment(&mut aggregates.unsupported)?;
        }
        if !state.healthy() {
            increment(&mut aggregates.unhealthy_revisions)?;
        }
        if state.stats_conflict {
            increment(&mut aggregates.stats_conflicts)?;
        }
        for market in &state.markets {
            if market.eligible_to_settle {
                settlement_prefixes.insert((fixture, market.market_id), market.pending.clone());
            }
        }
        birth_trace.extend_from_slice(&state.birth_trace[before_births..]);
        let fault = state.fault.is_some();
        projections.insert(fixture, next);
        states.insert(fixture, state);
        revisions.insert((fixture, event.key.seq), event);
        if fault {
            return Err(ReplayError::History);
        }
    }
    if n_rows == 0 {
        return Err(ReplayError::Coverage);
    }
    let mut counters = AdmissionCountersV1::default();
    let mut reliability = RuntimeReliabilitySummary::default();
    let mut surviving_goals = 0;
    let mut final_score_agreement = 0;
    let mut fixtures_with_explicit_ends = 0;
    let mut fixtures_with_openings = 0;
    for (fixture, state) in &states {
        match state.reliability {
            ReliabilityV1::Reliable => increment(&mut reliability.reliable)?,
            ReliabilityV1::Unknown => increment(&mut reliability.unknown)?,
            ReliabilityV1::Unreliable => increment(&mut reliability.unreliable)?,
        }
        if state.healthy() {
            increment(&mut reliability.healthy)?;
        }

        if store
            .projection(config.source, *fixture)
            .map_err(|_| ReplayError::Storage)?
            .as_ref()
            != projections.get(fixture)
        {
            return Err(ReplayError::Storage);
        }
        counters.candidate = counters
            .candidate
            .checked_add(state.counters.candidate)
            .ok_or(ReplayError::Limit)?;
        counters.stale = counters
            .stale
            .checked_add(state.counters.stale)
            .ok_or(ReplayError::Limit)?;
        counters.unhealthy = counters
            .unhealthy
            .checked_add(state.counters.unhealthy)
            .ok_or(ReplayError::Limit)?;
        counters.duplicate = counters
            .duplicate
            .checked_add(state.counters.duplicate)
            .ok_or(ReplayError::Limit)?;
        surviving_goals += state
            .goals
            .values()
            .filter(|goal| goal.valid && goal.confirmed)
            .count() as u64;
        if state.last_full_stats == Some(state.corrected_score()) {
            increment(&mut final_score_agreement)?;
        }
        if state.ends.contains_key(&1) && state.ends.contains_key(&2) {
            increment(&mut fixtures_with_explicit_ends)?;
        }
        if !state.markets.is_empty() {
            increment(&mut fixtures_with_openings)?;
        }
        if state.fault.is_some() {
            increment(&mut aggregates.history_faults)?;
        }
        aggregates.validated_witnesses +=
            state.ends.values().filter(|end| end.validated).count() as u64;
        if state.ends.get(&2).is_some_and(|end| end.validated) {
            increment(&mut aggregates.fixtures_with_validated_game_end)?;
        }
        for market in &state.markets {
            let terms = market_client::templates::FullTermsV1::decode(&market.original_terms)
                .map_err(|_| ReplayError::History)?;
            if state
                .ends
                .get(&terms.question.period)
                .is_some_and(|end| end.validated)
                && settlement_prefixes.get(&(*fixture, market.market_id)) == Some(&market.pending)
            {
                increment(&mut aggregates.markets_with_surviving_settlement_prefix)?;
            }
            if state.reliability != ReliabilityV1::Reliable {
                if market.eligible_to_settle {
                    return Err(ReplayError::Coverage);
                }
                increment(&mut aggregates.pending_reliability)?;
            }
            match market.pending {
                PendingOutcomeV1::Unresolved => increment(&mut aggregates.pending_unresolved)?,
                PendingOutcomeV1::PendingEnd { .. } => increment(&mut aggregates.pending_end)?,
                PendingOutcomeV1::Winner { .. } => increment(&mut aggregates.pending_winner)?,
                PendingOutcomeV1::FalsePremise => increment(&mut aggregates.pending_false_premise)?,
            }
            if market.eligible_to_settle {
                increment(&mut aggregates.eligible_to_settle)?;
            }
        }
    }
    let next_goal = birth_trace
        .iter()
        .filter(|birth| birth.1 == "next-goal")
        .count() as u64;
    let equalizer = birth_trace
        .iter()
        .filter(|birth| birth.1 == "equalizer")
        .count() as u64;
    let trace_bytes = serde_json::to_vec(&birth_trace).map_err(|_| ReplayError::Storage)?;
    let report = ReplayReport {
        schema: REPORT_SCHEMA.into(),
        native_archive_sha256: hex_digest(config.archive_digest),
        source: config.source,
        ttl_ms: config.ttl_ms,
        native: NativeAcceptance {
            admitted: birth_trace.len() as u64,
            class: NATIVE_CLASS.into(),
            counters,
            equalizer,
            final_score_agreement,
            fixtures_with_explicit_ends,
            fixtures_with_openings,
            n_fixtures: states.len() as u64,
            n_rows,
            next_goal,
            surviving_goals,
            trace_sha256: hex_digest(digest_bytes(&trace_bytes)),
        },
        reliability,
        aggregates,
        unknowns: vec![
            "live_arrival_latency".into(),
            "provider_live_finality_sla".into(),
            "demand".into(),
            "realized_money_execution".into(),
        ],
    };
    Ok(ReplayOutput {
        states,
        projections,
        birth_trace,
        report,
    })
}

pub fn check_acceptance(report: &ReplayReport, expect: &ReplayExpectations) -> Result<()> {
    if expect.schema != EXPECT_SCHEMA
        || report.schema != REPORT_SCHEMA
        || expect.ttl_ms != 300_000
        || report.ttl_ms != expect.ttl_ms
        || parse_digest(&expect.native_archive_sha256).is_err()
        || report.native_archive_sha256 != expect.native_archive_sha256
        || report.native != expect.native
        || report.reliability != expect.reliability
        || report.native.class != NATIVE_CLASS
        || report.native.admitted == 0
        || report.native.next_goal == 0
        || report.native.equalizer == 0
        || Some(report.native.admitted)
            != report.native.next_goal.checked_add(report.native.equalizer)
        || report.native.n_rows == 0
        || report.native.n_fixtures == 0
        || parse_digest(&report.native.trace_sha256).is_err()
    {
        return Err(ReplayError::Acceptance);
    }
    let n = report.native.n_fixtures;
    if report.native.final_score_agreement != n
        || report.native.fixtures_with_explicit_ends != n
        || report.aggregates.history_faults != 0
        || report.aggregates.unsupported != 0
        || report
            .reliability
            .reliable
            .checked_add(report.reliability.unknown)
            .and_then(|n| n.checked_add(report.reliability.unreliable))
            != Some(n)
        || report.reliability.healthy > report.reliability.reliable
        || report.aggregates.fixtures_with_validated_game_end == 0
        || report.aggregates.fixtures_with_validated_game_end > n
        || report.aggregates.validated_witnesses
            < report.aggregates.fixtures_with_validated_game_end
        || report.aggregates.validated_witnesses > n.saturating_mul(2)
        || report.aggregates.pending_reliability > report.native.admitted
        || report.aggregates.eligible_to_settle > report.native.admitted
        || report.aggregates.markets_with_surviving_settlement_prefix == 0
        || report.aggregates.markets_with_surviving_settlement_prefix > report.native.admitted
        || !report
            .aggregates
            .pending_winner
            .checked_add(report.aggregates.pending_false_premise)
            .is_some_and(|count| count > 0)
    {
        return Err(ReplayError::Coverage);
    }
    Ok(())
}

fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let file = File::open(path).map_err(|_| ReplayError::Io)?;
    if !file.metadata().map_err(|_| ReplayError::Io)?.is_file() {
        return Err(ReplayError::Io);
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ReplayError::Io)?;
    if bytes.len() > limit {
        return Err(ReplayError::Limit);
    }
    Ok(bytes)
}
fn report_target(path: &Path, repository_root: &Path, write_reports: bool) -> Result<PathBuf> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = parent.canonicalize().map_err(|_| ReplayError::Io)?;
    let filename = path.file_name().ok_or(ReplayError::ReportPolicy)?;
    let target = parent.join(filename);
    let root = repository_root
        .canonicalize()
        .map_err(|_| ReplayError::Io)?;
    let reports = root.join("reports");
    let reports = reports.canonicalize().unwrap_or(reports);
    let target_repository_reports = parent.ancestors().any(|ancestor| {
        fs::symlink_metadata(ancestor.join(".git")).is_ok()
            && target.starts_with(ancestor.join("reports"))
    });
    if !write_reports && (target.starts_with(reports) || target_repository_reports) {
        return Err(ReplayError::ReportPolicy);
    }
    if let Ok(metadata) = fs::symlink_metadata(&target) {
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(ReplayError::ReportPolicy);
        }
    }
    Ok(target)
}

pub fn write_report(
    path: &Path,
    repository_root: &Path,
    report: &ReplayReport,
    write_reports: bool,
) -> Result<()> {
    let target = report_target(path, repository_root, write_reports)?;
    let parent = target.parent().ok_or(ReplayError::ReportPolicy)?;
    let temp = parent.join(format!(
        ".fp002-report-{}-{}.tmp",
        std::process::id(),
        TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|_| ReplayError::Io)?;
        let mut bytes = serde_json::to_vec_pretty(report).map_err(|_| ReplayError::Storage)?;
        bytes.push(b'\n');
        file.write_all(&bytes).map_err(|_| ReplayError::Io)?;
        file.sync_all().map_err(|_| ReplayError::Io)?;
        fs::rename(&temp, &target).map_err(|_| ReplayError::Io)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}
struct ScratchDirectory(PathBuf);
impl ScratchDirectory {
    fn create(parent: &Path) -> Result<Self> {
        let path = parent.join(format!(
            ".fp002-replay-{}-{}",
            std::process::id(),
            TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).map_err(|_| ReplayError::Io)?;
        Ok(Self(path))
    }
}
impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// CLI accepts only the pinned local historical corpus. Library replay remains
/// usable with synthetic digests; it never derives finality from expectations.
pub fn run_cli(args: impl IntoIterator<Item = OsString>) -> Result<ReplayReport> {
    let mut args = args.into_iter();
    if args.next().as_deref() != Some(std::ffi::OsStr::new("native-replay")) {
        return Err(ReplayError::Arguments);
    }
    let mut paths = BTreeMap::<String, PathBuf>::new();
    while let Some(flag) = args.next() {
        let flag = flag.to_str().ok_or(ReplayError::Arguments)?;
        if !matches!(flag, "--archive" | "--manifest" | "--expect" | "--report")
            || paths.contains_key(flag)
        {
            return Err(ReplayError::Arguments);
        }
        let value = args.next().ok_or(ReplayError::Arguments)?;
        if value.is_empty() {
            return Err(ReplayError::Arguments);
        }
        paths.insert(flag.into(), PathBuf::from(value));
    }
    if paths.len() != 4 {
        return Err(ReplayError::Arguments);
    }
    let root = std::env::current_dir().map_err(|_| ReplayError::Io)?;
    let write_reports =
        std::env::var_os("FP002_WRITE_REPORTS").as_deref() == Some(std::ffi::OsStr::new("1"));
    let target = report_target(&paths["--report"], &root, write_reports)?;
    // Explicit report mode never permits replacing an input, even by an alias.
    for flag in ["--archive", "--manifest", "--expect"] {
        let input = paths[flag].canonicalize().map_err(|_| ReplayError::Io)?;
        if input == target {
            return Err(ReplayError::ReportPolicy);
        }
    }
    let expected = read_bounded(&paths["--expect"], MAX_EXPECT_BYTES)?;
    let value = unique_json(&expected).map_err(|_| ReplayError::Acceptance)?;
    let expect: ReplayExpectations =
        serde_json::from_value(value).map_err(|_| ReplayError::Acceptance)?;
    if expect.native_archive_sha256 != NATIVE_ARCHIVE_DIGEST
        || expect.native.n_fixtures != 8
        || expect.native.n_rows != 8348
    {
        return Err(ReplayError::Acceptance);
    }
    let limits = ReplayLimits::default();
    let raw = read_bounded(&paths["--archive"], limits.max_archive_bytes)?;
    let digest = parse_digest(NATIVE_ARCHIVE_DIGEST)?;
    if digest_bytes(&raw) != digest {
        return Err(ReplayError::Digest);
    }
    let manifest = read_bounded(&paths["--manifest"], MAX_MANIFEST_BYTES)?;
    let basename = paths["--archive"]
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(ReplayError::Manifest)?;
    verify_manifest(&manifest, basename, digest)?;
    let scratch = ScratchDirectory::create(target.parent().ok_or(ReplayError::ReportPolicy)?)?;
    let mut store =
        Store::open(scratch.0.join("state.sqlite")).map_err(|_| ReplayError::Storage)?;
    let output = replay_bytes(
        &raw,
        &manifest,
        basename,
        &ReplayConfig {
            source: 7,
            archive_digest: digest,
            first_seq: 2,
            ttl_ms: 300_000,
            limits,
        },
        &mut store,
    )?;
    check_acceptance(&output.report, &expect)?;
    write_report(&target, &root, &output.report, write_reports)?;
    Ok(output.report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::decode_normalized;
    use serde_json::json;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Temp(std::path::PathBuf);
    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "fp002-replay-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn store(&self) -> Store {
            Store::open(self.0.join("state.sqlite")).unwrap()
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn row(fixture: u64, seq: u64, action: &str, status: u8, score: [u32; 2]) -> serde_json::Value {
        let mut row = json!({"Type":"Soccer","FixtureId":fixture,"Id":seq+100,
            "Seq":seq,"Ts":seq*1000,"Action":action,"StatusId":status,
            "Confirmed":true,"Clock":{"Seconds":if seq < 5 {0} else {100},"Running":true},
            "Stats":{"1":score[0],"2":score[1]}});
        if action == "goal" {
            row["Participant"] = json!(1);
        }
        row
    }
    fn fixture(fixture: u64) -> Vec<serde_json::Value> {
        vec![
            row(fixture, 2, "status", 1, [0, 0]),
            row(fixture, 3, "connected", 1, [0, 0]),
            row(fixture, 4, "status", 2, [0, 0]),
            row(fixture, 5, "goal", 2, [1, 0]),
            row(fixture, 6, "halftime_finalised", 3, [1, 0]),
            row(fixture, 7, "status", 4, [1, 0]),
            row(fixture, 8, "game_finalised", 5, [1, 0]),
        ]
    }
    fn input(rows: &[serde_json::Value]) -> (Vec<u8>, String, ReplayConfig) {
        let mut raw = Vec::new();
        for row in rows {
            raw.extend(serde_json::to_vec(row).unwrap());
            raw.push(b'\n');
        }
        let digest = digest_bytes(&raw);
        let manifest = format!("{}  synthetic.ndjson\n", hex_digest(digest));
        let config = ReplayConfig {
            source: 7,
            first_seq: 2,
            ttl_ms: 300_000,
            archive_digest: digest,
            limits: ReplayLimits::default(),
        };
        (raw, manifest, config)
    }
    fn run(rows: &[serde_json::Value], store: &mut Store) -> ReplayOutput {
        let (raw, manifest, config) = input(rows);
        replay_bytes(
            &raw,
            manifest.as_bytes(),
            "synthetic.ndjson",
            &config,
            store,
        )
        .unwrap()
    }

    #[test]
    fn committed_observer_sees_each_prefix_before_future_rows() {
        let temp = Temp::new();
        let mut store = temp.store();
        let rows = fixture(1);
        let (raw, manifest, config) = input(&rows);
        let mut observed = Vec::new();
        let result = replay_bytes_with_observer(
            &raw,
            manifest.as_bytes(),
            "synthetic.ndjson",
            &config,
            &mut store,
            |store, reducer_config, event, state| {
                let committed = store
                    .projection(reducer_config.source, reducer_config.fixture)
                    .map_err(|_| ReplayError::Storage)?
                    .ok_or(ReplayError::Storage)?;
                assert_eq!(committed.cursor, event.key);
                assert_eq!(state.cursor, event.key.seq);
                assert_eq!(store.revisions(7, 1).unwrap().len(), observed.len() + 1);
                if event.key.seq < 6 {
                    assert!(state.ends.is_empty());
                }
                observed.push(event.key.seq);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(observed, (2..=8).collect::<Vec<_>>());
        let baseline_temp = Temp::new();
        assert_eq!(result.report, run(&rows, &mut baseline_temp.store()).report);
    }

    #[test]
    fn committed_observer_failure_stops_before_next_revision() {
        let temp = Temp::new();
        let mut store = temp.store();
        let (raw, manifest, config) = input(&fixture(1));
        let result = replay_bytes_with_observer(
            &raw,
            manifest.as_bytes(),
            "synthetic.ndjson",
            &config,
            &mut store,
            |_, _, event, _| {
                if event.key.seq == 5 {
                    Err(ReplayError::Acceptance)
                } else {
                    Ok(())
                }
            },
        );
        assert!(matches!(result, Err(ReplayError::Acceptance)));
        assert_eq!(store.projection(7, 1).unwrap().unwrap().cursor.seq, 5);
        assert_eq!(store.revisions(7, 1).unwrap().len(), 4);
    }

    #[test]
    fn committed_observer_does_not_repeat_identical_journal_effects() {
        let temp = Temp::new();
        let mut store = temp.store();
        let (raw, manifest, config) = input(&fixture(1));
        let mut calls = 0;
        let first = replay_bytes_with_observer(
            &raw,
            manifest.as_bytes(),
            "synthetic.ndjson",
            &config,
            &mut store,
            |_, _, _, _| {
                calls += 1;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(calls, 7);
        let second = replay_bytes_with_observer(
            &raw,
            manifest.as_bytes(),
            "synthetic.ndjson",
            &config,
            &mut store,
            |_, _, _, _| {
                calls += 1;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(calls, 7);
        assert_eq!(first.report, second.report);
    }

    #[test]
    fn safe_manifest_relative_prefix_is_supported_without_resolving_paths() {
        let hash = hex_digest([4; 32]);
        for entry in [
            "synthetic.ndjson",
            "nested/synthetic.ndjson",
            "nested/deeper/synthetic.ndjson",
        ] {
            for separator in ["  ", " *"] {
                let text = format!("{hash}{separator}{entry}\n");
                assert_eq!(
                    verify_manifest(text.as_bytes(), "synthetic.ndjson", [4; 32]),
                    Ok(())
                );
            }
        }
        for entry in [
            "/nested/synthetic.ndjson",
            "../synthetic.ndjson",
            "nested/../synthetic.ndjson",
            "./synthetic.ndjson",
            "nested//synthetic.ndjson",
            "nested\\synthetic.ndjson",
            "nested/\tsynthetic.ndjson",
        ] {
            let text = format!("{hash}  {entry}\n");
            assert_eq!(
                verify_manifest(text.as_bytes(), "synthetic.ndjson", [4; 32]),
                Err(ReplayError::Manifest)
            );
        }
        for entry in [
            format!("{}/synthetic.ndjson", "a".repeat(4096)),
            format!("{}synthetic.ndjson", "nested/".repeat(32)),
        ] {
            let text = format!("{hash}  {entry}\n");
            assert_eq!(
                verify_manifest(text.as_bytes(), "synthetic.ndjson", [4; 32]),
                Err(ReplayError::Manifest)
            );
        }
        let duplicate =
            format!("{hash}  nested/synthetic.ndjson\n{hash}  other/synthetic.ndjson\n");
        assert_eq!(
            verify_manifest(duplicate.as_bytes(), "synthetic.ndjson", [4; 32]),
            Err(ReplayError::Manifest)
        );
        let wrong = format!("{}  nested/synthetic.ndjson\n", hex_digest([5; 32]));
        assert_eq!(
            verify_manifest(wrong.as_bytes(), "synthetic.ndjson", [4; 32]),
            Err(ReplayError::Manifest)
        );
    }
    #[test]
    fn digest_and_manifest_are_checked_before_normalization() {
        let temp = Temp::new();
        let mut store = temp.store();
        let (raw, manifest, mut config) = input(&fixture(1));
        config.archive_digest = [0; 32];
        assert!(matches!(
            replay_bytes(
                &raw,
                manifest.as_bytes(),
                "synthetic.ndjson",
                &config,
                &mut store
            ),
            Err(ReplayError::Digest)
        ));
        assert!(store.revisions(7, 1).unwrap().is_empty());
        let (_, _, config) = input(&fixture(1));
        assert!(matches!(
            replay_bytes(
                &raw,
                b"bad manifest",
                "synthetic.ndjson",
                &config,
                &mut store
            ),
            Err(ReplayError::Manifest)
        ));
        assert!(store.revisions(7, 1).unwrap().is_empty());
    }
    #[test]
    fn global_birth_order_is_not_sorted_by_fixture() {
        let temp = Temp::new();
        let mut store = temp.store();
        let a = fixture(20);
        let b = fixture(10);
        let mut rows = Vec::new();
        for (a, b) in a.into_iter().zip(b) {
            rows.push(a);
            rows.push(b);
        }
        let result = run(&rows, &mut store);
        assert_eq!(
            result.birth_trace.iter().map(|b| b.0).collect::<Vec<_>>(),
            vec![20, 20, 10, 10]
        );
        let expected = json!([
            [20, "next-goal", 0, 1, 105, 5, 1, 0],
            [20, "equalizer", 2, 1, 105, 5, 1, 0],
            [10, "next-goal", 0, 1, 105, 5, 1, 0],
            [10, "equalizer", 2, 1, 105, 5, 1, 0]
        ]);
        assert_eq!(
            result.report.native.trace_sha256,
            hex_digest(digest_bytes(&serde_json::to_vec(&expected).unwrap()))
        );
    }
    #[test]
    fn witness_is_in_same_committed_revision_and_rebuild_is_identical() {
        let temp = Temp::new();
        let mut store = temp.store();
        let rows = fixture(1);
        let result = run(&rows, &mut store);
        let revisions = store.revisions(7, 1).unwrap();
        let end = decode_normalized(&revisions[4]).unwrap();
        let witness = end.witness.unwrap();
        assert_eq!((witness.end_seq, witness.through_seq), (6, 6));
        assert_eq!(witness.corrected_score, [1, 0]);
        assert_eq!(revisions.len(), rows.len());
        let original = store.projection(7, 1).unwrap().unwrap();
        let config = result.states[&1].config.clone();
        store
            .rebuild_projection(7, 1, |previous, event| {
                reduce(previous, event, &config).map_err(|_| "reducer refused".into())
            })
            .unwrap();
        assert_eq!(store.projection(7, 1).unwrap().unwrap(), original);
        assert_eq!(result.report.aggregates.validated_witnesses, 2);
    }
    #[test]
    fn repeated_end_does_not_replace_first_witness() {
        let temp = Temp::new();
        let mut store = temp.store();
        let mut rows = fixture(1);
        rows.push(row(1, 9, "game_finalised", 5, [1, 0]));
        let result = run(&rows, &mut store);
        assert_eq!(result.states[&1].ends[&2].first_seq, 8);
        assert!(
            decode_normalized(store.revisions(7, 1).unwrap().last().unwrap())
                .unwrap()
                .witness
                .is_none()
        );
    }
    #[test]
    fn unsupported_and_gap_leave_durable_fault_then_fail_safely() {
        for gap in [false, true] {
            let temp = Temp::new();
            let mut store = temp.store();
            let mut rows = fixture(1);
            if gap {
                rows.remove(2);
            } else {
                rows[3]["Action"] = json!("opaque_action");
            }
            let (raw, manifest, config) = input(&rows);
            let error = replay_bytes(
                &raw,
                manifest.as_bytes(),
                "synthetic.ndjson",
                &config,
                &mut store,
            )
            .err()
            .unwrap();
            assert_eq!(error, ReplayError::History);
            let state = decode_projection(
                &store.projection(7, 1).unwrap().unwrap(),
                &ReducerConfig {
                    source: 7,
                    fixture: 1,
                    archive_digest: config.archive_digest,
                    first_seq: 2,
                    ttl_ms: 300_000,
                },
            )
            .unwrap();
            assert!(state.fault.is_some());
            assert_eq!(error.to_string(), "native replay refused: History");
        }
    }
    #[test]
    fn malformed_and_oversized_input_have_fixed_errors() {
        let temp = Temp::new();
        let mut store = temp.store();
        let mut rows = fixture(1);
        rows[0]["Seq"] = json!(1.5);
        let (raw, manifest, config) = input(&rows);
        assert_eq!(
            replay_bytes(
                &raw,
                manifest.as_bytes(),
                "synthetic.ndjson",
                &config,
                &mut store
            )
            .err(),
            Some(ReplayError::Envelope)
        );
        let (raw, manifest, mut config) = input(&fixture(1));
        config.limits.max_row_bytes = 8;
        assert_eq!(
            replay_bytes(
                &raw,
                manifest.as_bytes(),
                "synthetic.ndjson",
                &config,
                &mut store
            )
            .err(),
            Some(ReplayError::Limit)
        );
    }
    #[test]
    fn same_key_conflict_latches_source_without_overwriting_event() {
        let temp = Temp::new();
        let mut store = temp.store();
        let mut rows = fixture(1);
        let mut conflict = rows[3].clone();
        conflict["Ts"] = json!(9999);
        rows.insert(4, conflict);
        let (raw, manifest, config) = input(&rows);
        assert_eq!(
            replay_bytes(
                &raw,
                manifest.as_bytes(),
                "synthetic.ndjson",
                &config,
                &mut store
            )
            .err(),
            Some(ReplayError::Conflict)
        );
        assert!(store.source_fault(7, 1).unwrap().is_some());
        assert_eq!(store.revisions(7, 1).unwrap().len(), 4);
    }
    #[test]
    fn acceptance_rejects_trace_mismatch_reject_all_and_unknown_finality() {
        let temp = Temp::new();
        let mut store = temp.store();
        let result = run(&fixture(1), &mut store);
        let expect = ReplayExpectations {
            schema: EXPECT_SCHEMA.into(),
            ttl_ms: 300_000,
            native_archive_sha256: result.report.native_archive_sha256.clone(),
            native: result.report.native.clone(),
            reliability: result.report.reliability.clone(),
            policy: "synthetic".into(),
            public: None,
        };
        check_acceptance(&result.report, &expect).unwrap();
        assert_eq!(
            result
                .report
                .aggregates
                .markets_with_surviving_settlement_prefix,
            2
        );
        let mut forged = result.report.clone();
        forged.aggregates.markets_with_surviving_settlement_prefix = 0;
        assert_eq!(
            check_acceptance(&forged, &expect),
            Err(ReplayError::Coverage)
        );
        let mut changed = expect.clone();
        changed.native.trace_sha256 = "00".repeat(32);
        assert_eq!(
            check_acceptance(&result.report, &changed),
            Err(ReplayError::Acceptance)
        );
        let mut report = result.report.clone();
        report.native.admitted = 0;
        let mut changed = expect.clone();
        changed.native = report.native.clone();
        assert_eq!(
            check_acceptance(&report, &changed),
            Err(ReplayError::Acceptance)
        );
        let mut report = result.report.clone();
        report.aggregates.validated_witnesses = 0;
        assert_eq!(
            check_acceptance(&report, &expect),
            Err(ReplayError::Coverage)
        );
    }
    #[test]
    fn explicit_end_coverage_requires_both_period_end_actions() {
        let temp = Temp::new();
        let mut store = temp.store();
        let mut rows = fixture(1)[..4].to_vec();
        rows.push(row(1, 6, "game_finalised", 5, [1, 0]));
        let result = run(&rows, &mut store);
        assert_eq!(result.report.native.fixtures_with_explicit_ends, 0);
    }
    #[test]
    fn later_goal_correction_removes_surviving_settlement_prefix() {
        let temp = Temp::new();
        let mut store = temp.store();
        let mut rows = fixture(1);
        let mut correction = row(1, 9, "action_discarded", 2, [0, 0]);
        correction["Id"] = json!(105);
        rows.push(correction);
        let result = run(&rows, &mut store);
        assert_eq!(result.report.aggregates.history_faults, 0);
        assert_eq!(result.report.aggregates.validated_witnesses, 0);
        assert_eq!(
            result
                .report
                .aggregates
                .markets_with_surviving_settlement_prefix,
            0
        );
        assert_eq!(result.report.aggregates.eligible_to_settle, 0);
    }
    #[test]
    fn post_end_disconnect_preserves_witnessed_prefix_without_final_eligibility() {
        let temp = Temp::new();
        let mut store = temp.store();
        let mut rows = fixture(1);
        rows.push(row(1, 9, "disconnected", 5, [1, 0]));
        let result = run(&rows, &mut store);
        assert_eq!(result.report.reliability.healthy, 0);
        assert_eq!(result.report.aggregates.eligible_to_settle, 0);
        assert_eq!(result.report.aggregates.fixtures_with_validated_game_end, 1);
        let expect = ReplayExpectations {
            schema: EXPECT_SCHEMA.into(),
            ttl_ms: 300_000,
            native_archive_sha256: result.report.native_archive_sha256.clone(),
            native: result.report.native.clone(),
            reliability: result.report.reliability.clone(),
            policy: "strict causal-prefix settlement".into(),
            public: None,
        };
        check_acceptance(&result.report, &expect).unwrap();
    }
    #[test]
    fn accepted_runtime_contract_keeps_unknown_fixture_paused() {
        let temp = Temp::new();
        let mut store = temp.store();
        let mut rows = fixture(1);
        let mut unknown = fixture(2);
        let mut suspend = row(2, 6, "suspend", 2, [1, 0]);
        suspend["Data"] = json!({});
        for later in &mut unknown[4..] {
            later["Seq"] = json!(later["Seq"].as_u64().unwrap() + 1);
        }
        unknown.insert(4, suspend);
        rows.extend(unknown);
        let result = run(&rows, &mut store);
        assert!(!result.states[&2].healthy());
        assert!(result.states[&2]
            .markets
            .iter()
            .all(|m| !m.eligible_to_settle));
        assert_eq!(result.report.aggregates.fixtures_with_validated_game_end, 1);
        let expect = ReplayExpectations {
            schema: EXPECT_SCHEMA.into(),
            ttl_ms: 300_000,
            native_archive_sha256: result.report.native_archive_sha256.clone(),
            native: result.report.native.clone(),
            reliability: result.report.reliability.clone(),
            policy: "strict reliability; separate opportunity model".into(),
            public: None,
        };
        check_acceptance(&result.report, &expect).unwrap();
        let mut forged = result.report.clone();
        forged.aggregates.markets_with_surviving_settlement_prefix = 0;
        assert_eq!(
            check_acceptance(&forged, &expect),
            Err(ReplayError::Coverage)
        );
    }
    #[test]
    fn report_is_aggregate_only_and_tracked_writes_require_explicit_mode() {
        let temp = Temp::new();
        let mut store = temp.store();
        let result = run(&fixture(987654321), &mut store);
        let bytes = serde_json::to_vec(&result.report).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(!text.contains("987654321"));
        assert!(!text.contains("FixtureId"));
        assert!(!text.contains("birth_trace"));
        std::fs::create_dir(temp.0.join("reports")).unwrap();
        let path = temp.0.join("reports/native.json");
        assert_eq!(
            write_report(&path, &temp.0, &result.report, false),
            Err(ReplayError::ReportPolicy)
        );
        assert!(!path.exists());
        write_report(&path, &temp.0, &result.report, true).unwrap();
        assert_eq!(
            serde_json::from_slice::<ReplayReport>(&std::fs::read(path).unwrap()).unwrap(),
            result.report
        );
    }
    #[test]
    fn absence_of_end_confirmation_is_local_schema_but_false_is_not_finality() {
        for confirmed in [None, Some(false)] {
            let temp = Temp::new();
            let mut store = temp.store();
            let mut rows = fixture(1);
            for index in [4, 6] {
                let row = &mut rows[index];
                if let Some(confirmed) = confirmed {
                    row["Confirmed"] = json!(confirmed);
                } else {
                    row.as_object_mut().unwrap().remove("Confirmed");
                }
            }
            let result = run(&rows, &mut store);
            assert_eq!(
                result.report.aggregates.validated_witnesses,
                if confirmed.is_none() { 2 } else { 0 }
            );
        }
    }
    #[test]
    fn duplicate_manifest_entries_and_ambiguous_json_are_refused() {
        let temp = Temp::new();
        let mut store = temp.store();
        let (raw, manifest, config) = input(&fixture(1));
        let duplicate = format!("{manifest}{manifest}");
        assert_eq!(
            replay_bytes(
                &raw,
                duplicate.as_bytes(),
                "synthetic.ndjson",
                &config,
                &mut store
            )
            .err(),
            Some(ReplayError::Manifest)
        );
        assert_eq!(
            unique_json(br#"{"FixtureId":1,"FixtureId":2}"#).err(),
            Some(ReplayError::Envelope)
        );
        assert_eq!(
            unique_json(br#"{"Stats":{"1":0,"1":1}}"#).err(),
            Some(ReplayError::Envelope)
        );
    }
    #[test]
    fn report_guard_follows_target_repository_even_from_another_cwd() {
        let repository = Temp::new();
        let caller = Temp::new();
        std::fs::create_dir(repository.0.join(".git")).unwrap();
        std::fs::create_dir(repository.0.join("reports")).unwrap();
        let mut store = caller.store();
        let result = run(&fixture(1), &mut store);
        let target = repository.0.join("reports/native.json");
        assert_eq!(
            write_report(&target, &caller.0, &result.report, false),
            Err(ReplayError::ReportPolicy)
        );
        assert!(!target.exists());
    }
    #[test]
    fn maximum_acceptance_fields_refuse_without_unsigned_overflow() {
        let temp = Temp::new();
        let mut store = temp.store();
        let mut report = run(&fixture(1), &mut store).report;
        report.native.next_goal = u64::MAX;
        report.native.equalizer = 1;
        report.native.admitted = 1;
        let expect = ReplayExpectations {
            schema: EXPECT_SCHEMA.into(),
            ttl_ms: 300_000,
            native_archive_sha256: report.native_archive_sha256.clone(),
            native: report.native.clone(),
            reliability: report.reliability.clone(),
            policy: "synthetic".into(),
            public: None,
        };
        assert_eq!(
            check_acceptance(&report, &expect),
            Err(ReplayError::Acceptance)
        );
    }
    #[test]
    fn identical_archive_replay_reuses_exact_journal_and_global_trace() {
        let temp = Temp::new();
        let mut store = temp.store();
        let rows = fixture(1);
        let first = run(&rows, &mut store);
        let second = run(&rows, &mut store);
        assert_eq!(first.report, second.report);
        assert_eq!(first.projections, second.projections);
        assert_eq!(store.revisions(7, 1).unwrap().len(), rows.len());
    }
    #[test]
    fn cli_bad_flags_fail_before_any_input_io() {
        for args in [
            vec![],
            vec!["public"],
            vec!["native-replay"],
            vec!["native-replay", "--unknown", "synthetic"],
            vec![
                "native-replay",
                "--archive",
                "synthetic",
                "--archive",
                "synthetic",
            ],
        ] {
            assert_eq!(
                run_cli(args.into_iter().map(OsString::from)).err(),
                Some(ReplayError::Arguments)
            );
        }
    }
}
