//! Bounded discovery and receipt work; the existing Store owns every SQL write.
use super::{
    census::{validate_census, CensusSnapshot},
    decode_receipt,
    history::{
        self, CensusTarget, HistoryBlocker, OriginManifest, OriginProof, OriginWitness,
        PageRequest, PrefixEvidence, ScanMode, StreamKey,
    },
    store::{
        ExternalFrontierPhase, ExternalOriginDeclaration, ExternalOriginFrontier, IndexBatch,
        IndexBinding, IndexJob, IndexSnapshot, ReceiptInput,
    },
    ReceiptContext, SemanticEventKey,
};
use crate::{
    api::{LocalApi, RpcDemoObservationSource},
    planner::PlannerPolicy,
    public_replay::{Catalog, Manifest},
    reconcile::{
        DemoProfileBindings, ExpectedRoles, LocalRehearsalProfile, LocalRehearsalProfileBindings,
    },
    rpc::{
        AccountSnapshot, AddressSignature, Commitment, DevnetRpc, LoopbackRpc, ProgramAccount,
        ProgramAccountSnapshot, RpcAccount, RpcClient, RpcLimits, SignaturePageConfig,
    },
    store::{digest_bytes, Store},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Debug)]
pub enum RunError {
    Arguments,
    PublicManifest,
    Binding,
    Origin,
    Rpc,
    Admission,
    Storage,
    Incident,
    FinancialIntegrity,
}
impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "indexer refused: {self:?}")
    }
}
impl std::error::Error for RunError {}
type Result<T> = std::result::Result<T, RunError>;
fn owned_financial_failure(error: crate::store::DemoControlError) -> RunError {
    if error == crate::store::DemoControlError::FinancialIntegrity {
        RunError::FinancialIntegrity
    } else {
        RunError::Incident
    }
}
#[cfg(test)]
mod financial_failure_tests {
    use super::*;
    #[test]
    fn only_typed_read_integrity_is_promoted() {
        use crate::store::DemoControlError;
        assert!(matches!(
            owned_financial_failure(DemoControlError::FinancialIntegrity),
            RunError::FinancialIntegrity
        ));
        for error in [
            DemoControlError::Unavailable,
            DemoControlError::Invalid,
            DemoControlError::Conflict,
        ] {
            assert!(matches!(owned_financial_failure(error), RunError::Incident));
        }
    }
}
fn withdraw_failed_financial_view(api: &mut LocalApi, error: &RunError) {
    if matches!(error, RunError::FinancialIntegrity) {
        api.clear_integrity_financial_model();
    } else {
        api.clear_financial_model();
    }
}

/// Sole bounded transaction/block receipt crossmatch, shared with the terminal producer.
/// Returned ReceiptInput is data; this function does not issue terminal evidence.
pub(crate) fn read_native_receipt(
    rpc: &RpcClient,
    genesis: &[u8; 32],
    program: &[u8; 32],
    signature: &[u8; 64],
    slot: u64,
    commitment: Commitment,
    floor: u64,
) -> Result<Option<ReceiptInput>> {
    let Some(raw) = rpc
        .transaction_receipt(signature, &commitment)
        .map_err(|_| RunError::Rpc)?
    else {
        return Ok(None);
    };
    if raw["slot"].as_u64() != Some(slot) || slot > floor {
        return Ok(None);
    }
    let Some(block) = rpc
        .block_receipt(slot, &commitment)
        .map_err(|_| RunError::Rpc)?
    else {
        return Ok(None);
    };
    crossmatch_native_receipt(
        genesis, program, signature, slot, commitment, floor, &raw, &block,
    )
}
/// Pure exact crossmatch shared by ordinary and custody-bound native ports.
fn crossmatch_native_receipt(
    genesis: &[u8; 32],
    program: &[u8; 32],
    signature: &[u8; 64],
    slot: u64,
    commitment: Commitment,
    floor: u64,
    raw: &Value,
    block: &Value,
) -> Result<Option<ReceiptInput>> {
    let signature_text = bs58::encode(signature).into_string();
    if raw["slot"].as_u64() != Some(slot) || slot > floor {
        return Ok(None);
    }
    let entries = block["transactions"]
        .as_array()
        .ok_or(RunError::Admission)?;
    let Some((ordinal, entry)) = entries
        .iter()
        .enumerate()
        .find(|(_, e)| e["transaction"]["signatures"][0].as_str() == Some(signature_text.as_str()))
    else {
        return Ok(None);
    };
    if entry["transaction"] != raw["transaction"]
        || entry["meta"] != raw["meta"]
        || entry["version"] != raw["version"]
        || block["blockTime"] != raw["blockTime"]
    {
        return Ok(None);
    }
    let mut admitted = entry.clone();
    let obj = admitted.as_object_mut().ok_or(RunError::Admission)?;
    obj.insert("slot".into(), json!(slot));
    obj.insert("blockTime".into(), block["blockTime"].clone());
    let context = ReceiptContext {
        genesis: *genesis,
        program: *program,
        signature: *signature,
        slot: slot,
        block_hash: Some(b58(block["blockhash"]
            .as_str()
            .ok_or(RunError::Admission)?)?),
        context_slot: Some(floor),
        commitment,
    };
    decode_receipt(&admitted, &context).map_err(|_| RunError::Admission)?;
    Ok(Some(ReceiptInput {
        context,
        raw: admitted,
        block_ordinal: u32::try_from(ordinal).map_err(|_| RunError::Admission)?,
    }))
}

