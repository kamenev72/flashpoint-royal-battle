//! CP2 O1 ProgramData fixture reused by later local market tests.

use flashpoint_market::ID;
use litesvm::LiteSVM;
use sha2::{Digest, Sha256};
use solana_pubkey::{pubkey, Pubkey};
use std::path::PathBuf;

const LOADER_V3: Pubkey = pubkey!("BPFLoaderUpgradeab1e11111111111111111111111");

/// Identity returned only after the current target's keeper pin has matched.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeeperArtifactIdentity {
    sha256: String,
    bytes: usize,
}

impl KeeperArtifactIdentity {
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeeperArtifactRefusal {
    UnsupportedPlatform,
    MalformedElf,
    IdentityMismatch,
}

#[derive(Clone, Copy)]
enum KeeperPlatform {
    LinuxGnuX86_64,
    Darwin64,
    Unsupported,
}

fn keeper_pin(platform: KeeperPlatform) -> Result<(&'static str, usize), KeeperArtifactRefusal> {
    match platform {
        KeeperPlatform::LinuxGnuX86_64 => Ok((
            "0c564bf72ec843c6fa080cb39ad2d30a1aae555a7161b14c19ab7b188717d763",
            937400,
        )),
        KeeperPlatform::Darwin64 => Ok((
            "ba5a8ef518a85712393ffe955cb33a97b66b8fd990f98cc8b1840f05fb921207",
            937408,
        )),
        KeeperPlatform::Unsupported => Err(KeeperArtifactRefusal::UnsupportedPlatform),
    }
}

/// The Battle program ELF (`scripts/build-sbf.sh battle`). Linux only: no Mac build is pinned
/// yet (FP-065), so a Mac refuses, and the program-sbf check fails there, until one is added.
fn battle_pin(platform: KeeperPlatform) -> Result<(&'static str, usize), KeeperArtifactRefusal> {
    match platform {
        KeeperPlatform::LinuxGnuX86_64 => Ok((
            "e0814208f4e0ac325f5913fd3ba26ed52aebdb76c5fb53d412530c876d51e6cf",
            408120,
        )),
        KeeperPlatform::Darwin64 | KeeperPlatform::Unsupported => {
            Err(KeeperArtifactRefusal::UnsupportedPlatform)
        }
    }
}

type Pin = fn(KeeperPlatform) -> Result<(&'static str, usize), KeeperArtifactRefusal>;

fn keeper_artifact_identity_for(
    bytes: &[u8],
    platform: KeeperPlatform,
) -> Result<KeeperArtifactIdentity, KeeperArtifactRefusal> {
    artifact_identity_for(bytes, platform, keeper_pin)
}

fn artifact_identity_for(
    bytes: &[u8],
    platform: KeeperPlatform,
    pin: Pin,
) -> Result<KeeperArtifactIdentity, KeeperArtifactRefusal> {
    let (expected_sha256, expected_bytes) = pin(platform)?;
    if bytes.len() < 64 || !bytes.starts_with(b"\x7fELF\x02") {
        return Err(KeeperArtifactRefusal::MalformedElf);
    }
    let sha256 = format!("{:x}", Sha256::digest(bytes));
    if bytes.len() != expected_bytes || sha256 != expected_sha256 {
        return Err(KeeperArtifactRefusal::IdentityMismatch);
    }
    Ok(KeeperArtifactIdentity {
        sha256,
        bytes: bytes.len(),
    })
}

/// Admit only the fixed keeper fixture for the compile-time host target.
/// Callers cannot select a platform or provide an expected hash.
pub fn keeper_artifact_identity(
    bytes: &[u8],
) -> Result<KeeperArtifactIdentity, KeeperArtifactRefusal> {
    keeper_artifact_identity_for(bytes, host_platform())
}

/// Admit only the pinned Battle ELF for the compile-time host target.
pub fn battle_artifact_identity(
    bytes: &[u8],
) -> Result<KeeperArtifactIdentity, KeeperArtifactRefusal> {
    artifact_identity_for(bytes, host_platform(), battle_pin)
}

fn host_platform() -> KeeperPlatform {
    if cfg!(all(
        target_os = "linux",
        target_env = "gnu",
        target_arch = "x86_64",
        target_pointer_width = "64"
    )) {
        KeeperPlatform::LinuxGnuX86_64
    } else if cfg!(all(target_os = "macos", target_pointer_width = "64")) {
        KeeperPlatform::Darwin64
    } else {
        KeeperPlatform::Unsupported
    }
}

pub fn verified_elf() -> Vec<u8> {
    let path = PathBuf::from(std::env::var("SBF_OUT_DIR").expect("source scripts/env.sh"))
        .join("flashpoint_market.so");
    let bytes = std::fs::read(&path).expect("CP2 SBF artifact");
    assert!(!bytes.is_empty(), "empty SBF artifact");
    let expected = Sha256::digest(&bytes);
    let reread = std::fs::read(&path).expect("stable CP2 SBF artifact");
    assert_eq!(
        expected,
        Sha256::digest(&reread),
        "SBF artifact changed after hash"
    );
    bytes
}

pub fn load_market() -> (LiteSVM, Vec<u8>) {
    let bytes = verified_elf();
    let mut svm = LiteSVM::new();
    svm.add_program(ID, &bytes).expect("load CP2 market ELF");
    (svm, bytes)
}

pub fn program_data_address(program_id: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[program_id.as_ref()], &LOADER_V3).0
}

// LiteSVM 0.12 loads ELF as ProgramData with authority=None. This test-only
// helper changes only the serialized authority field while preserving the ELF.
pub fn set_upgrade_authority(svm: &mut LiteSVM, program_id: &Pubkey, authority: &Pubkey) -> Pubkey {
    let address = program_data_address(program_id);
    let mut account = svm.get_account(&address).expect("loader-v3 ProgramData");
    assert!(account.data.len() >= 45, "short ProgramData");
    assert_eq!(&account.data[0..4], &3_u32.to_le_bytes(), "ProgramData tag");
    account.data[12] = 1; // bincode Option::Some
    account.data[13..45].copy_from_slice(authority.as_ref());
    svm.set_account(address, account)
        .expect("set test ProgramData authority");
    address
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn darwin_pin_matches_mac_build() {
        // The Mac pin comes from scripts/build-sbf.sh on a Mac; elsewhere the selection is simulated.
        assert_eq!(
            keeper_pin(KeeperPlatform::Darwin64),
            Ok((
                "ba5a8ef518a85712393ffe955cb33a97b66b8fd990f98cc8b1840f05fb921207",
                937408
            ))
        );
        let bytes = verified_elf();
        let simulated_darwin = keeper_artifact_identity_for(&bytes, KeeperPlatform::Darwin64);
        if cfg!(all(target_os = "macos", target_pointer_width = "64")) {
            assert!(simulated_darwin.is_ok());
        } else {
            assert_eq!(
                simulated_darwin,
                Err(KeeperArtifactRefusal::IdentityMismatch)
            );
        }
    }

    #[test]
    fn battle_pin_is_linux_only() {
        let (sha, bytes) = battle_pin(KeeperPlatform::LinuxGnuX86_64).unwrap();
        assert!(sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(bytes > 0);
        for platform in [KeeperPlatform::Darwin64, KeeperPlatform::Unsupported] {
            assert_eq!(
                battle_pin(platform),
                Err(KeeperArtifactRefusal::UnsupportedPlatform)
            );
        }
        let mut elf = vec![0; bytes];
        elf[..5].copy_from_slice(b"\x7fELF\x02");
        assert_eq!(
            artifact_identity_for(&elf, KeeperPlatform::LinuxGnuX86_64, battle_pin),
            Err(KeeperArtifactRefusal::IdentityMismatch)
        );
    }

    #[test]
    fn unsupported_platform_refuses() {
        let mut elf = [0; 64];
        elf[..5].copy_from_slice(b"\x7fELF\x02");
        for bytes in [elf.as_slice(), b"".as_slice()] {
            assert_eq!(
                keeper_artifact_identity_for(bytes, KeeperPlatform::Unsupported),
                Err(KeeperArtifactRefusal::UnsupportedPlatform)
            );
        }
    }
}
