use anchor_lang::prelude::*;
use anchor_spl::token::{self, Mint, Token, TokenAccount, TransferChecked};

use crate::{
    events::{
        self, AdmissionExtended, MarketEnvelope, Paused, Resolved, Resumed, Settled,
        SettlementKind, Voided,
    },
    late_bonus,
    state::{self, status, void_reason, ActiveSlot, Config, Market, Position},
};

#[derive(Accounts)]
#[event_cpi]
pub struct Pause<'info> {
    #[account(seeds = [state::seeds::CONFIG], bump = config.bump, constraint = config.version == state::ACCOUNT_VERSION @ LifecycleError::InvalidVersion)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut, seeds = [state::seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == state::ACCOUNT_VERSION @ LifecycleError::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(constraint = pauser.key() == config.pauser_authority @ LifecycleError::UnauthorizedPauser)]
    pub pauser: Signer<'info>,
}

#[derive(Accounts)]
#[event_cpi]
pub struct Resume<'info> {
    #[account(seeds = [state::seeds::CONFIG], bump = config.bump, constraint = config.version == state::ACCOUNT_VERSION @ LifecycleError::InvalidVersion)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut, seeds = [state::seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == state::ACCOUNT_VERSION @ LifecycleError::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(constraint = pauser.key() == config.pauser_authority @ LifecycleError::UnauthorizedPauser)]
    pub pauser: Signer<'info>,
}

#[derive(Accounts)]
#[event_cpi]
pub struct ExtendAdmission<'info> {
    #[account(seeds = [state::seeds::CONFIG], bump = config.bump, constraint = config.version == state::ACCOUNT_VERSION @ LifecycleError::InvalidVersion)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut, seeds = [state::seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == state::ACCOUNT_VERSION @ LifecycleError::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(constraint = pauser.key() == config.pauser_authority @ LifecycleError::UnauthorizedPauser)]
    pub pauser: Signer<'info>,
}

#[derive(Accounts)]
#[event_cpi]
pub struct Void<'info> {
    #[account(seeds = [state::seeds::CONFIG], bump = config.bump, constraint = config.version == state::ACCOUNT_VERSION @ LifecycleError::InvalidVersion)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut, seeds = [state::seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == state::ACCOUNT_VERSION @ LifecycleError::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(
        mut,
        seeds = [state::seeds::ACTIVE_SLOT, &[market.source_id], &market.fixture_id.to_le_bytes(), &market.template_id.to_le_bytes(), market.question_key.as_ref()],
        bump = active_slot.bump,
        has_one = market,
        has_one = rent_refund_to,
        close = rent_refund_to,
        constraint = active_slot.version == state::ACCOUNT_VERSION @ LifecycleError::InvalidVersion
    )]
    pub active_slot: Account<'info, ActiveSlot>,
    /// CHECK: Checked against the address stored in ActiveSlot; may be any owner.
    #[account(mut)]
    pub rent_refund_to: UncheckedAccount<'info>,
    #[account(constraint = resolver.key() == config.resolver_authority @ LifecycleError::UnauthorizedResolver)]
    pub resolver: Signer<'info>,
}

#[derive(Accounts)]
#[event_cpi]
pub struct Resolve<'info> {
    #[account(seeds = [state::seeds::CONFIG], bump = config.bump, constraint = config.version == state::ACCOUNT_VERSION @ LifecycleError::InvalidVersion)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut, seeds = [state::seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == state::ACCOUNT_VERSION @ LifecycleError::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(
        mut,
        seeds = [state::seeds::ACTIVE_SLOT, &[market.source_id], &market.fixture_id.to_le_bytes(), &market.template_id.to_le_bytes(), market.question_key.as_ref()],
        bump = active_slot.bump,
        has_one = market,
        has_one = rent_refund_to,
        close = rent_refund_to,
        constraint = active_slot.version == state::ACCOUNT_VERSION @ LifecycleError::InvalidVersion
    )]
    pub active_slot: Account<'info, ActiveSlot>,
    /// CHECK: Checked against the address stored in ActiveSlot; may be any owner.
    #[account(mut)]
    pub rent_refund_to: UncheckedAccount<'info>,
    #[account(constraint = resolver.key() == config.resolver_authority @ LifecycleError::UnauthorizedResolver)]
    pub resolver: Signer<'info>,
}

