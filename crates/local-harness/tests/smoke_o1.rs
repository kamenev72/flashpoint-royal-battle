use anchor_lang::{InstructionData, ToAccountMetas};
use flashpoint_market::{accounts, instruction, ID};
use litesvm::LiteSVM;
use local_harness::program_fixture::{load_market, set_upgrade_authority};
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_message::Message;
use solana_pubkey::Pubkey;
use solana_signer::Signer;
use solana_transaction::Transaction;
use solana_transaction_error::TransactionError;

fn send_probe(
    svm: &mut LiteSVM,
    signer: &Keypair,
    program_data: Pubkey,
) -> Result<(), Box<litesvm::types::FailedTransactionMetadata>> {
    let ix = Instruction {
        program_id: ID,
        accounts: accounts::ProbeProgramData {
            program: ID,
            program_data,
            authority: signer.pubkey(),
        }
        .to_account_metas(None),
        data: instruction::ProbeProgramData {}.data(),
    };
    let tx = Transaction::new(
        &[signer],
        Message::new(&[ix], Some(&signer.pubkey())),
        svm.latest_blockhash(),
    );
    svm.send_transaction(tx).map(|_| ()).map_err(Box::new)
}

#[test]
fn sbf_smoke_loads_hash_checked_elf() {
    let (mut svm, _) = load_market();
    let payer = Keypair::new();
    svm.airdrop(&payer.pubkey(), 1_000_000_000).unwrap();
    let ix = Instruction {
        program_id: ID,
        accounts: accounts::Smoke {}.to_account_metas(None),
        data: instruction::Smoke {}.data(),
    };
    let tx = Transaction::new(
        &[&payer],
        Message::new(&[ix], Some(&payer.pubkey())),
        svm.latest_blockhash(),
    );
    svm.send_transaction(tx).expect("Anchor smoke instruction");
}

#[test]
fn o1_own_programdata_accepted_foreign_rejected() {
    let (mut svm, elf) = load_market();
    let authority = Keypair::new();
    svm.airdrop(&authority.pubkey(), 1_000_000_000).unwrap();

    let own_data = set_upgrade_authority(&mut svm, &ID, &authority.pubkey());
    send_probe(&mut svm, &authority, own_data).expect("own ProgramData authority accepted");

    let foreign_program = Pubkey::new_unique();
    svm.add_program(foreign_program, &elf)
        .expect("load second upgradeable program");
    let foreign_data = set_upgrade_authority(&mut svm, &foreign_program, &authority.pubkey());
    let failure = send_probe(&mut svm, &authority, foreign_data).unwrap_err();
    assert!(
        matches!(
            failure.err,
            TransactionError::InstructionError(0, InstructionError::Custom(6000))
        ),
        "foreign ProgramData must fail with the program's exact error: {failure:?}"
    );
}
