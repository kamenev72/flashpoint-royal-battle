use curve_math::{quote, Error, Quote, QuoteInput, Q};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

const ALPHA_QUARTER: u128 = Q / 4;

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

fn quoted(input: QuoteInput) -> Quote {
    quote(input).expect("synthetic reachable quote")
}

// inventory: positive
#[test]
fn bootstrap_continuity() {
    let first = quoted(input(0, 0, 0, Q / 2, 9_800_000, ALPHA_QUARTER));
    assert_eq!(first.branch, 0);
    assert_eq!(first.price_q64, Q / 2);
    for net in [1, 2, 49, 1_000_000] {
        let next = quoted(input(
            9_800_000,
            9_800_000,
            first.quantity_q64,
            first.price_q64,
            net,
            ALPHA_QUARTER,
        ));
        let same_slope_quantity = u128::from(net) * 2 * Q / 1_000_000;
        assert!(
            next.quantity_q64.abs_diff(same_slope_quantity) <= 1,
            "net={net}"
        );
        assert!(next.price_q64 + 2 >= first.price_q64, "net={net}");
    }
}

// inventory: positive
#[test]
fn cap_crossing_continuity() {
    let at = |net| quoted(input(9_800_000, 0, 0, Q / 2, net, ALPHA_QUARTER));
    let mut below = 1_u64;
    let mut above = 49_000_000_u64;
    assert_eq!(at(below).branch, 2);
    assert_eq!(at(above).branch, 3);
    while above - below > 1 {
        let middle = below + (above - below) / 2;
        if at(middle).branch == 2 {
            below = middle;
        } else {
            above = middle;
        }
    }
    let before = at(below);
    let after = at(above);
    let just_before = at(below - 1);
    let just_after = at(above + 1);
    assert_eq!(before.branch, 2);
    assert_eq!(after.branch, 3);
    assert_eq!(just_before.branch, 2);
    assert_eq!(just_after.branch, 3);
    // Each adjacent input differs by one micro-unit. The crossing increment
    // remains between the neighboring branch-local increments, with two Q64
    // ticks for rounding; a branch switch cannot create a separate jump.
    let q_before = before.quantity_q64 - just_before.quantity_q64;
    let q_cross = after.quantity_q64 - before.quantity_q64;
    let q_after = just_after.quantity_q64 - after.quantity_q64;
    assert!(q_before + 2 >= q_cross);
    assert!(q_cross + 2 >= q_after);

    let p_before = before.price_q64 - just_before.price_q64;
    let p_cross = after.price_q64 - before.price_q64;
    let p_after = just_after.price_q64 - after.price_q64;
    assert!(p_before + 2 >= p_cross);
    assert!(p_cross + 2 >= p_after);
}

#[test]
fn no_free_shares() {
    for state in [
        input(0, 0, 0, Q / 2, 0, ALPHA_QUARTER),
        input(9_800_000, 9_800_000, 98 * Q / 5, Q / 2, 0, ALPHA_QUARTER),
    ] {
        assert_eq!(quote(state), Err(Error::Input));
    }
    for net in [1, 2, 49, 1_000_000, 49_000_000] {
        let bought = quoted(input(9_800_000, 0, 0, Q / 2, net, ALPHA_QUARTER));
        assert!(bought.quantity_q64 > 0, "net={net}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct("proptest-regressions/curve_invariants.txt"))),
        ..ProptestConfig::default()
    })]

    // inventory: positive
    #[test]
    fn monotonic_price(
        net in 1_u64..=10_000_000,
        alpha in prop_oneof![Just(Q / 4), Just(Q / 2), Just(5 * Q)],
    ) {
        let bootstrap = quoted(input(0, 0, 0, Q / 2, 9_800_000, alpha));
        let capped = quoted(input(
            9_800_000,
            9_800_000,
            bootstrap.quantity_q64,
            bootstrap.price_q64,
            net,
            alpha,
        ));
        prop_assert!(capped.price_q64 + 2 >= bootstrap.price_q64);

        let new_outcome = quoted(input(9_800_000, 0, 0, Q / 2, net, alpha));
        prop_assert!(new_outcome.price_q64 + 2 >= Q / 2);
        prop_assert!(new_outcome.quantity_q64 > 0);
    }
}
