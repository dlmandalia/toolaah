//! U2.08 `wire/wa.rs`: WaFlow (M24), Idem (M03), WaParse (M23), Outbox (M21), Notify (M22) and the
//! `AiClient` (`AiAdapter` over HTTP to the adapter's `/v1/extract`) wired into the state, and the
//! unit-row routes `/v1/wa/inbound`, `/v1/wa/outbox`, `/v1/wa/outbox/{id}/ack`
//! (04-lld/02-w2-wiring §1-2; paths/wa.yaml; paths/extract.yaml). Error map per
//! 04-lld/00-contracts-api §4 and contracts/errors.toml: 2008 -> 409, 3001/3004/3006 -> 503.
//!
//! Tests marked `#[ignore = "blocked: ..."]` need a port impl, dependency, `Deps` field, route
//! mount or timeout class that is not on this base; each is listed in evidence/U2.08/defects.md.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::*;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use toolaah_api::routes::wa::WaOutboxSource;
use toolaah_clock::FakeClock;
use toolaah_core_bin::app::{PgConnector, StampOutboxSource, StampWaFlow, Startup};
use toolaah_core_bin::state::{Deps, Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_core_bin::wire::wa_flow::{StampAi, StampOutbox};
use toolaah_metrics::metrics::StampBook;
use toolaah_ports::*;
use toolaah_types::OutboxId;

/// Bridge bearer the wa routes check (core-v1.yaml `bridgeBearer`). No core-bin `BridgeAuth` is
/// wired yet (defects.md D7); the test token is what that wiring must accept in test mode.
const BEARER: &str = "Bearer test-bridge-token";

/// `Deps` over mocks with `outbox` as the M21 impl; `MockDb` has no expectations, so any DB call at
/// wire time panics.
fn deps_with(outbox: Arc<dyn Outbox>) -> Deps {
    let dp = deps_ports();
    Deps {
        db: Arc::new(MockDb::new()),
        clock: clock(),
        settings: dp.settings,
        outbox,
        ledger: dp.ledger,
        pg: None,
        units: None,
    }
}

fn builder() -> StateBuilder {
    StateBuilder::new(
        clock(),
        Arc::new(MockDb::new()),
        Arc::new(FakeMon::healthy()),
    )
}

/// `wire/wa.rs` alone: Outbox is the `Deps` M21 impl; the ports with no impl on this base stay
/// unset; no other unit's slot is touched; no I/O (`MockDb` without expectations).
#[test]
fn wire_wa_sets_outbox_from_deps_no_io() {
    let outbox: Arc<dyn Outbox> = Arc::new(MockOutbox::new());
    let mut b = builder();
    wire::wa::wire(&mut b, &deps_with(outbox.clone()));
    let state = b.build(Mode::Test).unwrap();
    let p = &state.ports;
    let wired = p.outbox.clone().expect("Outbox is wired");
    assert!(Arc::ptr_eq(&wired, &outbox), "Outbox is Deps.outbox");
    assert!(
        p.wa_flow.is_none(),
        "WaFlow: not a core-bin dependency (D1)"
    );
    assert!(p.wa_parse.is_none(), "WaParse: no port impl (D2)");
    assert!(p.notify.is_none(), "Notify: no port impl (D3)");
    assert!(
        p.idem.is_none(),
        "Idem: with pg: None neither wire file sets it (CR-114 sets it from wire/wa.rs with a PgDb)"
    );
    assert!(p.ai_adapter.is_none(), "AiAdapter: no AiClient (D5, D6)");
    assert!(p.settings.is_none() && p.read.is_none() && p.trade_service.is_none());
}

/// CR-114: `wire/wa.rs` alone with a lazy `PgDb` (unreachable URL, as in `pg_slots.rs`) sets `Idem`
/// to the `msg_claim` store and opens no connection.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn wire_wa_sets_idem_with_pg_no_io() {
    use toolaah_db::db::{DbConfig, PgDb};
    let clock = clock();
    let pg = Arc::new(
        PgDb::new(
            DbConfig::new("postgres://toolaah_app@127.0.0.1:1/none"),
            clock.clone(),
        )
        .unwrap(),
    );
    let mut deps = deps_with(Arc::new(MockOutbox::new()));
    deps.pg = Some(pg.clone());
    let mut b = builder();
    wire::wa::wire(&mut b, &deps);
    let state = b.build(Mode::Test).unwrap();
    assert!(
        state.ports.idem.is_some(),
        "Idem: IdemService over PgMsgClaimStore (CR-114)"
    );
    assert_eq!(pg.reads().size(), 0, "no reads connection at wire time");
}

/// `wire_all` at startup runs `wire/wa.rs`: the started app's Outbox slot is `Deps.outbox`.
#[tokio::test]
async fn wire_wa_in_wire_all() {
    let outbox: Arc<dyn Outbox> = Arc::new(MockOutbox::new());
    let mut deps = deps_ports();
    deps.outbox = outbox.clone();
    let app = spawn_app(Startup {
        mode: Mode::Test,
        clock: clock(),
        config: config(),
        connector: FakeConnector::ok(FakeMon::healthy()),
        deps: Some(deps),
        wire_extra: Some(Box::new(api_mocks)),
    })
    .await;
    let wired = app.state.ports.outbox.clone().expect("Outbox is wired");
    assert!(Arc::ptr_eq(&wired, &outbox), "Outbox is Deps.outbox");
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

/// The `AiClient` under test, posting to `{url}/v1/extract`. Blocked: `wire/wa.rs` has no
/// `AiClient`, because core-bin has no HTTP client dependency (D5) and `Deps` carries no
/// `ai_adapter.url` (D6). Once both land this returns `Arc::new(wire::wa::AiClient::new(..))`.
fn ai_client(url: &str) -> Arc<dyn AiAdapter> {
    panic!("blocked: no AiClient in wire/wa.rs (D5, D6); adapter {url}")
}

/// How the stand-in adapter answers each `/v1/extract` call.
#[derive(Clone, Copy)]
enum Reply {
    Ok,
    Exhausted,
    Busy,
    /// `ok` after this many wall-clock ms.
    Slow(u64),
}

const OK_BODY: &str = r#"{"status":"ok","json":{"intent":"deal"},"provider":"cloud-a","model":"m1","latency_ms":12,"queue_ms":0,"attempts":[{"provider":"cloud-a","outcome":"ok","ms":12}]}"#;
const EXHAUSTED_BODY: &str = r#"{"status":"exhausted","json":null,"provider":null,"model":null,"latency_ms":40,"queue_ms":0,"attempts":[{"provider":"cloud-a","outcome":"timeout","ms":40}]}"#;
const BUSY_BODY: &str = r#"{"type":"urn:toolaah:err:BUSY","title":"BUSY","status":503,"code":"BUSY","code_num":3004,"detail":"permits","trace_id":"t"}"#;

/// In-test HTTP/1.1 stand-in for the ai-adapter on `127.0.0.1:0`: counts TCP connections and
/// requests, records each request line and body, and keeps connections alive.
struct StandIn {
    url: String,
    conns: Arc<AtomicUsize>,
    hits: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<(String, String)>>>,
}

impl StandIn {
    async fn start(reply: Reply) -> StandIn {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let conns = Arc::new(AtomicUsize::new(0));
        let hits = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (c, h, r) = (conns.clone(), hits.clone(), requests.clone());
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                c.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(serve(sock, reply, h.clone(), r.clone()));
            }
        });
        StandIn {
            url,
            conns,
            hits,
            requests,
        }
    }

    fn conns(&self) -> usize {
        self.conns.load(Ordering::SeqCst)
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }

    fn last(&self) -> (String, String) {
        self.requests
            .lock()
            .unwrap()
            .last()
            .cloned()
            .unwrap_or_default()
    }
}

