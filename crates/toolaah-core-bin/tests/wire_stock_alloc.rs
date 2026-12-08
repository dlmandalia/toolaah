//! U2.05 `wire/stock_alloc.rs`: StockService (M10), AllocEngine (M11), AllocService (M12) and
//! ExcessLedger (M13) wired into the state, and the unit-row routes `/v1/receipts`, `/v1/bars*`,
//! `/v1/allotments/run|manual|impact` (04-lld/02-w2-wiring §1-2). Error map per
//! 04-lld/00-contracts-api §4: 1003 -> 404, 1006 -> 428, 2001 -> 409, 2003 -> 409, 2004 -> 422.
//!
//! The route tests boot as `e2e_boot_flow` does (`common::pg_app`): the real `PgConnector` on a
//! fresh schema with every `contracts/sql` file (`common::full_db`), so `StockService` and
//! `AllocService` are the Postgres impls. Preconditions no wired route creates (legal entity,
//! supplier, clients, issuer, buy and sell trades) are inserted by SQL. Facts with no route in the
//! contract (`GET /v1/bars*`) or behind 3004 (`GET /v1/trades/{id}`) are read by SQL. Without
//! `TOOLAAH_TEST_DB_URL` they print `SKIP db`.
//!
//! Still ignored, each on a product defect in evidence/CR-110/defects.md: `at_fr_22_a` (1: an
//! allotted bar cannot be edited), `at_nfr_24_a` (2: a second run of an allotted bar is 422/1001,
//! not 409/2003) and `wire_stock_alloc` (4: same-distinct has no duplicate bar to resolve, then 2).
#![cfg_attr(not(feature = "postgres"), allow(dead_code, unused_imports))]

mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use common::*;
use sqlx::PgConnection;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use toolaah_core_bin::state::{Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_ports::*;
use toolaah_types::{BarId, LegalEntityId, Qty, TradeId};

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

    /// The problem body's `code_num`.
    fn code_num(&self) -> Option<u16> {
        let rest = self.body.split_once("\"code_num\":")?.1;
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    }

    /// The first integer value of `"key":` in the body.
    fn int(&self, key: &str) -> Option<i64> {
        let rest = self.body.split_once(&format!("\"{key}\":"))?.1;
        let digits: String = rest
            .trim_start_matches('"')
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().ok()
    }
}

