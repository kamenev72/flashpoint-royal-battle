use anchor_lang::prelude::*;
use anchor_spl::token::{self, Mint, Token, TokenAccount, TransferChecked};

use crate::{
    events::{self, MarketEnvelope, TreasuryWithdrawn},
    state::{self, status, Config, Market},
};

#[derive(Accounts)]
#[event_cpi]
pub struct WithdrawTreasury<'info> {
    #[account(seeds = [state::seeds::CONFIG], bump = config.bump, constraint = config.version == state::ACCOUNT_VERSION @ TreasuryError::InvalidVersion)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut, seeds = [state::seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == state::ACCOUNT_VERSION @ TreasuryError::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(constraint = admin.key() == config.admin @ TreasuryError::UnauthorizedAdmin)]
    pub admin: Signer<'info>,
    #[account(mut, seeds = [state::seeds::VAULT, market.key().as_ref()], bump = market.vault_bump, constraint = vault.mint == config.usdc_mint @ TreasuryError::InvalidVaultMint, constraint = vault.owner == market.key() @ TreasuryError::InvalidVaultAuthority)]
    pub vault: Account<'info, TokenAccount>,
    #[account(mut, constraint = destination.key() == config.treasury_destination @ TreasuryError::InvalidDestination, constraint = destination.mint == config.usdc_mint @ TreasuryError::InvalidDestination, constraint = destination.key() != vault.key() @ TreasuryError::SelfDestination)]
    pub destination: Account<'info, TokenAccount>,
    #[account(address = config.usdc_mint)]
    pub usdc_mint: Account<'info, Mint>,
    pub token_program: Program<'info, Token>,
}

// All program errors have one IDL definition; keep this domain-limited path.
pub mod treasury_error {
    pub use crate::MarketError::{
        ExceedsAvailable, InvalidTreasuryDestination as InvalidDestination,
        TreasuryCounterOverflow as CounterOverflow,
        TreasuryInvalidVaultAuthority as InvalidVaultAuthority,
        TreasuryInvalidVaultMint as InvalidVaultMint, TreasuryInvalidVersion as InvalidVersion,
        TreasuryNotResolved as NotResolved, TreasurySelfDestination as SelfDestination,
        UnauthorizedTreasuryAdmin as UnauthorizedAdmin,
    };
}
pub use treasury_error as TreasuryError;

fn prepare_withdrawal(market: &Market, amount: u64) -> Result<(u64, u64)> {
    require!(
        market.status == status::RESOLVED,
        TreasuryError::NotResolved
    );
    let available = market
        .fee_locked
        .checked_sub(market.cashback_accrued)
        .and_then(|v| v.checked_sub(market.referral_accrued))
        .and_then(|v| v.checked_sub(market.treasury_withdrawn))
        .ok_or(error!(TreasuryError::CounterOverflow))?;
    require!(amount <= available, TreasuryError::ExceedsAvailable);
    let withdrawn = market
        .treasury_withdrawn
        .checked_add(amount)
        .ok_or(error!(TreasuryError::CounterOverflow))?;
    let event_seq = market
        .event_seq
        .checked_add(1)
        .ok_or(error!(TreasuryError::CounterOverflow))?;
    Ok((withdrawn, event_seq))
}

pub fn withdraw_treasury(ctx: Context<WithdrawTreasury>, amount: u64) -> Result<()> {
    let (withdrawn, event_seq) = prepare_withdrawal(&ctx.accounts.market, amount)?;
    if amount > 0 {
        let bump = [ctx.accounts.market.bump];
        let signer_seeds: &[&[u8]] = &[
            state::seeds::MARKET,
            ctx.accounts.market.market_id.as_ref(),
            &bump,
        ];
        token::transfer_checked(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.key(),
                TransferChecked {
                    from: ctx.accounts.vault.to_account_info(),
                    mint: ctx.accounts.usdc_mint.to_account_info(),
                    to: ctx.accounts.destination.to_account_info(),
                    authority: ctx.accounts.market.to_account_info(),
                },
                &[signer_seeds],
            ),
            amount,
            state::USDC_DECIMALS,
        )?;
    }
    ctx.accounts.market.treasury_withdrawn = withdrawn;
    ctx.accounts.market.event_seq = event_seq;
    let clock = Clock::get()?;
    emit_cpi!(TreasuryWithdrawn {
        envelope: MarketEnvelope {
            schema_version: events::SCHEMA_VERSION,
            market: ctx.accounts.market.key(),
            event_seq,
            slot: clock.slot,
            unix_ts: clock.unix_timestamp,
        },
        destination: ctx.accounts.destination.key(),
        amount,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amount_is_counter_bound_even_with_donated_vault() {
        let market = Market {
            status: status::RESOLVED,
            fee_locked: 100,
            cashback_accrued: 20,
            referral_accrued: 15,
            treasury_withdrawn: 25,
            event_seq: 9,
            ..Market::default()
        };
        assert_eq!(prepare_withdrawal(&market, 40).unwrap(), (65, 10));
        assert!(prepare_withdrawal(&market, 41).is_err());
        assert!(prepare_withdrawal(
            &Market {
                status: status::VOID,
                ..market
            },
            1
        )
        .is_err());
    }
}
