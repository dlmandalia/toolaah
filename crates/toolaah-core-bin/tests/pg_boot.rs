#![cfg(feature = "postgres")]
//! U2.00z DB-backed boot (feedback-1 option B), extended by U2.00q: the app starts through the real
//! `PgConnector` on a fresh schema ([`SQL`]), with the registry's wiring and workers.
//! It checks the slots wired from the `PgDb` handle (U2.00z: `PartyService`, `ExcessLedger`,
//! `Series`, `DocStore`; U2.00q: `StockService`, `AllocService`, `DoService`, `DeliveryService`), a
//! party create through `PartyService`, the live holding worker, and pins the paths that still
//! answer 503 `3004` for a missing slot: none since CR-115, which sets the api `trade_reader` and
//! `trade_events` seams, so `/trades*` are live; `/trades/1/events` (an SSE stream that does not
//! end) is checked apart from the sweep for `200`, `text/event-stream` and `retry: 2000`. The full
//! flow (receipt -> allotment run -> DO -> handover) and AC6 (each worker claims only its kinds)
//! are in `tests/e2e/`; what is still open is in evidence/U2.00q/remaining.md. Without
//! `TOOLAAH_TEST_DB_URL` the test prints `SKIP db` and returns.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use sqlx::PgConnection;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use toolaah_clock::FakeClock;
use toolaah_core_bin::app::{PgConnector, Startup};
use toolaah_core_bin::state::Mode;

/// W0 paths under `/v1` that answer 503 `3004` on this base, each with the slot it lacks
/// (crates/toolaah-api/src/router.rs; evidence/U2.00q/remaining.md).
/// Empty since CR-115 (`trade_reader` and `trade_events` set with a `PgDb`).
const STILL_3004: &[(&str, &str)] = &[];

/// W0 paths whose router is now live: none of them may answer 3004.
const LIVE: &[&str] = &[
    "/receipts",
    "/bars/1",
    "/bars/1/same-distinct",
    "/allotments/run",
    "/allotments/manual",
    "/allotments/impact",
    "/deliveries",
    "/dos",
    "/dos/1/approve",
    "/parties",
    "/parties/1",
    "/parties/1/aliases",
    "/parties/1/numbers",
    "/parties/1/gst-cos",
    "/docs/1/v/1/file",
    "/trades",
    "/trades/1",
    "/trades/1/fix",
    "/trades/1/cancel",
    "/trades/1/side-fix",
    "/trades/1/premium",
];

/// W0 bridge paths: 401 before any 503 while `bridge_auth` is unset (U2.08 D7, U2.00q).
const NO_BRIDGE_AUTH: &[&str] = &[
    "/wa/inbound",
    "/wa/outbox",
    "/wa/outbox/1/ack",
    "/asks/1/answer",
];

/// The `contracts/sql` files the wired slots and the holding worker read and write. Not every
/// file: as `toolaah_app` the test cannot apply 0110 (grants `pg_monitor`) or the files after 0204
/// (0204 revokes TRIGGER on `outbox` from the app); see evidence/U2.00z/defects.md D6.
const SQL: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0004_docs_vaults_templates.sql",
    "0010_event_ledger.sql",
    "0011_msg_claim.sql",
    "0012_outbox.sql",
    "0013_setting_metric.sql",
    "0020_outbox_holding_lock.sql",
    "0202_party_contact.sql",
    "0203_outbox_gate.sql",
    "0223_idempotency_key.sql",
];

/// The app through `PgConnector` on a fresh schema; only the api mocks (`Read`, `Settings`) are
/// added. `None` without a test database.
async fn boot(name: &str) -> Option<(TestApp, TestDb, Arc<FakeClock>)> {
    let Some(db) = test_db(name, SQL).await else {
        require_pg::skip("SKIP db: no test database");
        return None;
    };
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
        connector: Arc::new(PgConnector::new(clock.clone())),
        deps: Some(deps_ports()),
        wire_extra: Some(Box::new(api_mocks)),
    };
    Some((spawn_app(st).await, db, clock))
}

/// `POST path` with the write headers; status and body.
async fn post(addr: SocketAddr, path: &str, key: &str, body: &str) -> (u16, String) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\nIdempotency-Key: {key}\r\n\
         X-Source: ui\r\nX-Actor: ui\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let status = text
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
    (status, body)
}

/// The SSE path, checked apart from the sweep: `get` reads to EOF and the stream does not end.
const EVENTS: &str = "/v1/trades/1/events";

/// `GET path` on a connection that is dropped after the body's first frame (wall time, bounded):
/// the response head and that frame's data. An SSE stream does not end, so this never reads to EOF.
async fn first_frame(addr: SocketAddr, path: &str) -> (String, String) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req = format!("GET {path} HTTP/1.1\r\nHost: test\r\n\r\n");
    s.write_all(req.as_bytes()).await.unwrap();
    let mut text = String::new();
    let mut buf = [0u8; 1024];
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            // Chunked body: `<size>\r\n<data>\r\n`; the first chunk is the first frame.
            if let Some((head, body)) = text.split_once("\r\n\r\n")
                && let Some((size, rest)) = body.split_once("\r\n")
                && let Ok(n) = usize::from_str_radix(size.trim(), 16)
                && let Some(frame) = rest.get(..n)
            {
                return (head.to_owned(), frame.to_owned());
            }
            let n = s.read(&mut buf).await.unwrap();
            assert!(n > 0, "{path} closed before its first frame: {text}");
            text.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{path}: no first frame within 10 s: {text}"))
}

