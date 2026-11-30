//! Shared test-only RAM signer and native setup instructions/core.
//! Include only from integration fixtures or a cfg(test) Main harness.
//! Public receipts are data; this module issues no run/history/SQL authority.
#![cfg(test)]
use anchor_lang::{
    solana_program::{instruction::{AccountMeta, Instruction}, pubkey::Pubkey},
    InstructionData, ToAccountMetas,
};
use flashpoint_keeper::{
    reconcile::ExpectedRoles,
    rpc::{Commitment, LoopbackRpc, RpcClient, RpcLimits},
};
use local_harness::token_fixture::{self, TOKEN};
use market_client::{accounts, instruction, state, InitAuthorities, ID};
use serde_json::Value;
use sha2::{Digest, Sha256};
use solana_keypair::Keypair;
use solana_signer::Signer;
use std::{fs, path::Path, process::{Command, Stdio}, time::{Duration, Instant}};

const ISSUED: u64 = 1_000_000_000;
#[cfg(target_os="macos")]
const NODE:&str="~/.local/share/flashpoint/toolchains/node-v24.21.0-npm-11.6.2/bin/node";
#[cfg(target_os="linux")]
const NODE:&str="/opt/flashpoint/node-24.21.0/bin/node";

/// Private test-root signer only. Channel and joined-run admission are separate.
/// Constructors capture trusted Rust-owned expectations; incoming browser bytes
/// never construct an expectation. No private material is copied or exported.
pub mod ram_signer {
    use flashpoint_keeper::{
        planner::{CommandActionV1, CommandV1},
        sender::{command_message, PublicContext},
    };
    use market_client::transaction::restore_legacy_transaction;
    use solana_keypair::Keypair;
    use solana_message::Message;
    use solana_signer::Signer;
    use solana_transaction::{Signature, Transaction};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct PublicPins {
        pub candidate: [u8; 32],
        pub elf: [u8; 32],
        pub genesis: [u8; 32],
        pub program: [u8; 32],
        pub instance: [u8; 32],
        pub admin: [u8; 32],
        pub buyer: [u8; 32],
    }
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum KnownWallet {
        Admin,
        Buyer,
    }
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum UncharacterizedOperation {
        Buy,
        Claim,
    }
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum RamSignerRefusal {
        Pins,
        Wallet,
        AuthSize,
        PayloadSize,
        MessageMismatch,
        SignerShape,
        Consumed,
        NativeCommand,
        NeedsCharacterization,
        Signing,
        SignatureCheck,
        Packet,
    }
    // Deliberately not Clone: one private expectation grants one admitted signature.
    pub struct ExpectedAuthMessage {
        pins: PublicPins,
        wallet: [u8; 32],
        bytes: Vec<u8>,
        consumed: bool,
    }
    pub struct ExpectedNativeLifecycleMessage {
        pins: PublicPins,
        wallet: [u8; 32],
        command: CommandV1,
        context: PublicContext,
        message: Message,
        consumed: bool,
    }
    #[derive(Debug)]
    pub struct SignedLifecycle {
        pub signature: Signature,
        pub packet: Vec<u8>,
    }
    pub struct RamSignerKernel<'a> {
        admin: &'a Keypair,
        buyer: &'a Keypair,
        pins: PublicPins,
        signing_calls: usize,
    }
    impl<'a> RamSignerKernel<'a> {
        pub fn new(admin: &'a Keypair, buyer: &'a Keypair, pins: PublicPins) -> Self {
            Self {
                admin,
                buyer,
                pins,
                signing_calls: 0,
            }
        }
        fn wallet(&self, selected: KnownWallet) -> [u8; 32] {
            match selected {
                KnownWallet::Admin => self.admin.pubkey().to_bytes(),
                KnownWallet::Buyer => self.buyer.pubkey().to_bytes(),
            }
        }
        /// Captured bytes are opaque: auth canonicalization belongs to B2.
        pub fn expect_auth(&self, wallet: KnownWallet, captured: &[u8]) -> ExpectedAuthMessage {
            ExpectedAuthMessage {
                pins: self.pins,
                wallet: self.wallet(wallet),
                bytes: captured.to_vec(),
                consumed: false,
            }
        }
        /// Existing native construction owns account ordering and CU budgets.
        pub fn expect_lifecycle(
            &self,
            wallet: KnownWallet,
            command: &CommandV1,
            context: &PublicContext,
            blockhash: [u8; 32],
        ) -> Result<ExpectedNativeLifecycleMessage, RamSignerRefusal> {
            let message = command_message(command, context, blockhash)
                .map_err(|_| RamSignerRefusal::NativeCommand)?;
            Ok(ExpectedNativeLifecycleMessage {
                pins: self.pins,
                wallet: self.wallet(wallet),
                command: command.clone(),
                context: *context,
                message,
                consumed: false,
            })
        }
        pub fn signing_calls(&self) -> usize {
            self.signing_calls
        }
        fn check_pins(
            &self,
            expected: &PublicPins,
            incoming: &PublicPins,
        ) -> Result<(), RamSignerRefusal> {
            if expected != &self.pins
                || incoming != &self.pins
                || self.pins.admin != self.admin.pubkey().to_bytes()
                || self.pins.buyer != self.buyer.pubkey().to_bytes()
                || self.pins.program != market_client::ID.to_bytes()
            {
                return Err(RamSignerRefusal::Pins);
            }
            Ok(())
        }
        fn check_wallet(
            &self,
            expected: [u8; 32],
            incoming: [u8; 32],
        ) -> Result<(), RamSignerRefusal> {
            if incoming != expected || (expected != self.pins.admin && expected != self.pins.buyer)
            {
                return Err(RamSignerRefusal::Wallet);
            }
            Ok(())
        }
        /// The only private-key operation; callers consume first, after admission.
        fn sign_exact(
            &mut self,
            wallet: [u8; 32],
            bytes: &[u8],
        ) -> Result<Signature, RamSignerRefusal> {
            let signer = if wallet == self.pins.admin {
                self.admin
            } else if wallet == self.pins.buyer {
                self.buyer
            } else {
                return Err(RamSignerRefusal::Wallet);
            };
            self.signing_calls += 1;
            let signature = signer
                .try_sign_message(bytes)
                .map_err(|_| RamSignerRefusal::Signing)?;
            if !signature.verify(&wallet, bytes) {
                return Err(RamSignerRefusal::SignatureCheck);
            }
            Ok(signature)
        }
        pub fn sign_auth(
            &mut self,
            expected: &mut ExpectedAuthMessage,
            pins: &PublicPins,
            wallet: [u8; 32],
            actual: &[u8],
        ) -> Result<Signature, RamSignerRefusal> {
            if expected.consumed {
                return Err(RamSignerRefusal::Consumed);
            }
            self.check_pins(&expected.pins, pins)?;
            self.check_wallet(expected.wallet, wallet)?;
            if expected.bytes.is_empty()
                || expected.bytes.len() > 4096
                || actual.is_empty()
                || actual.len() > 4096
            {
                return Err(RamSignerRefusal::AuthSize);
            }
            if actual != expected.bytes {
                return Err(RamSignerRefusal::MessageMismatch);
            }
            expected.consumed = true;
            self.sign_exact(expected.wallet, &expected.bytes)
        }
        pub fn sign_lifecycle(
            &mut self,
            expected: &mut ExpectedNativeLifecycleMessage,
            pins: &PublicPins,
            wallet: [u8; 32],
            unsigned_payload: &[u8],
        ) -> Result<SignedLifecycle, RamSignerRefusal> {
            if expected.consumed {
                return Err(RamSignerRefusal::Consumed);
            }
            self.check_pins(&expected.pins, pins)?;
            self.check_wallet(expected.wallet, wallet)?;
            if expected.command.basis.genesis != self.pins.genesis
                || expected.command.basis.program != self.pins.program
                || expected.context.admin != self.pins.admin
            {
                return Err(RamSignerRefusal::Pins);
            }
            if !matches!(
                expected.command.action,
                CommandActionV1::CreateThenPause { .. }
                    | CommandActionV1::Resolve { .. }
                    | CommandActionV1::Pause
                    | CommandActionV1::Resume
                    | CommandActionV1::ExtendThenResume { .. }
            ) {
                return Err(RamSignerRefusal::NeedsCharacterization);
            }
            if unsigned_payload.is_empty() || unsigned_payload.len() > 1232 {
                return Err(RamSignerRefusal::PayloadSize);
            }
            if expected.message.header.num_required_signatures != 1
                || expected.message.header.num_readonly_signed_accounts != 0
                || expected
                    .message
                    .account_keys
                    .first()
                    .map(|key| key.to_bytes())
                    != Some(expected.wallet)
                || expected.context.fee_payer != expected.wallet
            {
                return Err(RamSignerRefusal::SignerShape);
            }
            // Compare incoming bytes, never decode or normalize unsigned input.
            let mut transaction = Transaction::new_unsigned(expected.message.clone());
            if transaction.signatures != vec![Signature::default()] {
                return Err(RamSignerRefusal::SignerShape);
            }
            let canonical =
                bincode::serialize(&transaction).map_err(|_| RamSignerRefusal::Packet)?;
            if canonical.len() > 1232 {
                return Err(RamSignerRefusal::PayloadSize);
            }
            if unsigned_payload != canonical {
                return Err(RamSignerRefusal::MessageMismatch);
            }
            expected.consumed = true;
            let signature = self.sign_exact(expected.wallet, &expected.message.serialize())?;
            transaction.signatures[0] = signature;
            let packet = bincode::serialize(&transaction).map_err(|_| RamSignerRefusal::Packet)?;
            let restored = restore_legacy_transaction(&packet, &expected.message)
                .map_err(|_| RamSignerRefusal::Packet)?;
            Ok(SignedLifecycle {
                signature,
                packet: restored.packet_bytes().to_vec(),
            })
        }
        fp005_original_user_signer!();

        pub fn sign_uncharacterized(
            &mut self,
            _operation: UncharacterizedOperation,
        ) -> Result<SignedLifecycle, RamSignerRefusal> {
            Err(RamSignerRefusal::NeedsCharacterization)
        }
    }
}

