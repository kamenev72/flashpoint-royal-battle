//! CP4 direct Buy tests seed already-open accounts; Create/Open are separate units.

use anchor_lang::{
    AccountDeserialize, AccountSerialize, AnchorDeserialize, Discriminator, InstructionData,
    ToAccountMetas,
};
use flashpoint_market::{accounts, events::Bought, instruction, state, ID};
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
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::Pubkey;
use solana_signer::Signer;
use solana_transaction_error::TransactionError;
use std::cell::Cell;

const GROSS: u64 = 400_001;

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
        let (mut svm, _) = load_market();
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

    fn edit_market(&mut self, edit: impl FnOnce(&mut state::Market)) {
        let mut m: state::Market = read(&self.svm, self.market);
        edit(&mut m);
        put(&mut self.svm, self.market, &m);
    }

    fn edit_position(&mut self, edit: impl FnOnce(&mut state::Position)) {
        let mut p: state::Position = read(&self.svm, self.position);
        edit(&mut p);
        put(&mut self.svm, self.position, &p);
    }

    fn referral(&mut self) -> (Pubkey, Pubkey) {
        let referrer = Pubkey::new_unique();
        let (key, bump) = Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                self.market.as_ref(),
                referrer.as_ref(),
            ],
            &ID,
        );
        let accrual = state::ReferralAccrual {
            version: state::ACCOUNT_VERSION,
            bump,
            market: self.market,
            referrer,
            ..Default::default()
        };
        put(&mut self.svm, key, &accrual);
        (referrer, key)
    }
}

fn assert_custom(failure: FailedTransactionMetadata, code: u32) {
    assert!(
        matches!(failure.err, TransactionError::InstructionError(2, InstructionError::Custom(actual)) if actual == code),
        "{failure:?}"
    );
}

// inventory: positive
#[test]
fn buy_exact_gross() {
    let mut f = Fixture::new();
    f.send(f.buy_ix(GROSS, 0, None, None)).unwrap();
    let fee = GROSS.div_ceil(50);
    let m: state::Market = read(&f.svm, f.market);
    let p: state::Position = read(&f.svm, f.position);
    assert_eq!(token_amount(&f.svm, &f.source), 1_500_000 - GROSS);
    assert_eq!(token_amount(&f.svm, &f.vault), GROSS);
    assert_eq!(m.total_gross, GROSS);
    assert_eq!(m.fee_locked, fee);
    assert_eq!(m.reserve_r, GROSS - fee);
    assert_eq!(m.cashback_accrued, 0);
    assert_eq!(m.referral_accrued, 0);
    assert_eq!(m.outcomes[0].r, GROSS - fee);
    assert_eq!(m.outcomes[0].s, p.shares[0]);
    assert_eq!(
        p.shares[0],
        u128::from(GROSS - fee) * 2 * (1_u128 << 64) / 1_000_000
    );
    assert_eq!(m.outcomes[0].p, state::P0_Q64);
    assert_eq!(m.event_seq, 2);
    assert_eq!(p.gross_paid, GROSS);
    assert_eq!(p.buy_count, 1);
}

#[test]
fn buy_gross_zero_one_rejected() {
    let mut f = Fixture::new();
    for gross in [0, 1] {
        let failure = f.send(f.buy_ix(gross, 0, None, None)).unwrap_err();
        assert_custom(failure, 6405);
        assert_eq!(token_amount(&f.svm, &f.vault), 0);
    }
    f.send(f.buy_ix(2, 0, None, None)).unwrap();
    assert_eq!(token_amount(&f.svm, &f.vault), 2);
}

// inventory: positive
#[test]
fn buy_second_does_not_reset_position() {
    let mut f = Fixture::new();
    f.send(f.buy_ix(GROSS, 0, None, None)).unwrap();
    let first: state::Position = read(&f.svm, f.position);
    f.send(f.buy_ix(GROSS, 0, None, None)).unwrap();
    let second: state::Position = read(&f.svm, f.position);
    let market: state::Market = read(&f.svm, f.market);
    assert!(second.shares[0] > first.shares[0]);
    assert_eq!(second.gross_paid, GROSS * 2);
    assert_eq!(second.buy_count, 2);
    assert_eq!(market.buy_count, 2);
    assert_eq!(market.event_seq, 3);
    assert_eq!(token_amount(&f.svm, &f.vault), GROSS * 2);
}

