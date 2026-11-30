//! CP6 AC-7 properties over the actual market ELF and classic SPL balances.
//! Generated inputs are constrained to valid buys; no `prop_assume!` hides failures.

use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, Market, Position, ReferralAccrual},
    ID,
};
use litesvm::LiteSVM;
use local_harness::{
    build_legacy_transaction,
    program_fixture::{load_market, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, transfer_checked_ix, TOKEN},
    RoleKeys,
};
use proptest::{
    prelude::*,
    test_runner::{FileFailurePersistence, TestCaseResult},
};
use solana_instruction::{AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const INITIAL: u64 = 30_000_000;
const SECOND_FUNDING: u64 = 10_000_000;
const PROP_SBF_CASES: u32 = 16;
const PROP_MATH_CASES: u32 = 512;

fn config(cases: u32) -> ProptestConfig {
    ProptestConfig {
        cases,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/proptest-regressions/financial_properties.txt"
        )))),
        ..ProptestConfig::default()
    }
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn market_address(args: &CreateMarketArgs) -> Pubkey {
    let market_id = market_client::market_id(
        args.source_id,
        args.fixture_id,
        args.template_id,
        args.template_version,
        &args.question_key,
        &args.birth_ref,
    );
    Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID).0
}

fn position_address(market: Pubkey, authority: Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[state::seeds::POSITION, market.as_ref(), authority.as_ref()],
        &ID,
    )
    .0
}

struct Scenario {
    svm: LiteSVM,
    roles: RoleKeys,
    buyers: [Keypair; 2],
    sources: [Pubkey; 2],
    positions: [Pubkey; 2],
    mint: Pubkey,
    treasury: Pubkey,
    config: Pubkey,
    referral_vault: Pubkey,
    program_data: Pubkey,
    market: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
    referral_accrual: Pubkey,
    donations: u64,
    nonce: u64,
}

