//! CP5 treasury controls against the actual local SBF program and SPL balances.

use anchor_lang::{
    AccountDeserialize, AnchorDeserialize, Discriminator, InstructionData, ToAccountMetas,
};
use curve_math::claim_floor;
use flashpoint_market::{
    accounts,
    events::TreasuryWithdrawn,
    instruction,
    instructions::{config::InitAuthorities, config::SetAuthoritiesArgs, create::CreateMarketArgs},
    state::{self, Config, Market, Position},
    ID,
};
use litesvm::{
    types::{FailedTransactionMetadata, TransactionMetadata},
    LiteSVM,
};
use local_harness::{
    build_legacy_transaction,
    program_fixture::{load_market, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, transfer_checked_ix, TOKEN},
    RoleKeys,
};
use solana_instruction::{AccountMeta, Instruction};
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const GROSS: u64 = 400_001;
const INITIAL: u64 = 5_000_000;
const WRONG_ROLE: u32 = 6701; // MarketError::UnauthorizedTreasuryAdmin
const WRONG_STATUS: u32 = 6700; // MarketError::NotResolved
const EXCEEDS_AVAILABLE: u32 = 6702; // MarketError::ExceedsAvailable
const WRONG_DESTINATION: u32 = 6704; // MarketError::InvalidTreasuryDestination

struct Scenario {
    svm: LiteSVM,
    roles: RoleKeys,
    buyer: Keypair,
    mint: Pubkey,
    source: Pubkey,
    treasury: Pubkey,
    config: Pubkey,
    referral_vault: Pubkey,
    program_data: Pubkey,
    market: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
    position: Pubkey,
    nonce: u64,
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn assert_custom(failure: FailedTransactionMetadata, code: u32) {
    assert_eq!(
        failure.err,
        TransactionError::InstructionError(2, InstructionError::Custom(code)),
        "exact market error after two ComputeBudget instructions: {failure:?}"
    );
}

fn treasury_event(meta: &TransactionMetadata) -> TreasuryWithdrawn {
    let events = meta
        .inner_instructions
        .iter()
        .flatten()
        .filter_map(|inner| {
            let bytes = &inner.instruction.data;
            if bytes.len() >= 16 && bytes[8..16] == TreasuryWithdrawn::DISCRIMINATOR[..] {
                TreasuryWithdrawn::try_from_slice(&bytes[16..]).ok()
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 1, "one TreasuryWithdrawn CPI event");
    events.into_iter().next().unwrap()
}

impl Scenario {
    fn new() -> Self {
        let (mut svm, _) = load_market();
        let roles = RoleKeys::new();
        let buyer = Keypair::new();
        for key in [
            roles.payer.pubkey(),
            roles.admin.pubkey(),
            roles.creator.pubkey(),
            roles.resolver.pubkey(),
            roles.pauser.pubkey(),
            roles.random.pubkey(),
            buyer.pubkey(),
        ] {
            svm.airdrop(&key, 10_000_000_000)
                .expect("fund local signer");
        }
        let tokens = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &buyer,
            Some(&roles.payer.pubkey()),
            &roles.admin.pubkey(),
            INITIAL,
        );
        let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
        let config = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID).0;
        let referral_vault = Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID).0;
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
        let id = market_client::market_id(
            args.source_id,
            args.fixture_id,
            args.template_id,
            args.template_version,
            &args.question_key,
            &args.birth_ref,
        );
        let market = Pubkey::find_program_address(&[state::seeds::MARKET, &id], &ID).0;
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
        let position = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                buyer.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
        let mut scenario = Self {
            svm,
            roles,
            buyer,
            mint: tokens.mint,
            source: tokens.source,
            treasury: tokens.destination,
            config,
            referral_vault,
            program_data,
            market,
            active_slot,
            vault,
            position,
            nonce: 0,
        };
        scenario.init_config();
        scenario.create_market(args);
        scenario.open_position();
        assert_eq!(scenario.market().status, state::status::OPEN);
        scenario
    }

