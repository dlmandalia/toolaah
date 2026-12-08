//! U2.06 `wire/docs.rs`: DoService (M16), DocStore + Series (M14), Render (M15), VaultDelivery +
//! TemplateStore (M17) and DeliveryService (M18) wired into the state, and the unit-row routes
//! `/v1/dos*`, `/v1/docs/{id}/v/{n}/file`, `/v1/deliveries` (04-lld/02-w2-wiring §1-2). Error map per
//! 04-lld/00-contracts-api §4: 2006 -> 422, 2007 -> 409, 1003 -> 404, 1004 -> 413.
//!
//! The route tests boot as `e2e_boot_flow` does (`common::pg_app` via `db_app`): the real
//! `PgConnector` on a fresh schema with every `contracts/sql` file (`common::full_db`), so
//! `DocStore`, `Series`, `DoService` and `DeliveryService` are the Postgres impls. Preconditions no
//! wired route creates (legal entity, parties, buy and sell trades, issuer, vault, the sell trade's
//! CURRENT invoice with its `invoice_bar` rows) are inserted by SQL; bars and allocations come from
//! `POST /v1/receipts` and `POST /v1/allotments/run`. `POST /v1/dos` presents the authority letter
//! and a matching collector (ADR-026, CR-086). The DO number comes from the linked invoice number
//! under the `{inv_no}` default format. Without `TOOLAAH_TEST_DB_URL` they print `SKIP db`.
//!
//! Still ignored: `wire_docs` and `wire_docs_do_delivery_smoke` need `VaultDelivery` (no
//! `MailTransport`, evidence/CR-071/defects.md D1; #616 follow-up); `AT_FR_100_a` needs the M04
//! DO-number Settings key (evidence/U2.06/defects.md row 4); `AT_FR_26_a` and `AT_FR_99_a` need a
//! route that edits an issued DO (evidence/CR-110/defects.md 3).
#![allow(non_snake_case)]
#![cfg_attr(not(feature = "postgres"), allow(dead_code, unused_imports))]

mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use common::*;
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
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

/// The run day: `common::START` (2027-01-15 03:00 UTC) is 2027-01-15 in IST.
const DAY: &str = "2027-01-15";

async fn id(c: &mut PgConnection, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_one(c)
        .await
        .unwrap()
}

/// Rows every test needs, inserted by SQL as `e2e_boot_flow` does: no wired route creates them.
struct Base {
    legal_entity: i64,
    issuer: i64,
    vault: i64,
    /// The supplier's silver buy trade every bar is received on.
    buy: i64,
}

/// The app booted by `common::pg_app` on a fresh `full_db` schema, after the `Base` rows (the
/// issuer id goes into the settings); `None` (and `SKIP db`) without a test database.
async fn db_app(name: &str) -> Option<(TestApp, TestDb, Base)> {
    let db = full_db(name).await?;
    let mut c = db.connect().await;
    let legal_entity = id(
        &mut c,
        "INSERT INTO legal_entity (name, gstin) VALUES ('Docs Pvt Ltd', '24AAAAA0000A1Z5') RETURNING id",
    )
    .await;
    let supplier = id(
        &mut c,
        &format!(
            "INSERT INTO party (code, display_name, legal_entity_id) \
             VALUES ('MOHAN', 'Mohan Bullion', {legal_entity}) RETURNING id"
        ),
    )
    .await;
    let buy = id(&mut c, &trade_sql("buy", supplier, 1, 3_000_000)).await;
    let issuer = id(
        &mut c,
        "INSERT INTO issuer (legal_co, gstin, fy_series) \
         VALUES ('Docs Pvt Ltd', '24AAAAA0000A1Z5', '26-27') RETURNING id",
    )
    .await;
    let vault = id(
        &mut c,
        "INSERT INTO vault (name, delivery_method) VALUES ('Docs vault', 'manual') RETURNING id",
    )
    .await;
    let app = pg_app(&db, issuer).await;
    let base = Base {
        legal_entity,
        issuer,
        vault,
        buy,
    };
    Some((app, db, base))
}

