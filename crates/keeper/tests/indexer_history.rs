use flashpoint_keeper::indexer::history::*;
use flashpoint_keeper::indexer::SemanticEventKey;
use flashpoint_keeper::rpc::{AddressSignature, Commitment};
use proptest::prelude::*;
#[path = "common/external_origin.rs"]
mod external_origin_fixture;

mod shared_external_origin_fixture {
    use super::external_origin_fixture as fixture;
    use anchor_lang::{AccountDeserialize, AccountSerialize};
    use flashpoint_keeper::{
        indexer::{
            history::{evaluate_external_prefix, ExternalArchiveBridge},
            origin_artifact::verify_external_genesis,
            run::abi_digest,
            store::ExternalFrontierPhase,
        },
        reconcile::prove_devnet_admission,
        store::Store,
    };
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Scratch(std::path::PathBuf);
    impl Scratch {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!(
                "fp005-external-fixture-{}-{}.sqlite",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )))
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
            let _ = std::fs::remove_file(self.0.with_extension("sqlite.writer-lock"));
        }
    }

    #[test]
    fn shared_native_fixture_has_private_history_and_coherent_empty_market_census() {
        let f = fixture::fixture();
        assert_eq!(f.binding.abi_digest, abi_digest());
        assert_eq!(
            f.census_digest,
            <[u8; 32]>::from(Sha256::digest(&f.census_bytes))
        );
        assert_eq!(f.census.context_slot, 20);
        assert_eq!(f.profile_snapshot.context_slot, 20);
        assert_eq!(f.vault_snapshot.context_slot, 20);
        assert_eq!(f.admitted_profile.context_slot(), 20);
        let scratch = Scratch::new();
        let mut store = Store::open(&scratch.0).unwrap();
        let scan = f.scan(&mut store);
        assert_eq!(scan.history.produced_blocks(), 5);
        assert_eq!(scan.history.checked_transactions(), 5);
        assert_eq!(scan.handles.len(), 5);
        assert_eq!(scan.receipts.len(), 5);
        assert_eq!(scan.chunks.len(), 5);
        assert_eq!(scan.frontier.phase(), ExternalFrontierPhase::AwaitingProof);
        assert_eq!(scan.frontier.transactions_observed(), 5);
        assert_eq!(scan.frontier.relevant_receipts_observed(), 5);
        assert_eq!(
            evaluate_external_prefix(&scan.history, f.census_digest, &f.prefix),
            Ok(20)
        );
        for (handle, input) in scan.handles.iter().zip(&scan.receipts) {
            handle.crossmatch_transaction(&input.raw).unwrap();
            assert_eq!(input.block_ordinal, handle.location().transaction_ordinal);
            assert_eq!(input.context.context_slot, Some(20));
        }
        let snapshot = store.index_snapshot().unwrap();
        assert_eq!(snapshot.watermark, 0);
        assert!(snapshot.coverage.is_empty());
        assert!(snapshot.census.is_empty());
    }

    #[test]
    fn shared_fixture_changed_public_native_artifact_is_refused() {
        let f = fixture::fixture();
        let mut changed = f.public_genesis_bytes.clone();
        changed[0] ^= 1;
        assert!(verify_external_genesis(
            &changed,
            f.native.artifact_digest(),
            f.native.genesis(),
            f.native.program()
        )
        .is_err());
    }

    #[test]
    fn shared_fixture_handles_from_another_scan_cannot_seal() {
        let f = fixture::fixture();
        let scratch = Scratch::new();
        let mut store = Store::open(&scratch.0).unwrap();
        let scan = f.scan(&mut store);
        let mut other =
            ExternalArchiveBridge::from_manifest(&f.manifest, f.native.clone()).unwrap();
        assert!(other.advance_genesis().unwrap());
        fixture::archive::complete(&mut other, &f.blocks);
        assert!(other
            .finish_bootstrap(scan.handles, &f.bootstrap_census)
            .is_err());
    }

    #[test]
    fn shared_fixture_changed_census_and_current_bank_are_refused() {
        let f = fixture::fixture();
        let mut bridge =
            ExternalArchiveBridge::from_manifest(&f.manifest, f.native.clone()).unwrap();
        assert!(bridge.advance_genesis().unwrap());
        let handles = fixture::archive::complete(&mut bridge, &f.blocks);
        let mut census = f.bootstrap_census.clone();
        let mut config =
            market_client::state::Config::try_deserialize(&mut census.config.data.as_slice())
                .unwrap();
        config.seq += 1;
        census.config.data.clear();
        config.try_serialize(&mut census.config.data).unwrap();
        assert!(bridge.finish_bootstrap(handles, &census).is_err());
        let mut bank = f.profile_snapshot.clone();
        bank.accounts[4].as_mut().unwrap().owner = [0; 32];
        assert!(prove_devnet_admission(
            &f.profile,
            f.native.genesis(),
            abi_digest(),
            10,
            20,
            &bank
        )
        .is_err());
    }
}
fn sig(n: u8, slot: u64) -> AddressSignature {
    AddressSignature {
        signature: [n; 64],
        slot,
        err: None,
        block_time: None,
        confirmation_status: Some(Commitment::Finalized),
    }
}
fn origin() -> OriginManifest {
    OriginManifest {
        version: 1,
        genesis: [1; 32],
        program: [2; 32],
        usdc_mint: [10; 32],
        abi_digest: [3; 32],
        origin_slot: 0,
        origin_signature: None,
        proof: OriginProof::ControlledLocalGenesis {
            elf_digest: [4; 32],
            genesis_config_digest: [5; 32],
            initial_census_digest: [6; 32],
        },
    }
}
fn input() -> PrefixEvidence {
    PrefixEvidence {
        genesis: [1; 32],
        program: [2; 32],
        abi_digest: [3; 32],
        local_elf_digest: Some([4; 32]),
        origin_witness: Some(OriginWitness {
            genesis: [1; 32],
            program: [2; 32],
            abi_digest: [3; 32],
            elf_digest: [4; 32],
            slot: 0,
            signature: None,
            genesis_config_digest: [5; 32],
            initial_census_digest: [6; 32],
        }),
        census_slot: 10,
        census_complete: true,
        census_targets: vec![CensusTarget {
            stream: StreamKey::Market([7; 32]),
            sequence: 2,
        }],
        events: vec![
            SemanticEventKey::Market {
                market: [7; 32],
                event_seq: 1,
            },
            SemanticEventKey::Market {
                market: [7; 32],
                event_seq: 2,
            },
        ],
        unresolved_slots: vec![],
        blockers: vec![],
        scan_endpoint: true,
    }
}
#[test]
fn empty_page_without_origin_not_complete() {
    let mut e = input();
    e.origin_witness = None;
    assert!(evaluate_prefix(&origin(), &e).is_err());
}
#[test]
fn pruned_or_null_prefix_blocks_watermark() {
    for b in [
        HistoryBlocker::Pruned,
        HistoryBlocker::NullReceipt,
        HistoryBlocker::PageCap,
        HistoryBlocker::UnknownContext,
    ] {
        let mut e = input();
        e.blockers.push(b);
        assert!(evaluate_prefix(&origin(), &e).is_err());
    }
    let mut e = input();
    e.unresolved_slots.push(11);
    assert!(evaluate_prefix(&origin(), &e).is_err());
}
#[test]
fn whole_unknown_market_found_by_census() {
    let mut e = input();
    e.census_targets.push(CensusTarget {
        stream: StreamKey::Market([8; 32]),
        sequence: 1,
    });
    assert!(evaluate_prefix(&origin(), &e).is_err());
}
#[test]
fn complete_prefix_and_missing_middle_tail() {
    assert_eq!(evaluate_prefix(&origin(), &input()), Ok(10));
    for missing in [0, 1] {
        let mut e = input();
        e.events.remove(missing);
        assert!(evaluate_prefix(&origin(), &e).is_err());
    }
}
#[test]
fn origin_binding_and_external_unknown_refused() {
    let mut e = input();
    e.genesis = [9; 32];
    assert!(evaluate_prefix(&origin(), &e).is_err());
    let mut o = origin();
    o.proof = OriginProof::ExternalUnknown;
    assert!(evaluate_prefix(&o, &input()).is_err());
}
#[test]
fn same_slot_tails_kept() {
    let a = sig(2, 5);
    let request = PageRequest {
        mode: ScanMode::Incremental { anchor: a.clone() },
        before: None,
    };
    let p = plan_page(&request, &[sig(3, 5), a.clone(), sig(1, 5)]).unwrap();
    assert_eq!(p.discovered.len(), 3);
    assert_eq!(p.next_before, Some([2; 64]));
    assert_eq!(p.anchor_witness, Some(a));
    assert!(!p.scan_endpoint);
}
#[test]
fn missing_incremental_anchor_is_not_origin_scan() {
    let r = PageRequest {
        mode: ScanMode::Incremental { anchor: sig(2, 5) },
        before: None,
    };
    assert_eq!(plan_page(&r, &[]).unwrap().anchor_witness, None);
    assert!(plan_page(&r, &[]).unwrap().scan_endpoint);
}
#[test]
fn duplicate_page_noop_conflict_refused() {
    let r = PageRequest {
        mode: ScanMode::ScanToOrigin,
        before: None,
    };
    assert_eq!(
        plan_page(&r, &[sig(1, 5), sig(1, 5)])
            .unwrap()
            .discovered
            .len(),
        1
    );
    assert!(plan_page(&r, &[sig(1, 5), sig(1, 4)]).is_err());
}
fn event(seq: u64, ordinal: Option<u32>) -> CausalEvent {
    CausalEvent {
        key: SemanticEventKey::Market {
            market: [7; 32],
            event_seq: seq,
        },
        slot: 5,
        block_ordinal: ordinal,
        outer_index: 0,
        inner_ordinal: 0,
    }
}
#[test]
fn causal_block_ordinal_not_lexical_signature() {
    assert_eq!(
        causal_order(vec![event(2, Some(1)), event(1, Some(0))]).unwrap()[0].key,
        event(1, Some(0)).key
    );
    assert!(causal_order(vec![event(1, None)]).is_err());
}
proptest! { #![proptest_config(ProptestConfig { cases:256, failure_persistence:None, ..ProptestConfig::default() })]
#[test] fn replay_order_does_not_change_prefix(n in 1usize..80, reverse in any::<bool>()) { let mut e=input();e.census_targets[0].sequence=n as u64;e.events=(1..=n as u64).map(|event_seq|SemanticEventKey::Market {market:[7;32],event_seq}).collect();let dup=e.events.clone();e.events.extend(dup);if reverse {e.events.reverse();}prop_assert_eq!(evaluate_prefix(&origin(),&e),Ok(10)); }
#[test] fn every_gap_blocks_complete(n in 2usize..80, seed in any::<usize>()) { let mut e=input();e.census_targets[0].sequence=n as u64;e.events=(1..=n as u64).map(|event_seq|SemanticEventKey::Market {market:[7;32],event_seq}).collect();e.events.remove(seed%n);prop_assert!(evaluate_prefix(&origin(),&e).is_err()); }
#[test] fn block_order_is_permutation_invariant(n in 1usize..80) { let events=(0..n).rev().map(|i|event(i as u64+1,Some(i as u32))).collect();let sorted=causal_order(events).unwrap();prop_assert_eq!(sorted.iter().map(|x|x.key.clone()).collect::<Vec<_>>(),(0..n).map(|i|event(i as u64+1,Some(i as u32)).key).collect::<Vec<_>>()); }
}

