use std::collections::HashSet;
use std::fmt::Display;
use std::str::FromStr;

use curve_math::{quote, quote_with_iterations, Quote, QuoteInput, Q};

const HEADER: &str = "case_id\ttotal_micro\town_micro\tsupply_q64\tprice_q64\tnet_micro\talpha_q64\texpected_quantity\texpected_price\texpected_branch";

fn field<T>(columns: &[&str], index: usize, case_id: &str, name: &str) -> Result<T, String>
where
    T: FromStr,
    T::Err: Display,
{
    columns[index]
        .parse::<T>()
        .map_err(|err| format!("{case_id}: invalid {name}: {err}"))
}

fn check_fixture(contents: &str, name: &str, expected_count: usize) -> Result<(), String> {
    let mut lines = contents.lines();
    let header = lines
        .next()
        .ok_or_else(|| format!("{name}: empty fixture"))?;
    if header != HEADER {
        return Err(format!("{name}: unexpected TSV header"));
    }

    let mut case_ids = HashSet::new();
    let mut count = 0;
    for (line_index, line) in lines.enumerate() {
        let columns: Vec<&str> = line.split('\t').collect();
        if columns.len() != 10 {
            return Err(format!(
                "{name}: row {} has {} columns, expected 10",
                line_index + 2,
                columns.len()
            ));
        }
        let case_id = columns[0];
        if case_id.is_empty() {
            return Err(format!("{name}: row {} has empty case ID", line_index + 2));
        }
        if !case_ids.insert(case_id) {
            return Err(format!("{name}: duplicate case ID {case_id}"));
        }

        let input = QuoteInput {
            total_micro: field(&columns, 1, case_id, "total_micro")?,
            own_micro: field(&columns, 2, case_id, "own_micro")?,
            supply_q64: field(&columns, 3, case_id, "supply_q64")?,
            price_q64: field(&columns, 4, case_id, "price_q64")?,
            net_micro: field(&columns, 5, case_id, "net_micro")?,
            alpha_q64: field(&columns, 6, case_id, "alpha_q64")?,
        };
        let expected = Quote {
            quantity_q64: field(&columns, 7, case_id, "expected_quantity")?,
            price_q64: field(&columns, 8, case_id, "expected_price")?,
            branch: field(&columns, 9, case_id, "expected_branch")?,
        };
        let actual =
            quote(input).map_err(|err| format!("{name}: {case_id}: quote error {err:?}"))?;
        if actual != expected {
            return Err(format!(
                "{name}: {case_id}: quote mismatch: expected {expected:?}, actual {actual:?}"
            ));
        }
        count += 1;
    }

    if count != expected_count {
        return Err(format!("{name}: {count} rows, expected {expected_count}"));
    }
    Ok(())
}

// inventory: positive
#[test]
fn parity_alpha2_582() {
    check_fixture(
        include_str!("../../../research/v13/fixtures/alpha2_582.tsv"),
        "alpha2_582",
        582,
    )
    .unwrap();
}

// inventory: positive
#[test]
fn parity_stress_1746() {
    check_fixture(
        include_str!("../../../research/v13/fixtures/stress_1746.tsv"),
        "stress_1746",
        1746,
    )
    .unwrap();
}

// inventory: positive
#[test]
fn parity_1307() {
    check_fixture(
        include_str!("../../../research/v13/fixtures/quote_budget_1307.tsv"),
        "quote_budget_1307",
        1307,
    )
    .unwrap();
}

// inventory: positive
#[test]
fn solver_iteration_limit_parity() {
    let mut histogram = [0_usize; 81];
    for (name, contents, expected_count) in [
        (
            "alpha2_582",
            include_str!("../../../research/v13/fixtures/alpha2_582.tsv"),
            582,
        ),
        (
            "quote_budget_1307",
            include_str!("../../../research/v13/fixtures/quote_budget_1307.tsv"),
            1307,
        ),
        (
            "stress_1746",
            include_str!("../../../research/v13/fixtures/stress_1746.tsv"),
            1746,
        ),
    ] {
        let mut lines = contents.lines();
        assert_eq!(lines.next(), Some(HEADER), "{name}: header");
        let mut count = 0;
        for row in lines {
            let columns: Vec<&str> = row.split('\t').collect();
            assert_eq!(columns.len(), 10, "{name}: {row}");
            let id = columns[0];
            let input = QuoteInput {
                total_micro: field(&columns, 1, id, "total_micro").unwrap(),
                own_micro: field(&columns, 2, id, "own_micro").unwrap(),
                supply_q64: field(&columns, 3, id, "supply_q64").unwrap(),
                price_q64: field(&columns, 4, id, "price_q64").unwrap(),
                net_micro: field(&columns, 5, id, "net_micro").unwrap(),
                alpha_q64: field(&columns, 6, id, "alpha_q64").unwrap(),
            };
            let expected = Quote {
                quantity_q64: field(&columns, 7, id, "expected_quantity").unwrap(),
                price_q64: field(&columns, 8, id, "expected_price").unwrap(),
                branch: field(&columns, 9, id, "expected_branch").unwrap(),
            };
            let (got, iterations) = quote_with_iterations(input)
                .unwrap_or_else(|error| panic!("{name}/{id}: {error:?}"));
            assert_eq!(got, expected, "{name}/{id}: byte parity");
            assert!(usize::from(iterations) < histogram.len());
            histogram[usize::from(iterations)] += 1;
            count += 1;
        }
        assert_eq!(count, expected_count, "{name}: count");
    }
    assert_eq!(histogram.iter().sum::<usize>(), 3635);
    // Any quote needing more than the compiled bound returned Range above.
    eprintln!("solver iteration histogram 3635: {histogram:?}");
}