    #[allow(clippy::result_large_err)]
    fn send(
        &mut self,
        signer: &Keypair,
        instructions: &[Instruction],
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let checked = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[signer],
            instructions,
            1_400_000,
            self.nonce,
        )
        .expect("signed local packet fits 1232 bytes");
        send_legacy_transaction(&mut self.svm, checked)
    }

    fn market(&self) -> Market {
        let account = self.svm.get_account(&self.market).expect("Market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("Market deserializes")
    }

    fn config(&self) -> Config {
        let account = self.svm.get_account(&self.config).expect("Config exists");
        Config::try_deserialize(&mut account.data.as_slice()).expect("Config deserializes")
    }

    fn position(&self, address: Pubkey) -> Position {
        let account = self.svm.get_account(&address).expect("Position exists");
        Position::try_deserialize(&mut account.data.as_slice()).expect("Position deserializes")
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
        self.send(&signer, &[ix]).expect("initialize Config");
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
        self.send(&signer, &[ix]).expect("create Market");
    }

    fn open_position(&mut self) {
        self.open_position_for(self.buyer.pubkey(), self.position);
    }

    fn open_position_for(&mut self, authority: Pubkey, position: Pubkey) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: self.roles.payer.pubkey(),
                market: self.market,
                authority,
                position,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        };
        let signer = self.roles.payer.insecure_clone();
        self.send(&signer, &[ix]).expect("open buyer Position");
    }

    fn buy(&mut self) {
        let buyer = self.buyer.insecure_clone();
        self.buy_for(&buyer, self.source, self.position, GROSS, 1);
        assert_eq!(self.balance(self.vault), GROSS);
    }

    fn buy_referred(&mut self) {
        let referrer = self.roles.random.pubkey();
        let accrual = Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                self.market.as_ref(),
                referrer.as_ref(),
            ],
            &ID,
        )
        .0;
        let open = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: self.roles.payer.pubkey(),
                market: self.market,
                referrer,
                referral_accrual: accrual,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        };
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, &[open]).expect("open referral accrual");
        let buy = Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: self.market,
                position: self.position,
                buyer: self.buyer.pubkey(),
                buyer_token: self.source,
                vault: self.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: Some(accrual),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome: 0,
                gross: GROSS,
                min_shares: 1,
                expected_epoch: 0,
                client_intent_id: [3; 16],
                referrer: Some(referrer),
            }
            .data(),
        };
        let buyer = self.buyer.insecure_clone();
        self.send(&buyer, &[buy]).expect("referred buy");
        assert_eq!(self.balance(self.vault), GROSS);
    }

    fn buy_for(
        &mut self,
        buyer: &Keypair,
        buyer_token: Pubkey,
        position: Pubkey,
        gross: u64,
        intent: u8,
    ) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: self.market,
                position,
                buyer: buyer.pubkey(),
                buyer_token,
                vault: self.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: None,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome: 0,
                gross,
                min_shares: 1,
                expected_epoch: 0,
                client_intent_id: [intent; 16],
                referrer: None,
            }
            .data(),
        };
        self.send(buyer, &[ix]).expect("buy winning shares");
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
        self.send(&signer, &[ix]).expect("pause Market");
        assert_eq!(self.market().status, state::status::PAUSED);
    }

    fn resolve(&mut self) {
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
                outcome: 0,
                resolution_ref: [6; 32],
            }
            .data(),
        };
        let signer = self.roles.resolver.insecure_clone();
        self.send(&signer, &[ix]).expect("resolve winning outcome");
        assert_eq!(self.market().status, state::status::RESOLVED);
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
                resolution_ref: [7; 32],
            }
            .data(),
        };
        let signer = self.roles.resolver.insecure_clone();
        self.send(&signer, &[ix]).expect("VOID paused Market");
        assert_eq!(self.market().status, state::status::VOID);
    }

    fn withdraw_ix(&self, admin: Pubkey, destination: Pubkey, amount: u64) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::WithdrawTreasury {
                config: self.config,
                market: self.market,
                admin,
                vault: self.vault,
                destination,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::WithdrawTreasury { amount }.data(),
        }
    }

    fn withdraw(&mut self, amount: u64) -> TransactionMetadata {
        let ix = self.withdraw_ix(
            self.roles.admin.pubkey(),
            self.config().treasury_destination,
            amount,
        );
        let signer = self.roles.admin.insecure_clone();
        self.send(&signer, &[ix])
            .expect("admin withdraws accrued treasury amount")
    }

    fn settle_for(&mut self, authority: &Keypair, position: Pubkey, destination: Pubkey) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: self.market,
                position,
                authority: authority.pubkey(),
                vault: self.vault,
                destination,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SettlePosition {}.data(),
        };
        self.send(authority, &[ix])
            .expect("winning Position settles exactly once");
    }

    fn available(&self) -> u64 {
        let market = self.market();
        market
            .fee_locked
            .checked_sub(market.cashback_accrued)
            .and_then(|v| v.checked_sub(market.referral_accrued))
            .and_then(|v| v.checked_sub(market.treasury_withdrawn))
            .expect("test market has a nonnegative available fee")
    }

    fn resolved_with_purchase() -> Self {
        let mut scenario = Self::new();
        scenario.buy();
        scenario.pause();
        scenario.resolve();
        scenario
    }

    fn create_token_account(&mut self, owner: Pubkey) -> Pubkey {
        let account = Keypair::new();
        let address = account.pubkey();
        let mut create_data = vec![0u8; 4]; // SystemInstruction::CreateAccount
        create_data.extend_from_slice(&3_000_000u64.to_le_bytes());
        create_data.extend_from_slice(&165u64.to_le_bytes());
        create_data.extend_from_slice(TOKEN.as_ref());
        let create = Instruction {
            program_id: SYSTEM,
            accounts: vec![
                AccountMeta::new(self.roles.payer.pubkey(), true),
                AccountMeta::new(address, true),
            ],
            data: create_data,
        };
        self.send(&account, &[create])
            .expect("create another classic SPL account");
        let mut init_data = vec![18u8]; // TokenInstruction::InitializeAccount3
        init_data.extend_from_slice(owner.as_ref());
        let init = Instruction {
            program_id: TOKEN,
            accounts: vec![
                AccountMeta::new(address, false),
                AccountMeta::new_readonly(self.mint, false),
            ],
            data: init_data,
        };
        let signer = self.roles.payer.insecure_clone();
        self.send(&signer, &[init])
            .expect("initialize another classic SPL account");
        address
    }

    fn set_treasury_destination(&mut self, new_destination: Pubkey) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::SetAuthorities {
                config: self.config,
                admin: self.roles.admin.pubkey(),
                new_admin: self.roles.admin.pubkey(),
                treasury_destination: new_destination,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SetAuthorities {
                args: SetAuthoritiesArgs {
                    admin: self.roles.admin.pubkey(),
                    creator_authority: self.roles.creator.pubkey(),
                    resolver_authority: self.roles.resolver.pubkey(),
                    pauser_authority: self.roles.pauser.pubkey(),
                },
            }
            .data(),
        };
        let signer = self.roles.admin.insecure_clone();
        self.send(&signer, &[ix])
            .expect("rotate current Config treasury destination");
        assert_eq!(self.config().treasury_destination, new_destination);
    }
}

