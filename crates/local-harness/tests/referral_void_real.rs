//! CP4-r2 carry: a real referred Buy on a VOID market cannot become claimable.
//! A second, RESOLVED market uses the same referrer, ledger and referral vault.

use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, Market, Position, ReferralAccrual, ReferrerLedger},
    ID,
};
use litesvm::{types::FailedTransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction,
    program_fixture::{load_market, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, TOKEN},
    RoleKeys,
};
use solana_account::Account;
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const INITIAL: u64 = 2_100_000_000;
const VOID_GROSS: u64 = 400_000;
const RESOLVED_GROSS: u64 = 2_000_000_000;
const VOID_ACCRUAL: u64 = VOID_GROSS / 200;
const RESOLVED_ACCRUAL: u64 = RESOLVED_GROSS / 200;
const REFERRAL_NOT_RESOLVED: u32 = 6800;
const CLAIM_EXCEEDS_BALANCE: u32 = 6901;

#[derive(Clone, Copy)]
struct MarketKeys {
    market: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
    position: Pubkey,
    accrual: Pubkey,
}

#[derive(Debug, PartialEq)]
struct ReferralSnapshot {
    market: Account,
    accrual: Account,
    ledger: Account,
    market_vault: Account,
    referral_vault: Account,
    recipient: Account,
}

