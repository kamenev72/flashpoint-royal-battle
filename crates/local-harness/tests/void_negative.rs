//! CP4 controls for substituted VOID/refund accounts and aggregate refunds.

use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, Market, Position},
    ID,
};
use litesvm::{types::FailedTransactionMetadata, LiteSVM};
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
const INITIAL: u64 = 1_500_000;

#[derive(Clone, Copy)]
struct MarketKeys {
    market: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
}

struct Demo {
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

impl Demo {
    fn new() -> Self {
        let (mut svm, _) = load_market();
        let roles = RoleKeys::new();
        let buyer = Keypair::new();
        for key in [
            roles.payer.pubkey(),
            roles.admin.pubkey(),
            roles.creator.pubkey(),
            roles.pauser.pubkey(),
            roles.resolver.pubkey(),
            buyer.pubkey(),
        ] {
            svm.airdrop(&key, 10_000_000_000).expect("fund local role");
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
        let (config, _) = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID);
        let (referral_vault, _) =
            Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID);
        let args = Self::create_args();
        let id = market_client::market_id(
            args.source_id,
            args.fixture_id,
            args.template_id,
            args.template_version,
            &args.question_key,
            &args.birth_ref,
        );
        let (market, _) = Pubkey::find_program_address(&[state::seeds::MARKET, &id], &ID);
        let (active_slot, _) = Pubkey::find_program_address(
            &[
                state::seeds::ACTIVE_SLOT,
                &[args.source_id],
                &args.fixture_id.to_le_bytes(),
                &args.template_id.to_le_bytes(),
                &args.question_key,
            ],
            &ID,
        );
        let (vault, _) = Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID);
        let (position, _) = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                buyer.pubkey().as_ref(),
            ],
            &ID,
        );
        Self {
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
        }
    }

    fn create_args() -> CreateMarketArgs {
        CreateMarketArgs {
            source_id: 1,
            fixture_id: 77,
            template_id: 2,
            template_version: 1,
            question_key: [3; 32],
            birth_ref: [4; 32],
            terms_hash: [5; 32],
            k: 2,
            admission_deadline_slot: 0,
        }
    }

    fn market_keys(args: &CreateMarketArgs) -> MarketKeys {
        let id = market_client::market_id(
            args.source_id,
            args.fixture_id,
            args.template_id,
            args.template_version,
            &args.question_key,
            &args.birth_ref,
        );
        let (market, _) = Pubkey::find_program_address(&[state::seeds::MARKET, &id], &ID);
        let (active_slot, _) = Pubkey::find_program_address(
            &[
                state::seeds::ACTIVE_SLOT,
                &[args.source_id],
                &args.fixture_id.to_le_bytes(),
                &args.template_id.to_le_bytes(),
                &args.question_key,
            ],
            &ID,
        );
        let (vault, _) = Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID);
        MarketKeys {
            market,
            active_slot,
            vault,
        }
    }

    fn second_market(&mut self) -> MarketKeys {
        let mut args = Self::create_args();
        args.fixture_id += 1;
        args.birth_ref = [8; 32];
        let keys = Self::market_keys(&args);
        let ix = self.create_market_ix(args, keys);
        let signer = self.roles.creator.insecure_clone();
        self.send(&signer, ix).expect("second valid market");
        keys
    }

    fn event_authority() -> Pubkey {
        Pubkey::find_program_address(&[b"__event_authority"], &ID).0
    }

    #[allow(clippy::result_large_err)]
    fn send(
        &mut self,
        signer: &Keypair,
        ix: Instruction,
    ) -> Result<litesvm::types::TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let checked = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[signer],
            &[ix],
            1_400_000,
            self.nonce,
        )
        .expect("signed local packet within 1232 bytes");
        send_legacy_transaction(&mut self.svm, checked)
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
                event_authority: Self::event_authority(),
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
        self.send(&signer, ix)
            .expect("init_config from ProgramData authority");
    }

    fn create_market_ix(&self, args: CreateMarketArgs, keys: MarketKeys) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::CreateMarket {
                config: self.config,
                creator: self.roles.creator.pubkey(),
                payer: self.roles.payer.pubkey(),
                usdc_mint: self.mint,
                market: keys.market,
                active_slot: keys.active_slot,
                vault: keys.vault,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket { args }.data(),
        }
    }

    fn create_market(&mut self) {
        let ix = self.create_market_ix(
            Self::create_args(),
            MarketKeys {
                market: self.market,
                active_slot: self.active_slot,
                vault: self.vault,
            },
        );
        let signer = self.roles.creator.insecure_clone();
        self.send(&signer, ix).expect("authorized create_market");
    }

    fn position_for(&self, authority: Pubkey) -> Pubkey {
        Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                self.market.as_ref(),
                authority.as_ref(),
            ],
            &ID,
        )
        .0
    }

    fn open_position_for(&mut self, authority: Pubkey) -> Pubkey {
        let position = self.position_for(authority);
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
        self.send(&signer, ix)
            .expect("payer opens a separate buyer position");
        position
    }

    fn open_position(&mut self) {
        assert_eq!(self.open_position_for(self.buyer.pubkey()), self.position);
    }

    fn open_referral(&mut self, referrer: Pubkey) -> Pubkey {
        let accrual = Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                self.market.as_ref(),
                referrer.as_ref(),
            ],
            &ID,
        )
        .0;
        let ix = Instruction {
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
        self.send(&payer, ix)
            .expect("payer opens referral accrual for synthetic referrer");
        accrual
    }

    fn buy_for(
        &mut self,
        buyer: &Keypair,
        position: Pubkey,
        source: Pubkey,
        gross: u64,
        intent: u8,
        referral: Option<(Pubkey, Pubkey)>,
    ) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: self.market,
                position,
                buyer: buyer.pubkey(),
                buyer_token: source,
                vault: self.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: referral.map(|(_, accrual)| accrual),
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome: 0,
                gross,
                min_shares: 1,
                expected_epoch: 0,
                client_intent_id: [intent; 16],
                referrer: referral.map(|(referrer, _)| referrer),
            }
            .data(),
        };
        let signer = buyer.insecure_clone();
        self.send(&signer, ix).expect("buyer signs token transfer");
    }

    fn buy(&mut self) {
        let buyer = self.buyer.insecure_clone();
        self.buy_for(&buyer, self.position, self.source, GROSS, 1, None);
    }

    fn pause(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market: self.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        };
        let signer = self.roles.pauser.insecure_clone();
        self.send(&signer, ix).expect("pauser pauses market");
    }

    fn void_ix(&self, active_slot: Pubkey, rent_refund_to: Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Void {
                config: self.config,
                market: self.market,
                active_slot,
                rent_refund_to,
                resolver: self.roles.resolver.pubkey(),
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Void {
                expected_lifecycle_seq: 1,
                reason: state::void_reason::FALSE_PREMISE,
                resolution_ref: [6; 32],
            }
            .data(),
        }
    }

    fn void(&mut self) {
        let ix = self.void_ix(self.active_slot, self.roles.payer.pubkey());
        let signer = self.roles.resolver.insecure_clone();
        self.send(&signer, ix)
            .expect("resolver voids paused market");
    }

    fn settle_ix(
        &self,
        authority: Pubkey,
        position: Pubkey,
        vault: Pubkey,
        destination: Pubkey,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: self.market,
                position,
                authority,
                vault,
                destination,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SettlePosition {}.data(),
        }
    }

    fn settle(&mut self) {
        let ix = self.settle_ix(self.buyer.pubkey(), self.position, self.vault, self.source);
        let signer = self.buyer.insecure_clone();
        self.send(&signer, ix).expect("buyer receives gross refund");
    }

    fn create_token_account_for(&mut self, owner: Pubkey) -> Pubkey {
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
        self.send(&account, create)
            .expect("create second classic token account");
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
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, init)
            .expect("initialize second classic token account");
        address
    }

    fn market(&self) -> Market {
        let account = self.svm.get_account(&self.market).expect("market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("market state")
    }

    fn position_at(&self, address: Pubkey) -> Position {
        let account = self.svm.get_account(&address).expect("position exists");
        Position::try_deserialize(&mut account.data.as_slice()).expect("position state")
    }

    fn position(&self) -> Position {
        self.position_at(self.position)
    }
}

