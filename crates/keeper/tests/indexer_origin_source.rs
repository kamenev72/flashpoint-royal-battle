//! Synthetic public genesis and loopback RPC controls. No validator or key files.
use anchor_lang::prelude::Pubkey;
use base64::{engine::general_purpose::STANDARD, Engine};
use flashpoint_keeper::{
    indexer::{history::*, run, SemanticEventKey},
    rpc::{LoopbackRpc, RpcLimits},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use solana_genesis_config::GenesisConfig;
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const LOADER: &str = "BPFLoaderUpgradeab1e11111111111111111111111";
static NEXT: AtomicU64 = AtomicU64::new(0);

fn b58(bytes: &[u8]) -> String {
    bs58::encode(bytes).into_string()
}
fn hash(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn program() -> [u8; 32] {
    market_client::ID.to_bytes()
}
fn programdata() -> [u8; 32] {
    Pubkey::find_program_address(&[&program()], &LOADER.parse().unwrap())
        .0
        .to_bytes()
}
fn elf() -> Vec<u8> {
    let mut bytes = vec![0; 128];
    bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    bytes[127] = 42;
    bytes
}
fn genesis() -> GenesisConfig {
    let mut cfg = GenesisConfig::default();
    cfg.creation_time = 1_700_000_000;
    let account = cfg
        .accounts
        .entry(b58(&program()).parse().unwrap())
        .or_default();
    account.lamports = 1;
    account.owner = LOADER.parse().unwrap();
    account.executable = true;
    account.data = [2u32.to_le_bytes().as_slice(), &programdata()].concat();
    let data = cfg
        .accounts
        .entry(b58(&programdata()).parse().unwrap())
        .or_default();
    data.lamports = 1;
    data.owner = LOADER.parse().unwrap();
    data.data = vec![0; 45];
    data.data[..4].copy_from_slice(&3u32.to_le_bytes());
    data.data.extend(elf());
    cfg
}

struct PublicFiles {
    dir: PathBuf,
    artifact: PublicGenesisArtifact,
}
impl PublicFiles {
    fn new(cfg: &GenesisConfig) -> Self {
        let dir = std::env::current_dir()
            .unwrap()
            .join(".local")
            .join(format!(
                "origin-source-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("public-genesis.bin");
        let bytes = bincode::serialize(cfg).unwrap();
        fs::write(&path, &bytes).unwrap();
        Self {
            dir,
            artifact: PublicGenesisArtifact {
                path,
                raw_sha256: hash(&bytes),
                byte_length: bytes.len() as u64,
            },
        }
    }
    fn manifest(&self, cfg: &GenesisConfig) -> OriginManifest {
        OriginManifest {
            version: 1,
            genesis: cfg.hash().to_bytes(),
            program: program(),
            usdc_mint: [9; 32],
            abi_digest: run::abi_digest(),
            origin_slot: 0,
            origin_signature: None,
            proof: OriginProof::ControlledLocalGenesisArtifact {
                elf_digest: hash(&elf()),
                genesis_config_digest: cfg.hash().to_bytes(),
                initial_census_digest: initial_census_digest(),
                public_genesis: self.artifact.clone(),
            },
        }
    }
    fn wire(&self, cfg: &GenesisConfig) -> Value {
        json!({"version":1,"genesis":b58(&cfg.hash().to_bytes()),"program":b58(&program()),
            "usdc_mint":b58(&[9;32]),"abi_digest":hex(&run::abi_digest()),"origin_slot":0,
            "origin_signature":null,"proof":{"kind":"controlled_local_genesis_artifact",
            "elf_digest":hex(&hash(&elf())),"genesis_config_digest":hex(&cfg.hash().to_bytes()),
            "initial_census_digest":hex(&initial_census_digest()),"public_genesis":{
            "schema":"flashpoint.public-genesis/v1","path":self.artifact.path,
            "sha256":hex(&self.artifact.raw_sha256),"byte_length":self.artifact.byte_length.to_string()}}})
    }
    fn parse_wire(&self, wire: &Value) -> Result<OriginManifest, run::RunError> {
        let path = self.dir.join("synthetic.origin.json");
        fs::write(&path, serde_json::to_vec(wire).unwrap()).unwrap();
        run::read_manifest(&path)
    }
}
impl Drop for PublicFiles {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap();
    }
}

fn external_wire(files: &PublicFiles, cfg: &GenesisConfig) -> Value {
    let config = Pubkey::find_program_address(&[b"config"], &market_client::ID).0;
    let vault = Pubkey::find_program_address(&[b"ref_vault"], &market_client::ID).0;
    let roles = json!({"admin":b58(&[10;32]),"creator":b58(&[11;32]),
        "resolver":b58(&[12;32]),"pauser":b58(&[13;32]),"treasury":b58(&[14;32])});
    let locator = |signature: u8, slot: &str, transaction: &str, outer: &str| {
        json!({"signature":b58(&[signature;64]),"slot":slot,"blockhash":b58(&[30;32]),
            "transaction_ordinal":transaction,"outer_index":outer,"inner_ordinal":null})
    };
    json!({"version":2,"genesis":b58(&cfg.hash().to_bytes()),"program":b58(&program()),
        "usdc_mint":b58(&[9;32]),"abi_digest":hex(&run::abi_digest()),"origin_slot":"0",
        "origin_signature":null,"proof":{"kind":"external_archive_genesis","public_genesis":{
            "schema":"flashpoint.public-genesis/v1","path":files.artifact.path,
            "sha256":hex(&files.artifact.raw_sha256),"byte_length":files.artifact.byte_length.to_string(),
            "native_codec":"solana-genesis-config/3.0.0+bincode/1.3.3"},
        "expected":{"config":config.to_string(),"program_data":b58(&programdata()),
            "referral_vault":vault.to_string(),"upgrade_authority":b58(&[15;32]),
            "elf_digest":hex(&hash(&elf())),"elf_byte_length":"128","roles":roles},
        "archive":{"source_contract_digest":hex(&[31;32]),"runtime_semantics_digest":hex(&[32;32]),
            "pinned_slot":"40","pinned_blockhash":b58(&[33;32]),"census_digest":hex(&[34;32]),
            "bootstrap":{"buffer":b58(&[16;32]),"mint_authority":b58(&[17;32]),
                "initial_config":roles,"final_config":roles,
                "program_create":locator(20,"2","0","0"),"deploy":locator(20,"2","0","1"),
                "mint_create":locator(21,"1","0","0"),"mint_initialize":locator(21,"1","0","1"),
                "mint_issuance":[locator(22,"1","1","0")],"mint_revoke":locator(23,"1","2","0"),
                "config_initialize":locator(24,"3","0","0"),"config_transitions":[]}}}})
}

#[test]
fn external_manifest_is_expected_declaration_and_never_a_local_witness() {
    let cfg = GenesisConfig::default();
    let files = PublicFiles::new(&cfg);
    let wire = external_wire(&files, &cfg);
    let manifest = files
        .parse_wire(&wire)
        .expect("closed external declaration accepted");
    assert_eq!(manifest.version, 2);
    fs::remove_file(&files.artifact.path).unwrap();
    assert!(
        files.parse_wire(&wire).is_ok(),
        "parse must not open native artifact"
    );
    let rpc = PublicRpc::new(Bank::coherent(&cfg));
    assert_eq!(probe_local_origin(&manifest, &rpc.rpc, None).unwrap(), None);
    let local = OriginWitness {
        genesis: manifest.genesis,
        program: manifest.program,
        abi_digest: manifest.abi_digest,
        elf_digest: hash(&elf()),
        slot: 0,
        signature: None,
        genesis_config_digest: manifest.genesis,
        initial_census_digest: initial_census_digest(),
    };
    assert!(probe_local_origin(&manifest, &rpc.rpc, Some(&local)).is_err());
    assert!(
        rpc.calls.lock().unwrap().is_empty(),
        "local probe cannot query external declaration"
    );
}

#[test]
fn external_manifest_rejects_open_schema_and_noncanonical_bindings() {
    let cfg = GenesisConfig::default();
    let files = PublicFiles::new(&cfg);
    let original = external_wire(&files, &cfg);
    assert!(files.parse_wire(&original).is_ok());
    let mut cases = Vec::new();
    for pointer in [
        "",
        "/proof",
        "/proof/public_genesis",
        "/proof/expected",
        "/proof/expected/roles",
        "/proof/archive",
        "/proof/archive/bootstrap",
        "/proof/archive/bootstrap/deploy",
    ] {
        let mut wire = original.clone();
        wire.pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("complete".into(), json!(true));
        cases.push(wire);
    }
    for pointer in [
        "/origin_slot",
        "/proof/public_genesis/byte_length",
        "/proof/expected/elf_byte_length",
        "/proof/archive/pinned_slot",
        "/proof/archive/bootstrap/deploy/slot",
        "/proof/archive/bootstrap/deploy/transaction_ordinal",
        "/proof/archive/bootstrap/deploy/outer_index",
    ] {
        for value in [
            json!(1),
            json!("01"),
            json!("+1"),
            json!("1.0"),
            json!("18446744073709551616"),
        ] {
            let mut wire = original.clone();
            *wire.pointer_mut(pointer).unwrap() = value;
            cases.push(wire);
        }
    }
    for (pointer, value) in [
        ("/version", json!(1)),
        ("/origin_slot", json!("1")),
        ("/origin_signature", json!(b58(&[1; 64]))),
        ("/genesis", json!(b58(&[0; 32]))),
        ("/program", json!(b58(&[2; 32]))),
        ("/abi_digest", json!(hex(&[2; 32]))),
        ("/proof/public_genesis/native_codec", json!("clone-json/v1")),
        ("/proof/public_genesis/sha256", json!(hex(&[0; 32]))),
        ("/proof/expected/program_data", json!(b58(&[2; 32]))),
        ("/proof/expected/config", json!(b58(&[2; 32]))),
        ("/proof/expected/referral_vault", json!(b58(&[2; 32]))),
        ("/proof/expected/elf_digest", json!(hex(&[0; 32]))),
        ("/proof/expected/elf_byte_length", json!("63")),
        (
            "/proof/archive/source_contract_digest",
            json!(hex(&[0; 32])),
        ),
        (
            "/proof/archive/runtime_semantics_digest",
            json!(hex(&[0; 32])),
        ),
        ("/proof/archive/census_digest", json!(hex(&[0; 32]))),
        ("/proof/archive/pinned_slot", json!("2")),
        (
            "/proof/archive/bootstrap/deploy/signature",
            json!(b58(&[2; 63])),
        ),
        (
            "/proof/archive/bootstrap/deploy/blockhash",
            json!("not-canonical"),
        ),
        (
            "/proof/archive/bootstrap/deploy/transaction_ordinal",
            json!("4294967296"),
        ),
        (
            "/proof/archive/bootstrap/deploy/outer_index",
            json!("65536"),
        ),
        ("/proof/archive/bootstrap/deploy/inner_ordinal", json!("0")),
    ] {
        let mut wire = original.clone();
        *wire.pointer_mut(pointer).unwrap() = value;
        cases.push(wire);
    }
    for (index, wire) in cases.iter().enumerate() {
        assert!(
            files.parse_wire(wire).is_err(),
            "external malformed case {index}"
        );
    }
}

#[test]
fn external_manifest_digest_binds_source_runtime_native_profile_and_all_locators() {
    let cfg = GenesisConfig::default();
    let files = PublicFiles::new(&cfg);
    let original = external_wire(&files, &cfg);
    let digest = manifest_digest(&files.parse_wire(&original).unwrap());
    let mut changes = vec![
        (
            "/proof/archive/source_contract_digest",
            json!(hex(&[35; 32])),
        ),
        (
            "/proof/archive/runtime_semantics_digest",
            json!(hex(&[35; 32])),
        ),
        ("/proof/archive/census_digest", json!(hex(&[35; 32]))),
        ("/proof/archive/pinned_slot", json!("41")),
        ("/proof/archive/pinned_blockhash", json!(b58(&[35; 32]))),
        (
            "/proof/public_genesis/path",
            json!(files.dir.join("relocated.public-genesis.bin")),
        ),
        ("/proof/public_genesis/sha256", json!(hex(&[35; 32]))),
        (
            "/proof/public_genesis/byte_length",
            json!((files.artifact.byte_length + 1).to_string()),
        ),
        ("/proof/expected/elf_digest", json!(hex(&[35; 32]))),
        ("/proof/expected/elf_byte_length", json!("129")),
        ("/proof/expected/upgrade_authority", json!(b58(&[35; 32]))),
        ("/proof/archive/bootstrap/buffer", json!(b58(&[35; 32]))),
        (
            "/proof/archive/bootstrap/mint_authority",
            json!(b58(&[35; 32])),
        ),
    ];
    for locator in [
        "program_create",
        "deploy",
        "mint_create",
        "mint_initialize",
        "mint_revoke",
        "config_initialize",
    ] {
        let pointer = format!("/proof/archive/bootstrap/{locator}/blockhash");
        let mut wire = original.clone();
        *wire.pointer_mut(&pointer).unwrap() = json!(b58(&[35; 32]));
        // Paired create/deploy and create/initialize describe one transaction.
        if locator == "program_create" || locator == "deploy" {
            wire["proof"]["archive"]["bootstrap"]["program_create"]["blockhash"] =
                json!(b58(&[35; 32]));
            wire["proof"]["archive"]["bootstrap"]["deploy"]["blockhash"] = json!(b58(&[35; 32]));
        }
        if locator == "mint_create" || locator == "mint_initialize" {
            wire["proof"]["archive"]["bootstrap"]["mint_create"]["blockhash"] =
                json!(b58(&[35; 32]));
            wire["proof"]["archive"]["bootstrap"]["mint_initialize"]["blockhash"] =
                json!(b58(&[35; 32]));
        }
        assert_ne!(
            digest,
            manifest_digest(&files.parse_wire(&wire).unwrap()),
            "locator {locator}"
        );
    }
    changes.push((
        "/proof/archive/bootstrap/mint_issuance/0/blockhash",
        json!(b58(&[35; 32])),
    ));
    for (pointer, value) in changes {
        let mut wire = original.clone();
        *wire.pointer_mut(pointer).unwrap() = value;
        assert_ne!(
            digest,
            manifest_digest(&files.parse_wire(&wire).unwrap()),
            "binding {pointer}"
        );
    }
    for role in ["admin", "creator", "resolver", "pauser", "treasury"] {
        let mut wire = original.clone();
        for group in [
            "expected/roles",
            "archive/bootstrap/initial_config",
            "archive/bootstrap/final_config",
        ] {
            *wire.pointer_mut(&format!("/proof/{group}/{role}")).unwrap() = json!(b58(&[35; 32]));
        }
        assert_ne!(
            digest,
            manifest_digest(&files.parse_wire(&wire).unwrap()),
            "role {role}"
        );
    }
    let mut wire = original.clone();
    let mut roles = wire["proof"]["expected"]["roles"].clone();
    roles["admin"] = json!(b58(&[35; 32]));
    wire["proof"]["expected"]["roles"] = roles.clone();
    wire["proof"]["archive"]["bootstrap"]["final_config"] = roles.clone();
    wire["proof"]["archive"]["bootstrap"]["config_transitions"] = json!([{
        "locator":{"signature":b58(&[25;64]),"slot":"4","blockhash":b58(&[30;32]),
            "transaction_ordinal":"0","outer_index":"0","inner_ordinal":null},"post_config":roles}]);
    let transition_digest = manifest_digest(&files.parse_wire(&wire).unwrap());
    assert_ne!(digest, transition_digest);
    wire["proof"]["archive"]["bootstrap"]["config_transitions"][0]["locator"]["outer_index"] =
        json!("1");
    assert_ne!(
        transition_digest,
        manifest_digest(&files.parse_wire(&wire).unwrap())
    );
}

fn account(data: Vec<u8>, executable: bool) -> Value {
    json!({"owner":LOADER,"lamports":1,"executable":executable,"rentEpoch":0,
        "data":[STANDARD.encode(data),"base64"]})
}
#[derive(Clone)]
struct Bank {
    genesis: [u8; 32],
    elf: Vec<u8>,
    programdata_slot: u64,
    slot: u64,
    demo_accounts: std::collections::BTreeMap<String, Value>,
}
impl Bank {
    fn coherent(cfg: &GenesisConfig) -> Self {
        Self {
            genesis: cfg.hash().to_bytes(),
            elf: elf(),
            programdata_slot: 0,
            slot: 41,
            demo_accounts: std::collections::BTreeMap::new(),
        }
    }
    fn result(&self, query: &Value) -> Value {
        match query["method"].as_str().unwrap() {
            "getGenesisHash" => json!(b58(&self.genesis)),
            "getMultipleAccounts" => {
                let values: Vec<Value> = query["params"][0]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|key| {
                        if key == &json!(b58(&program())) {
                            account(
                                [2u32.to_le_bytes().as_slice(), &programdata()].concat(),
                                true,
                            )
                        } else if key == &json!(b58(&programdata())) {
                            let mut bytes = vec![0; 45];
                            bytes[..4].copy_from_slice(&3u32.to_le_bytes());
                            bytes[4..12].copy_from_slice(&self.programdata_slot.to_le_bytes());
                            bytes.extend(&self.elf);
                            account(bytes, false)
                        } else {
                            self.demo_accounts
                                .get(key.as_str().unwrap())
                                .cloned()
                                .unwrap_or(Value::Null)
                        }
                    })
                    .collect();
                json!({"context":{"slot":self.slot},"value":values})
            }
            "getProgramAccounts" => {
                let rows: Vec<_> = self
                    .demo_accounts
                    .iter()
                    .filter(|(_, account)| account["owner"] == market_client::ID.to_string())
                    .map(|(key, account)| json!({"pubkey":key,"account":account}))
                    .collect();
                json!({"context":{"slot":self.slot},"value":rows})
            }
            "getSlot" => json!(self.slot),
            "getFirstAvailableBlock" => json!(0),
            "getSignaturesForAddress" => json!([]),
            _ => panic!("unexpected synthetic RPC method"),
        }
    }
}
struct PublicRpc {
    rpc: LoopbackRpc,
    bank: Arc<Mutex<Bank>>,
    calls: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl PublicRpc {
    fn new(bank: Bank) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let bank = Arc::new(Mutex::new(bank));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (remote, observed, shutdown) = (bank.clone(), calls.clone(), stop.clone());
        let worker = thread::spawn(move || {
            while !shutdown.load(Ordering::Relaxed) {
                let (mut stream, _) = match listener.accept() {
                    Ok(value) => value,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    Err(e) => panic!("synthetic listener: {e}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .unwrap();
                let mut bytes = Vec::new();
                let mut buffer = [0; 1024];
                let query: Value = loop {
                    let n = stream.read(&mut buffer).unwrap();
                    assert_ne!(n, 0);
                    bytes.extend(&buffer[..n]);
                    assert!(bytes.len() <= 32768);
                    if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        let headers = std::str::from_utf8(&bytes[..end]).unwrap();
                        let len: usize = headers
                            .lines()
                            .find_map(|line| {
                                let (name, value) = line.split_once(':')?;
                                name.eq_ignore_ascii_case("content-length")
                                    .then(|| value.trim().parse().unwrap())
                            })
                            .unwrap();
                        if bytes.len() >= end + 4 + len {
                            break serde_json::from_slice(&bytes[end + 4..end + 4 + len]).unwrap();
                        }
                    }
                };
                observed
                    .lock()
                    .unwrap()
                    .push(query["method"].as_str().unwrap().to_owned());
                let result = remote.lock().unwrap().result(&query);
                let body = json!({"jsonrpc":"2.0","id":query["id"],"result":result}).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            }
        });
        Self {
            rpc: LoopbackRpc::new(&url, RpcLimits::default()).unwrap(),
            bank,
            calls,
            stop,
            worker: Some(worker),
        }
    }
    fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}
impl Drop for PublicRpc {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.worker.take().unwrap().join().unwrap();
    }
}

mod local_demo_runner {
    use super::*;
    use anchor_lang::{
        solana_program::{clock::Clock, program_pack::Pack},
        AccountSerialize,
    };
    use anchor_spl::token::spl_token::state::{Account, AccountState, Mint};
    use solana_signer::Signer;
    use std::{
        io::{BufRead, BufReader},
        net::TcpStream,
        process::{Child, Command, Stdio},
        sync::mpsc,
        time::Instant,
    };

    fn row(owner: Pubkey, bytes: Vec<u8>) -> Value {
        json!({"owner":owner.to_string(),"lamports":1,"executable":false,"rentEpoch":0,
            "space":bytes.len(),"data":[STANDARD.encode(bytes),"base64"]})
    }
    struct DemoFixture {
        files: PublicFiles,
        rpc: PublicRpc,
        profile: Value,
        wallet: solana_keypair::Keypair,
    }
    impl DemoFixture {
        fn new() -> Self {
            let cfg = genesis();
            let files = PublicFiles::new(&cfg);
            let wallet = solana_keypair::Keypair::new();
            let admin = wallet.pubkey();
            let mut bank = Bank::coherent(&cfg);
            let (config, bump) = Pubkey::find_program_address(&[b"config"], &market_client::ID);
            let (vault, vault_bump) =
                Pubkey::find_program_address(&[b"ref_vault"], &market_client::ID);
            let mut config_bytes = Vec::new();
            market_client::state::Config {
                version: 1,
                bump,
                seq: 1,
                admin,
                creator_authority: admin,
                resolver_authority: admin,
                pauser_authority: admin,
                usdc_mint: Pubkey::new_from_array([9; 32]),
                referral_vault: vault,
                referral_vault_bump: vault_bump,
                treasury_destination: admin,
                ..Default::default()
            }
            .try_serialize(&mut config_bytes)
            .unwrap();
            bank.demo_accounts
                .insert(config.to_string(), row(market_client::ID, config_bytes));
            let mut mint_bytes = vec![0; Mint::LEN];
            Mint::pack(
                Mint {
                    supply: 1_000_000_000,
                    decimals: 6,
                    is_initialized: true,
                    ..Default::default()
                },
                &mut mint_bytes,
            )
            .unwrap();
            bank.demo_accounts
                .insert(b58(&[9; 32]), row(anchor_spl::token::ID, mint_bytes));
            let mut vault_bytes = vec![0; Account::LEN];
            Account::pack(
                Account {
                    mint: Pubkey::new_from_array([9; 32]),
                    owner: config,
                    state: AccountState::Initialized,
                    ..Default::default()
                },
                &mut vault_bytes,
            )
            .unwrap();
            bank.demo_accounts
                .insert(vault.to_string(), row(anchor_spl::token::ID, vault_bytes));
            bank.demo_accounts.insert(
                "SysvarC1ock11111111111111111111111111111111".into(),
                row(
                    "Sysvar1111111111111111111111111111111111111"
                        .parse()
                        .unwrap(),
                    bincode::serialize(&Clock {
                        slot: bank.slot,
                        unix_timestamp: 1_700_000_100,
                        ..Default::default()
                    })
                    .unwrap(),
                ),
            );
            let rpc = PublicRpc::new(bank);
            let profile = json!({"schema":"fp005-local-demo-profile-v1","mode":"local-rehearsal",
                "endpoint":rpc.rpc.endpoint(),"genesis":b58(&cfg.hash().to_bytes()),"program":b58(&program()),
                "config":config.to_string(),"program_data":b58(&programdata()),"mint":b58(&[9;32]),
                "referral_vault":vault.to_string(),"upgrade_authority":null,"elf_digest":hex(&hash(&elf())),
                "elf_byte_length":elf().len().to_string(),"abi_digest":hex(&run::abi_digest()),
                "genesis_artifact_digest":hex(&files.artifact.raw_sha256),
                "roles":{"admin":admin.to_string(),"creator":admin.to_string(),"resolver":admin.to_string(),"pauser":admin.to_string(),"treasury":admin.to_string()}});
            fs::write(
                files.dir.join("public.origin.json"),
                files.wire(&cfg).to_string(),
            )
            .unwrap();
            fs::write(
                files.dir.join("public.demo-profile.json"),
                profile.to_string(),
            )
            .unwrap();
            fs::write(
                files.dir.join("catalog.json"),
                include_bytes!("../../../research/fp005/catalog.json"),
            )
            .unwrap();
            fs::create_dir(files.dir.join("reconstructions")).unwrap();
            fs::write(
                files
                    .dir
                    .join("reconstructions/england-argentina-2026.json"),
                include_bytes!(
                    "../../../research/fp005/reconstructions/england-argentina-2026.json"
                ),
            )
            .unwrap();
            Self {
                files,
                rpc,
                profile,
                wallet,
            }
        }
        fn base(&self, verb: &str) -> Command {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_flashpoint-keeper"));
            cmd.args(["index", verb, "--rpc-url", &self.rpc.rpc.endpoint(), "--db"])
                .arg(self.files.dir.join("demo.sqlite"))
                .arg("--origin-manifest")
                .arg(self.files.dir.join("public.origin.json"));
            if verb == "serve" {
                cmd.args(["--bind", "127.0.0.1:0", "--poll-ms", "50"]);
            }
            cmd
        }
        fn demo_options(&self, cmd: &mut Command) {
            cmd.arg("--demo-profile")
                .arg(self.files.dir.join("public.demo-profile.json"))
                .arg("--replay-catalog")
                .arg(self.files.dir.join("catalog.json"))
                .args(["--admission-window-slots", "50"]);
        }
        fn command(&self) -> Command {
            let mut cmd = self.base("serve");
            cmd.args(["--web-origin", "http://127.0.0.1:4173"]);
            self.demo_options(&mut cmd);
            cmd
        }
        fn refuse(&self, cmd: Command, expected: &str) {
            let out = ChildOwner::new(cmd).output();
            assert!(!out.status.success(), "invalid demo configuration admitted");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains(expected),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                !self.files.dir.join("demo.sqlite").exists(),
                "refusal precedes DB mutation"
            );
            assert!(out.stdout.is_empty(), "refusal precedes listener readiness");
        }
    }
    struct ChildOwner {
        child: Child,
        lines: mpsc::Receiver<String>,
        reader: Option<JoinHandle<()>>,
    }
    impl ChildOwner {
        fn new(mut cmd: Command) -> Self {
            let mut child = cmd
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let stdout = child.stdout.take().unwrap();
            let (tx, lines) = mpsc::channel();
            let reader = thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    if tx.send(line.unwrap()).is_err() {
                        break;
                    }
                }
            });
            Self {
                child,
                lines,
                reader: Some(reader),
            }
        }
        fn ready(&mut self) -> String {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                match self
                    .lines
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                {
                    Ok(line) => {
                        let value: Value = serde_json::from_str(&line).unwrap();
                        if value["kind"] == "indexer_api_ready" {
                            return value["address"].as_str().unwrap().into();
                        }
                    }
                    Err(_) => {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        let mut stderr = String::new();
                        self.child
                            .stderr
                            .take()
                            .unwrap()
                            .read_to_string(&mut stderr)
                            .unwrap();
                        panic!("demo listener did not start: {stderr}");
                    }
                }
            }
        }
        fn wait(&mut self) -> std::process::ExitStatus {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    return status;
                }
                assert!(Instant::now() < deadline, "bounded child exit");
                thread::sleep(Duration::from_millis(5));
            }
        }
        fn stop(&mut self) {
            self.child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(b"stop\n")
                .unwrap();
            assert!(self.wait().success());
        }
        fn output(mut self) -> std::process::Output {
            let status = self.wait();
            self.reader.take().unwrap().join().unwrap();
            let stdout = self
                .lines
                .try_iter()
                .map(|line| line + "\n")
                .collect::<String>()
                .into_bytes();
            let mut stderr = Vec::new();
            self.child
                .stderr
                .take()
                .unwrap()
                .read_to_end(&mut stderr)
                .unwrap();
            std::process::Output {
                status,
                stdout,
                stderr,
            }
        }
    }
    impl Drop for ChildOwner {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            if let Some(reader) = self.reader.take() {
                let _ = reader.join();
            }
        }
    }
    fn http(
        address: &str,
        method: &str,
        path: &str,
        body: Option<&Value>,
        token: Option<&str>,
    ) -> (u16, Value) {
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let body = body.map(Value::to_string).unwrap_or_default();
        write!(stream, "{method} {path} HTTP/1.1\r\nHost: {address}\r\n").unwrap();
        if let Some(token) = token {
            write!(stream, "Authorization: Bearer {token}\r\n").unwrap();
        }
        if method == "POST" {
            write!(
                stream,
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            )
            .unwrap();
        }
        write!(stream, "\r\n{body}").unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        (
            raw.split(' ').nth(1).unwrap().parse().unwrap(),
            serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap_or(Value::Null),
        )
    }
    #[test]
    fn explicit_local_demo_serves_catalog_and_authenticated_run_on_same_store() {
        let fixture = DemoFixture::new();
        let mut child = ChildOwner::new(fixture.command());
        let address = child.ready();
        let (status, catalog) = http(&address, "GET", "/v1/demo/catalog", None, None);
        assert_eq!(status, 200);
        assert_eq!(catalog["items"][0]["match_id"], "england-argentina-2026");
        let start = json!({"match_id":"england-argentina-2026","source_digest":catalog["items"][0]["source_digest"],"run_id":"1","request_id":"cli-start","expected_cursor":"0","consent_version":1});
        assert_eq!(
            http(&address, "POST", "/v1/demo/runs", Some(&start), None).0,
            401
        );
        let (_, challenge) = http(
            &address,
            "POST",
            "/v1/auth/challenge",
            Some(&json!({"wallet":fixture.wallet.pubkey().to_string()})),
            None,
        );
        let message = challenge["message"].as_str().unwrap().as_bytes();
        let (_, grant) = http(
            &address,
            "POST",
            "/v1/auth/verify",
            Some(
                &json!({"challenge_id":challenge["challenge_id"],"account":fixture.wallet.pubkey().to_string(),"signed_message":STANDARD.encode(message),"signature":STANDARD.encode(fixture.wallet.sign_message(message).as_ref()),"signature_type":"ed25519"}),
            ),
            None,
        );
        let token = grant["token"].as_str().unwrap();
        let (status, run) = http(&address, "POST", "/v1/demo/runs", Some(&start), Some(token));
        assert_eq!(status, 200, "{run}");
        assert_eq!(run["label"], "reconstruction");
        assert_eq!(run["genesis"], fixture.profile["genesis"]);
        assert_eq!(run["operator_wallet"], fixture.profile["roles"]["admin"]);
        assert_eq!(http(&address, "GET", "/v1/demo/runs/1", None, None).0, 200);
        assert_eq!(
            http(&address, "GET", "/health", None, None).1["coverage"]["complete"],
            false,
            "a Config census without its receipt remains incomplete"
        );
        child.stop();
        let store =
            flashpoint_keeper::store::Store::open(fixture.files.dir.join("demo.sqlite")).unwrap();
        assert!(store.demo_run(1).unwrap().is_some());
        assert_eq!(
            store.index_snapshot().unwrap().binding.unwrap().genesis,
            fixture.rpc.bank.lock().unwrap().genesis
        );
    }
    #[test]
    fn demo_option_matrix_refuses_before_rpc_or_db() {
        let fixture = DemoFixture::new();
        for verb in ["run", "rebuild"] {
            let mut cmd = fixture.base(verb);
            fixture.demo_options(&mut cmd);
            fixture.refuse(cmd, "Arguments");
        }
        let mut cmd = fixture.base("serve");
        fixture.demo_options(&mut cmd);
        fixture.refuse(cmd, "Arguments");
        for flag in [
            "--demo-profile",
            "--replay-catalog",
            "--admission-window-slots",
        ] {
            let mut cmd = fixture.base("serve");
            cmd.args(["--web-origin", "http://127.0.0.1:4173", flag, "missing"]);
            fixture.refuse(cmd, "Arguments");
        }
        for window in ["0", "01", "-1", "18446744073709551616"] {
            let mut cmd = fixture.base("serve");
            cmd.args(["--web-origin", "http://127.0.0.1:4173"])
                .arg("--demo-profile")
                .arg(fixture.files.dir.join("public.demo-profile.json"))
                .arg("--replay-catalog")
                .arg(fixture.files.dir.join("catalog.json"))
                .args(["--admission-window-slots", window]);
            fixture.refuse(cmd, "Arguments");
        }
        assert_eq!(fixture.rpc.count(), 0);
    }
    #[test]
    fn demo_profile_and_artifact_changes_refuse_before_store_or_listener() {
        let fixture = DemoFixture::new();
        for (pointer, value) in [
            ("/genesis", json!(b58(&[2; 32]))),
            ("/mint", json!(b58(&[2; 32]))),
            ("/elf_digest", json!(hex(&[2; 32]))),
            ("/abi_digest", json!(hex(&[2; 32]))),
            ("/genesis_artifact_digest", json!(hex(&[2; 32]))),
            ("/endpoint", json!("https://api.devnet.solana.com")),
            ("/upgrade_authority", json!(b58(&[2; 32]))),
            ("/mode", json!("devnet")),
        ] {
            let mut profile = fixture.profile.clone();
            *profile.pointer_mut(pointer).unwrap() = value;
            fs::write(
                fixture.files.dir.join("public.demo-profile.json"),
                profile.to_string(),
            )
            .unwrap();
            fixture.refuse(fixture.command(), "Admission");
        }
        fs::write(
            fixture.files.dir.join("public.demo-profile.json"),
            fixture.profile.to_string(),
        )
        .unwrap();
        let mut wire: Value = serde_json::from_slice(
            &fs::read(fixture.files.dir.join("public.origin.json")).unwrap(),
        )
        .unwrap();
        wire["proof"]["kind"] = json!("external_unknown");
        wire["proof"] = json!({"kind":"external_unknown"});
        fs::write(
            fixture.files.dir.join("public.origin.json"),
            wire.to_string(),
        )
        .unwrap();
        fixture.refuse(fixture.command(), "Origin");
        assert_eq!(
            fixture.rpc.count(),
            0,
            "local declarations fail before current RPC"
        );
    }

    #[test]
    fn demo_profile_is_closed_required_option_and_bounded_nofollow_public_file() {
        use std::os::unix::fs::symlink;
        let fixture = DemoFixture::new();
        let path = fixture.files.dir.join("public.demo-profile.json");
        let mut unknown = fixture.profile.clone();
        unknown["admitted"] = json!(true);
        let mut missing = fixture.profile.clone();
        missing.as_object_mut().unwrap().remove("upgrade_authority");
        let mut roles = fixture.profile.clone();
        roles["roles"]["signing_key"] = json!("inert synthetic field");
        for value in [unknown, missing, roles] {
            fs::write(&path, value.to_string()).unwrap();
            fixture.refuse(fixture.command(), "PublicManifest");
        }
        fs::write(&path, vec![b' '; 65_537]).unwrap();
        fixture.refuse(fixture.command(), "PublicManifest");
        fs::remove_file(&path).unwrap();
        fixture.refuse(fixture.command(), "PublicManifest");
        let public_target = fixture.files.dir.join("other.demo-profile.json");
        fs::write(&public_target, fixture.profile.to_string()).unwrap();
        symlink(&public_target, &path).unwrap();
        fixture.refuse(fixture.command(), "PublicManifest");
        assert_eq!(fixture.rpc.count(), 0);
    }

    #[test]
    fn demo_current_bank_roles_and_supply_are_native_admission_before_store() {
        for field in ["roles", "mint"] {
            let fixture = DemoFixture::new();
            if field == "roles" {
                let mut expected = fixture.profile.clone();
                expected["roles"]["admin"] = json!(b58(&[42; 32]));
                fs::write(
                    fixture.files.dir.join("public.demo-profile.json"),
                    expected.to_string(),
                )
                .unwrap();
            } else {
                let mut bank = fixture.rpc.bank.lock().unwrap();
                let account = bank.demo_accounts.get_mut(&b58(&[9; 32])).unwrap();
                let mut data = STANDARD
                    .decode(account["data"][0].as_str().unwrap())
                    .unwrap();
                data[36..44].copy_from_slice(&999_000_000u64.to_le_bytes());
                account["data"][0] = json!(STANDARD.encode(data));
            }
            fixture.refuse(fixture.command(), "Admission");
            assert!(fixture.rpc.count() > 0);
        }
    }

    #[test]
    fn demo_catalog_manifest_and_genesis_file_are_reopened_before_current_rpc() {
        for failure in ["catalog", "manifest", "artifact", "artifact_length"] {
            let fixture = DemoFixture::new();
            match failure {
                "catalog" => fs::write(
                    fixture.files.dir.join("catalog.json"),
                    b"{\"schema\":\"fp005-public-catalog-v1\",\"items\":[],\"admitted\":true}",
                )
                .unwrap(),
                "manifest" => fs::write(
                    fixture
                        .files
                        .dir
                        .join("reconstructions/england-argentina-2026.json"),
                    b"{}",
                )
                .unwrap(),
                "artifact" => {
                    let mut bytes = fs::read(&fixture.files.artifact.path).unwrap();
                    bytes[0] ^= 1;
                    fs::write(&fixture.files.artifact.path, bytes).unwrap();
                }
                "artifact_length" => {
                    let path = fixture.files.dir.join("public.origin.json");
                    let mut wire: Value =
                        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                    wire["proof"]["public_genesis"]["byte_length"] =
                        json!((fixture.files.artifact.byte_length + 1).to_string());
                    fs::write(path, wire.to_string()).unwrap();
                }
                _ => unreachable!(),
            }
            fixture.refuse(
                fixture.command(),
                if failure.starts_with("artifact") {
                    "Origin"
                } else {
                    "PublicManifest"
                },
            );
            assert_eq!(fixture.rpc.count(), 0);
        }
    }

    #[test]
    fn plain_indexer_serve_does_not_enable_demo_implicitly() {
        let fixture = DemoFixture::new();
        let mut cmd = fixture.base("serve");
        cmd.args(["--web-origin", "http://127.0.0.1:4173"]);
        let mut child = ChildOwner::new(cmd);
        let address = child.ready();
        assert_eq!(http(&address, "GET", "/v1/demo/catalog", None, None).0, 503);
        assert_eq!(http(&address, "GET", "/health", None, None).0, 200);
        child.stop();
    }
}

