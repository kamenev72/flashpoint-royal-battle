//! Public synthetic controls for the single keeper artifact admission owner.
#![cfg(all(
    target_os = "linux",
    target_env = "gnu",
    target_arch = "x86_64",
    target_pointer_width = "64"
))]
#![allow(dead_code)]
#[path = "common/keeper_fixture.rs"]
mod keeper_fixture;
#[path = "common/public_corpus.rs"]
mod public_corpus;
#[path = "common/corpus_acceptance.rs"]
mod corpus_acceptance;

use keeper_fixture::KeeperFixture;
use local_harness::program_fixture::{
    keeper_artifact_identity, verified_elf, KeeperArtifactRefusal,
};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

#[test]
fn linux_fixture_is_exactly_pinned() {
    let bytes = verified_elf();
    let identity = keeper_artifact_identity(&bytes).expect("pinned Linux keeper ELF");
    assert_eq!(identity.sha256(), "0c564bf72ec843c6fa080cb39ad2d30a1aae555a7161b14c19ab7b188717d763");
    assert_eq!(identity.bytes(), 937400);
    let _: fn(&[u8]) -> _ = keeper_artifact_identity;
}

#[test]
fn mutated_linux_elf_refuses() {
    let original = verified_elf();
    for offset in [0, 4, 64, original.len() / 2, original.len() - 1] {
        let mut bytes = original.clone();
        bytes[offset] ^= 1;
        assert!(keeper_artifact_identity(&bytes).is_err(), "mutated ELF admitted");
    }
    let mut extended = original.clone();
    extended.push(0);
    assert_eq!(keeper_artifact_identity(&extended), Err(KeeperArtifactRefusal::IdentityMismatch));
    assert!(keeper_artifact_identity(&original[..original.len() - 1]).is_err());
}

#[test]
fn malformed_elf_refuses() {
    for bytes in [b"".as_slice(), b"ELF", b"\x7fELF\x02"] {
        assert_eq!(keeper_artifact_identity(bytes), Err(KeeperArtifactRefusal::MalformedElf));
    }
    let mut bytes = vec![0; 937400];
    bytes[..5].copy_from_slice(b"\x7fELF\x01");
    assert_eq!(keeper_artifact_identity(&bytes), Err(KeeperArtifactRefusal::MalformedElf));
}

#[test]
fn acceptance_identity_matches_loaded_bytes() {
    let fixture = KeeperFixture::synthetic();
    let bytes = verified_elf();
    let identity = fixture.artifact_identity();
    assert_eq!(identity.sha256(), format!("{:x}", Sha256::digest(&bytes)));
    assert_eq!(identity.bytes(), bytes.len());
    let acceptance = corpus_acceptance::artifact_acceptance(identity);
    assert_eq!(acceptance["elf_sha256"], identity.sha256());
    assert_eq!(acceptance["elf_bytes"], bytes.len());
}

#[test]
fn failed_admission_has_no_acceptance() {
    let mut bytes = verified_elf();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    let acceptance = keeper_artifact_identity(&bytes)
        .map(|identity| corpus_acceptance::artifact_acceptance(&identity));
    assert_eq!(acceptance, Err(KeeperArtifactRefusal::IdentityMismatch));

    // Exercise the actual financial fixture caller with a changed ELF as well.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.local/fp052/tmp");
    std::fs::create_dir_all(&root).unwrap();
    let directory = root.join(format!("refused-elf-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(directory.join("flashpoint_market.so"), bytes).unwrap();
    let original = std::env::var_os("SBF_OUT_DIR").unwrap();
    std::env::set_var("SBF_OUT_DIR", &directory);
    let fixture = std::panic::catch_unwind(KeeperFixture::synthetic);
    std::env::set_var("SBF_OUT_DIR", original);
    std::fs::remove_dir_all(directory).unwrap();
    assert!(fixture.is_err(), "refused bytes produced a financial fixture");
}