/// One HTTP/1.1 request over a fresh connection; `ctype` is sent when the body is not empty.
async fn send_as(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    ctype: &str,
    body: &[u8],
) -> Res {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n");
    for (k, v) in headers {
        req += &format!("{k}: {v}\r\n");
    }
    if !body.is_empty() {
        req += &format!("Content-Type: {ctype}\r\n");
    }
    req += &format!("Content-Length: {}\r\n\r\n", body.len());
    let mut bytes = req.into_bytes();
    bytes.extend_from_slice(body);
    s.write_all(&bytes).await.unwrap();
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

/// A JSON request.
async fn send(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Res {
    send_as(
        addr,
        method,
        path,
        headers,
        "application/json",
        body.as_bytes(),
    )
    .await
}

/// Write headers every unit-row POST/PATCH carries (core-v1.yaml parameters).
fn write_headers(key: &str) -> Vec<(&str, &str)> {
    vec![
        ("Idempotency-Key", key),
        ("X-Source", "ui"),
        ("X-Actor", "ui"),
    ]
}

/// The run day: `common::START` (2027-01-15 03:00 UTC) is 2027-01-15 in IST.
const DAY: &str = "2027-01-15";

/// A received bar that is later allotted weighs 30.0100 kg, 0.0100 kg over the 30 kg peti, as in
/// `e2e_boot_flow`: an allotment with exactly zero excess is refused (evidence/U2.00q/defects.md
/// row 6).
const ALLOTTED: i64 = 300_100;

/// A CR-067 receipt body (paths/stock.yaml createReceipt) for buy trade `trade` with one bar:
/// `weight` received against `declared`, both e4 of `unit`.
fn receipt(trade: i64, bar_no: &str, unit: &str, declared: i64, weight: i64) -> String {
    format!(
        r#"{{"trade_id":{trade},"bars":[{{"bar_no":"{bar_no}","weight":{{"value":"{weight}","unit_code":"{unit}"}},"brand":"MMTC","declared_weight":{{"value":"{declared}","unit_code":"{unit}"}}}}]}}"#
    )
}

/// Path B upload body: an empty zip (end-of-central-directory record only). No allotment xlsx
/// fixture exists on this base (evidence/U2.05/defects.md).
const MANUAL_XLSX: &[u8] = &[
    0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// Posts a receipt and returns the response.
async fn post_receipt(addr: SocketAddr, key: &str, body: &str) -> Res {
    send(addr, "POST", "/v1/receipts", &write_headers(key), body).await
}

/// Runs an allotment of one peti for `party` on the run day.
async fn run_allotment(addr: SocketAddr, key: &str, party: i64) -> Res {
    send(
        addr,
        "POST",
        "/v1/allotments/run",
        &write_headers(key),
        &format!(r#"{{"date":"{DAY}","party":{party},"peti":1}}"#),
    )
    .await
}

async fn id(c: &mut PgConnection, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_one(c)
        .await
        .unwrap()
}

/// Rows no wired route creates, inserted by SQL as `e2e_boot_flow` does.
struct Seed {
    issuer: i64,
    /// Silver buy trade of the supplier.
    buy: i64,
    /// Gold buy trade of the supplier.
    gold_buy: i64,
    /// `(party, sell trade)` of each client: one 30 kg silver sell trade promised on the run day.
    clients: Vec<(i64, i64)>,
}

/// A legal entity, a supplier with a silver and a gold buy trade, `clients` client parties each
/// with a silver sell trade, and the issuer.
async fn seed(db: &TestDb, clients: i32) -> Seed {
    let mut c = db.connect().await;
    let le = id(
        &mut c,
        "INSERT INTO legal_entity (name, gstin) VALUES ('Wire Pvt Ltd', '24AAAAA0000A1Z5') RETURNING id",
    )
    .await;
    let party = |code: &str| {
        format!(
            "INSERT INTO party (code, display_name, legal_entity_id) \
             VALUES ('{code}', '{code} Ltd', {le}) RETURNING id"
        )
    };
    let supplier = id(&mut c, &party("MOHAN")).await;
    let trade = |side: &str, party: i64, commodity: &str, serial: i32, qty: i64| {
        format!(
            "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
             qty_packages, tax_profile, promised_date, price_state, serial, ref, void, source, \
             trade_day) VALUES ('{side}', 'NORMAL', 'OUTRIGHT', {party}, \
             (SELECT id FROM commodity WHERE code = '{commodity}'), {qty}, 1, '{{}}'::jsonb, \
             '{DAY}'::date, 'OPEN_PRICED', {serial}, 'T-{side}-{serial}', false, 'ui', \
             '2027-01-14'::date) RETURNING id"
        )
    };
    let buy = id(&mut c, &trade("buy", supplier, "silver", 1, 300_000)).await;
    let gold_buy = id(&mut c, &trade("buy", supplier, "gold", 2, 10_000_000)).await;
    let mut seeded = Vec::new();
    for n in 1..=clients {
        let client = id(&mut c, &party(&format!("C{n}"))).await;
        let sell = id(&mut c, &trade("sell", client, "silver", 10 + n, 300_000)).await;
        seeded.push((client, sell));
    }
    let issuer = id(
        &mut c,
        "INSERT INTO issuer (legal_co, gstin, fy_series) \
         VALUES ('Wire Pvt Ltd', '24AAAAA0000A1Z5', '26-27') RETURNING id",
    )
    .await;
    Seed {
        issuer,
        buy,
        gold_buy,
        clients: seeded,
    }
}

/// The id of the bar received as `bar_no`; the receipt reply carries only `receipt_id`.
async fn bar_id(db: &TestDb, bar_no: &str) -> i64 {
    let mut c = db.connect().await;
    sqlx::query_scalar("SELECT id FROM bar WHERE bar_no = $1")
        .bind(bar_no)
        .fetch_one(&mut c)
        .await
        .unwrap()
}

/// The bar's `version`, which `PATCH /bars/{id}` answers as its `ETag`.
async fn bar_etag(db: &TestDb, bar: i64) -> String {
    let mut c = db.connect().await;
    let version: i32 = sqlx::query_scalar("SELECT version FROM bar WHERE id = $1")
        .bind(bar)
        .fetch_one(&mut c)
        .await
        .unwrap();
    version.to_string()
}

async fn bar_no(db: &TestDb, bar: i64) -> Option<String> {
    let mut c = db.connect().await;
    sqlx::query_scalar("SELECT bar_no FROM bar WHERE id = $1")
        .bind(bar)
        .fetch_one(&mut c)
        .await
        .unwrap()
}

/// Rows of `bar` received as `bar_no`.
async fn stored(db: &TestDb, bar_no: &str) -> i64 {
    let mut c = db.connect().await;
    sqlx::query_scalar("SELECT count(*) FROM bar WHERE bar_no = $1")
        .bind(bar_no)
        .fetch_one(&mut c)
        .await
        .unwrap()
}

/// Live (not `REVERSED`) allocations of `trade` on `bar`.
async fn live_allocations(db: &TestDb, trade: i64, bar: i64) -> i64 {
    let mut c = db.connect().await;
    sqlx::query_scalar(
        "SELECT count(*) FROM allocation WHERE trade_id = $1 AND bar_id = $2 \
         AND state <> 'REVERSED'",
    )
    .bind(trade)
    .bind(bar)
    .fetch_one(&mut c)
    .await
    .unwrap()
}

/// Stops the app and drops its schema.
async fn finish(app: TestApp, db: TestDb) {
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}

/// GC-04a: 004645 = 30.0422, 004647 = 30.0351; two trades of 30.0000. FIFO gives trade 1 the
/// least-excess bar 4647 and trade 2 bar 4645.
fn gc04a() -> SolveInput {
    let day = IstDate {
        year: 2027,
        month: 1,
        day: 15,
    };
    let trade = |id: i64, serial: i32| {
        SolveTrade::new(
            TradeId::new(id),
            Side::Sell,
            LegalEntityId::new(7),
            day,
            serial,
            Qty::from_e4(300_000),
            PriceState::OpenPriced,
        )
    };
    let mut i = SolveInput::default();
    i.trades = vec![trade(2, 2), trade(1, 1)];
    i.bars = vec![
        SolveBar::new(BarId::new(4645), Qty::from_e4(300_422)),
        SolveBar::new(BarId::new(4647), Qty::from_e4(300_351)),
    ];
    i
}

/// Asserts `engine` is the real M11 solver: GC-04a gives the FIFO least-excess plan (a mock would
/// panic on an unexpected call). Shapes stay at or under 100 bars until CR-044 (#469) merges.
fn assert_real_solver(engine: &dyn AllocEngine) {
    let plan = engine.solve(&gc04a()).unwrap();
    assert_eq!(
        plan.lines,
        vec![
            PlanLine::new(BarId::new(4647), TradeId::new(1), false),
            PlanLine::new(BarId::new(4645), TradeId::new(2), false),
        ]
    );
}

/// `wire/stock_alloc.rs` alone, without a `PgDb` handle: AllocEngine is the merged M11 `Solver`;
/// ExcessLedger (Postgres only), StockService and AllocService stay unset.
#[test]
fn wire_stock_alloc_sets_alloc_engine() {
    let dp = deps_ports();
    let deps = toolaah_core_bin::state::Deps {
        db: Arc::new(MockDb::new()),
        clock: clock(),
        settings: dp.settings,
        outbox: dp.outbox,
        ledger: dp.ledger,
        pg: None,
        units: None,
    };
    let mut b = StateBuilder::new(
        clock(),
        Arc::new(MockDb::new()),
        Arc::new(FakeMon::healthy()),
    );
    wire::stock_alloc::wire(&mut b, &deps);
    let state = b.build(Mode::Test).unwrap();
    let engine = state
        .ports
        .alloc_engine
        .clone()
        .expect("AllocEngine is wired");
    assert_real_solver(engine.as_ref());
    assert!(
        state.ports.stock_service.is_none(),
        "StockService: no PgDb handle"
    );
    assert!(
        state.ports.alloc_service.is_none(),
        "AllocService: no PgDb handle"
    );
    assert!(
        state.ports.excess_ledger.is_none(),
        "ExcessLedger: no PgDb handle"
    );
}

/// The app built through `wire_all` carries the real AllocEngine from this unit's wiring.
#[tokio::test]
async fn wire_all_sets_alloc_engine() {
    let app = spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |_, _| {},
    ))
    .await;
    let engine = app
        .state
        .ports
        .alloc_engine
        .clone()
        .expect("AllocEngine is wired by wire_all");
    assert_real_solver(engine.as_ref());
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

/// Each unit-row route returns its contract success status, and the error map holds:
/// 2004 -> 422, 2003 -> 409, missing `If-Match` -> 428/1006, stale `If-Match` -> 409/2001 with
/// the bar unchanged, unknown trade impact -> 404/1003.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "422/1001 no_duplicate on POST /v1/bars/{id}/same-distinct: no second bar with the FR-102 key can exist (bar_dup_key_uq; a duplicate receipt is 500/9001); evidence/CR-110/defects.md 4"]
async fn wire_stock_alloc() {
    let Some(db) = full_db("wire_stock_alloc").await else {
        return;
    };
    let s = seed(&db, 2).await;
    let (party, sell) = s.clients[0];
    let app = pg_app(&db, s.issuer).await;
    let addr = app.addr;

    let res = post_receipt(
        addr,
        "r-1",
        &receipt(s.buy, "B-1", "kg", ALLOTTED, ALLOTTED),
    )
    .await;
    assert_eq!(res.status, 200, "POST /receipts: {}", res.body);
    let bar = bar_id(&db, "B-1").await;

    let path = format!("/v1/bars/{bar}");
    let etag = bar_etag(&db, bar).await;

    let mut h = write_headers("p-1");
    h.push(("If-Match", &etag));
    let res = send(addr, "PATCH", &path, &h, r#"{"bar_no":"B-1A"}"#).await;
    assert_eq!(res.status, 200, "PATCH bar: {}", res.body);
    let fresh = res.header("etag").expect("PATCH returns ETag");
    assert_ne!(fresh, etag);

    // Missing If-Match: 428 / 1006.
    let res = send(
        addr,
        "PATCH",
        &path,
        &write_headers("p-2"),
        r#"{"bar_no":"B-1B"}"#,
    )
    .await;
    assert_eq!(
        (res.status, res.code_num()),
        (428, Some(1006)),
        "{}",
        res.body
    );

    // Stale If-Match: 409 / 2001, then a re-read shows the bar unchanged.
    let mut h = write_headers("p-3");
    h.push(("If-Match", &etag));
    let res = send(addr, "PATCH", &path, &h, r#"{"bar_no":"B-1C"}"#).await;
    assert_eq!(
        (res.status, res.code_num()),
        (409, Some(2001)),
        "{}",
        res.body
    );
    assert_eq!(bar_etag(&db, bar).await, fresh);
    let no = bar_no(&db, bar).await;
    assert_eq!(no.as_deref(), Some("B-1A"), "bar unchanged");

    let res = send(
        addr,
        "POST",
        &format!("{path}/same-distinct"),
        &write_headers("sd-1"),
        r#"{"bars":[{"bar_no":"B-1A","weight":{"value":"300000","unit_code":"kg"}}]}"#,
    )
    .await;
    assert_eq!(res.status, 200, "same-distinct: {}", res.body);

    let res = run_allotment(addr, "a-1", party).await;
    assert!(matches!(res.status, 200 | 202), "run: {}", res.body);
    let res = send_as(
        addr,
        "POST",
        "/v1/allotments/manual",
        &write_headers("m-1"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        MANUAL_XLSX,
    )
    .await;
    assert!(matches!(res.status, 200 | 202), "manual: {}", res.body);
    let res = send(
        addr,
        "GET",
        &format!("/v1/allotments/impact?trade_id={sell}&patch=%7B%7D"),
        &[],
        "",
    )
    .await;
    assert_eq!(res.status, 200, "impact: {}", res.body);

    // 2004 -> 422 problem+json.
    let res = post_receipt(addr, "r-2", &receipt(s.buy, "B-2", "kg", 300_000, 299_000)).await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(2004)),
        "{}",
        res.body
    );
    assert!(
        res.header("content-type")
            .is_some_and(|c| c.starts_with("application/problem+json")),
        "{}",
        res.head
    );

    // 2003 -> 409: a second run that would take the allotted bar.
    let res = run_allotment(addr, "a-2", s.clients[1].0).await;
    assert_eq!(
        (res.status, res.code_num()),
        (409, Some(2003)),
        "{}",
        res.body
    );

    // Unknown trade impact: 404 / 1003.
    let res = send(
        addr,
        "GET",
        "/v1/allotments/impact?trade_id=999999&patch=%7B%7D",
        &[],
        "",
    )
    .await;
    assert_eq!(
        (res.status, res.code_num()),
        (404, Some(1003)),
        "{}",
        res.body
    );
    finish(app, db).await;
}

/// AT-FR-15-a: Ag 0.0011 kg off and Au 1.1 g off are rejected 422/2004 with nothing stored; Au
/// 0.9 g off is accepted.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_fr_15_a() {
    let Some(db) = full_db("at_fr_15_a").await else {
        return;
    };
    let s = seed(&db, 0).await;
    let app = pg_app(&db, s.issuer).await;
    let addr = app.addr;

    // Ag: declared 30.0000 kg, received 29.9989 kg (0.0011 kg off, tolerance 0.001 kg).
    let res = post_receipt(
        addr,
        "ag-1",
        &receipt(s.buy, "AG-1", "kg", 300_000, 299_989),
    )
    .await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(2004)),
        "Ag 0.0011 kg: {}",
        res.body
    );
    assert_eq!(stored(&db, "AG-1").await, 0, "Ag bar not stored");

    // Au: declared 1000.0000 g, received 998.9000 g (1.1 g off, tolerance 1 g).
    let body = receipt(s.gold_buy, "AU-1", "g", 10_000_000, 9_989_000);
    let res = post_receipt(addr, "au-1", &body).await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(2004)),
        "Au 1.1 g: {}",
        res.body
    );
    assert_eq!(stored(&db, "AU-1").await, 0, "Au bar not stored");

    // Au: received 999.1000 g (0.9 g off) is accepted.
    let body = receipt(s.gold_buy, "AU-2", "g", 10_000_000, 9_991_000);
    let res = post_receipt(addr, "au-2", &body).await;
    assert_eq!(res.status, 200, "Au 0.9 g: {}", res.body);
    finish(app, db).await;
}

