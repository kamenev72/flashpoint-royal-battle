//! Pure account conservation, over an already admitted complete replay prefix.
//! Surplus is explicitly non-economic and never changes trader entitlements.
use super::{
    accounting::AccountingProjection,
    census::{validate_census, CensusSnapshot},
    SemanticEventKey,
};
use crate::{
    reconcile::decode,
    rpc::{AccountSnapshot, ProgramAccountSnapshot},
};
use anchor_lang::{prelude::Pubkey, AccountDeserialize, Discriminator};
use anchor_spl::token::{self, TokenAccount};
use market_client::state::{self, Config, Market, Position, ReferralAccrual, ReferrerLedger};
use std::collections::{BTreeMap, BTreeSet};
type Key = [u8; 32];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConservationError {
    Unavailable,
    Context,
    Census,
    Cap,
    Account,
    Mismatch,
    Counters,
    Overflow,
}
impl std::fmt::Display for ConservationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "conservation refused: {self:?}")
    }
}
impl std::error::Error for ConservationError {}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConservationProof {
    pub as_of: u64,
    /// Non-economic unsolicited token surplus, including global referral vault.
    pub donation_surplus: BTreeMap<Key, u128>,
}
type Result<T> = std::result::Result<T, ConservationError>;
fn add(a: u128, b: u128) -> Result<u128> {
    a.checked_add(b).ok_or(ConservationError::Overflow)
}
fn sub(a: u128, b: u128) -> Result<u128> {
    a.checked_sub(b).ok_or(ConservationError::Counters)
}
fn require(b: bool) -> Result<()> {
    if b {
        Ok(())
    } else {
        Err(ConservationError::Mismatch)
    }
}
fn strict(c: &CensusSnapshot) -> Result<()> {
    let checked = validate_census(
        &ProgramAccountSnapshot {
            context_slot: c.context_slot,
            accounts: c.accounts.clone(),
        },
        &c.usdc_mint,
        c.context_slot,
        10000,
    )
    .map_err(|_| ConservationError::Census)?;
    require(checked.targets == c.targets)?;
    Ok(())
}
fn pda(seeds: &[&[u8]]) -> Key {
    Pubkey::find_program_address(seeds, &market_client::ID)
        .0
        .to_bytes()
}
pub fn vault_keys(census: &CensusSnapshot) -> Result<Vec<Key>> {
    strict(census)?;
    let mut keys = vec![pda(&[state::seeds::REFERRAL_VAULT])];
    for a in &census.accounts {
        if a.account.data.starts_with(Market::DISCRIMINATOR) {
            keys.push(pda(&[state::seeds::VAULT, &a.pubkey]));
        }
    }
    keys.sort();
    if keys.len() > 100 {
        return Err(ConservationError::Cap);
    }
    Ok(keys)
}
pub fn prove_conservation(
    projection: &AccountingProjection,
    census: &CensusSnapshot,
    vaults: &AccountSnapshot,
) -> Result<ConservationProof> {
    if !projection.availability.is_available()
        || !projection.missing_prefix.is_empty()
        || projection
            .markets
            .values()
            .any(|m| !m.availability.is_available())
    {
        return Err(ConservationError::Unavailable);
    }
    if projection.as_of != census.context_slot || projection.as_of != vaults.context_slot {
        return Err(ConservationError::Context);
    }
    let keys = vault_keys(census)?;
    if vaults.accounts.len() != keys.len() {
        return Err(ConservationError::Unavailable);
    }
    let mut expected_targets: Vec<_> = projection
        .markets
        .iter()
        .map(|(k, m)| SemanticEventKey::Market {
            market: *k,
            event_seq: m.event_seq,
        })
        .chain(
            projection
                .subjects
                .iter()
                .map(|(k, s)| SemanticEventKey::Subject {
                    subject: *k,
                    subject_seq: *s,
                }),
        )
        .collect();
    expected_targets.sort();
    if expected_targets != census.targets {
        return Err(ConservationError::Unavailable);
    }
    let mut seen_positions = BTreeSet::new();
    let mut seen_accruals = BTreeSet::new();
    let mut seen_ledgers = BTreeSet::new();
    let mut position_sums: BTreeMap<Key, ([u128; 8], u128, u128, u128)> = BTreeMap::new();
    let mut swept_by_referrer = BTreeMap::new();
    let mut expected_balances = BTreeMap::new();
    let mut ledger_balance = 0;
    for row in &census.accounts {
        let data = &row.account.data;
        if data.starts_with(Config::DISCRIMINATOR) {
            let c: Config = decode(&row.account).map_err(|_| ConservationError::Account)?;
            require(projection.subjects.get(&row.pubkey) == Some(&c.seq))?;
        } else if data.starts_with(Market::DISCRIMINATOR) {
            let m: Market = decode(&row.account).map_err(|_| ConservationError::Account)?;
            let p = projection
                .markets
                .get(&row.pubkey)
                .ok_or(ConservationError::Unavailable)?;
            require(
                m.market_id == p.market_id
                    && m.source_id == p.source_id
                    && m.fixture_id == p.fixture_id
                    && m.k == p.k
                    && m.template_id == p.template_id
                    && m.template_version == p.template_version
                    && m.question_key == p.question_key
                    && m.birth_ref == p.birth_ref
                    && m.terms_hash == p.terms_hash
                    && m.admission_deadline_slot == p.admission_deadline_slot
                    && m.status == p.status
                    && m.epoch == p.epoch
                    && m.lifecycle_seq == p.lifecycle_seq
                    && m.event_seq == p.event_seq
                    && m.r_final == p.r_final
                    && m.s_winner == p.s_winner
                    && m.winning_outcome == p.winning_outcome
                    && m.void_reason == p.void_reason
                    && m.resolution_ref == p.resolution_ref
                    && m.buy_count == p.buy_count,
            )?;
            for (a, b) in m.outcomes.iter().zip(p.outcomes.iter()) {
                require(u128::from(a.r) == b.r && a.s == b.s && a.p == b.p)?;
            }
            for (a, b) in [
                (m.reserve_r, p.reserve_r),
                (m.fee_locked, p.fee_locked),
                (m.total_gross, p.total_gross),
                (m.cashback_accrued, p.cashback_accrued),
                (m.referral_accrued, p.referral_accrued),
                (m.referral_swept, p.referral_swept),
                (m.treasury_withdrawn, p.treasury_withdrawn),
                (m.paid_winnings, p.paid_winnings),
                (m.paid_cashback, p.paid_cashback),
                (m.paid_refunds, p.paid_refunds),
            ] {
                require(u128::from(a) == b)?;
            }
            let reserve = m
                .outcomes
                .iter()
                .try_fold(0, |s, o| add(s, u128::from(o.r)))?;
            require(reserve == p.reserve_r && add(p.reserve_r, p.fee_locked)? == p.total_gross)?;
            sub(p.referral_accrued, p.referral_swept)?;
            sub(p.cashback_accrued, p.paid_cashback)?;
            sub(u128::from(p.r_final), p.paid_winnings)?;
            sub(p.total_gross, p.paid_refunds)?;
            sub(
                p.fee_locked,
                add(
                    add(p.cashback_accrued, p.referral_accrued)?,
                    p.treasury_withdrawn,
                )?,
            )?;
            let expected = match m.status {
                state::status::OPEN | state::status::PAUSED => p.total_gross,
                state::status::RESOLVED => add(
                    sub(u128::from(m.r_final), p.paid_winnings)?,
                    sub(
                        sub(sub(p.fee_locked, p.paid_cashback)?, p.referral_swept)?,
                        p.treasury_withdrawn,
                    )?,
                )?,
                state::status::VOID => sub(p.total_gross, p.paid_refunds)?,
                _ => return Err(ConservationError::Counters),
            };
            expected_balances.insert(
                pda(&[state::seeds::VAULT, &row.pubkey]),
                (row.pubkey, expected),
            );
        } else if data.starts_with(Position::DISCRIMINATOR) {
            let a: Position = decode(&row.account).map_err(|_| ConservationError::Account)?;
            let k = (a.market.to_bytes(), a.authority.to_bytes());
            let Some(p) = projection.positions.get(&k) else {
                // Opening a position emits no monetary event. Only its exact
                // unexecuted zero state may be absent from the replay activity.
                if a.shares == [0; 8]
                    && a.gross_paid == 0
                    && a.cashback_accrued == 0
                    && a.buy_count == 0
                    && !a.settled
                {
                    continue;
                }
                return Err(ConservationError::Unavailable);
            };
            require(
                a.shares == p.shares
                    && u128::from(a.gross_paid) == p.gross
                    && u128::from(a.cashback_accrued) == p.cashback_accrued
                    && u64::from(a.buy_count) == p.buy_count
                    && a.settled == p.delivered,
            )?;
            seen_positions.insert(k);
            let s = position_sums.entry(k.0).or_default();
            for (sum, value) in s.0.iter_mut().zip(a.shares) {
                *sum = add(*sum, value)?;
            }
            s.1 = add(s.1, p.gross)?;
            s.2 = add(s.2, p.cashback_accrued)?;
            s.3 = add(s.3, u128::from(a.buy_count))?;
        } else if data.starts_with(ReferralAccrual::DISCRIMINATOR) {
            let a: ReferralAccrual =
                decode(&row.account).map_err(|_| ConservationError::Account)?;
            let mk = a.market.to_bytes();
            let rk = a.referrer.to_bytes();
            let market = projection
                .markets
                .get(&mk)
                .ok_or(ConservationError::Unavailable)?;
            let Some(p) = market.accruals.get(&rk) else {
                // An opened accrual has no event until a buy or sweep touches it.
                if a.amount == 0 && !a.swept {
                    continue;
                }
                return Err(ConservationError::Unavailable);
            };
            require(p.amount == u128::from(a.amount) && p.swept == a.swept)?;
            seen_accruals.insert((mk, rk));
            if a.swept {
                let s = swept_by_referrer.entry(rk).or_insert(0);
                *s = add(*s, p.amount)?;
            }
        } else if data.starts_with(ReferrerLedger::DISCRIMINATOR) {
            let a: ReferrerLedger = decode(&row.account).map_err(|_| ConservationError::Account)?;
            let k = a.referrer.to_bytes();
            let p = projection
                .referrers
                .get(&k)
                .ok_or(ConservationError::Unavailable)?;
            require(
                p.subject == row.pubkey
                    && p.subject_seq == a.seq
                    && p.claimable == u128::from(a.balance)
                    && p.claimed_total == u128::from(a.claimed_total)
                    && p.paid == p.claimed_total,
            )?;
            seen_ledgers.insert(k);
            ledger_balance = add(ledger_balance, u128::from(a.balance))?;
        }
    }
    if seen_positions != projection.positions.keys().copied().collect() {
        return Err(ConservationError::Unavailable);
    }
    let expected_accruals: BTreeSet<_> = projection
        .markets
        .iter()
        .flat_map(|(k, m)| m.accruals.keys().map(move |r| (*k, *r)))
        .collect();
    if seen_accruals != expected_accruals {
        return Err(ConservationError::Unavailable);
    }
    for (key, m) in &projection.markets {
        let s = position_sums.get(key).copied().unwrap_or_default();
        require(
            s.1 == m.total_gross && s.2 == m.cashback_accrued && s.3 == u128::from(m.buy_count),
        )?;
        for (a, b) in s.0.iter().zip(m.outcomes) {
            require(*a == b.s)?;
        }
        let mut accrued = 0;
        let mut swept = 0;
        for a in m.accruals.values() {
            accrued = add(accrued, a.amount)?;
            if a.swept {
                swept = add(swept, a.amount)?;
            }
        }
        require(accrued == m.referral_accrued && swept == m.referral_swept)?;
    }
    for (k, p) in &projection.referrers {
        let swept = swept_by_referrer.get(k).copied().unwrap_or(0);
        require(p.swept == swept && add(p.claimable, p.claimed_total)? == swept)?;
        if !seen_ledgers.contains(k)
            && (p.swept != 0 || p.claimable != 0 || p.subject_seq != 0 || p.claimed_total != 0)
        {
            return Err(ConservationError::Unavailable);
        }
    }
    if swept_by_referrer.keys().any(|k| !seen_ledgers.contains(k)) {
        return Err(ConservationError::Unavailable);
    }
    expected_balances.insert(
        pda(&[state::seeds::REFERRAL_VAULT]),
        (pda(&[state::seeds::CONFIG]), ledger_balance),
    );
    let mut surplus = BTreeMap::new();
    for (key, row) in keys.iter().zip(&vaults.accounts) {
        let row = row.as_ref().ok_or(ConservationError::Unavailable)?;
        if row.owner != token::ID.to_bytes()
            || row.executable
            || row.data.len() != TokenAccount::LEN
            || row.space != Some(TokenAccount::LEN as u64)
        {
            return Err(ConservationError::Account);
        }
        let t = TokenAccount::try_deserialize(&mut row.data.as_slice())
            .map_err(|_| ConservationError::Account)?;
        let (authority, balance) = expected_balances
            .get(key)
            .ok_or(ConservationError::Mismatch)?;
        if t.mint.to_bytes() != census.usdc_mint
            || t.owner.to_bytes() != *authority
            || t.state != token::spl_token::state::AccountState::Initialized
        {
            return Err(ConservationError::Account);
        }
        surplus.insert(*key, sub(u128::from(t.amount), *balance)?);
    }
    Ok(ConservationProof {
        as_of: projection.as_of,
        donation_surplus: surplus,
    })
}

