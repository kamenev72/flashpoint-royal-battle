use flashpoint_keeper::local_rehearsal::{
    api_local_rehearsal, cache_from_store, checked_path, local_demo_directory, read_public,
    DrainError, DrainResult, PublicScratch,
};
use flashpoint_keeper::{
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DrainContext {
    version: u16,
    public: PublicContext,
    reducer: ReducerConfig,
    admission_window_slots: u64,
}
#[derive(Debug)]
struct PublicArgs {
    catalog: PathBuf,
    match_id: String,
    run_id: u64,
    database: Option<PathBuf>,
    expect: PathBuf,
    check: bool,
    write_report: bool,
}
fn public_args(args: Vec<OsString>) -> Result<PublicArgs, &'static str> {
    let mut fields = std::collections::BTreeMap::new();
    let mut check = false;
    let mut iter = args.into_iter();
    while let Some(name) = iter.next() {
        let name = name.to_str().ok_or("Arguments")?;
        if name == "--check" {
            if check {
                return Err("Arguments");
            }
            check = true;
            continue;
        }
        if !matches!(
            name,
            "--catalog" | "--match" | "--run-id" | "--database" | "--expect" | "--write-report"
        ) {
            return Err("Arguments");
        }
        let value = iter
            .next()
            .ok_or("Arguments")?
            .into_string()
            .map_err(|_| "Arguments")?;
        if fields.insert(name.to_owned(), value).is_some() {
            return Err("Arguments");
        }
    }
    let catalog = fields.remove("--catalog").ok_or("Arguments")?;
    let expect = fields.remove("--expect").ok_or("Arguments")?;
    if catalog != "research/fp005/catalog.json"
        || expect != "research/fp005/replay-expectations.json"
    {
        return Err("PublicPath");
    }
    let match_id = fields.remove("--match").ok_or("Arguments")?;
    if match_id.is_empty()
        || match_id.len() > 80
        || !match_id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("Arguments");
    }
    let raw_run = fields.remove("--run-id").ok_or("Arguments")?;
    let run_id = raw_run.parse::<u64>().map_err(|_| "Arguments")?;
    if run_id == 0 || run_id.to_string() != raw_run {
        return Err("Arguments");
    }
    let database = fields.remove("--database").map(PathBuf::from);
    if check == database.is_some() {
        return Err("Arguments");
    }
    if let Some(db) = &database {
        let name = db
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("PublicPath")?;
        if db.parent() != Some(std::path::Path::new(".local/fp005"))
            || !name.ends_with(".db")
            || name.len() > 80
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            || name.starts_with('.')
        {
            return Err("PublicPath");
        }
    }
    let write_report = match fields.remove("--write-report") {
        Some(path) if check && path == "reports/fp005/public_replay.json" => true,
        Some(_) => return Err("PublicPath"),
        None => false,
    };
    Ok(PublicArgs {
        catalog: catalog.into(),
        match_id,
        run_id,
        database,
        expect: expect.into(),
        check,
        write_report,
    })
}
fn persist_public(
    store: &mut Store,
    preview: &flashpoint_keeper::public_replay::PublicPreview,
) -> Result<(), &'static str> {
    let mut expected = Vec::new();
    for row in &preview.revisions {
        let event = flashpoint_keeper::events::encode_revision(row).map_err(|_| "History")?;
        store
            .apply_event(&event, |previous| {
                reducer::reduce(previous, &event, &preview.config)
                    .map_err(|_| "public reducer refused".to_owned())
            })
            .map_err(|_| "Storage")?;
        expected.push(event);
    }
    if store
        .revisions(7, preview.config.fixture)
        .map_err(|_| "Storage")?
        != expected
        || store
            .projection(7, preview.config.fixture)
            .map_err(|_| "Storage")?
            .as_ref()
            != Some(&preview.projection)
    {
        return Err("PersistedHistory");
    }
    Ok(())
}
fn public_run(args: PublicArgs) -> Result<serde_json::Value, &'static str> {
    use flashpoint_keeper::public_replay::{replay_preview, Catalog, Expectations, Manifest};
    let catalog = Catalog::from_bytes(&read_public(&args.catalog)?).map_err(|_| "Catalog")?;
    let item = catalog.item(&args.match_id).map_err(|_| "Catalog")?;
    let manifest_path = PathBuf::from("research/fp005").join(&item.manifest);
    let manifest =
        Manifest::from_bytes(&read_public(&manifest_path)?, item).map_err(|_| "Manifest")?;
    let oracle = Expectations::from_bytes(&read_public(&args.expect)?).map_err(|_| "Acceptance")?;
    let canonical = replay_preview(&manifest, 1 << 63).map_err(|_| "History")?;
    oracle.check(&canonical).map_err(|_| "Acceptance")?;
    // Scratch owns only this invocation's unique directory; Store drops first.
    let scratch = if args.check {
        Some(PublicScratch::new()?)
    } else {
        None
    };
    let database = match (&scratch, &args.database) {
        (Some(s), None) => s.db(),
        (None, Some(path)) => {
            local_demo_directory()?;
            match fs::symlink_metadata(path) {
                Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => checked_path(path)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                _ => return Err("Storage"),
            }
            path.clone()
        }
        _ => return Err("Arguments"),
    };
    let mut store = Store::open(database).map_err(|_| "Storage")?;
    let fixture = store
        .reserve_demo_run(&manifest.match_id, manifest.archive_digest, args.run_id)
        .map_err(|_| "RunBinding")?;
    let preview = replay_preview(&manifest, fixture).map_err(|_| "History")?;
    oracle.check(&preview).map_err(|_| "Acceptance")?;
    persist_public(&mut store, &preview)?;
    let hex = flashpoint_keeper::replay::hex_digest;
    let births: Vec<_> = preview.state.birth_trace.iter().map(|a| serde_json::json!({
        "fixture":a.0.to_string(), "predicate":a.1, "side":a.2, "period":a.3, "action_id":a.4.to_string(), "seq":a.5.to_string(), "score":[a.6,a.7]
    })).collect();
    let outcomes: Vec<_> = preview.state.markets.iter().map(|m| serde_json::json!({
        "question_key":hex(m.question_key), "terms_digest":hex(digest_bytes(&m.original_terms)), "pending":m.pending, "eligible_to_settle":m.eligible_to_settle
    })).collect();
    let report = serde_json::json!({
        "schema":"fp005-public-replay-report-v1", "evidence_class":"model", "n":1,
        "match_id":manifest.match_id, "fixture":fixture.to_string(),
        "source":7, "manifest_sha256":hex(manifest.archive_digest),
        "rows":preview.revisions.len(), "goals":preview.state.goals.len(),
        "witnesses":preview.state.ends.values().filter(|e|e.validated).count(),
        "final_score":preview.state.corrected_score(), "counters":preview.state.counters,
        "births":births, "outcomes":outcomes,
        "prefix_sha256":hex(preview.state.prefix_digest), "projection_sha256":hex(preview.projection.digest),
        "clock_policy":"model FA minute convention; not precise feed",
        "transport_policy":manifest.transport_policy(),
        "finality_policy":"model local prefix witness; not provider or chain finality",
        "chain_effects_observed":0
    });
    if args.check {
        let report_path = std::path::Path::new("reports/fp005/public_replay.json");
        if args.write_report {
            // Explicit candidate-artifact generation; ordinary gate is read-only.
            checked_path(std::path::Path::new("reports"))?;
            match fs::create_dir("reports/fp005") {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(_) => return Err("Report"),
            }
            checked_path(std::path::Path::new("reports/fp005"))?;
            if let Ok(meta) = fs::symlink_metadata(report_path) {
                if !meta.is_file() || meta.file_type().is_symlink() {
                    return Err("Report");
                }
            }
            let mut bytes = serde_json::to_vec_pretty(&report).map_err(|_| "Report")?;
            bytes.push(b'\n');
            fs::write(report_path, bytes).map_err(|_| "Report")?;
        } else {
            let frozen: serde_json::Value =
                serde_json::from_slice(&read_public(report_path)?).map_err(|_| "Report")?;
            if frozen != report {
                return Err("ReportDrift");
            }
        }
    }
    Ok(report)
}
struct DrainArgs {
    db: PathBuf,
    context: PathBuf,
    rpc: LoopbackRpc,
    intent: IntentId,
}

