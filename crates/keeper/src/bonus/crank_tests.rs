use super::*;
use crate::bonus::{
    market_records, plan_crank,
    tests::{accounts, wallet},
};
use anchor_lang::{AnchorDeserialize, Discriminator};
use market_client::{
    bonus::{MarketBonus, PassProgress, Scalars, CAP_Q},
    instruction,
};

const CRANKER: Pubkey = Pubkey::new_from_array([42; 32]);

fn resolved() -> (Market, Vec<BuyRecord>, u128) {
    let (market, _, replayed) = accounts(true);
    let records = market_records(&market, &replayed).unwrap();
    let lam = plan_crank(&market, &records, 27).unwrap().lam;
    (market, records, lam)
}

fn with_final(market: &Market, final_state: u8) -> Market {
    let mut fields = MarketBonus::decode(&market._reserved).unwrap();
    fields.final_state = final_state;
    if final_state == bonus::FINAL_PASS {
        fields.scalars = Scalars {
            tau: 1,
            k: bonus::ONE,
            lam: 1,
        };
    }
    let mut out = market.clone();
    out._reserved = fields.encode();
    out
}

/// The pass the program holds after feeding `count` records at `lam`.
fn pass_after(market: &Market, records: &[BuyRecord], lam: u128, count: usize) -> BonusPass {
    let address = market_address(market);
    let mut progress = PassProgress::new(lam);
    progress
        .feed(
            &records[..count],
            &crate::bonus::frozen(market).unwrap(),
            market.buy_count,
        )
        .unwrap();
    BonusPass {
        version: state::ACCOUNT_VERSION,
        bump: pass_address(&address, &CRANKER).1,
        market: address,
        cranker: CRANKER,
        lam: progress.lam,
        chain: progress.chain,
        count: progress.count,
        ..BonusPass::default()
    }
}

#[test]
fn enable_only_by_the_creator_on_a_paused_market_without_buys() {
    let creator = wallet(7);
    let paused = Market {
        status: status::PAUSED,
        ..Market::default()
    };
    assert_eq!(enable_step(creator, &paused, creator), Ok(EnableStep::Send));
    // inventory: negative
    assert_eq!(
        enable_step(creator, &paused, wallet(8)),
        Err(BonusKeeperError::Unauthorized)
    );
    let open = Market {
        status: status::OPEN,
        ..Market::default()
    };
    assert_eq!(
        enable_step(creator, &open, creator),
        Err(BonusKeeperError::NotPaused)
    );
    let bought = Market {
        buy_count: 1,
        ..paused.clone()
    };
    assert_eq!(
        enable_step(creator, &bought, creator),
        Err(BonusKeeperError::HasBuys)
    );
    let (enabled, _, _) = accounts(false);
    assert_eq!(
        enable_step(creator, &enabled, creator),
        Ok(EnableStep::AlreadyEnabled)
    );
    let mut broken = paused;
    broken._reserved[0] = 2;
    assert_eq!(
        enable_step(creator, &broken, creator),
        Err(BonusKeeperError::NotLateBonus)
    );
}

#[test]
fn a_fresh_pass_starts_at_zero_and_resumes_from_its_on_chain_count() {
    let (market, records, lam) = resolved();
    assert_eq!(
        crank_step(&market, None, CRANKER, &records, lam, 4),
        Ok(CrankStep::Batch {
            expected_count: 0,
            records: records[..4].to_vec(),
        })
    );
    // Resume at a count that is not a multiple of the batch size.
    for count in [1, 4, 5, 8] {
        let pass = pass_after(&market, &records, lam, count);
        assert_eq!(
            crank_step(&market, Some(&pass), CRANKER, &records, lam, 4),
            Ok(CrankStep::Batch {
                expected_count: count as u64,
                records: records[count..(count + 4).min(9)].to_vec(),
            })
        );
    }
}