#[test]
fn regression_minimal_single_event_replay_and_order() {
    let mut e = input();
    e.census_targets[0].sequence = 1;
    e.events.truncate(1);
    e.events.push(e.events[0].clone());
    assert_eq!(evaluate_prefix(&origin(), &e), Ok(10));
    assert_eq!(causal_order(vec![event(1, Some(0))]).unwrap().len(), 1);
}
#[test]
fn manifest_digest_binds_mint_and_origin() {
    let a = origin();
    let mut b = a.clone();
    b.usdc_mint = [11; 32];
    assert_ne!(manifest_digest(&a), manifest_digest(&b));
    b = a.clone();
    b.origin_slot = 1;
    assert_ne!(manifest_digest(&a), manifest_digest(&b));
}

#[test]
fn maximal_target_is_bounded_and_incomplete() {
    let mut e = input();
    e.census_targets[0].sequence = u64::MAX;
    assert_eq!(evaluate_prefix(&origin(), &e), Err(HistoryError::Sequence));
}

#[test]
fn context_census_origin_and_unknown_stream_fail_closed() {
    let mut cases = Vec::new();
    let mut e = input();
    e.census_complete = false;
    cases.push(e);
    let mut e = input();
    e.scan_endpoint = false;
    cases.push(e);
    let mut e = input();
    e.origin_witness.as_mut().unwrap().abi_digest = [9; 32];
    cases.push(e);
    let mut e = input();
    e.local_elf_digest = None;
    cases.push(e);
    let mut e = input();
    e.events.push(SemanticEventKey::Subject {
        subject: [8; 32],
        subject_seq: 1,
    });
    cases.push(e);
    let mut e = input();
    e.census_targets.push(e.census_targets[0].clone());
    cases.push(e);
    for e in cases {
        assert!(evaluate_prefix(&origin(), &e).is_err());
    }
}