fn assert_program_error(failure: FailedTransactionMetadata, expected: u32) {
    assert!(
        matches!(failure.err, TransactionError::InstructionError(2, InstructionError::Custom(code)) if code == expected),
        "expected exact instruction 2 custom error {expected}: {failure:?}"
    );
}

fn bought_then_paused() -> Demo {
    let mut demo = Demo::new();
    demo.init_config();
    demo.create_market();
    demo.open_position();
    demo.buy();
    demo.pause();
    assert_eq!(demo.market().status, state::status::PAUSED);
    assert_eq!(token_amount(&demo.svm, &demo.vault), GROSS);
    demo
}

#[test]
fn active_slot_close_wrong_rent_recipient_rejected() {
    let mut demo = bought_then_paused();
    let wrong = demo.void_ix(demo.active_slot, demo.roles.admin.pubkey());
    let resolver = demo.roles.resolver.insecure_clone();
    assert_program_error(demo.send(&resolver, wrong).unwrap_err(), 2001); // Custom(2001): ConstraintHasOne
    assert_eq!(demo.market().status, state::status::PAUSED);
    assert!(demo.svm.get_account(&demo.active_slot).is_some());
    assert_eq!(token_amount(&demo.svm, &demo.vault), GROSS);

    demo.void(); // identical VOID instruction with the recorded rent recipient
    assert_eq!(demo.market().status, state::status::VOID);
    assert!(demo.svm.get_account(&demo.active_slot).is_none());
}

