//! CP4 negative Buy matrix: exact local VM errors and a valid same-fixture control.

use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
use flashpoint_market::{accounts, instruction, state, ID};
use litesvm::{
    types::{FailedTransactionMetadata, TransactionMetadata},
    LiteSVM,
};
use local_harness::{
    build_legacy_transaction,
    program_fixture::load_market,
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, TOKEN},
};
use solana_account::Account;
use solana_instruction::{AccountMeta, Instruction};
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;
use std::cell::Cell;

const GROSS: u64 = 400_001;
const TOKEN_2022: Pubkey = pubkey!("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");

struct Fixture {
    svm: LiteSVM,
    payer: Keypair,
    buyer: Keypair,
    market: Pubkey,
    config: Pubkey,
    position: Pubkey,
    vault: Pubkey,
    mint: Pubkey,
    source: Pubkey,
    other_token: Pubkey,
    next_intent: Cell<u8>,
}

fn put<T: AccountSerialize>(svm: &mut LiteSVM, key: Pubkey, value: &T) {
    let mut data = Vec::new();
    value.try_serialize(&mut data).unwrap();
    svm.set_account(
        key,
        Account {
            lamports: 10_000_000,
            data,
            owner: ID,
            executable: false,
            rent_epoch: 0,
        },
    )
    .unwrap();
}

fn read<T: AccountDeserialize>(svm: &LiteSVM, key: Pubkey) -> T {
    let account = svm.get_account(&key).unwrap();
    T::try_deserialize(&mut account.data.as_slice()).unwrap()
}

impl Fixture {
    fn new() -> Self {
        let (svm, _) = load_market();
        let mut svm = svm.with_sigverify(true);
        let payer = Keypair::new();
        let buyer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 10_000_000_000).unwrap();
        let market_id = [7; 32];
        let (market, market_bump) =
            Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID);
        let (config, config_bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID);
        let (vault, vault_bump) =
            Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID);
        let (position, position_bump) = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                buyer.pubkey().as_ref(),
            ],
            &ID,
        );
        let tokens = create_classic_token_accounts(
            &mut svm,
            &payer,
            &payer,
            &buyer,
            Some(&payer.pubkey()),
            &market,
            1_500_000,
        );
        let vault_data = svm.get_account(&tokens.destination).unwrap();
        svm.set_account(vault, vault_data).unwrap();
        let c = state::Config {
            version: state::ACCOUNT_VERSION,
            bump: config_bump,
            usdc_mint: tokens.mint,
            ..Default::default()
        };
        put(&mut svm, config, &c);
        let mut m = state::Market {
            version: state::ACCOUNT_VERSION,
            bump: market_bump,
            vault_bump,
            market_id,
            status: state::status::OPEN,
            epoch: 1,
            event_seq: 1,
            k: 2,
            alpha_q64: state::ALPHA_Q64,
            ..Default::default()
        };
        m.outcomes[0].p = state::P0_Q64;
        m.outcomes[1].p = state::P0_Q64;
        put(&mut svm, market, &m);
        let p = state::Position {
            version: state::ACCOUNT_VERSION,
            bump: position_bump,
            market,
            authority: buyer.pubkey(),
            rent_refund_to: buyer.pubkey(),
            ..Default::default()
        };
        put(&mut svm, position, &p);
        Self {
            svm,
            payer,
            buyer,
            market,
            config,
            position,
            vault,
            mint: tokens.mint,
            source: tokens.source,
            other_token: tokens.destination,
            next_intent: Cell::new(1),
        }
    }

    fn buy_ix(
        &self,
        gross: u64,
        min_shares: u128,
        referrer: Option<Pubkey>,
        referral_accrual: Option<Pubkey>,
    ) -> Instruction {
        self.buy_ix_full(0, gross, min_shares, 1, referrer, referral_accrual)
    }

    fn buy_ix_full(
        &self,
        outcome: u8,
        gross: u64,
        min_shares: u128,
        expected_epoch: u32,
        referrer: Option<Pubkey>,
        referral_accrual: Option<Pubkey>,
    ) -> Instruction {
        let intent = self.next_intent.get();
        self.next_intent.set(intent.checked_add(1).unwrap());
        Instruction {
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
                referral_accrual,
                event_authority: Pubkey::find_program_address(&[b"__event_authority"], &ID).0,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome,
                gross,
                min_shares,
                expected_epoch,
                client_intent_id: [intent; 16],
                referrer,
            }
            .data(),
        }
    }

    #[allow(clippy::result_large_err)]
    fn send_meta(
        &mut self,
        ix: Instruction,
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        let tx =
            build_legacy_transaction(&self.svm, &self.payer, &[&self.buyer], &[ix], 1_400_000, 0)
                .unwrap();
        send_legacy_transaction(&mut self.svm, tx)
    }

    #[allow(clippy::result_large_err)]
    fn send(&mut self, ix: Instruction) -> Result<(), FailedTransactionMetadata> {
        self.send_meta(ix).map(|_| ())
    }

    fn edit_config(&mut self, edit: impl FnOnce(&mut state::Config)) {
        let mut config: state::Config = read(&self.svm, self.config);
        edit(&mut config);
        put(&mut self.svm, self.config, &config);
    }

    fn edit_position(&mut self, edit: impl FnOnce(&mut state::Position)) {
        let mut p: state::Position = read(&self.svm, self.position);
        edit(&mut p);
        put(&mut self.svm, self.position, &p);
    }
}

