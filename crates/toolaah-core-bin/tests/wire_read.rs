//! U2.09 `wire/read.rs`: Read (M26) and Metrics (M35) wired into the state, and the unit-row
//! routes `/v1/dashboard`, `/v1/status`, `/v1/pending`, `/v1/events`, `/v1/trades/{id}/events`
//! (SSE), `/v1/healthz`, `/v1/readyz` (04-lld/02-w2-wiring §1-2). Error map per
//! 04-lld/00-contracts-api §4: 1001 -> 422, 1003 -> 404, 3001 -> 503, 3004 -> 503.
//!
//! No route of this unit takes `If-Match` (contracts/openapi/paths/read.yaml, and the GET of
//! `/trades/{id}/events` in paths/trades.yaml), so the 1006 missing / 2001 stale checks do not apply.
//!
//! Tests marked `#[ignore = "D: ..."]` need a port impl or route that is not on this base; each is
//! listed in evidence/U2.09/defects.md.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use toolaah_core_bin::app::{self, PgConnector, Startup};
use toolaah_core_bin::state::{Deps, Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_ports::*;

/// `Deps` over mocks; `MockDb` has no expectations, so any DB call at wire time panics.
fn deps() -> Deps {
    let dp = deps_ports();
    Deps {
        db: Arc::new(MockDb::new()),
        clock: clock(),
        settings: dp.settings,
        outbox: dp.outbox,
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

/// One HTTP/1.1 GET over a fresh connection.
async fn get_res(addr: SocketAddr, path: &str) -> Res {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req = format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n");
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

/// Asserts a 200 `{items, next_cursor}` page and returns its items.
fn page_items(res: &Res, path: &str) -> Vec<Value> {
    assert_eq!(res.status, 200, "{path}: {}", res.body);
    let v = res.json();
    assert!(v.get("next_cursor").is_some(), "{path}: {}", res.body);
    v["items"]
        .as_array()
        .unwrap_or_else(|| panic!("{path}: no items array: {}", res.body))
        .clone()
}

fn one_page(item: &str) -> Page {
    let mut p = Page::default();
    p.items = vec![item.to_string()];
    p
}

/// `wire/read.rs` alone: Read and Metrics have no impl core-bin can name, so both stay unset; no
/// other unit's slot is touched; no I/O (`MockDb` has no expectations).
#[test]
fn wire_read_leaves_unmerged_ports_unset() {
    let mut b = builder();
    wire::read::wire(&mut b, &deps());
    let state = b.build(Mode::Test).unwrap();
    let p = &state.ports;
    assert!(
        p.read.is_none(),
        "Read: toolaah-read not a core-bin dependency"
    );
    assert!(
        p.metrics.is_none(),
        "Metrics: toolaah-metrics not a core-bin dependency"
    );
    assert!(p.settings.is_none() && p.render.is_none() && p.trade_service.is_none());
}

/// `wire_all` runs `wire/read.rs` with the other wire files, still with no I/O; in prod the unset
/// Read and Metrics slots are refused with exit 4.
#[test]
fn wire_read_in_wire_all() {
    let mut b = builder();
    app::wire_all(&mut b, &deps());
    let state = b.build(Mode::Test).unwrap();
    assert!(state.ports.read.is_none());
    assert!(state.ports.metrics.is_none());

    let mut b = builder();
    app::wire_all(&mut b, &deps());
    let err = b.build(Mode::Prod).err().expect("prod refuses unset ports");
    assert_eq!(err.exit_code(), 4);
    assert!(err.to_string().contains("Read (unset)"), "{err}");
    assert!(err.to_string().contains("Metrics (unset)"), "{err}");
}

/// The unit-row read routes on the started app, with a `Read` mock set after `wire_all`: each view
/// is 200 `{items, next_cursor}`, `limit` over 200 is 422/1001 before any port call, `/healthz` 200.
#[tokio::test]
async fn wire_read_routes_over_mock_read() {
    let app = spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |b, _| {
            let mut read = MockRead::new();
            read.expect_dashboard()
                .returning(|_| Ok(one_page(r#"{"counterparty_id":1}"#)));
            read.expect_status()
                .returning(|_| Ok(one_page(r#"{"trade_id":1}"#)));
            read.expect_pending()
                .returning(|_| Ok(one_page(r#"{"trade_id":2}"#)));
            read.expect_events()
                .returning(|_, _, _| Ok(one_page(r#"{"id":3}"#)));
            b.set_read(Arc::new(read));
        },
    ))
    .await;
    for path in ["/v1/dashboard", "/v1/status", "/v1/pending", "/v1/events"] {
        let res = get_res(app.addr, path).await;
        assert_eq!(page_items(&res, path).len(), 1, "{path}");
        let res = get_res(app.addr, &format!("{path}?limit=201")).await;
        assert_eq!(res.status, 422, "{path} limit 201: {}", res.body);
        assert_eq!(res.code_num(), Some(1001), "{path} limit 201");
    }
    assert_eq!(get_res(app.addr, "/v1/healthz").await.status, 200);
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

/// The Read port answering 3004 `BUSY` is 503 problem+json with `retry_after_ms`.
#[tokio::test]
async fn wire_read_busy_3004() {
    let app = spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |b, _| {
            let mut read = MockRead::new();
            read.expect_dashboard()
                .returning(|_| Err(Error::new(ErrorCode::Busy, "read busy")));
            b.set_read(Arc::new(read));
        },
    ))
    .await;
    let res = get_res(app.addr, "/v1/dashboard").await;
    assert_eq!(res.status, 503, "{}", res.body);
    assert_eq!(res.code_num(), Some(3004));
    assert!(
        res.header("content-type")
            .is_some_and(|c| c.starts_with("application/problem+json")),
        "{}",
        res.head
    );
    assert!(
        res.json()["retry_after_ms"].as_u64().is_some(),
        "{}",
        res.body
    );
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

/// `/readyz`: 200 when `vps` streams with flush lag <= 50 ms; 503 problem 3001 when it is not
/// streaming or lags over 50 ms.
#[tokio::test]
async fn wire_read_readyz() {
    let clock = clock();
    let app = spawn_app(startup(
        clock.clone(),
        FakeConnector::ok(FakeMon::healthy()),
        |_, _| {},
    ))
    .await;
    let s = &app.state;
    // Ack slot empty: 503 3001 whatever the other inputs.
    set_inputs_good(s, &clock);
    let res = get_res(app.addr, "/v1/readyz").await;
    assert_eq!(res.status, 503, "ack empty: {}", res.body);
    assert_eq!(res.code_num(), Some(3001), "ack empty");
    assert!(s.set_ack(Arc::new(OpenAck)));

    set_inputs_good(s, &clock);
    assert_eq!(
        get_res(app.addr, "/v1/readyz").await.status,
        200,
        "streaming, lag 0"
    );
    s.ready.set_flush_lag_ms(50);
    assert_eq!(
        get_res(app.addr, "/v1/readyz").await.status,
        200,
        "lag 50 ms"
    );

    for (name, streaming, lag_ms) in [
        ("vps not streaming", false, 0),
        ("flush lag 51 ms", true, 51),
    ] {
        set_inputs_good(s, &clock);
        s.ready.set_streaming(streaming);
        s.ready.set_flush_lag_ms(lag_ms);
        let res = get_res(app.addr, "/v1/readyz").await;
        assert_eq!(res.status, 503, "{name}: {}", res.body);
        assert_eq!(res.code_num(), Some(3001), "{name}: {}", res.body);
    }
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

/// The `contracts/sql` tables the read views select from.
const SQL: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0004_docs_vaults_templates.sql",
    "0010_event_ledger.sql",
    "0011_msg_claim.sql",
    "0012_outbox.sql",
    "0013_setting_metric.sql",
];

/// The read views (sql/0100, sql/0105). Their `grant` lines name roles only sql/0014 creates, which
/// needs a superuser, so they are left out on the test schema.
const VIEWS: &[&str] = &["0100_read_views.sql", "0105_v_trade_position.sql"];

async fn apply_views(db: &TestDb) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    let mut c = db.connect().await;
    for f in VIEWS {
        let sql: String = std::fs::read_to_string(dir.join(f))
            .unwrap()
            .lines()
            .filter(|l| !l.trim_start().starts_with("grant "))
            .map(|l| format!("{l}\n"))
            .collect();
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
}

/// The app on a fresh test schema through the real `PgConnector`, with the registry's wiring; only
/// `Settings` is added (as a mock), so the `Read` slot is whatever `wire/read.rs` set. `None`
/// without a test database.
async fn db_app(name: &str) -> Option<(TestApp, TestDb)> {
    let db = test_db(name, SQL).await?;
    apply_views(&db).await;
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
        wire_extra: Some(Box::new(|b: &mut StateBuilder, _: &Deps| {
            b.set_settings(Arc::new(not_found_settings()));
            b.mark_mock("Settings");
        })),
    };
    Some((spawn_app(st).await, db))
}

/// A counterparty (legal entity + party); its id.
async fn seed_party(db: &TestDb, code: &str) -> i64 {
    let mut c = db.connect().await;
    sqlx::query_scalar(
        "WITH le AS (INSERT INTO legal_entity (name, gstin) \
         VALUES ('Party ' || $1, '24BBBBB0000B1Z5') RETURNING id) \
         INSERT INTO party (code, display_name, legal_entity_id) \
         SELECT $1, 'Party ' || $1, id FROM le RETURNING id",
    )
    .bind(code)
    .fetch_one(&mut c)
    .await
    .unwrap()
}

/// One trade; its id.
struct T<'a> {
    party: i64,
    serial: i32,
    side: &'a str,
    qty: i64,
    price: Option<i64>,
    day: &'a str,
    void: bool,
}

async fn seed_trade(db: &TestDb, t: T<'_>) -> i64 {
    let mut c = db.connect().await;
    sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         gst_incl_price_paise, tax_profile, price_state, serial, ref, void, source, trade_day) \
         VALUES ($1, 'DELIVERY', 'OUTRIGHT', $2, (SELECT min(id) FROM commodity), $3, $4, '{}', \
         'OPEN_PRICED', $5, 'T-' || $5, $6, 'ui', $7::date) RETURNING id",
    )
    .bind(t.side)
    .bind(t.party)
    .bind(t.qty)
    .bind(t.price)
    .bind(t.serial)
    .bind(t.void)
    .bind(t.day)
    .fetch_one(&mut c)
    .await
    .unwrap()
}

/// `wire_read` with the real impls: the four views are 200 `{items, next_cursor}`, `limit` over 200
/// is 422/1001, `/healthz` 200, and an unknown trade on `/trades/{id}/events` is 404 problem 1003.
/// Each view prints a line once it passes, so a run shows how far the loop got.
#[tokio::test]
#[ignore = "D: /v1/trades/{id}/events opens a stream for an unknown trade instead of 404 / 1003 (evidence/CR-142/defects.md row 2), see evidence/CR-153/defects.md"]
async fn wire_read() {
    let Some((app, db)) = db_app("wire_read").await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let party = seed_party(&db, "W1").await;
    let id = seed_trade(
        &db,
        T {
            party,
            serial: 1,
            side: "buy",
            qty: 10_000,
            price: Some(700_000),
            day: "2026-11-02",
            void: false,
        },
    )
    .await;
    for path in ["/v1/dashboard", "/v1/status", "/v1/pending", "/v1/events"] {
        let res = get_res(app.addr, path).await;
        page_items(&res, path);
        let res = get_res(app.addr, &format!("{path}?limit=201")).await;
        assert_eq!(res.status, 422, "{path} limit 201: {}", res.body);
        assert_eq!(res.code_num(), Some(1001), "{path} limit 201");
        eprintln!("{path}: 200 page, limit 201 422/1001");
    }
    assert_eq!(get_res(app.addr, "/v1/healthz").await.status, 200);
    // Bounded: an unknown trade that gets a 200 SSE stream instead of the 404 would never end.
    let path = format!("/v1/trades/{}/events", id + 1000);
    let res = tokio::time::timeout(Duration::from_secs(5), get_res(app.addr, &path))
        .await
        .unwrap_or_else(|_| panic!("{path}: no complete response within 5 s, not a 404"));
    assert_eq!(res.status, 404, "{}", res.body);
    assert!(
        res.header("content-type")
            .is_some_and(|c| c.starts_with("application/problem+json")),
        "{}",
        res.head
    );
    assert_eq!(res.code_num(), Some(1003));
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}

/// One `event` ledger row on `object_type` / `object_id` (zero hashes; the chain is not read).
async fn seed_event(db: &TestDb, seq: i64, object_type: &str, object_id: &str, action: &str) {
    let mut c = db.connect().await;
    sqlx::query(
        "INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, \
         object_id, before, after, version) VALUES ($1, decode(repeat('00', 32), 'hex'), \
         decode(repeat('00', 32), 'hex'), timestamptz '2026-12-14 10:00:00+00' + $1 * interval \
         '1 second', 'u1', 'ui', $2, $3, $4, NULL, jsonb_build_object('seq', $1), 1)",
    )
    .bind(seq)
    .bind(action)
    .bind(object_type)
    .bind(object_id)
    .execute(&mut c)
    .await
    .unwrap();
}

/// CR-153: `/v1/events` from the `event` ledger. One trade's events come back in ascending `seq`
/// with the ten item keys; the other trade's and the outbox row are filtered out. `limit` 0 / 201
/// and a cursor this view did not issue are 422 / 1001.
#[tokio::test]
async fn wire_read_events() {
    let Some((app, db)) = db_app("wire_read_events").await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let party = seed_party(&db, "E1").await;
    let mut ids = Vec::new();
    for serial in [1, 2] {
        let id = seed_trade(
            &db,
            T {
                party,
                serial,
                side: "buy",
                qty: 10_000,
                price: Some(700_000),
                day: "2026-11-02",
                void: false,
            },
        )
        .await;
        ids.push(id.to_string());
    }
    let (n, m) = (&ids[0], &ids[1]);
    for (seq, object_type, object_id, action) in [
        (5, "trade", n.as_str(), "trade.priced"),
        (1, "trade", n.as_str(), "trade.created"),
        (2, "trade", m.as_str(), "trade.created"),
        (4, "outbox", n.as_str(), "outbox.sent"),
        (3, "trade", n.as_str(), "trade.edited"),
    ] {
        seed_event(&db, seq, object_type, object_id, action).await;
    }
    let path = format!("/v1/events?object_type=trade&object_id={n}&limit=200");
    let res = get_res(app.addr, &path).await;
    let items = page_items(&res, &path);
    assert_eq!(res.json()["next_cursor"], Value::Null, "{}", res.body);
    let got: Vec<_> = items
        .iter()
        .map(|i| (i["seq"].as_i64(), i["action"].as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            (Some(1), Some("trade.created")),
            (Some(3), Some("trade.edited")),
            (Some(5), Some("trade.priced")),
        ],
        "{}",
        res.body
    );
    let mut want_keys = [
        "seq",
        "at",
        "actor",
        "source",
        "action",
        "object_type",
        "object_id",
        "before",
        "after",
        "version",
    ];
    want_keys.sort_unstable();
    for item in &items {
        let mut keys: Vec<_> = item
            .as_object()
            .unwrap_or_else(|| panic!("item is not an object: {item}"))
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, want_keys, "{item}");
        assert_eq!(item["object_type"], "trade", "{item}");
        assert_eq!(item["object_id"].as_str(), Some(n.as_str()), "{item}");
    }
    for bad in ["limit=0", "limit=201", "cursor=zzz"] {
        let path = format!("/v1/events?object_type=trade&object_id={n}&{bad}");
        let res = get_res(app.addr, &path).await;
        assert_eq!(res.status, 422, "{path}: {}", res.body);
        assert_eq!(res.code_num(), Some(1001), "{path}: {}", res.body);
    }
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}

/// An open SSE response: head, then the stream to read frames from.
struct Stream {
    head: String,
    sock: TcpStream,
    buf: String,
}

impl Stream {
    async fn open(addr: SocketAddr, path: &str, last_event_id: Option<&str>) -> Stream {
        let mut sock = TcpStream::connect(addr).await.unwrap();
        let mut req = format!("GET {path} HTTP/1.1\r\nHost: test\r\nAccept: text/event-stream\r\n");
        if let Some(id) = last_event_id {
            req += &format!("Last-Event-ID: {id}\r\n");
        }
        req += "\r\n";
        sock.write_all(req.as_bytes()).await.unwrap();
        let mut s = Stream {
            head: String::new(),
            sock,
            buf: String::new(),
        };
        s.read_until("\r\n\r\n").await;
        let (head, rest) = s.buf.split_once("\r\n\r\n").unwrap();
        (s.head, s.buf) = (head.to_string(), rest.to_string());
        s
    }

    /// Reads until the buffer holds `needle` (wall time, bounded at 5 s).
    async fn read_until(&mut self, needle: &str) {
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut chunk = [0u8; 1024];
            while !self.buf.contains(needle) {
                let n = self.sock.read(&mut chunk).await.unwrap();
                assert!(n > 0, "stream closed before {needle:?}: {}", self.buf);
                self.buf.push_str(&String::from_utf8_lossy(&chunk[..n]));
            }
        })
        .await
        .unwrap_or_else(|_| panic!("no {needle:?} within 5 s: {}", self.buf));
    }

    fn status(&self) -> u16 {
        self.head
            .split(' ')
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0)
    }
}

/// The `AppState` hub topic of a trade's re-allot stream (see evidence/U2.09/defects.md row 4).
fn topic(trade_id: i64) -> String {
    format!("trade:{trade_id}")
}

fn reallot_data(trade_id: i64, version: i32) -> String {
    format!(r#"{{"trade_id":{trade_id},"reallot_state":"DONE","version":{version}}}"#)
}

/// `GET /v1/trades/{id}/events`: 200 `text/event-stream` with `retry: 2000`; a publish through the
/// `AppState` hub arrives as `reallot` with `id: <trade_id>:<seq>` and its data; a reconnect with
/// `Last-Event-ID` replays only the later ids.
#[tokio::test]
#[ignore = "D: /v1/trades/{id}/events not mounted and the AppState SseHub has no event id or replay, see evidence/U2.09/defects.md"]
async fn wire_read_sse_smoke() {
    let Some((app, db)) = db_app("wire_read_sse").await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let party = seed_party(&db, "S1").await;
    let id = seed_trade(
        &db,
        T {
            party,
            serial: 1,
            side: "sell",
            qty: 10_000,
            price: None,
            day: "2026-11-02",
            void: false,
        },
    )
    .await;
    let path = format!("/v1/trades/{id}/events");
    let mut s = Stream::open(app.addr, &path, None).await;
    assert_eq!(s.status(), 200, "{}", s.head);
    assert!(
        s.head
            .to_ascii_lowercase()
            .contains("content-type: text/event-stream"),
        "{}",
        s.head
    );
    s.read_until("retry: 2000").await;

    for v in 1..=3 {
        app.state
            .publish(&topic(id), "reallot", &reallot_data(id, v));
    }
    s.read_until(&format!("id: {id}:3")).await;
    for v in 1..=3 {
        assert!(s.buf.contains(&format!("id: {id}:{v}")), "{}", s.buf);
        assert!(s.buf.contains(&reallot_data(id, v)), "{}", s.buf);
    }
    assert!(s.buf.contains("event: reallot"), "{}", s.buf);
    for key in ["trade_id", "reallot_state", "version"] {
        assert!(s.buf.contains(&format!("\"{key}\"")), "{key}: {}", s.buf);
    }
    drop(s);

    let mut again = Stream::open(app.addr, &path, Some(&format!("{id}:1"))).await;
    assert_eq!(again.status(), 200, "{}", again.head);
    again.read_until(&format!("id: {id}:3")).await;
    assert!(
        !again.buf.contains(&format!("id: {id}:1\n")),
        "{}",
        again.buf
    );
    assert!(again.buf.contains(&format!("id: {id}:2")), "{}", again.buf);
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}

/// AT-FR-33-a: `/dashboard` net qty and value by counterparty and period equal the fixture totals
/// (void trades out; value = sum(+-qty * price) / 10000, rounded once per row; unpriced counted).
#[tokio::test]
#[ignore = "D: Read impl missing (toolaah-read not a core-bin dependency, no Db-backed ReadStore), see evidence/U2.09/defects.md"]
async fn at_fr_33_a() {
    let Some((app, db)) = db_app("at_fr_33").await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let a = seed_party(&db, "A").await;
    let b = seed_party(&db, "B").await;
    let trades = [
        (a, 1, "buy", 20_000, Some(700_000), "2026-10-03", false),
        (a, 2, "sell", 5_000, Some(710_000), "2026-10-20", false),
        (a, 3, "buy", 1_000, None, "2026-10-21", false),
        (a, 4, "buy", 99_000, Some(1), "2026-10-22", true),
        (a, 5, "sell", 3_000, Some(720_000), "2026-11-01", false),
        (b, 6, "sell", 7_000, Some(705_000), "2026-10-05", false),
    ];
    for (party, serial, side, qty, price, day, void) in trades {
        seed_trade(
            &db,
            T {
                party,
                serial,
                side,
                qty,
                price,
                day,
                void,
            },
        )
        .await;
    }
    // (counterparty, period, net_qty, net_value_paise, unpriced_count)
    let mut want = vec![
        // 20000*700000 - 5000*710000 = 10_450_000_000 / 10000
        (a, "2026-10".to_string(), 16_000, 1_045_000, 1),
        (a, "2026-11".to_string(), -3_000, -216_000, 0),
        (b, "2026-10".to_string(), -7_000, -493_500, 0),
    ];
    want.sort();
    let res = get_res(app.addr, "/v1/dashboard?limit=200").await;
    let mut got: Vec<_> = page_items(&res, "/v1/dashboard")
        .iter()
        .map(|i| {
            (
                i["counterparty_id"].as_i64().unwrap(),
                i["period"].as_str().unwrap().to_string(),
                i["net_qty"].as_i64().unwrap(),
                i["net_value_paise"].as_i64().unwrap(),
                i["unpriced_count"].as_i64().unwrap(),
            )
        })
        .collect();
    got.sort();
    assert_eq!(got, want);
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}

/// AT-FR-62-a: `/status` for a fixture trade answers from the DB with that trade's row and ref.
#[tokio::test]
#[ignore = "D: Read impl missing (toolaah-read not a core-bin dependency, no Db-backed StatusStore), see evidence/U2.09/defects.md"]
async fn at_fr_62_a() {
    let Some((app, db)) = db_app("at_fr_62").await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let party = seed_party(&db, "P62").await;
    let id = seed_trade(
        &db,
        T {
            party,
            serial: 62,
            side: "sell",
            qty: 12_500,
            price: Some(700_000),
            day: "2026-11-02",
            void: false,
        },
    )
    .await;
    let res = get_res(app.addr, "/v1/status?limit=200").await;
    let items = page_items(&res, "/v1/status");
    let row = items
        .iter()
        .find(|i| i["trade_id"].as_i64() == Some(id))
        .unwrap_or_else(|| panic!("trade {id} not in /status: {}", res.body));
    assert_eq!(row["ref"], "T-62");
    assert_eq!(row["version"], 1);
    assert_eq!(row["qty"], 12_500);
    assert_eq!(row["delivered_qty"], 0);
    assert_eq!(row["pending"], 12_500);
    assert_eq!(row["status"], "OPEN");
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}

/// AT-NFR-2-a: `/dashboard` on the fixture, after warm-up, has p50 <= 300 ms and p95 <= 1 s
/// (wall time over 40 calls).
#[tokio::test]
#[ignore = "D: Read impl missing (toolaah-read not a core-bin dependency, no Db-backed ReadStore), see evidence/U2.09/defects.md"]
async fn at_nfr_2_a() {
    let Some((app, db)) = db_app("at_nfr_2").await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let mut parties = Vec::new();
    for p in 0..10 {
        parties.push(seed_party(&db, &format!("N{p}")).await);
    }
    for n in 0..300 {
        let day = format!("2026-{:02}-10", 1 + n % 12);
        seed_trade(
            &db,
            T {
                party: parties[usize::try_from(n % 10).unwrap()],
                serial: n,
                side: if n % 2 == 0 { "buy" } else { "sell" },
                qty: 1_000 + i64::from(n),
                price: Some(700_000),
                day: &day,
                void: false,
            },
        )
        .await;
    }
    for _ in 0..5 {
        page_items(&get_res(app.addr, "/v1/dashboard").await, "warm-up");
    }
    let mut ms = Vec::new();
    for _ in 0..40 {
        let t0 = tokio::time::Instant::now();
        let res = get_res(app.addr, "/v1/dashboard").await;
        ms.push(t0.elapsed());
        page_items(&res, "/v1/dashboard");
    }
    ms.sort();
    let p50 = ms[ms.len() / 2];
    let p95 = ms[ms.len() * 95 / 100];
    assert!(p50 <= Duration::from_millis(300), "p50 {p50:?}");
    assert!(p95 <= Duration::from_secs(1), "p95 {p95:?}");
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}