/// Shared bootstrap identities, chosen before the new ledger and profile.
pub struct BootstrapRoles {
    pub admin: Keypair,
    pub buyer: Keypair,
    pub treasury: Keypair,
    pub creator: Pubkey,
    pub resolver: Pubkey,
    pub pauser: Pubkey,
}
impl BootstrapRoles {
    pub fn new() -> Self {
        let admin = Keypair::new();
        let authority = admin.pubkey();
        Self {
            admin,
            buyer: Keypair::new(),
            treasury: Keypair::new(),
            creator: authority,
            resolver: authority,
            pauser: authority,
        }
    }
    pub fn expected(&self, mint: Pubkey) -> ExpectedRoles {
        ExpectedRoles {
            admin: self.admin.pubkey().to_bytes(),
            creator: self.creator.to_bytes(),
            resolver: self.resolver.to_bytes(),
            pauser: self.pauser.to_bytes(),
            usdc_mint: mint.to_bytes(),
            rent_refund_to: self.treasury.pubkey().to_bytes(),
        }
    }
}
pub fn limits() -> RpcLimits {
    RpcLimits {
        max_body_bytes: 8_388_608,
        max_account_data_bytes: 1_048_576,
        ..RpcLimits::default()
    }
}

/// Use the existing literal-loopback parser and fixed native fixture limits.
pub fn setup_rpc(endpoint: &str) -> RpcClient {
    LoopbackRpc::new(endpoint, limits()).expect("explicit literal-loopback setup endpoint").into_client()
}
fn transfer(from: Pubkey, to: Pubkey, lamports: u64) -> Instruction {
    let mut data = 2u32.to_le_bytes().to_vec();
    data.extend_from_slice(&lamports.to_le_bytes());
    Instruction {
        program_id: Pubkey::default(),
        accounts: vec![AccountMeta::new(from, true), AccountMeta::new(to, false)],
        data,
    }
}

