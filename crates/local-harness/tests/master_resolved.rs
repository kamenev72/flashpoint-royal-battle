//! CP5 master contracts over the real market ELF and classic SPL balances.

use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, ActiveSlot, Market, Position},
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
use solana_instruction::{AccountMeta, Instruction};
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const INITIAL: u64 = 1_500_000;
const GROSS: u64 = 400_001;
const SECOND_FUNDING: u64 = 500_000;

#[derive(Clone, Copy)]
struct MarketAddresses {
    market: Pubkey,
    slot: Pubkey,
    vault: Pubkey,
}

fn addresses(args: &CreateMarketArgs) -> MarketAddresses {
    let id = market_client::market_id(
        args.source_id,
        args.fixture_id,
        args.template_id,
        args.template_version,
        &args.question_key,
        &args.birth_ref,
    );
    let market = Pubkey::find_program_address(&[state::seeds::MARKET, &id], &ID).0;
    let slot = Pubkey::find_program_address(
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
    MarketAddresses {
        market,
        slot,
        vault,
    }
}

fn position_address(market: Pubkey, authority: Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[state::seeds::POSITION, market.as_ref(), authority.as_ref()],
        &ID,
    )
    .0
}

fn referral_address(market: Pubkey, referrer: Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[
            state::seeds::REFERRAL_ACCRUAL,
            market.as_ref(),
            referrer.as_ref(),
        ],
        &ID,
    )
    .0
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn submit(
    svm: &mut LiteSVM,
    nonce: &mut u64,
    fee_payer: &Keypair,
    other_signers: &[&Keypair],
    ix: Instruction,
) -> Result<(), TransactionError> {
    *nonce += 1;
    let checked = build_legacy_transaction(svm, fee_payer, other_signers, &[ix], 1_400_000, *nonce)
        .expect("signed local packet fits 1232 bytes");
    send_legacy_transaction(svm, checked)
        .map(|_| ())
        .map_err(|failure| failure.err)
}

struct Fixture {
    svm: LiteSVM,
    roles: RoleKeys,
    buyer: Keypair,
    mint: Pubkey,
    source: Pubkey,
    treasury: Pubkey,
    config: Pubkey,
    referral_vault: Pubkey,
    program_data: Pubkey,
    nonce: u64,
}

impl Fixture {
    fn new() -> Self {
        let (mut svm, _) = load_market();
        let roles = RoleKeys::new();
        let buyer = Keypair::new();
        for key in [
            roles.admin.pubkey(),
            roles.creator.pubkey(),
            roles.resolver.pubkey(),
            roles.pauser.pubkey(),
            roles.payer.pubkey(),
            buyer.pubkey(),
        ] {
            svm.airdrop(&key, 10_000_000_000)
                .expect("fund synthetic local signer");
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
        Self {
            svm,
            roles,
            buyer,
            mint: tokens.mint,
            source: tokens.source,
            treasury: tokens.destination,
            config: Pubkey::find_program_address(&[state::seeds::CONFIG], &ID).0,
            referral_vault: Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID).0,
            program_data,
            nonce: 0,
        }
    }

