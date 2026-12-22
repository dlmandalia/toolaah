//! CR-143 (D-623) `wire/wa_flow.rs`: `Notify` (CR-135 `Notifier`), `WaParse` (CR-134 `WaParser`
//! over the FR-60 group jids in `Settings`), the WA `Idem` on `msg_claim` and `AiAdapter`, the
//! `AiClient` posting to `{ai_adapter.url}/v1/extract` (04-lld/02-w2-wiring §2; paths/extract.yaml).
//! CR-158 (D-638): with a `PgDb` `WaFlow` is set too (`InboundFlow` over `wire/apply_deal.rs`), with
//! no I/O at wire time; without one it stays unset, as `Idem` does. The AI cases mirror the ignored
//! `tests/wire_wa.rs` ones against an in-test stand-in, with the deadline on a `FakeClock`.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use toolaah_clock::{Clock, FakeClock};
use toolaah_core_bin::state::{AppState, Deps, Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_core_bin::wire::wa_flow::AiClient;
use toolaah_notify::notifier::Notifier;
use toolaah_ports::*;
use toolaah_wa_parse::groups::GroupConfig;
use toolaah_wa_parse::wa_parser::WaParser;

const BULLION_JID: &str = "120363000000000001@g.us";
const DELIVERY_JID: &str = "120363000000000002@g.us";

/// `Deps` over mocks on `clock` with `settings`; `MockDb` has no expectations, so any DB call at
/// wire time panics.
fn deps(clock: Arc<FakeClock>, settings: Arc<dyn Settings>) -> Deps {
    let dp = deps_ports();
    Deps {
        db: Arc::new(MockDb::new()),
        clock,
        settings,
        outbox: dp.outbox,
        ledger: dp.ledger,
        pg: None,
        units: None,
    }
}

fn builder(clock: Arc<FakeClock>) -> StateBuilder {
    StateBuilder::new(clock, Arc::new(MockDb::new()), Arc::new(FakeMon::healthy()))
}

/// Settings holding the two FR-60 group jids as JSON strings.
fn group_settings() -> Arc<dyn Settings> {
    Arc::new(MapSettings(HashMap::from([
        ("fr60_bullion_jid", " \" 120363000000000001@g.us \" "),
        ("fr60_delivery_jid", "\"120363000000000002@g.us\""),
    ])))
}

/// `wa_flow::wire` alone on `deps`, with `url` handed over first when given.
fn wired(deps: &Deps, url: Option<&str>) -> AppState {
    let mut b = builder(clock());
    if let Some(url) = url {
        b.set_ai_adapter_url(url);
    }
    wire::wa_flow::wire(&mut b, deps);
    b.build(Mode::Test).unwrap()
}

/// The `AiAdapter` slot `wire` sets for `url`, on `clock`.
fn ai_client(url: &str, clock: Arc<FakeClock>) -> Arc<dyn AiAdapter> {
    let state = wired(&deps(clock, group_settings()), Some(url));
    state.ports.ai_adapter.clone().expect("AiAdapter is wired")
}

/// 10.1: no `PgDb`, no adapter URL: `Notify` and `WaParse` are set; `WaFlow`, `AiAdapter`, `Idem`
/// and `Outbox` are not (`WaFlow` needs the `PgDb`-backed `Idem`); no I/O (`MockDb` without
/// expectations).
#[test]
fn wa_flow_wire_sets_notify_and_wa_parse_only() {
    let state = wired(&deps(clock(), group_settings()), None);
    let p = &state.ports;
    assert!(p.notify.is_some(), "Notify is the Notifier");
    assert!(p.wa_parse.is_some(), "WaParse is the settings parser");
    assert!(p.wa_flow.is_none(), "WaFlow: no PgDb, no Idem");
    assert!(p.ai_adapter.is_none(), "AiAdapter: no URL handed over");
    assert!(p.idem.is_none(), "Idem: never over MemStore without a PgDb");
    assert!(p.outbox.is_none(), "Outbox is wire/wa.rs's slot");
    assert!(p.settings.is_none() && p.read.is_none() && p.trade_service.is_none());
}

/// CR-203: without a `PgDb`, `wire/pending_delivery.rs` leaves the `WaFlow` slot as
/// `wire/wa_flow.rs` left it (unset), and a slot set before it stays the same `Arc`; no I/O
/// (`MockDb` without expectations).
#[test]
fn pending_delivery_wire_without_pg_leaves_the_wa_flow_slot() {
    let deps = deps(clock(), group_settings());
    let mut b = builder(clock());
    wire::wa_flow::wire(&mut b, &deps);
    wire::pending_delivery::wire(&mut b, &deps);
    assert!(b.wa_flow().is_none() && b.idem().is_none());
    assert!(b.build(Mode::Test).unwrap().ports.wa_flow.is_none());

    let mut b = builder(clock());
    let flow: Arc<dyn WaFlow> = Arc::new(MockWaFlow::new());
    b.set_wa_flow(flow.clone());
    b.set_idem(Arc::new(MockIdem::new()));
    wire::pending_delivery::wire(&mut b, &deps);
    assert!(Arc::ptr_eq(&b.wa_flow().expect("slot kept"), &flow));
}

/// 10.2: the wired `Notify` gives the `Notifier` texts.
#[test]
fn wa_flow_notify_is_notifier() {
    let state = wired(&deps(clock(), group_settings()), None);
    let notify = state.ports.notify.clone().expect("Notify is wired");
    for code in [ErrorCode::Busy, ErrorCode::AiExhausted, ErrorCode::Internal] {
        let want = Notifier.group_note(code).unwrap();
        assert!(!want.is_empty());
        assert_eq!(notify.group_note(code).unwrap(), want, "{code:?}");
    }
}

fn ctx(chat_jid: &str) -> ParseCtx {
    let mut ctx = ParseCtx::default();
    ctx.chat_jid = chat_jid.to_owned();
    ctx.sender = "919800000000@s.whatsapp.net".to_owned();
    ctx
}

/// 10.3: the wired `WaParse` reads the group jids from `Settings` and gives what `WaParser` gives;
/// a missing, blank or non-string jid is `Unknown`.
#[test]
fn wa_flow_wa_parse_uses_settings_group_jids() {
    let state = wired(&deps(clock(), group_settings()), None);
    let parse = state.ports.wa_parse.clone().expect("WaParse is wired");
    let direct = WaParser::new(GroupConfig::new(BULLION_JID, DELIVERY_JID));
    let booking = "1 peti -400 Usha Jwels";
    let got = parse.parse(booking, &ctx(BULLION_JID));
    assert!(got.is_ok(), "booking in the bullion chat: {got:?}");
    assert_eq!(got.unwrap().kind.as_deref(), Some("trade"));
    for (text, chat) in [
        (booking, BULLION_JID),
        (booking, DELIVERY_JID),
        ("Total 10", BULLION_JID),
        (booking, "120363000000000003@g.us"),
    ] {
        assert_eq!(
            parse.parse(text, &ctx(chat)),
            direct.parse(text, &ctx(chat)),
            "{text:?} in {chat}"
        );
    }

    let bad: [&[(&'static str, &'static str)]; 4] = [
        &[("fr60_bullion_jid", "\"120363000000000001@g.us\"")],
        &[
            ("fr60_bullion_jid", "\"  \""),
            ("fr60_delivery_jid", "\"120363000000000002@g.us\""),
        ],
        &[
            ("fr60_bullion_jid", "120363000000000001"),
            ("fr60_delivery_jid", "\"120363000000000002@g.us\""),
        ],
        &[("fr60_delivery_jid", "\"120363000000000002@g.us\"")],
    ];
    for keys in bad {
        let settings = Arc::new(MapSettings(keys.iter().copied().collect()));
        let state = wired(&deps(clock(), settings), None);
        let parse = state.ports.wa_parse.clone().expect("WaParse is wired");
        assert_eq!(
            parse.parse(booking, &ctx(BULLION_JID)),
            Err(ParseErr::Unknown),
            "{keys:?}"
        );
    }
}

/// 10.4: with a lazy `PgDb` (unreachable URL) `Idem` is the `msg_claim` store, `WaFlow` is the
/// `InboundFlow` (CR-158) and no reads connection is opened.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn wa_flow_sets_idem_with_pg_no_io() {
    use toolaah_db::db::{DbConfig, PgDb};
    let clock = clock();
    let pg = Arc::new(
        PgDb::new(
            DbConfig::new("postgres://toolaah_app@127.0.0.1:1/none"),
            clock.clone(),
        )
        .unwrap(),
    );
    let mut deps = deps(clock, group_settings());
    deps.pg = Some(pg.clone());
    let state = wired(&deps, None);
    assert!(
        state.ports.idem.is_some(),
        "Idem: IdemService over PgMsgClaimStore"
    );
    assert!(
        state.ports.wa_flow.is_some(),
        "WaFlow: InboundFlow over the apply_deal.rs ApplyDeal"
    );
    assert_eq!(pg.reads().size(), 0, "no reads connection at wire time");
}

