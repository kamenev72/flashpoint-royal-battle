//! Public synthetic bytes only: no validator, private key, path or network access.
use anchor_lang::prelude::Pubkey;
use flashpoint_keeper::indexer::origin_artifact::{
    verify_external_genesis, verify_public_genesis, OriginArtifactError, SlotZeroCursor,
    VerifiedExternalGenesis, VerifiedPublicGenesis,
};
use sha2::{Digest, Sha256};
use solana_genesis_config::GenesisConfig;

const UPGRADEABLE: &str = "BPFLoaderUpgradeab1e11111111111111111111111";
const PLAIN: &str = "BPFLoader2111111111111111111111111111111111";
const LEGACY: &str = "BPFLoader1111111111111111111111111111111111";

fn program() -> [u8; 32] {
    market_client::ID.to_bytes()
}

fn programdata() -> [u8; 32] {
    Pubkey::find_program_address(&[&program()], &UPGRADEABLE.parse().unwrap())
        .0
        .to_bytes()
}

fn encoded_key(key: [u8; 32]) -> String {
    bs58::encode(key).into_string()
}

fn hash(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn elf() -> Vec<u8> {
    let mut bytes = vec![0; 128];
    bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    bytes[127] = 42;
    bytes
}

fn genesis(loader: &str) -> GenesisConfig {
    let mut cfg = GenesisConfig::default();
    cfg.creation_time = 1_700_000_000;
    let account = cfg
        .accounts
        .entry(encoded_key(program()).parse().unwrap())
        .or_default();
    account.lamports = 1;
    account.owner = loader.parse().unwrap();
    account.executable = true;
    account.data = if loader == UPGRADEABLE {
        [2u32.to_le_bytes().as_slice(), &programdata()].concat()
    } else {
        elf()
    };
    if loader == UPGRADEABLE {
        let data = cfg
            .accounts
            .entry(encoded_key(programdata()).parse().unwrap())
            .or_default();
        data.lamports = 1;
        data.owner = loader.parse().unwrap();
        data.data = vec![0; 45];
        data.data[..4].copy_from_slice(&3u32.to_le_bytes());
        data.data.extend(elf());
    }
    cfg
}

fn verify(cfg: &GenesisConfig) -> Result<VerifiedPublicGenesis, OriginArtifactError> {
    let bytes = bincode::serialize(cfg).unwrap();
    verify_public_genesis(
        &bytes,
        hash(&bytes),
        cfg.hash().to_bytes(),
        program(),
        hash(&elf()),
    )
}

#[test]
fn local_preload_metadata_is_derived_from_native_bytes() {
    for authority in [None, Some([19; 32])] {
        let mut cfg = genesis(UPGRADEABLE);
        let data = cfg
            .accounts
            .get_mut(&encoded_key(programdata()).parse().unwrap())
            .unwrap();
        if let Some(key) = authority {
            data.data[12] = 1;
            data.data[13..45].copy_from_slice(&key);
        }
        let bytes = bincode::serialize(&cfg).unwrap();
        let proof = verify(&cfg).unwrap();
        assert_eq!(proof.artifact_digest(), hash(&bytes));
        assert_eq!(proof.elf_byte_length(), elf().len() as u64);
        let preload = proof.upgradeable_preload().unwrap();
        assert_eq!(preload.program_data(), programdata());
        assert_eq!(preload.slot(), 0);
        assert_eq!(preload.upgrade_authority(), authority);
        assert!(verify_external(&cfg).is_err());
    }
    for loader in [PLAIN, LEGACY] {
        let proof = verify(&genesis(loader)).unwrap();
        assert!(proof.upgradeable_preload().is_none());
        assert_eq!(proof.elf_byte_length(), elf().len() as u64);
    }
}

fn assert_bad(cfg: &GenesisConfig) {
    assert!(verify(cfg).is_err());
}

fn external_genesis(ticks_per_slot: u64, hashes_per_tick: Option<u64>) -> GenesisConfig {
    let mut cfg = GenesisConfig::default();
    cfg.creation_time = 1_700_000_000;
    cfg.ticks_per_slot = ticks_per_slot;
    cfg.poh_config.hashes_per_tick = hashes_per_tick;
    cfg
}

fn verify_external(cfg: &GenesisConfig) -> Result<VerifiedExternalGenesis, OriginArtifactError> {
    let bytes = bincode::serialize(cfg).unwrap();
    verify_external_genesis(&bytes, hash(&bytes), cfg.hash().to_bytes(), program())
}

// This reproduces the independently pinned native construction, not the
// production continuation: an entry hashes h-1 times, then emits one tick hash.
fn native_ticks_reference(genesis: [u8; 32], ticks: u64, hashes: Option<u64>) -> [u8; 32] {
    let mut state = genesis;
    for _ in 0..ticks {
        if let Some(hashes) = hashes.filter(|n| *n != 0) {
            for _ in 1..hashes {
                state = hash(&state);
            }
            state = hash(&state);
        }
    }
    state
}

fn frozen_hash(value: &str) -> [u8; 32] {
    assert_eq!(value.len(), 64);
    std::array::from_fn(|index| u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).unwrap())
}