    fn args(question: u8, birth: u8) -> CreateMarketArgs {
        CreateMarketArgs {
            source_id: 1,
            fixture_id: 77,
            template_id: 2,
            template_version: 1,
            question_key: [question; 32],
            birth_ref: [birth; 32],
            terms_hash: [question.wrapping_add(1); 32],
            k: 2,
            admission_deadline_slot: 0,
        }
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
        submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.payer,
            &[&self.roles.admin],
            ix,
        )
        .expect("ProgramData upgrade authority initializes Config");
    }

    fn create_ix(&self, args: &CreateMarketArgs) -> Instruction {
        let m = addresses(args);
        Instruction {
            program_id: ID,
            accounts: accounts::CreateMarket {
                config: self.config,
                creator: self.roles.creator.pubkey(),
                payer: self.roles.payer.pubkey(),
                usdc_mint: self.mint,
                market: m.market,
                active_slot: m.slot,
                vault: m.vault,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket { args: args.clone() }.data(),
        }
    }

    fn create(&mut self, args: &CreateMarketArgs) -> Result<(), TransactionError> {
        let ix = self.create_ix(args);
        submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.payer,
            &[&self.roles.creator],
            ix,
        )
    }

    fn open_position(&mut self, m: MarketAddresses, authority: Pubkey, direct: bool) {
        let payer = if direct {
            self.buyer.pubkey()
        } else {
            self.roles.payer.pubkey()
        };
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer,
                market: m.market,
                authority,
                position: position_address(m.market, authority),
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        };
        let fee_payer = if direct {
            &self.buyer
        } else {
            &self.roles.payer
        };
        submit(&mut self.svm, &mut self.nonce, fee_payer, &[], ix)
            .expect("open one PDA per market and authority");
    }

    fn buy_ix(
        &self,
        m: MarketAddresses,
        buyer: Pubkey,
        source: Pubkey,
        outcome: u8,
        intent: u8,
        referrer: Option<Pubkey>,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: m.market,
                position: position_address(m.market, buyer),
                buyer,
                buyer_token: source,
                vault: m.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: referrer.map(|key| referral_address(m.market, key)),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome,
                gross: GROSS,
                min_shares: 1,
                expected_epoch: self.market(m).epoch,
                client_intent_id: [intent; 16],
                referrer,
            }
            .data(),
        }
    }

    // Keep every transaction identity and signing choice explicit in this fixture.
    #[allow(clippy::too_many_arguments)]
    fn buy(
        &mut self,
        m: MarketAddresses,
        signer: &Keypair,
        source: Pubkey,
        outcome: u8,
        intent: u8,
        direct: bool,
        referrer: Option<Pubkey>,
    ) {
        let ix = self.buy_ix(m, signer.pubkey(), source, outcome, intent, referrer);
        let result = if direct {
            submit(&mut self.svm, &mut self.nonce, signer, &[], ix)
        } else {
            submit(
                &mut self.svm,
                &mut self.nonce,
                &self.roles.payer,
                &[signer],
                ix,
            )
        };
        result.expect("buyer-signed SPL transfer into this market vault");
    }

    fn open_referral_accrual(&mut self, m: MarketAddresses, referrer: Pubkey) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: self.roles.payer.pubkey(),
                market: m.market,
                referrer,
                referral_accrual: referral_address(m.market, referrer),
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        };
        submit(&mut self.svm, &mut self.nonce, &self.roles.payer, &[], ix)
            .expect("open real referral accrual PDA");
    }

    fn pause(&mut self, m: MarketAddresses) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market: m.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        };
        submit(&mut self.svm, &mut self.nonce, &self.roles.pauser, &[], ix)
            .expect("configured pauser pauses market");
    }

    fn resolve(&mut self, m: MarketAddresses, outcome: u8) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Resolve {
                config: self.config,
                market: m.market,
                active_slot: m.slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resolve {
                expected_lifecycle_seq: self.market(m).lifecycle_seq,
                outcome,
                resolution_ref: [9; 32],
            }
            .data(),
        };
        submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.resolver,
            &[],
            ix,
        )
        .expect("configured resolver resolves paused market");
    }

    fn settle_ix(
        &self,
        m: MarketAddresses,
        position_owner: Pubkey,
        authority: Pubkey,
        destination: Pubkey,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: m.market,
                position: position_address(m.market, position_owner),
                authority,
                vault: m.vault,
                destination,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SettlePosition {}.data(),
        }
    }

    fn settle(
        &mut self,
        m: MarketAddresses,
        signer: &Keypair,
        destination: Pubkey,
        direct: bool,
    ) -> Result<(), TransactionError> {
        let ix = self.settle_ix(m, signer.pubkey(), signer.pubkey(), destination);
        if direct {
            submit(&mut self.svm, &mut self.nonce, signer, &[], ix)
        } else {
            submit(
                &mut self.svm,
                &mut self.nonce,
                &self.roles.payer,
                &[signer],
                ix,
            )
        }
    }

    fn market(&self, m: MarketAddresses) -> Market {
        let account = self.svm.get_account(&m.market).expect("market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("market state")
    }

    fn position(&self, m: MarketAddresses, authority: Pubkey) -> Position {
        let address = position_address(m.market, authority);
        let account = self.svm.get_account(&address).expect("position exists");
        Position::try_deserialize(&mut account.data.as_slice()).expect("position state")
    }

    fn active_slot(&self, m: MarketAddresses) -> ActiveSlot {
        let account = self.svm.get_account(&m.slot).expect("active slot exists");
        ActiveSlot::try_deserialize(&mut account.data.as_slice()).expect("slot state")
    }

    fn second_buyer_source(&mut self, buyer: &Keypair) -> Pubkey {
        // Same classic mint, different owner; fund by an executed SPL transfer.
        self.svm
            .airdrop(&buyer.pubkey(), 10_000_000_000)
            .expect("fund second synthetic signer");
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
        submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.payer,
            &[&token],
            create,
        )
        .expect("allocate second token account");
        let mut init_data = vec![18_u8]; // TokenInstruction::InitializeAccount3
        init_data.extend_from_slice(buyer.pubkey().as_ref());
        let initialize = Instruction {
            program_id: TOKEN,
            accounts: vec![
                AccountMeta::new(token.pubkey(), false),
                AccountMeta::new_readonly(self.mint, false),
            ],
            data: init_data,
        };
        submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.payer,
            &[],
            initialize,
        )
        .expect("initialize second token account for same mint");
        let funding = transfer_checked_ix(
            &self.source,
            &self.mint,
            &token.pubkey(),
            &self.buyer.pubkey(),
            SECOND_FUNDING,
            state::USDC_DECIMALS,
        );
        submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.payer,
            &[&self.buyer],
            funding,
        )
        .expect("fund second buyer with real SPL transfer");
        token.pubkey()
    }
}

