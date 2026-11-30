use anchor_lang::{AccountSerialize, AnchorSerialize, Discriminator};
use base64::{engine::general_purpose::STANDARD, Engine};
use flashpoint_keeper::rpc::{Commitment, LoopbackRpc, RpcError, RpcLimits, SignaturePageConfig};
use market_client::{
    events::{ConfigChanged, GlobalEnvelope},
    state::{self, Config},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

fn abi() -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"flashpoint-index-abi-v1");
    digest.update(include_bytes!("../../../programs/market/src/events.rs"));
    digest.update(include_bytes!("../../../programs/market/src/state.rs"));
    digest.finalize().into()
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn b58(bytes: &[u8]) -> String {
    bs58::encode(bytes).into_string()
}
#[cfg(unix)]
#[test]
fn manifest_reader_preserves_legacy_schema_and_nofollow_file_bounds() {
    use flashpoint_keeper::indexer::{history::OriginProof, run::read_manifest};
    use std::os::unix::fs::symlink;
    static NEXT_MANIFEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().canonicalize().unwrap().join(format!(
        "fp005-manifest-{}-{}",
        std::process::id(),
        NEXT_MANIFEST.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("public.origin.json");
    let wire = json!({"version":1,"genesis":b58(&[8;32]),"program":market_client::ID.to_string(),
        "usdc_mint":b58(&[5;32]),"abi_digest":hex(&abi()),"origin_slot":0,"origin_signature":null,
        "proof":{"kind":"external_unknown"}});
    std::fs::write(&path, serde_json::to_vec(&wire).unwrap()).unwrap();
    let manifest = read_manifest(&path).unwrap();
    assert_eq!(manifest.version, 1);
    assert_eq!(manifest.origin_slot, 0);
    assert_eq!(manifest.proof, OriginProof::ExternalUnknown);
    let mut changed = wire.clone();
    changed["origin_slot"] = json!("0");
    std::fs::write(&path, serde_json::to_vec(&changed).unwrap()).unwrap();
    assert!(
        read_manifest(&path).is_err(),
        "legacy slot remains a JSON integer"
    );
    std::fs::write(&path, serde_json::to_vec(&wire).unwrap()).unwrap();
    let hardlink = dir.join("hard.origin.json");
    std::fs::hard_link(&path, &hardlink).unwrap();
    assert!(read_manifest(&path).is_err());
    std::fs::remove_file(&hardlink).unwrap();
    let link = dir.join("link.origin.json");
    symlink(&path, &link).unwrap();
    assert!(read_manifest(&link).is_err());
    let parent = dir.join("linked-parent");
    symlink(&dir, &parent).unwrap();
    assert!(read_manifest(&parent.join("public.origin.json")).is_err());
    std::fs::write(&path, vec![b' '; 65537]).unwrap();
    assert!(
        read_manifest(&path).is_err(),
        "manifest is bounded at 64 KiB"
    );
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(
        read_manifest(&path).is_err(),
        "directories cannot become manifest input"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
fn config_row(seq: u64) -> Value {
    let (key, bump) = anchor_lang::prelude::Pubkey::find_program_address(
        &[state::seeds::CONFIG],
        &market_client::ID,
    );
    let (vault, vault_bump) = anchor_lang::prelude::Pubkey::find_program_address(
        &[state::seeds::REFERRAL_VAULT],
        &market_client::ID,
    );
    let c = Config {
        version: 1,
        bump,
        seq,
        usdc_mint: [5; 32].into(),
        referral_vault: vault,
        referral_vault_bump: vault_bump,
        ..Config::default()
    };
    let mut data = Vec::new();
    c.try_serialize(&mut data).unwrap();
    json!({"pubkey":key.to_string(),"account":{"owner":market_client::ID.to_string(),"data":[STANDARD.encode(&data),"base64"],"executable":false,"lamports":1,"rentEpoch":0,"space":data.len()}})
}
fn synthetic_elf() -> Vec<u8> {
    let mut elf = vec![0; 64];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    elf
}
fn referral_vault_row() -> Value {
    use anchor_lang::solana_program::program_pack::Pack;
    use anchor_spl::token::spl_token::state::{Account, AccountState};
    let config = anchor_lang::prelude::Pubkey::find_program_address(
        &[state::seeds::CONFIG],
        &market_client::ID,
    )
    .0;
    let token = Account {
        mint: [5; 32].into(),
        owner: config,
        state: AccountState::Initialized,
        ..Account::default()
    };
    let mut data = vec![0; Account::LEN];
    Account::pack(token, &mut data).unwrap();
    json!({"owner":anchor_spl::token::ID.to_string(),"data":[STANDARD.encode(&data),"base64"],"executable":false,"lamports":1,"rentEpoch":0,"space":data.len()})
}
fn program_row<T: AccountSerialize>(key: anchor_lang::prelude::Pubkey, value: &T) -> Value {
    let mut data = Vec::new();
    value.try_serialize(&mut data).unwrap();
    json!({"pubkey":key.to_string(),"account":{"owner":market_client::ID.to_string(),"data":[STANDARD.encode(&data),"base64"],"executable":false,"lamports":1,"rentEpoch":0,"space":data.len()}})
}
fn new_market_row() -> Value {
    use anchor_lang::prelude::Pubkey;
    let market_id = market_client::market_id(0, 0, 0, 0, &[0; 32], &[0; 32]);
    let (key, bump) =
        Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &market_client::ID);
    let vault_bump =
        Pubkey::find_program_address(&[state::seeds::VAULT, key.as_ref()], &market_client::ID).1;
    let mut market = state::Market {
        version: 1,
        bump,
        vault_bump,
        market_id,
        status: state::status::VOID,
        void_reason: state::void_reason::WINNER_NO_SHARES,
        event_seq: 3,
        lifecycle_seq: 2,
        k: 2,
        alpha_q64: state::ALPHA_Q64,
        ..state::Market::default()
    };
    for outcome in &mut market.outcomes {
        outcome.p = state::P0_Q64;
    }
    program_row(key, &market)
}
fn ledger_row(n: u8) -> Value {
    use anchor_lang::prelude::Pubkey;
    let referrer = Pubkey::new_from_array([n; 32]);
    let (key, bump) = Pubkey::find_program_address(
        &[state::seeds::REFERRER_LEDGER, referrer.as_ref()],
        &market_client::ID,
    );
    program_row(
        key,
        &state::ReferrerLedger {
            version: 1,
            bump,
            referrer,
            ..state::ReferrerLedger::default()
        },
    )
}
fn receipt_at(n: u8, slot: u64) -> Value {
    let subject = anchor_lang::prelude::Pubkey::find_program_address(
        &[state::seeds::CONFIG],
        &market_client::ID,
    )
    .0;
    let authority = anchor_lang::prelude::Pubkey::find_program_address(
        &[b"__event_authority"],
        &market_client::ID,
    )
    .0;
    let event = ConfigChanged {
        envelope: GlobalEnvelope {
            schema_version: 1,
            subject,
            subject_seq: u64::from(n),
            slot,
            unix_ts: 123,
        },
    };
    let mut wire = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
    wire.extend_from_slice(ConfigChanged::DISCRIMINATOR);
    event.serialize(&mut wire).unwrap();
    json!({"version":"legacy","slot":slot,"blockTime":123,"transaction":{"signatures":[b58(&[n;64])],"message":{"header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":2},"accountKeys":[b58(&[3;32]),market_client::ID.to_string(),authority.to_string()],"recentBlockhash":b58(&[4;32]),"instructions":[{"programIdIndex":1,"accounts":[2],"data":""}]}},"meta":{"err":null,"fee":5000,"rewards":[],"innerInstructions":[{"index":0,"instructions":[{"programIdIndex":1,"accounts":[2],"data":b58(&wire),"stackHeight":2}]}]}})
}
struct PublicFixture {
    dir: PathBuf,
    url: String,
    head: Arc<Mutex<u8>>,
    mode: Arc<Mutex<String>>,
    requests: Arc<Mutex<Vec<Value>>>,
    stop: Arc<AtomicBool>,
    task: Option<thread::JoinHandle<()>>,
}
impl PublicFixture {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "fp004-runner-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("public.origin.json"),json!({"version":1,"genesis":b58(&[8;32]),"program":market_client::ID.to_string(),"usdc_mint":b58(&[5;32]),"abi_digest":hex(&abi()),"origin_slot":0,"origin_signature":null,"proof":{"kind":"external_unknown"}}).to_string()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let head = Arc::new(Mutex::new(1u8));
        let remote = Arc::clone(&head);
        let mode = Arc::new(Mutex::new(String::new()));
        let remote_mode = Arc::clone(&mode);
        let stop = Arc::new(AtomicBool::new(false));
        let halt = Arc::clone(&stop);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let request_log = Arc::clone(&requests);
        let task = thread::spawn(move || {
            let mut origin_census_read = false;
            let mut current_bank = 0u64;
            while !halt.load(Ordering::Relaxed) {
                let (mut stream, _) = match listener.accept() {
                    Ok(v) => v,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    Err(e) => panic!("{e}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let q = request(&mut stream);
                request_log.lock().unwrap().push(q.clone());
                let n = *remote.lock().unwrap();
                let mut mode = remote_mode.lock().unwrap();
                let fork_slot = match mode.as_str() {
                    "fork1" => Some(42u64),
                    "fork2" => Some(43),
                    "fork_final" => Some(44),
                    _ => None,
                };
                let confirmed = q["params"][1]["commitment"] == "confirmed"
                    || q["params"][0]["commitment"] == "confirmed";
                if q["method"] == "getSignaturesForAddress" && *mode == "rpc_once" {
                    *mode = String::new();
                    let body = json!({"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"synthetic unavailable"}}).to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .unwrap();
                    continue;
                }
                let result = match q["method"].as_str().unwrap() {
                    "getGenesisHash" => json!(b58(&[if *mode == "genesis" { 9 } else { 8 }; 32])),
                    "getSlot" => json!(current_bank.max(fork_slot.map_or(
                        41 + u64::from(n),
                        |slot| {
                            if confirmed || *mode == "fork_final" {
                                slot
                            } else {
                                41
                            }
                        }
                    ))),
                    "getFirstAvailableBlock" => json!(0),
                    "getProgramAccounts" => {
                        if mode.starts_with("bank") && !origin_census_read {
                            origin_census_read = true;
                            json!({"context":{"slot":0},"value":[]})
                        } else {
                            let slot = q["params"][1]["minContextSlot"]
                                .as_u64()
                                .unwrap()
                                .max(fork_slot.unwrap_or(41 + u64::from(n)))
                                .max(current_bank);
                            let mut rows = vec![config_row(u64::from(n))];
                            if *mode == "bank_membership" && current_bank > 0 {
                                rows.push(new_market_row());
                            }
                            if *mode == "bank_cap" {
                                rows.extend((10..109).map(ledger_row));
                            }
                            if *mode == "bank_empty" {
                                rows.clear();
                            }
                            json!({"context":{"slot":slot},"value":rows})
                        }
                    }
                    "getMultipleAccounts" => {
                        let keys = q["params"][0].as_array().unwrap();
                        if keys.len() == 1 && keys[0] == market_client::ID.to_string() {
                            let data = synthetic_elf();
                            json!({"context":{"slot":0},"value":[{"owner":"BPFLoader2111111111111111111111111111111111","data":[STANDARD.encode(&data),"base64"],"executable":true,"lamports":1,"rentEpoch":0,"space":data.len()}]})
                        } else {
                            let config = config_row(u64::from(n));
                            let mut values: Vec<_> = keys
                                .iter()
                                .map(|key| {
                                    if *key == config["pubkey"] {
                                        config["account"].clone()
                                    } else {
                                        referral_vault_row()
                                    }
                                })
                                .collect();
                            let slot = current_bank.max(
                                fork_slot.unwrap_or(41 + u64::from(n))
                                    + u64::from(mode.starts_with("bank")),
                            );
                            current_bank = slot;
                            if *mode == "bank_null" {
                                values[0] = Value::Null;
                            }
                            if *mode == "bank_owner" {
                                values[0]["owner"] = json!(b58(&[9; 32]));
                            }
                            if *mode == "bank_pda" {
                                let index = keys
                                    .iter()
                                    .position(|key| *key == config["pubkey"])
                                    .unwrap();
                                let mut data = STANDARD
                                    .decode(config["account"]["data"][0].as_str().unwrap())
                                    .unwrap();
                                data[9] ^= 1; // Config bump, with its canonical requested key unchanged.
                                values[index]["data"][0] = json!(STANDARD.encode(data));
                            }
                            json!({"context":{"slot":slot},"value":values})
                        }
                    }
                    "getSignaturesForAddress" => {
                        let before = q["params"][1]["before"].as_str();
                        if let Some(slot) = fork_slot {
                            if before.is_some() || (!confirmed && *mode != "fork_final") {
                                json!([])
                            } else {
                                json!([{ "signature": b58(&[1;64]), "slot":slot, "err":null,"blockTime":123,"confirmationStatus":if confirmed {"confirmed"}else{"finalized"} }])
                            }
                        } else {
                            let rows:Vec<_>=(1..=n).rev().filter(|i|before.is_none_or(|b| b58(&[*i;64])!=b) && before.is_none_or(|b| bs58::decode(b).into_vec().unwrap()[0]>*i)).map(|i|json!({"signature":b58(&[i;64]),"slot":41+u64::from(i),"err":null,"blockTime":123,"confirmationStatus":"finalized"})).collect();
                            json!(rows)
                        }
                    }
                    "getTransaction" => {
                        let i = bs58::decode(q["params"][0].as_str().unwrap())
                            .into_vec()
                            .unwrap()[0];
                        if *mode == "null"
                            || *mode == "bank_unresolved_finalized"
                            || (*mode == "bank_unresolved_confirmed" && confirmed)
                        {
                            Value::Null
                        } else {
                            let mut tx = receipt_at(i, fork_slot.unwrap_or(41 + u64::from(i)));
                            if *mode == "transaction_slot" {
                                tx["slot"] = json!(99);
                            }
                            tx
                        }
                    }
                    "getBlock" => {
                        let i = u8::try_from(q["params"][0].as_u64().unwrap() - 41).unwrap();
                        let mut tx = receipt_at(
                            if fork_slot.is_some() { 1 } else { i },
                            fork_slot.unwrap_or(41 + u64::from(i)),
                        );
                        tx.as_object_mut().unwrap().remove("slot");
                        tx.as_object_mut().unwrap().remove("blockTime");
                        if *mode == "block_body" {
                            tx["meta"]["innerInstructions"] = json!([]);
                        }
                        // getTransaction includes rewards; getBlock suppresses them when disabled.
                        if (*mode == "endpoint_rewards" && q["params"][1]["rewards"] != true)
                            || *mode == "block_rewards"
                        {
                            tx["meta"]["rewards"] = Value::Null;
                        }
                        if *mode == "block_fee" {
                            tx["meta"]["fee"] = json!(5001);
                        }
                        let time = if *mode == "block_time" { 124 } else { 123 };
                        json!({"blockhash":b58(&[i+10;32]),"previousBlockhash":b58(&[i+9;32]),"parentSlot":40+u64::from(i),"blockTime":time,"transactions":[tx]})
                    }
                    "getSignatureStatuses" => {
                        json!({"context":{"slot":fork_slot.unwrap_or(41+u64::from(n))},"value":q["params"][0].as_array().unwrap().iter().map(|_|json!({"slot":fork_slot.unwrap_or(41+u64::from(n)),"confirmations":null,"confirmationStatus":if fork_slot.is_some() && *mode != "fork_final" {"confirmed"} else {"finalized"},"err":null})).collect::<Vec<_>>()})
                    }
                    _ => panic!("unexpected RPC method"),
                };
                let body = json!({"jsonrpc":"2.0","id":1,"result":result}).to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
            }
        });
        Self {
            dir,
            url,
            head,
            mode,
            requests,
            stop,
            task: Some(task),
        }
    }
    fn controlled_origin(&self) {
        std::fs::write(self.dir.join("public.origin.json"), json!({"version":1,"genesis":b58(&[8;32]),"program":market_client::ID.to_string(),"usdc_mint":b58(&[5;32]),"abi_digest":hex(&abi()),"origin_slot":0,"origin_signature":null,"proof":{"kind":"controlled_local_genesis","elf_digest":hex(&Sha256::digest(synthetic_elf())),"genesis_config_digest":hex(&[8;32]),"initial_census_digest":hex(&flashpoint_keeper::indexer::history::initial_census_digest())}}).to_string()).unwrap();
    }
    fn command(&self, verb: &str, ticks: Option<&str>) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_flashpoint-keeper"));
        cmd.args(["index", verb, "--rpc-url", &self.url, "--db"])
            .arg(self.dir.join("index.db"))
            .arg("--origin-manifest")
            .arg(self.dir.join("public.origin.json"));
        if let Some(t) = ticks {
            cmd.args(["--ticks", t]);
        }
        if verb == "run" {
            cmd.args(["--poll-ms", "10"]);
        }
        cmd
    }
    fn cli(&self, verb: &str, ticks: Option<&str>) -> std::process::Output {
        ManagedChild::new(self.command(verb, ticks)).output()
    }
    fn continuous(&self) -> ManagedChild {
        ManagedChild::new(self.command("run", None))
    }
}
impl Drop for PublicFixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let server = self.task.take().unwrap().join();
        let cleanup = std::fs::remove_dir_all(&self.dir);
        if !thread::panicking() {
            server.expect("synthetic RPC server failed");
            cleanup.unwrap();
        }
    }
}

// Every subprocess has an OS-level kill/wait owner even when an assertion panics.
struct ManagedChild {
    child: Child,
    lines: mpsc::Receiver<String>,
    reader: Option<thread::JoinHandle<()>>,
}
impl ManagedChild {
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
    fn health(&self, predicate: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let line = self
                .lines
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("bounded CLI health deadline");
            let value: Value = serde_json::from_str(&line).unwrap();
            if predicate(&value) {
                return value;
            }
        }
    }
    fn wait(&mut self) -> std::process::ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "bounded CLI exit deadline");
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
        assert!(self.wait().success(), "graceful stop failed");
    }
    fn output(mut self) -> std::process::Output {
        let status = self.wait();
        self.reader.take().unwrap().join().unwrap();
        let stdout = self
            .lines
            .try_iter()
            .map(|s| s + "\n")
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
impl Drop for ManagedChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}
fn report(output: std::process::Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_str(
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .last()
            .unwrap(),
    )
    .unwrap()
}

