//! Actual localhost/SBF quote acceptance; the probe crosses the generated SDK boundary.
use serde_json::Value;
use std::{path::PathBuf, process::Command, sync::OnceLock};
fn cached_result<T>(
    cache: &OnceLock<Result<T, String>>,
    initialize: impl FnOnce() -> Result<T, String>,
) -> &Result<T, String> {
    cache.get_or_init(initialize)
}
fn proof() -> &'static Value {
    static REPORT: OnceLock<Result<Value, String>> = OnceLock::new();
    cached_result(&REPORT, || {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let root = manifest
            .parent()
            .and_then(|parent| parent.parent())
            .ok_or_else(|| "quote fixture repository root unavailable".to_owned())?
            .to_path_buf();
        let bin = std::env::var("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| root.join("target"))
            .join("debug/web_fixture");
        if !bin.is_file() {
            return Err("actual web quote fixture not implemented".to_owned());
        }
        let mut probe = Command::new("/usr/bin/python3");
        probe.current_dir(&root).args([
            "-B",
            "tools/fp003/quote_probe.py",
            "--localhost-only",
            "--check",
            "--json",
        ]);
        if cfg!(all(
            target_os = "linux",
            target_env = "gnu",
            target_arch = "x86_64",
            target_pointer_width = "64"
        )) {
            // The tracked Mac report pins another ELF; Linux checks its own
            // report against the same $SBF_OUT_DIR build every consumer uses.
            probe.args(["--report", ".local/fp003/quote-admission-linux.json"]);
        }
        let out = probe
            .output()
            .map_err(|error| format!("actual quote probe launch failed: {error}"))?;
        if !out.status.success() {
            return Err(format!(
                "actual quote probe failed: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        serde_json::from_slice(&out.stdout)
            .map_err(|error| format!("invalid bounded public quote proof: {error}"))
    })
    .as_ref()
    .unwrap_or_else(|error| panic!("{error}"))
}
#[test]
fn unsigned_rpc_quote_matches_sbf_poststate() {
    let report = proof();
    assert_eq!(report["n"], 12);
    assert_eq!(report["evidence_class"], "simulated");
    let cases = report["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 12);
    for case in cases {
        assert_eq!(case["actual_poststate"], true);
        assert_eq!(case["versions"].as_array().unwrap().len(), 2);
        assert_eq!(case["signature_length"], 64);
    }
}
#[test]
fn first_buy_setup_and_referral_are_exact() {
    let cases = proof()["cases"].as_array().unwrap();
    for k in [2, 3, 8] {
        for repeat in [false, true] {
            for referral in [false, true] {
                assert_eq!(
                    cases
                        .iter()
                        .filter(|c| c["k"] == k
                            && c["repeat"] == repeat
                            && c["referral"] == referral)
                        .count(),
                    1
                );
            }
        }
    }
}
#[test]
fn failed_missing_foreign_or_duplicate_event_is_not_quote() {
    let negatives = proof()["negative_cases"].as_array().unwrap();
    for name in [
        "failed",
        "missing",
        "foreign",
        "duplicate",
        "truncated",
        "metadata",
    ] {
        assert!(
            negatives
                .iter()
                .any(|c| c["id"] == name && c["rejected"] == true),
            "missing actual-metadata negative {name}"
        );
    }
}
#[test]
fn stale_paused_or_bad_identity_cannot_quote() {
    let negatives = proof()["negative_cases"].as_array().unwrap();
    for name in ["stale", "paused", "deadline", "missingfunds", "identity"] {
        assert!(
            negatives
                .iter()
                .any(|c| c["id"] == name && c["rejected"] == true),
            "missing source/account negative {name}"
        );
    }
}
#[test]
fn ceil_minshares_never_weakens_bps() {
    for case in proof()["cases"].as_array().unwrap() {
        let shares: u128 = case["shares"].as_str().unwrap().parse().unwrap();
        let sensitivity = case["sensitivity"].as_array().unwrap();
        assert_eq!(sensitivity.len(), 5);
        for row in sensitivity {
            let bps = row["bps"].as_u64().unwrap() as u128;
            let minimum: u128 = row["min_shares"].as_str().unwrap().parse().unwrap();
            assert_eq!(minimum, (shares * (10000 - bps) + 9999) / 10000);
            assert_eq!(row["simulated"], true);
        }
    }
}
#[test]
fn nonloopback_probe_refused_and_child_cleanup_runs() {
    assert_eq!(proof()["cleanup"], true);
    assert_eq!(proof()["loopback_only"], true);
}

#[test]
fn failed_probe_result_is_initialized_once() {
    use std::{
        cell::Cell,
        panic::{catch_unwind, AssertUnwindSafe},
    };
    let cache: OnceLock<Result<(), String>> = OnceLock::new();
    let calls = Cell::new(0);
    for _ in 0..3 {
        let result = catch_unwind(AssertUnwindSafe(|| {
            cached_result(&cache, || {
                calls.set(calls.get() + 1);
                Err("synthetic probe failure".to_owned())
            })
        }));
        if let Ok(value) = result {
            assert_eq!(value.as_ref().unwrap_err(), "synthetic probe failure");
        }
    }
    assert_eq!(calls.get(), 1, "failed proof must not restart the probe");
    assert!(cache.get().is_some(), "failure must remain cached");
}
#[test]
fn successful_probe_result_is_initialized_once() {
    use std::cell::Cell;
    let cache = OnceLock::new();
    let calls = Cell::new(0);
    for _ in 0..3 {
        assert_eq!(
            cached_result(&cache, || {
                calls.set(calls.get() + 1);
                Ok(12)
            }),
            &Ok(12)
        );
    }
    assert_eq!(calls.get(), 1);
}