fn pda(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &ID).0
}

/// Only caller-local public RAM identities; never a configuration/custody proof.
#[derive(Clone, Copy)]
pub struct NativeSetupAccounts {
    pub admin: Pubkey,
    pub buyer: Pubkey,
    pub mint: Pubkey,
    pub buyer_token: Pubkey,
    pub treasury: Pubkey,
    pub creator: Pubkey,
    pub resolver: Pubkey,
    pub pauser: Pubkey,
    pub program_data: Pubkey,
}
impl NativeSetupAccounts {
    pub fn from_roles(roles: &BootstrapRoles, mint: Pubkey, buyer_token: Pubkey) -> Self {
        let loader: Pubkey = "BPFLoaderUpgradeab1e11111111111111111111111".parse().unwrap();
        Self {
            admin: roles.admin.pubkey(), buyer: roles.buyer.pubkey(), mint, buyer_token,
            treasury: roles.treasury.pubkey(), creator: roles.creator,
            resolver: roles.resolver, pauser: roles.pauser,
            program_data: Pubkey::find_program_address(&[ID.as_ref()], &loader).0,
        }
    }
}

#[derive(Clone, Copy)]
pub enum NativeSetupPhase { FundRoles, CreateMint, CreateTokens, Issue, InitConfig }

/// The sole shared builder: Bootstrap keeps config/pre-revoke/revoke order.
/// Main's test harness uses these phases, then revoke, then final InitConfig.
pub fn native_setup_instructions(
    phase: NativeSetupPhase,
    keys: &NativeSetupAccounts,
    mint_rent: u64,
    token_rent: u64,
) -> Vec<Instruction> {
    assert!(!cfg!(fp005_shared_setup_builder_disabled), "shared native setup builder disabled");
    match phase {
        NativeSetupPhase::FundRoles => vec![transfer(
                keys.admin,
                keys.buyer,
                100_000_000,
            )],
        NativeSetupPhase::CreateMint => vec![
                token_fixture::create_account_with_rent_ix(
                    &keys.admin,
                    &keys.mint,
                    82,
                    mint_rent,
                ),
                token_fixture::init_mint2_ix(&keys.mint, &keys.admin, None),
            ],
        NativeSetupPhase::CreateTokens => vec![
                token_fixture::create_account_with_rent_ix(
                    &keys.admin,
                    &keys.buyer_token,
                    165,
                    token_rent,
                ),
                token_fixture::init_account3_ix(
                    &keys.buyer_token,
                    &keys.mint,
                    &keys.buyer,
                ),
                token_fixture::create_account_with_rent_ix(
                    &keys.admin,
                    &keys.treasury,
                    165,
                    token_rent,
                ),
                token_fixture::init_account3_ix(
                    &keys.treasury,
                    &keys.mint,
                    &keys.admin,
                ),
            ],
        NativeSetupPhase::Issue => vec![token_fixture::mint_to_ix(
                &keys.mint,
                &keys.buyer_token,
                &keys.admin,
                ISSUED,
            )],
        NativeSetupPhase::InitConfig => vec![Instruction {
                program_id: ID,
                accounts: accounts::InitConfig {
                    config: pda(&[state::seeds::CONFIG]),
                    referral_vault: pda(&[state::seeds::REFERRAL_VAULT]),
                    payer: keys.admin,
                    upgrade_authority: keys.admin,
                    program_data: keys.program_data,
                    usdc_mint: keys.mint,
                    treasury_destination: keys.treasury,
                    token_program: TOKEN,
                    system_program: Pubkey::default(),
                    event_authority: pda(&[b"__event_authority"]),
                    program: ID,
                }
                .to_account_metas(None),
                data: instruction::InitConfig {
                    authorities: InitAuthorities {
                        admin: keys.admin,
                        creator_authority: keys.creator,
                        resolver_authority: keys.resolver,
                        pauser_authority: keys.pauser,
                    },
                }
                .data(),
            }],
    }
}

