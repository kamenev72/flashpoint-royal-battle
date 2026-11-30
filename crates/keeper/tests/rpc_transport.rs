use base64::{engine::general_purpose::STANDARD, Engine};
use flashpoint_keeper::rpc::{
    Commitment, DevnetRpc, LoopbackRpc, RpcError, RpcLimits, SignaturePageConfig,
};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

struct Mock {
    url: String,
    request: Receiver<Value>,
    task: JoinHandle<()>,
}

fn read_request(stream: &mut TcpStream) -> Value {
    serde_json::from_slice(&read_request_bytes(stream)).unwrap()
}

fn read_request_bytes(stream: &mut TcpStream) -> Vec<u8> {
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
    assert!(header.starts_with("POST / HTTP/1.1\r\n"));
    assert!(header.contains("\r\nConnection: close\r\n"));
    let length: usize = header
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length: "))
        .unwrap()
        .parse()
        .unwrap();
    let mut body = vec![0; length];
    stream.read_exact(&mut body).unwrap();
    body
}

fn mock_raw(raw: Vec<u8>) -> Mock {
    mock_action(move |stream| {
        let _ = stream.write_all(&raw);
    })
}

fn mock_action(action: impl FnOnce(&mut TcpStream) + Send + 'static) -> Mock {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let (tx, request) = mpsc::channel();
    let task = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        tx.send(read_request(&mut stream)).unwrap();
        action(&mut stream);
    });
    Mock { url, request, task }
}