impl Scenario {
    fn new() -> Self {
        let (mut svm, _) = load_market();
        let roles = RoleKeys::new();
        let buyers = [Keypair::new(), Keypair::new()];
        for key in [
            roles.admin.pubkey(),
            roles.creator.pubkey(),
            roles.resolver.pubkey(),
            roles.pauser.pubkey(),
            roles.payer.pubkey(),
            buyers[0].pubkey(),
            buyers[1].pubkey(),
        ] {
            svm.airdrop(&key, 10_000_000_000)
                .expect("fund synthetic local signer");
        }
        let tokens = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &buyers[0],
            Some(&roles.payer.pubkey()),
            &roles.admin.pubkey(),
            INITIAL,
        );
        let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
        let args = CreateMarketArgs {
            source_id: 1,
            fixture_id: 77,
            template_id: 2,
            template_version: 1,
            question_key: [3; 32],
            birth_ref: [4; 32],
            terms_hash: [5; 32],
            k: 2,
            admission_deadline_slot: 0,
        };
        let market = market_address(&args);
        let active_slot = Pubkey::find_program_address(
            &[
                state::seeds::ACTIVE_SLOT,
                &[args.source_id],
                &args.fixture_id.to_le_bytes(),
                &args.template_id.to_le_bytes(),
                &args.question_key,
            ],
            &ID,
        )
        .0;
        let vault = Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID).0;
        let positions = [
            position_address(market, buyers[0].pubkey()),
            position_address(market, buyers[1].pubkey()),
        ];
        let referral_accrual = Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                market.as_ref(),
                roles.random.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
        let mut scenario = Self {
            svm,
            roles,
            buyers,
            sources: [tokens.source, Pubkey::default()],
            positions,
            mint: tokens.mint,
            treasury: tokens.destination,
            config: Pubkey::find_program_address(&[state::seeds::CONFIG], &ID).0,
            referral_vault: Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID).0,
            program_data,
            market,
            active_slot,
            vault,
            referral_accrual,
            donations: 0,
            nonce: 0,
        };
        scenario.init_config();
        scenario.create_market(args);
        scenario.open_position(0);
        scenario.open_position(1);
        scenario.open_referral_accrual();
        scenario.sources[1] = scenario.create_second_source();
        scenario
    }

    fn send(&mut self, signer: &Keypair, ix: Instruction) {
        self.nonce += 1;
        let checked = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[signer],
            &[ix],
            1_400_000,
            self.nonce,
        )
        .expect("signed local packet fits 1232 bytes");
        send_legacy_transaction(&mut self.svm, checked)
            .expect("admissible financial property instruction succeeds");
    }

    fn market(&self) -> Market {
        let account = self.svm.get_account(&self.market).expect("Market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("Market state")
    }

    fn position(&self, index: usize) -> Position {
        let account = self
            .svm
            .get_account(&self.positions[index])
            .expect("Position exists");
        Position::try_deserialize(&mut account.data.as_slice()).expect("Position state")
    }

    fn accrual(&self) -> ReferralAccrual {
        let account = self
            .svm
            .get_account(&self.referral_accrual)
            .expect("ReferralAccrual exists");
        ReferralAccrual::try_deserialize(&mut account.data.as_slice())
            .expect("ReferralAccrual state")
    }

    fn balance(&self, address: Pubkey) -> u64 {
        token_amount(&self.svm, &address)
    }

    fn init_config(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::InitConfig {
                config: self.config,
                referral_vault: self.referral_vault,
                payer: self.roles.payer.pubkey(),
                upgrade_authority: self.roles.admin.pubkey(),
                program_data: self.program_data,
                usdc_mint: self.mint,
                treasury_destination: self.treasury,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::InitConfig {
                authorities: InitAuthorities {
                    admin: self.roles.admin.pubkey(),
                    creator_authority: self.roles.creator.pubkey(),
                    resolver_authority: self.roles.resolver.pubkey(),
                    pauser_authority: self.roles.pauser.pubkey(),
                },
            }
            .data(),
        };
        let signer = self.roles.admin.insecure_clone();
        self.send(&signer, ix);
    }

    fn create_market(&mut self, args: CreateMarketArgs) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::CreateMarket {
                config: self.config,
                creator: self.roles.creator.pubkey(),
                payer: self.roles.payer.pubkey(),
                usdc_mint: self.mint,
                market: self.market,
                active_slot: self.active_slot,
                vault: self.vault,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket { args }.data(),
        };
        let signer = self.roles.creator.insecure_clone();
        self.send(&signer, ix);
    }

    fn open_position(&mut self, index: usize) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: self.roles.payer.pubkey(),
                market: self.market,
                authority: self.buyers[index].pubkey(),
                position: self.positions[index],
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        };
        let signer = self.roles.payer.insecure_clone();
        self.send(&signer, ix);
    }

    fn open_referral_accrual(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: self.roles.payer.pubkey(),
                market: self.market,
                referrer: self.roles.random.pubkey(),
                referral_accrual: self.referral_accrual,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        };
        let signer = self.roles.payer.insecure_clone();
        self.send(&signer, ix);
    }

    fn create_second_source(&mut self) -> Pubkey {
        let token = Keypair::new();
        let mut create_data = vec![0_u8; 4]; // SystemInstruction::CreateAccount
        create_data.extend_from_slice(&3_000_000_u64.to_le_bytes());
        create_data.extend_from_slice(&165_u64.to_le_bytes());
        create_data.extend_from_slice(TOKEN.as_ref());
        let create = Instruction {
            program_id: SYSTEM,
            accounts: vec![
                AccountMeta::new(self.roles.payer.pubkey(), true),
                AccountMeta::new(token.pubkey(), true),
            ],
            data: create_data,
        };
        self.send(&token, create);
        let mut initialize_data = vec![18_u8]; // TokenInstruction::InitializeAccount3
        initialize_data.extend_from_slice(self.buyers[1].pubkey().as_ref());
        let initialize = Instruction {
            program_id: TOKEN,
            accounts: vec![
                AccountMeta::new(token.pubkey(), false),
                AccountMeta::new_readonly(self.mint, false),
            ],
            data: initialize_data,
        };
        let signer = self.roles.payer.insecure_clone();
        self.send(&signer, initialize);
        let fund = transfer_checked_ix(
            &self.sources[0],
            &self.mint,
            &token.pubkey(),
            &self.buyers[0].pubkey(),
            SECOND_FUNDING,
            state::USDC_DECIMALS,
        );
        let signer = self.buyers[0].insecure_clone();
        self.send(&signer, fund);
        token.pubkey()
    }

    fn buy(&mut self, buyer: usize, outcome: u8, gross: u64, referred: bool) {
        let referrer = referred.then(|| self.roles.random.pubkey());
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: self.market,
                position: self.positions[buyer],
                buyer: self.buyers[buyer].pubkey(),
                buyer_token: self.sources[buyer],
                vault: self.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: referred.then_some(self.referral_accrual),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome,
                gross,
                min_shares: 1,
                expected_epoch: self.market().epoch,
                client_intent_id: [u8::try_from(self.nonce % 251).expect("bounded nonce"); 16],
                referrer,
            }
            .data(),
        };
        let signer = self.buyers[buyer].insecure_clone();
        self.send(&signer, ix);
    }

    fn donate(&mut self, amount: u64) {
        let ix = transfer_checked_ix(
            &self.sources[0],
            &self.mint,
            &self.vault,
            &self.buyers[0].pubkey(),
            amount,
            state::USDC_DECIMALS,
        );
        let signer = self.buyers[0].insecure_clone();
        self.send(&signer, ix);
        self.donations += amount;
    }

    fn pause(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market: self.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        };
        let signer = self.roles.pauser.insecure_clone();
        self.send(&signer, ix);
    }

    fn resume(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Resume {
                config: self.config,
                market: self.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resume {
                expected_lifecycle_seq: self.market().lifecycle_seq,
            }
            .data(),
        };
        let signer = self.roles.pauser.insecure_clone();
        self.send(&signer, ix);
    }

    fn resolve(&mut self, outcome: u8) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Resolve {
                config: self.config,
                market: self.market,
                active_slot: self.active_slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resolve {
                expected_lifecycle_seq: self.market().lifecycle_seq,
                outcome,
                resolution_ref: [11; 32],
            }
            .data(),
        };
        let signer = self.roles.resolver.insecure_clone();
        self.send(&signer, ix);
    }

    fn void(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Void {
                config: self.config,
                market: self.market,
                active_slot: self.active_slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Void {
                expected_lifecycle_seq: self.market().lifecycle_seq,
                reason: state::void_reason::FALSE_PREMISE,
                resolution_ref: [12; 32],
            }
            .data(),
        };
        let signer = self.roles.resolver.insecure_clone();
        self.send(&signer, ix);
    }

    fn settle(&mut self, buyer: usize) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: self.market,
                position: self.positions[buyer],
                authority: self.buyers[buyer].pubkey(),
                vault: self.vault,
                destination: self.sources[buyer],
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SettlePosition {}.data(),
        };
        let signer = self.buyers[buyer].insecure_clone();
        self.send(&signer, ix);
    }

    fn withdraw_treasury(&mut self, amount: u64) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::WithdrawTreasury {
                config: self.config,
                market: self.market,
                admin: self.roles.admin.pubkey(),
                vault: self.vault,
                destination: self.treasury,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::WithdrawTreasury { amount }.data(),
        };
        let signer = self.roles.admin.insecure_clone();
        self.send(&signer, ix);
    }

    fn check_account_sums(&self) -> TestCaseResult {
        let market = self.market();
        let positions = [self.position(0), self.position(1)];
        let sum_reserves: u128 = market.outcomes[..usize::from(market.k)]
            .iter()
            .map(|outcome| u128::from(outcome.r))
            .sum();
        prop_assert_eq!(sum_reserves, u128::from(market.reserve_r));
        prop_assert_eq!(
            u128::from(market.reserve_r) + u128::from(market.fee_locked),
            u128::from(market.total_gross)
        );
        prop_assert_eq!(
            positions
                .iter()
                .map(|p| u128::from(p.gross_paid))
                .sum::<u128>(),
            u128::from(market.total_gross)
        );
        prop_assert_eq!(
            positions
                .iter()
                .map(|p| u128::from(p.cashback_accrued))
                .sum::<u128>(),
            u128::from(market.cashback_accrued)
        );
        for outcome in 0..usize::from(market.k) {
            prop_assert_eq!(
                positions.iter().map(|p| p.shares[outcome]).sum::<u128>(),
                market.outcomes[outcome].s,
                "share sum for outcome {}",
                outcome
            );
        }
        prop_assert_eq!(self.accrual().amount, market.referral_accrued);
        prop_assert!(
            u128::from(market.cashback_accrued) + u128::from(market.referral_accrued)
                <= u128::from(market.fee_locked)
        );
        Ok(())
    }

    fn check_vault(&self) -> TestCaseResult {
        let market = self.market();
        prop_assert!(market.paid_winnings <= market.r_final);
        prop_assert!(market.paid_cashback <= market.cashback_accrued);
        prop_assert!(market.referral_swept <= market.referral_accrued);
        prop_assert!(
            u128::from(market.treasury_withdrawn)
                + u128::from(market.cashback_accrued)
                + u128::from(market.referral_accrued)
                <= u128::from(market.fee_locked)
        );
        let outstanding = match market.status {
            state::status::OPEN | state::status::PAUSED => u128::from(market.total_gross),
            state::status::RESOLVED => {
                u128::from(market.r_final - market.paid_winnings) + u128::from(market.fee_locked)
                    - u128::from(market.paid_cashback)
                    - u128::from(market.referral_swept)
                    - u128::from(market.treasury_withdrawn)
            }
            state::status::VOID => {
                prop_assert!(market.paid_refunds <= market.total_gross);
                u128::from(market.total_gross - market.paid_refunds)
            }
            other => {
                prop_assert!(false, "unknown market status {other}");
                unreachable!()
            }
        };
        let actual = u128::from(self.balance(self.vault));
        prop_assert!(actual >= outstanding);
        // The fixture's only untracked inflow is an explicit classic SPL donation.
        // Equality catches unauthorized outflow and accidental donation accounting.
        prop_assert_eq!(actual, outstanding + u128::from(self.donations));
        Ok(())
    }
}

