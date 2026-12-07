//! U2.05 `wire/stock_alloc.rs`: StockService (M10), AllocEngine (M11), AllocService (M12) and
//! ExcessLedger (M13) wired into the state, and the unit-row routes `/v1/receipts`, `/v1/bars*`,
//! `/v1/allotments/run|manual|impact` (04-lld/02-w2-wiring §1-2). Error map per
//! 04-lld/00-contracts-api §4: 1003 -> 404, 1006 -> 428, 2001 -> 409, 2003 -> 409, 2004 -> 422.
//!
//! Tests marked `#[ignore = "D: ..."]` need a port impl that is not on this base; each is listed
//! with its owner in evidence/U2.00q/remaining.md.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use common::*;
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

/// A test-mode app started through `wire_all` (this unit's wiring included) plus the api mocks.
async fn app() -> TestApp {
    spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |_, _| {},
    ))
    .await
}

/// A receipt body with one bar: `weight` received against `declared`, both e4 of `unit`.
fn receipt(bar_no: &str, unit: &str, declared: i64, weight: i64) -> String {
    format!(
        r#"{{"bars":[{{"bar_no":"{bar_no}","declared":{{"value":"{declared}","unit_code":"{unit}"}},"weight":{{"value":"{weight}","unit_code":"{unit}"}}}}]}}"#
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

/// Runs an allotment for party 1 on 2027-01-15.
async fn run_allotment(addr: SocketAddr, key: &str) -> Res {
    send(
        addr,
        "POST",
        "/v1/allotments/run",
        &write_headers(key),
        r#"{"date":"2027-01-15","party":1,"peti":1}"#,
    )
    .await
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
    let app = app().await;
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
#[tokio::test]
#[ignore = "D: runs on FakeConnector (MockDb, no PgDb handle) and U2.00q wires StockService/AllocService only from Deps.pg; the receipt body predates the CR-067 contract (trade_id, brand, declared_weight); see evidence/U2.00q/remaining.md"]
async fn wire_stock_alloc() {
    let app = app().await;
    let addr = app.addr;

    let res = post_receipt(addr, "r-1", &receipt("B-1", "kg", 300_000, 300_000)).await;
    assert_eq!(res.status, 200, "POST /receipts: {}", res.body);
    let bar = res.int("bar_id").expect("receipt names its bar");

    let path = format!("/v1/bars/{bar}");
    let res = send(addr, "GET", &path, &[], "").await;
    assert_eq!(res.status, 200, "GET bar: {}", res.body);
    let etag = res.header("etag").expect("bar ETag");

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
    let res = send(addr, "GET", &path, &[], "").await;
    assert_eq!(res.header("etag").as_deref(), Some(fresh.as_str()));
    assert!(res.body.contains("B-1A"), "bar unchanged: {}", res.body);

    let res = send(
        addr,
        "POST",
        &format!("{path}/same-distinct"),
        &write_headers("sd-1"),
        r#"{"bars":[{"bar_no":"B-1A","weight":{"value":"300000","unit_code":"kg"}}]}"#,
    )
    .await;
    assert_eq!(res.status, 200, "same-distinct: {}", res.body);

    let res = run_allotment(addr, "a-1").await;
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
        "/v1/allotments/impact?trade_id=1&patch=%7B%7D",
        &[],
        "",
    )
    .await;
    assert_eq!(res.status, 200, "impact: {}", res.body);

    // 2004 -> 422 problem+json.
    let res = post_receipt(addr, "r-2", &receipt("B-2", "kg", 300_000, 299_000)).await;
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
    let res = send(
        addr,
        "POST",
        "/v1/allotments/run",
        &write_headers("a-2"),
        r#"{"date":"2027-01-15","party":2,"peti":1}"#,
    )
    .await;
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
    app.stop();
}

/// AT-FR-15-a: Ag 0.0011 kg off and Au 1.1 g off are rejected 422/2004 with nothing stored; Au
/// 0.9 g off is accepted.
#[tokio::test]
#[ignore = "D: runs on FakeConnector (MockDb, no PgDb handle) and U2.00q wires StockService only from Deps.pg; the receipt body predates the CR-067 contract (trade_id, brand, declared_weight); see evidence/U2.00q/remaining.md"]
async fn at_fr_15_a() {
    let app = app().await;
    let addr = app.addr;

    // Ag: declared 30.0000 kg, received 29.9989 kg (0.0011 kg off, tolerance 0.001 kg).
    let res = post_receipt(addr, "ag-1", &receipt("AG-1", "kg", 300_000, 299_989)).await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(2004)),
        "Ag 0.0011 kg: {}",
        res.body
    );
    let res = send(addr, "GET", "/v1/bars?bar_no=AG-1", &[], "").await;
    assert!(
        !res.body.contains("AG-1"),
        "Ag bar not stored: {}",
        res.body
    );

    // Au: declared 1000.0000 g, received 998.9000 g (1.1 g off, tolerance 1 g).
    let res = post_receipt(addr, "au-1", &receipt("AU-1", "g", 10_000_000, 9_989_000)).await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(2004)),
        "Au 1.1 g: {}",
        res.body
    );
    let res = send(addr, "GET", "/v1/bars?bar_no=AU-1", &[], "").await;
    assert!(
        !res.body.contains("AU-1"),
        "Au bar not stored: {}",
        res.body
    );

    // Au: received 999.1000 g (0.9 g off) is accepted.
    let res = post_receipt(addr, "au-2", &receipt("AU-2", "g", 10_000_000, 9_991_000)).await;
    assert_eq!(res.status, 200, "Au 0.9 g: {}", res.body);
    app.stop();
}