fn http(body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

fn mock_result(result: Value) -> Mock {
    mock_raw(http(
        &json!({"jsonrpc":"2.0","id":1,"result":result}).to_string(),
    ))
}

fn finish(mock: Mock) -> Value {
    let value = mock.request.recv_timeout(Duration::from_secs(3)).unwrap();
    mock.task.join().unwrap();
    value
}

fn client(mock: &Mock) -> LoopbackRpc {
    LoopbackRpc::new(&mock.url, RpcLimits::default()).unwrap()
}

fn hash(byte: u8) -> String {
    bs58::encode([byte; 32]).into_string()
}

fn signature(byte: u8) -> String {
    bs58::encode([byte; 64]).into_string()
}

fn snapshot(value: Value, slot: u64) -> Value {
    json!({"context":{"slot":slot,"apiVersion":"3.1.10"},"value":value})
}

fn account() -> Value {
    json!({"owner":hash(4),"data":[STANDARD.encode([1,2,3]),"base64"],
        "executable":false,"lamports":u64::MAX,"rentEpoch":u64::MAX,"space":3})
}

#[test]
fn only_literal_loopback_urls_are_admitted() {
    for url in ["http://127.0.0.1:1/", "http://[::1]:65535/"] {
        assert!(LoopbackRpc::new(url, RpcLimits::default()).is_ok(), "{url}");
    }
    for url in [
        "http://localhost:8899/",
        "https://127.0.0.1:8899/",
        "http://127.0.0.2:8899/",
        "http://0.0.0.0:8899/",
        "http://[::ffff:127.0.0.1]:8899/",
        "http://127.1:8899/",
        "http://2130706433:8899/",
        "http://127.0.0.1:8899",
        "http://127.0.0.1/",
        "http://user@127.0.0.1:8899/",
        "http://127.0.0.1:8899/?x=1",
        "http://127.0.0.1:8899/#x",
        "http://127.0.0.1:8899/path",
        "http://127.0.0.1:0/",
        "http://127.0.0.1:08899/",
        "http://127.0.0.1:+8899/",
        "http://127.0.0.1:65536/",
        "http://127.0.0.1:8899/\r\nHost: evil",
    ] {
        assert_eq!(
            LoopbackRpc::new(url, RpcLimits::default()).unwrap_err(),
            RpcError::InvalidEndpoint
        );
    }
}

#[test]
fn devnet_transport_is_explicit_and_has_one_fixed_https_endpoint() {
    assert!(DevnetRpc::new("https://api.devnet.solana.com", RpcLimits::default()).is_ok());
    for url in [
        "https://api.mainnet-beta.solana.com",
        "https://api.testnet.solana.com",
        "http://api.devnet.solana.com",
        "https://api.devnet.solana.com/",
        "https://api.devnet.solana.com:443",
        "https://user@api.devnet.solana.com",
        "https://api.devnet.solana.com?token=public",
        "https://api.devnet.solana.com#fragment",
        "https://api.devnet.solana.com/path",
        "https://API.DEVNET.SOLANA.COM",
        "http://127.0.0.1:8899/",
    ] {
        assert_eq!(
            DevnetRpc::new(url, RpcLimits::default()).unwrap_err(),
            RpcError::InvalidEndpoint,
            "{url}"
        );
    }
    assert_eq!(
        LoopbackRpc::new("https://api.devnet.solana.com", RpcLimits::default()).unwrap_err(),
        RpcError::InvalidEndpoint
    );
}

#[test]
fn explicit_devnet_mode_does_not_waive_transport_bounds() {
    let mut limits = RpcLimits::default();
    limits.max_body_bytes = 8_388_609;
    assert_eq!(
        DevnetRpc::new("https://api.devnet.solana.com", limits).unwrap_err(),
        RpcError::InvalidLimits
    );
    limits = RpcLimits::default();
    limits.exchange_timeout = Duration::ZERO;
    assert_eq!(
        DevnetRpc::new("https://api.devnet.solana.com", limits).unwrap_err(),
        RpcError::InvalidLimits
    );
}

#[test]
fn devnet_timeout_policy_cannot_be_widened_by_caller_limits() {
    for field in 0..4 {
        let mut limits = RpcLimits::default();
        let long = Duration::from_secs(11);
        match field {
            0 => limits.connect_timeout = long,
            1 => limits.read_timeout = long,
            2 => limits.write_timeout = long,
            _ => limits.exchange_timeout = long,
        }
        assert_eq!(
            DevnetRpc::new("https://api.devnet.solana.com", limits).unwrap_err(),
            RpcError::InvalidLimits
        );
    }
    let permitted = RpcLimits {
        connect_timeout: Duration::from_secs(10),
        read_timeout: Duration::from_secs(10),
        write_timeout: Duration::from_secs(10),
        exchange_timeout: Duration::from_secs(10),
        ..RpcLimits::default()
    };
    assert!(DevnetRpc::new("https://api.devnet.solana.com", permitted).is_ok());
}

#[test]
fn sender_rpc_adapter_child() {
    if std::env::var_os("FP005_RPC_ADAPTER_CONTROL").is_none() {
        return;
    }
    let mock = mock_result(json!(hash(7)));
    let rpc = client(&mock);
    assert_eq!(
        flashpoint_keeper::sender::SenderRpc::genesis_hash(&rpc).unwrap(),
        [7; 32]
    );
    assert_eq!(finish(mock)["method"], "getGenesisHash");
}

#[test]
fn shared_transport_keeps_existing_sender_rpc_adapter_nonrecursive() {
    // A broken adapter's stack overflow stays inside this synthetic child.
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "sender_rpc_adapter_child", "--nocapture"])
        .env("FP005_RPC_ADAPTER_CONTROL", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "sender RPC child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

#[test]
fn limits_must_be_positive_and_have_hard_caps() {
    let mut limits = RpcLimits::default();
    limits.exchange_timeout = Duration::ZERO;
    assert_eq!(
        LoopbackRpc::new("http://127.0.0.1:1/", limits).unwrap_err(),
        RpcError::InvalidLimits
    );
    let mut limits = RpcLimits::default();
    limits.max_body_bytes = usize::MAX;
    assert_eq!(
        LoopbackRpc::new("http://127.0.0.1:1/", limits).unwrap_err(),
        RpcError::InvalidLimits
    );
    let mut limits = RpcLimits::default();
    limits.max_chunks = 0;
    assert_eq!(
        LoopbackRpc::new("http://127.0.0.1:1/", limits).unwrap_err(),
        RpcError::InvalidLimits
    );
}

#[test]
fn redirects_and_proxy_environment_are_not_followed() {
    let redirected = TcpListener::bind("127.0.0.1:0").unwrap();
    redirected.set_nonblocking(true).unwrap();
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    proxy.set_nonblocking(true).unwrap();
    let raw = format!(
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{}/\r\nContent-Length: 0\r\n\r\n",
        redirected.local_addr().unwrap()
    );
    let mock = mock_raw(raw.into_bytes());
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "proxy_environment_child", "--nocapture"])
        .env("FP002_SYNTHETIC_RPC_URL", &mock.url)
        .env(
            "HTTP_PROXY",
            format!("http://{}/", proxy.local_addr().unwrap()),
        )
        .env(
            "http_proxy",
            format!("http://{}/", proxy.local_addr().unwrap()),
        )
        .env(
            "ALL_PROXY",
            format!("http://{}/", proxy.local_addr().unwrap()),
        )
        .env("NO_PROXY", "")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    finish(mock);
    assert_eq!(
        redirected.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(
        proxy.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn proxy_environment_child() {
    if let Ok(url) = std::env::var("FP002_SYNTHETIC_RPC_URL") {
        assert_eq!(
            LoopbackRpc::new(&url, RpcLimits::default())
                .unwrap()
                .genesis_hash(),
            Err(RpcError::HttpStatus(307))
        );
    }
}

#[test]
fn oversized_or_ambiguous_http_response_is_refused() {
    let bad = [
        "HTTP/1.1 200 OK\r\nContent-Length: 1\r\ncontent-length: 1\r\n\r\n0",
        "HTTP/1.1 200 OK\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n0",
        "HTTP/1.1 200 OK\r\nContent-Length: 01\r\n\r\n0",
        "HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n0",
        "HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551616\r\n\r\n0",
        "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 1\r\n\r\n0",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n0\r\n\r\n",
        "HTTP/1.1 200 OK\r\nContent-Length: 1\r\n bad: folded\r\n\r\n0",
        "HTTP/1.1 200 OK\r\nBad: a\u{0}b\r\nContent-Length: 1\r\n\r\n0",
        "HTTP/1.1 200 OK\nContent-Length: 1\n\n0",
        "HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n00",
        "HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n0",
        "HTTP/1.1 200 OK\r\n\r\n0",
    ];
    for response in bad {
        let mock = mock_raw(response.as_bytes().to_vec());
        assert!(client(&mock).genesis_hash().is_err(), "{response:?}");
        finish(mock);
    }
    let mock = mock_raw(b"HTTP/1.1 200 OK\r\nContent-Length: 1048577\r\n\r\n".to_vec());
    assert_eq!(client(&mock).genesis_hash(), Err(RpcError::LimitExceeded));
    finish(mock);
    let mock = mock_raw(format!("HTTP/1.1 200 OK\r\nX: {}\r\n\r\n", "a".repeat(8192)).into_bytes());
    assert_eq!(client(&mock).genesis_hash(), Err(RpcError::LimitExceeded));
    finish(mock);
}

#[test]
fn chunked_framing_is_strict_bounded_and_complete() {
    let body = json!({"jsonrpc":"2.0","id":1,"result":hash(1)}).to_string();
    let response = format!(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
        body.len(),
        body
    );
    let mock = mock_raw(response.into_bytes());
    assert_eq!(client(&mock).genesis_hash().unwrap(), [1; 32]);
    finish(mock);
    for suffix in [
        "z\r\n",
        "1;ext=x\r\na\r\n0\r\n\r\n",
        "1\r\na!\r\n0\r\n\r\n",
        "1\r\na\r\n",
        "0\r\nTrailer: x\r\n\r\n",
        "0\r\n\r\nx",
        "100001\r\n",
        "ffffffffffffffffffffffff\r\n",
    ] {
        let mock = mock_raw(
            format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{suffix}").into_bytes(),
        );
        assert!(client(&mock).genesis_hash().is_err(), "{suffix}");
        finish(mock);
    }
    let mock = mock_raw(
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n1\r\nb\r\n0\r\n\r\n"
            .to_vec(),
    );
    let mut limits = RpcLimits::default();
    limits.max_chunks = 1;
    assert_eq!(
        LoopbackRpc::new(&mock.url, limits).unwrap().genesis_hash(),
        Err(RpcError::LimitExceeded)
    );
    finish(mock);
}

#[test]
fn slow_and_truncated_exchange_respects_whole_deadline() {
    let mock = mock_action(|stream| {
        for byte in b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello" {
            if stream.write_all(&[*byte]).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    });
    let mut limits = RpcLimits::default();
    limits.exchange_timeout = Duration::from_millis(80);
    let start = Instant::now();
    assert_eq!(
        LoopbackRpc::new(&mock.url, limits).unwrap().genesis_hash(),
        Err(RpcError::Timeout)
    );
    assert!(start.elapsed() < Duration::from_secs(2));
    finish(mock);
    let mock = mock_raw(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nx".to_vec());
    assert_eq!(client(&mock).genesis_hash(), Err(RpcError::HttpFraming));
    finish(mock);
}

#[test]
fn rpc_id_version_result_error_and_unsigned_fields_are_checked() {
    for body in [
        "{\"jsonrpc\":\"1.0\",\"id\":1,\"result\":7}",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":7}",
        "{\"jsonrpc\":\"2.0\",\"id\":\"1\",\"result\":7}",
        "{\"jsonrpc\":\"2.0\",\"id\":1.0,\"result\":7}",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":7,\"error\":null}",
        "{\"jsonrpc\":\"2.0\",\"id\":1}",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":7.0}",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":-1}",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":18446744073709551616}",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":\"7\"}",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"id\":1,\"result\":7}",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-1.0,\"message\":\"x\"}}",
    ] {
        let mock = mock_raw(http(body));
        assert!(client(&mock).block_height(4).is_err(), "{body}");
        finish(mock);
    }
    let mock = mock_result(json!(u64::MAX));
    assert_eq!(client(&mock).block_height(u64::MAX).unwrap(), u64::MAX);
    let request = finish(mock);
    assert_eq!(
        request["params"],
        json!([{"commitment":"finalized","minContextSlot":u64::MAX}])
    );
    let mock = mock_raw(http("{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32016,\"message\":\"private text\",\"data\":{\"x\":1}}}"));
    let error = client(&mock).block_height(4).unwrap_err();
    assert_eq!(error, RpcError::Remote(-32016));
    assert!(!format!("{error:?} {error}").contains("private text"));
    finish(mock);
}

#[test]
fn finalized_requests_and_stale_context_are_checked() {
    let mock = mock_result(snapshot(
        json!({"blockhash":hash(2),"lastValidBlockHeight":u64::MAX}),
        7,
    ));
    let value = client(&mock).latest_blockhash(7).unwrap();
    assert_eq!(
        (
            value.context_slot,
            value.blockhash,
            value.last_valid_block_height
        ),
        (7, [2; 32], u64::MAX)
    );
    assert_eq!(
        finish(mock)["params"],
        json!([{"commitment":"finalized","minContextSlot":7}])
    );
    let mock = mock_result(snapshot(
        json!({"blockhash":hash(2),"lastValidBlockHeight":10}),
        6,
    ));
    assert_eq!(
        client(&mock).latest_blockhash(7),
        Err(RpcError::StaleContext)
    );
    finish(mock);
    let mock = mock_result(json!(6));
    assert_eq!(client(&mock).slot(7), Err(RpcError::StaleContext));
    finish(mock);
    let mock = mock_result(json!(u64::MAX));
    assert_eq!(client(&mock).slot(7).unwrap(), u64::MAX);
    assert_eq!(
        finish(mock)["params"],
        json!([{"commitment":"finalized","minContextSlot":7}])
    );
}

#[test]
fn accounts_are_one_typed_snapshot_with_exact_unsigned_values() {
    let mock = mock_result(snapshot(json!([account(), null]), 9));
    let result = client(&mock)
        .multiple_accounts(&[[3; 32], [5; 32]], 9)
        .unwrap();
    let account = result.accounts[0].as_ref().unwrap();
    assert_eq!(
        (account.owner, account.lamports, account.rent_epoch),
        ([4; 32], u64::MAX, u64::MAX)
    );
    assert_eq!(account.data, [1, 2, 3]);
    assert!(!account.executable);
    assert!(result.accounts[1].is_none());
    assert_eq!(result.context_slot, 9);
    assert_eq!(
        finish(mock)["params"],
        json!([[hash(3),hash(5)],{"commitment":"finalized","minContextSlot":9,"encoding":"base64"}])
    );
}

#[test]
fn malformed_account_encoding_width_duplicates_and_types_are_refused() {
    let original = account();
    let mutations = [
        ("owner", json!(bs58::encode([4; 31]).into_string())),
        ("data", json!(["AQI", "base64"])),
        ("data", json!(["AR==", "base64"])),
        ("data", json!(["AQID", "base64+zstd"])),
        ("data", json!(["AQID", "base64", "extra"])),
        ("executable", json!(1)),
        ("lamports", json!(1.0)),
        ("rentEpoch", json!("4")),
        ("space", json!(4)),
    ];
    for (field, value) in mutations {
        let mut account = original.clone();
        account[field] = value;
        let mock = mock_result(snapshot(json!([account]), 9));
        assert!(
            client(&mock).multiple_accounts(&[[1; 32]], 9).is_err(),
            "{field}"
        );
        finish(mock);
    }
    let body = format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{{\"context\":{{\"slot\":9,\"slot\":9}},\"value\":[{}]}}}}", original);
    let mock = mock_raw(http(&body));
    assert_eq!(
        client(&mock).multiple_accounts(&[[1; 32]], 9),
        Err(RpcError::InvalidJson)
    );
    finish(mock);
    let mock = mock_result(snapshot(json!([original]), 8));
    assert_eq!(
        client(&mock).multiple_accounts(&[[1; 32]], 9),
        Err(RpcError::StaleContext)
    );
    finish(mock);
}

#[test]
fn account_data_and_result_counts_are_bounded() {
    let mock = mock_result(snapshot(json!([account()]), 9));
    let mut limits = RpcLimits::default();
    limits.max_account_data_bytes = 2;
    assert_eq!(
        LoopbackRpc::new(&mock.url, limits)
            .unwrap()
            .multiple_accounts(&[[1; 32]], 9),
        Err(RpcError::LimitExceeded)
    );
    finish(mock);
    let mock = mock_result(snapshot(json!([null, null]), 9));
    assert_eq!(
        client(&mock).multiple_accounts(&[[1; 32]], 9),
        Err(RpcError::InvalidResponse)
    );
    finish(mock);
    let rpc = LoopbackRpc::new("http://127.0.0.1:1/", RpcLimits::default()).unwrap();
    assert_eq!(rpc.multiple_accounts(&[], 0), Err(RpcError::InvalidInput));
    assert_eq!(
        rpc.multiple_accounts(&[[1; 32]; 101], 0),
        Err(RpcError::InvalidInput)
    );
    assert_eq!(rpc.signature_statuses(&[]), Err(RpcError::InvalidInput));
    assert_eq!(
        rpc.signature_statuses(&[[1; 64]; 257]),
        Err(RpcError::InvalidInput)
    );
}

#[test]
fn confirmed_null_and_finalized_error_are_distinct_observations() {
    let statuses = json!([
        {"slot":5,"confirmations":3,"confirmationStatus":"confirmed","err":null,"status":{"Ok":null}},
        null,
        {"slot":6,"confirmations":null,"confirmationStatus":"finalized","err":{"InstructionError":[0,{"Custom":17}]},"status":{"Err":{"InstructionError":[0,{"Custom":17}]}}},
        {"slot":7,"confirmations":null,"confirmationStatus":null,"err":null},
    ]);
    let mock = mock_result(snapshot(statuses, 9));
    let result = client(&mock)
        .signature_statuses(&[[1; 64], [2; 64], [3; 64], [4; 64]])
        .unwrap();
    assert_eq!(result.context_slot, 9);
    let pending = result.statuses[0].as_ref().unwrap();
    assert_eq!(pending.commitment, Some(Commitment::Confirmed));
    assert!(pending.error.is_none());
    assert!(result.statuses[1].is_none());
    let failed = result.statuses[2].as_ref().unwrap();
    assert_eq!(failed.commitment, Some(Commitment::Finalized));
    assert_eq!(
        failed.error.as_ref().unwrap().value(),
        &json!({"InstructionError":[0,{"Custom":17}]})
    );
    assert_eq!(
        format!("{:?}", failed.error.as_ref().unwrap()),
        "TransactionFailure"
    );
    assert_eq!(result.statuses[3].as_ref().unwrap().commitment, None);
    let request = finish(mock);
    assert_eq!(
        request["params"][1],
        json!({"searchTransactionHistory":true})
    );
    assert_eq!(request["params"][0][0], signature(1));
}

#[test]
fn malformed_status_and_optional_field_shapes_are_refused() {
    let original = json!({"slot":5,"confirmations":null,"confirmationStatus":"finalized","err":null,"status":{"Ok":null}});
    for (key, value) in [
        ("slot", json!(5.0)),
        ("confirmations", json!(-1)),
        ("confirmationStatus", json!("rooted")),
        ("confirmationStatus", json!(true)),
        ("err", json!(false)),
        ("err", json!({})),
        ("status", json!({"Err":"AccountNotFound"})),
    ] {
        let mut status = original.clone();
        status[key] = value;
        let mock = mock_result(snapshot(json!([status]), 9));
        assert!(
            client(&mock).signature_statuses(&[[1; 64]]).is_err(),
            "{key}"
        );
        finish(mock);
    }
    let mock = mock_result(snapshot(json!([null]), 9));
    assert_eq!(
        client(&mock).signature_statuses(&[[1; 64], [2; 64]]),
        Err(RpcError::InvalidResponse)
    );
    finish(mock);
}

#[test]
fn send_preserves_bytes_and_only_returns_a_signature_receipt() {
    let bytes: Vec<_> = (0..1232).map(|i| (i % 251) as u8).collect();
    let mock = mock_result(json!(signature(8)));
    assert_eq!(client(&mock).send_transaction(&bytes, 7).unwrap(), [8; 64]);
    let request = finish(mock);
    assert_eq!(request["method"], "sendTransaction");
    assert_eq!(request["params"][0], STANDARD.encode(&bytes));
    assert_eq!(
        request["params"][1],
        json!({"encoding":"base64","skipPreflight":false,"preflightCommitment":"finalized","maxRetries":0,"minContextSlot":7})
    );
    let rpc = LoopbackRpc::new("http://127.0.0.1:1/", RpcLimits::default()).unwrap();
    assert_eq!(rpc.send_transaction(&[], 0), Err(RpcError::InvalidInput));
    assert_eq!(
        rpc.send_transaction(&[0; 1233], 0),
        Err(RpcError::InvalidInput)
    );
    let mock = mock_result(json!(bs58::encode([8; 63]).into_string()));
    assert_eq!(
        client(&mock).send_transaction(&bytes, 7),
        Err(RpcError::InvalidResponse)
    );
    finish(mock);
}

#[test]
fn truncated_send_is_not_retried() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let task = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_request(&mut stream);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{")
            .unwrap();
        drop(stream);
        listener.set_nonblocking(true).unwrap();
        thread::sleep(Duration::from_millis(50));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        request
    });
    assert_eq!(
        LoopbackRpc::new(&url, RpcLimits::default())
            .unwrap()
            .send_transaction(&[1, 2, 3], 7),
        Err(RpcError::HttpFraming)
    );
    assert_eq!(
        task.join().unwrap()["params"][0],
        STANDARD.encode([1, 2, 3])
    );
}

#[test]
fn failure_probe_preserves_wire_and_only_changes_named_preflight_policy() {
    let packet: Vec<_> = (0..1232).map(|i| (i % 251) as u8).collect();
    let original = packet.clone();
    for failure_probe in [false, true] {
        let mock = mock_result(json!(signature(8)));
        let rpc = client(&mock);
        let receipt = if failure_probe {
            rpc.send_transaction_failure_probe(&packet, u64::MAX)
        } else {
            rpc.send_transaction(&packet, u64::MAX)
        };
        assert_eq!(receipt, Ok([8; 64]));
        assert_eq!(packet, original);
        let request = finish(mock);
        assert_eq!(request["method"], "sendTransaction");
        assert_eq!(request["params"][0], STANDARD.encode(&original));
        assert_eq!(
            request["params"][1],
            json!({"encoding":"base64","skipPreflight":failure_probe,
                "preflightCommitment":"finalized","maxRetries":0,"minContextSlot":u64::MAX})
        );
    }
}

#[test]
fn failure_probe_rejects_packet_and_request_bounds_before_rpc() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let rpc = LoopbackRpc::new(&url, RpcLimits::default()).unwrap();
    for packet in [vec![], vec![0; 1233]] {
        assert_eq!(
            rpc.send_transaction_failure_probe(&packet, 0),
            Err(RpcError::InvalidInput)
        );
    }
    let limits = RpcLimits {
        max_body_bytes: 1,
        max_account_data_bytes: 1,
        ..RpcLimits::default()
    };
    assert_eq!(
        LoopbackRpc::new(&url, limits)
            .unwrap()
            .send_transaction_failure_probe(&[1], 0),
        Err(RpcError::LimitExceeded)
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn failure_probe_keeps_signature_and_json_rpc_response_guards() {
    for body in [
        json!({"jsonrpc":"2.0","id":1,"result":bs58::encode([8;63]).into_string()}),
        json!({"jsonrpc":"2.0","id":1,"result":bs58::encode([8;65]).into_string()}),
        json!({"jsonrpc":"2.0","id":1,"result":"not base58"}),
        json!({"jsonrpc":"2.0","id":1,"result":null}),
        json!({"jsonrpc":"2.0","id":2,"result":signature(8)}),
        json!({"jsonrpc":"1.0","id":1,"result":signature(8)}),
        json!({"jsonrpc":"2.0","id":1,"result":signature(8),"error":{"code":-32002,"message":"synthetic error"}}),
    ] {
        let mock = mock_raw(http(&body.to_string()));
        assert_eq!(
            client(&mock).send_transaction_failure_probe(&[1, 2, 3], 7),
            Err(RpcError::InvalidResponse)
        );
        assert_eq!(finish(mock)["params"][1]["skipPreflight"], true);
    }
    let mock = mock_raw(http(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"id\":1,\"result\":null}",
    ));
    assert_eq!(
        client(&mock).send_transaction_failure_probe(&[1, 2, 3], 7),
        Err(RpcError::InvalidJson)
    );
    finish(mock);
}

#[test]
fn failure_probe_does_not_retry_framing_or_remote_failures() {
    for remote in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let task = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_request(&mut stream);
            let response = if remote {
                http("{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32002,\"message\":\"synthetic private message\",\"data\":{\"opaque\":true}}}")
            } else {
                b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{".to_vec()
            };
            stream.write_all(&response).unwrap();
            drop(stream);
            listener.set_nonblocking(true).unwrap();
            thread::sleep(Duration::from_millis(50));
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
            request
        });
        let error = LoopbackRpc::new(&url, RpcLimits::default())
            .unwrap()
            .send_transaction_failure_probe(&[1, 2, 3], 7)
            .unwrap_err();
        assert_eq!(
            error,
            if remote {
                RpcError::Remote(-32002)
            } else {
                RpcError::HttpFraming
            }
        );
        assert!(!format!("{error:?} {error}").contains("synthetic private message"));
        let request = task.join().unwrap();
        assert_eq!(request["params"][0], STANDARD.encode([1, 2, 3]));
        assert_eq!(request["params"][1]["skipPreflight"], true);
    }
}

fn transaction_details() -> Value {
    json!({
        "slot":42,
        "blockTime":null,
        "meta":{
            "err":null,"fee":5000,"innerInstructions":[],
            "preBalances":[10000],"postBalances":[5000],
            "preTokenBalances":[],"postTokenBalances":[],
            "logMessages":["synthetic private transaction log"],"rewards":[],
            "loadedAddresses":{"readonly":[],"writable":[]},
            "computeUnitsConsumed":6000,"costUnits":7000,"status":{"Ok":null}
        },
        "transaction":{
            "message":{
                "accountKeys":[hash(1)],
                "header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":0},
                "instructions":[],"recentBlockhash":hash(2)
            },
            "signatures":[signature(3)]
        },
        "version":"legacy"
    })
}

