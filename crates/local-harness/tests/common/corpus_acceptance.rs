//! Aggregate-only acceptance. Private source identities stay in RAM.
use super::{keeper_fixture::KeeperFixture, public_corpus};
use flashpoint_keeper::{
    events,
    model::{
        self, BuySpec, HistoryInput, ModelTerminal, ModelTerminalKind, SharedMarket,
        SharedScheduleInput,
    },
    reducer::{DesiredSourceV1, PendingOutcomeV1},
    replay::{self, ReplayConfig, ReplayExpectations, ReplayLimits, ReplayReport},
    store::{digest_bytes, NormalizedRevision, Store},
};
use flashpoint_market::state;
use local_harness::program_fixture::KeeperArtifactIdentity;
use market_client::templates::FullTermsV1;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

pub fn artifact_acceptance(identity: &KeeperArtifactIdentity) -> Value {
    json!({"elf_sha256": identity.sha256(), "elf_bytes": identity.bytes()})
}

fn record_artifact_identity(loaded: &mut Option<KeeperArtifactIdentity>, fixture: &KeeperFixture) {
    let identity = fixture.artifact_identity();
    match loaded {
        Some(previous) => assert_eq!(previous, identity, "corpus SBF identity changed"),
        None => *loaded = Some(identity.clone()),
    }
}

pub fn validate_endpoint_counts(native: &Value, public: &Value) -> Result<(), &'static str> {
    for (v, n, desired) in [(native, 8, 16), (public, 51, 133)] {
        let count = |field: &str| v[field].as_u64().ok_or("missing endpoint count");
        if count("fixtures")? != n
            || count("desired")? != desired
            || count("history_faults")? != 0
            || count("stats_conflicts")? != 0
            || count("terminal_incidents")? != 0
            || count("created")? == 0
            || count("created")? > desired
            || count("funded")? == 0
            || count("funded")? > count("created")?
            || count("paid")? == 0
            || count("paid")? > count("funded")?
            || count("fixtures_paid")? == 0
            || count("fixtures_paid")? > n
        {
            return Err("degenerate or confounded endpoints");
        }
    }
    if public["created"] != json!(133)
        || public["funded"] != json!(133)
        || public["paid"] != json!(133)
        || public["fixtures_paid"] != json!(45)
    {
        return Err("public endpoint coverage mismatch");
    }
    Ok(())
}

fn checked<T, E>(value: Result<T, E>, message: &'static str) -> T {
    match value {
        Ok(value) => value,
        Err(_) => panic!("{message}"),
    }
}

