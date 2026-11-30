//! Strict, finite account census; no historical completeness claim.
use super::SemanticEventKey;
use crate::{
    reconcile::decode,
    rpc::{ProgramAccount, ProgramAccountSnapshot},
};
use anchor_lang::{prelude::Pubkey, Discriminator};
use market_client::{
    bonus::{self, layout},
    state::{
        self, ActiveSlot, BonusPass, ClaimCursor, Config, Market, Position, ReferralAccrual,
        ReferrerLedger,
    },
};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CensusSnapshot {
    pub context_slot: u64,
    pub usdc_mint: [u8; 32],
    pub targets: Vec<SemanticEventKey>,
    pub accounts: Vec<ProgramAccount>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CensusError {
    Context,
    Cap,
    Duplicate,
    Account,
    Identity,
    Coverage,
}
impl std::fmt::Display for CensusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "census refused: {self:?}")
    }
}
impl std::error::Error for CensusError {}
fn address(key: &[u8; 32], bump: u8, seeds: &[&[u8]]) -> Result<(), CensusError> {
    let (p, b) = Pubkey::find_program_address(seeds, &market_client::ID);
    if p.to_bytes() != *key || b != bump {
        return Err(CensusError::Identity);
    }
    Ok(())
}
fn slot_address(m: &Market) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[
            state::seeds::ACTIVE_SLOT,
            &[m.source_id],
            &m.fixture_id.to_le_bytes(),
            &m.template_id.to_le_bytes(),
            &m.question_key,
        ],
        &market_client::ID,
    )
}
/// Validates a single FULL finalized RPC response. A census proves current
/// accounts only; it never reconstructs original terms or missing history.
pub fn validate_census(
    snapshot: &ProgramAccountSnapshot,
    expected_mint: &[u8; 32],
    min_context_slot: u64,
    max_accounts: usize,
) -> Result<CensusSnapshot, CensusError> {
    if snapshot.context_slot < min_context_slot || snapshot.context_slot == 0 {
        return Err(CensusError::Context);
    }
    if max_accounts == 0 || snapshot.accounts.len() > max_accounts {
        return Err(CensusError::Cap);
    }
    let mut keys = BTreeSet::new();
    let mut markets = BTreeMap::new();
    let mut ledgers = BTreeSet::new();
    let mut targets = Vec::new();
    let mut config = false;
    for row in &snapshot.accounts {
        if !keys.insert(row.pubkey) {
            return Err(CensusError::Duplicate);
        }
        let data = &row.account.data;
        if data.starts_with(Config::DISCRIMINATOR) {
            let c: Config = decode(&row.account).map_err(|_| CensusError::Account)?;
            if config {
                return Err(CensusError::Duplicate);
            }
            config = true;
            address(&row.pubkey, c.bump, &[state::seeds::CONFIG])?;
            let (vault, bump) =
                Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &market_client::ID);
            if c.version != state::ACCOUNT_VERSION
                || c.seq == 0
                || c._reserved != [0; 128]
                || c.usdc_mint.to_bytes() != *expected_mint
                || c.referral_vault != vault
                || c.referral_vault_bump != bump
                || c.kora_payment_destination != Pubkey::default()
                || c.max_network_fee_micro != 0
            {
                return Err(CensusError::Account);
            }
            targets.push(SemanticEventKey::Subject {
                subject: row.pubkey,
                subject_seq: c.seq,
            });
        } else if data.starts_with(Market::DISCRIMINATOR) {
            let m: Market = decode(&row.account).map_err(|_| CensusError::Account)?;
            address(&row.pubkey, m.bump, &[state::seeds::MARKET, &m.market_id])?;
            let vault_bump = Pubkey::find_program_address(
                &[state::seeds::VAULT, &row.pubkey],
                &market_client::ID,
            )
            .1;
            if m.version != state::ACCOUNT_VERSION
                || !bonus::market_reserved_valid(&m._reserved, m.buy_count)
                || !(state::K_MIN..=state::K_MAX).contains(&m.k)
                || m.alpha_q64 != state::ALPHA_Q64
                || m.vault_bump != vault_bump
                || m.status > state::status::VOID
                || m.void_reason > state::void_reason::UNRESOLVABLE
                || m.event_seq == 0
                || m.event_seq <= m.lifecycle_seq
                || u64::from(m.epoch) > m.lifecycle_seq
                || m.winning_outcome >= m.k
                || m.market_id
                    != market_client::market_id(
                        m.source_id,
                        m.fixture_id,
                        m.template_id,
                        m.template_version,
                        &m.question_key,
                        &m.birth_ref,
                    )
            {
                return Err(CensusError::Identity);
            }
            if m.outcomes[usize::from(m.k)..]
                .iter()
                .any(|o| o.r != 0 || o.s != 0 || o.p != state::P0_Q64)
            {
                return Err(CensusError::Account);
            }
            targets.push(SemanticEventKey::Market {
                market: row.pubkey,
                event_seq: m.event_seq,
            });
            markets.insert(row.pubkey, m);
        } else if data.starts_with(ReferrerLedger::DISCRIMINATOR) {
            let l: ReferrerLedger = decode(&row.account).map_err(|_| CensusError::Account)?;
            address(
                &row.pubkey,
                l.bump,
                &[state::seeds::REFERRER_LEDGER, l.referrer.as_ref()],
            )?;
            if l.version != state::ACCOUNT_VERSION
                || l.auto_policy != [0; 96]
                || l._reserved != [0; 32]
            {
                return Err(CensusError::Account);
            }
            ledgers.insert(l.referrer.to_bytes());
            targets.push(SemanticEventKey::Subject {
                subject: row.pubkey,
                subject_seq: l.seq,
            });
        } else if !data.starts_with(Position::DISCRIMINATOR)
            && !data.starts_with(ReferralAccrual::DISCRIMINATOR)
            && !data.starts_with(ActiveSlot::DISCRIMINATOR)
            && !data.starts_with(BonusPass::DISCRIMINATOR)
            && !data.starts_with(ClaimCursor::DISCRIMINATOR)
        {
            return Err(CensusError::Account);
        }
    }
    if !config {
        return Err(CensusError::Coverage);
    }
    let mut slots = BTreeSet::new();
    let mut positions = BTreeMap::new();
    for row in &snapshot.accounts {
        let data = &row.account.data;
        if data.starts_with(Position::DISCRIMINATOR) {
            let p: Position = decode(&row.account).map_err(|_| CensusError::Account)?;
            address(
                &row.pubkey,
                p.bump,
                &[
                    state::seeds::POSITION,
                    p.market.as_ref(),
                    p.authority.as_ref(),
                ],
            )?;
            let m = markets
                .get(&p.market.to_bytes())
                .ok_or(CensusError::Coverage)?;
            if p.version != state::ACCOUNT_VERSION
                || p.rent_refund_to != p.authority
                || !bonus::position_reserved_valid(
                    m._reserved[layout::MARKET_RULE],
                    &p._reserved,
                    p.buy_count,
                )
                || p.shares[usize::from(m.k)..].iter().any(|s| *s != 0)
            {
                return Err(CensusError::Account);
            }
            positions.insert(row.pubkey, p);
        } else if data.starts_with(ReferralAccrual::DISCRIMINATOR) {
            let a: ReferralAccrual = decode(&row.account).map_err(|_| CensusError::Account)?;
            address(
                &row.pubkey,
                a.bump,
                &[
                    state::seeds::REFERRAL_ACCRUAL,
                    a.market.as_ref(),
                    a.referrer.as_ref(),
                ],
            )?;
            if a.version != state::ACCOUNT_VERSION || a._reserved != [0; 32] {
                return Err(CensusError::Account);
            }
            if !markets.contains_key(&a.market.to_bytes())
                || (a.swept && !ledgers.contains(&a.referrer.to_bytes()))
            {
                return Err(CensusError::Coverage);
            }
        } else if data.starts_with(ActiveSlot::DISCRIMINATOR) {
            let a: ActiveSlot = decode(&row.account).map_err(|_| CensusError::Account)?;
            let m = markets
                .get(&a.market.to_bytes())
                .ok_or(CensusError::Coverage)?;
            let (key, bump) = slot_address(m);
            if a.version != state::ACCOUNT_VERSION
                || a._reserved != [0; 32]
                || key.to_bytes() != row.pubkey
                || bump != a.bump
                || m.status > state::status::PAUSED
                || !slots.insert(a.market.to_bytes())
            {
                return Err(CensusError::Identity);
            }
        }
    }
    if markets
        .iter()
        .any(|(key, m)| m.status <= state::status::PAUSED && !slots.contains(key))
    {
        return Err(CensusError::Coverage);
    }
    for row in &snapshot.accounts {
        let data = &row.account.data;
        if data.starts_with(BonusPass::DISCRIMINATOR) {
            let pass: BonusPass = decode(&row.account).map_err(|_| CensusError::Account)?;
            address(
                &row.pubkey,
                pass.bump,
                &[
                    state::seeds::BONUS_PASS,
                    pass.market.as_ref(),
                    pass.cranker.as_ref(),
                ],
            )?;
            let m = markets
                .get(&pass.market.to_bytes())
                .ok_or(CensusError::Coverage)?;
            // A pass exists only on a resolved rule-1 market and never replays
            // more records than the market has.
            if pass.version != state::ACCOUNT_VERSION
                || pass._reserved != [0; 32]
                || m._reserved[layout::MARKET_RULE] != bonus::RULE_LATE_BONUS
                || m.status != state::status::RESOLVED
                || pass.count > m.buy_count
                || pass.lam > bonus::CAP_Q
            {
                return Err(CensusError::Account);
            }
        } else if data.starts_with(ClaimCursor::DISCRIMINATOR) {
            let cursor: ClaimCursor = decode(&row.account).map_err(|_| CensusError::Account)?;
            address(
                &row.pubkey,
                cursor.bump,
                &[state::seeds::CLAIM_CURSOR, cursor.position.as_ref()],
            )?;
            let p = positions
                .get(&cursor.position.to_bytes())
                .ok_or(CensusError::Coverage)?;
            let m = markets
                .get(&p.market.to_bytes())
                .ok_or(CensusError::Coverage)?;
            if cursor.version != state::ACCOUNT_VERSION
                || cursor._reserved != [0; 32]
                || cursor.authority != p.authority
                || m._reserved[layout::MARKET_RULE] != bonus::RULE_LATE_BONUS
                || m.status != state::status::RESOLVED
                || cursor.count > p.buy_count
            {
                return Err(CensusError::Account);
            }
        }
    }
    targets.sort();
    let mut accounts = snapshot.accounts.clone();
    accounts.sort_by_key(|a| a.pubkey);
    Ok(CensusSnapshot {
        context_slot: snapshot.context_slot,
        usdc_mint: *expected_mint,
        targets,
        accounts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::{ProgramAccount, ProgramAccountSnapshot, RpcAccount};
    use anchor_lang::{prelude::Pubkey, AccountSerialize};
    use market_client::state::{self, Config};
    fn row<T: AccountSerialize>(key: Pubkey, value: &T) -> ProgramAccount {
        let mut data = Vec::new();
        value.try_serialize(&mut data).unwrap();
        ProgramAccount {
            pubkey: key.to_bytes(),
            account: RpcAccount {
                owner: market_client::ID.to_bytes(),
                space: Some(data.len() as u64),
                data,
                executable: false,
                lamports: 1,
                rent_epoch: 0,
            },
        }
    }
    fn fixture() -> ProgramAccountSnapshot {
        let (key, bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID);
        let (vault, vault_bump) =
            Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &market_client::ID);
        let c = Config {
            version: 1,
            bump,
            seq: 1,
            usdc_mint: Pubkey::new_from_array([7; 32]),
            referral_vault: vault,
            referral_vault_bump: vault_bump,
            ..Config::default()
        };
        ProgramAccountSnapshot {
            context_slot: 10,
            accounts: vec![row(key, &c)],
        }
    }
    #[test]
    fn config_subject_is_config_pda() {
        let s = fixture();
        let c = validate_census(&s, &[7; 32], 10, 10).unwrap();
        assert_eq!(
            c.targets,
            vec![super::super::SemanticEventKey::Subject {
                subject: s.accounts[0].pubkey,
                subject_seq: 1
            }]
        );
        assert_eq!(c.accounts, s.accounts);
    }
    #[test]
    fn invalid_boundary_refused() {
        let s = fixture();
        assert!(validate_census(&s, &[8; 32], 10, 10).is_err());
        assert!(validate_census(&s, &[7; 32], 11, 10).is_err());
        assert!(validate_census(&s, &[7; 32], 10, 0).is_err());
        for mode in 0..7 {
            let mut t = s.clone();
            match mode {
                0 => t.accounts[0].account.owner = [0; 32],
                1 => t.accounts[0].pubkey = [0; 32],
                2 => t.accounts[0].account.data[0] ^= 1,
                3 => {
                    t.accounts[0].account.data.pop();
                }
                4 => t.accounts[0].account.space = Some(1),
                5 => t.accounts[0].account.executable = true,
                _ => t.accounts.push(t.accounts[0].clone()),
            };
            assert!(validate_census(&t, &[7; 32], 10, 10).is_err(), "{mode}");
        }
    }
    fn full_fixture() -> ProgramAccountSnapshot {
        let mut s = fixture();
        let mut m = Market {
            version: 1,
            k: 2,
            alpha_q64: state::ALPHA_Q64,
            event_seq: 1,
            source_id: 1,
            fixture_id: 99,
            template_id: 1,
            template_version: 1,
            question_key: [9; 32],
            birth_ref: [8; 32],
            ..Market::default()
        };
        m.market_id = market_client::market_id(
            m.source_id,
            m.fixture_id,
            m.template_id,
            m.template_version,
            &m.question_key,
            &m.birth_ref,
        );
        let (mk, b) =
            Pubkey::find_program_address(&[state::seeds::MARKET, &m.market_id], &market_client::ID);
        m.bump = b;
        m.vault_bump =
            Pubkey::find_program_address(&[state::seeds::VAULT, mk.as_ref()], &market_client::ID).1;
        for o in &mut m.outcomes {
            o.p = state::P0_Q64;
        }
        let (sk, sb) = slot_address(&m);
        s.accounts.push(row(mk, &m));
        s.accounts.push(row(
            sk,
            &ActiveSlot {
                version: 1,
                bump: sb,
                market: mk,
                ..ActiveSlot::default()
            },
        ));
        let owner = Pubkey::new_from_array([11; 32]);
        let (pk, pb) = Pubkey::find_program_address(
            &[state::seeds::POSITION, mk.as_ref(), owner.as_ref()],
            &market_client::ID,
        );
        let mut p = Position {
            version: 1,
            bump: pb,
            market: mk,
            authority: owner,
            rent_refund_to: owner,
            gross_paid: u64::MAX,
            ..Position::default()
        };
        p.shares[0] = u128::MAX;
        s.accounts.push(row(pk, &p));
        let (lk, lb) = Pubkey::find_program_address(
            &[state::seeds::REFERRER_LEDGER, owner.as_ref()],
            &market_client::ID,
        );
        s.accounts.push(row(
            lk,
            &ReferrerLedger {
                version: 1,
                bump: lb,
                referrer: owner,
                balance: u64::MAX,
                ..ReferrerLedger::default()
            },
        ));
        let (ak, ab) = Pubkey::find_program_address(
            &[state::seeds::REFERRAL_ACCRUAL, mk.as_ref(), owner.as_ref()],
            &market_client::ID,
        );
        s.accounts.push(row(
            ak,
            &ReferralAccrual {
                version: 1,
                bump: ab,
                market: mk,
                referrer: owner,
                amount: u64::MAX,
                ..ReferralAccrual::default()
            },
        ));
        s
    }
    /// The full fixture as a rule-1 market (FP-064) with one buy, optionally
    /// resolved (then without its ActiveSlot), plus that buy in the position.
    fn rule_one(resolved: bool) -> ProgramAccountSnapshot {
        let mut s = full_fixture();
        let mut m: Market = decode(&s.accounts[1].account).unwrap();
        m.buy_count = 1;
        m._reserved = bonus::MarketBonus {
            rule: bonus::RULE_LATE_BONUS,
            buy_chain: [5; 32],
            ..bonus::MarketBonus::default()
        }
        .encode();
        if resolved {
            m.status = state::status::RESOLVED;
        }
        s.accounts[1] = row(Pubkey::new_from_array(s.accounts[1].pubkey), &m);
        let mut p: Position = decode(&s.accounts[3].account).unwrap();
        p.buy_count = 1;
        p._reserved = bonus::encode_position_chain(&[5; 32]);
        s.accounts[3] = row(Pubkey::new_from_array(s.accounts[3].pubkey), &p);
        if resolved {
            s.accounts.remove(2);
        }
        s
    }
    fn bonus_rows(
        s: &ProgramAccountSnapshot,
        pass: BonusPass,
        cursor: ClaimCursor,
    ) -> Vec<ProgramAccount> {
        let pass_key = Pubkey::find_program_address(
            &[
                state::seeds::BONUS_PASS,
                pass.market.as_ref(),
                pass.cranker.as_ref(),
            ],
            &market_client::ID,
        )
        .0;
        let cursor_key = Pubkey::find_program_address(
            &[state::seeds::CLAIM_CURSOR, cursor.position.as_ref()],
            &market_client::ID,
        )
        .0;
        let mut rows = s.accounts.clone();
        rows.push(row(pass_key, &pass));
        rows.push(row(cursor_key, &cursor));
        rows
    }
    fn pass_and_cursor(s: &ProgramAccountSnapshot) -> (BonusPass, ClaimCursor) {
        let market = Pubkey::new_from_array(s.accounts[1].pubkey);
        let p: Position = decode(&s.accounts[2].account).unwrap();
        let cranker = Pubkey::new_from_array([12; 32]);
        let position = Pubkey::new_from_array(s.accounts[2].pubkey);
        let pass = BonusPass {
            version: 1,
            bump: Pubkey::find_program_address(
                &[state::seeds::BONUS_PASS, market.as_ref(), cranker.as_ref()],
                &market_client::ID,
            )
            .1,
            market,
            cranker,
            count: 1,
            ..BonusPass::default()
        };
        let cursor = ClaimCursor {
            version: 1,
            bump: Pubkey::find_program_address(
                &[state::seeds::CLAIM_CURSOR, position.as_ref()],
                &market_client::ID,
            )
            .1,
            position,
            authority: p.authority,
            count: 1,
            ..ClaimCursor::default()
        };
        (pass, cursor)
    }
    #[test]
    fn rule_one_market_and_position_are_accepted() {
        assert!(validate_census(&rule_one(false), &[7; 32], 10, 10).is_ok());
        assert!(validate_census(&rule_one(true), &[7; 32], 10, 10).is_ok());
    }
    // inventory: negative
    #[test]
    fn rule_one_bytes_must_match_the_rule_and_buy_counts() {
        for mode in 0..5 {
            let mut s = rule_one(false);
            let mut m: Market = decode(&s.accounts[1].account).unwrap();
            let mut p: Position = decode(&s.accounts[3].account).unwrap();
            match mode {
                0 => m.buy_count = 0,
                1 => p.buy_count = 0,
                2 => p._reserved[40] = 1,
                3 => m._reserved[bonus::layout::MARKET_USED] = 1,
                // A chain on a position of a rule-0 market.
                _ => m._reserved = [0; 128],
            }
            s.accounts[1] = row(Pubkey::new_from_array(s.accounts[1].pubkey), &m);
            s.accounts[3] = row(Pubkey::new_from_array(s.accounts[3].pubkey), &p);
            assert!(
                validate_census(&s, &[7; 32], 10, 10).is_err(),
                "mode {mode}"
            );
        }
    }
    #[test]
    fn bonus_pass_and_claim_cursor_of_a_resolved_rule_one_market_are_accepted() {
        let s = rule_one(true);
        let (pass, cursor) = pass_and_cursor(&s);
        let t = ProgramAccountSnapshot {
            context_slot: s.context_slot,
            accounts: bonus_rows(&s, pass, cursor),
        };
        assert!(validate_census(&t, &[7; 32], 10, 10).is_ok());
    }
    // inventory: negative
    #[test]
    fn bonus_pass_and_claim_cursor_refuse_foreign_or_impossible_state() {
        let resolved = rule_one(true);
        for mode in 0..7 {
            let mut s = resolved.clone();
            let (mut pass, mut cursor) = pass_and_cursor(&s);
            match mode {
                0 => pass.count = 2,
                1 => cursor.count = 2,
                2 => cursor.authority = Pubkey::new_from_array([13; 32]),
                3 => pass.lam = bonus::CAP_Q + 1,
                4 => pass._reserved[0] = 1,
                5 => {
                    let mut m: Market = decode(&s.accounts[1].account).unwrap();
                    m.status = state::status::VOID;
                    s.accounts[1] = row(Pubkey::new_from_array(s.accounts[1].pubkey), &m);
                }
                _ => pass.bump = pass.bump.wrapping_add(1),
            }
            let t = ProgramAccountSnapshot {
                context_slot: s.context_slot,
                accounts: bonus_rows(&s, pass, cursor),
            };
            assert!(
                validate_census(&t, &[7; 32], 10, 10).is_err(),
                "mode {mode}"
            );
        }
        // Without its position a cursor is not covered.
        let (pass, cursor) = pass_and_cursor(&resolved);
        let mut rows = bonus_rows(&resolved, pass, cursor);
        rows.remove(2);
        let t = ProgramAccountSnapshot {
            context_slot: resolved.context_slot,
            accounts: rows,
        };
        assert_eq!(
            validate_census(&t, &[7; 32], 10, 10),
            Err(CensusError::Coverage)
        );
    }
    #[test]
    fn whole_unknown_market_and_zero_ledger_are_targets() {
        let s = full_fixture();
        let c = validate_census(&s, &[7; 32], 10, 6).unwrap();
        assert_eq!(c.accounts.len(), 6);
        assert!(c.targets.contains(&SemanticEventKey::Market {
            market: s.accounts[1].pubkey,
            event_seq: 1
        }));
        assert!(c.targets.contains(&SemanticEventKey::Subject {
            subject: s.accounts[4].pubkey,
            subject_seq: 0
        }));
        let p: Position = decode(&s.accounts[3].account).unwrap();
        assert_eq!(p.shares[0], u128::MAX);
        assert_eq!(p.gross_paid, u64::MAX);
        assert!(c.accounts.windows(2).all(|w| w[0].pubkey < w[1].pubkey));
    }
    #[test]
    fn missing_references_and_unknown_accounts_refused() {
        let s = full_fixture();
        for i in [1, 2] {
            let mut t = s.clone();
            t.accounts.remove(i);
            assert!(validate_census(&t, &[7; 32], 10, 6).is_err());
        }
        let mut t = s;
        t.accounts[5].account.data[0] ^= 1;
        assert!(validate_census(&t, &[7; 32], 10, 6).is_err());
    }
    #[test]
    fn position_rent_authority_and_outside_shares_refused() {
        let s = full_fixture();
        for mode in 0..2 {
            let mut t = s.clone();
            let mut p: Position = decode(&t.accounts[3].account).unwrap();
            if mode == 0 {
                p.rent_refund_to = Pubkey::default();
            } else {
                p.shares[2] = 1;
            }
            t.accounts[3] = row(Pubkey::new_from_array(t.accounts[3].pubkey), &p);
            assert!(validate_census(&t, &[7; 32], 10, 6).is_err());
        }
    }

    #[test]
    fn unswept_accrual_does_not_require_ledger() {
        let mut s = full_fixture();
        s.accounts.remove(4);
        assert!(validate_census(&s, &[7; 32], 10, 6).is_ok());
    }

    #[test]
    fn swept_accrual_requires_ledger() {
        let mut s = full_fixture();
        let mut a: ReferralAccrual = decode(&s.accounts[5].account).unwrap();
        a.swept = true;
        s.accounts[5] = row(Pubkey::new_from_array(s.accounts[5].pubkey), &a);
        s.accounts.remove(4);
        assert!(validate_census(&s, &[7; 32], 10, 6).is_err());
    }
    #[test]
    fn each_generated_account_rejects_owner_layout_space_and_pda() {
        let s = full_fixture();
        for i in 0..6 {
            for mode in 0..5 {
                let mut t = s.clone();
                match mode {
                    0 => t.accounts[i].account.owner = [0; 32],
                    1 => {
                        t.accounts[i].account.data.pop();
                    }
                    2 => t.accounts[i].account.space = Some(1),
                    3 => t.accounts[i].pubkey = [0; 32],
                    _ => t.accounts[i].account.executable = true,
                }
                assert!(
                    validate_census(&t, &[7; 32], 10, 6).is_err(),
                    "row {i} mode {mode}"
                );
            }
        }
    }
    #[test]
    fn market_generated_identity_and_bounds_refused() {
        let s = full_fixture();
        for mode in 0..8 {
            let mut t = s.clone();
            let mut m: Market = decode(&t.accounts[1].account).unwrap();
            match mode {
                0 => m.k = 0,
                1 => m.k = 9,
                2 => m.alpha_q64 = 1,
                3 => m.status = 4,
                4 => m.market_id = [0; 32],
                5 => m.vault_bump ^= 1,
                6 => m._reserved[0] = 2,
                _ => m.outcomes[2].s = 1,
            }
            t.accounts[1] = row(Pubkey::new_from_array(t.accounts[1].pubkey), &m);
            assert!(validate_census(&t, &[7; 32], 10, 6).is_err(), "{mode}");
        }
    }
}
