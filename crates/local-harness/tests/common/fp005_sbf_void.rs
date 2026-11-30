//! A complete local money path: config, market, position, buy, VOID and refund.

use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, Market, Position},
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
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const GROSS: u64 = 400_001;
const INITIAL: u64 = 1_500_000;
use base64::{engine::general_purpose::STANDARD,Engine};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};

pub(crate) struct VoidObservation {bytes:Vec<u8>}
impl VoidObservation {pub(crate) fn bytes(&self)->&[u8]{&self.bytes}}
// ProgramData repeats the already pinned ELF; retain its exact authority
// header and whole-data digest only when no instruction makes it writable.
// Every other account, including readonly mints, retains its complete bytes.
fn account_rows(svm:&LiteSVM,keys:&[Pubkey],program_data:Pubkey,
    writable_keys:&std::collections::BTreeSet<Pubkey>)->Value {
    Value::Array(keys.iter().map(|key|json!({"key":key.to_string(),"account":svm.get_account(key).map(|a|{
        if *key==program_data && !writable_keys.contains(key) {
            assert!(a.data.len()>=45 && a.data[..4]==3_u32.to_le_bytes(),"checked loader-v3 ProgramData header");
            json!({"owner":a.owner.to_string(),"lamports":a.lamports.to_string(),
                "data_length":a.data.len().to_string(),"data_sha256":hex(&Sha256::digest(&a.data)),
                "loader_header_base64":STANDARD.encode(&a.data[..45]),
                "executable":a.executable,"rent_epoch":a.rent_epoch.to_string()})
        } else {
            json!({"owner":a.owner.to_string(),"lamports":a.lamports.to_string(),"data_base64":STANDARD.encode(&a.data),
                "executable":a.executable,"rent_epoch":a.rent_epoch.to_string()})
        }
    })})).collect())
}
fn metadata(meta:&litesvm::types::TransactionMetadata)->Value {
    json!({"signature":meta.signature.to_string(),"compute_units_consumed":meta.compute_units_consumed.to_string(),
        "fee":meta.fee.to_string(),"logs":meta.logs,"return_data_program":meta.return_data.program_id.to_string(),
        "return_data_base64":STANDARD.encode(&meta.return_data.data),"inner_instructions":meta.inner_instructions.iter()
            .map(|group|group.iter().map(|inner|json!({"stack_height":inner.stack_height,
                "program_id_index":inner.instruction.program_id_index,"accounts":inner.instruction.accounts,
                "data_base64":STANDARD.encode(&inner.instruction.data)})).collect::<Vec<_>>()).collect::<Vec<_>>()})
}

struct Demo {
    svm: LiteSVM,
    roles: RoleKeys,
    buyer: Keypair,
    mint: Pubkey,
    source: Pubkey,
    treasury: Pubkey,
    config: Pubkey,
    referral_vault: Pubkey,
    program_data: Pubkey,
    market: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
    position: Pubkey,
    nonce: u64,
    elf_digest:[u8;32],steps:Vec<Value>,
}

