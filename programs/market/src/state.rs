use anchor_lang::prelude::*;

// This is the first on-chain account layout. A layout change needs a new version.
pub const ACCOUNT_VERSION: u8 = 1;
pub const K_MIN: u8 = 2;
pub const K_MAX: u8 = 8;
pub const USDC_DECIMALS: u8 = 6;
pub const REFERRER_MIN_CLAIM: u64 = 10_000_000;
pub const ALPHA_Q64: u128 = 2_u128 << 64;
pub const P0_Q64: u128 = 1_u128 << 63;

pub mod seeds {
    pub const CONFIG: &[u8] = b"config";
    pub const MARKET: &[u8] = b"market";
    pub const ACTIVE_SLOT: &[u8] = b"slot";
    pub const VAULT: &[u8] = b"vault";
    pub const POSITION: &[u8] = b"position";
    pub const REFERRAL_ACCRUAL: &[u8] = b"ref";
    pub const REFERRER_LEDGER: &[u8] = b"ledger";
    pub const REFERRAL_VAULT: &[u8] = b"ref_vault";
    pub const PAYOUT_POLICY: &[u8] = b"payout_policy";
    pub const BONUS_PASS: &[u8] = b"bonus_pass";
    pub const CLAIM_CURSOR: &[u8] = b"claim_cursor";
}

pub mod status {
    pub const OPEN: u8 = 0;
    pub const PAUSED: u8 = 1;
    pub const RESOLVED: u8 = 2;
    pub const VOID: u8 = 3;
}

pub mod void_reason {
    pub const NONE: u8 = 0;
    pub const WINNER_NO_SHARES: u8 = 1;
    pub const FALSE_PREMISE: u8 = 2;
    pub const EPISODE_CANCELLED: u8 = 3;
    pub const UNRESOLVABLE: u8 = 4;
}

pub mod identity {
    pub const MARKET_ID_DOMAIN: &[u8] = b"flashpoint:market:v1";
    pub const QUESTION_KEY_DOMAIN: &[u8] = b"flashpoint:qkey:v1";
    pub const TERMS_HASH_DOMAIN: &[u8] = b"flashpoint:terms:v1";

    // The active-slot identity omits template_version and birth_ref so a new
    // revision of the same question cannot create a concurrent market.
    pub fn active_slot_seed_components(
        source_id: u8,
        fixture_id: u64,
        template_id: u16,
    ) -> ([u8; 1], [u8; 8], [u8; 2]) {
        (
            [source_id],
            fixture_id.to_le_bytes(),
            template_id.to_le_bytes(),
        )
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, InitSpace)]
pub struct Outcome {
    pub r: u64,
    pub s: u128,
    pub p: u128,
}

#[account]
#[derive(InitSpace)]
pub struct Config {
    pub version: u8,
    pub bump: u8,
    pub admin: Pubkey,
    pub creator_authority: Pubkey,
    pub resolver_authority: Pubkey,
    pub pauser_authority: Pubkey,
    pub treasury_destination: Pubkey,
    pub usdc_mint: Pubkey,
    pub referral_vault: Pubkey,
    pub referral_vault_bump: u8,
    pub seq: u64,
    pub kora_payment_destination: Pubkey,
    pub max_network_fee_micro: u64,
    pub _reserved: [u8; 128],
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 0,
            bump: 0,
            admin: Pubkey::default(),
            creator_authority: Pubkey::default(),
            resolver_authority: Pubkey::default(),
            pauser_authority: Pubkey::default(),
            treasury_destination: Pubkey::default(),
            usdc_mint: Pubkey::default(),
            referral_vault: Pubkey::default(),
            referral_vault_bump: 0,
            seq: 0,
            kora_payment_destination: Pubkey::default(),
            max_network_fee_micro: 0,
            _reserved: [0; 128],
        }
    }
}

#[account]
#[derive(InitSpace)]
pub struct Market {
    pub version: u8,
    pub bump: u8,
    pub vault_bump: u8,
    pub market_id: [u8; 32],
    pub status: u8,
    pub epoch: u32,
    pub lifecycle_seq: u64,
    pub event_seq: u64,
    pub k: u8,
    pub alpha_q64: u128,
    pub outcomes: [Outcome; 8],
    pub reserve_r: u64,
    pub fee_locked: u64,
    pub total_gross: u64,
    pub cashback_accrued: u64,
    pub referral_accrued: u64,
    pub referral_swept: u64,
    pub treasury_withdrawn: u64,
    pub paid_winnings: u64,
    pub paid_cashback: u64,
    pub paid_refunds: u64,
    pub buy_count: u64,
    pub r_final: u64,
    pub s_winner: u128,
    pub winning_outcome: u8,
    pub void_reason: u8,
    pub source_id: u8,
    pub fixture_id: u64,
    pub template_id: u16,
    pub template_version: u16,
    pub question_key: [u8; 32],
    pub birth_ref: [u8; 32],
    pub terms_hash: [u8; 32],
    pub resolution_ref: [u8; 32],
    pub admission_deadline_slot: u64,
    pub _reserved: [u8; 128],
}