#[derive(Default)]
struct Counts {
    fixtures: u64,
    fixtures_desired: u64,
    fixtures_created: u64,
    fixtures_paid: u64,
    desired: u64,
    created: u64,
    funded: u64,
    terminal: u64,
    paid: u64,
    paused: u64,
    uncreated: u64,
    unfunded: u64,
    funded_nonterminal: u64,
    resolved: u64,
    voided: u64,
    history_faults: u64,
    stats_conflicts: u64,
    terminal_incidents: u64,
    commands: u64,
    buys: u64,
    repeat_rejections: u64,
    gross: u128,
    winnings: u128,
    cashback: u128,
    refunds: u128,
    referral: u128,
}
impl Counts {
    fn add(&mut self, f: &KeeperFixture) {
        let source = f.source();
        let created = f.created_markets();
        let mut paid = 0;
        self.fixtures += 1;
        self.fixtures_desired += u64::from(!source.markets.is_empty());
        self.fixtures_created += u64::from(!created.is_empty());
        self.desired += source.markets.len() as u64;
        self.created += created.len() as u64;
        self.uncreated += (source.markets.len() - created.len()) as u64;
        self.history_faults += u64::from(source.fault.is_some());
        self.stats_conflicts += u64::from(source.stats_conflict);
        self.terminal_incidents += u64::from(f.terminal_incident_seen());
        for id in created {
            let m = f.market(id);
            let funded = m.total_gross > 0;
            let terminal = matches!(m.status, state::status::RESOLVED | state::status::VOID);
            let claimed = m.paid_winnings > 0 || m.paid_refunds > 0;
            self.funded += u64::from(funded);
            self.terminal += u64::from(terminal);
            self.paid += u64::from(claimed);
            paid += u64::from(claimed);
            self.paused += u64::from(m.status == state::status::PAUSED);
            self.unfunded += u64::from(!funded);
            self.funded_nonterminal += u64::from(funded && !terminal);
            self.resolved += u64::from(m.status == state::status::RESOLVED);
            self.voided += u64::from(m.status == state::status::VOID);
            self.gross += u128::from(m.total_gross);
        }
        self.fixtures_paid += u64::from(paid > 0);
        self.commands += f.counters.commands;
        self.buys += f.counters.buys;
        self.repeat_rejections += f.counters.repeat_rejections;
        self.winnings += u128::from(f.counters.paid_winnings);
        self.cashback += u128::from(f.counters.paid_cashback);
        self.refunds += u128::from(f.counters.paid_refunds);
        self.referral += u128::from(f.counters.referral_swept);
    }
    fn json(&self) -> Value {
        json!({"fixtures":self.fixtures,"fixtures_desired":self.fixtures_desired,
            "fixtures_created":self.fixtures_created,"fixtures_paid":self.fixtures_paid,
            "desired":self.desired,"created":self.created,"funded":self.funded,
            "terminal":self.terminal,"paid":self.paid,"paused":self.paused,
            "uncreated_desired":self.uncreated,"created_unfunded":self.unfunded,
            "funded_nonterminal":self.funded_nonterminal,
            "resolved":self.resolved,"voided":self.voided,
            "history_faults":self.history_faults,"stats_conflicts":self.stats_conflicts,
            "terminal_incidents":self.terminal_incidents,
            "commands":self.commands,"buys":self.buys,"repeat_claim_rejections":self.repeat_rejections,
            "gross_micro_usdc":self.gross.to_string(),"winnings_micro_usdc":self.winnings.to_string(),
            "cashback_micro_usdc":self.cashback.to_string(),"refunds_micro_usdc":self.refunds.to_string(),
            "referral_swept_micro_usdc":self.referral.to_string(),
            "excluded_reasons":{"uncreated_desired":self.uncreated,
                "created_unfunded":self.unfunded,"funded_nonterminal":self.funded_nonterminal}})
    }
}

struct CausalMarket {
    id: String,
    question: String,
    predicate: u8,
    k: u8,
    observed_at: u64,
    deadline: u64,
    terminal: Option<ModelTerminal>,
}
#[derive(Default)]
struct Timeline {
    origin: Option<u64>,
    last: u64,
    markets: Vec<CausalMarket>,
}
impl Timeline {
    fn observe(&mut self, event: &NormalizedRevision, source: &DesiredSourceV1) {
        let ts = checked(
            events::decode_revision(&event.normalized),
            "normalized timeline refused",
        )
        .ts;
        self.origin = Some(self.origin.map_or(ts, |old| old.min(ts)));
        self.last = self.last.max(ts);
        for desired in &source.markets {
            let terms = checked(
                FullTermsV1::decode(&desired.original_terms),
                "timeline terms refused",
            );
            let id = replay::hex_digest(desired.market_id);
            let index = self
                .markets
                .iter()
                .position(|m| m.id == id)
                .unwrap_or_else(|| {
                    let cause = source
                        .goals
                        .get(&terms.original_action_id)
                        .expect("birth cause missing");
                    let deadline = cause
                        .first_ts
                        .checked_add(source.config.ttl_ms)
                        .expect("timeline deadline overflow");
                    self.markets.push(CausalMarket {
                        id: id.clone(),
                        question: replay::hex_digest(desired.question_key),
                        predicate: terms.question.predicate,
                        k: terms.k,
                        observed_at: ts,
                        deadline,
                        terminal: None,
                    });
                    self.markets.len() - 1
                });
            if desired.eligible_to_settle && self.markets[index].terminal.is_none() {
                assert!(source.healthy(), "unhealthy timeline terminal");
                let (winning_outcome, kind) = match desired.pending {
                    PendingOutcomeV1::Winner { index, .. } => (index, ModelTerminalKind::Outcome),
                    PendingOutcomeV1::FalsePremise => (0, ModelTerminalKind::FalsePremiseVoid),
                    _ => panic!("eligible timeline terminal missing"),
                };
                self.markets[index].terminal = Some(ModelTerminal {
                    at: ts,
                    winning_outcome,
                    kind,
                });
            }
        }
    }
}