// inventory: positive
#[test]
fn void_ok_when_rent_refund_to_reassigned() {
    let mut demo = bought_then_paused();
    let mut assign_data = vec![1u8, 0, 0, 0]; // SystemInstruction::Assign
    assign_data.extend_from_slice(TOKEN.as_ref());
    let assign = Instruction {
        program_id: SYSTEM,
        accounts: vec![AccountMeta::new(demo.roles.payer.pubkey(), true)],
        data: assign_data,
    };
    demo.nonce += 1;
    let checked = build_legacy_transaction(
        &demo.svm,
        &demo.roles.admin,
        &[&demo.roles.payer],
        &[assign],
        200_000,
        demo.nonce,
    )
    .expect("signed System owner reassignment fits packet");
    send_legacy_transaction(&mut demo.svm, checked)
        .expect("stored rent recipient is reassigned from System to classic Token");
    assert_eq!(
        demo.svm
            .get_account(&demo.roles.payer.pubkey())
            .unwrap()
            .owner,
        TOKEN
    );
    let recipient_before = demo
        .svm
        .get_account(&demo.roles.payer.pubkey())
        .unwrap()
        .lamports;
    let slot_rent = demo.svm.get_account(&demo.active_slot).unwrap().lamports;

    let void = demo.void_ix(demo.active_slot, demo.roles.payer.pubkey());
    demo.nonce += 1;
    let checked = build_legacy_transaction(
        &demo.svm,
        &demo.roles.admin,
        &[&demo.roles.resolver],
        &[void],
        1_400_000,
        demo.nonce,
    )
    .expect("signed VOID with separate fee payer fits packet");
    send_legacy_transaction(&mut demo.svm, checked)
        .expect("VOID accepts the recorded recipient despite its new owner");
    assert_eq!(demo.market().status, state::status::VOID);
    assert!(demo.svm.get_account(&demo.active_slot).is_none());
    assert_eq!(
        demo.svm
            .get_account(&demo.roles.payer.pubkey())
            .unwrap()
            .lamports,
        recipient_before + slot_rent
    );
    assert_eq!(token_amount(&demo.svm, &demo.vault), GROSS);
}

#[test]
fn active_slot_close_foreign_slot_rejected() {
    let mut demo = bought_then_paused();
    let foreign = demo.second_market();
    let wrong = demo.void_ix(foreign.active_slot, demo.roles.payer.pubkey());
    let resolver = demo.roles.resolver.insecure_clone();
    assert_program_error(demo.send(&resolver, wrong).unwrap_err(), 2006); // Custom(2006): ConstraintSeeds
    assert_eq!(demo.market().status, state::status::PAUSED);
    assert!(demo.svm.get_account(&demo.active_slot).is_some());
    assert!(demo.svm.get_account(&foreign.active_slot).is_some());

    demo.void(); // original market's canonical ActiveSlot closes
    assert!(demo.svm.get_account(&demo.active_slot).is_none());
    assert!(demo.svm.get_account(&foreign.active_slot).is_some());
}