#[test]
fn native_construction_reference_vectors() {
    // Frozen from the separate h-1 + tick construction of pinned Agave
    // v3.1.14 entry.rs:232-238,864-867 and poh.rs:58-63,116-118.
    // These are synthetic native-format vectors, not actual ledger evidence.
    let vectors = [
        (
            2,
            None,
            "7b423f470e782cdc05d97a1b8da824aae7dd6facc6c6e5f9b7ec11fc4895832a",
            "7b423f470e782cdc05d97a1b8da824aae7dd6facc6c6e5f9b7ec11fc4895832a",
        ),
        (
            2,
            Some(0),
            "3b0930f6da6c2a4e4a382a9f5490fbf800ad5ff293ceb32601c35b6011992c34",
            "3b0930f6da6c2a4e4a382a9f5490fbf800ad5ff293ceb32601c35b6011992c34",
        ),
        (
            2,
            Some(1),
            "e948e71a8c580a22e3f0f67ee18970656670059690f19ef3694e2b96cc2b8b37",
            "2f72dcaab1d81d25bde3f8b3180995914a576b8fb16a50a676c6856a41079c23",
        ),
        (
            2,
            Some(3),
            "e12b709d0ffe748aa2bfdd754a88783419b8a9e2c046b0065fe9c9b2784123ea",
            "4b2ab4ff585198ad190bf93445bd7a0e336803935aad08e05184370bde46e02a",
        ),
        (
            64,
            Some(12_500),
            "8b7a8b15839b14b29c77583feb8183e58ddeab78535b36f9b850736a8ba2582a",
            "76c9fa93ca4e3d41ff86a363f41431615babbfa1a5a30eb54731b5afd469d9bf",
        ),
    ];
    for (ticks, hashes, expected_genesis, expected_h0) in vectors {
        let cfg = external_genesis(ticks, hashes);
        let genesis = cfg.hash().to_bytes();
        let h0 = native_ticks_reference(genesis, ticks, hashes);
        assert_eq!(genesis, frozen_hash(expected_genesis));
        assert_eq!(h0, frozen_hash(expected_h0));
        let mut proof = verify_external(&cfg).unwrap();
        let mut cursor = proof.begin_slot_zero();
        let derived = loop {
            if let Some(value) = proof.advance_slot_zero(&mut cursor).unwrap() {
                break value;
            }
        };
        assert_eq!(derived, h0);
    }
}