#[test]
fn continuous_loop_observes_new_external_head_stops_and_releases_os_lock() {
    let fixture = PublicFixture::new();
    let mut child = fixture.continuous();
    child.health(|v| v["canonical_receipts"] == 1);
    *fixture.head.lock().unwrap() = 2;
    let health = child.health(|v| v["canonical_receipts"] == 2);
    assert_eq!(health["running"], true);
    assert_eq!(health["stalled"], false);
    let contender = fixture.cli("run", Some("1"));
    assert!(
        !contender.status.success(),
        "live writer lock must refuse a second process"
    );
    assert!(String::from_utf8_lossy(&contender.stderr).contains("Storage"));
    child.stop();
    assert_eq!(
        report(fixture.cli("run", Some("2")))["canonical_receipts"],
        2
    );
}

#[test]
fn disabled_runner_or_rebuild_only_cannot_discover_external_head() {
    let fixture = PublicFixture::new();
    assert_eq!(
        report(fixture.cli("run", Some("2")))["canonical_receipts"],
        1
    );
    *fixture.head.lock().unwrap() = 2;
    let disabled = report(fixture.cli("rebuild", None));
    assert_eq!(
        disabled["canonical_receipts"], 1,
        "control must remain old snapshot"
    );
    assert_eq!(disabled["running"], false);
    assert_eq!(
        report(fixture.cli("run", Some("2")))["canonical_receipts"],
        2,
        "required live loop observation"
    );
}

