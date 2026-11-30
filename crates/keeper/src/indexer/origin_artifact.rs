//! Independent verification of a bounded, public validator genesis artifact.
//! Transport, path custody, current RPC state and history admission remain caller-owned.
use anchor_lang::prelude::Pubkey;
use bincode::Options;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use solana_genesis_config::GenesisConfig;

const MAX_PUBLIC_GENESIS_BYTES: usize = 4 * 1024 * 1024;
const MAX_SLOT_ZERO_HASHES: u64 = 16_777_216;
const SLOT_ZERO_HASHES_PER_CALL: u64 = 100_000;
const SLOT_ZERO_CURSOR_VERSION: u64 = 1;
const UPGRADEABLE_LOADER: &str = "BPFLoaderUpgradeab1e11111111111111111111111";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OriginArtifactError {
    Size,
    RawDigest,
    Decode,
    Canonical,
    Genesis,
    Program,
    InitialAccounts,
    Preload,
    Ticks,
    Cursor,
}

/// Native genesis absence, not proof of later deployment or history coverage.
/// Fields and the replay memo are private and this proof is not deserializable.
#[derive(Clone, Debug)]
pub struct VerifiedExternalGenesis {
    genesis: [u8; 32],
    program: [u8; 32],
    programdata: [u8; 32],
    artifact_digest: [u8; 32],
    ticks_per_slot: u64,
    hashes_per_tick: u64,
    total_hashes: u64,
    verified_hashes: u64,
    verified_state: [u8; 32],
}

/// Bounded Store continuation data. Decoding this cursor grants no proof: a
/// fresh native proof replays its claimed progress before returning an anchor.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotZeroCursor {
    version: u64,
    genesis: [u8; 32],
    program: [u8; 32],
    artifact_digest: [u8; 32],
    total_hashes: u64,
    completed_hashes: u64,
    state: [u8; 32],
}

impl SlotZeroCursor {
    pub fn hash_steps_done(&self) -> u64 {
        self.completed_hashes
    }
}

impl VerifiedExternalGenesis {
    pub fn genesis(&self) -> [u8; 32] {
        self.genesis
    }

    pub fn program(&self) -> [u8; 32] {
        self.program
    }

    pub fn programdata(&self) -> [u8; 32] {
        self.programdata
    }

    pub fn artifact_digest(&self) -> [u8; 32] {
        self.artifact_digest
    }

    pub fn ticks_per_slot(&self) -> u64 {
        self.ticks_per_slot
    }

    pub fn hashes_per_tick(&self) -> u64 {
        self.hashes_per_tick
    }

    pub fn hash_steps_total(&self) -> u64 {
        self.total_hashes
    }

    pub fn begin_slot_zero(&self) -> SlotZeroCursor {
        SlotZeroCursor {
            version: SLOT_ZERO_CURSOR_VERSION,
            genesis: self.genesis,
            program: self.program,
            artifact_digest: self.artifact_digest,
            total_hashes: self.total_hashes,
            completed_hashes: 0,
            state: self.genesis,
        }
    }

    /// Derive H0 under independently admitted native ticks-only slot-zero
    /// semantics. Unknown runtime/construction must be rejected by the caller.
    /// At most 100000 SHA256 steps occur, including replay of saved progress.
    /// Retain this proof while restart validation spans several calls; None
    /// may mean validation is still running and need not advance the cursor.
    pub fn advance_slot_zero(
        &mut self,
        cursor: &mut SlotZeroCursor,
    ) -> Result<Option<[u8; 32]>, OriginArtifactError> {
        if cursor.version != SLOT_ZERO_CURSOR_VERSION
            || cursor.genesis != self.genesis
            || cursor.program != self.program
            || cursor.artifact_digest != self.artifact_digest
            || cursor.total_hashes != self.total_hashes
            || cursor.completed_hashes > self.total_hashes
            || (cursor.completed_hashes == 0 && cursor.state != self.genesis)
        {
            return Err(OriginArtifactError::Cursor);
        }
        if cursor.completed_hashes < self.verified_hashes {
            // A previous valid Store cursor may be replayed, never trusted.
            self.verified_hashes = 0;
            self.verified_state = self.genesis;
        }
        let replay_steps =
            (cursor.completed_hashes - self.verified_hashes).min(SLOT_ZERO_HASHES_PER_CALL);
        self.hash_steps(replay_steps);
        if self.verified_hashes != cursor.completed_hashes {
            return Ok(None);
        }
        if self.verified_state != cursor.state {
            return Err(OriginArtifactError::Cursor);
        }
        let steps = (self.total_hashes - self.verified_hashes)
            .min(SLOT_ZERO_HASHES_PER_CALL - replay_steps);
        self.hash_steps(steps);
        cursor.completed_hashes = self.verified_hashes;
        cursor.state = self.verified_state;
        Ok((self.verified_hashes == self.total_hashes).then_some(self.verified_state))
    }

    fn hash_steps(&mut self, steps: u64) {
        for _ in 0..steps {
            self.verified_state = Sha256::digest(self.verified_state).into();
        }
        self.verified_hashes += steps;
    }
}