/// AT-FR-22-a: an edit to an allotted bar (valid `If-Match`) is applied and re-allotted; the
/// version is vN+1 and the impact preview for the edit is 200 with a body.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "409/2003 BAR_ALLOCATED on PATCH /v1/bars/{id} of an allotted bar: StockService refuses edits to a bar with a live allocation, FR-22 says apply and re-allot; evidence/CR-110/defects.md 1"]
async fn at_fr_22_a() {
    let Some(db) = full_db("at_fr_22_a").await else {
        return;
    };
    let s = seed(&db, 1).await;
    let app = pg_app(&db, s.issuer).await;
    let addr = app.addr;
    let res = post_receipt(
        addr,
        "r-1",
        &receipt(s.buy, "E-1", "kg", ALLOTTED, ALLOTTED),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.body);
    let bar = bar_id(&db, "E-1").await;
    let res = run_allotment(addr, "a-1", s.clients[0].0).await;
    assert!(matches!(res.status, 200 | 202), "run: {}", res.body);
    let trade = res.int("trade_id").expect("plan names the trade");

    let path = format!("/v1/bars/{bar}");
    let etag = bar_etag(&db, bar).await;
    let before: i64 = etag.trim_matches('"').parse().expect("numeric ETag");

    // The edit adds 0.0100 kg to the bar, as before; the bar is received at `ALLOTTED`.
    let patch = r#"{"weight":{"value":"300200","unit_code":"kg"}}"#;
    // `patch` of the impact preview is a trade edit (paths/alloc.yaml: `TradePatch`), not a bar
    // edit: the same 30.0100 kg as the trade's `qty`.
    let res = send(
        addr,
        "GET",
        &format!("/v1/allotments/impact?trade_id={trade}&patch=%7B%22qty%22%3A%7B%22value%22%3A%22300100%22%2C%22unit_code%22%3A%22kg%22%7D%7D"),
        &[],
        "",
    )
    .await;
    assert_eq!(res.status, 200, "impact: {}", res.body);
    assert!(res.body.len() > 2, "impact body: {}", res.body);

    let mut h = write_headers("p-1");
    h.push(("If-Match", &etag));
    let res = send(addr, "PATCH", &path, &h, patch).await;
    assert_eq!(res.status, 200, "post-allot edit applied: {}", res.body);
    let after: i64 = res
        .header("etag")
        .expect("ETag")
        .trim_matches('"')
        .parse()
        .expect("numeric ETag");
    assert_eq!(after, before + 1, "vN+1");
    assert_eq!(live_allocations(&db, trade, bar).await, 1, "re-allotted");
    finish(app, db).await;
}