#[test]
fn rent_exemption_uses_finalized_and_preserves_exact_unsigned_lamports() {
    for length in [0, 2, RpcLimits::default().max_account_data_bytes] {
        let mock = mock_result(json!(u64::MAX));
        assert_eq!(
            client(&mock).minimum_balance_for_rent_exemption(length),
            Ok(u64::MAX)
        );
        let request = finish(mock);
        assert_eq!(request["method"], "getMinimumBalanceForRentExemption");
        assert_eq!(
            request["params"],
            json!([length,{"commitment":"finalized"}])
        );
    }
}

#[test]
fn rent_exemption_rejects_oversized_account_lengths_before_transport() {
    let rpc = LoopbackRpc::new("http://127.0.0.1:1/", RpcLimits::default()).unwrap();
    for length in [RpcLimits::default().max_account_data_bytes + 1, usize::MAX] {
        assert_eq!(
            rpc.minimum_balance_for_rent_exemption(length),
            Err(RpcError::InvalidInput)
        );
    }
    let mut limits = RpcLimits::default();
    limits.max_account_data_bytes = 2;
    let rpc = LoopbackRpc::new("http://127.0.0.1:1/", limits).unwrap();
    assert_eq!(
        rpc.minimum_balance_for_rent_exemption(3),
        Err(RpcError::InvalidInput)
    );
    let mock = mock_result(json!(17));
    assert_eq!(
        LoopbackRpc::new(&mock.url, limits)
            .unwrap()
            .minimum_balance_for_rent_exemption(2),
        Ok(17)
    );
    finish(mock);
}

