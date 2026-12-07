//! U2.06 `wire/docs.rs`: DoService (M16), DocStore + Series (M14), Render (M15), VaultDelivery +
//! TemplateStore (M17) and DeliveryService (M18) wired into the state, and the unit-row routes
//! `/v1/dos*`, `/v1/docs/{id}/v/{n}/file`, `/v1/deliveries` (04-lld/02-w2-wiring §1-2). Error map per
//! 04-lld/00-contracts-api §4: 2006 -> 422, 2007 -> 409, 1003 -> 404, 1004 -> 413.
//!
//! Tests marked `#[ignore = "needs ..."]` need a port impl or Settings key that is not on this base;
//! each is listed with its owner in evidence/U2.00q/remaining.md. `DocStore` and `Series` (U2.00z)
//! and `DoService` and `DeliveryService` (U2.00q) are Postgres slots, set only with a `PgDb` handle
//! (`db_app`).
#![allow(non_snake_case)]

mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use common::*;
use serde_json::{Value, json};
use sqlx::Connection;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use toolaah_core_bin::app::{PgConnector, Startup};
use toolaah_core_bin::state::{Deps, Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_ports::*;
use toolaah_types::TemplateId;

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

/// `wire/docs.rs` alone, without a `PgDb` handle: Render and TemplateStore are set; DocStore and
/// Series (Postgres only) and the ports with no impl stay unset; no other unit's slot is touched;
/// no I/O.
#[test]
fn wire_docs_sets_merged_impls() {
    let mut b = StateBuilder::new(
        clock(),
        Arc::new(MockDb::new()),
        Arc::new(FakeMon::healthy()),
    );
    wire::docs::wire(&mut b, &deps());
    let state = b.build(Mode::Test).unwrap();
    let p = &state.ports;

    let render = p.render.clone().expect("Render is wired");
    let mut t = Template::new(TemplateId::new(1), DocKind::Do, 1);
    t.body_typst = Some("#rect(width: 1cm, height: 1cm)".into());
    let pdf = render.render(DocKind::Do, "{}", &t).unwrap();
    assert!(pdf.starts_with(b"%PDF"), "TypstRenderer renders a PDF");

    let templates = p.template_store.clone().expect("TemplateStore is wired");
    let err = templates.active(DocKind::Do, None, None).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound, "empty TemplateRepo");

    assert!(p.doc_store.is_none(), "DocStore: no PgDb handle");
    assert!(p.series.is_none(), "Series: no PgDb handle");
    assert!(p.do_service.is_none(), "DoService: no PgDb handle");
    assert!(
        p.vault_delivery.is_none(),
        "VaultDelivery: no MailTransport"
    );
    assert!(
        p.delivery_service.is_none(),
        "DeliveryService: no PgDb handle"
    );
    assert!(p.settings.is_none() && p.trade_service.is_none() && p.read.is_none());
}

/// `wire_all` at startup runs `wire/docs.rs`: the started app holds the real Render and
/// TemplateStore.
#[tokio::test]
async fn wire_docs_in_wire_all() {
    let app = spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |_, _| {},
    ))
    .await;
    assert!(app.state.ports.render.is_some());
    assert!(app.state.ports.template_store.is_some());
    assert!(app.state.ports.do_service.is_none());
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

/// One HTTP response: status, head (status line and headers) and raw body.
struct Res {
    status: u16,
    head: String,
    body: Vec<u8>,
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

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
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
    let split = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or(buf.len());
    let head = String::from_utf8_lossy(&buf[..split]).into_owned();
    let body = buf.get(split + 4..).unwrap_or_default().to_vec();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    Res { status, head, body }
}

/// Write headers every unit-row POST carries (core-v1.yaml parameters); no `If-Match`.
fn write_headers(key: &str) -> Vec<(&str, &str)> {
    vec![
        ("Idempotency-Key", key),
        ("X-Source", "ui"),
        ("X-Actor", "ui"),
    ]
}

/// The `contracts/sql` files the U2.06 routes read and write.
const SQL: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0004_docs_vaults_templates.sql",
    "0010_event_ledger.sql",
    "0011_msg_claim.sql",
    "0012_outbox.sql",
    "0013_setting_metric.sql",
    "0201_do_number.sql",
];

/// Seeded vault (sql/0004 inserts two; id 1 is active).
const VAULT: i64 = 1;

