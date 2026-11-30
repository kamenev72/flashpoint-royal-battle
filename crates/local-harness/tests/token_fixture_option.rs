use litesvm::LiteSVM;
use local_harness::token_fixture::{create_classic_token_accounts, token_amount, TOKEN};
use solana_keypair::Keypair;
use solana_signer::Signer;

#[test]
fn shared_fixture_mint_without_freeze_authority() {
    let mut svm = LiteSVM::new();
    let payer = Keypair::new();
    svm.airdrop(&payer.pubkey(), 10_000_000_000).unwrap();
    let accounts = create_classic_token_accounts(
        &mut svm,
        &payer,
        &payer,
        &payer,
        None,
        &payer.pubkey(),
        123_456,
    );
    let mint = svm.get_account(&accounts.mint).expect("mint created");
    assert_eq!(mint.owner, TOKEN);
    assert_eq!(mint.data.len(), 82);
    assert_eq!(&mint.data[46..50], &0_u32.to_le_bytes());
    assert_eq!(token_amount(&svm, &accounts.source), 123_456);
    assert_eq!(token_amount(&svm, &accounts.destination), 0);
}