#[test]
fn rent_exemption_refuses_non_unsigned_or_overflowed_results() {
    for result in [
        json!(-1),
        json!(1.0),
        json!("1"),
        json!(null),
        json!(true),
        json!([]),
        json!({"value":1}),
    ] {
        let mock = mock_result(result);
        assert_eq!(
            client(&mock).minimum_balance_for_rent_exemption(1),
            Err(RpcError::InvalidResponse)
        );
        finish(mock);
    }
    let mock = mock_raw(http(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":18446744073709551616}",
    ));
    assert!(client(&mock).minimum_balance_for_rent_exemption(1).is_err());
    finish(mock);
}

#[test]
fn finalized_transaction_details_return_only_exact_measurement_fields() {
    let mut response = transaction_details();
    response["slot"] = json!(u64::MAX);
    response["meta"]["computeUnitsConsumed"] = json!(u64::MAX);
    let mock = mock_result(response);
    let details = client(&mock)
        .finalized_transaction_details(&[3; 64])
        .unwrap()
        .unwrap();
    assert_eq!(details.slot, u64::MAX);
    assert_eq!(details.compute_units_consumed, Some(u64::MAX));
    assert!(details.error.is_none());
    let debug = format!("{details:?}");
    assert!(!debug.contains("synthetic private transaction log"));
    assert!(!debug.contains(&signature(3)));
    assert!(!debug.contains(&hash(1)));
    let request = finish(mock);
    assert_eq!(request["method"], "getTransaction");
    assert_eq!(
        request["params"],
        json!([signature(3),{"commitment":"finalized","encoding":"json","maxSupportedTransactionVersion":1}])
    );
}