/// The app on a fresh test schema through the real `PgConnector`, with the registry's wiring and
/// the api mocks; `None` without a test database.
async fn db_app(name: &str) -> Option<(TestApp, TestDb)> {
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
        wire_extra: Some(Box::new(api_mocks)),
    };
    Some((spawn_app(st).await, db))
}

/// Issuer with a DO series whose next number is `next_no` (sql/0004 `issuer`, `series`).
async fn seed_series(db: &TestDb, next_no: i32) {
    let mut c = db.connect().await;
    sqlx::query(
        "WITH i AS (INSERT INTO issuer (legal_co, gstin, fy_series) \
         VALUES ('Issuer', '24AAAAA0000A1Z5', 'GST/26-27') RETURNING id) \
         INSERT INTO series (issuer_id, kind, fy, next_no) SELECT id, 'DO', '26-27', $1 FROM i",
    )
    .bind(next_no)
    .execute(&mut c)
    .await
    .unwrap();
}

/// One sell trade `n` on `day`; with `allocate`, one COMMITTED allocation dated `day`.
/// Returns `(trade_id, allocation_id)`; the allocation id is 0 without `allocate`.
async fn seed_trade(db: &TestDb, n: i32, day: &str, allocate: bool) -> (i64, i64) {
    let mut c = db.connect().await;
    let trade: i64 = sqlx::query_scalar(
        "WITH le AS (INSERT INTO legal_entity (name, gstin) \
         VALUES ('Client ' || $1, '24BBBBB0000B1Z5') RETURNING id), \
         p AS (INSERT INTO party (code, display_name, legal_entity_id) \
         SELECT 'C' || $1, 'Client ' || $1, id FROM le RETURNING id) \
         INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         tax_profile, price_state, serial, ref, source, trade_day) \
         SELECT 'sell', 'DELIVERY', 'OUTRIGHT', p.id, (SELECT min(id) FROM commodity), 1000, \
         '{}', 'OPEN_PRICED', $1, 'T-' || $1, 'ui', $2::date FROM p RETURNING id",
    )
    .bind(n)
    .bind(day)
    .fetch_one(&mut c)
    .await
    .unwrap();
    if !allocate {
        return (trade, 0);
    }
    let alloc: i64 = sqlx::query_scalar(
        "WITH r AS (INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id), \
         b AS (INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id) \
         SELECT (SELECT commodity_id FROM trade WHERE id = $1), 'L-' || $1, 1, 1000, r.id \
         FROM r RETURNING id) \
         INSERT INTO allocation (bar_id, trade_id, state, delivery_date) \
         SELECT b.id, $1, 'COMMITTED', $2::date FROM b RETURNING id",
    )
    .bind(trade)
    .bind(day)
    .fetch_one(&mut c)
    .await
    .unwrap();
    (trade, alloc)
}

async fn scalar_text(db: &TestDb, sql: &'static str, id: i64) -> Option<String> {
    let mut c = db.connect().await;
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(&mut c)
        .await
        .unwrap()
}

async fn count(db: &TestDb, sql: &'static str) -> i64 {
    let mut c = db.connect().await;
    sqlx::query_scalar(sql).fetch_one(&mut c).await.unwrap()
}

/// Lowercase hex sha256 of `bytes`, computed by Postgres.
async fn sha256_hex(db: &TestDb, bytes: &[u8]) -> String {
    let mut c = db.connect().await;
    let hex: String = sqlx::query_scalar("SELECT encode(sha256($1), 'hex')")
        .bind(bytes)
        .fetch_one(&mut c)
        .await
        .unwrap();
    c.close().await.unwrap();
    hex
}

/// `POST /v1/dos` for `trades` at the seeded vault; returns the response.
async fn create_do(addr: SocketAddr, key: &str, trades: &[i64]) -> Res {
    let body = json!({ "trade_ids": trades, "vault_id": VAULT }).to_string();
    send(addr, "POST", "/v1/dos", &write_headers(key), &body).await
}

/// `(id, version)` of a 201/200 DO body.
fn doc_ref(res: &Res) -> (i64, i64) {
    let v = res.json();
    let id = v.get("id").and_then(Value::as_i64);
    let ver = v.get("version").and_then(Value::as_i64);
    (id.unwrap_or(0), ver.unwrap_or(0))
}