#[test]
fn external_absence_proof_binds_native_genesis_and_public_artifact() {
    let cfg = external_genesis(64, Some(12_500));
    let bytes = bincode::serialize(&cfg).unwrap();
    let proof = verify_external(&cfg).unwrap();
    assert_eq!(proof.genesis(), cfg.hash().to_bytes());
    assert_eq!(proof.program(), program());
    assert_eq!(proof.programdata(), programdata());
    assert_eq!(proof.artifact_digest(), hash(&bytes));
    assert_eq!(proof.hash_steps_total(), 800_000);
    // Absence is distinct from the existing local preload proof.
    assert_eq!(verify(&cfg).unwrap_err(), OriginArtifactError::Preload);
}

#[test]
fn external_program_or_programdata_in_any_genesis_set_is_refused() {
    for key in [program(), programdata()] {
        for set in 0..3 {
            let mut cfg = external_genesis(64, None);
            match set {
                0 => {
                    cfg.accounts
                        .entry(encoded_key(key).parse().unwrap())
                        .or_default();
                }
                1 => {
                    cfg.rewards_pools
                        .entry(encoded_key(key).parse().unwrap())
                        .or_default();
                }
                _ => cfg.native_instruction_processors.push((
                    "synthetic collision".into(),
                    encoded_key(key).parse().unwrap(),
                )),
            }
            assert_eq!(
                verify_external(&cfg).unwrap_err(),
                OriginArtifactError::Preload
            );
        }
    }
}

#[test]
fn external_program_owned_accounts_and_rewards_are_refused() {
    for rewards in [false, true] {
        let mut cfg = external_genesis(64, None);
        let account = if rewards {
            &mut cfg.rewards_pools
        } else {
            &mut cfg.accounts
        }
        .entry(encoded_key([11; 32]).parse().unwrap())
        .or_default();
        account.owner = encoded_key(program()).parse().unwrap();
        assert_eq!(
            verify_external(&cfg).unwrap_err(),
            OriginArtifactError::InitialAccounts
        );
    }
}

#[test]
fn external_absence_preserves_raw_hash_native_hash_and_canonical_guards() {
    let cfg = external_genesis(64, None);
    let bytes = bincode::serialize(&cfg).unwrap();
    let genesis = cfg.hash().to_bytes();
    assert_eq!(
        verify_external_genesis(&bytes, [1; 32], genesis, program()).unwrap_err(),
        OriginArtifactError::RawDigest,
    );
    assert_eq!(
        verify_external_genesis(&bytes, hash(&bytes), [1; 32], program()).unwrap_err(),
        OriginArtifactError::Genesis,
    );
    assert_eq!(
        verify_external_genesis(&bytes, hash(&bytes), genesis, [1; 32]).unwrap_err(),
        OriginArtifactError::Program,
    );
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(
        verify_external_genesis(&trailing, hash(&trailing), genesis, program()).unwrap_err(),
        OriginArtifactError::Decode,
    );
    let mut with_accounts = cfg;
    with_accounts
        .accounts
        .entry(encoded_key([11; 32]).parse().unwrap())
        .or_default();
    with_accounts
        .accounts
        .entry(encoded_key([12; 32]).parse().unwrap())
        .or_default();
    let entries: Vec<Vec<u8>> = with_accounts
        .accounts
        .iter()
        .map(|entry| bincode::serialize(&entry).unwrap())
        .collect();
    let reversed = [2u64.to_le_bytes().as_slice(), &entries[1], &entries[0]].concat();
    let bytes = replace_encoded_accounts(&with_accounts, &reversed);
    assert_eq!(
        verify_external_genesis(
            &bytes,
            hash(&bytes),
            with_accounts.hash().to_bytes(),
            program()
        )
        .unwrap_err(),
        OriginArtifactError::Canonical,
    );
}