#[test]
fn null_body_is_durable_unresolved_then_restart_promotes_exactly_once() {
    let fixture = PublicFixture::new();
    *fixture.mode.lock().unwrap() = "null".into();
    let first = report(fixture.cli("run", Some("2")));
    assert_eq!(first["canonical_receipts"], 0);
    assert_eq!(first["events"], 0);
    assert_eq!(first["as_of"], "0");
    assert!(first["unresolved_jobs"].as_u64().unwrap() > 0);
    let rebuilt = report(fixture.cli("rebuild", None));
    assert_eq!(rebuilt["unresolved_jobs"], first["unresolved_jobs"]);
    *fixture.mode.lock().unwrap() = String::new();
    let resolved = report(fixture.cli("run", Some("2")));
    assert_eq!(resolved["canonical_receipts"], 1);
    assert_eq!(resolved["events"], 1);
    assert_eq!(resolved["unresolved_jobs"], 0);
    assert_eq!(report(fixture.cli("run", Some("2")))["events"], 1);
    drop(fixture);

    // Observe the actual runner's committed cursor, jobs and money cells.
    fn saved(
        fixture: &PublicFixture,
    ) -> (
        flashpoint_keeper::indexer::store::IndexSnapshot,
        Vec<(String, Vec<u8>)>,
        bool,
    ) {
        let path = fixture.dir.join("index.db");
        let store = flashpoint_keeper::store::Store::open(&path).unwrap();
        let snapshot = store.index_snapshot().unwrap();
        let available = store
            .index_accounting()
            .unwrap()
            .availability
            .is_available();
        let c = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut statement = c
            .prepare("SELECT key,value FROM index_state ORDER BY key")
            .unwrap();
        let cells = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .unwrap()
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap();
        (snapshot, cells, available)
    }
    fn job_id(signature: u8, finalized: bool) -> [u8; 32] {
        let mut bytes = vec![signature; 64];
        bytes.push(u8::from(finalized));
        flashpoint_keeper::store::digest_bytes(&bytes)
    }
    for (mode, canonical) in [
        ("bank_unresolved_finalized", false),
        ("bank_unresolved_confirmed", true),
    ] {
        let fixture = PublicFixture::new();
        fixture.controlled_origin();
        *fixture.mode.lock().unwrap() = mode.into();
        let first_health = report(fixture.cli("run", Some("2")));
        assert_eq!(
            first_health["coverage"]["origin_admitted"], true,
            "{mode}: {first_health}"
        );
        let first = saved(&fixture);
        assert_eq!(first.0.watermark, if canonical { 43 } else { 0 }, "{mode}");
        assert_eq!(first.0.canonical_count, u64::from(canonical), "{mode}");
        assert_eq!(first.2, canonical, "{mode}");
        let first_cursor: Value = serde_json::from_slice(&first.0.cursor).unwrap();
        assert_eq!(first_cursor["finalized"]["origin_scanned"], true, "{mode}");
        assert_eq!(first_cursor["finalized"]["at_head"], true, "{mode}");
        assert_eq!(
            first_cursor["finalized"]["head"]["signature"],
            b58(&[1; 64]),
            "{mode}"
        );
        assert!(
            first
                .0
                .jobs
                .iter()
                .any(|j| j.id == job_id(1, !canonical) && !j.resolved),
            "{mode}: original unresolved job missing"
        );
        if canonical {
            assert_eq!(first_health["coverage"]["complete"], true, "{first_health}");
            assert!(first
                .0
                .jobs
                .iter()
                .any(|j| j.id == job_id(1, true) && j.finalized && j.resolved));
            assert!(first
                .0
                .jobs
                .iter()
                .filter(|j| !j.resolved)
                .all(|j| !j.finalized));
        }

        *fixture.head.lock().unwrap() = 2;
        let next_health = report(fixture.cli("run", Some("2")));
        let next = saved(&fixture);
        let cursor: Value = serde_json::from_slice(&next.0.cursor).unwrap();
        assert_ne!(
            next.0.cursor, first.0.cursor,
            "{mode}: discovery must continue despite incomplete jobs"
        );
        assert_eq!(
            cursor["finalized"]["head"]["signature"],
            b58(&[2; 64]),
            "{mode}"
        );
        assert_eq!(cursor["finalized"]["head"]["slot"], "43", "{mode}");
        assert_eq!(cursor["finalized"]["origin_scanned"], true, "{mode}");
        assert_eq!(cursor["finalized"]["at_head"], true, "{mode}");
        assert_eq!(next.0.watermark, if canonical { 44 } else { 0 }, "{mode}");
        assert_eq!(
            next.0.canonical_count,
            if canonical { 2 } else { 0 },
            "{mode}"
        );
        assert_eq!(next.2, canonical, "{mode}");
        for signature in [1, 2] {
            let unresolved = next
                .0
                .jobs
                .iter()
                .find(|j| j.id == job_id(signature, !canonical))
                .unwrap();
            assert!(!unresolved.resolved, "{mode}");
            assert_eq!(unresolved.finalized, !canonical, "{mode}");
        }
        if canonical {
            assert_eq!(next_health["coverage"]["complete"], true, "{next_health}");
            assert!(next
                .0
                .jobs
                .iter()
                .filter(|j| !j.resolved)
                .all(|j| !j.finalized));
        }
        assert_eq!(
            saved(&fixture),
            next,
            "{mode}: reopen changed durable state"
        );
        report(fixture.cli("rebuild", None));
        assert_eq!(
            saved(&fixture),
            next,
            "{mode}: rebuild changed cursor, receipts, jobs or money bytes"
        );
    }
}

#[test]
fn endpoint_rewards_view_finalizes_receipt_and_restart_is_noop() {
    let fixture = PublicFixture::new();
    *fixture.mode.lock().unwrap() = "endpoint_rewards".into();
    let health = report(fixture.cli("run", Some("2")));
    assert_eq!(health["canonical_receipts"], 1, "{health}");
    assert_eq!(health["events"], 1);
    assert_eq!(health["unresolved_jobs"], 0);
    let restarted = report(fixture.cli("run", Some("2")));
    assert_eq!(restarted["canonical_receipts"], 1);
    assert_eq!(restarted["events"], 1);
    assert_eq!(restarted["unresolved_jobs"], 0);
}

#[test]
fn containing_block_time_and_body_mismatch_remain_unresolved() {
    for mode in [
        "transaction_slot",
        "block_time",
        "block_body",
        "block_rewards",
        "block_fee",
    ] {
        let fixture = PublicFixture::new();
        *fixture.mode.lock().unwrap() = mode.into();
        let health = report(fixture.cli("run", Some("2")));
        assert_eq!(health["canonical_receipts"], 0, "{mode}");
        assert_eq!(health["events"], 0, "{mode}");
        assert_eq!(health["as_of"], "0", "{mode}");
        assert!(health["unresolved_jobs"].as_u64().unwrap() > 0, "{mode}");
    }
}

#[test]
fn genesis_mismatch_refuses_without_creating_database() {
    let fixture = PublicFixture::new();
    *fixture.mode.lock().unwrap() = "genesis".into();
    let output = fixture.cli("run", Some("1"));
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Binding"));
    assert!(!fixture.dir.join("index.db").exists());
}

#[test]
fn malformed_duplicate_and_private_manifest_arguments_refuse_before_rpc() {
    let fixture = PublicFixture::new();
    // Deliberately nonexistent names: no private input is created or read.
    for private in [".env", "wallet.json", "keypair.json"] {
        let mut command = fixture.command("run", Some("1"));
        command
            .args(["--origin-manifest"])
            .arg(fixture.dir.join(private));
        let output = ManagedChild::new(command).output();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("Arguments"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_flashpoint-keeper"));
        command
            .args(["index", "run", "--rpc-url", &fixture.url, "--db"])
            .arg(fixture.dir.join("index.db"))
            .arg("--origin-manifest")
            .arg(fixture.dir.join(private));
        let output = ManagedChild::new(command).output();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("PublicManifest"));
    }
    let mut command = fixture.command("run", Some("1"));
    command.arg("--unknown");
    let output = ManagedChild::new(command).output();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Arguments"));
    assert!(!fixture.dir.join("index.db").exists());
}

#[test]
fn confirmed_same_signature_changed_slot_is_replaced_then_finalized_once() {
    let fixture = PublicFixture::new();
    *fixture.mode.lock().unwrap() = "fork1".into();
    let first = report(fixture.cli("run", Some("2")));
    assert_eq!(first["canonical_receipts"], 0);
    assert_eq!(first["pending_receipts"], 1);
    *fixture.mode.lock().unwrap() = "fork2".into();
    let changed = report(fixture.cli("run", Some("2")));
    assert_eq!(changed["canonical_receipts"], 0);
    assert_eq!(changed["pending_receipts"], 1);
    let store = flashpoint_keeper::store::Store::open(fixture.dir.join("index.db")).unwrap();
    let snapshot = store.index_snapshot().unwrap();
    assert_eq!(
        snapshot.pending_receipts[0].slot, 43,
        "fork replacement must be persisted"
    );
    assert_eq!(
        snapshot.retractions.len(),
        1,
        "replaced fork must retain one audit record"
    );
    drop(store);
    *fixture.mode.lock().unwrap() = "fork_final".into();
    let finalized = report(fixture.cli("run", Some("2")));
    assert_eq!(finalized["canonical_receipts"], 1);
    assert_eq!(finalized["pending_receipts"], 0);
    assert_eq!(finalized["events"], 1);
    let store = flashpoint_keeper::store::Store::open(fixture.dir.join("index.db")).unwrap();
    let snapshot = store.index_snapshot().unwrap();
    assert_eq!(snapshot.canonical_receipts[0].context.slot, 44);
    assert_eq!(snapshot.canonical_receipts[0].context.raw["slot"], 44);
    assert!(snapshot.pending_receipts.is_empty());
    drop(store);
    assert_eq!(report(fixture.cli("run", Some("2")))["events"], 1);
}

