#![cfg_attr(not(feature = "host-tx"), no_std)]
#![forbid(unsafe_code)]

use anchor_lang::solana_program::instruction::Instruction;
use anchor_lang::{InstructionData, ToAccountMetas};

pub mod cu;
pub mod templates;

// Keep generated account decoding owned by the frozen on-chain ABI.
pub use flashpoint_market::{events, state};
// Rule-1 (FP-064) record, chain, reserved-byte codec and pass math, one owner.
pub use flashpoint_market::bonus;
#[cfg(feature = "host-tx")]
pub mod transaction;

// The program crate owns AC-3 identity and Anchor's generated wire ABI.
// Re-exporting both keeps client and on-chain derivation byte-identical.
pub use flashpoint_market::identity::{market_id, question_key, terms_hash};
pub use flashpoint_market::{
    accounts, instruction, CreateMarketArgs, InitAuthorities, MarketError, SetAuthoritiesArgs, ID,
};

/// Build the idempotent ledger open instruction. The payer alone signs.
pub fn open_referrer_ledger(account_keys: accounts::OpenReferrerLedger) -> Instruction {
    Instruction {
        program_id: ID,
        accounts: account_keys.to_account_metas(None),
        data: instruction::OpenReferrerLedger {}.data(),
    }
}

/// Build a permissionless referral sweep for one resolved market.
pub fn sweep_referral(account_keys: accounts::SweepReferral) -> Instruction {
    Instruction {
        program_id: ID,
        accounts: account_keys.to_account_metas(None),
        data: instruction::SweepReferral {}.data(),
    }
}

/// Build a signed claim for exactly `amount` micro-USDC to `recipient`.
/// The account keys include the owner signer and recipient token account.
pub fn claim_referral(account_keys: accounts::ClaimReferral, amount: u64) -> Instruction {
    Instruction {
        program_id: ID,
        accounts: account_keys.to_account_metas(None),
        data: instruction::ClaimReferral { amount }.data(),
    }
}

/// Most records one `bonus_batch` packet carries (FP-064, rule 1); the packet
/// test in `tests/bonus_builders.rs` proves the 1232-byte fit.
pub const BONUS_BATCH_RECORDS: usize = 27;
/// Most records one `settle_bonus` or `feed_claim_cursor` packet carries.
pub const BONUS_CLAIM_RECORDS: usize = 21;

fn program_instruction(metas: impl ToAccountMetas, data: impl InstructionData) -> Instruction {
    Instruction {
        program_id: ID,
        accounts: metas.to_account_metas(None),
        data: data.data(),
    }
}

/// Switch a market without buys to rule 1. The creator authority signs.
pub fn enable_late_bonus(account_keys: accounts::EnableLateBonus) -> Instruction {
    program_instruction(account_keys, instruction::EnableLateBonus {})
}

/// One crank batch of a resolved rule-1 market; any cranker signs and pays the
/// pass rent on the first batch (`expected_count = 0`).
pub fn bonus_batch(
    account_keys: accounts::BonusBatch,
    lam: u128,
    expected_count: u64,
    records: Vec<bonus::BuyRecord>,
) -> Instruction {
    program_instruction(
        account_keys,
        instruction::BonusBatch {
            lam,
            expected_count,
            records,
        },
    )
}

/// Close the cranker's own pass and take its rent back.
pub fn close_bonus_pass(account_keys: accounts::CloseBonusPass) -> Instruction {
    program_instruction(account_keys, instruction::CloseBonusPass {})
}

/// Set the status-quo scalars after the fallback delay; no signer.
pub fn bonus_fallback(account_keys: accounts::BonusFallbackAccounts) -> Instruction {
    program_instruction(account_keys, instruction::BonusFallback {})
}

/// Add records to the position's claim cursor; the position authority signs.
pub fn feed_claim_cursor(
    account_keys: accounts::FeedClaimCursor,
    expected_count: u32,
    records: Vec<bonus::BuyRecord>,
) -> Instruction {
    program_instruction(
        account_keys,
        instruction::FeedClaimCursor {
            expected_count,
            records,
        },
    )
}

/// Close the position's claim cursor and take its rent back.
pub fn close_claim_cursor(account_keys: accounts::CloseClaimCursor) -> Instruction {
    program_instruction(account_keys, instruction::CloseClaimCursor {})
}

/// Settle a rule-1 position with its records (after its cursor, if any).
pub fn settle_bonus(
    account_keys: accounts::SettleBonus,
    records: Vec<bonus::BuyRecord>,
) -> Instruction {
    program_instruction(account_keys, instruction::SettleBonus { records })
}

/// Settle a rule-1 position without records after the valve delay.
pub fn settle_bonus_valve(account_keys: accounts::SettlePosition) -> Instruction {
    program_instruction(account_keys, instruction::SettleBonusValve {})
}