#[test]
fn treasury_non_authority() {
    let mut s = Scenario::resolved_with_purchase();
    let available = s.available();
    assert!(available > 0);
    let signers = [
        s.roles.creator.insecure_clone(),
        s.roles.resolver.insecure_clone(),
        s.roles.pauser.insecure_clone(),
        s.roles.payer.insecure_clone(),
        s.roles.random.insecure_clone(),
        s.buyer.insecure_clone(),
    ];
    for signer in signers {
        let before_market = s.market();
        let before_vault = s.balance(s.vault);
        let before_treasury = s.balance(s.treasury);
        let ix = s.withdraw_ix(signer.pubkey(), s.treasury, 1);
        assert_custom(s.send(&signer, &[ix]).unwrap_err(), WRONG_ROLE);
        let after = s.market();
        assert_eq!(after.treasury_withdrawn, before_market.treasury_withdrawn);
        assert_eq!(after.event_seq, before_market.event_seq);
        assert_eq!(s.balance(s.vault), before_vault);
        assert_eq!(s.balance(s.treasury), before_treasury);
    }
    let before = s.balance(s.treasury);
    s.withdraw(1); // Same market and amount with the configured admin is valid.
    assert_eq!(s.balance(s.treasury), before + 1);
    assert_eq!(s.available(), available - 1);
}