#[test]
fn settle_destination_checks() {
    let mut demo = bought_then_paused();
    demo.void();
    let buyer = demo.buyer.insecure_clone();
    let wrong_owner = demo.settle_ix(buyer.pubkey(), demo.position, demo.vault, demo.treasury);
    assert_program_error(demo.send(&buyer, wrong_owner).unwrap_err(), 6603); // Custom(6603): InvalidDestinationOwner

    let alternative = create_classic_token_accounts(
        &mut demo.svm,
        &demo.roles.payer,
        &demo.roles.payer,
        &demo.buyer,
        Some(&demo.roles.payer.pubkey()),
        &demo.buyer.pubkey(),
        0,
    );
    assert_ne!(alternative.mint, demo.mint);
    let wrong_mint = demo.settle_ix(
        buyer.pubkey(),
        demo.position,
        demo.vault,
        alternative.destination,
    );
    assert_program_error(demo.send(&buyer, wrong_mint).unwrap_err(), 6604); // Custom(6604): InvalidDestinationMint

    let wrong_vault = demo.settle_ix(
        buyer.pubkey(),
        demo.position,
        demo.referral_vault,
        demo.source,
    );
    assert_program_error(demo.send(&buyer, wrong_vault).unwrap_err(), 2006); // Custom(2006): ConstraintSeeds
    assert_eq!(demo.market().paid_refunds, 0);
    assert!(!demo.position().settled);
    assert_eq!(token_amount(&demo.svm, &demo.vault), GROSS);
    assert_eq!(token_amount(&demo.svm, &demo.source), INITIAL - GROSS);

    demo.settle(); // same path with authority-owned USDC destination and canonical vault
    assert_eq!(demo.market().paid_refunds, GROSS);
    assert_eq!(token_amount(&demo.svm, &demo.source), INITIAL);
    assert_eq!(token_amount(&demo.svm, &demo.vault), 0);
}

#[test]
fn void_refund_once() {
    let mut demo = bought_then_paused();
    demo.void();
    demo.settle();
    assert_eq!(demo.market().paid_refunds, GROSS);
    let repeated = demo.settle_ix(demo.buyer.pubkey(), demo.position, demo.vault, demo.source);
    let buyer = demo.buyer.insecure_clone();
    assert_program_error(demo.send(&buyer, repeated).unwrap_err(), 6601); // Custom(6601): AlreadySettled
    assert_eq!(demo.market().paid_refunds, GROSS);
    assert_eq!(token_amount(&demo.svm, &demo.source), INITIAL);
    assert_eq!(token_amount(&demo.svm, &demo.vault), 0);
}

// inventory: positive
#[test]
fn void_refunds_gross() {
    let mut demo = bought_then_paused();
    assert!(
        demo.market().fee_locked > 0,
        "fixture must distinguish gross from net"
    );
    let source_after_buy = token_amount(&demo.svm, &demo.source);
    let vault_after_buy = token_amount(&demo.svm, &demo.vault);
    assert_eq!(vault_after_buy, GROSS);
    demo.void();
    assert_eq!(token_amount(&demo.svm, &demo.source), source_after_buy);
    assert_eq!(token_amount(&demo.svm, &demo.vault), vault_after_buy);
    demo.settle();
    assert_eq!(
        token_amount(&demo.svm, &demo.source) - source_after_buy,
        GROSS
    );
    assert_eq!(token_amount(&demo.svm, &demo.vault), 0);
    assert_eq!(demo.market().paid_refunds, GROSS);
    assert!(demo.position().settled);
}

// inventory: positive
#[test]
fn void_refund_excludes_cashback() {
    let mut demo = Demo::new();
    demo.init_config();
    demo.create_market();
    demo.open_position();
    let referrer = demo.roles.random.pubkey();
    let accrual = demo.open_referral(referrer);
    let buyer = demo.buyer.insecure_clone();
    demo.buy_for(
        &buyer,
        demo.position,
        demo.source,
        GROSS,
        1,
        Some((referrer, accrual)),
    );
    let cashback = demo.position().cashback_accrued;
    assert_eq!(cashback, GROSS / 200);
    assert_eq!(demo.market().cashback_accrued, cashback);
    let source_after_buy = token_amount(&demo.svm, &demo.source);
    demo.pause();
    demo.void();
    demo.settle();
    assert_eq!(
        token_amount(&demo.svm, &demo.source) - source_after_buy,
        GROSS
    );
    assert_ne!(
        token_amount(&demo.svm, &demo.source) - source_after_buy,
        GROSS + cashback
    );
    assert_eq!(demo.market().paid_refunds, GROSS);
    assert_eq!(demo.market().paid_cashback, 0);
    assert_eq!(token_amount(&demo.svm, &demo.vault), 0);
}

