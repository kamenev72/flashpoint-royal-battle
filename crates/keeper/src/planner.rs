//! Pure planning against caller-validated finalized accounts. Store owns all
//! atomic writes; this module neither predicts chain state nor signs packets.

use crate::{
    events::{decode_normalized, LocalFinalityWitnessV1},
    reducer::{
        decode_projection, DesiredMarketV1, DesiredSourceV1, PendingOutcomeV1, ReducerConfig,
    },
    store::{
        digest_bytes, FeedbackContext, FeedbackEffects, FinalizedFeedback, Intent, IntentDraft,
        IntentId, NormalizedRevision, Observation, SourceEligibility, TransportState,
    },
};
use anchor_lang::prelude::Pubkey;
use market_client::templates::FullTermsV1;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

pub type Result<T> = std::result::Result<T, PlannerError>;
const MAX_CODEC_BYTES: usize = 1_048_576;
const COMMAND_DOMAIN: &[u8] = b"FP002:planner-command:v1\0";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlannerError {
    Codec,
    NonCanonical,
    Anchor,
    Chain,
    Coverage,
    Identity,
    Snapshot,
    Regression,
    Intent,
    Policy,
    Overflow,
    History,
}
impl fmt::Display for PlannerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "finalized planner refused: {self:?}")
    }
}
impl std::error::Error for PlannerError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannerPolicy {
    pub admission_window_slots: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarketIdentityV1 {
    pub market_id: [u8; 32],
    pub source: u8,
    pub fixture: u64,
    pub template_id: u16,
    pub template_version: u16,
    pub question_key: [u8; 32],
    pub birth_ref: [u8; 32],
    pub terms_hash: [u8; 32],
    pub k: u8,
}
impl MarketIdentityV1 {
    pub fn from_terms(terms: &FullTermsV1) -> Result<Self> {
        Ok(Self {
            market_id: terms.market_id().map_err(|_| PlannerError::Identity)?,
            source: terms.source_id,
            fixture: terms.fixture_id,
            template_id: terms.template_id,
            template_version: terms.template_version,
            question_key: terms.question_key().map_err(|_| PlannerError::Identity)?,
            birth_ref: terms.birth_ref,
            terms_hash: terms.terms_hash().map_err(|_| PlannerError::Identity)?,
            k: terms.k,
        })
    }
}
fn market_pda(identity: &MarketIdentityV1) -> [u8; 32] {
    Pubkey::find_program_address(&[b"market", &identity.market_id], &market_client::ID)
        .0
        .to_bytes()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketStatusV1 {
    Open,
    Paused,
    Resolved,
    Void,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoidReasonV1 {
    None,
    WinnerNoShares,
    FalsePremise,
    EpisodeCancelled,
    Unresolvable,
}

/// Every counter and payout here is observed, never a planned postcondition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedMarketV1 {
    pub account_version: u8,
    pub status: MarketStatusV1,
    pub epoch: u32,
    pub lifecycle_seq: u64,
    pub event_seq: u64,
    pub admission_deadline_slot: u64,
    pub winning_outcome: u8,
    pub void_reason: VoidReasonV1,
    pub resolution_ref: [u8; 32],
    pub winning_shares: u128,
    pub outcome_shares: Vec<u128>,
    pub paid_winnings: u64,
    pub paid_cashback: u64,
    pub paid_refunds: u64,
}
/// Both null fields explicitly attest that both queried accounts were absent.
/// An absent vector entry is never absence evidence. active_slot is a Market
/// PDA pubkey, not the market_id digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarketFactV1 {
    pub identity: MarketIdentityV1,
    pub market: Option<ObservedMarketV1>,
    pub active_slot: Option<[u8; 32]>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChainSnapshotV1 {
    pub version: u16,
    pub genesis: [u8; 32],
    pub program: [u8; 32],
    pub source: u8,
    pub fixture: u64,
    pub context_slot: u64,
    pub facts: Vec<MarketFactV1>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandBasisV1 {
    pub genesis: [u8; 32],
    pub program: [u8; 32],
    pub source: u8,
    pub fixture: u64,
    pub seq: u64,
    pub projection_digest: [u8; 32],
    pub context_slot: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CommandActionV1 {
    CreateThenPause {
        admission_deadline_slot: u64,
    },
    Pause,
    Fence,
    ExtendThenResume {
        admission_deadline_slot: u64,
    },
    Resume,
    Resolve {
        index: u8,
        resolution_ref: [u8; 32],
    },
    Void {
        reason: VoidReasonV1,
        resolution_ref: [u8; 32],
    },
}
impl CommandActionV1 {
    fn unsafe_effect(&self) -> bool {
        !matches!(self, Self::Pause | Self::Fence)
    }
    fn class(&self) -> u8 {
        match self {
            Self::CreateThenPause { .. } => 0,
            Self::Pause => 1,
            Self::Fence => 2,
            Self::ExtendThenResume { .. } => 3,
            Self::Resume => 4,
            Self::Resolve { .. } => 5,
            Self::Void { .. } => 6,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandV1 {
    pub version: u16,
    pub basis: CommandBasisV1,
    pub original_terms: Vec<u8>,
    pub expected: Option<ObservedMarketV1>,
    pub action: CommandActionV1,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanReasonV1 {
    Ready,
    AwaitingObservation,
    SourceUnhealthy,
    WrongPeriod,
    StaleTrigger,
    OutcomeBeforeCreate,
    AwaitingWitness,
    AwaitingFence,
    Terminal,
    Incident,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarketPlanV1 {
    pub market_id: [u8; 32],
    pub reason: PlanReasonV1,
    pub intent: Option<IntentId>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncidentKindV1 {
    TerminalContradiction,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncidentV1 {
    pub market_id: [u8; 32],
    pub kind: IncidentKindV1,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannerOverlayV1 {
    pub version: u16,
    pub snapshot: ChainSnapshotV1,
    pub healthy: bool,
    pub source_fault: Option<[u8; 32]>,
    pub incidents: Vec<IncidentV1>,
    pub plans: Vec<MarketPlanV1>,
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(value).map_err(|_| PlannerError::Codec)?;
    if bytes.len() > MAX_CODEC_BYTES {
        return Err(PlannerError::Codec);
    }
    Ok(bytes)
}
fn decode<T: Serialize + DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    if bytes.len() > MAX_CODEC_BYTES {
        return Err(PlannerError::Codec);
    }
    let value: T = serde_json::from_slice(bytes).map_err(|_| PlannerError::Codec)?;
    if encode(&value)? != bytes {
        return Err(PlannerError::NonCanonical);
    }
    Ok(value)
}
fn validate_snapshot(snapshot: &ChainSnapshotV1) -> Result<()> {
    if snapshot.version != 1
        || !matches!(snapshot.source, 1 | 2 | 7)
        || snapshot.program != market_client::ID.to_bytes()
    {
        return Err(PlannerError::Chain);
    }
    let mut previous = None;
    let mut groups: BTreeMap<_, Vec<&MarketFactV1>> = BTreeMap::new();
    for fact in &snapshot.facts {
        if previous.is_some_and(|id| id >= fact.identity.market_id) {
            return Err(PlannerError::Coverage);
        }
        previous = Some(fact.identity.market_id);
        if fact.identity.source != snapshot.source || fact.identity.fixture != snapshot.fixture {
            return Err(PlannerError::Identity);
        }
        if let Some(market) = &fact.market {
            validate_observed(market, fact.identity.k)?;
        }
        // This is exactly the native ActiveSlot namespace: birth, terms hash
        // and template version do not participate in its PDA seeds.
        groups
            .entry((
                fact.identity.source,
                fact.identity.fixture,
                fact.identity.template_id,
                fact.identity.question_key,
            ))
            .or_default()
            .push(fact);
    }
    for group in groups.values() {
        let pointer = group[0].active_slot;
        if group.iter().any(|fact| fact.active_slot != pointer) {
            return Err(PlannerError::Snapshot);
        }
        let mut live = group.iter().filter(|fact| {
            fact.market
                .as_ref()
                .is_some_and(|market| !terminal(market.status))
        });
        let owner = live.next();
        if live.next().is_some() {
            return Err(PlannerError::Snapshot);
        }
        match (pointer, owner) {
            (None, None) => (),
            (Some(pointer), Some(owner)) if pointer == market_pda(&owner.identity) => (),
            _ => return Err(PlannerError::Snapshot),
        }
    }
    Ok(())
}
fn validate_observed(market: &ObservedMarketV1, k: u8) -> Result<()> {
    if market.account_version != 1
        || !matches!(k, 2 | 3)
        || market.outcome_shares.len() != usize::from(k)
        || market.event_seq < market.lifecycle_seq
    {
        return Err(PlannerError::Snapshot);
    }
    match market.status {
        MarketStatusV1::Open | MarketStatusV1::Paused => {
            if market.void_reason != VoidReasonV1::None
                || market.resolution_ref != [0; 32]
                || market.winning_shares != 0
                || market.paid_winnings != 0
                || market.paid_cashback != 0
                || market.paid_refunds != 0
            {
                return Err(PlannerError::Snapshot);
            }
        }
        MarketStatusV1::Resolved => {
            if market.void_reason != VoidReasonV1::None
                || market.winning_outcome >= k
                || market.winning_shares == 0
                || market.outcome_shares[usize::from(market.winning_outcome)]
                    != market.winning_shares
                || market.paid_refunds != 0
            {
                return Err(PlannerError::Snapshot);
            }
        }
        MarketStatusV1::Void => {
            if market.void_reason == VoidReasonV1::None
                || market.winning_shares != 0
                || market.paid_winnings != 0
                || market.paid_cashback != 0
            {
                return Err(PlannerError::Snapshot);
            }
        }
    }
    Ok(())
}
pub fn encode_snapshot(snapshot: &ChainSnapshotV1) -> Result<Vec<u8>> {
    validate_snapshot(snapshot)?;
    encode(snapshot)
}
pub fn decode_snapshot(bytes: &[u8]) -> Result<ChainSnapshotV1> {
    let snapshot = decode(bytes)?;
    validate_snapshot(&snapshot)?;
    Ok(snapshot)
}
pub fn encode_command(command: &CommandV1) -> Result<Vec<u8>> {
    validate_command(command)?;
    encode(command)
}
pub fn decode_command(bytes: &[u8]) -> Result<CommandV1> {
    let command = decode(bytes)?;
    validate_command(&command)?;
    Ok(command)
}
pub fn decode_overlay(bytes: &[u8]) -> Result<PlannerOverlayV1> {
    let overlay: PlannerOverlayV1 = decode(bytes)?;
    if overlay.version != 1 {
        return Err(PlannerError::Codec);
    }
    validate_snapshot(&overlay.snapshot)?;
    if overlay.plans.len() != overlay.snapshot.facts.len()
        || overlay
            .plans
            .iter()
            .zip(&overlay.snapshot.facts)
            .any(|(plan, fact)| plan.market_id != fact.identity.market_id)
        || overlay.incidents.iter().any(|incident| {
            !overlay
                .snapshot
                .facts
                .iter()
                .any(|fact| fact.identity.market_id == incident.market_id)
        })
    {
        return Err(PlannerError::Coverage);
    }
    Ok(overlay)
}
fn validate_command(command: &CommandV1) -> Result<()> {
    let terms = FullTermsV1::decode(&command.original_terms).map_err(|_| PlannerError::Identity)?;
    if command.version != 1
        || command.basis.program != market_client::ID.to_bytes()
        || command.basis.source != terms.source_id
        || command.basis.fixture != terms.fixture_id
        || command.basis.seq < terms.opening_seq
    {
        return Err(PlannerError::Identity);
    }
    if let Some(expected) = &command.expected {
        validate_observed(expected, terms.k)?;
    }
    match (&command.action, &command.expected) {
        (
            CommandActionV1::CreateThenPause {
                admission_deadline_slot,
            },
            None,
        ) => {
            if *admission_deadline_slot <= command.basis.context_slot {
                return Err(PlannerError::Policy);
            }
        }
        (CommandActionV1::Pause, Some(expected)) if expected.status == MarketStatusV1::Open => {
            checked(expected.lifecycle_seq, 1)?;
            checked(expected.event_seq, 1)?;
        }
        (action, Some(expected)) if expected.status == MarketStatusV1::Paused => {
            let (lifecycle, event, epoch) = match action {
                CommandActionV1::Fence => (2, 2, true),
                CommandActionV1::Resume => (1, 1, true),
                CommandActionV1::ExtendThenResume {
                    admission_deadline_slot,
                } => {
                    if expected.admission_deadline_slot == 0
                        || command.basis.context_slot <= expected.admission_deadline_slot
                        || *admission_deadline_slot <= command.basis.context_slot
                        || *admission_deadline_slot < expected.admission_deadline_slot
                    {
                        return Err(PlannerError::Policy);
                    }
                    (1, 2, true)
                }
                CommandActionV1::Resolve { index, .. } if *index < terms.k => (1, 1, false),
                CommandActionV1::Void {
                    reason: VoidReasonV1::FalsePremise,
                    ..
                } => (1, 1, false),
                _ => return Err(PlannerError::Intent),
            };
            checked(expected.lifecycle_seq, lifecycle)?;
            checked(expected.event_seq, event)?;
            if epoch {
                expected
                    .epoch
                    .checked_add(1)
                    .ok_or(PlannerError::Overflow)?;
            }
        }
        _ => return Err(PlannerError::Intent),
    }
    Ok(())
}
fn checked(value: u64, amount: u64) -> Result<u64> {
    value.checked_add(amount).ok_or(PlannerError::Overflow)
}
pub fn command_id(command: &CommandV1) -> Result<IntentId> {
    let bytes = encode_command(command)?;
    let mut domain = COMMAND_DOMAIN.to_vec();
    domain.extend_from_slice(&bytes);
    Ok(digest_bytes(&domain))
}

/// This reference binds the immutable opening, answer and ORIGINAL end witness.
/// It deliberately excludes unrelated later source cursors and RPC slots.
pub fn resolution_reference(
    state: &DesiredSourceV1,
    desired: &DesiredMarketV1,
) -> Result<Option<[u8; 32]>> {
    let terms = FullTermsV1::decode(&desired.original_terms).map_err(|_| PlannerError::Identity)?;
    if matches!(desired.pending, PendingOutcomeV1::Unresolved) {
        return Ok(None);
    }
    let Some(end) = state.ends.get(&terms.question.period) else {
        return Ok(None);
    };
    let Some(witness) = end.witness.as_ref() else {
        return Ok(None);
    };
    if !end.validated
        || end.invalidated_by_correction
        || witness.version != 1
        || witness.source != state.config.source
        || witness.fixture != state.config.fixture
        || witness.archive_digest != state.config.archive_digest
        || witness.period != terms.question.period
        || witness.end_seq != end.first_seq
        || witness.through_seq != end.first_seq
        || witness.end_action != end.end_action
        || witness.corrected_score != end.corrected_score
        || witness.prefix_digest != end.prefix_digest
    {
        return Ok(None);
    }
    let mut bytes = b"FP002:resolution-reference:v1\0".to_vec();
    bytes.extend_from_slice(&desired.original_terms);
    bytes.extend_from_slice(&encode(&desired.pending)?);
    bytes.extend_from_slice(&encode::<LocalFinalityWitnessV1>(witness)?);
    Ok(Some(digest_bytes(&bytes)))
}
fn terminal(status: MarketStatusV1) -> bool {
    matches!(status, MarketStatusV1::Resolved | MarketStatusV1::Void)
}
fn expired(market: &ObservedMarketV1, slot: u64) -> bool {
    market.admission_deadline_slot != 0 && slot > market.admission_deadline_slot
}
fn same_cas(a: &Option<ObservedMarketV1>, b: &Option<ObservedMarketV1>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.status == b.status && a.epoch == b.epoch && a.lifecycle_seq == b.lifecycle_seq
        }
        _ => false,
    }
}
fn unresolved(intent: &Intent) -> bool {
    !intent.finalized_accounts_satisfied
        && !matches!(
            intent.transport,
            TransportState::FinalizedError | TransportState::Conflict
        )
}
/// Judge an observed, identity-validated account fact using the same lifecycle
/// postcondition owner as planning. RPC commitment/owner/PDA proof belongs to
/// the reconciler; this function never turns typed JSON into chain evidence.
pub fn observed_postcondition(command: &CommandV1, fact: &MarketFactV1) -> Result<bool> {
    validate_command(command)?;
    let terms = FullTermsV1::decode(&command.original_terms).map_err(|_| PlannerError::Identity)?;
    if fact.identity != MarketIdentityV1::from_terms(&terms)? {
        return Err(PlannerError::Identity);
    }
    if let Some(actual) = &fact.market {
        validate_observed(actual, terms.k)?;
    }
    if let Some(pointer) = fact.active_slot {
        let own = market_pda(&fact.identity);
        let is_terminal = fact
            .market
            .as_ref()
            .is_some_and(|market| terminal(market.status));
        // The reconciler/full snapshot already proved the other live owner.
        // A terminal account no longer owns the slot; its counters remain the
        // original command's postcondition, independent of a later birth.
        if (is_terminal && (pointer == own || pointer == [0; 32]))
            || (!is_terminal && pointer != own)
        {
            return Err(PlannerError::Identity);
        }
    }
    postcondition(command, fact)
}

fn postcondition(command: &CommandV1, fact: &MarketFactV1) -> Result<bool> {
    let Some(actual) = &fact.market else {
        return Ok(false);
    };
    let Some(expected) = &command.expected else {
        return Ok(
            matches!(command.action, CommandActionV1::CreateThenPause { admission_deadline_slot }
            if actual.status == MarketStatusV1::Paused && actual.lifecycle_seq == 1 && actual.epoch == 0 && actual.event_seq >= 2
                && actual.admission_deadline_slot >= admission_deadline_slot),
        );
    };
    let bump = |n| checked(expected.lifecycle_seq, n).map(|n| actual.lifecycle_seq == n);
    let next_epoch = || expected.epoch.checked_add(1).ok_or(PlannerError::Overflow);
    Ok(match &command.action {
        CommandActionV1::Pause => {
            actual.status == MarketStatusV1::Paused
                && bump(1)?
                && actual.epoch == expected.epoch
                && actual.event_seq >= checked(expected.event_seq, 1)?
        }
        CommandActionV1::Fence => {
            actual.status == MarketStatusV1::Paused
                && bump(2)?
                && actual.epoch == next_epoch()?
                && actual.event_seq >= checked(expected.event_seq, 2)?
        }
        CommandActionV1::Resume => {
            actual.status == MarketStatusV1::Open
                && bump(1)?
                && actual.epoch == next_epoch()?
                && actual.event_seq >= checked(expected.event_seq, 1)?
        }
        CommandActionV1::ExtendThenResume {
            admission_deadline_slot,
        } => {
            actual.status == MarketStatusV1::Open
                && bump(1)?
                && actual.epoch == next_epoch()?
                && actual.event_seq >= checked(expected.event_seq, 2)?
                && actual.admission_deadline_slot >= *admission_deadline_slot
        }
        CommandActionV1::Resolve {
            index,
            resolution_ref,
        } => {
            bump(1)?
                && actual.epoch == expected.epoch
                && actual.event_seq >= checked(expected.event_seq, 1)?
                && actual.resolution_ref == *resolution_ref
                && match actual.status {
                    MarketStatusV1::Resolved => {
                        actual.winning_outcome == *index
                            && actual.winning_shares > 0
                            && actual.void_reason == VoidReasonV1::None
                    }
                    MarketStatusV1::Void => {
                        actual.void_reason == VoidReasonV1::WinnerNoShares
                            && actual.outcome_shares[usize::from(*index)] == 0
                    }
                    _ => false,
                }
        }
        CommandActionV1::Void {
            reason,
            resolution_ref,
        } => {
            actual.status == MarketStatusV1::Void
                && bump(1)?
                && actual.epoch == expected.epoch
                && actual.event_seq >= checked(expected.event_seq, 1)?
                && actual.void_reason == *reason
                && actual.resolution_ref == *resolution_ref
        }
        CommandActionV1::CreateThenPause { .. } => false,
    })
}
fn contradiction(
    state: &DesiredSourceV1,
    desired: &DesiredMarketV1,
    actual: &ObservedMarketV1,
) -> Result<bool> {
    if !terminal(actual.status) {
        return Ok(false);
    }
    if matches!(desired.pending, PendingOutcomeV1::FalsePremise) {
        return Ok(actual.status != MarketStatusV1::Void
            || actual.void_reason != VoidReasonV1::FalsePremise);
    }
    if let PendingOutcomeV1::Winner { index, .. } | PendingOutcomeV1::PendingEnd { index, .. } =
        desired.pending
    {
        if actual.status == MarketStatusV1::Resolved && actual.winning_outcome != index {
            return Ok(true);
        }
        if actual.status == MarketStatusV1::Void && actual.void_reason == VoidReasonV1::FalsePremise
        {
            return Ok(true);
        }
        if actual.status == MarketStatusV1::Void
            && actual.void_reason == VoidReasonV1::WinnerNoShares
            && actual.outcome_shares[usize::from(index)] != 0
        {
            return Ok(true);
        }
    } else if state.fault.is_none()
        && !state.stats_conflict
        && !state
            .goals
            .values()
            .any(|goal| goal.valid && !goal.confirmed)
    {
        // An unknown witness cannot fabricate an answer. A fully known fold
        // losing its previous resolving candidate is a concrete contradiction.
        return Ok(matches!(actual.status, MarketStatusV1::Resolved)
            || (actual.status == MarketStatusV1::Void
                && matches!(
                    actual.void_reason,
                    VoidReasonV1::WinnerNoShares | VoidReasonV1::FalsePremise
                )));
    }
    Ok(resolution_reference(state, desired)?
        .is_some_and(|reference| actual.resolution_ref != reference))
}
fn check_regression(previous: &ChainSnapshotV1, current: &ChainSnapshotV1) -> Result<()> {
    if previous.genesis != current.genesis
        || previous.program != current.program
        || previous.source != current.source
        || previous.fixture != current.fixture
        || previous.context_slot > current.context_slot
    {
        return Err(PlannerError::Regression);
    }
    for old in &previous.facts {
        let Some(new) = current
            .facts
            .iter()
            .find(|fact| fact.identity == old.identity)
        else {
            return Err(PlannerError::Regression);
        };
        if let Some(old) = &old.market {
            let Some(new) = &new.market else {
                return Err(PlannerError::Regression);
            };
            if new.epoch < old.epoch
                || new.lifecycle_seq < old.lifecycle_seq
                || new.event_seq < old.event_seq
                || new.admission_deadline_slot < old.admission_deadline_slot
                || new.paid_winnings < old.paid_winnings
                || new.paid_cashback < old.paid_cashback
                || new.paid_refunds < old.paid_refunds
                || (terminal(old.status)
                    && (new.status != old.status
                        || new.epoch != old.epoch
                        || new.lifecycle_seq != old.lifecycle_seq
                        || new.winning_outcome != old.winning_outcome
                        || new.void_reason != old.void_reason
                        || new.resolution_ref != old.resolution_ref
                        || new.winning_shares != old.winning_shares
                        || new.outcome_shares != old.outcome_shares))
            {
                return Err(PlannerError::Regression);
            }
        }
    }
    Ok(())
}
fn desired_action(
    state: &DesiredSourceV1,
    desired: &DesiredMarketV1,
    fact: &MarketFactV1,
    source_ts: u64,
    healthy: bool,
    slot: u64,
    policy: PlannerPolicy,
) -> Result<(Option<CommandActionV1>, PlanReasonV1)> {
    let terms = FullTermsV1::decode(&desired.original_terms).map_err(|_| PlannerError::Identity)?;
    let unresolved_answer = matches!(desired.pending, PendingOutcomeV1::Unresolved);
    let Some(actual) = &fact.market else {
        if fact.active_slot.is_some() {
            return Ok((None, PlanReasonV1::AwaitingObservation));
        }
        if !healthy {
            return Ok((None, PlanReasonV1::SourceUnhealthy));
        }
        if !unresolved_answer {
            return Ok((None, PlanReasonV1::OutcomeBeforeCreate));
        }
        if state.phase != terms.question.period {
            return Ok((None, PlanReasonV1::WrongPeriod));
        }
        let Some(goal) = state.goals.get(&terms.original_action_id) else {
            return Err(PlannerError::History);
        };
        if !goal.valid
            || !goal.confirmed
            // Admission can follow a provisional or temporarily unhealthy cause.
            // Its immutable opening is bounded by the original cause and cursor.
            || goal.first_seq > terms.opening_seq
            || terms.opening_seq > state.cursor
            || goal.period != terms.question.period
            || source_ts < goal.first_ts
            || source_ts - goal.first_ts > state.config.ttl_ms
        {
            return Ok((None, PlanReasonV1::StaleTrigger));
        }
        return Ok((
            Some(CommandActionV1::CreateThenPause {
                admission_deadline_slot: checked(slot, policy.admission_window_slots)?,
            }),
            PlanReasonV1::Ready,
        ));
    };
    if terminal(actual.status) {
        return Ok((None, PlanReasonV1::Terminal));
    }
    if actual.status == MarketStatusV1::Open {
        return Ok(
            if !healthy
                || !unresolved_answer
                || expired(actual, slot)
                || state.phase != terms.question.period
            {
                (Some(CommandActionV1::Pause), PlanReasonV1::Ready)
            } else {
                (None, PlanReasonV1::Ready)
            },
        );
    }
    if !healthy {
        return Ok((None, PlanReasonV1::SourceUnhealthy));
    }
    if !unresolved_answer {
        if !desired.eligible_to_settle {
            return Ok((None, PlanReasonV1::AwaitingWitness));
        }
        let Some(resolution_ref) = resolution_reference(state, desired)? else {
            return Ok((None, PlanReasonV1::AwaitingWitness));
        };
        return Ok((
            Some(match desired.pending {
                PendingOutcomeV1::FalsePremise => CommandActionV1::Void {
                    reason: VoidReasonV1::FalsePremise,
                    resolution_ref,
                },
                PendingOutcomeV1::Winner { index, .. }
                | PendingOutcomeV1::PendingEnd { index, .. } => CommandActionV1::Resolve {
                    index,
                    resolution_ref,
                },
                PendingOutcomeV1::Unresolved => unreachable!(),
            }),
            PlanReasonV1::Ready,
        ));
    }
    if state.phase != terms.question.period {
        return Ok((None, PlanReasonV1::WrongPeriod));
    }
    Ok((
        Some(if expired(actual, slot) {
            CommandActionV1::ExtendThenResume {
                admission_deadline_slot: checked(slot, policy.admission_window_slots)?
                    .max(actual.admission_deadline_slot),
            }
        } else {
            CommandActionV1::Resume
        }),
        PlanReasonV1::Ready,
    ))
}

pub fn plan_feedback(
    ctx: FeedbackContext<'_>,
    feedback: &FinalizedFeedback,
    config: &ReducerConfig,
    anchor: &NormalizedRevision,
    policy: PlannerPolicy,
) -> Result<FeedbackEffects> {
    plan_feedback_core(ctx, feedback, config, anchor, policy, None)
}

/// Plan against a caller-proved same-bank native Clock. Only creation uses the
/// first-cause TTL; a quiet source does not age out otherwise valid lifecycle
/// actions. Legacy replay retains its canonical revision clock.
pub fn plan_feedback_at(
    ctx: FeedbackContext<'_>,
    feedback: &FinalizedFeedback,
    config: &ReducerConfig,
    anchor: &NormalizedRevision,
    policy: PlannerPolicy,
    observed_unix_ms: u64,
) -> Result<FeedbackEffects> {
    plan_feedback_core(
        ctx,
        feedback,
        config,
        anchor,
        policy,
        Some(observed_unix_ms),
    )
}

/// Select an original current intent without changing its command, lifetime,
/// signature or transport. Being in an old overlay never grants current send
/// eligibility; the same planning core must select it without quarantine.
pub fn lifecycle_command_current_at(
    ctx: FeedbackContext<'_>,
    feedback: &FinalizedFeedback,
    config: &ReducerConfig,
    anchor: &NormalizedRevision,
    policy: PlannerPolicy,
    intent_id: IntentId,
    observed_unix_ms: u64,
) -> Result<bool> {
    let eligible = ctx.intents.iter().any(|intent| {
        intent.id == intent_id && matches!(intent.eligibility, SourceEligibility::Eligible)
    });
    let effects = plan_feedback_core(
        ctx,
        feedback,
        config,
        anchor,
        policy,
        Some(observed_unix_ms),
    )?;
    Ok(eligible
        && !effects.quarantine.contains(&intent_id)
        && decode_overlay(&effects.overlay)?
            .plans
            .iter()
            .any(|plan| plan.intent == Some(intent_id)))
}

fn plan_feedback_core(
    ctx: FeedbackContext<'_>,
    feedback: &FinalizedFeedback,
    config: &ReducerConfig,
    anchor: &NormalizedRevision,
    policy: PlannerPolicy,
    observed_unix_ms: Option<u64>,
) -> Result<FeedbackEffects> {
    if policy.admission_window_slots == 0 {
        return Err(PlannerError::Policy);
    }
    let state = decode_projection(ctx.projection, config).map_err(|_| PlannerError::History)?;
    let revision = decode_normalized(anchor).map_err(|_| PlannerError::Anchor)?;
    let source_ts = observed_unix_ms.unwrap_or(revision.ts);
    let future_anchor = observed_unix_ms.is_some_and(|now| revision.ts > now);
    if anchor.key != ctx.projection.cursor
        || anchor.digest != state.last_revision_digest
        || feedback.source_anchor.cursor != ctx.projection.cursor
        || feedback.source_anchor.projection_digest != ctx.projection.digest
    {
        return Err(PlannerError::Anchor);
    }
    if digest_bytes(&feedback.snapshot) != feedback.snapshot_digest {
        return Err(PlannerError::Snapshot);
    }
    let snapshot = decode_snapshot(&feedback.snapshot)?;
    if snapshot.genesis != feedback.genesis
        || snapshot.program != feedback.program
        || snapshot.source != config.source
        || snapshot.fixture != config.fixture
        || snapshot.context_slot != feedback.context_slot
    {
        return Err(PlannerError::Chain);
    }
    if snapshot.facts.len() != state.markets.len() {
        return Err(PlannerError::Coverage);
    }
    for desired in &state.markets {
        let terms =
            FullTermsV1::decode(&desired.original_terms).map_err(|_| PlannerError::Identity)?;
        let identity = MarketIdentityV1::from_terms(&terms)?;
        let fact = snapshot
            .facts
            .iter()
            .find(|fact| fact.identity.market_id == desired.market_id)
            .ok_or(PlannerError::Coverage)?;
        if fact.identity != identity {
            return Err(PlannerError::Identity);
        }
        // The full snapshot validator has proved shared Question occupancy.
    }
    if let Some(previous) = ctx.previous {
        if digest_bytes(&previous.bytes) != previous.digest
            || digest_bytes(&previous.basis.snapshot) != previous.basis.snapshot_digest
            || previous.basis.genesis != feedback.genesis
            || previous.basis.program != feedback.program
            || previous.basis.source_anchor.cursor.source != config.source
            || previous.basis.source_anchor.cursor.fixture != config.fixture
            || previous.basis.source_anchor.cursor.seq > ctx.projection.cursor.seq
            || previous.basis.context_slot > feedback.context_slot
        {
            return Err(PlannerError::Regression);
        }
        let old = decode_overlay(&previous.bytes)?;
        if old.snapshot != decode_snapshot(&previous.basis.snapshot)?
            || old.source_fault != previous.source_fault
        {
            return Err(PlannerError::Regression);
        }
        check_regression(&old.snapshot, &snapshot)?;
    }
    let mut incidents = Vec::new();
    for desired in &state.markets {
        let fact = snapshot
            .facts
            .iter()
            .find(|fact| fact.identity.market_id == desired.market_id)
            .ok_or(PlannerError::Coverage)?;
        if let Some(actual) = &fact.market {
            if contradiction(&state, desired, actual)? {
                incidents.push(IncidentV1 {
                    market_id: desired.market_id,
                    kind: IncidentKindV1::TerminalContradiction,
                });
            }
        }
    }
    incidents.sort_by_key(|incident| incident.market_id);
    let healthy = state.healthy() && ctx.source_fault.is_none() && incidents.is_empty();
    let mut decoded = Vec::new();
    let mut ids = BTreeSet::new();
    let mut observations = Vec::new();
    for intent in ctx.intents {
        let command = decode_command(&intent.command)?;
        let terms =
            FullTermsV1::decode(&command.original_terms).map_err(|_| PlannerError::Intent)?;
        let identity = MarketIdentityV1::from_terms(&terms)?;
        let fact = snapshot
            .facts
            .iter()
            .find(|fact| fact.identity == identity)
            .ok_or(PlannerError::Intent)?;
        if !ids.insert(intent.id)
            || command_id(&command)? != intent.id
            || intent.causal_digest != command.basis.projection_digest
            || command.basis.genesis != feedback.genesis
            || command.basis.program != feedback.program
            || command.basis.source != intent.source_revision.source
            || command.basis.fixture != intent.source_revision.fixture
            || command.basis.seq != intent.source_revision.seq
            || command.basis.seq > state.cursor
            || command.basis.context_slot > feedback.context_slot
            || intent.observation_context_slot > feedback.context_slot
            || intent
                .signed
                .as_ref()
                .is_some_and(|packet| packet.context_slot > feedback.context_slot)
            || (intent.signed.is_none()
                && (intent.attempted || intent.transport != TransportState::Planned))
        {
            return Err(PlannerError::Intent);
        }
        let satisfied = postcondition(&command, fact)?;
        if satisfied && intent.signed.is_some() && !intent.finalized_accounts_satisfied {
            observations.push((
                intent.id,
                Observation::FinalizedAccountsSatisfied {
                    context_slot: feedback.context_slot,
                },
            ));
        }
        decoded.push((intent, command, satisfied));
    }
    let basis = CommandBasisV1 {
        genesis: feedback.genesis,
        program: feedback.program,
        source: config.source,
        fixture: config.fixture,
        seq: state.cursor,
        projection_digest: ctx.projection.digest,
        context_slot: feedback.context_slot,
    };
    let mut quarantine = BTreeSet::new();
    let mut drafts = Vec::new();
    let mut plans = Vec::new();
    for fact in &snapshot.facts {
        let desired = state
            .markets
            .iter()
            .find(|desired| desired.market_id == fact.identity.market_id)
            .ok_or(PlannerError::Coverage)?;
        let (mut action, mut reason) = if incidents.is_empty() {
            desired_action(
                &state,
                desired,
                fact,
                source_ts,
                healthy,
                feedback.context_slot,
                policy,
            )?
        } else {
            // A concrete terminal contradiction transfers control to the
            // operator; preserve observations and quarantine without drafting
            // any further physical effect, including a safety fence.
            (None, PlanReasonV1::Incident)
        };
        if future_anchor && action.as_ref().is_some_and(CommandActionV1::unsafe_effect) {
            action = None;
            reason = PlanReasonV1::StaleTrigger;
        }
        let mut dangerous_uncertainty = false;
        for (intent, old, satisfied) in &decoded {
            if old.original_terms != desired.original_terms || *satisfied || !unresolved(intent) {
                continue;
            }
            // A later native-clock admission keeps the original unsigned or
            // signed window while it remains future. Wallet preparation never
            // refreshes a command merely because the bank's slot advanced.
            // Legacy replay retains its signed-only applicability rule. Every
            // source, eligibility and CAS guard below still applies.
            let action_still_applicable = action.as_ref().is_some_and(|current| {
                current == &old.action
                    || ((intent.signed.is_some() || observed_unix_ms.is_some())
                        && match (&old.action, current) {
                            (
                                CommandActionV1::CreateThenPause {
                                    admission_deadline_slot,
                                },
                                CommandActionV1::CreateThenPause { .. },
                            )
                            | (
                                CommandActionV1::ExtendThenResume {
                                    admission_deadline_slot,
                                },
                                CommandActionV1::ExtendThenResume { .. },
                            ) => *admission_deadline_slot > feedback.context_slot,
                            _ => false,
                        })
            });
            let obsolete = old.action.unsafe_effect()
                && (old.basis.projection_digest != ctx.projection.digest
                    || !healthy
                    || !same_cas(&old.expected, &fact.market)
                    || !action_still_applicable
                    || !matches!(intent.eligibility, SourceEligibility::Eligible));
            if obsolete {
                quarantine.insert(intent.id);
            }
            if obsolete
                && intent.signed.is_some()
                && same_cas(&old.expected, &fact.market)
                && matches!(
                    old.action,
                    CommandActionV1::Resume
                        | CommandActionV1::ExtendThenResume { .. }
                        | CommandActionV1::Resolve { .. }
                        | CommandActionV1::Void { .. }
                )
            {
                dangerous_uncertainty = true;
            }
        }
        if dangerous_uncertainty && incidents.is_empty() {
            action = Some(CommandActionV1::Fence);
            reason = PlanReasonV1::AwaitingFence;
        }
        let mut planned_id = None;
        if let Some(action) = action {
            let command = CommandV1 {
                version: 1,
                basis: basis.clone(),
                original_terms: desired.original_terms.clone(),
                expected: fact.market.clone(),
                action,
            };
            validate_command(&command)?;
            let existing = decoded.iter().find(|(intent, old, satisfied)| {
                if *satisfied
                    || !unresolved(intent)
                    || old.original_terms != command.original_terms
                    || !same_cas(&old.expected, &command.expected)
                {
                    return false;
                }
                // A signed create or CAS action is never refreshed using a new
                // source digest, context or deadline. Fence is a distinct safety
                // effect and an existing uncertain fence itself is never rebuilt.
                let equivalent = old.action.class() == command.action.class();
                equivalent
                    && (intent.signed.is_some()
                        || (!quarantine.contains(&intent.id)
                            && matches!(intent.eligibility, SourceEligibility::Eligible)))
            });
            if let Some((intent, _, _)) = existing {
                planned_id = Some(intent.id);
                reason = PlanReasonV1::AwaitingObservation;
            } else {
                // An uncertain original create can still appear atomically;
                // absence at a later slot is not cancellation evidence.
                let create_blocked =
                    matches!(command.action, CommandActionV1::CreateThenPause { .. })
                        && decoded.iter().any(|(intent, old, satisfied)| {
                            !*satisfied
                                && unresolved(intent)
                                && intent.signed.is_some()
                                && old.original_terms == command.original_terms
                                && matches!(old.action, CommandActionV1::CreateThenPause { .. })
                        });
                if create_blocked {
                    reason = PlanReasonV1::AwaitingObservation;
                } else {
                    let bytes = encode_command(&command)?;
                    let id = command_id(&command)?;
                    drafts.push(IntentDraft {
                        id,
                        command: bytes,
                        causal_digest: ctx.projection.digest,
                    });
                    planned_id = Some(id);
                }
            }
        }
        if incidents
            .iter()
            .any(|incident| incident.market_id == fact.identity.market_id)
        {
            reason = PlanReasonV1::Incident;
        }
        plans.push(MarketPlanV1 {
            market_id: fact.identity.market_id,
            reason,
            intent: planned_id,
        });
    }
    observations.sort_by_key(|(id, _)| *id);
    let overlay = encode(&PlannerOverlayV1 {
        version: 1,
        snapshot,
        healthy,
        source_fault: ctx.source_fault,
        incidents,
        plans,
    })?;
    Ok(FeedbackEffects {
        overlay_digest: digest_bytes(&overlay),
        overlay,
        intents: drafts,
        quarantine: quarantine.into_iter().collect(),
        observations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        events::{
            advance_prefix, encode_revision, ActionV1, ClockV1, EndActionV1,
            LocalFinalityWitnessV1, RevisionV1, StatsEvidenceV1,
        },
        reducer::{encode_state, reduce, DesiredSourceV1},
        store::{
            ApplyEffects, Projection, RuntimeOverlay, SignedSubmission, SourceAnchor,
            SourceEligibility, Store,
        },
    };
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    fn revision(seq: u64, action: ActionV1, side: Option<u8>, score: [u32; 2]) -> RevisionV1 {
        RevisionV1 {
            version: 1,
            source: 7,
            fixture: 91,
            seq,
            action_id: seq + 100,
            ts: seq * 1_000,
            clock: Some(ClockV1 {
                milliseconds: seq * 1_000,
                running: Some(true),
            }),
            status_id: Some(2),
            confirmed: side.map(|_| true),
            scoring_side: side,
            stats: StatsEvidenceV1::Full {
                side1: score[0],
                side2: score[1],
            },
            action,
            witness: None,
        }
    }
    struct Fixture {
        config: ReducerConfig,
        anchor: NormalizedRevision,
        state: DesiredSourceV1,
        projection: Projection,
    }
    impl Fixture {
        fn new() -> Self {
            Self::from_revisions(&[
                revision(2, ActionV1::Connected, None, [0, 0]),
                revision(3, ActionV1::Status, None, [0, 0]),
                revision(4, ActionV1::Goal, Some(1), [1, 0]),
            ])
        }
        fn from_revisions(revisions: &[RevisionV1]) -> Self {
            let config = ReducerConfig {
                source: 7,
                fixture: 91,
                archive_digest: [17; 32],
                first_seq: 2,
                ttl_ms: 300_000,
            };
            let mut previous = None;
            let mut anchor = None;
            for r in revisions {
                let event = encode_revision(&r).unwrap();
                let effects = reduce(previous.as_ref(), &event, &config).unwrap();
                previous = Some(Projection {
                    cursor: event.key,
                    digest: digest_bytes(&effects.projection),
                    bytes: effects.projection,
                });
                anchor = Some(event);
            }
            let projection = previous.unwrap();
            let mut state = decode_projection(&projection, &config).unwrap();
            let keep = state
                .markets
                .iter()
                .position(|m| {
                    FullTermsV1::decode(&m.original_terms)
                        .unwrap()
                        .question
                        .predicate
                        == 0
                })
                .unwrap();
            state.markets = vec![state.markets[keep].clone()];
            state.birth_trace = vec![state.birth_trace[keep].clone()];
            let mut fixture = Self {
                config,
                anchor: anchor.unwrap(),
                state,
                projection,
            };
            fixture.refresh();
            fixture
        }
        fn refresh(&mut self) {
            self.projection.bytes = encode_state(&self.state).unwrap();
            self.projection.digest = digest_bytes(&self.projection.bytes);
            self.projection.cursor.seq = self.state.cursor;
        }
        fn step(&mut self, r: RevisionV1) {
            // These planner fixtures intentionally isolate one question. The
            // real reducer may admit the other template; retain the selected
            // question and its matching trace rather than weaken coverage.
            let market_id = self.state.markets[0].market_id;
            self.anchor = encode_revision(&r).unwrap();
            let effects = reduce(Some(&self.projection), &self.anchor, &self.config).unwrap();
            self.projection = Projection {
                cursor: self.anchor.key,
                digest: digest_bytes(&effects.projection),
                bytes: effects.projection,
            };
            self.state = decode_projection(&self.projection, &self.config).unwrap();
            let keep = self
                .state
                .markets
                .iter()
                .position(|market| market.market_id == market_id)
                .unwrap();
            self.state.markets = vec![self.state.markets[keep].clone()];
            self.state.birth_trace = vec![self.state.birth_trace[keep].clone()];
            self.refresh();
        }
        fn settled(&mut self) {
            self.step(revision(5, ActionV1::Goal, Some(2), [1, 1]));
            let mut end = revision(6, ActionV1::HalfTimeFinalised, None, [1, 1]);
            end.status_id = Some(3);
            let prefix = advance_prefix(self.state.prefix_digest, &end).unwrap();
            end.witness = Some(LocalFinalityWitnessV1 {
                version: 1,
                source: 7,
                fixture: 91,
                period: 1,
                archive_digest: self.config.archive_digest,
                end_action: EndActionV1::HalfTimeFinalised,
                end_seq: 6,
                through_seq: 6,
                corrected_score: [1, 1],
                prefix_digest: prefix,
            });
            self.step(end);
            assert!(self.state.markets[0].eligible_to_settle);
        }
        fn fact(&self, status: Option<MarketStatusV1>) -> MarketFactV1 {
            self.fact_for(0, status)
        }
        fn fact_for(&self, index: usize, status: Option<MarketStatusV1>) -> MarketFactV1 {
            let terms = FullTermsV1::decode(&self.state.markets[index].original_terms).unwrap();
            let identity = MarketIdentityV1::from_terms(&terms).unwrap();
            let market = status.map(|status| ObservedMarketV1 {
                account_version: 1,
                status,
                epoch: 3,
                lifecycle_seq: 8,
                event_seq: 19,
                admission_deadline_slot: 120,
                winning_outcome: 0,
                void_reason: VoidReasonV1::None,
                resolution_ref: [0; 32],
                winning_shares: 0,
                outcome_shares: if identity.k == 2 {
                    vec![5, 7]
                } else {
                    vec![5, 7, 11]
                },
                paid_winnings: 0,
                paid_cashback: 0,
                paid_refunds: 0,
            });
            let active_slot = status
                .filter(|s| matches!(s, MarketStatusV1::Open | MarketStatusV1::Paused))
                .map(|_| market_pda(&identity));
            MarketFactV1 {
                identity,
                market,
                active_slot,
            }
        }
        fn feedback(&self, mut facts: Vec<MarketFactV1>, slot: u64) -> FinalizedFeedback {
            facts.sort_by_key(|f| f.identity.market_id);
            let snapshot = ChainSnapshotV1 {
                version: 1,
                genesis: [11; 32],
                program: market_client::ID.to_bytes(),
                source: 7,
                fixture: 91,
                context_slot: slot,
                facts,
            };
            // Negative fixtures must reach the production snapshot validator.
            let bytes = encode(&snapshot).unwrap();
            FinalizedFeedback {
                genesis: snapshot.genesis,
                program: snapshot.program,
                source_anchor: SourceAnchor {
                    cursor: self.projection.cursor,
                    projection_digest: self.projection.digest,
                },
                context_slot: slot,
                snapshot_digest: digest_bytes(&bytes),
                snapshot: bytes,
            }
        }
        fn plan(
            &self,
            feedback: &FinalizedFeedback,
            intents: &[Intent],
            fault: Option<[u8; 32]>,
        ) -> Result<FeedbackEffects> {
            plan_feedback(
                FeedbackContext {
                    projection: &self.projection,
                    previous: None,
                    intents,
                    source_fault: fault,
                },
                feedback,
                &self.config,
                &self.anchor,
                PlannerPolicy {
                    admission_window_slots: 50,
                },
            )
        }
        fn plan_at(
            &self,
            feedback: &FinalizedFeedback,
            intents: &[Intent],
            fault: Option<[u8; 32]>,
            observed_unix_ms: u64,
        ) -> Result<FeedbackEffects> {
            plan_feedback_at(
                FeedbackContext {
                    projection: &self.projection,
                    previous: None,
                    intents,
                    source_fault: fault,
                },
                feedback,
                &self.config,
                &self.anchor,
                PlannerPolicy {
                    admission_window_slots: 50,
                },
                observed_unix_ms,
            )
        }
        fn current_at(
            &self,
            feedback: &FinalizedFeedback,
            intents: &[Intent],
            id: IntentId,
            observed_unix_ms: u64,
        ) -> Result<bool> {
            lifecycle_command_current_at(
                FeedbackContext {
                    projection: &self.projection,
                    previous: None,
                    intents,
                    source_fault: None,
                },
                feedback,
                &self.config,
                &self.anchor,
                PlannerPolicy {
                    admission_window_slots: 50,
                },
                id,
                observed_unix_ms,
            )
        }
    }
    fn command(effects: &FeedbackEffects) -> CommandV1 {
        assert_eq!(effects.intents.len(), 1);
        decode_command(&effects.intents[0].command).unwrap()
    }
    fn intent(f: &Fixture, draft: &IntentDraft, transport: TransportState) -> Intent {
        let signed = (transport != TransportState::Planned).then_some(SignedSubmission {
            bytes: vec![8; 40],
            signature: [9; 64],
            blockhash: [10; 32],
            last_valid_block_height: 1_000,
            context_slot: 100,
        });
        Intent {
            id: draft.id,
            command: draft.command.clone(),
            causal_digest: draft.causal_digest,
            source_revision: f.projection.cursor,
            transport,
            eligibility: SourceEligibility::Eligible,
            signed,
            attempted: matches!(
                transport,
                TransportState::Unknown
                    | TransportState::ObservedPending
                    | TransportState::ExpiredUnresolved
            ),
            finalized_accounts_satisfied: false,
            observation_context_slot: 0,
            failure: None,
        }
    }
    #[test]
    fn create_requires_explicit_absence_and_finalized_pause_before_resume() {
        let f = Fixture::new();
        let e = f
            .plan(&f.feedback(vec![f.fact(None)], 100), &[], None)
            .unwrap();
        assert!(matches!(
            command(&e).action,
            CommandActionV1::CreateThenPause {
                admission_deadline_slot: 150
            }
        ));
        let observed = decode_overlay(&e.overlay).unwrap();
        assert!(observed.snapshot.facts[0].market.is_none());
        let e = f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                &[],
                None,
            )
            .unwrap();
        assert_eq!(command(&e).action, CommandActionV1::Resume);
    }
    #[test]
    fn provisional_confirmation_admission_can_create_without_refreshing_ttl() {
        let mut provisional = revision(4, ActionV1::Goal, Some(1), [0, 0]);
        provisional.confirmed = Some(false);
        let mut confirmation = revision(5, ActionV1::Goal, Some(1), [1, 0]);
        confirmation.action_id = provisional.action_id;
        let f = Fixture::from_revisions(&[
            revision(2, ActionV1::Connected, None, [0, 0]),
            revision(3, ActionV1::Status, None, [0, 0]),
            provisional,
            confirmation,
        ]);
        let terms = FullTermsV1::decode(&f.state.markets[0].original_terms).unwrap();
        assert_eq!(f.state.goals[&terms.original_action_id].first_seq, 4);
        assert_eq!(terms.opening_seq, 5);
        assert!(matches!(
            command(
                &f.plan(&f.feedback(vec![f.fact(None)], 100), &[], None)
                    .unwrap()
            )
            .action,
            CommandActionV1::CreateThenPause { .. }
        ));
        let mut expired = f;
        expired.step(RevisionV1 {
            ts: 304_001,
            ..revision(
                6,
                ActionV1::Inert(crate::events::InertKindV1::Shot),
                None,
                [1, 0],
            )
        });
        assert!(expired
            .plan(&expired.feedback(vec![expired.fact(None)], 100), &[], None)
            .unwrap()
            .intents
            .is_empty());
    }
    #[test]
    fn unhealthy_then_healthy_admission_can_create_from_original_cause() {
        let f = Fixture::from_revisions(&[
            revision(2, ActionV1::Connected, None, [0, 0]),
            revision(3, ActionV1::Status, None, [0, 0]),
            revision(4, ActionV1::Disconnected, None, [0, 0]),
            revision(5, ActionV1::Goal, Some(1), [1, 0]),
            revision(6, ActionV1::Connected, None, [1, 0]),
        ]);
        let terms = FullTermsV1::decode(&f.state.markets[0].original_terms).unwrap();
        assert!(f.state.healthy());
        assert_eq!(f.state.goals[&terms.original_action_id].first_seq, 5);
        assert_eq!(terms.opening_seq, 6);
        assert!(matches!(
            command(
                &f.plan(&f.feedback(vec![f.fact(None)], 100), &[], None)
                    .unwrap()
            )
            .action,
            CommandActionV1::CreateThenPause { .. }
        ));
    }
    #[test]
    fn later_healthy_feedback_retains_signed_create_original_deadline_eligibility() {
        let f = Fixture::new();
        let e = f
            .plan(&f.feedback(vec![f.fact(None)], 100), &[], None)
            .unwrap();
        let old = intent(&f, &e.intents[0], TransportState::Signed);
        let e = f
            .plan(&f.feedback(vec![f.fact(None)], 101), &[old.clone()], None)
            .unwrap();
        assert!(e.intents.is_empty());
        assert!(e.quarantine.is_empty());
        assert_eq!(
            decode_overlay(&e.overlay).unwrap().plans[0].intent,
            Some(old.id)
        );
        assert_eq!(
            decode_command(&old.command).unwrap().action,
            CommandActionV1::CreateThenPause {
                admission_deadline_slot: 150
            }
        );
    }
    #[test]
    fn later_healthy_feedback_retains_signed_extension_original_deadline_eligibility() {
        let f = Fixture::new();
        let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 121);
        let e = f.plan(&feedback, &[], None).unwrap();
        let old = intent(&f, &e.intents[0], TransportState::Signed);
        assert!(matches!(
            decode_command(&old.command).unwrap().action,
            CommandActionV1::ExtendThenResume { .. }
        ));
        let e = f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 122),
                &[old.clone()],
                None,
            )
            .unwrap();
        assert!(e.quarantine.is_empty());
        assert!(e.intents.is_empty());
        assert_eq!(
            decode_overlay(&e.overlay).unwrap().plans[0].intent,
            Some(old.id)
        );
    }
    #[test]
    fn signed_admission_deadline_at_current_slot_is_quarantined() {
        let f = Fixture::new();
        let e = f
            .plan(&f.feedback(vec![f.fact(None)], 100), &[], None)
            .unwrap();
        let old = intent(&f, &e.intents[0], TransportState::Signed);
        let e = f
            .plan(&f.feedback(vec![f.fact(None)], 150), &[old.clone()], None)
            .unwrap();
        assert!(e.quarantine.contains(&old.id));
        assert!(e.intents.is_empty());
        assert_eq!(
            decode_command(&old.command).unwrap().action,
            CommandActionV1::CreateThenPause {
                admission_deadline_slot: 150
            }
        );
    }

    fn shared_question_facts() -> Vec<MarketFactV1> {
        use market_client::templates::QuestionSpecV1;
        let f = Fixture::new();
        let mut facts = Vec::new();
        for birth in 1..=3 {
            let terms = FullTermsV1::new(
                7,
                91,
                QuestionSpecV1::next_goal(1).unwrap(),
                birth,
                birth,
                15,
                [0, birth as u32],
            )
            .unwrap();
            let mut fact = f.fact(if birth == 3 {
                None
            } else {
                Some(MarketStatusV1::Paused)
            });
            fact.identity = MarketIdentityV1::from_terms(&terms).unwrap();
            if let Some(market) = &mut fact.market {
                market.outcome_shares = vec![5, 7, 11];
            }
            if birth == 1 {
                let old = fact.market.as_mut().unwrap();
                old.status = MarketStatusV1::Void;
                old.void_reason = VoidReasonV1::FalsePremise;
                old.resolution_ref = [44; 32];
                old.paid_refunds = 3;
            }
            facts.push(fact);
        }
        let new_owner = market_pda(&facts[1].identity);
        for fact in &mut facts {
            fact.active_slot = Some(new_owner);
        }
        facts.sort_by_key(|fact| fact.identity.market_id);
        facts
    }
    fn shared_question_snapshot(facts: Vec<MarketFactV1>) -> ChainSnapshotV1 {
        ChainSnapshotV1 {
            version: 1,
            genesis: [11; 32],
            program: market_client::ID.to_bytes(),
            source: 7,
            fixture: 91,
            context_slot: 100,
            facts,
        }
    }
    #[test]
    fn shared_question_snapshot_preserves_terminal_and_absent_births_with_one_live_owner() {
        let snapshot = shared_question_snapshot(shared_question_facts());
        let roundtrip = decode_snapshot(&encode_snapshot(&snapshot).unwrap()).unwrap();
        assert_eq!(roundtrip, snapshot);
        let terminal = roundtrip
            .facts
            .iter()
            .find(|fact| {
                fact.market
                    .as_ref()
                    .is_some_and(|market| terminal(market.status))
            })
            .unwrap();
        assert_eq!(terminal.market.as_ref().unwrap().paid_refunds, 3);
        assert_ne!(terminal.active_slot, Some(market_pda(&terminal.identity)));
        assert!(roundtrip
            .facts
            .iter()
            .find(|fact| fact.market.is_none())
            .unwrap()
            .active_slot
            .is_some());
    }
    #[test]
    fn snapshot_group_rejects_unknown_foreign_terminal_two_live_and_unmatched_slots() {
        let valid = shared_question_facts();
        let live_index = valid
            .iter()
            .position(|fact| {
                fact.market
                    .as_ref()
                    .is_some_and(|market| !terminal(market.status))
            })
            .unwrap();
        let old_index = valid
            .iter()
            .position(|fact| {
                fact.market
                    .as_ref()
                    .is_some_and(|market| terminal(market.status))
            })
            .unwrap();
        for mutation in 0..7 {
            let mut bad = valid.clone();
            match mutation {
                0 => {
                    for fact in &mut bad {
                        fact.active_slot = Some([8; 32]);
                    }
                }
                1 => {
                    let old_key = market_pda(&bad[old_index].identity);
                    for fact in &mut bad {
                        fact.active_slot = Some(old_key);
                    }
                }
                2 => bad[live_index].identity.question_key = [1; 32],
                3 => {
                    let old = bad[old_index].market.as_mut().unwrap();
                    old.status = MarketStatusV1::Paused;
                    old.void_reason = VoidReasonV1::None;
                    old.resolution_ref = [0; 32];
                    old.paid_refunds = 0;
                }
                4 => bad[old_index].active_slot = None,
                5 => bad[live_index].market = None,
                _ => {
                    for fact in &mut bad {
                        fact.active_slot = None;
                    }
                }
            }
            assert!(
                encode_snapshot(&shared_question_snapshot(bad)).is_err(),
                "mutation {mutation}"
            );
        }
    }
    #[test]
    fn occupied_question_without_this_birth_waits_instead_of_creating() {
        let f = Fixture::new();
        let mut fact = f.fact(None);
        fact.active_slot = Some([44; 32]);
        let (action, reason) = desired_action(
            &f.state,
            &f.state.markets[0],
            &fact,
            decode_normalized(&f.anchor).unwrap().ts,
            true,
            100,
            PlannerPolicy {
                admission_window_slots: 50,
            },
        )
        .unwrap();
        assert!(action.is_none());
        assert_eq!(reason, PlanReasonV1::AwaitingObservation);
    }
    #[test]
    fn terminal_postcondition_uses_original_counters_after_another_birth_owns_slot() {
        let mut f = Fixture::new();
        f.settled();
        let effects = f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                &[],
                None,
            )
            .unwrap();
        let original = command(&effects);
        let mut fact = f.fact(Some(MarketStatusV1::Resolved));
        let actual = fact.market.as_mut().unwrap();
        actual.lifecycle_seq += 1;
        actual.event_seq += 1;
        actual.winning_shares = 5;
        actual.resolution_ref = resolution_reference(&f.state, &f.state.markets[0])
            .unwrap()
            .unwrap();
        fact.active_slot = Some([44; 32]);
        assert!(observed_postcondition(&original, &fact).unwrap());
        // This helper consumes a fact already proved by the reconciler. Its
        // whole-snapshot owner rejects unproved arbitrary occupancy above.
        let mut wrong_counter = fact.clone();
        wrong_counter.market.as_mut().unwrap().lifecycle_seq += 1;
        assert!(!observed_postcondition(&original, &wrong_counter).unwrap());
        fact.active_slot = Some(market_pda(&fact.identity));
        assert!(observed_postcondition(&original, &fact).is_err());
        fact.active_slot = Some([0; 32]);
        assert!(observed_postcondition(&original, &fact).is_err());
        let mut live = f.fact(Some(MarketStatusV1::Paused));
        live.active_slot = Some([44; 32]);
        assert!(observed_postcondition(&original, &live).is_err());
    }
    #[test]
    fn absent_market_with_live_slot_and_missing_coverage_are_refused() {
        let f = Fixture::new();
        let mut fact = f.fact(None);
        fact.active_slot = Some(market_pda(&fact.identity));
        assert!(f.plan(&f.feedback(vec![fact], 100), &[], None).is_err());
        assert!(f.plan(&f.feedback(vec![], 100), &[], None).is_err());
    }
    #[test]
    fn wrong_pda_and_foreign_identity_are_refused() {
        let f = Fixture::new();
        let mut fact = f.fact(Some(MarketStatusV1::Paused));
        fact.active_slot = Some([1; 32]);
        assert!(f.plan(&f.feedback(vec![fact], 100), &[], None).is_err());
        let mut fact = f.fact(None);
        fact.identity.terms_hash = [4; 32];
        assert!(f.plan(&f.feedback(vec![fact], 100), &[], None).is_err());
    }
    #[test]
    fn stale_original_trigger_wrong_period_and_result_before_create_stay_absent() {
        let mut f = Fixture::new();
        f.anchor = encode_revision(&RevisionV1 {
            ts: 304_001,
            ..decode_normalized(&f.anchor).unwrap()
        })
        .unwrap();
        f.state.last_revision_digest = f.anchor.digest;
        f.refresh();
        assert!(f
            .plan(&f.feedback(vec![f.fact(None)], 100), &[], None)
            .unwrap()
            .intents
            .is_empty());
        f = Fixture::new();
        f.state.phase = 2;
        f.refresh();
        assert!(f
            .plan(&f.feedback(vec![f.fact(None)], 100), &[], None)
            .unwrap()
            .intents
            .is_empty());
        f = Fixture::new();
        f.state.markets[0].pending = PendingOutcomeV1::FalsePremise;
        f.refresh();
        assert!(f
            .plan(&f.feedback(vec![f.fact(None)], 100), &[], None)
            .unwrap()
            .intents
            .is_empty());
    }
    #[test]
    fn inclusive_ttl_uses_first_ts_not_current_revision() {
        let mut f = Fixture::new();
        f.anchor = encode_revision(&RevisionV1 {
            ts: 304_000,
            ..decode_normalized(&f.anchor).unwrap()
        })
        .unwrap();
        f.state.last_revision_digest = f.anchor.digest;
        f.refresh();
        assert!(matches!(
            command(
                &f.plan(&f.feedback(vec![f.fact(None)], 100), &[], None)
                    .unwrap()
            )
            .action,
            CommandActionV1::CreateThenPause { .. }
        ));
    }
    #[test]
    fn native_clock_create_ttl_is_inclusive_without_changing_cursor_or_legacy_output() {
        let f = Fixture::new();
        let feedback = f.feedback(vec![f.fact(None)], 100);
        let original = f.plan(&feedback, &[], None).unwrap();
        assert_eq!(f.plan_at(&feedback, &[], None, 4_000).unwrap(), original);
        assert!(matches!(
            command(&f.plan_at(&feedback, &[], None, 304_000).unwrap()).action,
            CommandActionV1::CreateThenPause {
                admission_deadline_slot: 150
            }
        ));
        let stale = f.plan_at(&feedback, &[], None, 304_001).unwrap();
        assert!(stale.intents.is_empty());
        let overlay = decode_overlay(&stale.overlay).unwrap();
        assert_eq!(overlay.plans[0].reason, PlanReasonV1::StaleTrigger);
        assert!(overlay.healthy);
        assert_eq!(f.projection.cursor.seq, 4);
        assert_eq!(decode_normalized(&f.anchor).unwrap().ts, 4_000);
        assert_eq!(f.plan(&feedback, &[], None).unwrap(), original);
    }
    #[test]
    fn native_clock_late_confirmation_does_not_refresh_first_creation_cause() {
        let mut provisional = revision(4, ActionV1::Goal, Some(1), [0, 0]);
        provisional.confirmed = Some(false);
        let mut confirmation = revision(5, ActionV1::Goal, Some(1), [1, 0]);
        confirmation.action_id = provisional.action_id;
        confirmation.ts = 304_000;
        let f = Fixture::from_revisions(&[
            revision(2, ActionV1::Connected, None, [0, 0]),
            revision(3, ActionV1::Status, None, [0, 0]),
            provisional,
            confirmation,
        ]);
        let feedback = f.feedback(vec![f.fact(None)], 100);
        assert!(matches!(
            command(&f.plan_at(&feedback, &[], None, 304_000).unwrap()).action,
            CommandActionV1::CreateThenPause { .. }
        ));
        assert!(f
            .plan_at(&feedback, &[], None, 304_001)
            .unwrap()
            .intents
            .is_empty());
    }
    #[test]
    fn native_clock_current_selector_retains_signed_unknown_and_refuses_stale_original() {
        let f = Fixture::new();
        let feedback = f.feedback(vec![f.fact(None)], 100);
        let effects = f.plan(&feedback, &[], None).unwrap();
        for transport in [TransportState::Signed, TransportState::Unknown] {
            let old = intent(&f, &effects.intents[0], transport);
            assert!(f
                .current_at(&feedback, &[old.clone()], old.id, 304_000)
                .unwrap());
            let stale = f.plan_at(&feedback, &[old.clone()], None, 304_001).unwrap();
            assert_eq!(stale.quarantine, vec![old.id]);
            assert!(stale.intents.is_empty());
            assert!(!f
                .current_at(&feedback, &[old.clone()], old.id, 304_001)
                .unwrap());
            assert_eq!(old.signed.as_ref().unwrap().bytes, vec![8; 40]);
            assert_eq!(old.transport, transport);
            assert_eq!(decode_command(&old.command).unwrap().basis.seq, 4);
            let mut quarantined = old.clone();
            quarantined.eligibility = SourceEligibility::Quarantined {
                reason: "source invalidation".into(),
                revision: f.projection.cursor,
            };
            assert!(!f
                .current_at(&feedback, &[quarantined], old.id, 304_000)
                .unwrap());
        }
    }
    #[test]
    fn native_clock_pre_sign_selection_preserves_original_unexpired_admission_window() {
        let f = Fixture::new();
        let feedback = f.feedback(vec![f.fact(None)], 100);
        let effects = f.plan(&feedback, &[], None).unwrap();
        let old = intent(&f, &effects.intents[0], TransportState::Planned);
        let feedback = f.feedback(vec![f.fact(None)], 101);
        let current = f.plan_at(&feedback, &[old.clone()], None, 5_000).unwrap();
        assert!(current.intents.is_empty());
        assert!(current.quarantine.is_empty());
        assert_eq!(
            decode_overlay(&current.overlay).unwrap().plans[0].intent,
            Some(old.id)
        );
        assert!(f
            .current_at(&feedback, &[old.clone()], old.id, 5_000)
            .unwrap());
        let feedback = f.feedback(vec![f.fact(None)], 150);
        assert!(!f
            .current_at(&feedback, &[old.clone()], old.id, 5_000)
            .unwrap());
        assert!(matches!(
            decode_command(&old.command).unwrap().action,
            CommandActionV1::CreateThenPause {
                admission_deadline_slot: 150
            }
        ));
        assert!(old.signed.is_none());
    }
    #[test]
    fn native_clock_pre_sign_preservation_does_not_hide_source_cas_or_term_changes() {
        let mut f = Fixture::new();
        let feedback = f.feedback(vec![f.fact(None)], 100);
        let old = intent(
            &f,
            &f.plan(&feedback, &[], None).unwrap().intents[0],
            TransportState::Planned,
        );
        f.step(revision(
            5,
            ActionV1::Inert(crate::events::InertKindV1::Comment),
            None,
            [1, 0],
        ));
        let feedback = f.feedback(vec![f.fact(None)], 101);
        assert!(!f
            .current_at(&feedback, &[old.clone()], old.id, 6_000)
            .unwrap());

        let f = Fixture::new();
        let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 121);
        let old = intent(
            &f,
            &f.plan(&feedback, &[], None).unwrap().intents[0],
            TransportState::Planned,
        );
        let mut fact = f.fact(Some(MarketStatusV1::Paused));
        let actual = fact.market.as_mut().unwrap();
        actual.epoch += 1;
        actual.lifecycle_seq += 1;
        actual.event_seq += 1;
        let feedback = f.feedback(vec![fact], 122);
        assert!(!f
            .current_at(&feedback, &[old.clone()], old.id, 1_000_000)
            .unwrap());
        let mut fact = f.fact(Some(MarketStatusV1::Paused));
        fact.identity.terms_hash[0] ^= 1;
        let feedback = f.feedback(vec![fact], 122);
        assert!(f
            .current_at(&feedback, &[old.clone()], old.id, 1_000_000)
            .is_err());
    }
    #[test]
    fn native_clock_pre_sign_extension_retains_original_deadline_until_expiry() {
        let f = Fixture::new();
        let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 121);
        let old = intent(
            &f,
            &f.plan(&feedback, &[], None).unwrap().intents[0],
            TransportState::Planned,
        );
        assert!(matches!(
            decode_command(&old.command).unwrap().action,
            CommandActionV1::ExtendThenResume {
                admission_deadline_slot: 171
            }
        ));
        let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 122);
        assert!(f
            .current_at(&feedback, &[old.clone()], old.id, 1_000_000)
            .unwrap());
        let effects = f
            .plan_at(&feedback, &[old.clone()], None, 1_000_000)
            .unwrap();
        assert!(effects.intents.is_empty());
        assert!(effects.quarantine.is_empty());
        let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 171);
        assert!(!f
            .current_at(&feedback, &[old.clone()], old.id, 1_000_000)
            .unwrap());
    }
    #[test]
    fn native_clock_new_bank_keeps_quiet_original_resume_and_resolve_intents() {
        let mut f = Fixture::new();
        for settled in [false, true] {
            if settled {
                f.settled();
            }
            let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100);
            let old = intent(
                &f,
                &f.plan(&feedback, &[], None).unwrap().intents[0],
                TransportState::Planned,
            );
            let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 101);
            assert!(f
                .current_at(&feedback, &[old.clone()], old.id, 1_000_000)
                .unwrap());
            let effects = f
                .plan_at(&feedback, &[old.clone()], None, 1_000_000)
                .unwrap();
            assert!(effects.intents.is_empty());
            assert!(effects.quarantine.is_empty());
            assert_eq!(
                decode_overlay(&effects.overlay).unwrap().plans[0].intent,
                Some(old.id)
            );
        }
    }
    #[test]
    fn native_clock_future_anchor_refuses_unsafe_effect_without_fabricating_source_fault() {
        let f = Fixture::new();
        let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100);
        let effects = f.plan_at(&feedback, &[], None, 3_999).unwrap();
        assert!(effects.intents.is_empty());
        let overlay = decode_overlay(&effects.overlay).unwrap();
        assert!(overlay.healthy);
        assert_eq!(overlay.source_fault, None);
        let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Open))], 121);
        assert_eq!(
            command(&f.plan_at(&feedback, &[], None, 3_999).unwrap()).action,
            CommandActionV1::Pause
        );
    }
    #[test]
    fn native_clock_creation_ttl_is_not_a_blanket_lifecycle_age_limit() {
        let f = Fixture::new();
        for (slot, expected) in [
            (100, CommandActionV1::Resume),
            (
                121,
                CommandActionV1::ExtendThenResume {
                    admission_deadline_slot: 171,
                },
            ),
        ] {
            let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], slot);
            assert_eq!(
                command(&f.plan_at(&feedback, &[], None, 1_000_000).unwrap()).action,
                expected
            );
        }
        let mut f = Fixture::new();
        f.settled();
        let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100);
        assert!(matches!(
            command(&f.plan_at(&feedback, &[], None, 1_000_000).unwrap()).action,
            CommandActionV1::Resolve { index: 0, .. }
        ));
        f.state.markets[0].pending = PendingOutcomeV1::FalsePremise;
        f.refresh();
        let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100);
        assert!(matches!(
            command(&f.plan_at(&feedback, &[], None, 1_000_000).unwrap()).action,
            CommandActionV1::Void {
                reason: VoidReasonV1::FalsePremise,
                ..
            }
        ));
    }
    #[test]
    fn native_clock_safety_pause_and_uncertain_fence_keep_existing_rules() {
        let mut f = Fixture::new();
        let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100);
        let original = f.plan(&feedback, &[], None).unwrap();
        let old = intent(&f, &original.intents[0], TransportState::Unknown);
        f.state.connected = false;
        f.refresh();
        let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 101);
        assert_eq!(
            command(&f.plan_at(&feedback, &[old], None, 1_000_000).unwrap()).action,
            CommandActionV1::Fence
        );
        let feedback = f.feedback(vec![f.fact(Some(MarketStatusV1::Open))], 101);
        assert_eq!(
            command(&f.plan_at(&feedback, &[], None, 1_000_000).unwrap()).action,
            CommandActionV1::Pause
        );
    }
    #[test]
    fn expired_open_pauses_then_actual_paused_extends_and_resumes() {
        let f = Fixture::new();
        assert_eq!(
            command(
                &f.plan(
                    &f.feedback(vec![f.fact(Some(MarketStatusV1::Open))], 121),
                    &[],
                    None
                )
                .unwrap()
            )
            .action,
            CommandActionV1::Pause
        );
        assert_eq!(
            command(
                &f.plan(
                    &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 121),
                    &[],
                    None
                )
                .unwrap()
            )
            .action,
            CommandActionV1::ExtendThenResume {
                admission_deadline_slot: 171
            }
        );
    }
    #[test]
    fn achieved_deadline_is_not_repeatedly_extended() {
        let f = Fixture::new();
        assert!(f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Open))], 120),
                &[],
                None
            )
            .unwrap()
            .intents
            .is_empty());
    }
    #[test]
    fn unhealthy_open_pauses_but_paused_never_resumes() {
        let mut f = Fixture::new();
        f.state.connected = false;
        f.refresh();
        assert_eq!(
            command(
                &f.plan(
                    &f.feedback(vec![f.fact(Some(MarketStatusV1::Open))], 100),
                    &[],
                    None
                )
                .unwrap()
            )
            .action,
            CommandActionV1::Pause
        );
        assert!(f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                &[],
                None
            )
            .unwrap()
            .intents
            .is_empty());
    }
    #[test]
    fn marker_only_fault_overrides_healthy_projection() {
        let f = Fixture::new();
        assert!(f
            .plan(&f.feedback(vec![f.fact(None)], 100), &[], Some([42; 32]))
            .unwrap()
            .intents
            .is_empty());
        assert_eq!(
            command(
                &f.plan(
                    &f.feedback(vec![f.fact(Some(MarketStatusV1::Open))], 100),
                    &[],
                    Some([42; 32])
                )
                .unwrap()
            )
            .action,
            CommandActionV1::Pause
        );
    }
    #[test]
    fn result_pauses_immediately_and_waits_for_witness() {
        let mut f = Fixture::new();
        f.step(revision(5, ActionV1::Goal, Some(2), [1, 1]));
        assert_eq!(
            command(
                &f.plan(
                    &f.feedback(vec![f.fact(Some(MarketStatusV1::Open))], 100),
                    &[],
                    None
                )
                .unwrap()
            )
            .action,
            CommandActionV1::Pause
        );
        assert!(f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                &[],
                None
            )
            .unwrap()
            .intents
            .is_empty());
    }
    #[test]
    fn terminal_command_requires_original_valid_witness() {
        let mut f = Fixture::new();
        f.settled();
        let c = command(
            &f.plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                &[],
                None,
            )
            .unwrap(),
        );
        assert_eq!(
            c.action,
            CommandActionV1::Resolve {
                index: 0,
                resolution_ref: resolution_reference(&f.state, &f.state.markets[0])
                    .unwrap()
                    .unwrap()
            }
        );
        assert_eq!(c.original_terms, f.state.markets[0].original_terms);
    }
    #[test]
    fn false_premise_void_keeps_original_terms_and_deficit_does_not_replace_them() {
        let mut f = Fixture::new();
        f.settled();
        f.state.markets[0].pending = PendingOutcomeV1::FalsePremise;
        f.refresh();
        assert!(matches!(
            command(
                &f.plan(
                    &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                    &[],
                    None
                )
                .unwrap()
            )
            .action,
            CommandActionV1::Void {
                reason: VoidReasonV1::FalsePremise,
                ..
            }
        ));
        assert_eq!(
            FullTermsV1::decode(&f.state.markets[0].original_terms)
                .unwrap()
                .observed_birth_score,
            [1, 0]
        );
    }
    #[test]
    fn duplicate_planned_and_unknown_effects_do_not_make_fresh_packets() {
        let f = Fixture::new();
        let fb = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100);
        let e = f.plan(&fb, &[], None).unwrap();
        for transport in [
            TransportState::Planned,
            TransportState::Signed,
            TransportState::Unknown,
            TransportState::ExpiredUnresolved,
        ] {
            assert!(f
                .plan(&fb, &[intent(&f, &e.intents[0], transport)], None)
                .unwrap()
                .intents
                .is_empty());
        }
    }
    #[test]
    fn unsigned_obsolete_draft_can_be_quarantined_and_refreshed() {
        let mut f = Fixture::new();
        let fb = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100);
        let e = f.plan(&fb, &[], None).unwrap();
        let old = intent(&f, &e.intents[0], TransportState::Planned);
        f.step(revision(
            5,
            ActionV1::Inert(crate::events::InertKindV1::Comment),
            None,
            [1, 0],
        ));
        let e = f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 101),
                &[old.clone()],
                None,
            )
            .unwrap();
        assert_eq!(e.quarantine, vec![old.id]);
        assert_eq!(e.intents.len(), 1);
        assert_ne!(e.intents[0].id, old.id);
    }
    #[test]
    fn obsolete_unknown_resume_fences_same_cas_without_transport_rewrite() {
        let mut f = Fixture::new();
        let e = f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                &[],
                None,
            )
            .unwrap();
        let old = intent(&f, &e.intents[0], TransportState::Unknown);
        let bytes = old.signed.clone();
        f.state.connected = false;
        f.state.markets[0].eligible_to_settle = false;
        f.refresh();
        let e = f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 101),
                &[old.clone()],
                None,
            )
            .unwrap();
        let c = command(&e);
        assert_eq!(c.action, CommandActionV1::Fence);
        assert_eq!(c.expected.unwrap().lifecycle_seq, 8);
        assert_eq!(e.quarantine, vec![old.id]);
        assert!(e.observations.is_empty());
        assert_eq!(old.signed, bytes);
    }
    #[test]
    fn obsolete_terminal_and_extend_uncertainty_also_need_fence() {
        let mut f = Fixture::new();
        f.settled();
        let e = f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                &[],
                None,
            )
            .unwrap();
        let old = intent(&f, &e.intents[0], TransportState::Unknown);
        f.state.markets[0].pending = PendingOutcomeV1::FalsePremise;
        f.refresh();
        assert_eq!(
            command(
                &f.plan(
                    &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 101),
                    &[old],
                    None
                )
                .unwrap()
            )
            .action,
            CommandActionV1::Fence
        );
        let mut f = Fixture::new();
        let e = f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 121),
                &[],
                None,
            )
            .unwrap();
        let old = intent(&f, &e.intents[0], TransportState::Unknown);
        f.state.connected = false;
        f.refresh();
        assert_eq!(
            command(
                &f.plan(
                    &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 122),
                    &[old],
                    None
                )
                .unwrap()
            )
            .action,
            CommandActionV1::Fence
        );
    }
    #[test]
    fn unknown_fence_is_not_replaced_and_actual_fence_allows_new_distinct_effect() {
        let mut f = Fixture::new();
        let e = f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                &[],
                None,
            )
            .unwrap();
        let old = intent(&f, &e.intents[0], TransportState::Unknown);
        f.state.connected = false;
        f.refresh();
        let fb = f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 101);
        let e = f.plan(&fb, &[old.clone()], None).unwrap();
        let fence = intent(&f, &e.intents[0], TransportState::Unknown);
        assert!(f
            .plan(&fb, &[old.clone(), fence.clone()], None)
            .unwrap()
            .intents
            .is_empty());
        f.state.connected = true;
        f.refresh();
        let mut fact = f.fact(Some(MarketStatusV1::Paused));
        let m = fact.market.as_mut().unwrap();
        m.lifecycle_seq = 10;
        m.epoch = 4;
        m.event_seq = 21;
        let e = f
            .plan(&f.feedback(vec![fact], 102), &[old, fence], None)
            .unwrap();
        assert_eq!(command(&e).action, CommandActionV1::Resume);
        assert_eq!(e.observations.len(), 1);
        assert!(matches!(
            e.observations[0].1,
            Observation::FinalizedAccountsSatisfied { context_slot: 102 }
        ));
    }
    #[test]
    fn actual_open_during_obsolete_resume_is_paused_first() {
        let mut f = Fixture::new();
        let e = f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                &[],
                None,
            )
            .unwrap();
        let old = intent(&f, &e.intents[0], TransportState::Unknown);
        f.state.connected = false;
        f.refresh();
        let mut fact = f.fact(Some(MarketStatusV1::Open));
        fact.market.as_mut().unwrap().lifecycle_seq = 9;
        fact.market.as_mut().unwrap().epoch = 4;
        assert_eq!(
            command(&f.plan(&f.feedback(vec![fact], 101), &[old], None).unwrap()).action,
            CommandActionV1::Pause
        );
    }
    #[test]
    fn finalized_account_postcondition_is_independent_of_signature_success() {
        let f = Fixture::new();
        let e = f
            .plan(&f.feedback(vec![f.fact(None)], 100), &[], None)
            .unwrap();
        let old = intent(&f, &e.intents[0], TransportState::Unknown);
        let mut fact = f.fact(Some(MarketStatusV1::Paused));
        let m = fact.market.as_mut().unwrap();
        m.epoch = 0;
        m.lifecycle_seq = 1;
        m.event_seq = 2;
        m.admission_deadline_slot = 150;
        let e = f.plan(&f.feedback(vec![fact], 100), &[old], None).unwrap();
        assert_eq!(e.observations.len(), 1);
        assert!(matches!(
            e.observations[0].1,
            Observation::FinalizedAccountsSatisfied { .. }
        ));
    }
    #[test]
    fn old_context_never_satisfies_signed_packet_and_foreign_intent_refused() {
        let f = Fixture::new();
        let e = f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                &[],
                None,
            )
            .unwrap();
        let mut old = intent(&f, &e.intents[0], TransportState::Unknown);
        old.signed.as_mut().unwrap().context_slot = 101;
        assert!(f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                &[old.clone()],
                None
            )
            .is_err());
        old.source_revision.fixture = 2;
        assert!(f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 102),
                &[old],
                None
            )
            .is_err());
    }
    #[test]
    fn zero_winner_auto_void_is_the_resolve_postcondition() {
        let mut f = Fixture::new();
        f.settled();
        let e = f
            .plan(
                &f.feedback(vec![f.fact(Some(MarketStatusV1::Paused))], 100),
                &[],
                None,
            )
            .unwrap();
        let old = intent(&f, &e.intents[0], TransportState::Unknown);
        let mut fact = f.fact(Some(MarketStatusV1::Void));
        let m = fact.market.as_mut().unwrap();
        m.lifecycle_seq += 1;
        m.event_seq += 1;
        m.void_reason = VoidReasonV1::WinnerNoShares;
        m.outcome_shares[0] = 0;
        m.resolution_ref = resolution_reference(&f.state, &f.state.markets[0])
            .unwrap()
            .unwrap();
        let e = f.plan(&f.feedback(vec![fact], 101), &[old], None).unwrap();
        assert_eq!(e.observations.len(), 1);
        assert!(e.intents.is_empty());
    }
    #[test]
    fn terminal_correction_is_typed_incident_and_disconnect_alone_is_not() {
        let mut f = Fixture::new();
        f.settled();
        let mut fact = f.fact(Some(MarketStatusV1::Resolved));
        let m = fact.market.as_mut().unwrap();
        m.winning_shares = 5;
        m.resolution_ref = resolution_reference(&f.state, &f.state.markets[0])
            .unwrap()
            .unwrap();
        m.paid_winnings = 7;
        f.state.connected = false;
        f.state.markets[0].eligible_to_settle = false;
        f.refresh();
        assert!(decode_overlay(
            &f.plan(&f.feedback(vec![fact.clone()], 100), &[], None)
                .unwrap()
                .overlay
        )
        .unwrap()
        .incidents
        .is_empty());
        f.state.markets[0].pending = PendingOutcomeV1::FalsePremise;
        f.state.markets[0].eligible_to_settle = false;
        f.refresh();
        let e = f.plan(&f.feedback(vec![fact], 101), &[], None).unwrap();
        assert!(e.intents.is_empty());
        assert_eq!(decode_overlay(&e.overlay).unwrap().incidents.len(), 1);
    }
    #[test]
    fn exact_anchor_chain_digest_and_canonical_codecs_are_required() {
        let f = Fixture::new();
        let mut fb = f.feedback(vec![f.fact(None)], 100);
        fb.source_anchor.cursor.seq += 1;
        assert!(f.plan(&fb, &[], None).is_err());
        fb = f.feedback(vec![f.fact(None)], 100);
        fb.program = [7; 32];
        assert!(f.plan(&fb, &[], None).is_err());
        let fb = f.feedback(vec![f.fact(None)], 100);
        let mut bad = fb.clone();
        bad.snapshot.push(b' ');
        bad.snapshot_digest = digest_bytes(&bad.snapshot);
        assert!(f.plan(&bad, &[], None).is_err());
        let c = command(&f.plan(&fb, &[], None).unwrap());
        let mut bytes = encode_command(&c).unwrap();
        bytes.push(b' ');
        assert!(decode_command(&bytes).is_err());
    }
    #[test]
    fn unsigned_maxima_roundtrip_and_counter_overflow_refused() {
        let f = Fixture::new();
        let mut fact = f.fact(Some(MarketStatusV1::Paused));
        let m = fact.market.as_mut().unwrap();
        m.outcome_shares = vec![u128::MAX; 2];
        m.epoch = u32::MAX;
        m.lifecycle_seq = u64::MAX;
        m.event_seq = u64::MAX;
        m.admission_deadline_slot = u64::MAX;
        let fb = f.feedback(vec![fact], u64::MAX);
        let snapshot = decode_snapshot(&fb.snapshot).unwrap();
        assert_eq!(
            snapshot.facts[0].market.as_ref().unwrap().outcome_shares[0],
            u128::MAX
        );
        assert!(f.plan(&fb, &[], None).is_err());
        let fb = f.feedback(vec![f.fact(None)], u64::MAX);
        assert!(f.plan(&fb, &[], None).is_err());
    }
    #[test]
    fn zero_policy_and_future_source_ts_are_refused() {
        let mut f = Fixture::new();
        let fb = f.feedback(vec![f.fact(None)], 100);
        assert!(plan_feedback(
            FeedbackContext {
                projection: &f.projection,
                previous: None,
                intents: &[],
                source_fault: None
            },
            &fb,
            &f.config,
            &f.anchor,
            PlannerPolicy {
                admission_window_slots: 0
            }
        )
        .is_err());
        f.anchor = encode_revision(&RevisionV1 {
            ts: 3_000,
            ..decode_normalized(&f.anchor).unwrap()
        })
        .unwrap();
        f.state.last_revision_digest = f.anchor.digest;
        f.refresh();
        assert!(f
            .plan(&f.feedback(vec![f.fact(None)], 100), &[], None)
            .unwrap()
            .intents
            .is_empty());
    }
    #[test]
    fn previous_finalized_overlay_cannot_regress_context_or_counters() {
        let mut f = Fixture::new();
        f.settled();
        let mut fact = f.fact(Some(MarketStatusV1::Resolved));
        let market = fact.market.as_mut().unwrap();
        market.winning_shares = 5;
        market.resolution_ref = resolution_reference(&f.state, &f.state.markets[0])
            .unwrap()
            .unwrap();
        market.paid_winnings = 7;
        let fb = f.feedback(vec![fact.clone()], 100);
        let effects = f.plan(&fb, &[], None).unwrap();
        let previous = RuntimeOverlay {
            basis: fb,
            bytes: effects.overlay,
            digest: effects.overlay_digest,
            source_fault: None,
        };
        let plan = |feedback: &FinalizedFeedback| {
            plan_feedback(
                FeedbackContext {
                    projection: &f.projection,
                    previous: Some(&previous),
                    intents: &[],
                    source_fault: None,
                },
                feedback,
                &f.config,
                &f.anchor,
                PlannerPolicy {
                    admission_window_slots: 50,
                },
            )
        };
        assert_eq!(
            plan(&f.feedback(vec![fact.clone()], 99)).unwrap_err(),
            PlannerError::Regression
        );
        fact.market.as_mut().unwrap().paid_winnings = 6;
        assert_eq!(
            plan(&f.feedback(vec![fact.clone()], 101)).unwrap_err(),
            PlannerError::Regression
        );
        fact.market.as_mut().unwrap().paid_winnings = 8;
        assert!(plan(&f.feedback(vec![fact.clone()], 101))
            .unwrap()
            .intents
            .is_empty());
        fact.market.as_mut().unwrap().lifecycle_seq += 1;
        assert_eq!(
            plan(&f.feedback(vec![fact], 102)).unwrap_err(),
            PlannerError::Regression
        );
    }
    #[test]
    fn epoch_maximum_does_not_invalidate_a_pause_postcondition() {
        let mut f = Fixture::new();
        f.state.connected = false;
        f.refresh();
        let mut fact = f.fact(Some(MarketStatusV1::Open));
        fact.market.as_mut().unwrap().epoch = u32::MAX;
        let effects = f
            .plan(&f.feedback(vec![fact.clone()], 100), &[], None)
            .unwrap();
        let old = intent(&f, &effects.intents[0], TransportState::Unknown);
        let market = fact.market.as_mut().unwrap();
        market.status = MarketStatusV1::Paused;
        market.lifecycle_seq += 1;
        market.event_seq += 1;
        let effects = f.plan(&f.feedback(vec![fact], 101), &[old], None).unwrap();
        assert!(effects.intents.is_empty());
        assert_eq!(effects.observations.len(), 1);
    }
    #[test]
    fn terminal_incident_stops_actions_for_the_entire_source() {
        let mut f = Fixture::new();
        f.anchor = encode_revision(&revision(
            5,
            ActionV1::Inert(crate::events::InertKindV1::Comment),
            None,
            [1, 0],
        ))
        .unwrap();
        let effects = reduce(Some(&f.projection), &f.anchor, &f.config).unwrap();
        f.projection = Projection {
            cursor: f.anchor.key,
            digest: digest_bytes(&effects.projection),
            bytes: effects.projection,
        };
        f.state = decode_projection(&f.projection, &f.config).unwrap();
        assert_eq!(f.state.markets.len(), 2);
        f.state.markets[0].pending = PendingOutcomeV1::FalsePremise;
        f.refresh();
        let mut terminal = f.fact(Some(MarketStatusV1::Resolved));
        let market = terminal.market.as_mut().unwrap();
        market.winning_shares = 5;
        market.resolution_ref = [23; 32];
        let open = f.fact_for(1, Some(MarketStatusV1::Open));
        let effects = f
            .plan(&f.feedback(vec![terminal, open], 100), &[], None)
            .unwrap();
        assert_eq!(decode_overlay(&effects.overlay).unwrap().incidents.len(), 1);
        assert!(
            effects.intents.is_empty(),
            "a terminal contradiction requires operator incident handling"
        );
    }
    #[test]
    fn store_feedback_is_atomic_reopens_and_never_fakes_native_events() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path: PathBuf = std::env::temp_dir().join(format!(
            "fp002-planner-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let db = path.join("store.sqlite");
        let f = Fixture::new();
        let fb = f.feedback(vec![f.fact(None)], 100);
        let mut store = Store::open(&db).unwrap();
        store.bind_chain(fb.genesis, fb.program).unwrap();
        store
            .apply_event(&f.anchor, |_| {
                Ok(ApplyEffects {
                    projection: f.projection.bytes.clone(),
                    intents: vec![],
                    quarantine: vec![],
                })
            })
            .unwrap();
        assert!(store
            .apply_chain_feedback(&fb, |ctx| {
                let _ = plan_feedback(
                    ctx,
                    &fb,
                    &f.config,
                    &f.anchor,
                    PlannerPolicy {
                        admission_window_slots: 50,
                    },
                )
                .unwrap();
                Err("synthetic rollback".into())
            })
            .is_err());
        assert!(store.runtime_overlay(7, 91).unwrap().is_none());
        assert!(store.eligible_intents().unwrap().is_empty());
        assert_eq!(store.context_floor().unwrap(), 0);
        store
            .apply_chain_feedback(&fb, |ctx| {
                plan_feedback(
                    ctx,
                    &fb,
                    &f.config,
                    &f.anchor,
                    PlannerPolicy {
                        admission_window_slots: 50,
                    },
                )
                .map_err(|e| e.to_string())
            })
            .unwrap();
        let before = store.runtime_overlay(7, 91).unwrap().unwrap();
        let draft = store.eligible_intents().unwrap()[0].clone();
        drop(store);
        let store = Store::open(&db).unwrap();
        assert_eq!(store.runtime_overlay(7, 91).unwrap().unwrap(), before);
        assert_eq!(
            store.intent(draft.id).unwrap().unwrap().command,
            draft.command
        );
        assert_eq!(store.revisions(7, 91).unwrap().len(), 1);
        assert_eq!(store.projection(7, 91).unwrap().unwrap(), f.projection);
        drop(store);
        fs::remove_dir_all(path).unwrap();
    }
}