#[test]
fn native_genesis_hash_is_only_slot_zero_anchor_for_zero_hashes() {
    for hashes in [None, Some(0), Some(1), Some(3)] {
        let cfg = external_genesis(2, hashes);
        let mut proof = verify_external(&cfg).unwrap();
        let mut cursor = proof.begin_slot_zero();
        let h0 = proof.advance_slot_zero(&mut cursor).unwrap().unwrap();
        assert_eq!(h0, native_ticks_reference(cfg.hash().to_bytes(), 2, hashes));
        assert_eq!(cursor.hash_steps_done(), 2 * hashes.unwrap_or(0));
        if hashes.unwrap_or(0) > 0 {
            assert_ne!(h0, cfg.hash().to_bytes());
        } else {
            assert_eq!(h0, cfg.hash().to_bytes());
        }
        assert_eq!(proof.advance_slot_zero(&mut cursor).unwrap(), Some(h0));
    }
}

#[test]
fn realistic_native_ticks_are_bounded_and_resume_from_serialized_store_progress() {
    let cfg = external_genesis(64, Some(12_500));
    let mut proof = verify_external(&cfg).unwrap();
    let mut cursor = proof.begin_slot_zero();
    for turn in 1..=8 {
        let result = proof.advance_slot_zero(&mut cursor).unwrap();
        assert_eq!(cursor.hash_steps_done(), turn * 100_000);
        if turn < 8 {
            assert_eq!(result, None);
        } else {
            assert_eq!(
                result,
                Some(native_ticks_reference(
                    cfg.hash().to_bytes(),
                    64,
                    Some(12_500)
                ))
            );
        }
        cursor = serde_json::from_slice(&serde_json::to_vec(&cursor).unwrap()).unwrap();
    }
}

#[test]
fn zero_ticks_overflow_and_work_above_cap_are_refused_before_derivation() {
    for (ticks, hashes) in [(0, None), (u64::MAX, Some(2)), (1, Some(16_777_217))] {
        assert_eq!(
            verify_external(&external_genesis(ticks, hashes)).unwrap_err(),
            OriginArtifactError::Ticks
        );
    }
    assert_eq!(
        verify_external(&external_genesis(1, Some(16_777_216)))
            .unwrap()
            .hash_steps_total(),
        16_777_216
    );
}

#[test]
fn persisted_slot_zero_progress_cannot_switch_artifact_or_corrupt_state() {
    let cfg = external_genesis(64, Some(12_500));
    let mut proof = verify_external(&cfg).unwrap();
    let mut cursor = proof.begin_slot_zero();
    assert_eq!(proof.advance_slot_zero(&mut cursor).unwrap(), None);
    let mut other = cfg;
    other.creation_time += 1;
    assert_eq!(
        verify_external(&other)
            .unwrap()
            .advance_slot_zero(&mut cursor)
            .unwrap_err(),
        OriginArtifactError::Cursor
    );
    let json = serde_json::to_value(&cursor).unwrap();
    for field in ["genesis", "program", "artifact_digest", "state"] {
        let mut corrupted = json.clone();
        corrupted[field][0] = serde_json::json!(corrupted[field][0].as_u64().unwrap() ^ 1);
        let mut bad: SlotZeroCursor = serde_json::from_value(corrupted).unwrap();
        assert_eq!(
            proof.advance_slot_zero(&mut bad).unwrap_err(),
            OriginArtifactError::Cursor
        );
    }
    for field in ["version", "completed_hashes", "total_hashes"] {
        let mut corrupted = json.clone();
        corrupted[field] = serde_json::json!(u64::MAX);
        let mut bad: SlotZeroCursor = serde_json::from_value(corrupted).unwrap();
        assert_eq!(
            proof.advance_slot_zero(&mut bad).unwrap_err(),
            OriginArtifactError::Cursor
        );
    }
}

#[test]
fn fresh_native_proof_replays_persisted_progress_before_extending_it() {
    let cfg = external_genesis(64, Some(12_500));
    let mut proof = verify_external(&cfg).unwrap();
    let mut cursor = proof.begin_slot_zero();
    for _ in 0..3 {
        assert_eq!(proof.advance_slot_zero(&mut cursor).unwrap(), None);
    }
    let bytes = serde_json::to_vec(&cursor).unwrap();
    let mut saved: SlotZeroCursor = serde_json::from_slice(&bytes).unwrap();
    let mut restarted = verify_external(&cfg).unwrap();
    for _ in 0..3 {
        assert_eq!(restarted.advance_slot_zero(&mut saved).unwrap(), None);
        assert_eq!(saved.hash_steps_done(), 300_000);
    }
    assert_eq!(restarted.advance_slot_zero(&mut saved).unwrap(), None);
    assert_eq!(saved.hash_steps_done(), 400_000);
}