#[test]
fn buy_stale_epoch() {
    let mut f = Fixture::new();
    assert_custom(
        f.send(f.buy_ix_full(0, GROSS, 0, 0, None, None))
            .unwrap_err(),
        6402,
    );
    assert_eq!(token_amount(&f.svm, &f.vault), 0);
    assert_eq!(read::<state::Market>(&f.svm, f.market).buy_count, 0);
    f.send(f.buy_ix_full(0, GROSS, 0, 1, None, None)).unwrap();
    assert_eq!(token_amount(&f.svm, &f.vault), GROSS);
}

#[test]
fn buy_outcome_out_of_range() {
    let mut f = Fixture::new();
    assert_custom(
        f.send(f.buy_ix_full(2, GROSS, 0, 1, None, None))
            .unwrap_err(),
        6403,
    );
    assert_eq!(token_amount(&f.svm, &f.vault), 0);
    assert_eq!(read::<state::Market>(&f.svm, f.market).buy_count, 0);
    f.send(f.buy_ix_full(1, GROSS, 0, 1, None, None)).unwrap();
    assert_eq!(token_amount(&f.svm, &f.vault), GROSS);
}

#[test]
fn buy_paused_or_terminal_rejected() {
    let mut f = Fixture::new();
    for status in [
        state::status::PAUSED,
        state::status::RESOLVED,
        state::status::VOID,
    ] {
        f.edit_market(|m| m.status = status);
        assert_custom(f.send(f.buy_ix(GROSS, 0, None, None)).unwrap_err(), 6400);
        assert_eq!(token_amount(&f.svm, &f.source), 1_500_000);
        assert_eq!(token_amount(&f.svm, &f.vault), 0);
        assert_eq!(read::<state::Market>(&f.svm, f.market).buy_count, 0);
    }
    f.edit_market(|m| m.status = state::status::OPEN);
    f.send(f.buy_ix(GROSS, 0, None, None)).unwrap();
    assert_eq!(token_amount(&f.svm, &f.vault), GROSS);
}

#[test]
fn buy_admission_deadline_rejected_after_slot() {
    let mut f = Fixture::new();
    f.edit_market(|m| {
        m.admission_deadline_slot = 1;
    });
    f.svm.warp_to_slot(2);
    assert_custom(f.send(f.buy_ix(GROSS, 0, None, None)).unwrap_err(), 6401);
    f.edit_market(|m| m.admission_deadline_slot = 0);
    f.send(f.buy_ix(GROSS, 0, None, None)).unwrap();
}

// inventory: positive
#[test]
fn buy_fee_boundaries() {
    for (gross, fee) in [(2, 1), (199, 4), (200, 4), (201, 5)] {
        let mut f = Fixture::new();
        f.send(f.buy_ix(gross, 0, None, None)).unwrap();
        let m: state::Market = read(&f.svm, f.market);
        assert_eq!(m.total_gross, gross);
        assert_eq!(m.fee_locked, fee);
        assert_eq!(m.reserve_r, gross - fee);
        assert_eq!(token_amount(&f.svm, &f.vault), gross);
    }
}

// inventory: positive
#[test]
fn buy_referral_floor_199_200_201() {
    for (gross, fee, part) in [(199, 4, 0), (200, 4, 1), (201, 5, 1)] {
        let mut f = Fixture::new();
        let (referrer, accrual_key) = f.referral();
        f.send(f.buy_ix(gross, 0, Some(referrer), Some(accrual_key)))
            .unwrap();
        let m: state::Market = read(&f.svm, f.market);
        let p: state::Position = read(&f.svm, f.position);
        let accrual: state::ReferralAccrual = read(&f.svm, accrual_key);
        assert_eq!(m.total_gross, gross);
        assert_eq!(m.fee_locked, fee);
        assert_eq!(m.reserve_r, gross - fee);
        assert_eq!(m.cashback_accrued, part);
        assert_eq!(m.referral_accrued, part);
        assert_eq!(p.cashback_accrued, part);
        assert_eq!(accrual.amount, part);
        assert_eq!(token_amount(&f.svm, &f.vault), gross);
    }
}