/// Node returns only public canonical instruction bytes and enum roles.
/// Rust owns RAM signing; this codec imports no RPC or file signer.
pub fn canonical_token(
    root: &Path,
    operation: &str,
    mint: Pubkey,
    authority: Pubkey,
    token: Pubkey,
) -> (Instruction, Value) {
    assert!(matches!(operation, "revoke" | "burn"));
    let installed: Value = serde_json::from_slice(
        &fs::read(root.join("node_modules/@solana-program/token/package.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(installed["version"], "0.17.0");
    let script = r#"
import { address, createNoopSigner } from '@solana/kit';
import { AuthorityType, getSetAuthorityInstruction, getBurnInstruction } from '@solana-program/token';
const [op,mint,owner,token] = process.argv.slice(1);
const ix = op === 'revoke'
  ? getSetAuthorityInstruction({owned:address(mint),owner:createNoopSigner(address(owner)),authorityType:AuthorityType.MintTokens,newAuthority:null})
  : getBurnInstruction({account:address(token),mint:address(mint),authority:createNoopSigner(address(owner)),amount:1n});
process.stdout.write(JSON.stringify({program:ix.programAddress,accounts:ix.accounts.map(({address,role})=>({address,role})),data:Array.from(ix.data)}));
"#;
    let mut child = Command::new(NODE)
        .current_dir(root)
        .args([
            "--input-type=module",
            "-e",
            script,
            operation,
            &mint.to_string(),
            &authority.to_string(),
            &token.to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if start.elapsed() > Duration::from_secs(5) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("bounded canonical token codec timeout");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "canonical installed token codec");
    assert!(output.stdout.len() <= 4096);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value.as_object().unwrap().len(), 3);
    assert_eq!(value["program"], TOKEN.to_string());
    let metas = value["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            assert_eq!(row.as_object().unwrap().len(), 2);
            let key: Pubkey = row["address"].as_str().unwrap().parse().unwrap();
            match row["role"].as_u64().unwrap() {
                0 => AccountMeta::new_readonly(key, false),
                1 => AccountMeta::new(key, false),
                2 => AccountMeta::new_readonly(key, true),
                3 => AccountMeta::new(key, true),
                _ => panic!("unknown canonical token account role"),
            }
        })
        .collect::<Vec<_>>();
    let expected = if operation == "revoke" {
        vec![
            AccountMeta::new(mint, false),
            AccountMeta::new_readonly(authority, true),
        ]
    } else {
        vec![
            AccountMeta::new(token, false),
            AccountMeta::new(mint, false),
            AccountMeta::new_readonly(authority, true),
        ]
    };
    assert_eq!(metas, expected);
    let data = value["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
        .collect();
    (
        Instruction {
            program_id: TOKEN,
            accounts: metas,
            data,
        },
        value,
    )
}


/// Actual finalized public receipt only, with no packet/key/cookie export.
pub struct NativeSetupReceipt {
    pub signature: [u8; 64],
    pub slot: u64,
    pub receipt: Value,
    pub receipt_sha256: [u8; 32],
    pub compute_units_consumed: u64,
    pub simulation_compute_units_consumed: Option<u64>,
}

fn check_deadline(deadline: Instant) {
    assert!(Instant::now() < deadline, "bounded native setup deadline");
}

/// Existing RPC owner, generated legacy ABI, RAM payer, no physical retry.
pub fn send_native(
    rpc: &RpcClient,
    admin: &Keypair,
    others: &[&dyn Signer],
    instructions: &[Instruction],
    deadline: Instant,
) -> NativeSetupReceipt {
    check_deadline(deadline);
    // Reuse the typed loopback parser before any signing or native mutation.
    let bounded_rpc = setup_rpc(&rpc.endpoint());
    let rpc = &bounded_rpc;
        let latest = rpc.latest_blockhash(0).unwrap();
        check_deadline(deadline);
        let tx = market_client::transaction::build_legacy_transaction(
            latest.blockhash.into(),
            admin,
            others,
            instructions,
            1_400_000,
            0,
        )
        .unwrap();
        let signature: [u8; 64] = tx.signature().as_ref().try_into().unwrap();
        let simulation = rpc
            .simulate_transaction(tx.packet_bytes(), latest.context_slot)
            .unwrap();
        assert!(
            simulation.error.is_none(),
            "native setup simulation refused"
        );
        check_deadline(deadline);
        assert_eq!(
            rpc
                .send_transaction(tx.packet_bytes(), latest.context_slot)
                .unwrap(),
            signature
        );
        let slot = finalized_native(rpc, signature, deadline);
        check_deadline(deadline);
        let receipt = rpc
            .transaction_receipt(&signature, &Commitment::Finalized)
            .unwrap()
            .expect("actual finalized setup receipt");
        check_deadline(deadline);
        let details = rpc
            .finalized_transaction_details(&signature)
            .unwrap()
            .unwrap();
        assert_eq!(details.slot, slot);
        assert!(details.error.is_none());
        let cu = details
            .compute_units_consumed
            .expect("native CU measurement");
        assert!(cu <= 1_400_000);
        check_deadline(deadline);
        NativeSetupReceipt {
            signature, slot,
            receipt_sha256: Sha256::digest(serde_json::to_vec(&receipt).unwrap()).into(),
            receipt, compute_units_consumed: cu,
            simulation_compute_units_consumed: simulation.compute_units_consumed,
        }
}

pub fn finalized_native(rpc: &RpcClient, signature: [u8; 64], deadline: Instant) -> u64 {
    check_deadline(deadline);
    let bounded_rpc = setup_rpc(&rpc.endpoint());
    let rpc = &bounded_rpc;
        loop {
            check_deadline(deadline);
            let statuses = rpc.signature_statuses(&[signature]).unwrap();
            if let Some(Some(status)) = statuses.statuses.first() {
                if status.commitment == Some(Commitment::Finalized) {
                    assert!(status.error.is_none(), "finalized native setup failure");
                    check_deadline(deadline);
                    return status.slot;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }

}
