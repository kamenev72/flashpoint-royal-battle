//! CP5 LiteSVM controls for frozen RESOLVED entitlements and claim-once settlement.

use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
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
use solana_account::Account;
use solana_instruction::{AccountMeta, Instruction};
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const INITIAL: u64 = 1_500_000;
const FIRST_GROSS: u64 = 400_001;
const SECOND_GROSS: u64 = 200_001;

struct Buyer {
    signer: Keypair,
    source: Pubkey,
    position: Pubkey,
}

struct Demo {
    svm: LiteSVM,
    roles: RoleKeys,
    mint: Pubkey,
    treasury: Pubkey,
    config: Pubkey,
    referral_vault: Pubkey,
    program_data: Pubkey,
    market: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
    first: Buyer,
    nonce: u64,
}

impl Demo {
    fn new() -> Self {
        let (mut svm, _) = load_market();
        let roles = RoleKeys::new();
        let first_signer = Keypair::new();
        for key in [
            roles.payer.pubkey(),
            roles.admin.pubkey(),
            roles.creator.pubkey(),
            roles.pauser.pubkey(),
            roles.resolver.pubkey(),
            roles.random.pubkey(),
            first_signer.pubkey(),
        ] {
            svm.airdrop(&key, 10_000_000_000).expect("fund local role");
        }
        let tokens = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &first_signer,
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
        let first_position = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                first_signer.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
        Self {
            svm,
            roles,
            mint: tokens.mint,
            treasury: tokens.destination,
            config,
            referral_vault,
            program_data,
            market,
            active_slot,
            vault,
            first: Buyer {
                signer: first_signer,
                source: tokens.source,
                position: first_position,
            },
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

    fn event_authority() -> Pubkey {
        Pubkey::find_program_address(&[b"__event_authority"], &ID).0
    }

    #[allow(clippy::result_large_err)]
    fn send(
        &mut self,
        signer: &Keypair,
        instructions: &[Instruction],
    ) -> Result<litesvm::types::TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let checked = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[signer],
            instructions,
            1_400_000,
            self.nonce,
        )
        .expect("signed local packet within 1232 bytes");
        send_legacy_transaction(&mut self.svm, checked)
    }

    fn start(&mut self) {
        let init = Instruction {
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
        let admin = self.roles.admin.insecure_clone();
        self.send(&admin, &[init]).expect("authorized config");
        let create = Instruction {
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
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket {
                args: Self::create_args(),
            }
            .data(),
        };
        let creator = self.roles.creator.insecure_clone();
        self.send(&creator, &[create])
            .expect("authorized market creation");
        self.open_position(self.first.signer.pubkey(), self.first.position);
    }

    fn open_position(&mut self, authority: Pubkey, position: Pubkey) {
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
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, &[ix]).expect("open position");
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
        self.send(&payer, &[ix]).expect("open referral accrual");
        accrual
    }

    fn second_buyer(&mut self) -> Buyer {
        let signer = Keypair::new();
        self.svm
            .airdrop(&signer.pubkey(), 1_000_000_000)
            .expect("fund second signer");
        let source = self.create_token_account(signer.pubkey());
        let transfer = transfer_checked_ix(
            &self.first.source,
            &self.mint,
            &source,
            &self.first.signer.pubkey(),
            500_000,
            6,
        );
        let first = self.first.signer.insecure_clone();
        self.send(&first, &[transfer])
            .expect("fund second buyer from local test mint");
        let position = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                self.market.as_ref(),
                signer.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
        self.open_position(signer.pubkey(), position);
        Buyer {
            signer,
            source,
            position,
        }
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
            .expect("create classic token account");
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
        self.send(&payer, &[init])
            .expect("initialize classic token account");
        address
    }

