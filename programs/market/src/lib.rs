#![deny(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use anchor_lang::prelude::*;

pub mod bonus;
pub mod buy;
pub mod events;
pub mod identity;
pub mod instructions;
pub mod late_bonus;
pub mod lifecycle;
pub mod math;
pub mod referral_claim;
pub mod referral_sweep;
pub mod state;
pub mod treasury;
pub use buy::Buy;
pub(crate) use buy::__client_accounts_buy;
pub use instructions::config::{InitAuthorities, InitConfig, SetAuthorities, SetAuthoritiesArgs};
pub(crate) use instructions::config::{
    __client_accounts_init_config, __client_accounts_set_authorities,
};
pub(crate) use instructions::create::__client_accounts_create_market;
pub use instructions::create::{CreateMarket, CreateMarketArgs};
pub use instructions::open::{OpenPosition, OpenReferralAccrual, OpenReferrerLedger};
pub(crate) use instructions::open::{
    __client_accounts_open_position, __client_accounts_open_referral_accrual,
    __client_accounts_open_referrer_ledger,
};
pub use late_bonus::{
    BonusBatch, BonusFallbackAccounts, CloseBonusPass, CloseClaimCursor, EnableLateBonus,
    FeedClaimCursor, SettleBonus,
};
pub(crate) use late_bonus::{
    __client_accounts_bonus_batch, __client_accounts_bonus_fallback_accounts,
    __client_accounts_close_bonus_pass, __client_accounts_close_claim_cursor,
    __client_accounts_enable_late_bonus, __client_accounts_feed_claim_cursor,
    __client_accounts_settle_bonus,
};
pub use lifecycle::{ExtendAdmission, Pause, Resolve, Resume, SettlePosition, Void};
pub(crate) use lifecycle::{
    __client_accounts_extend_admission, __client_accounts_pause, __client_accounts_resolve,
    __client_accounts_resume, __client_accounts_settle_position, __client_accounts_void,
};
pub use referral_claim::ClaimReferral;
pub(crate) use referral_claim::__client_accounts_claim_referral;
pub use referral_sweep::SweepReferral;
pub(crate) use referral_sweep::__client_accounts_sweep_referral;
pub use treasury::WithdrawTreasury;
pub(crate) use treasury::__client_accounts_withdraw_treasury;

declare_id!("2Z8hfCkiDfxSsJ4Zw2Z19MBUNM7kPJcP4L35xfjbppWU");

#[program]
pub mod flashpoint_market {
    use super::*;

    pub fn smoke(_ctx: Context<Smoke>) -> Result<()> {
        Ok(())
    }

    pub fn probe_program_data(_ctx: Context<ProbeProgramData>) -> Result<()> {
        Ok(())
    }

    pub fn init_config(ctx: Context<InitConfig>, authorities: InitAuthorities) -> Result<()> {
        instructions::config::init_config(ctx, authorities)
    }

    pub fn set_authorities(ctx: Context<SetAuthorities>, args: SetAuthoritiesArgs) -> Result<()> {
        instructions::config::set_authorities(ctx, args)
    }

    pub fn create_market(ctx: Context<CreateMarket>, args: CreateMarketArgs) -> Result<()> {
        instructions::create::handle(ctx, args)
    }

    pub fn open_position(ctx: Context<OpenPosition>) -> Result<()> {
        instructions::open::open_position(ctx)
    }

    pub fn open_referral_accrual(ctx: Context<OpenReferralAccrual>) -> Result<()> {
        instructions::open::open_referral_accrual(ctx)
    }

    pub fn open_referrer_ledger(ctx: Context<OpenReferrerLedger>) -> Result<()> {
        instructions::open::open_referrer_ledger(ctx)
    }

    pub fn buy(
        ctx: Context<Buy>,
        outcome: u8,
        gross: u64,
        min_shares: u128,
        expected_epoch: u32,
        client_intent_id: [u8; 16],
        referrer: Option<Pubkey>,
    ) -> Result<()> {
        buy::execute(
            ctx,
            outcome,
            gross,
            min_shares,
            expected_epoch,
            client_intent_id,
            referrer,
        )
    }

    pub fn pause(ctx: Context<Pause>) -> Result<()> {
        lifecycle::pause(ctx)
    }

    pub fn resume(ctx: Context<Resume>, expected_lifecycle_seq: u64) -> Result<()> {
        lifecycle::resume(ctx, expected_lifecycle_seq)
    }

