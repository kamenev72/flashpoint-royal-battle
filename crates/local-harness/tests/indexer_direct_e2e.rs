//! Direct calls use the shared RAM signing port, never a gateway or test ingestion.
#[path = "common/indexer_fixture.rs"]
mod indexer_fixture;

use anchor_lang::{AccountSerialize, InstructionData};
use base64::{engine::general_purpose::STANDARD, Engine};
use indexer_fixture::*;
use market_client::{instruction, state};
use serde_json::{json, Value};
use solana_keypair::Keypair;
use solana_message::VersionedMessage;
use solana_signer::Signer;
use solana_transaction::versioned::VersionedTransaction;

mod synthetic_controls {
    use super::*;
    use anchor_lang::{AccountDeserialize, AnchorSerialize, Discriminator};
    use flashpoint_keeper::{
        indexer::{
            accounting::AccountingProjection,
            store::{IndexBatch, IndexBinding, IndexSnapshot, ReceiptInput},
            ReceiptContext,
        },
        rpc::Commitment,
        store::Store,
    };
    use std::{
        cell::Cell,
        collections::VecDeque,
        io::{self, Cursor, Read},
        rc::Rc,
        time::Duration,
    };

    const HTTP_PRIVATE_MARKER: &str = "private-http-fixture-marker";