#[derive(Accounts)]
#[event_cpi]
pub struct SettlePosition<'info> {
    #[account(seeds = [state::seeds::CONFIG], bump = config.bump, constraint = config.version == state::ACCOUNT_VERSION @ SettlementError::InvalidVersion)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut, seeds = [state::seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == state::ACCOUNT_VERSION @ SettlementError::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(mut, seeds = [state::seeds::POSITION, market.key().as_ref(), authority.key().as_ref()], bump = position.bump, has_one = market, has_one = authority, constraint = position.version == state::ACCOUNT_VERSION @ SettlementError::InvalidVersion)]
    pub position: Box<Account<'info, Position>>,
    pub authority: Signer<'info>,
    #[account(mut, seeds = [state::seeds::VAULT, market.key().as_ref()], bump = market.vault_bump, constraint = vault.mint == config.usdc_mint @ SettlementError::InvalidVaultMint, constraint = vault.owner == market.key() @ SettlementError::InvalidVaultAuthority)]
    pub vault: Account<'info, TokenAccount>,
    #[account(mut, constraint = destination.mint == config.usdc_mint @ SettlementError::InvalidDestinationMint, constraint = destination.owner == authority.key() @ SettlementError::InvalidDestinationOwner, constraint = destination.key() != vault.key() @ SettlementError::SelfDestination)]
    pub destination: Account<'info, TokenAccount>,
    #[account(address = config.usdc_mint)]
    pub usdc_mint: Account<'info, Mint>,
    pub token_program: Program<'info, Token>,
}

// All program errors have one IDL definition; keep this domain-limited path.
pub mod lifecycle_error {
    pub use crate::MarketError::{
        CounterOverflow, InvalidDeadline, InvalidResolveOutcome, InvalidStatus, InvalidVersion,
        InvalidVoidReason, LifecycleDeadlineExpired as DeadlineExpired, StaleLifecycleSeq,
        UnauthorizedPauser, UnauthorizedResolver,
    };
}
pub use lifecycle_error as LifecycleError;

// All program errors have one IDL definition; keep this domain-limited path.
pub mod settlement_error {
    pub use crate::MarketError::{
        AlreadySettled, ClaimExceedsCashback, ClaimExceedsReserve, ClaimRejected,
        InvalidDestinationMint, InvalidDestinationOwner, InvalidVaultAuthority, InvalidVaultMint,
        NotResolved, NotVoid, SelfDestination, SettlementCounterOverflow as CounterOverflow,
        SettlementInvalidVersion as InvalidVersion,
    };
}
pub use settlement_error as SettlementError;

fn envelope(market_key: Pubkey, market: &Market, clock: &Clock) -> MarketEnvelope {
    MarketEnvelope {
        schema_version: events::SCHEMA_VERSION,
        market: market_key,
        event_seq: market.event_seq,
        slot: clock.slot,
        unix_ts: clock.unix_timestamp,
    }
}

fn pause_state(market: &mut Market) -> Result<bool> {
    match market.status {
        status::OPEN => {
            let lifecycle_seq = market
                .lifecycle_seq
                .checked_add(1)
                .ok_or(error!(LifecycleError::CounterOverflow))?;
            let event_seq = market
                .event_seq
                .checked_add(1)
                .ok_or(error!(LifecycleError::CounterOverflow))?;
            market.status = status::PAUSED;
            market.lifecycle_seq = lifecycle_seq;
            market.event_seq = event_seq;
            Ok(true)
        }
        status::PAUSED | status::RESOLVED | status::VOID => Ok(false),
        _ => err!(LifecycleError::InvalidStatus),
    }
}

