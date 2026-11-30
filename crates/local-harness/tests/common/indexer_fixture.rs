//! Thin consumer of FP003's sole validator/RAM-wallet process and production CLI.
use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
use base64::{engine::general_purpose::STANDARD, Engine};
use bincode::Options;
use flashpoint_keeper::{
    indexer::{
        accounting::AccountingProjection,
        codec::{decode_event, EventKind},
        history,
        run::{abi_digest, read_manifest},
        store::IndexSnapshot,
    },
    rpc::{AccountSnapshot, Commitment, LoopbackRpc, RpcError, RpcLimits, SignatureSnapshot},
    store::Store,
};
use market_client::{accounts, instruction, state, ID};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use solana_instruction::Instruction;
use solana_message::Message;
use solana_pubkey::Pubkey;
use solana_transaction::{versioned::VersionedTransaction, Transaction};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const MONEY_SCHEMA: &str = "flashpoint.fp003.money/v1";
pub const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub const MAX_FRAME: usize = 16 * 1024 * 1024;
type Result<T> = std::result::Result<T, &'static str>;
const SCENARIOS: [&str; 6] = [
    "equalizer_yes",
    "equalizer_no",
    "next_goal_a",
    "next_goal_b",
    "next_goal_none",
    "void_false_premise",
];

pub fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(target_os="linux")]
pub const ACCEPTANCE_REPORT_PATH: &str = ".local/fp004/acceptance.json";
#[cfg(not(target_os="linux"))]
pub const ACCEPTANCE_REPORT_PATH: &str = "reports/fp004/acceptance.json";
fn acceptance_report_path(os: &str) -> Result<&'static str> {
    match os {
        "linux" => Ok(".local/fp004/acceptance.json"),
        "macos" => Ok("reports/fp004/acceptance.json"),
        _ => Err("acceptance_unsupported_platform"),
    }
}
#[cfg(test)]
pub fn acceptance_report_path_for_test(os: &str) -> Result<&'static str> {
    acceptance_report_path(os)
}
const RUNTIME_CASES: [&str; 3] = [
    "direct_success_and_failed_receipts_separated",
    "missing_origin_or_stream_stays_incomplete",
    "disabled_runner_or_rebuild_only_is_red",
];
fn acceptance_contract(id: &str) -> Result<(Value, Value)> {
    match id {
        "direct_success_and_failed_receipts_separated" => Ok((
            json!({"markets":6,"wallets":3,"buys":36,"positions":18,"settlements":18,"referral_claims":1,"failed_receipts":1,"event_routes":12,"failed_events":0,"claim_simulation_refusals":2,"original_claim_resends":2}),
            json!([
                "controlled_origin_before_init",
                "independent_buy_and_settlement_spl",
                "all_original_signatures_ingested",
                "finalized_failed_cpi_no_account_effects_or_events",
                "exact_owner_profit_roi_void_zero_unclaimed",
                "claim_does_not_change_profit",
                "claim_once_two_simulation_refusals_and_two_original_resends",
                "all_twelve_event_routes",
                "native_rebuild_preserves_accounts_receipts_and_exact_accounting",
                "exact_native_counters",
                "keeper_exit",
                "owned_scratch_cleanup",
                "fixture_close_and_exit"
            ]),
        )),
        "missing_origin_or_stream_stays_incomplete" => Ok((
            json!({"direct_buys":2,"restarts":1}),
            json!([
                "unknown_origin_never_complete",
                "unknown_amounts_are_null",
                "direct_without_session_ingested",
                "restart_preserves_prefix_and_binding",
                "restart_advances_cursor",
                "keeper_exit",
                "owned_scratch_cleanup",
                "fixture_close_and_exit"
            ]),
        )),
        "disabled_runner_or_rebuild_only_is_red" => Ok((
            json!({"direct_buys":2,"restarts":1}),
            json!([
                "initial_direct_prefix",
                "disabled_runner_cannot_ingest",
                "unchanged_disabled_snapshot",
                "resumed_runner_ingests_external_direct",
                "keeper_exit",
                "owned_scratch_cleanup",
                "fixture_close_and_exit"
            ]),
        )),
        _ => Err("acceptance_unknown_case"),
    }
}
fn json_sha(value: &Value) -> Result<String> {
    Ok(sha(
        &serde_json::to_vec(value).map_err(|_| "acceptance_digest")?
    ))
}
fn sha_text(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
pub fn acceptance_case(
    id: &str,
    counts: Value,
    source_pins: Value,
    probes: Value,
    cleanup: bool,
) -> Result<Value> {
    let (expected, assertions) = acceptance_contract(id)?;
    if counts != expected
        || !cleanup
        || !probes.is_object()
        || !sha_text(&probes["snapshot_sha256"])
        || (id == RUNTIME_CASES[0]
            && (probes["rebuild_snapshot_sha256"] != probes["snapshot_sha256"]
                || validate_claim_once_proofs(&probes["claim_once"]).is_err()))
        || source_pins["program"] != ID.to_string()
        || [
            "fixture_binary_sha256",
            "keeper_binary_sha256",
            "elf_sha256",
            "abi_sha256",
        ]
        .iter()
        .any(|name| !sha_text(&source_pins[*name]))
    {
        return Err("acceptance_counts_sources_probes_or_cleanup");
    }
    let mut case = json!({"id":id,"evidence_class":"simulated","n":1,"counts":counts,
        "assertions":assertions,"source_pins":source_pins,"probes":probes,"cleanup":"confirmed"});
    case["proof_sha256"] = json!(json_sha(&case)?);
    Ok(case)
}
fn validate_case(case: &Value) -> Result<()> {
    let expected = acceptance_case(
        text(case, "id")?,
        case["counts"].clone(),
        case["source_pins"].clone(),
        case["probes"].clone(),
        case["cleanup"] == "confirmed",
    )?;
    if *case != expected {
        return Err("acceptance_case_digest_or_contract");
    }
    Ok(())
}
fn acceptance_sources() -> String {
    let mut bytes = include_bytes!("../indexer_direct_e2e.rs").to_vec();
    bytes.extend_from_slice(include_bytes!("indexer_fixture.rs"));
    sha(&bytes)
}
fn required_core_families() -> Value {
    // These are requirements, never evidence inferred from source existence.
    // A separate native-gate evidence consumer must bind observed test results.
    let mut families = Vec::new();
    macro_rules! family {
        ($id:literal, $source:literal, [$($test:literal),+]) => {{
            let tests = json!([$($test),+]);
            let source_sha256 = sha(include_bytes!(concat!("../../../keeper/", $source)));
            families.push(json!({"id":$id,"status":"required","evidence_class":"simulated","n":0,
                "source":concat!("crates/keeper/", $source),"source_sha256":source_sha256,"required_tests":tests}));
        }};
    }
    family!(
        "failed/spoof",
        "src/indexer/transaction.rs",
        [
            "indexer::transaction::tests::failed_tx_valid_cpi_ignored",
            "indexer::transaction::tests::version_and_identity_refused"
        ]
    );
    family!(
        "CPI identity",
        "src/indexer/transaction.rs",
        [
            "indexer::transaction::tests::nested_multiple_and_foreign",
            "indexer::transaction::tests::invalid_indices_and_ancestry"
        ]
    );
    family!(
        "version/loaded index",
        "src/indexer/transaction.rs",
        [
            "indexer::transaction::tests::legacy_v0_v1_differentiated",
            "indexer::transaction::tests::loaded_indexes_runtime_order",
            "indexer::transaction::tests::v1_config_and_alt_refused"
        ]
    );
    family!(
        "duplicate/conflict",
        "tests/indexer_store.rs",
        [
            "physical_duplicate_noop_semantic_collision_and_payload_conflict_atomic",
            "finalized_receipt_conflict_without_events_is_atomic"
        ]
    );
    family!(
        "same slot/null/pruning",
        "tests/indexer_history.rs",
        [
            "same_slot_tails_kept",
            "pruned_or_null_prefix_blocks_watermark"
        ]
    );
    family!(
        "origin/whole market/middle-tail/sweep gap",
        "tests/indexer_history.rs",
        [
            "empty_page_without_origin_not_complete",
            "whole_unknown_market_found_by_census",
            "complete_prefix_and_missing_middle_tail"
        ]
    );
    family!(
        "confirmed retraction/promotion",
        "tests/indexer_store.rs",
        [
            "confirmed_disappearance_retracts_and_updates_snapshot_count",
            "confirmed_fork_promotes_changed_slot_sequence_once_and_retracts_audit"
        ]
    );
    family!(
        "SQL crash/chain/schema",
        "tests/indexer_restart.rs",
        [
            "restart_before_after_commit_preserves_prefix",
            "reopen_refuses_changed_chain_binding",
            "reopen_refuses_schema_drift_without_repair"
        ]
    );
    family!(
        "precision/overflow",
        "tests/indexer_accounting.rs",
        [
            "unsignedmax_negativeprofit_roundtrip",
            "overflow_not_saturated",
            "aggregate_overflow_not_saturated"
        ]
    );
    family!(
        "owner/recipient",
        "tests/indexer_accounting.rs",
        ["sweep_without_subject_seq_reconciled_and_recipient_not_owner"]
    );
    family!(
        "VOID/zero/unclaimed",
        "tests/indexer_accounting.rs",
        [
            "unclaimed_and_claimed_same_profit_once",
            "void_excluded_roi",
            "zero_denominator_null"
        ]
    );
    family!(
        "rebuild+SPL",
        "tests/indexer_store.rs",
        [
            "rebuild_redecodes_public_receipts_and_preserves_feed_auth_meta_outbox",
            "rebuild_refuses_tampered_retained_raw_receipt"
        ]
    );
    family!(
        "direct without session/social outage",
        "tests/indexer_runner.rs",
        [
            "index_run_discovers_external_direct_tx_and_restart_resumes_cursor",
            "index_serve_borrows_auth_social_store_without_reopening_writer"
        ]
    );
    // Additional sources are attached to the same family, with exact test IDs.
    for (index, source, bytes, tests) in [
        (
            5,
            "crates/keeper/tests/indexer_accounting.rs",
            include_bytes!("../../../keeper/tests/indexer_accounting.rs").as_slice(),
            json!(["missing_positive_sweep_and_duplicate_zero_sweep_refused"]),
        ),
        (
            11,
            "crates/keeper/tests/indexer_accounting.rs",
            include_bytes!("../../../keeper/tests/indexer_accounting.rs").as_slice(),
            json!(["coupled_receipts_full_accounts_spl_store_available"]),
        ),
    ] {
        families[index]["additional_required_sources"] = json!([{"source":source,"source_sha256":sha(bytes),"required_tests":tests,"status":"required","n":0}]);
    }
    json!(families)
}
#[derive(Default)]
pub struct AcceptanceCollector {
    cases: std::collections::BTreeMap<String, Value>,
}
impl AcceptanceCollector {
    pub fn record(&mut self, case: Value) -> Result<()> {
        validate_case(&case)?;
        let id = text(&case, "id")?.to_owned();
        if self.cases.contains_key(&id) {
            return Err("acceptance_duplicate_case");
        }
        self.cases.insert(id, case);
        Ok(())
    }
    pub fn scratch(&self) -> Result<Value> {
        if self.cases.len() != 3 || RUNTIME_CASES.iter().any(|id| !self.cases.contains_key(*id)) {
            return Err("acceptance_mandatory_runtime_cases_missing");
        }
        let mut report = json!({"schema":"flashpoint.fp004.acceptance/v1","plan":"FP-004","status":"needs_native_gate_evidence",
            "evidence_class":"simulated","runtime_n":3,"source_sha256":acceptance_sources(),
            "runtime_cases":self.cases.values().collect::<Vec<_>>(),"core_families":required_core_families(),
            "external_v1_n":0,"external_x_n":0});
        report["report_sha256"] = json!(json_sha(&report)?);
        validate_acceptance_report(&report)?;
        Ok(report)
    }
}
pub fn validate_acceptance_report(report: &Value) -> Result<()> {
    let complete = report["status"] == "complete";
    if report["schema"] != "flashpoint.fp004.acceptance/v1"
        || report["plan"] != "FP-004"
        || (!complete && report["status"] != "needs_native_gate_evidence")
        || report["evidence_class"] != "simulated"
        || report["runtime_n"] != 3
        || report["source_sha256"] != acceptance_sources()
        || (!complete && report["core_families"] != required_core_families())
        || report["external_v1_n"] != 0
        || report["external_x_n"] != 0
    {
        return Err("acceptance_report_contract");
    }
    if complete {
        validate_core_observations(report)?;
    }
    let mut ids = std::collections::BTreeSet::new();
    for case in report["runtime_cases"]
        .as_array()
        .ok_or("acceptance_runtime_cases")?
    {
        validate_case(case)?;
        if !ids.insert(text(case, "id")?) {
            return Err("acceptance_duplicate_case");
        }
    }
    if ids.len() != 3 || RUNTIME_CASES.iter().any(|id| !ids.contains(id)) {
        return Err("acceptance_mandatory_runtime_cases_missing");
    }
    let mut unsigned = report.clone();
    unsigned
        .as_object_mut()
        .ok_or("acceptance_report_object")?
        .remove("report_sha256");
    if report["report_sha256"] != json_sha(&unsigned)? {
        return Err("acceptance_report_digest");
    }
    Ok(())
}
pub fn compare_acceptance_contract(fresh: &Value, old: &Value) -> Result<()> {
    validate_acceptance_report(fresh)?;
    validate_acceptance_report(old)?;
    if fresh["status"] != old["status"] {
        return Err("acceptance_completion_contract_changed");
    }
    for case in fresh["runtime_cases"]
        .as_array()
        .ok_or("acceptance_runtime_cases")?
    {
        let previous = old["runtime_cases"]
            .as_array()
            .ok_or("acceptance_runtime_cases")?
            .iter()
            .find(|v| v["id"] == case["id"])
            .ok_or("acceptance_case_missing")?;
        if previous["source_pins"] != case["source_pins"] {
            return Err("acceptance_stable_source_pin_changed");
        }
    }
    Ok(())
}
pub fn acceptance_report_mode(mode: Option<&str>) -> Result<bool> {
    match mode {
        None => Ok(false),
        Some("write-acceptance") => Ok(true),
        _ => Err("acceptance_named_report_mode_required"),
    }
}
pub fn complete_acceptance_report(report: &Value) -> Result<()> {
    validate_acceptance_report(report)?;
    if report["status"] != "complete" {
        return Err("acceptance_native_gate_evidence_required");
    }
    Ok(())
}
pub fn record_runtime_acceptance(case: Value) -> Result<()> {
    static COLLECTOR: std::sync::OnceLock<std::sync::Mutex<AcceptanceCollector>> =
        std::sync::OnceLock::new();
    let mut collector = COLLECTOR
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "acceptance_collector_poisoned")?;
    collector.record(case)?;
    if collector.cases.len() == 3 {
        let scratch = collector.scratch()?;
        let mode = std::env::var("FP004_REPORT_MODE")
            .map(Some)
            .or_else(|error| match error {
                std::env::VarError::NotPresent => Ok(None),
                _ => Err("acceptance_report_mode_encoding"),
            })?;
        acceptance_report_mode(mode.as_deref())?;
        let tmp = std::env::var_os("TMP").ok_or("acceptance_owned_tmp_required")?;
        let tmp = fs::canonicalize(&tmp).map_err(|_| "acceptance_canonical_tmp")?;
        let log_path = std::env::var_os("FP004_CORE_LOG").ok_or("acceptance_core_log_required")?;
        let log = read_acceptance_core_log(&tmp, Path::new(&log_path))?;
        let report = bind_acceptance_core_log(&scratch, &log)?;
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .ok_or("acceptance_original_repo_root")?;
        finish_acceptance_report_at(root, &report, mode.as_deref())?;
        println!("FP004 acceptance complete {}", report);
    }
    Ok(())
}
fn core_inventory() -> Result<(Value, Value)> {
    let mut sources = serde_json::Map::new();
    let mut cases = std::collections::BTreeSet::new();
    for family in required_core_families()
        .as_array()
        .ok_or("acceptance_families")?
    {
        for requirement in std::iter::once(family).chain(
            family["additional_required_sources"]
                .as_array()
                .into_iter()
                .flatten(),
        ) {
            let source = text(requirement, "source")?;
            sources.insert(source.to_owned(), requirement["source_sha256"].clone());
            for id in requirement["required_tests"]
                .as_array()
                .ok_or("acceptance_required_tests")?
            {
                if !cases.insert((
                    source.to_owned(),
                    id.as_str().ok_or("acceptance_test_id")?.to_owned(),
                )) {
                    return Err("acceptance_inventory_duplicate");
                }
            }
        }
    }
    Ok((
        Value::Object(sources),
        json!(cases
            .into_iter()
            .map(|(source, id)| json!({"source":source,"id":id}))
            .collect::<Vec<_>>()),
    ))
}
fn passed_core_families() -> Value {
    let mut families = required_core_families();
    for family in families.as_array_mut().unwrap() {
        family["status"] = json!("passed");
        family["n"] = json!(family["required_tests"].as_array().unwrap().len());
        if let Some(additional) = family["additional_required_sources"].as_array_mut() {
            for source in additional {
                source["status"] = json!("passed");
                source["n"] = json!(source["required_tests"].as_array().unwrap().len());
            }
        }
    }
    families
}
fn validate_core_observations(report: &Value) -> Result<()> {
    let (sources, cases) = core_inventory()?;
    let evidence = &report["core_log"];
    if report["core_families"] != passed_core_families()
        || report["core_n"] != cases.as_array().unwrap().len()
        || evidence["observed_cases"] != cases
        || evidence["source_sha256"] != sources
        || !sha_text(&evidence["sha256"])
    {
        return Err("acceptance_core_observation_contract");
    }
    let runs = evidence["runs"].as_array().ok_or("acceptance_core_runs")?;
    if runs.is_empty()
        || runs
            .iter()
            .any(|run| !matches!(run["n"].as_u64(), Some(n) if n > 0 && n <= MAX_FRAME as u64))
    {
        return Err("acceptance_zero_core_run");
    }
    for source in sources.as_object().unwrap().keys() {
        let count = cases
            .as_array()
            .unwrap()
            .iter()
            .filter(|case| case["source"] == *source)
            .count() as u64;
        if runs
            .iter()
            .filter(|run| run["source"] == *source)
            .map(|run| run["n"].as_u64().unwrap_or(0))
            .sum::<u64>()
            < count
        {
            return Err("acceptance_missing_core_run");
        }
    }
    Ok(())
}

