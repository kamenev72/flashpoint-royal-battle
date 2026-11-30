//! CP7 master path: a referrer's signature binds the chosen recipient and one debit.

use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, Market, ReferrerLedger},
    ID,
};
use litesvm::{types::FailedTransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction,
    program_fixture::{load_market, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, TOKEN},
    RoleKeys,
};
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const GROSS: u64 = 2_000_000_000;
const CLAIM: u64 = 10_000_000;
const CLAIM_EXCEEDS_BALANCE: u32 = 6901;

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

#[allow(clippy::result_large_err)]
fn submit(
    svm: &mut LiteSVM,
    payer: &Keypair,
    signer: &Keypair,
    ix: Instruction,
    nonce: &mut u64,
) -> Result<(), FailedTransactionMetadata> {
    *nonce += 1;
    let checked = build_legacy_transaction(svm, payer, &[signer], &[ix], 1_400_000, *nonce)
        .expect("signed local packet fits");
    send_legacy_transaction(svm, checked).map(|_| ())
}

fn ledger(svm: &LiteSVM, address: Pubkey) -> ReferrerLedger {
    let account = svm.get_account(&address).expect("referrer ledger exists");
    ReferrerLedger::try_deserialize(&mut account.data.as_slice()).expect("ledger deserializes")
}

#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    balance: u64,
    claimed_total: u64,
    ledger_seq: u64,
    referral_vault: u64,
    selected_recipient: u64,
    other_recipient: u64,
}

fn snapshot(
    svm: &LiteSVM,
    ledger_address: Pubkey,
    referral_vault: Pubkey,
    selected_recipient: Pubkey,
    other_recipient: Pubkey,
) -> Snapshot {
    let ledger = ledger(svm, ledger_address);
    Snapshot {
        balance: ledger.balance,
        claimed_total: ledger.claimed_total,
        ledger_seq: ledger.seq,
        referral_vault: token_amount(svm, &referral_vault),
        selected_recipient: token_amount(svm, &selected_recipient),
        other_recipient: token_amount(svm, &other_recipient),
    }
}

