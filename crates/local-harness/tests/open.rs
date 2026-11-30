use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, Space, ToAccountMetas};
use flashpoint_market::{accounts, instruction, state, ID};
use litesvm::{types::FailedTransactionMetadata, LiteSVM};
use local_harness::program_fixture::load_market;
use solana_account::Account;
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_message::Message;
use solana_pubkey::Pubkey;
use solana_signer::Signer;
use solana_transaction::Transaction;
use solana_transaction_error::TransactionError;

fn seeded_market(svm: &mut LiteSVM) -> Pubkey {
    let market_id = [17_u8; 32];
    let (address, bump) = Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID);
    let market = state::Market {
        version: state::ACCOUNT_VERSION,
        bump,
        market_id,
        k: 2,
        ..state::Market::default()
    };
    let mut data = Vec::new();
    market.try_serialize(&mut data).unwrap();
    svm.set_account(
        address,
        Account {
            lamports: svm.minimum_balance_for_rent_exemption(data.len()),
            data,
            owner: ID,
            executable: false,
            rent_epoch: 0,
        },
    )
    .unwrap();
    address
}

fn setup() -> (LiteSVM, Keypair, Pubkey, Pubkey, Pubkey) {
    let (mut svm, _) = load_market();
    let payer = Keypair::new();
    svm.airdrop(&payer.pubkey(), 10_000_000_000).unwrap();
    let market = seeded_market(&mut svm);
    let authority = Pubkey::new_unique();
    let referrer = Pubkey::new_unique();
    (svm, payer, market, authority, referrer)
}

fn position_address(market: Pubkey, authority: Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[state::seeds::POSITION, market.as_ref(), authority.as_ref()],
        &ID,
    )
    .0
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

fn position_ix(payer: Pubkey, market: Pubkey, authority: Pubkey) -> Instruction {
    Instruction {
        program_id: ID,
        accounts: accounts::OpenPosition {
            payer,
            market,
            authority,
            position: position_address(market, authority),
            system_program: Pubkey::default(),
        }
        .to_account_metas(None),
        data: instruction::OpenPosition {}.data(),
    }
}

fn accrual_ix(payer: Pubkey, market: Pubkey, referrer: Pubkey) -> Instruction {
    Instruction {
        program_id: ID,
        accounts: accounts::OpenReferralAccrual {
            payer,
            market,
            referrer,
            referral_accrual: accrual_address(market, referrer),
            system_program: Pubkey::default(),
        }
        .to_account_metas(None),
        data: instruction::OpenReferralAccrual {}.data(),
    }
}

#[allow(clippy::result_large_err)]
fn send(
    svm: &mut LiteSVM,
    payer: &Keypair,
    ix: Instruction,
) -> Result<(), FailedTransactionMetadata> {
    // Keep each signature distinct so LiteSVM executes repeated idempotent
    // opens and each malformed-account control instead of AlreadyProcessed.
    svm.expire_blockhash();
    let tx = Transaction::new(
        &[payer],
        Message::new(&[ix], Some(&payer.pubkey())),
        svm.latest_blockhash(),
    );
    svm.send_transaction(tx).map(|_| ())
}

fn prefund(svm: &mut LiteSVM, address: Pubkey, lamports: u64, owner: Pubkey, data: Vec<u8>) {
    svm.set_account(
        address,
        Account {
            lamports,
            data,
            owner,
            executable: false,
            rent_epoch: 0,
        },
    )
    .unwrap();
}

fn assert_custom(failure: FailedTransactionMetadata, code: u32) {
    assert!(
        matches!(
            failure.err,
            TransactionError::InstructionError(0, InstructionError::Custom(actual)) if actual == code
        ),
        "expected program error {code}, got {failure:?}"
    );
}

// inventory: positive
#[test]
fn open_position_prefunded_ok() {
    for prefunded in [1_u64, 1_000_000, 2_000_000, 1_002_000_000] {
        let (mut svm, payer, market, authority, _) = setup();
        let address = position_address(market, authority);
        let rent_min = svm.minimum_balance_for_rent_exemption(8 + state::Position::INIT_SPACE);
        let lamports = match prefunded {
            1_000_000 => rent_min - 1,
            2_000_000 => rent_min,
            1_002_000_000 => rent_min + 1_000_000_000,
            other => other,
        };
        prefund(&mut svm, address, lamports, Pubkey::default(), vec![]);
        send(
            &mut svm,
            &payer,
            position_ix(payer.pubkey(), market, authority),
        )
        .unwrap();
        let account = svm.get_account(&address).unwrap();
        assert_eq!(account.owner, ID);
        assert_eq!(account.data.len(), 8 + state::Position::INIT_SPACE);
        assert_eq!(account.lamports, lamports.max(rent_min));
        let position = state::Position::try_deserialize(&mut account.data.as_slice()).unwrap();
        assert_eq!(position.market, market);
        assert_eq!(position.authority, authority);
        assert_eq!(position.rent_refund_to, authority);
    }
}