// inventory: positive
#[test]
fn donation_not_trade_reserve() {
    let mut f = Scenario::new();
    f.buy(0, 0, 400_001, true);
    f.buy(1, 0, 400_003, false);
    let before = f.market();
    let balance = f.balance(f.vault);
    let quote_state = (
        before.reserve_r,
        before.fee_locked,
        before.total_gross,
        before.cashback_accrued,
        before.referral_accrued,
        before.event_seq,
        before.outcomes.map(|o| (o.r, o.s, o.p)),
        f.position(0).shares,
        f.accrual().amount,
    );
    f.donate(17_777);
    let after = f.market();
    assert_eq!(f.balance(f.vault), balance + 17_777);
    assert_eq!(
        (
            after.reserve_r,
            after.fee_locked,
            after.total_gross,
            after.cashback_accrued,
            after.referral_accrued,
            after.event_seq,
            after.outcomes.map(|o| (o.r, o.s, o.p)),
            f.position(0).shares,
            f.accrual().amount,
        ),
        quote_state,
        "a direct SPL transfer changes no market curve, trade counter or entitlement"
    );
    f.pause();
    f.resolve(0);
    let resolved = f.market();
    let winners = [f.position(0), f.position(1)];
    let expected = winners.map(|position| {
        curve_math::claim_floor(resolved.r_final, position.shares[0], resolved.s_winner)
            .expect("bounded winning claim")
            + position.cashback_accrued
    });
    let destination_before = [f.balance(f.sources[0]), f.balance(f.sources[1])];
    for buyer in 0..2 {
        f.settle(buyer);
        assert_eq!(
            f.balance(f.sources[buyer]) - destination_before[buyer],
            expected[buyer]
        );
    }
    let final_market = f.market();
    let dust = u128::from(resolved.r_final) - u128::from(final_market.paid_winnings);
    assert!(
        dust < 2,
        "two real SBF winning settlements leave <2 micro of dust"
    );
    f.check_account_sums().unwrap();
    f.check_vault().unwrap();
}