#[test]
fn explicit_cli_rebuild_repairs_decodable_projection_from_retained_receipts() {
    let fixture = PublicFixture::new();
    assert_eq!(report(fixture.cli("run", Some("2")))["events"], 1);
    let conn = rusqlite::Connection::open(fixture.dir.join("index.db")).unwrap();
    let bytes: Vec<u8> = conn
        .query_row(
            "SELECT value FROM index_state WHERE key='snapshot'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let mut snapshot: Value = serde_json::from_slice(&bytes).unwrap();
    snapshot["events"] = json!([]);
    conn.execute(
        "UPDATE index_state SET value=?1 WHERE key='snapshot'",
        [serde_json::to_vec(&snapshot).unwrap()],
    )
    .unwrap();
    drop(conn);
    let ordinary_run = fixture.cli("run", Some("1"));
    assert!(
        !ordinary_run.status.success(),
        "ordinary run must reject corrupt projection"
    );
    assert!(String::from_utf8_lossy(&ordinary_run.stderr).contains("Storage"));
    assert_eq!(report(fixture.cli("rebuild", None))["events"], 1);
    assert_eq!(report(fixture.cli("run", Some("2")))["events"], 1);
}

#[test]
fn index_run_respects_existing_native_context_floor_before_ingestion() {
    let fixture = PublicFixture::new();
    let mut store = flashpoint_keeper::store::Store::open(fixture.dir.join("index.db")).unwrap();
    store.advance_context_floor(100).unwrap();
    drop(store);
    let mut child = fixture.continuous();
    let stalled = child.health(|v| v["stalled"] == true);
    assert_eq!(stalled["canonical_receipts"], 0);
    assert_eq!(stalled["events"], 0);
    *fixture.head.lock().unwrap() = 60;
    let recovered = child.health(|v| v["canonical_receipts"].as_u64().is_some_and(|n| n > 0));
    assert_eq!(recovered["stalled"], false);
    child.stop();
}

#[test]
fn transient_rpc_error_emits_stalled_health_then_recovers_without_exit() {
    let fixture = PublicFixture::new();
    *fixture.mode.lock().unwrap() = "rpc_once".into();
    let mut child = fixture.continuous();
    let stalled = child.health(|v| v["stalled"] == true);
    assert_eq!(stalled["running"], true);
    assert_eq!(stalled["canonical_receipts"], 0);
    let recovered = child.health(|v| v["canonical_receipts"] == 1);
    assert_eq!(recovered["stalled"], false);
    child.stop();
}

#[test]
fn index_run_discovers_external_direct_tx_and_restart_resumes_cursor() {
    let fixture = PublicFixture::new();
    let first = fixture.cli("run", Some("2"));
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let text = String::from_utf8(first.stdout).unwrap();
    assert!(text
        .lines()
        .any(|l| serde_json::from_str::<Value>(l).unwrap()["canonical_receipts"] == 1));
    *fixture.head.lock().unwrap() = 2;
    let second = fixture.cli("run", Some("2"));
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    let text = String::from_utf8(second.stdout).unwrap();
    assert!(text
        .lines()
        .any(|l| serde_json::from_str::<Value>(l).unwrap()["canonical_receipts"] == 2));
    let rebuilt = fixture.cli("rebuild", None);
    assert!(
        rebuilt.status.success(),
        "{}",
        String::from_utf8_lossy(&rebuilt.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&rebuilt.stdout).unwrap()["canonical_receipts"],
        2
    );
}

fn request(stream: &mut TcpStream) -> Value {
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        header.push(byte[0]);
        assert!(header.len() < 8192);
    }
    let header = String::from_utf8(header).unwrap();
    let length: usize = header
        .lines()
        .find_map(|s| s.strip_prefix("Content-Length: "))
        .unwrap()
        .parse()
        .unwrap();
    assert!(length < 1_048_576);
    let mut body = vec![0; length];
    stream.read_exact(&mut body).unwrap();
    serde_json::from_slice(&body).unwrap()
}
fn exchange(result: Value, call: impl FnOnce(&LoopbackRpc)) -> Value {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let rpc = LoopbackRpc::new(
        &format!("http://{}/", listener.local_addr().unwrap()),
        RpcLimits::default(),
    )
    .unwrap();
    let (tx, rx) = mpsc::channel();
    let task = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        tx.send(request(&mut stream)).unwrap();
        let body = json!({"jsonrpc":"2.0","id":1,"result":result}).to_string();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
    });
    call(&rpc);
    let sent = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    task.join().unwrap();
    sent
}

#[test]
fn slot_and_retention_are_exact_and_context_fenced() {
    let sent = exchange(json!(u64::MAX), |rpc| {
        assert_eq!(rpc.slot_at(&Commitment::Finalized, 5), Ok(u64::MAX))
    });
    assert_eq!(sent["method"], "getSlot");
    assert_eq!(
        sent["params"],
        json!([{"commitment":"finalized","minContextSlot":5}])
    );
    exchange(json!(4), |rpc| {
        assert_eq!(
            rpc.slot_at(&Commitment::Finalized, 5),
            Err(RpcError::StaleContext)
        )
    });
    exchange(json!(1.5), |rpc| {
        assert_eq!(
            rpc.slot_at(&Commitment::Confirmed, 0),
            Err(RpcError::InvalidResponse)
        )
    });
    let sent = exchange(json!(7), |rpc| {
        assert_eq!(rpc.first_available_block(), Ok(7))
    });
    assert_eq!(sent["method"], "getFirstAvailableBlock");
    assert_eq!(sent["params"], json!([]));
}

#[test]
fn confirmed_discovery_uses_the_shared_rpc_and_rejects_processed_rows() {
    let row = json!({"signature":bs58::encode([7;64]).into_string(),"slot":9,"err":null,"blockTime":null,"confirmationStatus":"confirmed"});
    let config = SignaturePageConfig {
        before: None,
        until: None,
        min_context_slot: 5,
        limit: 100,
    };
    let sent = exchange(json!([row]), |rpc| {
        let rows = rpc
            .signatures_for_address_at(&[2; 32], config, &Commitment::Confirmed)
            .unwrap();
        assert_eq!(rows[0].confirmation_status, Some(Commitment::Confirmed));
    });
    assert_eq!(sent["params"][1]["commitment"], "confirmed");
    let row = json!({"signature":bs58::encode([7;64]).into_string(),"slot":9,"err":null,"blockTime":null,"confirmationStatus":"processed"});
    exchange(json!([row]), |rpc| {
        assert_eq!(
            rpc.signatures_for_address_at(&[2; 32], config, &Commitment::Confirmed),
            Err(RpcError::InvalidResponse)
        )
    });
    let rpc = LoopbackRpc::new("http://127.0.0.1:1/", RpcLimits::default()).unwrap();
    assert_eq!(
        rpc.signatures_for_address_at(&[2; 32], config, &Commitment::Processed),
        Err(RpcError::InvalidInput)
    );
}

#[test]
fn advancing_bank_runner_proves_money_from_joint_source() {
    let fixture = PublicFixture::new();
    *fixture.mode.lock().unwrap() = "bank".into();
    fixture.controlled_origin();
    let health = report(fixture.cli("run", Some("2")));
    assert_eq!(health["coverage"]["complete"], true, "{health}");
    let store = flashpoint_keeper::store::Store::open(fixture.dir.join("index.db")).unwrap();
    let snapshot = store.index_snapshot().unwrap();
    let model = store.index_accounting().unwrap();
    assert!(
        model.availability.is_available(),
        "{:?}",
        model.availability
    );
    assert_eq!(snapshot.watermark, 43);
    let census = flashpoint_keeper::indexer::run::decode_census(&snapshot.census).unwrap();
    let (_, vaults) =
        flashpoint_keeper::indexer::reconcile::decode_vault_snapshot(&snapshot.vaults).unwrap();
    assert_eq!(census.context_slot, vaults.context_slot);
    assert_eq!(model.as_of, vaults.context_slot);
    drop(store);
    {
        let requests = fixture.requests.lock().unwrap();
        assert_eq!(
            requests
                .iter()
                .filter(|q| q["method"] == "getProgramAccounts")
                .count(),
            5
        );
        assert_eq!(
            requests
                .iter()
                .filter(|q| q["method"] == "getMultipleAccounts"
                    && q["params"][0].as_array().unwrap().len() == 2)
                .count(),
            2
        );
        assert!(requests.iter().any(|q| q["method"] == "getSlot"
            && q["params"][0]["commitment"] == "confirmed"
            && q["params"][0]["minContextSlot"] == 43));
    }
    *fixture.head.lock().unwrap() = 2;
    let health = report(fixture.cli("run", Some("2")));
    assert_eq!(health["coverage"]["complete"], true, "{health}");
    let store = flashpoint_keeper::store::Store::open(fixture.dir.join("index.db")).unwrap();
    assert_eq!(store.index_snapshot().unwrap().watermark, 44);
    assert!(store
        .index_accounting()
        .unwrap()
        .availability
        .is_available());
}