#[test]
fn page_continuation_cannot_repeat_before_or_reverse_slots() {
    let r = PageRequest {
        mode: ScanMode::ScanToOrigin,
        before: Some([1; 64]),
    };
    assert!(plan_page(&r, &[sig(1, 4)]).is_err());
    assert!(plan_page(&r, &[sig(2, 4), sig(3, 5)]).is_err());
}

#[test]
fn overlapping_same_slot_pages_preserve_tail_and_make_progress() {
    let r = PageRequest {
        mode: ScanMode::ScanToOrigin,
        before: None,
    };
    let first = plan_page(&r, &[sig(4, 5), sig(3, 5), sig(2, 5)]).unwrap();
    assert_eq!(first.next_before, Some([3; 64]));
    let second = plan_page(
        &PageRequest {
            mode: r.mode.clone(),
            before: first.next_before,
        },
        &[sig(2, 5), sig(1, 5)],
    )
    .unwrap();
    assert_eq!(second.discovered.len(), 2);
    assert_eq!(second.next_before, Some([2; 64]));
    let last = plan_page(
        &PageRequest {
            mode: r.mode,
            before: second.next_before,
        },
        &[sig(1, 5)],
    )
    .unwrap();
    assert_eq!(last.next_before, Some([1; 64]));
}

// Synthetic public RPC fixtures: no validator, signer, or external network.
mod origin_probe {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use flashpoint_keeper::rpc::{LoopbackRpc, RpcLimits};
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    fn elf() -> Vec<u8> {
        let mut data = vec![0; 64];
        data[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        data[16..18].copy_from_slice(&3u16.to_le_bytes());
        data[18..20].copy_from_slice(&247u16.to_le_bytes());
        data[20..24].copy_from_slice(&1u32.to_le_bytes());
        data[52..54].copy_from_slice(&64u16.to_le_bytes());
        data
    }
    fn manifest() -> OriginManifest {
        let mut m = origin();
        m.proof = OriginProof::ControlledLocalGenesis {
            elf_digest: Sha256::digest(elf()).into(),
            genesis_config_digest: m.genesis,
            initial_census_digest: initial_census_digest(),
        };
        m
    }
    fn acct(owner: &str, data: Vec<u8>, executable: bool) -> Value {
        json!({"owner":owner,"data":[STANDARD.encode(&data),"base64"],"executable":executable,"lamports":1,"rentEpoch":0,"space":data.len()})
    }
    fn snap(slot: u64, value: Value) -> Value {
        json!({"context":{"slot":slot},"value":value})
    }
    fn replies(slot: u64) -> Vec<(&'static str, Value)> {
        vec![
            ("getGenesisHash", json!(bs58::encode([1; 32]).into_string())),
            (
                "getMultipleAccounts",
                snap(
                    slot,
                    json!([acct(
                        "BPFLoader2111111111111111111111111111111111",
                        elf(),
                        true
                    )]),
                ),
            ),
            ("getProgramAccounts", snap(slot, json!([]))),
        ]
    }
    fn probe(
        m: &OriginManifest,
        old: Option<&OriginWitness>,
        responses: Vec<(&'static str, Value)>,
    ) -> Result<Option<OriginWitness>, OriginProbeError> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let task = std::thread::spawn(move || {
            for (method, result) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                    .unwrap();
                let mut header = Vec::new();
                while !header.ends_with(b"\r\n\r\n") {
                    let mut b = [0];
                    stream.read_exact(&mut b).unwrap();
                    header.push(b[0]);
                }
                let header = String::from_utf8(header).unwrap();
                let size: usize = header
                    .lines()
                    .find_map(|s| s.strip_prefix("Content-Length: "))
                    .unwrap()
                    .parse()
                    .unwrap();
                let mut body = vec![0; size];
                stream.read_exact(&mut body).unwrap();
                let request: Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(request["method"], method);
                if method != "getGenesisHash" {
                    assert_eq!(request["params"][1]["commitment"], "finalized");
                }
                let body = json!({"jsonrpc":"2.0","id":request["id"],"result":result}).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            }
        });
        let result = probe_local_origin(
            m,
            &LoopbackRpc::new(&url, RpcLimits::default()).unwrap(),
            old,
        );
        task.join().unwrap();
        result
    }
    #[test]
    fn verified_empty_genesis_and_restart() {
        let m = manifest();
        let w = probe(&m, None, replies(0)).unwrap().unwrap();
        assert_eq!(w.genesis, m.genesis);
        let mut restart = replies(50);
        restart.pop();
        assert_eq!(probe(&m, Some(&w), restart), Ok(Some(w)));
    }
    #[test]
    fn declaration_and_late_snapshot_are_not_proof() {
        assert_eq!(probe(&manifest(), None, replies(1)), Ok(None));
        let mut m = manifest();
        m.proof = OriginProof::ExternalUnknown;
        assert_eq!(probe(&m, None, vec![]), Ok(None));
        let mut m = manifest();
        if let OriginProof::ControlledLocalGenesis {
            genesis_config_digest,
            ..
        } = &mut m.proof
        {
            *genesis_config_digest = [8; 32];
        }
        assert_eq!(probe(&m, None, vec![]), Err(OriginProbeError::Binding));
    }
    #[test]
    fn wrong_genesis_missing_program_and_elf_refused() {
        let mut r = replies(0);
        r[0].1 = json!(bs58::encode([9; 32]).into_string());
        r.truncate(1);
        assert_eq!(probe(&manifest(), None, r), Err(OriginProbeError::Binding));
        let mut r = replies(0);
        r[1].1 = snap(0, json!([null]));
        r.truncate(2);
        assert_eq!(probe(&manifest(), None, r), Ok(None));
        for (owner, executable, data) in [
            ("BPFLoader2111111111111111111111111111111111", false, elf()),
            ("11111111111111111111111111111111", true, elf()),
            (
                "BPFLoader2111111111111111111111111111111111",
                true,
                vec![0; 64],
            ),
        ] {
            let mut r = replies(0);
            r[1].1 = snap(0, json!([acct(owner, data, executable)]));
            r.truncate(2);
            assert_eq!(probe(&manifest(), None, r), Err(OriginProbeError::Source));
        }
    }
    #[test]
    fn census_contradiction_and_persisted_binding_refused() {
        let mut r = replies(0);
        r[2].1 = snap(
            0,
            json!([{"pubkey":bs58::encode([9;32]).into_string(),"account":acct(&bs58::encode([2;32]).into_string(),vec![],false)}]),
        );
        assert_eq!(probe(&manifest(), None, r), Err(OriginProbeError::Source));
        let mut w = probe(&manifest(), None, replies(0)).unwrap().unwrap();
        w.abi_digest = [9; 32];
        assert_eq!(
            probe(&manifest(), Some(&w), vec![]),
            Err(OriginProbeError::Binding)
        );
    }
    #[test]
    fn persisted_every_binding_field_and_rpc_refusal() {
        let m = manifest();
        let w = probe(&m, None, replies(0)).unwrap().unwrap();
        for field in 0..8 {
            let mut changed = w.clone();
            match field {
                0 => changed.genesis = [9; 32],
                1 => changed.program = [9; 32],
                2 => changed.abi_digest = [9; 32],
                3 => changed.elf_digest = [9; 32],
                4 => changed.slot = 1,
                5 => changed.signature = Some([9; 64]),
                6 => changed.genesis_config_digest = [9; 32],
                _ => changed.initial_census_digest = [9; 32],
            }
            assert_eq!(
                probe(&m, Some(&changed), vec![]),
                Err(OriginProbeError::Binding)
            );
        }
        assert_eq!(
            probe(&m, None, vec![("getGenesisHash", json!(null))]),
            Err(OriginProbeError::Rpc(
                flashpoint_keeper::rpc::RpcError::InvalidResponse
            ))
        );
        let mut wrong_hash = m.clone();
        if let OriginProof::ControlledLocalGenesis { elf_digest, .. } = &mut wrong_hash.proof {
            *elf_digest = [9; 32];
        }
        let mut r = replies(0);
        r.truncate(2);
        assert_eq!(probe(&wrong_hash, None, r), Err(OriginProbeError::Source));
    }
    #[test]
    fn upgradeable_metadata_slot_and_exact_elf_offset() {
        let loader = "BPFLoaderUpgradeab1e11111111111111111111111";
        let program = anchor_lang::prelude::Pubkey::new_from_array([2; 32]);
        let loader_key: anchor_lang::prelude::Pubkey = loader.parse().unwrap();
        let address =
            anchor_lang::prelude::Pubkey::find_program_address(&[program.as_ref()], &loader_key).0;
        let mut program_bytes = 2u32.to_le_bytes().to_vec();
        program_bytes.extend(address.to_bytes());
        for slot in [0u64, 1] {
            let mut data = 3u32.to_le_bytes().to_vec();
            data.extend(slot.to_le_bytes());
            data.push(0);
            data.extend([0; 32]);
            data.extend(elf());
            let mut r = replies(0);
            r[1].1 = snap(0, json!([acct(loader, program_bytes.clone(), true)]));
            r.insert(
                2,
                (
                    "getMultipleAccounts",
                    snap(0, json!([acct(loader, data, false)])),
                ),
            );
            if slot == 1 {
                r.truncate(3);
                assert_eq!(probe(&manifest(), None, r), Err(OriginProbeError::Source));
            } else {
                assert!(probe(&manifest(), None, r).unwrap().is_some());
            }
        }
    }
}

