//! End-to-end CP4 master contracts over real program instructions and SPL balances.

use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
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
    token_fixture::{create_classic_token_accounts, token_amount, TOKEN},
    RoleKeys,
};
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const INITIAL: u64 = 1_500_000;
const GROSS: u64 = 400_001;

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
        .expect("locally signed packet fits 1232 bytes");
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

    fn open_position(&mut self, m: MarketAddresses, direct: bool) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: if direct {
                    self.buyer.pubkey()
                } else {
                    self.roles.payer.pubkey()
                },
                market: m.market,
                authority: self.buyer.pubkey(),
                position: position_address(m.market, self.buyer.pubkey()),
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        };
        let payer = if direct {
            &self.buyer
        } else {
            &self.roles.payer
        };
        submit(&mut self.svm, &mut self.nonce, payer, &[], ix).expect("open buyer position");
    }

    fn open_referral_accrual(&mut self, m: MarketAddresses, referrer: Pubkey) -> Pubkey {
        let referral_accrual = referral_address(m.market, referrer);
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: self.roles.payer.pubkey(),
                market: m.market,
                referrer,
                referral_accrual,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        };
        submit(&mut self.svm, &mut self.nonce, &self.roles.payer, &[], ix)
            .expect("open real referral accrual PDA");
        referral_accrual
    }

    fn buy_ix(
        &self,
        m: MarketAddresses,
        gross: u64,
        intent: u8,
        referrer: Option<Pubkey>,
        referral_accrual: Option<Pubkey>,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: m.market,
                position: position_address(m.market, self.buyer.pubkey()),
                buyer: self.buyer.pubkey(),
                buyer_token: self.source,
                vault: m.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual,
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
                referrer,
            }
            .data(),
        }
    }

    fn buy(&mut self, m: MarketAddresses, gross: u64, intent: u8, direct: bool) {
        let ix = self.buy_ix(m, gross, intent, None, None);
        let result = if direct {
            submit(&mut self.svm, &mut self.nonce, &self.buyer, &[], ix)
        } else {
            submit(
                &mut self.svm,
                &mut self.nonce,
                &self.roles.payer,
                &[&self.buyer],
                ix,
            )
        };
        result.expect("signed buy transfers gross to this market vault");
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

    fn void(&mut self, m: MarketAddresses) {
        let expected = self.market(m).lifecycle_seq;
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Void {
                config: self.config,
                market: m.market,
                active_slot: m.slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Void {
                expected_lifecycle_seq: expected,
                reason: state::void_reason::FALSE_PREMISE,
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
        .expect("configured resolver voids paused market");
    }

    fn settle_ix(&self, m: MarketAddresses, authority: Pubkey, destination: Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: m.market,
                position: position_address(m.market, self.buyer.pubkey()),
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

    fn settle(&mut self, m: MarketAddresses, direct: bool) -> Result<(), TransactionError> {
        let ix = self.settle_ix(m, self.buyer.pubkey(), self.source);
        if direct {
            submit(&mut self.svm, &mut self.nonce, &self.buyer, &[], ix)
        } else {
            submit(
                &mut self.svm,
                &mut self.nonce,
                &self.roles.payer,
                &[&self.buyer],
                ix,
            )
        }
    }

    fn market(&self, m: MarketAddresses) -> Market {
        let account = self.svm.get_account(&m.market).expect("market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("market data")
    }

    fn position(&self, m: MarketAddresses) -> Position {
        let address = position_address(m.market, self.buyer.pubkey());
        let account = self.svm.get_account(&address).expect("position exists");
        Position::try_deserialize(&mut account.data.as_slice()).expect("position data")
    }

    fn active_slot(&self, m: MarketAddresses) -> ActiveSlot {
        let account = self.svm.get_account(&m.slot).expect("active slot exists");
        ActiveSlot::try_deserialize(&mut account.data.as_slice()).expect("active slot data")
    }
}

#[test]
fn authorized_create_and_unique_active_market_void_path() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(3, 4);
    let m = addresses(&args);
    f.create(&args)
        .expect("authorized creator, distinct rent payer");
    assert_eq!(f.active_slot(m).market, m.market);
    assert_eq!(f.active_slot(m).rent_refund_to, f.roles.payer.pubkey());
    assert_eq!(f.market(m).event_seq, 1);
    assert_eq!(token_amount(&f.svm, &m.vault), 0);

    // A new birth cannot bypass the unique active question slot. The failed
    // transaction must roll back its newly allocated Market and Vault too.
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

    // Reusing the entire market identity is also rejected.
    let replay = f.create(&args);
    assert_eq!(
        replay,
        Err(TransactionError::InstructionError(
            2,
            InstructionError::Custom(0)
        ))
    );
    assert_eq!(f.active_slot(m).market, m.market);
    f.open_position(m, false);
    f.buy(m, GROSS, 1, false);
    f.pause(m);
    f.void(m);
    assert!(f.svm.get_account(&m.slot).is_none());
    assert_eq!(f.market(m).status, state::status::VOID);
    f.settle(m, false).expect("buyer receives VOID refund");
    assert_eq!(f.market(m).paid_refunds, GROSS);
    assert_eq!(token_amount(&f.svm, &m.vault), 0);
}

// inventory: positive
#[test]
fn native_keypair_without_service_void_path() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(5, 6);
    let m = addresses(&args);
    f.create(&args).unwrap();
    let service_payer_before = f.svm.get_account(&f.roles.payer.pubkey()).unwrap().lamports;
    f.open_position(m, true); // buyer pays rent and network fee directly
    f.buy(m, GROSS, 2, true); // buyer signs and pays network fee directly
    assert_eq!(
        f.svm.get_account(&f.roles.payer.pubkey()).unwrap().lamports,
        service_payer_before
    );
    assert_eq!(f.position(m).authority, f.buyer.pubkey());
    assert_eq!(f.position(m).gross_paid, GROSS);
    f.pause(m);
    f.void(m);
    f.settle(m, true)
        .expect("native signer claims its own refund");
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL);
    assert_eq!(f.market(m).paid_refunds, GROSS);
    assert!(f.position(m).settled);
}

#[test]
fn payer_is_not_position_authority_void_path() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(7, 8);
    let m = addresses(&args);
    f.create(&args).unwrap();
    f.open_position(m, false); // rent payer differs from position authority
    f.buy(m, GROSS, 3, false);
    f.pause(m);
    f.void(m);
    let source_before = token_amount(&f.svm, &f.source);
    let vault_before = token_amount(&f.svm, &m.vault);

    let payer_claim = f.settle_ix(m, f.roles.payer.pubkey(), f.source);
    let result = submit(&mut f.svm, &mut f.nonce, &f.roles.payer, &[], payer_claim);
    // Position is bound to [market, buyer], independently of who funded rent.
    assert_eq!(
        result,
        Err(TransactionError::InstructionError(
            2,
            InstructionError::Custom(2006)
        ))
    );
    assert_eq!(token_amount(&f.svm, &f.source), source_before);
    assert_eq!(token_amount(&f.svm, &m.vault), vault_before);
    assert!(!f.position(m).settled);

    f.settle(m, false).expect("real authority positive control");
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL);
    assert!(f.position(m).settled);
}