/// AT-FR-22-a: an edit to an allotted bar (valid `If-Match`) is applied and re-allotted; the
/// version is vN+1 and the impact preview for the edit is 200 with a body.
#[tokio::test]
#[ignore = "D: runs on FakeConnector (MockDb, no PgDb handle) and U2.00q wires StockService/AllocService only from Deps.pg; the receipt body predates the CR-067 contract (trade_id, brand, declared_weight); see evidence/U2.00q/remaining.md"]
async fn at_fr_22_a() {
    let app = app().await;
    let addr = app.addr;
    let res = post_receipt(addr, "r-1", &receipt("E-1", "kg", 300_000, 300_000)).await;
    assert_eq!(res.status, 200, "{}", res.body);
    let bar = res.int("bar_id").expect("receipt names its bar");
    let res = run_allotment(addr, "a-1").await;
    assert!(matches!(res.status, 200 | 202), "run: {}", res.body);
    let trade = res.int("trade_id").expect("plan names the trade");

    let path = format!("/v1/bars/{bar}");
    let res = send(addr, "GET", &path, &[], "").await;
    let etag = res.header("etag").expect("bar ETag");
    let before: i64 = etag.trim_matches('"').parse().expect("numeric ETag");

    let patch = r#"{"weight":{"value":"300100","unit_code":"kg"}}"#;
    let res = send(
        addr,
        "GET",
        &format!("/v1/allotments/impact?trade_id={trade}&patch=%7B%22weight%22%3A%7B%22value%22%3A%22300100%22%2C%22unit_code%22%3A%22kg%22%7D%7D"),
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
    let res = send(addr, "GET", &format!("/v1/trades/{trade}"), &[], "").await;
    assert!(
        res.body.contains(&format!("{bar}")),
        "re-allotted: {}",
        res.body
    );
    app.stop();
}

/// AT-NFR-24-a: once a bar is allotted, a second allotment that would take it is 409/2003 and the
/// first allotment is unchanged.
#[tokio::test]
#[ignore = "D: runs on FakeConnector (MockDb, no PgDb handle) and U2.00q wires StockService/AllocService only from Deps.pg; the receipt body predates the CR-067 contract (trade_id, brand, declared_weight); see evidence/U2.00q/remaining.md"]
async fn at_nfr_24_a() {
    let app = app().await;
    let addr = app.addr;
    let res = post_receipt(addr, "r-1", &receipt("N-1", "kg", 300_000, 300_000)).await;
    assert_eq!(res.status, 200, "{}", res.body);
    let res = run_allotment(addr, "a-1").await;
    assert!(matches!(res.status, 200 | 202), "first: {}", res.body);
    let first = res.body.clone();

    let res = send(
        addr,
        "POST",
        "/v1/allotments/run",
        &write_headers("a-2"),
        r#"{"date":"2027-01-15","party":2,"peti":1}"#,
    )
    .await;
    assert_eq!(
        (res.status, res.code_num()),
        (409, Some(2003)),
        "second rejected: {}",
        res.body
    );
    let res = run_allotment(addr, "a-1").await;
    assert_eq!(res.body, first, "first allotment unchanged");
    app.stop();
}

/// `wire_all` with this unit's wiring: a receipt (200), an allotment for it (200 or 202) and the
/// impact preview (200).
#[tokio::test]
#[ignore = "D: runs on FakeConnector (MockDb, no PgDb handle) and U2.00q wires StockService/AllocService only from Deps.pg; the receipt body predates the CR-067 contract (trade_id, brand, declared_weight); see evidence/U2.00q/remaining.md"]
async fn wire_stock_alloc_smoke() {
    let app = app().await;
    let addr = app.addr;
    let res = post_receipt(addr, "r-1", &receipt("S-1", "kg", 300_000, 300_000)).await;
    assert_eq!(res.status, 200, "receipt: {}", res.body);
    let res = run_allotment(addr, "a-1").await;
    assert!(matches!(res.status, 200 | 202), "run: {}", res.body);
    let res = send(
        addr,
        "GET",
        "/v1/allotments/impact?trade_id=1&patch=%7B%7D",
        &[],
        "",
    )
    .await;
    assert_eq!(res.status, 200, "impact: {}", res.body);
    app.stop();
}