    pub fn extend_admission(ctx: Context<ExtendAdmission>, new_deadline_slot: u64) -> Result<()> {
        lifecycle::extend_admission(ctx, new_deadline_slot)
    }

    pub fn void(
        ctx: Context<Void>,
        expected_lifecycle_seq: u64,
        reason: u8,
        resolution_ref: [u8; 32],
    ) -> Result<()> {
        lifecycle::void(ctx, expected_lifecycle_seq, reason, resolution_ref)
    }

    pub fn resolve(
        ctx: Context<Resolve>,
        expected_lifecycle_seq: u64,
        outcome: u8,
        resolution_ref: [u8; 32],
    ) -> Result<()> {
        lifecycle::resolve(ctx, expected_lifecycle_seq, outcome, resolution_ref)
    }

    pub fn settle_position(ctx: Context<SettlePosition>) -> Result<()> {
        lifecycle::settle_position(ctx)
    }

    pub fn withdraw_treasury(ctx: Context<WithdrawTreasury>, amount: u64) -> Result<()> {
        treasury::withdraw_treasury(ctx, amount)
    }

    pub fn sweep_referral(ctx: Context<SweepReferral>) -> Result<()> {
        referral_sweep::sweep_referral(ctx)
    }

    pub fn claim_referral(ctx: Context<ClaimReferral>, amount: u64) -> Result<()> {
        referral_claim::claim_referral(ctx, amount)
    }

    pub fn enable_late_bonus(ctx: Context<EnableLateBonus>) -> Result<()> {
        late_bonus::enable_late_bonus(ctx)
    }

    pub fn bonus_batch(
        ctx: Context<BonusBatch>,
        lam: u128,
        expected_count: u64,
        records: Vec<bonus::BuyRecord>,
    ) -> Result<()> {
        late_bonus::bonus_batch(ctx, lam, expected_count, records)
    }

    pub fn close_bonus_pass(ctx: Context<CloseBonusPass>) -> Result<()> {
        late_bonus::close_bonus_pass(ctx)
    }

    pub fn bonus_fallback(ctx: Context<BonusFallbackAccounts>) -> Result<()> {
        late_bonus::bonus_fallback(ctx)
    }

    pub fn feed_claim_cursor(
        ctx: Context<FeedClaimCursor>,
        expected_count: u32,
        records: Vec<bonus::BuyRecord>,
    ) -> Result<()> {
        late_bonus::feed_claim_cursor(ctx, expected_count, records)
    }

    pub fn close_claim_cursor(ctx: Context<CloseClaimCursor>) -> Result<()> {
        late_bonus::close_claim_cursor(ctx)
    }

    pub fn settle_bonus(ctx: Context<SettleBonus>, records: Vec<bonus::BuyRecord>) -> Result<()> {
        late_bonus::settle_bonus(ctx, records)
    }

    pub fn settle_bonus_valve(ctx: Context<SettlePosition>) -> Result<()> {
        late_bonus::settle_bonus_valve(ctx)
    }
}

#[derive(Accounts)]
pub struct Smoke {}

#[derive(Accounts)]
pub struct ProbeProgramData<'info> {
    pub program: Program<'info, crate::program::FlashpointMarket>,
    #[account(
        constraint = program.programdata_address()? == Some(program_data.key()) @ MarketError::ForeignProgramData,
        constraint = program_data.upgrade_authority_address == Some(authority.key()) @ MarketError::WrongUpgradeAuthority
    )]
    pub program_data: Account<'info, ProgramData>,
    pub authority: Signer<'info>,
}

#[error_code]
pub enum MarketError {
    #[msg("ProgramData does not belong to this program")]
    ForeignProgramData,
    #[msg("Signer is not the upgrade authority")]
    WrongUpgradeAuthority,

    // ConfigError: stable codes starting at 6100.
    #[msg("USDC mint must have six decimals")]
    InvalidUsdcDecimals = 100,
    #[msg("Treasury token account has the wrong mint")]
    InvalidTreasuryMint,
    #[msg("ReferralVault cannot be the treasury destination")]
    TreasuryIsReferralVault,
    #[msg("Only the current admin may change Config")]
    UnauthorizedAdmin,
    #[msg("New admin account differs from the requested authority")]
    NewAdminMismatch,
    #[msg("New admin must sign an admin rotation")]
    NewAdminSignatureRequired,
    #[msg("Config sequence overflow")]
    SequenceOverflow,
    #[msg("Config account version is unsupported")]
    InvalidConfigVersion,