pub fn abi_digest() -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"flashpoint-index-abi-v1");
    h.update(include_bytes!("../../../../programs/market/src/events.rs"));
    h.update(include_bytes!("../../../../programs/market/src/state.rs"));
    h.finalize().into()
}
fn b58<const N: usize>(s: &str) -> Result<[u8; N]> {
    let mut out = [0; N];
    let n = bs58::decode(s)
        .onto(&mut out)
        .map_err(|_| RunError::PublicManifest)?;
    if n != N || bs58::encode(out).into_string() != s {
        return Err(RunError::PublicManifest);
    }
    Ok(out)
}
fn hex(s: &str) -> Result<[u8; 32]> {
    if s.len() != 64
        || !s
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(RunError::PublicManifest);
    }
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| RunError::PublicManifest)?;
    }
    Ok(out)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestWire {
    version: u16,
    genesis: String,
    program: String,
    usdc_mint: String,
    abi_digest: String,
    origin_slot: ManifestSlotWire,
    #[serde(default)]
    origin_signature: ManifestSignatureWire,
    proof: ProofWire,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum ProofWire {
    ControlledLocalGenesis {
        elf_digest: String,
        genesis_config_digest: String,
        initial_census_digest: String,
    },
    ControlledLocalGenesisArtifact {
        elf_digest: String,
        genesis_config_digest: String,
        initial_census_digest: String,
        public_genesis: PublicGenesisWire,
    },
    ExternalArchiveGenesis {
        public_genesis: ExternalPublicGenesisWire,
        expected: DevnetExpectedWire,
        archive: ExternalArchiveWire,
    },
    ExternalUnknown,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum ManifestSlotWire {
    Legacy(u64),
    Canonical(String),
}
#[derive(Default)]
enum ManifestSignatureWire {
    #[default]
    Missing,
    Present(Option<String>),
}
impl<'de> Deserialize<'de> for ManifestSignatureWire {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Option::<String>::deserialize(d).map(Self::Present)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublicGenesisWire {
    schema: String,
    path: PathBuf,
    sha256: String,
    byte_length: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExternalPublicGenesisWire {
    schema: String,
    path: PathBuf,
    sha256: String,
    byte_length: String,
    native_codec: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BootstrapConfigWire {
    admin: String,
    creator: String,
    resolver: String,
    pauser: String,
    treasury: String,
}
impl BootstrapConfigWire {
    fn decode(self) -> Result<history::BootstrapConfig> {
        Ok(history::BootstrapConfig {
            admin: b58(&self.admin)?,
            creator: b58(&self.creator)?,
            resolver: b58(&self.resolver)?,
            pauser: b58(&self.pauser)?,
            treasury: b58(&self.treasury)?,
        })
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DevnetExpectedWire {
    config: String,
    program_data: String,
    referral_vault: String,
    upgrade_authority: String,
    elf_digest: String,
    elf_byte_length: String,
    roles: BootstrapConfigWire,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalDemoProfileWire {
    schema: String,
    mode: String,
    endpoint: String,
    genesis: String,
    program: String,
    config: String,
    program_data: String,
    mint: String,
    referral_vault: String,
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    upgrade_authority: Option<String>,
    elf_digest: String,
    elf_byte_length: String,
    abi_digest: String,
    genesis_artifact_digest: String,
    roles: BootstrapConfigWire,
}
struct PreparedLocalDemo {
    catalog: Catalog,
    manifests: Vec<Manifest>,
    profile: LocalRehearsalProfile,
    rpc: crate::rpc::RpcClient,
    planner: PlannerPolicy,
}
impl PreparedLocalDemo {
    fn read(
        url: &str,
        manifest: &OriginManifest,
        profile_path: &Path,
        catalog_path: &Path,
        planner: PlannerPolicy,
    ) -> Result<Self> {
        let name = profile_path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or(RunError::PublicManifest)?;
        if name.starts_with('.')
            || !name.ends_with(".demo-profile.json")
            || catalog_path.file_name().and_then(|v| v.to_str()) != Some("catalog.json")
        {
            return Err(RunError::PublicManifest);
        }
        let wire: LocalDemoProfileWire =
            serde_json::from_slice(&read_manifest_bytes(profile_path)?)
                .map_err(|_| RunError::PublicManifest)?;
        if wire.schema != "fp005-local-demo-profile-v1"
            || wire.mode != "local-rehearsal"
            || wire.endpoint != url
        {
            return Err(RunError::Admission);
        }
        let roles = wire.roles.decode()?;
        let accounts = DemoProfileBindings {
            genesis: b58(&wire.genesis)?,
            program: b58(&wire.program)?,
            config: b58(&wire.config)?,
            program_data: b58(&wire.program_data)?,
            mint: b58(&wire.mint)?,
            referral_vault: b58(&wire.referral_vault)?,
            upgrade_authority: wire.upgrade_authority.as_deref().map(b58).transpose()?,
            elf_digest: hex(&wire.elf_digest)?,
            elf_byte_length: manifest_decimal(&wire.elf_byte_length)?,
            abi_digest: hex(&wire.abi_digest)?,
            roles: ExpectedRoles {
                admin: roles.admin,
                creator: roles.creator,
                resolver: roles.resolver,
                pauser: roles.pauser,
                usdc_mint: b58(&wire.mint)?,
                rent_refund_to: roles.treasury,
            },
        };
        if accounts.genesis != manifest.genesis
            || accounts.program != manifest.program
            || accounts.mint != manifest.usdc_mint
            || accounts.abi_digest != manifest.abi_digest
        {
            return Err(RunError::Admission);
        }
        let origin =
            history::read_verified_local_genesis(manifest).map_err(|_| RunError::Origin)?;
        let profile = LocalRehearsalProfile::new(
            url,
            LocalRehearsalProfileBindings {
                accounts,
                genesis_artifact_digest: hex(&wire.genesis_artifact_digest)?,
            },
            &origin,
        )
        .map_err(|_| RunError::Admission)?;
        let catalog = Catalog::from_bytes(&read_manifest_bytes(catalog_path)?)
            .map_err(|_| RunError::PublicManifest)?;
        let parent = catalog_path.parent().ok_or(RunError::PublicManifest)?;
        let manifests = catalog
            .items
            .iter()
            .map(|item| {
                // Catalog admission owns this exact relative path, id and digest.
                Manifest::from_bytes(&read_manifest_bytes(&parent.join(&item.manifest))?, item)
                    .map_err(|_| RunError::PublicManifest)
            })
            .collect::<Result<Vec<_>>>()?;
        let rpc = Runner::local_rpc(url)?.into_client();
        crate::reconcile::read_demo_context(&rpc, &profile, 0, 0)
            .map_err(|_| RunError::Admission)?;
        Ok(Self {
            catalog,
            manifests,
            profile,
            rpc,
            planner,
        })
    }
    fn attach(self, api: LocalApi) -> Result<LocalApi> {
        api.with_demo_control(
            self.catalog,
            self.manifests,
            self.profile,
            Arc::new(RpcDemoObservationSource::new(self.rpc, 0)),
            self.planner,
        )
        .map_err(|_| RunError::Admission)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BootstrapLocatorWire {
    signature: String,
    slot: String,
    blockhash: String,
    transaction_ordinal: String,
    outer_index: String,
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    inner_ordinal: Option<String>,
}
impl BootstrapLocatorWire {
    fn decode(self) -> Result<history::BootstrapLocator> {
        let locator = history::BootstrapLocator {
            signature: b58(&self.signature)?,
            slot: manifest_decimal(&self.slot)?,
            blockhash: b58(&self.blockhash)?,
            transaction_ordinal: manifest_decimal(&self.transaction_ordinal)?
                .try_into()
                .map_err(|_| RunError::PublicManifest)?,
            outer_index: manifest_decimal(&self.outer_index)?
                .try_into()
                .map_err(|_| RunError::PublicManifest)?,
            inner_ordinal: self
                .inner_ordinal
                .as_deref()
                .map(|s| {
                    manifest_decimal(s)?
                        .try_into()
                        .map_err(|_| RunError::PublicManifest)
                })
                .transpose()?,
        };
        if locator.slot == 0 || locator.signature == [0; 64] || locator.blockhash == [0; 32] {
            return Err(RunError::PublicManifest);
        }
        Ok(locator)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BootstrapTransitionWire {
    locator: BootstrapLocatorWire,
    post_config: BootstrapConfigWire,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExternalBootstrapWire {
    buffer: String,
    mint_authority: String,
    initial_config: BootstrapConfigWire,
    final_config: BootstrapConfigWire,
    program_create: BootstrapLocatorWire,
    deploy: BootstrapLocatorWire,
    mint_create: BootstrapLocatorWire,
    mint_initialize: BootstrapLocatorWire,
    mint_issuance: Vec<BootstrapLocatorWire>,
    mint_revoke: BootstrapLocatorWire,
    config_initialize: BootstrapLocatorWire,
    config_transitions: Vec<BootstrapTransitionWire>,
}
impl ExternalBootstrapWire {
    fn decode(
        self,
        p: &crate::reconcile::DevnetProfileBindings,
    ) -> Result<history::ExternalBootstrapBindings> {
        Ok(history::ExternalBootstrapBindings {
            program: p.program,
            program_data: p.program_data,
            config: p.config,
            referral_vault: p.referral_vault,
            buffer: b58(&self.buffer)?,
            upgrade_authority: p.upgrade_authority,
            mint: p.mint,
            mint_authority: b58(&self.mint_authority)?,
            elf_byte_length: p.elf_byte_length,
            initial_config: self.initial_config.decode()?,
            final_config: self.final_config.decode()?,
            program_create: self.program_create.decode()?,
            deploy: self.deploy.decode()?,
            mint_create: self.mint_create.decode()?,
            mint_initialize: self.mint_initialize.decode()?,
            mint_issuance: self
                .mint_issuance
                .into_iter()
                .map(BootstrapLocatorWire::decode)
                .collect::<Result<_>>()?,
            mint_revoke: self.mint_revoke.decode()?,
            config_initialize: self.config_initialize.decode()?,
            config_transitions: self
                .config_transitions
                .into_iter()
                .map(|t| {
                    Ok(history::BootstrapConfigTransition {
                        locator: t.locator.decode()?,
                        post_config: t.post_config.decode()?,
                    })
                })
                .collect::<Result<_>>()?,
        })
    }
}
// Missing and present are distinct: explicit null is not a body or an
// absent legacy field. The enclosing closed struct also refuses duplicates.
enum EmbeddedContractBody<T> {
    Missing,
    Present(T),
}
impl<T> Default for EmbeddedContractBody<T> {
    fn default() -> Self {
        Self::Missing
    }
}
impl<'de, T: Deserialize<'de>> Deserialize<'de> for EmbeddedContractBody<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        T::deserialize(d).map(Self::Present)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExternalArchiveWire {
    #[serde(default)]
    source_contract_body: EmbeddedContractBody<history::SourceContractBodyV1>,
    #[serde(default)]
    runtime_semantics_body: EmbeddedContractBody<history::RuntimeSemanticsBodyV1>,
    source_contract_digest: String,
    runtime_semantics_digest: String,
    pinned_slot: String,
    pinned_blockhash: String,
    census_digest: String,
    bootstrap: ExternalBootstrapWire,
}
fn manifest_decimal(s: &str) -> Result<u64> {
    decimal(s).map_err(|_| RunError::PublicManifest)
}
#[cfg(unix)]
fn read_manifest_bytes(path: &Path) -> Result<Vec<u8>> {
    use std::{
        ffi::CString,
        fs::{File, Metadata, OpenOptions},
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::{
                ffi::OsStrExt,
                fs::{MetadataExt, OpenOptionsExt},
            },
        },
        path::Component,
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
    fn checked(path: &Path) -> Result<Metadata> {
        let mut current = PathBuf::new();
        let mut last = None;
        for part in path.components() {
            if matches!(part, Component::ParentDir) {
                return Err(RunError::PublicManifest);
            }
            current.push(part);
            let m = fs::symlink_metadata(&current).map_err(|_| RunError::PublicManifest)?;
            if m.file_type().is_symlink() {
                return Err(RunError::PublicManifest);
            }
            last = Some(m);
        }
        let m = last.ok_or(RunError::PublicManifest)?;
        if !m.is_file() || m.nlink() != 1 || m.len() > 65536 {
            return Err(RunError::PublicManifest);
        }
        Ok(m)
    }
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .map_err(|_| RunError::PublicManifest)?
            .join(path)
    };
    let before = checked(&path)?;
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open("/")
        .map_err(|_| RunError::PublicManifest)?;
    let mut parts = path
        .components()
        .filter(|p| matches!(p, Component::Normal(_)))
        .peekable();
    while let Some(Component::Normal(name)) = parts.next() {
        let name = CString::new(name.as_bytes()).map_err(|_| RunError::PublicManifest)?;
        let flags = libc::O_RDONLY
            | libc::O_NOFOLLOW
            | libc::O_CLOEXEC
            | libc::O_NONBLOCK
            | if parts.peek().is_some() {
                libc::O_DIRECTORY
            } else {
                0
            };
        // SAFETY: the NUL-terminated name is one component and the owned parent
        // descriptor remains live; O_NOFOLLOW anchors every directory and file.
        let fd = unsafe { libc::openat(file.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 {
            return Err(RunError::PublicManifest);
        }
        // SAFETY: openat returned a fresh descriptor, owned exclusively here.
        file = unsafe { File::from_raw_fd(fd) };
    }
    let opened = file.metadata().map_err(|_| RunError::PublicManifest)?;
    if !opened.is_file() || identity(&opened) != identity(&before) {
        return Err(RunError::PublicManifest);
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(65537)
        .read_to_end(&mut bytes)
        .map_err(|_| RunError::PublicManifest)?;
    let after = file.metadata().map_err(|_| RunError::PublicManifest)?;
    if bytes.len() as u64 != before.len()
        || identity(&after) != identity(&before)
        || identity(&checked(&path)?) != identity(&before)
    {
        return Err(RunError::PublicManifest);
    }
    Ok(bytes)
}
#[cfg(not(unix))]
fn read_manifest_bytes(_: &Path) -> Result<Vec<u8>> {
    Err(RunError::PublicManifest)
}
pub fn read_manifest(path: &Path) -> Result<OriginManifest> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(RunError::PublicManifest)?;
    if !name.ends_with(".origin.json") || name.starts_with('.') {
        return Err(RunError::PublicManifest);
    }
    let bytes = read_manifest_bytes(path)?;
    let w: ManifestWire = serde_json::from_slice(&bytes).map_err(|_| RunError::PublicManifest)?;
    let external = matches!(&w.proof, ProofWire::ExternalArchiveGenesis { .. });
    let origin_slot = match (w.version, &w.origin_slot, external) {
        (1, ManifestSlotWire::Legacy(slot), false) => *slot,
        (2 | 3, ManifestSlotWire::Canonical(slot), true) if manifest_decimal(slot)? == 0 => 0,
        _ => return Err(RunError::Binding),
    };
    let origin_signature = match &w.origin_signature {
        ManifestSignatureWire::Present(None) => None,
        ManifestSignatureWire::Missing if !external => None,
        ManifestSignatureWire::Present(Some(signature)) if !external => Some(b58(signature)?),
        _ => return Err(RunError::PublicManifest),
    };
    let genesis = b58(&w.genesis)?;
    let program = b58(&w.program)?;
    let usdc_mint = b58(&w.usdc_mint)?;
    let abi = hex(&w.abi_digest)?;
    let manifest = OriginManifest {
        version: w.version,
        genesis,
        program,
        usdc_mint,
        abi_digest: abi,
        origin_slot,
        origin_signature,
        proof: match w.proof {
            ProofWire::ExternalUnknown => OriginProof::ExternalUnknown,
            ProofWire::ControlledLocalGenesis {
                elf_digest,
                genesis_config_digest,
                initial_census_digest,
            } => OriginProof::ControlledLocalGenesis {
                elf_digest: hex(&elf_digest)?,
                genesis_config_digest: hex(&genesis_config_digest)?,
                initial_census_digest: hex(&initial_census_digest)?,
            },
            ProofWire::ControlledLocalGenesisArtifact {
                elf_digest,
                genesis_config_digest,
                initial_census_digest,
                public_genesis,
            } => {
                if public_genesis.schema != "flashpoint.public-genesis/v1"
                    || public_genesis.byte_length.is_empty()
                    || public_genesis.byte_length.starts_with('0')
                    || !public_genesis
                        .byte_length
                        .bytes()
                        .all(|b| b.is_ascii_digit())
                {
                    return Err(RunError::PublicManifest);
                }
                let artifact = history::PublicGenesisArtifact {
                    path: public_genesis.path,
                    raw_sha256: hex(&public_genesis.sha256)?,
                    byte_length: public_genesis
                        .byte_length
                        .parse()
                        .map_err(|_| RunError::PublicManifest)?,
                };
                artifact
                    .validate_declaration()
                    .map_err(|_| RunError::PublicManifest)?;
                OriginProof::ControlledLocalGenesisArtifact {
                    elf_digest: hex(&elf_digest)?,
                    genesis_config_digest: hex(&genesis_config_digest)?,
                    initial_census_digest: hex(&initial_census_digest)?,
                    public_genesis: artifact,
                }
            }
            ProofWire::ExternalArchiveGenesis {
                public_genesis,
                expected,
                archive,
            } => {
                if public_genesis.schema != "flashpoint.public-genesis/v1"
                    || public_genesis.native_codec != "solana-genesis-config/3.0.0+bincode/1.3.3"
                {
                    return Err(RunError::PublicManifest);
                }
                let artifact = history::PublicGenesisArtifact {
                    path: public_genesis.path,
                    raw_sha256: hex(&public_genesis.sha256)?,
                    byte_length: manifest_decimal(&public_genesis.byte_length)?,
                };
                artifact
                    .validate_declaration()
                    .map_err(|_| RunError::PublicManifest)?;
                let roles = expected.roles.decode()?;
                let profile = crate::reconcile::DevnetProfileBindings {
                    genesis,
                    program,
                    config: b58(&expected.config)?,
                    program_data: b58(&expected.program_data)?,
                    mint: usdc_mint,
                    referral_vault: b58(&expected.referral_vault)?,
                    upgrade_authority: b58(&expected.upgrade_authority)?,
                    elf_digest: hex(&expected.elf_digest)?,
                    elf_byte_length: manifest_decimal(&expected.elf_byte_length)?,
                    abi_digest: abi,
                    roles: crate::reconcile::ExpectedRoles {
                        admin: roles.admin,
                        creator: roles.creator,
                        resolver: roles.resolver,
                        pauser: roles.pauser,
                        usdc_mint,
                        rent_refund_to: roles.treasury,
                    },
                };
                // This validates expected pins only; it does not admit a bank.
                crate::reconcile::DevnetProfile::new(profile.clone())
                    .map_err(|_| RunError::Binding)?;
                let bootstrap = archive.bootstrap.decode(&profile)?;
                if bootstrap.final_config != roles {
                    return Err(RunError::Binding);
                }
                history::ExternalBootstrapFold::new(bootstrap.clone())
                    .map_err(|_| RunError::Binding)?;
                let declaration = history::ExternalArchiveDeclaration {
                    genesis,
                    program,
                    native_artifact_digest: artifact.raw_sha256,
                    abi_digest: abi,
                    source_contract_digest: hex(&archive.source_contract_digest)?,
                    runtime_semantics_digest: hex(&archive.runtime_semantics_digest)?,
                    pinned_slot: manifest_decimal(&archive.pinned_slot)?,
                    pinned_blockhash: b58(&archive.pinned_blockhash)?,
                    census_digest: hex(&archive.census_digest)?,
                    bootstrap,
                };
                match (
                    w.version,
                    archive.source_contract_body,
                    archive.runtime_semantics_body,
                ) {
                    (2, EmbeddedContractBody::Missing, EmbeddedContractBody::Missing) => {}
                    (
                        3,
                        EmbeddedContractBody::Present(source_contract_body),
                        EmbeddedContractBody::Present(runtime_semantics_body),
                    ) => {
                        source_contract_body
                            .validate_for(&declaration)
                            .map_err(|_| RunError::Binding)?;
                        runtime_semantics_body
                            .validate_for(&declaration, profile.elf_digest)
                            .map_err(|_| RunError::Binding)?;
                    }
                    _ => return Err(RunError::PublicManifest),
                }
                if declaration.pinned_slot == 0
                    || [
                        declaration.native_artifact_digest,
                        declaration.source_contract_digest,
                        declaration.runtime_semantics_digest,
                        declaration.pinned_blockhash,
                        declaration.census_digest,
                    ]
                    .contains(&[0; 32])
                {
                    return Err(RunError::Binding);
                }
                let b = &declaration.bootstrap;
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
                .any(|l| l.slot > declaration.pinned_slot)
                {
                    return Err(RunError::Binding);
                }
                OriginProof::ExternalArchiveGenesis {
                    public_genesis: artifact,
                    native_codec: public_genesis.native_codec,
                    declaration,
                    profile,
                }
            }
        },
    };
    if manifest.program != market_client::ID.to_bytes() || manifest.abi_digest != abi_digest() {
        return Err(RunError::Binding);
    }
    Ok(manifest)
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scan {
    before: Option<String>,
    head: Option<Anchor>,
    new_head: Option<Anchor>,
    anchor_seen: bool,
    origin_scanned: bool,
    at_head: bool,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Anchor {
    signature: String,
    slot: String,
}
impl Anchor {
    fn row(&self) -> Result<AddressSignature> {
        Ok(AddressSignature {
            signature: b58(&self.signature)?,
            slot: decimal(&self.slot)?,
            err: None,
            block_time: None,
            confirmation_status: Some(Commitment::Finalized),
        })
    }
}
fn decimal(s: &str) -> Result<u64> {
    let n = s.parse::<u64>().map_err(|_| RunError::Storage)?;
    if n.to_string() != s {
        return Err(RunError::Storage);
    }
    Ok(n)
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    finalized: Scan,
    confirmed: Scan,
    witness: Option<WitnessWire>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WitnessWire {
    genesis: [u8; 32],
    program: [u8; 32],
    abi_digest: [u8; 32],
    elf_digest: [u8; 32],
    genesis_config_digest: [u8; 32],
    initial_census_digest: [u8; 32],
}
impl WitnessWire {
    fn witness(&self) -> OriginWitness {
        OriginWitness {
            genesis: self.genesis,
            program: self.program,
            abi_digest: self.abi_digest,
            elf_digest: self.elf_digest,
            slot: 0,
            signature: None,
            genesis_config_digest: self.genesis_config_digest,
            initial_census_digest: self.initial_census_digest,
        }
    }
    fn from_witness(w: OriginWitness) -> Result<Self> {
        if w.slot != 0 || w.signature.is_some() {
            return Err(RunError::Origin);
        }
        Ok(Self {
            genesis: w.genesis,
            program: w.program,
            abi_digest: w.abi_digest,
            elf_digest: w.elf_digest,
            genesis_config_digest: w.genesis_config_digest,
            initial_census_digest: w.initial_census_digest,
        })
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct JobWire {
    signature: String,
    slot: String,
    finalized: bool,
}
impl JobWire {
    fn job(&self) -> Result<IndexJob> {
        let sig = b58::<64>(&self.signature)?;
        let mut id = sig.to_vec();
        id.push(u8::from(self.finalized));
        Ok(IndexJob {
            id: digest_bytes(&id),
            finalized: self.finalized,
            slot: decimal(&self.slot)?,
            resolved: false,
            payload: serde_json::to_vec(self).map_err(|_| RunError::Storage)?,
        })
    }
}
/// Decode with the existing JobWire owner; no caller DTO can define job identity.
pub(super) fn validate_retained_index_job(job: &IndexJob) -> Result<[u8; 64]> {
    let wire: JobWire = serde_json::from_slice(&job.payload).map_err(|_| RunError::Storage)?;
    let canonical = wire.job()?;
    if canonical.id != job.id
        || canonical.slot != job.slot
        || canonical.finalized != job.finalized
        || canonical.payload != job.payload
    {
        return Err(RunError::Storage);
    }
    b58::<64>(&wire.signature)
}

fn persisted_census(c: &CensusSnapshot) -> Value {
    json!({"context_slot":c.context_slot.to_string(),"usdc_mint":c.usdc_mint,"accounts":c.accounts.iter().map(|r|json!({"pubkey":r.pubkey,"owner":r.account.owner,"data":r.account.data,"executable":r.account.executable,"lamports":r.account.lamports.to_string(),"rent_epoch":r.account.rent_epoch.to_string(),"space":r.account.space.map(|s|s.to_string())})).collect::<Vec<_>>()})
}
pub fn decode_census(bytes: &[u8]) -> Result<CensusSnapshot> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Saved {
        context_slot: String,
        usdc_mint: [u8; 32],
        accounts: Vec<Row>,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Row {
        pubkey: [u8; 32],
        owner: [u8; 32],
        data: Vec<u8>,
        executable: bool,
        lamports: String,
        rent_epoch: String,
        space: Option<String>,
    }
    let s: Saved = serde_json::from_slice(bytes).map_err(|_| RunError::Storage)?;
    let accounts = s
        .accounts
        .into_iter()
        .map(|r| {
            Ok(ProgramAccount {
                pubkey: r.pubkey,
                account: RpcAccount {
                    owner: r.owner,
                    data: r.data,
                    executable: r.executable,
                    lamports: decimal(&r.lamports)?,
                    rent_epoch: decimal(&r.rent_epoch)?,
                    space: r.space.as_deref().map(decimal).transpose()?,
                },
            })
        })
        .collect::<Result<Vec<_>>>()?;
    validate_census(
        &ProgramAccountSnapshot {
            context_slot: decimal(&s.context_slot)?,
            accounts,
        },
        &s.usdc_mint,
        0,
        10000,
    )
    .map_err(|_| RunError::Storage)
}

/// Private observations and live handles, never the financial Cursor witness.
/// Restart reconstructs this state from native genesis, without assigning saved
/// counters to a proof. An error after bridge work halts until a fresh restart.
struct ExternalPreparation {
    bridge: Option<history::ExternalArchiveBridge>,
    history: Option<history::VerifiedExternalOriginHistory>,
    handles: Vec<history::CanonicalArchiveTransaction>,
    exact_t: Option<RetainedExternalExactT>,
    frontier: ExternalOriginFrontier,
    restore: Option<ExternalOriginFrontier>,
    started: bool,
    halted: bool,
    disposition: &'static str,
}
/// Private transport originals captured at the declared bank before archive work.
/// These four native handles are neither serializable nor a financial/source
/// issuer. A restart must acquire them again at exactly T or stay incomplete.
struct RetainedExternalExactT {
    profile: crate::reconcile::DevnetProfile,
    admitted: crate::reconcile::AdmittedDevnet,
    profile_original: crate::rpc::NativeOriginalAccountExchange,
    before: crate::rpc::NativeOriginalProgramAccountSnapshot,
    joint: crate::rpc::NativeOriginalAccountExchange,
    after: crate::rpc::NativeOriginalProgramAccountSnapshot,
}
impl RetainedExternalExactT {
    fn capture(
        rpc: &RpcClient,
        manifest: &OriginManifest,
        profile: crate::reconcile::DevnetProfile,
    ) -> Result<Self> {
        let OriginProof::ExternalArchiveGenesis { declaration, .. } = &manifest.proof else {
            return Err(RunError::Origin);
        };
        let pinned = declaration.pinned_slot;
        let profile_original = rpc
            .native_multiple_accounts(&profile.account_keys(), pinned)
            .map_err(|_| RunError::Rpc)?;
        let observed_genesis = rpc.genesis_hash().map_err(|_| RunError::Rpc)?;
        if observed_genesis != manifest.genesis {
            return Err(RunError::Binding);
        }
        let admitted = crate::reconcile::prove_devnet_admission(
            &profile,
            observed_genesis,
            abi_digest(),
            declaration.bootstrap.deploy.slot,
            pinned,
            profile_original.snapshot(),
        )
        .map_err(|_| RunError::Admission)?;
        if admitted.context_slot() != pinned {
            return Err(RunError::Admission);
        }
        let before = rpc
            .native_program_accounts(&manifest.program, pinned)
            .map_err(|_| RunError::Rpc)?;
        let census = validate_census(before.snapshot(), &manifest.usdc_mint, pinned, 10000)
            .map_err(|_| RunError::Admission)?;
        let (keys, vault_keys) = coherent_source_keys(&census, Some(pinned))?;
        let joint = rpc
            .native_multiple_accounts(&keys, pinned)
            .map_err(|_| RunError::Rpc)?;
        coherent_joint_source(
            &census,
            joint.snapshot(),
            &keys,
            &vault_keys,
            &manifest.usdc_mint,
            Some(pinned),
        )?;
        let after = rpc
            .native_program_accounts(&manifest.program, pinned)
            .map_err(|_| RunError::Rpc)?;
        // Every account exchange is bracketed by the same existing genesis owner.
        if rpc.genesis_hash().map_err(|_| RunError::Rpc)? != manifest.genesis {
            return Err(RunError::Binding);
        }
        let retained = Self {
            profile,
            admitted,
            profile_original,
            before,
            joint,
            after,
        };
        retained.validate(rpc, manifest, &retained.profile)?;
        Ok(retained)
    }
    /// Reconcile immutable held originals, never request a historical bank by
    /// minContextSlot. The fresh current profile is checked separately per tick.
    fn validate(
        &self,
        rpc: &RpcClient,
        manifest: &OriginManifest,
        current_profile: &crate::reconcile::DevnetProfile,
    ) -> Result<(CensusSnapshot, Vec<u8>)> {
        let OriginProof::ExternalArchiveGenesis { declaration, .. } = &manifest.proof else {
            return Err(RunError::Origin);
        };
        let pinned = declaration.pinned_slot;
        let endpoint = rpc.endpoint();
        let transport = rpc.transport();
        let before = &self.before;
        let joint = &self.joint;
        if self.profile.digest() != current_profile.digest()
            || self.profile.bindings().genesis != manifest.genesis
            || self.admitted.profile_digest() != self.profile.digest()
            || self.admitted.context_slot() != pinned
            || self.admitted.deploy_slot() != declaration.bootstrap.deploy.slot
            || self.profile_original.endpoint() != endpoint
            || self.profile_original.transport() != transport
            || self.profile_original.account_keys() != self.profile.account_keys().as_slice()
            || self.profile_original.min_context_slot() != pinned
            || self.profile_original.snapshot().context_slot != pinned
            || before.endpoint() != endpoint
            || before.transport() != transport
            || before.program() != &manifest.program
            || before.min_context_slot() != pinned
            || self.after.endpoint() != endpoint
            || self.after.transport() != transport
            || self.after.program() != &manifest.program
            || self.after.min_context_slot() != pinned
            || joint.endpoint() != endpoint
            || joint.transport() != transport
            || joint.min_context_slot() != pinned
        {
            return Err(RunError::Admission);
        }
        let census_before = validate_census(before.snapshot(), &manifest.usdc_mint, pinned, 10000)
            .map_err(|_| RunError::Admission)?;
        let (keys, vault_keys) = coherent_source_keys(&census_before, Some(pinned))?;
        if joint.account_keys() != keys.as_slice() {
            return Err(RunError::Admission);
        }
        let (census, vault_snapshot) = coherent_joint_source(
            &census_before,
            joint.snapshot(),
            &keys,
            &vault_keys,
            &manifest.usdc_mint,
            Some(pinned),
        )?;
        validate_trailing_census(
            &census_before,
            self.after.snapshot(),
            &manifest.usdc_mint,
            joint.snapshot().context_slot,
            Some(pinned),
        )?;
        let vaults = super::reconcile::encode_vault_snapshot(&vault_keys, &vault_snapshot)
            .map_err(|_| RunError::Admission)?;
        let bytes =
            serde_json::to_vec(&persisted_census(&census)).map_err(|_| RunError::Storage)?;
        if digest_bytes(&bytes) != declaration.census_digest {
            return Err(RunError::Admission);
        }
        Ok((census, vaults))
    }
}
/// Explicit selectors for one prospective unsigned run. These are declarations,
/// never a restored Original/FIRST or a financial/source admission token.
struct UnsignedSelection {
    run_id: u64,
    match_id: String,
}
impl UnsignedSelection {
    fn new(run_id: &str, match_id: String) -> Result<Self> {
        let run_id = decimal(run_id).map_err(|_| RunError::Arguments)?;
        if run_id == 0 {
            return Err(RunError::Arguments);
        }
        let approved = crate::public_replay::ApprovedPublicArtifacts::repository()
            .map_err(|_| RunError::Arguments)?;
        let (selected, _) = approved
            .manifest(&match_id)
            .map_err(|_| RunError::Arguments)?
            .control_binding()
            .map_err(|_| RunError::Arguments)?;
        if selected != match_id {
            return Err(RunError::Arguments);
        }
        Ok(Self { run_id, match_id })
    }
}
fn read_unsigned_artifacts(
    catalog_path: &Path,
    selection: &UnsignedSelection,
) -> Result<(
    crate::public_replay::ApprovedPublicArtifacts,
    Catalog,
    Vec<Manifest>,
)> {
    if catalog_path.file_name().and_then(|name| name.to_str()) != Some("catalog.json") {
        return Err(RunError::PublicManifest);
    }
    let catalog_bytes = read_manifest_bytes(catalog_path)?;
    let catalog = Catalog::from_bytes(&catalog_bytes).map_err(|_| RunError::PublicManifest)?;
    let item = catalog
        .item(&selection.match_id)
        .map_err(|_| RunError::PublicManifest)?;
    let manifest_path = catalog_path
        .parent()
        .ok_or(RunError::PublicManifest)?
        .join(&item.manifest);
    let manifest_bytes = read_manifest_bytes(&manifest_path)?;
    let approved = crate::public_replay::ApprovedPublicArtifacts::from_exact_bytes(
        &catalog_bytes,
        &manifest_bytes,
    )
    .map_err(|_| RunError::PublicManifest)?;
    let manifest = approved
        .manifest(&selection.match_id)
        .map_err(|_| RunError::PublicManifest)?;
    let (id, digest) = manifest
        .control_binding()
        .map_err(|_| RunError::PublicManifest)?;
    if catalog.items.len() != 1 || id != selection.match_id || hex(&item.sha256)? != digest {
        return Err(RunError::PublicManifest);
    }
    let manifests = vec![manifest.clone()];
    Ok((approved, catalog, manifests))
}
/// Share the exact existing external account/genesis admission before a writer
/// is opened. This proves structure only, never archive completeness or FULL.
fn external_profile_from_rpc(
    rpc: &RpcClient,
    manifest: &OriginManifest,
) -> Result<(
    crate::reconcile::DevnetProfile,
    crate::reconcile::AdmittedDevnet,
    AccountSnapshot,
)> {
    let OriginProof::ExternalArchiveGenesis {
        declaration,
        profile,
        ..
    } = &manifest.proof
    else {
        return Err(RunError::Origin);
    };
    let profile =
        crate::reconcile::DevnetProfile::new(profile.clone()).map_err(|_| RunError::Binding)?;
    let snapshot = rpc
        .multiple_accounts(&profile.account_keys(), declaration.pinned_slot)
        .map_err(|_| RunError::Rpc)?;
    let observed_genesis = rpc.genesis_hash().map_err(|_| RunError::Rpc)?;
    if observed_genesis != manifest.genesis {
        return Err(RunError::Binding);
    }
    let admitted = crate::reconcile::prove_devnet_admission(
        &profile,
        observed_genesis,
        abi_digest(),
        declaration.bootstrap.deploy.slot,
        declaration.pinned_slot,
        &snapshot,
    )
    .map_err(|_| RunError::Admission)?;
    Ok((profile, admitted, snapshot))
}

/// Public pins captured from the same approved selection before ownership moves
/// into the retained runtime. These declarations never issue READY or FULL.
struct DevnetPublicSelection {
    run_id: u64,
    match_id: String,
    source_digest: [u8; 32],
    profile_digest: [u8; 32],
}
fn public_config_path(value: &str) -> Result<PathBuf> {
    use std::path::Component;
    let path = PathBuf::from(value);
    let normalized: PathBuf = path.components().collect();
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(RunError::Arguments)?;
    if value.len() > 4096
        || value.contains('\0')
        || !path.is_absolute()
        || normalized.as_os_str() != path.as_os_str()
        || path
            .components()
            .any(|part| !matches!(part, Component::RootDir | Component::Normal(_)))
        || name.len() > 128
        || !name.ends_with(".json")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(RunError::Arguments);
    }
    Ok(path)
}
/// Closed SDK field shapes only. Typed profile pins and exact curator bytes are
/// declarations; the retained runtime is independently validated by the caller.
fn devnet_public_config_bytes(
    profile: &crate::reconcile::DevnetProfile,
    run_id: u64,
    selection: &DevnetPublicSelection,
    address: std::net::SocketAddr,
    public_api_origin: Option<&str>,
) -> Result<Vec<u8>> {
    let approved = crate::public_replay::ApprovedPublicArtifacts::repository()
        .map_err(|_| RunError::PublicManifest)?;
    let (match_id, source_digest) = approved
        .manifest(&selection.match_id)
        .map_err(|_| RunError::PublicManifest)?
        .control_binding()
        .map_err(|_| RunError::PublicManifest)?;
    if run_id == 0
        || run_id != selection.run_id
        || match_id != selection.match_id
        || source_digest != selection.source_digest
        || profile.digest() != selection.profile_digest
        || profile.endpoint() != crate::rpc::DEVNET_RPC_URL
        || address.port() == 0
    {
        return Err(RunError::Binding);
    }
    let b = profile.bindings();
    let api_endpoint = match public_api_origin {
        Some(origin) => {
            if origin.len() > 256
                || !(LocalApi::validate_bind(&address.to_string()).is_ok()
                    || address.ip() == std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED))
            {
                return Err(RunError::Binding);
            }
            let domain = origin.strip_prefix("https://").ok_or(RunError::Binding)?;
            wallet_auth::Policy::public_behind_edge(
                origin,
                domain,
                wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
                b.genesis,
                b.program,
            )
            .map_err(|_| RunError::Binding)?
            .origin()
            .to_owned()
        }
        None => {
            if address.ip() != std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST) {
                return Err(RunError::Binding);
            }
            format!("http://{address}")
        }
    };
    let key = |bytes: &[u8]| bs58::encode(bytes).into_string();
    let digest = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let raw=serde_json::to_vec(&json!({"schema_version":2,"mode":"devnet",
        "profile":{"schemaVersion":1,"rpcUrl":profile.endpoint(),"expectedGenesisHash":key(&b.genesis),
            "programAddress":key(&b.program),"configAddress":key(&b.config),"mintAddress":key(&b.mint),
            "elfSha256":digest(&b.elf_digest),"elfByteLength":b.elf_byte_length,"abiSha256":digest(&b.abi_digest),
            "roles":{"admin":key(&b.roles.admin),"creatorAuthority":key(&b.roles.creator),
                "resolverAuthority":key(&b.roles.resolver),"pauserAuthority":key(&b.roles.pauser)},
            "treasuryDestination":key(&b.roles.rent_refund_to),"referralVault":key(&b.referral_vault),
            "upgradeAuthority":key(&b.upgrade_authority)},
        "api_endpoint":api_endpoint,"native_profile_digest":digest(&profile.digest()),
        "run_selection":{"run_id":run_id.to_string(),"match_id":match_id,"source_digest":digest(&source_digest)}}))
        .map_err(|_|RunError::PublicManifest)?;
    if raw.is_empty() || raw.len() > 65536 {
        return Err(RunError::PublicManifest);
    }
    Ok(raw)
}

/// Extension of this module's no-follow public artifact owner. The exact file
/// name is create-new; the anchored descriptor owns cleanup until normal exit.
#[cfg(unix)]
struct PublicConfigOutput {
    parent: fs::File,
    file: fs::File,
    name: std::ffi::CString,
    identity: (u64, u64),
    retained: bool,
}
#[cfg(unix)]
impl PublicConfigOutput {
    fn create(path: &Path, raw: &[u8]) -> Result<Self> {
        Self::create_with(path, raw, |file, raw| file.write_all(raw))
    }
    fn create_with(
        path: &Path,
        raw: &[u8],
        write: impl FnOnce(&mut fs::File, &[u8]) -> std::io::Result<()>,
    ) -> Result<Self> {
        use std::{
            ffi::CString,
            os::{
                fd::{AsRawFd, FromRawFd},
                unix::{
                    ffi::OsStrExt,
                    fs::{MetadataExt, OpenOptionsExt},
                },
            },
            path::Component,
        };
        if raw.is_empty() || raw.len() > 65536 {
            return Err(RunError::PublicManifest);
        }
        let selected = public_config_path(path.to_str().ok_or(RunError::PublicManifest)?)
            .map_err(|_| RunError::PublicManifest)?;
        let parent_path = selected.parent().ok_or(RunError::PublicManifest)?;
        let mut parent = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open("/")
            .map_err(|_| RunError::PublicManifest)?;
        for part in parent_path.components() {
            let Component::Normal(part) = part else {
                continue;
            };
            let name = CString::new(part.as_bytes()).map_err(|_| RunError::PublicManifest)?;
            // SAFETY: one NUL-terminated component, live owned directory fd.
            let fd = unsafe {
                libc::openat(
                    parent.as_raw_fd(),
                    name.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if fd < 0 {
                return Err(RunError::PublicManifest);
            }
            // SAFETY: openat returned an exclusively owned fresh fd.
            parent = unsafe { fs::File::from_raw_fd(fd) };
        }
        let opened_parent = parent.metadata().map_err(|_| RunError::PublicManifest)?;
        let unchanged_parent = || {
            let named = fs::symlink_metadata(parent_path).map_err(|_| RunError::PublicManifest)?;
            if !named.is_dir()
                || named.file_type().is_symlink()
                || !opened_parent.is_dir()
                || named.dev() != opened_parent.dev()
                || named.ino() != opened_parent.ino()
                || named.uid() != unsafe { libc::geteuid() }
                || named.mode() & 0o022 != 0
                || fs::canonicalize(parent_path).ok().as_deref() != Some(parent_path)
            {
                return Err(RunError::PublicManifest);
            }
            Ok(())
        };
        unchanged_parent()?;
        let name = CString::new(
            selected
                .file_name()
                .ok_or(RunError::PublicManifest)?
                .as_bytes(),
        )
        .map_err(|_| RunError::PublicManifest)?;
        // SAFETY: the selected single-component name and anchored directory fd
        // are live. O_EXCL refuses every existing regular file or symlink.
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                name.as_ptr(),
                libc::O_WRONLY
                    | libc::O_CREAT
                    | libc::O_EXCL
                    | libc::O_NOFOLLOW
                    | libc::O_CLOEXEC
                    | libc::O_NONBLOCK,
                0o644,
            )
        };
        if fd < 0 {
            return Err(RunError::PublicManifest);
        }
        // SAFETY: successful create-new openat returns a fresh owned fd.
        let file = unsafe { fs::File::from_raw_fd(fd) };
        let created = file.metadata().map_err(|_| RunError::PublicManifest)?;
        let identity = (created.dev(), created.ino());
        let mut output = Self {
            parent,
            file,
            name,
            identity,
            retained: false,
        };
        if !created.is_file()
            || created.nlink() != 1
            || created.len() != 0
            || created.uid() != unsafe { libc::geteuid() }
        {
            return Err(RunError::PublicManifest);
        }
        write(&mut output.file, raw).map_err(|_| RunError::PublicManifest)?;
        output
            .file
            .sync_all()
            .map_err(|_| RunError::PublicManifest)?;
        let written = output
            .file
            .metadata()
            .map_err(|_| RunError::PublicManifest)?;
        let named = fs::symlink_metadata(&selected).map_err(|_| RunError::PublicManifest)?;
        if !named.is_file()
            || named.file_type().is_symlink()
            || named.nlink() != 1
            || (written.dev(), written.ino()) != identity
            || (named.dev(), named.ino()) != identity
            || written.len() != raw.len() as u64
            || named.len() != written.len()
        {
            return Err(RunError::PublicManifest);
        }
        unchanged_parent()?;
        Ok(output)
    }
    fn retain(mut self) {
        self.retained = true;
    }
}
#[cfg(unix)]
impl Drop for PublicConfigOutput {
    fn drop(&mut self) {
        use std::os::{
            fd::{AsRawFd, FromRawFd},
            unix::fs::MetadataExt,
        };
        if self.retained {
            return;
        }
        // Check the created inode before cleanup through the held parent. An
        // observed replacement or symlink is left alone; no path scan is used.
        let fd = unsafe {
            libc::openat(
                self.parent.as_raw_fd(),
                self.name.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
            )
        };
        if fd < 0 {
            return;
        }
        let named = unsafe { fs::File::from_raw_fd(fd) };
        if named
            .metadata()
            .is_ok_and(|m| m.is_file() && (m.dev(), m.ino()) == self.identity)
        {
            let _ = unsafe { libc::unlinkat(self.parent.as_raw_fd(), self.name.as_ptr(), 0) };
        }
    }
}
#[cfg(not(unix))]
struct PublicConfigOutput;
#[cfg(not(unix))]
impl PublicConfigOutput {
    fn create(_: &Path, _: &[u8]) -> Result<Self> {
        Err(RunError::PublicManifest)
    }
    fn retain(self) {}
}

struct PreparedDevnetUnsigned {
    bridge: history::ExternalArchiveBridge,
    rpc: DevnetRpc,
    profile: crate::reconcile::DevnetProfile,
    admitted: crate::reconcile::AdmittedDevnet,
    approved: crate::public_replay::ApprovedPublicArtifacts,
    catalog: Catalog,
    manifests: Vec<Manifest>,
    selector: UnsignedSelection,
    planner: PlannerPolicy,
}
impl PreparedDevnetUnsigned {
    fn read(
        url: &str,
        manifest: &OriginManifest,
        catalog_path: &Path,
        selector: UnsignedSelection,
        planner: PlannerPolicy,
    ) -> Result<Self> {
        // Native public artifact and exact curator closure precede transport,
        // current-bank admission, the existing Store and the listener.
        let bridge = external_bridge(manifest)?;
        let (approved, catalog, manifests) = read_unsigned_artifacts(catalog_path, &selector)?;
        let rpc =
            DevnetRpc::new(url, Runner::external_limits()).map_err(|_| RunError::Arguments)?;
        let (profile, admitted, _) = external_profile_from_rpc(&rpc, manifest)?;
        Ok(Self {
            bridge,
            rpc,
            profile,
            admitted,
            approved,
            catalog,
            manifests,
            selector,
            planner,
        })
    }
    fn open(
        self,
        db: &Path,
        manifest: OriginManifest,
        address: &str,
        web_origin: &str,
        public_api_origin: Option<&str>,
        public_output: Option<&Path>,
    ) -> Result<(
        Runner,
        LocalApi,
        crate::store::DevnetUnsignedHttpRuntime,
        Option<PublicConfigOutput>,
    )> {
        let Self {
            bridge,
            rpc,
            profile,
            admitted,
            approved,
            catalog,
            manifests,
            selector,
            planner,
        } = self;
        // Transport cloning preserves the concrete fixed endpoint; only this
        // Runner opens the writer and the same Store retains unsigned history.
        let mut runner =
            Runner::open_external_core(rpc.clone().into_client(), db, manifest, bridge)?;
        runner
            .store
            .bind_chain(profile.bindings().genesis, profile.bindings().program)
            .map_err(|_| RunError::Binding)?;
        runner
            .store
            .migrate_social()
            .map_err(|_| RunError::Storage)?;
        let (match_id, source_digest) = approved
            .manifest(&selector.match_id)
            .map_err(|_| RunError::PublicManifest)?
            .control_binding()
            .map_err(|_| RunError::PublicManifest)?;
        if match_id != selector.match_id {
            return Err(RunError::Binding);
        }
        let public_selection = DevnetPublicSelection {
            run_id: selector.run_id,
            match_id: match_id.to_owned(),
            source_digest,
            profile_digest: profile.digest(),
        };
        let deploy_slot = admitted.deploy_slot();
        let runtime = runner
            .store
            .retain_devnet_unsigned_http(
                rpc,
                profile.clone(),
                admitted,
                approved,
                &runner.binding,
                planner,
                selector.run_id,
                &selector.match_id,
                source_digest,
            )
            .map_err(|_| RunError::Admission)?;
        let initial = runner
            .store
            .index_snapshot()
            .map_err(|_| RunError::Storage)?;
        let api = match public_api_origin {
            Some(api_origin) => {
                let domain = web_origin
                    .strip_prefix("https://")
                    .ok_or(RunError::Arguments)?;
                let edge = crate::api::PublicBehindEdge::new(
                    address,
                    web_origin,
                    domain,
                    wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
                    api_origin,
                    &runner.store,
                )
                .map_err(|_| RunError::Arguments)?;
                LocalApi::bind_indexer_public_behind_edge(edge, &health(&initial, true))
            }
            None => LocalApi::bind_indexer_with_store(
                address,
                &health(&initial, true),
                web_origin,
                &runner.store,
            ),
        }
        .map_err(|_| RunError::Arguments)?
        .with_demo_control(
            catalog,
            manifests,
            profile,
            Arc::new(RpcDemoObservationSource::new(
                runner.rpc_client(),
                deploy_slot,
            )),
            planner,
        )
        .map_err(|_| RunError::Admission)?;
        let public_config = public_output
            .map(|path| {
                // Recheck the same retained Store/profile/admission after the actual
                // listener bind. No public artifact exists before this succeeds.
                runtime
                    .validate(&runner.store, planner)
                    .map_err(|_| RunError::Admission)?;
                let address = api.local_addr().map_err(|_| RunError::Storage)?;
                let profile = runtime.profile().map_err(|_| RunError::Admission)?;
                let run_id = runtime.run_id().map_err(|_| RunError::Admission)?;
                let raw = devnet_public_config_bytes(
                    profile,
                    run_id,
                    &public_selection,
                    address,
                    public_api_origin,
                )?;
                PublicConfigOutput::create(path, &raw)
            })
            .transpose()?;
        Ok((runner, api, runtime, public_config))
    }
}

fn external_bridge(manifest: &OriginManifest) -> Result<history::ExternalArchiveBridge> {
    let OriginProof::ExternalArchiveGenesis { public_genesis, .. } = &manifest.proof else {
        return Err(RunError::Origin);
    };
    let native = history::verify_external_origin_artifact(
        public_genesis,
        manifest.genesis,
        manifest.program,
    )
    .map_err(|_| RunError::Origin)?;
    history::ExternalArchiveBridge::from_manifest(manifest, native).map_err(|_| RunError::Origin)
}
fn tracking_batch(
    snapshot: &IndexSnapshot,
    update: super::store::ExternalFrontierUpdate,
    receipts: Vec<ReceiptInput>,
) -> IndexBatch {
    IndexBatch {
        cursor: snapshot.cursor.clone(),
        watermark: snapshot.watermark,
        coverage: snapshot.coverage.clone(),
        census: snapshot.census.clone(),
        vaults: snapshot.vaults.clone(),
        receipts,
        external_frontier: Some(update),
        ..IndexBatch::default()
    }
}
// BEGIN FP005 OWNED INDEX PREPARED COLLECTOR DRAFT.
// Source draft only: this port cannot commit, admit history or issue FULL.
trait IndexTickRpc {
    fn genesis_hash(&mut self) -> Result<[u8; 32]>;
    fn slot(&mut self, floor: u64) -> Result<u64>;
    fn slot_at(&mut self, c: &Commitment, floor: u64) -> Result<u64>;
    fn first_available_block(&mut self) -> Result<u64>;
    fn signature_statuses(&mut self, s: &[[u8; 64]]) -> Result<crate::rpc::SignatureSnapshot>;
    fn signatures_for_address_at(
        &mut self,
        p: &[u8; 32],
        c: SignaturePageConfig,
        f: &Commitment,
    ) -> Result<Vec<AddressSignature>>;
    fn program_accounts(&mut self, p: &[u8; 32], floor: u64) -> Result<ProgramAccountSnapshot>;
    fn multiple_accounts(&mut self, keys: &[[u8; 32]], floor: u64) -> Result<AccountSnapshot>;
    fn read_receipt(
        &mut self,
        g: &[u8; 32],
        p: &[u8; 32],
        s: &[u8; 64],
        slot: u64,
        c: Commitment,
        floor: u64,
    ) -> Result<Option<ReceiptInput>>;
}
impl IndexTickRpc for RpcClient {
    fn genesis_hash(&mut self) -> Result<[u8; 32]> {
        RpcClient::genesis_hash(self).map_err(|_| RunError::Rpc)
    }
    fn slot(&mut self, floor: u64) -> Result<u64> {
        RpcClient::slot(self, floor).map_err(|_| RunError::Rpc)
    }
    fn slot_at(&mut self, c: &Commitment, floor: u64) -> Result<u64> {
        RpcClient::slot_at(self, c, floor).map_err(|_| RunError::Rpc)
    }
    fn first_available_block(&mut self) -> Result<u64> {
        RpcClient::first_available_block(self).map_err(|_| RunError::Rpc)
    }
    fn signature_statuses(&mut self, s: &[[u8; 64]]) -> Result<crate::rpc::SignatureSnapshot> {
        RpcClient::signature_statuses(self, s).map_err(|_| RunError::Rpc)
    }
    fn signatures_for_address_at(
        &mut self,
        p: &[u8; 32],
        c: SignaturePageConfig,
        f: &Commitment,
    ) -> Result<Vec<AddressSignature>> {
        RpcClient::signatures_for_address_at(self, p, c, f).map_err(|_| RunError::Rpc)
    }
    fn program_accounts(&mut self, p: &[u8; 32], floor: u64) -> Result<ProgramAccountSnapshot> {
        RpcClient::program_accounts(self, p, floor).map_err(|_| RunError::Rpc)
    }
    fn multiple_accounts(&mut self, keys: &[[u8; 32]], floor: u64) -> Result<AccountSnapshot> {
        RpcClient::multiple_accounts(self, keys, floor).map_err(|_| RunError::Rpc)
    }
    fn read_receipt(
        &mut self,
        g: &[u8; 32],
        p: &[u8; 32],
        s: &[u8; 64],
        slot: u64,
        c: Commitment,
        floor: u64,
    ) -> Result<Option<ReceiptInput>> {
        read_native_receipt(self, g, p, s, slot, c, floor)
    }
}
struct PreparedIndexTick {
    batch: IndexBatch,
    cursor: Cursor,
}
#[derive(Default)]
pub(crate) struct OwnedIndexObservations {
    handles: Vec<OwnedIndexHandle>,
    raw_bytes: usize,
    outcomes: OwnedIndexOutcomes,
}
enum OwnedIndexHandle {
    Page(crate::local_run::OwnedOriginalIndexSignaturePage),
    Transaction(crate::local_run::OwnedOriginalIndexTransactionReceipt),
    Block(crate::local_run::OwnedOriginalIndexBlockReceipt),
    Program(crate::local_run::OwnedOriginalIndexProgramAccounts),
    Joint(crate::local_run::OwnedOriginalIndexJointAccounts),
}
impl OwnedIndexHandle {
    fn raw_bytes(&self) -> Result<usize> {
        let (request, response) = match self {
            Self::Page(v) => (v.original().request_body(), v.original().response_body()),
            Self::Transaction(v) => (v.original().request_body(), v.original().response_body()),
            Self::Block(v) => (v.original().request_body(), v.original().response_body()),
            Self::Program(v) => (v.original().request_body(), v.original().response_body()),
            Self::Joint(v) => (v.original().request_body(), v.original().response_body()),
        };
        request
            .len()
            .checked_add(response.len())
            .ok_or(RunError::Admission)
    }
}
impl OwnedIndexObservations {
    fn retain(&mut self, handle: OwnedIndexHandle) -> Result<()> {
        let next = self
            .raw_bytes
            .checked_add(handle.raw_bytes()?)
            .ok_or(RunError::Admission)?;
        if self.handles.len() >= super::store::MAX_RETAINED_RECEIPTS
            || next > super::store::MAX_RETAINED_RECEIPT_BYTES
        {
            return Err(RunError::Admission);
        }
        self.handles.push(handle);
        self.raw_bytes = next;
        Ok(())
    }
    pub(crate) fn validate_custody(
        &self,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &LocalRehearsalProfile,
    ) -> std::io::Result<()> {
        if self.handles.is_empty() {
            return Ok(());
        }
        owner.with_current_custody_cut(profile, |cut| self.validate_custody_in(cut))
    }
    pub(crate) fn validate_custody_in(
        &self,
        cut: &mut crate::local_run::CurrentCustodyCut<'_>,
    ) -> std::io::Result<()> {
        for handle in &self.handles {
            match handle {
                OwnedIndexHandle::Page(v) => cut.validate_original_index_signature_page(v)?,
                OwnedIndexHandle::Transaction(v) => {
                    cut.validate_original_index_transaction_receipt(v)?
                }
                OwnedIndexHandle::Block(v) => cut.validate_original_index_block_receipt(v)?,
                OwnedIndexHandle::Program(v) => cut.validate_original_index_program_accounts(v)?,
                OwnedIndexHandle::Joint(v) => cut.validate_original_index_joint_accounts(v)?,
            }
        }
        Ok(())
    }
}
struct OwnedIndexPort<'a> {
    owner: &'a mut crate::local_run::ClosedOwnedRun,
    profile: &'a LocalRehearsalProfile,
    hints: RpcClient,
    required_keys: Vec<[u8; 32]>,
    observations: OwnedIndexObservations,
}
impl IndexTickRpc for OwnedIndexPort<'_> {
    // These ordinary DTOs are scheduling hints, never retained observation proof.
    fn genesis_hash(&mut self) -> Result<[u8; 32]> {
        self.hints.genesis_hash().map_err(|_| RunError::Rpc)
    }
    fn slot(&mut self, floor: u64) -> Result<u64> {
        self.hints.slot(floor).map_err(|error| {
            eprintln!(
                "FP005_OWNED_INDEX_RPC_REFUSAL PHASE=finalized-slot FLOOR={} CLASS={:?}",
                floor, error
            );
            RunError::Rpc
        })
    }
    fn slot_at(&mut self, c: &Commitment, floor: u64) -> Result<u64> {
        self.hints.slot_at(c, floor).map_err(|_| RunError::Rpc)
    }
    fn first_available_block(&mut self) -> Result<u64> {
        self.hints
            .first_available_block()
            .map_err(|_| RunError::Rpc)
    }
    fn signature_statuses(&mut self, s: &[[u8; 64]]) -> Result<crate::rpc::SignatureSnapshot> {
        self.hints.signature_statuses(s).map_err(|_| RunError::Rpc)
    }
    fn signatures_for_address_at(
        &mut self,
        p: &[u8; 32],
        config: SignaturePageConfig,
        c: &Commitment,
    ) -> Result<Vec<AddressSignature>> {
        let original = self
            .owner
            .observe_original_index_signature_page(self.profile, p, config, c)
            .map_err(|_| RunError::Rpc)?;
        let value = original.original().entries().to_vec();
        self.observations.retain(OwnedIndexHandle::Page(original))?;
        Ok(value)
    }
    fn program_accounts(&mut self, p: &[u8; 32], floor: u64) -> Result<ProgramAccountSnapshot> {
        let original = self
            .owner
            .observe_original_index_program_accounts(self.profile, p, floor)
            .map_err(|_| RunError::Rpc)?;
        let value = original.original().snapshot().clone();
        self.observations
            .retain(OwnedIndexHandle::Program(original))?;
        Ok(value)
    }
    fn multiple_accounts(&mut self, keys: &[[u8; 32]], floor: u64) -> Result<AccountSnapshot> {
        let union = owned_joint_account_keys(
            keys,
            &full_profile_context_keys(self.profile)?,
            &self.required_keys,
        )?;
        let original = self
            .owner
            .observe_original_index_joint_accounts(self.profile, &union, floor)
            .map_err(|_| RunError::Rpc)?;
        let snapshot = original.original().snapshot();
        if snapshot.accounts.len() != union.len() {
            return Err(RunError::Admission);
        }
        // Only a data projection; the complete original response stays held.
        let value = AccountSnapshot {
            context_slot: snapshot.context_slot,
            accounts: snapshot.accounts[..keys.len()].to_vec(),
        };
        self.observations
            .retain(OwnedIndexHandle::Joint(original))?;
        Ok(value)
    }
    fn read_receipt(
        &mut self,
        g: &[u8; 32],
        p: &[u8; 32],
        signature: &[u8; 64],
        slot: u64,
        c: Commitment,
        floor: u64,
    ) -> Result<Option<ReceiptInput>> {
        let transaction = self
            .owner
            .observe_original_index_transaction_receipt(self.profile, signature, &c)
            .map_err(|_| RunError::Rpc)?;
        let tx_index = self.observations.handles.len();
        let raw = transaction.original().receipt();
        if raw.is_none()
            || raw.is_some_and(|raw| raw["slot"].as_u64() != Some(slot))
            || slot > floor
        {
            self.observations
                .retain(OwnedIndexHandle::Transaction(transaction))?;
            self.observations.record_native_receipt_observation(
                *signature,
                c,
                slot,
                floor,
                tx_index,
                None,
                None,
                "null or unmatched native transaction",
            )?;
            return Ok(None);
        }
        let block = self
            .owner
            .observe_original_index_block_receipt(self.profile, slot, &c)
            .map_err(|_| RunError::Rpc)?;
        let receipt = match block.original().receipt() {
            Some(value) => crossmatch_native_receipt(
                g,
                p,
                signature,
                slot,
                c,
                floor,
                raw.ok_or(RunError::Admission)?,
                value,
            )
            .ok()
            .flatten(),
            None => None,
        };
        self.observations
            .retain(OwnedIndexHandle::Transaction(transaction))?;
        let block_index = self.observations.handles.len();
        self.observations.retain(OwnedIndexHandle::Block(block))?;
        self.observations.record_native_receipt_observation(
            *signature,
            c,
            slot,
            floor,
            tx_index,
            Some(block_index),
            receipt.as_ref(),
            "null or unmatched native block",
        )?;
        // Unknown successful instructions retain their RAW but cannot resolve work.
        if self
            .observations
            .outcomes
            .entries
            .last()
            .is_some_and(|e| !e.outcome.complete())
        {
            return Ok(None);
        }
        Ok(receipt)
    }
}
// END FP005 OWNED INDEX PREPARED COLLECTOR DRAFT.

// BEGIN FP005 RETAINED NATIVE OUTCOME ASSOCIATIONS.
// Data derived only by the existing custody-bound transaction/block producer.
// These private views grant neither SQL writes, a cursor advance nor FULL.
pub(crate) use super::outcome::{
    EventlessOpening as NativeEventlessOpening, EvidenceReason,
    TransactionOutcome as NativeTransactionOutcome,
};
struct NativeReceiptObservation {
    job_id: [u8; 32],
    signature: [u8; 64],
    commitment: Commitment,
    requested_slot: u64,
    floor: u64,
    transaction_handle: usize,
    block_handle: Option<usize>,
    transaction_request_digest: [u8; 32],
    transaction_response_digest: [u8; 32],
    block_request_digest: Option<[u8; 32]>,
    block_response_digest: Option<[u8; 32]>,
    receipt: Option<super::store::StoredReceipt>,
    parsed: Option<super::transaction::TransactionReceipt>,
    outcome: NativeTransactionOutcome,
}
#[derive(Default)]
pub(crate) struct OwnedIndexOutcomes {
    entries: Vec<NativeReceiptObservation>,
}
pub(crate) enum OwnedIndexOutcomeCoverage<'a> {
    Incomplete(&'static str),
    Complete(OwnedIndexOutcomesView<'a>),
}
pub(crate) struct OwnedIndexOutcomesView<'a> {
    outcomes: &'a OwnedIndexOutcomes,
}
impl<'a> OwnedIndexOutcomesView<'a> {
    fn observation(&self, r: &super::store::StoredReceipt) -> Option<&'a NativeReceiptObservation> {
        self.outcomes
            .entries
            .iter()
            .find(|e| e.outcome.complete() && e.receipt.as_ref() == Some(r))
    }
    pub(crate) fn contains_receipt(&self, r: &super::store::StoredReceipt) -> bool {
        self.observation(r).is_some()
    }
    pub(crate) fn parsed_receipt(
        &self,
        r: &super::store::StoredReceipt,
    ) -> Option<&'a super::transaction::TransactionReceipt> {
        self.observation(r)?.parsed.as_ref()
    }
    pub(crate) fn eventless_openings(
        &self,
        r: &super::store::StoredReceipt,
    ) -> Option<&'a [NativeEventlessOpening]> {
        self.observation(r)?.outcome.openings()
    }
    /// An old fork/audit belongs to its earlier exact observation, not the slot
    /// carried by a later reobservation of this signature/finality job.
    pub(crate) fn matches_job(&self, job: &IndexJob, r: &super::store::StoredReceipt) -> bool {
        validate_retained_index_job(job).is_ok_and(|signature| {
            signature.as_slice() == r.signature.as_slice()
                && job.finalized == r.finalized
                && self
                    .observation(r)
                    .is_some_and(|entry| entry.job_id == job.id)
        })
    }
}
impl OwnedIndexOutcomes {
    /// A closed data digest, never a SQL/FULL/current admission capability.
    pub(crate) fn digest(&self) -> Result<[u8; 32]> {
        let mut hash = Sha256::new();
        hash.update(b"flashpoint-owned-index-outcomes-v1");
        hash.update(
            u64::try_from(self.entries.len())
                .map_err(|_| RunError::Admission)?
                .to_le_bytes(),
        );
        for e in &self.entries {
            let opening_data = |openings: &[NativeEventlessOpening]| {
                openings.iter().map(|opening|match opening {
                NativeEventlessOpening::Position{market,authority,position}=>json!({"kind":"position","market":market,"authority":authority,"position":position}),
                NativeEventlessOpening::ReferralAccrual{market,referrer,referral_accrual}=>json!({"kind":"referral_accrual","market":market,"referrer":referrer,"referral_accrual":referral_accrual}),
                NativeEventlessOpening::ReferrerLedger{referrer,referrer_ledger}=>json!({"kind":"referrer_ledger","referrer":referrer,"referrer_ledger":referrer_ledger}),
            }).collect::<Vec<_>>()
            };
            let outcome = match &e.outcome {
                NativeTransactionOutcome::SucceededEvents {
                    event_count,
                    openings,
                } => {
                    json!({"kind":"success_events","event_count":event_count,"openings":opening_data(openings)})
                }
                NativeTransactionOutcome::SucceededEventlessOpen { openings } => {
                    json!({"kind":"success_eventless_open","openings":opening_data(openings)})
                }
                NativeTransactionOutcome::FailedAttempt { error } => {
                    json!({"kind":"native_failed_attempt","error":error})
                }
                NativeTransactionOutcome::Incomplete(reason) => {
                    json!({"kind":"incomplete","reason":reason})
                }
            };
            let commitment = match e.commitment {
                Commitment::Processed => "processed",
                Commitment::Confirmed => "confirmed",
                Commitment::Finalized => "finalized",
            };
            let value = json!({"job_id":e.job_id,"signature":e.signature.as_slice(),"commitment":commitment,
                "requested_slot":e.requested_slot,"floor":e.floor,"transaction_handle":e.transaction_handle,"block_handle":e.block_handle,
                "transaction_request_digest":e.transaction_request_digest,"transaction_response_digest":e.transaction_response_digest,
                "block_request_digest":e.block_request_digest,"block_response_digest":e.block_response_digest,
                "receipt":e.receipt,"outcome":outcome});
            let bytes = serde_json::to_vec(&value).map_err(|_| RunError::Admission)?;
            hash.update(
                u64::try_from(bytes.len())
                    .map_err(|_| RunError::Admission)?
                    .to_le_bytes(),
            );
            hash.update(bytes);
        }
        Ok(hash.finalize().into())
    }
    fn receipt_covered(&self, r: &super::store::StoredReceipt) -> bool {
        r.input().is_ok()
            && self
                .entries
                .iter()
                .any(|e| e.outcome.complete() && e.receipt.as_ref() == Some(r))
    }
    fn jobs_covered(&self, jobs: &[IndexJob]) -> Result<Option<&'static str>> {
        for job in jobs {
            let signature = validate_retained_index_job(job)?;
            if !job.resolved {
                return Ok(Some("unresolved index job"));
            }
            if !self.entries.iter().any(|e| {
                e.job_id == job.id
                    && e.signature == signature
                    && e.commitment
                        == if job.finalized {
                            Commitment::Finalized
                        } else {
                            Commitment::Confirmed
                        }
                    && e.outcome.complete()
                    && e.receipt.as_ref().is_some_and(|r| r.slot == job.slot)
            }) {
                return Ok(Some("job lacks its actual retained native outcome"));
            }
        }
        Ok(None)
    }
    pub(crate) fn validate_prepared_receipts(&self, batch: &IndexBatch) -> Result<()> {
        for receipt in &batch.receipts {
            let stored = super::store::StoredReceipt::from_input(receipt)
                .map_err(|_| RunError::Admission)?;
            if !self.receipt_covered(&stored) {
                return Err(RunError::Admission);
            }
        }
        Ok(())
    }
    pub(crate) fn validate_batch(
        &self,
        batch: &IndexBatch,
    ) -> Result<OwnedIndexOutcomeCoverage<'_>> {
        self.validate_prepared_receipts(batch)?;
        for retraction in &batch.retractions {
            if !self.entries.iter().any(|e| {
                e.outcome.complete()
                    && e.receipt.as_ref().is_some_and(|r| {
                        !r.finalized
                            && r.signature == retraction.signature
                            && r.slot == retraction.slot
                            && r.block_hash == retraction.block_hash
                    })
            }) {
                return Err(RunError::Admission);
            }
        }
        if let Some(reason) = self.jobs_covered(&batch.jobs)? {
            return Ok(OwnedIndexOutcomeCoverage::Incomplete(reason));
        }
        Ok(OwnedIndexOutcomeCoverage::Complete(
            OwnedIndexOutcomesView { outcomes: self },
        ))
    }
    pub(crate) fn validate_retained(
        &self,
        snapshot: &IndexSnapshot,
    ) -> Result<OwnedIndexOutcomeCoverage<'_>> {
        for r in snapshot
            .canonical_receipts
            .iter()
            .map(|r| &r.context)
            .chain(snapshot.pending_receipts.iter())
        {
            if !self.receipt_covered(r) {
                return Ok(OwnedIndexOutcomeCoverage::Incomplete(
                    "retained receipt lacks exact native outcome",
                ));
            }
        }
        for audit in &snapshot.retractions {
            let r = serde_json::from_slice::<super::store::StoredReceipt>(audit)
                .map_err(|_| RunError::Storage)?;
            if serde_json::to_vec(&r).map_err(|_| RunError::Storage)? != *audit {
                return Err(RunError::Storage);
            }
            if !self.receipt_covered(&r) {
                return Ok(OwnedIndexOutcomeCoverage::Incomplete(
                    "audit lacks its earlier native observation",
                ));
            }
        }
        if let Some(reason) = self.jobs_covered(&snapshot.jobs)? {
            return Ok(OwnedIndexOutcomeCoverage::Incomplete(reason));
        }
        Ok(OwnedIndexOutcomeCoverage::Complete(
            OwnedIndexOutcomesView { outcomes: self },
        ))
    }
}
fn classify_native_transaction_outcome(
    input: &ReceiptInput,
) -> Result<(
    super::transaction::TransactionReceipt,
    NativeTransactionOutcome,
)> {
    let classified = super::outcome::classify_receipt(
        &input.raw,
        &input.context,
        super::outcome::ValidationMode::StrictFlashpoint,
    )
    .map_err(|_| RunError::Admission)?;
    Ok((classified.parsed, classified.outcome))
}
impl OwnedIndexObservations {
    pub(crate) fn outcomes(&self) -> &OwnedIndexOutcomes {
        &self.outcomes
    }
    /// Called by the one native port before any prepared batch can be committed.
    fn record_native_receipt_observation(
        &mut self,
        signature: [u8; 64],
        commitment: Commitment,
        slot: u64,
        floor: u64,
        transaction_handle: usize,
        block_handle: Option<usize>,
        receipt: Option<&ReceiptInput>,
        _reason: &'static str,
    ) -> Result<()> {
        let Some(OwnedIndexHandle::Transaction(tx)) = self.handles.get(transaction_handle) else {
            return Err(RunError::Admission);
        };
        if tx.original().signature() != &signature || tx.original().commitment() != commitment {
            return Err(RunError::Binding);
        }
        let transaction_request_digest = digest_bytes(tx.original().request_body());
        let transaction_response_digest = digest_bytes(tx.original().response_body());
        let (block_request_digest, block_response_digest) = match block_handle {
            Some(index) => {
                let Some(OwnedIndexHandle::Block(block)) = self.handles.get(index) else {
                    return Err(RunError::Admission);
                };
                if block.original().slot() != slot || block.original().commitment() != commitment {
                    return Err(RunError::Binding);
                }
                (
                    Some(digest_bytes(block.original().request_body())),
                    Some(digest_bytes(block.original().response_body())),
                )
            }
            None => (None, None),
        };
        let (stored, parsed, outcome) = match receipt {
            Some(input) => {
                let stored = super::store::StoredReceipt::from_input(input)
                    .map_err(|_| RunError::Admission)?;
                let (parsed, outcome) = classify_native_transaction_outcome(input)?;
                (Some(stored), Some(parsed), outcome)
            }
            None => (
                None,
                None,
                NativeTransactionOutcome::Incomplete(EvidenceReason::UnknownObservation),
            ),
        };
        let job_id = JobWire {
            signature: bs58::encode(signature).into_string(),
            slot: slot.to_string(),
            finalized: commitment == Commitment::Finalized,
        }
        .job()?
        .id;
        self.outcomes.entries.push(NativeReceiptObservation {
            job_id,
            signature,
            commitment,
            requested_slot: slot,
            floor,
            transaction_handle,
            block_handle,
            transaction_request_digest,
            transaction_response_digest,
            block_request_digest,
            block_response_digest,
            receipt: stored,
            parsed,
            outcome,
        });
        Ok(())
    }
    /// Offset references while moving the original nonClone handles by value.
    /// Capacity is checked across old+new RAW, with no eviction or reset.
    pub(crate) fn can_append(&self, next: &Self) -> Result<()> {
        let count = self
            .handles
            .len()
            .checked_add(next.handles.len())
            .ok_or(RunError::Admission)?;
        let bytes = self
            .raw_bytes
            .checked_add(next.raw_bytes)
            .ok_or(RunError::Admission)?;
        if count > super::store::MAX_RETAINED_RECEIPTS
            || bytes > super::store::MAX_RETAINED_RECEIPT_BYTES
        {
            return Err(RunError::Admission);
        }
        let offset = self.handles.len();
        for entry in &next.outcomes.entries {
            entry
                .transaction_handle
                .checked_add(offset)
                .ok_or(RunError::Admission)?;
            if let Some(index) = entry.block_handle {
                index.checked_add(offset).ok_or(RunError::Admission)?;
            }
        }
        Ok(())
    }
    pub(crate) fn append(&mut self, mut next: Self) -> Result<()> {
        self.can_append(&next)?;
        let bytes = self
            .raw_bytes
            .checked_add(next.raw_bytes)
            .ok_or(RunError::Admission)?;
        let offset = self.handles.len();
        for entry in &mut next.outcomes.entries {
            entry.transaction_handle = entry
                .transaction_handle
                .checked_add(offset)
                .ok_or(RunError::Admission)?;
            entry.block_handle = entry
                .block_handle
                .map(|n| n.checked_add(offset).ok_or(RunError::Admission))
                .transpose()?;
        }
        self.handles.extend(next.handles);
        self.outcomes.entries.extend(next.outcomes.entries);
        self.raw_bytes = bytes;
        Ok(())
    }
    pub(crate) fn validate_outcome_links(&self) -> Result<()> {
        for e in &self.outcomes.entries {
            let Some(OwnedIndexHandle::Transaction(tx)) = self.handles.get(e.transaction_handle)
            else {
                return Err(RunError::Admission);
            };
            if tx.original().signature() != &e.signature
                || tx.original().commitment() != e.commitment
                || digest_bytes(tx.original().request_body()) != e.transaction_request_digest
                || digest_bytes(tx.original().response_body()) != e.transaction_response_digest
            {
                return Err(RunError::Admission);
            }
            if let Some(index) = e.block_handle {
                let Some(OwnedIndexHandle::Block(block)) = self.handles.get(index) else {
                    return Err(RunError::Admission);
                };
                if block.original().slot() != e.requested_slot
                    || block.original().commitment() != e.commitment
                    || Some(digest_bytes(block.original().request_body())) != e.block_request_digest
                    || Some(digest_bytes(block.original().response_body()))
                        != e.block_response_digest
                {
                    return Err(RunError::Admission);
                }
                if let Some(stored) = &e.receipt {
                    let input = crossmatch_native_receipt(
                        &stored.genesis,
                        &stored.program,
                        &e.signature,
                        e.requested_slot,
                        e.commitment,
                        e.floor,
                        tx.original().receipt().ok_or(RunError::Admission)?,
                        block.original().receipt().ok_or(RunError::Admission)?,
                    )?
                    .ok_or(RunError::Admission)?;
                    if super::store::StoredReceipt::from_input(&input)
                        .map_err(|_| RunError::Admission)?
                        != *stored
                    {
                        return Err(RunError::Admission);
                    }
                }
            } else if e.receipt.is_some() {
                return Err(RunError::Admission);
            }
        }
        Ok(())
    }
}
// END FP005 RETAINED NATIVE OUTCOME ASSOCIATIONS.

pub struct Runner {
    rpc: RpcClient,
    store: Store,
    manifest: OriginManifest,
    binding: IndexBinding,
    cursor: Cursor,
    external: Option<ExternalPreparation>,
}
impl Runner {
    pub fn open(url: &str, db: &Path, manifest: OriginManifest) -> Result<Self> {
        Self::open_mode(url, db, manifest, false)
    }
    fn open_mode(url: &str, db: &Path, manifest: OriginManifest, rebuild: bool) -> Result<Self> {
        let rpc = Self::local_rpc(url)?;
        if rpc.genesis_hash().map_err(|_| RunError::Rpc)? != manifest.genesis {
            return Err(RunError::Binding);
        }
        let store = Store::open(db).map_err(|_| RunError::Storage)?;
        Self::initialize_local(rpc, store, manifest, rebuild)
    }
    /// Transfer the existing writer into the normal local origin/admission path.
    pub fn from_store(url: &str, store: Store, manifest: OriginManifest) -> Result<Self> {
        let rpc = Self::local_rpc(url)?;
        if rpc.genesis_hash().map_err(|_| RunError::Rpc)? != manifest.genesis {
            return Err(RunError::Binding);
        }
        Self::initialize_local(rpc, store, manifest, false)
    }
    fn local_rpc(url: &str) -> Result<LoopbackRpc> {
        LoopbackRpc::new(
            url,
            RpcLimits {
                max_body_bytes: 8_388_608,
                max_account_data_bytes: 1_048_576,
                ..RpcLimits::default()
            },
        )
        .map_err(|_| RunError::Arguments)
    }
    fn initialize_local(
        rpc: LoopbackRpc,
        mut store: Store,
        manifest: OriginManifest,
        rebuild: bool,
    ) -> Result<Self> {
        let binding = IndexBinding {
            genesis: manifest.genesis,
            program: manifest.program,
            abi_digest: manifest.abi_digest,
            manifest_digest: history::manifest_digest(&manifest),
        };
        store
            .migrate_index(&binding)
            .map_err(|_| RunError::Binding)?;
        if rebuild {
            store
                .rebuild_index(&binding)
                .map_err(|_| RunError::Incident)?;
        }
        let snap = store.index_snapshot().map_err(|_| RunError::Storage)?;
        let mut cursor = if snap.cursor.is_empty() {
            Cursor::default()
        } else {
            serde_json::from_slice(&snap.cursor).map_err(|_| RunError::Storage)?
        };
        let old = cursor.witness.as_ref().map(WitnessWire::witness);
        cursor.witness = history::probe_local_origin(&manifest, &rpc, old.as_ref())
            .map_err(|_| RunError::Origin)?
            .map(WitnessWire::from_witness)
            .transpose()?;
        Ok(Self {
            rpc: rpc.into_client(),
            store,
            manifest,
            binding,
            cursor,
            external: None,
        })
    }
    pub fn store(&self) -> &Store {
        &self.store
    }
    pub fn store_mut(&mut self) -> &mut Store {
        &mut self.store
    }
    pub fn rpc_client(&self) -> RpcClient {
        self.rpc.clone()
    }
    /// A failed current observation withdraws only the API view, not retained
    /// history, cursor, signed packets or the committed monetary namespace.
    pub fn tick_api(&mut self, api: &mut LocalApi) -> Result<Value> {
        match self.tick_with_api(Some(api)) {
            Err(RunError::Rpc) => {
                let report = self.stalled_health()?;
                api.replace_indexer_health(&report)
                    .map_err(|_| RunError::Storage)?;
                Ok(report)
            }
            result => result,
        }
    }
    // Ordinary CLI and borrowed library adapter share withdrawal semantics.
    fn tick_with_api(&mut self, api: Option<&mut LocalApi>) -> Result<Value> {
        let report = match self.tick() {
            Ok(report) => report,
            Err(error) => {
                if let Some(api) = api {
                    withdraw_failed_financial_view(api, &error);
                }
                return Err(error);
            }
        };
        if let Some(api) = api {
            if api.replace_indexer_health(&report).is_err() {
                api.clear_financial_model();
                return Err(RunError::Storage);
            }
            match self.financial_model() {
                Ok(Some(model)) => {
                    if api.replace_financial_model(model).is_err() {
                        api.clear_financial_model();
                        return Err(RunError::Storage);
                    }
                }
                Ok(None) => api.clear_financial_model(),
                Err(error) => {
                    withdraw_failed_financial_view(api, &error);
                    return Err(error);
                }
            }
        }
        Ok(report)
    }
    fn financial_model(&self) -> Result<Option<super::read_api::FinancialReadModel>> {
        let snapshot = self.store.index_snapshot().map_err(|_| RunError::Storage)?;
        if snapshot.coverage.is_empty() {
            return Ok(None);
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| RunError::Storage)?
            .as_secs()
            .try_into()
            .map_err(|_| RunError::Storage)?;
        let model = super::read_api::FinancialReadModel::from_snapshot(&snapshot, now).map_err(
            |error| {
                if error == super::read_api::ReadApiError::Integrity {
                    RunError::FinancialIntegrity
                } else {
                    RunError::Incident
                }
            },
        )?;
        Ok(Some(model))
    }
    /// Explicit fixed-endpoint production wrapper. Merely selecting this mode
    /// grants no authority to call a provider and supplies no source admission.
    pub fn open_external_prepare(url: &str, db: &Path, manifest: OriginManifest) -> Result<Self> {
        let bridge = external_bridge(&manifest)?; // Before transport or writer.
        let rpc = DevnetRpc::new(url, Self::external_limits()).map_err(|_| RunError::Arguments)?;
        Self::open_external_core(rpc.into_client(), db, manifest, bridge)
    }
    /// Explicit local MODEL observations through the exact production core.
    /// The typed loopback transport cannot select an arbitrary remote profile.
    pub fn open_external_observation(
        rpc: LoopbackRpc,
        db: &Path,
        manifest: OriginManifest,
    ) -> Result<Self> {
        let bridge = external_bridge(&manifest)?;
        Self::open_external_core(rpc.into_client(), db, manifest, bridge)
    }
    fn external_limits() -> RpcLimits {
        RpcLimits {
            max_body_bytes: 8_388_608,
            max_account_data_bytes: 1_048_576,
            ..RpcLimits::default()
        }
    }
    fn open_external_core(
        rpc: RpcClient,
        db: &Path,
        manifest: OriginManifest,
        mut bridge: history::ExternalArchiveBridge,
    ) -> Result<Self> {
        bridge
            .bind_native_source(&rpc)
            .map_err(|_| RunError::Binding)?;
        if rpc.genesis_hash().map_err(|_| RunError::Rpc)? != manifest.genesis {
            return Err(RunError::Binding);
        }
        let binding = IndexBinding {
            genesis: manifest.genesis,
            program: manifest.program,
            abi_digest: manifest.abi_digest,
            manifest_digest: history::manifest_digest(&manifest),
        };
        let mut store = Store::open(db).map_err(|_| RunError::Storage)?;
        store
            .migrate_index(&binding)
            .map_err(|_| RunError::Binding)?;
        let snapshot = store.index_snapshot().map_err(|_| RunError::Storage)?;
        let declaration =
            ExternalOriginDeclaration::from_bridge(&bridge).map_err(|_| RunError::Origin)?;
        let update = ExternalOriginFrontier::start(
            &binding,
            declaration.clone(),
            bridge.native_genesis(),
            &snapshot,
        )
        .map_err(|_| RunError::Origin)?;
        let restore = store
            .external_origin_frontier(&binding)
            .map_err(|_| RunError::Incident)?;
        if let Some(saved) = &restore {
            saved
                .validate_source(&binding, &declaration, bridge.native_genesis())
                .map_err(|_| RunError::Incident)?;
        }
        let started = restore.is_some();
        Ok(Self {
            rpc,
            store,
            manifest,
            binding,
            cursor: Cursor::default(),
            external: Some(ExternalPreparation {
                bridge: Some(bridge),
                history: None,
                handles: vec![],
                exact_t: None,
                frontier: update.next().clone(),
                restore,
                started,
                halted: false,
                disposition: "observing",
            }),
        })
    }
    fn external_profile(
        &self,
    ) -> Result<(
        crate::reconcile::DevnetProfile,
        crate::reconcile::AdmittedDevnet,
        AccountSnapshot,
    )> {
        external_profile_from_rpc(&self.rpc, &self.manifest)
    }
    fn preparation_health(&self, p: &ExternalPreparation) -> Result<Value> {
        let snapshot = self.store.index_snapshot().map_err(|_| RunError::Storage)?;
        let mut report = health(&snapshot, true);
        report["external_preparation"] = json!({"evidence_class":"model","phase":p.frontier.phase(),
            "pinned_slot":p.frontier.declaration().pinned_slot.to_string(),"restoring":p.restore.is_some(),
            "blocks":p.frontier.blocks_observed().to_string(),"transactions":p.frontier.transactions_observed().to_string(),
            "retained":p.frontier.relevant_receipts_observed().to_string(),"disposition":p.disposition,
            "source_runtime_admission":"unknown","activation":"unavailable"});
        let counts = p
            .history
            .as_ref()
            .and_then(|h| h.native_observation_counts())
            .or_else(|| {
                p.bridge
                    .as_ref()
                    .and_then(|b| b.native_observation_counts())
            })
            .ok_or(RunError::Incident)?;
        report["external_preparation"]["native_exchange_provenance"] = json!({
            "evidence_class":"native_rpc_transport_only", "blocks":counts.0.to_string(),
            "relevant_transactions":counts.1.to_string(), "normalized_bytes":counts.2.to_string(),
            "original_bytes":counts.3.to_string()});
        Ok(report)
    }
    fn external_tick(&mut self, p: &mut ExternalPreparation) -> Result<Value> {
        if p.halted {
            return Err(RunError::Incident);
        }
        if self.rpc.genesis_hash().map_err(|_| RunError::Rpc)? != self.binding.genesis {
            return Err(RunError::Binding);
        }
        let fresh = external_bridge(&self.manifest)?;
        let declaration =
            ExternalOriginDeclaration::from_bridge(&fresh).map_err(|_| RunError::Origin)?;
        p.frontier
            .validate_source(&self.binding, &declaration, fresh.native_genesis())
            .map_err(|_| RunError::Incident)?;
        let (profile, _admitted, _accounts) = self.external_profile()?;
        let snapshot = self.store.index_snapshot().map_err(|_| RunError::Storage)?;
        if p.exact_t.is_none() {
            match RetainedExternalExactT::capture(&self.rpc, &self.manifest, profile.clone()) {
                Ok(originals) => p.exact_t = Some(originals),
                Err(RunError::Admission) => {
                    p.disposition = "conditional_unavailable";
                    return self.preparation_health(p);
                }
                Err(error) => return Err(error),
            }
        }
        if !p.started {
            let update = ExternalOriginFrontier::start(
                &self.binding,
                declaration,
                fresh.native_genesis(),
                &snapshot,
            )
            .map_err(|_| RunError::Origin)?;
            self.store
                .commit_index_batch(&self.binding, &tracking_batch(&snapshot, update, vec![]))
                .map_err(|_| RunError::Incident)?;
            p.started = true;
            return self.preparation_health(p);
        }
        let durable = self
            .store
            .external_origin_frontier(&self.binding)
            .map_err(|_| RunError::Incident)?
            .ok_or(RunError::Incident)?;
        if let Some(target) = &p.restore {
            if target.digest() != durable.digest() {
                return Err(RunError::Incident);
            }
            if target.digest() == p.frontier.digest() {
                if p.handles.len() as u64 != target.relevant_receipts_observed()
                    || snapshot.canonical_count < target.relevant_receipts_observed()
                {
                    return Err(RunError::Incident);
                }
                p.restore = None;
                return self.preparation_health(p);
            }
        } else if p.frontier.digest() != durable.digest() {
            return Err(RunError::Incident);
        }
        if p.frontier.phase() == ExternalFrontierPhase::AwaitingProof {
            if p.restore.is_some() {
                return Err(RunError::Incident);
            }
            let pinned = p.frontier.declaration().pinned_slot;
            let prepare = (|| -> Result<()> {
                let originals = p.exact_t.as_ref().ok_or(RunError::Admission)?;
                let (census, vaults) = originals.validate(&self.rpc, &self.manifest, &profile)?;
                if self.rpc.genesis_hash().map_err(|_| RunError::Rpc)? != self.binding.genesis {
                    return Err(RunError::Binding);
                }
                let bytes = serde_json::to_vec(&persisted_census(&census))
                    .map_err(|_| RunError::Storage)?;
                if p.history.is_none() {
                    let bootstrap = history::BootstrapCensus {
                        slot: pinned,
                        config_key: originals.profile.bindings().config,
                        mint_key: originals.profile.bindings().mint,
                        config: originals.profile_original.snapshot().accounts[2]
                            .clone()
                            .ok_or(RunError::Admission)?,
                        mint: originals.profile_original.snapshot().accounts[3]
                            .clone()
                            .ok_or(RunError::Admission)?,
                    };
                    p.handles
                        .sort_by_key(|h| (h.location().slot, h.location().transaction_ordinal));
                    let bridge = p.bridge.take().ok_or(RunError::Incident)?;
                    p.history = Some(
                        bridge
                            .finish_bootstrap(p.handles.clone(), &bootstrap)
                            .map_err(|_| RunError::Incident)?,
                    );
                }
                self.store
                    .prepare_external_candidate(
                        &self.binding,
                        &durable,
                        p.history.as_ref().ok_or(RunError::Incident)?,
                        &originals.profile,
                        &originals.admitted,
                        &census,
                        &bytes,
                        &vaults,
                    )
                    .map_err(|_| RunError::Admission)?;
                Ok(())
            })();
            p.disposition = match prepare {
                Ok(()) => "model_candidate",
                Err(RunError::Rpc) => return Err(RunError::Rpc),
                Err(RunError::Binding) => return Err(RunError::Binding),
                Err(RunError::Storage | RunError::Incident) => return Err(RunError::Incident),
                Err(_) => "conditional_unavailable",
            };
            return self.preparation_health(p);
        }
        let bridge = p.bridge.as_mut().ok_or(RunError::Incident)?;
        let (update, handles, receipts) = match p.frontier.phase() {
            ExternalFrontierPhase::HashGenesis => {
                bridge.advance_genesis().map_err(|_| RunError::Origin)?;
                (
                    p.frontier
                        .observe_genesis(bridge)
                        .map_err(|_| RunError::Incident)?,
                    vec![],
                    vec![],
                )
            }
            ExternalFrontierPhase::WalkBlocks => {
                let slot = bridge.next_slot().ok_or(RunError::Incident)?;
                let block = self
                    .rpc
                    .native_block_receipt(slot, &Commitment::Finalized)
                    .map_err(|_| RunError::Rpc)?;
                let mut originals = vec![];
                let progress = bridge
                    .advance_native_tick(block, |handle| {
                        let original = self
                            .rpc
                            .native_transaction_receipt(
                                &handle.location().signature,
                                &Commitment::Finalized,
                            )
                            .map_err(|_| RunError::Rpc)?;
                        let raw = original.receipt().ok_or(RunError::Admission)?.clone();
                        originals.push(raw);
                        Ok(original)
                    })
                    .map_err(|error| match error {
                        history::NativeArchiveTickError::Read(error) => error,
                        history::NativeArchiveTickError::Original(_) => RunError::Incident,
                        history::NativeArchiveTickError::Archive(_) => RunError::Admission,
                    })?;
                let mut receipts = vec![];
                for (handle, raw) in progress.transactions.iter().zip(originals) {
                    let location = handle.location();
                    let input = ReceiptInput {
                        context: ReceiptContext {
                            genesis: self.binding.genesis,
                            program: self.binding.program,
                            signature: location.signature,
                            slot: location.slot,
                            block_hash: Some(location.blockhash),
                            context_slot: Some(p.frontier.declaration().pinned_slot),
                            commitment: Commitment::Finalized,
                        },
                        raw,
                        block_ordinal: location.transaction_ordinal,
                    };
                    if p.restore.is_some() {
                        let retained = snapshot
                            .canonical_receipts
                            .iter()
                            .find(|r| {
                                r.context.signature == location.signature
                                    && r.context.slot == location.slot
                                    && r.context.block_ordinal == location.transaction_ordinal
                            })
                            .ok_or(RunError::Incident)?;
                        let old = retained.context.input().map_err(|_| RunError::Incident)?;
                        if old.context.genesis != input.context.genesis
                            || old.context.program != input.context.program
                            || old.context.signature != input.context.signature
                            || old.context.slot != input.context.slot
                            || old.context.block_hash != input.context.block_hash
                            || old.context.context_slot != input.context.context_slot
                            || old.context.commitment != input.context.commitment
                            || old.raw != input.raw
                            || old.block_ordinal != input.block_ordinal
                        {
                            return Err(RunError::Incident);
                        }
                        handle
                            .crossmatch_transaction(&old.raw)
                            .map_err(|_| RunError::Incident)?;
                    } else {
                        receipts.push(input);
                    }
                }
                (
                    p.frontier
                        .observe_blocks(&progress.chunks)
                        .map_err(|_| RunError::Incident)?,
                    progress.transactions,
                    receipts,
                )
            }
            ExternalFrontierPhase::AwaitingProof => return Err(RunError::Incident),
        };
        let next = update.next().clone();
        if let Some(target) = &p.restore {
            if next.slot_zero_cursor().hash_steps_done()
                > target.slot_zero_cursor().hash_steps_done()
                || next.blocks_observed() > target.blocks_observed()
                || next.transactions_observed() > target.transactions_observed()
                || next.relevant_receipts_observed() > target.relevant_receipts_observed()
            {
                return Err(RunError::Incident);
            }
        }
        if p.restore.is_none() {
            if self.rpc.genesis_hash().map_err(|_| RunError::Rpc)? != self.binding.genesis {
                return Err(RunError::Binding);
            }
            self.store
                .commit_index_batch(&self.binding, &tracking_batch(&snapshot, update, receipts))
                .map_err(|_| RunError::Incident)?;
        }
        p.frontier = next;
        p.handles.extend(handles);
        if p.handles.len() > super::store::MAX_RETAINED_RECEIPTS {
            return Err(RunError::Incident);
        }
        self.preparation_health(p)
    }
    fn discover_with_port(
        &self,
        rpc: &mut impl IndexTickRpc,
        scan: &mut Scan,
        finalized: bool,
        floor: u64,
        jobs: &mut BTreeMap<[u8; 32], IndexJob>,
        updates: &mut BTreeMap<[u8; 32], IndexJob>,
        pages: &mut usize,
    ) -> Result<()> {
        scan.at_head = false;
        while *pages < 3 && updates.len() < 100 {
            let anchor = scan.head.as_ref().map(Anchor::row).transpose()?;
            let mode = if scan.origin_scanned && finalized {
                anchor
                    .clone()
                    .map_or(ScanMode::ScanToOrigin, |anchor| ScanMode::Incremental {
                        anchor,
                    })
            } else {
                ScanMode::ScanToOrigin
            };
            let request = PageRequest {
                mode,
                before: scan.before.as_deref().map(b58).transpose()?,
            };
            let remaining = 100 - updates.len();
            let page = rpc
                .signatures_for_address_at(
                    &self.manifest.program,
                    SignaturePageConfig {
                        before: request.before,
                        until: None,
                        min_context_slot: floor,
                        limit: remaining.min(100),
                    },
                    &if finalized {
                        Commitment::Finalized
                    } else {
                        Commitment::Confirmed
                    },
                )
                .map_err(|_| RunError::Rpc)?;
            *pages += 1;
            let plan = history::plan_page(&request, &page).map_err(|_| RunError::Admission)?;
            if scan.new_head.is_none() {
                scan.new_head = page.first().map(|r| Anchor {
                    signature: bs58::encode(r.signature).into_string(),
                    slot: r.slot.to_string(),
                });
            }
            scan.anchor_seen |= plan.anchor_witness.is_some();
            if !finalized {
                if let Some(witness) = anchor
                    .as_ref()
                    .and_then(|a| page.iter().find(|r| r.signature == a.signature))
                {
                    // A signed confirmed transaction may move between forks.
                    // Retain signature continuity while replacing its observed slot.
                    scan.anchor_seen = true;
                    if let Some(a) = scan.head.as_mut() {
                        a.slot = witness.slot.to_string();
                    }
                }
            }
            for row in &plan.discovered {
                let wire = JobWire {
                    signature: bs58::encode(row.signature).into_string(),
                    slot: row.slot.to_string(),
                    finalized,
                };
                let job = wire.job()?;
                if let Some(old) = jobs.get(&job.id) {
                    if old.slot != job.slot && finalized {
                        return Err(RunError::Incident);
                    }
                    if old.resolved && old.slot == job.slot {
                        continue;
                    }
                }
                jobs.insert(job.id, job.clone());
                updates.insert(job.id, job);
            }
            let anchor_slot = if finalized {
                anchor.as_ref().map(|a| a.slot)
            } else {
                scan.head.as_ref().map(|a| decimal(&a.slot)).transpose()?
            };
            let past_anchor =
                anchor_slot.is_some_and(|slot| page.last().is_some_and(|r| r.slot < slot));
            if plan.scan_endpoint || (scan.anchor_seen && past_anchor) {
                if scan.origin_scanned && scan.head.is_some() && !scan.anchor_seen {
                    scan.at_head = false;
                } else {
                    scan.origin_scanned = true;
                    scan.at_head = true;
                    scan.head = scan.new_head.take().or(scan.head.take());
                }
                scan.before = None;
                scan.new_head = None;
                scan.anchor_seen = false;
                break;
            }
            scan.before = plan.next_before.map(|s| bs58::encode(s).into_string());
        }
        Ok(())
    }
    fn receipt_with_port(
        &self,
        rpc: &mut impl IndexTickRpc,
        job: &IndexJob,
        floor: u64,
    ) -> Result<Option<ReceiptInput>> {
        let wire: JobWire = serde_json::from_slice(&job.payload).map_err(|_| RunError::Storage)?;
        let signature = b58::<64>(&wire.signature)?;
        if decimal(&wire.slot)? != job.slot {
            return Err(RunError::Storage);
        }
        let commitment = if wire.finalized {
            Commitment::Finalized
        } else {
            Commitment::Confirmed
        };
        rpc.read_receipt(
            &self.manifest.genesis,
            &self.manifest.program,
            &signature,
            job.slot,
            commitment,
            floor,
        )
    }
    /// Membership is bracketed around one finalized bank, not reconstructed
    /// from minContextSlot. Under the frozen ABI only ActiveSlot may close;
    /// inserting/recreating one also inserts a permanent, uniquely initialized
    /// Market. All other census keys persist. Equal full before/after sets thus
    /// prove the joint bank's membership; validate_census checks its values.
    fn coherent_source(
        &self,
        before: &CensusSnapshot,
        exact_slot: Option<u64>,
    ) -> Result<(CensusSnapshot, Vec<u8>)> {
        self.coherent_source_with_port(&mut self.rpc.clone(), before, exact_slot)
    }
    fn coherent_source_with_port(
        &self,
        rpc: &mut impl IndexTickRpc,
        before: &CensusSnapshot,
        exact_slot: Option<u64>,
    ) -> Result<(CensusSnapshot, Vec<u8>)> {
        coherent_source_from_port(
            rpc,
            before,
            &self.manifest.program,
            &self.manifest.usdc_mint,
            exact_slot,
        )
    }
    fn prepare_index_tick(&self, rpc: &mut impl IndexTickRpc) -> Result<PreparedIndexTick> {
        if rpc.genesis_hash().map_err(|_| RunError::Rpc)? != self.binding.genesis {
            return Err(RunError::Binding);
        }
        let snap = self.store.index_snapshot().map_err(|_| RunError::Storage)?;
        let floor_request = snap
            .watermark
            .max(self.store.context_floor().map_err(|_| RunError::Storage)?);
        let mut floor = rpc.slot(floor_request).map_err(|_| RunError::Rpc)?;
        let retained = rpc.first_available_block().map_err(|_| RunError::Rpc)?;
        let mut census = if snap.census.is_empty() {
            None
        } else {
            Some(decode_census(&snap.census)?)
        };
        let mut blockers = Vec::new();
        // Fresh membership every cycle; a changed set retries on the next tick,
        // never after a stale 60-second cache window. All RPC reads are outside SQL.
        let mut vaults = Vec::new();
        let primary = rpc
            .program_accounts(&self.manifest.program, floor)
            .map_err(|_| RunError::Rpc)
            .and_then(|rows| {
                validate_census(&rows, &self.manifest.usdc_mint, floor, 10000)
                    .map_err(|_| RunError::Admission)
            });
        match primary {
            Ok(mut fresh) => {
                // History retains its independently validated census if the optional
                // same-bank financial proof fails. Only a proved joint bank promotes it.
                if let Ok((joint, source)) = self.coherent_source_with_port(rpc, &fresh, None) {
                    fresh = joint;
                    vaults = source;
                }
                floor = fresh.context_slot;
                census = Some(fresh);
            }
            Err(_) => blockers.push(HistoryBlocker::UnknownContext),
        }
        let mut cursor = self.cursor.clone();
        let mut jobs: BTreeMap<_, _> = snap.jobs.iter().cloned().map(|j| (j.id, j)).collect();
        let mut updates = BTreeMap::new();
        let mut pages = 0;
        self.discover_with_port(
            rpc,
            &mut cursor.finalized,
            true,
            floor,
            &mut jobs,
            &mut updates,
            &mut pages,
        )?;
        if updates.len() < 100 && pages < 3 {
            let confirmed_floor = rpc
                .slot_at(&Commitment::Confirmed, floor)
                .map_err(|_| RunError::Rpc)?;
            self.discover_with_port(
                rpc,
                &mut cursor.confirmed,
                false,
                confirmed_floor,
                &mut jobs,
                &mut updates,
                &mut pages,
            )?;
        }
        let mut receipts = Vec::new();
        let mut work: Vec<_> = jobs.values().filter(|j| !j.resolved).cloned().collect();
        work.sort_by_key(|j| j.slot);
        for job in work.into_iter().take(100) {
            if updates.len() == 100 && !updates.contains_key(&job.id) {
                continue;
            }
            let wire: JobWire =
                serde_json::from_slice(&job.payload).map_err(|_| RunError::Storage)?;
            let limit = if wire.finalized {
                floor
            } else {
                rpc.slot_at(&Commitment::Confirmed, floor)
                    .map_err(|_| RunError::Rpc)?
            };
            if let Some(receipt) = self.receipt_with_port(rpc, &job, limit)? {
                let mut resolved = job.clone();
                resolved.resolved = true;
                jobs.insert(job.id, resolved.clone());
                updates.insert(job.id, resolved);
                receipts.push(receipt);
            }
        }
        // Recheck already admitted pending forks through current signature status.
        for pending in snap.pending_receipts.iter().take(100 - receipts.len()) {
            let signature: [u8; 64] = pending
                .signature
                .clone()
                .try_into()
                .map_err(|_| RunError::Storage)?;
            let status = rpc
                .signature_statuses(&[signature])
                .map_err(|_| RunError::Rpc)?;
            if status.context_slot < floor {
                continue;
            }
            if let Some(s) = status.statuses[0].as_ref() {
                if matches!(
                    s.commitment,
                    Some(Commitment::Confirmed | Commitment::Finalized)
                ) {
                    let wire = JobWire {
                        signature: bs58::encode(signature).into_string(),
                        slot: s.slot.to_string(),
                        finalized: s.commitment == Some(Commitment::Finalized),
                    };
                    let mut job = wire.job()?;
                    if updates.len() == 100 && !updates.contains_key(&job.id) {
                        break;
                    }
                    if let Some(r) = self.receipt_with_port(rpc, &job, status.context_slot)? {
                        job.resolved = true;
                        receipts.push(r);
                    }
                    jobs.insert(job.id, job.clone());
                    updates.insert(job.id, job);
                }
            }
        }
        let mut keys = Vec::new();
        for r in &snap.canonical_receipts {
            keys.extend(
                decode_receipt(
                    &r.context.raw,
                    &r.context.input().map_err(|_| RunError::Storage)?.context,
                )
                .map_err(|_| RunError::Storage)?
                .events
                .into_iter()
                .map(|e| e.semantic),
            );
        }
        for r in receipts
            .iter()
            .filter(|r| r.context.commitment == Commitment::Finalized)
        {
            keys.extend(
                decode_receipt(&r.raw, &r.context)
                    .map_err(|_| RunError::Admission)?
                    .events
                    .into_iter()
                    .map(|e| e.semantic),
            );
        }
        if !cursor.finalized.origin_scanned && retained > self.manifest.origin_slot {
            blockers.push(HistoryBlocker::Pruned)
        }
        if !cursor.finalized.at_head {
            blockers.push(HistoryBlocker::PageCap)
        }
        let unresolved = jobs
            .values()
            .filter(|j| !j.resolved && j.finalized)
            .map(|j| j.slot)
            .collect::<Vec<_>>();
        let targets = census
            .as_ref()
            .map(|c| {
                c.targets
                    .iter()
                    .map(|k| match k {
                        SemanticEventKey::Market { market, event_seq } => CensusTarget {
                            stream: StreamKey::Market(*market),
                            sequence: *event_seq,
                        },
                        SemanticEventKey::Subject {
                            subject,
                            subject_seq,
                        } => CensusTarget {
                            stream: StreamKey::Subject(*subject),
                            sequence: *subject_seq,
                        },
                    })
                    .collect()
            })
            .unwrap_or_default();
        let witness = cursor.witness.as_ref().map(WitnessWire::witness);
        let evidence = PrefixEvidence {
            genesis: self.binding.genesis,
            program: self.binding.program,
            abi_digest: self.binding.abi_digest,
            local_elf_digest: witness.as_ref().map(|w| w.elf_digest),
            origin_witness: witness,
            census_slot: census.as_ref().map_or(0, |c| c.context_slot),
            census_complete: census.is_some(),
            census_targets: targets,
            events: keys,
            unresolved_slots: unresolved,
            blockers,
            scan_endpoint: cursor.finalized.origin_scanned && cursor.finalized.at_head,
        };
        let prefix = history::evaluate_prefix(&self.manifest, &evidence);
        if matches!(&prefix, Err(history::HistoryError::Incomplete)) {
            let blockers = |kind: HistoryBlocker| {
                evidence
                    .blockers
                    .iter()
                    .filter(|blocker| **blocker == kind)
                    .count()
            };
            eprintln!(
                "FP005_NATIVE_PREFIX_INCOMPLETE SCAN_ENDPOINT={} CENSUS_PRESENT={} CENSUS_BEFORE_ORIGIN={} PRUNED={} NULL_RECEIPT={} PAGE_CAP={} UNKNOWN_CONTEXT={} MISSING_ANCHOR={} UNRESOLVED_FINALIZED={}",
                evidence.scan_endpoint,
                evidence.census_complete,
                evidence.census_complete && evidence.census_slot < self.manifest.origin_slot,
                blockers(HistoryBlocker::Pruned),
                blockers(HistoryBlocker::NullReceipt),
                blockers(HistoryBlocker::PageCap),
                blockers(HistoryBlocker::UnknownContext),
                blockers(HistoryBlocker::MissingAnchor),
                evidence.unresolved_slots.len(),
            );
        }
        let (watermark, reason) = match prefix {
            Ok(n) => (n.max(snap.watermark), None),
            Err(e) => (snap.watermark, Some(format!("{e:?}"))),
        };
        let coverage = json!({"complete":reason.is_none(),"reason":reason,"as_of":watermark.to_string(),"census_slot":evidence.census_slot.to_string(),"origin_admitted":cursor.witness.is_some()});
        let batch = IndexBatch {
            receipts,
            jobs: updates.into_values().collect(),
            cursor: serde_json::to_vec(&cursor).map_err(|_| RunError::Storage)?,
            watermark,
            coverage: serde_json::to_vec(&coverage).map_err(|_| RunError::Storage)?,
            census: census
                .as_ref()
                .map(|c| serde_json::to_vec(&persisted_census(c)))
                .transpose()
                .map_err(|_| RunError::Storage)?
                .unwrap_or_default(),
            vaults,
            ..IndexBatch::default()
        };
        Ok(PreparedIndexTick { batch, cursor })
    }
    pub fn tick(&mut self) -> Result<Value> {
        if let Some(mut preparation) = self.external.take() {
            let result = self.external_tick(&mut preparation);
            if result.is_err() {
                preparation.halted = true;
            }
            self.external = Some(preparation);
            return result;
        }
        let prepared = self.prepare_index_tick(&mut self.rpc.clone())?;
        self.store
            .commit_index_batch(&self.binding, &prepared.batch)
            .map_err(|_| RunError::Incident)?;
        self.cursor = prepared.cursor;
        let now = self.store.index_snapshot().map_err(|_| RunError::Storage)?;
        Ok(health(&now, true))
    }
    pub fn rebuild(&mut self) -> Result<Value> {
        if self.external.is_some() {
            return Err(RunError::Arguments);
        }
        self.store
            .rebuild_index(&self.binding)
            .map_err(|_| RunError::Incident)?;
        Ok(health(
            &self.store.index_snapshot().map_err(|_| RunError::Storage)?,
            false,
        ))
    }
    pub fn stalled_health(&self) -> Result<Value> {
        let mut report = health(
            &self.store.index_snapshot().map_err(|_| RunError::Storage)?,
            true,
        );
        report["stalled"] = json!(true);
        report["coverage"] = json!({"complete":false,"reason":"Rpc","as_of":report["as_of"],"origin_admitted":self.cursor.witness.is_some()});
        Ok(report)
    }
}
fn health(s: &IndexSnapshot, running: bool) -> Value {
    json!({"running":running,"stalled":!running,"coverage":serde_json::from_slice::<Value>(&s.coverage).unwrap_or(json!({"complete":false,"reason":"uninitialized"})),"as_of":s.watermark.to_string(),"canonical_receipts":s.canonical_count,"pending_receipts":s.pending_count,"events":s.events.len(),"unresolved_jobs":s.jobs.iter().filter(|j|!j.resolved).count()})
}
struct CliOptions {
    verb: String,
    external_prepare: bool,
    devnet_unsigned: bool,
    url: String,
    db: PathBuf,
    origin_manifest: PathBuf,
    ticks: Option<u64>,
    poll: u64,
    bind: Option<String>,
    web_origin: Option<String>,
    demo_profile: Option<String>,
    replay_catalog: Option<String>,
    planner: Option<PlannerPolicy>,
    unsigned_selection: Option<UnsignedSelection>,
    public_config_output: Option<PathBuf>,
    public_api_origin: Option<String>,
}
/// Parse declarations without provider/file access. The explicit unsigned mode
/// is serve-only; the old default remains the existing loopback indexer.
fn parse_cli(args: Vec<OsString>) -> Result<CliOptions> {
    let mut it = args.into_iter();
    let verb = it
        .next()
        .and_then(|v| v.into_string().ok())
        .ok_or(RunError::Arguments)?;
    if !matches!(verb.as_str(), "run" | "rebuild" | "serve") {
        return Err(RunError::Arguments);
    }
    let mut fields = BTreeMap::new();
    let mut external_prepare = false;
    let mut devnet_unsigned = false;
    while let Some(key) = it.next() {
        let key = key.into_string().map_err(|_| RunError::Arguments)?;
        if key == "--external-prepare" {
            if external_prepare || devnet_unsigned || verb != "run" {
                return Err(RunError::Arguments);
            }
            external_prepare = true;
            continue;
        }
        if key == "--devnet-unsigned" {
            if devnet_unsigned || external_prepare || verb != "serve" {
                return Err(RunError::Arguments);
            }
            devnet_unsigned = true;
            continue;
        }
        if !matches!(
            key.as_str(),
            "--rpc-url"
                | "--db"
                | "--origin-manifest"
                | "--ticks"
                | "--poll-ms"
                | "--bind"
                | "--web-origin"
                | "--demo-profile"
                | "--replay-catalog"
                | "--admission-window-slots"
                | "--run-id"
                | "--match"
                | "--public-config-output"
                | "--mode"
                | "--api-origin"
        ) {
            return Err(RunError::Arguments);
        }
        let value = it
            .next()
            .and_then(|s| s.into_string().ok())
            .ok_or(RunError::Arguments)?;
        if fields.insert(key, value).is_some() {
            return Err(RunError::Arguments);
        }
    }
    let bind = fields.remove("--bind");
    let web_origin = fields.remove("--web-origin");
    let mode = fields.remove("--mode");
    let api_origin = fields.remove("--api-origin");
    if !devnet_unsigned && (mode.is_some() || api_origin.is_some()) {
        return Err(RunError::Arguments);
    }
    let public_api_origin = match mode.as_deref() {
        None | Some("local-only") if api_origin.is_none() => None,
        Some("public-behind-edge") if devnet_unsigned => {
            Some(api_origin.ok_or(RunError::Arguments)?)
        }
        _ => return Err(RunError::Arguments),
    };
    let demo_profile = fields.remove("--demo-profile");
    let replay_catalog = fields.remove("--replay-catalog");
    let admission_window = fields.remove("--admission-window-slots");
    let run_id = fields.remove("--run-id");
    let match_id = fields.remove("--match");
    let public_config_output = fields
        .remove("--public-config-output")
        .map(|v| public_config_path(&v))
        .transpose()?;
    let demo_count = usize::from(demo_profile.is_some())
        + usize::from(replay_catalog.is_some())
        + usize::from(admission_window.is_some());
    let unsigned_selection = if devnet_unsigned {
        if demo_profile.is_some()
            || replay_catalog.is_none()
            || admission_window.is_none()
            || web_origin.is_none()
            || bind.is_none()
        {
            return Err(RunError::Arguments);
        }
        Some(UnsignedSelection::new(
            &run_id.ok_or(RunError::Arguments)?,
            match_id.ok_or(RunError::Arguments)?,
        )?)
    } else {
        if run_id.is_some() || match_id.is_some() || public_config_output.is_some() {
            return Err(RunError::Arguments);
        }
        if external_prepare && (demo_count != 0 || bind.is_some() || web_origin.is_some()) {
            return Err(RunError::Arguments);
        }
        if demo_count != 0 && (demo_count != 3 || verb != "serve" || web_origin.is_none()) {
            return Err(RunError::Arguments);
        }
        None
    };
    let planner = admission_window
        .map(|value| {
            let window = decimal(&value).map_err(|_| RunError::Arguments)?;
            if window == 0 {
                return Err(RunError::Arguments);
            }
            Ok(PlannerPolicy {
                admission_window_slots: window,
            })
        })
        .transpose()?;
    if (verb == "serve") != bind.is_some() || (web_origin.is_some() && verb != "serve") {
        return Err(RunError::Arguments);
    }
    if let Some(api_origin) = &public_api_origin {
        let address = bind.as_deref().ok_or(RunError::Arguments)?;
        let bound: std::net::SocketAddr = address.parse().map_err(|_| RunError::Arguments)?;
        if address != bound.to_string()
            || bound.port() == 0
            || api_origin.len() > 256
            || !(LocalApi::validate_bind(address).is_ok()
                || bound.ip() == std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED))
        {
            return Err(RunError::Arguments);
        }
        // Reuse the container declaration policy before any provider or file access.
        // The actual edge adapter rebinds it to the admitted same Store below.
        for origin in [
            web_origin.as_deref().ok_or(RunError::Arguments)?,
            api_origin.as_str(),
        ] {
            let domain = origin.strip_prefix("https://").ok_or(RunError::Arguments)?;
            wallet_auth::Policy::public_behind_edge(
                origin,
                domain,
                wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
                [1; 32],
                market_client::ID.to_bytes(),
            )
            .map_err(|_| RunError::Arguments)?;
        }
    } else {
        if let Some(address) = &bind {
            let bound = LocalApi::validate_bind(address).map_err(|_| RunError::Arguments)?;
            if public_config_output.is_some()
                && bound.ip() != std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
            {
                return Err(RunError::Arguments);
            }
        }
        if let Some(origin) = &web_origin {
            LocalApi::validate_web_origin(origin).map_err(|_| RunError::Arguments)?;
        }
    }
    let url = fields.remove("--rpc-url").ok_or(RunError::Arguments)?;
    if devnet_unsigned {
        if url != crate::rpc::DEVNET_RPC_URL {
            return Err(RunError::Arguments);
        }
    } else if !external_prepare {
        LoopbackRpc::new(&url, RpcLimits::default()).map_err(|_| RunError::Arguments)?;
    }
    let db = PathBuf::from(fields.remove("--db").ok_or(RunError::Arguments)?);
    let origin_manifest = PathBuf::from(
        fields
            .remove("--origin-manifest")
            .ok_or(RunError::Arguments)?,
    );
    let ticks = fields.remove("--ticks").map(|s| decimal(&s)).transpose()?;
    let poll = fields
        .remove("--poll-ms")
        .map(|s| decimal(&s))
        .transpose()?
        .unwrap_or(1000);
    if ticks == Some(0)
        || ticks.is_some_and(|n| n > 1_000_000)
        || !(1..=60000).contains(&poll)
        || (verb == "rebuild" && (ticks.is_some() || poll != 1000))
    {
        return Err(RunError::Arguments);
    }
    Ok(CliOptions {
        verb,
        external_prepare,
        devnet_unsigned,
        url,
        db,
        origin_manifest,
        ticks,
        poll,
        bind,
        web_origin,
        demo_profile,
        replay_catalog,
        planner,
        unsigned_selection,
        public_config_output,
        public_api_origin,
    })
}
pub fn cli(args: Vec<OsString>) -> Result<()> {
    let CliOptions {
        verb,
        external_prepare,
        devnet_unsigned,
        url,
        db,
        origin_manifest,
        ticks,
        poll,
        bind,
        web_origin,
        demo_profile,
        replay_catalog,
        planner,
        unsigned_selection,
        public_config_output,
        public_api_origin,
    } = parse_cli(args)?;
    let manifest = read_manifest(&origin_manifest)?;
    if devnet_unsigned {
        let prepared = PreparedDevnetUnsigned::read(
            &url,
            &manifest,
            Path::new(replay_catalog.as_deref().ok_or(RunError::Arguments)?),
            unsigned_selection.ok_or(RunError::Arguments)?,
            planner.ok_or(RunError::Arguments)?,
        )?;
        let (runner, api, runtime, public_config) = prepared.open(
            &db,
            manifest,
            bind.as_deref().ok_or(RunError::Arguments)?,
            web_origin.as_deref().ok_or(RunError::Arguments)?,
            public_api_origin.as_deref(),
            public_config_output.as_deref(),
        )?;
        return serve_devnet_unsigned(
            runner,
            api,
            runtime,
            public_config,
            planner.ok_or(RunError::Arguments)?,
            ticks,
            poll,
        );
    }
    // All optional demo declarations, native artifact/current-bank admission and
    // catalog closure precede the existing writer and listener.
    let demo = match (demo_profile, replay_catalog, planner) {
        (Some(profile), Some(catalog), Some(planner)) => Some(PreparedLocalDemo::read(
            &url,
            &manifest,
            Path::new(&profile),
            Path::new(&catalog),
            planner,
        )?),
        (None, None, None) => None,
        _ => return Err(RunError::Arguments),
    };
    let mut runner = if external_prepare {
        Runner::open_external_prepare(&url, &db, manifest)?
    } else {
        Runner::open_mode(&url, &db, manifest, verb == "rebuild")?
    };
    if verb == "rebuild" {
        println!(
            "{}",
            health(
                &runner
                    .store
                    .index_snapshot()
                    .map_err(|_| RunError::Storage)?,
                false
            )
        );
        return Ok(());
    }
    if verb == "serve" {
        runner
            .store
            .migrate_social()
            .map_err(|_| RunError::Storage)?;
    }
    let mut api = bind
        .map(|address| {
            let initial = runner
                .store
                .index_snapshot()
                .map_err(|_| RunError::Storage)?;
            let health = health(&initial, true);
            match &web_origin {
                Some(origin) => {
                    LocalApi::bind_indexer_with_store(&address, &health, origin, &runner.store)
                }
                None => LocalApi::bind_indexer(&address, &health),
            }
            .map_err(|_| RunError::Arguments)
        })
        .transpose()?;
    if let Some(demo) = demo {
        api = Some(demo.attach(api.take().ok_or(RunError::Arguments)?)?);
    }
    if let Some(api) = &api {
        let address = api.local_addr().map_err(|_| RunError::Storage)?;
        println!(
            "{}",
            json!({"kind":"indexer_api_ready","address":address.to_string()})
        );
        std::io::stdout().flush().map_err(|_| RunError::Storage)?;
    }
    let stop = stdin_stop();
    let mut count = 0u64;
    let mut failures = 0u32;
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let (report, delay) = match runner.tick_with_api(api.as_mut()) {
            Ok(report) => {
                failures = 0;
                (report, poll)
            }
            Err(RunError::Rpc) => {
                failures = failures.saturating_add(1);
                let delay = poll
                    .saturating_mul(1u64 << failures.saturating_sub(1).min(10))
                    .min(30000)
                    .max(poll);
                let report = runner.stalled_health()?;
                if let Some(api) = &mut api {
                    api.replace_indexer_health(&report)
                        .map_err(|_| RunError::Storage)?;
                }
                (report, delay)
            }
            Err(error) => return Err(error),
        };
        println!("{report}");
        std::io::stdout().flush().map_err(|_| RunError::Storage)?;
        count += 1;
        if ticks.is_some_and(|limit| count >= limit) {
            break;
        }
        let until = Instant::now() + Duration::from_millis(delay);
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            if let Some(api) = &api {
                api.serve_ready_with_store(&mut runner.store)
                    .map_err(|_| RunError::Storage)?;
            }
            std::thread::sleep(
                Duration::from_millis(10).min(until.saturating_duration_since(Instant::now())),
            );
        }
    }
    Ok(())
}

/// The unsigned lane services only the borrowed adapter. Its tick limit counts
/// poll windows, including the first one; it never ticks the indexer, publishes
/// a financial model or reconstructs an Original/FIRST from persisted SQL.
fn serve_devnet_unsigned(
    mut runner: Runner,
    mut api: LocalApi,
    mut runtime: crate::store::DevnetUnsignedHttpRuntime,
    public_config: Option<PublicConfigOutput>,
    planner: PlannerPolicy,
    ticks: Option<u64>,
    poll: u64,
) -> Result<()> {
    let address = api.local_addr().map_err(|_| RunError::Storage)?;
    println!(
        "{}",
        json!({"kind":"indexer_api_ready","address":address.to_string()})
    );
    std::io::stdout().flush().map_err(|_| RunError::Storage)?;
    let stop = stdin_stop();
    let mut count = 0u64;
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let until = Instant::now() + Duration::from_millis(poll);
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            api.serve_ready_with_devnet_unsigned_demo(&mut runner.store, &mut runtime)
                .map_err(|_| RunError::Storage)?;
            std::thread::sleep(
                Duration::from_millis(10).min(until.saturating_duration_since(Instant::now())),
            );
        }
        count = count.checked_add(1).ok_or(RunError::Arguments)?;
        if ticks.is_some_and(|limit| count >= limit) {
            break;
        }
    }
    // A poisoned/unavailable runtime cannot retain a successful config output.
    if public_config.is_some() {
        runtime
            .validate(&runner.store, planner)
            .map_err(|_| RunError::Admission)?;
    }
    // Drop the listener and borrowed runtime before releasing the sole writer.
    drop(api);
    drop(runtime);
    drop(runner);
    if let Some(output) = public_config {
        output.retain();
    }
    Ok(())
}
fn stdin_stop() -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&stop);
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        let mut line = String::new();
        loop {
            line.clear();
            match input.by_ref().take(64).read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if line == "stop\n" {
                        signal.store(true, Ordering::Relaxed);
                        break;
                    }
                }
            }
        }
    });
    stop
}

