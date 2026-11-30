//! CP7 LiteSVM controls for the referrer's aggregate claim entitlement.
//!
//! ABI expected from AC-2.7 and AC-5.4/11/12: OpenReferrerLedger has
//! {payer, referrer, referrer_ledger, system_program}; SweepReferral has
//! {config, market, referral_accrual, referrer, referrer_ledger, vault,
//! referral_vault, usdc_mint, token_program, event_authority, program};
//! ClaimReferral has {config, referrer_ledger, referrer, referral_vault,
//! recipient, usdc_mint, token_program, event_authority, program} and an
//! `amount: u64` argument. The CP5 base has none of these generated types.
//! The CP7 implementation must reconcile names and the proposed stable codes
//! below with its IDL before the checkpoint gate.

use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, Market, ReferrerLedger},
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
use proptest::{prelude::*, test_runner::FileFailurePersistence};
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const INITIAL_MICRO: u64 = 8_000_000_000;
const MIN_CLAIM: u64 = 10_000_000;
// Proposed CP7 claim domain. Each negative test asserts a numeric code, so
// code drift after IDL publication becomes visible instead of being inferred
// from an error string.
const CLAIM_BELOW_MINIMUM: u32 = 6900;
const CLAIM_EXCEEDS_BALANCE: u32 = 6901;
const CLAIM_INVALID_RECIPIENT_MINT: u32 = 6903;
const ANCHOR_DUPLICATE_MUTABLE_ACCOUNT: u32 = 2040;
const ACCOUNT_NOT_SIGNER: u32 = 3010;
const CONSTRAINT_SEEDS: u32 = 2006;

#[derive(Clone, Copy)]
struct MarketKeys {
    market: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
    position: Pubkey,
    accrual: Pubkey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClaimSnapshot {
    ledger_balance: u64,
    ledger_claimed_total: u64,
    ledger_seq: u64,
    referral_vault: u64,
    recipient: u64,
}

struct Fixture {
    svm: LiteSVM,
    roles: RoleKeys,
    buyer: Keypair,
    mint: Pubkey,
    source: Pubkey,
    treasury: Pubkey,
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

fn assert_custom(failure: FailedTransactionMetadata, expected: u32) {
    assert_eq!(
        failure.err,
        TransactionError::InstructionError(2, InstructionError::Custom(expected)),
        "two ComputeBudget instructions precede the exact CP7 error: {failure:?}"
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
                .expect("fund local role only");
        }
        let tokens = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &buyer,
            Some(&roles.payer.pubkey()),
            &roles.admin.pubkey(),
            INITIAL_MICRO,
        );
        let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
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
        let mut fixture = Self {
            svm,
            roles,
            buyer,
            mint: tokens.mint,
            source: tokens.source,
            treasury: tokens.destination,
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
        instruction: Instruction,
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let tx = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[signer],
            &[instruction],
            1_400_000,
            self.nonce,
        )
        .expect("local CP7 transaction fits 1232 bytes and has its signer");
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
        let admin = self.roles.admin.insecure_clone();
        self.send(&admin, ix).expect("initialize Config");
    }

    fn open_ledger(&mut self) {
        self.open_ledger_for(self.roles.random.pubkey(), self.ledger);
    }