    // CreateError: stable codes starting at 6200.
    #[msg("Only the configured creator may create a market")]
    UnauthorizedCreator = 200,
    #[msg("The mint differs from the configured classic SPL mint")]
    WrongMint,
    #[msg("Outcome count must be between two and eight")]
    KOutOfRange,
    #[msg("Admission deadline must be in the future")]
    DeadlineExpired,
    #[msg("Unsupported configuration version")]
    CreateInvalidConfigVersion,

    // OpenError: stable codes starting at 6300.
    #[msg("Open target has a foreign owner")]
    InvalidOwner = 300,
    #[msg("System-owned open target has data")]
    InvalidVacantAccount,
    #[msg("Existing open target does not match its account contract")]
    InvalidExistingAccount,
    #[msg("Market version or stored bump does not match its canonical PDA")]
    InvalidMarket,

    // BuyError: stable codes starting at 6400.
    #[msg("Market is not open")]
    NotOpen = 400,
    #[msg("Admission deadline has passed")]
    AdmissionExpired,
    #[msg("Stale admission epoch")]
    StaleEpoch,
    #[msg("Outcome is outside the market")]
    InvalidOutcome,
    #[msg("Quoted shares are below minimum")]
    Slippage,
    #[msg("Net amount must be positive")]
    ZeroNet,
    #[msg("Buyer cannot refer self")]
    SelfReferral,
    #[msg("Referrer and referral account presence differ")]
    ReferralPresence,
    #[msg("Referral account does not match the pair")]
    InvalidReferral,
    #[msg("Checked arithmetic overflow")]
    Overflow,
    #[msg("Invalid account binding")]
    InvalidAccount,
    #[msg("Quote rejected the supplied market state or amount")]
    QuoteRejected,
    #[msg("Frozen quote reached its checked numeric range")]
    QuoteRange,

    // LifecycleError: stable codes starting at 6500.
    #[msg("Market status does not permit this transition")]
    InvalidStatus = 500,
    #[msg("Expected lifecycle sequence is stale")]
    StaleLifecycleSeq,
    #[msg("New admission deadline is not strictly future and monotonic")]
    InvalidDeadline,
    #[msg("Open market deadline has expired; pause before extending")]
    LifecycleDeadlineExpired,
    #[msg("VOID reason must be one of 2, 3, or 4")]
    InvalidVoidReason,
    #[msg("Lifecycle or event counter overflow")]
    CounterOverflow,
    #[msg("Signer is not the pauser authority")]
    UnauthorizedPauser,
    #[msg("Signer is not the resolver authority")]
    UnauthorizedResolver,
    #[msg("Account version is unsupported")]
    InvalidVersion,
    #[msg("Resolved outcome is outside the market")]
    InvalidResolveOutcome,

    // SettlementError: stable codes starting at 6600.
    #[msg("Market is not VOID")]
    NotVoid = 600,
    #[msg("Position is already settled")]
    AlreadySettled,
    #[msg("Refund or event counter overflow")]
    SettlementCounterOverflow,
    #[msg("Destination token owner is not position authority")]
    InvalidDestinationOwner,
    #[msg("Destination mint is not Config USDC")]
    InvalidDestinationMint,
    #[msg("Vault cannot be the destination")]
    SelfDestination,
    #[msg("Vault mint is not Config USDC")]
    InvalidVaultMint,
    #[msg("Vault authority is not Market")]
    InvalidVaultAuthority,
    #[msg("Account version is unsupported")]
    SettlementInvalidVersion,
    #[msg("Market is not RESOLVED")]
    NotResolved,
    #[msg("Frozen winner supply or position shares are invalid")]
    ClaimRejected,
    #[msg("Claim would exceed the frozen reserve")]
    ClaimExceedsReserve,
    #[msg("Claim would exceed accrued cashback")]
    ClaimExceedsCashback,