#[test]
fn finalized_transaction_null_is_absent_and_missing_compute_units_is_unknown() {
    let mock = mock_result(json!(null));
    assert_eq!(
        client(&mock).finalized_transaction_details(&[3; 64]),
        Ok(None)
    );
    finish(mock);
    let mut response = transaction_details();
    response["meta"]
        .as_object_mut()
        .unwrap()
        .remove("computeUnitsConsumed");
    let mock = mock_result(response);
    let details = client(&mock)
        .finalized_transaction_details(&[3; 64])
        .unwrap()
        .unwrap();
    assert_eq!(details.compute_units_consumed, None);
    assert_eq!(details.slot, 42);
    finish(mock);
}

#[test]
fn finalized_transaction_error_retains_the_existing_opaque_value() {
    for error in [
        json!("AccountNotFound"),
        json!({"InstructionError":[0,{"Custom":17}]}),
    ] {
        let mut response = transaction_details();
        response["meta"]["err"] = error.clone();
        response["meta"]["status"] = json!({"Err":error});
        let mock = mock_result(response);
        let details = client(&mock)
            .finalized_transaction_details(&[3; 64])
            .unwrap()
            .unwrap();
        let retained = details.error.unwrap();
        assert_eq!(retained.value(), &error);
        assert_eq!(
            format!("{retained:?} {retained}"),
            "TransactionFailure TransactionFailure"
        );
        assert_eq!(details.compute_units_consumed, Some(6000));
        finish(mock);
    }
}

#[test]
fn finalized_transaction_missing_or_malformed_core_fields_are_refused() {
    let original = transaction_details();
    for response in [
        json!([]),
        json!("not a transaction"),
        json!(0),
        json!(false),
    ] {
        let mock = mock_result(response);
        assert_eq!(
            client(&mock).finalized_transaction_details(&[3; 64]),
            Err(RpcError::InvalidResponse)
        );
        finish(mock);
    }
    for key in ["slot", "meta"] {
        let mut response = original.clone();
        response.as_object_mut().unwrap().remove(key);
        let mock = mock_result(response);
        assert_eq!(
            client(&mock).finalized_transaction_details(&[3; 64]),
            Err(RpcError::InvalidResponse),
            "{key}"
        );
        finish(mock);
    }
    for (key, value) in [
        ("slot", json!(-1)),
        ("slot", json!(1.0)),
        ("slot", json!("42")),
        ("slot", json!(null)),
        ("meta", json!(null)),
        ("meta", json!([])),
        ("version", json!(2)),
        ("version", json!(0.0)),
        ("version", json!(null)),
    ] {
        let mut response = original.clone();
        response[key] = value;
        let mock = mock_result(response);
        assert_eq!(
            client(&mock).finalized_transaction_details(&[3; 64]),
            Err(RpcError::InvalidResponse),
            "{key}"
        );
        finish(mock);
    }
    for key in ["err"] {
        let mut response = original.clone();
        response["meta"].as_object_mut().unwrap().remove(key);
        let mock = mock_result(response);
        assert_eq!(
            client(&mock).finalized_transaction_details(&[3; 64]),
            Err(RpcError::InvalidResponse)
        );
        finish(mock);
    }
    let body = original
        .to_string()
        .replace("\"slot\":42", "\"slot\":18446744073709551616");
    let mock = mock_raw(http(&format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{body}}}"
    )));
    assert!(client(&mock)
        .finalized_transaction_details(&[3; 64])
        .is_err());
    finish(mock);
}

#[test]
fn finalized_measurements_allow_bounded_unneeded_provider_fields() {
    let mut response = transaction_details();
    response["meta"]["returnData"] = json!({"programId":hash(5),"data":["AQID","base64"]});
    response["meta"]["futureProviderField"] = json!({"bounded":"synthetic opaque field"});
    response["futureProviderField"] = json!([1, 2, 3]);
    response["version"] = json!(1);
    let mock = mock_result(response);
    let details = client(&mock)
        .finalized_transaction_details(&[3; 64])
        .unwrap()
        .unwrap();
    assert_eq!(details.slot, 42);
    assert_eq!(details.compute_units_consumed, Some(6000));
    assert!(details.error.is_none());
    finish(mock);
}

#[test]
fn finalized_transaction_invalid_compute_units_and_errors_are_refused() {
    let original = transaction_details();
    for units in [
        json!(-1),
        json!(1.0),
        json!("6000"),
        json!(null),
        json!(true),
        json!([]),
        json!({}),
    ] {
        let mut response = original.clone();
        response["meta"]["computeUnitsConsumed"] = units;
        let mock = mock_result(response);
        assert_eq!(
            client(&mock).finalized_transaction_details(&[3; 64]),
            Err(RpcError::InvalidResponse)
        );
        finish(mock);
    }
    let body = original.to_string().replace(
        "\"computeUnitsConsumed\":6000",
        "\"computeUnitsConsumed\":18446744073709551616",
    );
    let mock = mock_raw(http(&format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{body}}}"
    )));
    assert!(client(&mock)
        .finalized_transaction_details(&[3; 64])
        .is_err());
    finish(mock);
    for error in [
        json!(false),
        json!(-1),
        json!([]),
        json!({}),
        json!("bad tag"),
        json!({"A":0,"B":0}),
        json!("A".repeat(129)),
    ] {
        let mut response = original.clone();
        response["meta"]["err"] = error.clone();
        response["meta"]["status"] = json!({"Err":error});
        let mock = mock_result(response);
        assert_eq!(
            client(&mock).finalized_transaction_details(&[3; 64]),
            Err(RpcError::InvalidResponse)
        );
        finish(mock);
    }
    let mut response = original;
    response["meta"]["status"] = json!({"Err":"AccountNotFound"});
    let mock = mock_result(response);
    assert_eq!(
        client(&mock).finalized_transaction_details(&[3; 64]),
        Err(RpcError::InvalidResponse)
    );
    finish(mock);
}

#[test]
fn metadata_methods_retain_bounded_rpc_error_categories() {
    for transaction in [false, true] {
        let mock = mock_raw(http("{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32016,\"message\":\"synthetic private RPC message\",\"data\":{\"x\":1}}}"));
        let error = if transaction {
            client(&mock)
                .finalized_transaction_details(&[3; 64])
                .unwrap_err()
        } else {
            client(&mock)
                .minimum_balance_for_rent_exemption(1)
                .unwrap_err()
        };
        assert_eq!(error, RpcError::Remote(-32016));
        assert!(!format!("{error:?} {error}").contains("synthetic private RPC message"));
        finish(mock);
    }
}

#[test]
fn simulation_is_verified_finalized_bounded_and_keeps_opaque_error() {
    let mock = mock_result(
        json!({"context":{"slot":42},"value":{"err":{"InstructionError":[0,{"Custom":7001}]},"unitsConsumed":123,"logs":["synthetic-only"]}}),
    );
    let result = client(&mock).simulate_transaction(&[1; 100], 41).unwrap();
    assert_eq!(result.context_slot, 42);
    assert_eq!(result.compute_units_consumed, Some(123));
    assert!(result.error.is_some());
    let request = finish(mock);
    assert_eq!(request["method"], "simulateTransaction");
    assert_eq!(
        request["params"][1],
        json!({"encoding":"base64","commitment":"finalized","minContextSlot":41,"sigVerify":true,"replaceRecentBlockhash":false})
    );
}
#[test]
fn simulation_rejects_bad_slot_units_and_oversized_input() {
    for value in [
        json!({"err":null,"unitsConsumed":-1}),
        json!({"err":null,"unitsConsumed":"12"}),
    ] {
        let mock = mock_result(json!({"context":{"slot":42},"value":value}));
        assert_eq!(
            client(&mock).simulate_transaction(&[1; 100], 41),
            Err(RpcError::InvalidResponse)
        );
        finish(mock);
    }
    let rpc = LoopbackRpc::new("http://127.0.0.1:1/", RpcLimits::default()).unwrap();
    assert_eq!(
        rpc.simulate_transaction(&[0; 1233], 0),
        Err(RpcError::InvalidInput)
    );
}