fn resume_state(market: &mut Market, expected_lifecycle_seq: u64) -> Result<()> {
    require!(
        market.status == status::PAUSED,
        LifecycleError::InvalidStatus
    );
    require!(
        market.lifecycle_seq == expected_lifecycle_seq,
        LifecycleError::StaleLifecycleSeq
    );
    let epoch = market
        .epoch
        .checked_add(1)
        .ok_or(error!(LifecycleError::CounterOverflow))?;
    let lifecycle_seq = market
        .lifecycle_seq
        .checked_add(1)
        .ok_or(error!(LifecycleError::CounterOverflow))?;
    let event_seq = market
        .event_seq
        .checked_add(1)
        .ok_or(error!(LifecycleError::CounterOverflow))?;
    market.status = status::OPEN;
    market.epoch = epoch;
    market.lifecycle_seq = lifecycle_seq;
    market.event_seq = event_seq;
    Ok(())
}

fn extend_admission_state(
    market: &mut Market,
    current_slot: u64,
    new_deadline_slot: u64,
) -> Result<()> {
    require!(
        market.status == status::OPEN || market.status == status::PAUSED,
        LifecycleError::InvalidStatus
    );
    require!(
        new_deadline_slot > current_slot && new_deadline_slot >= market.admission_deadline_slot,
        LifecycleError::InvalidDeadline
    );
    require!(
        market.status != status::OPEN
            || market.admission_deadline_slot == 0
            || current_slot <= market.admission_deadline_slot,
        LifecycleError::DeadlineExpired
    );
    let event_seq = market
        .event_seq
        .checked_add(1)
        .ok_or(error!(LifecycleError::CounterOverflow))?;
    market.admission_deadline_slot = new_deadline_slot;
    market.event_seq = event_seq;
    Ok(())
}

fn void_state(
    market: &mut Market,
    expected_lifecycle_seq: u64,
    reason: u8,
    resolution_ref: [u8; 32],
) -> Result<()> {
    require!(
        market.status == status::PAUSED,
        LifecycleError::InvalidStatus
    );
    require!(
        market.lifecycle_seq == expected_lifecycle_seq,
        LifecycleError::StaleLifecycleSeq
    );
    require!(
        matches!(
            reason,
            void_reason::FALSE_PREMISE | void_reason::EPISODE_CANCELLED | void_reason::UNRESOLVABLE
        ),
        LifecycleError::InvalidVoidReason
    );
    let lifecycle_seq = market
        .lifecycle_seq
        .checked_add(1)
        .ok_or(error!(LifecycleError::CounterOverflow))?;
    let event_seq = market
        .event_seq
        .checked_add(1)
        .ok_or(error!(LifecycleError::CounterOverflow))?;
    market.status = status::VOID;
    market.void_reason = reason;
    market.resolution_ref = resolution_ref;
    market.lifecycle_seq = lifecycle_seq;
    market.event_seq = event_seq;
    Ok(())
}

// `true` means RESOLVED; `false` means VOID(1) because no winning shares exist.
fn resolve_state(
    market: &mut Market,
    expected_lifecycle_seq: u64,
    outcome: u8,
    resolution_ref: [u8; 32],
) -> Result<bool> {
    require!(
        market.status == status::PAUSED,
        LifecycleError::InvalidStatus
    );
    require!(
        market.lifecycle_seq == expected_lifecycle_seq,
        LifecycleError::StaleLifecycleSeq
    );
    require!(outcome < market.k, LifecycleError::InvalidResolveOutcome);
    let lifecycle_seq = market
        .lifecycle_seq
        .checked_add(1)
        .ok_or(error!(LifecycleError::CounterOverflow))?;
    let event_seq = market
        .event_seq
        .checked_add(1)
        .ok_or(error!(LifecycleError::CounterOverflow))?;
    let winner_shares = market.outcomes[usize::from(outcome)].s;
    if winner_shares == 0 {
        market.status = status::VOID;
        market.void_reason = void_reason::WINNER_NO_SHARES;
    } else {
        market.status = status::RESOLVED;
        market.r_final = market.reserve_r;
        market.s_winner = winner_shares;
        market.winning_outcome = outcome;
    }
    market.resolution_ref = resolution_ref;
    market.lifecycle_seq = lifecycle_seq;
    market.event_seq = event_seq;
    Ok(winner_shares != 0)
}