mod external_bootstrap {
    pub(super) use super::external_origin_fixture::bootstrap::*;
    use super::*;
    use anchor_lang::{
        prelude::Pubkey,
        solana_program::{bpf_loader_upgradeable, instruction::Instruction, system_instruction},
    };
    use anchor_spl::token::spl_token::instruction as token_ix;

    #[test]
    fn native_bootstrap_is_only_a_bootstrap_proof() {
        let b = bindings();
        let proof = fold(&b, &observations(&b), &snapshot(&b)).unwrap();
        assert_eq!(proof.deploy(), &b.deploy);
        assert_eq!(proof.bindings(), &b);
        assert_eq!(proof.config_sequence(), 1);
        assert_eq!(
            ExternalBootstrapFold::new(b.clone())
                .unwrap()
                .finish(&snapshot(&b)),
            Err(BootstrapError::Incomplete)
        );
    }
    #[test]
    fn prior_fixed_id_lifetime_and_same_slot_mutation_refused() {
        let b = bindings();
        let target_ix = Instruction {
            program_id: "LoaderV411111111111111111111111111111111111"
                .parse()
                .unwrap(),
            accounts: vec![anchor_lang::solana_program::instruction::AccountMeta::new(
                market_client::ID,
                false,
            )],
            data: [2u32.to_le_bytes(), 0u32.to_le_bytes()].concat(),
        };
        for (slot, ordinal) in [(9, 0), (10, 1)] {
            let mut o = observations(&b);
            let x = (
                BootstrapTransaction {
                    signature: [9; 64],
                    slot,
                    blockhash: [slot as u8; 32],
                    transaction_ordinal: ordinal,
                },
                receipt(slot, vec![target_ix.clone()]),
            );
            if slot == 9 {
                o.insert(0, x);
            } else {
                o.insert(1, x);
            }
            assert!(fold(&b, &o, &snapshot(&b)).is_err());
        }
        let mut o = observations(&b);
        let mut failed = receipt(9, vec![target_ix]);
        failed.success = false;
        o.insert(
            0,
            (
                BootstrapTransaction {
                    signature: [9; 64],
                    slot: 9,
                    blockhash: [9; 32],
                    transaction_ordinal: 0,
                },
                failed,
            ),
        );
        assert!(fold(&b, &o, &snapshot(&b)).is_ok());
    }
    #[test]
    fn location_order_signature_block_and_message_privileges_bind() {
        let b = bindings();
        for change in 0..5 {
            let mut o = observations(&b);
            match change {
                0 => o[0].0.signature[0] ^= 1,
                1 => o[0].0.blockhash[0] ^= 1,
                2 => o.swap(2, 3),
                3 => {
                    o[0].1
                        .account_keys
                        .iter_mut()
                        .find(|k| k.pubkey == b.upgrade_authority)
                        .unwrap()
                        .is_signer = false
                }
                _ => o[0].1.instructions[1].data.push(0),
            }
            assert!(fold(&b, &o, &snapshot(&b)).is_err(), "case {change}");
        }
    }
    #[test]
    fn config_visibility_event_and_current_roles_require_typed_fold() {
        let b = bindings();
        for change in 0..5 {
            let mut o = observations(&b);
            let mut c = snapshot(&b);
            match change {
                0 => {
                    o[4].0.slot = 10;
                    o[4].1.slot = 10;
                }
                1 => o[4].1.events.clear(),
                2 => o[4].1.events[0].data[49] = 2,
                3 => c.config.data[10] ^= 1,
                _ => c.config.data[138] ^= 1,
            }
            assert!(fold(&b, &o, &c).is_err(), "case {change}");
        }
    }
    #[test]
    fn mint_birth_issuance_revoke_and_current_supply_refused() {
        let b = bindings();
        for change in 0..7 {
            let mut o = observations(&b);
            let mut c = snapshot(&b);
            match change {
                0 => o[1].1.instructions[1].data[1] = 9,
                1 => o[2].1.instructions[0].data[1] ^= 1,
                2 => o.remove(3).1.success = false,
                3 => c.mint.data[36] ^= 1,
                4 => c.mint.data[46] = 1,
                5 => o[1].1.instructions.remove(0).data.clear(),
                _ => {
                    o[2].1.instructions[0].inner_ordinal = Some(0);
                    o[2].1.instructions[0].stack_height = 2;
                }
            }
            assert!(fold(&b, &o, &c).is_err(), "case {change}");
        }
        let mut o = observations(&b);
        let mut remint = o[2].1.clone();
        remint.slot = 14;
        o.push((
            BootstrapTransaction {
                signature: [8; 64],
                slot: 14,
                blockhash: [14; 32],
                transaction_ordinal: 0,
            },
            remint,
        ));
        assert!(fold(&b, &o, &snapshot(&b)).is_err());
    }
    #[test]
    fn declared_config_transition_fold_but_undeclared_rotation_refused() {
        let mut b = bindings();
        b.final_config = roles(50);
        b.config_transitions.push(BootstrapConfigTransition {
            locator: location(6, 13, 0, 0),
            post_config: b.final_config.clone(),
        });
        let mut o = observations(&b);
        let mut r = receipt(13, vec![config_instruction(&b, true, &b.final_config)]);
        add_config_event(&mut r, &b, 2);
        o.push((
            BootstrapTransaction::from_locator(&b.config_transitions[0].locator),
            r.clone(),
        ));
        assert!(fold(&b, &o, &snapshot(&b)).is_ok());
        let undeclared = bindings();
        let mut u = observations(&undeclared);
        u.push((
            BootstrapTransaction::from_locator(&b.config_transitions[0].locator),
            r,
        ));
        assert!(fold(&undeclared, &u, &snapshot(&undeclared)).is_err());
    }
    #[test]
    fn unrelated_loader_mutation_not_target_incident() {
        let b = bindings();
        let mut o = observations(&b);
        let unrelated = bpf_loader_upgradeable::upgrade(&key(71), &key(72), &key(73), &key(74));
        o.insert(
            0,
            (
                BootstrapTransaction {
                    signature: [9; 64],
                    slot: 9,
                    blockhash: [9; 32],
                    transaction_ordinal: 0,
                },
                receipt(9, vec![unrelated]),
            ),
        );
        assert!(fold(&b, &o, &snapshot(&b)).is_ok());
    }
    #[test]
    fn fixed_id_as_readonly_foreign_loader_authority_is_not_target_mutation() {
        let b = bindings();
        let mut o = observations(&b);
        let unrelated =
            bpf_loader_upgradeable::upgrade(&key(71), &key(72), &market_client::ID, &key(74));
        let r = receipt(14, vec![unrelated]);
        let authority = r
            .account_keys
            .iter()
            .find(|k| k.pubkey == b.program)
            .unwrap();
        assert!(authority.is_signer);
        assert!(!authority.is_writable);
        o.push((
            BootstrapTransaction {
                signature: [9; 64],
                slot: 14,
                blockhash: [14; 32],
                transaction_ordinal: 0,
            },
            r,
        ));
        assert!(fold(&b, &o, &snapshot(&b)).is_ok());
    }
    #[test]
    fn programdata_cpi_uses_native_buffer_and_ancestry_not_message_signer() {
        let b = bindings();
        let o = observations(&b);
        assert!(
            !o[0]
                .1
                .account_keys
                .iter()
                .find(|k| k.pubkey == b.program_data)
                .unwrap()
                .is_signer
        );
        assert!(
            !o[4]
                .1
                .account_keys
                .iter()
                .find(|k| k.pubkey == b.config)
                .unwrap()
                .is_signer
        );
        assert!(fold(&b, &o, &snapshot(&b)).is_ok());
        for change in 0..3 {
            let mut o = observations(&b);
            let cpi = &mut o[0].1.instructions[2];
            match change {
                0 => cpi.ancestors.clear(),
                1 => cpi.account_indices.pop().map(|_| ()).unwrap(),
                _ => cpi.data[12] ^= 1,
            }
            assert!(fold(&b, &o, &snapshot(&b)).is_err());
        }
    }
    #[test]
    fn prior_nonliteral_program_owned_account_lifetime_is_not_ignored() {
        let b = bindings();
        let owner = market_client::ID;
        let old_address = Pubkey::create_with_seed(&key(76), "prior", &owner).unwrap();
        let alternatives = vec![
            system_instruction::create_account_with_seed(
                &key(75),
                &old_address,
                &key(76),
                "prior",
                1,
                8,
                &owner,
            ),
            system_instruction::assign_with_seed(&old_address, &key(76), "prior", &owner),
            system_instruction::allocate_with_seed(&old_address, &key(76), "prior", 8, &owner),
        ];
        for ix in alternatives {
            let mut o = observations(&b);
            o.insert(
                0,
                (
                    BootstrapTransaction {
                        signature: [9; 64],
                        slot: 9,
                        blockhash: [9; 32],
                        transaction_ordinal: 0,
                    },
                    receipt(9, vec![ix]),
                ),
            );
            assert_eq!(
                fold(&b, &o, &snapshot(&b)),
                Err(BootstrapError::PriorLifetime)
            );
        }
    }
    #[test]
    fn native_config_event_not_rpc_wallclock_is_clock_evidence() {
        let b = bindings();
        let mut o = observations(&b);
        o[4].1.block_time = None;
        assert!(fold(&b, &o, &snapshot(&b)).is_ok());
    }
    #[test]
    fn old_initialize_mint_and_checked_issuance_are_native_variants() {
        let b = bindings();
        let mut o = observations(&b);
        let mint = bs58::encode(b.mint).into_string();
        let authority = bs58::encode(b.mint_authority).into_string();
        let destination = bs58::encode(key(35).to_bytes()).into_string();
        o[1].1 = receipt(
            11,
            vec![
                system_instruction::create_account(
                    &key(30),
                    &Pubkey::new_from_array(b.mint),
                    1,
                    82,
                    &anchor_spl::token::ID,
                ),
                token_ix::initialize_mint(
                    &anchor_spl::token::ID,
                    &mint.parse().unwrap(),
                    &authority.parse().unwrap(),
                    None,
                    6,
                )
                .unwrap(),
            ],
        );
        o[2].1 = receipt(
            11,
            vec![token_ix::mint_to_checked(
                &anchor_spl::token::ID,
                &mint.parse().unwrap(),
                &destination.parse().unwrap(),
                &authority.parse().unwrap(),
                &[],
                1_000_000_000,
                6,
            )
            .unwrap()],
        );
        assert!(fold(&b, &o, &snapshot(&b)).is_ok());
    }
}