/// Driving the steps with the program's own pass math reaches the planned
/// scalars, whether the run is interrupted or not, and ends closed.
#[test]
fn crank_steps_finish_the_pass_then_close_it() {
    let (market, records, lam) = resolved();
    let frozen = crate::bonus::frozen(&market).unwrap();
    let mut planned = PassProgress::new(lam);
    planned.feed(&records, &frozen, 9).unwrap();
    let planned = planned
        .finish(
            &MarketBonus::decode(&market._reserved).unwrap().buy_chain,
            9,
        )
        .unwrap();
    for batch in [1, 2, 4, 9, 27] {
        let mut market = market.clone();
        let mut pass: Option<(BonusPass, PassProgress)> = None;
        let mut sent = 0;
        loop {
            sent += 1;
            assert!(sent < 20);
            let step = crank_step(
                &market,
                pass.as_ref().map(|(p, _)| p),
                CRANKER,
                &records,
                lam,
                batch,
            )
            .unwrap();
            match step {
                CrankStep::Batch {
                    expected_count,
                    records: fed,
                } => {
                    let (mut account, mut progress) = pass.take().unwrap_or((
                        pass_after(&market, &records, lam, 0),
                        PassProgress::new(lam),
                    ));
                    assert_eq!(expected_count, account.count);
                    progress.feed(&fed, &frozen, 9).unwrap();
                    account.count = progress.count;
                    account.chain = progress.chain;
                    if progress.count == 9 {
                        let scalars = progress.finish(&chain_of(&records), 9).unwrap();
                        assert_eq!(scalars, planned);
                        let mut fields = MarketBonus::decode(&market._reserved).unwrap();
                        fields.final_state = bonus::FINAL_PASS;
                        fields.scalars = scalars;
                        market._reserved = fields.encode();
                    }
                    pass = Some((account, progress));
                }
                CrankStep::Close { restart } => {
                    assert!(!restart);
                    pass = None;
                }
                CrankStep::Done => break,
                CrankStep::Wait => panic!("resolved market waits"),
            }
        }
        assert_eq!(sent, 9usize.div_ceil(batch) + 2, "batch {batch}");
    }
}

#[test]
fn a_pass_that_can_never_finish_is_closed_for_a_restart() {
    let (market, records, lam) = resolved();
    let other_level = pass_after(&market, &records, lam / 2, 4);
    assert_eq!(
        crank_step(&market, Some(&other_level), CRANKER, &records, lam, 4),
        Ok(CrankStep::Close { restart: true })
    );
    let mut wrong = records.clone();
    wrong[0].since += 1;
    let other_records = pass_after(&market, &wrong, lam, 4);
    assert_eq!(
        crank_step(&market, Some(&other_records), CRANKER, &records, lam, 4),
        Ok(CrankStep::Close { restart: true })
    );
}

#[test]
fn a_final_market_closes_this_crankers_pass_or_is_done() {
    let (market, records, lam) = resolved();
    let pass = pass_after(&market, &records, lam, 4);
    for final_state in [bonus::FINAL_PASS, bonus::FINAL_FALLBACK] {
        let done = with_final(&market, final_state);
        assert_eq!(
            crank_step(&done, Some(&pass), CRANKER, &records, lam, 4),
            Ok(CrankStep::Close { restart: false })
        );
        assert_eq!(
            crank_step(&done, None, CRANKER, &records, lam, 4),
            Ok(CrankStep::Done)
        );
        // Closing needs no records and no level.
        assert_eq!(
            crank_step(&done, Some(&pass), CRANKER, &[], 0, 4),
            Ok(CrankStep::Close { restart: false })
        );
    }
}

// inventory: negative
#[test]
fn crank_refuses_markets_and_passes_the_program_could_not_hold() {
    let (market, records, lam) = resolved();
    let (paused, _, _) = accounts(false);
    assert_eq!(
        crank_step(&paused, None, CRANKER, &records, lam, 4),
        Ok(CrankStep::Wait)
    );
    let void = Market {
        status: status::VOID,
        ..market.clone()
    };
    assert_eq!(
        crank_step(&void, None, CRANKER, &records, lam, 4),
        Err(BonusKeeperError::NotResolved)
    );
    let rule_zero = Market {
        _reserved: [0; 128],
        ..market.clone()
    };
    assert_eq!(
        crank_step(&rule_zero, None, CRANKER, &records, lam, 4),
        Err(BonusKeeperError::NotLateBonus)
    );
    // A rule-0 market is refused at any status, never waited for.
    let rule_zero_paused = Market {
        _reserved: [0; 128],
        ..paused.clone()
    };
    assert_eq!(
        crank_step(&rule_zero_paused, None, CRANKER, &records, lam, 4),
        Err(BonusKeeperError::NotLateBonus)
    );
    assert_eq!(
        crank_step(&market, None, CRANKER, &records[..8], lam, 4),
        Err(BonusKeeperError::ChainMismatch)
    );
    assert_eq!(
        crank_step(&market, None, CRANKER, &records, lam, 0),
        Err(BonusKeeperError::Pass)
    );
    let good = pass_after(&market, &records, lam, 4);
    let mut full = pass_after(&market, &records, lam, 9);
    full.count = 9;
    let foreign: [BonusPass; 5] = [
        BonusPass {
            cranker: wallet(1),
            ..good.clone()
        },
        BonusPass {
            market: wallet(2),
            ..good.clone()
        },
        BonusPass {
            bump: good.bump.wrapping_add(1),
            ..good.clone()
        },
        BonusPass {
            version: 2,
            ..good.clone()
        },
        full,
    ];
    for pass in foreign {
        assert_eq!(
            crank_step(&market, Some(&pass), CRANKER, &records, lam, 4),
            Err(BonusKeeperError::PassState)
        );
    }
}

