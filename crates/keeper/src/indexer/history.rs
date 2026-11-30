//! Pure history policy. Callers own source authentication, persistence and transport.
use super::SemanticEventKey;
use crate::rpc::{AddressSignature, HashBytes, PubkeyBytes, SignatureBytes};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, PathBuf};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OriginManifest {
    pub version: u16,
    pub genesis: HashBytes,
    pub program: PubkeyBytes,
    pub usdc_mint: PubkeyBytes,
    pub abi_digest: HashBytes,
    pub origin_slot: u64,
    pub origin_signature: Option<SignatureBytes>,
    pub proof: OriginProof,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OriginProof {
    ControlledLocalGenesis {
        elf_digest: HashBytes,
        genesis_config_digest: HashBytes,
        initial_census_digest: HashBytes,
    },
    ControlledLocalGenesisArtifact {
        elf_digest: HashBytes,
        genesis_config_digest: HashBytes,
        initial_census_digest: HashBytes,
        public_genesis: PublicGenesisArtifact,
    },
    /// Expected external bindings only; neither a local witness nor admission.
    ExternalArchiveGenesis {
        public_genesis: PublicGenesisArtifact,
        native_codec: String,
        declaration: ExternalArchiveDeclaration,
        profile: crate::reconcile::DevnetProfileBindings,
    },
    ExternalUnknown,
}
/// Public file declaration, never an origin witness or decoder proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicGenesisArtifact {
    pub path: PathBuf,
    pub raw_sha256: HashBytes,
    pub byte_length: u64,
}
const MAX_PUBLIC_GENESIS_BYTES: u64 = 4 * 1024 * 1024;
impl PublicGenesisArtifact {
    pub(crate) fn validate_declaration(&self) -> Result<(), OriginProbeError> {
        let name = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(OriginProbeError::Source)?;
        if !self.path.is_absolute()
            || self
                .path
                .components()
                .any(|part| !matches!(part, Component::RootDir | Component::Normal(_)))
            || name.starts_with('.')
            || !(name == "public-genesis.bin" || name.ends_with(".public-genesis.bin"))
            || !(1..=MAX_PUBLIC_GENESIS_BYTES).contains(&self.byte_length)
        {
            return Err(OriginProbeError::Source);
        }
        Ok(())
    }
}
/// Produced only after the caller independently verifies genesis preload artifacts,
/// the initial account set and absence of pre-genesis history. Not a declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OriginWitness {
    pub genesis: HashBytes,
    pub program: PubkeyBytes,
    pub abi_digest: HashBytes,
    pub elf_digest: HashBytes,
    pub slot: u64,
    pub signature: Option<SignatureBytes>,
    pub genesis_config_digest: HashBytes,
    pub initial_census_digest: HashBytes,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StreamKey {
    Market(PubkeyBytes),
    Subject(PubkeyBytes),
}
#[derive(Clone, Debug)]
pub struct CensusTarget {
    pub stream: StreamKey,
    pub sequence: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryBlocker {
    Pruned,
    NullReceipt,
    PageCap,
    UnknownContext,
    MissingAnchor,
}
#[derive(Clone, Debug)]
pub struct PrefixEvidence {
    pub genesis: HashBytes,
    pub program: PubkeyBytes,
    pub abi_digest: HashBytes,
    pub local_elf_digest: Option<HashBytes>,
    pub origin_witness: Option<OriginWitness>,
    pub census_slot: u64,
    pub census_complete: bool,
    pub census_targets: Vec<CensusTarget>,
    pub events: Vec<SemanticEventKey>,
    pub unresolved_slots: Vec<u64>,
    pub blockers: Vec<HistoryBlocker>,
    pub scan_endpoint: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryError {
    Origin,
    Binding,
    Incomplete,
    Sequence,
    Conflict,
    Pagination,
    MissingOrdinal,
}
#[derive(Clone, Debug)]
pub enum ScanMode {
    ScanToOrigin,
    Incremental { anchor: AddressSignature },
}
#[derive(Clone, Debug)]
pub struct PageRequest {
    pub mode: ScanMode,
    pub before: Option<SignatureBytes>,
}
#[derive(Clone, Debug)]
pub struct PagePlan {
    pub discovered: Vec<AddressSignature>,
    pub next_before: Option<SignatureBytes>,
    pub anchor_witness: Option<AddressSignature>,
    pub scan_endpoint: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CausalEvent {
    pub key: SemanticEventKey,
    pub slot: u64,
    pub block_ordinal: Option<u32>,
    pub outer_index: u16,
    pub inner_ordinal: u16,
}
/// Stable domain-separated digest of the exact declaration, never admission proof.
pub fn manifest_digest(m: &OriginManifest) -> HashBytes {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"flashpoint-origin-v1");
    h.update(m.version.to_be_bytes());
    for bytes in [&m.genesis, &m.program, &m.usdc_mint, &m.abi_digest] {
        h.update(bytes);
    }
    h.update(m.origin_slot.to_be_bytes());
    match m.origin_signature {
        Some(s) => {
            h.update([1]);
            h.update(s);
        }
        None => h.update([0]),
    }
    match &m.proof {
        OriginProof::ControlledLocalGenesis {
            elf_digest,
            genesis_config_digest,
            initial_census_digest,
        } => {
            h.update([1]);
            h.update(elf_digest);
            h.update(genesis_config_digest);
            h.update(initial_census_digest);
        }
        OriginProof::ControlledLocalGenesisArtifact {
            elf_digest,
            genesis_config_digest,
            initial_census_digest,
            public_genesis,
        } => {
            h.update([2]);
            h.update(elf_digest);
            h.update(genesis_config_digest);
            h.update(initial_census_digest);
            h.update(public_genesis.raw_sha256);
            h.update(public_genesis.byte_length.to_be_bytes());
        }
        OriginProof::ExternalArchiveGenesis {
            public_genesis,
            native_codec,
            declaration: d,
            profile: p,
        } => {
            fn bytes(h: &mut Sha256, value: &[u8]) {
                h.update((value.len() as u64).to_be_bytes());
                h.update(value);
            }
            fn config(h: &mut Sha256, c: &BootstrapConfig) {
                for key in [&c.admin, &c.creator, &c.resolver, &c.pauser, &c.treasury] {
                    h.update(key);
                }
            }
            fn locator(h: &mut Sha256, l: &BootstrapLocator) {
                h.update(l.signature);
                h.update(l.slot.to_be_bytes());
                h.update(l.blockhash);
                h.update(l.transaction_ordinal.to_be_bytes());
                h.update(l.outer_index.to_be_bytes());
                match l.inner_ordinal {
                    Some(n) => {
                        h.update([1]);
                        h.update(n.to_be_bytes());
                    }
                    None => h.update([0]),
                }
            }
            h.update([3]);
            if m.version == 3 {
                h.update(b"canonical-contract-bodies/v1");
            }
            bytes(&mut h, public_genesis.path.as_os_str().as_encoded_bytes());
            h.update(public_genesis.raw_sha256);
            h.update(public_genesis.byte_length.to_be_bytes());
            bytes(&mut h, native_codec.as_bytes());
            for key in [
                &p.genesis,
                &p.program,
                &p.config,
                &p.program_data,
                &p.mint,
                &p.referral_vault,
                &p.upgrade_authority,
                &p.elf_digest,
                &p.abi_digest,
                &p.roles.admin,
                &p.roles.creator,
                &p.roles.resolver,
                &p.roles.pauser,
                &p.roles.usdc_mint,
                &p.roles.rent_refund_to,
            ] {
                h.update(key);
            }
            h.update(p.elf_byte_length.to_be_bytes());
            for key in [
                &d.genesis,
                &d.program,
                &d.native_artifact_digest,
                &d.abi_digest,
                &d.source_contract_digest,
                &d.runtime_semantics_digest,
                &d.pinned_blockhash,
                &d.census_digest,
            ] {
                h.update(key);
            }
            h.update(d.pinned_slot.to_be_bytes());
            let b = &d.bootstrap;
            for key in [
                &b.program,
                &b.program_data,
                &b.config,
                &b.referral_vault,
                &b.buffer,
                &b.upgrade_authority,
                &b.mint,
                &b.mint_authority,
            ] {
                h.update(key);
            }
            h.update(b.elf_byte_length.to_be_bytes());
            config(&mut h, &b.initial_config);
            config(&mut h, &b.final_config);
            for l in [
                &b.program_create,
                &b.deploy,
                &b.mint_create,
                &b.mint_initialize,
                &b.mint_revoke,
                &b.config_initialize,
            ] {
                locator(&mut h, l);
            }
            h.update((b.mint_issuance.len() as u64).to_be_bytes());
            for l in &b.mint_issuance {
                locator(&mut h, l);
            }
            h.update((b.config_transitions.len() as u64).to_be_bytes());
            for t in &b.config_transitions {
                locator(&mut h, &t.locator);
                config(&mut h, &t.post_config);
            }
        }
        OriginProof::ExternalUnknown => h.update([0]),
    };
    h.finalize().into()
}
pub fn evaluate_prefix(m: &OriginManifest, e: &PrefixEvidence) -> Result<u64, HistoryError> {
    if m.version != 1
        || m.genesis != e.genesis
        || m.program != e.program
        || m.abi_digest != e.abi_digest
    {
        return Err(HistoryError::Binding);
    }
    let w = e.origin_witness.as_ref().ok_or(HistoryError::Origin)?;
    match &m.proof {
        OriginProof::ControlledLocalGenesis {
            elf_digest,
            genesis_config_digest,
            initial_census_digest,
        }
        | OriginProof::ControlledLocalGenesisArtifact {
            elf_digest,
            genesis_config_digest,
            initial_census_digest,
            ..
        } if m.origin_slot == 0
            && m.origin_signature.is_none()
            && e.local_elf_digest == Some(*elf_digest)
            && w.genesis == m.genesis
            && w.program == m.program
            && w.abi_digest == m.abi_digest
            && w.elf_digest == *elf_digest
            && w.slot == 0
            && w.signature.is_none()
            && w.genesis_config_digest == *genesis_config_digest
            && w.initial_census_digest == *initial_census_digest
            && *elf_digest != [0; 32]
            && *genesis_config_digest != [0; 32]
            && *initial_census_digest != [0; 32] => {}
        _ => return Err(HistoryError::Origin),
    }
    evaluate_census_prefix(m.origin_slot, e)
}

fn evaluate_census_prefix(origin_slot: u64, e: &PrefixEvidence) -> Result<u64, HistoryError> {
    if !e.scan_endpoint
        || !e.census_complete
        || e.census_slot < origin_slot
        || !e.blockers.is_empty()
        || !e.unresolved_slots.is_empty()
    {
        return Err(HistoryError::Incomplete);
    }
    let mut streams: BTreeMap<StreamKey, BTreeSet<u64>> = BTreeMap::new();
    for key in &e.events {
        let (stream, seq) = match key {
            SemanticEventKey::Market { market, event_seq } => {
                (StreamKey::Market(*market), *event_seq)
            }
            SemanticEventKey::Subject {
                subject,
                subject_seq,
            } => (StreamKey::Subject(*subject), *subject_seq),
        };
        if seq == 0 {
            return Err(HistoryError::Sequence);
        }
        streams.entry(stream).or_default().insert(seq);
    }
    let mut targets = BTreeMap::new();
    for target in &e.census_targets {
        if targets
            .insert(target.stream.clone(), target.sequence)
            .is_some()
        {
            return Err(HistoryError::Conflict);
        }
    }
    if streams.keys().any(|key| !targets.contains_key(key)) {
        return Err(HistoryError::Sequence);
    }
    for (stream, target) in targets {
        let seqs = streams.get(&stream);
        let count = seqs.map_or(0, |s| s.len());
        if u64::try_from(count).ok() != Some(target) {
            return Err(HistoryError::Sequence);
        }
        if let Some(seqs) = seqs {
            for (index, seq) in seqs.iter().enumerate() {
                if u64::try_from(index).ok().and_then(|n| n.checked_add(1)) != Some(*seq) {
                    return Err(HistoryError::Sequence);
                }
            }
        }
    }
    Ok(e.census_slot)
}
/// Keep the entire page including anchor-slot tails. A caller persists the anchor
/// witness across continuation pages; endpoint alone does not prove origin/anchor.
/// The penultimate distinct signature keeps a one-row overlap. A singleton
/// advances past its sole row so an exhausted tail cannot loop forever.
pub fn plan_page(r: &PageRequest, page: &[AddressSignature]) -> Result<PagePlan, HistoryError> {
    let mut seen = BTreeMap::new();
    let mut discovered = Vec::new();
    let mut anchor_witness = None;
    for row in page {
        if r.before == Some(row.signature) {
            return Err(HistoryError::Pagination);
        }
        if let Some(old) = seen.insert(row.signature, row.clone()) {
            if old != *row {
                return Err(HistoryError::Conflict);
            }
            continue;
        }
        if discovered
            .last()
            .is_some_and(|prev: &AddressSignature| prev.slot < row.slot)
        {
            return Err(HistoryError::Pagination);
        }
        if let ScanMode::Incremental { anchor } = &r.mode {
            if row.signature == anchor.signature {
                if row.slot != anchor.slot {
                    return Err(HistoryError::Conflict);
                }
                anchor_witness = Some(row.clone());
            }
        }
        discovered.push(row.clone());
    }
    Ok(PagePlan {
        next_before: if discovered.len() >= 2 {
            Some(discovered[discovered.len() - 2].signature)
        } else {
            discovered.last().map(|row| row.signature)
        },
        discovered,
        anchor_witness,
        scan_endpoint: page.is_empty(),
    })
}
pub fn causal_order(mut events: Vec<CausalEvent>) -> Result<Vec<CausalEvent>, HistoryError> {
    if events.iter().any(|e| e.block_ordinal.is_none()) {
        return Err(HistoryError::MissingOrdinal);
    }
    events.sort_by_key(|e| (e.slot, e.block_ordinal, e.outer_index, e.inner_ordinal));
    events.dedup();
    if events.windows(2).any(|w| {
        (
            w[0].slot,
            w[0].block_ordinal,
            w[0].outer_index,
            w[0].inner_ordinal,
        ) == (
            w[1].slot,
            w[1].block_ordinal,
            w[1].outer_index,
            w[1].inner_ordinal,
        )
    }) {
        return Err(HistoryError::Conflict);
    }
    Ok(events)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OriginProbeError {
    Binding,
    Source,
    Rpc(crate::rpc::RpcError),
}
impl From<crate::rpc::RpcError> for OriginProbeError {
    fn from(value: crate::rpc::RpcError) -> Self {
        Self::Rpc(value)
    }
}
/// Canonical commitment to the sole currently supported initial census:
/// finalized context zero, zero program-owned accounts. Not an attestation.
pub fn initial_census_digest() -> HashBytes {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"flashpoint-initial-census-v1");
    h.update(0u64.to_be_bytes()); // finalized context slot
    h.update(0u64.to_be_bytes()); // exact account count
    h.finalize().into()
}
#[cfg(unix)]
fn read_public_genesis(artifact: &PublicGenesisArtifact) -> Result<Vec<u8>, OriginProbeError> {
    use std::{
        ffi::CString,
        fs::{self, File, Metadata, OpenOptions},
        io::Read,
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::{
                ffi::OsStrExt,
                fs::{MetadataExt, OpenOptionsExt},
            },
        },
    };
    fn identity(m: &Metadata) -> (u64, u64, u64, u64, i64, i64, i64, i64) {
        (
            m.dev(),
            m.ino(),
            m.nlink(),
            m.len(),
            m.mtime(),
            m.mtime_nsec(),
            m.ctime(),
            m.ctime_nsec(),
        )
    }
    fn checked_path(artifact: &PublicGenesisArtifact) -> Result<Metadata, OriginProbeError> {
        let mut current = PathBuf::new();
        let mut final_metadata = None;
        for component in artifact.path.components() {
            current.push(component);
            let m = fs::symlink_metadata(&current).map_err(|_| OriginProbeError::Source)?;
            if m.file_type().is_symlink() {
                return Err(OriginProbeError::Source);
            }
            final_metadata = Some(m);
        }
        let m = final_metadata.ok_or(OriginProbeError::Source)?;
        if !m.is_file() || m.nlink() != 1 || m.len() != artifact.byte_length {
            return Err(OriginProbeError::Source);
        }
        Ok(m)
    }
    artifact.validate_declaration()?;
    let before = checked_path(artifact)?;
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open("/")
        .map_err(|_| OriginProbeError::Source)?;
    let mut parts = artifact.path.components().peekable();
    while let Some(component) = parts.next() {
        let Component::Normal(name) = component else {
            continue;
        };
        let name = CString::new(name.as_bytes()).map_err(|_| OriginProbeError::Source)?;
        let flags = libc::O_RDONLY
            | libc::O_NOFOLLOW
            | libc::O_CLOEXEC
            | libc::O_NONBLOCK
            | if parts.peek().is_some() {
                libc::O_DIRECTORY
            } else {
                0
            };
        // SAFETY: `name` is a live NUL-terminated single component. The parent fd
        // remains owned until openat returns. Every traversed directory is opened
        // without following links, so renaming a path cannot redirect this read.
        let fd = unsafe { libc::openat(file.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 {
            return Err(OriginProbeError::Source);
        }
        // SAFETY: openat returned a fresh descriptor; this File is its sole owner.
        file = unsafe { File::from_raw_fd(fd) };
    }
    let opened = file.metadata().map_err(|_| OriginProbeError::Source)?;
    if !opened.is_file() || identity(&opened) != identity(&before) {
        return Err(OriginProbeError::Source);
    }
    let mut bytes = Vec::with_capacity(artifact.byte_length as usize);
    (&mut file)
        .take(artifact.byte_length + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| OriginProbeError::Source)?;
    let after = file.metadata().map_err(|_| OriginProbeError::Source)?;
    let path_after = checked_path(artifact)?;
    if bytes.len() as u64 != artifact.byte_length
        || !after.is_file()
        || identity(&after) != identity(&before)
        || identity(&path_after) != identity(&before)
    {
        return Err(OriginProbeError::Source);
    }
    Ok(bytes)
}
#[cfg(not(unix))]
fn read_public_genesis(_: &PublicGenesisArtifact) -> Result<Vec<u8>, OriginProbeError> {
    // Admission requires an anchored no-follow file walk, never a weaker fallback.
    Err(OriginProbeError::Source)
}

/// Reopen the declared public artifact through the existing anchored reader.
/// Expected JSON, an RPC snapshot and a legacy declaration cannot create this
/// private native preload proof.
pub fn read_verified_local_genesis(
    manifest: &OriginManifest,
) -> Result<super::origin_artifact::VerifiedPublicGenesis, OriginProbeError> {
    let OriginProof::ControlledLocalGenesisArtifact {
        elf_digest,
        genesis_config_digest,
        initial_census_digest: census_digest,
        public_genesis,
    } = &manifest.proof
    else {
        return Err(OriginProbeError::Binding);
    };
    if manifest.version != 1
        || manifest.origin_slot != 0
        || manifest.origin_signature.is_some()
        || *genesis_config_digest != manifest.genesis
        || *census_digest != initial_census_digest()
        || *elf_digest == [0; 32]
    {
        return Err(OriginProbeError::Binding);
    }
    let bytes = read_public_genesis(public_genesis)?;
    super::origin_artifact::verify_public_genesis(
        &bytes,
        public_genesis.raw_sha256,
        manifest.genesis,
        manifest.program,
        *elf_digest,
    )
    .map_err(|_| OriginProbeError::Source)
}
/// Join one explicitly selected public artifact to an existing native profile
/// and current owner-supplied chain/index identities. These arguments are
/// consistency inputs, never Store authority or configured-source activation.
/// A consumer must obtain chain/index values from its native current owner.
/// The returned proof concerns genesis only, not later Bank/Clock or history.
pub fn read_verified_local_genesis_for_profile(
    selected_artifact: &PublicGenesisArtifact,
    manifest: &OriginManifest,
    current_profile: &crate::reconcile::LocalRehearsalProfile,
    current_chain: Option<(HashBytes, PubkeyBytes)>,
    current_index: Option<&super::store::IndexBinding>,
) -> Result<super::origin_artifact::VerifiedPublicGenesis, OriginProbeError> {
    selected_artifact.validate_declaration()?;
    let OriginProof::ControlledLocalGenesisArtifact { public_genesis, .. } = &manifest.proof else {
        return Err(OriginProbeError::Binding);
    };
    // Eq includes path, raw SHA and length. The controlled manifest digest alone
    // intentionally does not bind relocation and cannot select an artifact.
    if public_genesis != selected_artifact {
        return Err(OriginProbeError::Binding);
    }
    let bindings = current_profile.bindings();
    if manifest.genesis != bindings.genesis
        || manifest.program != bindings.program
        || manifest.usdc_mint != bindings.mint
        || manifest.abi_digest != bindings.abi_digest
        || current_chain != Some((bindings.genesis, bindings.program))
    {
        return Err(OriginProbeError::Binding);
    }
    let Some(index) = current_index else {
        return Err(OriginProbeError::Binding);
    };
    if index.genesis != bindings.genesis
        || index.program != bindings.program
        || index.abi_digest != bindings.abi_digest
        || index.manifest_digest != manifest_digest(manifest)
    {
        return Err(OriginProbeError::Binding);
    }
    // Keep the sole native issuer and anchored no-follow reader. Its existing
    // scalar, canonical-codec, preload, ELF and initial-census checks all apply.
    let origin = read_verified_local_genesis(manifest)?;
    let reconstructed = crate::reconcile::LocalRehearsalProfile::new(
        current_profile.endpoint(),
        crate::reconcile::LocalRehearsalProfileBindings {
            accounts: bindings.clone(),
            genesis_artifact_digest: current_profile.genesis_artifact_digest(),
        },
        &origin,
    )
    .map_err(|_| OriginProbeError::Binding)?;
    if reconstructed.digest() != current_profile.digest() {
        return Err(OriginProbeError::Binding);
    }
    Ok(origin)
}

/// Verify public loader accounts and the initial finalized census independently
/// of the declaration. A later census cannot retroactively prove genesis.
/// `persisted` must come from the caller's previously admitted durable cursor;
/// accepting arbitrary caller input here would erase that trust boundary.
pub fn probe_local_origin(
    manifest: &OriginManifest,
    rpc: &crate::rpc::LoopbackRpc,
    persisted: Option<&OriginWitness>,
) -> Result<Option<OriginWitness>, OriginProbeError> {
    use anchor_lang::prelude::Pubkey;
    use sha2::{Digest, Sha256};
    let (elf_digest, genesis_config_digest, census_digest) = match &manifest.proof {
        OriginProof::ExternalUnknown | OriginProof::ExternalArchiveGenesis { .. } => {
            return if persisted.is_some() {
                Err(OriginProbeError::Binding)
            } else {
                Ok(None)
            }
        }
        OriginProof::ControlledLocalGenesis {
            elf_digest,
            genesis_config_digest,
            initial_census_digest,
        }
        | OriginProof::ControlledLocalGenesisArtifact {
            elf_digest,
            genesis_config_digest,
            initial_census_digest,
            ..
        } => (*elf_digest, *genesis_config_digest, *initial_census_digest),
    };
    if manifest.version != 1
        || manifest.origin_slot != 0
        || manifest.origin_signature.is_some()
        || genesis_config_digest != manifest.genesis
        || census_digest != initial_census_digest()
        || elf_digest == [0; 32]
    {
        return Err(OriginProbeError::Binding);
    }
    let verified = if matches!(
        &manifest.proof,
        OriginProof::ControlledLocalGenesisArtifact { .. }
    ) {
        Some(read_verified_local_genesis(manifest)?)
    } else {
        None
    };
    let expected = match verified.as_ref() {
        Some(proof) => OriginWitness {
            genesis: proof.genesis(),
            program: proof.program(),
            abi_digest: manifest.abi_digest,
            elf_digest: proof.elf_digest(),
            slot: 0,
            signature: None,
            genesis_config_digest: proof.genesis_config_digest(),
            initial_census_digest: proof.initial_census_digest(),
        },
        None => OriginWitness {
            genesis: manifest.genesis,
            program: manifest.program,
            abi_digest: manifest.abi_digest,
            elf_digest,
            slot: 0,
            signature: None,
            genesis_config_digest,
            initial_census_digest: census_digest,
        },
    };
    if persisted.is_some_and(|old| old != &expected) {
        return Err(OriginProbeError::Binding);
    }
    if rpc.genesis_hash()? != manifest.genesis {
        return Err(OriginProbeError::Binding);
    }
    let program_snapshot = rpc.multiple_accounts(&[manifest.program], 0)?;
    let Some(program) = program_snapshot.accounts[0].as_ref() else {
        return Ok(None);
    };
    if !program.executable {
        return Err(OriginProbeError::Source);
    }
    // Pinned loader-v3-interface 6.1.1: Program is tag2 + pubkey (36),
    // ProgramData metadata is tag3 + slot + Option<pubkey> (reserved 45).
    let upgradeable: Pubkey = "BPFLoaderUpgradeab1e11111111111111111111111"
        .parse()
        .map_err(|_| OriginProbeError::Source)?;
    let plain: Pubkey = "BPFLoader2111111111111111111111111111111111"
        .parse()
        .map_err(|_| OriginProbeError::Source)?;
    let legacy: Pubkey = "BPFLoader1111111111111111111111111111111111"
        .parse()
        .map_err(|_| OriginProbeError::Source)?;
    let mut data_context = program_snapshot.context_slot;
    let elf = if program.owner == upgradeable.to_bytes() {
        if program.data.len() != 36 || program.data[..4] != 2u32.to_le_bytes() {
            return Err(OriginProbeError::Source);
        }
        let programdata: PubkeyBytes = program.data[4..36]
            .try_into()
            .map_err(|_| OriginProbeError::Source)?;
        let canonical = Pubkey::find_program_address(&[&manifest.program], &upgradeable)
            .0
            .to_bytes();
        if programdata != canonical {
            return Err(OriginProbeError::Source);
        }
        let snapshot = rpc.multiple_accounts(&[programdata], program_snapshot.context_slot)?;
        data_context = snapshot.context_slot;
        let Some(data) = snapshot.accounts[0].as_ref() else {
            return Ok(None);
        };
        if data.owner != upgradeable.to_bytes()
            || data.executable
            || data.data.len() < 45
            || data.data[..4] != 3u32.to_le_bytes()
            || data.data[4..12] != 0u64.to_le_bytes()
            || data.data[12] > 1
            || (data.data[12] == 0 && data.data[13..45].iter().any(|b| *b != 0))
        {
            return Err(OriginProbeError::Source);
        }
        data.data[45..].to_vec()
    } else if program.owner == plain.to_bytes() || program.owner == legacy.to_bytes() {
        program.data.clone()
    } else {
        return Err(OriginProbeError::Source);
    };
    // Hash the loader's exact ELF bytes, never search raw data for a magic marker
    // or discard trailing bytes to force a declared hash to match.
    if elf.len() < 64
        || elf[..7] != *b"\x7fELF\x02\x01\x01"
        || HashBytes::from(Sha256::digest(&elf)) != elf_digest
    {
        return Err(OriginProbeError::Source);
    }
    if verified.is_some() || persisted.is_some() {
        return Ok(Some(expected));
    }
    let census = rpc.program_accounts(&manifest.program, data_context)?;
    if census.context_slot != 0 {
        return Ok(None);
    }
    if program_snapshot.context_slot != 0 || data_context != 0 || !census.accounts.is_empty() {
        return Err(OriginProbeError::Source);
    }
    Ok(Some(expected))
}

pub(crate) use external_bootstrap_policy::canonical_program_instruction;
pub(crate) use external_bootstrap_policy::validate_init_config_instruction;
pub use external_bootstrap_policy::*;

/// Canonical instruction policy only. Genesis absence, complete block linkage,
/// finality and same-bank source admission remain the caller's responsibilities.
mod external_bootstrap_policy {
    use super::super::{
        codec::{decode_event, EventEnvelope, ProgramEvent},
        transaction::{
            CanonicalInstruction, InstructionPosition, ResolvedAccount, TransactionReceipt,
        },
    };
    use super::*;
    use anchor_lang::{
        prelude::Pubkey,
        solana_program::{
            bpf_loader_upgradeable, program_option::COption, program_pack::Pack,
            system_instruction::SystemInstruction,
        },
        AnchorDeserialize, Discriminator, InstructionData, Space,
    };
    use anchor_spl::token::spl_token::{
        instruction::{AuthorityType, TokenInstruction},
        state::Mint,
    };
    use bincode::Options;

    const ISSUANCE: u64 = 1_000_000_000;
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct BootstrapConfig {
        pub admin: PubkeyBytes,
        pub creator: PubkeyBytes,
        pub resolver: PubkeyBytes,
        pub pauser: PubkeyBytes,
        pub treasury: PubkeyBytes,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct BootstrapTransaction {
        pub signature: SignatureBytes,
        pub slot: u64,
        pub blockhash: HashBytes,
        pub transaction_ordinal: u32,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct BootstrapLocator {
        pub signature: SignatureBytes,
        pub slot: u64,
        pub blockhash: HashBytes,
        pub transaction_ordinal: u32,
        pub outer_index: u16,
        pub inner_ordinal: Option<u16>,
    }
    impl BootstrapTransaction {
        pub fn from_locator(l: &BootstrapLocator) -> Self {
            Self {
                signature: l.signature,
                slot: l.slot,
                blockhash: l.blockhash,
                transaction_ordinal: l.transaction_ordinal,
            }
        }
    }
    impl BootstrapLocator {
        fn matches(&self, t: &BootstrapTransaction, i: &CanonicalInstruction) -> bool {
            BootstrapTransaction::from_locator(self) == *t
                && self.outer_index == i.outer_index
                && self.inner_ordinal == i.inner_ordinal
        }
        fn order(&self) -> (u64, u32, u16, Option<u16>) {
            (
                self.slot,
                self.transaction_ordinal,
                self.outer_index,
                self.inner_ordinal,
            )
        }
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct BootstrapConfigTransition {
        pub locator: BootstrapLocator,
        pub post_config: BootstrapConfig,
    }
    /// Expected public bindings and allowed transition locators; no observed
    /// effect, source authority or history-completeness flag lives here.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ExternalBootstrapBindings {
        pub program: PubkeyBytes,
        pub program_data: PubkeyBytes,
        pub config: PubkeyBytes,
        pub referral_vault: PubkeyBytes,
        pub buffer: PubkeyBytes,
        pub upgrade_authority: PubkeyBytes,
        pub mint: PubkeyBytes,
        pub mint_authority: PubkeyBytes,
        pub elf_byte_length: u64,
        pub initial_config: BootstrapConfig,
        pub final_config: BootstrapConfig,
        pub program_create: BootstrapLocator,
        pub deploy: BootstrapLocator,
        pub mint_create: BootstrapLocator,
        pub mint_initialize: BootstrapLocator,
        pub mint_issuance: Vec<BootstrapLocator>,
        pub mint_revoke: BootstrapLocator,
        pub config_initialize: BootstrapLocator,
        pub config_transitions: Vec<BootstrapConfigTransition>,
    }
    #[derive(Clone, Debug)]
    pub struct BootstrapCensus {
        pub slot: u64,
        pub config_key: PubkeyBytes,
        pub config: crate::rpc::RpcAccount,
        pub mint_key: PubkeyBytes,
        pub mint: crate::rpc::RpcAccount,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum BootstrapError {
        Binding,
        Order,
        Schema,
        Privilege,
        PriorLifetime,
        Mutation,
        Config,
        Mint,
        Incomplete,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct VerifiedExternalBootstrap {
        bindings: ExternalBootstrapBindings,
        config_sequence: u64,
        census_slot: u64,
    }
    impl VerifiedExternalBootstrap {
        pub fn bindings(&self) -> &ExternalBootstrapBindings {
            &self.bindings
        }
        pub fn deploy(&self) -> &BootstrapLocator {
            &self.bindings.deploy
        }
        pub fn config_sequence(&self) -> u64 {
            self.config_sequence
        }
        pub fn census_slot(&self) -> u64 {
            self.census_slot
        }
    }
    #[derive(Clone, Debug)]
    pub struct ExternalBootstrapFold {
        bindings: ExternalBootstrapBindings,
        last: Option<BootstrapTransaction>,
        program_created: bool,
        deploy_payer: Option<PubkeyBytes>,
        deployed: bool,
        program_data_created: bool,
        mint_created: bool,
        mint_initialized: bool,
        issuance: u64,
        issuance_count: usize,
        mint_revoked: bool,
        config_initialized: bool,
        config_created: bool,
        vault_created: bool,
        vault_initialized: bool,
        config: Option<BootstrapConfig>,
        config_sequence: u64,
        transition_count: usize,
    }
    fn p(k: PubkeyBytes) -> Pubkey {
        Pubkey::new_from_array(k)
    }
    fn key(r: &TransactionReceipt, n: u8) -> Result<&ResolvedAccount, BootstrapError> {
        r.account_keys
            .get(usize::from(n))
            .ok_or(BootstrapError::Schema)
    }
    fn accounts<'a>(
        r: &'a TransactionReceipt,
        i: &CanonicalInstruction,
    ) -> Result<Vec<&'a ResolvedAccount>, BootstrapError> {
        i.account_indices.iter().map(|n| key(r, *n)).collect()
    }
    fn required(
        a: &ResolvedAccount,
        expected: PubkeyBytes,
        signer: bool,
        writable: bool,
    ) -> Result<(), BootstrapError> {
        if a.pubkey != expected || signer && !a.is_signer || writable && !a.is_writable {
            Err(BootstrapError::Privilege)
        } else {
            Ok(())
        }
    }
    fn outer(i: &CanonicalInstruction) -> Result<(), BootstrapError> {
        if i.inner_ordinal.is_some() || i.stack_height != 1 || !i.ancestors.is_empty() {
            Err(BootstrapError::Privilege)
        } else {
            Ok(())
        }
    }
    fn direct_child(i: &CanonicalInstruction, outer_index: u16) -> bool {
        i.inner_ordinal.is_some()
            && i.stack_height == 2
            && i.ancestors
                == [InstructionPosition {
                    outer_index,
                    inner_ordinal: None,
                }]
    }
    fn system(data: &[u8]) -> Result<SystemInstruction, BootstrapError> {
        bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .with_limit(16 * 1024)
            .reject_trailing_bytes()
            .deserialize(data)
            .map_err(|_| BootstrapError::Schema)
    }
    fn token(data: &[u8]) -> Result<TokenInstruction<'_>, BootstrapError> {
        let i = TokenInstruction::unpack(data).map_err(|_| BootstrapError::Schema)?;
        if i.pack() != data {
            return Err(BootstrapError::Schema);
        }
        Ok(i)
    }
    pub(crate) fn canonical_program_instruction(data: &[u8]) -> bool {
        macro_rules! check { ($($name:ident),* $(,)?) => { $(
            if let Some(mut payload) = data.strip_prefix(market_client::instruction::$name::DISCRIMINATOR) {
                return market_client::instruction::$name::deserialize(&mut payload).is_ok() && payload.is_empty();
            }
        )* } }
        check!(
            Smoke,
            ProbeProgramData,
            InitConfig,
            SetAuthorities,
            CreateMarket,
            OpenPosition,
            OpenReferralAccrual,
            OpenReferrerLedger,
            Buy,
            Pause,
            Resume,
            ExtendAdmission,
            Void,
            Resolve,
            SettlePosition,
            WithdrawTreasury,
            SweepReferral,
            ClaimReferral,
            EnableLateBonus,
            BonusBatch,
            CloseBonusPass,
            BonusFallback,
            FeedClaimCursor,
            CloseClaimCursor,
            SettleBonus,
            SettleBonusValve
        );
        false
    }
    fn validate_config_event(
        r: &TransactionReceipt,
        i: &CanonicalInstruction,
        program: PubkeyBytes,
        config: PubkeyBytes,
        expected: u64,
    ) -> Result<(), BootstrapError> {
        let mut found = 0;
        for event in r.events.iter().filter(|e| e.outer_index == i.outer_index) {
            let decoded = decode_event(&event.data).map_err(|_| BootstrapError::Config)?;
            if !matches!(decoded.event, ProgramEvent::ConfigChanged(_)) {
                continue;
            }
            let frame = r
                .instructions
                .iter()
                .find(|f| {
                    f.outer_index == event.outer_index
                        && f.inner_ordinal == Some(event.inner_ordinal)
                })
                .ok_or(BootstrapError::Config)?;
            let authority = Pubkey::find_program_address(&[b"__event_authority"], &p(program))
                .0
                .to_bytes();
            let event_accounts = accounts(r, frame)?;
            if !direct_child(frame, i.outer_index)
                || key(r, frame.program_index)?.pubkey != program
                || frame.data != event.data
                || event_accounts.len() != 1
                || event_accounts[0].pubkey != authority
                || !matches!(decoded.envelope, EventEnvelope::Subject {subject, subject_seq, slot, ..}
                if subject == config && subject_seq == expected && slot == r.slot)
            {
                return Err(BootstrapError::Config);
            }
            found += 1;
        }
        if found != 1 {
            return Err(BootstrapError::Config);
        }
        Ok(())
    }
    /// Shared canonical InitConfig instruction/accounts/seq1 event policy.
    /// It carries no external loader/mint/deploy or owned-incarnation proof.
    /// Callers retain those different provenance obligations with their owner.
    pub(crate) fn validate_init_config_instruction(
        r: &TransactionReceipt,
        i: &CanonicalInstruction,
        program: PubkeyBytes,
        config: PubkeyBytes,
        referral_vault: PubkeyBytes,
        upgrade_authority: PubkeyBytes,
        program_data: PubkeyBytes,
        mint: PubkeyBytes,
        c: &BootstrapConfig,
    ) -> Result<(), BootstrapError> {
        outer(i)?;
        let a = accounts(r, i)?;
        let expected = market_client::instruction::InitConfig {
            authorities: market_client::InitAuthorities {
                admin: p(c.admin),
                creator_authority: p(c.creator),
                resolver_authority: p(c.resolver),
                pauser_authority: p(c.pauser),
            },
        }
        .data();
        if expected != i.data || a.len() != 11 {
            return Err(BootstrapError::Config);
        }
        let event_authority = Pubkey::find_program_address(&[b"__event_authority"], &p(program))
            .0
            .to_bytes();
        for (n, expected, signer, writable) in [
            (0, config, false, true),
            (1, referral_vault, false, true),
            (2, a[2].pubkey, true, true),
            (3, upgrade_authority, true, false),
            (4, program_data, false, false),
            (5, mint, false, false),
            (6, c.treasury, false, false),
            (7, anchor_spl::token::ID.to_bytes(), false, false),
            (
                8,
                anchor_lang::solana_program::system_program::ID.to_bytes(),
                false,
                false,
            ),
            (9, event_authority, false, false),
            (10, program, false, false),
        ] {
            required(a[n], expected, signer, writable)?;
        }
        validate_config_event(r, i, program, config, 1)?;
        Ok(())
    }
    fn same_transaction(a: &BootstrapLocator, b: &BootstrapLocator) -> bool {
        BootstrapTransaction::from_locator(a) == BootstrapTransaction::from_locator(b)
    }
    fn validate_frames(r: &TransactionReceipt) -> Result<(), BootstrapError> {
        let mut next_outer = 0u16;
        let mut next_inner = 0u32;
        let mut positions = BTreeSet::new();
        for i in &r.instructions {
            key(r, i.program_index)?;
            accounts(r, i)?;
            if !positions.insert((i.outer_index, i.inner_ordinal)) {
                return Err(BootstrapError::Schema);
            }
            if let Some(n) = i.inner_ordinal {
                if next_outer == 0
                    || i.outer_index != next_outer - 1
                    || u32::from(n) != next_inner
                    || !(2..=9).contains(&i.stack_height)
                    || i.ancestors.len() != usize::from(i.stack_height - 1)
                    || i.ancestors.first()
                        != Some(&InstructionPosition {
                            outer_index: i.outer_index,
                            inner_ordinal: None,
                        })
                    || i.ancestors
                        .iter()
                        .any(|p| !positions.contains(&(p.outer_index, p.inner_ordinal)))
                {
                    return Err(BootstrapError::Schema);
                }
                next_inner += 1;
            } else {
                outer(i)?;
                if i.outer_index != next_outer {
                    return Err(BootstrapError::Schema);
                }
                next_outer = next_outer.checked_add(1).ok_or(BootstrapError::Schema)?;
                next_inner = 0;
            }
        }
        Ok(())
    }
    impl ExternalBootstrapFold {
        pub fn new(b: ExternalBootstrapBindings) -> Result<Self, BootstrapError> {
            let program = market_client::ID;
            if b.program != program.to_bytes()
                || b.program_data
                    != bpf_loader_upgradeable::get_program_data_address(&program).to_bytes()
                || b.config
                    != Pubkey::find_program_address(&[b"config"], &program)
                        .0
                        .to_bytes()
                || b.referral_vault
                    != Pubkey::find_program_address(&[b"ref_vault"], &program)
                        .0
                        .to_bytes()
                || b.elf_byte_length == 0
                || b.elf_byte_length
                    .checked_add(45)
                    .is_none_or(|n| n > 1024 * 1024)
                || !same_transaction(&b.program_create, &b.deploy)
                || b.program_create.order() >= b.deploy.order()
                || !same_transaction(&b.mint_create, &b.mint_initialize)
                || b.mint_create.order() >= b.mint_initialize.order()
                || b.config_initialize.slot <= b.deploy.slot
                || b.mint_issuance.is_empty()
            {
                return Err(BootstrapError::Binding);
            }
            let mut declared = vec![
                &b.program_create,
                &b.deploy,
                &b.mint_create,
                &b.mint_initialize,
                &b.mint_revoke,
                &b.config_initialize,
            ];
            declared.extend(&b.mint_issuance);
            declared.extend(b.config_transitions.iter().map(|x| &x.locator));
            let mut orders = BTreeSet::new();
            for l in declared {
                if l.slot == 0 || l.inner_ordinal.is_some() || !orders.insert(l.order()) {
                    return Err(BootstrapError::Binding);
                }
            }
            let mut previous = b.mint_initialize.order();
            for l in &b.mint_issuance {
                if l.order() <= previous || l.order() >= b.mint_revoke.order() {
                    return Err(BootstrapError::Binding);
                }
                previous = l.order();
            }
            let mut previous = b.config_initialize.order();
            let mut final_config = &b.initial_config;
            for t in &b.config_transitions {
                if t.locator.order() <= previous || t.post_config.treasury == b.referral_vault {
                    return Err(BootstrapError::Binding);
                }
                previous = t.locator.order();
                final_config = &t.post_config;
            }
            if final_config != &b.final_config || b.initial_config.treasury == b.referral_vault {
                return Err(BootstrapError::Binding);
            }
            Ok(Self {
                bindings: b,
                last: None,
                program_created: false,
                deploy_payer: None,
                deployed: false,
                program_data_created: false,
                mint_created: false,
                mint_initialized: false,
                issuance: 0,
                issuance_count: 0,
                mint_revoked: false,
                config_initialized: false,
                config_created: false,
                vault_created: false,
                vault_initialized: false,
                config: None,
                config_sequence: 0,
                transition_count: 0,
            })
        }
        /// Apply all canonical frames atomically. A failed observation cannot
        /// leave a partial bootstrap that the next transaction can complete.
        pub fn observe_transaction(
            &mut self,
            t: &BootstrapTransaction,
            r: &TransactionReceipt,
        ) -> Result<(), BootstrapError> {
            let mut next = self.clone();
            next.observe(t, r)?;
            *self = next;
            Ok(())
        }
        fn observe(
            &mut self,
            t: &BootstrapTransaction,
            r: &TransactionReceipt,
        ) -> Result<(), BootstrapError> {
            if r.slot != t.slot
                || t.slot == 0
                || self.last.as_ref().is_some_and(|old| {
                    (old.slot, old.transaction_ordinal) >= (t.slot, t.transaction_ordinal)
                        || old.signature == t.signature
                        || old.slot == t.slot && old.blockhash != t.blockhash
                })
            {
                return Err(BootstrapError::Order);
            }
            validate_frames(r)?;
            if r.success {
                for i in &r.instructions {
                    let program = key(r, i.program_index)?.pubkey;
                    let a = accounts(r, i)?;
                    if program == anchor_lang::solana_program::system_program::ID.to_bytes() {
                        self.observe_system(t, r, i, &a)?;
                    } else if program == bpf_loader_upgradeable::ID.to_bytes() {
                        if a.iter().any(|k| {
                            k.is_writable
                                && (k.pubkey == self.bindings.program
                                    || k.pubkey == self.bindings.program_data)
                        }) {
                            self.observe_deploy(t, r, i, &a)?;
                        }
                    } else if [
                        "LoaderV411111111111111111111111111111111111",
                        "BPFLoader2111111111111111111111111111111111",
                        "BPFLoader1111111111111111111111111111111111",
                        "NativeLoader1111111111111111111111111111111",
                    ]
                    .iter()
                    .any(|id| {
                        id.parse::<Pubkey>()
                            .is_ok_and(|id| id.to_bytes() == program)
                    }) {
                        if a.iter().any(|k| {
                            k.is_writable
                                && (k.pubkey == self.bindings.program
                                    || k.pubkey == self.bindings.program_data)
                        }) {
                            return Err(if self.deployed {
                                BootstrapError::Mutation
                            } else {
                                BootstrapError::PriorLifetime
                            });
                        }
                    } else if program == anchor_spl::token::ID.to_bytes() {
                        if a.iter().any(|k| k.pubkey == self.bindings.mint) {
                            self.observe_token(t, r, i, &a)?;
                        }
                    } else if program == self.bindings.program {
                        self.observe_program(t, r, i, &a)?;
                    } else if a.iter().any(|k| {
                        k.is_writable
                            && [
                                self.bindings.program,
                                self.bindings.program_data,
                                self.bindings.config,
                                self.bindings.referral_vault,
                                self.bindings.mint,
                            ]
                            .contains(&k.pubkey)
                    }) {
                        return Err(BootstrapError::Mutation);
                    }
                }
            }
            self.last = Some(t.clone());
            Ok(())
        }
        fn observe_system(
            &mut self,
            t: &BootstrapTransaction,
            r: &TransactionReceipt,
            i: &CanonicalInstruction,
            a: &[&ResolvedAccount],
        ) -> Result<(), BootstrapError> {
            let s = system(&i.data)?;
            let b = &self.bindings;
            let tracked = a.iter().any(|k| {
                [
                    b.program,
                    b.program_data,
                    b.config,
                    b.referral_vault,
                    b.mint,
                ]
                .contains(&k.pubkey)
            });
            if let SystemInstruction::CreateAccount {
                lamports,
                space,
                owner,
            } = s
            {
                let owned = owner.to_bytes() == b.program;
                if a.len() < 2 {
                    return Err(BootstrapError::Schema);
                }
                let target = a[1].pubkey;
                if !tracked && !owned {
                    return Ok(());
                }
                if lamports == 0 {
                    return Err(BootstrapError::Schema);
                }
                if target == b.program {
                    outer(i)?;
                    if self.program_created
                        || self.deployed
                        || !b.program_create.matches(t, i)
                        || a.len() != 2
                        || space != 36
                        || owner != bpf_loader_upgradeable::ID
                    {
                        return Err(BootstrapError::PriorLifetime);
                    }
                    required(a[0], a[0].pubkey, true, true)?;
                    required(a[1], b.program, true, true)?;
                    self.program_created = true;
                    self.deploy_payer = Some(a[0].pubkey);
                } else if target == b.program_data {
                    if !self.deployed
                        || self.program_data_created
                        || !same_transaction(
                            &b.deploy,
                            &BootstrapLocator {
                                signature: t.signature,
                                slot: t.slot,
                                blockhash: t.blockhash,
                                transaction_ordinal: t.transaction_ordinal,
                                outer_index: i.outer_index,
                                inner_ordinal: i.inner_ordinal,
                            },
                        )
                        || !direct_child(i, b.deploy.outer_index)
                        || a.len() != 3
                        || space != 45 + b.elf_byte_length
                        || owner != bpf_loader_upgradeable::ID
                    {
                        return Err(BootstrapError::Mutation);
                    }
                    required(
                        a[0],
                        self.deploy_payer.ok_or(BootstrapError::Incomplete)?,
                        true,
                        true,
                    )?;
                    required(a[1], b.program_data, false, true)?;
                    required(a[2], b.buffer, false, true)?;
                    self.program_data_created = true;
                } else if target == b.mint {
                    outer(i)?;
                    if self.mint_created
                        || !b.mint_create.matches(t, i)
                        || a.len() != 2
                        || space != 82
                        || owner != anchor_spl::token::ID
                    {
                        return Err(BootstrapError::Mint);
                    }
                    required(a[0], a[0].pubkey, true, true)?;
                    required(a[1], b.mint, true, true)?;
                    self.mint_created = true;
                } else if target == b.config || target == b.referral_vault {
                    if !self.config_initialized
                        || !direct_child(i, b.config_initialize.outer_index)
                        || BootstrapTransaction::from_locator(&b.config_initialize) != *t
                        || a.len() != 2
                    {
                        return Err(BootstrapError::Config);
                    }
                    let parent = r
                        .instructions
                        .iter()
                        .find(|f| f.outer_index == i.outer_index && f.inner_ordinal.is_none())
                        .ok_or(BootstrapError::Schema)?;
                    let parent_accounts = accounts(r, parent)?;
                    required(a[0], parent_accounts[2].pubkey, true, true)?;
                    required(a[1], target, false, true)?;
                    if target == b.config {
                        if self.config_created
                            || !owned
                            || space != (8 + market_client::state::Config::INIT_SPACE) as u64
                        {
                            return Err(BootstrapError::Config);
                        }
                        self.config_created = true;
                    } else {
                        if self.vault_created || owner != anchor_spl::token::ID || space != 165 {
                            return Err(BootstrapError::Config);
                        }
                        self.vault_created = true;
                    }
                } else if owned {
                    if !self.deployed {
                        return Err(BootstrapError::PriorLifetime);
                    }
                    let Some(parent) = i.ancestors.first().and_then(|p| {
                        r.instructions.iter().find(|f| {
                            f.outer_index == p.outer_index && f.inner_ordinal == p.inner_ordinal
                        })
                    }) else {
                        return Err(BootstrapError::Mutation);
                    };
                    if key(r, parent.program_index)?.pubkey != b.program
                        || !canonical_program_instruction(&parent.data)
                    {
                        return Err(BootstrapError::Mutation);
                    }
                } else {
                    return Err(BootstrapError::Mutation);
                }
            } else if tracked
                || matches!(s,
                SystemInstruction::Assign {owner}
                | SystemInstruction::CreateAccountWithSeed {owner, ..}
                | SystemInstruction::AssignWithSeed {owner, ..}
                | SystemInstruction::AllocateWithSeed {owner, ..}
                    if owner.to_bytes() == b.program)
            {
                return Err(if self.deployed {
                    BootstrapError::Mutation
                } else {
                    BootstrapError::PriorLifetime
                });
            }
            Ok(())
        }
        fn observe_deploy(
            &mut self,
            t: &BootstrapTransaction,
            _: &TransactionReceipt,
            i: &CanonicalInstruction,
            a: &[&ResolvedAccount],
        ) -> Result<(), BootstrapError> {
            outer(i)?;
            let b = &self.bindings;
            if self.deployed || !self.program_created || !b.deploy.matches(t, i) || a.len() != 8 {
                return Err(if self.deployed {
                    BootstrapError::Mutation
                } else {
                    BootstrapError::PriorLifetime
                });
            }
            let payer = self.deploy_payer.ok_or(BootstrapError::Incomplete)?;
            let expected = bpf_loader_upgradeable::deploy_with_max_program_len(
                &p(payer),
                &p(b.program),
                &p(b.buffer),
                &p(b.upgrade_authority),
                1,
                b.elf_byte_length as usize,
            )
            .map_err(|_| BootstrapError::Binding)?;
            if expected[1].data != i.data {
                return Err(BootstrapError::Mutation);
            }
            for (actual, meta) in a.iter().zip(&expected[1].accounts) {
                required(
                    actual,
                    meta.pubkey.to_bytes(),
                    meta.is_signer,
                    meta.is_writable,
                )?;
            }
            self.deployed = true;
            Ok(())
        }
        fn observe_token(
            &mut self,
            t: &BootstrapTransaction,
            _: &TransactionReceipt,
            i: &CanonicalInstruction,
            a: &[&ResolvedAccount],
        ) -> Result<(), BootstrapError> {
            let instruction = token(&i.data)?;
            let b = &self.bindings;
            match instruction {
                TokenInstruction::InitializeMint {
                    decimals,
                    mint_authority,
                    freeze_authority,
                }
                | TokenInstruction::InitializeMint2 {
                    decimals,
                    mint_authority,
                    freeze_authority,
                } => {
                    outer(i)?;
                    let legacy = matches!(i.data.first(), Some(0));
                    if !self.mint_created
                        || self.mint_initialized
                        || !b.mint_initialize.matches(t, i)
                        || a.len() != if legacy { 2 } else { 1 }
                        || decimals != 6
                        || mint_authority.to_bytes() != b.mint_authority
                        || freeze_authority != COption::None
                    {
                        return Err(BootstrapError::Mint);
                    }
                    required(a[0], b.mint, false, true)?;
                    if legacy {
                        required(
                            a[1],
                            "SysvarRent111111111111111111111111111111111"
                                .parse::<Pubkey>()
                                .map_err(|_| BootstrapError::Binding)?
                                .to_bytes(),
                            false,
                            false,
                        )?;
                    }
                    self.mint_initialized = true;
                }
                TokenInstruction::MintTo { amount }
                | TokenInstruction::MintToChecked {
                    amount,
                    decimals: 6,
                } => {
                    outer(i)?;
                    let Some(locator) = b.mint_issuance.get(self.issuance_count) else {
                        return Err(BootstrapError::Mint);
                    };
                    if !self.mint_initialized
                        || self.mint_revoked
                        || !locator.matches(t, i)
                        || a.len() != 3
                        || amount == 0
                    {
                        return Err(BootstrapError::Mint);
                    }
                    required(a[0], b.mint, false, true)?;
                    required(a[1], a[1].pubkey, false, true)?;
                    required(a[2], b.mint_authority, true, false)?;
                    self.issuance = self
                        .issuance
                        .checked_add(amount)
                        .filter(|n| *n <= ISSUANCE)
                        .ok_or(BootstrapError::Mint)?;
                    self.issuance_count += 1;
                }
                TokenInstruction::SetAuthority {
                    authority_type: AuthorityType::MintTokens,
                    new_authority: COption::None,
                } => {
                    outer(i)?;
                    if !self.mint_initialized
                        || self.mint_revoked
                        || self.issuance != ISSUANCE
                        || !b.mint_revoke.matches(t, i)
                        || a.len() != 2
                    {
                        return Err(BootstrapError::Mint);
                    }
                    required(a[0], b.mint, false, true)?;
                    required(a[1], b.mint_authority, true, false)?;
                    self.mint_revoked = true;
                }
                TokenInstruction::InitializeAccount3 { owner }
                    if a.first().is_some_and(|k| k.pubkey == b.referral_vault) =>
                {
                    if !self.config_initialized
                        || !self.vault_created
                        || self.vault_initialized
                        || !direct_child(i, b.config_initialize.outer_index)
                        || BootstrapTransaction::from_locator(&b.config_initialize) != *t
                        || a.len() != 2
                        || owner.to_bytes() != b.config
                    {
                        return Err(BootstrapError::Config);
                    }
                    required(a[0], b.referral_vault, false, true)?;
                    required(a[1], b.mint, false, false)?;
                    self.vault_initialized = true;
                }
                // These native operations only read the mint; balance/financial
                // effects remain owned by the existing accounting/conservation fold.
                TokenInstruction::InitializeAccount
                | TokenInstruction::InitializeAccount2 { .. }
                | TokenInstruction::InitializeAccount3 { .. }
                | TokenInstruction::TransferChecked { .. }
                | TokenInstruction::ApproveChecked { .. }
                    if self.mint_initialized && a.get(1).is_some_and(|k| k.pubkey == b.mint) => {}
                TokenInstruction::GetAccountDataSize
                | TokenInstruction::AmountToUiAmount { .. }
                | TokenInstruction::UiAmountToAmount { .. }
                    if self.mint_initialized && a.first().is_some_and(|k| k.pubkey == b.mint) => {}
                _ => return Err(BootstrapError::Mint),
            }
            Ok(())
        }
        fn config_event(
            &self,
            r: &TransactionReceipt,
            i: &CanonicalInstruction,
            expected: u64,
        ) -> Result<(), BootstrapError> {
            validate_config_event(r, i, self.bindings.program, self.bindings.config, expected)
        }
        fn observe_program(
            &mut self,
            t: &BootstrapTransaction,
            r: &TransactionReceipt,
            i: &CanonicalInstruction,
            a: &[&ResolvedAccount],
        ) -> Result<(), BootstrapError> {
            let b = &self.bindings;
            if !self.deployed {
                return Err(BootstrapError::PriorLifetime);
            }
            if i.data.starts_with(anchor_lang::event::EVENT_IX_TAG_LE) {
                if i.inner_ordinal.is_none()
                    || !r.events.iter().any(|e| {
                        e.outer_index == i.outer_index
                            && Some(e.inner_ordinal) == i.inner_ordinal
                            && e.data == i.data
                    })
                {
                    return Err(BootstrapError::Schema);
                }
                let decoded = decode_event(&i.data).map_err(|_| BootstrapError::Schema)?;
                if matches!(decoded.event, ProgramEvent::ConfigChanged(_)) {
                    let parent = r
                        .instructions
                        .iter()
                        .find(|f| f.outer_index == i.outer_index && f.inner_ordinal.is_none())
                        .ok_or(BootstrapError::Schema)?;
                    if !parent
                        .data
                        .starts_with(market_client::instruction::InitConfig::DISCRIMINATOR)
                        && !parent
                            .data
                            .starts_with(market_client::instruction::SetAuthorities::DISCRIMINATOR)
                    {
                        return Err(BootstrapError::Config);
                    }
                }
                return Ok(());
            }
            if !canonical_program_instruction(&i.data) {
                return Err(BootstrapError::Mutation);
            }
            if i.data
                .starts_with(market_client::instruction::InitConfig::DISCRIMINATOR)
            {
                outer(i)?;
                let c = &b.initial_config;
                if self.config_initialized
                    || !b.config_initialize.matches(t, i)
                    || t.slot <= b.deploy.slot
                    || !self.mint_initialized
                {
                    return Err(BootstrapError::Config);
                }
                validate_init_config_instruction(
                    r,
                    i,
                    b.program,
                    b.config,
                    b.referral_vault,
                    b.upgrade_authority,
                    b.program_data,
                    b.mint,
                    c,
                )?;
                self.config = Some(c.clone());
                self.config_sequence = 1;
                self.config_initialized = true;
            } else if i
                .data
                .starts_with(market_client::instruction::SetAuthorities::DISCRIMINATOR)
            {
                outer(i)?;
                let transition = b
                    .config_transitions
                    .get(self.transition_count)
                    .ok_or(BootstrapError::Config)?;
                let previous = self.config.as_ref().ok_or(BootstrapError::Config)?;
                let c = &transition.post_config;
                let expected = market_client::instruction::SetAuthorities {
                    args: market_client::SetAuthoritiesArgs {
                        admin: p(c.admin),
                        creator_authority: p(c.creator),
                        resolver_authority: p(c.resolver),
                        pauser_authority: p(c.pauser),
                    },
                }
                .data();
                if !transition.locator.matches(t, i) || expected != i.data || a.len() != 7 {
                    return Err(BootstrapError::Config);
                }
                let event_authority =
                    Pubkey::find_program_address(&[b"__event_authority"], &p(b.program))
                        .0
                        .to_bytes();
                for (n, expected, signer, writable) in [
                    (0, b.config, false, true),
                    (1, previous.admin, true, false),
                    (2, c.admin, c.admin != previous.admin, false),
                    (3, c.treasury, false, false),
                    (4, anchor_spl::token::ID.to_bytes(), false, false),
                    (5, event_authority, false, false),
                    (6, b.program, false, false),
                ] {
                    required(a[n], expected, signer, writable)?;
                }
                let seq = self
                    .config_sequence
                    .checked_add(1)
                    .ok_or(BootstrapError::Config)?;
                self.config_event(r, i, seq)?;
                self.config = Some(c.clone());
                self.config_sequence = seq;
                self.transition_count += 1;
            }
            Ok(())
        }
        pub fn finish(
            self,
            census: &BootstrapCensus,
        ) -> Result<VerifiedExternalBootstrap, BootstrapError> {
            let b = &self.bindings;
            if !self.deployed
                || !self.program_data_created
                || !self.mint_initialized
                || !self.mint_revoked
                || self.issuance != ISSUANCE
                || self.issuance_count != b.mint_issuance.len()
                || !self.config_initialized
                || !self.config_created
                || !self.vault_created
                || !self.vault_initialized
                || self.transition_count != b.config_transitions.len()
            {
                return Err(BootstrapError::Incomplete);
            }
            if self
                .last
                .as_ref()
                .is_none_or(|last| census.slot < last.slot)
                || census.config_key != b.config
                || census.mint_key != b.mint
                || self.config.as_ref() != Some(&b.final_config)
            {
                return Err(BootstrapError::Binding);
            }
            let c: market_client::state::Config =
                crate::reconcile::decode(&census.config).map_err(|_| BootstrapError::Config)?;
            let bump = Pubkey::find_program_address(&[b"config"], &p(b.program)).1;
            let vault_bump = Pubkey::find_program_address(&[b"ref_vault"], &p(b.program)).1;
            if c.version != market_client::state::ACCOUNT_VERSION
                || c.bump != bump
                || c.seq != self.config_sequence
                || c.admin.to_bytes() != b.final_config.admin
                || c.creator_authority.to_bytes() != b.final_config.creator
                || c.resolver_authority.to_bytes() != b.final_config.resolver
                || c.pauser_authority.to_bytes() != b.final_config.pauser
                || c.treasury_destination.to_bytes() != b.final_config.treasury
                || c.usdc_mint.to_bytes() != b.mint
                || c.referral_vault.to_bytes() != b.referral_vault
                || c.referral_vault_bump != vault_bump
                || c.kora_payment_destination != Pubkey::default()
                || c.max_network_fee_micro != 0
                || c._reserved != [0; 128]
            {
                return Err(BootstrapError::Config);
            }
            if census.mint.owner != anchor_spl::token::ID.to_bytes()
                || census.mint.executable
                || census.mint.data.len() != Mint::LEN
                || census.mint.space.is_some_and(|n| n != Mint::LEN as u64)
            {
                return Err(BootstrapError::Mint);
            }
            let mint = Mint::unpack(&census.mint.data).map_err(|_| BootstrapError::Mint)?;
            if !mint.is_initialized
                || mint.decimals != 6
                || mint.supply != ISSUANCE
                || mint.mint_authority != COption::None
                || mint.freeze_authority != COption::None
            {
                return Err(BootstrapError::Mint);
            }
            Ok(VerifiedExternalBootstrap {
                bindings: b.clone(),
                config_sequence: self.config_sequence,
                census_slot: census.slot,
            })
        }
    }
}

pub use external_archive_policy::*;

/// Full fixed-ID history under the caller's separately admitted source/runtime
/// semantics. Hash linkage proves consistency of named observations, not native
/// ledger authenticity, execution, current ELF admission or money conservation.
mod external_archive_policy {
    use super::super::{
        origin_artifact::VerifiedExternalGenesis,
        store::{
            CanonicalReceipt, ExternalBlockChunk, MAX_RETAINED_RECEIPTS, MAX_RETAINED_RECEIPT_BYTES,
        },
        transaction::{decode_transaction, TransactionReceipt},
    };
    use super::*;
    use crate::rpc::{
        Commitment, NativeOriginalBlockReceipt, NativeOriginalTransactionReceipt, RpcClient,
        RpcTransport,
    };
    use serde_json::Value;
    use sha2::{Digest, Sha256};
    use std::{io::Write, sync::Arc};

    const MAX_BLOCK_BYTES: usize = 8 * 1024 * 1024;
    const MAX_BLOCKS_PER_TICK: usize = 3;
    const MAX_TRANSACTIONS_PER_TICK: usize = 100;

    // Singleton choices keep the supported declaration closed without exposing
    // any trusted/admitted/completed flag. They are policy names, not witnesses.
    macro_rules! declaration_choice {
        ($name:ident, $variant:ident, $wire:literal) => {
            #[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
            pub enum $name {
                #[serde(rename = $wire)]
                $variant,
            }
        };
    }
    declaration_choice!(
        SourceEndpointV1,
        SolanaPublicDevnetRpc,
        "https://api.devnet.solana.com"
    );
    declaration_choice!(SourceTransportV1, DevnetHttps, "devnet_https");
    declaration_choice!(
        SourceTrustV1,
        NamedFinalizedObservationConsistency,
        "named_finalized_observation_consistency"
    );
    declaration_choice!(ArchiveCommitmentV1, Finalized, "finalized");
    declaration_choice!(ArchiveEncodingV1, Json, "json");
    declaration_choice!(ArchiveTransactionDetailsV1, Full, "full");
    declaration_choice!(
        ArchiveHistoryV1,
        AllProducedAncestorsGenesisToDeclaredT,
        "all_produced_ancestors_genesis_to_declared_t"
    );
    declaration_choice!(
        RuntimeGenesisV1,
        AgaveTicksOnlySlotZero,
        "agave_ticks_only_slot_zero"
    );
    declaration_choice!(ArchiveGapV1, RefuseIncomplete, "refuse_incomplete");
    declaration_choice!(
        ArchiveOriginalsV1,
        NativeOriginalExchange,
        "native_original_exchange"
    );
    declaration_choice!(ArchiveCensusV1, ExactDeclaredT, "exact_declared_t");
    declaration_choice!(
        ArchiveReadbackV1,
        RequiredCp8Readback,
        "required_cp8_readback"
    );
    declaration_choice!(
        RuntimeCodecV1,
        SolanaGenesisConfig3Bincode133,
        "solana-genesis-config/3.0.0+bincode/1.3.3"
    );
    declaration_choice!(
        RuntimeTransactionsV1,
        ResolvedLegacyV0V1CanonicalInstructions,
        "resolved_legacy_v0_v1_canonical_instructions"
    );
    declaration_choice!(
        RuntimeSystemV1,
        SystemCreateAndOwnerLifetime,
        "system_create_and_owner_lifetime"
    );
    declaration_choice!(
        RuntimeLoaderV1,
        Loader3ExactAllocationAndNextSlotVisibility,
        "loader3_exact_allocation_and_next_slot_visibility"
    );
    declaration_choice!(
        RuntimeMintV1,
        ClassicSplMint6IssuanceAuthorityFold,
        "classic_spl_mint6_issuance_authority_fold"
    );
    declaration_choice!(
        RuntimeProgramV1,
        FrozenAbiElfAndExistingCp4RejectedMutations,
        "frozen_abi_elf_and_existing_cp4_rejected_mutations"
    );
    declaration_choice!(
        RuntimeApplicabilityV1,
        RelevantRuleApplicabilityRequired,
        "relevant_rule_applicability_required"
    );

    /// Exact supported public-source policy. Finalized JSON and hash linkage
    /// describe named observations; this body never authenticates a native bank.
    #[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct SourceContractBodyV1 {
        pub version: u16,
        pub endpoint: SourceEndpointV1,
        pub transport: SourceTransportV1,
        pub genesis: HashBytes,
        pub program: PubkeyBytes,
        pub trust: SourceTrustV1,
        pub commitment: ArchiveCommitmentV1,
        pub encoding: ArchiveEncodingV1,
        pub max_supported_transaction_version: u8,
        pub transaction_details: ArchiveTransactionDetailsV1,
        pub rewards: bool,
        pub pinned_slot: u64,
        pub history: ArchiveHistoryV1,
        pub genesis_boundary: RuntimeGenesisV1,
        pub gaps: ArchiveGapV1,
        pub originals: ArchiveOriginalsV1,
        pub census: ArchiveCensusV1,
        pub independent_readback: ArchiveReadbackV1,
    }
    /// Immutable public source pins used by the slot-zero construction model.
    /// Their applicability to an actual external genesis is separately required.
    #[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct GenesisConstructionPinsV1 {
        pub agave_revision: String,
        pub ledger_sha256: String,
        pub entry_sha256: String,
        pub poh_sha256: String,
    }
    /// Frozen repository decoder/interface packages, not active bank features
    /// or proof that a particular native runtime executes every decoded version.
    #[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct DecoderDependencyPinsV1 {
        pub genesis_config: String,
        pub bincode: String,
        pub system_program: String,
        pub bpf_loader: String,
        pub loader_interface: String,
        pub token_interface: String,
        pub message: String,
    }
    /// Supported semantic declaration only. Decoded signer/writable privileges
    /// are requested message privileges, not native effective privilege proof.
    /// Legacy/V0/V1 names the repository decoder; the message interface pin does
    /// not assert native V1 execution. No applicability token is constructed.
    #[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct RuntimeSemanticsBodyV1 {
        pub version: u16,
        pub genesis: HashBytes,
        pub program: PubkeyBytes,
        pub native_artifact_sha256: HashBytes,
        pub native_codec: RuntimeCodecV1,
        pub genesis_construction: RuntimeGenesisV1,
        pub genesis_source_pins: GenesisConstructionPinsV1,
        pub decoder_dependencies: DecoderDependencyPinsV1,
        pub transactions: RuntimeTransactionsV1,
        pub system: RuntimeSystemV1,
        pub loader: RuntimeLoaderV1,
        pub mint: RuntimeMintV1,
        pub program_rules: RuntimeProgramV1,
        pub abi_digest: HashBytes,
        pub elf_digest: HashBytes,
        pub elf_byte_length: u64,
        pub interval_start: u64,
        pub interval_end: u64,
        pub applicability: RuntimeApplicabilityV1,
    }
    fn canonical_declaration_digest<T: serde::Serialize>(
        domain: &[u8],
        body: &T,
    ) -> Result<HashBytes, ExternalArchiveError> {
        // Fixed typed struct field order, compact JSON, no arbitrary map. The
        // existing 64KiB manifest reader bounds the embedded input beforehand.
        let bytes = serde_json::to_vec(body).map_err(|_| ExternalArchiveError::Binding)?;
        let mut h = Sha256::new();
        h.update(domain);
        h.update((bytes.len() as u64).to_be_bytes());
        h.update(bytes);
        Ok(h.finalize().into())
    }
    impl SourceContractBodyV1 {
        pub fn supported(d: &ExternalArchiveDeclaration) -> Self {
            Self {
                version: 1,
                endpoint: SourceEndpointV1::SolanaPublicDevnetRpc,
                transport: SourceTransportV1::DevnetHttps,
                genesis: d.genesis,
                program: d.program,
                trust: SourceTrustV1::NamedFinalizedObservationConsistency,
                commitment: ArchiveCommitmentV1::Finalized,
                encoding: ArchiveEncodingV1::Json,
                max_supported_transaction_version: 1,
                transaction_details: ArchiveTransactionDetailsV1::Full,
                rewards: true,
                pinned_slot: d.pinned_slot,
                history: ArchiveHistoryV1::AllProducedAncestorsGenesisToDeclaredT,
                genesis_boundary: RuntimeGenesisV1::AgaveTicksOnlySlotZero,
                gaps: ArchiveGapV1::RefuseIncomplete,
                originals: ArchiveOriginalsV1::NativeOriginalExchange,
                census: ArchiveCensusV1::ExactDeclaredT,
                independent_readback: ArchiveReadbackV1::RequiredCp8Readback,
            }
        }
        pub fn digest(&self) -> Result<HashBytes, ExternalArchiveError> {
            canonical_declaration_digest(b"flashpoint-source-contract-body/v1\0", self)
        }
        pub fn validate_for(
            &self,
            d: &ExternalArchiveDeclaration,
        ) -> Result<(), ExternalArchiveError> {
            if self != &Self::supported(d) || self.digest()? != d.source_contract_digest {
                return Err(ExternalArchiveError::Binding);
            }
            Ok(())
        }
    }
    impl RuntimeSemanticsBodyV1 {
        pub fn supported(d: &ExternalArchiveDeclaration, elf_digest: HashBytes) -> Self {
            Self {
                version: 1,
                genesis: d.genesis,
                program: d.program,
                native_artifact_sha256: d.native_artifact_digest,
                native_codec: RuntimeCodecV1::SolanaGenesisConfig3Bincode133,
                genesis_construction: RuntimeGenesisV1::AgaveTicksOnlySlotZero,
                genesis_source_pins: GenesisConstructionPinsV1 {
                    agave_revision: "v3.1.14".into(),
                    ledger_sha256: "40ba76020fa62d930f7b75a2795d6cd945563db625d7a69dd139965f7a864e83".into(),
                    entry_sha256: "11f1b44379608ef0215872465d031a65eac9d2a2d2e7d8d6c241f492ed9dd758".into(),
                    poh_sha256: "a078b0f47c224c6a6e328616ff0566aa452bbb9fa0120498f3331a83df98ff0f".into(),
                },
                decoder_dependencies: DecoderDependencyPinsV1 {
                    genesis_config: "solana-genesis-config@3.0.0#749eccc960e85c9b33608450093d256006253e1cb436b8380e71777840a3f675".into(),
                    bincode: "bincode@1.3.3#b1f45e9417d87227c7a56d22e471c6206462cba514c7590c09aff4cf6d1ddcad".into(),
                    system_program: "solana-system-program@3.1.14#8b4b6faeddf5a62c06991a9a077fd1097da6867060f884595a659b3b24dc3a4a".into(),
                    bpf_loader: "solana-bpf-loader-program@3.1.14#bb423db3faa08533a122f867456bb5b7aab211818af004552ea6df5f3c43ef49".into(),
                    loader_interface: "solana-loader-v3-interface@6.1.1#2e0538d4dbc9022e01616f1c58f2db98ece739c5d5ed4a2ef8737a953e76a2d4".into(),
                    token_interface: "spl-token-interface@2.0.0#8c564ac05a7c8d8b12e988a37d82695b5ba4db376d07ea98bc4882c81f96c7f3".into(),
                    message: "solana-message@3.1.0#0448b1fd891c5f46491e5dc7d9986385ba3c852c340db2911dd29faa01d2b08d".into(),
                },
                transactions: RuntimeTransactionsV1::ResolvedLegacyV0V1CanonicalInstructions,
                system: RuntimeSystemV1::SystemCreateAndOwnerLifetime,
                loader: RuntimeLoaderV1::Loader3ExactAllocationAndNextSlotVisibility,
                mint: RuntimeMintV1::ClassicSplMint6IssuanceAuthorityFold,
                program_rules: RuntimeProgramV1::FrozenAbiElfAndExistingCp4RejectedMutations,
                abi_digest: d.abi_digest,
                elf_digest,
                elf_byte_length: d.bootstrap.elf_byte_length,
                interval_start: 0,
                interval_end: d.pinned_slot,
                applicability: RuntimeApplicabilityV1::RelevantRuleApplicabilityRequired,
            }
        }
        pub fn digest(&self) -> Result<HashBytes, ExternalArchiveError> {
            canonical_declaration_digest(b"flashpoint-runtime-semantics-body/v1\0", self)
        }
        pub fn validate_for(
            &self,
            d: &ExternalArchiveDeclaration,
            elf_digest: HashBytes,
        ) -> Result<(), ExternalArchiveError> {
            if self != &Self::supported(d, elf_digest)
                || self.digest()? != d.runtime_semantics_digest
            {
                return Err(ExternalArchiveError::Binding);
            }
            Ok(())
        }
    }
    impl ExternalArchiveDeclaration {
        /// Validate exact supported declaration identity even for a caller-built
        /// manifest. This does not admit source/runtime or advance a prefix.
        fn validate_contract_declaration(
            &self,
            version: u16,
            elf_digest: HashBytes,
        ) -> Result<(), ExternalArchiveError> {
            match version {
                2 => Ok(()), // Historical digest-only declaration remains model-only.
                3 => {
                    SourceContractBodyV1::supported(self).validate_for(self)?;
                    RuntimeSemanticsBodyV1::supported(self, elf_digest)
                        .validate_for(self, elf_digest)
                }
                _ => Err(ExternalArchiveError::Binding),
            }
        }
    }