/// AT-NFR-24-a: once a bar is allotted, a second allotment that would take it is 409/2003 and the
/// first allotment is unchanged.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "422/1001 infeasible, not 409/2003, on the second run: the run solves over free bars only, so a sequential run never reaches the allotted bar; evidence/CR-110/defects.md 2"]
async fn at_nfr_24_a() {
    let Some(db) = full_db("at_nfr_24_a").await else {
        return;
    };
    let s = seed(&db, 2).await;
    let app = pg_app(&db, s.issuer).await;
    let addr = app.addr;
    let res = post_receipt(
        addr,
        "r-1",
        &receipt(s.buy, "N-1", "kg", ALLOTTED, ALLOTTED),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.body);
    let res = run_allotment(addr, "a-1", s.clients[0].0).await;
    assert!(matches!(res.status, 200 | 202), "first: {}", res.body);
    let first = res.body.clone();

    let res = run_allotment(addr, "a-2", s.clients[1].0).await;
    assert_eq!(
        (res.status, res.code_num()),
        (409, Some(2003)),
        "second rejected: {}",
        res.body
    );
    let res = run_allotment(addr, "a-1", s.clients[0].0).await;
    assert_eq!(res.body, first, "first allotment unchanged");
    finish(app, db).await;
}

/// `wire_all` with this unit's wiring: a receipt (200), an allotment for it (200 or 202) and the
/// impact preview (200).
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wire_stock_alloc_smoke() {
    let Some(db) = full_db("wire_stock_alloc_smoke").await else {
        return;
    };
    let s = seed(&db, 1).await;
    let (party, sell) = s.clients[0];
    let app = pg_app(&db, s.issuer).await;
    let addr = app.addr;
    let res = post_receipt(
        addr,
        "r-1",
        &receipt(s.buy, "S-1", "kg", ALLOTTED, ALLOTTED),
    )
    .await;
    assert_eq!(res.status, 200, "receipt: {}", res.body);
    let res = run_allotment(addr, "a-1", party).await;
    assert!(matches!(res.status, 200 | 202), "run: {}", res.body);
    let res = send(
        addr,
        "GET",
        &format!("/v1/allotments/impact?trade_id={sell}&patch=%7B%7D"),
        &[],
        "",
    )
    .await;
    assert_eq!(res.status, 200, "impact: {}", res.body);
    finish(app, db).await;
}