fn find(buf: &[u8], pat: &[u8]) -> Option<usize> {
    buf.windows(pat.len()).position(|w| w == pat)
}

fn content_length(head: &str) -> usize {
    head.lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse().ok())?
        })
        .unwrap_or(0)
}

/// One kept-alive connection: answers every request on it until the client closes.
async fn serve(
    mut sock: TcpStream,
    reply: Reply,
    hits: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<(String, String)>>>,
) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let end = loop {
            if let Some(i) = find(&buf, b"\r\n\r\n") {
                break i;
            }
            match sock.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        };
        let head = String::from_utf8_lossy(&buf[..end]).into_owned();
        let total = end + 4 + content_length(&head);
        while buf.len() < total {
            match sock.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        let body = String::from_utf8_lossy(&buf[end + 4..total]).into_owned();
        buf.drain(..total);
        hits.fetch_add(1, Ordering::SeqCst);
        let line = head.lines().next().unwrap_or("").to_string();
        requests.lock().unwrap().push((line, body));
        let (status, text) = match reply {
            Reply::Ok => (200, OK_BODY),
            Reply::Exhausted => (200, EXHAUSTED_BODY),
            Reply::Busy => (503, BUSY_BODY),
            Reply::Slow(ms) => {
                let until = tokio::time::Instant::now() + Duration::from_millis(ms);
                tokio::time::sleep_until(until).await;
                (200, OK_BODY)
            }
        };
        let kind = if status == 200 {
            "application/json"
        } else {
            "application/problem+json"
        };
        let res = format!(
            "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
             Connection: keep-alive\r\n\r\n{text}",
            text.len()
        );
        if sock.write_all(res.as_bytes()).await.is_err() {
            return;
        }
    }
}

/// An extract call for claim `wa:m-13` attempt 2 with the given windows.
fn extract_req(cloud_window_ms: u32, local_deadline_ms: u32) -> ExtractRequest {
    let mut r = ExtractRequest::default();
    r.job = "wa_intent".into();
    r.prompt_ver = "v1".into();
    r.schema_ver = "v1".into();
    r.input = r#"{"text":"b 10 kg 7500"}"#.into();
    r.ctx = "{}".into();
    r.chain = vec![
        ChainStep::new("cloud-a", Some(3000)),
        ChainStep::new("local", None),
    ];
    r.claim_key = "wa:m-13".into();
    r.attempt_id = 2;
    r.cloud_window_ms = cloud_window_ms;
    r.local_deadline_ms = local_deadline_ms;
    r
}

/// AT-FR-13-a for this unit: the `AiClient` posts the claim fence and windows to `/v1/extract`,
/// returns `ok`, maps `exhausted` to 3002 and busy to 3004 after exactly one request, and gives
/// 3003 once window + 200 ms has passed.
#[tokio::test]
#[ignore = "blocked: no AiClient: core-bin has no HTTP client dependency (D5) and Deps has no ai_adapter.url (D6), see evidence/U2.08/defects.md"]
async fn at_fr_13_a_wire_wa_ai_client_extract_deadline() {
    let ok = StandIn::start(Reply::Ok).await;
    let res = ai_client(&ok.url)
        .extract(extract_req(5450, 0))
        .await
        .unwrap();
    assert_eq!(res.status, ExtractStatus::Ok);
    assert_eq!(res.provider.as_deref(), Some("cloud-a"));
    assert!(res.json.unwrap_or_default().contains("deal"));
    let (line, body) = ok.last();
    assert!(line.starts_with("POST /v1/extract "), "{line}");
    let sent: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sent["claim_key"], "wa:m-13");
    assert_eq!(sent["attempt_id"], 2);
    assert_eq!(sent["cloud_window_ms"], 5450);
    assert_eq!(sent["local_deadline_ms"], 0);
    assert!(sent["input"].is_object() && sent["ctx"].is_object());
    assert_eq!(sent["chain"][1]["cap_ms"], Value::Null);

    let exhausted = StandIn::start(Reply::Exhausted).await;
    let err = ai_client(&exhausted.url)
        .extract(extract_req(5450, 0))
        .await
        .unwrap_err();
    assert_eq!(err.code.num(), 3002, "exhausted opens an ask");

    let busy = StandIn::start(Reply::Busy).await;
    let err = ai_client(&busy.url)
        .extract(extract_req(5450, 0))
        .await
        .unwrap_err();
    assert_eq!(err.code.num(), 3004, "busy fails fast");
    assert_eq!(busy.hits(), 1, "busy is not retried");

    let window = 300u64;
    let slow = StandIn::start(Reply::Slow(3000)).await;
    let client = ai_client(&slow.url);
    let start = tokio::time::Instant::now();
    let err = client
        .extract(extract_req(window as u32, 0))
        .await
        .unwrap_err();
    let elapsed = start.elapsed();
    assert_eq!(err.code.num(), 3003, "past window + 200 ms is DEADLINE");
    assert!(
        elapsed >= Duration::from_millis(window + 200 - 50),
        "{elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_millis(window + 200 + 250),
        "{elapsed:?}"
    );
    assert_eq!(slow.hits(), 1, "one attempt, no retry");

    // Both windows set: the larger one + 200 ms (spec Assumptions).
    let slow = StandIn::start(Reply::Slow(3000)).await;
    let start = tokio::time::Instant::now();
    let err = ai_client(&slow.url)
        .extract(extract_req(100, 400))
        .await
        .unwrap_err();
    let elapsed = start.elapsed();
    assert_eq!(err.code.num(), 3003);
    assert!(elapsed >= Duration::from_millis(550), "{elapsed:?}");
    assert!(
        elapsed < Duration::from_millis(400 + 200 + 250),
        "{elapsed:?}"
    );
}

