//! Public completed financial views over the Store's committed accounting snapshot.
//! No RPC, authentication, private positions or transport ownership lives here.
use super::accounting::{
    compare_unsigned_ratios, indicative_change, indicative_curve_value_micro, AccountingPeriod,
    AccountingProjection, AnalyticsEvent, AnalyticsEventKind, Availability, CausalEventId,
    ExactRoi, Key, MarketAccounting, PositionAccounting, SignedAmount, UnavailableReason,
};
use super::history::{OriginWitness, VerifiedExternalOriginHistory};
use super::store::{checked_monetary_projection, IndexBinding, IndexSnapshot};
use market_client::{
    bonus::{self, layout, BuyRecord},
    state,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

pub const MAX_SNAPSHOTS: usize = 16;
pub const MAX_ROWS: usize = 10_000;
/// Records one wallet-records response carries (FP-064). The SDK reads it with
/// the shared bounded wire scanner, whose 32,768 JSON tokens fit 19 for the
/// envelope and 9 per record: 3,638 records at most. A wallet with more is
/// unavailable, never truncated.
pub const MAX_BONUS_RECORDS: usize = 3_600;
pub const MAX_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_CACHE_BYTES: usize = 32 * 1024 * 1024;
pub const SNAPSHOT_TTL_SECONDS: u64 = 300;
static SNAPSHOT_SEQUENCE: AtomicU64 = AtomicU64::new(1);
const MAX_COVERAGE_ORIGIN_BYTES: usize = 65_536;
const COVERAGE_ORIGIN_SCHEMA: &str = "flashpoint.coverage-origin/v1";

/// Committed origin provenance, not a new cryptographic witness. The Store's
/// activation owner still verifies authenticity, history and monetary rebuild.
/// This type cannot be deserialized or constructed from a declaration/frontier.
#[derive(Clone, Debug, Serialize)]
#[serde(transparent)]
pub struct CoverageOrigin {
    wire: CoverageOriginWire,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CoverageOriginWire {
    schema: String,
    binding: CoverageBindingWire,
    origin_slot: String,
    census_slot: String,
    census_digest: [u8; 32],
    to: String,
    proof: CoverageProofWire,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CoverageBindingWire {
    genesis: [u8; 32],
    program: [u8; 32],
    abi_digest: [u8; 32],
    manifest_digest: [u8; 32],
}
impl From<&IndexBinding> for CoverageBindingWire {
    fn from(binding: &IndexBinding) -> Self {
        Self {
            genesis: binding.genesis,
            program: binding.program,
            abi_digest: binding.abi_digest,
            manifest_digest: binding.manifest_digest,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
enum CoverageProofWire {
    #[serde(rename = "local-genesis")]
    LocalGenesis {
        elf_digest: [u8; 32],
        genesis_config_digest: [u8; 32],
        initial_census_digest: [u8; 32],
    },
    #[serde(rename = "external-genesis")]
    ExternalGenesis {
        native_artifact_digest: [u8; 32],
        source_contract_digest: [u8; 32],
        runtime_semantics_digest: [u8; 32],
        slot_zero_anchor: [u8; 32],
        pinned_blockhash: [u8; 32],
        deploy_slot: String,
        config_sequence: String,
        produced_blocks: String,
        checked_transactions: String,
    },
}
fn canonical_slot(value: &str) -> Result<u64, ReadApiError> {
    let slot = value.parse::<u64>().map_err(|_| ReadApiError::Accounting)?;
    if slot.to_string() != value {
        return Err(ReadApiError::Accounting);
    }
    Ok(slot)
}
fn coverage_binding(binding: &IndexBinding) -> Result<(), ReadApiError> {
    if binding.genesis == [0; 32]
        || binding.program != market_client::ID.to_bytes()
        || binding.abi_digest != super::run::abi_digest()
        || binding.manifest_digest == [0; 32]
    {
        return Err(ReadApiError::Accounting);
    }
    Ok(())
}
impl CoverageOrigin {
    pub fn from_local(
        witness: &OriginWitness,
        binding: &IndexBinding,
        to: u64,
        census_bytes: &[u8],
    ) -> Result<Self, ReadApiError> {
        if witness.slot != 0
            || witness.signature.is_some()
            || witness.genesis != binding.genesis
            || witness.program != binding.program
            || witness.abi_digest != binding.abi_digest
        {
            return Err(ReadApiError::Accounting);
        }
        let origin = Self {
            wire: CoverageOriginWire {
                schema: COVERAGE_ORIGIN_SCHEMA.into(),
                binding: binding.into(),
                origin_slot: witness.slot.to_string(),
                census_slot: to.to_string(),
                census_digest: Sha256::digest(census_bytes).into(),
                to: to.to_string(),
                proof: CoverageProofWire::LocalGenesis {
                    elf_digest: witness.elf_digest,
                    genesis_config_digest: witness.genesis_config_digest,
                    initial_census_digest: witness.initial_census_digest,
                },
            },
        };
        origin.validate(binding, to, census_bytes)?;
        Ok(origin)
    }
    pub fn from_external(
        proof: &VerifiedExternalOriginHistory,
        binding: &IndexBinding,
        to: u64,
        census_bytes: &[u8],
    ) -> Result<Self, ReadApiError> {
        let declaration = proof.declaration();
        if proof.genesis() != binding.genesis
            || proof.program() != binding.program
            || declaration.abi_digest != binding.abi_digest
            || proof.census_slot() != to
            || proof.bootstrap().census_slot() != to
        {
            return Err(ReadApiError::Accounting);
        }
        let origin = Self {
            wire: CoverageOriginWire {
                schema: COVERAGE_ORIGIN_SCHEMA.into(),
                binding: binding.into(),
                origin_slot: proof.origin_slot().to_string(),
                census_slot: proof.census_slot().to_string(),
                census_digest: proof.census_digest(),
                to: to.to_string(),
                proof: CoverageProofWire::ExternalGenesis {
                    native_artifact_digest: declaration.native_artifact_digest,
                    source_contract_digest: declaration.source_contract_digest,
                    runtime_semantics_digest: declaration.runtime_semantics_digest,
                    slot_zero_anchor: proof.slot_zero_anchor(),
                    pinned_blockhash: declaration.pinned_blockhash,
                    deploy_slot: proof.bootstrap().deploy().slot.to_string(),
                    config_sequence: proof.bootstrap().config_sequence().to_string(),
                    produced_blocks: proof.produced_blocks().to_string(),
                    checked_transactions: proof.checked_transactions().to_string(),
                },
            },
        };
        origin.validate(binding, to, census_bytes)?;
        Ok(origin)
    }
    pub fn origin_slot(&self) -> u64 {
        // All construction and persisted decoding validate canonical strings.
        self.wire
            .origin_slot
            .parse()
            .expect("validated coverage origin")
    }
    pub fn census_slot(&self) -> u64 {
        self.wire
            .census_slot
            .parse()
            .expect("validated coverage census")
    }
    pub fn to(&self) -> u64 {
        self.wire.to.parse().expect("validated coverage endpoint")
    }
    pub fn to_value(&self) -> Result<Value, ReadApiError> {
        serde_json::to_value(self).map_err(|_| ReadApiError::Accounting)
    }
    fn validate(
        &self,
        binding: &IndexBinding,
        to: u64,
        census_bytes: &[u8],
    ) -> Result<(), ReadApiError> {
        coverage_binding(binding)?;
        let wire = &self.wire;
        let census =
            super::run::decode_census(census_bytes).map_err(|_| ReadApiError::Accounting)?;
        if wire.schema != COVERAGE_ORIGIN_SCHEMA
            || wire.binding.genesis != binding.genesis
            || wire.binding.program != binding.program
            || wire.binding.abi_digest != binding.abi_digest
            || wire.binding.manifest_digest != binding.manifest_digest
            || canonical_slot(&wire.origin_slot)? != 0
            || canonical_slot(&wire.census_slot)? != to
            || canonical_slot(&wire.to)? != to
            || census.context_slot != to
            || to == 0
            || wire.census_digest != <[u8; 32]>::from(Sha256::digest(census_bytes))
        {
            return Err(ReadApiError::Accounting);
        }
        match &wire.proof {
            CoverageProofWire::LocalGenesis {
                elf_digest,
                genesis_config_digest,
                initial_census_digest,
            } if [*elf_digest, *genesis_config_digest, *initial_census_digest]
                .contains(&[0; 32]) =>
            {
                Err(ReadApiError::Accounting)
            }
            CoverageProofWire::LocalGenesis { .. } => Ok(()),
            CoverageProofWire::ExternalGenesis {
                native_artifact_digest,
                source_contract_digest,
                runtime_semantics_digest,
                slot_zero_anchor,
                pinned_blockhash,
                deploy_slot,
                config_sequence,
                produced_blocks,
                checked_transactions,
            } => {
                let deploy = canonical_slot(deploy_slot)?;
                if [
                    *native_artifact_digest,
                    *source_contract_digest,
                    *runtime_semantics_digest,
                    *slot_zero_anchor,
                    *pinned_blockhash,
                ]
                .contains(&[0; 32])
                    || deploy == 0
                    || deploy > to
                    || canonical_slot(config_sequence)? == 0
                    || canonical_slot(produced_blocks)? == 0
                    || canonical_slot(checked_transactions)? == 0
                {
                    Err(ReadApiError::Accounting)
                } else {
                    Ok(())
                }
            }
        }
    }
}

// Explicit compatibility for the original six-field local cursor. A tagged
// external proof, continuity record or declaration cannot pass this schema.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyLocalWitnessWire {
    genesis: [u8; 32],
    program: [u8; 32],
    abi_digest: [u8; 32],
    elf_digest: [u8; 32],
    genesis_config_digest: [u8; 32],
    initial_census_digest: [u8; 32],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PersistedCoverageWire {
    complete: bool,
    origin_admitted: bool,
    as_of: String,
    census_slot: String,
    #[serde(rename = "reason")]
    _reason: Option<String>,
    origin: Option<CoverageOriginWire>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyCursorWire {
    finalized: LegacyScanWire,
    #[serde(rename = "confirmed")]
    _confirmed: Option<Value>,
    witness: LegacyLocalWitnessWire,
}
#[derive(Deserialize)]
struct LegacyScanWire {
    origin_scanned: bool,
    #[serde(flatten)]
    _remaining_scan_state: std::collections::BTreeMap<String, Value>,
}
fn snapshot_origin(
    snapshot: &IndexSnapshot,
    coverage: &Value,
) -> Result<CoverageOrigin, ReadApiError> {
    let binding = snapshot.binding.as_ref().ok_or(ReadApiError::Accounting)?;
    // Decode directly from bytes: Value would discard duplicate fields before
    // the closed provenance decoder could reject a contradictory origin.
    let document: PersistedCoverageWire =
        serde_json::from_slice(&snapshot.coverage).map_err(|_| ReadApiError::Accounting)?;
    if !document.complete
        || !document.origin_admitted
        || canonical_slot(&document.as_of)? != snapshot.watermark
        || canonical_slot(&document.census_slot)? != snapshot.watermark
    {
        return Err(ReadApiError::Accounting);
    }
    if let Some(value) = coverage.get("origin") {
        let wire = document.origin.ok_or(ReadApiError::Accounting)?;
        let origin = CoverageOrigin { wire };
        origin.validate(binding, snapshot.watermark, &snapshot.census)?;
        if origin.to_value()? != *value {
            return Err(ReadApiError::Accounting);
        }
        return Ok(origin);
    }
    let cursor: LegacyCursorWire =
        serde_json::from_slice(&snapshot.cursor).map_err(|_| ReadApiError::Accounting)?;
    if !cursor.finalized.origin_scanned {
        return Err(ReadApiError::Accounting);
    }
    let witness = cursor.witness;
    CoverageOrigin::from_local(
        &OriginWitness {
            genesis: witness.genesis,
            program: witness.program,
            abi_digest: witness.abi_digest,
            elf_digest: witness.elf_digest,
            slot: 0,
            signature: None,
            genesis_config_digest: witness.genesis_config_digest,
            initial_census_digest: witness.initial_census_digest,
        },
        binding,
        snapshot.watermark,
        &snapshot.census,
    )
}

/// Native provenance check for the private SAME-transaction reconstruction reader.
/// FinancialReadModel::from_snapshot may return Ok with unavailable coverage;
/// structural closure requires this decoder's success explicitly.
pub(crate) fn validate_reconstruction_coverage(
    snapshot: &IndexSnapshot,
) -> Result<(), ReadApiError> {
    let raw: Value =
        serde_json::from_slice(&snapshot.coverage).map_err(|_| ReadApiError::Accounting)?;
    snapshot_origin(snapshot, &raw)?;
    Ok(())
}

/// Generic batches may publish complete local prefixes through the existing
/// compatibility decoder. External provenance is only a serialized declaration
/// here; authentic external activation has no implemented publication lane.
pub(super) fn validate_generic_publication(snapshot: &IndexSnapshot) -> Result<(), ReadApiError> {
    let coverage: Value = serde_json::from_slice(&snapshot.coverage).unwrap_or(Value::Null);
    if coverage["complete"].as_bool() != Some(true) {
        return Ok(());
    }
    let origin = snapshot_origin(snapshot, &coverage)?;
    match origin.wire.proof {
        CoverageProofWire::LocalGenesis { .. } => Ok(()),
        CoverageProofWire::ExternalGenesis { .. } => Err(ReadApiError::Accounting),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadApiError {
    Accounting,
    Integrity,
    InvalidLimit,
    InvalidQuery,
    InvalidCursor,
    CursorContext,
    ExpiredCursor,
    SnapshotCapacity,
    ClockOverflow,
}
impl std::fmt::Display for ReadApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "financial read refused: {self:?}")
    }
}
impl std::error::Error for ReadApiError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadPeriod {
    SevenDays,
    AllTime,
    Match { source_id: u8, fixture_id: u64 },
}
impl ReadPeriod {
    fn accounting(self, as_of_unix: i64) -> AccountingPeriod {
        match self {
            Self::SevenDays => AccountingPeriod::SevenDays { as_of_unix },
            Self::AllTime => AccountingPeriod::AllTime,
            Self::Match {
                source_id,
                fixture_id,
            } => AccountingPeriod::Match {
                source_id,
                fixture_id,
            },
        }
    }
    fn wire(self) -> String {
        match self {
            Self::SevenDays => "7d".into(),
            Self::AllTime => "all-time".into(),
            Self::Match {
                source_id,
                fixture_id,
            } => format!("match:{source_id}:{fixture_id}"),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaderboardMetric {
    Profit,
    Roi,
}
impl LeaderboardMetric {
    fn wire(self) -> &'static str {
        match self {
            Self::Profit => "profit",
            Self::Roi => "roi",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadKind {
    History,
    Portfolio,
    Leaderboard,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadQuery {
    pub kind: ReadKind,
    pub period: ReadPeriod,
    pub wallet: Option<Key>,
    pub metric: LeaderboardMetric,
    pub limit: usize,
}
impl ReadQuery {
    pub fn history() -> Self {
        Self {
            kind: ReadKind::History,
            period: ReadPeriod::SevenDays,
            wallet: None,
            metric: LeaderboardMetric::Profit,
            limit: 25,
        }
    }
    pub fn portfolio(wallet: Key) -> Self {
        Self {
            kind: ReadKind::Portfolio,
            wallet: Some(wallet),
            ..Self::history()
        }
    }
    pub fn leaderboard(metric: LeaderboardMetric) -> Self {
        Self {
            kind: ReadKind::Leaderboard,
            metric,
            ..Self::history()
        }
    }
    fn fingerprint(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(b"flashpoint-financial-read-v1\0");
        hash.update([self.kind as u8, self.metric as u8]);
        hash.update(self.period.wire().as_bytes());
        hash.update([self.wallet.is_some() as u8]);
        if let Some(wallet) = self.wallet {
            hash.update(wallet);
        }
        hash.update((self.limit as u64).to_be_bytes());
        hash.finalize().into()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct RoiDto {
    pub numerator: String,
    pub denominator: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct ReferralDto {
    pub accrued: String,
    pub unswept: String,
    pub swept: String,
    pub claimable: String,
    pub paid: String,
    pub claimed_total: String,
}
/// Every amount/count is nullable: an incomplete row never leaks a partial number.
#[derive(Clone, Debug, Serialize)]
pub struct FinancialRowDto {
    pub kind: &'static str,
    pub wallet: String,
    pub market: Option<String>,
    pub source_id: Option<String>,
    pub fixture_id: Option<String>,
    pub status: Option<&'static str>,
    pub terminal_time: Option<String>,
    pub availability: &'static str,
    pub unknown_reasons: Vec<String>,
    pub gross: Option<String>,
    pub profit: Option<String>,
    pub roi: Option<RoiDto>,
    pub resolved_count: Option<String>,
    pub void_refunded_volume: Option<String>,
    pub buy_count: Option<String>,
    pub winnings: Option<String>,
    pub cashback: Option<String>,
    pub entitlement: Option<String>,
    pub paid: Option<String>,
    pub claimable: Option<String>,
    pub refund: Option<String>,
    pub referral: Option<ReferralDto>,
}
impl FinancialRowDto {
    fn empty(wallet: Key, kind: &'static str, reasons: Vec<String>) -> Self {
        Self {
            kind,
            wallet: address(wallet),
            market: None,
            source_id: None,
            fixture_id: None,
            status: None,
            terminal_time: None,
            availability: if reasons.is_empty() {
                "available"
            } else {
                "unavailable"
            },
            unknown_reasons: reasons,
            gross: None,
            profit: None,
            roi: None,
            resolved_count: None,
            void_refunded_volume: None,
            buy_count: None,
            winnings: None,
            cashback: None,
            entitlement: None,
            paid: None,
            claimable: None,
            refund: None,
            referral: None,
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct CoverageIntervalDto {
    pub from: String,
    pub to: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct CoverageDto {
    pub source: &'static str,
    pub complete: bool,
    pub origin_admitted: Option<bool>,
    pub as_of: String,
    pub census_slot: Option<String>,
    pub intervals: Vec<CoverageIntervalDto>,
    pub unknown_reasons: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct UnitsDto {
    pub amount: &'static str,
    pub roi: &'static str,
    pub terminal_time: &'static str,
}
#[derive(Clone, Debug, Serialize)]
pub struct FinancialPageDto {
    pub version: &'static str,
    pub snapshot_id: String,
    pub period: String,
    pub metric: &'static str,
    pub as_of: String,
    pub as_of_unix: String,
    pub commitment: &'static str,
    pub availability: &'static str,
    pub coverage: CoverageDto,
    pub units: UnitsDto,
    pub rows: Vec<FinancialRowDto>,
    pub total_rows: String,
    pub excluded_wallets: String,
    pub next_cursor: Option<String>,
    pub expires_at: String,
}

#[derive(Clone, Debug)]
pub struct FinancialReadModel {
    projection: AccountingProjection,
    as_of_unix: i64,
    coverage: CoverageDto,
    outcomes: Vec<OutcomeReceipt>,
    bonus_records: BonusRecordIndex,
}

/// Rule-1 (FP-064) buy records of every census market, checked once per model
/// against the census at the watermark, so a request never replays. `None`: no
/// census at the watermark (or a model built without a snapshot) proves nothing.
#[derive(Clone, Debug, Default)]
struct BonusRecordIndex {
    markets: Option<std::collections::BTreeMap<Key, BonusMarketRecords>>,
}
#[derive(Clone, Debug)]
enum BonusMarketRecords {
    /// Rule 0: the market has no records.
    StatusQuo,
    /// Rule 1 with a missing event prefix, or replayed records the census
    /// Market or a census Position refutes.
    Unavailable,
    /// Rule 1 whose replay matched the census Market and every census
    /// Position: each buyer's position chain and records in chain order.
    Verified {
        market_id: [u8; 32],
        wallets: std::collections::BTreeMap<Key, ([u8; 32], Vec<BuyRecord>)>,
    },
}
impl BonusRecordIndex {
    fn from_snapshot(snapshot: &IndexSnapshot) -> Self {
        use anchor_lang::Discriminator;
        let markets = (|| {
            let census = super::run::decode_census(&snapshot.census).ok()?;
            if census.context_slot != snapshot.watermark {
                return None;
            }
            let mut markets = std::collections::BTreeMap::new();
            let mut positions = std::collections::BTreeMap::<Key, Vec<state::Position>>::new();
            for row in &census.accounts {
                if row.account.data.starts_with(state::Market::DISCRIMINATOR) {
                    let market: state::Market = crate::reconcile::decode(&row.account).ok()?;
                    markets.insert(row.pubkey, market);
                } else if row.account.data.starts_with(state::Position::DISCRIMINATOR) {
                    let position: state::Position = crate::reconcile::decode(&row.account).ok()?;
                    positions
                        .entry(position.market.to_bytes())
                        .or_default()
                        .push(position);
                }
            }
            // Only rule-1 markets have records: a census without one costs no
            // second replay.
            let mut sets = if markets
                .values()
                .any(|market| market._reserved[layout::MARKET_RULE] == bonus::RULE_LATE_BONUS)
            {
                super::accounting::late_bonus_record_sets(snapshot).ok()?
            } else {
                Default::default()
            };
            Some(
                markets
                    .into_iter()
                    .map(|(key, market)| {
                        let positions = positions.remove(&key).unwrap_or_default();
                        let records = Self::market(&market, sets.remove(&key), &positions);
                        (key, records)
                    })
                    .collect(),
            )
        })();
        Self { markets }
    }
    /// The rule comes from the census Market, never from the replay map: a
    /// rule-1 market with a missing prefix has no replay entry either.
    fn market(
        market: &state::Market,
        rows: Option<Vec<(Key, BuyRecord)>>,
        positions: &[state::Position],
    ) -> BonusMarketRecords {
        match market._reserved[layout::MARKET_RULE] {
            bonus::RULE_STATUS_QUO => return BonusMarketRecords::StatusQuo,
            bonus::RULE_LATE_BONUS => {}
            _ => return BonusMarketRecords::Unavailable,
        }
        let Some(rows) = rows else {
            return BonusMarketRecords::Unavailable;
        };
        let replayed = crate::bonus::wallet_records(&rows);
        if crate::bonus::market_records(market, &replayed).is_err() {
            return BonusMarketRecords::Unavailable;
        }
        // Grouped once, so each position check reads only its own rows.
        let mut buyers = std::collections::BTreeMap::<Key, Vec<_>>::new();
        for row in replayed {
            buyers
                .entry(row.authority.to_bytes())
                .or_default()
                .push(row);
        }
        let mut wallets = std::collections::BTreeMap::new();
        for position in positions {
            let own = buyers
                .remove(&position.authority.to_bytes())
                .unwrap_or_default();
            let (Ok(records), Ok(chain)) = (
                crate::bonus::position_records(market, position, &own),
                bonus::decode_position_chain(&position._reserved),
            ) else {
                return BonusMarketRecords::Unavailable;
            };
            wallets.insert(position.authority.to_bytes(), (chain, records));
        }
        // A buyer the census holds no position for is not a wallet without records.
        if !buyers.is_empty() {
            return BonusMarketRecords::Unavailable;
        }
        BonusMarketRecords::Verified {
            market_id: market.market_id,
            wallets,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalyticsRoot {
    Market(Key),
    Wallet(Key),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalyticsView {
    History,
    Holders,
    Positions,
    Activity,
    Results,
    Summary,
}
pub type MarketAnalyticsView = AnalyticsView;
pub type WalletAnalyticsView = AnalyticsView;
impl AnalyticsView {
    pub fn wire(self) -> &'static str {
        match self {
            Self::History => "history",
            Self::Holders => "holders",
            Self::Positions => "positions",
            Self::Activity => "activity",
            Self::Results => "results",
            Self::Summary => "summary",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketResultMetric {
    Multiple,
    Profit,
}
impl MarketResultMetric {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Multiple => "multiple",
            Self::Profit => "profit",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnalyticsQuery {
    pub root: AnalyticsRoot,
    pub view: AnalyticsView,
    pub period: ReadPeriod,
    pub outcome: Option<u8>,
    pub metric: Option<MarketResultMetric>,
    pub limit: usize,
}
impl AnalyticsQuery {
    fn fingerprint(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(b"flashpoint-analytics-page-v1\0");
        match self.root {
            AnalyticsRoot::Market(key) => {
                hash.update([0]);
                hash.update(key);
            }
            AnalyticsRoot::Wallet(key) => {
                hash.update([1]);
                hash.update(key);
            }
        }
        hash.update([self.view as u8]);
        hash.update(self.period.wire().as_bytes());
        hash.update([self.outcome.unwrap_or(u8::MAX)]);
        hash.update([self.metric.map_or(u8::MAX, |metric| metric as u8)]);
        hash.update((self.limit as u64).to_be_bytes());
        // Changing the showcase threshold changes every associated page cursor.
        hash.update(MULTIPLE_MIN_GROSS_MICRO.to_be_bytes());
        hash.finalize().into()
    }
    fn validate(&self) -> Result<(), ReadApiError> {
        if !(1..=100).contains(&self.limit) {
            return Err(ReadApiError::InvalidLimit);
        }
        let valid = match self.root {
            AnalyticsRoot::Market(_) => {
                self.period == ReadPeriod::AllTime
                    && self.view != AnalyticsView::Summary
                    && match self.view {
                        AnalyticsView::Holders => self.outcome.is_some() && self.metric.is_none(),
                        AnalyticsView::History => self.metric.is_none(),
                        AnalyticsView::Results => self.outcome.is_none() && self.metric.is_some(),
                        _ => self.outcome.is_none() && self.metric.is_none(),
                    }
            }
            AnalyticsRoot::Wallet(_) => {
                self.outcome.is_none()
                    && self.metric.is_none()
                    && matches!(
                        self.view,
                        AnalyticsView::Positions
                            | AnalyticsView::Activity
                            | AnalyticsView::History
                            | AnalyticsView::Summary
                    )
                    && (!matches!(
                        self.view,
                        AnalyticsView::Positions | AnalyticsView::Activity
                    ) || self.period != ReadPeriod::SevenDays)
            }
        };
        if valid {
            Ok(())
        } else {
            Err(ReadApiError::InvalidQuery)
        }
    }
}
pub const MULTIPLE_MIN_GROSS_MICRO: u64 = 10_000_000;

#[derive(Clone, Debug, Serialize)]
pub struct AnalyticsBindingDto {
    pub genesis: Option<String>,
    pub program: Option<String>,
    pub wallet: Option<String>,
    pub market: Option<String>,
    pub market_id: Option<String>,
    pub terms_hash: Option<String>,
    pub outcome_ids: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct CausalEventIdDto {
    pub slot: String,
    pub block_ordinal: String,
    pub outer_index: String,
    pub inner_ordinal: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct AnalyticsHistoryRowDto {
    pub market: String,
    pub market_id: String,
    pub terms_hash: String,
    pub outcome_id: String,
    pub causal_id: CausalEventIdDto,
    pub event_kind: &'static str,
    pub block_time: Option<String>,
    pub stored_p_q64: Option<String>,
    pub authority: Option<String>,
    pub gross_micro: Option<String>,
    pub shares_q64: Option<String>,
    pub availability: &'static str,
    pub unknown_reasons: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct AnalyticsActivityRowDto {
    pub market: String,
    pub market_id: String,
    pub terms_hash: String,
    pub causal_id: CausalEventIdDto,
    pub event_kind: &'static str,
    pub block_time: Option<String>,
    pub authority: Option<String>,
    pub outcome_id: Option<String>,
    pub gross_micro: Option<String>,
    pub shares_q64: Option<String>,
    pub stored_p_q64: Option<String>,
    pub availability: &'static str,
    pub unknown_reasons: Vec<String>,
}
/// The entry marker is this exact lifetime basis, not a quote or a stored-p.
#[derive(Clone, Debug, Serialize)]
pub struct AnalyticsEntryPriceDto {
    pub gross_micro: String,
    pub shares_q64: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct AnalyticsOutcomePositionDto {
    pub outcome_id: String,
    pub shares_q64: Option<String>,
    pub entry_gross_micro: Option<String>,
    pub average_entry: Option<AnalyticsEntryPriceDto>,
    pub current_price_q64: Option<String>,
    pub price_as_of_slot: Option<String>,
    pub price_as_of_unix: Option<String>,
    pub indicative_curve_value_micro: Option<String>,
    pub reference_change_num: Option<String>,
    pub reference_change_den_micro: Option<String>,
    pub availability: &'static str,
    pub unknown_reasons: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct AnalyticsPositionRowDto {
    pub wallet: String,
    pub market: String,
    pub market_id: String,
    pub terms_hash: String,
    pub source_id: String,
    pub fixture_id: String,
    pub status: &'static str,
    pub availability: &'static str,
    pub unknown_reasons: Vec<String>,
    pub gross_micro: Option<String>,
    pub buy_count: Option<String>,
    pub outcomes: Vec<AnalyticsOutcomePositionDto>,
    pub indicative_availability: &'static str,
    pub indicative_unknown_reasons: Vec<String>,
    pub indicative_curve_value_micro: Option<String>,
    pub reference_change_num: Option<String>,
    pub reference_change_den_micro: Option<String>,
    pub terminal_time: Option<String>,
    pub winnings_micro: Option<String>,
    pub cashback_micro: Option<String>,
    pub entitlement_micro: Option<String>,
    pub profit_micro: Option<String>,
    pub roi: Option<RoiDto>,
    pub result_multiple: Option<RoiDto>,
    pub refund_micro: Option<String>,
    pub paid_micro: Option<String>,
    pub claimable_micro: Option<String>,
}

fn analytics_position_order_amount(
    row: &AnalyticsPositionRowDto,
    view: AnalyticsView,
    outcome: Option<u8>,
) -> Result<Option<u128>, ReadApiError> {
    let amount = match view {
        AnalyticsView::Holders => {
            let selected = outcome.ok_or(ReadApiError::InvalidQuery)?.to_string();
            row.outcomes
                .iter()
                .find(|value| value.outcome_id == selected)
                .ok_or(ReadApiError::Accounting)?
                .shares_q64
                .as_deref()
        }
        AnalyticsView::Positions => row.gross_micro.as_deref(),
        _ => return Err(ReadApiError::InvalidQuery),
    };
    amount
        .map(str::parse::<u128>)
        .transpose()
        .map_err(|_| ReadApiError::Accounting)
}

#[derive(Clone, Debug, Serialize)]
pub struct AnalyticsSummaryRowDto {
    pub wallet: String,
    pub availability: &'static str,
    pub unknown_reasons: Vec<String>,
    pub gross_micro: Option<String>,
    pub profit_micro: Option<String>,
    pub roi: Option<RoiDto>,
    pub resolved_count: Option<String>,
    pub void_refunded_volume_micro: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnalyticsRowDto {
    History(AnalyticsHistoryRowDto),
    Activity(AnalyticsActivityRowDto),
    Position(AnalyticsPositionRowDto),
    Result(AnalyticsPositionRowDto),
    Summary(AnalyticsSummaryRowDto),
}
#[derive(Clone, Debug, Serialize)]
pub struct AnalyticsSnapshot {
    pub schema_version: u8,
    pub snapshot_id: String,
    pub expires_at: String,
    pub binding: AnalyticsBindingDto,
    pub view: &'static str,
    pub period: String,
    pub metric: Option<&'static str>,
    pub outcome: Option<String>,
    pub as_of: String,
    pub as_of_unix: Option<String>,
    pub commitment: &'static str,
    pub availability: &'static str,
    pub coverage: CoverageDto,
    pub rows: Vec<AnalyticsRowDto>,
    pub total_rows: String,
    pub next_cursor: Option<String>,
}

/// Public evidence data, never a native observation or signing capability.
#[derive(Clone, Debug, Serialize)]
struct OutcomeReceiptDto {
    signature: String,
    slot: String,
    block_ordinal: String,
    block_hash: String,
    block_time: Option<String>,
    finality: &'static str,
    fee_payer: String,
    network_fee_lamports: Option<String>,
    network_fee_unknown_reason: Option<&'static str>,
}
#[derive(Clone, Debug, Serialize)]
struct RequestedBuyDto {
    outer_index: String,
    market: String,
    market_id: String,
    buyer: String,
    position: String,
    outcome_id: String,
    reached: &'static str,
}
#[derive(Clone, Debug, Serialize)]
struct OpeningDto {
    outer_index: String,
    opening_type: &'static str,
    requestor: String,
    beneficiary: String,
    subject: String,
    market: Option<String>,
    market_id: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ReceiptExecution {
    Succeeded,
    Failed {
        error: super::transaction::ExecutionFailure,
    },
    Incomplete {
        reason: &'static str,
    },
}
#[derive(Clone, Debug, Serialize)]
struct OutcomeReceipt {
    receipt: OutcomeReceiptDto,
    execution: ReceiptExecution,
    requested_buys: Vec<RequestedBuyDto>,
    openings: Vec<OpeningDto>,
}
#[derive(Clone, Debug, Serialize)]
struct ActivityEventDto {
    kind: &'static str,
    #[serde(flatten)]
    body: AnalyticsActivityRowDto,
}
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum SuccessfulPayload {
    Event {
        event: ActivityEventDto,
        receipt: OutcomeReceiptDto,
    },
    EventlessOpening {
        receipt: OutcomeReceiptDto,
        opening: OpeningDto,
    },
}
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum OutcomeActivityDto {
    SuccessfulEffects {
        availability: &'static str,
        unknown_reasons: Vec<String>,
        payload: SuccessfulPayload,
    },
    FailedAttempt {
        availability: &'static str,
        unknown_reasons: Vec<String>,
        receipt: OutcomeReceiptDto,
        requested_buys: Vec<RequestedBuyDto>,
        error: super::transaction::ExecutionFailure,
    },
    IncompleteEvidence {
        availability: &'static str,
        unknown_reasons: Vec<String>,
        receipt: OutcomeReceiptDto,
        requested_buys: Vec<RequestedBuyDto>,
        requested_openings: Vec<OpeningDto>,
        reason: &'static str,
    },
}
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
enum AnalyticsV2RowDto {
    Legacy(AnalyticsRowDto),
    Outcome(OutcomeActivityDto),
}
#[derive(Clone, Debug, Serialize)]
struct AnalyticsSnapshotV2 {
    schema_version: u8,
    model_version: u16,
    snapshot_id: String,
    expires_at: String,
    binding: AnalyticsBindingDto,
    view: &'static str,
    period: String,
    metric: Option<&'static str>,
    outcome: Option<String>,
    as_of: String,
    as_of_unix: Option<String>,
    commitment: &'static str,
    availability: &'static str,
    coverage: CoverageDto,
    rows: Vec<AnalyticsV2RowDto>,
    total_rows: String,
    next_cursor: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalyticsProtocol {
    V1,
    V2,
}
impl AnalyticsProtocol {
    fn domain(self) -> &'static [u8] {
        match self {
            Self::V1 => b"flashpoint-analytics-root-v1\0",
            Self::V2 => b"flashpoint-analytics-root-v2-model-2\0",
        }
    }
}
fn classification_read_error(error: super::outcome::ClassificationError) -> ReadApiError {
    use super::{outcome::ClassificationError, transaction::TransactionErrorKind, ReceiptError};
    match error {
        ClassificationError::Integrity(_)
        | ClassificationError::Receipt(
            ReceiptError::EnvelopeSlotMismatch | ReceiptError::FinalizedConflict,
        ) => ReadApiError::Integrity,
        ClassificationError::Receipt(ReceiptError::Transaction(error))
            if matches!(
                error.1,
                TransactionErrorKind::SlotMismatch | TransactionErrorKind::SignatureMismatch
            ) =>
        {
            ReadApiError::Integrity
        }
        _ => ReadApiError::Accounting,
    }
}

pub type MarketAnalyticsSnapshot = AnalyticsSnapshot;
pub type WalletAnalyticsSnapshot = AnalyticsSnapshot;
/// Canonical semantic context admitted beside one completed financial row.
/// Numeric identity tags remain exact strings on the public wire.
#[derive(Clone, Debug, Serialize)]
pub struct CompletedPositionContextDto {
    pub kind: &'static str,
    pub wallet: String,
    pub market: String,
    pub market_id: String,
    pub period: String,
    pub source_id: String,
    pub fixture_id: String,
    pub status: &'static str,
    pub k: String,
    pub template_id: String,
    pub template_version: String,
    pub question_key: String,
    pub equalizer_side: String,
    pub equalizer_period: String,
    pub selected_outcome: String,
    pub winning_outcome: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct OpenPositionDto {
    pub market: String,
    pub market_id: String,
    pub status: &'static str,
    pub gross: Option<String>,
    pub buy_count: Option<String>,
    pub shares_q64: Option<Vec<String>>,
    pub availability: &'static str,
    pub unknown_reasons: Vec<String>,
}

/// One rule-1 buy record (FP-064) in exact decimal strings.
#[derive(Clone, Debug, Serialize)]
pub struct BonusBuyRecordDto {
    pub outcome: String,
    pub since: String,
    pub shares: String,
    pub gross: String,
}
/// One wallet's rule-1 buy records on one market at the finalized watermark,
/// in chain order, with the census position chain they hash to.
#[derive(Clone, Debug, Serialize)]
pub struct WalletBonusRecordsDto {
    pub version: &'static str,
    pub commitment: &'static str,
    pub as_of: String,
    pub market: String,
    pub market_id: String,
    pub wallet: String,
    pub buy_count: String,
    pub position_chain: String,
    pub records: Vec<BonusBuyRecordDto>,
}
impl FinancialReadModel {
    pub(crate) fn same_analytics_binding(&self, other: &Self) -> bool {
        self.projection.analytics.genesis == other.projection.analytics.genesis
            && self.projection.analytics.program == other.projection.analytics.program
    }
    fn coverage_reasons(&self, period: ReadPeriod) -> Vec<String> {
        self.coverage
            .unknown_reasons
            .iter()
            .filter(|reason| period == ReadPeriod::SevenDays || *reason != "missing_terminal_time")
            .cloned()
            .collect()
    }
    /// Resolve an immutable market identity through the existing accounting owner.
    pub fn market_address(&self, market_id: [u8; 32]) -> Option<Key> {
        let expected = anchor_lang::prelude::Pubkey::find_program_address(
            &[state::seeds::MARKET, &market_id],
            &market_client::ID,
        )
        .0
        .to_bytes();
        self.projection
            .markets
            .get(&expected)
            .filter(|market| market.market_id == market_id)
            .map(|_| expected)
    }

    /// One wallet's rule-1 buy records on the market at address `market`, in
    /// chain order. A rule-0 market or one the census does not hold is an
    /// invalid query; records the census at the watermark did not prove are
    /// unavailable, never partial. On a proved market a wallet without a census
    /// position has no records.
    pub fn wallet_bonus_records(
        &self,
        market: Key,
        wallet: Key,
    ) -> Result<WalletBonusRecordsDto, ReadApiError> {
        let markets = self
            .bonus_records
            .markets
            .as_ref()
            .ok_or(ReadApiError::Accounting)?;
        let (market_id, wallets) = match markets.get(&market).ok_or(ReadApiError::InvalidQuery)? {
            BonusMarketRecords::StatusQuo => return Err(ReadApiError::InvalidQuery),
            BonusMarketRecords::Unavailable => return Err(ReadApiError::Accounting),
            BonusMarketRecords::Verified { market_id, wallets } => (market_id, wallets),
        };
        let (chain, records) = wallets
            .get(&wallet)
            .map_or((bonus::EMPTY_CHAIN, &[][..]), |(chain, records)| {
                (*chain, records.as_slice())
            });
        if records.len() > MAX_BONUS_RECORDS {
            return Err(ReadApiError::SnapshotCapacity);
        }
        Ok(WalletBonusRecordsDto {
            version: "1",
            commitment: "finalized",
            as_of: self.projection.as_of.to_string(),
            market: address(market),
            market_id: hex(market_id),
            wallet: address(wallet),
            buy_count: records.len().to_string(),
            position_chain: hex(&chain),
            records: records
                .iter()
                .map(|record| BonusBuyRecordDto {
                    outcome: record.outcome.to_string(),
                    since: record.since.to_string(),
                    shares: record.shares.to_string(),
                    gross: record.gross.to_string(),
                })
                .collect(),
        })
    }

    /// Select one completed row from this same frozen history projection, before
    /// pagination. The history owner retains period and amount-availability rules.
    pub fn completed_position(
        &self,
        wallet: Key,
        market_id: [u8; 32],
        period: ReadPeriod,
    ) -> Result<Option<FinancialRowDto>, ReadApiError> {
        let market = address(
            self.market_address(market_id)
                .ok_or(ReadApiError::InvalidQuery)?,
        );
        let query = ReadQuery {
            wallet: Some(wallet),
            period,
            ..ReadQuery::history()
        };
        Ok(self
            .history(&query)?
            .into_iter()
            .find(|row| row.market.as_deref() == Some(market.as_str())))
    }

    /// Admit context from this same frozen projection. The completed history
    /// owner still decides period selection and financial availability.
    pub fn completed_position_context(
        &self,
        wallet: Key,
        market_id: [u8; 32],
        period: ReadPeriod,
    ) -> Result<Option<CompletedPositionContextDto>, ReadApiError> {
        if !self.coverage.complete
            || !self.coverage.unknown_reasons.is_empty()
            || self.coverage.origin_admitted != Some(true)
        {
            return Ok(None);
        }
        let Some(key) = self.market_address(market_id) else {
            return Ok(None);
        };
        let Some(row) = self.completed_position(wallet, market_id, period)? else {
            return Ok(None);
        };
        let market = &self.projection.markets[&key];
        let Some(position) = self.projection.positions.get(&(key, wallet)) else {
            return Ok(None);
        };
        if row.availability != "available"
            || !row.unknown_reasons.is_empty()
            || row.wallet != address(wallet)
            || row.market.as_deref() != Some(address(key).as_str())
            || row.source_id.as_deref() != Some(market.source_id.to_string().as_str())
            || row.fixture_id.as_deref() != Some(market.fixture_id.to_string().as_str())
            || row.status != Some("resolved")
            || market.status != state::status::RESOLVED
            || market.terminal.as_ref().is_none_or(|terminal| {
                terminal.slot > self.projection.as_of || terminal.signature.len() != 64
            })
            || market.k != 2
            || market.template_id != 1
            || market.template_version != 1
            || market.winning_outcome > 1
        {
            return Ok(None);
        }
        // Inspect all eight slots, including the six unused outcomes.
        let mut positive = position
            .shares
            .iter()
            .enumerate()
            .filter(|(_, shares)| **shares > 0);
        let Some((selected, _)) = positive.next() else {
            return Ok(None);
        };
        if selected >= usize::from(market.k) || positive.next().is_some() {
            return Ok(None);
        }
        for side in 1..=2 {
            for question_period in 1..=2 {
                let question =
                    market_client::templates::QuestionSpecV1::equalizer(side, question_period)
                        .map_err(|_| ReadApiError::Accounting)?;
                let bytes = question
                    .canonical_bytes()
                    .map_err(|_| ReadApiError::Accounting)?;
                if market_client::question_key(&bytes) == market.question_key {
                    return Ok(Some(CompletedPositionContextDto {
                        kind: "equalizer",
                        wallet: row.wallet,
                        market: address(key),
                        market_id: hex(&market_id),
                        period: period.wire(),
                        source_id: market.source_id.to_string(),
                        fixture_id: market.fixture_id.to_string(),
                        status: "resolved",
                        k: market.k.to_string(),
                        template_id: market.template_id.to_string(),
                        template_version: market.template_version.to_string(),
                        question_key: hex(&market.question_key),
                        equalizer_side: side.to_string(),
                        equalizer_period: question_period.to_string(),
                        selected_outcome: selected.to_string(),
                        winning_outcome: market.winning_outcome.to_string(),
                    }));
                }
            }
        }
        Ok(None)
    }

    /// Legacy metadata consumers keep their route policy; canonical public
    /// analytics does not require that metadata or its deprecated consent bit.
    pub fn open_positions(&self, wallet: Key) -> Result<Vec<OpenPositionDto>, ReadApiError> {
        let mut rows = Vec::new();
        for ((key, owner), position) in &self.projection.positions {
            if *owner != wallet {
                continue;
            }
            let market = self
                .projection
                .markets
                .get(key)
                .ok_or(ReadApiError::Accounting)?;
            if !matches!(market.status, state::status::OPEN | state::status::PAUSED) {
                continue;
            }
            rows.push(self.open_position_row(*key, position)?);
            if rows.len() > 100 {
                return Err(ReadApiError::SnapshotCapacity);
            }
        }
        Ok(rows)
    }
    /// Direct selection occurs before any unrelated rows or pagination limit.
    pub fn open_position(
        &self,
        wallet: Key,
        market_id: Key,
    ) -> Result<Option<OpenPositionDto>, ReadApiError> {
        let key = self
            .market_address(market_id)
            .ok_or(ReadApiError::InvalidQuery)?;
        let market = self
            .projection
            .markets
            .get(&key)
            .ok_or(ReadApiError::Accounting)?;
        if !matches!(market.status, state::status::OPEN | state::status::PAUSED) {
            return Ok(None);
        }
        self.projection
            .positions
            .get(&(key, wallet))
            .map(|position| self.open_position_row(key, position))
            .transpose()
    }
    fn open_position_row(
        &self,
        key: Key,
        position: &PositionAccounting,
    ) -> Result<OpenPositionDto, ReadApiError> {
        let market = self
            .projection
            .markets
            .get(&key)
            .ok_or(ReadApiError::Accounting)?;
        if self.market_address(market.market_id) != Some(key) || !(2..=8).contains(&market.k) {
            return Err(ReadApiError::Accounting);
        }
        let mut unknown = reasons(&self.projection.availability, ReadPeriod::AllTime);
        unknown.extend(self.coverage_reasons(ReadPeriod::AllTime));
        unknown.extend(reasons(&market.availability, ReadPeriod::AllTime));
        normalize(&mut unknown);
        let available = unknown.is_empty();
        Ok(OpenPositionDto {
            market: address(key),
            market_id: hex(&market.market_id),
            status: if market.status == state::status::OPEN {
                "open"
            } else {
                "paused"
            },
            gross: available.then(|| position.gross.to_string()),
            buy_count: available.then(|| position.buy_count.to_string()),
            shares_q64: available.then(|| {
                position.shares[..usize::from(market.k)]
                    .iter()
                    .map(u128::to_string)
                    .collect()
            }),
            availability: if available {
                "available"
            } else {
                "unavailable"
            },
            unknown_reasons: unknown,
        })
    }
    pub fn from_snapshot(snapshot: &IndexSnapshot, as_of_unix: i64) -> Result<Self, ReadApiError> {
        if snapshot.coverage.len() > MAX_COVERAGE_ORIGIN_BYTES
            || snapshot.cursor.len() > MAX_COVERAGE_ORIGIN_BYTES
        {
            return Err(ReadApiError::SnapshotCapacity);
        }
        let projection = match checked_monetary_projection(snapshot) {
            Ok((projection, _)) => projection,
            Err(error) => {
                // Preserve known identity contradictions before the legacy
                // monetary error boundary erases their source type.
                Self::checked_outcome_receipts(snapshot)?;
                return Err(if error.is_integrity() {
                    ReadApiError::Integrity
                } else {
                    ReadApiError::Accounting
                });
            }
        };
        let mut model = Self::from_projection(projection, as_of_unix)?;
        model.outcomes = model.derive_outcomes(snapshot)?;
        model.bonus_records = BonusRecordIndex::from_snapshot(snapshot);
        let raw: Value = serde_json::from_slice(&snapshot.coverage).unwrap_or(Value::Null);
        model.coverage.source = "committed_snapshot";
        match snapshot_origin(snapshot, &raw) {
            Ok(origin) => {
                model.coverage.origin_admitted = Some(true);
                model.coverage.census_slot = Some(origin.census_slot().to_string());
                if model.coverage.complete {
                    model.coverage.intervals.push(CoverageIntervalDto {
                        from: origin.origin_slot().to_string(),
                        to: origin.to().to_string(),
                    });
                }
            }
            Err(_) => {
                model.coverage.origin_admitted = Some(false);
                model.coverage.complete = false;
                model
                    .coverage
                    .unknown_reasons
                    .push("invalid_coverage_origin".into());
            }
        }
        if let Some(reason) = raw["reason"].as_str() {
            if reason.len() <= 64
                && reason
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            {
                model.coverage.unknown_reasons.push(reason.to_owned());
            } else {
                model
                    .coverage
                    .unknown_reasons
                    .push("invalid_coverage_reason".into());
            }
        }
        normalize(&mut model.coverage.unknown_reasons);
        model.coverage.complete = model.coverage.unknown_reasons.is_empty();
        Ok(model)
    }
    pub fn from_projection(
        projection: AccountingProjection,
        as_of_unix: i64,
    ) -> Result<Self, ReadApiError> {
        as_of_unix
            .checked_sub(7 * 86_400)
            .ok_or(ReadApiError::ClockOverflow)?;
        let unknown_reasons = reasons(&projection.availability, ReadPeriod::SevenDays);
        let coverage = CoverageDto {
            source: "accounting_projection",
            complete: unknown_reasons.is_empty(),
            origin_admitted: None,
            as_of: projection.as_of.to_string(),
            census_slot: None,
            intervals: Vec::new(),
            unknown_reasons,
        };
        Ok(Self {
            projection,
            as_of_unix,
            coverage,
            outcomes: Vec::new(),
            bonus_records: BonusRecordIndex::default(),
        })
    }

    fn checked_outcome_receipts(
        snapshot: &IndexSnapshot,
    ) -> Result<
        Vec<(
            super::store::ReceiptInput,
            super::outcome::ClassifiedReceipt,
        )>,
        ReadApiError,
    > {
        use super::store::RetainedReceiptFailure;
        super::store::validate_retained_snapshot(snapshot)
            .map_err(|_| ReadApiError::SnapshotCapacity)?;
        let mut rows = Vec::new();
        for retained in snapshot
            .canonical_receipts
            .iter()
            .map(|row| &row.context)
            .chain(&snapshot.pending_receipts)
        {
            if snapshot.binding.as_ref().is_some_and(|binding| {
                binding.genesis != retained.genesis || binding.program != retained.program
            }) {
                return Err(ReadApiError::Integrity);
            }
            let input = retained.checked_input().map_err(|error| match error {
                RetainedReceiptFailure::DigestMismatch | RetainedReceiptFailure::SignatureWidth => {
                    ReadApiError::Integrity
                }
                RetainedReceiptFailure::Serialization => ReadApiError::Accounting,
            })?;
            let classified = super::outcome::classify_receipt(
                &input.raw,
                &input.context,
                super::outcome::ValidationMode::GenericConfigured,
            )
            .map_err(classification_read_error)?;
            rows.push((input, classified));
        }
        Ok(rows)
    }
    fn derive_outcomes(
        &self,
        snapshot: &IndexSnapshot,
    ) -> Result<Vec<OutcomeReceipt>, ReadApiError> {
        use super::outcome::{self, EventlessOpening, RequestedReach, TransactionOutcome};
        use super::transaction::{FeeUnknownReason, NetworkFee};
        let markets: Vec<_> = self
            .projection
            .markets
            .iter()
            .map(|(address, market)| outcome::AdmittedMarketIdentity {
                market: *address,
                market_id: market.market_id,
                k: market.k,
            })
            .collect();
        let mut rows = Vec::new();
        for (input, classified) in Self::checked_outcome_receipts(snapshot)? {
            // Generic replay admission never becomes fixed Flashpoint admission.
            if input.context.program != market_client::ID.to_bytes() {
                continue;
            }
            let finalized = input.context.commitment == crate::rpc::Commitment::Finalized;
            let (fee, fee_unknown) = match classified.metadata.network_fee {
                NetworkFee::Known(value) => (Some(value.to_string()), None),
                NetworkFee::Unknown(reason) => (
                    None,
                    Some(match reason {
                        FeeUnknownReason::Missing => "missing",
                        FeeUnknownReason::Null => "null",
                        FeeUnknownReason::InvalidRepresentation => "invalid_representation",
                    }),
                ),
            };
            let requested_buys =
                outcome::requested_buys(&classified, &markets, input.context.program)
                    .into_iter()
                    .map(|buy| RequestedBuyDto {
                        outer_index: buy.outer_index.to_string(),
                        market: address(buy.market),
                        market_id: hex(&buy.market_id),
                        buyer: address(buy.buyer),
                        position: address(buy.position),
                        outcome_id: buy.outcome.to_string(),
                        reached: match buy.reached {
                            RequestedReach::BeforeFailure => "before_failure",
                            RequestedReach::AtFailure => "at_failure",
                            RequestedReach::AfterFailure => "after_failure",
                            RequestedReach::Unknown => "unknown",
                            RequestedReach::Successful => "successful",
                        },
                    })
                    .collect();
            let openings = outcome::direct_openings(&classified)
                .map_err(|_| ReadApiError::Integrity)?
                .into_iter()
                .map(|located| {
                    let (kind, beneficiary, subject, market) = match located.opening {
                        EventlessOpening::Position {
                            market,
                            authority,
                            position,
                        } => ("position", authority, position, Some(market)),
                        EventlessOpening::ReferralAccrual {
                            market,
                            referrer,
                            referral_accrual,
                        } => ("referral_accrual", referrer, referral_accrual, Some(market)),
                        EventlessOpening::ReferrerLedger {
                            referrer,
                            referrer_ledger,
                        } => ("referrer_ledger", referrer, referrer_ledger, None),
                    };
                    OpeningDto {
                        outer_index: located.outer_index.to_string(),
                        opening_type: kind,
                        requestor: address(located.payer),
                        beneficiary: address(beneficiary),
                        subject: address(subject),
                        market: market.map(address),
                        market_id: market
                            .and_then(|key| self.projection.markets.get(&key))
                            .map(|market| hex(&market.market_id)),
                    }
                })
                .collect();
            let execution = match classified.outcome {
                TransactionOutcome::FailedAttempt { error } => ReceiptExecution::Failed { error },
                TransactionOutcome::Incomplete(reason) => ReceiptExecution::Incomplete {
                    reason: match reason {
                        outcome::EvidenceReason::UnknownObservation => "unknown_observation",
                        outcome::EvidenceReason::UnknownProgramInstruction => {
                            "unknown_program_instruction"
                        }
                        outcome::EvidenceReason::UnsupportedEventlessInstruction => {
                            "unsupported_eventless_instruction"
                        }
                        outcome::EvidenceReason::MissingEffectEvent => "missing_effect_event",
                        outcome::EvidenceReason::NoProgramInvocation => "no_program_invocation",
                    },
                },
                _ if !finalized => ReceiptExecution::Incomplete {
                    reason: "insufficient_finality",
                },
                _ if input.context.slot > self.projection.as_of => ReceiptExecution::Incomplete {
                    reason: "unclosed_prefix",
                },
                _ => ReceiptExecution::Succeeded,
            };
            let row = OutcomeReceipt {
                receipt: OutcomeReceiptDto {
                    signature: bs58::encode(input.context.signature).into_string(),
                    slot: input.context.slot.to_string(),
                    block_ordinal: input.block_ordinal.to_string(),
                    block_hash: address(input.context.block_hash.ok_or(ReadApiError::Accounting)?),
                    block_time: classified.parsed.block_time.map(|time| time.to_string()),
                    finality: if finalized { "finalized" } else { "confirmed" },
                    fee_payer: address(classified.metadata.payer),
                    network_fee_lamports: fee,
                    network_fee_unknown_reason: fee_unknown,
                },
                execution,
                requested_buys,
                openings,
            };
            rows.push(row);
        }
        Ok(rows)
    }
    fn analytics_page_version(
        &self,
        query: &AnalyticsQuery,
        protocol: AnalyticsProtocol,
    ) -> Result<Value, ReadApiError> {
        let page = match query.root {
            AnalyticsRoot::Market(id) => {
                self.market_analytics(id, query.view, query.outcome, query.metric)?
            }
            AnalyticsRoot::Wallet(wallet) => {
                self.wallet_analytics(wallet, query.view, query.period)?
            }
        };
        if protocol == AnalyticsProtocol::V1 {
            return serde_json::to_value(page).map_err(|_| ReadApiError::Accounting);
        }
        let rows = if query.view == AnalyticsView::Activity {
            self.outcome_activity(query, page.rows)?
        } else {
            page.rows
                .into_iter()
                .map(AnalyticsV2RowDto::Legacy)
                .collect()
        };
        if rows.len() > MAX_ROWS {
            return Err(ReadApiError::SnapshotCapacity);
        }
        let total_rows = rows.len().to_string();
        serde_json::to_value(AnalyticsSnapshotV2 {
            schema_version: 2,
            model_version: super::outcome::OUTCOME_MODEL_VERSION,
            snapshot_id: page.snapshot_id,
            expires_at: page.expires_at,
            binding: page.binding,
            view: page.view,
            period: page.period,
            metric: page.metric,
            outcome: page.outcome,
            as_of: page.as_of,
            as_of_unix: page.as_of_unix,
            commitment: page.commitment,
            availability: page.availability,
            coverage: page.coverage,
            rows,
            total_rows,
            next_cursor: page.next_cursor,
        })
        .map_err(|_| ReadApiError::Accounting)
    }
    fn outcome_activity(
        &self,
        query: &AnalyticsQuery,
        events: Vec<AnalyticsRowDto>,
    ) -> Result<Vec<AnalyticsV2RowDto>, ReadApiError> {
        type Order = (u64, u32, u32, u32, String);
        let order =
            |receipt: &OutcomeReceiptDto, outer: u32, inner: u32| -> Result<Order, ReadApiError> {
                Ok((
                    receipt.slot.parse().map_err(|_| ReadApiError::Accounting)?,
                    receipt
                        .block_ordinal
                        .parse()
                        .map_err(|_| ReadApiError::Accounting)?,
                    outer,
                    inner,
                    receipt.signature.clone(),
                ))
            };
        let mut rows = Vec::<(Order, AnalyticsV2RowDto)>::new();
        let market_periods: std::collections::BTreeMap<_, _> = self
            .projection
            .markets
            .iter()
            .map(|(key, market)| (address(*key), market))
            .collect();
        let in_period = |market: Option<&String>| match query.period {
            ReadPeriod::Match { .. } => market
                .and_then(|key| market_periods.get(key))
                .is_some_and(|market| matches_fixture(market, query.period)),
            _ => true,
        };
        for event in events {
            let AnalyticsRowDto::Activity(event) = event else {
                return Err(ReadApiError::Accounting);
            };
            let mut matches = self.outcomes.iter().filter(|row| {
                row.receipt.slot == event.causal_id.slot
                    && row.receipt.block_ordinal == event.causal_id.block_ordinal
                    && matches!(row.execution, ReceiptExecution::Succeeded)
            });
            let retained = matches.next().ok_or(ReadApiError::Accounting)?;
            if matches.next().is_some() {
                return Err(ReadApiError::Integrity);
            }
            let key = order(
                &retained.receipt,
                event
                    .causal_id
                    .outer_index
                    .parse()
                    .map_err(|_| ReadApiError::Accounting)?,
                event
                    .causal_id
                    .inner_ordinal
                    .parse()
                    .map_err(|_| ReadApiError::Accounting)?,
            )?;
            rows.push((
                key,
                AnalyticsV2RowDto::Outcome(OutcomeActivityDto::SuccessfulEffects {
                    availability: event.availability,
                    unknown_reasons: event.unknown_reasons.clone(),
                    payload: SuccessfulPayload::Event {
                        event: ActivityEventDto {
                            kind: "activity",
                            body: event,
                        },
                        receipt: retained.receipt.clone(),
                    },
                }),
            ));
        }
        let root_market = match query.root {
            AnalyticsRoot::Market(id) => Some(address(
                self.market_address(id).ok_or(ReadApiError::InvalidQuery)?,
            )),
            _ => None,
        };
        let wallet = match query.root {
            AnalyticsRoot::Wallet(key) => Some(address(key)),
            _ => None,
        };
        let unknown = self.analytics_reasons(query.period);
        let availability = if unknown.is_empty() {
            "available"
        } else {
            "unavailable"
        };
        for retained in &self.outcomes {
            let requested: Vec<_> = retained
                .requested_buys
                .iter()
                .filter(|buy| {
                    root_market
                        .as_ref()
                        .map_or(true, |market| *market == buy.market)
                        && wallet.as_ref().map_or(true, |wallet| *wallet == buy.buyer)
                        && in_period(Some(&buy.market))
                })
                .cloned()
                .collect();
            let openings: Vec<_> = retained
                .openings
                .iter()
                .filter(|opening| {
                    root_market
                        .as_ref()
                        .map_or(true, |market| opening.market.as_ref() == Some(market))
                        && wallet
                            .as_ref()
                            .map_or(true, |wallet| *wallet == opening.requestor)
                        && in_period(opening.market.as_ref())
                })
                .cloned()
                .collect();
            match retained.execution {
                ReceiptExecution::Failed { error } if !requested.is_empty() => rows.push((
                    order(&retained.receipt, 0, 0)?,
                    AnalyticsV2RowDto::Outcome(OutcomeActivityDto::FailedAttempt {
                        availability,
                        unknown_reasons: unknown.clone(),
                        receipt: retained.receipt.clone(),
                        requested_buys: requested,
                        error,
                    }),
                )),
                ReceiptExecution::Incomplete { reason }
                    if !requested.is_empty() || !openings.is_empty() =>
                {
                    let mut row_unknown = unknown.clone();
                    row_unknown.push(reason.into());
                    normalize(&mut row_unknown);
                    rows.push((
                        order(&retained.receipt, 0, 0)?,
                        AnalyticsV2RowDto::Outcome(OutcomeActivityDto::IncompleteEvidence {
                            availability: "unavailable",
                            unknown_reasons: row_unknown,
                            receipt: retained.receipt.clone(),
                            requested_buys: requested,
                            requested_openings: openings,
                            reason,
                        }),
                    ));
                }
                ReceiptExecution::Succeeded => {
                    for opening in &openings {
                        rows.push((
                            order(
                                &retained.receipt,
                                opening
                                    .outer_index
                                    .parse()
                                    .map_err(|_| ReadApiError::Accounting)?,
                                0,
                            )?,
                            AnalyticsV2RowDto::Outcome(OutcomeActivityDto::SuccessfulEffects {
                                availability,
                                unknown_reasons: unknown.clone(),
                                payload: SuccessfulPayload::EventlessOpening {
                                    receipt: retained.receipt.clone(),
                                    opening: opening.clone(),
                                },
                            }),
                        ));
                    }
                }
                _ => {}
            }
            if rows.len() > MAX_ROWS {
                return Err(ReadApiError::SnapshotCapacity);
            }
        }
        rows.sort_by(|left, right| right.0.cmp(&left.0));
        if rows.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err(ReadApiError::Integrity);
        }
        Ok(rows.into_iter().map(|(_, row)| row).collect())
    }

    fn analytics_reasons(&self, period: ReadPeriod) -> Vec<String> {
        let mut unknown = reasons(&self.projection.availability, period);
        unknown.extend(self.coverage_reasons(period));
        if self.projection.analytics.genesis.is_none()
            || self.projection.analytics.program != Some(market_client::ID.to_bytes())
        {
            unknown.push("missing_or_wrong_binding".into());
        }
        if self.projection.analytics.capacity_exceeded {
            unknown.push("analytics_capacity".into());
        }
        if self.coverage.source == "committed_snapshot"
            && (self.coverage.origin_admitted != Some(true)
                || self.coverage.census_slot.as_deref() != Some(self.coverage.as_of.as_str())
                || !self
                    .coverage
                    .intervals
                    .iter()
                    .any(|interval| interval.from == "0" && interval.to == self.coverage.as_of))
        {
            unknown.push("missing_full_coverage_fence".into());
        }
        normalize(&mut unknown);
        unknown
    }
    fn analytics_binding(&self, root: AnalyticsRoot) -> Result<AnalyticsBindingDto, ReadApiError> {
        let mut binding = AnalyticsBindingDto {
            genesis: self.projection.analytics.genesis.map(address),
            program: self.projection.analytics.program.map(address),
            wallet: None,
            market: None,
            market_id: None,
            terms_hash: None,
            outcome_ids: Vec::new(),
        };
        match root {
            AnalyticsRoot::Wallet(wallet) => binding.wallet = Some(address(wallet)),
            AnalyticsRoot::Market(id) => {
                let key = self.market_address(id).ok_or(ReadApiError::InvalidQuery)?;
                let market = self
                    .projection
                    .markets
                    .get(&key)
                    .ok_or(ReadApiError::Accounting)?;
                if !(2..=8).contains(&market.k) {
                    return Err(ReadApiError::Accounting);
                }
                binding.market = Some(address(key));
                binding.market_id = Some(hex(&id));
                binding.terms_hash = Some(hex(&market.terms_hash));
                binding.outcome_ids = (0..market.k).map(|outcome| outcome.to_string()).collect();
            }
        }
        Ok(binding)
    }
    fn analytics_snapshot(
        &self,
        query: &AnalyticsQuery,
        rows: Vec<AnalyticsRowDto>,
    ) -> Result<AnalyticsSnapshot, ReadApiError> {
        if rows.len() > MAX_ROWS {
            return Err(ReadApiError::SnapshotCapacity);
        }
        let mut coverage = self.coverage.clone();
        // Coverage describes admission of the immutable lifetime root, not the
        // selected view or completed period. Row/valuation refusals remain on
        // their own DTOs and cannot make one token expose conflicting fences.
        coverage.unknown_reasons = self.analytics_reasons(ReadPeriod::AllTime);
        coverage.complete = coverage.unknown_reasons.is_empty();
        Ok(AnalyticsSnapshot {
            schema_version: 1,
            snapshot_id: String::new(),
            expires_at: String::new(),
            binding: self.analytics_binding(query.root)?,
            view: query.view.wire(),
            period: query.period.wire(),
            metric: query.metric.map(MarketResultMetric::wire),
            outcome: query.outcome.map(|outcome| outcome.to_string()),
            as_of: self.projection.as_of.to_string(),
            // The common observation clock also defines the completed 7d
            // window. Root filtering must not replace it with the last fill's
            // UTC; event and price timestamps retain their verified provenance.
            as_of_unix: Some(self.as_of_unix.to_string()),
            commitment: "finalized",
            availability: if coverage.complete {
                "available"
            } else {
                "unavailable"
            },
            coverage,
            total_rows: rows.len().to_string(),
            rows,
            next_cursor: None,
        })
    }
    fn analytics_position(
        &self,
        key: Key,
        wallet: Key,
        position: &PositionAccounting,
        period: ReadPeriod,
    ) -> Result<AnalyticsPositionRowDto, ReadApiError> {
        let market = self
            .projection
            .markets
            .get(&key)
            .ok_or(ReadApiError::Accounting)?;
        if self.market_address(market.market_id) != Some(key) || !(2..=8).contains(&market.k) {
            return Err(ReadApiError::Accounting);
        }
        let mut unknown = self.analytics_reasons(period);
        unknown.extend(reasons(&market.availability, period));
        if self.projection.analytics.overflow_markets.contains(&key) {
            unknown.push("analytics_capacity".into());
        }
        let terminal = matches!(market.status, state::status::RESOLVED | state::status::VOID);
        if period == ReadPeriod::SevenDays
            && terminal
            && market
                .terminal
                .as_ref()
                .and_then(|terminal| terminal.block_time)
                .is_none()
        {
            unknown.push("missing_terminal_time".into());
        }
        normalize(&mut unknown);
        let available = unknown.is_empty();
        let basis = position
            .gross_by_outcome
            .iter()
            .try_fold(0u128, |sum, value| sum.checked_add(*value));
        let basis_complete = basis == Some(position.gross)
            && position.gross_by_outcome[usize::from(market.k)..]
                .iter()
                .all(|value| *value == 0)
            && position.shares[usize::from(market.k)..]
                .iter()
                .all(|value| *value == 0);
        let mut outcomes = Vec::new();
        let mut whole_value = Some(0u64);
        let mut whole_unknown = Vec::new();
        for outcome in 0..market.k {
            let index = usize::from(outcome);
            let gross = position.gross_by_outcome[index];
            let shares = position.shares[index];
            let mut valuation_unknown = unknown.clone();
            if !basis_complete {
                valuation_unknown.push("incomplete_entry_basis".into());
            }
            if terminal {
                valuation_unknown.push("terminal_lifecycle".into());
            }
            let price = self.projection.analytics.prices.get(&(key, outcome));
            match price {
                None => valuation_unknown.push("missing_price".into()),
                Some(price) if price.q64 == 0 => valuation_unknown.push("zero_price".into()),
                Some(price)
                    if price.id.slot > self.projection.as_of
                        || price.q64 != market.outcomes[index].p =>
                {
                    valuation_unknown.push("price_snapshot_mismatch".into());
                }
                _ => {}
            }
            if gross > u128::from(u64::MAX) {
                valuation_unknown.push("entry_gross_width".into());
            }
            // An unheld outcome legitimately has no percentage denominator.
            if gross == 0 && shares != 0 {
                valuation_unknown.push("zero_entry_basis".into());
            }
            let value = if valuation_unknown.is_empty() {
                match indicative_curve_value_micro(
                    shares,
                    price.ok_or(ReadApiError::Accounting)?.q64,
                ) {
                    Ok(value) => Some(value),
                    Err(_) => {
                        valuation_unknown.push("indicative_overflow".into());
                        None
                    }
                }
            } else {
                None
            };
            let change = value.and_then(|value| indicative_change(value, gross));
            if !valuation_unknown.is_empty() {
                whole_value = None;
            }
            whole_unknown.extend(valuation_unknown.iter().cloned());
            whole_value = match (whole_value, value) {
                (Some(total), Some(value)) => total.checked_add(value),
                _ => None,
            };
            normalize(&mut valuation_unknown);
            outcomes.push(AnalyticsOutcomePositionDto {
                outcome_id: outcome.to_string(),
                shares_q64: available.then(|| shares.to_string()),
                entry_gross_micro: (available && basis_complete).then(|| gross.to_string()),
                average_entry: (available && basis_complete && shares > 0 && gross > 0).then(
                    || AnalyticsEntryPriceDto {
                        gross_micro: gross.to_string(),
                        shares_q64: shares.to_string(),
                    },
                ),
                current_price_q64: (available && !terminal)
                    .then(|| price)
                    .flatten()
                    .filter(|price| {
                        price.q64 > 0
                            && price.id.slot <= self.projection.as_of
                            && price.q64 == market.outcomes[index].p
                    })
                    .map(|price| price.q64.to_string()),
                price_as_of_slot: price.map(|price| price.id.slot.to_string()),
                price_as_of_unix: price
                    .and_then(|price| price.block_time)
                    .map(|time| time.to_string()),
                indicative_curve_value_micro: value.map(|value| value.to_string()),
                reference_change_num: change.map(|change| signed(change.numerator)),
                reference_change_den_micro: change.map(|change| change.denominator.to_string()),
                availability: if valuation_unknown.is_empty() {
                    "available"
                } else {
                    "unavailable"
                },
                unknown_reasons: valuation_unknown,
            });
        }
        if whole_value.is_none() && whole_unknown.is_empty() {
            whole_unknown.push("indicative_sum_overflow".into());
        }
        if position.gross == 0 {
            whole_unknown.push("zero_entry_basis".into());
        }
        if position.gross > u128::from(u64::MAX) {
            whole_unknown.push("entry_gross_width".into());
        }
        normalize(&mut whole_unknown);
        if !whole_unknown.is_empty() {
            whole_value = None;
        }
        let whole_change = whole_value.and_then(|value| indicative_change(value, position.gross));
        // Completed recognition comes solely from the existing entitlement owner.
        let resolved = market.status == state::status::RESOLVED;
        let actual_available = available && terminal;
        let profit = if market.status == state::status::VOID {
            SignedAmount::ZERO
        } else {
            SignedAmount::difference(position.entitlement, position.gross)
        };
        let result_multiple =
            (actual_available && resolved && position.gross > 0).then(|| RoiDto {
                numerator: position.entitlement.to_string(),
                denominator: position.gross.to_string(),
            });
        Ok(AnalyticsPositionRowDto {
            wallet: address(wallet),
            market: address(key),
            market_id: hex(&market.market_id),
            terms_hash: hex(&market.terms_hash),
            source_id: market.source_id.to_string(),
            fixture_id: market.fixture_id.to_string(),
            status: status_name(market.status)?,
            availability: if available {
                "available"
            } else {
                "unavailable"
            },
            unknown_reasons: unknown,
            gross_micro: available.then(|| position.gross.to_string()),
            buy_count: available.then(|| position.buy_count.to_string()),
            outcomes,
            indicative_availability: if whole_unknown.is_empty() {
                "available"
            } else {
                "unavailable"
            },
            indicative_unknown_reasons: whole_unknown,
            indicative_curve_value_micro: whole_value.map(|value| value.to_string()),
            reference_change_num: whole_change.map(|change| signed(change.numerator)),
            reference_change_den_micro: whole_change.map(|change| change.denominator.to_string()),
            terminal_time: market
                .terminal
                .as_ref()
                .and_then(|terminal| terminal.block_time)
                .map(|time| time.to_string()),
            winnings_micro: actual_available.then(|| position.winnings.to_string()),
            cashback_micro: actual_available.then(|| position.cashback_accrued.to_string()),
            entitlement_micro: actual_available.then(|| position.entitlement.to_string()),
            profit_micro: actual_available.then(|| signed(profit)),
            roi: (actual_available && resolved)
                .then(|| ExactRoi::new(profit, position.gross))
                .flatten()
                .map(roi),
            result_multiple,
            refund_micro: actual_available.then(|| position.refund.to_string()),
            paid_micro: actual_available.then(|| position.paid.to_string()),
            claimable_micro: actual_available.then(|| position.claimable.to_string()),
        })
    }
    /// Prices and public activity are projected from the single validated fold.
    pub fn market_analytics(
        &self,
        market_id: Key,
        view: MarketAnalyticsView,
        outcome: Option<u8>,
        metric: Option<MarketResultMetric>,
    ) -> Result<MarketAnalyticsSnapshot, ReadApiError> {
        let query = AnalyticsQuery {
            root: AnalyticsRoot::Market(market_id),
            view,
            period: ReadPeriod::AllTime,
            outcome,
            metric,
            limit: 50,
        };
        query.validate()?;
        let key = self
            .market_address(market_id)
            .ok_or(ReadApiError::InvalidQuery)?;
        let market = self
            .projection
            .markets
            .get(&key)
            .ok_or(ReadApiError::Accounting)?;
        if outcome.is_some_and(|outcome| outcome >= market.k) {
            return Err(ReadApiError::InvalidQuery);
        }
        // Only History and Activity read these; position rows compute their own.
        let mut unknown = self.analytics_reasons(ReadPeriod::AllTime);
        unknown.extend(event_reasons(&market.availability));
        if self.projection.analytics.overflow_markets.contains(&key) {
            unknown.push("analytics_capacity".into());
        }
        normalize(&mut unknown);
        let available = unknown.is_empty();
        let mut rows = Vec::new();
        if view == AnalyticsView::History {
            let mut prices = [None; 8];
            for event in self
                .projection
                .analytics
                .events
                .iter()
                .filter(|event| event.market == key)
            {
                if !matches!(
                    event.kind,
                    AnalyticsEventKind::MarketCreated | AnalyticsEventKind::Bought
                ) {
                    continue;
                }
                for (index, value) in event.stored_prices_q64.iter().enumerate() {
                    if value.is_some() {
                        prices[index] = *value;
                    }
                }
                for selected in 0..market.k {
                    if outcome.is_some_and(|outcome| outcome != selected) {
                        continue;
                    }
                    let direct_fill = event.outcome == Some(selected);
                    rows.push(AnalyticsRowDto::History(AnalyticsHistoryRowDto {
                        market: address(key),
                        market_id: hex(&market_id),
                        terms_hash: hex(&market.terms_hash),
                        outcome_id: selected.to_string(),
                        causal_id: causal_dto(event.id),
                        event_kind: event.kind.wire(),
                        block_time: event.block_time.map(|time| time.to_string()),
                        stored_p_q64: available
                            .then(|| prices[usize::from(selected)])
                            .flatten()
                            .map(|price| price.to_string()),
                        authority: (available && direct_fill)
                            .then(|| event.authority.map(address))
                            .flatten(),
                        gross_micro: (available && direct_fill)
                            .then(|| event.gross_micro.map(|gross| gross.to_string()))
                            .flatten(),
                        shares_q64: (available && direct_fill)
                            .then(|| event.shares_q64.map(|shares| shares.to_string()))
                            .flatten(),
                        availability: if available {
                            "available"
                        } else {
                            "unavailable"
                        },
                        unknown_reasons: unknown.clone(),
                    }));
                    if rows.len() > MAX_ROWS {
                        return Err(ReadApiError::SnapshotCapacity);
                    }
                }
            }
        } else if view == AnalyticsView::Activity {
            for event in self
                .projection
                .analytics
                .events
                .iter()
                .rev()
                .filter(|event| event.market == key)
            {
                rows.push(AnalyticsRowDto::Activity(activity_dto(
                    event, market, &unknown,
                )));
            }
        } else {
            for ((position_market, wallet), position) in &self.projection.positions {
                if *position_market != key {
                    continue;
                }
                if view == AnalyticsView::Holders
                    && position.shares[usize::from(outcome.ok_or(ReadApiError::InvalidQuery)?)] == 0
                {
                    continue;
                }
                if view == AnalyticsView::Results
                    && !matches!(market.status, state::status::RESOLVED | state::status::VOID)
                {
                    continue;
                }
                let row = self.analytics_position(key, *wallet, position, ReadPeriod::AllTime)?;
                if view == AnalyticsView::Results {
                    if row.availability != "available" {
                        continue;
                    }
                    if metric == Some(MarketResultMetric::Multiple)
                        && (market.status != state::status::RESOLVED
                            || position.gross < MULTIPLE_MIN_GROSS_MICRO.into()
                            || row.result_multiple.is_none())
                    {
                        continue;
                    }
                    rows.push(AnalyticsRowDto::Result(row));
                } else {
                    rows.push(AnalyticsRowDto::Position(row));
                }
            }
            // Public holdings/positions sort only their proven DTO amounts.
            // Some(amount), including known zero, precedes unavailable None;
            // completed results retain their exact entitlement owner's ratios.
            let mut failed = false;
            rows.sort_by(|left, right| {
                let (left, right) = match (left, right) {
                    (
                        AnalyticsRowDto::Position(left) | AnalyticsRowDto::Result(left),
                        AnalyticsRowDto::Position(right) | AnalyticsRowDto::Result(right),
                    ) => (left, right),
                    _ => return std::cmp::Ordering::Equal,
                };
                let left_wallet = bs58::decode(&left.wallet).into_vec().ok();
                let right_wallet = bs58::decode(&right.wallet).into_vec().ok();
                let Some((lp, rp)) =
                    left_wallet
                        .as_ref()
                        .zip(right_wallet.as_ref())
                        .and_then(|(lw, rw)| {
                            let lw: Key = lw.as_slice().try_into().ok()?;
                            let rw: Key = rw.as_slice().try_into().ok()?;
                            Some((
                                self.projection.positions.get(&(key, lw))?,
                                self.projection.positions.get(&(key, rw))?,
                            ))
                        })
                else {
                    failed = true;
                    return std::cmp::Ordering::Equal;
                };
                let primary = match view {
                    AnalyticsView::Results => {
                        let comparison = if metric == Some(MarketResultMetric::Multiple) {
                            compare_unsigned_ratios(
                                lp.entitlement,
                                lp.gross,
                                rp.entitlement,
                                rp.gross,
                            )
                            .ok()
                        } else {
                            ExactRoi::new(SignedAmount::difference(lp.entitlement, lp.gross), 1)
                                .zip(ExactRoi::new(
                                    SignedAmount::difference(rp.entitlement, rp.gross),
                                    1,
                                ))
                                .and_then(|(l, r)| l.compare(&r).ok())
                        };
                        let Some(comparison) = comparison else {
                            failed = true;
                            return std::cmp::Ordering::Equal;
                        };
                        comparison.reverse().then_with(|| {
                            compare_signed(
                                SignedAmount::difference(rp.entitlement, rp.gross),
                                SignedAmount::difference(lp.entitlement, lp.gross),
                            )
                        })
                    }
                    _ => {
                        let (Ok(left_amount), Ok(right_amount)) = (
                            analytics_position_order_amount(left, view, outcome),
                            analytics_position_order_amount(right, view, outcome),
                        ) else {
                            failed = true;
                            return std::cmp::Ordering::Equal;
                        };
                        right_amount.cmp(&left_amount)
                    }
                };
                primary.then_with(|| left_wallet.cmp(&right_wallet))
            });
            if failed {
                return Err(ReadApiError::Accounting);
            }
        }
        self.analytics_snapshot(&query, rows)
    }
    pub fn wallet_analytics(
        &self,
        wallet: Key,
        view: WalletAnalyticsView,
        period: ReadPeriod,
    ) -> Result<WalletAnalyticsSnapshot, ReadApiError> {
        let query = AnalyticsQuery {
            root: AnalyticsRoot::Wallet(wallet),
            view,
            period,
            outcome: None,
            metric: None,
            limit: 50,
        };
        query.validate()?;
        let mut rows = Vec::new();
        if view == AnalyticsView::Summary {
            let aggregate = self
                .projection
                .aggregate_wallet(wallet, period.accounting(self.as_of_unix))
                .map_err(|_| ReadApiError::Accounting)?;
            let mut unknown = self.analytics_reasons(period);
            unknown.extend(reasons(&aggregate.availability, period));
            normalize(&mut unknown);
            let available = unknown.is_empty();
            rows.push(AnalyticsRowDto::Summary(AnalyticsSummaryRowDto {
                wallet: address(wallet),
                availability: if available {
                    "available"
                } else {
                    "unavailable"
                },
                unknown_reasons: unknown,
                gross_micro: available.then(|| aggregate.gross.to_string()),
                profit_micro: available.then(|| aggregate.profit.map(signed)).flatten(),
                roi: available.then(|| aggregate.roi.map(roi)).flatten(),
                resolved_count: available.then(|| aggregate.resolved_count.to_string()),
                void_refunded_volume_micro: available
                    .then(|| aggregate.void_refunded_volume.to_string()),
            }));
        } else if view == AnalyticsView::Activity {
            let unknown = self.analytics_reasons(ReadPeriod::AllTime);
            for event in self
                .projection
                .analytics
                .events
                .iter()
                .rev()
                .filter(|event| {
                    event.authority == Some(wallet)
                        && matches!(
                            event.kind,
                            AnalyticsEventKind::Bought | AnalyticsEventKind::Settled
                        )
                })
            {
                let market = self
                    .projection
                    .markets
                    .get(&event.market)
                    .ok_or(ReadApiError::Accounting)?;
                if !matches_fixture(market, period) {
                    continue;
                }
                let mut row_unknown = unknown.clone();
                row_unknown.extend(event_reasons(&market.availability));
                if self
                    .projection
                    .analytics
                    .overflow_markets
                    .contains(&event.market)
                {
                    row_unknown.push("analytics_capacity".into());
                }
                normalize(&mut row_unknown);
                rows.push(AnalyticsRowDto::Activity(activity_dto(
                    event,
                    market,
                    &row_unknown,
                )));
            }
        } else {
            for ((key, owner), position) in &self.projection.positions {
                if *owner != wallet {
                    continue;
                }
                let market = self
                    .projection
                    .markets
                    .get(key)
                    .ok_or(ReadApiError::Accounting)?;
                if (view == AnalyticsView::History && !self.selected(market, period))
                    || !matches_fixture(market, period)
                {
                    continue;
                }
                rows.push(AnalyticsRowDto::Position(
                    self.analytics_position(*key, wallet, position, period)?,
                ));
            }
            rows.sort_by(|left, right| match (left, right) {
                (AnalyticsRowDto::Position(left), AnalyticsRowDto::Position(right)) => {
                    let amount = |row: &AnalyticsPositionRowDto| {
                        row.gross_micro
                            .as_ref()
                            .and_then(|gross| gross.parse::<u128>().ok())
                    };
                    amount(right)
                        .cmp(&amount(left))
                        .then_with(|| left.market_id.cmp(&right.market_id))
                }
                _ => std::cmp::Ordering::Equal,
            });
        }
        self.analytics_snapshot(&query, rows)
    }
    fn analytics_root_model(
        &self,
        root: AnalyticsRoot,
        protocol: AnalyticsProtocol,
    ) -> Result<Self, ReadApiError> {
        let mut frozen = self.clone();
        let mut markets: BTreeSet<Key> = match root {
            AnalyticsRoot::Market(id) => {
                BTreeSet::from([self.market_address(id).ok_or(ReadApiError::InvalidQuery)?])
            }
            AnalyticsRoot::Wallet(wallet) => self
                .projection
                .positions
                .keys()
                .filter_map(|(market, owner)| (*owner == wallet).then_some(*market))
                .collect(),
        };
        if protocol == AnalyticsProtocol::V2 {
            if let AnalyticsRoot::Wallet(wallet) = root {
                let wallet = address(wallet);
                let addresses: std::collections::BTreeMap<_, _> = self
                    .projection
                    .markets
                    .keys()
                    .map(|key| (address(*key), *key))
                    .collect();
                for row in &self.outcomes {
                    for buy in row.requested_buys.iter().filter(|buy| buy.buyer == wallet) {
                        if let Some(key) = addresses.get(&buy.market) {
                            markets.insert(*key);
                        }
                    }
                    for opening in row
                        .openings
                        .iter()
                        .filter(|opening| opening.requestor == wallet)
                    {
                        if let Some(key) = opening
                            .market
                            .as_ref()
                            .and_then(|market| addresses.get(market))
                        {
                            markets.insert(*key);
                        }
                    }
                }
            }
        }
        frozen
            .projection
            .markets
            .retain(|key, _| markets.contains(key));
        // Analytics never exposes referral/treasury custody. Do not copy their
        // unbounded maps into a public root cache whose size excludes them.
        for market in frozen.projection.markets.values_mut() {
            market.accruals.clear();
        }
        frozen.projection.positions.retain(|(market, owner), _| {
            markets.contains(market)
                && match root {
                    AnalyticsRoot::Market(_) => true,
                    AnalyticsRoot::Wallet(wallet) => *owner == wallet,
                }
        });
        frozen.projection.analytics.events.retain(|event| {
            markets.contains(&event.market)
                && match root {
                    AnalyticsRoot::Market(_) => true,
                    AnalyticsRoot::Wallet(wallet) => {
                        event.authority == Some(wallet)
                            && matches!(
                                event.kind,
                                AnalyticsEventKind::Bought | AnalyticsEventKind::Settled
                            )
                    }
                }
        });
        frozen
            .projection
            .analytics
            .prices
            .retain(|(market, _), _| markets.contains(market));
        frozen
            .projection
            .analytics
            .overflow_markets
            .retain(|market| markets.contains(market));
        frozen.projection.analytics.retained_per_market.clear();
        frozen.projection.subjects.clear();
        frozen.projection.referrers.clear();
        frozen.projection.missing_prefix.clear();
        // Analytics never serves rule-1 buy records either.
        frozen.bonus_records = BonusRecordIndex::default();
        if protocol == AnalyticsProtocol::V1 {
            // V1 roots retain no unbilled v2 evidence.
            frozen.outcomes.clear();
        } else {
            let market = match root {
                AnalyticsRoot::Market(id) => Some(address(
                    self.market_address(id).ok_or(ReadApiError::InvalidQuery)?,
                )),
                _ => None,
            };
            let wallet = match root {
                AnalyticsRoot::Wallet(key) => Some(address(key)),
                _ => None,
            };
            for row in &mut frozen.outcomes {
                row.requested_buys.retain(|buy| {
                    market.as_ref().map_or(true, |market| buy.market == *market)
                        && wallet.as_ref().map_or(true, |wallet| buy.buyer == *wallet)
                });
                row.openings.retain(|opening| {
                    market
                        .as_ref()
                        .map_or(true, |market| opening.market.as_ref() == Some(market))
                        && wallet
                            .as_ref()
                            .map_or(true, |wallet| opening.requestor == *wallet)
                });
            }
            frozen.outcomes.retain(|row| {
                !row.requested_buys.is_empty()
                    || !row.openings.is_empty()
                    || frozen.projection.analytics.events.iter().any(|event| {
                        row.receipt.slot == event.id.slot.to_string()
                            && row.receipt.block_ordinal == event.id.block_ordinal.to_string()
                    })
            });
        }
        let extra = frozen.outcomes.iter().try_fold(0usize, |count, row| {
            count
                .checked_add(row.requested_buys.len())
                .and_then(|count| count.checked_add(row.openings.len()))
                .and_then(|count| {
                    count.checked_add(usize::from(
                        !matches!(row.execution, ReceiptExecution::Succeeded)
                            && (!row.requested_buys.is_empty() || !row.openings.is_empty()),
                    ))
                })
                .ok_or(ReadApiError::SnapshotCapacity)
        })?;
        if frozen
            .projection
            .positions
            .len()
            .checked_add(frozen.projection.analytics.events.len())
            .and_then(|count| count.checked_add(extra))
            .ok_or(ReadApiError::SnapshotCapacity)?
            > MAX_ROWS
        {
            return Err(ReadApiError::SnapshotCapacity);
        }
        Ok(frozen)
    }
    fn analytics_retained_material(
        &self,
        root: AnalyticsRoot,
        protocol: AnalyticsProtocol,
    ) -> Result<Vec<u8>, ReadApiError> {
        // Every unique frozen view, including receipt details, is billed to the
        // existing root/cache budget; no hidden outcome cache is retained.
        let views = match root {
            AnalyticsRoot::Market(_) => vec![
                AnalyticsView::Positions,
                AnalyticsView::Activity,
                AnalyticsView::History,
                AnalyticsView::Results,
            ],
            AnalyticsRoot::Wallet(_) => vec![
                AnalyticsView::Positions,
                AnalyticsView::Activity,
                AnalyticsView::History,
                AnalyticsView::Summary,
            ],
        };
        let mut pages = Vec::new();
        for view in views {
            let query = AnalyticsQuery {
                root,
                view,
                period: ReadPeriod::AllTime,
                outcome: None,
                metric: (view == AnalyticsView::Results).then_some(MarketResultMetric::Profit),
                limit: 50,
            };
            pages.push(self.analytics_page_version(&query, protocol)?);
        }
        if protocol == AnalyticsProtocol::V2 {
            serde_json::to_vec(&(pages, &self.outcomes)).map_err(|_| ReadApiError::Accounting)
        } else {
            serde_json::to_vec(&pages).map_err(|_| ReadApiError::Accounting)
        }
    }
    fn selected(&self, market: &MarketAccounting, period: ReadPeriod) -> bool {
        if market.status != state::status::RESOLVED && market.status != state::status::VOID {
            return false;
        }
        match period {
            ReadPeriod::AllTime => true,
            ReadPeriod::Match {
                source_id,
                fixture_id,
            } => (market.source_id, market.fixture_id) == (source_id, fixture_id),
            ReadPeriod::SevenDays => market
                .terminal
                .as_ref()
                .and_then(|t| t.block_time)
                .map_or(true, |time| {
                    time >= self.as_of_unix - 7 * 86_400 && time <= self.as_of_unix
                }),
        }
    }
    fn history(&self, query: &ReadQuery) -> Result<Vec<FinancialRowDto>, ReadApiError> {
        let mut rows = Vec::new();
        for ((market_key, wallet), position) in &self.projection.positions {
            if query.wallet.is_some_and(|selected| selected != *wallet) {
                continue;
            }
            let market = self
                .projection
                .markets
                .get(market_key)
                .ok_or(ReadApiError::Accounting)?;
            if !self.selected(market, query.period) {
                continue;
            }
            let mut unavailable = reasons(&self.projection.availability, query.period);
            unavailable.extend(self.coverage_reasons(query.period));
            unavailable.extend(reasons(&market.availability, query.period));
            if query.period == ReadPeriod::SevenDays
                && market
                    .terminal
                    .as_ref()
                    .and_then(|t| t.block_time)
                    .is_none()
            {
                unavailable.push("missing_terminal_time".into());
            }
            normalize(&mut unavailable);
            let mut row = FinancialRowDto::empty(*wallet, "history", unavailable);
            row.market = Some(address(*market_key));
            row.source_id = Some(market.source_id.to_string());
            row.fixture_id = Some(market.fixture_id.to_string());
            row.status = Some(if market.status == state::status::VOID {
                "void"
            } else {
                "resolved"
            });
            row.terminal_time = market
                .terminal
                .as_ref()
                .and_then(|t| t.block_time)
                .map(|t| t.to_string());
            if row.availability == "available" {
                let is_void = market.status == state::status::VOID;
                let profit = if is_void {
                    SignedAmount::ZERO
                } else {
                    SignedAmount::difference(position.entitlement, position.gross)
                };
                row.gross = Some(position.gross.to_string());
                row.profit = Some(signed(profit));
                row.roi = if is_void {
                    None
                } else {
                    ExactRoi::new(profit, position.gross).map(roi)
                };
                row.resolved_count = Some((!is_void as u64).to_string());
                row.void_refunded_volume =
                    Some(if is_void { position.gross } else { 0 }.to_string());
                row.buy_count = Some(position.buy_count.to_string());
                row.winnings = Some(position.winnings.to_string());
                row.cashback = Some(position.cashback_accrued.to_string());
                row.entitlement = Some(position.entitlement.to_string());
                row.paid = Some(position.paid.to_string());
                row.claimable = Some(position.claimable.to_string());
                row.refund = Some(position.refund.to_string());
            }
            rows.push(row);
            if rows.len() > MAX_ROWS {
                return Err(ReadApiError::SnapshotCapacity);
            }
        }
        Ok(rows)
    }
    fn wallet_row(&self, wallet: Key, query: &ReadQuery) -> FinancialRowDto {
        let aggregate = self
            .projection
            .aggregate_wallet(wallet, query.period.accounting(self.as_of_unix));
        let mut unavailable = match &aggregate {
            Ok(value) => reasons(&value.availability, query.period),
            Err(_) => vec!["accounting_overflow_or_inconsistent".into()],
        };
        unavailable.extend(self.coverage_reasons(query.period));
        let mut sums = [0u128; 6];
        let mut buy_count = 0u64;
        let mut selected = false;
        for ((market_key, owner), position) in &self.projection.positions {
            if *owner != wallet {
                continue;
            }
            let Some(market) = self.projection.markets.get(market_key) else {
                unavailable.push("missing_market".into());
                continue;
            };
            if !self.selected(market, query.period) {
                continue;
            }
            selected = true;
            let amounts = [
                position.winnings,
                position.cashback_accrued,
                position.entitlement,
                position.paid,
                position.claimable,
                position.refund,
            ];
            for (sum, amount) in sums.iter_mut().zip(amounts) {
                match sum.checked_add(amount) {
                    Some(value) => *sum = value,
                    None => unavailable.push("accounting_overflow_or_inconsistent".into()),
                }
            }
            match buy_count.checked_add(position.buy_count) {
                Some(value) => buy_count = value,
                None => unavailable.push("accounting_overflow_or_inconsistent".into()),
            }
        }
        if !selected {
            unavailable.push("no_completed_history".into());
        }
        normalize(&mut unavailable);
        let kind = if query.kind == ReadKind::Leaderboard {
            "leaderboard"
        } else {
            "portfolio"
        };
        let mut row = FinancialRowDto::empty(wallet, kind, unavailable);
        if row.availability == "available" {
            if let Ok(aggregate) = aggregate {
                row.gross = Some(aggregate.gross.to_string());
                row.profit = aggregate.profit.map(signed);
                row.roi = aggregate.roi.map(roi);
                row.resolved_count = Some(aggregate.resolved_count.to_string());
                row.void_refunded_volume = Some(aggregate.void_refunded_volume.to_string());
                row.buy_count = Some(buy_count.to_string());
                row.winnings = Some(sums[0].to_string());
                row.cashback = Some(sums[1].to_string());
                row.entitlement = Some(sums[2].to_string());
                row.paid = Some(sums[3].to_string());
                row.claimable = Some(sums[4].to_string());
                row.refund = Some(sums[5].to_string());
                row.referral = self
                    .projection
                    .referrers
                    .get(&wallet)
                    .map(|value| ReferralDto {
                        accrued: value.accrued.to_string(),
                        unswept: value.unswept.to_string(),
                        swept: value.swept.to_string(),
                        claimable: value.claimable.to_string(),
                        paid: value.paid.to_string(),
                        claimed_total: value.claimed_total.to_string(),
                    });
            }
        }
        row
    }
    fn rows(
        &self,
        query: &ReadQuery,
    ) -> Result<(Vec<FinancialRowDto>, usize, Vec<String>), ReadApiError> {
        match query.kind {
            ReadKind::History => Ok((self.history(query)?, 0, Vec::new())),
            ReadKind::Portfolio => Ok((
                vec![self.wallet_row(query.wallet.ok_or(ReadApiError::InvalidQuery)?, query)],
                0,
                Vec::new(),
            )),
            ReadKind::Leaderboard => {
                let mut wallets = BTreeSet::new();
                for ((market_key, wallet), _) in &self.projection.positions {
                    let market = self
                        .projection
                        .markets
                        .get(market_key)
                        .ok_or(ReadApiError::Accounting)?;
                    if self.selected(market, query.period) {
                        wallets.insert(*wallet);
                    }
                    if wallets.len() > MAX_ROWS {
                        return Err(ReadApiError::SnapshotCapacity);
                    }
                }
                let mut excluded = 0;
                let mut rows = Vec::new();
                let mut excluded_reasons = Vec::new();
                for wallet in wallets {
                    let row = self.wallet_row(wallet, query);
                    if row.availability != "available"
                        || (query.metric == LeaderboardMetric::Roi && row.roi.is_none())
                    {
                        excluded += 1;
                        excluded_reasons.extend(row.unknown_reasons);
                    } else {
                        rows.push(row);
                    }
                }
                rows.sort_by(|left, right| {
                    let comparison = match query.metric {
                        LeaderboardMetric::Profit => parse_signed(left.profit.as_ref().unwrap())
                            .map(|v| ExactRoi {
                                numerator: v,
                                denominator: 1,
                            })
                            .unwrap()
                            .compare(&ExactRoi {
                                numerator: parse_signed(right.profit.as_ref().unwrap()).unwrap(),
                                denominator: 1,
                            })
                            .unwrap(),
                        LeaderboardMetric::Roi => parse_roi(left.roi.as_ref().unwrap())
                            .compare(&parse_roi(right.roi.as_ref().unwrap()))
                            .unwrap(),
                    };
                    comparison
                        .reverse()
                        .then_with(|| left.wallet.cmp(&right.wallet))
                });
                Ok((rows, excluded, excluded_reasons))
            }
        }
    }
}
fn validate_token(token: &str) -> Result<(), ReadApiError> {
    if token.len() != 64
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        Err(ReadApiError::InvalidCursor)
    } else {
        Ok(())
    }
}
fn status_name(status: u8) -> Result<&'static str, ReadApiError> {
    match status {
        state::status::OPEN => Ok("open"),
        state::status::PAUSED => Ok("paused"),
        state::status::RESOLVED => Ok("resolved"),
        state::status::VOID => Ok("void"),
        _ => Err(ReadApiError::Accounting),
    }
}
fn matches_fixture(market: &MarketAccounting, period: ReadPeriod) -> bool {
    match period {
        ReadPeriod::Match {
            source_id,
            fixture_id,
        } => (market.source_id, market.fixture_id) == (source_id, fixture_id),
        _ => true,
    }
}
fn causal_dto(id: CausalEventId) -> CausalEventIdDto {
    CausalEventIdDto {
        slot: id.slot.to_string(),
        block_ordinal: id.block_ordinal.to_string(),
        outer_index: id.outer_index.to_string(),
        inner_ordinal: id.inner_ordinal.to_string(),
    }
}
fn activity_dto(
    event: &AnalyticsEvent,
    market: &MarketAccounting,
    unknown: &[String],
) -> AnalyticsActivityRowDto {
    let available = unknown.is_empty();
    AnalyticsActivityRowDto {
        market: address(event.market),
        market_id: hex(&market.market_id),
        terms_hash: hex(&market.terms_hash),
        causal_id: causal_dto(event.id),
        event_kind: event.kind.wire(),
        block_time: event.block_time.map(|time| time.to_string()),
        authority: available.then(|| event.authority.map(address)).flatten(),
        outcome_id: event.outcome.map(|outcome| outcome.to_string()),
        gross_micro: available
            .then(|| event.gross_micro.map(|gross| gross.to_string()))
            .flatten(),
        shares_q64: available
            .then(|| event.shares_q64.map(|shares| shares.to_string()))
            .flatten(),
        stored_p_q64: available
            .then(|| {
                event
                    .outcome
                    .and_then(|outcome| event.stored_prices_q64[usize::from(outcome)])
            })
            .flatten()
            .map(|price| price.to_string()),
        availability: if available {
            "available"
        } else {
            "unavailable"
        },
        unknown_reasons: unknown.to_vec(),
    }
}
fn compare_signed(left: SignedAmount, right: SignedAmount) -> std::cmp::Ordering {
    match (left.negative, right.negative) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (true, true) => right.magnitude.cmp(&left.magnitude),
        _ => left.magnitude.cmp(&right.magnitude),
    }
}
fn address(key: Key) -> String {
    bs58::encode(key).into_string()
}
fn signed(amount: SignedAmount) -> String {
    format!(
        "{}{}",
        if amount.negative { "-" } else { "" },
        amount.magnitude
    )
}
fn roi(value: ExactRoi) -> RoiDto {
    RoiDto {
        numerator: signed(value.numerator),
        denominator: value.denominator.to_string(),
    }
}
fn parse_signed(value: &str) -> Result<SignedAmount, ReadApiError> {
    let negative = value.starts_with('-');
    SignedAmount::new(
        negative,
        value
            .trim_start_matches('-')
            .parse()
            .map_err(|_| ReadApiError::Accounting)?,
    )
    .map_err(|_| ReadApiError::Accounting)
}
fn parse_roi(value: &RoiDto) -> ExactRoi {
    ExactRoi {
        numerator: parse_signed(&value.numerator).unwrap(),
        denominator: value.denominator.parse().unwrap(),
    }
}
fn normalize(values: &mut Vec<String>) {
    values.sort();
    values.dedup();
}
fn reasons(availability: &Availability, period: ReadPeriod) -> Vec<String> {
    let mut values = match availability {
        Availability::Available => Vec::new(),
        Availability::Unavailable(values) => values
            .iter()
            .filter_map(|reason| {
                if *reason == UnavailableReason::MissingTerminalTime
                    && period != ReadPeriod::SevenDays
                {
                    return None;
                }
                Some(match reason {
                    UnavailableReason::UnknownOrigin => "unknown_origin".into(),
                    UnavailableReason::MissingConservation => "missing_conservation".into(),
                    UnavailableReason::AccountConservation => "account_conservation".into(),
                    UnavailableReason::Coverage => "coverage".into(),
                    UnavailableReason::MissingCensus => "missing_census".into(),
                    UnavailableReason::MissingPrefix { expected, found } => {
                        format!("missing_prefix:{expected}:{found}")
                    }
                    UnavailableReason::MissingCreated => "missing_created".into(),
                    UnavailableReason::MissingTerminalTime => "missing_terminal_time".into(),
                    UnavailableReason::AboveWatermark => "above_watermark".into(),
                    UnavailableReason::BonusPending => "bonus_pending".into(),
                })
            })
            .collect(),
    };
    normalize(&mut values);
    values
}
/// Event rows (price history, activity) carry no entitlement, so a pending
/// rule-1 pass cannot hide them; rows with entitlement amounts keep it.
fn event_reasons(availability: &Availability) -> Vec<String> {
    let mut values = reasons(availability, ReadPeriod::AllTime);
    values.retain(|reason| reason != "bonus_pending");
    values
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// One typed cache owns both legacy financial pages and analytics root fences.
struct PinnedAnalyticsSnapshot {
    root: AnalyticsRoot,
    protocol: AnalyticsProtocol,
    model: FinancialReadModel,
    snapshot_id: String,
    expires_at: u64,
    bytes: usize,
}
impl PinnedAnalyticsSnapshot {
    // Retained roots survive ordinary data refreshes, but never a change of
    // chain or program. Every consumer, including shares, uses this same fence.
    fn validate_current_binding(&self, model: &FinancialReadModel) -> Result<(), ReadApiError> {
        if self.model.projection.analytics.genesis != model.projection.analytics.genesis
            || self.model.projection.analytics.program != model.projection.analytics.program
        {
            return Err(ReadApiError::CursorContext);
        }
        Ok(())
    }
    fn cursor(&self, query: &AnalyticsQuery, offset: usize) -> String {
        let mut hash = Sha256::new();
        hash.update(match self.protocol {
            AnalyticsProtocol::V1 => b"flashpoint-analytics-cursor-v1\0".as_slice(),
            AnalyticsProtocol::V2 => b"flashpoint-analytics-cursor-v2-model-2\0".as_slice(),
        });
        hash.update(self.snapshot_id.as_bytes());
        hash.update(query.fingerprint());
        hash.update(self.model.projection.as_of.to_be_bytes());
        hash.update((offset as u64).to_be_bytes());
        hex(&hash.finalize())
    }
    fn page(&self, query: &AnalyticsQuery, cursor: Option<&str>) -> Result<Value, ReadApiError> {
        let mut page = self.model.analytics_page_version(query, self.protocol)?;
        page["snapshot_id"] = Value::String(self.snapshot_id.clone());
        page["expires_at"] = Value::String(self.expires_at.to_string());
        let rows = page["rows"].as_array().ok_or(ReadApiError::Accounting)?;
        let offset = if let Some(cursor) = cursor {
            let mut found = None;
            for offset in (query.limit..rows.len()).step_by(query.limit) {
                if self.cursor(query, offset) == cursor {
                    found = Some(offset);
                    break;
                }
            }
            found.ok_or(ReadApiError::CursorContext)?
        } else {
            0
        };
        let end = offset
            .checked_add(query.limit)
            .ok_or(ReadApiError::SnapshotCapacity)?
            .min(rows.len());
        let next = (end < rows.len()).then(|| self.cursor(query, end));
        let selected = rows[offset..end].to_vec();
        page["rows"] = Value::Array(selected);
        page["next_cursor"] = next.map(Value::String).unwrap_or(Value::Null);
        Ok(page)
    }
}
enum PinnedReadSnapshot {
    Financial(PinnedSnapshot),
    Analytics(PinnedAnalyticsSnapshot),
}
impl PinnedReadSnapshot {
    fn expires_at(&self) -> u64 {
        match self {
            Self::Financial(snapshot) => snapshot.expires_at,
            Self::Analytics(snapshot) => snapshot.expires_at,
        }
    }
    fn bytes(&self) -> usize {
        match self {
            Self::Financial(snapshot) => snapshot.bytes,
            Self::Analytics(snapshot) => snapshot.bytes,
        }
    }
}
struct PinnedSnapshot {
    query: ReadQuery,
    page: FinancialPageDto,
    bytes: usize,
    expires_at: u64,
}
impl PinnedSnapshot {
    fn cursor(&self, offset: usize) -> String {
        let mut hash = Sha256::new();
        hash.update(b"flashpoint-read-cursor-v1\0");
        hash.update(self.page.snapshot_id.as_bytes());
        hash.update(self.query.fingerprint());
        hash.update((offset as u64).to_be_bytes());
        hex(&hash.finalize())
    }
    fn page_at(&self, offset: usize) -> Result<Value, ReadApiError> {
        let mut page = self.page.clone();
        let end = (offset + self.query.limit).min(page.rows.len());
        page.next_cursor = (end < page.rows.len()).then(|| self.cursor(end));
        page.rows = page.rows[offset..end].to_vec();
        serde_json::to_value(page).map_err(|_| ReadApiError::Accounting)
    }
}
#[derive(Default)]
pub struct ReadSnapshotCache {
    snapshots: VecDeque<PinnedReadSnapshot>,
    bytes: usize,
}
impl ReadSnapshotCache {
    pub fn retained_snapshots(&self) -> usize {
        self.snapshots.len()
    }
    pub fn query(
        &mut self,
        model: &FinancialReadModel,
        query: &ReadQuery,
        cursor: Option<&str>,
        now_seconds: u64,
    ) -> Result<Value, ReadApiError> {
        if query.limit == 0 || query.limit > 100 {
            return Err(ReadApiError::InvalidLimit);
        }
        if let Some(cursor) = cursor {
            if cursor.len() != 64
                || !cursor
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            {
                return Err(ReadApiError::InvalidCursor);
            }
            for retained in &self.snapshots {
                let PinnedReadSnapshot::Financial(snapshot) = retained else {
                    continue;
                };
                // Only page boundaries in a retained snapshot can be addressed.
                for offset in
                    (snapshot.query.limit..snapshot.page.rows.len()).step_by(snapshot.query.limit)
                {
                    if snapshot.cursor(offset) == cursor {
                        if now_seconds >= snapshot.expires_at {
                            return Err(ReadApiError::ExpiredCursor);
                        }
                        if snapshot.query != *query {
                            return Err(ReadApiError::CursorContext);
                        }
                        return snapshot.page_at(offset);
                    }
                }
            }
            return Err(ReadApiError::InvalidCursor);
        }
        while self
            .snapshots
            .front()
            .is_some_and(|snapshot| now_seconds >= snapshot.expires_at())
        {
            self.evict();
        }
        let expires_at = now_seconds
            .checked_add(SNAPSHOT_TTL_SECONDS)
            .ok_or(ReadApiError::ClockOverflow)?;
        let (rows, excluded, mut unavailable) = model.rows(query)?;
        let sequence = SNAPSHOT_SEQUENCE
            .fetch_update(AtomicOrdering::Relaxed, AtomicOrdering::Relaxed, |value| {
                value.checked_add(1)
            })
            .map_err(|_| ReadApiError::SnapshotCapacity)?;
        let mut hash = Sha256::new();
        hash.update(b"flashpoint-read-snapshot-v1\0");
        hash.update(sequence.to_be_bytes());
        hash.update(query.fingerprint());
        hash.update(now_seconds.to_be_bytes());
        hash.update(model.projection.as_of.to_be_bytes());
        unavailable.extend(reasons(&model.projection.availability, query.period));
        for row in &rows {
            unavailable.extend(row.unknown_reasons.iter().cloned());
        }
        normalize(&mut unavailable);
        let mut coverage = model.coverage.clone();
        if query.period != ReadPeriod::SevenDays {
            coverage
                .unknown_reasons
                .retain(|reason| reason != "missing_terminal_time");
        }
        coverage.unknown_reasons.extend(unavailable);
        normalize(&mut coverage.unknown_reasons);
        coverage.complete = coverage.unknown_reasons.is_empty();
        let availability = if coverage.complete {
            "available"
        } else {
            "unavailable"
        };
        let page = FinancialPageDto {
            version: "1",
            snapshot_id: hex(&hash.finalize()),
            period: query.period.wire(),
            metric: query.metric.wire(),
            as_of: model.projection.as_of.to_string(),
            as_of_unix: model.as_of_unix.to_string(),
            commitment: "finalized",
            availability,
            coverage,
            units: UnitsDto {
                amount: "usdc_atomic",
                roi: "ratio",
                terminal_time: "unix_seconds_utc",
            },
            total_rows: rows.len().to_string(),
            rows,
            excluded_wallets: excluded.to_string(),
            next_cursor: None,
            expires_at: expires_at.to_string(),
        };
        let bytes = serde_json::to_vec(&page)
            .map_err(|_| ReadApiError::Accounting)?
            .len();
        if bytes > MAX_SNAPSHOT_BYTES || bytes > MAX_CACHE_BYTES {
            return Err(ReadApiError::SnapshotCapacity);
        }
        while self.snapshots.len() >= MAX_SNAPSHOTS || self.bytes + bytes > MAX_CACHE_BYTES {
            self.evict();
        }
        let snapshot = PinnedSnapshot {
            query: query.clone(),
            page,
            bytes,
            expires_at,
        };
        let first = snapshot.page_at(0)?;
        self.bytes += bytes;
        self.snapshots
            .push_back(PinnedReadSnapshot::Financial(snapshot));
        Ok(first)
    }
    /// A token pins a lifetime root model. Views and completed periods may
    /// change inside that fence; every page cursor binds the full closed query.
    pub fn analytics_query(
        &mut self,
        model: &FinancialReadModel,
        query: &AnalyticsQuery,
        snapshot_id: Option<&str>,
        cursor: Option<&str>,
        now_seconds: u64,
    ) -> Result<Value, ReadApiError> {
        self.analytics_query_versioned(
            model,
            query,
            snapshot_id,
            cursor,
            now_seconds,
            AnalyticsProtocol::V1,
        )
    }
    pub fn analytics_query_versioned(
        &mut self,
        model: &FinancialReadModel,
        query: &AnalyticsQuery,
        snapshot_id: Option<&str>,
        cursor: Option<&str>,
        now_seconds: u64,
        protocol: AnalyticsProtocol,
    ) -> Result<Value, ReadApiError> {
        query.validate()?;
        if cursor.is_some() && snapshot_id.is_none() {
            return Err(ReadApiError::InvalidCursor);
        }
        if let Some(cursor) = cursor {
            validate_token(cursor)?;
        }
        if let Some(snapshot_id) = snapshot_id {
            validate_token(snapshot_id)?;
            let retained = self
                .snapshots
                .iter()
                .find_map(|snapshot| match snapshot {
                    PinnedReadSnapshot::Analytics(snapshot)
                        if snapshot.snapshot_id == snapshot_id =>
                    {
                        Some(snapshot)
                    }
                    _ => None,
                })
                .ok_or(ReadApiError::InvalidCursor)?;
            if now_seconds >= retained.expires_at {
                return Err(ReadApiError::ExpiredCursor);
            }
            if retained.root != query.root || retained.protocol != protocol {
                return Err(ReadApiError::CursorContext);
            }
            retained.validate_current_binding(model)?;
            return retained.page(query, cursor);
        }
        while self
            .snapshots
            .front()
            .is_some_and(|snapshot| now_seconds >= snapshot.expires_at())
        {
            self.evict();
        }
        let expires_at = now_seconds
            .checked_add(SNAPSHOT_TTL_SECONDS)
            .ok_or(ReadApiError::ClockOverflow)?;
        let frozen = model.analytics_root_model(query.root, protocol)?;
        let material = frozen.analytics_retained_material(query.root, protocol)?;
        let bytes = material.len();
        if bytes > MAX_SNAPSHOT_BYTES || bytes > MAX_CACHE_BYTES {
            return Err(ReadApiError::SnapshotCapacity);
        }
        while self.snapshots.len() >= MAX_SNAPSHOTS
            || self
                .bytes
                .checked_add(bytes)
                .ok_or(ReadApiError::SnapshotCapacity)?
                > MAX_CACHE_BYTES
        {
            self.evict();
        }
        let sequence = SNAPSHOT_SEQUENCE
            .fetch_update(AtomicOrdering::Relaxed, AtomicOrdering::Relaxed, |value| {
                value.checked_add(1)
            })
            .map_err(|_| ReadApiError::SnapshotCapacity)?;
        let mut hash = Sha256::new();
        hash.update(protocol.domain());
        if protocol == AnalyticsProtocol::V2 {
            hash.update(&material);
        }
        hash.update(sequence.to_be_bytes());
        hash.update(now_seconds.to_be_bytes());
        hash.update(frozen.projection.as_of.to_be_bytes());
        hash.update(
            serde_json::to_vec(&frozen.analytics_binding(query.root)?)
                .map_err(|_| ReadApiError::Accounting)?,
        );
        let pinned = PinnedAnalyticsSnapshot {
            root: query.root,
            protocol,
            model: frozen,
            snapshot_id: hex(&hash.finalize()),
            expires_at,
            bytes,
        };
        let first = pinned.page(query, None)?;
        self.bytes = self
            .bytes
            .checked_add(bytes)
            .ok_or(ReadApiError::SnapshotCapacity)?;
        self.snapshots
            .push_back(PinnedReadSnapshot::Analytics(pinned));
        Ok(first)
    }
    /// Share rendering receives the exact immutable wallet root already read by
    /// the caller, after checking its binding against the current service model.
    /// It never falls back to the latest mutable financial rows.
    pub fn wallet_analytics_model(
        &self,
        model: &FinancialReadModel,
        snapshot_id: &str,
        wallet: Key,
        period: ReadPeriod,
        now_seconds: u64,
    ) -> Result<FinancialReadModel, ReadApiError> {
        self.wallet_analytics_root(model, snapshot_id, wallet, period, now_seconds)
            .map(|(model, _)| model)
    }
    /// Return the retained root's original expiry together with its model, so
    /// dependent share snapshots cannot outlive their financial fence.
    pub fn wallet_analytics_root(
        &self,
        model: &FinancialReadModel,
        snapshot_id: &str,
        wallet: Key,
        period: ReadPeriod,
        now_seconds: u64,
    ) -> Result<(FinancialReadModel, u64), ReadApiError> {
        validate_token(snapshot_id)?;
        // Period validation shares the same query owner, without pinning period
        // to the lifetime root: 7d summary and all-time positions share a fence.
        AnalyticsQuery {
            root: AnalyticsRoot::Wallet(wallet),
            view: AnalyticsView::Summary,
            period,
            outcome: None,
            metric: None,
            limit: 50,
        }
        .validate()?;
        let retained = self
            .snapshots
            .iter()
            .find_map(|snapshot| match snapshot {
                PinnedReadSnapshot::Analytics(snapshot) if snapshot.snapshot_id == snapshot_id => {
                    Some(snapshot)
                }
                _ => None,
            })
            .ok_or(ReadApiError::InvalidCursor)?;
        if now_seconds >= retained.expires_at {
            return Err(ReadApiError::ExpiredCursor);
        }
        if retained.root != AnalyticsRoot::Wallet(wallet) {
            return Err(ReadApiError::CursorContext);
        }
        retained.validate_current_binding(model)?;
        Ok((retained.model.clone(), retained.expires_at))
    }
    fn evict(&mut self) {
        if let Some(snapshot) = self.snapshots.pop_front() {
            self.bytes -= snapshot.bytes();
        }
    }
}

#[cfg(test)]
mod coverage_tests {
    use super::super::accounting::{OutcomeAccounting, PositionAccounting, TerminalTransaction};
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
            terminal: (status == state::status::RESOLVED || status == state::status::VOID)
                .then_some(TerminalTransaction {
                    slot: u64::MAX,
                    signature: vec![3; 64],
                    block_time: time,
                }),
            accruals: BTreeMap::new(),
            availability: Availability::Available,
        }
    }

    use super::*;
    use std::collections::BTreeMap;
    #[test]
    fn coverage_reason_cannot_leave_page_available() {
        let projection = AccountingProjection {
            as_of: 1,
            availability: Availability::Available,
            markets: BTreeMap::new(),
            positions: BTreeMap::new(),
            referrers: BTreeMap::new(),
            subjects: BTreeMap::new(),
            missing_prefix: BTreeMap::new(),
            analytics: Default::default(),
        };
        let mut model = FinancialReadModel::from_projection(projection, 1_800_000_000).unwrap();
        model
            .coverage
            .unknown_reasons
            .push("source_evidence_missing".into());
        let page = ReadSnapshotCache::default()
            .query(&model, &ReadQuery::history(), None, 10)
            .unwrap();
        assert_eq!(page["coverage"]["complete"], false);
        assert_eq!(page["availability"], "unavailable");
    }
    #[test]
    fn coverage_reason_also_hides_opted_in_open_amounts() {
        let id = [91; 32];
        let key = anchor_lang::prelude::Pubkey::find_program_address(
            &[state::seeds::MARKET, &id],
            &market_client::ID,
        )
        .0
        .to_bytes();
        let mut model = FinancialReadModel::from_projection(
            AccountingProjection {
                as_of: 1,
                availability: Availability::Available,
                markets: BTreeMap::from([(key, market(91, None, state::status::OPEN))]),
                positions: BTreeMap::from([(
                    (key, [1; 32]),
                    PositionAccounting {
                        gross: 42,
                        ..PositionAccounting::default()
                    },
                )]),
                referrers: BTreeMap::new(),
                subjects: BTreeMap::new(),
                missing_prefix: BTreeMap::new(),
                analytics: Default::default(),
            },
            1_800_000_000,
        )
        .unwrap();
        model
            .coverage
            .unknown_reasons
            .push("source_evidence_missing".into());
        let rows = model.open_positions([1; 32]).unwrap();
        assert_eq!(rows[0].availability, "unavailable");
        assert!(rows[0].gross.is_none());
        assert!(rows[0].shares_q64.is_none());
    }
}

#[cfg(test)]
mod bonus_record_tests {
    use super::*;
    /// The bound holds at its exact value: a wallet with one record more is
    /// unavailable, never truncated to the bound; analytics roots copy none.
    // inventory: negative
    #[test]
    fn a_wallet_with_more_records_than_a_response_carries_is_unavailable() {
        let projection = AccountingProjection {
            as_of: 1,
            availability: Availability::Available,
            markets: Default::default(),
            positions: Default::default(),
            referrers: Default::default(),
            subjects: Default::default(),
            missing_prefix: Default::default(),
            analytics: Default::default(),
        };
        let mut model = FinancialReadModel::from_projection(projection, 1_800_000_000).unwrap();
        let record = BuyRecord {
            outcome: 7,
            since: u32::MAX,
            shares: u128::MAX,
            gross: u64::MAX,
        };
        let wallets = [(1, MAX_BONUS_RECORDS), (2, MAX_BONUS_RECORDS + 1)]
            .map(|(wallet, count)| ([wallet; 32], ([3; 32], vec![record; count])));
        model.bonus_records = BonusRecordIndex {
            markets: Some(
                [(
                    [9; 32],
                    BonusMarketRecords::Verified {
                        market_id: [5; 32],
                        wallets: wallets.into(),
                    },
                )]
                .into(),
            ),
        };
        let served = model.wallet_bonus_records([9; 32], [1; 32]).unwrap();
        assert_eq!(served.records.len(), MAX_BONUS_RECORDS);
        assert_eq!(served.buy_count, MAX_BONUS_RECORDS.to_string());
        assert_eq!(
            model.wallet_bonus_records([9; 32], [2; 32]).err(),
            Some(ReadApiError::SnapshotCapacity)
        );
        // A public analytics root (and the share snapshot cut from it) is
        // cached under a size bound that excludes the records: it carries none.
        for root in [
            AnalyticsRoot::Wallet([1; 32]),
            AnalyticsRoot::Wallet([2; 32]),
        ] {
            for protocol in [AnalyticsProtocol::V1, AnalyticsProtocol::V2] {
                let frozen = model.analytics_root_model(root, protocol).unwrap();
                assert!(frozen.bonus_records.markets.is_none());
            }
        }
        assert!(model.bonus_records.markets.is_some());
    }
}