// Consume the public output of the plan's existing Cargo recipes. The native
// gate and fresh review bind execution independently; this parser is no receipt.
pub fn bind_acceptance_core_log(scratch: &Value, log: &str) -> Result<Value> {
    validate_acceptance_report(scratch)?;
    if scratch["status"] != "needs_native_gate_evidence"
        || log.len() > MAX_FRAME
        || !log.ends_with('\n')
    {
        return Err("acceptance_incomplete_public_log");
    }
    let (sources, cases) = core_inventory()?;
    let required: std::collections::BTreeSet<(String, String)> = cases
        .as_array()
        .unwrap()
        .iter()
        .map(|case| {
            (
                case["source"].as_str().unwrap().to_owned(),
                case["id"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let mut observed = std::collections::BTreeSet::new();
    let mut source_rows = std::collections::BTreeSet::new();
    let mut current: Option<(String, Option<u64>, u64, u64)> = None;
    let mut runs = Vec::new();
    for line in log.lines() {
        let line = line.trim();
        if let Some(target) = line.strip_prefix("Running ") {
            if current.is_some() {
                return Err("acceptance_truncated_test_run");
            }
            let source = if target.starts_with("unittests src/lib.rs ") {
                "crates/keeper/src/indexer/transaction.rs".to_owned()
            } else if target.starts_with("tests/money_math.rs ") {
                "crates/curve-math/tests/money_math.rs".to_owned()
            } else if let Some(target) = target.strip_prefix("tests/") {
                format!(
                    "crates/keeper/tests/{}",
                    target
                        .split_whitespace()
                        .next()
                        .ok_or("acceptance_target")?
                )
            } else {
                return Err("acceptance_unknown_test_target");
            };
            current = Some((source, None, 0, 0));
        } else if let Some(row) = line.strip_prefix("running ") {
            let count = row
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .ok_or("acceptance_run_count")?;
            let (_, expected, _, _) = current.as_mut().ok_or("acceptance_unbound_test_count")?;
            if count == 0 || expected.replace(count).is_some() {
                return Err("acceptance_zero_or_duplicate_run_count");
            }
        } else if let Some(row) = line.strip_prefix("test result: ") {
            let (source, expected, seen, ignored) =
                current.take().ok_or("acceptance_unbound_test_result")?;
            let fields: Vec<_> = row.split_whitespace().collect();
            if fields.len() != 15
                || fields[0] != "ok."
                || fields[2] != "passed;"
                || fields[3] != "0"
                || fields[4] != "failed;"
                || fields[5].parse::<u64>().ok() != Some(ignored)
                || fields[6] != "ignored;"
                || fields[7] != "0"
                || fields[8] != "measured;"
                || fields[9].parse::<u64>().is_err()
                || fields[10] != "filtered"
                || fields[11] != "out;"
                || fields[12] != "finished"
                || fields[13] != "in"
                || !fields[14]
                    .strip_suffix('s')
                    .and_then(|n| n.parse::<f64>().ok())
                    .is_some_and(|n| n.is_finite() && n >= 0.0)
                || fields[1].parse::<u64>().ok() != Some(seen)
                || expected != Some(seen + ignored)
                || seen == 0
            {
                return Err("acceptance_failed_ignored_or_contradictory_result");
            }
            runs.push(json!({"source":source,"n":seen,"ignored_helpers":ignored}));
        } else if let Some(row) = line.strip_prefix("test ") {
            let (id, status) = row
                .split_once(" ... ")
                .ok_or("acceptance_malformed_test_row")?;
            let (source, expected, seen, ignored) =
                current.as_mut().ok_or("acceptance_unbound_test_row")?;
            if source == "crates/keeper/tests/indexer_restart.rs"
                && id == "crash_child"
                && status.starts_with("ignored")
                && *ignored == 0
                && expected.is_some()
            {
                *ignored += 1;
                continue;
            }
            if status != "ok" || expected.is_none() {
                return Err("acceptance_nonpass_test");
            }
            *seen += 1;
            let case = (source.clone(), id.to_owned());
            if required.contains(&case) && !observed.insert(case) {
                return Err("acceptance_duplicate_native_case");
            }
        } else if let Some((digest, source)) = line.split_once("  ") {
            if let Some(expected) = sources.get(source) {
                if expected != digest || !source_rows.insert(source.to_owned()) {
                    return Err("acceptance_wrong_or_duplicate_source_digest");
                }
            }
        }
    }
    if current.is_some()
        || observed != required
        || source_rows.len() != sources.as_object().unwrap().len()
    {
        return Err("acceptance_missing_native_observations");
    }
    let mut report = scratch.clone();
    report["status"] = json!("complete");
    report["core_families"] = passed_core_families();
    report["core_n"] = json!(cases.as_array().unwrap().len());
    report["core_log"] = json!({"sha256":sha(log.as_bytes()),"source_sha256":sources,"observed_cases":cases,"runs":runs});
    report.as_object_mut().unwrap().remove("report_sha256");
    report["report_sha256"] = json!(json_sha(&report)?);
    complete_acceptance_report(&report)?;
    Ok(report)
}

use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
fn owned_directory(root: &Path) -> Result<fs::File> {
    if !root.is_absolute()
        || fs::canonicalize(root).map_err(|_| "acceptance_canonical_root")? != root
    {
        return Err("acceptance_canonical_root");
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(root)
        .map_err(|_| "acceptance_root_directory")?;
    let meta = file.metadata().map_err(|_| "acceptance_root_metadata")?;
    if meta.uid() != unsafe { libc::geteuid() } {
        return Err("acceptance_root_owner");
    }
    Ok(file)
}
fn open_public_at(dir: &fs::File, name: &str, flags: i32) -> Result<fs::File> {
    let name = std::ffi::CString::new(name).map_err(|_| "acceptance_closed_name")?;
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
            0o600,
        )
    };
    if fd < 0 {
        return Err("acceptance_public_open");
    }
    Ok(unsafe { fs::File::from_raw_fd(fd) })
}
fn bounded_regular(file: &fs::File) -> Result<()> {
    let meta = file.metadata().map_err(|_| "acceptance_public_metadata")?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.len() > MAX_FRAME as u64
    {
        return Err("acceptance_public_file_kind_owner_links_or_bound");
    }
    Ok(())
}
fn read_public_file(mut file: fs::File) -> Result<Vec<u8>> {
    bounded_regular(&file)?;
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(MAX_FRAME as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "acceptance_public_read")?;
    if bytes.len() > MAX_FRAME {
        return Err("acceptance_public_byte_bound");
    }
    bounded_regular(&file)?;
    Ok(bytes)
}
pub fn read_acceptance_core_log(tmp: &Path, path: &Path) -> Result<String> {
    let directory = owned_directory(tmp)?;
    if path != tmp.join("fp004-core.public-log") {
        return Err("acceptance_closed_public_log_path");
    }
    String::from_utf8(read_public_file(open_public_at(
        &directory,
        "fp004-core.public-log",
        libc::O_RDONLY,
    )?)?)
    .map_err(|_| "acceptance_public_log_encoding")
}
fn report_directory(root: &Path, write: bool) -> Result<fs::File> {
    let mut dir = owned_directory(root)?;
    for name in Path::new(acceptance_report_path(std::env::consts::OS)?)
        .parent().ok_or("acceptance_closed_report_parent")?.iter() {
        let name=name.to_str().ok_or("acceptance_closed_report_parent")?;
        if write {
            let name = std::ffi::CString::new(name).unwrap();
            let result = unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o700) };
            if result != 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EEXIST) {
                return Err("acceptance_report_directory_create");
            }
        }
        dir = open_public_at(&dir, name, libc::O_RDONLY | libc::O_DIRECTORY)?;
        let meta = dir
            .metadata()
            .map_err(|_| "acceptance_report_directory_metadata")?;
        if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } {
            return Err("acceptance_report_directory_owner");
        }
    }
    Ok(dir)
}
// Production supplies the compile-time repository root. Tests exercise only
// the same closed relative path beneath their owned synthetic root.
pub fn finish_acceptance_report_at(root: &Path, report: &Value, mode: Option<&str>) -> Result<()> {
    let write = acceptance_report_mode(mode)?;
    complete_acceptance_report(report)?;
    let dir = report_directory(root, write)?;
    if !write {
        let bytes = read_public_file(open_public_at(&dir, "acceptance.json", libc::O_RDONLY)?)?;
        let old = serde_json::from_slice(&bytes).map_err(|_| "acceptance_previous_report_json")?;
        return compare_acceptance_contract(report, &old);
    }
    // Inspect the destination without following or reading unsafe objects.
    let name = std::ffi::CString::new("acceptance.json").unwrap();
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    let found = unsafe {
        libc::fstatat(
            dir.as_raw_fd(),
            name.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if found == 0 {
        let stat = unsafe { stat.assume_init() };
        if stat.st_mode & libc::S_IFMT != libc::S_IFREG
            || stat.st_nlink != 1
            || stat.st_uid != unsafe { libc::geteuid() }
            || stat.st_size < 0
            || stat.st_size as u64 > MAX_FRAME as u64
        {
            return Err("acceptance_unsafe_report_destination");
        }
        bounded_regular(&open_public_at(&dir, "acceptance.json", libc::O_RDONLY)?)?;
    } else if std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOENT) {
        return Err("acceptance_report_destination_metadata");
    }
    let bytes = serde_json::to_vec_pretty(report).map_err(|_| "acceptance_report_json")?;
    if bytes.len() > MAX_FRAME {
        return Err("acceptance_report_byte_bound");
    }
    let temporary = format!(
        ".acceptance.public-tmp-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "acceptance_clock")?
            .as_nanos()
    );
    let mut file = open_public_at(
        &dir,
        &temporary,
        libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
    )?;
    let temporary = std::ffi::CString::new(temporary).unwrap();
    let result = (|| {
        bounded_regular(&file)?;
        file.write_all(&bytes)
            .map_err(|_| "acceptance_atomic_report_write")?;
        file.sync_all()
            .map_err(|_| "acceptance_atomic_report_sync")?;
        if unsafe {
            libc::renameat(
                dir.as_raw_fd(),
                temporary.as_ptr(),
                dir.as_raw_fd(),
                name.as_ptr(),
            )
        } != 0
        {
            return Err("acceptance_atomic_report_rename");
        }
        dir.sync_all()
            .map_err(|_| "acceptance_atomic_directory_sync")?;
        Ok(())
    })();
    if result.is_err() {
        unsafe { libc::unlinkat(dir.as_raw_fd(), temporary.as_ptr(), 0) };
    }
    result
}
fn runtime_sources(fixture: &MoneyFixture) -> Result<Value> {
    Ok(
        json!({"fixture_binary_sha256":fixture.ready["pins"]["fixture_sha256"],
        "keeper_binary_sha256":sha(&fs::read(binary("FP004_KEEPER_BIN")?).map_err(|_| "keeper_binary_digest")?),
        "elf_sha256":fixture.ready["pins"]["elf_sha256"],"abi_sha256":sha_abi(),"program":ID.to_string()}),
    )
}
fn text<'a>(value: &'a Value, name: &str) -> Result<&'a str> {
    value
        .get(name)
        .and_then(Value::as_str)
        .ok_or("string_field")
}
pub fn decimal(value: &Value) -> Result<u64> {
    let s = value.as_str().ok_or("decimal_string")?;
    if s.is_empty()
        || s.len() > 20
        || !s.bytes().all(|c| c.is_ascii_digit())
        || (s.len() > 1 && s.starts_with('0'))
    {
        return Err("canonical_decimal");
    }
    s.parse().map_err(|_| "decimal_overflow")
}
fn key(value: &Value, name: &str) -> Result<Pubkey> {
    let s = text(value, name)?;
    let key: Pubkey = s.parse().map_err(|_| "public_key")?;
    if key.to_string() != s {
        return Err("canonical_public_key");
    }
    Ok(key)
}
pub fn literal_rpc(url: &str) -> Result<LoopbackRpc> {
    // The production RPC owner supplies literal endpoint parsing and transport.
    LoopbackRpc::new(
        url,
        RpcLimits {
            max_body_bytes: 8_388_608,
            max_account_data_bytes: 1_048_576,
            ..RpcLimits::default()
        },
    )
    .map_err(|_| "literal_rpc")
}
pub fn parse_frame(bytes: &[u8]) -> Result<Value> {
    if bytes.len() > MAX_FRAME || bytes.last() != Some(&b'\n') {
        return Err("frame_limit_or_termination");
    }
    let body = &bytes[..bytes.len() - 1];
    let value: Value = serde_json::from_slice(body).map_err(|_| "frame_json")?;
    // emit(Value) in the shared native owner writes this exact canonical form.
    // Roundtrip equality also refuses repeated keys instead of losing them.
    if !value.is_object()
        || serde_json::to_vec(&value).map_err(|_| "frame_json")? != body
        || text(&value, "schema")? != MONEY_SCHEMA
        || text(&value, "kind")?.is_empty()
    {
        return Err("native_frame_contract");
    }
    Ok(value)
}
pub fn decode_account<T: AccountDeserialize + AccountSerialize>(view: &Value) -> Result<T> {
    if text(view, "owner")? != ID.to_string() || view["executable"] != false {
        return Err("account_owner");
    }
    let encoded = text(view, "data")?;
    if encoded.len() > 32_768 {
        return Err("account_limit");
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| "account_base64")?;
    if STANDARD.encode(&bytes) != encoded {
        return Err("account_canonical_base64");
    }
    let decoded = T::try_deserialize(&mut bytes.as_slice()).map_err(|_| "account_decode")?;
    let mut expected = Vec::new();
    decoded
        .try_serialize(&mut expected)
        .map_err(|_| "account_encode")?;
    if expected != bytes {
        return Err("account_shape");
    }
    Ok(decoded)
}
pub fn token_balance(view: &Value) -> Result<u64> {
    if text(view, "owner")? != TOKEN_PROGRAM || view["executable"] != false {
        return Err("token_owner");
    }
    let encoded = text(view, "data")?;
    if encoded.len() != 220 {
        return Err("classic_token_shape");
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| "token_base64")?;
    if bytes.len() != 165 || bytes[108] != 1 || STANDARD.encode(&bytes) != encoded {
        return Err("classic_token_shape");
    }
    Ok(u64::from_le_bytes(
        bytes[64..72].try_into().map_err(|_| "token_amount")?,
    ))
}
fn token_identity(view: &Value, mint: Pubkey, owner: Pubkey) -> Result<u64> {
    let balance = token_balance(view)?;
    let bytes = STANDARD
        .decode(text(view, "data")?)
        .map_err(|_| "token_base64")?;
    if bytes[..32] != mint.to_bytes() || bytes[32..64] != owner.to_bytes() {
        return Err("token_mint_or_authority");
    }
    Ok(balance)
}
fn ix<A: ToAccountMetas, D: InstructionData>(accounts: A, data: D) -> Instruction {
    Instruction {
        program_id: ID,
        accounts: accounts.to_account_metas(None),
        data: data.data(),
    }
}
fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}
fn native_buy_quote(
    native: &state::Market,
    gross: u64,
    outcome: usize,
) -> Result<curve_math::Quote> {
    let selected = native.outcomes.get(outcome).ok_or("outcome")?;
    let (_, net) = curve_math::fee_ceil(gross);
    curve_math::quote(curve_math::QuoteInput {
        total_micro: native.reserve_r,
        own_micro: selected.r,
        supply_q64: selected.s,
        price_q64: selected.p,
        net_micro: net,
        alpha_q64: native.alpha_q64,
    })
    .map_err(|_| "native_quote")
}
pub struct UnsignedPacket {
    pub bytes: Vec<u8>,
    pub message_sha256: String,
    pub operation: String,
    message: Vec<u8>,
}
pub fn ordinary_unsigned_packet(snapshot: &Value) -> Result<UnsignedPacket> {
    unsigned_packet_with_repeat_budget(snapshot, true)
}

pub fn unsigned_packet(snapshot: &Value) -> Result<UnsignedPacket> {
    unsigned_packet_with_repeat_budget(snapshot, false)
}