#[test]
fn same_authority_aggregates_positions_void_path() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(9, 10);
    let m = addresses(&args);
    f.create(&args).unwrap();
    f.open_position(m, false);
    let position = position_address(m.market, f.buyer.pubkey());
    f.buy(m, GROSS, 4, false);
    let first_shares = f.position(m).shares[0];
    f.buy(m, GROSS, 5, false);
    assert_eq!(position_address(m.market, f.buyer.pubkey()), position);
    assert!(f.position(m).shares[0] > first_shares);
    assert_eq!(f.position(m).buy_count, 2);
    assert_eq!(f.position(m).gross_paid, 2 * GROSS);
    assert_eq!(f.market(m).total_gross, 2 * GROSS);
    assert_eq!(token_amount(&f.svm, &m.vault), 2 * GROSS);
    f.pause(m);
    f.void(m);
    f.settle(m, false).expect("one aggregate gross refund");
    assert_eq!(f.market(m).paid_refunds, 2 * GROSS);
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL);
    assert_eq!(token_amount(&f.svm, &m.vault), 0);
    assert_eq!(
        f.settle(m, false),
        Err(TransactionError::InstructionError(
            2,
            InstructionError::Custom(6601)
        ))
    );
}

// inventory: positive
#[test]
fn direct_path_enforces_economics() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(11, 12);
    let m = addresses(&args);
    f.create(&args).unwrap();
    f.open_position(m, true);
    f.buy(m, GROSS, 6, true);

    let fee = GROSS.div_ceil(50);
    let market = f.market(m);
    let position = f.position(m);
    assert_eq!(fee, 8_001);
    assert_eq!(market.reserve_r, GROSS - fee);
    assert_eq!(market.outcomes[0].r, GROSS - fee);
    assert_eq!(market.fee_locked, fee);
    assert_eq!(market.total_gross, GROSS);
    assert_eq!(market.cashback_accrued, 0);
    assert_eq!(market.referral_accrued, 0);
    assert_eq!(market.buy_count, 1);
    assert_eq!(position.gross_paid, GROSS);
    assert_eq!(position.shares[0], market.outcomes[0].s);
    assert!(position.shares[0] > 0);
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL - GROSS);
    assert_eq!(token_amount(&f.svm, &m.vault), GROSS);

    f.pause(m);
    f.void(m);
    f.settle(m, true).expect("direct signed gross refund");
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL);
    assert_eq!(market.total_gross, f.market(m).paid_refunds);
    assert_eq!(f.market(m).paid_cashback, 0);
}

