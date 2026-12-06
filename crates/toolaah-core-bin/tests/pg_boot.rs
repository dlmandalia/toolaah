#![cfg(feature = "postgres")]
//! U2.00z DB-backed boot (feedback-1 option B): the app starts through the real `PgConnector` on a
//! fresh schema ([`SQL`]), with the registry's wiring and workers.
//! It checks the slots this unit wires from the `PgDb` handle (`PartyService`, `ExcessLedger`,
//! `Series`, `DocStore`), a party create through `PartyService`, the live holding worker (it
//! touches only `holding` rows; the outbox and reallot workers stay idle), and pins the W0 paths
//! that still answer 503 `3004` for a missing slot. Not the full e2e (receipt -> allotment run ->
//! DO -> handover): that and the rest are U2.00q (#617), see evidence/U2.00z/remaining.md.
//! Without `TOOLAAH_TEST_DB_URL` the test prints `SKIP db` and returns.

mod common;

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
/// (crates/toolaah-api/src/router.rs; evidence/U2.00z/remaining.md).
const STILL_3004: &[(&str, &str)] = &[
    ("/trades", "TradeService, trade_reader, trade_events"),
    ("/trades/1", "TradeService, trade_reader, trade_events"),
    (
        "/trades/1/events",
        "TradeService, trade_reader, trade_events",
    ),
    ("/trades/1/fix", "TradeService, trade_reader, trade_events"),
    (
        "/trades/1/cancel",
        "TradeService, trade_reader, trade_events",
    ),
    (
        "/trades/1/side-fix",
        "TradeService, trade_reader, trade_events",
    ),
    (
        "/trades/1/premium",
        "TradeService, trade_reader, trade_events",
    ),
    ("/receipts", "StockService"),
    ("/bars/1", "StockService"),
    ("/bars/1/same-distinct", "StockService"),
    ("/allotments/run", "AllocService"),
    ("/allotments/manual", "AllocService"),
    ("/allotments/impact", "AllocService"),
    ("/deliveries", "DeliveryService"),
    ("/dos", "DoService"),
    ("/dos/1/approve", "DoService"),
];

/// W0 paths whose router is now live: none of them may answer 3004.
const LIVE: &[&str] = &[
    "/parties",
    "/parties/1",
    "/parties/1/aliases",
    "/parties/1/numbers",
    "/parties/1/gst-cos",
    "/docs/1/v/1/file",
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
];

/// The app through `PgConnector` on a fresh schema; only the api mocks (`Read`, `Settings`) are
/// added. `None` without a test database.
async fn boot(name: &str) -> Option<(TestApp, TestDb, Arc<FakeClock>)> {
    let Some(db) = test_db(name, SQL).await else {
        println!("SKIP db: no test database");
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
async fn post(addr: std::net::SocketAddr, path: &str, key: &str, body: &str) -> (u16, String) {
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

    // 1. Slots wired from the PgDb handle; the rest stay unset (remaining.md).
    let p = &app.state.ports;
    assert!(app.state.pg.is_some(), "PgConnector hands its PgDb on");
    assert!(p.party_service.is_some(), "PartyService");
    assert!(p.excess_ledger.is_some(), "ExcessLedger");
    assert!(p.series.is_some(), "Series");
    assert!(p.doc_store.is_some(), "DocStore");
    for (name, set) in [
        ("TradeService", p.trade_service.is_some()),
        ("Pricing", p.pricing.is_some()),
        ("StockService", p.stock_service.is_some()),
        ("AllocService", p.alloc_service.is_some()),
        ("DoService", p.do_service.is_some()),
        ("VaultDelivery", p.vault_delivery.is_some()),
        ("DeliveryService", p.delivery_service.is_some()),
    ] {
        assert!(!set, "{name} is listed as unset in remaining.md");
    }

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

    // 3. The holding worker sends for its row only; outbox and reallot stay idle.
    sqlx::query(
        "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) \
         VALUES ('boot', 'IN_PROGRESS', 1, 1, now() + interval '60 s')",
    )
    .execute(&mut c)
    .await
    .unwrap();
    let hold = due_row(&mut c, "holding", r#"{"claim_key":"boot"}"#).await;
    let render = due_row(&mut c, "render", "{}").await;
    let reallot = due_row(&mut c, "reallot", r#"{"trade_id":1,"version":1}"#).await;
    // Each check is a DB round trip, which gives the worker time to run (wall time, bounded).
    tokio::time::timeout(Duration::from_secs(10), async {
        while state_of(&mut c, hold).await != "DONE" {
            clock.advance(Duration::from_secs(1));
            settle().await;
        }
    })
    .await
    .expect("holding worker never sent");
    // A few more worker wakes: the other kinds are still untouched.
    for _ in 0..3 {
        clock.advance(Duration::from_secs(1));
        settle().await;
        state_of(&mut c, hold).await;
    }
    assert_eq!(state_of(&mut c, render).await, "NEW", "outbox worker idle");
    assert_eq!(
        state_of(&mut c, reallot).await,
        "NEW",
        "reallot worker idle"
    );
    let claimed: i64 = sqlx::query_scalar("SELECT count(*) FROM outbox WHERE state = 'CLAIMED'")
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(claimed, 0, "no row of another kind is CLAIMED");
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

    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    drop(c);
    db.drop_schema().await;
}
