// Quote-only research math. No accounts, transfers, or settlement state.
pub const Q: u128 = 1u128 << 64;
pub const C: u128 = 39_886_982_613_425_607_232;
pub const ALPHA_QUARTER: u128 = Q / 4;
const LN2: i128 = 12_786_308_645_202_655_659;

// `uint` 0.9.5 generates pre-1.96 idioms. Keep its lint allowance inside
// this module so handwritten quote arithmetic remains Clippy checked.
mod wide {
    #![allow(clippy::all)]
    uint::construct_uint! {
        pub struct U256(4);
    }
}
use wide::U256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Input,
    Range,
    ZeroOutput,
}

#[derive(Debug, Clone, Copy)]
pub struct QuoteInput {
    pub total_micro: u64,
    pub own_micro: u64,
    pub supply_q64: u128,
    pub price_q64: u128,
    pub net_micro: u64,
    pub alpha_q64: u128,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quote {
    pub quantity_q64: u128,
    pub price_q64: u128,
    pub branch: u64,
}

fn narrow(value: U256) -> Result<u128, Error> {
    if value.bits() > 128 {
        Err(Error::Range)
    } else {
        Ok(value.low_u128())
    }
}

fn add(a: u128, b: u128) -> Result<u128, Error> {
    a.checked_add(b).ok_or(Error::Range)
}

// All products of two u128 operands fit U256; every public fixed-point
// result is checked before narrowing back to u128.
fn mul(a: u128, b: u128) -> Result<u128, Error> {
    if let Some(product) = a.checked_mul(b) {
        return Ok(product / Q);
    }
    narrow((U256::from(a) * U256::from(b)) >> 64)
}

fn div(a: u128, b: u128) -> Result<u128, Error> {
    if b == 0 {
        return Err(Error::Input);
    }
    if let Some(numerator) = a.checked_mul(Q) {
        return Ok(numerator / b);
    }
    let whole = a / b;
    let remainder = a % b;
    let integer_part = whole.checked_mul(Q).ok_or(Error::Range)?;
    let fractional_part = if let Some(numerator) = remainder.checked_mul(Q) {
        numerator / b
    } else {
        narrow((U256::from(remainder) << 64) / U256::from(b))?
    };
    add(integer_part, fractional_part)
}

fn mul_div(a: u128, b: u128, denominator: u128) -> Result<u128, Error> {
    if denominator == 0 {
        return Err(Error::Input);
    }
    if let Some(product) = a.checked_mul(b) {
        return Ok(product / denominator);
    }
    narrow(U256::from(a) * U256::from(b) / U256::from(denominator))
}

fn money(micro: u128) -> Result<u128, Error> {
    mul_div(micro, Q, 1_000_000)
}

fn signed_mul(a: i128, b: i128) -> Result<i128, Error> {
    let product = mul(a.unsigned_abs(), b.unsigned_abs())?;
    let magnitude = i128::try_from(product).map_err(|_| Error::Range)?;
    Ok(if (a < 0) != (b < 0) {
        -magnitude
    } else {
        magnitude
    })
}

fn log(mut value: u128) -> Result<i128, Error> {
    if value == 0 {
        return Err(Error::Input);
    }
    let mut exponent = 0i128;
    while value >= 2 * Q {
        value /= 2;
        exponent += 1;
    }
    while value < Q {
        value *= 2;
        exponent -= 1;
    }
    let y = div(value - Q, value + Q)?;
    let y2 = mul(y, y)?;
    let mut term = y;
    let mut sum = y;
    for j in 1..=22 {
        term = mul(term, y2)?;
        if term == 0 {
            break;
        }
        sum = add(sum, term / (2 * j + 1))?;
    }
    let base = i128::try_from(2 * sum).map_err(|_| Error::Range)?;
    base.checked_add(exponent * LN2).ok_or(Error::Range)
}

fn expm1_small(x: i128) -> Result<i128, Error> {
    let mut term = x;
    let mut sum = x;
    for j in 2..=28 {
        term = signed_mul(term, x)? / j;
        if term == 0 {
            break;
        }
        sum = sum.checked_add(term).ok_or(Error::Range)?;
    }
    Ok(sum)
}

fn exp(x: i128) -> Result<u128, Error> {
    let exponent = x / LN2;
    let remainder = x - exponent * LN2;
    let base = (Q as i128)
        .checked_add(expm1_small(remainder)?)
        .ok_or(Error::Range)?;
    if base <= 0 {
        return Err(Error::Range);
    }
    if exponent >= 0 {
        let shift = u32::try_from(exponent).map_err(|_| Error::Range)?;
        if shift >= 256 || U256::from(base as u128).bits() + shift as usize > 128 {
            return Err(Error::Range);
        }
        narrow(U256::from(base as u128) << shift)
    } else {
        let shift = u32::try_from(-exponent).map_err(|_| Error::Range)?;
        if shift >= 128 {
            return Err(Error::Range);
        }
        let result = (base as u128) >> shift;
        if result == 0 {
            Err(Error::Range)
        } else {
            Ok(result)
        }
    }
}

// Integral of 1 / p(u), using the power series where x/z is small. This
// retains sub-micro share increments without subtracting nearly equal powers.
fn small_trade_quantity(x: u128, p: u128, t: u128, gamma: u128) -> Result<u128, Error> {
    let mut term = Q;
    let mut factor = Q as i128;
    for n in 1..=16u128 {
        let rising = add(gamma, (n - 1) * Q)?;
        term = mul(term, mul(rising, t)?)? / (n + 1);
        if term == 0 {
            break;
        }
        let signed = i128::try_from(term).map_err(|_| Error::Range)?;
        factor = if n % 2 == 0 {
            factor.checked_add(signed)
        } else {
            factor.checked_sub(signed)
        }
        .ok_or(Error::Range)?;
    }
    if factor <= 0 {
        return Err(Error::Range);
    }
    mul(div(x, p)?, factor as u128)
}

fn small_exponent_factor(log_ratio: i128, exponent: i128) -> Result<u128, Error> {
    let el = signed_mul(exponent, log_ratio)?;
    let mut term = log_ratio;
    let mut sum = log_ratio;
    for n in 1..=18 {
        term = signed_mul(term, el)? / (n + 1);
        if term == 0 {
            break;
        }
        sum = sum.checked_add(term).ok_or(Error::Range)?;
    }
    u128::try_from(sum).map_err(|_| Error::Range)
}

fn flow(total: u128, own: u128, p: u128, x: u128, alpha: u128) -> Result<(u128, u128), Error> {
    if x == 0 {
        return Ok((0, p));
    }
    let a = div(alpha, C)?;
    let k = add(Q, a)?;
    let z = add(mul(a, total)?, own)?;
    if z == 0 {
        return Err(Error::Range);
    }
    let gamma = div(2 * Q, k)?;
    let t = div(mul(k, x)?, z)?;
    let log_ratio = log(add(Q, t)?)?;
    let quantity = if t < Q / 16 {
        small_trade_quantity(x, p, t, gamma)?
    } else {
        let exponent = Q as i128 - gamma as i128;
        let factor = if signed_mul(exponent, log_ratio)?.unsigned_abs() < Q / 16 {
            small_exponent_factor(log_ratio, exponent)?
        } else {
            let powered =
                i128::try_from(exp(signed_mul(exponent, log_ratio)?)?).map_err(|_| Error::Range)?;
            let em = powered - Q as i128;
            div(em.unsigned_abs(), exponent.unsigned_abs())?
        };
        mul(div(div(z, p)?, k)?, factor)?
    };
    let new_price = mul(p, exp(signed_mul(gamma as i128, log_ratio)?)?)?;
    Ok((quantity, new_price))
}

fn above_cap(total: u128, supply: u128, q: u128, p: u128, x: u128) -> Result<bool, Error> {
    let shares = add(supply, q)?;
    let reserves = add(total, x)?;
    Ok(U256::from(p) * U256::from(shares) > (U256::from(reserves) << 64))
}

fn root_quote(
    total: u128,
    own: u128,
    supply: u128,
    p: u128,
    x: u128,
    alpha: u128,
) -> Result<(Quote, u8), Error> {
    let (full_q, full_p) = match flow(total, own, p, x, alpha) {
        Ok(result) => result,
        Err(Error::Range) => (0, 0),
        Err(error) => return Err(error),
    };
    if full_p != 0 && !above_cap(total, supply, full_q, full_p, x)? {
        if full_q == 0 {
            return Err(Error::ZeroOutput);
        }
        return Ok((
            Quote {
                quantity_q64: full_q,
                price_q64: full_p,
                branch: 2,
            },
            0,
        ));
    }
    // A full-range curve quote can overflow at a distant price. It is only
    // needed up to the first cap intersection, so search within [0, x].
    let mut lo = 0;
    let mut hi = x;
    let mut mid = x.min(total.max(money(1)?));
    let a = div(alpha, C)?;
    let mut converged = false;
    let mut iterations = 0_u8;
    let mut last_flow = None;
    for iteration in 1..=24 {
        iterations = iteration;
        let (qm, pm) = match flow(total, own, p, mid, alpha) {
            Ok(value) => value,
            Err(Error::Range) => {
                hi = mid;
                mid = lo + (hi - lo) / 2;
                continue;
            }
            Err(error) => return Err(error),
        };
        last_flow = Some((qm, pm));
        let lhs = mul(pm, add(supply, qm)?)?;
        let rhs = add(total, mid)?;
        let gap = lhs.abs_diff(rhs);
        // A fixed USD residual alone becomes smaller than the Q64 log/exp
        // noise at large reserves: Newton then bisects a numerical jump.
        // Keep the existing absolute bound and allow a 2^-48 relative
        // residual. This is a solver tolerance, NOT a payout error bound.
        // At the exact intersection both the continued quantity and cap
        // are stationary with respect to the cut, so cut error enters at
        // second order. Independent Decimal and SBF stress check the result.
        let tolerance = (Q / 10_000_000_000).max(rhs >> 48);
        if gap <= tolerance || hi - lo <= 4 {
            converged = true;
            break;
        }
        if lhs <= rhs {
            lo = mid;
        } else {
            hi = mid;
        }
        let z = add(mul(a, rhs)?, add(own, mid)?)?;
        let step = mul(div(gap, add(lhs, lhs)?)?, z)?;
        let proposal = if lhs > rhs {
            mid.saturating_sub(step)
        } else {
            mid.saturating_add(step)
        };
        // F is strictly increasing here. Accept any strictly interior Newton
        // step; rejecting a useful near-root step forces costly bisection.
        mid = if step > 0 && proposal > lo && proposal < hi && proposal != mid {
            proposal
        } else {
            lo + (hi - lo) / 2
        };
    }
    if !converged {
        return Err(Error::Range);
    }
    // The converged iteration already computed flow at this exact cut.
    let (q_at_cap, _) = last_flow.ok_or(Error::Range)?;
    let cap = div(add(total, mid)?, add(supply, q_at_cap)?)?;
    if cap == 0 {
        return Err(Error::Range);
    }
    let remainder = x.checked_sub(mid).ok_or(Error::Range)?;
    let quantity = add(q_at_cap, div(remainder, cap)?)?;
    if quantity == 0 {
        return Err(Error::ZeroOutput);
    }
    Ok((
        Quote {
            quantity_q64: quantity,
            price_q64: cap,
            branch: 3,
        },
        iterations,
    ))
}

pub fn quote(input: QuoteInput) -> Result<Quote, Error> {
    quote_with_iterations(input).map(|(result, _)| result)
}

/// Native diagnostic count of crossing-loop iterations. The on-chain quote
/// uses the same implementation and discards this value.
pub fn quote_with_iterations(input: QuoteInput) -> Result<(Quote, u8), Error> {
    let QuoteInput {
        total_micro,
        own_micro,
        supply_q64,
        price_q64,
        net_micro,
        alpha_q64,
    } = input;
    if own_micro > total_micro || net_micro == 0 || alpha_q64 == 0 || price_q64 == 0 {
        return Err(Error::Input);
    }
    if total_micro == 0 {
        if own_micro != 0 || supply_q64 != 0 || price_q64 != Q / 2 {
            return Err(Error::Input);
        }
        let quantity = mul_div(net_micro as u128, 2 * Q, 1_000_000)?;
        if quantity == 0 {
            return Err(Error::ZeroOutput);
        }
        return Ok((
            Quote {
                quantity_q64: quantity,
                price_q64: Q / 2,
                branch: 0,
            },
            0,
        ));
    }
    if supply_q64 > 0 {
        // Exact rational R/S and cap admission; no Q64 reserve conversion
        // occurs before this branch.
        let numerator = U256::from(total_micro) << 128;
        let denominator = U256::from(supply_q64) * U256::from(1_000_000u64);
        let cap_floor = numerator / denominator;
        // The ledger price and the rational cap are both represented at Q64;
        // their sub-tick difference is not a distinct admissible price.
        let capped = U256::from(price_q64) >= cap_floor;
        if capped {
            let cap = narrow(cap_floor)?;
            let quantity = mul_div(net_micro as u128, supply_q64, total_micro as u128)?;
            if cap == 0 {
                return Err(Error::Range);
            }
            if quantity == 0 {
                return Err(Error::ZeroOutput);
            }
            return Ok((
                Quote {
                    quantity_q64: quantity,
                    price_q64: cap,
                    branch: 1,
                },
                0,
            ));
        }
    }
    let total = money(total_micro as u128)?;
    let own = money(own_micro as u128)?;
    let x = money(net_micro as u128)?;
    root_quote(total, own, supply_q64, price_q64, x, alpha_q64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(
        total_micro: u64,
        own_micro: u64,
        supply_q64: u128,
        price_q64: u128,
        net_micro: u64,
        alpha_q64: u128,
    ) -> QuoteInput {
        QuoteInput {
            total_micro,
            own_micro,
            supply_q64,
            price_q64,
            net_micro,
            alpha_q64,
        }
    }

    #[test]
    fn bootstrap_uses_half_dollar_without_minimum_liquidity() {
        let got = quote(input(0, 0, 0, Q / 2, 9_800_000, ALPHA_QUARTER)).unwrap();
        assert_eq!(got.branch, 0);
        assert_eq!(got.quantity_q64, 98 * Q / 5);
        assert_eq!(got.price_q64, Q / 2);
    }

    #[test]
    fn capped_branch_awards_exact_full_precision_share_ratio() {
        let supply = 98 * Q / 5;
        let got = quote(input(9_800_000, 9_800_000, supply, Q / 2, 2, ALPHA_QUARTER)).unwrap();
        assert_eq!(got.branch, 1);
        assert_eq!(got.quantity_q64, 2 * supply / 9_800_000);
        assert_eq!(got.price_q64, Q / 2);
    }

    #[test]
    fn new_outcome_crosses_moving_cap_without_floor() {
        let got = quote(input(9_800_000, 0, 0, Q / 2, 49_000_000, ALPHA_QUARTER)).unwrap();
        let expected_q = 7_857_826_575_684_974u128 * Q / 1_000_000_000_000_000;
        let expected_p = 7_482_985_203_815_644u128 * Q / 1_000_000_000_000_000;
        assert_eq!(got.branch, 3);
        assert!(got.quantity_q64.abs_diff(expected_q) < Q / 1_000_000);
        assert!(got.price_q64.abs_diff(expected_p) < Q / 1_000_000);
    }

    #[test]
    fn sparse_outcome_retains_fractional_shares() {
        let supply = 9_800u128 * Q / 1_000_000_000;
        let got = quote(input(
            59_365_623_947_638,
            5,
            supply,
            2_147_484_169u128 << 32,
            2,
            Q / 2,
        ))
        .unwrap();
        // Independent Decimal(100) curve integration at the exact Q64 state:
        // the earlier 9-decimal share wire lost ~$3,052 of immediate claim.
        assert!(got.quantity_q64.abs_diff(73_786_958_393_408) <= 1);
        assert!(got.price_q64.abs_diff(9_223_374_274_535_424_572) <= 2);
        assert_eq!(got.branch, 2);
    }

    #[test]
    fn malformed_state_is_typed_error() {
        assert_eq!(
            quote(input(0, 1, 0, Q / 2, 1, ALPHA_QUARTER)).unwrap_err(),
            Error::Input
        );
        assert_eq!(
            quote(input(1, 2, Q, Q / 2, 1, ALPHA_QUARTER)).unwrap_err(),
            Error::Input
        );
        assert_eq!(
            quote(input(0, 0, 0, Q / 3, 1, ALPHA_QUARTER)).unwrap_err(),
            Error::Input
        );
        assert_eq!(
            quote(input(1, 0, 0, Q / 2, 0, ALPHA_QUARTER)).unwrap_err(),
            Error::Input
        );
        assert_eq!(
            quote(input(1, 0, 0, Q / 2, 1, 0)).unwrap_err(),
            Error::Input
        );
    }

    #[test]
    fn hundred_million_reserve_accepts_micro_buy_at_comparison_alphas() {
        for alpha in [ALPHA_QUARTER, Q / 2, 5 * Q] {
            let got = quote(input(100_000_000_000_000, 1, Q, Q / 2, 1, alpha)).unwrap();
            assert_eq!(got.branch, 2);
            assert!(got.quantity_q64 > 0);
            assert!(got.price_q64 >= Q / 2);
        }
    }

    #[test]
    fn large_buy_in_tiny_market_finds_cap_before_overflow() {
        let got = quote(input(1, 0, 0, Q / 2, 100_000_000_000_000, ALPHA_QUARTER)).unwrap();
        assert_eq!(got.branch, 3);
        assert!(got.quantity_q64 > 0);
    }

    #[test]
    fn large_pool_crossing_regression() {
        let got = quote(input(
            5_001_000_068_600_106,
            4_001_000_058_800_004,
            9_863_099_032_436_020_376_753_584_181,
            138_036_712_962_320_818_785,
            1_000_000_000_000_000,
            ALPHA_QUARTER,
        ))
        .unwrap();
        assert_eq!(got.branch, 3);
    }
}