/// Only this module's native decoder can construct the proof. It proves initial
/// public bytes, not completeness of later pagination or current RPC receipts.
#[derive(Clone, Debug)]
pub struct VerifiedPublicGenesis {
    genesis: [u8; 32],
    ticks_per_slot: u64,
    program: [u8; 32],
    artifact_digest: [u8; 32],
    elf_digest: [u8; 32],
    elf_byte_length: u64,
    upgradeable_preload: Option<VerifiedUpgradeableGenesisPreload>,
    initial_census_digest: [u8; 32],
}

/// Metadata derived only by the native genesis decoder. An immutable preload
/// has an actual None authority, never a substituted expected public key.
#[derive(Clone, Debug)]
pub struct VerifiedUpgradeableGenesisPreload {
    program_data: [u8; 32],
    slot: u64,
    upgrade_authority: Option<[u8; 32]>,
}
impl VerifiedUpgradeableGenesisPreload {
    pub fn program_data(&self) -> [u8; 32] {
        self.program_data
    }
    pub fn slot(&self) -> u64 {
        self.slot
    }
    pub fn upgrade_authority(&self) -> Option<[u8; 32]> {
        self.upgrade_authority
    }
}

impl VerifiedPublicGenesis {
    /// Actual decoded native value; no clock/finality or later history claim.
    pub fn ticks_per_slot(&self) -> u64 {
        self.ticks_per_slot
    }
    pub fn genesis(&self) -> [u8; 32] {
        self.genesis
    }

    pub fn genesis_config_digest(&self) -> [u8; 32] {
        self.genesis
    }

    pub fn program(&self) -> [u8; 32] {
        self.program
    }

    pub fn elf_digest(&self) -> [u8; 32] {
        self.elf_digest
    }

    pub fn artifact_digest(&self) -> [u8; 32] {
        self.artifact_digest
    }

    pub fn elf_byte_length(&self) -> u64 {
        self.elf_byte_length
    }

    pub fn upgradeable_preload(&self) -> Option<&VerifiedUpgradeableGenesisPreload> {
        self.upgradeable_preload.as_ref()
    }

    pub fn initial_census_digest(&self) -> [u8; 32] {
        self.initial_census_digest
    }
}

/// Shared native codec for both local preload and external absence proofs.
fn decode_public_genesis(
    bytes: &[u8],
    expected_raw_sha256: [u8; 32],
    expected_genesis: [u8; 32],
    program: [u8; 32],
) -> Result<GenesisConfig, OriginArtifactError> {
    if bytes.is_empty() || bytes.len() > MAX_PUBLIC_GENESIS_BYTES {
        return Err(OriginArtifactError::Size);
    }
    if <[u8; 32]>::from(Sha256::digest(bytes)) != expected_raw_sha256 {
        return Err(OriginArtifactError::RawDigest);
    }
    if program != market_client::ID.to_bytes() {
        return Err(OriginArtifactError::Program);
    }
    let options = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(MAX_PUBLIC_GENESIS_BYTES as u64)
        .reject_trailing_bytes();
    // The bounded slice reader checks byte-buffer lengths before allocation.
    let config: GenesisConfig = options
        .deserialize(bytes)
        .map_err(|_| OriginArtifactError::Decode)?;
    let canonical = options
        .serialize(&config)
        .map_err(|_| OriginArtifactError::Canonical)?;
    if canonical != bytes {
        return Err(OriginArtifactError::Canonical);
    }
    let genesis = config.hash().to_bytes();
    if genesis != expected_genesis || genesis == [0; 32] {
        return Err(OriginArtifactError::Genesis);
    }
    Ok(config)
}

fn reject_initial_program_owned_accounts(
    config: &GenesisConfig,
    program: [u8; 32],
) -> Result<(), OriginArtifactError> {
    if config
        .accounts
        .values()
        .chain(config.rewards_pools.values())
        .any(|account| account.owner.to_bytes() == program)
    {
        return Err(OriginArtifactError::InitialAccounts);
    }
    Ok(())
}

fn canonical_programdata(program: [u8; 32]) -> Result<[u8; 32], OriginArtifactError> {
    let upgradeable: Pubkey = UPGRADEABLE_LOADER
        .parse()
        .map_err(|_| OriginArtifactError::Preload)?;
    Ok(Pubkey::find_program_address(&[&program], &upgradeable)
        .0
        .to_bytes())
}