fn assert_custom(failure: FailedTransactionMetadata, code: u32) {
    assert!(
        matches!(failure.err, TransactionError::InstructionError(2, InstructionError::Custom(actual)) if actual == code),
        "{failure:?}"
    );
}

fn assert_untouched(f: &Fixture) {
    let market: state::Market = read(&f.svm, f.market);
    let position: state::Position = read(&f.svm, f.position);
    assert_eq!(market.total_gross, 0);
    assert_eq!(market.buy_count, 0);
    assert_eq!(market.event_seq, 1);
    assert_eq!(position.gross_paid, 0);
    assert_eq!(position.buy_count, 0);
    assert_eq!(token_amount(&f.svm, &f.source), 1_500_000);
    assert_eq!(token_amount(&f.svm, &f.vault), 0);
}

fn assert_valid_control(f: &mut Fixture) {
    f.send(f.buy_ix(GROSS, 0, None, None)).unwrap();
    assert_eq!(token_amount(&f.svm, &f.vault), GROSS);
    assert_eq!(read::<state::Market>(&f.svm, f.market).total_gross, GROSS);
}

#[test]
fn buy_missing_buyer_sig() {
    let mut f = Fixture::new();
    let mut ix = f.buy_ix(GROSS, 0, None, None);
    ix.accounts[3].is_signer = false;
    let tx = build_legacy_transaction(&f.svm, &f.payer, &[], &[ix], 1_400_000, 0).unwrap();
    assert_custom(send_legacy_transaction(&mut f.svm, tx).unwrap_err(), 3010);
    assert_untouched(&f);
    assert_valid_control(&mut f);
}

#[test]
fn buy_payer_only_rejected() {
    let mut f = Fixture::new();
    let mut ix = f.buy_ix(GROSS, 0, None, None);
    ix.accounts[3].pubkey = f.payer.pubkey();
    let tx = build_legacy_transaction(&f.svm, &f.payer, &[], &[ix], 1_400_000, 0).unwrap();
    assert_custom(send_legacy_transaction(&mut f.svm, tx).unwrap_err(), 2006);
    assert_untouched(&f);
    assert_valid_control(&mut f);
}

#[test]
fn buy_foreign_position() {
    let mut f = Fixture::new();
    let other_buyer = Keypair::new();
    let (foreign, bump) = Pubkey::find_program_address(
        &[
            state::seeds::POSITION,
            f.market.as_ref(),
            other_buyer.pubkey().as_ref(),
        ],
        &ID,
    );
    let position = state::Position {
        version: state::ACCOUNT_VERSION,
        bump,
        market: f.market,
        authority: other_buyer.pubkey(),
        rent_refund_to: other_buyer.pubkey(),
        ..Default::default()
    };
    put(&mut f.svm, foreign, &position);
    let mut ix = f.buy_ix(GROSS, 0, None, None);
    ix.accounts[2].pubkey = foreign;
    assert_custom(f.send(ix).unwrap_err(), 2006);
    assert_untouched(&f);
    assert_valid_control(&mut f);
}