#[test]
fn deserialized_completed_cursor_cannot_forge_the_derived_anchor() {
    let cfg = external_genesis(64, Some(12_500));
    let mut proof = verify_external(&cfg).unwrap();
    let initial = proof.begin_slot_zero();
    let mut json = serde_json::to_value(&initial).unwrap();
    json["completed_hashes"] = serde_json::json!(800_000);
    // Its initial state is not SHA256^800000(G). Only private replay can judge it.
    let mut forged: SlotZeroCursor = serde_json::from_value(json).unwrap();
    for _ in 0..7 {
        assert_eq!(proof.advance_slot_zero(&mut forged).unwrap(), None);
    }
    assert_eq!(
        proof.advance_slot_zero(&mut forged).unwrap_err(),
        OriginArtifactError::Cursor
    );
}

#[test]
fn empty_genesis_cannot_mint_an_origin_proof() {
    assert_eq!(
        verify_public_genesis(&[], [1; 32], [2; 32], [3; 32], [4; 32]).unwrap_err(),
        OriginArtifactError::Size,
    );
}

#[test]
fn exact_upgradeable_preload_mints_bound_empty_census_proof() {
    let cfg = genesis(UPGRADEABLE);
    let proof = verify(&cfg).unwrap();
    assert_eq!(proof.program(), program());
    assert_eq!(proof.genesis(), cfg.hash().to_bytes());
    assert_eq!(proof.genesis_config_digest(), cfg.hash().to_bytes());
    assert_eq!(proof.elf_digest(), hash(&elf()));
    let mut expected_census = b"flashpoint-initial-census-v1".to_vec();
    expected_census.extend([0; 16]);
    assert_eq!(proof.initial_census_digest(), hash(&expected_census));
}

#[test]
fn exact_plain_and_legacy_preloads_are_supported() {
    for loader in [PLAIN, LEGACY] {
        assert_eq!(verify(&genesis(loader)).unwrap().elf_digest(), hash(&elf()));
    }
}

#[test]
fn oversized_public_bytes_are_rejected_before_decode() {
    let bytes = vec![0; 4 * 1024 * 1024 + 1];
    assert_eq!(
        verify_public_genesis(&bytes, hash(&bytes), [2; 32], program(), hash(&elf())).unwrap_err(),
        OriginArtifactError::Size,
    );
}

#[test]
fn declared_raw_digest_cannot_hide_modified_file_bytes() {
    let cfg = genesis(UPGRADEABLE);
    let mut bytes = bincode::serialize(&cfg).unwrap();
    let digest = hash(&bytes);
    bytes[0] ^= 1;
    assert_eq!(
        verify_public_genesis(
            &bytes,
            digest,
            cfg.hash().to_bytes(),
            program(),
            hash(&elf())
        )
        .unwrap_err(),
        OriginArtifactError::RawDigest,
    );
}

#[test]
fn canonical_config_hash_must_equal_independent_rpc_genesis() {
    let cfg = genesis(UPGRADEABLE);
    let bytes = bincode::serialize(&cfg).unwrap();
    let mut other_chain = cfg.hash().to_bytes();
    other_chain[0] ^= 1;
    assert_eq!(
        verify_public_genesis(&bytes, hash(&bytes), other_chain, program(), hash(&elf()))
            .unwrap_err(),
        OriginArtifactError::Genesis,
    );
}