#[test]
fn reconciler_distinguishes_pending_finalized_context_from_other_rpc_errors() {
    use flashpoint_keeper::reconcile::{
        read_finalized, ExpectedRoles, ReconcileError, ReconcileRequest,
    };
    for code in [-32016, -32000] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let rpc = LoopbackRpc::new(
            &format!("http://{}/", listener.local_addr().unwrap()),
            RpcLimits::default(),
        )
        .unwrap();
        let task = thread::spawn(move || {
            for response in [
                json!({"jsonrpc":"2.0","id":1,"result":hash(7)}),
                json!({"jsonrpc":"2.0","id":1,"error":{"code":code,"message":"synthetic bounded error"}}),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let request = read_request(&mut stream);
                if request["method"] == "getMultipleAccounts" {
                    assert_eq!(request["params"][1]["minContextSlot"], 99);
                    assert_eq!(request["params"][1]["commitment"], "finalized");
                }
                stream.write_all(&http(&response.to_string())).unwrap();
            }
        });
        let request = ReconcileRequest {
            genesis: [7; 32],
            source: 7,
            fixture: 1,
            original_terms: vec![],
            persisted_floor: 99,
            observed_floor: 98,
            roles: ExpectedRoles {
                admin: [1; 32],
                creator: [2; 32],
                resolver: [3; 32],
                pauser: [4; 32],
                usdc_mint: [5; 32],
                rent_refund_to: [6; 32],
            },
        };
        assert_eq!(
            read_finalized(&rpc, &request).unwrap_err(),
            if code == -32016 {
                ReconcileError::ContextPending
            } else {
                ReconcileError::Rpc
            }
        );
        task.join().unwrap();
    }
}

#[test]
fn raw_receipts_preserve_meta_and_request_v1() {
    let response = transaction_details();
    let mock = mock_result(response.clone());
    assert_eq!(
        client(&mock).transaction_receipt(&[3; 64], &Commitment::Confirmed),
        Ok(Some(response))
    );
    assert_eq!(
        finish(mock)["params"][1],
        json!({"commitment":"confirmed","encoding":"json","maxSupportedTransactionVersion":1})
    );
    let mock = mock_result(json!(null));
    assert_eq!(
        client(&mock).block_receipt(42, &Commitment::Finalized),
        Ok(None)
    );
    assert_eq!(
        finish(mock)["params"][1]["maxSupportedTransactionVersion"],
        1
    );
}
#[test]
fn receipt_identity_version_and_processed_are_refused() {
    for (key, value) in [
        ("version", json!(2)),
        ("version", json!(1.0)),
        ("slot", json!(-1)),
        ("transaction", json!({"signatures":[signature(9)]})),
    ] {
        let mut response = transaction_details();
        response[key] = value;
        let mock = mock_result(response);
        assert_eq!(
            client(&mock).transaction_receipt(&[3; 64], &Commitment::Finalized),
            Err(RpcError::InvalidResponse)
        );
        finish(mock);
    }
    let rpc = LoopbackRpc::new("http://127.0.0.1:1/", RpcLimits::default()).unwrap();
    assert_eq!(
        rpc.transaction_receipt(&[3; 64], &Commitment::Processed),
        Err(RpcError::InvalidInput)
    );
}
#[test]
fn signature_pages_keep_same_slot_tails_and_null_time() {
    let entry = |s| json!({"signature":signature(s),"slot":42,"err":null,"blockTime":null,"confirmationStatus":"finalized","memo":null});
    let mock = mock_result(json!([entry(1), entry(2)]));
    let page = client(&mock)
        .signatures_for_address(
            &[4; 32],
            SignaturePageConfig {
                before: Some([3; 64]),
                until: Some([9; 64]),
                min_context_slot: 40,
                limit: 2,
            },
        )
        .unwrap();
    assert_eq!(page.len(), 2);
    assert_eq!(page[1].signature, [2; 64]);
    assert_eq!(page[0].block_time, None);
    assert_eq!(
        finish(mock)["params"][1],
        json!({"commitment":"finalized","minContextSlot":40,"limit":2,"before":signature(3),"until":signature(9)})
    );
    for entries in [
        json!([entry(1), entry(1)]),
        json!([entry(1),{"signature":signature(2),"slot":43,"err":null,"blockTime":null,"confirmationStatus":"finalized"}]),
        json!([entry(1), entry(2), entry(3)]),
    ] {
        let mock = mock_result(entries);
        assert!(client(&mock)
            .signatures_for_address(
                &[4; 32],
                SignaturePageConfig {
                    before: None,
                    until: None,
                    min_context_slot: 0,
                    limit: 2
                }
            )
            .is_err());
        finish(mock);
    }
}
#[test]
fn census_reuses_account_decoder_and_coherent_context() {
    let entry = json!({"pubkey":hash(2),"account":account()});
    let mock = mock_result(snapshot(json!([entry.clone()]), 42));
    let census = client(&mock).program_accounts(&[4; 32], 41).unwrap();
    assert_eq!(census.context_slot, 42);
    assert_eq!(census.accounts[0].pubkey, [2; 32]);
    assert_eq!(census.accounts[0].account.data, vec![1, 2, 3]);
    assert_eq!(
        finish(mock)["params"][1],
        json!({"commitment":"finalized","minContextSlot":41,"encoding":"base64","withContext":true})
    );
    let mock = mock_result(snapshot(json!([entry.clone(), entry]), 42));
    assert_eq!(
        client(&mock).program_accounts(&[4; 32], 41),
        Err(RpcError::InvalidResponse)
    );
    finish(mock);
}

#[test]
fn raw_receipt_null_metadata_failed_transaction_and_versions() {
    for version in [json!("legacy"), json!(0), json!(1)] {
        let mut response = transaction_details();
        response["version"] = version;
        response["meta"]["err"] = json!("AccountNotFound");
        response["meta"]["status"] = json!({"Err":"AccountNotFound"});
        let mock = mock_result(response.clone());
        assert_eq!(
            client(&mock).transaction_receipt(&[3; 64], &Commitment::Finalized),
            Ok(Some(response))
        );
        finish(mock);
    }
    let mut response = transaction_details();
    response["meta"] = Value::Null;
    let mock = mock_result(response);
    assert_eq!(
        client(&mock).transaction_receipt(&[3; 64], &Commitment::Confirmed),
        Ok(None)
    );
    finish(mock);
}

#[test]
fn block_receipts_preserve_order_and_refuse_bad_identity() {
    let mut tx = transaction_details();
    tx.as_object_mut().unwrap().remove("slot");
    let block = json!({"blockhash":hash(8),"previousBlockhash":hash(7),"parentSlot":41,"blockTime":null,"blockHeight":42,"transactions":[tx.clone()]});
    let mock = mock_result(block.clone());
    assert_eq!(
        client(&mock).block_receipt(42, &Commitment::Finalized),
        Ok(Some(block.clone()))
    );
    let request = finish(mock);
    assert_eq!(request["method"], "getBlock");
    assert_eq!(request["params"][0], 42);
    assert_eq!(request["params"][1]["transactionDetails"], "full");
    assert_eq!(request["params"][1]["rewards"], true);
    for (key, value) in [
        ("slot", json!(43)),
        ("parentSlot", json!(42)),
        ("blockhash", json!("bad")),
        ("transactions", json!([tx.clone(), tx.clone()])),
    ] {
        let mut bad = block.clone();
        bad[key] = value;
        let mock = mock_result(bad);
        assert_eq!(
            client(&mock).block_receipt(42, &Commitment::Finalized),
            Err(RpcError::InvalidResponse)
        );
        finish(mock);
    }
    let mut unavailable = block;
    unavailable["transactions"][0]["meta"] = Value::Null;
    let mock = mock_result(unavailable);
    assert_eq!(
        client(&mock).block_receipt(42, &Commitment::Finalized),
        Ok(None)
    );
    finish(mock);
}