#[test]
fn owned_runner_store_feeds_one_api_and_withdraws_only_current_view_on_stall() {
    use flashpoint_keeper::{
        api::LocalApi,
        indexer::run::{read_manifest, Runner},
        store::Store,
    };
    let fixture = PublicFixture::new();
    fixture.controlled_origin();
    *fixture.mode.lock().unwrap() = "bank".into();
    let path = fixture.dir.join("owned-index.db");
    let store = Store::open(&path).unwrap();
    let manifest = read_manifest(&fixture.dir.join("public.origin.json")).unwrap();
    let mut runner = Runner::from_store(&fixture.url, store, manifest.clone()).unwrap();
    assert!(Store::open(&path).is_err());
    let mut api = LocalApi::bind_indexer("127.0.0.1:0", &json!({"running":false})).unwrap();
    runner.tick_api(&mut api).unwrap();
    runner.tick_api(&mut api).unwrap();
    let page = |api: &LocalApi| {
        let address = api.local_addr().unwrap();
        let raw = String::from_utf8(
            api.response(
                format!("GET /v1/history?period=all-time HTTP/1.1\r\nHost: {address}\r\n\r\n")
                    .as_bytes(),
            ),
        )
        .unwrap();
        let status = raw.split(' ').nth(1).unwrap().parse::<u16>().unwrap();
        (
            status,
            serde_json::from_str::<Value>(raw.split_once("\r\n\r\n").unwrap().1).unwrap(),
        )
    };
    let (status, history) = page(&api);
    assert_eq!(status, 200);
    assert_eq!(history["coverage"]["complete"], true, "{history}");
    let before = runner.store().index_snapshot().unwrap();
    *fixture.mode.lock().unwrap() = "rpc_once".into();
    let health = runner.tick_api(&mut api).unwrap();
    assert_eq!(health["stalled"], true);
    assert_eq!(page(&api).0, 503);
    let after = runner.store().index_snapshot().unwrap();
    assert_eq!(
        (after.watermark, after.cursor),
        (before.watermark, before.cursor)
    );
    *fixture.mode.lock().unwrap() = "bank".into();
    *fixture.head.lock().unwrap() = 2;
    runner.tick_api(&mut api).unwrap();
    let (status, history) = page(&api);
    assert_eq!(status, 200);
    assert_eq!(history["coverage"]["complete"], true);
    assert_eq!(history["as_of"], "44");
    drop(api);
    drop(runner);
    let store = Store::open(&path).unwrap();
    let restored = Runner::from_store(&fixture.url, store, manifest).unwrap();
    assert_eq!(restored.store().index_snapshot().unwrap().watermark, 44);
    assert!(Store::open(&path).is_err());
}

fn check_optional_money_failure(modes: &[&str]) {
    use flashpoint_keeper::indexer::census::validate_census;
    use flashpoint_keeper::rpc::{ProgramAccount, ProgramAccountSnapshot, RpcAccount};
    // Prove the extra persistent Market is itself valid, so membership rejection
    // cannot be credited to an invalid synthetic account.
    let rows = [config_row(1), new_market_row()];
    let accounts = rows
        .iter()
        .map(|row| ProgramAccount {
            pubkey: bs58::decode(row["pubkey"].as_str().unwrap())
                .into_vec()
                .unwrap()
                .try_into()
                .unwrap(),
            account: RpcAccount {
                owner: market_client::ID.to_bytes(),
                data: STANDARD
                    .decode(row["account"]["data"][0].as_str().unwrap())
                    .unwrap(),
                executable: false,
                lamports: 1,
                rent_epoch: 0,
                space: row["account"]["space"].as_u64(),
            },
        })
        .collect();
    validate_census(
        &ProgramAccountSnapshot {
            context_slot: 43,
            accounts,
        },
        &[5; 32],
        43,
        10000,
    )
    .unwrap();
    for &mode in modes {
        let fixture = PublicFixture::new();
        *fixture.mode.lock().unwrap() = mode.into();
        fixture.controlled_origin();
        let health = report(fixture.cli("run", Some("1")));
        let primary_valid = mode != "bank_empty";
        assert_eq!(
            health["coverage"]["complete"], primary_valid,
            "{mode}: {health}"
        );
        let store = flashpoint_keeper::store::Store::open(fixture.dir.join("index.db")).unwrap();
        let snapshot = store.index_snapshot().unwrap();
        assert_eq!(
            snapshot.watermark,
            if primary_valid { 42 } else { 0 },
            "{mode}"
        );
        assert!(snapshot.vaults.is_empty(), "{mode}");
        let model = store.index_accounting().unwrap();
        assert!(!model.availability.is_available(), "{mode}");
        if primary_valid {
            assert_eq!(model.as_of, 42, "{mode}");
            assert_eq!(health["canonical_receipts"], 1, "{mode}: {health}");
            assert_eq!(health["events"], 1, "{mode}: {health}");
            assert!(
                format!("{:?}", model.availability).contains("MissingConservation"),
                "{mode}: {:?}",
                model.availability
            );
            let census = flashpoint_keeper::indexer::run::decode_census(&snapshot.census).unwrap();
            assert_eq!(census.context_slot, 42, "{mode}");
            if mode == "bank_cap" {
                assert_eq!(census.accounts.len(), 100); // Config + 99 zero-sequence ledgers.
            }
        } else {
            assert_eq!(health["coverage"]["reason"], "Incomplete", "{health}");
        }
        let requests = fixture.requests.lock().unwrap();
        let program_reads = requests
            .iter()
            .filter(|q| q["method"] == "getProgramAccounts")
            .count();
        let joint_reads = requests
            .iter()
            .filter(|q| {
                q["method"] == "getMultipleAccounts"
                    && q["params"][0].as_array().unwrap().len() != 1
            })
            .count();
        assert!(
            program_reads <= 3 && joint_reads <= 1,
            "{mode}: {program_reads}/{joint_reads}"
        );
        if mode == "bank_membership" {
            assert_eq!(program_reads, 3);
            assert_eq!(joint_reads, 1);
        }
        if mode == "bank_cap" {
            assert_eq!(joint_reads, 0);
        }
        drop(requests);
        drop(store);
        if mode == "bank_cap" || mode == "bank_null" {
            *fixture.head.lock().unwrap() = 2;
            if mode == "bank_null" {
                *fixture.mode.lock().unwrap() = "bank".into();
            }
            let next = report(fixture.cli("run", Some("1")));
            assert_eq!(next["coverage"]["complete"], true, "{mode}: {next}");
            assert_eq!(next["canonical_receipts"], 2, "{mode}: {next}");
            assert_eq!(next["events"], 2, "{mode}: {next}");
            let store =
                flashpoint_keeper::store::Store::open(fixture.dir.join("index.db")).unwrap();
            let snapshot = store.index_snapshot().unwrap();
            let model = store.index_accounting().unwrap();
            assert_eq!(
                snapshot.watermark,
                if mode == "bank_cap" { 43 } else { 44 },
                "{mode}"
            );
            assert_eq!(
                model.availability.is_available(),
                mode == "bank_null",
                "{mode}"
            );
            assert_eq!(snapshot.vaults.is_empty(), mode == "bank_cap", "{mode}");
        }
    }
}

#[test]
fn optional_money_failure_preserves_independent_history() {
    check_optional_money_failure(&[
        "bank_membership",
        "bank_null",
        "bank_owner",
        "bank_pda",
        "bank_empty",
    ]);
}

#[test]
fn optional_money_cap_preserves_independent_history() {
    check_optional_money_failure(&["bank_cap"]);
}

fn served_json(address: &str, target: &str) -> Value {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    write!(stream, "GET {target} HTTP/1.1\r\nHost: {address}\r\n\r\n").unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(headers.starts_with("HTTP/1.1 200"), "{headers}");
    serde_json::from_str(body).unwrap()
}

#[test]
fn index_serve_http_advances_with_same_runner_and_releases_writer_on_stop() {
    for controlled in [false, true] {
        let fixture = PublicFixture::new();
        if controlled {
            fixture.controlled_origin();
            *fixture.mode.lock().unwrap() = "bank".into();
        }
        let mut command = fixture.command("serve", None);
        command.args(["--bind", "127.0.0.1:0", "--poll-ms", "10"]);
        let mut child = ManagedChild::new(command);
        let ready = child.health(|value| value["kind"] == "indexer_api_ready");
        let address = ready["address"].as_str().unwrap();
        child.health(|value| value["canonical_receipts"] == 1);
        let first = served_json(address, "/v1/history?period=all-time");
        let first_health = served_json(address, "/health");
        assert_eq!(first["as_of"], first_health["as_of"]);
        assert_eq!(first["commitment"], "finalized");
        assert_eq!(first_health["coverage"]["complete"], controlled);
        assert_eq!(first_health["canonical_receipts"], 1);
        assert_eq!(first_health["running"], true);
        if !controlled {
            assert_eq!(first["as_of"], "0");
            assert_eq!(first["availability"], "unavailable");
            assert_eq!(first["coverage"]["complete"], false);
        }
        assert!(!fixture.cli("run", Some("1")).status.success());
        // A disconnected malformed client must not terminate the ongoing owner.
        let mut malformed = TcpStream::connect(address).unwrap();
        malformed
            .write_all(b"GET /health HTTP/1.1\r\nHost:")
            .unwrap();
        drop(malformed);
        assert_eq!(served_json(address, "/health")["running"], true);
        *fixture.head.lock().unwrap() = 2;
        child.health(|value| value["canonical_receipts"] == 2);
        let next = served_json(address, "/v1/history?period=all-time");
        let next_health = served_json(address, "/health");
        assert_eq!(next["as_of"], next_health["as_of"]);
        assert_eq!(next_health["canonical_receipts"], 2);
        if controlled {
            assert!(
                next["as_of"].as_str().unwrap().parse::<u64>().unwrap()
                    > first["as_of"].as_str().unwrap().parse::<u64>().unwrap()
            );
        } else {
            assert_eq!(next["as_of"], "0");
            assert_eq!(next["availability"], "unavailable");
        }
        child.stop();
        assert_eq!(
            report(fixture.cli("run", Some("1")))["canonical_receipts"],
            2
        );
    }
}

fn served_post(address: &str, target: &str, body: &Value, token: Option<&str>) -> Value {
    let bytes = serde_json::to_vec(body).unwrap();
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let authorization = token
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    write!(stream, "POST {target} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{authorization}\r\n", bytes.len()).unwrap();
    stream.write_all(&bytes).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(
        headers.starts_with("HTTP/1.1 200"),
        "request refused: {headers}"
    );
    serde_json::from_str(body).unwrap()
}