// inventory: positive
#[test]
fn authorized_create_and_unique_active_market_resolved_path() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(3, 4);
    let m = addresses(&args);
    f.create(&args)
        .expect("configured creator and distinct payer create market");
    assert_eq!(f.active_slot(m).market, m.market);
    assert_eq!(f.active_slot(m).rent_refund_to, f.roles.payer.pubkey());
    let competing_args = Fixture::args(3, 41);
    let competing = addresses(&competing_args);
    assert_eq!(competing.slot, m.slot);
    assert_ne!(competing.market, m.market);
    assert_eq!(
        f.create(&competing_args),
        Err(TransactionError::InstructionError(
            2,
            InstructionError::Custom(0)
        ))
    );
    assert!(f.svm.get_account(&competing.market).is_none());
    assert!(f.svm.get_account(&competing.vault).is_none());

    f.open_position(m, f.buyer.pubkey(), false);
    let buyer = f.buyer.insecure_clone();
    f.buy(m, &buyer, f.source, 0, 1, false, None);
    let before_resolution = f.market(m);
    f.pause(m);
    f.resolve(m, 0);
    let resolved = f.market(m);
    assert!(f.svm.get_account(&m.slot).is_none());
    assert_eq!(resolved.status, state::status::RESOLVED);
    assert_eq!(resolved.winning_outcome, 0);
    assert_eq!(resolved.r_final, before_resolution.reserve_r);
    assert_eq!(resolved.s_winner, before_resolution.outcomes[0].s);
    assert_eq!(resolved.resolution_ref, [9; 32]);
    let winnings = curve_math::claim_floor(
        resolved.r_final,
        f.position(m, buyer.pubkey()).shares[0],
        resolved.s_winner,
    )
    .unwrap();
    assert_eq!(winnings, resolved.r_final);
    f.settle(m, &buyer, f.source, false)
        .expect("buyer receives resolved winnings");
    assert_eq!(f.market(m).paid_winnings, winnings);
    assert_eq!(f.market(m).paid_cashback, 0);
    assert_eq!(f.market(m).paid_refunds, 0);
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL - GROSS + winnings);
    assert_eq!(token_amount(&f.svm, &m.vault), GROSS - winnings);
    assert!(f.position(m, buyer.pubkey()).settled);
}

#[test]
fn buy_after_real_resolved_rejected() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(44, 45);
    let market = addresses(&args);
    f.create(&args).expect("create market");
    f.open_position(market, f.buyer.pubkey(), false);
    let buyer = f.buyer.insecure_clone();
    f.buy(market, &buyer, f.source, 0, 1, false, None);
    f.pause(market);
    f.resolve(market, 0);
    let market_before = f.svm.get_account(&market.market).unwrap();
    let position_before = f
        .svm
        .get_account(&position_address(market.market, buyer.pubkey()))
        .unwrap();
    let source_before = token_amount(&f.svm, &f.source);
    let vault_before = token_amount(&f.svm, &market.vault);
    let ix = f.buy_ix(market, buyer.pubkey(), f.source, 0, 2, None);
    assert_eq!(
        submit(&mut f.svm, &mut f.nonce, &f.roles.payer, &[&buyer], ix),
        Err(TransactionError::InstructionError(
            2,
            InstructionError::Custom(6400)
        ))
    );
    assert_eq!(
        f.svm.get_account(&market.market).unwrap().data,
        market_before.data
    );
    assert_eq!(
        f.svm
            .get_account(&position_address(market.market, buyer.pubkey()))
            .unwrap()
            .data,
        position_before.data
    );
    assert_eq!(token_amount(&f.svm, &f.source), source_before);
    assert_eq!(token_amount(&f.svm, &market.vault), vault_before);
}