/// Decode canonical native GenesisConfig and prove the fixed address has no
/// genesis incarnation. Runtime semantics and full later history are separate.
pub fn verify_external_genesis(
    bytes: &[u8],
    expected_raw_sha256: [u8; 32],
    expected_genesis: [u8; 32],
    program: [u8; 32],
) -> Result<VerifiedExternalGenesis, OriginArtifactError> {
    let config = decode_public_genesis(bytes, expected_raw_sha256, expected_genesis, program)?;
    reject_initial_program_owned_accounts(&config, program)?;
    let programdata = canonical_programdata(program)?;
    if config
        .accounts
        .keys()
        .chain(config.rewards_pools.keys())
        .any(|key| [program, programdata].contains(&key.to_bytes()))
        || config
            .native_instruction_processors
            .iter()
            .any(|(_, key)| [program, programdata].contains(&key.to_bytes()))
    {
        return Err(OriginArtifactError::Preload);
    }
    let ticks_per_slot = config.ticks_per_slot;
    let hashes_per_tick = config.poh_config.hashes_per_tick.unwrap_or(0);
    let total_hashes = ticks_per_slot
        .checked_mul(hashes_per_tick)
        .filter(|total| ticks_per_slot != 0 && *total <= MAX_SLOT_ZERO_HASHES)
        .ok_or(OriginArtifactError::Ticks)?;
    Ok(VerifiedExternalGenesis {
        genesis: expected_genesis,
        program,
        programdata,
        artifact_digest: expected_raw_sha256,
        ticks_per_slot,
        hashes_per_tick,
        total_hashes,
        verified_hashes: 0,
        verified_state: expected_genesis,
    })
}

/// Decode the exact Agave 3.1.10 native GenesisConfig format, reject lossy map
/// normalization and bind its native canonical hash to the independent RPC hash.
pub fn verify_public_genesis(
    bytes: &[u8],
    expected_raw_sha256: [u8; 32],
    expected_genesis: [u8; 32],
    program: [u8; 32],
    expected_elf_sha256: [u8; 32],
) -> Result<VerifiedPublicGenesis, OriginArtifactError> {
    let config = decode_public_genesis(bytes, expected_raw_sha256, expected_genesis, program)?;
    let genesis = expected_genesis;
    reject_initial_program_owned_accounts(&config, program)?;
    let upgradeable: Pubkey = UPGRADEABLE_LOADER
        .parse()
        .map_err(|_| OriginArtifactError::Preload)?;
    let programdata = canonical_programdata(program)?;
    if config
        .native_instruction_processors
        .iter()
        .any(|(_, key)| [program, programdata].contains(&key.to_bytes()))
        || config
            .rewards_pools
            .keys()
            .any(|key| [program, programdata].contains(&key.to_bytes()))
    {
        return Err(OriginArtifactError::Preload);
    }
    let account = config
        .accounts
        .iter()
        .find(|(key, _)| key.to_bytes() == program)
        .map(|(_, account)| account)
        .ok_or(OriginArtifactError::Preload)?;
    if !account.executable {
        return Err(OriginArtifactError::Preload);
    }
    let plain: Pubkey = "BPFLoader2111111111111111111111111111111111"
        .parse()
        .map_err(|_| OriginArtifactError::Preload)?;
    let legacy: Pubkey = "BPFLoader1111111111111111111111111111111111"
        .parse()
        .map_err(|_| OriginArtifactError::Preload)?;
    let mut upgradeable_preload = None;
    let elf = if account.owner.to_bytes() == upgradeable.to_bytes() {
        // The existing history owner pins loader-v3-interface 6.1.1 metadata.
        if account.data.len() != 36 || account.data[..4] != 2u32.to_le_bytes() {
            return Err(OriginArtifactError::Preload);
        }
        if account.data[4..36] != programdata {
            return Err(OriginArtifactError::Preload);
        }
        let data = config
            .accounts
            .iter()
            .find(|(key, _)| key.to_bytes() == programdata)
            .map(|(_, account)| account)
            .ok_or(OriginArtifactError::Preload)?;
        if data.owner.to_bytes() != upgradeable.to_bytes()
            || data.executable
            || data.data.len() < 45
            || data.data[..4] != 3u32.to_le_bytes()
            || data.data[4..12] != 0u64.to_le_bytes()
            || data.data[12] > 1
            || (data.data[12] == 0 && data.data[13..45].iter().any(|byte| *byte != 0))
        {
            return Err(OriginArtifactError::Preload);
        }
        upgradeable_preload = Some(VerifiedUpgradeableGenesisPreload {
            program_data: programdata,
            slot: 0,
            upgrade_authority: (data.data[12] == 1).then(|| {
                data.data[13..45]
                    .try_into()
                    .expect("checked native metadata")
            }),
        });
        &data.data[45..]
    } else if account.owner.to_bytes() == plain.to_bytes()
        || account.owner.to_bytes() == legacy.to_bytes()
    {
        account.data.as_slice()
    } else {
        return Err(OriginArtifactError::Preload);
    };
    if elf.len() < 64
        || elf[..7] != *b"\x7fELF\x02\x01\x01"
        || <[u8; 32]>::from(Sha256::digest(elf)) != expected_elf_sha256
        || expected_elf_sha256 == [0; 32]
    {
        return Err(OriginArtifactError::Preload);
    }
    Ok(VerifiedPublicGenesis {
        genesis,
        ticks_per_slot: config.ticks_per_slot,
        program,
        artifact_digest: expected_raw_sha256,
        elf_digest: expected_elf_sha256,
        elf_byte_length: elf.len() as u64,
        upgradeable_preload,
        initial_census_digest: super::history::initial_census_digest(),
    })
}