/// 10.4 live (ADR-041): the wired `Idem` claims on the `msg_claim` table of a real database.
#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "ADR-041: needs TOOLAAH_TEST_DB_URL"]
async fn wa_flow_idem_claims_on_msg_claim_live() {
    use toolaah_db::db::{DbConfig, PgDb};
    let Some(db) = test_db("cr143_idem", &["0011_msg_claim.sql"]).await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let clock = clock();
    let pg = Arc::new(PgDb::new(DbConfig::new(scoped_url(&db.schema)), clock.clone()).unwrap());
    let mut deps = deps(clock.clone(), group_settings());
    deps.pg = Some(pg);
    let state = wired(&deps, None);
    let idem = state.ports.idem.clone().expect("Idem is wired");
    let claim = idem.claim("wa:m-cr143", clock.monotonic()).await.unwrap();
    assert!(
        matches!(claim, Claim::InProgress { attempt_id: 1, .. }),
        "{claim:?}"
    );
    let mut c = db.connect().await;
    let (state, attempt_id): (String, i32) =
        sqlx::query_as("SELECT state, attempt_id FROM msg_claim WHERE key = 'wa:m-cr143'")
            .fetch_one(&mut c)
            .await
            .unwrap();
    assert_eq!((state.as_str(), attempt_id), ("IN_PROGRESS", 1));
    drop(c);
    db.drop_schema().await;
}