mod external_archive {
    use super::external_origin_fixture::archive::*;
    use super::*;
    use flashpoint_keeper::indexer::origin_artifact::verify_external_genesis;
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};
    use solana_genesis_config::GenesisConfig;

    #[test]
    fn archive_genesis_bridge_seals_only_full_canonical_bootstrap() {
        let g = native();
        let blocks = chain(&g);
        let mut scan = ready(g);
        let retained = complete(&mut scan, &blocks);
        assert_eq!(retained.len(), 5);
        let proof = scan
            .finish_bootstrap(
                retained,
                &external_bootstrap::snapshot(&external_bootstrap::bindings()),
            )
            .unwrap();
        assert_eq!(proof.origin_slot(), 0);
        assert_eq!(proof.census_slot(), 20);
        assert_eq!(proof.produced_blocks(), 5);
        assert_eq!(proof.checked_transactions(), 5);
        assert_eq!(proof.genesis(), native().genesis());
        let e = PrefixEvidence {
            genesis: proof.genesis(),
            program: market_client::ID.to_bytes(),
            abi_digest: [2; 32],
            local_elf_digest: None,
            origin_witness: None,
            census_slot: 20,
            census_complete: true,
            census_targets: vec![],
            events: vec![],
            unresolved_slots: vec![],
            blockers: vec![],
            scan_endpoint: true,
        };
        assert_eq!(evaluate_external_prefix(&proof, [5; 32], &e), Ok(20));
        let mut fourth = e.clone();
        fourth.census_targets.push(CensusTarget {
            stream: StreamKey::Market([88; 32]),
            sequence: 1,
        });
        assert_eq!(
            evaluate_external_prefix(&proof, [5; 32], &fourth),
            Err(HistoryError::Sequence)
        );
        assert_eq!(
            evaluate_external_prefix(&proof, [6; 32], &e),
            Err(HistoryError::Binding)
        );
    }
    #[test]
    fn fresh_deploy_missing_middle_and_wrong_native_anchor_stay_incomplete() {
        let g = native();
        let blocks = chain(&g);
        let mut scan = ready(g);
        scan.advance_tick(&[ExternalBlockInput {
            slot: 20,
            value: &blocks[0].1,
        }])
        .unwrap();
        assert!(scan
            .advance_tick(&[ExternalBlockInput {
                slot: 11,
                value: &blocks[2].1
            }])
            .is_err());
        assert!(scan
            .finish_bootstrap(
                vec![],
                &external_bootstrap::snapshot(&external_bootstrap::bindings())
            )
            .is_err());
        let mut g = native();
        let mut declaration = declaration(&g);
        // A real nonzero tick chain is required: native config hash is not H0.
        let mut cfg = GenesisConfig::default();
        cfg.creation_time = 1700000000;
        cfg.ticks_per_slot = 4;
        cfg.poh_config.hashes_per_tick = Some(2);
        let bytes = bincode::serialize(&cfg).unwrap();
        g = verify_external_genesis(
            &bytes,
            Sha256::digest(&bytes).into(),
            cfg.hash().to_bytes(),
            market_client::ID.to_bytes(),
        )
        .unwrap();
        declaration.genesis = g.genesis();
        declaration.native_artifact_digest = g.artifact_digest();
        let blocks = chain(&g);
        let mut scan = ExternalArchiveBridge::new(declaration, g).unwrap();
        assert!(scan.advance_genesis().unwrap());
        complete(&mut scan, &blocks[..4]);
        assert!(scan
            .advance_tick(&[ExternalBlockInput {
                slot: 9,
                value: &blocks[4].1
            }])
            .is_err());
    }
    #[test]
    fn unrelated_unknown_transaction_and_null_metadata_block_every_frame() {
        for change in 0..4 {
            let g = native();
            let mut blocks = chain(&g);
            let mut scan = ready(g);
            let t = BootstrapTransaction {
                signature: [81; 64],
                slot: 20,
                blockhash: [20; 32],
                transaction_ordinal: 0,
            };
            let ix = anchor_lang::solana_program::system_instruction::transfer(
                &anchor_lang::prelude::Pubkey::new_from_array([70; 32]),
                &anchor_lang::prelude::Pubkey::new_from_array([71; 32]),
                1,
            );
            let mut tx = raw(&t, &external_bootstrap::receipt(20, vec![ix]));
            match change {
                0 => tx["version"] = json!(2),
                1 => tx["meta"] = Value::Null,
                2 => tx["transaction"]["message"]["instructions"][0]["parsed"] = json!({}),
                _ => tx["mystery"] = json!(true),
            }
            blocks[0].1["transactions"] = json!([tx]);
            assert!(scan
                .advance_tick(&[ExternalBlockInput {
                    slot: 20,
                    value: &blocks[0].1
                }])
                .is_err());
            assert_eq!(scan.next_slot(), Some(20));
            assert_eq!(scan.next_transaction_ordinal(), 0);
        }
    }
    #[test]
    fn block_cap_resumes_exact_ordinal_and_rejects_changed_frame() {
        let g = native();
        let mut blocks = chain(&g);
        let mut scan = ready(g);
        let ix = anchor_lang::solana_program::system_instruction::transfer(
            &anchor_lang::prelude::Pubkey::new_from_array([70; 32]),
            &anchor_lang::prelude::Pubkey::new_from_array([71; 32]),
            1,
        );
        blocks[0].1["transactions"] = json!((0u16..201)
            .map(|n| {
                let mut signature = [80; 64];
                signature[..2].copy_from_slice(&n.to_be_bytes());
                raw(
                    &BootstrapTransaction {
                        signature,
                        slot: 20,
                        blockhash: [20; 32],
                        transaction_ordinal: u32::from(n),
                    },
                    &external_bootstrap::receipt(20, vec![ix.clone()]),
                )
            })
            .collect::<Vec<_>>());
        let p = scan
            .advance_tick(&[ExternalBlockInput {
                slot: 20,
                value: &blocks[0].1,
            }])
            .unwrap();
        assert_eq!(p.checked_transactions, 100);
        assert_eq!(p.completed_blocks, 0);
        assert_eq!(p.chunks.len(), 1);
        assert_eq!(p.chunks[0].first_ordinal, 0);
        assert_eq!(p.chunks[0].next_ordinal, 100);
        assert_eq!(p.chunks[0].transaction_count, 201);
        assert_eq!(p.chunks[0].relevant_receipts, 100);
        let raw_digest = p.chunks[0].raw_digest;
        assert_eq!(scan.next_transaction_ordinal(), 100);
        let mut changed = blocks[0].1.clone();
        changed["transactions"][200]["meta"]["err"] = json!("changed");
        assert!(scan
            .advance_tick(&[ExternalBlockInput {
                slot: 20,
                value: &changed
            }])
            .is_err());
        assert_eq!(scan.next_transaction_ordinal(), 100);
        let p = scan
            .advance_tick(&[ExternalBlockInput {
                slot: 20,
                value: &blocks[0].1,
            }])
            .unwrap();
        assert_eq!(p.checked_transactions, 100);
        assert_eq!(p.chunks[0].first_ordinal, 100);
        assert_eq!(p.chunks[0].next_ordinal, 200);
        assert_eq!(p.chunks[0].raw_digest, raw_digest);
        let p = scan
            .advance_tick(&[ExternalBlockInput {
                slot: 20,
                value: &blocks[0].1,
            }])
            .unwrap();
        assert_eq!(p.checked_transactions, 1);
        assert_eq!(p.completed_blocks, 1);
        assert_eq!(p.chunks[0].first_ordinal, 200);
        assert_eq!(p.chunks[0].next_ordinal, 201);
        assert_eq!(p.chunks[0].raw_digest, raw_digest);
        assert_eq!(p.chunks[0].relevant_receipts, 1);
        assert_eq!(scan.next_slot(), Some(12));
        assert!(scan
            .advance_tick(
                &blocks
                    .iter()
                    .skip(1)
                    .map(|(slot, value)| ExternalBlockInput { slot: *slot, value })
                    .collect::<Vec<_>>()
            )
            .is_err());
    }
    #[test]
    fn archive_chunks_include_empty_blocks_and_exact_native_headers() {
        let g = native();
        let mut blocks = chain(&g);
        for (_, block) in &mut blocks[..3] {
            block["transactions"] = json!([]);
        }
        let mut scan = ready(g);
        let p = scan
            .advance_tick(
                &blocks[..3]
                    .iter()
                    .map(|(slot, value)| ExternalBlockInput { slot: *slot, value })
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        assert_eq!(p.completed_blocks, 3);
        assert_eq!(p.checked_transactions, 0);
        assert!(p.transactions.is_empty());
        assert_eq!(p.chunks.len(), 3);
        for (n, chunk) in p.chunks.iter().enumerate() {
            assert_eq!(chunk.slot, blocks[n].0);
            assert_eq!(chunk.block_hash, [blocks[n].0 as u8; 32]);
            assert_eq!(chunk.parent_slot, [12, 11, 10][n]);
            assert_eq!(chunk.previous_block_hash, [chunk.parent_slot as u8; 32]);
            assert_ne!(chunk.raw_digest, [0; 32]);
            assert_eq!(chunk.transaction_count, 0);
            assert_eq!(chunk.first_ordinal, 0);
            assert_eq!(chunk.next_ordinal, 0);
            assert_eq!(chunk.relevant_receipts, 0);
        }
        assert_eq!(scan.next_slot(), Some(10));
    }
    #[test]
    fn archive_chunks_count_all_transactions_but_only_retained_native_receipts() {
        use anchor_lang::{
            prelude::Pubkey,
            solana_program::{instruction::Instruction, system_instruction},
        };
        let g = native();
        let mut blocks = chain(&g);
        let native_ix = system_instruction::transfer(
            &Pubkey::new_from_array([70; 32]),
            &Pubkey::new_from_array([71; 32]),
            1,
        );
        let unrelated_ix = Instruction {
            program_id: Pubkey::new_from_array([90; 32]),
            accounts: vec![],
            data: vec![],
        };
        blocks[0].1["transactions"] = json!([native_ix, unrelated_ix]
            .into_iter()
            .enumerate()
            .map(|(n, ix)| raw(
                &BootstrapTransaction {
                    signature: [80 + n as u8; 64],
                    slot: 20,
                    blockhash: [20; 32],
                    transaction_ordinal: n as u32
                },
                &external_bootstrap::receipt(20, vec![ix])
            ))
            .collect::<Vec<_>>());
        let mut scan = ready(g);
        let p = scan
            .advance_tick(&[ExternalBlockInput {
                slot: 20,
                value: &blocks[0].1,
            }])
            .unwrap();
        assert_eq!(p.checked_transactions, 2);
        assert_eq!(p.completed_blocks, 1);
        assert_eq!(p.transactions.len(), 1);
        assert_eq!(p.chunks[0].relevant_receipts, 1);
        assert_eq!(p.chunks[0].transaction_count, 2);
        assert_eq!(p.chunks[0].next_ordinal - p.chunks[0].first_ordinal, 2);
        let g = native();
        let mut blocks = chain(&g);
        blocks[0].1["transactions"] = json!((0u8..100)
            .map(|n| raw(
                &BootstrapTransaction {
                    signature: [n; 64],
                    slot: 20,
                    blockhash: [20; 32],
                    transaction_ordinal: u32::from(n)
                },
                &external_bootstrap::receipt(
                    20,
                    vec![Instruction {
                        program_id: Pubkey::new_from_array([90; 32]),
                        accounts: vec![],
                        data: vec![]
                    }]
                )
            ))
            .collect::<Vec<_>>());
        let mut scan = ready(g);
        let p = scan
            .advance_tick(
                &blocks[..2]
                    .iter()
                    .map(|(slot, value)| ExternalBlockInput { slot: *slot, value })
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        assert_eq!(p.checked_transactions, 100);
        assert_eq!(p.completed_blocks, 1);
        assert_eq!(
            p.chunks.len(),
            1,
            "no zero-progress chunk after budget exhaustion"
        );
        assert_eq!(scan.next_slot(), Some(12));
        assert_eq!(scan.next_transaction_ordinal(), 0);
        assert!(
            scan.partial_block_digest().is_none(),
            "unobserved next block stays pristine"
        );
    }
    #[test]
    fn archive_rejected_later_block_rolls_back_the_entire_emitted_tick() {
        let g = native();
        let mut blocks = chain(&g);
        let mut scan = ready(g);
        blocks[1].1["blockhash"] = json!(b(&[99; 32]));
        let before = (
            scan.next_slot(),
            scan.expected_blockhash(),
            scan.next_transaction_ordinal(),
            scan.partial_block_digest(),
            scan.produced_blocks(),
            scan.checked_transactions(),
        );
        assert!(scan
            .advance_tick(
                &blocks[..2]
                    .iter()
                    .map(|(slot, value)| ExternalBlockInput { slot: *slot, value })
                    .collect::<Vec<_>>()
            )
            .is_err());
        assert_eq!(
            (
                scan.next_slot(),
                scan.expected_blockhash(),
                scan.next_transaction_ordinal(),
                scan.partial_block_digest(),
                scan.produced_blocks(),
                scan.checked_transactions()
            ),
            before
        );
        assert_eq!(scan.derived_anchor(), Some(scan.declaration().genesis));
    }
    #[test]
    fn declarations_omitted_duplicated_or_other_scan_handles_cannot_seal() {
        let g = native();
        let blocks = chain(&g);
        let mut scan = ready(g.clone());
        complete(&mut scan, &blocks);
        let mut other = ready(g);
        let other_handles = complete(&mut other, &blocks);
        let census = external_bootstrap::snapshot(&external_bootstrap::bindings());
        assert!(scan.finish_bootstrap(other_handles, &census).is_err());
        let mut scan = ready(native());
        let retained = complete(&mut scan, &blocks);
        assert!(scan
            .finish_bootstrap(retained[..4].to_vec(), &census)
            .is_err());
        let mut scan = ready(native());
        let mut retained = complete(&mut scan, &blocks);
        retained[1] = retained[0].clone();
        assert!(scan.finish_bootstrap(retained, &census).is_err());
        let mut scan = ready(native());
        let mut retained = complete(&mut scan, &blocks);
        retained.reverse();
        assert!(scan.finish_bootstrap(retained, &census).is_err());
    }
    #[test]
    fn archive_handle_crossmatches_full_block_metadata_not_events_only() {
        let g = native();
        let blocks = chain(&g);
        let mut scan = ready(g);
        let retained = complete(&mut scan, &blocks);
        let handle = &retained[0];
        let mut tx = blocks[3].1["transactions"][0].clone();
        tx["slot"] = json!(10);
        tx["blockTime"] = Value::Null;
        assert!(handle.crossmatch_transaction(&tx).is_ok());
        tx["meta"]["extraProviderField"] = json!(1);
        assert!(handle.crossmatch_transaction(&tx).is_err());
        tx["slot"] = json!(11);
        assert!(handle.crossmatch_transaction(&tx).is_err());
    }
    #[test]
    fn prior_program_owned_birth_hidden_in_system_data_is_retained() {
        use anchor_lang::{prelude::Pubkey, solana_program::system_instruction};
        let g = native();
        let mut blocks = chain(&g);
        let mut scan = ready(g);
        let payer = Pubkey::new_from_array([70; 32]);
        let base = Pubkey::new_from_array([71; 32]);
        let old = Pubkey::create_with_seed(&base, "prior", &market_client::ID).unwrap();
        let ix = system_instruction::create_account_with_seed(
            &payer,
            &old,
            &base,
            "prior",
            1,
            8,
            &market_client::ID,
        );
        let r = external_bootstrap::receipt(9, vec![ix]);
        assert!(r
            .account_keys
            .iter()
            .all(|k| k.pubkey != market_client::ID.to_bytes()));
        let t = BootstrapTransaction {
            signature: [99; 64],
            slot: 9,
            blockhash: [9; 32],
            transaction_ordinal: 0,
        };
        blocks[4].1["transactions"] = json!([raw(&t, &r)]);
        let handles = complete(&mut scan, &blocks);
        assert_eq!(handles.len(), 6);
        assert!(scan
            .finish_bootstrap(
                handles,
                &external_bootstrap::snapshot(&external_bootstrap::bindings())
            )
            .is_err());
    }
}

mod canonical_external_contract_controls {
    use super::*;

    fn hex(v: &[u8]) -> String {
        v.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn canonical_body_digests_match_independent_frozen_vectors() {
        let native = external_origin_fixture::archive::native();
        let mut d = external_origin_fixture::archive::declaration(&native);
        d.genesis = [1; 32];
        d.program = [2; 32];
        d.native_artifact_digest = [3; 32];
        d.abi_digest = [4; 32];
        d.bootstrap.elf_byte_length = 128;
        let source = SourceContractBodyV1::supported(&d);
        let runtime = RuntimeSemanticsBodyV1::supported(&d, [5; 32]);
        assert_eq!(serde_json::to_vec(&source).unwrap().len(), 673);
        assert_eq!(serde_json::to_vec(&runtime).unwrap().len(), 2004);
        // Frozen independently from ordered typed JSON + domain NUL + u64-BE
        // byte length. Fixture values are declarations, not admitted genesis.
        assert_eq!(hex(&source.digest().unwrap()),
            "63c7d1f39d8f061aeec477b7916f7b75ae56a2a9a44806864400e44eec1dc28d");
        assert_eq!(hex(&runtime.digest().unwrap()),
            "96cb9e12951b5bd0f97a6aa4563b0e676034f52fd66d1da52292a9005e6e4605");
        d.source_contract_digest = source.digest().unwrap();
        d.runtime_semantics_digest = runtime.digest().unwrap();
        source.validate_for(&d).unwrap();
        runtime.validate_for(&d, [5; 32]).unwrap();
        assert_ne!(d.source_contract_digest, d.runtime_semantics_digest);
    }

    #[test]
    fn canonical_bridge_recomputes_supported_body_binding_without_admission() {
        let f = external_origin_fixture::fixture();
        let mut manifest = f.manifest.clone();
        manifest.version = 3;
        let OriginProof::ExternalArchiveGenesis { declaration: d, profile, .. } =
            &mut manifest.proof else { panic!("external fixture"); };
        d.source_contract_digest = SourceContractBodyV1::supported(d).digest().unwrap();
        d.runtime_semantics_digest = RuntimeSemanticsBodyV1::supported(d, profile.elf_digest)
            .digest().unwrap();
        let bridge = ExternalArchiveBridge::from_manifest(&manifest, f.native.clone()).unwrap();
        let OriginProof::ExternalArchiveGenesis { declaration, .. } = &manifest.proof
            else { unreachable!() };
        assert_eq!(bridge.declaration(), declaration);
        assert_ne!(manifest_digest(&manifest), manifest_digest(&f.manifest));
        for field in ["source", "runtime"] {
            let mut changed = manifest.clone();
            let OriginProof::ExternalArchiveGenesis { declaration: d, .. } =
                &mut changed.proof else { unreachable!() };
            if field == "source" {
                let mut body = SourceContractBodyV1::supported(d);
                body.rewards = false;
                d.source_contract_digest = body.digest().unwrap();
            } else {
                let mut body = RuntimeSemanticsBodyV1::supported(d, f.profile.bindings().elf_digest);
                body.genesis_source_pins.agave_revision = "caller-selected".into();
                d.runtime_semantics_digest = body.digest().unwrap();
            }
            assert!(ExternalArchiveBridge::from_manifest(&changed, f.native.clone()).is_err(),
                "caller-built manifest with recomputed {field} hash must refuse");
        }
        // The legacy public nonzero digests retain their historical model lane.
        ExternalArchiveBridge::from_manifest(&f.manifest, f.native.clone()).unwrap();
    }
}