// inventory: positive
#[test]
fn referrer_signed_recipient_and_claim_once() {
    let (mut svm, _) = load_market();
    assert!(
        svm.get_sigverify(),
        "LiteSVM must verify the recipient signature binding"
    );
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
            .expect("fund synthetic local signer");
    }
    let tokens = create_classic_token_accounts(
        &mut svm,
        &roles.payer,
        &roles.payer,
        &buyer,
        Some(&roles.payer.pubkey()),
        &roles.admin.pubkey(),
        GROSS,
    );
    let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
    let config = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID).0;
    let referral_vault = Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID).0;
    let ledger_address = Pubkey::find_program_address(
        &[
            state::seeds::REFERRER_LEDGER,
            roles.random.pubkey().as_ref(),
        ],
        &ID,
    )
    .0;
    let event_authority = event_authority();
    let mut nonce = 0;

    submit(
        &mut svm,
        &roles.payer,
        &roles.admin,
        Instruction {
            program_id: ID,
            accounts: accounts::InitConfig {
                config,
                referral_vault,
                payer: roles.payer.pubkey(),
                upgrade_authority: roles.admin.pubkey(),
                program_data,
                usdc_mint: tokens.mint,
                treasury_destination: tokens.destination,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::InitConfig {
                authorities: InitAuthorities {
                    admin: roles.admin.pubkey(),
                    creator_authority: roles.creator.pubkey(),
                    resolver_authority: roles.resolver.pubkey(),
                    pauser_authority: roles.pauser.pubkey(),
                },
            }
            .data(),
        },
        &mut nonce,
    )
    .expect("initialize Config and referral vault");

    let args = CreateMarketArgs {
        source_id: 1,
        fixture_id: 72,
        template_id: 2,
        template_version: 1,
        question_key: [72; 32],
        birth_ref: [92; 32],
        terms_hash: [112; 32],
        k: 2,
        admission_deadline_slot: 0,
    };
    let market_id = market_client::market_id(
        args.source_id,
        args.fixture_id,
        args.template_id,
        args.template_version,
        &args.question_key,
        &args.birth_ref,
    );
    let market = Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID).0;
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
            buyer.pubkey().as_ref(),
        ],
        &ID,
    )
    .0;
    let accrual = Pubkey::find_program_address(
        &[
            state::seeds::REFERRAL_ACCRUAL,
            market.as_ref(),
            roles.random.pubkey().as_ref(),
        ],
        &ID,
    )
    .0;

    submit(
        &mut svm,
        &roles.payer,
        &roles.creator,
        Instruction {
            program_id: ID,
            accounts: accounts::CreateMarket {
                config,
                creator: roles.creator.pubkey(),
                payer: roles.payer.pubkey(),
                usdc_mint: tokens.mint,
                market,
                active_slot,
                vault,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket { args }.data(),
        },
        &mut nonce,
    )
    .expect("create market");
    for ix in [
        Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: roles.payer.pubkey(),
                market,
                authority: buyer.pubkey(),
                position,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        },
        Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: roles.payer.pubkey(),
                market,
                referrer: roles.random.pubkey(),
                referral_accrual: accrual,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        },
        Instruction {
            program_id: ID,
            accounts: accounts::OpenReferrerLedger {
                payer: roles.payer.pubkey(),
                referrer: roles.random.pubkey(),
                referrer_ledger: ledger_address,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferrerLedger {}.data(),
        },
    ] {
        submit(&mut svm, &roles.payer, &roles.payer, ix, &mut nonce)
            .expect("open separate idempotent accounts");
    }
    submit(
        &mut svm,
        &roles.payer,
        &buyer,
        Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config,
                market,
                position,
                buyer: buyer.pubkey(),
                buyer_token: tokens.source,
                vault,
                usdc_mint: tokens.mint,
                token_program: TOKEN,
                referral_accrual: Some(accrual),
                event_authority,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome: 0,
                gross: GROSS,
                min_shares: 1,
                expected_epoch: 0,
                client_intent_id: [72; 16],
                referrer: Some(roles.random.pubkey()),
            }
            .data(),
        },
        &mut nonce,
    )
    .expect("buy funds referral accrual");
    submit(
        &mut svm,
        &roles.payer,
        &roles.pauser,
        Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config,
                market,
                pauser: roles.pauser.pubkey(),
                event_authority,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        },
        &mut nonce,
    )
    .expect("pause before resolve");
    submit(
        &mut svm,
        &roles.payer,
        &roles.resolver,
        Instruction {
            program_id: ID,
            accounts: accounts::Resolve {
                config,
                market,
                active_slot,
                rent_refund_to: roles.payer.pubkey(),
                resolver: roles.resolver.pubkey(),
                event_authority,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resolve {
                expected_lifecycle_seq: 1,
                outcome: 0,
                resolution_ref: [9; 32],
            }
            .data(),
        },
        &mut nonce,
    )
    .expect("resolve real buy");
    submit(
        &mut svm,
        &roles.payer,
        &roles.payer,
        Instruction {
            program_id: ID,
            accounts: accounts::SweepReferral {
                config,
                market,
                referral_accrual: accrual,
                referrer: roles.random.pubkey(),
                referrer_ledger: ledger_address,
                vault,
                referral_vault,
                usdc_mint: tokens.mint,
                token_program: TOKEN,
                event_authority,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SweepReferral {}.data(),
        },
        &mut nonce,
    )
    .expect("sweep only resolved accrual");
    let market_account = svm.get_account(&market).expect("market account");
    let market_state =
        Market::try_deserialize(&mut market_account.data.as_slice()).expect("market deserializes");
    assert_eq!(market_state.status, state::status::RESOLVED);
    assert_eq!(market_state.referral_swept, CLAIM);

    // The referrer deliberately chooses the buyer-owned USDC account. The
    // administrator-owned destination remains untouched by this claim.
    let claim_ix = Instruction {
        program_id: ID,
        accounts: accounts::ClaimReferral {
            config,
            referrer_ledger: ledger_address,
            referrer: roles.random.pubkey(),
            referral_vault,
            recipient: tokens.source,
            usdc_mint: tokens.mint,
            token_program: TOKEN,
            event_authority,
            program: ID,
        }
        .to_account_metas(None),
        data: instruction::ClaimReferral { amount: CLAIM }.data(),
    };
    let first = build_legacy_transaction(
        &svm,
        &roles.payer,
        &[&roles.random],
        std::slice::from_ref(&claim_ix),
        1_400_000,
        77,
    )
    .expect("owner signs exact amount and recipient");
    let replay = build_legacy_transaction(
        &svm,
        &roles.payer,
        &[&roles.random],
        std::slice::from_ref(&claim_ix),
        1_400_000,
        77,
    )
    .expect("same signed packet for replay control");
    assert_eq!(first.packet_bytes(), replay.packet_bytes());
    let before = snapshot(
        &svm,
        ledger_address,
        referral_vault,
        tokens.source,
        tokens.destination,
    );
    assert_eq!(before.balance, CLAIM);
    assert_eq!(before.referral_vault, CLAIM);

    let mut tampered = first.transaction().clone();
    let recipient_index = tampered
        .message
        .account_keys
        .iter()
        .position(|key| *key == tokens.source)
        .expect("signed message includes selected recipient");
    tampered.message.account_keys[recipient_index] = tokens.destination;
    assert_eq!(tampered.verify(), Err(TransactionError::SignatureFailure));
    let rejected = svm.send_transaction(tampered).unwrap_err();
    assert_eq!(rejected.err, TransactionError::SignatureFailure);
    assert_eq!(
        snapshot(
            &svm,
            ledger_address,
            referral_vault,
            tokens.source,
            tokens.destination
        ),
        before,
        "a post-signature recipient swap cannot debit the ledger"
    );

    send_legacy_transaction(&mut svm, first).expect("owner-signed claim succeeds");
    let after = snapshot(
        &svm,
        ledger_address,
        referral_vault,
        tokens.source,
        tokens.destination,
    );
    assert_eq!(after.balance, 0);
    assert_eq!(after.claimed_total, before.claimed_total + CLAIM);
    assert_eq!(after.ledger_seq, before.ledger_seq + 1);
    assert_eq!(after.referral_vault, before.referral_vault - CLAIM);
    assert_eq!(after.selected_recipient, before.selected_recipient + CLAIM);
    assert_eq!(after.other_recipient, before.other_recipient);

    let duplicate = send_legacy_transaction(&mut svm, replay).unwrap_err();
    assert_eq!(duplicate.err, TransactionError::AlreadyProcessed);
    assert_eq!(
        snapshot(
            &svm,
            ledger_address,
            referral_vault,
            tokens.source,
            tokens.destination
        ),
        after,
        "same signed bytes debit once"
    );
    let fresh_replay = build_legacy_transaction(
        &svm,
        &roles.payer,
        &[&roles.random],
        &[claim_ix],
        1_400_000,
        78,
    )
    .expect("distinct signed packet tests program balance rather than signature cache");
    let exhausted = send_legacy_transaction(&mut svm, fresh_replay).unwrap_err();
    assert_eq!(
        exhausted.err,
        TransactionError::InstructionError(2, InstructionError::Custom(CLAIM_EXCEEDS_BALANCE))
    );
    assert_eq!(
        snapshot(
            &svm,
            ledger_address,
            referral_vault,
            tokens.source,
            tokens.destination
        ),
        after,
        "fresh replay cannot spend an exhausted ledger"
    );
}