/// 10.5: an adapter URL makes `AiAdapter` an `AiClient` with no connection at wire time; a URL
/// `AiClient::new` refuses leaves the slot unset.
#[tokio::test]
async fn wa_flow_ai_url_no_io_at_wire_time() {
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let state = wired(&deps(clock(), group_settings()), Some(&url));
    assert!(
        state.ports.ai_adapter.is_some(),
        "AiAdapter on a closed port"
    );

    let stand_in = StandIn::start(Reply::Ok).await;
    let state = wired(&deps(clock(), group_settings()), Some(&stand_in.url));
    assert!(state.ports.ai_adapter.is_some());
    settle().await;
    assert_eq!(stand_in.conns(), 0, "no connection at wire time");

    for bad in [
        "",
        "not a url",
        "https://127.0.0.1:9/",
        "ftp://127.0.0.1/",
        "127.0.0.1:9",
        "http://127.0.0.1:9/?q=1",
    ] {
        let state = wired(&deps(clock(), group_settings()), Some(bad));
        assert!(state.ports.ai_adapter.is_none(), "{bad:?}");
        assert!(AiClient::new(bad, clock()).is_err(), "{bad:?}");
    }
}

/// How the stand-in adapter answers each `/v1/extract` call.
#[derive(Clone, Copy)]
enum Reply {
    Ok,
    Exhausted,
    Busy,
    /// Never answers; holds the connection until the client drops it.
    Slow,
    /// Closes the connection without an answer.
    Hangup,
}

const OK_BODY: &str = r#"{"status":"ok","json":{"intent":"deal"},"provider":"cloud-a","model":"m1","latency_ms":12,"queue_ms":3,"attempts":[{"provider":"cloud-a","outcome":"ok","ms":12}]}"#;
const EXHAUSTED_BODY: &str = r#"{"status":"exhausted","json":null,"provider":null,"model":null,"latency_ms":40,"queue_ms":0,"attempts":[{"provider":"cloud-a","outcome":"timeout","ms":40}]}"#;
const BUSY_BODY: &str = r#"{"type":"urn:toolaah:err:BUSY","title":"BUSY","status":503,"code":"BUSY","code_num":3004,"detail":"permits","trace_id":"t"}"#;