#[test]
fn index_serve_borrows_auth_social_store_without_reopening_writer() {
    use solana_signer::Signer;
    let fixture = PublicFixture::new();
    let mut command = fixture.command("serve", None);
    command.args([
        "--bind",
        "127.0.0.1:0",
        "--web-origin",
        "http://127.0.0.1:4173",
        "--poll-ms",
        "10",
    ]);
    let mut child = ManagedChild::new(command);
    let ready = child.health(|value| value["kind"] == "indexer_api_ready");
    let address = ready["address"].as_str().unwrap();
    child.health(|value| value["canonical_receipts"] == 1);
    let wallet = solana_keypair::Keypair::new();
    let challenge = served_post(
        address,
        "/v1/auth/challenge",
        &json!({"wallet":wallet.pubkey().to_string()}),
        None,
    );
    let message = challenge["message"].as_str().unwrap().as_bytes();
    let signature = wallet.sign_message(message);
    let grant = served_post(
        address,
        "/v1/auth/verify",
        &json!({
            "challenge_id":challenge["challenge_id"], "account":wallet.pubkey().to_string(),
            "signed_message":STANDARD.encode(message), "signature":STANDARD.encode(signature.as_ref()),
            "signature_type":"ed25519"
        }),
        None,
    );
    let token = grant["token"].as_str().unwrap();
    let profile = served_post(address, "/v1/profile/create", &json!({}), Some(token));
    assert_eq!(profile["wallet"], wallet.pubkey().to_string());
    assert_eq!(profile["version"], "0");
    assert_eq!(profile["schema_version"], 1);
    assert_eq!(profile["consent"]["reveal_open_positions"], false);
    assert_eq!(profile["consent"]["x_public_link"], false);
    assert!(!fixture.cli("run", Some("1")).status.success());
    *fixture.head.lock().unwrap() = 2;
    child.health(|value| value["canonical_receipts"] == 2);
    let public = served_json(address, &format!("/v1/profiles/{}", wallet.pubkey()));
    assert_eq!(public["wallet"], wallet.pubkey().to_string());
    assert_eq!(public["schema_version"], 2);
    assert_eq!(public["version"], "0");
    assert_eq!(public.as_object().unwrap().len(), 5);
    assert!(public.get("reveal_open_positions").is_none());
    assert!(public.get("open_positions").is_none());
    assert!(public.get("consent").is_none());
    served_post(address, "/v1/auth/logout", &json!({}), Some(token));
    child.stop();
    let mut store = flashpoint_keeper::store::Store::open(fixture.dir.join("index.db")).unwrap();
    assert_eq!(store.index_snapshot().unwrap().canonical_count, 2);
    let stored_profile = store
        .social_profile(wallet.pubkey().to_bytes())
        .unwrap()
        .unwrap();
    assert!(!stored_profile.consent.reveal_open_positions);
    assert!(!stored_profile.consent.x_public_link);
    let policy =
        flashpoint_keeper::auth::ServerAuthPolicy::from_store("http://127.0.0.1:4173", &store)
            .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    assert!(store.authenticate_wallet(&policy, token, now).is_err());
}

#[test]
fn external_prepare_cli_checks_native_manifest_before_provider_or_writer() {
    use flashpoint_keeper::indexer::run::{cli, RunError};
    let fixture = PublicFixture::new();
    let db = fixture.dir.join("external-preflight.sqlite");
    let result = cli([
        "run",
        "--external-prepare",
        "--rpc-url",
        "https://api.devnet.solana.com",
        "--db",
        db.to_str().unwrap(),
        "--origin-manifest",
        fixture.dir.join("public.origin.json").to_str().unwrap(),
        "--ticks",
        "1",
        "--poll-ms",
        "1",
    ]
    .into_iter()
    .map(Into::into)
    .collect());
    assert!(
        matches!(result, Err(RunError::Origin)),
        "explicit external preparation must reach native external-manifest preflight: {result:?}"
    );
    assert!(!db.exists(), "bad declarations cannot open the writer");
    assert!(fixture.requests.lock().unwrap().is_empty());
}

mod common {
    pub mod external_origin;
}
use common::external_origin::ExternalRpcCorpus;

#[test]
fn external_runner_prepares_model_without_advancing_financial_prefix() {
    let corpus = ExternalRpcCorpus::new();
    let mut runner = corpus.open_runner();
    let mut report = json!(null);
    for _ in 0..9 {
        report = runner.tick().unwrap();
    }
    assert_eq!(report["external_preparation"]["phase"], "awaiting_proof");
    assert_eq!(
        report["external_preparation"]["disposition"],
        "model_candidate"
    );
    assert_eq!(
        report["external_preparation"]["source_runtime_admission"],
        "unknown"
    );
    assert_eq!(report["as_of"], "0");
    drop(runner);
    let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
    let snapshot = store.index_snapshot().unwrap();
    assert_eq!(snapshot.canonical_count, 5);
    assert_eq!(snapshot.watermark, 0);
    assert!(
        snapshot.cursor.is_empty()
            && snapshot.coverage.is_empty()
            && snapshot.census.is_empty()
            && snapshot.vaults.is_empty()
    );
    assert!(!store
        .index_accounting()
        .unwrap()
        .availability
        .is_available());
    assert_eq!(
        store
            .external_origin_frontier(&corpus.fixture.binding)
            .unwrap()
            .unwrap()
            .phase(),
        flashpoint_keeper::indexer::store::ExternalFrontierPhase::AwaitingProof
    );
}

#[test]
fn external_runner_retains_original_relevant_exchanges_without_financial_activation() {
    let corpus = ExternalRpcCorpus::new();
    let mut runner = corpus.open_runner();
    let mut report = json!(null);
    for _ in 0..9 {
        report = runner.tick().unwrap();
    }
    let native = &report["external_preparation"]["native_exchange_provenance"];
    assert_eq!(native["blocks"], corpus.fixture.blocks.len().to_string());
    assert_eq!(native["relevant_transactions"], "5");
    assert!(
        native["original_bytes"]
            .as_str()
            .unwrap()
            .parse::<usize>()
            .unwrap()
            > 0
    );
    assert!(
        native["normalized_bytes"]
            .as_str()
            .unwrap()
            .parse::<usize>()
            .unwrap()
            > 0
    );
    assert_eq!(native["evidence_class"], "native_rpc_transport_only");
    assert_eq!(
        report["external_preparation"]["disposition"],
        "model_candidate"
    );
    assert_eq!(
        report["external_preparation"]["source_runtime_admission"],
        "unknown"
    );
    assert_eq!(report["external_preparation"]["activation"], "unavailable");
    assert_eq!(report["as_of"], "0");
}

#[test]
fn external_runner_restart_rereads_original_exchanges_instead_of_saved_frontier_proof() {
    let corpus = ExternalRpcCorpus::new();
    let mut runner = corpus.open_runner();
    for _ in 0..9 {
        runner.tick().unwrap();
    }
    drop(runner);
    corpus.state.lock().unwrap().requests.clear();
    let mut runner = corpus.open_runner();
    let first = runner.tick().unwrap();
    assert_eq!(
        first["external_preparation"]["native_exchange_provenance"]["blocks"],
        "0"
    );
    let mut report = first;
    for _ in 0..9 {
        report = runner.tick().unwrap();
    }
    assert_eq!(
        report["external_preparation"]["native_exchange_provenance"]["blocks"],
        corpus.fixture.blocks.len().to_string()
    );
    let requests = &corpus.state.lock().unwrap().requests;
    assert!(
        requests
            .iter()
            .filter(|q| q["method"] == "getBlock")
            .count()
            >= corpus.fixture.blocks.len()
    );
    assert!(
        requests
            .iter()
            .filter(|q| q["method"] == "getTransaction")
            .count()
            >= 5
    );
    assert_eq!(report["as_of"], "0");
}

#[test]
fn external_runner_original_exchange_failure_keeps_committed_prefix_and_frontier() {
    for mode in ["missing_receipt", "receipt_drift", "pruned"] {
        let corpus = ExternalRpcCorpus::new();
        let mut runner = corpus.open_runner();
        for _ in 0..3 {
            runner.tick().unwrap();
        }
        let before = runner.store().index_snapshot().unwrap();
        let frontier = runner
            .store()
            .external_origin_frontier(&corpus.fixture.binding)
            .unwrap()
            .unwrap()
            .digest();
        corpus.state.lock().unwrap().mode = mode.into();
        assert!(runner.tick().is_err(), "{mode}");
        assert_eq!(runner.store().index_snapshot().unwrap(), before, "{mode}");
        assert_eq!(
            runner
                .store()
                .external_origin_frontier(&corpus.fixture.binding)
                .unwrap()
                .unwrap()
                .digest(),
            frontier,
            "{mode}"
        );
        assert!(
            runner.tick().is_err(),
            "failed native observation remains halted"
        );
    }
}

#[test]
fn external_runner_retained_exact_t_survives_current_bank_advancement() {
    let corpus = ExternalRpcCorpus::new();
    let mut runner = corpus.open_runner();
    runner.tick().unwrap(); // Capture the originals before the first archive tick.
    let capture_requests = corpus.state.lock().unwrap().requests.clone();
    assert_eq!(
        capture_requests
            .iter()
            .filter(|q| q["method"] == "getProgramAccounts")
            .count(),
        2
    );
    corpus.state.lock().unwrap().bank = 21;
    let mut report = json!(null);
    for _ in 0..12 {
        report = runner.tick().unwrap();
    }
    assert_eq!(
        report["external_preparation"]["disposition"],
        "model_candidate"
    );
    assert_eq!(report["external_preparation"]["pinned_slot"], "20");
    assert_eq!(report["external_preparation"]["activation"], "unavailable");
    assert_eq!(
        report["external_preparation"]["source_runtime_admission"],
        "unknown"
    );
    assert_eq!(report["as_of"], "0");
    let state = corpus.state.lock().unwrap();
    let later = &state.requests[capture_requests.len()..];
    assert!(!later.iter().any(|q| q["method"] == "getProgramAccounts"));
    for q in later
        .iter()
        .filter(|q| q["method"] == "getMultipleAccounts")
    {
        assert_eq!(
            q["params"][0].as_array().unwrap().len(),
            5,
            "fresh current profile only"
        );
        assert_eq!(q["params"][1]["minContextSlot"], 20);
    }
    drop(state);
    drop(runner);
    let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
    let snapshot = store.index_snapshot().unwrap();
    assert_eq!(snapshot.watermark, 0);
    assert!(
        snapshot.cursor.is_empty()
            && snapshot.coverage.is_empty()
            && snapshot.census.is_empty()
            && snapshot.vaults.is_empty()
    );
    assert!(!store
        .index_accounting()
        .unwrap()
        .availability
        .is_available());
}