    fn buy(
        &mut self,
        buyer: &Buyer,
        outcome: u8,
        gross: u64,
        intent: u8,
        referral: Option<(Pubkey, Pubkey)>,
    ) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: self.market,
                position: buyer.position,
                buyer: buyer.signer.pubkey(),
                buyer_token: buyer.source,
                vault: self.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: referral.map(|(_, accrual)| accrual),
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome,
                gross,
                min_shares: 1,
                expected_epoch: 0,
                client_intent_id: [intent; 16],
                referrer: referral.map(|(key, _)| key),
            }
            .data(),
        };
        self.send(&buyer.signer, &[ix]).expect("valid signed buy");
    }

    fn pause_resolve(&mut self, outcome: u8) {
        let pause = Instruction {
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
        let pauser = self.roles.pauser.insecure_clone();
        self.send(&pauser, &[pause]).expect("authorized pause");
        let resolve = Instruction {
            program_id: ID,
            accounts: accounts::Resolve {
                config: self.config,
                market: self.market,
                active_slot: self.active_slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resolve {
                expected_lifecycle_seq: 1,
                outcome,
                resolution_ref: [9; 32],
            }
            .data(),
        };
        let resolver = self.roles.resolver.insecure_clone();
        self.send(&resolver, &[resolve])
            .expect("authorized resolution with winning shares");
        let market = self.market();
        assert_eq!(market.status, state::status::RESOLVED);
        assert_eq!(market.r_final, market.reserve_r);
        assert_eq!(market.s_winner, market.outcomes[usize::from(outcome)].s);
        assert!(self.svm.get_account(&self.active_slot).is_none());
    }

    fn settle_ix(&self, buyer: &Buyer, destination: Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: self.market,
                position: buyer.position,
                authority: buyer.signer.pubkey(),
                vault: self.vault,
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

    fn settle(&mut self, buyer: &Buyer) {
        let ix = self.settle_ix(buyer, buyer.source);
        self.send(&buyer.signer, &[ix])
            .expect("authority claims frozen entitlement");
    }

    fn market(&self) -> Market {
        let account = self.svm.get_account(&self.market).expect("market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("market state")
    }

    fn position(&self, buyer: &Buyer) -> Position {
        let account = self
            .svm
            .get_account(&buyer.position)
            .expect("position exists");
        Position::try_deserialize(&mut account.data.as_slice()).expect("position state")
    }

    fn replace_market(&mut self, market: &Market) {
        let old = self.svm.get_account(&self.market).expect("market exists");
        let mut data = Vec::new();
        market.try_serialize(&mut data).expect("serialize market");
        self.svm
            .set_account(self.market, Account { data, ..old })
            .expect("seed synthetic market state");
    }

    fn replace_position(&mut self, buyer: &Buyer, position: &Position) {
        let old = self
            .svm
            .get_account(&buyer.position)
            .expect("position exists");
        let mut data = Vec::new();
        position
            .try_serialize(&mut data)
            .expect("serialize position");
        self.svm
            .set_account(buyer.position, Account { data, ..old })
            .expect("seed synthetic position state");
    }
}

fn assert_program_error(failure: FailedTransactionMetadata, instruction_index: u8, expected: u32) {
    assert!(
        matches!(failure.err, TransactionError::InstructionError(index, InstructionError::Custom(code)) if index == instruction_index && code == expected),
        "expected instruction {instruction_index} custom {expected}: {failure:?}"
    );
}

fn started() -> Demo {
    let mut demo = Demo::new();
    demo.start();
    demo
}

fn two_winners() -> (Demo, Buyer) {
    let mut demo = started();
    let second = demo.second_buyer();
    let first = Buyer {
        signer: demo.first.signer.insecure_clone(),
        source: demo.first.source,
        position: demo.first.position,
    };
    demo.buy(&first, 0, FIRST_GROSS, 1, None);
    demo.buy(&second, 0, SECOND_GROSS, 2, None);
    demo.pause_resolve(0);
    (demo, second)
}

#[test]
fn claim_once_wallet_aggregate() {
    let mut demo = started();
    let first = Buyer {
        signer: demo.first.signer.insecure_clone(),
        source: demo.first.source,
        position: demo.first.position,
    };
    demo.buy(&first, 0, FIRST_GROSS, 1, None);
    let first_lot = demo.position(&first).shares[0];
    demo.buy(&first, 0, SECOND_GROSS, 2, None);
    let position = demo.position(&first);
    assert_eq!(position.buy_count, 2);
    assert_eq!(position.gross_paid, FIRST_GROSS + SECOND_GROSS);
    let loser = demo.second_buyer();
    demo.buy(&loser, 1, 200_001, 3, None);
    demo.pause_resolve(0);
    let before = token_amount(&demo.svm, &first.source);
    let market = demo.market();
    let expected = curve_math::claim_floor(market.r_final, position.shares[0], market.s_winner)
        .expect("one aggregate wallet claim");
    assert_eq!(expected, market.r_final); // the only winner owns the whole supply
    let second_lot = position.shares[0] - first_lot;
    let wrongly_rounded_per_buy =
        curve_math::claim_floor(market.r_final, first_lot, market.s_winner).unwrap()
            + curve_math::claim_floor(market.r_final, second_lot, market.s_winner).unwrap();
    assert!(
        wrongly_rounded_per_buy < expected,
        "fixture must distinguish one wallet claim from per-buy rounding"
    );
    demo.settle(&first);
    assert_eq!(token_amount(&demo.svm, &first.source) - before, expected);
    assert_eq!(demo.market().paid_winnings, expected);
    assert_eq!(demo.market().paid_cashback, 0);
    assert!(demo.position(&first).settled);

    let repeated = demo.settle_ix(&first, first.source);
    assert_program_error(demo.send(&first.signer, &[repeated]).unwrap_err(), 2, 6601);
    assert_eq!(token_amount(&demo.svm, &first.source) - before, expected);
    assert_eq!(demo.market().paid_winnings, expected);
}

// inventory: positive
#[test]
fn claim_order_independence() {
    fn run(reverse: bool) -> (u64, u64, u64, u64) {
        let (mut demo, second) = two_winners();
        let first = Buyer {
            signer: demo.first.signer.insecure_clone(),
            source: demo.first.source,
            position: demo.first.position,
        };
        let market = demo.market();
        let p1 = demo.position(&first);
        let p2 = demo.position(&second);
        let expected1 = curve_math::claim_floor(market.r_final, p1.shares[0], market.s_winner)
            .expect("first frozen claim");
        let expected2 = curve_math::claim_floor(market.r_final, p2.shares[0], market.s_winner)
            .expect("second frozen claim");
        let before1 = token_amount(&demo.svm, &first.source);
        let before2 = token_amount(&demo.svm, &second.source);
        if reverse {
            demo.settle(&second);
            demo.settle(&first);
        } else {
            demo.settle(&first);
            demo.settle(&second);
        }
        let got1 = token_amount(&demo.svm, &first.source) - before1;
        let got2 = token_amount(&demo.svm, &second.source) - before2;
        assert_eq!((got1, got2), (expected1, expected2));
        (
            got1,
            got2,
            demo.market().paid_winnings,
            demo.market().r_final,
        )
    }
    assert_eq!(run(false), run(true));
}

// inventory: positive
#[test]
fn settle_loser_cashback_only() {
    let mut demo = started();
    let second = demo.second_buyer();
    let referrer = demo.roles.random.pubkey();
    let accrual = demo.open_referral(referrer);
    let first = Buyer {
        signer: demo.first.signer.insecure_clone(),
        source: demo.first.source,
        position: demo.first.position,
    };
    demo.buy(&first, 0, FIRST_GROSS, 1, None);
    demo.buy(&second, 1, SECOND_GROSS, 2, Some((referrer, accrual)));
    let loser = demo.position(&second);
    assert_eq!(loser.shares[0], 0);
    assert_eq!(loser.cashback_accrued, SECOND_GROSS / 200);
    demo.pause_resolve(0);
    let before = token_amount(&demo.svm, &second.source);
    demo.settle(&second);
    assert_eq!(
        token_amount(&demo.svm, &second.source) - before,
        loser.cashback_accrued
    );
    let market = demo.market();
    assert_eq!(market.paid_winnings, 0);
    assert_eq!(market.paid_cashback, loser.cashback_accrued);
    assert_eq!(market.paid_refunds, 0);
    assert!(demo.position(&second).settled);
}

// inventory: positive
#[test]
fn settle_counters_split_win_cashback() {
    let mut demo = started();
    let referrer = demo.roles.random.pubkey();
    let accrual = demo.open_referral(referrer);
    let first = Buyer {
        signer: demo.first.signer.insecure_clone(),
        source: demo.first.source,
        position: demo.first.position,
    };
    demo.buy(&first, 0, FIRST_GROSS, 1, Some((referrer, accrual)));
    demo.pause_resolve(0);
    let position = demo.position(&first);
    let market = demo.market();
    let before = token_amount(&demo.svm, &first.source);
    demo.settle(&first);
    assert_eq!(
        token_amount(&demo.svm, &first.source) - before,
        market.r_final + position.cashback_accrued
    );
    assert_eq!(demo.market().paid_winnings, market.r_final);
    assert_eq!(demo.market().paid_cashback, position.cashback_accrued);
    assert_eq!(demo.market().paid_refunds, 0);
}

#[test]
fn settle_zero_payout_marks_position() {
    let mut demo = started();
    let second = demo.second_buyer();
    let first = Buyer {
        signer: demo.first.signer.insecure_clone(),
        source: demo.first.source,
        position: demo.first.position,
    };
    demo.buy(&first, 0, FIRST_GROSS, 1, None);
    demo.pause_resolve(0);
    let before = token_amount(&demo.svm, &second.source);
    demo.settle(&second);
    assert_eq!(token_amount(&demo.svm, &second.source), before);
    assert!(demo.position(&second).settled);
    assert_eq!(demo.market().paid_winnings, 0);
    assert_eq!(demo.market().paid_cashback, 0);
    let repeated = demo.settle_ix(&second, second.source);
    assert_program_error(demo.send(&second.signer, &[repeated]).unwrap_err(), 2, 6601);
    demo.settle(&first); // zero claim must not affect the winner
    assert_eq!(demo.market().paid_winnings, demo.market().r_final);
}

// inventory: positive
#[test]
fn settle_wide_math_no_truncation() {
    let mut demo = started();
    let first = Buyer {
        signer: demo.first.signer.insecure_clone(),
        source: demo.first.source,
        position: demo.first.position,
    };
    demo.buy(&first, 0, FIRST_GROSS, 1, None);
    demo.pause_resolve(0);
    // A valid aggregate supply this wide makes r_final * shares exceed u128.
    // LiteSVM account injection isolates the settlement arithmetic from the quote.
    let high = u128::MAX / 2;
    let mut market = demo.market();
    assert!(market.r_final > 2);
    market.outcomes[0].s = high;
    market.s_winner = high;
    demo.replace_market(&market);
    let mut position = demo.position(&first);
    position.shares[0] = high;
    demo.replace_position(&first, &position);
    let before = token_amount(&demo.svm, &first.source);
    demo.settle(&first);
    assert_eq!(
        token_amount(&demo.svm, &first.source) - before,
        market.r_final
    );
    assert_eq!(demo.market().paid_winnings, market.r_final);
}

#[test]
fn settle_frozen_destination_keeps_entitlement() {
    let mut demo = started();
    let first = Buyer {
        signer: demo.first.signer.insecure_clone(),
        source: demo.first.source,
        position: demo.first.position,
    };
    demo.buy(&first, 0, FIRST_GROSS, 1, None);
    demo.pause_resolve(0);
    let frozen = demo.market();
    let before_vault = token_amount(&demo.svm, &demo.vault);
    let wrong_owner = demo.settle_ix(&first, demo.treasury);
    assert_program_error(
        demo.send(&first.signer, &[wrong_owner]).unwrap_err(),
        2,
        6603,
    );
    assert_eq!(demo.market().paid_winnings, 0);
    assert_eq!(demo.market().event_seq, frozen.event_seq);
    assert!(!demo.position(&first).settled);
    assert_eq!(token_amount(&demo.svm, &demo.vault), before_vault);

    let alternate = demo.create_token_account(first.signer.pubkey());
    let before = token_amount(&demo.svm, &alternate);
    let ix = demo.settle_ix(&first, alternate);
    demo.send(&first.signer, &[ix])
        .expect("same frozen entitlement to another authority-owned USDC account");
    assert_eq!(token_amount(&demo.svm, &alternate) - before, frozen.r_final);
    assert_eq!(demo.market().r_final, frozen.r_final);
    assert_eq!(demo.market().s_winner, frozen.s_winner);
    assert!(demo.position(&first).settled);
}

#[test]
fn two_settles_same_tx_single_payout() {
    let mut demo = started();
    let first = Buyer {
        signer: demo.first.signer.insecure_clone(),
        source: demo.first.source,
        position: demo.first.position,
    };
    demo.buy(&first, 0, FIRST_GROSS, 1, None);
    demo.pause_resolve(0);
    let before_source = token_amount(&demo.svm, &first.source);
    let before_vault = token_amount(&demo.svm, &demo.vault);
    let before_seq = demo.market().event_seq;
    let ix = demo.settle_ix(&first, first.source);
    assert_program_error(
        demo.send(&first.signer, &[ix.clone(), ix]).unwrap_err(),
        3,
        6601,
    );
    assert_eq!(token_amount(&demo.svm, &first.source), before_source);
    assert_eq!(token_amount(&demo.svm, &demo.vault), before_vault);
    assert_eq!(demo.market().paid_winnings, 0);
    assert_eq!(demo.market().event_seq, before_seq);
    assert!(!demo.position(&first).settled);
    demo.settle(&first); // positive control after atomic rollback
    assert_eq!(
        token_amount(&demo.svm, &first.source) - before_source,
        demo.market().r_final
    );
}

// inventory: positive
#[test]
fn sum_claims_le_r_final_and_dust_lt_winners() {
    let (mut demo, second) = two_winners();
    let first = Buyer {
        signer: demo.first.signer.insecure_clone(),
        source: demo.first.source,
        position: demo.first.position,
    };
    let frozen = demo.market();
    let p1 = demo.position(&first);
    let p2 = demo.position(&second);
    assert_eq!(p1.shares[0] + p2.shares[0], frozen.s_winner);
    let expected1 = curve_math::claim_floor(frozen.r_final, p1.shares[0], frozen.s_winner).unwrap();
    let expected2 = curve_math::claim_floor(frozen.r_final, p2.shares[0], frozen.s_winner).unwrap();
    demo.settle(&first);
    demo.settle(&second);
    let settled = demo.market();
    assert_eq!(settled.paid_winnings, expected1 + expected2);
    assert!(settled.paid_winnings <= frozen.r_final);
    let dust = frozen.r_final - settled.paid_winnings;
    assert!(
        dust < 2,
        "micro-USDC dust {dust} must be below two winning positions"
    );
    assert_eq!(
        token_amount(&demo.svm, &demo.vault),
        frozen.fee_locked + dust
    );
}