    fn open_ledger_for(&mut self, referrer: Pubkey, address: Pubkey) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferrerLedger {
                payer: self.roles.payer.pubkey(),
                referrer,
                referrer_ledger: address,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferrerLedger {}.data(),
        };
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, ix)
            .expect("open one wallet aggregate ledger");
        let ledger = self.ledger_at(address);
        assert_eq!(ledger.referrer, referrer);
        assert_eq!(ledger.balance, 0);
        assert_eq!(ledger.claimed_total, 0);
    }

    fn market_keys(&self, fixture_id: u64) -> (CreateMarketArgs, MarketKeys) {
        self.market_keys_for_referrer(fixture_id, self.roles.random.pubkey())
    }

    fn market_keys_for_referrer(
        &self,
        fixture_id: u64,
        referrer: Pubkey,
    ) -> (CreateMarketArgs, MarketKeys) {
        let marker = u8::try_from(fixture_id).expect("synthetic fixture id fits marker");
        let args = CreateMarketArgs {
            source_id: 1,
            fixture_id,
            template_id: 2,
            template_version: 1,
            question_key: [marker; 32],
            birth_ref: [marker.wrapping_add(20); 32],
            terms_hash: [marker.wrapping_add(40); 32],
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
                referrer.as_ref(),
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

    fn create_market(&mut self, args: CreateMarketArgs, keys: MarketKeys) {
        let ix = Instruction {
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
        self.send(&creator, ix).expect("create synthetic market");
    }

    fn open_for_market(&mut self, keys: MarketKeys) {
        self.open_for_market_referrer(keys, self.roles.random.pubkey());
    }

    fn open_for_market_referrer(&mut self, keys: MarketKeys, referrer: Pubkey) {
        let position = Instruction {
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
        self.send(&payer, position).expect("open buyer Position");
        let accrual = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: self.roles.payer.pubkey(),
                market: keys.market,
                referrer,
                referral_accrual: keys.accrual,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        };
        self.send(&payer, accrual).expect("open market accrual");
    }

    fn buy_referred(&mut self, keys: MarketKeys, gross: u64, intent: u8) {
        self.buy_referred_to(keys, gross, intent, self.roles.random.pubkey());
    }

    fn buy_referred_to(&mut self, keys: MarketKeys, gross: u64, intent: u8, referrer: Pubkey) {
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
                referrer: Some(referrer),
            }
            .data(),
        };
        let buyer = self.buyer.insecure_clone();
        self.send(&buyer, ix).expect("buyer funds referred accrual");
        assert_eq!(self.market(keys).referral_accrued, gross / 200);
    }

    fn resolve(&mut self, keys: MarketKeys) {
        let pause = Instruction {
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
        self.send(&pauser, pause).expect("pause market");
        let resolve = Instruction {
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
                expected_lifecycle_seq: 1,
                outcome: 0,
                resolution_ref: [9; 32],
            }
            .data(),
        };
        let resolver = self.roles.resolver.insecure_clone();
        self.send(&resolver, resolve)
            .expect("resolve market with buyer shares");
        assert_eq!(self.market(keys).status, state::status::RESOLVED);
    }

    fn sweep(&mut self, keys: MarketKeys, amount: u64) {
        self.sweep_for_referrer(keys, amount, self.roles.random.pubkey(), self.ledger);
    }

    fn sweep_for_referrer(
        &mut self,
        keys: MarketKeys,
        amount: u64,
        referrer: Pubkey,
        ledger: Pubkey,
    ) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::SweepReferral {
                config: self.config,
                market: keys.market,
                referral_accrual: keys.accrual,
                referrer,
                referrer_ledger: ledger,
                vault: keys.vault,
                referral_vault: self.referral_vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SweepReferral {}.data(),
        };
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, ix)
            .expect("permissionless resolved sweep");
        assert_eq!(self.market(keys).referral_swept, amount);
    }

    fn funded_market(&mut self, fixture_id: u64, gross: u64) -> MarketKeys {
        assert_eq!(gross % 200, 0, "exact accrued amount in these controls");
        let (args, keys) = self.market_keys(fixture_id);
        self.create_market(args, keys);
        self.open_for_market(keys);
        self.buy_referred(keys, gross, u8::try_from(fixture_id).unwrap());
        self.resolve(keys);
        self.sweep(keys, gross / 200);
        keys
    }

    fn claim_ix(
        &self,
        referrer: Pubkey,
        ledger: Pubkey,
        recipient: Pubkey,
        amount: u64,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::ClaimReferral {
                config: self.config,
                referrer_ledger: ledger,
                referrer,
                referral_vault: self.referral_vault,
                recipient,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::ClaimReferral { amount }.data(),
        }
    }

    fn claim(&mut self, amount: u64) {
        let ix = self.claim_ix(
            self.roles.random.pubkey(),
            self.ledger,
            self.recipient,
            amount,
        );
        let signer = self.roles.random.insecure_clone();
        self.send(&signer, ix).expect("signed exact referral claim");
    }

    fn ledger(&self) -> ReferrerLedger {
        self.ledger_at(self.ledger)
    }

    fn ledger_at(&self, address: Pubkey) -> ReferrerLedger {
        let account = self.svm.get_account(&address).expect("ledger exists");
        ReferrerLedger::try_deserialize(&mut account.data.as_slice()).expect("ledger deserializes")
    }

    fn market(&self, keys: MarketKeys) -> Market {
        let account = self.svm.get_account(&keys.market).expect("market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("market deserializes")
    }

    fn snapshot(&self, recipient: Pubkey) -> ClaimSnapshot {
        let ledger = self.ledger();
        ClaimSnapshot {
            ledger_balance: ledger.balance,
            ledger_claimed_total: ledger.claimed_total,
            ledger_seq: ledger.seq,
            referral_vault: token_amount(&self.svm, &self.referral_vault),
            recipient: token_amount(&self.svm, &recipient),
        }
    }

    fn assert_referral_conservation(&self, markets: &[MarketKeys]) {
        let ledger = self.ledger();
        let swept: u64 = markets
            .iter()
            .map(|keys| self.market(*keys).referral_swept)
            .sum();
        assert!(
            token_amount(&self.svm, &self.referral_vault) >= ledger.balance,
            "AC-7.6 vault must cover unpaid ledger"
        );
        assert_eq!(ledger.balance + ledger.claimed_total, swept);
    }
}