#[test]
fn treasury_before_resolve_rejected() {
    let mut s = Scenario::new();
    s.buy();
    let admin = s.roles.admin.insecure_clone();
    let ix = s.withdraw_ix(admin.pubkey(), s.treasury, 1);
    assert_custom(
        s.send(&admin, std::slice::from_ref(&ix)).unwrap_err(),
        WRONG_STATUS,
    );
    assert_eq!(s.market().status, state::status::OPEN);
    s.pause();
    assert_custom(s.send(&admin, &[ix]).unwrap_err(), WRONG_STATUS);
    assert_eq!(s.market().treasury_withdrawn, 0);
    assert_eq!(s.balance(s.vault), GROSS);
    s.resolve();
    s.withdraw(1); // Identical amount is available after terminal RESOLVED.
    assert_eq!(s.market().treasury_withdrawn, 1);
}

#[test]
fn treasury_in_void_rejected() {
    let mut s = Scenario::new();
    s.buy();
    s.pause();
    s.void();
    let admin = s.roles.admin.insecure_clone();
    let ix = s.withdraw_ix(admin.pubkey(), s.treasury, 1);
    assert_custom(s.send(&admin, &[ix]).unwrap_err(), WRONG_STATUS);
    assert_eq!(s.market().treasury_withdrawn, 0);
    assert_eq!(s.balance(s.vault), GROSS);
    let mut resolved = Scenario::resolved_with_purchase(); // RESOLVED positive control.
    resolved.withdraw(1);
    assert_eq!(resolved.market().treasury_withdrawn, 1);
}

#[test]
fn treasury_counter_based() {
    let mut s = Scenario::new();
    s.buy_referred();
    s.pause();
    s.resolve();
    let available = s.available();
    let before = s.market();
    assert_eq!(before.referral_accrued, GROSS / 200);
    assert_eq!(before.cashback_accrued, GROSS / 200);
    assert!(available > 0);
    let vault_before = s.balance(s.vault);
    let destination_before = s.balance(s.treasury);
    let admin = s.roles.admin.insecure_clone();
    let too_much = s.withdraw_ix(admin.pubkey(), s.treasury, available + 1);
    assert_custom(s.send(&admin, &[too_much]).unwrap_err(), EXCEEDS_AVAILABLE);
    assert_eq!(s.market().treasury_withdrawn, 0);
    assert_eq!(s.balance(s.vault), vault_before);
    assert_eq!(s.balance(s.treasury), destination_before);

    let meta = s.withdraw(available);
    let after = s.market();
    assert_eq!(after.treasury_withdrawn, available);
    assert_eq!(after.event_seq, before.event_seq + 1);
    assert_eq!(s.balance(s.vault), vault_before - available);
    assert_eq!(s.balance(s.treasury), destination_before + available);
    let event = treasury_event(&meta);
    assert_eq!(event.envelope.market, s.market);
    assert_eq!(event.envelope.event_seq, after.event_seq);
    assert_eq!(event.destination, s.treasury);
    assert_eq!(event.amount, available);
    assert_eq!(s.available(), 0);
}

#[test]
fn treasury_twice_no_double() {
    let mut s = Scenario::resolved_with_purchase();
    let total = s.available();
    let first = total / 2;
    assert!(first > 0 && first < total);
    let original_vault = s.balance(s.vault);
    let original_treasury = s.balance(s.treasury);
    s.withdraw(first);
    assert_eq!(s.available(), total - first);
    s.withdraw(total - first);
    assert_eq!(s.available(), 0);
    assert_eq!(s.market().treasury_withdrawn, total);
    assert_eq!(s.balance(s.vault), original_vault - total);
    assert_eq!(s.balance(s.treasury), original_treasury + total);
    let after = s.market();
    let admin = s.roles.admin.insecure_clone();
    let ix = s.withdraw_ix(admin.pubkey(), s.treasury, 1);
    assert_custom(s.send(&admin, &[ix]).unwrap_err(), EXCEEDS_AVAILABLE);
    assert_eq!(s.market().treasury_withdrawn, total);
    assert_eq!(s.market().event_seq, after.event_seq);
    assert_eq!(s.balance(s.vault), original_vault - total);
}