fn unsigned_packet_with_repeat_budget(snapshot: &Value, ordinary: bool) -> Result<UnsignedPacket> {
    if text(snapshot, "schema")? != MONEY_SCHEMA
        || text(snapshot, "kind")? != "snapshot"
        || key(snapshot, "program")? != ID
    {
        return Err("snapshot_binding");
    }
    literal_rpc(text(snapshot, "rpc")?)?;
    let buyer = key(snapshot, "buyer")?;
    if key(snapshot, "feePayer")? != buyer || key(snapshot, "rentPayer")? != buyer {
        return Err("wallet_binding");
    }
    let market = key(snapshot, "market")?;
    let position = key(snapshot, "position")?;
    let config = key(snapshot, "config")?;
    let vault = key(snapshot, "vault")?;
    let mint = key(snapshot, "mint")?;
    let token: Pubkey = TOKEN_PROGRAM.parse().map_err(|_| "token_program")?;
    let operation = text(snapshot, "operation_kind")?;
    if snapshot.get("settlementDestination").is_some() && operation != "settle_position" {
        return Err("settlement_destination_operation");
    }
    let settlement_destination = if snapshot.get("settlementDestination").is_some() {
        let destination = key(snapshot, "settlementDestination")?;
        if destination != key(snapshot, "referralRecipient")?
            || destination == key(snapshot, "buyerToken")?
        {
            return Err("settlement_destination_binding");
        }
        token_identity(&snapshot["preState"]["referralRecipient"], mint, buyer)?;
        destination
    } else {
        key(snapshot, "buyerToken")?
    };
    if snapshot["operationKinds"] != json!([operation]) {
        return Err("operation_binding");
    }
    let instructions = match operation {
        "buy" => {
            let native: state::Market = decode_account(&snapshot["preState"]["market"])?;
            let outcome = snapshot["outcome"].as_u64().ok_or("outcome")?;
            if !(2..=8).contains(&native.k)
                || outcome >= u64::from(native.k)
                || snapshot["k"].as_u64() != Some(u64::from(native.k))
            {
                return Err("outcome");
            }
            let gross = decimal(&snapshot["gross"])?;
            let epoch = u32::try_from(decimal(&snapshot["expectedEpoch"])?).map_err(|_| "epoch")?;
            let intent_hex = text(snapshot, "clientIntentId")?;
            if intent_hex.len() != 32
                || !intent_hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err("client_intent");
            }
            let mut intent = [0; 16];
            for (i, byte) in intent.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&intent_hex[i * 2..i * 2 + 2], 16)
                    .map_err(|_| "client_intent")?;
            }
            let referrer = if snapshot["referrer"].is_null() {
                None
            } else {
                Some(key(snapshot, "referrer")?)
            };
            let accrual = if referrer.is_none() {
                None
            } else {
                Some(key(snapshot, "referralAccrual")?)
            };
            let mut instructions = Vec::new();
            if snapshot["preState"]["position"].is_null() {
                instructions.push(ix(
                    accounts::OpenPosition {
                        payer: buyer,
                        market,
                        authority: buyer,
                        position,
                        system_program: Pubkey::default(),
                    },
                    instruction::OpenPosition {},
                ));
            }
            if let (Some(referrer), Some(accrual)) = (referrer, accrual) {
                if snapshot["preState"]["referralAccrual"].is_null() {
                    instructions.push(ix(
                        accounts::OpenReferralAccrual {
                            payer: buyer,
                            market,
                            referrer,
                            referral_accrual: accrual,
                            system_program: Pubkey::default(),
                        },
                        instruction::OpenReferralAccrual {},
                    ));
                }
            }
            let quote = native_buy_quote(&native, gross, outcome as usize)?;
            let min_shares = (quote.quantity_q64 / 10_000) * 9_800
                + ((quote.quantity_q64 % 10_000) * 9_800).div_ceil(10_000);
            instructions.push(ix(
                accounts::Buy {
                    config,
                    market,
                    position,
                    buyer,
                    buyer_token: key(snapshot, "buyerToken")?,
                    vault,
                    usdc_mint: mint,
                    token_program: token,
                    referral_accrual: accrual,
                    event_authority: event_authority(),
                    program: ID,
                },
                instruction::Buy {
                    outcome: outcome as u8,
                    gross,
                    min_shares,
                    expected_epoch: epoch,
                    client_intent_id: intent,
                    referrer,
                },
            ));
            instructions
        }
        "settle_position" => vec![ix(
            accounts::SettlePosition {
                config,
                market,
                position,
                authority: buyer,
                vault,
                destination: settlement_destination,
                usdc_mint: mint,
                token_program: token,
                event_authority: event_authority(),
                program: ID,
            },
            instruction::SettlePosition {},
        )],
        "claim_referral" => vec![market_client::claim_referral(
            accounts::ClaimReferral {
                config,
                referrer_ledger: key(snapshot, "referrerLedger")?,
                referrer: buyer,
                referral_vault: key(snapshot, "referralVault")?,
                recipient: key(snapshot, "referralRecipient")?,
                usdc_mint: mint,
                token_program: token,
                event_authority: event_authority(),
                program: ID,
            },
            decimal(&snapshot["referralAmount"])?,
        )],
        _ => return Err("operation_kind"),
    };
    let blockhash: [u8; 32] = key(snapshot, "blockhash")?.to_bytes();
    let repeat_limit = if ordinary && operation == "buy" {
        let position: Option<state::Position> = if snapshot["preState"]["position"].is_null() {
            None
        } else {
            Some(decode_account(&snapshot["preState"]["position"])?)
        };
        if snapshot["phase"] == "1" || position.as_ref().is_some_and(|p| p.buy_count == 1) {
            let native: state::Market = decode_account(&snapshot["preState"]["market"])?;
            let position = position.ok_or("repeat_buy_state")?;
            if snapshot["phase"] != "1"
                || native.version != 1
                || native.status != state::status::OPEN
                || u64::from(native.epoch) != decimal(&snapshot["expectedEpoch"])?
                || position.version != 1
                || position.market != market
                || position.authority != buyer
                || position.buy_count != 1
                || position.settled
                || instructions.len() != 1
            {
                return Err("repeat_buy_state");
            }
            let shape = if snapshot["referrer"].is_null() {
                "repeat_buy_no_referrer"
            } else {
                let accrual: state::ReferralAccrual =
                    decode_account(&snapshot["preState"]["referralAccrual"])?;
                if accrual.version != 1
                    || accrual.market != market
                    || accrual.referrer != key(snapshot, "referrer")?
                    || accrual.swept
                {
                    return Err("repeat_buy_referral_state");
                }
                "repeat_buy_referrer"
            };
            Some(market_client::cu::requested_limit(shape).ok_or("repeat_buy_cu_shape")?)
        } else {
            None
        }
    } else {
        None
    };
    let message = if let Some(limit) = repeat_limit {
        market_client::transaction::expected_message(
            blockhash.into(),
            &buyer,
            &instructions,
            limit,
            0,
        )
    } else {
        Message::new_with_blockhash(&instructions, Some(&buyer), &blockhash.into())
    };
    if message.header.num_required_signatures != 1 {
        return Err("single_wallet_signature");
    }
    let tx: VersionedTransaction = Transaction::new_unsigned(message).into();
    tx.sanitize().map_err(|_| "native_sanitize")?;
    let bytes = bincode::serialize(&tx).map_err(|_| "native_serialize")?;
    if bytes.len() > 1232 {
        return Err("packet_limit");
    }
    let message = tx.message.serialize();
    Ok(UnsignedPacket {
        bytes,
        message_sha256: sha(&message),
        operation: operation.into(),
        message,
    })
}
pub struct SignedPacket {
    bytes: Vec<u8>,
    signature: [u8; 64],
}
pub fn validate_signed(original: &UnsignedPacket, response: &Value) -> Result<SignedPacket> {
    if response.as_object().map(|object| object.len()) != Some(8)
        || text(response, "schema")? != MONEY_SCHEMA
        || text(response, "kind")? != "signed"
        || text(response, "message_sha256")? != original.message_sha256
        || text(response, "signature_length")? != "64"
        || !response["cached"].is_boolean()
    {
        return Err("signed_response_binding");
    }
    let encoded = text(response, "wireBase64")?;
    if encoded.len() > 1644 {
        return Err("packet_limit");
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| "signed_base64")?;
    if bytes.len() > 1232 || STANDARD.encode(&bytes) != encoded {
        return Err("signed_wire");
    }
    let tx: VersionedTransaction = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(1232)
        .reject_trailing_bytes()
        .deserialize(&bytes)
        .map_err(|_| "signed_decode")?;
    tx.sanitize().map_err(|_| "signed_sanitize")?;
    if tx.signatures.len() != 1
        || tx.message.serialize() != original.message
        || bincode::serialize(&tx).map_err(|_| "signed_encode")? != bytes
    {
        return Err("original_message_changed");
    }
    tx.verify_and_hash_message()
        .map_err(|_| "native_signature")?;
    let signature: [u8; 64] = tx.signatures[0]
        .as_ref()
        .try_into()
        .map_err(|_| "signature_width")?;
    if text(response, "signature")? != bs58::encode(signature).into_string()
        || text(response, "signature_sha256")? != sha(&signature)
    {
        return Err("signature_binding");
    }
    Ok(SignedPacket { bytes, signature })
}
pub const ROLLBACK_ACCOUNT_NAMES: [&str; 12] = [
    "market",
    "position",
    "buyerToken",
    "vault",
    "config",
    "mint",
    "referralAccrual",
    "referrerLedger",
    "referralVault",
    "payer",
    "referralRecipient",
    "activeSlot",
];
const ROLLBACK_FIELDS: [&str; 22] = [
    "schema",
    "kind",
    "scenario_id",
    "wallet_id",
    "rpc",
    "genesis",
    "program",
    "pins",
    "preState",
    "prestate_sha256",
    "minContextSlot",
    "blockhash",
    "lastValidBlockHeight",
    "wireBase64",
    "signature",
    "message_sha256",
    "packet_sha256",
    "signature_sha256",
    "signature_length",
    "cached",
    "expected_instruction_index",
    "expected_error_code",
];
fn closed(value: &Value, names: &[&str]) -> Result<()> {
    let object = value.as_object().ok_or("closed_object")?;
    if object.len() != names.len() || names.iter().any(|name| !object.contains_key(*name)) {
        return Err("closed_fields");
    }
    Ok(())
}
fn account_bytes(view: &Value) -> Result<Vec<u8>> {
    closed(
        view,
        &[
            "address",
            "owner",
            "data",
            "executable",
            "lamports",
            "rentEpoch",
            "context_slot",
        ],
    )?;
    key(view, "address")?;
    let owner = key(view, "owner")?;
    let executable = view["executable"].as_bool().ok_or("account_executable")?;
    let data = STANDARD
        .decode(text(view, "data")?)
        .map_err(|_| "account_base64")?;
    if data.len() > 32_768 || STANDARD.encode(&data) != text(view, "data")? {
        return Err("account_shape");
    }
    decimal(&view["context_slot"])?;
    let mut bytes = vec![1];
    bytes.extend(owner.to_bytes());
    bytes.extend(decimal(&view["lamports"])?.to_le_bytes());
    bytes.extend(decimal(&view["rentEpoch"])?.to_le_bytes());
    bytes.push(u8::from(executable));
    bytes.extend((data.len() as u64).to_le_bytes());
    bytes.extend(data);
    Ok(bytes)
}
const CLAIM_IDS: [&str; 2] = ["money.position_repeat_settle", "money.referral_repeat"];
/// Native auxiliary digests include one unexposed read-only wrong-mint account.
/// Independently read all twelve public economic accounts; do not equate the two digests.
pub fn validate_repeat_claim(
    name: &str,
    keys: &[[u8; 32]],
    original_signature: &[u8; 64],
    minimum: u64,
    before: &AccountSnapshot,
    after: &AccountSnapshot,
    response: &Value,
) -> Result<Value> {
    closed(
        response,
        &[
            "schema",
            "kind",
            "name",
            "scenario_id",
            "wallet_id",
            "evidence_class",
            "classification",
            "instruction_index",
            "error_code",
            "before_context_slot",
            "after_context_slot",
            "before_digest",
            "after_digest",
            "message_sha256",
            "signature_sha256",
            "executed_failure",
        ],
    )?;
    let (wallet, code) = match name {
        "money.position_repeat_settle" => ("0", "6601"),
        "money.referral_repeat" => ("2", "6901"),
        _ => return Err("claim_once_name"),
    };
    let provider_before = decimal(&response["before_context_slot"])?;
    let provider_after = decimal(&response["after_context_slot"])?;
    if response["schema"] != MONEY_SCHEMA
        || response["kind"] != "negative"
        || response["name"] != name
        || response["scenario_id"] != SCENARIOS[0]
        || response["wallet_id"] != wallet
        || response["evidence_class"] != "simulated"
        || response["classification"]
            != "signed-SBF-simulation-refusal + finalized-account-readback-no-effect"
        || response["instruction_index"] != "2"
        || response["error_code"] != code
        || response["executed_failure"] != false
        || minimum > before.context_slot
        || before.context_slot > provider_before
        || provider_before > provider_after
        || provider_after > after.context_slot
        || before.accounts != after.accounts
        || response["before_digest"] != response["after_digest"]
        || [
            "before_digest",
            "after_digest",
            "message_sha256",
            "signature_sha256",
        ]
        .iter()
        .any(|f| !sha_text(&response[*f]))
    {
        return Err("claim_once_refusal_binding_or_effect");
    }
    let views = rpc_views(keys, before)?;
    let market: state::Market = decode_account(&views["market"])?;
    let position: state::Position = decode_account(&views["position"])?;
    if market.version != 1
        || !matches!(market.status, state::status::RESOLVED | state::status::VOID)
        || position.version != 1
        || position.market.to_bytes() != keys[0]
        || position.authority.to_bytes() != keys[9]
        || !position.settled
    {
        return Err("claim_once_native_position");
    }
    if wallet == "2" {
        let ledger: state::ReferrerLedger = decode_account(&views["referrerLedger"])?;
        if ledger.version != 1
            || ledger.referrer.to_bytes() != keys[9]
            || ledger.balance != 0
            || ledger.claimed_total != 10_000_000
            || ledger.seq != 1
        {
            return Err("claim_once_native_ledger");
        }
    }
    for field in ["buyerToken", "vault", "referralVault", "referralRecipient"] {
        token_balance(&views[field])?;
    }
    let independent = rollback_account_digest(&views)?;
    Ok(
        json!({"id":name,"evidence_class":"simulated","n":1,"instruction_index":"2","error_code":code,
        "executed_failure":false,"independent_accounts_sha256":independent,
        "provider_auxiliary_digest":response["before_digest"],"provider_auxiliary_digest_recomputed":false,
        "provider_message_sha256":response["message_sha256"],"provider_signature_sha256":response["signature_sha256"],
        "original_signature_sha256":sha(original_signature),
        "before_context_slot":before.context_slot.to_string(),"after_context_slot":after.context_slot.to_string()}),
    )
}
pub fn validate_original_claim_resend(
    name: &str,
    keys: &[[u8; 32]],
    bytes: &[u8],
    signature: &[u8; 64],
    slot: u64,
    height: u64,
    last_height: u64,
    before: &AccountSnapshot,
    after: &AccountSnapshot,
    status: &SignatureSnapshot,
    submitted: std::result::Result<[u8; 64], RpcError>,
) -> Result<Value> {
    if !CLAIM_IDS.contains(&name)
        || height > last_height
        || before.context_slot < slot
        || after.context_slot < before.context_slot
        || status.context_slot < after.context_slot
        || before.accounts != after.accounts
        || status.statuses.len() != 1
    {
        return Err("claim_once_resend_lifetime_context_or_effect");
    }
    let observed = status.statuses[0]
        .as_ref()
        .ok_or("claim_once_original_status_missing")?;
    if observed.commitment != Some(Commitment::Finalized)
        || observed.slot != slot
        || observed.error.is_some()
    {
        return Err("claim_once_original_finality_changed");
    }
    let outcome = match submitted {
        Ok(actual) if actual == *signature => "identical_original_signature",
        Err(RpcError::Remote(-32002)) => "original_preflight_refusal",
        _ => return Err("claim_once_resend_submission"),
    };
    let tx: VersionedTransaction = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(1232)
        .reject_trailing_bytes()
        .deserialize(bytes)
        .map_err(|_| "claim_once_original_packet")?;
    tx.sanitize().map_err(|_| "claim_once_original_packet")?;
    tx.verify_and_hash_message()
        .map_err(|_| "claim_once_original_signature")?;
    let message = match &tx.message {
        solana_message::VersionedMessage::Legacy(message) => message,
        _ => return Err("claim_once_original_legacy"),
    };
    let expected = if name == CLAIM_IDS[0] {
        instruction::SettlePosition {}.data()
    } else {
        instruction::ClaimReferral { amount: 10_000_000 }.data()
    };
    if message.instructions.len() != 1
        || message
            .account_keys
            .get(usize::from(message.instructions[0].program_id_index))
            != Some(&ID)
        || message.instructions[0].data != expected
    {
        return Err("claim_once_original_native_instruction");
    }
    if bytes.len() > 1232
        || tx.signatures.len() != 1
        || tx.signatures[0].as_ref() != signature
        || bincode::serialize(&tx).map_err(|_| "claim_once_original_packet")? != bytes
    {
        return Err("claim_once_original_packet_binding");
    }
    Ok(json!({"id":name,"evidence_class":"simulated","n":1,
        "classification":"identical-original-packet-resend + finalized-original-no-account-effect",
        "signature_sha256":sha(signature),"packet_sha256":sha(bytes),"original_slot":slot.to_string(),
        "finalized_slot":observed.slot.to_string(),"error":null,
        "independent_accounts_sha256":rollback_account_digest(&rpc_views(keys, before)?)?,
        "before_context_slot":before.context_slot.to_string(),"after_context_slot":after.context_slot.to_string(),
        "height":height.to_string(),"last_valid_block_height":last_height.to_string(),"submission":outcome}))
}
fn validate_claim_once_proofs(proof: &Value) -> Result<()> {
    closed(proof, &["simulation_refusals", "original_resends"])?;
    let refusals = proof["simulation_refusals"]
        .as_array()
        .ok_or("claim_once_refusals_missing")?;
    let resends = proof["original_resends"]
        .as_array()
        .ok_or("claim_once_resends_missing")?;
    if refusals.len() != 2 || resends.len() != 2 {
        return Err("claim_once_probe_counts");
    }
    for (i, id) in CLAIM_IDS.into_iter().enumerate() {
        let f = &refusals[i];
        let r = &resends[i];
        closed(
            f,
            &[
                "id",
                "evidence_class",
                "n",
                "instruction_index",
                "error_code",
                "executed_failure",
                "independent_accounts_sha256",
                "provider_auxiliary_digest",
                "provider_auxiliary_digest_recomputed",
                "provider_message_sha256",
                "provider_signature_sha256",
                "original_signature_sha256",
                "before_context_slot",
                "after_context_slot",
            ],
        )?;
        closed(
            r,
            &[
                "id",
                "evidence_class",
                "n",
                "classification",
                "signature_sha256",
                "packet_sha256",
                "original_slot",
                "finalized_slot",
                "error",
                "independent_accounts_sha256",
                "before_context_slot",
                "after_context_slot",
                "height",
                "last_valid_block_height",
                "submission",
            ],
        )?;
        if f["id"] != id
            || r["id"] != id
            || f["n"] != 1
            || r["n"] != 1
            || f["evidence_class"] != "simulated"
            || r["evidence_class"] != "simulated"
            || f["executed_failure"] != false
            || f["provider_auxiliary_digest_recomputed"] != false
            || f["instruction_index"] != "2"
            || f["error_code"] != if i == 0 { "6601" } else { "6901" }
            || r["classification"]
                != "identical-original-packet-resend + finalized-original-no-account-effect"
            || !r["error"].is_null()
            || r["original_slot"] != r["finalized_slot"]
            || f["original_signature_sha256"] != r["signature_sha256"]
            || f["independent_accounts_sha256"] != r["independent_accounts_sha256"]
            || !matches!(
                r["submission"].as_str(),
                Some("identical_original_signature" | "original_preflight_refusal")
            )
            || [
                "independent_accounts_sha256",
                "provider_auxiliary_digest",
                "provider_message_sha256",
                "provider_signature_sha256",
                "original_signature_sha256",
            ]
            .iter()
            .any(|k| !sha_text(&f[*k]))
            || [
                "independent_accounts_sha256",
                "signature_sha256",
                "packet_sha256",
            ]
            .iter()
            .any(|k| !sha_text(&r[*k]))
            || decimal(&f["before_context_slot"])? > decimal(&f["after_context_slot"])?
            || decimal(&r["before_context_slot"])? > decimal(&r["after_context_slot"])?
            || decimal(&r["height"])? > decimal(&r["last_valid_block_height"])?
            || decimal(&r["original_slot"])? > decimal(&r["before_context_slot"])?
        {
            return Err("claim_once_probe_contract");
        }
    }
    Ok(())
}
pub fn rollback_account_digest(views: &Value) -> Result<String> {
    closed(views, &ROLLBACK_ACCOUNT_NAMES)?;
    let mut bytes = Vec::new();
    for name in ROLLBACK_ACCOUNT_NAMES {
        if views[name].is_null() {
            bytes.push(0);
        } else {
            bytes.extend(account_bytes(&views[name])?);
        }
    }
    Ok(sha(&bytes))
}
/// Reuse the normal native quote/builder; no ordinary signer-cache intent is opened.
pub fn rollback_packet(snapshot: &Value) -> Result<UnsignedPacket> {
    let market: state::Market = decode_account(&snapshot["preState"]["market"])?;
    let position: state::Position = decode_account(&snapshot["preState"]["position"])?;
    let accrual: state::ReferralAccrual = decode_account(&snapshot["preState"]["referralAccrual"])?;
    let market_key = key(snapshot, "market")?;
    let buyer = key(snapshot, "buyer")?;
    let referrer = key(snapshot, "referrer")?;
    let pda = |seeds: &[&[u8]]| Pubkey::find_program_address(seeds, &ID).0;
    if market.version != 1
        || market.status != state::status::OPEN
        || market.k != 2
        || market.epoch != 0
        || market.lifecycle_seq != 0
        || market.event_seq != 2
        || market.buy_count != 1
        || market.total_gross != 100_000_000
        || market.reserve_r != 98_000_000
        || market.fee_locked != 2_000_000
        || market.alpha_q64 != state::ALPHA_Q64
        || market_key != pda(&[b"market", &market.market_id])
        || key(snapshot, "config")? != pda(&[b"config"])
        || key(snapshot, "vault")? != pda(&[b"vault", market_key.as_ref()])
        || key(snapshot, "position")? != pda(&[b"position", market_key.as_ref(), buyer.as_ref()])
        || position.version != 1
        || position.market != market_key
        || position.authority != buyer
        || position.buy_count != 1
        || position.gross_paid != 100_000_000
        || position.settled
        || accrual.version != 1
        || accrual.market != market_key
        || accrual.referrer != referrer
        || accrual.swept
        || key(snapshot, "referralAccrual")?
            != pda(&[b"ref", market_key.as_ref(), referrer.as_ref()])
        || snapshot["scenario_id"] != "equalizer_yes"
        || snapshot["wallet_id"] != "0"
        || snapshot["phase"] != "1"
        || snapshot["outcome"] != 0
        || snapshot["gross"] != "100000000"
        || snapshot["expectedEpoch"] != "0"
    {
        return Err("rollback_first_buy_state");
    }
    let mut original = snapshot.clone();
    original["clientIntentId"] = json!("fa".repeat(16));
    let built = unsigned_packet(&original)?;
    let tx: VersionedTransaction =
        bincode::deserialize(&built.bytes).map_err(|_| "rollback_native_packet")?;
    let message = match tx.message {
        solana_message::VersionedMessage::Legacy(m) => m,
        _ => return Err("rollback_legacy"),
    };
    if message.instructions.len() != 1 {
        return Err("rollback_accounts_already_open");
    }
    let compiled = &message.instructions[0];
    let header = message.header;
    let first = Instruction {
        program_id: message.account_keys[usize::from(compiled.program_id_index)],
        accounts: compiled
            .accounts
            .iter()
            .map(|index| {
                let i = usize::from(*index);
                let signer = i < usize::from(header.num_required_signatures);
                let writable = if signer {
                    i < usize::from(
                        header.num_required_signatures - header.num_readonly_signed_accounts,
                    )
                } else {
                    i < message.account_keys.len()
                        - usize::from(header.num_readonly_unsigned_accounts)
                };
                solana_instruction::AccountMeta {
                    pubkey: message.account_keys[i],
                    is_signer: signer,
                    is_writable: writable,
                }
            })
            .collect(),
        data: compiled.data.clone(),
    };
    let mut second = first.clone();
    second.data = instruction::Buy {
        outcome: 0,
        gross: 100_000_000,
        min_shares: u128::MAX,
        expected_epoch: 0,
        client_intent_id: [251; 16],
        referrer: Some(referrer),
    }
    .data();
    let instructions = [
        solana_compute_budget_interface::ComputeBudgetInstruction::set_compute_unit_limit(
            1_400_000,
        ),
        solana_compute_budget_interface::ComputeBudgetInstruction::set_compute_unit_price(0),
        first,
        second,
    ];
    let message =
        Message::new_with_blockhash(&instructions, Some(&buyer), &message.recent_blockhash);
    let tx: VersionedTransaction = Transaction::new_unsigned(message).into();
    let bytes = bincode::serialize(&tx).map_err(|_| "rollback_serialize")?;
    if bytes.len() > 1232 {
        return Err("packet_limit");
    }
    let message = tx.message.serialize();
    Ok(UnsignedPacket {
        bytes,
        message_sha256: sha(&message),
        operation: "rollback_cpi_probe".into(),
        message,
    })
}
pub fn validate_rollback(
    ready: &Value,
    snapshot: &Value,
    response: &Value,
) -> Result<SignedPacket> {
    closed(response, &ROLLBACK_FIELDS)?;
    for name in ["rpc", "genesis", "program", "pins"] {
        if response[name] != ready[name] || snapshot[name] != ready[name] {
            return Err("rollback_context");
        }
    }
    if response["schema"] != MONEY_SCHEMA
        || response["kind"] != "rollback_cpi_probe"
        || response["scenario_id"] != "equalizer_yes"
        || response["wallet_id"] != "0"
        || response["expected_instruction_index"] != "3"
        || response["expected_error_code"] != "6404"
        || snapshot["buyer"] != ready["wallets"][0]["address"]
        || snapshot["buyerToken"] != ready["wallets"][0]["token"]
        || snapshot["referrer"] != ready["wallets"][2]["address"]
        || snapshot["mint"] != ready["mint"]
    {
        return Err("rollback_binding");
    }
    literal_rpc(text(response, "rpc")?)?;
    key(response, "genesis")?;
    key(response, "blockhash")?;
    if decimal(&response["minContextSlot"])? == 0
        || decimal(&response["lastValidBlockHeight"])? == 0
    {
        return Err("rollback_lifetime");
    }
    for field in ["minContextSlot", "blockhash", "lastValidBlockHeight"] {
        if response[field] != snapshot[field] {
            return Err("rollback_lifetime");
        }
    }
    let views = &response["preState"];
    let expected = &snapshot["preState"];
    if rollback_account_digest(views)? != text(response, "prestate_sha256")?
        || rollback_account_digest(views)? != rollback_account_digest(expected)?
    {
        return Err("rollback_prestate_digest");
    }
    for name in ROLLBACK_ACCOUNT_NAMES {
        if views[name].is_null() != expected[name].is_null() {
            return Err("rollback_prestate_identity");
        }
        if !views[name].is_null() {
            let expected_address = if name == "payer" {
                key(snapshot, "buyer")?
            } else if snapshot.get(name).is_some() {
                key(snapshot, name)?
            } else {
                key(&expected[name], "address")?
            };
            if key(&views[name], "address")? != expected_address
                || key(&expected[name], "address")? != expected_address
            {
                return Err("rollback_prestate_identity");
            }
        }
    }
    token_identity(
        &views["buyerToken"],
        key(snapshot, "mint")?,
        key(snapshot, "buyer")?,
    )?;
    let original = rollback_packet(snapshot)?;
    let mut signed = json!({});
    for name in [
        "schema",
        "wireBase64",
        "signature",
        "message_sha256",
        "signature_sha256",
        "signature_length",
        "cached",
    ] {
        signed[name] = response[name].clone();
    }
    signed["kind"] = json!("signed");
    let signed = validate_signed(&original, &signed)?;
    if sha(&signed.bytes) != text(response, "packet_sha256")? {
        return Err("rollback_packet_digest");
    }
    Ok(signed)
}
/// Inspect authenticated earlier CPI without changing the original failure status.
pub fn validate_rollback_receipt(
    signed: &SignedPacket,
    raw: &Value,
    slot: u64,
    snapshot: &Value,
) -> Result<()> {
    use flashpoint_keeper::indexer::{codec::ProgramEvent, transaction::decode_transaction};
    if raw["version"].as_str() != Some("legacy") {
        return Err("rollback_original_receipt_version");
    }
    if raw["meta"]["err"] != json!({"InstructionError":[3,{"Custom":6404}]}) {
        return Err("rollback_exact_failure");
    }
    let decoded = decode_transaction(raw, &signed.signature, slot, &ID.to_bytes())
        .map_err(|_| "rollback_receipt_decode")?;
    if decoded.success || !decoded.events.is_empty() {
        return Err("rollback_failed_events");
    }
    let tx: VersionedTransaction =
        bincode::deserialize(&signed.bytes).map_err(|_| "rollback_signed_decode")?;
    let expected = match tx.message {
        solana_message::VersionedMessage::Legacy(m) => m,
        _ => return Err("rollback_legacy"),
    };
    let message = &raw["transaction"]["message"];
    let instructions_match = message["instructions"]
        .as_array()
        .is_some_and(|instructions| {
            instructions.len() == expected.instructions.len()
                && instructions
                    .iter()
                    .zip(&expected.instructions)
                    .all(|(actual, instruction)| {
                        actual
                            == &json!({"programIdIndex":instruction.program_id_index,
                            "accounts":instruction.accounts,
                            "data":bs58::encode(&instruction.data).into_string()})
                            || actual
                                == &json!({"programIdIndex":instruction.program_id_index,
                                "accounts":instruction.accounts,
                                "data":bs58::encode(&instruction.data).into_string(),
                                "stackHeight":null})
                            || actual
                                == &json!({"programIdIndex":instruction.program_id_index,
                                "accounts":instruction.accounts,
                                "data":bs58::encode(&instruction.data).into_string(),
                                "stackHeight":1})
                    })
        });
    if message["header"] != json!(expected.header)
        || message["accountKeys"]
            != json!(expected
                .account_keys
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>())
        || message["recentBlockhash"] != expected.recent_blockhash.to_string()
        || !instructions_match
    {
        return Err("rollback_original_receipt_message");
    }
    let native: state::Market = decode_account(&snapshot["preState"]["market"])?;
    let quote = native_buy_quote(&native, 100_000_000, 0)?;
    let mut bought = 0;
    for group in raw["meta"]["innerInstructions"]
        .as_array()
        .ok_or("rollback_cpi_groups")?
    {
        if group["index"] != 2 {
            continue;
        }
        for inner in group["instructions"]
            .as_array()
            .ok_or("rollback_cpi_instructions")?
        {
            let program = inner["programIdIndex"]
                .as_u64()
                .and_then(|n| expected.account_keys.get(n as usize));
            let authority = inner["accounts"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(Value::as_u64)
                .and_then(|n| expected.account_keys.get(n as usize));
            if program != Some(&ID)
                || inner["stackHeight"] != 2
                || authority != Some(&event_authority())
            {
                continue;
            }
            let data = bs58::decode(text(inner, "data")?)
                .into_vec()
                .map_err(|_| "rollback_cpi_base58")?;
            if !data.starts_with(anchor_lang::event::EVENT_IX_TAG_LE) {
                continue;
            }
            let event = decode_event(&data).map_err(|_| "rollback_cpi_event")?;
            if let ProgramEvent::Bought(event) = event.event {
                if event.envelope.market != key(snapshot, "market")?
                    || event.envelope.event_seq != 3
                    || event.envelope.slot != slot
                    || event.authority != key(snapshot, "buyer")?
                    || event.gross != 100_000_000
                    || event.net != 98_000_000
                    || event.fee != 2_000_000
                    || event.outcome != 0
                    || event.epoch != 0
                    || event.client_intent_id != [250; 16]
                    || event.referrer != Some(key(snapshot, "referrer")?)
                    || event.shares != quote.quantity_q64
                    || event.post_p != quote.price_q64
                    || event.post_r
                        != native
                            .reserve_r
                            .checked_add(98_000_000)
                            .ok_or("rollback_quote_overflow")?
                    || event.post_s
                        != native.outcomes[0]
                            .s
                            .checked_add(quote.quantity_q64)
                            .ok_or("rollback_quote_overflow")?
                {
                    return Err("rollback_earlier_buy_binding");
                }
                bought += 1;
            }
        }
    }
    if bought != 1 {
        return Err("rollback_earlier_bought_missing");
    }
    Ok(())
}
pub fn validate_rollback_effects(before: &Value, after: &Value, raw: &Value) -> Result<()> {
    closed(before, &ROLLBACK_ACCOUNT_NAMES)?;
    closed(after, &ROLLBACK_ACCOUNT_NAMES)?;
    let fee = raw["meta"]["fee"].as_u64().ok_or("rollback_actual_fee")?;
    for name in ROLLBACK_ACCOUNT_NAMES {
        if name == "payer" {
            let mut expected = before[name].clone();
            let lamports = decimal(&before[name]["lamports"])?;
            expected["lamports"] = json!(lamports
                .checked_sub(fee)
                .ok_or("rollback_fee_underflow")?
                .to_string());
            expected["context_slot"] = after[name]["context_slot"].clone();
            if expected != after[name]
                || raw["meta"]["preBalances"][0].as_u64() != Some(lamports)
                || raw["meta"]["postBalances"][0].as_u64()
                    != Some(decimal(&after[name]["lamports"])?)
            {
                return Err("rollback_payer_fee");
            }
        } else {
            if before[name].is_null() != after[name].is_null() {
                return Err("rollback_account_effect");
            }
            if !before[name].is_null()
                && (account_bytes(&before[name])? != account_bytes(&after[name])?
                    || before[name]["address"] != after[name]["address"])
            {
                return Err("rollback_account_effect");
            }
        }
    }
    Ok(())
}

pub fn actual_failed_receipt(value: &Value) -> bool {
    value["executed_failure"] == true
        && value["finalized"] == true
        && value
            .get("signature_sha256")
            .and_then(Value::as_str)
            .is_some()
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
fn digest(value: &Value, field: &str) -> Result<[u8; 32]> {
    let string = text(value, field)?;
    if string.len() != 64
        || !string
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err("canonical_digest");
    }
    let mut bytes = [0; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&string[2 * index..2 * index + 2], 16)
            .map_err(|_| "canonical_digest")?;
    }
    Ok(bytes)
}
/// Bind the closed public port declaration, never construct an OriginWitness.
/// The existing native source owner must still admit these bytes before init.
pub fn origin_declaration(ready: &Value, artifact: &Value) -> Result<Value> {
    let fields = [
        "schema",
        "kind",
        "artifact_schema",
        "path",
        "byte_length",
        "sha256",
        "genesis",
        "pins",
    ];
    if artifact
        .as_object()
        .is_none_or(|o| o.len() != fields.len() || fields.iter().any(|f| !o.contains_key(*f)))
        || artifact["schema"] != MONEY_SCHEMA
        || artifact["kind"] != "public_genesis"
        || artifact["artifact_schema"] != "flashpoint.public-genesis/v1"
    {
        return Err("public_genesis_response");
    }
    if ready["schema"] != MONEY_SCHEMA
        || ready["kind"] != "ready"
        || key(ready, "program")? != ID
        || artifact["genesis"] != ready["genesis"]
        || !ready["pins"].is_object()
        || artifact["pins"] != ready["pins"]
    {
        return Err("public_genesis_binding");
    }
    literal_rpc(text(ready, "rpc")?)?;
    let genesis = key(ready, "genesis")?;
    key(ready, "mint")?;
    let elf = digest(&ready["pins"], "elf_sha256")?;
    if elf == [0; 32] || genesis.to_bytes() == [0; 32] {
        return Err("public_genesis_binding");
    }
    let raw_sha256 = digest(artifact, "sha256")?;
    let byte_length = decimal(&artifact["byte_length"])?;
    let path = PathBuf::from(text(artifact, "path")?);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("public_genesis_path")?;
    if !path.is_absolute()
        || path.components().any(|p| {
            !matches!(
                p,
                std::path::Component::RootDir | std::path::Component::Normal(_)
            )
        })
        || name.starts_with('.')
        || !(name == "public-genesis.bin" || name.ends_with(".public-genesis.bin"))
        || !(1..=4 * 1024 * 1024).contains(&byte_length)
    {
        return Err("public_genesis_declaration");
    }
    Ok(
        json!({"version":1,"genesis":ready["genesis"],"program":ready["program"],"usdc_mint":ready["mint"],
        "abi_digest":sha_abi(),"origin_slot":0,"origin_signature":null,
        "proof":{"kind":"controlled_local_genesis_artifact","elf_digest":hex(&elf),
            "genesis_config_digest":hex(&genesis.to_bytes()),"initial_census_digest":hex(&history::initial_census_digest()),
            "public_genesis":{"schema":"flashpoint.public-genesis/v1","path":path,
                "sha256":hex(&raw_sha256),"byte_length":byte_length.to_string()}}}),
    )
}
pub fn require_event_inventory(kinds: &[EventKind]) -> Result<()> {
    use EventKind::*;
    let required = [
        ConfigChanged,
        MarketCreated,
        Paused,
        Resumed,
        AdmissionExtended,
        Bought,
        Voided,
        Resolved,
        TreasuryWithdrawn,
        ReferralSwept,
        ReferralClaimed,
        Settled,
    ];
    if required.iter().any(|kind| !kinds.contains(kind)) {
        return Err("mandatory_twelve_event_routes_not_met");
    }
    Ok(())
}
fn binary(name: &str) -> Result<PathBuf> {
    let path = PathBuf::from(std::env::var_os(name).ok_or("explicit_compiled_binary_required")?);
    if !path.is_absolute()
        || !fs::metadata(&path)
            .map_err(|_| "binary_metadata")?
            .is_file()
    {
        return Err("absolute_compiled_binary");
    }
    Ok(path)
}
fn lines(stdout: impl Read + Send + 'static) -> Receiver<Result<Vec<u8>>> {
    let (send, receive) = mpsc::sync_channel(2);
    thread::spawn(move || {
        let mut input = BufReader::new(stdout);
        loop {
            let mut bytes = Vec::new();
            match (&mut input)
                .take(MAX_FRAME as u64 + 1)
                .read_until(b'\n', &mut bytes)
            {
                Ok(0) => return,
                Ok(_) if bytes.len() <= MAX_FRAME && bytes.last() == Some(&b'\n') => {
                    if send.send(Ok(bytes)).is_err() {
                        return;
                    }
                }
                _ => {
                    let _ = send.send(Err("bounded_child_frame"));
                    return;
                }
            }
        }
    });
    receive
}
// Phase records contain only fixed labels and scalar measurements.
#[derive(Clone, Copy)]
enum FixturePhase {
    Startup,
    Initializer,
    OrdinaryRequest,
}