#[derive(Clone, Copy)]
struct PreparedRefund {
    amount: u64,
    paid_refunds: u64,
    event_seq: u64,
}

fn prepare_void_refund(market: &Market, position: &Position) -> Result<PreparedRefund> {
    require!(market.status == status::VOID, SettlementError::NotVoid);
    require!(!position.settled, SettlementError::AlreadySettled);
    let paid_refunds = market
        .paid_refunds
        .checked_add(position.gross_paid)
        .ok_or(error!(SettlementError::CounterOverflow))?;
    let event_seq = market
        .event_seq
        .checked_add(1)
        .ok_or(error!(SettlementError::CounterOverflow))?;
    Ok(PreparedRefund {
        amount: position.gross_paid,
        paid_refunds,
        event_seq,
    })
}

fn complete_void_refund(market: &mut Market, position: &mut Position, prepared: PreparedRefund) {
    market.paid_refunds = prepared.paid_refunds;
    market.event_seq = prepared.event_seq;
    position.settled = true;
}

#[derive(Clone, Copy)]
pub(crate) struct PreparedClaim {
    pub(crate) amount: u64,
    winnings: u64,
    pub(crate) cashback: u64,
    paid_winnings: u64,
    paid_cashback: u64,
    event_seq: u64,
}

fn prepare_resolved_claim(market: &Market, position: &Position) -> Result<PreparedClaim> {
    require!(
        market.status == status::RESOLVED,
        SettlementError::NotResolved
    );
    require!(!position.settled, SettlementError::AlreadySettled);
    require!(
        market.winning_outcome < market.k && market.s_winner != 0,
        SettlementError::ClaimRejected
    );
    let shares = position.shares[usize::from(market.winning_outcome)];
    // A winning position of a rule-1 market claims with its records (FP-064).
    late_bonus::check_status_quo_claim(market, shares)?;
    let winnings = curve_math::claim_floor(market.r_final, shares, market.s_winner)
        .map_err(|_| error!(SettlementError::ClaimRejected))?;
    prepare_claim(market, position, winnings)
}

/// Counters and amount of a resolved claim paying `winnings` plus the position's
/// cashback; shared by the status-quo and the rule-1 claims.
pub(crate) fn prepare_claim(
    market: &Market,
    position: &Position,
    winnings: u64,
) -> Result<PreparedClaim> {
    require!(
        market.status == status::RESOLVED,
        SettlementError::NotResolved
    );
    require!(!position.settled, SettlementError::AlreadySettled);
    let cashback = position.cashback_accrued;
    let amount = winnings
        .checked_add(cashback)
        .ok_or(error!(SettlementError::CounterOverflow))?;
    let paid_winnings = market
        .paid_winnings
        .checked_add(winnings)
        .ok_or(error!(SettlementError::CounterOverflow))?;
    let paid_cashback = market
        .paid_cashback
        .checked_add(cashback)
        .ok_or(error!(SettlementError::CounterOverflow))?;
    require!(
        paid_winnings <= market.r_final,
        SettlementError::ClaimExceedsReserve
    );
    require!(
        paid_cashback <= market.cashback_accrued,
        SettlementError::ClaimExceedsCashback
    );
    let event_seq = market
        .event_seq
        .checked_add(1)
        .ok_or(error!(SettlementError::CounterOverflow))?;
    Ok(PreparedClaim {
        amount,
        winnings,
        cashback,
        paid_winnings,
        paid_cashback,
        event_seq,
    })
}