const MAX_SOURCE_BYTES: usize = 16 * 1024 * 1024;
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEnvelope {
    body: Vec<u8>,
    sha256: [u8; 32],
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBody {
    version: u8,
    keys: Vec<Key>,
    context_slot: String,
    accounts: Vec<Option<RawAccount>>,
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAccount {
    owner: Key,
    data: Vec<u8>,
    executable: bool,
    lamports: String,
    rent_epoch: String,
    space: Option<String>,
}
fn decimal(s: &str) -> Result<u64> {
    let n = s.parse::<u64>().map_err(|_| ConservationError::Account)?;
    if n.to_string() != s {
        return Err(ConservationError::Account);
    }
    Ok(n)
}
fn raw_keys(keys: &[Key], count: usize) -> Result<()> {
    if keys.len() > 100 {
        return Err(ConservationError::Cap);
    }
    if keys.is_empty()
        || keys.len() != count
        || keys.iter().copied().collect::<BTreeSet<_>>().len() != keys.len()
    {
        return Err(ConservationError::Account);
    }
    Ok(())
}
/// One bounded canonical public RPC source format; monetary fields are absent.
pub fn encode_vault_snapshot(keys: &[Key], snapshot: &AccountSnapshot) -> Result<Vec<u8>> {
    use sha2::{Digest, Sha256};
    raw_keys(keys, snapshot.accounts.len())?;
    let body = RawBody {
        version: 1,
        keys: keys.to_vec(),
        context_slot: snapshot.context_slot.to_string(),
        accounts: snapshot
            .accounts
            .iter()
            .map(|a| {
                a.as_ref().map(|a| RawAccount {
                    owner: a.owner,
                    data: a.data.clone(),
                    executable: a.executable,
                    lamports: a.lamports.to_string(),
                    rent_epoch: a.rent_epoch.to_string(),
                    space: a.space.map(|s| s.to_string()),
                })
            })
            .collect(),
    };
    let body = serde_json::to_vec(&body).map_err(|_| ConservationError::Account)?;
    if body.len() > MAX_SOURCE_BYTES {
        return Err(ConservationError::Cap);
    }
    let sha256 = Sha256::digest(&body).into();
    let bytes = serde_json::to_vec(&RawEnvelope { body, sha256 })
        .map_err(|_| ConservationError::Account)?;
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(ConservationError::Cap);
    }
    Ok(bytes)
}
pub fn decode_vault_snapshot(bytes: &[u8]) -> Result<(Vec<Key>, AccountSnapshot)> {
    use sha2::{Digest, Sha256};
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(ConservationError::Cap);
    }
    let envelope: RawEnvelope =
        serde_json::from_slice(bytes).map_err(|_| ConservationError::Account)?;
    let digest: [u8; 32] = Sha256::digest(&envelope.body).into();
    if digest != envelope.sha256 {
        return Err(ConservationError::Account);
    }
    let body: RawBody =
        serde_json::from_slice(&envelope.body).map_err(|_| ConservationError::Account)?;
    if body.version != 1 {
        return Err(ConservationError::Account);
    }
    raw_keys(&body.keys, body.accounts.len())?;
    let context_slot = decimal(&body.context_slot)?;
    let accounts = body
        .accounts
        .into_iter()
        .map(|r| {
            r.map(|r| {
                Ok(crate::rpc::RpcAccount {
                    owner: r.owner,
                    data: r.data,
                    executable: r.executable,
                    lamports: decimal(&r.lamports)?,
                    rent_epoch: decimal(&r.rent_epoch)?,
                    space: r.space.map(|s| decimal(&s)).transpose()?,
                })
            })
            .transpose()
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((
        body.keys,
        AccountSnapshot {
            context_slot,
            accounts,
        },
    ))
}