fn drain_args(args: Vec<OsString>) -> DrainResult<DrainArgs> {
    if args.len() != 8 {
        return Err(DrainError::Arguments);
    }
    let mut fields = std::collections::BTreeMap::new();
    for pair in args.chunks_exact(2) {
        let name = pair[0].to_str().ok_or(DrainError::Arguments)?;
        if !matches!(name, "--db" | "--context" | "--rpc" | "--intent")
            || fields.insert(name.to_owned(), pair[1].clone()).is_some()
        {
            return Err(DrainError::Arguments);
        }
    }
    // Endpoint validation is pure and precedes every file open and network call.
    let url = fields["--rpc"].to_str().ok_or(DrainError::Arguments)?;
    let rpc = LoopbackRpc::new(url, RpcLimits::default()).map_err(|_| DrainError::Arguments)?;
    let hex = fields["--intent"].to_str().ok_or(DrainError::Arguments)?;
    if hex.len() != 64
        || !hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(DrainError::Arguments);
    }
    let mut intent = [0; 32];
    for (i, byte) in intent.iter_mut().enumerate() {
        *byte =
            u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).map_err(|_| DrainError::Arguments)?;
    }
    Ok(DrainArgs {
        db: PathBuf::from(&fields["--db"]),
        context: PathBuf::from(&fields["--context"]),
        rpc,
        intent,
    })
}
fn read_context(path: &PathBuf) -> DrainResult<DrainContext> {
    let meta = fs::symlink_metadata(path).map_err(|_| DrainError::Context)?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 8192 {
        return Err(DrainError::Context);
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|_| DrainError::Context)?
        .take(8193)
        .read_to_end(&mut bytes)
        .map_err(|_| DrainError::Context)?;
    if bytes.len() > 8192 {
        return Err(DrainError::Context);
    }
    let context: DrainContext = serde_json::from_slice(&bytes).map_err(|_| DrainError::Context)?;
    if context.version != 1 || context.admission_window_slots == 0 {
        return Err(DrainError::Context);
    }
    Ok(context)
}
fn request(store: &Store, context: &DrainContext, id: IntentId) -> DrainResult<ReconcileRequest> {
    let intent = store
        .intent(id)
        .map_err(|_| DrainError::Storage)?
        .ok_or(DrainError::Intent)?;
    let command = planner::decode_command(&intent.command).map_err(|_| DrainError::Intent)?;
    if planner::command_id(&command).map_err(|_| DrainError::Intent)? != id
        || command.basis.source != context.reducer.source
        || command.basis.fixture != context.reducer.fixture
    {
        return Err(DrainError::Intent);
    }
    let program = market_client::ID.to_bytes();
    if command.basis.program != program
        || store.chain_binding().map_err(|_| DrainError::Storage)?
            != Some((command.basis.genesis, program))
    {
        return Err(DrainError::Chain);
    }
    let projection = store
        .projection(context.reducer.source, context.reducer.fixture)
        .map_err(|_| DrainError::Storage)?
        .ok_or(DrainError::Intent)?;
    let state = reducer::decode_projection(&projection, &context.reducer)
        .map_err(|_| DrainError::Context)?;
    let packet = intent.signed.ok_or(DrainError::Intent)?;
    Ok(ReconcileRequest {
        genesis: command.basis.genesis,
        source: context.reducer.source,
        fixture: context.reducer.fixture,
        original_terms: state
            .markets
            .into_iter()
            .map(|m| m.original_terms)
            .collect(),
        persisted_floor: store.context_floor().map_err(|_| DrainError::Storage)?,
        observed_floor: packet.context_slot.max(intent.observation_context_slot),
        roles: ExpectedRoles {
            admin: context.public.admin,
            creator: context.public.creator,
            resolver: context.public.resolver,
            pauser: context.public.pauser,
            usdc_mint: context.public.usdc_mint,
            rent_refund_to: context.public.rent_refund_to,
        },
    })
}
// The status response is observed at a processed bank. Wait only for the
// finalized bank to reach that same immutable request floor; no new poll,
// signature, packet or lower-commitment account read occurs while waiting.
fn wait_context<T>(
    timeout: std::time::Duration,
    mut read: impl FnMut() -> reconcile::Result<T>,
) -> reconcile::Result<T> {
    let start = std::time::Instant::now();
    loop {
        match read() {
            Err(reconcile::ReconcileError::ContextPending) if start.elapsed() < timeout => {
                std::thread::sleep(
                    std::time::Duration::from_millis(200)
                        .min(timeout.saturating_sub(start.elapsed())),
                );
            }
            result => return result,
        }
    }
}
fn read_ready(
    rpc: &LoopbackRpc,
    request: &ReconcileRequest,
) -> reconcile::Result<planner::ChainSnapshotV1> {
    wait_context(std::time::Duration::from_secs(45), || {
        reconcile::read_finalized(rpc, request)
    })
}
fn refresh(
    store: &mut Store,
    context: &DrainContext,
    id: IntentId,
    rpc: &LoopbackRpc,
) -> DrainResult<()> {
    let req = request(store, context, id)?;
    let snapshot = read_ready(rpc, &req).map_err(DrainError::Reconciliation)?;
    apply_snapshot(store, context, &snapshot)
}
fn apply_snapshot(
    store: &mut Store,
    context: &DrainContext,
    snapshot: &planner::ChainSnapshotV1,
) -> DrainResult<()> {
    let source = context.reducer.source;
    let fixture = context.reducer.fixture;
    let projection = store
        .projection(source, fixture)
        .map_err(|_| DrainError::Storage)?
        .ok_or(DrainError::Intent)?;
    let anchor = store
        .revisions(source, fixture)
        .map_err(|_| DrainError::Storage)?
        .pop()
        .ok_or(DrainError::Intent)?;
    let bytes = planner::encode_snapshot(&snapshot).map_err(|_| DrainError::Planner)?;
    let feedback = FinalizedFeedback {
        genesis: snapshot.genesis,
        program: market_client::ID.to_bytes(),
        source_anchor: SourceAnchor {
            cursor: projection.cursor,
            projection_digest: projection.digest,
        },
        context_slot: snapshot.context_slot,
        snapshot_digest: digest_bytes(&bytes),
        snapshot: bytes,
    };
    store
        .plan_and_apply_feedback(
            &feedback,
            &context.reducer,
            &anchor,
            PlannerPolicy {
                admission_window_slots: context.admission_window_slots,
            },
            flashpoint_keeper::store::PlanningClockBasis::RevisionClock,
        )
        .map_err(|_| DrainError::Planner)?;
    let overlay = store
        .runtime_overlay(source, fixture)
        .map_err(|_| DrainError::Storage)?
        .ok_or(DrainError::Planner)?;
    if !planner::decode_overlay(&overlay.bytes)
        .map_err(|_| DrainError::Planner)?
        .incidents
        .is_empty()
    {
        return Err(DrainError::Incident);
    }
    Ok(())
}
fn drain(args: Vec<OsString>) -> DrainResult<String> {
    let args = drain_args(args)?;
    let context = read_context(&args.context)?;
    // A restart opens an existing journal; it cannot bootstrap another chain.
    let meta = fs::symlink_metadata(&args.db).map_err(|_| DrainError::Storage)?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(DrainError::Storage);
    }
    let mut store = Store::open(&args.db).map_err(|_| DrainError::Storage)?;
    let req = request(&store, &context, args.intent)?;
    if args.rpc.genesis_hash().map_err(|_| DrainError::Chain)? != req.genesis {
        return Err(DrainError::Chain);
    }
    refresh(&mut store, &context, args.intent, &args.rpc)?;
    let intent = store
        .intent(args.intent)
        .map_err(|_| DrainError::Storage)?
        .ok_or(DrainError::Intent)?;
    let command = planner::decode_command(&intent.command).map_err(|_| DrainError::Intent)?;
    let packet = intent.signed.as_ref().ok_or(DrainError::Intent)?;
    let message = command_message(&command, &context.public, packet.blockhash)
        .map_err(|_| DrainError::Intent)?;
    let mut accounts =
        |store: &mut Store, intent: &flashpoint_keeper::store::Intent, floor: u64| {
            let mut current = request(store, &context, intent.id)
                .map_err(|_| flashpoint_keeper::sender::SenderError::InvalidIntent)?;
            current.observed_floor = current.observed_floor.max(floor);
            let snapshot = read_ready(&args.rpc, &current)
                .map_err(|_| flashpoint_keeper::sender::SenderError::InvalidStatus)?;
            apply_snapshot(store, &context, &snapshot)
                .map_err(|_| flashpoint_keeper::sender::SenderError::Ineligible)?;
            let command = planner::decode_command(&intent.command)
                .map_err(|_| flashpoint_keeper::sender::SenderError::InvalidIntent)?;
            let satisfied = reconcile::command_postcondition(&command, &snapshot)
                .map_err(|_| flashpoint_keeper::sender::SenderError::InvalidStatus)?;
            Ok(if satisfied {
                AccountEvidence::Satisfied {
                    context_slot: snapshot.context_slot,
                }
            } else {
                AccountEvidence::Pending
            })
        };
    let sent = Sender::new(&mut store, market_client::ID.to_bytes()).submit(
        args.intent,
        &message,
        &args.rpc,
        &mut accounts,
    );
    // A finalized signature bypasses the Sender account callback. Refresh also
    // after transport errors, preserving UNKNOWN and observing any actual effect.
    refresh(&mut store, &context, args.intent, &args.rpc)?;
    let outcome = match sent {
        Err(original @ SenderError::Rpc(RpcError::Remote(_))) => {
            // A remote refusal proves neither failure nor success. Reconcile
            // once after refresh; only the Sender's finalized proofs recover it.
            match Sender::new(&mut store, market_client::ID.to_bytes()).poll(
                args.intent,
                &message,
                &args.rpc,
                &mut accounts,
            ) {
                Ok(
                    outcome @ (SendOutcome::FinalizedSuccess
                    | SendOutcome::FinalizedAccountsSatisfied),
                ) => outcome,
                _ => return Err(DrainError::from(original)),
            }
        }
        result => result.map_err(DrainError::from)?,
    };
    Ok(format!("keeper drain: {outcome:?}"))
}
struct ApiArgs {
    db: PathBuf,
    context: PathBuf,
    bind: std::net::SocketAddr,
    web_origin: Option<String>,
}
fn api_args(args: Vec<OsString>) -> DrainResult<ApiArgs> {
    if !matches!(args.len(), 6 | 8) {
        return Err(DrainError::Arguments);
    }
    let mut fields = std::collections::BTreeMap::new();
    for pair in args.chunks_exact(2) {
        let name = pair[0].to_str().ok_or(DrainError::Arguments)?;
        if !matches!(name, "--db" | "--context" | "--bind" | "--web-origin")
            || fields.insert(name.to_owned(), pair[1].clone()).is_some()
        {
            return Err(DrainError::Arguments);
        }
    }
    if !["--bind", "--db", "--context"]
        .iter()
        .all(|name| fields.contains_key(*name))
    {
        return Err(DrainError::Arguments);
    }
    let web_origin = fields
        .get("--web-origin")
        .map(|value| -> DrainResult<String> {
            let origin = value.to_str().ok_or(DrainError::Arguments)?;
            LocalApi::validate_web_origin(origin).map_err(|_| DrainError::Arguments)?;
            Ok(origin.to_owned())
        })
        .transpose()?;
    let bind = LocalApi::validate_bind(fields["--bind"].to_str().ok_or(DrainError::Arguments)?)
        .map_err(|_| DrainError::Arguments)?;
    Ok(ApiArgs {
        db: PathBuf::from(&fields["--db"]),
        context: PathBuf::from(&fields["--context"]),
        bind,
        web_origin,
    })
}
fn api_cache(args: &ApiArgs) -> DrainResult<ProjectionCache> {
    let context = read_context(&args.context)?;
    let meta = fs::symlink_metadata(&args.db).map_err(|_| DrainError::Storage)?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(DrainError::Storage);
    }
    // The existing Store owns all journal/digest checks. Capture once and drop
    // its single-writer lock before opening the HTTP listener.
    let store = Store::open(&args.db).map_err(|_| DrainError::Storage)?;
    let cache = cache_from_store(&store, &context.reducer)?;
    drop(store);
    Ok(cache)
}
fn api(args: Vec<OsString>) -> DrainResult<()> {
    let args = api_args(args)?;
    let cache = api_cache(&args)?;
    let api = match args.web_origin {
        Some(origin) => {
            LocalApi::bind_wallet_auth(&args.bind.to_string(), cache, &origin, &args.db)
        }
        None => LocalApi::bind(&args.bind.to_string(), cache),
    }
    .map_err(|_| DrainError::Chain)?;
    let address = api.local_addr().map_err(|_| DrainError::Chain)?;
    println!("keeper api historical cache: {address}");
    std::io::Write::flush(&mut std::io::stdout()).map_err(|_| DrainError::Storage)?;
    loop {
        api.serve_one().map_err(|_| DrainError::Chain)?;
    }
}
struct ContainerArgs {
    db: PathBuf, context: PathBuf, bind: String, run_id: u64, match_id: String,
    web_origin: String, public_api_origin: Option<String>, genesis: [u8;32],
}
fn container_args(args: Vec<OsString>) -> DrainResult<ContainerArgs> {
    if !matches!(args.len(),16 | 18) { return Err(DrainError::Arguments); }
    let mut fields=std::collections::BTreeMap::new();
    for pair in args.chunks_exact(2) {
        let name=pair[0].to_str().ok_or(DrainError::Arguments)?;
        if !matches!(name,"--db"|"--context"|"--bind"|"--run-id"|"--match"|"--web-origin"|"--mode"|"--api-origin"|"--genesis")
            || fields.insert(name.to_owned(),pair[1].to_str().ok_or(DrainError::Arguments)?.to_owned()).is_some() {
            return Err(DrainError::Arguments);
        }
    }
    for name in ["--db","--context","--bind","--run-id","--match","--web-origin","--mode","--genesis"] {
        if !fields.contains_key(name) {return Err(DrainError::Arguments);}
    }
    // Fixed container-volume public files, no key path, home or env lookup.
    if fields["--db"] != "/data/fp005/keeper.db" || fields["--context"] != "/data/fp005/context.json" {
        return Err(DrainError::Arguments);
    }
    let raw_genesis=&fields["--genesis"];
    if raw_genesis.len()!=64 || !raw_genesis.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)) {
        return Err(DrainError::Arguments);
    }
    let mut genesis=[0;32];
    for (i,byte) in genesis.iter_mut().enumerate() {
        *byte=u8::from_str_radix(&raw_genesis[2*i..2*i+2],16).map_err(|_|DrainError::Arguments)?;
    }
    if genesis==[0;32] {return Err(DrainError::Arguments);}
    let run_id=fields["--run-id"].parse::<u64>().map_err(|_|DrainError::Arguments)?;
    if run_id==0 || run_id.to_string()!=fields["--run-id"] {return Err(DrainError::Arguments);}
    let match_id=&fields["--match"];
    if match_id.is_empty() || match_id.len()>80 || !match_id.bytes().all(|b|b.is_ascii_lowercase()||b.is_ascii_digit()||b==b'-') {
        return Err(DrainError::Arguments);
    }
    let bind:std::net::SocketAddr=fields["--bind"].parse().map_err(|_|DrainError::Arguments)?;
    if bind.to_string()!=fields["--bind"] || bind.port()==0 {return Err(DrainError::Arguments);}
    let public_api_origin=match fields["--mode"].as_str() {
        "local-only" if !fields.contains_key("--api-origin") => {
            LocalApi::validate_bind(&fields["--bind"]).map_err(|_|DrainError::Arguments)?;
            LocalApi::validate_web_origin(&fields["--web-origin"]).map_err(|_|DrainError::Arguments)?;
            None
        }
        "public-behind-edge" => {
            if !(LocalApi::validate_bind(&fields["--bind"]).is_ok()
                || bind.ip()==std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)) {return Err(DrainError::Arguments);}
            let api_origin=fields.get("--api-origin").ok_or(DrainError::Arguments)?;
            for origin in [&fields["--web-origin"],api_origin] {
                let domain=origin.strip_prefix("https://").ok_or(DrainError::Arguments)?;
                wallet_auth::Policy::public_behind_edge(origin,domain,wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
                    [1;32],market_client::ID.to_bytes()).map_err(|_|DrainError::Arguments)?;
            }
            Some(api_origin.clone())
        }
        _=>return Err(DrainError::Arguments),
    };
    Ok(ContainerArgs {db:fields["--db"].clone().into(),context:fields["--context"].clone().into(),
        bind:fields["--bind"].clone(),run_id,match_id:match_id.clone(),
        web_origin:fields["--web-origin"].clone(),public_api_origin,genesis})
}