#[test]
fn proof_cannot_be_bound_to_another_program() {
    let cfg = genesis(UPGRADEABLE);
    let bytes = bincode::serialize(&cfg).unwrap();
    assert_eq!(
        verify_public_genesis(
            &bytes,
            hash(&bytes),
            cfg.hash().to_bytes(),
            [4; 32],
            hash(&elf())
        )
        .unwrap_err(),
        OriginArtifactError::Program,
    );
}

#[test]
fn exact_elf_digest_includes_every_preloaded_byte() {
    for loader in [UPGRADEABLE, PLAIN, LEGACY] {
        let mut cfg = genesis(loader);
        let key = if loader == UPGRADEABLE {
            programdata()
        } else {
            program()
        };
        cfg.accounts
            .iter_mut()
            .find(|(k, _)| k.to_bytes() == key)
            .unwrap()
            .1
            .data
            .push(0);
        assert_bad(&cfg);
    }
}

#[test]
fn trailing_and_truncated_bytes_cannot_be_canonical_genesis() {
    let cfg = genesis(UPGRADEABLE);
    let canonical = bincode::serialize(&cfg).unwrap();
    let mut trailing = canonical.clone();
    trailing.push(0);
    for bytes in [trailing, canonical[..canonical.len() - 1].to_vec()] {
        assert!(verify_public_genesis(
            &bytes,
            hash(&bytes),
            cfg.hash().to_bytes(),
            program(),
            hash(&elf())
        )
        .is_err());
    }
}

fn replace_encoded_accounts(cfg: &GenesisConfig, altered: &[u8]) -> Vec<u8> {
    let bytes = bincode::serialize(cfg).unwrap();
    let encoded = bincode::serialize(&cfg.accounts).unwrap();
    let offset = bytes
        .windows(encoded.len())
        .position(|v| v == encoded)
        .unwrap();
    [
        bytes[..offset].as_ref(),
        altered,
        &bytes[offset + encoded.len()..],
    ]
    .concat()
}

#[test]
fn unsorted_accounts_are_rejected_even_when_native_decode_accepts_them() {
    let cfg = genesis(UPGRADEABLE);
    let entries: Vec<Vec<u8>> = cfg
        .accounts
        .iter()
        .map(|entry| bincode::serialize(&entry).unwrap())
        .collect();
    assert_eq!(entries.len(), 2);
    let reordered = [2u64.to_le_bytes().as_slice(), &entries[1], &entries[0]].concat();
    let bytes = replace_encoded_accounts(&cfg, &reordered);
    assert_eq!(
        verify_public_genesis(
            &bytes,
            hash(&bytes),
            cfg.hash().to_bytes(),
            program(),
            hash(&elf())
        )
        .unwrap_err(),
        OriginArtifactError::Canonical,
    );
}

#[test]
fn duplicate_accounts_cannot_be_erased_by_native_map_decode() {
    let cfg = genesis(UPGRADEABLE);
    let entries: Vec<Vec<u8>> = cfg
        .accounts
        .iter()
        .map(|entry| bincode::serialize(&entry).unwrap())
        .collect();
    let repeated = [
        3u64.to_le_bytes().as_slice(),
        &entries[0],
        &entries[1],
        &entries[0],
    ]
    .concat();
    let bytes = replace_encoded_accounts(&cfg, &repeated);
    assert_eq!(
        verify_public_genesis(
            &bytes,
            hash(&bytes),
            cfg.hash().to_bytes(),
            program(),
            hash(&elf())
        )
        .unwrap_err(),
        OriginArtifactError::Canonical,
    );
}