/// Two sequential calls on one `AiClient` reuse one kept-alive TCP connection.
#[tokio::test]
#[ignore = "blocked: no AiClient: core-bin has no HTTP client dependency (D5) and Deps has no ai_adapter.url (D6), see evidence/U2.08/defects.md"]
async fn wire_wa_ai_client_reuses_connection() {
    let stand_in = StandIn::start(Reply::Ok).await;
    let client = ai_client(&stand_in.url);
    client.extract(extract_req(5450, 0)).await.unwrap();
    client.extract(extract_req(5450, 0)).await.unwrap();
    assert_eq!(stand_in.hits(), 2);
    assert_eq!(
        stand_in.conns(),
        1,
        "one keep-alive connection for two calls"
    );
}

/// No I/O at wire time: an `AiClient` aimed at a closed port is built without connecting, and
/// `wire` returns over a `MockDb` with no expectations. When D6 lands the URL goes into `Deps`.
#[tokio::test]
#[ignore = "blocked: no AiClient (D5) and no ai_adapter.url in Deps (D6), see evidence/U2.08/defects.md"]
async fn wire_wa_no_io_at_wire_time_closed_ai_url() {
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let _client = ai_client(&url);
    let mut b = builder();
    wire::wa::wire(&mut b, &deps_with(Arc::new(MockOutbox::new())));
    let state = b.build(Mode::Test).unwrap();
    assert!(
        state.ports.ai_adapter.is_some(),
        "AiAdapter is the AiClient"
    );
}

/// One HTTP response: status, head (status line and headers) and body.
struct Res {
    status: u16,
    head: String,
    body: String,
}

impl Res {
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_string())
        })
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }

    /// The problem body's `code_num`.
    fn code_num(&self) -> Option<u64> {
        self.json().get("code_num").and_then(Value::as_u64)
    }
}

/// One HTTP/1.1 request over a fresh connection.
async fn send(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Res {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n");
    for (k, v) in headers {
        req += &format!("{k}: {v}\r\n");
    }
    if !body.is_empty() {
        req += "Content-Type: application/json\r\n";
    }
    req += &format!("Content-Length: {}\r\n\r\n{body}", body.len());
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    Res {
        status,
        head: head.to_string(),
        body: body.to_string(),
    }
}

const CHAT: &str = "120363000000000001@g.us";

fn inbound_body(msg_id: &str, text: &str) -> String {
    json!({
        "msg_id": msg_id,
        "chat_jid": CHAT,
        "sender": "919800000001@s.whatsapp.net",
        "ts": "2027-01-15T03:00:00Z",
        "text": text,
        "edited": false,
    })
    .to_string()
}

/// `POST /v1/wa/inbound` for `msg_id` (also the Idempotency-Key) at `X-Elapsed-Ms` = `elapsed_ms`.
async fn inbound(addr: SocketAddr, msg_id: &str, text: &str, elapsed_ms: u32) -> Res {
    let elapsed = elapsed_ms.to_string();
    let h = [
        ("Authorization", BEARER),
        ("Idempotency-Key", msg_id),
        ("X-Elapsed-Ms", elapsed.as_str()),
        ("X-Budget-Ms", "8000"),
    ];
    send(
        addr,
        "POST",
        "/v1/wa/inbound",
        &h,
        &inbound_body(msg_id, text),
    )
    .await
}

async fn outbox_page(addr: SocketAddr, wait_ms: u32) -> Res {
    let path = format!("/v1/wa/outbox?wait_ms={wait_ms}");
    send(addr, "GET", &path, &[("Authorization", BEARER)], "").await
}

async fn ack(addr: SocketAddr, id: i64, key: &str) -> Res {
    let body = json!({
        "gowa_msg_id": "gowa-1",
        "sent_at": "2027-01-15T03:00:02Z",
        "t0": "2027-01-15T03:00:00Z",
        "t1": "2027-01-15T03:00:00.100Z",
        "t7": "2027-01-15T03:00:02Z",
    })
    .to_string();
    let h = [("Authorization", BEARER), ("Idempotency-Key", key)];
    let path = format!("/v1/wa/outbox/{id}/ack");
    send(addr, "POST", &path, &h, &body).await
}

/// The `contracts/sql` files the wa routes read and write, plus 0001, which `app::start` reads for
/// the M06 `Units` snapshot (CR-085).
const SQL: &[&str] = &[
    "0001_unit_commodity.sql",
    "0010_event_ledger.sql",
    "0011_msg_claim.sql",
    "0012_outbox.sql",
    "0013_setting_metric.sql",
    "0020_outbox_holding_lock.sql",
];

/// The app on a fresh test schema through the real `PgConnector`, with the registry's wiring, the
/// api mocks and `extra`; `None` without a test database.
async fn db_app(
    name: &str,
    extra: impl FnOnce(&mut StateBuilder, &Deps) + Send + 'static,
) -> Option<(TestApp, TestDb)> {
    let db = test_db(name, SQL).await?;
    let url = std::env::var("TOOLAAH_TEST_DB_URL").ok()?;
    let sep = if url.contains('?') { '&' } else { '?' };
    let scoped = format!("{url}{sep}options=-c%20search_path%3D{}", db.schema);
    let mut config = config();
    config.db_url = scoped.clone();
    config.mon_url = scoped;
    config.standbys_needed = 0;
    let clock = clock();
    let st = Startup {
        mode: Mode::Test,
        clock: clock.clone(),
        config,
        connector: Arc::new(PgConnector::new(clock)),
        deps: Some(deps_ports()),
        wire_extra: Some(Box::new(move |b: &mut StateBuilder, d: &Deps| {
            api_mocks(b, d);
            extra(b, d);
        })),
    };
    Some((spawn_app(st).await, db))
}

/// The app with the AI adapter slot aimed at `url` (D6: until `Deps` carries `ai_adapter.url`, the
/// test sets the slot itself).
async fn wa_app(name: &str, url: &str) -> Option<(TestApp, TestDb)> {
    let ai = ai_client(url);
    db_app(name, move |b, _| {
        b.set_ai_adapter(ai);
    })
    .await
}

/// A started app with no DB and `extra` after the api mocks.
async fn mem_app(extra: impl FnOnce(&mut StateBuilder, &Deps) + Send + 'static) -> TestApp {
    spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        extra,
    ))
    .await
}