#[derive(Default)]
struct BudgetCell {
    n: u64,
    candidates: u64,
    admitted: u64,
    late: u64,
    duplicate: u64,
    rejected: u64,
    unsettled: u64,
    max_concurrent: usize,
    max_locked: u128,
    idle: u128,
    available: u128,
    locked: u128,
    spent: u128,
    received: u128,
    external: u128,
    payoff: i128,
    collapsed_windows: u64,
    digests: Vec<u8>,
}
fn budget_report(timelines: &BTreeMap<(u8, u64), Timeline>, public_sha: &str) -> Value {
    let mut cells = Vec::new();
    for source in [7, 2] {
        for set in ["equalizer", "next-goal", "combined"] {
            for budget in [1_000_000, 100_000_000, 1_000_000_000] {
                for trigger in [0, 300, 900] {
                    for ttl in [60, 120, 300] {
                        let mut cell = BudgetCell::default();
                        for ((s, _), timeline) in
                            timelines.iter().filter(|((s, _), _)| *s == source)
                        {
                            assert!(*s == source, "timeline source mismatch");
                            let origin = timeline.origin.expect("timeline origin missing");
                            let mut markets = Vec::new();
                            for m in &timeline.markets {
                                if (set == "equalizer" && m.predicate != 0)
                                    || (set == "next-goal" && m.predicate != 1)
                                {
                                    continue;
                                }
                                if m.deadline <= m.observed_at {
                                    cell.collapsed_windows += 1;
                                    continue;
                                }
                                let mut buys = Vec::new();
                                for wallet in 0..3 {
                                    for outcome in 0..m.k {
                                        buys.push(BuySpec {
                                            wallet,
                                            outcome,
                                            gross_micro: 100_000 / u64::from(m.k)
                                                + u64::from(
                                                    u64::from(outcome) < 100_000 % u64::from(m.k),
                                                ),
                                            valid_referrer: true,
                                        });
                                    }
                                }
                                let terminal = m.terminal.as_ref().map(|t| ModelTerminal {
                                    at: t.at.checked_sub(origin).expect("terminal origin refused"),
                                    winning_outcome: t.winning_outcome,
                                    kind: t.kind.clone(),
                                });
                                markets.push(SharedMarket {
                                    id: m.id.clone(),
                                    question: m.question.clone(),
                                    observed_at: m
                                        .observed_at
                                        .checked_sub(origin)
                                        .expect("birth origin refused"),
                                    deadline: m
                                        .deadline
                                        .checked_sub(origin)
                                        .expect("deadline origin refused"),
                                    terminal,
                                    history: HistoryInput {
                                        k: m.k,
                                        wallet_budget_micro: budget,
                                        schedule_seed: 20261002,
                                        buys,
                                    },
                                });
                            }
                            let input = SharedScheduleInput {
                                wallet_budget_micro: budget,
                                horizon: timeline
                                    .last
                                    .checked_sub(origin)
                                    .expect("horizon origin refused"),
                                timestamp_units_per_second: 1000,
                                trigger_seconds: trigger,
                                ttl_seconds: ttl,
                                markets,
                            };
                            let r = checked(
                                model::shared_wallet_schedule(&input),
                                "shared causal schedule refused",
                            );
                            cell.n += 1;
                            cell.candidates += r.candidates as u64;
                            cell.admitted += r.admitted as u64;
                            cell.late += r.late_windows as u64;
                            cell.duplicate += r.duplicates as u64;
                            cell.rejected += r.budget_rejections as u64;
                            cell.unsettled += r.unsettled as u64;
                            cell.max_concurrent = cell.max_concurrent.max(r.max_concurrent_open);
                            cell.max_locked = cell.max_locked.max(r.max_locked_micro);
                            cell.idle += r.idle_micro_timestamp_units;
                            cell.external += r.external_micro;
                            cell.digests.extend_from_slice(r.input_sha256.as_bytes());
                            for w in r.wallets {
                                cell.available += w.available_micro;
                                cell.locked += w.locked_micro;
                                cell.spent += w.spent_micro;
                                cell.received += w.received_micro;
                                cell.payoff += i128::from(w.payoff_micro);
                            }
                        }
                        assert!(
                            cell.available + cell.locked + cell.external
                                == u128::from(budget) * 3 * u128::from(cell.n),
                            "aggregate fixture budget conservation"
                        );
                        cells.push(json!({"source":if source==7 {"native"} else {"public"},
                            "question_set":set,"wallet_budget_micro_usdc":budget.to_string(),
                            "trigger_seconds":trigger,"ttl_seconds":ttl,"n_fixture_scenarios":cell.n,
                            "candidates":cell.candidates,"admitted":cell.admitted,"duplicates":cell.duplicate,
                            "late_windows":cell.late,"budget_rejections":cell.rejected,"unsettled":cell.unsettled,
                            "collapsed_source_windows":cell.collapsed_windows,
                            "max_concurrent_open_per_fixture":cell.max_concurrent,
                            "max_locked_micro_usdc_per_fixture":cell.max_locked.to_string(),
                            "idle_micro_timestamp_units":cell.idle.to_string(),"timestamp_units_per_second":1000,
                            "available_micro_usdc":cell.available.to_string(),"locked_micro_usdc":cell.locked.to_string(),
                            "spent_micro_usdc":cell.spent.to_string(),"received_micro_usdc":cell.received.to_string(),
                            "external_micro_usdc":cell.external.to_string(),"payoff_micro_usdc":cell.payoff.to_string(),
                            "inputs_sha256":replay::hex_digest(digest_bytes(&cell.digests))}));
                    }
                }
            }
        }
    }
    let total: u64 = cells
        .iter()
        .map(|v| v["n_fixture_scenarios"].as_u64().unwrap())
        .sum();
    assert!(
        total == 4779 && cells.len() == 162,
        "shared model coverage mismatch"
    );
    json!({"schema":"fp002-shared-wallet-budget-v1","evidence_class":"model",
        "native_archive_sha256":replay::NATIVE_ARCHIVE_DIGEST,"public_archive_sha256":public_sha,
        "n_fixtures":59,"n_fixture_scenarios":total,"n_policy_cells":cells.len(),
        "seed":20261002,"wallets_per_fixture":3,"planned_spend_micro_usdc_per_wallet_per_market":"100000",
        "scope":"already admitted runtime semantic questions; shared wallets across templates within each fixture",
        "time":"source updateTs milliseconds, shifted by each fixture minimum observed timestamp; no live-arrival claim",
        "idle_integral":"numerator micro-USDC times timestamp units; divide by timestamp_units_per_second for micro-USDC seconds",
        "portfolio_limit":"no cross-fixture liquidity sharing or real-time portfolio inference",
        "cells":cells})
}