#[test]
fn step_instructions_name_this_crankers_pass_and_carry_the_step() {
    let (market, records, lam) = resolved();
    let address = market_address(&market);
    let (pass, _) = pass_address(&address, &CRANKER);
    let step = CrankStep::Batch {
        expected_count: 4,
        records: records[4..8].to_vec(),
    };
    let ix = crank_instruction(&market, CRANKER, lam, &step).unwrap();
    assert_eq!(
        (ix.accounts[0].pubkey, ix.accounts[1].pubkey),
        (address, pass)
    );
    assert!(ix.accounts[2].is_signer && ix.accounts[2].pubkey == CRANKER);
    let mut payload = ix
        .data
        .strip_prefix(instruction::BonusBatch::DISCRIMINATOR)
        .unwrap();
    let decoded = instruction::BonusBatch::deserialize(&mut payload).unwrap();
    assert_eq!(
        (decoded.lam, decoded.expected_count, decoded.records),
        (lam, 4, records[4..8].to_vec())
    );
    let close =
        crank_instruction(&market, CRANKER, lam, &CrankStep::Close { restart: true }).unwrap();
    assert_eq!(close.data, instruction::CloseBonusPass::DISCRIMINATOR);
    assert_eq!(close.accounts[1].pubkey, pass);
    assert!(crank_instruction(&market, CRANKER, lam, &CrankStep::Done).is_none());
    assert!(crank_instruction(&market, CRANKER, lam, &CrankStep::Wait).is_none());
    let fallback = fallback_instruction(&market);
    assert_eq!(fallback.data, instruction::BonusFallback::DISCRIMINATOR);
    assert!(fallback.accounts.iter().all(|meta| !meta.is_signer));
    let enable = enable_instruction(&market, wallet(7));
    assert_eq!(enable.accounts[1].pubkey, address);
    assert!(enable.accounts[2].is_signer && enable.accounts[2].pubkey == wallet(7));
    assert!(lam <= CAP_Q);
}

#[test]
fn program_errors_map_to_driver_actions() {
    // The numeric codes the driver sees on the wire.
    let pins = [
        (MarketError::BonusNotEnabled, 7000, ErrorClass::Permanent),
        (MarketError::BonusAlreadyEnabled, 7001, ErrorClass::Final),
        (MarketError::BonusHasBuys, 7002, ErrorClass::Permanent),
        (MarketError::BonusInvalidLayout, 7003, ErrorClass::Bug),
        (MarketError::BonusAlreadyFinal, 7005, ErrorClass::Final),
        (MarketError::BonusTooEarly, 7007, ErrorClass::RetryLater),
        (MarketError::BonusPassMismatch, 7008, ErrorClass::Resync),
        (MarketError::BonusTooManyRecords, 7009, ErrorClass::Bug),
        (MarketError::BonusChainMismatch, 7010, ErrorClass::Bug),
        (MarketError::BonusInvalidRecord, 7011, ErrorClass::Bug),
        (MarketError::BonusLamTooHigh, 7012, ErrorClass::Bug),
        (MarketError::BonusLamNotTight, 7013, ErrorClass::Bug),
        (MarketError::BonusOverflow, 7014, ErrorClass::Bug),
        (MarketError::InvalidStatus, 6500, ErrorClass::Resync),
        (MarketError::NotResolved, 6609, ErrorClass::Resync),
        (MarketError::UnauthorizedCreator, 6200, ErrorClass::Bug),
        (MarketError::InvalidOwner, 6300, ErrorClass::Bug),
    ];
    for (error, code, class) in pins {
        assert_eq!(u32::from(error), code);
        assert_eq!(classify_program_error(code), class, "{code}");
    }
    // Anchor's AccountNotInitialized: the pass is already gone, read again.
    assert_eq!(classify_program_error(3012), ErrorClass::Resync);
    assert_eq!(classify_program_error(3007), ErrorClass::Resync);
    // System transfer of an underfunded cranker, a seeds constraint.
    assert_eq!(classify_program_error(1), ErrorClass::Runtime);
    assert_eq!(classify_program_error(2006), ErrorClass::Runtime);
}

#[test]
fn the_fallback_deadline_is_seven_days_after_resolution() {
    let (market, _, _) = resolved();
    let resolved_ts = MarketBonus::decode(&market._reserved).unwrap().resolved_ts;
    assert_eq!(
        fallback_deadline(&market),
        Ok(resolved_ts + bonus::FALLBACK_SECS)
    );
    let (paused, _, _) = accounts(false);
    assert_eq!(
        fallback_deadline(&paused),
        Err(BonusKeeperError::NotResolved)
    );
    let mut fields = MarketBonus::decode(&market._reserved).unwrap();
    fields.resolved_ts = i64::MAX;
    let mut late = market;
    late._reserved = fields.encode();
    assert_eq!(fallback_deadline(&late), Err(BonusKeeperError::Timeline));
}