/// A silver trade of `qty` e4 kg promised on the run day, as `e2e_boot_flow` inserts it.
fn trade_sql(side: &str, party: i64, serial: i32, qty: i64) -> String {
    format!(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         qty_packages, tax_profile, promised_date, price_state, serial, ref, void, source, \
         trade_day) VALUES ('{side}', 'NORMAL', 'OUTRIGHT', {party}, \
         (SELECT id FROM commodity WHERE code = 'silver'), {qty}, 1, '{{}}'::jsonb, '{DAY}'::date, \
         'OPEN_PRICED', {serial}, 'T-{side}-{serial}', false, 'ui', '2027-01-14'::date) RETURNING id"
    )
}

/// Client `n` with one 30 kg sell trade. With `invoice`, a 30.0100 kg bar is received on the buy
/// trade and allotted to it (`POST /v1/receipts`, `POST /v1/allotments/run`; 30.0100 kg because a
/// zero-excess allotment is refused, evidence/U2.00q/defects.md row 6), and the trade gets a
/// CURRENT invoice numbered `invoice` with the bar's `invoice_bar` row, seeded as
/// `e2e_boot_flow` does (no wired route writes an invoice). Returns `(trade_id, allocation_id)`;
/// the allocation id is 0 without `invoice`.
async fn seed_trade(
    addr: SocketAddr,
    db: &TestDb,
    base: &Base,
    n: i32,
    invoice: Option<&str>,
) -> (i64, i64) {
    let mut c = db.connect().await;
    let party = id(
        &mut c,
        &format!(
            "INSERT INTO party (code, display_name, legal_entity_id) \
             VALUES ('C{n}', 'Client {n}', {}) RETURNING id",
            base.legal_entity
        ),
    )
    .await;
    let trade = id(&mut c, &trade_sql("sell", party, 100 + n, 300_000)).await;
    let Some(invoice) = invoice else {
        return (trade, 0);
    };
    let body = format!(
        r#"{{"trade_id":{},"bars":[{{"bar_no":"WD-{n}","weight":{{"value":"300100","unit_code":"kg"}},"brand":"MMTC","declared_weight":{{"value":"300100","unit_code":"kg"}}}}]}}"#,
        base.buy
    );
    let res = send(
        addr,
        "POST",
        "/v1/receipts",
        &write_headers(&format!("rc-{n}")),
        &body,
    )
    .await;
    assert_eq!(res.status, 200, "precondition receipt: {}", res.text());
    let body = format!(r#"{{"date":"{DAY}","party":{party},"peti":1}}"#);
    let key = format!("run-{n}");
    let res = send(
        addr,
        "POST",
        "/v1/allotments/run",
        &write_headers(&key),
        &body,
    )
    .await;
    assert_eq!(res.status, 200, "precondition allotment: {}", res.text());
    let alloc = id(
        &mut c,
        &format!("SELECT id FROM allocation WHERE trade_id = {trade}"),
    )
    .await;
    let inv: i64 = sqlx::query_scalar(
        "INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current, party_id, \
         booking_id, payload) VALUES ($1, $2, '2026-27', 'RECEIVED', false, $3, $4, \
         '{\"net_paise\":0}'::jsonb) RETURNING id",
    )
    .bind(base.issuer)
    .bind(invoice)
    .bind(party)
    .bind(trade)
    .fetch_one(&mut c)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO invoice_bar (invoice_id, bar_no, weight_e4) \
         SELECT $1, b.bar_no, b.weight FROM allocation a JOIN bar b ON b.id = a.bar_id \
         WHERE a.trade_id = $2",
    )
    .bind(inv)
    .bind(trade)
    .execute(&mut c)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE invoice SET status = 'CURRENT', is_current = true, chain_root_id = id, \
         issued_at = clock_timestamp(), version = version + 1 WHERE id = $1",
    )
    .bind(inv)
    .execute(&mut c)
    .await
    .unwrap();
    (trade, alloc)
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