pub(crate) fn complete_resolved_claim(
    market: &mut Market,
    position: &mut Position,
    prepared: PreparedClaim,
) {
    market.paid_winnings = prepared.paid_winnings;
    market.paid_cashback = prepared.paid_cashback;
    market.event_seq = prepared.event_seq;
    position.settled = true;
}

pub fn pause(ctx: Context<Pause>) -> Result<()> {
    if pause_state(&mut ctx.accounts.market)? {
        let clock = Clock::get()?;
        late_bonus::note_pause(&mut ctx.accounts.market, clock.unix_timestamp);
        emit_cpi!(Paused {
            envelope: envelope(ctx.accounts.market.key(), &ctx.accounts.market, &clock)
        });
    }
    Ok(())
}

pub fn resume(ctx: Context<Resume>, expected_lifecycle_seq: u64) -> Result<()> {
    resume_state(&mut ctx.accounts.market, expected_lifecycle_seq)?;
    let clock = Clock::get()?;
    late_bonus::note_resume(&mut ctx.accounts.market, clock.unix_timestamp)?;
    emit_cpi!(Resumed {
        envelope: envelope(ctx.accounts.market.key(), &ctx.accounts.market, &clock),
        new_epoch: ctx.accounts.market.epoch,
    });
    Ok(())
}

pub fn extend_admission(ctx: Context<ExtendAdmission>, new_deadline_slot: u64) -> Result<()> {
    let clock = Clock::get()?;
    extend_admission_state(&mut ctx.accounts.market, clock.slot, new_deadline_slot)?;
    emit_cpi!(AdmissionExtended {
        envelope: envelope(ctx.accounts.market.key(), &ctx.accounts.market, &clock),
        slot: new_deadline_slot,
    });
    Ok(())
}

pub fn void(
    ctx: Context<Void>,
    expected_lifecycle_seq: u64,
    reason: u8,
    resolution_ref: [u8; 32],
) -> Result<()> {
    void_state(
        &mut ctx.accounts.market,
        expected_lifecycle_seq,
        reason,
        resolution_ref,
    )?;
    let clock = Clock::get()?;
    emit_cpi!(Voided {
        envelope: envelope(ctx.accounts.market.key(), &ctx.accounts.market, &clock),
        reason,
        resolution_ref,
    });
    Ok(())
}

pub fn resolve(
    ctx: Context<Resolve>,
    expected_lifecycle_seq: u64,
    outcome: u8,
    resolution_ref: [u8; 32],
) -> Result<()> {
    let resolved = resolve_state(
        &mut ctx.accounts.market,
        expected_lifecycle_seq,
        outcome,
        resolution_ref,
    )?;
    let clock = Clock::get()?;
    if resolved {
        late_bonus::note_resolve(&mut ctx.accounts.market, clock.unix_timestamp)?;
    }
    let envelope = envelope(ctx.accounts.market.key(), &ctx.accounts.market, &clock);
    if resolved {
        emit_cpi!(Resolved {
            envelope,
            outcome,
            r_final: ctx.accounts.market.r_final,
            s_winner: ctx.accounts.market.s_winner,
            resolution_ref,
        });
    } else {
        emit_cpi!(Voided {
            envelope,
            reason: void_reason::WINNER_NO_SHARES,
            resolution_ref,
        });
    }
    Ok(())
}

