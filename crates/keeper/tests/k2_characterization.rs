use curve_math::{claim_floor, fee_ceil, quote, referral_part, QuoteInput, Q};
use flashpoint_keeper::model::{self, BuySpec, HistoryInput};

#[test]
fn paired_budget_histories_conserve_and_characterize() {
    let report = model::characterize().unwrap();
    assert_eq!(report.evidence_class, "model");
    assert_eq!(report.history_count, 48);
    assert_eq!(report.histories.len(), 48);
    assert_eq!(report.wallets_per_history, 3);
    assert_eq!(report.summary.fills, 576);
    assert_eq!(report.summary.settlement_scenarios, 120);
    assert!(report.summary.zero_winner_void_scenarios > 0);
    assert_eq!(report.summary.failures, 0);
    assert!(report.summary.max_per_fill_floor_loss_micro > 0);
    for budget in [1_000_000, 100_000_000, 1_000_000_000] {
        for seed in 0..8 {
            let pair: Vec<_> = report
                .histories
                .iter()
                .filter(|history| {
                    history.input.wallet_budget_micro == budget
                        && history.input.schedule_seed == seed
                })
                .collect();
            assert_eq!(pair.len(), 2);
            assert_eq!((pair[0].input.k, pair[1].input.k), (2, 3));
            let gross_schedule = |history: &model::HistoryReport| {
                history
                    .input
                    .buys
                    .iter()
                    .map(|buy| (buy.wallet, buy.gross_micro, buy.valid_referrer))
                    .collect::<Vec<_>>()
            };
            assert_eq!(gross_schedule(pair[0]), gross_schedule(pair[1]));
        }
    }
    for history in &report.histories {
        assert_eq!(
            history.total_gross_micro,
            3 * history.input.wallet_budget_micro
        );
        assert_eq!(
            history.reserve_micro + history.fee_locked_micro,
            history.total_gross_micro
        );
        assert_eq!(history.wallet_positions.len(), 3);
        assert!(history.failures.is_empty());
        let mut reserve = 0;
        let mut own = vec![0; usize::from(history.input.k)];
        let mut supply = vec![0; usize::from(history.input.k)];
        let mut prices = vec![Q / 2; usize::from(history.input.k)];
        for (buy, fill) in history.input.buys.iter().zip(&history.fills) {
            assert_eq!((fill.fee_micro, fill.net_micro), fee_ceil(buy.gross_micro));
            let part = if buy.valid_referrer {
                referral_part(buy.gross_micro)
            } else {
                0
            };
            assert_eq!((fill.cashback_micro, fill.referral_micro), (part, part));
            assert!(fill.quantity_q64 > 0);
            let index = usize::from(buy.outcome);
            let expected = quote(QuoteInput {
                total_micro: reserve,
                own_micro: own[index],
                supply_q64: supply[index],
                price_q64: prices[index],
                net_micro: fill.net_micro,
                alpha_q64: 2 * Q,
            })
            .unwrap();
            assert_eq!(
                (fill.quantity_q64, fill.post_price_q64, fill.branch),
                (expected.quantity_q64, expected.price_q64, expected.branch)
            );
            reserve += fill.net_micro;
            own[index] += fill.net_micro;
            supply[index] += expected.quantity_q64;
            prices[index] = expected.price_q64;
        }
        assert_eq!(reserve, history.reserve_micro);
        for wallet in &history.wallet_positions {
            assert_eq!(wallet.gross_paid_micro, wallet.funded_micro);
            assert_eq!(wallet.funded_micro, history.input.wallet_budget_micro);
        }
        for (outcome, position) in history.outcome_positions.iter().enumerate() {
            let shares = history
                .wallet_positions
                .iter()
                .map(|wallet| wallet.shares_q64[outcome])
                .sum::<u128>();
            assert_eq!(shares, position.supply_q64);
            assert!(position.price_q64 > 0);
            assert_eq!(
                (
                    position.reserve_micro,
                    position.supply_q64,
                    position.price_q64
                ),
                (own[outcome], supply[outcome], prices[outcome])
            );
        }
        assert_eq!(history.scenarios.len(), usize::from(history.input.k));
        for scenario in &history.scenarios {
            assert_eq!(scenario.wallets.len(), 3);
            let receipts = scenario
                .wallets
                .iter()
                .map(|wallet| wallet.total_received_micro)
                .sum::<u64>();
            assert_eq!(
                receipts
                    + scenario.treasury_available_micro
                    + scenario.referral_manual_withdrawable_micro
                    + scenario.remaining_referral_vault_liability_micro
                    + scenario.remaining_market_vault_micro,
                history.total_gross_micro
            );
            if scenario.status == "RESOLVED" {
                assert_eq!(
                    scenario.paid_winnings_micro + scenario.rounding_dust_micro,
                    history.reserve_micro
                );
                assert!(scenario.rounding_dust_micro < 3);
                assert_eq!(scenario.paid_cashback_micro, history.cashback_accrued_micro);
                assert_eq!(
                    scenario.referral_swept_micro,
                    history.referral_accrued_micro
                );
                let expected_referral_claim = if history.referral_accrued_micro >= 10_000_000 {
                    history.referral_accrued_micro
                } else {
                    0
                };
                assert_eq!(
                    scenario.referral_manual_withdrawable_micro,
                    expected_referral_claim
                );
                assert_eq!(
                    scenario.remaining_referral_vault_liability_micro,
                    history.referral_accrued_micro - expected_referral_claim
                );
                assert_eq!(
                    scenario.treasury_available_micro
                        + scenario.paid_cashback_micro
                        + scenario.referral_swept_micro,
                    history.fee_locked_micro
                );
                for (settlement, wallet) in scenario.wallets.iter().zip(&history.wallet_positions) {
                    assert_eq!(
                        settlement.winnings_micro,
                        claim_floor(
                            history.reserve_micro,
                            wallet.shares_q64[usize::from(scenario.winning_outcome)],
                            scenario.winning_supply_q64
                        )
                        .unwrap()
                    );
                    assert_eq!(settlement.cashback_micro, wallet.cashback_accrued_micro);
                    assert_eq!(settlement.gross_refund_micro, 0);
                    assert_eq!(
                        settlement.total_received_micro,
                        settlement.winnings_micro + settlement.cashback_micro
                    );
                }
            } else {
                assert_eq!(scenario.status, "VOID");
                assert_eq!(scenario.void_reason.as_deref(), Some("WINNER_NO_SHARES"));
                assert_eq!(scenario.paid_refunds_micro, history.total_gross_micro);
                assert_eq!(
                    scenario.paid_cashback_micro
                        + scenario.referral_swept_micro
                        + scenario.treasury_available_micro,
                    0
                );
                for (settlement, wallet) in scenario.wallets.iter().zip(&history.wallet_positions) {
                    assert_eq!(settlement.gross_refund_micro, wallet.gross_paid_micro);
                    assert_eq!(settlement.net_of_gross_micro, 0);
                }
            }
        }
    }
}