/// `POST /v1/dos` for `trades` at `vault`, presenting the authority letter and the collector whose
/// name and last 4 match it (ADR-026, CR-086); returns the response.
async fn create_do(addr: SocketAddr, key: &str, vault: i64, trades: &[i64]) -> Res {
    let body = json!({
        "trade_ids": trades,
        "vault_id": vault,
        "collector": { "name": "Ramesh Patel", "aadhaar_last4": "4321" },
        "authority_letter": {
            "collector_name": "Ramesh Patel",
            "aadhaar_last4": "4321",
            "letter_ref": "WD-AL-1"
        }
    })
    .to_string();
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

/// Stops the app and drops its schema.
async fn finish(app: TestApp, db: TestDb) {
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}

/// Every U2.06 route returns its contract status with real impls, and the error map holds.
/// 1006 (missing) and 2001 (stale) apply only to `If-Match` routes; no U2.06 route declares
/// `If-Match` (do.yaml, docs.yaml, delivery.yaml), so the check here is that a `POST /v1/dos`
/// without it is not 428 / 1006. The stale-write analogue for this unit is 2007.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs VaultDelivery wired (#616 follow-up)"]
async fn wire_docs() {
    let Some((app, db, base)) = db_app("wire_docs").await else {
        return;
    };
    let addr = app.addr;
    let (trade, alloc) = seed_trade(addr, &db, &base, 1, Some("GST/26-27/1")).await;

    let res = create_do(addr, "do-1", base.vault, &[trade]).await;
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

    let res = deliver(addr, "dl-1", &[alloc], DAY).await;
    assert_eq!(res.status, 200, "POST /v1/deliveries: {}", res.text());

    // 2006: a trade with no allocation fails the M16 checks.
    let (bare, _) = seed_trade(addr, &db, &base, 2, None).await;
    let res = create_do(addr, "do-2", base.vault, &[bare]).await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(2006)),
        "{}",
        res.text()
    );

    // 2007: the linked invoice gives a number an existing doc already holds (`{inv_no}` of
    // OTH/26-27/1 is 1, as for GST/26-27/1 above).
    let (other, _) = seed_trade(addr, &db, &base, 3, Some("OTH/26-27/1")).await;
    let res = create_do(addr, "do-3", base.vault, &[other]).await;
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
        r#"{{"trade_ids":[{trade}],"vault_id":{},"pad":"{}"}}"#,
        base.vault,
        "x".repeat(600 * 1024)
    );
    let res = send(addr, "POST", "/v1/dos", &write_headers("do-big"), &big).await;
    assert_eq!(
        (res.status, res.code_num()),
        (413, Some(1004)),
        "{}",
        res.text()
    );

    finish(app, db).await;
}

/// AT-FR-25-a: a DO for a trade that fails the M16 checks is 422 / 2006 and writes no `doc` row.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn AT_FR_25_a() {
    let Some((app, db, base)) = db_app("at_fr_25_a").await else {
        return;
    };
    let (bare, _) = seed_trade(app.addr, &db, &base, 1, None).await;
    let res = create_do(app.addr, "do-1", base.vault, &[bare]).await;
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
    finish(app, db).await;
}

/// AT-FR-26-a: editing an issued DO gives version N+1; vN is SUPERSEDED and its file is unchanged.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "409/2007 do_invoice_conflict on the DO edit: POST /v1/dos always packs a new DO and no route reaches DoIssuer::reissue; evidence/CR-110/defects.md 3"]
async fn AT_FR_26_a() {
    let Some((app, db, base)) = db_app("at_fr_26_a").await else {
        return;
    };
    let addr = app.addr;
    let (trade, _) = seed_trade(addr, &db, &base, 1, Some("GST/26-27/1")).await;
    let res = create_do(addr, "do-1", base.vault, &[trade]).await;
    assert_eq!(res.status, 201, "{}", res.text());
    let (id, n) = doc_ref(&res);
    assert_eq!(approve(addr, "ap-1", id).await.status, 200);
    let before = file(addr, id, n).await;
    assert_eq!(before.status, 200, "{}", before.text());

    // The edit: the same trades and vault again under a new key after approve.
    let res = create_do(addr, "do-2", base.vault, &[trade]).await;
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
    drop(c);
    finish(app, db).await;
}