#[test]
fn external_runner_initial_exact_t_unavailable_cannot_start_or_repin_frontier() {
    let corpus = ExternalRpcCorpus::new();
    corpus.state.lock().unwrap().bank = 21;
    let mut runner = corpus.open_runner();
    let report = runner.tick().unwrap();
    assert_eq!(
        report["external_preparation"]["disposition"],
        "conditional_unavailable"
    );
    assert_eq!(report["external_preparation"]["pinned_slot"], "20");
    assert_eq!(report["canonical_receipts"], 0);
    assert!(!corpus
        .state
        .lock()
        .unwrap()
        .requests
        .iter()
        .any(|q| q["method"] == "getBlock"));
    drop(runner);
    let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
    assert!(store
        .external_origin_frontier(&corpus.fixture.binding)
        .unwrap()
        .is_none());
    let snapshot = store.index_snapshot().unwrap();
    assert_eq!(snapshot.watermark, 0);
    assert_eq!(snapshot.canonical_count, 0);
}

#[test]
fn external_runner_restart_after_t_custody_loss_keeps_original_durable_prefix() {
    let corpus = ExternalRpcCorpus::new();
    let mut runner = corpus.open_runner();
    for _ in 0..4 {
        runner.tick().unwrap();
    }
    drop(runner);
    let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
    let before = store.index_snapshot().unwrap();
    let frontier = store
        .external_origin_frontier(&corpus.fixture.binding)
        .unwrap()
        .unwrap()
        .digest();
    drop(store);
    corpus.state.lock().unwrap().bank = 21;
    let mut runner = corpus.open_runner();
    for _ in 0..3 {
        let report = runner.tick().unwrap();
        assert_eq!(
            report["external_preparation"]["disposition"],
            "conditional_unavailable"
        );
        assert_eq!(report["external_preparation"]["pinned_slot"], "20");
    }
    drop(runner);
    let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
    assert_eq!(store.index_snapshot().unwrap(), before);
    assert_eq!(
        store
            .external_origin_frontier(&corpus.fixture.binding)
            .unwrap()
            .unwrap()
            .digest(),
        frontier
    );
}

#[test]
fn external_runner_bad_original_census_and_vault_remain_conditional() {
    for mode in ["empty_census", "conservation"] {
        let corpus = ExternalRpcCorpus::new();
        // Poison the real acquisition, before retained originals exist.
        corpus.state.lock().unwrap().mode = mode.into();
        let mut runner = corpus.open_runner();
        let mut report = json!(null);
        for _ in 0..12 {
            report = runner.tick().unwrap();
        }
        assert_eq!(
            report["external_preparation"]["disposition"], "conditional_unavailable",
            "{mode}: {report}"
        );
        assert_eq!(report["as_of"], "0");
    }
}

#[test]
fn external_runner_partial_digest_receipt_artifact_and_elf_drift_preserve_durable_state() {
    for mode in [
        "block_drift",
        "missing_receipt",
        "receipt_drift",
        "artifact",
        "elf_drift",
        "unknown_version",
        "pruned",
    ] {
        let corpus = ExternalRpcCorpus::new();
        let mut runner = corpus.open_runner();
        for _ in 0..4 {
            runner.tick().unwrap();
        }
        drop(runner);
        let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
        let before = store.index_snapshot().unwrap();
        let frontier = store
            .external_origin_frontier(&corpus.fixture.binding)
            .unwrap()
            .unwrap()
            .digest();
        drop(store);
        let mut runner = corpus.open_runner();
        if mode == "artifact" {
            if let flashpoint_keeper::indexer::history::OriginProof::ExternalArchiveGenesis {
                public_genesis,
                ..
            } = &corpus.fixture.manifest.proof
            {
                std::fs::write(&public_genesis.path, [0u8; 64]).unwrap();
            }
        } else {
            let mut state = corpus.state.lock().unwrap();
            state.mode = mode.into();
            if mode == "block_drift" {
                state.blocks[1].1["blockTime"] = json!(2);
            }
            if mode == "unknown_version" {
                state.blocks[2].1["transactions"][0]["version"] = json!(3);
            }
        }
        let mut failed = false;
        for _ in 0..12 {
            if runner.tick().is_err() {
                failed = true;
                break;
            }
        }
        assert!(failed, "{mode} must refuse before new durable observation");
        drop(runner);
        let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
        assert_eq!(store.index_snapshot().unwrap(), before, "{mode}");
        assert_eq!(
            store
                .external_origin_frontier(&corpus.fixture.binding)
                .unwrap()
                .unwrap()
                .digest(),
            frontier,
            "{mode}"
        );
    }
}

#[test]
fn external_runner_partial_block_digest_and_body_cap_cannot_advance_frontier() {
    for oversized in [false, true] {
        let corpus = ExternalRpcCorpus::new();
        corpus.inflate_block(11, 101);
        let mut runner = corpus.open_runner();
        for _ in 0..5 {
            runner.tick().unwrap();
        }
        drop(runner);
        let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
        let before = store.index_snapshot().unwrap();
        let digest = store
            .external_origin_frontier(&corpus.fixture.binding)
            .unwrap()
            .unwrap()
            .digest();
        drop(store);
        {
            let mut state = corpus.state.lock().unwrap();
            if oversized {
                state.blocks[2].1["oversized"] = json!("x".repeat(8_388_608));
            } else {
                state.blocks[2].1["transactions"][103]["meta"]["logMessages"] =
                    json!(["changed unprocessed ordinal"]);
            }
        }
        let mut runner = corpus.open_runner();
        let mut failed = false;
        for _ in 0..8 {
            if runner.tick().is_err() {
                failed = true;
                break;
            }
        }
        assert!(failed, "partial block raw digest/body cap refusal");
        drop(runner);
        let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
        assert_eq!(store.index_snapshot().unwrap(), before);
        assert_eq!(
            store
                .external_origin_frontier(&corpus.fixture.binding)
                .unwrap()
                .unwrap()
                .digest(),
            digest
        );
    }
}

#[test]
fn external_runner_changed_manifest_cannot_rebind_saved_tracking_to_proof() {
    use flashpoint_keeper::indexer::{history::OriginProof, run::Runner};
    for field in ["source", "runtime", "elf", "pin"] {
        let corpus = ExternalRpcCorpus::new();
        let mut runner = corpus.open_runner();
        for _ in 0..5 {
            runner.tick().unwrap();
        }
        drop(runner);
        let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
        let before = store.index_snapshot().unwrap();
        let digest = store
            .external_origin_frontier(&corpus.fixture.binding)
            .unwrap()
            .unwrap()
            .digest();
        drop(store);
        let mut manifest = corpus.fixture.manifest.clone();
        if let OriginProof::ExternalArchiveGenesis {
            declaration,
            profile,
            ..
        } = &mut manifest.proof
        {
            match field {
                "source" => declaration.source_contract_digest[0] ^= 1,
                "runtime" => declaration.runtime_semantics_digest[0] ^= 1,
                "elf" => profile.elf_digest[0] ^= 1,
                _ => declaration.pinned_slot += 1,
            }
        }
        let result = Runner::open_external_observation(
            LoopbackRpc::new(&corpus.url, RpcLimits::default()).unwrap(),
            &corpus.db(),
            manifest,
        );
        assert!(result.is_err(), "{field} drift must refuse");
        drop(result);
        let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
        assert_eq!(store.index_snapshot().unwrap(), before);
        assert_eq!(
            store
                .external_origin_frontier(&corpus.fixture.binding)
                .unwrap()
                .unwrap()
                .digest(),
            digest
        );
    }
}

#[test]
fn external_runner_restart_preserves_existing_retained_source_and_prefix_bytes() {
    use flashpoint_keeper::{indexer::store::IndexBatch, store::Store};
    let corpus = ExternalRpcCorpus::new();
    let mut store = Store::open(&corpus.db()).unwrap();
    store.migrate_index(&corpus.fixture.binding).unwrap();
    store
        .commit_index_batch(
            &corpus.fixture.binding,
            &IndexBatch {
                cursor: b"prior tracking cursor".to_vec(),
                watermark: 1,
                coverage: serde_json::to_vec(
                    &json!({"complete":false,"origin_admitted":false,"as_of":"1"}),
                )
                .unwrap(),
                census: corpus.fixture.census_bytes.clone(),
                vaults: corpus.fixture.vault_bytes.clone(),
                receipts: vec![corpus.fixture.retained_receipt(12, 0)],
                ..IndexBatch::default()
            },
        )
        .unwrap();
    let previous = store.index_snapshot().unwrap();
    drop(store);
    let mut runner = corpus.open_runner();
    for _ in 0..2 {
        runner.tick().unwrap();
    }
    drop(runner);
    let mut runner = corpus.open_runner();
    let mut report = json!(null);
    for _ in 0..14 {
        report = runner.tick().unwrap();
    }
    assert_eq!(
        report["external_preparation"]["disposition"],
        "model_candidate"
    );
    drop(runner);
    let store = Store::open(&corpus.db()).unwrap();
    let after = store.index_snapshot().unwrap();
    assert_eq!(after.canonical_count, 5);
    assert_eq!(
        (
            after.cursor,
            after.watermark,
            after.coverage,
            after.census,
            after.vaults
        ),
        (
            previous.cursor,
            previous.watermark,
            previous.coverage,
            previous.census,
            previous.vaults
        )
    );
}