async fn approve(addr: SocketAddr, key: &str, id: i64) -> Res {
    let path = format!("/v1/dos/{id}/approve");
    send(addr, "POST", &path, &write_headers(key), "{}").await
}

async fn file(addr: SocketAddr, id: i64, ver: i64) -> Res {
    send(addr, "GET", &format!("/v1/docs/{id}/v/{ver}/file"), &[], "").await
}

async fn deliver(addr: SocketAddr, key: &str, allocs: &[i64], date: &str) -> Res {
    let body = json!({ "allocations": allocs, "delivery_date": date }).to_string();
    send(addr, "POST", "/v1/deliveries", &write_headers(key), &body).await
}

/// Every U2.06 route returns its contract status with real impls, and the error map holds.
/// 1006 (missing) and 2001 (stale) apply only to `If-Match` routes; no U2.06 route declares
/// `If-Match` (do.yaml, docs.yaml, delivery.yaml), so the check here is that a `POST /v1/dos`
/// without it is not 428 / 1006. The stale-write analogue for this unit is 2007.
#[tokio::test]
#[ignore = "runs on FakeConnector (MockDb, no PgDb handle) and U2.00q wires DoService/DeliveryService only from Deps.pg; VaultDelivery stays unset (no MailTransport, evidence/CR-071/defects.md D1); see evidence/U2.00q/remaining.md"]
async fn wire_docs() {
    let Some((app, db)) = db_app("wire_docs").await else {
        println!("SKIP db: no test database");
        return;
    };
    let addr = app.addr;
    seed_series(&db, 1).await;
    let (trade, alloc) = seed_trade(&db, 1, "2027-01-15", true).await;

    let res = create_do(addr, "do-1", &[trade]).await;
    assert_eq!(res.status, 201, "POST /v1/dos: {}", res.text());
    assert_ne!(
        (res.status, res.code_num()),
        (428, Some(1006)),
        "no If-Match on POST /v1/dos"
    );
    assert!(res.header("etag").is_some(), "201 carries ETag");
    let (id, ver) = doc_ref(&res);

    let res = approve(addr, "ap-1", id).await;
    assert_eq!(res.status, 200, "approve: {}", res.text());

    let res = file(addr, id, ver).await;
    assert_eq!(res.status, 200, "file: {}", res.text());
    let sha = sha256_hex(&db, &res.body).await;
    assert_eq!(
        res.header("etag").map(|e| e.trim_matches('"').to_string()),
        Some(sha)
    );

    let res = deliver(addr, "dl-1", &[alloc], "2027-01-15").await;
    assert_eq!(res.status, 200, "POST /v1/deliveries: {}", res.text());

    // 2006: a trade with no allocation fails the M16 checks.
    let (bare, _) = seed_trade(&db, 2, "2027-01-15", false).await;
    let res = create_do(addr, "do-2", &[bare]).await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(2006)),
        "{}",
        res.text()
    );

    // 2007: the series hands out a number an existing doc already holds.
    let mut c = db.connect().await;
    sqlx::query("UPDATE series SET next_no = next_no - 1 WHERE kind = 'DO'")
        .execute(&mut c)
        .await
        .unwrap();
    let (other, _) = seed_trade(&db, 3, "2027-01-15", true).await;
    let res = create_do(addr, "do-3", &[other]).await;
    assert_eq!(
        (res.status, res.code_num()),
        (409, Some(2007)),
        "{}",
        res.text()
    );

    // 1003: unknown doc id, unknown version.
    let res = file(addr, 999_999, 1).await;
    assert_eq!(
        (res.status, res.code_num()),
        (404, Some(1003)),
        "{}",
        res.text()
    );
    let res = file(addr, id, 99).await;
    assert_eq!(
        (res.status, res.code_num()),
        (404, Some(1003)),
        "{}",
        res.text()
    );

    // 1004: a body over the 512 KB edge cap.
    let big = format!(
        r#"{{"trade_ids":[{trade}],"vault_id":{VAULT},"pad":"{}"}}"#,
        "x".repeat(600 * 1024)
    );
    let res = send(addr, "POST", "/v1/dos", &write_headers("do-big"), &big).await;
    assert_eq!(
        (res.status, res.code_num()),
        (413, Some(1004)),
        "{}",
        res.text()
    );

    app.stop();
    db.drop_schema().await;
}