fn funded(gross: u64) -> (Fixture, MarketKeys) {
    let mut fixture = Fixture::new();
    let keys = fixture.funded_market(71, gross);
    fixture.assert_referral_conservation(&[keys]);
    (fixture, keys)
}

#[test]
fn claim_ref_9_999999_rejected() {
    let (mut fixture, market) = funded(2_000_000_000);
    let before = fixture.snapshot(fixture.recipient);
    assert_eq!(before.ledger_balance, MIN_CLAIM);
    let ix = fixture.claim_ix(
        fixture.roles.random.pubkey(),
        fixture.ledger,
        fixture.recipient,
        MIN_CLAIM - 1,
    );
    let referrer = fixture.roles.random.insecure_clone();
    assert_custom(
        fixture.send(&referrer, ix).unwrap_err(),
        CLAIM_BELOW_MINIMUM,
    );
    assert_eq!(fixture.snapshot(fixture.recipient), before);
    fixture.claim(MIN_CLAIM); // positive boundary control after the refusal
    fixture.assert_referral_conservation(&[market]);
}

// inventory: positive
#[test]
fn claim_ref_10_ok() {
    let (mut fixture, market) = funded(2_000_000_000);
    let before = fixture.snapshot(fixture.recipient);
    fixture.claim(MIN_CLAIM);
    let after = fixture.snapshot(fixture.recipient);
    assert_eq!(after.ledger_balance, 0);
    assert_eq!(after.ledger_claimed_total, MIN_CLAIM);
    assert_eq!(after.ledger_seq, before.ledger_seq + 1);
    assert_eq!(after.referral_vault, before.referral_vault - MIN_CLAIM);
    assert_eq!(after.recipient, before.recipient + MIN_CLAIM);
    fixture.assert_referral_conservation(&[market]);
}

// inventory: positive
#[test]
fn claim_ref_10_000001_ok() {
    let (mut fixture, market) = funded(2_000_000_200);
    let before = fixture.snapshot(fixture.recipient);
    assert_eq!(before.ledger_balance, MIN_CLAIM + 1);
    fixture.claim(MIN_CLAIM + 1);
    let after = fixture.snapshot(fixture.recipient);
    assert_eq!(after.ledger_balance, 0);
    assert_eq!(after.ledger_claimed_total, MIN_CLAIM + 1);
    assert_eq!(after.referral_vault, before.referral_vault - MIN_CLAIM - 1);
    assert_eq!(after.recipient, before.recipient + MIN_CLAIM + 1);
    fixture.assert_referral_conservation(&[market]);
}

#[test]
fn claim_ref_amount_gt_balance_rejected() {
    let (mut fixture, market) = funded(2_000_000_000);
    let before = fixture.snapshot(fixture.recipient);
    let ix = fixture.claim_ix(
        fixture.roles.random.pubkey(),
        fixture.ledger,
        fixture.recipient,
        MIN_CLAIM + 1,
    );
    let referrer = fixture.roles.random.insecure_clone();
    assert_custom(
        fixture.send(&referrer, ix).unwrap_err(),
        CLAIM_EXCEEDS_BALANCE,
    );
    assert_eq!(fixture.snapshot(fixture.recipient), before);
    fixture.claim(MIN_CLAIM);
    fixture.assert_referral_conservation(&[market]);
}

