//! CR-053 (M29): `GET /healthz`, `/v1/extract` with an empty provider map, the
//! listener's serve step with graceful shutdown and the `site.toml` port step.
//! Each HTTP test serves on a loopback port and drives it with raw HTTP/1.1;
//! the chain runs on `toolaah_clock::FakeClock`, never `SystemClock`.
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use toolaah_ai_adapter::chain::ChainAdapter;
use toolaah_clock::{FakeClock, UtcTime};
use toolaah_ports::{AiAdapter, Error, ErrorCode, ExtractRequest, ExtractResponse};

/// Counts calls and always fails; `/healthz` must never reach it.
#[derive(Default)]
struct CountingPort {
    calls: Mutex<usize>,
}

#[async_trait]
impl AiAdapter for CountingPort {
    async fn extract(&self, _req: ExtractRequest) -> Result<ExtractResponse, Error> {
        *self.calls.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Err(Error::new(ErrorCode::Internal, "not expected"))
    }
}

/// One parsed HTTP response.
struct Reply {
    status: u16,
    content_type: String,
    body: String,
}

/// Sends one raw request to `addr` and reads the whole response.
async fn send(addr: SocketAddr, method: &str, path: &str, body: &[u8]) -> Reply {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    req.extend_from_slice(body);
    stream.write_all(&req).await.expect("write");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read");
    let text = String::from_utf8_lossy(&raw);
    let (head, body) = text.split_once("\r\n\r\n").expect("no header end");
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .expect("bad status line");
    let content_type = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.trim().to_owned())
        .unwrap_or_default();
    Reply {
        status,
        content_type,
        body: body.to_owned(),
    }
}

/// Serves `router(port)` on a loopback port and sends one request.
async fn call(port: Arc<dyn AiAdapter>, method: &str, path: &str, body: &[u8]) -> Reply {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let app = toolaah_ai_adapter::http::router(port);
    let server = tokio::spawn(async move { axum::serve(listener, app).await });
    let reply = send(addr, method, path, body).await;
    server.abort();
    reply
}

fn fake_chain() -> Arc<ChainAdapter> {
    let clock = Arc::new(FakeClock::new(UtcTime::from_unix_micros(0)));
    Arc::new(ChainAdapter::new(clock, HashMap::new()))
}

/// A `site.toml` in a fresh temp dir; the name is unique per test.
fn site_toml(name: &str, text: &str) -> PathBuf {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "cr053-{}-{}-{name}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("site.toml");
    std::fs::write(&path, text).expect("write site.toml");
    path
}

/// Shaped like `deploy/site/pc/site.toml`, with unrelated tables kept.
const PC_SITE: &str = r#"role = "primary"
site = "pc"

[http]
port = 8080

[db]
url = "postgresql://toolaah_app@toolaah-postgres:5432/toolaah"
password_file = "/run/secrets/pg_app_password"

[db.pool]
writes = 8

[ai_adapter]
url = "http://toolaah-ai-adapter:8080"

[tailnet]
host = "toolaah-pc"
"#;

#[tokio::test]
async fn healthz_ok_without_port_call() {
    let port = Arc::new(CountingPort::default());
    let reply = call(port.clone(), "GET", "/healthz", b"").await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.content_type, "application/json");
    let body: Value = serde_json::from_str(&reply.body).expect("json body");
    assert_eq!(body, json!({"status": "ok"}));
    assert_eq!(
        *port.calls.lock().unwrap_or_else(PoisonError::into_inner),
        0
    );
}

#[tokio::test]
async fn extract_empty_registry_is_validation() {
    let body = json!({
        "job": "wa_intent",
        "prompt_ver": "v1",
        "schema_ver": "v2",
        "input": {"text": "buy 1 kg"},
        "ctx": {},
        "chain": [{"provider": "mock", "cap_ms": 3000}],
        "claim_key": "msg-1",
        "attempt_id": 1,
        "cloud_window_ms": 5450,
        "local_deadline_ms": 12000
    });
    let body = serde_json::to_vec(&body).expect("encode");
    let reply = call(fake_chain(), "POST", "/v1/extract", &body).await;
    assert_eq!(reply.status, 422, "{}", reply.body);
    assert_eq!(reply.content_type, "application/problem+json");
    let problem: Value = serde_json::from_str(&reply.body).expect("json body");
    assert_eq!(problem["code"], "VALIDATION", "{problem}");
    assert_eq!(problem["code_num"], 1001, "{problem}");
}

#[test]
fn registry_is_empty_until_cr_054() {
    assert!(toolaah_ai_adapter::providers().is_empty());
}

#[tokio::test]
async fn serve_answers_healthz_then_shuts_down() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (stop, stopped) = oneshot::channel::<()>();
    let shutdown = async move {
        let _ = stopped.await;
    };
    let server = tokio::spawn(toolaah_ai_adapter::serve(listener, fake_chain(), shutdown));

    let reply = send(addr, "GET", "/healthz", b"").await;
    assert_eq!(reply.status, 200);
    let body: Value = serde_json::from_str(&reply.body).expect("json body");
    assert_eq!(body, json!({"status": "ok"}));

    stop.send(()).expect("server still waiting");
    let done = tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("serve returns within 5 s");
    done.expect("serve task").expect("serve Ok");
}

#[test]
fn config_port_from_pc_site() {
    let path = site_toml("pc", PC_SITE);
    assert_eq!(toolaah_ai_adapter::listen_port(&path).expect("port"), 8080);
}

#[test]
fn config_url_port_wins_over_http_port() {
    let path = site_toml(
        "url",
        "[http]\nport = 8080\n\n[ai_adapter]\nurl = \"http://127.0.0.1:18099\"\n",
    );
    assert_eq!(toolaah_ai_adapter::listen_port(&path).expect("port"), 18099);
}

#[test]
fn config_url_without_port_uses_http_port() {
    let path = site_toml(
        "noport",
        "[http]\nport = 9090\n\n[ai_adapter]\nurl = \"http://toolaah-ai-adapter/\"\n",
    );
    assert_eq!(toolaah_ai_adapter::listen_port(&path).expect("port"), 9090);
}

#[test]
fn config_missing_file_names_path() {
    let path = std::env::temp_dir().join("cr053-nonexistent-dir/site.toml");
    let err = toolaah_ai_adapter::listen_port(&path).expect_err("missing file");
    let line = err.to_string();
    assert!(line.contains(&path.display().to_string()), "{line}");
    assert!(!line.contains('\n'), "{line}");
}

#[test]
fn config_no_port_names_key() {
    let path = site_toml(
        "none",
        "[ai_adapter]\nurl = \"http://toolaah-ai-adapter\"\n",
    );
    let line = toolaah_ai_adapter::listen_port(&path)
        .expect_err("no port")
        .to_string();
    assert!(line.contains(&path.display().to_string()), "{line}");
    assert!(line.contains("http.port"), "{line}");
}

#[test]
fn config_bad_toml_is_one_line() {
    let path = site_toml("bad", "[http\nport = = 1\n");
    let line = toolaah_ai_adapter::listen_port(&path)
        .expect_err("bad toml")
        .to_string();
    assert!(line.contains(&path.display().to_string()), "{line}");
    assert!(!line.contains('\n'), "{line}");
}
