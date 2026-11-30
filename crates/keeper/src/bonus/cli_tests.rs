use super::*;
use crate::indexer::store::IndexBinding;
use market_client::cu;
use market_client::transaction::{expected_message, restore_legacy_transaction};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A directory under the test's temp dir, removed also when the test fails.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "fp064-bonus-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
    /// A throwaway keypair file in the Solana CLI format.
    fn keypair(&self, keypair: &Keypair) -> PathBuf {
        let path = self.path("cranker.json");
        fs::write(
            &path,
            serde_json::to_vec(&keypair.to_bytes().to_vec()).unwrap(),
        )
        .unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MARKET: &str = "0202020202020202020202020202020202020202020202020202020202020202";
const GENESIS: &str = "0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a";

fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

fn base(command: &str) -> Vec<&str> {
    vec![
        command,
        "--rpc",
        "http://127.0.0.1:8899/",
        "--market",
        MARKET,
        "--keypair",
        "k.json",
    ]
}

fn with<'a>(command: &'a str, extra: &[&'a str]) -> Vec<OsString> {
    let mut words = base(command);
    words.extend_from_slice(extra);
    args(&words)
}

#[test]
fn each_command_takes_its_chain_source_and_a_bounded_price() {
    let crank = parse(with("crank", &["--db", "index.db"])).unwrap();
    assert_eq!(
        (crank.command, crank.market_id, crank.chain, crank.cu_price),
        (
            Command::Crank,
            [2; 32],
            ChainSource::Index(PathBuf::from("index.db")),
            0
        )
    );
    assert_eq!(crank.keypair, PathBuf::from("k.json"));
    let enable = parse(with(
        "enable",
        &["--genesis", GENESIS, "--cu-price", "1000"],
    ))
    .unwrap();
    assert_eq!(
        (enable.command, enable.chain, enable.cu_price),
        (Command::Enable, ChainSource::Genesis([10; 32]), 1_000)
    );
    let fallback = parse(with("fallback", &["--db", "index.db"])).unwrap();
    assert_eq!(fallback.command, Command::Fallback);
    let max = MAX_CU_PRICE.to_string();
    assert_eq!(
        parse(with("crank", &["--db", "i", "--cu-price", &max]))
            .unwrap()
            .cu_price,
        MAX_CU_PRICE
    );
}

// inventory: negative
#[test]
fn malformed_or_unsafe_arguments_are_refused_before_any_access() {
    let over = (MAX_CU_PRICE + 1).to_string();
    let refused: Vec<Vec<OsString>> = vec![
        args(&[]),
        args(&["sweep"]),
        // The crank needs the index; it never takes a bare genesis.
        with("crank", &[]),
        with("crank", &["--genesis", GENESIS]),
        with("crank", &["--db", "i", "--genesis", GENESIS]),
        with("enable", &[]),
        with("enable", &["--db", "i", "--genesis", GENESIS]),
        with("fallback", &["--genesis", &"0".repeat(64)]),
        with("enable", &["--genesis", &GENESIS.to_uppercase()]),
        with("enable", &["--genesis", &GENESIS[..62]]),
        with("crank", &["--db", "i", "--db", "j"]),
        with("crank", &["--db", "i", "--payer", "x"]),
        with("crank", &["--db"]),
        with("crank", &["--db", "i", "--cu-price", "01"]),
        with("crank", &["--db", "i", "--cu-price", "-1"]),
        with("crank", &["--db", "i", "--cu-price", &over]),
        // Mutations go to an explicit loopback endpoint only.
        args(&[
            "crank",
            "--rpc",
            "http://api.devnet.solana.com:8899/",
            "--market",
            MARKET,
            "--keypair",
            "k.json",
            "--db",
            "i",
        ]),
        args(&[
            "crank",
            "--market",
            MARKET,
            "--keypair",
            "k.json",
            "--db",
            "i",
        ]),
        args(&[
            "crank",
            "--rpc",
            "http://127.0.0.1:8899/",
            "--market",
            &MARKET[2..],
            "--keypair",
            "k.json",
            "--db",
            "i",
        ]),
        args(&[
            "crank",
            "--rpc",
            "http://127.0.0.1:8899/",
            "--market",
            MARKET,
            "--db",
            "i",
        ]),
    ];
    for words in refused {
        assert_eq!(
            parse(words.clone()).err(),
            Some(CliError::Arguments),
            "{words:?}"
        );
    }
    // A refusal names a category and touches no file: the keypair path here
    // does not exist, and the arguments fail first.
    assert_eq!(
        cli(with("crank", &["--cu-price", "1"])),
        CliEnd::Refused("keeper bonus refused: Arguments".to_owned())
    );
}

// inventory: negative
#[test]
fn the_price_cap_bounds_the_priority_fee_of_every_signed_packet() {
    // The runtime charges the price on the requested limit, rounded up.
    assert_eq!(priority_fee(1, 1), 1);
    assert_eq!(priority_fee(1_000_000, 1_400_000), 1_400_000);
    assert_eq!(MAX_SIGNED_LIMIT, cu::BONUS_BATCH);
    for limit in [
        cu::BONUS_BATCH,
        cu::ENABLE_LATE_BONUS,
        cu::CLOSE_BONUS_PASS,
        cu::BONUS_FALLBACK,
    ] {
        assert!(priority_fee(MAX_CU_PRICE, limit) <= u128::from(MAX_PRIORITY_FEE_LAMPORTS));
    }
    assert!(
        priority_fee(MAX_CU_PRICE + 1, MAX_SIGNED_LIMIT) > u128::from(MAX_PRIORITY_FEE_LAMPORTS)
    );
    // One micro-lamport above the cap is refused; the cap itself is accepted.
    let above = (MAX_CU_PRICE + 1).to_string();
    assert_eq!(
        parse(with("crank", &["--db", "i", "--cu-price", &above])).err(),
        Some(CliError::Arguments)
    );
    let cap = MAX_CU_PRICE.to_string();
    assert_eq!(
        parse(with("crank", &["--db", "i", "--cu-price", &cap])).err(),
        None
    );
}

#[test]
fn a_cli_keypair_file_signs_the_built_message() {
    let scratch = Scratch::new();
    let keypair = Keypair::new_from_array([5; 32]);
    let mut signer = KeypairSigner::read(&scratch.keypair(&keypair)).unwrap();
    let payer = PacketSigner::pubkey(&signer);
    assert_eq!(payer.to_bytes(), keypair.pubkey().to_bytes());
    let message = expected_message([4; 32].into(), &payer, &[], 1_000, 0);
    let packet = signer.sign(&message).unwrap();
    assert!(restore_legacy_transaction(&packet, &message).is_ok());
}

// inventory: negative
#[test]
fn a_keypair_file_that_is_not_a_plain_matching_key_is_refused() {
    let scratch = Scratch::new();
    let keypair = Keypair::new_from_array([5; 32]);
    let good = scratch.keypair(&keypair);
    let refused = |path: &Path| KeypairSigner::read(path).err();
    assert_eq!(
        refused(&scratch.path("missing.json")),
        Some(CliError::Keypair)
    );
    assert_eq!(refused(&scratch.0), Some(CliError::Keypair));
    #[cfg(unix)]
    {
        let link = scratch.path("link.json");
        std::os::unix::fs::symlink(&good, &link).unwrap();
        assert_eq!(refused(&link), Some(CliError::Keypair));
    }
    let mut bytes = keypair.to_bytes().to_vec();
    bytes[40] ^= 1;
    let mismatched = scratch.path("mismatched.json");
    fs::write(&mismatched, serde_json::to_vec(&bytes).unwrap()).unwrap();
    assert_eq!(refused(&mismatched), Some(CliError::Keypair));
    let short = scratch.path("short.json");
    fs::write(&short, serde_json::to_vec(&bytes[..32]).unwrap()).unwrap();
    assert_eq!(refused(&short), Some(CliError::Keypair));
    let text = scratch.path("text.json");
    fs::write(&text, b"not a keypair").unwrap();
    assert_eq!(refused(&text), Some(CliError::Keypair));
    // A valid key padded past 1 KiB is refused by size alone; padded to
    // exactly 1 KiB it is read.
    let padded = |len: usize| {
        let mut text = serde_json::to_vec(&keypair.to_bytes().to_vec()).unwrap();
        text.resize(len, b' ');
        text
    };
    let large = scratch.path("large.json");
    fs::write(&large, padded(1_025)).unwrap();
    assert_eq!(refused(&large), Some(CliError::Keypair));
    let edge = scratch.path("edge.json");
    fs::write(&edge, padded(1_024)).unwrap();
    assert!(KeypairSigner::read(&edge).is_ok());
    // A huge sparse file is refused by its size before it is read.
    let sparse = scratch.path("sparse.json");
    fs::File::create(&sparse).unwrap().set_len(1 << 32).unwrap();
    assert_eq!(refused(&sparse), Some(CliError::Keypair));
    // A device is not a key file, and an endless one is never read to the end.
    #[cfg(unix)]
    assert_eq!(refused(Path::new("/dev/zero")), Some(CliError::Keypair));
    assert!(KeypairSigner::read(&good).is_ok());
}

// inventory: negative
#[test]
fn the_index_must_exist_and_be_bound_to_this_program() {
    let scratch = Scratch::new();
    // An explicit genesis needs no index.
    assert_eq!(
        chain_inputs(&ChainSource::Genesis([9; 32]), &[2; 32], false),
        Ok(([9; 32], Records::NotNeeded))
    );
    // A missing index is refused and not created.
    let missing = scratch.path("missing.db");
    assert_eq!(
        chain_inputs(&ChainSource::Index(missing.clone()), &[2; 32], true),
        Err(CliError::Storage)
    );
    assert!(!missing.exists());
    assert_eq!(
        chain_inputs(&ChainSource::Index(scratch.0.clone()), &[2; 32], true),
        Err(CliError::Storage)
    );
    // A path that names an existing file that is not an SQLite database is
    // refused untouched: no schema is written and no writer lock appears.
    for (name, content) in [
        ("empty.db", &b""[..]),
        (
            "notes.txt",
            &b"these are notes, not an index database\n"[..],
        ),
    ] {
        let path = scratch.path(name);
        fs::write(&path, content).unwrap();
        assert_eq!(
            chain_inputs(&ChainSource::Index(path.clone()), &[2; 32], true),
            Err(CliError::Storage)
        );
        assert_eq!(fs::read(&path).unwrap(), content);
        assert!(!scratch.path(&format!("{name}.writer-lock")).exists());
    }
    // Another tool's SQLite databases, one with a WAL table and one with no
    // tables, are refused byte for byte untouched and get no lock file.
    for (name, setup) in [
        (
            "app.sqlite",
            "PRAGMA journal_mode=WAL; CREATE TABLE notes(x); INSERT INTO notes VALUES (1);",
        ),
        ("bare.sqlite", "PRAGMA user_version=7;"),
    ] {
        let path = scratch.path(name);
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(setup).unwrap();
        drop(conn);
        let before = fs::read(&path).unwrap();
        assert_eq!(&before[..16], SQLITE_HEADER);
        assert_eq!(
            chain_inputs(&ChainSource::Index(path.clone()), &[2; 32], true),
            Err(CliError::Storage)
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(!scratch.path(&format!("{name}.writer-lock")).exists());
    }
    // A store without an index is refused.
    let db = scratch.path("plain.db");
    drop(Store::open(&db).unwrap());
    assert_eq!(
        chain_inputs(&ChainSource::Index(db), &[2; 32], false),
        Err(CliError::Storage)
    );
    // An index bound to another program has no genesis for this one.
    let index = |name: &str, program: [u8; 32]| {
        let db = scratch.path(name);
        let mut store = Store::open(&db).unwrap();
        store
            .migrate_index(&IndexBinding {
                genesis: [8; 32],
                program,
                abi_digest: [4; 32],
                manifest_digest: [5; 32],
            })
            .unwrap();
        db
    };
    let other = index("other.db", [6; 32]);
    assert_eq!(
        chain_inputs(&ChainSource::Index(other), &[2; 32], false),
        Err(CliError::Binding)
    );
    let zero = scratch.path("zero.db");
    Store::open(&zero)
        .unwrap()
        .migrate_index(&IndexBinding {
            genesis: [0; 32],
            program: market_client::ID.to_bytes(),
            abi_digest: [4; 32],
            manifest_digest: [5; 32],
        })
        .unwrap();
    assert_eq!(
        chain_inputs(&ChainSource::Index(zero), &[2; 32], false),
        Err(CliError::Binding)
    );
    // A bound index gives its genesis. An empty one has no records for the
    // crank, which can then still close its pass on a final market. The
    // writer lock is free again after each read.
    let db = index("index.db", market_client::ID.to_bytes());
    assert_eq!(
        chain_inputs(&ChainSource::Index(db.clone()), &[2; 32], false),
        Ok(([8; 32], Records::NotNeeded))
    );
    assert_eq!(
        chain_inputs(&ChainSource::Index(db.clone()), &[2; 32], true),
        Ok(([8; 32], Records::Unavailable))
    );
    // While another process (here: another handle) holds the writer lock,
    // as `keeper index serve` does, the command is refused.
    let held = Store::open(&db).unwrap();
    assert_eq!(
        chain_inputs(&ChainSource::Index(db.clone()), &[2; 32], false),
        Err(CliError::Storage)
    );
    drop(held);
    #[cfg(unix)]
    {
        let link = scratch.path("link.db");
        std::os::unix::fs::symlink(&db, &link).unwrap();
        assert_eq!(
            chain_inputs(&ChainSource::Index(link), &[2; 32], false),
            Err(CliError::Storage)
        );
    }
    assert!(Store::open(&db).is_ok());
}

#[test]
fn the_report_names_every_fee_paying_transaction_and_the_packet_in_flight() {
    let report = Report {
        outcome: Err(BonusCliError::Unconfirmed {
            signature: [7; 64],
            cause: Some(crate::rpc::RpcError::Timeout),
        }),
        sent: vec![SentStep {
            kind: "bonus_batch",
            signature: [1; 64],
            simulated_units: 120_000,
            limit: 300_000,
        }],
        failed: vec![FailedStep {
            kind: "close_bonus_pass",
            signature: [2; 64],
            code: None,
        }],
    };
    let value: Value =
        serde_json::from_str(&report_json(Command::Crank, &Records::Unavailable, &report)).unwrap();
    assert_eq!(
        value,
        json!({
            "command": "crank",
            "outcome": {
                "error": "unconfirmed",
                "signature": bs58::encode([7; 64]).into_string(),
                "cause": "Timeout",
            },
            "sent": [{
                "kind": "bonus_batch",
                "signature": bs58::encode([1; 64]).into_string(),
                "simulated_units": 120_000,
                "limit": 300_000,
            }],
            "failed": [{
                "kind": "close_bonus_pass",
                "signature": bs58::encode([2; 64]).into_string(),
                "code": null,
            }],
            "records": "unavailable",
        })
    );
    let done = Report {
        outcome: Ok(Outcome::Waiting),
        sent: Vec::new(),
        failed: Vec::new(),
    };
    assert_eq!(
        report_json(Command::Fallback, &Records::NotNeeded, &done),
        r#"{"command":"fallback","failed":[],"outcome":"waiting","sent":[]}"#
    );
}
