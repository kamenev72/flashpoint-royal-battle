use anchor_lang::ToAccountMetas;
use market_client::accounts;
use solana_pubkey::Pubkey;

// inventory: positive
#[test]
fn buy_touches_no_global_writable() {
    let config = Pubkey::new_unique();
    let market = Pubkey::new_unique();
    let position = Pubkey::new_unique();
    let buyer = Pubkey::new_unique();
    let buyer_token = Pubkey::new_unique();
    let vault = Pubkey::new_unique();
    let usdc_mint = Pubkey::new_unique();
    let token_program = Pubkey::new_unique();
    let referral_accrual = Pubkey::new_unique();
    let event_authority = Pubkey::new_unique();

    let metas = accounts::Buy {
        config,
        market,
        position,
        buyer,
        buyer_token,
        vault,
        usdc_mint,
        token_program,
        referral_accrual: Some(referral_accrual),
        event_authority,
        program: market_client::ID,
    }
    .to_account_metas(None);

    let writable = metas
        .iter()
        .filter(|meta| meta.is_writable)
        .map(|meta| meta.pubkey)
        .collect::<Vec<_>>();
    assert_eq!(
        writable,
        vec![market, position, buyer_token, vault, referral_accrual]
    );
    for key in [config, usdc_mint, token_program, event_authority] {
        assert!(
            !metas
                .iter()
                .find(|meta| meta.pubkey == key)
                .expect("account included")
                .is_writable,
            "shared account {key} is writable"
        );
    }
    let buyer_meta = metas
        .iter()
        .find(|meta| meta.pubkey == buyer)
        .expect("buyer meta");
    assert!(buyer_meta.is_signer);
    assert!(!buyer_meta.is_writable);
}