struct Fixture {
    svm: LiteSVM,
    roles: RoleKeys,
    buyer: Keypair,
    mint: Pubkey,
    source: Pubkey,
    recipient: Pubkey,
    config: Pubkey,
    referral_vault: Pubkey,
    program_data: Pubkey,
    ledger: Pubkey,
    nonce: u64,
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn read<T: AccountDeserialize>(svm: &LiteSVM, key: Pubkey) -> T {
    let account = svm.get_account(&key).expect("on-chain account exists");
    T::try_deserialize(&mut account.data.as_slice()).expect("Anchor account data")
}

fn assert_custom(failure: FailedTransactionMetadata, expected: u32) {
    assert_eq!(
        failure.err,
        TransactionError::InstructionError(2, InstructionError::Custom(expected)),
        "two ComputeBudget instructions precede the exact program error: {failure:?}"
    );
}

impl Fixture {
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
            roles.random.pubkey(),
            buyer.pubkey(),
        ] {
            svm.airdrop(&key, 10_000_000_000)
                .expect("fund synthetic local signer");
        }
        let config = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID).0;
        let referral_vault = Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID).0;
        let ledger = Pubkey::find_program_address(
            &[
                state::seeds::REFERRER_LEDGER,
                roles.random.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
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
        let mut fixture = Self {
            svm,
            roles,
            buyer,
            mint: tokens.mint,
            source: tokens.source,
            recipient: tokens.destination,
            config,
            referral_vault,
            program_data,
            ledger,
            nonce: 0,
        };
        fixture.init_config();
        fixture.open_ledger();
        fixture
    }

    #[allow(clippy::result_large_err)]
    fn send(
        &mut self,
        signer: &Keypair,
        ix: Instruction,
    ) -> Result<litesvm::types::TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let tx = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[signer],
            &[ix],
            1_400_000,
            self.nonce,
        )
        .expect("signed local packet fits 1232 bytes");
        send_legacy_transaction(&mut self.svm, tx)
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
                treasury_destination: self.recipient,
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
        let admin = self.roles.admin.insecure_clone();
        self.send(&admin, ix).expect("initialize real Config");
    }

    fn open_ledger(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferrerLedger {
                payer: self.roles.payer.pubkey(),
                referrer: self.roles.random.pubkey(),
                referrer_ledger: self.ledger,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferrerLedger {}.data(),
        };
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, ix)
            .expect("open one shared referrer ledger");
    }

    fn market_keys(&self, marker: u8) -> (CreateMarketArgs, MarketKeys) {
        let args = CreateMarketArgs {
            source_id: 1,
            fixture_id: 77 + u64::from(marker),
            template_id: 2,
            template_version: 1,
            question_key: [marker; 32],
            birth_ref: [marker.wrapping_add(1); 32],
            terms_hash: [marker.wrapping_add(2); 32],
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
                self.buyer.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
        let accrual = Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                market.as_ref(),
                self.roles.random.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
        (
            args,
            MarketKeys {
                market,
                active_slot,
                vault,
                position,
                accrual,
            },
        )
    }

    fn create_and_open(&mut self, marker: u8) -> MarketKeys {
        let (args, keys) = self.market_keys(marker);
        let create = Instruction {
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
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket { args }.data(),
        };
        let creator = self.roles.creator.insecure_clone();
        self.send(&creator, create).expect("create real market");
        let open_position = Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: self.roles.payer.pubkey(),
                market: keys.market,
                authority: self.buyer.pubkey(),
                position: keys.position,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        };
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, open_position)
            .expect("open real buyer position");
        let open_accrual = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: self.roles.payer.pubkey(),
                market: keys.market,
                referrer: self.roles.random.pubkey(),
                referral_accrual: keys.accrual,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        };
        self.send(&payer, open_accrual)
            .expect("open market-specific referral accrual");
        keys
    }

    fn buy_referred(&mut self, keys: MarketKeys, gross: u64, intent: u8) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: keys.market,
                position: keys.position,
                buyer: self.buyer.pubkey(),
                buyer_token: self.source,
                vault: keys.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: Some(keys.accrual),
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
                referrer: Some(self.roles.random.pubkey()),
            }
            .data(),
        };
        let buyer = self.buyer.insecure_clone();
        self.send(&buyer, ix)
            .expect("real referred Buy moves SPL gross");
        assert_eq!(token_amount(&self.svm, &keys.vault), gross);
        assert_eq!(self.accrual(keys).amount, gross / 200);
    }

    fn pause(&mut self, keys: MarketKeys) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market: keys.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        };
        let pauser = self.roles.pauser.insecure_clone();
        self.send(&pauser, ix).expect("authorized real Pause");
        assert_eq!(self.market(keys).status, state::status::PAUSED);
    }

    fn void(&mut self, keys: MarketKeys) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Void {
                config: self.config,
                market: keys.market,
                active_slot: keys.active_slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Void {
                expected_lifecycle_seq: self.market(keys).lifecycle_seq,
                reason: state::void_reason::FALSE_PREMISE,
                resolution_ref: [0x44; 32],
            }
            .data(),
        };
        let resolver = self.roles.resolver.insecure_clone();
        self.send(&resolver, ix).expect("authorized real VOID");
        assert_eq!(self.market(keys).status, state::status::VOID);
    }

    fn resolve(&mut self, keys: MarketKeys) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Resolve {
                config: self.config,
                market: keys.market,
                active_slot: keys.active_slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resolve {
                expected_lifecycle_seq: self.market(keys).lifecycle_seq,
                outcome: 0,
                resolution_ref: [0x55; 32],
            }
            .data(),
        };
        let resolver = self.roles.resolver.insecure_clone();
        self.send(&resolver, ix).expect("authorized real RESOLVED");
        assert_eq!(self.market(keys).status, state::status::RESOLVED);
    }

    fn settle_void(&mut self, keys: MarketKeys) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: keys.market,
                position: keys.position,
                authority: self.buyer.pubkey(),
                vault: keys.vault,
                destination: self.source,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SettlePosition {}.data(),
        };
        let buyer = self.buyer.insecure_clone();
        self.send(&buyer, ix)
            .expect("buyer receives actual VOID gross refund");
        assert!(read::<Position>(&self.svm, keys.position).settled);
    }

    fn sweep_ix(&self, keys: MarketKeys) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::SweepReferral {
                config: self.config,
                market: keys.market,
                referrer: self.roles.random.pubkey(),
                referral_accrual: keys.accrual,
                referrer_ledger: self.ledger,
                vault: keys.vault,
                referral_vault: self.referral_vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SweepReferral {}.data(),
        }
    }

    fn claim_ix(&self, amount: u64) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::ClaimReferral {
                config: self.config,
                referrer_ledger: self.ledger,
                referrer: self.roles.random.pubkey(),
                referral_vault: self.referral_vault,
                recipient: self.recipient,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::ClaimReferral { amount }.data(),
        }
    }

    fn market(&self, keys: MarketKeys) -> Market {
        read(&self.svm, keys.market)
    }

    fn accrual(&self, keys: MarketKeys) -> ReferralAccrual {
        read(&self.svm, keys.accrual)
    }

    fn ledger(&self) -> ReferrerLedger {
        read(&self.svm, self.ledger)
    }

    fn snapshot(&self, keys: MarketKeys) -> ReferralSnapshot {
        ReferralSnapshot {
            market: self.svm.get_account(&keys.market).unwrap(),
            accrual: self.svm.get_account(&keys.accrual).unwrap(),
            ledger: self.svm.get_account(&self.ledger).unwrap(),
            market_vault: self.svm.get_account(&keys.vault).unwrap(),
            referral_vault: self.svm.get_account(&self.referral_vault).unwrap(),
            recipient: self.svm.get_account(&self.recipient).unwrap(),
        }
    }
}

