//! CP7 sweep controls against the market SBF program and classic SPL balances.
//!
//! This test precedes the CP7 ABI. It assumes `OpenReferrerLedger` has payer,
//! referrer, referrer_ledger and system_program accounts; `SweepReferral` has
//! config, market, referrer, referral_accrual, referrer_ledger, vault,
//! referral_vault, usdc_mint, token_program and emit_cpi accounts. The CP7
//! implementation must reconcile these names and the provisional 6800-domain
//! error codes before this test can compile. The account and money assertions
//! below are the AC-5.11 contract, independent of those spelling choices.

use anchor_lang::{
    AccountDeserialize, AccountSerialize, AnchorDeserialize, Discriminator, InstructionData,
    ToAccountMetas,
};
use flashpoint_market::{
    accounts,
    events::ReferralSwept,
    instruction,
    state::{self, Config, Market, ReferralAccrual, ReferrerLedger},
    ID,
};
use litesvm::{
    types::{FailedTransactionMetadata, TransactionMetadata},
    LiteSVM,
};
use local_harness::{
    build_legacy_transaction,
    program_fixture::load_market,
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, transfer_checked_ix, TOKEN},
};
use solana_account::Account;
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const GROSS: u64 = 400_000_000;
const REFERRAL_AMOUNT: u64 = GROSS / 200;
// Provisional CP7 ReferralError domain. The implementing unit owns final names.
const NOT_RESOLVED: u32 = 6800;
const ALREADY_SWEPT: u32 = 6801;
const INVALID_REFERRAL: u32 = 6802;
const INVALID_LEDGER: u32 = 6803;
const CONSTRAINT_SEEDS: u32 = 2006;

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn put<T: AccountSerialize>(svm: &mut LiteSVM, key: Pubkey, value: &T) {
    let mut data = Vec::new();
    value
        .try_serialize(&mut data)
        .expect("Anchor account serializes");
    svm.set_account(
        key,
        Account {
            lamports: svm.minimum_balance_for_rent_exemption(data.len()),
            data,
            owner: ID,
            executable: false,
            rent_epoch: 0,
        },
    )
    .expect("seed local program account");
}

fn read<T: AccountDeserialize>(svm: &LiteSVM, key: Pubkey) -> T {
    let account = svm.get_account(&key).expect("program account exists");
    T::try_deserialize(&mut account.data.as_slice()).expect("Anchor account data")
}

fn assert_custom(failure: FailedTransactionMetadata, code: u32) {
    assert_eq!(
        failure.err,
        TransactionError::InstructionError(2, InstructionError::Custom(code)),
        "exact error after two ComputeBudget instructions: {failure:?}"
    );
}

