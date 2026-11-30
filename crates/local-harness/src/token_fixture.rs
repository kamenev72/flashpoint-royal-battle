//! CP2 O5 classic SPL Token fixture reused by local market tests.
//! Adapted from Veritas Match's escrow.rs (Apache-2.0); the freeze-authority
//! mint and transfer_checked controls remain covered by o5_token.rs.

use crate::{build_legacy_transaction, send_legacy_transaction};
use litesvm::LiteSVM;
use solana_instruction::{AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
pub const TOKEN: Pubkey = pubkey!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
pub const DECIMALS: u8 = 6;
pub const INITIAL_BALANCE: u64 = 1_500_000;
pub const TRANSFER_AMOUNT: u64 = 400_001;

pub struct ClassicTokenAccounts {
    pub mint: Pubkey,
    pub source: Pubkey,
    pub destination: Pubkey,
}

pub struct ClassicTokenFixture {
    pub svm: LiteSVM,
    pub payer: Keypair,
    pub accounts: ClassicTokenAccounts,
}

impl ClassicTokenFixture {
    pub fn new() -> Self {
        let mut svm = LiteSVM::new();
        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 10_000_000_000)
            .expect("fund local test payer");
        let accounts = create_classic_token_accounts(
            &mut svm,
            &payer,
            &payer,
            &payer,
            Some(&payer.pubkey()),
            &Pubkey::new_unique(),
            INITIAL_BALANCE,
        );
        Self {
            svm,
            payer,
            accounts,
        }
    }
}

impl Default for ClassicTokenFixture {
    fn default() -> Self {
        Self::new()
    }
}

/// Keypairs of the mint and the two token accounts the classic fixture creates.
pub struct ClassicTokenKeys {
    pub mint: Keypair,
    pub source: Keypair,
    pub destination: Keypair,
}

impl ClassicTokenKeys {
    pub fn new() -> Self {
        Self {
            mint: Keypair::new(),
            source: Keypair::new(),
            destination: Keypair::new(),
        }
    }
}

impl Default for ClassicTokenKeys {
    fn default() -> Self {
        Self::new()
    }
}

/// Populate an existing VM with the O5 six-decimal classic mint and token accounts.
/// `payer`, `mint_authority`, and `source_owner` may be different test roles.
pub fn create_classic_token_accounts(
    svm: &mut LiteSVM,
    payer: &Keypair,
    mint_authority: &Keypair,
    source_owner: &Keypair,
    freeze_authority: Option<&Pubkey>,
    destination_owner: &Pubkey,
    initial_balance: u64,
) -> ClassicTokenAccounts {
    create_classic_token_accounts_with(
        svm,
        payer,
        mint_authority,
        source_owner,
        freeze_authority,
        destination_owner,
        initial_balance,
        ClassicTokenKeys::new(),
    )
}

/// The same with caller-chosen keypairs, e.g. fixed keys for reproducible compute units.
#[allow(clippy::too_many_arguments)]
pub fn create_classic_token_accounts_with(
    svm: &mut LiteSVM,
    payer: &Keypair,
    mint_authority: &Keypair,
    source_owner: &Keypair,
    freeze_authority: Option<&Pubkey>,
    destination_owner: &Pubkey,
    initial_balance: u64,
    keys: ClassicTokenKeys,
) -> ClassicTokenAccounts {
    let ClassicTokenKeys {
        mint,
        source,
        destination,
    } = keys;
    submit_setup(
        svm,
        payer,
        &[&mint],
        create_account_ix(&payer.pubkey(), &mint.pubkey(), 82),
    );
    submit_setup(
        svm,
        payer,
        &[],
        init_mint2_ix(&mint.pubkey(), &mint_authority.pubkey(), freeze_authority),
    );

    submit_setup(
        svm,
        payer,
        &[&source],
        create_account_ix(&payer.pubkey(), &source.pubkey(), 165),
    );
    submit_setup(
        svm,
        payer,
        &[],
        init_account3_ix(&source.pubkey(), &mint.pubkey(), &source_owner.pubkey()),
    );

    submit_setup(
        svm,
        payer,
        &[&destination],
        create_account_ix(&payer.pubkey(), &destination.pubkey(), 165),
    );
    submit_setup(
        svm,
        payer,
        &[],
        init_account3_ix(&destination.pubkey(), &mint.pubkey(), destination_owner),
    );
    submit_setup(
        svm,
        payer,
        &[mint_authority],
        mint_to_ix(
            &mint.pubkey(),
            &source.pubkey(),
            &mint_authority.pubkey(),
            initial_balance,
        ),
    );
    ClassicTokenAccounts {
        mint: mint.pubkey(),
        source: source.pubkey(),
        destination: destination.pubkey(),
    }
}

