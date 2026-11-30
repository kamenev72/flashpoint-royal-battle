#[cfg(test)]
#[path = "native_main_process.rs"]
mod native_main_process;

use crate::{
    api::{CacheContext, LocalApi, ProjectionCache},
    planner::{self, PlannerPolicy},
    reconcile::{self, ExpectedRoles, ReconcileRequest},
    reducer::{self, ReducerConfig},
    rpc::{LoopbackRpc, RpcError, RpcLimits},
    sender::{command_message, AccountEvidence, PublicContext, SendOutcome, Sender, SenderError},
    store::{digest_bytes, FinalizedFeedback, IntentId, SourceAnchor, Store},
};
use serde::Deserialize;
use std::{ffi::OsString, fs, io::Read, path::PathBuf};

pub enum DrainError {
    Arguments,
    Context,
    Storage,
    Intent,
    Chain,
    Reconciliation(reconcile::ReconcileError),
    Planner,
    Incident,
    Sender(SenderError),
}
impl std::fmt::Debug for DrainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::fmt::Display for DrainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reconciliation(error) => write!(f, "Reconciliation({error:?})"),
            Self::Arguments => f.write_str("Arguments"),
            Self::Context => f.write_str("Context"),
            Self::Storage => f.write_str("Storage"),
            Self::Intent => f.write_str("Intent"),
            Self::Chain => f.write_str("Chain"),
            Self::Planner => f.write_str("Planner"),
            Self::Incident => f.write_str("Incident"),
            Self::Sender(error) => match error {
                // Nested Store and packet errors can carry arbitrary private text.
                SenderError::Store(_) => f.write_str("Sender(Store)"),
                SenderError::Packet(_) => f.write_str("Sender(Packet)"),
                SenderError::Demo(_) => f.write_str("Sender(Demo)"),
                SenderError::InvalidIntent => f.write_str("Sender(InvalidIntent)"),
                SenderError::ChainMismatch => f.write_str("Sender(ChainMismatch)"),
                SenderError::Ineligible => f.write_str("Sender(Ineligible)"),
                SenderError::PacketMetadata => f.write_str("Sender(PacketMetadata)"),
                SenderError::StaleContext => f.write_str("Sender(StaleContext)"),
                SenderError::InvalidStatus => f.write_str("Sender(InvalidStatus)"),
                SenderError::ReceiptMismatch => f.write_str("Sender(ReceiptMismatch)"),
                SenderError::Rpc(error) => match error {
                    RpcError::InvalidEndpoint => f.write_str("Sender(Rpc(InvalidEndpoint))"),
                    RpcError::InvalidLimits => f.write_str("Sender(Rpc(InvalidLimits))"),
                    RpcError::InvalidInput => f.write_str("Sender(Rpc(InvalidInput))"),
                    RpcError::Timeout => f.write_str("Sender(Rpc(Timeout))"),
                    RpcError::Io => f.write_str("Sender(Rpc(Io))"),
                    RpcError::HttpStatus(status) => write!(f, "Sender(Rpc(HttpStatus({status})))"),
                    RpcError::HttpFraming => f.write_str("Sender(Rpc(HttpFraming))"),
                    RpcError::LimitExceeded => f.write_str("Sender(Rpc(LimitExceeded))"),
                    RpcError::InvalidJson => f.write_str("Sender(Rpc(InvalidJson))"),
                    RpcError::InvalidResponse => f.write_str("Sender(Rpc(InvalidResponse))"),
                    RpcError::StaleContext => f.write_str("Sender(Rpc(StaleContext))"),
                    RpcError::Remote(code) => write!(f, "Sender(Rpc(Remote({code})))"),
                },
            },
        }
    }
}
pub type DrainResult<T> = Result<T, DrainError>;
impl From<SenderError> for DrainError {
    fn from(error: SenderError) -> Self {
        Self::Sender(error)
    }
}
pub fn checked_path(path: &std::path::Path) -> Result<(), &'static str> {
    checked_path_from(std::path::Path::new(""), path).map(|_| ())
}
fn checked_path_from(
    root: &std::path::Path,
    path: &std::path::Path,
) -> Result<PathBuf, &'static str> {
    if !root.as_os_str().is_empty() {
        if !root.is_absolute() {
            return Err("PublicPath");
        }
        for ancestor in root.ancestors() {
            let meta = fs::symlink_metadata(ancestor).map_err(|_| "PublicPath")?;
            if !meta.is_dir() || meta.file_type().is_symlink() {
                return Err("PublicPath");
            }
        }
    }
    let mut current = root.to_path_buf();
    for part in path.components() {
        if !matches!(part, std::path::Component::Normal(_)) {
            return Err("PublicPath");
        }
        current.push(part);
        let meta = fs::symlink_metadata(&current).map_err(|_| "PublicPath")?;
        if meta.file_type().is_symlink() {
            return Err("PublicPath");
        }
    }
    Ok(current)
}
pub fn read_public(path: &std::path::Path) -> Result<Vec<u8>, &'static str> {
    read_public_from(std::path::Path::new(""), path)
}
fn read_public_from(
    root: &std::path::Path,
    path: &std::path::Path,
) -> Result<Vec<u8>, &'static str> {
    let exact = matches!(
        path.to_str(),
        Some(
            "research/fp005/catalog.json"
                | "research/fp005/replay-expectations.json"
                | "reports/fp005/public_replay.json"
        )
    );
    let manifest = path.parent() == Some(std::path::Path::new("research/fp005/reconstructions"))
        && path.file_stem().and_then(|p| p.to_str()).is_some_and(|s| {
            !s.is_empty()
                && s.len() <= 80
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && path.extension() == Some(std::ffi::OsStr::new("json"));
    if !exact && !manifest {
        return Err("PublicPath");
    }
    let selected = checked_path_from(root, path)?;
    let meta = fs::symlink_metadata(&selected).map_err(|_| "PublicInput")?;
    if !meta.is_file() || meta.len() > 65536 {
        return Err("PublicInput");
    }
    let mut bytes = Vec::new();
    fs::File::open(&selected)
        .map_err(|_| "PublicInput")?
        .take(65537)
        .read_to_end(&mut bytes)
        .map_err(|_| "PublicInput")?;
    if bytes.len() > 65536 {
        return Err("PublicInput");
    }
    Ok(bytes)
}
fn read_repository_replay_public(path: &std::path::Path) -> Result<Vec<u8>, &'static str> {
    // Only the existing public allowlist is resolved from the compiled repository.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .ok_or("PublicPath")?;
    read_public_from(root, path)
}
pub fn local_demo_directory() -> Result<(), &'static str> {
    for dir in [".local", ".local/fp005"] {
        match fs::create_dir(dir) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(_) => return Err("Storage"),
        }
        checked_path(std::path::Path::new(dir))?;
        if !fs::symlink_metadata(dir).map_err(|_| "Storage")?.is_dir() {
            return Err("Storage");
        }
    }
    Ok(())
}
pub struct PublicScratch(PathBuf);
impl PublicScratch {
    pub fn new() -> Result<Self, &'static str> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        local_demo_directory()?;
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "Storage")?
            .as_nanos();
        let count = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = PathBuf::from(format!(
            ".local/fp005/check-{}-{epoch}-{count}",
            std::process::id()
        ));
        fs::create_dir(&path).map_err(|_| "Storage")?;
        Ok(Self(path))
    }
    pub fn db(&self) -> PathBuf {
        self.0.join("runs.db")
    }
}
impl Drop for PublicScratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
pub fn cache_from_store(store: &Store, config: &ReducerConfig) -> DrainResult<ProjectionCache> {
    let (genesis, program) = store
        .chain_binding()
        .map_err(|_| DrainError::Storage)?
        .ok_or(DrainError::Chain)?;
    if program != market_client::ID.to_bytes() {
        return Err(DrainError::Chain);
    }
    let projection = store
        .projection(config.source, config.fixture)
        .map_err(|_| DrainError::Storage)?
        .ok_or(DrainError::Context)?;
    let source =
        reducer::decode_projection(&projection, config).map_err(|_| DrainError::Context)?;
    let fault = store
        .source_fault(config.source, config.fixture)
        .map_err(|_| DrainError::Storage)?;
    // A marker-only latch cannot be presented as a healthy source projection.
    if fault.is_some() && source.fault.is_none() {
        return Err(DrainError::Context);
    }
    let floor = store.context_floor().map_err(|_| DrainError::Storage)?;
    let overlay = store
        .runtime_overlay(config.source, config.fixture)
        .map_err(|_| DrainError::Storage)?;
    let snapshot = match overlay {
        Some(overlay)
            if overlay.is_anchored_to(&projection)
                && overlay.source_fault == fault
                && overlay.basis.context_slot >= floor =>
        {
            let basis = overlay.basis;
            if basis.genesis != genesis
                || basis.program != program
                || digest_bytes(&basis.snapshot) != basis.snapshot_digest
            {
                return Err(DrainError::Chain);
            }
            let snapshot =
                planner::decode_snapshot(&basis.snapshot).map_err(|_| DrainError::Chain)?;
            if snapshot.context_slot != basis.context_slot {
                return Err(DrainError::Chain);
            }
            Some(snapshot)
        }
        // Source advancement, a new fault or another context floor invalidates
        // the old observation. Absence never means an absent on-chain market.
        _ => None,
    };
    let cache = ProjectionCache::new(
        &source,
        snapshot.as_ref(),
        CacheContext {
            genesis,
            program,
            slot_floor: floor,
            source_age_ms: None,
            stale: true,
        },
    )
    .map_err(|_| DrainError::Chain)?;
    Ok(cache)
}

struct LocalApiArgs {
    db: PathBuf,
    bind: std::net::SocketAddr,
    web_origin: String,
    public_config: PathBuf,
    public_genesis: PathBuf,
}
fn local_api_args(args: Vec<OsString>) -> DrainResult<LocalApiArgs> {
    if args.len() != 10 {
        return Err(DrainError::Arguments);
    }
    let mut fields = std::collections::BTreeMap::new();
    for pair in args.chunks_exact(2) {
        let name = pair[0].to_str().ok_or(DrainError::Arguments)?;
        if !matches!(
            name,
            "--db" | "--bind" | "--web-origin" | "--public-config" | "--public-genesis"
        ) || fields
            .insert(
                name.to_owned(),
                pair[1].to_str().ok_or(DrainError::Arguments)?,
            )
            .is_some()
        {
            return Err(DrainError::Arguments);
        }
    }
    if ![
        "--db",
        "--bind",
        "--web-origin",
        "--public-config",
        "--public-genesis",
    ]
    .into_iter()
    .all(|name| fields.contains_key(name))
    {
        return Err(DrainError::Arguments);
    }
    let db = PathBuf::from(fields["--db"]);
    let name = db
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(DrainError::Arguments)?;
    if db.parent() != Some(std::path::Path::new(".local/fp005"))
        || !name.ends_with(".db")
        || name.len() > 80
        || name.starts_with('.')
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        || fields["--public-config"] != ".local/fp005/public-config.json"
        || fields["--public-genesis"] != ".local/fp005/public-genesis.bin"
    {
        return Err(DrainError::Arguments);
    }
    let bind = LocalApi::validate_bind(fields["--bind"]).map_err(|_| DrainError::Arguments)?;
    if bind.port() == 0 || bind.to_string() != fields["--bind"] {
        return Err(DrainError::Arguments);
    }
    LocalApi::validate_web_origin(fields["--web-origin"]).map_err(|_| DrainError::Arguments)?;
    Ok(LocalApiArgs {
        db,
        bind,
        web_origin: fields["--web-origin"].to_owned(),
        public_config: fields["--public-config"].into(),
        public_genesis: fields["--public-genesis"].into(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct LocalPublicRoles {
    admin: String,
    creator_authority: String,
    resolver_authority: String,
    pauser_authority: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct LocalPublicProfile {
    schema_version: u16,
    rpc_url: String,
    expected_genesis_hash: String,
    program_address: String,
    config_address: String,
    mint_address: String,
    elf_sha256: String,
    elf_byte_length: u64,
    abi_sha256: String,
    roles: LocalPublicRoles,
    treasury_destination: String,
    referral_vault: String,
    #[serde(deserialize_with = "required_public_authority")]
    upgrade_authority: Option<String>,
}
fn required_public_authority<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(deserializer)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalRunInput {
    run_id: String,
    match_id: String,
    source_digest: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalPublicInput {
    schema_version: u16,
    profile: LocalPublicProfile,
    api_endpoint: String,
    native_profile_digest: String,
    run_selection: LocalRunInput,
    token_account: Option<String>,
}
struct LocalRunSelection {
    run_id: u64,
    match_id: String,
    source_digest: [u8; 32],
}
struct LocalBootstrap {
    origin: crate::indexer::origin_artifact::VerifiedPublicGenesis,
    profile: reconcile::LocalRehearsalProfile,
    selection: LocalRunSelection,
    catalog: crate::public_replay::Catalog,
    manifests: Vec<crate::public_replay::Manifest>,
}
struct LocalReplayInputs {
    catalog: crate::public_replay::Catalog,
    manifests: Vec<crate::public_replay::Manifest>,
}
fn local_replay_inputs(
    read: impl Fn(&std::path::Path) -> Result<Vec<u8>, &'static str>,
) -> DrainResult<LocalReplayInputs> {
    use crate::public_replay::{Catalog, Manifest};
    let catalog = Catalog::from_bytes(
        &read(std::path::Path::new("research/fp005/catalog.json"))
            .map_err(|_| DrainError::Context)?,
    )
    .map_err(|_| DrainError::Context)?;
    let mut manifests = Vec::with_capacity(catalog.items.len());
    for item in &catalog.items {
        let path = PathBuf::from("research/fp005").join(&item.manifest);
        manifests.push(
            Manifest::from_bytes(&read(&path).map_err(|_| DrainError::Context)?, item)
                .map_err(|_| DrainError::Context)?,
        );
    }
    Ok(LocalReplayInputs { catalog, manifests })
}
#[cfg(test)]
mod repository_replay_public_tests {
    use super::*;

    #[test]
    fn selected_replay_catalog_manifest_and_source_ignore_crate_working_directory() {
        let catalog_path = std::path::Path::new("research/fp005/catalog.json");
        let crate_directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(read_public_from(crate_directory, catalog_path).is_err());
        let catalog_bytes = read_repository_replay_public(catalog_path)
            .expect("PAIR_MAIN_FROZEN_PUBLIC_REPOSITORY_REQUIRED");
        assert_eq!(
            catalog_bytes.as_slice(),
            include_bytes!("../../../research/fp005/catalog.json").as_slice()
        );
        let replay = local_replay_inputs(read_repository_replay_public)
            .expect("PAIR_MAIN_FROZEN_PUBLIC_REPOSITORY_REQUIRED");
        let approved = crate::public_replay::ApprovedPublicArtifacts::repository().unwrap();
        assert_eq!(replay.catalog.items.len(), 1);
        assert_eq!(replay.manifests.len(), replay.catalog.items.len());
        for (item, manifest) in replay.catalog.items.iter().zip(&replay.manifests) {
            let selected = approved.manifest(&item.match_id).unwrap();
            assert_eq!(manifest.match_id, selected.match_id);
            assert_eq!(manifest.control_binding().unwrap(), selected.control_binding().unwrap());
            let path = PathBuf::from("research/fp005").join(&item.manifest);
            let bytes = read_repository_replay_public(&path).unwrap();
            assert_eq!(digest_bytes(&bytes), public_digest(&item.sha256).unwrap());
        }
    }

    #[test]
    fn repository_replay_reader_keeps_private_absolute_and_traversal_refusals() {
        for path in [
            ".env",
            ".local/keys/wallet.json",
            "/tmp/catalog.json",
            "research/fp005/../catalog.json",
            "research/fp005/reconstructions/_private.json",
            "research/fp005/reconstructions/private.env",
        ] {
            assert_eq!(read_repository_replay_public(std::path::Path::new(path)), Err("PublicPath"));
        }
    }
}
fn public_key(value: &str) -> DrainResult<[u8; 32]> {
    let bytes: [u8; 32] = bs58::decode(value)
        .into_vec()
        .map_err(|_| DrainError::Context)?
        .try_into()
        .map_err(|_| DrainError::Context)?;
    if bs58::encode(bytes).into_string() != value {
        return Err(DrainError::Context);
    }
    Ok(bytes)
}
fn public_digest(value: &str) -> DrainResult<[u8; 32]> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(DrainError::Context);
    }
    let mut result = [0; 32];
    for (index, byte) in result.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16)
            .map_err(|_| DrainError::Context)?;
    }
    Ok(result)
}
fn local_public_bindings(p: &LocalPublicProfile) -> DrainResult<reconcile::DemoProfileBindings> {
    use anchor_lang::{prelude::Pubkey, solana_program::bpf_loader_upgradeable};
    let program = public_key(&p.program_address)?;
    let bindings = reconcile::DemoProfileBindings {
        genesis: public_key(&p.expected_genesis_hash)?,
        program,
        config: public_key(&p.config_address)?,
        program_data: Pubkey::find_program_address(&[&program], &bpf_loader_upgradeable::ID)
            .0
            .to_bytes(),
        mint: public_key(&p.mint_address)?,
        referral_vault: public_key(&p.referral_vault)?,
        upgrade_authority: p.upgrade_authority.as_deref().map(public_key).transpose()?,
        elf_digest: public_digest(&p.elf_sha256)?,
        elf_byte_length: p.elf_byte_length,
        abi_digest: public_digest(&p.abi_sha256)?,
        roles: ExpectedRoles {
            admin: public_key(&p.roles.admin)?,
            creator: public_key(&p.roles.creator_authority)?,
            resolver: public_key(&p.roles.resolver_authority)?,
            pauser: public_key(&p.roles.pauser_authority)?,
            usdc_mint: public_key(&p.mint_address)?,
            rent_refund_to: public_key(&p.treasury_destination)?,
        },
    };
    Ok(bindings)
}

fn local_run_selection(
    r: LocalRunInput,
    catalog: &crate::public_replay::Catalog,
) -> DrainResult<LocalRunSelection> {
    let run_id = r.run_id.parse::<u64>().map_err(|_| DrainError::Context)?;
    if run_id == 0
        || run_id.to_string() != r.run_id
        || r.match_id.len() > 80
        || r.match_id.is_empty()
        || !r
            .match_id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(DrainError::Context);
    }
    let selection = LocalRunSelection {
        run_id,
        match_id: r.match_id,
        source_digest: public_digest(&r.source_digest)?,
    };
    let item = catalog
        .item(&selection.match_id)
        .map_err(|_| DrainError::Context)?;
    if public_digest(&item.sha256)? != selection.source_digest {
        return Err(DrainError::Context);
    }
    Ok(selection)
}

fn admit_local_bootstrap(
    args: &LocalApiArgs,
    config: &[u8],
    genesis: &[u8],
    replay: LocalReplayInputs,
) -> DrainResult<LocalBootstrap> {
    use anchor_lang::{prelude::Pubkey, solana_program::bpf_loader_upgradeable};
    use crate::{
        indexer::origin_artifact::verify_public_genesis,
        reconcile::{DemoProfileBindings, LocalRehearsalProfile, LocalRehearsalProfileBindings},
    };
    if config.len() > 65536 || genesis.len() > 4 * 1024 * 1024 {
        return Err(DrainError::Context);
    }
    let input: LocalPublicInput =
        serde_json::from_slice(config).map_err(|_| DrainError::Context)?;
    if input.schema_version != 1
        || input.profile.schema_version != 1
        || input.api_endpoint != format!("http://{}", args.bind)
    {
        return Err(DrainError::Context);
    }
    let p = input.profile;
    // Expected pins are configuration. Only the native decoder below supplies
    // the genesis-preload proof; Config/roles require later joint-bank admission.
    let bindings = local_public_bindings(&p)?;
    let program = bindings.program;
    if let Some(token) = input.token_account.as_deref() {
        public_key(token)?;
    }
    let proof = verify_public_genesis(
        genesis,
        digest_bytes(genesis),
        bindings.genesis,
        program,
        bindings.elf_digest,
    )
    .map_err(|_| DrainError::Chain)?;
    let profile = LocalRehearsalProfile::new(
        &p.rpc_url,
        LocalRehearsalProfileBindings {
            accounts: bindings,
            genesis_artifact_digest: digest_bytes(genesis),
        },
        &proof,
    )
    .map_err(|_| DrainError::Chain)?;
    if public_digest(&input.native_profile_digest)? != profile.digest() {
        return Err(DrainError::Chain);
    }
    let LocalReplayInputs { catalog, manifests } = replay;
    let selection = local_run_selection(input.run_selection, &catalog)?;
    Ok(LocalBootstrap {
        origin: proof,
        profile,
        selection,
        catalog,
        manifests,
    })
}

struct LocalOwnedApiArgs {
    configured: LocalApiArgs,
    intent: PathBuf,
}
enum LocalApiEntryArgs {
    Configured(LocalApiArgs),
    FreshOwned(LocalOwnedApiArgs),
}
fn local_api_entry_args(args: Vec<OsString>) -> DrainResult<LocalApiEntryArgs> {
    if args
        .iter()
        .any(|arg| arg == std::ffi::OsStr::new("--owned-intent"))
    {
        owned_local_api_args(args).map(LocalApiEntryArgs::FreshOwned)
    } else {
        local_api_args(args).map(LocalApiEntryArgs::Configured)
    }
}
fn owned_local_api_args(args: Vec<OsString>) -> DrainResult<LocalOwnedApiArgs> {
    if args.len() != 8 {
        return Err(DrainError::Arguments);
    }
    let mut fields = std::collections::BTreeMap::new();
    for pair in args.chunks_exact(2) {
        let name = pair[0].to_str().ok_or(DrainError::Arguments)?;
        if !matches!(name, "--db" | "--bind" | "--web-origin" | "--owned-intent")
            || fields
                .insert(name, pair[1].to_str().ok_or(DrainError::Arguments)?)
                .is_some()
        {
            return Err(DrainError::Arguments);
        }
    }
    if fields.len() != 4 || fields.get("--owned-intent") != Some(&".local/fp005/owned-intent.json")
    {
        return Err(DrainError::Arguments);
    }
    // Reuse exactly the old path, literal bind and web-origin admission. These
    // configured placeholders are parser inputs only and are never read here.
    let configured = local_api_args(
        [
            "--db",
            fields["--db"],
            "--bind",
            fields["--bind"],
            "--web-origin",
            fields["--web-origin"],
            "--public-config",
            ".local/fp005/public-config.json",
            "--public-genesis",
            ".local/fp005/public-genesis.bin",
        ]
        .into_iter()
        .map(OsString::from)
        .collect(),
    )?;
    Ok(LocalOwnedApiArgs {
        configured,
        intent: fields["--owned-intent"].into(),
    })
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct LocalOwnedPublicProfile {
    schema_version: u16,
    program_address: String,
    config_address: String,
    mint_address: String,
    elf_sha256: String,
    elf_byte_length: u64,
    abi_sha256: String,
    roles: LocalPublicRoles,
    treasury_destination: String,
    referral_vault: String,
    #[serde(deserialize_with = "required_public_authority")]
    upgrade_authority: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalOwnedIntent {
    schema_version: u16,
    profile: LocalOwnedPublicProfile,
    api_endpoint: String,
    run_selection: LocalRunInput,
}
struct LocalOwnedStartup {
    expected: LocalPublicProfile,
    selection: LocalRunSelection,
    replay: LocalReplayInputs,
}
fn admit_owned_intent(
    args: &LocalOwnedApiArgs,
    bytes: &[u8],
    replay: LocalReplayInputs,
) -> DrainResult<LocalOwnedStartup> {
    if bytes.len() > 65536 {
        return Err(DrainError::Context);
    }
    let input: LocalOwnedIntent = serde_json::from_slice(bytes).map_err(|_| DrainError::Context)?;
    if input.schema_version != 1
        || input.profile.schema_version != 1
        || input.api_endpoint != format!("http://{}", args.configured.bind)
    {
        return Err(DrainError::Context);
    }
    let p = input.profile;
    // The sole launcher always preloads an upgradeable program. Missing/None
    // is refused, never rewritten into a silently assumed authority.
    public_key(p.upgrade_authority.as_deref().ok_or(DrainError::Context)?)?;
    let expected = LocalPublicProfile {
        schema_version: p.schema_version,
        rpc_url: String::new(),
        expected_genesis_hash: bs58::encode([0u8; 32]).into_string(),
        program_address: p.program_address,
        config_address: p.config_address,
        mint_address: p.mint_address,
        elf_sha256: p.elf_sha256,
        elf_byte_length: p.elf_byte_length,
        abi_sha256: p.abi_sha256,
        roles: p.roles,
        treasury_destination: p.treasury_destination,
        referral_vault: p.referral_vault,
        upgrade_authority: p.upgrade_authority,
    };
    let pins = local_public_bindings(&expected)?;
    if pins.program != market_client::ID.to_bytes()
        || pins.abi_digest != crate::indexer::run::abi_digest()
        || pins.elf_byte_length == 0
    {
        return Err(DrainError::Chain);
    }
    let selection = local_run_selection(input.run_selection, &replay.catalog)?;
    Ok(LocalOwnedStartup {
        expected,
        selection,
        replay,
    })
}
fn admit_owned_native_profile(
    mut startup: LocalOwnedStartup,
    endpoint: &str,
    genesis_hash: [u8; 32],
    genesis: &[u8],
) -> DrainResult<LocalBootstrap> {
    use crate::{
        indexer::origin_artifact::verify_public_genesis,
        reconcile::{LocalRehearsalProfile, LocalRehearsalProfileBindings},
    };
    startup.expected.rpc_url = endpoint.to_owned();
    startup.expected.expected_genesis_hash = bs58::encode(genesis_hash).into_string();
    let bindings = local_public_bindings(&startup.expected)?;
    let origin = verify_public_genesis(
        genesis,
        digest_bytes(genesis),
        bindings.genesis,
        bindings.program,
        bindings.elf_digest,
    )
    .map_err(|_| DrainError::Chain)?;
    if origin.ticks_per_slot() != 64 {
        return Err(DrainError::Chain);
    }
    let profile = LocalRehearsalProfile::new(
        endpoint,
        LocalRehearsalProfileBindings {
            accounts: bindings,
            genesis_artifact_digest: digest_bytes(genesis),
        },
        &origin,
    )
    .map_err(DrainError::Reconciliation)?;
    Ok(LocalBootstrap {
        origin,
        profile,
        selection: startup.selection,
        catalog: startup.replay.catalog,
        manifests: startup.replay.manifests,
    })
}

// Open only the fixed public-input directory, retaining each parent descriptor
// while refusing symlinks. The root is internal: production always supplies cwd.
fn local_public_parent(root: &std::path::Path) -> DrainResult<fs::File> {
    use std::os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::OpenOptionsExt,
    };
    let mut parent = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(root)
        .map_err(|_| DrainError::Context)?;
    for name in [".local", "fp005"] {
        let name = std::ffi::CString::new(name).map_err(|_| DrainError::Context)?;
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(DrainError::Context);
        }
        parent = unsafe { fs::File::from_raw_fd(fd) };
    }
    Ok(parent)
}
fn read_local_input(
    root: &std::path::Path,
    path: &std::path::Path,
    max: usize,
) -> DrainResult<Vec<u8>> {
    use std::os::fd::{AsRawFd, FromRawFd};
    if !matches!(
        path.to_str(),
        Some(
            ".local/fp005/public-config.json"
                | ".local/fp005/public-genesis.bin"
                | ".local/fp005/owned-intent.json"
        )
    ) {
        return Err(DrainError::Context);
    }
    let parent = local_public_parent(root)?;
    let name = std::ffi::CString::new(
        path.file_name()
            .and_then(|name| name.to_str())
            .ok_or(DrainError::Context)?,
    )
    .map_err(|_| DrainError::Context)?;
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
        )
    };
    if fd < 0 {
        return Err(DrainError::Context);
    }
    let file = unsafe { fs::File::from_raw_fd(fd) };
    let meta = file.metadata().map_err(|_| DrainError::Context)?;
    if !meta.is_file() || meta.len() > max as u64 {
        return Err(DrainError::Context);
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| DrainError::Context)?;
    if bytes.len() > max {
        return Err(DrainError::Context);
    }
    Ok(bytes)
}

// BEGIN FP005 MAIN STARTUP DATA.
// This include owns Main lifecycle/setup signing only. Common supplies the
// opaque N2B consumer in its own lexical scope; no buyer byte oracle is added.
#[cfg(test)]
macro_rules! fp005_original_user_signer {
    () => {};
}
#[cfg(test)]
#[path = "../../local-harness/tests/common/fp005_native_setup.rs"]
mod owned_main_native_setup;

// Caller-local public DATA only. These fields grant no admission capability.
#[cfg(test)]
#[derive(Clone)]
struct OwnedMainStartupData {
    endpoint: String,
    genesis: [u8; 32],
    first_path: PathBuf,
    first_sha256: String,
    first_bytes: u64,
    native_profile_digest: [u8; 32],
    bindings: reconcile::DemoProfileBindings,
    child_pid: u32,
    ledger_root: PathBuf,
    setup_started: std::time::Instant,
    setup_utc: std::time::SystemTime,
}
// END FP005 MAIN STARTUP DATA.

// BEGIN FP005 MAIN SETUP JOIN.
#[cfg(test)]
fn finish_owned_main_setup_retained<'scope,T>(
    awaited: DrainResult<T>,
    setup: Option<std::thread::ScopedJoinHandle<'scope, DrainResult<()>>>,
) -> DrainResult<T> {
    // Join on both paths: an apparently admitted Config cannot hide a failed
    // initializer, and a failed strict wait cannot abandon its scoped worker.
    let joined = match setup {
        Some(handle) => handle
            .join()
            .map_err(|_| DrainError::Chain)
            .and_then(|result| result),
        None => Ok(()),
    };
    let retained=awaited?;
    joined?;
    Ok(retained)
}
#[cfg(test)]
fn finish_owned_main_setup<'scope>(awaited:DrainResult<()>,
    setup:Option<std::thread::ScopedJoinHandle<'scope,DrainResult<()>>>) ->DrainResult<()> {
    finish_owned_main_setup_retained(awaited,setup)
}
#[cfg(test)]
#[derive(Default)]
struct MainTestCounts {
    full_ticks: u64,
    installs: u64,
    install_refusals: u64,
}
// END FP005 MAIN SETUP JOIN.

#[cfg(test)]
pub(crate) struct ClosedRootBirth { _private: () }
struct OwnedLocalApiRuntime {
    #[cfg(test)]
    setup_original:Option<crate::local_run::OwnedOriginalDemoContext>,
    #[cfg(test)]
    root_birth:Option<std::sync::Arc<ClosedRootBirth>>,
    #[cfg(test)]
    root_sequence:u64,
    #[cfg(test)]
    root_pending:Option<crate::store::ClosedRootAdvanceReservation>,
    #[cfg(test)]
    root_late_probe:Option<(crate::local_run::OwnedOriginalDemoSnapshot,crate::reconcile::ReconcileRequest)>,
    history: Option<crate::store::SameRunOriginalHistory>,
    expected_index: crate::indexer::store::IndexBinding,
    // History drops before its native owner; the enclosing Runner drops first.
    owner: crate::local_run::ClosedOwnedRun,
}
struct LocalApiServer {
    api: LocalApi,
    runner: crate::indexer::run::Runner,
    indexer_health: serde_json::Value,
    next_tick: std::time::Instant,
    failures: u32,
    bootstrap: LocalBootstrap,
    manifest: crate::public_replay::Manifest,
    owned: Option<OwnedLocalApiRuntime>,
    #[cfg(test)] selected:Option<SelectedMainRuntime>,
    #[cfg(test)]
    main_test_counts: MainTestCounts,
}
fn local_profile_context(
    runner: &crate::indexer::run::Runner,
    profile: &reconcile::LocalRehearsalProfile,
) -> DrainResult<reconcile::AdmittedDemoContext> {
    let floor = runner
        .store()
        .context_floor()
        .map_err(|_| DrainError::Storage)?
        .max(
            runner
                .store()
                .index_snapshot()
                .map_err(|_| DrainError::Storage)?
                .watermark,
        );
    reconcile::read_demo_context(&runner.rpc_client(), profile, 0, floor)
        .map_err(DrainError::Reconciliation)
}
impl LocalApiServer {
    fn refresh_cache(&mut self) -> DrainResult<()> {
        let selection = &self.bootstrap.selection;
        let Some(run) = self
            .runner
            .store()
            .demo_run(selection.run_id)
            .map_err(|_| DrainError::Storage)?
        else {
            return Ok(());
        };
        let p = &self.bootstrap.profile;
        let b = p.bindings();
        if run.match_id != selection.match_id
            || run.source_digest != selection.source_digest
            || run.profile_digest != p.digest()
            || run.genesis != b.genesis
            || run.program != b.program
            || run.operator != b.roles.admin
        {
            return Err(DrainError::Chain);
        }
        let Some(desired) = run.desired else {
            if run.cursor != 0 || run.projection_digest.is_some() {
                return Err(DrainError::Context);
            }
            return Ok(());
        };
        let config = self.manifest.config(run.fixture);
        let projection = self
            .runner
            .store()
            .projection(7, run.fixture)
            .map_err(|_| DrainError::Storage)?
            .ok_or(DrainError::Context)?;
        if desired.config != config
            || desired.cursor != run.cursor
            || projection.cursor.seq != run.cursor
            || Some(projection.digest) != run.projection_digest
            || reducer::decode_projection(&projection, &config).map_err(|_| DrainError::Context)?
                != desired
        {
            return Err(DrainError::Context);
        }
        self.api
            .replace_cache(cache_from_store(self.runner.store(), &config)?);
        self.api
            .replace_indexer_health(&self.indexer_health)
            .map_err(|_| DrainError::Chain)?;
        Ok(())
    }
    fn serve_ready(&mut self) -> DrainResult<bool> {
        #[cfg(test)] if self.selected.is_some() {return self.serve_ready_selected();}
        if self.owned.is_some() {
            return self.serve_ready_owned();
        }
        if std::time::Instant::now() >= self.next_tick {
            self.indexer_health = match local_profile_context(&self.runner, &self.bootstrap.profile)
            {
                Ok(_) => self
                    .runner
                    .tick_api(&mut self.api)
                    .map_err(|_| DrainError::Chain)?,
                Err(DrainError::Reconciliation(reconcile::ReconcileError::Rpc)) => {
                    self.api.clear_financial_model();
                    let report = self
                        .runner
                        .stalled_health()
                        .map_err(|_| DrainError::Storage)?;
                    self.api
                        .replace_indexer_health(&report)
                        .map_err(|_| DrainError::Chain)?;
                    report
                }
                Err(error) => {
                    self.api.clear_financial_model();
                    return Err(error);
                }
            };
            self.failures = if self.indexer_health["stalled"] == true {
                self.failures.saturating_add(1)
            } else {
                0
            };
            let delay = 1000u64
                .saturating_mul(1 << self.failures.saturating_sub(1).min(10))
                .min(30_000);
            self.next_tick = std::time::Instant::now() + std::time::Duration::from_millis(delay);
        }
        let handled = self
            .api
            .serve_ready_with_store(self.runner.store_mut())
            .map_err(|_| DrainError::Chain)?;
        if handled {
            self.refresh_cache()?;
        }
        Ok(handled)
    }
}
fn compose_local_api(
    args: &LocalApiArgs,
    root: &std::path::Path,
    replay: LocalReplayInputs,
) -> DrainResult<LocalApiServer> {
    use crate::api::RpcDemoObservationSource;
    let config = read_local_input(root, &args.public_config, 65536)?;
    let genesis = read_local_input(root, &args.public_genesis, 4 * 1024 * 1024)?;
    let bootstrap = admit_local_bootstrap(args, &config, &genesis, replay)?;
    let _parent = local_public_parent(root)?;
    let db = root.join(&args.db);
    let existing = match fs::symlink_metadata(&db) {
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        _ => return Err(DrainError::Storage),
    };
    let mut store = Store::open(&db).map_err(|_| DrainError::Storage)?;
    // An existing unbound journal cannot be silently adopted as an empty one.
    if existing
        && store
            .chain_binding()
            .map_err(|_| DrainError::Storage)?
            .is_none()
    {
        return Err(DrainError::Chain);
    }
    let b = bootstrap.profile.bindings();
    store
        .bind_chain(b.genesis, b.program)
        .map_err(|_| DrainError::Chain)?;
    // Same social namespace step as `serve`: public profiles and share cards
    // read it; the protected run image excludes its keys.
    store.migrate_social().map_err(|_| DrainError::Storage)?;
    let manifest = bootstrap
        .manifests
        .iter()
        .find(|manifest| manifest.match_id == bootstrap.selection.match_id)
        .cloned()
        .ok_or(DrainError::Context)?;
    let origin_manifest = crate::indexer::history::OriginManifest {
        version: 1,
        genesis: b.genesis,
        program: b.program,
        usdc_mint: b.mint,
        abi_digest: b.abi_digest,
        origin_slot: 0,
        origin_signature: None,
        proof: crate::indexer::history::OriginProof::ControlledLocalGenesisArtifact {
            elf_digest: bootstrap.origin.elf_digest(),
            genesis_config_digest: bootstrap.origin.genesis_config_digest(),
            initial_census_digest: bootstrap.origin.initial_census_digest(),
            public_genesis: crate::indexer::history::PublicGenesisArtifact {
                path: fs::canonicalize(root)
                    .map_err(|_| DrainError::Context)?
                    .join(&args.public_genesis),
                raw_sha256: digest_bytes(&genesis),
                byte_length: genesis.len() as u64,
            },
        },
    };
    let runner = crate::indexer::run::Runner::from_store(
        bootstrap.profile.endpoint(),
        store,
        origin_manifest,
    )
    .map_err(|_| DrainError::Chain)?;
    local_profile_context(&runner, &bootstrap.profile)?;
    let rpc = runner.rpc_client();
    let indexer_health = serde_json::json!({
        "schema_version":1,"read_only":true,"cache":true,"source_age_ms":null,
        "freshness":"unknown","chain_status":"unknown","finalized_current":false,
        "mode":"local-rehearsal","label":"reconstruction","readiness":"awaiting_configured_run",
    });
    let api = LocalApi::bind_indexer_with_store(
        &args.bind.to_string(),
        &indexer_health,
        &args.web_origin,
        runner.store(),
    )
    .map_err(|_| DrainError::Chain)?
    .with_demo_control(
        bootstrap.catalog.clone(),
        bootstrap.manifests.clone(),
        bootstrap.profile.clone(),
        std::sync::Arc::new(RpcDemoObservationSource::new(rpc, 0)),
        PlannerPolicy {
            admission_window_slots: 50,
        },
    )
    .map_err(|_| DrainError::Chain)?;
    let mut server = LocalApiServer {
        api,
        runner,
        indexer_health,
        next_tick: std::time::Instant::now(),
        failures: 0,
        bootstrap,
        manifest,
        owned: None,
        #[cfg(test)] selected:None,
        #[cfg(test)]
        main_test_counts: MainTestCounts::default(),
    };
    server.refresh_cache()?;
    Ok(server)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OwnedSetupState {
    MissingConfig,
    ContextPresent,
}
fn owned_setup_state(
    snapshot: &crate::rpc::AccountSnapshot,
) -> DrainResult<OwnedSetupState> {
    if snapshot.accounts.len() != 5
        || snapshot.accounts[0].is_none()
        || snapshot.accounts[1].is_none()
    {
        return Err(DrainError::Chain);
    }
    Ok(if snapshot.accounts[2].is_none() {
        OwnedSetupState::MissingConfig
    } else {
        OwnedSetupState::ContextPresent
    })
}
const OWNED_NATIVE_SETUP_LIMIT: std::time::Duration = std::time::Duration::from_secs(180);

fn owned_setup_remaining(
    monotonic: std::time::Duration,
    wall: std::time::Duration,
) -> DrainResult<std::time::Duration> {
    let limit = OWNED_NATIVE_SETUP_LIMIT;
    let elapsed = monotonic.max(wall);
    if monotonic.abs_diff(wall) > std::time::Duration::from_secs(1) || elapsed >= limit {
        return Err(DrainError::Context);
    }
    Ok(limit.saturating_sub(elapsed))
}
fn await_owned_native_setup(
    owner: &mut crate::local_run::ClosedOwnedRun,
    rpc: &crate::rpc::RpcClient,
    profile: &reconcile::LocalRehearsalProfile,
    started: std::time::Instant,
    utc: std::time::SystemTime,
) -> DrainResult<crate::local_run::OwnedOriginalDemoContext> {
    loop {
        owned_setup_remaining(
            started.elapsed(),
            std::time::SystemTime::now()
                .duration_since(utc)
                .map_err(|_| DrainError::Context)?,
        )?;
        // Presence is a waiting condition only. This DTO never admits roles,
        // Clock, a history root or current/FULL and never reaches a writer.
        owner
            .public_genesis_bytes()
            .map_err(|_| DrainError::Chain)?;
        if rpc.genesis_hash().map_err(|_| DrainError::Chain)? != profile.bindings().genesis {
            return Err(DrainError::Chain);
        }
        let presence = rpc
            .multiple_accounts(&profile.account_keys(), 0)
            .map_err(|_| DrainError::Chain)?;
        let state = owned_setup_state(&presence)?;
        let remaining = owned_setup_remaining(
            started.elapsed(),
            std::time::SystemTime::now()
                .duration_since(utc)
                .map_err(|_| DrainError::Context)?,
        )?;
        match state {
            OwnedSetupState::MissingConfig => {
                std::thread::sleep(remaining.min(std::time::Duration::from_millis(250)))
            }
            OwnedSetupState::ContextPresent => {
                let context = owner
                    .observe_original_demo_context(profile, 0, presence.context_slot)
                    .map_err(|_| DrainError::Chain)?;
                owner
                    .validate_original_demo_context(profile, &context)
                    .map_err(|_| DrainError::Chain)?;
                owned_setup_remaining(
                    started.elapsed(),
                    std::time::SystemTime::now()
                        .duration_since(utc)
                        .map_err(|_| DrainError::Context)?,
                )?;
                return Ok(context);
            }
        }
    }
}
fn reserve_owned_database(root: &std::path::Path, path: &std::path::Path) -> DrainResult<fs::File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    if path.parent() != Some(std::path::Path::new(".local/fp005")) {
        return Err(DrainError::Storage);
    }
    let parent = local_public_parent(root)?;
    let name = std::ffi::CString::new(
        path.file_name()
            .and_then(|name| name.to_str())
            .ok_or(DrainError::Storage)?,
    )
    .map_err(|_| DrainError::Storage)?;
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDWR | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600,
        )
    };
    if fd < 0 {
        return Err(DrainError::Storage);
    }
    Ok(unsafe { fs::File::from_raw_fd(fd) })
}
#[cfg(test)]
struct SelectedMainRuntime {
    selected:crate::store::SelectedMainAdvance,index:crate::indexer::store::IndexBinding,
    publish:Box<dyn FnMut(crate::store::SelectedMainCommit)->crate::store::DemoControlResult<()>>,
}
#[cfg(all(test,any(target_os="macos",target_os="linux")))]
pub(crate) use owned_main_genuine_controls::root_fresh_child_session::SelectedMainLease;
#[cfg(all(test,not(any(target_os="macos",target_os="linux"))))]
pub(crate) struct SelectedMainLease {_private:()}
#[cfg(all(test,not(any(target_os="macos",target_os="linux"))))]
impl SelectedMainLease {
    pub(crate) fn spend(self,_sequence:u64)->crate::store::DemoControlResult<()> {Err(crate::store::DemoControlError::Unavailable)}
}
impl LocalApiServer {
    #[cfg(test)]
    fn serve_ready_selected(&mut self)->DrainResult<bool> {
        let selected=self.selected.as_mut().ok_or(DrainError::Context)?;
        self.api.serve_ready_with_selected_main(self.runner.store_mut(),&mut selected.selected,&self.bootstrap.profile,
            &selected.index,crate::api::OwnedDemoRunSelection {run_id:self.bootstrap.selection.run_id,
                match_id:&self.bootstrap.selection.match_id,source_digest:self.bootstrap.selection.source_digest},
            selected.publish.as_mut()).map_err(|_|DrainError::Chain)
    }
}
// One existing LocalApiServer assembler is shared by fresh native Main and
// the private continuing Main. Selected adds no validator/ClosedOwnedRun owner.
fn prepare_owned_local_main_api(args:&LocalApiArgs,bootstrap:&LocalBootstrap,runner:&crate::indexer::run::Runner,planner_policy:PlannerPolicy)
    ->DrainResult<(LocalApi,crate::public_replay::Manifest,serde_json::Value)> {
    use crate::api::RpcDemoObservationSource;
    let manifest=bootstrap.manifests.iter().find(|m|m.match_id==bootstrap.selection.match_id).cloned().ok_or(DrainError::Context)?;
    let indexer_health=serde_json::json!({"schema_version":1,"read_only":true,"cache":true,
        "source_age_ms":null,"freshness":"unknown","chain_status":"unknown","finalized_current":false,
        "mode":"local-rehearsal","label":"reconstruction","readiness":"awaiting_owned_start"});
    let api=LocalApi::bind_indexer_with_store(&args.bind.to_string(),&indexer_health,&args.web_origin,runner.store())
        .map_err(|_|DrainError::Chain)?.with_demo_control(bootstrap.catalog.clone(),bootstrap.manifests.clone(),bootstrap.profile.clone(),
            std::sync::Arc::new(RpcDemoObservationSource::new(runner.rpc_client(),0)),planner_policy)
        .map_err(|_|DrainError::Chain)?;
    Ok((api,manifest,indexer_health))
}
fn assemble_owned_local_main(args:&LocalApiArgs,bootstrap:LocalBootstrap,runner:crate::indexer::run::Runner,planner_policy:PlannerPolicy,
    owned:Option<OwnedLocalApiRuntime>,#[cfg(test)] selected:Option<SelectedMainRuntime>)->DrainResult<LocalApiServer> {
    let (api,manifest,indexer_health)=prepare_owned_local_main_api(args,&bootstrap,&runner,planner_policy)?;
    Ok(LocalApiServer {api,runner,indexer_health,next_tick:std::time::Instant::now(),failures:0,bootstrap,manifest,owned,
        #[cfg(test)] selected,
        #[cfg(test)] main_test_counts:MainTestCounts::default()})
}
#[cfg(test)]
fn close_owned_runtime(owned:OwnedLocalApiRuntime,api_address:Option<std::net::SocketAddr>)->DrainResult<OwnedMainCloseData> {
        let OwnedLocalApiRuntime {
            history,
            expected_index: _,
            mut owner,
            setup_original,root_birth,root_sequence:_,root_pending,root_late_probe,
        } = owned;
        drop(root_pending);drop(root_late_probe);drop(setup_original);drop(root_birth);
        drop(history);
        let child_pid = owner.child_pid();
        let ledger_root = owner.directory().to_path_buf();
        let rpc_address = owner
            .url()
            .strip_prefix("http://")
            .and_then(|value| value.strip_suffix('/'))
            .and_then(|value| value.parse::<std::net::SocketAddr>().ok());
        let observer_probes_closed = owner.close_observer_probes().is_ok();
        let stop_retained_returned_ok = observer_probes_closed && owner.stop_retained().is_ok();
        let group_receipt = owner.closed_group_receipt_for_test();
        let registered_pgid = group_receipt.map(|(pid, _, _)| pid);
        let exit_status = group_receipt.map(|(_, status, _)| status.to_string());
        let registered_group_absent = group_receipt.is_some();
        let group_query_helpers_closed = group_receipt.is_some_and(|(_, _, closed)| closed);
        drop(owner);
        let api_endpoint_refused = api_address.is_some_and(|address| {
            std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(1))
                .is_err()
        });
        let rpc_endpoint_refused = rpc_address.is_some_and(|address| {
            std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(1))
                .is_err()
        });
        let ledger_root_gone = !ledger_root.exists();
        Ok(OwnedMainCloseData {
            child_pid,
            ledger_root,
            observer_probes_closed,
            stop_retained_returned_ok,
            registered_pgid,
            exit_status,
            registered_group_absent,
            group_query_helpers_closed,
            api_endpoint_refused,
            rpc_endpoint_refused,
            ledger_root_gone,
        })
}
fn compose_owned_local_api<'scope>(
    args: &LocalOwnedApiArgs,
    root: &std::path::Path,
    replay: LocalReplayInputs,
    #[cfg(test)] setup: Option<
        &mut dyn FnMut(
            OwnedMainStartupData,
        )
            -> DrainResult<std::thread::ScopedJoinHandle<'scope, DrainResult<()>>>,
    >,
) -> DrainResult<LocalApiServer> {
    use crate::{api::RpcDemoObservationSource, local_run::ValidatorProcess};
    use std::os::unix::fs::MetadataExt;
    let bytes = read_local_input(root, &args.intent, 65536)?;
    let startup = admit_owned_intent(args, &bytes, replay)?;
    // A fresh owner cannot inherit an old database, even when its public pins
    // happen to match. A failed launch leaves this reserved empty path for audit.
    let reserved = reserve_owned_database(root, &args.configured.db)?;
    let admin = startup.expected.roles.admin.clone();
    let authority = startup
        .expected
        .upgrade_authority
        .clone()
        .ok_or(DrainError::Context)?;
    let mut owner = ValidatorProcess::start_fp005_closed_owned_run_profile64(&admin, &authority, |url| {
        LoopbackRpc::new(url, RpcLimits::default())
            .is_ok_and(|rpc| rpc.genesis_hash().is_ok() && rpc.slot(1).is_ok())
    })
    .map_err(|_| DrainError::Chain)?;
    let genesis = owner
        .public_genesis_bytes()
        .map_err(|_| DrainError::Chain)?;
    let native_genesis = LoopbackRpc::new(owner.url(), RpcLimits::default())
        .map_err(|_| DrainError::Chain)?
        .genesis_hash()
        .map_err(|_| DrainError::Chain)?;
    let bootstrap = admit_owned_native_profile(startup, owner.url(), native_genesis, &genesis)?;
    let public = owner.public_genesis().map_err(|_| DrainError::Chain)?;
    let b = bootstrap.profile.bindings();
    let origin_manifest = crate::indexer::history::OriginManifest {
        version: 1,
        genesis: b.genesis,
        program: b.program,
        usdc_mint: b.mint,
        abi_digest: b.abi_digest,
        origin_slot: 0,
        origin_signature: None,
        proof: crate::indexer::history::OriginProof::ControlledLocalGenesisArtifact {
            elf_digest: bootstrap.origin.elf_digest(),
            genesis_config_digest: bootstrap.origin.genesis_config_digest(),
            initial_census_digest: bootstrap.origin.initial_census_digest(),
            public_genesis: crate::indexer::history::PublicGenesisArtifact {
                path: public.path.clone(),
                raw_sha256: digest_bytes(&genesis),
                byte_length: genesis.len() as u64,
            },
        },
    };
    // Both fields below come from this launcher/decoder, not the intent file.
    let announcement = serde_json::json!({"schema":"flashpoint.owned-local-startup/v1",
        "mode":"local-rehearsal","label":"reconstruction","readiness":"awaiting_native_setup",
        "rpc_endpoint":bootstrap.profile.endpoint(),"api_endpoint":format!("http://{}",args.configured.bind),
        "genesis":bs58::encode(b.genesis).into_string(),
        "native_profile_digest":crate::replay::hex_digest(bootstrap.profile.digest()),
        "first_artifact_sha256":public.sha256,"first_artifact_bytes":public.byte_length,
        "first_artifact_path":public.path,"run_id":bootstrap.selection.run_id.to_string(),
        "ticks_per_slot":bootstrap.origin.ticks_per_slot(),
        "full":false,"current":false});
    println!("{announcement}");
    std::io::Write::flush(&mut std::io::stdout()).map_err(|_| DrainError::Storage)?;
    let setup_started = std::time::Instant::now();
    let setup_utc = std::time::SystemTime::now();
    #[cfg(test)]
    let pending_setup = match setup {
        Some(hook) => Some(hook(OwnedMainStartupData {
            endpoint: bootstrap.profile.endpoint().to_owned(),
            genesis: b.genesis,
            first_path: public.path.clone(),
            first_sha256: public.sha256.clone(),
            first_bytes: public.byte_length,
            native_profile_digest: bootstrap.profile.digest(),
            bindings: b.clone(),
            child_pid: owner.child_pid(),
            ledger_root: owner.directory().to_path_buf(),
            setup_started,
            setup_utc,
        })?),
        None => None,
    };
    let setup_rpc = LoopbackRpc::new(
        bootstrap.profile.endpoint(),
        RpcLimits {
            max_body_bytes: 8_388_608,
            max_account_data_bytes: 1_048_576,
            ..RpcLimits::default()
        },
    )
    .map_err(|_| DrainError::Chain)?
    .into_client();
    // Native Config/mint/roles and the actual held listener must admit before
    // chain/index SQL initialization, not merely before a business command.
    let awaited = await_owned_native_setup(
        &mut owner,
        &setup_rpc,
        &bootstrap.profile,
        setup_started,
        setup_utc,
    );
    #[cfg(test)]
    let setup_original=finish_owned_main_setup_retained(awaited, pending_setup)?;
    #[cfg(not(test))]
    let _setup_original=awaited?;
    let db = root.join(&args.configured.db);
    let before = reserved.metadata().map_err(|_| DrainError::Storage)?;
    let path_meta = fs::symlink_metadata(&db).map_err(|_| DrainError::Storage)?;
    if !before.is_file()
        || before.len() != 0
        || !path_meta.is_file()
        || path_meta.file_type().is_symlink()
        || before.dev() != path_meta.dev()
        || before.ino() != path_meta.ino()
    {
        return Err(DrainError::Storage);
    }
    let mut store = Store::open(&db).map_err(|_| DrainError::Storage)?;
    store
        .bind_chain(b.genesis, b.program)
        .map_err(|_| DrainError::Chain)?;
    store.migrate_social().map_err(|_| DrainError::Storage)?;
    let runner = crate::indexer::run::Runner::from_store(
        bootstrap.profile.endpoint(),
        store,
        origin_manifest,
    )
    .map_err(|_| DrainError::Chain)?;
    let after = fs::symlink_metadata(&db).map_err(|_| DrainError::Storage)?;
    if before.dev() != after.dev() || before.ino() != after.ino() {
        return Err(DrainError::Storage);
    }
    drop(reserved);
    let expected_index = runner
        .store()
        .index_snapshot()
        .map_err(|_| DrainError::Storage)?
        .binding
        .ok_or(DrainError::Chain)?;
    let owned=Some(OwnedLocalApiRuntime {
        #[cfg(test)] setup_original:Some(setup_original),
        #[cfg(test)] root_birth:None,
        #[cfg(test)] root_sequence:0,
        #[cfg(test)] root_pending:None,
        #[cfg(test)] root_late_probe:None,
        history:None,expected_index,owner,
    });
    assemble_owned_local_main(&args.configured,bootstrap,runner,PlannerPolicy{admission_window_slots:20},owned,#[cfg(test)] None)
}

impl LocalApiServer {
    fn serve_ready_owned(&mut self) -> DrainResult<bool> {
        let runtime=self.owned.as_mut().ok_or(DrainError::Chain)?;
        serve_retained_owned_local_main(&mut self.api,&mut self.runner,&mut self.next_tick,
            &self.bootstrap,crate::api::OwnedLocalDemoHistory::Single(&mut runtime.history),
            &mut runtime.owner,&runtime.expected_index,true,
            #[cfg(test)] &mut self.main_test_counts)
    }
}

// BEGIN FP005 PERSISTENT RETAINED PAIR MAIN.
// The Single Main and Pair Main share this one indexing/HTTP service body.
// All arguments are borrows of already held runtime owners, not DATA issuers.
// Fixed diagnostic labels only; nested IO text is never rendered.
#[derive(Clone,Copy)]
enum RetainedMainIoStage {NativeStatus,ApiAccept}
fn retained_main_io_refusal(stage:RetainedMainIoStage,error:&std::io::Error)->String {
    let stage=match stage {RetainedMainIoStage::NativeStatus=>"native-status",RetainedMainIoStage::ApiAccept=>"api-accept"};
    format!("FP005_PAIR_MAIN_REFUSAL stage={stage} class=Io({:?})",error.kind())
}

fn serve_retained_owned_local_main(api:&mut LocalApi,runner:&mut crate::indexer::run::Runner,
    next_tick:&mut std::time::Instant,bootstrap:&LocalBootstrap,
    mut history:crate::api::OwnedLocalDemoHistory<'_>,owner:&mut crate::local_run::ClosedOwnedRun,
    expected_index:&crate::indexer::store::IndexBinding,allow_idle_index:bool,
    #[cfg(test)] counts:&mut MainTestCounts)->DrainResult<bool> {
    use crate::indexer::run::OwnedIndexTick;
    #[cfg(test)]
    struct Fp005MainElapsed {started:std::time::Instant,stage:&'static str,emit:bool}
    #[cfg(test)]
    impl Drop for Fp005MainElapsed {
        fn drop(&mut self) {
            if !self.emit { return; }
            let _=std::io::Write::write_fmt(&mut std::io::stderr().lock(),
                format_args!("FP005_ELAPSED STAGE={} ELAPSED_MS={}\n",
                    self.stage,self.started.elapsed().as_millis()));
        }
    }
    // Preserve the SAME holder refusal before accepting any request.
    let native_stopped=owner.retained_native_stopped().map_err(|error|{
        let _=std::io::Write::write_fmt(&mut std::io::stderr().lock(),format_args!("{}\n",retained_main_io_refusal(RetainedMainIoStage::NativeStatus,&error)));
        DrainError::Chain})?;
    let had_history=history.is_started();
    // Reborrow the original slot/cohort so an empty accept leaves the SAME
    // history available to the idle index tick below.
    let ready_history=match &mut history {
        crate::api::OwnedLocalDemoHistory::Single(slot)=>crate::api::OwnedLocalDemoHistory::Single(&mut **slot),
        crate::api::OwnedLocalDemoHistory::Pair(pair)=>crate::api::OwnedLocalDemoHistory::Pair(&mut **pair),
    };
    #[cfg(test)] let mut _fp005_http_elapsed=Fp005MainElapsed {started:std::time::Instant::now(),stage:"MAIN_HTTP_CALL",emit:true};
    let (handled,has_history)=api.serve_ready_with_retained_owned_demo(runner.store_mut(),ready_history,owner,&bootstrap.profile,
        expected_index,crate::api::OwnedDemoRunSelection {run_id:bootstrap.selection.run_id,
            match_id:&bootstrap.selection.match_id,source_digest:bootstrap.selection.source_digest},0)
        .map_err(|error|{
            let _=std::io::Write::write_fmt(&mut std::io::stderr().lock(),format_args!("{}\n",retained_main_io_refusal(RetainedMainIoStage::ApiAccept,&error)));
            DrainError::Chain})?;
    #[cfg(test)] {if !handled {_fp005_http_elapsed.emit=false;}}
    #[cfg(test)] drop(_fp005_http_elapsed);
    if handled {
        // Single Start replaces its None slot through the existing protected owner.
        // Schedule immediately only when the original None -> Single transition
        // occurs. A Pair can never become Single or reset its fixed native timing.
        if had_history!=has_history {*next_tick=std::time::Instant::now();}
        return Ok(true);
    }
    // Requests arriving after this empty accept may still wait for the idle
    // tick. This ordering does not impose a bound on native index work.
    // A proved SAME terminal holder cannot produce another index tick. Keep
    // its listener/view for the unchanged API owner to refuse stale reads.
    if allow_idle_index && !native_stopped && std::time::Instant::now()>=*next_tick {
        let lapsed=api.owned_read_view_lapsed();
        let mut retained=None;
        let result=if history.is_started() {
            #[cfg(test)] let _fp005_unsigned_elapsed=Fp005MainElapsed {started:std::time::Instant::now(),stage:"MAIN_DUE_UNSIGNED_CLASSIFICATION",emit:true};
            let mut borrowed=history.borrow().map_err(|_|{
                let _=std::io::Write::write_fmt(&mut std::io::stderr().lock(),format_args!("FP005_PAIR_MAIN_REFUSAL stage=history-borrow phase=index class=Context\n"));
                DrainError::Context})?;
            // Start/Advance/preparation alone do not activate the collector.
            // The retained Signed FIRST is sticky; terminal jobs never stop it.
            let collector=runner.store_mut().owned_history_collector_scheduled(&mut borrowed,&bootstrap.profile)
                .map_err(|_|{
                    let _=std::io::Write::write_fmt(&mut std::io::stderr().lock(),format_args!("FP005_PAIR_MAIN_REFUSAL stage=collector-scheduled class=Chain\n"));
                    DrainError::Chain})?
                && runner.store_mut().owned_history_collector_activated(&mut borrowed,owner,&bootstrap.profile)
                    .map_err(|_|{
                        let _=std::io::Write::write_fmt(&mut std::io::stderr().lock(),format_args!("FP005_PAIR_MAIN_REFUSAL stage=collector-activated class=Chain\n"));
                        DrainError::Chain})?;
            #[cfg(test)] drop(_fp005_unsigned_elapsed);
            let action=idle_owned_read_action(collector,lapsed);
            match action {
                // Nothing mutates SQL here; every read still refreshes and
                // checks the installed view in its own custody pair.
                IdleOwnedReadAction::KeepView=>Ok(None),
                IdleOwnedReadAction::CollectorTick|IdleOwnedReadAction::RebuildLapsedView=>{
                    retained=Some(api.begin_owned_read_refresh().map_err(|_|DrainError::Chain)?);
                    #[cfg(feature = "fp005-custody-controls")]
                    if action==IdleOwnedReadAction::CollectorTick {api.signal_owned_idle_probe();}
                    let tick=runner.tick_owned_history(&mut borrowed,owner,&bootstrap.profile);
                    #[cfg(feature = "fp005-custody-controls")]
                    api.finish_owned_idle_probe();
                    tick.map(Some)
                },
            }
        } else {Ok(None)};
        match result {
            Ok(Some(OwnedIndexTick::Full(full)))=>{
                #[cfg(test)] {counts.full_ticks+=1;}
                let mut borrowed=history.borrow().map_err(|_|{
                    let _=std::io::Write::write_fmt(&mut std::io::stderr().lock(),format_args!("FP005_PAIR_MAIN_REFUSAL stage=history-borrow phase=install class=Context\n"));
                    DrainError::Context})?;
                let retained=retained.take().ok_or(DrainError::Chain)?;
                match api.install_owned_public_read_view_after_refresh(full,runner.store_mut(),&mut borrowed,owner,&bootstrap.profile,retained) {
                    Ok(())=>{#[cfg(test)] {counts.installs+=1;}},
                    Err(error)=>{
                        #[cfg(test)] {counts.install_refusals+=1;}
                        if matches!(error,crate::api::ApiError::FinancialIntegrity) {api.clear_integrity_financial_model();}
                        else {api.clear_financial_model();}
                    },
                }
            },
            Ok(Some(OwnedIndexTick::Incomplete {..}))|Ok(None)=>{},
            Err(crate::indexer::run::RunError::Rpc)=>{
                // A confirmed write may temporarily outrun the finalized floor.
                // Keep financial reads unavailable and let the existing next
                // tick collect fresh proofs, as the ordinary Runner does.
                api.clear_financial_model();
            },
            Err(error)=>{
                // RunError is a closed enum with no nested body.
                let _=std::io::Write::write_fmt(&mut std::io::stderr().lock(),format_args!("FP005_PAIR_MAIN_REFUSAL stage=index-tick class={error:?}\n"));
                if matches!(error,crate::indexer::run::RunError::FinancialIntegrity) {api.clear_integrity_financial_model();}
                else {api.clear_financial_model();}
                return Err(DrainError::Chain);
            },
        }
        *next_tick=std::time::Instant::now()+std::time::Duration::from_secs(1);
    }
    Ok(false)
}
// Idle Main tick over a started owned history (FP-058 step 4). Only the
// active collector and the rebuild of a withdrawn view tick the index (and so
// withdraw first); otherwise the installed view stays and browser polls before
// the first buy keep reading it, each through its own refresh and custody pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IdleOwnedReadAction { CollectorTick, RebuildLapsedView, KeepView }
fn idle_owned_read_action(collector:bool,view_lapsed:bool)->IdleOwnedReadAction {
    if collector {IdleOwnedReadAction::CollectorTick}
    else if view_lapsed {IdleOwnedReadAction::RebuildLapsedView}
    else {IdleOwnedReadAction::KeepView}
}
#[cfg(test)]
mod idle_owned_read_action_tests {
    use super::*;
    #[test]
    fn inactive_collector_keeps_installed_view_and_rebuilds_lapsed_one() {
        assert_eq!(idle_owned_read_action(false,false),IdleOwnedReadAction::KeepView,"IDLE_TICK_MUST_NOT_WITHDRAW_VIEW");
        assert_eq!(idle_owned_read_action(false,true),IdleOwnedReadAction::RebuildLapsedView);
        assert_eq!(idle_owned_read_action(true,false),IdleOwnedReadAction::CollectorTick);
        assert_eq!(idle_owned_read_action(true,true),IdleOwnedReadAction::CollectorTick);
    }
}
struct RetainedPairRuntime {
    history:crate::store::FixedPairStartCohort,
    expected_index:crate::indexer::store::IndexBinding,
    owner:crate::local_run::ClosedOwnedRun,
}
/// A genuine Main assembly held by Root for the complete pair lifetime.
/// No child SQL attachment, Single substitution, Original adoption or second
/// validator is performed. It retains the SAME Runner/Store and native owner.
pub struct RetainedPairLocalMain {
    server:Option<LocalApiServer>,
    runtime:Option<RetainedPairRuntime>,
    web_origin:String,
    failed_restart:Option<RetainedPairFailedRestart>,
}
enum RetainedPairFailedRestartHold {
    Store(crate::store::RetainedPairStoreRestartError),
    Runner {runner:crate::indexer::run::Runner,history:crate::store::FixedPairStartCohort},
}
struct RetainedPairFailedRestart {owner:crate::local_run::ClosedOwnedRun,held:RetainedPairFailedRestartHold}
/// Issued only after this exact Main listener is dropped and its endpoint
/// actually refuses. The consuming return keeps the same Store incarnation.
pub struct RetainedPairMainParts {
    runner:crate::indexer::run::Runner,history:crate::store::FixedPairStartCohort,
    owner:crate::local_run::ClosedOwnedRun,profile:reconcile::LocalRehearsalProfile,
    listener:RetainedPairListenerClosed,
}
pub struct RetainedPairListenerClosed {address:std::net::SocketAddr,store_path:PathBuf,primary_run:u64}
impl RetainedPairListenerClosed {
    pub fn public_receipt(&self)->serde_json::Value {
        serde_json::json!({"schema":"fp005.retained-pair-listener-close/v1",
            "api_address":self.address.to_string(),"store_path":self.store_path,
            "primary_run":self.primary_run.to_string(),"listener_closed":true})
    }
}
pub struct RetainedPairMainCloseData {
    pub child_pid:u32,pub ledger_root:PathBuf,pub api_address:std::net::SocketAddr,
    pub native_stop_completed:bool,pub api_endpoint_refused:bool,
    pub rpc_endpoint_refused:bool,pub ledger_root_gone:bool,
}
impl RetainedPairMainParts {
    pub fn listener_address(&self)->std::net::SocketAddr {self.listener.address}
    pub fn listener_receipt(&self)->&RetainedPairListenerClosed {&self.listener}
    pub fn into_completion_parts(self)->(crate::indexer::run::Runner,crate::store::FixedPairStartCohort,
        crate::local_run::ClosedOwnedRun,reconcile::LocalRehearsalProfile,RetainedPairListenerClosed) {
        (self.runner,self.history,self.owner,self.profile,self.listener)
    }
    pub fn parts_mut(&mut self)->(&mut crate::indexer::run::Runner,&mut crate::store::FixedPairStartCohort,
        &mut crate::local_run::ClosedOwnedRun,&reconcile::LocalRehearsalProfile) {
        (&mut self.runner,&mut self.history,&mut self.owner,&self.profile)
    }
    /// A genuine keeper factory can continue the SAME holders. A failed launch
    /// must keep these holders with the caller; validate selection before move.
    pub fn validate_selection(&mut self,selected_run:u64)->DrainResult<()> {
        let selected=self.runner.store_mut().capture_owned_fixed_pair_member(&mut self.history,
            &mut self.owner,&self.profile,selected_run).map_err(|_|DrainError::Context)?;
        if selected.source_fault().is_some() {return Err(DrainError::Context);}Ok(())
    }
    pub fn into_owned(self)->(crate::indexer::run::Runner,crate::store::FixedPairStartCohort,
        crate::local_run::ClosedOwnedRun,reconcile::LocalRehearsalProfile) {
        (self.runner,self.history,self.owner,self.profile)
    }
    pub fn close(self)->DrainResult<RetainedPairMainCloseData> {
        let Self {runner,history,mut owner,profile:_,listener}=self;
        let child_pid=owner.child_pid();let ledger_root=owner.directory().to_path_buf();
        let rpc=owner.url().strip_prefix("http://").and_then(|s|s.strip_suffix('/'))
            .and_then(|s|s.parse::<std::net::SocketAddr>().ok()).ok_or(DrainError::Chain)?;
        drop(runner);drop(history);
        owner.close_observer_probes().map_err(|_|DrainError::Chain)?;
        owner.stop_retained().map_err(|_|DrainError::Chain)?;
        // stop_retained succeeds only after SAME actual native wait and the
        // registered group check. No PID-absence-only receipt is fabricated.
        drop(owner);
        let api_endpoint_refused=std::net::TcpStream::connect_timeout(&listener.address,std::time::Duration::from_secs(1)).is_err();
        let rpc_endpoint_refused=std::net::TcpStream::connect_timeout(&rpc,std::time::Duration::from_secs(1)).is_err();
        let ledger_root_gone=!ledger_root.exists();
        if !api_endpoint_refused || !rpc_endpoint_refused || !ledger_root_gone {return Err(DrainError::Chain);}
        Ok(RetainedPairMainCloseData {child_pid,ledger_root,api_address:listener.address,native_stop_completed:true,
            api_endpoint_refused,rpc_endpoint_refused,ledger_root_gone})
    }
}
// Closed public diagnostics only; this enum carries no runtime authority.
#[derive(Clone,Copy)]
enum RetainedPairMainValidationStage {
    Endpoints,HistoryCustody,RetainedHero,RetainedSelector,SelectedCapture,
    SelectedPrimary,IndexSnapshot,GenesisRead,GenesisVerify,OriginProfile,ReplayInputs,
}
#[cfg(test)]
impl RetainedPairMainValidationStage {
    fn public_label(self)->&'static str {
        match self {
            Self::Endpoints=>"endpoints",Self::HistoryCustody=>"history_custody",
            Self::RetainedHero=>"retained_hero",Self::RetainedSelector=>"retained_selector",
            Self::SelectedCapture=>"selected_capture",Self::SelectedPrimary=>"selected_primary",
            Self::IndexSnapshot=>"index_snapshot",Self::GenesisRead=>"genesis_read",
            Self::GenesisVerify=>"genesis_verify",Self::OriginProfile=>"origin_profile",
            Self::ReplayInputs=>"replay_inputs",
        }
    }
}
// Existing public assembly values; never serialized or used as a capability.
struct RetainedPairMainValidated {
    origin:crate::indexer::origin_artifact::VerifiedPublicGenesis,selection:LocalRunSelection,
    replay:LocalReplayInputs,expected_index:crate::indexer::store::IndexBinding,
}
fn checked_current_health_slot(health:&serde_json::Value,watermark:u64)->DrainResult<()> {
    let slot=health["context_slot"].as_str().and_then(|v|v.parse::<u64>().ok()).ok_or(DrainError::Chain)?;
    if slot<watermark || health["finalized_current"]!=true {return Err(DrainError::Chain);}
    Ok(())
}
#[cfg(test)]
mod current_health_slot_tests {
    use super::*;
    use crate::indexer::{accounting::{AccountingProjection,Availability},read_api::{FinancialReadModel,ReadQuery,ReadSnapshotCache}};
    use std::collections::BTreeMap;
    mod typed_projection { include!(concat!(env!("CARGO_MANIFEST_DIR"),"/tests/common/web_projection.rs")); }

    #[test]
    fn finalized_current_bank_can_follow_historical_financial_cut() {
        let (source,mut bank,mut context)=typed_projection::fixture();
        bank.context_slot=43;context.slot_floor=43;context.source_age_ms=Some(0);context.stale=false;
        let cache=ProjectionCache::new(&source,Some(&bank),context).unwrap();
        let health:serde_json::Value=serde_json::from_slice(cache.health_json()).unwrap();
        assert_eq!(health["finalized_current"],true);
        let financial=FinancialReadModel::from_projection(AccountingProjection {
            as_of:42,availability:Availability::Available,markets:BTreeMap::new(),positions:BTreeMap::new(),
            referrers:BTreeMap::new(),subjects:BTreeMap::new(),missing_prefix:BTreeMap::new(),analytics:Default::default(),
        },1_800_000_000).unwrap();
        let history=ReadSnapshotCache::default().query(&financial,&ReadQuery::history(),None,100).unwrap();
        assert_eq!(history["as_of"],"42");
        assert_eq!(health["context_slot"],"43");
        assert!(checked_current_health_slot(&health,42).is_ok());
    }
    #[test]
    fn stale_or_nonfinalized_current_bank_cannot_cover_history() {
        let (source,mut bank,mut context)=typed_projection::fixture();
        bank.context_slot=41;context.slot_floor=41;context.source_age_ms=Some(0);context.stale=false;
        let stale=ProjectionCache::new(&source,Some(&bank),context).unwrap();
        let health:serde_json::Value=serde_json::from_slice(stale.health_json()).unwrap();
        assert_eq!(health["finalized_current"],true);
        assert!(checked_current_health_slot(&health,42).is_err());
        context.source_age_ms=None;
        let unknown=ProjectionCache::new(&source,Some(&bank),context).unwrap();
        let health:serde_json::Value=serde_json::from_slice(unknown.health_json()).unwrap();
        assert!(checked_current_health_slot(&health,41).is_err());
    }
}
fn validate_retained_pair_main_parts(runner:&mut crate::indexer::run::Runner,
    history:&mut crate::store::FixedPairStartCohort,owner:&mut crate::local_run::ClosedOwnedRun,
    profile:&reconcile::LocalRehearsalProfile,bind:std::net::SocketAddr,selected_run:u64,
    stage:&mut RetainedPairMainValidationStage)->DrainResult<RetainedPairMainValidated> {
        use crate::store::OwnedDemoHistory;
        *stage=RetainedPairMainValidationStage::Endpoints;
        if !bind.ip().is_loopback() || bind.port()==0 || owner.url()!=profile.endpoint()
            || runner.rpc_client().endpoint()!=profile.endpoint() {return Err(DrainError::Context);}
        *stage=RetainedPairMainValidationStage::HistoryCustody;
        history.validate_history_custody(owner,profile).map_err(|_|DrainError::Chain)?;
        *stage=RetainedPairMainValidationStage::RetainedHero;
        let hero=history.retained_main_hero().map_err(|_|DrainError::Context)?;
        *stage=RetainedPairMainValidationStage::RetainedSelector;
        let selector=history.retained_main_selector(selected_run).map_err(|_|DrainError::Context)?;
        *stage=RetainedPairMainValidationStage::SelectedCapture;
        let selected=runner.store_mut().capture_owned_fixed_pair_member(history,owner,profile,selected_run)
            .map_err(|_|DrainError::Context)?;
        *stage=RetainedPairMainValidationStage::SelectedPrimary;
        if selected.source_fault().is_some() || selected_run!=hero.run_id {return Err(DrainError::Context);}
        *stage=RetainedPairMainValidationStage::IndexSnapshot;
        let expected_index=runner.store().index_snapshot().map_err(|_|DrainError::Storage)?.binding.ok_or(DrainError::Chain)?;
        *stage=RetainedPairMainValidationStage::GenesisRead;
        let public=owner.public_genesis_bytes().map_err(|_|DrainError::Chain)?;
        let b=profile.bindings();
        *stage=RetainedPairMainValidationStage::GenesisVerify;
        let origin=crate::indexer::origin_artifact::verify_public_genesis(&public,digest_bytes(&public),b.genesis,b.program,b.elf_digest)
            .map_err(|_|DrainError::Chain)?;
        *stage=RetainedPairMainValidationStage::OriginProfile;
        if origin.artifact_digest()!=profile.genesis_artifact_digest() || origin.ticks_per_slot()!=64 {
            return Err(DrainError::Context);
        }
        *stage=RetainedPairMainValidationStage::ReplayInputs;
        let replay=local_replay_inputs(read_repository_replay_public)?;
        Ok(RetainedPairMainValidated {origin,selection:LocalRunSelection {run_id:selector.run_id,
            match_id:selector.match_id,source_digest:selector.source_digest},replay,expected_index})
}
enum OwnedFullProgress<T> {Incomplete(&'static str),Full(T)}
enum OwnedFullWaitError<E> {Tick(E),Exhausted}
fn closed_owned_incomplete_reason(reason:&'static str)->Option<&'static str>{
    match reason {
        "native prefix incomplete"|"retained native outcomes incomplete"
        |"original whole joint census unavailable"|"retained native jobs pending"=>Some(reason),
        _=>None,
    }
}
fn await_owned_full<T,E>(until:Option<std::time::Instant>,max_attempts:u32,pause:std::time::Duration,
    mut tick:impl FnMut()->Result<OwnedFullProgress<T>,E>,
    mut on_incomplete:impl FnMut(u32,&'static str))->Result<T,OwnedFullWaitError<E>>{
    for attempt in 1..=max_attempts {
        if until.is_some_and(|end|std::time::Instant::now()>=end){return Err(OwnedFullWaitError::Exhausted);}
        match tick().map_err(OwnedFullWaitError::Tick)? {
            OwnedFullProgress::Full(full)=>{
                if until.is_some_and(|end|std::time::Instant::now()>=end){return Err(OwnedFullWaitError::Exhausted);}
                return Ok(full);
            },
            OwnedFullProgress::Incomplete(reason)=>{
                on_incomplete(attempt,reason);
                if attempt==max_attempts{return Err(OwnedFullWaitError::Exhausted);}
                let remaining=until.map(|end|end.saturating_duration_since(std::time::Instant::now()));
                if remaining.is_some_and(|time|time.is_zero()){return Err(OwnedFullWaitError::Exhausted);}
                if !pause.is_zero(){std::thread::sleep(remaining.map_or(pause,|time|pause.min(time)));}
            },
        }
    }
    Err(OwnedFullWaitError::Exhausted)
}
#[cfg(test)]
mod owned_full_wait_controls {
    use super::*;
    use std::{cell::Cell,rc::Rc,time::{Duration,Instant}};

    struct Held(Rc<Cell<bool>>);
    impl Drop for Held {fn drop(&mut self){self.0.set(false);}}

    #[test]
    fn incomplete_ticks_retain_refresh_and_withhold_claim_until_full() {
        let held=Rc::new(Cell::new(true));
        let retained=Held(held.clone());
        let mut ticks=0;
        let mut pending=0;
        let mut quote_calls=0;
        let full=await_owned_full(Some(Instant::now()+Duration::from_secs(1)),3,Duration::ZERO,||{
            assert!(held.get());
            assert_eq!(quote_calls,0);
            ticks+=1;
            if ticks<3 {Ok::<_,&'static str>(OwnedFullProgress::Incomplete("native prefix incomplete"))}
            else {Ok(OwnedFullProgress::Full("fresh FULL"))}
        },|_,reason|{
            assert_eq!(reason,"native prefix incomplete");
            assert!(held.get());
            pending+=1;
        });
        assert!(matches!(full,Ok("fresh FULL")));
        assert_eq!((ticks,pending),(3,2));
        quote_calls+=1;
        assert_eq!(quote_calls,1);
        drop(retained);
        assert!(!held.get());
    }

    #[test]
    fn persistent_incomplete_and_expired_deadline_fail_closed() {
        let mut ticks=0;
        let result=await_owned_full(Some(Instant::now()+Duration::from_secs(1)),3,Duration::ZERO,||{
            ticks+=1;
            Ok::<_,&'static str>(OwnedFullProgress::<()>::Incomplete("retained native jobs pending"))
        },|_,_|{});
        assert!(matches!(result,Err(OwnedFullWaitError::Exhausted)));
        assert_eq!(ticks,3);
        let expired=await_owned_full(Some(Instant::now()),120,Duration::ZERO,||{
            ticks+=1;
            Ok::<_,&'static str>(OwnedFullProgress::Full(()))
        },|_,_|{});
        assert!(matches!(expired,Err(OwnedFullWaitError::Exhausted)));
        assert_eq!(ticks,3);
        let late_full=await_owned_full(Some(Instant::now()+Duration::from_millis(1)),120,Duration::ZERO,||{
            std::thread::sleep(Duration::from_millis(2));
            Ok::<_,&'static str>(OwnedFullProgress::Full(()))
        },|_,_|{});
        assert!(matches!(late_full,Err(OwnedFullWaitError::Exhausted)));
    }

    #[test]
    fn fatal_tick_and_unknown_incomplete_do_not_retry() {
        let mut ticks=0;
        let fatal=await_owned_full(Some(Instant::now()+Duration::from_secs(1)),120,Duration::ZERO,||{
            ticks+=1;
            Err::<OwnedFullProgress<()>,_>("integrity")
        },|_,_|panic!("fatal tick must not become pending"));
        assert!(matches!(fatal,Err(OwnedFullWaitError::Tick("integrity"))));
        assert_eq!(ticks,1);
        assert!(closed_owned_incomplete_reason("native prefix incomplete").is_some());
        assert!(closed_owned_incomplete_reason("retained native outcomes incomplete").is_some());
        assert!(closed_owned_incomplete_reason("original whole joint census unavailable").is_some());
        assert!(closed_owned_incomplete_reason("retained native jobs pending").is_some());
        assert!(closed_owned_incomplete_reason("unclassified").is_none());
    }
}
impl RetainedPairLocalMain {
    pub fn from_parts(mut runner:crate::indexer::run::Runner,mut history:crate::store::FixedPairStartCohort,
        mut owner:crate::local_run::ClosedOwnedRun,profile:reconcile::LocalRehearsalProfile,
        bind:std::net::SocketAddr,web_origin:String,selected_run:u64)->DrainResult<Self> {
        let mut stage=RetainedPairMainValidationStage::Endpoints;
        let validated=validate_retained_pair_main_parts(&mut runner,&mut history,&mut owner,&profile,bind,selected_run,&mut stage)?;
        let expected_index=validated.expected_index;
        let bootstrap=LocalBootstrap {origin:validated.origin,profile,selection:validated.selection,
            catalog:validated.replay.catalog,manifests:validated.replay.manifests};
        // Paths are inert here: the actual Runner is already held and assembly
        // neither opens Store nor launches a process nor reads these arguments.
        let retained_web_origin=web_origin.clone();
        let args=LocalApiArgs {db:PathBuf::new(),bind,web_origin,public_config:PathBuf::new(),public_genesis:PathBuf::new()};
        let planner_policy=history.retained_main_planner_policy(selected_run).map_err(|_|DrainError::Context)?;
        // The validated pair Store gets the same social namespace step as the
        // composed local Mains; the held run image excludes these keys.
        runner.store_mut().migrate_social().map_err(|_|DrainError::Storage)?;
        let server=assemble_owned_local_main(&args,bootstrap,runner,planner_policy,None,#[cfg(test)] None)?;
        Ok(Self {server:Some(server),runtime:Some(RetainedPairRuntime {history,expected_index,owner}),
            web_origin:retained_web_origin,failed_restart:None})
    }
    pub fn address(&self)->DrainResult<std::net::SocketAddr> {
        self.server.as_ref().ok_or(DrainError::Context)?.api.local_addr().map_err(|_|DrainError::Chain)
    }
    /// Copy only bounded public DATA from SAME held native Originals. It never
    /// signs, opens SQL, grants a source capability or persists a second intent.
    pub fn stage_public_user_preparation(&mut self,draft:&crate::api::PublicUserPreparation,
        original:&crate::local_run::OwnedOriginalUserAccounts,lifetime:&crate::local_run::OwnedOriginalUserLifetime)->DrainResult<()> {
        let server=self.server.as_mut().ok_or(DrainError::Context)?;
        let runtime=self.runtime.as_mut().ok_or(DrainError::Context)?;
        server.api.stage_public_user_preparation(draft,original,lifetime,server.runner.store_mut(),
            &mut runtime.history,&mut runtime.owner,&server.bootstrap.profile).map_err(|status|{
                eprintln!("FP005_PUBLIC_PREPARATION_REFUSAL HTTP_STATUS={status} MINIMUM_SLOT={} ORIGINAL_SLOT={} ORIGINAL_HEIGHT={}",
                    original.original().min_context_slot(),original.original().snapshot().context_slot,lifetime.height().height());
                DrainError::Context
            })
    }
    pub fn clear_public_user_preparation(&mut self)->DrainResult<()> {
        self.server.as_ref().ok_or(DrainError::Context)?.api.clear_public_user_preparation();Ok(())
    }
    #[cfg(feature = "fp005-custody-controls")]
    pub fn arm_normal_idle_probe(&mut self,signal:std::sync::mpsc::Sender<()>)
        ->DrainResult<()> {
        self.server.as_mut().ok_or(DrainError::Context)?.api.arm_owned_idle_probe(signal);Ok(())
    }
    #[cfg(feature = "fp005-custody-controls")]
    pub fn take_normal_tick_span(&mut self)->DrainResult<Option<(std::time::Instant,std::time::Instant)>> {
        Ok(self.server.as_mut().ok_or(DrainError::Context)?.api.take_owned_probe_tick_span())
    }
    #[cfg(feature = "fp005-custody-controls")]
    pub fn take_normal_accept_stamp(&mut self)->DrainResult<Option<(std::net::SocketAddr,std::time::Instant)>> {
        Ok(self.server.as_mut().ok_or(DrainError::Context)?.api.take_owned_probe_accept())
    }
    pub fn serve_ready(&mut self)->DrainResult<bool> {
        self.serve_ready_in(true)
    }
    /// Pump the SAME HTTP owner while a finite browser action is in flight.
    /// Native request validation is unchanged; the next idle turn still owns
    /// due index work. Waiting for a wallet must not start a long index tick.
    pub fn serve_ready_for_browser_action(&mut self)->DrainResult<bool> {
        self.serve_ready_in(false)
    }
    /// Publish the explicit Root collection through the SAME installed API.
    /// A historical FULL cut alone never activates a public/current read view.
    pub fn collect_owned_public_read_view(&mut self)->DrainResult<()> {
        self.collect_owned_public_read_view_with_limit(None)
    }
    /// After a finalized action, more than one owned history batch may be
    /// needed. Retain the SAME withdrawn refresh across Incomplete ticks; only
    /// a Full cut may install a public/current view before the caller's bound.
    pub fn collect_owned_public_read_view_until(&mut self,deadline:std::time::Instant)->DrainResult<()> {
        self.collect_owned_public_read_view_with_limit(Some(deadline))
    }
    fn collect_owned_public_read_view_with_limit(&mut self,deadline:Option<std::time::Instant>)->DrainResult<()> {
        use crate::indexer::run::OwnedIndexTick;
        let server=self.server.as_mut().ok_or(DrainError::Context)?;
        let runtime=self.runtime.as_mut().ok_or(DrainError::Context)?;
        let retained=server.api.begin_owned_read_refresh().map_err(|_|DrainError::Chain)?;
        let until=deadline.map(|end|end.min(std::time::Instant::now()+std::time::Duration::from_secs(60)));
        let attempts=if deadline.is_some(){120}else{1};
        let pause=if deadline.is_some(){std::time::Duration::from_millis(200)}else{std::time::Duration::ZERO};
        let full=await_owned_full(until,attempts,pause,||{
            let tick=server.runner.tick_owned_history(&mut runtime.history,&mut runtime.owner,&server.bootstrap.profile)
                .map_err(|error|{
                    if matches!(error,crate::indexer::run::RunError::FinancialIntegrity) {server.api.clear_integrity_financial_model();}
                    eprintln!("FP005_OWNED_CURRENT_VIEW_REFUSAL STAGE=tick CLASS={error:?}");DrainError::Chain
                })?;
            match tick {
                OwnedIndexTick::Full(full)=>Ok(OwnedFullProgress::Full(full)),
                OwnedIndexTick::Incomplete{reason}=>{
                    let reason=closed_owned_incomplete_reason(reason).ok_or_else(||{
                        eprintln!("FP005_OWNED_CURRENT_VIEW_REFUSAL STAGE=tick-incomplete REASON=unknown");
                        DrainError::Chain
                    })?;
                    Ok(OwnedFullProgress::Incomplete(reason))
                },
            }
        },|attempt,reason|{
            eprintln!("FP005_OWNED_CURRENT_VIEW_INCOMPLETE ATTEMPT={attempt} REASON={reason}");
        }).map_err(|error|match error {
            OwnedFullWaitError::Tick(error)=>error,
            OwnedFullWaitError::Exhausted=>{
                eprintln!("FP005_OWNED_CURRENT_VIEW_REFUSAL STAGE=tick-incomplete CLASS=Exhausted");
                DrainError::Chain
            },
        })?;
        server.api.install_owned_public_read_view_after_refresh(full,server.runner.store_mut(),&mut runtime.history,
            &mut runtime.owner,&server.bootstrap.profile,retained).map_err(|error|{
                let class=match error {crate::api::ApiError::Projection=>"Projection",crate::api::ApiError::Snapshot=>"Snapshot",
                    crate::api::ApiError::Binding=>"Binding",crate::api::ApiError::Coverage=>"Coverage",crate::api::ApiError::Bounds=>"Bounds",
                    crate::api::ApiError::Address=>"Address",crate::api::ApiError::FinancialIntegrity=>"Integrity",crate::api::ApiError::Io(_)=>"Io"};
                eprintln!("FP005_OWNED_CURRENT_VIEW_REFUSAL STAGE=install CLASS={class}");DrainError::Chain
            })
    }
    fn serve_ready_in(&mut self,allow_idle_index:bool)->DrainResult<bool> {
        let server=self.server.as_mut().ok_or(DrainError::Context)?;
        let runtime=self.runtime.as_mut().ok_or(DrainError::Context)?;
        serve_retained_owned_local_main(&mut server.api,&mut server.runner,&mut server.next_tick,&server.bootstrap,
            crate::api::OwnedLocalDemoHistory::Pair(&mut runtime.history),&mut runtime.owner,&runtime.expected_index,
            allow_idle_index,
            #[cfg(test)] &mut server.main_test_counts)
    }
    pub fn response(&mut self,request:&[u8])->DrainResult<Vec<u8>> {
        let server=self.server.as_mut().ok_or(DrainError::Context)?;
        let runtime=self.runtime.as_mut().ok_or(DrainError::Context)?;
        Ok(server.api.response_with_retained_owned_demo(request,server.runner.store_mut(),
            crate::api::OwnedLocalDemoHistory::Pair(&mut runtime.history),&mut runtime.owner,&server.bootstrap.profile,
            &runtime.expected_index,crate::api::OwnedDemoRunSelection {run_id:server.bootstrap.selection.run_id,
                match_id:&server.bootstrap.selection.match_id,source_digest:server.bootstrap.selection.source_digest},0))
    }
    /// Public DATA copied from the installed SAME Main view and Store. The
    /// caller still needs its actual TCP response; no authority is returned.
    pub fn current_read_data(&self,wallet:[u8;32])->DrainResult<serde_json::Value> {
        let server=self.server.as_ref().ok_or(DrainError::Context)?;
        let runtime=self.runtime.as_ref().ok_or(DrainError::Context)?;
        let snapshot=server.runner.store().index_snapshot().map_err(|_|DrainError::Storage)?;
        if snapshot.binding.as_ref()!=Some(&runtime.expected_index){return Err(DrainError::Chain);}
        let bodies=server.api.retained_current_read_data(wallet).map_err(|_|DrainError::Chain)?;
        checked_current_health_slot(&bodies["health"],snapshot.watermark)?;
        Ok(serde_json::json!({"schema":"fp005.retained-current-read-data/v1","class":"data-only",
            "native_child_pid":runtime.owner.child_pid(),"run_id":server.bootstrap.selection.run_id.to_string(),
            "profile_digest":crate::replay::hex_digest(server.bootstrap.profile.digest()),
            "elf_digest":crate::replay::hex_digest(server.bootstrap.profile.bindings().elf_digest),
            "genesis":bs58::encode(server.bootstrap.profile.bindings().genesis).into_string(),
            "program":bs58::encode(server.bootstrap.profile.bindings().program).into_string(),
            "wallet":bs58::encode(wallet).into_string(),"watermark":snapshot.watermark.to_string(),"bodies":bodies}))
    }
    /// Fresh existing Original Clock capture from this retained child without
    /// withdrawing/installing the held HTTP view or touching financial SQL.
    pub fn observe_retained_current_context(&mut self,minimum:u64)->DrainResult<serde_json::Value> {
        use base64::Engine as _;
        let server=self.server.as_ref().ok_or(DrainError::Context)?;
        let runtime=self.runtime.as_mut().ok_or(DrainError::Context)?;
        let original=runtime.owner.observe_original_demo_context(&server.bootstrap.profile,0,minimum).map_err(|_|DrainError::Chain)?;
        runtime.owner.validate_original_demo_context(&server.bootstrap.profile,&original).map_err(|_|DrainError::Chain)?;
        let raw=original.original();
        Ok(serde_json::json!({"schema":"fp005.retained-current-clock-data/v1","class":"data-only",
            "native_child_pid":runtime.owner.child_pid(),"profile_digest":crate::replay::hex_digest(server.bootstrap.profile.digest()),
            "context_slot":raw.context().context_slot().to_string(),"minimum_context_slot":minimum.to_string(),
            "request_base64":base64::engine::general_purpose::STANDARD.encode(raw.exchange().request_body()),
            "response_base64":base64::engine::general_purpose::STANDARD.encode(raw.exchange().response_body())}))
    }
    /// Close the SAME actual native holder while preserving the installed
    /// financial view and API listener. The subsequent real HTTP request must
    /// exercise its existing native revalidation, never a pre-cleared cache.
    /// Returned fields are observation DATA; the actual Child/receipt stay here.
    pub fn stop_retained_native_with_api_held(&mut self)->DrainResult<serde_json::Value> {
        let server=self.server.as_ref().ok_or(DrainError::Context)?;
        let runtime=self.runtime.as_mut().ok_or(DrainError::Context)?;
        let address=server.api.local_addr().map_err(|_|DrainError::Chain)?;
        runtime.owner.stop_retained().map_err(|_|DrainError::Chain)?;
        if !runtime.owner.retained_native_stopped().map_err(|_|DrainError::Chain)? {return Err(DrainError::Chain);}
        Ok(serde_json::json!({"schema":"fp005.retained-native-stop-data/v1","class":"data-only",
            "native_child_pid":runtime.owner.child_pid(),"profile_digest":crate::replay::hex_digest(server.bootstrap.profile.digest()),
            "api_address":address.to_string(),"native_stop_completed":true,"native_waited":true,
            "registered_group_closed":true,"observer_probes_closed":true,"api_listener_held":true}))
    }
    /// An exclusive loan of the SAME actual holders for Root's existing scoped
    /// fault/actor/read owners. Keep the historical FULL capability while the
    /// loan is held: read-only Original preparation must not erase it. No HTTP
    /// service can borrow Main until this loan ends; every subsequent public
    /// read refreshes and verifies SQL, native custody and census before serving,
    /// withdrawing the view on refusal. Retained comparison DATA is not a fresh
    /// read witness. This loan cannot install or renew a public view.
    pub fn parts_mut(&mut self)->DrainResult<(&mut crate::indexer::run::Runner,&mut crate::store::FixedPairStartCohort,
        &mut crate::local_run::ClosedOwnedRun,&reconcile::LocalRehearsalProfile)> {
        let server=self.server.as_mut().ok_or(DrainError::Context)?;
        let runtime=self.runtime.as_mut().ok_or(DrainError::Context)?;
        server.next_tick=std::time::Instant::now();
        Ok((&mut server.runner,&mut runtime.history,&mut runtime.owner,&server.bootstrap.profile))
    }
    /// Restart this SAME Root Main service and SQLite writer. The Root and its
    /// actual native child remain continuous; returned JSON is observation DATA.
    /// Any failure withdraws serving and retains real writer/native handles.
    pub fn restart_same_store(&mut self)->DrainResult<serde_json::Value> {
        if self.failed_restart.is_some() {return Err(DrainError::Storage);}
        let server=self.server.as_ref().ok_or(DrainError::Context)?;
        if server.owned.is_some() {return Err(DrainError::Context);}
        #[cfg(test)] if server.selected.is_some() {return Err(DrainError::Context);}
        let address=server.api.local_addr().map_err(|_|DrainError::Chain)?;
        let old_native_pid=self.runtime.as_ref().ok_or(DrainError::Context)?.owner.child_pid();
        let server=self.server.take().ok_or(DrainError::Context)?;
        let runtime=self.runtime.take().ok_or(DrainError::Context)?;
        let LocalApiServer {api,runner,bootstrap,indexer_health,manifest,owned,next_tick:_,failures:_,
            #[cfg(test)] selected,#[cfg(test)] main_test_counts:_}=server;
        let RetainedPairRuntime {history,expected_index,mut owner}=runtime;
        drop(api);drop(indexer_health);drop(manifest);drop(owned);
        #[cfg(test)] drop(selected);
        if std::net::TcpStream::connect_timeout(&address,std::time::Duration::from_secs(1)).is_ok() {
            self.failed_restart=Some(RetainedPairFailedRestart {owner,
                held:RetainedPairFailedRestartHold::Runner {runner,history}});
            return Err(DrainError::Chain);
        }
        let (runner,history,data)=match runner.restart_retained_pair(history,&mut owner,&bootstrap.profile) {
            Ok(value)=>value,Err(error)=>{
                self.failed_restart=Some(RetainedPairFailedRestart {owner,
                    held:RetainedPairFailedRestartHold::Store(error)});
                return Err(DrainError::Storage);
            },
        };
        let args=LocalApiArgs {db:PathBuf::new(),bind:address,web_origin:self.web_origin.clone(),
            public_config:PathBuf::new(),public_genesis:PathBuf::new()};
        let assembled=history.retained_main_planner_policy(bootstrap.selection.run_id).map_err(|_|DrainError::Context)
            .and_then(|planner|prepare_owned_local_main_api(&args,&bootstrap,&runner,planner));
        let (api,manifest,indexer_health)=match assembled {Ok(value)=>value,Err(error)=>{
            self.failed_restart=Some(RetainedPairFailedRestart {owner,
                held:RetainedPairFailedRestartHold::Runner {runner,history}});return Err(error);
        }};
        if owner.child_pid()!=old_native_pid {
            drop(api);self.failed_restart=Some(RetainedPairFailedRestart {owner,
                held:RetainedPairFailedRestartHold::Runner {runner,history}});return Err(DrainError::Chain);
        }
        self.server=Some(LocalApiServer {api,runner,indexer_health,next_tick:std::time::Instant::now(),
            failures:0,bootstrap,manifest,owned:None,
            #[cfg(test)] selected:None,#[cfg(test)] main_test_counts:MainTestCounts::default()});
        self.runtime=Some(RetainedPairRuntime {history,expected_index,owner});
        let mut result=data.data();
        result["listener_closed_before_reopen"]=serde_json::json!(true);
        result["same_listener_address"]=serde_json::json!(address.to_string());
        result["native_child_pid"]=serde_json::json!(old_native_pid);
        result["root_pid"]=serde_json::json!(std::process::id());
        Ok(result)
    }

    pub fn into_parts(mut self)->DrainResult<RetainedPairMainParts> {
        let server=self.server.take().ok_or(DrainError::Context)?;
        let runtime=self.runtime.take().ok_or(DrainError::Context)?;
        let LocalApiServer {api,runner,bootstrap,indexer_health,manifest,owned,next_tick:_,failures:_,
            #[cfg(test)] selected,#[cfg(test)] main_test_counts:_}=server;
        if owned.is_some() {return Err(DrainError::Context);}
        #[cfg(test)] drop(selected);
        let address=api.local_addr().map_err(|_|DrainError::Chain)?;
        let store_path=runner.store().retained_main_database_path().map_err(|_|DrainError::Storage)?;
        let primary_run=bootstrap.selection.run_id;
        drop(api);drop(indexer_health);drop(manifest);
        if std::net::TcpStream::connect_timeout(&address,std::time::Duration::from_secs(1)).is_ok() {
            return Err(DrainError::Chain);
        }
        Ok(RetainedPairMainParts {runner,history:runtime.history,owner:runtime.owner,
            profile:bootstrap.profile,listener:RetainedPairListenerClosed {address,store_path,primary_run}})
    }
    pub fn close(self)->DrainResult<RetainedPairMainCloseData> {self.into_parts()?.close()}
}
impl Drop for RetainedPairLocalMain {
    fn drop(&mut self) {
        // Insurance only; it does not issue a completion receipt. The explicit
        // into_parts/close path is required by the normal completion owner.
        drop(self.server.take());
        if let Some(mut runtime)=self.runtime.take() {
            drop(runtime.history);
            let _=runtime.owner.close_observer_probes();let _=runtime.owner.stop_retained();
        }
        if let Some(RetainedPairFailedRestart {mut owner,held})=self.failed_restart.take() {
            // Drop is insurance, never a successful restart/close receipt.
            // The error retained SAME returned Connection/lock/cohort until here.
            drop(held);let _=owner.close_observer_probes();let _=owner.stop_retained();
        }
    }
}
// END FP005 PERSISTENT RETAINED PAIR MAIN.

pub fn api_local_rehearsal(args: Vec<OsString>) -> DrainResult<()> {
    let args = local_api_entry_args(args)?;
    let replay = local_replay_inputs(read_repository_replay_public)?;
    let mut server = match args {
        LocalApiEntryArgs::Configured(args) => {
            compose_local_api(&args, std::path::Path::new("."), replay)?
        }
        LocalApiEntryArgs::FreshOwned(args) => {
            #[cfg(test)]
            let server = compose_owned_local_api(&args, std::path::Path::new("."), replay, None)?;
            #[cfg(not(test))]
            let server = compose_owned_local_api(&args, std::path::Path::new("."), replay)?;
            server
        }
    };
    println!(
        "keeper api local rehearsal reconstruction: {}",
        server.api.local_addr().map_err(|_| DrainError::Chain)?
    );
    std::io::Write::flush(&mut std::io::stdout()).map_err(|_| DrainError::Storage)?;
    loop {
        if !server.serve_ready()? {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}
// BEGIN FP005 MAIN NATIVE SETUP.
#[cfg(test)]
fn initialize_owned_main_native(
    data: OwnedMainStartupData,
    root: &std::path::Path,
    roles: &owned_main_native_setup::BootstrapRoles,
    mint: &solana_keypair::Keypair,
    buyer_token: &solana_keypair::Keypair,
) -> DrainResult<()> {
    use owned_main_native_setup::{
        canonical_token, native_setup_instructions, send_native, setup_rpc, NativeSetupAccounts,
        NativeSetupPhase,
    };
    use solana_signer::Signer;
    // Exact literal endpoint chosen by the held launcher; no caller RPC/default.
    let rpc = setup_rpc(&data.endpoint);
    if rpc.genesis_hash().map_err(|_| DrainError::Chain)? != data.genesis
        || data.bindings.roles != roles.expected(mint.pubkey())
        || data.bindings.upgrade_authority != Some(roles.admin.pubkey().to_bytes())
    {
        return Err(DrainError::Chain);
    }
    let deadline = data.setup_started + OWNED_NATIVE_SETUP_LIMIT;
    let remaining = || {
        owned_setup_remaining(
            data.setup_started.elapsed(),
            std::time::SystemTime::now()
                .duration_since(data.setup_utc)
                .map_err(|_| DrainError::Context)?,
        )
    };
    remaining()?;
    let keys = NativeSetupAccounts::from_roles(roles, mint.pubkey(), buyer_token.pubkey());
    let mint_rent = rpc
        .minimum_balance_for_rent_exemption(82)
        .map_err(|_| DrainError::Chain)?;
    let token_rent = rpc
        .minimum_balance_for_rent_exemption(165)
        .map_err(|_| DrainError::Chain)?;
    for phase in [
        NativeSetupPhase::FundRoles,
        NativeSetupPhase::CreateMint,
        NativeSetupPhase::CreateTokens,
        NativeSetupPhase::Issue,
    ] {
        remaining()?;
        let signers: Vec<&dyn Signer> = match phase {
            NativeSetupPhase::CreateMint => vec![mint],
            NativeSetupPhase::CreateTokens => vec![buyer_token, &roles.treasury],
            _ => Vec::new(),
        };
        let instructions = native_setup_instructions(phase, &keys, mint_rent, token_rent);
        // Shared send returns only after an actual finalized receipt.
        let _receipt = send_native(&rpc, &roles.admin, &signers, &instructions, deadline);
        remaining()?;
    }
    let (revoke, _public_codec_metadata) = canonical_token(
        root,
        "revoke",
        mint.pubkey(),
        roles.admin.pubkey(),
        buyer_token.pubkey(),
    );
    assert_eq!(revoke.data, vec![6, 0, 0]);
    remaining()?;
    let _finalized_revoke = send_native(&rpc, &roles.admin, &[], &[revoke], deadline);
    remaining()?;
    // Config is the sole presence trigger. It cannot be exposed before revoke.
    let init =
        native_setup_instructions(NativeSetupPhase::InitConfig, &keys, mint_rent, token_rent);
    let _finalized_config = send_native(&rpc, &roles.admin, &[], &init, deadline);
    remaining()?;
    Ok(())
}
// END FP005 MAIN NATIVE SETUP.

// BEGIN FP005 MAIN CONSUMING CLOSE.
#[cfg(test)]
#[derive(Clone)]
struct OwnedMainCloseData {
    child_pid: u32,
    ledger_root: PathBuf,
    observer_probes_closed: bool,
    stop_retained_returned_ok: bool,
    registered_pgid: Option<u32>,
    exit_status: Option<String>,
    registered_group_absent: bool,
    group_query_helpers_closed: bool,
    api_endpoint_refused: bool,
    rpc_endpoint_refused: bool,
    ledger_root_gone: bool,
}
#[cfg(test)]
impl LocalApiServer {
    fn close_owned_for_test(self) -> DrainResult<OwnedMainCloseData> {
        let LocalApiServer {
            api,
            runner,
            owned,
            indexer_health,
            next_tick: _,
            failures: _,
            bootstrap,
            manifest,
            main_test_counts: _,
            selected,
        } = self;
        drop(selected);
        let api_address = api.local_addr().ok();
        drop(api);
        drop(runner);
        drop(indexer_health);
        drop(bootstrap);
        drop(manifest);
        close_owned_runtime(owned.ok_or(DrainError::Chain)?,api_address)
    }
}
// END FP005 MAIN CONSUMING CLOSE.
#[cfg(test)]
mod local_api_tests {
    use super::*;
    use anchor_lang::{prelude::Pubkey, solana_program::bpf_loader_upgradeable};
    use crate::{
        indexer::{origin_artifact::verify_public_genesis, run::abi_digest},
        reconcile::{DemoProfileBindings, LocalRehearsalProfile, LocalRehearsalProfileBindings},
    };
    use serde_json::{json, Value};

    fn arguments(bind: &str) -> Vec<OsString> {
        [
            "--db",
            ".local/fp005/local-api-test.db",
            "--bind",
            bind,
            "--web-origin",
            "http://127.0.0.1:4173",
            "--public-config",
            ".local/fp005/public-config.json",
            "--public-genesis",
            ".local/fp005/public-genesis.bin",
        ]
        .into_iter()
        .map(OsString::from)
        .collect()
    }
    fn public_fixture(bind: &str) -> (Value, Vec<u8>, LocalRehearsalProfile) {
        public_fixture_for(bind, [1; 32])
    }
    fn public_fixture_for(bind: &str, admin: [u8; 32]) -> (Value, Vec<u8>, LocalRehearsalProfile) {
        public_fixture_at(bind, admin, "http://127.0.0.1:18999/", 128)
    }
    fn public_fixture_at(
        bind: &str,
        admin: [u8; 32],
        endpoint: &str,
        elf_len: usize,
    ) -> (Value, Vec<u8>, LocalRehearsalProfile) {
        let program = market_client::ID.to_bytes();
        let config = Pubkey::find_program_address(
            &[market_client::state::seeds::CONFIG],
            &market_client::ID,
        )
        .0
        .to_bytes();
        let referral = Pubkey::find_program_address(
            &[market_client::state::seeds::REFERRAL_VAULT],
            &market_client::ID,
        )
        .0
        .to_bytes();
        let pd = Pubkey::find_program_address(&[&program], &bpf_loader_upgradeable::ID)
            .0
            .to_bytes();
        let mut elf = vec![0; elf_len];
        elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        let mut genesis = solana_genesis_config::GenesisConfig::default();
        genesis.creation_time = 1_700_000_000;
        for (key, executable, data) in [
            (program, true, [2u32.to_le_bytes().as_slice(), &pd].concat()),
            (
                pd,
                false,
                [3u32.to_le_bytes().as_slice(), &[0; 41], &elf].concat(),
            ),
        ] {
            let row = genesis.accounts.entry(Pubkey::from(key)).or_default();
            row.owner = bpf_loader_upgradeable::ID;
            row.lamports = 1;
            row.executable = executable;
            row.data = data;
        }
        let bytes = bincode::serialize(&genesis).unwrap();
        let proof = verify_public_genesis(
            &bytes,
            digest_bytes(&bytes),
            genesis.hash().to_bytes(),
            program,
            digest_bytes(&elf),
        )
        .unwrap();
        let bindings = DemoProfileBindings {
            genesis: genesis.hash().to_bytes(),
            program,
            config,
            program_data: pd,
            mint: [5; 32],
            referral_vault: referral,
            upgrade_authority: None,
            elf_digest: digest_bytes(&elf),
            elf_byte_length: elf.len() as u64,
            abi_digest: abi_digest(),
            roles: ExpectedRoles {
                admin,
                creator: [2; 32],
                resolver: [3; 32],
                pauser: [4; 32],
                usdc_mint: [5; 32],
                rent_refund_to: [7; 32],
            },
        };
        let profile = LocalRehearsalProfile::new(
            endpoint,
            LocalRehearsalProfileBindings {
                accounts: bindings.clone(),
                genesis_artifact_digest: digest_bytes(&bytes),
            },
            &proof,
        )
        .unwrap();
        let key = |bytes: [u8; 32]| bs58::encode(bytes).into_string();
        let hex = crate::replay::hex_digest;
        let config = json!({
            "schema_version":1,
            "profile": {
                "schemaVersion":1,"rpcUrl":profile.endpoint(),
                "expectedGenesisHash":key(bindings.genesis),"programAddress":key(program),
                "configAddress":key(bindings.config),"mintAddress":key(bindings.mint),
                "elfSha256":hex(bindings.elf_digest),"elfByteLength":elf_len,
                "abiSha256":hex(bindings.abi_digest),
                "roles":{"admin":key(bindings.roles.admin),"creatorAuthority":key(bindings.roles.creator),
                    "resolverAuthority":key(bindings.roles.resolver),"pauserAuthority":key(bindings.roles.pauser)},
                "treasuryDestination":key(bindings.roles.rent_refund_to),
                "referralVault":key(bindings.referral_vault),"upgradeAuthority":null,
            },
            "api_endpoint":format!("http://{bind}"),"native_profile_digest":hex(profile.digest()),
            "run_selection":{"run_id":"1","match_id":"england-argentina-2026",
                "source_digest":"1793590b8a8462841f37b8e55dadcb58aa58696f8d700c3f870a213b8d8b2c89"},
        });
        (config, bytes, profile)
    }
    fn public_inputs(scratch: &PublicScratch, config: &Value, genesis: &[u8]) {
        fs::create_dir_all(scratch.0.join(".local/fp005")).unwrap();
        fs::write(
            scratch.0.join(".local/fp005/public-config.json"),
            serde_json::to_vec(config).unwrap(),
        )
        .unwrap();
        fs::write(scratch.0.join(".local/fp005/public-genesis.bin"), genesis).unwrap();
    }
    fn public_replay_inputs() -> LocalReplayInputs {
        local_replay_inputs(|path| match path.to_str() {
            Some("research/fp005/catalog.json") => {
                Ok(include_bytes!("../../../research/fp005/catalog.json").to_vec())
            }
            Some("research/fp005/reconstructions/england-argentina-2026.json") => {
                Ok(include_bytes!(
                    "../../../research/fp005/reconstructions/england-argentina-2026.json"
                )
                .to_vec())
            }
            _ => Err("PublicPath"),
        })
        .unwrap()
    }
    #[test]
    fn local_mode_arguments_refuse_ambient_and_private_paths_before_reads() {
        assert!(local_api_args(arguments("127.0.0.1:4174")).is_ok());
        assert!(local_api_args(arguments("[::1]:4174")).is_ok());
        for (index, value) in [
            (1, "/tmp/keeper.db"),
            (1, ".local/fp005/../wallet.db"),
            (1, ".local/fp005/.hidden.db"),
            (3, "127.0.0.1:0"),
            (3, "0.0.0.0:4174"),
            (3, "localhost:4174"),
            (3, "127.0.0.1:04174"),
            (5, "https://127.0.0.1:4173"),
            (5, "http://user@127.0.0.1:4173"),
            (7, ".env"),
            (7, ".local/fp005/wallet.json"),
            (9, ".local/fp005/keypair.json"),
        ] {
            let mut args = arguments("127.0.0.1:4174");
            args[index] = value.into();
            assert!(
                matches!(local_api_args(args), Err(DrainError::Arguments)),
                "{value}"
            );
        }
        let mut duplicate = arguments("127.0.0.1:4174");
        duplicate[8] = "--db".into();
        assert!(local_api_args(duplicate).is_err());
        let mut unknown = arguments("127.0.0.1:4174");
        unknown.extend(["--rpc".into(), "https://api.devnet.solana.com".into()]);
        assert!(local_api_args(unknown).is_err());
    }
    #[test]
    fn public_bootstrap_binds_native_genesis_and_all_closed_public_pins() {
        let args = local_api_args(arguments("127.0.0.1:4174")).unwrap();
        let (config, genesis, native) = public_fixture("127.0.0.1:4174");
        let _: LocalPublicInput = serde_json::from_value(config.clone()).unwrap();
        let profile = admit_local_bootstrap(
            &args,
            &serde_json::to_vec(&config).unwrap(),
            &genesis,
            public_replay_inputs(),
        )
        .unwrap()
        .profile;
        assert_eq!(profile.digest(), native.digest());
        let cases = [
            ("/schema_version", json!(2)),
            ("/profile/schemaVersion", json!(2)),
            ("/profile/rpcUrl", json!("https://api.devnet.solana.com")),
            (
                "/profile/expectedGenesisHash",
                json!(bs58::encode([9; 32]).into_string()),
            ),
            (
                "/profile/programAddress",
                json!(bs58::encode([8; 32]).into_string()),
            ),
            (
                "/profile/configAddress",
                json!(bs58::encode([8; 32]).into_string()),
            ),
            (
                "/profile/referralVault",
                json!(bs58::encode([8; 32]).into_string()),
            ),
            ("/profile/mintAddress", json!("not-a-public-key")),
            ("/profile/elfSha256", json!("aa".repeat(32))),
            ("/profile/elfByteLength", json!(129)),
            ("/profile/abiSha256", json!("bb".repeat(32))),
            (
                "/profile/upgradeAuthority",
                json!(bs58::encode([6; 32]).into_string()),
            ),
            (
                "/profile/roles/admin",
                json!(bs58::encode([8; 32]).into_string()),
            ),
            (
                "/profile/treasuryDestination",
                json!(bs58::encode([8; 32]).into_string()),
            ),
            ("/native_profile_digest", json!("cc".repeat(32))),
            ("/api_endpoint", json!("http://127.0.0.1:4175")),
            ("/run_selection/run_id", json!("01")),
            ("/run_selection/run_id", json!("18446744073709551616")),
            ("/run_selection/match_id", json!("../other")),
            ("/run_selection/source_digest", json!("dd".repeat(32))),
        ];
        for (path, value) in cases {
            let mut changed = config.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(
                admit_local_bootstrap(
                    &args,
                    &serde_json::to_vec(&changed).unwrap(),
                    &genesis,
                    public_replay_inputs()
                )
                .is_err(),
                "{path}"
            );
        }
        for path in ["", "/profile", "/profile/roles", "/run_selection"] {
            let mut changed = config.clone();
            changed
                .pointer_mut(path)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert("mode".into(), json!("devnet"));
            assert!(admit_local_bootstrap(
                &args,
                &serde_json::to_vec(&changed).unwrap(),
                &genesis,
                public_replay_inputs()
            )
            .is_err());
        }
        let mut missing = config.clone();
        missing["profile"]
            .as_object_mut()
            .unwrap()
            .remove("upgradeAuthority");
        assert!(admit_local_bootstrap(
            &args,
            &serde_json::to_vec(&missing).unwrap(),
            &genesis,
            public_replay_inputs()
        )
        .is_err());
        let mut damaged = genesis;
        damaged[0] ^= 1;
        assert!(admit_local_bootstrap(
            &args,
            &serde_json::to_vec(&config).unwrap(),
            &damaged,
            public_replay_inputs()
        )
        .is_err());
    }
    #[test]
    fn local_artifact_reader_is_bounded_regular_and_symlink_free() {
        let scratch = PublicScratch::new().unwrap();
        let (config, genesis, _) = public_fixture("127.0.0.1:4174");
        public_inputs(&scratch, &config, &genesis);
        let path = std::path::Path::new(".local/fp005/public-config.json");
        assert!(read_local_input(&scratch.0, path, 65536).is_ok());
        fs::write(scratch.0.join(path), vec![b' '; 65537]).unwrap();
        assert!(read_local_input(&scratch.0, path, 65536).is_err());
        fs::remove_file(scratch.0.join(path)).unwrap();
        fs::create_dir(scratch.0.join(path)).unwrap();
        assert!(read_local_input(&scratch.0, path, 65536).is_err());
        fs::remove_dir(scratch.0.join(path)).unwrap();
        std::os::unix::fs::symlink("public-genesis.bin", scratch.0.join(path)).unwrap();
        assert!(read_local_input(&scratch.0, path, 65536).is_err());
        assert!(read_local_input(&scratch.0, std::path::Path::new(".env"), 65536).is_err());
        fs::remove_file(scratch.0.join(path)).unwrap();
        fs::rename(
            scratch.0.join(".local/fp005"),
            scratch.0.join(".local/actual"),
        )
        .unwrap();
        std::os::unix::fs::symlink("actual", scratch.0.join(".local/fp005")).unwrap();
        assert!(read_local_input(&scratch.0, path, 65536).is_err());
    }
    fn get(api: &LocalApi, store: &mut Store, path: &str) -> (u16, Value) {
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
            api.local_addr().unwrap()
        );
        let raw = String::from_utf8(api.response_with_store(request.as_bytes(), store)).unwrap();
        (
            raw.split(' ').nth(1).unwrap().parse().unwrap(),
            serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap(),
        )
    }
    fn free_bind() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().to_string()
    }
    #[test]
    fn local_server_retains_one_writer_and_real_readiness_before_start() {
        let scratch = PublicScratch::new().unwrap();
        let bind = free_bind();
        let (_rpc, config, genesis, profile) = NativeLocalRpc::new(&bind, [1; 32], 128);
        public_inputs(&scratch, &config, &genesis);
        let args = local_api_args(arguments(&bind)).unwrap();
        // This root contains only explicit bootstrap inputs, never a research tree.
        let mut server = compose_local_api(&args, &scratch.0, public_replay_inputs()).unwrap();
        assert_eq!(
            server.runner.store_mut().chain_binding().unwrap(),
            Some((profile.bindings().genesis, market_client::ID.to_bytes()))
        );
        // Public profile reads need the social namespace that `serve` migrates.
        assert!(server.runner.store_mut().social_profile([7; 32]).unwrap().is_none());
        assert!(Store::open(scratch.0.join(&args.db)).is_err());
        assert_eq!(
            get(&server.api, &mut server.runner.store_mut(), "/markets").0,
            503
        );
        let (status, body) = get(
            &server.api,
            &mut server.runner.store_mut(),
            "/v1/demo/catalog",
        );
        assert_eq!(status, 200);
        assert_eq!(body["items"][0]["match_id"], "england-argentina-2026");
        assert!(!server
            .api
            .serve_ready_with_store(&mut server.runner.store_mut())
            .unwrap());
        let account = bs58::encode([1; 32]).into_string();
        let body = json!({"wallet":account}).to_string();
        let request = format!("POST /v1/auth/challenge HTTP/1.1\r\nHost: {}\r\nOrigin: http://127.0.0.1:4173\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",server.api.local_addr().unwrap(),body.len());
        let raw = String::from_utf8(
            server
                .api
                .response_with_store(request.as_bytes(), &mut server.runner.store_mut()),
        )
        .unwrap();
        assert!(raw.starts_with("HTTP/1.1 200"), "{raw}");
        drop(server);
        assert!(Store::open(scratch.0.join(&args.db)).is_ok());
    }
    #[test]
    fn invalid_native_pin_fails_before_database_or_listener_creation() {
        let scratch = PublicScratch::new().unwrap();
        let bind = free_bind();
        let (mut config, genesis, _) = public_fixture(&bind);
        config["native_profile_digest"] = json!("cc".repeat(32));
        public_inputs(&scratch, &config, &genesis);
        let args = local_api_args(arguments(&bind)).unwrap();
        assert!(compose_local_api(&args, &scratch.0, public_replay_inputs()).is_err());
        assert!(!scratch.0.join(&args.db).exists());
        assert!(std::net::TcpListener::bind(&bind).is_ok());
    }
    fn native_context_accounts(
        profile: &LocalRehearsalProfile,
        genesis: &[u8],
        slot: u64,
        seconds: i64,
    ) -> crate::rpc::AccountSnapshot {
        use anchor_lang::{
            solana_program::{clock::Clock, program_option::COption, program_pack::Pack},
            AccountSerialize,
        };
        use anchor_spl::token::spl_token::state::{Account, AccountState, Mint};
        use crate::rpc::{AccountSnapshot, RpcAccount};
        let native: solana_genesis_config::GenesisConfig = bincode::deserialize(genesis).unwrap();
        let b = profile.bindings();
        let (config, bump) = Pubkey::find_program_address(
            &[market_client::state::seeds::CONFIG],
            &market_client::ID,
        );
        let (_, referral_bump) = Pubkey::find_program_address(
            &[market_client::state::seeds::REFERRAL_VAULT],
            &market_client::ID,
        );
        let c = market_client::state::Config {
            version: 1,
            bump,
            seq: 1,
            admin: b.roles.admin.into(),
            creator_authority: b.roles.creator.into(),
            resolver_authority: b.roles.resolver.into(),
            pauser_authority: b.roles.pauser.into(),
            usdc_mint: b.mint.into(),
            referral_vault: b.referral_vault.into(),
            referral_vault_bump: referral_bump,
            treasury_destination: b.roles.rent_refund_to.into(),
            ..market_client::state::Config::default()
        };
        let mut config_bytes = Vec::new();
        c.try_serialize(&mut config_bytes).unwrap();
        let mut mint_bytes = vec![0; Mint::LEN];
        Mint::pack(
            Mint {
                mint_authority: COption::None,
                supply: 1_000_000_000,
                decimals: 6,
                is_initialized: true,
                freeze_authority: COption::None,
            },
            &mut mint_bytes,
        )
        .unwrap();
        let mut vault_bytes = vec![0; Account::LEN];
        Account::pack(
            Account {
                mint: b.mint.into(),
                owner: config,
                state: AccountState::Initialized,
                ..Account::default()
            },
            &mut vault_bytes,
        )
        .unwrap();
        let row = |owner, data, executable| {
            Some(RpcAccount {
                owner,
                data,
                executable,
                lamports: 1,
                rent_epoch: 0,
                space: None,
            })
        };
        let mut accounts: Vec<_> = [b.program, b.program_data]
            .into_iter()
            .map(|key| {
                let account = &native.accounts[&Pubkey::from(key)];
                row(
                    account.owner.to_bytes(),
                    account.data.clone(),
                    account.executable,
                )
            })
            .collect();
        accounts.extend([
            row(b.program, config_bytes, false),
            row(anchor_spl::token::ID.to_bytes(), mint_bytes, false),
            row(anchor_spl::token::ID.to_bytes(), vault_bytes, false),
            row(
                "Sysvar1111111111111111111111111111111111111"
                    .parse::<Pubkey>()
                    .unwrap()
                    .to_bytes(),
                bincode::serialize(&Clock {
                    slot,
                    unix_timestamp: seconds,
                    ..Clock::default()
                })
                .unwrap(),
                false,
            ),
        ]);
        AccountSnapshot {
            context_slot: slot,
            accounts,
        }
    }
    fn admitted_context(
        profile: &LocalRehearsalProfile,
        genesis: &[u8],
        slot: u64,
        seconds: i64,
    ) -> crate::reconcile::AdmittedDemoContext {
        crate::reconcile::prove_demo_context(
            profile,
            profile.bindings().genesis,
            abi_digest(),
            0,
            slot,
            &native_context_accounts(profile, genesis, slot, seconds),
        )
        .unwrap()
    }
    struct NativeLocalRpc {
        mode: std::sync::Arc<std::sync::atomic::AtomicU8>,
        slot: std::sync::Arc<std::sync::atomic::AtomicU64>,
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
        task: Option<std::thread::JoinHandle<()>>,
    }
    impl NativeLocalRpc {
        fn new(
            bind: &str,
            admin: [u8; 32],
            elf_len: usize,
        ) -> (Self, Value, Vec<u8>, LocalRehearsalProfile) {
            use base64::{engine::general_purpose::STANDARD, Engine};
            use std::io::Write;
            use std::sync::{
                atomic::{AtomicBool, Ordering},
                Arc,
            };
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let endpoint = format!("http://{}/", listener.local_addr().unwrap());
            let (config, genesis, profile) = public_fixture_at(bind, admin, &endpoint, elf_len);
            let b = profile.bindings();
            let keys = [
                b.program,
                b.program_data,
                b.config,
                b.mint,
                b.referral_vault,
                "SysvarC1ock11111111111111111111111111111111"
                    .parse::<Pubkey>()
                    .unwrap()
                    .to_bytes(),
            ];
            let rows: std::collections::BTreeMap<_,_> = keys.into_iter().zip(native_context_accounts(&profile, &genesis, 100, 1_700_000_000).accounts).map(|(key, account)| {
                let a = account.unwrap();
                (bs58::encode(key).into_string(), json!({"owner":bs58::encode(a.owner).into_string(),"data":[STANDARD.encode(&a.data),"base64"],"executable":a.executable,"lamports":a.lamports,"rentEpoch":a.rent_epoch,"space":a.data.len()}))
            }).collect();
            let genesis_hash = bs58::encode(b.genesis).into_string();
            let config_key = bs58::encode(b.config).into_string();
            let mint_key = bs58::encode(b.mint).into_string();
            let program_data_key = bs58::encode(b.program_data).into_string();
            let stop = Arc::new(AtomicBool::new(false));
            let mode = Arc::new(std::sync::atomic::AtomicU8::new(0));
            let remote_mode = mode.clone();
            let slot = Arc::new(std::sync::atomic::AtomicU64::new(100));
            let remote_slot = slot.clone();
            let halt = stop.clone();
            let task = std::thread::spawn(move || {
                while !halt.load(Ordering::Relaxed) {
                    let (mut stream, _) = match listener.accept() {
                        Ok(value) => value,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(std::time::Duration::from_millis(1));
                            continue;
                        }
                        Err(e) => panic!("{e}"),
                    };
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                        .unwrap();
                    let mut reader = std::io::BufReader::new(&mut stream);
                    let mut line = String::new();
                    let mut length = 0;
                    loop {
                        line.clear();
                        std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
                        if let Some(v) = line
                            .strip_prefix("Content-Length: ")
                            .or_else(|| line.strip_prefix("content-length: "))
                        {
                            length = v.trim().parse::<usize>().unwrap();
                        }
                        if line == "\r\n" {
                            break;
                        }
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let request: Value = serde_json::from_slice(&body).unwrap();
                    let slot = remote_slot.load(Ordering::Relaxed);
                    let result = match request["method"].as_str().unwrap() {
                        "getGenesisHash" => {
                            if remote_mode.load(Ordering::Relaxed) == 2 {
                                json!(bs58::encode([9; 32]).into_string())
                            } else {
                                json!(genesis_hash)
                            }
                        }
                        "getMultipleAccounts" => {
                            json!({"context":{"slot":slot},"value":request["params"][0].as_array().unwrap().iter().map(|key| {
                            use anchor_lang::{AccountDeserialize,AccountSerialize,solana_program::program_pack::Pack};
                            let key=key.as_str().unwrap();
                            let Some(mut row)=rows.get(key).cloned() else {return Value::Null;};
                            let mut data=STANDARD.decode(row["data"][0].as_str().unwrap()).unwrap();
                            match (remote_mode.load(Ordering::Relaxed),key) {
                                (3,k) if k==config_key=>{
                                    let mut c=market_client::state::Config::try_deserialize(&mut data.as_slice()).unwrap();
                                    c.admin=[9;32].into(); data.clear(); c.try_serialize(&mut data).unwrap();
                                },
                                (4,k) if k==mint_key=>{
                                    let mut mint=anchor_spl::token::spl_token::state::Mint::unpack(&data).unwrap();
                                    mint.supply+=1; anchor_spl::token::spl_token::state::Mint::pack(mint,&mut data).unwrap();
                                },
                                (5,k) if k==program_data_key=>{*data.last_mut().unwrap()^=1;},
                                _=>{},
                            }
                            if key=="SysvarC1ock11111111111111111111111111111111" {
                                let mut clock:anchor_lang::solana_program::clock::Clock=bincode::deserialize(&data).unwrap();
                                clock.slot=slot; data=bincode::serialize(&clock).unwrap();
                            }
                            row["data"][0]=json!(STANDARD.encode(&data)); row
                        }).collect::<Vec<_>>()})
                        }
                        "getProgramAccounts" => {
                            json!({"context":{"slot":slot},"value":[{"pubkey":config_key,"account":rows[&config_key]}]})
                        }
                        "getSlot" => json!(slot),
                        "getFirstAvailableBlock" => json!(0),
                        "getSignaturesForAddress" => json!([]),
                        other => panic!("Unexpected native fixture RPC {other}"),
                    };
                    drop(reader);
                    let body = if remote_mode.load(Ordering::Relaxed) == 1 {
                        json!({"jsonrpc":"2.0","id":request["id"],"error":{"code":-32000,"message":"Synthetic current observation unavailable"}}).to_string()
                    } else {
                        json!({"jsonrpc":"2.0","id":request["id"],"result":result}).to_string()
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
            });
            (
                Self {
                    mode,
                    slot,
                    stop,
                    task: Some(task),
                },
                config,
                genesis,
                profile,
            )
        }
    }
    impl Drop for NativeLocalRpc {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            let result = self.task.take().unwrap().join();
            if !std::thread::panicking() {
                result.unwrap();
            }
        }
    }
    #[test]
    fn local_api_feeds_financial_snapshot_from_its_single_native_runner() {
        let scratch = PublicScratch::new().unwrap();
        let bind = free_bind();
        let (rpc, config, genesis, _profile) = NativeLocalRpc::new(&bind, [1; 32], 100_000);
        public_inputs(&scratch, &config, &genesis);
        let args = local_api_args(arguments(&bind)).unwrap();
        let mut server = compose_local_api(&args, &scratch.0, public_replay_inputs()).unwrap();
        assert_eq!(
            get(&server.api, &mut server.runner.store_mut(), "/v1/history").0,
            503
        );
        assert!(!server.serve_ready().unwrap());
        let (status, body) = get(&server.api, &mut server.runner.store_mut(), "/v1/history");
        assert_eq!(status, 200, "Runner never fed financial API: {body}");
        assert_eq!(body["availability"], "unavailable");
        assert_eq!(
            get(&server.api, &mut server.runner.store_mut(), "/markets").0,
            503
        );
        assert!(Store::open(scratch.0.join(&args.db)).is_err());
        let before = server.runner.store().index_snapshot().unwrap();
        rpc.mode.store(1, std::sync::atomic::Ordering::Relaxed);
        server.next_tick = std::time::Instant::now();
        assert!(!server.serve_ready().unwrap());
        assert_eq!(
            get(&server.api, server.runner.store_mut(), "/v1/history").0,
            503
        );
        let stalled = server.runner.store().index_snapshot().unwrap();
        assert_eq!(
            (stalled.watermark, stalled.cursor),
            (before.watermark, before.cursor.clone())
        );
        rpc.mode.store(0, std::sync::atomic::Ordering::Relaxed);
        server.next_tick = std::time::Instant::now();
        assert!(!server.serve_ready().unwrap());
        assert_eq!(
            get(&server.api, server.runner.store_mut(), "/v1/history").0,
            200
        );
        let before = server.runner.store().index_snapshot().unwrap();
        rpc.mode.store(2, std::sync::atomic::Ordering::Relaxed);
        server.next_tick = std::time::Instant::now();
        assert!(server.serve_ready().is_err());
        assert_eq!(
            get(&server.api, server.runner.store_mut(), "/v1/history").0,
            503
        );
        let refused = server.runner.store().index_snapshot().unwrap();
        assert_eq!(
            (refused.watermark, refused.cursor),
            (before.watermark, before.cursor)
        );
    }
    #[test]
    fn local_api_profile_drift_cannot_advance_runner_or_keep_money_available() {
        for mode in [3, 4, 5] {
            let scratch = PublicScratch::new().unwrap();
            let bind = free_bind();
            let (rpc, config, genesis, _) = NativeLocalRpc::new(&bind, [1; 32], 100_000);
            public_inputs(&scratch, &config, &genesis);
            let args = local_api_args(arguments(&bind)).unwrap();
            let mut server = compose_local_api(&args, &scratch.0, public_replay_inputs()).unwrap();
            assert!(!server.serve_ready().unwrap());
            assert_eq!(
                get(&server.api, server.runner.store_mut(), "/v1/history").0,
                200
            );
            let before =
                serde_json::to_vec(&server.runner.store().index_snapshot().unwrap()).unwrap();
            rpc.mode.store(mode, std::sync::atomic::Ordering::Relaxed);
            server.next_tick = std::time::Instant::now();
            assert!(
                matches!(server.serve_ready(), Err(DrainError::Reconciliation(_))),
                "native profile drift mode{mode} was ignored or its typed refusal lost"
            );
            assert_eq!(
                get(&server.api, server.runner.store_mut(), "/v1/history").0,
                503
            );
            let after =
                serde_json::to_vec(&server.runner.store().index_snapshot().unwrap()).unwrap();
            assert_eq!(
                after, before,
                "native profile drift changed committed snapshot mode{mode}"
            );
        }
    }
    #[test]
    fn local_cache_tracks_current_configured_run_and_invalidates_old_bank() {
        use crate::{
            auth::{ServerAuthPolicy, VerifyProof},
            planner::{ChainSnapshotV1, MarketFactV1, MarketIdentityV1},
            store::{DemoAdvanceRequest, DemoStartRequest},
        };
        use solana_signer::Signer;
        let wallet = solana_keypair::Keypair::new();
        let scratch = PublicScratch::new().unwrap();
        let bind = free_bind();
        let (rpc, config, genesis, profile) =
            NativeLocalRpc::new(&bind, wallet.pubkey().to_bytes(), 128);
        public_inputs(&scratch, &config, &genesis);
        let args = local_api_args(arguments(&bind)).unwrap();
        let mut server = compose_local_api(&args, &scratch.0, public_replay_inputs()).unwrap();
        let policy =
            ServerAuthPolicy::from_store(&args.web_origin, &server.runner.store_mut()).unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let challenge = server
            .runner
            .store_mut()
            .auth_challenge(&policy, wallet.pubkey(), now)
            .unwrap();
        let signature = wallet.sign_message(challenge.as_bytes());
        let nonce = challenge
            .message()
            .lines()
            .find_map(|line| line.strip_prefix("Nonce: "))
            .unwrap();
        let grant = server
            .runner
            .store_mut()
            .auth_verify(
                &policy,
                &VerifyProof {
                    challenge_id: nonce,
                    account: wallet.pubkey(),
                    signed_message: challenge.as_bytes(),
                    signature: signature.as_ref().try_into().unwrap(),
                    signature_type: "ed25519",
                },
                now,
            )
            .unwrap();
        let principal = server
            .runner
            .store_mut()
            .authenticate_wallet(&policy, grant.token(), now)
            .unwrap();
        let context = admitted_context(&profile, &genesis, 100, 1_700_000_000);
        let run = server
            .runner
            .store_mut()
            .start_demo_run(
                &policy,
                &principal,
                &profile,
                &context,
                &server.manifest,
                &DemoStartRequest {
                    match_id: "england-argentina-2026".into(),
                    source_digest: server.manifest.archive_digest,
                    run_id: 1,
                    request_id: "native-start".into(),
                    expected_cursor: 0,
                    consent_version: 1,
                },
                || Ok(now),
            )
            .unwrap();
        server.refresh_cache().unwrap();
        assert_eq!(
            get(&server.api, &mut server.runner.store_mut(), "/markets").0,
            503
        );
        for (slot, seconds, cursor, through) in
            [(101, 1_700_003_300, 0, 6), (102, 1_700_003_301, 6, 7)]
        {
            let context = admitted_context(&profile, &genesis, slot, seconds);
            let desired = server
                .runner
                .store_mut()
                .preview_demo_advance(1, &server.manifest, &profile, &context, through)
                .unwrap();
            let snapshot = ChainSnapshotV1 {
                version: 1,
                genesis: profile.bindings().genesis,
                program: market_client::ID.to_bytes(),
                source: 7,
                fixture: run.fixture,
                context_slot: slot,
                facts: desired
                    .markets
                    .iter()
                    .map(|market| MarketFactV1 {
                        identity: MarketIdentityV1::from_terms(
                            &market_client::templates::FullTermsV1::decode(&market.original_terms)
                                .unwrap(),
                        )
                        .unwrap(),
                        market: None,
                        active_slot: None,
                    })
                    .collect(),
            };
            server
                .runner
                .store_mut()
                .advance_demo_run(
                    &policy,
                    &principal,
                    &profile,
                    &context,
                    &server.manifest,
                    &DemoAdvanceRequest {
                        run_id: 1,
                        request_id: format!("advance-{through}"),
                        expected_cursor: cursor,
                        through_seq: through,
                        consent_version: 1,
                    },
                    &snapshot,
                    PlannerPolicy {
                        admission_window_slots: 50,
                    },
                    || Ok(now),
                )
                .unwrap();
            if through == 7 {
                assert_eq!(
                    get(&server.api, &mut server.runner.store_mut(), "/markets").1["cursor"]["seq"],
                    "6"
                );
            }
            server.refresh_cache().unwrap();
            let (status, body) = get(&server.api, &mut server.runner.store_mut(), "/markets");
            assert_eq!(status, 200);
            assert_eq!(body["cursor"]["seq"], through.to_string());
            assert_eq!(body["context_slot"], slot.to_string());
            assert_eq!(body["freshness"], "stale");
            assert_eq!(body["source_age_ms"], Value::Null);
            assert_eq!(body["finalized_current"], false);
        }
        rpc.slot.store(102, std::sync::atomic::Ordering::Relaxed);
        drop(server);
        let mut server = compose_local_api(&args, &scratch.0, public_replay_inputs()).unwrap();
        let (status, body) = get(&server.api, server.runner.store_mut(), "/markets");
        assert_eq!(status, 200);
        assert_eq!(body["cursor"]["seq"], "7");
        assert!(Store::open(scratch.0.join(&args.db)).is_err());
        server
            .runner
            .store_mut()
            .advance_context_floor(103)
            .unwrap();
        server.refresh_cache().unwrap();
        let (_, body) = get(&server.api, &mut server.runner.store_mut(), "/markets");
        assert_eq!(body["context_slot"], Value::Null);
        assert_eq!(body["chain_status"], "unknown");
        server.bootstrap.selection.source_digest = [8; 32];
        assert!(server.refresh_cache().is_err());
    }

    #[test]
    fn owned_intent_native_profile_uses_only_native_genesis_and_strict_public_pins() {
        let args = owned_local_api_args(
            [
                "--db",
                ".local/fp005/owned-proof-control.db",
                "--bind",
                "127.0.0.1:4174",
                "--web-origin",
                "http://127.0.0.1:4173",
                "--owned-intent",
                ".local/fp005/owned-intent.json",
            ]
            .into_iter()
            .map(OsString::from)
            .collect(),
        )
        .unwrap();
        let (configured, original, profile) = public_fixture("127.0.0.1:4174");
        let admin = profile.bindings().roles.admin;
        let mut intent = configured.clone();
        for field in ["native_profile_digest", "token_account"] {
            intent.as_object_mut().unwrap().remove(field);
        }
        let public = intent["profile"].as_object_mut().unwrap();
        public.remove("rpcUrl");
        public.remove("expectedGenesisHash");
        public.insert(
            "upgradeAuthority".into(),
            json!(bs58::encode(admin).into_string()),
        );
        // Synthetic genesis codec control only: no closed Child/FIRST/history
        // capability is constructed by these bytes or expected input fields.
        let mut genesis: solana_genesis_config::GenesisConfig =
            bincode::deserialize(&original).unwrap();
        let data = &mut genesis
            .accounts
            .get_mut(&Pubkey::from(profile.bindings().program_data))
            .unwrap()
            .data;
        data[12] = 1;
        data[13..45].copy_from_slice(&admin);
        let bytes = bincode::serialize(&genesis).unwrap();
        let native = admit_owned_native_profile(
            admit_owned_intent(
                &args,
                &serde_json::to_vec(&intent).unwrap(),
                public_replay_inputs(),
            )
            .unwrap(),
            "http://127.0.0.1:18998/",
            genesis.hash().to_bytes(),
            &bytes,
        )
        .unwrap();
        assert_eq!(native.profile.endpoint(), "http://127.0.0.1:18998/");
        assert_eq!(native.profile.bindings().genesis, genesis.hash().to_bytes());
        assert_eq!(native.profile.bindings().upgrade_authority, Some(admin));
        assert_eq!(
            native.profile.genesis_artifact_digest(),
            digest_bytes(&bytes)
        );
        for (endpoint, hash, artifact) in [
            (
                "https://api.devnet.solana.com",
                genesis.hash().to_bytes(),
                bytes.clone(),
            ),
            ("http://127.0.0.1:18998/", [9; 32], bytes.clone()),
            (
                "http://127.0.0.1:18998/",
                genesis.hash().to_bytes(),
                original,
            ),
        ] {
            let startup = admit_owned_intent(
                &args,
                &serde_json::to_vec(&intent).unwrap(),
                public_replay_inputs(),
            )
            .unwrap();
            assert!(admit_owned_native_profile(startup, endpoint, hash, &artifact).is_err());
        }
        for (pointer, value) in [
            ("/profile/elfSha256", json!("aa".repeat(32))),
            ("/profile/elfByteLength", json!(129)),
            (
                "/profile/configAddress",
                json!(bs58::encode([8; 32]).into_string()),
            ),
            (
                "/profile/upgradeAuthority",
                json!(bs58::encode([6; 32]).into_string()),
            ),
        ] {
            let mut changed = intent.clone();
            *changed.pointer_mut(pointer).unwrap() = value;
            let startup = admit_owned_intent(
                &args,
                &serde_json::to_vec(&changed).unwrap(),
                public_replay_inputs(),
            )
            .unwrap();
            assert!(
                admit_owned_native_profile(
                    startup,
                    "http://127.0.0.1:18998/",
                    genesis.hash().to_bytes(),
                    &bytes
                )
                .is_err(),
                "{pointer}"
            );
        }
    }
    #[test]
    fn owned_native_profile64_rejects_other_decoded_tick_values() {
        let args = owned_local_api_args(
            ["--db", ".local/fp005/owned-profile64-control.db",
                "--bind", "127.0.0.1:4174", "--web-origin", "http://127.0.0.1:4173",
                "--owned-intent", ".local/fp005/owned-intent.json"]
                .into_iter().map(OsString::from).collect(),
        ).unwrap();
        let (configured, original, profile) = public_fixture("127.0.0.1:4174");
        let admin = profile.bindings().roles.admin;
        let mut intent = configured;
        for field in ["native_profile_digest", "token_account"] {
            intent.as_object_mut().unwrap().remove(field);
        }
        let public = intent["profile"].as_object_mut().unwrap();
        public.remove("rpcUrl");
        public.remove("expectedGenesisHash");
        public.insert("upgradeAuthority".into(), json!(bs58::encode(admin).into_string()));
        // Native codec control only; this does not construct an owned capability.
        for ticks in [8, 32, 64, 128] {
            let mut genesis: solana_genesis_config::GenesisConfig =
                bincode::deserialize(&original).unwrap();
            genesis.ticks_per_slot = ticks;
            let data = &mut genesis.accounts
                .get_mut(&Pubkey::from(profile.bindings().program_data)).unwrap().data;
            data[12] = 1;
            data[13..45].copy_from_slice(&admin);
            let bytes = bincode::serialize(&genesis).unwrap();
            let result = admit_owned_native_profile(
                admit_owned_intent(&args, &serde_json::to_vec(&intent).unwrap(),
                    public_replay_inputs()).unwrap(),
                "http://127.0.0.1:18998/", genesis.hash().to_bytes(), &bytes,
            );
            assert_eq!(result.is_ok(), ticks == 64, "actual decoded ticks={ticks}");
            if let Ok(native) = result {
                assert_eq!(native.origin.ticks_per_slot(), 64);
                assert_eq!(native.profile.bindings().genesis, genesis.hash().to_bytes());
                assert_eq!(native.profile.genesis_artifact_digest(), digest_bytes(&bytes));
            }
        }
    }

}

#[cfg(test)]
mod owned_local_entry_tests {
    use super::*;
    use serde_json::{json, Value};
    fn owned_args() -> Vec<OsString> {
        [
            "--db",
            ".local/fp005/fresh-owned.db",
            "--bind",
            "127.0.0.1:4174",
            "--web-origin",
            "http://127.0.0.1:4173",
            "--owned-intent",
            ".local/fp005/owned-intent.json",
        ]
        .into_iter()
        .map(OsString::from)
        .collect()
    }
    fn intent() -> Value {
        use anchor_lang::prelude::Pubkey;
        let key = |k: [u8; 32]| bs58::encode(k).into_string();
        json!({"schema_version":1,"profile":{"schemaVersion":1,
            "programAddress":market_client::ID.to_string(),
            "configAddress":Pubkey::find_program_address(&[market_client::state::seeds::CONFIG],&market_client::ID).0.to_string(),
            "mintAddress":key([5;32]),"elfSha256":"aa".repeat(32),"elfByteLength":128,
            "abiSha256":crate::replay::hex_digest(crate::indexer::run::abi_digest()),
            "roles":{"admin":key([1;32]),"creatorAuthority":key([2;32]),"resolverAuthority":key([3;32]),"pauserAuthority":key([4;32])},
            "treasuryDestination":key([7;32]),
            "referralVault":Pubkey::find_program_address(&[market_client::state::seeds::REFERRAL_VAULT],&market_client::ID).0.to_string(),
            "upgradeAuthority":key([1;32])},"api_endpoint":"http://127.0.0.1:4174",
            "run_selection":{"run_id":"1","match_id":"england-argentina-2026",
                "source_digest":"1793590b8a8462841f37b8e55dadcb58aa58696f8d700c3f870a213b8d8b2c89"}})
    }
    fn replay() -> LocalReplayInputs {
        local_replay_inputs(|path| match path.to_str() {
            Some("research/fp005/catalog.json") => {
                Ok(include_bytes!("../../../research/fp005/catalog.json").to_vec())
            }
            Some("research/fp005/reconstructions/england-argentina-2026.json") => {
                Ok(include_bytes!(
                    "../../../research/fp005/reconstructions/england-argentina-2026.json"
                )
                .to_vec())
            }
            _ => Err("PublicPath"),
        })
        .unwrap()
    }
    #[test]
    fn fresh_owned_mode_is_explicit_and_cannot_mix_configured_paths() {
        assert!(matches!(
            local_api_entry_args(owned_args()),
            Ok(LocalApiEntryArgs::FreshOwned(_))
        ));
        for (index, value) in [
            (1, ".local/fp005/../key.db"),
            (3, "0.0.0.0:4174"),
            (5, "https://127.0.0.1:4173"),
            (7, ".env"),
            (7, ".local/fp005/public-config.json"),
        ] {
            let mut args = owned_args();
            args[index] = value.into();
            assert!(local_api_entry_args(args).is_err(), "{value}");
        }
        let mut mixed = owned_args();
        mixed.extend([
            "--public-genesis".into(),
            ".local/fp005/public-genesis.bin".into(),
        ]);
        assert!(local_api_entry_args(mixed).is_err());
        let mut duplicate = owned_args();
        duplicate[6] = "--db".into();
        assert!(local_api_entry_args(duplicate).is_err());
    }
    #[test]
    fn owned_intent_refuses_claimed_endpoint_genesis_pid_and_readiness() {
        let args = owned_local_api_args(owned_args()).unwrap();
        assert!(
            admit_owned_intent(&args, &serde_json::to_vec(&intent()).unwrap(), replay()).is_ok()
        );
        for field in [
            "rpcUrl",
            "expectedGenesisHash",
            "nativeProfileDigest",
            "childPid",
            "readiness",
        ] {
            let mut value = intent();
            value["profile"][field] = json!("claimed");
            assert!(
                admit_owned_intent(&args, &serde_json::to_vec(&value).unwrap(), replay()).is_err(),
                "{field}"
            );
        }
        let mut null = intent();
        null["profile"]["upgradeAuthority"] = Value::Null;
        assert!(admit_owned_intent(&args, &serde_json::to_vec(&null).unwrap(), replay()).is_err());
        for pointer in ["/schema_version", "/profile/schemaVersion"] {
            let mut value = intent();
            *value.pointer_mut(pointer).unwrap() = json!(2);
            assert!(
                admit_owned_intent(&args, &serde_json::to_vec(&value).unwrap(), replay()).is_err()
            );
        }
    }
    #[test]
    fn wrong_owned_public_pins_and_run_selection_refuse_before_launcher() {
        let args = owned_local_api_args(owned_args()).unwrap();
        for (pointer, value) in [
            (
                "/profile/programAddress",
                json!(bs58::encode([9; 32]).into_string()),
            ),
            ("/profile/abiSha256", json!("bb".repeat(32))),
            ("/profile/roles/admin", json!("private-key-path")),
            ("/profile/elfByteLength", json!(0)),
            ("/api_endpoint", json!("http://127.0.0.1:4175")),
            ("/run_selection/run_id", json!("01")),
            ("/run_selection/source_digest", json!("dd".repeat(32))),
        ] {
            let mut input = intent();
            *input.pointer_mut(pointer).unwrap() = value;
            assert!(
                admit_owned_intent(&args, &serde_json::to_vec(&input).unwrap(), replay()).is_err(),
                "{pointer}"
            );
        }
        assert!(admit_owned_intent(&args, &vec![b' '; 65537], replay()).is_err());
    }
    #[test]
    fn absent_config_remains_waiting_and_cannot_admit_context() {
        use crate::rpc::{AccountSnapshot, RpcAccount};
        let row = Some(RpcAccount {
            owner: [0; 32],
            data: vec![],
            executable: false,
            lamports: 0,
            rent_epoch: 0,
            space: None,
        });
        let mut snapshot = AccountSnapshot {
            context_slot: 10,
            accounts: vec![row.clone(), row.clone(), None, None, None],
        };
        assert_eq!(
            owned_setup_state(&snapshot).unwrap(),
            OwnedSetupState::MissingConfig
        );
        snapshot.accounts[2] = row;
        assert_eq!(
            owned_setup_state(&snapshot).unwrap(),
            OwnedSetupState::ContextPresent,
            "presence only: the actual native owner must still prove all six rows"
        );
        snapshot.accounts[1] = None;
        assert!(owned_setup_state(&snapshot).is_err());
        snapshot.accounts.pop();
        assert!(owned_setup_state(&snapshot).is_err());
    }
    #[test]
    fn setup_dual_clock_deadline_cannot_be_extended_or_reset() {
        use std::time::Duration as D;
        assert_eq!(
            owned_setup_remaining(D::from_secs(179), D::from_secs(179)).unwrap(),
            D::from_secs(1)
        );
        for pair in [
            (D::from_secs(180), D::from_secs(180)),
            (D::from_secs(1), D::from_secs(3)),
            (D::from_secs(3), D::from_secs(1)),
            (D::from_secs(181), D::from_secs(179)),
        ] {
            assert!(
                owned_setup_remaining(pair.0, pair.1).is_err(),
                "OWNED_STARTUP_SETUP_DEADLINE_REQUIRED"
            );
        }
    }
    #[test]
    fn setup_150_seconds_uses_same_remaining_budget_and_clock_refusals() {
        use std::time::Duration as D;
        for pair in [
            (D::from_secs(150), D::from_secs(150)),
            (D::from_secs(150), D::from_secs(149)),
            (D::from_secs(149), D::from_secs(150)),
        ] {
            assert_eq!(
                owned_setup_remaining(pair.0, pair.1).unwrap(),
                D::from_secs(30),
                "SETUP_TOLERANCE_MUST_NOT_EXTEND_THE_MAX_CLOCK"
            );
        }
        for pair in [
            (D::from_secs(180), D::from_secs(180)),
            (D::from_secs(150), D::from_secs(152)),
            (D::from_secs(152), D::from_secs(150)),
        ] {
            assert!(matches!(
                owned_setup_remaining(pair.0, pair.1),
                Err(DrainError::Context)
            ), "SETUP_END_AND_CLOCK_SKEW_MUST_REFUSE");
        }
    }
}

// BEGIN FP005 MAIN GENUINE CONTROLS.
#[cfg(test)]
mod owned_main_genuine_controls {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use owned_main_native_setup::{
        ram_signer::{KnownWallet, PublicPins, RamSignerKernel},
        BootstrapRoles,
    };
    use serde_json::{json, Value};
    use solana_keypair::Keypair;
    use solana_signer::Signer;
    use std::{
        panic::{catch_unwind, AssertUnwindSafe},
        sync::{Arc, Mutex},
        time::{Duration, Instant, SystemTime},
    };

    // Fixed test observer cap; production and performance qualification stay separate.
    const PAIR_MAIN_TEST_HTTP_OBSERVATION_TIMEOUT: Duration = Duration::from_secs(10);
    const FIRST_GOAL_MS: u64 = 3_300_000;
    const CLIENT_CAP_SECONDS: u64 = 4_200;
    // Root's external native runner cap includes bounded setup/cleanup overhead.
    const NATIVE_RUNNER_CAP_SECONDS: u64 = 4_500;
    const WEB_ORIGIN: &str = "http://127.0.0.1:4173";

    struct MainBudget {
        started: Instant,
        utc: SystemTime,
    }
    impl MainBudget {
        fn new() -> Self {
            Self {
                started: Instant::now(),
                utc: SystemTime::now(),
            }
        }
        fn remaining(&self) -> DrainResult<Duration> {
            let wall = SystemTime::now()
                .duration_since(self.utc)
                .map_err(|_| DrainError::Context)?;
            main_remaining(self.started.elapsed(), wall)
        }
    }
    fn main_remaining(elapsed: Duration, wall: Duration) -> DrainResult<Duration> {
        let cap = Duration::from_secs(CLIENT_CAP_SECONDS);
        if elapsed.abs_diff(wall) > Duration::from_secs(1) || elapsed.max(wall) >= cap {
            return Err(DrainError::Context);
        }
        Ok(cap - elapsed.max(wall))
    }

    // The actual server owner remains outside the unwind boundary. This helper
    // is also tested with synthetic owners; those tests issue no native proof.
    fn retain_owner_through_client<T, R, C>(
        mut owner: T,
        work: impl FnOnce(&mut T) -> DrainResult<R>,
        close: impl FnOnce(T) -> DrainResult<C>,
    ) -> (std::thread::Result<DrainResult<R>>, DrainResult<C>) {
        let outcome = catch_unwind(AssertUnwindSafe(|| work(&mut owner)));
        let cleanup = close(owner);
        (outcome, cleanup)
    }

    struct HttpData {
        status: u16,
        body: Value,
    }
    // DATA comparison for this test only. ReadSnapshotCache generates a new
    // cursor/expiry for each query; preserve every source, coverage and money
    // field after validating those two ephemeral transport fields.
    fn stopped_view_semantics(mut bodies: Value,watermark:u64) -> DrainResult<Value> {
        checked_current_health_slot(&bodies["health"],watermark)?;
        for name in ["history", "portfolio"] {
            let page = &mut bodies[name];
            if page["commitment"] != "finalized" || decimal(page, "as_of")? != watermark {
                return Err(DrainError::Context);
            }
            hex32(text(page, "snapshot_id")?)?;
            decimal(page, "expires_at")?;
            let fields = page.as_object_mut().ok_or(DrainError::Context)?;
            fields.remove("snapshot_id");
            fields.remove("expires_at");
        }
        Ok(bodies)
    }

    #[test]
    fn stopped_view_semantics_validates_ephemeral_fields_and_preserves_money() {
        let bodies = json!({"health":{"context_slot":"7","finalized_current":true,"source_id":7},
            "markets":[{"market":"m1"}],
            "history":{"snapshot_id":"11".repeat(32),"expires_at":"100","as_of":"7",
                "commitment":"finalized","coverage":{"complete":true},"rows":[{"gross":"1"}]},
            "portfolio":{"snapshot_id":"22".repeat(32),"expires_at":"100","as_of":"7",
                "commitment":"finalized","coverage":{"complete":true},"rows":[]}});
        let expected = stopped_view_semantics(bodies.clone(),7).unwrap();
        let mut ephemeral = bodies.clone();
        ephemeral["history"]["snapshot_id"] = json!("33".repeat(32));
        ephemeral["portfolio"]["expires_at"] = json!("101");
        assert_eq!(stopped_view_semantics(ephemeral,7).unwrap(), expected);
        let mut changed = bodies.clone();
        changed["history"]["rows"][0]["gross"] = json!("2");
        assert_ne!(stopped_view_semantics(changed,7).unwrap(), expected);
        let mut changed = bodies.clone();
        changed["portfolio"]["coverage"]["complete"] = json!(false);
        assert_ne!(stopped_view_semantics(changed,7).unwrap(), expected);
        let mut newer=bodies.clone();newer["health"]["context_slot"]=json!("8");
        assert!(stopped_view_semantics(newer.clone(),7).is_ok());
        newer["history"]["as_of"]=json!("8");
        assert!(stopped_view_semantics(newer,7).is_err());
        let mut changed = bodies;
        changed["markets"][0]["market"] = json!("m2");
        assert_ne!(stopped_view_semantics(changed,7).unwrap(), expected);
    }

    #[test]
    fn stopped_view_semantics_refuses_bad_cursor_finality_and_watermark() {
        let bodies = json!({"health":{"context_slot":"7","finalized_current":true},"markets":[],
            "history":{"snapshot_id":"11".repeat(32),"expires_at":"100","as_of":"7","commitment":"finalized","rows":[]},
            "portfolio":{"snapshot_id":"22".repeat(32),"expires_at":"100","as_of":"7","commitment":"finalized","rows":[]}});
        for (field, value) in [("snapshot_id", json!("11")), ("expires_at", json!("01")),
            ("as_of", json!("8")), ("commitment", json!("confirmed"))] {
            let mut wrong = bodies.clone();
            wrong["history"][field] = value;
            assert!(stopped_view_semantics(wrong,7).is_err());
        }
        let mut wrong = bodies;
        wrong["health"]["finalized_current"] = json!(false);
        assert!(stopped_view_semantics(wrong,7).is_err());
    }
    // Only the request client is a scoped thread. Main, Store, history and the
    // actual native child stay in this caller; every request uses serve_ready.
    fn http(
        server: &mut LocalApiServer,
        budget: &MainBudget,
        method: &str,
        path: &str,
        body: Option<&Value>,
        token: Option<&str>,
    ) -> DrainResult<HttpData> {
        http_until(
            server,
            budget,
            method,
            path,
            body,
            token,
            budget.started + Duration::from_secs(CLIENT_CAP_SECONDS),
        )
    }
    fn http_until(
        server: &mut LocalApiServer,
        budget: &MainBudget,
        method: &str,
        path: &str,
        body: Option<&Value>,
        token: Option<&str>,
        deadline: Instant,
    ) -> DrainResult<HttpData> {
        let phase_remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(DrainError::Context)?;
        let timeout = budget
            .remaining()?
            .min(Duration::from_secs(30))
            .min(phase_remaining);
        let address = server.api.local_addr().map_err(|_| DrainError::Chain)?;
        let url = format!("http://{address}{path}");
        let payload = body
            .map(serde_json::to_vec)
            .transpose()
            .map_err(|_| DrainError::Context)?;
        let token = token.map(str::to_owned);
        let method = method.to_owned();
        std::thread::scope(|scope| {
            let client = scope.spawn(move || -> DrainResult<HttpData> {
                let client = reqwest::blocking::Client::builder()
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .connect_timeout(timeout)
                    .timeout(timeout)
                    .build()
                    .map_err(|_| DrainError::Chain)?;
                let method = reqwest::Method::from_bytes(method.as_bytes())
                    .map_err(|_| DrainError::Arguments)?;
                let mut request = client.request(method, url).header("Connection", "close");
                if let Some(payload) = payload {
                    request = request
                        .header("Content-Type", "application/json")
                        .body(payload);
                }
                if let Some(token) = token {
                    request = request.bearer_auth(token);
                }
                let response = request.send().map_err(|_| DrainError::Chain)?;
                let status = response.status().as_u16();
                if response
                    .content_length()
                    .is_some_and(|size| size > 1_048_576)
                {
                    return Err(DrainError::Context);
                }
                let mut bytes = Vec::new();
                response
                    .take(1_048_577)
                    .read_to_end(&mut bytes)
                    .map_err(|_| DrainError::Chain)?;
                if bytes.len() > 1_048_576 {
                    return Err(DrainError::Context);
                }
                let body = serde_json::from_slice(&bytes).map_err(|_| DrainError::Context)?;
                Ok(HttpData { status, body })
            });
            let request_started = Instant::now();
            while !client.is_finished() {
                budget.remaining()?;
                if request_started.elapsed() >= timeout {
                    return Err(DrainError::Chain);
                }
                budget.remaining()?;
                server.serve_ready()?;
                budget.remaining()?;
                if Instant::now() >= deadline {
                    return Err(DrainError::Context);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let response = client.join().map_err(|_| DrainError::Chain)?;
            budget.remaining()?;
            if Instant::now() >= deadline {
                return Err(DrainError::Context);
            }
            response
        })
    }
    fn text<'a>(value: &'a Value, key: &str) -> DrainResult<&'a str> {
        value[key].as_str().ok_or(DrainError::Context)
    }
    fn decimal(value: &Value, key: &str) -> DrainResult<u64> {
        let raw = text(value, key)?;
        let result: u64 = raw.parse().map_err(|_| DrainError::Context)?;
        if raw != result.to_string() {
            return Err(DrainError::Context);
        }
        Ok(result)
    }
    fn hex32(value: &str) -> DrainResult<[u8; 32]> {
        if value.len() != 64 {
            return Err(DrainError::Context);
        }
        let mut out = [0u8; 32];
        for (index, pair) in value.as_bytes().chunks_exact(2).enumerate() {
            let digit = |byte| match byte {
                b'0'..=b'9' => Ok(byte - b'0'),
                b'a'..=b'f' => Ok(byte - b'a' + 10),
                _ => Err(DrainError::Context),
            };
            out[index] = digit(pair[0])? * 16 + digit(pair[1])?;
        }
        Ok(out)
    }
    fn auth(
        server: &mut LocalApiServer,
        budget: &MainBudget,
        kernel: &mut RamSignerKernel<'_>,
        pins: &PublicPins,
    ) -> DrainResult<String> {
        auth_until(
            server,
            budget,
            kernel,
            pins,
            budget.started + Duration::from_secs(CLIENT_CAP_SECONDS),
        )
    }
    fn auth_until(
        server: &mut LocalApiServer,
        budget: &MainBudget,
        kernel: &mut RamSignerKernel<'_>,
        pins: &PublicPins,
        deadline: Instant,
    ) -> DrainResult<String> {
        let account = bs58::encode(pins.admin).into_string();
        let challenge = http_until(
            server,
            budget,
            "POST",
            "/v1/auth/challenge",
            Some(&json!({"wallet":account})),
            None,
            deadline,
        )?;
        assert_eq!(challenge.status, 200, "MAIN_ACTUAL_AUTH_CHALLENGE_REQUIRED");
        let value = challenge.body;
        assert_eq!(text(&value, "wallet")?, account);
        assert_eq!(text(&value, "origin")?, WEB_ORIGIN);
        assert_eq!(text(&value, "domain")?, "127.0.0.1:4173");
        assert_eq!(text(&value, "audience")?, "flashpoint-local-wallet-auth-v1");
        assert_eq!(
            text(&value, "genesis")?,
            bs58::encode(pins.genesis).into_string()
        );
        assert_eq!(text(&value, "program")?, market_client::ID.to_string());
        let message = text(&value, "message")?.as_bytes();
        let mut expected = kernel.expect_auth(KnownWallet::Admin, message);
        let signature = kernel
            .sign_auth(&mut expected, pins, pins.admin, message)
            .map_err(|_| DrainError::Context)?;
        let verified = http_until(
            server,
            budget,
            "POST",
            "/v1/auth/verify",
            Some(&json!({
            "challenge_id":text(&value,"challenge_id")?,"account":account,
            "signed_message":STANDARD.encode(message),"signature":STANDARD.encode(signature.as_ref()),
            "signature_type":"ed25519"})),
            None,
            deadline,
        )?;
        assert_eq!(verified.status, 200, "MAIN_ACTUAL_AUTH_VERIFY_REQUIRED");
        // Private bearer and all packet bytes stay in RAM; no request dump.
        Ok(text(&verified.body, "token")?.to_owned())
    }

    struct MainPublicRoot(PathBuf);
    impl MainPublicRoot {
        fn new() -> Self {
            let base = std::env::temp_dir();
            for serial in 0..100u32 {
                let path = base.join(format!(
                    "fp005-main-genuine-{}-{}-{serial}",
                    std::process::id(),
                    SystemTime::now()
                        .duration_since(SystemTime::UNIX_EPOCH)
                        .unwrap()
                        .as_nanos()
                ));
                match fs::create_dir(&path) {
                    Ok(()) => {
                        let path = path.canonicalize().unwrap();
                        fs::create_dir_all(path.join(".local/fp005")).unwrap();
                        return Self(path);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                    Err(_) => panic!("MAIN_PUBLIC_ROOT_CREATE_REFUSED"),
                }
            }
            panic!("MAIN_PUBLIC_ROOT_ALLOCATION_BOUND");
        }
    }
    impl Drop for MainPublicRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn replay() -> LocalReplayInputs {
        local_replay_inputs(|path| match path.to_str() {
            Some("research/fp005/catalog.json") => {
                Ok(include_bytes!("../../../research/fp005/catalog.json").to_vec())
            }
            Some("research/fp005/reconstructions/england-argentina-2026.json") => {
                Ok(include_bytes!(
                    "../../../research/fp005/reconstructions/england-argentina-2026.json"
                )
                .to_vec())
            }
            _ => Err("PublicPath"),
        })
        .unwrap()
    }
    fn intent(root: &MainPublicRoot, bind: &str, roles: &BootstrapRoles, mint: &Keypair) {
        use anchor_lang::prelude::Pubkey;
        // Exact named PUBLIC ELF is the launcher's existing SBF input.
        let elf_path =
            PathBuf::from(std::env::var("SBF_OUT_DIR").expect("explicit public SBF_OUT_DIR"))
                .join("flashpoint_market.so");
        let elf = fs::read(&elf_path).expect("existing public ELF only");
        assert!(elf.len() >= 7 && &elf[..7] == b"\x7fELF\x02\x01\x01");
        let pd = |seed: &[u8]| {
            Pubkey::find_program_address(&[seed], &market_client::ID)
                .0
                .to_string()
        };
        let input = json!({"schema_version":1,"profile":{"schemaVersion":1,
            "programAddress":market_client::ID.to_string(),"configAddress":pd(market_client::state::seeds::CONFIG),
            "mintAddress":mint.pubkey().to_string(),"elfSha256":crate::replay::hex_digest(digest_bytes(&elf)),
            "elfByteLength":elf.len(),"abiSha256":crate::replay::hex_digest(crate::indexer::run::abi_digest()),
            "roles":{"admin":roles.admin.pubkey().to_string(),"creatorAuthority":roles.creator.to_string(),
                "resolverAuthority":roles.resolver.to_string(),"pauserAuthority":roles.pauser.to_string()},
            "treasuryDestination":roles.treasury.pubkey().to_string(),"referralVault":pd(market_client::state::seeds::REFERRAL_VAULT),
            "upgradeAuthority":roles.admin.pubkey().to_string()},"api_endpoint":format!("http://{bind}"),
            "run_selection":{"run_id":"1","match_id":"england-argentina-2026",
                "source_digest":"1793590b8a8462841f37b8e55dadcb58aa58696f8d700c3f870a213b8d8b2c89"}});
        fs::write(
            root.0.join(".local/fp005/owned-intent.json"),
            serde_json::to_vec(&input).unwrap(),
        )
        .unwrap();
    }

    fn main_public_pins(
        server: &LocalApiServer,
        budget: &MainBudget,
        roles: &BootstrapRoles,
        startup: &OwnedMainStartupData,
    ) -> DrainResult<PublicPins> {
        budget.remaining()?;
        assert_eq!(
            server.bootstrap.profile.digest(),
            startup.native_profile_digest
        );
        assert_eq!(server.bootstrap.profile.bindings(), &startup.bindings);
        Ok(PublicPins {
            candidate: digest_bytes(include_bytes!("main.rs")),
            elf: startup.bindings.elf_digest,
            genesis: startup.genesis,
            program: market_client::ID.to_bytes(),
            instance: startup.native_profile_digest,
            admin: roles.admin.pubkey().to_bytes(),
            buyer: roles.buyer.pubkey().to_bytes(),
        })
    }
    fn actual_main_start(
        server: &mut LocalApiServer,
        budget: &MainBudget,
        token: &str,
        deadline: Instant,
    ) -> DrainResult<HttpData> {
        http_until(
            server,
            budget,
            "POST",
            "/v1/demo/runs",
            Some(&json!({"match_id":"england-argentina-2026",
            "source_digest":crate::replay::hex_digest(server.bootstrap.selection.source_digest),
            "run_id":"1","request_id":"main-genuine-first-start","expected_cursor":"0","consent_version":1})),
            Some(token),
            deadline,
        )
    }

    fn client_work(
        server: &mut LocalApiServer,
        budget: &MainBudget,
        roles: &BootstrapRoles,
        startup: &OwnedMainStartupData,
    ) -> DrainResult<()> {
        use crate::{
            events::ActionV1, planner::CommandActionV1, store::TransportState,
        };
        use market_client::templates::FullTermsV1;
        let pins = main_public_pins(server, budget, roles, startup)?;
        let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
        let token = auth(server, budget, &mut kernel, &pins)?;
        let started = actual_main_start(
            server,
            budget,
            &token,
            budget.started + Duration::from_secs(CLIENT_CAP_SECONDS),
        )?;
        assert_eq!(started.status, 200, "MAIN_ACTUAL_HTTP_START_REQUIRED");
        assert!(
            server.owned.as_ref().unwrap().history.is_some(),
            "MAIN_OWNED_START_HISTORY_REQUIRED"
        );
        assert_eq!(text(&started.body, "cursor")?, "0");
        assert!(started.body["intents"].as_array().unwrap().is_empty());
        let start_ms = decimal(&started.body, "start_ms")?;
        let goal = server
            .manifest
            .rows()
            .iter()
            .find(|row| matches!(row.action, ActionV1::Goal))
            .unwrap()
            .clone();
        assert!(goal.clock_ms == FIRST_GOAL_MS && goal.seq == 6);
        let mut first_goal_slot = None;
        let mut last_public_progress = Instant::now();
        let mut next_clock = Instant::now();
        let context = loop {
            budget.remaining()?;
            server.serve_ready()?;
            if Instant::now() >= next_clock {
                let floor = server
                    .runner
                    .store()
                    .context_floor()
                    .map_err(|_| DrainError::Storage)?;
                let owner = &mut server.owned.as_mut().unwrap().owner;
                let native = owner
                    .observe_original_demo_context(&server.bootstrap.profile, 0, floor)
                    .map_err(|_| DrainError::Chain)?;
                let context = native.original().context().clone();
                let native_ms = context.unix_ms();
                if native_ms >= start_ms + FIRST_GOAL_MS {
                    let first_goal_slot = *first_goal_slot.get_or_insert(context.context_slot());
                    if context.context_slot() >= first_goal_slot + 20 {
                        break context;
                    }
                }
                if last_public_progress.elapsed() >= Duration::from_secs(60) {
                    println!(
                        "FP005_MAIN_PROGRESS {}",
                        json!({"schema":"fp005.main-genuine-progress/v1",
                        "evidence_class":"simulated","completed_n":0,"child_pid":startup.child_pid,
                        "start_ms":start_ms.to_string(),"native_ms":native_ms.to_string(),
                        "goal_offset_ms":FIRST_GOAL_MS.to_string(),"context_slot":context.context_slot().to_string(),
                        "elapsed_ms":budget.started.elapsed().as_millis().to_string()})
                    );
                    last_public_progress = Instant::now();
                }
                next_clock = Instant::now() + Duration::from_secs(5);
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        // Expiring auth is recaptured by actual HTTP; the native start/schedule
        // and whole-run budget retain their original epochs.
        let token = auth(server, budget, &mut kernel, &pins)?;
        let desired = server
            .runner
            .store()
            .preview_demo_advance(
                1,
                &server.manifest,
                &server.bootstrap.profile,
                &context,
                goal.seq,
            )
            .map_err(|_| DrainError::Context)?;
        let source_prefix = crate::public_replay::preview_prefix(
            &server.manifest,
            decimal(&started.body, "fixture_id")?,
            crate::public_replay::PlaybackSchedule {
                start_ms,
                observed_ms: context.unix_ms(),
            },
            goal.seq,
        )
        .map_err(|_| DrainError::Context)?;
        assert_eq!(source_prefix.config.ttl_ms, 300_000);
        let advance = http(
            server,
            budget,
            "POST",
            "/v1/demo/runs/1/advance",
            Some(&json!({
            "request_id":"main-genuine-first-goal","expected_cursor":"0","through_seq":goal.seq.to_string(),
            "consent_version":1})),
            Some(&token),
        )?;
        assert_eq!(advance.status, 200, "MAIN_ACTUAL_HTTP_ADVANCE_REQUIRED");
        assert_eq!(text(&advance.body, "start_ms")?, start_ms.to_string());
        let mut selected = None;
        for row in advance.body["intents"]
            .as_array()
            .ok_or(DrainError::Context)?
        {
            let id = hex32(text(row, "intent_id")?)?;
            let intent = server
                .runner
                .store()
                .intent(id)
                .map_err(|_| DrainError::Storage)?
                .ok_or(DrainError::Intent)?;
            let command =
                planner::decode_command(&intent.command).map_err(|_| DrainError::Intent)?;
            if let CommandActionV1::CreateThenPause {
                admission_deadline_slot,
            } = &command.action
            {
                assert_eq!(
                    *admission_deadline_slot,
                    command.basis.context_slot + 20,
                    "MAIN_ACTUAL_OWNED_POLICY20_REQUIRED"
                );
                assert!(desired
                    .markets
                    .iter()
                    .any(|market| market.original_terms == command.original_terms));
                let terms = FullTermsV1::decode(&command.original_terms)
                    .map_err(|_| DrainError::Context)?;
                assert_eq!(terms.opening_clock, FIRST_GOAL_MS);
                assert_eq!(terms.local_finality_policy_version, 1);
                selected = Some((id, command));
                break;
            }
        }
        let (id, command) = selected.expect("MAIN_FIRST_GOAL_NATIVE_CREATE_REQUIRED");
        let base = format!(
            "/v1/demo/runs/1/intents/{}",
            crate::replay::hex_digest(id)
        );
        let prepared = http(
            server,
            budget,
            "POST",
            &format!("{base}/prepare"),
            Some(&json!({
            "consent_version":1,"expected_cursor":goal.seq.to_string(),"compute_unit_price_micro_lamports":"0"})),
            Some(&token),
        )?;
        assert_eq!(prepared.status, 200, "MAIN_ACTUAL_HTTP_PREPARE_REQUIRED");
        let preparation = prepared.body;
        assert_eq!(
            text(&preparation, "profile_digest")?,
            crate::replay::hex_digest(startup.native_profile_digest)
        );
        assert_eq!(text(&preparation, "endpoint")?, startup.endpoint);
        assert_eq!(
            text(&preparation, "intent_id")?,
            crate::replay::hex_digest(id)
        );
        assert_eq!(
            preparation["original_intent"],
            advance.body["intents"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["intent_id"] == preparation["intent_id"])
                .unwrap()
                .clone()
        );
        let b = &startup.bindings;
        let market_roles = reconcile::demo_market_roles(&server.bootstrap.profile);
        let public = PublicContext {
            fee_payer: pins.admin,
            creation_payer: pins.admin,
            creator: b.roles.creator,
            resolver: b.roles.resolver,
            pauser: b.roles.pauser,
            usdc_mint: b.mint,
            rent_refund_to: market_roles.rent_refund_to,
            admin: b.roles.admin,
            compute_unit_price_micro_lamports: 0,
        };
        let blockhash: [u8; 32] = bs58::decode(text(&preparation, "blockhash")?)
            .into_vec()
            .map_err(|_| DrainError::Context)?
            .try_into()
            .map_err(|_| DrainError::Context)?;
        let message = command_message(&command, &public, blockhash).map_err(DrainError::Sender)?;
        assert_eq!(
            crate::replay::hex_digest(digest_bytes(&message.serialize())),
            text(&preparation, "expected_message_sha256")?
        );
        let unsigned = bincode::serialize(&solana_transaction::Transaction::new_unsigned(message))
            .map_err(|_| DrainError::Context)?;
        let mut expected = kernel
            .expect_lifecycle(KnownWallet::Admin, &command, &public, blockhash)
            .map_err(|_| DrainError::Context)?;
        let signatures_before = kernel.signing_calls();
        let signed = kernel
            .sign_lifecycle(&mut expected, &pins, pins.admin, &unsigned)
            .map_err(|_| DrainError::Context)?;
        assert_eq!(kernel.signing_calls(), signatures_before + 1);
        let submit = json!({"preparation_id":text(&preparation,"preparation_id")?,"wire_base64":STANDARD.encode(&signed.packet)});
        let submitted = http(
            server,
            budget,
            "POST",
            &format!("{base}/submit"),
            Some(&submit),
            Some(&token),
        )?;
        assert_eq!(submitted.status, 200, "MAIN_ACTUAL_HTTP_SUBMIT_REQUIRED");
        assert_eq!(submitted.body["preparation"], preparation);
        let terminal = loop {
            budget.remaining()?;
            let retried = http(
                server,
                budget,
                "POST",
                &format!("{base}/submit"),
                Some(&submit),
                Some(&token),
            )?;
            assert_eq!(retried.status, 200, "MAIN_ORIGINAL_SIGNED_RETRY_REQUIRED");
            assert_eq!(retried.body["preparation"], preparation);
            assert_eq!(
                text(&retried.body, "signature")?,
                signed.signature.to_string()
            );
            assert_eq!(
                text(&retried.body, "wire_sha256")?,
                crate::replay::hex_digest(digest_bytes(&signed.packet))
            );
            assert_eq!(kernel.signing_calls(), signatures_before + 1);
            if retried.body["transport"] == "FinalizedSuccess"
                && retried.body["accounts_satisfied"] == true
            {
                break retried.body;
            }
            assert!(!matches!(
                retried.body["transport"].as_str(),
                Some("Conflict" | "FinalizedError" | "ExpiredUnresolved")
            ));
            std::thread::sleep(Duration::from_millis(50));
        };
        let held_intent = server
            .runner
            .store()
            .intent(id)
            .map_err(|_| DrainError::Storage)?
            .unwrap();
        assert_eq!(
            held_intent.command,
            planner::encode_command(&command).map_err(|_| DrainError::Intent)?
        );
        assert_eq!(held_intent.transport, TransportState::FinalizedSuccess);
        assert!(held_intent.attempted && held_intent.finalized_accounts_satisfied);
        let stored = held_intent.signed.as_ref().unwrap();
        assert_eq!(stored.bytes, signed.packet);
        let exact_signature: [u8; 64] = signed
            .signature
            .as_ref()
            .try_into()
            .map_err(|_| DrainError::Context)?;
        assert_eq!(stored.signature, exact_signature);
        assert_eq!(stored.blockhash, blockhash);
        assert_eq!(
            stored.last_valid_block_height,
            decimal(&preparation, "last_valid_block_height")?
        );
        let current_deadline = (Instant::now() + Duration::from_secs(60))
            .min(budget.started + Duration::from_secs(CLIENT_CAP_SECONDS));
        let mut current_connections = 0usize;
        let mut current_health200 = 0usize;
        let mut financial_http200 = 0usize;
        let mut financial_nonempty_rows = 0usize;
        let current = loop {
            budget.remaining()?;
            if Instant::now() >= current_deadline || current_connections >= 120 {
                println!(
                    "FP005_MAIN_CURRENT_EXHAUSTED {}",
                    json!({"current_connections":current_connections,
                    "current_health200":current_health200,"financial_http200":financial_http200,
                    "financial_nonempty_rows":financial_nonempty_rows,"historical_full":server.main_test_counts.full_ticks,
                    "current_installs":server.main_test_counts.installs,"completed_n":0})
                );
                return Err(DrainError::Context);
            }
            assert!(current_connections < 120);
            current_connections += 1;
            let health = http_until(
                server,
                budget,
                "GET",
                "/health",
                None,
                None,
                current_deadline,
            )?;
            assert!(
                matches!(health.status, 200 | 503),
                "MAIN_CURRENT_HEALTH_UNEXPECTED_STATUS"
            );
            if health.status == 200 {
                current_health200 += 1;
            }
            if current_connections >= 120 {
                continue;
            }
            current_connections += 1;
            let history = http_until(
                server,
                budget,
                "GET",
                "/v1/history?period=all-time&limit=1",
                None,
                None,
                current_deadline,
            )?;
            if history.status == 200 {
                financial_http200 += 1;
                financial_nonempty_rows += usize::from(
                    !history.body["rows"]
                        .as_array()
                        .ok_or(DrainError::Context)?
                        .is_empty(),
                );
                if current_health200 > 0 {
                    break history.body;
                }
                continue;
            }
            assert_eq!(
                history.status, 503,
                "MAIN_STRICT_CURRENT_UNAVAILABLE_IS_503"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(
            server.main_test_counts.full_ticks > 0,
            "MAIN_ACTUAL_FULL_BRANCH_REQUIRED"
        );
        assert!(
            server.main_test_counts.installs > 0,
            "MAIN_ACTUAL_CURRENT_INSTALL_REQUIRED"
        );
        let index = server
            .runner
            .store()
            .index_snapshot()
            .map_err(|_| DrainError::Storage)?;
        assert!(index.canonical_count > 0 && !index.events.is_empty());
        let coverage: Value =
            serde_json::from_slice(&index.coverage).map_err(|_| DrainError::Context)?;
        assert_eq!(coverage["complete"], true);
        assert_eq!(coverage["origin_admitted"], true);
        assert_eq!(coverage["origin"]["proof"]["kind"], "local-genesis");
        assert_eq!(
            coverage["origin"]["binding"]["genesis"],
            json!(startup.genesis)
        );
        let first = server
            .owned
            .as_ref()
            .unwrap()
            .owner
            .public_genesis()
            .map_err(|_| DrainError::Chain)?;
        assert_eq!(first.path, startup.first_path);
        assert_eq!(first.sha256, startup.first_sha256);
        assert_eq!(first.byte_length, startup.first_bytes);
        let first_again = server
            .owned
            .as_ref()
            .unwrap()
            .owner
            .public_genesis_bytes()
            .map_err(|_| DrainError::Chain)?;
        assert_eq!(
            crate::replay::hex_digest(digest_bytes(&first_again)),
            startup.first_sha256
        );
        // Record the immutable canonical cut separately from actual HTTP200.
        // No physical-send counter is exposed by this admitted Main owner.
        println!(
            "FP005_MAIN_GENUINE_RESULT {}",
            json!({"schema":"fp005.main-genuine-result/v1","evidence_class":"simulated",
            "main_source_sha256":crate::replay::hex_digest(pins.candidate),"child_pid":startup.child_pid,
            "native_profile_digest":crate::replay::hex_digest(startup.native_profile_digest),
            "first_sha256":startup.first_sha256,"first_bytes":startup.first_bytes,
            "original_start_ms":start_ms.to_string(),"first_goal_ms":FIRST_GOAL_MS.to_string(),"native_admission_window_slots":20,
            "historical_full":server.main_test_counts.full_ticks,"current_installs":server.main_test_counts.installs,
            "current_install_refusals":server.main_test_counts.install_refusals,"current_http200":true,
            "current_connections":current_connections,"current_health200":current_health200,
            "financial_http200":financial_http200,"financial_nonempty_rows":financial_nonempty_rows,
            "request_queued_completeness":"UNKNOWN","normal_n":0,"purchase_current_n":0,
            "canonical_events":index.events.len(),"canonical_count":index.canonical_count.to_string(),
            "coverage_sha256":crate::replay::hex_digest(digest_bytes(&index.coverage)),
            "current_body_sha256":crate::replay::hex_digest(digest_bytes(&serde_json::to_vec(&current).unwrap())),
            "terminal_observation_context_slot":terminal["observation_context_slot"],"lifecycle_signatures":1,
            "physical_send_count":null,"physical_send_count_evidence":"UNKNOWN","elapsed_ms":budget.started.elapsed().as_millis().to_string()})
        );
        let installed_count = server.main_test_counts.installs;
        let before_current=server.api.retained_current_read_data(pins.admin).map_err(|_|DrainError::Chain)?;
        let current_before=decimal(&before_current["health"],"context_slot")?;
        stopped_view_semantics(before_current,index.watermark)?;
        // A newer finalized Clock is an observation, not proof that the
        // historical FULL cut changed or that the next account bank equals it.
        let observed_slot=loop {
            budget.remaining()?;
            let owner=&mut server.owned.as_mut().ok_or(DrainError::Chain)?.owner;
            let original=owner.observe_original_demo_context(&server.bootstrap.profile,0,current_before).map_err(|_|DrainError::Chain)?;
            owner.validate_original_demo_context(&server.bootstrap.profile,&original).map_err(|_|DrainError::Chain)?;
            let slot=original.original().context().context_slot();
            if slot>current_before {break slot;}
            std::thread::sleep(Duration::from_millis(50));
        };
        let advanced = http(
            server,
            budget,
            "GET",
            "/v1/history?period=all-time&limit=1",
            None,
            None,
        )?;
        let after_slots=if advanced.status == 200 {
            let after = server
                .runner
                .store()
                .index_snapshot()
                .map_err(|_| DrainError::Storage)?;
            if after.watermark<index.watermark || advanced.body["commitment"]!="finalized"
                || decimal(&advanced.body,"as_of")?!=after.watermark{return Err(DrainError::Context);}
            let bodies=server.api.retained_current_read_data(pins.admin).map_err(|_|DrainError::Chain)?;
            let current=decimal(&bodies["health"],"context_slot")?;
            stopped_view_semantics(bodies,after.watermark)?;
            Some((after.watermark,current))
        } else {
            assert_eq!(advanced.status,503,"MAIN_CLOCK_ADVANCE_MUST_NOT_RETURN_OTHER_STATUS");None
        };
        println!(
            "FP005_MAIN_ADVANCED_T {}",
            json!({"historical_watermark_before":index.watermark.to_string(),
            "current_context_slot_before":current_before.to_string(),"observed_native_clock_slot":observed_slot.to_string(),
            "historical_watermark_after":after_slots.map(|(historical,_)|historical.to_string()),
            "current_context_slot_after":after_slots.map(|(_,current)|current.to_string()),
            "http_status":advanced.status,"clock_advanced_http503_n":usize::from(advanced.status==503),
            "new_actual_install_n":server.main_test_counts.installs-installed_count})
        );
        // The advanced-T control may have withdrawn its old view. Require a
        // fresh genuine TCP200, then retain THAT installed view across stop.
        // Reuse this test's original dual-clock cap and Main/indexer owners.
        let stop_deadline = (Instant::now() + Duration::from_secs(60))
            .min(budget.started + Duration::from_secs(CLIENT_CAP_SECONDS));
        let mut live_connections = 0usize;
        let (live, live_http_elapsed) = loop {
            budget.remaining()?;
            if Instant::now() >= stop_deadline || live_connections >= 120 {
                return Err(DrainError::Context);
            }
            live_connections += 1;
            let began = Instant::now();
            let live = http_until(
                server, budget, "GET", "/v1/history?period=all-time", None, None,
                (began + std::time::Duration::from_secs(2)).min(stop_deadline),
            )?;
            if live.status == 200 {
                break (live, began.elapsed());
            }
            assert_eq!(live.status, 503, "MAIN_STOP_WAITING_CURRENT_MUST_BE_503");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(live.status, 200, "MAIN_STOP_LIVE_HTTP200_REQUIRED");
        let live_financial_rows = live.body["rows"].as_array().ok_or(DrainError::Context)?.len();
        let before_stop = server.api.retained_current_read_data(pins.admin)
            .map_err(|_| DrainError::Chain)?;
        let historical=server.runner.store().index_snapshot().map_err(|_|DrainError::Storage)?.watermark;
        let before_semantics = stopped_view_semantics(before_stop.clone(),historical)?;
        let mut live_bodies = before_stop;
        live_bodies["history"] = live.body;
        assert_eq!(stopped_view_semantics(live_bodies,historical)?, before_semantics,
            "MAIN_STOP_LIVE_HTTP_BODY_MUST_MATCH_HELD_VIEW");
        let api_address = server.api.local_addr().map_err(|_| DrainError::Chain)?;
        let before_installs = server.main_test_counts.installs;
        server
            .owned
            .as_mut()
            .unwrap()
            .owner
            .close_observer_probes()
            .map_err(|_| DrainError::Chain)?;
        let (closed_pid, closed_status, probes_closed) = {
            let owner = &mut server.owned.as_mut().unwrap().owner;
            owner.stop_retained().map_err(|_| DrainError::Chain)?;
            assert!(owner.retained_native_stopped().map_err(|_| DrainError::Chain)?,
                "MAIN_STOP_SAME_NATIVE_HOLDER_REAPED_REQUIRED");
            owner.closed_group_receipt_for_test().ok_or(DrainError::Chain)?
        };
        assert_eq!(closed_pid, startup.child_pid, "MAIN_STOP_ORIGINAL_CHILD_REQUIRED");
        assert!(probes_closed, "MAIN_STOP_OBSERVER_PROBES_CLOSED_REQUIRED");
        let held_after_stop = server.api.retained_current_read_data(pins.admin)
            .map_err(|_| DrainError::Chain)?;
        assert_eq!(stopped_view_semantics(held_after_stop,historical)?, before_semantics,
            "MAIN_STOP_SAME_VIEW_HELD_REQUIRED");
        assert_eq!(server.main_test_counts.installs, before_installs);
        assert_eq!(server.api.local_addr().map_err(|_| DrainError::Chain)?, api_address);
        let floor = server
            .runner
            .store()
            .context_floor()
            .map_err(|_| DrainError::Storage)?;
        assert!(
            server
                .owned
                .as_mut()
                .unwrap()
                .owner
                .observe_original_demo_context(&server.bootstrap.profile, 0, floor)
                .is_err(),
            "MAIN_STOPPED_OWNER_NATIVE_OBSERVATION_MUST_REFUSE"
        );
        let stopped_began = Instant::now();
        let stopped = http_until(
            server, budget, "GET", "/v1/history?period=all-time", None, None,
            (stopped_began + std::time::Duration::from_secs(2)).min(stop_deadline),
        )?;
        assert_eq!(stopped.status, 503, "MAIN_STOPPED_OWNER_ACTUAL_TCP503_REQUIRED");
        assert!(server.api.retained_current_read_data(pins.admin).is_err(),
            "MAIN_STOPPED_OWNER_API_VIEW_WITHDRAWN_REQUIRED");
        println!(
            "FP005_MAIN_STOP {}",
            json!({"schema":"fp005.main-genuine-stopped-native/v1","evidence_class":"simulated","n":1,
            "stop_refusal":"actual_http503","financial_current200_n":0,"http503_n":1,
            "live_http200_n":1,"live_financial_rows":live_financial_rows,"same_installed_view_held_after_stop":true,
            "native_child_pid":closed_pid,"native_exit_status":closed_status.to_string(),
            "observer_probes_closed":probes_closed,"native_observation_refused":true,"api_current_view_withdrawn":true,
            "api_address":api_address.to_string(),"live_connections":live_connections,
            "live_http_elapsed_ms":live_http_elapsed.as_millis().to_string(),
            "stopped_http_elapsed_ms":stopped_began.elapsed().as_millis().to_string(),
            "held_view_semantics_sha256":crate::replay::hex_digest(digest_bytes(&serde_json::to_vec(&before_semantics).unwrap())),
            "unattended_cli_shutdown":"OPEN"})
        );
        Ok(())
    }

    #[test]
    fn setup_returned_error_poisons_successful_wait() {
        std::thread::scope(|scope| {
            assert!(
                finish_owned_main_setup(Ok(()), Some(scope.spawn(|| Err(DrainError::Chain))))
                    .is_err()
            );
        });
    }
    #[test]
    fn setup_panic_is_joined_and_poisons_successful_wait() {
        std::thread::scope(|scope| {
            assert!(finish_owned_main_setup(
                Ok(()),
                Some(scope.spawn(|| panic!("synthetic setup failure")))
            )
            .is_err());
        });
    }
    #[test]
    fn strict_wait_refusal_is_not_reclassified_as_missing_config() {
        std::thread::scope(|scope| {
            assert!(matches!(
                finish_owned_main_setup(Err(DrainError::Context), Some(scope.spawn(|| Ok(())))),
                Err(DrainError::Context)
            ));
        });
        assert!(matches!(
            owned_setup_remaining(Duration::from_secs(180), Duration::from_secs(180)),
            Err(DrainError::Context)
        ));
    }
    #[test]
    fn error_and_caught_panic_always_reach_consuming_close() {
        for mode in 0..3 {
            let order = Arc::new(Mutex::new(Vec::new()));
            let close_order = Arc::clone(&order);
            let (outcome, closed) = retain_owner_through_client(
                Arc::clone(&order),
                |owner| -> DrainResult<()> {
                    owner.lock().unwrap().push("client");
                    match mode {
                        0 => Ok(()),
                        1 => Err(DrainError::Chain),
                        _ => panic!("synthetic client panic"),
                    }
                },
                move |_| {
                    close_order.lock().unwrap().push("consuming close");
                    Ok(())
                },
            );
            assert!(closed.is_ok());
            assert_eq!(*order.lock().unwrap(), vec!["client", "consuming close"]);
            match mode {
                0 => assert!(outcome.unwrap().is_ok()),
                1 => assert!(outcome.unwrap().is_err()),
                _ => assert!(outcome.is_err()),
            }
        }
    }
    #[test]
    fn native_and_client_budgets_retain_original_dual_clock() {
        assert_eq!(NATIVE_RUNNER_CAP_SECONDS, 4_500);
        assert_eq!(
            main_remaining(Duration::from_secs(4_199), Duration::from_secs(4_199)).unwrap(),
            Duration::from_secs(1)
        );
        assert!(main_remaining(Duration::from_secs(4_200), Duration::from_secs(4_200)).is_err());
        assert!(main_remaining(Duration::from_secs(1), Duration::from_secs(3)).is_err());
    }
    #[test]
    fn approved_goal_source_keeps_55_minutes_and_ttl() {
        let source = replay();
        let manifest = source
            .manifests
            .iter()
            .find(|m| m.match_id == "england-argentina-2026")
            .unwrap();
        let goal = manifest
            .rows()
            .iter()
            .find(|r| matches!(r.action, crate::events::ActionV1::Goal))
            .unwrap();
        assert_eq!(goal.seq, 6);
        assert_eq!(goal.clock_ms, FIRST_GOAL_MS);
        let preview = crate::public_replay::preview_prefix(
            manifest,
            9_223_372_036_854_775_808,
            crate::public_replay::PlaybackSchedule {
                start_ms: 1_000_000,
                observed_ms: 1_000_000 + FIRST_GOAL_MS,
            },
            goal.seq,
        )
        .unwrap();
        assert_eq!(preview.config.ttl_ms, 300_000);
    }

    // Timer data only: these fields grant no issuer, witness or admission.
    struct MainCostSpan {
        started: Instant,
        utc: SystemTime,
    }
    impl MainCostSpan {
        fn new() -> Self {
            Self {
                started: Instant::now(),
                utc: SystemTime::now(),
            }
        }
        fn pair(&self) -> DrainResult<(Duration, Duration)> {
            Ok((
                self.started.elapsed(),
                SystemTime::now()
                    .duration_since(self.utc)
                    .map_err(|_| DrainError::Context)?,
            ))
        }
        fn data(&self) -> DrainResult<Value> {
            let (elapsed, wall) = self.pair()?;
            Ok(
                json!({"continuous_ms":elapsed.as_millis().to_string(),"utc_ms":wall.as_millis().to_string()}),
            )
        }
    }
    fn cost_body_check(budget: &MainBudget, span: &MainCostSpan) -> DrainResult<()> {
        budget.remaining()?;
        let (elapsed, wall) = span.pair()?;
        if elapsed.abs_diff(wall) > Duration::from_secs(1)
            || elapsed.max(wall) >= Duration::from_secs(30)
        {
            return Err(DrainError::Context);
        }
        Ok(())
    }
    #[derive(Default)]
    struct MainCostData {
        setup: Option<Value>,
        native_capture: Option<Value>,
        single_validation: Option<Value>,
        auth: Option<Value>,
        start_roundtrip: Option<Value>,
        status_history: Option<Value>,
        body: Option<Value>,
        native_clock: Option<Value>,
        start_status: Option<u16>,
        held_history: Option<bool>,
        budget_qualification: Option<bool>,
    }
    fn cost_diagnostic_client(
        server: &mut LocalApiServer,
        budget: &MainBudget,
        roles: &BootstrapRoles,
        startup: &OwnedMainStartupData,
        setup_span: &MainCostSpan,
        cost: &mut MainCostData,
    ) -> DrainResult<()> {
        cost.setup = Some(setup_span.data()?);
        let body_span = MainCostSpan::new();
        let deadline = body_span.started + Duration::from_secs(30);
        // Final body timing is retained even for a returned refusal. Original
        // panics stay with the common owner's unwind/consuming-close boundary.
        let work = (|| -> DrainResult<()> {
            cost_body_check(budget, &body_span)?;
            let pins = main_public_pins(server, budget, roles, startup)?;
            let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
            let floor = server
                .runner
                .store()
                .context_floor()
                .map_err(|_| DrainError::Storage)?;
            cost_body_check(budget, &body_span)?;
            let capture_span = MainCostSpan::new();
            let original = server
                .owned
                .as_mut()
                .ok_or(DrainError::Context)?
                .owner
                .observe_original_demo_context(&server.bootstrap.profile, 0, floor);
            cost.native_capture = Some(capture_span.data()?);
            cost_body_check(budget, &body_span)?;
            let original = original.map_err(|_| DrainError::Chain)?;
            cost_body_check(budget, &body_span)?;
            let validation_span = MainCostSpan::new();
            let validated = server
                .owned
                .as_mut()
                .ok_or(DrainError::Context)?
                .owner
                .validate_original_demo_context(&server.bootstrap.profile, &original);
            cost.single_validation = Some(validation_span.data()?);
            cost_body_check(budget, &body_span)?;
            validated.map_err(|_| DrainError::Chain)?;
            let context = original.original().context();
            let clock: anchor_lang::solana_program::clock::Clock = bincode::deserialize(
                &original.original().exchange().snapshot().accounts[5]
                    .as_ref()
                    .ok_or(DrainError::Context)?
                    .data,
            )
            .map_err(|_| DrainError::Context)?;
            cost.native_clock = Some(json!({"context_slot":context.context_slot().to_string(),
                "context_unix_ms":context.unix_ms().to_string(),"slot":clock.slot.to_string(),
                "epoch":clock.epoch.to_string(),"epoch_start_timestamp":clock.epoch_start_timestamp.to_string(),
                "leader_schedule_epoch":clock.leader_schedule_epoch.to_string(),"unix_timestamp":clock.unix_timestamp.to_string()}));
            cost_body_check(budget, &body_span)?;
            let auth_span = MainCostSpan::new();
            let token = auth_until(server, budget, &mut kernel, &pins, deadline);
            cost.auth = Some(auth_span.data()?);
            cost_body_check(budget, &body_span)?;
            let token = token?;
            cost_body_check(budget, &body_span)?;
            let start_span = MainCostSpan::new();
            let started = actual_main_start(server, budget, &token, deadline);
            cost.start_roundtrip = Some(start_span.data()?);
            cost_body_check(budget, &body_span)?;
            let started = started?;
            let outcome_span = MainCostSpan::new();
            cost.start_status = Some(started.status);
            cost.held_history = Some(
                server
                    .owned
                    .as_ref()
                    .is_some_and(|owned| owned.history.is_some()),
            );
            cost.status_history = Some(outcome_span.data()?);
            cost_body_check(budget, &body_span)?;
            assert_eq!(started.status, 200, "MAIN_ACTUAL_HTTP_START_REQUIRED");
            assert!(
                server.owned.as_ref().unwrap().history.is_some(),
                "MAIN_OWNED_START_HISTORY_REQUIRED"
            );
            assert_eq!(text(&started.body, "cursor")?, "0");
            assert!(started.body["intents"].as_array().unwrap().is_empty());
            cost_body_check(budget, &body_span)?;
            Ok(())
        })();
        cost.body = Some(body_span.data()?);
        let pair = body_span.pair()?;
        cost.budget_qualification = Some(pair.0.max(pair.1) <= Duration::from_secs(2));
        work
    }

    fn with_actual_owned_main(
        work: impl FnOnce(
            &mut LocalApiServer,
            &MainBudget,
            &BootstrapRoles,
            &OwnedMainStartupData,
            &MainCostSpan,
        ) -> DrainResult<()>,
        after_close: impl FnOnce(&std::thread::Result<DrainResult<()>>),
    ) {
        let budget = MainBudget::new();
        let setup_span = MainCostSpan::new();
        let root = MainPublicRoot::new();
        let roles = BootstrapRoles::new();
        let mint = Keypair::new();
        let buyer_token = Keypair::new();
        let reservation = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let bind = reservation.local_addr().unwrap().to_string();
        drop(reservation);
        intent(&root, &bind, &roles, &mint);
        let args = owned_local_api_args(
            [
                "--db",
                ".local/fp005/main-genuine.db",
                "--bind",
                &bind,
                "--web-origin",
                WEB_ORIGIN,
                "--owned-intent",
                ".local/fp005/owned-intent.json",
            ]
            .into_iter()
            .map(OsString::from)
            .collect(),
        )
        .unwrap();
        std::thread::scope(|scope| {
            let captured = Arc::new(Mutex::new(None));
            let hook_capture = Arc::clone(&captured);
            let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .parent()
                .unwrap();
            let mut setup = |data: OwnedMainStartupData| {
                assert_eq!(data.bindings.roles, roles.expected(mint.pubkey()));
                assert_eq!(
                    data.endpoint,
                    format!(
                        "http://{}/",
                        data.endpoint
                            .strip_prefix("http://")
                            .unwrap()
                            .strip_suffix('/')
                            .unwrap()
                    )
                );
                assert_eq!(data.genesis, data.bindings.genesis);
                assert!(
                    data.child_pid > 0
                        && data.ledger_root.is_absolute()
                        && data.first_path.is_absolute()
                );
                assert_eq!(
                    data.first_bytes,
                    fs::metadata(&data.first_path).unwrap().len()
                );
                // Reserved empty DB is the only file state at the hook. No SQL
                // opener or writer reaches this scoped setup callback.
                assert_eq!(
                    fs::metadata(root.0.join(&args.configured.db))
                        .unwrap()
                        .len(),
                    0
                );
                *hook_capture.lock().unwrap() = Some(data.clone());
                let roles = &roles;
                let mint = &mint;
                let buyer_token = &buyer_token;
                Ok(scope.spawn(move || {
                    initialize_owned_main_native(data, repo, roles, mint, buyer_token)
                }))
            };
            let server = match compose_owned_local_api(&args, &root.0, replay(), Some(&mut setup)) {
                Ok(server) => server,
                Err(error) => {
                    println!(
                        "FP005_MAIN_COMPOSE_REFUSAL {}",
                        json!({"error":error.to_string(),"compose_raii_terminal_proof":"UNKNOWN"})
                    );
                    panic!("MAIN_GENUINE_COMPOSE_REQUIRED");
                }
            };
            let startup = captured.lock().unwrap().clone().unwrap();
            let (outcome, closed) = retain_owner_through_client(
                server,
                |server| work(server, &budget, &roles, &startup, &setup_span),
                LocalApiServer::close_owned_for_test,
            );
            after_close(&outcome);
            let work_status = match &outcome {
                Ok(Ok(())) => "returned_ok",
                Ok(Err(_)) => "returned_error",
                Err(_) => "caught_panic",
            };
            println!(
                "FP005_MAIN_WORK_DATA {}",
                json!({"client_outcome":work_status,
                "returned_error":outcome.as_ref().ok().and_then(|value|value.as_ref().err()).map(ToString::to_string),
                "cleanup_returned_ok":closed.is_ok()})
            );
            let closed = closed.expect("MAIN_CONSUMING_CLOSE_REQUIRED");
            println!(
                "FP005_MAIN_CLOSE {}",
                json!({"schema":"fp005.main-owned-close-data/v1","child_pid":closed.child_pid,
                "ledger_root":closed.ledger_root,"observer_probes_closed":closed.observer_probes_closed,
                "stop_retained_returned_ok":closed.stop_retained_returned_ok,"held_child_wait_method":"ClosedOwnedRun::stop_retained",
                "exit_status":closed.exit_status,"registered_pgid":closed.registered_pgid,
                "registered_group_absent":closed.registered_group_absent,"group_query_helpers_closed":closed.group_query_helpers_closed,
                "api_endpoint_refused":closed.api_endpoint_refused,"rpc_endpoint_refused":closed.rpc_endpoint_refused,
                "ledger_root_gone":closed.ledger_root_gone,"elapsed_ms":budget.started.elapsed().as_millis().to_string()})
            );
            assert!(closed.observer_probes_closed);
            assert!(closed.stop_retained_returned_ok);
            assert_eq!(closed.registered_pgid, Some(closed.child_pid));
            assert!(closed.exit_status.is_some());
            assert!(closed.registered_group_absent && closed.group_query_helpers_closed);
            assert!(
                closed.api_endpoint_refused
                    && closed.rpc_endpoint_refused
                    && closed.ledger_root_gone
            );
            match outcome {
                Ok(result) => assert!(result.is_ok(), "MAIN_CLIENT_ERROR_AFTER_CONSUMING_CLOSE"),
                Err(payload) => std::panic::resume_unwind(payload),
            }
        });
    }


    // BEGIN FP005 FRESH ROOT CHILD SESSION.
    #[cfg(any(target_os = "macos",target_os="linux"))]
    pub(super) mod root_fresh_child_session {
        use super::*;
        use std::path::Path;
        use super::super::native_main_process::{NativeFailure, NativeLane, NativeMainProcess, ReadOrder};
        use super::super::same_image_peer_qualification_controls::{configure_socket, fresh_pair};
        use std::{io, os::{fd::{AsRawFd, FromRawFd, OwnedFd}, unix::process::CommandExt},
            process::{Command, Stdio}};

        const CHILD_ID: &str = "local_rehearsal::owned_main_genuine_controls::root_fresh_child_session::actual_fresh_child_role";
        const DATA_LIMIT: usize = 256;
        const OUTPUT_LIMIT: usize = 4096;
        const READY: u8 = 0x61;
        const RELEASE: u8 = 0x62;
        const COMPLETED: u8 = 0x63;
        #[cfg(target_os="macos")]
        #[repr(C)]
        struct Timebase { numer: u32, denom: u32 }
        #[cfg(target_os="macos")]
        unsafe extern "C" {
            fn mach_continuous_time() -> u64;
            fn mach_timebase_info(info: *mut Timebase) -> i32;
        }
        #[cfg(target_os="macos")]
        struct SessionDeadline { raw: u64, numer: u32, denom: u32 }
        #[cfg(target_os="macos")]
        impl SessionDeadline {
            fn start() -> io::Result<Self> {
                let raw = unsafe { mach_continuous_time() };
                let mut scale = Timebase { numer: 0, denom: 0 };
                if unsafe { mach_timebase_info(&mut scale) } != 0 || scale.numer == 0 || scale.denom == 0 {
                    return Err(refused());
                }
                Ok(Self { raw, numer: scale.numer, denom: scale.denom })
            }
            fn elapsed(&self) -> io::Result<Duration> {
                let ticks = unsafe { mach_continuous_time() }.checked_sub(self.raw).ok_or_else(refused)?;
                let ns = u128::from(ticks).checked_mul(u128::from(self.numer)).ok_or_else(refused)?
                    / u128::from(self.denom);
                Ok(Duration::from_nanos(u64::try_from(ns).map_err(|_| refused())?))
            }
            fn check(&self) -> io::Result<()> {
                // The fixed eighteen seconds includes the first consuming close.
                if self.elapsed()? >= Duration::from_secs(18).saturating_sub(Duration::from_secs(2)) {
                    return Err(refused());
                }
                Ok(())
            }
        }
        #[cfg(target_os="linux")]
        struct SessionDeadline {raw:Duration}
        #[cfg(target_os="linux")]
        impl SessionDeadline {
            fn now()->io::Result<Duration> {
                let mut ts:libc::timespec=unsafe {std::mem::zeroed()};
                if unsafe {libc::clock_gettime(libc::CLOCK_BOOTTIME,&mut ts)}!=0 || ts.tv_sec<0 || !(0..1_000_000_000).contains(&ts.tv_nsec) {
                    return Err(refused());
                }Ok(Duration::new(ts.tv_sec as u64,ts.tv_nsec as u32))
            }
            fn start()->io::Result<Self> {Ok(Self {raw:Self::now()?})}
            fn elapsed(&self)->io::Result<Duration> {Self::now()?.checked_sub(self.raw).ok_or_else(refused)}
            fn check(&self)->io::Result<()> {if self.elapsed()?>=Duration::from_secs(16) {Err(refused())}else{Ok(())}}
        }
        fn recv_selected(socket:&OwnedFd,bytes:&mut[u8],flags:i32,peer:Option<&HeldSameImagePeer>)->io::Result<usize> {
            #[cfg(target_os="linux")] {same_image_peer_linux::receive(socket,bytes,flags,peer.ok_or_else(refused)?)}
            #[cfg(target_os="macos")] {
                let _=peer;let n=unsafe {libc::recv(socket.as_raw_fd(),bytes.as_mut_ptr().cast(),bytes.len(),flags)};
                if n<0 {Err(io::Error::last_os_error())} else {Ok(n as usize)}
            }
        }
        fn peek_selected(socket:&OwnedFd,bytes:&mut[u8],peer:Option<&HeldSameImagePeer>)->io::Result<usize> {
            recv_selected(socket,bytes,libc::MSG_PEEK,peer)
        }
        // Only an actual nonblocking EAGAIN proves an empty endpoint; any
        // refusal, other error or DATA is not quiescence.
        fn peek_would_block(result:&io::Result<usize>)->bool {
            matches!(result,Err(error) if error.kind()==io::ErrorKind::WouldBlock)
        }
        fn refused() -> io::Error { io::Error::from(io::ErrorKind::InvalidData) }
        fn transfer(socket: &OwnedFd, bytes: &mut [u8], send: bool,
            deadline: &SessionDeadline, peer:Option<&HeldSameImagePeer>) -> io::Result<()> {
            if bytes.len() > 1024 { return Err(refused()); }
            let mut offset = 0;
            while offset < bytes.len() {
                deadline.check()?;
                let event = if send { libc::POLLOUT } else { libc::POLLIN };
                let mut poll = libc::pollfd { fd: socket.as_raw_fd(), events: event, revents: 0 };
                let count = unsafe { libc::poll(&mut poll, 1, 20) };
                if count < 0 {
                    if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted { continue; }
                    return Err(io::Error::last_os_error());
                }
                if count == 0 { continue; }
                if poll.revents & (libc::POLLERR | libc::POLLNVAL) != 0
                    || (send && poll.revents & libc::POLLHUP != 0)
                    || poll.revents & event == 0 { return Err(refused()); }
                let remaining = &mut bytes[offset..];
                let count = if send {
                    #[cfg(target_os="linux")] let flags=libc::MSG_NOSIGNAL;
                    #[cfg(target_os="macos")] let flags=0;
                    unsafe { libc::send(socket.as_raw_fd(), remaining.as_ptr().cast(), remaining.len(), flags) }
                } else { match recv_selected(socket,remaining,0,peer) {
                    Ok(n)=>isize::try_from(n).map_err(|_|refused())?,
                    Err(e) if matches!(e.kind(),io::ErrorKind::WouldBlock|io::ErrorKind::Interrupted)=>continue,
                    Err(e)=>return Err(e),
                } };
                if count < 0 {
                    if matches!(io::Error::last_os_error().kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) { continue; }
                    return Err(io::Error::last_os_error());
                }
                if count == 0 { return Err(refused()); }
                offset += usize::try_from(count).map_err(|_| refused())?;
            }
            deadline.check()
        }
        fn frame_write(socket: &OwnedFd, bytes: &[u8], deadline: &SessionDeadline) -> io::Result<()> {
            if bytes.len() > DATA_LIMIT { return Err(refused()); }
            let mut length = (bytes.len() as u16).to_be_bytes();
            transfer(socket, &mut length, true, deadline,None)?;
            transfer(socket, &mut bytes.to_vec(), true, deadline,None)
        }
        fn frame_read(socket: &OwnedFd, deadline: &SessionDeadline,peer:&HeldSameImagePeer) -> io::Result<Vec<u8>> {
            let mut length = [0; 2]; transfer(socket, &mut length, false, deadline,Some(peer))?;
            let length = usize::from(u16::from_be_bytes(length));
            if length == 0 || length > DATA_LIMIT { return Err(refused()); }
            let mut bytes = vec![0; length]; transfer(socket, &mut bytes, false, deadline,Some(peer))?;
            Ok(bytes)
        }
        fn fixed_request() -> crate::store::DemoAdvanceRequest {
            crate::store::DemoAdvanceRequest { run_id: 1, request_id: "root-fresh-child-0-3".into(),
                expected_cursor: 0, through_seq: 3, consent_version: 1 }
        }
        fn request_data(sequence: u64, root: SameImageProcessBirthData,
            child: SameImageProcessBirthData) -> Vec<u8> {
            #[cfg(target_os="macos")]
            let mut bytes = {
                let mut bytes=b"FP005-FRESH-CHILD-v1".to_vec();
                for value in [sequence,u64::from(root.pid),u64::from(root.parent_pid),root.seconds,root.microseconds,
                    u64::from(child.pid),u64::from(child.parent_pid),child.seconds,child.microseconds,1,0,3,1] {
                    bytes.extend_from_slice(&value.to_be_bytes());
                }bytes
            };
            #[cfg(target_os="linux")]
            let mut bytes={
                let mut bytes=b"FP005-FRESH-CHILD-LINUX-v1".to_vec();bytes.extend_from_slice(&sequence.to_be_bytes());
                for birth in [root,child] {
                    bytes.extend_from_slice(&u64::from(birth.pid).to_be_bytes());
                    bytes.extend_from_slice(&u64::from(birth.parent_pid).to_be_bytes());
                    bytes.extend_from_slice(&birth.linux.boot);bytes.extend_from_slice(&birth.linux.start_ticks.to_be_bytes());
                }
                for value in [1u64,0,3,1] {bytes.extend_from_slice(&value.to_be_bytes());}bytes
            };
            bytes.extend_from_slice(b"root-fresh-child-0-3"); bytes
        }
        // Non-Clone, non-serializable capability. Kernel DATA is never its constructor.
        struct RootSessionCapability {
            birth: Arc<ClosedRootBirth>, sequence: u64, peer: UntrustedSameImagePeerData,
        }
        pub(super) struct RootFreshChildSession {
            core: Option<NativeMainProcess>, socket: Option<OwnedFd>, deadline: SessionDeadline,
            source_role: Option<RootSessionCapability>, sequence: u64, birth: Arc<ClosedRootBirth>,
            peer: Option<HeldSameImagePeer>, selected: Option<(u32, i32)>,
            stdout: Vec<u8>, stderr: Vec<u8>, poisoned: bool, completed: bool,
            close_end: Option<Duration>, close_unknown: bool, close_result: Option<bool>,
        }
        impl RootFreshChildSession {
            pub(super) fn new(server: &LocalApiServer) -> DrainResult<Self> {Self::new_entry(server,CHILD_ID)}
            fn new_entry(server: &LocalApiServer,child_id:&str) -> DrainResult<Self> {
                // Only the genuine closed Root's own runtime selects birth/sequence.
                let runtime = server.owned.as_ref().ok_or(DrainError::Context)?;
                if runtime.history.is_none() || runtime.root_pending.is_some() { return Err(DrainError::Context); }
                let birth = runtime.root_birth.as_ref().ok_or(DrainError::Context)?.clone();
                let sequence = runtime.root_sequence.checked_add(1).ok_or(DrainError::Context)?;
                Self::new_with_identity(birth,sequence,child_id)
            }
            fn new_with_identity(birth:Arc<ClosedRootBirth>,sequence:u64,child_id:&str)->DrainResult<Self> {
                let deadline = SessionDeadline::start().map_err(|_| DrainError::Context)?;
                let (parent, child) = fresh_pair().map_err(|_| DrainError::Context)?;
                let parent_fd = parent.as_raw_fd(); let child_fd = child.as_raw_fd();
                let mut command = Command::new(std::env::current_exe().map_err(|_| DrainError::Context)?);
                command.args(["--ignored", "--exact", child_id, "--nocapture", "--test-threads=1"])
                    .env_clear().env("LC_ALL", "C").env("RUST_BACKTRACE", "0")
                    .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
                unsafe { command.pre_exec(move || {
                    if libc::close(parent_fd) != 0 { return Err(io::Error::last_os_error()); }
                    if child_fd != 3 && libc::dup2(child_fd, 3) != 3 { return Err(io::Error::last_os_error()); }
                    let flags = libc::fcntl(3, libc::F_GETFD);
                    if flags < 0 || libc::fcntl(3, libc::F_SETFD, flags & !libc::FD_CLOEXEC) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    if child_fd != 3 && libc::close(child_fd) != 0 { return Err(io::Error::last_os_error()); }
                    Ok(())
                }); }
                let mut core = NativeMainProcess::new(); core.begin_attempt();
                let mut session = Self { core: Some(core), socket: Some(parent), deadline,
                    source_role: None, sequence, birth, peer: None, selected: None,
                    stdout: Vec::new(), stderr: Vec::new(), poisoned: false, completed: false,
                    close_end: None, close_unknown: false, close_result: None };
                let result = catch_unwind(AssertUnwindSafe(|| -> DrainResult<()> {
                    let core = session.core.as_mut().ok_or(DrainError::Context)?;
                    // The existing owner holds the actual Child BEFORE fallible checks.
                    session.selected = Some(core.spawn_and_retain(&mut command).map_err(|_| DrainError::Context)?);
                    drop(child);
                    core.configure_pipes(false).map_err(|_| DrainError::Context)?;
                    session.qualify()
                }));
                match result {
                    Ok(Ok(())) => Ok(session),
                    Ok(Err(error)) => { session.close(); Err(error) },
                    Err(payload) => { session.close(); std::panic::resume_unwind(payload) },
                }
            }
            fn qualify(&mut self) -> DrainResult<()> {
                let socket = self.socket.as_ref().ok_or(DrainError::Context)?;
                #[cfg(target_os="linux")] {
                    let selected=self.selected.ok_or(DrainError::Context)?;
                    if self.core.as_ref().ok_or(DrainError::Context)?.with_live_child(|child,group|(child.id(),group))!=Some(selected) {
                        return Err(DrainError::Context);
                    }
                    self.peer=Some(observe_same_image_peer_data(socket,selected.0,SameImagePeerRelationship::HeldChild)
                        .map_err(|_|DrainError::Context)?);
                }
                let mut ready = [0]; transfer(socket, &mut ready, false, &self.deadline,self.peer.as_ref()).map_err(|_| DrainError::Context)?;
                if ready != [READY] { return Err(DrainError::Context); }
                let pid = self.selected.ok_or(DrainError::Context)?.0;
                let core = self.core.as_ref().ok_or(DrainError::Context)?;
                if core.with_live_child(|child, group| (child.id(), group)) != self.selected { return Err(DrainError::Context); }
                #[cfg(target_os="macos")]
                let peer=observe_same_image_peer_data(socket,pid,SameImagePeerRelationship::HeldChild).map_err(|_|DrainError::Context)?;
                #[cfg(target_os="linux")]
                let peer=self.peer.take().ok_or(DrainError::Context)?;
                peer.requalify(socket,&peer.data,SameImagePeerRelationship::HeldChild).map_err(|_|DrainError::Context)?;
                self.deadline.check().map_err(|_| DrainError::Context)?;
                if peer.peer_birth.pid != pid || peer.peer_birth.parent_pid != std::process::id() {
                    return Err(DrainError::Context);
                }
                let data=peer.data.clone();self.peer=Some(peer);
                // ROOT_FRESH_CHILD_SOURCE_ROLE_ISSUER
                self.source_role=Some(RootSessionCapability {birth:self.birth.clone(),sequence:self.sequence,peer:data});
                frame_write(socket, &self.sequence.to_be_bytes(), &self.deadline).map_err(|_| DrainError::Context)
            }
            fn requalify(&self, expected: &UntrustedSameImagePeerData) -> DrainResult<()> {
                self.deadline.check().map_err(|_| DrainError::Context)?;
                let core = self.core.as_ref().ok_or(DrainError::Context)?;
                if core.with_live_child(|child, group| (child.id(), group)) != self.selected { return Err(DrainError::Context); }
                let pid = self.selected.ok_or(DrainError::Context)?.0;
                if self.peer.as_ref().ok_or(DrainError::Context)?.peer_birth.pid!=pid {return Err(DrainError::Context);}
                self.peer.as_ref().ok_or(DrainError::Context)?.requalify(self.socket.as_ref().ok_or(DrainError::Context)?,
                    expected,SameImagePeerRelationship::HeldChild).map_err(|_|DrainError::Context)?;
                self.deadline.check().map_err(|_| DrainError::Context)
            }
            fn requalify_stream(&self,expected:&UntrustedSameImagePeerData)->DrainResult<()> {
                self.deadline.check().map_err(|_|DrainError::Context)?;
                let core=self.core.as_ref().ok_or(DrainError::Context)?;
                if core.with_live_child(|child,group|(child.id(),group))!=self.selected {return Err(DrainError::Context);}
                self.peer.as_ref().ok_or(DrainError::Context)?.requalify_transport(self.socket.as_ref().ok_or(DrainError::Context)?,
                    expected,SameImagePeerRelationship::HeldChild).map_err(|_|DrainError::Context)?;
                self.deadline.check().map_err(|_|DrainError::Context)
            }
            pub(super) fn consume(&mut self, server: &mut LocalApiServer,
                policy: &crate::auth::ServerAuthPolicy, principal: &crate::auth::VerifiedWalletPrincipal,
                now: u64) -> DrainResult<crate::store::DemoRunOutcome> {
                if self.poisoned || self.core.is_none() { return Err(DrainError::Context); }
                self.poisoned = true; // Every failure, including post-commit, burns this session.
                // Causal target is exclusive to a missing source-issued role after
                // genuine physical setup. The outer catcher closes both owners.
                let capability = self.source_role.take().expect("ROOT_FRESH_CHILD_SESSION_REQUIRED");
                self.requalify(&capability.peer)?;
                let runtime = server.owned.as_ref().ok_or(DrainError::Context)?;
                if !Arc::ptr_eq(runtime.root_birth.as_ref().ok_or(DrainError::Context)?, &capability.birth)
                    || runtime.root_sequence.checked_add(1) != Some(capability.sequence)
                    || runtime.root_pending.is_some() { return Err(DrainError::Context); }
                let socket = self.socket.as_ref().ok_or(DrainError::Context)?;
                let data = frame_read(socket, &self.deadline,self.peer.as_ref().ok_or(DrainError::Context)?).map_err(|_| DrainError::Context)?;
                if data != request_data(capability.sequence, capability.peer.own_birth, capability.peer.peer_birth) {
                    return Err(DrainError::Context);
                }
                // A second request is not an outstanding request slot.
                let mut extra = [0; 1];
                if !peek_would_block(&peek_selected(socket,&mut extra,self.peer.as_ref())) { return Err(DrainError::Context); }
                self.requalify(&capability.peer)?;
                let request = fixed_request();
                // Retained Original A is issued ONLY AFTER actual peer/request admission.
                server.issue_root_advance(&request)?;
                if let Err(error) = self.requalify(&capability.peer) {
                    if let Some(runtime) = server.owned.as_mut() { drop(runtime.root_pending.take()); }
                    return Err(error);
                }
                let outcome = server.consume_root_advance(policy, principal, &request, now)?;
                // DATA child never opens durable state or claims to be keeper Main.
                self.requalify(&capability.peer)?;
                transfer(self.socket.as_ref().ok_or(DrainError::Context)?, &mut [RELEASE], true,
                    &self.deadline,self.peer.as_ref()).map_err(|_| DrainError::Context)?;
                let mut completed = [0];
                transfer(self.socket.as_ref().ok_or(DrainError::Context)?, &mut completed, false,
                    &self.deadline,self.peer.as_ref()).map_err(|_| DrainError::Context)?;
                if completed != [COMPLETED] { return Err(DrainError::Context); }
                self.completed = true;
                Ok(outcome)
            }
            pub(super) fn close(&mut self) -> bool {
                if self.core.is_none() { return self.close_result.unwrap_or(false); }
                // First absolute continuous deadline precedes socket drop, grace,
                // drain, wait and retirement. Repeated close never resets it.
                let first_elapsed = match self.deadline.elapsed() {
                    Ok(elapsed) => elapsed,
                    Err(_) => { self.close_unknown = true; Duration::from_secs(18) },
                };
                let end = *self.close_end.get_or_insert(first_elapsed
                    .saturating_add(Duration::from_secs(2)).min(Duration::from_secs(18)));
                self.source_role.take(); self.poisoned = true; drop(self.socket.take());
                let Some(mut core) = self.core.take() else { return self.close_result.unwrap_or(false); };
                let stdout = &mut self.stdout; let stderr = &mut self.stderr;
                let mut consume = |lane: NativeLane, bytes: &[u8]| {
                    let target = match lane { NativeLane::Stdout => &mut *stdout, NativeLane::Stderr => &mut *stderr,
                        _ => return Err(NativeFailure::Startup) };
                    if target.len().checked_add(bytes.len()).is_none_or(|length| length > OUTPUT_LIMIT) {
                        return Err(NativeFailure::Startup);
                    }
                    target.extend_from_slice(bytes); Ok(())
                };
                // Optional natural exit is at most 100ms INSIDE the same 2s.
                if self.completed {
                    let grace_end = first_elapsed.saturating_add(Duration::from_millis(100)).min(end);
                    while !core.terminal() && !core.unknown_custody() {
                        let elapsed = match self.deadline.elapsed() {
                            Ok(elapsed) => elapsed,
                            Err(_) => { self.close_unknown = true; break; },
                        };
                        if elapsed >= grace_end { break; }
                        core.drain(ReadOrder::Main, &mut consume); core.poll_wait();
                        if !core.terminal() {
                            std::thread::sleep(Duration::from_millis(2)
                                .min(grace_end.saturating_sub(elapsed)));
                        }
                    }
                }
                let remaining = match self.deadline.elapsed() {
                    Ok(elapsed) if elapsed < end && !self.close_unknown => end.saturating_sub(elapsed),
                    _ => { self.close_unknown = true; Duration::ZERO },
                };
                if self.close_unknown { core.fail(NativeFailure::UnknownCustody); }
                // Existing sole Child owner gets only the remaining absolute cap.
                let observation = core.close(remaining, ReadOrder::Main, &mut consume);
                core.retire_known_group(ReadOrder::Main, &mut consume);
                let child_result = !self.completed || (self.stderr.is_empty()
                    && std::str::from_utf8(&self.stdout).is_ok_and(|text|
                        text.lines().filter(|line| *line == "FP005_ROOT_FRESH_CHILD_ROLE_COMPLETE").count() == 1
                            && text.contains("test result: ok. 1 passed")));
                let native_closed = core.native_closure() && observation.waited && observation.terminal
                    && observation.group_absent == Some(true) && core.failure().is_none();
                // Charge termination, drain, wait, group query, retirement and
                // closure postcheck, including suspension, to the same deadline.
                let bounded = self.deadline.elapsed().is_ok_and(|close_now| close_now < end
                    && close_now < Duration::from_secs(18));
                if !bounded { self.close_unknown = true; core.fail(NativeFailure::UnknownCustody); }
                let closed = native_closed && child_result && bounded && !self.close_unknown;
                self.close_result = Some(closed);
                println!("FP005_ROOT_FRESH_CHILD_CLOSE PID={} PGID={} WAITED={} GROUP_ESRCH={} NATIVE_EOF={} RETIRED={} NATIVE_FAILURE={:?} UNKNOWN={} CLOSED={}",
                    self.selected.map(|value|value.0).unwrap_or(0), self.selected.map(|value|value.1).unwrap_or(0),
                    core.waited(), observation.group_absent == Some(true), core.stdout_eof() && core.stderr_eof(),
                    core.retired().is_some(), core.failure(), self.close_unknown || core.unknown_custody(), closed);
                closed
            }
        }
        impl Drop for RootFreshChildSession { fn drop(&mut self) { self.close(); } }
        const CHILD_MAIN_ID:&str="local_rehearsal::owned_main_genuine_controls::root_fresh_child_session::actual_fresh_child_main_continuation";
        const MAIN_OPENED:u8=0x71;
        const MAIN_RELEASE:u8=0x72;
        const MAIN_ACK:u8=0x73;
        const MAIN_ADMITTED:u8=0x74;
        // The actual inherited endpoint remains owned by this physical owner.
        // Its observation DATA never constructs a capability by itself.
        struct ChildMainParent {
            socket:OwnedFd,peer:HeldSameImagePeer,deadline:SessionDeadline,sequence:u64,
            lease_issued:std::cell::Cell<bool>,request_started:std::cell::Cell<Option<(Instant,Duration)>>,
        }
        impl ChildMainParent {
            fn check_deadline(&self)->crate::store::DemoControlResult<()> {
                self.deadline.check().map_err(|_|crate::store::DemoControlError::Unavailable)?;
                if self.request_started.get().is_some_and(|(start,continuous)|start.elapsed()>=Duration::from_secs(2)
                    || !self.deadline.elapsed().is_ok_and(|now|now.saturating_sub(continuous)<Duration::from_secs(2))) {
                    return Err(crate::store::DemoControlError::Unavailable);
                }Ok(())
            }
            fn requalify(&self)->crate::store::DemoControlResult<()> {
                self.check_deadline()?;
                self.peer.requalify(&self.socket,&self.peer.data,SameImagePeerRelationship::ImmediateParent)
                    .map_err(|_|crate::store::DemoControlError::Unavailable)?;self.check_deadline()
            }
            fn requalify_stream(&self)->crate::store::DemoControlResult<()> {
                self.check_deadline()?;
                self.peer.requalify_transport(&self.socket,&self.peer.data,SameImagePeerRelationship::ImmediateParent)
                    .map_err(|_|crate::store::DemoControlError::Unavailable)?;
                self.check_deadline()
            }
            fn issue_selected_lease(self:&Arc<Self>)->crate::store::DemoControlResult<SelectedMainLease> {
                self.requalify()?;
                if self.lease_issued.replace(true) {return Err(crate::store::DemoControlError::Unavailable);}
                // MAIN_ROOT_WRITER_CONTINUATION_SELECTED_LEASE_ISSUER
                Ok(SelectedMainLease {parent:self.clone(),sequence:self.sequence})
            }
            fn publish(&self,commit:crate::store::SelectedMainCommit)->crate::store::DemoControlResult<()> {
                self.requalify()?;
                let mut io=ChannelIo {socket:&self.socket,deadline:&self.deadline,peer:&self.peer};
                Store::write_selected_main_commit(&commit,&mut io,&mut ||self.requalify_stream())?;
                self.requalify()?;
                let mut ack=[0];transfer(&self.socket,&mut ack,false,&self.deadline,Some(&self.peer))
                    .map_err(|_|crate::store::DemoControlError::Unavailable)?;
                if ack!=[MAIN_ACK] {return Err(crate::store::DemoControlError::Unavailable);}
                self.requalify()
            }
        }
        // Non-Clone, non-serde. Only the actual inherited parent owner issues
        // this after native peer checks + Root retirement release + DB preimage.
        pub(crate) struct SelectedMainLease {parent:Arc<ChildMainParent>,sequence:u64}
        impl SelectedMainLease {
            pub(crate) fn spend(self,sequence:u64)->crate::store::DemoControlResult<()> {
                if sequence!=self.sequence || self.parent.request_started.get().is_some() {
                    return Err(crate::store::DemoControlError::Unavailable);
                }
                let continuous=self.parent.deadline.elapsed().map_err(|_|crate::store::DemoControlError::Unavailable)?;
                self.parent.request_started.set(Some((Instant::now(),continuous)));self.parent.requalify()
            }
        }
        struct ChannelIo<'a> {socket:&'a OwnedFd,deadline:&'a SessionDeadline,peer:&'a HeldSameImagePeer}
        impl std::io::Read for ChannelIo<'_> {
            fn read(&mut self,b:&mut [u8])->io::Result<usize> {
                let n=b.len().min(1024);transfer(self.socket,&mut b[..n],false,self.deadline,Some(self.peer))?;Ok(n)
            }
        }
        impl std::io::Write for ChannelIo<'_> {
            fn write(&mut self,b:&[u8])->io::Result<usize> {
                let n=b.len().min(1024);let mut chunk=[0;1024];chunk[..n].copy_from_slice(&b[..n]);
                transfer(self.socket,&mut chunk[..n],true,self.deadline,Some(self.peer))?;Ok(n)
            }
            fn flush(&mut self)->io::Result<()> {self.deadline.check()}
        }
        pub(super) struct RootMainContinuation {
            owned:Option<OwnedLocalApiRuntime>,runner:Option<crate::indexer::run::Runner>,bootstrap:LocalBootstrap,
            reservation:Option<crate::store::ClosedRootAdvanceReservation>,
            retirement:Option<crate::store::ClosedRootWriterRetirement>,
            retirement_error:Option<crate::store::ClosedRootWriterRetirementError>,
            api_address:Option<std::net::SocketAddr>,closed:Option<OwnedMainCloseData>,poisoned:bool,
        }
        impl RootMainContinuation {
            pub(super) fn from_server(server:LocalApiServer)->DrainResult<Self> {
                let LocalApiServer {api,runner,owned,bootstrap,indexer_health,manifest,next_tick:_,failures:_,
                    selected,main_test_counts:_}=server;
                let api_address=Some(api.local_addr().map_err(|_|DrainError::Chain)?);
                drop(api);drop(selected);drop(indexer_health);drop(manifest);
                let mut owned=owned.ok_or(DrainError::Context)?;
                let reservation=owned.root_pending.take().ok_or(DrainError::Context)?;
                drop(owned.root_late_probe.take());
                Ok(Self {owned:Some(owned),runner:Some(runner),bootstrap,reservation:Some(reservation),retirement:None,
                    retirement_error:None,api_address,closed:None,poisoned:false})
            }
            pub(super) fn retire(&mut self)->DrainResult<()> {
                if self.poisoned || self.retirement.is_some() {return Err(DrainError::Context);}
                self.poisoned=true;
                let runtime=self.owned.as_mut().ok_or(DrainError::Context)?;
                let reservation=self.reservation.as_ref().ok_or(DrainError::Context)?;
                let runner=self.runner.take().ok_or(DrainError::Context)?;
                let result=runner.into_root_writer_retirement(runtime.root_birth.as_ref().ok_or(DrainError::Context)?,
                    runtime.root_sequence,reservation,runtime.history.as_mut().ok_or(DrainError::Context)?,
                    &mut runtime.owner,&self.bootstrap.profile);
                match result {Ok(retirement)=>{self.retirement=Some(retirement);self.poisoned=false;Ok(())},
                    Err(error)=>{self.retirement_error=Some(error);Err(DrainError::Storage)}}
            }
            fn poison(&mut self) {
                self.poisoned=true;
                if let Some(history)=self.owned.as_mut().and_then(|r|r.history.as_mut()) {history.poison_selected_main();}
            }
            pub(super) fn history_control_data(&self)->DrainResult<(bool,[u8;32],usize)> {
                Ok(self.owned.as_ref().and_then(|r|r.history.as_ref()).ok_or(DrainError::Context)?.selected_main_control_data())
            }
            pub(super) fn close(&mut self)->DrainResult<OwnedMainCloseData> {
                if let Some(closed)=&self.closed {return Ok(closed.clone());}
                self.poison();drop(self.runner.take());drop(self.retirement_error.take());
                drop(self.reservation.take());drop(self.retirement.take());
                let closed=close_owned_runtime(self.owned.take().ok_or(DrainError::Context)?,self.api_address)?;
                self.closed=Some(closed.clone());Ok(closed)
            }
        }
        impl Drop for RootMainContinuation {fn drop(&mut self) {let _=self.close();}}
        #[derive(Clone,Copy,PartialEq,Eq)]
        pub(super) enum MainPhysicalControl { Positive, IdentityRefusal, Replay, EofBeforePublication, ExtraByteBeforePublication, AckDeliveryLost }
        impl MainPhysicalControl {
            fn child_id(self)->&'static str {match self {
                Self::Positive=>CHILD_MAIN_ID,
                Self::IdentityRefusal=>"local_rehearsal::owned_main_genuine_controls::root_fresh_child_session::actual_fresh_child_main_identity_refusal",
                Self::Replay=>"local_rehearsal::owned_main_genuine_controls::root_fresh_child_session::actual_fresh_child_main_one_use_replay",
                Self::EofBeforePublication=>"local_rehearsal::owned_main_genuine_controls::root_fresh_child_session::actual_fresh_child_main_eof_before_publication",
                Self::ExtraByteBeforePublication=>"local_rehearsal::owned_main_genuine_controls::root_fresh_child_session::actual_fresh_child_main_extra_byte_before_publication",
                Self::AckDeliveryLost=>"local_rehearsal::owned_main_genuine_controls::root_fresh_child_session::actual_fresh_child_main_ack_delivery_loss",
            }}
            fn child_replays(self)->bool {matches!(self,Self::Replay|Self::EofBeforePublication|Self::ExtraByteBeforePublication|Self::AckDeliveryLost)}
        }
        fn selected_main_http_request(address:std::net::SocketAddr,route:&str,body:&str,token:&str)->DrainResult<Vec<u8>> {
            selected_main_http_exchange(address,route,body,token,false)
        }
        fn selected_main_http_exchange(address:std::net::SocketAddr,route:&str,body:&str,token:&str,replay:bool)->DrainResult<Vec<u8>> {
            use std::io::{Read,Write};
            let mut stream=std::net::TcpStream::connect_timeout(&address,Duration::from_secs(2)).map_err(|_|DrainError::Chain)?;
            stream.set_read_timeout(Some(Duration::from_secs(2))).map_err(|_|DrainError::Chain)?;
            stream.set_write_timeout(Some(Duration::from_secs(2))).map_err(|_|DrainError::Chain)?;
            let bytes=format!("POST {route} HTTP/1.1\r\nHost: {address}\r\nOrigin: {WEB_ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len());
            stream.write_all(bytes.as_bytes()).map_err(|_|DrainError::Chain)?;
            let mut response=Vec::new();
            match stream.take(65537).read_to_end(&mut response) {
                Ok(_)=>{},
                Err(error) if replay && error.kind()==io::ErrorKind::ConnectionReset=>{},
                Err(_)=>return Err(DrainError::Chain),
            }
            if response.len()>65536 {return Err(DrainError::Context);}
            println!("FP005_MAIN_HTTP_STATUS NAME={}",if response.starts_with(b"HTTP/1.1 200 "){"SUCCESS"}
                else if response.starts_with(b"HTTP/1.1 400 "){"FRAME_REFUSAL"}else {"OTHER_REFUSAL"});Ok(response)
        }
        // libtest writes its `test ... ... ` prefix without a newline. The first
        // child control emission must begin a fresh line for the exact receiver.
        const MAIN_CONTROL_CHILD_PASS_LINE:&str="\nFP005_MAIN_PHYSICAL_CONTROL_CHILD_PASS";
        fn main_control_child_output_passed(stdout:&[u8],stderr:&[u8])->bool {
            stderr.is_empty() && std::str::from_utf8(stdout).is_ok_and(|text|
                text.lines().filter(|line|*line=="FP005_MAIN_PHYSICAL_CONTROL_CHILD_PASS").count()==1
                    && text.contains("test result: ok. 1 passed"))
        }
        #[test]
        fn main_control_marker_after_libtest_prefix_is_exact_and_fail_closed() {
            let capture=|line:&str|format!("running 1 test\ntest fixed_child ... {line}\n\nFP005_ROOT_FRESH_CHILD_ROLE_COMPLETE\nok\n\ntest result: ok. 1 passed; 0 failed\n");
            let actual=capture(MAIN_CONTROL_CHILD_PASS_LINE);
            assert!(main_control_child_output_passed(actual.as_bytes(),b""),"MAIN_CHILD_STANDALONE_PASS_MARKER_REQUIRED");
            let previous=capture(MAIN_CONTROL_CHILD_PASS_LINE.trim_start_matches('\n'));
            assert!(previous.lines().filter(|line|*line=="FP005_ROOT_FRESH_CHILD_ROLE_COMPLETE").count()==1);
            assert!(previous.contains("test result: ok. 1 passed"));
            assert!(!main_control_child_output_passed(previous.as_bytes(),b""));
            let duplicate=format!("{actual}FP005_MAIN_PHYSICAL_CONTROL_CHILD_PASS\n");
            assert!(!main_control_child_output_passed(duplicate.as_bytes(),b""));
            assert!(!main_control_child_output_passed(actual.as_bytes(),b"fixed child failure"));
            assert!(!main_control_child_output_passed(actual.replace("test result: ok. 1 passed","test result: FAILED").as_bytes(),b""));
            let mut invalid=vec![0xff];invalid.extend_from_slice(actual.as_bytes());
            assert!(!main_control_child_output_passed(&invalid,b""));
        }
        impl RootFreshChildSession {
            // This guard always runs, including the ordinary positive Main path.
            // Native process/code freshness does not prove a live quiescent IPC endpoint.
            fn require_main_quiescent(&self,peer:&UntrustedSameImagePeerData)->DrainResult<()> {
                self.requalify(peer)?;
                let socket=self.socket.as_ref().ok_or(DrainError::Context)?;let mut byte=[0;1];
                if !peek_would_block(&peek_selected(socket,&mut byte,self.peer.as_ref())) {return Err(DrainError::Context);}
                self.requalify(peer)
            }
            // Diagnostic scheduling only: wait for the fixed child to physically
            // shut down its endpoint AFTER writing actual complete commitDATA.
            // The ordinary guard above decides refusal; no DATA issues authority.
            fn wait_main_endpoint_eof(&self)->DrainResult<()> {
                let started=Instant::now();
                loop {
                    self.deadline.check().map_err(|_|DrainError::Context)?;
                    let mut byte=[0;1];let socket=self.socket.as_ref().ok_or(DrainError::Context)?;
                    let count=peek_selected(socket,&mut byte,self.peer.as_ref());
                    if matches!(count,Ok(0)) {return Ok(());}
                    if !peek_would_block(&count) || started.elapsed()>=Duration::from_secs(2) {return Err(DrainError::Context);}
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            fn wait_main_endpoint_extra(&self)->DrainResult<()> {
                let started=Instant::now();
                loop {
                    self.deadline.check().map_err(|_|DrainError::Context)?;
                    let mut byte=[0;1];let socket=self.socket.as_ref().ok_or(DrainError::Context)?;
                    let count=peek_selected(socket,&mut byte,self.peer.as_ref());
                    if matches!(count,Ok(1)) && byte==[0x7f] {return Ok(());}
                    if !peek_would_block(&count) || started.elapsed()>=Duration::from_secs(2) {return Err(DrainError::Context);}
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            pub(super) fn main_control_child_passed(&self)->bool {
                let passed=main_control_child_output_passed(&self.stdout,&self.stderr);
                let text=std::str::from_utf8(&self.stdout).ok();
                println!("FP005_MAIN_CHILD_CONTROL_CAPTURE STDOUT_BYTES={} STDERR_BYTES={} MARKER_MENTIONS={} MARKER_LINES={} ROLE_LINES={} TEST_OK={} CONTROL_PASS={}",
                    self.stdout.len(),self.stderr.len(),
                    text.map_or(0,|text|text.matches("FP005_MAIN_PHYSICAL_CONTROL_CHILD_PASS").count()),
                    text.map_or(0,|text|text.lines().filter(|line|*line=="FP005_MAIN_PHYSICAL_CONTROL_CHILD_PASS").count()),
                    text.map_or(0,|text|text.lines().filter(|line|*line=="FP005_ROOT_FRESH_CHILD_ROLE_COMPLETE").count()),
                    text.is_some_and(|text|text.contains("test result: ok. 1 passed")),passed);
                passed
            }
        }
        impl RootFreshChildSession {
            pub(super) fn missing_main_lease(&self)->bool {std::str::from_utf8(&self.stderr).is_ok_and(|text|text.contains("MAIN_ROOT_WRITER_CONTINUATION_REQUIRED"))}
            pub(super) fn main_panic_location(&self)->Option<String> {
                let text=std::str::from_utf8(&self.stderr).ok()?;
                for line in text.lines() {
                    if let Some((_,location))=line.split_once("panicked at crates/keeper/src/local_rehearsal.rs:") {
                        if location.len()<=32 && location.bytes().all(|b|b.is_ascii_digit() || b==b':') {return Some(location.to_owned());}
                    }
                }None
            }
            pub(super) fn new_main(root:&RootMainContinuation)->DrainResult<Self> {
                Self::new_main_control(root,MainPhysicalControl::Positive)
            }
            pub(super) fn new_main_control(root:&RootMainContinuation,control:MainPhysicalControl)->DrainResult<Self> {
                if root.poisoned || root.runner.is_some() || root.retirement.is_none() {return Err(DrainError::Context);}
                let runtime=root.owned.as_ref().ok_or(DrainError::Context)?;
                Self::new_with_identity(runtime.root_birth.as_ref().ok_or(DrainError::Context)?.clone(),
                    runtime.root_sequence,control.child_id())
            }
            pub(super) fn consume_main(&mut self,root:&mut RootMainContinuation,root_path:&Path,
                token:&str)->DrainResult<crate::store::DemoRunOutcome> {
                self.consume_main_control(root,root_path,token,MainPhysicalControl::Positive)
            }
            pub(super) fn consume_main_control(&mut self,root:&mut RootMainContinuation,root_path:&Path,
                token:&str,control:MainPhysicalControl)->DrainResult<crate::store::DemoRunOutcome> {
                if self.poisoned || root.poisoned || root.runner.is_some() || root.retirement.is_none() {return Err(DrainError::Context);}
                self.poisoned=true;
                let capability=self.source_role.take().ok_or(DrainError::Context)?;
                self.requalify(&capability.peer)?;
                let runtime=root.owned.as_ref().ok_or(DrainError::Context)?;
                if capability.sequence!=runtime.root_sequence
                    || !Arc::ptr_eq(&capability.birth,runtime.root_birth.as_ref().ok_or(DrainError::Context)?) {return Err(DrainError::Context);}
                let socket=self.socket.as_ref().ok_or(DrainError::Context)?;
                let request=frame_read(socket,&self.deadline,self.peer.as_ref().ok_or(DrainError::Context)?).map_err(|_|DrainError::Context)?;
                if request!=request_data(capability.sequence,capability.peer.own_birth,capability.peer.peer_birth) {return Err(DrainError::Context);}
                if control==MainPhysicalControl::IdentityRefusal {
                    assert_eq!(self.core.as_ref().unwrap().with_live_child(|child,group|(child.id(),group)),self.selected,
                        "MAIN_ROOT_ACTUAL_HELD_CHILD_REQUIRED");
                    let mut wrong_birth=capability.peer.clone();
                    #[cfg(target_os="macos")] {wrong_birth.peer_birth.seconds^=1;}
                    #[cfg(target_os="linux")] {wrong_birth.peer_birth.linux.start_ticks^=1;}
                    assert!(self.requalify_stream(&wrong_birth).is_err(),"MAIN_STREAM_ACTUAL_WRONG_BIRTH_REFUSAL_REQUIRED");
                    let wrong_actual_pid=capability.peer.own_birth.parent_pid;
                    assert!(wrong_actual_pid>1 && wrong_actual_pid!=std::process::id(),"MAIN_ROOT_WRONG_SELECTION_SETUP_REQUIRED");
                    assert!(matches!(observe_same_image_peer_data(socket,wrong_actual_pid,SameImagePeerRelationship::HeldChild),
                        Err(SameImagePeerError::Socket)),"MAIN_ROOT_WRONG_HELD_CHILD_NATIVE_REFUSAL_REQUIRED");
                }
                let public=runtime.owner.public_genesis().map_err(|_|DrainError::Chain)?;
                let bind=root.api_address.ok_or(DrainError::Context)?.to_string();
                // Fixed public startup fields, each <=the old 256-byte control.
                for text in [root_path.to_str().ok_or(DrainError::Context)?,bind.as_str(),runtime.owner.url(),
                    public.path.to_str().ok_or(DrainError::Context)?] {
                    frame_write(socket,text.as_bytes(),&self.deadline).map_err(|_|DrainError::Context)?;
                }
                self.requalify(&capability.peer)?;
                let mut io=ChannelIo {socket:self.socket.as_ref().ok_or(DrainError::Context)?,deadline:&self.deadline,peer:self.peer.as_ref().ok_or(DrainError::Context)?};
                println!("FP005_MAIN_CONTINUATION_PHASE NAME=PAYLOAD_BEGIN");
                Store::write_selected_main_payload(root.reservation.as_ref().ok_or(DrainError::Context)?,
                    root.retirement.as_ref().ok_or(DrainError::Context)?,&mut io,&mut ||self.requalify_stream(&capability.peer)
                        .map_err(|_|crate::store::DemoControlError::Unavailable)).map_err(|_|DrainError::Context)?;
                self.requalify(&capability.peer)?;
                println!("FP005_MAIN_CONTINUATION_PHASE NAME=PAYLOAD_SENT");
                let mut opened=[0];transfer(socket,&mut opened,false,&self.deadline,self.peer.as_ref()).map_err(|_|DrainError::Context)?;
                if control==MainPhysicalControl::IdentityRefusal && opened==[0x75] {
                    let mut completed=[0];transfer(socket,&mut completed,false,&self.deadline,self.peer.as_ref()).map_err(|_|DrainError::Context)?;
                    if completed!=[COMPLETED] {return Err(DrainError::Context);}
                    self.completed=true;root.poison();return Err(DrainError::Context);
                }
                if opened!=[MAIN_OPENED] {return Err(DrainError::Context);}
                println!("FP005_MAIN_CONTINUATION_PHASE NAME=CHILD_OPENED");
                self.requalify(&capability.peer)?;
                println!("FP005_MAIN_CONTINUATION_SETUP_OK ROOT_RETIRED=true CHILD_PREIMAGE=true ACTUAL_KEEPER_MAIN=true UNSIGNED_ONLY=true");
                transfer(socket,&mut [MAIN_RELEASE],true,&self.deadline,self.peer.as_ref()).map_err(|_|DrainError::Context)?;
                let mut admitted=[0];transfer(socket,&mut admitted,false,&self.deadline,self.peer.as_ref()).map_err(|_|DrainError::Context)?;
                if admitted!=[MAIN_ADMITTED] {return Err(DrainError::Context);}
                println!("FP005_MAIN_CONTINUATION_PHASE NAME=CHILD_ADMITTED");
                let selected_request=root.reservation.as_ref().ok_or(DrainError::Context)?;
                let request=selected_request.request_data();
                let body=serde_json::json!({"request_id":request.request_id,
                    "expected_cursor":request.expected_cursor.to_string(),"through_seq":request.through_seq.to_string(),"consent_version":request.consent_version}).to_string();
                let route=format!("/v1/demo/runs/{}/advance",request.run_id);
                let address=root.api_address.ok_or(DrainError::Context)?;
                let result=std::thread::scope(|scope|->DrainResult<crate::store::DemoRunOutcome> {
                    let client=scope.spawn(||selected_main_http_request(address,&route,&body,token));
                    self.requalify(&capability.peer)?;
                    let mut io=ChannelIo {socket:self.socket.as_ref().ok_or(DrainError::Context)?,deadline:&self.deadline,peer:self.peer.as_ref().ok_or(DrainError::Context)?};
                    let commit=Store::read_selected_main_commit(&mut io,&mut ||self.requalify_stream(&capability.peer)
                        .map_err(|_|crate::store::DemoControlError::Unavailable)).map_err(|_|DrainError::Context)?;
                    println!("FP005_MAIN_CONTINUATION_PHASE NAME=COMMIT_READ");
                    self.requalify(&capability.peer)?;
                    if control==MainPhysicalControl::EofBeforePublication {self.wait_main_endpoint_eof()?;}
                    if control==MainPhysicalControl::ExtraByteBeforePublication {self.wait_main_endpoint_extra()?;}
                    self.require_main_quiescent(&capability.peer)?;
                    let runtime=root.owned.as_mut().ok_or(DrainError::Context)?;
                    let outcome=Store::publish_selected_main_commit(root.reservation.take().ok_or(DrainError::Context)?,
                        root.retirement.take().ok_or(DrainError::Context)?,commit,runtime.history.as_mut().ok_or(DrainError::Context)?,
                        &mut runtime.owner,&root.bootstrap.profile).map_err(|_|DrainError::Context)?;
                    if control==MainPhysicalControl::AckDeliveryLost {
                        assert_eq!(unsafe {libc::shutdown(self.socket.as_ref().unwrap().as_raw_fd(),libc::SHUT_RDWR)},0,
                            "MAIN_ROOT_ACTUAL_ACK_ENDPOINT_SHUTDOWN_REQUIRED");
                        return Err(DrainError::Context);
                    }
                    self.requalify(&capability.peer)?;
                    transfer(self.socket.as_ref().ok_or(DrainError::Context)?,&mut [MAIN_ACK],true,&self.deadline,self.peer.as_ref()).map_err(|_|DrainError::Context)?;
                    let response=client.join().map_err(|_|DrainError::Chain)??;
                    if !response.starts_with(b"HTTP/1.1 200 ") {return Err(DrainError::Context);}Ok(outcome)
                });
                if result.is_err() {root.poison();}
                if control.child_replays() {
                    let second=selected_main_http_exchange(address,&route,&body,token,true)?;
                    assert!(!second.starts_with(b"HTTP/1.1 200 "),"MAIN_SECOND_HTTP_SUCCESS_REFUSED_REQUIRED");
                }
                if matches!(control,MainPhysicalControl::EofBeforePublication|MainPhysicalControl::ExtraByteBeforePublication|MainPhysicalControl::AckDeliveryLost) {
                    self.completed=true;return result;
                }
                let outcome=result?;
                let mut completed=[0];transfer(self.socket.as_ref().ok_or(DrainError::Context)?,&mut completed,false,&self.deadline,self.peer.as_ref()).map_err(|_|DrainError::Context)?;
                if completed!=[COMPLETED] {root.poison();return Err(DrainError::Context);}
                self.completed=true;Ok(outcome)
            }
        }
        fn public_text(socket:&OwnedFd,deadline:&SessionDeadline,peer:&HeldSameImagePeer)->DrainResult<String> {
            String::from_utf8(frame_read(socket,deadline,peer).map_err(|_|DrainError::Context)?).map_err(|_|DrainError::Context)
        }
        #[test]
        #[ignore="physical inherited Root endpoint only; not a standalone selected DATA issuer"]
        fn actual_fresh_child_main_continuation() {actual_fresh_child_main_continuation_in(MainPhysicalControl::Positive);}
        #[test]
        #[ignore="fixed genuine inherited-endpoint physical control; Root native only"]
        fn actual_fresh_child_main_identity_refusal() {actual_fresh_child_main_continuation_in(MainPhysicalControl::IdentityRefusal);}
        #[test]
        #[ignore="fixed genuine inherited-endpoint physical control; Root native only"]
        fn actual_fresh_child_main_one_use_replay() {actual_fresh_child_main_continuation_in(MainPhysicalControl::Replay);}
        #[test]
        #[ignore="fixed genuine inherited-endpoint physical control; Root native only"]
        fn actual_fresh_child_main_eof_before_publication() {actual_fresh_child_main_continuation_in(MainPhysicalControl::EofBeforePublication);}
        #[test]
        #[ignore="fixed genuine inherited-endpoint physical control; Root native only"]
        fn actual_fresh_child_main_extra_byte_before_publication() {actual_fresh_child_main_continuation_in(MainPhysicalControl::ExtraByteBeforePublication);}
        #[test]
        #[ignore="fixed genuine inherited-endpoint physical control; Root native only"]
        fn actual_fresh_child_main_ack_delivery_loss() {actual_fresh_child_main_continuation_in(MainPhysicalControl::AckDeliveryLost);}
        #[cfg(target_os="linux")]
        fn wait_root_close(socket:&OwnedFd,deadline:&SessionDeadline,peer:&HeldSameImagePeer)->io::Result<()> {
            loop {
                deadline.check()?;let mut byte=[0];
                match recv_selected(socket,&mut byte,0,Some(peer)) {
                    Ok(0)=>return Ok(()),Ok(_)=>return Err(refused()),
                    Err(error) if matches!(error.kind(),io::ErrorKind::WouldBlock|io::ErrorKind::Interrupted)=>{},
                    Err(error)=>return Err(error),
                }
                let mut p=libc::pollfd {fd:socket.as_raw_fd(),events:libc::POLLIN,revents:0};
                if unsafe {libc::poll(&mut p,1,20)}<0 && io::Error::last_os_error().kind()!=io::ErrorKind::Interrupted {
                    return Err(io::Error::last_os_error());
                }
            }
        }
        fn actual_fresh_child_main_continuation_in(control:MainPhysicalControl) {
            // SAFETY: this isolated process has not used SQLite or made workers.
            unsafe {crate::store::init_selected_sqlite_descriptor_probe().expect("SELECTED_CHILD_SQLITE_PROBE_REQUIRED");}
            let deadline=SessionDeadline::start().unwrap();
            let mut kind:libc::c_int=0;let mut length=std::mem::size_of_val(&kind) as libc::socklen_t;
            assert_eq!(unsafe {libc::getsockopt(3,libc::SOL_SOCKET,libc::SO_TYPE,std::ptr::addr_of_mut!(kind).cast(),&mut length)},0);
            assert_eq!(kind,libc::SOCK_STREAM);assert_eq!(length as usize,std::mem::size_of_val(&kind));
            let socket=unsafe {OwnedFd::from_raw_fd(3)};configure_socket(&socket).unwrap();
            let parent=unsafe {libc::getppid()};assert!(parent>1);
            let peer=observe_same_image_peer_data(&socket,parent as u32,SameImagePeerRelationship::ImmediateParent).unwrap();
            deadline.check().unwrap();transfer(&socket,&mut [READY],true,&deadline,Some(&peer)).unwrap();
            let bytes=frame_read(&socket,&deadline,&peer).unwrap();let sequence=u64::from_be_bytes(bytes.try_into().unwrap());assert!(sequence>0);
            frame_write(&socket,&request_data(sequence,peer.peer_birth,peer.own_birth),&deadline).unwrap();
            let root_path=PathBuf::from(public_text(&socket,&deadline,&peer).unwrap());
            let bind=public_text(&socket,&deadline,&peer).unwrap();let endpoint=public_text(&socket,&deadline,&peer).unwrap();
            let public_path=PathBuf::from(public_text(&socket,&deadline,&peer).unwrap());
            let physical=Arc::new(ChildMainParent {socket,peer,deadline,sequence,lease_issued:std::cell::Cell::new(false),
                request_started:std::cell::Cell::new(None)});
            physical.requalify().unwrap();
            let args=owned_local_api_args(["--db",".local/fp005/root-preissued.db","--bind",&bind,"--web-origin",WEB_ORIGIN,
                "--owned-intent",".local/fp005/owned-intent.json"].into_iter().map(OsString::from).collect()).unwrap();
            let input=read_local_input(&root_path,&args.intent,65536).unwrap();let startup=admit_owned_intent(&args,&input,replay()).unwrap();
            let metadata=fs::symlink_metadata(&public_path).unwrap();assert!(metadata.is_file() && !metadata.file_type().is_symlink() && metadata.len()<=4*1024*1024);
            let genesis=fs::read(&public_path).unwrap();assert_eq!(metadata.len(),genesis.len() as u64);
            let native_genesis=crate::rpc::LoopbackRpc::new(&endpoint,crate::rpc::RpcLimits::default()).unwrap().genesis_hash().unwrap();
            let bootstrap=admit_owned_native_profile(startup,&endpoint,native_genesis,&genesis).unwrap();
            physical.requalify().unwrap();
            let mut io=ChannelIo {socket:&physical.socket,deadline:&physical.deadline,peer:&physical.peer};
            let data=Store::read_selected_main_payload(&mut io,&mut ||physical.requalify_stream()).unwrap();
            physical.requalify().unwrap();
            assert_eq!(data.sequence(),sequence);assert_eq!(data.profile_digest(),bootstrap.profile.digest());
            assert_eq!(data.database_path(),root_path.join(&args.configured.db).canonicalize().unwrap());
            // The Root has physically closed its Connection and permanent lock.
            // Child gets a fresh Store incarnation and the actual sole lock.
            if control==MainPhysicalControl::IdentityRefusal {
                let wrong_actual_pid=physical.peer.peer_birth.parent_pid;
                assert!(wrong_actual_pid>1 && wrong_actual_pid!=std::process::id(),"MAIN_CHILD_WRONG_PARENT_SETUP_REQUIRED");
                assert!(matches!(observe_same_image_peer_data(&physical.socket,wrong_actual_pid,SameImagePeerRelationship::ImmediateParent),
                    Err(SameImagePeerError::Socket)),"MAIN_CHILD_WRONG_PARENT_NATIVE_REFUSAL_REQUIRED");
                physical.requalify().unwrap();
                transfer(&physical.socket,&mut [0x75],true,&physical.deadline,Some(&physical.peer)).unwrap();
                transfer(&physical.socket,&mut [COMPLETED],true,&physical.deadline,Some(&physical.peer)).unwrap();
                println!("{MAIN_CONTROL_CHILD_PASS_LINE}");
                #[cfg(target_os="linux")] wait_root_close(&physical.socket,&physical.deadline,&physical.peer).unwrap();
                println!("\nFP005_ROOT_FRESH_CHILD_ROLE_COMPLETE");return;
            }
            let expected_postimage=data.selected_main_control_prediction().unwrap();
            let store=Store::open(data.database_path()).unwrap();data.verify_child_store(&store,&bootstrap.profile).unwrap();
            let expected_index=data.index().clone();
            let b=bootstrap.profile.bindings();
            let origin=crate::indexer::history::OriginManifest {version:1,genesis:b.genesis,program:b.program,usdc_mint:b.mint,abi_digest:b.abi_digest,
                origin_slot:0,origin_signature:None,proof:crate::indexer::history::OriginProof::ControlledLocalGenesisArtifact {
                    elf_digest:bootstrap.origin.elf_digest(),genesis_config_digest:bootstrap.origin.genesis_config_digest(),
                    initial_census_digest:bootstrap.origin.initial_census_digest(),public_genesis:crate::indexer::history::PublicGenesisArtifact {
                        path:public_path,raw_sha256:digest_bytes(&genesis),byte_length:genesis.len() as u64}}};
            let runner=crate::indexer::run::Runner::from_store(bootstrap.profile.endpoint(),store,origin).unwrap();
            data.verify_child_store(runner.store(),&bootstrap.profile).unwrap();physical.requalify().unwrap();
            transfer(&physical.socket,&mut [MAIN_OPENED],true,&physical.deadline,Some(&physical.peer)).unwrap();
            let mut release=[0];transfer(&physical.socket,&mut release,false,&physical.deadline,Some(&physical.peer)).unwrap();assert_eq!(release,[MAIN_RELEASE]);
            physical.requalify().unwrap();
            let lease=Some(physical.issue_selected_lease().unwrap());
            // The sole causal inverse removes only the private issuer above;
            // all genuine setup/preimage/parent/retirement work still precedes it.
            let lease=lease.expect("MAIN_ROOT_WRITER_CONTINUATION_REQUIRED");
            if control==MainPhysicalControl::Replay {
                assert!(physical.issue_selected_lease().is_err(),"MAIN_SECOND_PHYSICAL_LEASE_REFUSED_REQUIRED");
            }
            let selected=runner.store().attach_selected_main(data,lease,&bootstrap.profile).unwrap();
            let publish_parent=physical.clone();
            let publish_calls=std::rc::Rc::new(std::cell::Cell::new(0usize));let callback_calls=publish_calls.clone();
            let runtime=SelectedMainRuntime {selected,index:expected_index,publish:Box::new(move |commit|{
                callback_calls.set(callback_calls.get()+1);
                if control==MainPhysicalControl::EofBeforePublication || control==MainPhysicalControl::ExtraByteBeforePublication {
                    publish_parent.requalify()?;
                    let mut io=ChannelIo {socket:&publish_parent.socket,deadline:&publish_parent.deadline,peer:&publish_parent.peer};
                    Store::write_selected_main_commit(&commit,&mut io,&mut ||publish_parent.requalify_stream())?;
                    publish_parent.requalify()?;
                    if control==MainPhysicalControl::EofBeforePublication {
                        assert_eq!(unsafe {libc::shutdown(publish_parent.socket.as_raw_fd(),libc::SHUT_RDWR)},0,
                            "MAIN_CHILD_ACTUAL_ENDPOINT_SHUTDOWN_REQUIRED");
                    } else {
                        transfer(&publish_parent.socket,&mut [0x7f],true,&publish_parent.deadline,Some(&publish_parent.peer))
                            .map_err(|_|crate::store::DemoControlError::Unavailable)?;
                    }
                    Err(crate::store::DemoControlError::Unavailable)
                } else {publish_parent.publish(commit)}
            })};
            let mut server=assemble_owned_local_main(&args.configured,bootstrap,runner,PlannerPolicy{admission_window_slots:20},None,Some(runtime)).unwrap();
            transfer(&physical.socket,&mut [MAIN_ADMITTED],true,&physical.deadline,Some(&physical.peer)).unwrap();
            while !server.serve_ready().unwrap() {physical.requalify().unwrap();std::thread::sleep(Duration::from_millis(2));}
            if control.child_replays() {
                let actual=server.runner.store().selected_main_control_image().expect("MAIN_CHILD_ACTUAL_POSTIMAGE_CAPTURE_REQUIRED");
                assert_eq!(actual,expected_postimage,"MAIN_CHILD_ACTUAL_COMMIT_POSTIMAGE_REQUIRED");
                assert!(server.selected.as_ref().unwrap().selected.selected_main_control_burned(),
                    "MAIN_CHILD_COMMITTED_LEASE_BURNED_REQUIRED");
                if control!=MainPhysicalControl::Replay {
                    assert!(server.selected.as_ref().unwrap().selected.selected_main_control_burned(),
                        "MAIN_CHILD_POSTCOMMIT_UNKNOWN_REQUIRED");
                }
                assert_eq!(publish_calls.get(),1,"MAIN_FIRST_ACTUAL_COMMIT_CALLBACK_REQUIRED");
                while !server.serve_ready().unwrap() {
                    physical.deadline.check().unwrap();std::thread::sleep(Duration::from_millis(2));
                }
                assert_eq!(server.runner.store().selected_main_control_image().unwrap(),actual,
                    "MAIN_REPLAY_SQL_IMAGE_UNCHANGED_REQUIRED");
                assert_eq!(publish_calls.get(),1,"MAIN_REPLAY_SECOND_PUBLISH_REFUSED_REQUIRED");
                assert!(server.selected.as_ref().unwrap().selected.selected_main_control_burned(),
                    "MAIN_REPLAY_PHYSICAL_LEASE_STAYS_BURNED_REQUIRED");
                println!("{MAIN_CONTROL_CHILD_PASS_LINE}");
            }
            drop(server);
            if matches!(control,MainPhysicalControl::Positive|MainPhysicalControl::Replay) {
                physical.requalify().unwrap();
                transfer(&physical.socket,&mut [COMPLETED],true,&physical.deadline,Some(&physical.peer)).unwrap();
                #[cfg(target_os="linux")] wait_root_close(&physical.socket,&physical.deadline,&physical.peer).unwrap();
            }
            println!("\nFP005_ROOT_FRESH_CHILD_ROLE_COMPLETE");drop(physical);
        }
        #[test]
        #[ignore = "private fixed fresh Root child only; no standalone fd or caller adoption"]
        fn actual_fresh_child_role() {
            let deadline = SessionDeadline::start().unwrap();
            let mut kind: libc::c_int = 0; let mut length = std::mem::size_of_val(&kind) as libc::socklen_t;
            assert_eq!(unsafe { libc::getsockopt(3, libc::SOL_SOCKET, libc::SO_TYPE,
                std::ptr::addr_of_mut!(kind).cast(), &mut length) }, 0);
            assert_eq!(kind, libc::SOCK_STREAM); assert_eq!(length as usize, std::mem::size_of_val(&kind));
            let socket = unsafe { OwnedFd::from_raw_fd(3) };
            configure_socket(&socket).unwrap();
            let parent = unsafe { libc::getppid() }; assert!(parent > 1);
            // Kernel audit/birth/code qualification precedes every child DATA byte.
            let peer = observe_same_image_peer_data(&socket, parent as u32, SameImagePeerRelationship::ImmediateParent).unwrap();
            deadline.check().unwrap();
            transfer(&socket, &mut [READY], true, &deadline,Some(&peer)).unwrap();
            let sequence_bytes = frame_read(&socket, &deadline,&peer).unwrap();
            let sequence = u64::from_be_bytes(sequence_bytes.try_into().expect("exact private session sequence DATA"));
            assert!(sequence > 0);
            peer.requalify(&socket,&peer.data,SameImagePeerRelationship::ImmediateParent).unwrap();
            frame_write(&socket, &request_data(sequence, peer.peer_birth, peer.own_birth), &deadline).unwrap();
            let mut release = [0]; transfer(&socket, &mut release, false, &deadline,Some(&peer)).unwrap();
            assert_eq!(release, [RELEASE]);
            println!("\nFP005_ROOT_FRESH_CHILD_ROLE_COMPLETE");
            transfer(&socket, &mut [COMPLETED], true, &deadline,Some(&peer)).unwrap();
            #[cfg(target_os="linux")] wait_root_close(&socket,&deadline,&peer).unwrap();drop(socket);
        }
    }
    #[cfg(any(target_os = "macos",target_os="linux"))]
    #[test]
    #[ignore = "genuine closed Root plus one physical fresh child; Root240/external300 only"]
    fn actual_closed_root_fresh_child_session_consumes_retained_a() {
        let started = Instant::now();
        let (server, root, roles) = closed_root_bootstrap().expect("ROOT_FRESH_CHILD_BOOTSTRAP_REQUIRED");
        let (outcome, closed) = retain_owner_through_client(server, |server| {
            let (policy, principal, now) = root_auth(server, &roles).expect("ROOT_FRESH_CHILD_AUTH_REQUIRED");
            server.start_closed_root(&policy, &principal, now).expect("ROOT_FRESH_CHILD_START_REQUIRED");
            let mut session = root_fresh_child_session::RootFreshChildSession::new(server)
                .expect("ROOT_FRESH_CHILD_SETUP_REQUIRED");
            println!("FP005_ROOT_FRESH_CHILD_SESSION_SETUP_OK BOOTSTRAP=true AUTH=true START=true PHYSICAL_CHILD_KERNEL=true");
            let outcome = catch_unwind(AssertUnwindSafe(|| session.consume(server, &policy, &principal, now)));
            let closed = session.close();
            assert!(closed, "ROOT_FRESH_CHILD_CONSUMING_CLOSE_REQUIRED");
            let outcome = match outcome { Ok(value) => value, Err(payload) => std::panic::resume_unwind(payload) }?;
            assert_eq!(outcome.cursor, 3, "ROOT_FRESH_CHILD_SESSION_SUCCESS");
            assert!(session.consume(server, &policy, &principal, now).is_err());
            println!("ROOT_FRESH_CHILD_SESSION_SUCCESS CURSOR=3 DATA_AUTHORITY=false ACTUAL_KEEPER_MAIN=false");
            Ok(())
        }, LocalApiServer::close_owned_for_test);
        let closed = closed.expect("ROOT_FRESH_CHILD_ROOT_CONSUMING_CLOSE_REQUIRED");
        println!("FP005_ROOT_FRESH_CHILD_ROOT_CLOSE {}",json!({"child_pid":closed.child_pid,
            "ledger_root":closed.ledger_root,"observer_probes_closed":closed.observer_probes_closed,
            "stop_retained_returned_ok":closed.stop_retained_returned_ok,
            "held_child_wait_method":"ClosedOwnedRun::stop_retained","exit_status":closed.exit_status,
            "registered_pgid":closed.registered_pgid,"registered_group_absent":closed.registered_group_absent,
            "group_query_helpers_closed":closed.group_query_helpers_closed,
            "api_endpoint_refused":closed.api_endpoint_refused,"rpc_endpoint_refused":closed.rpc_endpoint_refused,
            "ledger_root_gone":closed.ledger_root_gone,"elapsed_ms":started.elapsed().as_millis().to_string()}));
        assert_eq!(closed.registered_pgid, Some(closed.child_pid));
        assert!(closed.exit_status.is_some() && closed.registered_group_absent && closed.group_query_helpers_closed);
        assert!(closed.observer_probes_closed && closed.stop_retained_returned_ok && closed.api_endpoint_refused
            && closed.rpc_endpoint_refused && closed.ledger_root_gone);
        drop(root); drop(roles);
        assert!(started.elapsed() < Duration::from_secs(240), "ROOT_FRESH_CHILD_ROOT_240_REQUIRED");
        match outcome { Ok(value) => assert!(value.is_ok(), "ROOT_FRESH_CHILD_SESSION_WORK_REQUIRED"),
            Err(payload) => std::panic::resume_unwind(payload) }
    }
    fn selected_root_auth_session(server:&mut LocalApiServer,roles:&BootstrapRoles)
        ->DrainResult<(crate::auth::ServerAuthPolicy,crate::auth::VerifiedWalletPrincipal,u64,String)> {
        use crate::auth::{ServerAuthPolicy,VerifyProof};
        let policy=ServerAuthPolicy::from_store(WEB_ORIGIN,server.runner.store_mut()).map_err(|_|DrainError::Context)?;
        let now=SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_err(|_|DrainError::Context)?.as_secs();
        let store=server.runner.store_mut();let challenge=store.auth_challenge(&policy,roles.admin.pubkey(),now).map_err(|_|DrainError::Context)?;
        let signature=roles.admin.sign_message(challenge.as_bytes());
        let nonce=challenge.message().lines().find_map(|line|line.strip_prefix("Nonce: ")).ok_or(DrainError::Context)?;
        let grant=store.auth_verify(&policy,&VerifyProof {challenge_id:nonce,account:roles.admin.pubkey(),signed_message:challenge.as_bytes(),
            signature:signature.as_ref().try_into().map_err(|_|DrainError::Context)?,signature_type:"ed25519"},now).map_err(|_|DrainError::Context)?;
        let token=grant.token().to_owned();let principal=store.authenticate_wallet(&policy,&token,now).map_err(|_|DrainError::Context)?;
        Ok((policy,principal,now,token))
    }
    fn selected_root_late_b(server:&mut LocalApiServer,request:&crate::store::DemoAdvanceRequest,started:Instant)->DrainResult<()> {
        let runtime=server.owned.as_mut().ok_or(DrainError::Context)?;
        let history=runtime.history.as_ref().ok_or(DrainError::Context)?;
        let reservation=runtime.root_pending.as_ref().ok_or(DrainError::Context)?;
        let a=server.runner.store().closed_root_reservation_data(reservation).map_err(|_|DrainError::Context)?;
        let held_slot=reservation.input_context_slot();let rpc=owned_main_native_setup::setup_rpc(runtime.owner.url());
        while rpc.slot(0).map_err(|_|DrainError::Chain)?<=held_slot {
            if started.elapsed()>=Duration::from_secs(220) {return Err(DrainError::Context);}
            std::thread::sleep(Duration::from_millis(50));
        }
        let floor=server.runner.store().context_floor().map_err(|_|DrainError::Storage)?;
        let context=runtime.owner.observe_original_demo_context(&server.bootstrap.profile,0,floor).map_err(|_|DrainError::Chain)?;
        let read=server.runner.store().owned_demo_advance_read_request(history,&server.bootstrap.profile,context.original().context(),request)
            .map_err(|_|DrainError::Context)?;
        let original=runtime.owner.observe_original_demo_snapshot(&server.bootstrap.profile,0,read.persisted_floor.max(read.observed_floor),&read)
            .map_err(|_|DrainError::Chain)?;
        let b=server.runner.store().closed_root_candidate_data(history,&mut runtime.owner,&original,&read,&server.bootstrap.profile,request)
            .map_err(|_|DrainError::Context)?;
        assert!(a.0!=b.0 && a.1==b.1 && a.2!=b.2,"MAIN_ROOT_DISTINCT_LATE_B_REQUIRED");
        runtime.root_late_probe=Some((original,read));Ok(())
    }
    #[cfg(any(target_os="macos",target_os="linux"))]
    #[test]
    #[ignore="genuine same Root A/lateB, consuming retirement, fresh physical sole Child Main; Root240/native only"]
    fn actual_closed_root_main_writer_continuation() {actual_closed_root_main_control(root_fresh_child_session::MainPhysicalControl::Positive);}

    #[cfg(any(target_os="macos",target_os="linux"))]
    #[test]
    #[ignore="one genuine bootstrap, actual same-image Child/Main, old Root240 native cap"]
    fn actual_closed_root_main_identity_refusals() {actual_closed_root_main_control(root_fresh_child_session::MainPhysicalControl::IdentityRefusal);}
    #[cfg(any(target_os="macos",target_os="linux"))]
    #[test]
    #[ignore="one genuine bootstrap, actual same-image Child/Main, old Root240 native cap"]
    fn actual_closed_root_main_one_use_replay() {actual_closed_root_main_control(root_fresh_child_session::MainPhysicalControl::Replay);}
    #[cfg(any(target_os="macos",target_os="linux"))]
    #[test]
    #[ignore="one genuine bootstrap, actual same-image Child/Main, old Root240 native cap"]
    fn actual_closed_root_main_eof_before_publication() {actual_closed_root_main_control(root_fresh_child_session::MainPhysicalControl::EofBeforePublication);}
    #[cfg(any(target_os="macos",target_os="linux"))]
    #[test]
    #[ignore="one genuine bootstrap, actual same-image Child/Main, old Root240 native cap"]
    fn actual_closed_root_main_extra_byte_before_publication() {actual_closed_root_main_control(root_fresh_child_session::MainPhysicalControl::ExtraByteBeforePublication);}
    #[cfg(any(target_os="macos",target_os="linux"))]
    #[test]
    #[ignore="one genuine bootstrap, actual same-image Child/Main, old Root240 native cap"]
    fn actual_closed_root_main_ack_delivery_loss() {actual_closed_root_main_control(root_fresh_child_session::MainPhysicalControl::AckDeliveryLost);}
    #[cfg(any(target_os="macos",target_os="linux"))]
    fn actual_closed_root_main_control(control:root_fresh_child_session::MainPhysicalControl) {
        use root_fresh_child_session::MainPhysicalControl;
        let started=Instant::now();
        // Root's common closed_root_bootstrap installs the descriptor probe
        // before constructing its first Store or spawning SQLite worker threads.
        let (mut server,root,roles)=closed_root_bootstrap().expect("MAIN_ROOT_BOOTSTRAP_REQUIRED");
        let setup=catch_unwind(AssertUnwindSafe(||->DrainResult<String> {
            let (policy,principal,now,token)=selected_root_auth_session(&mut server,&roles)?;
            server.start_closed_root(&policy,&principal,now)?;
            let request=crate::store::DemoAdvanceRequest {run_id:1,request_id:"root-fresh-child-0-3".into(),expected_cursor:0,through_seq:3,consent_version:1};
            server.issue_root_advance(&request)?;
            selected_root_late_b(&mut server,&request,started)?;
            Ok(token)
        }));
        let token=match setup {
            Ok(Ok(token))=>token,
            other=>{let closed=server.close_owned_for_test().expect("MAIN_ROOT_SETUP_CONSUMING_CLOSE_REQUIRED");
                assert!(closed.registered_group_absent && closed.group_query_helpers_closed && closed.ledger_root_gone);
                match other {Err(payload)=>std::panic::resume_unwind(payload),_=>panic!("MAIN_ROOT_SETUP_REQUIRED")}}
        };
        let mut held=root_fresh_child_session::RootMainContinuation::from_server(server).expect("MAIN_ROOT_CONSUMING_SERVER_REQUIRED");
        let retired=held.retire();
        if retired.is_err() {let _=held.close();panic!("MAIN_ROOT_ACTUAL_WRITER_RETIREMENT_REQUIRED");}
        let before=held.history_control_data().expect("MAIN_ROOT_HELD_HISTORY_REQUIRED");
        let mut child=root_fresh_child_session::RootFreshChildSession::new_main_control(&held,control).expect("MAIN_ROOT_FRESH_PHYSICAL_CHILD_REQUIRED");
        let work=catch_unwind(AssertUnwindSafe(||child.consume_main_control(&mut held,&root.0,&token,control)));
        let child_closed=child.close();let missing_lease=child.missing_main_lease();
        if let Some(location)=child.main_panic_location() {println!("FP005_MAIN_CHILD_PANIC_LOCATION {}",location);}
        let after=held.history_control_data().expect("MAIN_ROOT_HELD_HISTORY_POSTCHECK_REQUIRED");
        let child_control_passed=child.main_control_child_passed();
        let sticky_no_reopen=if matches!(control,MainPhysicalControl::IdentityRefusal|MainPhysicalControl::EofBeforePublication|MainPhysicalControl::ExtraByteBeforePublication|MainPhysicalControl::AckDeliveryLost) {
            held.retire().is_err() && root_fresh_child_session::RootFreshChildSession::new_main(&held).is_err()
                && child.consume_main(&mut held,&root.0,&token).is_err()
        } else {true};
        let closed=held.close().expect("MAIN_ROOT_FINAL_CONSUMING_CLOSE_REQUIRED");
        println!("FP005_MAIN_CONTINUATION_ROOT_CLOSE {}",json!({"child_pid":closed.child_pid,"registered_pgid":closed.registered_pgid,
            "exit_status":closed.exit_status,"registered_group_absent":closed.registered_group_absent,"group_query_helpers_closed":closed.group_query_helpers_closed,
            "observer_probes_closed":closed.observer_probes_closed,"stop_retained_returned_ok":closed.stop_retained_returned_ok,
            "api_endpoint_refused":closed.api_endpoint_refused,"rpc_endpoint_refused":closed.rpc_endpoint_refused,"ledger_root_gone":closed.ledger_root_gone,
            "evidence_class":"simulated","elapsed_ms":started.elapsed().as_millis().to_string()}));
        assert_eq!(closed.registered_pgid,Some(closed.child_pid));
        assert!(closed.exit_status.is_some() && closed.registered_group_absent && closed.group_query_helpers_closed);
        assert!(closed.observer_probes_closed && closed.stop_retained_returned_ok && closed.api_endpoint_refused && closed.rpc_endpoint_refused && closed.ledger_root_gone);
        drop(held);drop(root);drop(roles);drop(token);
        if missing_lease {panic!("MAIN_ROOT_WRITER_CONTINUATION_REQUIRED");}
        assert!(child_closed,"MAIN_CHILD_ACTUAL_WAIT_EOF_GROUP_CLOSE_REQUIRED");
        assert!(started.elapsed()<Duration::from_secs(240),"MAIN_ROOT_CONTINUATION_240_REQUIRED");
        assert!(sticky_no_reopen,"MAIN_ROOT_STICKY_UNKNOWN_NO_REOPEN_REQUIRED");
        match control {
            MainPhysicalControl::IdentityRefusal|MainPhysicalControl::EofBeforePublication|MainPhysicalControl::ExtraByteBeforePublication=>{
                assert!(matches!(work,Ok(Err(_))),"MAIN_PHYSICAL_PREPUBLICATION_REFUSAL_REQUIRED");
                assert!(after.0 && !before.0 && after.1==before.1 && after.2==before.2,
                    "MAIN_ROOT_UNPUBLISHED_STICKY_UNKNOWN_REQUIRED");
                assert!(child_control_passed,"MAIN_PHYSICAL_GENUINE_CHILD_CONTROL_REQUIRED");
                println!("MAIN_PHYSICAL_PREPUBLICATION_REFUSAL_SUCCESS ROOT_PUBLISHED=false ROOT_UNKNOWN=true");
            },
            MainPhysicalControl::AckDeliveryLost=>{
                assert!(matches!(work,Ok(Err(_))),"MAIN_ACTUAL_ACK_DELIVERY_LOSS_REQUIRED");
                assert!(after.0 && after.1!=before.1 && after.2==before.2+1,
                    "MAIN_ROOT_PUBLISHED_STICKY_UNKNOWN_REQUIRED");
                assert!(child_control_passed,"MAIN_PHYSICAL_GENUINE_CHILD_CONTROL_REQUIRED");
                println!("MAIN_ACTUAL_ACK_DELIVERY_LOSS_SUCCESS ROOT_PUBLISHED=true CLIENT_UNKNOWN=true SECOND_SQL=false");
            },
            MainPhysicalControl::Positive|MainPhysicalControl::Replay=>{
                if control==MainPhysicalControl::Replay {assert!(child_control_passed,"MAIN_PHYSICAL_GENUINE_CHILD_CONTROL_REQUIRED");}
                match work {Ok(Ok(outcome))=>{assert_eq!(outcome.cursor,3);println!("MAIN_ROOT_WRITER_CONTINUATION_SUCCESS CURSOR=3 ACTUAL_KEEPER_MAIN=true DATA_AUTHORITY=false");},
            Ok(Err(_))=>panic!("MAIN_ROOT_CONTINUATION_WORK_REQUIRED"),Err(payload)=>std::panic::resume_unwind(payload)}
            },
        }
    }
    #[cfg(any(target_os="macos",target_os="linux"))]
    #[test]
    #[ignore="one genuine Root profile64 + SAME prospective pair + retained Main physical HTTP; Root240/native only"]
    fn actual_closed_root_retained_pair_main_first_prefix_and_cleanup() {
        use crate::store::{FixedPairStartSelector,FixedPairStartMember,DemoStartRequest};
        let started=Instant::now();
        let (mut server,root,roles)=closed_root_bootstrap().expect("PAIR_MAIN_GENUINE_ROOT_REQUIRED");
        let prepared=catch_unwind(AssertUnwindSafe(||->DrainResult<(crate::store::FixedPairStartCohort,String)> {
            let (policy,principal,now,token)=selected_root_auth_session(&mut server,&roles)?;
            let runtime=server.owned.as_mut().ok_or(DrainError::Context)?;
            if runtime.history.is_some() || runtime.root_pending.is_some() {return Err(DrainError::Context);}
            let approved=crate::public_replay::ApprovedPublicArtifacts::repository().map_err(|_|DrainError::Context)?;
            let manifest=approved.manifest(&server.bootstrap.selection.match_id).map_err(|_|DrainError::Context)?;
            let (_,source_digest)=manifest.control_binding().map_err(|_|DrainError::Context)?;
            let selectors=[FixedPairStartSelector {run_id:1,match_id:manifest.match_id.clone(),source_digest},
                FixedPairStartSelector {run_id:2,match_id:manifest.match_id.clone(),source_digest}];
            let floor=server.runner.store().context_floor().map_err(|_|DrainError::Storage)?;
            let original=runtime.owner.observe_original_demo_context(&server.bootstrap.profile,0,floor).map_err(|_|DrainError::Chain)?;
            let mut pair=server.runner.store_mut().arm_owned_fixed_pair_start(&mut runtime.owner,original,approved,
                &server.bootstrap.profile,&runtime.expected_index,PlannerPolicy {admission_window_slots:20},
                &policy,&principal,selectors.clone(),||Ok(now)).map_err(|_|DrainError::Context)?;
            for (member,position) in [(FixedPairStartMember::Hero,0),(FixedPairStartMember::Fault,1)] {
                let floor=server.runner.store().context_floor().map_err(|_|DrainError::Storage)?;
                let native=runtime.owner.observe_original_demo_context(&server.bootstrap.profile,0,floor).map_err(|_|DrainError::Chain)?;
                let request=DemoStartRequest {run_id:selectors[position].run_id,match_id:selectors[position].match_id.clone(),
                    source_digest,request_id:format!("retained-main-native-start-{}",position),expected_cursor:0,consent_version:1};
                let outcome=server.runner.store_mut().start_owned_fixed_pair_member(&mut pair,member,&mut runtime.owner,
                    native,&server.bootstrap.profile,&policy,&principal,&request,||Ok(now)).map_err(|_|DrainError::Context)?;
                if outcome.cursor!=0 || outcome.run_id!=selectors[position].run_id {return Err(DrainError::Context);}
            }
            Ok((pair,token))
        }));
        let (mut pair,token)=match prepared {Ok(Ok(value))=>value,other=>{
            let close=server.close_owned_for_test().expect("PAIR_MAIN_SETUP_CONSUMING_CLOSE_REQUIRED");
            assert!(close.stop_retained_returned_ok && close.registered_group_absent && close.ledger_root_gone);
            match other {Err(payload)=>std::panic::resume_unwind(payload),_=>panic!("PAIR_MAIN_SETUP_REQUIRED")}
        }};
        // The SAME server still owns Runner/Store and native resources here.
        // A validation refusal closes those actual holders before any move.
        let address=server.api.local_addr().expect("PAIR_MAIN_EXISTING_LISTENER_REQUIRED");
        let mut stage=RetainedPairMainValidationStage::Endpoints;
        let preflight=catch_unwind(AssertUnwindSafe(||->DrainResult<RetainedPairMainValidated> {
            let runtime=server.owned.as_mut().ok_or(DrainError::Context)?;
            validate_retained_pair_main_parts(&mut server.runner,&mut pair,&mut runtime.owner,&server.bootstrap.profile,
                address,1,&mut stage)
        }));
        match preflight {
            Ok(Ok(validated))=>drop(validated),
            other=>{
                drop(pair);
                let closed=server.close_owned_for_test().expect("PAIR_MAIN_PREVALIDATION_CONSUMING_CLOSE_REQUIRED");
                println!("FP005_PAIR_MAIN_PREVALIDATION_REFUSAL STAGE={}",stage.public_label());
                println!("FP005_PAIR_MAIN_PREVALIDATION_ROOT_CLOSE {}",json!({"child_pid":closed.child_pid,"registered_pgid":closed.registered_pgid,
                    "exit_status":closed.exit_status,"registered_group_absent":closed.registered_group_absent,
                    "group_query_helpers_closed":closed.group_query_helpers_closed,"observer_probes_closed":closed.observer_probes_closed,
                    "stop_retained_returned_ok":closed.stop_retained_returned_ok,"api_endpoint_refused":closed.api_endpoint_refused,
                    "rpc_endpoint_refused":closed.rpc_endpoint_refused,"ledger_root_gone":closed.ledger_root_gone,
                    "evidence_class":"simulated","elapsed_ms":started.elapsed().as_millis().to_string()}));
                assert_eq!(closed.registered_pgid,Some(closed.child_pid));
                assert!(closed.exit_status.is_some() && closed.registered_group_absent && closed.group_query_helpers_closed);
                assert!(closed.observer_probes_closed && closed.stop_retained_returned_ok
                    && closed.api_endpoint_refused && closed.rpc_endpoint_refused && closed.ledger_root_gone);
                assert!(started.elapsed()<Duration::from_secs(240),"PAIR_MAIN_ROOT240_REQUIRED");
                drop(root);drop(roles);drop(token);
                match other {Err(payload)=>std::panic::resume_unwind(payload),_=>panic!("PAIR_MAIN_SHARED_PREVALIDATION_REQUIRED")}
            },
        }
        let LocalApiServer {api,runner,bootstrap,owned,manifest,indexer_health,selected,main_test_counts:_,next_tick:_,failures:_}=server;
        let address=api.local_addr().unwrap();drop(api);drop(selected);drop(manifest);drop(indexer_health);
        let runtime=owned.unwrap();drop(runtime.history);drop(runtime.setup_original);drop(runtime.root_pending);drop(runtime.root_late_probe);
        let mut main=RetainedPairLocalMain::from_parts(runner,pair,runtime.owner,bootstrap.profile,
            address,WEB_ORIGIN.into(),1).expect("PAIR_MAIN_SHARED_ASSEMBLY_REQUIRED");
        println!("FP005_PAIR_RETAINED_MAIN_SETUP_OK SAME_STORE=true SAME_COHORT=true SAME_NATIVE_OWNER=true SHARED_MAIN=true");
        let work=catch_unwind(AssertUnwindSafe(||->DrainResult<bool> {
            let before={let (runner,_,_,_)=main.parts_mut()?;
                // from_parts migrated the social namespace on the held pair Store.
                assert!(runner.store_mut().social_profile([7; 32]).unwrap().is_none(),"RETAINED_PAIR_SOCIAL_NAMESPACE");
                runner.store().closed_root_preimage_data().map_err(|_|DrainError::Storage)?};
            for (run,cursor,bearer,origin,expected_status) in [(3u64,"0",token.as_str(),WEB_ORIGIN,503u16),
                (2,"1",token.as_str(),WEB_ORIGIN,409),(2,"0","not-a-session",WEB_ORIGIN,401),
                (2,"0",token.as_str(),"http://127.0.0.1:4174",400)] {
                let body=serde_json::json!({"request_id":format!("retained-main-refusal-{run}-{cursor}"),
                    "expected_cursor":cursor,"through_seq":"3","consent_version":1}).to_string();
                let request=format!("POST /v1/demo/runs/{run}/advance HTTP/1.1\r\nHost: {address}\r\nOrigin: {origin}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\nAuthorization: Bearer {bearer}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len());
                let response=main.response(request.as_bytes())?;
                let expected_prefix=format!("HTTP/1.1 {expected_status} ");
                if !response.starts_with(expected_prefix.as_bytes()) {return Ok(false);}
                let (runner,_,_,_)=main.parts_mut()?;
                if before!=runner.store().closed_root_preimage_data().map_err(|_|DrainError::Storage)? {return Ok(false);}
            }
            println!("FP005_PAIR_RETAINED_MAIN_REFUSALS_OK N=4 THIRD_RUN=true CURSOR=true AUTH=true ORIGIN=true SQL_UNCHANGED=true");
            for run in [2u64,1] {
                let body=serde_json::json!({"request_id":format!("retained-main-native-advance-{run}"),
                    "expected_cursor":"0","through_seq":"3","consent_version":1}).to_string();
                let route=format!("/v1/demo/runs/{run}/advance");
                let response=std::thread::scope(|scope|->DrainResult<Vec<u8>> {
                    let address=main.address()?;let token=&token;
                    let client=scope.spawn(move ||->DrainResult<Vec<u8>> {
                        use std::io::{Read,Write};
                        // Test observation may wait ten seconds; this does not
                        // qualify the unchanged production two-second budget.
                        let observation_started=Instant::now();
                        let observation_deadline=observation_started.checked_add(PAIR_MAIN_TEST_HTTP_OBSERVATION_TIMEOUT)
                            .ok_or(DrainError::Context)?;
                        let mut stream=std::net::TcpStream::connect_timeout(&address,Duration::from_secs(1)).map_err(|_|DrainError::Chain)?;
                        stream.set_write_timeout(Some(Duration::from_secs(2))).map_err(|_|DrainError::Chain)?;
                        let request=format!("POST {route} HTTP/1.1\r\nHost: {address}\r\nOrigin: {WEB_ORIGIN}\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nSec-Fetch-Site: same-site\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len());
                        stream.write_all(request.as_bytes()).map_err(|_|DrainError::Chain)?;
                        let mut response=Vec::new();let mut chunk=[0u8;8192];
                        loop {
                            let remaining=observation_deadline.checked_duration_since(Instant::now())
                                .filter(|value|!value.is_zero()).ok_or(DrainError::Context)?;
                            stream.set_read_timeout(Some(remaining)).map_err(|_|DrainError::Chain)?;
                            let count=stream.read(&mut chunk).map_err(|error|{
                                println!("FP005_PAIR_MAIN_CLIENT_REFUSAL RUN={run} OP=read KIND={:?}",error.kind());
                                DrainError::Chain})?;
                            if observation_started.elapsed()>=PAIR_MAIN_TEST_HTTP_OBSERVATION_TIMEOUT {return Err(DrainError::Context);}
                            if count==0 {break;}
                            if response.len().checked_add(count).is_none_or(|length|length>16384) {return Err(DrainError::Context);}
                            response.extend_from_slice(&chunk[..count]);
                        }
                        if response.len()>16384 {return Err(DrainError::Context);}Ok(response)
                    });
                    let service_started=Instant::now();
                    loop {if main.serve_ready()? {break;}if service_started.elapsed()>=PAIR_MAIN_TEST_HTTP_OBSERVATION_TIMEOUT {return Err(DrainError::Context);}
                        std::thread::yield_now();}
                    println!("FP005_PAIR_MAIN_HTTP_SERVICE RUN={run} ELAPSED_MS={} TEST_OBSERVER_TIMEOUT_MS=10000 HTTP2_QUALIFICATION=false",service_started.elapsed().as_millis());
                    if service_started.elapsed()>=PAIR_MAIN_TEST_HTTP_OBSERVATION_TIMEOUT {return Err(DrainError::Context);}
                    client.join().map_err(|_|DrainError::Chain)?
                })?;
                if !response.starts_with(b"HTTP/1.1 200 ") {
                    let status=std::str::from_utf8(response.get(9..12).unwrap_or(b"---")).unwrap_or("---");
                    println!("FP005_PAIR_MAIN_ADVANCE_REFUSAL RUN={run} STATUS={status}");
                    return Ok(false);
                }
            }
            let restart=main.restart_same_store().expect("PAIR_MAIN_REAL_SQL_RESTART_REQUIRED");
            assert_eq!(restart["class"],"actual_root_main_store_restart");
            assert_eq!(restart["protected_image_before"],restart["protected_image_after"]);
            assert_eq!(restart["root_process_continuous"],true);assert_eq!(restart["native_process_continuous"],true);
            println!("FP005_PAIR_RETAINED_STORE_RESTART {}",restart);
            let (runner,history,owner,profile)=main.parts_mut()?;
            let before=crate::store::owned_member_capture_cost();
            let cold_started=Instant::now();
            let hero=runner.store_mut().capture_owned_fixed_pair_member(history,owner,profile,1).map_err(|_|DrainError::Context)?;
            let fault=runner.store_mut().capture_owned_fixed_pair_member(history,owner,profile,2).map_err(|_|DrainError::Context)?;
            let cold_elapsed=cold_started.elapsed();
            let cold=crate::store::owned_member_capture_cost();
            let warm_started=Instant::now();
            let hero_repeat=runner.store_mut().capture_owned_fixed_pair_member(history,owner,profile,1).map_err(|_|DrainError::Context)?;
            let fault_repeat=runner.store_mut().capture_owned_fixed_pair_member(history,owner,profile,2).map_err(|_|DrainError::Context)?;
            let warm_elapsed=warm_started.elapsed();
            let warm=crate::store::owned_member_capture_cost();
            println!("FP005_PAIR_MEMBER_CAPTURE COLD_RECON={} WARM_RECON={} COLD_IMAGES={} WARM_IMAGES={} COLD_CUSTODY={} WARM_CUSTODY={} COLD_MS={} WARM_MS={} COLD_DECODE_MS={} WARM_DECODE_MS={} COLD_IMAGE_MS={} WARM_IMAGE_MS={}",
                cold.0-before.0,warm.0-cold.0,cold.1-before.1,warm.1-cold.1,
                cold.2-before.2,warm.2-cold.2,cold_elapsed.as_millis(),warm_elapsed.as_millis(),
                (cold.3-before.3)/1_000_000,(warm.3-cold.3)/1_000_000,
                (cold.4-before.4)/1_000_000,(warm.4-cold.4)/1_000_000);
            assert_eq!(cold.0-before.0,2,"BOTH_PAIR_MEMBERS_RECONSTRUCTED_ON_FIRST_CAPTURE");
            assert_eq!(warm.0-cold.0,0,"SAME_SQL_PAIR_MEMBER_DECODE_REUSED");
            assert_eq!((cold.1-before.1,warm.1-cold.1),(2,2),"FRESH_SQL_IMAGE_ON_EVERY_MEMBER_CAPTURE");
            assert_eq!((cold.2-before.2,warm.2-cold.2),(4,4),"TWO_NATIVE_CUSTODY_CUTS_PER_MEMBER_CAPTURE");
            assert_eq!(hero,hero_repeat);assert_eq!(fault,fault_repeat);
            let setup=|stage:&str|{println!("FP005_PAIR_MEMBER_CACHE_SETUP_REFUSAL STAGE={stage}");DrainError::Storage};
            let path=runner.store().retained_main_database_path().map_err(|_|setup("path"))?;
            // The permanent writer lock forbids a second Store on the same database,
            // so the foreign incarnation is a fresh Store over an exact SQL copy.
            let copy=path.with_file_name("fp058-foreign-member-cache.sqlite");
            rusqlite::Connection::open(&path).map_err(|_|setup("copy-open"))?
                .execute("VACUUM INTO ?1",[copy.to_str().ok_or_else(||setup("copy-path"))?]).map_err(|_|setup("copy"))?;
            let unforeign=crate::store::owned_member_capture_cost();
            let foreign_refused={let mut foreign=Store::open(&copy).map_err(|_|setup("foreign-open"))?;
                foreign.capture_owned_fixed_pair_member(history,owner,profile,1).is_err()};
            let foreign_cost=crate::store::owned_member_capture_cost();
            for leftover in [copy.with_file_name("fp058-foreign-member-cache.sqlite.writer-lock"),copy] {
                std::fs::remove_file(leftover).map_err(|_|setup("copy-cleanup"))?;
            }
            assert!(foreign_refused,"FOREIGN_STORE_MUST_NOT_ADOPT_PAIR_MEMBER_CACHE");
            // After the leading custody cut, the Store incarnation check refuses
            // before any SQL image or member decode.
            assert_eq!((foreign_cost.0,foreign_cost.1),(unforeign.0,unforeign.1),
                "FOREIGN_STORE_REFUSES_BEFORE_IMAGE_AND_DECODE");
            assert!(runner.store_mut().capture_owned_fixed_pair_member(history,owner,profile,3).is_err(),
                "UNKNOWN_PAIR_SELECTOR_MUST_NOT_HIT_MEMBER_CACHE");
            let other=rusqlite::Connection::open(&path).map_err(|_|setup("other-open"))?;
            other.execute("INSERT INTO meta(key,value) VALUES('fp058-member-cache-drift',x'01')",[])
                .map_err(|_|setup("drift-insert"))?;
            let changed=crate::store::owned_member_capture_cost();
            assert!(runner.store_mut().capture_owned_fixed_pair_member(history,owner,profile,1).is_err(),
                "FOREIGN_SQL_IMAGE_DRIFT_MUST_REFUSE_CACHED_MEMBER");
            assert_eq!(crate::store::owned_member_capture_cost().0,changed.0,
                "DRIFT_MUST_REFUSE_BEFORE_DECODE");
            other.execute("DELETE FROM meta WHERE key='fp058-member-cache-drift'",[])
                .map_err(|_|setup("drift-delete"))?;
            let restored=runner.store_mut().capture_owned_fixed_pair_member(history,owner,profile,1)
                .map_err(|_|DrainError::Context)?;
            assert_eq!(restored,hero,"RESTORED_SQL_MUST_REVALIDATE_MEMBER");
            assert_eq!(crate::store::owned_member_capture_cost().0,changed.0+1,
                "FOREIGN_SQL_ABA_MUST_RECONSTRUCT");
            history.flip_held_member_cache_test();
            let changed=crate::store::owned_member_capture_cost();
            assert!(runner.store_mut().capture_owned_fixed_pair_member(history,owner,profile,1).is_err(),
                "HELD_ADVANCE_DRIFT_MUST_REFUSE_CACHED_MEMBER");
            history.flip_held_member_cache_test();
            assert_eq!(runner.store_mut().capture_owned_fixed_pair_member(history,owner,profile,1)
                .map_err(|_|DrainError::Context)?,hero,"RESTORED_HELD_ADVANCE_MUST_REVALIDATE_MEMBER");
            assert_eq!(crate::store::owned_member_capture_cost().0,changed.0+1,
                "HELD_ABA_MUST_RECONSTRUCT");
            history.poison_member_cache_test();
            assert!(runner.store_mut().capture_owned_fixed_pair_member(history,owner,profile,1).is_err(),
                "POISONED_PAIR_MEMBER_MUST_NOT_USE_CACHED_DATA");
            Ok(hero.run().cursor==3 && fault.run().cursor==3 && hero.run().fixture!=fault.run().fixture)
        }));
        match &work {Ok(Err(error))=>println!("FP005_PAIR_MAIN_WORK_REFUSAL CLASS={error}"),Ok(Ok(false))=>println!("FP005_PAIR_MAIN_WORK_REFUSAL CLASS=cursor"),_=>{}}
        let close=main.close().expect("PAIR_MAIN_CONSUMING_CLOSE_REQUIRED");
        println!("FP005_PAIR_RETAINED_MAIN_CLOSE {}",serde_json::json!({"child_pid":close.child_pid,
            "ledger_root":close.ledger_root,"api_address":close.api_address.to_string(),"native_stop_completed":close.native_stop_completed,
            "api_endpoint_refused":close.api_endpoint_refused,"rpc_endpoint_refused":close.rpc_endpoint_refused,"ledger_root_gone":close.ledger_root_gone}));
        assert!(close.native_stop_completed && close.api_endpoint_refused && close.rpc_endpoint_refused && close.ledger_root_gone,
            "PAIR_MAIN_PHYSICAL_CLOSE_REQUIRED");
        assert!(started.elapsed()<Duration::from_secs(240),"PAIR_MAIN_ROOT240_REQUIRED");
        drop(root);
        match work {Ok(Ok(true))=>println!("PAIR_RETAINED_MAIN_NATIVE_SUCCESS BOTH_CURSOR=3 SHARED_MAIN=true DATA_AUTHORITY=false"),
            Ok(_)=>panic!("PAIR_RETAINED_HTTP_CURSOR_REQUIRED"),Err(payload)=>std::panic::resume_unwind(payload)}
    }

    // END FP005 FRESH ROOT CHILD SESSION.
    // This private cfg entry accepts no adopted owner/profile/Original or callback.
    fn closed_root_bootstrap()->DrainResult<(LocalApiServer,MainPublicRoot,BootstrapRoles)> {
        // Isolated physical Root entry precedes Store and SQLite worker startup.
        unsafe { crate::store::init_selected_sqlite_descriptor_probe() }.map_err(|_|DrainError::Storage)?;
        let root=MainPublicRoot::new();let roles=BootstrapRoles::new();
        let mint=Keypair::new();let buyer_token=Keypair::new();
        let socket=std::net::TcpListener::bind("127.0.0.1:0").map_err(|_|DrainError::Chain)?;
        let bind=socket.local_addr().map_err(|_|DrainError::Chain)?.to_string();drop(socket);
        intent(&root,&bind,&roles,&mint);
        let args=owned_local_api_args(["--db",".local/fp005/root-preissued.db","--bind",&bind,
            "--web-origin",WEB_ORIGIN,"--owned-intent",".local/fp005/owned-intent.json"]
            .into_iter().map(OsString::from).collect())?;
        let repo=std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        let mut server=std::thread::scope(|scope| {
            let mut fixed_initializer=|data:OwnedMainStartupData| {
                let root_path=repo;let roles=&roles;let mint=&mint;let token=&buyer_token;
                Ok(scope.spawn(move ||initialize_owned_main_native(data,root_path,roles,mint,token)))
            };
            // scope joins even if a later fallible composer operation returns
            // before its explicit finish_owned_main_setup join.
            compose_owned_local_api(&args,&root.0,replay(),Some(&mut fixed_initializer))
        })?;
        // compose_owned_local_api migrated the social namespace on its Store.
        assert!(server.runner.store_mut().social_profile([7; 32]).unwrap().is_none(),"OWNED_MAIN_SOCIAL_NAMESPACE");
        let runtime=server.owned.as_mut().ok_or(DrainError::Context)?;
        if runtime.setup_original.is_none() || runtime.history.is_some() {return Err(DrainError::Context);}
        runtime.root_birth=Some(Arc::new(ClosedRootBirth {_private:()}));
        Ok((server,root,roles))
    }
    fn root_auth(server:&mut LocalApiServer,roles:&BootstrapRoles)
        ->DrainResult<(crate::auth::ServerAuthPolicy,crate::auth::VerifiedWalletPrincipal,u64)> {
        use crate::auth::{ServerAuthPolicy,VerifyProof};
        let policy=ServerAuthPolicy::from_store(WEB_ORIGIN,server.runner.store_mut()).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=AUTH_POLICY RESULT=ERR CLASS=CONTEXT");DrainError::Context})?;
        let now=SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=AUTH_CLOCK RESULT=ERR CLASS=CONTEXT");DrainError::Context})?.as_secs();
        let store=server.runner.store_mut();let challenge=store.auth_challenge(&policy,roles.admin.pubkey(),now).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=AUTH_CHALLENGE RESULT=ERR CLASS=CONTEXT");DrainError::Context})?;
        let signature=roles.admin.sign_message(challenge.as_bytes());
        let nonce=challenge.message().lines().find_map(|line|line.strip_prefix("Nonce: ")).ok_or(DrainError::Context).map_err(|error|{println!("FP005_ROOT_PHASE STAGE=AUTH_NONCE RESULT=ERR CLASS=CONTEXT");error})?;
        let grant=store.auth_verify(&policy,&VerifyProof {challenge_id:nonce,account:roles.admin.pubkey(),
            signed_message:challenge.as_bytes(),signature:signature.as_ref().try_into().map_err(|_|{println!("FP005_ROOT_PHASE STAGE=AUTH_SIGNATURE RESULT=ERR CLASS=CONTEXT");DrainError::Context})?,
            signature_type:"ed25519"},now).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=AUTH_VERIFY RESULT=ERR CLASS=CONTEXT");DrainError::Context})?;
        let principal=store.authenticate_wallet(&policy,grant.token(),now).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=AUTH_PRINCIPAL RESULT=ERR CLASS=CONTEXT");DrainError::Context})?;
        Ok((policy,principal,now))
    }
    impl LocalApiServer {
        fn start_closed_root(&mut self,policy:&crate::auth::ServerAuthPolicy,
            principal:&crate::auth::VerifiedWalletPrincipal,now:u64)->DrainResult<()> {
            let runtime=self.owned.as_mut().ok_or(DrainError::Context).map_err(|error|{println!("FP005_ROOT_PHASE STAGE=START RESULT=ERR CLASS=CONTEXT");error})?;
            if runtime.root_birth.is_none() || runtime.history.is_some() {println!("FP005_ROOT_PHASE STAGE=START RESULT=ERR CLASS=CONTEXT");return Err(DrainError::Context);}
            let setup_original=runtime.setup_original.take().ok_or(DrainError::Context).map_err(|error|{println!("FP005_ROOT_PHASE STAGE=START RESULT=ERR CLASS=CONTEXT");error})?;
            runtime.owner.validate_original_demo_context(&self.bootstrap.profile,&setup_original).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=START_SETUP RESULT=ERR CLASS=CHAIN");DrainError::Chain})?;
            let floor=self.runner.store().context_floor().map_err(|_|{println!("FP005_ROOT_PHASE STAGE=START_FLOOR RESULT=ERR CLASS=STORAGE");DrainError::Storage})?;
            let original=runtime.owner.observe_original_demo_context(&self.bootstrap.profile,0,floor).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=START_CONTEXT RESULT=ERR CLASS=CHAIN");DrainError::Chain})?;
            drop(setup_original);
            let request=crate::store::DemoStartRequest {match_id:self.bootstrap.selection.match_id.clone(),
                source_digest:self.bootstrap.selection.source_digest,run_id:1,request_id:"closed-root-start".into(),
                expected_cursor:0,consent_version:1};
            let (_,history)=self.runner.store_mut().start_owned_demo_history(&mut runtime.owner,original,
                crate::public_replay::ApprovedPublicArtifacts::repository().map_err(|_|{println!("FP005_ROOT_PHASE STAGE=START_ARTIFACTS RESULT=ERR CLASS=CONTEXT");DrainError::Context})?,
                &self.bootstrap.profile,&runtime.expected_index,PlannerPolicy {admission_window_slots:20},
                policy,principal,&request,||Ok(now)).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=START RESULT=ERR CLASS=CONTEXT");DrainError::Context})?;
            runtime.history=Some(history);Ok(())
        }
        fn issue_root_advance(&mut self,request:&crate::store::DemoAdvanceRequest)->DrainResult<()> {
            let runtime=self.owned.as_mut().ok_or(DrainError::Context).map_err(|error|{println!("FP005_ROOT_PHASE STAGE=A_RUNTIME RESULT=ERR CLASS=CONTEXT");error})?;
            let birth=runtime.root_birth.as_ref().ok_or(DrainError::Context).map_err(|error|{println!("FP005_ROOT_PHASE STAGE=A_BIRTH RESULT=ERR CLASS=CONTEXT");error})?.clone();
            if runtime.root_pending.is_some() {println!("FP005_ROOT_PHASE STAGE=A_PENDING RESULT=ERR CLASS=CONTEXT");return Err(DrainError::Context);}
            let history=runtime.history.as_ref().ok_or(DrainError::Context).map_err(|error|{println!("FP005_ROOT_PHASE STAGE=A_HISTORY RESULT=ERR CLASS=CONTEXT");error})?;
            let floor=self.runner.store().context_floor().map_err(|_|{println!("FP005_ROOT_PHASE STAGE=A_FLOOR RESULT=ERR CLASS=STORAGE");DrainError::Storage})?;
            println!("FP005_ROOT_PHASE STAGE=A_FLOOR RESULT=OK CLASS=NONE");
            let context=runtime.owner.observe_original_demo_context(&self.bootstrap.profile,0,floor).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=A_CONTEXT RESULT=ERR CLASS=CHAIN");DrainError::Chain})?;
            println!("FP005_ROOT_PHASE STAGE=A_CONTEXT RESULT=OK CLASS=NONE");
            let read=self.runner.store().owned_demo_advance_read_request(history,&self.bootstrap.profile,
                context.original().context(),request).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=A_READ_REQUEST RESULT=ERR CLASS=CONTEXT");DrainError::Context})?;
            println!("FP005_ROOT_PHASE STAGE=A_READ_REQUEST RESULT=OK CLASS=NONE");
            let original=runtime.owner.observe_original_demo_snapshot(&self.bootstrap.profile,0,
                read.persisted_floor.max(read.observed_floor),&read).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=A_SNAPSHOT RESULT=ERR CLASS=CHAIN");DrainError::Chain})?;
            println!("FP005_ROOT_PHASE STAGE=A_SNAPSHOT RESULT=OK CLASS=NONE");
            let next=runtime.root_sequence.checked_add(1).ok_or(DrainError::Context).map_err(|error|{println!("FP005_ROOT_PHASE STAGE=A_SEQUENCE RESULT=ERR CLASS=CONTEXT");error})?;
            let reservation=self.runner.store().issue_closed_root_advance(birth,next,history,&mut runtime.owner,
                original,read,&self.bootstrap.profile,request).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=A_RESERVATION RESULT=ERR CLASS=CONTEXT");DrainError::Context})?;
            println!("FP005_ROOT_PHASE STAGE=A_RESERVATION RESULT=OK CLASS=NONE");
            runtime.root_sequence=next;runtime.root_pending=Some(reservation);Ok(())
        }
        fn consume_root_advance(&mut self,policy:&crate::auth::ServerAuthPolicy,
            principal:&crate::auth::VerifiedWalletPrincipal,request:&crate::store::DemoAdvanceRequest,now:u64)
            ->DrainResult<crate::store::DemoRunOutcome> {
            let runtime=self.owned.as_mut().ok_or(DrainError::Context)?;
            // One-use is burned BEFORE any fallible writer/admission operation.
            let reservation=runtime.root_pending.take().ok_or(DrainError::Context)?;
            let birth=runtime.root_birth.as_ref().ok_or(DrainError::Context)?;
            let history=runtime.history.as_mut().ok_or(DrainError::Context)?;
            let diagnostic_b=runtime.root_late_probe.take();
            self.runner.store_mut().consume_closed_root_advance(birth,runtime.root_sequence,reservation,
                history,&mut runtime.owner,&self.bootstrap.profile,policy,principal,request,||SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|v|v.as_secs()).map_err(|_|crate::auth::AuthError::Refused),diagnostic_b)
                .map_err(|_|DrainError::Context)
        }
    }
    #[test]
    #[ignore="closed genuine Root bootstrap and preissued Original; explicit Root native 240s only"]
    fn actual_closed_root_preissued_a_survives_late_b_before_effect() {
        let started=Instant::now();
        let (server,root,roles)=closed_root_bootstrap().map_err(|error|{println!("FP005_ROOT_PHASE STAGE=BOOTSTRAP RESULT=ERR CLASS=DRAIN");error}).expect("ROOT_CLOSED_BOOTSTRAP_REQUIRED");
        println!("FP005_ROOT_PHASE STAGE=BOOTSTRAP RESULT=OK CLASS=NONE");
        let (outcome,closed)=retain_owner_through_client(server,|server| {
            let (policy,principal,now)=root_auth(server,&roles).map_err(|error|{println!("FP005_ROOT_PHASE STAGE=AUTH RESULT=ERR CLASS=DRAIN");error})?;
        println!("FP005_ROOT_PHASE STAGE=AUTH RESULT=OK CLASS=NONE");
            server.start_closed_root(&policy,&principal,now).map_err(|error|{println!("FP005_ROOT_PHASE STAGE=START RESULT=ERR CLASS=DRAIN");error}).expect("ROOT_START_EXACT_FLOOR_REQUIRED");
        println!("FP005_ROOT_PHASE STAGE=START RESULT=OK CLASS=NONE");
            let request=crate::store::DemoAdvanceRequest {run_id:1,request_id:"root-preissued-0-3".into(),
                expected_cursor:0,through_seq:3,consent_version:1};
            assert!(server.manifest.rows().iter().take(3).all(|row|row.clock_ms==0));
            server.issue_root_advance(&request)?;
            assert!(server.issue_root_advance(&request).is_err(),"ROOT_ONE_OUTSTANDING_REQUIRED");
            let runtime=server.owned.as_mut().unwrap();let history=runtime.history.as_ref().unwrap();
            let held=runtime.root_pending.as_ref().unwrap();
            let a=server.runner.store().closed_root_reservation_data(held).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=A_PREDICTION RESULT=ERR CLASS=CONTEXT");DrainError::Context})?;
            println!("FP005_ROOT_PHASE STAGE=A_PREDICTION RESULT=OK CLASS=NONE");
            // Wait only on actual native Slot; no SQL/index/runner tick occurs.
            let held_slot=runtime.root_pending.as_ref().unwrap().input_context_slot();
            let rpc=owned_main_native_setup::setup_rpc(runtime.owner.url());
            while rpc.slot(0).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=B_WAIT_SLOT RESULT=ERR CLASS=CHAIN");DrainError::Chain})?<=held_slot {
                if started.elapsed()>=Duration::from_secs(220) {println!("FP005_ROOT_PHASE STAGE=B_WAIT_SLOT RESULT=ERR CLASS=CONTEXT");return Err(DrainError::Context);}
                std::thread::sleep(Duration::from_millis(50));
            }
            println!("FP005_ROOT_PHASE STAGE=B_WAIT_SLOT RESULT=OK CLASS=NONE");
            // B is a fresh actual native read under the SAME frozen SQL/request.
            let floor=server.runner.store().context_floor().map_err(|_|{println!("FP005_ROOT_PHASE STAGE=B_FLOOR RESULT=ERR CLASS=STORAGE");DrainError::Storage})?;
            println!("FP005_ROOT_PHASE STAGE=B_FLOOR RESULT=OK CLASS=NONE");
            let context=runtime.owner.observe_original_demo_context(&server.bootstrap.profile,0,floor).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=B_CONTEXT RESULT=ERR CLASS=CHAIN");DrainError::Chain})?;
            println!("FP005_ROOT_PHASE STAGE=B_CONTEXT RESULT=OK CLASS=NONE");
            let read=server.runner.store().owned_demo_advance_read_request(history,&server.bootstrap.profile,
                context.original().context(),&request).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=B_READ_REQUEST RESULT=ERR CLASS=CONTEXT");DrainError::Context})?;
            println!("FP005_ROOT_PHASE STAGE=B_READ_REQUEST RESULT=OK CLASS=NONE");
            let b_original=runtime.owner.observe_original_demo_snapshot(&server.bootstrap.profile,0,
                read.persisted_floor.max(read.observed_floor),&read).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=B_SNAPSHOT RESULT=ERR CLASS=CHAIN");DrainError::Chain})?;
            println!("FP005_ROOT_PHASE STAGE=B_SNAPSHOT RESULT=OK CLASS=NONE");
            let b=server.runner.store().closed_root_candidate_data(history,&mut runtime.owner,&b_original,&read,
                &server.bootstrap.profile,&request).map_err(|_|{println!("FP005_ROOT_PHASE STAGE=B_PREDICTION RESULT=ERR CLASS=CONTEXT");DrainError::Context})?;
            println!("FP005_ROOT_PHASE STAGE=B_PREDICTION RESULT=OK CLASS=NONE");
            assert_eq!(a.1,b.1,"ROOT_FROZEN_SQL_PREIMAGE_REQUIRED");
            assert_ne!(a.0,b.0,"ROOT_INDEPENDENT_NATIVE_RECORDS_REQUIRED");
            assert_ne!(a.2,b.2,"ROOT_INDEPENDENT_NATIVE_IMAGES_REQUIRED");
            println!("FP005_ROOT_PREISSUED_SETUP_OK A_RECORD={} B_RECORD={} BEFORE={} A_AFTER={} B_AFTER={}",
                crate::replay::hex_digest(digest_bytes(&a.0)),crate::replay::hex_digest(digest_bytes(&b.0)),
                crate::replay::hex_digest(a.1),crate::replay::hex_digest(a.2),crate::replay::hex_digest(b.2));
            runtime.root_late_probe=Some((b_original,read));
            assert_eq!(server.runner.store().closed_root_preimage_data().unwrap(),a.1);
            let result=server.consume_root_advance(&policy,&principal,&request,now)?;
            assert_eq!(result.cursor,3);
            assert_eq!(server.runner.store().closed_root_preimage_data().unwrap(),a.2);
            assert!(server.consume_root_advance(&policy,&principal,&request,now).is_err(),"ROOT_RECONSUME_REQUIRED");
            assert!(started.elapsed()<Duration::from_secs(240),"ROOT_DIAGNOSTIC_240_REQUIRED");
            println!("FP005_ROOT_PREISSUED_COMMITTED HELD_A_EXACT=true CURSOR=3 REGISTRY_IMPORT=false");
            Ok(())
        },LocalApiServer::close_owned_for_test);
        let closed=closed.expect("ROOT_CONSUMING_CLOSE_REQUIRED");
        println!("FP005_ROOT_PREISSUED_CLOSE {}",json!({"child_pid":closed.child_pid,
            "ledger_root":closed.ledger_root,"observer_probes_closed":closed.observer_probes_closed,
            "stop_retained_returned_ok":closed.stop_retained_returned_ok,
            "held_child_wait_method":"ClosedOwnedRun::stop_retained","exit_status":closed.exit_status,
            "registered_pgid":closed.registered_pgid,"registered_group_absent":closed.registered_group_absent,
            "group_query_helpers_closed":closed.group_query_helpers_closed,
            "api_endpoint_refused":closed.api_endpoint_refused,"rpc_endpoint_refused":closed.rpc_endpoint_refused,
            "ledger_root_gone":closed.ledger_root_gone,"elapsed_ms":started.elapsed().as_millis().to_string()}));
        assert_eq!(closed.registered_pgid, Some(closed.child_pid));
        assert!(closed.exit_status.is_some());
        assert!(closed.registered_group_absent && closed.group_query_helpers_closed);
        assert!(closed.observer_probes_closed && closed.stop_retained_returned_ok
            && closed.api_endpoint_refused && closed.rpc_endpoint_refused && closed.ledger_root_gone);
        drop(root);drop(roles);
        assert!(started.elapsed()<Duration::from_secs(240),"ROOT_TOTAL_DIAGNOSTIC_240_REQUIRED");
        match outcome {Ok(result)=>assert!(result.is_ok(),"ROOT_PREISSUED_WORK_REQUIRED"),Err(payload)=>std::panic::resume_unwind(payload)}
    }

    #[test]
    #[ignore = "genuine55min; Root native runner cap4500s, original client dual-clock cap4200s; no current/send1 claim before actual run"]
    fn actual_fresh_main_http_full_current_and_cleanup() {
        with_actual_owned_main(
            |server, budget, roles, startup, _| client_work(server, budget, roles, startup),
            |_| (),
        );
    }

    #[test]
    #[ignore = "genuine short cost diagnostic n1; setup180s/body dual-clock30s; Root sole native runner"]
    fn actual_fresh_main_start_and_custody_cost_diagnostic() {
        let data = Arc::new(Mutex::new(MainCostData::default()));
        let work_data = Arc::clone(&data);
        with_actual_owned_main(
            |server, budget, roles, startup, setup_span| {
                let mut cost = work_data
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                cost_diagnostic_client(server, budget, roles, startup, setup_span, &mut cost)
            },
            |outcome| {
                let cost = data.lock().unwrap_or_else(|poison| poison.into_inner());
                let work_status = match outcome {
                    Ok(Ok(())) => "returned_ok",
                    Ok(Err(_)) => "returned_error",
                    Err(_) => "caught_panic",
                };
                println!(
                    "FP005_MAIN_COST_RESULT {}",
                    json!({"schema":"fp005.main-owned-cost-diagnostic/v1",
                "evidence_class":"simulated","n":1,"work_outcome":work_status,
                "setup":cost.setup,"native_capture":cost.native_capture,
                "single_custody_validation":cost.single_validation,"auth":cost.auth,
                "client_roundtrip":cost.start_roundtrip,"status_history_outcome":cost.status_history,
                "body":cost.body,"native_clock":cost.native_clock,
                "start_status":cost.start_status,"held_history":cost.held_history,
                "budget_qualification":cost.budget_qualification,"processing_only":"UNKNOWN",
                "lsof_attribution":"UNKNOWN","post_start_native_probe":"NOT_RUN"})
                );
            },
        );
    }
}
// END FP005 MAIN GENUINE CONTROLS.

// BEGIN FP005 SAME IMAGE PEER OBSERVER DATA.
// DATA only: kernel observations cannot issue an original, session, capability,
// writer lease, Root role, or permission to open durable state. The future closed
// constructor must separately own the genuine run, registry and newly made pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SameImagePeerError {
    UnsupportedPlatform,
    InvalidSelection,
    Socket,
    Process,
    Relationship,
    Stale,
    CoreFoundation,
    Security,
    Identity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SameImagePeerRelationship {
    HeldChild,
    ImmediateParent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SameImageProcessBirthData {
    pid: u32,
    parent_pid: u32,
    #[cfg(target_os="macos")] seconds: u64,
    #[cfg(target_os="macos")] microseconds: u64,
    #[cfg(target_os="linux")] linux: LinuxProcessBirthData,
}
#[cfg(target_os="linux")]
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
struct LinuxProcessBirthData {boot:[u8;16],start_ticks:u64}
#[cfg(target_os="linux")]
#[derive(Debug,Clone,PartialEq,Eq)]
struct LinuxExecutableData {device:u64,inode:u64,length:u64,sha256:[u8;32]}


#[derive(Debug, Clone, PartialEq, Eq)]
struct SameImageCodeDirectoryData {
    bytes: [u8; 64],
    length: u8,
    algorithm: u8,
}

// Intentionally private, without Serialize, conversion, adoption, or methods.
// Expected PID and relationship are selection DATA from the future actual Child
// or immediate parent; matching them never creates authority.
#[derive(Debug, Clone, PartialEq, Eq)]
struct UntrustedSameImagePeerData {
    own_birth: SameImageProcessBirthData,
    peer_birth: SameImageProcessBirthData,
    #[cfg(target_os="macos")] code_directory: SameImageCodeDirectoryData,
    #[cfg(target_os="linux")] image: LinuxExecutableData,
}
// Physical observations live beside the actual endpoint; never Clone/adopt a
// PID or serialized DATA to replace the held kernel objects.
struct HeldSameImagePeer {
    data:UntrustedSameImagePeerData,
    #[cfg(all(test,target_os="linux"))] native:same_image_peer_linux::Held,
}
impl std::ops::Deref for HeldSameImagePeer {
    type Target=UntrustedSameImagePeerData;
    fn deref(&self)->&Self::Target {&self.data}
}
impl HeldSameImagePeer {
    fn requalify_transport(&self,socket:&std::os::fd::OwnedFd,expected:&UntrustedSameImagePeerData,
        relationship:SameImagePeerRelationship)->Result<(),SameImagePeerError> {
        if &self.data!=expected{return Err(SameImagePeerError::Stale);}
        #[cfg(target_os="macos")] {same_image_peer_native::requalify_transport(socket,expected,relationship)}
        #[cfg(not(target_os="macos"))] {self.requalify(socket,expected,relationship)}
    }
    fn requalify(&self,socket:&std::os::fd::OwnedFd,expected:&UntrustedSameImagePeerData,
        relationship:SameImagePeerRelationship)->Result<(),SameImagePeerError> {
        if &self.data!=expected{return Err(SameImagePeerError::Stale);}
        #[cfg(all(test,target_os="linux"))] {self.native.verify(socket,expected,relationship)}
        #[cfg(target_os="macos")] {
            let current=same_image_peer_native::observe(socket,expected.peer_birth.pid,relationship,SameImageObserverControl::Observe)?;
            if &current!=expected {return Err(SameImagePeerError::Stale);}Ok(())
        }
        #[cfg(not(any(all(test,target_os="linux"),target_os="macos")))] {let _=(socket,relationship);Err(SameImagePeerError::UnsupportedPlatform)}
    }
}


#[derive(Clone, Copy)]
enum SameImageObserverControl {
    Observe,
    #[cfg(test)]
    FailSelfValidityAfterApi,
}

#[cfg(target_os = "macos")]
fn observe_same_image_peer_data(
    socket: &std::os::fd::OwnedFd,
    expected_peer: u32,
    relationship: SameImagePeerRelationship,
) -> Result<HeldSameImagePeer, SameImagePeerError> {
    same_image_peer_native::observe(socket, expected_peer, relationship, SameImageObserverControl::Observe)
        .map(|data|HeldSameImagePeer {data})
}

// Every Linux caller is a cfg(test) physical control; production builds keep
// the unsupported refusal below and carry none of this unsafe observer code.
#[cfg(all(test,target_os="linux"))]
fn observe_same_image_peer_data(socket:&std::os::fd::OwnedFd,expected_peer:u32,relationship:SameImagePeerRelationship)
    ->Result<HeldSameImagePeer,SameImagePeerError> {
    same_image_peer_linux::Held::capture(socket,expected_peer,relationship)
}
#[cfg(not(any(target_os = "macos",all(test,target_os="linux"))))]
fn observe_same_image_peer_data<T: ?Sized>(
    _socket: &T,
    _expected_peer: u32,
    _relationship: SameImagePeerRelationship,
) -> Result<HeldSameImagePeer, SameImagePeerError> {
    Err(SameImagePeerError::UnsupportedPlatform)
}

// Linux observations remain DATA; only the surrounding physical session owns
// Child/wait/retirement and can issue its existing one-use capability.
// A held process is a pidfd (never rebinds to a reused PID), its /proc
// directory handle, the boot_id + starttime birth and the opened executable;
// both processes must run the same executable inode, hashed once.
#[cfg(all(test,target_os="linux"))]
mod same_image_peer_linux {
    use super::*;
    use std::{ffi::CStr, io::{self, Read}, os::{fd::{AsRawFd, FromRawFd, OwnedFd}, unix::fs::MetadataExt}};
    use crate::native_public_hash::PublicPinSha256;
    fn bad()->io::Error {io::Error::from(io::ErrorKind::InvalidData)}
    fn error()->SameImagePeerError {SameImagePeerError::Process}
    fn boot()->Result<[u8;16],SameImagePeerError> {
        let mut f=fs::File::open("/proc/sys/kernel/random/boot_id").map_err(|_|error())?;
        let mut b=Vec::new();f.by_ref().take(65).read_to_end(&mut b).map_err(|_|error())?;
        if b.len()!=37 || b[36]!=b'\n' {return Err(error());}
        let text=std::str::from_utf8(&b[..36]).map_err(|_|error())?;
        let mut result=[0u8;16];let mut index=0;
        for (i,c) in text.bytes().enumerate() {
            if [8,13,18,23].contains(&i) {if c!=b'-' {return Err(error());}continue;}
            let value=match c {b'0'..=b'9'=>c-b'0',b'a'..=b'f'=>c-b'a'+10,_=>return Err(error())};
            result[index/2]=(result[index/2]<<4)|value;index+=1;
        }if index!=32{return Err(error());}Ok(result)
    }
    fn openat(dir:&OwnedFd,name:&CStr,flags:i32)->Result<fs::File,SameImagePeerError> {
        // SAFETY: `name` is NUL-terminated by type; a returned descriptor is new and owned here.
        let fd=unsafe {libc::openat(dir.as_raw_fd(),name.as_ptr(),flags|libc::O_CLOEXEC)};
        if fd<0 {return Err(error());}Ok(unsafe {fs::File::from_raw_fd(fd)})
    }
    fn birth(dir:&OwnedFd,pid:u32)->Result<SameImageProcessBirthData,SameImagePeerError> {
        let mut f=openat(dir,c"stat",libc::O_RDONLY|libc::O_NOFOLLOW|libc::O_NONBLOCK)?;
        let mut b=Vec::new();f.by_ref().take(4097).read_to_end(&mut b).map_err(|_|error())?;
        if b.len()>4096 {return Err(error());}
        let text=std::str::from_utf8(&b).map_err(|_|error())?;
        let (number,_)=text.split_once(" (").ok_or_else(error)?;
        if number.parse::<u32>().map_err(|_|error())?!=pid{return Err(error());}
        // comm may contain ") "; fields after the LAST one are fixed (proc(5)).
        let (_,tail)=text.rsplit_once(") ").ok_or_else(error)?;
        let fields:Vec<_>=tail.split_ascii_whitespace().collect();
        if fields.len()<20 || !matches!(fields[0],"R"|"S"|"D"|"T"|"t"|"I") {return Err(error());}
        let parent_pid=fields[1].parse::<u32>().map_err(|_|error())?;
        let start_ticks=fields[19].parse::<u64>().map_err(|_|error())?;
        if pid<=1 || parent_pid<=1 || start_ticks==0{return Err(error());}
        Ok(SameImageProcessBirthData {pid,parent_pid,linux:LinuxProcessBirthData {boot:boot()?,start_ticks}})
    }
    fn stable(a:&fs::Metadata,b:&fs::Metadata)->bool {
        a.is_file() && b.is_file() && a.dev()==b.dev() && a.ino()==b.ino() && a.len()==b.len()
            && a.mode()==b.mode() && a.uid()==b.uid() && a.gid()==b.gid()
            && a.mtime()==b.mtime() && a.mtime_nsec()==b.mtime_nsec()
            && a.ctime()==b.ctime() && a.ctime_nsec()==b.ctime_nsec()
    }
    struct Process {
        pidfd:OwnedFd, directory:OwnedFd, executable:fs::File,
        birth:SameImageProcessBirthData,metadata:fs::Metadata,
    }
    impl Process {
        // A pidfd becomes readable once its process has exited (zombie or reaped).
        fn alive(&self)->Result<(),SameImagePeerError> {
            let mut p=libc::pollfd {fd:self.pidfd.as_raw_fd(),events:libc::POLLIN,revents:0};
            // SAFETY: one valid pollfd, zero timeout.
            if unsafe {libc::poll(&mut p,1,0)}!=0 || p.revents!=0 {return Err(SameImagePeerError::Stale);}Ok(())
        }
        fn capture(pid:u32)->Result<Self,SameImagePeerError> {
            if pid<=1 || pid>i32::MAX as u32{return Err(SameImagePeerError::InvalidSelection);}
            // SAFETY: pidfd_open(pid_t, unsigned int) returns a new CLOEXEC descriptor or -1.
            let fd=unsafe {libc::syscall(libc::SYS_pidfd_open,pid as libc::pid_t,0 as libc::c_uint)};
            if fd<0 || fd>libc::c_long::from(i32::MAX) {return Err(error());}
            let pidfd=unsafe {OwnedFd::from_raw_fd(fd as i32)};
            let name=std::ffi::CString::new(format!("/proc/{pid}")).map_err(|_|error())?;
            // SAFETY: NUL-terminated path; a returned descriptor is new and owned here.
            let fd=unsafe {libc::open(name.as_ptr(),libc::O_PATH|libc::O_DIRECTORY|libc::O_NOFOLLOW|libc::O_CLOEXEC)};
            if fd<0{return Err(error());}let directory=unsafe {OwnedFd::from_raw_fd(fd)};
            let selected=birth(&directory,pid)?;
            // /proc/<pid>/exe is an intentional kernel symlink. Keep the opened
            // regular image, not an O_PATH handle to the symlink itself.
            let executable=openat(&directory,c"exe",libc::O_RDONLY|libc::O_NONBLOCK)?;
            let metadata=executable.metadata().map_err(|_|error())?;
            if !metadata.is_file() || metadata.len()==0 || metadata.len()>128*1024*1024
                || metadata.mode()&0o111==0 {return Err(SameImagePeerError::Identity);}
            // verify() starts with alive(): the pidfd process still running
            // proves the /proc directory opened after it is the same process.
            let value=Self {pidfd,directory,executable,birth:selected,metadata};value.verify()?;Ok(value)
        }
        fn verify(&self)->Result<(),SameImagePeerError> {
            self.alive()?;
            if birth(&self.directory,self.birth.pid)?!=self.birth {return Err(SameImagePeerError::Stale);}
            let current=openat(&self.directory,c"exe",libc::O_RDONLY|libc::O_NONBLOCK)?;
            if !stable(&self.metadata,&current.metadata().map_err(|_|error())?)
                || !stable(&self.metadata,&self.executable.metadata().map_err(|_|error())?) {
                return Err(SameImagePeerError::Identity);
            }
            if birth(&self.directory,self.birth.pid)?!=self.birth {return Err(SameImagePeerError::Stale);}
            self.alive()
        }
    }
    pub(super) struct Held {own:Process,peer:Process,relationship:SameImagePeerRelationship,socket:(u64,u64)}
    // The same CLOEXEC socket inode, with SO_PASSCRED so every DATA byte carries
    // kernel SCM_CREDENTIALS.
    fn socket_identity(socket:&OwnedFd)->Result<(u64,u64),SameImagePeerError> {
        let mut stat:libc::stat=unsafe {std::mem::zeroed()};
        let mut enabled=0i32;let mut length=std::mem::size_of_val(&enabled) as libc::socklen_t;
        // SAFETY: valid descriptor and out-pointers sized by `length`/`stat`.
        let flags=unsafe {libc::fcntl(socket.as_raw_fd(),libc::F_GETFD)};
        if flags<0 || flags&libc::FD_CLOEXEC==0 || unsafe {libc::fstat(socket.as_raw_fd(),&mut stat)}!=0
            || stat.st_mode&libc::S_IFMT!=libc::S_IFSOCK || unsafe {libc::getsockopt(socket.as_raw_fd(),libc::SOL_SOCKET,
                libc::SO_PASSCRED,(&mut enabled as *mut i32).cast(),&mut length)}!=0 || enabled!=1
            || length as usize!=std::mem::size_of_val(&enabled) {return Err(SameImagePeerError::Socket);}
        Ok((stat.st_dev,stat.st_ino))
    }
    impl Held {
        pub(super) fn capture(socket:&OwnedFd,pid:u32,relationship:SameImagePeerRelationship)
            ->Result<HeldSameImagePeer,SameImagePeerError> {
            let socket_id=socket_identity(socket)?;
            let own=Process::capture(std::process::id())?;
            if pid==own.birth.pid{return Err(SameImagePeerError::InvalidSelection);}
            let peer=Process::capture(pid)?;
            match relationship {
                SameImagePeerRelationship::HeldChild if peer.birth.parent_pid!=own.birth.pid=>return Err(SameImagePeerError::Socket),
                SameImagePeerRelationship::ImmediateParent if own.birth.parent_pid!=peer.birth.pid=>return Err(SameImagePeerError::Socket),_=>{}
            }
            if !stable(&own.metadata,&peer.metadata) {return Err(SameImagePeerError::Identity);}
            let mut h=PublicPinSha256::new().map_err(|_|SameImagePeerError::Identity)?;
            let mut file=&own.executable;let mut count=0u64;let mut buffer=[0u8;64*1024];
            loop {let n=file.read(&mut buffer).map_err(|_|SameImagePeerError::Identity)?;if n==0{break;}
                count=count.checked_add(n as u64).ok_or(SameImagePeerError::Identity)?;
                if count>own.metadata.len(){return Err(SameImagePeerError::Identity);}
                h.update(&buffer[..n]).map_err(|_|SameImagePeerError::Identity)?;
            }
            if count!=own.metadata.len(){return Err(SameImagePeerError::Identity);}
            let image=LinuxExecutableData {device:own.metadata.dev(),inode:own.metadata.ino(),length:count,
                sha256:h.finish().map_err(|_|SameImagePeerError::Identity)?};
            let data=UntrustedSameImagePeerData {own_birth:own.birth,peer_birth:peer.birth,image};
            let native=Self {own,peer,relationship,socket:socket_id};
            native.verify(socket,&data,relationship)?;Ok(HeldSameImagePeer {data,native})
        }
        pub(super) fn verify(&self,socket:&OwnedFd,expected:&UntrustedSameImagePeerData,
            relationship:SameImagePeerRelationship)->Result<(),SameImagePeerError> {
            if relationship!=self.relationship || socket_identity(socket)?!=self.socket {return Err(SameImagePeerError::Socket);}
            if self.own.birth!=expected.own_birth || self.peer.birth!=expected.peer_birth
                || self.own.metadata.dev()!=expected.image.device || self.own.metadata.ino()!=expected.image.inode
                || self.own.metadata.len()!=expected.image.length {return Err(SameImagePeerError::Stale);}
            match self.relationship {
                SameImagePeerRelationship::HeldChild if self.peer.birth.parent_pid!=self.own.birth.pid=>return Err(SameImagePeerError::Relationship),
                SameImagePeerRelationship::ImmediateParent if self.own.birth.parent_pid!=self.peer.birth.pid=>return Err(SameImagePeerError::Relationship),_=>{}
            }
            self.own.verify()?;self.peer.verify()
        }
    }
    // recvmsg is the only Linux receiving lane, including MSG_PEEK. Consume and
    // close every delivered rights descriptor before any refusal or EOF return.
    pub(super) fn receive(socket:&OwnedFd,bytes:&mut[u8],flags:i32,held:&HeldSameImagePeer)->io::Result<usize> {
        if bytes.is_empty() || bytes.len()>1024{return Err(bad());}
        let expected=held.peer_birth.pid;
        // Keep the same pidfd/proc/executable/socket objects across every
        // positive recvmsg fragment, including peeks. EOF itself carries DATA
        // absence only, so a dead peer cannot prevent consuming an actual EOF.
        let before=held.native.verify(socket,&held.data,held.native.relationship);
        // usize elements give the cmsghdr alignment CMSG_ALIGN assumes.
        let mut control=[0usize;128];
        let mut iov=libc::iovec {iov_base:bytes.as_mut_ptr().cast(),iov_len:bytes.len()};
        // SAFETY: msghdr is plain C data; zero is its empty value.
        let mut msg:libc::msghdr=unsafe {std::mem::zeroed()};msg.msg_iov=&mut iov;msg.msg_iovlen=1;
        msg.msg_control=control.as_mut_ptr().cast();msg.msg_controllen=std::mem::size_of_val(&control) as _;
        // SAFETY: iov and control point at live buffers of the stated lengths.
        let n=unsafe {libc::recvmsg(socket.as_raw_fd(),&mut msg,flags|libc::MSG_CMSG_CLOEXEC)};
        if n<0{return if before.is_err(){Err(bad())}else{Err(io::Error::last_os_error())};}
        let used=(msg.msg_controllen as usize).min(std::mem::size_of_val(&control));let raw=control.as_ptr().cast::<u8>();
        let header=std::mem::size_of::<libc::cmsghdr>();let alignment=std::mem::size_of::<usize>();
        let aligned=|v:usize|v.checked_add(alignment-1).map(|x|x&!(alignment-1));
        let data_offset=aligned(header).ok_or_else(bad)?;
        let mut offset=0usize;let mut credentials=None;let mut invalid=msg.msg_flags&(libc::MSG_CTRUNC|libc::MSG_TRUNC)!=0;
        // Every read below stays inside control[..used]: a header needs `header`
        // bytes left and its cmsg_len must fit in what remains.
        while used.saturating_sub(offset)>=header {
            // SAFETY: offset+header <= used <= size_of_val(&control).
            let c=unsafe {std::ptr::read_unaligned(raw.add(offset).cast::<libc::cmsghdr>())};
            let length=c.cmsg_len as usize;
            if length<data_offset || length>used-offset {invalid=true;break;}
            let payload=length-data_offset;let data=unsafe {raw.add(offset+data_offset)};
            if c.cmsg_level==libc::SOL_SOCKET && c.cmsg_type==libc::SCM_RIGHTS {
                invalid=true;
                for i in 0..payload/std::mem::size_of::<i32>() {
                    // SAFETY: (i+1)*4 <= payload; each entry is a descriptor this recvmsg installed.
                    let fd=unsafe {std::ptr::read_unaligned(data.add(i*std::mem::size_of::<i32>()).cast::<i32>())};
                    if fd>=0 {unsafe {libc::close(fd);}}
                }
            } else if c.cmsg_level==libc::SOL_SOCKET && c.cmsg_type==libc::SCM_CREDENTIALS
                && payload==std::mem::size_of::<libc::ucred>() {
                // SAFETY: payload holds exactly one ucred.
                let cred=unsafe {std::ptr::read_unaligned(data.cast::<libc::ucred>())};
                if credentials.replace((cred.pid,cred.uid,cred.gid)).is_some(){invalid=true;}
            } else {invalid=true;}
            let Some(step)=aligned(length) else {invalid=true;break;};
            offset+=step;
        }
        if invalid {return Err(bad());}
        if n==0 {return Ok(0);} // EOF carries no authority.
        // SAFETY: getuid/getgid cannot fail.
        let own=unsafe {(libc::getuid(),libc::getgid())};
        if before.is_err() || credentials!=Some((expected as i32,own.0,own.1)) {return Err(bad());}
        held.native.verify(socket,&held.data,held.native.relationship).map_err(|_|bad())?;
        Ok(n as usize)
    }
    #[test]
    fn linux_exited_or_reaped_peer_refuses_held_identity() {
        use std::process::{Command, Stdio};
        let mut child=Command::new("/usr/bin/sleep").arg("30").stdin(Stdio::null()).stdout(Stdio::null())
            .stderr(Stdio::null()).spawn().expect("fixed short-lived peer");
        let held=Process::capture(child.id());
        let live=held.as_ref().map(Process::verify);
        let _=child.kill();
        // Exited but not yet reaped: the same PID still names a zombie.
        let exited=held.as_ref().map(|process|{
            let mut p=libc::pollfd {fd:process.pidfd.as_raw_fd(),events:libc::POLLIN,revents:0};
            (unsafe {libc::poll(&mut p,1,10_000)},process.verify())
        });
        let status=child.wait();
        // Reaped: the PID may now be reused, but the held pidfd and /proc
        // directory never rebind to another process.
        let reaped=held.as_ref().map(Process::verify);
        assert!(status.is_ok(),"own Child consumed");
        assert_eq!(live,Ok(Ok(())),"LINUX_HELD_PROCESS_POSITIVE_ADMISSION_REQUIRED");
        assert_eq!(exited,Ok((1,Err(SameImagePeerError::Stale))),"pidfd reports the exit; zombie refused");
        assert_eq!(reaped,Ok(Err(SameImagePeerError::Stale)));
    }
}

#[cfg(target_os = "macos")]
mod same_image_peer_native {
    use super::{SameImageCodeDirectoryData, SameImageObserverControl, SameImagePeerError,
        SameImagePeerRelationship, SameImageProcessBirthData, UntrustedSameImagePeerData};
    use std::{ffi::c_void, mem::size_of, os::fd::{AsRawFd, OwnedFd}, ptr::{self, NonNull}};

    // Exact installed MacOSX26.5 SDK ABI. No local copies of callback tables or
    // retained framework objects; callbacks remain opaque native storage.
    type CfRef = *const c_void;
    type CfIndex = libc::c_long;
    type CfTypeId = libc::c_ulong;
    type OsStatus = i32;
    const NO_NETWORK_ACCESS: u32 = 1 << 29;
    const DYNAMIC_INFORMATION: u32 = 1 << 3;
    const NUMBER_SINT32: CfIndex = 3;
    const SIGNING_DICTIONARY_LIMIT: CfIndex = 128;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct AuditToken { words: [u32; 8] }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(value: CfRef);
        fn CFGetTypeID(value: CfRef) -> CfTypeId;
        fn CFDataGetTypeID() -> CfTypeId;
        fn CFNumberGetTypeID() -> CfTypeId;
        fn CFDictionaryGetTypeID() -> CfTypeId;
        fn CFErrorGetTypeID() -> CfTypeId;
        fn CFDataCreate(allocator: CfRef, bytes: *const u8, length: CfIndex) -> CfRef;
        fn CFDataGetLength(data: CfRef) -> CfIndex;
        fn CFDataGetBytePtr(data: CfRef) -> *const u8;
        fn CFNumberGetValue(number: CfRef, kind: CfIndex, value: *mut c_void) -> u8;
        fn CFDictionaryCreate(allocator: CfRef, keys: *const CfRef, values: *const CfRef,
            count: CfIndex, key_callbacks: *const c_void, value_callbacks: *const c_void) -> CfRef;
        fn CFDictionaryGetCount(dictionary: CfRef) -> CfIndex;
        fn CFDictionaryGetCountOfKey(dictionary: CfRef, key: CfRef) -> CfIndex;
        fn CFDictionaryGetValue(dictionary: CfRef, key: CfRef) -> CfRef;
        // Address-only references to SDK-defined callback structures.
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
    }

    #[link(name = "Security", kind = "framework")]
    extern "C" {
        fn SecCodeGetTypeID() -> CfTypeId;
        fn SecCodeCopySelf(flags: u32, code: *mut CfRef) -> OsStatus;
        fn SecCodeCopyGuestWithAttributes(host: CfRef, attributes: CfRef, flags: u32,
            code: *mut CfRef) -> OsStatus;
        fn SecCodeCheckValidityWithErrors(code: CfRef, flags: u32, requirement: CfRef,
            errors: *mut CfRef) -> OsStatus;
        fn SecCodeCopySigningInformation(code: CfRef, flags: u32,
            information: *mut CfRef) -> OsStatus;
        static kSecGuestAttributeAudit: CfRef;
        static kSecCodeInfoUnique: CfRef;
        static kSecCodeInfoDigestAlgorithm: CfRef;
    }

    // The pinned working native C probe uses this same installed SDK routine.
    // The token representation is never interpreted by indexing its words.
    #[link(name = "bsm")]
    extern "C" {
        fn audit_token_to_pid(token: AuditToken) -> libc::pid_t;
    }

    // libc already owns the installed proc_bsdinfo/proc_pidinfo declarations.
    #[link(name = "proc")]
    extern "C" {}

    struct CfOwned(NonNull<c_void>);
    impl CfOwned {
        // Wrap even a non-null error output before checking status so all paths
        // release it. Borrowed dictionary members never enter this owner.
        unsafe fn returned(raw: CfRef, status: OsStatus, expected_type: CfTypeId)
            -> Result<Self, SameImagePeerError> {
            let owned = NonNull::new(raw.cast_mut()).map(Self);
            if status != 0 { return Err(SameImagePeerError::Security); }
            let owned = owned.ok_or(SameImagePeerError::CoreFoundation)?;
            if CFGetTypeID(owned.raw()) != expected_type {
                return Err(SameImagePeerError::CoreFoundation);
            }
            Ok(owned)
        }
        fn raw(&self) -> CfRef { self.0.as_ptr().cast_const() }
    }
    impl Drop for CfOwned {
        fn drop(&mut self) {
            // One owner, one release; borrowed members live under their parent.
            unsafe { CFRelease(self.raw()); }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct SocketPeerData { pid: libc::pid_t, audit: AuditToken }

    fn socket_peer(socket: &OwnedFd) -> Result<SocketPeerData, SameImagePeerError> {
        let mut peer = SocketPeerData { pid: 0, audit: AuditToken { words: [0; 8] } };
        let mut pid_length = size_of::<libc::pid_t>() as libc::socklen_t;
        let mut token_length = size_of::<AuditToken>() as libc::socklen_t;
        // Each call writes into a bounded, live stack object. Neither caller PID
        // nor any message is passed to the kernel as the peer identity.
        unsafe {
            if libc::getsockopt(socket.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID,
                ptr::addr_of_mut!(peer.pid).cast(), &mut pid_length) != 0
                || pid_length as usize != size_of::<libc::pid_t>() {
                return Err(SameImagePeerError::Socket);
            }
            if libc::getsockopt(socket.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERTOKEN,
                ptr::addr_of_mut!(peer.audit).cast(), &mut token_length) != 0
                || token_length as usize != size_of::<AuditToken>()
                || peer.pid <= 1 || audit_token_to_pid(peer.audit) != peer.pid {
                return Err(SameImagePeerError::Socket);
            }
        }
        Ok(peer)
    }

    fn process_birth(pid: libc::pid_t) -> Result<SameImageProcessBirthData, SameImagePeerError> {
        if pid <= 1 { return Err(SameImagePeerError::InvalidSelection); }
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let length = size_of::<libc::proc_bsdinfo>();
        let result = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0,
            ptr::addr_of_mut!(info).cast(), length as libc::c_int) };
        if result != length as libc::c_int || info.pbi_pid != pid as u32
            || info.pbi_ppid <= 1 || info.pbi_start_tvsec == 0
            || info.pbi_start_tvusec >= 1_000_000 {
            return Err(SameImagePeerError::Process);
        }
        // No process name, path, arguments, environment or other fields escape.
        Ok(SameImageProcessBirthData { pid: info.pbi_pid, parent_pid: info.pbi_ppid,
            seconds: info.pbi_start_tvsec, microseconds: info.pbi_start_tvusec })
    }

    fn relationship_matches(own: &SameImageProcessBirthData,
        peer: &SameImageProcessBirthData, relationship: SameImagePeerRelationship)
        -> Result<(), SameImagePeerError> {
        let immediate_parent = unsafe { libc::getppid() };
        if immediate_parent <= 1 || own.parent_pid != immediate_parent as u32 {
            return Err(SameImagePeerError::Relationship);
        }
        let matches = match relationship {
            SameImagePeerRelationship::HeldChild => peer.parent_pid == own.pid,
            SameImagePeerRelationship::ImmediateParent => own.parent_pid == peer.pid,
        };
        if !matches { return Err(SameImagePeerError::Relationship); }
        Ok(())
    }

    unsafe fn self_code() -> Result<CfOwned, SameImagePeerError> {
        let mut raw = ptr::null();
        let status = SecCodeCopySelf(0, &mut raw);
        CfOwned::returned(raw, status, SecCodeGetTypeID())
    }

    unsafe fn peer_code(peer: &SocketPeerData) -> Result<CfOwned, SameImagePeerError> {
        let token = CfOwned::returned(CFDataCreate(ptr::null(),
            ptr::addr_of!(peer.audit).cast(), size_of::<AuditToken>() as CfIndex),
            0, CFDataGetTypeID())?;
        if CFDataGetLength(token.raw()) != size_of::<AuditToken>() as CfIndex
            || kSecGuestAttributeAudit.is_null() {
            return Err(SameImagePeerError::CoreFoundation);
        }
        let keys = [kSecGuestAttributeAudit];
        let values = [token.raw()];
        let attributes = CfOwned::returned(CFDictionaryCreate(ptr::null(), keys.as_ptr(),
            values.as_ptr(), 1, ptr::addr_of!(kCFTypeDictionaryKeyCallBacks),
            ptr::addr_of!(kCFTypeDictionaryValueCallBacks)), 0, CFDictionaryGetTypeID())?;
        if CFDictionaryGetCount(attributes.raw()) != 1
            || CFDictionaryGetCountOfKey(attributes.raw(), keys[0]) != 1 {
            return Err(SameImagePeerError::CoreFoundation);
        }
        let mut raw = ptr::null();
        let status = SecCodeCopyGuestWithAttributes(ptr::null(), attributes.raw(), 0, &mut raw);
        CfOwned::returned(raw, status, SecCodeGetTypeID())
    }

    unsafe fn validity(code: &CfOwned, control: SameImageObserverControl)
        -> Result<(), SameImagePeerError> {
        let mut errors = ptr::null();
        let status = SecCodeCheckValidityWithErrors(code.raw(), NO_NETWORK_ACCESS,
            ptr::null(), &mut errors);
        let had_error_object = !errors.is_null();
        if had_error_object {
            let _error = CfOwned::returned(errors, 0, CFErrorGetTypeID())?;
        }
        if status != 0 || had_error_object { return Err(SameImagePeerError::Security); }
        // Causal qualification control only: the real API returned success above.
        // A setup/compiler/unsupported failure never reaches this branch.
        #[cfg(test)]
        let force_self_validity_error_after_api = matches!(control,
            SameImageObserverControl::FailSelfValidityAfterApi);
        #[cfg(test)]
        if force_self_validity_error_after_api {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "FP005_SAME_IMAGE_SELF_VALIDITY_API_SUCCESS_BEFORE_FAULT");
            return Err(SameImagePeerError::Security);
        }
        #[cfg(not(test))]
        let _ = control;
        Ok(())
    }

    unsafe fn code_directory(code: &CfOwned)
        -> Result<SameImageCodeDirectoryData, SameImagePeerError> {
        let mut raw = ptr::null();
        let status = SecCodeCopySigningInformation(code.raw(), DYNAMIC_INFORMATION, &mut raw);
        let information = CfOwned::returned(raw, status, CFDictionaryGetTypeID())?;
        let count = CFDictionaryGetCount(information.raw());
        if !(2..=SIGNING_DICTIONARY_LIMIT).contains(&count)
            || kSecCodeInfoUnique.is_null() || kSecCodeInfoDigestAlgorithm.is_null()
            || CFDictionaryGetCountOfKey(information.raw(), kSecCodeInfoUnique) != 1
            || CFDictionaryGetCountOfKey(information.raw(), kSecCodeInfoDigestAlgorithm) != 1 {
            return Err(SameImagePeerError::CoreFoundation);
        }
        let unique = CFDictionaryGetValue(information.raw(), kSecCodeInfoUnique);
        let algorithm = CFDictionaryGetValue(information.raw(), kSecCodeInfoDigestAlgorithm);
        if unique.is_null() || algorithm.is_null()
            || CFGetTypeID(unique) != CFDataGetTypeID()
            || CFGetTypeID(algorithm) != CFNumberGetTypeID() {
            return Err(SameImagePeerError::CoreFoundation);
        }
        let length = CFDataGetLength(unique);
        let mut digest_algorithm: i32 = 0;
        if !(1..=64).contains(&length)
            || CFNumberGetValue(algorithm, NUMBER_SINT32,
                ptr::addr_of_mut!(digest_algorithm).cast()) == 0
            || !(1..=255).contains(&digest_algorithm) {
            return Err(SameImagePeerError::Identity);
        }
        let bytes = CFDataGetBytePtr(unique);
        if bytes.is_null() { return Err(SameImagePeerError::CoreFoundation); }
        let mut identity = SameImageCodeDirectoryData { bytes: [0; 64],
            length: length as u8, algorithm: digest_algorithm as u8 };
        // The immutable dictionary and borrowed data outlive this bounded copy.
        ptr::copy_nonoverlapping(bytes, identity.bytes.as_mut_ptr(), length as usize);
        Ok(identity)
    }

    // DATA transfer only: fresh socket/birth checks; never returns a code or lease proof.
    pub(super) fn requalify_transport(socket:&OwnedFd,expected:&UntrustedSameImagePeerData,
        relationship:SameImagePeerRelationship)->Result<(),SameImagePeerError> {
        let own_pid=unsafe {libc::getpid()};
        let selected=libc::pid_t::try_from(expected.peer_birth.pid).map_err(|_|SameImagePeerError::InvalidSelection)?;
        if own_pid<=1 || selected<=1 || selected==own_pid {return Err(SameImagePeerError::InvalidSelection);}
        let flags=unsafe {libc::fcntl(socket.as_raw_fd(),libc::F_GETFD)};
        if flags<0 || flags & libc::FD_CLOEXEC==0 {return Err(SameImagePeerError::Socket);}
        let own=process_birth(own_pid)?;let peer=socket_peer(socket)?;
        if peer.pid!=selected {return Err(SameImagePeerError::Socket);}
        let birth=process_birth(peer.pid)?;relationship_matches(&own,&birth,relationship)?;
        if own!=expected.own_birth || birth!=expected.peer_birth {return Err(SameImagePeerError::Stale);}
        let after=socket_peer(socket)?;
        if after!=peer || process_birth(own_pid)?!=own || process_birth(peer.pid)?!=birth {
            return Err(SameImagePeerError::Stale);
        }Ok(())
    }

    pub(super) fn observe(socket: &OwnedFd, expected_peer: u32,
        relationship: SameImagePeerRelationship, control: SameImageObserverControl)
        -> Result<UntrustedSameImagePeerData, SameImagePeerError> {
        let own_pid = unsafe { libc::getpid() };
        let selected_pid = libc::pid_t::try_from(expected_peer)
            .map_err(|_| SameImagePeerError::InvalidSelection)?;
        if own_pid <= 1 || selected_pid <= 1 || selected_pid == own_pid {
            return Err(SameImagePeerError::InvalidSelection);
        }
        // Own the descriptor in the caller; close-on-exec prevents onward leaks.
        // This cannot prove the socket's constructor or turn input into authority.
        let flags = unsafe { libc::fcntl(socket.as_raw_fd(), libc::F_GETFD) };
        if flags < 0 || unsafe { libc::fcntl(socket.as_raw_fd(), libc::F_SETFD,
            flags | libc::FD_CLOEXEC) } != 0 {
            return Err(SameImagePeerError::Socket);
        }
        let restored_flags = unsafe { libc::fcntl(socket.as_raw_fd(), libc::F_GETFD) };
        if restored_flags < 0 || restored_flags & libc::FD_CLOEXEC == 0 {
            return Err(SameImagePeerError::Socket);
        }
        let own_before = process_birth(own_pid)?;
        let peer_before = socket_peer(socket)?;
        if peer_before.pid != selected_pid { return Err(SameImagePeerError::Socket); }
        let peer_before_birth = process_birth(peer_before.pid)?;
        relationship_matches(&own_before, &peer_before_birth, relationship)?;
        let identity = unsafe {
            let own_code = self_code()?;
            let guest_code = peer_code(&peer_before)?;
            validity(&own_code, control)?;
            validity(&guest_code, SameImageObserverControl::Observe)?;
            let own_identity = code_directory(&own_code)?;
            let peer_identity = code_directory(&guest_code)?;
            if own_identity != peer_identity { return Err(SameImagePeerError::Identity); }
            validity(&own_code, SameImageObserverControl::Observe)?;
            validity(&guest_code, SameImageObserverControl::Observe)?;
            own_identity
        };
        let peer_after = socket_peer(socket)?;
        if peer_after != peer_before { return Err(SameImagePeerError::Stale); }
        let own_after = process_birth(own_pid)?;
        let peer_after_birth = process_birth(peer_after.pid)?;
        relationship_matches(&own_after, &peer_after_birth, relationship)?;
        if own_before != own_after || peer_before_birth != peer_after_birth {
            return Err(SameImagePeerError::Stale);
        }
        Ok(UntrustedSameImagePeerData { own_birth: own_after,
            peer_birth: peer_after_birth, code_directory: identity })
    }
}
// END FP005 SAME IMAGE PEER OBSERVER DATA.

// BEGIN FP005 SAME IMAGE QUALIFICATION FIXTURE.
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod same_image_peer_qualification_controls {
    use super::*;
    use crate::local_run::{execute_same_image_qualification, SameImageQualificationDeadline};
    use std::{io::{self, Write}, os::{fd::{AsRawFd, FromRawFd, OwnedFd}, unix::process::CommandExt},
        process::Command};

    const CHILD_ID: &str = "local_rehearsal::same_image_peer_qualification_controls::actual_same_image_child_role";
    #[cfg(target_os="linux")]
    const RIGHTS_CHILD_ID:&str="local_rehearsal::same_image_peer_qualification_controls::actual_same_image_rights_child_role";
    const READY: u8 = 0x51;
    const RELEASE: u8 = 0x52;
    #[derive(Clone, Copy)]
    enum Case { Positive, CallbackError, CallbackPanic,
        // The fault control injects a macOS Security API refusal only.
        #[cfg_attr(not(target_os="macos"),allow(dead_code))] SelfValidityFault,
        #[cfg(target_os="linux")] LinuxBirth, #[cfg(target_os="linux")] LinuxAncillary }
    fn refused() -> io::Error { io::Error::from(io::ErrorKind::InvalidData) }
    #[cfg(target_os="macos")] fn socket_credential_option()->i32 {libc::SO_NOSIGPIPE}
    #[cfg(target_os="linux")] fn socket_credential_option()->i32 {libc::SO_PASSCRED}
    #[cfg(target_os="macos")] fn send_flags()->i32 {0}
    #[cfg(target_os="linux")] fn send_flags()->i32 {libc::MSG_NOSIGNAL}
    pub(super) fn configure_socket(fd: &OwnedFd) -> io::Result<()> {
        let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFD) };
        if flags < 0 || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD,
            flags | libc::FD_CLOEXEC) } != 0 { return Err(io::Error::last_os_error()); }
        let open_flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
        if open_flags < 0 || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL,
            open_flags | libc::O_NONBLOCK) } != 0 { return Err(io::Error::last_os_error()); }
        let enabled: libc::c_int = 1;
        if unsafe { libc::setsockopt(fd.as_raw_fd(), libc::SOL_SOCKET, socket_credential_option(),
            std::ptr::addr_of!(enabled).cast(), std::mem::size_of_val(&enabled) as libc::socklen_t) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    pub(super) fn fresh_pair() -> io::Result<(OwnedFd, OwnedFd)> {
        let mut descriptors = [-1; 2];
        if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, descriptors.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let parent = unsafe { OwnedFd::from_raw_fd(descriptors[0]) };
        let child = unsafe { OwnedFd::from_raw_fd(descriptors[1]) };
        // Root's native wrapper must keep standard descriptors open. Refuse
        // diagnostic FD collisions instead of adopting stdin/stdout/stderr.
        if parent.as_raw_fd() < 3 || child.as_raw_fd() < 3 { return Err(refused()); }
        configure_socket(&parent)?; configure_socket(&child)?;
        Ok((parent, child))
    }
    fn byte_io(fd: &OwnedFd, value: u8, send: bool,
        deadline: &SameImageQualificationDeadline,peer:Option<&HeldSameImagePeer>) -> io::Result<()> {
        loop {
            deadline.check()?;
            let event = if send { libc::POLLOUT } else { libc::POLLIN };
            let mut polling = libc::pollfd { fd: fd.as_raw_fd(), events: event, revents: 0 };
            let count = unsafe { libc::poll(&mut polling, 1, deadline.poll_timeout()?) };
            if count < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted { continue; }
                return Err(error);
            }
            if count == 0 { continue; }
            if polling.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
                || polling.revents & event == 0 { return Err(refused()); }
            let mut received: u8 = 0;
            // SO_NOSIGPIPE was set on both owned sockets; one nonblocking byte only.
            let size = if send {
                unsafe { libc::send(fd.as_raw_fd(), std::ptr::addr_of!(value).cast(), 1, send_flags()) }
            } else {
                #[cfg(target_os="linux")] {
                    match same_image_peer_linux::receive(fd,std::slice::from_mut(&mut received),0,peer.ok_or_else(refused)?) {
                        Ok(n)=>isize::try_from(n).map_err(|_|refused())?,
                        Err(e) if matches!(e.kind(),io::ErrorKind::Interrupted|io::ErrorKind::WouldBlock)=>continue,
                        Err(e)=>return Err(e),
                    }
                }
                #[cfg(target_os="macos")] {let _=peer;unsafe {libc::recv(fd.as_raw_fd(),std::ptr::addr_of_mut!(received).cast(),1,0)}}
            };
            if size < 0 {
                let error = io::Error::last_os_error();
                if matches!(error.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock) { continue; }
                return Err(error);
            }
            deadline.check()?;
            if size != 1 || (!send && received != value) { return Err(refused()); }
            return Ok(());
        }
    }
    fn child_data_line(data:&UntrustedSameImagePeerData,reverse:bool)->String {
        let (own,peer)=if reverse {(data.peer_birth,data.own_birth)}else{(data.own_birth,data.peer_birth)};
        #[cfg(target_os="macos")] {
            let identity=&data.code_directory;
            format!("FP005_SAME_IMAGE_CHILD_DATA pid={} parent={} birth_s={} birth_us={} peer_pid={} peer_parent={} peer_birth_s={} peer_birth_us={} length={} algorithm={}",
                own.pid,own.parent_pid,own.seconds,own.microseconds,peer.pid,peer.parent_pid,peer.seconds,peer.microseconds,identity.length,identity.algorithm)
        }
        #[cfg(target_os="linux")] {
            format!("FP005_SAME_IMAGE_CHILD_DATA platform=linux pid={} parent={} start_ticks={} boot={} peer_pid={} peer_parent={} peer_start_ticks={} peer_boot={} executable_sha256={}",
                own.pid,own.parent_pid,own.linux.start_ticks,own.linux.boot.iter().map(|b|format!("{b:02x}")).collect::<String>(),
                peer.pid,peer.parent_pid,peer.linux.start_ticks,peer.linux.boot.iter().map(|b|format!("{b:02x}")).collect::<String>(),crate::replay::hex_digest(data.image.sha256))
        }
    }
    fn run_case(case: Case) {
        let deadline = SameImageQualificationDeadline::start();
        let (parent, child) = fresh_pair().expect("actual newly owned anonymous socketpair");
        let parent_fd = parent.as_raw_fd(); let child_fd = child.as_raw_fd();
        let mut root_created = None; // output address, never a supplied cleanup path
        let mut command = Command::new(std::env::current_exe().expect("same immutable libtest selection before allocation"));
        let child_id=CHILD_ID;
        #[cfg(target_os="linux")]
        let child_id=if matches!(case,Case::LinuxAncillary){RIGHTS_CHILD_ID}else{child_id};
        command.args(["--ignored", "--exact", child_id, "--nocapture", "--test-threads=1"]);
        // Only async-signal-safe syscalls and captured integers run between fork/exec.
        // The retained Child/wait/output manager remains ClosedCommandOwner.
        unsafe { command.pre_exec(move || {
            if libc::close(parent_fd) != 0 { return Err(io::Error::last_os_error()); }
            if child_fd != 3 && libc::dup2(child_fd, 3) != 3 { return Err(io::Error::last_os_error()); }
            let flags = libc::fcntl(3, libc::F_GETFD);
            if flags < 0 || libc::fcntl(3, libc::F_SETFD, flags & !libc::FD_CLOEXEC) != 0 {
                return Err(io::Error::last_os_error());
            }
            if child_fd != 3 && libc::close(child_fd) != 0 { return Err(io::Error::last_os_error()); }
            Ok(())
        }); }
        // Before the Child exists, THIS process writes one byte through the
        // Child's endpoint: the kernel stamps it with our own SCM_CREDENTIALS,
        // so it is queued ahead of the Child's READY and must be refused.
        #[cfg(target_os="linux")]
        if matches!(case,Case::LinuxBirth) {
            assert_eq!(unsafe {libc::send(child.as_raw_fd(),[0x7e_u8].as_ptr().cast(),1,send_flags())},1,
                "fixed foreign-credential byte");
        }
        let mut child_end = Some(child);
        let mut observation = None;
        let mut admission_error = None;
        #[cfg_attr(not(target_os="macos"),allow(unused_mut))]
        let mut fault: Option<Result<UntrustedSameImagePeerData, SameImagePeerError>> = None;
        let mut held_pid = None;
        let mut callback = |pid: u32| -> io::Result<()> {
            held_pid = Some(pid);
            drop(child_end.take()); // successful spawn already retained its actual Child
            let _ = writeln!(io::stderr(), "FP005_SAME_IMAGE_HELD_CHILD PID={pid}");
            #[cfg(target_os="linux")]
            let mut data=match observe_same_image_peer_data(&parent,pid,SameImagePeerRelationship::HeldChild) {
                Ok(data)=>data,Err(error)=>{admission_error=Some(error);return Err(refused());}
            };
            #[cfg(target_os="linux")]
            let wait_readable=||->io::Result<()> {loop {deadline.check()?;
                let mut polling=libc::pollfd {fd:parent.as_raw_fd(),events:libc::POLLIN,revents:0};
                if unsafe{libc::poll(&mut polling,1,20)}>0 {return Ok(());}}};
            #[cfg(target_os="linux")]
            if matches!(case,Case::LinuxBirth) {
                wait_readable()?;
                let mut foreign=[0];
                for flags in [libc::MSG_PEEK,0] {
                    let refusal=same_image_peer_linux::receive(&parent,&mut foreign,flags,&data)
                        .expect_err("held Child PID cannot accept a byte stamped with another sender's credentials");
                    assert_eq!(refusal.kind(),io::ErrorKind::InvalidData);
                }
                wait_readable()?;
                let mut ready=[0];
                assert_eq!(same_image_peer_linux::receive(&parent,&mut ready,libc::MSG_PEEK,&data)?,1);
                let saved=data.data.peer_birth;data.data.peer_birth.linux.start_ticks^=1;
                assert!(same_image_peer_linux::receive(&parent,&mut ready,libc::MSG_PEEK,&data).is_err(),
                    "same PID cannot authorize a fragment with a changed retained birth");
                data.data.peer_birth=saved;
                assert_eq!(same_image_peer_linux::receive(&parent,&mut ready,libc::MSG_PEEK,&data)?,1);
            }
            #[cfg(target_os="linux")]
            if matches!(case,Case::LinuxAncillary) {
                // Count only descriptors of the Child's named probe file, so
                // concurrent tests opening other files cannot mask a leak.
                assert_eq!(rights_probe_count(),0,"no probe descriptor before the Child sends any");
                let control=probe_memfd();
                assert_eq!(rights_probe_count(),1,"census sees a held probe descriptor");
                drop(control);
                assert_eq!(rights_probe_count(),0);
                let refused_kind=|flags:i32,marker:&mut [u8;1]|same_image_peer_linux::receive(&parent,marker,flags,&data)
                    .expect_err("rights DATA never passes").kind();
                let mut marker=[0];
                // One complete SCM_RIGHTS message (no truncation), then 253
                // rights that exceed the fixed control buffer (MSG_CTRUNC).
                // Every PEEK imports a fresh descriptor set.
                for (message,peeks) in [("single",1),("truncated",3)] {
                    wait_readable()?;
                    for _ in 0..peeks {
                        assert_eq!(refused_kind(libc::MSG_PEEK,&mut marker),io::ErrorKind::InvalidData);
                        assert_eq!(rights_probe_count(),0,"{message} peek must close every delivered rights descriptor");
                    }
                    assert_eq!(refused_kind(0,&mut marker),io::ErrorKind::InvalidData);
                    assert_eq!(rights_probe_count(),0,"{message} consuming refusal must close all imported descriptors");
                }
            } else {byte_io(&parent,READY,false,&deadline,Some(&data))?;}
            #[cfg(target_os="macos")]
            byte_io(&parent,READY,false,&deadline,None)?;
            deadline.check()?;
            #[cfg(target_os="macos")]
            let data=match observe_same_image_peer_data(&parent,pid,SameImagePeerRelationship::HeldChild) {
                Ok(data)=>data,Err(error)=>{admission_error=Some(error);return Err(refused());}
            };
            deadline.check()?;
            assert_eq!(data.peer_birth.pid, pid);
            assert_eq!(data.peer_birth.parent_pid, std::process::id());
            #[cfg(target_os="linux")]
            if matches!(case,Case::LinuxBirth) {
                data.requalify(&parent,&data.data,SameImagePeerRelationship::HeldChild).expect("same held native owner positive");
                let mut stale=data.data.clone();stale.peer_birth.linux.start_ticks^=1;
                assert_eq!(data.requalify(&parent,&stale,SameImagePeerRelationship::HeldChild),Err(SameImagePeerError::Stale));
                data.requalify(&parent,&data.data,SameImagePeerRelationship::HeldChild).expect("unchanged live identity remains valid");
            }
            observation = Some(data);
            #[cfg(target_os="macos")]
            if matches!(case, Case::SelfValidityFault) {
                let result = same_image_peer_native::observe(&parent, pid, SameImagePeerRelationship::HeldChild,
                    SameImageObserverControl::FailSelfValidityAfterApi);
                deadline.check()?;
                fault = Some(result);
            }
            byte_io(&parent, RELEASE, true, &deadline,observation.as_ref())?;
            match case {
                Case::CallbackError => Err(io::Error::new(io::ErrorKind::Other, "FP005_CALLBACK_ERROR_CONTROL")),
                Case::CallbackPanic => panic!("FP005_CALLBACK_PANIC_CONTROL"),
                _ => Ok(()),
            }
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
            execute_same_image_qualification(&mut command, &deadline, &mut root_created, &mut callback)));
        drop(callback); drop(child_end); drop(parent);
        assert_eq!(unsafe { libc::fcntl(parent_fd, libc::F_GETFD) }, -1,
            "actual owned parent endpoint must be closed after consuming callback route");
        assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::EBADF));
        let root = root_created.expect("actual fresh qualification root address");
        assert!(!root.exists(), "same consuming owner must close output/root after every callback route");
        let pid = held_pid.expect("actual retained Child selection must have reached callback");
        #[cfg(target_os="linux")]
        if matches!(case,Case::LinuxBirth|Case::LinuxAncillary) {
            assert_eq!(admission_error,None,"LINUX_SAME_IMAGE_POSITIVE_ADMISSION_REQUIRED");
        }
        match case {
            #[cfg(target_os="linux")]
            Case::LinuxAncillary=>{
                let output=result.expect("no panic").expect("same-image rights child consumed");
                assert!(output.status.success() && output.stdout.len()<=4096 && output.stderr.is_empty());
            }
            #[cfg(target_os="linux")]
            Case::LinuxBirth=>{
                let output=result.expect("no panic").expect("actual positive child");assert!(output.status.success());
                assert!(output.stdout.len()<=4096 && output.stderr.is_empty());
                let expected=child_data_line(&observation.as_ref().expect("same physical observation").data,true);
                let text=std::str::from_utf8(&output.stdout).expect("bounded child DATA");
                assert_eq!(text.lines().filter(|line|line.starts_with("FP005_SAME_IMAGE_CHILD_DATA ")).collect::<Vec<_>>(),vec![expected.as_str()]);
            }
            Case::CallbackError => {
                let error = result.expect("error control must not panic").expect_err("callback error must propagate");
                assert_eq!(error.kind(), io::ErrorKind::Other);
                assert_eq!(error.to_string(), "FP005_CALLBACK_ERROR_CONTROL");
            }
            Case::CallbackPanic => {
                let payload = result.expect_err("original callback panic must resume after closure");
                assert_eq!(payload.downcast_ref::<&str>().copied(), Some("FP005_CALLBACK_PANIC_CONTROL"));
            }
            Case::Positive | Case::SelfValidityFault => {
                let output = result.expect("qualification must not panic").expect("closed qualification command");
                assert!(output.status.success(), "child API/relationship/byte protocol must actually pass");
                assert!(output.stdout.len() <= 4096 && output.stderr.is_empty());
                let text = std::str::from_utf8(&output.stdout).expect("bounded public child DATA");
                let data = observation.as_ref().expect("real baseline observer success");
                let expected = child_data_line(data,true);
                assert_eq!(text.lines().filter(|line| line.starts_with("FP005_SAME_IMAGE_CHILD_DATA ")).collect::<Vec<_>>(), vec![expected.as_str()]);
                if matches!(case, Case::SelfValidityFault) {
                    assert_eq!(fault, Some(Err(SameImagePeerError::Security)), "actual API-success marker must also be required by Root log parser");
                }
            }
        }
        let label = match case { #[cfg(target_os="linux")] Case::LinuxAncillary=>"linux_ancillary", #[cfg(target_os="linux")] Case::LinuxBirth=>"linux_birth", Case::Positive => "positive", Case::CallbackError => "callback_error",
            Case::CallbackPanic => "callback_panic", Case::SelfValidityFault => "api_present_fault" };
        let _ = writeln!(io::stderr(), "FP005_SAME_IMAGE_CASE_CLOSED CASE={label} PID={pid} ROOT_ABSENT=true SOCKETS_CLOSED=true");
    }
    #[cfg(target_os="linux")]
    #[test]
    fn linux_same_image_pid_reuse_refuses() {run_case(Case::LinuxBirth);}
    #[cfg(target_os="linux")]
    #[test]
    fn linux_ancillary_rights_and_truncated_peeks_refuse_without_fd_leaks() {run_case(Case::LinuxAncillary);}
    #[cfg(target_os="linux")]
    #[test]
    #[ignore="fixed private same-image ancillary child; existing consuming qualification owner only"]
    fn actual_same_image_rights_child_role() {
        let deadline=SameImageQualificationDeadline::start();
        let socket=unsafe {OwnedFd::from_raw_fd(3)};configure_socket(&socket).unwrap();
        let parent=unsafe {libc::getppid()};assert!(parent>1);
        let peer=observe_same_image_peer_data(&socket,parent as u32,SameImagePeerRelationship::ImmediateParent).unwrap();
        let probe=probe_memfd();
        send_rights(&socket,probe.as_raw_fd(),1,&deadline);
        send_rights(&socket,probe.as_raw_fd(),253,&deadline);
        byte_io(&socket,RELEASE,false,&deadline,Some(&peer)).expect("parent completed refusal and FD cleanup");
    }
    #[cfg(target_os="linux")]
    const RIGHTS_PROBE:&std::ffi::CStr=c"fp058-scm-rights-probe";
    #[cfg(target_os="linux")]
    fn probe_memfd()->OwnedFd {
        // SAFETY: NUL-terminated name; a returned descriptor is new and owned here.
        let fd=unsafe {libc::memfd_create(RIGHTS_PROBE.as_ptr(),libc::MFD_CLOEXEC)};
        assert!(fd>=0,"fixed rights probe file");unsafe {OwnedFd::from_raw_fd(fd)}
    }
    // Own descriptors naming the probe; entries closed while listing are skipped.
    #[cfg(target_os="linux")]
    fn rights_probe_count()->usize {
        let name=format!("/memfd:{}",RIGHTS_PROBE.to_str().unwrap());
        std::fs::read_dir("/proc/self/fd").expect("own finite FD metadata").filter_map(Result::ok)
            .filter_map(|entry|std::fs::read_link(entry.path()).ok())
            .filter(|target|target.to_str().is_some_and(|target|target==name || target.starts_with(&format!("{name} "))))
            .count()
    }
    // One READY byte carrying `count` copies of `fd` as SCM_RIGHTS.
    #[cfg(target_os="linux")]
    fn send_rights(socket:&OwnedFd,fd:i32,count:usize,deadline:&SameImageQualificationDeadline) {
        let mut control=[0usize;130];let mut byte=READY;
        let payload=u32::try_from(count*std::mem::size_of::<i32>()).unwrap();
        let mut iov=libc::iovec {iov_base:std::ptr::addr_of_mut!(byte).cast(),iov_len:1};
        let mut message:libc::msghdr=unsafe {std::mem::zeroed()};message.msg_iov=&mut iov;message.msg_iovlen=1;
        message.msg_control=control.as_mut_ptr().cast();
        message.msg_controllen=unsafe {libc::CMSG_SPACE(payload)} as _;
        assert!(message.msg_controllen as usize<=std::mem::size_of_val(&control));
        // SAFETY: the header and its `count` descriptors lie inside `control` (asserted above).
        unsafe {
            let header=libc::CMSG_FIRSTHDR(&message);assert!(!header.is_null());
            (*header).cmsg_level=libc::SOL_SOCKET;(*header).cmsg_type=libc::SCM_RIGHTS;
            (*header).cmsg_len=libc::CMSG_LEN(payload) as _;
            let data=libc::CMSG_DATA(header).cast::<i32>();
            for i in 0..count {std::ptr::write_unaligned(data.add(i),fd);}
        }
        loop {deadline.check().unwrap();
            let n=unsafe {libc::sendmsg(socket.as_raw_fd(),&message,libc::MSG_NOSIGNAL)};
            if n==1 {return;}
            assert!(n<0 && matches!(io::Error::last_os_error().kind(),io::ErrorKind::Interrupted|io::ErrorKind::WouldBlock));
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    #[ignore = "actual same-artifact process/kernel/API qualification; Root explicit envelope only"]
    fn actual_same_image_root_child_observation() {
        run_case(Case::Positive);
        run_case(Case::CallbackError);
        run_case(Case::CallbackPanic);
    }
    #[cfg(target_os="macos")]
    #[test]
    #[ignore = "actual API success then cfg(test) causal refusal; Root must require exact marker"]
    fn actual_same_image_self_validity_fault_refuses_after_api() { run_case(Case::SelfValidityFault); }
    #[test]
    #[ignore = "fixed owned child dispatch only; standalone fd/socket absence must refuse"]
    fn actual_same_image_child_role() {
        let deadline = SameImageQualificationDeadline::start();
        let mut kind: libc::c_int = 0;
        let mut length = std::mem::size_of_val(&kind) as libc::socklen_t;
        assert_eq!(unsafe { libc::getsockopt(3, libc::SOL_SOCKET, libc::SO_TYPE,
            std::ptr::addr_of_mut!(kind).cast(), &mut length) }, 0, "standalone child entry has no selected socket");
        assert_eq!(length as usize, std::mem::size_of_val(&kind));
        assert_eq!(kind, libc::SOCK_STREAM);
        let socket = unsafe { OwnedFd::from_raw_fd(3) }; // diagnostic DATA only
        configure_socket(&socket).expect("onward CLOEXEC and bounded socket I/O");
        let parent = unsafe { libc::getppid() };
        assert!(parent > 1);
        #[cfg(target_os="linux")]
        let data=observe_same_image_peer_data(&socket,parent as u32,SameImagePeerRelationship::ImmediateParent)
            .expect("held immediate parent before credentialled release");
        byte_io(&socket,READY,true,&deadline,None).expect("fixed ready byte");
        deadline.check().unwrap();
        #[cfg(target_os="linux")]
        byte_io(&socket,RELEASE,false,&deadline,Some(&data)).expect("fixed Linux release");
        #[cfg(target_os="macos")]
        let data=observe_same_image_peer_data(&socket,parent as u32,SameImagePeerRelationship::ImmediateParent)
            .expect("actual immediate parent/kernel same-image DATA");
        deadline.check().unwrap();
        assert_eq!(data.own_birth.parent_pid, parent as u32);
        assert_eq!(data.peer_birth.pid, parent as u32);
        let line = child_data_line(&data,false);
        assert!(line.len() < 512);
        writeln!(io::stdout(), "\n{line}").expect("bounded public child DATA output");
        #[cfg(target_os="macos")]
        byte_io(&socket, RELEASE, false, &deadline,Some(&data)).expect("fixed release byte");
        drop(socket);
        assert_eq!(unsafe { libc::fcntl(3, libc::F_GETFD) }, -1);
        assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::EBADF));
    }
}
// END FP005 SAME IMAGE QUALIFICATION FIXTURE.

#[cfg(test)]
mod retained_main_leaf_diagnostic_controls {
    use super::*;

    #[test]
    fn main_io_diagnostic_redacts_nested_private_error_body() {
        let error=std::io::Error::new(std::io::ErrorKind::PermissionDenied,
            std::io::Error::new(std::io::ErrorKind::Other,"PRIVATE_MAIN_IO_MARKER"));
        assert_eq!(retained_main_io_refusal(RetainedMainIoStage::NativeStatus,&error),
            "FP005_PAIR_MAIN_REFUSAL stage=native-status class=Io(PermissionDenied)");
        assert_eq!(retained_main_io_refusal(RetainedMainIoStage::ApiAccept,&error),
            "FP005_PAIR_MAIN_REFUSAL stage=api-accept class=Io(PermissionDenied)");
        assert!(!retained_main_io_refusal(RetainedMainIoStage::ApiAccept,&error).contains("PRIVATE_MAIN_IO_MARKER"));
    }

    #[test]
    fn normal_drain_debug_keeps_nested_store_and_packet_bodies_redacted() {
        let store=DrainError::Sender(SenderError::Store(crate::store::StoreError("PRIVATE_STORE_MARKER".into())));
        let packet=DrainError::Sender(SenderError::Packet(market_client::transaction::LegacyBuildError::UnknownCuShape("PRIVATE_PACKET_MARKER".into())));
        assert_eq!(format!("{store:?}"),"Sender(Store)");
        assert_eq!(format!("{packet:?}"),"Sender(Packet)");
        assert_eq!(format!("{:?}",DrainError::Reconciliation(reconcile::ReconcileError::Coverage)),"Reconciliation(Coverage)");
    }
}