fn swept_event(meta: &TransactionMetadata) -> ReferralSwept {
    let events = meta
        .inner_instructions
        .iter()
        .flatten()
        .filter_map(|inner| {
            let bytes = &inner.instruction.data;
            if bytes.len() >= 16 && bytes[8..16] == ReferralSwept::DISCRIMINATOR[..] {
                ReferralSwept::try_from_slice(&bytes[16..]).ok()
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 1, "one ReferralSwept CPI event");
    events.into_iter().next().unwrap()
}

#[derive(Debug, PartialEq)]
struct MoneyState {
    market: Account,
    accrual: Account,
    ledger: Account,
    vault: Account,
    referral_vault: Account,
}

struct Fixture {
    svm: LiteSVM,
    payer: Keypair,
    mint: Pubkey,
    source: Pubkey,
    config: Pubkey,
    market: Pubkey,
    vault: Pubkey,
    referral_vault: Pubkey,
    referrer: Pubkey,
    accrual: Pubkey,
    ledger: Pubkey,
    nonce: u64,
}

impl Fixture {
    fn new(status: u8) -> Self {
        let (mut svm, _) = load_market();
        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 10_000_000_000)
            .expect("fund local fee and rent payer");
        let (config, config_bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID);
        let (referral_vault, referral_vault_bump) =
            Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID);
        let market_id = [0x71; 32];
        let (market, market_bump) =
            Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID);
        let (vault, vault_bump) =
            Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID);
        let referrer = Pubkey::new_unique();
        let (accrual, accrual_bump) = Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                market.as_ref(),
                referrer.as_ref(),
            ],
            &ID,
        );
        let ledger =
            Pubkey::find_program_address(&[state::seeds::REFERRER_LEDGER, referrer.as_ref()], &ID)
                .0;

        let tokens = create_classic_token_accounts(
            &mut svm,
            &payer,
            &payer,
            &payer,
            Some(&payer.pubkey()),
            &config,
            GROSS + 10_000_000,
        );
        let referral_token = svm
            .get_account(&tokens.destination)
            .expect("initialized classic SPL token account");
        svm.set_account(referral_vault, referral_token.clone())
            .expect("seed canonical referral token vault");
        let mut market_token = referral_token;
        market_token.data[32..64].copy_from_slice(market.as_ref());
        svm.set_account(vault, market_token)
            .expect("seed canonical market token vault");
        put(
            &mut svm,
            config,
            &Config {
                version: state::ACCOUNT_VERSION,
                bump: config_bump,
                usdc_mint: tokens.mint,
                referral_vault,
                referral_vault_bump,
                ..Config::default()
            },
        );
        put(
            &mut svm,
            market,
            &Market {
                version: state::ACCOUNT_VERSION,
                bump: market_bump,
                vault_bump,
                market_id,
                status,
                k: 2,
                event_seq: 1,
                reserve_r: GROSS - (GROSS / 50),
                total_gross: GROSS,
                fee_locked: GROSS / 50,
                cashback_accrued: REFERRAL_AMOUNT,
                referral_accrued: REFERRAL_AMOUNT,
                r_final: GROSS - (GROSS / 50),
                s_winner: 1,
                ..Market::default()
            },
        );
        put(
            &mut svm,
            accrual,
            &ReferralAccrual {
                version: state::ACCOUNT_VERSION,
                bump: accrual_bump,
                market,
                referrer,
                amount: REFERRAL_AMOUNT,
                swept: false,
                rent_refund_to: payer.pubkey(),
                ..ReferralAccrual::default()
            },
        );
        let mut fixture = Self {
            svm,
            payer,
            mint: tokens.mint,
            source: tokens.source,
            config,
            market,
            vault,
            referral_vault,
            referrer,
            accrual,
            ledger,
            nonce: 0,
        };
        let fund = transfer_checked_ix(
            &fixture.source,
            &fixture.mint,
            &fixture.vault,
            &fixture.payer.pubkey(),
            GROSS,
            state::USDC_DECIMALS,
        );
        fixture.send(fund).expect("fund market vault through SPL");
        fixture
            .send(fixture.open_ledger_ix(fixture.referrer))
            .expect("permissionless open_referrer_ledger");
        assert_eq!(token_amount(&fixture.svm, &fixture.vault), GROSS);
        assert_eq!(token_amount(&fixture.svm, &fixture.referral_vault), 0);
        fixture
    }

    fn snapshot(&self) -> MoneyState {
        MoneyState {
            market: self.svm.get_account(&self.market).unwrap(),
            accrual: self.svm.get_account(&self.accrual).unwrap(),
            ledger: self.svm.get_account(&self.ledger).unwrap(),
            vault: self.svm.get_account(&self.vault).unwrap(),
            referral_vault: self.svm.get_account(&self.referral_vault).unwrap(),
        }
    }

    fn open_ledger_ix(&self, referrer: Pubkey) -> Instruction {
        let ledger =
            Pubkey::find_program_address(&[state::seeds::REFERRER_LEDGER, referrer.as_ref()], &ID)
                .0;
        Instruction {
            program_id: ID,
            accounts: accounts::OpenReferrerLedger {
                payer: self.payer.pubkey(),
                referrer,
                referrer_ledger: ledger,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferrerLedger {}.data(),
        }
    }

    fn sweep_ix(&self) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::SweepReferral {
                config: self.config,
                market: self.market,
                referrer: self.referrer,
                referral_accrual: self.accrual,
                referrer_ledger: self.ledger,
                vault: self.vault,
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

    #[allow(clippy::result_large_err)]
    fn send(&mut self, ix: Instruction) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let tx =
            build_legacy_transaction(&self.svm, &self.payer, &[], &[ix], 1_400_000, self.nonce)
                .expect("local signed transaction fits 1232 bytes");
        send_legacy_transaction(&mut self.svm, tx)
    }

    fn seed_foreign_market_and_vault(&mut self) -> (Pubkey, Pubkey) {
        let market_id = [0x72; 32];
        let (market, bump) = Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID);
        let (vault, vault_bump) =
            Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID);
        let mut other: Market = read(&self.svm, self.market);
        other.market_id = market_id;
        other.bump = bump;
        other.vault_bump = vault_bump;
        put(&mut self.svm, market, &other);
        let mut token = self.svm.get_account(&self.referral_vault).unwrap();
        token.data[32..64].copy_from_slice(market.as_ref());
        self.svm.set_account(vault, token).unwrap();
        (market, vault)
    }
}

