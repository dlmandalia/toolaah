//! Trades routes and SSE stream against the hand-written fakes in `fakes.rs`.
#![allow(clippy::result_large_err)]

use std::fs;
use std::path::PathBuf;

use axum::body::{Body, Bytes, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::{Value, json};
use toolaah_api::r#gen::error_code::ErrorCode as WireCode;
use toolaah_api::r#gen::openapi::Problem;
use toolaah_api::routes::trades::{TradeEvent, TradesState, router};
use toolaah_ports::{
    Error, ErrorCode, FieldErr, IstDate, PricingType, ReallotState, Side, Source, TradeCreate,
    TradePatch, UnitQty, WriteCtx,
};
use toolaah_types::{AskId, CommodityId, Money, PartyId, Qty, TradeId, Version};
use tower::ServiceExt;

use crate::fakes::{Call, FakeEvents, FakeReader, FakeService, Harness, fixture_trade};

/// The five routes that need `If-Match`, with a valid body for each.
const EDITS: &[(&str, &str, &str)] = &[
    ("PATCH", "/trades/101", r#"{"premium_paise":"1"}"#),
    ("POST", "/trades/101/fix", r#"{"mcx_paise":"1"}"#),
    ("POST", "/trades/101/cancel", "{}"),
    ("POST", "/trades/101/side-fix", r#"{"side":"sell"}"#),
    ("POST", "/trades/101/premium", r#"{"premium_paise":"1"}"#),
];

fn fixture(op: &str, file: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/fixtures/endpoints")
        .join(op)
        .join(file);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn fixture_json(op: &str, file: &str) -> Value {
    serde_json::from_str(&fixture(op, file)).unwrap()
}

/// A write with the default headers (`Idempotency-Key: k1`, `X-Source: ui`).
fn write(method: &str, uri: &str, if_match: Option<&str>, body: &str) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header("Idempotency-Key", "k1")
        .header("X-Source", "ui")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(v) = if_match {
        b = b.header(header::IF_MATCH, v);
    }
    b.body(Body::from(body.to_owned())).unwrap()
}

fn read(uri: &str) -> Request<Body> {
    Request::builder().uri(uri).body(Body::empty()).unwrap()
}

async fn send(state: &TradesState, req: Request<Body>) -> (StatusCode, HeaderMap, Bytes) {
    let resp = router::<TradesState>()
        .with_state(state.clone())
        .oneshot(req)
        .await
        .unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, headers, body)
}

fn problem(headers: &HeaderMap, body: &[u8]) -> Problem {
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "application/problem+json"
    );
    let p: Problem = serde_json::from_slice(body).unwrap();
    assert!(!p.trace_id.is_empty());
    p
}

fn field_paths(p: &Problem) -> Vec<String> {
    p.fields.iter().flatten().map(|f| f.path.clone()).collect()
}

fn ui_ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

fn version_of(t: &toolaah_ports::Trade) -> String {
    t.version.get().to_string()
}

fn ev(seq: i64, state: ReallotState, version: i32) -> TradeEvent {
    TradeEvent::new(seq, TradeId::new(101), state, Version::new(version))
}

#[tokio::test]
async fn at_fr_10_a_missing_if_match_is_428_with_no_call() {
    for (method, uri, body) in EDITS {
        let h = Harness::answering(Ok(fixture_trade()));
        let (status, headers, bytes) = send(&h.state, write(method, uri, None, body)).await;
        assert_eq!(status, StatusCode::PRECONDITION_REQUIRED, "{method} {uri}");
        let p = problem(&headers, &bytes);
        assert_eq!(
            serde_json::to_value(p.code).unwrap(),
            json!("PRECONDITION_REQUIRED")
        );
        assert_eq!(p.code_num, 1006);
        assert_eq!(p.status, 428);
        assert!(h.service.calls().is_empty(), "{method} {uri}");
        assert!(h.reader.calls().is_empty());
        assert!(h.events.calls().is_empty());
    }
}

#[tokio::test]
async fn at_fr_10_a_stale_if_match_is_409_after_one_edit() {
    let h = Harness::answering(Err(Error::new(ErrorCode::VersionStale, "stale")));
    let (status, headers, bytes) = send(
        &h.state,
        write(
            "PATCH",
            "/trades/101",
            Some("2"),
            r#"{"premium_paise":"1"}"#,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let p = problem(&headers, &bytes);
    assert_eq!(p.code_num, 2001);
    assert_eq!(p.r#type, "urn:toolaah:err:VERSION_STALE");
    assert_eq!(p.title, "VERSION_STALE");
    assert_eq!(p.detail.as_deref(), Some("stale"));
    let mut patch = TradePatch::default();
    patch.premium_paise = Some(Money::from_paise(1));
    assert_eq!(
        h.service.calls(),
        vec![Call::Edit(
            ui_ctx(),
            TradeId::new(101),
            Version::new(2),
            patch
        )]
    );
    assert!(h.reader.calls().is_empty());
    assert!(h.events.calls().is_empty());
}

#[tokio::test]
async fn at_fr_10_a_if_match_forms() {
    let h = Harness::answering(Ok(fixture_trade()));
    let (status, _, _) = send(
        &h.state,
        write("POST", "/trades/101/cancel", Some("\"3\""), ""),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        h.service.calls(),
        vec![Call::Cancel(ui_ctx(), TradeId::new(101), Version::new(3))]
    );

    for bad in ["abc", "W/\"3\"", "-1", "99999999999", "\"3"] {
        let h = Harness::answering(Ok(fixture_trade()));
        let (status, headers, bytes) =
            send(&h.state, write("POST", "/trades/101/cancel", Some(bad), "")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        let p = problem(&headers, &bytes);
        assert_eq!(p.code_num, 1001);
        assert_eq!(field_paths(&p), vec!["If-Match"]);
        assert!(h.service.calls().is_empty());
    }
}

#[tokio::test]
async fn at_fr_30_a_patch_reaches_edit_with_all_14_fields() {
    let h = Harness::answering(Ok(fixture_trade()));
    let body = json!({
        "side": "sell",
        "pricing_type": "SPOT_USD",
        "trade_type": "spot",
        "counterparty_id": 8,
        "commodity_id": 2,
        "qty": {"value": "-123", "unit_code": "g"},
        "premium_paise": "11",
        "mcx_paise": "12",
        "gst_incl_price_paise": "13",
        "duty_inr_per_unit_paise": "14",
        "spot_usd_oz_e4": "15",
        "spot_prem_usd_oz_e4": "16",
        "fx_usd_inr_e4": "9223372036854775807",
        "promised_date": "2028-02-29"
    });
    let (status, _, _) = send(
        &h.state,
        write("PATCH", "/trades/101", Some("2"), &body.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let mut want = TradePatch::default();
    want.side = Some(Side::Sell);
    want.pricing_type = Some(PricingType::SpotUsd);
    want.trade_type = Some("spot".into());
    want.counterparty_id = Some(PartyId::new(8));
    want.commodity_id = Some(CommodityId::new(2));
    want.qty = Some(UnitQty::new(Qty::from_e4(-123), "g"));
    want.premium_paise = Some(Money::from_paise(11));
    want.mcx_paise = Some(Money::from_paise(12));
    want.gst_incl_price_paise = Some(Money::from_paise(13));
    want.duty_inr_per_unit_paise = Some(Money::from_paise(14));
    want.spot_usd_oz_e4 = Some(15);
    want.spot_prem_usd_oz_e4 = Some(16);
    want.fx_usd_inr_e4 = Some(i64::MAX);
    want.promised_date = Some(IstDate {
        year: 2028,
        month: 2,
        day: 29,
    });
    assert_eq!(
        h.service.calls(),
        vec![Call::Edit(
            ui_ctx(),
            TradeId::new(101),
            Version::new(2),
            want
        )]
    );
}

#[tokio::test]
async fn at_fr_30_a_patch_fixture_round_trips() {
    let mut t = fixture_trade();
    t.version = Version::new(3);
    t.qty = UnitQty::new(Qty::from_e4(600_000), "kg");
    t.premium_paise = Some(Money::from_paise(45_000));
    t.reallot_state = ReallotState::Pending;
    let h = Harness::answering(Ok(t));
    let (status, headers, bytes) = send(
        &h.state,
        write(
            "PATCH",
            "/trades/101",
            Some("2"),
            &fixture("patchTrade", "request.json"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers.get(header::ETAG).unwrap(), "3");
    let got: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(got, fixture_json("patchTrade", "response.json"));

    let mut want = TradePatch::default();
    want.qty = Some(UnitQty::new(Qty::from_e4(600_000), "kg"));
    want.premium_paise = Some(Money::from_paise(45_000));
    assert_eq!(
        h.service.calls(),
        vec![Call::Edit(
            ui_ctx(),
            TradeId::new(101),
            Version::new(2),
            want
        )]
    );
}

#[tokio::test]
async fn at_nfr_2_a_patch_answers_pending_without_waiting() {
    let mut t = fixture_trade();
    t.version = Version::new(3);
    t.reallot_state = ReallotState::Pending;
    let h = Harness::answering(Ok(t));
    let (status, headers, bytes) = send(
        &h.state,
        write(
            "PATCH",
            "/trades/101",
            Some("2"),
            r#"{"premium_paise":"7"}"#,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers.get(header::ETAG).unwrap(), "3");
    let got: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(got["reallot_state"], "PENDING");
    assert_eq!(got["version"], 3);
    assert_eq!(h.service.calls().len(), 1);
    assert!(h.reader.calls().is_empty());
    assert!(h.events.calls().is_empty());
}

#[tokio::test]
async fn trades_implements_port_against_mock() {
    let id = TradeId::new(101);
    let v2 = Version::new(2);
    let base = fixture_trade();

    // createTrade: 201, body and DTO from the fixture.
    let h = Harness::answering(Ok(base.clone()));
    let req = write(
        "POST",
        "/trades",
        None,
        &fixture("createTrade", "request.json"),
    );
    let (status, headers, bytes) = send(&h.state, req).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "application/json"
    );
    assert_eq!(headers.get(header::ETAG).unwrap(), "2");
    let got: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(got, fixture_json("createTrade", "response.json"));
    let mut create = TradeCreate::new(
        Side::Buy,
        PricingType::FixedMcx,
        "standard",
        PartyId::new(7),
        CommodityId::new(1),
        UnitQty::new(Qty::from_e4(300_000), "kg"),
    );
    create.premium_paise = Some(Money::from_paise(50_000));
    create.mcx_paise = Some(Money::from_paise(15_016_900));
    create.promised_date = Some(IstDate {
        year: 2026,
        month: 12,
        day: 1,
    });
    assert_eq!(h.service.calls(), vec![Call::Create(ui_ctx(), create)]);

    // getTrade: 200 from the reader.
    let h = Harness::answering(Ok(base.clone()));
    let (status, headers, bytes) = send(&h.state, read("/trades/101")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers.get(header::ETAG).unwrap(), "2");
    let got: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(got, fixture_json("getTrade", "response.json"));
    assert_eq!(h.reader.calls(), vec![id]);
    assert!(h.service.calls().is_empty());

    // The five edits: (operationId, method, uri, trade the fake returns, expected call).
    let mut patched = base.clone();
    patched.version = Version::new(3);
    patched.qty = UnitQty::new(Qty::from_e4(600_000), "kg");
    patched.premium_paise = Some(Money::from_paise(45_000));
    patched.reallot_state = ReallotState::Pending;
    let mut patch = TradePatch::default();
    patch.qty = Some(UnitQty::new(Qty::from_e4(600_000), "kg"));
    patch.premium_paise = Some(Money::from_paise(45_000));

    let mut fixed = base.clone();
    fixed.version = Version::new(3);
    fixed.mcx_paise = Some(Money::from_paise(15_100_000));

    let mut cancelled = base.clone();
    cancelled.version = Version::new(3);

    let mut sided = base.clone();
    sided.version = Version::new(3);
    sided.side = Side::Sell;

    let mut premium = base.clone();
    premium.version = Version::new(3);
    premium.premium_paise = Some(Money::from_paise(60_000));
    let mut premium_patch = TradePatch::default();
    premium_patch.premium_paise = Some(Money::from_paise(60_000));

    let cases = [
        (
            "patchTrade",
            "PATCH",
            "/trades/101",
            patched,
            Call::Edit(ui_ctx(), id, v2, patch),
        ),
        (
            "fixTrade",
            "POST",
            "/trades/101/fix",
            fixed,
            Call::Fix(ui_ctx(), id, v2, Money::from_paise(15_100_000)),
        ),
        (
            "cancelTrade",
            "POST",
            "/trades/101/cancel",
            cancelled,
            Call::Cancel(ui_ctx(), id, v2),
        ),
        (
            "sideFixTrade",
            "POST",
            "/trades/101/side-fix",
            sided,
            Call::SideFix(ui_ctx(), id, v2, Side::Sell),
        ),
        (
            "setTradePremium",
            "POST",
            "/trades/101/premium",
            premium,
            Call::Edit(ui_ctx(), id, v2, premium_patch),
        ),
    ];
    for (op, method, uri, trade, call) in cases {
        let h = Harness::answering(Ok(trade));
        let req = write(method, uri, Some("2"), &fixture(op, "request.json"));
        let (status, headers, bytes) = send(&h.state, req).await;
        assert_eq!(status, StatusCode::OK, "{op}");
        assert_eq!(headers.get(header::ETAG).unwrap(), "3", "{op}");
        let got: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(got, fixture_json(op, "response.json"), "{op}");
        assert_eq!(h.service.calls(), vec![call], "{op}");
        assert!(h.reader.calls().is_empty(), "{op}");
    }

    // streamTradeEvents: 200 text/event-stream; the data line equals the fixture.
    let h = Harness::new(
        FakeService::new(Ok(base.clone())),
        FakeReader::new(Ok(base)),
        FakeEvents::new(vec![ev(9, ReallotState::Done, 3)]),
    );
    let (status, headers, bytes) = send(&h.state, read("/trades/101/events")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "text/event-stream"
    );
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let data = text.lines().find_map(|l| l.strip_prefix("data: ")).unwrap();
    let got: Value = serde_json::from_str(data).unwrap();
    assert_eq!(got, fixture_json("streamTradeEvents", "response.json"));
}

#[tokio::test]
async fn trades_errors_typed_zero_writes() {
    for &code in ErrorCode::ALL {
        let mut err = Error::new(code, "port said no");
        err.fields.push(FieldErr::new("qty", "range"));
        err.ask_id = Some(AskId::new(42));
        let h = Harness::answering(Err(err));
        let (status, headers, bytes) = send(
            &h.state,
            write(
                "PATCH",
                "/trades/101",
                Some("2"),
                r#"{"premium_paise":"1"}"#,
            ),
        )
        .await;
        let p = problem(&headers, &bytes);
        let wire = WireCode::ALL
            .iter()
            .find(|c| **c as u16 == code.num())
            .unwrap();
        match wire.http() {
            Some(http) => {
                assert_eq!(status.as_u16(), http, "{code}");
                assert_eq!(p.status, i64::from(http));
                assert_eq!(p.code_num, i64::from(code.num()));
                assert_eq!(p.title, code.as_str());
                assert_eq!(p.r#type, format!("urn:toolaah:err:{code}"));
                assert_eq!(field_paths(&p), vec!["qty"]);
                assert_eq!(p.ask_id.as_deref(), Some("42"));
            }
            None => {
                assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{code}");
                assert_eq!(p.code_num, 9001);
                assert_eq!(p.r#type, "urn:toolaah:err:INTERNAL");
            }
        }
        if matches!(code.num(), 3001 | 3004) {
            assert_eq!(p.retry_after_ms, Some(1000), "{code}");
        } else {
            assert_eq!(p.retry_after_ms, None, "{code}");
        }
        assert_eq!(h.service.calls().len(), 1, "{code}");
        assert!(h.reader.calls().is_empty(), "{code}");
        assert!(h.events.calls().is_empty(), "{code}");
    }

    // A reader error is passed through with no follow-up call.
    let h = Harness::answering(Err(Error::new(ErrorCode::NotFound, "no trade")));
    let (status, headers, bytes) = send(&h.state, read("/trades/7")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(problem(&headers, &bytes).code_num, 1003);
    assert_eq!(h.reader.calls(), vec![TradeId::new(7)]);
    assert!(h.service.calls().is_empty());

    // Request validation: 422/1001 naming the field, and no port call.
    let create = fixture("createTrade", "request.json");
    let mut no_key = write("POST", "/trades", None, &create);
    no_key.headers_mut().remove("Idempotency-Key");
    let mut bad_source = write("POST", "/trades", None, &create);
    bad_source
        .headers_mut()
        .insert("X-Source", "system".parse().unwrap());
    let mut neither = write("POST", "/trades", None, &create);
    neither.headers_mut().remove("Idempotency-Key");
    neither.headers_mut().remove("X-Source");
    let cases: Vec<(Request<Body>, Vec<&str>)> = vec![
        (no_key, vec!["Idempotency-Key"]),
        (bad_source, vec!["X-Source"]),
        (neither, vec!["Idempotency-Key", "X-Source"]),
        (
            write(
                "PATCH",
                "/trades/abc",
                Some("2"),
                r#"{"premium_paise":"1"}"#,
            ),
            vec!["id"],
        ),
        (read("/trades/1.5"), vec!["id"]),
        (read("/trades/x/events"), vec!["id"]),
        (
            write("PATCH", "/trades/101", Some("2"), r#"{"colour":"red"}"#),
            vec!["colour"],
        ),
        (
            write(
                "PATCH",
                "/trades/101",
                Some("2"),
                r#"{"premium_paise":"12.5"}"#,
            ),
            vec!["premium_paise"],
        ),
        (
            write(
                "PATCH",
                "/trades/101",
                Some("2"),
                r#"{"premium_paise":125}"#,
            ),
            vec!["premium_paise"],
        ),
        (
            write(
                "PATCH",
                "/trades/101",
                Some("2"),
                r#"{"qty":{"value":"x","unit_code":"kg"}}"#,
            ),
            vec!["qty.value"],
        ),
        (
            write("PATCH", "/trades/101", Some("2"), r#"{"side":"up"}"#),
            vec!["side"],
        ),
        (
            write(
                "PATCH",
                "/trades/101",
                Some("2"),
                r#"{"promised_date":"2027-02-29"}"#,
            ),
            vec!["promised_date"],
        ),
        (
            write("PATCH", "/trades/101", Some("2"), "{not json"),
            vec!["body"],
        ),
        (
            write("POST", "/trades", None, r#"{"side":"buy"}"#),
            vec![
                "commodity_id",
                "counterparty_id",
                "pricing_type",
                "qty",
                "trade_type",
            ],
        ),
        (
            write("POST", "/trades/101/fix", Some("2"), "{}"),
            vec!["mcx_paise"],
        ),
        (
            write("POST", "/trades/101/cancel", Some("2"), r#"{"why":"x"}"#),
            vec!["why"],
        ),
        (
            write(
                "POST",
                "/trades/101/side-fix",
                Some("2"),
                r#"{"side":"buy","x":1}"#,
            ),
            vec!["x"],
        ),
    ];
    for (req, want) in cases {
        let what = format!("{} {}", req.method(), req.uri());
        let h = Harness::answering(Ok(fixture_trade()));
        let (status, headers, bytes) = send(&h.state, req).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{what}");
        let p = problem(&headers, &bytes);
        assert_eq!(p.code_num, 1001, "{what}");
        let mut got = field_paths(&p);
        got.sort();
        assert_eq!(got, want, "{what}");
        assert!(h.service.calls().is_empty(), "{what}");
        assert!(h.reader.calls().is_empty(), "{what}");
        assert!(h.events.calls().is_empty(), "{what}");
    }
}

#[tokio::test]
async fn trades_write_ctx_from_headers() {
    let h = Harness::answering(Ok(fixture_trade()));
    let mut req = write("POST", "/trades/101/cancel", Some("2"), "");
    let hs = req.headers_mut();
    hs.insert("X-Source", "wa".parse().unwrap());
    hs.insert("X-Actor", "919800000000".parse().unwrap());
    hs.insert("X-Msg-Id", "wamid.1".parse().unwrap());
    hs.insert("X-Parse", "code".parse().unwrap());
    hs.insert("X-Elapsed-Ms", "12".parse().unwrap());
    hs.insert("X-Budget-Ms", "400".parse().unwrap());
    let (status, _, _) = send(&h.state, req).await;
    assert_eq!(status, StatusCode::OK);
    let mut ctx = WriteCtx::new(Source::Wa, "919800000000");
    ctx.msg_id = Some("wamid.1".into());
    assert_eq!(
        h.service.calls(),
        vec![Call::Cancel(ctx, TradeId::new(101), Version::new(2))]
    );

    // No X-Actor: the actor is the X-Source value.
    let h = Harness::answering(Ok(fixture_trade()));
    let mut req = write("POST", "/trades/101/cancel", Some("2"), "{}");
    req.headers_mut().insert("X-Source", "wa".parse().unwrap());
    send(&h.state, req).await;
    assert_eq!(
        h.service.calls(),
        vec![Call::Cancel(
            WriteCtx::new(Source::Wa, "wa"),
            TradeId::new(101),
            Version::new(2)
        )]
    );
}

#[tokio::test]
async fn trades_sse_frames_and_last_event_id_replay() {
    let h = Harness::new(
        FakeService::new(Ok(fixture_trade())),
        FakeReader::new(Ok(fixture_trade())),
        FakeEvents::new(vec![
            ev(5, ReallotState::Pending, 2),
            ev(6, ReallotState::Pending, 3),
            ev(7, ReallotState::Done, 4),
        ]),
    );
    let req = Request::builder()
        .uri("/trades/101/events")
        .header("Last-Event-ID", "101:5")
        .body(Body::empty())
        .unwrap();
    let (status, headers, bytes) = send(&h.state, req).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "text/event-stream"
    );
    assert_eq!(headers.get(header::CACHE_CONTROL).unwrap(), "no-cache");
    assert_eq!(h.events.calls(), vec![(TradeId::new(101), Some(5))]);
    let want = concat!(
        "retry: 2000\n\n",
        "event: reallot\nid: 101:6\n",
        "data: {\"reallot_state\":\"PENDING\",\"trade_id\":101,\"version\":3}\n\n",
        "event: reallot\nid: 101:7\n",
        "data: {\"reallot_state\":\"DONE\",\"trade_id\":101,\"version\":4}\n\n",
    );
    assert_eq!(String::from_utf8(bytes.to_vec()).unwrap(), want);
    assert!(h.service.calls().is_empty());
    assert!(h.reader.calls().is_empty());
}

#[tokio::test]
async fn trades_sse_last_event_id_ignored_when_bad_or_other_trade() {
    for last in [
        None,
        Some("102:5"),
        Some("abc"),
        Some("101:"),
        Some("101:x"),
    ] {
        let h = Harness::new(
            FakeService::new(Ok(fixture_trade())),
            FakeReader::new(Ok(fixture_trade())),
            FakeEvents::new(vec![ev(1, ReallotState::Done, 2)]),
        );
        let mut b = Request::builder().uri("/trades/101/events");
        if let Some(v) = last {
            b = b.header("Last-Event-ID", v);
        }
        let (status, _, bytes) = send(&h.state, b.body(Body::empty()).unwrap()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            h.events.calls(),
            vec![(TradeId::new(101), None)],
            "{last:?}"
        );
        assert!(
            String::from_utf8(bytes.to_vec())
                .unwrap()
                .contains("id: 101:1\n")
        );
    }
}

#[tokio::test]
async fn trades_sse_subscribe_not_found_is_404() {
    let h = Harness::new(
        FakeService::new(Ok(fixture_trade())),
        FakeReader::new(Ok(fixture_trade())),
        FakeEvents::failing(Error::new(ErrorCode::NotFound, "no trade 9")),
    );
    let (status, headers, bytes) = send(&h.state, read("/trades/9/events")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let p = problem(&headers, &bytes);
    assert_eq!(p.code_num, 1003);
    assert_eq!(h.events.calls(), vec![(TradeId::new(9), None)]);
    assert!(h.service.calls().is_empty());
    assert!(h.reader.calls().is_empty());
}

#[tokio::test]
async fn trades_sse_cap_33rd_stream_is_busy() {
    let h = Harness::new(
        FakeService::new(Ok(fixture_trade())),
        FakeReader::new(Ok(fixture_trade())),
        FakeEvents::holding(),
    );
    let app = router::<TradesState>().with_state(h.state.clone());
    let mut open = Vec::new();
    for _ in 0..32 {
        let resp = app
            .clone()
            .oneshot(read("/trades/101/events"))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        open.push(resp);
    }
    assert_eq!(h.events.calls().len(), 32);

    let (status, headers, bytes) = send(&h.state, read("/trades/101/events")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let p = problem(&headers, &bytes);
    assert_eq!(p.code_num, 3004);
    assert_eq!(p.retry_after_ms, Some(1000));
    assert_eq!(h.events.calls().len(), 32, "no subscribe for the 33rd");

    drop(open.pop());
    let resp = app.oneshot(read("/trades/101/events")).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(h.events.calls().len(), 33);
}

#[tokio::test]
async fn trades_sse_failed_subscribe_releases_permit() {
    let h = Harness::new(
        FakeService::new(Ok(fixture_trade())),
        FakeReader::new(Ok(fixture_trade())),
        FakeEvents::failing(Error::new(ErrorCode::NotFound, "gone")),
    );
    for _ in 0..40 {
        let (status, _, _) = send(&h.state, read("/trades/101/events")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    assert_eq!(h.events.calls().len(), 40);
}

#[tokio::test]
async fn trades_etag_matches_returned_version() {
    let mut t = fixture_trade();
    t.version = Version::new(41);
    let h = Harness::answering(Ok(t.clone()));
    let (_, headers, _) = send(&h.state, read("/trades/101")).await;
    assert_eq!(
        headers.get(header::ETAG).unwrap().to_str().unwrap(),
        version_of(&t)
    );
}