/// AT-FR-25-a: a DO for a trade that fails the M16 checks is 422 / 2006 and writes no `doc` row.
#[tokio::test]
#[ignore = "runs on FakeConnector (MockDb, no PgDb handle) and U2.00q wires DoService only from Deps.pg; see evidence/U2.00q/remaining.md"]
async fn AT_FR_25_a() {
    let Some((app, db)) = db_app("at_fr_25_a").await else {
        println!("SKIP db: no test database");
        return;
    };
    seed_series(&db, 1).await;
    let (bare, _) = seed_trade(&db, 1, "2027-01-15", false).await;
    let res = create_do(app.addr, "do-1", &[bare]).await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(2006)),
        "{}",
        res.text()
    );
    assert_eq!(
        count(&db, "SELECT count(*) FROM doc").await,
        0,
        "no doc row"
    );
    app.stop();
    db.drop_schema().await;
}

/// AT-FR-26-a: editing an issued DO gives version N+1; vN is SUPERSEDED and its file is unchanged.
#[tokio::test]
#[ignore = "runs on FakeConnector (MockDb, no PgDb handle) and U2.00q wires DoService only from Deps.pg; see evidence/U2.00q/remaining.md"]
async fn AT_FR_26_a() {
    let Some((app, db)) = db_app("at_fr_26_a").await else {
        println!("SKIP db: no test database");
        return;
    };
    let addr = app.addr;
    seed_series(&db, 1).await;
    let (trade, _) = seed_trade(&db, 1, "2027-01-15", true).await;
    let res = create_do(addr, "do-1", &[trade]).await;
    assert_eq!(res.status, 201, "{}", res.text());
    let (id, n) = doc_ref(&res);
    assert_eq!(approve(addr, "ap-1", id).await.status, 200);
    let before = file(addr, id, n).await;
    assert_eq!(before.status, 200, "{}", before.text());

    // The edit: the same trades and vault again under a new key after approve.
    let res = create_do(addr, "do-2", &[trade]).await;
    assert!(matches!(res.status, 200 | 201), "edit: {}", res.text());
    let (edited, next) = doc_ref(&res);
    assert_eq!((edited, next), (id, n + 1), "version N+1");

    let mut c = db.connect().await;
    let state: String =
        sqlx::query_scalar("SELECT state FROM doc_version WHERE doc_id = $1 AND ver = $2")
            .bind(id)
            .bind(i32::try_from(n).unwrap())
            .fetch_one(&mut c)
            .await
            .unwrap();
    assert_eq!(state, "SUPERSEDED");
    let after = file(addr, id, n).await;
    assert_eq!(after.status, 200);
    assert_eq!(
        after.header("etag"),
        before.header("etag"),
        "vN ETag unchanged"
    );
    assert_eq!(after.body, before.body, "vN bytes unchanged");
    app.stop();
    db.drop_schema().await;
}

/// AT-FR-79-a: a handover on a date other than the DO date sets `allocation.delivery_date` to the
/// handover date.
#[tokio::test]
#[ignore = "runs on FakeConnector (MockDb, no PgDb handle) and U2.00q wires DoService/DeliveryService only from Deps.pg; see evidence/U2.00q/remaining.md"]
async fn AT_FR_79_a() {
    let Some((app, db)) = db_app("at_fr_79_a").await else {
        println!("SKIP db: no test database");
        return;
    };
    let addr = app.addr;
    seed_series(&db, 1).await;
    let (trade, alloc) = seed_trade(&db, 1, "2027-01-15", true).await;
    let res = create_do(addr, "do-1", &[trade]).await;
    assert_eq!(res.status, 201, "{}", res.text());
    let res = deliver(addr, "dl-1", &[alloc], "2027-01-18").await;
    assert_eq!(res.status, 200, "{}", res.text());
    let date = scalar_text(
        &db,
        "SELECT delivery_date::text FROM allocation WHERE id = $1",
        alloc,
    )
    .await;
    assert_eq!(
        date.as_deref(),
        Some("2027-01-18"),
        "handover date, not DO date"
    );
    app.stop();
    db.drop_schema().await;
}