    // TreasuryError: stable codes starting at 6700.
    #[msg("Treasury withdrawal requires a resolved market")]
    TreasuryNotResolved = 700,
    #[msg("Signer is not the current Config admin")]
    UnauthorizedTreasuryAdmin,
    #[msg("Withdrawal exceeds the fee remaining after accrued liabilities")]
    ExceedsAvailable,
    #[msg("Treasury arithmetic or event counter overflow")]
    TreasuryCounterOverflow,
    #[msg("Destination is not the current Config treasury token account")]
    InvalidTreasuryDestination,
    #[msg("Market vault mint is not Config USDC")]
    TreasuryInvalidVaultMint,
    #[msg("Market vault authority is not Market")]
    TreasuryInvalidVaultAuthority,
    #[msg("Account version is unsupported")]
    TreasuryInvalidVersion,
    #[msg("Market vault cannot receive its own withdrawal")]
    TreasurySelfDestination,

    // ReferralError: stable codes starting at 6800.
    #[msg("Referral sweep requires a resolved market")]
    ReferralNotResolved = 800,
    #[msg("Referral accrual was already swept")]
    ReferralAlreadySwept,
    #[msg("Referral accrual does not match market and referrer")]
    ReferralInvalidAccrual,
    #[msg("Referrer ledger does not match referrer")]
    ReferralInvalidLedger,
    #[msg("Referral account version is unsupported")]
    ReferralInvalidVersion,
    #[msg("Referral arithmetic or event counter overflow")]
    ReferralCounterOverflow,
    #[msg("Market vault mint is not Config USDC")]
    ReferralInvalidVaultMint,
    #[msg("Market vault authority is not Market")]
    ReferralInvalidVaultAuthority,
    #[msg("ReferralVault does not match Config")]
    ReferralInvalidReferralVault,
    #[msg("ReferralVault mint is not Config USDC")]
    ReferralInvalidReferralVaultMint,
    #[msg("ReferralVault authority is not Config")]
    ReferralInvalidReferralVaultAuthority,
    #[msg("Market vault cannot receive its own referral sweep")]
    ReferralSelfDestination,
    #[msg("Referral sweep exceeds market accrued referrals")]
    ReferralExceedsAccrued,
    #[msg("Referral account bump is not canonical")]
    ReferralInvalidBump,

    // ClaimError: stable codes starting at 6900.
    #[msg("Referral claim amount is below 10 USDC")]
    ClaimBelowMinimum = 900,
    #[msg("Referral claim exceeds the referrer's unpaid balance")]
    ClaimExceedsBalance,
    #[msg("Referral claim arithmetic or event counter overflow")]
    ClaimCounterOverflow,
    #[msg("Referral recipient mint is not Config USDC")]
    ClaimInvalidRecipientMint,
    #[msg("ReferralVault cannot receive its own claim")]
    ClaimRecipientIsReferralVault,
    #[msg("Account version is unsupported")]
    ClaimInvalidVersion,
    #[msg("Referrer ledger does not belong to signer")]
    ClaimInvalidLedger,
    #[msg("ReferralVault differs from Config")]
    ClaimInvalidReferralVault,
    #[msg("ReferralVault mint is not Config USDC")]
    ClaimInvalidVaultMint,
    #[msg("ReferralVault authority is not Config")]
    ClaimInvalidVaultAuthority,

    // LateBonusError: stable codes starting at 7000.
    #[msg("Market does not use the late-buyer bonus")]
    BonusNotEnabled = 1000,
    #[msg("Market already uses the late-buyer bonus")]
    BonusAlreadyEnabled,
    #[msg("The late-buyer bonus can only be enabled before the first buy")]
    BonusHasBuys,
    #[msg("Late-buyer bonus fields are malformed")]
    BonusInvalidLayout,
    #[msg("Bonus scalars are not final yet")]
    BonusNotFinal,
    #[msg("Bonus scalars are already final")]
    BonusAlreadyFinal,
    #[msg("A winning position of a bonus market claims with its records")]
    BonusRecordsRequired,
    #[msg("The deadline for this bonus path has not passed")]
    BonusTooEarly,
    #[msg("Pass or cursor differs from the expected level, count or owner")]
    BonusPassMismatch,
    #[msg("More records than counted buys")]
    BonusTooManyRecords,
    #[msg("Records do not match the stored chain")]
    BonusChainMismatch,
    #[msg("Record names more shares than the winning supply")]
    BonusInvalidRecord,
    #[msg("Bonuses at this level exceed the pot")]
    BonusLamTooHigh,
    #[msg("A higher level would still fit the pot")]
    BonusLamNotTight,
    #[msg("Bonus arithmetic or event counter overflow")]
    BonusOverflow,
}