// Configured-local identity controls use the existing synthetic native genesis
// owner. They never read a host fixture or claim caller DTOs are Store authority.
struct ConfiguredOriginFixture {
    files: PublicFiles,
    manifest: OriginManifest,
    current_profile: flashpoint_keeper::reconcile::LocalRehearsalProfile,
    chain: ([u8; 32], [u8; 32]),
    index: flashpoint_keeper::indexer::store::IndexBinding,
}
impl ConfiguredOriginFixture {
    fn new(cfg: &GenesisConfig) -> Self {
        use flashpoint_keeper::reconcile::{
            DemoProfileBindings, ExpectedRoles, LocalRehearsalProfile,
            LocalRehearsalProfileBindings,
        };
        let files = PublicFiles::new(cfg);
        let mut permissions = fs::metadata(&files.artifact.path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&files.artifact.path, permissions).unwrap();
        let manifest = files.manifest(cfg);
        let origin = read_verified_local_genesis(&manifest).unwrap();
        let current_profile = LocalRehearsalProfile::new(
            "http://127.0.0.1:8899/",
            LocalRehearsalProfileBindings {
                accounts: DemoProfileBindings {
                    genesis: cfg.hash().to_bytes(),
                    program: program(),
                    config: Pubkey::find_program_address(&[b"config"], &market_client::ID).0.to_bytes(),
                    program_data: programdata(),
                    mint: [9; 32],
                    referral_vault: Pubkey::find_program_address(&[b"ref_vault"], &market_client::ID).0.to_bytes(),
                    // The existing genesis() fixture encodes native None authority.
                    upgrade_authority: None,
                    elf_digest: hash(&elf()),
                    elf_byte_length: 128,
                    abi_digest: run::abi_digest(),
                    roles: ExpectedRoles {
                        admin: [10; 32], creator: [11; 32], resolver: [12; 32],
                        pauser: [13; 32], usdc_mint: [9; 32], rent_refund_to: [14; 32],
                    },
                },
                genesis_artifact_digest: files.artifact.raw_sha256,
            },
            &origin,
        ).unwrap();
        let index = flashpoint_keeper::indexer::store::IndexBinding {
            genesis: manifest.genesis,
            program: manifest.program,
            abi_digest: manifest.abi_digest,
            manifest_digest: manifest_digest(&manifest),
        };
        Self { files, chain: (manifest.genesis, manifest.program), manifest, current_profile, index }
    }
    fn read(&self) -> Result<flashpoint_keeper::indexer::origin_artifact::VerifiedPublicGenesis, OriginProbeError> {
        read_verified_local_genesis_for_profile(
            &self.files.artifact, &self.manifest, &self.current_profile,
            Some(self.chain), Some(&self.index),
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ConfiguredState {
    bytes: Option<Vec<u8>>,
    file_identity: Option<(u64, u64, u64, u64, u32, i64, i64, i64, i64)>,
    manifest: OriginManifest,
    profile_digest: [u8; 32],
    chain: ([u8; 32], [u8; 32]),
    index: flashpoint_keeper::indexer::store::IndexBinding,
}
#[cfg(unix)]
fn configured_state(fixture: &ConfiguredOriginFixture) -> ConfiguredState {
    use std::os::unix::fs::MetadataExt;
    let file_identity = fs::symlink_metadata(&fixture.files.artifact.path).ok().map(|m| {
        (m.dev(), m.ino(), m.nlink(), m.len(), m.mode(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec())
    });
    ConfiguredState {
        bytes: fs::read(&fixture.files.artifact.path).ok(), file_identity,
        manifest: fixture.manifest.clone(), profile_digest: fixture.current_profile.digest(),
        chain: fixture.chain, index: fixture.index.clone(),
    }
}
#[cfg(unix)]
fn configured_refusal(
    fixture: &ConfiguredOriginFixture,
    attempt: impl FnOnce() -> Result<flashpoint_keeper::indexer::origin_artifact::VerifiedPublicGenesis, OriginProbeError>,
) {
    let before = configured_state(fixture);
    assert!(attempt().is_err(), "identity mismatch must refuse");
    assert_eq!(before, configured_state(fixture), "refusal is read-only");
}

#[test]
#[cfg(unix)]
fn configured_local_native_profile_round_trip_is_read_only() {
    let fixture = ConfiguredOriginFixture::new(&genesis());
    let before = configured_state(&fixture);
    let origin = fixture.read().expect("same selected bytes, native profile and chain/index identity");
    assert_eq!(origin.genesis(), fixture.manifest.genesis);
    assert_eq!(origin.artifact_digest(), fixture.files.artifact.raw_sha256);
    assert_eq!(origin.upgradeable_preload().unwrap().upgrade_authority(), None);
    assert_eq!(before, configured_state(&fixture));
}

#[test]
#[cfg(unix)]
fn configured_local_selected_relocation_refuses_even_with_same_manifest_digest() {
    let fixture = ConfiguredOriginFixture::new(&genesis());
    let manifest = fixture.manifest.clone();
    let mut relocated = manifest.clone();
    let OriginProof::ControlledLocalGenesisArtifact { public_genesis, .. } = &mut relocated.proof else { unreachable!() };
    // Only this newly generated synthetic fixture is copied; selected historical
    // public artifact inputs are never copied, changed or discovered by tests.
    public_genesis.path = fixture.files.dir.join("relocated.public-genesis.bin");
    fs::copy(&fixture.files.artifact.path, &public_genesis.path).unwrap();
    assert_eq!(manifest_digest(&manifest), manifest_digest(&relocated));
    assert!(read_verified_local_genesis(&relocated).is_ok(), "native byte proof alone permits relocation");
    configured_refusal(&fixture, || read_verified_local_genesis_for_profile(
        &fixture.files.artifact, &relocated, &fixture.current_profile,
        Some(fixture.chain), Some(&fixture.index),
    ));
}

#[test]
#[cfg(unix)]
fn configured_local_selected_digest_length_and_missing_artifact_refuse() {
    let fixture = ConfiguredOriginFixture::new(&genesis());
    let mut selections = Vec::new();
    for case in 0..6 {
        let mut selected = fixture.files.artifact.clone();
        match case {
            0 => selected.raw_sha256[0] ^= 1,
            1 => selected.byte_length += 1,
            2 => selected.byte_length = 0,
            3 => selected.byte_length = 4 * 1024 * 1024 + 1,
            4 => selected.path = PathBuf::from("public-genesis.bin"),
            _ => selected.path = fixture.files.dir.join(".private.public-genesis.bin"),
        }
        selections.push(selected);
    }
    for selected in selections {
        configured_refusal(&fixture, || read_verified_local_genesis_for_profile(
            &selected, &fixture.manifest, &fixture.current_profile,
            Some(fixture.chain), Some(&fixture.index),
        ));
    }
    // Matching caller declarations still cannot bypass the native raw digest
    // and exact-length proof. Keep the original admitted profile unchanged.
    for case in 0..2 {
        let mut selected = fixture.files.artifact.clone();
        if case == 0 { selected.raw_sha256[0] ^= 1; }
        else { selected.byte_length += 1; }
        let mut manifest = fixture.manifest.clone();
        let OriginProof::ControlledLocalGenesisArtifact { public_genesis, .. } = &mut manifest.proof else { unreachable!() };
        *public_genesis = selected.clone();
        let mut index = fixture.index.clone();
        index.manifest_digest = manifest_digest(&manifest);
        configured_refusal(&fixture, || read_verified_local_genesis_for_profile(
            &selected, &manifest, &fixture.current_profile,
            Some(fixture.chain), Some(&index),
        ));
    }
    fs::remove_file(&fixture.files.artifact.path).unwrap();
    configured_refusal(&fixture, || fixture.read());
}

#[test]
#[cfg(unix)]
fn configured_local_manifest_scalars_and_missing_declaration_refuse() {
    let fixture = ConfiguredOriginFixture::new(&genesis());
    for case in 0..10 {
        let mut manifest = fixture.manifest.clone();
        match case {
            0 => manifest.version = 2,
            1 => manifest.origin_slot = 1,
            2 => manifest.origin_signature = Some([3; 64]),
            3 => manifest.usdc_mint[0] ^= 1,
            4 => manifest.abi_digest[0] ^= 1,
            5 => manifest.proof = OriginProof::ExternalUnknown,
            6 => manifest.proof = OriginProof::ControlledLocalGenesis {
                elf_digest: hash(&elf()), genesis_config_digest: manifest.genesis,
                initial_census_digest: initial_census_digest(),
            },
            _ => {
                let OriginProof::ControlledLocalGenesisArtifact {
                    elf_digest, genesis_config_digest, initial_census_digest, ..
                } = &mut manifest.proof else { unreachable!() };
                match case {
                    7 => *elf_digest = [0; 32],
                    8 => genesis_config_digest[0] ^= 1,
                    _ => initial_census_digest[0] ^= 1,
                }
            }
        }
        let mut index = fixture.index.clone();
        index.manifest_digest = manifest_digest(&manifest);
        configured_refusal(&fixture, || read_verified_local_genesis_for_profile(
            &fixture.files.artifact, &manifest, &fixture.current_profile,
            Some(fixture.chain), Some(&index),
        ));
    }
}

#[test]
#[cfg(unix)]
fn configured_local_profile_and_chain_index_mismatches_refuse() {
    let fixture = ConfiguredOriginFixture::new(&genesis());
    for chain in [None, Some(([9; 32], fixture.chain.1)), Some((fixture.chain.0, [8; 32]))] {
        configured_refusal(&fixture, || read_verified_local_genesis_for_profile(
            &fixture.files.artifact, &fixture.manifest, &fixture.current_profile,
            chain, Some(&fixture.index),
        ));
    }
    configured_refusal(&fixture, || read_verified_local_genesis_for_profile(
        &fixture.files.artifact, &fixture.manifest, &fixture.current_profile,
        Some(fixture.chain), None,
    ));
    for case in 0..4 {
        let mut index = fixture.index.clone();
        match case { 0 => index.genesis[0] ^= 1, 1 => index.program[0] ^= 1,
            2 => index.abi_digest[0] ^= 1, _ => index.manifest_digest[0] ^= 1 }
        configured_refusal(&fixture, || read_verified_local_genesis_for_profile(
            &fixture.files.artifact, &fixture.manifest, &fixture.current_profile,
            Some(fixture.chain), Some(&index),
        ));
    }
    let mut other_cfg = genesis();
    other_cfg.creation_time += 1;
    let other = ConfiguredOriginFixture::new(&other_cfg);
    configured_refusal(&fixture, || read_verified_local_genesis_for_profile(
        &fixture.files.artifact, &fixture.manifest, &other.current_profile,
        Some(fixture.chain), Some(&fixture.index),
    ));
    let origin = read_verified_local_genesis(&fixture.manifest).unwrap();
    let mut expected = flashpoint_keeper::reconcile::LocalRehearsalProfileBindings {
        accounts: fixture.current_profile.bindings().clone(),
        genesis_artifact_digest: fixture.current_profile.genesis_artifact_digest(),
    };
    expected.accounts.mint = [8; 32];
    expected.accounts.roles.usdc_mint = [8; 32];
    let other_mint = flashpoint_keeper::reconcile::LocalRehearsalProfile::new(
        fixture.current_profile.endpoint(), expected, &origin,
    ).unwrap();
    configured_refusal(&fixture, || read_verified_local_genesis_for_profile(
        &fixture.files.artifact, &fixture.manifest, &other_mint,
        Some(fixture.chain), Some(&fixture.index),
    ));
}

#[test]
#[cfg(unix)]
fn configured_local_native_profile_rejects_invalid_endpoint_authority_and_elf() {
    use flashpoint_keeper::reconcile::{LocalRehearsalProfile, LocalRehearsalProfileBindings};
    let fixture = ConfiguredOriginFixture::new(&genesis());
    let origin = read_verified_local_genesis(&fixture.manifest).unwrap();
    let expected = LocalRehearsalProfileBindings {
        accounts: fixture.current_profile.bindings().clone(),
        genesis_artifact_digest: fixture.current_profile.genesis_artifact_digest(),
    };
    let before = configured_state(&fixture);
    for endpoint in ["https://api.devnet.solana.com", "http://example.com:8899/"] {
        assert!(LocalRehearsalProfile::new(endpoint, expected.clone(), &origin).is_err());
    }
    for case in 0..6 {
        let mut wrong = expected.clone();
        match case {
            0 => wrong.accounts.upgrade_authority = Some([15; 32]),
            1 => wrong.accounts.elf_digest[0] ^= 1,
            2 => wrong.accounts.elf_byte_length += 1,
            3 => wrong.genesis_artifact_digest[0] ^= 1,
            4 => wrong.accounts.program_data[0] ^= 1,
            _ => wrong.accounts.abi_digest[0] ^= 1,
        }
        assert!(LocalRehearsalProfile::new(fixture.current_profile.endpoint(), wrong, &origin).is_err());
    }
    assert_eq!(before, configured_state(&fixture));
}

#[test]
#[cfg(unix)]
fn configured_local_full_profile_digest_binds_original_endpoint_and_roles() {
    use flashpoint_keeper::reconcile::{LocalRehearsalProfile, LocalRehearsalProfileBindings};
    let fixture = ConfiguredOriginFixture::new(&genesis());
    let origin = fixture.read().unwrap();
    let expected = LocalRehearsalProfileBindings {
        accounts: fixture.current_profile.bindings().clone(),
        genesis_artifact_digest: fixture.current_profile.genesis_artifact_digest(),
    };
    let before = configured_state(&fixture);
    let same = LocalRehearsalProfile::new(fixture.current_profile.endpoint(), expected.clone(), &origin).unwrap();
    assert_eq!(same.digest(), fixture.current_profile.digest());
    let other_endpoint = LocalRehearsalProfile::new("http://127.0.0.1:8898/", expected.clone(), &origin).unwrap();
    assert_ne!(other_endpoint.digest(), fixture.current_profile.digest());
    let mut other_roles = expected;
    other_roles.accounts.roles.resolver[0] ^= 1;
    let other_roles = LocalRehearsalProfile::new(fixture.current_profile.endpoint(), other_roles, &origin).unwrap();
    assert_ne!(other_roles.digest(), fixture.current_profile.digest());
    // Digest binding is not independent endpoint/role provenance. The consumer
    // must supply the original current native profile, not a replacement DTO.
    assert_eq!(before, configured_state(&fixture));
}

#[test]
fn public_artifact_proves_genesis_while_current_rpc_bank_is_later() {
    let cfg = genesis();
    let files = PublicFiles::new(&cfg);
    let rpc = PublicRpc::new(Bank::coherent(&cfg));
    let manifest = files.parse_wire(&files.wire(&cfg)).unwrap();
    assert_eq!(manifest, files.manifest(&cfg));
    let proof = probe_local_origin(&manifest, &rpc.rpc, None)
        .unwrap()
        .unwrap();
    assert_eq!(proof.slot, 0);
    assert_eq!(proof.genesis, cfg.hash().to_bytes());
    assert_eq!(proof.initial_census_digest, initial_census_digest());
    assert_eq!(rpc.count(), 3);
    assert!(!rpc
        .calls
        .lock()
        .unwrap()
        .iter()
        .any(|m| m == "getProgramAccounts"));
    assert_eq!(
        probe_local_origin(&manifest, &rpc.rpc, Some(&proof)).unwrap(),
        Some(proof)
    );
}

#[test]
fn legacy_rpc_origin_keeps_strict_context_zero_requirement() {
    let cfg = genesis();
    let files = PublicFiles::new(&cfg);
    let rpc = PublicRpc::new(Bank::coherent(&cfg));
    let mut manifest = files.manifest(&cfg);
    manifest.proof = OriginProof::ControlledLocalGenesis {
        elf_digest: hash(&elf()),
        genesis_config_digest: cfg.hash().to_bytes(),
        initial_census_digest: initial_census_digest(),
    };
    assert_eq!(probe_local_origin(&manifest, &rpc.rpc, None).unwrap(), None);
    assert!(rpc
        .calls
        .lock()
        .unwrap()
        .iter()
        .any(|m| m == "getProgramAccounts"));
}

#[test]
fn missing_modified_digest_and_length_refuse_before_rpc() {
    let cfg = genesis();
    let files = PublicFiles::new(&cfg);
    let rpc = PublicRpc::new(Bank::coherent(&cfg));
    for case in 0..4 {
        let mut manifest = files.manifest(&cfg);
        if let OriginProof::ControlledLocalGenesisArtifact { public_genesis, .. } =
            &mut manifest.proof
        {
            match case {
                0 => public_genesis.raw_sha256[0] ^= 1,
                1 => public_genesis.byte_length += 1,
                2 => public_genesis.path = files.dir.join("missing.public-genesis.bin"),
                _ => public_genesis.byte_length = 0,
            }
        }
        assert!(
            probe_local_origin(&manifest, &rpc.rpc, None).is_err(),
            "case {case}"
        );
        assert_eq!(rpc.count(), 0);
    }
}

#[test]
fn manifest_public_artifact_is_closed_and_canonical_before_open() {
    let cfg = genesis();
    let files = PublicFiles::new(&cfg);
    let mut cases = Vec::new();
    for length in [
        json!(0),
        json!("0"),
        json!("01"),
        json!("+1"),
        json!("1.0"),
        json!("4194305"),
        json!("18446744073709551616"),
    ] {
        let mut wire = files.wire(&cfg);
        wire["proof"]["public_genesis"]["byte_length"] = length;
        cases.push(wire);
    }
    for path in [
        "relative.public-genesis.bin".to_owned(),
        files.dir.join("keypair.json").display().to_string(),
        files.dir.join(".public-genesis.bin").display().to_string(),
        files
            .dir
            .join("../public-genesis.bin")
            .display()
            .to_string(),
    ] {
        let mut wire = files.wire(&cfg);
        wire["proof"]["public_genesis"]["path"] = json!(path);
        cases.push(wire);
    }
    let mut wire = files.wire(&cfg);
    wire["proof"]["public_genesis"]["schema"] = json!("other/v1");
    cases.push(wire);
    let mut wire = files.wire(&cfg);
    wire["proof"]["public_genesis"]["secret"] = json!("unused synthetic");
    cases.push(wire);
    let mut wire = files.wire(&cfg);
    wire["proof"]["public_genesis"]["sha256"] =
        json!(hex(&files.artifact.raw_sha256).to_uppercase());
    cases.push(wire);
    for (index, wire) in cases.iter().enumerate() {
        assert!(files.parse_wire(wire).is_err(), "case {index}");
    }
    fs::remove_file(&files.artifact.path).unwrap();
    assert!(
        files.parse_wire(&files.wire(&cfg)).is_ok(),
        "declaration parsing must not open the artifact"
    );
}

#[cfg(unix)]
#[test]
fn final_symlink_hardlink_and_nonregular_artifact_refuse_before_rpc() {
    use std::os::unix::fs::symlink;
    let cfg = genesis();
    let files = PublicFiles::new(&cfg);
    let rpc = PublicRpc::new(Bank::coherent(&cfg));
    let manifest = files.manifest(&cfg);
    let original = files.dir.join("original.public-genesis.bin");
    fs::rename(&files.artifact.path, &original).unwrap();
    symlink(&original, &files.artifact.path).unwrap();
    assert!(probe_local_origin(&manifest, &rpc.rpc, None).is_err());
    fs::remove_file(&files.artifact.path).unwrap();
    fs::hard_link(&original, &files.artifact.path).unwrap();
    assert!(probe_local_origin(&manifest, &rpc.rpc, None).is_err());
    fs::remove_file(&files.artifact.path).unwrap();
    fs::create_dir(&files.artifact.path).unwrap();
    assert!(probe_local_origin(&manifest, &rpc.rpc, None).is_err());
    assert_eq!(rpc.count(), 0);
}

#[cfg(unix)]
#[test]
fn symlink_parent_and_private_basename_cannot_supply_proof() {
    use std::os::unix::fs::symlink;
    let cfg = genesis();
    let files = PublicFiles::new(&cfg);
    let rpc = PublicRpc::new(Bank::coherent(&cfg));
    let alias = files.dir.join("alias");
    symlink(&files.dir, &alias).unwrap();
    for path in [
        alias.join("public-genesis.bin"),
        files.dir.join("wallet.json"),
    ] {
        let mut manifest = files.manifest(&cfg);
        if let OriginProof::ControlledLocalGenesisArtifact { public_genesis, .. } =
            &mut manifest.proof
        {
            public_genesis.path = path;
        }
        assert!(probe_local_origin(&manifest, &rpc.rpc, None).is_err());
        assert_eq!(rpc.count(), 0);
    }
}

#[test]
fn persisted_witness_never_bypasses_reopening_and_verifying_artifact() {
    let cfg = genesis();
    let files = PublicFiles::new(&cfg);
    let rpc = PublicRpc::new(Bank::coherent(&cfg));
    let manifest = files.manifest(&cfg);
    let witness = probe_local_origin(&manifest, &rpc.rpc, None)
        .unwrap()
        .unwrap();
    let mut bytes = bincode::serialize(&cfg).unwrap();
    bytes[0] ^= 1;
    fs::write(&files.artifact.path, bytes).unwrap();
    let count = rpc.count();
    assert!(probe_local_origin(&manifest, &rpc.rpc, Some(&witness)).is_err());
    assert_eq!(rpc.count(), count);
    fs::remove_file(&files.artifact.path).unwrap();
    assert!(probe_local_origin(&manifest, &rpc.rpc, Some(&witness)).is_err());
}

#[test]
fn current_genesis_elf_and_nonzero_programdata_slot_still_refuse_after_restart() {
    let cfg = genesis();
    let files = PublicFiles::new(&cfg);
    let rpc = PublicRpc::new(Bank::coherent(&cfg));
    let manifest = files.manifest(&cfg);
    let witness = probe_local_origin(&manifest, &rpc.rpc, None)
        .unwrap()
        .unwrap();
    for case in 0..3 {
        let mut bank = Bank::coherent(&cfg);
        match case {
            0 => bank.genesis[0] ^= 1,
            1 => bank.elf[127] ^= 1,
            _ => bank.programdata_slot = 1,
        }
        *rpc.bank.lock().unwrap() = bank;
        assert!(
            probe_local_origin(&manifest, &rpc.rpc, Some(&witness)).is_err(),
            "case {case}"
        );
    }
}

#[test]
fn config_without_preload_or_with_initial_owned_account_is_not_a_proof() {
    for case in 0..2 {
        let mut cfg = genesis();
        if case == 0 {
            cfg.accounts.clear();
        } else {
            let account = cfg
                .accounts
                .entry(b58(&[7; 32]).parse().unwrap())
                .or_default();
            account.owner = b58(&program()).parse().unwrap();
            account.lamports = 1;
        }
        let files = PublicFiles::new(&cfg);
        let rpc = PublicRpc::new(Bank::coherent(&cfg));
        assert!(probe_local_origin(&files.manifest(&cfg), &rpc.rpc, None).is_err());
        assert_eq!(rpc.count(), 0);
    }
}

#[test]
fn declaration_digest_binds_artifact_bytes_and_length_but_not_relocation() {
    let cfg = genesis();
    let files = PublicFiles::new(&cfg);
    let original = files.manifest(&cfg);
    let mut relocated = original.clone();
    if let OriginProof::ControlledLocalGenesisArtifact { public_genesis, .. } = &mut relocated.proof
    {
        public_genesis.path = files.dir.join("relocated.public-genesis.bin");
        fs::copy(&files.artifact.path, &public_genesis.path).unwrap();
    }
    assert_eq!(manifest_digest(&original), manifest_digest(&relocated));
    let rpc = PublicRpc::new(Bank::coherent(&cfg));
    assert!(probe_local_origin(&relocated, &rpc.rpc, None)
        .unwrap()
        .is_some());
    for case in 0..2 {
        let mut changed = original.clone();
        if let OriginProof::ControlledLocalGenesisArtifact { public_genesis, .. } =
            &mut changed.proof
        {
            if case == 0 {
                public_genesis.raw_sha256[0] ^= 1;
            } else {
                public_genesis.byte_length += 1;
            }
        }
        assert_ne!(manifest_digest(&original), manifest_digest(&changed));
    }
}

#[test]
fn artifact_witness_does_not_weaken_full_prefix_census_and_sequence_controls() {
    let cfg = genesis();
    let files = PublicFiles::new(&cfg);
    let rpc = PublicRpc::new(Bank::coherent(&cfg));
    let manifest = files.manifest(&cfg);
    let witness = probe_local_origin(&manifest, &rpc.rpc, None)
        .unwrap()
        .unwrap();
    let evidence = PrefixEvidence {
        genesis: manifest.genesis,
        program: manifest.program,
        abi_digest: manifest.abi_digest,
        local_elf_digest: Some(hash(&elf())),
        origin_witness: Some(witness),
        census_slot: 41,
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
    };
    assert_eq!(evaluate_prefix(&manifest, &evidence), Ok(41));
    for case in 0..7 {
        let mut input = evidence.clone();
        match case {
            0 => {
                input.events.remove(0);
            }
            1 => input.scan_endpoint = false,
            2 => input.census_complete = false,
            3 => input.unresolved_slots.push(40),
            4 => input.blockers.push(HistoryBlocker::Pruned),
            5 => input.census_targets.push(CensusTarget {
                stream: StreamKey::Market([8; 32]),
                sequence: 1,
            }),
            _ => input.origin_witness.as_mut().unwrap().slot = 1,
        };
        assert!(evaluate_prefix(&manifest, &input).is_err(), "case {case}");
    }
}

#[test]
fn unknown_origin_stays_incomplete_and_rejects_persisted_witness() {
    let cfg = genesis();
    let files = PublicFiles::new(&cfg);
    let rpc = PublicRpc::new(Bank::coherent(&cfg));
    let mut manifest = files.manifest(&cfg);
    let witness = probe_local_origin(&manifest, &rpc.rpc, None)
        .unwrap()
        .unwrap();
    manifest.proof = OriginProof::ExternalUnknown;
    assert_eq!(probe_local_origin(&manifest, &rpc.rpc, None).unwrap(), None);
    assert_eq!(
        probe_local_origin(&manifest, &rpc.rpc, Some(&witness)),
        Err(OriginProbeError::Binding)
    );
}

#[test]
fn external_native_artifact_uses_existing_nofollow_reader_and_absence_owner() {
    let mut cfg = GenesisConfig::default();
    cfg.creation_time = 1700000000;
    cfg.ticks_per_slot = 4;
    cfg.poh_config.hashes_per_tick = None;
    let public = PublicFiles::new(&cfg);
    let verified =
        verify_external_origin_artifact(&public.artifact, cfg.hash().to_bytes(), program())
            .unwrap();
    assert_eq!(verified.genesis(), cfg.hash().to_bytes());
    assert_eq!(verified.artifact_digest(), public.artifact.raw_sha256);
    assert!(verify_external_origin_artifact(&public.artifact, [0; 32], program()).is_err());
    assert!(verify_external_origin_artifact(
        &PublicFiles::new(&genesis()).artifact,
        genesis().hash().to_bytes(),
        program()
    )
    .is_err());
    let mut drift = public.artifact.clone();
    drift.raw_sha256 = [0; 32];
    assert!(verify_external_origin_artifact(&drift, cfg.hash().to_bytes(), program()).is_err());
    #[cfg(unix)]
    {
        let alias = public.dir.join("alias.public-genesis.bin");
        std::os::unix::fs::symlink(&public.artifact.path, &alias).unwrap();
        let mut declaration = public.artifact.clone();
        declaration.path = alias;
        assert!(
            verify_external_origin_artifact(&declaration, cfg.hash().to_bytes(), program())
                .is_err()
        );
    }
}

fn canonical_external_wire(files: &PublicFiles, cfg: &GenesisConfig) -> Value {
    let mut wire = external_wire(files, cfg);
    let manifest = files.parse_wire(&wire).unwrap();
    let OriginProof::ExternalArchiveGenesis { declaration: d, profile, .. } =
        &manifest.proof else { panic!("external fixture"); };
    let source = SourceContractBodyV1::supported(d);
    let runtime = RuntimeSemanticsBodyV1::supported(d, profile.elf_digest);
    wire["version"] = json!(3);
    wire["proof"]["archive"]["source_contract_body"] = serde_json::to_value(&source).unwrap();
    wire["proof"]["archive"]["runtime_semantics_body"] = serde_json::to_value(&runtime).unwrap();
    wire["proof"]["archive"]["source_contract_digest"] = json!(hex(&source.digest().unwrap()));
    wire["proof"]["archive"]["runtime_semantics_digest"] = json!(hex(&runtime.digest().unwrap()));
    wire
}

#[test]
fn canonical_external_manifest_accepts_bodies_as_declaration_only() {
    let cfg = GenesisConfig::default();
    let files = PublicFiles::new(&cfg);
    let wire = canonical_external_wire(&files, &cfg);
    let manifest = files.parse_wire(&wire).unwrap();
    assert_eq!(manifest.version, 3);
    let rpc = PublicRpc::new(Bank::coherent(&cfg));
    assert_eq!(probe_local_origin(&manifest, &rpc.rpc, None).unwrap(), None);
    assert!(rpc.calls.lock().unwrap().is_empty());
    fs::remove_file(&files.artifact.path).unwrap();
    assert!(files.parse_wire(&wire).is_ok(), "declaration parse never opens native genesis");
}

#[test]
fn canonical_external_manifest_refuses_arbitrary_digest_and_new_hash_policy_drift() {
    let cfg = GenesisConfig::default();
    let files = PublicFiles::new(&cfg);
    let original = canonical_external_wire(&files, &cfg);
    for field in ["source_contract_digest", "runtime_semantics_digest"] {
        let mut wire = original.clone();
        wire["proof"]["archive"][field] = json!(hex(&[45; 32]));
        assert!(files.parse_wire(&wire).is_err(), "{field}");
    }
    let mut wire = original.clone();
    let mut body: SourceContractBodyV1 = serde_json::from_value(
        wire["proof"]["archive"]["source_contract_body"].clone()).unwrap();
    body.rewards = false;
    wire["proof"]["archive"]["source_contract_digest"] = json!(hex(&body.digest().unwrap()));
    wire["proof"]["archive"]["source_contract_body"] = serde_json::to_value(body).unwrap();
    assert!(files.parse_wire(&wire).is_err(), "correct new hash cannot select weaker source policy");
    let mut wire = original;
    let mut body: RuntimeSemanticsBodyV1 = serde_json::from_value(
        wire["proof"]["archive"]["runtime_semantics_body"].clone()).unwrap();
    body.genesis_source_pins.agave_revision = "caller-selected".into();
    wire["proof"]["archive"]["runtime_semantics_digest"] = json!(hex(&body.digest().unwrap()));
    wire["proof"]["archive"]["runtime_semantics_body"] = serde_json::to_value(body).unwrap();
    assert!(files.parse_wire(&wire).is_err(), "correct new hash cannot select different runtime pins");
}

#[test]
fn canonical_external_manifest_refuses_unknown_duplicate_null_and_mixed_body_fields() {
    let cfg = GenesisConfig::default();
    let files = PublicFiles::new(&cfg);
    let original = canonical_external_wire(&files, &cfg);
    for pointer in ["/proof/archive/source_contract_body", "/proof/archive/runtime_semantics_body",
        "/proof/archive/runtime_semantics_body/genesis_source_pins",
        "/proof/archive/runtime_semantics_body/decoder_dependencies"] {
        let mut wire = original.clone();
        wire.pointer_mut(pointer).unwrap().as_object_mut().unwrap()
            .insert("complete".into(), json!(true));
        assert!(files.parse_wire(&wire).is_err(), "unknown {pointer}");
    }
    for field in ["source_contract_body", "runtime_semantics_body"] {
        let mut wire = original.clone();
        wire["proof"]["archive"].as_object_mut().unwrap().remove(field);
        assert!(files.parse_wire(&wire).is_err(), "missing {field}");
        wire["proof"]["archive"][field] = Value::Null;
        assert!(files.parse_wire(&wire).is_err(), "null {field}");
    }
    let mut mixed = original.clone();
    mixed["version"] = json!(2);
    assert!(files.parse_wire(&mixed).is_err(), "v2 cannot carry bodies");
    let mut legacy = external_wire(&files, &cfg);
    assert!(files.parse_wire(&legacy).is_ok());
    legacy["proof"]["archive"]["source_contract_body"] = Value::Null;
    assert!(files.parse_wire(&legacy).is_err(), "legacy accepts absence, not explicit null");
    let raw = serde_json::to_string(&original).unwrap();
    for (needle, repeated) in [
        ("\"rewards\":true", "\"rewards\":true,\"rewards\":true"),
        ("\"agave_revision\":\"v3.1.14\"", "\"agave_revision\":\"v3.1.14\",\"agave_revision\":\"v3.1.14\""),
    ] {
        assert_eq!(raw.matches(needle).count(), 1);
        let path = files.dir.join("duplicate.origin.json");
        fs::write(&path, raw.replacen(needle, repeated, 1)).unwrap();
        assert!(run::read_manifest(&path).is_err(), "duplicate {needle}");
    }
}