#[test]
fn external_runner_genesis_change_during_profile_read_cannot_advance_durable_frontier() {
    use flashpoint_keeper::{indexer::run::RunError, store::Store};
    let corpus = ExternalRpcCorpus::new();
    let mut runner = corpus.open_runner();
    for _ in 0..2 {
        runner.tick().unwrap();
    }
    drop(runner);
    let store = Store::open(&corpus.db()).unwrap();
    let before = store.index_snapshot().unwrap();
    let digest = store
        .external_origin_frontier(&corpus.fixture.binding)
        .unwrap()
        .unwrap()
        .digest();
    drop(store);
    let mut runner = corpus.open_runner();
    // Reconstruct the saved native frontier, then change the RPC epoch after
    // getMultipleAccounts but before any new SQL continuation is allowed.
    for _ in 0..2 {
        runner.tick().unwrap();
    }
    corpus.state.lock().unwrap().mode = "genesis_after_profile".into();
    let result = runner.tick();
    assert!(
        matches!(result, Err(RunError::Binding)),
        "profile read must bracket RPC genesis: {result:?}"
    );
    drop(runner);
    let store = Store::open(&corpus.db()).unwrap();
    assert_eq!(store.index_snapshot().unwrap(), before);
    assert_eq!(
        store
            .external_origin_frontier(&corpus.fixture.binding)
            .unwrap()
            .unwrap()
            .digest(),
        digest
    );
}

fn assert_external_candidate_refuses_late_genesis_change(mode: &str) {
    use flashpoint_keeper::indexer::run::RunError;
    let corpus = ExternalRpcCorpus::new();
    let mut runner = corpus.open_runner();
    // Joint/trailing census originals are acquired before any frontier/archive mutation.
    let persisted = || {
        let conn = rusqlite::Connection::open_with_flags(
            corpus.db(),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut statement = conn
            .prepare("SELECT key,value FROM index_state ORDER BY key")
            .unwrap();
        statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .unwrap()
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap()
    };
    let before = persisted();
    corpus.state.lock().unwrap().mode = mode.into();
    let result = runner.tick();
    assert!(
        matches!(result, Err(RunError::Binding)),
        "{mode} must refuse before consuming the native bridge or issuing a model candidate: {result:?}"
    );
    assert_eq!(
        persisted(),
        before,
        "{mode}: all index_state bytes, including the durable frontier, must stay unchanged"
    );
    // Restoring the endpoint cannot resume a runner that observed mixed epochs.
    corpus.state.lock().unwrap().mode.clear();
    assert!(matches!(runner.tick(), Err(RunError::Incident)));
    assert_eq!(
        persisted(),
        before,
        "{mode}: a halted continuation cannot write SQL"
    );
}

#[test]
fn external_runner_genesis_change_during_exact_t_joint_capture_refuses_frontier() {
    assert_external_candidate_refuses_late_genesis_change("genesis_after_joint_accounts");
}

#[test]
fn external_runner_genesis_change_during_exact_t_trailing_census_refuses_frontier() {
    assert_external_candidate_refuses_late_genesis_change("genesis_after_trailing_census");
}

#[test]
fn devnet_unsigned_cli_checks_native_origin_before_provider_writer_or_listener() {
    use flashpoint_keeper::indexer::run::{cli, RunError};
    let fixture = PublicFixture::new();
    let db = fixture.dir.join("unsigned-preflight.sqlite");
    let origin = fixture.dir.join("public.origin.json");
    let catalog =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research/fp005/catalog.json");
    let result = cli([
        "serve",
        "--devnet-unsigned",
        "--rpc-url",
        "https://api.devnet.solana.com",
        "--db",
        db.to_str().unwrap(),
        "--origin-manifest",
        origin.to_str().unwrap(),
        "--bind",
        "127.0.0.1:0",
        "--web-origin",
        "http://127.0.0.1:5173",
        "--replay-catalog",
        catalog.to_str().unwrap(),
        "--admission-window-slots",
        "20",
        "--run-id",
        "7",
        "--match",
        "england-argentina-2026",
        "--ticks",
        "1",
        "--poll-ms",
        "1",
    ]
    .into_iter()
    .map(Into::into)
    .collect());
    assert!(
        matches!(result, Err(RunError::Origin)),
        "valid explicit selection must reach native preflight: {result:?}"
    );
    assert!(
        !db.exists(),
        "invalid native origin must refuse before the existing writer"
    );
    assert!(
        fixture.requests.lock().unwrap().is_empty(),
        "preflight must not call the local corpus or public provider"
    );
}

#[test]
fn devnet_public_config_cli_requires_native_origin_before_output_writer_or_listener() {
    use flashpoint_keeper::indexer::run::{cli, RunError};
    let fixture = PublicFixture::new();
    let db = fixture.dir.join("public-output-preflight.sqlite");
    let output = fixture.dir.join("fp005-public-config.json");
    let origin = fixture.dir.join("public.origin.json");
    let catalog =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research/fp005/catalog.json");
    let result = cli([
        "serve",
        "--devnet-unsigned",
        "--rpc-url",
        "https://api.devnet.solana.com",
        "--public-config-output",
        output.to_str().unwrap(),
        "--db",
        db.to_str().unwrap(),
        "--origin-manifest",
        origin.to_str().unwrap(),
        "--bind",
        "127.0.0.1:0",
        "--web-origin",
        "http://127.0.0.1:5173",
        "--replay-catalog",
        catalog.to_str().unwrap(),
        "--admission-window-slots",
        "20",
        "--run-id",
        "7",
        "--match",
        "england-argentina-2026",
        "--ticks",
        "1",
        "--poll-ms",
        "1",
    ]
    .into_iter()
    .map(Into::into)
    .collect());
    assert!(
        matches!(result, Err(RunError::Origin)),
        "explicit public output must reach native origin preflight: {result:?}"
    );
    assert!(!output.exists());
    assert!(!db.exists());
    assert!(fixture.requests.lock().unwrap().is_empty());
}

fn canonical_contract_runner_manifest(
    corpus: &ExternalRpcCorpus,
) -> flashpoint_keeper::indexer::history::OriginManifest {
    use flashpoint_keeper::indexer::history::{
        OriginProof, RuntimeSemanticsBodyV1, SourceContractBodyV1,
    };
    let mut manifest = corpus.fixture.manifest.clone();
    manifest.version = 3;
    let OriginProof::ExternalArchiveGenesis {
        declaration: d,
        profile,
        ..
    } = &mut manifest.proof
    else {
        panic!("external fixture");
    };
    d.source_contract_digest = SourceContractBodyV1::supported(d).digest().unwrap();
    d.runtime_semantics_digest = RuntimeSemanticsBodyV1::supported(d, profile.elf_digest)
        .digest()
        .unwrap();
    manifest
}

#[test]
fn external_runner_canonical_contract_bodies_do_not_activate_financial_prefix() {
    use flashpoint_keeper::indexer::run::Runner;
    let corpus = ExternalRpcCorpus::new();
    let manifest = canonical_contract_runner_manifest(&corpus);
    let mut runner = Runner::open_external_observation(
        LoopbackRpc::new(&corpus.url, RpcLimits::default()).unwrap(),
        &corpus.db(),
        manifest,
    )
    .unwrap();
    let mut report = json!(null);
    for _ in 0..9 {
        report = runner.tick().unwrap();
    }
    assert_eq!(
        report["external_preparation"]["disposition"],
        "model_candidate"
    );
    assert_eq!(
        report["external_preparation"]["source_runtime_admission"],
        "unknown"
    );
    assert_eq!(report["external_preparation"]["activation"], "unavailable");
    assert_eq!(report["as_of"], "0");
    assert_eq!(
        report["external_preparation"]["native_exchange_provenance"]["relevant_transactions"],
        "5"
    );
    let snapshot = runner.store().index_snapshot().unwrap();
    assert_eq!(snapshot.watermark, 0);
    assert!(
        snapshot.cursor.is_empty()
            && snapshot.coverage.is_empty()
            && snapshot.census.is_empty()
            && snapshot.vaults.is_empty()
    );
}

#[test]
fn external_runner_canonical_contract_restart_drift_preserves_durable_prefix() {
    use flashpoint_keeper::indexer::{
        history::{OriginProof, RuntimeSemanticsBodyV1, SourceContractBodyV1},
        run::Runner,
    };
    for field in ["source", "runtime", "pin", "elf"] {
        let corpus = ExternalRpcCorpus::new();
        let mut manifest = canonical_contract_runner_manifest(&corpus);
        let binding = flashpoint_keeper::indexer::store::IndexBinding {
            manifest_digest: flashpoint_keeper::indexer::history::manifest_digest(&manifest),
            ..corpus.fixture.binding.clone()
        };
        let mut runner = Runner::open_external_observation(
            LoopbackRpc::new(&corpus.url, RpcLimits::default()).unwrap(),
            &corpus.db(),
            manifest.clone(),
        )
        .unwrap();
        for _ in 0..5 {
            runner.tick().unwrap();
        }
        drop(runner);
        let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
        let before = store.index_snapshot().unwrap();
        let frontier = store
            .external_origin_frontier(&binding)
            .unwrap()
            .unwrap()
            .digest();
        drop(store);
        let OriginProof::ExternalArchiveGenesis {
            declaration: d,
            profile,
            ..
        } = &mut manifest.proof
        else {
            unreachable!()
        };
        match field {
            "source" => d.source_contract_digest[0] ^= 1,
            "runtime" => d.runtime_semantics_digest[0] ^= 1,
            "pin" => {
                d.pinned_slot += 1;
                d.source_contract_digest = SourceContractBodyV1::supported(d).digest().unwrap();
                d.runtime_semantics_digest =
                    RuntimeSemanticsBodyV1::supported(d, profile.elf_digest)
                        .digest()
                        .unwrap();
            }
            _ => {
                profile.elf_digest[0] ^= 1;
                d.runtime_semantics_digest =
                    RuntimeSemanticsBodyV1::supported(d, profile.elf_digest)
                        .digest()
                        .unwrap();
            }
        }
        let result = Runner::open_external_observation(
            LoopbackRpc::new(&corpus.url, RpcLimits::default()).unwrap(),
            &corpus.db(),
            manifest,
        );
        assert!(result.is_err(), "{field} drift must refuse");
        drop(result);
        let store = flashpoint_keeper::store::Store::open(&corpus.db()).unwrap();
        assert_eq!(store.index_snapshot().unwrap(), before, "{field}");
        assert_eq!(
            store
                .external_origin_frontier(&binding)
                .unwrap()
                .unwrap()
                .digest(),
            frontier,
            "{field}"
        );
    }
}