    /// Public expected bindings only. It contains no witness or completion flag.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ExternalArchiveDeclaration {
        pub genesis: HashBytes,
        pub program: PubkeyBytes,
        pub native_artifact_digest: HashBytes,
        pub abi_digest: HashBytes,
        pub source_contract_digest: HashBytes,
        pub runtime_semantics_digest: HashBytes,
        pub pinned_slot: u64,
        pub pinned_blockhash: HashBytes,
        pub census_digest: HashBytes,
        pub bootstrap: ExternalBootstrapBindings,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ExternalArchiveError {
        Binding,
        Genesis,
        Incomplete,
        Block,
        Transaction,
        Order,
        Drift,
        Limit,
        Bootstrap(BootstrapError),
    }
    pub struct ExternalBlockInput<'a> {
        pub slot: u64,
        pub value: &'a Value,
    }
    /// A handle cannot be deserialized or constructed from a manifest/Store
    /// frontier. It retains this exact in-memory bridge identity and immutable
    /// canonical receipt, so another scan or a changed receipt cannot substitute.
    #[derive(Clone, Debug)]
    pub struct CanonicalArchiveTransaction {
        bridge: Arc<()>,
        location: BootstrapTransaction,
        receipt: TransactionReceipt,
        observed_digest: HashBytes,
        // Shared ownership of the same native exchange, never a DTO constructor.
        original: Option<Arc<NativeOriginalTransactionReceipt>>,
    }
    impl CanonicalArchiveTransaction {
        pub fn location(&self) -> &BootstrapTransaction {
            &self.location
        }
        pub fn receipt(&self) -> &TransactionReceipt {
            &self.receipt
        }
        pub fn observation_digest(&self) -> HashBytes {
            self.observed_digest
        }
        /// getTransaction and the complete block entry must agree on every
        /// normalized observed byte, not merely event logs or decoded effects.
        pub fn crossmatch_transaction(&self, value: &Value) -> Result<(), ExternalArchiveError> {
            let receipt = decode_transaction(
                value,
                &self.location.signature,
                self.location.slot,
                &self.receipt_program(),
            )
            .map_err(|_| ExternalArchiveError::Transaction)?;
            if receipt != self.receipt || observation_digest(value)? != self.observed_digest {
                return Err(ExternalArchiveError::Drift);
            }
            Ok(())
        }
        fn receipt_program(&self) -> PubkeyBytes {
            market_client::ID.to_bytes()
        }
    }
    #[derive(Debug)]
    pub struct ExternalArchiveProgress {
        pub completed_blocks: usize,
        pub checked_transactions: usize,
        pub transactions: Vec<CanonicalArchiveTransaction>,
        /// Tracking observations emitted by the same canonical block decoder.
        pub chunks: Vec<ExternalBlockChunk>,
    }
    #[derive(Clone, Debug)]
    struct BridgeState {
        next_slot: Option<u64>,
        expected_blockhash: HashBytes,
        partial_digest: Option<HashBytes>,
        ordinal: u32,
        produced_blocks: u64,
        checked_transactions: u64,
        retained_transactions: u64,
        retained_observation_bytes: usize,
        retained_original_bytes: usize,
    }
    /// Not Clone: branching a scan must never share admission identity. Restart
    /// must replay native genesis and observed blocks to recreate private handles;
    /// a persisted phase/counter alone has no constructor for this proof.
    pub struct ExternalArchiveBridge {
        declaration: ExternalArchiveDeclaration,
        native: VerifiedExternalGenesis,
        manifest_binding: Option<(HashBytes, HashBytes)>,
        slot_zero: super::super::origin_artifact::SlotZeroCursor,
        anchor: Option<HashBytes>,
        identity: Arc<()>,
        state: BridgeState,
        native_source: Option<(String, RpcTransport)>,
    }
    /// RPC errors retain their existing caller classification.
    pub(crate) enum NativeArchiveTickError<E> {
        Archive(ExternalArchiveError),
        Original(ExternalArchiveError),
        Read(E),
    }
    /// Origin/bootstrap history proof only. Monetary rebuild, full account/ELF
    /// readback and independently admitted runtime semantics remain caller-owned.
    #[derive(Clone, Debug)]
    pub struct VerifiedExternalOriginHistory {
        declaration: ExternalArchiveDeclaration,
        manifest_binding: Option<(HashBytes, HashBytes)>,
        retained_transactions: Arc<[CanonicalArchiveTransaction]>,
        slot_zero_anchor: HashBytes,
        bootstrap: VerifiedExternalBootstrap,
        produced_blocks: u64,
        checked_transactions: u64,
        native_source: Option<(String, RpcTransport)>,
        normalized_bytes: usize,
        original_bytes: usize,
    }
    impl VerifiedExternalOriginHistory {
        pub(crate) fn native_observation_counts(&self) -> Option<(u64, usize, usize, usize)> {
            self.native_source.as_ref()?;
            if self
                .retained_transactions
                .iter()
                .any(|h| h.original.is_none())
            {
                return None;
            }
            Some((
                self.produced_blocks,
                self.retained_transactions.len(),
                self.normalized_bytes,
                self.original_bytes,
            ))
        }
        pub fn origin_slot(&self) -> u64 {
            0
        }
        pub fn genesis(&self) -> HashBytes {
            self.declaration.genesis
        }
        pub fn program(&self) -> PubkeyBytes {
            self.declaration.program
        }
        pub fn census_slot(&self) -> u64 {
            self.declaration.pinned_slot
        }
        pub fn census_digest(&self) -> HashBytes {
            self.declaration.census_digest
        }
        pub fn slot_zero_anchor(&self) -> HashBytes {
            self.slot_zero_anchor
        }
        pub fn produced_blocks(&self) -> u64 {
            self.produced_blocks
        }
        pub fn checked_transactions(&self) -> u64 {
            self.checked_transactions
        }
        pub fn declaration(&self) -> &ExternalArchiveDeclaration {
            &self.declaration
        }
        pub fn bootstrap(&self) -> &VerifiedExternalBootstrap {
            &self.bootstrap
        }
        pub(crate) fn manifest_binding(&self) -> Option<(HashBytes, HashBytes)> {
            self.manifest_binding
        }
        pub(crate) fn retained_count(&self) -> usize {
            self.retained_transactions.len()
        }
        /// Match ALL retained SQL observations to the immutable handles from
        /// this completed live scan. Equal public declarations are insufficient.
        pub(crate) fn crossmatch_retained(
            &self,
            receipts: &[CanonicalReceipt],
        ) -> Result<(), ExternalArchiveError> {
            if receipts.len() != self.retained_transactions.len() {
                return Err(ExternalArchiveError::Incomplete);
            }
            for (canonical, handle) in receipts.iter().zip(self.retained_transactions.iter()) {
                let r = &canonical.context;
                let location = handle.location();
                if r.genesis != self.genesis()
                    || r.program != self.program()
                    || !r.finalized
                    || r.context_slot != self.census_slot()
                    || r.signature.as_slice() != location.signature.as_slice()
                    || r.slot != location.slot
                    || r.block_hash != location.blockhash
                    || r.block_ordinal != location.transaction_ordinal
                {
                    return Err(ExternalArchiveError::Binding);
                }
                handle.crossmatch_transaction(&r.raw)?;
            }
            Ok(())
        }
    }
    impl ExternalArchiveBridge {
        pub fn new(
            declaration: ExternalArchiveDeclaration,
            native: VerifiedExternalGenesis,
        ) -> Result<Self, ExternalArchiveError> {
            let d = &declaration;
            if d.genesis != native.genesis()
                || d.program != native.program()
                || d.native_artifact_digest != native.artifact_digest()
                || d.program != market_client::ID.to_bytes()
                || d.bootstrap.program != d.program
                || d.bootstrap.program_data != native.programdata()
                || d.pinned_slot == 0
                || [
                    d.genesis,
                    d.native_artifact_digest,
                    d.abi_digest,
                    d.source_contract_digest,
                    d.runtime_semantics_digest,
                    d.pinned_blockhash,
                    d.census_digest,
                ]
                .contains(&[0; 32])
            {
                return Err(ExternalArchiveError::Binding);
            }
            ExternalBootstrapFold::new(d.bootstrap.clone())
                .map_err(ExternalArchiveError::Bootstrap)?;
            let b = &d.bootstrap;
            if [
                &b.program_create,
                &b.deploy,
                &b.mint_create,
                &b.mint_initialize,
                &b.mint_revoke,
                &b.config_initialize,
            ]
            .into_iter()
            .chain(b.mint_issuance.iter())
            .chain(b.config_transitions.iter().map(|t| &t.locator))
            .any(|l| l.slot > d.pinned_slot)
            {
                return Err(ExternalArchiveError::Binding);
            }
            let state = BridgeState {
                next_slot: Some(d.pinned_slot),
                expected_blockhash: d.pinned_blockhash,
                partial_digest: None,
                ordinal: 0,
                produced_blocks: 0,
                checked_transactions: 0,
                retained_transactions: 0,
                retained_observation_bytes: 0,
                retained_original_bytes: 0,
            };
            let slot_zero = native.begin_slot_zero();
            Ok(Self {
                declaration,
                native,
                manifest_binding: None,
                slot_zero,
                anchor: None,
                identity: Arc::new(()),
                state,
                native_source: None,
            })
        }
        /// Bind a scan to the complete expected manifest. This is declaration
        /// identity only, not admission of runtime, archive or current accounts.
        pub fn from_manifest(
            manifest: &OriginManifest,
            native: VerifiedExternalGenesis,
        ) -> Result<Self, ExternalArchiveError> {
            let OriginProof::ExternalArchiveGenesis {
                public_genesis,
                native_codec,
                declaration,
                profile,
            } = &manifest.proof
            else {
                return Err(ExternalArchiveError::Binding);
            };
            public_genesis
                .validate_declaration()
                .map_err(|_| ExternalArchiveError::Binding)?;
            crate::reconcile::DevnetProfile::new(profile.clone())
                .map_err(|_| ExternalArchiveError::Binding)?;
            let b = &declaration.bootstrap;
            let final_config = BootstrapConfig {
                admin: profile.roles.admin,
                creator: profile.roles.creator,
                resolver: profile.roles.resolver,
                pauser: profile.roles.pauser,
                treasury: profile.roles.rent_refund_to,
            };
            declaration.validate_contract_declaration(manifest.version, profile.elf_digest)?;
            if !matches!(manifest.version, 2 | 3)
                || manifest.origin_slot != 0
                || manifest.origin_signature.is_some()
                || native_codec != "solana-genesis-config/3.0.0+bincode/1.3.3"
                || public_genesis.raw_sha256 != native.artifact_digest()
                || declaration.native_artifact_digest != public_genesis.raw_sha256
                || manifest.genesis != profile.genesis
                || manifest.genesis != declaration.genesis
                || manifest.program != profile.program
                || manifest.program != declaration.program
                || manifest.abi_digest != profile.abi_digest
                || manifest.abi_digest != declaration.abi_digest
                || manifest.usdc_mint != profile.mint
                || profile.program != b.program
                || profile.program_data != b.program_data
                || profile.config != b.config
                || profile.mint != b.mint
                || profile.referral_vault != b.referral_vault
                || profile.upgrade_authority != b.upgrade_authority
                || profile.elf_byte_length != b.elf_byte_length
                || final_config != b.final_config
            {
                return Err(ExternalArchiveError::Binding);
            }
            let mut bridge = Self::new(declaration.clone(), native)?;
            bridge.manifest_binding = Some((manifest_digest(manifest), profile.elf_digest));
            Ok(bridge)
        }
        pub fn declaration(&self) -> &ExternalArchiveDeclaration {
            &self.declaration
        }
        pub(crate) fn manifest_binding(&self) -> Option<(HashBytes, HashBytes)> {
            self.manifest_binding
        }
        pub(crate) fn native_genesis(&self) -> &VerifiedExternalGenesis {
            &self.native
        }
        /// At most the sole native artifact owner's 100000 hash steps per call.
        pub fn advance_genesis(&mut self) -> Result<bool, ExternalArchiveError> {
            if self.anchor.is_none() {
                self.anchor = self
                    .native
                    .advance_slot_zero(&mut self.slot_zero)
                    .map_err(|_| ExternalArchiveError::Genesis)?;
            }
            Ok(self.anchor.is_some())
        }
        /// Tracking data only; deserializing this cursor cannot create a bridge.
        pub fn slot_zero_cursor(&self) -> &super::super::origin_artifact::SlotZeroCursor {
            &self.slot_zero
        }
        pub fn expected_blockhash(&self) -> HashBytes {
            self.state.expected_blockhash
        }
        pub fn next_slot(&self) -> Option<u64> {
            self.state.next_slot
        }
        pub fn next_transaction_ordinal(&self) -> u32 {
            self.state.ordinal
        }
        pub fn partial_block_digest(&self) -> Option<HashBytes> {
            self.state.partial_digest
        }
        pub fn derived_anchor(&self) -> Option<HashBytes> {
            self.anchor
        }
        pub fn produced_blocks(&self) -> u64 {
            self.state.produced_blocks
        }
        pub fn checked_transactions(&self) -> u64 {
            self.state.checked_transactions
        }
        /// Only the same typed RPC client selects the expected native channel.
        /// This is provenance binding, not authentic source/runtime admission.
        pub(crate) fn bind_native_source(
            &mut self,
            rpc: &RpcClient,
        ) -> Result<(), ExternalArchiveError> {
            if self.native_source.is_some()
                || self.state.produced_blocks != 0
                || self.state.checked_transactions != 0
                || self.state.partial_digest.is_some()
            {
                return Err(ExternalArchiveError::Order);
            }
            self.native_source = Some((rpc.endpoint(), rpc.transport()));
            Ok(())
        }
        pub(crate) fn native_observation_counts(&self) -> Option<(u64, usize, usize, usize)> {
            self.native_source.as_ref()?;
            Some((
                self.state.produced_blocks,
                self.state.retained_transactions as usize,
                self.state.retained_observation_bytes,
                self.state.retained_original_bytes,
            ))
        }
        /// Consume original block exchanges through the same decoder. Irrelevant
        /// block bodies are transient. Relevant originals share this private lineage.
        /// No bridge state changes before ALL native crossmatches and caps pass.
        pub(crate) fn advance_native_tick<E>(
            &mut self,
            block: NativeOriginalBlockReceipt,
            mut read: impl FnMut(
                &CanonicalArchiveTransaction,
            ) -> Result<NativeOriginalTransactionReceipt, E>,
        ) -> Result<ExternalArchiveProgress, NativeArchiveTickError<E>> {
            let fail = NativeArchiveTickError::Archive;
            let (endpoint, transport) = self
                .native_source
                .as_ref()
                .ok_or_else(|| fail(ExternalArchiveError::Binding))?;
            if block.endpoint() != endpoint
                || block.transport() != *transport
                || block.commitment() != Commitment::Finalized
            {
                return Err(fail(ExternalArchiveError::Binding));
            }
            let value = block
                .receipt()
                .ok_or_else(|| fail(ExternalArchiveError::Incomplete))?;
            let (mut state, mut progress) = self
                .prepare_tick(&[ExternalBlockInput {
                    slot: block.slot(),
                    value,
                }])
                .map_err(fail)?;
            for handle in &mut progress.transactions {
                let original = read(handle).map_err(NativeArchiveTickError::Read)?;
                if !Arc::ptr_eq(&handle.bridge, &self.identity)
                    || original.endpoint() != endpoint
                    || original.transport() != *transport
                    || original.commitment() != Commitment::Finalized
                    || *original.signature() != handle.location.signature
                {
                    return Err(NativeArchiveTickError::Original(
                        ExternalArchiveError::Binding,
                    ));
                }
                handle
                    .crossmatch_transaction(
                        original
                            .receipt()
                            .ok_or_else(|| fail(ExternalArchiveError::Incomplete))?,
                    )
                    .map_err(NativeArchiveTickError::Original)?;
                // New raw measurement of the SAME relevant domain. No ALL-block cap.
                state.retained_original_bytes = checked_original_bytes(
                    state.retained_original_bytes,
                    original.request_body().len(),
                    original.response_body().len(),
                )
                .map_err(fail)?;
                handle.original = Some(Arc::new(original));
            }
            self.state = state;
            Ok(progress)
        }
        /// Admit one bounded model tick atomically. Native-bound bridges cannot
        /// be advanced from DTOs or persisted counters. Original model semantics stay intact.
        pub fn advance_tick(
            &mut self,
            blocks: &[ExternalBlockInput<'_>],
        ) -> Result<ExternalArchiveProgress, ExternalArchiveError> {
            if self.native_source.is_some() {
                return Err(ExternalArchiveError::Binding);
            }
            let (state, progress) = self.prepare_tick(blocks)?;
            self.state = state;
            Ok(progress)
        }
        fn prepare_tick(
            &self,
            blocks: &[ExternalBlockInput<'_>],
        ) -> Result<(BridgeState, ExternalArchiveProgress), ExternalArchiveError> {
            let anchor = self.anchor.ok_or(ExternalArchiveError::Genesis)?;
            if blocks.len() > MAX_BLOCKS_PER_TICK {
                return Err(ExternalArchiveError::Limit);
            }
            let mut state = self.state.clone();
            let mut progress = ExternalArchiveProgress {
                completed_blocks: 0,
                checked_transactions: 0,
                transactions: vec![],
                chunks: vec![],
            };
            for input in blocks {
                if progress.checked_transactions == MAX_TRANSACTIONS_PER_TICK {
                    break;
                }
                if state.next_slot != Some(input.slot) || input.slot == 0 {
                    return Err(ExternalArchiveError::Order);
                }
                let block = decode_block(input)?;
                if block.blockhash != state.expected_blockhash {
                    return Err(ExternalArchiveError::Block);
                }
                if state.partial_digest.is_some_and(|old| old != block.digest) {
                    return Err(ExternalArchiveError::Drift);
                }
                if usize::try_from(state.ordinal)
                    .ok()
                    .is_none_or(|n| n > block.transactions.len())
                {
                    return Err(ExternalArchiveError::Order);
                }
                let first_ordinal = state.ordinal;
                let first_relevant = progress.transactions.len();
                while (state.ordinal as usize) < block.transactions.len()
                    && progress.checked_transactions < MAX_TRANSACTIONS_PER_TICK
                {
                    let entry = &block.transactions[state.ordinal as usize];
                    let signature = transaction_signature(entry)?;
                    let mut observed = entry.clone();
                    observed["slot"] = Value::from(input.slot);
                    observed["blockTime"] = block.block_time.clone();
                    let receipt = decode_transaction(
                        &observed,
                        &signature,
                        input.slot,
                        &self.declaration.program,
                    )
                    .map_err(|_| ExternalArchiveError::Transaction)?;
                    if relevant(&receipt, &self.declaration.bootstrap) {
                        let (observed_digest, observed_bytes) =
                            observation_digest_and_size(&observed)?;
                        let retained_count = state
                            .retained_transactions
                            .checked_add(1)
                            .ok_or(ExternalArchiveError::Limit)?;
                        let retained_bytes = state
                            .retained_observation_bytes
                            .checked_add(observed_bytes)
                            .ok_or(ExternalArchiveError::Limit)?;
                        // Reuse the existing Store's structural aggregate policy.
                        // The current bounded block/normalized row is temporary;
                        // reject before keeping another decoded handle or tick.
                        if retained_count > MAX_RETAINED_RECEIPTS as u64
                            || retained_bytes > MAX_RETAINED_RECEIPT_BYTES
                        {
                            return Err(ExternalArchiveError::Limit);
                        }
                        progress.transactions.push(CanonicalArchiveTransaction {
                            bridge: Arc::clone(&self.identity),
                            location: BootstrapTransaction {
                                signature,
                                slot: input.slot,
                                blockhash: block.blockhash,
                                transaction_ordinal: state.ordinal,
                            },
                            receipt,
                            observed_digest,
                            original: None,
                        });
                        state.retained_transactions = retained_count;
                        state.retained_observation_bytes = retained_bytes;
                    }
                    state.ordinal = state
                        .ordinal
                        .checked_add(1)
                        .ok_or(ExternalArchiveError::Limit)?;
                    state.checked_transactions = state
                        .checked_transactions
                        .checked_add(1)
                        .ok_or(ExternalArchiveError::Limit)?;
                    progress.checked_transactions += 1;
                }
                progress.chunks.push(ExternalBlockChunk {
                    slot: input.slot,
                    block_hash: block.blockhash,
                    parent_slot: block.parent_slot,
                    previous_block_hash: block.previous_blockhash,
                    raw_digest: block.digest,
                    transaction_count: block.transactions.len() as u32,
                    first_ordinal,
                    next_ordinal: state.ordinal,
                    relevant_receipts: (progress.transactions.len() - first_relevant) as u32,
                });
                if state.ordinal as usize == block.transactions.len() {
                    if block.parent_slot == 0 && block.previous_blockhash != anchor {
                        return Err(ExternalArchiveError::Block);
                    }
                    state.next_slot = (block.parent_slot != 0).then_some(block.parent_slot);
                    state.expected_blockhash = block.previous_blockhash;
                    state.partial_digest = None;
                    state.ordinal = 0;
                    state.produced_blocks = state
                        .produced_blocks
                        .checked_add(1)
                        .ok_or(ExternalArchiveError::Limit)?;
                    progress.completed_blocks += 1;
                } else {
                    state.partial_digest = Some(block.digest);
                    break;
                }
            }
            Ok((state, progress))
        }
        /// Only immutable handles produced by this completed bridge may be
        /// replayed. Exact count plus strict positional uniqueness proves that
        /// none of the retained native lifetime frames was dropped or repeated.
        pub fn finish_bootstrap(
            self,
            transactions: Vec<CanonicalArchiveTransaction>,
            census: &BootstrapCensus,
        ) -> Result<VerifiedExternalOriginHistory, ExternalArchiveError> {
            if self.state.next_slot.is_some()
                || self.state.partial_digest.is_some()
                || self.state.produced_blocks == 0
                || census.slot != self.declaration.pinned_slot
                || u64::try_from(transactions.len()).ok() != Some(self.state.retained_transactions)
            {
                return Err(ExternalArchiveError::Incomplete);
            }
            let mut fold = ExternalBootstrapFold::new(self.declaration.bootstrap.clone())
                .map_err(ExternalArchiveError::Bootstrap)?;
            let mut last = None;
            for transaction in &transactions {
                let position = (
                    transaction.location.slot,
                    transaction.location.transaction_ordinal,
                );
                if !Arc::ptr_eq(&transaction.bridge, &self.identity)
                    || self.native_source.is_some() && transaction.original.is_none()
                    || last.is_some_and(|old| old >= position)
                {
                    return Err(ExternalArchiveError::Order);
                }
                fold.observe_transaction(&transaction.location, &transaction.receipt)
                    .map_err(ExternalArchiveError::Bootstrap)?;
                last = Some(position);
            }
            let bootstrap = fold
                .finish(census)
                .map_err(ExternalArchiveError::Bootstrap)?;
            Ok(VerifiedExternalOriginHistory {
                declaration: self.declaration,
                manifest_binding: self.manifest_binding,
                retained_transactions: transactions.into(),
                slot_zero_anchor: self.anchor.ok_or(ExternalArchiveError::Genesis)?,
                bootstrap,
                produced_blocks: self.state.produced_blocks,
                checked_transactions: self.state.checked_transactions,
                native_source: self.native_source,
                normalized_bytes: self.state.retained_observation_bytes,
                original_bytes: self.state.retained_original_bytes,
            })
        }
    }
    #[cfg(test)]
    mod native_original_retention_controls {
        use super::*;
        #[test]
        fn relevant_original_byte_budget_is_exact_and_separate_from_normalized_bytes() {
            assert_eq!(
                checked_original_bytes(MAX_RETAINED_RECEIPT_BYTES - 3, 1, 2),
                Ok(MAX_RETAINED_RECEIPT_BYTES)
            );
            assert_eq!(
                checked_original_bytes(MAX_RETAINED_RECEIPT_BYTES - 3, 1, 3),
                Err(ExternalArchiveError::Limit)
            );
            // Tiny normalized JSON cannot permit excessive raw entity whitespace.
            assert_eq!(
                checked_original_bytes(0, 1, MAX_RETAINED_RECEIPT_BYTES),
                Err(ExternalArchiveError::Limit)
            );
        }
        #[test]
        fn relevant_original_byte_arithmetic_overflow_refuses() {
            assert_eq!(
                checked_original_bytes(0, usize::MAX, 1),
                Err(ExternalArchiveError::Limit)
            );
            assert_eq!(
                checked_original_bytes(usize::MAX, 1, 0),
                Err(ExternalArchiveError::Limit)
            );
            assert_eq!(checked_original_bytes(0, 0, 0), Ok(0));
        }
    }
    // Trigger: ALL retained relevant original request+response bytes exceed 64 MiB.
    // Cost: bounded originals plus existing normalized storage and one transient block.
    // Removal: reviewed bounded streaming provenance inside this same history owner.
    fn checked_original_bytes(
        current: usize,
        request: usize,
        response: usize,
    ) -> Result<usize, ExternalArchiveError> {
        let bytes = request
            .checked_add(response)
            .ok_or(ExternalArchiveError::Limit)?;
        let total = current
            .checked_add(bytes)
            .ok_or(ExternalArchiveError::Limit)?;
        if total > MAX_RETAINED_RECEIPT_BYTES {
            return Err(ExternalArchiveError::Limit);
        }
        Ok(total)
    }
    fn relevant(receipt: &TransactionReceipt, bindings: &ExternalBootstrapBindings) -> bool {
        let tracked = [
            bindings.program,
            bindings.program_data,
            bindings.config,
            bindings.referral_vault,
            bindings.mint,
        ];
        if receipt
            .account_keys
            .iter()
            .any(|k| tracked.contains(&k.pubkey))
        {
            return true;
        }
        // Conservatively retain every native System instruction: program owner
        // may exist only in its data, with no target-program message key. The
        // existing bootstrap fold remains the sole System/loader/token decoder.
        let native: Vec<PubkeyBytes> = [
            "11111111111111111111111111111111",
            "BPFLoaderUpgradeab1e11111111111111111111111",
            "LoaderV411111111111111111111111111111111111",
            "BPFLoader2111111111111111111111111111111111",
            "BPFLoader1111111111111111111111111111111111",
            "NativeLoader1111111111111111111111111111111",
        ]
        .iter()
        .map(|id| {
            id.parse::<anchor_lang::prelude::Pubkey>()
                .expect("fixed native public ID")
                .to_bytes()
        })
        .chain(std::iter::once(anchor_spl::token::ID.to_bytes()))
        .collect();
        receipt.instructions.iter().any(|i| {
            receipt
                .account_keys
                .get(usize::from(i.program_index))
                .is_some_and(|k| native.contains(&k.pubkey))
        })
    }
    struct DecodedBlock<'a> {
        blockhash: HashBytes,
        previous_blockhash: HashBytes,
        parent_slot: u64,
        block_time: &'a Value,
        transactions: &'a Vec<Value>,
        digest: HashBytes,
    }
    fn fixed<const N: usize>(value: &Value) -> Result<[u8; N], ExternalArchiveError> {
        let text = value.as_str().ok_or(ExternalArchiveError::Block)?;
        let bytes: [u8; N] = bs58::decode(text)
            .into_vec()
            .map_err(|_| ExternalArchiveError::Block)?
            .try_into()
            .map_err(|_| ExternalArchiveError::Block)?;
        if bs58::encode(bytes).into_string() != text {
            return Err(ExternalArchiveError::Block);
        }
        Ok(bytes)
    }
    fn transaction_signature(entry: &Value) -> Result<SignatureBytes, ExternalArchiveError> {
        let object = entry.as_object().ok_or(ExternalArchiveError::Transaction)?;
        if object.len() != 3
            || object
                .keys()
                .any(|k| !matches!(k.as_str(), "transaction" | "meta" | "version"))
        {
            return Err(ExternalArchiveError::Transaction);
        }
        fixed(&entry["transaction"]["signatures"][0]).map_err(|_| ExternalArchiveError::Transaction)
    }
    fn decode_block<'a>(
        input: &ExternalBlockInput<'a>,
    ) -> Result<DecodedBlock<'a>, ExternalArchiveError> {
        let object = input.value.as_object().ok_or(ExternalArchiveError::Block)?;
        if object.keys().any(|k| {
            !matches!(
                k.as_str(),
                "slot"
                    | "blockhash"
                    | "previousBlockhash"
                    | "parentSlot"
                    | "blockTime"
                    | "blockHeight"
                    | "transactions"
                    | "rewards"
                    | "numRewardPartitions"
            )
        }) || object
            .get("slot")
            .is_some_and(|s| s.as_u64() != Some(input.slot))
        {
            return Err(ExternalArchiveError::Block);
        }
        let blockhash = fixed(&input.value["blockhash"])?;
        let previous_blockhash = fixed(&input.value["previousBlockhash"])?;
        let parent_slot = input.value["parentSlot"]
            .as_u64()
            .ok_or(ExternalArchiveError::Block)?;
        let block_time = object.get("blockTime").ok_or(ExternalArchiveError::Block)?;
        if parent_slot >= input.slot
            || !block_time.is_null() && block_time.as_i64().is_none()
            || object
                .get("blockHeight")
                .is_some_and(|v| !v.is_null() && v.as_u64().is_none())
            || object
                .get("numRewardPartitions")
                .is_some_and(|v| !v.is_null() && v.as_u64().is_none())
            || !input.value["rewards"].is_array()
        {
            return Err(ExternalArchiveError::Block);
        }
        let transactions = input.value["transactions"]
            .as_array()
            .ok_or(ExternalArchiveError::Block)?;
        if transactions.len() > u32::MAX as usize {
            return Err(ExternalArchiveError::Limit);
        }
        let mut signatures = BTreeSet::new();
        for entry in transactions {
            if !signatures.insert(transaction_signature(entry)?) {
                return Err(ExternalArchiveError::Transaction);
            }
        }
        Ok(DecodedBlock {
            blockhash,
            previous_blockhash,
            parent_slot,
            block_time,
            transactions,
            digest: observation_digest(input.value)?,
        })
    }
    fn observation_digest(value: &Value) -> Result<HashBytes, ExternalArchiveError> {
        Ok(observation_digest_and_size(value)?.0)
    }
    fn observation_digest_and_size(
        value: &Value,
    ) -> Result<(HashBytes, usize), ExternalArchiveError> {
        struct BoundedDigest {
            hash: Sha256,
            bytes: usize,
        }
        impl Write for BoundedDigest {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if bytes.len() > MAX_BLOCK_BYTES.saturating_sub(self.bytes) {
                    return Err(std::io::Error::other("observation size cap"));
                }
                self.hash.update(bytes);
                self.bytes += bytes.len();
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut writer = BoundedDigest {
            hash: Sha256::new(),
            bytes: 0,
        };
        writer
            .hash
            .update(b"flashpoint-external-archive-observation-v1");
        serde_json::to_writer(&mut writer, value).map_err(|_| ExternalArchiveError::Limit)?;
        Ok((writer.hash.finalize().into(), writer.bytes))
    }
    /// Native origin/bootstrap plus the original sequence/census policy. This
    /// returns a history prefix only; the caller still requires money rebuild.
    pub fn evaluate_external_prefix(
        proof: &VerifiedExternalOriginHistory,
        census_digest: HashBytes,
        evidence: &PrefixEvidence,
    ) -> Result<u64, HistoryError> {
        let d = proof.declaration();
        if evidence.genesis != d.genesis
            || evidence.program != d.program
            || evidence.abi_digest != d.abi_digest
            || evidence.census_slot != d.pinned_slot
            || census_digest != d.census_digest
            || evidence.local_elf_digest.is_some()
            || evidence.origin_witness.is_some()
        {
            return Err(HistoryError::Binding);
        }
        evaluate_census_prefix(proof.origin_slot(), evidence)
    }
}

