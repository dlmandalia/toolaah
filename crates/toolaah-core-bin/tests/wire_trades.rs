//! U2.04 `wire/trades.rs`: TradeService (M09), PartyService + AliasMatcher (M05), Pricing (M07)
//! and Tax (M08) wired into the state, and the unit-row routes `/v1/trades*` and `/v1/parties*`
//! (04-lld/02-w2-wiring §1-2). Error map per 04-lld/00-contracts-api §4: 1001 -> 422,
//! 1002 -> 422, 1003 -> 404, 1006 -> 428, 2001 -> 409, 2002 -> 409, 2005 -> 409, 3001 -> 503,
//! 3006 -> 503.
//!
//! `PartyService`, `TradeService` and the api seams `trade_reader` / `trade_events` (CR-115) are set
//! only with a `PgDb`, so the route tests run on the test database and print `SKIP db` without one:
//! the parties-only test on `db_app`, the trades tests on `trades_app` (`common::pg_app` on a fresh
//! `full_db` schema with the `SeqLedger`). The two tests that stay ignored (`at_fr_7_a`,
//! `at_fr_105_a`) send bodies the contract refuses; each is listed in evidence/CR-115/defects.md
//! and evidence/U2.00q/remaining.md.
//!
//! CR-152 (FR-125; D-604): `cr_152_get_trade_peti_count_silver_and_gold` checks `peti_count` 1 / 2
//! / 32 for silver trades of 30.0 / 30.001 / 955 kg, no `peti_count` for gold, and neither stock
//! field on the create and PATCH responses; `cr_152_get_trade_lists_live_bars` checks that
//! `allotted_bars` lists the live bars in `bar.id` order and leaves out a REVERSED one. Both read
//! `GET /v1/trades/{id}` through `PgTradeReader::get_view` and fail without that override.
//!
//! CR-179 (D-659): the `cr179_*` cases drive `app::StampTrades` over a `MockTradeService` and a
//! recording `Metrics` on a `FakeClock`: `edit` writes one `ui_save` row with t2 <= t5 and
//! t5 == t6 == t_commit and leaves (trade, version) -> t_commit in the book; other methods write
//! nothing; a `Metrics` that answers `Err` or never answers leaves the edit's result as it is.
//!
//! CR-185 (D-665): the `cr185_*` cases inject a `Notify` through `StampTrades::with_wake`: a
//! successful `create`, `edit`, `side_fix`, `total` or `more` wakes it only after the inner call
//! returned; a failed `edit`, `fix` and `cancel` send no wake.