// inventory: positive
#[test]
fn reachable_crossing_at_allowed_iteration_limit() {
    // Buy on outcome 0 seeds the reserve; fresh outcome 1 still has p=Q/2.
    // Both cases converge exactly at L=24, including a high u64 reserve.
    for (seed_gross, target_gross, total, net, expected_q, expected_p) in [
        (
            1_020_408_163_265_307,
            1_257_747_489_455_397,
            1_000_000_000_000_000,
            1_232_592_539_666_289,
            21_986_256_278_216_130_687_227_660_657,
            34_553_944_252_910_060_919,
        ),
        (
            5_102_040_816_326_530_613,
            6_288_737_447_276_980_183,
            5_000_000_000_000_000_000,
            6_162_962_698_331_440_579,
            109_931_281_391_080_609_891_363_076_945_371,
            34_553_944_252_910_060_921,
        ),
    ] {
        assert_eq!(curve_math::fee_ceil(seed_gross).1, total);
        assert_eq!(curve_math::fee_ceil(target_gross).1, net);
        let (quote, iterations) = quote_with_iterations(QuoteInput {
            total_micro: total,
            own_micro: 0,
            supply_q64: 0,
            price_q64: Q / 2,
            net_micro: net,
            alpha_q64: 2 * Q,
        })
        .expect("reachable cap crossing at allowed L");
        assert_eq!(quote.branch, 3);
        assert_eq!(iterations, 24);
        assert_eq!(quote.quantity_q64, expected_q);
        assert_eq!(quote.price_q64, expected_p);
    }
}

#[test]
fn reachable_crossing_beyond_iteration_limit_is_explicit_range() {
    // A one-micro shift across the same cap threshold needs more than L=24.
    // This is a documented local-demo boundary outside the frozen corpora.
    assert_eq!(
        quote_with_iterations(QuoteInput {
            total_micro: 1_000_000_000_000_000,
            own_micro: 0,
            supply_q64: 0,
            price_q64: Q / 2,
            net_micro: 1_232_592_539_666_288,
            alpha_q64: 2 * Q,
        })
        .unwrap_err(),
        curve_math::Error::Range
    );
}

// inventory: positive
#[test]
fn seeded_reachable_solver_fuzz() {
    const SEED: u64 = 0xF001_C006_2026_1001;
    let mut state = SEED;
    let mut cases = 0;
    let mut histogram = [0_usize; 25];
    for alpha in [Q / 4, Q / 2, Q, 2 * Q] {
        for _episode in 0..32 {
            let mut total = 0_u64;
            let mut outcomes = [(0_u64, 0_u128, Q / 2); 8];
            for _step in 0..64 {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                let outcome = usize::try_from((state >> 32) % 8).unwrap();
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                let net = 1 + ((state >> 16) % 1_000_000_000);
                let (own, supply, price) = outcomes[outcome];
                let (got, iterations) = quote_with_iterations(QuoteInput {
                    total_micro: total,
                    own_micro: own,
                    supply_q64: supply,
                    price_q64: price,
                    net_micro: net,
                    alpha_q64: alpha,
                })
                .unwrap_or_else(|error| {
                    panic!("seed {SEED:x} case {cases}: alpha={alpha} error={error:?}")
                });
                assert!(iterations <= 24, "seed {SEED:x} case {cases}");
                histogram[usize::from(iterations)] += 1;
                assert!(got.quantity_q64 > 0);
                outcomes[outcome] = (
                    own.checked_add(net).unwrap(),
                    supply.checked_add(got.quantity_q64).unwrap(),
                    got.price_q64,
                );
                total = total.checked_add(net).unwrap();
                cases += 1;
            }
        }
    }
    assert_eq!(cases, 8192);
    eprintln!("seed {SEED:x} reachable histogram 8192: {histogram:?}");
}

#[test]
fn tampered_fixture_fails_on_exact_row() {
    let source = include_str!("../../../research/v13/fixtures/alpha2_582.tsv");
    let mut lines = source.lines();
    let header = lines.next().unwrap();
    let first_row = lines.next().unwrap();
    let mut columns: Vec<&str> = first_row.split('\t').collect();
    let case_id = columns[0];
    let tampered_quantity = (columns[7].parse::<u128>().unwrap() + 1).to_string();
    columns[7] = &tampered_quantity;
    let tampered = format!(
        "{header}\n{}\n{}\n",
        columns.join("\t"),
        lines.collect::<Vec<_>>().join("\n")
    );
    let error = check_fixture(&tampered, "alpha2_582", 582).unwrap_err();
    assert!(
        error.starts_with(&format!("alpha2_582: {case_id}: quote mismatch:")),
        "wrong failure location: {error}"
    );
}