#[cfg(test)]
mod schema_tests {
    use super::*;
    use anchor_lang::Space;
    use events::{GlobalEnvelope, MarketEnvelope};
    use state::{
        ActiveSlot, BonusPass, ClaimCursor, Config, Market, Outcome, Position, ReferralAccrual,
        ReferrerLedger,
    };

    fn account_data_len<T: AccountSerialize>(account: &T) -> usize {
        let mut bytes = Vec::new();
        account
            .try_serialize(&mut bytes)
            .expect("account serializes");
        bytes.len()
    }

    // inventory: positive
    #[test]
    fn account_sizes_match_contract() {
        assert_eq!(Outcome::INIT_SPACE, 40);
        assert_eq!(Config::INIT_SPACE, 403);
        assert_eq!(Market::INIT_SPACE, 784);
        assert_eq!(ActiveSlot::INIT_SPACE, 98);
        assert_eq!(Position::INIT_SPACE, 311);
        assert_eq!(ReferralAccrual::INIT_SPACE, 139);
        assert_eq!(ReferrerLedger::INIT_SPACE, 218);

        assert_eq!(account_data_len(&Config::default()), 8 + 403);
        assert_eq!(account_data_len(&Market::default()), 8 + 784);
        assert_eq!(account_data_len(&ActiveSlot::default()), 8 + 98);
        assert_eq!(account_data_len(&Position::default()), 8 + 311);
        assert_eq!(account_data_len(&ReferralAccrual::default()), 8 + 139);
        assert_eq!(account_data_len(&ReferrerLedger::default()), 8 + 218);
        assert_eq!(BonusPass::INIT_SPACE, 234);
        assert_eq!(ClaimCursor::INIT_SPACE, 166);
        assert_eq!(account_data_len(&BonusPass::default()), 8 + 234);
        assert_eq!(account_data_len(&ClaimCursor::default()), 8 + 166);
    }

    #[test]
    fn schema_seed_domain_and_le_vectors() {
        use state::{identity, seeds, status, void_reason, ACCOUNT_VERSION};

        assert_eq!(ACCOUNT_VERSION, 1);
        assert_eq!(seeds::CONFIG, b"config");
        assert_eq!(seeds::MARKET, b"market");
        assert_eq!(seeds::ACTIVE_SLOT, b"slot");
        assert_eq!(seeds::VAULT, b"vault");
        assert_eq!(seeds::POSITION, b"position");
        assert_eq!(seeds::REFERRAL_ACCRUAL, b"ref");
        assert_eq!(seeds::REFERRER_LEDGER, b"ledger");
        assert_eq!(seeds::REFERRAL_VAULT, b"ref_vault");
        assert_eq!(seeds::PAYOUT_POLICY, b"payout_policy");
        assert_eq!(seeds::BONUS_PASS, b"bonus_pass");
        assert_eq!(seeds::CLAIM_CURSOR, b"claim_cursor");
        assert_eq!(identity::MARKET_ID_DOMAIN, b"flashpoint:market:v1");
        assert_eq!(identity::QUESTION_KEY_DOMAIN, b"flashpoint:qkey:v1");
        assert_eq!(identity::TERMS_HASH_DOMAIN, b"flashpoint:terms:v1");
        assert_eq!(status::OPEN, 0);
        assert_eq!(status::PAUSED, 1);
        assert_eq!(status::RESOLVED, 2);
        assert_eq!(status::VOID, 3);
        assert_eq!(void_reason::WINNER_NO_SHARES, 1);
        assert_eq!(void_reason::FALSE_PREMISE, 2);
        assert_eq!(void_reason::EPISODE_CANCELLED, 3);
        assert_eq!(void_reason::UNRESOLVABLE, 4);

        let slot = identity::active_slot_seed_components(1, 0x0102_0304_0506_0708, 0x1234);
        assert_eq!(slot.0, [1]);
        assert_eq!(slot.1, [8, 7, 6, 5, 4, 3, 2, 1]);
        assert_eq!(slot.2, [0x34, 0x12]);
    }

