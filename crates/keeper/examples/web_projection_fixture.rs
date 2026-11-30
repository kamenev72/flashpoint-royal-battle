//! Synthetic browser fixture using the actual immutable projection and transport.
#[path = "../tests/indexer_api.rs"]
#[allow(dead_code, unused_imports)]
mod native_outcomes;
#[path = "../tests/common/web_projection.rs"]
mod web_projection;

use flashpoint_keeper::indexer::{
    accounting::{AccountingProjection, Availability, UnavailableReason},
    read_api::{AnalyticsView, FinancialReadModel, ReadPeriod},
};
use flashpoint_keeper::{api::LocalApi, store::Store};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, Read, Write},
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cache = web_projection::cache();
    if args == ["--dump-fixture"] {
        io::stdout().write_all(cache.markets_json())?;
        println!();
        return Ok(());
    }
    let origin = "http://127.0.0.1:4173";
    if args.len() == 3 && args[0] == "--outcomes" && args[1] == "--auth-store" {
        if args[2].is_empty() || !Path::new(&args[2]).is_absolute() {
            return Err("unsupported synthetic fixture argument".into());
        }
        let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
        let (model, market_id, wallet) =
            native_outcomes::outcome_wire_conformance_model_at(now, false);
        let binding = model
            .wallet_analytics([20; 32], AnalyticsView::Summary, ReadPeriod::AllTime)?
            .binding;
        let decode = |value: Option<String>| -> Result<[u8; 32], Box<dyn std::error::Error>> {
            Ok(
                bs58::decode(value.ok_or("synthetic model binding unavailable")?)
                    .into_vec()?
                    .try_into()
                    .map_err(|_| "synthetic model binding unavailable")?,
            )
        };
        let mut store = Store::open(Path::new(&args[2]))?;
        store.bind_chain(decode(binding.genesis)?, decode(binding.program)?)?;
        store.migrate_social()?;
        let mut api = LocalApi::bind_wallet_auth_with_store("127.0.0.1:0", cache, origin, &store)?
            .with_financial_model(model);
        println!(
            "{}",
            serde_json::json!({
                "url":format!("http://{}",api.local_addr()?),"origin":origin,
                "evidence_class":"simulated","market_id":market_id,"wallet":wallet,
            })
        );
        io::stdout().flush()?;
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Command {
            command: String,
            sequence: u8,
        }
        let (send, receive) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let stdin = io::stdin();
            let mut input = stdin.lock();
            loop {
                let mut line = Vec::new();
                // Includes the newline; also bounds an unterminated command.
                let read = (&mut input).take(1025).read_until(b'\n', &mut line);
                if matches!(read, Ok(0)) {
                    break;
                }
                let command = if read.is_ok() && line.len() <= 1024 && line.ends_with(b"\n") {
                    serde_json::from_slice::<Command>(&line).ok()
                } else {
                    None
                };
                if send.send(command).is_err() {
                    break;
                }
                // Keep this single reader blocked after the first command.
            }
        });
        let mut refreshed = false;
        loop {
            match receive.try_recv() {
                Ok(Some(command))
                    if !refreshed && command.command == "refresh" && command.sequence == 1 =>
                {
                    let (model, _, _) =
                        native_outcomes::outcome_wire_conformance_model_at(now, true);
                    api.replace_financial_model(model)?;
                    refreshed = true;
                    println!(
                        "{}",
                        serde_json::json!({"command":"refresh","sequence":1,"status":"ready"})
                    );
                    io::stdout().flush()?;
                }
                Ok(_) => return Err("synthetic fixture command refused".into()),
                Err(mpsc::TryRecvError::Empty | mpsc::TryRecvError::Disconnected) => {}
            }
            // Store stays on this thread; replacement follows completed connections.
            if !api.serve_ready_with_store(&mut store)? {
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
    if args == ["--outcomes"] {
        let (model, market_id, wallet) = native_outcomes::outcome_wire_model();
        let api = LocalApi::bind_browser("127.0.0.1:0", cache, origin)?.with_financial_model(model);
        println!(
            "{}",
            serde_json::json!({
                "url":format!("http://{}",api.local_addr()?),"origin":origin,
                "evidence_class":"simulated","market_id":market_id,"wallet":wallet,
            })
        );
        io::stdout().flush()?;
        loop {
            api.serve_one()?;
        }
    }

    let (api, ready) = if args.is_empty() {
        let api = LocalApi::bind_browser("127.0.0.1:0", cache, origin)?;
        let ready = serde_json::json!({
            "url": format!("http://{}", api.local_addr()?),
            "origin": origin,
            "evidence_class": "simulated",
        });
        (api, ready)
    } else {
        if args.len() != 6 {
            return Err("unsupported synthetic fixture argument".into());
        }
        let mut fields = BTreeMap::new();
        for pair in args.chunks_exact(2) {
            if !matches!(
                pair[0].as_str(),
                "--auth-store" | "--auth-genesis" | "--web-origin"
            ) || pair[1].is_empty()
                || fields.insert(pair[0].as_str(), pair[1].as_str()).is_some()
            {
                return Err("unsupported synthetic fixture argument".into());
            }
        }
        let origin = *fields
            .get("--web-origin")
            .ok_or("missing synthetic fixture argument")?;
        // Validate all public policy bytes before opening or creating the Store.
        LocalApi::validate_web_origin(origin)?;
        let genesis_text = *fields
            .get("--auth-genesis")
            .ok_or("missing synthetic fixture argument")?;
        let genesis: [u8; 32] = bs58::decode(genesis_text)
            .into_vec()
            .map_err(|_| "invalid public genesis")?
            .try_into()
            .map_err(|_| "invalid public genesis")?;
        if bs58::encode(genesis).into_string() != genesis_text {
            return Err("invalid public genesis".into());
        }
        let path = Path::new(
            *fields
                .get("--auth-store")
                .ok_or("missing synthetic fixture argument")?,
        );
        let mut store = Store::open(path).map_err(|_| "synthetic auth storage unavailable")?;
        // bind_chain compares an existing immutable binding; it never resets it.
        store
            .bind_chain(genesis, market_client::ID.to_bytes())
            .map_err(|_| "synthetic auth binding unavailable")?;
        drop(store);
        let api = LocalApi::bind_wallet_auth("127.0.0.1:0", cache, origin, path)?;
        let ready = serde_json::json!({
            "url":format!("http://{}",api.local_addr()?),"origin":origin,
            "evidence_class":"simulated","auth_enabled":true,
            "genesis":genesis_text,"program":market_client::ID.to_string()
        });
        (api, ready)
    };
    // The browser fixture owns no committed event/census/vault proof. Exercise
    // the public financial transport with explicit unavailable values, never
    // manufacture zero balances or price history from illustrative UI data.
    let api = api.with_financial_model(FinancialReadModel::from_projection(
        AccountingProjection {
            as_of: 0,
            availability: Availability::Unavailable(vec![
                UnavailableReason::UnknownOrigin,
                UnavailableReason::MissingConservation,
            ]),
            markets: BTreeMap::new(),
            positions: BTreeMap::new(),
            referrers: BTreeMap::new(),
            subjects: BTreeMap::new(),
            missing_prefix: BTreeMap::new(),
            analytics: Default::default(),
        },
        1_800_000_000,
    )?);
    println!("{ready}");
    io::stdout().flush()?;
    loop {
        api.serve_one()?;
    }
}