proptest! {
    #![proptest_config(config(PROP_SBF_CASES))]

    // inventory: positive
    #[test]
    fn invariant_vault_ge_outstanding(
        orders in prop::collection::vec((0usize..2, 0u8..2, 200_001u64..500_000, any::<bool>()), 1..5),
        terminal in 0u8..3,
        donation in 1u64..10_000,
        withdraw_all in any::<bool>(),
    ) {
        let mut f = Scenario::new();
        f.check_account_sums()?;
        f.check_vault()?;
        for (buyer, outcome, gross, referred) in orders {
            f.buy(buyer, outcome, gross, referred);
            f.check_account_sums()?;
            f.check_vault()?;
        }
        f.donate(donation);
        f.check_account_sums()?;
        f.check_vault()?;
        f.pause();
        f.check_account_sums()?;
        f.check_vault()?;
        f.resume();
        f.check_account_sums()?;
        f.check_vault()?;
        f.pause();
        f.check_account_sums()?;
        f.check_vault()?;
        if terminal == 2 {
            f.void();
        } else {
            f.resolve(terminal);
        }
        f.check_account_sums()?;
        f.check_vault()?;
        for buyer in 0..2 {
            if f.position(buyer).gross_paid > 0 {
                f.settle(buyer);
                f.check_account_sums()?;
                f.check_vault()?;
            }
        }
        if f.market().status == state::status::RESOLVED {
            let market = f.market();
            let available = market.fee_locked - market.cashback_accrued - market.referral_accrued;
            let amount = if withdraw_all { available } else { available / 2 };
            f.withdraw_treasury(amount);
            f.check_account_sums()?;
            f.check_vault()?;
        }
    }
}