/// AT-FR-79-a: a handover on a date other than the DO date sets `allocation.delivery_date` to the
/// handover date.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn AT_FR_79_a() {
    let Some((app, db, base)) = db_app("at_fr_79_a").await else {
        return;
    };
    let addr = app.addr;
    let (trade, alloc) = seed_trade(addr, &db, &base, 1, Some("GST/26-27/1")).await;
    let res = create_do(addr, "do-1", base.vault, &[trade]).await;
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
    finish(app, db).await;
}

/// AT-FR-99-a: DO 77 edited twice is 77-R1 then 77-R2; 77 is never issued to another DO.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "409/2007 do_invoice_conflict on the DO edit: POST /v1/dos always packs a new DO and no route reaches DoIssuer::reissue; evidence/CR-110/defects.md 3"]
async fn AT_FR_99_a() {
    let Some((app, db, base)) = db_app("at_fr_99_a").await else {
        return;
    };
    let addr = app.addr;
    let number = "SELECT number FROM doc WHERE id = $1";
    // DO 77 comes from the linked invoice GST/26-27/77 under the `{inv_no}` default format.
    let (trade, _) = seed_trade(addr, &db, &base, 1, Some("GST/26-27/77")).await;
    let res = create_do(addr, "do-1", base.vault, &[trade]).await;
    assert_eq!(res.status, 201, "{}", res.text());
    let (id, _) = doc_ref(&res);
    assert_eq!(approve(addr, "ap-1", id).await.status, 200);
    assert_eq!(scalar_text(&db, number, id).await.as_deref(), Some("77"));

    for (key, want) in [("ed-1", "77-R1"), ("ed-2", "77-R2")] {
        let res = create_do(addr, key, base.vault, &[trade]).await;
        assert!(matches!(res.status, 200 | 201), "edit: {}", res.text());
        assert_eq!(approve(addr, &format!("ap-{key}"), id).await.status, 200);
        assert_eq!(scalar_text(&db, number, id).await.as_deref(), Some(want));
    }

    let (other, _) = seed_trade(addr, &db, &base, 2, Some("GST/26-27/78")).await;
    let res = create_do(addr, "do-2", base.vault, &[other]).await;
    assert_eq!(res.status, 201, "{}", res.text());
    let (id2, _) = doc_ref(&res);
    assert_eq!(approve(addr, "ap-2", id2).await.status, 200);
    assert_ne!(scalar_text(&db, number, id2).await.as_deref(), Some("77"));
    assert_eq!(
        count(&db, "SELECT count(*) FROM doc WHERE number = '77'").await,
        0,
        "77 is not reused"
    );
    finish(app, db).await;
}

/// AT-FR-100-a: with the default DO-number format, a DO linked to invoice GST/26-27/77 is
/// numbered 77; after the DO-number format in Settings changes, a new DO follows the new format.
#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "needs M04 DO-number Settings key"]
async fn AT_FR_100_a() {
    let Some((app, db, base)) = db_app("at_fr_100_a").await else {
        println!("SKIP db: no test database");
        return;
    };
    seed_series(&db, 77).await;
    let (trade, _) = seed_trade(app.addr, &db, &base, 1, Some("GST/26-27/77")).await;
    let res = create_do(app.addr, "do-1", base.vault, &[trade]).await;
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
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs VaultDelivery wired (#616 follow-up)"]
async fn wire_docs_do_delivery_smoke() {
    let Some((app, db, base)) = db_app("smoke").await else {
        return;
    };
    let addr = app.addr;
    let (trade, alloc) = seed_trade(addr, &db, &base, 1, Some("GST/26-27/1")).await;
    let res = create_do(addr, "do-1", base.vault, &[trade]).await;
    assert_eq!(res.status, 201, "create: {}", res.text());
    let (id, ver) = doc_ref(&res);
    assert_eq!(approve(addr, "ap-1", id).await.status, 200, "approve");
    assert_eq!(file(addr, id, ver).await.status, 200, "file");
    assert_eq!(
        deliver(addr, "dl-1", &[alloc], DAY).await.status,
        200,
        "deliver"
    );
    finish(app, db).await;
}
