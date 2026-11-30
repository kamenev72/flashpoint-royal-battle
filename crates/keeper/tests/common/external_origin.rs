//! Shared native-built synthetic external-origin fixtures.
//! These model structural admission only: no authentic runtime/source admission,
//! live archive, external RPC, deployment or actual devnet evidence is supplied.
#![allow(dead_code)]
use anchor_lang::{
    prelude::Pubkey,
    solana_program::{bpf_loader_upgradeable, program_pack::Pack},
};
use anchor_spl::token::spl_token::state::{Account, AccountState};
use flashpoint_keeper::indexer::history::*;
use flashpoint_keeper::{
    indexer::{
        census::{validate_census, CensusSnapshot},
        decode_receipt,
        origin_artifact::VerifiedExternalGenesis,
        reconcile::{encode_vault_snapshot, vault_keys},
        run::{abi_digest, decode_census},
        store::{
            ExternalBlockChunk, ExternalBootstrapLocator, ExternalOriginDeclaration,
            ExternalOriginFrontier, IndexBatch, IndexBinding, ReceiptInput,
        },
        ReceiptContext,
    },
    reconcile::{
        prove_devnet_admission, AdmittedDevnet, DevnetProfile, DevnetProfileBindings, ExpectedRoles,
    },
    rpc::{AccountSnapshot, Commitment, ProgramAccount, ProgramAccountSnapshot, RpcAccount},
    store::Store,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Every exposed field is a synthetic test observation or a native-checked
/// private proof. A constant semantic-contract digest remains a model label.
pub struct ExternalOriginFixture {
    pub public_genesis_bytes: Vec<u8>,
    pub native: VerifiedExternalGenesis,
    pub manifest: OriginManifest,
    pub binding: IndexBinding,
    pub profile: DevnetProfile,
    pub admitted_profile: AdmittedDevnet,
    pub profile_snapshot: AccountSnapshot,
    pub bootstrap_census: BootstrapCensus,
    pub census: CensusSnapshot,
    pub census_bytes: Vec<u8>,
    pub census_digest: [u8; 32],
    pub vault_snapshot: AccountSnapshot,
    pub vault_bytes: Vec<u8>,
    pub blocks: Vec<(u64, Value)>,
    pub prefix: PrefixEvidence,
    pub frontier_declaration: ExternalOriginDeclaration,
}

/// The actual supplied Store retains the observations and private frontier CAS.
/// AwaitingProof does not advance its old watermark or financial coverage.
pub struct ExternalOriginScan {
    pub history: VerifiedExternalOriginHistory,
    pub handles: Vec<CanonicalArchiveTransaction>,
    pub receipts: Vec<ReceiptInput>,
    pub chunks: Vec<ExternalBlockChunk>,
    pub frontier: ExternalOriginFrontier,
}

fn rpc_account(owner: [u8; 32], data: Vec<u8>, executable: bool) -> RpcAccount {
    let space = Some(u64::try_from(data.len()).expect("fixture account length fits u64"));
    RpcAccount {
        owner,
        data,
        executable,
        lamports: 1,
        rent_epoch: 0,
        space,
    }
}

fn census_bytes(census: &CensusSnapshot) -> Vec<u8> {
    // This is the existing Runner's public retained-source wire format. Decode
    // it through that owner immediately; no account/money formula is redefined.
    let value = json!({
        "context_slot": census.context_slot.to_string(),
        "usdc_mint": census.usdc_mint,
        "accounts": census.accounts.iter().map(|row| json!({
            "pubkey": row.pubkey, "owner": row.account.owner,
            "data": row.account.data, "executable": row.account.executable,
            "lamports": row.account.lamports.to_string(),
            "rent_epoch": row.account.rent_epoch.to_string(),
            "space": row.account.space.map(|n| n.to_string())
        })).collect::<Vec<_>>()
    });
    let bytes = serde_json::to_vec(&value).unwrap();
    assert_eq!(decode_census(&bytes).unwrap(), *census);
    bytes
}

fn receipt_input(binding: &IndexBinding, slot: u64, block: &Value, ordinal: u32) -> ReceiptInput {
    let mut raw = block["transactions"][ordinal as usize].clone();
    // Match exactly the sole bridge's block-entry normalization. Optional logs
    // are already present in the source block before it is privately admitted.
    raw["slot"] = Value::from(slot);
    raw["blockTime"] = block["blockTime"].clone();
    let signature = bs58::decode(raw["transaction"]["signatures"][0].as_str().unwrap())
        .into_vec()
        .unwrap()
        .try_into()
        .unwrap();
    let block_hash = bs58::decode(block["blockhash"].as_str().unwrap())
        .into_vec()
        .unwrap()
        .try_into()
        .unwrap();
    ReceiptInput {
        context: ReceiptContext {
            genesis: binding.genesis,
            program: binding.program,
            signature,
            slot,
            block_hash: Some(block_hash),
            context_slot: Some(20),
            commitment: Commitment::Finalized,
        },
        raw,
        block_ordinal: ordinal,
    }
}

pub fn fixture() -> ExternalOriginFixture {
    let public_genesis_bytes = archive::public_genesis_bytes();
    let native = archive::native();
    let b = bootstrap::bindings();
    let bootstrap_census = bootstrap::snapshot(&b);
    let mut elf = vec![0; b.elf_byte_length as usize];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    let profile = DevnetProfile::new(DevnetProfileBindings {
        genesis: native.genesis(),
        program: b.program,
        config: b.config,
        program_data: b.program_data,
        mint: b.mint,
        referral_vault: b.referral_vault,
        upgrade_authority: b.upgrade_authority,
        elf_digest: Sha256::digest(&elf).into(),
        elf_byte_length: b.elf_byte_length,
        abi_digest: abi_digest(),
        roles: ExpectedRoles {
            admin: b.final_config.admin,
            creator: b.final_config.creator,
            resolver: b.final_config.resolver,
            pauser: b.final_config.pauser,
            usdc_mint: b.mint,
            rent_refund_to: b.final_config.treasury,
        },
    })
    .unwrap();
    let mut program_bytes = 2u32.to_le_bytes().to_vec();
    program_bytes.extend(b.program_data);
    let mut program_data = 3u32.to_le_bytes().to_vec();
    program_data.extend(b.deploy.slot.to_le_bytes());
    program_data.push(1);
    program_data.extend(b.upgrade_authority);
    program_data.extend(elf);
    let mut vault_data = vec![0; Account::LEN];
    Account::pack(
        Account {
            mint: Pubkey::new_from_array(b.mint),
            owner: Pubkey::new_from_array(b.config),
            state: AccountState::Initialized,
            ..Account::default()
        },
        &mut vault_data,
    )
    .unwrap();
    let referral_vault = rpc_account(anchor_spl::token::ID.to_bytes(), vault_data, false);
    let profile_snapshot = AccountSnapshot {
        context_slot: bootstrap_census.slot,
        accounts: vec![
            Some(rpc_account(
                bpf_loader_upgradeable::ID.to_bytes(),
                program_bytes,
                true,
            )),
            Some(rpc_account(
                bpf_loader_upgradeable::ID.to_bytes(),
                program_data,
                false,
            )),
            Some(bootstrap_census.config.clone()),
            Some(bootstrap_census.mint.clone()),
            Some(referral_vault.clone()),
        ],
    };
    let admitted_profile = prove_devnet_admission(
        &profile,
        native.genesis(),
        abi_digest(),
        b.deploy.slot,
        bootstrap_census.slot,
        &profile_snapshot,
    )
    .unwrap();
    let census = validate_census(
        &ProgramAccountSnapshot {
            context_slot: profile_snapshot.context_slot,
            accounts: vec![ProgramAccount {
                pubkey: b.config,
                account: bootstrap_census.config.clone(),
            }],
        },
        &b.mint,
        profile_snapshot.context_slot,
        100,
    )
    .unwrap();
    let census_bytes = census_bytes(&census);
    let census_digest = Sha256::digest(&census_bytes).into();
    let vault_snapshot = AccountSnapshot {
        context_slot: profile_snapshot.context_slot,
        accounts: vec![Some(referral_vault)],
    };
    let vault_bytes =
        encode_vault_snapshot(&vault_keys(&census).unwrap(), &vault_snapshot).unwrap();
    let mut declaration = archive::declaration(&native);
    declaration.abi_digest = abi_digest();
    declaration.census_digest = census_digest;
    let manifest = OriginManifest {
        version: 2,
        genesis: native.genesis(),
        program: b.program,
        usdc_mint: b.mint,
        abi_digest: abi_digest(),
        origin_slot: 0,
        origin_signature: None,
        proof: OriginProof::ExternalArchiveGenesis {
            public_genesis: PublicGenesisArtifact {
                path: "/tmp/fp005-native.public-genesis.bin".into(),
                raw_sha256: native.artifact_digest(),
                byte_length: public_genesis_bytes.len() as u64,
            },
            native_codec: "solana-genesis-config/3.0.0+bincode/1.3.3".into(),
            declaration: declaration.clone(),
            profile: profile.bindings().clone(),
        },
    };
    let binding = IndexBinding {
        genesis: native.genesis(),
        program: b.program,
        abi_digest: abi_digest(),
        manifest_digest: manifest_digest(&manifest),
    };
    let mut blocks = archive::chain(&native);
    for (_, block) in &mut blocks {
        for raw in block["transactions"].as_array_mut().unwrap() {
            raw["meta"]["logMessages"] = json!([]);
        }
    }
    let mut events = vec![];
    for (slot, block) in &blocks {
        for ordinal in 0..block["transactions"].as_array().unwrap().len() as u32 {
            let input = receipt_input(&binding, *slot, block, ordinal);
            events.extend(
                decode_receipt(&input.raw, &input.context)
                    .unwrap()
                    .events
                    .into_iter()
                    .map(|e| e.semantic),
            );
        }
    }
    let prefix = PrefixEvidence {
        genesis: native.genesis(),
        program: b.program,
        abi_digest: abi_digest(),
        local_elf_digest: None,
        origin_witness: None,
        census_slot: census.context_slot,
        census_complete: true,
        census_targets: census
            .targets
            .iter()
            .map(|target| match target {
                flashpoint_keeper::indexer::SemanticEventKey::Market { market, event_seq } => {
                    CensusTarget {
                        stream: StreamKey::Market(*market),
                        sequence: *event_seq,
                    }
                }
                flashpoint_keeper::indexer::SemanticEventKey::Subject {
                    subject,
                    subject_seq,
                } => CensusTarget {
                    stream: StreamKey::Subject(*subject),
                    sequence: *subject_seq,
                },
            })
            .collect(),
        events,
        unresolved_slots: vec![],
        blockers: vec![],
        scan_endpoint: true,
    };
    let frontier_declaration = ExternalOriginDeclaration {
        source_digest: declaration.source_contract_digest,
        runtime_digest: declaration.runtime_semantics_digest,
        elf_digest: profile.bindings().elf_digest,
        bootstrap_locators: [
            &b.program_create,
            &b.deploy,
            &b.mint_create,
            &b.mint_initialize,
        ]
        .into_iter()
        .chain(b.mint_issuance.iter())
        .chain([&b.mint_revoke, &b.config_initialize])
        .chain(
            b.config_transitions
                .iter()
                .map(|transition| &transition.locator),
        )
        .map(|l| {
            ExternalBootstrapLocator::new(
                l.signature,
                l.slot,
                l.blockhash,
                l.transaction_ordinal,
                l.outer_index,
                l.inner_ordinal,
            )
        })
        .collect(),
        pinned_slot: declaration.pinned_slot,
        pinned_block_hash: declaration.pinned_blockhash,
        census_digest,
    };
    ExternalOriginFixture {
        public_genesis_bytes,
        native,
        manifest,
        binding,
        profile,
        admitted_profile,
        profile_snapshot,
        bootstrap_census,
        census,
        census_bytes,
        census_digest,
        vault_snapshot,
        vault_bytes,
        blocks,
        prefix,
        frontier_declaration,
    }
}

impl ExternalOriginFixture {
    pub fn retained_receipt(&self, slot: u64, ordinal: u32) -> ReceiptInput {
        let block = &self.blocks.iter().find(|(s, _)| *s == slot).unwrap().1;
        receipt_input(&self.binding, slot, block, ordinal)
    }
    pub fn scan(&self, store: &mut Store) -> ExternalOriginScan {
        store.migrate_index(&self.binding).unwrap();
        let prefix = store.index_snapshot().unwrap();
        let tracking = |external_frontier, receipts| IndexBatch {
            cursor: prefix.cursor.clone(),
            watermark: prefix.watermark,
            coverage: prefix.coverage.clone(),
            census: prefix.census.clone(),
            vaults: prefix.vaults.clone(),
            external_frontier,
            receipts,
            ..IndexBatch::default()
        };
        let start = ExternalOriginFrontier::start(
            &self.binding,
            self.frontier_declaration.clone(),
            &self.native,
            &prefix,
        )
        .unwrap();
        store
            .commit_index_batch(&self.binding, &tracking(Some(start), vec![]))
            .unwrap();
        let mut bridge =
            ExternalArchiveBridge::from_manifest(&self.manifest, self.native.clone()).unwrap();
        loop {
            let ready = bridge.advance_genesis().unwrap();
            let frontier = store
                .external_origin_frontier(&self.binding)
                .unwrap()
                .unwrap();
            let update = frontier.observe_genesis(&bridge).unwrap();
            store
                .commit_index_batch(&self.binding, &tracking(Some(update), vec![]))
                .unwrap();
            if ready {
                break;
            }
        }
        let mut handles = vec![];
        let mut receipts = vec![];
        let mut chunks = vec![];
        for (slot, block) in &self.blocks {
            loop {
                let progress = bridge
                    .advance_tick(&[ExternalBlockInput {
                        slot: *slot,
                        value: block,
                    }])
                    .unwrap();
                let incoming: Vec<_> = progress
                    .transactions
                    .iter()
                    .map(|handle| {
                        let input = receipt_input(
                            &self.binding,
                            *slot,
                            block,
                            handle.location().transaction_ordinal,
                        );
                        handle.crossmatch_transaction(&input.raw).unwrap();
                        input
                    })
                    .collect();
                let frontier = store
                    .external_origin_frontier(&self.binding)
                    .unwrap()
                    .unwrap();
                let update = frontier.observe_blocks(&progress.chunks).unwrap();
                store
                    .commit_index_batch(&self.binding, &tracking(Some(update), incoming.clone()))
                    .unwrap();
                handles.extend(progress.transactions);
                receipts.extend(incoming);
                chunks.extend(progress.chunks);
                if progress.completed_blocks == 1 {
                    break;
                }
            }
        }
        handles.sort_by_key(|h| (h.location().slot, h.location().transaction_ordinal));
        receipts.sort_by_key(|r| (r.context.slot, r.block_ordinal));
        let history = bridge
            .finish_bootstrap(handles.clone(), &self.bootstrap_census)
            .unwrap();
        let frontier = store
            .external_origin_frontier(&self.binding)
            .unwrap()
            .unwrap();
        ExternalOriginScan {
            history,
            handles,
            receipts,
            chunks,
            frontier,
        }
    }
}

pub mod bootstrap {
    use super::*;
    use anchor_lang::{
        prelude::Pubkey,
        solana_program::{
            bpf_loader_upgradeable, instruction::Instruction, program_option::COption,
            program_pack::Pack, system_instruction,
        },
        AccountSerialize, InstructionData, ToAccountMetas,
    };
    use anchor_spl::token::spl_token::{instruction as token_ix, state::Mint};
    use flashpoint_keeper::{
        indexer::transaction::{
            CanonicalInstruction, EventCpi, ResolvedAccount, TransactionReceipt, TransactionVersion,
        },
        rpc::RpcAccount,
    };

    pub fn key(n: u8) -> Pubkey {
        Pubkey::new_from_array([n; 32])
    }
    pub fn roles(n: u8) -> BootstrapConfig {
        BootstrapConfig {
            admin: key(n).to_bytes(),
            creator: key(n + 1).to_bytes(),
            resolver: key(n + 2).to_bytes(),
            pauser: key(n + 3).to_bytes(),
            treasury: key(n + 4).to_bytes(),
        }
    }
    pub fn location(
        n: u8,
        slot: u64,
        transaction_ordinal: u32,
        outer_index: u16,
    ) -> BootstrapLocator {
        BootstrapLocator {
            signature: [n; 64],
            slot,
            blockhash: [slot as u8; 32],
            transaction_ordinal,
            outer_index,
            inner_ordinal: None,
        }
    }
    pub fn bindings() -> ExternalBootstrapBindings {
        let program = market_client::ID;
        ExternalBootstrapBindings {
            program: program.to_bytes(),
            program_data: bpf_loader_upgradeable::get_program_data_address(&program).to_bytes(),
            config: Pubkey::find_program_address(&[b"config"], &program)
                .0
                .to_bytes(),
            referral_vault: Pubkey::find_program_address(&[b"ref_vault"], &program)
                .0
                .to_bytes(),
            buffer: key(31).to_bytes(),
            upgrade_authority: key(32).to_bytes(),
            mint: key(33).to_bytes(),
            mint_authority: key(34).to_bytes(),
            elf_byte_length: 128,
            initial_config: roles(40),
            final_config: roles(40),
            program_create: location(1, 10, 0, 0),
            deploy: location(1, 10, 0, 1),
            mint_create: location(2, 11, 0, 0),
            mint_initialize: location(2, 11, 0, 1),
            mint_issuance: vec![location(3, 11, 1, 0)],
            mint_revoke: location(4, 11, 2, 0),
            config_initialize: location(5, 12, 0, 0),
            config_transitions: vec![],
        }
    }
    pub fn config_instruction(
        b: &ExternalBootstrapBindings,
        set: bool,
        c: &BootstrapConfig,
    ) -> Instruction {
        let program = market_client::ID;
        let event_authority = Pubkey::find_program_address(&[b"__event_authority"], &program).0;
        let data = if set {
            market_client::instruction::SetAuthorities {
                args: market_client::SetAuthoritiesArgs {
                    admin: Pubkey::new_from_array(c.admin),
                    creator_authority: Pubkey::new_from_array(c.creator),
                    resolver_authority: Pubkey::new_from_array(c.resolver),
                    pauser_authority: Pubkey::new_from_array(c.pauser),
                },
            }
            .data()
        } else {
            market_client::instruction::InitConfig {
                authorities: market_client::InitAuthorities {
                    admin: Pubkey::new_from_array(c.admin),
                    creator_authority: Pubkey::new_from_array(c.creator),
                    resolver_authority: Pubkey::new_from_array(c.resolver),
                    pauser_authority: Pubkey::new_from_array(c.pauser),
                },
            }
            .data()
        };
        let accounts = if set {
            let mut accounts = market_client::accounts::SetAuthorities {
                config: Pubkey::new_from_array(b.config),
                admin: Pubkey::new_from_array(b.initial_config.admin),
                new_admin: Pubkey::new_from_array(c.admin),
                treasury_destination: Pubkey::new_from_array(c.treasury),
                token_program: anchor_spl::token::ID,
                event_authority,
                program,
            }
            .to_account_metas(None);
            if c.admin != b.initial_config.admin {
                accounts[2].is_signer = true;
            }
            accounts
        } else {
            market_client::accounts::InitConfig {
                config: Pubkey::new_from_array(b.config),
                referral_vault: Pubkey::new_from_array(b.referral_vault),
                payer: key(30),
                upgrade_authority: Pubkey::new_from_array(b.upgrade_authority),
                program_data: Pubkey::new_from_array(b.program_data),
                usdc_mint: Pubkey::new_from_array(b.mint),
                treasury_destination: Pubkey::new_from_array(c.treasury),
                token_program: anchor_spl::token::ID,
                system_program: anchor_lang::solana_program::system_program::ID,
                event_authority,
                program,
            }
            .to_account_metas(None)
        };
        Instruction {
            program_id: program,
            accounts,
            data,
        }
    }
    pub fn receipt(slot: u64, instructions: Vec<Instruction>) -> TransactionReceipt {
        let mut account_keys: Vec<ResolvedAccount> = vec![];
        let mut frames = vec![];
        for (outer, ix) in instructions.into_iter().enumerate() {
            let mut intern = |pubkey: [u8; 32], signer: bool, writable: bool| -> u8 {
                if let Some(i) = account_keys.iter().position(|k| k.pubkey == pubkey) {
                    account_keys[i].is_signer |= signer;
                    account_keys[i].is_writable |= writable;
                    i as u8
                } else {
                    account_keys.push(ResolvedAccount {
                        pubkey,
                        is_signer: signer,
                        is_writable: writable,
                    });
                    (account_keys.len() - 1) as u8
                }
            };
            let program_index = intern(ix.program_id.to_bytes(), false, false);
            let account_indices = ix
                .accounts
                .into_iter()
                .map(|m| intern(m.pubkey.to_bytes(), m.is_signer, m.is_writable))
                .collect();
            frames.push(CanonicalInstruction {
                outer_index: outer as u16,
                inner_ordinal: None,
                program_index,
                account_indices,
                data: ix.data,
                stack_height: 1,
                ancestors: vec![],
            });
        }
        TransactionReceipt {
            version: TransactionVersion::Legacy,
            slot,
            block_time: Some(1),
            recent_blockhash: [8; 32],
            success: true,
            events: vec![],
            static_account_count: account_keys.len(),
            account_keys,
            instructions: frames,
        }
    }
    pub fn add_inner(r: &mut TransactionReceipt, outer_index: u16, ix: Instruction) {
        use flashpoint_keeper::indexer::transaction::InstructionPosition;
        let inner_ordinal = r
            .instructions
            .iter()
            .filter(|i| i.outer_index == outer_index && i.inner_ordinal.is_some())
            .count() as u16;
        let mut intern = |pubkey: [u8; 32], signer: bool, writable: bool| -> u8 {
            if let Some(i) = r.account_keys.iter().position(|k| k.pubkey == pubkey) {
                r.account_keys[i].is_signer |= signer;
                r.account_keys[i].is_writable |= writable;
                i as u8
            } else {
                r.account_keys.push(ResolvedAccount {
                    pubkey,
                    is_signer: signer,
                    is_writable: writable,
                });
                (r.account_keys.len() - 1) as u8
            }
        };
        let program_index = intern(ix.program_id.to_bytes(), false, false);
        // Inner native metas cannot add message signer authority. The frozen
        // parent runtime supplies PDA invoke_signed privileges independently.
        let account_indices = ix
            .accounts
            .into_iter()
            .map(|m| intern(m.pubkey.to_bytes(), false, m.is_writable))
            .collect();
        r.instructions.push(CanonicalInstruction {
            outer_index,
            inner_ordinal: Some(inner_ordinal),
            program_index,
            account_indices,
            data: ix.data,
            stack_height: 2,
            ancestors: vec![InstructionPosition {
                outer_index,
                inner_ordinal: None,
            }],
        });
        r.static_account_count = r.account_keys.len();
    }
    pub fn add_config_event(r: &mut TransactionReceipt, b: &ExternalBootstrapBindings, seq: u64) {
        use anchor_lang::{AnchorSerialize, Discriminator};
        let mut data = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
        data.extend(market_client::events::ConfigChanged::DISCRIMINATOR);
        market_client::events::ConfigChanged {
            envelope: market_client::events::GlobalEnvelope {
                schema_version: 1,
                subject: Pubkey::new_from_array(b.config),
                subject_seq: seq,
                slot: r.slot,
                unix_ts: 1,
            },
        }
        .serialize(&mut data)
        .unwrap();
        let ordinal = r
            .instructions
            .iter()
            .filter(|i| i.inner_ordinal.is_some())
            .count() as u16;
        let event_authority =
            Pubkey::find_program_address(&[b"__event_authority"], &market_client::ID).0;
        add_inner(
            r,
            0,
            Instruction {
                program_id: market_client::ID,
                accounts: vec![
                    anchor_lang::solana_program::instruction::AccountMeta::new_readonly(
                        event_authority,
                        false,
                    ),
                ],
                data: data.clone(),
            },
        );
        r.events.push(EventCpi {
            outer_index: 0,
            inner_ordinal: ordinal,
            data,
        });
    }
    pub fn observations(
        b: &ExternalBootstrapBindings,
    ) -> Vec<(BootstrapTransaction, TransactionReceipt)> {
        let deploy = bpf_loader_upgradeable::deploy_with_max_program_len(
            &key(30),
            &market_client::ID,
            &Pubkey::new_from_array(b.buffer),
            &Pubkey::new_from_array(b.upgrade_authority),
            1,
            b.elf_byte_length as usize,
        )
        .unwrap();
        let mut deploy_receipt = receipt(10, deploy);
        let mut program_data_create = system_instruction::create_account(
            &key(30),
            &Pubkey::new_from_array(b.program_data),
            1,
            45 + b.elf_byte_length,
            &bpf_loader_upgradeable::ID,
        );
        program_data_create.accounts.push(
            anchor_lang::solana_program::instruction::AccountMeta::new(
                Pubkey::new_from_array(b.buffer),
                false,
            ),
        );
        add_inner(&mut deploy_receipt, 1, program_data_create);
        let mut config = receipt(12, vec![config_instruction(b, false, &b.initial_config)]);
        add_inner(
            &mut config,
            0,
            system_instruction::create_account(
                &key(30),
                &Pubkey::new_from_array(b.config),
                1,
                8 + <market_client::state::Config as anchor_lang::Space>::INIT_SPACE as u64,
                &market_client::ID,
            ),
        );
        add_inner(
            &mut config,
            0,
            system_instruction::create_account(
                &key(30),
                &Pubkey::new_from_array(b.referral_vault),
                1,
                165,
                &anchor_spl::token::ID,
            ),
        );
        let vault_text = bs58::encode(b.referral_vault).into_string();
        let config_text = bs58::encode(b.config).into_string();
        let mint_text = bs58::encode(b.mint).into_string();
        add_inner(
            &mut config,
            0,
            token_ix::initialize_account3(
                &anchor_spl::token::ID,
                &vault_text.parse().unwrap(),
                &mint_text.parse().unwrap(),
                &config_text.parse().unwrap(),
            )
            .unwrap(),
        );
        add_config_event(&mut config, b, 1);
        let mint_text = bs58::encode(b.mint).into_string();
        let authority_text = bs58::encode(b.mint_authority).into_string();
        let destination_text = bs58::encode(key(35).to_bytes()).into_string();
        vec![
            (
                BootstrapTransaction::from_locator(&b.deploy),
                deploy_receipt,
            ),
            (
                BootstrapTransaction::from_locator(&b.mint_create),
                receipt(
                    11,
                    vec![
                        system_instruction::create_account(
                            &key(30),
                            &Pubkey::new_from_array(b.mint),
                            1,
                            82,
                            &anchor_spl::token::ID,
                        ),
                        token_ix::initialize_mint2(
                            &anchor_spl::token::ID,
                            &mint_text.parse().unwrap(),
                            &authority_text.parse().unwrap(),
                            None,
                            6,
                        )
                        .unwrap(),
                    ],
                ),
            ),
            (
                BootstrapTransaction::from_locator(&b.mint_issuance[0]),
                receipt(
                    11,
                    vec![token_ix::mint_to(
                        &anchor_spl::token::ID,
                        &mint_text.parse().unwrap(),
                        &destination_text.parse().unwrap(),
                        &authority_text.parse().unwrap(),
                        &[],
                        1_000_000_000,
                    )
                    .unwrap()],
                ),
            ),
            (
                BootstrapTransaction::from_locator(&b.mint_revoke),
                receipt(
                    11,
                    vec![token_ix::set_authority(
                        &anchor_spl::token::ID,
                        &mint_text.parse().unwrap(),
                        None,
                        token_ix::AuthorityType::MintTokens,
                        &authority_text.parse().unwrap(),
                        &[],
                    )
                    .unwrap()],
                ),
            ),
            (
                BootstrapTransaction::from_locator(&b.config_initialize),
                config,
            ),
        ]
    }
    pub fn snapshot(b: &ExternalBootstrapBindings) -> BootstrapCensus {
        use anchor_lang::Space;
        let (config_key, bump) = Pubkey::find_program_address(&[b"config"], &market_client::ID);
        let referral_bump = Pubkey::find_program_address(&[b"ref_vault"], &market_client::ID).1;
        let c = &b.final_config;
        let config = market_client::state::Config {
            version: 1,
            bump,
            admin: Pubkey::new_from_array(c.admin),
            creator_authority: Pubkey::new_from_array(c.creator),
            resolver_authority: Pubkey::new_from_array(c.resolver),
            pauser_authority: Pubkey::new_from_array(c.pauser),
            treasury_destination: Pubkey::new_from_array(c.treasury),
            usdc_mint: Pubkey::new_from_array(b.mint),
            referral_vault: Pubkey::new_from_array(b.referral_vault),
            referral_vault_bump: referral_bump,
            seq: 1 + b.config_transitions.len() as u64,
            ..Default::default()
        };
        let mut data = vec![];
        config.try_serialize(&mut data).unwrap();
        assert_eq!(data.len(), 8 + market_client::state::Config::INIT_SPACE);
        let mut mint_data = vec![0; Mint::LEN];
        Mint::pack(
            Mint {
                mint_authority: COption::None,
                supply: 1_000_000_000,
                decimals: 6,
                is_initialized: true,
                freeze_authority: COption::None,
            },
            &mut mint_data,
        )
        .unwrap();
        BootstrapCensus {
            slot: 20,
            config_key: config_key.to_bytes(),
            mint_key: b.mint,
            config: RpcAccount {
                owner: b.program,
                data,
                executable: false,
                lamports: 1,
                rent_epoch: 0,
                space: None,
            },
            mint: RpcAccount {
                owner: anchor_spl::token::ID.to_bytes(),
                data: mint_data,
                executable: false,
                lamports: 1,
                rent_epoch: 0,
                space: Some(82),
            },
        }
    }
    pub fn fold(
        b: &ExternalBootstrapBindings,
        observations: &[(BootstrapTransaction, TransactionReceipt)],
        census: &BootstrapCensus,
    ) -> Result<VerifiedExternalBootstrap, BootstrapError> {
        let mut f = ExternalBootstrapFold::new(b.clone())?;
        for (location, r) in observations {
            f.observe_transaction(location, r)?;
        }
        f.finish(census)
    }
}

pub mod archive {
    use super::bootstrap as external_bootstrap;
    use super::*;
    use flashpoint_keeper::indexer::origin_artifact::{
        verify_external_genesis, VerifiedExternalGenesis,
    };
    use flashpoint_keeper::indexer::transaction::{CanonicalInstruction, TransactionReceipt};
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};
    use solana_genesis_config::GenesisConfig;

    pub fn b(bytes: &[u8]) -> String {
        bs58::encode(bytes).into_string()
    }
    pub fn public_genesis_bytes() -> Vec<u8> {
        let mut g = GenesisConfig::default();
        g.creation_time = 1700000000;
        g.ticks_per_slot = 4;
        g.poh_config.hashes_per_tick = None;
        bincode::serialize(&g).unwrap()
    }
    pub fn native() -> VerifiedExternalGenesis {
        let bytes = public_genesis_bytes();
        let g: GenesisConfig = bincode::deserialize(&bytes).unwrap();
        verify_external_genesis(
            &bytes,
            Sha256::digest(&bytes).into(),
            g.hash().to_bytes(),
            market_client::ID.to_bytes(),
        )
        .unwrap()
    }
    pub fn declaration(g: &VerifiedExternalGenesis) -> ExternalArchiveDeclaration {
        ExternalArchiveDeclaration {
            genesis: g.genesis(),
            program: g.program(),
            native_artifact_digest: g.artifact_digest(),
            abi_digest: [2; 32],
            source_contract_digest: [3; 32],
            runtime_semantics_digest: [4; 32],
            pinned_slot: 20,
            pinned_blockhash: [20; 32],
            census_digest: [5; 32],
            bootstrap: external_bootstrap::bindings(),
        }
    }
    pub fn raw(t: &BootstrapTransaction, receipt: &TransactionReceipt) -> Value {
        // Instruction-only bootstrap fixtures do not include the transaction
        // fee payer. Native messages always have a writable signer payer.
        let mut fixture = receipt.clone();
        let payer = [30; 32];
        if let Some(key) = fixture
            .account_keys
            .iter_mut()
            .find(|key| key.pubkey == payer)
        {
            key.is_signer = true;
            key.is_writable = true;
        } else {
            fixture
                .account_keys
                .push(flashpoint_keeper::indexer::transaction::ResolvedAccount {
                    pubkey: payer,
                    is_signer: true,
                    is_writable: true,
                });
        }
        let r = &fixture;
        let mut order: Vec<usize> = (0..r.account_keys.len()).collect();
        order.sort_by_key(|n| {
            match (r.account_keys[*n].is_signer, r.account_keys[*n].is_writable) {
                (true, true) => 0,
                (true, false) => 1,
                (false, true) => 2,
                (false, false) => 3,
            }
        });
        let remap = |n: u8| order.iter().position(|old| *old == usize::from(n)).unwrap();
        let frame = |i: &CanonicalInstruction| {
            json!({"programIdIndex":remap(i.program_index),
            "accounts":i.account_indices.iter().map(|n|remap(*n)).collect::<Vec<_>>(),
            "data":b(&i.data),"stackHeight":i.stack_height})
        };
        let signed = order
            .iter()
            .filter(|n| r.account_keys[**n].is_signer)
            .count();
        assert!(signed > 0);
        let mut signatures = vec![b(&t.signature)];
        for n in 1..signed {
            let mut signature = t.signature;
            signature[0] ^= n as u8;
            signatures.push(b(&signature));
        }
        let inner: Vec<Value> = r
            .instructions
            .iter()
            .filter(|i| i.inner_ordinal.is_none())
            .filter_map(|i| {
                let frames: Vec<Value> = r
                    .instructions
                    .iter()
                    .filter(|f| f.outer_index == i.outer_index && f.inner_ordinal.is_some())
                    .map(&frame)
                    .collect();
                (!frames.is_empty()).then(|| json!({"index":i.outer_index,"instructions":frames}))
            })
            .collect();
        json!({"version":"legacy","transaction":{"signatures":signatures,"message":{
            "header":{"numRequiredSignatures":signed,
            "numReadonlySignedAccounts":order.iter().filter(|n|r.account_keys[**n].is_signer && !r.account_keys[**n].is_writable).count(),
            "numReadonlyUnsignedAccounts":order.iter().filter(|n|!r.account_keys[**n].is_signer && !r.account_keys[**n].is_writable).count()},
            "accountKeys":order.iter().map(|n|b(&r.account_keys[*n].pubkey)).collect::<Vec<_>>(),
            "recentBlockhash":b(&r.recent_blockhash),
            "instructions":r.instructions.iter().filter(|i|i.inner_ordinal.is_none()).map(&frame).collect::<Vec<_>>() }},
            "meta":{"err":if r.success {Value::Null} else {json!({"InstructionError":[0,"Custom"]})},"innerInstructions":inner}})
    }
    pub fn block(slot: u64, parent: u64, previous: [u8; 32], transactions: Vec<Value>) -> Value {
        json!({"blockhash":b(&[slot as u8;32]),"previousBlockhash":b(&previous),"parentSlot":parent,
            "blockTime":null,"blockHeight":slot,"transactions":transactions,"rewards":[]})
    }
    pub fn chain(g: &VerifiedExternalGenesis) -> Vec<(u64, Value)> {
        let bnd = external_bootstrap::bindings();
        let observed = external_bootstrap::observations(&bnd);
        [20, 12, 11, 10, 9]
            .into_iter()
            .enumerate()
            .map(|(n, slot)| {
                let parent = [12, 11, 10, 9, 0][n];
                (
                    slot,
                    block(
                        slot,
                        parent,
                        if parent == 0 {
                            g.genesis()
                        } else {
                            [parent as u8; 32]
                        },
                        observed
                            .iter()
                            .filter(|(t, _)| t.slot == slot)
                            .map(|(t, r)| raw(t, r))
                            .collect(),
                    ),
                )
            })
            .collect()
    }
    pub fn ready(g: VerifiedExternalGenesis) -> ExternalArchiveBridge {
        let mut scan = ExternalArchiveBridge::new(declaration(&g), g).unwrap();
        assert!(scan.advance_genesis().unwrap());
        scan
    }
    pub fn complete(
        scan: &mut ExternalArchiveBridge,
        blocks: &[(u64, Value)],
    ) -> Vec<CanonicalArchiveTransaction> {
        let mut retained = vec![];
        for (slot, value) in blocks {
            loop {
                let progress = scan
                    .advance_tick(&[ExternalBlockInput { slot: *slot, value }])
                    .unwrap();
                retained.extend(progress.transactions);
                if progress.completed_blocks == 1 {
                    break;
                }
            }
        }
        retained.sort_by_key(|r| (r.location().slot, r.location().transaction_ordinal));
        retained
    }
}