// inventory: positive
#[test]
fn create_same_key_after_void_new_birth_ref_ok() {
    let mut f = Fixture::new();
    f.init_config();
    let first_args = Fixture::args(13, 14);
    let first = addresses(&first_args);
    f.create(&first_args).unwrap();
    f.open_position(first, false);
    f.buy(first, GROSS, 7, false);
    f.pause(first);
    f.void(first);
    assert!(f.svm.get_account(&first.slot).is_none());

    let second_args = Fixture::args(13, 15); // same question, new birth_ref
    let second = addresses(&second_args);
    assert_eq!(first.slot, second.slot);
    assert_ne!(first.market, second.market);
    assert_ne!(first.vault, second.vault);
    f.create(&second_args)
        .expect("closed slot admits a new birth for the same question");
    assert_eq!(f.active_slot(second).market, second.market);
    assert_eq!(f.market(second).status, state::status::OPEN);
    assert_eq!(f.market(first).status, state::status::VOID);
    assert_eq!(token_amount(&f.svm, &first.vault), GROSS);
    assert_eq!(token_amount(&f.svm, &second.vault), 0);
    f.settle(first, false)
        .expect("old position remains refundable");
    assert_eq!(token_amount(&f.svm, &first.vault), 0);
    assert_eq!(f.market(second).total_gross, 0);
}

// inventory: positive
#[test]
fn multi_market_isolation() {
    let mut f = Fixture::new();
    f.init_config();
    let a_args = Fixture::args(16, 17);
    let b_args = Fixture::args(18, 19);
    let a = addresses(&a_args);
    let b = addresses(&b_args);
    f.create(&a_args).unwrap();
    f.create(&b_args).unwrap();
    f.open_position(a, false);
    f.open_position(b, false);
    f.buy(a, GROSS, 8, false);
    f.buy(b, GROSS, 9, false);
    assert_ne!(a.market, b.market);
    assert_ne!(a.vault, b.vault);
    assert_eq!(token_amount(&f.svm, &a.vault), GROSS);
    assert_eq!(token_amount(&f.svm, &b.vault), GROSS);
    let b_shares = f.position(b).shares[0];

    f.pause(a);
    f.void(a);
    f.settle(a, false).unwrap();
    assert_eq!(f.market(a).status, state::status::VOID);
    assert!(f.svm.get_account(&a.slot).is_none());
    assert_eq!(token_amount(&f.svm, &a.vault), 0);
    assert_eq!(f.market(b).status, state::status::OPEN);
    assert_eq!(f.market(b).total_gross, GROSS);
    assert_eq!(f.position(b).shares[0], b_shares);
    assert_eq!(token_amount(&f.svm, &b.vault), GROSS);
    assert_eq!(f.active_slot(b).market, b.market);

    f.buy(b, GROSS, 10, false);
    assert_eq!(f.market(b).total_gross, 2 * GROSS);
    assert_eq!(token_amount(&f.svm, &b.vault), 2 * GROSS);
    assert_eq!(f.market(a).paid_refunds, GROSS);
    assert_eq!(f.market(a).total_gross, GROSS);
}