fn submit_setup(svm: &mut LiteSVM, payer: &Keypair, signers: &[&Keypair], ix: Instruction) {
    let checked = build_legacy_transaction(svm, payer, signers, &[ix], 200_000, 0)
        .expect("O5 setup transaction fits and is signed");
    send_legacy_transaction(svm, checked).expect("O5 setup transaction succeeds");
}

fn create_account_ix(payer: &Pubkey, new_account: &Pubkey, space: u64) -> Instruction {
    create_account_with_rent_ix(payer, new_account, space, 3_000_000)
}

/// The native fixture supplies measured finalized RPC rent; the wire owner is
/// identical to the existing classic-token VM fixture.
pub fn create_account_with_rent_ix(
    payer: &Pubkey,
    new_account: &Pubkey,
    space: u64,
    rent: u64,
) -> Instruction {
    let mut data = vec![0u8; 4]; // SystemInstruction::CreateAccount
    data.extend_from_slice(&rent.to_le_bytes());
    data.extend_from_slice(&space.to_le_bytes());
    data.extend_from_slice(TOKEN.as_ref());
    Instruction {
        program_id: SYSTEM,
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(*new_account, true),
        ],
        data,
    }
}

pub fn init_mint2_ix(
    mint: &Pubkey,
    mint_authority: &Pubkey,
    freeze_authority: Option<&Pubkey>,
) -> Instruction {
    let mut data = vec![20u8, DECIMALS]; // TokenInstruction::InitializeMint2
    data.extend_from_slice(mint_authority.as_ref());
    match freeze_authority {
        Some(authority) => {
            data.push(1); // Some(freeze_authority) in the instruction wire format
            data.extend_from_slice(authority.as_ref());
        }
        None => data.push(0),
    }
    Instruction {
        program_id: TOKEN,
        accounts: vec![AccountMeta::new(*mint, false)],
        data,
    }
}

pub fn init_account3_ix(account: &Pubkey, mint: &Pubkey, owner: &Pubkey) -> Instruction {
    let mut data = vec![18u8]; // TokenInstruction::InitializeAccount3
    data.extend_from_slice(owner.as_ref());
    Instruction {
        program_id: TOKEN,
        accounts: vec![
            AccountMeta::new(*account, false),
            AccountMeta::new_readonly(*mint, false),
        ],
        data,
    }
}

pub fn mint_to_ix(
    mint: &Pubkey,
    destination: &Pubkey,
    authority: &Pubkey,
    amount: u64,
) -> Instruction {
    let mut data = vec![7u8]; // TokenInstruction::MintTo
    data.extend_from_slice(&amount.to_le_bytes());
    Instruction {
        program_id: TOKEN,
        accounts: vec![
            AccountMeta::new(*mint, false),
            AccountMeta::new(*destination, false),
            AccountMeta::new_readonly(*authority, true),
        ],
        data,
    }
}

pub fn transfer_checked_ix(
    source: &Pubkey,
    mint: &Pubkey,
    destination: &Pubkey,
    authority: &Pubkey,
    amount: u64,
    decimals: u8,
) -> Instruction {
    let mut data = vec![12u8]; // TokenInstruction::TransferChecked
    data.extend_from_slice(&amount.to_le_bytes());
    data.push(decimals);
    Instruction {
        program_id: TOKEN,
        accounts: vec![
            AccountMeta::new(*source, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(*destination, false),
            AccountMeta::new_readonly(*authority, true),
        ],
        data,
    }
}

pub fn token_amount(svm: &LiteSVM, address: &Pubkey) -> u64 {
    let account = svm.get_account(address).expect("token account exists");
    assert_eq!(account.owner, TOKEN);
    assert_eq!(account.data.len(), 165);
    u64::from_le_bytes(account.data[64..72].try_into().expect("SPL amount field"))
}

pub fn assert_mint_freeze_authority(svm: &LiteSVM, mint: &Pubkey, authority: &Pubkey) {
    let account = svm.get_account(mint).expect("mint exists");
    assert_eq!(account.owner, TOKEN);
    assert_eq!(account.data.len(), 82);
    assert_eq!(account.data[44], DECIMALS);
    assert_eq!(account.data[45], 1); // Mint::is_initialized
    assert_eq!(
        u32::from_le_bytes(account.data[46..50].try_into().unwrap()),
        1
    );
    assert_eq!(&account.data[50..82], authority.as_ref());
}
