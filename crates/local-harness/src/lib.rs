#![forbid(unsafe_code)]

pub mod cu;
pub mod localhost;
pub mod program_fixture;
pub mod token_fixture;

use litesvm::{
    types::{FailedTransactionMetadata, TransactionMetadata},
    LiteSVM,
};
pub use market_client::transaction::{CheckedLegacyTransaction, LegacyBuildError, PacketTooLarge};
use solana_instruction::Instruction;
use solana_keypair::Keypair;
use solana_signer::Signer;

/// Separate keys keep signer and authority checks observable in local tests.
pub struct RoleKeys {
    pub admin: Keypair,
    pub creator: Keypair,
    pub resolver: Keypair,
    pub pauser: Keypair,
    pub payer: Keypair,
    pub random: Keypair,
}

impl RoleKeys {
    pub fn new() -> Self {
        Self {
            admin: Keypair::new(),
            creator: Keypair::new(),
            resolver: Keypair::new(),
            pauser: Keypair::new(),
            payer: Keypair::new(),
            random: Keypair::new(),
        }
    }
}

impl Default for RoleKeys {
    fn default() -> Self {
        Self::new()
    }
}

/// Build a legacy local transaction. `other_signers` excludes `fee_payer`.
/// The budget instructions are first, and the fully signed wire packet is
/// checked against Solana's packet limit before a VM send is possible.
pub fn build_legacy_transaction(
    svm: &LiteSVM,
    fee_payer: &Keypair,
    other_signers: &[&Keypair],
    instructions: &[Instruction],
    compute_unit_limit: u32,
    compute_unit_price_micro_lamports: u64,
) -> Result<CheckedLegacyTransaction, LegacyBuildError> {
    let other_signers: Vec<&dyn Signer> = other_signers
        .iter()
        .map(|signer| *signer as &dyn Signer)
        .collect();
    market_client::transaction::build_legacy_transaction(
        svm.latest_blockhash(),
        fee_payer,
        &other_signers,
        instructions,
        compute_unit_limit,
        compute_unit_price_micro_lamports,
    )
}

/// Build a signed local packet with the measured limit for a profiled shape.
/// Unknown shapes fail closed instead of falling back to a provisional limit.
pub fn build_measured_legacy_transaction(
    svm: &LiteSVM,
    fee_payer: &Keypair,
    other_signers: &[&Keypair],
    instructions: &[Instruction],
    shape: &str,
    compute_unit_price_micro_lamports: u64,
) -> Result<CheckedLegacyTransaction, LegacyBuildError> {
    let other_signers: Vec<&dyn Signer> = other_signers
        .iter()
        .map(|signer| *signer as &dyn Signer)
        .collect();
    market_client::transaction::build_measured_legacy_transaction(
        svm.latest_blockhash(),
        fee_payer,
        &other_signers,
        instructions,
        shape,
        compute_unit_price_micro_lamports,
    )
}

/// Preserve LiteSVM's success or failure metadata without converting it to a bool.
// CP4 requires the complete failure metadata as the typed Err value for exact
// negative assertions; boxing it would change this helper's packet contract.
#[allow(clippy::result_large_err)]
pub fn send_legacy_transaction(
    svm: &mut LiteSVM,
    checked: CheckedLegacyTransaction,
) -> Result<TransactionMetadata, FailedTransactionMetadata> {
    svm.send_transaction(checked.into_transaction())
}