mod common;

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::body::to_bytes;
use axum::response::IntoResponse;
use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use toolaah_api::edge::Problem;
use toolaah_clock::Clock;
use toolaah_core_bin::app::{PgConnector, StampTrades, Startup};
use toolaah_core_bin::state::{Deps, Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_metrics::metrics::StampBook;
use toolaah_ports::*;
use toolaah_types::{CommodityId, Money, PartyId, Qty, TradeId, Version, value_at_rate};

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

/// A complete `TradeCreate` for `party` (contracts/fixtures/endpoints/createTrade); `trade_type`
/// `NORMAL`, as the create rules accept (CR-115: was `standard`).
fn trade_body(party: i64) -> String {
    format!(
        r#"{{"side":"buy","pricing_type":"FIXED_MCX","trade_type":"NORMAL","counterparty_id":{party},"commodity_id":1,"qty":{{"value":"300000","unit_code":"kg"}},"premium_paise":"50000","mcx_paise":"15016900","promised_date":"2027-02-01"}}"#
    )
}

/// `trade_body` as `UNFIXED_MCX_LATER` without `mcx_paise`, the one pricing type `POST /fix` takes
/// (FR-101; any other is 422 `not_unfixed_mcx_later`).
fn unfixed_body(party: i64) -> String {
    trade_body(party)
        .replace("\"FIXED_MCX\"", "\"UNFIXED_MCX_LATER\"")
        .replace(r#","mcx_paise":"15016900""#, "")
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
    assert!(
        state.trade_reader.is_none() && state.trade_events.is_none(),
        "trade_reader / trade_events: no PgDb handle (set with one, CR-115)"
    );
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wire_trades() {
    let Some((app, db)) = trades_app("wire_trades").await else {
        return;
    };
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

    let (trade, tv) = create_trade(addr, "t-1", &unfixed_body(party)).await;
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
    stop(app, db).await;
}

/// AT-FR-7-a: a trade submitted without counterparty or price is saved as INCOMPLETE and shows in pending.
#[tokio::test]
#[ignore = "TradeCreate requires counterparty_id (core-v1.yaml) and /v1/pending is served by the Read mock; needs a contract CR and the real Read, see evidence/CR-115/defects.md"]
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
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_fr_10_a() {
    let Some((app, db)) = trades_app("at_fr_10_a").await else {
        return;
    };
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
    stop(app, db).await;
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
        require_pg::skip("SKIP db: no test database");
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
#[ignore = "legal_entity_id is not a TradeCreate field (core-v1.yaml), so the route refuses it as an unknown key; needs a contract CR, see evidence/CR-115/defects.md"]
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wire_trades_parties_smoke() {
    let Some((app, db)) = trades_app("smoke").await else {
        return;
    };
    let p = &app.state.ports;
    assert!(
        p.trade_service.is_some()
            && p.party_service.is_some()
            && p.alias_matcher.is_some()
            && p.pricing.is_some()
            && p.tax.is_some()
            && app.state.trade_reader.is_some()
            && app.state.trade_events.is_some()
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
    stop(app, db).await;
}

/// Requirement 9c (CR-115): `GET /v1/trades/{id}/events` opens (`retry: 2000`) for a stored and an
/// unknown trade; with both streams still open, shutdown ends them and `app.done` resolves in 10 s.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wire_trades_events_end_on_shutdown() {
    let Some((app, db)) = trades_app("events").await else {
        return;
    };
    let (party, _) = create_party(app.addr, "EVT").await;
    let (trade, _) = create_trade(app.addr, "evt-t", &trade_body(party)).await;
    let (mut known, head) = open_stream(app.addr, &format!("/v1/trades/{trade}/events")).await;
    assert_eq!(head.split(' ').nth(1), Some("200"), "{head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("content-type: text/event-stream"),
        "{head}"
    );
    // No event store: an unknown id gets the open stream too (evidence/CR-115/defects.md).
    let (mut unknown, head) = open_stream(app.addr, "/v1/trades/999999/events").await;
    assert_eq!(head.split(' ').nth(1), Some("200"), "{head}");

    app.stop();
    let code = tokio::time::timeout(Duration::from_secs(10), app.done)
        .await
        .expect("app.done within 10 s with event streams open")
        .unwrap();
    assert_eq!(code, 0);
    for s in [&mut known, &mut unknown] {
        let mut rest = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), s.read_to_end(&mut rest))
            .await
            .expect("the stream ends after shutdown")
            .unwrap();
    }
    db.drop_schema().await;
}

/// The JSON body of `res`.
fn json(res: &Res) -> serde_json::Value {
    serde_json::from_str(&res.body).unwrap_or_else(|e| panic!("{e}: {}", res.body))
}

/// `trade_body(party)` with `qty` (1e-4 kg) in place of `300000`.
fn silver_body(party: i64, qty: i64) -> String {
    trade_body(party).replace(r#""value":"300000""#, &format!(r#""value":"{qty}""#))
}

/// A bar `lot`/1 of `weight` with `bar_no` on a new receipt for `trade`, as the CR-121 pg tests
/// seed one (toolaah-read tests/pg/trade_view.rs).
async fn seed_bar(
    db: &TestDb,
    trade: i64,
    party: i64,
    lot: &str,
    bar_no: Option<&str>,
    weight: i64,
) -> i64 {
    let mut c = db.connect().await;
    let receipt: i64 = sqlx::query_scalar(
        "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
    )
    .bind(trade)
    .fetch_one(&mut c)
    .await
    .unwrap();
    sqlx::query_scalar(
        "INSERT INTO bar (commodity_id, lot, seq, bar_no, weight, receipt_id, brand, \
         supplier_party_id) VALUES (1, $1, 1, $2, $3, $4, 'B', $5) RETURNING id",
    )
    .bind(lot)
    .bind(bar_no)
    .bind(weight)
    .bind(receipt)
    .bind(party)
    .fetch_one(&mut c)
    .await
    .unwrap()
}

/// An allocation of `bar` to `trade` in `state`.
async fn allocate(db: &TestDb, bar: i64, trade: i64, state: &str) {
    let mut c = db.connect().await;
    sqlx::query(
        "INSERT INTO allocation (bar_id, trade_id, state, delivery_date) \
         VALUES ($1, $2, $3, date '2026-12-12')",
    )
    .bind(bar)
    .bind(trade)
    .bind(state)
    .execute(&mut c)
    .await
    .unwrap();
}

/// CR-152 (FR-125; D-604): `GET /v1/trades/{id}` on silver trades of 30.0, 30.001 and 955 kg sends
/// `peti_count` 1, 2 and 32 with `allotted_bars: []`; a gold trade sends `allotted_bars` and no
/// `peti_count`; the create and PATCH responses send neither field.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cr_152_get_trade_peti_count_silver_and_gold() {
    let Some((app, db)) = trades_app("cr_152_peti").await else {
        return;
    };
    let addr = app.addr;
    let (party, _) = create_party(addr, "PETI").await;
    for (qty, want) in [(300_000, 1), (300_010, 2), (9_550_000, 32)] {
        let key = format!("peti-{qty}");
        let res = write(
            addr,
            "POST",
            "/v1/trades",
            &key,
            None,
            &silver_body(party, qty),
        )
        .await;
        assert_eq!(res.status, 201, "create trade: {}", res.body);
        let created = json(&res);
        let obj = created.as_object().unwrap();
        assert!(
            !obj.contains_key("peti_count") && !obj.contains_key("allotted_bars"),
            "POST /v1/trades: {}",
            res.body
        );
        let path = format!("/v1/trades/{}", res.id());
        let res = send(addr, "GET", &path, &[], "").await;
        assert_eq!(res.status, 200, "GET trade: {}", res.body);
        let body = json(&res);
        assert_eq!(body["peti_count"], serde_json::json!(want), "qty {qty}");
        assert_eq!(body["allotted_bars"], serde_json::json!([]), "qty {qty}");

        let etag = res.header("etag").expect("GET trade has an ETag");
        let res = write(
            addr,
            "PATCH",
            &path,
            &format!("{key}-p"),
            Some(&etag),
            r#"{"premium_paise":"45000"}"#,
        )
        .await;
        assert_eq!(res.status, 200, "PATCH trade: {}", res.body);
        let patched = json(&res);
        let obj = patched.as_object().unwrap();
        assert!(
            !obj.contains_key("peti_count") && !obj.contains_key("allotted_bars"),
            "PATCH /v1/trades/{{id}}: {}",
            res.body
        );
    }

    let gold = trade_body(party)
        .replace(r#""commodity_id":1"#, r#""commodity_id":2"#)
        .replace(r#""unit_code":"kg""#, r#""unit_code":"g""#);
    let (trade, _) = create_trade(addr, "peti-gold", &gold).await;
    let res = send(addr, "GET", &format!("/v1/trades/{trade}"), &[], "").await;
    assert_eq!(res.status, 200, "GET gold trade: {}", res.body);
    let body = json(&res);
    let obj = body.as_object().unwrap();
    assert!(!obj.contains_key("peti_count"), "gold: {}", res.body);
    assert_eq!(body["allotted_bars"], serde_json::json!([]), "{}", res.body);
    stop(app, db).await;
}

/// CR-152: after an allot (two live allocations and one REVERSED, seeded in SQL),
/// `GET /v1/trades/{id}` lists exactly the live bars in `bar.id` order with `bar_id`, `bar_no` and
/// `weight`; the REVERSED bar is not listed. An unknown id is still 404 / 1003.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cr_152_get_trade_lists_live_bars() {
    let Some((app, db)) = trades_app("cr_152_bars").await else {
        return;
    };
    let addr = app.addr;
    let (party, _) = create_party(addr, "BARS").await;
    let (trade, _) = create_trade(addr, "bars-t", &silver_body(party, 900_000)).await;
    let path = format!("/v1/trades/{trade}");
    let res = send(addr, "GET", &path, &[], "").await;
    assert_eq!(res.status, 200, "GET trade: {}", res.body);
    assert_eq!(json(&res)["allotted_bars"], serde_json::json!([]));

    let b1 = seed_bar(&db, trade, party, "L1", Some("SB-1"), 301_234).await;
    let b2 = seed_bar(&db, trade, party, "L2", None, 299_500).await;
    let b3 = seed_bar(&db, trade, party, "L3", Some("SB-3"), 300_000).await;
    allocate(&db, b1, trade, "COMMITTED").await;
    allocate(&db, b2, trade, "COMMITTED").await;
    allocate(&db, b3, trade, "REVERSED").await;

    let res = send(addr, "GET", &path, &[], "").await;
    assert_eq!(res.status, 200, "GET trade: {}", res.body);
    let body = json(&res);
    assert_eq!(body["peti_count"], serde_json::json!(3), "{}", res.body);
    assert_eq!(
        body["allotted_bars"],
        serde_json::json!([
            {"bar_id": b1, "bar_no": "SB-1", "weight": {"value": "301234", "unit_code": "kg"}},
            {"bar_id": b2, "weight": {"value": "299500", "unit_code": "kg"}},
        ]),
        "{}",
        res.body
    );
    let bars = body["allotted_bars"].as_array().unwrap();
    assert!(
        !bars.iter().any(|b| b["bar_id"] == serde_json::json!(b3)),
        "REVERSED bar listed: {}",
        res.body
    );

    let res = send(addr, "GET", "/v1/trades/999999", &[], "").await;
    assert_eq!(
        (res.status, res.code_num()),
        (404, Some(1003)),
        "{}",
        res.body
    );
    stop(app, db).await;
}

/// The app booted by `common::pg_app` on a fresh `full_db` schema (every `contracts/sql` file;
/// `SeqLedger` in `Deps`), with legal entities 1 and 2 seeded for the party and `gst-cos` writes;
/// `None` (and `SKIP db`) without a test database.
async fn trades_app(name: &str) -> Option<(TestApp, TestDb)> {
    let db = {
        let _one = SETUP.lock().await;
        full_db(name).await?
    };
    let mut c = db.connect().await;
    let ids: Vec<i64> = sqlx::query_scalar(
        "INSERT INTO legal_entity (name, gstin) VALUES ('Own', '24AAAAA0000A1Z5'), \
         ('Other', '27AAAAA0000A1Z5') RETURNING id",
    )
    .fetch_all(&mut c)
    .await
    .unwrap();
    assert_eq!(ids, [1, 2]);
    Some((pg_app(&db, 1).await, db))
}

/// One `full_db` set-up at a time in this binary: the `contracts/sql` grants of two schemas racing
/// on the shared catalog fail with "tuple concurrently updated".
static SETUP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Stops the app, checks the exit code and drops the schema.
async fn stop(app: TestApp, db: TestDb) {
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}

/// `GET path` on a connection left open: the connection and the response head, once the body's
/// first frame (`retry: 2000`) is in (wall time, bounded). An SSE stream does not end, so this never
/// reads to EOF.
async fn open_stream(addr: SocketAddr, path: &str) -> (TcpStream, String) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req = format!("GET {path} HTTP/1.1\r\nHost: test\r\n\r\n");
    s.write_all(req.as_bytes()).await.unwrap();
    let mut text = String::new();
    let mut buf = [0u8; 1024];
    let first = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some((_, body)) = text.split_once("\r\n\r\n")
                && let Some((_, frame)) = body.split_once("\r\n")
                && frame.len() >= RETRY.len()
            {
                return frame.starts_with(RETRY);
            }
            let n = s.read(&mut buf).await.unwrap();
            assert!(n > 0, "{path} closed before its first frame: {text}");
            text.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{path}: no first frame within 10 s: {text}"));
    assert!(first, "{path}: first frame is not {RETRY:?}: {text}");
    let head = text
        .split_once("\r\n\r\n")
        .map_or("", |(h, _)| h)
        .to_owned();
    (s, head)
}

/// The first SSE frame (04-lld/00-contracts-api §1).
const RETRY: &str = "retry: 2000\n\n";

// ------------------------------------------------------- CR-179 UI save row (ui_save)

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
    m.rows.lock().unwrap().clone()
}

fn saved_trade(id: i64, version: i32) -> Trade {
    let body = TradeCreate::new(
        Side::Sell,
        PricingType::FixedMcx,
        "local",
        PartyId::new(1),
        CommodityId::new(1),
        UnitQty::new(Qty::from_e4(10_0000), "kg"),
    );
    Trade::new(
        TradeId::new(id),
        "T-1",
        Version::new(version),
        ReallotState::Pending,
        body,
    )
}

/// `StampTrades` over a mock whose `edit` takes 7 ms of `clock` and answers `edited`.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock closures return it.
#[allow(clippy::result_large_err)]
fn stamped(
    clock: &Arc<toolaah_clock::FakeClock>,
    edited: Result<Trade, Error>,
    metrics: &Arc<RecMetrics>,
    book: &Arc<StampBook>,
) -> StampTrades {
    let mut inner = MockTradeService::new();
    let c = clock.clone();
    inner.expect_edit().returning(move |_, _, _, _| {
        c.advance(Duration::from_millis(7));
        edited.clone()
    });
    inner
        .expect_cancel()
        .returning(|_, id, v| Ok(saved_trade(id.get(), v.get())));
    StampTrades::new(
        Arc::new(inner),
        clock.clone(),
        book.clone(),
        Some(metrics.clone() as Arc<dyn Metrics>),
    )
}

fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

/// CR-179: `edit` writes one `ui_save` row, t2 <= t5 and t5 == t6 == t_commit, and puts
/// (trade, version) -> t_commit in the book; `cancel` passes through with no row.
#[tokio::test]
async fn cr179_edit_writes_one_ui_save_row() {
    let clock = clock();
    clock.advance(Duration::from_millis(5));
    let metrics = Arc::new(RecMetrics {
        mode: MetricsMode::Ok,
        rows: Mutex::new(Vec::new()),
    });
    let book = Arc::new(StampBook::new());
    let svc = stamped(&clock, Ok(saved_trade(41, 3)), &metrics, &book);
    let got = svc
        .edit(
            &ctx(),
            TradeId::new(41),
            Version::new(2),
            TradePatch::default(),
        )
        .await
        .unwrap();
    assert_eq!((got.id, got.version), (TradeId::new(41), Version::new(3)));
    let rows = drained(&metrics).await;
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!((row.path.as_str(), row.outcome.as_str()), ("ui_save", "ok"));
    assert_eq!(
        (row.t2, row.t5),
        (Some(5_000), Some(12_000)),
        "monotonic µs"
    );
    assert!(row.t2 <= row.t5);
    assert_eq!(row.t6, row.t5);
    assert_eq!(row.t_commit, row.t5);
    assert_eq!(
        (row.t0, row.t1, row.t3, row.t4, row.t7),
        (None, None, None, None, None)
    );
    let now = clock.monotonic();
    assert_eq!(
        book.take_commit(TradeId::new(41), Version::new(3), now),
        Some(now),
        "the reallot worker finds the save's commit"
    );

    svc.cancel(&ctx(), TradeId::new(41), Version::new(3))
        .await
        .unwrap();
    assert_eq!(drained(&metrics).await.len(), 1, "cancel writes no row");
}

/// CR-179: a failed `edit` writes an `error` row and leaves nothing in the book.
#[tokio::test]
async fn cr179_failed_edit_writes_an_error_row() {
    let clock = clock();
    let metrics = Arc::new(RecMetrics {
        mode: MetricsMode::Ok,
        rows: Mutex::new(Vec::new()),
    });
    let book = Arc::new(StampBook::new());
    let stale = Error::new(ErrorCode::VersionStale, "stale");
    let svc = stamped(&clock, Err(stale.clone()), &metrics, &book);
    let got = svc
        .edit(
            &ctx(),
            TradeId::new(42),
            Version::new(1),
            TradePatch::default(),
        )
        .await;
    assert_eq!(got, Err(stale), "the error passes unchanged");
    let rows = drained(&metrics).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].path.as_str(), rows[0].outcome.as_str()),
        ("ui_save", "error")
    );
    assert!(book.is_empty());
}

