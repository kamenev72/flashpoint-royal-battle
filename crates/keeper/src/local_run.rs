//! Pinned validator launcher with a process-local behavioral network adapter.
//! Node-generated scratch ledger identity files are never read by the agent/test.
#![forbid(unsafe_code)]
use sha2::{Digest, Sha256};
use anchor_lang::prelude::Pubkey;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

// SAME try_wait status only; no process query or nested IO text.
fn retained_native_exit_refusal(status:std::process::ExitStatus)->String {
    use std::os::unix::process::ExitStatusExt;
    format!("FP005_RETAINED_NATIVE_REFUSAL stage=unexpected-exit code={:?} signal={:?}",status.code(),status.signal())
}

pub struct ValidatorProcess {
    pub child: Child,
    pub url: String,
    pub dir: PathBuf,
    public_genesis: Option<PublicGenesisArtifact>,
    original_launch: Option<LaunchRecord>,
    owned_custody: Option<OwnedRunCustody>,
    original_root: DirectoryIdentity,
    original_child_pid: u32,
    closed_cleanup: bool,
    closed_commands: Option<ClosedCommandOwner>,
    validator_group: RegisteredValidatorGroup,
    #[cfg(test)] group_queries: usize,
}
/// Closed retention profiles for the existing owned localhost launcher.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LedgerHistoryProfile {
    #[default]
    CliDefault,
    OwnedRun,
}
// Closed startup selection; no numeric, environment or remote input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ValidatorSlotProfile {
    Eight,
    Fp005SixtyFour,
}
impl ValidatorSlotProfile {
    fn argument(self) -> &'static str {
        match self {
            Self::Eight => "8",
            Self::Fp005SixtyFour => "64",
        }
    }
}
const PUBLIC_GENESIS_LIMIT: u64 = 4 * 1024 * 1024;
#[derive(Debug)]
pub struct PublicGenesisArtifact {
    pub path: PathBuf,
    pub byte_length: u64,
    /// SHA-256 of the raw artifact bytes; never a native GenesisConfig hash.
    pub sha256: String,
}
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}
fn stable_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    same_file(a, b)
        && a.len() == b.len()
        && a.mtime() == b.mtime()
        && a.mtime_nsec() == b.mtime_nsec()
        && a.ctime() == b.ctime()
        && a.ctime_nsec() == b.ctime_nsec()
}
fn copy_public_genesis(dir: &Path) -> std::io::Result<PublicGenesisArtifact> {
    let invalid = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    // These are the launcher's two known owned ancestors, not a ledger walk.
    let root_meta = fs::symlink_metadata(dir)?;
    let ledger = dir.join("ledger");
    let ledger_meta = fs::symlink_metadata(&ledger)?;
    if !root_meta.is_dir() || !ledger_meta.is_dir() {
        return Err(invalid());
    }
    let source = ledger.join("genesis.bin");
    let before = fs::symlink_metadata(&source)?;
    if !before.is_file() || before.len() == 0 || before.len() > PUBLIC_GENESIS_LIMIT {
        return Err(invalid());
    }
    #[cfg(test)] first_open_tests::before("genesis", &source);
    let mut file = fs::OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&source)?;
    #[cfg(test)] first_open_tests::opened("genesis", &source);
    // Refuse a changed inode before reading; cap+1 also bounds file growth.
    if !stable_file(&before, &file.metadata()?) {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(PUBLIC_GENESIS_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    let after = fs::symlink_metadata(&source)?;
    if bytes.len() as u64 != before.len()
        || bytes.len() as u64 > PUBLIC_GENESIS_LIMIT
        || !after.is_file()
        || !stable_file(&before, &after)
        || !stable_file(&before, &file.metadata()?)
        || !same_file(&root_meta, &fs::symlink_metadata(dir)?)
        || !same_file(&ledger_meta, &fs::symlink_metadata(&ledger)?)
    {
        return Err(invalid());
    }
    let path = dir.canonicalize()?.join("public-genesis.bin");
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    output.write_all(&bytes)?;
    output.sync_all()?;
    output.set_permissions(fs::Permissions::from_mode(0o400))?;
    Ok(PublicGenesisArtifact {
        path,
        byte_length: bytes.len() as u64,
        sha256: format!("{:x}", Sha256::digest(bytes)),
    })
}
// One closed owner for platform-specific process inputs; no PATH discovery.
struct LocalRuntime {
    validator: &'static str,
    compiler: &'static str,
    lsof: &'static str,
    adapter: &'static str,
    preload: &'static str,
    shared_flags: &'static [&'static str],
    shared_libraries: &'static [&'static str],
    probe_json: &'static str,
}
fn local_runtime() -> LocalRuntime {
    match std::env::consts::OS {
        "macos" => LocalRuntime {
            validator: "~/.local/share/solana/install/active_release/bin/solana-test-validator",
            compiler: "/usr/bin/clang", lsof: "/usr/sbin/lsof", adapter: "localhost.dylib",
            preload: "DYLD_INSERT_LIBRARIES", shared_flags: &["-dynamiclib"], shared_libraries: &[],
            probe_json: "{\"cases\":58,\"failures\":0}",
        },
        "linux" => LocalRuntime {
            validator: "/opt/flashpoint/agave/3.1.10/bin/solana-test-validator",
            compiler: "/usr/bin/cc", lsof: "/usr/bin/lsof", adapter: "localhost.so",
            preload: "LD_PRELOAD", shared_flags: &["-shared", "-fPIC"], shared_libraries: &["-ldl", "-pthread"],
            probe_json: "{\"cases\":90,\"failures\":0}",
        },
        _ => panic!("unsupported localhost runtime platform"),
    }
}
// lsof forks helper processes that close every descriptor up to the
// inherited soft RLIMIT_NOFILE: ~300 ms per call at 1048576 versus ~6 ms with
// -O (no helper fork), byte-identical output (FP-058 step 3 Decision). The
// existing deadline/kill/reap owner still bounds a query blocked in the kernel.
fn observer_lsof_command() -> Command {
    let mut command = Command::new(local_runtime().lsof);
    command.arg("-O");
    command
}
fn configure_adapter(command: &mut Command, adapter: &Path) {
    command.env_remove("LD_PRELOAD").env_remove("DYLD_INSERT_LIBRARIES")
        .env(local_runtime().preload, adapter);
}
fn configure_validator_args(
    command: &mut Command,
    port: u16,
    mint: &str,
    url: &str,
    config: &Path,
    dir: &Path,
    elf: &Path,
    authority: &str,
    history: LedgerHistoryProfile,
    mode: ValidatorLaunchMode,
) {
    configure_validator_args_with_slot_profile(command, port, mint, url, config,
        dir, elf, authority, history, ValidatorSlotProfile::Eight, mode);
}
fn configure_validator_args_with_slot_profile(
    command: &mut Command,
    port: u16,
    mint: &str,
    url: &str,
    config: &Path,
    dir: &Path,
    elf: &Path,
    authority: &str,
    history: LedgerHistoryProfile,
    slot_profile: ValidatorSlotProfile,
    mode: ValidatorLaunchMode,
) {
    command.arg("--quiet");
    if mode == ValidatorLaunchMode::FreshReset { command.arg("--reset"); }
    command
        .args([
            "--bind-address",
            "127.0.0.1",
            "--rpc-port",
            &port.to_string(),
            "--faucet-port",
            "0",
            "--gossip-port",
            "0",
            // Synthetic clock profile; keep rooted/finalized readiness and
            // commitment checks while bounding local boot/finality cost.
            "--ticks-per-slot",
            slot_profile.argument(),
            "--mint",
            mint,
            "--url",
            url,
            "--config",
        ])
        .arg(config)
        .arg("--ledger")
        .arg(dir.join("ledger"))
        .arg("--upgradeable-program")
        .arg(market_client::ID.to_string())
        .arg(elf)
        .arg(authority);
    if history == LedgerHistoryProfile::OwnedRun {
        command.args(["--limit-ledger-size", "18446744073709551615"]);
    }
}
impl ValidatorProcess {
    pub fn public_genesis(&mut self) -> std::io::Result<&PublicGenesisArtifact> {
        if self.public_genesis.is_none() {
            self.public_genesis = Some(copy_public_genesis(&self.dir)?);
        }
        Ok(self.public_genesis.as_ref().unwrap())
    }
    pub fn start(mint: &str, authority: &str, readiness: impl FnMut(&str) -> bool) -> Self {
        Self::start_with_history(mint, authority, LedgerHistoryProfile::default(), readiness)
    }
    pub fn start_with_history(
        mint: &str,
        authority: &str,
        history: LedgerHistoryProfile,
        readiness: impl FnMut(&str) -> bool,
    ) -> Self {
        Self::start_launcher(mint, authority, history, ValidatorOwnership::Diagnostic, readiness)
    }
    fn start_launcher(
        mint: &str,
        authority: &str,
        history: LedgerHistoryProfile,
        ownership: ValidatorOwnership,
        readiness: impl FnMut(&str) -> bool,
    ) -> Self {
        Self::start_launcher_with_slot_profile(mint, authority, history, ownership,
            ValidatorSlotProfile::Eight, readiness)
    }
    fn start_launcher_with_slot_profile(
        mint: &str,
        authority: &str,
        history: LedgerHistoryProfile,
        ownership: ValidatorOwnership,
        slot_profile: ValidatorSlotProfile,
        mut readiness: impl FnMut(&str) -> bool,
    ) -> Self {
        let elf = PathBuf::from(std::env::var("SBF_OUT_DIR").expect("explicit public SBF_OUT_DIR"))
            .join("flashpoint_market.so");
        validate_inputs(mint, authority, &elf).expect("public validator inputs");
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let dir = std::env::temp_dir().join(format!(
            "fp002-validator-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let original_root = DirectoryIdentity::capture(&dir).expect("original owned root");
        let mut scratch = Scratch(Some(dir.clone()));
        let closed_environment = if ownership == ValidatorOwnership::ClosedOwnedRun {
            fs::create_dir(dir.join("public-home")).unwrap();
            fs::create_dir(dir.join("public-tmp")).unwrap();
            Some(ClosedEnvironment::capture(&dir).expect("owned public environment"))
        } else { None };
        let mut closed_commands = if closed_environment.is_some() {
            let owner = ClosedCommandOwner::new(&dir, true).expect("early closed command owner");
            scratch.0 = None; // this sole owner now holds root cleanup authority
            Some(owner)
        } else { None };
        let adapter = dir.join(local_runtime().adapter);
        let probe = dir.join("probe");
        for (name, out, extra) in [
            ("localhost_bind.c", &adapter, local_runtime().shared_flags),
            ("localhost_bind_probe.c", &probe, &[][..]),
        ] {
            let mut compiler = Command::new(local_runtime().compiler);
            compiler.env_remove("LD_PRELOAD").env_remove("DYLD_INSERT_LIBRARIES");
            if let Some(environment) = &closed_environment {
                environment.verify(&dir).expect("owned public environment pre-compile");
                configure_closed_environment(&mut compiler, &dir, None);
            }
            compiler.args(["-O2", "-Wall", "-Wextra", "-Werror"])
                .args(extra).arg(repo.join("crates/local-harness/tests/common").join(name))
                .arg("-o").arg(out);
            if name == "localhost_bind.c" { compiler.args(local_runtime().shared_libraries); }
            let status = if let Some(owner) = &mut closed_commands {
                owner.execute(&mut compiler, None, CLOSED_PRELAUNCH_OUTPUT_LIMIT,
                    CLOSED_PRELAUNCH_TIMEOUT).expect("bounded closed compiler").status
            } else { compiler.status().unwrap() };
            assert!(status.success(), "compile local behavioral adapter");
        }
        let mut probe_command = Command::new(&probe);
        if let Some(environment) = &closed_environment {
            environment.verify(&dir).expect("owned public environment pre-probe");
            configure_closed_environment(&mut probe_command, &dir, Some(&adapter));
        } else { configure_adapter(&mut probe_command, &adapter); }
        let checked = if let Some(owner) = &mut closed_commands {
            owner.execute(&mut probe_command, Some(&adapter), CLOSED_PRELAUNCH_OUTPUT_LIMIT,
                CLOSED_PRELAUNCH_TIMEOUT).expect("bounded closed adapter probe")
        } else { probe_command.output().unwrap() };
        assert!(checked.status.success(), "loopback adapter probe failed");
        assert_eq!(
            String::from_utf8(checked.stdout).unwrap().trim(),
            local_runtime().probe_json
        );
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        assert!(port < u16::MAX);
        let url = format!("http://127.0.0.1:{port}/");
        let config = dir.join("public-config.yml");
        fs::write(&config,format!("json_rpc_url: {url}\nwebsocket_url: ws://127.0.0.1:{}/\nkeypair_path: {}\ncommitment: finalized\n",port+1,dir.join("forbidden-unused-key-input").display())).unwrap();
        let executable = if ownership == ValidatorOwnership::ClosedOwnedRun {
            Some(PublicExecutablePin::capture(Path::new(local_runtime().validator))
                .expect("original bounded public executable"))
        } else { None };
        let binary = executable.as_ref().map_or(Path::new(local_runtime().validator), |pin| pin.file.path.as_path());
        if let Some(pin) = &executable { pin.verify().expect("original executable pre-version"); }
        let mut version_command = Command::new(binary);
        version_command.env_remove("LD_PRELOAD").env_remove("DYLD_INSERT_LIBRARIES");
        if let Some(environment) = &closed_environment {
            environment.verify(&dir).expect("owned public environment pre-version");
            configure_closed_environment(&mut version_command, &dir, None);
        }
        version_command.arg("--version");
        let version = if let Some(owner) = &mut closed_commands {
            owner.execute(&mut version_command, None, CLOSED_PRELAUNCH_OUTPUT_LIMIT,
                CLOSED_PRELAUNCH_TIMEOUT).expect("bounded closed version probe")
        } else { version_command.output().unwrap() };
        assert!(String::from_utf8(version.stdout)
            .unwrap()
            .contains("3.1.10 (src:7bc9c805;"));
        if let Some(pin) = &executable { pin.verify().expect("original executable post-version"); }
        let log = fs::File::create(dir.join("node-process.log")).unwrap();
        let mut command = Command::new(binary);
        command
            .current_dir(&dir)
            .env_remove("HTTP_PROXY")
            .env_remove("HTTPS_PROXY")
            .env_remove("ALL_PROXY")
            .env_remove("http_proxy")
            .env_remove("https_proxy")
            .env_remove("all_proxy");
        configure_adapter(&mut command, &adapter);
        if let Some(environment) = &closed_environment {
            environment.verify(&dir).expect("owned public environment pre-launch");
            configure_closed_environment(&mut command, &dir, Some(&adapter));
        }
        configure_validator_args_with_slot_profile(
            &mut command,
            port,
            mint,
            &url,
            &config,
            &dir,
            &elf,
            authority,
            history,
            slot_profile,
            ValidatorLaunchMode::FreshReset,
        );
        let original_launch = if ownership == ValidatorOwnership::ClosedOwnedRun {
            Some(LaunchRecord {
                environment: closed_environment.expect("closed environment FIRST"),
                port, mint: mint.into(), authority: authority.into(), url: url.clone(),
                root: dir.clone(), history, slot_profile,
                args: command.get_args().map(std::ffi::OsString::from).collect(),
                config: PublicFilePin::capture(&config).expect("owned public config"),
                elf: PublicFilePin::capture(&elf).expect("owned public ELF"),
                adapter: PublicFilePin::capture(&adapter).expect("owned public adapter"),
                executable: executable.expect("closed original executable"),
                log: OwnedLogPin::capture(&dir.join("node-process.log"), &log)
                    .expect("original owned regular log"),
            })
        } else { None };
        if let Some(launch) = &original_launch {
            launch.executable.verify().expect("original executable pre-spawn");
            launch.log.verify().expect("original owned log pre-spawn");
            launch.environment.verify(&dir).expect("owned public environment pre-spawn");
        }
        if ownership == ValidatorOwnership::ClosedOwnedRun { command.process_group(0); }
        let child = command
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log))
            .spawn()
            .unwrap();
        let original_child_pid = child.id();
        if let Some(owner) = &mut closed_commands { owner.cleanup_root = false; }
        let mut instance = Self {
            child,
            url,
            dir,
            public_genesis: None,
            original_launch,
            owned_custody: None,
            original_root,
            original_child_pid,
            closed_cleanup: ownership == ValidatorOwnership::ClosedOwnedRun,
            closed_commands,
            validator_group: RegisteredValidatorGroup::Unregistered,
            #[cfg(test)] group_queries: 0,
        };
        scratch.0 = None;
        if ownership == ValidatorOwnership::ClosedOwnedRun {
            instance.register_held_validator_group().expect("actual held validator group registration");
        }
        let start = Instant::now();
        loop {
            // The consumer proves genesis and a non-genesis finalized bank.
            // A panic in the readiness callback still drops this process owner.
            if readiness(&instance.url) {
                break;
            }
            if let Some(status) = instance.child.try_wait().unwrap() {
                let category = startup_error_category(&instance.dir);
                panic!("validator exited {status}: {category}");
            }
            assert!(
                start.elapsed() < Duration::from_secs(120),
                "validator readiness timeout: {}",
                startup_error_category(&instance.dir)
            );
            std::thread::sleep(Duration::from_millis(200));
        }
        if ownership == ValidatorOwnership::ClosedOwnedRun {
            instance.closed_socket_census().expect("bounded closed actual socket census");
        } else { instance.socket_census(); }
        instance
    }
    pub fn socket_census(&mut self) {
        if self.closed_cleanup {
            self.closed_socket_census().expect("bounded closed actual socket census");
            return;
        }
        assert!(
            self.child.try_wait().unwrap().is_none(),
            "validator is alive"
        );
        let out = observer_lsof_command()
            .args(["-nP", "-a", "-p", &self.child.id().to_string(), "-i"])
            .output()
            .unwrap();
        assert!(out.status.success(), "actual socket census");
        let text = String::from_utf8(out.stdout).unwrap();
        let mut n = 0;
        for row in text.lines().skip(1) {
            let fields: Vec<_> = row.split_whitespace().collect();
            let proto = fields
                .iter()
                .position(|x| matches!(*x, "TCP" | "UDP"))
                .expect("socket protocol");
            let name = fields.get(proto + 1).expect("socket address");
            assert!(
                name.split("->")
                    .all(|part| part.starts_with("127.0.0.1:") || part.starts_with("[::1]:")),
                "nonliteral socket in census"
            );
            n += 1;
        }
        assert!(n > 0, "nonempty actual validator census");
    }
}
impl Drop for ValidatorProcess {
    fn drop(&mut self) {
        if self.closed_cleanup {
            if self.close_observer_probes().is_err() {
                self.retain_unknown_closed_owner();
                return;
            }
            let expected_pid = self.owned_custody.as_ref()
                .map(|owned| owned.expected_child_pid).unwrap_or(self.original_child_pid);
            // A replaced public handle/path never gains cleanup authority.
            if self.child.id() != expected_pid {
                self.retain_unknown_closed_owner(); return;
            }
            if self.close_registered_group(expected_pid).is_err() {
                self.retain_unknown_closed_owner(); return;
            }
            let ledger_matches = self.owned_custody.as_ref().map_or(true, |owned|
                owned.ledger.verify(&self.dir.join("ledger")).is_ok());
            if self.original_root.verify(&self.dir).is_ok() && ledger_matches {
                let _ = fs::remove_dir_all(&self.dir);
            }
            return;
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

// This is a closed capability issued only by the original localhost launcher.
// It deliberately exposes no Child, mutable process, arbitrary args or wrapper.
pub struct ClosedOwnedRun {
    process: ValidatorProcess,
    incarnation: std::sync::Arc<OwnedIncarnation>,
    context_rejections: OwnedContextRejections,
    // Bindings of the open request read pair (FP-058 step 4), set and
    // cleared only by `with_owned_read_pair`; never cloned out of this owner.
    held_read_pair: Option<OwnedObservationBindings>,
    #[cfg(any(test, feature = "fp005-custody-controls"))]
    custody_binding_checks: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ValidatorLaunchMode {
    FreshReset,
    OwnedRestart,
}
#[derive(Clone, Copy, Eq, PartialEq)]
enum ValidatorOwnership { Diagnostic, ClosedOwnedRun }
struct LaunchRecord {
    environment: ClosedEnvironment,
    port: u16,
    mint: String,
    authority: String,
    url: String,
    root: PathBuf,
    history: LedgerHistoryProfile,
    slot_profile: ValidatorSlotProfile,
    args: Vec<std::ffi::OsString>,
    config: PublicFilePin,
    elf: PublicFilePin,
    adapter: PublicFilePin,
    executable: PublicExecutablePin,
    log: OwnedLogPin,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DirectoryIdentity {
    dev: u64,
    ino: u64,
}
impl DirectoryIdentity {
    fn capture(path: &Path) -> std::io::Result<Self> {
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err(custody_error());
        }
        Ok(Self { dev: meta.dev(), ino: meta.ino() })
    }
    fn verify(self, path: &Path) -> std::io::Result<()> {
        if self != Self::capture(path)? { return Err(custody_error()); }
        Ok(())
    }
}
use crate::native_public_hash::PublicPinSha256;
struct PublicFilePin {
    path: PathBuf,
    metadata: fs::Metadata,
    digest: [u8; 32],
}
const PUBLIC_LAUNCH_FILE_LIMIT: u64 = 128 * 1024 * 1024;
const OWNED_STOP_LIMIT: Duration = Duration::from_secs(30);
const OWNED_READY_LIMIT: Duration = Duration::from_secs(120);
fn custody_error() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, "owned validator custody refused")
}
impl PublicFilePin {
    fn capture(path: &Path) -> std::io::Result<Self> {
        Self::capture_bounded(path, PUBLIC_LAUNCH_FILE_LIMIT)
    }
    fn capture_bounded(path: &Path, limit: u64) -> std::io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() || metadata.len() > limit {
            return Err(custody_error());
        }
        let mut file = fs::OpenOptions::new().read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
        if !stable_file(&metadata, &file.metadata()?) { return Err(custody_error()); }
        let mut hasher = PublicPinSha256::new()?;
        let mut count = 0u64;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let n = file.read(&mut buffer)?;
            if n == 0 { break; }
            count = count.checked_add(n as u64).ok_or_else(custody_error)?;
            if count > limit { return Err(custody_error()); }
            hasher.update(&buffer[..n])?;
        }
        #[cfg(test)]
        original_cut_native_matrix_tests::after_hash(path);
        let after = fs::symlink_metadata(path)?;
        if count != metadata.len() || !after.is_file()
            || !stable_file(&metadata, &after)
            || !stable_file(&metadata, &file.metadata()?) {
            return Err(custody_error());
        }
        Ok(Self { path: path.to_path_buf(), metadata, digest: hasher.finish()? })
    }
    fn verify(&self) -> std::io::Result<()> {
        self.verify_bounded(PUBLIC_LAUNCH_FILE_LIMIT)
    }
    fn verify_bounded(&self, limit: u64) -> std::io::Result<()> {
        let current = Self::capture_bounded(&self.path, limit)?;
        if !stable_file(&self.metadata, &current.metadata)
            || self.metadata.mode() != current.metadata.mode()
            || self.digest != current.digest { return Err(custody_error()); }
        Ok(())
    }
}
// The admitted 3.1.10 executable was 61,626,240 bytes; 64 MiB is the bounded
// rounded-up ceiling. FIRST metadata length further bounds each verification.
const PUBLIC_VALIDATOR_BINARY_LIMIT: u64 = 64 * 1024 * 1024;
// The pinned Linux 3.1.10 build (docs/TOOLCHAIN.md) is larger than that cap.
// It is admitted only at this exact root-owned path, length and SHA-256; any
// other file keeps the 64 MiB cap.
#[cfg(target_os = "linux")]
const LINUX_INSTALLED_VALIDATOR: (&str, u64, &str) = (
    "/opt/flashpoint/agave/3.1.10/bin/solana-test-validator",
    74_682_528,
    "4304adea9f3866b2e70e254485e3b69fb7abe5bed3419c90ea8b361bdc531090",
);
struct PublicExecutablePin {
    alias: PathBuf,
    file: PublicFilePin,
}
impl PublicExecutablePin {
    fn capture(alias: &Path) -> std::io::Result<Self> {
        let path = fs::canonicalize(alias)?;
        let metadata = fs::symlink_metadata(&path)?;
        #[cfg(target_os = "linux")]
        let installed_linux = path == Path::new(LINUX_INSTALLED_VALIDATOR.0)
            && metadata.len() == LINUX_INSTALLED_VALIDATOR.1 && metadata.uid() == 0;
        #[cfg(not(target_os = "linux"))]
        let installed_linux = false;
        if !metadata.is_file() || metadata.len() == 0
            || (metadata.len() > PUBLIC_VALIDATOR_BINARY_LIMIT && !installed_linux)
            || metadata.mode() & 0o111 == 0 { return Err(custody_error()); }
        let file = PublicFilePin::capture_bounded(&path, metadata.len())?;
        // verify() re-hashes against this captured digest, so the exact SHA-256
        // admitted here binds every later verification of the same pin.
        #[cfg(target_os = "linux")]
        if installed_linux && crate::replay::hex_digest(file.digest) != LINUX_INSTALLED_VALIDATOR.2 {
            return Err(custody_error());
        }
        if !stable_file(&metadata, &file.metadata)
            || fs::canonicalize(alias)? != path { return Err(custody_error()); }
        Ok(Self { alias: alias.to_path_buf(), file })
    }
    fn verify(&self) -> std::io::Result<()> {
        if fs::canonicalize(&self.alias)? != self.file.path { return Err(custody_error()); }
        self.file.verify_bounded(self.file.metadata.len())?;
        if self.file.metadata.mode() & 0o111 == 0
            || fs::canonicalize(&self.alias)? != self.file.path { return Err(custody_error()); }
        Ok(())
    }
}
// Log bytes/timestamps may advance; only the original regular inode is reusable.
struct OwnedLogPin {
    path: PathBuf,
    metadata: fs::Metadata,
}
impl OwnedLogPin {
    fn capture(path: &Path, file: &fs::File) -> std::io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        let descriptor = file.metadata()?;
        if !metadata.is_file() || !descriptor.is_file()
            || !same_file(&metadata, &descriptor)
            || metadata.mode() != descriptor.mode() { return Err(custody_error()); }
        Ok(Self { path: path.to_path_buf(), metadata })
    }
    fn verify(&self) -> std::io::Result<()> {
        let current = fs::symlink_metadata(&self.path)?;
        if !current.is_file() || !same_file(&self.metadata, &current)
            || self.metadata.mode() != current.mode() { return Err(custody_error()); }
        Ok(())
    }
    fn open_append(&self) -> std::io::Result<fs::File> {
        self.verify()?;
        let file = fs::OpenOptions::new().write(true).append(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&self.path)?;
        let descriptor = file.metadata()?;
        if !descriptor.is_file() || !same_file(&self.metadata, &descriptor)
            || self.metadata.mode() != descriptor.mode() { return Err(custody_error()); }
        self.verify()?;
        Ok(file)
    }
}

#[derive(Clone, Copy)]
enum OwnedClosure {
    Running,
    Reaped(std::process::ExitStatus),
    Unknown,
}
struct OwnedRunCustody {
    root: DirectoryIdentity,
    ledger: DirectoryIdentity,
    public_genesis: PublicFilePin,
    source_genesis: PublicFilePin,
    expected_child_pid: u32,
    closure: OwnedClosure,
}
// No blocking wait occurs until try_wait has proved this exact Child terminal.
fn bounded_owned_stop_wait(
    child: &mut Child,
    expected_pid: u32,
    limit: Duration,
) -> std::io::Result<std::process::ExitStatus> {
    if child.id() != expected_pid { return Err(custody_error()); }
    if child.try_wait()?.is_none() {
        if let Err(error) = child.kill() {
            if child.try_wait()?.is_some() { return child.wait(); }
            return Err(error);
        }
    }
    let started = Instant::now();
    loop {
        if child.try_wait()?.is_some() { return child.wait(); }
        if started.elapsed() >= limit {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut,
                "owned validator terminal not proved"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
// Refusal-only diagnostics share the original read/custody owners. Every field
// is selected from closed enums; errors, endpoints, paths and account data never
// enter the line. The exact result, including its boxed typed error, is returned.
#[derive(Clone, Copy)]
enum OriginalReadRefusal {
    LaunchConfig, LaunchElf, LaunchAdapter, LaunchExecutable,
    RetainedPublicGenesis, RetainedSourceGenesis,
    ContextPrePins, ContextPostPins, ContextPreBindings, ContextPostBindings,
    ContextRpcLimits, ContextRpcCreation, ContextCapture, ContextRejected,
    ContextIntoParts, ContextPairState, ContextTotalClock, ContextCaptureClock,
    DemoSnapshotCapture, DemoSnapshotIntoParts, DemoSnapshotValidate, DemoAttemptHeight,
    DemoPreparationCapture, DemoPreparationIntoParts,
    ContextTotalBudget, ContextCaptureBudget, ContextTotalReserve, ContextCaptureReserve,
    ClockBackwards, ClockSkew,
    SocketAllCommand, SocketAllStatus, SocketAllFormat,
    SocketListenerCommand, SocketListenerStatus, SocketListenerFormat,
    CommandPreBudget, CommandQueryBudget, CommandFinalBudget, CommandClosure,
}
impl OriginalReadRefusal {
    fn label(self) -> &'static str {
        match self {
            Self::LaunchConfig => "pin-launch-config",
            Self::LaunchElf => "pin-launch-elf",
            Self::LaunchAdapter => "pin-launch-adapter",
            Self::LaunchExecutable => "pin-launch-executable",
            Self::RetainedPublicGenesis => "pin-retained-public-genesis",
            Self::RetainedSourceGenesis => "pin-retained-source-genesis",
            Self::ContextPrePins => "context-pre-pins",
            Self::ContextPostPins => "context-post-pins",
            Self::ContextPreBindings => "context-pre-bindings",
            Self::ContextPostBindings => "context-post-bindings",
            Self::ContextRpcLimits => "context-rpc-limits",
            Self::ContextRpcCreation => "context-rpc-creation",
            Self::ContextCapture => "context-capture",
            Self::ContextRejected => "context-rejected",
            Self::ContextIntoParts => "context-into-parts",
            Self::DemoSnapshotCapture => "demo-snapshot-capture",
            Self::DemoSnapshotIntoParts => "demo-snapshot-into-parts",
            Self::DemoSnapshotValidate => "demo-snapshot-validate",
            Self::DemoAttemptHeight => "demo-attempt-height",
            Self::DemoPreparationCapture => "demo-preparation-capture",
            Self::DemoPreparationIntoParts => "demo-preparation-into-parts",
            Self::ContextPairState => "context-pair-state",
            Self::ContextTotalClock => "context-total-clock",
            Self::ContextCaptureClock => "context-capture-clock",
            Self::ContextTotalBudget => "context-total-budget",
            Self::ContextCaptureBudget => "context-capture-budget",
            Self::ContextTotalReserve => "context-total-reserve",
            Self::ContextCaptureReserve => "context-capture-reserve",
            Self::ClockBackwards => "clock-backwards",
            Self::ClockSkew => "clock-skew",
            Self::SocketAllCommand => "socket-all-command",
            Self::SocketAllStatus => "socket-all-status",
            Self::SocketAllFormat => "socket-all-format",
            Self::SocketListenerCommand => "socket-listener-command",
            Self::SocketListenerStatus => "socket-listener-status",
            Self::SocketListenerFormat => "socket-listener-format",
            Self::CommandPreBudget => "command-pre-budget",
            Self::CommandQueryBudget => "command-query-budget",
            Self::CommandFinalBudget => "command-final-budget",
            Self::CommandClosure => "command-closure",
        }
    }
}
fn original_read_refusal_class(error: &std::io::Error) -> &'static str {
    if let Some(error) = error.get_ref().and_then(|error|
        error.downcast_ref::<crate::reconcile::ReconcileError>()) {
        use crate::reconcile::ReconcileError;
        return match error {
            ReconcileError::Request => "reconciliation-request",
            ReconcileError::Coverage => "reconciliation-coverage",
            ReconcileError::Finality => "reconciliation-finality",
            ReconcileError::Regression => "reconciliation-regression",
            ReconcileError::Account => "reconciliation-account",
            ReconcileError::Identity => "reconciliation-identity",
            ReconcileError::Roles => "reconciliation-roles",
            ReconcileError::Counters => "reconciliation-counters",
            ReconcileError::Chain => "reconciliation-chain",
            ReconcileError::Rpc => "reconciliation-rpc",
            ReconcileError::ContextPending => "reconciliation-context-pending",
            ReconcileError::Postcondition => "reconciliation-postcondition",
        };
    }
    match error.kind() {
        std::io::ErrorKind::InvalidData => "io-invalid-data",
        std::io::ErrorKind::InvalidInput => "io-invalid-input",
        std::io::ErrorKind::TimedOut => "io-timed-out",
        std::io::ErrorKind::NotFound => "io-not-found",
        std::io::ErrorKind::PermissionDenied => "io-permission-denied",
        std::io::ErrorKind::Interrupted => "io-interrupted",
        std::io::ErrorKind::WouldBlock => "io-would-block",
        std::io::ErrorKind::UnexpectedEof => "io-unexpected-eof",
        std::io::ErrorKind::WriteZero => "io-write-zero",
        _ => "io-other",
    }
}
fn original_read_refusal<T>(phase: OriginalReadRefusal, result: std::io::Result<T>)
    -> std::io::Result<T> {
    if let Err(error) = &result {
        let line = format!("FP005_ORIGINAL_READ_REFUSAL phase={} class={}",
            phase.label(), original_read_refusal_class(error));
        let _ = writeln!(std::io::stderr().lock(), "{line}");
        #[cfg(test)]
        original_cut_native_matrix_tests::record_context_refusal(&line);
    }
    result
}
fn check_original_context_budget(total_deadline: &ObserverDeadline,
    capture_deadline: &ObserverDeadline, total_limit: Duration,
    capture_limit: Duration, exchange_limit: Duration, reserve_exchange: bool)
    -> std::io::Result<()> {
    let total = original_read_refusal(OriginalReadRefusal::ContextTotalClock,
        total_deadline.elapsed_for(total_limit))?;
    let capture = original_read_refusal(OriginalReadRefusal::ContextCaptureClock,
        capture_deadline.elapsed_for(capture_limit))?;
    if total >= total_limit {
        return original_read_refusal(OriginalReadRefusal::ContextTotalBudget, Err(custody_error()));
    }
    if capture >= capture_limit {
        return original_read_refusal(OriginalReadRefusal::ContextCaptureBudget, Err(custody_error()));
    }
    if reserve_exchange && total_limit - total < exchange_limit {
        return original_read_refusal(OriginalReadRefusal::ContextTotalReserve, Err(custody_error()));
    }
    if reserve_exchange && capture_limit - capture < exchange_limit {
        return original_read_refusal(OriginalReadRefusal::ContextCaptureReserve, Err(custody_error()));
    }
    Ok(())
}

// BEGIN FP005 OWNED READ COST ACCUMULATOR.
/// Per-request totals of the existing custody cost points (diagnostic DATA
/// only: closed numeric fields, no path or check result). The API opens one
/// accumulator per owned `/markets` read on its serving thread and prints it
/// once; outside an open accumulator every `add` is a no-op.
#[cfg(any(test, feature = "fp005-custody-controls"))]
pub mod owned_read_cost {
    use std::cell::Cell;
    #[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
    pub struct OwnedReadCost {
        pub windows: u64,
        pub lsof_n: u64, pub lsof_ns: u128,
        pub pin_n: u64, pub pin_ns: u128, pub pin_executable_ns: u128,
        pub rpc_n: u64, pub rpc_ns: u128,
        pub sql_verify_n: u64, pub sql_verify_ns: u128, pub sql_verify_hits: u64,
        /// `verify_in` sections: registry+fault, image, links, advances, first,
        /// ids, preparations, signed, index view.
        pub sql_parts_ns: [u128; 9],
    }
    thread_local! { static CURRENT: Cell<Option<OwnedReadCost>> = const { Cell::new(None) }; }
    pub fn begin() { CURRENT.with(|current| current.set(Some(OwnedReadCost::default()))); }
    pub fn take() -> Option<OwnedReadCost> { CURRENT.with(Cell::take) }
    pub fn open() -> bool { CURRENT.with(|current| current.get().is_some()) }
    pub(crate) fn add(update: impl FnOnce(&mut OwnedReadCost)) {
        CURRENT.with(|current| if let Some(mut value) = current.get() {
            update(&mut value);
            current.set(Some(value));
        });
    }
    #[cfg(test)]
    mod tests {
        #[test]
        fn accumulator_counts_only_inside_an_open_request() {
            super::add(|cost| cost.windows += 1);
            assert_eq!(super::take(), None);
            super::begin();
            super::add(|cost| { cost.windows += 2; cost.rpc_n += 1; cost.rpc_ns += 5; });
            let cost = super::take().unwrap();
            assert_eq!((cost.windows, cost.rpc_n, cost.rpc_ns), (2, 1, 5));
            assert_eq!(super::take(), None);
        }
    }
}
// Times one native RPC exchange into the open accumulator; the expression is
// evaluated exactly once and its result returned unchanged.
macro_rules! owned_rpc_cost {
    ($exchange:expr) => {{
        #[cfg(feature = "fp005-custody-controls")]
        let rpc_cost_start = std::time::Instant::now();
        let result = $exchange;
        #[cfg(feature = "fp005-custody-controls")]
        {
            let elapsed = rpc_cost_start.elapsed().as_nanos();
            owned_read_cost::add(|cost| { cost.rpc_n += 1; cost.rpc_ns += elapsed; });
        }
        result
    }};
}
// END FP005 OWNED READ COST ACCUMULATOR.

// Diagnostic labels are closed; no path, file content or check result is logged.
#[cfg(feature = "fp005-custody-controls")]
enum RetainedFilePinCostKind {
    LaunchConfig,
    LaunchElf,
    LaunchAdapter,
    LaunchExecutable,
    RetainedPublicGenesis,
    RetainedSourceGenesis,
}
#[cfg(feature = "fp005-custody-controls")]
impl RetainedFilePinCostKind {
    fn label(self) -> &'static str {
        match self {
            Self::LaunchConfig => "launch-config",
            Self::LaunchElf => "launch-elf",
            Self::LaunchAdapter => "launch-adapter",
            Self::LaunchExecutable => "launch-executable",
            Self::RetainedPublicGenesis => "retained-public-genesis",
            Self::RetainedSourceGenesis => "retained-source-genesis",
        }
    }
}
#[cfg(feature = "fp005-custody-controls")]
fn report_retained_file_pin_cost(kind: RetainedFilePinCostKind, deadline: &ObserverDeadline) {
    match deadline.elapsed() {
        Ok(elapsed) => {
            let executable = matches!(kind, RetainedFilePinCostKind::LaunchExecutable);
            owned_read_cost::add(|cost| {
                cost.pin_n += 1;
                cost.pin_ns += elapsed.as_nanos();
                if executable { cost.pin_executable_ns += elapsed.as_nanos(); }
            });
            let _ = writeln!(std::io::stderr().lock(),
                "FP005_RETAINED_FILE_PIN_COST kind={} elapsed_ns={}",
                kind.label(), elapsed.as_nanos());
        }
        Err(_) => {
            let _ = writeln!(std::io::stderr().lock(),
                "FP005_RETAINED_FILE_PIN_COST kind={} elapsed_ns=UNKNOWN", kind.label());
        }
    }
}
macro_rules! retained_file_pin_cost {
    ($kind:ident, $check:expr) => {{
        #[cfg(feature = "fp005-custody-controls")]
        let cost_deadline = ObserverDeadline::start();
        let result = original_read_refusal(OriginalReadRefusal::$kind, $check);
        #[cfg(test)]
        original_cut_native_matrix_tests::record_pin(stringify!($kind));
        #[cfg(feature = "fp005-custody-controls")]
        report_retained_file_pin_cost(RetainedFilePinCostKind::$kind, &cost_deadline);
        result
    }};
}
impl LaunchRecord {
    fn command(&self, mode: ValidatorLaunchMode) -> Command {
        let mut command = Command::new(&self.executable.file.path);
        command.current_dir(&self.root);
        configure_closed_environment(&mut command, &self.root, Some(&self.adapter.path));
        configure_validator_args_with_slot_profile(&mut command, self.port, &self.mint, &self.url,
            &self.config.path, &self.root, &self.elf.path, &self.authority, self.history,
            self.slot_profile, mode);
        command.process_group(0);
        command
    }
    fn verify(&self) -> std::io::Result<()> { self.verify_checks(true) }
    fn verify_structure(&self) -> std::io::Result<()> { self.verify_checks(false) }
    fn verify_checks(&self, full_pins: bool) -> std::io::Result<()> {
        if self.history != LedgerHistoryProfile::OwnedRun
            || self.url != format!("http://127.0.0.1:{}/", self.port)
            || self.config.path != self.root.join("public-config.yml")
            || self.adapter.path != self.root.join(local_runtime().adapter) {
            return Err(custody_error());
        }
        let fresh = self.command(ValidatorLaunchMode::FreshReset);
        if self.args != fresh.get_args().map(std::ffi::OsString::from).collect::<Vec<_>>() {
            return Err(custody_error());
        }
        let restart = self.command(ValidatorLaunchMode::OwnedRestart);
        let args: Vec<_> = restart.get_args().map(std::ffi::OsString::from).collect();
        let retained: Vec<_> = self.args.iter().filter(|arg|
            arg.as_os_str() != std::ffi::OsStr::new("--reset")).cloned().collect();
        if args != retained || args.iter().any(|arg|
            arg.as_os_str() == std::ffi::OsStr::new("--warp-slot")
            || arg.as_os_str() == std::ffi::OsStr::new("--reset")) {
            return Err(custody_error());
        }
        self.environment.verify(&self.root)?;
        if full_pins { self.verify_file_pins()?; }
        self.log.verify()
    }
    fn verify_file_pins(&self) -> std::io::Result<()> {
        retained_file_pin_cost!(LaunchConfig, self.config.verify())?;
        retained_file_pin_cost!(LaunchElf, self.elf.verify())?;
        retained_file_pin_cost!(LaunchAdapter, self.adapter.verify())?;
        retained_file_pin_cost!(LaunchExecutable, self.executable.verify())?;
        Ok(())
    }

}
impl ValidatorProcess {
    fn verify_retained_custody(&self) -> std::io::Result<()> { self.verify_retained_custody_checks(true) }
    fn verify_retained_custody_structure(&self) -> std::io::Result<()> { self.verify_retained_custody_checks(false) }
    fn verify_retained_custody_checks(&self, full_pins: bool) -> std::io::Result<()> {
        self.verify_retained_custody_mode(full_pins, false)
    }
    fn verify_retained_custody_mode(&self, full_pins: bool, closing: bool) -> std::io::Result<()> {
        let commands = self.closed_commands.as_ref().ok_or_else(custody_error)?;
        commands.healthy()?;
        let launch = self.original_launch.as_ref().ok_or_else(custody_error)?;
        let owned = self.owned_custody.as_ref().ok_or_else(custody_error)?;
        if self.child.id() != owned.expected_child_pid
            || self.url != launch.url || self.dir != launch.root
            || (!closing && matches!(owned.closure, OwnedClosure::Unknown)) {
            return Err(custody_error());
        }
        owned.root.verify(&self.dir)?;
        owned.ledger.verify(&self.dir.join("ledger"))?;
        if full_pins { launch.verify()?; } else { launch.verify_structure()?; }
        if full_pins {
        retained_file_pin_cost!(RetainedPublicGenesis, owned.public_genesis.verify())?;
        retained_file_pin_cost!(RetainedSourceGenesis, owned.source_genesis.verify())?;
        }
        let artifact = self.public_genesis.as_ref().ok_or_else(custody_error)?;
        if artifact.path != owned.public_genesis.path
            || artifact.byte_length != owned.public_genesis.metadata.len()
            || artifact.sha256 != owned.public_genesis.digest.iter().map(|b| format!("{b:02x}")).collect::<String>()
            || owned.public_genesis.metadata.mode() & 0o222 != 0
            || owned.public_genesis.digest != owned.source_genesis.digest {
            return Err(custody_error());
        }
        // Recheck both known ancestors after public-file reads; no ledger walk.
        owned.root.verify(&self.dir)?;
        owned.ledger.verify(&self.dir.join("ledger"))
    }
    fn verify_retained_file_pins(&self) -> std::io::Result<()> {
        let launch = self.original_launch.as_ref().ok_or_else(custody_error)?;
        let owned = self.owned_custody.as_ref().ok_or_else(custody_error)?;
        launch.verify_file_pins()?;
        retained_file_pin_cost!(RetainedPublicGenesis, owned.public_genesis.verify())?;
        retained_file_pin_cost!(RetainedSourceGenesis, owned.source_genesis.verify())?;
        Ok(())
    }
    pub fn start_closed_owned_run(
        mint: &str,
        authority: &str,
        readiness: impl FnMut(&str) -> bool,
    ) -> std::io::Result<ClosedOwnedRun> {
        Self::start_closed_owned_run_with_slot_profile(mint, authority,
            ValidatorSlotProfile::Eight, readiness)
    }
    /// New FP-005 incarnation only; retained restart keeps this fixed selection.
    /// This constructor changes genesis and does not grant source admission.
    pub fn start_fp005_closed_owned_run_profile64(
        mint: &str,
        authority: &str,
        readiness: impl FnMut(&str) -> bool,
    ) -> std::io::Result<ClosedOwnedRun> {
        Self::start_closed_owned_run_with_slot_profile(mint, authority,
            ValidatorSlotProfile::Fp005SixtyFour, readiness)
    }
    fn start_closed_owned_run_with_slot_profile(
        mint: &str,
        authority: &str,
        slot_profile: ValidatorSlotProfile,
        readiness: impl FnMut(&str) -> bool,
    ) -> std::io::Result<ClosedOwnedRun> {
        let mut process = Self::start_launcher_with_slot_profile(mint, authority,
            LedgerHistoryProfile::OwnedRun, ValidatorOwnership::ClosedOwnedRun,
            slot_profile, readiness);
        process.closed_cleanup = true;
        process.original_root.verify(&process.dir)?;
        let root = process.original_root;
        let ledger = DirectoryIdentity::capture(&process.dir.join("ledger"))?;
        // Capture FIRST once, before any stop. Restart never recopies genesis.
        let source_genesis = PublicFilePin::capture(&process.dir.join("ledger/genesis.bin"))?;
        let artifact_path = process.public_genesis()?.path.clone();
        let public_genesis = PublicFilePin::capture(&artifact_path)?;
        source_genesis.verify()?;
        root.verify(&process.dir)?;
        ledger.verify(&process.dir.join("ledger"))?;
        process.owned_custody = Some(OwnedRunCustody {
            root, ledger, public_genesis, source_genesis,
            expected_child_pid: process.child.id(), closure: OwnedClosure::Running,
        });
        process.verify_retained_custody()?;
        Ok(ClosedOwnedRun { process, incarnation: std::sync::Arc::new(OwnedIncarnation),
            context_rejections: OwnedContextRejections::default(), held_read_pair: None,
            #[cfg(any(test, feature = "fp005-custody-controls"))] custody_binding_checks: 0 })
    }
}
impl ClosedOwnedRun {
    /// Retry bounded closure of the same retained probe handles. Observations
    /// and restart remain refused until terminal custody is actually proved.
    pub fn close_observer_probes(&mut self) -> std::io::Result<()> {
        self.process.close_observer_probes()
    }
    pub fn url(&self) -> &str { &self.process.url }
    pub fn directory(&self) -> &Path { &self.process.dir }
    pub fn child_pid(&self) -> u32 { self.process.child.id() }
    /// Configure a public actor from this SAME retained native owner's closed
    /// directories. This creates no process, lease or cleanup owner.
    #[cfg(target_os="linux")]
    pub fn configure_public_actor_environment(&self, command: &mut Command) -> std::io::Result<()> {
        self.process.verify_retained_custody()?;
        configure_closed_environment(command, &self.process.dir, None);
        self.process.verify_retained_custody()
    }
    pub fn public_genesis(&self) -> std::io::Result<&PublicGenesisArtifact> {
        self.process.verify_retained_custody()?;
        self.process.public_genesis.as_ref().ok_or_else(custody_error)
    }
    /// Read only the actual launcher's retained FIRST public bytes. This is
    /// data for the native genesis decoder, not a history/current admission.
    pub fn public_genesis_bytes(&self) -> std::io::Result<Vec<u8>> {
        self.process.verify_retained_custody()?;
        let pin=&self.process.owned_custody.as_ref().ok_or_else(custody_error)?.public_genesis;
        let bytes=pin.read_verified_bounded(PUBLIC_GENESIS_LIMIT)?;
        self.process.verify_retained_custody()?;
        Ok(bytes)
    }
    /// Read only this holder's actual terminal Child and cached registered
    /// group receipt. A retired numeric group is never queried again. This
    /// result grants no history/current admission or successor authority.
    pub(crate) fn retained_native_stopped(&mut self) -> std::io::Result<bool> {
        let owned=self.process.owned_custody.as_ref().ok_or_else(custody_error)?;
        let expected=owned.expected_child_pid;
        if expected<=1 || self.process.child.id()!=expected {return Err(custody_error());}
        match (owned.closure,self.process.validator_group) {
            (OwnedClosure::Running,RegisteredValidatorGroup::Running {pid}) if pid==expected=>{
                if let Some(status)=self.process.child.try_wait()? {
                    let _=std::io::Write::write_fmt(&mut std::io::stderr().lock(),format_args!("{}\n",retained_native_exit_refusal(status)));
                    return Err(custody_error());
                }
                Ok(false)
            },
            (OwnedClosure::Reaped(actual),RegisteredValidatorGroup::Reaped {pid,status}) if pid==expected && actual==status=>{
                if self.process.child.try_wait()?!=Some(status) || self.process.child.wait()?!=status
                    || !self.process.closed_commands.as_ref().is_some_and(|owner|
                        !owner.poisoned && owner.observer_probes.is_empty()) {return Err(custody_error());}
                Ok(true)
            },
            _=>Err(custody_error()),
        }
    }
    pub fn stop_retained(&mut self) -> std::io::Result<()> {
        self.process.close_observer_probes()?;
        // UNKNOWN is retryable only after the SAME actual Child is terminal.
        // A live UNKNOWN owner retains the old refusal before any signal.
        if matches!(self.process.owned_custody.as_ref().ok_or_else(custody_error)?.closure, OwnedClosure::Unknown)
            && self.process.child.try_wait()?.is_none() { return Err(custody_error()); }
        self.process.verify_retained_custody_mode(true, true)?;
        self.cleanup_failed_successor()
    }
    fn cleanup_failed_successor(&mut self) -> std::io::Result<()> {
        let owned = self.process.owned_custody.as_mut().ok_or_else(custody_error)?;
        let expected_pid = owned.expected_child_pid;
        owned.closure = OwnedClosure::Unknown;
        let status = self.process.close_registered_group(expected_pid)?;
        self.process.owned_custody.as_mut().unwrap().closure = OwnedClosure::Reaped(status);
        Ok(())
    }
    pub fn restart_retained(
        &mut self,
        mut readiness: impl FnMut(&str) -> bool,
    ) -> std::io::Result<()> {
        self.process.verify_retained_custody()?;
        let expected = match self.process.owned_custody.as_ref().unwrap().closure {
            OwnedClosure::Reaped(status) => status,
            _ => return Err(custody_error()),
        };
        if self.process.child.try_wait()? != Some(expected)
            || self.process.child.wait()? != expected { return Err(custody_error()); }
        // Mutation starts only after the exact original Child has been reaped.
        self.process.verify_retained_custody()?;
        let launch = self.process.original_launch.as_ref().unwrap();
        let mut command = launch.command(ValidatorLaunchMode::OwnedRestart);
        let log = launch.log.open_append()?;
        command.stdout(Stdio::from(log.try_clone()?)).stderr(Stdio::from(log));
        launch.executable.verify()?;
        launch.log.verify()?;
        let child = command.spawn()?;
        let pid = child.id();
        self.process.child = child;
        self.process.validator_group = RegisteredValidatorGroup::Unregistered;
        self.incarnation = std::sync::Arc::new(OwnedIncarnation);
        let owned = self.process.owned_custody.as_mut().unwrap();
        owned.expected_child_pid = pid;
        owned.closure = OwnedClosure::Running;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.process.register_held_validator_group()?;
            let started = Instant::now();
            loop {
                self.process.verify_retained_custody()?;
                if self.process.child.try_wait()?.is_some() { return Err(custody_error()); }
                if readiness(&self.process.url) {
                    self.process.closed_socket_census()?;
                    self.process.verify_retained_custody()?;
                    return Ok(());
                }
                if started.elapsed() >= OWNED_READY_LIMIT {
                    return Err(std::io::Error::new(std::io::ErrorKind::TimedOut,
                        "retained validator readiness timeout"));
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        })).unwrap_or_else(|_| Err(custody_error()));
        if let Err(error) = result {
            self.cleanup_failed_successor()?;
            return Err(error);
        }
        Ok(())
    }
}

struct Scratch(Option<PathBuf>);
impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(dir) = &self.0 {
            let _ = fs::remove_dir_all(dir);
        }
    }
}
fn validate_inputs(mint: &str, authority: &str, elf: &Path) -> Result<(), String> {
    mint.parse::<Pubkey>()
        .map_err(|_| "invalid mint public ID")?;
    authority
        .parse::<Pubkey>()
        .map_err(|_| "invalid authority public ID")?;
    let before = fs::symlink_metadata(elf).map_err(|_| "missing public ELF")?;
    if !before.is_file() { return Err("expected regular public ELF".into()); }
    #[cfg(test)] first_open_tests::before("elf", elf);
    let mut file = fs::OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(elf)
        .map_err(|_| "missing public ELF")?;
    #[cfg(test)] first_open_tests::opened("elf", elf);
    if !stable_file(&before, &file.metadata().map_err(|_| "unreadable public ELF")?) {
        return Err("changed public ELF before read".into());
    }
    let mut header = [0u8; 64];
    file.read_exact(&mut header).map_err(|_| "short public ELF")?;
    let after = fs::symlink_metadata(elf).map_err(|_| "missing public ELF")?;
    if !after.is_file() || !stable_file(&before, &after)
        || !stable_file(&before, &file.metadata().map_err(|_| "unreadable public ELF")?) {
        return Err("changed public ELF during read".into());
    }
    if &header[..7] != b"\x7fELF\x02\x01\x01"
        || u16::from_le_bytes(header[18..20].try_into().unwrap()) != 263
    {
        return Err("expected ELF64 little-endian SBF artifact".into());
    }
    Ok(())
}
// Only these two own scratch logs may be read. Diagnostics never retain raw lines.
const STARTUP_LOG_LIMIT: usize = 64 * 1024;
#[derive(Clone, Copy, PartialEq, Eq)]
enum StartupCategory {
    ThreadCreationResource,
    ThreadPoolBuild,
    ResourceUnavailable,
    DiskFull,
    FileLimit,
    AddressInUse,
    LedgerLock,
    Panic,
    UnknownError,
    Unknown,
}
impl StartupCategory {
    fn label(self) -> &'static str {
        match self {
            Self::ThreadCreationResource => "thread_creation_resource",
            Self::ThreadPoolBuild => "thread_pool_build",
            Self::ResourceUnavailable => "resource_unavailable",
            Self::DiskFull => "disk_full",
            Self::FileLimit => "file_limit",
            Self::AddressInUse => "address_in_use",
            Self::LedgerLock => "ledger_lock",
            Self::Panic => "panic",
            Self::UnknownError => "unknown_error",
            Self::Unknown => "unknown",
        }
    }
    fn classify(bytes: &[u8]) -> Self {
        let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
        let resource =
            text.contains("resource temporarily unavailable") || text.contains("wouldblock");
        let thread = text.contains("threadpoolbuilderror")
            || text.contains("failed to spawn thread")
            || text.contains("failed to create thread");
        if thread && resource {
            Self::ThreadCreationResource
        } else if thread {
            Self::ThreadPoolBuild
        } else if text.contains("no space left on device") {
            Self::DiskFull
        } else if text.contains("too many open files") {
            Self::FileLimit
        } else if text.contains("address already in use") {
            Self::AddressInUse
        } else if text.contains("ledger lock") || text.contains("lock held by another process") {
            Self::LedgerLock
        } else if resource {
            Self::ResourceUnavailable
        } else if text.contains("panicked") {
            Self::Panic
        } else if text.contains("error") {
            Self::UnknownError
        } else {
            Self::Unknown
        }
    }
}
fn startup_error_category(dir: &Path) -> String {
    use std::io::Read;
    let mut counts = [0usize; 2];
    let mut truncated = 0;
    let mut unreadable = 0;
    let mut categories = Vec::new();
    let mut socket_stages = Vec::new();
    let mut gossip_ports = Vec::new();
    for (index, name) in ["node-process.log", "ledger/validator.log"]
        .iter()
        .enumerate()
    {
        let mut bytes = Vec::new();
        let read = (|| -> std::io::Result<()> {
            let root = dir.canonicalize()?;
            let path = dir.join(name).canonicalize()?;
            if !path.starts_with(&root) {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            let before = fs::symlink_metadata(&path)?;
            if !before.is_file() {
                return Err(std::io::ErrorKind::InvalidInput.into());
            }
            #[cfg(test)] first_open_tests::before("log", &path);
            let mut file = fs::OpenOptions::new().read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&path)?;
            #[cfg(test)] first_open_tests::opened("log", &path);
            let meta = file.metadata()?;
            if !meta.is_file() || !same_file(&before, &meta) {
                return Err(std::io::ErrorKind::InvalidInput.into());
            }
            if meta.len() > STARTUP_LOG_LIMIT as u64 {
                truncated += 1;
            }
            file.seek(SeekFrom::Start(
                meta.len().saturating_sub(STARTUP_LOG_LIMIT as u64),
            ))?;
            (&mut file).take(STARTUP_LOG_LIMIT as u64)
                .read_to_end(&mut bytes)?;
            let after = fs::symlink_metadata(&path)?;
            if !after.is_file() || !same_file(&before, &after)
                || !same_file(&before, &file.metadata()?) {
                return Err(std::io::ErrorKind::InvalidInput.into());
            }
            Ok(())
        })();
        if read.is_err() {
            unreadable += 1;
            continue;
        }
        counts[index] = bytes.len();
        let category = StartupCategory::classify(&bytes);
        if category == StartupCategory::AddressInUse {
            // Fixed source/function markers from the pinned executable only.
            // A marker identifies a reported stage, never a foreign owner.
            let text = String::from_utf8_lossy(&bytes);
            for suffix in text.split("gossip_addr bind_to port ").skip(1) {
                if let Some((number, _)) = suffix.split_once(':') {
                    if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
                        if let Ok(port) = number.parse::<u16>() {
                            if !gossip_ports.contains(&port) {
                                gossip_ports.push(port);
                            }
                        }
                    }
                }
            }
            let stage = if text.contains("gossip_addr bind_to") {
                "gossip_bind"
            } else if text.contains("net-utils/src/sockets.rs") {
                "net_utils_sockets"
            } else if text.contains("gossip/src/node.rs") {
                "gossip_node"
            } else {
                "unknown"
            };
            if !socket_stages.contains(&stage) {
                socket_stages.push(stage);
            }
        }
        if category != StartupCategory::Unknown && !categories.contains(&category) {
            categories.push(category);
        }
    }
    if categories.is_empty() {
        categories.push(StartupCategory::Unknown);
    }
    let mut diagnostic = format!(
        "process_bytes={} validator_bytes={} truncated={truncated} unreadable={unreadable} categories={}",
        counts[0], counts[1], categories.iter().map(|c| c.label()).collect::<Vec<_>>().join(",")
    );
    if !socket_stages.is_empty() {
        diagnostic.push_str(&format!(" socket_stage={}", socket_stages.join(",")));
    }
    if !gossip_ports.is_empty() {
        diagnostic.push_str(&format!(
            " gossip_port={}",
            gossip_ports
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    diagnostic
}

#[cfg(test)]
mod retained_native_leaf_diagnostic_controls {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    #[test]
    fn retained_unexpected_child_exit_keeps_same_refusal_and_cached_close() {
        // Existing synthetic holder only; no validator, RPC or new issuer.
        let mut run=super::retained_owned_run_tests::fake_owned();
        let pid=run.child_pid();
        run.process.child.kill().unwrap();
        let status=run.process.child.wait().unwrap();
        let queries=run.process.group_queries;
        let error=run.retained_native_stopped().unwrap_err();
        assert_eq!(error.kind(),std::io::ErrorKind::InvalidData);
        assert_eq!(run.process.group_queries,queries,"DIAGNOSTIC_MUST_NOT_QUERY_REGISTERED_GROUP");
        run.stop_retained().unwrap();
        let receipt=run.closed_group_receipt_for_test().unwrap();
        assert_eq!(receipt.0,pid);assert_eq!(receipt.1,status);
        assert!(run.retained_native_stopped().unwrap());
        println!("FP005_RETAINED_NATIVE_DIAGNOSTIC_CONTROL REFUSAL_KIND=InvalidData SAME_PID=true SAME_STATUS=true CLOSED=true");
    }

    #[test]
    fn retained_exit_diagnostic_uses_only_closed_status_fields() {
        assert_eq!(retained_native_exit_refusal(std::process::ExitStatus::from_raw(7<<8)),
            "FP005_RETAINED_NATIVE_REFUSAL stage=unexpected-exit code=Some(7) signal=None");
        assert_eq!(retained_native_exit_refusal(std::process::ExitStatus::from_raw(9)),
            "FP005_RETAINED_NATIVE_REFUSAL stage=unexpected-exit code=None signal=Some(9)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_genesis_rejects_symlinks_nonregular_and_oversize_sources() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!(
            "fp003-public-genesis-bounds-{}",
            std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        let _scratch = Scratch(Some(dir.clone()));
        fs::create_dir(dir.join("ledger")).unwrap();
        let source = dir.join("ledger/genesis.bin");
        fs::create_dir(&source).unwrap();
        assert!(copy_public_genesis(&dir).is_err());
        fs::remove_dir(&source).unwrap();
        fs::write(
            dir.join("public-synthetic.bin"),
            b"synthetic public genesis",
        )
        .unwrap();
        symlink(dir.join("public-synthetic.bin"), &source).unwrap();
        assert!(copy_public_genesis(&dir).is_err());
        fs::remove_file(&source).unwrap();
        let file = fs::File::create(&source).unwrap();
        file.set_len(PUBLIC_GENESIS_LIMIT + 1).unwrap();
        assert!(copy_public_genesis(&dir).is_err());
        fs::remove_file(&source).unwrap();
        fs::write(&source, []).unwrap();
        assert!(copy_public_genesis(&dir).is_err());
        fs::remove_file(&source).unwrap();
        fs::remove_dir(dir.join("ledger")).unwrap();
        fs::create_dir(dir.join("public-synthetic-ledger")).unwrap();
        symlink(dir.join("public-synthetic-ledger"), dir.join("ledger")).unwrap();
        assert!(copy_public_genesis(&dir).is_err());
    }
    #[test]
    fn public_genesis_copy_is_exclusive_readonly_and_source_independent() {
        let dir =
            std::env::temp_dir().join(format!("fp003-public-genesis-copy-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let _scratch = Scratch(Some(dir.clone()));
        fs::create_dir(dir.join("ledger")).unwrap();
        let bytes = b"synthetic public genesis";
        fs::write(dir.join("ledger/genesis.bin"), bytes).unwrap();
        let artifact = copy_public_genesis(&dir).unwrap();
        assert!(artifact.path.is_absolute());
        assert_eq!(artifact.byte_length, bytes.len() as u64);
        assert_eq!(fs::read(&artifact.path).unwrap(), bytes);
        assert!(fs::metadata(&artifact.path)
            .unwrap()
            .permissions()
            .readonly());
        fs::write(
            dir.join("ledger/genesis.bin"),
            b"different synthetic genesis",
        )
        .unwrap();
        assert_eq!(fs::read(&artifact.path).unwrap(), bytes);
        assert!(
            copy_public_genesis(&dir).is_err(),
            "exclusive output cannot overwrite the original"
        );
    }
    #[test]
    fn startup_error_uses_owned_validator_log_when_stdio_is_empty() {
        let dir = std::env::temp_dir().join(format!("fp003-log-{}", std::process::id()));
        fs::create_dir_all(dir.join("ledger")).unwrap();
        fs::write(dir.join("node-process.log"), "").unwrap();
        fs::write(
            dir.join("ledger/validator.log"),
            "ERROR: Resource temporarily unavailable\n",
        )
        .unwrap();
        let category = startup_error_category(&dir);
        fs::remove_dir_all(dir).unwrap();
        assert!(category.contains("categories=resource_unavailable"));
        assert!(!category.contains("Resource temporarily unavailable"));
    }
    #[test]
    fn startup_diagnostics_never_return_raw_payload() {
        let dir =
            std::env::temp_dir().join(format!("fp002-private-log-control-{}", std::process::id()));
        fs::create_dir_all(dir.join("ledger")).unwrap();
        fs::write(dir.join("node-process.log"), "").unwrap();
        fs::write(
            dir.join("ledger/validator.log"),
            "ERROR: PRIVATE_SYNTHETIC_SENTINEL",
        )
        .unwrap();
        let diagnostic = startup_error_category(&dir);
        fs::remove_dir_all(dir).unwrap();
        assert!(!diagnostic.contains("PRIVATE_SYNTHETIC_SENTINEL"));
        assert!(diagnostic.contains("categories=unknown_error"));
    }
    #[test]
    fn localhost_accepts_pinned_sbpf_and_rejects_host_elf_machine() {
        let path = std::env::temp_dir().join(format!("fp003-machine-{}.so", std::process::id()));
        let mut header = [0u8; 64];
        header[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        header[18..20].copy_from_slice(&263u16.to_le_bytes());
        fs::write(&path, header).unwrap();
        let good = validate_inputs(
            "11111111111111111111111111111111",
            "11111111111111111111111111111111",
            &path,
        );
        header[18..20].copy_from_slice(&62u16.to_le_bytes());
        fs::write(&path, header).unwrap();
        let bad = validate_inputs(
            "11111111111111111111111111111111",
            "11111111111111111111111111111111",
            &path,
        );
        fs::remove_file(path).unwrap();
        assert!(good.is_ok());
        assert!(bad.is_err());
    }
    #[test]
    fn localhost_rejects_bad_public_ids_before_artifact_or_process() {
        assert!(validate_inputs("bad", "bad", Path::new("absent-public.so")).is_err());
    }
    #[test]
    fn localhost_rejects_non_elf_before_process() {
        let path = std::env::temp_dir().join(format!("fp003-public-{}.so", std::process::id()));
        std::fs::write(&path, b"not an ELF").unwrap();
        let result = validate_inputs(
            "11111111111111111111111111111111",
            "11111111111111111111111111111111",
            &path,
        );
        std::fs::remove_file(path).unwrap();
        assert!(result.is_err());
    }
}

#[cfg(test)]
mod startup_diagnostic_tests {
    use super::*;
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "fp002-startup-control-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&dir).unwrap();
            fs::create_dir(dir.join("ledger")).unwrap();
            Self(dir)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn late_resource_log_categories_are_sanitized_without_asserting_cause() {
        let scratch = Scratch::new();
        let process = "PRIVATE_SYNTHETIC_PROCESS_PATH_URL";
        fs::write(scratch.0.join("node-process.log"), process).unwrap();
        for (report, expected) in [
            ("No space left on device", "disk_full"),
            ("Too many open files", "file_limit"),
            ("thread 'synthetic' panicked", "panic"),
            ("Resource temporarily unavailable", "resource_unavailable"),
            ("Error: synthetic", "unknown_error"),
            ("synthetic banner", "unknown"),
        ] {
            let payload = format!("{report} PRIVATE_SYNTHETIC_VALIDATOR_PATH_URL_ACCOUNT");
            fs::write(scratch.0.join("ledger/validator.log"), &payload).unwrap();
            let diagnostic = startup_error_category(&scratch.0);
            assert_eq!(diagnostic, format!(
                "process_bytes={} validator_bytes={} truncated=0 unreadable=0 categories={expected}",
                process.len(), payload.len()), "LATE_LOG_REPORTED_CATEGORY_ONLY");
            for private in ["PRIVATE", "SYNTHETIC", "PATH", "URL", "ACCOUNT"] {
                assert!(!diagnostic.contains(private), "LATE_LOG_PRIVATE_PAYLOAD_FORBIDDEN");
            }
            assert!(!diagnostic.contains("cause="), "LATE_LOG_CATEGORY_IS_NOT_CAUSE");
            assert!(diagnostic.len() <= 224, "LATE_LOG_METADATA_FIXED_BOUND");
        }
    }

    #[test]
    fn gossip_port_diagnostic_accepts_only_checked_fixed_marker() {
        let scratch = Scratch::new();
        fs::write(scratch.0.join("node-process.log"), "").unwrap();
        for (marker, expected) in [
            ("gossip_addr bind_to port 8000:", " gossip_port=8000"),
            ("gossip_addr bind_to port 65536:", ""),
            (
                "gossip_addr bind_to port 8000PRIVATE_SYNTHETIC_SENTINEL:",
                "",
            ),
            ("untrusted port 8000:", ""),
        ] {
            fs::write(
                scratch.0.join("ledger/validator.log"),
                format!("{marker} Address already in use PRIVATE_SYNTHETIC_SENTINEL"),
            )
            .unwrap();
            let diagnostic = startup_error_category(&scratch.0);
            assert_eq!(diagnostic.contains(" gossip_port="), !expected.is_empty());
            assert!(diagnostic.ends_with(expected));
            assert!(!diagnostic.contains("PRIVATE_SYNTHETIC_SENTINEL"));
        }
    }
    #[test]
    fn address_in_use_reports_only_vetted_socket_stage() {
        let scratch = Scratch::new();
        fs::write(scratch.0.join("node-process.log"), "").unwrap();
        fs::write(scratch.0.join("ledger/validator.log"),
            "thread 'synthetic' panicked at net-utils/src/sockets.rs:1: gossip_addr bind_to port 1234: Address already in use PRIVATE_SYNTHETIC_SENTINEL").unwrap();
        let diagnostic = startup_error_category(&scratch.0);
        assert!(
            diagnostic.ends_with("socket_stage=gossip_bind gossip_port=1234"),
            "{diagnostic}"
        );
        assert!(!diagnostic.contains("PRIVATE_SYNTHETIC_SENTINEL"));
    }
    #[test]
    fn validator_log_is_classified_without_raw_payload() {
        let scratch = Scratch::new();
        fs::write(scratch.0.join("node-process.log"), "startup banner").unwrap();
        fs::write(scratch.0.join("ledger/validator.log"),
            "thread 'synthetic' panicked at synthetic.rs:1: ThreadPoolBuildError { kind: IOError(Os { code: 35, kind: WouldBlock, message: \"Resource temporarily unavailable\" }) } PRIVATE_SYNTHETIC_SENTINEL").unwrap();
        assert_eq!(startup_error_category(&scratch.0),
            "process_bytes=14 validator_bytes=192 truncated=0 unreadable=0 categories=thread_creation_resource");
    }
    #[test]
    fn unknown_error_never_returns_raw_payload() {
        let scratch = Scratch::new();
        fs::write(
            scratch.0.join("node-process.log"),
            "Error: PRIVATE_SYNTHETIC_SENTINEL",
        )
        .unwrap();
        fs::write(scratch.0.join("ledger/validator.log"), "").unwrap();
        assert_eq!(
            startup_error_category(&scratch.0),
            "process_bytes=33 validator_bytes=0 truncated=0 unreadable=0 categories=unknown_error"
        );
    }
    #[test]
    fn diagnostic_reads_are_bounded_and_missing_logs_are_unknown() {
        let scratch = Scratch::new();
        assert_eq!(
            startup_error_category(&scratch.0),
            "process_bytes=0 validator_bytes=0 truncated=0 unreadable=2 categories=unknown"
        );
        let mut bytes = vec![b'x'; STARTUP_LOG_LIMIT];
        bytes.extend_from_slice(b"Error: PRIVATE_SYNTHETIC_SENTINEL");
        fs::write(scratch.0.join("node-process.log"), bytes).unwrap();
        assert_eq!(
            startup_error_category(&scratch.0),
            "process_bytes=65536 validator_bytes=0 truncated=1 unreadable=1 categories=unknown_error"
        );
    }
}

#[cfg(test)]
mod controlled_history_tests {
    use super::*;
    use std::ffi::OsString;

    fn configured_args(profile: LedgerHistoryProfile) -> Vec<OsString> {
        let mut command = Command::new("synthetic-validator-not-executed");
        configure_validator_args(
            &mut command,
            18899,
            "synthetic-public-mint",
            "http://127.0.0.1:18899/",
            Path::new("/synthetic-owned-run/public-config.yml"),
            Path::new("/synthetic-owned-run"),
            Path::new("/synthetic-public/flashpoint_market.so"),
            "synthetic-public-authority",
            profile,
            ValidatorLaunchMode::FreshReset,
        );
        command.get_args().map(OsString::from).collect()
    }

    fn original_cli_args() -> Vec<OsString> {
        [
            "--quiet",
            "--reset",
            "--bind-address",
            "127.0.0.1",
            "--rpc-port",
            "18899",
            "--faucet-port",
            "0",
            "--gossip-port",
            "0",
            "--ticks-per-slot",
            "8",
            "--mint",
            "synthetic-public-mint",
            "--url",
            "http://127.0.0.1:18899/",
            "--config",
            "/synthetic-owned-run/public-config.yml",
            "--ledger",
            "/synthetic-owned-run/ledger",
            "--upgradeable-program",
        ]
        .into_iter()
        .map(OsString::from)
        .chain([
            OsString::from(market_client::ID.to_string()),
            OsString::from("/synthetic-public/flashpoint_market.so"),
            OsString::from("synthetic-public-authority"),
        ])
        .collect()
    }

    #[test]
    fn cli_default_history_preserves_complete_production_argv() {
        assert_eq!(
            LedgerHistoryProfile::default(),
            LedgerHistoryProfile::CliDefault
        );
        let actual = configured_args(LedgerHistoryProfile::default());
        assert_eq!(actual, original_cli_args());
        assert!(!actual
            .iter()
            .any(|arg| arg.as_os_str() == std::ffi::OsStr::new("--limit-ledger-size")));
    }

    #[test]
    fn owned_run_history_adds_one_literal_pair_and_preserves_other_args() {
        let actual = configured_args(LedgerHistoryProfile::OwnedRun);
        assert_eq!(
            actual
                .iter()
                .filter(|arg| arg.as_os_str() == std::ffi::OsStr::new("--limit-ledger-size"))
                .count(),
            1
        );
        let mut expected = original_cli_args();
        expected.extend([
            OsString::from("--limit-ledger-size"),
            OsString::from("18446744073709551615"),
        ]);
        assert_eq!(actual, expected);
    }
}

#[cfg(test)]
mod retained_owned_run_tests {
    #[cfg(target_os="linux")]
    #[test]
    fn linux_public_actor_environment_uses_same_owner_and_refuses_replaced_home() {
        let run=fake_owned();
        let root=run.directory().to_path_buf();
        let mut command=std::process::Command::new("/usr/bin/false");
        command.env("SYNTHETIC_UNADMITTED_SETTING","must-be-cleared");
        run.configure_public_actor_environment(&mut command).unwrap();
        let env=command.get_envs().map(|(k,v)|(k.to_string_lossy().into_owned(),v.unwrap().to_string_lossy().into_owned()))
            .collect::<std::collections::BTreeMap<_,_>>();
        assert_eq!(env.len(),6);
        assert_eq!(env.get("HOME"),Some(&root.join("public-home").to_string_lossy().into_owned()));
        assert_eq!(env.get("TMPDIR"),Some(&root.join("public-tmp").to_string_lossy().into_owned()));
        assert_eq!(env.get("PATH").map(String::as_str),Some("/usr/bin:/bin:/usr/sbin:/sbin"));
        assert_eq!(env.get("TZ").map(String::as_str),Some("UTC"));
        let first=root.join("first-public-home");
        std::fs::rename(root.join("public-home"),&first).unwrap();
        std::fs::create_dir(root.join("public-home")).unwrap();
        let refused=run.configure_public_actor_environment(&mut command).is_err();
        // Restore only this synthetic owner's exact directory before cleanup.
        std::fs::remove_dir(root.join("public-home")).unwrap();
        std::fs::rename(first,root.join("public-home")).unwrap();
        assert!(refused,"replacement cannot become the retained environment");
    }
    #[cfg(target_os="linux")]
    #[test]
    fn linux_validator_cap_mismatch_refuses() {
        let (path,length,sha)=super::LINUX_INSTALLED_VALIDATOR;
        let path=std::path::Path::new(path);
        let actual=super::PublicFilePin::capture_bounded(path,length).expect("qualified installed validator");
        assert_eq!(actual.metadata.len(),length);
        assert_eq!(crate::replay::hex_digest(actual.digest),sha);
        let pin=super::PublicExecutablePin::capture(path).expect("LINUX_VALIDATOR_POSITIVE_ADMISSION_REQUIRED");
        pin.verify().expect("same installed pin requalified");
        let root=std::env::temp_dir().join(format!("fp053-validator-cap-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        let results=(||->std::io::Result<Vec<bool>> {
            use std::os::unix::fs::OpenOptionsExt;
            let mut results=Vec::new();
            // Same length at any other path keeps the default 64 MiB cap.
            for (i,size) in [super::PUBLIC_VALIDATOR_BINARY_LIMIT+1,length].into_iter().enumerate() {
                let path=root.join(format!("unadmitted-{i}"));
                let file=std::fs::OpenOptions::new().write(true).create_new(true).mode(0o700).open(&path)?;
                file.set_len(size)?;drop(file);
                results.push(super::PublicExecutablePin::capture(&path).is_err());
            }Ok(results)
        })();
        std::fs::remove_dir_all(&root).expect("only own synthetic cap fixtures retired");
        assert_eq!(results.unwrap(),vec![true,true],"default cap and exact installed-path exception retained");
    }
    use super::*;
    use std::ffi::{OsStr, OsString};
    use std::os::unix::fs::symlink;

    // Synthetic private fixture only; no public constructor can wrap this Child.
    pub(super) fn fake_owned() -> ClosedOwnedRun {
        fake_owned_with_public_data(None)
    }
    pub(super) fn fake_owned_with_public_data(data: Option<(&[u8], &[u8], u16)>) -> ClosedOwnedRun {
        // Parallel tests may read the same clock value; the counter keeps each root distinct.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!("fp005-owned-control-{}-{}-{}",
            std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        fs::create_dir(root.join("ledger")).unwrap();
        fs::create_dir(root.join("public-home")).unwrap();
        fs::create_dir(root.join("public-tmp")).unwrap();
        fs::write(root.join("ledger/genesis.bin"), data.map_or(b"synthetic public genesis".as_slice(), |(genesis, _, _)| genesis)).unwrap();
        fs::write(root.join("public-config.yml"), b"synthetic public config").unwrap();
        fs::write(root.join(local_runtime().adapter), b"synthetic public adapter").unwrap();
        fs::write(root.join("flashpoint_market.so"), data.map_or(b"synthetic public ELF pin".as_slice(), |(_, elf, _)| elf)).unwrap();
        fs::write(root.join("node-process.log"), []).unwrap();
        let public_genesis = copy_public_genesis(&root).unwrap();
        let executable = root.join("synthetic-validator");
        fs::write(&executable, b"#!/bin/sh\nprintf 'synthetic successor\\n'\nexec /bin/sleep 60\n").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let alias = root.join("validator-alias");
        symlink(&executable, &alias).unwrap();
        let mut launch = LaunchRecord {
            environment: ClosedEnvironment::capture(&root).unwrap(),
            port: data.map_or(18899, |(_, _, port)| port), mint: "synthetic-public-mint".into(),
            authority: "synthetic-public-authority".into(),
            url: format!("http://127.0.0.1:{}/", data.map_or(18899, |(_, _, port)| port)), root: root.clone(),
            history: LedgerHistoryProfile::OwnedRun,
            slot_profile: ValidatorSlotProfile::Eight, args: Vec::new(),
            config: PublicFilePin::capture(&root.join("public-config.yml")).unwrap(),
            elf: PublicFilePin::capture(&root.join("flashpoint_market.so")).unwrap(),
            adapter: PublicFilePin::capture(&root.join(local_runtime().adapter)).unwrap(),
            executable: PublicExecutablePin::capture(&alias).unwrap(),
            log: OwnedLogPin::capture(&root.join("node-process.log"),
                &fs::File::open(root.join("node-process.log")).unwrap()).unwrap(),
        };
        launch.args = launch.command(ValidatorLaunchMode::FreshReset)
            .get_args().map(OsString::from).collect();
        // No validator, RPC, network, shell interpolation or private ledger reads.
        let child = Command::new("/bin/sleep").arg("60").process_group(0).spawn().unwrap();
        let owned = OwnedRunCustody {
            root: DirectoryIdentity::capture(&root).unwrap(),
            ledger: DirectoryIdentity::capture(&root.join("ledger")).unwrap(),
            public_genesis: PublicFilePin::capture(&public_genesis.path).unwrap(),
            source_genesis: PublicFilePin::capture(&root.join("ledger/genesis.bin")).unwrap(),
            expected_child_pid: child.id(), closure: OwnedClosure::Running,
        };
        let original_root = DirectoryIdentity::capture(&root).unwrap();
        let original_child_pid = child.id();
        let process = ValidatorProcess {
            child, url: launch.url.clone(), dir: root.clone(), public_genesis: Some(public_genesis),
            original_root, original_child_pid, closed_cleanup: true,
            closed_commands: Some({
                let mut commands = ClosedCommandOwner::new(&root, false).unwrap();
                let mut terminal = Command::new("/usr/bin/true");
                commands.execute(&mut terminal, None, CLOSED_PRELAUNCH_OUTPUT_LIMIT,
                    CLOSED_PRELAUNCH_TIMEOUT).unwrap();
                commands
            }),
            original_launch: Some(launch), owned_custody: Some(owned),
            validator_group: RegisteredValidatorGroup::Unregistered,
            group_queries: 0,
        };
        let mut run = ClosedOwnedRun { process, incarnation: std::sync::Arc::new(OwnedIncarnation),
            context_rejections: OwnedContextRejections::default(), held_read_pair: None,
            #[cfg(any(test, feature = "fp005-custody-controls"))] custody_binding_checks: 0 };
        run.process.register_held_validator_group().unwrap();
        run.process.verify_retained_custody().unwrap();
        run
    }
    #[test]
    fn owned_early_refusal_keeps_v2_problem_code_and_legacy_bytes() {
        use crate::api::{CacheContext, LocalApi, OwnedDemoRunSelection, ProjectionCache};
        use crate::indexer::store::IndexBinding;
        use crate::store::{SameRunOriginalHistory, Store};
        use std::io::{Read, Write};

        const ORIGIN: &str = "http://127.0.0.1:3000";
        // Existing private synthetic owner: this proves a refusal, not native admission.
        let mut owner = fake_owned();
        let root = owner.directory().to_path_buf();
        let (profile, _, _, _) = super::owned_clock_recapture_tests::local_fixture_data(
            "http://127.0.0.1:18899/",
        );
        let b = profile.bindings();
        let index = IndexBinding {
            genesis: b.genesis,
            program: b.program,
            abi_digest: b.abi_digest,
            manifest_digest: [9; 32],
        };
        let mut store = Store::open(root.join("api-control.sqlite")).unwrap();
        let mut history: Option<SameRunOriginalHistory> = None;
        let config = crate::reducer::ReducerConfig {
            source: 7, fixture: 91, archive_digest: [17; 32],
            first_seq: 2, ttl_ms: 300_000,
        };
        let event = crate::events::encode_revision(&crate::events::RevisionV1 {
            version: 1, source: 7, fixture: 91, seq: 2, action_id: 102, ts: 2000,
            clock: Some(crate::events::ClockV1 { milliseconds: 2000, running: Some(true) }),
            status_id: Some(2), confirmed: None, scoring_side: None,
            stats: crate::events::StatsEvidenceV1::Full { side1: 0, side2: 0 },
            action: crate::events::ActionV1::Connected, witness: None,
        }).unwrap();
        let effects = crate::reducer::reduce(None, &event, &config).unwrap();
        let source = crate::reducer::decode_projection(&crate::store::Projection {
            cursor: event.key,
            digest: crate::store::digest_bytes(&effects.projection),
            bytes: effects.projection,
        }, &config).unwrap();
        let cache = ProjectionCache::new(&source, None, CacheContext {
            genesis: b.genesis, program: market_client::ID.to_bytes(), slot_floor: 0,
            source_age_ms: None, stale: true,
        }).unwrap();
        let mut api = LocalApi::bind_browser("127.0.0.1:0", cache, ORIGIN).unwrap();
        let host = api.local_addr().unwrap();
        let request = |path: &str| format!(
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nOrigin: {ORIGIN}\r\n\
             Sec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\n\
             Sec-Fetch-Site: same-site\r\n\r\n"
        ).into_bytes();
        let selection = || OwnedDemoRunSelection {
            run_id: 1,
            match_id: "synthetic",
            source_digest: [9; 32],
        };
        let wallet = bs58::encode([7; 32]).into_string();
        let v1_request = request(&format!(
            "/v1/wallet-analytics/{wallet}?view=activity&period=all-time"
        ));
        let v2_request = request(&format!(
            "/v2/wallet-analytics/{wallet}?view=activity&period=all-time"
        ));
        let legacy = api.response(&v1_request);
        let mut owned_response = |api: &mut LocalApi, req: &[u8]| {
            api.response_with_owned_demo(
                req, &mut store, &mut history, &mut owner,
                &profile, &index, selection(), 0,
            )
        };
        assert_eq!(owned_response(&mut api, &v1_request), legacy);
        assert_eq!(owned_response(&mut api, &request("/health")), legacy);
        let v2 = owned_response(&mut api, &v2_request);
        drop(owned_response);

        let wire = std::str::from_utf8(&v2).unwrap();
        let (headers, body) = wire.split_once("\r\n\r\n").unwrap();
        assert!(headers.starts_with("HTTP/1.1 503 "));
        assert!(headers.contains("Content-Type: application/problem+json\r\n"));
        assert!(headers.contains("Access-Control-Allow-Origin: http://127.0.0.1:3000\r\n"));
        assert!(headers.contains("Vary: Origin"));
        assert_eq!(serde_json::from_str::<serde_json::Value>(body).unwrap(), serde_json::json!({
            "type": "about:blank", "title": "Service Unavailable",
            "status": 503, "code": "unavailable"
        }));

        let mut client = std::net::TcpStream::connect(host).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        client.write_all(&v2_request).unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        assert!(api.serve_ready_with_owned_demo(
            &mut store, &mut history, &mut owner,
            &profile, &index, selection(), 0,
        ).unwrap());
        let mut received = Vec::new();
        client.read_to_end(&mut received).unwrap();
        assert_eq!(received, v2);
        drop(client);
        drop(api);
        drop(store);
        drop(owner);
        assert!(!root.exists());
    }

    fn refused_without_killing(run: &mut ClosedOwnedRun) {
        assert!(run.stop_retained().is_err());
        assert!(run.process.child.try_wait().unwrap().is_none());
    }
    #[test]
    fn owned_restart_argv_removes_only_reset_and_preserves_retention() {
        let run = fake_owned();
        let launch = run.process.original_launch.as_ref().unwrap();
        let fresh = launch.command(ValidatorLaunchMode::FreshReset);
        let restart = launch.command(ValidatorLaunchMode::OwnedRestart);
        let f: Vec<_> = fresh.get_args().map(OsString::from).collect();
        let r: Vec<_> = restart.get_args().map(OsString::from).collect();
        assert_eq!(f.iter().filter(|a| a.as_os_str() == OsStr::new("--reset")).count(), 1);
        assert_eq!(r, f.into_iter().filter(|a| a.as_os_str() != OsStr::new("--reset")).collect::<Vec<_>>());
        assert!(!r.iter().any(|a| a.as_os_str() == OsStr::new("--reset")
            || a.as_os_str() == OsStr::new("--warp-slot")));
        assert!(r.windows(2).any(|pair| pair == [OsString::from("--limit-ledger-size"),
            OsString::from("18446744073709551615")]));
    }
    #[test]
    fn actual_owned_stop_wait_retains_first_genesis_and_exact_ledger() {
        let mut run = fake_owned();
        let pid = run.child_pid();
        let root = run.directory().to_path_buf();
        let ledger = DirectoryIdentity::capture(&root.join("ledger")).unwrap();
        let genesis = fs::read(&run.public_genesis().unwrap().path).unwrap();
        run.stop_retained().unwrap();
        assert_eq!(run.child_pid(), pid);
        assert!(run.process.child.try_wait().unwrap().is_some());
        assert!(matches!(run.process.owned_custody.as_ref().unwrap().closure, OwnedClosure::Reaped(_)));
        ledger.verify(&root.join("ledger")).unwrap();
        assert_eq!(fs::read(&run.public_genesis().unwrap().path).unwrap(), genesis);
        run.stop_retained().unwrap();
        drop(run);
        assert!(!root.exists());
    }
    #[test]
    fn live_or_unknown_closure_cannot_restart_or_invoke_readiness() {
        let mut run = fake_owned();
        assert!(run.restart_retained(|_| panic!("refused before callback")).is_err());
        assert!(run.process.child.try_wait().unwrap().is_none());
        run.process.owned_custody.as_mut().unwrap().closure = OwnedClosure::Unknown;
        assert!(run.restart_retained(|_| panic!("unknown before callback")).is_err());
        refused_without_killing(&mut run);
        run.process.owned_custody.as_mut().unwrap().closure = OwnedClosure::Running;
    }
    #[test]
    fn endpoint_history_argv_and_expected_pid_drift_refuse_before_stop() {
        let mut run = fake_owned();
        run.process.url.push_str("foreign");
        refused_without_killing(&mut run);
        run.process.url = "http://127.0.0.1:18899/".into();
        run.process.original_launch.as_mut().unwrap().history = LedgerHistoryProfile::CliDefault;
        refused_without_killing(&mut run);
        run.process.original_launch.as_mut().unwrap().history = LedgerHistoryProfile::OwnedRun;
        run.process.original_launch.as_mut().unwrap().args.push("--warp-slot".into());
        refused_without_killing(&mut run);
        run.process.original_launch.as_mut().unwrap().args.pop();
        run.process.owned_custody.as_mut().unwrap().expected_child_pid += 1;
        refused_without_killing(&mut run);
        run.process.owned_custody.as_mut().unwrap().expected_child_pid = run.process.child.id();
    }
    #[test]
    fn foreign_public_child_is_never_killed_or_admitted() {
        let mut run = fake_owned();
        let foreign = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let mut original = std::mem::replace(&mut run.process.child, foreign);
        refused_without_killing(&mut run);
        assert!(original.try_wait().unwrap().is_none());
        let mut foreign = std::mem::replace(&mut run.process.child, original);
        foreign.kill().unwrap();
        foreign.wait().unwrap();
    }
    #[test]
    fn same_bytes_new_config_inode_and_symlink_refuse_before_stop() {
        for link in [false, true] {
            let mut run = fake_owned();
            let path = run.directory().join("public-config.yml");
            let bytes = fs::read(&path).unwrap();
            let displaced = path.with_extension("original");
            fs::rename(&path, &displaced).unwrap();
            if link { symlink(&displaced, &path).unwrap(); }
            else { fs::write(&path, &bytes).unwrap(); }
            refused_without_killing(&mut run);
            fs::remove_file(&path).unwrap();
            fs::rename(&displaced, &path).unwrap();
        }
    }
    #[test]
    fn ledger_inode_replacement_and_symlink_refuse_before_stop() {
        for link in [false, true] {
            let mut run = fake_owned();
            let ledger = run.directory().join("ledger");
            let displaced = run.directory().join("original-ledger");
            fs::rename(&ledger, &displaced).unwrap();
            if link { symlink(&displaced, &ledger).unwrap(); }
            else {
                fs::create_dir(&ledger).unwrap();
                fs::write(ledger.join("genesis.bin"), b"synthetic public genesis").unwrap();
            }
            refused_without_killing(&mut run);
            if link { fs::remove_file(&ledger).unwrap(); }
            else { fs::remove_dir_all(&ledger).unwrap(); }
            fs::rename(&displaced, &ledger).unwrap();
        }
    }
    #[test]
    fn root_inode_replacement_and_symlink_refuse_before_stop() {
        for link in [false, true] {
            let mut run = fake_owned();
            let root = run.directory().to_path_buf();
            let displaced = root.with_extension("original");
            fs::rename(&root, &displaced).unwrap();
            if link { symlink(&displaced, &root).unwrap(); }
            else { fs::create_dir(&root).unwrap(); }
            refused_without_killing(&mut run);
            if link { fs::remove_file(&root).unwrap(); }
            else { fs::remove_dir(&root).unwrap(); }
            fs::rename(&displaced, &root).unwrap();
        }
    }
    #[test]
    fn public_first_elf_and_mint_authority_drift_refuse_before_mutation() {
        for name in ["public-genesis.bin", "ledger/genesis.bin", "flashpoint_market.so", local_runtime().adapter] {
            let mut run = fake_owned();
            let path = run.directory().join(name);
            let displaced = path.with_extension("original");
            fs::rename(&path, &displaced).unwrap();
            fs::write(&path, fs::read(&displaced).unwrap()).unwrap();
            refused_without_killing(&mut run);
        }
        for authority in [false, true] {
            let mut run = fake_owned();
            let launch = run.process.original_launch.as_mut().unwrap();
            if authority { launch.authority.push('x'); } else { launch.mint.push('x'); }
            refused_without_killing(&mut run);
        }
    }
    #[test]
    fn bounded_helper_refuses_foreign_pid_and_reaps_only_actual_child() {
        let mut child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let pid = child.id();
        assert!(bounded_owned_stop_wait(&mut child, pid + 1, Duration::ZERO).is_err());
        assert!(child.try_wait().unwrap().is_none());
        bounded_owned_stop_wait(&mut child, pid, Duration::from_secs(2)).unwrap();
        assert!(child.try_wait().unwrap().is_some());
    }
    #[test]
    fn failed_successor_cleanup_reaps_actual_child_and_preserves_ledger() {
        let mut run = fake_owned();
        let root = run.directory().to_path_buf();
        let log_path = root.join("node-process.log");
        fs::OpenOptions::new().append(true).open(&log_path).unwrap()
            .write_all(b"FIRST synthetic public log\n").unwrap();
        let log_identity = fs::metadata(&log_path).unwrap();
        run.stop_retained().unwrap();
        let original_pid = run.child_pid();
        let mut callbacks = 0;
        let result = run.restart_retained(|_| {
            callbacks += 1;
            let started = Instant::now();
            while !fs::read(&log_path).unwrap().windows(b"synthetic successor".len())
                .any(|bytes| bytes == b"synthetic successor") {
                assert!(started.elapsed() < Duration::from_secs(2), "synthetic stdout ready");
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("synthetic readiness failure after actual successor spawn");
        });
        assert!(result.is_err());
        assert_eq!(callbacks, 1);
        assert_ne!(run.child_pid(), original_pid);
        assert!(run.process.child.try_wait().unwrap().is_some());
        assert!(matches!(run.process.owned_custody.as_ref().unwrap().closure,
            OwnedClosure::Reaped(_)));
        run.process.verify_retained_custody().unwrap();
        assert!(root.join("ledger").is_dir());
        assert!(same_file(&log_identity, &fs::metadata(&log_path).unwrap()));
        let bytes = fs::read(&log_path).unwrap();
        assert!(bytes.starts_with(b"FIRST synthetic public log\n"));
        assert!(bytes.windows(b"synthetic successor".len())
            .any(|bytes| bytes == b"synthetic successor"));
    }
    #[test]
    fn executable_replacement_refuses_restart_without_successor_or_callback() {
        for replaced_inode in [false, true] {
            let mut run = fake_owned();
            run.stop_retained().unwrap();
            let pid = run.child_pid();
            let path = run.directory().join("synthetic-validator");
            let bytes = fs::read(&path).unwrap();
            if replaced_inode {
                fs::rename(&path, path.with_extension("first")).unwrap();
                fs::write(&path, bytes).unwrap();
            } else {
                fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
            }
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            // Old code fails safely here, before it can start a real validator.
            assert!(run.process.verify_retained_custody().is_err(),
                "EXECUTABLE_FIRST_PIN_REQUIRED");
            let mut callbacks = 0;
            assert!(run.restart_retained(|_| { callbacks += 1; true }).is_err());
            assert_eq!(callbacks, 0);
            assert_eq!(run.child_pid(), pid);
            assert!(run.process.child.try_wait().unwrap().is_some());
        }
    }
    #[test]
    fn executable_alias_replacement_refuses_before_callback() {
        let mut run = fake_owned();
        run.stop_retained().unwrap();
        let alias = run.directory().join("validator-alias");
        let foreign = run.directory().join("foreign-synthetic-validator");
        fs::write(&foreign, fs::read(run.directory().join("synthetic-validator")).unwrap()).unwrap();
        fs::set_permissions(&foreign, fs::Permissions::from_mode(0o700)).unwrap();
        fs::remove_file(&alias).unwrap();
        symlink(&foreign, &alias).unwrap();
        assert!(run.process.verify_retained_custody().is_err(),
            "EXECUTABLE_ALIAS_FIRST_REQUIRED");
        assert!(run.restart_retained(|_| panic!("alias refused before callback")).is_err());
    }
    #[test]
    fn log_fifo_refuses_promptly_without_successor_or_callback() {
        let mut run = fake_owned();
        run.stop_retained().unwrap();
        let pid = run.child_pid();
        let path = run.directory().join("node-process.log");
        fs::remove_file(&path).unwrap();
        assert!(Command::new("/usr/bin/mkfifo")
            .args(["-m", "600"]).arg(&path).status().unwrap().success());
        let started = Instant::now();
        // Old code fails this preflight; it never opens the FIFO in causal RED.
        assert!(run.process.verify_retained_custody().is_err(),
            "LOG_REGULAR_IDENTITY_REQUIRED");
        let mut callbacks = 0;
        assert!(run.restart_retained(|_| { callbacks += 1; true }).is_err());
        assert!(started.elapsed() < Duration::from_millis(500));
        assert_eq!(callbacks, 0);
        assert_eq!(run.child_pid(), pid);
        assert!(matches!(run.process.owned_custody.as_ref().unwrap().closure,
            OwnedClosure::Reaped(_)));
    }
    #[test]
    fn log_same_bytes_new_inode_and_symlink_refuse_restart() {
        for link in [false, true] {
            let mut run = fake_owned();
            run.stop_retained().unwrap();
            let path = run.directory().join("node-process.log");
            let displaced = path.with_extension("first");
            fs::rename(&path, &displaced).unwrap();
            if link { symlink(&displaced, &path).unwrap(); }
            else { fs::write(&path, fs::read(&displaced).unwrap()).unwrap(); }
            assert!(run.process.verify_retained_custody().is_err(),
                "LOG_REGULAR_IDENTITY_REQUIRED");
            assert!(run.restart_retained(|_| panic!("log refused before callback")).is_err());
        }
    }
    #[test]
    fn same_log_inode_append_remains_admitted() {
        let mut run = fake_owned();
        let path = run.directory().join("node-process.log");
        let original = fs::metadata(&path).unwrap();
        fs::OpenOptions::new().append(true).open(&path).unwrap()
            .write_all(b"FIRST synthetic public log\n").unwrap();
        run.process.verify_retained_custody().unwrap();
        run.stop_retained().unwrap();
        assert!(same_file(&original, &fs::metadata(&path).unwrap()));
        run.process.verify_retained_custody().unwrap();
    }
    #[test]
    fn owned_restart_command_uses_first_resolved_executable() {
        let run = fake_owned();
        let launch = run.process.original_launch.as_ref().unwrap();
        let expected = run.directory().join("synthetic-validator").canonicalize().unwrap();
        let command = launch.command(ValidatorLaunchMode::OwnedRestart);
        assert_eq!(command.get_program(), expected.as_os_str(),
            "EXECUTABLE_RESOLVED_COMMAND_REQUIRED");
    }
}


#[derive(Clone, Copy)]
struct ClosedEnvironment { home: DirectoryIdentity, temporary: DirectoryIdentity }
impl ClosedEnvironment {
    fn capture(root: &Path) -> std::io::Result<Self> {
        Ok(Self { home: DirectoryIdentity::capture(&root.join("public-home"))?,
            temporary: DirectoryIdentity::capture(&root.join("public-tmp"))? })
    }
    fn verify(self, root: &Path) -> std::io::Result<()> {
        self.home.verify(&root.join("public-home"))?;
        self.temporary.verify(&root.join("public-tmp"))
    }
}

// Read-only native custody; this is never historical Bank/Clock authenticity.
struct OwnedIncarnation;

/// Actual closed launch bindings, borrowed only from an owned observation.
#[derive(Debug, PartialEq, Eq)]
pub struct OwnedObservationBindings {
    child_pid: u32,
    rpc_port: u16,
    endpoint: String,
    genesis: [u8; 32],
    first_artifact_digest: [u8; 32],
    elf_digest: [u8; 32],
    elf_byte_length: u64,
    abi_digest: [u8; 32],
    profile_digest: [u8; 32],
}
impl OwnedObservationBindings {
    // Private copy for the open request read pair only; no public Clone exists.
    fn held_copy(&self) -> Self { Self { endpoint: self.endpoint.clone(), ..*self } }
    pub fn child_pid(&self) -> u32 { self.child_pid }
    pub fn rpc_port(&self) -> u16 { self.rpc_port }
    pub fn endpoint(&self) -> &str { &self.endpoint }
    pub fn genesis(&self) -> [u8; 32] { self.genesis }
    pub fn first_artifact_digest(&self) -> [u8; 32] { self.first_artifact_digest }
    pub fn elf_digest(&self) -> [u8; 32] { self.elf_digest }
    pub fn elf_byte_length(&self) -> u64 { self.elf_byte_length }
    pub fn abi_digest(&self) -> [u8; 32] { self.abi_digest }
    pub fn profile_digest(&self) -> [u8; 32] { self.profile_digest }
}

/// Original context read from the listener belonging to this retained Child.
/// It grants neither historical Bank/Clock proof nor Store admission.
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalDemoContext;
/// fn duplicate(v: OwnedOriginalDemoContext) { let _ = v.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalDemoContext;
/// let _: OwnedOriginalDemoContext = serde_json::from_slice(b"{}").unwrap();
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalDemoContext;
/// fn serialize(v: OwnedOriginalDemoContext) { let _ = serde_json::to_vec(&v); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalDemoContext;
/// use flashpoint_keeper::reconcile::OriginalDemoContext;
/// fn promote(v: OriginalDemoContext) -> OwnedOriginalDemoContext { v.into() }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalDemoContext;
/// use flashpoint_keeper::reconcile::OriginalDemoContext;
/// fn deref(v: &OwnedOriginalDemoContext) -> &OriginalDemoContext { v }
/// ```
pub struct OwnedOriginalDemoContext {
    original: crate::reconcile::OriginalDemoContext,
    bindings: OwnedObservationBindings,
    incarnation: std::sync::Arc<OwnedIncarnation>,
}
impl OwnedOriginalDemoContext {
    pub fn original(&self) -> &crate::reconcile::OriginalDemoContext { &self.original }
    pub fn bindings(&self) -> &OwnedObservationBindings { &self.bindings }
}

/// Original snapshot read under this same process incarnation's custody.
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalDemoSnapshot;
/// fn duplicate(v: OwnedOriginalDemoSnapshot) { let _ = v.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalDemoSnapshot;
/// let _: OwnedOriginalDemoSnapshot = serde_json::from_slice(b"{}").unwrap();
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalDemoSnapshot;
/// fn serialize(v: OwnedOriginalDemoSnapshot) { let _ = serde_json::to_vec(&v); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalDemoSnapshot;
/// use flashpoint_keeper::reconcile::OriginalDemoSnapshot;
/// fn promote(v: OriginalDemoSnapshot) -> OwnedOriginalDemoSnapshot { v.into() }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalDemoSnapshot;
/// use flashpoint_keeper::reconcile::OriginalDemoSnapshot;
/// fn deref(v: &OwnedOriginalDemoSnapshot) -> &OriginalDemoSnapshot { v }
/// ```
pub struct OwnedOriginalDemoSnapshot {
    original: crate::reconcile::OriginalDemoSnapshot,
    bindings: OwnedObservationBindings,
    incarnation: std::sync::Arc<OwnedIncarnation>,
}
impl OwnedOriginalDemoSnapshot {
    pub fn original(&self) -> &crate::reconcile::OriginalDemoSnapshot { &self.original }
    pub fn bindings(&self) -> &OwnedObservationBindings { &self.bindings }
}

/// One original union and its actual finalized lifetime exchanges, issued only
/// by the retained validator owner. No public DTO extraction or construction.
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalDemoPreparation;
/// fn duplicate(v: OwnedOriginalDemoPreparation) { let _ = v.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalDemoPreparation;
/// let _: OwnedOriginalDemoPreparation = serde_json::from_slice(b"{}").unwrap();
/// ```
pub struct OwnedOriginalDemoPreparation {
    snapshot: OwnedOriginalDemoSnapshot,
    latest: crate::rpc::NativeOriginalLatestBlockhash,
    height: crate::rpc::NativeOriginalBlockHeight,
}
impl OwnedOriginalDemoPreparation {
    pub fn snapshot(&self) -> &OwnedOriginalDemoSnapshot { &self.snapshot }
    pub fn latest(&self) -> &crate::rpc::NativeOriginalLatestBlockhash { &self.latest }
    pub(crate) fn height(&self) -> &crate::rpc::NativeOriginalBlockHeight { &self.height }
}

/// One custody-bound original index exchange, issued by the retained owner.
/// Custody is not historical Bank, finality, FULL index or Store admission.
/// The exact native request and response remain borrowed from their sole decoder.
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexSignaturePage;
/// fn mutate(v: &mut OwnedOriginalIndexSignaturePage) { v.bindings.child_pid = 0; }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexSignaturePage;
/// fn duplicate(v: OwnedOriginalIndexSignaturePage) { let _ = v.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexSignaturePage;
/// fn serialize(v: OwnedOriginalIndexSignaturePage) { let _ = serde_json::to_vec(&v); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexSignaturePage;
/// let _: OwnedOriginalIndexSignaturePage = serde_json::from_slice(b"{}").unwrap();
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexSignaturePage;
/// fn promote(v: flashpoint_keeper::rpc::NativeOriginalSignaturePage) -> OwnedOriginalIndexSignaturePage { v.into() }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexSignaturePage;
/// fn reconstruct(v: Vec<flashpoint_keeper::rpc::AddressSignature>) -> OwnedOriginalIndexSignaturePage { v.into() }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexSignaturePage;
/// fn deref(v: &OwnedOriginalIndexSignaturePage) -> &flashpoint_keeper::rpc::NativeOriginalSignaturePage { v }
/// ```
pub struct OwnedOriginalIndexSignaturePage {
    original: crate::rpc::NativeOriginalSignaturePage,
    bindings: OwnedObservationBindings,
    incarnation: std::sync::Arc<OwnedIncarnation>,
}
impl OwnedOriginalIndexSignaturePage {
    pub fn original(&self) -> &crate::rpc::NativeOriginalSignaturePage { &self.original }
    pub fn bindings(&self) -> &OwnedObservationBindings { &self.bindings }
}

/// One custody-bound original index exchange, issued by the retained owner.
/// Custody is not historical Bank, finality, FULL index or Store admission.
/// The exact native request and response remain borrowed from their sole decoder.
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexTransactionReceipt;
/// fn mutate(v: &mut OwnedOriginalIndexTransactionReceipt) { v.bindings.child_pid = 0; }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexTransactionReceipt;
/// fn duplicate(v: OwnedOriginalIndexTransactionReceipt) { let _ = v.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexTransactionReceipt;
/// fn serialize(v: OwnedOriginalIndexTransactionReceipt) { let _ = serde_json::to_vec(&v); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexTransactionReceipt;
/// let _: OwnedOriginalIndexTransactionReceipt = serde_json::from_slice(b"{}").unwrap();
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexTransactionReceipt;
/// fn promote(v: flashpoint_keeper::rpc::NativeOriginalTransactionReceipt) -> OwnedOriginalIndexTransactionReceipt { v.into() }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexTransactionReceipt;
/// fn reconstruct(v: Option<serde_json::Value>) -> OwnedOriginalIndexTransactionReceipt { v.into() }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexTransactionReceipt;
/// fn deref(v: &OwnedOriginalIndexTransactionReceipt) -> &flashpoint_keeper::rpc::NativeOriginalTransactionReceipt { v }
/// ```
/// This receipt API has no response context or invented request minimum.
/// Null or unmatched native outcomes remain unresolved and unchanged.
pub struct OwnedOriginalIndexTransactionReceipt {
    original: crate::rpc::NativeOriginalTransactionReceipt,
    bindings: OwnedObservationBindings,
    incarnation: std::sync::Arc<OwnedIncarnation>,
}
impl OwnedOriginalIndexTransactionReceipt {
    pub fn original(&self) -> &crate::rpc::NativeOriginalTransactionReceipt { &self.original }
    pub fn bindings(&self) -> &OwnedObservationBindings { &self.bindings }
}

/// One custody-bound original index exchange, issued by the retained owner.
/// Custody is not historical Bank, finality, FULL index or Store admission.
/// The exact native request and response remain borrowed from their sole decoder.
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexBlockReceipt;
/// fn mutate(v: &mut OwnedOriginalIndexBlockReceipt) { v.bindings.child_pid = 0; }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexBlockReceipt;
/// fn duplicate(v: OwnedOriginalIndexBlockReceipt) { let _ = v.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexBlockReceipt;
/// fn serialize(v: OwnedOriginalIndexBlockReceipt) { let _ = serde_json::to_vec(&v); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexBlockReceipt;
/// let _: OwnedOriginalIndexBlockReceipt = serde_json::from_slice(b"{}").unwrap();
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexBlockReceipt;
/// fn promote(v: flashpoint_keeper::rpc::NativeOriginalBlockReceipt) -> OwnedOriginalIndexBlockReceipt { v.into() }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexBlockReceipt;
/// fn reconstruct(v: Option<serde_json::Value>) -> OwnedOriginalIndexBlockReceipt { v.into() }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexBlockReceipt;
/// fn deref(v: &OwnedOriginalIndexBlockReceipt) -> &flashpoint_keeper::rpc::NativeOriginalBlockReceipt { v }
/// ```
/// This receipt API has no response context or invented request minimum.
/// Null or unmatched native outcomes remain unresolved and unchanged.
pub struct OwnedOriginalIndexBlockReceipt {
    original: crate::rpc::NativeOriginalBlockReceipt,
    bindings: OwnedObservationBindings,
    incarnation: std::sync::Arc<OwnedIncarnation>,
}
impl OwnedOriginalIndexBlockReceipt {
    pub fn original(&self) -> &crate::rpc::NativeOriginalBlockReceipt { &self.original }
    pub fn bindings(&self) -> &OwnedObservationBindings { &self.bindings }
}

/// One custody-bound original index exchange, issued by the retained owner.
/// Custody is not historical Bank, finality, FULL index or Store admission.
/// The exact native request and response remain borrowed from their sole decoder.
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexProgramAccounts;
/// fn mutate(v: &mut OwnedOriginalIndexProgramAccounts) { v.bindings.child_pid = 0; }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexProgramAccounts;
/// fn duplicate(v: OwnedOriginalIndexProgramAccounts) { let _ = v.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexProgramAccounts;
/// fn serialize(v: OwnedOriginalIndexProgramAccounts) { let _ = serde_json::to_vec(&v); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexProgramAccounts;
/// let _: OwnedOriginalIndexProgramAccounts = serde_json::from_slice(b"{}").unwrap();
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexProgramAccounts;
/// fn promote(v: flashpoint_keeper::rpc::NativeOriginalProgramAccountSnapshot) -> OwnedOriginalIndexProgramAccounts { v.into() }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexProgramAccounts;
/// fn reconstruct(v: flashpoint_keeper::rpc::ProgramAccountSnapshot) -> OwnedOriginalIndexProgramAccounts { v.into() }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::local_run::OwnedOriginalIndexProgramAccounts;
/// fn deref(v: &OwnedOriginalIndexProgramAccounts) -> &flashpoint_keeper::rpc::NativeOriginalProgramAccountSnapshot { v }
/// ```
pub struct OwnedOriginalIndexProgramAccounts {
    original: crate::rpc::NativeOriginalProgramAccountSnapshot,
    bindings: OwnedObservationBindings,
    incarnation: std::sync::Arc<OwnedIncarnation>,
}
impl OwnedOriginalIndexProgramAccounts {
    pub fn original(&self) -> &crate::rpc::NativeOriginalProgramAccountSnapshot { &self.original }
    pub fn bindings(&self) -> &OwnedObservationBindings { &self.bindings }
}

// BEGIN FP005 OWNED INDEX JOINT FACTORY.
/// One original finalized request for the complete GPA-derived program/vault
/// union. Keys and minimum are retained by the existing sole RPC decoder.
/// This cannot be cloned, reconstructed, serialized or treated as FULL proof.
pub struct OwnedOriginalIndexJointAccounts {
    original: crate::rpc::NativeOriginalAccountExchange,
    bindings: OwnedObservationBindings,
    incarnation: std::sync::Arc<OwnedIncarnation>,
}
impl OwnedOriginalIndexJointAccounts {
    pub fn original(&self) -> &crate::rpc::NativeOriginalAccountExchange { &self.original }
    pub fn bindings(&self) -> &OwnedObservationBindings { &self.bindings }
}
impl ClosedOwnedRun {
    pub(crate) fn observe_original_index_joint_accounts(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        keys: &[crate::rpc::PubkeyBytes], minimum: u64) -> std::io::Result<OwnedOriginalIndexJointAccounts> {
        if keys.is_empty() || keys.len()>100
            || keys.iter().collect::<std::collections::BTreeSet<_>>().len()!=keys.len() {
            return Err(custody_error());
        }
        let limits=self.owned_observation_rpc_limits()?;
        let bindings=self.observation_bindings(profile)?;
        let incarnation=self.incarnation.clone();
        let rpc=crate::rpc::LoopbackRpc::new(&self.process.url,limits).map_err(|_|custody_error())?;
        let original=owned_rpc_cost!(rpc.native_multiple_accounts(keys,minimum))
            .map_err(|error|std::io::Error::new(std::io::ErrorKind::InvalidData,error))?;
        let current=self.observation_bindings(profile)?;
        if current!=bindings || !std::sync::Arc::ptr_eq(&incarnation,&self.incarnation) {
            return Err(custody_error());
        }
        Ok(OwnedOriginalIndexJointAccounts {original,bindings,incarnation})
    }
    pub(crate) fn validate_original_index_joint_accounts(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        observation: &OwnedOriginalIndexJointAccounts) -> std::io::Result<()> {
        if !std::sync::Arc::ptr_eq(&self.incarnation,&observation.incarnation)
            || self.observation_bindings(profile)?!=observation.bindings {
            return Err(custody_error());
        }
        Ok(())
    }
}
// END FP005 OWNED INDEX JOINT FACTORY.

// No inherited preload, proxy, credential/config path or arbitrary runtime env.
// The directories are created within, and pinned by, the original owned root.
fn configure_closed_environment(command: &mut Command, root: &Path, adapter: Option<&Path>) {
    command.env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME", root.join("public-home"))
        .env("TMPDIR", root.join("public-tmp"))
        .env("LANG", "C").env("LC_ALL", "C").env("TZ", "UTC");
    if let Some(adapter) = adapter { command.env(local_runtime().preload, adapter); }
}

const OBSERVER_LSOF_LIMIT: usize = 16 * 1024;
// Bound the existing ownership queries and their real child cleanup. Slow host
// observation does not extend native admission, transaction or source deadlines.
const OBSERVER_LSOF_TIMEOUT: Duration = Duration::from_secs(10);

// The maximum of monotonic and UTC elapsed includes host sleep. Backwards UTC
// or sub-deadline skew over one second refuses; it never extends the deadline.
struct ObserverDeadline { instant: Instant, utc: SystemTime }
impl ObserverDeadline {
    fn start() -> Self { Self { instant: Instant::now(), utc: SystemTime::now() } }
    fn elapsed(&self) -> std::io::Result<Duration> {
        checked_observer_elapsed(self.instant.elapsed(),
            SystemTime::now().duration_since(self.utc).map_err(|_| custody_error())?)
    }
    fn remaining(&self) -> Duration {
        OBSERVER_LSOF_TIMEOUT.saturating_sub(self.elapsed().unwrap_or(OBSERVER_LSOF_TIMEOUT))
    }
}
fn checked_observer_elapsed(monotonic: Duration, wall: Duration) -> std::io::Result<Duration> {
    let elapsed = monotonic.max(wall);
    if elapsed < OBSERVER_LSOF_TIMEOUT && monotonic.abs_diff(wall) > Duration::from_secs(1) {
        return Err(custody_error());
    }
    Ok(elapsed)
}

// Private TCP-info format validation, never an ownership issuer. lsof can
// repeat T for state and queue subfields; queues are paired canonical u64 values.
fn exact_owned_tcp_info<'a>(fields: &[&'a [u8]]) -> std::io::Result<Option<&'a [u8]>> {
    let mut state = None;
    let mut read_queue = None;
    let mut send_queue = None;
    for field in fields.iter().copied().filter(|field| field.first() == Some(&b'T')) {
        let value = &field[1..];
        if value.starts_with(b"ST=") {
            if state.replace(value).is_some() { return Err(custody_error()); }
        } else {
            let (slot, number) = if let Some(number) = value.strip_prefix(b"QR=") {
                (&mut read_queue, number)
            } else if let Some(number) = value.strip_prefix(b"QS=") {
                (&mut send_queue, number)
            } else { return Err(custody_error()); };
            let text = std::str::from_utf8(number).map_err(|_| custody_error())?;
            let parsed = text.parse::<u64>().map_err(|_| custody_error())?;
            if parsed.to_string() != text || slot.replace(parsed).is_some() {
                return Err(custody_error());
            }
        }
    }
    // Linux lsof prints UDP queue counters without a TCP state (4.95.0
    // dialects/linux/dsock.c). This is format admission only; protocol, PID,
    // descriptor and every endpoint still pass the same closed census checks.
    let stateless_linux_udp=cfg!(target_os="linux") && {
        let mut protocols=fields.iter().copied().filter(|field|field.first()==Some(&b'P'));
        protocols.next()==Some(b"PUDP".as_slice()) && protocols.next().is_none()
    };
    if read_queue.is_some() != send_queue.is_some()
        || (read_queue.is_some() && state.is_none() && !stateless_linux_udp) {
        return Err(custody_error());
    }
    Ok(state)
}

// Private parser of one bounded kernel machine-output record, never an issuer.
// State and optional paired queue subfields are validated before ownership checks.
fn exact_owned_rpc_listener(bytes: &[u8], expected_pid: u32, port: u16) -> std::io::Result<()> {
    if bytes.is_empty() || bytes.len() > OBSERVER_LSOF_LIMIT || !bytes.ends_with(b"\0\n") {
        return Err(custody_error());
    }
    let endpoint = format!("127.0.0.1:{port}");
    let mut owner = None;
    let mut listeners = 0usize;
    for record in bytes[..bytes.len()-1].split(|byte| *byte == b'\n') {
        if !record.ends_with(b"\0") { return Err(custody_error()); }
        let fields: Vec<_> = record[..record.len()-1].split(|byte| *byte == 0).collect();
        if fields.len() == 1 && fields[0].starts_with(b"p") {
            if owner.is_some() { return Err(custody_error()); }
            let value = std::str::from_utf8(&fields[0][1..]).map_err(|_| custody_error())?;
            let pid = value.parse::<u32>().map_err(|_| custody_error())?;
            if pid.to_string() != value || pid != expected_pid { return Err(custody_error()); }
            owner = Some(pid);
            continue;
        }
        if owner.is_none() || listeners != 0 || !matches!(fields.len(), 5 | 7) {
            return Err(custody_error());
        }
        let state = exact_owned_tcp_info(&fields)?;
        let mut fd = None; let mut kind = None; let mut protocol = None;
        let mut name = None;
        for field in fields {
            let (tag, value) = field.split_first().ok_or_else(custody_error)?;
            if *tag == b'T' { continue; }
            let slot = match tag { b'f' => &mut fd, b't' => &mut kind, b'P' => &mut protocol,
                b'n' => &mut name, _ => return Err(custody_error()) };
            if slot.replace(value).is_some() { return Err(custody_error()); }
        }
        let fd = std::str::from_utf8(fd.ok_or_else(custody_error)?).map_err(|_| custody_error())?;
        let parsed_fd = fd.parse::<u32>().map_err(|_| custody_error())?;
        if parsed_fd.to_string() != fd || kind != Some(b"IPv4".as_slice())
            || protocol != Some(b"TCP".as_slice()) || name != Some(endpoint.as_bytes())
            || state != Some(b"ST=LISTEN".as_slice()) { return Err(custody_error()); }
        listeners += 1;
    }
    if owner != Some(expected_pid) || listeners != 1 { return Err(custody_error()); }
    Ok(())
}

struct ObserverOutput { path: PathBuf, file: fs::File, identity: fs::Metadata, remove: bool, cap: usize }
impl ObserverOutput {
    fn verify(&self) -> std::io::Result<fs::Metadata> {
        let path = fs::symlink_metadata(&self.path)?;
        let descriptor = self.file.metadata()?;
        if !path.is_file() || !descriptor.is_file() || !same_file(&path, &self.identity)
            || !same_file(&descriptor, &self.identity) || path.mode() != self.identity.mode()
            || descriptor.mode() != self.identity.mode() || path.len() > self.cap as u64
            || descriptor.len() > self.cap as u64 { return Err(custody_error()); }
        Ok(descriptor)
    }
}
impl Drop for ObserverOutput {
    fn drop(&mut self) {
        if self.remove && fs::symlink_metadata(&self.path).is_ok_and(|m|
            m.is_file() && same_file(&m, &self.identity) && m.mode() == self.identity.mode()) {
            let _ = fs::remove_file(&self.path);
        }
    }
}


impl PublicFilePin {
    fn read_verified_bounded(&self, limit: u64) -> std::io::Result<Vec<u8>> {
        self.verify_bounded(limit)?;
        let mut file = fs::OpenOptions::new().read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&self.path)?;
        if !stable_file(&self.metadata, &file.metadata()?) { return Err(custody_error()); }
        let mut bytes = Vec::new();
        (&mut file).take(limit+1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != self.metadata.len() || bytes.len() as u64 > limit
            || <[u8;32]>::from(Sha256::digest(&bytes)) != self.digest
            || !stable_file(&self.metadata, &file.metadata()?) { return Err(custody_error()); }
        self.verify_bounded(limit)?;
        Ok(bytes)
    }
}
// At most two raw diagnostic witnesses for this owner lifetime: immutable FIRST
// rejected response and the first failed recapture. No history/admission use.
#[derive(Default)]
struct OwnedContextRejections {
    first_rejected: Option<crate::rpc::NativeOriginalAccountExchange>,
    failed_recapture: Option<crate::rpc::NativeOriginalAccountExchange>,
    count: u64,
}
impl OwnedContextRejections {
    fn record(&mut self, exchange: crate::rpc::NativeOriginalAccountExchange, recapture: bool) {
        self.count = self.count.saturating_add(1);
        if recapture {
            if self.failed_recapture.is_none() { self.failed_recapture = Some(exchange); }
        } else if self.first_rejected.is_none() { self.first_rejected = Some(exchange); }
    }
    fn merge(&mut self, incoming: Self) {
        self.count = self.count.saturating_add(incoming.count);
        if self.first_rejected.is_none() { self.first_rejected = incoming.first_rejected; }
        if self.failed_recapture.is_none() { self.failed_recapture = incoming.failed_recapture; }
    }
}
// Causal SOURCE variant changes this marker only, preserving every API/predicate.
// It gates every one-shot forward-Clock recapture: the original context and
// union reads here and the current-view joint census (indexer::run).
pub(crate) const OWNED_CONTEXT_RECAPTURE_ENABLED: bool = true;

fn read_owned_original_demo_context(
    rpc: &crate::rpc::LoopbackRpc, profile: &crate::reconcile::LocalRehearsalProfile,
    deploy_slot: u64, minimum: u64, rejected: &mut OwnedContextRejections,
    mut custody: impl FnMut() -> std::io::Result<()>,
) -> std::io::Result<crate::reconcile::OriginalDemoContext> {
    let total_deadline = ObserverDeadline::start();
    let total_limit = Duration::from_secs(18);
    let capture_limit = Duration::from_secs(9);
    let exchange_limit = Duration::from_secs(3);
    let mut earliest = None;
    for capture_index in 0..2 {
        let capture_deadline = ObserverDeadline::start();
        let check = |reserve_exchange: bool| -> std::io::Result<()> {
            let total = total_deadline.elapsed_for(total_limit)?;
            let capture = capture_deadline.elapsed_for(capture_limit)?;
            if total >= total_limit || capture >= capture_limit
                || reserve_exchange && (total_limit - total < exchange_limit
                    || capture_limit - capture < exchange_limit) { return Err(custody_error()); }
            Ok(())
        };
        check(false)?;
        custody()?;
        check(false)?;
        let captured = owned_rpc_cost!(crate::reconcile::capture_local_demo_context(rpc, profile, deploy_slot,
            minimum, earliest, |reserve| check(reserve).map_err(|_| crate::reconcile::ReconcileError::Rpc)));
        // Always check after the whole response, including rejected reads.
        let after_custody = custody();
        match captured {
            Ok(capture) => match capture.finish() {
                Ok(original) => { after_custody?; check(false)?; return Ok(original); }
                Err((reason, exchange)) => {
                    rejected.record(exchange, capture_index == 1);
                    after_custody?;
                    check(false)?;
                    match reason {
                        crate::reconcile::DemoContextRejection::ForwardClock { slot, unix_ms }
                            if capture_index == 0 && OWNED_CONTEXT_RECAPTURE_ENABLED => {
                            earliest = Some((slot, unix_ms));
                        }
                        reason => return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, reason.public_error())),
                    }
                }
            },
            Err(error) => { after_custody?; check(false)?;
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, error)); }
        }
    }
    Err(custody_error())
}

// BEGIN FP005 CURRENT CUSTODY CUT.
// Request-local, nonescaping borrow of the existing owner. Full native bindings
// are established once and rechecked before anything leaves this cut.
pub(crate) struct CurrentCustodyCut<'a> {
    owner: &'a mut ClosedOwnedRun,
    profile: &'a crate::reconcile::LocalRehearsalProfile,
    bindings: Option<OwnedObservationBindings>,
    incarnation: std::sync::Arc<OwnedIncarnation>,
}
impl CurrentCustodyCut<'_> {
    fn unstarted<'a>(owner: &'a mut ClosedOwnedRun,
        profile: &'a crate::reconcile::LocalRehearsalProfile) -> CurrentCustodyCut<'a> {
        let incarnation = owner.incarnation.clone();
        CurrentCustodyCut { owner, profile, bindings: None, incarnation }
    }
    fn check_native(&mut self, profile: &crate::reconcile::LocalRehearsalProfile) -> std::io::Result<()> {
        let current = self.owner.observation_bindings(profile)?;
        if !std::sync::Arc::ptr_eq(&self.incarnation, &self.owner.incarnation) {
            return Err(custody_error());
        }
        match &self.bindings {
            Some(bindings) if bindings != &current => return Err(custody_error()),
            Some(_) => {},
            None => self.bindings = Some(current),
        }
        Ok(())
    }
    fn check_retained(&mut self, incarnation: &std::sync::Arc<OwnedIncarnation>,
        bindings: &OwnedObservationBindings) -> std::io::Result<()> {
        if !std::sync::Arc::ptr_eq(&self.incarnation, incarnation)
            || self.bindings.as_ref().ok_or_else(custody_error)? != bindings {
            return Err(custody_error());
        }
        // Causal native test build restores the old per-observation full check.
        // It cannot admit observations or alter the production/native checker.
        #[cfg(any(all(test, fp005_custody_cut_individual_validation), feature = "fp005-custody-individual-validation"))]
        {
            let current = self.owner.observation_bindings(self.profile)?;
            if &current != bindings { return Err(custody_error()); }
        }
        Ok(())
    }
    fn into_observation_parts(self) -> std::io::Result<(OwnedObservationBindings, std::sync::Arc<OwnedIncarnation>)> {
        Ok((self.bindings.ok_or_else(custody_error)?, self.incarnation))
    }
    pub(crate) fn validate_original_demo_context(&mut self, observation: &OwnedOriginalDemoContext) -> std::io::Result<()> {
        self.check_retained(&observation.incarnation, &observation.bindings)
    }
    pub(crate) fn validate_original_demo_snapshot(&mut self, observation: &OwnedOriginalDemoSnapshot) -> std::io::Result<()> {
        self.check_retained(&observation.incarnation, &observation.bindings)
    }
    pub(crate) fn validate_original_index_signature_page(&mut self, observation: &OwnedOriginalIndexSignaturePage) -> std::io::Result<()> {
        self.check_retained(&observation.incarnation, &observation.bindings)
    }
    pub(crate) fn validate_original_index_transaction_receipt(&mut self, observation: &OwnedOriginalIndexTransactionReceipt) -> std::io::Result<()> {
        self.check_retained(&observation.incarnation, &observation.bindings)
    }
    pub(crate) fn validate_original_index_block_receipt(&mut self, observation: &OwnedOriginalIndexBlockReceipt) -> std::io::Result<()> {
        self.check_retained(&observation.incarnation, &observation.bindings)
    }
    pub(crate) fn validate_original_index_program_accounts(&mut self, observation: &OwnedOriginalIndexProgramAccounts) -> std::io::Result<()> {
        self.check_retained(&observation.incarnation, &observation.bindings)
    }
    pub(crate) fn validate_original_index_joint_accounts(&mut self, observation: &OwnedOriginalIndexJointAccounts) -> std::io::Result<()> {
        self.check_retained(&observation.incarnation, &observation.bindings)
    }
}
impl ClosedOwnedRun {
    // Only unit-returning typed validation can run inside this borrow. The cut
    // has no public owner accessor, nested-cut method, Clone or serialization.
    pub(crate) fn with_current_custody_cut(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        validate: impl for<'cut> FnOnce(&mut CurrentCustodyCut<'cut>) -> std::io::Result<()>) -> std::io::Result<()> {
        self.observation_bindings_window(profile, validate).map(|_| ())
    }
    // Root's genuine observer fixture supplies these original native inputs.
    // Run this same control with and without the causal cfg above: 1 vs 18.
    #[cfg(any(test, feature = "fp005-custody-controls"))]
    pub fn assert_actual_owned_batch_custody_count(owner: &mut ClosedOwnedRun,
        profile: &crate::reconcile::LocalRehearsalProfile, original: &OwnedOriginalDemoContext) {
        println!("FP005_ACTUAL_CUSTODY_COUNT_OWNER PID={} LEDGER={}", owner.child_pid(), owner.directory().display());
        let before = owner.custody_binding_checks;
        owner.with_current_custody_cut(profile, |cut| {
            for _ in 0..17 { cut.validate_original_demo_context(original)?; }
            Ok(())
        }).expect("ACTUAL_BATCH_CUSTODY_REQUIRED");
        assert_eq!(owner.custody_binding_checks - before, 1, "ACTUAL_BATCH_CUSTODY_OPERATION_COUNT");
    }
}
// END FP005 CURRENT CUSTODY CUT.

// BEGIN FP005 ORIGINAL READ CUSTODY CUT.
// One request-local borrow; no callback, owner/RPC accessor, Clone or issuer.
// RPC values exist only inside the three concrete original-read methods.
enum OriginalReadPost { Bindings, Listener }
struct OriginalReadCustodyCut<'a> {
    owner: &'a mut ClosedOwnedRun,
    profile: &'a crate::reconcile::LocalRehearsalProfile,
    bindings: Option<OwnedObservationBindings>,
    incarnation: std::sync::Arc<OwnedIncarnation>,
    pair_open: bool,
    held_pair: bool,
    post: OriginalReadPost,
    rejected: OwnedContextRejections,
    #[cfg(any(test, feature = "fp005-custody-controls"))]
    pin_passes: u64,
}
impl OriginalReadCustodyCut<'_> {
    fn new<'a>(owner: &'a mut ClosedOwnedRun,
        profile: &'a crate::reconcile::LocalRehearsalProfile) -> OriginalReadCustodyCut<'a> {
        let incarnation = owner.incarnation.clone();
        OriginalReadCustodyCut { owner, profile, bindings: None, incarnation,
            pair_open: false, held_pair: false, post: OriginalReadPost::Bindings,
            rejected: OwnedContextRejections::default(),
            #[cfg(any(test, feature = "fp005-custody-controls"))] pin_passes: 0 }
    }
    fn full_pins(&mut self) -> std::io::Result<()> {
        #[cfg(any(test, feature = "fp005-custody-controls"))]
        { self.pin_passes += 1; }
        self.owner.process.verify_retained_file_pins()
    }
    fn begin_pair(&mut self, post: OriginalReadPost) -> std::io::Result<()> {
        if self.pair_open { return Err(custody_error()); }
        if matches!(self.owner.process.owned_custody.as_ref().map(|owned| owned.closure),
            Some(OwnedClosure::Reaped(_))) {
            // Refuse this same cached terminal Child before opening a live
            // read pair. No stopped observation can acquire a capability.
            self.owner.retained_native_stopped()?;
            return Err(custody_error());
        }
        self.post = post;
        self.pair_open = true;
        if let Some(held) = self.owner.held_read_pair.as_ref().map(OwnedObservationBindings::held_copy) {
            self.owner.verify_held_pair_structure(self.profile, &held)?;
            self.bindings = Some(held);
            self.held_pair = true;
            return Ok(());
        }
        #[cfg(feature = "fp005-custody-controls")]
        owned_read_cost::add(|cost| cost.windows += 1);
        original_read_refusal(OriginalReadRefusal::ContextPrePins, self.full_pins())
    }
    fn verify_live_child_structure(&mut self) -> std::io::Result<()> {
        self.owner.process.verify_retained_custody_structure()?;
        let owned = self.owner.process.owned_custody.as_ref().ok_or_else(custody_error)?;
        if !matches!(owned.closure, OwnedClosure::Running)
            || self.owner.process.child.try_wait()?.is_some() { return Err(custody_error()); }
        Ok(())
    }
    fn verify_live_listener_structure(&mut self) -> std::io::Result<()> {
        self.verify_live_child_structure()?;
        self.owner.process.closed_socket_census()?;
        self.verify_live_child_structure()
    }
    fn check_bindings(&mut self) -> std::io::Result<()> {
        #[cfg(any(test, feature = "fp005-custody-controls"))]
        { self.owner.custody_binding_checks += 1; }
        if self.held_pair {
            let held = self.owner.held_read_pair.as_ref()
                .map(OwnedObservationBindings::held_copy).ok_or_else(custody_error)?;
            self.owner.verify_held_pair_structure(self.profile, &held)?;
            self.decode_bindings()?;
            if self.bindings.as_ref() != Some(&held) { return Err(custody_error()); }
            return self.owner.verify_held_pair_structure(self.profile, &held);
        }
        self.verify_live_listener_structure()?;
        self.decode_bindings()?;
        // Same two listener boundaries as the public full binding checker.
        self.verify_live_listener_structure()
    }
    fn verify_live_listener_or_held_structure(&mut self) -> std::io::Result<()> {
        if self.held_pair {
            let held = self.owner.held_read_pair.as_ref()
                .map(OwnedObservationBindings::held_copy).ok_or_else(custody_error)?;
            self.owner.verify_held_pair_structure(self.profile, &held)
        } else {
            self.verify_live_listener_structure()
        }
    }
    fn decode_bindings(&mut self) -> std::io::Result<()> {
        let launch = self.owner.process.original_launch.as_ref().ok_or_else(custody_error)?;
        let owned = self.owner.process.owned_custody.as_ref().ok_or_else(custody_error)?;
        let b = self.profile.bindings();
        if self.profile.endpoint() != launch.url || b.program != market_client::ID.to_bytes()
            || b.elf_digest != launch.elf.digest || b.elf_byte_length != launch.elf.metadata.len()
            || b.abi_digest != crate::indexer::run::abi_digest()
            || self.profile.genesis_artifact_digest() != owned.public_genesis.digest
            || !std::sync::Arc::ptr_eq(&self.incarnation, &self.owner.incarnation) {
            return Err(custody_error());
        }
        if self.bindings.is_none() {
            // FIRST is actually read/hashed/decoded by the existing owners.
            // This immutable profile borrow is used only inside this pin pair.
            let bytes = owned.public_genesis.read_verified_bounded(PUBLIC_GENESIS_LIMIT)?;
            let origin = crate::indexer::origin_artifact::verify_public_genesis(&bytes,
                owned.public_genesis.digest, b.genesis, b.program, launch.elf.digest)
                .map_err(|_| custody_error())?;
            let actual = crate::reconcile::LocalRehearsalProfile::new(&launch.url,
                crate::reconcile::LocalRehearsalProfileBindings {
                    accounts: b.clone(), genesis_artifact_digest: owned.public_genesis.digest,
                }, &origin).map_err(|_| custody_error())?;
            if actual.digest() != self.profile.digest() { return Err(custody_error()); }
            self.bindings = Some(OwnedObservationBindings {
                child_pid: self.owner.process.child.id(), rpc_port: launch.port,
                endpoint: launch.url.clone(), genesis: origin.genesis(),
                first_artifact_digest: origin.artifact_digest(), elf_digest: origin.elf_digest(),
                elf_byte_length: origin.elf_byte_length(), abi_digest: b.abi_digest,
                profile_digest: actual.digest() });
        }
        Ok(())
    }
    fn finish_pair(&mut self) -> std::io::Result<()> {
        if !self.pair_open { return Err(custody_error()); }
        // The enclosing request pair owns full bytes and listener censuses on
        // both sides. An inner original cut keeps live structure and bindings.
        let pins = if self.held_pair { Ok(()) } else {
            original_read_refusal(OriginalReadRefusal::ContextPostPins, self.full_pins())
        };
        #[cfg(test)]
        original_cut_native_matrix_tests::post_structure_attempt();
        let structure = match self.post {
            OriginalReadPost::Bindings => self.check_bindings(),
            OriginalReadPost::Listener => {
                let listener = self.verify_live_listener_or_held_structure();
                if !std::sync::Arc::ptr_eq(&self.incarnation, &self.owner.incarnation) {
                    Err(custody_error())
                } else { listener }
            },
        };
        self.pair_open = false;
        self.held_pair = false;
        original_read_refusal(OriginalReadRefusal::ContextPostBindings, structure)?;
        pins
    }
    fn into_parts(mut self) -> std::io::Result<(OwnedObservationBindings, std::sync::Arc<OwnedIncarnation>)> {
        if self.pair_open {
            return original_read_refusal(OriginalReadRefusal::ContextPairState, Err(custody_error()));
        }
        #[cfg(any(test, feature = "fp005-custody-controls"))]
        { let _ = writeln!(std::io::stderr().lock(),
            "FP005_ORIGINAL_READ_FULL_PIN_PASSES count={}", self.pin_passes); }
        let bindings = original_read_refusal(OriginalReadRefusal::ContextIntoParts,
            self.bindings.take().ok_or_else(custody_error))?;
        Ok((bindings, self.incarnation.clone()))
    }
    fn context(&mut self, deploy_slot: u64, minimum: u64)
        -> std::io::Result<crate::reconcile::OriginalDemoContext> {
        let total_deadline = ObserverDeadline::start();
        let total_limit = Duration::from_secs(18);
        let capture_limit = Duration::from_secs(9);
        let exchange_limit = Duration::from_secs(3);
        // A forward-Clock recapture keeps `minimum` as its request floor: History
        // binds each union's minContextSlot to the read floor exactly.
        let mut earliest = None;
        for capture_index in 0..2 {
            let capture_deadline = ObserverDeadline::start();
            let check = |reserve_exchange: bool| check_original_context_budget(
                &total_deadline, &capture_deadline, total_limit, capture_limit,
                exchange_limit, reserve_exchange);
            check(false)?;
            // Each forward-Clock recapture gets its own fresh full pre/post.
            self.bindings = None;
            self.begin_pair(OriginalReadPost::Bindings)?;
            let limits = original_read_refusal(OriginalReadRefusal::ContextRpcLimits,
                self.owner.owned_observation_rpc_limits_structure())?;
            original_read_refusal(OriginalReadRefusal::ContextPreBindings, self.check_bindings())?;
            check(false)?;
            let rpc = original_read_refusal(OriginalReadRefusal::ContextRpcCreation,
                crate::rpc::LoopbackRpc::new(&self.owner.process.url, limits)
                    .map_err(|_| custody_error()))?;
            let captured = owned_rpc_cost!(crate::reconcile::capture_local_demo_context(&rpc, self.profile,
                deploy_slot, minimum, earliest,
                |reserve| check(reserve).map_err(|_| crate::reconcile::ReconcileError::Rpc)));
            #[cfg(test)]
            original_cut_native_matrix_tests::after_native_read(self.owner);
            let after_custody = self.finish_pair();
            match captured {
                Ok(capture) => match capture.finish() {
                    Ok(original) => { after_custody?; check(false)?; return Ok(original); }
                    Err((reason, exchange)) => {
                        self.rejected.record(exchange, capture_index == 1);
                        after_custody?;
                        check(false)?;
                        match reason {
                            crate::reconcile::DemoContextRejection::ForwardClock { slot, unix_ms }
                                if capture_index == 0 && OWNED_CONTEXT_RECAPTURE_ENABLED => {
                                earliest = Some((slot, unix_ms));
                            }
                            reason => return original_read_refusal(OriginalReadRefusal::ContextRejected,
                                Err(std::io::Error::new(std::io::ErrorKind::InvalidData, reason.public_error()))),
                        }
                    }
                },
                Err(error) => { after_custody?; check(false)?;
                    return original_read_refusal(OriginalReadRefusal::ContextCapture,
                        Err(std::io::Error::new(std::io::ErrorKind::InvalidData, error))); }
            }
        }
        Err(custody_error())
    }
    fn snapshot(&mut self, deploy_slot: u64, minimum: u64,
        request: &crate::reconcile::ReconcileRequest)
        -> std::io::Result<crate::reconcile::OriginalDemoSnapshot> {
        let total_deadline = ObserverDeadline::start();
        let total_limit = Duration::from_secs(18);
        let capture_limit = Duration::from_secs(9);
        let exchange_limit = Duration::from_secs(3);
        let minimum = minimum.max(request.persisted_floor).max(request.observed_floor);
        // A forward-Clock recapture keeps `minimum` as its request floor: History
        // binds each union's minContextSlot to the read floor exactly.
        let mut earliest = None;
        for capture_index in 0..2 {
            let capture_deadline = ObserverDeadline::start();
            let check = |reserve_exchange: bool| check_original_context_budget(
                &total_deadline, &capture_deadline, total_limit, capture_limit,
                exchange_limit, reserve_exchange);
            check(false)?;
            // Each forward-Clock recapture gets its own fresh full pre/post.
            self.bindings = None;
            self.begin_pair(OriginalReadPost::Listener)?;
            let limits = original_read_refusal(OriginalReadRefusal::ContextRpcLimits,
                self.owner.owned_observation_rpc_limits_structure())?;
            original_read_refusal(OriginalReadRefusal::ContextPreBindings, self.check_bindings())?;
            check(false)?;
            let rpc = original_read_refusal(OriginalReadRefusal::ContextRpcCreation,
                crate::rpc::LoopbackRpc::new(&self.owner.process.url, limits)
                    .map_err(|_| custody_error()))?;
            let captured = owned_rpc_cost!(crate::reconcile::capture_local_demo_snapshot(&rpc, self.profile,
                deploy_slot, minimum, request, earliest,
                |reserve| check(reserve).map_err(|_| crate::reconcile::ReconcileError::Rpc)));
            #[cfg(test)]
            original_cut_native_matrix_tests::after_native_read(self.owner);
            let after_custody = self.finish_pair();
            match captured {
                Ok(capture) => match capture.finish() {
                    Ok(original) => { after_custody?; check(false)?; return Ok(original); }
                    Err((reason, exchange)) => {
                        self.rejected.record(exchange, capture_index == 1);
                        after_custody?;
                        check(false)?;
                        match reason {
                            crate::reconcile::DemoContextRejection::ForwardClock { slot, unix_ms }
                                if capture_index == 0 && OWNED_CONTEXT_RECAPTURE_ENABLED => {
                                earliest = Some((slot, unix_ms));
                            }
                            reason => return original_read_refusal(OriginalReadRefusal::ContextRejected,
                                Err(std::io::Error::new(std::io::ErrorKind::InvalidData, reason.public_error()))),
                        }
                    }
                },
                Err(error) => { after_custody?; check(false)?;
                    return original_read_refusal(OriginalReadRefusal::ContextCapture,
                        Err(std::io::Error::new(std::io::ErrorKind::InvalidData, error))); }
            }
        }
        Err(custody_error())
    }
    fn preparation(&mut self, deploy_slot: u64, read: &crate::reconcile::ReconcileRequest)
        -> std::io::Result<(crate::reconcile::OriginalDemoSnapshot,
            crate::rpc::NativeOriginalLatestBlockhash, crate::rpc::NativeOriginalBlockHeight)> {
        self.begin_pair(OriginalReadPost::Bindings)?;
        let limits = self.owner.owned_observation_rpc_limits_structure()?;
        self.check_bindings()?;
        let rpc = crate::rpc::LoopbackRpc::new(&self.owner.process.url, limits)
            .map_err(|_| custody_error())?;
        let snapshot = crate::reconcile::read_original_demo_snapshot(&rpc, self.profile,
            deploy_slot, read.persisted_floor.max(read.observed_floor), read)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e));
        #[cfg(test)]
        original_cut_native_matrix_tests::after_native_read(self.owner);
        let snapshot = snapshot?;
        self.verify_live_listener_or_held_structure()?;
        self.check_bindings()?;
        // Preserve the existing preparation's second bounded limit check.
        let limits = self.owner.owned_observation_rpc_limits_structure()?;
        let rpc = crate::rpc::LoopbackRpc::new(&self.owner.process.url, limits)
            .map_err(|_| custody_error())?;
        let latest = rpc.original_confirmed_user_latest(snapshot.snapshot().context().context_slot())
            .map_err(|_| custody_error());
        #[cfg(test)]
        original_cut_native_matrix_tests::after_native_read(self.owner);
        let latest = latest?;
        self.check_bindings()?;
        let height = rpc.original_confirmed_user_height(latest.latest().context_slot)
            .map_err(|_| custody_error());
        #[cfg(test)]
        original_cut_native_matrix_tests::after_native_read(self.owner);
        let height = height?;
        self.check_bindings()?;
        // Same pre/post validation order and HEIGHT predicates as the public
        // validator; no Owned capability is constructed inside this sequence.
        self.check_bindings()?;
        let exchange = snapshot.exchange();
        if latest.endpoint() != exchange.endpoint() || height.endpoint() != exchange.endpoint()
            || latest.transport() != exchange.transport() || height.transport() != exchange.transport()
            || latest.min_context_slot() != snapshot.snapshot().context().context_slot()
            || height.min_context_slot() != latest.latest().context_slot
            || latest.latest().context_slot < latest.min_context_slot()
            || height.height() > latest.latest().last_valid_block_height {
            return Err(custody_error());
        }
        self.finish_pair()?;
        Ok((snapshot, latest, height))
    }
}
impl Drop for OriginalReadCustodyCut<'_> {
    fn drop(&mut self) {
        if self.pair_open && self.finish_pair().is_err() {
            // Preserve the existing uncertain Child/output owner on unwind.
            if let Some(commands) = self.owner.process.closed_commands.as_mut() {
                commands.poisoned = true;
            }
        }
        self.owner.context_rejections.merge(std::mem::take(&mut self.rejected));
    }
}
// END FP005 ORIGINAL READ CUSTODY CUT.

impl ClosedOwnedRun {
    /// Count only; rejected raw exchanges remain private and cannot be admitted.
    pub fn rejected_demo_context_capture_count(&self) -> u64 { self.context_rejections.count }
    fn owned_observation_rpc_limits(&self) -> std::io::Result<crate::rpc::RpcLimits> {
        let limits = self.owned_observation_rpc_limits_structure()?;
        let elf = &self.process.original_launch.as_ref().ok_or_else(custody_error)?.elf;
        // The public path retains its actual bounded byte proof.
        elf.verify_bounded((limits.max_account_data_bytes - 45) as u64)?;
        Ok(limits)
    }
    fn owned_observation_rpc_limits_structure(&self) -> std::io::Result<crate::rpc::RpcLimits> {
        let limits = crate::rpc::RpcLimits {
            max_body_bytes: 8_388_608,
            max_account_data_bytes: 1_048_576,
            ..crate::rpc::RpcLimits::default()
        };
        let elf = &self.process.original_launch.as_ref().ok_or_else(custody_error)?.elf;
        let program_data_length = elf.metadata.len().checked_add(45).ok_or_else(custody_error)?;
        if program_data_length > limits.max_account_data_bytes as u64 { return Err(custody_error()); }
        // Refuse oversized pinned ELF metadata before any account-response allocation.
        Ok(limits)
    }
    fn verify_live_child(&mut self) -> std::io::Result<()> {
        self.process.verify_retained_custody()?;
        let owned = self.process.owned_custody.as_ref().ok_or_else(custody_error)?;
        if !matches!(owned.closure, OwnedClosure::Running)
            || self.process.child.try_wait()?.is_some() { return Err(custody_error()); }
        Ok(())
    }
    fn verify_live_listener(&mut self) -> std::io::Result<()> {
        self.verify_live_child()?;
        self.process.closed_socket_census()?;
        self.verify_live_child()
    }
    fn observation_bindings(&mut self, profile: &crate::reconcile::LocalRehearsalProfile)
        -> std::io::Result<OwnedObservationBindings> {
        self.observation_bindings_window(profile, |_| Ok(()))
    }
    // The original binding checker owns this window. Typed retained-original
    // checks use its decoded bindings before its mandatory real post-listener.
    // There is no RPC/SQL/send work, persisted freshness or escaping capability.
    fn observation_bindings_window(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        validate: impl for<'cut> FnOnce(&mut CurrentCustodyCut<'cut>) -> std::io::Result<()>)
        -> std::io::Result<OwnedObservationBindings> {
        if let Some(held) = self.held_read_pair.as_ref().map(OwnedObservationBindings::held_copy) {
            return self.held_pair_bindings_window(profile, held, validate);
        }
        #[cfg(any(test, feature = "fp005-custody-controls"))]
        { self.custody_binding_checks += 1; }
        // Reuse the original-read owner for one full pre/post pin pair around
        // this no-RPC/no-SQL window. Both original listener boundaries retain
        // their actual Child, code/environment and global socket census checks.
        let mut original = OriginalReadCustodyCut::new(self, profile);
        original.begin_pair(OriginalReadPost::Listener)?;
        original.verify_live_listener_structure()?;
        original.decode_bindings()?;
        let bindings = original.bindings.take().ok_or_else(custody_error)?;
        let mut cut = CurrentCustodyCut::unstarted(&mut *original.owner, profile);
        cut.bindings = Some(bindings);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| validate(&mut cut)));
        // End the typed borrow before the same owner's full post-pin proof.
        // No binding can leave until post bytes and live structure both pass.
        let parts = cut.into_observation_parts();
        let after = original.finish_pair();
        match result {
            Ok(result) => { after?; result?; Ok(parts?.0) },
            Err(payload) => {
                if after.is_err() {
                    if let Some(commands) = original.owner.process.closed_commands.as_mut() {
                        commands.poisoned = true;
                    }
                }
                drop(original);
                std::panic::resume_unwind(payload)
            }
        }
    }
    // Inside an open request read pair: its full pre window decoded these
    // bindings, and its full post window rechecks every pin, the live Child,
    // both listener censuses and these same bindings before any result of the
    // pair is admitted. An inner window checks only cheap live structure.
    fn held_pair_bindings_window(&mut self, profile: &crate::reconcile::LocalRehearsalProfile,
        held: OwnedObservationBindings,
        validate: impl for<'cut> FnOnce(&mut CurrentCustodyCut<'cut>) -> std::io::Result<()>)
        -> std::io::Result<OwnedObservationBindings> {
        self.verify_held_pair_structure(profile, &held)?;
        let mut cut = CurrentCustodyCut::unstarted(self, profile);
        cut.bindings = Some(held);
        validate(&mut cut)?;
        let (bindings, incarnation) = cut.into_observation_parts()?;
        if !std::sync::Arc::ptr_eq(&incarnation, &self.incarnation) { return Err(custody_error()); }
        self.verify_held_pair_structure(profile, &bindings)?;
        Ok(bindings)
    }
    fn verify_held_pair_structure(&mut self, profile: &crate::reconcile::LocalRehearsalProfile,
        held: &OwnedObservationBindings) -> std::io::Result<()> {
        self.process.verify_retained_custody_structure()?;
        let owned = self.process.owned_custody.as_ref().ok_or_else(custody_error)?;
        if !matches!(owned.closure, OwnedClosure::Running)
            || self.process.child.try_wait()?.is_some()
            || self.process.child.id() != held.child_pid
            || self.process.url != held.endpoint
            || held.profile_digest != profile.digest() { return Err(custody_error()); }
        Ok(())
    }
    /// One request read pair (FP-058 step 4): a full pre window (all six pins,
    /// live Child, both listener censuses, decoded bindings), the read, then a
    /// full post window that must return the same bindings and incarnation.
    /// Custody windows inside the read reuse the pre bindings; if the post
    /// window refuses, nothing the read produced may be used. No nesting.
    pub(crate) fn with_owned_read_pair<T>(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        read: impl FnOnce(&mut ClosedOwnedRun) -> T) -> std::io::Result<T> {
        if self.held_read_pair.is_some() { return Err(custody_error()); }
        let incarnation = self.incarnation.clone();
        let pre = self.observation_bindings(profile)?;
        self.held_read_pair = Some(pre.held_copy());
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&mut *self)));
        self.held_read_pair = None;
        let post = self.observation_bindings(profile);
        let result = match result {
            Ok(result) => result,
            Err(payload) => {
                if post.is_err() {
                    if let Some(commands) = self.process.closed_commands.as_mut() { commands.poisoned = true; }
                }
                std::panic::resume_unwind(payload)
            }
        };
        if post? != pre || !std::sync::Arc::ptr_eq(&incarnation, &self.incarnation) {
            return Err(custody_error());
        }
        Ok(result)
    }
    /// Finalized SLOT of this held Child, only inside an open read pair. A
    /// reuse hint for an unchanged view; it admits nothing by itself.
    pub(crate) fn owned_read_pair_finalized_slot(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile) -> std::io::Result<u64> {
        let held = self.held_read_pair.as_ref().map(OwnedObservationBindings::held_copy)
            .ok_or_else(custody_error)?;
        self.verify_held_pair_structure(profile, &held)?;
        let rpc = crate::rpc::LoopbackRpc::new(&self.process.url, self.owned_observation_rpc_limits_structure()?)
            .map_err(|_| custody_error())?;
        owned_rpc_cost!(rpc.slot(0)).map_err(|_| custody_error())
    }
    /// One existing native capture between checks of the actual live profile.
    /// No historical Bank, complete index, financial or history admission.
    pub fn observe_original_index_signature_page(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        address: &crate::rpc::PubkeyBytes, config: crate::rpc::SignaturePageConfig,
        commitment: &crate::rpc::Commitment) -> std::io::Result<OwnedOriginalIndexSignaturePage> {
        let limits = self.owned_observation_rpc_limits()?;
        let bindings = self.observation_bindings(profile)?;
        let incarnation = self.incarnation.clone();
        let rpc = crate::rpc::LoopbackRpc::new(&self.process.url, limits)
            .map_err(|_| custody_error())?;
        let original = owned_rpc_cost!(rpc.native_signature_page(address, config, commitment))
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let current = self.observation_bindings(profile)?;
        if current != bindings || !std::sync::Arc::ptr_eq(&incarnation, &self.incarnation) {
            return Err(custody_error());
        }
        Ok(OwnedOriginalIndexSignaturePage { original, bindings, incarnation })
    }
    /// Revalidate a retained exchange against this same live owner and profile.
    pub fn validate_original_index_signature_page(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        observation: &OwnedOriginalIndexSignaturePage) -> std::io::Result<()> {
        if !std::sync::Arc::ptr_eq(&self.incarnation, &observation.incarnation)
            || self.observation_bindings(profile)? != observation.bindings {
            return Err(custody_error());
        }
        Ok(())
    }

    /// One existing native capture between checks of the actual live profile.
    /// No historical Bank, complete index, financial or history admission.
    pub fn observe_original_index_transaction_receipt(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        signature: &crate::rpc::SignatureBytes, commitment: &crate::rpc::Commitment) -> std::io::Result<OwnedOriginalIndexTransactionReceipt> {
        let limits = self.owned_observation_rpc_limits()?;
        let bindings = self.observation_bindings(profile)?;
        let incarnation = self.incarnation.clone();
        let rpc = crate::rpc::LoopbackRpc::new(&self.process.url, limits)
            .map_err(|_| custody_error())?;
        let original = owned_rpc_cost!(rpc.native_transaction_receipt(signature, commitment))
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let current = self.observation_bindings(profile)?;
        if current != bindings || !std::sync::Arc::ptr_eq(&incarnation, &self.incarnation) {
            return Err(custody_error());
        }
        Ok(OwnedOriginalIndexTransactionReceipt { original, bindings, incarnation })
    }
    /// Revalidate a retained exchange against this same live owner and profile.
    pub fn validate_original_index_transaction_receipt(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        observation: &OwnedOriginalIndexTransactionReceipt) -> std::io::Result<()> {
        if !std::sync::Arc::ptr_eq(&self.incarnation, &observation.incarnation)
            || self.observation_bindings(profile)? != observation.bindings {
            return Err(custody_error());
        }
        Ok(())
    }
    /// One custody-bound status diagnostic. It is not a finality or admission
    /// proof and cannot replace the original transaction receipt above.
    pub fn observe_index_signature_status_diagnostic(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile,
        signature:&crate::rpc::SignatureBytes) -> std::io::Result<crate::rpc::SignatureSnapshot> {
        let limits=self.owned_observation_rpc_limits()?;
        let bindings=self.observation_bindings(profile)?;
        let incarnation=self.incarnation.clone();
        let rpc=crate::rpc::LoopbackRpc::new(&self.process.url,limits).map_err(|_|custody_error())?;
        let observed=owned_rpc_cost!(rpc.signature_statuses(&[*signature])).map_err(|_|custody_error());
        #[cfg(test)] original_cut_native_matrix_tests::after_native_read(self);
        let current=self.observation_bindings(profile)?;
        if current!=bindings || !std::sync::Arc::ptr_eq(&incarnation,&self.incarnation) {
            return Err(custody_error());
        }
        observed
    }

    /// One existing native capture between checks of the actual live profile.
    /// No historical Bank, complete index, financial or history admission.
    pub fn observe_original_index_block_receipt(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        slot: u64, commitment: &crate::rpc::Commitment) -> std::io::Result<OwnedOriginalIndexBlockReceipt> {
        let limits = self.owned_observation_rpc_limits()?;
        let bindings = self.observation_bindings(profile)?;
        let incarnation = self.incarnation.clone();
        let rpc = crate::rpc::LoopbackRpc::new(&self.process.url, limits)
            .map_err(|_| custody_error())?;
        let original = owned_rpc_cost!(rpc.native_block_receipt(slot, commitment))
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let current = self.observation_bindings(profile)?;
        if current != bindings || !std::sync::Arc::ptr_eq(&incarnation, &self.incarnation) {
            return Err(custody_error());
        }
        Ok(OwnedOriginalIndexBlockReceipt { original, bindings, incarnation })
    }
    /// Revalidate a retained exchange against this same live owner and profile.
    pub fn validate_original_index_block_receipt(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        observation: &OwnedOriginalIndexBlockReceipt) -> std::io::Result<()> {
        if !std::sync::Arc::ptr_eq(&self.incarnation, &observation.incarnation)
            || self.observation_bindings(profile)? != observation.bindings {
            return Err(custody_error());
        }
        Ok(())
    }

    /// One existing native capture between checks of the actual live profile.
    /// No historical Bank, complete index, financial or history admission.
    pub fn observe_original_index_program_accounts(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        program: &crate::rpc::PubkeyBytes, minimum: u64) -> std::io::Result<OwnedOriginalIndexProgramAccounts> {
        let limits = self.owned_observation_rpc_limits()?;
        let bindings = self.observation_bindings(profile)?;
        let incarnation = self.incarnation.clone();
        let rpc = crate::rpc::LoopbackRpc::new(&self.process.url, limits)
            .map_err(|_| custody_error())?;
        let original = owned_rpc_cost!(rpc.native_program_accounts(program, minimum))
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let current = self.observation_bindings(profile)?;
        if current != bindings || !std::sync::Arc::ptr_eq(&incarnation, &self.incarnation) {
            return Err(custody_error());
        }
        Ok(OwnedOriginalIndexProgramAccounts { original, bindings, incarnation })
    }
    /// Revalidate a retained exchange against this same live owner and profile.
    pub fn validate_original_index_program_accounts(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        observation: &OwnedOriginalIndexProgramAccounts) -> std::io::Result<()> {
        if !std::sync::Arc::ptr_eq(&self.incarnation, &observation.incarnation)
            || self.observation_bindings(profile)? != observation.bindings {
            return Err(custody_error());
        }
        Ok(())
    }

    /// Capture only from this actual held Child's listener, using current RPC limits.
    pub fn observe_original_demo_context(&mut self, profile: &crate::reconcile::LocalRehearsalProfile,
        deploy_slot: u64, minimum: u64) -> std::io::Result<OwnedOriginalDemoContext> {
        let mut cut = OriginalReadCustodyCut::new(self, profile);
        let original = cut.context(deploy_slot, minimum)?;
        let (bindings, incarnation) = cut.into_parts()?;
        Ok(OwnedOriginalDemoContext { original, bindings, incarnation })
    }
    /// One existing finalized union capture; no Store, send or history activation.
    pub fn observe_original_demo_snapshot(&mut self, profile: &crate::reconcile::LocalRehearsalProfile,
        deploy_slot: u64, minimum: u64, request: &crate::reconcile::ReconcileRequest)
        -> std::io::Result<OwnedOriginalDemoSnapshot> {
        let mut cut = OriginalReadCustodyCut::new(self, profile);
        let original = original_read_refusal(OriginalReadRefusal::DemoSnapshotCapture,
            cut.snapshot(deploy_slot, minimum, request))?;
        let (bindings, incarnation) = original_read_refusal(OriginalReadRefusal::DemoSnapshotIntoParts,
            cut.into_parts())?;
        Ok(OwnedOriginalDemoSnapshot { original, bindings, incarnation })
    }
    /// Capture the original union, then actual latest blockhash and HEIGHT.
    /// The latter has a server-enforced floor and no invented response SLOT.
    pub fn observe_original_demo_preparation(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile, deploy_slot: u64,
        read: &crate::reconcile::ReconcileRequest) -> std::io::Result<OwnedOriginalDemoPreparation> {
        let mut cut = OriginalReadCustodyCut::new(self, profile);
        let (original, latest, height) = original_read_refusal(OriginalReadRefusal::DemoPreparationCapture,
            cut.preparation(deploy_slot, read))?;
        let (bindings, incarnation) = original_read_refusal(OriginalReadRefusal::DemoPreparationIntoParts,
            cut.into_parts())?;
        let snapshot = OwnedOriginalDemoSnapshot { original, bindings, incarnation };
        Ok(OwnedOriginalDemoPreparation { snapshot, latest, height })
    }
    /// A new FIRST is written only from a confirmed lifetime with room for the
    /// observed browser and POST path. An old FIRST is never refreshed here.
    pub(crate) fn observe_original_demo_pre_first(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile, deploy_slot: u64,
        read: &crate::reconcile::ReconcileRequest) -> std::io::Result<OwnedOriginalDemoPreparation> {
        const MINIMUM_HEIGHT_RESERVE: u64 = 128;
        for _ in 0..2 {
            let original=self.observe_original_demo_preparation(profile,deploy_slot,read)?;
            let remaining=original.latest().latest().last_valid_block_height.checked_sub(original.height().height());
            if remaining.is_some_and(|height|height>=MINIMUM_HEIGHT_RESERVE) {return Ok(original);}
        }
        Err(custody_error())
    }
    /// Read fresh native HEIGHT under the retained actual union's bank SLOT.
    /// Custody is checked on both sides of the sole concrete LoopbackRpc call.
    pub(crate) fn observe_original_demo_attempt_height(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        snapshot: &OwnedOriginalDemoSnapshot) -> std::io::Result<crate::rpc::NativeOriginalBlockHeight> {
        original_read_refusal(OriginalReadRefusal::DemoSnapshotValidate,
            self.validate_original_demo_snapshot(profile,snapshot))?;
        let rpc = crate::rpc::LoopbackRpc::new(&self.process.url,self.owned_observation_rpc_limits()?)
            .map_err(|_|custody_error())?;
        let height = original_read_refusal(OriginalReadRefusal::DemoAttemptHeight,
            rpc.original_block_height(snapshot.original().snapshot().context().context_slot())
                .map_err(|_|custody_error()))?;
        original_read_refusal(OriginalReadRefusal::DemoSnapshotValidate,
            self.validate_original_demo_snapshot(profile,snapshot))?;
        Ok(height)
    }
    /// Retain the Sender's snapshot, validation and fresh HEIGHT inside one
    /// complete pre/post custody pair, ending before the protected SQL commit.
    pub(crate) fn observe_original_demo_attempt_snapshot_and_height(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile, deploy_slot:u64, minimum:u64,
        read:&crate::reconcile::ReconcileRequest)
        ->std::io::Result<(OwnedOriginalDemoSnapshot,crate::rpc::NativeOriginalBlockHeight)> {
        self.with_owned_read_pair(profile,|owner| {
            let original=owner.observe_original_demo_snapshot(profile,deploy_slot,minimum,read)?;
            owner.validate_original_demo_snapshot(profile,&original)?;
            let height=owner.observe_original_demo_attempt_height(profile,&original)?;
            #[cfg(test)] original_cut_native_matrix_tests::after_native_read(owner);
            Ok((original,height))
        }).and_then(|result|result)
    }
    /// Refresh the held preparation's HEIGHT within one full pre/post pin pair.
    /// Caller custody and every typed original check still run inside the pair.
    pub(crate) fn refresh_original_demo_preparation_height_with_custody(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile,
        preparation:&OwnedOriginalDemoPreparation,
        validate:impl FnOnce(&mut ClosedOwnedRun)->std::io::Result<()>)
        ->std::io::Result<crate::rpc::NativeOriginalBlockHeight> {
        self.with_owned_read_pair(profile,|owner| {
            validate(owner)?;
            owner.validate_original_demo_preparation(profile,preparation)?;
            let height=owner.observe_original_demo_preparation_height(profile,preparation)?;
            #[cfg(test)] original_cut_native_matrix_tests::after_native_read(owner);
            Ok(height)
        }).and_then(|result|result)
    }
    /// Refresh actual HEIGHT for every owned prepare/retry. The original union
    /// and latest blockhash stay retained; the Store owns lifetime refusal.
    pub(crate) fn observe_original_demo_preparation_height(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        preparation: &OwnedOriginalDemoPreparation)
        -> std::io::Result<crate::rpc::NativeOriginalBlockHeight> {
        self.validate_original_demo_preparation(profile, preparation)?;
        let rpc = crate::rpc::LoopbackRpc::new(&self.process.url, self.owned_observation_rpc_limits()?)
            .map_err(|_| custody_error())?;
        let height = rpc.original_confirmed_user_height(preparation.latest().latest().context_slot)
            .map_err(|_| custody_error())?;
        self.validate_original_demo_preparation(profile, preparation)?;
        Ok(height)
    }
    pub(crate) fn validate_original_demo_preparation(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        preparation: &OwnedOriginalDemoPreparation) -> std::io::Result<()> {
        self.validate_original_demo_snapshot(profile, &preparation.snapshot)?;
        let exchange = preparation.snapshot.original().exchange();
        let latest = &preparation.latest;
        let height = &preparation.height;
        if latest.endpoint() != exchange.endpoint() || height.endpoint() != exchange.endpoint()
            || latest.transport() != exchange.transport() || height.transport() != exchange.transport()
            || latest.min_context_slot() != preparation.snapshot.original().snapshot().context().context_slot()
            || height.min_context_slot() != latest.latest().context_slot
            || latest.latest().context_slot < latest.min_context_slot()
            || height.height() > latest.latest().last_valid_block_height {
            return Err(custody_error());
        }
        self.validate_original_demo_snapshot(profile, &preparation.snapshot)
    }
    /// Revalidate this exact process incarnation and its live original bindings.
    /// A matching Arc alone does not establish current retained custody.
    pub fn validate_original_demo_context(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        observation: &OwnedOriginalDemoContext) -> std::io::Result<()> {
        if !self.owns_original_context(observation) { return Err(custody_error()); }
        if self.observation_bindings(profile)? != observation.bindings {
            return Err(custody_error());
        }
        Ok(())
    }
    /// Revalidate a held union before using it; no issuer or history activation.
    pub fn validate_original_demo_snapshot(&mut self,
        profile: &crate::reconcile::LocalRehearsalProfile,
        observation: &OwnedOriginalDemoSnapshot) -> std::io::Result<()> {
        if !self.owns_original_snapshot(observation) { return Err(custody_error()); }
        if self.observation_bindings(profile)? != observation.bindings {
            return Err(custody_error());
        }
        Ok(())
    }

    // Only prospective same-owner consumers may compare incarnation; never an issuer.
    pub(crate) fn owns_original_context(&self, observation: &OwnedOriginalDemoContext) -> bool {
        std::sync::Arc::ptr_eq(&self.incarnation, &observation.incarnation)
    }
    pub(crate) fn owns_original_snapshot(&self, observation: &OwnedOriginalDemoSnapshot) -> bool {
        std::sync::Arc::ptr_eq(&self.incarnation, &observation.incarnation)
    }
}

// BEGIN FP005 ORIGINAL READ FULL PIN CONTROLS.
#[cfg(test)]
mod original_read_full_pin_tests {
    use super::*;
    use std::os::unix::fs::symlink;
    fn six_paths(run: &ClosedOwnedRun) -> Vec<PathBuf> {
        let launch = run.process.original_launch.as_ref().unwrap();
        let owned = run.process.owned_custody.as_ref().unwrap();
        vec![launch.config.path.clone(), launch.elf.path.clone(), launch.adapter.path.clone(),
            launch.executable.file.path.clone(), owned.public_genesis.path.clone(), owned.source_genesis.path.clone()]
    }
    #[test]
    fn all_six_actual_bytes_remain_load_bearing() {
        for index in 0..6 {
            let run = super::retained_owned_run_tests::fake_owned();
            let path = six_paths(&run)[index].clone();
            let bytes = fs::read(&path).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            let mut changed=bytes.clone(); changed[0]^=1; fs::write(&path,changed).unwrap();
            assert!(run.process.verify_retained_file_pins().is_err(), "FULL_PIN_BYTES_REQUIRED");
            assert!(run.process.verify_retained_custody().is_err(), "PUBLIC_FULL_CHECK_REQUIRED");
        }
    }
    #[test]
    fn same_bytes_new_inode_and_alias_refuse() {
        let run = super::retained_owned_run_tests::fake_owned();
        let launch = run.process.original_launch.as_ref().unwrap();
        let path = launch.executable.file.path.clone();
        let replacement=run.directory().join("synthetic-replacement");
        fs::write(&replacement, fs::read(&path).unwrap()).unwrap();
        fs::set_permissions(&replacement, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(!same_file(&fs::metadata(&path).unwrap(), &fs::metadata(&replacement).unwrap()),
            "FULL_PIN_INODE_REQUIRED");
        fs::remove_file(&launch.executable.alias).unwrap();
        symlink(&replacement, &launch.executable.alias).unwrap();
        assert!(run.process.verify_retained_file_pins().is_err(), "FULL_PIN_ALIAS_REQUIRED");
    }
    #[test]
    fn sha_is_checked_even_when_retained_identity_is_unchanged() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        let pin=&mut run.process.original_launch.as_mut().unwrap().config;
        pin.digest[0]^=1;
        assert!(pin.verify().is_err(), "FULL_PIN_SHA_REQUIRED");
    }
    #[test]
    fn mutate_then_restore_still_refuses_original_identity() {
        let run = super::retained_owned_run_tests::fake_owned();
        let path=six_paths(&run)[0].clone(); let bytes=fs::read(&path).unwrap();
        let mut changed=bytes.clone(); changed[0]^=1; fs::write(&path,changed).unwrap();
        fs::write(&path,bytes).unwrap();
        assert!(run.process.verify_retained_file_pins().is_err(), "FULL_PIN_RESTORE_IDENTITY_REQUIRED");
    }
}
// END FP005 ORIGINAL READ FULL PIN CONTROLS.

#[cfg(test)]
mod closed_observer_tests {
    use super::*;
    fn row(pid: u32, name: &str) -> Vec<u8> {
        format!("p{pid}\0\nf7\0tIPv4\0PTCP\0n{name}\0TST=LISTEN\0\n").into_bytes()
    }
    #[test]
    fn synthetic_kernel_record_accepts_one_exact_owned_listener() {
        assert!(exact_owned_rpc_listener(&row(42,"127.0.0.1:18899"),42,18899).is_ok());
    }
    #[test]
    fn foreign_pid_cannot_issue_owned_listener() {
        assert!(exact_owned_rpc_listener(&row(43,"127.0.0.1:18899"),42,18899).is_err(),
            "OWNED_RPC_LISTENER_CHILD_REQUIRED");
    }
    #[test]
    fn listener_requires_process_record() {
        let bytes = row(42,"127.0.0.1:18899");
        assert!(exact_owned_rpc_listener(&bytes[5..],42,18899).is_err());
    }
    #[test]
    fn second_process_and_listener_are_refused() {
        let bytes = row(42,"127.0.0.1:18899");
        let mut two = bytes.clone(); two.extend_from_slice(&bytes);
        assert!(exact_owned_rpc_listener(&two,42,18899).is_err());
        let mut two = bytes.clone(); two.extend_from_slice(&bytes[5..]);
        assert!(exact_owned_rpc_listener(&two,42,18899).is_err());
    }
    #[test]
    fn wildcard_ipv6_and_other_port_are_refused() {
        for name in ["*:18899","[::1]:18899","127.0.0.1:18900"] {
            assert!(exact_owned_rpc_listener(&row(42,name),42,18899).is_err());
        }
    }
    #[test]
    fn udp_established_and_missing_field_are_refused() {
        let bytes=String::from_utf8(row(42,"127.0.0.1:18899")).unwrap();
        for value in [bytes.replace("PTCP","PUDP"),bytes.replace("ST=LISTEN","ST=ESTABLISHED"),
            bytes.replace("tIPv4\0","")] {
            assert!(exact_owned_rpc_listener(value.as_bytes(),42,18899).is_err());
        }
    }
    #[test]
    fn duplicate_unknown_and_empty_fields_are_refused() {
        let bytes=String::from_utf8(row(42,"127.0.0.1:18899")).unwrap();
        for value in [bytes.replace("tIPv4\0","tIPv4\0tIPv4\0"),
            bytes.replace("tIPv4\0","zunknown\0"),bytes.replace("tIPv4\0","\0")] {
            assert!(exact_owned_rpc_listener(value.as_bytes(),42,18899).is_err());
        }
    }
    #[test]
    fn noncanonical_pid_fd_and_invalid_framing_are_refused() {
        let bytes=String::from_utf8(row(42,"127.0.0.1:18899")).unwrap();
        for value in [bytes.replace("p42","p042"),bytes.replace("f7","f07"),
            bytes.trim_end_matches('\n').to_owned(),bytes.replace("\0\n","\n")] {
            assert!(exact_owned_rpc_listener(value.as_bytes(),42,18899).is_err());
        }
    }
    #[test]
    fn missing_empty_and_oversized_records_are_refused() {
        for bytes in [Vec::new(),b"p42\0\n".to_vec(),vec![b'x';OBSERVER_LSOF_LIMIT+1]] {
            assert!(exact_owned_rpc_listener(&bytes,42,18899).is_err());
        }
    }
    #[test]
    fn closed_environment_is_explicit_and_contains_only_public_paths() {
        let mut command=Command::new("/bin/sleep");
        configure_closed_environment(&mut command,Path::new("/owned-public-root"),None);
        let env: std::collections::BTreeMap<_,_> = command.get_envs()
            .map(|(k,v)|(k.to_string_lossy().into_owned(),v.unwrap().to_string_lossy().into_owned())).collect();
        assert_eq!(env.len(),6);
        assert_eq!(env["PATH"],"/usr/bin:/bin:/usr/sbin:/sbin");
        assert_eq!(env["HOME"],"/owned-public-root/public-home");
        assert_eq!(env["TMPDIR"],"/owned-public-root/public-tmp");
        assert_eq!(env["LANG"],"C"); assert_eq!(env["LC_ALL"],"C"); assert_eq!(env["TZ"],"UTC");
        assert!(!env.contains_key("DYLD_INSERT_LIBRARIES"));
        assert!(!env.contains_key("LD_PRELOAD"));
    }
    #[test]
    fn restart_reuses_pinned_adapter_and_public_environment() {
        let run=super::retained_owned_run_tests::fake_owned();
        let launch=run.process.original_launch.as_ref().unwrap();
        let command=launch.command(ValidatorLaunchMode::OwnedRestart);
        let env: std::collections::BTreeMap<_,_>=command.get_envs().map(|(k,v)|(k.to_owned(),v.map(|v|v.to_owned()))).collect();
        assert_eq!(env.len(),7);
        assert_eq!(env[std::ffi::OsStr::new(local_runtime().preload)],Some(launch.adapter.path.clone().into_os_string()));
        assert_eq!(env[std::ffi::OsStr::new("HOME")],Some(launch.root.join("public-home").into_os_string()));
        assert_eq!(env[std::ffi::OsStr::new("TMPDIR")],Some(launch.root.join("public-tmp").into_os_string()));
        launch.environment.verify(&launch.root).unwrap();
    }
    #[test]
    fn utc_sleep_consumes_the_same_probe_deadline() {
        assert_eq!(checked_observer_elapsed(Duration::from_millis(10),Duration::from_secs(10)).unwrap(),Duration::from_secs(10));
    }
    #[test]
    fn subdeadline_clock_skew_is_refused() {
        assert!(checked_observer_elapsed(Duration::from_millis(10),Duration::from_millis(1500)).is_err());
        assert!(checked_observer_elapsed(Duration::from_millis(1500),Duration::from_millis(10)).is_err());
    }
    #[test]
    fn near_equal_clocks_take_the_maximum() {
        assert_eq!(checked_observer_elapsed(Duration::from_millis(50),Duration::from_millis(100)).unwrap(),Duration::from_millis(100));
    }
}

// One command-custody owner covers preparation and every kernel query. A
// timeout is refusal; it never authorizes dropping an unreaped actual Child.
const CLOSED_PRELAUNCH_OUTPUT_LIMIT: usize = 64 * 1024;
const CLOSED_PRELAUNCH_TIMEOUT: Duration = Duration::from_secs(30);
struct ClosedCommandOwner {
    root: PathBuf,
    root_identity: DirectoryIdentity,
    environment: ClosedEnvironment,
    observer_probes: Vec<OwnedLsofChild>,
    poisoned: bool,
    cleanup_root: bool,
    // A real, already reaped preparation child permits safe movement of the
    // public validator Child into conservative retention on whole-owner Drop.
    reaped_placeholder: Option<Child>,
    #[cfg(test)]
    cleanup_deadline: Option<ObserverDeadline>,
}
struct RetainedClosedOwner { child: Child, commands: ClosedCommandOwner, validator_group: RegisteredValidatorGroup }
struct OwnedLsofChild {
    child: Child,
    closed: bool,
    output: ObserverOutput,
}
impl OwnedLsofChild {
    fn finish(&mut self, deadline: &ObserverDeadline, limit: Duration) -> std::io::Result<()> {
        if self.closed { return Ok(()); }
        if deadline.elapsed_for(limit)? >= limit {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut,
                "owned command closure UNKNOWN; actual Child retained"));
        }
        if self.child.try_wait()?.is_none() {
            // Child::kill targets this held Child. No PID lookup or nested
            // TERM helper can acquire authority or lose another Child handle.
            if let Err(error) = self.child.kill() {
                if self.child.try_wait()?.is_none() { return Err(error); }
            }
        }
        loop {
            if self.child.try_wait()?.is_some() {
                self.child.wait()?;
                self.closed = true;
                return Ok(());
            }
            if deadline.elapsed_for(limit)? >= limit {
                return Err(std::io::Error::new(std::io::ErrorKind::TimedOut,
                    "owned command closure UNKNOWN; actual Child retained"));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
impl ClosedCommandOwner {
    fn new(root: &Path, cleanup_root: bool) -> std::io::Result<Self> {
        Ok(Self { root: root.to_path_buf(), root_identity: DirectoryIdentity::capture(root)?,
            environment: ClosedEnvironment::capture(root)?,
            observer_probes: Vec::new(), poisoned: false, cleanup_root,
            reaped_placeholder: None,
            #[cfg(test)] cleanup_deadline: None })
    }
    fn healthy(&self) -> std::io::Result<()> {
        if self.poisoned || !self.observer_probes.is_empty() { return Err(custody_error()); }
        self.root_identity.verify(&self.root)?;
        self.environment.verify(&self.root)
    }
    fn execute(&mut self, command: &mut Command, adapter: Option<&Path>, cap: usize,
        limit: Duration) -> std::io::Result<std::process::Output> {
        let deadline = ObserverDeadline::start();
        self.execute_until(command, adapter, cap, limit, &deadline)
    }
    fn execute_until(&mut self, command: &mut Command, adapter: Option<&Path>, cap: usize,
        limit: Duration, deadline: &ObserverDeadline) -> std::io::Result<std::process::Output> {
        #[cfg(test)]
        { self.execute_until_shared(command, adapter, cap, limit, deadline, None) }
        #[cfg(not(test))]
        { self.execute_until_shared(command, adapter, cap, limit, deadline) }
    }
    fn execute_until_shared(&mut self, command: &mut Command, adapter: Option<&Path>, cap: usize,
        limit: Duration, deadline: &ObserverDeadline,
        #[cfg(test)] mut after_spawn: Option<&mut dyn FnMut(u32) -> std::io::Result<()>>,
    ) -> std::io::Result<std::process::Output> {
        self.healthy()?;
        if deadline.elapsed_for(limit)? >= limit.saturating_sub(Duration::from_millis(250)) {
            return original_read_refusal(OriginalReadRefusal::CommandPreBudget, Err(custody_error()));
        }
        let path = self.root.join(format!("owned-command-{}-{}.out", std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| custody_error())?.as_nanos()));
        let file = fs::OpenOptions::new().read(true).write(true).create_new(true)
            .mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&path)?;
        let identity = file.metadata()?;
        let output = ObserverOutput { path, file, identity, remove: true, cap };
        output.verify()?;
        configure_closed_environment(command, &self.root, adapter);
        command.stdin(Stdio::null()).stdout(Stdio::from(output.file.try_clone()?))
            .stderr(Stdio::from(output.file.try_clone()?));
        let child = command.spawn()?;
        let mut probe = OwnedLsofChild { child, closed: false, output };
        probe.output.remove = false;
        self.observer_probes.push(probe); // custody exists before the first poll
        let mut query = || -> std::io::Result<std::process::Output> {
            #[cfg(test)]
            if let Some(callback) = after_spawn.as_mut() {
                if deadline.elapsed_for(limit)? >= limit.saturating_sub(Duration::from_millis(250)) {
                    return Err(custody_error());
                }
                let held_pid = self.observer_probes[0].child.id();
                callback(held_pid)?;
                if deadline.elapsed_for(limit)? >= limit.saturating_sub(Duration::from_millis(250)) {
                    return Err(custody_error());
                }
            }
            let probe = &mut self.observer_probes[0];
            loop {
                probe.output.verify()?;
                self.root_identity.verify(&self.root)?;
                if deadline.elapsed_for(limit)? >= limit.saturating_sub(Duration::from_millis(250)) {
                    return original_read_refusal(OriginalReadRefusal::CommandQueryBudget,
                        Err(std::io::Error::new(std::io::ErrorKind::TimedOut,
                            "owned command query timed out")));
                }
                if let Some(status) = probe.child.try_wait()? {
                    probe.child.wait()?;
                    probe.closed = true;
                    let before = probe.output.verify()?;
                    probe.output.file.seek(SeekFrom::Start(0))?;
                    let mut bytes = Vec::new();
                    (&mut probe.output.file).take(cap as u64 + 1).read_to_end(&mut bytes)?;
                    if bytes.len() > cap || bytes.len() as u64 != before.len()
                        || !stable_file(&before, &probe.output.verify()?) { return Err(custody_error()); }
                    self.root_identity.verify(&self.root)?;
                    return Ok(std::process::Output { status, stdout: bytes, stderr: Vec::new() });
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        #[cfg(test)]
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(query));
        #[cfg(not(test))]
        let result = query();
        // A refusal retains this same Child/output unless terminal custody is
        // actually proved. There is no Drop polling or detached signal helper.
        let closure_failed = self.observer_probes[0].finish(deadline, limit).is_err();
        if closure_failed {
            self.poisoned = true;
            #[cfg(test)]
            if let Err(payload) = result {
                self.retain_unknown();
                std::panic::resume_unwind(payload);
            }
            return original_read_refusal(OriginalReadRefusal::CommandClosure, Err(custody_error()));
        }
        self.release_reaped();
        #[cfg(test)]
        {
            match result {
                Ok(result) => {
                    if deadline.elapsed_for(limit)? >= limit {
                        return original_read_refusal(OriginalReadRefusal::CommandFinalBudget, Err(custody_error()));
                    }
                    result
                }
                Err(payload) => std::panic::resume_unwind(payload),
            }
        }
        #[cfg(not(test))]
        {
            if deadline.elapsed_for(limit)? >= limit {
                return original_read_refusal(OriginalReadRefusal::CommandFinalBudget, Err(custody_error()));
            }
            result
        }
    }
    fn release_reaped(&mut self) {
        let mut remaining = Vec::new();
        for mut probe in self.observer_probes.drain(..) {
            if probe.closed {
                probe.output.remove = true;
                self.reaped_placeholder = Some(probe.child);
            } else { remaining.push(probe); }
        }
        self.observer_probes = remaining;
    }
    fn close_observer_probes(&mut self) -> std::io::Result<()> {
        #[cfg(test)]
        let deadline = self.cleanup_deadline.take().unwrap_or_else(ObserverDeadline::start);
        #[cfg(not(test))]
        let deadline = ObserverDeadline::start();
        for probe in &mut self.observer_probes {
            if probe.finish(&deadline, OBSERVER_LSOF_TIMEOUT).is_err() {
                self.poisoned = true;
                self.release_reaped();
                return Err(custody_error());
            }
        }
        self.release_reaped();
        self.poisoned = !self.observer_probes.is_empty();
        if self.poisoned { Err(custody_error()) } else { Ok(()) }
    }
    fn retain_unknown(&mut self) {
        self.cleanup_root = false;
        self.poisoned = true;
        // Intentional fail-closed retention, without a registry/new manager.
        // After Drop no usable retry owner or terminal/cleanup claim exists.
        let unresolved = std::mem::take(&mut self.observer_probes);
        let _ = Box::leak(Box::new((unresolved, self.root.clone())));
        eprintln!("closed command custody UNKNOWN: actual handles and root retained");
    }
}
impl Drop for ClosedCommandOwner {
    fn drop(&mut self) {
        if self.close_observer_probes().is_err() { self.retain_unknown(); return; }
        if self.cleanup_root && self.root_identity.verify(&self.root).is_ok() {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}
impl ObserverDeadline {
    fn elapsed_for(&self, limit: Duration) -> std::io::Result<Duration> {
        let monotonic = self.instant.elapsed();
        let wall = original_read_refusal(OriginalReadRefusal::ClockBackwards,
            SystemTime::now().duration_since(self.utc).map_err(|_| custody_error()))?;
        let elapsed = monotonic.max(wall);
        if elapsed < limit && monotonic.abs_diff(wall) > Duration::from_secs(1) {
            return original_read_refusal(OriginalReadRefusal::ClockSkew, Err(custody_error()));
        }
        Ok(elapsed)
    }
}
impl ValidatorProcess {
    fn close_observer_probes(&mut self) -> std::io::Result<()> {
        self.closed_commands.as_mut().ok_or_else(custody_error)?.close_observer_probes()
    }
    fn retain_unknown_closed_owner(&mut self) -> Option<&'static mut RetainedClosedOwner> {
        if let Some(mut owner) = self.closed_commands.take() {
            owner.cleanup_root = false;
            owner.poisoned = true;
            // Every production closed launcher completes real preparation
            // commands before issuing ValidatorProcess, supplying this slot.
            if let Some(reaped) = owner.reaped_placeholder.take() {
                let child = std::mem::replace(&mut self.child, reaped);
                let group = std::mem::replace(&mut self.validator_group, RegisteredValidatorGroup::Unregistered);
                let retained = Box::leak(Box::new(RetainedClosedOwner { child, commands: owner, validator_group: group }));
                eprintln!("closed validator custody UNKNOWN: entire actual owner retained");
                return Some(retained);
            } else {
                // This cannot occur on the native issuer; cfg fixtures must
                // seed the real reaped slot before testing this Drop branch.
                owner.retain_unknown();
                let _ = Box::leak(Box::new(owner));
                eprintln!("closed validator UNKNOWN: missing real reaped retention slot");
            }
        }
        None
    }
    fn closed_socket_census(&mut self) -> std::io::Result<()> {
        if self.child.try_wait()?.is_some() { return Err(custody_error()); }
        let pid = self.child.id();
        let port = self.original_launch.as_ref().ok_or_else(custody_error)?.port;
        let owner = self.closed_commands.as_mut().ok_or_else(custody_error)?;
        let deadline = ObserverDeadline::start();
        let mut all = observer_lsof_command();
        all.args(["-nP", "-a", "-p", &pid.to_string(), "-i", "-Ts", "-F0pftPnT"]);
        #[cfg(feature = "fp005-custody-controls")]
        let all_cost_deadline = ObserverDeadline::start();
        let output = owner.execute_until(&mut all, None, OBSERVER_LSOF_LIMIT,
            OBSERVER_LSOF_TIMEOUT, &deadline);
        #[cfg(feature = "fp005-custody-controls")]
        {
            match all_cost_deadline.elapsed() {
                Ok(elapsed) => {
                    owned_read_cost::add(|cost| { cost.lsof_n += 1; cost.lsof_ns += elapsed.as_nanos(); });
                    let _ = writeln!(std::io::stderr().lock(),
                        "FP005_CLOSED_SOCKET_QUERY_COST kind=all-self-inet elapsed_ns={}",
                        elapsed.as_nanos());
                }
                Err(_) => {
                    let _ = writeln!(std::io::stderr().lock(),
                        "FP005_CLOSED_SOCKET_QUERY_COST kind=all-self-inet elapsed_ns=UNKNOWN");
                }
            }
        }
        let output = original_read_refusal(OriginalReadRefusal::SocketAllCommand, output)?;
        #[cfg(test)] closed_kernel_format_positive_tests::record(&all, &output);
        if !output.status.success() {
            let _ = writeln!(std::io::stderr().lock(), "{}",
                closed_socket_status_diagnostic(OriginalReadRefusal::SocketAllStatus, &output));
            return original_read_refusal(OriginalReadRefusal::SocketAllStatus, Err(custody_error()));
        }
        let census = admit_closed_socket_census(&output.stdout, pid);
        if census.is_err() {
            let _ = writeln!(std::io::stderr().lock(), "{}", closed_socket_format_diagnostic(&output, pid));
        }
        original_read_refusal(OriginalReadRefusal::SocketAllFormat, census)?;
        let first_socket_output = output;
        let mut listener = observer_lsof_command();
        listener.args(["-nP", "-a", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Ts", "-F0pftPnT"]);
        #[cfg(feature = "fp005-custody-controls")]
        let listener_cost_deadline = ObserverDeadline::start();
        let output = owner.execute_until(&mut listener, None, OBSERVER_LSOF_LIMIT,
            OBSERVER_LSOF_TIMEOUT, &deadline);
        #[cfg(feature = "fp005-custody-controls")]
        {
            match listener_cost_deadline.elapsed() {
                Ok(elapsed) => {
                    owned_read_cost::add(|cost| { cost.lsof_n += 1; cost.lsof_ns += elapsed.as_nanos(); });
                    let _ = writeln!(std::io::stderr().lock(),
                        "FP005_CLOSED_SOCKET_QUERY_COST kind=global-rpc-listen elapsed_ns={}",
                        elapsed.as_nanos());
                }
                Err(_) => {
                    let _ = writeln!(std::io::stderr().lock(),
                        "FP005_CLOSED_SOCKET_QUERY_COST kind=global-rpc-listen elapsed_ns=UNKNOWN");
                }
            }
        }
        let output = original_read_refusal(OriginalReadRefusal::SocketListenerCommand, output)?;
        #[cfg(test)] closed_kernel_format_positive_tests::record(&listener, &output);
        if !output.status.success() {
            let _ = writeln!(std::io::stderr().lock(), "{}",
                closed_first_socket_listener_diagnostic(&first_socket_output, pid, port));
            let _ = writeln!(std::io::stderr().lock(), "{}",
                closed_socket_status_diagnostic(OriginalReadRefusal::SocketListenerStatus, &output));
            let _ = writeln!(std::io::stderr().lock(), "FP005_CLOSED_SOCKET_OWNER_LOG phase=socket-listener-status {}",
                startup_error_category(&owner.root));
            return original_read_refusal(OriginalReadRefusal::SocketListenerStatus, Err(custody_error()));
        }
        original_read_refusal(OriginalReadRefusal::SocketListenerFormat,
            exact_owned_rpc_listener(&output.stdout, pid, port))?;
        if self.child.try_wait()?.is_some() { return Err(custody_error()); }
        Ok(())
    }
}
// Failed SAME closed-query status only. The existing owner has already merged
// stdout/stderr and bounded the bytes; no raw output or command data is emitted.
fn closed_socket_status_diagnostic(phase: OriginalReadRefusal,
    output: &std::process::Output) -> String {
    use std::os::unix::process::ExitStatusExt;
    let code = output.status.code().map_or_else(|| "UNKNOWN".to_owned(), |code| code.to_string());
    let signal = output.status.signal().map_or_else(|| "UNKNOWN".to_owned(), |signal| signal.to_string());
    format!("FP005_CLOSED_SOCKET_STATUS phase={} code={} signal={} output_bytes={} output_sha256={:x}",
        phase.label(), code, signal, output.stdout.len(), Sha256::digest(&output.stdout))
}

// Diagnostic only: classify the SAME already-reaped PID-scoped kernel output.
// The existing census/parser owns validation; no raw bytes, endpoint or issuer.
fn closed_first_socket_listener_diagnostic(output: &std::process::Output,
    pid: u32, port: u16) -> String {
    let state = if !output.status.success()
        || exact_owned_socket_census(&output.stdout, pid).is_err() {
        "UNKNOWN"
    } else {
        let mut records = output.stdout.split_inclusive(|byte| *byte == b'\n')
            .filter(|record| *record != b"\n");
        let owner = records.next().unwrap(); // Validated canonical process record.
        let mut listeners = 0;
        let mut incomplete_tcp = false;
        for record in records {
            // Framing was validated by the complete existing census above.
            let fields: Vec<_> = record[..record.len()-2].split(|byte| *byte == 0).collect();
            if fields.contains(&b"PTCP".as_slice())
                && !matches!(exact_owned_tcp_info(&fields), Ok(Some(_))) {
                incomplete_tcp = true;
            }
            let mut candidate = Vec::with_capacity(owner.len()+record.len());
            candidate.extend_from_slice(owner);
            candidate.extend_from_slice(record);
            if exact_owned_rpc_listener(&candidate, pid, port).is_ok() { listeners += 1; }
        }
        match listeners {
            1 => "yes",
            0 if !incomplete_tcp => "no",
            _ => "UNKNOWN",
        }
    };
    format!("FP005_FIRST_SOCKET_LISTENER phase=socket-all-reaped owned_rpc_listen={} output_bytes={} output_sha256={:x}",
        state, output.stdout.len(), Sha256::digest(&output.stdout))
}

#[cfg(test)]
mod closed_first_socket_listener_diagnostic_tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{ExitStatus, Output};

    fn socket(fd: u32, protocol: &str, name: &str, state: Option<&str>) -> Vec<u8> {
        let mut row = format!("f{fd}\0tIPv4\0P{protocol}\0n{name}\0");
        if let Some(state) = state { row.push_str(&format!("TST={state}\0")); }
        row.push('\n');
        row.into_bytes()
    }
    fn census(rows: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = b"p42\0\n".to_vec();
        for row in rows { bytes.extend_from_slice(row); }
        bytes
    }

    #[test]
    fn first_socket_listener_metadata_uses_existing_kernel_record_parsers() {
        let rpc = socket(7, "TCP", "127.0.0.1:18899", Some("LISTEN"));
        let udp = socket(8, "UDP", "127.0.0.1:5", None);
        let mut foreign = census(&[rpc.clone()]);
        foreign[2] = b'3';
        let mut duplicate_field = rpc.clone();
        duplicate_field.splice(3..3, b"f8\0".iter().copied());
        for (raw, bytes, state) in [
            (0, census(&[rpc.clone()]), "yes"),
            (0, [b"\n".as_slice(), census(&[rpc.clone()]).as_slice()].concat(), "yes"),
            (0, census(&[rpc.clone(), udp.clone()]), "yes"),
            (0, census(&[udp]), "no"),
            (0, census(&[socket(7, "TCP", "127.0.0.1:18899", Some("ESTABLISHED"))]), "no"),
            (0, census(&[socket(7, "TCP", "127.0.0.1:18900", Some("LISTEN"))]), "no"),
            (0, census(&[socket(7, "TCP", "127.0.0.1:18899", None)]), "UNKNOWN"),
            (0, census(&[rpc.clone(), rpc.clone()]), "UNKNOWN"),
            (0, census(&[duplicate_field]), "UNKNOWN"),
            (0, foreign, "UNKNOWN"),
            (0, Vec::new(), "UNKNOWN"),
            (1 << 8, census(&[rpc]), "UNKNOWN"),
        ] {
            let output = Output { status: ExitStatus::from_raw(raw), stdout: bytes,
                stderr: Vec::new() };
            assert_eq!(closed_first_socket_listener_diagnostic(&output, 42, 18899),
                format!("FP005_FIRST_SOCKET_LISTENER phase=socket-all-reaped owned_rpc_listen={state} output_bytes={} output_sha256={:x}",
                    output.stdout.len(), Sha256::digest(&output.stdout)),
                "FIRST_QUERY_EXISTING_PARSER_EVIDENCE_REQUIRED");
        }
    }

    #[test]
    fn first_socket_listener_metadata_never_formats_payload_or_changes_output() {
        let payload = b"PRIVATE_SYNTHETIC_PATH_URL_ACCOUNT\xff\x00".to_vec();
        let stderr = b"PRIVATE_SYNTHETIC_STDERR".to_vec();
        let output = Output { status: ExitStatus::from_raw(0),
            stdout: payload.clone(), stderr: stderr.clone() };
        let status = output.status;
        let line = closed_first_socket_listener_diagnostic(&output, 42, 18899);
        assert_eq!(line, "FP005_FIRST_SOCKET_LISTENER phase=socket-all-reaped owned_rpc_listen=UNKNOWN output_bytes=36 output_sha256=d0fd9a669d77b0cc1800607ac14dee86d18fae1621b2ee68d649271b19db6d1c");
        for private in ["PRIVATE", "SYNTHETIC", "PATH", "URL", "ACCOUNT", "STDERR"] {
            assert!(!line.contains(private), "FIRST_QUERY_PRIVATE_PAYLOAD_FORBIDDEN");
        }
        assert!(line.len() <= 224, "FIRST_QUERY_METADATA_FIXED_BOUND");
        assert_eq!(output.stdout, payload, "FIRST_QUERY_SAME_OUTPUT_UNCHANGED");
        assert_eq!(output.stderr, stderr, "FIRST_QUERY_SAME_STDERR_UNCHANGED");
        assert_eq!(output.status, status, "FIRST_QUERY_SAME_STATUS_UNCHANGED");
    }
}

#[cfg(test)]
mod closed_socket_status_diagnostic_tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{ExitStatus, Output};

    #[test]
    fn failed_socket_status_metadata_preserves_exit_code_and_signal() {
        for (raw, code, signal) in [(1 << 8, "1", "UNKNOWN"),
            (72 << 8, "72", "UNKNOWN"), (15, "UNKNOWN", "15")] {
            let output = Output { status: ExitStatus::from_raw(raw),
                stdout: Vec::new(), stderr: Vec::new() };
            let original = output.status;
            for phase in [OriginalReadRefusal::SocketAllStatus,
                OriginalReadRefusal::SocketListenerStatus] {
                assert_eq!(closed_socket_status_diagnostic(phase, &output),
                    format!("FP005_CLOSED_SOCKET_STATUS phase={} code={code} signal={signal} output_bytes=0 output_sha256=e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                        phase.label()), "FAILED_SOCKET_EXACT_STATUS_REQUIRED");
                assert_eq!(output.status, original);
                assert!(!output.status.success(), "FAILED_SOCKET_STATUS_STILL_REFUSED");
            }
        }
    }

    #[test]
    fn failed_socket_status_metadata_never_formats_private_payload() {
        let payload = b"PRIVATE_SYNTHETIC_PATH_URL_ACCOUNT\xff\x00".to_vec();
        let output = Output { status: ExitStatus::from_raw(72 << 8),
            stdout: payload.clone(), stderr: b"PRIVATE_SYNTHETIC_STDERR".to_vec() };
        let line = closed_socket_status_diagnostic(OriginalReadRefusal::SocketListenerStatus, &output);
        assert_eq!(line, "FP005_CLOSED_SOCKET_STATUS phase=socket-listener-status code=72 signal=UNKNOWN output_bytes=36 output_sha256=d0fd9a669d77b0cc1800607ac14dee86d18fae1621b2ee68d649271b19db6d1c");
        for private in ["PRIVATE", "SYNTHETIC", "PATH", "URL", "ACCOUNT", "STDERR"] {
            assert!(!line.contains(private), "FAILED_SOCKET_PRIVATE_PAYLOAD_FORBIDDEN");
        }
        assert!(line.len() <= 224, "FAILED_SOCKET_METADATA_FIXED_BOUND");
        assert_eq!(output.stdout, payload, "FAILED_SOCKET_OUTPUT_UNCHANGED");
        assert_eq!(output.status.code(), Some(72));
        assert_eq!(output.status.signal(), None);
    }
}

fn admit_closed_socket_census(bytes: &[u8], pid: u32) -> std::io::Result<()> {
    exact_owned_socket_census(bytes, pid)
}

// Preserve the old all-socket security boundary as well as the distinct RPC
// listener check: every local and remote endpoint must be literal loopback.
fn exact_owned_socket_census(bytes: &[u8], expected_pid: u32) -> std::io::Result<()> {
    socket_census_rule(bytes, expected_pid).map_err(|_| custody_error())
}

// Closed reason of the first census rule that refused, with the 0-based record
// index. Labels are fixed words; no address, port, fd or raw byte is carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SocketCensusRefusal { rule: &'static str, record: usize }

fn socket_census_rule(bytes: &[u8], expected_pid: u32) -> Result<(), SocketCensusRefusal> {
    let refuse = |rule, record| Err(SocketCensusRefusal { rule, record });
    if bytes.is_empty() { return refuse("empty", 0); }
    if bytes.len() > OBSERVER_LSOF_LIMIT { return refuse("over-cap", 0); }
    if !bytes.ends_with(b"\0\n") { return refuse("output-unterminated", 0); }
    let mut owner = None;
    let mut sockets = 0;
    for (index, record) in bytes.split(|b| *b == b'\n').filter(|r| !r.is_empty()).enumerate() {
        if !record.ends_with(b"\0") {
            return refuse(if record.starts_with(b"lsof: ") { "lsof-text-line" }
                else { "record-unterminated" }, index);
        }
        let fields: Vec<_> = record[..record.len()-1].split(|b| *b == 0).collect();
        if fields.len() == 1 && fields[0].first() == Some(&b'p') {
            if owner.is_some() { return refuse("owner-duplicate", index); }
            let Some(pid) = std::str::from_utf8(&fields[0][1..]).ok()
                .and_then(|value| value.parse::<u32>().ok().filter(|pid| pid.to_string() == value))
            else { return refuse("owner-format", index) };
            if pid != expected_pid { return refuse("owner-foreign", index); }
            owner = Some(pid);
            continue;
        }
        if owner != Some(expected_pid) { return refuse("owner-missing", index); }
        if exact_owned_tcp_info(&fields).is_err() { return refuse("tcp-info", index); }
        let mut values = std::collections::BTreeMap::new();
        for field in fields {
            let Some(key) = field.first().copied() else { return refuse("field-empty", index) };
            if key == b'T' { continue; }
            if !matches!(key, b'f'|b't'|b'P'|b'n') { return refuse("field-key", index); }
            if values.insert(key, &field[1..]).is_some() { return refuse("field-duplicate", index); }
        }
        let Some(fd) = values.get(&b'f').and_then(|fd| std::str::from_utf8(fd).ok()) else {
            return refuse("fd-missing", index);
        };
        if fd.parse::<u32>().ok().map(|number| number.to_string()).as_deref() != Some(fd) {
            return refuse("fd-format", index);
        }
        let protocol = values.get(&b'P').copied();
        if protocol != Some(b"TCP".as_slice()) && protocol != Some(b"UDP".as_slice()) {
            return refuse("protocol", index);
        }
        let kind = values.get(&b't').copied();
        let prefix = if kind == Some(b"IPv4".as_slice()) { "127.0.0.1:" }
            else if kind == Some(b"IPv6".as_slice()) { "[::1]:" }
            else { return refuse("family", index); };
        let Some(name) = values.get(&b'n').and_then(|name| std::str::from_utf8(name).ok()) else {
            return refuse("name-missing", index);
        };
        for endpoint in name.split("->") {
            let Some(value) = endpoint.strip_prefix(prefix) else {
                return refuse(if endpoint.starts_with("*:") { "endpoint-wildcard" }
                    else if endpoint.starts_with("0.0.0.0:") || endpoint.starts_with("[::]:") {
                        "endpoint-unspecified"
                    } else if endpoint.starts_with("127.") || endpoint.starts_with("[::ffff:127.") {
                        "endpoint-other-loopback"
                    } else { "endpoint-nonloopback" }, index);
            };
            if value.parse::<u16>().ok().filter(|port| *port != 0 && port.to_string() == value).is_none() {
                return refuse("endpoint-port", index);
            }
        }
        sockets += 1;
    }
    if sockets == 0 { refuse("no-socket", 0) } else { Ok(()) }
}

// Diagnostic only: names the SAME parser's refused rule for one census output.
fn closed_socket_format_diagnostic(output: &std::process::Output, pid: u32) -> String {
    let records = output.stdout.split(|b| *b == b'\n').filter(|r| !r.is_empty()).count();
    let (rule, record) = match socket_census_rule(&output.stdout, pid) {
        Ok(()) => ("none", 0),
        Err(refusal) => (refusal.rule, refusal.record),
    };
    format!("FP005_CLOSED_SOCKET_FORMAT phase=socket-all-format rule={rule} record={record} records={records} output_bytes={} output_sha256={:x}",
        output.stdout.len(), Sha256::digest(&output.stdout))
}

#[cfg(test)]
mod closed_probe_custody_tests {
    use super::*;
    fn row(name: &str, protocol: &str, kind: &str) -> Vec<u8> {
        format!("p42\0\nf7\0t{kind}\0P{protocol}\0n{name}\0TST=LISTEN\0\n").into_bytes()
    }
    pub(super) fn held_sleep_probe(owner: &mut ClosedCommandOwner) -> (u32, PathBuf) {
        let path = owner.root.join(format!("held-probe-{}.out", owner.observer_probes.len()));
        let file = fs::OpenOptions::new().read(true).write(true).create_new(true)
            .mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&path).unwrap();
        let identity = file.metadata().unwrap();
        let output = ObserverOutput { path: path.clone(), file, identity,
            remove: false, cap: OBSERVER_LSOF_LIMIT };
        let mut command = Command::new("/bin/sleep");
        configure_closed_environment(&mut command, &owner.root, None);
        command.arg("60").stdin(Stdio::null())
            .stdout(Stdio::from(output.file.try_clone().unwrap())).stderr(Stdio::null());
        let child = command.spawn().unwrap();
        let pid = child.id();
        owner.observer_probes.push(OwnedLsofChild { child, closed: false, output });
        (pid, path)
    }
    #[test]
    fn complete_socket_boundary_refuses_foreign_socket_beside_local_rpc() {
        let mut data = row("127.0.0.1:18899", "TCP", "IPv4");
        let bad = row("127.0.0.1:6->8.8.8.8:53", "UDP", "IPv4");
        data.extend_from_slice(&bad[5..]);
        assert!(admit_closed_socket_census(&data, 42).is_err(),
            "CLOSED_COMPLETE_SOCKET_BOUNDARY_REQUIRED");
    }
    #[test]
    fn socket_format_diagnostic_names_the_same_parser_refusal_without_payload() {
        use std::os::unix::process::ExitStatusExt;
        let ok = row("127.0.0.1:18899", "TCP", "IPv4");
        let mut warning = ok.clone();
        warning.extend_from_slice(b"lsof: WARNING: can't stat() file system /Volumes/X\n");
        warning.extend_from_slice(&row("127.0.0.1:4", "UDP", "IPv4")[5..]);
        let mut wildcard = ok.clone();
        wildcard.extend_from_slice(&row("*:8001", "UDP", "IPv4")[5..]);
        let mut foreign = ok.clone();
        foreign.extend_from_slice(&row("127.0.0.1:6->8.8.8.8:53", "UDP", "IPv4")[5..]);
        for (bytes, rule, record) in [(ok.clone(), "none", 0), (warning, "lsof-text-line", 2),
            (wildcard, "endpoint-wildcard", 2), (foreign, "endpoint-nonloopback", 2),
            (Vec::new(), "empty", 0), (b"p42\0\n".to_vec(), "no-socket", 0)] {
            assert_eq!(exact_owned_socket_census(&bytes, 42).is_ok(), rule == "none");
            let output = std::process::Output { status: std::process::ExitStatus::from_raw(0),
                stdout: bytes, stderr: Vec::new() };
            let line = closed_socket_format_diagnostic(&output, 42);
            assert!(line.starts_with(&format!(
                "FP005_CLOSED_SOCKET_FORMAT phase=socket-all-format rule={rule} record={record} ")), "{line}");
            assert!(!line.contains("Volumes") && !line.contains("8.8.8.8") && !line.contains("*:"));
        }
    }
    #[test]
    fn complete_socket_parser_preserves_ipv4_ipv6_tcp_udp_loopback() {
        for (name, protocol, kind) in [("127.0.0.1:4", "UDP", "IPv4"),
            ("[::1]:5", "TCP", "IPv6"), ("127.0.0.1:5->127.0.0.1:6", "TCP", "IPv4")] {
            assert!(exact_owned_socket_census(&row(name, protocol, kind), 42).is_ok());
        }
        for name in ["*:5", "0.0.0.0:5", "localhost:5", "127.0.0.1:0", "127.0.0.1:05"] {
            assert!(exact_owned_socket_census(&row(name, "UDP", "IPv4"), 42).is_err());
        }
    }
    #[test]
    fn unknown_probe_poison_holds_actual_child_until_explicit_reap() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        let owner = run.process.closed_commands.as_mut().unwrap();
        let (pid, output) = held_sleep_probe(owner);
        owner.poisoned = true;
        assert!(owner.healthy().is_err(), "UNKNOWN_PROBE_CUSTODY_POISON_REQUIRED");
        assert_eq!(owner.observer_probes[0].child.id(), pid);
        assert!(owner.observer_probes[0].child.try_wait().unwrap().is_none());
        assert!(output.exists());
        assert!(run.restart_retained(|_| true).is_err());
        run.close_observer_probes().unwrap();
        let owner = run.process.closed_commands.as_mut().unwrap();
        assert!(owner.observer_probes.is_empty());
        assert!(!owner.poisoned);
        assert_eq!(owner.reaped_placeholder.as_ref().unwrap().id(), pid);
        assert!(owner.reaped_placeholder.as_mut().unwrap().try_wait().unwrap().is_some());
        assert!(!output.exists());
    }
    #[test]
    fn expired_close_deadline_refuses_and_preserves_same_actual_handle() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        let owner = run.process.closed_commands.as_mut().unwrap();
        let (pid, output) = held_sleep_probe(owner);
        let expired_age = OBSERVER_LSOF_TIMEOUT + Duration::from_secs(1);
        let deadline = ObserverDeadline { instant: Instant::now()-expired_age,
            utc: SystemTime::now()-expired_age };
        assert!(owner.observer_probes[0].finish(&deadline, OBSERVER_LSOF_TIMEOUT).is_err());
        owner.poisoned = true;
        assert_eq!(owner.observer_probes[0].child.id(), pid);
        assert!(owner.observer_probes[0].child.try_wait().unwrap().is_none());
        assert!(output.exists());
        run.close_observer_probes().unwrap();
        assert!(!output.exists());
    }
    #[test]
    fn whole_owner_unknown_retains_root_output_and_actual_children() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        let root = run.directory().to_path_buf();
        let pid = run.child_pid();
        let owner = run.process.closed_commands.as_mut().unwrap();
        let (probe_pid, output) = held_sleep_probe(owner);
        let expired_age = OBSERVER_LSOF_TIMEOUT + Duration::from_secs(1);
        owner.cleanup_deadline = Some(ObserverDeadline {
            instant: Instant::now()-expired_age, utc: SystemTime::now()-expired_age });
        assert!(run.process.close_observer_probes().is_err());
        let retained = run.process.retain_unknown_closed_owner().unwrap();
        drop(run);
        assert!(root.exists()); assert!(output.exists());
        assert_eq!(retained.child.id(), pid);
        assert_eq!(retained.commands.observer_probes[0].child.id(), probe_pid);
        assert!(retained.child.try_wait().unwrap().is_none());
        assert!(retained.commands.observer_probes[0].child.try_wait().unwrap().is_none());
        // This private test ticket retains real handles solely to clean the
        // controlled leak after proving refusal. Production Drop has no retry.
        retained.commands.close_observer_probes().unwrap();
        bounded_owned_stop_wait(&mut retained.child, pid, OWNED_STOP_LIMIT).unwrap();
        retained.commands.root_identity.verify(&root).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn real_owned_script_output_failure_and_oversize_are_bounded_and_reaped() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        let owner = run.process.closed_commands.as_mut().unwrap();
        let mut failure = Command::new("/usr/bin/false");
        let result = owner.execute(&mut failure, None, OBSERVER_LSOF_LIMIT, OBSERVER_LSOF_TIMEOUT).unwrap();
        assert!(!result.status.success());
        assert!(owner.observer_probes.is_empty());
        let mut oversized = Command::new("/usr/bin/python3");
        oversized.args(["-c", "import sys; sys.stdout.write('x'*16385); sys.stdout.flush()"]);
        assert!(owner.execute(&mut oversized, None, OBSERVER_LSOF_LIMIT, OBSERVER_LSOF_TIMEOUT).is_err());
        assert!(owner.observer_probes.is_empty());
        assert!(owner.reaped_placeholder.as_mut().unwrap().try_wait().unwrap().is_some());
    }
    #[test]
    fn real_owned_delayed_child_timeout_proves_reap_and_removes_output() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        let owner = run.process.closed_commands.as_mut().unwrap();
        let mut delayed = Command::new("/bin/sleep"); delayed.arg("60");
        let started = Instant::now();
        assert!(owner.execute(&mut delayed, None, OBSERVER_LSOF_LIMIT, Duration::from_millis(750)).is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(owner.observer_probes.is_empty());
        assert!(owner.reaped_placeholder.as_mut().unwrap().try_wait().unwrap().is_some());
        let count = fs::read_dir(&owner.root).unwrap().filter(|e| e.as_ref().unwrap()
            .file_name().to_string_lossy().starts_with("owned-command-")).count();
        assert_eq!(count, 0);
    }
    #[test]
    fn real_owned_environment_excludes_inherited_values() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        let owner = run.process.closed_commands.as_mut().unwrap();
        let mut command = Command::new("/usr/bin/env");
        command.env("FP005_SYNTHETIC_INHERITED", "must-not-arrive");
        let result = owner.execute(&mut command, None, OBSERVER_LSOF_LIMIT, OBSERVER_LSOF_TIMEOUT).unwrap();
        assert!(result.status.success());
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(!text.contains("FP005_SYNTHETIC_INHERITED"));
        assert!(text.contains(&format!("HOME={}/public-home", owner.root.display())));
        assert!(text.contains("PATH=/usr/bin:/bin:/usr/sbin:/sbin"));
        assert_eq!(text.lines().count(), 6);
    }
}

// BEGIN FP005 KERNEL FORMAT POSITIVE CFG.
#[cfg(test)]
mod closed_kernel_format_positive_tests {
    use super::*;
    use base64::Engine;
    use std::cell::{Cell, RefCell};
    use std::os::unix::process::CommandExt;

    struct KernelTrace { argv: Vec<String>, stdout: Vec<u8>, success: bool }
    thread_local! {
        static ENABLED: Cell<bool> = Cell::new(false);
        static TRACE: RefCell<Vec<KernelTrace>> = RefCell::new(Vec::new());
    }
    pub(super) fn record(command: &Command, output: &std::process::Output) {
        if !ENABLED.with(Cell::get) { return; }
        let argv: Vec<String> = std::iter::once(command.get_program())
            .chain(command.get_args()).map(|value| value.to_string_lossy().into_owned()).collect();
        assert!(output.stdout.len() <= OBSERVER_LSOF_LIMIT);
        // Bytes come only from the concrete held query Child's regular output.
        // Emit before parsing so a native format refusal retains its raw cause.
        println!("FP005_KERNEL_TRACE {}", serde_json::json!({
            "argv": argv, "exit_code": output.status.code(),
            "machine_stdout_base64": base64::engine::general_purpose::STANDARD.encode(&output.stdout),
            "class": "realized-kernel-only", "bank_history_provenance_n": 0
        }));
        TRACE.with(|slot| {
            let mut trace = slot.borrow_mut();
            assert!(trace.len() < 2, "exactly two actual kernel queries");
            trace.push(KernelTrace { argv, stdout: output.stdout.clone(), success: output.status.success() });
        });
    }
    fn start_trace() {
        TRACE.with(|slot| slot.borrow_mut().clear());
        ENABLED.with(|flag| flag.set(true));
    }
    fn finish_trace() -> Vec<KernelTrace> {
        ENABLED.with(|flag| flag.set(false));
        TRACE.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
    }
    const HTTP_SCRIPT: &str = r#"import socket, sys
body = b"FP005 fixed public HTTP body\n"
response = b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/plain\r\nContent-Length: " + str(len(body)).encode("ascii") + b"\r\n\r\n" + body
server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
server.bind(("127.0.0.1", int(sys.argv[1])))
server.listen(4)
with open("kernel-http.ready", "xb") as ready:
    ready.write(b"FP005_HTTP_READY\n")
while True:
    connection, address = server.accept()
    with connection:
        connection.settimeout(2)
        connection.recv(4096)
        connection.sendall(response)
"#;
    fn actual_http_process() -> std::io::Result<(ValidatorProcess, ObserverOutput, u16)> {
        // Reuse only the existing fixture's PUBLIC structural fields. Neither
        // this script nor its edited port satisfies a verified LaunchRecord.
        // Drop the ClosedOwnedRun wrapper; no observation capability is issued.
        let ClosedOwnedRun { mut process, incarnation: _, .. } =
            super::retained_owned_run_tests::fake_owned();
        let root = process.dir.clone();
        process.close_observer_probes()?;
        let old_pid = process.child.id();
        process.close_registered_group(old_pid)?;
        if process.child.try_wait()?.is_none() { return Err(custody_error()); }
        process.owned_custody = None;
        process.public_genesis = None;
        // Reserve once, then release for this Child. A bind collision is an
        // immediate refusal, never an alternate port or a search for another PID.
        let reservation = TcpListener::bind(("127.0.0.1", 0))?;
        let port = reservation.local_addr()?.port();
        drop(reservation);
        let script = root.join("kernel-http.py");
        let mut script_file = fs::OpenOptions::new().write(true).create_new(true)
            .mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&script)?;
        script_file.write_all(HTTP_SCRIPT.as_bytes())?;
        drop(script_file);
        let script_pin = PublicFilePin::capture(&script)?;
        if script_pin.read_verified_bounded(4096)? != HTTP_SCRIPT.as_bytes() { return Err(custody_error()); }
        let path = root.join("kernel-http.out");
        let file = fs::OpenOptions::new().read(true).write(true).create_new(true)
            .mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&path)?;
        let output = ObserverOutput { path, identity: file.metadata()?, file,
            remove: false, cap: OBSERVER_LSOF_LIMIT };
        output.verify()?;
        process.closed_commands.as_ref().ok_or_else(custody_error)?.healthy()?;
        let mut command = Command::new("/usr/bin/python3");
        command.args(["-I", "-S"]).arg(&script).arg(port.to_string()).current_dir(&root);
        configure_closed_environment(&mut command, &root, None);
        command.process_group(0).stdin(Stdio::null())
            .stdout(Stdio::from(output.file.try_clone()?))
            .stderr(Stdio::from(output.file.try_clone()?));
        script_pin.verify()?;
        // The actual handle enters the existing process owner immediately.
        // The previous handle is already terminal before this handover.
        let previous = std::mem::replace(&mut process.child, command.spawn()?);
        drop(previous);
        process.original_child_pid = process.child.id();
        process.validator_group = RegisteredValidatorGroup::Unregistered;
        process.register_held_validator_group()?;
        process.url = format!("http://127.0.0.1:{port}/");
        let launch = process.original_launch.as_mut().ok_or_else(custody_error)?;
        launch.port = port;
        launch.url = process.url.clone();
        // launch.args/executable/genesis remain synthetic and UNVERIFIED.
        // This private fixture calls the kernel route only, never native issuer.
        Ok((process, output, port))
    }
    #[test]
    fn actual_owned_http_child_kernel_format_positive() {
        // Test-only refusal labels reuse the existing closed error classifier.
        // The result and every underlying operation stay with their original owner.
        #[derive(Clone, Copy)]
        enum PretracePhase {
            ReadinessOutput, ReadinessChildPoll, ReadinessChildTerminal,
            ReadinessClock, ReadinessTimeout, MarkerCapture, MarkerRead, MarkerBytes,
            HttpConnect, HttpReadTimeout, HttpWriteTimeout, HttpWrite, HttpRead,
            HttpBytes, CensusEntry,
        }
        impl PretracePhase {
            fn label(self) -> &'static str {
                match self {
                    Self::ReadinessOutput => "readiness-output",
                    Self::ReadinessChildPoll => "readiness-child-poll",
                    Self::ReadinessChildTerminal => "readiness-child-terminal",
                    Self::ReadinessClock => "readiness-clock",
                    Self::ReadinessTimeout => "readiness-timeout",
                    Self::MarkerCapture => "marker-capture",
                    Self::MarkerRead => "marker-read",
                    Self::MarkerBytes => "marker-bytes",
                    Self::HttpConnect => "http-connect",
                    Self::HttpReadTimeout => "http-read-timeout",
                    Self::HttpWriteTimeout => "http-write-timeout",
                    Self::HttpWrite => "http-write",
                    Self::HttpRead => "http-read",
                    Self::HttpBytes => "http-bytes",
                    Self::CensusEntry => "census-entry",
                }
            }
        }
        fn pretrace<T>(phase: PretracePhase, result: std::io::Result<T>) -> std::io::Result<T> {
            if let Err(error) = &result {
                let _ = writeln!(std::io::stderr().lock(),
                    "FP005_KERNEL_PRETRACE_REFUSAL phase={} class={}",
                    phase.label(), original_read_refusal_class(error));
            }
            result
        }
        let (mut process, output, port) = actual_http_process().expect("actual owned HTTP preparation");
        let root = process.dir.clone();
        let pid = process.child.id();
        let outcome = (|| -> std::io::Result<()> {
            let readiness = ObserverDeadline::start();
            loop {
                pretrace(PretracePhase::ReadinessOutput, output.verify())?;
                if pretrace(PretracePhase::ReadinessChildPoll, process.child.try_wait())?.is_some() {
                    return pretrace(PretracePhase::ReadinessChildTerminal, Err(custody_error()));
                }
                if pretrace(PretracePhase::ReadinessClock,
                    readiness.elapsed_for(OBSERVER_LSOF_TIMEOUT))? >= OBSERVER_LSOF_TIMEOUT {
                    return pretrace(PretracePhase::ReadinessTimeout, Err(custody_error()));
                }
                if root.join("kernel-http.ready").exists() {
                    let marker = pretrace(PretracePhase::MarkerCapture,
                        PublicFilePin::capture(&root.join("kernel-http.ready")))?;
                    if pretrace(PretracePhase::MarkerRead, marker.read_verified_bounded(32))?
                        != b"FP005_HTTP_READY\n" {
                        return pretrace(PretracePhase::MarkerBytes, Err(custody_error()));
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            let mut http = pretrace(PretracePhase::HttpConnect, std::net::TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], port)), OBSERVER_LSOF_TIMEOUT))?;
            pretrace(PretracePhase::HttpReadTimeout, http.set_read_timeout(Some(OBSERVER_LSOF_TIMEOUT)))?;
            pretrace(PretracePhase::HttpWriteTimeout, http.set_write_timeout(Some(OBSERVER_LSOF_TIMEOUT)))?;
            pretrace(PretracePhase::HttpWrite, http.write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"))?;
            let mut response = Vec::new();
            pretrace(PretracePhase::HttpRead, (&mut http).take(1025).read_to_end(&mut response))?;
            drop(http);
            if response.len() > 1024 || !response.starts_with(b"HTTP/1.1 200 OK\r\n")
                || !response.ends_with(b"FP005 fixed public HTTP body\n") {
                return pretrace(PretracePhase::HttpBytes, Err(custody_error()));
            }
            let _ = writeln!(std::io::stderr().lock(),
                "FP005_KERNEL_PRETRACE phase={} class=entered", PretracePhase::CensusEntry.label());
            start_trace();
            let census = process.closed_socket_census();
            let trace = finish_trace();
            census?; // First actual machine-format refusal is preserved.
            if trace.len() != 2 || trace.iter().any(|query| !query.success) { return Err(custody_error()); }
            let listener = &trace[1];
            if trace[0].argv != [local_runtime().lsof, "-O", "-nP", "-a", "-p", &pid.to_string(), "-i", "-Ts", "-F0pftPnT"]
                || listener.argv != [local_runtime().lsof, "-O", "-nP", "-a", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Ts", "-F0pftPnT"] {
                return Err(custody_error());
            }
            // Causal negative selections use explicit model mutations of the
            // retained ACTUAL raw bytes; they never replace either real query.
            if exact_owned_rpc_listener(&listener.stdout, pid + 1, port).is_ok()
                || exact_owned_socket_census(&trace[0].stdout, pid + 1).is_ok() { return Err(custody_error()); }
            let original = std::str::from_utf8(&listener.stdout).map_err(|_| custody_error())?;
            for prefix in ["*:", "0.0.0.0:", "localhost:", "8.8.8.8:", "[::1]:"] {
                let mutant = original.replace(&format!("127.0.0.1:{port}"), &format!("{prefix}{port}"));
                if mutant == original || exact_owned_rpc_listener(mutant.as_bytes(), pid, port).is_ok()
                    || exact_owned_socket_census(mutant.as_bytes(), pid).is_ok() { return Err(custody_error()); }
            }
            Ok(())
        })();
        // Cleanup runs even after native format refusal, on these exact handles.
        let closure = (|| -> std::io::Result<()> {
            process.close_observer_probes()?;
            bounded_owned_stop_wait(&mut process.child, pid, Duration::from_secs(2))?;
            if process.child.try_wait()?.is_none() { return Err(custody_error()); }
            let mut group = Command::new("/usr/bin/python3");
            group.args(["-I", "-S", "-c", "import os,sys\ntry: os.killpg(int(sys.argv[1]),0)\nexcept ProcessLookupError: print('ABSENT')\nexcept PermissionError: print('UNKNOWN'); sys.exit(2)\nelse: print('PRESENT'); sys.exit(1)"])
                .arg(pid.to_string());
            let owner = process.closed_commands.as_mut().ok_or_else(custody_error)?;
            let absence = owner.execute(&mut group, None, OBSERVER_LSOF_LIMIT, OBSERVER_LSOF_TIMEOUT)?;
            if !absence.status.success() || absence.stdout != b"ABSENT\n" { return Err(custody_error()); }
            println!("FP005_KERNEL_CLOSURE actual HTTP process group absent pid={pid}");
            process.close_observer_probes()?;
            output.verify()?;
            process.original_root.verify(&root)?;
            fs::remove_dir_all(&root)?;
            Ok(())
        })();
        if closure.is_err() {
            // Never lose unknown actual handles or remove their root on refusal.
            process.retain_unknown_closed_owner();
        }
        assert!(closure.is_ok(), "KERNEL_HTTP_EXPLICIT_CLOSURE_REQUIRED: {closure:?}");
        assert!(!root.exists(), "explicit root cleanup after terminal proof");
        assert!(outcome.is_ok(), "KERNEL_FORMAT_POSITIVE_REQUIRED: {outcome:?}");
    }
}
// END FP005 KERNEL FORMAT POSITIVE CFG.
// No-fork lsof observer (FP-058 step 3): the same census bytes and verdicts as
// the forking command on a real listener, at any inherited nofile limit.
#[cfg(test)]
mod observer_lsof_no_fork_tests {
    use super::*;
    const LISTEN: &str = "import socket, sys, time\nserver = socket.socket(socket.AF_INET, socket.SOCK_STREAM)\nserver.bind((\"127.0.0.1\", 0))\nserver.listen(1)\nprint(server.getsockname()[1], flush=True)\ntime.sleep(30)\n";
    struct Listener { child: std::process::Child, port: u16 }
    impl Drop for Listener {
        fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
    }
    fn listener() -> Listener {
        let mut child = Command::new("/usr/bin/python3").args(["-I", "-S", "-c", LISTEN])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(child.stdout.take().unwrap()), &mut line).unwrap();
        let port = line.trim().parse().unwrap();
        Listener { child, port }
    }
    fn census_argv(pid: u32) -> Vec<String> {
        ["-nP", "-a", "-p", &pid.to_string(), "-i", "-Ts", "-F0pftPnT"].map(str::to_owned).to_vec()
    }
    fn listener_argv(port: u16) -> Vec<String> {
        ["-nP", "-a", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Ts", "-F0pftPnT"].map(str::to_owned).to_vec()
    }
    fn run(mut command: Command, argv: &[String]) -> Vec<u8> {
        let output = command.args(argv).stdin(Stdio::null()).stderr(Stdio::null()).output().unwrap();
        assert!(output.status.success(), "OBSERVER_LSOF_STATUS");
        output.stdout
    }
    fn nofile() -> (u64, u64) {
        let limits = fs::read_to_string("/proc/self/limits").unwrap();
        let row = limits.lines().find(|line| line.starts_with("Max open files")).unwrap();
        let values: Vec<u64> = row.split_whitespace().skip(3).take(2).map(|v| v.parse().unwrap()).collect();
        (values[0], values[1])
    }
    #[test]
    fn no_fork_and_forking_lsof_give_identical_census_and_verdicts() {
        let held = listener();
        let pid = held.child.id();
        for argv in [census_argv(pid), listener_argv(held.port)] {
            let no_fork = run(observer_lsof_command(), &argv);
            let forking = run(Command::new(local_runtime().lsof), &argv);
            assert_eq!(no_fork, forking, "NO_FORK_LSOF_BYTES_UNCHANGED");
            assert!(!no_fork.is_empty());
        }
        let census = run(observer_lsof_command(), &census_argv(pid));
        assert!(exact_owned_socket_census(&census, pid).is_ok(), "OWNED_CENSUS_ADMITTED");
        assert!(exact_owned_socket_census(&census, pid + 1).is_err(), "FOREIGN_PID_CENSUS_REFUSED");
        let rpc = run(observer_lsof_command(), &listener_argv(held.port));
        assert!(exact_owned_rpc_listener(&rpc, pid, held.port).is_ok(), "OWNED_LISTENER_ADMITTED");
    }
    #[test]
    fn no_fork_lsof_still_refuses_a_foreign_listener() {
        // The RPC port is held by a process other than the expected validator.
        let foreign = listener();
        let expected = std::process::id();
        let rpc = run(observer_lsof_command(), &listener_argv(foreign.port));
        assert!(exact_owned_rpc_listener(&rpc, foreign.child.id(), foreign.port).is_ok());
        assert!(exact_owned_rpc_listener(&rpc, expected, foreign.port).is_err(),
            "FOREIGN_LISTENER_REFUSED");
        let other = listener();
        assert!(exact_owned_rpc_listener(&rpc, foreign.child.id(), other.port).is_err(),
            "WRONG_PORT_LISTENER_REFUSED");
    }
    #[test]
    fn keeper_nofile_is_unchanged_by_the_observer() {
        let before = nofile();
        let held = listener();
        let _ = run(observer_lsof_command(), &census_argv(held.child.id()));
        let _ = run(observer_lsof_command(), &listener_argv(held.port));
        assert_eq!(nofile(), before, "KEEPER_NOFILE_UNCHANGED");
        let argv: Vec<_> = observer_lsof_command().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(argv, ["-O"], "ONLY_NO_FORK_FLAG_ADDED");
    }
}
// Synthetic metadata-to-open races. Hooks are thread-local and absent from
// production; the causal stage restores only the genesis blocking open.
#[cfg(test)]
mod first_open_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    type Replacement = Box<dyn FnOnce(&Path)>;
    thread_local! {
        static REPLACEMENT: RefCell<Option<(&'static str, Replacement)>> = RefCell::new(None);
        static TRACKED: Cell<Option<&'static str>> = Cell::new(None);
        static TARGET: RefCell<Option<PathBuf>> = RefCell::new(None);
        static OPENED: Cell<usize> = Cell::new(0);
    }
    pub(super) fn before(kind: &'static str, path: &Path) {
        let replacement = REPLACEMENT.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.as_ref().map(|value| value.0) == Some(kind) { slot.take() }
            else { None }
        });
        if let Some((_, replace)) = replacement {
            TARGET.with(|target| *target.borrow_mut() = Some(path.to_path_buf()));
            replace(path);
        }
    }
    pub(super) fn opened(kind: &'static str, path: &Path) {
        TRACKED.with(|tracked| {
            TARGET.with(|target| {
                let target = target.borrow();
                if tracked.get() == Some(kind) && target.as_deref() == Some(path) {
                    OPENED.with(|count| count.set(count.get()+1));
                }
            });
        });
    }
    struct Boundary;
    impl Boundary {
        fn arm(kind: &'static str, replace: impl FnOnce(&Path) + 'static) -> Self {
            REPLACEMENT.with(|slot| {
                assert!(slot.borrow().is_none());
                *slot.borrow_mut() = Some((kind, Box::new(replace)));
            });
            TRACKED.with(|tracked| tracked.set(Some(kind)));
            TARGET.with(|target| *target.borrow_mut() = None);
            OPENED.with(|count| count.set(0));
            Self
        }
        fn opened(&self) -> usize { OPENED.with(Cell::get) }
    }
    impl Drop for Boundary {
        fn drop(&mut self) {
            REPLACEMENT.with(|slot| { slot.borrow_mut().take(); });
            TRACKED.with(|tracked| tracked.set(None));
            TARGET.with(|target| *target.borrow_mut() = None);
            OPENED.with(|count| count.set(0));
        }
    }
    struct Fixture { root: PathBuf, owner: ClosedCommandOwner }
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("fp005-first-open-{}-{}",
                std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
            fs::create_dir(&root).unwrap();
            for name in ["ledger", "public-home", "public-tmp"] {
                fs::create_dir(root.join(name)).unwrap();
            }
            fs::write(root.join("ledger/genesis.bin"), b"synthetic public genesis").unwrap();
            let mut header = [0u8; 64];
            header[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
            header[18..20].copy_from_slice(&263u16.to_le_bytes());
            fs::write(root.join("public.so"), header).unwrap();
            fs::write(root.join("node-process.log"), b"Error: synthetic public startup").unwrap();
            fs::write(root.join("ledger/validator.log"), []).unwrap();
            let owner = ClosedCommandOwner::new(&root, true).unwrap();
            Self { root, owner }
        }
        fn invoke(&self, kind: &str) -> bool {
            match kind {
                "genesis" => copy_public_genesis(&self.root).is_err(),
                "elf" => validate_inputs("11111111111111111111111111111111",
                    "11111111111111111111111111111111", &self.root.join("public.so")).is_err(),
                "log" => startup_error_category(&self.root).contains("unreadable=1"),
                _ => panic!("closed fixture kind"),
            }
        }
        fn fifo(&mut self) -> PathBuf {
            let path = self.root.join("synthetic-public-fifo");
            let mut command = Command::new("/usr/bin/mkfifo");
            command.arg("-m").arg("600").arg(&path);
            let output = self.owner.execute(&mut command, None, 4096, Duration::from_secs(2)).unwrap();
            assert!(output.status.success(), "owned bounded mkfifo fixture");
            assert!(self.owner.observer_probes.is_empty());
            self.owner.healthy().unwrap();
            path
        }
    }
    fn symlink_refused(kind: &'static str) {
        let fixture = Fixture::new();
        let boundary = Boundary::arm(kind, |path| {
            let retained = path.with_file_name("retained-public.bin");
            fs::rename(path, &retained).unwrap();
            std::os::unix::fs::symlink(&retained, path).unwrap();
        });
        assert!(fixture.invoke(kind), "FIRST_OPEN_SYMLINK_RACE_REFUSAL_REQUIRED");
        assert_eq!(boundary.opened(), 0, "FIRST_OPEN_NOFOLLOW_BEFORE_DESCRIPTOR_REQUIRED");
        assert!(!fixture.root.join("public-genesis.bin").exists());
        let root = fixture.root.clone();
        drop(boundary); drop(fixture);
        assert!(!root.exists(), "exact owned fixture cleanup");
    }
    fn fifo_refused(kind: &'static str) {
        let mut fixture = Fixture::new();
        let fifo = fixture.fifo();
        let boundary = Boundary::arm(kind, move |path| {
            fs::rename(path, path.with_file_name("retained-public.bin")).unwrap();
            fs::rename(&fifo, path).unwrap();
        });
        let deadline = ObserverDeadline::start();
        assert!(fixture.invoke(kind), "FIRST_OPEN_FIFO_REGULAR_INODE_REFUSAL_REQUIRED");
        assert!(deadline.elapsed_for(Duration::from_secs(2)).unwrap() < Duration::from_secs(2),
            "FIRST_OPEN_FIFO_NONBLOCK_DEADLINE_REQUIRED");
        assert_eq!(boundary.opened(), 1, "direct FIFO open must return before inode refusal");
        assert!(!fixture.root.join("public-genesis.bin").exists());
        let root = fixture.root.clone();
        drop(boundary); drop(fixture);
        assert!(!root.exists(), "exact owned FIFO fixture cleanup");
    }
    #[test]
    fn genesis_symlink_replacement_is_refused_before_first_descriptor() { symlink_refused("genesis"); }
    #[test]
    fn genesis_fifo_replacement_returns_before_first_read_deadline() { fifo_refused("genesis"); }
    #[test]
    fn elf_symlink_replacement_is_refused_before_first_descriptor() { symlink_refused("elf"); }
    #[test]
    fn elf_fifo_replacement_returns_before_first_read_deadline() { fifo_refused("elf"); }
    #[test]
    fn log_symlink_replacement_is_refused_before_first_descriptor() { symlink_refused("log"); }
    #[test]
    fn log_fifo_replacement_returns_before_first_read_deadline() { fifo_refused("log"); }
}

#[cfg(test)]
mod owned_observation_rpc_limits_tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde_json::{json, Value};

    fn program_data(length: usize) -> Vec<u8> {
        // Synthetic public loader3-shaped bytes; never an authenticated Bank.
        let mut data = vec![0u8; length];
        data[..4].copy_from_slice(&3u32.to_le_bytes());
        data[4..12].copy_from_slice(&42u64.to_le_bytes());
        data[12] = 1;
        data[13..45].fill(7);
        data
    }

    fn decoder_exchange(length: usize, limits: crate::rpc::RpcLimits)
        -> (Result<crate::rpc::NativeOriginalAccountExchange, crate::rpc::RpcError>, Vec<Value>, Vec<u8>) {
        let data = program_data(length);
        let account = json!({"owner":bs58::encode([0u8;32]).into_string(),
            "data":[STANDARD.encode(&data),"base64"],"executable":false,
            "lamports":1,"rentEpoch":0,"space":length});
        let fixture = crate::rpc::native_terminal_tests::Fixture::with_url_bounded(
            |_| vec![("getMultipleAccounts",json!({"context":{"slot":42},"value":[account]}))],
            8_388_608);
        let result = fixture.client_with_limits(limits).native_multiple_accounts(&[[8u8;32]],42);
        // Always close the sole existing HTTP fixture before caller assertions.
        let requests = fixture.finish();
        (result, requests, data)
    }

    #[test]
    fn owned_rpc_size_caps_preserve_existing_time_header_and_chunk_limits() {
        let run = super::retained_owned_run_tests::fake_owned();
        let limits = run.owned_observation_rpc_limits().unwrap();
        let default = crate::rpc::RpcLimits::default();
        assert_eq!(limits.max_body_bytes, 8_388_608);
        assert_eq!(limits.max_account_data_bytes, 1_048_576);
        assert_eq!(limits.connect_timeout, default.connect_timeout);
        assert_eq!(limits.read_timeout, default.read_timeout);
        assert_eq!(limits.write_timeout, default.write_timeout);
        assert_eq!(limits.exchange_timeout, default.exchange_timeout);
        assert_eq!(limits.max_header_bytes, default.max_header_bytes);
        assert_eq!(limits.max_chunks, default.max_chunks);
    }

    #[test]
    fn exact_pinned_elf_limit_passes_and_one_over_refuses_before_rpc() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        let launch = run.process.original_launch.as_mut().unwrap();
        let path = launch.elf.path.clone();
        fs::write(&path, vec![0u8; 1_048_576 - 45]).unwrap();
        launch.elf = PublicFilePin::capture(&path).unwrap();
        assert!(run.owned_observation_rpc_limits().is_ok());
        fs::write(&path, vec![0u8; 1_048_576 - 45 + 1]).unwrap();
        run.process.original_launch.as_mut().unwrap().elf = PublicFilePin::capture(&path).unwrap();
        let error = run.owned_observation_rpc_limits().unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn actual_rpc_decoder_accepts_large_synthetic_programdata_with_owned_limits() {
        let run = super::retained_owned_run_tests::fake_owned();
        let limits = run.owned_observation_rpc_limits().unwrap();
        drop(run);
        let (result, requests, data) = decoder_exchange(45 + 750_896, limits);
        let exchange = result.expect("OWNED_RPC_PROGRAMDATA_SIZE_REQUIRED");
        assert_eq!(requests.len(),1);
        assert_eq!(requests[0]["params"], json!([[bs58::encode([8u8;32]).into_string()],
            {"commitment":"finalized","minContextSlot":42,"encoding":"base64"}]));
        assert_eq!(exchange.snapshot().context_slot,42);
        assert_eq!(exchange.snapshot().accounts[0].as_ref().unwrap().data,data);
        assert!(exchange.response_body().len() <= crate::rpc::RpcLimits::default().max_body_bytes);
        assert!(exchange.response_body().len() > crate::rpc::RpcLimits::default().max_account_data_bytes);
        assert!(exchange.response_body().len() <= 8_388_608);
        assert_eq!(exchange.transport(),crate::rpc::RpcTransport::Loopback);
    }

    #[test]
    fn actual_rpc_decoder_refuses_default_account_cap_for_same_large_programdata() {
        // Isolate the existing default 64 KiB account cap from HTTP frame size.
        let limits = crate::rpc::RpcLimits { max_body_bytes:8_388_608,
            ..crate::rpc::RpcLimits::default() };
        let (result, requests, _) = decoder_exchange(45 + 750_896, limits);
        assert_eq!(requests.len(),1);
        assert!(matches!(result,Err(crate::rpc::RpcError::LimitExceeded)),
            "DEFAULT_ACCOUNT_SIZE_CAUSAL_REFUSAL_REQUIRED");
    }

    #[test]
    fn actual_rpc_decoder_accepts_exact_account_cap_and_refuses_one_byte_over() {
        let run = super::retained_owned_run_tests::fake_owned();
        let limits = run.owned_observation_rpc_limits().unwrap();
        drop(run);
        let (exact, exact_requests, data) = decoder_exchange(1_048_576, limits);
        let (over, over_requests, _) = decoder_exchange(1_048_577, limits);
        assert_eq!(exact_requests.len(),1);
        assert_eq!(over_requests.len(),1);
        assert_eq!(exact.unwrap().snapshot().accounts[0].as_ref().unwrap().data,data);
        assert!(matches!(over,Err(crate::rpc::RpcError::LimitExceeded)),
            "OWNED_ACCOUNT_ONE_BYTE_OVER_REFUSAL_REQUIRED");
    }
}


// Frozen observed lsof format controls: retained public bytes, no live issuer.
#[cfg(test)]
mod closed_tcp_info_tests {
    use super::*;
    #[cfg(target_os="linux")]
    #[test]
    fn linux_udp_queue_pair_without_tcp_state_preserves_closed_socket_boundary() {
        let good="p42\0\nf7\0tIPv4\0PUDP\0n127.0.0.1:8888\0TQR=0\0TQS=0\0\n";
        assert!(exact_owned_socket_census(good.as_bytes(),42).is_ok(),"LINUX_UDP_PAIRED_QUEUES_WITHOUT_TCP_STATE_REQUIRED");
        assert!(exact_owned_rpc_listener(good.as_bytes(),42,8888).is_err());
        let ipv6=good.replace("tIPv4","tIPv6").replace("127.0.0.1:8888","[::1]:8888");
        assert!(exact_owned_socket_census(ipv6.as_bytes(),42).is_ok());
        assert!(exact_owned_socket_census(good.replace("TQR=0","TQR=18446744073709551615")
            .replace("TQS=0","TQS=18446744073709551615").as_bytes(),42).is_ok());
        for (old,new) in [("PUDP","PTCP"),("PUDP\0",""),("PUDP\0","PUDP\0PUDP\0"),("PUDP\0","PUDP\0PTCP\0"),
            ("TQR=0\0",""),("TQS=0\0",""),("TQS=0","TQS=00"),
            ("TQR=0","TQR=18446744073709551616"),("TQR=0","TQR=0\0TQR=0"),
            ("TQS=0","TQS=0\0TXY=0"),("127.0.0.1:8888","8.8.8.8:8888"),
            ("127.0.0.1:8888","*:8888"),("p42","p43")] {
            assert!(exact_owned_socket_census(good.replace(old,new).as_bytes(),42).is_err(),"{old} -> {new}");
        }
    }
    const ACTUAL: &[u8] =
        b"p65799\0\nf3\0tIPv4\0PTCP\0n127.0.0.1:52589\0TST=LISTEN\0TQR=0\0TQS=0\0\n";
    fn accepted(bytes: &[u8]) {
        assert!(exact_owned_rpc_listener(bytes, 65799, 52589).is_ok(),
            "ACTUAL_MACOS_TCP_INFO_LISTENER_REQUIRED");
        assert!(exact_owned_socket_census(bytes, 65799).is_ok(),
            "ACTUAL_MACOS_TCP_INFO_CENSUS_REQUIRED");
    }
    fn refused(bytes: &[u8]) {
        assert!(exact_owned_rpc_listener(bytes, 65799, 52589).is_err());
        assert!(exact_owned_socket_census(bytes, 65799).is_err());
    }
    #[test]
    fn actual_captured_macos_zero_queue_pair_is_accepted() {
        accepted(ACTUAL);
    }
    #[test]
    fn absent_and_canonical_u64_queue_pair_are_accepted() {
        let original = std::str::from_utf8(ACTUAL).unwrap();
        accepted(original.replace("TQR=0\0TQS=0\0", "").as_bytes());
        for (qr, qs) in [("1", "2"), ("18446744073709551615", "18446744073709551615")] {
            accepted(original.replace("TQR=0", &format!("TQR={qr}"))
                .replace("TQS=0", &format!("TQS={qs}")).as_bytes());
        }
    }
    #[test]
    fn duplicate_unknown_and_partial_tcp_info_are_refused() {
        let original = std::str::from_utf8(ACTUAL).unwrap();
        for extra in ["TST=LISTEN\0", "TQR=0\0", "TQS=0\0", "TXY=0\0", "TQRX=0\0"] {
            refused(original.replace("TQS=0\0", &format!("TQS=0\0{extra}")).as_bytes());
        }
        for field in ["TQR=0\0", "TQS=0\0", "TST=LISTEN\0"] {
            refused(original.replace(field, "").as_bytes());
        }
    }
    #[test]
    fn malformed_and_overflow_queue_values_are_refused() {
        let original = std::str::from_utf8(ACTUAL).unwrap();
        for value in ["", "00", "+0", "-0", " 0", "0 ", "1x", "18446744073709551616"] {
            for key in ["TQR", "TQS"] {
                refused(original.replace(&format!("{key}=0"), &format!("{key}={value}")).as_bytes());
            }
        }
        let mut invalid_utf8 = ACTUAL.to_vec();
        let position = invalid_utf8.windows(5).position(|window| window == b"TQR=0").unwrap();
        invalid_utf8[position + 4] = 0xff;
        refused(&invalid_utf8);
    }
    #[test]
    fn foreign_pid_endpoint_and_ownership_fields_remain_refused() {
        assert!(exact_owned_rpc_listener(ACTUAL, 65798, 52589).is_err());
        assert!(exact_owned_socket_census(ACTUAL, 65798).is_err());
        assert!(exact_owned_rpc_listener(ACTUAL, 65799, 52590).is_err());
        let original = std::str::from_utf8(ACTUAL).unwrap();
        for (old, new) in [("p65799", "p65798"), ("p65799", "p065799"),
            ("127.0.0.1:", "8.8.8.8:"), ("127.0.0.1:", "*:"), ("f3", "f03"),
            ("f3\0", "f3\0f4\0"), ("tIPv4\0", ""), ("n127.0.0.1:52589\0", "")] {
            refused(original.replace(old, new).as_bytes());
        }
    }
}

#[cfg(test)]
mod owned_clock_recapture_tests {
    // Synthetic native transport + explicit synthetic custody gate only.
    // These controls never construct ClosedOwnedRun or an owned capability.
    use super::*;
    use anchor_lang::{solana_program::{bpf_loader_upgradeable, program_option::COption, program_pack::Pack}, AccountSerialize};
    use anchor_spl::token::spl_token::state::{Account, AccountState, Mint};
    use crate::{indexer::{run::abi_digest, origin_artifact::verify_public_genesis},
        reconcile::{DevnetProfile, DevnetProfileBindings, DemoProfileBindings, ExpectedRoles,
            LocalRehearsalProfile, LocalRehearsalProfileBindings, ReconcileError},
        rpc::{AccountSnapshot, RpcAccount, LoopbackRpc, RpcLimits, RpcTransport}};
    use market_client::state;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde_json::{json, Value};
    use solana_genesis_config::GenesisConfig;
    use std::{sync::mpsc, thread};

    pub(super) fn clock_row(slot: u64, timestamp: i64) -> RpcAccount {
        RpcAccount { owner: "Sysvar1111111111111111111111111111111111111".parse::<Pubkey>().unwrap().to_bytes(),
            data: bincode::serialize(&anchor_lang::solana_program::clock::Clock {
                slot, unix_timestamp: timestamp, ..Default::default() }).unwrap(),
            executable: false, lamports: 1, rent_epoch: 0, space: Some(40) }
    }
fn fixture() -> (DevnetProfile, AccountSnapshot) {
    let program = market_client::ID.to_bytes();
    let (config, bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID);
    let (referral, referral_bump) =
        Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &market_client::ID);
    let pd = Pubkey::find_program_address(&[&program], &bpf_loader_upgradeable::ID).0;
    let mut elf = vec![0; 64];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    let b = DevnetProfileBindings {
        genesis: [9; 32],
        program,
        config: config.to_bytes(),
        program_data: pd.to_bytes(),
        mint: [5; 32],
        referral_vault: referral.to_bytes(),
        upgrade_authority: [6; 32],
        elf_digest: Sha256::digest(&elf).into(),
        elf_byte_length: 64,
        abi_digest: abi_digest(),
        roles: ExpectedRoles {
            admin: [1; 32],
            creator: [2; 32],
            resolver: [3; 32],
            pauser: [4; 32],
            usdc_mint: [5; 32],
            rent_refund_to: [7; 32],
        },
    };
    let c = state::Config {
        version: 1,
        bump,
        seq: 1,
        admin: b.roles.admin.into(),
        creator_authority: b.roles.creator.into(),
        resolver_authority: b.roles.resolver.into(),
        pauser_authority: b.roles.pauser.into(),
        usdc_mint: b.mint.into(),
        referral_vault: referral,
        referral_vault_bump: referral_bump,
        treasury_destination: b.roles.rent_refund_to.into(),
        ..state::Config::default()
    };
    let mut config_bytes = Vec::new();
    c.try_serialize(&mut config_bytes).unwrap();
    let mint = Mint {
        mint_authority: COption::None,
        supply: 1_000_000_000,
        decimals: 6,
        is_initialized: true,
        freeze_authority: COption::None,
    };
    let mut mint_bytes = vec![0; Mint::LEN];
    Mint::pack(mint, &mut mint_bytes).unwrap();
    let token = Account {
        mint: b.mint.into(),
        owner: config,
        state: AccountState::Initialized,
        ..Account::default()
    };
    let mut token_bytes = vec![0; Account::LEN];
    Account::pack(token, &mut token_bytes).unwrap();
    let mut program_bytes = 2u32.to_le_bytes().to_vec();
    program_bytes.extend(pd.as_ref());
    let mut pd_bytes = 3u32.to_le_bytes().to_vec();
    pd_bytes.extend(10u64.to_le_bytes());
    pd_bytes.push(1);
    pd_bytes.extend(b.upgrade_authority);
    pd_bytes.extend(elf);
    let row = |owner, data: Vec<u8>, executable| {
        Some(RpcAccount {
            owner,
            data,
            executable,
            lamports: 1,
            rent_epoch: 0,
            space: None,
        })
    };
    let snapshot = AccountSnapshot {
        context_slot: 12,
        accounts: vec![
            row(bpf_loader_upgradeable::ID.to_bytes(), program_bytes, true),
            row(bpf_loader_upgradeable::ID.to_bytes(), pd_bytes, false),
            row(program, config_bytes, false),
            row(anchor_spl::token::ID.to_bytes(), mint_bytes, false),
            row(anchor_spl::token::ID.to_bytes(), token_bytes, false),
        ],
    };
    (DevnetProfile::new(b).unwrap(), snapshot)
}
    fn local_fixture(endpoint: &str) -> (LocalRehearsalProfile, AccountSnapshot) {
        let (profile, snapshot, _, _) = local_fixture_data(endpoint);
        (profile, snapshot)
    }
    pub(super) fn local_fixture_data(endpoint: &str) -> (LocalRehearsalProfile, AccountSnapshot, Vec<u8>, Vec<u8>) {
        let (devnet, mut snapshot) = fixture();
        snapshot.accounts.push(Some(clock_row(12, 1000)));
        let authority: Option<[u8;32]> = None;
        let pd = snapshot.accounts[1].as_mut().unwrap();
        pd.data[4..12].copy_from_slice(&0u64.to_le_bytes());
        pd.data[12] = u8::from(authority.is_some());
        pd.data[13..45].copy_from_slice(&authority.unwrap_or([0; 32]));
        let mut cfg = GenesisConfig::default();
        cfg.creation_time = 1_700_000_000;
        for index in 0..2 {
            let key = devnet.account_keys()[index];
            let row = snapshot.accounts[index].as_ref().unwrap();
            let native = cfg
                .accounts
                .entry(bs58::encode(key).into_string().parse().unwrap())
                .or_default();
            native.owner = bs58::encode(row.owner).into_string().parse().unwrap();
            native.lamports = row.lamports;
            native.executable = row.executable;
            native.data = row.data.clone();
        }
        let bytes = bincode::serialize(&cfg).unwrap();
        let artifact_digest: [u8; 32] = Sha256::digest(&bytes).into();
        let proof = verify_public_genesis(
            &bytes,
            artifact_digest,
            cfg.hash().to_bytes(),
            devnet.bindings().program,
            devnet.bindings().elf_digest,
        )
        .unwrap();
        let mut bindings = DemoProfileBindings::from(devnet.bindings());
        bindings.genesis = cfg.hash().to_bytes();
        bindings.upgrade_authority = authority;
        let profile = LocalRehearsalProfile::new(
            endpoint,
            LocalRehearsalProfileBindings {
                accounts: bindings,
                genesis_artifact_digest: artifact_digest,
            },
            &proof,
        )
        .unwrap();
        let elf = snapshot.accounts[1].as_ref().unwrap().data[45..].to_vec();
        (profile, snapshot, bytes, elf)
    }

    pub(super) fn entity(snapshot: &AccountSnapshot) -> Vec<u8> {
        let rows: Vec<_> = snapshot.accounts.iter().map(|row| match row {
            None => Value::Null,
            Some(row) => {
                let mut value = json!({"owner":bs58::encode(row.owner).into_string(),
                    "data":[STANDARD.encode(&row.data),"base64"], "executable":row.executable,
                    "lamports":row.lamports,"rentEpoch":row.rent_epoch});
                if let Some(space) = row.space { value["space"] = json!(space); }
                value
            },
        }).collect();
        serde_json::to_vec_pretty(&json!({"jsonrpc":"2.0","id":1,
            "result":{"context":{"slot":snapshot.context_slot},"value":rows}})).unwrap()
    }
    fn script<T>(snapshots: Vec<AccountSnapshot>, drift: Option<usize>,
        action: impl FnOnce(&LoopbackRpc, &LocalRehearsalProfile) -> T)
        -> (T, Vec<Vec<u8>>, Vec<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let endpoint = format!("http://{}/",listener.local_addr().unwrap());
        let (profile, _) = local_fixture(&endpoint);
        let genesis = profile.bindings().genesis;
        let bodies: Vec<_> = snapshots.iter().map(entity).collect();
        let served = bodies.clone();
        let rpc = LoopbackRpc::new(&endpoint,RpcLimits::default()).expect("CLOCK_FIXTURE_CONSTRUCTOR");
        let (done, completion) = mpsc::channel();
        let task = thread::spawn(move || {
            let deadline = Instant::now();
            let mut requests = Vec::new();
            let mut account_calls = 0;
            let mut genesis_calls = 0;
            loop {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).expect("CLOCK_FIXTURE_STREAM_BLOCKING");
                        stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                        stream.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
                        let mut header = Vec::new();
                        while !header.ends_with(b"\r\n\r\n") {
                            let mut byte = [0]; stream.read_exact(&mut byte).unwrap();
                            header.push(byte[0]); assert!(header.len() < 8192);
                        }
                        let header = String::from_utf8(header).unwrap();
                        let length: usize = header.lines().find_map(|line|
                            line.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();
                        assert!(length < 16384);
                        let mut request = vec![0;length]; stream.read_exact(&mut request).unwrap();
                        let value: Value = serde_json::from_slice(&request).unwrap();
                        requests.push(request); assert!(requests.len() <= 6);
                        let body = match value["method"].as_str().unwrap() {
                            "getGenesisHash" => { genesis_calls += 1;
                                let actual = if drift == Some(genesis_calls) { [8;32] } else { genesis };
                                serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,
                                    "result":bs58::encode(actual).into_string()})).unwrap() },
                            "getMultipleAccounts" => { let body = served.get(account_calls)
                                .expect("unexpected extra whole capture").clone(); account_calls += 1; body },
                            method => panic!("unexpected method {method}"),
                        };
                        let header = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len());
                        stream.write_all(header.as_bytes()).unwrap(); stream.write_all(&body).unwrap();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if completion.try_recv().is_ok() { return requests; }
                        assert!(deadline.elapsed() < Duration::from_secs(5));
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(e) => panic!("synthetic accept {e}"),
                }
            }
        });
        let result = action(&rpc,&profile);
        let signaled = done.send(());
        let joined = task.join();
        signaled.expect("CLOCK_FIXTURE_CLEANUP_SIGNAL");
        let requests = joined.expect("CLOCK_FIXTURE_HTTP_SERVER");
        (result,requests,bodies)
    }
    fn pair() -> Vec<AccountSnapshot> {
        let (_, mut first) = local_fixture("http://127.0.0.1:18999/");
        first.accounts[5] = Some(clock_row(13,1000));
        let mut second = first.clone(); second.context_slot = 13;
        vec![first,second]
    }
    fn read(rpc: &LoopbackRpc, profile: &LocalRehearsalProfile,
        rejected: &mut OwnedContextRejections) -> std::io::Result<crate::reconcile::OriginalDemoContext> {
        let digest = profile.digest();
        read_owned_original_demo_context(rpc,profile,0,11,rejected,|| {
            if profile.digest() != digest || rpc.endpoint() != profile.endpoint() { return Err(custody_error()); }
            Ok(())
        })
    }
    #[test]
    fn forward_clock_recaptures_exact_whole_response() {
        let ((result,rejected,keys),requests,bodies) = script(pair(),None,|rpc,profile| {
            let mut rejected = OwnedContextRejections::default();
            (read(rpc,profile,&mut rejected),rejected,profile.account_keys())
        });
        // script has signaled, joined and closed its listener before any assertion.
        // Only an exact first Account/forward-Clock refusal may reach the causal marker.
        let expected_calls = if result.is_err() { 3 } else { 6 };
        assert_eq!(requests.len(),expected_calls,"CLOCK_FIXTURE_EXCHANGE_SEQUENCE");
        let parsed: Vec<Value> = requests.iter().map(|raw|
            serde_json::from_slice(raw).expect("CLOCK_FIXTURE_REQUEST_JSON")).collect();
        let expected_methods: Vec<&str> = ["getGenesisHash","getMultipleAccounts","getGenesisHash"]
            .into_iter().cycle().take(expected_calls).collect();
        let methods: Vec<&str> = parsed.iter().map(|value|
            value["method"].as_str().expect("CLOCK_FIXTURE_REQUEST_METHOD")).collect();
        assert_eq!(methods,expected_methods,"CLOCK_FIXTURE_EXCHANGE_SEQUENCE");
        let mut expected_keys = keys.to_vec();
        expected_keys.push("SysvarC1ock11111111111111111111111111111111"
            .parse::<Pubkey>().expect("CLOCK_FIXTURE_CLOCK_KEY").to_bytes());
        let encoded: Vec<String> = expected_keys.iter().map(|key| bs58::encode(key).into_string()).collect();
        for (index, method) in methods.iter().enumerate() {
            let params = if *method == "getMultipleAccounts" {
                json!([encoded,{"commitment":"finalized","minContextSlot":11,"encoding":"base64"}])
            } else { json!([]) };
            let exact = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string().into_bytes();
            assert_eq!(requests[index],exact,"CLOCK_FIXTURE_EXACT_REQUEST_BODY");
        }
        assert_eq!(bodies.len(),2,"CLOCK_FIXTURE_SCRIPT_SHAPE");
        assert_eq!(rejected.count,1,"CLOCK_FIXTURE_REJECTION_COUNT");
        assert!(rejected.failed_recapture.is_none(),"CLOCK_FIXTURE_UNEXPECTED_SECOND_REJECTION");
        let first = rejected.first_rejected.as_ref().expect("CLOCK_FIXTURE_FIRST_MISSING");
        assert_eq!(first.request_body(),requests[1].as_slice(),"CLOCK_FIXTURE_FIRST_REQUEST_RAW");
        assert_eq!(first.response_body(),bodies[0].as_slice(),"CLOCK_FIXTURE_FIRST_RESPONSE_RAW");
        assert_eq!(first.transport(),RpcTransport::Loopback,"CLOCK_FIXTURE_FIRST_TRANSPORT");
        assert_eq!(first.account_keys(),expected_keys.as_slice(),"CLOCK_FIXTURE_FIRST_KEYS");
        assert_eq!(first.min_context_slot(),11,"CLOCK_FIXTURE_FIRST_FLOOR");
        assert_eq!(first.snapshot().context_slot,12,"CLOCK_FIXTURE_FIRST_CONTEXT");
        let first_clock: anchor_lang::solana_program::clock::Clock = bincode::deserialize(
            &first.snapshot().accounts[5].as_ref().expect("CLOCK_FIXTURE_FIRST_CLOCK_MISSING").data)
            .expect("CLOCK_FIXTURE_FIRST_CLOCK_DECODE");
        assert_eq!(first_clock.slot,13,"CLOCK_FIXTURE_FIRST_CLOCK_SLOT");
        assert_eq!(first_clock.unix_timestamp,1000,"CLOCK_FIXTURE_FIRST_CLOCK_TIME");
        if let Err(error) = &result {
            assert_eq!(error.kind(),std::io::ErrorKind::InvalidData,"CLOCK_FIXTURE_UNEXPECTED_ERROR_KIND");
            assert_eq!(error.get_ref().and_then(|cause| cause.downcast_ref::<ReconcileError>()),
                Some(&ReconcileError::Account),"CLOCK_FIXTURE_UNEXPECTED_CAUSE");
            assert_eq!(requests.len(),3,"CLOCK_FIXTURE_CAUSAL_CALL_COUNT");
        }
        let original = result.expect("OWNED_WHOLE_CONTEXT_RECAPTURE_REQUIRED");
        assert_eq!(requests.len(),6,"CLOCK_FIXTURE_POSITIVE_CALL_COUNT");
        assert_eq!(original.context().context_slot(),13);
        assert_eq!(original.context().unix_ms(),1_000_000);
        assert_eq!(original.exchange().request_body(),requests[4].as_slice());
        assert_eq!(original.exchange().response_body(),bodies[1].as_slice());
        assert_eq!(original.exchange().transport(),RpcTransport::Loopback);
        // The recapture keeps the caller's floor: History binds it exactly.
        assert_eq!(original.exchange().min_context_slot(),11);
        assert_eq!(original.exchange().account_keys(),expected_keys.as_slice());
        let second_clock: anchor_lang::solana_program::clock::Clock = bincode::deserialize(
            &original.exchange().snapshot().accounts[5].as_ref().expect("CLOCK_FIXTURE_SECOND_CLOCK_MISSING").data)
            .expect("CLOCK_FIXTURE_SECOND_CLOCK_DECODE");
        assert_eq!(second_clock.slot,13);
        assert_eq!(second_clock.unix_timestamp,1000);
        let mut keys = original.context().bindings().clone();
        assert_eq!(original.exchange().account_keys()[..5],
            [keys.program,keys.program_data,keys.config,keys.mint,keys.referral_vault]);
        assert_eq!(original.exchange().account_keys()[5],
            "SysvarC1ock11111111111111111111111111111111".parse::<Pubkey>().unwrap().to_bytes());
        let request: Value = serde_json::from_slice(&requests[4]).unwrap();
        assert_eq!(request["params"][1]["minContextSlot"],11);
        keys.genesis = [0;32]; // A caller DTO mutation cannot change retained raw.
        assert_eq!(original.exchange().response_body(),bodies[1].as_slice());
    }
    #[test]
    fn public_strict_clock_mismatch_never_recaptures() {
        let first = pair().remove(0);
        let (result,requests,_) = script(vec![first],None,|rpc,profile|
            crate::reconcile::read_original_demo_context(rpc,profile,0,11));
        assert_eq!(result.unwrap_err(),ReconcileError::Account);
        assert_eq!(requests.len(),3);
    }
    #[test]
    fn two_forward_mismatches_are_bounded_and_never_issue() {
        let mut samples = pair(); samples[1].accounts[5] = Some(clock_row(14,1000));
        let ((result,rejected),requests,bodies) = script(samples,None,|rpc,profile| {
            let mut rejected = OwnedContextRejections::default();
            (read(rpc,profile,&mut rejected),rejected)
        });
        assert!(result.is_err()); assert_eq!(requests.len(),6); assert_eq!(rejected.count,2);
        assert_eq!(rejected.first_rejected.as_ref().unwrap().response_body(),bodies[0].as_slice());
        assert_eq!(rejected.failed_recapture.as_ref().unwrap().response_body(),bodies[1].as_slice());
    }
    #[test]
    fn all_other_failures_refuse_without_recapture() {
        for fault in 0..14 {
            let mut first = pair().remove(0);
            match fault {
                0 => first.accounts[5].as_mut().unwrap().owner = [0;32],
                1 => first.accounts[5].as_mut().unwrap().executable = true,
                2 => first.accounts[5].as_mut().unwrap().lamports = 0,
                3 => first.accounts[5].as_mut().unwrap().data.push(0),
                4 => first.accounts[5] = Some(clock_row(13,-1)),
                5 => first.accounts[5] = Some(clock_row(13,i64::MAX)),
                6 => first.accounts[5] = Some(clock_row(11,1000)),
                7 => first.context_slot = 10,
                8 => first.accounts[2].as_mut().unwrap().data[18] ^= 1,
                9 => first.accounts[1].as_mut().unwrap().data[52] ^= 1,
                10 => first.accounts[3].as_mut().unwrap().owner = [0;32],
                11 => first.accounts[4] = None,
                12 => first.accounts[5].as_mut().unwrap().space = Some(41),
                _ => { first.accounts[5].as_mut().unwrap().data.pop(); },
            }
            let (result,requests,_) = script(vec![first],None,|rpc,profile|
                read(rpc,profile,&mut OwnedContextRejections::default()));
            assert!(result.is_err(),"fault {fault}");
            assert!(requests.len() <= 3,"fault {fault}");
        }
        for drift in [1,2] {
            let (result,requests,_) = script(vec![pair().remove(0)],Some(drift),|rpc,profile|
                read(rpc,profile,&mut OwnedContextRejections::default()));
            assert!(result.is_err()); assert_eq!(requests.len(),if drift == 1 {1} else {3});
        }
    }
    #[test]
    fn first_success_preserves_three_exchanges() {
        let mut first = pair().remove(0); first.accounts[5] = Some(clock_row(12,1000));
        let (result,requests,bodies) = script(vec![first],None,|rpc,profile|
            read(rpc,profile,&mut OwnedContextRejections::default()));
        assert_eq!(requests.len(),3);
        assert_eq!(result.unwrap().exchange().response_body(),bodies[0].as_slice());
    }
    #[test]
    fn synthetic_custody_gate_loss_refuses_before_or_after_capture() {
        for fail_at in 0..4 {
            let (result,requests,_) = script(pair(),None,|rpc,profile| {
                let expected_profile = profile.digest();
                let expected_incarnation = std::sync::Arc::new(());
                let mut actual_incarnation = expected_incarnation.clone();
                let mut actual_profile = expected_profile;
                let mut checks = 0;
                read_owned_original_demo_context(rpc,profile,0,11,&mut OwnedContextRejections::default(),|| {
                    if checks == fail_at {
                        if fail_at % 2 == 0 { actual_incarnation = std::sync::Arc::new(()); }
                        else { actual_profile = [0;32]; }
                    }
                    checks += 1;
                    if actual_profile != expected_profile
                        || !std::sync::Arc::ptr_eq(&actual_incarnation,&expected_incarnation) { return Err(custody_error()); }
                    Ok(())
                })
            });
            assert!(result.is_err());
            assert_eq!(requests.len(),[0,3,3,6][fail_at]);
        }
    }
    #[test]
    fn recapture_below_the_forward_clock_is_refused() {
        // The recapture keeps the caller's floor, so its own context must reach
        // the refused Clock: a repeated context with a matching Clock is refused.
        let mut samples = pair(); samples[1].context_slot = 12; samples[1].accounts[5] = Some(clock_row(12,1000));
        let ((result,rejected),requests,bodies) = script(samples,None,|rpc,profile| {
            let mut rejected = OwnedContextRejections::default();
            (read(rpc,profile,&mut rejected),rejected)
        });
        assert!(result.is_err()); assert_eq!(requests.len(),6); assert_eq!(rejected.count,2);
        assert_eq!(rejected.failed_recapture.as_ref().unwrap().response_body(),bodies[1].as_slice());
    }
    #[test]
    fn second_time_regression_is_refused() {
        let mut samples = pair(); samples[1].accounts[5] = Some(clock_row(13,999));
        let (result,requests,_) = script(samples,None,|rpc,profile|
            read(rpc,profile,&mut OwnedContextRejections::default()));
        assert!(result.is_err()); assert_eq!(requests.len(),6);
    }
    #[test]
    fn rejected_raw_is_bounded_diagnostics_only() {
        let mut retained = OwnedContextRejections::default();
        let mut original_first = Vec::new();
        for turn in 0..3 {
            let mut samples = pair(); samples[1].accounts[5] = Some(clock_row(14,1000));
            let ((result,new),requests,bodies) = script(samples,None,|rpc,profile| {
                let mut new = OwnedContextRejections::default();
                (read(rpc,profile,&mut new),new)
            });
            assert!(result.is_err()); assert_eq!(requests.len(),6);
            if turn == 0 { original_first = bodies[0].clone(); }
            retained.merge(new);
            assert_eq!(retained.first_rejected.as_ref().unwrap().response_body(),original_first.as_slice());
            assert!(retained.failed_recapture.is_some());
        }
        assert_eq!(retained.count,6);
        retained.count = u64::MAX;
        retained.merge(OwnedContextRejections { count: 1,..Default::default() });
        assert_eq!(retained.count,u64::MAX);
    }
    #[test]
    fn context_deadline_refuses_backwards_utc_and_elapsed_budget() {
        let backwards = ObserverDeadline { instant: Instant::now(), utc: SystemTime::now() + Duration::from_secs(1) };
        assert!(backwards.elapsed_for(Duration::from_secs(18)).is_err());
        let old = ObserverDeadline { instant: Instant::now() - Duration::from_secs(19),
            utc: SystemTime::now() - Duration::from_secs(19) };
        assert!(old.elapsed_for(Duration::from_secs(18)).unwrap() >= Duration::from_secs(18));
    }
}

#[cfg(test)]
mod owned_first_public_bytes_tests {
    use super::*;
    #[test]
    fn data_getter_reads_only_retained_first_with_actual_pin() {
        let run=super::retained_owned_run_tests::fake_owned();
        let bytes=run.public_genesis_bytes().unwrap();
        let actual=run.public_genesis().unwrap();
        assert_eq!(bytes.len() as u64,actual.byte_length);
        assert_eq!(format!("{:x}",Sha256::digest(&bytes)),actual.sha256);
        assert_eq!(bytes,run.public_genesis_bytes().unwrap());
    }
    #[test]
    fn changed_first_cannot_supply_startup_native_profile_bytes() {
        let run=super::retained_owned_run_tests::fake_owned();
        let first=run.public_genesis().unwrap().path.clone();
        fs::set_permissions(&first,fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(&first,b"synthetic changed FIRST").unwrap();
        assert!(run.public_genesis_bytes().is_err(),"OWNED_STARTUP_FIRST_BYTES_REQUIRED");
    }
}


#[cfg(test)]
mod fp005_slot_profile_tests {
    use super::*;
    use std::ffi::OsString;

    fn args(profile: Option<ValidatorSlotProfile>, mode: ValidatorLaunchMode) -> Vec<OsString> {
        let mut command = Command::new("synthetic-validator-not-executed");
        let config = Path::new("/synthetic-owned-run/public-config.yml");
        let root = Path::new("/synthetic-owned-run");
        let elf = Path::new("/synthetic-public/flashpoint_market.so");
        if let Some(profile) = profile {
            configure_validator_args_with_slot_profile(&mut command, 18899,
                "synthetic-public-mint", "http://127.0.0.1:18899/", config, root,
                elf, "synthetic-public-authority", LedgerHistoryProfile::OwnedRun, profile, mode);
        } else {
            configure_validator_args(&mut command, 18899, "synthetic-public-mint",
                "http://127.0.0.1:18899/", config, root, elf,
                "synthetic-public-authority", LedgerHistoryProfile::OwnedRun, mode);
        }
        command.get_args().map(OsString::from).collect()
    }
    #[test]
    fn legacy_wrapper_exact8() {
        let old = args(None, ValidatorLaunchMode::FreshReset);
        assert_eq!(old, args(Some(ValidatorSlotProfile::Eight), ValidatorLaunchMode::FreshReset));
        assert_eq!(old.windows(2).filter(|pair| pair[0] == "--ticks-per-slot"
            && pair[1] == "8").count(), 1);
    }
    #[test]
    fn selected64_changes_only_tick_value() {
        let mut expected = args(None, ValidatorLaunchMode::FreshReset);
        let index = expected.iter().position(|arg| arg == "--ticks-per-slot").unwrap();
        assert_eq!(expected[index + 1], "8");
        expected[index + 1] = OsString::from("64");
        let actual = args(Some(ValidatorSlotProfile::Fp005SixtyFour), ValidatorLaunchMode::FreshReset);
        assert_eq!(actual, expected);
        assert_eq!(actual.iter().filter(|arg| *arg == "--ticks-per-slot").count(), 1);
    }
    #[test]
    fn restart64_removes_only_reset() {
        let fresh = args(Some(ValidatorSlotProfile::Fp005SixtyFour), ValidatorLaunchMode::FreshReset);
        let restart = args(Some(ValidatorSlotProfile::Fp005SixtyFour), ValidatorLaunchMode::OwnedRestart);
        assert_eq!(restart, fresh.into_iter().filter(|arg| arg != "--reset").collect::<Vec<_>>());
        assert!(!restart.iter().any(|arg| arg == "--reset" || arg == "--warp-slot"));
        assert!(restart.windows(2).any(|pair| pair[0] == "--ticks-per-slot" && pair[1] == "64"));
    }
    #[test]
    fn retained_selector_drift_refuses_before_restart() {
        let mut run = retained_owned_run_tests::fake_owned();
        let launch = run.process.original_launch.as_mut().unwrap();
        launch.slot_profile = ValidatorSlotProfile::Fp005SixtyFour;
        assert!(launch.verify().is_err()); // original argv remains eight
        launch.args = launch.command(ValidatorLaunchMode::FreshReset)
            .get_args().map(OsString::from).collect();
        assert!(launch.verify().is_ok());
        launch.slot_profile = ValidatorSlotProfile::Eight;
        assert!(launch.verify().is_err()); // retained original argv remains sixty-four
        assert!(run.restart_retained(|_| panic!("drift refused before callback")).is_err());
    }
}

// BEGIN FP005 SAME IMAGE QUALIFICATION OWNER SEAM.
// Test selection DATA only. Production authority and unsafe-code refusal stay intact.
#[cfg(test)]
pub(crate) struct SameImageQualificationDeadline { deadline: ObserverDeadline }
#[cfg(test)]
impl SameImageQualificationDeadline {
    pub(crate) fn start() -> Self { Self { deadline: ObserverDeadline::start() } }
    pub(crate) fn check(&self) -> std::io::Result<()> {
        if self.deadline.elapsed_for(CLOSED_PRELAUNCH_TIMEOUT)?
            >= CLOSED_PRELAUNCH_TIMEOUT.saturating_sub(Duration::from_millis(250)) {
            return Err(custody_error());
        }
        Ok(())
    }
    pub(crate) fn poll_timeout(&self) -> std::io::Result<libc::c_int> {
        self.check()?;
        let remaining = CLOSED_PRELAUNCH_TIMEOUT.saturating_sub(Duration::from_millis(250))
            .saturating_sub(self.deadline.elapsed_for(CLOSED_PRELAUNCH_TIMEOUT)?);
        Ok(remaining.as_millis().min(100) as libc::c_int)
    }
}
#[cfg(test)]
pub(crate) fn execute_same_image_qualification(command: &mut Command,
    deadline: &SameImageQualificationDeadline,
    root_created: &mut Option<PathBuf>,
    callback: &mut dyn FnMut(u32) -> std::io::Result<()>,
) -> std::io::Result<std::process::Output> {
    execute_same_image_qualification_control(command, deadline, root_created,
        callback, SameImageQualificationInitControl::Ordinary)
}
#[cfg(test)]
#[derive(Clone, Copy)]
enum SameImageQualificationInitControl { Ordinary, OmitPublicTemporary }
#[cfg(test)]
fn execute_same_image_qualification_control(command: &mut Command,
    deadline: &SameImageQualificationDeadline,
    root_created: &mut Option<PathBuf>,
    callback: &mut dyn FnMut(u32) -> std::io::Result<()>,
    init_control: SameImageQualificationInitControl,
) -> std::io::Result<std::process::Output> {
    const CHILD_ID: &str = "local_rehearsal::same_image_peer_qualification_controls::actual_same_image_child_role";
    const QUALIFICATION_OUTPUT_CAP: usize = 4096;
    deadline.check()?;
    // Diagnostic output only: never adopt or delete a caller-supplied root.
    if root_created.is_some() { return Err(custody_error()); }
    // current_exe chooses the executable; only the kernel observer proves its image.
    let executable = std::env::current_exe()?;
    let exact: Vec<_> = ["--ignored", "--exact", CHILD_ID, "--nocapture", "--test-threads=1"]
        .into_iter().map(std::ffi::OsStr::new).collect();
    let arguments=command.get_args().collect::<Vec<_>>();
    let admitted=arguments==exact;
    // The same consuming test owner admits one additional fixed Linux leaf
    // solely to exercise imported-FD refusal. No caller-selected entry/argv.
    #[cfg(target_os="linux")]
    let admitted=admitted || arguments==["--ignored","--exact",
        "local_rehearsal::same_image_peer_qualification_controls::actual_same_image_rights_child_role",
        "--nocapture","--test-threads=1"].into_iter().map(std::ffi::OsStr::new).collect::<Vec<_>>();
    if command.get_program()!=executable.as_os_str() || !admitted {return Err(custody_error());}
    let mut owner = match ClosedCommandOwner::fresh_same_image_qualification(
        deadline, root_created, init_control) {
        Ok(owner) => owner,
        Err(error) => {
            if let Some(root) = root_created.as_ref() {
                let _ = writeln!(std::io::stderr(),
                    "FP005_SAME_IMAGE_PRECHILD_ROOT_STATE ROOT={} ROOT_ABSENT={} CHILD_CREATED=false",
                    root.display(), !root.exists());
            }
            return Err(error);
        }
    };
    let root = owner.root.clone();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
        owner.execute_until_shared(command, None, QUALIFICATION_OUTPUT_CAP,
            CLOSED_PRELAUNCH_TIMEOUT, &deadline.deadline, Some(callback))));
    if owner.poisoned {
        owner.retain_unknown();
        if let Err(payload) = outcome { std::panic::resume_unwind(payload); }
        return Err(custody_error());
    }
    // An empty retained list follows actual finish+wait+release. Setup errors
    // may have no Child at all and cannot emit a successful wait marker.
    let closed_pid = if owner.observer_probes.is_empty() {
        match owner.reaped_placeholder.as_mut() {
            Some(reaped) => reaped.try_wait().ok().flatten().map(|_| reaped.id()),
            None => None,
        }
    } else { None };
    if !owner.observer_probes.is_empty() { owner.retain_unknown(); }
    drop(owner); // consuming owner removes its closed output and public root
    if let Some(waited_pid) = closed_pid {
        let _ = writeln!(std::io::stderr(), "FP005_SAME_IMAGE_ACTUAL_WAIT_CLOSED PID={} ROOT_ABSENT={}",
            waited_pid, !root.exists());
    }
    match outcome {
        Ok(result) => result,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}
#[cfg(test)]
impl ClosedCommandOwner {
    // Private fresh-only construction extends the existing cleanup owner. No
    // supplied path, callback, Child, or executable can reach this constructor.
    fn fresh_same_image_qualification(deadline: &SameImageQualificationDeadline,
        root_created: &mut Option<PathBuf>, control: SameImageQualificationInitControl,
    ) -> std::io::Result<Self> {
        deadline.check()?;
        if root_created.is_some() { return Err(custody_error()); }
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)
            .map_err(|_| custody_error())?.as_nanos();
        let root = std::env::temp_dir().join(format!("fp005-peer-qualification-{}-{stamp}",
            std::process::id()));
        fs::create_dir(&root)?;
        *root_created = Some(root.clone());
        let _ = writeln!(std::io::stderr(), "FP005_SAME_IMAGE_PUBLIC_ROOT_CREATED ROOT={}", root.display());
        let identity = match DirectoryIdentity::capture(&root) {
            Ok(identity) => identity,
            Err(error) => {
                // No captured identity means no deletion authority. The public
                // address is retained for Root's independent refusal/cleanup.
                let _ = writeln!(std::io::stderr(),
                    "FP005_SAME_IMAGE_PRECHILD_ROOT_UNKNOWN ROOT={} CHILD_CREATED=false", root.display());
                return Err(error);
            }
        };
        // These provisional identities permit only this owner's verified Drop.
        // healthy() refuses until the real child directories are captured below.
        let mut owner = Self { root: root.clone(), root_identity: identity,
            environment: ClosedEnvironment { home: identity, temporary: identity },
            observer_probes: Vec::new(), poisoned: false, cleanup_root: true,
            reaped_placeholder: None, cleanup_deadline: None };
        fs::create_dir(root.join("public-home"))?;
        if !matches!(control, SameImageQualificationInitControl::OmitPublicTemporary) {
            fs::create_dir(root.join("public-tmp"))?;
        }
        owner.environment = ClosedEnvironment::capture(&root)?;
        deadline.check()?;
        owner.healthy()?;
        Ok(owner)
    }
}
#[cfg(test)]
mod same_image_prechild_controls {
    use super::*;
    #[test]
    fn same_image_prechild_refusals_do_not_create_or_spawn() {
        const CHILD_ID: &str = "local_rehearsal::same_image_peer_qualification_controls::actual_same_image_child_role";
        let executable = std::env::current_exe().expect("same immutable libtest selection before allocation");
        let make_command = || {
            let mut command = Command::new(&executable);
            command.args(["--ignored", "--exact", CHILD_ID, "--nocapture", "--test-threads=1"]);
            command
        };
        let callbacks = std::cell::Cell::new(0);
        let mut callback = |_| { callbacks.set(callbacks.get() + 1); Ok(()) };
        let stale = SameImageQualificationDeadline { deadline: ObserverDeadline {
            instant: Instant::now() - CLOSED_PRELAUNCH_TIMEOUT,
            utc: SystemTime::now() - CLOSED_PRELAUNCH_TIMEOUT } };
        for case in ["expired_deadline", "wrong_program", "wrong_argv"] {
            let fresh = SameImageQualificationDeadline::start();
            let deadline = if case == "expired_deadline" { &stale } else { &fresh };
            let mut command = if case == "wrong_program" { Command::new("/FP005_NEVER_EXECUTE") }
                else { make_command() };
            if case == "wrong_argv" { command.arg("FP005_UNTRUSTED_ARGV"); }
            let mut root_created = None;
            assert!(execute_same_image_qualification(&mut command, deadline,
                &mut root_created, &mut callback).is_err());
            assert!(root_created.is_none(), "preflight must create no public root");
            assert_eq!(callbacks.get(), 0);
            let _ = writeln!(std::io::stderr(),
                "FP005_SAME_IMAGE_PRECHILD_REFUSED CASE={case} ROOT_CREATED=false CHILD_CREATED=false");
        }
        let mut root_created = None;
        let error = execute_same_image_qualification_control(&mut make_command(),
            &SameImageQualificationDeadline::start(), &mut root_created, &mut callback,
            SameImageQualificationInitControl::OmitPublicTemporary).expect_err("actual missing temporary directory");
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        let root = root_created.expect("actual fresh root was addressable before init refusal");
        assert!(!root.exists(), "same owner Drop must remove its identity-bound prechild root");
        assert_eq!(callbacks.get(), 0);
        let _ = writeln!(std::io::stderr(),
            "FP005_SAME_IMAGE_PRECHILD_REFUSED CASE=environment_init ROOT={} ROOT_ABSENT=true CHILD_CREATED=false",
            root.display());
    }
}
// END FP005 SAME IMAGE QUALIFICATION OWNER SEAM.

// BEGIN FP005 ORIGINAL CUT NATIVE MATRIX.
#[cfg(test)]
mod original_cut_native_matrix_tests {
    // Public synthetic mechanism only. This is not SBF, a genuine Bank,
    // business Root, history admission, Goal proof or a publication receipt.
    use super::*;
    use crate::reconcile::{LocalRehearsalProfile, ReconcileRequest};
    use crate::rpc::{AccountSnapshot, NativeOriginalAccountExchange};
    use serde_json::{json, Value};
    use std::cell::RefCell;
    use std::os::unix::{fs::symlink, process::CommandExt};

    const CHILD_ROLE: &str = "local_run::original_cut_native_matrix_tests::fixed_rpc_child";
    #[derive(Clone, Copy, Debug)]
    enum ReadKind { Context, Snapshot, Preparation }
    #[derive(Clone, Copy, Debug)]
    enum FixedSchedule { Context, Snapshot, Attempt, Preparation, PreparationLowThenFresh, PreparationLowAgain, SignatureStatus, UserAccounts, UserPreparation, ForwardClock, RejectedClock, RejectedTrio, NativeError, UnionForwardClock, UnionSecondForward, UnionBackward, UnionRegressedUnix, UnionInvalidMarket, UnionStaleRecapture }
    #[derive(Clone, Copy)]
    enum FixedRpcMethod { Genesis, Accounts, Latest, Height, Statuses }
    #[derive(Clone, Copy, Debug)]
    enum PinChange { Bytes, Inode, Symlink, Mode, Alias, MutateRestore }
    #[derive(Clone, Copy, Debug)]
    enum FixedFault {
        None, Pin(usize, PinChange), DigestOnly, LogIdentity,
        ChildExit, ClosureUnknown, PidMismatch, ProbeUnknown,
        RootDrift, LedgerDrift, EnvironmentDrift, ArcDrift,
        Panic, PanicFailedPost,
        HashLedger, HashChild, HashEnvironment, HashLog,
    }
    struct Diagnostic {
        root: PathBuf, owner_pid: u32, request: u64, counts: [u64; 6],
        fault: FixedFault, after_read: bool, fired: bool, read_calls: u64, fire_on_read: u64,
        hash_fired: bool, post_structure_attempts: u64,
        refusals: Vec<String>,
    }
    thread_local! { static DIAGNOSTIC: RefCell<Option<Diagnostic>> = const { RefCell::new(None) }; }
    fn begin_diagnostic(run: &ClosedOwnedRun, fault: FixedFault) {
        DIAGNOSTIC.with(|slot| *slot.borrow_mut() = Some(Diagnostic {
            root: run.directory().to_path_buf(), owner_pid: run.child_pid(), request: 1,
            counts: [0; 6], fault, after_read: false, fired: false, read_calls: 0, fire_on_read: 1,
            hash_fired: false, post_structure_attempts: 0,
            refusals: Vec::new(),
        }));
    }
    pub(super) fn record_pin(kind: &str) {
        let index = match kind {
            "LaunchConfig" => 0, "LaunchElf" => 1, "LaunchAdapter" => 2,
            "LaunchExecutable" => 3, "RetainedPublicGenesis" => 4,
            "RetainedSourceGenesis" => 5, _ => panic!("closed pin diagnostic kind"),
        };
        DIAGNOSTIC.with(|slot| { if let Some(d) = slot.borrow_mut().as_mut() { d.counts[index] += 1; } });
    }
    pub(super) fn post_structure_attempt() {
        DIAGNOSTIC.with(|slot| { if let Some(d) = slot.borrow_mut().as_mut() {
            if d.after_read { d.post_structure_attempts += 1; }
        } });
    }
    fn diagnostic() -> ([u64; 6], u64, bool, u64) {
        DIAGNOSTIC.with(|slot| {
            let binding = slot.borrow(); let d = binding.as_ref().unwrap();
            assert!(d.owner_pid > 0); assert_eq!(d.request, 1);
            let _=writeln!(std::io::stderr().lock(),
                "FP005_ORIGINAL_MATRIX_PINS owner_pid={} request={} counts={:?}",d.owner_pid,d.request,d.counts);
            (d.counts, d.read_calls, d.hash_fired, d.post_structure_attempts)
        })
    }
    fn clear_diagnostic() { DIAGNOSTIC.with(|slot| *slot.borrow_mut() = None); }
    fn six_paths(run: &ClosedOwnedRun) -> [PathBuf; 6] {
        let launch = run.process.original_launch.as_ref().unwrap();
        let owned = run.process.owned_custody.as_ref().unwrap();
        [launch.config.path.clone(), launch.elf.path.clone(), launch.adapter.path.clone(),
            launch.executable.file.path.clone(), owned.public_genesis.path.clone(), owned.source_genesis.path.clone()]
    }
    fn replace_inode(path: &Path) {
        let bytes = fs::read(path).unwrap(); let mode = fs::metadata(path).unwrap().mode();
        let replacement = path.with_extension("matrix-replacement");
        fs::write(&replacement, bytes).unwrap();
        fs::set_permissions(&replacement, fs::Permissions::from_mode(mode)).unwrap();
        fs::rename(replacement, path).unwrap();
    }
    fn mutate_pin(run: &mut ClosedOwnedRun, index: usize, kind: PinChange) {
        let path = six_paths(run)[index].clone();
        match kind {
            PinChange::Bytes => {
                let mut bytes=fs::read(&path).unwrap(); bytes[0]^=1;
                fs::set_permissions(&path,fs::Permissions::from_mode(0o700)).unwrap();
                fs::write(&path,bytes).unwrap();
            },
            PinChange::Inode => replace_inode(&path),
            PinChange::Symlink => {
                let retained=path.with_extension("matrix-retained");
                fs::rename(&path,&retained).unwrap(); symlink(retained,&path).unwrap();
            },
            PinChange::Mode => {
                let mode=fs::metadata(&path).unwrap().mode();
                fs::set_permissions(&path,fs::Permissions::from_mode(mode^0o100)).unwrap();
            },
            PinChange::Alias => {
                assert_eq!(index,3);
                let launch=run.process.original_launch.as_ref().unwrap();
                let other=run.directory().join("matrix-other-executable");
                fs::write(&other,fs::read(&path).unwrap()).unwrap();
                fs::set_permissions(&other,fs::Permissions::from_mode(0o700)).unwrap();
                fs::remove_file(&launch.executable.alias).unwrap(); symlink(other,&launch.executable.alias).unwrap();
            },
            PinChange::MutateRestore => {
                let bytes=fs::read(&path).unwrap(); let mode=fs::metadata(&path).unwrap().mode();
                fs::set_permissions(&path,fs::Permissions::from_mode(0o700)).unwrap();
                let mut changed=bytes.clone();changed[0]^=1;fs::write(&path,changed).unwrap();
                fs::write(&path,bytes).unwrap();fs::set_permissions(&path,fs::Permissions::from_mode(mode)).unwrap();
            },
        }
    }
    fn rename_directory(root: &Path, name: &str) {
        let path=root.join(name);let retained=root.join(format!("matrix-retained-{name}"));
        fs::rename(&path,&retained).unwrap();symlink(retained,&path).unwrap();
    }
    pub(super) fn after_native_read(run: &mut ClosedOwnedRun) {
        let fault=DIAGNOSTIC.with(|slot| {
            let mut binding=slot.borrow_mut(); let Some(d)=binding.as_mut() else { return FixedFault::None; };
            assert_eq!(d.root,run.directory());assert_eq!(d.owner_pid,run.child_pid());
            d.after_read=true;d.read_calls+=1;
            if d.fired || d.read_calls<d.fire_on_read { FixedFault::None } else { d.fired=true;d.fault }
        });
        match fault {
            FixedFault::None | FixedFault::HashLedger | FixedFault::HashChild |
                FixedFault::HashEnvironment | FixedFault::HashLog => {},
            FixedFault::Pin(index,kind) => mutate_pin(run,index,kind),
            // Isolate SHA from inode/time/mode: no file mutation at all.
            FixedFault::DigestOnly => run.process.original_launch.as_mut().unwrap().config.digest[0]^=1,
            // Log timestamps may advance; its checker depends only on inode/mode.
            FixedFault::LogIdentity => replace_inode(&run.directory().join("node-process.log")),
            FixedFault::ChildExit => { run.process.child.kill().unwrap();run.process.child.wait().unwrap(); },
            FixedFault::ClosureUnknown => run.process.owned_custody.as_mut().unwrap().closure=OwnedClosure::Unknown,
            FixedFault::PidMismatch => run.process.owned_custody.as_mut().unwrap().expected_child_pid+=1,
            FixedFault::ProbeUnknown => {
                super::closed_probe_custody_tests::held_sleep_probe(run.process.closed_commands.as_mut().unwrap());
                run.process.closed_commands.as_mut().unwrap().poisoned=true;
            },
            FixedFault::RootDrift => run.process.owned_custody.as_mut().unwrap().root.ino^=1,
            FixedFault::LedgerDrift => rename_directory(run.directory(),"ledger"),
            FixedFault::EnvironmentDrift => rename_directory(run.directory(),"public-home"),
            FixedFault::ArcDrift => run.incarnation=std::sync::Arc::new(OwnedIncarnation),
            FixedFault::Panic => panic!("FP005_FIXED_ONE_SHOT_PANIC"),
            FixedFault::PanicFailedPost => {
                run.process.original_launch.as_mut().unwrap().config.digest[0]^=1;
                super::closed_probe_custody_tests::held_sleep_probe(run.process.closed_commands.as_mut().unwrap());
                panic!("FP005_FIXED_ONE_SHOT_PANIC_FAILED_POST");
            },
        }
    }
    pub(super) fn after_hash(path: &Path) {
        let action=DIAGNOSTIC.with(|slot| {
            let mut binding=slot.borrow_mut();let Some(d)=binding.as_mut() else { return None; };
            if !d.after_read || d.hash_fired || path!=d.root.join("ledger/genesis.bin") { return None; }
            if !matches!(d.fault,FixedFault::HashLedger|FixedFault::HashChild|FixedFault::HashEnvironment|FixedFault::HashLog) { return None; }
            d.hash_fired=true;Some((d.root.clone(),d.owner_pid,d.fault))
        });
        if let Some((root,pid,fault))=action {
            match fault {
                FixedFault::HashLedger => rename_directory(&root,"ledger"),
                // Hash seam has no Child accessor; kernel kill is not used.
                // A fixed DATA shutdown marker is consumed by the actual child.
                FixedFault::HashChild => {
                    fs::write(root.join("matrix-exit"),b"FIXED_EXIT\n").unwrap();
                    let started=Instant::now();
                    while root.join("matrix-child-live").exists() {
                        assert!(started.elapsed()<Duration::from_secs(2),"fixed child exit acknowledgement");
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    assert!(pid>0);
                },
                FixedFault::HashEnvironment => rename_directory(&root,"public-home"),
                FixedFault::HashLog => replace_inode(&root.join("node-process.log")),
                _=>unreachable!(),
            }
        }
    }
    #[test]
    #[ignore = "fixed child role; invoked only by the same libtest owner"]
    fn fixed_rpc_child() {
        let root=std::env::current_dir().unwrap();
        let data:Value=serde_json::from_slice(&fs::read(root.join("matrix-data.json")).unwrap()).unwrap();
        let count=data["exchanges"].as_array().unwrap().len();
        assert!(matches!(count,1|2|3|4|5|6)
            || count==10 && data["scenario"]=="pre-first-reserve", "closed fixed exchange count");
        let port=u16::try_from(data["port"].as_u64().unwrap()).unwrap();
        let listener=TcpListener::bind(("127.0.0.1", port)).unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.join("matrix-child-live"),b"FIXED_LIVE\n").unwrap();
        fs::write(root.join("matrix-ready"),b"FIXED_READY\n").unwrap();
        let mut requests:Vec<Vec<u8>>=Vec::new();
        let deadline=Instant::now();
        loop {
            if root.join("matrix-exit").exists() {
                drop(listener);
                fs::remove_file(root.join("matrix-child-live")).unwrap();return;
            }
            assert!(deadline.elapsed()<Duration::from_secs(60),"fixed child lifetime");
            match listener.accept() {
                Ok((mut stream,_)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                    stream.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
                    let mut header=Vec::new();
                    while !header.ends_with(b"\r\n\r\n") {
                        let mut byte=[0];stream.read_exact(&mut byte).unwrap();header.push(byte[0]);assert!(header.len()<8192);
                    }
                    let header=String::from_utf8(header).unwrap();
                    let length:usize=header.lines().find_map(|line|line.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();
                    assert!(length<16384);let mut request=vec![0;length];stream.read_exact(&mut request).unwrap();
                    let index=requests.len();let rows=data["exchanges"].as_array().unwrap();
                    let row=rows.get(index).expect("fixed schedule exhausted; no arbitrary method API");
                    let expected:Vec<u8>=serde_json::from_value(row["request"].clone()).unwrap();
                    assert_eq!(request,expected,"FIXED_EXACT_REQUEST");requests.push(request);
                    fs::write(root.join("matrix-requests.json"),serde_json::to_vec(&requests).unwrap()).unwrap();
                    let body:Vec<u8>=serde_json::from_value(row["response"].clone()).unwrap();
                    let header=format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len());
                    stream.write_all(header.as_bytes()).unwrap();stream.write_all(&body).unwrap();
                },
                Err(e) if e.kind()==std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(1)),
                Err(e)=>panic!("fixed public listener: {e}"),
            }
        }
    }
    struct Fixture {
        run: ClosedOwnedRun, profile: LocalRehearsalProfile, read: ReconcileRequest,
        rows: Vec<(Vec<u8>,Vec<u8>)>, root: PathBuf, pid: u32,
    }
    fn request_body(method: FixedRpcMethod, params: Value) -> Vec<u8> {
        let method=match method {FixedRpcMethod::Genesis=>"getGenesisHash",FixedRpcMethod::Accounts=>"getMultipleAccounts",FixedRpcMethod::Latest=>"getLatestBlockhash",FixedRpcMethod::Height=>"getBlockHeight",FixedRpcMethod::Statuses=>"getSignatureStatuses"};
        json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string().into_bytes()
    }
    fn fixture(schedule: FixedSchedule) -> Fixture {
        clear_diagnostic();
        // Reuse the existing actual public GenesisConfig/native ProgramData
        // decoder and LocalRehearsalProfile issuer, then pin those exact bytes.
        let port=reserve_port();let endpoint=format!("http://127.0.0.1:{port}/");
        let (profile,snapshot,genesis,elf)=super::owned_clock_recapture_tests::local_fixture_data(&endpoint);
        let mut read=ReconcileRequest { genesis:profile.bindings().genesis,source:7,fixture:1,
            original_terms:Vec::new(),persisted_floor:11,observed_floor:11,roles:crate::reconcile::demo_market_roles(&profile) };
        let union = matches!(schedule, FixedSchedule::UnionForwardClock | FixedSchedule::UnionSecondForward | FixedSchedule::UnionBackward | FixedSchedule::UnionRegressedUnix | FixedSchedule::UnionInvalidMarket | FixedSchedule::UnionStaleRecapture);
        if union {
            use market_client::templates::{FullTermsV1, QuestionSpecV1};
            read.original_terms.push(FullTermsV1::new(7,1,QuestionSpecV1::equalizer(2,1).unwrap(),1,1,1000,[1,0]).unwrap().canonical_bytes().unwrap().to_vec());
        }
        let mut run=super::retained_owned_run_tests::fake_owned_with_public_data(Some((&genesis,&elf,port)));
        let root=run.directory().to_path_buf();
        let keys=if matches!(schedule,FixedSchedule::Context|FixedSchedule::ForwardClock|FixedSchedule::RejectedClock|FixedSchedule::RejectedTrio|FixedSchedule::NativeError|FixedSchedule::UserPreparation) {
            let mut keys=profile.account_keys().to_vec();keys.push("SysvarC1ock11111111111111111111111111111111".parse::<Pubkey>().unwrap().to_bytes());keys
        } else { crate::reconcile::demo_snapshot_keys(&profile,&read).unwrap() };
        let mut rows=Vec::new();let captures=if matches!(schedule,FixedSchedule::ForwardClock|FixedSchedule::RejectedClock|FixedSchedule::UnionForwardClock|FixedSchedule::UnionSecondForward|FixedSchedule::UnionRegressedUnix|FixedSchedule::UnionStaleRecapture) {2}else{1};
        let mut source_keys=profile.account_keys().to_vec();source_keys.push("SysvarC1ock11111111111111111111111111111111".parse::<Pubkey>().unwrap().to_bytes());
        for capture in 0..captures {
            let floor=11;
            // A stale recapture repeats the first context with a Clock that matches it.
            let stale=capture==1 && matches!(schedule,FixedSchedule::UnionStaleRecapture);
            let mut account=AccountSnapshot {context_slot:if capture==0||stale {12}else{13},accounts:keys.iter().map(|key|source_keys.iter().position(|k|k==key).and_then(|i|snapshot.accounts[i].clone())).collect()};
            if matches!(schedule,FixedSchedule::ForwardClock|FixedSchedule::RejectedClock) || union {
                let clock=keys.iter().position(|key|*key==source_keys[5]).unwrap();
                let slot=if matches!(schedule,FixedSchedule::UnionBackward) {11} else if stale {12} else if capture==0||matches!(schedule,FixedSchedule::RejectedClock|FixedSchedule::UnionSecondForward) {13+capture as u64}else{13};
                account.accounts[clock]=Some(super::owned_clock_recapture_tests::clock_row(slot,if capture==1 && matches!(schedule,FixedSchedule::UnionRegressedUnix) {999}else{1000}));
                if matches!(schedule,FixedSchedule::UnionInvalidMarket) {
                    let market=keys.iter().position(|key|!source_keys.contains(key)).unwrap();
                    account.accounts[market]=snapshot.accounts[2].clone(); // Config bytes cannot decode as a Market.
                }
            }
            let encoded:Vec<String>=keys.iter().map(|key|bs58::encode(key).into_string()).collect();
            let g=serde_json::to_vec_pretty(&json!({"jsonrpc":"2.0","id":1,"result":bs58::encode(profile.bindings().genesis).into_string()})).unwrap();
            rows.push((request_body(FixedRpcMethod::Genesis,json!([])),g.clone()));
            let body=if matches!(schedule,FixedSchedule::NativeError) { b"{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32016,\"message\":\"PRIVATE_SYNTHETIC_SENTINEL_PATH_URL_ACCOUNT\"}}\n".to_vec() } else {super::owned_clock_recapture_tests::entity(&account)};
            rows.push((request_body(FixedRpcMethod::Accounts,json!([encoded,{"commitment":"finalized","minContextSlot":floor,"encoding":"base64"}])),body));
            if !matches!(schedule,FixedSchedule::NativeError) {
                let after=if matches!(schedule,FixedSchedule::RejectedTrio) {serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,"result":bs58::encode([8;32]).into_string()})).unwrap()}else{g};
                rows.push((request_body(FixedRpcMethod::Genesis,json!([])),after));
            }
        }
        if matches!(schedule,FixedSchedule::Preparation|FixedSchedule::PreparationLowThenFresh|FixedSchedule::PreparationLowAgain) {
            let low=!matches!(schedule,FixedSchedule::Preparation);
            rows.push((request_body(FixedRpcMethod::Latest,json!([{"commitment":"confirmed","minContextSlot":12}])),
                serde_json::to_vec_pretty(&json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":14},"value":{"blockhash":bs58::encode([21;32]).into_string(),"lastValidBlockHeight":if low {130}else{150}}}})).unwrap()));
            rows.push((request_body(FixedRpcMethod::Height,json!([{"commitment":"confirmed","minContextSlot":14}])),b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":20}  \n".to_vec()));
            if low {
                let first_trio=rows[..3].to_vec();rows.extend(first_trio);
                let fresh=matches!(schedule,FixedSchedule::PreparationLowThenFresh);
                rows.push((request_body(FixedRpcMethod::Latest,json!([{"commitment":"confirmed","minContextSlot":12}])),
                    serde_json::to_vec_pretty(&json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":14},"value":{"blockhash":bs58::encode(if fresh {[22;32]}else{[21;32]}).into_string(),"lastValidBlockHeight":if fresh {150}else{130}}}})).unwrap()));
                rows.push((request_body(FixedRpcMethod::Height,json!([{"commitment":"confirmed","minContextSlot":14}])),b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":20}  \n".to_vec()));
            }
            if !low {rows.push(rows.last().cloned().unwrap());} // One exact fresh HEIGHT for retained preparation.
        }
        if matches!(schedule,FixedSchedule::Attempt) {
            rows.push((request_body(FixedRpcMethod::Height,json!([{"commitment":"finalized","minContextSlot":12}])),
                b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":20}  \n".to_vec()));
        }
        if matches!(schedule,FixedSchedule::SignatureStatus) {
            rows=vec![(request_body(FixedRpcMethod::Statuses,json!([[bs58::encode([7u8;64]).into_string()],
                {"searchTransactionHistory":true}])),
                serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":14},"value":[null]}})).unwrap())];
        }
        if matches!(schedule,FixedSchedule::UserAccounts|FixedSchedule::UserPreparation) {
            let encoded:Vec<String>=keys.iter().map(|key|bs58::encode(key).into_string()).collect();
            rows=vec![(request_body(FixedRpcMethod::Accounts,json!([encoded,
                {"commitment":"confirmed","minContextSlot":11,"encoding":"base64"}])),rows[1].1.clone())];
        }
        if matches!(schedule,FixedSchedule::UserPreparation) {
            rows.push((request_body(FixedRpcMethod::Latest,json!([{"commitment":"confirmed","minContextSlot":11}])),
                serde_json::to_vec_pretty(&json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":14},"value":{"blockhash":bs58::encode([21;32]).into_string(),"lastValidBlockHeight":150}}})).unwrap()));
            rows.push((request_body(FixedRpcMethod::Height,json!([{"commitment":"confirmed","minContextSlot":11}])),
                b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":20}  \n".to_vec()));
        }
        let exchanges:Vec<Value>=rows.iter().map(|(request,response)|json!({"request":request,"response":response})).collect();
        let scenario=if matches!(schedule,FixedSchedule::PreparationLowThenFresh|FixedSchedule::PreparationLowAgain)
            {"pre-first-reserve"}else{"single"};
        fs::write(root.join("matrix-data.json"),serde_json::to_vec(&json!({"port":port,"scenario":scenario,"exchanges":exchanges})).unwrap()).unwrap();
        // The original sleep is proved terminal before actual Child handover.
        let sleep_pid=run.child_pid();
        run.process.close_registered_group(sleep_pid).expect("old placeholder registered group absent before handover");
        let mut command=Command::new(std::env::current_exe().unwrap());
        command.args(["--ignored", "--exact", CHILD_ROLE,"--nocapture","--test-threads=1"]).current_dir(&root);
        configure_closed_environment(&mut command,&root,None);command.process_group(0).stdin(Stdio::null());
        let launch=run.process.original_launch.as_ref().unwrap();
        command.stdout(Stdio::from(launch.log.open_append().unwrap())).stderr(Stdio::from(launch.log.open_append().unwrap()));
        let previous=std::mem::replace(&mut run.process.child,command.spawn().unwrap());drop(previous);
        let pid=run.child_pid();run.process.original_child_pid=pid;run.process.owned_custody.as_mut().unwrap().expected_child_pid=pid;
        run.process.validator_group=RegisteredValidatorGroup::Unregistered;
        run.process.register_held_validator_group().expect("matrix held Child group registration");
        let started=Instant::now();
        while !root.join("matrix-ready").exists() {
            assert!(run.process.child.try_wait().unwrap().is_none(),"actual child startup");
            assert!(started.elapsed()<Duration::from_secs(3),"fixed listener readiness");std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(fs::read(root.join("matrix-ready")).unwrap(),b"FIXED_READY\n");
        // Actual preflight MUST reach native profile/custody/listener success.
        // Per-request counters are reset only after this succeeds.
        assert!(run.observation_bindings(&profile).is_ok(),"ACTUAL_FACTORY_PREFLIGHT");
        begin_diagnostic(&run,FixedFault::None);
        Fixture {run,profile,read,rows,root,pid}
    }
    fn reserve_port() -> u16 { let listener=TcpListener::bind("127.0.0.1:0").unwrap();listener.local_addr().unwrap().port() }
    impl Fixture {
        fn arm(&self,fault:FixedFault) {begin_diagnostic(&self.run,fault);}
        fn arm_on_read(&self,fault:FixedFault,read:u64) {
            begin_diagnostic(&self.run,fault);
            DIAGNOSTIC.with(|slot|slot.borrow_mut().as_mut().unwrap().fire_on_read=read);
        }
        fn read(&mut self,kind:ReadKind)->std::io::Result<()> {
            match kind {
                ReadKind::Context=>self.run.observe_original_demo_context(&self.profile,0,11).map(|o| {
                    self.assert_exchange(o.original().exchange(),0);assert_eq!(o.original().context().context_slot(),12);
                }),
                ReadKind::Snapshot=>self.run.observe_original_demo_snapshot(&self.profile,0,11,&self.read).map(|o| {
                    self.assert_exchange(o.original().exchange(),0);assert!(o.original().snapshot().chain().facts.is_empty());
                }),
                ReadKind::Preparation=>self.run.observe_original_demo_preparation(&self.profile,0,&self.read).map(|o| {
                    self.assert_exchange(o.snapshot().original().exchange(),0);
                    assert_eq!(o.latest().request_body(),self.rows[3].0);assert_eq!(o.latest().response_body(),self.rows[3].1);
                    assert_eq!(o.height().request_body(),self.rows[4].0);assert_eq!(o.height().response_body(),self.rows[4].1);
                    assert_eq!(o.latest().min_context_slot(),12);assert_eq!(o.height().min_context_slot(),14);
                    assert_eq!(o.latest().latest().context_slot,14);assert_eq!(o.height().height(),20);
                    assert_eq!(o.latest().latest().last_valid_block_height,150);
                    assert_ne!(o.height().height(),o.latest().latest().context_slot);
                    let raw:Value=serde_json::from_slice(o.height().response_body()).unwrap();assert!(raw["result"].is_u64());assert!(raw.get("context").is_none());
                }),
            }
        }
        fn assert_exchange(&self,exchange:&NativeOriginalAccountExchange,offset:usize) {
            assert_eq!(exchange.request_body(),self.rows[offset+1].0);
            assert_eq!(exchange.response_body(),self.rows[offset+1].1);
            assert_eq!(exchange.transport(),crate::rpc::RpcTransport::Loopback);
            assert_eq!(exchange.min_context_slot(),11);
            let request:Value=serde_json::from_slice(&self.rows[offset+1].0).unwrap();
            let keys:Vec<[u8;32]>=request["params"][0].as_array().unwrap().iter().map(|key|key.as_str().unwrap().parse::<Pubkey>().unwrap().to_bytes()).collect();
            assert_eq!(exchange.account_keys(),keys);
        }
        fn requests(&self)->Vec<Vec<u8>> {
            match fs::read(self.root.join("matrix-requests.json")) {Ok(b)=>serde_json::from_slice(&b).unwrap(),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Vec::new(),Err(e)=>panic!("request witness {e}")}
        }
    }
    // Consuming cfg cleanup restores only the initially held public HOME inode.
    // Fault assertions have already run. No healthy production pin is refreshed.
    fn restore_fixture_public_home_after_assertions(run: &ClosedOwnedRun) -> std::io::Result<()> {
        let root = &run.process.dir;
        let commands = run.process.closed_commands.as_ref().ok_or_else(custody_error)?;
        let launch = run.process.original_launch.as_ref().ok_or_else(custody_error)?;
        commands.root_identity.verify(root)?;
        if launch.root != *root
            || launch.environment.home != commands.environment.home
            || launch.environment.temporary != commands.environment.temporary {
            return Err(custody_error());
        }
        commands.environment.temporary.verify(&root.join("public-tmp"))?;
        let home = root.join("public-home");
        let retained = root.join("matrix-retained-public-home");
        match fs::symlink_metadata(&retained) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return commands.environment.home.verify(&home);
            },
            Err(error) => return Err(error),
            Ok(_) => {},
        }
        commands.environment.home.verify(&retained)?;
        let metadata = fs::symlink_metadata(&home)?;
        if !metadata.file_type().is_symlink() || fs::read_link(&home)? != retained {
            return Err(custody_error());
        }
        // All path/identity refusals precede the two exact fixture mutations.
        fs::remove_file(&home)?;
        fs::rename(&retained, &home)?;
        commands.environment.home.verify(&home)?;
        commands.root_identity.verify(root)?;
        commands.environment.temporary.verify(&root.join("public-tmp"))
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            clear_diagnostic();
            restore_fixture_public_home_after_assertions(&self.run)
                .expect("same original public HOME restored after fault assertions");
            // Use the SAME commands owner to close its actual probes first.
            self.run.process.close_observer_probes().expect("same owner probe closure");
            bounded_owned_stop_wait(&mut self.run.process.child,self.pid,OWNED_STOP_LIMIT).expect("same actual Child terminal");
            let status=self.run.process.close_registered_group(self.pid).expect("same actual registered group absence");
            self.run.process.owned_custody.as_mut().unwrap().closure=OwnedClosure::Reaped(status);
            self.run.process.closed_commands.as_ref().unwrap().root_identity.verify(&self.root).expect("original fixture root identity");
            fs::remove_dir_all(&self.root).expect("exact public synthetic root cleanup");
        }
    }

    fn context_refusal_lines() -> Vec<String> {
        DIAGNOSTIC.with(|slot| slot.borrow().as_ref().unwrap().refusals.clone())
    }
    pub(super) fn record_context_refusal(line: &str) {
        DIAGNOSTIC.with(|slot| {
            if let Some(d) = slot.borrow_mut().as_mut() { d.refusals.push(line.to_owned()); }
        });
    }
    #[test]
    fn preparation_success_is_silent_and_preserves_native_sequence() {
        let mut f = fixture(FixedSchedule::Preparation);
        assert!(f.read(ReadKind::Preparation).is_ok(), "SAME_ORIGINAL_PREPARATION_FACTORY");
        assert!(context_refusal_lines().is_empty(), "SUCCESSFUL_PREPARATION_REFUSAL_SILENCE_REQUIRED");
        assert_eq!(diagnostic().0, [2; 6], "PREPARATION_SAME_FULL_PIN_PAIRS");
        assert_eq!(diagnostic().1, 3, "PREPARATION_SAME_NATIVE_READ_SEQUENCE");
        assert_eq!(f.requests().len(), 5, "PREPARATION_NO_EXTRA_RPC");
    }
    #[test]
    fn preparation_refusal_stages_preserve_exact_errors_without_private_payload() {
        #[derive(Debug)]
        struct PrivateSynthetic;
        impl std::fmt::Display for PrivateSynthetic {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("PRIVATE_SYNTHETIC_SENTINEL_PATH_URL_ACCOUNT")
            }
        }
        impl std::error::Error for PrivateSynthetic {}
        let f = fixture(FixedSchedule::Preparation);
        let mut expected = Vec::new();
        for (phase, label) in [
            (OriginalReadRefusal::DemoPreparationCapture, "demo-preparation-capture"),
            (OriginalReadRefusal::DemoPreparationIntoParts, "demo-preparation-into-parts"),
        ] {
            let error = std::io::Error::new(std::io::ErrorKind::InvalidData, PrivateSynthetic);
            let original = error.get_ref().unwrap() as *const dyn std::error::Error;
            let error = original_read_refusal::<()>(phase, Err(error)).unwrap_err();
            assert!(std::ptr::eq(original, error.get_ref().unwrap() as *const dyn std::error::Error),
                "PREPARATION_REFUSAL_EXACT_BOX_REQUIRED");
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
            assert!(error.get_ref().unwrap().downcast_ref::<PrivateSynthetic>().is_some());
            expected.push(format!("FP005_ORIGINAL_READ_REFUSAL phase={label} class=io-invalid-data"));
            let error = original_read_refusal::<()>(phase,
                Err(std::io::Error::from_raw_os_error(libc::EIO))).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(libc::EIO), "PREPARATION_REFUSAL_OS_CODE_REQUIRED");
            expected.push(format!("FP005_ORIGINAL_READ_REFUSAL phase={label} class=io-other"));
            let error = std::io::Error::new(std::io::ErrorKind::InvalidData,
                crate::reconcile::ReconcileError::Account);
            let original = error.get_ref().unwrap() as *const dyn std::error::Error;
            let error = original_read_refusal::<()>(phase, Err(error)).unwrap_err();
            assert!(std::ptr::eq(original, error.get_ref().unwrap() as *const dyn std::error::Error));
            assert_eq!(error.get_ref().unwrap().downcast_ref::<crate::reconcile::ReconcileError>(),
                Some(&crate::reconcile::ReconcileError::Account));
            expected.push(format!("FP005_ORIGINAL_READ_REFUSAL phase={label} class=reconciliation-account"));
        }
        assert_eq!(context_refusal_lines(), expected);
        assert!(!context_refusal_lines().join("\n").contains("PRIVATE_SYNTHETIC_SENTINEL"));
        assert!(f.requests().is_empty(), "PREPARATION_DIAGNOSTIC_HELPER_NO_RPC");
    }
    #[test]
    fn preparation_refusal_into_parts_classifies_existing_cut_error() {
        let mut f = fixture(FixedSchedule::Preparation);
        let cut = OriginalReadCustodyCut::new(&mut f.run, &f.profile);
        let error = original_read_refusal(OriginalReadRefusal::DemoPreparationIntoParts,
            cut.into_parts()).err().expect("UNESTABLISHED_BINDINGS_REFUSED");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(context_refusal_lines(), [
            "FP005_ORIGINAL_READ_REFUSAL phase=context-into-parts class=io-invalid-data".to_owned(),
            "FP005_ORIGINAL_READ_REFUSAL phase=demo-preparation-into-parts class=io-invalid-data".to_owned(),
        ]);
        assert!(f.requests().is_empty(), "PREPARATION_INTO_PARTS_NO_RPC");
    }
    #[test]
    fn preparation_refusal_reports_fixed_capture_class_and_preserves_native_error() {
        for (schedule, reason, class, requests) in [
            (FixedSchedule::NativeError, crate::reconcile::ReconcileError::ContextPending,
                "reconciliation-context-pending", 2),
            (FixedSchedule::RejectedTrio, crate::reconcile::ReconcileError::Chain,
                "reconciliation-chain", 3),
        ] {
            let mut f = fixture(schedule);
            let error = f.run.observe_original_demo_preparation(&f.profile, 0, &f.read)
                .err().expect("ACTUAL_PREPARATION_REFUSAL_REQUIRED");
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
            assert_eq!(error.get_ref().unwrap().downcast_ref::<crate::reconcile::ReconcileError>(),
                Some(&reason), "PREPARATION_ORIGINAL_TYPED_ERROR_REQUIRED");
            assert_eq!(f.requests().len(), requests, "PREPARATION_ONE_CAPTURE_UNCHANGED");
            assert_eq!(diagnostic().0, [2; 6], "PREPARATION_SAME_FULL_POST_PINS");
            assert!(diagnostic().3 > 0, "PREPARATION_SAME_POST_STRUCTURE");
            let lines = context_refusal_lines();
            assert_eq!(lines, [format!(
                "FP005_ORIGINAL_READ_REFUSAL phase=demo-preparation-capture class={class}")],
                "PUBLIC_PREPARATION_CLOSED_REFUSAL_REQUIRED");
            assert!(!lines.join("\n").contains("PRIVATE_SYNTHETIC_SENTINEL"));
            if matches!(schedule, FixedSchedule::NativeError) {
                assert!(String::from_utf8_lossy(&f.rows[1].1).contains("PRIVATE_SYNTHETIC_SENTINEL"),
                    "SYNTHETIC_PRIVATE_PAYLOAD_EXERCISED");
            }
        }
    }
    #[test]
    fn context_refusal_preserves_original_error_without_private_payload() {
        #[derive(Debug)]
        struct PrivateSynthetic;
        impl std::fmt::Display for PrivateSynthetic {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("PRIVATE_SYNTHETIC_SENTINEL_PATH_URL_ACCOUNT")
            }
        }
        impl std::error::Error for PrivateSynthetic {}
        let f = fixture(FixedSchedule::Context);
        let error = std::io::Error::new(std::io::ErrorKind::InvalidData, PrivateSynthetic);
        let original = error.get_ref().unwrap() as *const dyn std::error::Error;
        let error = original_read_refusal::<()>(OriginalReadRefusal::ContextCapture, Err(error)).unwrap_err();
        assert!(std::ptr::eq(original, error.get_ref().unwrap() as *const dyn std::error::Error),
            "CONTEXT_REFUSAL_EXACT_BOX_REQUIRED");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(error.get_ref().unwrap().downcast_ref::<PrivateSynthetic>().is_some());
        assert_eq!(context_refusal_lines(), [
            "FP005_ORIGINAL_READ_REFUSAL phase=context-capture class=io-invalid-data".to_owned()]);
        assert!(!context_refusal_lines().join("\n").contains("PRIVATE_SYNTHETIC_SENTINEL"));
        assert!(f.requests().is_empty(), "DIAGNOSTIC_HELPER_NO_RPC");
    }
    #[test]
    fn context_refusal_preserves_os_code_and_reconcile_downcast() {
        let f = fixture(FixedSchedule::Context);
        let error = original_read_refusal::<()>(OriginalReadRefusal::ContextCapture,
            Err(std::io::Error::from_raw_os_error(libc::EIO))).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::EIO), "CONTEXT_REFUSAL_OS_CODE_REQUIRED");
        let error = std::io::Error::new(std::io::ErrorKind::InvalidData,
            crate::reconcile::ReconcileError::Account);
        let original = error.get_ref().unwrap() as *const dyn std::error::Error;
        let error = original_read_refusal::<()>(OriginalReadRefusal::ContextRejected, Err(error)).unwrap_err();
        assert!(std::ptr::eq(original, error.get_ref().unwrap() as *const dyn std::error::Error));
        assert_eq!(error.get_ref().unwrap().downcast_ref::<crate::reconcile::ReconcileError>(),
            Some(&crate::reconcile::ReconcileError::Account));
        assert_eq!(context_refusal_lines().last().unwrap(),
            "FP005_ORIGINAL_READ_REFUSAL phase=context-rejected class=reconciliation-account");
        assert!(f.requests().is_empty());
    }
    #[test]
    fn context_success_is_silent_for_new_refusal_diagnostic() {
        let mut f = fixture(FixedSchedule::Context);
        let before = context_refusal_lines();
        assert_eq!(original_read_refusal(OriginalReadRefusal::ContextCapture, Ok(17)).unwrap(), 17);
        assert!(f.read(ReadKind::Context).is_ok(), "SAME_ORIGINAL_CONTEXT_FACTORY");
        assert_eq!(context_refusal_lines(), before, "SUCCESSFUL_POLL_REFUSAL_SILENCE_REQUIRED");
        assert_eq!(diagnostic().0, [2; 6]);
        assert_eq!(f.requests().len(), 3);
    }
    #[test]
    fn context_pre_and_post_pin_refusal_phases_are_distinct() {
        let mut f = fixture(FixedSchedule::Context);
        mutate_pin(&mut f.run, 0, PinChange::Bytes);
        assert!(f.read(ReadKind::Context).is_err());
        let lines = context_refusal_lines();
        assert!(lines.iter().any(|l| l.contains("phase=pin-launch-config ")));
        assert!(lines.iter().any(|l| l.contains("phase=context-pre-pins ")));
        assert!(f.requests().is_empty(), "PRE_PIN_REFUSAL_NO_NATIVE_READ");
        drop(f);
        let mut f = fixture(FixedSchedule::Context);
        f.arm(FixedFault::DigestOnly);
        assert!(f.read(ReadKind::Context).is_err());
        let lines = context_refusal_lines();
        assert!(lines.iter().any(|l| l.contains("phase=pin-launch-config ")));
        assert!(lines.iter().any(|l| l.contains("phase=context-post-pins ")));
        assert!(!lines.iter().any(|l| l.contains("phase=context-pre-pins ")));
        assert_eq!(f.requests().len(), 3, "POST_PIN_REFUSAL_AFTER_NATIVE_TRIO");
        assert!(diagnostic().3 > 0, "SAME_FINAL_STRUCTURE_ATTEMPT_REQUIRED");
    }
    #[test]
    fn context_pre_and_post_binding_refusal_phases_are_distinct() {
        let mut f = fixture(FixedSchedule::Context);
        f.run.incarnation = std::sync::Arc::new(OwnedIncarnation);
        // The cut retains the current Arc; mutate an actual immutable binding instead.
        f.run.process.original_launch.as_mut().unwrap().url.push_str("/fixed-binding-drift");
        assert!(f.read(ReadKind::Context).is_err());
        assert!(context_refusal_lines().iter().any(|l| l.contains("phase=context-pre-bindings ")));
        assert!(f.requests().is_empty());
        drop(f);
        let mut f = fixture(FixedSchedule::Context);
        f.arm(FixedFault::ArcDrift);
        assert!(f.read(ReadKind::Context).is_err());
        assert!(context_refusal_lines().iter().any(|l| l.contains("phase=context-post-bindings ")));
        assert_eq!(f.requests().len(), 3);
    }
    #[test]
    fn context_budget_refusal_distinguishes_total_capture_reserve_and_clock() {
        let f = fixture(FixedSchedule::Context);
        let total_limit = Duration::from_secs(18);
        let capture_limit = Duration::from_secs(9);
        let exchange_limit = Duration::from_secs(3);
        let aged = |age: Duration| ObserverDeadline {
            instant: Instant::now() - age, utc: SystemTime::now() - age };
        let cases = [
            (Duration::from_secs(19), Duration::ZERO, false, "context-total-budget"),
            (Duration::ZERO, Duration::from_secs(10), false, "context-capture-budget"),
            (Duration::from_secs(16), Duration::ZERO, true, "context-total-reserve"),
            (Duration::ZERO, Duration::from_secs(7), true, "context-capture-reserve"),
        ];
        for (total, capture, reserve, phase) in cases {
            let before = context_refusal_lines().len();
            let error = check_original_context_budget(&aged(total), &aged(capture),
                total_limit, capture_limit, exchange_limit, reserve).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
            let lines = context_refusal_lines();
            assert_eq!(lines.len(), before + 1);
            assert!(lines.last().unwrap().contains(&format!("phase={phase} ")));
        }
        let backwards = ObserverDeadline { instant: Instant::now(), utc: SystemTime::now() + Duration::from_secs(1) };
        assert!(check_original_context_budget(&backwards, &aged(Duration::ZERO),
            total_limit, capture_limit, exchange_limit, false).is_err());
        assert!(context_refusal_lines().iter().any(|l| l.contains("phase=clock-backwards ")));
        let skewed = ObserverDeadline { instant: Instant::now() - Duration::from_millis(1500), utc: SystemTime::now() };
        assert!(check_original_context_budget(&aged(Duration::ZERO), &skewed,
            total_limit, capture_limit, exchange_limit, false).is_err());
        assert!(context_refusal_lines().iter().any(|l| l.contains("phase=clock-skew ")));
        assert!(check_original_context_budget(&aged(Duration::ZERO), &aged(Duration::ZERO),
            total_limit, capture_limit, exchange_limit, true).is_ok());
        assert!(f.requests().is_empty());
    }
    #[test]
    fn context_into_parts_and_rejected_factory_keep_closed_phase_and_error() {
        let mut f = fixture(FixedSchedule::Context);
        let cut = OriginalReadCustodyCut::new(&mut f.run, &f.profile);
        assert!(cut.into_parts().is_err(), "UNESTABLISHED_ORIGINAL_BINDINGS_REFUSED");
        assert!(context_refusal_lines().iter().any(|l| l.contains("phase=context-into-parts ")));
        assert!(f.requests().is_empty());
        drop(f);
        let mut f = fixture(FixedSchedule::RejectedTrio);
        let error = f.run.observe_original_demo_context(&f.profile, 0, 11).err().unwrap();
        assert!(error.get_ref().unwrap().downcast_ref::<crate::reconcile::ReconcileError>().is_some(),
            "ACTUAL_REJECTED_CONTEXT_TYPED_ERROR_REQUIRED");
        assert!(context_refusal_lines().iter().any(|l| l.contains("phase=context-rejected ")));
        assert_eq!(f.requests().len(), 3);
        assert_eq!(diagnostic().0, [2; 6]);
    }

    // Binding-only windows reuse the original full-pin pair, with no RPC.
    #[test]
    fn binding_window_two_full_pin_passes_for_all_six_originals() {
        let mut f = fixture(FixedSchedule::Context);
        f.run.with_current_custody_cut(&f.profile, |_| Ok(())).expect("BINDING_WINDOW_FACTORY_REQUIRED");
        assert_eq!(diagnostic().0, [2; 6], "BINDING_WINDOW_TWO_FULL_PIN_PASSES_REQUIRED");
        assert!(f.requests().is_empty(), "BINDING_WINDOW_NO_RPC");
    }
    #[test]
    fn binding_window_pre_and_post_original_file_changes_refuse() {
        for index in 0..6 {
            let mut f = fixture(FixedSchedule::Context);
            mutate_pin(&mut f.run, index, PinChange::Bytes);
            let mut called = false;
            let result = f.run.with_current_custody_cut(&f.profile, |_| { called = true; Ok(()) });
            assert!(result.is_err(), "BINDING_WINDOW_PRE_PIN_REQUIRED");
            assert!(!called, "BINDING_WINDOW_PRE_CALLBACK_REFUSED");
            assert!(f.requests().is_empty());
        }
        for index in 0..6 { for kind in [PinChange::Bytes, PinChange::Inode, PinChange::Symlink, PinChange::Mode, PinChange::MutateRestore] {
            let mut f = fixture(FixedSchedule::Context);
            let result = f.run.with_current_custody_cut(&f.profile, |cut| { mutate_pin(cut.owner, index, kind); Ok(()) });
            assert!(result.is_err(), "BINDING_WINDOW_POST_PIN_REQUIRED");
            assert!(f.requests().is_empty());
        }}
    }
    #[test]
    fn binding_window_held_child_identity_code_and_poison_refuse() {
        for fault in [FixedFault::ChildExit, FixedFault::ClosureUnknown, FixedFault::PidMismatch,
            FixedFault::ProbeUnknown, FixedFault::LogIdentity, FixedFault::EnvironmentDrift, FixedFault::ArcDrift] {
            let mut f = fixture(FixedSchedule::Context);
            f.arm(fault);
            let result = f.run.with_current_custody_cut(&f.profile, |cut| {
                after_native_read(cut.owner); Ok(())
            });
            assert!(result.is_err(), "BINDING_WINDOW_POST_LIVE_CUSTODY_REQUIRED");
            assert_eq!(diagnostic().0, [2; 6], "BINDING_WINDOW_POST_FULL_BYTES_REQUIRED");
            assert!(f.requests().is_empty());
        }
        for fault in [FixedFault::PidMismatch, FixedFault::ProbeUnknown] {
            let mut f = fixture(FixedSchedule::Context);
            f.arm(fault); after_native_read(&mut f.run);
            let mut called = false;
            assert!(f.run.with_current_custody_cut(&f.profile, |_| { called = true; Ok(()) }).is_err());
            assert!(!called, "BINDING_WINDOW_PRE_LIVE_CUSTODY_REQUIRED");
        }
    }
    #[test]
    fn binding_window_callback_error_and_panic_keep_post_checks() {
        let mut f = fixture(FixedSchedule::Context);
        assert!(f.run.with_current_custody_cut(&f.profile, |_| Err(custody_error())).is_err());
        assert_eq!(diagnostic().0, [2; 6], "BINDING_WINDOW_ERROR_POST_REQUIRED");
        assert!(f.requests().is_empty());
        for failed_post in [false, true] {
            let mut f = fixture(FixedSchedule::Context);
            let commands = f.run.process.closed_commands.as_ref().unwrap() as *const ClosedCommandOwner;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
                f.run.with_current_custody_cut(&f.profile, |cut| {
                    if failed_post { cut.owner.process.original_launch.as_mut().unwrap().config.digest[0] ^= 1; }
                    panic!("BINDING_WINDOW_FIXED_CALLBACK_PANIC");
                })));
            assert!(result.is_err(), "BINDING_WINDOW_ORIGINAL_PANIC_REQUIRED");
            assert_eq!(commands, f.run.process.closed_commands.as_ref().unwrap() as *const ClosedCommandOwner);
            assert_eq!(f.run.child_pid(), f.pid);
            assert_eq!(f.run.process.closed_commands.as_ref().unwrap().poisoned, failed_post);
            assert!(f.requests().is_empty());
            if !failed_post { assert_eq!(diagnostic().0, [2; 6]); }
        }
    }
    #[test]
    fn binding_window_post_pin_failure_still_attempts_live_structure() {
        let mut f = fixture(FixedSchedule::Context);
        f.arm(FixedFault::DigestOnly);
        assert!(f.run.with_current_custody_cut(&f.profile, |cut| {
            after_native_read(cut.owner); Ok(())
        }).is_err());
        assert_eq!(diagnostic().0, [2, 1, 1, 1, 1, 1]);
        assert!(diagnostic().3 > 0, "BINDING_WINDOW_FAILED_PIN_FINAL_STRUCTURE_REQUIRED");
        assert!(f.requests().is_empty());
    }
    #[test]
    fn binding_window_existing_listener_checker_refuses_wrong_identity_and_port() {
        let bytes = b"p65799\0\nf3\0tIPv4\0PTCP\0n127.0.0.1:52589\0TST=LISTEN\0TQR=0\0TQS=0\0\n";
        assert!(exact_owned_rpc_listener(bytes, 65799, 52589).is_ok());
        assert!(exact_owned_rpc_listener(bytes, 65798, 52589).is_err());
        assert!(exact_owned_rpc_listener(bytes, 65799, 52590).is_err());
    }
    fn assert_stopped_original_restart_prerequisites(
        f: &mut Fixture,
        receipt: (u32, std::process::ExitStatus, bool),
        commands: *const ClosedCommandOwner,
        group_queries: usize,
        requests: &[Vec<u8>],
        incarnation: &std::sync::Arc<OwnedIncarnation>,
    ) {
        let owner = f.run.process.closed_commands.as_ref().unwrap();
        assert!(!owner.poisoned, "STOPPED_ORIGINAL_REFUSAL_MUST_NOT_POISON_RESTART");
        assert_eq!(f.run.child_pid(), receipt.0, "SAME_STOPPED_ACTUAL_CHILD_REQUIRED");
        assert_eq!(f.run.closed_group_receipt_for_test(), Some(receipt),
            "SAME_CACHED_STOPPED_GROUP_RECEIPT_REQUIRED");
        assert_eq!(f.run.process.group_queries, group_queries,
            "STOPPED_ORIGINAL_REFUSAL_NO_RETIRED_GROUP_QUERY");
        assert_eq!(owner as *const ClosedCommandOwner, commands,
            "SAME_STOPPED_COMMAND_OWNER_REQUIRED");
        assert!(owner.observer_probes.is_empty(), "STOPPED_ORIGINAL_REFUSAL_NO_NEW_PROBES");
        owner.healthy().expect("same stopped command owner remains healthy");
        assert!(std::sync::Arc::ptr_eq(&f.run.incarnation, incarnation),
            "STOPPED_ORIGINAL_REFUSAL_NO_NEW_INCARNATION");
        assert_eq!(f.requests().as_slice(), requests, "STOPPED_ORIGINAL_REFUSAL_NO_NEW_RPC");
        assert_eq!(f.run.process.child.try_wait().unwrap(), Some(receipt.1));
        assert_eq!(f.run.process.child.wait().unwrap(), receipt.1);
        assert!(matches!(f.run.process.owned_custody.as_ref().unwrap().closure,
            OwnedClosure::Reaped(status) if status == receipt.1));
        // These are the existing same-Child restart preconditions, not a
        // Running capability, a successor or a replacement cached receipt.
        f.run.process.verify_retained_custody().expect("same retained restart preconditions");
        assert!(f.run.retained_native_stopped().unwrap());
        assert_eq!(f.run.process.group_queries, group_queries);
    }
    fn stopped_original_refusal_case(
        mut f: Fixture,
        stale: impl FnOnce(&mut ClosedOwnedRun, &LocalRehearsalProfile) -> std::io::Result<()>,
    ) {
        f.run.stop_retained().expect("same actual synthetic child stopped");
        let receipt = f.run.closed_group_receipt_for_test().unwrap();
        assert!(receipt.2, "actual stopped group and probes closed before assertions");
        let commands = f.run.process.closed_commands.as_ref().unwrap() as *const ClosedCommandOwner;
        let group_queries = f.run.process.group_queries;
        let requests = f.requests();
        let incarnation = f.run.incarnation.clone();
        assert!(stale(&mut f.run, &f.profile).is_err(), "STOPPED_STALE_ORIGINAL_REFUSED");
        assert_stopped_original_restart_prerequisites(&mut f, receipt, commands,
            group_queries, &requests, &incarnation);
        for kind in [ReadKind::Context, ReadKind::Snapshot, ReadKind::Preparation] {
            assert!(f.read(kind).is_err(), "STOPPED_NEW_ORIGINAL_CAPABILITY_REFUSED");
            assert_stopped_original_restart_prerequisites(&mut f, receipt, commands,
                group_queries, &requests, &incarnation);
        }
        let mut called = false;
        assert!(f.run.with_current_custody_cut(&f.profile, |_| {
            called = true; Ok(())
        }).is_err(), "STOPPED_BINDING_WINDOW_REFUSED");
        assert!(!called, "STOPPED_BINDING_CALLBACK_NEVER_ENTERED");
        assert_stopped_original_restart_prerequisites(&mut f, receipt, commands,
            group_queries, &requests, &incarnation);
    }
    #[test]
    fn stopped_retained_context_refusals_preserve_same_restart_prerequisites() {
        let mut f = fixture(FixedSchedule::Context);
        let context = f.run.observe_original_demo_context(&f.profile, 0, 11)
            .expect("actual original context issued while same child is Running");
        stopped_original_refusal_case(f, |run, profile|
            run.validate_original_demo_context(profile, &context));
    }
    #[test]
    fn stopped_retained_snapshot_refusals_preserve_same_restart_prerequisites() {
        let mut f = fixture(FixedSchedule::Snapshot);
        let snapshot = f.run.observe_original_demo_snapshot(&f.profile, 0, 11, &f.read)
            .expect("actual original snapshot issued while same child is Running");
        stopped_original_refusal_case(f, |run, profile|
            run.validate_original_demo_snapshot(profile, &snapshot));
    }

    #[test]
    fn positive_context_two_six_kind_proofs() {
        let mut f=fixture(FixedSchedule::Context);assert!(f.read(ReadKind::Context).is_ok(),"MATRIX_CONTEXT_FACTORY");
        assert_eq!(diagnostic().0,[2;6],"MATRIX_CONTEXT_PIN_COUNT");assert_eq!(f.requests().len(),3);
    }
    #[test]
    fn positive_snapshot_two_six_kind_proofs() {
        let mut f=fixture(FixedSchedule::Snapshot);assert!(f.read(ReadKind::Snapshot).is_ok(),"MATRIX_SNAPSHOT_FACTORY");
        assert_eq!(diagnostic().0,[2;6],"MATRIX_SNAPSHOT_PIN_COUNT");assert_eq!(f.requests().len(),3);
    }
    #[test]
    fn positive_preparation_two_six_kind_proofs_and_scalar_height() {
        let mut f=fixture(FixedSchedule::Preparation);assert!(f.read(ReadKind::Preparation).is_ok(),"MATRIX_PREPARATION_FACTORY");
        assert_eq!(diagnostic().0,[2;6],"MATRIX_PREPARATION_PIN_COUNT");assert_eq!(f.requests().len(),5);
    }
    #[test]
    fn actual_forward_clock_four_proofs_retains_raw_rejected_trio() {
        let mut f=fixture(FixedSchedule::ForwardClock);
        let result=f.run.observe_original_demo_context(&f.profile,0,11);assert!(result.is_ok(),"MATRIX_RECAPTURE_FACTORY");
        let o=result.unwrap();assert_eq!(o.original().context().context_slot(),13);f.assert_exchange(o.original().exchange(),3);
        assert_eq!(diagnostic().0,[4;6],"MATRIX_RECAPTURE_PIN_COUNT");assert_eq!(f.requests().len(),6);
        assert_eq!(f.run.rejected_demo_context_capture_count(),1);
        let first=f.run.context_rejections.first_rejected.as_ref().unwrap();f.assert_exchange(first,0);
    }
    #[test]
    fn actual_second_rejected_clock_retains_both_raw_witnesses() {
        let mut f=fixture(FixedSchedule::RejectedClock);assert!(f.run.observe_original_demo_context(&f.profile,0,11).is_err());
        assert_eq!(diagnostic().0,[4;6]);assert_eq!(f.requests().len(),6);assert_eq!(f.run.rejected_demo_context_capture_count(),2);
        f.assert_exchange(f.run.context_rejections.first_rejected.as_ref().unwrap(),0);
        f.assert_exchange(f.run.context_rejections.failed_recapture.as_ref().unwrap(),3);
    }
    #[test]
    fn union_clock_forward_recaptures_complete_union_with_four_pin_passes() {
        let mut f=fixture(FixedSchedule::UnionForwardClock);
        let original=f.run.observe_original_demo_snapshot(&f.profile,0,11,&f.read).expect("union forward recapture");
        assert_eq!(original.original().snapshot().context().context_slot(),13);
        assert_eq!(original.original().snapshot().chain().facts.len(),1);
        f.assert_exchange(original.original().exchange(),3);
        assert_eq!(diagnostic().0,[4;6]);assert_eq!(f.requests().len(),6);
        assert_eq!(f.run.rejected_demo_context_capture_count(),1);
        f.assert_exchange(f.run.context_rejections.first_rejected.as_ref().unwrap(),0);
        assert_eq!(original.original().exchange().account_keys().len(),8);
    }
    #[test]
    fn union_clock_second_forward_and_regressed_unix_refuse_bounded() {
        for schedule in [FixedSchedule::UnionSecondForward,FixedSchedule::UnionRegressedUnix] {
            let mut f=fixture(schedule);
            assert!(f.run.observe_original_demo_snapshot(&f.profile,0,11,&f.read).is_err());
            assert_eq!(f.requests().len(),6);assert_eq!(diagnostic().0,[4;6]);
            assert_eq!(f.run.rejected_demo_context_capture_count(),2);
            f.assert_exchange(f.run.context_rejections.first_rejected.as_ref().unwrap(),0);
            f.assert_exchange(f.run.context_rejections.failed_recapture.as_ref().unwrap(),3);
        }
    }
    #[test]
    fn union_clock_recapture_below_the_forward_clock_refuses() {
        // Same request floor on both captures; only the context check can refuse.
        let mut f=fixture(FixedSchedule::UnionStaleRecapture);
        assert!(f.run.observe_original_demo_snapshot(&f.profile,0,11,&f.read).is_err());
        assert_eq!(f.requests().len(),6);assert_eq!(diagnostic().0,[4;6]);
        assert_eq!(f.run.rejected_demo_context_capture_count(),2);
        f.assert_exchange(f.run.context_rejections.first_rejected.as_ref().unwrap(),0);
        f.assert_exchange(f.run.context_rejections.failed_recapture.as_ref().unwrap(),3);
    }
    #[test]
    fn union_clock_backward_invalid_market_and_custody_do_not_recapture() {
        for schedule in [FixedSchedule::UnionBackward,FixedSchedule::UnionInvalidMarket,FixedSchedule::UnionForwardClock] {
            let mut f=fixture(schedule);
            if matches!(schedule,FixedSchedule::UnionForwardClock) { f.arm(FixedFault::Pin(0,PinChange::Bytes)); }
            assert!(f.run.observe_original_demo_snapshot(&f.profile,0,11,&f.read).is_err());
            assert_eq!(f.requests().len(),3);
            assert_eq!(diagnostic().0,if matches!(schedule,FixedSchedule::UnionForwardClock) {[2,1,1,1,1,1]}else{[2;6]});
        }
    }
    #[test]
    fn union_clock_public_strict_snapshot_remains_refusal() {
        let f=fixture(FixedSchedule::UnionForwardClock);
        let limits=f.run.owned_observation_rpc_limits_structure().unwrap();
        let rpc=crate::rpc::LoopbackRpc::new(&f.run.process.url,limits).unwrap();
        assert!(crate::reconcile::read_original_demo_snapshot(&rpc,&f.profile,0,11,&f.read).is_err());
        assert_eq!(f.requests().len(),3);
    }
    #[test]
    fn six_prechanged_pins_refuse_before_rpc_and_owned() {
        for kind in [ReadKind::Context,ReadKind::Snapshot,ReadKind::Preparation] {for index in 0..6 {
            let mut f=fixture(match kind {ReadKind::Context=>FixedSchedule::Context,ReadKind::Snapshot=>FixedSchedule::Snapshot,ReadKind::Preparation=>FixedSchedule::Preparation});
            mutate_pin(&mut f.run,index,PinChange::Bytes);assert!(f.read(kind).is_err(),"MATRIX_PRE_PIN_ZERO_OWNED");assert!(f.requests().is_empty(),"MATRIX_PRE_PIN_ZERO_RPC");
        }}
    }
    #[test]
    fn every_postresponse_pin_change_refuses_actual_factory() {
        for read in [ReadKind::Context,ReadKind::Snapshot,ReadKind::Preparation] {
            for index in 0..6 {for kind in [PinChange::Bytes,PinChange::Inode,PinChange::Symlink,PinChange::Mode,PinChange::MutateRestore] {
                let mut f=fixture(match read {ReadKind::Context=>FixedSchedule::Context,ReadKind::Snapshot=>FixedSchedule::Snapshot,ReadKind::Preparation=>FixedSchedule::Preparation});f.arm(FixedFault::Pin(index,kind));
                assert!(f.read(read).is_err(),"MATRIX_POST_PIN_ZERO_OWNED");assert!(f.requests().len()>=3);assert!(diagnostic().1>=1);
            }}
            let mut f=fixture(match read {ReadKind::Context=>FixedSchedule::Context,ReadKind::Snapshot=>FixedSchedule::Snapshot,ReadKind::Preparation=>FixedSchedule::Preparation});
            f.arm(FixedFault::Pin(3,PinChange::Alias));assert!(f.read(read).is_err(),"MATRIX_POST_ALIAS_ZERO_OWNED");
        }
    }
    #[test]
    fn actual_post_structure_and_arc_drifts_refuse() {
        for read in [ReadKind::Context,ReadKind::Snapshot,ReadKind::Preparation] {
            for fault in [FixedFault::ChildExit,FixedFault::ClosureUnknown,FixedFault::PidMismatch,FixedFault::ProbeUnknown,
                FixedFault::RootDrift,FixedFault::LedgerDrift,FixedFault::EnvironmentDrift,FixedFault::LogIdentity,FixedFault::ArcDrift] {
                let mut f=fixture(match read {ReadKind::Context=>FixedSchedule::Context,ReadKind::Snapshot=>FixedSchedule::Snapshot,ReadKind::Preparation=>FixedSchedule::Preparation});
                f.arm(fault);assert!(f.read(read).is_err(),"MATRIX_STRUCTURE_ZERO_OWNED");assert_eq!(f.requests().len(),3);
                assert_eq!(diagnostic().0,[2;6],"MATRIX_STRUCTURE_ERROR_FULL_POST_PINS");
            }
        }
    }
    #[test]
    fn actual_native_error_and_rejected_trio_still_postcheck() {
        for read in [ReadKind::Context,ReadKind::Snapshot,ReadKind::Preparation] {
            for schedule in [FixedSchedule::NativeError,FixedSchedule::RejectedTrio] {
                let mut f=fixture(schedule);assert!(f.read(read).is_err());
                assert_eq!(diagnostic().0,[2;6],"MATRIX_ERROR_FULL_POST_PINS");assert!(diagnostic().3>0,"MATRIX_ERROR_STRUCTURE_POST");
                assert_eq!(f.requests().len(),if matches!(schedule,FixedSchedule::NativeError) {2}else{3});
            }
        }
    }
    #[test]
    fn actual_one_shot_unwind_postchecks_and_failed_post_retains_same_owner() {
        for read in [ReadKind::Context,ReadKind::Snapshot,ReadKind::Preparation] {for fault in [FixedFault::Panic,FixedFault::PanicFailedPost] {
            let mut f=fixture(match read {ReadKind::Context=>FixedSchedule::Context,ReadKind::Snapshot=>FixedSchedule::Snapshot,ReadKind::Preparation=>FixedSchedule::Preparation});f.arm(fault);
            let owner=f.run.process.closed_commands.as_ref().unwrap() as *const ClosedCommandOwner;
            let panic=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||f.read(read)));
            assert!(panic.is_err(),"MATRIX_FIXED_UNWIND");assert_eq!(f.requests().len(),3);
            assert_eq!(owner,f.run.process.closed_commands.as_ref().unwrap() as *const ClosedCommandOwner);
            assert_eq!(f.run.child_pid(),f.pid);assert!(f.run.process.child.try_wait().unwrap().is_none());assert!(f.root.join("node-process.log").exists());
            assert_eq!(f.run.process.closed_commands.as_ref().unwrap().poisoned,matches!(fault,FixedFault::PanicFailedPost));
            if matches!(fault,FixedFault::PanicFailedPost) {
                let commands=f.run.process.closed_commands.as_mut().unwrap();assert_eq!(commands.observer_probes.len(),1);
                let probe=&mut commands.observer_probes[0];assert!(probe.child.try_wait().unwrap().is_none());assert!(probe.output.path.exists());
            }
            assert!(diagnostic().3>0,"MATRIX_UNWIND_STRUCTURE_POST");
            if matches!(fault,FixedFault::Panic) {assert_eq!(diagnostic().0,[2;6]);}
        }}
    }
    #[test]
    fn actual_post_pin_error_attempts_final_structure() {
        for read in [ReadKind::Context,ReadKind::Snapshot,ReadKind::Preparation] {
            let mut f=fixture(match read {ReadKind::Context=>FixedSchedule::Context,ReadKind::Snapshot=>FixedSchedule::Snapshot,ReadKind::Preparation=>FixedSchedule::Preparation});
            f.arm(FixedFault::DigestOnly);assert!(f.read(read).is_err());assert!(f.requests().len()>=3);
            assert_eq!(diagnostic().0,[2,1,1,1,1,1],"MATRIX_REAL_PIN_ERR_ATTEMPT");
            assert!(diagnostic().3>0,"MATRIX_PIN_ERR_FINAL_STRUCTURE_ATTEMPT");
        }
    }
    #[test]
    fn causal_post_hash_ledger_same_inode_factory_refuses() {
        let mut f=fixture(FixedSchedule::Snapshot);f.arm(FixedFault::HashLedger);
        let before=fs::metadata(f.root.join("ledger/genesis.bin")).unwrap();let outcome=f.read(ReadKind::Snapshot);
        let after=fs::metadata(f.root.join("ledger/genesis.bin")).unwrap();
        assert_eq!((before.dev(),before.ino()),(after.dev(),after.ino()));assert!(diagnostic().2,"ACTUAL_LAST_POST_HASH_REACHED");
        assert_eq!(f.requests().len(),3);assert!(outcome.is_err(),"MATRIX_POST_HASH_LEDGER_STRUCTURE_REQUIRED");
    }
    #[test]
    fn actual_child_environment_log_drift_in_post_hash_refuses() {
        for fault in [FixedFault::HashChild,FixedFault::HashEnvironment,FixedFault::HashLog] {
            let mut f=fixture(FixedSchedule::Snapshot);f.arm(fault);let outcome=f.read(ReadKind::Snapshot);
            assert!(diagnostic().2,"ACTUAL_LAST_POST_HASH_REACHED");assert!(outcome.is_err(),"MATRIX_POST_HASH_STRUCTURE_REQUIRED");
        }
    }
    #[test]
    fn causal_sha_only_postresponse_digest_refuses() {
        let mut f=fixture(FixedSchedule::Context);f.arm(FixedFault::DigestOnly);
        assert!(f.read(ReadKind::Context).is_err(),"MATRIX_SHA_ONLY_REQUIRED");assert_eq!(f.requests().len(),3);
    }
    // FP-058 step 4: one request read pair (two full windows) around many
    // inner windows; every pin/live/binding change inside it is refused.
    #[test]
    fn read_pair_inner_windows_reuse_one_full_pair() {
        let mut f=fixture(FixedSchedule::Context);
        let inner=f.run.with_owned_read_pair(&f.profile,|run| {
            for _ in 0..5 { run.with_current_custody_cut(&f.profile,|_| Ok(()))?; }
            run.observation_bindings(&f.profile).map(|_| ())
        }).expect("READ_PAIR_FACTORY_REQUIRED");
        assert!(inner.is_ok(),"READ_PAIR_INNER_WINDOWS_ADMITTED");
        assert_eq!(diagnostic().0,[4;6],"READ_PAIR_TWO_FULL_WINDOWS_ONLY");
        assert!(f.run.held_read_pair.is_none(),"READ_PAIR_CLEARED");
        for _ in 0..5 { f.run.with_current_custody_cut(&f.profile,|_| Ok(())).unwrap(); }
        assert_eq!(diagnostic().0,[14;6],"OUTSIDE_PAIR_EVERY_WINDOW_FULL");
        assert!(f.requests().is_empty(),"READ_PAIR_NO_RPC");
    }
    #[test]
    fn read_pair_original_preparation_uses_only_its_outer_full_windows() {
        let mut f=fixture(FixedSchedule::Preparation);
        let original=f.run.with_owned_read_pair(&f.profile,|run|
            run.observe_original_demo_preparation(&f.profile,0,&f.read))
            .expect("READ_PAIR_ORIGINAL_POST_REQUIRED")
            .expect("READ_PAIR_ORIGINAL_PREPARATION_REQUIRED");
        assert_eq!(original.latest().latest().context_slot,14);
        assert_eq!(original.height().height(),20);
        let requests=f.requests();
        assert_eq!(serde_json::from_slice::<Value>(&requests[1]).unwrap()["params"][1]["commitment"],"finalized");
        assert_eq!(serde_json::from_slice::<Value>(&requests[3]).unwrap()["params"][0]["commitment"],"confirmed");
        assert_eq!(serde_json::from_slice::<Value>(&requests[4]).unwrap()["params"][0]["commitment"],"confirmed");
        assert_eq!(f.requests().len(),5,"READ_PAIR_ALL_NATIVE_READS");
        assert_eq!(diagnostic().0,[4;6],"READ_PAIR_ORIGINAL_TWO_FULL_WINDOWS_ONLY");
        assert!(f.run.held_read_pair.is_none());
    }
    #[test]
    fn pre_first_reserve_reobserves_only_low_confirmed_lifetime_before_any_first() {
        let mut ready=fixture(FixedSchedule::Preparation);
        let original=ready.run.with_owned_read_pair(&ready.profile,|run|
            run.observe_original_demo_pre_first(&ready.profile,0,&ready.read)).unwrap().unwrap();
        assert_eq!(original.latest().latest().last_valid_block_height,150);
        assert_eq!(ready.requests().len(),5,"SUFFICIENT_RESERVE_NO_EXTRA_ORIGINAL");
        let mut renewed=fixture(FixedSchedule::PreparationLowThenFresh);
        let original=renewed.run.with_owned_read_pair(&renewed.profile,|run|
            run.observe_original_demo_pre_first(&renewed.profile,0,&renewed.read)).unwrap().unwrap();
        assert_eq!(original.latest().latest().blockhash,[22;32]);
        assert_eq!(original.latest().latest().last_valid_block_height,150);
        assert_eq!(original.height().height(),20);
        let requests=renewed.requests();assert_eq!(requests.len(),10,"LOW_RESERVE_RECAPTURES_WHOLE_ORIGINAL");
        for index in [3,4,8,9] {
            let request:Value=serde_json::from_slice(&requests[index]).unwrap();
            assert_eq!(request["params"][0]["commitment"],"confirmed");
        }
        assert!(renewed.run.held_read_pair.is_none());
    }
    #[test]
    fn pre_first_reserve_refuses_when_second_real_original_is_still_low() {
        let mut f=fixture(FixedSchedule::PreparationLowAgain);
        let result=f.run.with_owned_read_pair(&f.profile,|run|
            run.observe_original_demo_pre_first(&f.profile,0,&f.read));
        assert!(result.is_ok(),"FULL_PRE_AND_POST_CUSTODY_PAIR_REACHED");
        assert!(result.unwrap().is_err(),"LOW_RESERVE_MUST_REFUSE_BEFORE_FIRST");
        assert_eq!(f.requests().len(),10,"TWO_BOUND_ORIGINALS_ONLY");
        assert!(f.run.held_read_pair.is_none(),"REFUSED_PAIR_CLEARED");
    }
    #[test]
    fn retained_preparation_refresh_uses_one_full_pair_and_one_fresh_height() {
        let mut f=fixture(FixedSchedule::Preparation);
        let original=f.run.observe_original_demo_preparation(&f.profile,0,&f.read).unwrap();
        f.arm(FixedFault::None);
        let profile=&f.profile;
        let height=f.run.refresh_original_demo_preparation_height_with_custody(profile,&original,|owner|
            owner.with_current_custody_cut(profile,|cut|cut.validate_original_demo_snapshot(original.snapshot()))).unwrap();
        assert_eq!(height.height(),20);
        assert_eq!(diagnostic().0,[4;6],"ONE_PREPARATION_REFRESH_PAIR_FULL_PINS");
        assert_eq!(f.requests().len(),6,"ONE_FRESH_HEIGHT_NO_EXTRA_RPC");
        assert!(f.run.held_read_pair.is_none());
    }
    #[test]
    fn retained_preparation_refresh_refuses_post_height_pin_drift() {
        let mut f=fixture(FixedSchedule::Preparation);
        let original=f.run.observe_original_demo_preparation(&f.profile,0,&f.read).unwrap();
        f.arm(FixedFault::Pin(0,PinChange::Bytes));
        let profile=&f.profile;
        let result=f.run.refresh_original_demo_preparation_height_with_custody(profile,&original,|owner|
            owner.with_current_custody_cut(profile,|cut|cut.validate_original_demo_snapshot(original.snapshot())));
        assert!(result.is_err(),"POST_HEIGHT_PIN_DRIFT_MUST_REFUSE");
        assert_eq!(f.requests().len(),6,"FRESH_HEIGHT_ACTUALLY_CAPTURED");
        assert!(f.run.held_read_pair.is_none(),"REFUSED_PAIR_CLEARED");
    }
    #[test]
    fn retained_attempt_snapshot_height_uses_one_pair_and_exact_height() {
        let mut f=fixture(FixedSchedule::Attempt);f.arm(FixedFault::None);
        let (snapshot,height)=f.run.observe_original_demo_attempt_snapshot_and_height(&f.profile,0,11,&f.read).unwrap();
        assert_eq!(snapshot.original().snapshot().context().context_slot(),12);
        assert_eq!(height.min_context_slot(),12);assert_eq!(height.height(),20);
        assert_eq!(diagnostic().0,[4;6],"ATTEMPT_TWO_OUTER_FULL_WINDOWS");
        assert_eq!(f.requests().len(),4,"SNAPSHOT_THEN_EXACT_FRESH_HEIGHT");
        assert!(f.run.held_read_pair.is_none());
    }
    #[test]
    fn retained_attempt_snapshot_height_refuses_drift_after_height() {
        for fault in [FixedFault::Pin(0,PinChange::Bytes),FixedFault::ChildExit,FixedFault::ArcDrift] {
            let mut f=fixture(FixedSchedule::Attempt);f.arm_on_read(fault,2);
            let result=f.run.observe_original_demo_attempt_snapshot_and_height(&f.profile,0,11,&f.read);
            assert!(result.is_err(),"POST_HEIGHT_DRIFT_REFUSED {fault:?}");
            assert_eq!(diagnostic().1,2,"FAULT_INJECTED_AFTER_HEIGHT");
            assert_eq!(f.requests().len(),4,"EXACT_HEIGHT_WAS_READ");
            assert!(f.run.held_read_pair.is_none(),"PAIR_CLEARED_AFTER_REFUSAL");
        }
    }
    #[test]
    fn status_diagnostic_has_full_post_cut_and_refuses_pin_drift() {
        for fault in [FixedFault::None,FixedFault::Pin(0,PinChange::Bytes)] {
            let mut f=fixture(FixedSchedule::SignatureStatus);f.arm(fault);
            let result=f.run.observe_index_signature_status_diagnostic(&f.profile,&[7u8;64]);
            if matches!(fault,FixedFault::None) {
                let snapshot=result.expect("CUSTODY_BOUND_STATUS_DIAGNOSTIC");
                assert_eq!(snapshot.context_slot,14);
                assert_eq!(snapshot.statuses,[None]);
            } else {
                assert!(result.is_err(),"STATUS_POST_RPC_PIN_DRIFT_REFUSED");
            }
            assert_eq!(f.requests().len(),1,"SINGLE_BOUNDED_STATUS_RPC");
        }
    }
    fn fault_after_successful_preparation(run:&mut ClosedOwnedRun,fault:FixedFault) {
        match fault {
            FixedFault::Pin(index,kind)=>mutate_pin(run,index,kind),
            FixedFault::ChildExit=>{run.process.child.kill().unwrap();run.process.child.wait().unwrap();},
            FixedFault::ArcDrift=>run.incarnation=std::sync::Arc::new(OwnedIncarnation),
            _=>panic!("closed post-preparation fault kind"),
        }
    }
    struct BuyBridgeAuth {
        directory: PathBuf,
        store: crate::store::Store,
        policy: crate::auth::ServerAuthPolicy,
        grant: crate::auth::SessionGrant,
    }
    impl BuyBridgeAuth {
        fn new(profile:&LocalRehearsalProfile)->Self {
            use solana_keypair::Keypair;
            use solana_signer::Signer;
            static NEXT:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);
            let directory=std::env::temp_dir().join(format!("fp058-buy-bridge-{}-{}",
                std::process::id(),NEXT.fetch_add(1,std::sync::atomic::Ordering::Relaxed)));
            fs::create_dir(&directory).unwrap();
            let database=directory.join("keeper.sqlite");
            let mut store=crate::store::Store::open(&database).unwrap();
            store.bind_chain(profile.bindings().genesis,market_client::ID.to_bytes()).unwrap();
            let policy=crate::auth::ServerAuthPolicy::from_store("http://127.0.0.1:4173",&store).unwrap();
            let wallet=Keypair::new();let now=1_000;
            let challenge=store.auth_challenge(&policy,wallet.pubkey(),now).unwrap();
            let signature:[u8;64]=wallet.sign_message(challenge.as_bytes()).as_ref().try_into().unwrap();
            let challenge_id=challenge.message().lines().find_map(|line|line.strip_prefix("Nonce: ")).unwrap();
            let proof=crate::auth::VerifyProof {challenge_id,account:wallet.pubkey(),
                signed_message:challenge.as_bytes(),signature:&signature,signature_type:"ed25519"};
            let grant=store.auth_verify(&policy,&proof,now).unwrap();
            Self {directory,store,policy,grant}
        }
    }
    impl Drop for BuyBridgeAuth {
        fn drop(&mut self){let _=fs::remove_dir_all(&self.directory);}
    }
    fn staged_buy_bridge(f:&mut Fixture)->(crate::api::LocalApi,crate::api::StagedPublicUserPreparation) {
        use crate::api::{LocalApi,ProjectionCache};
        let api=LocalApi::bind("127.0.0.1:0",ProjectionCache::empty_for_test()).unwrap();
        let draft=crate::api::public_user_preparation_controls::draft();
        api.stage_public_user_preparation_with_read(&draft,&mut f.run,&f.profile,|_|Ok([9;32]))
            .expect("BRIDGE_HELD_STAGE");
        let held=api.held_public_user_preparation().expect("BRIDGE_HELD_READ");
        begin_diagnostic(&f.run,FixedFault::None);
        (api,held)
    }
    fn staged_claim_bridge(f:&mut Fixture)->(crate::api::LocalApi,crate::api::StagedPublicUserPreparation) {
        use crate::api::{LocalApi,ProjectionCache};
        let api=LocalApi::bind("127.0.0.1:0",ProjectionCache::empty_for_test()).unwrap();
        let mut draft=crate::api::public_user_preparation_controls::draft();
        draft.kind="claim".into();draft.gross_micro=None;draft.outcome=None;draft.tolerance_bps=None;
        api.stage_public_user_preparation_with_read(&draft,&mut f.run,&f.profile,|_|Ok([9;32]))
            .expect("CLAIM_BRIDGE_HELD_STAGE");
        let held=api.held_public_user_preparation().expect("CLAIM_BRIDGE_HELD_READ");
        begin_diagnostic(&f.run,FixedFault::None);
        (api,held)
    }
    #[test]
    fn buy_quote_bridge_releases_one_bounded_body_after_real_native_read_and_post() {
        let mut f=fixture(FixedSchedule::Preparation);
        let (api,held)=staged_buy_bridge(&mut f);
        let mut auth=BuyBridgeAuth::new(&f.profile);
        let profile=&f.profile;let request=&f.read;
        let (body,current)=api.admit_buy_quote_with_read(&mut auth.store,&mut f.run,profile,
            &auth.policy,auth.grant.principal(),&held,Instant::now(),|_|Ok(1_000),|_,run| {
                let original=run.observe_original_demo_preparation(profile,0,request).map_err(|_|503u16)?;
                assert_eq!(original.height().height(),20,"BRIDGE_FIVE_REAL_RPC");
                Ok((b"{}".to_vec(),Some(b"{}".to_vec()),14))
            }).expect("BRIDGE_HEALTHY_POST_REVALIDATION_AND_BODY");
        assert_eq!(current,14);
        let value:serde_json::Value=serde_json::from_slice(&body).unwrap();
        assert_eq!(value["schema_version"],1);
        assert_eq!(value["run"],serde_json::json!({}));
        assert_eq!(value["source"],serde_json::json!({}));
        assert_eq!(f.requests().len(),5,"BRIDGE_REAL_LOOPBACK_READ");
        assert!(api.held_public_user_preparation().is_ok(),"BRIDGE_HELD_UNCHANGED_ON_SUCCESS");
        assert!(f.run.held_read_pair.is_none(),"BRIDGE_PAIR_RELEASED");
    }
    #[test]
    fn buy_quote_bridge_post_native_drift_discards_body_and_held() {
        for fault in [FixedFault::Pin(0,PinChange::Bytes),FixedFault::ChildExit,FixedFault::ArcDrift] {
            let mut f=fixture(FixedSchedule::Preparation);
            let (api,held)=staged_buy_bridge(&mut f);
            let mut auth=BuyBridgeAuth::new(&f.profile);
            let profile=&f.profile;let request=&f.read;
            let result=api.admit_buy_quote_with_read(&mut auth.store,&mut f.run,profile,
                &auth.policy,auth.grant.principal(),&held,Instant::now(),|_|Ok(1_000),|_,run| {
                    let original=run.observe_original_demo_preparation(profile,0,request).map_err(|_|503u16)?;
                    assert_eq!(original.height().height(),20,"BRIDGE_FIVE_REAL_RPC");
                    fault_after_successful_preparation(run,fault);
                    Ok((b"{}".to_vec(),Some(b"{}".to_vec()),14))
                });
            assert_eq!(result.as_ref().err().copied(),Some(503),"BRIDGE_POST_REFUSAL {fault:?}");
            assert_eq!(f.requests().len(),5,"BRIDGE_REAL_LOOPBACK_READ {fault:?}");
            assert_eq!(api.held_public_user_preparation().err(),Some(503),"BRIDGE_HELD_CLEARED");
            assert!(f.run.held_read_pair.is_none(),"BRIDGE_PAIR_RELEASED");
        }
    }
    #[test]
    fn buy_quote_bridge_rechecks_revocation_expiry_deadline_and_body_bounds() {
        for case in ["revoked","expired","deadline","bad-run","run-bound","source-bound"] {
            let mut f=fixture(FixedSchedule::Preparation);
            let (api,held)=staged_buy_bridge(&mut f);
            let mut auth=BuyBridgeAuth::new(&f.profile);
            let profile=&f.profile;let request=&f.read;
            let start=if case=="deadline" {Instant::now()-Duration::from_secs(61)}else{Instant::now()};
            let now=if case=="expired" {auth.grant.principal().expires_at()+1}else{1_000};
            let result=api.admit_buy_quote_with_read(&mut auth.store,&mut f.run,profile,
                &auth.policy,auth.grant.principal(),&held,start,|store| {
                    if case=="revoked" {
                        // The permanent one-writer lock excludes a second Store.
                        // Mutate the real session after pair post, before its
                        // production revalidation, through the same owner.
                        store.logout_wallet(&auth.policy,auth.grant.token(),1_000).unwrap();
                    }
                    Ok(now)
                },|_,run| {
                    run.observe_original_demo_preparation(profile,0,request).map_err(|_|503u16)?;
                    let run_body=if case=="bad-run" {b"not-json".to_vec()}
                        else if case=="run-bound" {vec![b' ';1_048_577]}else{b"{}".to_vec()};
                    let source_body=if case=="source-bound" {vec![b' ';65_537]}else{b"{}".to_vec()};
                    Ok((run_body,Some(source_body),14))
                });
            assert_eq!(result.err(),Some(if case=="revoked"||case=="expired" {401}else{503}),
                "BRIDGE_POST_ADMISSION_REFUSAL {case}");
            assert_eq!(f.requests().len(),5,"BRIDGE_POST_ADMISSION_RPC {case}");
            assert_eq!(api.held_public_user_preparation().err(),Some(503),"BRIDGE_NO_HELD_AFTER_{case}");
            assert!(f.run.held_read_pair.is_none(),"BRIDGE_NO_PAIR_AFTER_{case}");
        }
    }
    #[test]
    fn claim_quote_bridge_releases_only_run_and_preparation_after_real_pair() {
        let mut f=fixture(FixedSchedule::Preparation);
        let (api,held)=staged_claim_bridge(&mut f);
        let mut auth=BuyBridgeAuth::new(&f.profile);
        let profile=&f.profile;let request=&f.read;
        let (body,current)=api.admit_buy_quote_with_read(&mut auth.store,&mut f.run,profile,
            &auth.policy,auth.grant.principal(),&held,Instant::now(),|_|Ok(1_000),|_,run| {
                let original=run.observe_original_demo_preparation(profile,0,request).map_err(|_|503u16)?;
                assert_eq!(original.height().height(),20,"CLAIM_BRIDGE_FIVE_REAL_RPC");
                Ok((b"{}".to_vec(),None,14))
            }).expect("CLAIM_BRIDGE_FULL_POST_AND_BODY");
        assert_eq!(current,14);
        let value:serde_json::Value=serde_json::from_slice(&body).unwrap();
        assert_eq!(value["schema_version"],1);
        assert_eq!(value["run"],serde_json::json!({}));
        assert_eq!(value["preparation"]["kind"],"claim");
        assert!(value.get("source").is_none(),"CLAIM_BUNDLE_NO_SOURCE_SIBLING");
        assert_eq!(f.requests().len(),5,"CLAIM_BRIDGE_REAL_LOOPBACK_READ");
        assert!(api.held_public_user_preparation().is_ok());
        assert!(f.run.held_read_pair.is_none());
    }
    #[test]
    fn claim_quote_bridge_refuses_post_custody_session_deadline_and_source_shape() {
        for case in ["post-pin","post-exit","revoked","expired","deadline","bad-run","run-bound","unexpected-source"] {
            let mut f=fixture(FixedSchedule::Preparation);
            let (api,held)=staged_claim_bridge(&mut f);
            let mut auth=BuyBridgeAuth::new(&f.profile);
            let profile=&f.profile;let request=&f.read;
            let start=if case=="deadline" {Instant::now()-Duration::from_secs(61)}else{Instant::now()};
            let now=if case=="expired" {auth.grant.principal().expires_at()+1}else{1_000};
            let result=api.admit_buy_quote_with_read(&mut auth.store,&mut f.run,profile,
                &auth.policy,auth.grant.principal(),&held,start,|store| {
                    if case=="revoked" {store.logout_wallet(&auth.policy,auth.grant.token(),1_000).unwrap();}
                    Ok(now)
                },|_,run| {
                    run.observe_original_demo_preparation(profile,0,request).map_err(|_|503u16)?;
                    if case=="post-pin" {fault_after_successful_preparation(run,FixedFault::Pin(0,PinChange::Bytes));}
                    if case=="post-exit" {fault_after_successful_preparation(run,FixedFault::ChildExit);}
                    let run_body=if case=="bad-run" {b"not-json".to_vec()}
                        else if case=="run-bound" {vec![b' ';1_048_577]}else{b"{}".to_vec()};
                    let source=if case=="unexpected-source" {Some(b"{}".to_vec())}else{None};
                    Ok((run_body,source,14))
                });
            assert_eq!(result.err(),Some(if case=="revoked"||case=="expired" {401}else{503}),
                "CLAIM_BRIDGE_NO_BYTES_{case}");
            assert_eq!(f.requests().len(),5,"CLAIM_BRIDGE_POST_ADMISSION_RPC_{case}");
            assert_eq!(api.held_public_user_preparation().err(),Some(503),"CLAIM_BRIDGE_HELD_CLEARED_{case}");
            assert!(f.run.held_read_pair.is_none());
        }
    }
    #[test]
    fn stage_bridge_post_native_fault_clears_held_before_get_gate() {
        use crate::api::{LocalApi,ProjectionCache};
        let draft=crate::api::public_user_preparation_controls::draft();
        for fault in [FixedFault::Pin(0,PinChange::Bytes),FixedFault::ChildExit,FixedFault::ArcDrift] {
            let mut f=fixture(FixedSchedule::Preparation);
            let api=LocalApi::bind("127.0.0.1:0",ProjectionCache::empty_for_test()).unwrap();
            api.stage_public_user_preparation_with_read(&draft,&mut f.run,&f.profile,|_|Ok([9;32]))
                .expect("TEST_PRIOR_HELD_REQUIRED");
            assert!(api.held_public_user_preparation().is_ok());
            begin_diagnostic(&f.run,FixedFault::None);
            let profile=&f.profile;let request=&f.read;
            let result=api.stage_public_user_preparation_with_read(&draft,&mut f.run,profile,|run| {
                let original=run.observe_original_demo_preparation(profile,0,request).map_err(|_|503u16)?;
                assert_eq!(original.height().height(),20,"ACTUAL_FIVE_RPC_PREPARATION");
                fault_after_successful_preparation(run,fault);
                Ok([9;32])
            });
            assert_eq!(f.requests().len(),5,"STAGE_BRIDGE_ACTUAL_LOOPBACK_READ");
            assert_eq!(result,Err(503),"STAGE_BRIDGE_POST_REFUSAL {fault:?}");
            assert_eq!(api.held_public_user_preparation().err(),Some(503),
                "STAGE_BRIDGE_SAME_GET_HELD_GATE_EMPTY");
            assert!(f.run.held_read_pair.is_none());
        }
    }
    #[test]
    fn source_bridge_post_native_fault_discards_bytes() {
        use crate::api::LocalApi;
        for fault in [FixedFault::Pin(0,PinChange::Bytes),FixedFault::ChildExit,FixedFault::ArcDrift] {
            let mut f=fixture(FixedSchedule::Preparation);
            let profile=&f.profile;let request=&f.read;
            let result=LocalApi::confirmed_source_with_read_pair(&mut f.run,profile,Instant::now(),true,|run| {
                let original=run.observe_original_demo_preparation(profile,0,request).map_err(|_|503u16)?;
                assert_eq!(original.height().height(),20,"ACTUAL_FIVE_RPC_PREPARATION");
                fault_after_successful_preparation(run,fault);
                Ok(b"closed synthetic source bytes".to_vec())
            });
            assert_eq!(f.requests().len(),5,"SOURCE_BRIDGE_ACTUAL_LOOPBACK_READ");
            assert_eq!(result,Err(503),"SOURCE_BRIDGE_NO_BYTES_AFTER_POST {fault:?}");
            assert!(f.run.held_read_pair.is_none());
        }
    }
    #[test]
    fn source_bridge_deadline_rechecked_after_successful_pair() {
        use crate::api::LocalApi;
        let mut f=fixture(FixedSchedule::Preparation);
        let profile=&f.profile;let request=&f.read;
        let start=Instant::now()-Duration::from_secs(61);
        let result=LocalApi::confirmed_source_with_read_pair(&mut f.run,profile,start,true,|run| {
            run.observe_original_demo_preparation(profile,0,request).map_err(|_|503u16)?;
            Ok(b"closed synthetic source bytes".to_vec())
        });
        assert_eq!(f.requests().len(),5,"SOURCE_DEADLINE_AFTER_ACTUAL_READ");
        assert_eq!(diagnostic().0,[4;6],"SOURCE_DEADLINE_AFTER_FULL_PAIR");
        assert_eq!(result,Err(503),"SOURCE_DEADLINE_NEVER_RELEASES_BYTES");
    }
    #[test]
    fn user_preparation_scoped_pair_refuses_post_before_result_consumption() {
        for fault in [FixedFault::Pin(0,PinChange::Bytes),FixedFault::ArcDrift] {
            let mut f=fixture(FixedSchedule::Preparation);
            let profile=&f.profile;let request=&f.read;
            let result=f.run.with_original_user_preparation_read_pair(profile,|read| {
                let original=read.owner.observe_original_demo_preparation(profile,0,request)
                    .expect("ACTUAL_FIVE_RPC_READ");
                assert_eq!(original.height().height(),20);
                fault_after_successful_preparation(read.owner,fault);
                7u8
            });
            let mut consumed=0;
            assert!(result.map(|_|consumed+=1).is_err(),"SCOPED_USER_PAIR_POST_REQUIRED {fault:?}");
            assert_eq!(consumed,0,"SCOPED_USER_PAIR_NO_POST_REFUSED_RESULT");
            assert_eq!(f.requests().len(),5,"SCOPED_USER_PAIR_ACTUAL_RPC");
            assert!(f.run.held_read_pair.is_none(),"SCOPED_USER_PAIR_CLEARED");
        }
    }
    #[test]
    fn user_preparation_scoped_pair_pre_refusal_and_nesting_skip_read() {
        let mut f=fixture(FixedSchedule::Context);
        mutate_pin(&mut f.run,0,PinChange::Bytes);
        let mut called=false;
        assert!(f.run.with_original_user_preparation_read_pair(&f.profile,|_|called=true).is_err());
        assert!(!called,"SCOPED_USER_PAIR_PRE_REFUSAL_NO_READ");
        assert!(f.run.held_read_pair.is_none());

        let mut f=fixture(FixedSchedule::Context);
        let mut nested_called=false;
        let nested=f.run.with_owned_read_pair(&f.profile,|run|
            run.with_original_user_preparation_read_pair(&f.profile,|_|nested_called=true).is_err())
            .expect("SCOPED_USER_PAIR_OUTER_REQUIRED");
        assert!(nested,"SCOPED_USER_PAIR_NESTING_REFUSED");
        assert!(!nested_called,"SCOPED_USER_PAIR_NESTED_READ_SKIPPED");
        assert!(f.run.held_read_pair.is_none());
    }
    #[test]
    fn user_preparation_scoped_pair_refuses_foreign_original_identity() {
        let mut source=fixture(FixedSchedule::UserAccounts);
        let keys=crate::reconcile::demo_snapshot_keys(&source.profile,&source.read).unwrap();
        let original=source.run.observe_original_user_accounts(&source.profile,&keys,11)
            .expect("FOREIGN_ACTUAL_ORIGINAL_REQUIRED");
        assert_eq!(source.requests().len(),1,"FOREIGN_ORIGINAL_NATIVE_RPC");
        let mut target=fixture(FixedSchedule::Context);
        let result=target.run.with_original_user_preparation_read_pair(&target.profile,|read|
            read.validate_accounts(&original)).expect("TARGET_PAIR_POST_REQUIRED");
        assert!(result.is_err(),"FOREIGN_ORIGINAL_INCARNATION_REFUSED");
        assert!(target.requests().is_empty(),"FOREIGN_ORIGINAL_NO_TARGET_RPC");
        assert!(target.run.held_read_pair.is_none());
    }
    #[test]
    fn read_pair_original_snapshot_uses_only_its_outer_full_windows() {
        let mut f=fixture(FixedSchedule::Snapshot);
        let original=f.run.with_owned_read_pair(&f.profile,|run|
            run.observe_original_demo_snapshot(&f.profile,0,11,&f.read))
            .expect("READ_PAIR_SNAPSHOT_POST_REQUIRED")
            .expect("READ_PAIR_SNAPSHOT_REQUIRED");
        assert_eq!(original.original().snapshot().context().context_slot(),12);
        assert_eq!(f.requests().len(),3,"READ_PAIR_SNAPSHOT_NATIVE_READS");
        assert_eq!(diagnostic().0,[4;6],"READ_PAIR_SNAPSHOT_TWO_FULL_WINDOWS_ONLY");
        assert!(f.run.held_read_pair.is_none());
    }
    #[test]
    fn read_pair_original_preparation_refuses_post_native_pin_and_arc_drift() {
        for fault in [FixedFault::Pin(0,PinChange::Bytes),FixedFault::ArcDrift] {
            let mut f=fixture(FixedSchedule::Preparation);
            f.arm(fault);
            let result=f.run.with_owned_read_pair(&f.profile,|run|
                run.observe_original_demo_preparation(&f.profile,0,&f.read));
            assert!(result.is_err(),
                "READ_PAIR_ORIGINAL_POST_NATIVE_REFUSAL {fault:?}");
            let mut consumed=0;
            let admitted=result.map_err(|_|503u16)
                .and_then(|inner|inner.map_err(|_|503u16))
                .map(|_|consumed+=1);
            assert_eq!(admitted,Err(503));
            assert_eq!(consumed,0,"READ_PAIR_ORIGINAL_NO_POST_REFUSED_CONSUMPTION");
            assert!(f.requests().len()>=3,"READ_PAIR_NATIVE_READ_REACHED");
            assert!(f.run.held_read_pair.is_none(),"READ_PAIR_CLEARED_AFTER_REFUSAL");
            let counts=diagnostic().0;
            if matches!(fault,FixedFault::Pin(..)) {
                assert_eq!(counts[1],2,"READ_PAIR_PIN_DRIFT_NO_INNER_FULL_WINDOW");
            } else {
                assert_eq!(counts,[4;6],"READ_PAIR_ARC_DRIFT_ONLY_OUTER_FULL_WINDOWS");
            }
        }
    }
    #[test]
    fn read_pair_original_pre_refusal_skips_native_rpc() {
        let mut f=fixture(FixedSchedule::Preparation);
        mutate_pin(&mut f.run,0,PinChange::Bytes);
        let result=f.run.with_owned_read_pair(&f.profile,|run|
            run.observe_original_demo_preparation(&f.profile,0,&f.read));
        assert!(result.is_err(),"READ_PAIR_ORIGINAL_PRE_PIN_REQUIRED");
        assert!(f.requests().is_empty(),"READ_PAIR_ORIGINAL_PRE_REFUSAL_NO_RPC");
        assert!(f.run.held_read_pair.is_none());
    }
    #[test]
    fn read_pair_original_snapshot_refuses_post_native_root_drift() {
        let mut f=fixture(FixedSchedule::Snapshot);
        f.arm(FixedFault::RootDrift);
        let result=f.run.with_owned_read_pair(&f.profile,|run|
            run.observe_original_demo_snapshot(&f.profile,0,11,&f.read));
        assert!(result.is_err(),"READ_PAIR_SNAPSHOT_ROOT_DRIFT_REFUSED");
        let mut consumed=0;
        let admitted=result.map_err(|_|503u16)
            .and_then(|inner|inner.map_err(|_|503u16))
            .map(|_|consumed+=1);
        assert_eq!(admitted,Err(503));
        assert_eq!(consumed,0,"READ_PAIR_SNAPSHOT_NO_POST_REFUSED_CONSUMPTION");
        assert_eq!(f.requests().len(),3,"READ_PAIR_SNAPSHOT_NATIVE_READ_REACHED");
        assert_eq!(diagnostic().0,[4;6],"READ_PAIR_SNAPSHOT_NO_INNER_FULL_WINDOW");
        assert!(f.run.held_read_pair.is_none());
    }
    #[test]
    fn initial_user_read_releases_only_after_full_post_and_three_confirmed_rpcs() {
        for fault in [FixedFault::Pin(0,PinChange::Bytes),FixedFault::ChildExit,FixedFault::ArcDrift,FixedFault::None] {
            let mut f=fixture(FixedSchedule::UserPreparation);
            f.arm(fault);
            let request:Value=serde_json::from_slice(&f.rows[0].0).unwrap();
            let keys:Vec<[u8;32]>=request["params"][0].as_array().unwrap().iter()
                .map(|key|key.as_str().unwrap().parse::<Pubkey>().unwrap().to_bytes()).collect();
            let mut consumed=false;
            let result=f.run.observe_original_user_initial(&f.profile,&keys,11)
                .map(|(accounts,lifetime)| {
                    consumed=true;
                    assert_eq!(accounts.original().snapshot().context_slot,12);
                    assert_eq!(lifetime.latest().latest().context_slot,14);
                    assert_eq!(lifetime.height().height(),20);
                });
            if matches!(fault,FixedFault::None) {
                assert!(result.is_ok(),"INITIAL_USER_HEALTHY_READ");
                assert!(consumed,"INITIAL_USER_HEALTHY_RESULT_USED");
            } else {
                assert!(result.is_err(),"INITIAL_USER_POST_REFUSAL {fault:?}");
                assert!(!consumed,"INITIAL_USER_NO_RESULT_AFTER_POST_REFUSAL {fault:?}");
            }
            assert_eq!(f.requests().len(),3,"INITIAL_USER_THREE_CONFIRMED_RPCS {fault:?}");
            let pin_counts=diagnostic().0;
            if matches!(fault,FixedFault::None|FixedFault::ArcDrift) {
                assert_eq!(pin_counts,[4;6],"INITIAL_USER_TWO_FULL_WINDOWS {fault:?}");
            } else {
                assert!(pin_counts.iter().all(|count|*count>=2 && *count<=4),
                    "INITIAL_USER_POST_SHORT_CIRCUIT_HAS_NO_INNER_FULL_WINDOWS {fault:?}");
            }
            assert!(f.run.held_read_pair.is_none(),"INITIAL_USER_PAIR_RELEASED {fault:?}");
        }
    }
    #[test]
    fn claim_initial_shared_pair_uses_fewer_custody_windows_than_separate_reads() {
        let mut separate=fixture(FixedSchedule::UserPreparation);
        let request:Value=serde_json::from_slice(&separate.rows[0].0).unwrap();
        let keys:Vec<[u8;32]>=request["params"][0].as_array().unwrap().iter()
            .map(|key|key.as_str().unwrap().parse::<Pubkey>().unwrap().to_bytes()).collect();
        let accounts=separate.run.observe_original_user_accounts(&separate.profile,&keys,11)
            .expect("SEPARATE_CLAIM_ACCOUNTS");
        let lifetime=separate.run.observe_original_user_lifetime(&separate.profile,11)
            .expect("SEPARATE_CLAIM_LIFETIME");
        separate.run.validate_original_user_accounts(&separate.profile,&accounts)
            .expect("SEPARATE_CLAIM_ACCOUNT_VALIDATION");
        assert_eq!(lifetime.height().height(),20);
        assert_eq!(separate.requests().len(),3,"SAME_THREE_CONFIRMED_RPCS");
        let separate_pins=diagnostic().0;

        let mut paired=fixture(FixedSchedule::UserPreparation);
        let (accounts,lifetime)=paired.run.observe_original_user_initial(&paired.profile,&keys,11)
            .expect("PAIRED_CLAIM_INITIAL");
        assert_eq!(accounts.original().snapshot().context_slot,12);
        assert_eq!(lifetime.height().height(),20);
        assert_eq!(paired.requests().len(),3,"PAIRED_THREE_CONFIRMED_RPCS");
        let paired_pins=diagnostic().0;
        assert_eq!(paired_pins,[4;6],"PAIR_KEEPS_PRE_AND_POST_FULL_WINDOWS");
        assert!(paired_pins.iter().zip(separate_pins).all(|(paired,separate)|paired< &separate),
            "CLAIM_INITIAL_REMOVES_REPEATED_CUSTODY_WINDOWS: separate={separate_pins:?} paired={paired_pins:?}");
    }
    #[test]
    fn read_pair_post_window_refuses_every_inner_pin_change() {
        for index in 0..6 { for kind in [PinChange::Bytes,PinChange::Inode,PinChange::Symlink,PinChange::Mode,PinChange::MutateRestore] {
            let mut f=fixture(FixedSchedule::Context);
            let result=f.run.with_owned_read_pair(&f.profile,|run| {
                mutate_pin(run,index,kind);
                let _=run.with_current_custody_cut(&f.profile,|_| Ok(()));
            });
            assert!(result.is_err(),"READ_PAIR_POST_PIN_REQUIRED {index} {kind:?}");
            assert!(f.run.held_read_pair.is_none());
        }}
        let mut f=fixture(FixedSchedule::Context);
        f.arm(FixedFault::DigestOnly);
        assert!(f.run.with_owned_read_pair(&f.profile,|run| after_native_read(run)).is_err(),"READ_PAIR_POST_SHA_ONLY_REQUIRED");
    }
    #[test]
    fn read_pair_post_window_refuses_live_structure_and_binding_drift() {
        for fault in [FixedFault::ChildExit,FixedFault::ClosureUnknown,FixedFault::PidMismatch,FixedFault::ProbeUnknown,
            FixedFault::RootDrift,FixedFault::LedgerDrift,FixedFault::EnvironmentDrift,FixedFault::LogIdentity,FixedFault::ArcDrift] {
            let mut f=fixture(FixedSchedule::Context);
            f.arm(fault);
            let result=f.run.with_owned_read_pair(&f.profile,|run| after_native_read(run));
            assert!(result.is_err(),"READ_PAIR_POST_LIVE_CUSTODY_REQUIRED {}",format!("{fault:?}"));
        }
        // An inner window already refuses a dead Child, before the post window.
        let mut f=fixture(FixedSchedule::Context);
        f.arm(FixedFault::ChildExit);
        let mut inner_refused=false;
        assert!(f.run.with_owned_read_pair(&f.profile,|run| {
            after_native_read(run);
            inner_refused=run.with_current_custody_cut(&f.profile,|_| Ok(())).is_err();
        }).is_err());
        assert!(inner_refused,"READ_PAIR_INNER_DEAD_CHILD_REFUSED");
        let mut f=fixture(FixedSchedule::Context);
        let result=f.run.with_owned_read_pair(&f.profile,|run| {
            run.process.original_launch.as_mut().unwrap().url.push_str("/read-pair-binding-drift");
        });
        assert!(result.is_err(),"READ_PAIR_POST_BINDINGS_REQUIRED");
    }
    #[test]
    fn read_pair_pre_window_refusal_skips_the_read() {
        for index in 0..6 {
            let mut f=fixture(FixedSchedule::Context);
            mutate_pin(&mut f.run,index,PinChange::Bytes);
            let mut called=false;
            assert!(f.run.with_owned_read_pair(&f.profile,|_| called=true).is_err(),"READ_PAIR_PRE_PIN_REQUIRED");
            assert!(!called,"READ_PAIR_PRE_REFUSAL_NO_READ");
            assert!(f.run.held_read_pair.is_none());
        }
    }
    #[test]
    fn read_pair_refuses_nesting_and_slot_hint_outside_and_clears_on_panic() {
        let mut f=fixture(FixedSchedule::Context);
        assert!(f.run.owned_read_pair_finalized_slot(&f.profile).is_err(),"SLOT_HINT_ONLY_INSIDE_PAIR");
        let nested=f.run.with_owned_read_pair(&f.profile,|run| run.with_owned_read_pair(&f.profile,|_| ()).is_err()).unwrap();
        assert!(nested,"READ_PAIR_NESTING_REFUSED");
        let panic=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
            f.run.with_owned_read_pair(&f.profile,|_| panic!("FP005_READ_PAIR_PANIC"))));
        assert!(panic.is_err());
        assert!(f.run.held_read_pair.is_none(),"READ_PAIR_CLEARED_ON_PANIC");
        assert!(!f.run.process.closed_commands.as_ref().unwrap().poisoned,"HEALTHY_POST_AFTER_PANIC_NOT_POISONED");
        let before=diagnostic().0[0];
        f.run.with_current_custody_cut(&f.profile,|_| Ok(())).unwrap();
        assert_eq!(diagnostic().0[0],before+2,"AFTER_PANIC_WINDOWS_ARE_FULL_AGAIN");
        assert!(f.requests().is_empty());
    }
    #[test]
    fn causal_identity_only_postresponse_log_inode_refuses() {
        let mut f=fixture(FixedSchedule::Context);f.arm(FixedFault::LogIdentity);
        assert!(f.read(ReadKind::Context).is_err(),"MATRIX_LOG_IDENTITY_ONLY_REQUIRED");assert_eq!(f.requests().len(),3);
    }
}
// END FP005 ORIGINAL CUT NATIVE MATRIX.

// Group identity is acquired only from this owner's already held Child.
#[derive(Clone, Copy)]
enum RegisteredValidatorGroup {
    Unregistered,
    Running { pid: u32 },
    Reaped { pid: u32, status: std::process::ExitStatus },
}
const GROUP_QUERY_LIMIT: Duration = Duration::from_secs(2);
const GROUP_QUERY_OUTPUT_LIMIT: usize = 32;
const GROUP_REGISTER_QUERY: &str = "import os,sys\npid=int(sys.argv[1])\ntry: group=os.getpgid(pid)\nexcept OSError: print('UNKNOWN')\nelse: print('BOUND' if pid>1 and group==pid else 'UNKNOWN')";
const GROUP_ABSENCE_QUERY: &str = "import os,sys\npid=int(sys.argv[1])\ntry: os.killpg(pid,0)\nexcept ProcessLookupError: print('ABSENT')\nexcept OSError: print('UNKNOWN')\nelse: print('PRESENT')";
impl ValidatorProcess {
    fn query_validator_group(&mut self, register: bool, deadline: &ObserverDeadline)
        -> std::io::Result<bool> {
        let pid = self.child.id();
        if pid <= 1 { return Err(custody_error()); }
        if register && self.child.try_wait()?.is_some() { return Err(custody_error()); }
        let elapsed = deadline.elapsed_for(OWNED_STOP_LIMIT)?;
        let remaining = OWNED_STOP_LIMIT.saturating_sub(elapsed);
        if remaining <= Duration::from_millis(250) { return Err(custody_error()); }
        let limit = elapsed + remaining.min(GROUP_QUERY_LIMIT);
        let mut query = Command::new("/usr/bin/python3");
        query.args(["-I", "-S", "-c", if register { GROUP_REGISTER_QUERY } else { GROUP_ABSENCE_QUERY }])
            .arg(pid.to_string());
        #[cfg(test)] { self.group_queries += 1; }
        let output = self.closed_commands.as_mut().ok_or_else(custody_error)?
            .execute_until(&mut query, None, GROUP_QUERY_OUTPUT_LIMIT, limit, deadline)?;
        if register && self.child.try_wait()?.is_some() { return Err(custody_error()); }
        if !output.status.success() { return Err(custody_error()); }
        Ok(output.stdout == if register { b"BOUND\n".as_slice() } else { b"ABSENT\n".as_slice() })
    }
    fn register_held_validator_group(&mut self) -> std::io::Result<()> {
        if !matches!(self.validator_group, RegisteredValidatorGroup::Unregistered) {
            return Err(custody_error());
        }
        let deadline = ObserverDeadline::start();
        if !self.query_validator_group(true, &deadline)? { return Err(custody_error()); }
        self.validator_group = RegisteredValidatorGroup::Running { pid: self.child.id() };
        Ok(())
    }
    fn close_registered_group(&mut self, expected_pid: u32)
        -> std::io::Result<std::process::ExitStatus> {
        // Missing/foreign registration refuses BEFORE any Child signal.
        match self.validator_group {
            RegisteredValidatorGroup::Unregistered => return Err(custody_error()),
            RegisteredValidatorGroup::Running { pid } if pid != expected_pid || self.child.id() != pid =>
                return Err(custody_error()),
            RegisteredValidatorGroup::Reaped { pid, status } => {
                if pid != expected_pid || self.child.id() != pid
                    || self.child.try_wait()? != Some(status) || self.child.wait()? != status {
                    return Err(custody_error());
                }
                // Never query a retired numeric identifier again.
                return Ok(status);
            }
            RegisteredValidatorGroup::Running { .. } => (),
        }
        let deadline = ObserverDeadline::start();
        self.close_observer_probes()?;
        let elapsed = deadline.elapsed_for(OWNED_STOP_LIMIT)?;
        let remaining = OWNED_STOP_LIMIT.saturating_sub(elapsed);
        if remaining.is_zero() { return Err(custody_error()); }
        let status = bounded_owned_stop_wait(&mut self.child, expected_pid, remaining)?;
        // Child wait alone does not prove absence of its registered group.
        if !self.query_validator_group(false, &deadline)? { return Err(custody_error()); }
        self.validator_group = RegisteredValidatorGroup::Reaped { pid: expected_pid, status };
        Ok(status)
    }
    #[cfg(test)]
    fn closed_group_receipt_for_test(&self) -> Option<(u32, std::process::ExitStatus, bool)> {
        match self.validator_group {
            RegisteredValidatorGroup::Reaped { pid, status } => Some((pid, status,
                self.closed_commands.as_ref().is_some_and(|owner|
                    !owner.poisoned && owner.observer_probes.is_empty()))),
            _ => None,
        }
    }
}
#[cfg(test)]
impl ClosedOwnedRun {
    pub(crate) fn closed_group_receipt_for_test(&self) -> Option<(u32, std::process::ExitStatus, bool)> {
        self.process.closed_group_receipt_for_test()
    }
}

#[cfg(test)]
mod registered_validator_group_controls {
    use super::*;
    fn unregistered() -> ClosedOwnedRun {
        let mut run = super::retained_owned_run_tests::fake_owned();
        run.process.validator_group = RegisteredValidatorGroup::Unregistered;
        run
    }
    #[test]
    fn unregistered_close_refuses_before_effect() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        // Save only the registration already issued from this SAME held Child.
        let held_group = run.process.validator_group;
        let held_pid = run.child_pid();
        let public_root = run.directory().to_path_buf();
        let queries_before = run.process.group_queries;
        assert!(matches!(held_group, RegisteredValidatorGroup::Running { pid } if pid == held_pid));
        run.process.validator_group = RegisteredValidatorGroup::Unregistered;
        let assertion = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let refused = run.stop_retained().is_err();
            let alive = run.process.child.try_wait().unwrap().is_none();
            assert!(refused && alive, "REGISTERED_GROUP_CLOSURE_REQUIRED");
        }));
        // Restore the issued state, even when the causal adapter already waited.
        run.process.validator_group = held_group;
        run.process.owned_custody.as_mut().unwrap().closure = OwnedClosure::Running;
        run.stop_retained().expect("same held registered group cleanup");
        let (closed_pid, status, helpers_closed) = run.closed_group_receipt_for_test().unwrap();
        assert_eq!(closed_pid, held_pid);
        assert_eq!(run.process.child.try_wait().unwrap(), Some(status));
        assert_eq!(run.process.child.wait().unwrap(), status);
        assert!(matches!(run.process.owned_custody.as_ref().unwrap().closure,
            OwnedClosure::Reaped(actual) if actual == status));
        // Running -> Reaped requires the actual registered-group absence query.
        assert_eq!(run.process.group_queries, queries_before + 1);
        assert!(helpers_closed, "actual helper closure");
        drop(run);
        let root_absent = !public_root.exists();
        assert!(root_absent, "actual fixture root absent after Drop");
        eprintln!("FP005_GROUP_CAUSAL_FIXTURE_CLOSED pid={} public_root={} status={:?} registered_absence=true helpers_closed={} root_absent={}",
            closed_pid, public_root.display(), status, helpers_closed, root_absent);
        if let Err(payload) = assertion { std::panic::resume_unwind(payload); }
    }
    #[test]
    fn registration_failure_retains_actual_child() {
        let mut run = unregistered();
        let actual = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let first = std::mem::replace(&mut run.process.child, actual);
        assert!(run.process.register_held_validator_group().is_err());
        assert!(run.process.child.try_wait().unwrap().is_none());
        assert!(matches!(run.process.validator_group, RegisteredValidatorGroup::Unregistered));
        let mut unregistered = std::mem::replace(&mut run.process.child, first);
        // This fixture owns both real handles; only its own cleanup kills this Child.
        unregistered.kill().unwrap();unregistered.wait().unwrap();
        run.process.register_held_validator_group().unwrap();run.stop_retained().unwrap();
    }
    #[test]
    fn foreign_child_refuses_without_signal() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        let foreign = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let original = std::mem::replace(&mut run.process.child, foreign);
        assert!(run.stop_retained().is_err());
        assert!(run.process.child.try_wait().unwrap().is_none());
        let mut foreign = std::mem::replace(&mut run.process.child, original);
        foreign.kill().unwrap();foreign.wait().unwrap();run.stop_retained().unwrap();
    }
    #[test]
    fn survivor_refuses_then_natural_absence() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        run.stop_retained().unwrap();
        let mut command = Command::new("/usr/bin/python3");
        // Own child forks one bounded natural survivor; no descendant signal.
        let ready=run.directory().join("group-survivor-ready");
        command.args(["-I","-S","-c",
            "import os,sys,time\npid=os.fork()\nif pid==0: time.sleep(3); os._exit(0)\nwith open(sys.argv[1],'xb') as f: f.write(b'FORKED')\ntime.sleep(60)"])
            .arg(&ready)
            .process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let child = command.spawn().unwrap();let pid = child.id();
        run.process.child = child;
        run.process.validator_group = RegisteredValidatorGroup::Unregistered;
        let owned = run.process.owned_custody.as_mut().unwrap();
        owned.expected_child_pid=pid;owned.closure=OwnedClosure::Running;
        run.process.register_held_validator_group().unwrap();
        let ready_deadline=Instant::now();
        while !ready.exists() {
            assert!(ready_deadline.elapsed()<Duration::from_secs(2),"own survivor fork marker");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(fs::read(&ready).unwrap(),b"FORKED");
        assert!(run.stop_retained().is_err());
        assert!(run.directory().exists());
        assert!(matches!(run.process.owned_custody.as_ref().unwrap().closure,OwnedClosure::Unknown));
        assert!(run.closed_group_receipt_for_test().is_none());
        let deadline = Instant::now();
        while run.stop_retained().is_err() {
            assert!(deadline.elapsed()<Duration::from_secs(5),"natural survivor absence");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(run.closed_group_receipt_for_test().unwrap().0,pid);
    }
    #[test]
    fn retained_terminal_read_requires_same_actual_cached_close() {
        let mut run=super::retained_owned_run_tests::fake_owned();
        assert!(!run.retained_native_stopped().unwrap());
        run.stop_retained().unwrap();let queries=run.process.group_queries;
        let receipt=run.closed_group_receipt_for_test().unwrap();
        assert!(run.retained_native_stopped().unwrap());
        run.stop_retained().unwrap();assert!(run.retained_native_stopped().unwrap());
        assert_eq!(run.process.group_queries,queries);
        assert_eq!(run.closed_group_receipt_for_test().unwrap(),receipt);
    }
    #[test]
    fn retained_terminal_read_refuses_unknown_or_foreign_holder() {
        let mut run=super::retained_owned_run_tests::fake_owned();
        run.process.owned_custody.as_mut().unwrap().closure=OwnedClosure::Unknown;
        assert!(run.retained_native_stopped().is_err());
        run.process.owned_custody.as_mut().unwrap().closure=OwnedClosure::Running;
        let pid=run.process.owned_custody.as_ref().unwrap().expected_child_pid;
        run.process.owned_custody.as_mut().unwrap().expected_child_pid=pid+1;
        assert!(run.retained_native_stopped().is_err());
        run.process.owned_custody.as_mut().unwrap().expected_child_pid=pid;
        run.stop_retained().unwrap();
    }
    #[test]
    fn cached_close_never_requeries_retired_group() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        run.stop_retained().unwrap();let queries = run.process.group_queries;
        let receipt = run.closed_group_receipt_for_test().unwrap();
        run.stop_retained().unwrap();run.stop_retained().unwrap();
        assert_eq!(run.process.group_queries,queries);
        assert_eq!(run.closed_group_receipt_for_test().unwrap(),receipt);
        assert!(receipt.2);
    }
    #[test]
    fn failed_successor_panic_has_group_proof() {
        let mut run = super::retained_owned_run_tests::fake_owned();
        run.stop_retained().unwrap();let old = run.child_pid();
        assert!(run.restart_retained(|_| panic!("fixed readiness panic")).is_err());
        let (group,status,helpers_closed)=run.closed_group_receipt_for_test().unwrap();
        assert_ne!(group,old);assert_eq!(group,run.child_pid());assert!(helpers_closed);
        assert_eq!(run.process.child.try_wait().unwrap(),Some(status));
    }
}
#[cfg(test)]
mod public_pin_sha256_backend_tests {
    use super::*;
    #[test]
    fn streamed_public_pin_digest_matches_rust_reference() {
        for len in [0, 1, 8191, 8192, 8193, 65535, 65536, 65537, 1024 * 1024] {
            let bytes: Vec<u8> = (0..len).map(|i| ((i * 31 + i / 251) % 256) as u8).collect();
            let reference: [u8; 32] = Sha256::digest(&bytes).into();
            for chunk_len in [8192, 65536] {
                let mut digest = PublicPinSha256::new().unwrap();
                digest.update(&[]).unwrap();
                for chunk in bytes.chunks(chunk_len) { digest.update(chunk).unwrap(); }
                assert_eq!(digest.finish().unwrap(), reference,
                    "length {len}, chunk length {chunk_len}");
            }
        }
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn public_commoncrypto_abi_and_refusal_controls() {
        crate::native_public_hash::assert_native_abi_and_refusals();
    }
}

// BEGIN FP005 SAME OWNER USER TRANSACTION READS.
/// Native confirmed union retained under the actual validator incarnation.
pub struct OwnedOriginalUserAccounts {
    original: crate::rpc::NativeOriginalAccountExchange,
    bindings: OwnedObservationBindings,
    incarnation: std::sync::Arc<OwnedIncarnation>,
}
impl OwnedOriginalUserAccounts {
    pub fn original(&self)->&crate::rpc::NativeOriginalAccountExchange {&self.original}
    pub fn bindings(&self)->&OwnedObservationBindings {&self.bindings}
}
/// Actual confirmed blockhash and HEIGHT. HEIGHT is not assigned a fictitious SLOT.
pub struct OwnedOriginalUserLifetime {
    latest:crate::rpc::NativeOriginalLatestBlockhash,
    height:crate::rpc::NativeOriginalBlockHeight,
    bindings:OwnedObservationBindings,
    incarnation:std::sync::Arc<OwnedIncarnation>,
}
impl OwnedOriginalUserLifetime {
    pub fn latest(&self)->&crate::rpc::NativeOriginalLatestBlockhash {&self.latest}
    pub fn height(&self)->&crate::rpc::NativeOriginalBlockHeight {&self.height}
    pub fn bindings(&self)->&OwnedObservationBindings {&self.bindings}
}
/// Actual unsigned simulation, fee/rents and HEIGHT under that same held owner.
pub struct OwnedOriginalUserSimulation {
    original:crate::rpc::NativeOriginalUserSimulation,
    costs:crate::rpc::NativeOriginalUserCosts,
    height:crate::rpc::NativeOriginalBlockHeight,
    bindings:OwnedObservationBindings,
    incarnation:std::sync::Arc<OwnedIncarnation>,
}
impl OwnedOriginalUserSimulation {
    pub fn original(&self)->&crate::rpc::NativeOriginalUserSimulation {&self.original}
    pub fn costs(&self)->&crate::rpc::NativeOriginalUserCosts {&self.costs}
    pub fn height(&self)->&crate::rpc::NativeOriginalBlockHeight {&self.height}
    pub fn bindings(&self)->&OwnedObservationBindings {&self.bindings}
}
/// Only the read operations needed to finish one Root-owned buy. The full
/// custody pair stays in ClosedOwnedRun; no Sender or signing owner is exposed.
pub struct OriginalUserPreparationRead<'a> {
    owner: &'a mut ClosedOwnedRun,
    profile: &'a crate::reconcile::LocalRehearsalProfile,
}
impl OriginalUserPreparationRead<'_> {
    pub fn validate_accounts(&mut self, observation:&OwnedOriginalUserAccounts)->std::io::Result<()> {
        self.owner.validate_original_user_accounts(self.profile,observation)
    }
    pub fn validate_lifetime(&mut self, observation:&OwnedOriginalUserLifetime)->std::io::Result<()> {
        self.owner.validate_original_user_lifetime(self.profile,observation)
    }
    pub fn observe_simulation(&mut self,packet:&[u8],wallet:&crate::rpc::PubkeyBytes,
        keys:&[crate::rpc::PubkeyBytes],spaces:&[usize],minimum:u64)
        ->std::io::Result<OwnedOriginalUserSimulation> {
        self.owner.observe_original_user_simulation(self.profile,packet,wallet,keys,spaces,minimum)
    }
}
impl ClosedOwnedRun {
    /// Initial user accounts and lifetime for one Root-owned preparation.
    /// The same confirmed minimum applies to all three original RPCs.
    pub fn observe_original_user_initial(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile,keys:&[crate::rpc::PubkeyBytes],minimum:u64)
        ->std::io::Result<(OwnedOriginalUserAccounts,OwnedOriginalUserLifetime)> {
        self.with_owned_read_pair(profile,|owner| {
            let accounts=owner.observe_original_user_accounts(profile,keys,minimum)?;
            let lifetime=owner.observe_original_user_lifetime(profile,minimum)?;
            owner.validate_original_user_accounts(profile,&accounts)?;
            #[cfg(test)]
            original_cut_native_matrix_tests::after_native_read(owner);
            Ok((accounts,lifetime))
        }).and_then(|result|result)
    }
    /// Consume any prepared result only after the existing full pair returns
    /// Ok with unchanged bindings and the same owner incarnation.
    pub fn with_original_user_preparation_read_pair<T>(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile,
        read:impl FnOnce(&mut OriginalUserPreparationRead<'_>)->T)->std::io::Result<T> {
        self.with_owned_read_pair(profile,|owner| {
            let mut scoped=OriginalUserPreparationRead {owner,profile};
            read(&mut scoped)
        })
    }
    pub fn observe_original_user_accounts(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile,keys:&[crate::rpc::PubkeyBytes],minimum:u64)
        ->std::io::Result<OwnedOriginalUserAccounts> {
        let bindings=self.observation_bindings(profile)?;let incarnation=self.incarnation.clone();
        let rpc=crate::rpc::LoopbackRpc::new(&self.process.url,self.owned_observation_rpc_limits()?)
            .map_err(|_|custody_error())?;
        let original=rpc.native_confirmed_user_accounts(keys,minimum)
            .map_err(|error|std::io::Error::new(std::io::ErrorKind::InvalidData,error));
        if self.observation_bindings(profile)?!=bindings || !std::sync::Arc::ptr_eq(&incarnation,&self.incarnation) {
            return Err(custody_error());
        }
        Ok(OwnedOriginalUserAccounts {original:original?,bindings,incarnation})
    }
    pub fn observe_original_user_lifetime(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile,minimum:u64)
        ->std::io::Result<OwnedOriginalUserLifetime> {
        let bindings=self.observation_bindings(profile)?;let incarnation=self.incarnation.clone();
        let rpc=crate::rpc::LoopbackRpc::new(&self.process.url,self.owned_observation_rpc_limits()?)
            .map_err(|_|custody_error())?;
        let latest=rpc.original_confirmed_user_latest(minimum).map_err(|_|custody_error())?;
        if self.observation_bindings(profile)?!=bindings {return Err(custody_error());}
        let height=rpc.original_confirmed_user_height(minimum).map_err(|_|custody_error())?;
        if self.observation_bindings(profile)?!=bindings || !std::sync::Arc::ptr_eq(&incarnation,&self.incarnation)
            || height.height()>latest.latest().last_valid_block_height {return Err(custody_error());}
        Ok(OwnedOriginalUserLifetime {latest,height,bindings,incarnation})
    }
    pub fn observe_original_user_simulation(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile,packet:&[u8],wallet:&crate::rpc::PubkeyBytes,
        keys:&[crate::rpc::PubkeyBytes],spaces:&[usize],minimum:u64)
        ->std::io::Result<OwnedOriginalUserSimulation> {
        fn custody_step<T>(check:&str,start:std::time::Instant,result:std::io::Result<T>)
            ->std::io::Result<T> {
            match &result {
                Ok(_)=>eprintln!("FP005_USER_SIMULATION_STEP CHECK={check} ELAPSED_MS={}",start.elapsed().as_millis()),
                Err(error)=>eprintln!("FP005_USER_SIMULATION_REFUSAL CHECK={check} KIND={:?} ELAPSED_MS={}",
                    error.kind(),start.elapsed().as_millis()),
            }
            result
        }
        fn rpc_step<T>(check:&str,start:std::time::Instant,result:Result<T,crate::rpc::RpcError>)
            ->std::io::Result<T> {
            match result {
                Ok(value)=>{eprintln!("FP005_USER_SIMULATION_STEP CHECK={check} ELAPSED_MS={}",start.elapsed().as_millis());Ok(value)},
                Err(error)=>{eprintln!("FP005_USER_SIMULATION_REFUSAL CHECK={check} CODE={error:?} ELAPSED_MS={}",
                    start.elapsed().as_millis());Err(custody_error())},
            }
        }
        let bindings=custody_step("bindings-before",std::time::Instant::now(),self.observation_bindings(profile))?;
        let incarnation=self.incarnation.clone();
        let limits=custody_step("limits",std::time::Instant::now(),self.owned_observation_rpc_limits())?;
        let rpc=rpc_step("construction",std::time::Instant::now(),crate::rpc::LoopbackRpc::new(&self.process.url,limits))?;
        let costs_start=std::time::Instant::now();
        let costs_result=rpc.native_confirmed_user_costs(packet,wallet,spaces,minimum);
        if costs_result.is_err() {
            // Failure-only readback is diagnostic DATA, never admission or retry.
            match rpc.original_confirmed_user_height(minimum) {
                Ok(height)=>eprintln!("FP005_USER_SIMULATION_DIAGNOSTIC CHECK=height-after-costs-refusal HEIGHT={}",height.height()),
                Err(error)=>eprintln!("FP005_USER_SIMULATION_DIAGNOSTIC CHECK=height-after-costs-refusal CODE={error:?}"),
            }
        }
        let costs=rpc_step("costs",costs_start,costs_result)?;
        if custody_step("bindings-after-costs",std::time::Instant::now(),self.observation_bindings(profile))?!=bindings {
            eprintln!("FP005_USER_SIMULATION_REFUSAL CHECK=bindings-after-costs CODE=mismatch");return Err(custody_error());
        }
        let start=std::time::Instant::now();
        let original=rpc.native_confirmed_user_simulation(packet,wallet,keys,minimum);
        eprintln!("FP005_USER_SIMULATION_STEP CHECK=simulation-rpc-returned ELAPSED_MS={}",start.elapsed().as_millis());
        if custody_step("bindings-after-simulation",std::time::Instant::now(),self.observation_bindings(profile))?!=bindings {
            eprintln!("FP005_USER_SIMULATION_REFUSAL CHECK=bindings-after-simulation CODE=mismatch");return Err(custody_error());
        }
        let original=rpc_step("simulation",start,original)?;
        let height=rpc_step("height",std::time::Instant::now(),rpc.original_confirmed_user_height(minimum))?;
        if custody_step("bindings-after-height",std::time::Instant::now(),self.observation_bindings(profile))?!=bindings
            || !std::sync::Arc::ptr_eq(&incarnation,&self.incarnation) {
            eprintln!("FP005_USER_SIMULATION_REFUSAL CHECK=bindings-after-height CODE=mismatch");
            return Err(custody_error());
        }
        Ok(OwnedOriginalUserSimulation {original,costs,height,bindings,incarnation})
    }
    pub fn validate_original_user_accounts(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile,observation:&OwnedOriginalUserAccounts)->std::io::Result<()> {
        if !std::sync::Arc::ptr_eq(&self.incarnation,&observation.incarnation)
            || self.observation_bindings(profile)?!=observation.bindings {return Err(custody_error());}
        Ok(())
    }
    pub fn validate_original_user_lifetime(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile,observation:&OwnedOriginalUserLifetime)->std::io::Result<()> {
        if !std::sync::Arc::ptr_eq(&self.incarnation,&observation.incarnation)
            || self.observation_bindings(profile)?!=observation.bindings {return Err(custody_error());}
        Ok(())
    }
    pub fn validate_original_user_simulation(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile,observation:&OwnedOriginalUserSimulation)->std::io::Result<()> {
        if !std::sync::Arc::ptr_eq(&self.incarnation,&observation.incarnation)
            || self.observation_bindings(profile)?!=observation.bindings {return Err(custody_error());}
        Ok(())
    }
    /// Signature-time confirmed fee/rents/HEIGHT reread; never a second simulation.
    pub fn observe_original_user_signature_costs(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile,packet:&[u8],wallet:&crate::rpc::PubkeyBytes,
        spaces:&[usize],minimum:u64)->std::io::Result<OwnedOriginalUserSignatureCosts> {
        let bindings=self.observation_bindings(profile)?;let incarnation=self.incarnation.clone();
        let rpc=crate::rpc::LoopbackRpc::new(&self.process.url,self.owned_observation_rpc_limits()?)
            .map_err(|_|custody_error())?;
        let costs=rpc.native_confirmed_user_costs(packet,wallet,spaces,minimum).map_err(|_|custody_error())?;
        if self.observation_bindings(profile)?!=bindings {return Err(custody_error());}
        let height=rpc.original_confirmed_user_height(minimum).map_err(|_|custody_error())?;
        if self.observation_bindings(profile)?!=bindings || !std::sync::Arc::ptr_eq(&incarnation,&self.incarnation) {
            return Err(custody_error());
        }
        Ok(OwnedOriginalUserSignatureCosts {costs,height,bindings,incarnation})
    }
    pub fn validate_original_user_signature_costs(&mut self,
        profile:&crate::reconcile::LocalRehearsalProfile,observation:&OwnedOriginalUserSignatureCosts)->std::io::Result<()> {
        if !std::sync::Arc::ptr_eq(&self.incarnation,&observation.incarnation)
            || self.observation_bindings(profile)?!=observation.bindings {return Err(custody_error());}
        Ok(())
    }
}
pub struct OwnedOriginalUserSignatureCosts {
    costs:crate::rpc::NativeOriginalUserCosts,
    height:crate::rpc::NativeOriginalBlockHeight,
    bindings:OwnedObservationBindings,
    incarnation:std::sync::Arc<OwnedIncarnation>,
}
impl OwnedOriginalUserSignatureCosts {
    pub fn costs(&self)->&crate::rpc::NativeOriginalUserCosts {&self.costs}
    pub fn height(&self)->&crate::rpc::NativeOriginalBlockHeight {&self.height}
    pub fn bindings(&self)->&OwnedObservationBindings {&self.bindings}
}
// END FP005 SAME OWNER USER TRANSACTION READS.