// inventory: positive
#[test]
fn claim_ref_partial_leaves_remainder_accrued() {
    let (mut fixture, market) = funded(2_400_000_000);
    let before = fixture.snapshot(fixture.recipient);
    assert_eq!(before.ledger_balance, 12_000_000);
    fixture.claim(MIN_CLAIM);
    let after = fixture.snapshot(fixture.recipient);
    assert_eq!(after.ledger_balance, 2_000_000);
    assert_eq!(after.ledger_claimed_total, MIN_CLAIM);
    assert_eq!(after.referral_vault, 2_000_000);
    assert_eq!(after.recipient, before.recipient + MIN_CLAIM);
    fixture.assert_referral_conservation(&[market]);
    let ix = fixture.claim_ix(
        fixture.roles.random.pubkey(),
        fixture.ledger,
        fixture.recipient,
        MIN_CLAIM,
    );
    let referrer = fixture.roles.random.insecure_clone();
    assert_custom(
        fixture.send(&referrer, ix).unwrap_err(),
        CLAIM_EXCEEDS_BALANCE,
    );
    assert_eq!(fixture.snapshot(fixture.recipient), after);
}

// inventory: positive
#[test]
fn claim_ref_multi_market_sum() {
    let mut fixture = Fixture::new();
    let first = fixture.funded_market(71, 1_200_000_000);
    let second = fixture.funded_market(72, 1_200_000_000);
    let before = fixture.snapshot(fixture.recipient);
    assert_eq!(fixture.market(first).referral_swept, 6_000_000);
    assert_eq!(fixture.market(second).referral_swept, 6_000_000);
    assert_eq!(before.ledger_balance, 12_000_000);
    fixture.assert_referral_conservation(&[first, second]);
    fixture.claim(MIN_CLAIM); // no per-market 10 USDC requirement
    let after = fixture.snapshot(fixture.recipient);
    assert_eq!(after.ledger_balance, 2_000_000);
    assert_eq!(after.ledger_claimed_total, MIN_CLAIM);
    assert_eq!(after.recipient, before.recipient + MIN_CLAIM);
    fixture.assert_referral_conservation(&[first, second]);
}

#[test]
fn claim_ref_non_owner_or_payer_only() {
    let (mut fixture, market) = funded(2_000_000_000);
    let before = fixture.snapshot(fixture.recipient);
    let mut unsigned = fixture.claim_ix(
        fixture.roles.random.pubkey(),
        fixture.ledger,
        fixture.recipient,
        MIN_CLAIM,
    );
    unsigned
        .accounts
        .iter_mut()
        .find(|meta| meta.pubkey == fixture.roles.random.pubkey())
        .expect("referrer account meta")
        .is_signer = false;
    let payer = fixture.roles.payer.insecure_clone();
    assert_custom(
        fixture.send(&payer, unsigned).unwrap_err(),
        ACCOUNT_NOT_SIGNER,
    );
    assert_eq!(fixture.snapshot(fixture.recipient), before);

    let impostor = fixture.roles.admin.insecure_clone();
    let ix = fixture.claim_ix(
        impostor.pubkey(),
        fixture.ledger,
        fixture.recipient,
        MIN_CLAIM,
    );
    assert_custom(fixture.send(&impostor, ix).unwrap_err(), CONSTRAINT_SEEDS);
    assert_eq!(fixture.snapshot(fixture.recipient), before);

    fixture.claim(MIN_CLAIM); // real referrer remains entitled
    fixture.assert_referral_conservation(&[market]);
}

#[test]
fn claim_ref_recipient_mint() {
    let (mut fixture, market) = funded(2_000_000_000);
    let wrong = create_classic_token_accounts(
        &mut fixture.svm,
        &fixture.roles.payer,
        &fixture.roles.payer,
        &fixture.buyer,
        None,
        &fixture.roles.random.pubkey(),
        0,
    );
    assert_ne!(wrong.mint, fixture.mint);
    let before = fixture.snapshot(wrong.destination);
    let ix = fixture.claim_ix(
        fixture.roles.random.pubkey(),
        fixture.ledger,
        wrong.destination,
        MIN_CLAIM,
    );
    let referrer = fixture.roles.random.insecure_clone();
    assert_custom(
        fixture.send(&referrer, ix).unwrap_err(),
        CLAIM_INVALID_RECIPIENT_MINT,
    );
    assert_eq!(fixture.snapshot(wrong.destination), before);
    fixture.claim(MIN_CLAIM); // correct-mint control
    fixture.assert_referral_conservation(&[market]);
}