#[test]
fn buy_gross_u64_max_checked_with_referrer() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(20, 21);
    let m = addresses(&args);
    f.create(&args).unwrap();
    f.open_position(m, false);
    let referrer = Pubkey::new_unique();
    let accrual = f.open_referral_accrual(m, referrer);

    // Put the sum exactly one unit beyond u64, as in the no-referrer control.
    // This tests the checked liability path before any SPL transfer.
    let mut market_account = f.svm.get_account(&m.market).unwrap();
    let mut market = f.market(m);
    market.total_gross = 1;
    let mut encoded = Vec::new();
    market.try_serialize(&mut encoded).unwrap();
    assert_eq!(encoded.len(), market_account.data.len());
    market_account.data = encoded;
    f.svm.set_account(m.market, market_account).unwrap();

    let protected = [
        m.market,
        position_address(m.market, f.buyer.pubkey()),
        accrual,
        f.source,
        m.vault,
    ];
    let before: Vec<_> = protected
        .iter()
        .map(|key| f.svm.get_account(key).unwrap())
        .collect();
    let overflow = f.buy_ix(m, u64::MAX, 22, Some(referrer), Some(accrual));
    let failure = submit(
        &mut f.svm,
        &mut f.nonce,
        &f.roles.payer,
        &[&f.buyer],
        overflow,
    );
    assert_eq!(
        failure,
        Err(TransactionError::InstructionError(
            2,
            InstructionError::Custom(6409)
        ))
    );
    for (key, expected) in protected.iter().zip(before) {
        assert_eq!(f.svm.get_account(key).unwrap(), expected, "account {key}");
    }

    // Restore the synthetic counter and prove the same real referral accounts
    // accept an ordinary Buy after the failed overflow transaction.
    let mut market_account = f.svm.get_account(&m.market).unwrap();
    let mut market = f.market(m);
    market.total_gross = 0;
    let mut encoded = Vec::new();
    market.try_serialize(&mut encoded).unwrap();
    assert_eq!(encoded.len(), market_account.data.len());
    market_account.data = encoded;
    f.svm.set_account(m.market, market_account).unwrap();
    let control = f.buy_ix(m, GROSS, 23, Some(referrer), Some(accrual));
    submit(
        &mut f.svm,
        &mut f.nonce,
        &f.roles.payer,
        &[&f.buyer],
        control,
    )
    .expect("valid Buy with the same referrer and accrual");
    let accrual_account = f.svm.get_account(&accrual).unwrap();
    let accrual_state =
        state::ReferralAccrual::try_deserialize(&mut accrual_account.data.as_slice()).unwrap();
    assert_eq!(accrual_state.amount, GROSS / 200);
    assert_eq!(f.market(m).total_gross, GROSS);
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL - GROSS);
    assert_eq!(token_amount(&f.svm, &m.vault), GROSS);
}

#[test]
fn buy_paused_or_terminal_rejected_after_actual_void() {
    let mut f = Fixture::new();
    f.init_config();
    let args = Fixture::args(22, 23);
    let m = addresses(&args);
    f.create(&args).unwrap();
    f.open_position(m, false);
    f.buy(m, GROSS, 24, false);
    assert_eq!(f.market(m).total_gross, GROSS);
    assert_eq!(token_amount(&f.svm, &m.vault), GROSS);

    f.pause(m);
    f.void(m);
    assert_eq!(f.market(m).status, state::status::VOID);
    assert!(f.svm.get_account(&m.slot).is_none());
    let protected = [
        m.market,
        position_address(m.market, f.buyer.pubkey()),
        f.source,
        m.vault,
    ];
    let before: Vec<_> = protected
        .iter()
        .map(|key| f.svm.get_account(key).unwrap())
        .collect();
    let terminal_buy = f.buy_ix(m, GROSS, 25, None, None);
    let failure = submit(
        &mut f.svm,
        &mut f.nonce,
        &f.roles.payer,
        &[&f.buyer],
        terminal_buy,
    );
    assert_eq!(
        failure,
        Err(TransactionError::InstructionError(
            2,
            InstructionError::Custom(6400)
        ))
    );
    for (key, expected) in protected.iter().zip(before) {
        assert_eq!(f.svm.get_account(key).unwrap(), expected, "account {key}");
    }
    assert!(f.svm.get_account(&m.slot).is_none());

    f.settle(m, false)
        .expect("the earlier valid Buy remains refundable after rejected Buy");
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL);
    assert_eq!(token_amount(&f.svm, &m.vault), 0);
}