    #[test]
    fn event_envelopes_match_contract() {
        fn serialize<T: AnchorSerialize>(event: &T) -> Vec<u8> {
            let mut bytes = Vec::new();
            event.serialize(&mut bytes).expect("event serializes");
            bytes
        }

        let market = MarketEnvelope {
            schema_version: events::SCHEMA_VERSION,
            market: Pubkey::default(),
            event_seq: 1,
            slot: 2,
            unix_ts: -3,
        };
        let global = GlobalEnvelope {
            schema_version: events::SCHEMA_VERSION,
            subject: Pubkey::default(),
            subject_seq: 1,
            slot: 2,
            unix_ts: -3,
        };
        assert_eq!(events::SCHEMA_VERSION, 1);
        let market_bytes = serialize(&market);
        let global_bytes = serialize(&global);
        assert_eq!(market_bytes.len(), 57);
        assert_eq!(global_bytes.len(), 57);
        assert_eq!(market_bytes[41..49], 2_u64.to_le_bytes());
        assert_eq!(global_bytes[49..57], (-3_i64).to_le_bytes());
    }

    // inventory: positive
    #[test]
    fn error_codes_stable() {
        use buy::BuyError;
        use instructions::{config::ConfigError, create::CreateError, open::OpenError};
        use late_bonus::LateBonusError;
        use lifecycle::{LifecycleError, SettlementError};
        use referral_claim::ClaimError;
        use referral_sweep::ReferralError;
        use treasury::TreasuryError;

        let code: u32 = MarketError::ForeignProgramData.into();
        assert_eq!(code, 6000);
        let code: u32 = MarketError::WrongUpgradeAuthority.into();
        assert_eq!(code, 6001);
        let code: u32 = ConfigError::InvalidUsdcDecimals.into();
        assert_eq!(code, 6100);
        let code: u32 = ConfigError::InvalidConfigVersion.into();
        assert_eq!(code, 6107);
        let code: u32 = CreateError::UnauthorizedCreator.into();
        assert_eq!(code, 6200);
        let code: u32 = OpenError::InvalidOwner.into();
        assert_eq!(code, 6300);
        let code: u32 = BuyError::NotOpen.into();
        assert_eq!(code, 6400);
        let code: u32 = LifecycleError::InvalidStatus.into();
        assert_eq!(code, 6500);
        let code: u32 = LifecycleError::UnauthorizedPauser.into();
        assert_eq!(code, 6506);
        let code: u32 = LifecycleError::UnauthorizedResolver.into();
        assert_eq!(code, 6507);
        let code: u32 = LifecycleError::InvalidResolveOutcome.into();
        assert_eq!(code, 6509);
        let code: u32 = SettlementError::NotVoid.into();
        assert_eq!(code, 6600);
        let code: u32 = SettlementError::AlreadySettled.into();
        assert_eq!(code, 6601);
        let code: u32 = SettlementError::NotResolved.into();
        assert_eq!(code, 6609);
        let code: u32 = SettlementError::ClaimRejected.into();
        assert_eq!(code, 6610);
        let code: u32 = TreasuryError::NotResolved.into();
        assert_eq!(code, 6700);
        let code: u32 = TreasuryError::UnauthorizedAdmin.into();
        assert_eq!(code, 6701);
        let code: u32 = TreasuryError::ExceedsAvailable.into();
        assert_eq!(code, 6702);
        let code: u32 = TreasuryError::InvalidDestination.into();
        assert_eq!(code, 6704);
        let code: u32 = ReferralError::NotResolved.into();
        assert_eq!(code, 6800);
        let code: u32 = ReferralError::AlreadySwept.into();
        assert_eq!(code, 6801);
        let code: u32 = ReferralError::InvalidAccrual.into();
        assert_eq!(code, 6802);
        let code: u32 = ReferralError::InvalidLedger.into();
        assert_eq!(code, 6803);
        let code: u32 = ReferralError::ExceedsAccrued.into();
        assert_eq!(code, 6812);
        let code: u32 = ReferralError::InvalidBump.into();
        assert_eq!(code, 6813);
        let code: u32 = ClaimError::BelowMinimum.into();
        assert_eq!(code, 6900);
        let code: u32 = ClaimError::ExceedsBalance.into();
        assert_eq!(code, 6901);
        let code: u32 = ClaimError::InvalidRecipientMint.into();
        assert_eq!(code, 6903);
        let code: u32 = ClaimError::RecipientIsReferralVault.into();
        assert_eq!(code, 6904);
        let code: u32 = LateBonusError::NotEnabled.into();
        assert_eq!(code, 7000);
        let code: u32 = LateBonusError::RecordsRequired.into();
        assert_eq!(code, 7006);
        let code: u32 = LateBonusError::ChainMismatch.into();
        assert_eq!(code, 7010);
        let code: u32 = LateBonusError::Overflow.into();
        assert_eq!(code, 7014);
    }
}