    struct HttpTimedReader {
        chunks: VecDeque<(Duration, Vec<u8>)>,
        elapsed: Rc<Cell<Duration>>,
        timeout: Option<Duration>,
        timeouts: Vec<Duration>,
        reads: usize,
    }
    impl HttpTimedReader {
        fn new(chunks: Vec<(Duration, Vec<u8>)>, elapsed: Rc<Cell<Duration>>) -> Self {
            Self {
                chunks: chunks.into(),
                elapsed,
                timeout: None,
                timeouts: Vec::new(),
                reads: 0,
            }
        }
    }
    impl HttpResponseRead for HttpTimedReader {
        fn set_response_timeout(&mut self, timeout: Duration) -> io::Result<()> {
            assert!(!timeout.is_zero());
            self.timeout = Some(timeout);
            self.timeouts.push(timeout);
            Ok(())
        }
    }
    impl Read for HttpTimedReader {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            self.reads += 1;
            let Some((delay, bytes)) = self.chunks.front_mut() else {
                return Ok(0);
            };
            let timeout = self
                .timeout
                .expect("deadline adapter configures every read");
            if *delay > timeout {
                self.elapsed.set(self.elapsed.get() + timeout);
                return Err(io::Error::new(io::ErrorKind::TimedOut, HTTP_PRIVATE_MARKER));
            }
            self.elapsed.set(self.elapsed.get() + *delay);
            *delay = Duration::ZERO;
            let count = output.len().min(bytes.len());
            output[..count].copy_from_slice(&bytes[..count]);
            bytes.drain(..count);
            if bytes.is_empty() {
                self.chunks.pop_front();
            }
            Ok(count)
        }
    }

    struct HttpFaultReader {
        bytes: Cursor<Vec<u8>>,
        fault: fn() -> io::Error,
    }
    impl Read for HttpFaultReader {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            if self.bytes.position() < self.bytes.get_ref().len() as u64 {
                self.bytes.read(output)
            } else {
                Err((self.fault)())
            }
        }
    }
    fn http_frame(body: &[u8], declared: usize) -> Vec<u8> {
        let mut bytes = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {declared}\r\nX-Fixture: {HTTP_PRIVATE_MARKER}\r\n\r\n"
        )
        .into_bytes();
        bytes.extend_from_slice(body);
        bytes
    }
    fn assert_http_metadata(metadata: &Value, outcome: &str, retained: usize) {
        assert_eq!(metadata["outcome"], outcome);
        assert_eq!(metadata["read_bytes"], retained);
        assert_eq!(metadata["request_ordinal"], 7);
        assert!(metadata["elapsed_read_us"].as_u64().is_some());
        assert!(metadata["unix_ms"].is_null() || metadata["unix_ms"].as_u64().is_some());
        let fields = metadata.as_object().unwrap();
        let expected = [
            "actual_length",
            "declared_length",
            "elapsed_read_us",
            "header_boundary_offset",
            "header_boundary_present",
            "io_error_kind",
            "outcome",
            "raw_os_error",
            "read_bytes",
            "request_ordinal",
            "route_class",
            "status",
            "unix_ms",
        ];
        assert_eq!(fields.len(), expected.len());
        assert!(fields.keys().all(|name| expected.contains(&name.as_str())));
        assert!(!metadata.to_string().contains(HTTP_PRIVATE_MARKER));
        assert!(!metadata.to_string().contains("placeholder"));
    }

    #[test]
    fn http_response_delayed_first_frame_uses_observation_horizon() {
        let body = br#"{"ok":true}"#;
        let bytes = http_frame(body, body.len());
        let elapsed = Rc::new(Cell::new(Duration::ZERO));
        let mut reader = HttpTimedReader::new(
            vec![(Duration::from_millis(3_348), bytes.clone())],
            elapsed.clone(),
        );
        let (result, metadata) = read_http_response_with_budget(
            &mut reader,
            "/health",
            7,
            HTTP_OBSERVATION_HORIZON,
            || elapsed.get(),
        );
        assert_eq!(result, Ok(json!({"ok": true})));
        assert_http_metadata(&metadata, "ok", bytes.len());
    }

    #[test]
    fn http_response_old_two_second_policy_times_out_before_first_frame() {
        let body = br#"{"ok":true}"#;
        let elapsed = Rc::new(Cell::new(Duration::ZERO));
        let mut reader = HttpTimedReader::new(
            vec![(Duration::from_millis(3_348), http_frame(body, body.len()))],
            elapsed.clone(),
        );
        let (result, metadata) = read_http_response_with_budget(
            &mut reader,
            "/health",
            7,
            Duration::from_secs(2),
            || elapsed.get(),
        );
        assert_eq!(result, Err("api_response"));
        assert_http_metadata(&metadata, "api_response", 0);
        assert_eq!(metadata["io_error_kind"], "TimedOut");
        assert_eq!(reader.reads, 1);
        assert_eq!(elapsed.get(), Duration::from_secs(2));
    }

    #[test]
    fn http_response_chunk_dribble_cannot_renew_absolute_horizon() {
        let body = br#"{"ok":true}"#;
        let bytes = http_frame(body, body.len());
        let elapsed = Rc::new(Cell::new(Duration::ZERO));
        let mut reader = HttpTimedReader::new(
            vec![
                (Duration::from_secs(30), bytes[..1].to_vec()),
                (Duration::from_secs(31), bytes[1..].to_vec()),
            ],
            elapsed.clone(),
        );
        let (result, metadata) = read_http_response_with_budget(
            &mut reader,
            "/health",
            7,
            Duration::from_secs(60),
            || elapsed.get(),
        );
        assert_eq!(result, Err("api_response"));
        assert_http_metadata(&metadata, "api_response", 1);
        assert_eq!(metadata["io_error_kind"], "TimedOut");
        assert_eq!(reader.reads, 2);
        assert_eq!(
            reader.timeouts,
            [Duration::from_secs(60), Duration::from_secs(30)]
        );
        assert_eq!(elapsed.get(), Duration::from_secs(60));
    }

    #[test]
    fn http_response_remaining_timeout_decreases_for_every_chunk_and_eof() {
        let body = br#"{"ok":true}"#;
        let bytes = http_frame(body, body.len());
        let elapsed = Rc::new(Cell::new(Duration::ZERO));
        let mut reader = HttpTimedReader::new(
            vec![
                (Duration::from_secs(1), bytes[..1].to_vec()),
                (Duration::from_secs(1), bytes[1..2].to_vec()),
                (Duration::ZERO, bytes[2..].to_vec()),
            ],
            elapsed.clone(),
        );
        let (result, metadata) = read_http_response_with_budget(
            &mut reader,
            "/health",
            7,
            Duration::from_secs(60),
            || elapsed.get(),
        );
        assert_eq!(result, Ok(json!({"ok": true})));
        assert_http_metadata(&metadata, "ok", bytes.len());
        assert_eq!(reader.timeouts.len(), reader.reads);
        assert_eq!(
            reader.timeouts[..2],
            [Duration::from_secs(60), Duration::from_secs(59)]
        );
        assert!(reader.timeouts[2..]
            .iter()
            .all(|timeout| *timeout == Duration::from_secs(58)));
    }

    #[test]
    fn http_response_expired_horizon_prevents_first_read() {
        let elapsed = Rc::new(Cell::new(Duration::from_secs(60)));
        let mut reader = HttpTimedReader::new(
            vec![(Duration::ZERO, http_frame(b"{}", 2))],
            elapsed.clone(),
        );
        let (result, metadata) = read_http_response_with_budget(
            &mut reader,
            "/health",
            7,
            Duration::from_secs(60),
            || elapsed.get(),
        );
        assert_eq!(result, Err("api_response"));
        assert_http_metadata(&metadata, "api_response", 0);
        assert_eq!(metadata["io_error_kind"], "TimedOut");
        assert_eq!(reader.reads, 0);
        assert!(reader.timeouts.is_empty());
    }

    #[test]
    fn http_response_setup_elapsed_is_part_of_observation_horizon() {
        let elapsed = Rc::new(Cell::new(Duration::from_secs(4)));
        let body = br#"{"ok":true}"#;
        let bytes = http_frame(body, body.len());
        let mut reader = HttpTimedReader::new(
            vec![
                (Duration::from_millis(3_348), bytes[..1].to_vec()),
                (Duration::ZERO, bytes[1..].to_vec()),
            ],
            elapsed.clone(),
        );
        let (result, metadata) = read_http_response_with_budget(
            &mut reader,
            "/health",
            7,
            Duration::from_secs(60),
            || elapsed.get(),
        );
        assert_eq!(result, Ok(json!({"ok": true})));
        assert_http_metadata(&metadata, "ok", bytes.len());
        assert_eq!(reader.timeouts.len(), reader.reads);
        assert_eq!(reader.timeouts[0], Duration::from_secs(56));
        assert!(reader.timeouts[1..]
            .iter()
            .all(|timeout| *timeout == Duration::from_millis(52_652)));
    }

    #[test]
    fn http_response_empty_timeout_retains_only_safe_error_metadata() {
        let reader = HttpFaultReader {
            bytes: Cursor::new(Vec::new()),
            fault: || io::Error::new(io::ErrorKind::TimedOut, HTTP_PRIVATE_MARKER),
        };
        let (result, metadata) = read_http_response(reader, "/health", 7);
        assert_eq!(result, Err("api_response"));
        assert_http_metadata(&metadata, "api_response", 0);
        assert_eq!(metadata["route_class"], "health");
        assert_eq!(metadata["io_error_kind"], "TimedOut");
        assert!(metadata["raw_os_error"].is_null());
        assert_eq!(metadata["header_boundary_present"], false);
        for name in [
            "header_boundary_offset",
            "status",
            "declared_length",
            "actual_length",
        ] {
            assert!(metadata[name].is_null());
        }
    }

    #[test]
    fn http_response_partial_timeout_retains_bounded_header_numbers() {
        let bytes = http_frame(HTTP_PRIVATE_MARKER.as_bytes(), 100);
        let boundary = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let reader = HttpFaultReader {
            bytes: Cursor::new(bytes.clone()),
            fault: || io::Error::new(io::ErrorKind::TimedOut, HTTP_PRIVATE_MARKER),
        };
        let (result, metadata) = read_http_response(
            reader,
            &format!("/v1/wallets/{HTTP_PRIVATE_MARKER}/portfolio?secret=placeholder"),
            7,
        );
        assert_eq!(result, Err("api_response"));
        assert_http_metadata(&metadata, "api_response", bytes.len());
        assert_eq!(metadata["route_class"], "portfolio");
        assert_eq!(metadata["io_error_kind"], "TimedOut");
        assert_eq!(metadata["header_boundary_present"], true);
        assert_eq!(metadata["header_boundary_offset"], boundary);
        assert_eq!(metadata["status"], 200);
        assert_eq!(metadata["declared_length"], 100);
        assert_eq!(metadata["actual_length"], HTTP_PRIVATE_MARKER.len());
    }

    #[test]
    fn http_response_partial_reset_preserves_original_io_category() {
        let bytes = format!("HTTP/1.1 200 OK\r\nX-Fixture: {HTTP_PRIVATE_MARKER}").into_bytes();
        let reader = HttpFaultReader {
            bytes: Cursor::new(bytes.clone()),
            fault: || io::Error::from_raw_os_error(libc::ECONNRESET),
        };
        let (result, metadata) = read_http_response(reader, "/v1/history?secret=placeholder", 7);
        assert_eq!(result, Err("api_response"));
        assert_http_metadata(&metadata, "api_response", bytes.len());
        assert_eq!(metadata["route_class"], "history");
        assert_eq!(metadata["io_error_kind"], "ConnectionReset");
        assert_eq!(metadata["raw_os_error"], libc::ECONNRESET);
        assert_eq!(metadata["header_boundary_present"], false);
        assert!(metadata["status"].is_null());
    }

    #[test]
    fn http_response_graceful_truncation_keeps_content_length_failure() {
        let bytes = http_frame(HTTP_PRIVATE_MARKER.as_bytes(), 100);
        let (result, metadata) = read_http_response(Cursor::new(&bytes), "/other/private", 7);
        assert_eq!(result, Err("api_content_length"));
        assert_http_metadata(&metadata, "api_content_length", bytes.len());
        assert_eq!(metadata["route_class"], "other");
        assert!(metadata["io_error_kind"].is_null());
        assert_eq!(metadata["declared_length"], 100);
        assert_eq!(metadata["actual_length"], HTTP_PRIVATE_MARKER.len());
    }

    #[test]
    fn http_response_valid_complete_preserves_strict_parser() {
        let body = serde_json::to_vec(&json!({"fixture": HTTP_PRIVATE_MARKER})).unwrap();
        let bytes = http_frame(&body, body.len());
        let (result, metadata) = read_http_response(Cursor::new(&bytes), "/health?x=hidden", 7);
        assert_eq!(result.unwrap(), json!({"fixture": HTTP_PRIVATE_MARKER}));
        assert_http_metadata(&metadata, "ok", bytes.len());
        assert_eq!(metadata["route_class"], "health");
        assert!(metadata["io_error_kind"].is_null());
        assert_eq!(metadata["declared_length"], body.len());
        assert_eq!(metadata["actual_length"], body.len());
        for (bytes, category) in [
            (b"{}".as_slice(), "api_frame"),
            (b"\xff\r\n\r\n{}", "api_headers"),
            (
                b"HTTP/1.1 500 Error\r\nContent-Length: 2\r\n\r\n{}",
                "api_status",
            ),
            (
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\n{}",
                "api_content_length",
            ),
            (
                b"HTTP/1.1 200 OK\r\nContent-Length: bad\r\n\r\n{}",
                "api_content_length",
            ),
            (b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n{", "api_json"),
        ] {
            let (result, metadata) = read_http_response(Cursor::new(bytes), "/health", 7);
            assert_eq!(result, Err(category));
            assert_http_metadata(&metadata, category, bytes.len());
        }
    }

    #[test]
    fn http_response_oversize_stops_at_existing_frame_limit_plus_one() {
        let mut reader = io::repeat(b' ').take((MAX_FRAME + 4_096) as u64);
        let (result, metadata) = read_http_response(&mut reader, "/health", 7);
        assert_eq!(result, Err("api_body_limit"));
        assert_http_metadata(&metadata, "api_body_limit", MAX_FRAME + 1);
        assert_eq!(reader.limit(), 4_095);
        assert!(metadata["status"].is_null());
        assert!(metadata["declared_length"].is_null());
        assert!(metadata["actual_length"].is_null());
    }

    #[test]
    fn acceptance_cohort_pauses_before_native_terminal_administration() {
        for index in 0..6 {
            let scenario = format!("terminal-{index}");
            let mut status = state::status::OPEN;
            let mut actions = Vec::new();
            // Execute the actual cohort's orchestration with the native
            // terminal precondition; no list can stand in for the calls.
            let result = administer_terminal_market(index, &scenario, |bound, action| {
                assert_eq!(bound, scenario);
                actions.push(action.to_owned());
                match action {
                    "pause" if status == state::status::OPEN => status = state::status::PAUSED,
                    "admission_extend" if status == state::status::PAUSED => {}
                    "resume" if status == state::status::PAUSED => status = state::status::OPEN,
                    "resolve" if status == state::status::PAUSED => {
                        status = state::status::RESOLVED
                    }
                    "void" if status == state::status::PAUSED => status = state::status::VOID,
                    "treasury_withdraw" if status == state::status::RESOLVED => {}
                    _ => return Err("native_invalid_status"),
                }
                Ok(())
            });
            assert_eq!(result, Ok(()), "market {index}: {actions:?}");
            let expected = match index {
                0 => vec![
                    "pause",
                    "admission_extend",
                    "resume",
                    "pause",
                    "resolve",
                    "treasury_withdraw",
                ],
                5 => vec!["pause", "void"],
                _ => vec!["pause", "resolve"],
            };
            assert_eq!(actions, expected, "market {index}");
            assert_eq!(
                status,
                if index == 5 {
                    state::status::VOID
                } else {
                    state::status::RESOLVED
                }
            );
        }
        let mut attempted = Vec::new();
        assert_eq!(
            administer_terminal_market(5, "pause-refused", |_, action| {
                attempted.push(action.to_owned());
                Err("native_pause_refused")
            }),
            Err("native_pause_refused")
        );
        assert_eq!(attempted, ["pause"]);
    }

    struct RebuildSource(std::path::PathBuf);
    impl Drop for RebuildSource {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
    fn rebuild_source() -> (RebuildSource, IndexSnapshot, AccountingProjection) {
        let dir = std::env::temp_dir().join(format!(
            "fp004-rebuild-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let source = RebuildSource(dir);
        let binding = IndexBinding {
            genesis: [8; 32],
            program: market_client::ID.to_bytes(),
            abi_digest: [4; 32],
            manifest_digest: [5; 32],
        };
        let id = market_client::market_id(1, 7, 1, 1, &[5; 32], &[6; 32]);
        let market = solana_pubkey::Pubkey::find_program_address(
            &[state::seeds::MARKET, &id],
            &market_client::ID,
        )
        .0;
        let envelope = |seq, slot| market_client::events::MarketEnvelope {
            schema_version: 1,
            market,
            event_seq: seq,
            slot,
            unix_ts: 123,
        };
        let receipt = |wire: Vec<u8>, sig: u8, failed: bool| {
            let authority = solana_pubkey::Pubkey::find_program_address(
                &[b"__event_authority"],
                &market_client::ID,
            )
            .0;
            let enc = |b: &[u8]| bs58::encode(b).into_string();
            let slot = u64::from(sig);
            ReceiptInput {
                context: ReceiptContext {
                    genesis: binding.genesis,
                    program: binding.program,
                    signature: [sig; 64],
                    slot,
                    block_hash: Some([9; 32]),
                    context_slot: Some(slot),
                    commitment: Commitment::Finalized,
                },
                block_ordinal: 0,
                raw: json!({"version":"legacy","slot":slot,"blockTime":123,
                "transaction":{"signatures":[enc(&[sig;64])],"message":{"header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":2},
                "accountKeys":[enc(&[3;32]),market_client::ID.to_string(),authority.to_string()],"recentBlockhash":enc(&[4;32]),"instructions":[{"programIdIndex":1,"accounts":[2],"data":""}]}},
                "meta":{"err":if failed {json!({"InstructionError":[0,"InvalidArgument"]})} else {Value::Null},"innerInstructions":[{"index":0,"instructions":[{"programIdIndex":1,"accounts":[2],"data":enc(&wire),"stackHeight":2}]}]}}),
            }
        };
        fn wire<T: AnchorSerialize + Discriminator>(event: T) -> Vec<u8> {
            let mut wire = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
            wire.extend(T::DISCRIMINATOR);
            event.serialize(&mut wire).unwrap();
            wire
        }
        let created = wire(market_client::events::MarketCreated {
            envelope: envelope(1, 1),
            market_id: id,
            source_id: 1,
            fixture_id: 7,
            k: 2,
            template_id: 1,
            template_version: 1,
            question_key: [5; 32],
            birth_ref: [6; 32],
            terms_hash: [8; 32],
            admission_deadline_slot: 0,
        });
        let gross = 100_000_000;
        let (fee, net) = curve_math::fee_ceil(gross);
        let quote = curve_math::quote(curve_math::QuoteInput {
            total_micro: 0,
            own_micro: 0,
            supply_q64: 0,
            price_q64: state::P0_Q64,
            net_micro: net,
            alpha_q64: state::ALPHA_Q64,
        })
        .unwrap();
        let bought = wire(market_client::events::Bought {
            envelope: envelope(2, 2),
            authority: [20; 32].into(),
            outcome: 0,
            gross,
            fee,
            net,
            shares: quote.quantity_q64,
            cashback: 0,
            referrer: None,
            referral_amount: 0,
            epoch: 0,
            client_intent_id: [0; 16],
            post_r: net,
            post_s: quote.quantity_q64,
            post_p: quote.price_q64,
        });
        let mut store = Store::open(source.0.join("original.sqlite")).unwrap();
        store.migrate_index(&binding).unwrap();
        store
            .commit_index_batch(
                &binding,
                &IndexBatch {
                    receipts: vec![
                        receipt(created, 1, false),
                        receipt(bought.clone(), 2, false),
                        receipt(bought, 3, true),
                    ],
                    cursor: vec![42, 7],
                    watermark: 3,
                    ..Default::default()
                },
            )
            .unwrap();
        let snapshot = store.index_snapshot().unwrap();
        let accounting = store.index_accounting().unwrap();
        assert_eq!(snapshot.canonical_count, 3);
        assert_eq!(snapshot.events.len(), 2);
        assert_eq!(
            accounting.positions[&(market.to_bytes(), [20; 32])].gross,
            u128::from(gross)
        );
        assert!(
            !accounting.availability.is_available(),
            "synthetic fixture has no full census/SPL proof"
        );
        drop(store);
        (source, snapshot, accounting)
    }

    #[test]
    fn original_database_rebuild_repairs_derived_money_from_retained_public_receipts() {
        let (source, snapshot, accounting) = rebuild_source();
        let db = source.0.join("original.sqlite");
        let status = std::process::Command::new("/usr/bin/python3").args(["-B", "-c",
            "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute(\"UPDATE index_state SET value=? WHERE key='money:as_of'\", (b'\\x01',)); c.commit(); c.close()"])
            .arg(&db).status().unwrap();
        assert!(status.success());
        assert!(Store::open(&db).unwrap().index_accounting().is_err());
        rebuild_matches_original(&db, &snapshot, &accounting).unwrap();
        let reopened = Store::open(&db).unwrap();
        assert_eq!(reopened.index_snapshot().unwrap(), snapshot);
        assert_eq!(reopened.index_accounting().unwrap(), accounting);
    }

    #[test]
    fn original_database_rebuild_refuses_changed_binding_receipts_cursor_events_or_money() {
        let (source, snapshot, accounting) = rebuild_source();
        let db = source.0.join("original.sqlite");
        for changed in 0..6 {
            let mut expected = snapshot.clone();
            match changed {
                0 => expected.binding.as_mut().unwrap().manifest_digest[0] ^= 1,
                1 => expected.cursor.push(99),
                2 => expected.events[0].wire.push(99),
                3 => expected.canonical_receipts[2].context.raw["meta"]["err"] = Value::Null,
                4 => expected.vaults.push(99),
                _ => expected.watermark += 1,
            }
            assert!(
                rebuild_matches_original(&db, &expected, &accounting).is_err(),
                "changed source expectation {changed}"
            );
        }
        let mut wrong_money = accounting.clone();
        wrong_money.positions.values_mut().next().unwrap().gross += 1;
        assert!(rebuild_matches_original(&db, &snapshot, &wrong_money).is_err());
        let reopened = Store::open(&db).unwrap();
        assert_eq!(reopened.index_snapshot().unwrap(), snapshot);
        assert_eq!(reopened.index_accounting().unwrap(), accounting);
    }

    fn claim_fixture(
        name: &str,
    ) -> (
        Vec<[u8; 32]>,
        flashpoint_keeper::rpc::AccountSnapshot,
        Value,
        Vec<u8>,
        [u8; 64],
        flashpoint_keeper::rpc::SignatureSnapshot,
    ) {
        use flashpoint_keeper::rpc::{
            AccountSnapshot, RpcAccount, SignatureSnapshot, SignatureStatus,
        };
        let keys: Vec<[u8; 32]> = (1..=12).map(|n| [n; 32]).collect();
        let native = |v: Value| RpcAccount {
            owner: market_client::ID.to_bytes(),
            data: STANDARD.decode(v["data"].as_str().unwrap()).unwrap(),
            executable: false,
            lamports: 1,
            rent_epoch: 0,
            space: None,
        };
        let mut accounts = vec![None; 12];
        accounts[0] = Some(native(account(&state::Market {
            version: 1,
            status: state::status::RESOLVED,
            ..Default::default()
        })));
        accounts[1] = Some(native(account(&state::Position {
            version: 1,
            market: keys[0].into(),
            authority: keys[9].into(),
            settled: true,
            ..Default::default()
        })));
        accounts[7] = Some(native(account(&state::ReferrerLedger {
            version: 1,
            referrer: keys[9].into(),
            balance: 0,
            claimed_total: 10_000_000,
            seq: 1,
            ..Default::default()
        })));
        for i in [2, 3, 8, 10] {
            let mut data = vec![0; 165];
            data[108] = 1;
            data[64..72].copy_from_slice(&42u64.to_le_bytes());
            accounts[i] = Some(RpcAccount {
                owner: TOKEN_PROGRAM
                    .parse::<solana_pubkey::Pubkey>()
                    .unwrap()
                    .to_bytes(),
                data,
                executable: false,
                lamports: 1,
                rent_epoch: 0,
                space: None,
            });
        }
        let snapshot = AccountSnapshot {
            context_slot: 7,
            accounts,
        };
        let signer = Keypair::new();
        let data = if name == "money.position_repeat_settle" {
            instruction::SettlePosition {}.data()
        } else {
            instruction::ClaimReferral { amount: 10_000_000 }.data()
        };
        let message = solana_message::Message::new_with_blockhash(
            &[solana_instruction::Instruction {
                program_id: market_client::ID,
                accounts: vec![],
                data,
            }],
            Some(&signer.pubkey()),
            &[15; 32].into(),
        );
        let tx: VersionedTransaction =
            solana_transaction::Transaction::new(&[&signer], message, [15; 32].into()).into();
        let signature = tx.signatures[0].as_ref().try_into().unwrap();
        let response = json!({"schema":MONEY_SCHEMA,"kind":"negative","name":name,"scenario_id":"equalizer_yes",
            "wallet_id":if name == "money.position_repeat_settle" {"0"} else {"2"},"evidence_class":"simulated",
            "classification":"signed-SBF-simulation-refusal + finalized-account-readback-no-effect","instruction_index":"2",
            "error_code":if name == "money.position_repeat_settle" {"6601"} else {"6901"},"before_context_slot":"7","after_context_slot":"7",
            "before_digest":"42".repeat(32),"after_digest":"42".repeat(32),"message_sha256":"43".repeat(32),"signature_sha256":"44".repeat(32),"executed_failure":false});
        let status = SignatureSnapshot {
            context_slot: 7,
            statuses: vec![Some(SignatureStatus {
                slot: 6,
                confirmations: None,
                commitment: Some(Commitment::Finalized),
                error: None,
            })],
        };
        (
            keys,
            snapshot,
            response,
            bincode::serialize(&tx).unwrap(),
            signature,
            status,
        )
    }
    fn synthetic_claim_proofs() -> Value {
        let mut refusals = Vec::new();
        let mut resends = Vec::new();
        for name in ["money.position_repeat_settle", "money.referral_repeat"] {
            let (keys, accounts, response, bytes, sig, status) = claim_fixture(name);
            refusals.push(
                validate_repeat_claim(name, &keys, &sig, 6, &accounts, &accounts, &response)
                    .unwrap(),
            );
            resends.push(
                validate_original_claim_resend(
                    name,
                    &keys,
                    &bytes,
                    &sig,
                    6,
                    20,
                    99,
                    &accounts,
                    &accounts,
                    &status,
                    Ok(sig),
                )
                .unwrap(),
            );
        }
        json!({"simulation_refusals":refusals,"original_resends":resends})
    }
    #[test]
    fn claim_once_simulation_binds_native_state_context_error_and_independent_accounts() {
        for name in ["money.position_repeat_settle", "money.referral_repeat"] {
            let (keys, before, response, _, sig, _) = claim_fixture(name);
            assert!(
                validate_repeat_claim(name, &keys, &sig, 6, &before, &before, &response).is_ok()
            );
            for (field, value) in [
                ("name", json!("different")),
                ("wallet_id", json!("1")),
                ("error_code", json!("6600")),
                ("instruction_index", json!("3")),
                ("classification", json!("realized")),
                ("executed_failure", json!(true)),
                ("before_context_slot", json!("5")),
                ("after_context_slot", json!("9")),
                ("after_digest", json!("45".repeat(32))),
                ("signature_sha256", json!("invalid")),
                ("extra", json!(true)),
            ] {
                let mut bad = response.clone();
                bad[field] = value;
                assert!(
                    validate_repeat_claim(name, &keys, &sig, 6, &before, &before, &bad).is_err(),
                    "{field}"
                );
            }
            for i in [0, 1, 2, 3, 7, 8, 10] {
                let mut after = before.clone();
                after.accounts[i].as_mut().unwrap().lamports += 1;
                assert!(
                    validate_repeat_claim(name, &keys, &sig, 6, &before, &after, &response)
                        .is_err()
                );
            }
            let mut bad = before.clone();
            let data = &mut bad.accounts[1].as_mut().unwrap().data;
            let mut position = state::Position::try_deserialize(&mut data.as_slice()).unwrap();
            position.settled = false;
            data.clear();
            position.try_serialize(data).unwrap();
            assert!(validate_repeat_claim(name, &keys, &sig, 6, &bad, &bad, &response).is_err());
            if name == "money.referral_repeat" {
                let mut bad = before.clone();
                let data = &mut bad.accounts[7].as_mut().unwrap().data;
                let mut ledger =
                    state::ReferrerLedger::try_deserialize(&mut data.as_slice()).unwrap();
                ledger.balance = 1;
                data.clear();
                ledger.try_serialize(data).unwrap();
                assert!(
                    validate_repeat_claim(name, &keys, &sig, 6, &bad, &bad, &response).is_err()
                );
            }
        }
    }
    #[test]
    fn original_claim_resend_requires_exact_packet_finality_no_effect_and_fresh_lifetime() {
        use flashpoint_keeper::rpc::RpcError;
        let name = "money.position_repeat_settle";
        let (keys, before, _, bytes, sig, status) = claim_fixture(name);
        for sent in [Ok(sig), Err(RpcError::Remote(-32002))] {
            assert!(validate_original_claim_resend(
                name, &keys, &bytes, &sig, 6, 20, 99, &before, &before, &status, sent
            )
            .is_ok());
        }
        for sent in [
            Ok([99; 64]),
            Err(RpcError::Remote(-32001)),
            Err(RpcError::Timeout),
        ] {
            assert!(validate_original_claim_resend(
                name, &keys, &bytes, &sig, 6, 20, 99, &before, &before, &status, sent
            )
            .is_err());
        }
        assert!(validate_original_claim_resend(
            name,
            &keys,
            &bytes,
            &sig,
            6,
            100,
            99,
            &before,
            &before,
            &status,
            Ok(sig)
        )
        .is_err());
        let mut changed = bytes.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(validate_original_claim_resend(
            name,
            &keys,
            &changed,
            &sig,
            6,
            20,
            99,
            &before,
            &before,
            &status,
            Ok(sig)
        )
        .is_err());
        for mutation in 0..4 {
            let mut bad = status.clone();
            match mutation {
                0 => bad.statuses[0] = None,
                1 => bad.statuses[0].as_mut().unwrap().slot += 1,
                2 => bad.statuses[0].as_mut().unwrap().commitment = Some(Commitment::Confirmed),
                _ => bad.context_slot = 5,
            };
            assert!(validate_original_claim_resend(
                name,
                &keys,
                &bytes,
                &sig,
                6,
                20,
                99,
                &before,
                &before,
                &bad,
                Ok(sig)
            )
            .is_err());
        }
        let mut changed = before.clone();
        changed.accounts[10].as_mut().unwrap().data[64] ^= 1;
        assert!(validate_original_claim_resend(
            name,
            &keys,
            &bytes,
            &sig,
            6,
            20,
            99,
            &before,
            &changed,
            &status,
            Ok(sig)
        )
        .is_err());
    }
    #[test]
    fn claim_once_report_refuses_missing_relabelled_or_unrelated_probe_pairs() {
        let good = report_case("direct_success_and_failed_receipts_separated", 3);
        for mutation in 0..9 {
            let mut probes = good["probes"].clone();
            let c = &mut probes["claim_once"];
            match mutation {
                0 => c["simulation_refusals"] = json!([]),
                1 => c["original_resends"] = json!([]),
                2 => c["simulation_refusals"][1] = c["simulation_refusals"][0].clone(),
                3 => c["simulation_refusals"][0]["evidence_class"] = json!("realized"),
                4 => c["original_resends"][0]["signature_sha256"] = json!("01".repeat(32)),
                5 => {
                    c["original_resends"][0]["independent_accounts_sha256"] = json!("02".repeat(32))
                }
                6 => c["original_resends"][0]["height"] = json!("100"),
                7 => {
                    c["original_resends"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("error");
                }
                _ => c["simulation_refusals"][0]["extra"] = json!(true),
            };
            assert!(acceptance_case(
                "direct_success_and_failed_receipts_separated",
                good["counts"].clone(),
                good["source_pins"].clone(),
                probes,
                true
            )
            .is_err());
        }
    }
    fn report_case(id: &str, probe: u8) -> Value {
        let counts = match id {
            "direct_success_and_failed_receipts_separated" => {
                json!({"markets":6,"wallets":3,"buys":36,"positions":18,"settlements":18,"referral_claims":1,"failed_receipts":1,"event_routes":12,"failed_events":0,"claim_simulation_refusals":2,"original_claim_resends":2})
            }
            "missing_origin_or_stream_stays_incomplete" => json!({"direct_buys":2,"restarts":1}),
            "disabled_runner_or_rebuild_only_is_red" => json!({"direct_buys":2,"restarts":1}),
            _ => panic!("unknown synthetic case"),
        };
        acceptance_case(id, counts, json!({"fixture_binary_sha256":"01".repeat(32),"keeper_binary_sha256":"05".repeat(32),"elf_sha256":"02".repeat(32),"abi_sha256":sha_abi(),"program":market_client::ID.to_string()}),
            json!({"snapshot_sha256":format!("{probe:02x}").repeat(32),"rebuild_snapshot_sha256":format!("{probe:02x}").repeat(32),"genesis":key(probe),"claim_once":synthetic_claim_proofs()}), true).unwrap()
    }
    fn report_scratch(probe: u8) -> Value {
        let mut collector = AcceptanceCollector::default();
        for id in [
            "disabled_runner_or_rebuild_only_is_red",
            "direct_success_and_failed_receipts_separated",
            "missing_origin_or_stream_stays_incomplete",
        ] {
            collector.record(report_case(id, probe)).unwrap();
        }
        collector.scratch().unwrap()
    }

    #[test]
    fn acceptance_claim_once_requires_two_refusals_and_two_original_resends() {
        let good = report_case("direct_success_and_failed_receipts_separated", 3);
        let mut missing = good["probes"].clone();
        missing.as_object_mut().unwrap().remove("claim_once");
        assert!(
            acceptance_case(
                "direct_success_and_failed_receipts_separated",
                good["counts"].clone(),
                good["source_pins"].clone(),
                missing,
                true
            )
            .is_err(),
            "a report without observed claim-once probes must fail"
        );
    }

    #[test]
    fn acceptance_report_requires_all_three_runtime_cases_and_refuses_duplicates() {
        let mut collector = AcceptanceCollector::default();
        assert!(collector.scratch().is_err());
        let case = report_case("missing_origin_or_stream_stays_incomplete", 3);
        collector.record(case.clone()).unwrap();
        assert!(collector.record(case).is_err());
        assert!(collector.scratch().is_err());
    }
    #[test]
    fn acceptance_report_refuses_weakened_cohort_or_cleanup_claims() {
        let good = report_case("direct_success_and_failed_receipts_separated", 3);
        for field in [
            "markets",
            "wallets",
            "buys",
            "positions",
            "settlements",
            "failed_receipts",
            "event_routes",
        ] {
            let mut counts = good["counts"].clone();
            counts[field] = json!(0);
            assert!(
                acceptance_case(
                    "direct_success_and_failed_receipts_separated",
                    counts,
                    good["source_pins"].clone(),
                    good["probes"].clone(),
                    true
                )
                .is_err(),
                "{field}"
            );
        }
        assert!(acceptance_case(
            "direct_success_and_failed_receipts_separated",
            good["counts"].clone(),
            good["source_pins"].clone(),
            good["probes"].clone(),
            false
        )
        .is_err());
    }
    #[test]
    fn acceptance_report_names_thirteen_external_families_without_execution_claims() {
        let report = report_scratch(3);
        assert_eq!(report["status"], "needs_native_gate_evidence");
        assert_eq!(report["runtime_n"], 3);
        assert_eq!(report["core_families"].as_array().unwrap().len(), 13);
        for family in report["core_families"].as_array().unwrap() {
            assert_eq!(family["status"], "required");
            assert_eq!(family["n"], 0);
            assert!(!family["required_tests"].as_array().unwrap().is_empty());
            assert_eq!(family["source_sha256"].as_str().unwrap().len(), 64);
        }
        assert!(complete_acceptance_report(&report).is_err());
    }
    #[test]
    fn acceptance_report_refuses_changed_proof_payload_and_fabricated_external_pass() {
        let mut report = report_scratch(3);
        report["runtime_cases"][0]["probes"]["snapshot_sha256"] = json!("04".repeat(32));
        assert!(validate_acceptance_report(&report).is_err());
        let mut report = report_scratch(3);
        report["core_families"][0]["status"] = json!("passed");
        report["core_families"][0]["n"] = json!(1);
        assert!(validate_acceptance_report(&report).is_err());
    }
    #[test]
    fn acceptance_compare_allows_fresh_runtime_proofs_but_requires_stable_contract_pins() {
        assert!(compare_acceptance_contract(&report_scratch(3), &report_scratch(4)).is_ok());
        let mut changed = report_scratch(3);
        changed["source_sha256"] = json!("00".repeat(32));
        assert!(compare_acceptance_contract(&report_scratch(3), &changed).is_err());
        changed = report_scratch(3);
        changed["runtime_cases"][0]["assertions"] = json!([]);
        assert!(compare_acceptance_contract(&report_scratch(3), &changed).is_err());
        let mut changed_sources = AcceptanceCollector::default();
        for id in ["disabled_runner_or_rebuild_only_is_red",
                   "direct_success_and_failed_receipts_separated",
                   "missing_origin_or_stream_stays_incomplete"] {
            let case=report_case(id,3);
            let mut pins=case["source_pins"].clone();
            pins["fixture_binary_sha256"]=json!("99".repeat(32));
            changed_sources.record(acceptance_case(id,case["counts"].clone(),pins,
                case["probes"].clone(),true).unwrap()).unwrap();
        }
        let stale=changed_sources.scratch().unwrap();
        validate_acceptance_report(&stale).unwrap();
        assert_eq!(compare_acceptance_contract(&report_scratch(3),&stale),
                   Err("acceptance_stable_source_pin_changed"));
    }
    #[test]
    fn acceptance_report_mode_is_explicit_and_has_one_literal_destination() {
        assert_eq!(acceptance_report_mode(None).unwrap(), false);
        assert_eq!(
            acceptance_report_mode(Some("write-acceptance")).unwrap(),
            true
        );
        for mode in ["", "1", "true", "../acceptance.json", "/tmp/report.json"] {
            assert!(acceptance_report_mode(Some(mode)).is_err());
        }
        assert_eq!(acceptance_report_path_for_test("macos").unwrap(), "reports/fp004/acceptance.json");
        assert_eq!(acceptance_report_path_for_test("linux").unwrap(), ".local/fp004/acceptance.json");
        assert!(acceptance_report_path_for_test("other").is_err());
        assert_eq!(ACCEPTANCE_REPORT_PATH, if cfg!(target_os="linux") { ".local/fp004/acceptance.json" } else { "reports/fp004/acceptance.json" });
    }

    fn public_core_log() -> String {
        let scratch = report_scratch(3);
        let mut sources = std::collections::BTreeMap::<String, (String, Vec<String>)>::new();
        for family in scratch["core_families"].as_array().unwrap() {
            for requirement in std::iter::once(family).chain(
                family["additional_required_sources"]
                    .as_array()
                    .into_iter()
                    .flatten(),
            ) {
                let entry = sources
                    .entry(requirement["source"].as_str().unwrap().to_owned())
                    .or_insert_with(|| {
                        (
                            requirement["source_sha256"].as_str().unwrap().to_owned(),
                            vec![],
                        )
                    });
                for test in requirement["required_tests"].as_array().unwrap() {
                    entry.1.push(test.as_str().unwrap().to_owned());
                }
            }
        }
        let mut log = String::new();
        for (source, (_, tests)) in &sources {
            let target = source.strip_prefix("crates/keeper/").unwrap();
            let target = if target.starts_with("src/") {
                "unittests src/lib.rs".to_owned()
            } else {
                target.to_owned()
            };
            log.push_str(&format!(
                "     Running {target} (target/debug/deps/test-hash)\nrunning {} tests\n",
                tests.len()
            ));
            for test in tests {
                log.push_str(&format!("test {test} ... ok\n"));
            }
            log.push_str(&format!("test result: ok. {} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n", tests.len()));
        }
        for (source, (digest, _)) in sources {
            log.push_str(&format!("{digest}  {source}\n"));
        }
        log
    }
    fn completed_report(probe: u8) -> Value {
        bind_acceptance_core_log(&report_scratch(probe), &public_core_log()).unwrap()
    }
    fn report_root() -> RebuildSource {
        let dir = std::env::temp_dir().join(format!(
            "fp004-report-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        RebuildSource(std::fs::canonicalize(dir).unwrap())
    }

    #[test]
    fn acceptance_completion_binds_observed_cases_counts_sources_and_log_digest() {
        let log=public_core_log().replace("Running tests/indexer_restart.rs (target/debug/deps/test-hash)\nrunning 3 tests\n", "Running tests/indexer_restart.rs (target/debug/deps/test-hash)\nrunning 4 tests\ntest crash_child ... ignored, sacrificial subprocess selected only by the parent durability test\n");
        let log=log.replace("test restart_before_after_commit_preserves_prefix ... ok\ntest reopen_refuses_changed_chain_binding ... ok\ntest reopen_refuses_schema_drift_without_repair ... ok\ntest result: ok. 3 passed; 0 failed; 0 ignored;", "test restart_before_after_commit_preserves_prefix ... ok\ntest reopen_refuses_changed_chain_binding ... ok\ntest reopen_refuses_schema_drift_without_repair ... ok\ntest result: ok. 3 passed; 0 failed; 1 ignored;");
        let report = bind_acceptance_core_log(&report_scratch(3), &log).unwrap();
        complete_acceptance_report(&report).unwrap();
        assert_eq!(report["status"], "complete");
        assert_eq!(report["runtime_n"], 3);
        assert_eq!(report["core_n"], 32);
        assert_eq!(report["core_log"]["sha256"], sha(log.as_bytes()));
        assert_eq!(report["core_families"].as_array().unwrap().len(), 13);
        for family in report["core_families"].as_array().unwrap() {
            assert_eq!(family["status"], "passed");
            assert!(family["n"].as_u64().unwrap() > 0);
        }
    }

    #[test]
    fn acceptance_completion_refuses_missing_duplicate_failed_ignored_zero_or_wrong_sources() {
        let log = public_core_log();
        let first = "test indexer::transaction::tests::failed_tx_valid_cpi_ignored ... ok\n";
        for bad in [
            log.replace(first, ""),
            log.replace(first, &format!("{first}{first}")),
            log.replace(first, &first.replace("ok", "FAILED")),
            log.replace(first, &first.replace("ok", "ignored")),
            log.replace("0 failed", "1 failed"),
            log.replace("0 ignored", "1 ignored"),
            log.replace("running 7 tests", "running 0 tests"),
            log.replace("test result: ok.", "test result: FAILED."),
            log.replace("filtered out; finished in 0.01s", "filtered"),
            log.lines()
                .filter(|l| !l.contains("crates/keeper/tests/indexer_runner.rs"))
                .collect::<Vec<_>>()
                .join("\n"),
            format!("{log}{}\n", log.lines().last().unwrap()),
            log.replace(
                &report_scratch(3)["core_families"][0]["source_sha256"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
                &"00".repeat(32),
            ),
            log.trim_end().to_owned(),
        ] {
            assert!(
                bind_acceptance_core_log(&report_scratch(3), &bad).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn acceptance_completion_requires_native_rebuild_proof_and_intact_complete_contract() {
        let good = report_case("direct_success_and_failed_receipts_separated", 3);
        for proof in [Value::Null, json!("04".repeat(32))] {
            let mut probes = good["probes"].clone();
            probes["rebuild_snapshot_sha256"] = proof;
            assert!(acceptance_case(
                good["id"].as_str().unwrap(),
                good["counts"].clone(),
                good["source_pins"].clone(),
                probes,
                true
            )
            .is_err());
        }
        for (field, value) in [
            ("runtime_n", json!(2)),
            ("core_n", json!(0)),
            ("core_log", Value::Null),
            ("status", json!("passed")),
            ("source_sha256", json!("00".repeat(32))),
        ] {
            let mut report = completed_report(3);
            report[field] = value;
            assert!(complete_acceptance_report(&report).is_err(), "{field}");
        }
    }

    #[test]
    fn acceptance_complete_compare_accepts_fresh_ram_proofs_and_timings_only() {
        let fresh = bind_acceptance_core_log(
            &report_scratch(4),
            &public_core_log().replace("0.01s", "8.20s"),
        )
        .unwrap();
        compare_acceptance_contract(&fresh, &completed_report(3)).unwrap();
        let mut old = completed_report(3);
        old["runtime_cases"][0]["source_pins"]["elf_sha256"] = json!("09".repeat(32));
        assert!(compare_acceptance_contract(&fresh, &old).is_err());
    }

    #[test]
    fn acceptance_core_log_attributes_money_math_to_its_existing_curve_math_owner() {
        let log=format!("{}     Running tests/money_math.rs (target/debug/deps/money_math-hash)\nrunning 1 test\ntest existing_money_control ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n",public_core_log());
        let report = bind_acceptance_core_log(&report_scratch(3), &log).unwrap();
        assert_eq!(report["core_n"], 32);
        let run = report["core_log"]["runs"]
            .as_array()
            .unwrap()
            .last()
            .unwrap();
        assert_eq!(run["source"], "crates/curve-math/tests/money_math.rs");
        assert_eq!(run["n"], 1);
    }

    #[test]
    fn acceptance_closed_writer_is_explicit_atomic_and_ordinary_mode_only_compares() {
        let root = report_root();
        let report = completed_report(3);
        assert!(finish_acceptance_report_at(&root.0, &report, None).is_err());
        assert!(!root.0.join(ACCEPTANCE_REPORT_PATH).parent().unwrap().exists());
        for mode in ["", "true", "../report.json"] {
            assert!(finish_acceptance_report_at(&root.0, &report, Some(mode)).is_err());
        }
        assert!(
            finish_acceptance_report_at(&root.0, &report_scratch(3), Some("write-acceptance"))
                .is_err()
        );
        assert!(!root.0.join(ACCEPTANCE_REPORT_PATH).parent().unwrap().exists());
        finish_acceptance_report_at(&root.0, &report, Some("write-acceptance")).unwrap();
        let path = root.0.join(ACCEPTANCE_REPORT_PATH);
        let original = std::fs::read(&path).unwrap();
        finish_acceptance_report_at(&root.0, &completed_report(4), None).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let mut bad = report.clone();
        bad["runtime_n"] = json!(0);
        assert!(finish_acceptance_report_at(&root.0, &bad, Some("write-acceptance")).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        std::fs::write(&path, b"{}").unwrap();
        assert!(finish_acceptance_report_at(&root.0, &report, None).is_err());
    }

    #[test]
    fn acceptance_closed_report_io_refuses_symlinks_hardlinks_fifo_directory_and_oversize() {
        use std::os::unix::fs::symlink;
        for kind in 0..6 {
            let root = report_root();
            let dir = root.0.join(ACCEPTANCE_REPORT_PATH).parent().unwrap().to_path_buf();
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("acceptance.json");
            match kind {
                0 => symlink("unavailable", &path).unwrap(),
                1 => {
                    let other = root.0.join("public-other");
                    std::fs::write(&other, b"{}").unwrap();
                    std::fs::hard_link(&other, &path).unwrap();
                }
                2 => {
                    std::process::Command::new("/usr/bin/mkfifo")
                        .arg(&path)
                        .status()
                        .unwrap();
                }
                3 => std::fs::create_dir(&path).unwrap(),
                4 => {
                    std::fs::File::create(&path)
                        .unwrap()
                        .set_len((MAX_FRAME + 1) as u64)
                        .unwrap();
                }
                _ => {
                    std::fs::remove_dir(&dir).unwrap();
                    symlink(&root.0, &dir).unwrap();
                }
            }
            for mode in [None, Some("write-acceptance")] {
                assert!(
                    finish_acceptance_report_at(&root.0, &completed_report(3), mode).is_err(),
                    "{kind}"
                );
            }
        }
    }

    #[test]
    fn acceptance_public_log_reader_has_one_owned_canonical_basename_and_bounded_regular_file() {
        use std::os::unix::fs::symlink;
        for kind in 0..7 {
            let root = report_root();
            let path = root.0.join("fp004-core.public-log");
            match kind {
                0 => std::fs::write(&path, public_core_log()).unwrap(),
                1 => symlink("unavailable", &path).unwrap(),
                2 => {
                    let other = root.0.join("public-other");
                    std::fs::write(&other, public_core_log()).unwrap();
                    std::fs::hard_link(&other, &path).unwrap();
                }
                3 => {
                    std::process::Command::new("/usr/bin/mkfifo")
                        .arg(&path)
                        .status()
                        .unwrap();
                }
                4 => std::fs::create_dir(&path).unwrap(),
                5 => {
                    std::fs::File::create(&path)
                        .unwrap()
                        .set_len((MAX_FRAME + 1) as u64)
                        .unwrap();
                }
                _ => std::fs::write(&path, [255]).unwrap(),
            }
            let result = read_acceptance_core_log(&root.0, &path);
            assert_eq!(result.is_ok(), kind == 0, "{kind}");
            assert!(read_acceptance_core_log(&root.0, &root.0.join("other.public-log")).is_err());
            assert!(
                read_acceptance_core_log(&root.0, &root.0.join("../fp004-core.public-log"))
                    .is_err()
            );
        }
    }

    fn key(n: u8) -> String {
        bs58::encode([n; 32]).into_string()
    }
    fn account<T: AccountSerialize>(value: &T) -> Value {
        let mut bytes = Vec::new();
        value.try_serialize(&mut bytes).unwrap();
        json!({"owner": market_client::ID.to_string(), "data": STANDARD.encode(bytes),
        "executable": false, "lamports":"1", "rentEpoch":"0", "context_slot":"2"})
    }
    fn snapshot(operation: &str, opened: bool) -> Value {
        let mut market = state::Market {
            k: 2,
            alpha_q64: state::ALPHA_Q64,
            ..Default::default()
        };
        for outcome in &mut market.outcomes {
            outcome.p = state::P0_Q64;
        }
        json!({"schema": MONEY_SCHEMA, "kind":"snapshot", "scenario_id":"equalizer_yes",
        "wallet_id":"0", "operationKinds":[operation], "operation_kind":operation,
        "phase":"0", "rpc":"http://127.0.0.1:12345/", "program":market_client::ID.to_string(),
        "market":key(1), "position":key(2), "buyer":key(3), "buyerToken":key(4),
        "vault":key(5), "config":key(6), "mint":key(7), "feePayer":key(3),
        "rentPayer":key(3), "referrer":key(8), "referralAccrual":key(9),
        "referrerLedger":key(10), "referralVault":key(11), "referralRecipient":key(12),
        "referralAmount":"10000000", "k":2, "outcome":0, "gross":"100000000",
        "expectedEpoch":"0", "clientIntentId":"00000000000000000000000000000006",
        "blockhash":key(13), "minContextSlot":"2", "lastValidBlockHeight":"99",
        "preState":{"market":account(&market),
            "position":if opened { account(&state::Position::default()) } else { Value::Null },
            "referralAccrual":if opened { account(&state::ReferralAccrual::default()) } else { Value::Null }}})
    }

    #[test]
    fn protocol_accepts_only_literal_loopback_rpc_and_canonical_decimal() {
        for url in ["http://127.0.0.1:12345/", "http://[::1]:12345/"] {
            assert!(literal_rpc(url).is_ok());
        }
        for url in [
            "https://127.0.0.1:12345",
            "http://localhost:12345",
            "http://127.0.0.1.evil:12345",
            "http://user@127.0.0.1:12345",
            "http://127.0.0.1:0",
            "http://127.0.0.1:12345/remote",
        ] {
            assert!(literal_rpc(url).is_err(), "{url}");
        }
        assert_eq!(decimal(&json!(u64::MAX.to_string())).unwrap(), u64::MAX);
        for bad in [
            json!(0),
            json!("01"),
            json!("-1"),
            json!("18446744073709551616"),
            json!("1e3"),
        ] {
            assert!(decimal(&bad).is_err());
        }
    }

    fn synthetic_program_data_read(
        data_len: usize,
    ) -> Result<flashpoint_keeper::rpc::AccountSnapshot, flashpoint_keeper::rpc::RpcError> {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let data = vec![0x5a; data_len];
        let body = json!({"jsonrpc":"2.0","id":1,"result":{
            "context":{"slot":41},"value":[{
                "owner":bs58::encode([4;32]).into_string(),
                "data":[STANDARD.encode(data),"base64"],"space":data_len,
                "executable":false,"lamports":1,"rentEpoch":u64::MAX
            }]
        }})
        .to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            stream
                .set_write_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut header = Vec::new();
            while !header.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                header.push(byte[0]);
                assert!(header.len() < 8192);
            }
            let header = std::str::from_utf8(&header).unwrap();
            let len: usize = header
                .lines()
                .find_map(|line| line.strip_prefix("Content-Length: "))
                .unwrap()
                .parse()
                .unwrap();
            assert!(len < 8192);
            let mut request = vec![0; len];
            stream.read_exact(&mut request).unwrap();
            let request: Value = serde_json::from_slice(&request).unwrap();
            assert_eq!(request["method"], "getMultipleAccounts");
            assert_eq!(request["params"][1]["minContextSlot"], 41);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            // Above-limit clients may close as soon as the headers are parsed.
            let _ = stream.write_all(response.as_bytes());
        });
        let result = literal_rpc(&url).unwrap().multiple_accounts(&[[3; 32]], 41);
        server.join().unwrap();
        result
    }

    #[test]
    fn controlled_origin_rpc_accepts_complete_program_data_up_to_one_mib() {
        // ELF-sized data and the exact cap exercise decoded-data and HTTP-body bounds.
        for len in [750_941, 1_048_576] {
            let snapshot = synthetic_program_data_read(len)
                .expect("controlled origin must read complete bounded ProgramData");
            assert_eq!(snapshot.context_slot, 41);
            assert_eq!(snapshot.accounts.len(), 1);
            let account = snapshot.accounts[0].as_ref().unwrap();
            assert_eq!(account.owner, [4; 32]);
            assert_eq!(account.data, vec![0x5a; len]);
        }
    }

    #[test]
    fn controlled_origin_rpc_refuses_program_data_above_one_mib() {
        assert_eq!(
            synthetic_program_data_read(1_048_577).unwrap_err(),
            flashpoint_keeper::rpc::RpcError::LimitExceeded
        );
    }

    #[test]
    fn shared_stdio_frames_are_bounded_and_exact_json_objects() {
        let valid = format!("{}\n", json!({"schema":MONEY_SCHEMA,"kind":"counters"}));
        assert_eq!(parse_frame(valid.as_bytes()).unwrap()["kind"], "counters");
        for bad in [
            b"{}".as_slice(),
            b"{}\n{}\n",
            b"[]\n",
            b"{\"schema\":\"other\"}\n",
            b"{\"schema\":\"flashpoint.fp003.money/v1\",\"kind\":\"a\",\"kind\":\"b\"}\n",
        ] {
            assert!(parse_frame(bad).is_err());
        }
        assert!(parse_frame(&vec![b' '; MAX_FRAME + 1]).is_err());
    }

    #[test]
    fn direct_unsigned_buy_uses_the_frozen_native_instruction_sequence() {
        let built = unsigned_packet(&snapshot("buy", false)).unwrap();
        let tx: VersionedTransaction = bincode::deserialize(&built.bytes).unwrap();
        assert_eq!(tx.signatures.len(), 1);
        assert_eq!(tx.signatures[0].as_ref(), &[0; 64]);
        assert!(matches!(tx.message, VersionedMessage::Legacy(_)));
        assert_eq!(tx.message.instructions().len(), 3);
        assert_eq!(
            tx.message.instructions()[0].data,
            instruction::OpenPosition {}.data()
        );
        assert_eq!(
            tx.message.instructions()[1].data,
            instruction::OpenReferralAccrual {}.data()
        );
        assert_eq!(tx.message.static_account_keys()[0].to_string(), key(3));
        assert!(tx
            .message
            .instructions()
            .iter()
            .all(
                |i| tx.message.static_account_keys()[usize::from(i.program_id_index)]
                    == market_client::ID
            ));
        assert_eq!(built.operation, "buy");
        assert_eq!(built.message_sha256, sha(&tx.message.serialize()));
    }

    #[test]
    fn a_second_buy_does_not_reopen_accounts_or_change_wallet_authority() {
        let mut input = snapshot("buy", true);
        input["phase"] = json!("1");
        input["clientIntentId"] = json!("00000100000000000000000000000006");
        let built = unsigned_packet(&input).unwrap();
        let tx: VersionedTransaction = bincode::deserialize(&built.bytes).unwrap();
        assert_eq!(tx.message.instructions().len(), 1);
        input["feePayer"] = json!(key(42));
        assert!(unsigned_packet(&input).is_err());
    }

    fn repeat_buy_snapshot(referral: bool) -> Value {
        let mut input = snapshot("buy", true);
        let mut market: state::Market = decode_account(&input["preState"]["market"]).unwrap();
        market.version = 1;
        market.status = state::status::OPEN;
        let market_key = input["market"].as_str().unwrap().parse().unwrap();
        let buyer = input["buyer"].as_str().unwrap().parse().unwrap();
        input["phase"] = json!("1");
        input["preState"]["market"] = account(&market);
        input["preState"]["position"] = account(&state::Position {
            version: 1,
            market: market_key,
            authority: buyer,
            buy_count: 1,
            ..Default::default()
        });
        if referral {
            input["preState"]["referralAccrual"] = account(&state::ReferralAccrual {
                version: 1,
                market: market_key,
                referrer: input["referrer"].as_str().unwrap().parse().unwrap(),
                ..Default::default()
            });
        } else {
            input["referrer"] = Value::Null;
            input["referralAccrual"] = Value::Null;
            input["preState"]["referralAccrual"] = Value::Null;
        }
        input
    }

    #[test]
    fn repeat_buy_uses_exact_native_sdk_budget_and_preserves_the_buy_message() {
        for (referral, limit) in [(true, 1_280_000), (false, 1_270_000)] {
            let input = repeat_buy_snapshot(referral);
            let built = ordinary_unsigned_packet(&input).unwrap();
            let tx: VersionedTransaction = bincode::deserialize(&built.bytes).unwrap();
            let VersionedMessage::Legacy(message) = tx.message else {
                panic!("legacy required")
            };
            assert_eq!(
                message.instructions.len(),
                3,
                "repeat must have CU limit, zero price, Buy"
            );
            assert_eq!(message.header.num_required_signatures, 1);
            assert_eq!(message.account_keys[0].to_string(), key(3));
            let raw = unsigned_packet(&input).unwrap();
            let raw_tx: VersionedTransaction = bincode::deserialize(&raw.bytes).unwrap();
            let VersionedMessage::Legacy(raw_message) = raw_tx.message else {
                panic!("legacy required")
            };
            assert_eq!(raw_message.instructions.len(), 1);
            let buy = &raw_message.instructions[0];
            let buy_instruction = solana_instruction::Instruction {
                program_id: raw_message.account_keys[usize::from(buy.program_id_index)],
                accounts: buy
                    .accounts
                    .iter()
                    .map(|index| {
                        let i = usize::from(*index);
                        solana_instruction::AccountMeta {
                            pubkey: raw_message.account_keys[i],
                            is_signer: i < usize::from(raw_message.header.num_required_signatures),
                            is_writable: i < raw_message.account_keys.len()
                                - usize::from(raw_message.header.num_readonly_unsigned_accounts),
                        }
                    })
                    .collect(),
                data: buy.data.clone(),
            };
            assert_eq!(buy_instruction.program_id, market_client::ID);
            assert!(buy.data.starts_with(instruction::Buy::DISCRIMINATOR));
            let expected = market_client::transaction::expected_message(
                raw_message.recent_blockhash,
                &raw_message.account_keys[0],
                &[buy_instruction],
                limit,
                0,
            );
            assert_eq!(message, expected);
            assert_eq!(built.message_sha256, sha(&message.serialize()));
            assert_eq!(tx.signatures[0].as_ref(), &[0; 64]);
        }
    }

    #[test]
    fn ordinary_first_split_and_money_out_packets_keep_original_legacy_bytes() {
        for (operation, opened) in [
            ("buy", false),
            ("buy", true),
            ("settle_position", true),
            ("claim_referral", true),
        ] {
            let input = snapshot(operation, opened);
            let raw = unsigned_packet(&input).unwrap();
            let ordinary = ordinary_unsigned_packet(&input).unwrap();
            assert_eq!(ordinary.bytes, raw.bytes, "{operation}/{opened}");
            assert_eq!(ordinary.message_sha256, raw.message_sha256);
        }
    }

    #[test]
    fn repeat_buy_budget_requires_captured_native_open_unsettled_second_buy_state() {
        let input = repeat_buy_snapshot(true);
        for mutation in 0..10 {
            let mut bad = input.clone();
            let mut market: state::Market = decode_account(&bad["preState"]["market"]).unwrap();
            let mut position: state::Position =
                decode_account(&bad["preState"]["position"]).unwrap();
            let mut accrual: state::ReferralAccrual =
                decode_account(&bad["preState"]["referralAccrual"]).unwrap();
            match mutation {
                0 => market.status = state::status::PAUSED,
                1 => market.version = 0,
                2 => position.version = 0,
                3 => position.buy_count = 0,
                4 => position.buy_count = 2,
                5 => position.settled = true,
                6 => position.authority = [42; 32].into(),
                7 => position.market = [42; 32].into(),
                8 => accrual.swept = true,
                _ => accrual.referrer = [42; 32].into(),
            }
            bad["preState"]["market"] = account(&market);
            bad["preState"]["position"] = account(&position);
            bad["preState"]["referralAccrual"] = account(&accrual);
            assert!(
                ordinary_unsigned_packet(&bad).is_err(),
                "mutation {mutation}"
            );
        }
        let mut missing = input.clone();
        missing["preState"]["referralAccrual"] = Value::Null;
        assert!(ordinary_unsigned_packet(&missing).is_err());
        let mut wrong_phase = input;
        wrong_phase["phase"] = json!("0");
        assert!(ordinary_unsigned_packet(&wrong_phase).is_err());
    }

    #[test]
    fn repeat_buy_signed_budget_mutations_cannot_replace_the_original_message() {
        let signer = Keypair::new();
        let mut input = repeat_buy_snapshot(true);
        for field in ["buyer", "feePayer", "rentPayer"] {
            input[field] = json!(signer.pubkey().to_string());
        }
        let mut position: state::Position = decode_account(&input["preState"]["position"]).unwrap();
        position.authority = signer.pubkey();
        input["preState"]["position"] = account(&position);
        let built = ordinary_unsigned_packet(&input).unwrap();
        let original: VersionedTransaction = bincode::deserialize(&built.bytes).unwrap();
        assert_eq!(original.message.instructions().len(), 3);
        let signed_response = |mut tx: VersionedTransaction| {
            tx.signatures[0] = signer.sign_message(&tx.message.serialize());
            let signature = tx.signatures[0].as_ref();
            json!({"schema":MONEY_SCHEMA,"kind":"signed","wireBase64":STANDARD.encode(bincode::serialize(&tx).unwrap()),
                "signature":bs58::encode(signature).into_string(),"message_sha256":built.message_sha256,
                "signature_sha256":sha(signature),"signature_length":"64","cached":false})
        };
        assert!(validate_signed(&built, &signed_response(original.clone())).is_ok());
        for mutation in 0..7 {
            let mut tx = original.clone();
            let VersionedMessage::Legacy(message) = &mut tx.message else {
                unreachable!()
            };
            match mutation {
                0 => message.instructions[0].data[1] ^= 1,
                1 => message.instructions[1].data[1] = 1,
                2 => message.instructions.swap(0, 1),
                3 => {
                    message.instructions.remove(0);
                }
                4 => message
                    .instructions
                    .insert(1, message.instructions[0].clone()),
                5 => message.instructions.push(message.instructions[0].clone()),
                _ => message.recent_blockhash = [42; 32].into(),
            }
            assert!(
                validate_signed(&built, &signed_response(tx)).is_err(),
                "mutation {mutation}"
            );
        }
    }

    #[test]
    fn money_out_builders_keep_recipient_and_financial_owner_distinct() {
        for operation in ["settle_position", "claim_referral"] {
            let built = unsigned_packet(&snapshot(operation, true)).unwrap();
            let tx: VersionedTransaction = bincode::deserialize(&built.bytes).unwrap();
            assert_eq!(tx.message.instructions().len(), 1);
            assert_eq!(tx.message.static_account_keys()[0].to_string(), key(3));
            if operation == "claim_referral" {
                assert!(tx
                    .message
                    .static_account_keys()
                    .iter()
                    .any(|k| k.to_string() == key(12)));
                assert_eq!(
                    tx.message.instructions()[0].data,
                    instruction::ClaimReferral { amount: 10_000_000 }.data()
                );
            }
        }
    }

    #[test]
    fn malformed_or_mismatched_source_snapshot_never_reaches_the_signer() {
        for (name, value) in [
            ("program", json!(key(15))),
            ("expectedEpoch", json!("4294967296")),
            ("gross", json!(100_000_000)),
            ("outcome", json!(8)),
            ("clientIntentId", json!("g".repeat(32))),
            ("operation_kind", json!("send")),
        ] {
            let mut bad = snapshot("buy", false);
            bad[name] = value;
            assert!(unsigned_packet(&bad).is_err(), "{name}");
        }
    }

    #[test]
    fn unsigned_and_changed_returned_wires_are_not_successful_direct_receipts() {
        // This isolated signature-control key never leaves RAM and never sends.
        // All actual direct acceptance signatures use the sole FP003 port.
        let signer = Keypair::new();
        let mut input = snapshot("buy", false);
        for field in ["buyer", "feePayer", "rentPayer"] {
            input[field] = json!(signer.pubkey().to_string());
        }
        let built = unsigned_packet(&input).unwrap();
        let response = json!({"schema":MONEY_SCHEMA,"kind":"signed", "wireBase64":STANDARD.encode(&built.bytes),
        "signature":bs58::encode([0;64]).into_string(), "message_sha256":built.message_sha256,
        "signature_sha256":sha(&[0;64]),"signature_length":"64","cached":false});
        assert!(validate_signed(&built, &response).is_err());
        let mut transaction: VersionedTransaction = bincode::deserialize(&built.bytes).unwrap();
        transaction.signatures[0] = signer.sign_message(&transaction.message.serialize());
        let signature = transaction.signatures[0].as_ref();
        let mut valid = response.clone();
        valid["wireBase64"] = json!(STANDARD.encode(bincode::serialize(&transaction).unwrap()));
        valid["signature"] = json!(bs58::encode(signature).into_string());
        valid["signature_sha256"] = json!(sha(signature));
        assert!(validate_signed(&built, &valid).is_ok());
        let mut changed = valid;
        changed["message_sha256"] = json!("0".repeat(64));
        assert!(validate_signed(&built, &changed).is_err());
    }

    #[test]
    fn native_account_and_spl_balances_are_exact_and_owner_checked() {
        let mut bytes = vec![0; 165];
        bytes[64..72].copy_from_slice(&u64::MAX.to_le_bytes());
        bytes[108] = 1;
        let token =
            json!({"owner":TOKEN_PROGRAM,"data":STANDARD.encode(&bytes),"executable":false});
        assert_eq!(token_balance(&token).unwrap(), u64::MAX);
        let mut bad = token;
        bad["owner"] = json!(key(5));
        assert!(token_balance(&bad).is_err());
        let mut view = account(&state::Position::default());
        assert!(decode_account::<state::Position>(&view).is_ok());
        view["executable"] = json!(true);
        assert!(decode_account::<state::Position>(&view).is_err());
    }

    #[test]
    fn late_empty_census_and_rpc_genesis_are_not_controlled_genesis_evidence() {
        let ready = json!({"schema":MONEY_SCHEMA,"kind":"ready","context_slot":"1", "genesis":key(3), "program":market_client::ID.to_string(),"mint":key(7),"census":{"context_slot":"1","accounts":[]}});
        assert_eq!(
            origin_declaration(&ready, &Value::Null).unwrap_err(),
            "public_genesis_response"
        );
        let mut at_zero = ready;
        at_zero["context_slot"] = json!("0");
        at_zero["census"]["context_slot"] = json!("0");
        assert_eq!(
            origin_declaration(&at_zero, &Value::Null).unwrap_err(),
            "public_genesis_response"
        );
    }

    fn public_origin() -> (Value, Value) {
        let ready = json!({"schema":MONEY_SCHEMA,"kind":"ready","rpc":"http://127.0.0.1:12345/",
            "genesis":key(3),"program":market_client::ID.to_string(),"mint":key(7),
            "context_slot":"99","census":{"context_slot":"99","accounts":[]},
            "pins":{"elf_sha256":"ab".repeat(32),"fixture_sha256":"cd".repeat(32)}});
        let artifact = json!({"schema":MONEY_SCHEMA,"kind":"public_genesis",
            "artifact_schema":"flashpoint.public-genesis/v1","path":"/tmp/fp004/public-genesis.bin",
            "byte_length":"128","sha256":"ef".repeat(32),"genesis":key(3),"pins":ready["pins"]});
        (ready, artifact)
    }

    #[test]
    fn same_owner_alternate_settlement_uses_the_original_selected_destination() {
        let mut input = snapshot("settle_position", true);
        input["settlementDestination"] = json!(key(12));
        let mut bytes = vec![0; 165];
        bytes[..32].copy_from_slice(&[7; 32]);
        bytes[32..64].copy_from_slice(&[3; 32]);
        bytes[108] = 1;
        input["preState"]["referralRecipient"] =
            json!({"owner":TOKEN_PROGRAM,"data":STANDARD.encode(bytes),"executable":false});
        let built = unsigned_packet(&input).unwrap();
        let tx: VersionedTransaction = bincode::deserialize(&built.bytes).unwrap();
        assert!(tx
            .message
            .static_account_keys()
            .iter()
            .any(|k| k.to_string() == key(12)));
        assert!(!tx
            .message
            .static_account_keys()
            .iter()
            .any(|k| k.to_string() == key(4)));
        assert_eq!(tx.message.static_account_keys()[0].to_string(), key(3));
    }

    #[test]
    fn alternate_settlement_refuses_a_wrong_owner_mint_or_unbound_destination() {
        let mut input = snapshot("settle_position", true);
        input["settlementDestination"] = json!(key(12));
        let mut bytes = vec![0; 165];
        bytes[..32].copy_from_slice(&[7; 32]);
        bytes[32..64].copy_from_slice(&[3; 32]);
        bytes[108] = 1;
        let view = json!({"owner":TOKEN_PROGRAM,"data":STANDARD.encode(&bytes),"executable":false});
        for bad in ["owner", "mint", "unbound"] {
            let mut changed = input.clone();
            changed["preState"]["referralRecipient"] = view.clone();
            match bad {
                "owner" => {
                    let mut b = bytes.clone();
                    b[32..64].copy_from_slice(&[4; 32]);
                    changed["preState"]["referralRecipient"]["data"] = json!(STANDARD.encode(b));
                }
                "mint" => {
                    let mut b = bytes.clone();
                    b[..32].copy_from_slice(&[4; 32]);
                    changed["preState"]["referralRecipient"]["data"] = json!(STANDARD.encode(b));
                }
                _ => changed["settlementDestination"] = json!(key(42)),
            }
            assert!(unsigned_packet(&changed).is_err(), "{bad}");
        }
        input["operation_kind"] = json!("claim_referral");
        input["operationKinds"] = json!(["claim_referral"]);
        assert!(
            unsigned_packet(&input).is_err(),
            "alternate settlement field cannot alter referral authority"
        );
    }

    #[test]
    fn public_artifact_declaration_binds_independent_bytes_without_a_late_census_witness() {
        let (ready, artifact) = public_origin();
        let manifest = origin_declaration(&ready, &artifact).unwrap();
        assert_eq!(
            manifest["proof"]["kind"],
            "controlled_local_genesis_artifact"
        );
        assert_eq!(
            manifest["proof"]["public_genesis"]["sha256"],
            artifact["sha256"]
        );
        assert_eq!(manifest["proof"]["genesis_config_digest"], "03".repeat(32));
        assert_ne!(
            manifest["proof"]["genesis_config_digest"],
            artifact["sha256"]
        );
        assert_eq!(manifest["proof"]["elf_digest"], ready["pins"]["elf_sha256"]);
        assert_eq!(manifest["origin_slot"], 0);
        assert_eq!(manifest["origin_signature"], Value::Null);
    }

    #[test]
    fn public_artifact_response_is_closed_and_bound_to_ready_pins_and_genesis() {
        let (ready, artifact) = public_origin();
        for (field, value) in [
            ("schema", json!("other")),
            ("kind", json!("ready")),
            ("artifact_schema", json!("other")),
            ("genesis", json!(key(4))),
            ("pins", json!({"elf_sha256":"00".repeat(32)})),
            ("undeclared", json!(true)),
        ] {
            let mut bad = artifact.clone();
            bad[field] = value;
            assert!(origin_declaration(&ready, &bad).is_err(), "{field}");
        }
        let mut bad_ready = ready.clone();
        bad_ready["program"] = json!(key(4));
        assert!(origin_declaration(&bad_ready, &artifact).is_err());
        let mut bad_ready = ready.clone();
        bad_ready["pins"]["elf_sha256"] = json!("00".repeat(32));
        let mut bad_artifact = artifact.clone();
        bad_artifact["pins"] = bad_ready["pins"].clone();
        assert!(origin_declaration(&bad_ready, &bad_artifact).is_err());
    }

    #[test]
    fn public_artifact_paths_lengths_and_digests_stay_inside_the_native_owner_contract() {
        let (ready, artifact) = public_origin();
        for (field, value) in [
            ("path", json!("public-genesis.bin")),
            ("path", json!("/tmp/a/../public-genesis.bin")),
            ("path", json!("/tmp/private-ledger.bin")),
            ("path", json!("/tmp/.public-genesis.bin")),
            ("byte_length", json!("0")),
            ("byte_length", json!("0128")),
            ("byte_length", json!("4194305")),
            ("byte_length", json!(128)),
            ("sha256", json!("EF".repeat(32))),
            ("sha256", json!("f".repeat(63))),
        ] {
            let mut bad = artifact.clone();
            bad[field] = value;
            assert!(
                origin_declaration(&ready, &bad).is_err(),
                "{field}={}",
                bad[field]
            );
        }
    }

    #[test]
    fn a_declared_public_file_is_not_admitted_before_existing_native_source_verification() {
        use flashpoint_keeper::indexer::{history, run};
        let dir = std::env::temp_dir().join(format!("fp004-origin-control-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        let path = dir.join("public-genesis.bin");
        std::fs::write(&path, b"not a native public GenesisConfig").unwrap();
        let (ready, mut artifact) = public_origin();
        artifact["path"] = json!(path);
        artifact["byte_length"] = json!(b"not a native public GenesisConfig".len().to_string());
        artifact["sha256"] = json!(sha(b"not a native public GenesisConfig"));
        let manifest = origin_declaration(&ready, &artifact).unwrap();
        let manifest_path = dir.join("public.origin.json");
        std::fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        let parsed = run::read_manifest(&manifest_path).unwrap();
        // Source rejects before any RPC request: this test has no listener/network.
        assert!(matches!(
            history::probe_local_origin(
                &parsed,
                &literal_rpc("http://127.0.0.1:1/").unwrap(),
                None
            ),
            Err(history::OriginProbeError::Source)
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn authoritative_inventory_requires_each_of_the_twelve_native_event_routes() {
        use flashpoint_keeper::indexer::codec::EventKind::*;
        let all = [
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
        assert!(require_event_inventory(&all).is_ok());
        for removed in 0..all.len() {
            let mut missing = all.to_vec();
            missing.remove(removed);
            missing.push(all[if removed == 0 { 1 } else { 0 }]); // duplicate a retained route
            assert!(
                require_event_inventory(&missing).is_err(),
                "{:?}",
                all[removed]
            );
        }
    }

    fn rollback_fixture() -> (Value, Value, Value) {
        let signer = Keypair::new();
        let buyer = signer.pubkey();
        let referrer: solana_pubkey::Pubkey = key(8).parse().unwrap();
        let market_id = [21; 32];
        let pda = |seeds: &[&[u8]]| {
            solana_pubkey::Pubkey::find_program_address(seeds, &market_client::ID).0
        };
        let market_key = pda(&[b"market", &market_id]);
        let position_key = pda(&[b"position", market_key.as_ref(), buyer.as_ref()]);
        let accrual_key = pda(&[b"ref", market_key.as_ref(), referrer.as_ref()]);
        let mut input = snapshot("buy", true);
        let mut market = state::Market {
            version: 1,
            market_id,
            k: 2,
            alpha_q64: state::ALPHA_Q64,
            reserve_r: 98_000_000,
            fee_locked: 2_000_000,
            total_gross: 100_000_000,
            buy_count: 1,
            event_seq: 2,
            ..Default::default()
        };
        market.outcomes[0].r = 98_000_000;
        market.outcomes[0].s = 1u128 << 64;
        for outcome in &mut market.outcomes {
            outcome.p = state::P0_Q64;
        }
        let position = state::Position {
            version: 1,
            market: market_key,
            authority: buyer,
            rent_refund_to: buyer,
            gross_paid: 100_000_000,
            buy_count: 1,
            ..Default::default()
        };
        let accrual = state::ReferralAccrual {
            version: 1,
            market: market_key,
            referrer,
            ..Default::default()
        };
        for (name, address) in [
            ("buyer", buyer),
            ("feePayer", buyer),
            ("rentPayer", buyer),
            ("market", market_key),
            ("position", position_key),
            ("referralAccrual", accrual_key),
            ("config", pda(&[b"config"])),
            ("vault", pda(&[b"vault", market_key.as_ref()])),
        ] {
            input[name] = json!(address.to_string());
        }
        input["phase"] = json!("1");
        input["genesis"] = json!(key(3));
        input["pins"] = json!({"elf_sha256":"ab".repeat(32),"fixture_sha256":"cd".repeat(32)});
        let mut pre = json!({});
        for name in ROLLBACK_ACCOUNT_NAMES {
            let address = if name == "payer" {
                input["buyer"].clone()
            } else {
                input.get(name).cloned().unwrap_or(json!(key(40)))
            };
            pre[name] = json!({"address":address,"owner":key(0),"data":"","executable":false,
                "lamports":"1000000","rentEpoch":"0","context_slot":"2"});
        }
        for (name, value) in [
            ("market", account(&market)),
            ("position", account(&position)),
            ("referralAccrual", account(&accrual)),
        ] {
            let mut value = value;
            value["address"] = pre[name]["address"].clone();
            pre[name] = value;
        }
        for name in ["buyerToken", "vault", "referralVault", "referralRecipient"] {
            let mut bytes = vec![0; 165];
            bytes[..32].copy_from_slice(
                &input["mint"]
                    .as_str()
                    .unwrap()
                    .parse::<solana_pubkey::Pubkey>()
                    .unwrap()
                    .to_bytes(),
            );
            let authority = if name == "buyerToken" {
                buyer
            } else {
                market_key
            };
            bytes[32..64].copy_from_slice(authority.as_ref());
            bytes[64..72].copy_from_slice(&1_000_000_000u64.to_le_bytes());
            bytes[108] = 1;
            pre[name]["owner"] = json!(TOKEN_PROGRAM);
            pre[name]["data"] = json!(STANDARD.encode(bytes));
        }
        input["preState"] = pre;
        let ready = json!({"rpc":input["rpc"],"genesis":input["genesis"],"program":input["program"],
            "mint":input["mint"],"pins":input["pins"],"wallets":[{"address":buyer.to_string(),"token":input["buyerToken"]},{"address":key(30)},{"address":referrer.to_string()}]});
        let built = rollback_packet(&input).unwrap();
        let mut tx: VersionedTransaction = bincode::deserialize(&built.bytes).unwrap();
        tx.signatures[0] = signer.sign_message(&tx.message.serialize());
        let bytes = bincode::serialize(&tx).unwrap();
        let sig = tx.signatures[0].as_ref();
        let response = json!({"schema":MONEY_SCHEMA,"kind":"rollback_cpi_probe","scenario_id":"equalizer_yes","wallet_id":"0",
            "rpc":input["rpc"],"genesis":input["genesis"],"program":input["program"],"pins":input["pins"],
            "preState":input["preState"],"prestate_sha256":rollback_account_digest(&input["preState"]).unwrap(),
            "minContextSlot":input["minContextSlot"],"blockhash":input["blockhash"],"lastValidBlockHeight":input["lastValidBlockHeight"],
            "wireBase64":STANDARD.encode(&bytes),"signature":bs58::encode(sig).into_string(),"message_sha256":sha(&tx.message.serialize()),
            "packet_sha256":sha(&bytes),"signature_sha256":sha(sig),"signature_length":"64","cached":false,
            "expected_instruction_index":"3","expected_error_code":"6404"});
        (ready, input, response)
    }

    fn failed_raw(response: &Value, input: &Value) -> Value {
        use anchor_lang::{AnchorSerialize, Discriminator};
        let tx: VersionedTransaction = bincode::deserialize(
            &STANDARD
                .decode(response["wireBase64"].as_str().unwrap())
                .unwrap(),
        )
        .unwrap();
        let message = match &tx.message {
            VersionedMessage::Legacy(m) => m,
            _ => unreachable!(),
        };
        let native: state::Market = decode_account(&input["preState"]["market"]).unwrap();
        let quote = curve_math::quote(curve_math::QuoteInput {
            total_micro: native.reserve_r,
            own_micro: native.outcomes[0].r,
            supply_q64: native.outcomes[0].s,
            price_q64: native.outcomes[0].p,
            net_micro: 98_000_000,
            alpha_q64: native.alpha_q64,
        })
        .unwrap();
        let event = market_client::events::Bought {
            envelope: market_client::events::MarketEnvelope {
                schema_version: 1,
                market: input["market"].as_str().unwrap().parse().unwrap(),
                event_seq: 3,
                slot: 8,
                unix_ts: 10,
            },
            authority: message.account_keys[0],
            outcome: 0,
            gross: 100_000_000,
            fee: 2_000_000,
            net: 98_000_000,
            shares: quote.quantity_q64,
            cashback: 0,
            referrer: Some(input["referrer"].as_str().unwrap().parse().unwrap()),
            referral_amount: 0,
            epoch: 0,
            client_intent_id: [250; 16],
            post_r: 196_000_000,
            post_s: native.outcomes[0].s + quote.quantity_q64,
            post_p: quote.price_q64,
        };
        let mut wire = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
        wire.extend(market_client::events::Bought::DISCRIMINATOR);
        event.serialize(&mut wire).unwrap();
        let program_index = message
            .account_keys
            .iter()
            .position(|k| *k == market_client::ID)
            .unwrap();
        let event_authority = solana_pubkey::Pubkey::find_program_address(
            &[b"__event_authority"],
            &market_client::ID,
        )
        .0;
        let authority_index = message
            .account_keys
            .iter()
            .position(|k| *k == event_authority)
            .unwrap();
        json!({"version":"legacy","slot":8,"blockTime":10,"transaction":{"signatures":[response["signature"]],
            "message":{"header":message.header,"accountKeys":message.account_keys.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "recentBlockhash":message.recent_blockhash.to_string(),"instructions":message.instructions.iter().map(|i|json!({"programIdIndex":i.program_id_index,"accounts":i.accounts,"data":bs58::encode(&i.data).into_string()})).collect::<Vec<_>>() }},
            "meta":{"err":{"InstructionError":[3,{"Custom":6404}]},"fee":5000,"preBalances":[1000000],"postBalances":[995000],
            "innerInstructions":[{"index":2,"instructions":[{"programIdIndex":program_index,"accounts":[authority_index],"data":bs58::encode(wire).into_string(),"stackHeight":2}]}]}})
    }

    #[test]
    fn rollback_response_is_closed_and_context_bound() {
        let (ready, input, response) = rollback_fixture();
        assert!(validate_rollback(&ready, &input, &response).is_ok());
        for (field, value) in [
            ("extra", json!(true)),
            ("expected_error_code", json!("06404")),
            ("expected_instruction_index", json!("2")),
            ("rpc", json!("http://127.0.0.1:54321/")),
            ("genesis", json!(key(55))),
            ("pins", json!({})),
            ("wallet_id", json!("1")),
        ] {
            let mut bad = response.clone();
            bad[field] = value;
            assert!(validate_rollback(&ready, &input, &bad).is_err(), "{field}");
        }
    }
    #[test]
    fn rollback_original_four_instructions_and_signature_are_immutable() {
        let (ready, input, response) = rollback_fixture();
        let expected = rollback_packet(&input).unwrap();
        let tx: VersionedTransaction = bincode::deserialize(&expected.bytes).unwrap();
        assert_eq!(tx.message.instructions().len(), 4);
        assert_eq!(tx.message.instructions()[0].data, vec![2, 192, 92, 21, 0]);
        assert_eq!(
            tx.message.instructions()[1].data,
            vec![3, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        for field in [
            "wireBase64",
            "signature",
            "message_sha256",
            "packet_sha256",
            "signature_sha256",
        ] {
            let mut bad = response.clone();
            bad[field] = json!(if field == "wireBase64" {
                STANDARD.encode(&expected.bytes)
            } else {
                "0".repeat(64)
            });
            assert!(validate_rollback(&ready, &input, &bad).is_err(), "{field}");
        }
    }
    #[test]
    fn rollback_prestate_requires_canonical_first_buy_and_native_pdas() {
        let (ready, input, response) = rollback_fixture();
        for field in ["position", "market", "referralAccrual"] {
            let mut bad = response.clone();
            bad["preState"][field]["address"] = json!(key(50));
            assert!(validate_rollback(&ready, &input, &bad).is_err());
        }
        let mut before = input.clone();
        before["preState"]["position"] = account(&state::Position::default());
        assert!(rollback_packet(&before).is_err());
        let mut bad = response.clone();
        bad["prestate_sha256"] = json!("00".repeat(32));
        assert!(validate_rollback(&ready, &input, &bad).is_err());
    }
    #[test]
    fn rollback_failed_receipt_preserves_original_legacy_version() {
        let (ready, input, response) = rollback_fixture();
        let signed = validate_rollback(&ready, &input, &response).unwrap();
        let raw = failed_raw(&response, &input);
        assert!(validate_rollback_receipt(&signed, &raw, 8, &input).is_ok());
        let mut accepted = Vec::new();
        for (label, version) in [
            ("missing", None),
            ("null", Some(Value::Null)),
            ("v0", Some(json!(0))),
            ("v1", Some(json!(1))),
            ("string_zero", Some(json!("0"))),
        ] {
            let mut bad = raw.clone();
            match version {
                Some(version) => bad["version"] = version,
                None => {
                    bad.as_object_mut().unwrap().remove("version");
                }
            }
            // Keep numeric versions valid for the shared decoder so refusal
            // must bind this receipt to the original Legacy packet.
            if bad["version"] == 0 {
                bad["transaction"]["message"]["addressTableLookups"] = json!([]);
                bad["meta"]["loadedAddresses"] = json!({"writable":[],"readonly":[]});
            } else if bad["version"] == 1 {
                bad["transaction"]["message"]["transactionConfig"] = json!({
                    "computeUnitLimit":null,"heapSize":null,
                    "loadedAccountsDataSizeLimit":null,"priorityFee":null
                });
            }
            if validate_rollback_receipt(&signed, &bad, 8, &input).is_ok() {
                accepted.push(label);
            }
        }
        assert!(
            accepted.is_empty(),
            "non-Legacy receipt accepted: {accepted:?}"
        );
    }

    #[test]
    fn rollback_original_signed_receipt_accepts_native_outer_stack_height_one() {
        let (ready, input, response) = rollback_fixture();
        let signed = validate_rollback(&ready, &input, &response).unwrap();
        let mut raw = failed_raw(&response, &input);
        let instructions = raw["transaction"]["message"]["instructions"]
            .as_array_mut()
            .unwrap();
        assert_eq!(instructions.len(), 4);
        for outer in instructions {
            outer["stackHeight"] = json!(1);
        }
        let original = raw.clone();
        assert_eq!(validate_rollback_receipt(&signed, &raw, 8, &input), Ok(()));
        assert_eq!(raw, original);
    }

    #[test]
    fn rollback_outer_instructions_accept_only_absent_null_or_one_stack_height() {
        let (ready, input, response) = rollback_fixture();
        let signed = validate_rollback(&ready, &input, &response).unwrap();
        let baseline = failed_raw(&response, &input);
        assert!(validate_rollback_receipt(&signed, &baseline, 8, &input).is_ok());
        let mut raw = baseline.clone();
        for outer in raw["transaction"]["message"]["instructions"]
            .as_array_mut()
            .unwrap()
        {
            // Retain the optional outer metadata representation as well.
            outer["stackHeight"] = Value::Null;
        }
        let original = raw.clone();
        assert!(
            validate_rollback_receipt(&signed, &raw, 8, &input).is_ok(),
            "authenticated original receipt with outer stackHeight:null"
        );
        assert_eq!(raw, original);

        let mut mixed = baseline.clone();
        for (index, outer) in mixed["transaction"]["message"]["instructions"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            match index % 3 {
                0 => {}
                1 => outer["stackHeight"] = Value::Null,
                _ => outer["stackHeight"] = json!(1),
            }
        }
        let original = mixed.clone();
        assert_eq!(
            validate_rollback_receipt(&signed, &mixed, 8, &input),
            Ok(())
        );
        assert_eq!(mixed, original);

        for outer in raw["transaction"]["message"]["instructions"]
            .as_array_mut()
            .unwrap()
        {
            outer["stackHeight"] = json!(1);
        }
        assert_eq!(validate_rollback_receipt(&signed, &raw, 8, &input), Ok(()));

        let mut accepted = Vec::new();
        for index in 0..raw["transaction"]["message"]["instructions"]
            .as_array()
            .unwrap()
            .len()
        {
            for (label, field, value) in [
                ("stack_zero", "stackHeight", json!(0)),
                ("stack_negative", "stackHeight", json!(-1)),
                ("stack_two", "stackHeight", json!(2)),
                ("stack_higher", "stackHeight", json!(3)),
                ("stack_float", "stackHeight", json!(1.0)),
                ("stack_string", "stackHeight", json!("null")),
                ("stack_string_one", "stackHeight", json!("1")),
                ("stack_bool", "stackHeight", json!(false)),
                ("stack_array", "stackHeight", json!([])),
                ("stack_object", "stackHeight", json!({})),
                ("extra_null", "extra", Value::Null),
                ("extra_value", "extra", json!(true)),
                ("program", "programIdIndex", json!(255)),
                ("accounts", "accounts", json!([255])),
                ("data", "data", json!("1")),
            ] {
                let mut bad = raw.clone();
                bad["transaction"]["message"]["instructions"][index][field] = value;
                if validate_rollback_receipt(&signed, &bad, 8, &input).is_ok() {
                    accepted.push(format!("{index}:{label}"));
                }
            }
            for field in ["programIdIndex", "accounts", "data"] {
                let mut bad = raw.clone();
                bad["transaction"]["message"]["instructions"][index]
                    .as_object_mut()
                    .unwrap()
                    .remove(field);
                if validate_rollback_receipt(&signed, &bad, 8, &input).is_ok() {
                    accepted.push(format!("{index}:missing_{field}"));
                }
            }
        }
        let mut reordered = raw.clone();
        reordered["transaction"]["message"]["instructions"]
            .as_array_mut()
            .unwrap()
            .swap(0, 1);
        if validate_rollback_receipt(&signed, &reordered, 8, &input).is_ok() {
            accepted.push("reordered".to_owned());
        }
        for field in ["header", "account_keys", "blockhash", "signature"] {
            let mut bad = raw.clone();
            match field {
                "header" => {
                    bad["transaction"]["message"]["header"]["numRequiredSignatures"] = json!(0)
                }
                "account_keys" => bad["transaction"]["message"]["accountKeys"][0] = json!(key(50)),
                "blockhash" => bad["transaction"]["message"]["recentBlockhash"] = json!(key(50)),
                _ => {
                    bad["transaction"]["signatures"][0] =
                        json!(bs58::encode([50; 64]).into_string())
                }
            }
            if validate_rollback_receipt(&signed, &bad, 8, &input).is_ok() {
                accepted.push(field.to_owned());
            }
        }
        assert!(
            accepted.is_empty(),
            "mutated outer instructions accepted: {accepted:?}"
        );
    }

    #[test]
    fn rollback_failed_receipt_requires_exact_error_and_authenticated_earlier_buy() {
        let (ready, input, response) = rollback_fixture();
        let signed = validate_rollback(&ready, &input, &response).unwrap();
        let raw = failed_raw(&response, &input);
        assert!(validate_rollback_receipt(&signed, &raw, 8, &input).is_ok());
        for (path, value) in [
            ("error", json!({"InstructionError":[2,{"Custom":6404}]})),
            ("authority", json!([])),
            ("stack", json!(3)),
            ("stack_one", json!(1)),
            ("group", json!(3)),
        ] {
            let mut bad = raw.clone();
            match path {
                "error" => bad["meta"]["err"] = value,
                "authority" => {
                    bad["meta"]["innerInstructions"][0]["instructions"][0]["accounts"] = value
                }
                "stack" | "stack_one" => {
                    bad["meta"]["innerInstructions"][0]["instructions"][0]["stackHeight"] = value
                }
                _ => bad["meta"]["innerInstructions"][0]["index"] = value,
            };
            assert!(
                validate_rollback_receipt(&signed, &bad, 8, &input).is_err(),
                "{path}"
            );
        }
        let mut bad = raw.clone();
        bad["meta"]["err"] = Value::Null;
        assert!(validate_rollback_receipt(&signed, &bad, 8, &input).is_err());
    }
    #[test]
    fn rollback_earlier_buy_must_match_native_quote_not_just_its_event_label() {
        use anchor_lang::{AnchorDeserialize, AnchorSerialize, Discriminator};
        let (ready, input, response) = rollback_fixture();
        let signed = validate_rollback(&ready, &input, &response).unwrap();
        let mut raw = failed_raw(&response, &input);
        let encoded = raw["meta"]["innerInstructions"][0]["instructions"][0]["data"]
            .as_str()
            .unwrap();
        let bytes = bs58::decode(encoded).into_vec().unwrap();
        let mut event = market_client::events::Bought::deserialize(&mut &bytes[16..]).unwrap();
        event.shares += 1;
        let mut bytes = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
        bytes.extend(market_client::events::Bought::DISCRIMINATOR);
        event.serialize(&mut bytes).unwrap();
        raw["meta"]["innerInstructions"][0]["instructions"][0]["data"] =
            json!(bs58::encode(bytes).into_string());
        assert!(validate_rollback_receipt(&signed, &raw, 8, &input).is_err());
    }

    #[test]
    fn rollback_economic_accounts_are_unchanged_and_payer_fee_is_measured() {
        let (_, input, response) = rollback_fixture();
        let raw = failed_raw(&response, &input);
        let before = input["preState"].clone();
        let mut after = before.clone();
        after["payer"]["lamports"] = json!("995000");
        assert!(validate_rollback_effects(&before, &after, &raw).is_ok());
        for name in [
            "buyerToken",
            "position",
            "vault",
            "referralAccrual",
            "payer",
        ] {
            let mut bad = after.clone();
            bad[name]["data"] = json!("AA==");
            assert!(
                validate_rollback_effects(&before, &bad, &raw).is_err(),
                "{name}"
            );
        }
        let mut bad = after.clone();
        bad["payer"]["lamports"] = json!("994999");
        assert!(validate_rollback_effects(&before, &bad, &raw).is_err());
    }

    #[test]
    fn rpc_bindings_and_simulation_refusals_cannot_be_relabelled_as_actual_evidence() {
        let mut input = snapshot("buy", false);
        input["rpc"] = json!("http://example.com:8899");
        assert!(unsigned_packet(&input).is_err());
        let evidence =
            json!({"kind":"negative","executed_failure":false,"evidence_class":"simulated"});
        assert!(!actual_failed_receipt(&evidence));
    }
}

#[test]
fn direct_success_and_failed_receipts_separated() {
    let mut fixture = MoneyFixture::start().expect("shared FP003 money fixture required, no skip");
    // The consumer requests public genesis bytes and admits them through the
    // existing source owner before initialization. An unavailable proof is RED.
    let evidence =
        run_six_market_acceptance(&mut fixture).expect("FP004 actual direct SBF acceptance");
    record_runtime_acceptance(evidence).expect("mandatory report contract and native evidence");
}

#[test]
fn missing_origin_or_stream_stays_incomplete() {
    let mut fixture = MoneyFixture::start().expect("shared FP003 money fixture required, no skip");
    let evidence = run_unknown_origin_control(&mut fixture)
        .expect("unknown origin must remain incomplete after actual direct buy and restart");
    record_runtime_acceptance(evidence).expect("mandatory report contract and native evidence");
}

#[test]
fn disabled_runner_or_rebuild_only_is_red() {
    let mut fixture = MoneyFixture::start().expect("shared FP003 money fixture required, no skip");
    let evidence = run_disabled_runner_control(&mut fixture)
        .expect("direct receipt must not appear while the production runner is disabled");
    record_runtime_acceptance(evidence).expect("mandatory report contract and native evidence");
}
