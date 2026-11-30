//! CP2 O5: classic SPL Token behavior in LiteSVM 0.12, without a market ELF.

use litesvm::{
    types::{FailedTransactionMetadata, TransactionMetadata},
    LiteSVM,
};
use local_harness::{
    build_legacy_transaction, send_legacy_transaction,
    token_fixture::{
        assert_mint_freeze_authority, token_amount, transfer_checked_ix, ClassicTokenFixture,
        DECIMALS, INITIAL_BALANCE, TRANSFER_AMOUNT,
    },
};
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

#[allow(clippy::result_large_err)]
fn send(
    svm: &mut LiteSVM,
    payer: &Keypair,
    instruction: Instruction,
) -> Result<TransactionMetadata, FailedTransactionMetadata> {
    let checked = build_legacy_transaction(svm, payer, &[], &[instruction], 200_000, 0)
        .expect("O5 transfer packet fits and is signed");
    send_legacy_transaction(svm, checked)
}

#[test]
fn o5_transfer_checked_six_decimal_mint_with_freeze_authority() {
    let mut f = ClassicTokenFixture::new();
    let accounts = &f.accounts;
    assert_mint_freeze_authority(&f.svm, &accounts.mint, &f.payer.pubkey());
    assert_eq!(token_amount(&f.svm, &accounts.source), INITIAL_BALANCE);
    assert_eq!(token_amount(&f.svm, &accounts.destination), 0);

    let transfer = transfer_checked_ix(
        &accounts.source,
        &accounts.mint,
        &accounts.destination,
        &f.payer.pubkey(),
        TRANSFER_AMOUNT,
        DECIMALS,
    );
    send(&mut f.svm, &f.payer, transfer).expect("six-decimal transfer_checked");

    assert_eq!(
        token_amount(&f.svm, &accounts.source),
        INITIAL_BALANCE - TRANSFER_AMOUNT
    );
    assert_eq!(token_amount(&f.svm, &accounts.destination), TRANSFER_AMOUNT);
}

#[test]
fn o5_transfer_checked_rejects_wrong_decimals_without_moving_tokens() {
    let mut f = ClassicTokenFixture::new();
    let accounts = &f.accounts;
    let wrong_decimals = transfer_checked_ix(
        &accounts.source,
        &accounts.mint,
        &accounts.destination,
        &f.payer.pubkey(),
        TRANSFER_AMOUNT,
        DECIMALS + 1,
    );
    let wrong_signature = build_legacy_transaction(
        &f.svm,
        &f.payer,
        &[],
        std::slice::from_ref(&wrong_decimals),
        200_000,
        0,
    )
    .expect("wrong-decimals packet fits")
    .transaction()
    .signatures[0];
    let failure = send(&mut f.svm, &f.payer, wrong_decimals)
        .expect_err("a six-decimal mint must reject seven decimals");
    assert!(
        matches!(
            failure.err,
            TransactionError::InstructionError(2, InstructionError::Custom(18))
        ),
        "SPL Token MintDecimalsMismatch must be exact after two ComputeBudget ixs: {failure:?}"
    );
    assert_eq!(failure.meta.signature, wrong_signature);
    assert_eq!(token_amount(&f.svm, &accounts.source), INITIAL_BALANCE);
    assert_eq!(token_amount(&f.svm, &accounts.destination), 0);

    let correct_decimals = transfer_checked_ix(
        &accounts.source,
        &accounts.mint,
        &accounts.destination,
        &f.payer.pubkey(),
        TRANSFER_AMOUNT,
        DECIMALS,
    );
    send(&mut f.svm, &f.payer, correct_decimals)
        .expect("the same transfer succeeds with the mint's decimals");
    assert_eq!(
        token_amount(&f.svm, &accounts.source),
        INITIAL_BALANCE - TRANSFER_AMOUNT
    );
    assert_eq!(token_amount(&f.svm, &accounts.destination), TRANSFER_AMOUNT);
}