/// Waits (wall time, at most 10 s) until `f` gives `Some`.
async fn wait_for<T, F, Fut>(mut f: F) -> T
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<T>>,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(v) = f().await {
            return v;
        }
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting");
        tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(20)).await;
    }
}

/// `msg_claim.state` for the claim of `msg_id`.
async fn claim_state(db: &TestDb, msg_id: &str) -> Option<String> {
    let mut c = db.connect().await;
    sqlx::query_scalar("SELECT state FROM msg_claim WHERE key LIKE '%' || $1 || '%'")
        .bind(msg_id)
        .fetch_optional(&mut c)
        .await
        .unwrap()
}

/// Every route of the unit returns its contract status with the real impls; the error map for
/// 2008, 3001, 3004 and 3006 runs through the wired route with a scripted M24 answer.
#[tokio::test]
#[ignore = "blocked: WaFlow/Idem/WaParse/Notify impls (D1-D4), AiClient (D5, D6) and /v1/wa/* routes not mounted (D7), see evidence/U2.08/defects.md"]
async fn wire_wa_routes_contract_status() {
    let stand_in = StandIn::start(Reply::Slow(60_000)).await;
    let Some((app, _db)) = wa_app("wa_routes", &stand_in.url).await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let addr = app.addr;
    let res = inbound(addr, "m-routes-1", "b 10 kg 7500", 100).await;
    assert_eq!(res.status, 202, "first post: {}", res.body);
    assert_eq!(res.json()["state"], "IN_PROGRESS");
    assert!(res.json()["eyes"].is_boolean());
    let res = inbound(addr, "m-routes-1", "b 10 kg 7500", 300).await;
    assert_eq!(res.status, 202, "duplicate inside the lease: {}", res.body);
    assert_eq!(res.json()["state"], "IN_PROGRESS");
    assert_eq!(stand_in.hits(), 1, "a duplicate does not run again");

    let h = [("Idempotency-Key", "m-routes-2"), ("X-Elapsed-Ms", "1")];
    let res = send(
        addr,
        "POST",
        "/v1/wa/inbound",
        &h,
        &inbound_body("m-routes-2", "x"),
    )
    .await;
    assert_eq!(res.status, 401, "no bearer: {}", res.body);
    let h = [
        ("Authorization", BEARER),
        ("Idempotency-Key", "m-routes-3"),
        ("X-Elapsed-Ms", "1"),
        ("X-Budget-Ms", "8000"),
    ];
    let res = send(addr, "POST", "/v1/wa/inbound", &h, r#"{"msg_id":""}"#).await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(1001)),
        "{}",
        res.body
    );

    let res = outbox_page(addr, 0).await;
    assert_eq!(res.status, 200, "outbox: {}", res.body);
    let page = res.json();
    assert!(page["items"].is_array() && page.get("next_cursor").is_some());
    let res = ack(addr, 999_999, "ack-unknown").await;
    assert_eq!(res.status, 404, "ack unknown id: {}", res.body);
    app.stop();

    // Error map (§4): the route turns each M24 error into its contract status.
    let codes = [
        (ErrorCode::QuorumLost, 503, 3001),
        (ErrorCode::Busy, 503, 3004),
        (ErrorCode::Held, 503, 3006),
        (ErrorCode::ClaimLeaseLost, 409, 2008),
    ];
    let next = Arc::new(AtomicUsize::new(0));
    let n = next.clone();
    let app = mem_app(move |b, _| {
        let mut flow = MockWaFlow::new();
        flow.expect_inbound().returning(move |_, _, _| {
            let (code, _, _) = codes[n.fetch_add(1, Ordering::SeqCst) % codes.len()];
            Err(Error::new(code, "scripted"))
        });
        b.set_wa_flow(Arc::new(flow));
        b.mark_mock("WaFlow");
    })
    .await;
    for (i, (_, status, num)) in codes.iter().enumerate() {
        let res = inbound(app.addr, &format!("m-err-{i}"), "x", 1).await;
        assert_eq!(
            (res.status, res.code_num()),
            (*status, Some(*num)),
            "{}",
            res.body
        );
        let ctype = res.header("content-type").unwrap_or_default();
        assert!(ctype.starts_with("application/problem+json"), "{ctype}");
    }
    assert_eq!(next.load(Ordering::SeqCst), codes.len());
    app.stop();
}

/// None of the three wa routes takes `If-Match` (paths/wa.yaml): a request without it is never
/// 428/1006, so the 1006/2001 checks have no route in this unit.
#[tokio::test]
#[ignore = "blocked: /v1/wa/* routes not mounted (D7), see evidence/U2.08/defects.md"]
async fn wire_wa_if_match_not_applicable() {
    let app = mem_app(|_, _| {}).await;
    let res = [
        inbound(app.addr, "m-ifm-1", "x", 1).await,
        outbox_page(app.addr, 0).await,
        ack(app.addr, 1, "ack-ifm-1").await,
    ];
    for (route, r) in ["inbound", "outbox", "ack"].iter().zip(res) {
        assert_ne!(r.status, 404, "{route} is mounted: {}", r.body);
        assert_ne!(r.status, 428, "{route} needs no If-Match: {}", r.body);
        assert_ne!(r.code_num(), Some(1006), "{route}: {}", r.body);
    }
    app.stop();
}