#[test]
fn buy_noncanonical_bump() {
    let mut f = Fixture::new();
    let canonical = read::<state::Position>(&f.svm, f.position).bump;
    f.edit_position(|p| p.bump = canonical ^ 1);
    assert_custom(f.send(f.buy_ix(GROSS, 0, None, None)).unwrap_err(), 2006);
    assert_untouched(&f);
    f.edit_position(|p| p.bump = canonical);
    assert_valid_control(&mut f);
}

#[test]
fn buy_wrong_mint_or_vault() {
    let mut f = Fixture::new();
    let other = create_classic_token_accounts(
        &mut f.svm,
        &f.payer,
        &f.payer,
        &f.buyer,
        Some(&f.payer.pubkey()),
        &f.market,
        0,
    );
    let mut wrong_mint = f.buy_ix(GROSS, 0, None, None);
    wrong_mint.accounts[6].pubkey = other.mint;
    assert_custom(f.send(wrong_mint).unwrap_err(), 6410);
    let mut wrong_vault = f.buy_ix(GROSS, 0, None, None);
    wrong_vault.accounts[5].pubkey = f.other_token;
    assert_custom(f.send(wrong_vault).unwrap_err(), 2006);
    assert_untouched(&f);
    assert_valid_control(&mut f);
}

#[test]
fn buy_fake_token_program() {
    let mut f = Fixture::new();
    let mut ix = f.buy_ix(GROSS, 0, None, None);
    ix.accounts[7].pubkey = Pubkey::new_unique();
    assert_custom(f.send(ix).unwrap_err(), 3008);
    assert_untouched(&f);
    assert_valid_control(&mut f);
}

#[test]
fn buy_token2022_rejected() {
    let mut f = Fixture::new();
    let mut wrong_program = f.buy_ix(GROSS, 0, None, None);
    wrong_program.accounts[7].pubkey = TOKEN_2022;
    assert_custom(f.send(wrong_program).unwrap_err(), 3008);

    let fake_2022_mint = Pubkey::new_unique();
    let mut mint_account = f.svm.get_account(&f.mint).unwrap();
    mint_account.owner = TOKEN_2022;
    f.svm.set_account(fake_2022_mint, mint_account).unwrap();
    f.edit_config(|c| c.usdc_mint = fake_2022_mint);
    let mut wrong_mint_owner = f.buy_ix(GROSS, 0, None, None);
    wrong_mint_owner.accounts[6].pubkey = fake_2022_mint;
    assert_custom(f.send(wrong_mint_owner).unwrap_err(), 3007);
    assert_untouched(&f);
    let mint = f.mint;
    f.edit_config(|c| c.usdc_mint = mint);
    assert_valid_control(&mut f);
}

#[test]
fn buy_source_not_owned_by_buyer() {
    let mut f = Fixture::new();
    let mut ix = f.buy_ix(GROSS, 0, None, None);
    ix.accounts[4].pubkey = f.other_token;
    assert_custom(f.send(ix).unwrap_err(), 6410);
    assert_untouched(&f);
    assert_valid_control(&mut f);
}

#[test]
fn buy_duplicate_mutable_accounts() {
    let mut f = Fixture::new();
    let mut ix = f.buy_ix(GROSS, 0, None, None);
    ix.accounts[5].pubkey = f.source;
    assert_custom(f.send(ix).unwrap_err(), 2040);
    assert_untouched(&f);
    assert_valid_control(&mut f);
}

#[test]
fn buy_bad_instruction_data() {
    let mut f = Fixture::new();
    let mut ix = f.buy_ix(GROSS, 0, None, None);
    ix.data.truncate(8); // Valid discriminator, missing all Buy arguments.
    assert_custom(f.send(ix).unwrap_err(), 102);
    assert_untouched(&f);
    assert_valid_control(&mut f);
}