#[derive(Clone, Copy)]
struct FixturePhaseRecord {
    phase: FixturePhase,
    elapsed_ms: u64,
    ok: Option<bool>,
}
impl FixturePhaseRecord {
    fn public_json(self) -> Value {
        let phase = match self.phase {
            FixturePhase::Startup => "startup",
            FixturePhase::Initializer => "initializer",
            FixturePhase::OrdinaryRequest => "ordinary_request",
        };
        json!({"phase":phase,"event":if self.ok.is_some() {"terminal"} else {"start"},
            "elapsed_ms":self.elapsed_ms,"ok":self.ok})
    }
}

fn observe_fixture_phase<T>(
    phase: FixturePhase,
    enabled: bool,
    mut now: impl FnMut() -> Instant,
    mut emit: impl FnMut(FixturePhaseRecord),
    run: impl FnOnce() -> Result<T>,
) -> Result<T> {
    if !enabled {
        return run();
    }
    let start = now();
    emit(FixturePhaseRecord {
        phase,
        elapsed_ms: 0,
        ok: None,
    });
    let result = run();
    let elapsed_ms = now()
        .saturating_duration_since(start)
        .as_millis()
        .min(u64::MAX as u128) as u64;
    emit(FixturePhaseRecord {
        phase,
        elapsed_ms,
        ok: Some(result.is_ok()),
    });
    result
}

fn http_diagnostics_enabled() -> bool {
    std::env::var_os("FP004_HTTP_DIAGNOSTICS").as_deref() == Some(std::ffi::OsStr::new("1"))
}

fn emit_fixture_phase(record: FixturePhaseRecord, writer: &mut impl Write) {
    let line = format!("FP004_FIXTURE_PHASE {}\n", record.public_json());
    // Diagnostic output is best effort: never retry or replace the operation result.
    let _ = writer.write(line.as_bytes());
}

fn with_fixture_phase<T>(phase: FixturePhase, run: impl FnOnce() -> Result<T>) -> Result<T> {
    observe_fixture_phase(
        phase,
        http_diagnostics_enabled(),
        Instant::now,
        |record| emit_fixture_phase(record, &mut std::io::stderr().lock()),
        run,
    )
}

#[cfg(test)]
mod fixture_phase_observation_tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct BrokenPhaseWriter {
        fail_at: usize,
        writes: usize,
        bytes: Vec<u8>,
    }
    impl Write for BrokenPhaseWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.writes += 1;
            if self.writes == self.fail_at {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "synthetic_private_writer_error",
                ));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            panic!("phase emitter must not flush")
        }
    }

    #[test]
    fn broken_start_or_terminal_output_preserves_success_without_retry() {
        for fail_at in [1, 2] {
            let runs = Cell::new(0);
            let mut writer = BrokenPhaseWriter {
                fail_at,
                writes: 0,
                bytes: Vec::new(),
            };
            let value = json!({"private_payload":"synthetic_private_operation_payload"});
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                observe_fixture_phase(
                    FixturePhase::Startup,
                    true,
                    Instant::now,
                    |record| emit_fixture_phase(record, &mut writer),
                    || {
                        runs.set(runs.get() + 1);
                        Ok(value.clone())
                    },
                )
            }));
            assert!(result.is_ok(), "diagnostic write failure must not panic");
            assert_eq!(result.unwrap(), Ok(value));
            assert_eq!(runs.get(), 1);
            assert_eq!(writer.writes, 2);
            let output = std::str::from_utf8(&writer.bytes).unwrap();
            assert_eq!(output.lines().count(), 1);
            assert!(output.starts_with("FP004_FIXTURE_PHASE {"));
            assert!(!output.contains("synthetic_private"));
        }
    }

    #[test]
    fn broken_start_or_terminal_output_preserves_error_without_retry() {
        for fail_at in [1, 2] {
            let runs = Cell::new(0);
            let mut writer = BrokenPhaseWriter {
                fail_at,
                writes: 0,
                bytes: Vec::new(),
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                observe_fixture_phase(
                    FixturePhase::Initializer,
                    true,
                    Instant::now,
                    |record| emit_fixture_phase(record, &mut writer),
                    || {
                        runs.set(runs.get() + 1);
                        Err::<(), _>("synthetic_private_original_error")
                    },
                )
            }));
            assert!(result.is_ok(), "diagnostic write failure must not panic");
            assert_eq!(result.unwrap(), Err("synthetic_private_original_error"));
            assert_eq!(runs.get(), 1);
            assert_eq!(writer.writes, 2);
            let output = std::str::from_utf8(&writer.bytes).unwrap();
            assert_eq!(output.lines().count(), 1);
            assert!(output.starts_with("FP004_FIXTURE_PHASE {"));
            assert!(!output.contains("synthetic_private"));
        }
    }

    #[test]
    fn success_preserves_original_value_and_records_operation_order() {
        let at = Instant::now();
        let clocks = Cell::new(0);
        let calls = RefCell::new(Vec::new());
        let records = RefCell::new(Vec::new());
        let result = observe_fixture_phase(
            FixturePhase::Startup,
            true,
            || {
                let n = clocks.get();
                clocks.set(n + 1);
                at + Duration::from_millis(n * 23)
            },
            |record| {
                calls.borrow_mut().push("record");
                records.borrow_mut().push(record.public_json());
            },
            || {
                calls.borrow_mut().push("operation");
                Ok(json!({"private_payload":"not_a_phase_field"}))
            },
        );
        assert_eq!(result, Ok(json!({"private_payload":"not_a_phase_field"})));
        assert_eq!(
            *records.borrow(),
            vec![
                json!({"phase":"startup","event":"start","elapsed_ms":0,"ok":null}),
                json!({"phase":"startup","event":"terminal","elapsed_ms":23,"ok":true}),
            ]
        );
        assert_eq!(*calls.borrow(), vec!["record", "operation", "record"]);
        assert_eq!(clocks.get(), 2);
    }

    #[test]
    fn failure_preserves_original_error_and_emits_only_boolean_outcome() {
        let at = Instant::now();
        let clocks = Cell::new(0);
        let runs = Cell::new(0);
        let mut records = Vec::new();
        let result: Result<()> = observe_fixture_phase(
            FixturePhase::Initializer,
            true,
            || {
                let n = clocks.get();
                clocks.set(n + 1);
                at + Duration::from_millis(n * 71)
            },
            |record| records.push(record.public_json()),
            || {
                runs.set(runs.get() + 1);
                Err("original_sensitive_error")
            },
        );
        assert_eq!(result, Err("original_sensitive_error"));
        assert_eq!(runs.get(), 1);
        assert_eq!(
            records,
            vec![
                json!({"phase":"initializer","event":"start","elapsed_ms":0,"ok":null}),
                json!({"phase":"initializer","event":"terminal","elapsed_ms":71,"ok":false}),
            ]
        );
        assert!(!serde_json::to_string(&records)
            .unwrap()
            .contains("original_sensitive_error"));
    }

    #[test]
    fn disabled_observation_never_reads_clock_or_emits_and_runs_once() {
        for fail in [false, true] {
            let runs = Cell::new(0);
            let result = observe_fixture_phase(
                FixturePhase::OrdinaryRequest,
                false,
                || panic!("disabled clock called"),
                |_| panic!("disabled emitter called"),
                || {
                    runs.set(runs.get() + 1);
                    if fail {
                        Err("unchanged")
                    } else {
                        Ok(19)
                    }
                },
            );
            assert_eq!(result, if fail { Err("unchanged") } else { Ok(19) });
            assert_eq!(runs.get(), 1);
        }
    }

    #[test]
    fn all_closed_phases_format_bounded_records_without_arbitrary_fields() {
        for (phase, label) in [
            (FixturePhase::Startup, "startup"),
            (FixturePhase::Initializer, "initializer"),
            (FixturePhase::OrdinaryRequest, "ordinary_request"),
        ] {
            for ok in [None, Some(false), Some(true)] {
                let value = FixturePhaseRecord {
                    phase,
                    elapsed_ms: u64::MAX,
                    ok,
                }
                .public_json();
                assert_eq!(value["phase"], label);
                assert_eq!(
                    value["event"],
                    if ok.is_some() { "terminal" } else { "start" }
                );
                assert_eq!(value.as_object().unwrap().len(), 4);
                assert_eq!(value["elapsed_ms"], u64::MAX);
                assert_eq!(value["ok"], json!(ok));
                assert!(format!("FP004_FIXTURE_PHASE {value}").len() <= 144);
            }
        }
    }

    #[test]
    fn fake_elapsed_does_not_change_ordinary_or_initializer_reply_budget() {
        for initializer in [false, true] {
            let at = Instant::now();
            let clocks = Cell::new(0);
            let seen = Cell::new(None);
            let mut input = Vec::new();
            let mut records = Vec::new();
            let response = json!({"schema":MONEY_SCHEMA,"kind":"initialized","scenarios":
                SCENARIOS.iter().map(|id| json!({"scenario_id":id})).collect::<Vec<_>>()});
            let mut frame = serde_json::to_vec(&response).unwrap();
            frame.push(b'\n');
            let phase = if initializer {
                FixturePhase::Initializer
            } else {
                FixturePhase::OrdinaryRequest
            };
            let result = observe_fixture_phase(
                phase,
                true,
                || {
                    let n = clocks.get();
                    clocks.set(n + 1);
                    at + Duration::from_secs(n * 3000)
                },
                |record| records.push(record.public_json()),
                || {
                    let receive = |budget| {
                        seen.set(Some(budget));
                        Ok(frame)
                    };
                    if initializer {
                        initialize_money_fixture(false, Some(&mut input), receive)
                    } else {
                        request_money_fixture(
                            false,
                            Some(&mut input),
                            json!({"schema":MONEY_SCHEMA,"op":"money_init"}),
                            receive,
                        )
                    }
                },
            );
            assert_eq!(result, Ok(response));
            assert_eq!(
                seen.get(),
                Some(Duration::from_secs(if initializer { 2520 } else { 180 }))
            );
            assert_eq!(records.len(), 2);
            assert_eq!(records[1]["elapsed_ms"], 3_000_000);
        }
    }
}

enum MoneyFixtureReplyBudget {
    Ordinary,
    Initializer,
}
impl MoneyFixtureReplyBudget {
    fn duration(self) -> Result<Duration> {
        match self {
            Self::Ordinary => Ok(Duration::from_secs(180)),
            // Fourteen sequential finalized setup waits share one initialization reply.
            Self::Initializer => Duration::from_secs(180)
                .checked_mul(14)
                .ok_or("fixture_initializer_reply_budget"),
        }
    }
}

fn receive_money_fixture_reply(
    output: &Receiver<Result<Vec<u8>>>,
    budget: Duration,
) -> Result<Vec<u8>> {
    output
        .recv_timeout(budget)
        .map_err(|_| "fixture_response_timeout")?
}

fn exchange_money_fixture(
    closed: bool,
    input: Option<&mut impl Write>,
    request: Value,
    budget: MoneyFixtureReplyBudget,
    receive: impl FnOnce(Duration) -> Result<Vec<u8>>,
) -> Result<Value> {
    if closed || request["schema"] != MONEY_SCHEMA {
        return Err("request_binding");
    }
    let mut bytes = serde_json::to_vec(&request).map_err(|_| "request_json")?;
    bytes.push(b'\n');
    if bytes.len() > 4096 {
        return Err("request_limit");
    }
    let input = input.ok_or("fixture_stdin_closed")?;
    input.write_all(&bytes).map_err(|_| "fixture_write")?;
    input.flush().map_err(|_| "fixture_flush")?;
    let frame = receive(budget.duration()?)?;
    let response = parse_frame(&frame)?;
    if response["kind"] == "refused" {
        return Err("native_fixture_refused");
    }
    Ok(response)
}

fn request_money_fixture(
    closed: bool,
    input: Option<&mut impl Write>,
    request: Value,
    receive: impl FnOnce(Duration) -> Result<Vec<u8>>,
) -> Result<Value> {
    exchange_money_fixture(
        closed,
        input,
        request,
        MoneyFixtureReplyBudget::Ordinary,
        receive,
    )
}

fn initialize_money_fixture(
    closed: bool,
    input: Option<&mut impl Write>,
    receive: impl FnOnce(Duration) -> Result<Vec<u8>>,
) -> Result<Value> {
    let initialized = exchange_money_fixture(
        closed,
        input,
        json!({"schema":MONEY_SCHEMA,"op":"money_init"}),
        MoneyFixtureReplyBudget::Initializer,
        receive,
    )?;
    if initialized["kind"] != "initialized"
        || initialized["scenarios"].as_array().map(Vec::len) != Some(6)
    {
        return Err("native_six_market_corpus");
    }
    for (actual, expected) in initialized["scenarios"]
        .as_array()
        .ok_or("scenarios")?
        .iter()
        .zip(SCENARIOS)
    {
        if actual["scenario_id"] != expected {
            return Err("scenario_contract");
        }
    }
    Ok(initialized)
}

#[cfg(test)]
mod initializer_reply_budget_tests {
    use super::*;
    use std::{cell::Cell, io};

    fn initialized() -> Value {
        json!({"schema":MONEY_SCHEMA,"kind":"initialized","scenarios":
            SCENARIOS.iter().map(|id| json!({"scenario_id":id})).collect::<Vec<_>>()})
    }

    fn frame(value: &Value) -> Vec<u8> {
        let mut bytes = serde_json::to_vec(value).unwrap();
        bytes.push(b'\n');
        bytes
    }

    fn reply_after(delay: Duration, value: Value) -> impl FnOnce(Duration) -> Result<Vec<u8>> {
        move |budget| {
            if delay > budget {
                Err("fixture_response_timeout")
            } else {
                Ok(frame(&value))
            }
        }
    }

    #[test]
    fn initializer_accepts_delayed_reply_with_finite_aggregate_budget() {
        let expected = initialized();
        let aggregate = Duration::from_secs(2520);
        for delay in [Duration::from_secs(181), aggregate] {
            let mut input = Vec::new();
            let seen = Cell::new(None);
            let response = initialize_money_fixture(false, Some(&mut input), |budget| {
                seen.set(Some(budget));
                reply_after(delay, expected.clone())(budget)
            });
            assert_eq!(response, Ok(expected.clone()));
            assert_eq!(seen.get(), Some(aggregate));
            assert_eq!(
                input,
                frame(&json!({"schema":MONEY_SCHEMA,"op":"money_init"}))
            );
        }
        let mut input = Vec::new();
        assert_eq!(
            initialize_money_fixture(
                false,
                Some(&mut input),
                reply_after(Duration::from_secs(2521), expected)
            ),
            Err("fixture_response_timeout")
        );
    }