#[test]
fn census_owner_stale_context_and_page_limits_are_refused() {
    let rpc = LoopbackRpc::new("http://127.0.0.1:1/", RpcLimits::default()).unwrap();
    for limit in [0, 1001, usize::MAX] {
        assert_eq!(
            rpc.signatures_for_address(
                &[4; 32],
                SignaturePageConfig {
                    before: None,
                    until: None,
                    min_context_slot: 0,
                    limit
                }
            ),
            Err(RpcError::InvalidInput)
        );
    }
    let mut wrong = account();
    wrong["owner"] = json!(hash(5));
    let mock = mock_result(snapshot(json!([{"pubkey":hash(2),"account":wrong}]), 42));
    assert_eq!(
        client(&mock).program_accounts(&[4; 32], 41),
        Err(RpcError::InvalidResponse)
    );
    finish(mock);
    let mock = mock_result(snapshot(json!([]), 40));
    assert_eq!(
        client(&mock).program_accounts(&[4; 32], 41),
        Err(RpcError::StaleContext)
    );
    finish(mock);
}


// Native exchange fixtures are public synthetic data. Their loopback response
// proves byte retention and transport issuance, never an authenticated Bank.
struct OriginalExchangeScript {
    url: String,
    requests: Receiver<Vec<u8>>,
    complete: mpsc::Sender<()>,
    task: JoinHandle<usize>,
}

fn original_exchange_script(raw: Vec<u8>) -> OriginalExchangeScript {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let (tx, requests) = mpsc::channel();
    let (complete, done) = mpsc::channel();
    let task = thread::spawn(move || {
        let start = Instant::now();
        let mut count = 0;
        let mut completed = false;
        loop {
            if !matches!(done.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                completed = true;
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    count += 1;
                    assert!(count <= 4, "unexpected retry loop");
                    // BSD/macOS accepted sockets inherit the listener's O_NONBLOCK.
                    stream.set_nonblocking(false).unwrap();
                    let _ = tx.send(read_request_bytes(&mut stream));
                    let _ = stream.write_all(&raw);
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    if completed {
                        return count;
                    }
                    assert!(start.elapsed() < Duration::from_secs(3), "script not closed");
                    thread::sleep(Duration::from_millis(1));
                }
                Err(error) => panic!("script accept failed: {error}"),
            }
        }
    });
    OriginalExchangeScript { url, requests, complete, task }
}

fn finish_original_exchange(script: OriginalExchangeScript) -> Vec<u8> {
    script.complete.send(()).unwrap();
    assert_eq!(script.task.join().unwrap(), 1, "exactly one physical RPC request");
    let requests: Vec<_> = script.requests.try_iter().collect();
    assert_eq!(requests.len(), 1);
    requests.into_iter().next().unwrap()
}

fn native_clock_fixture() -> ([u8; 32], Vec<u8>, Value) {
    let key: [u8; 32] = bs58::decode("SysvarC1ock11111111111111111111111111111111")
        .into_vec().unwrap().try_into().unwrap();
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&19_u64.to_le_bytes());
    bytes.extend_from_slice(&1700_i64.to_le_bytes());
    bytes.extend_from_slice(&2_u64.to_le_bytes());
    bytes.extend_from_slice(&3_u64.to_le_bytes());
    bytes.extend_from_slice(&1801_i64.to_le_bytes());
    assert_eq!(bytes.len(), 40);
    let value = json!({"owner":hash(0),"data":[STANDARD.encode(&bytes),"base64"],
        "executable":false,"lamports":1169280,"rentEpoch":u64::MAX,"space":40});
    (key, bytes, value)
}

#[test]
fn native_original_exchange_preserves_exact_request_entity_clock_and_key_order() {
    let (clock_key, clock_bytes, clock) = native_clock_fixture();
    let body = format!(" \n{{ \"id\": 1, \"jsonrpc\" : \"2.0\", \"result\" : {{ \"context\": {{ \"slot\": 19 }}, \"value\": [{},{},null] }} }}\t\n", account(), clock);
    let script = original_exchange_script(http(&body));
    let rpc = LoopbackRpc::new(&script.url, RpcLimits::default()).unwrap();
    let keys = [[5; 32], clock_key, [3; 32]];
    let exchange = rpc.native_multiple_accounts(&keys, 17).unwrap();
    assert_eq!(exchange.endpoint(), script.url);
    assert_eq!(exchange.transport(), flashpoint_keeper::rpc::RpcTransport::Loopback);
    assert_eq!(exchange.account_keys(), keys);
    assert_eq!(exchange.min_context_slot(), 17);
    assert_eq!(exchange.response_body(), body.as_bytes());
    assert_eq!(exchange.snapshot().context_slot, 19);
    assert_eq!(exchange.snapshot().accounts.len(), 3);
    assert_eq!(exchange.snapshot().accounts[0].as_ref().unwrap().data, [1, 2, 3]);
    assert_eq!(exchange.snapshot().accounts[1].as_ref().unwrap().data, clock_bytes);
    assert!(exchange.snapshot().accounts[2].is_none());
    let captured = finish_original_exchange(script);
    assert_eq!(exchange.request_body(), captured);
    let request: Value = serde_json::from_slice(exchange.request_body()).unwrap();
    assert_eq!(request, json!({"jsonrpc":"2.0","id":1,"method":"getMultipleAccounts",
        "params":[[hash(5),"SysvarC1ock11111111111111111111111111111111",hash(3)],
        {"commitment":"finalized","minContextSlot":17,"encoding":"base64"}]}));
    // Changing a caller-owned DTO cannot mutate or issue this capability.
    let mut dto = exchange.snapshot().clone();
    dto.context_slot = 999;
    dto.accounts[1].as_mut().unwrap().data.clear();
    assert_eq!(exchange.snapshot().context_slot, 19);
    assert_eq!(exchange.snapshot().accounts[1].as_ref().unwrap().data.len(), 40);
}

#[test]
fn native_original_exchange_and_legacy_snapshot_have_identical_parsing() {
    let body = json!({"jsonrpc":"2.0","id":1,"result":snapshot(json!([account(),null]),9)}).to_string();
    let script = original_exchange_script(http(&body));
    let rpc = LoopbackRpc::new(&script.url, RpcLimits::default()).unwrap();
    let exchange = rpc.native_multiple_accounts(&[[3;32],[5;32]],9).unwrap();
    let native_request = finish_original_exchange(script);
    let legacy = mock_raw(http(&body));
    let legacy_snapshot = client(&legacy).multiple_accounts(&[[3;32],[5;32]],9).unwrap();
    assert_eq!(exchange.snapshot(), &legacy_snapshot);
    assert_eq!(serde_json::from_slice::<Value>(&native_request).unwrap(), finish(legacy));
}

#[test]
fn native_original_exchange_retains_entity_bytes_after_chunk_framing() {
    let body = " \n{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"context\":{\"slot\":9},\"value\":[null]}}\t";
    let split = 13;
    let raw = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n{:x}\r\n{}\r\n0\r\n\r\n",
        split,&body[..split],body.len()-split,&body[split..]).into_bytes();
    let script = original_exchange_script(raw);
    let rpc = LoopbackRpc::new(&script.url, RpcLimits::default()).unwrap();
    let exchange = rpc.native_multiple_accounts(&[[3;32]],9).unwrap();
    assert_eq!(exchange.response_body(),body.as_bytes());
    assert_eq!(exchange.snapshot().accounts,vec![None]);
    assert_eq!(exchange.request_body(),finish_original_exchange(script));
}