#[cfg(test)]
mod owned_index_outcome_tests {
    use super::*;
    use anchor_lang::{prelude::Pubkey, AnchorSerialize, Discriminator, InstructionData};
    fn input(kind: u8) -> ReceiptInput {
        let program = [40; 32];
        let payer = [1; 32];
        let market = [2; 32];
        let subject = [3; 32];
        let (data, keys, indices) = match kind {
            0 => {
                let target = Pubkey::find_program_address(
                    &[market_client::state::seeds::POSITION, &market, &subject],
                    &Pubkey::new_from_array(program),
                )
                .0
                .to_bytes();
                (
                    (market_client::instruction::OpenPosition {}).data(),
                    vec![
                        payer,
                        target,
                        market,
                        subject,
                        anchor_lang::system_program::ID.to_bytes(),
                        program,
                    ],
                    vec![0, 2, 3, 1, 4],
                )
            }
            1 => {
                let target = Pubkey::find_program_address(
                    &[
                        market_client::state::seeds::REFERRAL_ACCRUAL,
                        &market,
                        &subject,
                    ],
                    &Pubkey::new_from_array(program),
                )
                .0
                .to_bytes();
                (
                    (market_client::instruction::OpenReferralAccrual {}).data(),
                    vec![
                        payer,
                        target,
                        market,
                        subject,
                        anchor_lang::system_program::ID.to_bytes(),
                        program,
                    ],
                    vec![0, 2, 3, 1, 4],
                )
            }
            _ => {
                let target = Pubkey::find_program_address(
                    &[market_client::state::seeds::REFERRER_LEDGER, &subject],
                    &Pubkey::new_from_array(program),
                )
                .0
                .to_bytes();
                (
                    (market_client::instruction::OpenReferrerLedger {}).data(),
                    vec![
                        payer,
                        target,
                        subject,
                        anchor_lang::system_program::ID.to_bytes(),
                        program,
                    ],
                    vec![0, 2, 1, 3],
                )
            }
        };
        let signature = [8; 64];
        let readonly = keys.len() - 2;
        let program_index = keys.len() - 1;
        let raw = json!({"version":"legacy","slot":77,"blockTime":1,"transaction":{"signatures":[bs58::encode(signature).into_string()],
            "message":{"header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":readonly},
            "accountKeys":keys.iter().map(|k|bs58::encode(k).into_string()).collect::<Vec<_>>(),"recentBlockhash":bs58::encode([5;32]).into_string(),
            "instructions":[{"programIdIndex":program_index,"accounts":indices,"data":bs58::encode(data).into_string()}]}},
            "meta":{"err":null,"innerInstructions":[]}});
        ReceiptInput {
            context: ReceiptContext {
                genesis: [9; 32],
                program,
                signature,
                slot: 77,
                block_hash: Some([6; 32]),
                context_slot: Some(80),
                commitment: Commitment::Finalized,
            },
            raw,
            block_ordinal: 2,
        }
    }
    #[test]
    fn generated_eventless_open_position_is_known() {
        let (_, outcome) = classify_native_transaction_outcome(&input(0)).unwrap();
        match outcome {
            NativeTransactionOutcome::SucceededEventlessOpen { openings } => assert!(matches!(
                openings.as_slice(),
                [NativeEventlessOpening::Position { .. }]
            )),
            _ => panic!("RETAINED_NATIVE_OUTCOME_REQUIRED"),
        }
    }
    #[test]
    fn generated_eventless_open_referral_is_known() {
        let (_, outcome) = classify_native_transaction_outcome(&input(1)).unwrap();
        assert!(
            matches!(outcome,NativeTransactionOutcome::SucceededEventlessOpen{openings} if matches!(openings.as_slice(),[NativeEventlessOpening::ReferralAccrual{..}]))
        );
    }
    #[test]
    fn generated_eventless_open_ledger_is_known() {
        let (_, outcome) = classify_native_transaction_outcome(&input(2)).unwrap();
        assert!(
            matches!(outcome,NativeTransactionOutcome::SucceededEventlessOpen{openings} if matches!(openings.as_slice(),[NativeEventlessOpening::ReferrerLedger{..}]))
        );
    }
    #[test]
    fn failed_native_error_retains_attempts_without_applied_events() {
        let mut i = input(0);
        let error = json!({"InstructionError":[0,{"Custom":7}]});
        i.raw["meta"]["err"] = error.clone();
        let (parsed, outcome) = classify_native_transaction_outcome(&i).unwrap();
        assert!(!parsed.success);
        assert!(parsed.events.is_empty());
        assert_eq!(parsed.instructions.len(), 1);
        assert!(
            matches!(outcome,NativeTransactionOutcome::FailedAttempt{error:e} if e.custom_code==Some(7) && e.instruction_index==Some(0))
        );
    }
    #[test]
    fn unknown_successful_instruction_is_incomplete() {
        let mut i = input(0);
        i.raw["transaction"]["message"]["instructions"][0]["data"] =
            json!(bs58::encode([255; 8]).into_string());
        let (_, outcome) = classify_native_transaction_outcome(&i).unwrap();
        assert!(matches!(
            outcome,
            NativeTransactionOutcome::Incomplete(EvidenceReason::UnknownProgramInstruction)
        ));
    }
    // B-outcomes-admission-boundary: OLD-RED was an Ok(Incomplete) for a proved wrong PDA.
    #[test]
    fn wrong_opening_pda_is_integrity_refusal() {
        let mut i = input(0);
        i.raw["transaction"]["message"]["accountKeys"][1] =
            json!(bs58::encode([99; 32]).into_string());
        assert!(classify_native_transaction_outcome(&i).is_err());
    }
    #[test]
    fn missing_opening_privilege_is_incomplete() {
        let mut i = input(0);
        i.raw["transaction"]["message"]["header"]["numReadonlyUnsignedAccounts"] = json!(5);
        let (_, outcome) = classify_native_transaction_outcome(&i).unwrap();
        assert!(matches!(outcome, NativeTransactionOutcome::Incomplete(_)));
    }
    #[test]
    fn other_canonical_eventless_instruction_is_incomplete() {
        let mut i = input(0);
        i.raw["transaction"]["message"]["instructions"][0]["data"] =
            json!(bs58::encode((market_client::instruction::Smoke {}).data()).into_string());
        let (_, outcome) = classify_native_transaction_outcome(&i).unwrap();
        assert!(matches!(outcome, NativeTransactionOutcome::Incomplete(_)));
    }
    #[test]
    fn empty_outcomes_cannot_cover_existing_receipt() {
        let r = super::super::store::StoredReceipt::from_input(&input(0)).unwrap();
        let mut snapshot = IndexSnapshot::default();
        snapshot
            .canonical_receipts
            .push(super::super::store::CanonicalReceipt { context: r });
        let outcomes = OwnedIndexOutcomes::default();
        assert!(matches!(
            outcomes.validate_retained(&snapshot).unwrap(),
            OwnedIndexOutcomeCoverage::Incomplete(_)
        ));
    }
    fn pause_event_input() -> ReceiptInput {
        let mut i = input(0);
        let authority = Pubkey::find_program_address(
            &[b"__event_authority"],
            &Pubkey::new_from_array(i.context.program),
        )
        .0;
        i.raw["transaction"]["message"]["accountKeys"]
            .as_array_mut()
            .unwrap()
            .push(json!(bs58::encode(authority.to_bytes()).into_string()));
        i.raw["transaction"]["message"]["header"]["numReadonlyUnsignedAccounts"] = json!(5);
        i.raw["transaction"]["message"]["instructions"][0]["data"] =
            json!(bs58::encode((market_client::instruction::Pause {}).data()).into_string());
        let event = market_client::events::Paused {
            envelope: market_client::events::MarketEnvelope {
                schema_version: 1,
                market: Pubkey::new_from_array([2; 32]),
                event_seq: 1,
                slot: 77,
                unix_ts: 1,
            },
        };
        let mut data = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
        data.extend(market_client::events::Paused::DISCRIMINATOR);
        event.serialize(&mut data).unwrap();
        i.raw["meta"]["innerInstructions"] = json!([{"index":0,"instructions":[{"programIdIndex":5,"accounts":[6],"data":bs58::encode(data).into_string(),"stackHeight":2}]}]);
        i
    }
    #[test]
    fn canonical_success_with_effect_event_is_known() {
        let (parsed, outcome) = classify_native_transaction_outcome(&pause_event_input()).unwrap();
        assert_eq!(parsed.events.len(), 1);
        assert!(matches!(
            outcome,
            NativeTransactionOutcome::SucceededEvents { event_count: 1, .. }
        ));
    }
    #[test]
    fn effect_event_without_matching_instruction_is_incomplete() {
        let mut i = pause_event_input();
        i.raw["transaction"]["message"]["instructions"][0]["data"] =
            json!(bs58::encode((market_client::instruction::Smoke {}).data()).into_string());
        let (_, outcome) = classify_native_transaction_outcome(&i).unwrap();
        assert!(matches!(outcome, NativeTransactionOutcome::Incomplete(_)));
    }
    #[test]
    fn applied_receipt_without_original_handles_refuses_before_sql() {
        let batch = IndexBatch {
            receipts: vec![input(0)],
            ..IndexBatch::default()
        };
        let outcomes = OwnedIndexOutcomes::default();
        assert!(outcomes.validate_prepared_receipts(&batch).is_err());
        assert!(outcomes.validate_batch(&batch).is_err());
    }
}