    #[test]
    fn ordinary_money_init_json_cannot_select_initializer_budget() {
        let mut input = Vec::new();
        let seen = Cell::new(None);
        let request = json!({"schema":MONEY_SCHEMA,"op":"money_init",
            "timeout":2520,"reply_budget":2520});
        let result = request_money_fixture(false, Some(&mut input), request.clone(), |budget| {
            seen.set(Some(budget));
            reply_after(Duration::from_secs(181), initialized())(budget)
        });
        assert_eq!(result, Err("fixture_response_timeout"));
        assert_eq!(seen.get(), Some(Duration::from_secs(180)));
        assert_eq!(input, frame(&request));
    }

    #[test]
    fn ordinary_reply_at_single_budget_boundary_is_accepted() {
        let mut input = Vec::new();
        let response = json!({"schema":MONEY_SCHEMA,"kind":"counters"});
        assert_eq!(
            request_money_fixture(
                false,
                Some(&mut input),
                json!({"schema":MONEY_SCHEMA,"op":"money_counters"}),
                reply_after(Duration::from_secs(180), response.clone())
            ),
            Ok(response)
        );
    }

    #[test]
    fn initializer_preserves_exact_six_scenario_corpus() {
        let original = initialized();
        let mut cases = Vec::new();
        let mut wrong_kind = original.clone();
        wrong_kind["kind"] = json!("readback");
        cases.push((wrong_kind, "native_six_market_corpus"));
        let mut missing = original.clone();
        missing["scenarios"].as_array_mut().unwrap().pop();
        cases.push((missing, "native_six_market_corpus"));
        let mut extra = original.clone();
        extra["scenarios"]
            .as_array_mut()
            .unwrap()
            .push(json!({"scenario_id":"extra"}));
        cases.push((extra, "native_six_market_corpus"));
        let mut wrong_order = original.clone();
        wrong_order["scenarios"].as_array_mut().unwrap().swap(0, 1);
        cases.push((wrong_order, "scenario_contract"));
        let mut wrong_id = original;
        wrong_id["scenarios"][0]["scenario_id"] = json!("wrong");
        cases.push((wrong_id, "scenario_contract"));
        for (response, error) in cases {
            let mut input = Vec::new();
            assert_eq!(
                initialize_money_fixture(false, Some(&mut input), |_| Ok(frame(&response))),
                Err(error)
            );
        }
    }

    #[test]
    fn initializer_preserves_shared_response_errors() {
        let response = initialized();
        let mut no_newline = frame(&response);
        no_newline.pop();
        let mut wrong_schema = response.clone();
        wrong_schema["schema"] = json!("wrong");
        let mut noncanonical = b" ".to_vec();
        noncanonical.extend(frame(&response));
        for (bytes, error) in [
            (b"malformed\n".to_vec(), "frame_json"),
            (no_newline, "frame_limit_or_termination"),
            (vec![b'\n'; MAX_FRAME + 1], "frame_limit_or_termination"),
            (frame(&wrong_schema), "native_frame_contract"),
            (noncanonical, "native_frame_contract"),
            (
                frame(&json!({"schema":MONEY_SCHEMA,"kind":"refused"})),
                "native_fixture_refused",
            ),
        ] {
            let mut input = Vec::new();
            assert_eq!(
                initialize_money_fixture(false, Some(&mut input), |_| Ok(bytes)),
                Err(error)
            );
        }
        let mut input = Vec::new();
        assert_eq!(
            initialize_money_fixture(false, Some(&mut input), |_| Err("bounded_child_frame")),
            Err("bounded_child_frame")
        );
    }

    #[test]
    fn disconnected_reply_preserves_timeout_error() {
        let (send, receive) = mpsc::channel::<Result<Vec<u8>>>();
        drop(send);
        let mut input = Vec::new();
        assert_eq!(
            initialize_money_fixture(false, Some(&mut input), |budget| {
                receive_money_fixture_reply(&receive, budget)
            }),
            Err("fixture_response_timeout")
        );
    }

    #[test]
    fn invalid_requests_and_closed_input_never_receive() {
        let fixed = json!({"schema":MONEY_SCHEMA,"op":"money_init"});
        let mut input = Vec::new();
        assert_eq!(
            initialize_money_fixture(true, Some(&mut input), |_| panic!(
                "closed request received"
            )),
            Err("request_binding")
        );
        assert!(input.is_empty());
        assert_eq!(
            request_money_fixture(
                false,
                Some(&mut input),
                json!({"schema":"wrong","op":"money_init"}),
                |_| panic!("invalid schema received")
            ),
            Err("request_binding")
        );
        assert_eq!(
            request_money_fixture(
                false,
                Some(&mut input),
                json!({"schema":MONEY_SCHEMA,"op":"money_init","padding":"x".repeat(4096)}),
                |_| panic!("oversized request received")
            ),
            Err("request_limit")
        );
        assert_eq!(
            request_money_fixture(false, None::<&mut Vec<u8>>, fixed, |_| panic!(
                "closed input received"
            )),
            Err("fixture_stdin_closed")
        );
        assert!(input.is_empty());
    }

    struct FailingWrite(bool);
    impl Write for FailingWrite {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.0 {
                Err(io::Error::from(io::ErrorKind::BrokenPipe))
            } else {
                Ok(bytes.len())
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        }
    }

    #[test]
    fn write_and_flush_failures_preserve_errors_without_receiving() {
        for (fail_write, expected) in [(true, "fixture_write"), (false, "fixture_flush")] {
            let mut input = FailingWrite(fail_write);
            assert_eq!(
                initialize_money_fixture(false, Some(&mut input), |_| panic!(
                    "failed write received"
                )),
                Err(expected)
            );
        }
    }
}

pub struct MoneyFixture {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<Result<Vec<u8>>>,
    pub ready: Value,
    pub rpc: LoopbackRpc,
    closed: bool,
}
impl MoneyFixture {
    pub fn start() -> Result<Self> {
        with_fixture_phase(FixturePhase::Startup, || {
            let path = binary("FP003_MONEY_FIXTURE_BIN")?;
            let digest = sha(&fs::read(&path).map_err(|_| "fixture_binary_digest")?);
            let mut child = Command::new(path)
                .arg("--money-server")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .map_err(|_| "fixture_spawn")?;
            let input = child.stdin.take().ok_or("fixture_stdin")?;
            let output = lines(child.stdout.take().ok_or("fixture_stdout")?);
            let ready = parse_frame(
                &output
                    .recv_timeout(Duration::from_secs(180))
                    .map_err(|_| "fixture_ready_timeout")??,
            )?;
            if text(&ready, "kind")? != "ready"
                || key(&ready, "program")? != ID
                || ready["pins"]["fixture_sha256"].as_str() != Some(digest.as_str())
                || ready["wallets"].as_array().map(Vec::len) != Some(3)
            {
                return Err("fixture_ready_binding");
            }
            let sbf_dir = PathBuf::from(
                std::env::var_os("SBF_OUT_DIR").ok_or("explicit_sbf_artifact_required")?,
            );
            if !sbf_dir.is_absolute() {
                return Err("absolute_sbf_artifact");
            }
            let elf =
                fs::read(sbf_dir.join("flashpoint_market.so")).map_err(|_| "sbf_artifact_read")?;
            if ready["pins"]["elf_sha256"] != sha(&elf)
                || ready["pins"]["program"] != ready["program"]
                || ready["pins"]["genesis"] != ready["genesis"]
                || ready["pins"]["rpc"] != ready["rpc"]
            {
                return Err("fixture_public_build_binding");
            }
            key(&ready, "genesis")?;
            key(&ready, "mint")?;
            let rpc = literal_rpc(text(&ready, "rpc")?)?;
            Ok(Self {
                child,
                input: Some(input),
                output,
                ready,
                rpc,
                closed: false,
            })
        })
    }
    pub fn request(&mut self, request: Value) -> Result<Value> {
        with_fixture_phase(FixturePhase::OrdinaryRequest, || {
            let output = &self.output;
            request_money_fixture(self.closed, self.input.as_mut(), request, |budget| {
                receive_money_fixture_reply(output, budget)
            })
        })
    }
    fn init(&mut self) -> Result<Value> {
        with_fixture_phase(FixturePhase::Initializer, || {
            let output = &self.output;
            initialize_money_fixture(self.closed, self.input.as_mut(), |budget| {
                receive_money_fixture_reply(output, budget)
            })
        })
    }
    fn readback(&mut self, scenario: &str, wallet: usize, minimum: u64) -> Result<Value> {
        let result = self.request(json!({"schema":MONEY_SCHEMA,"op":"money_readback",
            "scenario_id":scenario,"wallet_id":wallet.to_string(),"min_context_slot":minimum.to_string()}))?;
        if result["kind"] != "readback"
            || decimal(&result["context_slot"])? < minimum
            || result["scenario_id"] != scenario
            || result["wallet_id"] != wallet.to_string()
        {
            return Err("readback_binding");
        }
        Ok(result)
    }
    fn direct(&mut self, scenario: &str, wallet: usize) -> Result<DirectReceipt> {
        self.direct_destination(scenario, wallet, false)
    }
    fn direct_destination(
        &mut self,
        scenario: &str,
        wallet: usize,
        alternate: bool,
    ) -> Result<DirectReceipt> {
        let mut request = json!({"schema":MONEY_SCHEMA,"op":"money_snapshot",
            "scenario_id":scenario,"wallet_id":wallet.to_string()});
        if alternate {
            request["destination"] = json!("same_owner_alternate");
        }
        let snapshot = self.request(request)?;
        if snapshot.get("settlementDestination").is_some() != alternate {
            return Err("snapshot_destination_binding");
        }
        if snapshot["rpc"] != self.ready["rpc"]
            || snapshot["genesis"] != self.ready["genesis"]
            || snapshot["scenario_id"] != scenario
            || snapshot["wallet_id"] != wallet.to_string()
        {
            return Err("snapshot_context");
        }
        let minimum = decimal(&snapshot["minContextSlot"])?;
        let before = self.readback(scenario, wallet, minimum)?;
        let packet = ordinary_unsigned_packet(&snapshot)?;
        let signed = self.request(json!({"schema":MONEY_SCHEMA,"op":"sign_only",
            "scenario_id":scenario,"wallet_id":wallet.to_string(),"operation_kind":packet.operation,
            "wireBase64":STANDARD.encode(&packet.bytes),"message_sha256":packet.message_sha256}))?;
        let signed = validate_signed(&packet, &signed)?;
        // The test parent, not the shared signing process, sends this exact wire.
        if self
            .rpc
            .send_transaction(&signed.bytes, minimum)
            .map_err(|error| {
                // Diagnose the original packet without retrying, replacing its blockhash,
                // or printing untrusted provider logs or transaction payloads.
                eprintln!(
                    "FP004 direct send refused scenario={scenario} wallet={wallet} operation={} category={error:?}",
                    packet.operation
                );
                if let Ok(probe) = self.rpc.simulate_transaction(&signed.bytes, minimum) {
                    let failure = probe.error.as_ref().map(|value| value.value());
                    let instruction = failure
                        .and_then(|value| value.get("InstructionError"))
                        .and_then(|value| value.get(0))
                        .and_then(Value::as_u64);
                    let custom = failure
                        .and_then(|value| value.get("InstructionError"))
                        .and_then(|value| value.get(1))
                        .and_then(|value| value.get("Custom"))
                        .and_then(Value::as_u64);
                    let budget_exceeded = failure
                        .and_then(|value| value.get("InstructionError"))
                        .and_then(|value| value.get(1))
                        .and_then(Value::as_str)
                        == Some("ComputationalBudgetExceeded");
                    let program_failed_to_complete = failure
                        .and_then(|value| value.get("InstructionError"))
                        .and_then(|value| value.get(1))
                        .and_then(Value::as_str)
                        == Some("ProgramFailedToComplete");
                    let compute_meter_exceeded = probe
                        .logs
                        .iter()
                        .any(|line| line.contains("exceeded CUs meter"));
                    eprintln!(
                        "FP004 original packet simulation evidence_class=simulated n=1 instruction={instruction:?} custom={custom:?} budget_exceeded={budget_exceeded} program_failed_to_complete={program_failed_to_complete} compute_meter_exceeded={compute_meter_exceeded} units_consumed={:?}",
                        probe.compute_units_consumed
                    );
                }
                "direct_rpc_send"
            })?
            != signed.signature
        {
            return Err("original_signature");
        }
        let start = Instant::now();
        let slot = loop {
            let status = self
                .rpc
                .signature_statuses(&[signed.signature])
                .map_err(|error| {
                    eprintln!(
                        "FP004 original signature status refused scenario={scenario} wallet={wallet} operation={} category={error:?} elapsed_ms={}",
                        packet.operation,
                        start.elapsed().as_millis()
                    );
                    "direct_status"
                })?;
            if let Some(Some(status)) = status.statuses.first() {
                if status.commitment == Some(Commitment::Finalized) {
                    if status.error.is_some() {
                        return Err("direct_finalized_error");
                    }
                    break status.slot;
                }
            }
            if start.elapsed() > Duration::from_secs(180) {
                return Err("direct_finality_timeout");
            }
            thread::sleep(Duration::from_millis(100));
        };
        let after = self.readback(scenario, wallet, slot)?;
        if !after["signature_observations"]
            .as_array()
            .ok_or("signature_observations")?
            .iter()
            .any(|row| {
                row["signature_sha256"] == sha(&signed.signature)
                    && row["status"]["finalized"] == true
                    && row["status"]["error"].is_null()
            })
        {
            return Err("independent_signature_readback");
        }
        Ok(DirectReceipt {
            signature: signed.signature,
            slot,
            operation: packet.operation,
            destination_account: if alternate {
                "referralRecipient"
            } else {
                "buyerToken"
            },
            original_bytes: signed.bytes,
            last_valid_block_height: decimal(&snapshot["lastValidBlockHeight"])?,
            before,
            after,
        })
    }
    fn claim_once(&mut self, receipt: &DirectReceipt, scenario: &Value) -> Result<(Value, Value)> {
        let name = match receipt.operation.as_str() {
            "settle_position" => CLAIM_IDS[0],
            "claim_referral" => CLAIM_IDS[1],
            _ => return Err("claim_once_operation"),
        };
        let wallet = if name == CLAIM_IDS[0] { 0 } else { 2 };
        if scenario["scenario_id"] != SCENARIOS[0] {
            return Err("claim_once_scenario");
        }
        let keys = ROLLBACK_ACCOUNT_NAMES
            .iter()
            .map(|field| {
                if *field == "activeSlot" {
                    key(scenario, "activeSlot").map(|k| k.to_bytes())
                } else {
                    key(&receipt.after["accounts"][*field], "address").map(|k| k.to_bytes())
                }
            })
            .collect::<Result<Vec<_>>>()?;
        let before = self
            .rpc
            .multiple_accounts(&keys, receipt.slot)
            .map_err(|_| "claim_once_independent_before")?;
        if keys[0] != key(scenario, "market")?.to_bytes()
            || rollback_account_digest(&rpc_views(&keys, &before)?)?
                != rollback_account_digest(&receipt.after["accounts"])?
        {
            return Err("claim_once_original_poststate_drift");
        }
        let refusal = self.request(json!({"schema":MONEY_SCHEMA,"op":"negative","name":name,
            "scenario_id":SCENARIOS[0],"wallet_id":wallet.to_string()}))?;
        let after = self
            .rpc
            .multiple_accounts(&keys, decimal(&refusal["after_context_slot"])?)
            .map_err(|_| "claim_once_independent_after")?;
        let simulated = validate_repeat_claim(
            name,
            &keys,
            &receipt.signature,
            receipt.slot,
            &before,
            &after,
            &refusal,
        )?;
        let height = self
            .rpc
            .block_height(after.context_slot)
            .map_err(|_| "claim_once_original_height")?;
        if height > receipt.last_valid_block_height {
            return Err("claim_once_original_expired");
        }
        // Ordinary preflight remains enabled. Replay the bytes already held by the
        // direct parent; never request another signature or renew the blockhash.
        let sent = self
            .rpc
            .send_transaction(&receipt.original_bytes, after.context_slot);
        let final_accounts = self
            .rpc
            .multiple_accounts(&keys, after.context_slot)
            .map_err(|_| "claim_once_resend_accounts")?;
        let status = self
            .rpc
            .signature_statuses(&[receipt.signature])
            .map_err(|_| "claim_once_resend_status")?;
        let resent = validate_original_claim_resend(
            name,
            &keys,
            &receipt.original_bytes,
            &receipt.signature,
            receipt.slot,
            height,
            receipt.last_valid_block_height,
            &after,
            &final_accounts,
            &status,
            sent,
        )?;
        Ok((simulated, resent))
    }
    fn rollback_probe(&mut self, first: &DirectReceipt) -> Result<DirectReceipt> {
        // Do not create a normal repeat snapshot: the charged failure fee would
        // stale its payer-lamport cache binding. Probe has its own fixed lifetime.
        let response = self.request(json!({"schema":MONEY_SCHEMA,"op":"rollback_cpi_probe"}))?;
        let minimum = decimal(&response["minContextSlot"])?;
        if minimum < first.slot {
            return Err("rollback_before_first_buy");
        }
        let known = &first.after["accounts"];
        closed(known, &ROLLBACK_ACCOUNT_NAMES)?;
        let keys = ROLLBACK_ACCOUNT_NAMES
            .iter()
            .map(|name| key(&known[*name], "address").map(|key| key.to_bytes()))
            .collect::<Result<Vec<_>>>()?;
        let before = self
            .rpc
            .multiple_accounts(&keys, minimum)
            .map_err(|_| "rollback_independent_accounts")?;
        let views = rpc_views(&keys, &before)?;
        if rollback_account_digest(&views)? != rollback_account_digest(known)? {
            return Err("rollback_first_buy_drift");
        }
        let mut snapshot = json!({"schema":MONEY_SCHEMA,"kind":"snapshot","scenario_id":"equalizer_yes","wallet_id":"0",
            "operationKinds":["buy"],"operation_kind":"buy","phase":"1","rpc":self.ready["rpc"],"genesis":self.ready["genesis"],
            "program":self.ready["program"],"pins":self.ready["pins"],"buyer":self.ready["wallets"][0]["address"],
            "feePayer":self.ready["wallets"][0]["address"],"rentPayer":self.ready["wallets"][0]["address"],
            "referrer":self.ready["wallets"][2]["address"],"k":2,"outcome":0,"gross":"100000000","expectedEpoch":"0",
            "minContextSlot":response["minContextSlot"],"blockhash":response["blockhash"],"lastValidBlockHeight":response["lastValidBlockHeight"],"preState":views});
        for name in ROLLBACK_ACCOUNT_NAMES {
            if name != "payer" {
                snapshot[name] = known[name]["address"].clone();
            }
        }
        let signed = validate_rollback(&self.ready, &snapshot, &response)?;
        if self
            .rpc
            .block_height(minimum)
            .map_err(|_| "rollback_block_height")?
            > decimal(&response["lastValidBlockHeight"])?
        {
            return Err("rollback_expired");
        }
        if self
            .rpc
            .send_transaction_failure_probe(&signed.bytes, minimum)
            .map_err(|_| "rollback_direct_submit")?
            != signed.signature
        {
            return Err("original_signature");
        }
        let start = Instant::now();
        let slot = loop {
            let statuses = self
                .rpc
                .signature_statuses(&[signed.signature])
                .map_err(|_| "rollback_status")?;
            if let Some(Some(status)) = statuses.statuses.first() {
                if status.commitment == Some(Commitment::Finalized) {
                    if status.error.as_ref().map(|e| e.value())
                        != Some(&json!({"InstructionError":[3,{"Custom":6404}]}))
                    {
                        return Err("rollback_finalized_error");
                    }
                    break status.slot;
                }
            }
            if start.elapsed() > Duration::from_secs(180) {
                return Err("rollback_finality_timeout");
            }
            thread::sleep(Duration::from_millis(100));
        };
        let raw = self
            .rpc
            .transaction_receipt(&signed.signature, &Commitment::Finalized)
            .map_err(|_| "rollback_receipt")?
            .ok_or("rollback_missing_receipt")?;
        validate_rollback_receipt(&signed, &raw, slot, &snapshot)?;
        let after = self
            .rpc
            .multiple_accounts(&keys, slot)
            .map_err(|_| "rollback_independent_after")?;
        let after = rpc_views(&keys, &after)?;
        validate_rollback_effects(&snapshot["preState"], &after, &raw)?;
        Ok(DirectReceipt {
            signature: signed.signature,
            slot,
            operation: "rollback_cpi_probe".into(),
            destination_account: "buyerToken",
            original_bytes: Vec::new(),
            last_valid_block_height: 0,
            before: json!({"accounts":snapshot["preState"]}),
            after: json!({"accounts":after,"raw":raw}),
        })
    }
    fn admin(&mut self, scenario: &str, action: &str) -> Result<()> {
        let result = self.request(
            json!({"schema":MONEY_SCHEMA,"op":"admin","scenario_id":scenario,"action":action}),
        )?;
        if result["kind"] != "admin"
            || result["action"] != action
            || result["scenario_id"] != scenario
        {
            return Err("native_admin_binding");
        }
        Ok(())
    }
    fn finish(&mut self) -> Result<()> {
        if !self.closed {
            let response = self.request(json!({"schema":MONEY_SCHEMA,"op":"close"}))?;
            if response["kind"] != "closed" || response["cleanup"] != true {
                return Err("native_fixture_cleanup");
            }
            self.closed = true;
        }
        self.input.take();
        wait_exit(&mut self.child)
    }
}
impl Drop for MoneyFixture {
    fn drop(&mut self) {
        if let Err(reason) = self.finish() {
            // EOF returns through the native owner and its ValidatorProcess Drop.
            // A timeout remains UNKNOWN; no second validator cleanup is invented.
            self.input.take();
            eprintln!(
                "FP004 shared fixture cleanup UNKNOWN pid={} reason={reason}",
                self.child.id()
            );
        }
    }
}
struct DirectReceipt {
    original_bytes: Vec<u8>,
    last_valid_block_height: u64,
    signature: [u8; 64],
    slot: u64,
    operation: String,
    destination_account: &'static str,
    before: Value,
    after: Value,
}
fn rpc_views(
    keys: &[[u8; 32]],
    snapshot: &flashpoint_keeper::rpc::AccountSnapshot,
) -> Result<Value> {
    if keys.len() != 12 || snapshot.accounts.len() != 12 {
        return Err("rollback_account_count");
    }
    let mut views = json!({});
    for ((name, address), account) in ROLLBACK_ACCOUNT_NAMES
        .iter()
        .zip(keys)
        .zip(&snapshot.accounts)
    {
        views[*name]=account.as_ref().map(|a|json!({"address":bs58::encode(address).into_string(),"owner":bs58::encode(a.owner).into_string(),
            "data":STANDARD.encode(&a.data),"executable":a.executable,"lamports":a.lamports.to_string(),"rentEpoch":a.rent_epoch.to_string(),"context_slot":snapshot.context_slot.to_string()})).unwrap_or(Value::Null);
    }
    Ok(views)
}
fn wait_exit(child: &mut Child) -> Result<()> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|_| "child_wait")? {
            return if status.success() {
                Ok(())
            } else {
                Err("child_exit_failure")
            };
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err("child_exit_unknown");
        }
        thread::sleep(Duration::from_millis(20));
    }
}
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "fp004-direct-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| "clock")?
                .as_nanos()
        ));
        fs::create_dir(&path).map_err(|_| "scratch_create")?;
        Ok(Self(
            fs::canonicalize(path).map_err(|_| "scratch_canonicalize")?,
        ))
    }
    fn controlled_manifest(&self, fixture: &mut MoneyFixture) -> Result<PathBuf> {
        let artifact = fixture.request(json!({"schema":MONEY_SCHEMA,"op":"public_genesis"}))?;
        let declaration = origin_declaration(&fixture.ready, &artifact)?;
        let path = self.0.join("public.origin.json");
        fs::write(
            &path,
            serde_json::to_vec(&declaration).map_err(|_| "manifest_json")?,
        )
        .map_err(|_| "manifest_write")?;
        let manifest = read_manifest(&path).map_err(|_| "native_origin_manifest")?;
        history::probe_local_origin(&manifest, &fixture.rpc, None)
            .map_err(|_| "native_origin_source_proof")?
            .ok_or("native_origin_source_not_proven")?;
        Ok(path)
    }
    fn unknown_manifest(&self, ready: &Value) -> Result<PathBuf> {
        let path = self.0.join("public.origin.json");
        // An honest incomplete binding, never a fabricated genesis witness.
        let bytes = serde_json::to_vec(&json!({"version":1,"genesis":text(ready,"genesis")?,
            "program":text(ready,"program")?,"usdc_mint":text(ready,"mint")?,
            "abi_digest":sha_abi(),"origin_slot":0,"origin_signature":null,
            "proof":{"kind":"external_unknown"}}))
        .map_err(|_| "manifest_json")?;
        fs::write(&path, bytes).map_err(|_| "manifest_write")?;
        Ok(path)
    }
    fn cleanup(&self) -> Result<()> {
        fs::remove_dir_all(&self.0).map_err(|_| "owned_scratch_cleanup")
    }
}
pub fn sha_abi() -> String {
    abi_digest()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if self.0.exists() {
            eprintln!(
                "FP004 acceptance scratch preserved after incomplete cleanup: {}",
                self.0.display()
            );
        }
    }
}
pub const HTTP_OBSERVATION_HORIZON: Duration = Duration::from_secs(60);

