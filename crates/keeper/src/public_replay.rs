//! Public facts reconstructed as explicitly modeled feed revisions. No I/O or chain effects.
use crate::{
    events::{
        advance_prefix, encode_revision, ActionV1, ClockV1, EndActionV1, InertKindV1,
        LocalFinalityWitnessV1, RevisionV1, StatsEvidenceV1,
    },
    reducer::{
        decode_projection, reduce, AdmissionCountersV1, DesiredSourceV1, PendingOutcomeV1,
        ReducerConfig,
    },
    store::{digest_bytes, Projection},
};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, fmt};
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;
pub const MAX_CATALOG_ITEMS: usize = 100;
pub const MAX_REVISIONS: usize = 4096;
pub type Result<T> = std::result::Result<T, PublicReplayError>;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicReplayError {
    Schema,
    Limit,
    Date,
    Path,
    Digest,
    Manifest,
    History,
    Acceptance,
    Time,
}
impl fmt::Display for PublicReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "public reconstruction refused: {self:?}")
    }
}
impl std::error::Error for PublicReplayError {}
fn digest_hex(b: &[u8]) -> String {
    digest_bytes(b).iter().map(|x| format!("{x:02x}")).collect()
}
fn valid_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|x| x.is_ascii_digit() || (b'a'..=b'f').contains(&x))
}
fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.bytes()
            .all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == b'-')
}
fn valid_side(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.trim() == s && !s.chars().any(char::is_control)
}
/// These are curated provenance references only. This module never fetches a URL.
/// Limit the admitted syntax to an unambiguous DNS-host HTTPS URL without
/// authentication, query/fragment data, percent escapes or traversal components.
fn valid_source_url(s: &str) -> bool {
    if s.len() > 2048
        || !s.is_ascii()
        || s.bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
        || s.bytes()
            .any(|b| matches!(b, b'@' | b'?' | b'#' | b'%' | b'\\'))
    {
        return false;
    }
    let Some(rest) = s.strip_prefix("https://") else {
        return false;
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let labels: Vec<_> = host.split('.').collect();
    if host.len() > 253
        || labels.len() < 2
        || labels.iter().any(|label| {
            label.is_empty()
                || label.len() > 63
                || !label.as_bytes()[0].is_ascii_alphanumeric()
                || !label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
    {
        return false;
    }
    let tld = labels.last().unwrap();
    if tld.len() < 2
        || !tld.bytes().all(|b| b.is_ascii_lowercase())
        || matches!(
            *tld,
            "localhost" | "local" | "internal" | "invalid" | "test" | "example" | "onion"
        )
    {
        return false;
    }
    path.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:/".contains(&b))
        && !path
            .split('/')
            .any(|component| matches!(component, "." | ".."))
}
fn minute_ms(s: &str) -> Option<u64> {
    fn number(s: &str, max: u64) -> Option<u64> {
        if s.is_empty() || s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n = s.parse::<u64>().ok()?;
        (n <= max).then_some(n)
    }
    if s.len() > 6 {
        return None;
    }
    let (minute, added) = s.split_once('+').map_or((s, None), |(m, a)| (m, Some(a)));
    let m = number(minute, 120)?;
    let k = added.map_or(Some(0), |a| number(a, 15))?;
    (m + k).checked_mul(60_000)
}
fn date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !b
            .iter()
            .enumerate()
            .all(|(i, x)| i == 4 || i == 7 || x.is_ascii_digit())
    {
        return false;
    }
    let y = s[..4].parse::<u32>().unwrap();
    let m = s[5..7].parse::<u32>().unwrap();
    let d = s[8..].parse::<u32>().unwrap();
    let max = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 0,
    };
    y >= 2026 && d > 0 && d <= max
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub schema: String,
    pub items: Vec<CatalogItem>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogItem {
    pub match_id: String,
    pub date: String,
    pub sides: [String; 2],
    pub manifest: String,
    pub sha256: String,
}
impl Catalog {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_MANIFEST_BYTES * MAX_CATALOG_ITEMS {
            return Err(PublicReplayError::Limit);
        }
        let c: Self = serde_json::from_slice(bytes).map_err(|_| PublicReplayError::Schema)?;
        if c.schema != "fp005-public-catalog-v1"
            || c.items.is_empty()
            || c.items.len() > MAX_CATALOG_ITEMS
        {
            return Err(PublicReplayError::Limit);
        }
        let mut ids = BTreeSet::new();
        for i in &c.items {
            i.validate()?;
            if !ids.insert(&i.match_id) {
                return Err(PublicReplayError::Manifest);
            }
        }
        Ok(c)
    }
    pub fn item(&self, id: &str) -> Result<&CatalogItem> {
        self.items
            .iter()
            .find(|i| i.match_id == id)
            .ok_or(PublicReplayError::Manifest)
    }
}
impl CatalogItem {
    fn validate(&self) -> Result<()> {
        if !date(&self.date) {
            return Err(PublicReplayError::Date);
        }
        if !valid_id(&self.match_id)
            || !self.sides.iter().all(|s| valid_side(s))
            || self.sides[0].eq_ignore_ascii_case(&self.sides[1])
            || !valid_digest(&self.sha256)
        {
            return Err(PublicReplayError::Manifest);
        }
        if self.manifest != format!("reconstructions/{}.json", self.match_id) {
            return Err(PublicReplayError::Path);
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrimarySource {
    pub url: String,
    pub accessed: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalFact {
    pub action_id: u64,
    pub side: u8,
    pub minute: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Facts {
    pub starting_score: [u32; 2],
    pub goals: Vec<GoalFact>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policies {
    pub clock: String,
    pub transport: String,
    pub confirmation: String,
    pub reliability: String,
    pub end_witness: String,
    pub minute_conflict: String,
    pub rights: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelRow {
    pub seq: u64,
    pub action_id: u64,
    pub clock_ms: u64,
    pub status_id: u8,
    pub action: ActionV1,
    pub scoring_side: Option<u8>,
    pub confirmed: bool,
    pub attach_witness: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestDocument {
    schema: String,
    match_id: String,
    date: String,
    sides: [String; 2],
    source: u8,
    first_seq: u64,
    ttl_ms: u64,
    sources: Vec<PrimarySource>,
    facts: Facts,
    facts_sha256: String,
    policies: Policies,
    rows: Vec<ModelRow>,
}
#[derive(Debug, Clone)]
pub struct Manifest {
    document: ManifestDocument,
    admitted_archive_digest: [u8; 32],
    pub match_id: String,
    pub archive_digest: [u8; 32],
}
impl Manifest {
    pub fn from_bytes(bytes: &[u8], item: &CatalogItem) -> Result<Self> {
        item.validate()?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(PublicReplayError::Limit);
        }
        if digest_hex(bytes) != item.sha256 {
            return Err(PublicReplayError::Digest);
        }
        let d: ManifestDocument =
            serde_json::from_slice(bytes).map_err(|_| PublicReplayError::Schema)?;
        if d.schema != "fp005-public-reconstruction-v1"
            || d.match_id != item.match_id
            || d.date != item.date
            || d.sides != item.sides
            || d.source != 7
            || d.first_seq != 1
            || d.ttl_ms != 300000
        {
            return Err(PublicReplayError::Manifest);
        }
        if d.sources.len() != 2
            || !d
                .sources
                .iter()
                .all(|s| date(&s.accessed) && valid_source_url(&s.url))
            || d.sources[0].url == d.sources[1].url
        {
            return Err(PublicReplayError::Manifest);
        }
        if digest_hex(&serde_json::to_vec(&d.facts).map_err(|_| PublicReplayError::Schema)?)
            != d.facts_sha256
        {
            return Err(PublicReplayError::Digest);
        }
        if !d.policies.clock.starts_with("model ")
            || d.policies.clock.len() > 512
            || !matches!(d.policies.transport.as_str(),
                "model elapsed clock_ms; no compression"
                | "model ttl-preserving accelerated delivery v1")
            || d.policies.confirmation != "model confirmed true"
            || d.policies.reliability != "model explicit reliable true"
            || d.policies.end_witness != "model local prefix witness; not provider finality"
            || d.policies.minute_conflict.is_empty()
            || d.policies.rights.is_empty()
        {
            return Err(PublicReplayError::Manifest);
        }
        if d.rows.is_empty() || d.rows.len() > MAX_REVISIONS {
            return Err(PublicReplayError::Limit);
        }
        let mut goals = Vec::new();
        let mut clock = 0;
        for (n, r) in d.rows.iter().enumerate() {
            if r.seq != n as u64 + 1
                || r.clock_ms < clock
                || r.clock_ms > 135 * 60_000
                || (r.status_id == 1 && r.clock_ms != 0)
                || (r.status_id == 2 && r.clock_ms > 60 * 60_000)
                || (matches!(r.status_id, 3 | 4) && r.clock_ms < 45 * 60_000)
                || (r.status_id == 5 && r.clock_ms < 90 * 60_000)
                || !r.confirmed
                || !matches!(r.status_id, 1..=5)
            {
                return Err(PublicReplayError::Manifest);
            }
            clock = r.clock_ms;
            match &r.action {
                ActionV1::Goal => {
                    let side = r.scoring_side.ok_or(PublicReplayError::Manifest)?;
                    if !matches!(side, 1 | 2) || r.status_id != 4 || r.attach_witness {
                        return Err(PublicReplayError::Manifest);
                    }
                    goals.push((r.action_id, side, r.clock_ms));
                }
                ActionV1::Connected
                | ActionV1::Status
                | ActionV1::Suspend {
                    reliable: Some(true),
                }
                | ActionV1::Inert(InertKindV1::Shot)
                | ActionV1::HalfTimeFinalised
                | ActionV1::GameFinalised => {
                    if r.scoring_side.is_some() {
                        return Err(PublicReplayError::Manifest);
                    }
                }
                _ => return Err(PublicReplayError::Manifest),
            }
            if r.attach_witness
                && !matches!(
                    r.action,
                    ActionV1::HalfTimeFinalised | ActionV1::GameFinalised
                )
            {
                return Err(PublicReplayError::Manifest);
            }
        }
        if goals.len() != d.facts.goals.len() {
            return Err(PublicReplayError::Manifest);
        }
        for ((id, side, ms), f) in goals.iter().zip(&d.facts.goals) {
            let ms_from_fact = minute_ms(&f.minute).ok_or(PublicReplayError::Manifest)?;
            if *id != f.action_id || *side != f.side || *ms != ms_from_fact {
                return Err(PublicReplayError::Manifest);
            }
        }
        Ok(Self {
            match_id: d.match_id.clone(),
            archive_digest: digest_bytes(bytes),
            admitted_archive_digest: digest_bytes(bytes),
            document: d,
        })
    }
    /// Preserve the parsed admission even when legacy public display fields
    /// have been changed. A control request cannot relabel the source.
    pub fn control_binding(&self) -> Result<(&str, [u8; 32])> {
        if self.match_id != self.document.match_id
            || self.archive_digest != self.admitted_archive_digest
        {
            return Err(PublicReplayError::Manifest);
        }
        Ok((&self.document.match_id, self.admitted_archive_digest))
    }
    pub fn config(&self, fixture: u64) -> ReducerConfig {
        ReducerConfig {
            source: 7,
            fixture,
            archive_digest: self.archive_digest,
            first_seq: 1,
            ttl_ms: 300000,
        }
    }
    pub fn transport_policy(&self) -> &str { &self.document.policies.transport }
    pub fn rows(&self) -> &[ModelRow] {
        &self.document.rows
    }
    /// Delivery is an admitted source policy; football clocks and TTL stay intact.
    /// Native chain time, finality and transaction deadlines are never scaled.
    fn delivery_schedule(&self) -> Result<Vec<u64>> {
        self.control_binding()?;
        if self.document.policies.transport == "model elapsed clock_ms; no compression" {
            return Ok(self.rows().iter().map(|row| row.clock_ms).collect());
        }
        let ttl = self.document.ttl_ms;
        let mut first = BTreeMap::<u64, (u64, u64)>::new();
        let mut previous_clock = 0;
        let mut delivery = 0u64;
        let mut result = Vec::with_capacity(self.rows().len());
        for row in self.rows() {
            if row.clock_ms != previous_clock {
                delivery = delivery.checked_add(1_000).ok_or(PublicReplayError::Time)?;
            }
            for &(model_first, delivered_first) in first.values() {
                let age = row.clock_ms.checked_sub(model_first).ok_or(PublicReplayError::Time)?;
                if age > ttl {
                    delivery = delivery.max(delivered_first.checked_add(ttl)
                        .and_then(|value| value.checked_add(1_000))
                        .ok_or(PublicReplayError::Time)?);
                }
            }
            for &(model_first, delivered_first) in first.values() {
                let original_stale = row.clock_ms.checked_sub(model_first)
                    .ok_or(PublicReplayError::Time)? > ttl;
                let delivered_stale = delivery.checked_sub(delivered_first)
                    .ok_or(PublicReplayError::Time)? > ttl;
                if original_stale != delivered_stale { return Err(PublicReplayError::Time); }
            }
            if matches!(row.action, ActionV1::Goal) {
                first.entry(row.action_id).or_insert((row.clock_ms, delivery));
            }
            previous_clock = row.clock_ms;
            result.push(delivery);
        }
        Ok(result)
    }
    /// The existing full runner uses the exact same causal delivery calculation.
    pub fn delivery_elapsed_ms(&self, modeled_clock_ms: u64) -> Result<u64> {
        let schedule = self.delivery_schedule()?;
        self.rows().iter().zip(schedule).find(|(row, _)| row.clock_ms == modeled_clock_ms)
            .map(|(_, elapsed)| elapsed).ok_or(PublicReplayError::Time)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct PlaybackSchedule {
    pub start_ms: u64,
    pub observed_ms: u64,
}
/// The unbounded observation is for offline reconstruction, never a live clock claim.
impl Default for PlaybackSchedule {
    fn default() -> Self {
        Self {
            start_ms: 0,
            observed_ms: u64::MAX,
        }
    }
}
#[derive(Debug, Clone)]
pub struct PublicPreview {
    pub match_id: String,
    pub revisions: Vec<RevisionV1>,
    pub config: ReducerConfig,
    pub projection: Projection,
    pub state: DesiredSourceV1,
}
/// Rebuild the same causal timeline under an immutable schedule; resuming must reuse it.
/// The admitted delivery schedule preserves modeled clocks and every goal TTL predicate.
/// Football clocks never advance because wall time elapsed.
pub fn materialize(
    manifest: &Manifest,
    fixture: u64,
    schedule: PlaybackSchedule,
) -> Result<Vec<RevisionV1>> {
    Ok(build(manifest, fixture, schedule, manifest.rows().len() as u64)?.revisions)
}
pub fn replay_preview(manifest: &Manifest, fixture: u64) -> Result<PublicPreview> {
    build(
        manifest,
        fixture,
        PlaybackSchedule::default(),
        manifest.rows().len() as u64,
    )
}
/// Materialize only an admitted prefix. The caller retains schedule and emitted cursor.
pub fn materialize_prefix(
    manifest: &Manifest,
    fixture: u64,
    schedule: PlaybackSchedule,
    through_seq: u64,
) -> Result<Vec<RevisionV1>> {
    Ok(preview_prefix(manifest, fixture, schedule, through_seq)?.revisions)
}
/// The same causal model for server-side account prefetch. This returns no
/// observed chain state or signing authority and performs no I/O.
pub fn preview_prefix(
    manifest: &Manifest,
    fixture: u64,
    schedule: PlaybackSchedule,
    through_seq: u64,
) -> Result<PublicPreview> {
    manifest.control_binding()?;
    build(manifest, fixture, schedule, through_seq)
}
fn build(
    m: &Manifest,
    fixture: u64,
    s: PlaybackSchedule,
    through_seq: u64,
) -> Result<PublicPreview> {
    if fixture < (1 << 63) || through_seq == 0 || through_seq > m.rows().len() as u64 {
        return Err(PublicReplayError::Manifest);
    }
    let config = m.config(fixture);
    let mut previous: Option<Projection> = None;
    let mut revisions = Vec::new();
    let mut score = m.document.facts.starting_score;
    let delivery_schedule = m.delivery_schedule()?;
    for (row, delivered_ms) in m.rows().iter().zip(delivery_schedule).take(through_seq as usize) {
        let ts = s
            .start_ms
            .checked_add(delivered_ms)
            .ok_or(PublicReplayError::Time)?;
        if ts > s.observed_ms {
            return Err(PublicReplayError::Time);
        }
        if matches!(row.action, ActionV1::Goal) {
            let side = row.scoring_side.ok_or(PublicReplayError::Manifest)?;
            score[usize::from(side - 1)] = score[usize::from(side - 1)]
                .checked_add(1)
                .ok_or(PublicReplayError::History)?;
        }
        let mut r = RevisionV1 {
            version: 1,
            source: 7,
            fixture,
            seq: row.seq,
            action_id: row.action_id,
            ts,
            clock: Some(ClockV1 {
                milliseconds: row.clock_ms,
                running: Some(false),
            }),
            status_id: Some(row.status_id),
            confirmed: Some(row.confirmed),
            scoring_side: row.scoring_side,
            stats: StatsEvidenceV1::Full {
                side1: score[0],
                side2: score[1],
            },
            action: row.action.clone(),
            witness: None,
        };
        if row.attach_witness {
            let prior = decode_projection(
                previous.as_ref().ok_or(PublicReplayError::History)?,
                &config,
            )
            .map_err(|_| PublicReplayError::History)?;
            let (period, end_action) = match r.action {
                ActionV1::HalfTimeFinalised => (1, EndActionV1::HalfTimeFinalised),
                ActionV1::GameFinalised => (2, EndActionV1::GameFinalised),
                _ => return Err(PublicReplayError::Manifest),
            };
            r.witness = Some(LocalFinalityWitnessV1 {
                version: 1,
                source: 7,
                fixture,
                period,
                archive_digest: config.archive_digest,
                end_action,
                end_seq: r.seq,
                through_seq: r.seq,
                corrected_score: prior.corrected_score(),
                prefix_digest: advance_prefix(prior.prefix_digest, &r)
                    .map_err(|_| PublicReplayError::History)?,
            });
        }
        let normalized = encode_revision(&r).map_err(|_| PublicReplayError::History)?;
        let effects = reduce(previous.as_ref(), &normalized, &config)
            .map_err(|_| PublicReplayError::History)?;
        if !effects.intents.is_empty() || !effects.quarantine.is_empty() {
            return Err(PublicReplayError::History);
        }
        previous = Some(Projection {
            cursor: normalized.key,
            digest: digest_bytes(&effects.projection),
            bytes: effects.projection,
        });
        revisions.push(r);
    }
    let projection = previous.ok_or(PublicReplayError::History)?;
    let state = decode_projection(&projection, &config).map_err(|_| PublicReplayError::History)?;
    Ok(PublicPreview {
        match_id: m.match_id.clone(),
        revisions,
        config,
        projection,
        state,
    })
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedBirth {
    pub predicate: String,
    pub side: u8,
    pub period: u8,
    pub action_id: u64,
    pub seq: u64,
    pub score: [u32; 2],
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedOutcome {
    pub index: u8,
    pub reference_seq: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expectations {
    pub schema: String,
    pub match_id: String,
    pub manifest_sha256: String,
    pub canonical_fixture: u64,
    pub canonical_prefix_digest: String,
    pub canonical_projection_digest: String,
    pub evidence_class: String,
    pub n: u64,
    pub rows: usize,
    pub goals: usize,
    pub witnesses: usize,
    pub final_score: [u32; 2],
    pub counters: AdmissionCountersV1,
    pub births: Vec<ExpectedBirth>,
    pub outcomes: Vec<ExpectedOutcome>,
}
impl Expectations {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(PublicReplayError::Limit);
        }
        let e: Self = serde_json::from_slice(bytes).map_err(|_| PublicReplayError::Schema)?;
        if e.schema != "fp005-public-replay-expectations-v1"
            || e.evidence_class != "model"
            || e.n != 1
            || !valid_digest(&e.manifest_sha256)
            || e.canonical_fixture != 1 << 63
            || !valid_digest(&e.canonical_prefix_digest)
            || !valid_digest(&e.canonical_projection_digest)
            || e.births.len() > MAX_REVISIONS
            || e.outcomes.len() != e.births.len()
        {
            return Err(PublicReplayError::Acceptance);
        }
        Ok(e)
    }
    pub fn check(&self, p: &PublicPreview) -> Result<()> {
        let st = &p.state;
        // Check the report against its actual committed feed using the single reducer owner.
        let mut previous: Option<Projection> = None;
        for r in &p.revisions {
            let event = encode_revision(r).map_err(|_| PublicReplayError::Acceptance)?;
            let effects = reduce(previous.as_ref(), &event, &p.config)
                .map_err(|_| PublicReplayError::Acceptance)?;
            previous = Some(Projection {
                cursor: event.key,
                digest: digest_bytes(&effects.projection),
                bytes: effects.projection,
            });
        }
        let rebuilt = previous.ok_or(PublicReplayError::Acceptance)?;
        if rebuilt != p.projection
            || decode_projection(&rebuilt, &p.config).map_err(|_| PublicReplayError::Acceptance)?
                != *st
        {
            return Err(PublicReplayError::Acceptance);
        }
        if p.config.fixture == self.canonical_fixture
            && (self.canonical_prefix_digest != digest_hex_from_array(st.prefix_digest)
                || self.canonical_projection_digest != digest_hex_from_array(p.projection.digest))
        {
            return Err(PublicReplayError::Acceptance);
        }
        if self.match_id != p.match_id
            || self.manifest_sha256 != digest_hex_from_array(p.config.archive_digest)
            || p.revisions.len() != self.rows
            || st.goals.len() != self.goals
            || st.ends.values().filter(|e| e.validated).count() != self.witnesses
            || st.corrected_score() != self.final_score
            || st.counters != self.counters
            || st.birth_trace.len() != self.births.len()
            || st.markets.len() != self.outcomes.len()
            || !st.healthy()
        {
            return Err(PublicReplayError::Acceptance);
        }
        for (a, b) in st.birth_trace.iter().zip(&self.births) {
            if (a.1.as_str(), a.2, a.3, a.4, a.5, [a.6, a.7])
                != (
                    b.predicate.as_str(),
                    b.side,
                    b.period,
                    b.action_id,
                    b.seq,
                    b.score,
                )
            {
                return Err(PublicReplayError::Acceptance);
            }
        }
        for (a, b) in st.markets.iter().zip(&self.outcomes) {
            if !a.eligible_to_settle
                || a.pending
                    != (PendingOutcomeV1::Winner {
                        index: b.index,
                        reference_seq: b.reference_seq,
                    })
            {
                return Err(PublicReplayError::Acceptance);
            }
        }
        Ok(())
    }
}
fn digest_hex_from_array(d: [u8; 32]) -> String {
    d.iter().map(|x| format!("{x:02x}")).collect()
}

// BEGIN FP005 APPROVED PUBLIC ARTIFACT CLOSURE.
const APPROVED_CATALOG: &[u8] = include_bytes!("../../../research/fp005/catalog.json");
const APPROVED_MANIFEST: &[u8] =
    include_bytes!("../../../research/fp005/reconstructions/england-argentina-2026.json");
const APPROVED_CATALOG_SHA256: &str = "2a323aa36b97b448e5569b0bf545f61ff3af0d5f3743fd1615dc802fece9aea8";
const APPROVED_MATCH: &str = "england-argentina-2026";
const APPROVED_MANIFEST_SHA256: &str =
    "1793590b8a8462841f37b8e55dadcb58aa58696f8d700c3f870a213b8d8b2c89";

/// Curator-approved repository artifacts; this is not Store or cache admission.
/// No Deserialize, public fields, mutable accessor or caller CatalogItem proof.
pub struct ApprovedPublicArtifacts {
    manifest: Manifest,
}

impl ApprovedPublicArtifacts {
    /// The existing curator's repository bytes are the only production producer.
    pub fn repository() -> Result<Self> {
        Self::from_exact_bytes(APPROVED_CATALOG, APPROVED_MANIFEST)
    }

    /// Validate a supplied copy against the exact accepted artifact closure.
    /// Byte equality precedes parsing; URLs, rights and recomputed hashes alone
    /// never confer approval. No file access or network is performed here.
    pub fn from_exact_bytes(catalog: &[u8], manifest: &[u8]) -> Result<Self> {
        if catalog != APPROVED_CATALOG
            || manifest != APPROVED_MANIFEST
            || digest_hex(catalog) != APPROVED_CATALOG_SHA256
        {
            return Err(PublicReplayError::Acceptance);
        }
        let catalog = Catalog::from_bytes(catalog)?;
        if catalog.items.len() != 1 {
            return Err(PublicReplayError::Acceptance);
        }
        let item = catalog.item(APPROVED_MATCH)?;
        if item.sha256 != APPROVED_MANIFEST_SHA256 {
            return Err(PublicReplayError::Acceptance);
        }
        let manifest = Manifest::from_bytes(manifest, item)?;
        manifest.control_binding()?;
        Ok(Self { manifest })
    }

    /// Immutable access supports the existing native materializer/reducer.
    /// A cloned Manifest is a legacy DTO and cannot become an artifact witness.
    pub fn manifest(&self, match_id: &str) -> Result<&Manifest> {
        if match_id != APPROVED_MATCH {
            return Err(PublicReplayError::Acceptance);
        }
        self.manifest.control_binding()?;
        Ok(&self.manifest)
    }
}
// END FP005 APPROVED PUBLIC ARTIFACT CLOSURE.