impl Default for Market {
    fn default() -> Self {
        Self {
            version: 0,
            bump: 0,
            vault_bump: 0,
            market_id: [0; 32],
            status: 0,
            epoch: 0,
            lifecycle_seq: 0,
            event_seq: 0,
            k: 0,
            alpha_q64: 0,
            outcomes: [Outcome::default(); 8],
            reserve_r: 0,
            fee_locked: 0,
            total_gross: 0,
            cashback_accrued: 0,
            referral_accrued: 0,
            referral_swept: 0,
            treasury_withdrawn: 0,
            paid_winnings: 0,
            paid_cashback: 0,
            paid_refunds: 0,
            buy_count: 0,
            r_final: 0,
            s_winner: 0,
            winning_outcome: 0,
            void_reason: 0,
            source_id: 0,
            fixture_id: 0,
            template_id: 0,
            template_version: 0,
            question_key: [0; 32],
            birth_ref: [0; 32],
            terms_hash: [0; 32],
            resolution_ref: [0; 32],
            admission_deadline_slot: 0,
            _reserved: [0; 128],
        }
    }
}

#[account]
#[derive(Default, InitSpace)]
pub struct ActiveSlot {
    pub version: u8,
    pub bump: u8,
    pub market: Pubkey,
    pub rent_refund_to: Pubkey,
    pub _reserved: [u8; 32],
}

#[account]
#[derive(InitSpace)]
pub struct Position {
    pub version: u8,
    pub bump: u8,
    pub market: Pubkey,
    pub authority: Pubkey,
    pub rent_refund_to: Pubkey,
    pub shares: [u128; 8],
    pub gross_paid: u64,
    pub cashback_accrued: u64,
    pub buy_count: u32,
    pub settled: bool,
    pub _reserved: [u8; 64],
}

impl Default for Position {
    fn default() -> Self {
        Self {
            version: 0,
            bump: 0,
            market: Pubkey::default(),
            authority: Pubkey::default(),
            rent_refund_to: Pubkey::default(),
            shares: [0; 8],
            gross_paid: 0,
            cashback_accrued: 0,
            buy_count: 0,
            settled: false,
            _reserved: [0; 64],
        }
    }
}

#[account]
#[derive(Default, InitSpace)]
pub struct ReferralAccrual {
    pub version: u8,
    pub bump: u8,
    pub market: Pubkey,
    pub referrer: Pubkey,
    pub amount: u64,
    pub swept: bool,
    pub rent_refund_to: Pubkey,
    pub _reserved: [u8; 32],
}

#[account]
#[derive(InitSpace)]
pub struct ReferrerLedger {
    pub version: u8,
    pub bump: u8,
    pub referrer: Pubkey,
    pub balance: u64,
    pub claimed_total: u64,
    pub seq: u64,
    pub rent_refund_to: Pubkey,
    pub auto_policy: [u8; 96],
    pub _reserved: [u8; 32],
}

impl Default for ReferrerLedger {
    fn default() -> Self {
        Self {
            version: 0,
            bump: 0,
            referrer: Pubkey::default(),
            balance: 0,
            claimed_total: 0,
            seq: 0,
            rent_refund_to: Pubkey::default(),
            auto_policy: [0; 96],
            _reserved: [0; 32],
        }
    }
}

/// One crank pass over a resolved rule-1 market's buy records (FP-064). Only its
/// cranker feeds or closes it; an abandoned or refused pass blocks nobody.
#[account]
#[derive(Default, InitSpace)]
pub struct BonusPass {
    pub version: u8,
    pub bump: u8,
    pub market: Pubkey,
    pub cranker: Pubkey,
    pub lam: u128,
    pub chain: [u8; 32],
    pub count: u64,
    pub profit: u128,
    pub need: u128,
    pub give: u128,
    pub give_hi: u128,
    pub give_max: u128,
    pub _reserved: [u8; 32],
}

/// A rule-1 claim whose records do not fit one transaction (FP-064). Only the
/// position authority feeds, uses or closes it.
#[account]
#[derive(Default, InitSpace)]
pub struct ClaimCursor {
    pub version: u8,
    pub bump: u8,
    pub position: Pubkey,
    pub authority: Pubkey,
    pub chain: [u8; 32],
    pub count: u32,
    pub adjustment: i128,
    pub winning_shares: u128,
    pub _reserved: [u8; 32],
}