fn code_num(body: &str) -> Option<u16> {
    let rest = body.split_once("\"code_num\":")?.1.trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

async fn state_of(c: &mut PgConnection, id: i64) -> String {
    sqlx::query_scalar("SELECT state FROM outbox WHERE id = $1")
        .bind(id)
        .fetch_one(c)
        .await
        .unwrap()
}

async fn due_row(c: &mut PgConnection, kind: &str, payload: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO outbox (kind, payload, due_at) \
         VALUES ($1, $2::jsonb, now() - interval '1 s') RETURNING id",
    )
    .bind(kind)
    .bind(payload)
    .fetch_one(c)
    .await
    .unwrap()
}

/// No PgDb handle (`FakeConnector`, `MockDb`): wiring does no I/O and leaves every Postgres-backed
/// slot unset.
#[tokio::test]
async fn pg_boot_without_handle_leaves_slots_unset() {
    let app = spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |_, _| {},
    ))
    .await;
    let p = &app.state.ports;
    assert!(app.state.pg.is_none());
    assert!(p.party_service.is_none() && p.excess_ledger.is_none());
    assert!(p.series.is_none() && p.doc_store.is_none());
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_boot() {
    let Some((app, db, clock)) = boot("pg_boot").await else {
        return;
    };
    let mut c = db.connect().await;

    // 1. Slots wired from the PgDb handle; VaultDelivery is wired by CR-212.
    let p = &app.state.ports;
    assert!(app.state.pg.is_some(), "PgConnector hands its PgDb on");
    assert!(p.party_service.is_some(), "PartyService");
    assert!(p.excess_ledger.is_some(), "ExcessLedger");
    assert!(p.series.is_some(), "Series");
    assert!(p.doc_store.is_some(), "DocStore");
    assert!(p.stock_service.is_some(), "StockService");
    assert!(p.alloc_service.is_some(), "AllocService");
    assert!(p.do_service.is_some(), "DoService");
    assert!(p.delivery_service.is_some(), "DeliveryService");
    assert!(p.pricing.is_some(), "Pricing");
    assert!(p.trade_service.is_some(), "TradeService (CR-108)");
    assert!(
        p.vault_delivery.is_some(),
        "VaultDelivery: PgVaultDelivery (CR-212, ADR-051 ruling 5)"
    );

    // 2. Party create through the PartyService slot.
    let le: i64 = sqlx::query_scalar(
        "INSERT INTO legal_entity (name, gstin) VALUES ('Boot Ltd', '24AAAAA0000A1Z5') RETURNING id",
    )
    .fetch_one(&mut c)
    .await
    .unwrap();
    let body = format!(
        r#"{{"code":"BOOT","display_name":"Boot Ltd","legal_entity_id":{le},"tds_rate_bp":10,"roles":["client"]}}"#
    );
    let (status, res) = post(app.addr, "/v1/parties", "boot-party", &body).await;
    assert_eq!(status, 201, "create party: {res}");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM party WHERE code = 'BOOT'")
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(n, 1, "the party row is in Postgres");

    // 3. The holding worker sends for its row (each worker's kinds alone: tests/e2e/kinds.rs).
    sqlx::query(
        "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) \
         VALUES ('boot', 'IN_PROGRESS', 1, 1, now() + interval '60 s')",
    )
    .execute(&mut c)
    .await
    .unwrap();
    let hold = due_row(&mut c, "holding", r#"{"claim_key":"boot"}"#).await;
    // Each check is a DB round trip, which gives the worker time to run (wall time, bounded).
    tokio::time::timeout(Duration::from_secs(10), async {
        while state_of(&mut c, hold).await != "DONE" {
            clock.advance(Duration::from_secs(1));
            settle().await;
        }
    })
    .await
    .expect("holding worker never sent");
    let replies: i64 = sqlx::query_scalar("SELECT count(*) FROM outbox WHERE kind = 'wa_reply'")
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(replies, 1, "one holding reply queued");

    // 4. 3004 sweep: exactly the pinned paths answer 503 3004.
    let mut got = Vec::new();
    for path in STILL_3004
        .iter()
        .map(|(p, _)| *p)
        .chain(LIVE.iter().copied())
        .chain(NO_BRIDGE_AUTH.iter().copied())
    {
        let (status, body) = get(app.addr, &format!("/v1{path}")).await;
        if status == 503 && code_num(&body) == Some(3004) {
            got.push(path);
        }
        if NO_BRIDGE_AUTH.contains(&path) {
            assert_eq!(status, 401, "{path} without bridge_auth: {body}");
        }
    }
    let want: Vec<&str> = STILL_3004.iter().map(|(p, _)| *p).collect();
    assert_eq!(got, want, "paths answering 503 3004");
    let (head, frame) = first_frame(app.addr, EVENTS).await;
    assert_eq!(head.split(' ').nth(1), Some("200"), "{EVENTS}: {head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("content-type: text/event-stream"),
        "{EVENTS}: {head}"
    );
    assert_eq!(frame, "retry: 2000\n\n", "{EVENTS}: first frame");

    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    drop(c);
    db.drop_schema().await;
}