// inventory: positive
#[test]
fn sweep_once() {
    let mut f = Fixture::new(state::status::RESOLVED);
    let before = f.snapshot();
    let event = swept_event(&f.send(f.sweep_ix()).expect("permissionless sweep succeeds"));
    assert_eq!(event.envelope.market, f.market);
    assert_eq!(event.envelope.event_seq, 2);
    assert_eq!(event.referrer, f.referrer);
    assert_eq!(event.amount, REFERRAL_AMOUNT);
    assert_eq!(token_amount(&f.svm, &f.vault), GROSS - REFERRAL_AMOUNT);
    assert_eq!(token_amount(&f.svm, &f.referral_vault), REFERRAL_AMOUNT);
    assert_eq!(token_amount(&f.svm, &f.source), 10_000_000);
    let market: Market = read(&f.svm, f.market);
    let ledger: ReferrerLedger = read(&f.svm, f.ledger);
    let accrual: ReferralAccrual = read(&f.svm, f.accrual);
    assert_eq!(market.referral_swept, REFERRAL_AMOUNT);
    assert_eq!(market.event_seq, 2);
    assert_eq!(market.referral_accrued, REFERRAL_AMOUNT);
    assert_eq!(market.cashback_accrued, REFERRAL_AMOUNT);
    assert_eq!(ledger.balance, REFERRAL_AMOUNT);
    assert_eq!(ledger.claimed_total, 0);
    assert!(accrual.swept);
    assert_eq!(accrual.amount, REFERRAL_AMOUNT);
    assert_ne!(f.snapshot(), before);

    let after_first = f.snapshot();
    assert_custom(f.send(f.sweep_ix()).unwrap_err(), ALREADY_SWEPT);
    assert_eq!(
        f.snapshot(),
        after_first,
        "new signature cannot double debit"
    );
}

#[test]
fn sweep_only_resolved() {
    for status in [state::status::OPEN, state::status::PAUSED] {
        let mut f = Fixture::new(status);
        let before = f.snapshot();
        assert_custom(f.send(f.sweep_ix()).unwrap_err(), NOT_RESOLVED);
        assert_eq!(f.snapshot(), before, "failed sweep is atomic");
    }
    let mut resolved = Fixture::new(state::status::RESOLVED);
    resolved
        .send(resolved.sweep_ix())
        .expect("resolved control");
    assert_eq!(
        token_amount(&resolved.svm, &resolved.referral_vault),
        REFERRAL_AMOUNT
    );
}

