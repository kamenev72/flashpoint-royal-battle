use anchor_lang::prelude::*;

// First event ABI; increments require an explicit schema migration.
pub const SCHEMA_VERSION: u8 = 1;

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy)]
pub struct MarketEnvelope {
    pub schema_version: u8,
    pub market: Pubkey,
    pub event_seq: u64,
    pub slot: u64,
    pub unix_ts: i64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy)]
pub struct GlobalEnvelope {
    pub schema_version: u8,
    pub subject: Pubkey,
    pub subject_seq: u64,
    pub slot: u64,
    pub unix_ts: i64,
}

#[event]
pub struct ConfigChanged {
    pub envelope: GlobalEnvelope,
}

#[event]
pub struct MarketCreated {
    pub envelope: MarketEnvelope,
    pub market_id: [u8; 32],
    pub source_id: u8,
    pub fixture_id: u64,
    pub k: u8,
    pub template_id: u16,
    pub template_version: u16,
    pub question_key: [u8; 32],
    pub birth_ref: [u8; 32],
    pub terms_hash: [u8; 32],
    pub admission_deadline_slot: u64,
}

#[event]
pub struct Paused {
    pub envelope: MarketEnvelope,
}

#[event]
pub struct Resumed {
    pub envelope: MarketEnvelope,
    pub new_epoch: u32,
}

#[event]
pub struct AdmissionExtended {
    pub envelope: MarketEnvelope,
    pub slot: u64,
}

#[event]
pub struct Bought {
    pub envelope: MarketEnvelope,
    pub authority: Pubkey,
    pub outcome: u8,
    pub gross: u64,
    pub fee: u64,
    pub net: u64,
    pub shares: u128,
    pub cashback: u64,
    pub referrer: Option<Pubkey>,
    pub referral_amount: u64,
    pub epoch: u32,
    pub client_intent_id: [u8; 16],
    pub post_r: u64,
    pub post_s: u128,
    pub post_p: u128,
}

#[event]
pub struct Voided {
    pub envelope: MarketEnvelope,
    pub reason: u8,
    pub resolution_ref: [u8; 32],
}

#[event]
pub struct Resolved {
    pub envelope: MarketEnvelope,
    pub outcome: u8,
    pub r_final: u64,
    pub s_winner: u128,
    pub resolution_ref: [u8; 32],
}

#[event]
pub struct TreasuryWithdrawn {
    pub envelope: MarketEnvelope,
    pub destination: Pubkey,
    pub amount: u64,
}

#[event]
pub struct ReferralSwept {
    pub envelope: MarketEnvelope,
    pub referrer: Pubkey,
    pub amount: u64,
}

#[event]
pub struct ReferralClaimed {
    pub envelope: GlobalEnvelope,
    pub referrer: Pubkey,
    pub recipient: Pubkey,
    pub amount: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq)]
pub enum SettlementKind {
    Win,
    CashbackOnly,
    Refund,
}

#[event]
pub struct Settled {
    pub envelope: MarketEnvelope,
    pub kind: SettlementKind,
    pub authority: Pubkey,
    pub destination: Pubkey,
    pub winnings: u64,
    pub cashback: u64,
    pub refund: u64,
}

#[event]
pub struct LateBonusEnabled {
    pub envelope: MarketEnvelope,
    pub rule: u8,
}

#[event]
pub struct BonusBatchApplied {
    pub envelope: MarketEnvelope,
    pub pass: Pubkey,
    pub cranker: Pubkey,
    pub lam: u128,
    pub count: u64,
    pub finalized: bool,
    pub tau: u128,
    pub k: u128,
}

#[event]
pub struct BonusPassClosed {
    pub envelope: MarketEnvelope,
    pub pass: Pubkey,
    pub cranker: Pubkey,
}

#[event]
pub struct BonusFallback {
    pub envelope: MarketEnvelope,
}

#[event]
pub struct ClaimCursorFed {
    pub envelope: MarketEnvelope,
    pub cursor: Pubkey,
    pub authority: Pubkey,
    pub count: u32,
}

#[event]
pub struct ClaimCursorClosed {
    pub envelope: MarketEnvelope,
    pub cursor: Pubkey,
    pub authority: Pubkey,
}