/// AT-NFR-17-a for this unit: the same Idempotency-Key / `msg_id` posted again after DONE gives 200
/// with `Idempotent-Replay` and the identical first body, and nothing runs again.
#[tokio::test]
#[ignore = "blocked: WaFlow/Idem/WaParse/Notify impls (D1-D4), AiClient (D5, D6) and /v1/wa/* routes not mounted (D7), see evidence/U2.08/defects.md"]
async fn at_nfr_17_a_wire_wa_replay_same_key_returns_first_result() {
    let stand_in = StandIn::start(Reply::Ok).await;
    let Some((app, db)) = wa_app("wa_nfr17", &stand_in.url).await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let res = inbound(app.addr, "m-17", "b 10 kg 7500", 100).await;
    assert_eq!(res.status, 202, "{}", res.body);
    wait_for(|| async {
        claim_state(&db, "m-17")
            .await
            .filter(|s| s != "IN_PROGRESS")
    })
    .await;
    let runs = stand_in.hits();
    let mut c = db.connect().await;
    let (stored, attempts): (String, i32) =
        sqlx::query_as("SELECT result::text, attempts FROM msg_claim WHERE key LIKE '%m-17%'")
            .fetch_one(&mut c)
            .await
            .unwrap();

    let first = inbound(app.addr, "m-17", "b 10 kg 7500", 200).await;
    assert_eq!(first.status, 200, "replay after DONE: {}", first.body);
    assert_eq!(first.header("idempotent-replay").as_deref(), Some("true"));
    let want: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(first.json(), want, "the stored first body");
    let again = inbound(app.addr, "m-17", "b 10 kg 7500", 300).await;
    assert_eq!(
        (again.status, again.body.as_str()),
        (200, first.body.as_str())
    );

    assert_eq!(stand_in.hits(), runs, "no AI call on replay");
    let attempts_after: i32 =
        sqlx::query_scalar("SELECT attempts FROM msg_claim WHERE key LIKE '%m-17%'")
            .fetch_one(&mut c)
            .await
            .unwrap();
    assert_eq!(attempts_after, attempts, "no new attempt on replay");
    app.stop();
}

/// The holding row of `msg_id`: `(id, due_at - claim time in ms, state)`.
async fn holding_row(db: &TestDb, msg_id: &str) -> Option<(i64, f64, String)> {
    let mut c = db.connect().await;
    sqlx::query_as(
        "SELECT o.id, (extract(epoch FROM o.due_at - c.updated_at) * 1000)::float8, o.state \
         FROM outbox o JOIN msg_claim c ON o.payload->>'claim_key' = c.key \
         WHERE o.kind = 'holding' AND c.key LIKE '%' || $1 || '%'",
    )
    .bind(msg_id)
    .fetch_optional(&mut c)
    .await
    .unwrap()
}

/// AT-FR-11-a for this unit: a claim that stays IN_PROGRESS gets an outbox `holding` row due 45 s
/// minus `X-Elapsed-Ms` from claim time, and the row is served on `/v1/wa/outbox`; a claim that
/// reached DONE leaves no holding row to send.
#[tokio::test]
#[ignore = "blocked: WaFlow/Idem/WaParse/Notify impls (D1-D4), AiClient (D5, D6) and /v1/wa/* routes not mounted (D7), see evidence/U2.08/defects.md"]
async fn at_fr_11_a_wire_wa_holding_enqueued_45s() {
    let slow = StandIn::start(Reply::Slow(60_000)).await;
    let Some((app, db)) = wa_app("wa_fr11_progress", &slow.url).await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let res = inbound(app.addr, "m-11", "b 10 kg 7500", 1200).await;
    assert_eq!(res.status, 202, "{}", res.body);
    assert_eq!(
        claim_state(&db, "m-11").await.as_deref(),
        Some("IN_PROGRESS")
    );
    let (id, due_ms, state) = wait_for(|| holding_row(&db, "m-11")).await;
    assert!(
        (due_ms - 43_800.0).abs() < 250.0,
        "due_at - claim = {due_ms} ms"
    );
    assert_eq!(state, "NEW");

    let mut c = db.connect().await;
    sqlx::query("UPDATE outbox SET due_at = now() WHERE id = $1")
        .bind(id)
        .execute(&mut c)
        .await
        .unwrap();
    let res = outbox_page(app.addr, 1000).await;
    assert_eq!(res.status, 200, "{}", res.body);
    let items = res.json()["items"].as_array().cloned().unwrap_or_default();
    let item = items
        .iter()
        .find(|i| i["id"] == id)
        .unwrap_or_else(|| panic!("holding row {id} on the outbox: {}", res.body));
    assert_eq!(item["kind"], "holding");
    assert_eq!(item["chat_jid"], CHAT);
    app.stop();

    let fast = StandIn::start(Reply::Ok).await;
    let Some((app, db)) = wa_app("wa_fr11_done", &fast.url).await else {
        return;
    };
    let res = inbound(app.addr, "m-12", "b 10 kg 7500", 1200).await;
    assert_eq!(res.status, 202, "{}", res.body);
    wait_for(|| async {
        claim_state(&db, "m-12")
            .await
            .filter(|s| s != "IN_PROGRESS")
    })
    .await;
    if let Some((_, _, state)) = holding_row(&db, "m-12").await {
        assert_ne!(state, "NEW", "no holding row left to send after DONE");
    }
    let res = outbox_page(app.addr, 0).await;
    let items = res.json()["items"].as_array().cloned().unwrap_or_default();
    assert!(
        !items.iter().any(|i| i["kind"] == "holding"),
        "{}",
        res.body
    );
    app.stop();
}

/// End to end: inbound 202, the outbox long-poll returns the item, the ack is 200 and a repeat ack
/// of the same id is deduped to 200.
#[tokio::test]
#[ignore = "blocked: WaFlow/Idem/WaParse/Notify impls (D1-D4), AiClient (D5, D6) and /v1/wa/* routes not mounted (D7), see evidence/U2.08/defects.md"]
async fn wire_wa_inbound_outbox_extract_client_smoke() {
    let stand_in = StandIn::start(Reply::Ok).await;
    let Some((app, _db)) = wa_app("wa_smoke", &stand_in.url).await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let res = inbound(app.addr, "m-smoke", "b 10 kg 7500", 100).await;
    assert_eq!(res.status, 202, "{}", res.body);
    let addr = app.addr;
    let id = wait_for(|| async move {
        let res = outbox_page(addr, 5000).await;
        assert_eq!(res.status, 200, "{}", res.body);
        res.json()["items"]
            .as_array()?
            .iter()
            .find(|i| i["chat_jid"] == CHAT)
            .and_then(|i| i["id"].as_i64())
    })
    .await;
    assert!(stand_in.hits() >= 1, "the flow called the adapter");
    let res = ack(addr, id, "ack-smoke-1").await;
    assert_eq!(res.status, 200, "ack: {}", res.body);
    let res = ack(addr, id, "ack-smoke-2").await;
    assert_eq!(res.status, 200, "repeat ack deduped: {}", res.body);
    app.stop();
}

