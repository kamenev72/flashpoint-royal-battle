//! CP7 money-out account substitution matrix against real classic SPL balances.
//!
//! The CP7 sweep and claim ABI must be merged before this integration test can
//! compile. Every rejected instruction is followed by an exact snapshot check;
//! the same accounts then complete a valid sweep and signed claim.

use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    state::{self, Config, Market, ReferralAccrual, ReferrerLedger},
    ID,
};
use litesvm::{types::FailedTransactionMetadata, LiteSVM};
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
const TOKEN_2022: Pubkey = pubkey!("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
const GROSS: u64 = 2_000_000_000;
const REFERRAL: u64 = GROSS / 200;
const CONSTRAINT_SEEDS: u32 = 2006;
const CONSTRAINT_ADDRESS: u32 = 2012;
const WRONG_OWNER: u32 = 3007;
const WRONG_PROGRAM: u32 = 3008;
const REFERRAL_INVALID_BUMP: u32 = 6813;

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
    .expect("seed synthetic local program account");
}

struct Fixture {
    svm: LiteSVM,
    payer: Keypair,
    referrer: Keypair,
    config: Pubkey,
    market: Pubkey,
    accrual: Pubkey,
    ledger: Pubkey,
    vault: Pubkey,
    referral_vault: Pubkey,
    mint: Pubkey,
    source: Pubkey,
    tracked: Vec<Pubkey>,
    nonce: u64,
}

impl Fixture {
    fn new() -> Self {
        let (mut svm, _) = load_market();
        let payer = Keypair::new();
        let referrer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 10_000_000_000)
            .expect("fund local fee and rent payer");
        let (config, config_bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID);
        let (referral_vault, referral_vault_bump) =
            Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID);
        let market_id = [0x79; 32];
        let (market, market_bump) =
            Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID);
        let (vault, vault_bump) =
            Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID);
        let (accrual, accrual_bump) = Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                market.as_ref(),
                referrer.pubkey().as_ref(),
            ],
            &ID,
        );
        let ledger = Pubkey::find_program_address(
            &[state::seeds::REFERRER_LEDGER, referrer.pubkey().as_ref()],
            &ID,
        )
        .0;
        let tokens = create_classic_token_accounts(
            &mut svm,
            &payer,
            &payer,
            &payer,
            Some(&payer.pubkey()),
            &config,
            GROSS + REFERRAL,
        );
        let referral_token = svm.get_account(&tokens.destination).unwrap();
        svm.set_account(referral_vault, referral_token.clone())
            .expect("seed canonical classic SPL referral vault");
        let mut market_token = referral_token;
        market_token.data[32..64].copy_from_slice(market.as_ref());
        svm.set_account(vault, market_token)
            .expect("seed canonical classic SPL market vault");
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
                status: state::status::RESOLVED,
                k: 2,
                event_seq: 1,
                reserve_r: GROSS - (GROSS / 50),
                total_gross: GROSS,
                fee_locked: GROSS / 50,
                cashback_accrued: REFERRAL,
                referral_accrued: REFERRAL,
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
                referrer: referrer.pubkey(),
                amount: REFERRAL,
                rent_refund_to: payer.pubkey(),
                ..ReferralAccrual::default()
            },
        );
        let mut fixture = Self {
            svm,
            payer,
            referrer,
            config,
            market,
            accrual,
            ledger,
            vault,
            referral_vault,
            mint: tokens.mint,
            source: tokens.source,
            tracked: vec![
                config,
                market,
                accrual,
                ledger,
                vault,
                referral_vault,
                tokens.mint,
                tokens.source,
            ],
            nonce: 0,
        };
        fixture
            .send(
                transfer_checked_ix(
                    &fixture.source,
                    &fixture.mint,
                    &fixture.vault,
                    &fixture.payer.pubkey(),
                    GROSS,
                    state::USDC_DECIMALS,
                ),
                false,
            )
            .expect("fund market vault with real SPL transfer");
        fixture
            .send(fixture.open_ledger_ix(fixture.referrer.pubkey()), false)
            .expect("open canonical ReferrerLedger");
        assert_eq!(token_amount(&fixture.svm, &fixture.vault), GROSS);
        assert_eq!(token_amount(&fixture.svm, &fixture.referral_vault), 0);
        fixture
    }

    fn open_ledger_ix(&self, referrer: Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::OpenReferrerLedger {
                payer: self.payer.pubkey(),
                referrer,
                referrer_ledger: Pubkey::find_program_address(
                    &[state::seeds::REFERRER_LEDGER, referrer.as_ref()],
                    &ID,
                )
                .0,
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
                referrer: self.referrer.pubkey(),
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

    fn claim_ix(&self) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::ClaimReferral {
                config: self.config,
                referrer_ledger: self.ledger,
                referrer: self.referrer.pubkey(),
                referral_vault: self.referral_vault,
                recipient: self.source,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::ClaimReferral { amount: REFERRAL }.data(),
        }
    }

    #[allow(clippy::result_large_err)]
    fn send(
        &mut self,
        ix: Instruction,
        referrer_signs: bool,
    ) -> Result<litesvm::types::TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let referrer = self.referrer.insecure_clone();
        let signers: &[&Keypair] = if referrer_signs { &[&referrer] } else { &[] };
        let tx = build_legacy_transaction(
            &self.svm,
            &self.payer,
            signers,
            &[ix],
            1_400_000,
            self.nonce,
        )
        .expect("signed local packet fits 1232 bytes");
        send_legacy_transaction(&mut self.svm, tx)
    }

    fn snapshot(&self) -> Vec<(Pubkey, Account)> {
        self.tracked
            .iter()
            .map(|key| {
                (
                    *key,
                    self.svm.get_account(key).expect("tracked account exists"),
                )
            })
            .collect()
    }

    fn reject(&mut self, ix: Instruction, claim: bool, code: u32, label: &str) {
        let before = self.snapshot();
        let failure = self.send(ix, claim).unwrap_err();
        assert_eq!(
            failure.err,
            TransactionError::InstructionError(2, InstructionError::Custom(code)),
            "{label}: exact Anchor/program error: {failure:?}"
        );
        assert_eq!(
            self.snapshot(),
            before,
            "{label}: no state or SPL money movement"
        );
    }

    fn substitute(ix: &mut Instruction, old: Pubkey, new: Pubkey) {
        ix.accounts
            .iter_mut()
            .find(|meta| meta.pubkey == old)
            .expect("target account occurs in instruction")
            .pubkey = new;
    }

    fn foreign_market(&mut self) -> Pubkey {
        let market_id = [0x7a; 32];
        let (address, bump) =
            Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID);
        let mut other = self.market_state();
        other.market_id = market_id;
        other.bump = bump;
        put(&mut self.svm, address, &other);
        self.tracked.push(address);
        address
    }

    fn market_state(&self) -> Market {
        let account = self.svm.get_account(&self.market).unwrap();
        Market::try_deserialize(&mut account.data.as_slice()).unwrap()
    }

    fn config_state(&self) -> Config {
        let account = self.svm.get_account(&self.config).unwrap();
        Config::try_deserialize(&mut account.data.as_slice()).unwrap()
    }

    fn ledger_state(&self) -> ReferrerLedger {
        let account = self.svm.get_account(&self.ledger).unwrap();
        ReferrerLedger::try_deserialize(&mut account.data.as_slice()).unwrap()
    }
}