// inventory: positive
#[test]
fn native_keypair_without_service_resolved_path() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(5, 6);
    let m = addresses(&args);
    f.create(&args).unwrap();
    let service_before = f.svm.get_account(&f.roles.payer.pubkey()).unwrap().lamports;
    f.open_position(m, f.buyer.pubkey(), true);
    let buyer = f.buyer.insecure_clone();
    f.buy(m, &buyer, f.source, 0, 2, true, None);
    assert_eq!(
        f.svm.get_account(&f.roles.payer.pubkey()).unwrap().lamports,
        service_before
    );
    assert_eq!(f.position(m, buyer.pubkey()).authority, buyer.pubkey());
    assert_eq!(f.position(m, buyer.pubkey()).gross_paid, GROSS);
    f.pause(m);
    f.resolve(m, 0);
    let service_before_claim = f.svm.get_account(&f.roles.payer.pubkey()).unwrap().lamports;
    f.settle(m, &buyer, f.source, true)
        .expect("direct signer claims winnings without service");
    assert_eq!(
        f.svm.get_account(&f.roles.payer.pubkey()).unwrap().lamports,
        service_before_claim
    );
    assert_eq!(
        token_amount(&f.svm, &f.source),
        INITIAL - f.market(m).fee_locked
    );
    assert_eq!(f.market(m).paid_winnings, f.market(m).r_final);
    assert!(f.position(m, buyer.pubkey()).settled);
}

#[test]
fn payer_is_not_position_authority_resolved_path() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(7, 8);
    let m = addresses(&args);
    f.create(&args).unwrap();
    f.open_position(m, f.buyer.pubkey(), false);
    let buyer = f.buyer.insecure_clone();
    f.buy(m, &buyer, f.source, 0, 3, false, None);
    f.pause(m);
    f.resolve(m, 0);
    let source_before = token_amount(&f.svm, &f.source);
    let vault_before = token_amount(&f.svm, &m.vault);
    let market_before = f.svm.get_account(&m.market).unwrap();
    let position_before = f
        .svm
        .get_account(&position_address(m.market, buyer.pubkey()))
        .unwrap();

    let payer_claim = f.settle_ix(m, buyer.pubkey(), f.roles.payer.pubkey(), f.source);
    let failure = submit(&mut f.svm, &mut f.nonce, &f.roles.payer, &[], payer_claim);
    assert_eq!(
        failure,
        Err(TransactionError::InstructionError(
            2,
            InstructionError::Custom(2006)
        ))
    );
    assert_eq!(token_amount(&f.svm, &f.source), source_before);
    assert_eq!(token_amount(&f.svm, &m.vault), vault_before);
    assert_eq!(f.svm.get_account(&m.market).unwrap(), market_before);
    assert_eq!(
        f.svm
            .get_account(&position_address(m.market, buyer.pubkey()))
            .unwrap(),
        position_before
    );
    f.settle(m, &buyer, f.source, false)
        .expect("real position authority positive control");
    assert_eq!(f.market(m).paid_winnings, f.market(m).r_final);
    assert!(f.position(m, buyer.pubkey()).settled);
}