/// M24 stand-in that never answers within a minute on the app's `FakeClock`.
struct StallFlow {
    clock: Arc<FakeClock>,
}

#[async_trait]
impl WaFlow for StallFlow {
    async fn inbound(
        &self,
        _msg: WaInbound,
        _elapsed_ms: u32,
        _budget_ms: u32,
    ) -> Result<InboundAck, Error> {
        let now = self.clock.monotonic();
        self.clock
            .sleep_until(now.checked_add(Duration::from_secs(60)).unwrap_or(now))
            .await;
        Ok(InboundAck::Accepted { eyes: false })
    }
}

/// Route classes (applied by the router stack, verified here): inbound stalls past 1 s (`wa_in`) give
/// 3003; the outbox long-poll may wait past the 3 s read class up to `wait_ms` inside `poll` 30 s.
#[tokio::test]
#[ignore = "blocked: /v1/wa/* routes not mounted (D7) and no wa_in / poll timeout class (D8), see evidence/U2.08/defects.md"]
async fn wire_wa_route_timeout_classes() {
    let clock = clock();
    let flow_clock = clock.clone();
    let app = spawn_app(startup(
        clock.clone(),
        FakeConnector::ok(FakeMon::healthy()),
        move |b, _| {
            b.set_wa_flow(Arc::new(StallFlow { clock: flow_clock }));
            b.mark_mock("WaFlow");
        },
    ))
    .await;
    let addr = app.addr;
    let stalled = tokio::spawn(async move { inbound(addr, "m-stall", "x", 1).await });
    settle().await;
    advance(
        &clock,
        Duration::from_millis(1100),
        Duration::from_millis(50),
    )
    .await;
    let res = tokio::time::timeout(Duration::from_secs(5), stalled)
        .await
        .expect("answered once 1 s has passed")
        .unwrap();
    assert_eq!(res.code_num(), Some(3003), "{} {}", res.status, res.body);

    let poll = tokio::spawn(async move { outbox_page(addr, 25_000).await });
    settle().await;
    advance(
        &clock,
        Duration::from_millis(3500),
        Duration::from_millis(100),
    )
    .await;
    assert!(
        !poll.is_finished(),
        "the long-poll outlives the 3 s read class"
    );
    advance(
        &clock,
        Duration::from_millis(22_000),
        Duration::from_millis(250),
    )
    .await;
    let res = tokio::time::timeout(Duration::from_secs(5), poll)
        .await
        .expect("answered by wait_ms")
        .unwrap();
    assert_eq!(res.status, 200, "{}", res.body);
    app.stop();
}