#[test]
fn settle_nonterminal_rejected() {
    let mut demo = Demo::new();
    demo.init_config();
    demo.create_market();
    demo.open_position();
    demo.buy();
    let buyer = demo.buyer.insecure_clone();
    let source_after_buy = token_amount(&demo.svm, &demo.source);
    let vault_after_buy = token_amount(&demo.svm, &demo.vault);
    for expected_status in [state::status::OPEN, state::status::PAUSED] {
        if expected_status == state::status::PAUSED {
            demo.pause();
        }
        let ix = demo.settle_ix(demo.buyer.pubkey(), demo.position, demo.vault, demo.source);
        assert_program_error(demo.send(&buyer, ix).unwrap_err(), 6600); // InstructionError::Custom(6600): SettlementError::NotVoid
        assert_eq!(demo.market().status, expected_status);
        assert_eq!(demo.market().paid_refunds, 0);
        assert!(!demo.position().settled);
        assert_eq!(token_amount(&demo.svm, &demo.source), source_after_buy);
        assert_eq!(token_amount(&demo.svm, &demo.vault), vault_after_buy);
    }
    demo.void();
    demo.settle(); // same accounts succeed once the market becomes VOID
    assert_eq!(
        token_amount(&demo.svm, &demo.source),
        source_after_buy + GROSS
    );
}

// inventory: positive
#[test]
fn active_slot_closed_on_void() {
    let mut demo = bought_then_paused();
    let before = demo.market();
    let slot = demo
        .svm
        .get_account(&demo.active_slot)
        .expect("live slot before VOID");
    assert_eq!(slot.owner, ID);
    let vault_before = token_amount(&demo.svm, &demo.vault);
    demo.void();
    let after = demo.market();
    assert_eq!(after.status, state::status::VOID);
    assert_eq!(after.lifecycle_seq, before.lifecycle_seq + 1);
    assert_eq!(after.event_seq, before.event_seq + 1);
    assert!(demo.svm.get_account(&demo.active_slot).is_none());
    assert_eq!(token_amount(&demo.svm, &demo.vault), vault_before);
    assert_eq!(
        after.paid_refunds, 0,
        "VOID itself does not settle a position"
    );
}

// inventory: positive
#[test]
fn void_refunds_sum_equals_total_gross() {
    let mut demo = Demo::new();
    demo.init_config();
    demo.create_market();
    demo.open_position();
    let buyer2 = Keypair::new();
    demo.svm
        .airdrop(&buyer2.pubkey(), 1_000_000_000)
        .expect("fund second buyer");
    let source2 = demo.create_token_account_for(buyer2.pubkey());
    let position2 = demo.open_position_for(buyer2.pubkey());
    let transfer = transfer_checked_ix(
        &demo.source,
        &demo.mint,
        &source2,
        &demo.buyer.pubkey(),
        600_001,
        6,
    );
    let buyer1 = demo.buyer.insecure_clone();
    demo.send(&buyer1, transfer)
        .expect("fund second buyer in classic USDC");
    let before1 = token_amount(&demo.svm, &demo.source);
    let before2 = token_amount(&demo.svm, &source2);
    let gross2 = 200_001;
    demo.buy();
    demo.buy_for(&buyer2, position2, source2, gross2, 2, None);
    assert_eq!(demo.market().total_gross, GROSS + gross2);
    assert_eq!(demo.position().gross_paid, GROSS);
    assert_eq!(demo.position_at(position2).gross_paid, gross2);
    assert_eq!(token_amount(&demo.svm, &demo.vault), GROSS + gross2);

    demo.pause();
    demo.void();
    demo.settle();
    assert_eq!(demo.market().paid_refunds, GROSS);
    assert_eq!(token_amount(&demo.svm, &demo.vault), gross2);
    let second = demo.settle_ix(buyer2.pubkey(), position2, demo.vault, source2);
    demo.send(&buyer2, second)
        .expect("second owner receives second gross refund");
    assert_eq!(demo.market().paid_refunds, demo.market().total_gross);
    assert_eq!(token_amount(&demo.svm, &demo.vault), 0);
    assert_eq!(token_amount(&demo.svm, &demo.source), before1);
    assert_eq!(token_amount(&demo.svm, &source2), before2);
    assert!(demo.position().settled && demo.position_at(position2).settled);
}
