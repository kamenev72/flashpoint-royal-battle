//! CP7: a later Buy with a different referrer cannot reassign earlier income.
//! The same LiteSVM market executes both buys, resolution and both sweeps.

use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    state::{self, ActiveSlot, Config, Market, Position, ReferralAccrual, ReferrerLedger},
    ID,
};
use litesvm::{types::FailedTransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction,
    program_fixture::load_market,
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, TOKEN},
};
use solana_account::Account;
use solana_instruction::Instruction;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const FIRST_GROSS: u64 = 400_000;
const SECOND_GROSS: u64 = 600_000;
const FIRST_PART: u64 = FIRST_GROSS / 200;
const SECOND_PART: u64 = SECOND_GROSS / 200;

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn put<T: AccountSerialize>(svm: &mut LiteSVM, key: Pubkey, value: &T) {
    let mut data = Vec::new();
    value
        .try_serialize(&mut data)
        .expect("Anchor serialization");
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
    .expect("seed a valid local account");
}

fn read<T: AccountDeserialize>(svm: &LiteSVM, key: Pubkey) -> T {
    let account = svm.get_account(&key).expect("program account exists");
    T::try_deserialize(&mut account.data.as_slice()).expect("Anchor account data")
}

fn accrual_address(market: Pubkey, referrer: Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[
            state::seeds::REFERRAL_ACCRUAL,
            market.as_ref(),
            referrer.as_ref(),
        ],
        &ID,
    )
    .0
}

fn ledger_address(referrer: Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[state::seeds::REFERRER_LEDGER, referrer.as_ref()], &ID).0
}

#[allow(clippy::result_large_err)]
fn submit(
    svm: &mut LiteSVM,
    nonce: &mut u64,
    payer: &Keypair,
    signers: &[&Keypair],
    ix: Instruction,
) -> Result<(), FailedTransactionMetadata> {
    *nonce += 1;
    let transaction = build_legacy_transaction(svm, payer, signers, &[ix], 1_400_000, *nonce)
        .expect("local signed packet fits");
    send_legacy_transaction(svm, transaction).map(|_| ())
}