/// The stand-in counts what the AI client tests rely on (connections, hits, request line, body).
#[tokio::test]
async fn wire_wa_stand_in_counts_connections_and_hits() {
    let stand_in = StandIn::start(Reply::Busy).await;
    let addr: SocketAddr = stand_in.url.trim_start_matches("http://").parse().unwrap();
    let mut s = TcpStream::connect(addr).await.unwrap();
    for _ in 0..2 {
        let body = r#"{"job":"wa_intent"}"#;
        let req = format!(
            "POST /v1/extract HTTP/1.1\r\nHost: t\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut got = Vec::new();
        let mut chunk = [0u8; 1024];
        while find(&got, BUSY_BODY.as_bytes()).is_none() {
            let n = s.read(&mut chunk).await.unwrap();
            assert!(n > 0, "connection kept alive");
            got.extend_from_slice(&chunk[..n]);
        }
        assert!(got.starts_with(b"HTTP/1.1 503 "));
    }
    assert_eq!((stand_in.conns(), stand_in.hits()), (1, 2));
    assert_eq!(
        stand_in.last(),
        (
            "POST /v1/extract HTTP/1.1".to_string(),
            r#"{"job":"wa_intent"}"#.to_string()
        )
    );
}

// ------------------------------------------------- CR-179 WA latency row (t0..t7)

/// What a [`RecMetrics`] answers `latency` with.
#[derive(Clone, Copy, PartialEq)]
enum MetricsMode {
    Ok,
    Err,
    Never,
}

/// `Metrics` that records each latency row, then answers per its mode.
struct RecMetrics {
    mode: MetricsMode,
    rows: Mutex<Vec<LatencyRow>>,
}

impl RecMetrics {
    fn new(mode: MetricsMode) -> Arc<RecMetrics> {
        Arc::new(RecMetrics {
            mode,
            rows: Mutex::new(Vec::new()),
        })
    }

    fn rows(&self) -> Vec<LatencyRow> {
        self.rows.lock().unwrap().clone()
    }
}

#[async_trait]
impl Metrics for RecMetrics {
    async fn latency(&self, row: LatencyRow) -> Result<(), Error> {
        self.rows.lock().unwrap().push(row);
        match self.mode {
            MetricsMode::Ok => Ok(()),
            MetricsMode::Err => Err(Error::new(ErrorCode::QuorumLost, "metrics down")),
            MetricsMode::Never => std::future::pending().await,
        }
    }

    async fn rss(&self, _process: String, _rss_bytes: i64) -> Result<(), Error> {
        Ok(())
    }

    async fn ai_cost(&self, _row: AiAttemptRow) -> Result<(), Error> {
        Ok(())
    }
}

/// Lets detached row tasks run; the rows `m` has after that.
async fn drained(m: &RecMetrics) -> Vec<LatencyRow> {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
    m.rows()
}

/// Inner `WaFlow` that answers `Accepted`, or `Err` for msg id "bad".
struct AcceptFlow;

#[async_trait]
impl WaFlow for AcceptFlow {
    async fn inbound(&self, msg: WaInbound, _: u32, _: u32) -> Result<InboundAck, Error> {
        if msg.msg_id == "bad" {
            return Err(Error::new(ErrorCode::Busy, "busy"));
        }
        Ok(InboundAck::Accepted { eyes: true })
    }
}

/// Inner `AiAdapter` that answers `BUSY` (t4 is stamped on Ok and on Err).
struct BusyAi;

#[async_trait]
impl AiAdapter for BusyAi {
    async fn extract(&self, _req: ExtractRequest) -> Result<ExtractResponse, Error> {
        Err(Error::new(ErrorCode::Busy, "adapter busy"))
    }
}

/// Inner `Outbox` that hands out ids 1, 2, 3, ...
#[derive(Default)]
struct SeqOutbox(AtomicUsize);

#[async_trait]
impl Outbox for SeqOutbox {
    async fn enqueue(
        &self,
        _tx: &mut Box<dyn Tx>,
        _kind: OutboxKind,
        _payload: String,
    ) -> Result<OutboxId, Error> {
        let n = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(OutboxId::new(n as i64))
    }
}

/// Inner `WaOutboxSource`: the page is the ids in `pending`; acks are recorded.
#[derive(Default)]
struct FakeSource {
    pending: Mutex<Vec<OutboxId>>,
    acked: Mutex<Vec<OutboxId>>,
}

impl WaOutboxSource for FakeSource {
    fn outbox(
        &self,
        _cursor: Option<String>,
        _wait_ms: u32,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<WaOutboxPage, Error>> + Send + '_>> {
        let items = self
            .pending
            .lock()
            .unwrap()
            .iter()
            .map(|id| WaOutboxItem::new(*id, "g@g.us", WaOutKind::Reply))
            .collect();
        let mut page = WaOutboxPage::default();
        page.items = items;
        Box::pin(async move { Ok(page) })
    }

    fn ack(
        &self,
        id: OutboxId,
        _ack: WaAck,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<(), Error>> + Send + '_>> {
        self.acked.lock().unwrap().push(id);
        Box::pin(async { Ok(()) })
    }
}

/// Bridge stamps of an ack, Unix µs.
const T0: i64 = 1_765_000_000_000_000;
const T1: i64 = T0 + 1_500;
const T7: i64 = T0 + 900_000;

/// The decorators over the fakes, on one `FakeClock` and a book of their own.
struct Rig {
    clock: Arc<FakeClock>,
    flow: StampWaFlow,
    ai: StampAi,
    outbox: StampOutbox,
    source: StampOutboxSource,
    inner: Arc<FakeSource>,
    metrics: Arc<RecMetrics>,
}

fn rig(mode: MetricsMode) -> Rig {
    let clock = clock();
    let book = Arc::new(StampBook::new());
    let metrics = RecMetrics::new(mode);
    let inner = Arc::new(FakeSource::default());
    let c: Arc<dyn Clock> = clock.clone();
    Rig {
        flow: StampWaFlow::new(Arc::new(AcceptFlow), c.clone(), book.clone()),
        ai: StampAi::new(Arc::new(BusyAi), c.clone(), book.clone()),
        outbox: StampOutbox::new(Arc::new(SeqOutbox::default()), c.clone(), book.clone()),
        source: StampOutboxSource::new(
            inner.clone(),
            c,
            book,
            Some(metrics.clone() as Arc<dyn Metrics>),
        ),
        inner,
        metrics,
        clock,
    }
}

impl Rig {
    fn step(&self) {
        self.clock.advance(Duration::from_millis(3));
    }

    async fn inbound(&self, msg_id: &str, file: bool) -> Result<InboundAck, Error> {
        let mut msg = WaInbound::new(msg_id, "g@g.us", "91999", self.clock.now_utc(), false);
        if file {
            msg.media_ref = Some("sha256:ab".into());
        }
        let res = self.flow.inbound(msg, 0, 1500).await;
        self.step();
        res
    }

    async fn ai(&self, msg_id: &str) {
        let mut req = ExtractRequest::default();
        req.claim_key = msg_id.into();
        assert!(
            self.ai.extract(req).await.is_err(),
            "the inner result passes"
        );
        self.step();
    }

    async fn enqueue(&self, kind: OutboxKind, payload: Value) -> OutboxId {
        let mut tx: Box<dyn Tx> = Box::new(MockTx::new());
        let id = self
            .outbox
            .enqueue(&mut tx, kind, payload.to_string())
            .await
            .unwrap();
        self.step();
        id
    }

    async fn hand_out(&self, ids: &[OutboxId]) {
        *self.inner.pending.lock().unwrap() = ids.to_vec();
        let page = self.source.outbox(None, 0).await.unwrap();
        assert_eq!(page.items.len(), ids.len());
        self.step();
    }

    async fn ack(&self, id: OutboxId) -> Result<(), Error> {
        let ack = WaAck::new(
            "gowa-1",
            UtcTime::from_unix_micros(T7),
            UtcTime::from_unix_micros(T0),
            UtcTime::from_unix_micros(T1),
            UtcTime::from_unix_micros(T7),
        );
        tokio::time::timeout(Duration::from_secs(1), self.source.ack(id, ack))
            .await
            .expect("the ack returns within 1 s")
    }

    /// One code-path message: inbound, 👀, 👍 reply, hand-out of both; the reply's id.
    async fn code_message(&self, msg_id: &str) -> (OutboxId, OutboxId) {
        self.inbound(msg_id, false).await.unwrap();
        let eyes = self
            .enqueue(
                OutboxKind::WaReact,
                json!({"chat_jid": "g@g.us", "reply_to": msg_id, "emoji": "👀"}),
            )
            .await;
        let thumbs = self
            .enqueue(
                OutboxKind::WaReact,
                json!({"chat_jid": "g@g.us", "reply_to": msg_id, "emoji": "👍"}),
            )
            .await;
        self.hand_out(&[eyes, thumbs]).await;
        (eyes, thumbs)
    }
}

fn assert_ordered(row: &LatencyRow) {
    let all = [
        row.t0, row.t1, row.t2, row.t3, row.t4, row.t5, row.t6, row.t7,
    ];
    assert!(all.iter().all(Option::is_some), "t0..t7 all Some: {row:?}");
    let [t0, t1, t2, t3, t4, t5, t6, t7] = all.map(Option::unwrap);
    assert!(t0 <= t1 && t6 <= t7, "bridge order: {row:?}");
    assert!(
        t2 <= t3 && t3 <= t4 && t4 <= t5 && t5 <= t6,
        "core order: {row:?}"
    );
    assert_eq!((t0, t1, t7), (T0, T1, T7), "the ack's unix_micros");
}

/// CR-179: one AI message writes exactly one row, t0..t7 all `Some` in µs and non-decreasing per
/// host, `path` `cloud`; a repeat ack adds no row.
#[tokio::test]
async fn cr179_ai_message_writes_one_ordered_row() {
    let r = rig(MetricsMode::Ok);
    r.inbound("m-ai", false).await.unwrap();
    r.ai("m-ai").await;
    let reply = r
        .enqueue(
            OutboxKind::WaReply,
            json!({"chat_jid": "g@g.us", "reply_to": "m-ai", "text": "ok"}),
        )
        .await;
    r.hand_out(&[reply]).await;
    r.ack(reply).await.unwrap();
    let rows = drained(&r.metrics).await;
    assert_eq!(rows.len(), 1, "one row per message");
    let row = &rows[0];
    assert_eq!((row.path.as_str(), row.outcome.as_str()), ("cloud", "ok"));
    assert_ordered(row);
    // The clock moved 3 ms per step: t2 = 0, t3 = 0 (same step), t4 = 3 ms, t5 = 6 ms, t6 = 9 ms.
    assert_eq!(
        (row.t2, row.t3, row.t4, row.t5, row.t6),
        (Some(0), Some(0), Some(3_000), Some(6_000), Some(9_000)),
        "core points are monotonic µs"
    );
    assert_eq!(
        (row.t_commit, row.t_pickup, row.t_visible),
        (None, None, None)
    );

    r.ack(reply).await.unwrap();
    assert_eq!(
        drained(&r.metrics).await.len(),
        1,
        "a repeat ack adds no row"
    );
    assert_eq!(
        r.inner.acked.lock().unwrap().len(),
        2,
        "both acks reached the source"
    );
}

/// CR-179: a code-path message has `path` `code` and t4 == t3; the 👀 ack, an unknown outbox id
/// and a second reply to the same message write no row.
#[tokio::test]
async fn cr179_code_message_eyes_and_unknown_ids_write_no_row() {
    let r = rig(MetricsMode::Ok);
    let (eyes, thumbs) = r.code_message("m-code").await;
    r.ack(eyes).await.unwrap();
    assert!(
        drained(&r.metrics).await.is_empty(),
        "the 👀 ack writes no row"
    );
    r.ack(OutboxId::new(999)).await.unwrap();
    assert!(
        drained(&r.metrics).await.is_empty(),
        "an unknown id writes no row"
    );

    r.ack(thumbs).await.unwrap();
    let rows = drained(&r.metrics).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].path, "code");
    assert_eq!(rows[0].t4, rows[0].t3, "no AI call: t4 = t3");
    assert_ordered(&rows[0]);

    let late = r
        .enqueue(
            OutboxKind::WaReply,
            json!({"chat_jid": "g@g.us", "reply_to": "m-code", "text": "again"}),
        )
        .await;
    r.hand_out(&[late]).await;
    r.ack(late).await.unwrap();
    assert_eq!(drained(&r.metrics).await.len(), 1, "one row per message");
}