#[test]
fn impossible_collection_and_account_data_lengths_stay_bounded() {
    let cfg = genesis(UPGRADEABLE);
    let canonical = bincode::serialize(&cfg).unwrap();
    let huge_map = replace_encoded_accounts(&cfg, &u64::MAX.to_le_bytes());
    let mut huge_data = canonical;
    let account = cfg
        .accounts
        .iter()
        .find(|(k, _)| k.to_bytes() == program())
        .unwrap()
        .1;
    let encoded = bincode::serialize(account).unwrap();
    let offset = huge_data
        .windows(encoded.len())
        .position(|v| v == encoded)
        .unwrap();
    // Account's native bincode encoding is lamports followed by its byte-buffer length.
    huge_data[offset + 8..offset + 16].copy_from_slice(&u64::MAX.to_le_bytes());
    for bytes in [huge_map, huge_data] {
        assert!(verify_public_genesis(
            &bytes,
            hash(&bytes),
            cfg.hash().to_bytes(),
            program(),
            hash(&elf())
        )
        .is_err());
    }
}

#[test]
fn absent_preloaded_program_does_not_prove_later_deployment() {
    let mut cfg = genesis(UPGRADEABLE);
    cfg.accounts.retain(|k, _| k.to_bytes() != program());
    assert_bad(&cfg);
}

#[test]
fn absent_programdata_does_not_prove_preloaded_elf() {
    let mut cfg = genesis(UPGRADEABLE);
    cfg.accounts.retain(|k, _| k.to_bytes() != programdata());
    assert_bad(&cfg);
}

#[test]
fn program_must_be_executable_and_owned_by_approved_loader() {
    for bad_owner in [false, true] {
        let mut cfg = genesis(UPGRADEABLE);
        let a = cfg
            .accounts
            .iter_mut()
            .find(|(k, _)| k.to_bytes() == program())
            .unwrap()
            .1;
        if bad_owner {
            a.owner = encoded_key([9; 32]).parse().unwrap();
        } else {
            a.executable = false;
        }
        assert_bad(&cfg);
    }
}

#[test]
fn programdata_reference_must_be_the_canonical_loader_pda() {
    let mut cfg = genesis(UPGRADEABLE);
    cfg.accounts
        .iter_mut()
        .find(|(k, _)| k.to_bytes() == program())
        .unwrap()
        .1
        .data[4..36]
        .copy_from_slice(&[9; 32]);
    assert_bad(&cfg);
}

#[test]
fn programdata_slot_after_genesis_is_not_origin_zero() {
    let mut cfg = genesis(UPGRADEABLE);
    cfg.accounts
        .iter_mut()
        .find(|(k, _)| k.to_bytes() == programdata())
        .unwrap()
        .1
        .data[4..12]
        .copy_from_slice(&1u64.to_le_bytes());
    assert_bad(&cfg);
}

#[test]
fn malformed_loader_metadata_never_mints_an_elf_proof() {
    for case in 0..8 {
        let mut cfg = genesis(UPGRADEABLE);
        let a = cfg
            .accounts
            .iter_mut()
            .find(|(k, _)| k.to_bytes() == programdata())
            .unwrap()
            .1;
        match case {
            0 => a.owner = encoded_key([9; 32]).parse().unwrap(),
            1 => a.executable = true,
            2 => a.data[..4].copy_from_slice(&2u32.to_le_bytes()),
            3 => a.data[12] = 2,
            4 => a.data[13] = 1,
            5 => a.data.truncate(44),
            6 => {
                cfg.accounts
                    .iter_mut()
                    .find(|(k, _)| k.to_bytes() == program())
                    .unwrap()
                    .1
                    .data
                    .push(0);
            }
            _ => {
                cfg.accounts
                    .iter_mut()
                    .find(|(k, _)| k.to_bytes() == program())
                    .unwrap()
                    .1
                    .data[..4]
                    .copy_from_slice(&3u32.to_le_bytes());
            }
        }
        assert_bad(&cfg);
    }
}

#[test]
fn existing_program_owned_genesis_accounts_disprove_empty_census() {
    let mut cfg = genesis(UPGRADEABLE);
    let a = cfg
        .accounts
        .entry(encoded_key([11; 32]).parse().unwrap())
        .or_default();
    a.owner = encoded_key(program()).parse().unwrap();
    assert_eq!(
        verify(&cfg).unwrap_err(),
        OriginArtifactError::InitialAccounts
    );
}