// inventory: positive
#[test]
fn referrer_changes_preserve_past() {
    let (mut svm, _) = load_market();
    let payer = Keypair::new();
    let buyer = Keypair::new();
    let pauser = Keypair::new();
    let resolver = Keypair::new();
    for signer in [&payer, &buyer, &pauser, &resolver] {
        svm.airdrop(&signer.pubkey(), 10_000_000_000)
            .expect("fund local signer");
    }
    let mut nonce = 0;
    let referrers = [Pubkey::new_unique(), Pubkey::new_unique()];
    assert_ne!(referrers[0], referrers[1]);

    let (config, config_bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID);
    let (referral_vault, referral_vault_bump) =
        Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID);
    let market_id = [0x59; 32];
    let (market, market_bump) =
        Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID);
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
    let source_id = 1_u8;
    let fixture_id = 77_u64;
    let template_id = 2_u16;
    let question_key = [0x35; 32];
    let (active_slot, slot_bump) = Pubkey::find_program_address(
        &[
            state::seeds::ACTIVE_SLOT,
            &[source_id],
            &fixture_id.to_le_bytes(),
            &template_id.to_le_bytes(),
            &question_key,
        ],
        &ID,
    );

    let tokens = create_classic_token_accounts(
        &mut svm,
        &payer,
        &payer,
        &buyer,
        Some(&payer.pubkey()),
        &config,
        2_000_000,
    );
    let referral_token = svm.get_account(&tokens.destination).unwrap();
    svm.set_account(referral_vault, referral_token.clone())
        .expect("seed canonical SPL referral vault");
    let mut market_token = referral_token;
    market_token.data[32..64].copy_from_slice(market.as_ref());
    svm.set_account(vault, market_token)
        .expect("seed canonical SPL market vault");
    put(
        &mut svm,
        config,
        &Config {
            version: state::ACCOUNT_VERSION,
            bump: config_bump,
            usdc_mint: tokens.mint,
            pauser_authority: pauser.pubkey(),
            resolver_authority: resolver.pubkey(),
            referral_vault,
            referral_vault_bump,
            ..Config::default()
        },
    );
    let mut seeded_market = Market {
        version: state::ACCOUNT_VERSION,
        bump: market_bump,
        vault_bump,
        market_id,
        status: state::status::OPEN,
        k: 2,
        alpha_q64: state::ALPHA_Q64,
        event_seq: 1,
        source_id,
        fixture_id,
        template_id,
        question_key,
        ..Market::default()
    };
    seeded_market.outcomes[0].p = state::P0_Q64;
    seeded_market.outcomes[1].p = state::P0_Q64;
    put(&mut svm, market, &seeded_market);
    put(
        &mut svm,
        active_slot,
        &ActiveSlot {
            version: state::ACCOUNT_VERSION,
            bump: slot_bump,
            market,
            rent_refund_to: payer.pubkey(),
            ..ActiveSlot::default()
        },
    );
    put(
        &mut svm,
        position,
        &Position {
            version: state::ACCOUNT_VERSION,
            bump: position_bump,
            market,
            authority: buyer.pubkey(),
            rent_refund_to: buyer.pubkey(),
            ..Position::default()
        },
    );

    let accruals = [
        accrual_address(market, referrers[0]),
        accrual_address(market, referrers[1]),
    ];
    let ledgers = [ledger_address(referrers[0]), ledger_address(referrers[1])];
    for i in 0..2 {
        let open_accrual = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: payer.pubkey(),
                market,
                referrer: referrers[i],
                referral_accrual: accruals[i],
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        };
        submit(&mut svm, &mut nonce, &payer, &[], open_accrual).expect("real accrual open");
        let open_ledger = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferrerLedger {
                payer: payer.pubkey(),
                referrer: referrers[i],
                referrer_ledger: ledgers[i],
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferrerLedger {}.data(),
        };
        submit(&mut svm, &mut nonce, &payer, &[], open_ledger).expect("real referrer ledger open");
    }
    assert_eq!(read::<ReferralAccrual>(&svm, accruals[0]).amount, 0);
    assert_eq!(read::<ReferralAccrual>(&svm, accruals[1]).amount, 0);

    for (i, gross) in [(0_usize, FIRST_GROSS), (1, SECOND_GROSS)] {
        let buy = Instruction {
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
                referral_accrual: Some(accruals[i]),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome: 0,
                gross,
                min_shares: 1,
                expected_epoch: 0,
                client_intent_id: [u8::try_from(i + 1).unwrap(); 16],
                referrer: Some(referrers[i]),
            }
            .data(),
        };
        submit(&mut svm, &mut nonce, &payer, &[&buyer], buy).expect("real referred Buy");
        let first = read::<ReferralAccrual>(&svm, accruals[0]);
        let second = read::<ReferralAccrual>(&svm, accruals[1]);
        assert_eq!(first.referrer, referrers[0]);
        assert_eq!(second.referrer, referrers[1]);
        assert_eq!(first.amount, FIRST_PART, "first Buy's entitlement persists");
        assert_eq!(second.amount, if i == 0 { 0 } else { SECOND_PART });
        assert!(!first.swept && !second.swept);
    }
    let before_resolution = read::<Market>(&svm, market);
    assert_eq!(before_resolution.referral_accrued, FIRST_PART + SECOND_PART);
    assert_eq!(
        read::<Position>(&svm, position).cashback_accrued,
        FIRST_PART + SECOND_PART
    );
    assert_eq!(token_amount(&svm, &vault), FIRST_GROSS + SECOND_GROSS);

    let pause = Instruction {
        program_id: ID,
        accounts: accounts::Pause {
            config,
            market,
            pauser: pauser.pubkey(),
            event_authority: event_authority(),
            program: ID,
        }
        .to_account_metas(None),
        data: instruction::Pause {}.data(),
    };
    submit(&mut svm, &mut nonce, &payer, &[&pauser], pause).expect("real Pause");
    let paused = read::<Market>(&svm, market);
    assert_eq!(paused.status, state::status::PAUSED);
    let resolve = Instruction {
        program_id: ID,
        accounts: accounts::Resolve {
            config,
            market,
            active_slot,
            rent_refund_to: payer.pubkey(),
            resolver: resolver.pubkey(),
            event_authority: event_authority(),
            program: ID,
        }
        .to_account_metas(None),
        data: instruction::Resolve {
            expected_lifecycle_seq: paused.lifecycle_seq,
            outcome: 0,
            resolution_ref: [0x61; 32],
        }
        .data(),
    };
    submit(&mut svm, &mut nonce, &payer, &[&resolver], resolve).expect("real Resolve");
    assert_eq!(read::<Market>(&svm, market).status, state::status::RESOLVED);

    for i in 0..2 {
        let sweep = Instruction {
            program_id: ID,
            accounts: accounts::SweepReferral {
                config,
                market,
                referrer: referrers[i],
                referral_accrual: accruals[i],
                referrer_ledger: ledgers[i],
                vault,
                referral_vault,
                usdc_mint: tokens.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SweepReferral {}.data(),
        };
        submit(&mut svm, &mut nonce, &payer, &[], sweep)
            .expect("permissionless real referral sweep");
        assert!(read::<ReferralAccrual>(&svm, accruals[i]).swept);
        let first = read::<ReferrerLedger>(&svm, ledgers[0]);
        let second = read::<ReferrerLedger>(&svm, ledgers[1]);
        assert_eq!(first.referrer, referrers[0]);
        assert_eq!(second.referrer, referrers[1]);
        assert_eq!(first.balance, FIRST_PART);
        assert_eq!(second.balance, if i == 0 { 0 } else { SECOND_PART });
        assert_eq!(
            token_amount(&svm, &referral_vault),
            if i == 0 {
                FIRST_PART
            } else {
                FIRST_PART + SECOND_PART
            }
        );
    }
    let terminal = read::<Market>(&svm, market);
    assert_eq!(terminal.referral_swept, FIRST_PART + SECOND_PART);
    assert_eq!(terminal.referral_accrued, FIRST_PART + SECOND_PART);
    assert_eq!(
        token_amount(&svm, &vault),
        FIRST_GROSS + SECOND_GROSS - FIRST_PART - SECOND_PART
    );
    assert_eq!(
        token_amount(&svm, &referral_vault),
        read::<ReferrerLedger>(&svm, ledgers[0]).balance
            + read::<ReferrerLedger>(&svm, ledgers[1]).balance
    );
}
