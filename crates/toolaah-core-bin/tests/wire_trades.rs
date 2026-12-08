//! U2.04 `wire/trades.rs`: TradeService (M09), PartyService + AliasMatcher (M05), Pricing (M07)
//! and Tax (M08) wired into the state, and the unit-row routes `/v1/trades*` and `/v1/parties*`
//! (04-lld/02-w2-wiring §1-2). Error map per 04-lld/00-contracts-api §4: 1001 -> 422,
//! 1002 -> 422, 1003 -> 404, 1006 -> 428, 2001 -> 409, 2002 -> 409, 2005 -> 409, 3001 -> 503,
//! 3006 -> 503.
//!
//! Tests marked `#[ignore = "..."]` need a port impl that is not on this base; each is listed with
//! its owner in evidence/U2.00q/remaining.md. `PartyService` is the U2.00z Postgres slot, so the
//! parties-only tests run on the test database (`db_app`) and print `SKIP db` without one.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::to_bytes;
use axum::response::IntoResponse;
use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use toolaah_api::edge::Problem;
use toolaah_core_bin::app::{PgConnector, Startup};
use toolaah_core_bin::state::{Deps, Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_ports::*;
use toolaah_types::{Money, Qty, value_at_rate};

/// `Deps` over mocks.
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

/// A test-mode startup: the registry's wire files, then the api mocks (`Read`, `Settings`).
fn trades_startup() -> Startup {
    startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |_: &mut StateBuilder, _: &Deps| {},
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

    /// The problem body's `code_num`.
    fn code_num(&self) -> Option<u16> {
        num_after(&self.body, "\"code_num\":")
    }

    /// The body's top-level `id`.
    fn id(&self) -> i64 {
        num_after(&self.body, "\"id\":").unwrap_or_else(|| panic!("no id in {}", self.body))
    }

    /// The body's `version`.
    fn version(&self) -> i64 {
        num_after(&self.body, "\"version\":")
            .unwrap_or_else(|| panic!("no version in {}", self.body))
    }
}

/// The unsigned integer right after the first `key` in `body`.
fn num_after<T: std::str::FromStr>(body: &str, key: &str) -> Option<T> {
    let rest = body.split_once(key)?.1.trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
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

/// A write with `Idempotency-Key: key`, `X-Source: ui` and, when given, `If-Match`.
async fn write(
    addr: SocketAddr,
    method: &str,
    path: &str,
    key: &str,
    if_match: Option<&str>,
    body: &str,
) -> Res {
    let mut h = vec![
        ("Idempotency-Key", key),
        ("X-Source", "ui"),
        ("X-Actor", "ui"),
    ];
    if let Some(v) = if_match {
        h.push(("If-Match", v));
    }
    send(addr, method, path, &h, body).await
}

/// `POST /v1/parties` with `code`; the new party's id and version.
async fn create_party(addr: SocketAddr, code: &str) -> (i64, i64) {
    let body = format!(
        r#"{{"code":"{code}","display_name":"{code} Ltd","legal_entity_id":1,"tds_rate_bp":10,"roles":["client"]}}"#
    );
    let res = write(addr, "POST", "/v1/parties", code, None, &body).await;
    assert_eq!(res.status, 201, "create party: {}", res.body);
    (res.id(), res.version())
}

/// A complete `TradeCreate` for `party` (contracts/fixtures/endpoints/createTrade).
fn trade_body(party: i64) -> String {
    format!(
        r#"{{"side":"buy","pricing_type":"FIXED_MCX","trade_type":"standard","counterparty_id":{party},"commodity_id":1,"qty":{{"value":"300000","unit_code":"kg"}},"premium_paise":"50000","mcx_paise":"15016900","promised_date":"2027-02-01"}}"#
    )
}

/// `POST /v1/trades`; the new trade's id and version.
async fn create_trade(addr: SocketAddr, key: &str, body: &str) -> (i64, i64) {
    let res = write(addr, "POST", "/v1/trades", key, None, body).await;
    assert_eq!(res.status, 201, "create trade: {}", res.body);
    (res.id(), res.version())
}

/// `wire/trades.rs` alone, without a `PgDb` handle: AliasMatcher, Pricing and Tax get their real
/// M05/M07/M08 impls; PartyService (Postgres only) and TradeService stay unset.
#[test]
fn wire_trades_sets_merged_impls() {
    let mut b = StateBuilder::new(
        clock(),
        Arc::new(MockDb::new()),
        Arc::new(FakeMon::healthy()),
    );
    wire::trades::wire(&mut b, &deps());
    let state = b.build(Mode::Test).unwrap();
    let p = &state.ports;

    // A mockall mock without expectations panics; the real empty-snapshot matcher answers `None`.
    let matcher = p.alias_matcher.clone().expect("AliasMatcher is wired");
    assert_eq!(matcher.match_alias("JJ").unwrap(), None);

    // FR-59 on the real M08 impl: a sale of Rs 1,00,000 at TDS 10 bp is GST Rs 3,000, TDS Rs 100.
    let tax = p.tax.clone().expect("Tax is wired");
    let lines = tax
        .tax(
            Side::Sell,
            Money::from_paise(10_000_000),
            &TaxProfile::new(10),
        )
        .unwrap();
    assert_eq!(lines.gst, Money::from_paise(300_000));
    assert_eq!(lines.tds, Money::from_paise(10_000));
    assert_eq!(lines.tcs, Money::from_paise(0));

    // FR-78 on the real M07 impl: FIXED_MCX at MCX 70000 + premium -400 nets 69600 paise; FR-45
    // rounds 10.50 to 11 rupees.
    let pricing = p.pricing.clone().expect("Pricing is wired");
    let mut trade = PriceInput::new(PricingType::FixedMcx, Qty::from_e4(10_000));
    trade.mcx_paise = Some(Money::from_paise(70_000));
    trade.premium_paise = Some(Money::from_paise(-400));
    assert_eq!(
        pricing.price(&trade).unwrap().net,
        Money::from_paise(69_600)
    );
    let value = value_at_rate(Qty::from_e4(1_050), Money::from_paise(1), Qty::from_e4(1)).unwrap();
    assert_eq!(pricing.round_inr(value), Ok(Money::from_paise(1_100)));

    assert!(
        p.trade_service.is_none(),
        "TradeService: no PgDb handle in this test (set with one, CR-108)"
    );
    assert!(p.party_service.is_none(), "PartyService: no PgDb handle");
    assert!(p.stock_service.is_none(), "StockService is U2.05's");
}

/// `wire_all` runs this unit's wiring: the started app holds the real AliasMatcher, Pricing and
/// Tax.
#[tokio::test]
async fn wire_trades_in_wire_all() {
    let app = spawn_app(trades_startup()).await;
    let p = &app.state.ports;
    let matcher = p.alias_matcher.clone().expect("AliasMatcher is wired");
    assert_eq!(matcher.match_alias("unknown").unwrap(), None);
    assert!(p.pricing.is_some(), "Pricing is wired");
    let tax = p.tax.clone().expect("Tax is wired");
    let lines = tax
        .tax(
            Side::Buy,
            Money::from_paise(10_000_000),
            &TaxProfile::new(10),
        )
        .unwrap();
    assert_eq!(lines.gst, Money::from_paise(0), "buy carries no GST");
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

/// Every code in the U2.04 row renders with the status from 00-error-codes and its `code_num`.
#[tokio::test]
async fn wire_trades_error_map() {
    for (code, status) in [
        (ErrorCode::Validation, 422),
        (ErrorCode::Ambiguous, 422),
        (ErrorCode::NotFound, 404),
        (ErrorCode::PreconditionRequired, 428),
        (ErrorCode::VersionStale, 409),
        (ErrorCode::DuplicateHeld, 409),
        (ErrorCode::ReleasedLocked, 409),
        (ErrorCode::QuorumLost, 503),
        (ErrorCode::Held, 503),
    ] {
        let res = Problem::from(Error::new(code, "x")).into_response();
        assert_eq!(res.status().as_u16(), status, "{code:?}");
        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8_lossy(&body);
        assert_eq!(
            num_after::<u16>(&body, "\"code_num\":"),
            Some(code.num()),
            "{body}"
        );
    }
}

/// Missing `If-Match` on `path` is 428/1006 and a stale one is 409/2001; neither writes.
async fn check_if_match(
    addr: SocketAddr,
    path: &str,
    body: &str,
    current: i64,
    read: Option<&str>,
) {
    let res = write(addr, "PATCH", path, &format!("{path}-none"), None, body).await;
    assert_eq!(
        (res.status, res.code_num()),
        (428, Some(1006)),
        "{path} without If-Match: {}",
        res.body
    );
    let stale = (current - 1).to_string();
    let res = write(
        addr,
        "PATCH",
        path,
        &format!("{path}-stale"),
        Some(&stale),
        body,
    )
    .await;
    assert_eq!(
        (res.status, res.code_num()),
        (409, Some(2001)),
        "{path} with stale If-Match: {}",
        res.body
    );
    if let Some(read) = read {
        let res = send(addr, "GET", read, &[], "").await;
        assert_eq!(res.status, 200, "{}", res.body);
        assert_eq!(res.version(), current, "no write: {}", res.body);
    }
}

#[tokio::test]
#[ignore = "needs a PgDb handle for TradeService (set with one since CR-108) and the api trade_reader and trade_events seams (CR-108 follow-up), see evidence/U2.00q/remaining.md"]
async fn wire_trades() {
    let app = spawn_app(trades_startup()).await;
    let addr = app.addr;

    let (party, v) = create_party(addr, "WT1").await;
    let pp = format!("/v1/parties/{party}");
    let res = write(
        addr,
        "PATCH",
        &pp,
        "p-1",
        Some(&v.to_string()),
        r#"{"display_name":"WT1 Limited"}"#,
    )
    .await;
    assert_eq!(res.status, 200, "PATCH party: {}", res.body);
    let mut v = res.version();
    for (sub, body) in [
        ("aliases", r#"{"alias":"WT"}"#),
        ("numbers", r#"{"wa_number":"+919800000101"}"#),
        ("gst-cos", r#"{"legal_entity_id":2}"#),
    ] {
        let path = format!("{pp}/{sub}");
        let res = send(
            addr,
            "POST",
            &path,
            &[
                ("Idempotency-Key", sub),
                ("X-Source", "ui"),
                ("X-Actor", "ui"),
                ("If-Match", &v.to_string()),
            ],
            body,
        )
        .await;
        assert_eq!(res.status, 200, "POST {path}: {}", res.body);
        v = res.version();
    }
    check_if_match(addr, &pp, r#"{"display_name":"WT1 Other"}"#, v, None).await;

    let (trade, tv) = create_trade(addr, "t-1", &trade_body(party)).await;
    let tp = format!("/v1/trades/{trade}");
    let res = send(addr, "GET", &tp, &[], "").await;
    assert_eq!(res.status, 200, "GET trade: {}", res.body);
    assert_eq!(res.header("etag"), Some(tv.to_string()));
    let res = write(
        addr,
        "PATCH",
        &tp,
        "t-2",
        Some(&tv.to_string()),
        r#"{"premium_paise":"45000"}"#,
    )
    .await;
    assert_eq!(res.status, 200, "PATCH trade: {}", res.body);
    let mut tv = res.version();
    for (op, body) in [
        ("premium", r#"{"premium_paise":"60000"}"#),
        ("side-fix", r#"{"side":"sell"}"#),
        ("fix", r#"{"mcx_paise":"15100000"}"#),
    ] {
        let res = write(
            addr,
            "POST",
            &format!("{tp}/{op}"),
            op,
            Some(&tv.to_string()),
            body,
        )
        .await;
        assert_eq!(res.status, 200, "POST {op}: {}", res.body);
        tv = res.version();
    }

    // Missing If-Match: 428/1006; stale: 409/2001 and the GET still shows the version.
    check_if_match(addr, &tp, r#"{"premium_paise":"1"}"#, tv, Some(&tp)).await;

    let res = send(addr, "GET", "/v1/trades/999999", &[], "").await;
    assert_eq!(
        (res.status, res.code_num()),
        (404, Some(1003)),
        "{}",
        res.body
    );
    let res = write(
        addr,
        "POST",
        "/v1/trades",
        "t-bad",
        None,
        r#"{"side":"up"}"#,
    )
    .await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(1001)),
        "{}",
        res.body
    );

    let res = write(
        addr,
        "POST",
        &format!("{tp}/cancel"),
        "cancel",
        Some(&tv.to_string()),
        "{}",
    )
    .await;
    assert_eq!(res.status, 200, "POST cancel: {}", res.body);
    app.stop();
}

/// AT-FR-7-a: a trade submitted without counterparty or price is saved as INCOMPLETE and shows in pending.
#[tokio::test]
#[ignore = "needs a PgDb handle for TradeService (set with one since CR-108) and the api trade_reader and trade_events seams (CR-108 follow-up), see evidence/U2.00q/remaining.md"]
async fn at_fr_7_a() {
    let app = spawn_app(trades_startup()).await;
    let body = r#"{"side":"buy","pricing_type":"FIXED_MCX","trade_type":"standard","commodity_id":1,"qty":{"value":"300000","unit_code":"kg"}}"#;
    let res = write(app.addr, "POST", "/v1/trades", "fr7", None, body).await;
    assert_eq!(res.status, 201, "incomplete trade is saved: {}", res.body);
    let id = res.id();
    assert!(res.body.contains("INCOMPLETE"), "{}", res.body);
    let res = send(app.addr, "GET", "/v1/pending", &[], "").await;
    assert_eq!(res.status, 200, "{}", res.body);
    assert!(
        res.body.contains(&format!("\"trade_id\":{id}")),
        "in pending: {}",
        res.body
    );
    app.stop();
}

/// AT-FR-10-a: a second save with the old version returns 409 and changes nothing.
#[tokio::test]
#[ignore = "needs a PgDb handle for TradeService (set with one since CR-108) and the api trade_reader and trade_events seams (CR-108 follow-up), see evidence/U2.00q/remaining.md"]
async fn at_fr_10_a() {
    let app = spawn_app(trades_startup()).await;
    let (party, _) = create_party(app.addr, "FR10").await;
    let (trade, v) = create_trade(app.addr, "fr10-c", &trade_body(party)).await;
    let path = format!("/v1/trades/{trade}");
    let old = v.to_string();
    let res = write(
        app.addr,
        "PATCH",
        &path,
        "fr10-1",
        Some(&old),
        r#"{"premium_paise":"45000"}"#,
    )
    .await;
    assert_eq!(res.status, 200, "first save: {}", res.body);
    let now = res.version();
    let res = write(
        app.addr,
        "PATCH",
        &path,
        "fr10-2",
        Some(&old),
        r#"{"premium_paise":"1"}"#,
    )
    .await;
    assert_eq!(
        (res.status, res.code_num()),
        (409, Some(2001)),
        "{}",
        res.body
    );
    let res = send(app.addr, "GET", &path, &[], "").await;
    assert_eq!(res.version(), now, "no write: {}", res.body);
    assert!(
        res.body.contains("\"premium_paise\":\"45000\""),
        "{}",
        res.body
    );
    app.stop();
}

/// The `contracts/sql` files the parties routes read and write, plus 0001, which `app::start` reads
/// for the M06 `Units` snapshot (CR-085).
const PARTY_SQL: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0202_party_contact.sql",
];

/// The app on a fresh test schema through the real `PgConnector`, with the registry's wiring and
/// the api mocks, and legal entity 1 seeded; `None` without a test database.
async fn db_app(name: &str) -> Option<(TestApp, TestDb)> {
    let db = test_db(name, PARTY_SQL).await?;
    let mut c = db.connect().await;
    sqlx::query("INSERT INTO legal_entity (name, gstin) VALUES ('Own', '24AAAAA0000A1Z5')")
        .execute(&mut c)
        .await
        .unwrap();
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

/// AT-FR-74-a: a party given 2 WA numbers via /v1/parties/{id}/numbers has both stored.
#[tokio::test]
async fn at_fr_74_a() {
    let Some((app, db)) = db_app("at_fr_74_a").await else {
        println!("SKIP db: no test database");
        return;
    };
    let (party, mut v) = create_party(app.addr, "FR74").await;
    let path = format!("/v1/parties/{party}/numbers");
    for (i, n) in ["+919800000201", "+919800000202"].iter().enumerate() {
        let body = format!(r#"{{"wa_number":"{n}"}}"#);
        let key = format!("fr74-{i}");
        let res = write(app.addr, "POST", &path, &key, Some(&v.to_string()), &body).await;
        assert_eq!(res.status, 200, "add {n}: {}", res.body);
        assert_eq!(res.version(), v + 1, "one write per number");
        v = res.version();
    }
    // Both are stored: adding either again is no new write.
    for (i, n) in ["+919800000201", "+919800000202"].iter().enumerate() {
        let body = format!(r#"{{"wa_number":"{n}"}}"#);
        let key = format!("fr74-again-{i}");
        let res = write(app.addr, "POST", &path, &key, Some(&v.to_string()), &body).await;
        assert!(
            res.status == 200 || res.status == 409,
            "re-add {n}: {}",
            res.body
        );
        if res.status == 200 {
            assert_eq!(res.version(), v, "{n} already stored: {}", res.body);
        }
    }
    app.stop();
    app.done.await.unwrap();
    db.drop_schema().await;
}

/// AT-FR-105-a: a trade save for a party with 2 GST companies and none picked is rejected (1001); with one picked it succeeds.
#[tokio::test]
#[ignore = "needs a PgDb handle for TradeService (set with one since CR-108) and the api trade_reader and trade_events seams (CR-108 follow-up), see evidence/U2.00q/remaining.md"]
async fn at_fr_105_a() {
    let app = spawn_app(trades_startup()).await;
    let (party, v) = create_party(app.addr, "FR105").await;
    let res = write(
        app.addr,
        "POST",
        &format!("/v1/parties/{party}/gst-cos"),
        "fr105-g",
        Some(&v.to_string()),
        r#"{"legal_entity_id":2}"#,
    )
    .await;
    assert_eq!(res.status, 200, "second GST company: {}", res.body);

    let res = write(
        app.addr,
        "POST",
        "/v1/trades",
        "fr105-1",
        None,
        &trade_body(party),
    )
    .await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(1001)),
        "none picked: {}",
        res.body
    );

    let picked =
        trade_body(party).replace("\"commodity_id\"", "\"legal_entity_id\":2,\"commodity_id\"");
    let res = write(app.addr, "POST", "/v1/trades", "fr105-2", None, &picked).await;
    assert_eq!(res.status, 201, "one picked: {}", res.body);
    app.stop();
}

#[tokio::test]
#[ignore = "needs a PgDb handle for TradeService (set with one since CR-108) and the api trade_reader and trade_events seams (CR-108 follow-up), see evidence/U2.00q/remaining.md"]
async fn wire_trades_parties_smoke() {
    let app = spawn_app(trades_startup()).await;
    let p = &app.state.ports;
    assert!(
        p.trade_service.is_some()
            && p.party_service.is_some()
            && p.alias_matcher.is_some()
            && p.pricing.is_some()
            && p.tax.is_some()
    );
    let (party, _) = create_party(app.addr, "SMOKE").await;
    let (trade, _) = create_trade(app.addr, "smoke-t", &trade_body(party)).await;
    let path = format!("/v1/trades/{trade}");
    let res = send(app.addr, "GET", &path, &[], "").await;
    assert_eq!(res.status, 200, "{}", res.body);
    let etag = res.header("etag").expect("GET trade has an ETag");
    let res = write(
        app.addr,
        "PATCH",
        &path,
        "smoke-p",
        Some(&etag),
        r#"{"premium_paise":"45000"}"#,
    )
    .await;
    assert_eq!(res.status, 200, "PATCH with the ETag: {}", res.body);
    app.stop();
}