impl Demo {
    fn new() -> Self {
        let (mut svm, elf) = load_market();
        let elf_digest=Sha256::digest(&elf).into();
        let roles = RoleKeys::new();
        let buyer = Keypair::new();
        for key in [
            roles.payer.pubkey(),
            roles.admin.pubkey(),
            roles.creator.pubkey(),
            roles.pauser.pubkey(),
            roles.resolver.pubkey(),
            buyer.pubkey(),
        ] {
            svm.airdrop(&key, 10_000_000_000).expect("fund local role");
        }
        let tokens = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &buyer,
            Some(&roles.payer.pubkey()),
            &roles.admin.pubkey(),
            INITIAL,
        );
        let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
        let (config, _) = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID);
        let (referral_vault, _) =
            Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID);
        let args = Self::create_args();
        let id = market_client::market_id(
            args.source_id,
            args.fixture_id,
            args.template_id,
            args.template_version,
            &args.question_key,
            &args.birth_ref,
        );
        let (market, _) = Pubkey::find_program_address(&[state::seeds::MARKET, &id], &ID);
        let (active_slot, _) = Pubkey::find_program_address(
            &[
                state::seeds::ACTIVE_SLOT,
                &[args.source_id],
                &args.fixture_id.to_le_bytes(),
                &args.template_id.to_le_bytes(),
                &args.question_key,
            ],
            &ID,
        );
        let (vault, _) = Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID);
        let (position, _) = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                buyer.pubkey().as_ref(),
            ],
            &ID,
        );
        Self {
            svm,
            roles,
            buyer,
            mint: tokens.mint,
            source: tokens.source,
            treasury: tokens.destination,
            config,
            referral_vault,
            program_data,
            market,
            active_slot,
            vault,
            position,
            nonce: 0,elf_digest,steps:Vec::new(),
        }
    }

    fn create_args() -> CreateMarketArgs {
        CreateMarketArgs {
            source_id: 1,
            fixture_id: 77,
            template_id: 2,
            template_version: 1,
            question_key: [3; 32],
            birth_ref: [4; 32],
            terms_hash: [5; 32],
            k: 2,
            admission_deadline_slot: 0,
        }
    }

    fn event_authority() -> Pubkey {
        Pubkey::find_program_address(&[b"__event_authority"], &ID).0
    }

    #[allow(clippy::result_large_err)]
    fn send(
        &mut self,
        signer: &Keypair,
        ix: Instruction,
    ) -> Result<litesvm::types::TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let keys=ix.accounts.iter().map(|account|account.pubkey).chain(std::iter::once(self.roles.payer.pubkey()))
            .collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>();
        let writable_keys=ix.accounts.iter().filter(|account|account.is_writable).map(|account|account.pubkey)
            .chain(std::iter::once(self.roles.payer.pubkey())).collect::<std::collections::BTreeSet<_>>();
        let before=account_rows(&self.svm,&keys,self.program_data,&writable_keys);
        let checked = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[signer],
            &[ix],
            1_400_000,
            self.nonce,
        )
        .expect("signed local packet within 1232 bytes");
        let packet=checked.packet_bytes().to_vec();
        let account_keys=checked.transaction().message.account_keys.iter().map(ToString::to_string).collect::<Vec<_>>();
        let result=send_legacy_transaction(&mut self.svm, checked);
        if let Ok(meta)=&result {
            assert!(meta.compute_units_consumed>0);
            self.steps.push(json!({"original_packet_base64":STANDARD.encode(&packet),"account_keys":account_keys,
                "pre_accounts":before,"post_accounts":account_rows(&self.svm,&keys,self.program_data,&writable_keys),"metadata":metadata(meta)}));
        }
        result
    }

    fn init_config(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::InitConfig {
                config: self.config,
                referral_vault: self.referral_vault,
                payer: self.roles.payer.pubkey(),
                upgrade_authority: self.roles.admin.pubkey(),
                program_data: self.program_data,
                usdc_mint: self.mint,
                treasury_destination: self.treasury,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::InitConfig {
                authorities: InitAuthorities {
                    admin: self.roles.admin.pubkey(),
                    creator_authority: self.roles.creator.pubkey(),
                    resolver_authority: self.roles.resolver.pubkey(),
                    pauser_authority: self.roles.pauser.pubkey(),
                },
            }
            .data(),
        };
        let signer = self.roles.admin.insecure_clone();
        self.send(&signer, ix)
            .expect("init_config from ProgramData authority");
    }

    fn create_market(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::CreateMarket {
                config: self.config,
                creator: self.roles.creator.pubkey(),
                payer: self.roles.payer.pubkey(),
                usdc_mint: self.mint,
                market: self.market,
                active_slot: self.active_slot,
                vault: self.vault,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket {
                args: Self::create_args(),
            }
            .data(),
        };
        let signer = self.roles.creator.insecure_clone();
        self.send(&signer, ix).expect("authorized create_market");
    }

    fn open_position(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: self.roles.payer.pubkey(),
                market: self.market,
                authority: self.buyer.pubkey(),
                position: self.position,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        };
        let signer = self.roles.payer.insecure_clone();
        self.send(&signer, ix)
            .expect("payer opens a separate buyer position");
    }

    fn buy(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: self.market,
                position: self.position,
                buyer: self.buyer.pubkey(),
                buyer_token: self.source,
                vault: self.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: None,
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome: 0,
                gross: GROSS,
                min_shares: 1,
                expected_epoch: 0,
                client_intent_id: [1; 16],
                referrer: None,
            }
            .data(),
        };
        let signer = self.buyer.insecure_clone();
        self.send(&signer, ix).expect("buyer signs token transfer");
    }

    fn pause(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market: self.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        };
        let signer = self.roles.pauser.insecure_clone();
        self.send(&signer, ix).expect("pauser pauses market");
    }

    fn void(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Void {
                config: self.config,
                market: self.market,
                active_slot: self.active_slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Void {
                expected_lifecycle_seq: 1,
                reason: state::void_reason::FALSE_PREMISE,
                resolution_ref: [6; 32],
            }
            .data(),
        };
        let signer = self.roles.resolver.insecure_clone();
        self.send(&signer, ix)
            .expect("resolver voids paused market");
    }

    fn settle(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: self.market,
                position: self.position,
                authority: self.buyer.pubkey(),
                vault: self.vault,
                destination: self.source,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SettlePosition {}.data(),
        };
        let signer = self.buyer.insecure_clone();
        self.send(&signer, ix).expect("buyer receives gross refund");
    }

    fn market(&self) -> Market {
        let account = self.svm.get_account(&self.market).expect("market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("market state")
    }

    fn position(&self) -> Position {
        let account = self
            .svm
            .get_account(&self.position)
            .expect("position exists");
        Position::try_deserialize(&mut account.data.as_slice()).expect("position state")
    }
}

