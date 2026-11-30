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

fn setup() -> (LiteSVM, Keypair, Keypair, Pubkey) {
    let (mut svm, _) = load_market();
    let payer = Keypair::new();
    let second_payer = Keypair::new();
    svm.airdrop(&payer.pubkey(), 10_000_000_000).unwrap();
    svm.airdrop(&second_payer.pubkey(), 10_000_000_000).unwrap();
    (svm, payer, second_payer, Pubkey::new_unique())
}

fn ledger_address(referrer: Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[state::seeds::REFERRER_LEDGER, referrer.as_ref()], &ID).0
}

fn open_ix(payer: Pubkey, referrer: Pubkey) -> Instruction {
    Instruction {
        program_id: ID,
        accounts: accounts::OpenReferrerLedger {
            payer,
            referrer,
            referrer_ledger: ledger_address(referrer),
            system_program: Pubkey::default(),
        }
        .to_account_metas(None),
        data: instruction::OpenReferrerLedger {}.data(),
    }
}

#[allow(clippy::result_large_err)]
fn send(
    svm: &mut LiteSVM,
    payer: &Keypair,
    ix: Instruction,
) -> Result<(), FailedTransactionMetadata> {
    // Repeated opens must execute rather than being treated as duplicate txs.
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
fn open_referrer_ledger_prefunded_ok() {
    for prefunded in [1_u64, 1_000_000, 2_000_000, 1_002_000_000] {
        let (mut svm, payer, _, referrer) = setup();
        let address = ledger_address(referrer);
        let rent_min =
            svm.minimum_balance_for_rent_exemption(8 + state::ReferrerLedger::INIT_SPACE);
        let lamports = match prefunded {
            1_000_000 => rent_min - 1,
            2_000_000 => rent_min,
            1_002_000_000 => rent_min + 1_000_000_000,
            other => other,
        };
        prefund(&mut svm, address, lamports, Pubkey::default(), vec![]);
        send(&mut svm, &payer, open_ix(payer.pubkey(), referrer)).unwrap();
        let account = svm.get_account(&address).unwrap();
        assert_eq!(account.owner, ID);
        assert_eq!(account.data.len(), 8 + state::ReferrerLedger::INIT_SPACE);
        assert_eq!(account.lamports, lamports.max(rent_min));
        let ledger = state::ReferrerLedger::try_deserialize(&mut account.data.as_slice()).unwrap();
        assert_eq!(ledger.version, state::ACCOUNT_VERSION);
        assert_eq!(ledger.referrer, referrer);
        assert_eq!(ledger.rent_refund_to, payer.pubkey());
        assert_eq!(ledger.balance, 0);
        assert_eq!(ledger.claimed_total, 0);
        assert_eq!(ledger.seq, 0);
        assert_eq!(ledger.auto_policy, [0; 96]);
        assert_eq!(ledger._reserved, [0; 32]);
    }
}

// inventory: positive
#[test]
fn open_referrer_ledger_idempotent_no_reset() {
    let (mut svm, payer, second_payer, referrer) = setup();
    let address = ledger_address(referrer);
    send(&mut svm, &payer, open_ix(payer.pubkey(), referrer)).unwrap();
    let mut account = svm.get_account(&address).unwrap();
    let mut ledger = state::ReferrerLedger::try_deserialize(&mut account.data.as_slice()).unwrap();
    ledger.balance = 11_000_000;
    ledger.claimed_total = 10_000_000;
    ledger.seq = 3;
    ledger.auto_policy[0] = 7;
    ledger._reserved[0] = 9;
    account.data.clear();
    ledger.try_serialize(&mut account.data).unwrap();
    svm.set_account(address, account.clone()).unwrap();

    // A different payer may retry, but cannot acquire the rent refund or reset money.
    send(
        &mut svm,
        &second_payer,
        open_ix(second_payer.pubkey(), referrer),
    )
    .unwrap();
    assert_eq!(svm.get_account(&address).unwrap(), account);
}

#[test]
fn open_referrer_ledger_rejects_wrong_owner_and_vacant_data() {
    let (mut svm, payer, _, referrer) = setup();
    let address = ledger_address(referrer);
    prefund(&mut svm, address, 1_000_000, Pubkey::new_unique(), vec![]);
    assert_custom(
        send(&mut svm, &payer, open_ix(payer.pubkey(), referrer)).unwrap_err(),
        6300,
    );
    prefund(&mut svm, address, 1_000_000, Pubkey::default(), vec![1]);
    assert_custom(
        send(&mut svm, &payer, open_ix(payer.pubkey(), referrer)).unwrap_err(),
        6301,
    );
    prefund(&mut svm, address, 1_000_000, Pubkey::default(), vec![]);
    send(&mut svm, &payer, open_ix(payer.pubkey(), referrer)).unwrap();
    assert_eq!(svm.get_account(&address).unwrap().owner, ID);
}

#[test]
fn open_referrer_ledger_rejects_invalid_existing_bindings() {
    let (mut svm, payer, _, referrer) = setup();
    let address = ledger_address(referrer);
    send(&mut svm, &payer, open_ix(payer.pubkey(), referrer)).unwrap();
    let original = svm.get_account(&address).unwrap();
    for case in 0..5 {
        let mut altered = original.clone();
        if case < 3 {
            let mut ledger =
                state::ReferrerLedger::try_deserialize(&mut altered.data.as_slice()).unwrap();
            match case {
                0 => ledger.version += 1,
                1 => ledger.bump = ledger.bump.wrapping_add(1),
                2 => ledger.referrer = Pubkey::new_unique(),
                _ => unreachable!(),
            }
            altered.data.clear();
            ledger.try_serialize(&mut altered.data).unwrap();
        } else if case == 3 {
            altered.data[0] ^= 1;
        } else {
            altered.data.pop();
        }
        svm.set_account(address, altered).unwrap();
        assert_custom(
            send(&mut svm, &payer, open_ix(payer.pubkey(), referrer)).unwrap_err(),
            6302,
        );
        svm.set_account(address, original.clone()).unwrap();
        send(&mut svm, &payer, open_ix(payer.pubkey(), referrer)).unwrap();
        assert_eq!(svm.get_account(&address).unwrap(), original);
    }
}