fn freeze_ix(f: &Fixture, discriminator: u8) -> Instruction {
    Instruction {
        program_id: TOKEN,
        accounts: vec![
            AccountMeta::new(f.source, false),
            AccountMeta::new_readonly(f.mint, false),
            AccountMeta::new_readonly(f.payer.pubkey(), true),
        ],
        data: vec![discriminator], // SPL Token FreezeAccount=10, ThawAccount=11.
    }
}

#[test]
fn buy_insufficient_or_frozen_source_no_change() {
    let mut f = Fixture::new();
    assert_custom(f.send(f.buy_ix(2_000_000, 0, None, None)).unwrap_err(), 1);
    assert_untouched(&f);
    let freeze =
        build_legacy_transaction(&f.svm, &f.payer, &[], &[freeze_ix(&f, 10)], 200_000, 0).unwrap();
    send_legacy_transaction(&mut f.svm, freeze).unwrap();
    assert_custom(f.send(f.buy_ix(GROSS, 0, None, None)).unwrap_err(), 17);
    assert_untouched(&f);
    let thaw =
        build_legacy_transaction(&f.svm, &f.payer, &[], &[freeze_ix(&f, 11)], 200_000, 0).unwrap();
    send_legacy_transaction(&mut f.svm, thaw).unwrap();
    assert_valid_control(&mut f);
}

#[test]
fn identical_bytes_replay_already_processed() {
    let mut f = Fixture::new();
    assert!(f.svm.get_sigverify());
    let ix = f.buy_ix(GROSS, 0, None, None);
    let first = build_legacy_transaction(
        &f.svm,
        &f.payer,
        &[&f.buyer],
        std::slice::from_ref(&ix),
        1_400_000,
        0,
    )
    .unwrap();
    let replay =
        build_legacy_transaction(&f.svm, &f.payer, &[&f.buyer], &[ix], 1_400_000, 0).unwrap();
    assert_eq!(first.packet_bytes(), replay.packet_bytes());
    send_legacy_transaction(&mut f.svm, first).unwrap();
    let failure = send_legacy_transaction(&mut f.svm, replay).unwrap_err();
    assert_eq!(failure.err, TransactionError::AlreadyProcessed);
    assert_eq!(token_amount(&f.svm, &f.source), 1_500_000 - GROSS);
    assert_eq!(token_amount(&f.svm, &f.vault), GROSS);
    assert_eq!(read::<state::Market>(&f.svm, f.market).total_gross, GROSS);
}

// inventory: positive
#[test]
fn buy_distinct_intent_both_execute() {
    let mut f = Fixture::new();
    assert!(f.svm.get_sigverify());
    let first_ix = f.buy_ix(GROSS, 0, None, None);
    let second_ix = f.buy_ix(GROSS, 0, None, None);
    assert_ne!(
        first_ix.data, second_ix.data,
        "distinct client intent bytes"
    );
    let first =
        build_legacy_transaction(&f.svm, &f.payer, &[&f.buyer], &[first_ix], 1_400_000, 0).unwrap();
    let second =
        build_legacy_transaction(&f.svm, &f.payer, &[&f.buyer], &[second_ix], 1_400_000, 0)
            .unwrap();
    assert_ne!(first.packet_bytes(), second.packet_bytes());
    send_legacy_transaction(&mut f.svm, first).unwrap();
    send_legacy_transaction(&mut f.svm, second).unwrap();
    let market: state::Market = read(&f.svm, f.market);
    let position: state::Position = read(&f.svm, f.position);
    assert_eq!(market.buy_count, 2);
    assert_eq!(position.buy_count, 2);
    assert_eq!(market.total_gross, 2 * GROSS);
    assert_eq!(token_amount(&f.svm, &f.source), 1_500_000 - 2 * GROSS);
    assert_eq!(token_amount(&f.svm, &f.vault), 2 * GROSS);
}