struct ContainerSignals { previous: Vec<(libc::c_int,libc::sigaction)> }
static CONTAINER_STOP:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
extern "C" fn container_stop_signal(_:libc::c_int) {
    CONTAINER_STOP.store(true,std::sync::atomic::Ordering::Release);
}
impl ContainerSignals {
    fn install()->DrainResult<Self> {
        CONTAINER_STOP.store(false,std::sync::atomic::Ordering::Release);
        let mut owner=Self {previous:Vec::new()};
        for signal in [libc::SIGTERM,libc::SIGINT] {
            // POSIX fixed handler only stores an atomic flag. Original handlers
            // are restored by this same CLI owner on all returned paths.
            let mut action:libc::sigaction=unsafe {std::mem::zeroed()};
            action.sa_sigaction=container_stop_signal as usize;
            if unsafe {libc::sigemptyset(&mut action.sa_mask)}!=0 {return Err(DrainError::Storage);}
            let mut previous:libc::sigaction=unsafe {std::mem::zeroed()};
            if unsafe {libc::sigaction(signal,&action,&mut previous)}!=0 {return Err(DrainError::Storage);}
            owner.previous.push((signal,previous));
        }
        Ok(owner)
    }
}
impl Drop for ContainerSignals {
    fn drop(&mut self) {
        for (signal,previous) in self.previous.iter().rev() {
            unsafe {libc::sigaction(*signal,previous,std::ptr::null_mut());}
        }
    }
}
fn api_container(args:Vec<OsString>)->DrainResult<()> {
    use flashpoint_keeper::api::PublicBehindEdge;
    use flashpoint_keeper::public_replay::{Catalog,Manifest};
    let args=container_args(args)?;
    // The selected mode is fully parsed before every file read and listener.
    checked_path(&args.db).map_err(|_|DrainError::Storage)?;
    checked_path(&args.context).map_err(|_|DrainError::Context)?;
    let context=read_context(&args.context)?;
    let catalog=Catalog::from_bytes(&read_public(std::path::Path::new("research/fp005/catalog.json"))
        .map_err(|_|DrainError::Context)?).map_err(|_|DrainError::Context)?;
    let item=catalog.item(&args.match_id).map_err(|_|DrainError::Context)?;
    let path=PathBuf::from("research/fp005").join(&item.manifest);
    let manifest=Manifest::from_bytes(&read_public(&path).map_err(|_|DrainError::Context)?,item)
        .map_err(|_|DrainError::Context)?;
    let meta=fs::symlink_metadata(&args.db).map_err(|_|DrainError::Storage)?;
    if !meta.is_file() || meta.file_type().is_symlink() {return Err(DrainError::Storage);}
    let mut store=Store::open(&args.db).map_err(|_|DrainError::Storage)?;
    let result=(||->DrainResult<()> {
        let run=store.demo_run(args.run_id).map_err(|_|DrainError::Context)?.ok_or(DrainError::Context)?;
        if store.chain_binding().map_err(|_|DrainError::Storage)? != Some((args.genesis,market_client::ID.to_bytes()))
            || run.operator!=context.public.admin || run.match_id!=args.match_id || context.reducer!=manifest.config(run.fixture) {return Err(DrainError::Context);}
        let cache=cache_from_store(&store,&context.reducer)?;
        store.initialize_container_identity().map_err(|_|DrainError::Storage)?;
        let api=match &args.public_api_origin {
            Some(api_origin)=> {
                let domain=args.web_origin.strip_prefix("https://").ok_or(DrainError::Arguments)?;
                let profile=PublicBehindEdge::new(&args.bind,&args.web_origin,domain,
                    wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,api_origin,&store).map_err(|_|DrainError::Arguments)?;
                LocalApi::bind_public_behind_edge(profile,cache)
            }
            None=>LocalApi::bind_wallet_auth_with_store(&args.bind,cache,&args.web_origin,&store),
        }.map_err(|_|DrainError::Chain)?
            .with_container_readiness(args.run_id,manifest.clone()).map_err(|_|DrainError::Context)?;
        let _signals=ContainerSignals::install()?;
        println!("{}",serde_json::json!({"schema":"fp005.container-listener/v1",
            "mode":if args.public_api_origin.is_some(){"public-behind-edge"}else{"local-only"},
            "readiness":"/health/container","readiness_admitted":false}));
        std::io::Write::flush(&mut std::io::stdout()).map_err(|_|DrainError::Storage)?;
        while !CONTAINER_STOP.load(std::sync::atomic::Ordering::Acquire) {
            if !api.serve_ready_with_store(&mut store).map_err(|_|DrainError::Chain)? {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        drop(api);
        Ok(())
    })();
    let closed=store.close_container_runtime().map_err(|_|DrainError::Storage);
    if closed.is_ok() {
        println!("{}",serde_json::json!({"schema":"fp005.container-stopped/v1",
            "sqlite_closed":true,"writer_unlocked":true,"work_succeeded":result.is_ok()}));
        std::io::Write::flush(&mut std::io::stdout()).map_err(|_|DrainError::Storage)?;
    }
    // Preserve the original work refusal even when close also refuses.
    match (result,closed) {(Err(error),_)=>Err(error),(Ok(()),close)=>close}
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    if command.as_deref() == Some(std::ffi::OsStr::new("api-container")) {
        if let Err(error) = api_container(args.collect()) {
            eprintln!("keeper api container refused: {error}");
            std::process::exit(1);
        }
        return;
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("api-local-rehearsal")) {
        if let Err(error) = api_local_rehearsal(args.collect()) {
            eprintln!("keeper api local rehearsal refused: {error}");
            std::process::exit(1);
        }
        return;
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("api")) {
        if let Err(error) = api(args.collect()) {
            eprintln!("keeper api refused: {error}");
            std::process::exit(1);
        }
        return;
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("index")) {
        if let Err(error) = flashpoint_keeper::indexer::run::cli(args.collect()) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("replay-public")) {
        match public_args(args.collect()).and_then(public_run) {
            Ok(report) => println!("{report}"),
            Err(error) => {
                eprintln!("public reconstruction refused: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("bonus")) {
        use flashpoint_keeper::bonus::cli::{cli, CliEnd};
        match cli(args.collect()) {
            CliEnd::Report { line, failed } => {
                println!("{line}");
                if failed {
                    std::process::exit(1);
                }
            }
            CliEnd::Refused(refusal) => {
                eprintln!("{refusal}");
                std::process::exit(1);
            }
        }
        return;
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("drain")) {
        match drain(args.collect()) {
            Ok(summary) => println!("{summary}"),
            Err(error) => {
                eprintln!("keeper drain refused: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    match flashpoint_keeper::replay::run_cli(std::env::args_os().skip(1)) {
        Ok(report) => match serde_json::to_string(&report) {
            Ok(aggregate) => println!("{aggregate}"),
            Err(_) => {
                eprintln!("native replay refused: Storage");
                std::process::exit(1);
            }
        },
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod drain_tests {
    use super::*;
    use flashpoint_keeper::{rpc::RpcError, sender::SenderError, store::StoreError};
    use market_client::transaction::LegacyBuildError;
    use std::time::Duration;
    fn assert_sender_diagnostic(error: SenderError, category: &str) {
        let error = DrainError::from(error);
        let expected = format!("keeper drain refused: Sender({category})");
        assert_eq!(format!("keeper drain refused: {error}"), expected);
        assert_eq!(format!("keeper drain refused: {error}"), expected);
        assert_eq!(format!("{error:?}"), format!("Sender({category})"));
    }
    #[test]
    fn sender_diagnostic_distinguishes_every_refusal_category() {
        for (error, category) in [
            (
                SenderError::Store(StoreError("PRIVATE_STORE_SENTINEL".into())),
                "Store",
            ),
            (
                SenderError::Packet(LegacyBuildError::UnknownCuShape(
                    "PRIVATE_PACKET_SENTINEL".into(),
                )),
                "Packet",
            ),
            (SenderError::Rpc(RpcError::Timeout), "Rpc(Timeout)"),
            (SenderError::InvalidIntent, "InvalidIntent"),
            (SenderError::ChainMismatch, "ChainMismatch"),
            (SenderError::Ineligible, "Ineligible"),
            (SenderError::PacketMetadata, "PacketMetadata"),
            (SenderError::StaleContext, "StaleContext"),
            (SenderError::InvalidStatus, "InvalidStatus"),
            (SenderError::ReceiptMismatch, "ReceiptMismatch"),
        ] {
            assert_sender_diagnostic(error, category);
        }
    }
    #[test]
    fn sender_diagnostic_distinguishes_every_rpc_category_and_numeric_code() {
        for (error, category) in [
            (RpcError::InvalidEndpoint, "Rpc(InvalidEndpoint)"),
            (RpcError::InvalidLimits, "Rpc(InvalidLimits)"),
            (RpcError::InvalidInput, "Rpc(InvalidInput)"),
            (RpcError::Timeout, "Rpc(Timeout)"),
            (RpcError::Io, "Rpc(Io)"),
            (RpcError::HttpStatus(503), "Rpc(HttpStatus(503))"),
            (RpcError::HttpFraming, "Rpc(HttpFraming)"),
            (RpcError::LimitExceeded, "Rpc(LimitExceeded)"),
            (RpcError::InvalidJson, "Rpc(InvalidJson)"),
            (RpcError::InvalidResponse, "Rpc(InvalidResponse)"),
            (RpcError::StaleContext, "Rpc(StaleContext)"),
            (RpcError::Remote(-32002), "Rpc(Remote(-32002))"),
        ] {
            assert_sender_diagnostic(SenderError::Rpc(error), category);
        }
    }
    #[test]
    fn sender_diagnostic_keeps_nested_private_payloads_opaque() {
        for nested in [
            LegacyBuildError::UnknownCuShape("PRIVATE_SHAPE_SENTINEL".into()),
            LegacyBuildError::Signing(solana_signer::SignerError::Custom(
                "PRIVATE_SIGNER_SENTINEL".into(),
            )),
            LegacyBuildError::Serialization(Box::new(bincode::ErrorKind::Custom(
                "PRIVATE_SERIALIZATION_SENTINEL".into(),
            ))),
            LegacyBuildError::Deserialization(Box::new(bincode::ErrorKind::Custom(
                "PRIVATE_DESERIALIZATION_SENTINEL".into(),
            ))),
        ] {
            assert_sender_diagnostic(SenderError::Packet(nested), "Packet");
        }
        assert_sender_diagnostic(
            SenderError::Store(StoreError("PRIVATE_STORE_SENTINEL".into())),
            "Store",
        );
    }
    #[test]
    fn sender_diagnostic_preserves_original_error_while_redacting_both_formats() {
        let sentinel = "PRIVATE_ORIGINAL_ERROR_SENTINEL";
        let store = DrainError::from(SenderError::Store(StoreError(sentinel.into())));
        let packet = DrainError::from(SenderError::Packet(LegacyBuildError::UnknownCuShape(
            sentinel.into(),
        )));
        for error in [&store, &packet] {
            assert!(!error.to_string().contains(sentinel));
            assert!(!format!("{error:?}").contains(sentinel));
        }
        match &store {
            DrainError::Sender(SenderError::Store(error)) => {
                assert_eq!(error.0, sentinel);
            }
            _ => panic!("original Store error category was replaced"),
        }
        match &packet {
            DrainError::Sender(SenderError::Packet(LegacyBuildError::UnknownCuShape(error))) => {
                assert_eq!(error, sentinel);
            }
            _ => panic!("original Packet error category was replaced"),
        }
    }
    #[test]
    fn finalized_wait_retries_only_pending_context_and_keeps_the_request_floor() {
        let mut floors = Vec::new();
        let floor = 99;
        let value = wait_context(Duration::from_secs(1), || {
            floors.push(floor);
            if floors.len() < 3 {
                Err(reconcile::ReconcileError::ContextPending)
            } else {
                Ok(floor)
            }
        })
        .unwrap();
        assert_eq!(value, 99);
        assert_eq!(floors, vec![99, 99, 99]);
        for error in [
            reconcile::ReconcileError::Rpc,
            reconcile::ReconcileError::Chain,
            reconcile::ReconcileError::Identity,
            reconcile::ReconcileError::Regression,
        ] {
            let mut calls = 0;
            let result: reconcile::Result<u64> = wait_context(Duration::from_secs(1), || {
                calls += 1;
                Err(error)
            });
            assert_eq!(result, Err(error));
            assert_eq!(calls, 1);
        }
    }
    #[test]
    fn finalized_wait_exhaustion_stays_pending_without_lowering_finality() {
        let mut calls = 0;
        let result: reconcile::Result<u64> = wait_context(Duration::ZERO, || {
            calls += 1;
            Err(reconcile::ReconcileError::ContextPending)
        });
        assert_eq!(result, Err(reconcile::ReconcileError::ContextPending));
        assert_eq!(calls, 1);
    }
}

#[cfg(test)]
mod public_cli_tests {
    use super::*;
    fn argv(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }
    const VALID: &[&str] = &[
        "--catalog",
        "research/fp005/catalog.json",
        "--match",
        "england-argentina-2026",
        "--run-id",
        "1",
        "--expect",
        "research/fp005/replay-expectations.json",
        "--check",
    ];
    #[test]
    fn public_check_cannot_open_persistent_database() {
        let args = public_args(argv(VALID)).unwrap();
        assert!(args.check);
        assert!(args.database.is_none());
        let mut invalid = argv(VALID);
        invalid.extend(argv(&["--database", ".local/fp005/runs.db"]));
        assert!(public_args(invalid).is_err());
    }
    #[test]
    fn private_arbitrary_or_traversal_input_paths_rejected_before_read() {
        for path in [
            ".env",
            "/tmp/catalog.json",
            "research/fp005/../catalog.json",
            "research/fp005/.env",
            "https://example.org/catalog.json",
        ] {
            let mut invalid = argv(VALID);
            invalid[1] = OsString::from(path);
            assert!(public_args(invalid).is_err());
        }
        let mut invalid = argv(VALID);
        invalid[7] = OsString::from(".local/keys/wallet.json");
        assert!(public_args(invalid).is_err());
    }
    #[test]
    fn malformed_run_match_duplicate_or_unknown_arguments_rejected() {
        for run in ["0", "-1", "01", "18446744073709551616"] {
            let mut invalid = argv(VALID);
            invalid[5] = OsString::from(run);
            assert!(public_args(invalid).is_err());
        }
        let mut invalid = argv(VALID);
        invalid.extend(argv(&["--run-id", "2"]));
        assert!(public_args(invalid).is_err());
        let mut invalid = argv(VALID);
        invalid.push(OsString::from("--rpc"));
        assert!(public_args(invalid).is_err());
        let mut invalid = argv(VALID);
        invalid[3] = OsString::from("../.env");
        assert!(public_args(invalid).is_err());
    }
    #[test]
    fn public_reader_refuses_private_and_unbounded_paths() {
        for path in [
            ".env",
            ".local/keys/wallet.json",
            "research/fp005/../catalog.json",
            "/tmp/catalog.json",
            "research/fp005/reconstructions/.env",
        ] {
            assert!(read_public(std::path::Path::new(path)).is_err());
        }
    }
    #[test]
    fn ordinary_check_does_not_request_tracked_report_rewrite() {
        assert!(!public_args(argv(VALID)).unwrap().write_report);
        let mut args = argv(VALID);
        args.extend(argv(&[
            "--write-report",
            "reports/fp005/public_replay.json",
        ]));
        assert!(public_args(args).unwrap().write_report);
        let mut args = argv(VALID);
        args.extend(argv(&["--write-report", ".env"]));
        assert!(public_args(args).is_err());
    }
    #[test]
    fn restart_reuses_exact_source_journal_and_new_run_gets_new_once_keys() {
        use flashpoint_keeper::public_replay::{replay_preview, Catalog, Manifest};
        let catalog =
            Catalog::from_bytes(include_bytes!("../../../research/fp005/catalog.json")).unwrap();
        let item = catalog.item("england-argentina-2026").unwrap();
        let manifest = Manifest::from_bytes(
            include_bytes!("../../../research/fp005/reconstructions/england-argentina-2026.json"),
            item,
        )
        .unwrap();
        let scratch = PublicScratch::new().unwrap();
        let mut store = Store::open(scratch.db()).unwrap();
        let fixture = store
            .reserve_demo_run(&manifest.match_id, manifest.archive_digest, 1)
            .unwrap();
        let preview = replay_preview(&manifest, fixture).unwrap();
        persist_public(&mut store, &preview).unwrap();
        let original = store.projection(7, fixture).unwrap().unwrap();
        drop(store);
        let mut store = Store::open(scratch.db()).unwrap();
        assert_eq!(
            store
                .reserve_demo_run(&manifest.match_id, manifest.archive_digest, 1)
                .unwrap(),
            fixture
        );
        persist_public(&mut store, &preview).unwrap();
        assert_eq!(store.revisions(7, fixture).unwrap().len(), 12);
        assert_eq!(store.projection(7, fixture).unwrap().unwrap(), original);
        let next = store
            .reserve_demo_run(&manifest.match_id, manifest.archive_digest, 2)
            .unwrap();
        assert_ne!(next, fixture);
        let second = replay_preview(&manifest, next).unwrap();
        assert_ne!(second.state.birth_trace[0], preview.state.birth_trace[0]);
        persist_public(&mut store, &second).unwrap();
        assert_eq!(store.revisions(7, next).unwrap().len(), 12);
    }
}

#[cfg(test)]
mod api_tests {
    use super::*;
    fn args(bind: &str) -> Vec<OsString> {
        [
            "--db",
            "missing.sqlite",
            "--context",
            "missing-public.json",
            "--bind",
            bind,
        ]
        .into_iter()
        .map(OsString::from)
        .collect()
    }
    #[test]
    fn api_arguments_are_explicit_pure_and_literal_loopback_only() {
        for bind in ["127.0.0.1:0", "[::1]:80"] {
            assert!(api_args(args(bind)).is_ok());
        }
        for bind in [
            "localhost:80",
            "0.0.0.0:80",
            "127.0.0.2:80",
            "[::]:80",
            "http://127.0.0.1:80",
        ] {
            assert!(matches!(api_args(args(bind)), Err(DrainError::Arguments)));
        }
        let mut missing = args("127.0.0.1:0");
        missing.truncate(4);
        assert!(matches!(api_args(missing), Err(DrainError::Arguments)));
        let mut duplicate = args("127.0.0.1:0");
        duplicate[2] = "--db".into();
        assert!(matches!(api_args(duplicate), Err(DrainError::Arguments)));
        let mut extra = args("127.0.0.1:0");
        extra.extend(["--rpc".into(), "http://127.0.0.1:8899".into()]);
        assert!(matches!(api_args(extra), Err(DrainError::Arguments)));
    }
    #[test]
    fn api_web_origin_is_optional_and_validated_before_any_input_read() {
        let mut valid = args("127.0.0.1:0");
        valid.extend(["--web-origin".into(), "http://127.0.0.1:4173".into()]);
        assert!(api_args(valid).is_ok());
        for origin in [
            "null",
            "*",
            "http://localhost:4173",
            "https://127.0.0.1:4173",
            "http://127.0.0.1:0",
            "http://127.0.0.1:65536",
            "http://127.0.0.1:04173",
            "http://127.0.0.1:4173/",
            "http://user@127.0.0.1:4173",
            "http://127.0.0.1:4173?q=1",
            "http://127.0.0.1:4173#x",
        ] {
            let mut values = args("127.0.0.1:0");
            values.extend(["--web-origin".into(), origin.into()]);
            assert!(
                matches!(api(values), Err(DrainError::Arguments)),
                "{origin}"
            );
        }
    }
}

#[cfg(test)]
mod container_cli_controls {
    use super::*;
    fn args(mode:&str)->Vec<OsString> {
        let mut args=vec!["--db","/data/fp005/keeper.db","--context","/data/fp005/context.json",
            "--bind","127.0.0.1:8090","--run-id","1","--match","england-argentina-2026",
            "--web-origin","http://127.0.0.1:4173","--mode",mode];
        if mode=="public-behind-edge" {args[11]="https://web.example";args.extend(["--api-origin","https://api.example"]);}
        let mut args:Vec<OsString>=args.into_iter().map(Into::into).collect();
        args.extend(["--genesis".into(),"11".repeat(32).into()]);args
    }
    #[test]
    fn container_modes_and_exact_public_origin() {
        assert!(container_args(args("local-only")).is_ok());
        assert!(container_args(args("public-behind-edge")).is_ok());
        let mut public=args("public-behind-edge");public[5]="0.0.0.0:8090".into();
        assert!(container_args(public.clone()).is_ok());
        for value in ["*","http://web.example","https://web.example/","https://user@web.example"] {
            let mut changed=public.clone();changed[11]=value.into();assert!(container_args(changed).is_err());
        }
        let mut local=args("local-only");local[5]="0.0.0.0:8090".into();assert!(container_args(local).is_err());
    }
    #[test]
    fn container_invalid_args_refuse_before_public_file_read() {
        for (index,value) in [(1,"/tmp/keeper.db"),(3,"/home/context.json"),(7,"0"),(7,"01"),(13,"auto"),(5,"127.0.0.1:0")] {
            let mut changed=args("local-only");changed[index]=value.into();
            assert!(matches!(api_container(changed),Err(DrainError::Arguments)));
        }
        let mut duplicate=args("public-behind-edge");duplicate.extend(["--mode".into(),"public-behind-edge".into()]);
        assert!(container_args(duplicate).is_err());
        for value in ["00".repeat(32),"11".repeat(31),"AA".repeat(32)] {
            let mut changed=args("local-only");changed[15]=value.into();
            assert!(matches!(api_container(changed),Err(DrainError::Arguments)));
        }
    }
}