/// In-test HTTP/1.1 stand-in for the ai-adapter on `127.0.0.1:0` (as in `tests/wire_wa.rs`):
/// counts TCP connections and requests, records each request head and body, keeps connections
/// alive.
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

fn header(head: &str, name: &str) -> Option<String> {
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim()
            .eq_ignore_ascii_case(name)
            .then(|| v.trim().to_string())
    })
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
        let len: usize = header(&head, "content-length")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let total = end + 4 + len;
        while buf.len() < total {
            match sock.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        let body = String::from_utf8_lossy(&buf[end + 4..total]).into_owned();
        buf.drain(..total);
        hits.fetch_add(1, Ordering::SeqCst);
        requests.lock().unwrap().push((head, body));
        let (status, text) = match reply {
            Reply::Ok => (200, OK_BODY),
            Reply::Exhausted => (200, EXHAUSTED_BODY),
            Reply::Busy => (503, BUSY_BODY),
            Reply::Slow => {
                // Holds until the client drops the connection.
                while matches!(sock.read(&mut chunk).await, Ok(n) if n > 0) {}
                return;
            }
            Reply::Hangup => return,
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
    r.prompt_ver = "v3".into();
    r.schema_ver = "v2".into();
    r.input = r#"{"text":"b 10 kg 7500"}"#.into();
    r.ctx = r#"{"group":"bullion"}"#.into();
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

/// 10.6 `ok`: the request carries every paths/extract.yaml field and the answer maps to
/// `ExtractResponse`, `json` included.
#[tokio::test]
async fn at_fr_13_a_wa_flow_ai_client_ok_passes_fields() {
    let ok = StandIn::start(Reply::Ok).await;
    let res = ai_client(&ok.url, clock())
        .extract(extract_req(5450, 0))
        .await
        .unwrap();
    assert_eq!(res.status, ExtractStatus::Ok);
    let out: Value = serde_json::from_str(res.json.as_deref().unwrap()).unwrap();
    assert_eq!(out, json!({"intent": "deal"}));
    assert_eq!(res.provider.as_deref(), Some("cloud-a"));
    assert_eq!(res.model.as_deref(), Some("m1"));
    assert_eq!((res.latency_ms, res.queue_ms), (12, 3));
    assert_eq!(
        res.attempts,
        vec![ExtractAttempt::new("cloud-a", AttemptOutcome::Ok, 12)]
    );

    let (head, body) = ok.last();
    assert!(head.starts_with("POST /v1/extract HTTP/1.1"), "{head}");
    let host = ok.url.trim_start_matches("http://");
    assert_eq!(header(&head, "host").as_deref(), Some(host));
    assert_eq!(
        header(&head, "content-type").as_deref(),
        Some("application/json")
    );
    assert_eq!(
        header(&head, "content-length"),
        Some(body.len().to_string())
    );
    let sent: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        sent,
        json!({
            "job": "wa_intent",
            "prompt_ver": "v3",
            "schema_ver": "v2",
            "input": {"text": "b 10 kg 7500"},
            "ctx": {"group": "bullion"},
            "chain": [
                {"provider": "cloud-a", "cap_ms": 3000},
                {"provider": "local", "cap_ms": null},
            ],
            "claim_key": "wa:m-13",
            "attempt_id": 2,
            "cloud_window_ms": 5450,
            "local_deadline_ms": 0,
        })
    );

    // A base path is kept in front of /v1/extract; input that is not an object is 9001 before
    // any request.
    let client = ai_client(&format!("{}/ai/", ok.url), clock());
    client.extract(extract_req(5450, 0)).await.unwrap();
    assert!(
        ok.last().0.starts_with("POST /ai/v1/extract "),
        "{}",
        ok.last().0
    );
    let hits = ok.hits();
    let mut bad = extract_req(5450, 0);
    bad.input = "[1]".into();
    let err = client.extract(bad).await.unwrap_err();
    assert_eq!(err.code.num(), 9001);
    assert_eq!(ok.hits(), hits, "nothing sent");
}

/// 10.6 `exhausted` and busy: 3002 and 3004, one request each.
#[tokio::test]
async fn at_fr_13_a_wa_flow_ai_client_exhausted_and_busy() {
    let exhausted = StandIn::start(Reply::Exhausted).await;
    let err = ai_client(&exhausted.url, clock())
        .extract(extract_req(5450, 0))
        .await
        .unwrap_err();
    assert_eq!(err.code.num(), 3002, "exhausted opens an ask");
    assert_eq!(exhausted.hits(), 1);

    let busy = StandIn::start(Reply::Busy).await;
    let err = ai_client(&busy.url, clock())
        .extract(extract_req(5450, 0))
        .await
        .unwrap_err();
    assert_eq!(err.code.num(), 3004, "busy fails fast");
    assert_eq!(busy.hits(), 1, "busy is not retried");
}

/// Runs one extract against a `Slow` stand-in and checks it is still running 1 ms before
/// `deadline_ms` on the `FakeClock` and is 3003 at it, with one request sent.
async fn deadline_case(cloud_window_ms: u32, local_deadline_ms: u32, deadline_ms: u64) {
    let slow = StandIn::start(Reply::Slow).await;
    let clock = clock();
    let client = ai_client(&slow.url, clock.clone());
    let call: JoinHandle<Result<ExtractResponse, Error>> = tokio::spawn(async move {
        client
            .extract(extract_req(cloud_window_ms, local_deadline_ms))
            .await
    });
    eventually(|| slow.hits() == 1).await;
    advance(
        &clock,
        Duration::from_millis(deadline_ms - 1),
        Duration::from_millis(50),
    )
    .await;
    assert!(
        !call.is_finished(),
        "({cloud_window_ms}, {local_deadline_ms}): still waiting 1 ms before {deadline_ms} ms"
    );
    clock.advance(Duration::from_millis(1));
    let err = tokio::time::timeout(Duration::from_secs(5), call)
        .await
        .expect("answered at the deadline")
        .unwrap()
        .unwrap_err();
    assert_eq!(err.code.num(), 3003, "past window + 200 ms is DEADLINE");
    assert_eq!(slow.hits(), 1, "one attempt, no retry");
    assert_eq!(
        clock.monotonic().as_duration(),
        Duration::from_millis(deadline_ms)
    );
}

/// 10.6 deadline: the larger window + 200 ms on the injected clock.
#[tokio::test]
async fn at_fr_13_a_wa_flow_ai_client_deadline() {
    deadline_case(300, 0, 500).await;
    // Both windows set: the larger one + 200 ms.
    deadline_case(100, 400, 600).await;
}

/// 10.7: two calls in a row on one client reuse one kept-alive TCP connection.
#[tokio::test]
async fn wa_flow_ai_client_reuses_connection() {
    let stand_in = StandIn::start(Reply::Ok).await;
    let client = ai_client(&stand_in.url, clock());
    client.extract(extract_req(5450, 0)).await.unwrap();
    client.extract(extract_req(5450, 0)).await.unwrap();
    assert_eq!(stand_in.hits(), 2);
    assert_eq!(
        stand_in.conns(),
        1,
        "one keep-alive connection for two calls"
    );
}

/// Two calls at once each get their own connection: the second does not wait behind the first.
#[tokio::test]
async fn wa_flow_ai_client_parallel_calls_own_connections() {
    let slow = StandIn::start(Reply::Slow).await;
    let client = ai_client(&slow.url, clock());
    let (a, b) = (client.clone(), client.clone());
    let first = tokio::spawn(async move { a.extract(extract_req(5450, 0)).await });
    eventually(|| slow.hits() == 1).await;
    let second = tokio::spawn(async move { b.extract(extract_req(5450, 0)).await });
    eventually(|| slow.hits() == 2).await;
    assert_eq!(slow.conns(), 2);
    first.abort();
    second.abort();
}

/// 10.8: a connect error is 9001; a connection dropped with no answer is 9001 after one request,
/// with no second connection.
#[tokio::test]
async fn wa_flow_ai_client_connect_error_not_retried() {
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let err = ai_client(&url, clock())
        .extract(extract_req(5450, 0))
        .await
        .unwrap_err();
    assert_eq!(err.code.num(), 9001, "connect error");

    let hangup = StandIn::start(Reply::Hangup).await;
    let err = ai_client(&hangup.url, clock())
        .extract(extract_req(5450, 0))
        .await
        .unwrap_err();
    assert_eq!(err.code.num(), 9001, "no answer");
    settle().await;
    assert_eq!((hangup.conns(), hangup.hits()), (1, 1), "not retried");
}