fn observation_remaining(budget: Duration, elapsed: Duration) -> std::io::Result<Duration> {
    budget
        .checked_sub(elapsed)
        .filter(|remaining| !remaining.is_zero())
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::TimedOut))
}

pub trait HttpResponseRead: Read {
    fn set_response_timeout(&mut self, timeout: Duration) -> std::io::Result<()>;
}
impl HttpResponseRead for TcpStream {
    fn set_response_timeout(&mut self, timeout: Duration) -> std::io::Result<()> {
        self.set_read_timeout(Some(timeout))
    }
}
struct HttpObservationReader<'a, R, F> {
    reader: &'a mut R,
    budget: Duration,
    elapsed: F,
    first_remaining: Option<Duration>,
}
impl<R: HttpResponseRead, F: FnMut() -> Duration> Read for HttpObservationReader<'_, R, F> {
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        // A received chunk never renews the observation's monotonic deadline.
        let elapsed = (self.elapsed)();
        self.first_remaining
            .get_or_insert(self.budget.saturating_sub(elapsed));
        let remaining = observation_remaining(self.budget, elapsed)?;
        self.reader.set_response_timeout(remaining)?;
        let count = self.reader.read(output)?;
        if (self.elapsed)() > self.budget {
            return Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
        }
        Ok(count)
    }
}
pub fn read_http_response_with_budget(
    reader: &mut impl HttpResponseRead,
    path: &str,
    request_ordinal: u64,
    budget: Duration,
    elapsed: impl FnMut() -> Duration,
) -> (Result<Value>, Value) {
    let (result, mut metadata) =
        read_http_response_with_budget_diagnostic(reader, path, request_ordinal, budget, elapsed);
    if let Some(fields) = metadata.as_object_mut() {
        fields.remove("observation_elapsed_us");
        fields.remove("remaining_at_read_start_us");
    }
    (result, metadata)
}
fn read_http_response_with_budget_diagnostic(
    reader: &mut impl HttpResponseRead,
    path: &str,
    request_ordinal: u64,
    budget: Duration,
    elapsed: impl FnMut() -> Duration,
) -> (Result<Value>, Value) {
    let mut reader = HttpObservationReader {
        reader,
        budget,
        elapsed,
        first_remaining: None,
    };
    let (result, mut metadata) = read_http_response(&mut reader, path, request_ordinal);
    metadata["observation_elapsed_us"] = json!(duration_us((reader.elapsed)()));
    metadata["remaining_at_read_start_us"] = json!(reader.first_remaining.map(duration_us));
    (result, metadata)
}
pub fn read_http_response(
    reader: impl Read,
    path: &str,
    request_ordinal: u64,
) -> (Result<Value>, Value) {
    let start = Instant::now();
    let mut bytes = Vec::new();
    let io_error = reader
        .take(MAX_FRAME as u64 + 1)
        .read_to_end(&mut bytes)
        .err();
    let elapsed_read_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
    let boundary = bytes.windows(4).position(|w| w == b"\r\n\r\n");
    let headers = if bytes.len() <= MAX_FRAME {
        boundary.and_then(|offset| std::str::from_utf8(&bytes[..offset]).ok())
    } else {
        None
    };
    let lengths = headers.map(|headers| {
        headers
            .lines()
            .filter_map(|line| line.split_once(':'))
            .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .map(|(_, value)| {
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| "api_content_length")
            })
            .collect::<Result<Vec<_>>>()
    });
    let result = (|| {
        if io_error.is_some() {
            return Err("api_response");
        }
        if bytes.len() > MAX_FRAME {
            return Err("api_body_limit");
        }
        let boundary = boundary.ok_or("api_frame")?;
        let headers = headers.ok_or("api_headers")?;
        if !headers.starts_with("HTTP/1.1 200 ") {
            return Err("api_status");
        }
        let body = &bytes[boundary + 4..];
        let length = lengths
            .as_ref()
            .ok_or("api_content_length")?
            .as_ref()
            .map_err(|_| "api_content_length")?;
        if length.as_slice() != [body.len()] {
            return Err("api_content_length");
        }
        serde_json::from_slice(body).map_err(|_| "api_json")
    })();
    let status = headers.and_then(|headers| {
        let mut fields = headers.lines().next()?.split(' ');
        if fields.next()? != "HTTP/1.1" {
            return None;
        }
        let value = fields.next()?;
        (value.len() == 3 && value.bytes().all(|b| b.is_ascii_digit()))
            .then(|| value.parse::<u16>().ok())
            .flatten()
    });
    let declared_length = lengths
        .as_ref()
        .and_then(|length| length.as_ref().ok())
        .filter(|length| length.len() == 1)
        .map(|length| length[0]);
    let actual_length = headers.and_then(|_| boundary.map(|offset| bytes.len() - offset - 4));
    let route = path.split('?').next().unwrap_or("");
    let route_class = match route {
        "/health" => "health",
        "/v1/history" => "history",
        route
            if route
                .strip_prefix("/v1/wallets/")
                .and_then(|rest| rest.strip_suffix("/portfolio"))
                .is_some_and(|wallet| !wallet.is_empty() && !wallet.contains('/')) =>
        {
            "portfolio"
        }
        _ => "other",
    };
    // Only safe scalars leave this owner; partial headers/body and error text never do.
    let metadata = json!({
        "route_class": route_class,
        "request_ordinal": request_ordinal,
        "outcome": result.as_ref().err().copied().unwrap_or("ok"),
        "elapsed_read_us": elapsed_read_us,
        "unix_ms": SystemTime::now().duration_since(UNIX_EPOCH).ok()
            .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok()),
        "read_bytes": bytes.len(),
        "io_error_kind": io_error.as_ref().map(|error| format!("{:?}", error.kind())),
        "raw_os_error": io_error.as_ref().and_then(|error| error.raw_os_error()),
        "header_boundary_present": boundary.is_some(),
        "header_boundary_offset": boundary,
        "status": status,
        "declared_length": declared_length,
        "actual_length": actual_length,
    });
    (result, metadata)
}

fn duration_us(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

#[derive(Clone, Copy)]
struct KeeperTickObservation {
    observed_at: Instant,
    as_of: Option<u64>,
    canonical_receipts: Option<u64>,
    pending_receipts: Option<u64>,
    events: Option<u64>,
    unresolved_jobs: Option<u64>,
    running: Option<bool>,
    stalled: Option<bool>,
    coverage_complete: Option<bool>,
    origin_admitted: Option<bool>,
}

impl KeeperTickObservation {
    fn from_frame(bytes: &[u8], observed_at: Instant) -> Option<Self> {
        // Untrusted JSON is discarded here, before the short observation lock.
        let frame = serde_json::from_slice::<Value>(bytes).ok()?;
        let object = frame.as_object()?;
        let as_of = object.get("as_of").and_then(|value| {
            value.as_u64().or_else(|| {
                value.as_str().and_then(|value| {
                    (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
                        .then(|| value.parse().ok())
                        .flatten()
                })
            })
        });
        let observation = Self {
            observed_at,
            as_of,
            canonical_receipts: object.get("canonical_receipts").and_then(Value::as_u64),
            pending_receipts: object.get("pending_receipts").and_then(Value::as_u64),
            events: object.get("events").and_then(Value::as_u64),
            unresolved_jobs: object.get("unresolved_jobs").and_then(Value::as_u64),
            running: object.get("running").and_then(Value::as_bool),
            stalled: object.get("stalled").and_then(Value::as_bool),
            coverage_complete: object
                .get("coverage")
                .and_then(|coverage| coverage.get("complete"))
                .and_then(Value::as_bool),
            origin_admitted: object
                .get("coverage")
                .and_then(|coverage| coverage.get("origin_admitted"))
                .and_then(Value::as_bool),
        };
        (observation.as_of.is_some()
            || observation.canonical_receipts.is_some()
            || observation.pending_receipts.is_some()
            || observation.events.is_some()
            || observation.unresolved_jobs.is_some()
            || observation.running.is_some()
            || observation.stalled.is_some()
            || observation.coverage_complete.is_some()
            || observation.origin_admitted.is_some())
        .then_some(observation)
    }

    fn safe_fields(&self) -> Value {
        json!({
            "as_of": self.as_of,
            "canonical_receipts": self.canonical_receipts,
            "pending_receipts": self.pending_receipts,
            "events": self.events,
            "unresolved_jobs": self.unresolved_jobs,
            "running": self.running,
            "stalled": self.stalled,
            "coverage_complete": self.coverage_complete,
            "origin_admitted": self.origin_admitted,
        })
    }
}

#[derive(Clone, Copy, Default)]
enum KeeperStdoutState {
    #[default]
    Running,
    Eof,
    IoError,
    FrameBound,
}

#[derive(Clone, Default)]
struct KeeperStdoutObservation {
    frames_drained: u64,
    valid_tick_count: u64,
    last_tick: Option<KeeperTickObservation>,
    state: KeeperStdoutState,
    raw_os_error: Option<i32>,
}

impl KeeperStdoutObservation {
    fn safe_snapshot(&self, now: Instant) -> Value {
        let state = match self.state {
            KeeperStdoutState::Running => "running",
            KeeperStdoutState::Eof => "eof",
            KeeperStdoutState::IoError => "io_error",
            KeeperStdoutState::FrameBound => "frame_bound",
        };
        json!({
            "frames_drained": self.frames_drained,
            "valid_tick_count": self.valid_tick_count,
            "reader_state": state,
            "raw_os_error": self.raw_os_error,
            "last_tick": self.last_tick.as_ref().map(KeeperTickObservation::safe_fields),
            "last_tick_age_us": self.last_tick.and_then(|tick| now.checked_duration_since(tick.observed_at)).map(duration_us),
        })
    }
}

fn drain_keeper_stdout(
    mut output: impl BufRead,
    send: SyncSender<Result<Value>>,
    observation: &Mutex<KeeperStdoutObservation>,
    mut now: impl FnMut() -> Instant,
) {
    let mut first = true;
    loop {
        let mut bytes = Vec::new();
        match (&mut output).take(65_537).read_until(b'\n', &mut bytes) {
            Ok(0) => {
                if let Ok(mut observation) = observation.lock() {
                    observation.state = KeeperStdoutState::Eof;
                }
                return;
            }
            Err(error) => {
                if let Ok(mut observation) = observation.lock() {
                    observation.state = KeeperStdoutState::IoError;
                    observation.raw_os_error = error.raw_os_error();
                }
                return;
            }
            Ok(_) if bytes.len() <= 65_536 && bytes.last() == Some(&b'\n') => {
                let tick = if first {
                    None
                } else {
                    KeeperTickObservation::from_frame(&bytes, now())
                };
                if let Ok(mut observation) = observation.lock() {
                    observation.frames_drained = observation.frames_drained.saturating_add(1);
                    if let Some(tick) = tick {
                        observation.valid_tick_count =
                            observation.valid_tick_count.saturating_add(1);
                        observation.last_tick = Some(tick);
                    }
                }
                if first {
                    first = false;
                    if send
                        .send(
                            serde_json::from_slice::<Value>(&bytes)
                                .map_err(|_| "keeper_ready_json"),
                        )
                        .is_err()
                    {
                        return;
                    }
                }
                // Drain every bounded frame even when diagnostic JSON is malformed.
            }
            _ => {
                if let Ok(mut observation) = observation.lock() {
                    observation.state = KeeperStdoutState::FrameBound;
                }
                let _ = send.send(Err("keeper_health_frame"));
                return;
            }
        }
    }
}

fn terminal_http_diagnostic(
    result: &Result<Value>,
    mut metadata: Value,
    enabled: bool,
    observation: &Mutex<KeeperStdoutObservation>,
    tick_count_at_read_start: Option<u64>,
    now: Instant,
) -> Option<Value> {
    if result.is_ok() || !enabled {
        return None;
    }
    let snapshot = observation.lock().ok()?.clone();
    metadata["tick_count_at_read_start"] = json!(tick_count_at_read_start);
    metadata["tick_count_at_failure"] = json!(snapshot.valid_tick_count);
    metadata["keeper_stdout"] = snapshot.safe_snapshot(now);
    Some(metadata)
}

#[cfg(test)]
mod http_tick_diagnostic_tests {
    use super::*;
    use std::{cell::Cell, io};

    struct FailedObservationRead<'a> {
        elapsed: &'a Cell<Duration>,
        timeout: Option<Duration>,
    }

    impl HttpResponseRead for FailedObservationRead<'_> {
        fn set_response_timeout(&mut self, timeout: Duration) -> io::Result<()> {
            self.timeout = Some(timeout);
            Ok(())
        }
    }

    impl Read for FailedObservationRead<'_> {
        fn read(&mut self, _output: &mut [u8]) -> io::Result<usize> {
            self.elapsed.set(Duration::from_millis(59_500));
            Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "synthetic-private-error-marker",
            ))
        }
    }

    #[test]
    fn failed_read_reports_absolute_observation_progress() {
        let elapsed = Cell::new(Duration::from_secs(47));
        let mut reader = FailedObservationRead {
            elapsed: &elapsed,
            timeout: None,
        };
        let (result, metadata) = read_http_response_with_budget_diagnostic(
            &mut reader,
            "/health?private=synthetic-private-route-marker",
            415,
            HTTP_OBSERVATION_HORIZON,
            || elapsed.get(),
        );

        assert_eq!(result, Err("api_response"));
        assert_eq!(reader.timeout, Some(Duration::from_secs(13)));
        assert_eq!(metadata["read_bytes"], 0);
        assert_eq!(metadata["io_error_kind"], "WouldBlock");
        assert_eq!(metadata["observation_elapsed_us"], 59_500_000);
        assert_eq!(metadata["remaining_at_read_start_us"], 13_000_000);
        assert!(!metadata.to_string().contains("synthetic-private"));
    }

    fn drain_frames(
        bytes: &mut io::Cursor<Vec<u8>>,
        at: Instant,
    ) -> (KeeperStdoutObservation, Vec<Result<Value>>) {
        let observation = Mutex::new(KeeperStdoutObservation::default());
        let (send, receive) = mpsc::sync_channel(2);
        drain_keeper_stdout(bytes, send, &observation, || at);
        let messages = receive.try_iter().collect();
        (observation.into_inner().unwrap(), messages)
    }

    #[test]
    fn bounded_frames_keep_only_last_sanitized_tick() {
        let mut bytes = b"{\"kind\":\"indexer_api_ready\"}\n".to_vec();
        for number in 1..=2048 {
            writeln!(
                &mut bytes,
                "{{\"as_of\":\"{number}\",\"canonical_receipts\":{number},\"running\":true}}"
            )
            .unwrap();
        }
        let length = bytes.len();
        let mut reader = io::Cursor::new(bytes);
        let (observation, messages) = drain_frames(&mut reader, Instant::now());
        assert_eq!(reader.position(), length as u64);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].as_ref().unwrap()["kind"], "indexer_api_ready");
        let snapshot = observation.safe_snapshot(Instant::now());
        assert_eq!(snapshot["frames_drained"], 2049);
        assert_eq!(snapshot["valid_tick_count"], 2048);
        assert_eq!(snapshot["reader_state"], "eof");
        assert_eq!(snapshot["last_tick"]["as_of"], 2048);
        assert_eq!(snapshot["last_tick"]["canonical_receipts"], 2048);
        assert_eq!(snapshot["last_tick"].as_object().unwrap().len(), 9);
    }

    struct AlwaysIoError;
    impl Read for AlwaysIoError {
        fn read(&mut self, _bytes: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::from_raw_os_error(5))
        }
    }

    #[test]
    fn terminal_reader_states_preserve_last_tick() {
        let prefix = b"{\"kind\":\"indexer_api_ready\"}\n{\"as_of\":\"17\",\"events\":23}\n";
        for (suffix, expected) in [
            (Vec::new(), "eof"),
            (vec![b'x'; 65_537], "frame_bound"),
            (b"unterminated".to_vec(), "frame_bound"),
        ] {
            let mut bytes = prefix.to_vec();
            bytes.extend(suffix);
            let (observation, messages) = drain_frames(&mut io::Cursor::new(bytes), Instant::now());
            let snapshot = observation.safe_snapshot(Instant::now());
            assert_eq!(snapshot["reader_state"], expected);
            assert_eq!(snapshot["last_tick"]["as_of"], 17);
            assert_eq!(snapshot["last_tick"]["events"], 23);
            assert_eq!(snapshot["valid_tick_count"], 1);
            assert!(snapshot["raw_os_error"].is_null());
            if expected == "frame_bound" {
                assert_eq!(messages.last().unwrap(), &Err("keeper_health_frame"));
            }
        }
        let observation = Mutex::new(KeeperStdoutObservation::default());
        let (send, receive) = mpsc::sync_channel(2);
        let mut reader = BufReader::new(io::Cursor::new(prefix).chain(AlwaysIoError));
        drain_keeper_stdout(&mut reader, send, &observation, Instant::now);
        assert_eq!(receive.try_iter().count(), 1);
        let snapshot = observation.lock().unwrap().safe_snapshot(Instant::now());
        assert_eq!(snapshot["reader_state"], "io_error");
        assert_eq!(snapshot["raw_os_error"], 5);
        assert_eq!(snapshot["last_tick"]["as_of"], 17);
    }

    #[test]
    fn untrusted_tick_fields_are_not_retained() {
        let bytes = b"{\"kind\":\"indexer_api_ready\"}\n{\"as_of\":\"29\",\"canonical_receipts\":4,\"pending_receipts\":-1,\"events\":\"synthetic-private-marker\",\"unresolved_jobs\":0,\"running\":true,\"stalled\":\"synthetic-private-marker\",\"coverage\":{\"complete\":false,\"origin_admitted\":true,\"reason\":\"synthetic-private-marker\"},\"wallet\":\"synthetic-private-marker\",\"receipt\":\"synthetic-private-marker\",\"amount\":\"synthetic-private-marker\",\"unknown\":{\"private\":\"synthetic-private-marker\"}}\n".to_vec();
        let (observation, _) = drain_frames(&mut io::Cursor::new(bytes), Instant::now());
        let snapshot = observation.safe_snapshot(Instant::now());
        assert_eq!(
            snapshot["last_tick"],
            json!({"as_of":29,"canonical_receipts":4,"pending_receipts":null,"events":null,"unresolved_jobs":0,"running":true,"stalled":null,"coverage_complete":false,"origin_admitted":true})
        );
        assert!(!snapshot.to_string().contains("synthetic-private"));
        assert!(snapshot["last_tick"].get("coverage").is_none());
        assert!(snapshot["last_tick"].get("wallet").is_none());
        assert!(snapshot["last_tick"].get("receipt").is_none());
        assert!(snapshot["last_tick"].get("amount").is_none());
        assert!(snapshot["last_tick"].get("unknown").is_none());
    }

    #[test]
    fn malformed_diagnostic_frames_preserve_drain_policy() {
        let bytes = b"{\"kind\":\"indexer_api_ready\"}\n{malformed synthetic-private-marker\n{\"unknown\":\"synthetic-private-marker\"}\n{\"as_of\":\"31\",\"events\":2}\n".to_vec();
        let length = bytes.len();
        let mut reader = io::Cursor::new(bytes);
        let (observation, messages) = drain_frames(&mut reader, Instant::now());
        assert_eq!(reader.position(), length as u64);
        assert_eq!(messages.len(), 1);
        let snapshot = observation.safe_snapshot(Instant::now());
        assert_eq!(snapshot["frames_drained"], 4);
        assert_eq!(snapshot["valid_tick_count"], 1);
        assert_eq!(snapshot["last_tick"]["as_of"], 31);
        assert_eq!(snapshot["reader_state"], "eof");
        assert!(!snapshot.to_string().contains("synthetic-private"));
    }

    #[test]
    fn snapshot_age_uses_monotonic_observation_without_deadline_renewal() {
        let at = Instant::now();
        let bytes = b"{\"kind\":\"indexer_api_ready\"}\n{\"as_of\":\"31\",\"events\":2}\n".to_vec();
        let (observation, _) = drain_frames(&mut io::Cursor::new(bytes), at);
        let observation = Mutex::new(observation);
        let elapsed = Cell::new(Duration::from_secs(47));
        let mut reader = FailedObservationRead {
            elapsed: &elapsed,
            timeout: None,
        };
        let (result, metadata) = read_http_response_with_budget_diagnostic(
            &mut reader,
            "/health",
            415,
            HTTP_OBSERVATION_HORIZON,
            || elapsed.get(),
        );
        let output = terminal_http_diagnostic(
            &result,
            metadata,
            true,
            &observation,
            Some(0),
            at + Duration::from_secs(9),
        )
        .unwrap();
        assert_eq!(reader.timeout, Some(Duration::from_secs(13)));
        assert_eq!(output["observation_elapsed_us"], 59_500_000);
        assert_eq!(output["remaining_at_read_start_us"], 13_000_000);
        assert_eq!(output["tick_count_at_read_start"], 0);
        assert_eq!(output["tick_count_at_failure"], 1);
        assert_eq!(output["keeper_stdout"]["last_tick_age_us"], 9_000_000);
        assert!(output["keeper_stdout"].get("observed_at").is_none());
        assert!(output["keeper_stdout"]["last_tick"]
            .get("observed_at")
            .is_none());
    }

    #[test]
    fn success_and_disabled_diagnostics_emit_no_terminal_entry() {
        let observation = Mutex::new(KeeperStdoutObservation::default());
        let bytes = b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{\"ok\":true}";
        let (result, metadata) = read_http_response(io::Cursor::new(bytes), "/health", 1);
        assert_eq!(result.as_ref().unwrap(), &json!({"ok":true}));
        assert!(terminal_http_diagnostic(
            &result,
            metadata,
            true,
            &observation,
            Some(0),
            Instant::now()
        )
        .is_none());
        let elapsed = Cell::new(Duration::from_secs(47));
        let mut reader = FailedObservationRead {
            elapsed: &elapsed,
            timeout: None,
        };
        let (result, metadata) = read_http_response_with_budget_diagnostic(
            &mut reader,
            "/health",
            2,
            HTTP_OBSERVATION_HORIZON,
            || elapsed.get(),
        );
        assert_eq!(result, Err("api_response"));
        assert!(terminal_http_diagnostic(
            &result,
            metadata,
            false,
            &observation,
            Some(0),
            Instant::now()
        )
        .is_none());
    }
}