#[test]
fn native_original_exchange_refuses_failed_malformed_truncated_and_oversize_bodies() {
    let cases = [
        (b"HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\n\r\n".to_vec(),RpcError::HttpStatus(503)),
        (http("{broken"),RpcError::InvalidJson),
        (b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n{}".to_vec(),RpcError::HttpFraming),
        (b"HTTP/1.1 200 OK\r\nContent-Length: 1048577\r\n\r\n".to_vec(),RpcError::LimitExceeded),
        (http("{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":null}"),RpcError::InvalidResponse),
        (http("{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32002,\"message\":\"synthetic\"}}"),RpcError::Remote(-32002)),
        (http("{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":null,\"error\":{\"code\":-1,\"message\":\"synthetic\"}}"),RpcError::InvalidResponse),
        (http("{\"jsonrpc\":\"2.0\",\"id\":1,\"id\":1,\"result\":null}"),RpcError::InvalidJson),
    ];
    for (raw,want) in cases {
        let script = original_exchange_script(raw);
        let rpc = LoopbackRpc::new(&script.url,RpcLimits::default()).unwrap();
        assert_eq!(rpc.native_multiple_accounts(&[[3;32]],9).unwrap_err(),want);
        finish_original_exchange(script);
    }
}

#[test]
fn native_original_exchange_refuses_stale_context_and_malformed_account_snapshots() {
    let mut bad_account = account();
    bad_account["space"] = json!(4);
    let cases = [
        (snapshot(json!([null]),8),RpcError::StaleContext),
        (snapshot(json!([null,null]),9),RpcError::InvalidResponse),
        (snapshot(json!([bad_account]),9),RpcError::InvalidResponse),
        (json!({"context":{"slot":"9"},"value":[null]}),RpcError::InvalidResponse),
    ];
    for (result,want) in cases {
        let body = json!({"jsonrpc":"2.0","id":1,"result":result}).to_string();
        let script = original_exchange_script(http(&body));
        let rpc = LoopbackRpc::new(&script.url,RpcLimits::default()).unwrap();
        assert_eq!(rpc.native_multiple_accounts(&[[3;32]],9).unwrap_err(),want);
        finish_original_exchange(script);
    }
}

#[test]
fn native_original_exchange_preserves_input_request_and_account_data_caps() {
    let rpc = LoopbackRpc::new("http://127.0.0.1:1/",RpcLimits::default()).unwrap();
    assert_eq!(rpc.native_multiple_accounts(&[],0).unwrap_err(),RpcError::InvalidInput);
    assert_eq!(rpc.native_multiple_accounts(&[[3;32];101],0).unwrap_err(),RpcError::InvalidInput);
    let tiny = RpcLimits {max_body_bytes:1,max_account_data_bytes:1,..RpcLimits::default()};
    let rpc = LoopbackRpc::new("http://127.0.0.1:1/",tiny).unwrap();
    assert_eq!(rpc.native_multiple_accounts(&[[3;32]],0).unwrap_err(),RpcError::LimitExceeded);
    let body = json!({"jsonrpc":"2.0","id":1,"result":snapshot(json!([account()]),9)}).to_string();
    let script = original_exchange_script(http(&body));
    let limits = RpcLimits {max_account_data_bytes:2,..RpcLimits::default()};
    let rpc = LoopbackRpc::new(&script.url,limits).unwrap();
    assert_eq!(rpc.native_multiple_accounts(&[[3;32]],9).unwrap_err(),RpcError::LimitExceeded);
    finish_original_exchange(script);
}


#[test]
fn confirmed_devnet_core_local_accounts_keep_original_confirmed_request_bytes() {
    let mock=mock_result(json!({"context":{"slot":107},"value":[null]}));
    let rpc=client(&mock);let keys=[[4;32]];
    let original=rpc.native_confirmed_user_accounts(&keys,100).unwrap();
    assert_eq!(original.snapshot().context_slot,107);
    assert_eq!(original.account_keys(),&keys);
    let expected=json!({"jsonrpc":"2.0","id":1,"method":"getMultipleAccounts","params":[
        [bs58::encode(keys[0]).into_string()],{"commitment":"confirmed","encoding":"base64","minContextSlot":100}]});
    assert_eq!(original.request_body(),expected.to_string().as_bytes());
    assert_eq!(finish(mock),expected);
}
#[test]
fn confirmed_devnet_core_local_lifetime_keeps_slot_separate_from_height() {
    let mock=mock_result(json!({"context":{"slot":107},"value":{"blockhash":hash(8),"lastValidBlockHeight":90}}));
    let original=client(&mock).original_confirmed_user_latest(100).unwrap();
    assert_eq!(original.latest().context_slot,107);assert_eq!(original.latest().last_valid_block_height,90);
    assert_eq!(original.min_context_slot(),100);
    assert_eq!(finish(mock),json!({"jsonrpc":"2.0","id":1,"method":"getLatestBlockhash","params":[{"commitment":"confirmed","minContextSlot":100}]}));
    let mock=mock_result(json!(80));
    let original=client(&mock).original_confirmed_user_height(100).unwrap();
    assert_eq!(original.height(),80);assert_eq!(original.min_context_slot(),100);
    assert_eq!(finish(mock),json!({"jsonrpc":"2.0","id":1,"method":"getBlockHeight","params":[{"commitment":"confirmed","minContextSlot":100}]}));
}
fn confirmed_devnet_core_unsigned_packet()->(Vec<u8>,[u8;32]) {
    let wallet=[4;32];let payer=anchor_lang::prelude::Pubkey::from(wallet);
    let message=solana_message::Message::new(&[],Some(&payer));
    let transaction=solana_transaction::Transaction::new_unsigned(message);
    (bincode::serialize(&transaction).unwrap(),wallet)
}
#[test]
fn confirmed_devnet_core_local_simulation_keeps_unsigned_packet_and_original_flags() {
    let (packet,wallet)=confirmed_devnet_core_unsigned_packet();
    let mock=mock_result(json!({"context":{"slot":107},"value":{"err":null,"accounts":[null]}}));
    let original=client(&mock).native_confirmed_user_simulation(&packet,&wallet,&[wallet],100).unwrap();
    assert_eq!(original.packet(),packet);assert_eq!(original.snapshot().context_slot,107);
    let expected=json!({"jsonrpc":"2.0","id":1,"method":"simulateTransaction","params":[STANDARD.encode(&packet),
        {"encoding":"base64","commitment":"confirmed","minContextSlot":100,"sigVerify":false,
         "replaceRecentBlockhash":false,"innerInstructions":true,"accounts":{"encoding":"base64","addresses":[bs58::encode(wallet).into_string()]}}]});
    assert_eq!(original.request_body(),expected.to_string().as_bytes());assert_eq!(finish(mock),expected);
}
#[test]
fn confirmed_devnet_core_local_costs_keep_message_fee_and_floor() {
    let (packet,wallet)=confirmed_devnet_core_unsigned_packet();
    let mock=mock_result(json!({"context":{"slot":107},"value":5000}));
    let original=client(&mock).native_confirmed_user_costs(&packet,&wallet,&[],100).unwrap();
    assert_eq!(original.context_slot(),107);assert_eq!(original.fee(),5000);
    assert_eq!(original.minimum(),100);assert!(original.rents().is_empty());
    let expected=json!({"jsonrpc":"2.0","id":1,"method":"getFeeForMessage","params":[STANDARD.encode(original.message()),
        {"commitment":"confirmed","minContextSlot":100}]});
    assert_eq!(original.exchanges()[0].0,expected.to_string().as_bytes());assert_eq!(finish(mock),expected);
}