/// CR-179 failure rule: a `Metrics` that answers `Err`, or never answers, leaves the edit's result
/// as it is, within 1 s of test time.
#[tokio::test]
async fn cr179_metrics_err_or_stall_never_holds_the_edit() {
    for mode in [MetricsMode::Err, MetricsMode::Never] {
        let clock = clock();
        let metrics = Arc::new(RecMetrics {
            mode,
            rows: Mutex::new(Vec::new()),
        });
        let book = Arc::new(StampBook::new());
        let svc = stamped(&clock, Ok(saved_trade(43, 2)), &metrics, &book);
        let ctx = ctx();
        let edit = svc.edit(
            &ctx,
            TradeId::new(43),
            Version::new(1),
            TradePatch::default(),
        );
        let got = tokio::time::timeout(Duration::from_secs(1), edit)
            .await
            .expect("the edit returns within 1 s")
            .unwrap();
        assert_eq!(got, saved_trade(43, 2), "the result is unchanged");
        assert_eq!(drained(&metrics).await.len(), 1, "the row was tried once");
    }
}

/// True when `n` holds a wake (taking it).
fn woken(n: &tokio::sync::Notify) -> bool {
    std::pin::pin!(n.notified()).enable()
}

/// `StampTrades` over a mock whose every method answers `Ok` (`edit` answers `edited`) and
/// records in `early` a wake already sent when the inner call runs; the wake is `wake`.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock closures return it.
#[allow(clippy::result_large_err)]
fn waking(
    wake: &Arc<tokio::sync::Notify>,
    early: &Arc<Mutex<Vec<&'static str>>>,
    edited: Result<Trade, Error>,
) -> StampTrades {
    let mut inner = MockTradeService::new();
    let seen = |name: &'static str| {
        let (wake, early) = (wake.clone(), early.clone());
        move || {
            if woken(&wake) {
                early.lock().unwrap().push(name);
            }
        }
    };
    let f = seen("create");
    inner.expect_create().returning(move |_, _| {
        f();
        Ok(saved_trade(41, 1))
    });
    let f = seen("edit");
    inner.expect_edit().returning(move |_, _, _, _| {
        f();
        edited.clone()
    });
    let f = seen("side_fix");
    inner.expect_side_fix().returning(move |_, id, v, _| {
        f();
        Ok(saved_trade(id.get(), v.get() + 1))
    });
    let f = seen("total");
    inner.expect_total().returning(move |_, id, v, _| {
        f();
        Ok(saved_trade(id.get(), v.get() + 1))
    });
    let f = seen("more");
    inner.expect_more().returning(move |_, _, _| {
        f();
        Ok(saved_trade(44, 1))
    });
    inner
        .expect_fix()
        .returning(|_, id, v, _| Ok(saved_trade(id.get(), v.get() + 1)));
    inner
        .expect_cancel()
        .returning(|_, id, v| Ok(saved_trade(id.get(), v.get() + 1)));
    StampTrades::new(Arc::new(inner), clock(), Arc::new(StampBook::new()), None)
        .with_wake(wake.clone())
}