fn coherent_source_keys(
    before: &CensusSnapshot,
    exact_slot: Option<u64>,
) -> Result<(Vec<[u8; 32]>, Vec<[u8; 32]>)> {
    if exact_slot.is_some_and(|slot| before.context_slot != slot) {
        return Err(RunError::Admission);
    }
    let vault_keys = super::reconcile::vault_keys(before).map_err(|_| RunError::Admission)?;
    let mut keys: Vec<_> = before.accounts.iter().map(|a| a.pubkey).collect();
    keys.extend_from_slice(&vault_keys);
    // One response only: chunks cannot prove the same bank.
    if keys.len() > 100 {
        return Err(RunError::Admission);
    }
    Ok((keys, vault_keys))
}
fn coherent_joint_source(
    before: &CensusSnapshot,
    joint: &AccountSnapshot,
    keys: &[[u8; 32]],
    vault_keys: &[[u8; 32]],
    mint: &[u8; 32],
    exact_slot: Option<u64>,
) -> Result<(CensusSnapshot, AccountSnapshot)> {
    if exact_slot.is_some_and(|slot| joint.context_slot != slot)
        || joint.accounts.len() != keys.len()
        || joint.accounts.iter().any(Option::is_none)
    {
        return Err(RunError::Admission);
    }
    let program_len = before.accounts.len();
    let program_rows = ProgramAccountSnapshot {
        context_slot: joint.context_slot,
        accounts: keys[..program_len]
            .iter()
            .zip(&joint.accounts[..program_len])
            .map(|(key, account)| {
                Ok(ProgramAccount {
                    pubkey: *key,
                    account: account.clone().ok_or(RunError::Admission)?,
                })
            })
            .collect::<Result<Vec<_>>>()?,
    };
    let census = validate_census(&program_rows, mint, before.context_slot, 10000)
        .map_err(|_| RunError::Admission)?;
    if super::reconcile::vault_keys(&census).map_err(|_| RunError::Admission)? != vault_keys {
        return Err(RunError::Admission);
    }
    let vaults = AccountSnapshot {
        context_slot: joint.context_slot,
        accounts: joint.accounts[program_len..].to_vec(),
    };
    Ok((census, vaults))
}
fn validate_trailing_census(
    before: &CensusSnapshot,
    after: &ProgramAccountSnapshot,
    mint: &[u8; 32],
    joint_slot: u64,
    exact_slot: Option<u64>,
) -> Result<()> {
    let after = validate_census(after, mint, joint_slot, 10000).map_err(|_| RunError::Admission)?;
    if exact_slot.is_some_and(|slot| after.context_slot != slot)
        || before
            .accounts
            .iter()
            .map(|a| a.pubkey)
            .ne(after.accounts.iter().map(|a| a.pubkey))
    {
        return Err(RunError::Admission);
    }
    Ok(())
}
fn coherent_source_from_port(
    rpc: &mut impl IndexTickRpc,
    before: &CensusSnapshot,
    program: &[u8; 32],
    mint: &[u8; 32],
    exact_slot: Option<u64>,
) -> Result<(CensusSnapshot, Vec<u8>)> {
    let (keys, vault_keys) = coherent_source_keys(before, exact_slot)?;
    let joint = rpc
        .multiple_accounts(&keys, before.context_slot)
        .map_err(|_| RunError::Rpc)?;
    let (census, vault_snapshot) =
        coherent_joint_source(before, &joint, &keys, &vault_keys, mint, exact_slot)?;
    let after = rpc
        .program_accounts(program, joint.context_slot)
        .map_err(|_| RunError::Rpc)?;
    validate_trailing_census(before, &after, mint, joint.context_slot, exact_slot)?;
    let vaults = super::reconcile::encode_vault_snapshot(&vault_keys, &vault_snapshot)
        .map_err(|_| RunError::Admission)?;
    Ok((census, vaults))
}
// BEGIN FP005 OWNED FULL JOINT CENSUS.
pub(crate) struct OwnedIndexCensusAnchor {
    pub(crate) unix_timestamp: i64,
    pub(crate) unix_ms: u64,
    pub(crate) context_slot: u64,
    pub(crate) config_sequence: u64,
    pub(crate) digest: [u8; 32],
}
fn full_profile_context_keys(profile: &LocalRehearsalProfile) -> Result<Vec<[u8; 32]>> {
    let b = profile.bindings();
    Ok(vec![
        b.program,
        b.program_data,
        b.config,
        b.mint,
        b.referral_vault,
        "SysvarC1ock11111111111111111111111111111111"
            .parse::<anchor_lang::prelude::Pubkey>()
            .map_err(|_| RunError::Binding)?
            .to_bytes(),
    ])
}
// Keep the admitted present census/vault prefix byte-for-byte in order. The
// additional canonical keys may be absent; only the original native response
// supplies their None rows. This data-only union grants no history capability.
fn owned_joint_required_keys(
    profile: &LocalRehearsalProfile,
    reads: &[crate::reconcile::ReconcileRequest],
) -> Result<Vec<[u8; 32]>> {
    if reads.is_empty() || reads.len() > 2 {
        return Err(RunError::Admission);
    }
    let mut fixtures = std::collections::BTreeSet::new();
    let mut keys = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for read in reads {
        if read.genesis != profile.bindings().genesis
            || read.source != 7
            || !fixtures.insert(read.fixture)
        {
            return Err(RunError::Admission);
        }
        for key in
            crate::reconcile::demo_snapshot_keys(profile, read).map_err(|_| RunError::Admission)?
        {
            if seen.insert(key) {
                keys.push(key);
            }
            if keys.len() > 100 {
                return Err(RunError::Admission);
            }
        }
    }
    Ok(keys)
}
fn owned_joint_account_keys(
    prefix: &[[u8; 32]],
    context_keys: &[[u8; 32]],
    required_keys: &[[u8; 32]],
) -> Result<Vec<[u8; 32]>> {
    let mut requested = prefix.to_vec();
    let mut seen: std::collections::BTreeSet<_> = prefix.iter().copied().collect();
    if seen.len() != prefix.len() {
        return Err(RunError::Admission);
    }
    for key in context_keys
        .iter()
        .copied()
        .chain(required_keys.iter().copied())
    {
        if seen.insert(key) {
            requested.push(key);
        }
    }
    if requested.len() > 100 {
        return Err(RunError::Admission);
    }
    Ok(requested)
}
impl OwnedIndexObservations {
    // Data-only borrow from a fresh refresh. The caller must validate the same
    // retained handle chain and custody before using these immutable originals.
    pub(crate) fn current_joint_original(
        &self,
    ) -> Result<&crate::rpc::NativeOriginalAccountExchange> {
        match self.handles.as_slice() {
            [OwnedIndexHandle::Program(_), OwnedIndexHandle::Joint(original), OwnedIndexHandle::Program(_)] => {
                Ok(original.original())
            }
            _ => Err(RunError::Admission),
        }
    }
    // Data-only refresh through the same collector. This neither writes index
    // SQL nor issues historical FULL. A newer bank is accepted only when every
    // retained program/vault account is byte-identical in the fresh joint read.
    pub(crate) fn capture_current_joint_census(
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &LocalRehearsalProfile,
        index: &IndexSnapshot,
        read: &crate::reconcile::ReconcileRequest,
    ) -> Result<Self> {
        Self::capture_current_joint_census_requests(
            owner,
            profile,
            index,
            std::slice::from_ref(read),
        )
    }
    pub(crate) fn capture_current_joint_census_requests(
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &LocalRehearsalProfile,
        index: &IndexSnapshot,
        reads: &[crate::reconcile::ReconcileRequest],
    ) -> Result<Self> {
        if index.watermark == 0 {
            return Err(RunError::Admission);
        }
        let required_keys = owned_joint_required_keys(profile, reads)?;
        recapture_current_census_once(
            owner,
            |owner, earliest| {
                let observations = Self::capture_current_joint_census_once(
                    owner,
                    profile,
                    index,
                    required_keys.clone(),
                )?;
                // Custody of the whole chain before its Clock is classified.
                observations
                    .validate_custody(owner, profile)
                    .map_err(|_| RunError::Binding)?;
                Ok(observations
                    .joint_census_admission_in(index, profile, reads, true, earliest)?
                    .map(|_| observations))
            },
            |owner, slot| await_census_recapture_bank(owner, profile, slot),
        )
    }
    /// One whole fresh chain: GPA, the joint read with the Clock, trailing GPA.
    fn capture_current_joint_census_once(
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &LocalRehearsalProfile,
        index: &IndexSnapshot,
        required_keys: Vec<[u8; 32]>,
    ) -> Result<Self> {
        let hints = LoopbackRpc::new(
            profile.endpoint(),
            RpcLimits {
                max_body_bytes: 8_388_608,
                max_account_data_bytes: 1_048_576,
                ..RpcLimits::default()
            },
        )
        .map_err(|_| RunError::Binding)?
        .into_client();
        let observations = {
            let mut port = OwnedIndexPort {
                owner,
                profile,
                hints,
                required_keys,
                observations: Self::default(),
            };
            let before = port.program_accounts(&profile.bindings().program, index.watermark)?;
            let before = validate_census(&before, &profile.bindings().mint, index.watermark, 10000)
                .map_err(|_| RunError::Admission)?;
            coherent_source_from_port(
                &mut port,
                &before,
                &profile.bindings().program,
                &profile.bindings().mint,
                None,
            )?;
            port.observations
        };
        Ok(observations)
    }
    // Only held original handles can select this proof. DTOs and persisted
    // coverage bytes cannot construct a matching GPA/joint observation chain.
    pub(crate) fn validate_joint_census(
        &self,
        index: &IndexSnapshot,
        profile: &LocalRehearsalProfile,
        read: &crate::reconcile::ReconcileRequest,
    ) -> Result<OwnedIndexCensusAnchor> {
        self.validate_joint_census_requests(index, profile, std::slice::from_ref(read))
    }
    pub(crate) fn validate_joint_census_requests(
        &self,
        index: &IndexSnapshot,
        profile: &LocalRehearsalProfile,
        reads: &[crate::reconcile::ReconcileRequest],
    ) -> Result<OwnedIndexCensusAnchor> {
        self.validate_joint_census_requests_in(index, profile, reads, false)
    }
    pub(crate) fn validate_current_joint_census_requests(
        &self,
        index: &IndexSnapshot,
        profile: &LocalRehearsalProfile,
        reads: &[crate::reconcile::ReconcileRequest],
    ) -> Result<OwnedIndexCensusAnchor> {
        self.validate_joint_census_requests_in(index, profile, reads, true)
    }
    fn validate_joint_census_requests_in(
        &self,
        index: &IndexSnapshot,
        profile: &LocalRehearsalProfile,
        reads: &[crate::reconcile::ReconcileRequest],
        current: bool,
    ) -> Result<OwnedIndexCensusAnchor> {
        self.joint_census_admission_in(index, profile, reads, current, None)?
            .map_err(|_| RunError::Admission)
    }
    /// The census admission with its Clock reason kept apart: only the current
    /// capture's one recapture (`earliest`) reads the forward-Clock class; every
    /// other caller maps any rejection to Admission exactly as before.
    fn joint_census_admission_in(
        &self,
        index: &IndexSnapshot,
        profile: &LocalRehearsalProfile,
        reads: &[crate::reconcile::ReconcileRequest],
        current: bool,
        earliest: Option<(u64, u64)>,
    ) -> Result<std::result::Result<OwnedIndexCensusAnchor, crate::reconcile::DemoContextRejection>>
    {
        let census = decode_census(&index.census)?;
        let (vault_keys, vaults) = super::reconcile::decode_vault_snapshot(&index.vaults)
            .map_err(|_| RunError::Admission)?;
        if census.context_slot != index.watermark
            || census.context_slot != vaults.context_slot
            || census.usdc_mint != profile.bindings().mint
            || vault_keys
                != super::reconcile::vault_keys(&census).map_err(|_| RunError::Admission)?
        {
            return Err(RunError::Admission);
        }
        let context_keys = full_profile_context_keys(profile)?;
        let required_keys = owned_joint_required_keys(profile, reads)?;
        for window in self.handles.windows(3).rev() {
            let [OwnedIndexHandle::Program(before), OwnedIndexHandle::Joint(original), OwnedIndexHandle::Program(after)] =
                window
            else {
                continue;
            };
            let joint = original.original().snapshot();
            let keys = original.original().account_keys();
            let before = before.original();
            let after = after.original();
            if before.program() != &profile.bindings().program
                || after.program() != &profile.bindings().program
                || before.snapshot().context_slot > joint.context_slot
                || after.snapshot().context_slot < joint.context_slot
                || !owned_joint_bank_matches(index.watermark, joint.context_slot, current)
                || keys.len() != joint.accounts.len()
                || keys.len() > 100
            {
                continue;
            }
            let before_census = validate_census(
                before.snapshot(),
                &profile.bindings().mint,
                before.min_context_slot(),
                10000,
            )
            .map_err(|_| RunError::Admission)?;
            let after_census = validate_census(
                after.snapshot(),
                &profile.bindings().mint,
                joint.context_slot,
                10000,
            )
            .map_err(|_| RunError::Admission)?;
            let members: Vec<_> = census.accounts.iter().map(|row| row.pubkey).collect();
            if before_census
                .accounts
                .iter()
                .map(|row| row.pubkey)
                .ne(members.iter().copied())
                || after_census
                    .accounts
                    .iter()
                    .map(|row| row.pubkey)
                    .ne(members.iter().copied())
            {
                continue;
            }
            let mut prefix = members.clone();
            prefix.extend_from_slice(&vault_keys);
            let requested = owned_joint_account_keys(&prefix, &context_keys, &required_keys)?;
            if keys != requested.as_slice() {
                continue;
            }
            let mut exact = true;
            for row in &census.accounts {
                let Some(position) = keys.iter().position(|key| key == &row.pubkey) else {
                    exact = false;
                    break;
                };
                if joint.accounts.get(position) != Some(&Some(row.account.clone())) {
                    exact = false;
                    break;
                }
            }
            for (key, row) in vault_keys.iter().zip(&vaults.accounts) {
                let Some(position) = keys.iter().position(|candidate| candidate == key) else {
                    exact = false;
                    break;
                };
                if joint.accounts.get(position) != Some(row) {
                    exact = false;
                    break;
                }
            }
            if !exact {
                continue;
            }
            let context = AccountSnapshot {
                context_slot: joint.context_slot,
                accounts: context_keys
                    .iter()
                    .map(|key| {
                        keys.iter()
                            .position(|candidate| candidate == key)
                            .and_then(|position| joint.accounts.get(position).cloned())
                            .ok_or(RunError::Admission)
                    })
                    .collect::<Result<Vec<_>>>()?,
            };
            // One existing strict Clock/profile decoder: Clock.slot must equal
            // the same original joint context exactly; no skew. A forward Clock is
            // only classified here, for the current capture's one recapture.
            // ClosedOwnedRun authenticates the original local genesis preload
            // and pinned ELF; its existing profile observer uses deploy slot 0.
            let admitted = match crate::reconcile::prove_demo_context_since(
                profile,
                original.bindings().genesis(),
                original.bindings().abi_digest(),
                0,
                original.original().min_context_slot(),
                &context,
                earliest,
            ) {
                Ok(admitted) => admitted,
                // Reached only after every window, membership, key and byte check.
                Err(reason) => return Ok(Err(reason)),
            };
            if admitted.context_slot() != joint.context_slot {
                return Err(RunError::Admission);
            }
            let unix_timestamp =
                i64::try_from(admitted.unix_ms() / 1000).map_err(|_| RunError::Admission)?;
            let digest = digest_bytes(original.original().response_body());
            return Ok(Ok(OwnedIndexCensusAnchor {
                unix_timestamp,
                unix_ms: admitted.unix_ms(),
                context_slot: admitted.context_slot(),
                config_sequence: admitted.config_seq(),
                digest,
            }));
        }
        Err(RunError::Admission)
    }
}
/// FP-080: the one forward-Clock recapture of the current-view joint census, the
/// same rule as the original context and union reads (local_run). `capture` runs
/// one whole fresh chain and classifies its Clock; only a first chain refused for
/// a forward Clock, after every other check, permits one more. Before it,
/// `await_bank` lets the finalized bank reach that Clock slot: an at-once reread
/// inside a read pair would likely see the same bank again (a hypothesis, see
/// the FP-080 plan).
fn recapture_current_census_once<C, T>(
    context: &mut C,
    mut capture: impl FnMut(
        &mut C,
        Option<(u64, u64)>,
    )
        -> Result<std::result::Result<T, crate::reconcile::DemoContextRejection>>,
    mut await_bank: impl FnMut(&mut C, u64),
) -> Result<T> {
    let mut earliest = None;
    for capture_index in 0..2 {
        match capture(context, earliest)? {
            Ok(value) => return Ok(value),
            Err(crate::reconcile::DemoContextRejection::ForwardClock { slot, unix_ms })
                if capture_index == 0 && crate::local_run::OWNED_CONTEXT_RECAPTURE_ENABLED =>
            {
                await_bank(context, slot);
                earliest = Some((slot, unix_ms));
            }
            Err(_) => return Err(RunError::Admission),
        }
    }
    Err(RunError::Admission)
}
/// Bounded wait (1.5 s, about three slots, plus at most one in-flight probe with
/// its own RPC exchange timeout) for the finalized slot of the held Child to
/// reach a refused forward Clock. It reads only the open read pair's existing
/// finalized-slot hint and admits nothing. Outside a pair, or when the probe
/// refuses, it returns at once (PROBE=unavailable) and the recapture runs as the
/// other one-shot recaptures do. Each RPC exchange keeps its own timeout; the
/// read path refuses a result past its local-read deadline afterwards.
fn await_census_recapture_bank(
    owner: &mut crate::local_run::ClosedOwnedRun,
    profile: &LocalRehearsalProfile,
    slot: u64,
) {
    let started = std::time::Instant::now();
    let (mut finalized, mut probe) = (0, "ok");
    while started.elapsed() < std::time::Duration::from_millis(1500) {
        match owner.owned_read_pair_finalized_slot(profile) {
            Ok(observed) => {
                finalized = observed;
                if observed >= slot {
                    break;
                }
            }
            Err(_) => {
                probe = "unavailable";
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    eprintln!(
        "FP005_OWNED_CURRENT_CENSUS_RECAPTURE CLOCK_SLOT={slot} FINALIZED_SLOT={finalized} PROBE={probe} WAIT_MS={}",
        started.elapsed().as_millis()
    );
}
fn owned_joint_bank_matches(watermark: u64, native: u64, current: bool) -> bool {
    if current {
        native >= watermark
    } else {
        native == watermark
    }
}
#[cfg(test)]
mod census_recapture_policy_tests {
    use super::*;
    use crate::reconcile::{DemoContextRejection, ReconcileError};
    type Step = Result<std::result::Result<u32, DemoContextRejection>>;
    #[derive(Default)]
    struct Calls {
        earliest: Vec<Option<(u64, u64)>>,
        awaited: Vec<u64>,
    }
    fn run(script: Vec<Step>) -> (Result<u32>, Calls) {
        let mut calls = Calls::default();
        let mut script = script.into_iter();
        let result = recapture_current_census_once(
            &mut calls,
            |calls, earliest| {
                calls.earliest.push(earliest);
                script.next().expect("no capture past the script")
            },
            |calls, slot| calls.awaited.push(slot),
        );
        (result, calls)
    }
    fn forward(slot: u64) -> Step {
        Ok(Err(DemoContextRejection::ForwardClock {
            slot,
            unix_ms: 1_000_000,
        }))
    }
    fn refused() -> Step {
        Ok(Err(DemoContextRejection::Refused(ReconcileError::Account)))
    }
    #[test]
    fn exact_first_chain_is_admitted_without_recapture() {
        let (result, calls) = run(vec![Ok(Ok(7))]);
        assert_eq!(result.unwrap(), 7);
        assert_eq!(calls.earliest, vec![None]);
        assert!(calls.awaited.is_empty());
    }
    #[test]
    fn first_forward_clock_waits_for_its_bank_then_recaptures_once() {
        let (result, calls) = run(vec![forward(13), Ok(Ok(9))]);
        assert_eq!(result.unwrap(), 9);
        // The recapture carries the refused Clock as its admission floor.
        assert_eq!(calls.earliest, vec![None, Some((13, 1_000_000))]);
        assert_eq!(calls.awaited, vec![13]);
    }
    #[test]
    fn second_forward_clock_or_rejected_recapture_refuses_after_two_chains() {
        for second in [forward(14), refused(), Err(RunError::Rpc)] {
            let expect_rpc = matches!(second, Err(RunError::Rpc));
            let (result, calls) = run(vec![forward(13), second]);
            if expect_rpc {
                assert!(matches!(result, Err(RunError::Rpc)));
            } else {
                assert!(matches!(result, Err(RunError::Admission)));
            }
            assert_eq!(calls.earliest.len(), 2);
            assert_eq!(calls.awaited, vec![13]);
        }
    }
    #[test]
    fn non_clock_rejections_and_errors_never_recapture() {
        let (result, calls) = run(vec![refused()]);
        assert!(matches!(result, Err(RunError::Admission)));
        assert_eq!(calls.earliest, vec![None]);
        assert!(calls.awaited.is_empty());
        let (result, calls) = run(vec![Err(RunError::Binding)]);
        assert!(matches!(result, Err(RunError::Binding)));
        assert_eq!((calls.earliest, calls.awaited), (vec![None], vec![]));
        let (result, calls) = run(vec![Err(RunError::Rpc)]);
        assert!(matches!(result, Err(RunError::Rpc)));
        assert_eq!((calls.earliest, calls.awaited), (vec![None], vec![]));
        let (result, calls) = run(vec![Err(RunError::Admission)]);
        assert!(matches!(result, Err(RunError::Admission)));
        assert_eq!((calls.earliest, calls.awaited), (vec![None], vec![]));
    }
}
// END FP005 OWNED FULL JOINT CENSUS.

// BEGIN FP005 ROOT RUNNER RETIREMENT.
#[cfg(test)]
impl Runner {
    /// Consume the actual Runner; the Store remains the one physical writer.
    pub(crate) fn into_root_writer_retirement(
        self,
        birth: &std::sync::Arc<crate::local_rehearsal::ClosedRootBirth>,
        sequence: u64,
        reservation: &crate::store::ClosedRootAdvanceReservation,
        history: &mut crate::store::SameRunOriginalHistory,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &LocalRehearsalProfile,
    ) -> std::result::Result<
        crate::store::ClosedRootWriterRetirement,
        crate::store::ClosedRootWriterRetirementError,
    > {
        let b = profile.bindings();
        if self.external.is_some()
            || self.rpc.endpoint() != profile.endpoint()
            || self.binding.genesis != b.genesis
            || self.binding.program != b.program
            || self.binding.abi_digest != b.abi_digest
            || self.manifest.genesis != self.binding.genesis
            || self.manifest.program != self.binding.program
            || self.manifest.abi_digest != self.binding.abi_digest
            || history::manifest_digest(&self.manifest) != self.binding.manifest_digest
        {
            return Err(self
                .store
                .refuse_closed_root_writer_retirement(history, "Root Runner binding refused"));
        }
        let Self {
            rpc,
            store,
            manifest,
            binding,
            cursor,
            external,
        } = self;
        drop(rpc);
        drop(manifest);
        drop(cursor);
        drop(external);
        store.retire_closed_root_writer(
            birth,
            sequence,
            reservation,
            history,
            owner,
            profile,
            &binding,
        )
    }
}
// END FP005 ROOT RUNNER RETIREMENT.

// BEGIN FP005 RETAINED PAIR RUNNER STORE RESTART.
impl Runner {
    /// Consume the old actual Store while retaining the SAME local RPC,
    /// manifest, cursor and non-Clone pair. No reconstruction/backfill occurs.
    pub(crate) fn restart_retained_pair(
        self,
        cohort: crate::store::FixedPairStartCohort,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &LocalRehearsalProfile,
    ) -> std::result::Result<
        (
            Self,
            crate::store::FixedPairStartCohort,
            crate::store::RetainedPairStoreRestartData,
        ),
        crate::store::RetainedPairStoreRestartError,
    > {
        let b = profile.bindings();
        if self.external.is_some()
            || self.rpc.endpoint() != profile.endpoint()
            || self.binding.genesis != b.genesis
            || self.binding.program != b.program
            || self.binding.abi_digest != b.abi_digest
            || self.manifest.genesis != self.binding.genesis
            || self.manifest.program != self.binding.program
            || self.manifest.abi_digest != self.binding.abi_digest
            || history::manifest_digest(&self.manifest) != self.binding.manifest_digest
        {
            return Err(self
                .store
                .refuse_retained_pair_restart(cohort, "retained pair Runner binding refused"));
        }
        let Self {
            rpc,
            store,
            manifest,
            binding,
            cursor,
            external,
        } = self;
        let retirement = store.retire_retained_pair_store(cohort, owner, profile, &binding)?;
        let (store, cohort, data) = retirement.reopen(owner, profile)?;
        Ok((
            Self {
                rpc,
                store,
                manifest,
                binding,
                cursor,
                external,
            },
            cohort,
            data,
        ))
    }
}
// END FP005 RETAINED PAIR RUNNER STORE RESTART.

/// Historical local owned result. FULL never grants public/current or send.
pub enum OwnedIndexTick {
    Incomplete { reason: &'static str },
    Full(crate::store::OwnedFullHistoryCut),
}
impl Runner {
    /// Invoke the existing collector and Store writer under one held history.
    /// RPC collection is outside SQL; only Store publishes private postimages.
    pub fn tick_owned_history(
        &mut self,
        history: &mut impl crate::store::OwnedDemoHistory,
        owner: &mut crate::local_run::ClosedOwnedRun,
        profile: &LocalRehearsalProfile,
    ) -> Result<OwnedIndexTick> {
        if self.external.is_some()
            || profile.endpoint() != self.rpc.endpoint()
            || self.manifest.genesis != profile.bindings().genesis
            || self.binding.program != profile.bindings().program
        {
            return Err(RunError::Binding);
        }
        let reads = self
            .store
            .owned_history_census_read_requests(history, profile)
            .map_err(|_| {
                let _ = std::io::Write::write_fmt(
                    &mut std::io::stderr().lock(),
                    format_args!(
                        "FP005_OWNED_INDEX_TICK_REFUSAL stage=census-requests class=Incident\n"
                    ),
                );
                RunError::Incident
            })?;
        let required_keys = owned_joint_required_keys(profile, &reads)?;
        let (prepared, observations) = {
            let mut port = OwnedIndexPort {
                owner,
                profile,
                hints: self.rpc.clone(),
                required_keys,
                observations: OwnedIndexObservations::default(),
            };
            let prepared = self.prepare_index_tick(&mut port).map_err(|error| {
                let _ = std::io::Write::write_fmt(
                    &mut std::io::stderr().lock(),
                    format_args!("FP005_OWNED_INDEX_TICK_REFUSAL stage=prepare class={error:?}\n"),
                );
                error
            })?;
            (prepared, port.observations)
        };
        self.store
            .commit_owned_index_batch(
                history,
                owner,
                profile,
                &self.binding,
                &prepared.batch,
                observations,
            )
            .map_err(|_| {
                let _ = std::io::Write::write_fmt(
                    &mut std::io::stderr().lock(),
                    format_args!("FP005_OWNED_INDEX_TICK_REFUSAL stage=commit class=Incident\n"),
                );
                RunError::Incident
            })?;
        self.cursor = prepared.cursor;
        let snapshot = self.store.index_snapshot().map_err(|_| RunError::Storage)?;
        let coverage: Value =
            serde_json::from_slice(&snapshot.coverage).map_err(|_| RunError::Storage)?;
        if coverage["complete"].as_bool() != Some(true) {
            // The persisted prefix reason is diagnostic DATA. Emit only the
            // finite HistoryError classes, never a raw coverage row.
            let reason = match coverage["reason"].as_str() {
                Some("Origin") => "Origin",
                Some("Binding") => "Binding",
                Some("Incomplete") => "Incomplete",
                Some("Sequence") => "Sequence",
                Some("Conflict") => "Conflict",
                Some("Pagination") => "Pagination",
                Some("MissingOrdinal") => "MissingOrdinal",
                _ => "Unknown",
            };
            eprintln!("FP005_OWNED_INDEX_TICK_INCOMPLETE REASON=native-prefix COVERAGE={reason}");
            return Ok(OwnedIndexTick::Incomplete {
                reason: "native prefix incomplete",
            });
        }
        if let Some(reason) = self
            .store
            .owned_full_history_blocker(history, owner, profile)
            .map_err(|_| {
                let _ = std::io::Write::write_fmt(
                    &mut std::io::stderr().lock(),
                    format_args!(
                        "FP005_OWNED_INDEX_TICK_REFUSAL stage=full-blocker class=Incident\n"
                    ),
                );
                RunError::Incident
            })?
        {
            return Ok(OwnedIndexTick::Incomplete { reason });
        }
        let cut = self
            .store
            .capture_owned_full_history(history, owner, profile)
            .map_err(|error| {
                let _ = std::io::Write::write_fmt(
                    &mut std::io::stderr().lock(),
                    format_args!("FP005_OWNED_INDEX_TICK_REFUSAL stage=full-cut class=Incident\n"),
                );
                owned_financial_failure(error)
            })?;
        Ok(OwnedIndexTick::Full(cut))
    }
}

#[cfg(test)]
mod owned_joint_required_keys_tests {
    use super::*;
    #[test]
    fn current_bank_can_advance_without_relabelling_historical_full() {
        assert!(owned_joint_bank_matches(42, 43, true));
        assert!(!owned_joint_bank_matches(42, 43, false));
        assert!(!owned_joint_bank_matches(42, 41, true));
        assert!(!owned_joint_bank_matches(42, 41, false));
        assert!(owned_joint_bank_matches(42, 42, false));
    }
    #[test]
    fn terminal_absent_slot_and_future_desired_keys_remain_in_native_query() {
        let prefix = vec![[1; 32], [2; 32]];
        let context = vec![[1; 32], [3; 32], [4; 32]];
        let required = vec![[3; 32], [5; 32], [6; 32], [5; 32]];
        let keys = owned_joint_account_keys(&prefix, &context, &required).unwrap();
        assert_eq!(
            keys,
            vec![[1; 32], [2; 32], [3; 32], [4; 32], [5; 32], [6; 32]],
            "OWNED_JOINT_REQUIRED_KEYS_REQUIRED"
        );
        // A synthetic raw entity retains actual null values in those positions.
        // This is a codec/query control, not an owned/genuine census capability.
        let request = json!({"method":"getMultipleAccounts","params":[keys.iter().map(|key|bs58::encode(key).into_string()).collect::<Vec<_>>(),
            {"commitment":"finalized","minContextSlot":42}]});
        let response: Value = serde_json::from_slice(
            br#"{"context":{"slot":42},"value":[{}, {}, {}, {}, null, null]}"#,
        )
        .unwrap();
        assert_eq!(
            request["params"][0].as_array().unwrap().len(),
            response["value"].as_array().unwrap().len()
        );
        assert!(response["value"][4].is_null());
        assert!(response["value"][5].is_null());
        assert_eq!(&keys[..prefix.len()], prefix.as_slice());
    }
    #[test]
    fn complete_union_refuses_over_100_and_duplicate_present_prefix() {
        let prefix: Vec<_> = (0u8..100).map(|value| [value; 32]).collect();
        assert!(owned_joint_account_keys(&prefix, &[], &[[100; 32]]).is_err());
        assert!(owned_joint_account_keys(&[[1; 32], [1; 32]], &[], &[]).is_err());
        assert_eq!(
            owned_joint_account_keys(&prefix, &[], &[[99; 32]]).unwrap(),
            prefix
        );
    }
}

#[cfg(test)]
mod devnet_unsigned_cli_controls {
    use super::*;
    fn args() -> Vec<OsString> {
        [
            "serve",
            "--devnet-unsigned",
            "--rpc-url",
            crate::rpc::DEVNET_RPC_URL,
            "--db",
            "unsigned.db",
            "--origin-manifest",
            "public.origin.json",
            "--bind",
            "127.0.0.1:0",
            "--web-origin",
            "http://127.0.0.1:5173",
            "--replay-catalog",
            "catalog.json",
            "--admission-window-slots",
            "20",
            "--run-id",
            "7",
            "--match",
            "england-argentina-2026",
        ]
        .into_iter()
        .map(Into::into)
        .collect()
    }
    fn change(key: &str, value: &str) -> Vec<OsString> {
        let mut values = args();
        let index = values.iter().position(|v| v == key).unwrap();
        values[index + 1] = value.into();
        values
    }
    #[test]
    fn unsigned_cli_accepts_explicit_selector_without_provider_or_files() {
        let options = parse_cli(args()).unwrap();
        assert!(options.devnet_unsigned);
        assert!(!options.external_prepare);
        assert_eq!(options.verb, "serve");
        assert!(options.demo_profile.is_none());
        let selection = options.unsigned_selection.unwrap();
        assert_eq!(selection.run_id, 7);
        assert_eq!(selection.match_id, "england-argentina-2026");
        assert_eq!(options.planner.unwrap().admission_window_slots, 20);
        assert_eq!(options.poll, 1000);
        assert!(options.ticks.is_none());
        assert_eq!(
            parse_cli(change("--run-id", &u64::MAX.to_string()))
                .unwrap()
                .unsigned_selection
                .unwrap()
                .run_id,
            u64::MAX
        );
    }
    #[test]
    fn unsigned_cli_requires_every_explicit_preflight_input() {
        for key in [
            "--rpc-url",
            "--db",
            "--origin-manifest",
            "--bind",
            "--web-origin",
            "--replay-catalog",
            "--admission-window-slots",
            "--run-id",
            "--match",
        ] {
            let mut values = args();
            let index = values.iter().position(|v| v == key).unwrap();
            values.drain(index..index + 2);
            assert!(
                matches!(parse_cli(values), Err(RunError::Arguments)),
                "{key}"
            );
        }
    }
    #[test]
    fn unsigned_cli_rejects_noncanonical_foreign_and_conflicting_selectors() {
        for value in ["0", "01", "+1", "-1", " 1", "1 ", "18446744073709551616"] {
            assert!(
                matches!(
                    parse_cli(change("--run-id", value)),
                    Err(RunError::Arguments)
                ),
                "{value}"
            );
        }
        for value in [
            "",
            "other-match",
            "England-Argentina-2026",
            "../england-argentina-2026",
        ] {
            assert!(
                matches!(
                    parse_cli(change("--match", value)),
                    Err(RunError::Arguments)
                ),
                "{value}"
            );
        }
        for verb in ["run", "rebuild"] {
            let mut values = args();
            values[0] = verb.into();
            assert!(matches!(parse_cli(values), Err(RunError::Arguments)));
        }
        for pair in [
            vec!["--devnet-unsigned"],
            vec!["--external-prepare"],
            vec!["--demo-profile", "local.demo-profile.json"],
            vec!["--run-id", "7"],
        ] {
            let mut values = args();
            values.extend(pair.into_iter().map(OsString::from));
            assert!(matches!(parse_cli(values), Err(RunError::Arguments)));
        }
        for url in [
            "http://127.0.0.1:8899",
            "https://api.devnet.solana.com/",
            "https://api.mainnet-beta.solana.com",
            "https://example.invalid",
        ] {
            assert!(matches!(
                parse_cli(change("--rpc-url", url)),
                Err(RunError::Arguments)
            ));
        }
        for (key, value) in [
            ("--bind", "0.0.0.0:8080"),
            ("--web-origin", "*"),
            ("--admission-window-slots", "0"),
            ("--admission-window-slots", "020"),
        ] {
            assert!(matches!(
                parse_cli(change(key, value)),
                Err(RunError::Arguments)
            ));
        }
        for (key, value) in [
            ("--ticks", "0"),
            ("--ticks", "1000001"),
            ("--poll-ms", "0"),
            ("--poll-ms", "60001"),
        ] {
            let mut values = args();
            values.extend([key, value].into_iter().map(OsString::from));
            assert!(matches!(parse_cli(values), Err(RunError::Arguments)));
        }
    }
    #[test]
    fn ordinary_local_cli_keeps_modes_and_refuses_unsigned_selectors() {
        for verb in ["run", "rebuild", "serve"] {
            let mut values: Vec<OsString> = [
                verb,
                "--rpc-url",
                "http://127.0.0.1:8899/",
                "--db",
                "ordinary.db",
                "--origin-manifest",
                "public.origin.json",
            ]
            .into_iter()
            .map(Into::into)
            .collect();
            if verb == "serve" {
                values.extend(["--bind", "127.0.0.1:0"].into_iter().map(OsString::from));
            }
            let options = parse_cli(values.clone()).unwrap();
            assert!(!options.devnet_unsigned);
            assert!(options.unsigned_selection.is_none());
            assert!(options.planner.is_none());
            values.extend(
                ["--run-id", "7", "--match", "england-argentina-2026"]
                    .into_iter()
                    .map(OsString::from),
            );
            assert!(matches!(parse_cli(values), Err(RunError::Arguments)));
        }
    }
    #[test]
    fn unsigned_artifact_preflight_reuses_exact_curator_closure_and_selector() {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "fp005-unsigned-catalog-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("reconstructions")).unwrap();
        let catalog = include_bytes!("../../../../research/fp005/catalog.json");
        let manifest = include_bytes!(
            "../../../../research/fp005/reconstructions/england-argentina-2026.json"
        );
        let path = dir.join("catalog.json");
        let manifest_path = dir.join("reconstructions/england-argentina-2026.json");
        fs::write(&path, catalog).unwrap();
        fs::write(&manifest_path, manifest).unwrap();
        let selection = UnsignedSelection::new("7", "england-argentina-2026".into()).unwrap();
        let (approved, parsed, selected) = read_unsigned_artifacts(&path, &selection).unwrap();
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(selected.len(), 1);
        assert_eq!(
            approved
                .manifest(&selection.match_id)
                .unwrap()
                .control_binding()
                .unwrap(),
            selected[0].control_binding().unwrap()
        );
        fs::write(&path, [catalog.as_slice(), b"\n"].concat()).unwrap();
        assert!(
            read_unsigned_artifacts(&path, &selection).is_err(),
            "parseable catalog copies are not exact approval"
        );
        fs::write(&path, catalog).unwrap();
        fs::write(&manifest_path, [manifest.as_slice(), b"\n"].concat()).unwrap();
        assert!(read_unsigned_artifacts(&path, &selection).is_err());
        fs::write(&manifest_path, manifest).unwrap();
        let foreign = UnsignedSelection {
            run_id: 7,
            match_id: "other-match".into(),
        };
        assert!(read_unsigned_artifacts(&path, &foreign).is_err());
        let wrong = dir.join("unapproved.json");
        fs::write(&wrong, catalog).unwrap();
        assert!(read_unsigned_artifacts(&wrong, &selection).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod devnet_public_config_controls {
    use super::*;
    fn profile() -> crate::reconcile::DevnetProfile {
        use anchor_lang::solana_program::{bpf_loader_upgradeable, pubkey::Pubkey};
        use market_client::state;
        let program = market_client::ID;
        crate::reconcile::DevnetProfile::new(crate::reconcile::DevnetProfileBindings {
            genesis: [7; 32],
            program: program.to_bytes(),
            config: Pubkey::find_program_address(&[state::seeds::CONFIG], &program)
                .0
                .to_bytes(),
            program_data: Pubkey::find_program_address(
                &[program.as_ref()],
                &bpf_loader_upgradeable::ID,
            )
            .0
            .to_bytes(),
            mint: [5; 32],
            referral_vault: Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &program)
                .0
                .to_bytes(),
            upgrade_authority: [9; 32],
            elf_digest: [6; 32],
            elf_byte_length: 64,
            abi_digest: abi_digest(),
            roles: crate::reconcile::ExpectedRoles {
                admin: [10; 32],
                creator: [11; 32],
                resolver: [12; 32],
                pauser: [13; 32],
                usdc_mint: [5; 32],
                rent_refund_to: [14; 32],
            },
        })
        .unwrap()
    }
    fn selection(profile: &crate::reconcile::DevnetProfile) -> DevnetPublicSelection {
        let approved = crate::public_replay::ApprovedPublicArtifacts::repository().unwrap();
        let (match_id, source_digest) = approved
            .manifest("england-argentina-2026")
            .unwrap()
            .control_binding()
            .unwrap();
        DevnetPublicSelection {
            run_id: 7,
            match_id: match_id.to_owned(),
            source_digest,
            profile_digest: profile.digest(),
        }
    }
    fn args() -> Vec<OsString> {
        [
            "serve",
            "--devnet-unsigned",
            "--rpc-url",
            crate::rpc::DEVNET_RPC_URL,
            "--db",
            "unsigned.db",
            "--origin-manifest",
            "public.origin.json",
            "--bind",
            "127.0.0.1:0",
            "--web-origin",
            "http://127.0.0.1:5173",
            "--replay-catalog",
            "catalog.json",
            "--admission-window-slots",
            "20",
            "--run-id",
            "7",
            "--match",
            "england-argentina-2026",
        ]
        .into_iter()
        .map(Into::into)
        .collect()
    }
    #[test]
    fn output_selector_is_optional_order_independent_and_devnet_only() {
        assert!(parse_cli(args()).unwrap().public_config_output.is_none());
        for first in [false, true] {
            let mut values = args();
            let pair =
                ["--public-config-output", "/public/fp005-public-config.json"].map(OsString::from);
            if first {
                values.splice(1..1, pair);
            } else {
                values.extend(pair);
            }
            assert_eq!(
                parse_cli(values).unwrap().public_config_output.unwrap(),
                PathBuf::from("/public/fp005-public-config.json")
            );
        }
        for verb in ["run", "rebuild", "serve"] {
            let mut values: Vec<OsString> = [
                verb,
                "--rpc-url",
                "http://127.0.0.1:8899/",
                "--db",
                "local.db",
                "--origin-manifest",
                "public.origin.json",
                "--public-config-output",
                "/public/config.json",
            ]
            .into_iter()
            .map(Into::into)
            .collect();
            if verb == "serve" {
                values.extend(["--bind", "127.0.0.1:0"].map(OsString::from));
            }
            assert!(matches!(parse_cli(values), Err(RunError::Arguments)));
        }
        let mut mixed = args();
        mixed.extend(
            [
                "--external-prepare",
                "--public-config-output",
                "/public/config.json",
            ]
            .map(OsString::from),
        );
        assert!(matches!(parse_cli(mixed), Err(RunError::Arguments)));
        let mut duplicate = args();
        duplicate.extend(
            [
                "--public-config-output",
                "/public/config.json",
                "--public-config-output",
                "/public/config.json",
            ]
            .map(OsString::from),
        );
        assert!(matches!(parse_cli(duplicate), Err(RunError::Arguments)));
    }
    #[test]
    fn output_selector_rejects_ambiguous_paths_and_non_ipv4_listener() {
        for value in [
            "",
            "config.json",
            "/public/../config.json",
            "/public/./config.json",
            "/public//config.json",
            "/public/config.json/",
            "/public/config.txt",
            "/public/.env",
            "/",
            "/public/a\0.json",
        ] {
            let mut values = args();
            values.extend([
                OsString::from("--public-config-output"),
                OsString::from(value),
            ]);
            assert!(
                matches!(parse_cli(values), Err(RunError::Arguments)),
                "{value:?}"
            );
        }
        let mut values = args();
        let i = values.iter().position(|v| v == "--bind").unwrap();
        values[i + 1] = "[::1]:0".into();
        values.extend(["--public-config-output", "/public/config.json"].map(OsString::from));
        assert!(matches!(parse_cli(values), Err(RunError::Arguments)));
    }
    fn edge_args() -> Vec<OsString> {
        let mut values = args();
        for (key, value) in [
            ("--bind", "0.0.0.0:8090"),
            ("--web-origin", "https://web.example"),
        ] {
            let index = values.iter().position(|v| v == key).unwrap();
            values[index + 1] = value.into();
        }
        values.extend(
            [
                "--mode",
                "public-behind-edge",
                "--api-origin",
                "https://api.example",
            ]
            .map(OsString::from),
        );
        values
    }
    #[test]
    fn unsigned_edge_cli_uses_explicit_public_configuration_only() {
        for address in ["0.0.0.0:8090", "127.0.0.1:8090", "[::1]:8090"] {
            let mut values = edge_args();
            let index = values.iter().position(|v| v == "--bind").unwrap();
            values[index + 1] = address.into();
            let options = parse_cli(values).unwrap();
            assert!(options.devnet_unsigned);
            assert!(!options.external_prepare);
            assert_eq!(
                options.public_api_origin.as_deref(),
                Some("https://api.example")
            );
            assert_eq!(options.bind.as_deref(), Some(address));
            assert_eq!(options.planner.unwrap().admission_window_slots, 20);
            assert_eq!(options.unsigned_selection.unwrap().run_id, 7);
        }
        assert!(parse_cli(args()).unwrap().public_api_origin.is_none());
        let mut local = args();
        local.extend(["--mode", "local-only"].map(OsString::from));
        assert!(parse_cli(local).unwrap().public_api_origin.is_none());
        let mut first = edge_args();
        let pair_start = first.len() - 4;
        let pair: Vec<_> = first.drain(pair_start..).collect();
        first.splice(1..1, pair);
        assert_eq!(
            parse_cli(first).unwrap().public_api_origin.as_deref(),
            Some("https://api.example")
        );
    }
    #[test]
    fn unsigned_edge_cli_refuses_ambiguous_inputs_before_provider_or_files() {
        for key in ["--mode", "--api-origin"] {
            let mut values = edge_args();
            let index = values.iter().position(|v| v == key).unwrap();
            values.drain(index..index + 2);
            assert!(
                matches!(cli(values), Err(RunError::Arguments)),
                "missing {key}"
            );
        }
        for (key, value) in [
            ("--mode", "local-only"),
            ("--mode", "inferred_https"),
            ("--bind", "0.0.0.0:0"),
            ("--bind", "192.0.2.1:8090"),
            ("--bind", "[::]:8090"),
            ("--bind", "0.0.0.0:08090"),
        ] {
            let mut values = edge_args();
            let index = values.iter().position(|v| v == key).unwrap();
            values[index + 1] = value.into();
            assert!(
                matches!(cli(values), Err(RunError::Arguments)),
                "{key} {value}"
            );
        }
        for key in ["--web-origin", "--api-origin"] {
            for value in [
                "http://api.example",
                "https://api.example/",
                "https://API.example",
                "https://api.example:443",
                "https://api.example:0",
                "https://user@api.example",
                "https://api.example/path",
                "https://api.example?x=1",
            ] {
                let mut values = edge_args();
                let index = values.iter().position(|v| v == key).unwrap();
                values[index + 1] = value.into();
                assert!(
                    matches!(cli(values), Err(RunError::Arguments)),
                    "{key} {value}"
                );
            }
        }
        let long_origin = format!(
            "https://{}.{}.{}.{}",
            "a".repeat(63),
            "b".repeat(63),
            "c".repeat(63),
            "d".repeat(60)
        );
        let mut oversized = edge_args();
        let index = oversized.iter().position(|v| v == "--api-origin").unwrap();
        oversized[index + 1] = long_origin.into();
        assert!(matches!(cli(oversized), Err(RunError::Arguments)));
        for pair in [
            ["--mode", "public-behind-edge"],
            ["--api-origin", "https://api.example"],
        ] {
            let mut values = edge_args();
            values.extend(pair.map(OsString::from));
            assert!(matches!(cli(values), Err(RunError::Arguments)));
        }
        let mut ordinary: Vec<OsString> = [
            "serve",
            "--rpc-url",
            "http://127.0.0.1:8899/",
            "--db",
            "ordinary.db",
            "--origin-manifest",
            "public.origin.json",
            "--bind",
            "127.0.0.1:8090",
            "--web-origin",
            "http://127.0.0.1:5173",
        ]
        .map(OsString::from)
        .into();
        ordinary.extend(["--mode", "local-only"].map(OsString::from));
        assert!(matches!(cli(ordinary), Err(RunError::Arguments)));
    }
    #[test]
    fn public_edge_bootstrap_uses_exact_origins_and_preserves_original_profile() {
        let profile = profile();
        let selection = selection(&profile);
        let local = devnet_public_config_bytes(
            &profile,
            7,
            &selection,
            "127.0.0.1:32123".parse().unwrap(),
            None,
        )
        .unwrap();
        let mut local: Value = serde_json::from_slice(&local).unwrap();
        // Exact origin golden accepted by the existing TS readEndpoint owner.
        assert_eq!(local["api_endpoint"], "http://127.0.0.1:32123");
        for address in ["0.0.0.0:32123", "127.0.0.1:32123", "[::1]:32123"] {
            let raw = devnet_public_config_bytes(
                &profile,
                7,
                &selection,
                address.parse().unwrap(),
                Some("https://api.example:8443"),
            )
            .unwrap();
            let mut edge: Value = serde_json::from_slice(&raw).unwrap();
            assert_eq!(edge["api_endpoint"], "https://api.example:8443");
            let b = profile.bindings();
            let policy = wallet_auth::Policy::public_behind_edge(
                edge["api_endpoint"].as_str().unwrap(),
                "api.example:8443",
                wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
                b.genesis,
                b.program,
            )
            .unwrap();
            assert_eq!(policy.origin(), "https://api.example:8443");
            edge.as_object_mut().unwrap().remove("api_endpoint");
            local.as_object_mut().unwrap().remove("api_endpoint");
            assert_eq!(edge, local);
        }
    }
    #[test]
    fn public_edge_bootstrap_refuses_selection_listener_and_origin_drift() {
        let profile = profile();
        let address = "0.0.0.0:32123".parse().unwrap();
        for mode in 0..5 {
            let mut value = selection(&profile);
            match mode {
                0 => value.run_id = 8,
                1 => value.match_id = "other-match".into(),
                2 => value.source_digest = [99; 32],
                3 => value.profile_digest = [99; 32],
                _ => value.run_id = 0,
            }
            assert!(devnet_public_config_bytes(
                &profile,
                7,
                &value,
                address,
                Some("https://api.example")
            )
            .is_err());
        }
        for listener in ["0.0.0.0:0", "192.0.2.1:32123", "[::]:32123"] {
            assert!(devnet_public_config_bytes(
                &profile,
                7,
                &selection(&profile),
                listener.parse().unwrap(),
                Some("https://api.example")
            )
            .is_err());
        }
        for origin in [
            "http://api.example",
            "https://api.example/",
            "https://api.example:443",
            "https://user@api.example",
        ] {
            assert!(devnet_public_config_bytes(
                &profile,
                7,
                &selection(&profile),
                address,
                Some(origin)
            )
            .is_err());
        }
        let long_origin = format!(
            "https://{}.{}.{}.{}",
            "a".repeat(63),
            "b".repeat(63),
            "c".repeat(63),
            "d".repeat(60)
        );
        assert!(devnet_public_config_bytes(
            &profile,
            7,
            &selection(&profile),
            address,
            Some(&long_origin)
        )
        .is_err());
    }
    #[test]
    fn public_bootstrap_has_exact_sdk_profile_and_original_selection() {
        let profile = profile();
        let selection = selection(&profile);
        let address = "127.0.0.1:32123".parse().unwrap();
        let raw = devnet_public_config_bytes(&profile, 7, &selection, address, None).unwrap();
        assert!(raw.len() <= 65536);
        let value: Value = serde_json::from_slice(&raw).unwrap();
        let mut keys: Vec<_> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec![
                "api_endpoint",
                "mode",
                "native_profile_digest",
                "profile",
                "run_selection",
                "schema_version"
            ]
        );
        assert_eq!(value["schema_version"], 2);
        assert_eq!(value["mode"], "devnet");
        assert_eq!(value["api_endpoint"], "http://127.0.0.1:32123");
        let b = profile.bindings();
        let key = |v: &[u8]| bs58::encode(v).into_string();
        let digest = |v: &[u8]| v.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(value["native_profile_digest"], digest(&profile.digest()));
        assert_eq!(
            value["profile"],
            json!({"schemaVersion":1,"rpcUrl":crate::rpc::DEVNET_RPC_URL,
            "expectedGenesisHash":key(&b.genesis),"programAddress":key(&b.program),"configAddress":key(&b.config),
            "mintAddress":key(&b.mint),"elfSha256":digest(&b.elf_digest),"elfByteLength":b.elf_byte_length,
            "abiSha256":digest(&b.abi_digest),"roles":{"admin":key(&b.roles.admin),"creatorAuthority":key(&b.roles.creator),
                "resolverAuthority":key(&b.roles.resolver),"pauserAuthority":key(&b.roles.pauser)},
            "treasuryDestination":key(&b.roles.rent_refund_to),"referralVault":key(&b.referral_vault),"upgradeAuthority":key(&b.upgrade_authority)})
        );
        assert_eq!(
            value["run_selection"],
            json!({"run_id":"7","match_id":selection.match_id,
            "source_digest":digest(&selection.source_digest)})
        );
    }
    #[test]
    fn bootstrap_refuses_foreign_profile_genesis_run_match_and_source() {
        let profile = profile();
        let address = "127.0.0.1:32123".parse().unwrap();
        for mode in 0..5 {
            let mut value = selection(&profile);
            match mode {
                0 => value.run_id = 8,
                1 => value.match_id = "other-match".into(),
                2 => value.source_digest = [99; 32],
                3 => value.profile_digest = [99; 32],
                _ => value.run_id = 0,
            }
            assert!(devnet_public_config_bytes(&profile, 7, &value, address, None).is_err());
        }
        let mut foreign = profile.bindings().clone();
        foreign.genesis = [8; 32];
        let foreign = crate::reconcile::DevnetProfile::new(foreign).unwrap();
        assert!(
            devnet_public_config_bytes(&foreign, 7, &selection(&profile), address, None).is_err()
        );
        let mut missing = profile.bindings().clone();
        missing.genesis = [0; 32];
        assert!(crate::reconcile::DevnetProfile::new(missing).is_err());
        for listener in [
            "127.0.0.1:0",
            "[::1]:32123",
            "0.0.0.0:32123",
            "192.0.2.1:32123",
        ] {
            assert!(devnet_public_config_bytes(
                &profile,
                7,
                &selection(&profile),
                listener.parse().unwrap(),
                None
            )
            .is_err());
        }
    }
    #[cfg(unix)]
    fn dir() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "fp005-public-output-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }
    #[cfg(unix)]
    #[test]
    fn create_new_public_output_is_bounded_and_never_overwrites() {
        let dir = dir();
        let path = dir.join("config.json");
        for bytes in [Vec::new(), vec![b'x'; 65537]] {
            assert!(PublicConfigOutput::create(&path, &bytes).is_err());
            assert!(!path.exists());
        }
        let bytes = vec![b'x'; 65536];
        PublicConfigOutput::create(&path, &bytes).unwrap().retain();
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(PublicConfigOutput::create(&path, b"different").is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::remove_dir_all(dir).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn output_refuses_symlink_missing_unsafe_and_non_directory_parents() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = dir();
        let original = dir.join("original.json");
        fs::write(&original, b"original").unwrap();
        let link = dir.join("link.json");
        symlink(&original, &link).unwrap();
        assert!(PublicConfigOutput::create(&link, b"changed").is_err());
        assert_eq!(fs::read(&original).unwrap(), b"original");
        let parent = dir.join("linked");
        symlink(&dir, &parent).unwrap();
        assert!(PublicConfigOutput::create(&parent.join("new.json"), b"{}").is_err());
        assert!(!dir.join("new.json").exists());
        assert!(PublicConfigOutput::create(&dir.join("missing/config.json"), b"{}").is_err());
        assert!(PublicConfigOutput::create(&original.join("config.json"), b"{}").is_err());
        let unsafe_parent = dir.join("unsafe");
        fs::create_dir(&unsafe_parent).unwrap();
        fs::set_permissions(&unsafe_parent, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(PublicConfigOutput::create(&unsafe_parent.join("config.json"), b"{}").is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn partial_write_or_unretained_scope_removes_only_its_own_file() {
        let dir = dir();
        let path = dir.join("config.json");
        let sibling = dir.join("sibling.json");
        fs::write(&sibling, b"sibling").unwrap();
        let result = PublicConfigOutput::create_with(&path, b"{}", |file, _| {
            file.write_all(b"{")?;
            Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "synthetic write refusal",
            ))
        });
        assert!(result.is_err());
        assert!(!path.exists());
        assert_eq!(fs::read(&sibling).unwrap(), b"sibling");
        let output = PublicConfigOutput::create(&path, b"{}").unwrap();
        assert!(path.exists());
        drop(output);
        assert!(!path.exists());
        fs::write(&path, b"existing").unwrap();
        let mut called = false;
        assert!(PublicConfigOutput::create_with(&path, b"{}", |_, _| {
            called = true;
            Ok(())
        })
        .is_err());
        assert!(!called);
        assert_eq!(fs::read(&path).unwrap(), b"existing");
        fs::remove_dir_all(dir).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn cleanup_never_unlinks_a_replacement_name() {
        let dir = dir();
        let path = dir.join("config.json");
        let held = PublicConfigOutput::create(&path, b"{}").unwrap();
        fs::rename(&path, dir.join("owned.json")).unwrap();
        fs::write(&path, b"replacement").unwrap();
        drop(held);
        assert_eq!(fs::read(&path).unwrap(), b"replacement");
        fs::remove_dir_all(dir).unwrap();
    }
}