/// AT-FR-99-a: DO 77 edited twice is 77-R1 then 77-R2; 77 is never issued to another DO.
#[tokio::test]
#[ignore = "runs on FakeConnector (MockDb, no PgDb handle) and U2.00q wires DoService only from Deps.pg; see evidence/U2.00q/remaining.md"]
async fn AT_FR_99_a() {
    let Some((app, db)) = db_app("at_fr_99_a").await else {
        println!("SKIP db: no test database");
        return;
    };
    let addr = app.addr;
    let number = "SELECT number FROM doc WHERE id = $1";
    seed_series(&db, 77).await;
    let (trade, _) = seed_trade(&db, 1, "2027-01-15", true).await;
    let res = create_do(addr, "do-1", &[trade]).await;
    assert_eq!(res.status, 201, "{}", res.text());
    let (id, _) = doc_ref(&res);
    assert_eq!(approve(addr, "ap-1", id).await.status, 200);
    assert_eq!(scalar_text(&db, number, id).await.as_deref(), Some("77"));

    for (key, want) in [("ed-1", "77-R1"), ("ed-2", "77-R2")] {
        let res = create_do(addr, key, &[trade]).await;
        assert!(matches!(res.status, 200 | 201), "edit: {}", res.text());
        assert_eq!(approve(addr, &format!("ap-{key}"), id).await.status, 200);
        assert_eq!(scalar_text(&db, number, id).await.as_deref(), Some(want));
    }

    let (other, _) = seed_trade(&db, 2, "2027-01-15", true).await;
    let res = create_do(addr, "do-2", &[other]).await;
    assert_eq!(res.status, 201, "{}", res.text());
    let (id2, _) = doc_ref(&res);
    assert_eq!(approve(addr, "ap-2", id2).await.status, 200);
    assert_ne!(scalar_text(&db, number, id2).await.as_deref(), Some("77"));
    assert_eq!(
        count(&db, "SELECT count(*) FROM doc WHERE number = '77'").await,
        0,
        "77 is not reused"
    );
    app.stop();
    db.drop_schema().await;
}

/// AT-FR-100-a: with the default DO-number format, a DO linked to invoice GST/26-27/77 is
/// numbered 77; after the DO-number format in Settings changes, a new DO follows the new format.
#[tokio::test]
#[ignore = "needs M04 DO-number Settings key"]
async fn AT_FR_100_a() {
    let Some((app, db)) = db_app("at_fr_100_a").await else {
        println!("SKIP db: no test database");
        return;
    };
    seed_series(&db, 77).await;
    let (trade, _) = seed_trade(&db, 1, "2027-01-15", true).await;
    let res = create_do(app.addr, "do-1", &[trade]).await;
    assert_eq!(res.status, 201, "{}", res.text());
    let (id, _) = doc_ref(&res);
    assert_eq!(approve(app.addr, "ap-1", id).await.status, 200);
    let number = scalar_text(&db, "SELECT number FROM doc WHERE id = $1", id).await;
    assert_eq!(
        number.as_deref(),
        Some("77"),
        "default format for GST/26-27/77"
    );
    app.stop();
    db.drop_schema().await;
    // The Settings change half needs the M04 key name that U1.35 reads; none exists on this base
    // (contracts/schemas/settings.schema.json), and this unit does not invent one.
    panic!("needs M04 DO-number Settings key (evidence/U2.06/defects.md row 4)");
}

/// One happy path: create a DO, approve it, download its file, record the delivery.
#[tokio::test]
#[ignore = "runs on FakeConnector (MockDb, no PgDb handle) and U2.00q wires DoService/DeliveryService only from Deps.pg; VaultDelivery stays unset (no MailTransport, evidence/CR-071/defects.md D1); see evidence/U2.00q/remaining.md"]
async fn wire_docs_do_delivery_smoke() {
    let Some((app, db)) = db_app("smoke").await else {
        println!("SKIP db: no test database");
        return;
    };
    let addr = app.addr;
    seed_series(&db, 1).await;
    let (trade, alloc) = seed_trade(&db, 1, "2027-01-15", true).await;
    let res = create_do(addr, "do-1", &[trade]).await;
    assert_eq!(res.status, 201, "create: {}", res.text());
    let (id, ver) = doc_ref(&res);
    assert_eq!(approve(addr, "ap-1", id).await.status, 200, "approve");
    assert_eq!(file(addr, id, ver).await.status, 200, "file");
    assert_eq!(
        deliver(addr, "dl-1", &[alloc], "2027-01-15").await.status,
        200,
        "deliver"
    );
    app.stop();
    db.drop_schema().await;
}