fn public_oracle(f: &KeeperFixture, archive: &Value) {
    let periods = archive["periods"]
        .as_array()
        .expect("public periods missing");
    for desired in &f.source().markets {
        let t = checked(
            FullTermsV1::decode(&desired.original_terms),
            "public terms refused",
        );
        let p = periods
            .iter()
            .find(|p| {
                p["match_id"].as_u64() == Some(t.fixture_id)
                    && p["period"].as_str()
                        == Some(if t.question.period == 1 { "1H" } else { "2H" })
            })
            .expect("public period missing");
        let goals = p["goals"].as_array().expect("public goals missing");
        let cause = goals
            .iter()
            .position(|g| {
                g["event_id"].as_str().and_then(|s| s.parse::<u64>().ok())
                    == Some(t.original_action_id)
            })
            .expect("public birth missing");
        // Independent public envelope layout: prestart/connected/1H then goals,
        // 1H witness/2H then goals. The causal event IDs are not opening cursors.
        let h1 = periods
            .iter()
            .find(|p| p["match_id"].as_u64() == Some(t.fixture_id) && p["period"] == "1H")
            .expect("public first period missing");
        let first_goal_seq = if t.question.period == 1 {
            5
        } else {
            7 + h1["goals"].as_array().expect("public goals missing").len() as u64
        };
        let birth = usize::try_from(
            t.opening_seq
                .checked_sub(first_goal_seq)
                .expect("public opening cursor refused"),
        )
        .expect("public opening cursor overflow");
        assert!(
            birth < goals.len() && cause <= birth,
            "public opening is not a causal goal prefix"
        );
        let millis = |g: &Value| {
            (g["event_sec"].as_f64().expect("public clock missing") * 1000.0).round() as u64
        };
        assert!(
            t.opening_clock == millis(&goals[birth]),
            "public opening clock mismatch"
        );
        assert!(
            millis(&goals[birth]) - millis(&goals[cause]) <= 300000,
            "public cause outside admission TTL"
        );
        assert!(
            goals[birth]["score_after"] == json!(t.observed_birth_score),
            "independent public birth score mismatch"
        );
        let later = &goals[birth + 1..];
        let expected = if t.question.predicate == 1 {
            later
                .first()
                .map_or(2, |g| if g["scoring_side"] == "home" { 0 } else { 1 })
        } else if later
            .iter()
            .any(|g| g["score_after"][0] == g["score_after"][1])
        {
            0
        } else {
            1
        };
        let m = f.market(desired.market_id);
        assert!(
            m.status == state::status::RESOLVED && m.winning_outcome == expected && m.s_winner > 0,
            "independent public SBF winner mismatch"
        );
        assert!(m.paid_winnings > 0, "public SBF winner unpaid");
    }
    let final_period = periods
        .iter()
        .find(|p| p["match_id"].as_u64() == Some(f.config.fixture) && p["period"] == "2H")
        .expect("public final period missing");
    assert!(
        final_period["expected_score"] == json!(f.source().corrected_score()),
        "independent public final score mismatch"
    );
}