// inventory: positive
#[test]
fn open_referral_accrual_prefunded_ok() {
    for prefunded in [1_u64, 1_000_000, 2_000_000, 1_002_000_000] {
        let (mut svm, payer, market, _, referrer) = setup();
        let address = accrual_address(market, referrer);
        let rent_min =
            svm.minimum_balance_for_rent_exemption(8 + state::ReferralAccrual::INIT_SPACE);
        let lamports = match prefunded {
            1_000_000 => rent_min - 1,
            2_000_000 => rent_min,
            1_002_000_000 => rent_min + 1_000_000_000,
            other => other,
        };
        prefund(&mut svm, address, lamports, Pubkey::default(), vec![]);
        send(
            &mut svm,
            &payer,
            accrual_ix(payer.pubkey(), market, referrer),
        )
        .unwrap();
        let account = svm.get_account(&address).unwrap();
        assert_eq!(account.owner, ID);
        assert_eq!(account.data.len(), 8 + state::ReferralAccrual::INIT_SPACE);
        assert_eq!(account.lamports, lamports.max(rent_min));
        let accrual =
            state::ReferralAccrual::try_deserialize(&mut account.data.as_slice()).unwrap();
        assert_eq!(accrual.market, market);
        assert_eq!(accrual.referrer, referrer);
        assert_eq!(accrual.rent_refund_to, payer.pubkey());
    }
}

// inventory: positive
#[test]
fn open_position_idempotent_no_reset() {
    let (mut svm, payer, market, authority, _) = setup();
    let address = position_address(market, authority);
    send(
        &mut svm,
        &payer,
        position_ix(payer.pubkey(), market, authority),
    )
    .unwrap();
    let mut account = svm.get_account(&address).unwrap();
    let mut position = state::Position::try_deserialize(&mut account.data.as_slice()).unwrap();
    position.shares[0] = 42;
    position.gross_paid = 19;
    position.settled = true;
    account.data.clear();
    position.try_serialize(&mut account.data).unwrap();
    svm.set_account(address, account.clone()).unwrap();
    send(
        &mut svm,
        &payer,
        position_ix(payer.pubkey(), market, authority),
    )
    .unwrap();
    assert_eq!(svm.get_account(&address).unwrap(), account);
}

// inventory: positive
#[test]
fn open_referral_accrual_idempotent_no_reset() {
    let (mut svm, payer, market, _, referrer) = setup();
    let address = accrual_address(market, referrer);
    send(
        &mut svm,
        &payer,
        accrual_ix(payer.pubkey(), market, referrer),
    )
    .unwrap();
    let mut account = svm.get_account(&address).unwrap();
    let mut accrual =
        state::ReferralAccrual::try_deserialize(&mut account.data.as_slice()).unwrap();
    accrual.amount = 23;
    accrual.swept = true;
    account.data.clear();
    accrual.try_serialize(&mut account.data).unwrap();
    svm.set_account(address, account.clone()).unwrap();
    send(
        &mut svm,
        &payer,
        accrual_ix(payer.pubkey(), market, referrer),
    )
    .unwrap();
    assert_eq!(svm.get_account(&address).unwrap(), account);
}