#[test]
fn money_out_account_substitution_matrix_referral() {
    let mut f = Fixture::new();
    let wrong = create_classic_token_accounts(
        &mut f.svm,
        &f.payer,
        &f.payer,
        &f.payer,
        None,
        &f.referrer.pubkey(),
        0,
    );
    f.tracked
        .extend([wrong.mint, wrong.source, wrong.destination]);

    let mut fake_program = f.sweep_ix();
    Fixture::substitute(&mut fake_program, TOKEN, Pubkey::new_unique());
    let before_fake = f.snapshot();
    let failure = f.send(fake_program, false).unwrap_err();
    assert_eq!(
        failure.err,
        TransactionError::InstructionError(2, InstructionError::Custom(WRONG_PROGRAM))
    );
    assert_eq!(f.snapshot(), before_fake);
    let mut ix = f.sweep_ix();
    Fixture::substitute(&mut ix, TOKEN, TOKEN_2022);
    f.reject(ix, false, WRONG_PROGRAM, "sweep Token-2022 program");
    let original_mint = f.svm.get_account(&f.mint).unwrap();
    let mut token_2022_mint = original_mint.clone();
    token_2022_mint.owner = TOKEN_2022;
    f.svm.set_account(f.mint, token_2022_mint).unwrap();
    f.reject(
        f.sweep_ix(),
        false,
        WRONG_OWNER,
        "sweep Token-2022 mint owner",
    ); // Custom(3007)
    f.svm.set_account(f.mint, original_mint).unwrap();

    let mut ix = f.sweep_ix();
    Fixture::substitute(&mut ix, f.mint, wrong.mint);
    f.reject(ix, false, CONSTRAINT_ADDRESS, "sweep wrong classic mint"); // Custom(2012)
    let mut ix = f.sweep_ix();
    Fixture::substitute(&mut ix, f.vault, f.source);
    f.reject(ix, false, CONSTRAINT_SEEDS, "sweep wrong market vault"); // Custom(2006)
    let mut ix = f.sweep_ix();
    Fixture::substitute(&mut ix, f.referral_vault, wrong.destination);
    f.reject(ix, false, CONSTRAINT_SEEDS, "sweep wrong referral vault"); // Custom(2006)
    let foreign_market = f.foreign_market();
    let mut ix = f.sweep_ix();
    Fixture::substitute(&mut ix, f.market, foreign_market);
    f.reject(
        ix,
        false,
        CONSTRAINT_SEEDS,
        "sweep foreign market/accrual pair",
    ); // Custom(2006)

    let mut noncanonical = f.market_state();
    let canonical_market_bump = noncanonical.bump;
    noncanonical.bump ^= 1;
    put(&mut f.svm, f.market, &noncanonical);
    f.reject(
        f.sweep_ix(),
        false,
        REFERRAL_INVALID_BUMP,
        "sweep stored market bump",
    ); // Custom(6813)
    noncanonical.bump = canonical_market_bump;
    put(&mut f.svm, f.market, &noncanonical);

    f.send(f.sweep_ix(), false)
        .expect("canonical sweep positive control");
    assert_eq!(token_amount(&f.svm, &f.vault), GROSS - REFERRAL);
    assert_eq!(token_amount(&f.svm, &f.referral_vault), REFERRAL);

    for (program, label) in [
        (Pubkey::new_unique(), "claim fake token program"),
        (TOKEN_2022, "claim Token-2022 program"),
    ] {
        let mut ix = f.claim_ix();
        Fixture::substitute(&mut ix, TOKEN, program);
        f.reject(ix, true, WRONG_PROGRAM, label); // Custom(3008)
    }
    let original_referral_vault = f.svm.get_account(&f.referral_vault).unwrap();
    let mut token_2022_vault = original_referral_vault.clone();
    token_2022_vault.owner = TOKEN_2022;
    f.svm
        .set_account(f.referral_vault, token_2022_vault)
        .unwrap();
    f.reject(
        f.claim_ix(),
        true,
        WRONG_OWNER,
        "claim Token-2022 vault owner",
    ); // Custom(3007)
    f.svm
        .set_account(f.referral_vault, original_referral_vault)
        .unwrap();

    let mut ix = f.claim_ix();
    Fixture::substitute(&mut ix, f.mint, wrong.mint);
    f.reject(ix, true, CONSTRAINT_ADDRESS, "claim wrong classic mint"); // Custom(2012)
    let mut ix = f.claim_ix();
    Fixture::substitute(&mut ix, f.referral_vault, f.vault);
    f.reject(ix, true, CONSTRAINT_SEEDS, "claim wrong referral vault"); // Custom(2006)

    let mut noncanonical = f.config_state();
    let canonical_config_bump = noncanonical.bump;
    noncanonical.bump ^= 1;
    put(&mut f.svm, f.config, &noncanonical);
    f.reject(
        f.claim_ix(),
        true,
        CONSTRAINT_SEEDS,
        "claim stored Config bump",
    ); // Custom(2006)
    noncanonical.bump = canonical_config_bump;
    put(&mut f.svm, f.config, &noncanonical);

    let mut noncanonical = f.ledger_state();
    let canonical_ledger_bump = noncanonical.bump;
    noncanonical.bump ^= 1;
    put(&mut f.svm, f.ledger, &noncanonical);
    f.reject(
        f.claim_ix(),
        true,
        CONSTRAINT_SEEDS,
        "claim stored ReferrerLedger bump",
    ); // Custom(2006)
    noncanonical.bump = canonical_ledger_bump;
    put(&mut f.svm, f.ledger, &noncanonical);

    f.send(f.claim_ix(), true)
        .expect("canonical signed claim positive control");
    assert_eq!(token_amount(&f.svm, &f.referral_vault), 0);
    assert_eq!(token_amount(&f.svm, &f.source), 2 * REFERRAL);
}