#[test]
fn invalid_model_inputs_are_rejected_without_partial_accounting() {
    let input = HistoryInput {
        k: 2,
        wallet_budget_micro: 100,
        schedule_seed: 0,
        buys: vec![BuySpec {
            wallet: 0,
            outcome: 0,
            gross_micro: 100,
            valid_referrer: false,
        }],
    };
    for k in [0, 1, 4, 255] {
        assert!(model::simulate_history(&HistoryInput { k, ..input.clone() }).is_err());
    }
    for buy in [
        BuySpec {
            wallet: 3,
            outcome: 0,
            gross_micro: 100,
            valid_referrer: false,
        },
        BuySpec {
            wallet: 0,
            outcome: 2,
            gross_micro: 100,
            valid_referrer: false,
        },
        BuySpec {
            wallet: 0,
            outcome: 0,
            gross_micro: 0,
            valid_referrer: false,
        },
        BuySpec {
            wallet: 0,
            outcome: 0,
            gross_micro: 1,
            valid_referrer: false,
        },
        BuySpec {
            wallet: 0,
            outcome: 0,
            gross_micro: 101,
            valid_referrer: false,
        },
    ] {
        assert!(model::simulate_history(&HistoryInput {
            buys: vec![buy],
            ..input.clone()
        })
        .is_err());
    }
}

#[test]
fn same_owner_split_aggregates_before_floor() {
    let aggregate = model::claim_aggregated_fills(3, &[1, 1, 1], 4).unwrap();
    let per_fill = 3 * claim_floor(3, 1, 4).unwrap();
    assert_eq!((aggregate, per_fill), (2, 0));
    assert!(model::claim_aggregated_fills(3, &[u128::MAX, 1], u128::MAX).is_err());
    assert!(model::claim_aggregated_fills(3, &[2, 2], 3).is_err());
}

#[test]
fn zero_winner_returns_gross() {
    let input = HistoryInput {
        k: 2,
        wallet_budget_micro: 1_000_000,
        schedule_seed: 0,
        buys: (0..3)
            .map(|wallet| BuySpec {
                wallet,
                outcome: 0,
                gross_micro: 1_000_000,
                valid_referrer: true,
            })
            .collect(),
    };
    let history = model::simulate_history(&input).unwrap();
    assert_eq!(history.outcome_positions[1].price_q64, Q / 2);
    let scenario = &history.scenarios[1];
    assert_eq!(scenario.status, "VOID");
    assert_eq!(
        scenario
            .wallets
            .iter()
            .map(|wallet| wallet.gross_refund_micro)
            .collect::<Vec<_>>(),
        [1_000_000; 3]
    );
    assert_eq!(
        (
            scenario.paid_cashback_micro,
            scenario.referral_swept_micro,
            scenario.treasury_available_micro
        ),
        (0, 0, 0)
    );
    assert_eq!(
        scenario
            .wallets
            .iter()
            .map(|wallet| wallet.net_of_gross_micro)
            .collect::<Vec<_>>(),
        [0; 3]
    );
}

#[test]
fn committed_report_is_deterministic_and_read_only_by_default() {
    let report = model::report_json().unwrap();
    assert_eq!(report, model::report_json().unwrap());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reports/fp002/k2_characterization.json");
    if std::env::var("FP002_WRITE_REPORTS").as_deref() == Ok("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &report).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), report);
}