// inventory: positive
#[test]
fn same_authority_aggregates_positions_resolved_path() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(9, 10);
    let m = addresses(&args);
    f.create(&args).unwrap();
    f.open_position(m, f.buyer.pubkey(), false);
    let buyer = f.buyer.insecure_clone();
    let position = position_address(m.market, buyer.pubkey());
    f.buy(m, &buyer, f.source, 0, 4, false, None);
    let first_shares = f.position(m, buyer.pubkey()).shares[0];
    f.buy(m, &buyer, f.source, 0, 5, false, None);
    assert_eq!(position_address(m.market, buyer.pubkey()), position);
    assert!(f.position(m, buyer.pubkey()).shares[0] > first_shares);
    assert_eq!(f.position(m, buyer.pubkey()).buy_count, 2);
    assert_eq!(f.position(m, buyer.pubkey()).gross_paid, 2 * GROSS);
    assert_eq!(f.market(m).total_gross, 2 * GROSS);
    assert_eq!(token_amount(&f.svm, &m.vault), 2 * GROSS);
    f.pause(m);
    f.resolve(m, 0);
    let resolved = f.market(m);
    let winnings = curve_math::claim_floor(
        resolved.r_final,
        f.position(m, buyer.pubkey()).shares[0],
        resolved.s_winner,
    )
    .unwrap();
    assert_eq!(winnings, resolved.r_final);
    f.settle(m, &buyer, f.source, false)
        .expect("one claim on aggregate shares");
    assert_eq!(f.market(m).paid_winnings, winnings);
    assert_eq!(
        token_amount(&f.svm, &f.source),
        INITIAL - 2 * GROSS + winnings
    );
    assert_eq!(token_amount(&f.svm, &m.vault), 2 * GROSS - winnings);
    assert_eq!(
        f.settle(m, &buyer, f.source, false),
        Err(TransactionError::InstructionError(
            2,
            InstructionError::Custom(6601)
        ))
    );
    assert_eq!(f.market(m).paid_winnings, winnings);
}

// inventory: positive
#[test]
fn local_demo_multi_wallet_resolved() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(11, 12);
    let m = addresses(&args);
    f.create(&args).expect("authorized market creation");
    let second_buyer = Keypair::new();
    let second_source = f.second_buyer_source(&second_buyer);
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL - SECOND_FUNDING);
    assert_eq!(token_amount(&f.svm, &second_source), SECOND_FUNDING);
    f.open_position(m, f.buyer.pubkey(), false);
    f.open_position(m, second_buyer.pubkey(), false);
    f.open_referral_accrual(m, f.buyer.pubkey());
    let first_buyer = f.buyer.insecure_clone();
    f.buy(m, &first_buyer, f.source, 0, 6, false, None);
    f.buy(
        m,
        &second_buyer,
        second_source,
        1,
        7,
        false,
        Some(first_buyer.pubkey()),
    );
    let before = f.market(m);
    assert_eq!(before.total_gross, 2 * GROSS);
    assert_eq!(before.buy_count, 2);
    assert_eq!(before.cashback_accrued, GROSS / 200);
    assert_eq!(before.referral_accrued, GROSS / 200);
    assert_eq!(token_amount(&f.svm, &m.vault), 2 * GROSS);
    assert_eq!(
        token_amount(&f.svm, &f.source),
        INITIAL - SECOND_FUNDING - GROSS
    );
    assert_eq!(token_amount(&f.svm, &second_source), SECOND_FUNDING - GROSS);

    f.pause(m);
    f.resolve(m, 0);
    let resolved = f.market(m);
    assert_eq!(resolved.status, state::status::RESOLVED);
    assert_eq!(resolved.r_final, before.reserve_r);
    assert_eq!(resolved.s_winner, before.outcomes[0].s);
    assert!(f.svm.get_account(&m.slot).is_none());
    let first_winnings = curve_math::claim_floor(
        resolved.r_final,
        f.position(m, first_buyer.pubkey()).shares[0],
        resolved.s_winner,
    )
    .unwrap();
    let second_winnings = curve_math::claim_floor(
        resolved.r_final,
        f.position(m, second_buyer.pubkey()).shares[0],
        resolved.s_winner,
    )
    .unwrap();
    assert_eq!(first_winnings, resolved.r_final);
    assert_eq!(second_winnings, 0);
    let losing_cashback = f.position(m, second_buyer.pubkey()).cashback_accrued;
    assert_eq!(losing_cashback, GROSS / 200);
    f.settle(m, &second_buyer, second_source, false)
        .expect("loser receives only accrued cashback");
    f.settle(m, &first_buyer, f.source, false)
        .expect("winner receives frozen reserve share");
    assert_eq!(f.market(m).paid_winnings, first_winnings);
    assert_eq!(f.market(m).paid_cashback, losing_cashback);
    assert_eq!(f.market(m).paid_refunds, 0);
    assert_eq!(
        token_amount(&f.svm, &f.source),
        INITIAL - SECOND_FUNDING - GROSS + first_winnings
    );
    assert_eq!(
        token_amount(&f.svm, &second_source),
        SECOND_FUNDING - GROSS + losing_cashback
    );
    assert_eq!(
        token_amount(&f.svm, &m.vault),
        2 * GROSS - first_winnings - losing_cashback
    );
    assert!(f.position(m, first_buyer.pubkey()).settled);
    assert!(f.position(m, second_buyer.pubkey()).settled);
}