#[derive(Clone, Copy)]
enum AwaitSlotOperation {
    Buy,
    RollbackProbe,
    Readback,
    SettlePosition,
    ClaimReferral,
}

struct AwaitSlotTarget {
    slot: u64,
    operation: AwaitSlotOperation,
    scenario_index: Option<usize>,
    wallet_index: Option<usize>,
    repeat: Option<usize>,
    signature: Option<[u8; 64]>,
}

fn finish_await_slot_observation(
    result: Result<Value>,
    metadata: Option<Value>,
    target: &AwaitSlotTarget,
    enabled: bool,
    mut elapsed: impl FnMut() -> Duration,
    probe: impl FnOnce(
        &[u8; 32],
        flashpoint_keeper::rpc::SignaturePageConfig,
        &Commitment,
    )
        -> std::result::Result<Vec<flashpoint_keeper::rpc::AddressSignature>, RpcError>,
    mut emit: impl FnMut(Value),
) -> Result<Value> {
    if result.is_ok() || !enabled {
        return result;
    }
    // The caller freezes HTTP/tick metadata before this read-only aftermath.
    let mut metadata =
        metadata.unwrap_or_else(|| json!({"http_observation_source":"no_http_read"}));
    let operation = match target.operation {
        AwaitSlotOperation::Buy => "buy",
        AwaitSlotOperation::RollbackProbe => "rollback_probe",
        AwaitSlotOperation::Readback => "readback",
        AwaitSlotOperation::SettlePosition => "settle_position",
        AwaitSlotOperation::ClaimReferral => "claim_referral",
    };
    metadata["await_target"] = json!({
        "slot":target.slot,"operation":operation,"scenario_index":target.scenario_index,
        "wallet_index":target.wallet_index,"repeat":target.repeat,
        "signature_sha256":target.signature.as_ref().map(|signature| sha(signature)),
    });
    let mut page = json!({
        "label":"after_failure_read_only_rpc","method":"getSignaturesForAddress",
        "program_sha256":sha(&ID.to_bytes()),"commitment":"finalized",
        "before":null,"until":null,"limit":100,"min_context_slot":target.slot,
        "rows":[],"count":0,"first_slot":null,"last_slot":null,
        "capped_at_100":false,"error_category":null,
    });
    let query_start = elapsed();
    let reply = probe(
        &ID.to_bytes(),
        flashpoint_keeper::rpc::SignaturePageConfig {
            before: None,
            until: None,
            min_context_slot: target.slot,
            limit: 100,
        },
        &Commitment::Finalized,
    );
    page["elapsed_us"] = json!(elapsed().checked_sub(query_start).map(duration_us));
    match reply {
        Ok(rows) => {
            let row_bound = rows.len() > 100;
            let capped = rows.len() >= 100;
            let safe_rows: Vec<_> = rows
                .iter()
                .take(100)
                .map(|row| bounded_rpc_row(&row.signature, row.slot, row.err.is_some()))
                .collect();
            page["count"] = json!(safe_rows.len());
            page["first_slot"] = safe_rows
                .first()
                .map(|row| row["slot"].clone())
                .unwrap_or(Value::Null);
            page["last_slot"] = safe_rows
                .last()
                .map(|row| row["slot"].clone())
                .unwrap_or(Value::Null);
            page["rows"] = json!(safe_rows);
            page["capped_at_100"] = json!(capped);
            if row_bound {
                page["error_category"] = json!("row_bound");
            }
        }
        Err(error) => {
            page["error_category"] = json!(match error {
                RpcError::InvalidEndpoint => "invalid_endpoint",
                RpcError::InvalidLimits => "invalid_limits",
                RpcError::InvalidInput => "invalid_input",
                RpcError::Timeout => "timeout",
                RpcError::Io => "io",
                RpcError::HttpStatus(_) => "http_status",
                RpcError::HttpFraming => "http_framing",
                RpcError::LimitExceeded => "limit_exceeded",
                RpcError::InvalidJson => "invalid_json",
                RpcError::InvalidResponse => "invalid_response",
                RpcError::StaleContext => "stale_context",
                RpcError::Remote(_) => "remote",
            });
        }
    }
    metadata["after_failure_rpc"] = page;
    emit(metadata);
    result
}

fn bounded_rpc_row(signature: &[u8; 64], slot: u64, error_present: bool) -> Value {
    json!({"signature_sha256":sha(signature),"slot":slot,"error_present":error_present})
}

fn emit_terminal_http_diagnostic(metadata: Value) {
    eprintln!("FP004_HTTP_READ {metadata}");
}

#[cfg(test)]
mod await_target_rpc_diagnostic_tests {
    use super::*;
    use std::cell::Cell;

    fn buy_target() -> AwaitSlotTarget {
        AwaitSlotTarget {
            slot: 4613,
            operation: AwaitSlotOperation::Buy,
            scenario_index: Some(4),
            wallet_index: Some(2),
            repeat: Some(1),
            signature: Some([7; 64]),
        }
    }

    fn frozen_http() -> Value {
        json!({"route":"health","request_ordinal":511,"bytes_read":0,
            "observation_elapsed_us":60001663,"remaining_at_read_start_us":2904076,
            "tick_count_at_read_start":118,"tick_count_at_failure":118,
            "keeper_stdout":{"last_tick_age_us":3915560,"last_tick":{"as_of":4584}}})
    }

    // Missing binding must fail through the same finalizer used by await_slot.
    #[test]
    fn failed_await_binds_exact_target_and_hashes_original_signature() {
        let mut emitted = Vec::new();
        let result = finish_await_slot_observation(
            Err("api_response"),
            Some(frozen_http()),
            &buy_target(),
            true,
            || Duration::from_secs(60),
            |_, _, _| Ok(Vec::new()),
            |entry| emitted.push(entry),
        );
        assert_eq!(result, Err("api_response"));
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0]["await_target"]["slot"], 4613);
        assert_eq!(emitted[0]["await_target"]["operation"], "buy");
        assert_eq!(emitted[0]["await_target"]["scenario_index"], 4);
        assert_eq!(emitted[0]["await_target"]["wallet_index"], 2);
        assert_eq!(emitted[0]["await_target"]["repeat"], 1);
        assert_eq!(
            emitted[0]["await_target"]["signature_sha256"],
            "6cfeeb3aa25d3f411dae5eec17d7369ca7153e72dcf54bcf4c3daec0f5b21fc7"
        );
        assert!(emitted[0]["await_target"].get("signature").is_none());
    }

    // Readback context has no receipt signature and must not invent one.
    #[test]
    fn readback_target_has_null_signature_and_bounded_context() {
        let target = AwaitSlotTarget {
            slot: 4801,
            operation: AwaitSlotOperation::Readback,
            scenario_index: Some(5),
            wallet_index: Some(0),
            repeat: None,
            signature: None,
        };
        let mut emitted = Vec::new();
        let result = finish_await_slot_observation(
            Err("ongoing_ingestion_timeout"),
            Some(frozen_http()),
            &target,
            true,
            || Duration::from_secs(60),
            |_, _, _| Ok(Vec::new()),
            |entry| emitted.push(entry),
        );
        assert_eq!(result, Err("ongoing_ingestion_timeout"));
        assert_eq!(emitted[0]["await_target"]["operation"], "readback");
        assert_eq!(emitted[0]["await_target"]["slot"], 4801);
        assert!(emitted[0]["await_target"]["signature_sha256"].is_null());
        assert!(emitted[0]["await_target"]["repeat"].is_null());
    }

    // Wrong commitment, cursor, address, minimum or retry changes this result.
    #[test]
    fn failure_requests_one_exact_finalized_program_page() {
        let calls = Cell::new(0);
        let mut emitted = Vec::new();
        finish_await_slot_observation(
            Err("api_response"),
            Some(frozen_http()),
            &buy_target(),
            true,
            || Duration::from_secs(60),
            |address, config, commitment| {
                calls.set(calls.get() + 1);
                assert_eq!(*address, ID.to_bytes());
                assert_eq!(config.before, None);
                assert_eq!(config.until, None);
                assert_eq!(config.min_context_slot, 4613);
                assert_eq!(config.limit, 100);
                assert_eq!(*commitment, Commitment::Finalized);
                Ok(Vec::new())
            },
            |entry| emitted.push(entry),
        )
        .unwrap_err();
        assert_eq!(calls.get(), 1);
        let page = &emitted[0]["after_failure_rpc"];
        assert_eq!(page["label"], "after_failure_read_only_rpc");
        assert_eq!(page["method"], "getSignaturesForAddress");
        assert_eq!(page["commitment"], "finalized");
        assert_eq!(page["limit"], 100);
        assert_eq!(page["min_context_slot"], 4613);
        assert!(page["before"].is_null() && page["until"].is_null());
        assert_eq!(page["count"], 0);
        assert_eq!(page["rows"], json!([]));
    }

    // Success or a disabled flag must not perform the diagnostic exchange.
    #[test]
    fn success_and_disabled_flag_have_no_probe_or_terminal_output() {
        for (result, enabled) in [
            (Ok(json!({"as_of":"4613"})), true),
            (Err("api_response"), false),
        ] {
            let expected = result.clone();
            assert_eq!(
                finish_await_slot_observation(
                    result,
                    Some(frozen_http()),
                    &buy_target(),
                    enabled,
                    || panic!("diagnostic clock called"),
                    |_, _, _| panic!("diagnostic RPC called"),
                    |_| panic!("terminal entry emitted")
                ),
                expected
            );
        }
    }

    // Probe failure can only annotate; it must never replace acceptance failure.
    #[test]
    fn rpc_error_is_bounded_and_preserves_original_acceptance_error() {
        for (error, category) in [
            (RpcError::Timeout, "timeout"),
            (RpcError::Remote(-32099), "remote"),
            (RpcError::InvalidResponse, "invalid_response"),
        ] {
            let mut emitted = Vec::new();
            let result = finish_await_slot_observation(
                Err("api_response"),
                Some(frozen_http()),
                &buy_target(),
                true,
                || Duration::from_secs(60),
                |_, _, _| Err(error),
                |entry| emitted.push(entry),
            );
            assert_eq!(result, Err("api_response"));
            assert_eq!(emitted.len(), 1);
            assert_eq!(emitted[0]["after_failure_rpc"]["error_category"], category);
            assert!(!emitted[0].to_string().contains("32099"));
            assert!(emitted[0]["after_failure_rpc"].get("error").is_none());
        }
    }

    // An oversized fake page cannot make output unbounded or expose wire fields.
    #[test]
    fn page_rows_are_capped_and_contain_only_hash_slot_and_error_presence() {
        for error_present in [false, true] {
            let safe = bounded_rpc_row(&[0; 64], 5000, error_present);
            assert_eq!(safe["error_present"], error_present);
            assert_eq!(safe.as_object().unwrap().len(), 3);
            assert_eq!(safe["slot"], 5000);
        }
        let rows: Vec<_> = (0..102)
            .map(|index| flashpoint_keeper::rpc::AddressSignature {
                signature: [index as u8; 64],
                slot: 5000 - index,
                err: None,
                block_time: Some(-123456789),
                confirmation_status: Some(Commitment::Finalized),
            })
            .collect();
        let raw_signature = bs58::encode([1; 64]).into_string();
        let mut emitted = Vec::new();
        finish_await_slot_observation(
            Err("api_response"),
            Some(frozen_http()),
            &buy_target(),
            true,
            || Duration::from_secs(60),
            |_, _, _| Ok(rows),
            |entry| emitted.push(entry),
        )
        .unwrap_err();
        let page = &emitted[0]["after_failure_rpc"];
        let rows = page["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 100);
        assert_eq!(page["count"], 100);
        assert_eq!(page["capped_at_100"], true);
        assert_eq!(page["first_slot"], 5000);
        assert_eq!(page["last_slot"], 4901);
        assert_eq!(page["error_category"], "row_bound");
        assert_eq!(
            rows[0]["signature_sha256"],
            "f5a5fd42d16a20302798ef6ed309979b43003d2320d9f0e8ea9831a92759fb4b"
        );
        for row in rows {
            assert_eq!(row.as_object().unwrap().len(), 3);
            assert_eq!(row["signature_sha256"].as_str().unwrap().len(), 64);
            assert_eq!(row["error_present"], false);
        }
        let output = emitted[0].to_string();
        assert!(!output.contains(&raw_signature));
        assert!(!output.contains("block_time") && !output.contains("confirmation_status"));
        assert!(!output.contains("123456789") && !output.contains(&ID.to_string()));
    }

    // Probe latency must not rewrite the already frozen HTTP/tick failure clock.
    #[test]
    fn query_latency_preserves_frozen_http_metadata_and_original_error() {
        for source in [Some("last_successful_read"), None] {
            let elapsed = Cell::new(Duration::from_micros(60_001_663));
            let mut emitted = Vec::new();
            let metadata = source.map(|source| {
                let mut metadata = frozen_http();
                metadata["http_observation_source"] = json!(source);
                metadata
            });
            let result = finish_await_slot_observation(
                Err("api_response"),
                metadata,
                &buy_target(),
                true,
                || elapsed.get(),
                |_, _, _| {
                    elapsed.set(Duration::from_micros(63_001_663));
                    Ok(Vec::new())
                },
                |entry| emitted.push(entry),
            );
            assert_eq!(result, Err("api_response"));
            assert_eq!(emitted.len(), 1);
            assert_eq!(emitted[0]["await_target"]["slot"], 4613);
            if source.is_some() {
                assert_eq!(
                    emitted[0]["http_observation_source"],
                    "last_successful_read"
                );
                assert_eq!(emitted[0]["observation_elapsed_us"], 60001663);
                assert_eq!(emitted[0]["remaining_at_read_start_us"], 2904076);
                assert_eq!(emitted[0]["keeper_stdout"]["last_tick_age_us"], 3915560);
                assert_eq!(emitted[0]["tick_count_at_failure"], 118);
            } else {
                assert_eq!(emitted[0]["http_observation_source"], "no_http_read");
                assert!(emitted[0].get("observation_elapsed_us").is_none());
                assert!(emitted[0].get("keeper_stdout").is_none());
            }
            assert_eq!(emitted[0]["after_failure_rpc"]["elapsed_us"], 3000000);
            assert!(observation_remaining(HTTP_OBSERVATION_HORIZON, elapsed.get()).is_err());
        }
    }

    // Finalization emits once and leaves the public ordinary reader schema intact.
    #[test]
    fn one_terminal_emit_keeps_ordinary_reader_thirteen_key_contract() {
        let (result, ordinary) =
            read_http_response(std::io::Cursor::new(Vec::<u8>::new()), "/health", 511);
        assert_eq!(result, Err("api_frame"));
        assert_eq!(ordinary.as_object().unwrap().len(), 13);
        assert!(ordinary.get("await_target").is_none());
        assert!(ordinary.get("after_failure_rpc").is_none());
        let calls = Cell::new(0);
        let mut emitted = Vec::new();
        let returned = finish_await_slot_observation(
            result,
            Some(ordinary.clone()),
            &buy_target(),
            true,
            || Duration::from_secs(60),
            |_, _, _| {
                calls.set(calls.get() + 1);
                Ok(Vec::new())
            },
            |entry| emitted.push(entry),
        );
        assert_eq!(returned, Err("api_frame"));
        assert_eq!(calls.get(), 1);
        assert_eq!(emitted.len(), 1);
        for (key, value) in ordinary.as_object().unwrap() {
            assert_eq!(emitted[0].get(key), Some(value));
        }
        assert_eq!(ordinary.as_object().unwrap().len(), 13);
    }
}

