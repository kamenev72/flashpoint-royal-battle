#![no_std]
#![deny(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

// CP6 bounds the v13 crossing solver while preserving exact quote parity.
// Its comparison-only ALPHA_QUARTER constant remains private to the reference.
#[allow(
    dead_code,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]
mod core;

pub use core::{quote, quote_with_iterations, Error, Quote, QuoteInput, C, Q};

#[allow(clippy::manual_div_ceil, clippy::assign_op_pattern)]
mod payout_wide {
    // The frozen kernel's U256 is private, so claim arithmetic uses the same
    // pinned uint implementation without changing a byte of core.rs.
    // uint 0.9.5 expands to pre-1.96 idioms; keep those two style allowances
    // on its generated code, not on handwritten money arithmetic.
    uint::construct_uint! {
        pub struct U256(4);
    }
}

use payout_wide::U256;

/// The entire fee stays within gross, including the first micro-unit.
pub fn fee_ceil(gross: u64) -> (u64, u64) {
    let fee = gross.div_ceil(50);
    (fee, gross - fee)
}

/// Each valid referral allocation is 0.5% of gross, rounded down.
pub fn referral_part(gross: u64) -> u64 {
    gross / 200
}

/// Returns the floor of one winner's proportional reserve claim.
///
/// Aggregating shares before this call is the caller's responsibility.
pub fn claim_floor(reserve: u64, shares: u128, supply: u128) -> Result<u64, Error> {
    if supply == 0 || shares > supply {
        return Err(Error::Input);
    }
    let quotient = U256::from(reserve) * U256::from(shares) / U256::from(supply);
    let wide = u128::try_from(quotient).map_err(|_| Error::Range)?;
    u64::try_from(wide).map_err(|_| Error::Range)
}
