use curve_math::{claim_floor, fee_ceil, quote, referral_part, QuoteInput, Q};

#[derive(Clone)]
struct Pool {
    reserve: u64,
    own: [u64; 2],
    supply: [u128; 2],
    price: [u128; 2],
}
impl Pool {
    fn new() -> Self {
        Self {
            reserve: 0,
            own: [0; 2],
            supply: [0; 2],
            price: [Q / 2; 2],
        }
    }
    fn buy(&mut self, side: usize, gross: u64) -> u128 {
        let net = fee_ceil(gross).1;
        let result = quote(QuoteInput {
            total_micro: self.reserve,
            own_micro: self.own[side],
            supply_q64: self.supply[side],
            price_q64: self.price[side],
            net_micro: net,
            alpha_q64: 2 * Q,
        })
        .unwrap();
        self.reserve = self.reserve.checked_add(net).unwrap();
        self.own[side] = self.own[side].checked_add(net).unwrap();
        self.supply[side] = self.supply[side].checked_add(result.quantity_q64).unwrap();
        self.price[side] = result.price_q64;
        result.quantity_q64
    }
    fn payout(&self, side: usize, shares: u128) -> u64 {
        claim_floor(self.reserve, shares, self.supply[side]).unwrap()
    }
}

#[test]
fn shares_floor_not_float_and_aggregate_before_floor() {
    assert_eq!(claim_floor(101, 22, 33).unwrap(), 67);
    assert_eq!(claim_floor(101, 11, 33).unwrap() * 2, 66);
    assert_eq!(
        claim_floor(u64::MAX, u128::MAX, u128::MAX).unwrap(),
        u64::MAX
    );
}

#[test]
fn min_shares_not_money_floor_even_when_yes_wins() {
    let mut pool = Pool::new();
    let gross = 10_000_000;
    let q = pool.buy(0, gross);
    assert_eq!(q, 196 * Q / 10);
    // A signed quantity bound may be satisfied while the resolved Profit is negative.
    let min_shares = q;
    assert!(q >= min_shares);
    let payout = pool.payout(0, q);
    assert_eq!(payout, 9_800_000);
    let cashback = referral_part(gross);
    assert_eq!(cashback, 50_000);
    assert_eq!(i128::from(payout + cashback) - i128::from(gross), -150_000);
}

#[test]
fn other_outcome_buys_do_not_dilute_held_winner_shares() {
    let mut pool = Pool::new();
    let held = pool.buy(0, 10_000_000);
    let old_supply = pool.supply[0];
    let mut previous = pool.payout(0, held);
    for gross in [200, 1_000, 10_000, 1_000_000, 90_000_000] {
        pool.buy(1, gross);
        assert_eq!(pool.supply[0], old_supply);
        let now = pool.payout(0, held);
        assert!(now >= previous);
        previous = now;
    }
}

#[test]
fn future_pool_counterexample_is_retained() {
    let mut pool = Pool::new();
    let held = pool.buy(0, 10_000_000);
    pool.buy(1, 90_000_000);
    let before = pool.payout(0, held);
    let old_r = pool.reserve;
    let old_s = pool.supply[0];
    let added = pool.buy(0, 10_000_000);
    let after = pool.payout(0, held);
    assert!(
        added.checked_mul(u128::from(old_r)).unwrap()
            > u128::from(fee_ceil(10_000_000).1)
                .checked_mul(old_s)
                .unwrap()
    );
    assert!(after < before);
    assert_eq!((before, after), (98_000_000, 56_341_142));
    println!("counterexample reserve_before={old_r} winner_supply_before={old_s} held={held} added={added} reserve_after={} winner_supply_after={} payout_before={before} payout_after={after}", pool.reserve, pool.supply[0]);
}

#[test]
fn capped_branch_quantity_cannot_decrease_reserve_per_share() {
    let result = quote(QuoteInput {
        total_micro: 1_000_000,
        own_micro: 1_000_000,
        supply_q64: 2 * Q,
        price_q64: Q / 2,
        net_micro: 1_000_000,
        alpha_q64: 2 * Q,
    })
    .unwrap();
    assert_eq!(result.branch, 1);
    assert_eq!(result.quantity_q64, 2 * Q);
    assert_eq!(claim_floor(1_000_000, Q, 2 * Q).unwrap(), 500_000);
    assert_eq!(
        claim_floor(2_000_000, Q, 2 * Q + result.quantity_q64).unwrap(),
        500_000
    );
}

#[test]
fn conditional_lower_bound_uses_reserve_floor_and_supply_ceiling() {
    // Illustrations of a proved monotonic integer floor lemma, not a curve-wide bound.
    let q = 11;
    let lower = claim_floor(101, q, 100).unwrap();
    let mut cases = 0;
    for r in [101, 102, 200, 1_000] {
        for s in [11, 12, 33, 100] {
            assert!(claim_floor(r, q, s).unwrap() >= lower);
            cases += 1;
        }
    }
    assert_eq!(cases, 16);
    assert_eq!(lower, 11);
}

#[test]
fn void_and_one_leg_break_unqualified_profit() {
    let gross_fp = 10_000_000i128;
    let external_cost = 7_000_000i128;
    let external_payout = 20_000_000i128;
    let network_rent = 1_000i128;
    let cashback = i128::from(referral_part(gross_fp as u64));
    // VOID returns gross, cancels cashback; external E=NO can still lose.
    assert_eq!(
        gross_fp - (gross_fp + external_cost + network_rent),
        -7_001_000
    );
    // Only FP filled, F=NO: winning NO must have some other shares for RESOLVED.
    assert!(cashback - gross_fp - network_rent < 0);
    // Only external filled, E=NO. A model FP leg cannot cover its loss.
    assert_eq!(0 - external_cost - network_rent, -7_001_000);
    assert!(external_payout - external_cost > 0);
}