#[test]
fn open_rejects_non_system_owner() {
    let (mut svm, payer, market, authority, referrer) = setup();
    let position = position_address(market, authority);
    prefund(&mut svm, position, 1_000_000, Pubkey::new_unique(), vec![]);
    assert_custom(
        send(
            &mut svm,
            &payer,
            position_ix(payer.pubkey(), market, authority),
        )
        .unwrap_err(),
        6300, // InstructionError::Custom(6300): OpenError::InvalidOwner
    );
    prefund(&mut svm, position, 1_000_000, Pubkey::default(), vec![]);
    send(
        &mut svm,
        &payer,
        position_ix(payer.pubkey(), market, authority),
    )
    .unwrap();
    let accrual = accrual_address(market, referrer);
    prefund(&mut svm, accrual, 1_000_000, Pubkey::default(), vec![1]);
    assert_custom(
        send(
            &mut svm,
            &payer,
            accrual_ix(payer.pubkey(), market, referrer),
        )
        .unwrap_err(),
        6301,
    );
    // The same ELF accepts a clean accrual target after the negative control.
    prefund(&mut svm, accrual, 1_000_000, Pubkey::default(), vec![]);
    send(
        &mut svm,
        &payer,
        accrual_ix(payer.pubkey(), market, referrer),
    )
    .unwrap();
    assert_eq!(svm.get_account(&accrual).unwrap().owner, ID);
}

#[test]
fn existing_position_relationships_are_checked() {
    let (mut svm, payer, market, authority, _) = setup();
    let address = position_address(market, authority);
    send(
        &mut svm,
        &payer,
        position_ix(payer.pubkey(), market, authority),
    )
    .unwrap();
    let original = svm.get_account(&address).unwrap();
    for case in 0..7 {
        let mut altered = original.clone();
        if case < 5 {
            let mut position =
                state::Position::try_deserialize(&mut altered.data.as_slice()).unwrap();
            match case {
                0 => position.version += 1,
                1 => position.bump = position.bump.wrapping_add(1),
                2 => position.market = Pubkey::new_unique(),
                3 => position.authority = Pubkey::new_unique(),
                4 => position.rent_refund_to = Pubkey::new_unique(),
                _ => unreachable!(),
            }
            altered.data.clear();
            position.try_serialize(&mut altered.data).unwrap();
        } else if case == 5 {
            altered.data[0] ^= 1;
        } else {
            altered.data.pop();
        }
        svm.set_account(address, altered).unwrap();
        assert_custom(
            send(
                &mut svm,
                &payer,
                position_ix(payer.pubkey(), market, authority),
            )
            .unwrap_err(),
            6302,
        );
    }
    svm.set_account(address, original).unwrap();
    send(
        &mut svm,
        &payer,
        position_ix(payer.pubkey(), market, authority),
    )
    .unwrap();
}

#[test]
fn existing_accrual_relationships_are_checked() {
    let (mut svm, payer, market, _, referrer) = setup();
    let address = accrual_address(market, referrer);
    send(
        &mut svm,
        &payer,
        accrual_ix(payer.pubkey(), market, referrer),
    )
    .unwrap();
    let original = svm.get_account(&address).unwrap();
    for case in 0..6 {
        let mut altered = original.clone();
        if case < 4 {
            let mut accrual =
                state::ReferralAccrual::try_deserialize(&mut altered.data.as_slice()).unwrap();
            match case {
                0 => accrual.version += 1,
                1 => accrual.bump = accrual.bump.wrapping_add(1),
                2 => accrual.market = Pubkey::new_unique(),
                3 => accrual.referrer = Pubkey::new_unique(),
                _ => unreachable!(),
            }
            altered.data.clear();
            accrual.try_serialize(&mut altered.data).unwrap();
        } else if case == 4 {
            altered.data[0] ^= 1;
        } else {
            altered.data.pop();
        }
        svm.set_account(address, altered).unwrap();
        assert_custom(
            send(
                &mut svm,
                &payer,
                accrual_ix(payer.pubkey(), market, referrer),
            )
            .unwrap_err(),
            6302,
        );
    }
    svm.set_account(address, original).unwrap();
    send(
        &mut svm,
        &payer,
        accrual_ix(payer.pubkey(), market, referrer),
    )
    .unwrap();
}

#[test]
fn open_unfunded_pdas_with_unrelated_rent_payer() {
    let (mut svm, payer, market, authority, referrer) = setup();
    send(
        &mut svm,
        &payer,
        position_ix(payer.pubkey(), market, authority),
    )
    .unwrap();
    send(
        &mut svm,
        &payer,
        accrual_ix(payer.pubkey(), market, referrer),
    )
    .unwrap();
    assert_eq!(
        svm.get_account(&position_address(market, authority))
            .unwrap()
            .owner,
        ID
    );
    assert_eq!(
        svm.get_account(&accrual_address(market, referrer))
            .unwrap()
            .owner,
        ID
    );
}
