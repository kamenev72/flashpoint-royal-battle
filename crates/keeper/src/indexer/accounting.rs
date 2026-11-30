//! Pure finalized monetary replay. Retained admission and account custody belong to Store.
use super::{
    codec::{EventEnvelope, ProgramEvent},
    outcome::{classify_receipt, ValidationMode},
    store::IndexSnapshot,
};
use market_client::{
    bonus::{self, BuyRecord, ClaimProgress, Frozen, PassProgress, Scalars},
    events::SettlementKind,
    state,
};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};
pub type Key = [u8; 32];
/// Each market retains at most this many public canonical events. Reaching
/// its cap makes that root's analytics unavailable, without changing money
/// replay or making unrelated markets unavailable.
pub const MAX_ANALYTICS_EVENTS: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CausalEventId {
    pub slot: u64,
    pub block_ordinal: u32,
    pub outer_index: u32,
    pub inner_ordinal: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalyticsEventKind {
    MarketCreated,
    Bought,
    Settled,
    Paused,
    Resumed,
    AdmissionExtended,
    Resolved,
    Voided,
}
impl AnalyticsEventKind {
    pub fn wire(self) -> &'static str {
        match self {
            Self::MarketCreated => "MarketCreated",
            Self::Bought => "Bought",
            Self::Settled => "Settled",
            Self::Paused => "Paused",
            Self::Resumed => "Resumed",
            Self::AdmissionExtended => "AdmissionExtended",
            Self::Resolved => "Resolved",
            Self::Voided => "Voided",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnalyticsEvent {
    pub id: CausalEventId,
    pub market: Key,
    pub kind: AnalyticsEventKind,
    pub block_time: Option<i64>,
    pub authority: Option<Key>,
    pub outcome: Option<u8>,
    pub gross_micro: Option<u64>,
    pub shares_q64: Option<u128>,
    /// Initial prices exist only on an admitted MarketCreated. Bought retains
    /// the stored post-p for its outcome, never gross/shares execution price.
    pub stored_prices_q64: [Option<u128>; 8],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnalyticsPrice {
    pub q64: u128,
    pub id: CausalEventId,
    pub block_time: Option<i64>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnalyticsAccounting {
    pub genesis: Option<Key>,
    pub program: Option<Key>,
    pub events: Vec<AnalyticsEvent>,
    pub prices: BTreeMap<(Key, u8), AnalyticsPrice>,
    pub capacity_exceeded: bool,
    pub overflow_markets: BTreeSet<Key>,
    #[doc(hidden)]
    pub retained_per_market: BTreeMap<Key, usize>,
}
impl AnalyticsAccounting {
    fn retain(&mut self, event: AnalyticsEvent) {
        let count = self.retained_per_market.entry(event.market).or_default();
        if *count == MAX_ANALYTICS_EVENTS {
            self.overflow_markets.insert(event.market);
            return;
        }
        *count += 1;
        for (outcome, value) in event.stored_prices_q64.iter().enumerate() {
            if let Some(q64) = value {
                self.prices.insert(
                    (event.market, outcome as u8),
                    AnalyticsPrice {
                        q64: *q64,
                        id: event.id,
                        block_time: event.block_time,
                    },
                );
            }
        }
        self.events.push(event);
    }
}

/// Full 128x128-bit product, then quotient/remainder conversion to micro-USDC.
/// Every limb intermediate is bounded by (2^64-1)^2+2*(2^64-1)=2^128-1.
/// No private curve-math helper, saturating arithmetic, or floating point.
fn full_product(left: u128, right: u128) -> Result<[u64; 4]> {
    let a = [left as u64, (left >> 64) as u64];
    let b = [right as u64, (right >> 64) as u64];
    let mut product = [0u64; 4];
    for i in 0..2 {
        let mut carry = 0u128;
        for j in 0..2 {
            let value = u128::from(a[i])
                .checked_mul(u128::from(b[j]))
                .and_then(|value| value.checked_add(u128::from(product[i + j])))
                .and_then(|value| value.checked_add(carry))
                .ok_or(AccountingError::Overflow)?;
            product[i + j] = value as u64;
            carry = value >> 64;
        }
        product[i + 2] = u64::try_from(carry).map_err(|_| AccountingError::Overflow)?;
    }
    Ok(product)
}
pub fn indicative_curve_value_micro(shares_q64: u128, price_q64: u128) -> Result<u64> {
    let product = full_product(shares_q64, price_q64)?;
    let high = (u128::from(product[3]) << 64) | u128::from(product[2]);
    let low_fraction = (u128::from(product[1])
        .checked_mul(1_000_000)
        .and_then(|value| value.checked_add((u128::from(product[0]) * 1_000_000) >> 64))
        .ok_or(AccountingError::Overflow)?)
        >> 64;
    let micro = high
        .checked_mul(1_000_000)
        .and_then(|value| value.checked_add(low_fraction))
        .ok_or(AccountingError::Overflow)?;
    u64::try_from(micro).map_err(|_| AccountingError::Overflow)
}
/// Compare exact nonnegative ratios with checked full-width cross products.
pub fn compare_unsigned_ratios(a: u128, b: u128, c: u128, d: u128) -> Result<Ordering> {
    require(b != 0 && d != 0, "zero ratio denominator")?;
    let left = full_product(a, d)?;
    let right = full_product(c, b)?;
    Ok(left.iter().rev().cmp(right.iter().rev()))
}
/// Ratios are formed only after each outcome has been floored to micro-USDC.
pub fn indicative_change(value_micro: u64, gross_micro: u128) -> Option<ExactRoi> {
    let gross = u64::try_from(gross_micro).ok()?;
    ExactRoi::new(
        SignedAmount::difference(value_micro.into(), gross.into()),
        gross.into(),
    )
}
/// Why `AccountingProjection::prove_replay` refused, in its check order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayGateError {
    Incomplete,
    VaultSource,
    VaultKeys,
    VaultIdentity,
    Conservation,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountingError {
    Overflow,
    NegativeZero,
    InvalidWidth,
    Receipt,
    Inconsistent(&'static str),
}
impl std::fmt::Display for AccountingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "accounting refused: {self:?}")
    }
}
impl std::error::Error for AccountingError {}
type Result<T> = std::result::Result<T, AccountingError>;
fn add(a: u128, b: u128) -> Result<u128> {
    a.checked_add(b).ok_or(AccountingError::Overflow)
}
fn sub(a: u128, b: u128) -> Result<u128> {
    a.checked_sub(b)
        .ok_or(AccountingError::Inconsistent("negative unsigned balance"))
}
fn require(ok: bool, reason: &'static str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(AccountingError::Inconsistent(reason))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignedAmount {
    pub negative: bool,
    pub magnitude: u128,
}
impl SignedAmount {
    pub const ZERO: Self = Self {
        negative: false,
        magnitude: 0,
    };
    pub fn new(negative: bool, magnitude: u128) -> Result<Self> {
        if negative && magnitude == 0 {
            Err(AccountingError::NegativeZero)
        } else {
            Ok(Self {
                negative,
                magnitude,
            })
        }
    }
    pub fn difference(a: u128, b: u128) -> Self {
        Self {
            negative: a < b,
            magnitude: if a < b { b - a } else { a - b },
        }
    }
    pub fn checked_add(self, other: Self) -> Result<Self> {
        Self::new(self.negative, self.magnitude)?;
        Self::new(other.negative, other.magnitude)?;
        if self.negative == other.negative {
            Self::new(self.negative, add(self.magnitude, other.magnitude)?)
        } else if self.magnitude >= other.magnitude {
            Ok(Self {
                negative: self.negative && self.magnitude != other.magnitude,
                magnitude: self.magnitude - other.magnitude,
            })
        } else {
            Self::new(other.negative, other.magnitude - self.magnitude)
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactRoi {
    pub numerator: SignedAmount,
    pub denominator: u128,
}
impl ExactRoi {
    pub fn new(numerator: SignedAmount, denominator: u128) -> Option<Self> {
        if denominator == 0 || (numerator.negative && numerator.magnitude == 0) {
            None
        } else {
            Some(Self {
                numerator,
                denominator,
            })
        }
    }
    pub fn compare(&self, other: &Self) -> Result<Ordering> {
        require(
            self.denominator > 0 && other.denominator > 0,
            "zero ROI denominator",
        )?;
        SignedAmount::new(self.numerator.negative, self.numerator.magnitude)?;
        SignedAmount::new(other.numerator.negative, other.numerator.magnitude)?;
        if self.numerator.negative != other.numerator.negative {
            return Ok(if self.numerator.negative {
                Ordering::Less
            } else {
                Ordering::Greater
            });
        }
        let c = compare_fraction(
            self.numerator.magnitude,
            self.denominator,
            other.numerator.magnitude,
            other.denominator,
        );
        Ok(if self.numerator.negative {
            c.reverse()
        } else {
            c
        })
    }
}
// Euclid reduces each remainder; at most 256 iterations for 128-bit inputs.
fn compare_fraction(mut a: u128, mut b: u128, mut c: u128, mut d: u128) -> Ordering {
    let mut reverse = false;
    loop {
        let x = a / b;
        let y = c / d;
        if x != y {
            return if reverse {
                x.cmp(&y).reverse()
            } else {
                x.cmp(&y)
            };
        }
        let r = a % b;
        let s = c % d;
        if r == 0 || s == 0 {
            let cmp = r.cmp(&s);
            return if reverse { cmp.reverse() } else { cmp };
        }
        a = b;
        b = r;
        c = d;
        d = s;
        reverse = !reverse;
    }
}
pub use crate::store::{
    decode_u128 as decode_be16, decode_u64 as decode_be8, encode_u128 as encode_be16,
    encode_u64 as encode_be8,
};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnavailableReason {
    UnknownOrigin,
    MissingConservation,
    AccountConservation,
    Coverage,
    MissingCensus,
    MissingPrefix {
        expected: u64,
        found: u64,
    },
    MissingCreated,
    MissingTerminalTime,
    AboveWatermark,
    /// A resolved rule-1 market (FP-064) whose bonus pass has not finished and
    /// whose fallback has not run: winning claims are not fixed yet. It is a
    /// per-market reason only; money conservation does not depend on it.
    BonusPending,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable(Vec<UnavailableReason>),
}
impl Availability {
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalTransaction {
    pub slot: u64,
    pub signature: Vec<u8>,
    pub block_time: Option<i64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutcomeAccounting {
    pub r: u128,
    pub s: u128,
    pub p: u128,
}
impl Default for OutcomeAccounting {
    fn default() -> Self {
        Self {
            r: 0,
            s: 0,
            p: state::P0_Q64,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccrualAccounting {
    pub amount: u128,
    pub swept: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarketAccounting {
    pub market_id: Key,
    pub source_id: u8,
    pub fixture_id: u64,
    pub k: u8,
    pub template_id: u16,
    pub template_version: u16,
    pub question_key: Key,
    pub birth_ref: Key,
    pub terms_hash: Key,
    pub admission_deadline_slot: u64,
    pub status: u8,
    pub epoch: u32,
    pub event_seq: u64,
    pub lifecycle_seq: u64,
    pub outcomes: [OutcomeAccounting; 8],
    pub reserve_r: u128,
    pub fee_locked: u128,
    pub total_gross: u128,
    pub buy_count: u64,
    pub cashback_accrued: u128,
    pub referral_accrued: u128,
    pub referral_swept: u128,
    pub treasury_withdrawn: u128,
    pub paid_winnings: u128,
    pub paid_cashback: u128,
    pub paid_refunds: u128,
    pub r_final: u64,
    pub s_winner: u128,
    pub winning_outcome: u8,
    pub void_reason: u8,
    pub resolution_ref: Key,
    pub terminal: Option<TerminalTransaction>,
    pub accruals: BTreeMap<Key, AccrualAccounting>,
    pub availability: Availability,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PositionAccounting {
    pub shares: [u128; 8],
    pub gross_by_outcome: [u128; 8],
    pub gross: u128,
    pub buy_count: u64,
    pub cashback_accrued: u128,
    pub winnings: u128,
    pub entitlement: u128,
    pub profit: Option<SignedAmount>,
    pub roi: Option<ExactRoi>,
    pub paid: u128,
    pub claimable: u128,
    pub refund: u128,
    pub delivered: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReferrerAccounting {
    pub subject: Key,
    pub subject_seq: u64,
    pub accrued: u128,
    pub unswept: u128,
    pub swept: u128,
    pub claimable: u128,
    pub paid: u128,
    pub claimed_total: u128,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountingProjection {
    pub as_of: u64,
    pub availability: Availability,
    pub markets: BTreeMap<Key, MarketAccounting>,
    pub positions: BTreeMap<(Key, Key), PositionAccounting>,
    pub referrers: BTreeMap<Key, ReferrerAccounting>,
    pub subjects: BTreeMap<Key, u64>,
    pub missing_prefix: BTreeMap<String, Vec<UnavailableReason>>,
    pub analytics: AnalyticsAccounting,
}
fn stream(key: Key, market: bool) -> String {
    format!(
        "{}:{}",
        if market { "market" } else { "subject" },
        bs58::encode(key).into_string()
    )
}
fn ledger(referrer: Key) -> Key {
    anchor_lang::prelude::Pubkey::find_program_address(
        &[state::seeds::REFERRER_LEDGER, &referrer],
        &market_client::ID,
    )
    .0
    .to_bytes()
}
/// Rule-1 (FP-064) replay of one market: the program's open-time clock, the
/// buy records in chain order and the claim scalars once a pass or the
/// fallback fixed them. Rule-0 markets have none.
#[derive(Clone, Debug, Default)]
struct LateBonusReplay {
    open_secs: u32,
    last_resume_ts: i64,
    resolved_ts: Option<i64>,
    scalars: Option<Scalars>,
    records: Vec<BuyRecord>,
    /// The buyer of each record, in the same order.
    authorities: Vec<Key>,
}
fn chain_of(records: &[BuyRecord]) -> [u8; 32] {
    records.iter().fold(bonus::EMPTY_CHAIN, |chain, record| {
        bonus::chain_step(&chain, record)
    })
}
fn bonus_frozen(m: &MarketAccounting, b: &LateBonusReplay) -> Frozen {
    Frozen {
        winning_outcome: m.winning_outcome,
        r_final: m.r_final,
        s_winner: m.s_winner,
        answer_since: b.open_secs,
    }
}
fn bonus_deadline(b: &LateBonusReplay, after: i64) -> Result<i64> {
    b.resolved_ts
        .ok_or(AccountingError::Inconsistent("bonus resolve time"))?
        .checked_add(after)
        .ok_or(AccountingError::Overflow)
}
/// What `settle_bonus` pays a position from its own records, replayed exactly
/// as the program replays them.
fn bonus_records_claim(
    m: &MarketAccounting,
    b: &LateBonusReplay,
    scalars: &Scalars,
    records: &[BuyRecord],
    pos: &PositionAccounting,
) -> Result<u64> {
    let frozen = bonus_frozen(m, b);
    let count = u32::try_from(pos.buy_count).map_err(|_| AccountingError::Overflow)?;
    let mut progress = ClaimProgress::default();
    progress
        .feed(records, &frozen, scalars, count)
        .map_err(|_| AccountingError::Inconsistent("bonus claim records"))?;
    progress
        .finish(
            &chain_of(records),
            count,
            pos.shares[usize::from(m.winning_outcome)],
            &frozen,
        )
        .map_err(|_| AccountingError::Inconsistent("bonus claim records"))
}
/// The winnings a rule-1 `Settled` may carry: the records claim, or the valve
/// claim once `VALVE_SECS` passed; before the pass or fallback only a position
/// without winning shares can settle.
fn bonus_settled_winnings(
    m: &MarketAccounting,
    b: &LateBonusReplay,
    records: &[BuyRecord],
    pos: &PositionAccounting,
    reported: u64,
    unix_ts: i64,
) -> Result<u64> {
    let winning_shares = pos.shares[usize::from(m.winning_outcome)];
    let Some(scalars) = b.scalars else {
        require(winning_shares == 0, "bonus claim before final")?;
        return Ok(0);
    };
    let claim = bonus_records_claim(m, b, &scalars, records, pos)?;
    if reported == claim {
        return Ok(claim);
    }
    let count = u32::try_from(pos.buy_count).map_err(|_| AccountingError::Overflow)?;
    let valve = bonus::valve_winnings(winning_shares, count, &bonus_frozen(m, b), scalars.tau)
        .map_err(|_| AccountingError::Inconsistent("bonus valve"))?;
    require(
        unix_ts >= bonus_deadline(b, bonus::VALVE_SECS)? && reported == valve,
        "bonus claim amount",
    )?;
    Ok(valve)
}
/// Replay only admitted canonical receipts at or below the committed watermark.
pub fn project_accounting(snapshot: &IndexSnapshot) -> Result<AccountingProjection> {
    replay(snapshot).map(|(p, _)| p)
}
/// Every rule-1 market's buy records in chain order with their buyers, from one
/// replay, the same as `project_accounting`'s: the only history source of the
/// crank and of the read API's wallet records. A market without rule 1 or with
/// a missing event prefix has no entry, so a caller tells the two apart by the
/// market account's rule byte, never by this map.
pub fn late_bonus_record_sets(
    snapshot: &IndexSnapshot,
) -> Result<BTreeMap<Key, Vec<(Key, BuyRecord)>>> {
    let (p, late_bonus) = replay(snapshot)?;
    Ok(late_bonus
        .into_iter()
        .filter(|(market, _)| !p.missing_prefix.contains_key(&stream(*market, true)))
        .map(|(market, b)| (market, b.authorities.into_iter().zip(b.records).collect()))
        .collect())
}
/// One rule-1 market's records from `late_bonus_record_sets`.
pub fn late_bonus_records(snapshot: &IndexSnapshot, market: Key) -> Result<Vec<(Key, BuyRecord)>> {
    late_bonus_record_sets(snapshot)?
        .remove(&market)
        .ok_or(AccountingError::Inconsistent("late bonus records"))
}
fn replay(
    snapshot: &IndexSnapshot,
) -> Result<(AccountingProjection, BTreeMap<Key, LateBonusReplay>)> {
    let mut p = AccountingProjection {
        as_of: snapshot.watermark,
        availability: Availability::Available,
        markets: BTreeMap::new(),
        positions: BTreeMap::new(),
        referrers: BTreeMap::new(),
        subjects: BTreeMap::new(),
        missing_prefix: BTreeMap::new(),
        analytics: AnalyticsAccounting {
            genesis: snapshot.binding.as_ref().map(|binding| binding.genesis),
            program: snapshot.binding.as_ref().map(|binding| binding.program),
            ..AnalyticsAccounting::default()
        },
    };
    let coverage = serde_json::from_slice::<serde_json::Value>(&snapshot.coverage).ok();
    let mut global = Vec::new();
    if coverage
        .as_ref()
        .and_then(|v| v["origin_admitted"].as_bool())
        != Some(true)
    {
        global.push(UnavailableReason::UnknownOrigin);
    }
    if coverage.as_ref().and_then(|v| v["complete"].as_bool()) != Some(true)
        || coverage
            .as_ref()
            .and_then(|v| v["as_of"].as_str())
            .and_then(|s| s.parse::<u64>().ok())
            != Some(snapshot.watermark)
    {
        global.push(UnavailableReason::Coverage);
    }
    let census = super::run::decode_census(&snapshot.census).ok();
    if census
        .as_ref()
        .map_or(true, |c| c.context_slot != snapshot.watermark)
    {
        global.push(UnavailableReason::MissingCensus);
    }
    let mut late_bonus: BTreeMap<Key, LateBonusReplay> = BTreeMap::new();
    let mut bonus_records: BTreeMap<(Key, Key), Vec<BuyRecord>> = BTreeMap::new();
    let mut events = Vec::new();
    for retained in &snapshot.canonical_receipts {
        let r = &retained.context;
        require(r.finalized, "nonfinal canonical receipt")?;
        if let Some(binding) = &snapshot.binding {
            require(
                r.genesis == binding.genesis && r.program == binding.program,
                "canonical analytics binding",
            )?;
        }
        let input = r.input().map_err(|_| AccountingError::Receipt)?;
        let decoded = classify_receipt(
            &input.raw,
            &input.context,
            ValidationMode::GenericConfigured,
        )
        .map_err(|_| AccountingError::Receipt)?
        .decoded;
        if r.slot > snapshot.watermark {
            continue;
        }
        for e in decoded.events {
            events.push((
                r.slot,
                r.block_ordinal,
                e.physical.outer_index,
                e.physical.inner_ordinal,
                r.signature.clone(),
                decoded.block_time,
                e,
            ));
        }
    }
    events.sort_by_key(|e| (e.0, e.1, e.2, e.3));
    let mut seqs: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    for e in &events {
        let (key, n, m) = match e.6.decoded.envelope {
            EventEnvelope::Market {
                market, event_seq, ..
            } => (market, event_seq, true),
            EventEnvelope::Subject {
                subject,
                subject_seq,
                ..
            } => (subject, subject_seq, false),
        };
        seqs.entry(stream(key, m)).or_default().insert(n);
    }
    for (s, ns) in &seqs {
        let mut expected = 1;
        for n in ns {
            if *n != expected {
                p.missing_prefix.entry(s.clone()).or_default().push(
                    UnavailableReason::MissingPrefix {
                        expected,
                        found: *n,
                    },
                );
                break;
            }
            expected = expected.checked_add(1).ok_or(AccountingError::Overflow)?;
        }
    }
    if let Some(c) = census {
        // A ledger can exist without an emitted claim. Only its zero sequence
        // is inferred from census; balances still come from all market sweeps.
        use anchor_lang::Discriminator;
        for target in &c.targets {
            if let super::SemanticEventKey::Subject {
                subject,
                subject_seq: 0,
            } = target
            {
                p.subjects.entry(*subject).or_insert(0);
            }
        }
        for row in &c.accounts {
            if row
                .account
                .data
                .starts_with(state::ReferrerLedger::DISCRIMINATOR)
            {
                let ledger: state::ReferrerLedger =
                    crate::reconcile::decode(&row.account).map_err(|_| AccountingError::Receipt)?;
                if ledger.seq == 0 {
                    p.referrers
                        .entry(ledger.referrer.to_bytes())
                        .or_insert(ReferrerAccounting {
                            subject: row.pubkey,
                            ..ReferrerAccounting::default()
                        });
                }
            }
        }
        let targets = c
            .targets
            .iter()
            .map(|target| match target {
                super::SemanticEventKey::Market { market, .. } => stream(*market, true),
                super::SemanticEventKey::Subject { subject, .. } => stream(*subject, false),
            })
            .collect::<BTreeSet<_>>();
        for s in seqs.keys() {
            if !targets.contains(s) {
                p.missing_prefix
                    .entry(s.clone())
                    .or_default()
                    .push(UnavailableReason::MissingCensus);
            }
        }
        for target in c.targets {
            let (key, n, m) = match target {
                super::SemanticEventKey::Market { market, event_seq } => (market, event_seq, true),
                super::SemanticEventKey::Subject {
                    subject,
                    subject_seq,
                } => (subject, subject_seq, false),
            };
            let s = stream(key, m);
            let seen = seqs.get(&s).map_or(0, |n| n.len() as u64);
            if seen != n {
                p.missing_prefix
                    .entry(s)
                    .or_default()
                    .push(UnavailableReason::MissingPrefix {
                        expected: n,
                        found: seen,
                    });
            }
        }
    }
    for (slot, block_ordinal, outer_index, inner_ordinal, signature, block_time, e) in events {
        let event_id = CausalEventId {
            slot,
            block_ordinal,
            outer_index: u32::from(outer_index),
            inner_ordinal: u32::from(inner_ordinal),
        };
        let (key, n, is_market, unix_ts) = match e.decoded.envelope {
            EventEnvelope::Market {
                market,
                event_seq,
                unix_ts,
                ..
            } => (market, event_seq, true, unix_ts),
            EventEnvelope::Subject {
                subject,
                subject_seq,
                unix_ts,
                ..
            } => (subject, subject_seq, false, unix_ts),
        };
        let s = stream(key, is_market);
        if is_market
            && !p.markets.contains_key(&key)
            && !matches!(e.decoded.event, ProgramEvent::MarketCreated(_))
        {
            p.missing_prefix
                .entry(s.clone())
                .or_default()
                .push(UnavailableReason::MissingCreated);
        }
        if p.missing_prefix.contains_key(&s) {
            continue;
        }
        if !is_market {
            p.subjects.insert(key, n);
            match e.decoded.event {
                ProgramEvent::ConfigChanged(_) => {}
                ProgramEvent::ReferralClaimed(v) => {
                    require(key == ledger(v.referrer.to_bytes()), "referral subject")?;
                    require(v.amount >= state::REFERRER_MIN_CLAIM, "referral minimum")?;
                    let l = p.referrers.entry(v.referrer.to_bytes()).or_default();
                    l.subject = key;
                    l.subject_seq = n;
                    if u128::from(v.amount) > l.claimable
                        && (!global.is_empty() || !p.missing_prefix.is_empty())
                    {
                        p.missing_prefix
                            .entry(s.clone())
                            .or_default()
                            .push(UnavailableReason::Coverage);
                        continue;
                    }
                    l.claimable = sub(l.claimable, v.amount.into())?;
                    l.paid = add(l.paid, v.amount.into())?;
                    l.claimed_total = l.paid;
                }
                _ => return Err(AccountingError::Inconsistent("subject event kind")),
            }
            continue;
        }
        let terminal = TerminalTransaction {
            slot,
            signature,
            block_time,
        };
        if let ProgramEvent::MarketCreated(v) = e.decoded.event {
            require(
                n == 1 && !p.markets.contains_key(&key),
                "market creation sequence",
            )?;
            require(
                (state::K_MIN..=state::K_MAX).contains(&v.k),
                "market outcomes",
            )?;
            let expected_id = market_client::market_id(
                v.source_id,
                v.fixture_id,
                v.template_id,
                v.template_version,
                &v.question_key,
                &v.birth_ref,
            );
            let expected_key = anchor_lang::prelude::Pubkey::find_program_address(
                &[state::seeds::MARKET, &expected_id],
                &market_client::ID,
            )
            .0
            .to_bytes();
            require(
                v.market_id == expected_id && key == expected_key,
                "market identity",
            )?;
            p.markets.insert(
                key,
                MarketAccounting {
                    market_id: v.market_id,
                    source_id: v.source_id,
                    fixture_id: v.fixture_id,
                    k: v.k,
                    template_id: v.template_id,
                    template_version: v.template_version,
                    question_key: v.question_key,
                    birth_ref: v.birth_ref,
                    terms_hash: v.terms_hash,
                    admission_deadline_slot: v.admission_deadline_slot,
                    status: state::status::OPEN,
                    epoch: 0,
                    event_seq: 1,
                    lifecycle_seq: 0,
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
                    s_winner: 0,
                    winning_outcome: 0,
                    void_reason: 0,
                    resolution_ref: [0; 32],
                    terminal: None,
                    accruals: BTreeMap::new(),
                    availability: Availability::Available,
                },
            );
            let mut stored_prices_q64 = [None; 8];
            stored_prices_q64[..usize::from(v.k)].fill(Some(state::P0_Q64));
            p.analytics.retain(AnalyticsEvent {
                id: event_id,
                market: key,
                kind: AnalyticsEventKind::MarketCreated,
                block_time,
                authority: None,
                outcome: None,
                gross_micro: None,
                shares_q64: None,
                stored_prices_q64,
            });
            continue;
        }
        let mut public_event = match &e.decoded.event {
            ProgramEvent::Bought(v) => Some(AnalyticsEvent {
                id: event_id,
                market: key,
                kind: AnalyticsEventKind::Bought,
                block_time,
                authority: Some(v.authority.to_bytes()),
                outcome: Some(v.outcome),
                gross_micro: Some(v.gross),
                shares_q64: Some(v.shares),
                stored_prices_q64: [None; 8],
            }),
            ProgramEvent::Settled(v) => Some(AnalyticsEvent {
                id: event_id,
                market: key,
                kind: AnalyticsEventKind::Settled,
                block_time,
                authority: Some(v.authority.to_bytes()),
                outcome: None,
                gross_micro: None,
                shares_q64: None,
                stored_prices_q64: [None; 8],
            }),
            event => {
                let kind = match event {
                    ProgramEvent::Paused(_) => Some(AnalyticsEventKind::Paused),
                    ProgramEvent::Resumed(_) => Some(AnalyticsEventKind::Resumed),
                    ProgramEvent::AdmissionExtended(_) => {
                        Some(AnalyticsEventKind::AdmissionExtended)
                    }
                    ProgramEvent::Resolved(_) => Some(AnalyticsEventKind::Resolved),
                    ProgramEvent::Voided(_) => Some(AnalyticsEventKind::Voided),
                    _ => None,
                };
                kind.map(|kind| AnalyticsEvent {
                    id: event_id,
                    market: key,
                    kind,
                    block_time,
                    authority: None,
                    outcome: None,
                    gross_micro: None,
                    shares_q64: None,
                    stored_prices_q64: [None; 8],
                })
            }
        };
        let m = p
            .markets
            .get_mut(&key)
            .ok_or(AccountingError::Inconsistent("missing market"))?;
        require(m.event_seq.checked_add(1) == Some(n), "causal sequence")?;
        m.event_seq = n;
        match e.decoded.event {
            ProgramEvent::Paused(_) => {
                require(m.status == state::status::OPEN, "pause lifecycle")?;
                if let Some(b) = late_bonus.get_mut(&key) {
                    // note_pause: a segment whose bookkeeping fails is skipped.
                    if let Ok(open_secs) =
                        bonus::open_secs_at(b.open_secs, b.last_resume_ts, unix_ts)
                    {
                        b.open_secs = open_secs;
                    }
                }
                m.status = state::status::PAUSED;
                m.lifecycle_seq = m
                    .lifecycle_seq
                    .checked_add(1)
                    .ok_or(AccountingError::Overflow)?;
            }
            ProgramEvent::Resumed(v) => {
                require(
                    m.status == state::status::PAUSED
                        && m.epoch.checked_add(1) == Some(v.new_epoch),
                    "resume lifecycle",
                )?;
                m.status = state::status::OPEN;
                m.epoch = v.new_epoch;
                if let Some(b) = late_bonus.get_mut(&key) {
                    b.last_resume_ts = unix_ts;
                }
                m.lifecycle_seq = m
                    .lifecycle_seq
                    .checked_add(1)
                    .ok_or(AccountingError::Overflow)?;
            }
            ProgramEvent::AdmissionExtended(v) => {
                require(
                    m.status <= state::status::PAUSED
                        && v.slot > slot
                        && v.slot >= m.admission_deadline_slot
                        && (m.status != state::status::OPEN
                            || m.admission_deadline_slot == 0
                            || slot <= m.admission_deadline_slot),
                    "admission lifecycle",
                )?;
                m.admission_deadline_slot = v.slot;
            }
            ProgramEvent::Bought(v) => {
                require(
                    m.status == state::status::OPEN
                        && v.epoch == m.epoch
                        && v.outcome < m.k
                        && (m.admission_deadline_slot == 0 || slot <= m.admission_deadline_slot),
                    "buy lifecycle",
                )?;
                let (fee, net) = curve_math::fee_ceil(v.gross);
                let part = if v.referrer.is_some() {
                    curve_math::referral_part(v.gross)
                } else {
                    0
                };
                require(
                    v.fee == fee
                        && v.net == net
                        && net > 0
                        && v.cashback == part
                        && v.referral_amount == part
                        && v.referrer != Some(v.authority),
                    "buy allocation",
                )?;
                let o = &mut m.outcomes[usize::from(v.outcome)];
                let quote = curve_math::quote(curve_math::QuoteInput {
                    total_micro: u64::try_from(m.reserve_r)
                        .map_err(|_| AccountingError::Overflow)?,
                    own_micro: u64::try_from(o.r).map_err(|_| AccountingError::Overflow)?,
                    supply_q64: o.s,
                    price_q64: o.p,
                    net_micro: net,
                    alpha_q64: state::ALPHA_Q64,
                })
                .map_err(|_| AccountingError::Inconsistent("buy quote"))?;
                m.reserve_r = add(m.reserve_r, net.into())?;
                o.r = add(o.r, net.into())?;
                o.s = add(o.s, v.shares)?;
                o.p = v.post_p;
                require(
                    v.shares == quote.quantity_q64
                        && v.post_p == quote.price_q64
                        && m.reserve_r == v.post_r.into()
                        && o.s == v.post_s,
                    "buy post state",
                )?;
                m.fee_locked = add(m.fee_locked, fee.into())?;
                m.total_gross = add(m.total_gross, v.gross.into())?;
                m.cashback_accrued = add(m.cashback_accrued, part.into())?;
                m.referral_accrued = add(m.referral_accrued, part.into())?;
                m.buy_count = m
                    .buy_count
                    .checked_add(1)
                    .ok_or(AccountingError::Overflow)?;
                let pos = p
                    .positions
                    .entry((key, v.authority.to_bytes()))
                    .or_default();
                require(!pos.delivered, "buy after settle")?;
                pos.shares[usize::from(v.outcome)] =
                    add(pos.shares[usize::from(v.outcome)], v.shares)?;
                pos.gross = add(pos.gross, v.gross.into())?;
                pos.gross_by_outcome[usize::from(v.outcome)] =
                    add(pos.gross_by_outcome[usize::from(v.outcome)], v.gross.into())?;
                if let Some(event) = &mut public_event {
                    event.stored_prices_q64[usize::from(v.outcome)] = Some(v.post_p);
                }
                pos.cashback_accrued = add(pos.cashback_accrued, part.into())?;
                pos.buy_count = pos
                    .buy_count
                    .checked_add(1)
                    .ok_or(AccountingError::Overflow)?;
                if let Some(r) = v.referrer {
                    let a = m.accruals.entry(r.to_bytes()).or_default();
                    require(!a.swept, "buy swept accrual")?;
                    a.amount = add(a.amount, part.into())?;
                }
                if let Some(b) = late_bonus.get_mut(&key) {
                    let record = BuyRecord {
                        outcome: v.outcome,
                        since: bonus::open_secs_at(b.open_secs, b.last_resume_ts, unix_ts)
                            .map_err(|_| AccountingError::Inconsistent("bonus buy clock"))?,
                        shares: v.shares,
                        gross: v.gross,
                    };
                    b.records.push(record);
                    b.authorities.push(v.authority.to_bytes());
                    bonus_records
                        .entry((key, v.authority.to_bytes()))
                        .or_default()
                        .push(record);
                }
            }
            ProgramEvent::Resolved(v) => {
                require(
                    m.status == state::status::PAUSED
                        && v.outcome < m.k
                        && v.s_winner > 0
                        && v.s_winner == m.outcomes[usize::from(v.outcome)].s
                        && u128::from(v.r_final) == m.reserve_r,
                    "resolution state",
                )?;
                m.status = state::status::RESOLVED;
                if let Some(b) = late_bonus.get_mut(&key) {
                    b.resolved_ts = Some(unix_ts);
                }
                m.r_final = v.r_final;
                m.s_winner = v.s_winner;
                m.winning_outcome = v.outcome;
                m.resolution_ref = v.resolution_ref;
                m.terminal = Some(terminal);
                m.lifecycle_seq = m
                    .lifecycle_seq
                    .checked_add(1)
                    .ok_or(AccountingError::Overflow)?;
            }
            ProgramEvent::Voided(v) => {
                require(
                    m.status == state::status::PAUSED && (1..=4).contains(&v.reason),
                    "void lifecycle",
                )?;
                m.status = state::status::VOID;
                m.void_reason = v.reason;
                m.resolution_ref = v.resolution_ref;
                m.terminal = Some(terminal);
                m.lifecycle_seq = m
                    .lifecycle_seq
                    .checked_add(1)
                    .ok_or(AccountingError::Overflow)?;
            }
            ProgramEvent::TreasuryWithdrawn(v) => {
                require(m.status == state::status::RESOLVED, "treasury lifecycle")?;
                let available = sub(
                    sub(sub(m.fee_locked, m.cashback_accrued)?, m.referral_accrued)?,
                    m.treasury_withdrawn,
                )?;
                require(u128::from(v.amount) <= available, "treasury amount")?;
                m.treasury_withdrawn = add(m.treasury_withdrawn, v.amount.into())?;
            }
            ProgramEvent::ReferralSwept(v) => {
                require(m.status == state::status::RESOLVED, "sweep lifecycle")?;
                // The program permits sweeping an eventless opened zero accrual.
                // A positive sweep still needs its prior event-derived amount.
                let a = m.accruals.entry(v.referrer.to_bytes()).or_default();
                require(!a.swept && a.amount == v.amount.into(), "sweep amount")?;
                a.swept = true;
                m.referral_swept = add(m.referral_swept, v.amount.into())?;
                let l = p.referrers.entry(v.referrer.to_bytes()).or_default();
                l.subject = ledger(v.referrer.to_bytes());
                l.swept = add(l.swept, v.amount.into())?;
                l.claimable = add(l.claimable, v.amount.into())?;
            }
            ProgramEvent::Settled(v) => {
                let pos = p
                    .positions
                    .entry((key, v.authority.to_bytes()))
                    .or_default();
                require(!pos.delivered, "double settlement")?;
                match v.kind {
                    SettlementKind::Refund => {
                        require(
                            m.status == state::status::VOID
                                && v.winnings == 0
                                && v.cashback == 0
                                && u128::from(v.refund) == pos.gross,
                            "refund amount",
                        )?;
                        m.paid_refunds = add(m.paid_refunds, v.refund.into())?;
                        pos.paid = v.refund.into();
                    }
                    SettlementKind::Win | SettlementKind::CashbackOnly => {
                        require(
                            m.status == state::status::RESOLVED && v.refund == 0,
                            "settle lifecycle",
                        )?;
                        let win = match late_bonus.get(&key) {
                            Some(b) => bonus_settled_winnings(
                                m,
                                b,
                                bonus_records
                                    .get(&(key, v.authority.to_bytes()))
                                    .map_or(&[][..], Vec::as_slice),
                                pos,
                                v.winnings,
                                unix_ts,
                            )?,
                            None => curve_math::claim_floor(
                                m.r_final,
                                pos.shares[usize::from(m.winning_outcome)],
                                m.s_winner,
                            )
                            .map_err(|_| AccountingError::Inconsistent("claim"))?,
                        };
                        require(
                            matches!(v.kind, SettlementKind::Win) == (win > 0),
                            "settle kind",
                        )?;
                        require(
                            v.winnings == win && u128::from(v.cashback) == pos.cashback_accrued,
                            "claim amount",
                        )?;
                        pos.paid = add(win.into(), v.cashback.into())?;
                        require(pos.paid <= u64::MAX.into(), "claim transfer overflow")?;
                        m.paid_winnings = add(m.paid_winnings, win.into())?;
                        m.paid_cashback = add(m.paid_cashback, v.cashback.into())?;
                    }
                }
                pos.delivered = true;
            }
            ProgramEvent::LateBonusEnabled(v) => {
                // As the program: only a paused market without buys.
                require(
                    m.status == state::status::PAUSED
                        && m.buy_count == 0
                        && v.rule == bonus::RULE_LATE_BONUS
                        && !late_bonus.contains_key(&key),
                    "bonus enable lifecycle",
                )?;
                late_bonus.insert(
                    key,
                    LateBonusReplay {
                        last_resume_ts: unix_ts,
                        ..LateBonusReplay::default()
                    },
                );
            }
            ProgramEvent::BonusBatchApplied(v) => {
                let b = late_bonus
                    .get_mut(&key)
                    .ok_or(AccountingError::Inconsistent("bonus batch rule"))?;
                require(
                    m.status == state::status::RESOLVED
                        && b.scalars.is_none()
                        && v.lam <= bonus::CAP_Q
                        && v.count <= m.buy_count
                        && v.finalized == (v.count == m.buy_count),
                    "bonus batch lifecycle",
                )?;
                if v.finalized {
                    // Recompute the pass over the replayed records: the
                    // program accepted this level, so it must finish here too.
                    let mut progress = PassProgress::new(v.lam);
                    progress
                        .feed(&b.records, &bonus_frozen(m, b), m.buy_count)
                        .map_err(|_| AccountingError::Inconsistent("bonus pass"))?;
                    let scalars = progress
                        .finish(&chain_of(&b.records), m.buy_count)
                        .map_err(|_| AccountingError::Inconsistent("bonus pass"))?;
                    require(scalars.tau == v.tau && scalars.k == v.k, "bonus scalars")?;
                    b.scalars = Some(scalars);
                } else {
                    require(v.tau == 0 && v.k == 0, "bonus batch scalars")?;
                }
            }
            ProgramEvent::BonusFallback(_) => {
                let b = late_bonus
                    .get_mut(&key)
                    .ok_or(AccountingError::Inconsistent("bonus fallback rule"))?;
                require(
                    m.status == state::status::RESOLVED
                        && b.scalars.is_none()
                        && unix_ts >= bonus_deadline(b, bonus::FALLBACK_SECS)?,
                    "bonus fallback lifecycle",
                )?;
                b.scalars = Some(Scalars::default());
            }
            ProgramEvent::ClaimCursorFed(v) => {
                let b = late_bonus
                    .get(&key)
                    .ok_or(AccountingError::Inconsistent("claim cursor rule"))?;
                // A position opened without buys emits no event: it is the
                // zero state, so only an empty feed can come from it.
                let pos = p.positions.get(&(key, v.authority.to_bytes()));
                require(
                    m.status == state::status::RESOLVED
                        && b.scalars.is_some()
                        && pos.map_or(v.count == 0, |pos| {
                            !pos.delivered && u64::from(v.count) <= pos.buy_count
                        }),
                    "claim cursor lifecycle",
                )?;
            }
            // Closing a pass or a cursor returns rent lamports only.
            ProgramEvent::BonusPassClosed(_) | ProgramEvent::ClaimCursorClosed(_) => {
                require(
                    m.status == state::status::RESOLVED && late_bonus.contains_key(&key),
                    "bonus close lifecycle",
                )?;
            }
            _ => return Err(AccountingError::Inconsistent("market event kind")),
        }
        if let Some(event) = public_event {
            p.analytics.retain(event);
        }
    }
    for (key, m) in &mut p.markets {
        let mut reasons = global.clone();
        if let Some(r) = p.missing_prefix.get(&stream(*key, true)) {
            reasons.extend(r.clone());
        }
        if m.terminal.as_ref().is_some_and(|t| t.block_time.is_none()) {
            reasons.push(UnavailableReason::MissingTerminalTime);
        }
        if m.status == state::status::RESOLVED
            && late_bonus.get(key).is_some_and(|b| b.scalars.is_none())
        {
            reasons.push(UnavailableReason::BonusPending);
        }
        if !reasons.is_empty() {
            m.availability = Availability::Unavailable(reasons);
        }
        if m.status == state::status::RESOLVED {
            for (r, a) in &m.accruals {
                let l = p.referrers.entry(*r).or_default();
                l.subject = ledger(*r);
                l.accrued = add(l.accrued, a.amount)?;
                if !a.swept {
                    l.unswept = add(l.unswept, a.amount)?;
                }
            }
        }
    }
    for ((market, authority), pos) in &mut p.positions {
        let m = &p.markets[market];
        if m.status == state::status::RESOLVED {
            let status_quo = curve_math::claim_floor(
                m.r_final,
                pos.shares[usize::from(m.winning_outcome)],
                m.s_winner,
            )
            .map_err(|_| AccountingError::Inconsistent("entitlement"))?;
            pos.winnings = match late_bonus.get(market) {
                None => status_quo.into(),
                // A settled rule-1 position keeps what it was paid (the
                // records or the valve claim); Settled checked its cashback.
                Some(_) if pos.delivered => sub(pos.paid, pos.cashback_accrued)?,
                Some(b) => match &b.scalars {
                    Some(scalars) => bonus_records_claim(
                        m,
                        b,
                        scalars,
                        bonus_records
                            .get(&(*market, *authority))
                            .map_or(&[][..], Vec::as_slice),
                        pos,
                    )?
                    .into(),
                    // Not fixed yet: the market is BonusPending, so no profit
                    // is stated; the status-quo claim is only a placeholder.
                    None => status_quo.into(),
                },
            };
            pos.entitlement = add(pos.winnings, pos.cashback_accrued)?;
            pos.claimable = if pos.delivered { 0 } else { pos.entitlement };
            if m.availability.is_available() {
                pos.profit = Some(SignedAmount::difference(pos.entitlement, pos.gross));
                pos.roi = ExactRoi::new(pos.profit.unwrap(), pos.gross);
            }
        } else if m.status == state::status::VOID {
            pos.refund = pos.gross;
            pos.entitlement = pos.gross;
            pos.claimable = if pos.delivered { 0 } else { pos.gross };
            if m.availability.is_available() {
                pos.profit = Some(SignedAmount::ZERO);
            }
        }
    }
    if !global.is_empty() {
        p.availability = Availability::Unavailable(global);
    } else if !p.missing_prefix.is_empty() {
        p.availability = Availability::Unavailable(vec![UnavailableReason::Coverage]);
    } else if p.markets.values().any(|m| {
        matches!(&m.availability, Availability::Unavailable(reasons)
            if reasons.contains(&UnavailableReason::MissingTerminalTime))
    }) {
        // A pending rule-1 bonus stays on its own market and never reaches
        // the projection-wide availability.
        p.availability = Availability::Unavailable(vec![UnavailableReason::MissingTerminalTime]);
    }
    Ok((p, late_bonus))
}
/// Canonical sign byte followed by the Store owner's exact unsigned BE16 blob.
pub fn encode_signed(value: SignedAmount) -> Result<[u8; 17]> {
    SignedAmount::new(value.negative, value.magnitude)?;
    let mut bytes = [0; 17];
    bytes[0] = u8::from(value.negative);
    bytes[1..].copy_from_slice(&encode_be16(value.magnitude));
    Ok(bytes)
}
pub fn decode_signed(bytes: &[u8]) -> Result<SignedAmount> {
    require(bytes.len() == 17, "signed width")?;
    require(bytes[0] <= 1, "signed flag")?;
    let magnitude = decode_be16(&bytes[1..]).map_err(|_| AccountingError::InvalidWidth)?;
    SignedAmount::new(bytes[0] == 1, magnitude)
}
/// Terminal selection never truncates the selected Position's lifetime basis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountingPeriod {
    AllTime,
    SevenDays { as_of_unix: i64 },
    Match { source_id: u8, fixture_id: u64 },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalletAggregate {
    pub availability: Availability,
    pub profit: Option<SignedAmount>,
    pub gross: u128,
    pub roi: Option<ExactRoi>,
    pub resolved_count: u64,
    pub void_refunded_volume: u128,
}
impl AccountingProjection {
    /// The copy the money conservation proof runs on. Absent UTC only blocks
    /// period selection and a pending rule-1 bonus only leaves claims open;
    /// neither changes the money the proof checks, which follows the events.
    pub fn conservation_model(&self) -> Self {
        let mut model = self.clone();
        let normalize = |availability: &mut Availability| {
            if let Availability::Unavailable(reasons) = availability {
                reasons.retain(|r| {
                    *r != UnavailableReason::MissingTerminalTime
                        && *r != UnavailableReason::BonusPending
                });
                if reasons.is_empty() {
                    *availability = Availability::Available;
                }
            }
        };
        normalize(&mut model.availability);
        for market in model.markets.values_mut() {
            normalize(&mut market.availability);
        }
        model
    }
    /// A complete MODEL replay up to rule-1 passes that have not finished: their
    /// placeholder entitlement never enters the conservation proof, and a gate
    /// that waited for them would stop the keeper that runs the crank.
    pub fn replay_complete(&self) -> bool {
        self.availability.is_available()
            && self.missing_prefix.is_empty()
            && self
                .markets
                .values()
                .all(|market| match &market.availability {
                    Availability::Available => true,
                    Availability::Unavailable(reasons) => reasons
                        .iter()
                        .all(|reason| *reason == UnavailableReason::BonusPending),
                })
    }
    /// The one money gate of external bootstrap and native reconstruction: a
    /// complete replay, vault identity bound to the census, and conservation
    /// proven on `conservation_model`.
    pub fn prove_replay(
        &self,
        census: &super::census::CensusSnapshot,
        vault_bytes: &[u8],
    ) -> std::result::Result<super::reconcile::ConservationProof, ReplayGateError> {
        use super::reconcile;
        if !self.replay_complete() {
            return Err(ReplayGateError::Incomplete);
        }
        let (keys, vaults) = reconcile::decode_vault_snapshot(vault_bytes)
            .map_err(|_| ReplayGateError::VaultSource)?;
        if keys != reconcile::vault_keys(census).map_err(|_| ReplayGateError::VaultKeys)? {
            return Err(ReplayGateError::VaultIdentity);
        }
        reconcile::prove_conservation(&self.conservation_model(), census, &vaults)
            .map_err(|_| ReplayGateError::Conservation)
    }
    pub fn aggregate_wallet(
        &self,
        wallet: Key,
        period: AccountingPeriod,
    ) -> Result<WalletAggregate> {
        let mut reasons = match &self.availability {
            Availability::Available => Vec::new(),
            Availability::Unavailable(r) => r
                .iter()
                .filter(|r| **r != UnavailableReason::MissingTerminalTime)
                .cloned()
                .collect(),
        };
        let mut gross = 0;
        let mut profit = SignedAmount::ZERO;
        let mut resolved_count = 0u64;
        let mut void_refunded_volume = 0;
        let lower = match period {
            AccountingPeriod::SevenDays { as_of_unix } => Some(
                as_of_unix
                    .checked_sub(7 * 24 * 60 * 60)
                    .ok_or(AccountingError::Overflow)?,
            ),
            _ => None,
        };
        for ((market, authority), pos) in &self.positions {
            if *authority != wallet {
                continue;
            }
            let m = self
                .markets
                .get(market)
                .ok_or(AccountingError::Inconsistent("position market"))?;
            if m.status != state::status::RESOLVED && m.status != state::status::VOID {
                continue;
            }
            if let AccountingPeriod::Match {
                source_id,
                fixture_id,
            } = period
            {
                if (m.source_id, m.fixture_id) != (source_id, fixture_id) {
                    continue;
                }
            }
            let market_reasons = match &m.availability {
                Availability::Available => &[][..],
                Availability::Unavailable(r) => r.as_slice(),
            };
            reasons.extend(
                market_reasons
                    .iter()
                    .filter(|r| {
                        **r != UnavailableReason::MissingTerminalTime
                            && **r != UnavailableReason::BonusPending
                    })
                    .cloned(),
            );
            if let AccountingPeriod::SevenDays { as_of_unix } = period {
                let Some(time) = m.terminal.as_ref().and_then(|t| t.block_time) else {
                    reasons.push(UnavailableReason::MissingTerminalTime);
                    continue;
                };
                if time < lower.unwrap() || time > as_of_unix {
                    continue;
                }
            }
            // A pending bonus leaves only this market's claims open, so it
            // counts only when the period selects the market.
            if market_reasons.contains(&UnavailableReason::BonusPending) {
                reasons.push(UnavailableReason::BonusPending);
            }
            if m.status == state::status::VOID {
                void_refunded_volume = add(void_refunded_volume, pos.gross)?;
            } else {
                gross = add(gross, pos.gross)?;
                // UTC availability does not change the economic entitlement.
                profit =
                    profit.checked_add(SignedAmount::difference(pos.entitlement, pos.gross))?;
                resolved_count = resolved_count
                    .checked_add(1)
                    .ok_or(AccountingError::Overflow)?;
            }
        }
        let available = reasons.is_empty();
        Ok(WalletAggregate {
            availability: if available {
                Availability::Available
            } else {
                Availability::Unavailable(reasons)
            },
            profit: available.then_some(profit),
            gross,
            roi: if available {
                ExactRoi::new(profit, gross)
            } else {
                None
            },
            resolved_count,
            void_refunded_volume,
        })
    }
}