pub fn settle_position(ctx: Context<SettlePosition>) -> Result<()> {
    #[derive(Clone, Copy)]
    enum Prepared {
        Refund(PreparedRefund),
        Claim(PreparedClaim),
    }
    let prepared = match ctx.accounts.market.status {
        status::VOID => Prepared::Refund(prepare_void_refund(
            &ctx.accounts.market,
            &ctx.accounts.position,
        )?),
        status::RESOLVED => Prepared::Claim(prepare_resolved_claim(
            &ctx.accounts.market,
            &ctx.accounts.position,
        )?),
        _ => return err!(SettlementError::NotVoid),
    };
    let (amount, winnings, cashback, refund, kind) = match prepared {
        Prepared::Refund(p) => (p.amount, 0, 0, p.amount, SettlementKind::Refund),
        Prepared::Claim(p) => (
            p.amount,
            p.winnings,
            p.cashback,
            0,
            if p.winnings > 0 {
                SettlementKind::Win
            } else {
                SettlementKind::CashbackOnly
            },
        ),
    };
    if amount > 0 {
        let bump = [ctx.accounts.market.bump];
        let signer_seeds: &[&[u8]] = &[
            state::seeds::MARKET,
            ctx.accounts.market.market_id.as_ref(),
            &bump,
        ];
        let signer = &[signer_seeds];
        token::transfer_checked(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.key(),
                TransferChecked {
                    from: ctx.accounts.vault.to_account_info(),
                    mint: ctx.accounts.usdc_mint.to_account_info(),
                    to: ctx.accounts.destination.to_account_info(),
                    authority: ctx.accounts.market.to_account_info(),
                },
                signer,
            ),
            amount,
            state::USDC_DECIMALS,
        )?;
    }
    match prepared {
        Prepared::Refund(p) => {
            complete_void_refund(&mut ctx.accounts.market, &mut ctx.accounts.position, p)
        }
        Prepared::Claim(p) => {
            complete_resolved_claim(&mut ctx.accounts.market, &mut ctx.accounts.position, p)
        }
    }
    let clock = Clock::get()?;
    emit_cpi!(Settled {
        envelope: envelope(ctx.accounts.market.key(), &ctx.accounts.market, &clock),
        kind,
        authority: ctx.accounts.authority.key(),
        destination: ctx.accounts.destination.key(),
        winnings,
        cashback,
        refund,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{status, void_reason, Position};

    fn market(status_code: u8) -> Market {
        Market {
            status: status_code,
            epoch: 7,
            lifecycle_seq: 11,
            event_seq: 20,
            admission_deadline_slot: 101,
            ..Market::default()
        }
    }

    #[test]
    fn pause_is_idempotent_and_does_not_advance_terminal_counters() {
        let mut open = market(status::OPEN);
        assert!(pause_state(&mut open).unwrap());
        assert_eq!(
            (open.status, open.epoch, open.lifecycle_seq, open.event_seq),
            (status::PAUSED, 7, 12, 21)
        );
        assert!(!pause_state(&mut open).unwrap());
        assert_eq!((open.lifecycle_seq, open.event_seq), (12, 21));

        for terminal in [status::RESOLVED, status::VOID] {
            let mut market = market(terminal);
            assert!(!pause_state(&mut market).unwrap());
            assert_eq!(
                (market.status, market.lifecycle_seq, market.event_seq),
                (terminal, 11, 20)
            );
        }
    }

    #[test]
    fn resume_requires_paused_and_current_cas_then_advances_epoch() {
        let mut paused = market(status::PAUSED);
        assert!(resume_state(&mut paused, 10).is_err());
        assert!(resume_state(&mut paused, 12).is_err());
        assert_eq!(
            (
                paused.status,
                paused.epoch,
                paused.lifecycle_seq,
                paused.event_seq
            ),
            (status::PAUSED, 7, 11, 20)
        );
        resume_state(&mut paused, 11).unwrap();
        assert_eq!(
            (
                paused.status,
                paused.epoch,
                paused.lifecycle_seq,
                paused.event_seq
            ),
            (status::OPEN, 8, 12, 21)
        );
        assert!(resume_state(&mut paused, 12).is_err());
        assert!(resume_state(&mut market(status::VOID), 11).is_err());
    }

    #[test]
    fn extend_is_monotonic_and_open_expiry_needs_pause_resume() {
        let mut open = market(status::OPEN);
        extend_admission_state(&mut open, 101, 102).unwrap();
        assert_eq!(
            (
                open.admission_deadline_slot,
                open.lifecycle_seq,
                open.event_seq
            ),
            (102, 11, 21)
        );
        assert!(extend_admission_state(&mut open, 103, 104).is_err());
        assert!(extend_admission_state(&mut open, 100, 101).is_err());

        let mut paused = market(status::PAUSED);
        extend_admission_state(&mut paused, 102, 103).unwrap();
        assert_eq!(paused.admission_deadline_slot, 103);

        let mut no_deadline = market(status::OPEN);
        no_deadline.admission_deadline_slot = 0;
        extend_admission_state(&mut no_deadline, 100, 101).unwrap();
        assert_eq!(no_deadline.admission_deadline_slot, 101);
        assert!(extend_admission_state(&mut market(status::VOID), 100, 104).is_err());
    }

    #[test]
    fn void_requires_paused_cas_and_named_reason() {
        let mut paused = market(status::PAUSED);
        assert!(void_state(&mut paused, 10, void_reason::FALSE_PREMISE, [2; 32]).is_err());
        assert!(void_state(&mut paused, 11, void_reason::WINNER_NO_SHARES, [2; 32]).is_err());
        assert!(void_state(&mut paused, 11, 5, [2; 32]).is_err());
        assert_eq!(
            (paused.status, paused.lifecycle_seq, paused.event_seq),
            (status::PAUSED, 11, 20)
        );
        void_state(&mut paused, 11, void_reason::FALSE_PREMISE, [2; 32]).unwrap();
        assert_eq!(
            (
                paused.status,
                paused.void_reason,
                paused.lifecycle_seq,
                paused.event_seq
            ),
            (status::VOID, 2, 12, 21)
        );
        assert_eq!(paused.resolution_ref, [2; 32]);
        assert!(void_state(&mut paused, 12, void_reason::EPISODE_CANCELLED, [3; 32]).is_err());
        assert!(void_state(
            &mut market(status::OPEN),
            11,
            void_reason::UNRESOLVABLE,
            [4; 32]
        )
        .is_err());
    }

    #[test]
    fn counter_overflow_rejects_without_partial_transition() {
        let mut open = market(status::OPEN);
        open.event_seq = u64::MAX;
        assert!(pause_state(&mut open).is_err());
        assert_eq!(
            (open.status, open.lifecycle_seq, open.event_seq),
            (status::OPEN, 11, u64::MAX)
        );

        let mut paused = market(status::PAUSED);
        paused.epoch = u32::MAX;
        assert!(resume_state(&mut paused, 11).is_err());
        assert_eq!(
            (
                paused.status,
                paused.epoch,
                paused.lifecycle_seq,
                paused.event_seq
            ),
            (status::PAUSED, u32::MAX, 11, 20)
        );
    }

    #[test]
    fn void_refund_is_gross_once_and_excludes_cashback() {
        let mut void_market = market(status::VOID);
        let mut position = Position {
            gross_paid: 200,
            cashback_accrued: 1,
            ..Position::default()
        };
        let prepared = prepare_void_refund(&void_market, &position).unwrap();
        assert_eq!(prepared.amount, 200);
        assert_eq!(prepared.paid_refunds, 200);
        assert_eq!(prepared.event_seq, 21);
        complete_void_refund(&mut void_market, &mut position, prepared);
        assert!(position.settled);
        assert_eq!(void_market.paid_refunds, 200);
        assert_eq!(void_market.paid_cashback, 0);
        assert!(prepare_void_refund(&void_market, &position).is_err());

        let mut zero = Position::default();
        let prepared = prepare_void_refund(&void_market, &zero).unwrap();
        assert_eq!(prepared.amount, 0);
        complete_void_refund(&mut void_market, &mut zero, prepared);
        assert!(zero.settled);
        assert_eq!(void_market.paid_refunds, 200);
        assert!(prepare_void_refund(&market(status::PAUSED), &Position::default()).is_err());
    }

    #[test]
    fn resolve_freezes_winner_or_voids_when_winner_has_no_shares() {
        let mut paused = market(status::PAUSED);
        paused.k = 2;
        paused.reserve_r = 101;
        paused.outcomes[1].s = 33;
        assert!(resolve_state(&mut paused, 10, 1, [7; 32]).is_err());
        assert!(resolve_state(&mut paused, 11, 2, [7; 32]).is_err());
        assert_eq!(paused.status, status::PAUSED);
        assert!(resolve_state(&mut paused, 11, 1, [7; 32]).unwrap());
        assert_eq!(
            (paused.status, paused.r_final, paused.s_winner),
            (status::RESOLVED, 101, 33)
        );
        assert_eq!(
            (
                paused.winning_outcome,
                paused.lifecycle_seq,
                paused.event_seq
            ),
            (1, 12, 21)
        );
        assert_eq!(paused.resolution_ref, [7; 32]);
        assert!(resolve_state(&mut paused, 12, 1, [8; 32]).is_err());

        let mut no_winner = market(status::PAUSED);
        no_winner.k = 2;
        no_winner.reserve_r = 101;
        assert!(!resolve_state(&mut no_winner, 11, 1, [9; 32]).unwrap());
        assert_eq!(
            (no_winner.status, no_winner.void_reason),
            (status::VOID, void_reason::WINNER_NO_SHARES)
        );
        assert_eq!((no_winner.r_final, no_winner.s_winner), (0, 0));
        assert_eq!((no_winner.lifecycle_seq, no_winner.event_seq), (12, 21));
    }

    #[test]
    fn resolved_claim_uses_aggregated_shares_and_separate_counters() {
        let mut resolved = market(status::RESOLVED);
        resolved.k = 2;
        resolved.r_final = 101;
        resolved.s_winner = 33;
        resolved.winning_outcome = 1;
        resolved.cashback_accrued = 9;
        let mut winner = Position {
            cashback_accrued: 2,
            ..Position::default()
        };
        winner.shares[1] = 11;
        let prepared = prepare_resolved_claim(&resolved, &winner).unwrap();
        assert_eq!(
            (prepared.winnings, prepared.cashback, prepared.amount),
            (33, 2, 35)
        );
        complete_resolved_claim(&mut resolved, &mut winner, prepared);
        assert_eq!(
            (
                resolved.paid_winnings,
                resolved.paid_cashback,
                resolved.event_seq
            ),
            (33, 2, 21)
        );
        assert!(winner.settled);
        assert!(prepare_resolved_claim(&resolved, &winner).is_err());

        let loser = Position {
            cashback_accrued: 3,
            ..Position::default()
        };
        let prepared = prepare_resolved_claim(&resolved, &loser).unwrap();
        assert_eq!(
            (prepared.winnings, prepared.cashback, prepared.amount),
            (0, 3, 3)
        );
    }

    #[test]
    fn resolved_claim_wide_math_and_zero_amount() {
        let mut resolved = market(status::RESOLVED);
        resolved.k = 2;
        resolved.r_final = u64::MAX;
        resolved.s_winner = u128::MAX;
        resolved.winning_outcome = 0;
        let mut position = Position::default();
        position.shares[0] = u128::MAX;
        let prepared = prepare_resolved_claim(&resolved, &position).unwrap();
        assert_eq!(prepared.winnings, u64::MAX);

        position.shares[0] = 0;
        let prepared = prepare_resolved_claim(&resolved, &position).unwrap();
        assert_eq!(prepared.amount, 0);
        complete_resolved_claim(&mut resolved, &mut position, prepared);
        assert!(position.settled);
    }
}
