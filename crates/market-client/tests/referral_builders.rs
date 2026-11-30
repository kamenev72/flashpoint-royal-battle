use anchor_lang::solana_program::{instruction::AccountMeta, pubkey::Pubkey};
use market_client::{accounts, claim_referral, open_referrer_ledger, sweep_referral, ID};

fn key(byte: u8) -> Pubkey {
    Pubkey::new_from_array([byte; 32])
}

#[test]
fn open_referrer_ledger_uses_typed_accounts_and_needs_only_payer_signature() {
    let ix = open_referrer_ledger(accounts::OpenReferrerLedger {
        payer: key(1),
        referrer: key(2),
        referrer_ledger: key(3),
        system_program: key(4),
    });

    assert_eq!(ix.program_id, ID);
    assert_eq!(ix.data, [0x99, 0x2d, 0x6f, 0xa5, 0xf2, 0x14, 0x63, 0xa2]);
    assert_eq!(
        ix.accounts,
        vec![
            AccountMeta::new(key(1), true),
            AccountMeta::new_readonly(key(2), false),
            AccountMeta::new(key(3), false),
            AccountMeta::new_readonly(key(4), false),
        ]
    );
}

#[test]
fn sweep_referral_uses_market_and_ledger_without_a_referrer_signature() {
    let ix = sweep_referral(accounts::SweepReferral {
        config: key(1),
        market: key(2),
        referrer: key(3),
        referral_accrual: key(4),
        referrer_ledger: key(5),
        vault: key(6),
        referral_vault: key(7),
        usdc_mint: key(8),
        token_program: key(9),
        event_authority: key(10),
        program: ID,
    });

    assert_eq!(ix.program_id, ID);
    assert_eq!(ix.data, [0xa2, 0xb7, 0x76, 0x10, 0xba, 0xef, 0x78, 0x4e]);
    assert_eq!(ix.accounts[0], AccountMeta::new_readonly(key(1), false));
    assert_eq!(ix.accounts[1], AccountMeta::new(key(2), false));
    assert_eq!(ix.accounts[2], AccountMeta::new_readonly(key(3), false));
    assert_eq!(ix.accounts[3], AccountMeta::new(key(4), false));
    assert_eq!(ix.accounts[4], AccountMeta::new(key(5), false));
    assert_eq!(ix.accounts[5], AccountMeta::new(key(6), false));
    assert_eq!(ix.accounts[6], AccountMeta::new(key(7), false));
    assert!(ix.accounts.iter().all(|meta| !meta.is_signer));
}

#[test]
fn claim_referral_binds_recipient_and_exact_amount_to_referrer_signature() {
    const AMOUNT: u64 = 10_000_001;
    let account_keys = |recipient| accounts::ClaimReferral {
        config: key(1),
        referrer_ledger: key(2),
        referrer: key(3),
        referral_vault: key(4),
        recipient,
        usdc_mint: key(6),
        token_program: key(7),
        event_authority: key(8),
        program: ID,
    };
    let ix = claim_referral(account_keys(key(5)), AMOUNT);
    let other_amount = claim_referral(account_keys(key(5)), AMOUNT + 1);
    let other_recipient = claim_referral(account_keys(key(9)), AMOUNT);

    assert_eq!(ix.program_id, ID);
    assert_eq!(
        &ix.data[..8],
        &[0xdb, 0xf7, 0x12, 0x94, 0x3f, 0xf7, 0x70, 0xc6]
    );
    assert_eq!(&ix.data[8..], &AMOUNT.to_le_bytes());
    assert_eq!(&other_amount.data[8..], &(AMOUNT + 1).to_le_bytes());
    assert_eq!(ix.accounts, other_amount.accounts);
    assert_eq!(ix.data, other_recipient.data);
    assert_ne!(ix.accounts[4], other_recipient.accounts[4]);
    assert_eq!(ix.accounts[0], AccountMeta::new_readonly(key(1), false));
    assert_eq!(ix.accounts[1], AccountMeta::new(key(2), false));
    assert_eq!(ix.accounts[2], AccountMeta::new_readonly(key(3), true));
    assert_eq!(ix.accounts[3], AccountMeta::new(key(4), false));
    assert_eq!(ix.accounts[4], AccountMeta::new(key(5), false));
    assert_eq!(ix.accounts[5], AccountMeta::new_readonly(key(6), false));
    assert_eq!(ix.accounts[6], AccountMeta::new_readonly(key(7), false));
    assert_eq!(ix.accounts[8], AccountMeta::new_readonly(ID, false));
}