static NONCE: AtomicU64 = AtomicU64::new(0);
struct TemporaryJournal(PathBuf);
impl TemporaryJournal {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "fp002-corpus-{}-{}",
            std::process::id(),
            NONCE.fetch_add(1, Ordering::Relaxed)
        ));
        checked(
            std::fs::create_dir(&p),
            "corpus journal directory unavailable",
        );
        Self(p)
    }
}
impl Drop for TemporaryJournal {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn bounded_read(path: &std::path::Path, limit: u64) -> Vec<u8> {
    let m = checked(std::fs::metadata(path), "authorized corpus unavailable");
    assert!(
        m.is_file() && m.len() <= limit,
        "authorized corpus bounds refused"
    );
    let bytes = checked(std::fs::read(path), "authorized corpus read refused");
    assert!(
        bytes.len() as u64 <= limit,
        "authorized corpus grew beyond bounds"
    );
    bytes
}

pub fn run_authorized_corpora() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let replay_dir = PathBuf::from("~/dev/flashpoint/.local/txline/devnet/replay");
    let raw = bounded_read(
        &replay_dir.join("soccer_2026-09-19_20.ndjson"),
        128 * 1024 * 1024,
    );
    let manifest = bounded_read(&replay_dir.join("SHA256SUMS"), 16 * 1024);
    let digest = digest_bytes(&raw);
    assert!(
        replay::hex_digest(digest) == replay::NATIVE_ARCHIVE_DIGEST,
        "native archive pin mismatch"
    );
    let journal_dir = TemporaryJournal::new();
    let mut journal = checked(
        Store::open(journal_dir.0.join("keeper.sqlite3")),
        "corpus journal refused",
    );
    let mut fixtures: BTreeMap<u64, KeeperFixture> = BTreeMap::new();
    let mut loaded_artifact_identity = None;
    let mut timelines: BTreeMap<(u8, u64), Timeline> = BTreeMap::new();
    let output = checked(
        replay::replay_bytes_with_observer(
            &raw,
            &manifest,
            "soccer_2026-09-19_20.ndjson",
            &ReplayConfig {
                source: 7,
                archive_digest: digest,
                first_seq: 2,
                ttl_ms: 300_000,
                limits: ReplayLimits::default(),
            },
            &mut journal,
            |_, config, event, source| {
                let f = fixtures
                    .entry(config.fixture)
                    .or_insert_with(|| KeeperFixture::new(config.clone()));
                record_artifact_identity(&mut loaded_artifact_identity, f);
                f.ingest(event.clone());
                assert!(
                    !f.terminal_incident_seen(),
                    "real native paid-terminal incident: STOP"
                );
                assert!(
                    f.source().prefix_digest == source.prefix_digest,
                    "native committed prefix mismatch"
                );
                timelines
                    .entry((7, config.fixture))
                    .or_default()
                    .observe(event, source);
                let before = f.counters.paid_winnings + f.counters.paid_refunds;
                f.fund_all_outcomes_once();
                f.settle_and_assert();
                if f.counters.paid_winnings + f.counters.paid_refunds > before {
                    assert!(
                        source.healthy() && source.markets.iter().any(|m| m.eligible_to_settle),
                        "native payment lacks healthy witness"
                    );
                }
                Ok(())
            },
        ),
        "native causal SBF replay refused",
    );
    let expectations: ReplayExpectations = checked(
        serde_json::from_slice(&bounded_read(
            &root.join("reports/fp002/runtime_expectations.json"),
            64 * 1024,
        )),
        "runtime expectations refused",
    );
    checked(
        replay::check_acceptance(&output.report, &expectations),
        "native runtime acceptance refused",
    );
    let pinned: ReplayReport = checked(
        serde_json::from_slice(&bounded_read(
            &root.join("reports/fp002/native_replay.json"),
            64 * 1024,
        )),
        "native aggregate pin refused",
    );
    assert!(output.report == pinned, "whole native aggregate changed");
    let mut native = Counts::default();
    for f in fixtures.values() {
        native.add(f);
    }
    // Raw bytes and primary journal are released before public/model processing.
    drop(output);
    drop(journal);
    drop(raw);
    drop(manifest);
    drop(fixtures);
    let public_bytes = bounded_read(
        &root.join("docs/research/FP008_PUBLIC_REPLAY.json"),
        4 * 1024 * 1024,
    );
    let public_sha = replay::hex_digest(digest_bytes(&public_bytes));
    let histories = checked(
        public_corpus::causal_histories(&public_bytes),
        "public causal adapter refused",
    );
    let public_labels: Value = checked(
        serde_json::from_slice(&public_bytes),
        "public oracle unavailable",
    );
    let mut public = Counts::default();
    for history in histories {
        let mut f = KeeperFixture::new(history.config);
        record_artifact_identity(&mut loaded_artifact_identity, &f);
        for event in history.revisions {
            f.ingest(event.clone());
            assert!(
                !f.terminal_incident_seen(),
                "public paid-terminal incident: STOP"
            );
            let source = f.source();
            timelines
                .entry((2, f.config.fixture))
                .or_default()
                .observe(&event, &source);
            f.fund_all_outcomes_once();
            f.settle_and_assert();
        }
        public_oracle(&f, &public_labels);
        public.add(&f);
    }
    let n = native.json();
    let p = public.json();
    checked(
        validate_endpoint_counts(&n, &p),
        "native/public endpoint coverage refused",
    );
    let elf = artifact_acceptance(
        loaded_artifact_identity.as_ref().expect("no verified SBF corpus artifact"),
    );
    let acceptance = json!({"schema":"fp002-money-acceptance-v1",
        "evidence_class":"simulated SBF execution; native historical source and public postmatch source",
        "native_archive_sha256":replay::NATIVE_ARCHIVE_DIGEST,"public_archive_sha256":public_sha,
        "native_rows":8348,"native":n,"public":p,
        "elf_sha256":elf["elf_sha256"],
        "elf_bytes":elf["elf_bytes"],"toolchain":"installed Agave3.1.10/v1.52 SDK, locked offline sbpf-solana-solana",
        "execution":"LiteSVM0.12.0 actual SBF/SPL; CP6 actual Agave RPC restart separate",
        "funding":"three synthetic RAM wallets; all K outcomes funded before future outcome input",
        "claims":"exact kernel/SPL claim/refund/cashback, referral sweep/ledger, repeat refusal",
        "limitations":["not live arrival/finality/demand/ROI","manual threshold ClaimReferral covered by frozen FP001, not this corpus driver"]});
    let budget = budget_report(&timelines, &public_sha);
    // Only these typed aggregate objects may leave the native replay test.
    // libtest prints a partial test-status line before uncaptured stdout.
    println!("\nFP002_ACCEPTANCE {}", acceptance);
    println!("FP002_SHARED_BUDGET {}", budget);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn counts(fixtures: u64, desired: u64, created: u64, paid: u64) -> Value {
        json!({"fixtures":fixtures,"desired":desired,"created":created,
            "funded":created,"paid":paid,"fixtures_paid":if fixtures==8 {1} else {45},
            "history_faults":0,"stats_conflicts":0,"terminal_incidents":0})
    }
    #[test]
    fn native_and_public_zero_admission_or_zero_paid_is_red() {
        let n = counts(8, 16, 4, 2);
        let p = counts(51, 133, 133, 133);
        assert!(validate_endpoint_counts(&n, &p).is_ok());
        for field in ["desired", "created", "funded", "paid", "fixtures_paid"] {
            let mut bad = n.clone();
            bad[field] = json!(0);
            assert!(
                validate_endpoint_counts(&bad, &p).is_err(),
                "native degeneration admitted"
            );
            let mut bad = p.clone();
            bad[field] = json!(0);
            assert!(
                validate_endpoint_counts(&n, &bad).is_err(),
                "public degeneration admitted"
            );
        }
    }
    #[test]
    fn missing_fixture_or_confounded_endpoint_count_is_red() {
        let n = counts(8, 16, 4, 2);
        let p = counts(51, 133, 133, 133);
        let mut short = n.clone();
        short["fixtures"] = json!(7);
        assert!(validate_endpoint_counts(&short, &p).is_err());
        for field in ["history_faults", "stats_conflicts", "terminal_incidents"] {
            let mut bad = n.clone();
            bad[field] = json!(1);
            assert!(validate_endpoint_counts(&bad, &p).is_err());
        }
        let mut missing = p.clone();
        missing.as_object_mut().unwrap().remove("paid");
        assert!(validate_endpoint_counts(&n, &missing).is_err());
    }