#[test]
fn program_owned_reward_pool_also_disproves_empty_census() {
    let mut cfg = genesis(UPGRADEABLE);
    let a = cfg
        .rewards_pools
        .entry(encoded_key([11; 32]).parse().unwrap())
        .or_default();
    a.owner = encoded_key(program()).parse().unwrap();
    assert_eq!(
        verify(&cfg).unwrap_err(),
        OriginArtifactError::InitialAccounts
    );
}

#[test]
fn native_processor_cannot_replace_preloaded_program_identity() {
    let mut cfg = genesis(UPGRADEABLE);
    cfg.native_instruction_processors
        .push(("collision".into(), encoded_key(program()).parse().unwrap()));
    assert_bad(&cfg);
}

#[test]
fn reward_pools_cannot_shadow_program_or_programdata_preload() {
    for key in [program(), programdata()] {
        let mut cfg = genesis(UPGRADEABLE);
        let account = cfg
            .accounts
            .iter()
            .find(|(k, _)| k.to_bytes() == key)
            .unwrap()
            .1
            .clone();
        cfg.rewards_pools
            .insert(encoded_key(key).parse().unwrap(), account);
        assert_eq!(verify(&cfg).unwrap_err(), OriginArtifactError::Preload);
    }
}

#[test]
fn native_processor_cannot_shadow_canonical_programdata_preload() {
    let mut cfg = genesis(UPGRADEABLE);
    cfg.native_instruction_processors.push((
        "collision".into(),
        encoded_key(programdata()).parse().unwrap(),
    ));
    assert_eq!(verify(&cfg).unwrap_err(), OriginArtifactError::Preload);
}

#[test]
fn elf_must_have_the_exact_supported_header_not_embedded_magic() {
    for case in 0..3 {
        let mut cfg = genesis(PLAIN);
        let a = cfg
            .accounts
            .iter_mut()
            .find(|(k, _)| k.to_bytes() == program())
            .unwrap()
            .1;
        match case {
            0 => a.data.truncate(63),
            1 => a.data[0] = 0,
            _ => a.data = [vec![0; 4], elf()].concat(),
        }
        let expected = hash(&a.data);
        let bytes = bincode::serialize(&cfg).unwrap();
        assert!(verify_public_genesis(
            &bytes,
            hash(&bytes),
            cfg.hash().to_bytes(),
            program(),
            expected
        )
        .is_err());
    }
}


#[test]
fn local_preload_tick_profile_is_derived_from_native_bytes() {
    for ticks in [8, 64] {
        let mut cfg = genesis(UPGRADEABLE);
        cfg.ticks_per_slot = ticks;
        let proof = verify(&cfg).unwrap();
        assert_eq!(proof.ticks_per_slot(), ticks);
        assert_eq!(proof.genesis(), cfg.hash().to_bytes());
        assert_eq!(proof.artifact_digest(), hash(&bincode::serialize(&cfg).unwrap()));
    }
}

#[test]
fn local_preload_tick_change_refuses_original_rpc_and_artifact_bindings() {
    let mut eight = genesis(UPGRADEABLE);
    eight.ticks_per_slot = 8;
    let old = bincode::serialize(&eight).unwrap();
    let mut sixty_four = eight.clone();
    sixty_four.ticks_per_slot = 64;
    let new = bincode::serialize(&sixty_four).unwrap();
    assert_ne!(hash(&old), hash(&new));
    assert_ne!(eight.hash(), sixty_four.hash());
    assert_eq!(verify_public_genesis(&new, hash(&old), sixty_four.hash().to_bytes(),
        program(), hash(&elf())).unwrap_err(), OriginArtifactError::RawDigest);
    assert_eq!(verify_public_genesis(&new, hash(&new), eight.hash().to_bytes(),
        program(), hash(&elf())).unwrap_err(), OriginArtifactError::Genesis);
}