#[test]
fn buy_referrer_accrual_presence_mismatch_rejected() {
    let mut f = Fixture::new();
    let (referrer, accrual) = f.referral();
    assert_custom(
        f.send(f.buy_ix(GROSS, 0, Some(referrer), None))
            .unwrap_err(),
        6407,
    );
    assert_custom(
        f.send(f.buy_ix(GROSS, 0, None, Some(accrual))).unwrap_err(),
        6407,
    );
    assert_eq!(token_amount(&f.svm, &f.vault), 0);
    f.send(f.buy_ix(GROSS, 0, Some(referrer), Some(accrual)))
        .unwrap();
}

#[test]
fn buy_self_referral_rejected() {
    let mut f = Fixture::new();
    let (_, accrual) = f.referral();
    assert_custom(
        f.send(f.buy_ix(GROSS, 0, Some(f.buyer.pubkey()), Some(accrual)))
            .unwrap_err(),
        6406,
    );
    assert_eq!(token_amount(&f.svm, &f.vault), 0);
    let (referrer, canonical) = f.referral();
    f.send(f.buy_ix(GROSS, 0, Some(referrer), Some(canonical)))
        .unwrap();
    assert_eq!(token_amount(&f.svm, &f.vault), GROSS);
}

#[test]
fn buy_accrual_pda_mismatch() {
    let mut f = Fixture::new();
    let (referrer, accrual) = f.referral();
    assert_custom(
        f.send(f.buy_ix(GROSS, 0, Some(Pubkey::new_unique()), Some(accrual)))
            .unwrap_err(),
        6408,
    );
    assert_eq!(token_amount(&f.svm, &f.vault), 0);
    f.send(f.buy_ix(GROSS, 0, Some(referrer), Some(accrual)))
        .unwrap();
    assert_eq!(token_amount(&f.svm, &f.vault), GROSS);
}

// inventory: positive
#[test]
fn buy_without_referrer_no_cashback() {
    let mut f = Fixture::new();
    f.send(f.buy_ix(GROSS, 0, None, None)).unwrap();
    let market: state::Market = read(&f.svm, f.market);
    let position: state::Position = read(&f.svm, f.position);
    assert_eq!(market.fee_locked, GROSS.div_ceil(50));
    assert_eq!(market.referral_accrued, 0);
    assert_eq!(market.cashback_accrued, 0);
    assert_eq!(position.cashback_accrued, 0);
    assert_eq!(token_amount(&f.svm, &f.vault), GROSS);
}

#[test]
fn buy_checked_overflows_fail_before_token_cpi() {
    let mut f = Fixture::new();
    f.edit_market(|m| m.buy_count = u64::MAX);
    assert_custom(f.send(f.buy_ix(GROSS, 0, None, None)).unwrap_err(), 6409);
    assert_eq!(token_amount(&f.svm, &f.vault), 0);
    f.edit_market(|m| m.buy_count = 0);
    f.edit_position(|p| p.buy_count = u32::MAX);
    assert_custom(f.send(f.buy_ix(GROSS, 0, None, None)).unwrap_err(), 6409);
    assert_eq!(token_amount(&f.svm, &f.vault), 0);
    f.edit_position(|p| p.buy_count = 0);
    f.send(f.buy_ix(GROSS, 0, None, None)).unwrap();
}

#[test]
fn buy_gross_u64_max_checked() {
    for with_referrer in [false, true] {
        let mut f = Fixture::new();
        let referral = with_referrer.then(|| f.referral());
        let (referrer, accrual) = referral
            .map(|(authority, ledger)| (Some(authority), Some(ledger)))
            .unwrap_or((None, None));
        f.edit_market(|m| m.total_gross = 1);
        assert_custom(
            f.send(f.buy_ix(u64::MAX, 0, referrer, accrual))
                .unwrap_err(),
            6409,
        );
        assert_eq!(token_amount(&f.svm, &f.source), 1_500_000);
        assert_eq!(token_amount(&f.svm, &f.vault), 0);
        f.edit_market(|m| m.total_gross = 0);
        f.send(f.buy_ix(GROSS, 0, referrer, accrual)).unwrap();
        assert_eq!(token_amount(&f.svm, &f.vault), GROSS);
    }
}