/// CR-185: each successful create, edit, side_fix, total and more wakes the injected `Notify`,
/// and the wake is not there while the inner call runs.
#[tokio::test]
async fn cr185_saves_wake_after_the_inner_call() {
    let wake = Arc::new(tokio::sync::Notify::new());
    let early = Arc::new(Mutex::new(Vec::new()));
    let svc = waking(&wake, &early, Ok(saved_trade(41, 2)));
    let (c, id) = (ctx(), TradeId::new(41));

    let body = TradeCreate::new(
        Side::Sell,
        PricingType::FixedMcx,
        "local",
        PartyId::new(1),
        CommodityId::new(1),
        UnitQty::new(Qty::from_e4(10_0000), "kg"),
    );
    svc.create(&c, body).await.unwrap();
    assert!(woken(&wake), "create");
    svc.edit(&c, id, Version::new(1), TradePatch::default())
        .await
        .unwrap();
    assert!(woken(&wake), "edit");
    svc.side_fix(&c, id, Version::new(2), Side::Buy)
        .await
        .unwrap();
    assert!(woken(&wake), "side_fix");
    svc.total(&c, id, Version::new(3), 2).await.unwrap();
    assert!(woken(&wake), "total");
    svc.more(&c, id, 1).await.unwrap();
    assert!(woken(&wake), "more");
    assert!(
        early.lock().unwrap().is_empty(),
        "{:?}",
        early.lock().unwrap()
    );
}

/// CR-185: a failed edit, a fix and a cancel send no wake.
#[tokio::test]
async fn cr185_failed_edit_fix_and_cancel_send_no_wake() {
    let wake = Arc::new(tokio::sync::Notify::new());
    let early = Arc::new(Mutex::new(Vec::new()));
    let stale = Error::new(ErrorCode::VersionStale, "stale");
    let svc = waking(&wake, &early, Err(stale.clone()));
    let (c, id) = (ctx(), TradeId::new(41));

    let got = svc
        .edit(&c, id, Version::new(1), TradePatch::default())
        .await;
    assert_eq!(got, Err(stale));
    assert!(!woken(&wake), "failed edit");
    svc.fix(&c, id, Version::new(1), Money::from_paise(9_100_000))
        .await
        .unwrap();
    assert!(!woken(&wake), "fix");
    svc.cancel(&c, id, Version::new(2)).await.unwrap();
    assert!(!woken(&wake), "cancel");
}
