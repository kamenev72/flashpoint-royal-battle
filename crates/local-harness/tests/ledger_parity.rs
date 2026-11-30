//! Native replay of the frozen v13 ledger histories. SPL VM settlement is
//! covered by the separate CP5 transaction tests.

use std::collections::{BTreeMap, HashMap, HashSet};

use curve_math::{claim_floor, fee_ceil, quote, QuoteInput};
use flashpoint_market::state;
use serde_json::Value;
use sha2::{Digest, Sha256};

const LEDGER: &str = include_str!("../../../research/v13/fixtures/ledger_alpha2_103.jsonl");
const LEDGER_SHA256: &str = "4a9ed25f9bb5e69efcfe77e88e195c30f34d8fa677d5bea5d487b2756c770b9b";

#[derive(Clone, Copy)]
struct Outcome {
    reserve: u64,
    shares: u128,
    price: u128,
}

fn unsigned(value: &Value, field: &str) -> u64 {
    value
        .as_u64()
        .unwrap_or_else(|| panic!("{field} must be an unsigned u64"))
}

fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("{field} must be a string"))
}

fn array<'a>(value: &'a Value, field: &str) -> &'a [Value] {
    value
        .as_array()
        .unwrap_or_else(|| panic!("{field} must be an array"))
}

// inventory: positive
#[test]
fn ledger_parity_v13_simulator() {
    assert_eq!(
        format!("{:x}", Sha256::digest(LEDGER.as_bytes())),
        LEDGER_SHA256,
        "v13 ledger bytes differ from the pinned SHA256SUMS entry"
    );

    let rows: Vec<Value> = LEDGER
        .lines()
        .map(|line| serde_json::from_str(line).expect("valid pinned v13 JSONL row"))
        .collect();
    assert_eq!(rows.len(), 103, "history count changed");

    let mut ids = HashSet::new();
    let mut purchase_count = 0;
    let mut branch_count = 0;
    let mut claim_count = 0;
    let mut outcome_counts = [0_usize; 9];

    for row in &rows {
        let case_id = text(&row["case_id"], "case_id");
        assert!(ids.insert(case_id), "duplicate history {case_id}");
        assert_eq!(text(&row["alpha"], "alpha"), "2", "{case_id}");
        let k = usize::try_from(unsigned(&row["outcomes"], "outcomes")).unwrap();
        assert!((2..=8).contains(&k), "{case_id}: invalid outcome count");
        outcome_counts[k] += 1;

        let mut outcomes = vec![
            Outcome {
                reserve: 0,
                shares: 0,
                price: state::P0_Q64,
            };
            k
        ];
        let mut reserve = 0_u64;
        let mut fees = 0_u64;
        let mut gross_total = 0_u64;
        let mut wallets: HashMap<&str, Vec<u128>> = HashMap::new();

        for (step, purchase) in array(&row["purchases"], "purchases").iter().enumerate() {
            let wallet = text(&purchase["wallet"], "purchase.wallet");
            assert!(!wallet.is_empty(), "{case_id}/{step}: empty wallet");
            let outcome =
                usize::try_from(unsigned(&purchase["outcome"], "purchase.outcome")).unwrap();
            assert!(outcome < k, "{case_id}/{step}: outcome outside market");
            let gross = unsigned(&purchase["gross_micro"], "purchase.gross_micro");
            assert!(gross > 0, "{case_id}/{step}: zero gross");
            let (fee, net) = fee_ceil(gross);
            assert!(net > 0, "{case_id}/{step}: zero net");

            let before = outcomes[outcome];
            let result = quote(QuoteInput {
                total_micro: reserve,
                own_micro: before.reserve,
                supply_q64: before.shares,
                price_q64: before.price,
                net_micro: net,
                alpha_q64: state::ALPHA_Q64,
            })
            .unwrap_or_else(|err| panic!("{case_id}/{step}: native quote failed: {err:?}"));

            reserve = reserve.checked_add(net).expect("reserve remains in u64");
            fees = fees.checked_add(fee).expect("fees remain in u64");
            gross_total = gross_total
                .checked_add(gross)
                .expect("gross remains in u64");
            outcomes[outcome].reserve = before.reserve.checked_add(net).expect("own reserve");
            outcomes[outcome].shares = before
                .shares
                .checked_add(result.quantity_q64)
                .expect("outcome supply");
            outcomes[outcome].price = result.price_q64;
            let position = wallets.entry(wallet).or_insert_with(|| vec![0; k]);
            position[outcome] = position[outcome]
                .checked_add(result.quantity_q64)
                .expect("wallet shares");
            purchase_count += 1;
        }

        assert_eq!(
            reserve,
            unsigned(&row["pot_micro"], "pot_micro"),
            "{case_id}: pot"
        );
        assert_eq!(
            fees,
            unsigned(&row["fees_micro"], "fees_micro"),
            "{case_id}: fee"
        );
        assert_eq!(gross_total, reserve + fees, "{case_id}: gross conservation");
        assert_eq!(
            reserve,
            outcomes.iter().map(|outcome| outcome.reserve).sum::<u64>(),
            "{case_id}: per-outcome reserves"
        );
        for outcome in 0..k {
            assert_eq!(
                outcomes[outcome].shares,
                wallets
                    .values()
                    .map(|position| position[outcome])
                    .sum::<u128>(),
                "{case_id}: per-wallet supply for outcome {outcome}"
            );
        }

        let branches = array(&row["terminal_by_winner"], "terminal_by_winner");
        assert_eq!(branches.len(), k, "{case_id}: missing hypothetical winner");
        for (winner, branch) in branches.iter().enumerate() {
            assert_eq!(
                usize::try_from(unsigned(&branch["winner"], "winner")).unwrap(),
                winner,
                "{case_id}: winner ordering"
            );
            assert_eq!(text(&branch["state"], "state"), "RESOLVED", "{case_id}");
            let supply = outcomes[winner].shares;
            assert!(supply > 0, "{case_id}: RESOLVED winner has no shares");

            let actual_claims: BTreeMap<String, u64> = wallets
                .iter()
                .filter_map(|(wallet, position)| {
                    let shares = position[winner];
                    (shares > 0).then(|| {
                        let payout = claim_floor(reserve, shares, supply).unwrap_or_else(|err| {
                            panic!("{case_id}/{winner}/{wallet}: claim failed: {err:?}")
                        });
                        ((*wallet).to_owned(), payout)
                    })
                })
                .collect();
            let expected_claims: BTreeMap<String, u64> = branch["claims_micro"]
                .as_object()
                .expect("claims_micro must be an object")
                .iter()
                .map(|(wallet, value)| (wallet.to_owned(), unsigned(value, "claim")))
                .collect();
            assert_eq!(
                actual_claims, expected_claims,
                "{case_id}/{winner}: rounded per-wallet v13 claims"
            );

            let paid = actual_claims.values().copied().sum::<u64>();
            let dust = reserve
                .checked_sub(paid)
                .expect("claims cannot exceed reserve");
            assert_eq!(
                dust,
                unsigned(&branch["dust_micro"], "dust_micro"),
                "{case_id}/{winner}: rounded dust"
            );
            assert!(
                dust < u64::try_from(actual_claims.len()).unwrap(),
                "{case_id}/{winner}: dust exceeds winner rounding bound"
            );
            assert_eq!(
                paid + dust,
                reserve,
                "{case_id}/{winner}: claim conservation"
            );
            assert_eq!(
                fees,
                unsigned(&branch["platform_fee_micro"], "platform_fee_micro"),
                "{case_id}/{winner}: platform fee"
            );
            branch_count += 1;
            claim_count += actual_claims.len();
        }
    }

    assert_eq!(purchase_count, 4056, "buy count changed");
    assert_eq!(branch_count, 438, "hypothetical winner count changed");
    assert_eq!(claim_count, 2191, "rounded claim count changed");
    assert_eq!(outcome_counts[2], 36, "two-outcome history count changed");
    assert_eq!(outcome_counts[3], 34, "three-outcome history count changed");
    assert_eq!(outcome_counts[8], 33, "eight-outcome history count changed");
}