#[test]
fn claim_ref_recipient_is_referral_vault_rejected() {
    let (mut fixture, market) = funded(2_000_000_000);
    let before = fixture.snapshot(fixture.recipient);
    let ix = fixture.claim_ix(
        fixture.roles.random.pubkey(),
        fixture.ledger,
        fixture.referral_vault,
        MIN_CLAIM,
    );
    let referrer = fixture.roles.random.insecure_clone();
    assert_custom(
        fixture.send(&referrer, ix).unwrap_err(),
        ANCHOR_DUPLICATE_MUTABLE_ACCOUNT,
    );
    assert_eq!(fixture.snapshot(fixture.recipient), before);
    fixture.claim(MIN_CLAIM);
    fixture.assert_referral_conservation(&[market]);
}

#[test]
fn claim_ref_same_bytes_replay_single_debit() {
    let (mut fixture, market) = funded(4_000_000_000);
    assert!(fixture.svm.get_sigverify());
    let ix = fixture.claim_ix(
        fixture.roles.random.pubkey(),
        fixture.ledger,
        fixture.recipient,
        MIN_CLAIM,
    );
    let first = build_legacy_transaction(
        &fixture.svm,
        &fixture.roles.payer,
        &[&fixture.roles.random],
        std::slice::from_ref(&ix),
        1_400_000,
        41,
    )
    .expect("first exact packet");
    let replay = build_legacy_transaction(
        &fixture.svm,
        &fixture.roles.payer,
        &[&fixture.roles.random],
        &[ix],
        1_400_000,
        41,
    )
    .expect("identical exact packet");
    assert_eq!(first.packet_bytes(), replay.packet_bytes());
    let before = fixture.snapshot(fixture.recipient);
    send_legacy_transaction(&mut fixture.svm, first).expect("first signed claim succeeds");
    let after = fixture.snapshot(fixture.recipient);
    assert_eq!(after.ledger_balance, before.ledger_balance - MIN_CLAIM);
    assert_eq!(
        after.ledger_claimed_total,
        before.ledger_claimed_total + MIN_CLAIM
    );
    assert_eq!(after.referral_vault, before.referral_vault - MIN_CLAIM);
    assert_eq!(after.recipient, before.recipient + MIN_CLAIM);
    let duplicate = send_legacy_transaction(&mut fixture.svm, replay).unwrap_err();
    assert_eq!(duplicate.err, TransactionError::AlreadyProcessed);
    assert_eq!(fixture.snapshot(fixture.recipient), after);
    fixture.assert_referral_conservation(&[market]);
}