/// CR-179: a file message is `path` `file`; an `Err` from the flow, a payload that does not parse
/// and a kind other than a WA reply write no row.
#[tokio::test]
async fn cr179_file_message_and_ignored_inputs() {
    let r = rig(MetricsMode::Ok);
    r.inbound("m-file", true).await.unwrap();
    r.ai("m-file").await;
    let file = r
        .enqueue(
            OutboxKind::WaFile,
            json!({"chat_jid": "g@g.us", "reply_to": "m-file", "doc_ref": "d1"}),
        )
        .await;
    r.hand_out(&[file]).await;
    r.ack(file).await.unwrap();
    let rows = drained(&r.metrics).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].path, "file");
    assert_ordered(&rows[0]);

    assert!(r.inbound("bad", false).await.is_err(), "the error passes");
    let reply = r
        .enqueue(
            OutboxKind::WaReply,
            json!({"chat_jid": "g@g.us", "reply_to": "bad", "text": "x"}),
        )
        .await;
    let mut tx: Box<dyn Tx> = Box::new(MockTx::new());
    let junk = r
        .outbox
        .enqueue(&mut tx, OutboxKind::WaReply, "not json".into())
        .await
        .unwrap();
    let holding = r
        .enqueue(OutboxKind::Holding, json!({"reply_to": "m-file"}))
        .await;
    r.hand_out(&[reply, junk, holding]).await;
    for id in [reply, junk, holding] {
        r.ack(id).await.unwrap();
    }
    assert_eq!(
        drained(&r.metrics).await.len(),
        1,
        "none of these writes a row"
    );
}

/// CR-179 failure rule: a `Metrics` that answers `Err`, or never answers, leaves the ack's result
/// and its source call as they are, within 1 s of test time.
#[tokio::test]
async fn cr179_metrics_err_or_stall_never_holds_the_ack() {
    for mode in [MetricsMode::Err, MetricsMode::Never] {
        let r = rig(mode);
        let (_, thumbs) = r.code_message("m-fail").await;
        assert_eq!(r.ack(thumbs).await, Ok(()), "the ack result is unchanged");
        assert_eq!(
            *r.inner.acked.lock().unwrap(),
            [thumbs],
            "the row reached its ack"
        );
        assert_eq!(drained(&r.metrics).await.len(), 1, "the row was tried once");
    }
}

/// CR-179: with no `Metrics` slot the ack still passes and nothing is written.
#[tokio::test]
async fn cr179_unset_metrics_slot_writes_nothing() {
    let clock = clock();
    let book = Arc::new(StampBook::new());
    let c: Arc<dyn Clock> = clock.clone();
    let inner = Arc::new(FakeSource::default());
    let flow = StampWaFlow::new(Arc::new(AcceptFlow), c.clone(), book.clone());
    let outbox = StampOutbox::new(Arc::new(SeqOutbox::default()), c.clone(), book.clone());
    let source = StampOutboxSource::new(inner.clone(), c, book.clone(), None);
    let msg = WaInbound::new("m-none", "g@g.us", "91999", clock.now_utc(), false);
    flow.inbound(msg, 0, 1500).await.unwrap();
    let mut tx: Box<dyn Tx> = Box::new(MockTx::new());
    let payload = json!({"chat_jid": "g", "reply_to": "m-none", "text": "ok"}).to_string();
    let id = outbox
        .enqueue(&mut tx, OutboxKind::WaReply, payload)
        .await
        .unwrap();
    let ack = WaAck::new(
        "g1",
        clock.now_utc(),
        clock.now_utc(),
        clock.now_utc(),
        clock.now_utc(),
    );
    assert_eq!(source.ack(id, ack).await, Ok(()));
    assert!(book.is_empty(), "the entries were taken");
}
