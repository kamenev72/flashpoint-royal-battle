use anchor_lang::prelude::*;
use anchor_lang::solana_program::program_pack::Pack;
use anchor_spl::token::{self, InitializeAccount3, Mint, Token};

use crate::events::{MarketCreated, MarketEnvelope, SCHEMA_VERSION};
use crate::state::{
    seeds, status, ActiveSlot, Config, Market, Outcome, ACCOUNT_VERSION, ALPHA_Q64, K_MAX, K_MIN,
    P0_Q64,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct CreateMarketArgs {
    pub source_id: u8,
    pub fixture_id: u64,
    pub template_id: u16,
    pub template_version: u16,
    pub question_key: [u8; 32],
    pub birth_ref: [u8; 32],
    pub terms_hash: [u8; 32],
    pub k: u8,
    pub admission_deadline_slot: u64,
}

#[derive(Accounts)]
#[instruction(args: CreateMarketArgs)]
#[event_cpi]
pub struct CreateMarket<'info> {
    #[account(
        seeds = [seeds::CONFIG],
        bump = config.bump,
        constraint = config.version == ACCOUNT_VERSION @ CreateError::InvalidConfigVersion
    )]
    pub config: Box<Account<'info, Config>>,
    #[account(address = config.creator_authority @ CreateError::UnauthorizedCreator)]
    pub creator: Signer<'info>,
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(address = config.usdc_mint @ CreateError::WrongMint)]
    pub usdc_mint: Account<'info, Mint>,
    #[account(
        init,
        payer = payer,
        space = 8 + Market::INIT_SPACE,
        seeds = [
            seeds::MARKET,
            &crate::identity::market_id(
                args.source_id,
                args.fixture_id,
                args.template_id,
                args.template_version,
                &args.question_key,
                &args.birth_ref
            )[..]
        ],
        bump
    )]
    pub market: Box<Account<'info, Market>>,
    #[account(
        init,
        payer = payer,
        space = 8 + ActiveSlot::INIT_SPACE,
        seeds = [
            seeds::ACTIVE_SLOT,
            &[args.source_id],
            &args.fixture_id.to_le_bytes(),
            &args.template_id.to_le_bytes(),
            &args.question_key
        ],
        bump
    )]
    pub active_slot: Account<'info, ActiveSlot>,
    #[account(
        init,
        payer = payer,
        space = anchor_spl::token::spl_token::state::Account::LEN,
        owner = token_program.key(),
        seeds = [seeds::VAULT, market.key().as_ref()],
        bump
    )]
    /// CHECK: Canonical Vault PDA is created here with classic SPL Token ownership
    /// and initialized by InitializeAccount3 before it can hold funds.
    pub vault: UncheckedAccount<'info>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

pub fn handle(ctx: Context<CreateMarket>, args: CreateMarketArgs) -> Result<()> {
    require!((K_MIN..=K_MAX).contains(&args.k), CreateError::KOutOfRange);
    let clock = Clock::get()?;
    require!(
        args.admission_deadline_slot == 0 || args.admission_deadline_slot > clock.slot,
        CreateError::DeadlineExpired
    );

    token::initialize_account3(CpiContext::new(
        ctx.accounts.token_program.key(),
        InitializeAccount3 {
            account: ctx.accounts.vault.to_account_info(),
            mint: ctx.accounts.usdc_mint.to_account_info(),
            authority: ctx.accounts.market.to_account_info(),
        },
    ))?;

    let market_key = ctx.accounts.market.key();
    let market_id = crate::identity::market_id(
        args.source_id,
        args.fixture_id,
        args.template_id,
        args.template_version,
        &args.question_key,
        &args.birth_ref,
    );
    let market = &mut ctx.accounts.market;
    ***market = Market {
        version: ACCOUNT_VERSION,
        bump: ctx.bumps.market,
        vault_bump: ctx.bumps.vault,
        market_id,
        status: status::OPEN,
        event_seq: 1,
        k: args.k,
        alpha_q64: ALPHA_Q64,
        outcomes: [Outcome {
            p: P0_Q64,
            ..Outcome::default()
        }; 8],
        source_id: args.source_id,
        fixture_id: args.fixture_id,
        template_id: args.template_id,
        template_version: args.template_version,
        question_key: args.question_key,
        birth_ref: args.birth_ref,
        terms_hash: args.terms_hash,
        admission_deadline_slot: args.admission_deadline_slot,
        ..Market::default()
    };
    *ctx.accounts.active_slot = ActiveSlot {
        version: ACCOUNT_VERSION,
        bump: ctx.bumps.active_slot,
        market: market_key,
        rent_refund_to: ctx.accounts.payer.key(),
        ..ActiveSlot::default()
    };

    emit_cpi!(MarketCreated {
        envelope: MarketEnvelope {
            schema_version: SCHEMA_VERSION,
            market: market_key,
            event_seq: market.event_seq,
            slot: clock.slot,
            unix_ts: clock.unix_timestamp,
        },
        market_id,
        source_id: args.source_id,
        fixture_id: args.fixture_id,
        k: args.k,
        template_id: args.template_id,
        template_version: args.template_version,
        question_key: args.question_key,
        birth_ref: args.birth_ref,
        terms_hash: args.terms_hash,
        admission_deadline_slot: args.admission_deadline_slot,
    });
    Ok(())
}

// All program errors have one IDL definition; keep this domain-limited path.
pub mod create_error {
    pub use crate::MarketError::{
        CreateInvalidConfigVersion as InvalidConfigVersion, DeadlineExpired, KOutOfRange,
        UnauthorizedCreator, WrongMint,
    };
}
pub use create_error as CreateError;