#[test]
fn sweep_void_rejected() {
    let mut f = Fixture::new(state::status::VOID);
    let before = f.snapshot();
    assert_custom(f.send(f.sweep_ix()).unwrap_err(), NOT_RESOLVED);
    assert_eq!(f.snapshot(), before, "VOID cancels referral sweep");
    let mut resolved = Fixture::new(state::status::RESOLVED);
    resolved
        .send(resolved.sweep_ix())
        .expect("resolved control");
    assert_eq!(
        token_amount(&resolved.svm, &resolved.referral_vault),
        REFERRAL_AMOUNT
    );
}

#[test]
fn sweep_foreign_ledger_rejected() {
    let mut f = Fixture::new(state::status::RESOLVED);
    let foreign_referrer = Pubkey::new_unique();
    f.send(f.open_ledger_ix(foreign_referrer))
        .expect("other referrer ledger exists");
    let foreign_ledger = Pubkey::find_program_address(
        &[state::seeds::REFERRER_LEDGER, foreign_referrer.as_ref()],
        &ID,
    )
    .0;
    let before = f.snapshot();
    let mut wrong = f.sweep_ix();
    let ledger_meta = wrong
        .accounts
        .iter_mut()
        .find(|meta| meta.pubkey == f.ledger)
        .expect("sweep ledger meta");
    ledger_meta.pubkey = foreign_ledger;
    assert_custom(f.send(wrong).unwrap_err(), CONSTRAINT_SEEDS);
    assert_eq!(f.snapshot(), before);

    let mut ledger: ReferrerLedger = read(&f.svm, f.ledger);
    ledger.referrer = foreign_referrer;
    put(&mut f.svm, f.ledger, &ledger);
    let before = f.snapshot();
    assert_custom(f.send(f.sweep_ix()).unwrap_err(), INVALID_LEDGER);
    assert_eq!(f.snapshot(), before, "bad ledger field cannot move funds");

    ledger.referrer = f.referrer;
    put(&mut f.svm, f.ledger, &ledger);
    f.send(f.sweep_ix()).expect("bound ledger control");
    assert_eq!(token_amount(&f.svm, &f.referral_vault), REFERRAL_AMOUNT);
}

#[test]
fn sweep_foreign_market_or_vault_rejected() {
    let mut f = Fixture::new(state::status::RESOLVED);
    let (foreign_market, foreign_vault) = f.seed_foreign_market_and_vault();
    let before = f.snapshot();

    let mut wrong_market = f.sweep_ix();
    wrong_market
        .accounts
        .iter_mut()
        .find(|meta| meta.pubkey == f.market)
        .expect("sweep market meta")
        .pubkey = foreign_market;
    assert_custom(f.send(wrong_market).unwrap_err(), CONSTRAINT_SEEDS);
    assert_eq!(f.snapshot(), before);

    let mut wrong_vault = f.sweep_ix();
    wrong_vault
        .accounts
        .iter_mut()
        .find(|meta| meta.pubkey == f.vault)
        .expect("sweep vault meta")
        .pubkey = foreign_vault;
    assert_custom(f.send(wrong_vault).unwrap_err(), CONSTRAINT_SEEDS);
    assert_eq!(f.snapshot(), before);

    let mut accrual: ReferralAccrual = read(&f.svm, f.accrual);
    accrual.referrer = Pubkey::new_unique();
    put(&mut f.svm, f.accrual, &accrual);
    let before = f.snapshot();
    assert_custom(f.send(f.sweep_ix()).unwrap_err(), INVALID_REFERRAL);
    assert_eq!(f.snapshot(), before, "bad accrual field cannot move funds");

    accrual.referrer = f.referrer;
    put(&mut f.svm, f.accrual, &accrual);
    f.send(f.sweep_ix()).expect("canonical bindings control");
    assert_eq!(token_amount(&f.svm, &f.referral_vault), REFERRAL_AMOUNT);
}