/// Execute the existing whole local VOID/refund owner afresh. Optional pin is
/// used only by the old standalone test; NORMAL always supplies its frozen ELF.
pub(crate) fn execute_void_refund(expected_elf:Option<[u8;32]>)->VoidObservation {

    let mut demo = Demo::new();
    if let Some(expected)=expected_elf {assert_eq!(demo.elf_digest,expected,"same NORMAL candidate ELF before first SBF instruction");}
    demo.init_config();
    demo.create_market();
    demo.open_position();
    assert_eq!(token_amount(&demo.svm, &demo.source), INITIAL);
    assert_eq!(token_amount(&demo.svm, &demo.vault), 0);

    demo.buy();
    assert_eq!(token_amount(&demo.svm, &demo.source), INITIAL - GROSS);
    assert_eq!(token_amount(&demo.svm, &demo.vault), GROSS);
    assert_eq!(demo.position().gross_paid, GROSS);
    assert_eq!(demo.market().total_gross, GROSS);

    demo.pause();
    demo.void();
    assert!(demo.svm.get_account(&demo.active_slot).is_none());
    assert_eq!(demo.market().status, state::status::VOID);
    demo.settle();
    assert_eq!(token_amount(&demo.svm, &demo.source), INITIAL);
    assert_eq!(token_amount(&demo.svm, &demo.vault), 0);
    assert_eq!(demo.market().paid_refunds, GROSS);
    assert!(demo.position().settled);
    assert_eq!(demo.steps.len(),7);
    let market_id=demo.market().market_id;
    let bytes=serde_json::to_vec(&json!({"schema":"fp005.sbf-void-refund-mechanism/v1",
        "evidence_class":"simulated_mechanism","n":1,"runtime":"LiteSVM","genesis":Value::Null,
        "selected_admission":false,"finalized_chain_receipt":false,"own_market_id":hex(&market_id),
        "own_market_pda":demo.market.to_string(),"elf_digest":hex(&demo.elf_digest),"steps":demo.steps,
        "accounting":{"gross_paid":demo.position().gross_paid.to_string(),"paid_refunds":demo.market().paid_refunds.to_string(),
            "settled":demo.position().settled,"source_initial":INITIAL.to_string(),
            "source_final":token_amount(&demo.svm,&demo.source).to_string(),"vault_final":token_amount(&demo.svm,&demo.vault).to_string()}})).unwrap();
    assert!(bytes.len()<=1_048_576);VoidObservation{bytes}
}
fn hex(bytes:&[u8])->String {bytes.iter().map(|byte|format!("{byte:02x}")).collect()}