#[test]
fn real_void_referral_cannot_sweep_or_claim_with_resolved_control() {
    let mut fixture = Fixture::new();
    let void_market = fixture.create_and_open(0x71);
    fixture.buy_referred(void_market, VOID_GROSS, 1);
    assert_eq!(
        token_amount(&fixture.svm, &fixture.source),
        INITIAL - VOID_GROSS
    );
    fixture.pause(void_market);
    fixture.void(void_market);
    fixture.settle_void(void_market);
    assert_eq!(token_amount(&fixture.svm, &fixture.source), INITIAL);
    assert_eq!(token_amount(&fixture.svm, &void_market.vault), 0);
    assert_eq!(fixture.market(void_market).paid_refunds, VOID_GROSS);
    assert_eq!(fixture.market(void_market).referral_accrued, VOID_ACCRUAL);
    assert_eq!(fixture.market(void_market).referral_swept, 0);
    assert_eq!(fixture.accrual(void_market).amount, VOID_ACCRUAL);
    assert!(!fixture.accrual(void_market).swept);

    let before_void_sweep = fixture.snapshot(void_market);
    let payer = fixture.roles.payer.insecure_clone();
    let void_sweep = fixture.sweep_ix(void_market);
    assert_custom(
        fixture.send(&payer, void_sweep).unwrap_err(),
        REFERRAL_NOT_RESOLVED,
    );
    assert_eq!(fixture.snapshot(void_market), before_void_sweep);
    assert_eq!(fixture.ledger().balance, 0);
    assert_eq!(token_amount(&fixture.svm, &fixture.referral_vault), 0);

    let before_empty_claim = fixture.snapshot(void_market);
    let referrer = fixture.roles.random.insecure_clone();
    let claim = fixture.claim_ix(RESOLVED_ACCRUAL);
    assert_custom(
        fixture.send(&referrer, claim).unwrap_err(),
        CLAIM_EXCEEDS_BALANCE,
    );
    assert_eq!(fixture.snapshot(void_market), before_empty_claim);

    // Same referrer and ledger may claim income earned on a different market.
    let resolved_market = fixture.create_and_open(0x72);
    fixture.buy_referred(resolved_market, RESOLVED_GROSS, 2);
    fixture.pause(resolved_market);
    fixture.resolve(resolved_market);
    let resolved_sweep = fixture.sweep_ix(resolved_market);
    fixture
        .send(&payer, resolved_sweep)
        .expect("permissionless real RESOLVED sweep");
    assert_eq!(
        fixture.market(resolved_market).referral_swept,
        RESOLVED_ACCRUAL
    );
    assert!(fixture.accrual(resolved_market).swept);
    assert_eq!(fixture.ledger().balance, RESOLVED_ACCRUAL);
    assert_eq!(
        token_amount(&fixture.svm, &fixture.referral_vault),
        RESOLVED_ACCRUAL
    );

    // A positive balance in the same ledger still cannot launder the VOID accrual.
    let before_second_void_sweep = fixture.snapshot(void_market);
    let void_sweep = fixture.sweep_ix(void_market);
    assert_custom(
        fixture.send(&payer, void_sweep).unwrap_err(),
        REFERRAL_NOT_RESOLVED,
    );
    assert_eq!(fixture.snapshot(void_market), before_second_void_sweep);

    let claim = fixture.claim_ix(RESOLVED_ACCRUAL);
    fixture
        .send(&referrer, claim)
        .expect("signed claim transfers only RESOLVED entitlement");
    assert_eq!(fixture.ledger().balance, 0);
    assert_eq!(fixture.ledger().claimed_total, RESOLVED_ACCRUAL);
    assert_eq!(token_amount(&fixture.svm, &fixture.referral_vault), 0);
    assert_eq!(
        token_amount(&fixture.svm, &fixture.recipient),
        RESOLVED_ACCRUAL
    );
    assert_eq!(fixture.market(void_market).referral_swept, 0);
    assert_eq!(fixture.accrual(void_market).amount, VOID_ACCRUAL);
    assert!(!fixture.accrual(void_market).swept);

    let after_resolved_claim = fixture.snapshot(void_market);
    let claim_again = fixture.claim_ix(RESOLVED_ACCRUAL);
    assert_custom(
        fixture.send(&referrer, claim_again).unwrap_err(),
        CLAIM_EXCEEDS_BALANCE,
    );
    assert_eq!(fixture.snapshot(void_market), after_resolved_claim);
}