proptest! {
    #![proptest_config(config(PROP_SBF_CASES))]

    // inventory: positive
    #[test]
    fn invariant_positions_sum_equals_market(
        orders in prop::collection::vec((0usize..2, 0u8..2, 200_001u64..500_000, any::<bool>()), 1..7),
        donation in 1u64..10_000,
    ) {
        let mut f = Scenario::new();
        f.check_account_sums()?;
        for (buyer, outcome, gross, referred) in orders {
            f.buy(buyer, outcome, gross, referred);
            f.check_account_sums()?;
            f.check_vault()?;
        }
        f.donate(donation);
        f.check_account_sums()?;
        f.check_vault()?;
    }
}

proptest! {
    #![proptest_config(config(PROP_MATH_CASES))]

    // inventory: positive
    #[test]
    fn overflow_and_dust(
        reserve in prop_oneof![Just(0u64), Just(1), Just(u64::MAX), any::<u64>()],
        gross in prop_oneof![Just(0u64), Just(1), Just(49), Just(50), Just(51), Just(u64::MAX), any::<u64>()],
        shares in prop::collection::vec(1u64..1_000_000_000, 2..9),
    ) {
        let supply: u128 = shares.iter().map(|s| u128::from(*s)).sum();
        let (fee, net) = curve_math::fee_ceil(gross);
        prop_assert_eq!(u128::from(fee) + u128::from(net), u128::from(gross));
        prop_assert_eq!(u128::from(fee), u128::from(gross).div_ceil(50));
        prop_assert!(u128::from(curve_math::referral_part(gross)) * 2 <= u128::from(fee));
        let mut paid = 0u128;
        for share in &shares {
            let claim = curve_math::claim_floor(reserve, u128::from(*share), supply)
                .expect("wide U256 claim fits u64");
            let independent = u128::from(reserve) * u128::from(*share) / supply;
            prop_assert_eq!(u128::from(claim), independent);
            paid += u128::from(claim);
        }
        prop_assert!(paid <= u128::from(reserve));
        prop_assert!(u128::from(reserve) - paid < shares.len() as u128);
    }
}
