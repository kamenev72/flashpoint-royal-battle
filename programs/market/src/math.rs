#![deny(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

/// Keep the frozen v13 quote as a separate call in the market ELF.
#[inline(never)]
pub fn quote(
    input: curve_math::QuoteInput,
) -> core::result::Result<curve_math::Quote, curve_math::Error> {
    curve_math::quote(input)
}