/// Literal loopback corpus server; it reuses the native fixture above and the
/// sole production RPC decoder. No external transport or source admission.
pub struct ExternalRpcCorpus {
    pub fixture: ExternalOriginFixture,
    pub url: String,
    pub state: std::sync::Arc<std::sync::Mutex<CorpusState>>,
    dir: std::path::PathBuf,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    task: Option<std::thread::JoinHandle<()>>,
}
pub struct CorpusState {
    pub blocks: Vec<(u64, Value)>,
    pub bank: u64,
    pub mode: String,
    pub requests: Vec<Value>,
}
impl ExternalRpcCorpus {
    pub fn new() -> Self {
        Self::with_hashes(None)
    }
    pub fn with_hashes(hashes_per_tick: Option<u64>) -> Self {
        use std::sync::{
            atomic::{AtomicBool, AtomicU64, Ordering},
            Arc, Mutex,
        };
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "fp005-external-corpus-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        let mut fixture = fixture();
        if hashes_per_tick.is_some() {
            let mut genesis: solana_genesis_config::GenesisConfig =
                bincode::deserialize(&fixture.public_genesis_bytes).unwrap();
            genesis.poh_config.hashes_per_tick = hashes_per_tick;
            fixture.public_genesis_bytes = bincode::serialize(&genesis).unwrap();
            fixture.native = flashpoint_keeper::indexer::origin_artifact::verify_external_genesis(
                &fixture.public_genesis_bytes,
                Sha256::digest(&fixture.public_genesis_bytes).into(),
                genesis.hash().to_bytes(),
                market_client::ID.to_bytes(),
            )
            .unwrap();
            let mut profile = fixture.profile.bindings().clone();
            profile.genesis = fixture.native.genesis();
            fixture.profile = DevnetProfile::new(profile.clone()).unwrap();
            fixture.manifest.genesis = fixture.native.genesis();
            if let OriginProof::ExternalArchiveGenesis {
                public_genesis,
                declaration,
                profile: expected,
                ..
            } = &mut fixture.manifest.proof
            {
                public_genesis.raw_sha256 = fixture.native.artifact_digest();
                public_genesis.byte_length = fixture.public_genesis_bytes.len() as u64;
                declaration.genesis = fixture.native.genesis();
                declaration.native_artifact_digest = fixture.native.artifact_digest();
                *expected = profile;
            }
            fixture.binding.genesis = fixture.native.genesis();
            fixture.binding.manifest_digest = manifest_digest(&fixture.manifest);
            let mut native = fixture.native.clone();
            let mut cursor = native.begin_slot_zero();
            let anchor = loop {
                if let Some(anchor) = native.advance_slot_zero(&mut cursor).unwrap() {
                    break anchor;
                }
            };
            fixture.blocks.last_mut().unwrap().1["previousBlockhash"] = json!(archive::b(&anchor));
        }
        let public = dir.join("native.public-genesis.bin");
        std::fs::write(&public, &fixture.public_genesis_bytes).unwrap();
        if let OriginProof::ExternalArchiveGenesis { public_genesis, .. } =
            &mut fixture.manifest.proof
        {
            public_genesis.path = public;
        }
        fixture.binding.manifest_digest = manifest_digest(&fixture.manifest);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(CorpusState {
            blocks: fixture.blocks.clone(),
            bank: 20,
            mode: String::new(),
            requests: vec![],
        }));
        let remote = Arc::clone(&state);
        let stop = Arc::new(AtomicBool::new(false));
        let halt = Arc::clone(&stop);
        let genesis = fixture.native.genesis();
        let profile_keys = fixture.profile.account_keys();
        let profile_accounts = fixture.profile_snapshot.accounts.clone();
        let census = fixture.census.clone();
        let vault_keys = vault_keys(&census).unwrap();
        let vault_accounts = fixture.vault_snapshot.accounts.clone();
        let task = std::thread::spawn(move || {
            use std::io::{BufRead, Read, Write};
            while !halt.load(Ordering::Relaxed) {
                let (mut stream, _) = match listener.accept() {
                    Ok(v) => v,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                        continue;
                    }
                    Err(e) => panic!("{e}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(std::time::Duration::from_secs(2)))
                    .unwrap();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(n) = line
                        .strip_prefix("Content-Length: ")
                        .or_else(|| line.strip_prefix("content-length: "))
                    {
                        length = n.trim().parse::<usize>().unwrap();
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut bytes = vec![0; length];
                reader.read_exact(&mut bytes).unwrap();
                let q: Value = serde_json::from_slice(&bytes).unwrap();
                let mut state = remote.lock().unwrap();
                state.requests.push(q.clone());
                let account = |row: &RpcAccount| {
                    use base64::{engine::general_purpose::STANDARD, Engine};
                    let mut value = json!({"owner":archive::b(&row.owner),"data":[STANDARD.encode(&row.data),"base64"],
                        "executable":row.executable,"lamports":row.lamports,"rentEpoch":row.rent_epoch});
                    if let Some(space) = row.space {
                        value["space"] = json!(space);
                    }
                    value
                };
                let result = match q["method"].as_str().unwrap() {
                    "getGenesisHash" => json!(archive::b(&if state.mode == "genesis" {
                        [255; 32]
                    } else {
                        genesis
                    })),
                    "getBlock" => {
                        let slot = q["params"][0].as_u64().unwrap();
                        if state.mode == "pruned" {
                            Value::Null
                        } else {
                            state
                                .blocks
                                .iter()
                                .find(|(s, _)| *s == slot)
                                .map(|(_, b)| b.clone())
                                .unwrap_or(Value::Null)
                        }
                    }
                    "getTransaction" => {
                        if state.mode == "missing_receipt" {
                            Value::Null
                        } else {
                            state
                                .blocks
                                .iter()
                                .find_map(|(slot, block)| {
                                    block["transactions"]
                                        .as_array()
                                        .unwrap()
                                        .iter()
                                        .find(|r| {
                                            r["transaction"]["signatures"][0] == q["params"][0]
                                        })
                                        .map(|r| {
                                            let mut raw = r.clone();
                                            raw["slot"] = json!(slot);
                                            raw["blockTime"] = block["blockTime"].clone();
                                            if state.mode == "receipt_drift" {
                                                raw["blockTime"] = json!(3);
                                            }
                                            raw
                                        })
                                })
                                .unwrap_or(Value::Null)
                        }
                    }
                    "getProgramAccounts" => {
                        let value = json!({"context":{"slot":state.bank},"value":
                            if state.mode == "empty_census" {vec![]} else {census.accounts.iter().map(|r|
                                json!({"pubkey":archive::b(&r.pubkey),"account":account(&r.account)})).collect::<Vec<_>>()} });
                        match state.mode.as_str() {
                            "genesis_after_trailing_census" => {
                                state.mode = "genesis_after_next_census".into();
                            }
                            "genesis_after_next_census" => state.mode = "genesis".into(),
                            _ => {}
                        }
                        value
                    }
                    "getMultipleAccounts" => {
                        let values = q["params"][0]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|key| {
                                let key = bs58::decode(key.as_str().unwrap()).into_vec().unwrap();
                                let row = profile_keys
                                    .iter()
                                    .position(|k| k.as_slice() == key)
                                    .and_then(|n| profile_accounts[n].as_ref())
                                    .or_else(|| {
                                        census
                                            .accounts
                                            .iter()
                                            .find(|r| r.pubkey.as_slice() == key)
                                            .map(|r| &r.account)
                                    })
                                    .or_else(|| {
                                        vault_keys
                                            .iter()
                                            .position(|k| k.as_slice() == key)
                                            .and_then(|n| vault_accounts[n].as_ref())
                                    });
                                let mut value = row.map(account).unwrap_or(Value::Null);
                                if state.mode == "elf_drift" && key == profile_keys[1] {
                                    use base64::{engine::general_purpose::STANDARD, Engine};
                                    let mut data = STANDARD
                                        .decode(value["data"][0].as_str().unwrap())
                                        .unwrap();
                                    data[50] ^= 1;
                                    value["data"][0] = json!(STANDARD.encode(data));
                                }
                                if state.mode == "conservation"
                                    && q["params"][0].as_array().unwrap().len() != 5
                                    && vault_keys.iter().any(|k| k.as_slice() == key)
                                {
                                    use base64::{engine::general_purpose::STANDARD, Engine};
                                    let mut data = STANDARD
                                        .decode(value["data"][0].as_str().unwrap())
                                        .unwrap();
                                    data[32..64].copy_from_slice(&[99u8; 32]);
                                    value["data"][0] = json!(STANDARD.encode(data));
                                }
                                value
                            })
                            .collect::<Vec<_>>();
                        let profile_request = q["params"][0]
                            == json!(profile_keys
                                .iter()
                                .map(|key| archive::b(key))
                                .collect::<Vec<_>>());
                        if state.mode == "genesis_after_profile"
                            || (state.mode == "genesis_after_joint_accounts" && !profile_request)
                        {
                            state.mode = "genesis".into();
                        }
                        json!({"context":{"slot":state.bank},"value":values})
                    }
                    method => panic!("external preparation called unexpected {method}"),
                };
                let body = json!({"jsonrpc":"2.0","id":q["id"],"result":result}).to_string();
                drop(state);
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
            }
        });
        Self {
            fixture,
            url,
            state,
            dir,
            stop,
            task: Some(task),
        }
    }
    pub fn write_manifest(&self, path: &std::path::Path) {
        let OriginProof::ExternalArchiveGenesis {
            public_genesis,
            native_codec,
            declaration: d,
            profile: p,
        } = &self.fixture.manifest.proof
        else {
            unreachable!()
        };
        let hex = |v: &[u8]| v.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let config = |c: &BootstrapConfig| {
            json!({"admin":archive::b(&c.admin),"creator":archive::b(&c.creator),
            "resolver":archive::b(&c.resolver),"pauser":archive::b(&c.pauser),"treasury":archive::b(&c.treasury)})
        };
        let locator = |l: &BootstrapLocator| {
            json!({"signature":archive::b(&l.signature),"slot":l.slot.to_string(),
            "blockhash":archive::b(&l.blockhash),"transaction_ordinal":l.transaction_ordinal.to_string(),
            "outer_index":l.outer_index.to_string(),"inner_ordinal":l.inner_ordinal.map(|n|n.to_string())})
        };
        let b = &d.bootstrap;
        let wire = json!({"version":2,"genesis":archive::b(&self.fixture.manifest.genesis),"program":archive::b(&b.program),
            "usdc_mint":archive::b(&b.mint),"abi_digest":hex(&self.fixture.manifest.abi_digest),"origin_slot":"0","origin_signature":null,
            "proof":{"kind":"external_archive_genesis","public_genesis":{"schema":"flashpoint.public-genesis/v1",
                "path":public_genesis.path,"sha256":hex(&public_genesis.raw_sha256),"byte_length":public_genesis.byte_length.to_string(),"native_codec":native_codec},
                "expected":{"config":archive::b(&b.config),"program_data":archive::b(&b.program_data),"referral_vault":archive::b(&b.referral_vault),
                    "upgrade_authority":archive::b(&b.upgrade_authority),"elf_digest":hex(&p.elf_digest),"elf_byte_length":p.elf_byte_length.to_string(),"roles":config(&b.final_config)},
                "archive":{"source_contract_digest":hex(&d.source_contract_digest),"runtime_semantics_digest":hex(&d.runtime_semantics_digest),
                    "pinned_slot":d.pinned_slot.to_string(),"pinned_blockhash":archive::b(&d.pinned_blockhash),"census_digest":hex(&d.census_digest),
                    "bootstrap":{"buffer":archive::b(&b.buffer),"mint_authority":archive::b(&b.mint_authority),"initial_config":config(&b.initial_config),"final_config":config(&b.final_config),
                        "program_create":locator(&b.program_create),"deploy":locator(&b.deploy),"mint_create":locator(&b.mint_create),"mint_initialize":locator(&b.mint_initialize),
                        "mint_issuance":b.mint_issuance.iter().map(locator).collect::<Vec<_>>(),"mint_revoke":locator(&b.mint_revoke),"config_initialize":locator(&b.config_initialize),
                        "config_transitions":b.config_transitions.iter().map(|t|json!({"locator":locator(&t.locator),"post_config":config(&t.post_config)})).collect::<Vec<_>>()}}}});
        std::fs::write(path, serde_json::to_vec(&wire).unwrap()).unwrap();
        assert_eq!(
            flashpoint_keeper::indexer::run::read_manifest(path).unwrap(),
            self.fixture.manifest
        );
    }
    /// Add unrelated native-built transactions after the bootstrap positions.
    pub fn inflate_block(&self, slot: u64, count: usize) {
        let mut state = self.state.lock().unwrap();
        let block = &mut state.blocks.iter_mut().find(|(s, _)| *s == slot).unwrap().1;
        let entries = block["transactions"].as_array_mut().unwrap();
        for n in 0..count {
            let mut signature = [90; 64];
            signature[..8].copy_from_slice(&(n as u64).to_le_bytes());
            let location = BootstrapTransaction {
                signature,
                slot,
                blockhash: [slot as u8; 32],
                transaction_ordinal: entries.len() as u32,
            };
            let mut raw = archive::raw(&location, &bootstrap::receipt(slot, vec![]));
            raw["meta"]["logMessages"] = json!([]);
            entries.push(raw);
        }
    }
    pub fn db(&self) -> std::path::PathBuf {
        self.dir.join("keeper.sqlite")
    }
    pub fn open_runner(&self) -> flashpoint_keeper::indexer::run::Runner {
        use flashpoint_keeper::rpc::{LoopbackRpc, RpcLimits};
        flashpoint_keeper::indexer::run::Runner::open_external_observation(
            LoopbackRpc::new(
                &self.url,
                RpcLimits {
                    max_body_bytes: 8_388_608,
                    max_account_data_bytes: 1_048_576,
                    ..RpcLimits::default()
                },
            )
            .unwrap(),
            &self.db(),
            self.fixture.manifest.clone(),
        )
        .unwrap()
    }
}
impl Drop for ExternalRpcCorpus {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(task) = self.task.take() {
            let result = task.join();
            if !std::thread::panicking() {
                result.unwrap();
            }
        }
        for name in [
            "keeper.sqlite",
            "keeper.sqlite-journal",
            "keeper.sqlite-wal",
            "keeper.sqlite-shm",
            "keeper.sqlite.writer-lock",
            "native.public-genesis.bin",
        ] {
            let path = self.dir.join(name);
            if path.exists() {
                let _ = std::fs::remove_file(path);
            }
        }
        let _ = std::fs::remove_dir(&self.dir);
    }
}
