#![cfg(feature = "host-tx")]

use anchor_lang::solana_program::{instruction::AccountMeta, pubkey::Pubkey};
use anchor_lang::{AnchorDeserialize, Discriminator};
use market_client::{
    accounts, bonus::BuyRecord, bonus_batch, enable_late_bonus, feed_claim_cursor, instruction,
    settle_bonus, settle_bonus_valve, transaction::build_legacy_transaction, BONUS_BATCH_RECORDS,
    BONUS_CLAIM_RECORDS, ID,
};
use solana_hash::Hash;
use solana_keypair::Keypair;
use solana_signer::Signer;

fn key(byte: u8) -> Pubkey {
    Pubkey::new_from_array([byte; 32])
}

/// Records with every field at its widest, so a packet is at its largest.
fn records(count: usize) -> Vec<BuyRecord> {
    (0..count)
        .map(|index| BuyRecord {
            outcome: 7,
            since: u32::MAX - u32::try_from(index).unwrap(),
            shares: u128::MAX,
            gross: u64::MAX,
        })
        .collect()
}

fn batch_keys(cranker: Pubkey) -> accounts::BonusBatch {
    accounts::BonusBatch {
        market: key(1),
        pass: key(2),
        cranker,
        system_program: key(3),
        event_authority: key(4),
        program: ID,
    }
}

fn settle_keys(authority: Pubkey, claim_cursor: Option<Pubkey>) -> accounts::SettleBonus {
    accounts::SettleBonus {
        config: key(1),
        market: key(2),
        position: key(3),
        authority,
        vault: key(5),
        destination: key(6),
        usdc_mint: key(7),
        token_program: key(8),
        claim_cursor,
        event_authority: key(10),
        program: ID,
    }
}

#[test]
fn enable_needs_only_the_creator_signature() {
    let ix = enable_late_bonus(accounts::EnableLateBonus {
        config: key(1),
        market: key(2),
        creator: key(3),
        event_authority: key(4),
        program: ID,
    });
    assert_eq!(ix.program_id, ID);
    assert_eq!(ix.data, instruction::EnableLateBonus::DISCRIMINATOR);
    assert_eq!(ix.accounts[1], AccountMeta::new(key(2), false));
    assert_eq!(ix.accounts[2], AccountMeta::new_readonly(key(3), true));
}

#[test]
fn batch_carries_level_count_and_records_in_order() {
    let sent = records(3);
    let ix = bonus_batch(batch_keys(key(9)), 77, 54, sent.clone());
    let mut payload = ix
        .data
        .strip_prefix(instruction::BonusBatch::DISCRIMINATOR)
        .unwrap();
    let decoded = instruction::BonusBatch::deserialize(&mut payload).unwrap();
    assert!(payload.is_empty());
    assert_eq!(
        (decoded.lam, decoded.expected_count, decoded.records),
        (77, 54, sent)
    );
    // Only the cranker signs; it pays the pass rent.
    assert_eq!(ix.accounts[2], AccountMeta::new(key(9), true));
    assert_eq!(ix.accounts.iter().filter(|meta| meta.is_signer).count(), 1);
}

#[test]
fn settle_without_a_cursor_passes_the_program_id_placeholder() {
    let ix = settle_bonus(settle_keys(key(4), None), records(1));
    assert_eq!(ix.accounts[8], AccountMeta::new_readonly(ID, false));
    let with = settle_bonus(settle_keys(key(4), Some(key(9))), records(1));
    assert_eq!(with.accounts[8], AccountMeta::new(key(9), false));
    assert_eq!(with.accounts[3], AccountMeta::new(key(4), true));
}

#[test]
fn valve_uses_the_status_quo_settle_accounts() {
    let ix = settle_bonus_valve(accounts::SettlePosition {
        config: key(1),
        market: key(2),
        position: key(3),
        authority: key(4),
        vault: key(5),
        destination: key(6),
        usdc_mint: key(7),
        token_program: key(8),
        event_authority: key(9),
        program: ID,
    });
    assert_eq!(ix.data, instruction::SettleBonusValve::DISCRIMINATOR);
    assert_eq!(ix.accounts[3], AccountMeta::new_readonly(key(4), true));
}

fn packet(payer: &Keypair, ix: anchor_lang::solana_program::instruction::Instruction) -> bool {
    build_legacy_transaction(
        Hash::new_from_array([3; 32]),
        payer,
        &[],
        &[ix],
        1_400_000,
        1,
    )
    .is_ok()
}

// The batch sizes the keeper and the SDK use fit one legacy packet with the
// compute-budget instructions at the widest records. Measured maximum on this
// layout: 28 records per batch or feed, 24 per settle with a cursor; the limits
// keep one and three records of headroom.
#[test]
fn batch_and_claim_record_limits_fit_one_packet() {
    let payer = Keypair::new();
    let signer = payer.pubkey();
    assert!(packet(
        &payer,
        bonus_batch(
            batch_keys(signer),
            u128::MAX,
            u64::MAX,
            records(BONUS_BATCH_RECORDS)
        )
    ));
    assert!(packet(
        &payer,
        settle_bonus(
            settle_keys(signer, Some(key(9))),
            records(BONUS_CLAIM_RECORDS)
        )
    ));
    let feed = feed_claim_cursor(
        accounts::FeedClaimCursor {
            market: key(1),
            position: key(2),
            authority: signer,
            claim_cursor: key(4),
            system_program: key(5),
            event_authority: key(6),
            program: ID,
        },
        u32::MAX,
        records(BONUS_CLAIM_RECORDS),
    );
    assert!(packet(&payer, feed));
    // inventory: negative
    assert!(!packet(
        &payer,
        bonus_batch(batch_keys(signer), u128::MAX, u64::MAX, records(29))
    ));
}