#[cfg(test)]
mod fp005_init_config_factor_source_tests {
    use super::*;
    use crate::indexer::transaction::{
        CanonicalInstruction, EventCpi, InstructionPosition, ResolvedAccount, TransactionReceipt,
        TransactionVersion,
    };
    use anchor_lang::{prelude::Pubkey, AnchorSerialize, Discriminator, InstructionData};
    // Simulated canonical instructions, not RPC/Bank/owned issuer evidence.
    #[test]
    fn owned_index_bootstrap_one_config_event_and_generated_privileges_source_control() {
        let program = market_client::ID.to_bytes();
        let config = Pubkey::find_program_address(&[b"config"], &market_client::ID)
            .0
            .to_bytes();
        let referral_vault = Pubkey::find_program_address(&[b"referral_vault"], &market_client::ID)
            .0
            .to_bytes();
        let event_authority =
            Pubkey::find_program_address(&[b"__event_authority"], &market_client::ID)
                .0
                .to_bytes();
        let program_data = [5; 32];
        let upgrade = [4; 32];
        let mint = [6; 32];
        let c = BootstrapConfig {
            admin: [11; 32],
            creator: [12; 32],
            resolver: [13; 32],
            pauser: [14; 32],
            treasury: [15; 32],
        };
        let keys = [
            config,
            referral_vault,
            [3; 32],
            upgrade,
            program_data,
            mint,
            c.treasury,
            anchor_spl::token::ID.to_bytes(),
            anchor_lang::solana_program::system_program::ID.to_bytes(),
            event_authority,
            program,
        ];
        let accounts = keys
            .iter()
            .enumerate()
            .map(|(n, key)| ResolvedAccount {
                pubkey: *key,
                is_signer: n == 2 || n == 3,
                is_writable: n <= 2,
            })
            .collect();
        let instruction = CanonicalInstruction {
            outer_index: 0,
            inner_ordinal: None,
            program_index: 10,
            account_indices: (0..11).collect(),
            data: market_client::instruction::InitConfig {
                authorities: market_client::InitAuthorities {
                    admin: Pubkey::new_from_array(c.admin),
                    creator_authority: Pubkey::new_from_array(c.creator),
                    resolver_authority: Pubkey::new_from_array(c.resolver),
                    pauser_authority: Pubkey::new_from_array(c.pauser),
                },
            }
            .data(),
            stack_height: 1,
            ancestors: vec![],
        };
        let event = market_client::events::ConfigChanged {
            envelope: market_client::events::GlobalEnvelope {
                schema_version: 1,
                subject: Pubkey::new_from_array(config),
                subject_seq: 1,
                slot: 42,
                unix_ts: 123,
            },
        };
        let mut data = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
        data.extend(market_client::events::ConfigChanged::DISCRIMINATOR);
        event.serialize(&mut data).unwrap();
        let frame = CanonicalInstruction {
            outer_index: 0,
            inner_ordinal: Some(0),
            program_index: 10,
            account_indices: vec![9],
            data: data.clone(),
            stack_height: 2,
            ancestors: vec![InstructionPosition {
                outer_index: 0,
                inner_ordinal: None,
            }],
        };
        let receipt = TransactionReceipt {
            version: TransactionVersion::Legacy,
            slot: 42,
            block_time: Some(123),
            recent_blockhash: [7; 32],
            success: true,
            events: vec![EventCpi {
                outer_index: 0,
                inner_ordinal: 0,
                data,
            }],
            static_account_count: 11,
            account_keys: accounts,
            instructions: vec![instruction.clone(), frame],
        };
        let check = |r: &TransactionReceipt| {
            validate_init_config_instruction(
                r,
                &instruction,
                program,
                config,
                referral_vault,
                upgrade,
                program_data,
                mint,
                &c,
            )
        };
        assert!(
            check(&receipt).is_ok(),
            "ONE_CANONICAL_INITCONFIG_OWNER_REQUIRED"
        );
        let mut missing = receipt.clone();
        missing.events.clear();
        assert!(
            check(&missing).is_err(),
            "ONE_BOOTSTRAP_EVENT_OWNER_REQUIRED"
        );
        let mut privilege = receipt.clone();
        privilege.account_keys[3].is_signer = false;
        assert!(check(&privilege).is_err());
        let mut duplicate = receipt.clone();
        duplicate.events.push(receipt.events[0].clone());
        assert!(check(&duplicate).is_err());
        let mut subject = receipt.clone();
        subject.account_keys[9].pubkey = [99; 32];
        assert!(check(&subject).is_err());
    }
}

/// Reuse the sole anchored public-file reader and sole native absence decoder.
/// Opening a public declaration never converts it into local preload evidence.
pub fn verify_external_origin_artifact(
    artifact: &PublicGenesisArtifact,
    genesis: HashBytes,
    program: PubkeyBytes,
) -> Result<super::origin_artifact::VerifiedExternalGenesis, OriginProbeError> {
    let bytes = read_public_genesis(artifact)?;
    super::origin_artifact::verify_external_genesis(&bytes, artifact.raw_sha256, genesis, program)
        .map_err(|_| OriginProbeError::Binding)
}