#[test]
fn treasury_ignores_donations_and_dust() {
    let mut s = Scenario::new();
    s.buy();
    let second_buyer = Keypair::new();
    s.svm
        .airdrop(&second_buyer.pubkey(), 10_000_000_000)
        .expect("fund second local signer");
    let second_source = s.create_token_account(second_buyer.pubkey());
    let fund_second = transfer_checked_ix(
        &s.source,
        &s.mint,
        &second_source,
        &s.buyer.pubkey(),
        1_000_000,
        state::USDC_DECIMALS,
    );
    let buyer = s.buyer.insecure_clone();
    s.send(&buyer, &[fund_second])
        .expect("fund distinct second buyer with the same mint");
    let second_position = Pubkey::find_program_address(
        &[
            state::seeds::POSITION,
            s.market.as_ref(),
            second_buyer.pubkey().as_ref(),
        ],
        &ID,
    )
    .0;
    s.open_position_for(second_buyer.pubkey(), second_position);
    s.buy_for(&second_buyer, second_source, second_position, GROSS + 2, 2);
    s.pause();
    s.resolve();

    let available = s.available();
    let before = s.market();
    let first = s.position(s.position);
    let second = s.position(second_position);
    let first_winnings = claim_floor(before.r_final, first.shares[0], before.s_winner)
        .expect("first claim fits u64");
    let second_winnings = claim_floor(before.r_final, second.shares[0], before.s_winner)
        .expect("second claim fits u64");
    let dust = before.r_final - first_winnings - second_winnings;
    assert_eq!(
        dust, 1,
        "two rounded winning claims leave one micro of dust"
    );
    let donation = 17_777;
    let transfer = transfer_checked_ix(
        &s.source,
        &s.mint,
        &s.vault,
        &s.buyer.pubkey(),
        donation,
        state::USDC_DECIMALS,
    );
    let buyer = s.buyer.insecure_clone();
    s.send(&buyer, &[transfer])
        .expect("donate real SPL tokens to Market vault");
    assert_eq!(s.balance(s.vault), GROSS + (GROSS + 2) + donation);
    let donated = s.market();
    assert_eq!(donated.event_seq, before.event_seq);
    assert_eq!(donated.fee_locked, before.fee_locked);
    assert_eq!(donated.reserve_r, before.reserve_r);
    assert_eq!(s.available(), available);

    let admin = s.roles.admin.insecure_clone();
    let ix = s.withdraw_ix(admin.pubkey(), s.treasury, available + 1);
    assert_custom(s.send(&admin, &[ix]).unwrap_err(), EXCEEDS_AVAILABLE);
    let buyer = s.buyer.insecure_clone();
    s.settle_for(&buyer, s.position, s.source);
    s.settle_for(&second_buyer, second_position, second_source);
    let after_claims = s.market();
    assert_eq!(after_claims.paid_winnings, before.r_final - dust);
    assert_eq!(after_claims.paid_cashback, before.cashback_accrued);
    assert_eq!(s.balance(s.vault), available + donation + dust);
    let ix = s.withdraw_ix(admin.pubkey(), s.treasury, available + 1);
    assert_custom(s.send(&admin, &[ix]).unwrap_err(), EXCEEDS_AVAILABLE);
    s.withdraw(available); // Fee entitlement remains valid, without using donation.
    assert_eq!(s.balance(s.vault), donation + dust);
    assert_eq!(s.available(), 0);
    let ix = s.withdraw_ix(admin.pubkey(), s.treasury, 1);
    assert_custom(s.send(&admin, &[ix]).unwrap_err(), EXCEEDS_AVAILABLE);
}

#[test]
fn treasury_destination_pinned() {
    let mut s = Scenario::resolved_with_purchase();
    let old_destination = s.treasury;
    let new_destination = s.create_token_account(s.roles.admin.pubkey());
    assert_eq!(s.balance(new_destination), 0);
    s.set_treasury_destination(new_destination);
    let admin = s.roles.admin.insecure_clone();
    let before = s.market();
    let ix = s.withdraw_ix(admin.pubkey(), old_destination, 1);
    assert_custom(s.send(&admin, &[ix]).unwrap_err(), WRONG_DESTINATION);
    assert_eq!(s.market().event_seq, before.event_seq);
    assert_eq!(s.balance(old_destination), 0);
    assert_eq!(s.balance(new_destination), 0);

    let meta = s.withdraw(1);
    assert_eq!(s.balance(old_destination), 0);
    assert_eq!(s.balance(new_destination), 1);
    assert_eq!(s.market().treasury_withdrawn, 1);
    let event = treasury_event(&meta);
    assert_eq!(event.destination, new_destination);
    assert_eq!(event.amount, 1);
}