#[test]
fn buy_wrong_vault_source_owner_and_token_program_rejected() {
    let mut f = Fixture::new();
    let mut wrong_vault = f.buy_ix(GROSS, 0, None, None);
    wrong_vault.accounts[5].pubkey = f.other_token;
    assert_custom(f.send(wrong_vault).unwrap_err(), 2006);
    let mut wrong_source = f.buy_ix(GROSS, 0, None, None);
    wrong_source.accounts[4].pubkey = f.other_token;
    assert_custom(f.send(wrong_source).unwrap_err(), 6410);
    let mut duplicate = f.buy_ix(GROSS, 0, None, None);
    duplicate.accounts[5].pubkey = f.source;
    assert_custom(f.send(duplicate).unwrap_err(), 2040);
    let mut wrong_program = f.buy_ix(GROSS, 0, None, None);
    wrong_program.accounts[7].pubkey = Pubkey::default();
    assert_custom(f.send(wrong_program).unwrap_err(), 3008);
    assert_eq!(token_amount(&f.svm, &f.vault), 0);
    f.send(f.buy_ix(GROSS, 0, None, None)).unwrap();
}

#[test]
fn buy_cpi_failure_rolls_back() {
    let mut f = Fixture::new();
    let failure = f.send(f.buy_ix(2_000_000, 0, None, None)).unwrap_err();
    assert_custom(failure, 1);
    assert_eq!(token_amount(&f.svm, &f.vault), 0);
    assert_eq!(token_amount(&f.svm, &f.source), 1_500_000);
    let m: state::Market = read(&f.svm, f.market);
    let p: state::Position = read(&f.svm, f.position);
    assert_eq!(m.total_gross, 0);
    assert_eq!(m.event_seq, 1);
    assert_eq!(p.buy_count, 0);
    f.send(f.buy_ix(GROSS, 0, None, None)).unwrap();
}

// inventory: positive
#[test]
fn bought_post_state_matches_market() {
    let mut f = Fixture::new();
    let meta = f.send_meta(f.buy_ix(GROSS, 0, None, None)).unwrap();
    let market: state::Market = read(&f.svm, f.market);
    let event = meta
        .inner_instructions
        .iter()
        .flatten()
        .filter_map(|ix| {
            let bytes = &ix.instruction.data;
            if bytes.len() >= 16 && bytes[8..16] == Bought::DISCRIMINATOR[..] {
                Bought::try_from_slice(&bytes[16..]).ok()
            } else {
                None
            }
        })
        .next()
        .expect("Bought emit_cpi inner instruction");
    assert_eq!(event.envelope.event_seq, market.event_seq);
    assert_eq!(event.post_r, market.reserve_r);
    assert_eq!(event.post_s, market.outcomes[0].s);
    assert_eq!(event.post_p, market.outcomes[0].p);
    assert_eq!(event.shares, market.outcomes[0].s);
    assert_eq!(event.fee, GROSS.div_ceil(50));
    assert_eq!(event.net, GROSS - event.fee);
}

#[test]
fn buy_slippage_rejection() {
    let mut f = Fixture::new();
    let before_source = token_amount(&f.svm, &f.source);
    let failure = f.send(f.buy_ix(GROSS, u128::MAX, None, None)).unwrap_err();
    assert_custom(failure, 6404);
    assert_eq!(token_amount(&f.svm, &f.source), before_source);
    assert_eq!(token_amount(&f.svm, &f.vault), 0);
    let m: state::Market = read(&f.svm, f.market);
    assert_eq!(m.total_gross, 0);
    f.send(f.buy_ix(GROSS, 0, None, None)).unwrap();
}
