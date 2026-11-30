use curve_math::{claim_floor, fee_ceil, referral_part, Error};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

// inventory: positive
#[test]
fn fee_math_boundaries() {
    for (gross, expected_fee) in [
        (0, 0),
        (1, 1),
        (2, 1),
        (49, 1),
        (50, 1),
        (51, 2),
        (199, 4),
        (200, 4),
        (201, 5),
        (u64::MAX, u64::MAX / 50 + 1),
    ] {
        let (fee, net) = fee_ceil(gross);
        assert_eq!(fee, expected_fee, "gross={gross}");
        assert_eq!(u128::from(fee) + u128::from(net), u128::from(gross));
    }
}

// inventory: positive
#[test]
fn referral_part_no_overflow_u64_max() {
    assert_eq!(referral_part(u64::MAX), u64::MAX / 200);
    assert_eq!(referral_part(199), 0);
    assert_eq!(referral_part(200), 1);
    assert_eq!(referral_part(201), 1);
}

#[test]
fn claim_sum_le_reserve() {
    let reserve = u64::MAX;
    let supply = u128::MAX;
    let shares = [supply / 3, supply / 3, supply - 2 * (supply / 3)];
    let paid: u128 = shares
        .into_iter()
        .map(|share| u128::from(claim_floor(reserve, share, supply).unwrap()))
        .sum();
    assert!(paid <= u128::from(reserve));
    assert!(u128::from(reserve) - paid < 3);
    assert_eq!(claim_floor(reserve, supply, supply), Ok(reserve));
    assert_eq!(claim_floor(reserve, 1, 0), Err(Error::Input));
    assert_eq!(claim_floor(reserve, 2, 1), Err(Error::Input));
}

#[test]
fn overflow_checks_release() {
    let overflow = std::panic::catch_unwind(|| {
        let max = std::hint::black_box(u64::MAX);
        max + std::hint::black_box(1)
    });
    assert!(
        overflow.is_err(),
        "release profile must retain overflow checks"
    );
    assert_eq!(fee_ceil(u64::MAX).1, u64::MAX - (u64::MAX / 50 + 1));
    assert_eq!(claim_floor(u64::MAX, u128::MAX, u128::MAX), Ok(u64::MAX));
}

fn gross() -> impl Strategy<Value = u64> {
    prop_oneof![
        Just(0),
        Just(1),
        Just(49),
        Just(50),
        Just(51),
        Just(199),
        Just(200),
        Just(201),
        Just(u64::MAX),
        any::<u64>(),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 1024,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct("proptest-regressions/money_math.txt"))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn fee_conserves_gross(gross in gross()) {
        let (fee, net) = fee_ceil(gross);
        prop_assert_eq!(u128::from(fee) + u128::from(net), u128::from(gross));
        prop_assert_eq!(fee, gross / 50 + u64::from(gross % 50 != 0));
    }

    #[test]
    fn referral_stays_inside_fee(gross in gross()) {
        let (fee, _) = fee_ceil(gross);
        let part = referral_part(gross);
        prop_assert_eq!(part, gross / 200);
        prop_assert!(u128::from(part) * 2 <= u128::from(fee));
    }

    #[test]
    fn claim_partition_never_exceeds_reserve(
        reserve in any::<u64>(),
        first in any::<u64>(),
        second in any::<u64>(),
        third in any::<u64>(),
    ) {
        let supply = u128::from(first) + u128::from(second) + u128::from(third);
        if supply == 0 {
            prop_assert_eq!(claim_floor(reserve, 0, 0), Err(Error::Input));
        } else {
            let claims = [first, second, third]
                .into_iter()
                .map(|s| claim_floor(reserve, u128::from(s), supply).unwrap());
            let paid: u128 = claims.map(u128::from).sum();
            prop_assert!(paid <= u128::from(reserve));
            prop_assert!(u128::from(reserve) - paid < 3);
        }
    }
}