// inventory: positive
#[test]
fn trader_cashback_referrer_isolation() {
    let (mut fixture, market) = funded(2_000_000_000);
    let buyer_position = fixture
        .svm
        .get_account(&market.position)
        .expect("buyer Position");
    let buyer_source = token_amount(&fixture.svm, &fixture.source);
    let market_before = fixture.market(market);
    assert_eq!(market_before.cashback_accrued, MIN_CLAIM);
    assert_eq!(market_before.referral_accrued, MIN_CLAIM);
    fixture.claim(MIN_CLAIM);
    assert_eq!(
        fixture.svm.get_account(&market.position).unwrap(),
        buyer_position
    );
    assert_eq!(token_amount(&fixture.svm, &fixture.source), buyer_source);
    let market_after = fixture.market(market);
    assert_eq!(
        market_after.cashback_accrued,
        market_before.cashback_accrued
    );
    assert_eq!(market_after.paid_cashback, market_before.paid_cashback);
    assert_eq!(market_after.referral_swept, market_before.referral_swept);
    fixture.assert_referral_conservation(&[market]);
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 16,
        failure_persistence: Some(Box::new(FileFailurePersistence::SourceParallel(
            "proptest-regressions",
        ))),
        ..ProptestConfig::default()
    })]

    // inventory: positive
    #[test]
    fn invariant_referral_vault_ge_ledgers(
        gross_a in 2_000_000_000u64..=3_000_000_000,
        gross_b in 2_000_000_000u64..=3_000_000_000,
        donation in 1u64..=1_000_000,
    ) {
        // Each ledger can claim independently; the two buys and donation fit
        // within the buyer's 8_000_000_000-micro synthetic token balance.
        let gross_a = gross_a - gross_a % 200;
        let gross_b = gross_b - gross_b % 200;
        let accrued_a = gross_a / 200;
        let accrued_b = gross_b / 200;
        let mut fixture = Fixture::new();
        let first_referrer = fixture.roles.random.pubkey();
        let second_referrer = Keypair::new();
        fixture.svm.airdrop(&second_referrer.pubkey(), 1_000_000_000)
            .expect("fund second local referrer");
        prop_assert_ne!(first_referrer, second_referrer.pubkey());
        let second_ledger = Pubkey::find_program_address(
            &[state::seeds::REFERRER_LEDGER, second_referrer.pubkey().as_ref()],
            &ID,
        ).0;
        prop_assert_ne!(fixture.ledger, second_ledger);
        fixture.open_ledger_for(second_referrer.pubkey(), second_ledger);

        let (first_args, first) = fixture.market_keys_for_referrer(71, first_referrer);
        fixture.create_market(first_args, first);
        fixture.open_for_market_referrer(first, first_referrer);
        fixture.buy_referred_to(first, gross_a, 71, first_referrer);
        fixture.resolve(first);
        let (second_args, second) = fixture.market_keys_for_referrer(72, second_referrer.pubkey());
        fixture.create_market(second_args, second);
        fixture.open_for_market_referrer(second, second_referrer.pubkey());
        fixture.buy_referred_to(second, gross_b, 72, second_referrer.pubkey());
        fixture.resolve(second);

        // Account for every outstanding ledger, including an untouched one.
        // Equality also proves that a donation remains surplus after claims.
        let check_global = |fixture: &Fixture,
                            expected_a: (u64, u64),
                            expected_b: (u64, u64),
                            expected_donation: u64| {
            let ledgers = [fixture.ledger(), fixture.ledger_at(second_ledger)];
            assert_eq!((ledgers[0].balance, ledgers[0].claimed_total), expected_a);
            assert_eq!((ledgers[1].balance, ledgers[1].claimed_total), expected_b);
            let ledger_sum: u64 = ledgers.iter().map(|ledger| ledger.balance).sum();
            let claimed_sum: u64 = ledgers.iter().map(|ledger| ledger.claimed_total).sum();
            let swept_sum = fixture.market(first).referral_swept
                + fixture.market(second).referral_swept;
            assert_eq!(ledger_sum + claimed_sum, swept_sum);
            let vault = token_amount(&fixture.svm, &fixture.referral_vault);
            assert!(vault >= ledger_sum, "AC-7.6 vault covers all referrer ledgers");
            assert_eq!(vault, ledger_sum + expected_donation);
        };

        check_global(&fixture, (0, 0), (0, 0), 0);
        fixture.sweep_for_referrer(first, accrued_a, first_referrer, fixture.ledger);
        check_global(&fixture, (accrued_a, 0), (0, 0), 0);
        fixture.sweep_for_referrer(second, accrued_b, second_referrer.pubkey(), second_ledger);
        check_global(&fixture, (accrued_a, 0), (accrued_b, 0), 0);

        let recipient_before = token_amount(&fixture.svm, &fixture.recipient);
        fixture.claim(MIN_CLAIM);
        check_global(&fixture, (accrued_a - MIN_CLAIM, MIN_CLAIM), (accrued_b, 0), 0);
        let donate = transfer_checked_ix(
            &fixture.source,
            &fixture.mint,
            &fixture.referral_vault,
            &fixture.buyer.pubkey(),
            donation,
            6,
        );
        let buyer = fixture.buyer.insecure_clone();
        fixture.send(&buyer, donate).expect("independent token donation");
        check_global(&fixture, (accrued_a - MIN_CLAIM, MIN_CLAIM), (accrued_b, 0), donation);

        let second_claim = fixture.claim_ix(
            second_referrer.pubkey(), second_ledger, fixture.recipient, MIN_CLAIM,
        );
        fixture.send(&second_referrer, second_claim)
            .expect("second referrer claims its own ledger");
        check_global(
            &fixture,
            (accrued_a - MIN_CLAIM, MIN_CLAIM),
            (accrued_b - MIN_CLAIM, MIN_CLAIM),
            donation,
        );
        prop_assert_eq!(
            token_amount(&fixture.svm, &fixture.recipient),
            recipient_before + 2 * MIN_CLAIM,
        );
    }
}