struct KeeperChild {
    child: Child,
    input: Option<ChildStdin>,
    address: SocketAddr,
    request_ordinal: u64,
    stdout_observation: Arc<Mutex<KeeperStdoutObservation>>,
}
impl KeeperChild {
    fn start(fixture: &MoneyFixture, db: &Path, manifest: &Path) -> Result<Self> {
        let mut child = Command::new(binary("FP004_KEEPER_BIN")?)
            .args(["index", "serve", "--rpc-url"])
            .arg(text(&fixture.ready, "rpc")?)
            .arg("--db")
            .arg(db)
            .arg("--origin-manifest")
            .arg(manifest)
            .args(["--bind", "127.0.0.1:0", "--poll-ms", "1000"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|_| "keeper_spawn")?;
        let input = child.stdin.take().ok_or("keeper_stdin")?;
        let output = BufReader::new(child.stdout.take().ok_or("keeper_stdout")?);
        let (send, receive) = mpsc::sync_channel(1);
        let stdout_observation = Arc::new(Mutex::new(KeeperStdoutObservation::default()));
        let reader_observation = Arc::clone(&stdout_observation);
        thread::spawn(move || {
            drain_keeper_stdout(output, send, &reader_observation, Instant::now);
        });
        let ready = receive
            .recv_timeout(Duration::from_secs(30))
            .map_err(|_| "keeper_ready_timeout")??;
        if ready["kind"] != "indexer_api_ready" {
            return Err("production_serve_contract");
        }
        let address: SocketAddr = text(&ready, "address")?
            .parse()
            .map_err(|_| "keeper_address")?;
        if !address.ip().is_loopback() || address.port() == 0 {
            return Err("keeper_literal_address");
        }
        Ok(Self {
            child,
            input: Some(input),
            address,
            request_ordinal: 0,
            stdout_observation,
        })
    }
    fn get(&mut self, path: &str) -> Result<Value> {
        self.get_with_observation(path, Instant::now())
    }
    fn get_with_observation(&mut self, path: &str, start: Instant) -> Result<Value> {
        let (result, metadata) = self.get_with_observation_metadata(path, start);
        let enabled = http_diagnostics_enabled();
        if let Some((metadata, tick_count_at_read_start)) = metadata {
            if let Some(metadata) = terminal_http_diagnostic(
                &result,
                metadata,
                enabled,
                &self.stdout_observation,
                tick_count_at_read_start,
                Instant::now(),
            ) {
                emit_terminal_http_diagnostic(metadata);
            }
        }
        result
    }
    fn get_with_observation_metadata(
        &mut self,
        path: &str,
        start: Instant,
    ) -> (Result<Value>, Option<(Value, Option<u64>)>) {
        let captured = (|| -> Result<(Result<Value>, Option<(Value, Option<u64>)>)> {
            if self.child.try_wait().map_err(|_| "keeper_wait")?.is_some() {
                return Err("keeper_not_running");
            }
            self.request_ordinal = self
                .request_ordinal
                .checked_add(1)
                .ok_or("api_request_ordinal")?;
            let remaining = observation_remaining(HTTP_OBSERVATION_HORIZON, start.elapsed())
                .map_err(|_| "api_response")?;
            let mut stream =
                TcpStream::connect_timeout(&self.address, Duration::from_secs(2).min(remaining))
                    .map_err(|_| "api_connect")?;
            let remaining = observation_remaining(HTTP_OBSERVATION_HORIZON, start.elapsed())
                .map_err(|_| "api_response")?;
            stream
                .set_read_timeout(Some(remaining))
                .map_err(|_| "api_timeout")?;
            stream
                .set_write_timeout(Some(Duration::from_secs(2).min(remaining)))
                .map_err(|_| "api_timeout")?;
            write!(
                stream,
                "GET {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
                self.address
            )
            .map_err(|_| "api_request")?;
            let tick_count_at_read_start = self
                .stdout_observation
                .lock()
                .ok()
                .map(|observation| observation.valid_tick_count);
            let (result, metadata) = read_http_response_with_budget_diagnostic(
                &mut stream,
                path,
                self.request_ordinal,
                HTTP_OBSERVATION_HORIZON,
                || start.elapsed(),
            );
            Ok((result, Some((metadata, tick_count_at_read_start))))
        })();
        captured.unwrap_or_else(|error| (Err(error), None))
    }
    fn await_slot(&mut self, target: AwaitSlotTarget, rpc: &LoopbackRpc) -> Result<Value> {
        let start = Instant::now();
        let mut last_read = None;
        let result = (|| loop {
            observation_remaining(HTTP_OBSERVATION_HORIZON, start.elapsed())
                .map_err(|_| "ongoing_ingestion_timeout")?;
            let (result, metadata) = self.get_with_observation_metadata("/health", start);
            if let Some((metadata, tick_count)) = metadata {
                last_read = Some((metadata, tick_count, result.is_ok()));
            }
            let health = result?;
            if decimal(&health["as_of"])? >= target.slot {
                return Ok(health);
            }
            let remaining = observation_remaining(HTTP_OBSERVATION_HORIZON, start.elapsed())
                .map_err(|_| "ongoing_ingestion_timeout")?;
            thread::sleep(Duration::from_millis(100).min(remaining));
        })();
        let enabled = http_diagnostics_enabled();
        let terminal_metadata = if result.is_err() && enabled {
            last_read.map(|(metadata, tick_count, successful)| {
                // Preserve the last successful read for an outer timeout/early error.
                // Freeze the original HTTP and reader observation before any RPC.
                let mut frozen = terminal_http_diagnostic(
                    &result,
                    metadata.clone(),
                    true,
                    &self.stdout_observation,
                    tick_count,
                    Instant::now(),
                )
                .unwrap_or_else(|| {
                    let mut metadata = metadata;
                    metadata["stdout_observation_unavailable"] = json!(true);
                    metadata
                });
                frozen["http_observation_source"] = json!(if successful {
                    "last_successful_read"
                } else {
                    "failed_http_read"
                });
                frozen
            })
        } else {
            None
        };
        finish_await_slot_observation(
            result,
            terminal_metadata,
            &target,
            enabled,
            || start.elapsed(),
            |address, config, commitment| {
                rpc.signatures_for_address_at(address, config, commitment)
            },
            emit_terminal_http_diagnostic,
        )
    }
    fn await_canonical_count(&mut self, minimum: u64) -> Result<Value> {
        let start = Instant::now();
        loop {
            observation_remaining(HTTP_OBSERVATION_HORIZON, start.elapsed())
                .map_err(|_| "ongoing_receipt_timeout")?;
            let health = self.get_with_observation("/health", start)?;
            if health["canonical_receipts"]
                .as_u64()
                .ok_or("health_count")?
                >= minimum
                && health["unresolved_jobs"].as_u64() == Some(0)
            {
                return Ok(health);
            }
            let remaining = observation_remaining(HTTP_OBSERVATION_HORIZON, start.elapsed())
                .map_err(|_| "ongoing_receipt_timeout")?;
            thread::sleep(Duration::from_millis(100).min(remaining));
        }
    }
    fn stop(&mut self) -> Result<()> {
        if let Some(mut input) = self.input.take() {
            input.write_all(b"stop\n").map_err(|_| "keeper_stop")?;
            input.flush().map_err(|_| "keeper_stop")?;
        }
        wait_exit(&mut self.child)
    }
}
impl Drop for KeeperChild {
    fn drop(&mut self) {
        if let Err(reason) = self.stop() {
            eprintln!(
                "FP004 keeper exit UNKNOWN pid={} reason={reason}",
                self.child.id()
            );
        }
    }
}
fn durable_snapshot(db: &Path) -> Result<IndexSnapshot> {
    // The old process has actually exited. Store acquires its ordinary writer
    // lease; the test never grants stale-PID ownership or applies index batches.
    Store::open(db)
        .map_err(|_| "native_store_open")?
        .index_snapshot()
        .map_err(|_| "native_index_snapshot")
}
pub fn rebuild_matches_original(
    db: &Path,
    expected: &IndexSnapshot,
    expected_accounting: &AccountingProjection,
) -> Result<()> {
    // The caller captured both expectations after the production child exited.
    // Rebuild only this original Store from its retained receipts; never ingest
    // a replacement corpus or manufacture a source/account/SPL witness.
    let binding = expected
        .binding
        .as_ref()
        .ok_or("rebuild_expected_binding")?;
    let mut store = Store::open(db).map_err(|_| "rebuild_original_store_open")?;
    store
        .rebuild_index(binding)
        .map_err(|_| "native_receipt_rebuild")?;
    let rebuilt = store.index_snapshot().map_err(|_| "rebuilt_snapshot")?;
    let rebuilt_accounting = store.index_accounting().map_err(|_| "rebuilt_accounting")?;
    if rebuilt != *expected
        || serde_json::to_vec(&rebuilt).map_err(|_| "rebuilt_snapshot_bytes")?
            != serde_json::to_vec(expected).map_err(|_| "expected_snapshot_bytes")?
        || rebuilt_accounting != *expected_accounting
    {
        return Err("event_rebuild_changed_original_accounts_or_money");
    }
    Ok(())
}
fn contains_original(snapshot: &IndexSnapshot, receipt: &DirectReceipt) -> bool {
    snapshot.canonical_receipts.iter().any(|row| {
        row.context.signature == receipt.signature
            && row.context.finalized
            && row.context.slot == receipt.slot
    })
}
pub fn run_unknown_origin_control(fixture: &mut MoneyFixture) -> Result<Value> {
    fixture.init()?;
    let scratch = Scratch::new()?;
    let db = scratch.0.join("index.sqlite");
    let manifest = scratch.unknown_manifest(&fixture.ready)?;
    let mut child = KeeperChild::start(fixture, &db, &manifest)?;
    let count = child.get("/health")?["canonical_receipts"]
        .as_u64()
        .ok_or("health_count")?;
    let receipt = fixture.direct(SCENARIOS[0], 0)?;
    // Unknown origin deliberately freezes the admitted watermark at zero.
    // Retained canonical receipts can still grow, without becoming money proof.
    let health = child.await_canonical_count(count.checked_add(1).ok_or("count_overflow")?)?;
    if health["coverage"]["complete"] != false || health["coverage"]["origin_admitted"] != false {
        return Err("unknown_origin_false_complete");
    }
    let wallet = fixture.ready["wallets"][0]["address"]
        .as_str()
        .ok_or("wallet")?;
    let page = child.get(&format!("/v1/wallets/{wallet}/portfolio?period=all-time"))?;
    if page["availability"] == "available" {
        return Err("unknown_origin_false_money");
    }
    for row in page["rows"].as_array().ok_or("financial_rows")? {
        for field in [
            "gross",
            "profit",
            "resolved_count",
            "void_refunded_volume",
            "buy_count",
            "winnings",
            "cashback",
            "entitlement",
            "paid",
            "claimable",
            "refund",
            "roi",
            "referral",
        ] {
            if !row[field].is_null() {
                return Err("unknown_origin_partial_money_or_zero");
            }
        }
    }
    child.stop()?;
    let before = durable_snapshot(&db)?;
    if !contains_original(&before, &receipt) {
        return Err("direct_without_session_not_ingested");
    }
    let cursor = before.cursor.clone();
    let mut resumed = KeeperChild::start(fixture, &db, &manifest)?;
    let second = fixture.direct(SCENARIOS[0], 0)?;
    resumed.await_canonical_count(
        before
            .canonical_count
            .checked_add(1)
            .ok_or("count_overflow")?,
    )?;
    resumed.stop()?;
    let after = durable_snapshot(&db)?;
    if !contains_original(&after, &receipt)
        || !contains_original(&after, &second)
        || after.cursor == cursor
        || after.binding != before.binding
    {
        return Err("actual_restart_prefix");
    }
    if serde_json::from_slice::<Value>(&after.coverage).map_err(|_| "coverage")?["complete"]
        != false
    {
        return Err("restart_unknown_origin_false_complete");
    }
    let sources = runtime_sources(fixture)?;
    let probes = json!({"snapshot_sha256":json_sha(&serde_json::to_value(&after).map_err(|_| "snapshot_digest")?)?,
        "cursor_sha256":sha(&after.cursor),"provider_pins":fixture.ready["pins"]});
    scratch.cleanup()?;
    fixture.finish()?;
    acceptance_case(
        "missing_origin_or_stream_stays_incomplete",
        json!({"direct_buys":2,"restarts":1}),
        sources,
        probes,
        true,
    )
}
pub fn run_disabled_runner_control(fixture: &mut MoneyFixture) -> Result<Value> {
    fixture.init()?;
    let scratch = Scratch::new()?;
    let db = scratch.0.join("index.sqlite");
    let manifest = scratch.unknown_manifest(&fixture.ready)?;
    let mut child = KeeperChild::start(fixture, &db, &manifest)?;
    let count = child.get("/health")?["canonical_receipts"]
        .as_u64()
        .ok_or("health_count")?;
    let first = fixture.direct(SCENARIOS[0], 0)?;
    child.await_canonical_count(count.checked_add(1).ok_or("count_overflow")?)?;
    child.stop()?;
    let before = durable_snapshot(&db)?;
    if !contains_original(&before, &first) {
        return Err("initial_direct_prefix_missing");
    }
    let external = fixture.direct(SCENARIOS[0], 0)?;
    let after = durable_snapshot(&db)?;
    if contains_original(&after, &external) || after != before {
        return Err("disabled_runner_false_green");
    }
    let mut resumed = KeeperChild::start(fixture, &db, &manifest)?;
    resumed.await_canonical_count(
        before
            .canonical_count
            .checked_add(1)
            .ok_or("count_overflow")?,
    )?;
    resumed.stop()?;
    let final_snapshot = durable_snapshot(&db)?;
    if !contains_original(&final_snapshot, &external) {
        return Err("resumed_runner_missing_direct");
    }
    let sources = runtime_sources(fixture)?;
    let probes = json!({"snapshot_sha256":json_sha(&serde_json::to_value(&final_snapshot).map_err(|_| "snapshot_digest")?)?,
        "disabled_snapshot_sha256":json_sha(&serde_json::to_value(&after).map_err(|_| "snapshot_digest")?)?,"provider_pins":fixture.ready["pins"]});
    scratch.cleanup()?;
    fixture.finish()?;
    acceptance_case(
        "disabled_runner_or_rebuild_only_is_red",
        json!({"direct_buys":2,"restarts":1}),
        sources,
        probes,
        true,
    )
}
pub fn administer_terminal_market(
    index: usize,
    scenario: &str,
    mut admin: impl FnMut(&str, &str) -> Result<()>,
) -> Result<()> {
    if index == 5 {
        admin(scenario, "pause")?;
        admin(scenario, "void")?;
    } else {
        admin(scenario, "pause")?;
        if index == 0 {
            admin(scenario, "admission_extend")?;
            admin(scenario, "resume")?;
            admin(scenario, "pause")?;
        }
        admin(scenario, "resolve")?;
        if index == 0 {
            admin(scenario, "treasury_withdraw")?;
        }
    }
    Ok(())
}

pub fn run_six_market_acceptance(fixture: &mut MoneyFixture) -> Result<Value> {
    let scratch = Scratch::new()?;
    // The sole producer exposes named public bytes before creating money state.
    // Native source/RPC admission must finish before money_init, never a late census.
    let manifest = scratch.controlled_manifest(fixture)?;
    let corpus = fixture.init()?;
    let db = scratch.0.join("index.sqlite");
    let mut child = KeeperChild::start(fixture, &db, &manifest)?;
    let mut originals = Vec::new();
    let mut rollback = None;
    for repeat in 0..2 {
        for (scenario_index, scenario) in SCENARIOS.into_iter().enumerate() {
            for wallet in 0..3 {
                let receipt = fixture.direct(scenario, wallet)?;
                if receipt.operation != "buy"
                    || token_balance(&receipt.before["accounts"]["buyerToken"])?
                        .checked_sub(token_balance(&receipt.after["accounts"]["buyerToken"])?)
                        != Some(100_000_000)
                {
                    return Err("independent_buy_spl");
                }
                child.await_slot(
                    AwaitSlotTarget {
                        slot: receipt.slot,
                        operation: AwaitSlotOperation::Buy,
                        scenario_index: Some(scenario_index),
                        wallet_index: Some(wallet),
                        repeat: Some(repeat),
                        signature: Some(receipt.signature),
                    },
                    &fixture.rpc,
                )?;
                if repeat == 0 && scenario == SCENARIOS[0] && wallet == 0 {
                    let failed = fixture.rollback_probe(&receipt)?;
                    child.await_slot(
                        AwaitSlotTarget {
                            slot: failed.slot,
                            operation: AwaitSlotOperation::RollbackProbe,
                            scenario_index: Some(scenario_index),
                            wallet_index: Some(wallet),
                            repeat: Some(repeat),
                            signature: Some(failed.signature),
                        },
                        &fixture.rpc,
                    )?;
                    rollback = Some(failed);
                }
                originals.push(receipt);
            }
        }
        child.stop()?;
        let snapshot = durable_snapshot(&db)?;
        if originals.iter().any(|r| !contains_original(&snapshot, r)) {
            return Err("direct_signature_prefix");
        }
        child = KeeperChild::start(fixture, &db, &manifest)?;
    }
    let mut unclaimed = Vec::new();
    let mut claim_refusals = Vec::new();
    let mut claim_resends = Vec::new();
    for (index, scenario) in SCENARIOS.into_iter().enumerate() {
        administer_terminal_market(index, scenario, |scenario, action| {
            fixture.admin(scenario, action)
        })?;
        for wallet in 0..3 {
            let before = fixture.readback(scenario, wallet, 1)?;
            child.await_slot(
                AwaitSlotTarget {
                    slot: decimal(&before["context_slot"])?,
                    operation: AwaitSlotOperation::Readback,
                    scenario_index: Some(index),
                    wallet_index: Some(wallet),
                    repeat: None,
                    signature: None,
                },
                &fixture.rpc,
            )?;
            let address = corpus["wallets"][wallet]["address"]
                .as_str()
                .ok_or("wallet")?;
            let page = child.get(&format!("/v1/wallets/{address}/portfolio?period=all-time"))?;
            if page["availability"] != "available" || page["coverage"]["complete"] != true {
                return Err("mandatory_financial_availability_not_met");
            }
            let market: state::Market = decode_account(&before["accounts"]["market"])?;
            let position: state::Position = decode_account(&before["accounts"]["position"])?;
            let winnings = if index == 5 {
                0
            } else {
                curve_math::claim_floor(
                    market.r_final,
                    position.shares[usize::from(market.winning_outcome)],
                    market.s_winner,
                )
                .map_err(|_| "native_entitlement")?
            };
            let expected = if index == 5 {
                position.gross_paid
            } else {
                winnings
                    .checked_add(position.cashback_accrued)
                    .ok_or("entitlement_overflow")?
            };
            let history = child.get(&format!(
                "/v1/history?period=match&source_id=7&fixture_id={}&limit=100",
                6000 + index
            ))?;
            let row = history["rows"]
                .as_array()
                .ok_or("history_rows")?
                .iter()
                .find(|row| row["wallet"] == address)
                .ok_or("native_position_history_row")?;
            let profit = if index == 5 {
                0
            } else {
                i128::from(expected) - i128::from(position.gross_paid)
            };
            if row["availability"] != "available"
                || row["gross"] != position.gross_paid.to_string()
                || row["profit"] != profit.to_string()
                || row["winnings"] != winnings.to_string()
                || (index == 5
                    && (row["refund"] != position.gross_paid.to_string() || !row["roi"].is_null()))
                || (index != 5
                    && (row["roi"]["numerator"] != profit.to_string()
                        || row["roi"]["denominator"] != position.gross_paid.to_string()))
            {
                return Err("independent_native_account_profit_roi");
            }
            let alternate = index == 0 && wallet == 0;
            let receipt = fixture.direct_destination(scenario, wallet, alternate)?;
            if receipt.operation != "settle_position"
                || token_balance(&receipt.after["accounts"][receipt.destination_account])?
                    .checked_sub(token_balance(
                        &receipt.before["accounts"][receipt.destination_account],
                    )?)
                    != Some(expected)
            {
                return Err("independent_settlement_spl");
            }
            if alternate
                && token_balance(&receipt.before["accounts"]["buyerToken"])?
                    != token_balance(&receipt.after["accounts"]["buyerToken"])?
            {
                return Err("alternate_settlement_changed_original_token");
            }
            child.await_slot(
                AwaitSlotTarget {
                    slot: receipt.slot,
                    operation: AwaitSlotOperation::SettlePosition,
                    scenario_index: Some(index),
                    wallet_index: Some(wallet),
                    repeat: None,
                    signature: Some(receipt.signature),
                },
                &fixture.rpc,
            )?;
            let claimed = child.get(&format!("/v1/wallets/{address}/portfolio?period=all-time"))?;
            if page["rows"]
                .as_array()
                .ok_or("financial_rows")?
                .iter()
                .map(|r| (&r["market"], &r["profit"], &r["roi"]))
                .collect::<Vec<_>>()
                != claimed["rows"]
                    .as_array()
                    .ok_or("financial_rows")?
                    .iter()
                    .map(|r| (&r["market"], &r["profit"], &r["roi"]))
                    .collect::<Vec<_>>()
            {
                return Err("claim_changed_trader_profit");
            }
            if alternate {
                let (refused, resent) = fixture.claim_once(&receipt, &corpus["scenarios"][0])?;
                claim_refusals.push(refused);
                claim_resends.push(resent);
            }
            unclaimed.push((expected, winnings, index == 5));
            originals.push(receipt);
        }
        if index < 5 {
            fixture.admin(scenario, "sweep_referral")?;
        }
    }
    let referral = fixture.direct(SCENARIOS[0], 2)?;
    if referral.operation != "claim_referral"
        || token_balance(&referral.after["accounts"]["referralRecipient"])?.checked_sub(
            token_balance(&referral.before["accounts"]["referralRecipient"])?,
        ) != Some(10_000_000)
    {
        return Err("independent_manual_referral_recipient");
    }
    let (refused, resent) = fixture.claim_once(&referral, &corpus["scenarios"][0])?;
    claim_refusals.push(refused);
    claim_resends.push(resent);
    originals.push(referral);
    let referral = originals.last().ok_or("original")?;
    child.await_slot(
        AwaitSlotTarget {
            slot: referral.slot,
            operation: AwaitSlotOperation::ClaimReferral,
            scenario_index: Some(0),
            wallet_index: Some(2),
            repeat: None,
            signature: Some(referral.signature),
        },
        &fixture.rpc,
    )?;
    child.stop()?;
    let snapshot = durable_snapshot(&db)?;
    let accounting = Store::open(&db)
        .map_err(|_| "native_accounting_store_open")?
        .index_accounting()
        .map_err(|_| "native_accounting_before_rebuild")?;
    if originals.iter().any(|r| !contains_original(&snapshot, r))
        || !unclaimed.iter().any(|(_, w, void)| *w > 0 && !void)
        || !unclaimed.iter().any(|(_, w, void)| *w == 0 && !void)
        || !unclaimed
            .iter()
            .any(|(amount, _, void)| *amount > 0 && *void)
    {
        return Err("mandatory_owner_void_zero_unclaimed");
    }
    let rollback = rollback.ok_or("mandatory_failed_receipt_missing")?;
    let retained = snapshot
        .canonical_receipts
        .iter()
        .filter(|r| r.context.signature == rollback.signature)
        .collect::<Vec<_>>();
    if retained.len() != 1
        || !retained[0].context.finalized
        || retained[0].context.slot != rollback.slot
        || retained[0].context.raw != rollback.after["raw"]
        || snapshot
            .events
            .iter()
            .any(|e| e.physical.get(..64) == Some(rollback.signature.as_slice()))
    {
        return Err("failed_receipt_not_retained_without_events");
    }
    let kinds = snapshot
        .events
        .iter()
        .map(|event| {
            decode_event(&event.wire)
                .map(|decoded| decoded.kind)
                .map_err(|_| "authoritative_event_decode")
        })
        .collect::<Result<Vec<_>>>()?;
    require_event_inventory(&kinds)?;
    let counters = fixture.request(json!({"schema":MONEY_SCHEMA,"op":"money_counters"}))?;
    for (field, expected) in [
        ("actual_buys", 36),
        ("actual_positions", 18),
        ("actual_settlements", 18),
        ("actual_referral_claims", 1),
    ] {
        if decimal(&counters[field])? != expected {
            return Err("actual_corpus_counts");
        }
    }
    rebuild_matches_original(&db, &snapshot, &accounting)?;
    let sources = runtime_sources(fixture)?;
    let probes = json!({
        "canonical_receipts":snapshot.canonical_count.to_string(),
        "events":snapshot.events.len(),"native_event_routes":12,"cursor_sha256":sha(&snapshot.cursor),
        "snapshot_sha256":sha(&serde_json::to_vec(&snapshot).map_err(|_| "snapshot_digest")?),
        "rebuild_snapshot_sha256":sha(&serde_json::to_vec(&snapshot).map_err(|_| "rebuild_snapshot_digest")?),
        "origin_manifest_sha256":sha(&fs::read(&manifest).map_err(|_| "origin_manifest_digest")?),
        "provider_pins":fixture.ready["pins"],"failed_receipt_signature_sha256":sha(&rollback.signature),
        "claim_once":{"simulation_refusals":claim_refusals,"original_resends":claim_resends},
        "failed_receipt_sha256":json_sha(&rollback.after["raw"])?,"failed_payer_sol_fee":rollback.after["raw"]["meta"]["fee"]});
    scratch.cleanup()?;
    fixture.finish()?;
    acceptance_case(
        "direct_success_and_failed_receipts_separated",
        json!({"markets":6,"wallets":3,"buys":36,"positions":18,"settlements":18,"referral_claims":1,"failed_receipts":1,"event_routes":12,"failed_events":0,"claim_simulation_refusals":2,"original_claim_resends":2}),
        sources,
        probes,
        true,
    )
}