    #[test]
    fn public_oracle_uses_opening_cursor_not_an_earlier_cause_goal() {
        let archive = json!({"periods":[
            {"match_id":42,"period":"1H","starting_score":[0,0],"expected_score":[1,2],"last_event_sec":1400,
                "goals":[
                    {"event_id":"101","event_sec":100,"scoring_side":"home","score_after":[1,0]},
                    {"event_id":"102","event_sec":120,"scoring_side":"away","score_after":[1,1]},
                    {"event_id":"103","event_sec":130,"scoring_side":"away","score_after":[1,2]}]},
            {"match_id":42,"period":"2H","starting_score":[1,2],"expected_score":[1,2],"last_event_sec":2000,"goals":[]}
        ]});
        let histories =
            public_corpus::causal_histories(&serde_json::to_vec(&archive).unwrap()).unwrap();
        let mut f = KeeperFixture::new(histories[0].config.clone());
        for e in histories.into_iter().next().unwrap().revisions {
            f.ingest(e);
            f.fund_all_outcomes_once();
            f.settle_and_assert();
        }
        assert!(f.source().markets.iter().any(|m| {
            let t = FullTermsV1::decode(&m.original_terms).unwrap();
            t.original_action_id == 101 && t.observed_birth_score == [1, 2]
        }));
        public_oracle(&f, &archive);
    }
}
