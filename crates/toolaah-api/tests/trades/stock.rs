//! CR-121 getTrade `peti_count` and `allotted_bars` (FR-125; D-604) against `StockReader`, whose
//! stock comes from `toolaah_read::trade_view::build` and so from `toolaah_stock::peti`.

use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::{Value, json};
use toolaah_api::routes::trades::{TradesState, router};
use toolaah_ports::{Commodity, Trade, UnitQty};
use toolaah_read::trade_view::AllottedBar;
use toolaah_types::{BarId, CommodityId, Qty};
use tower::ServiceExt;

use crate::fakes::{FakeEvents, FakeReader, FakeService, StockReader, fixture_trade, gold, silver};

/// `fixture_trade` (id 101, version 2) as `qty` (1e-4) of `commodity`.
fn trade_of(commodity: &Commodity, qty: i64) -> Trade {
    let mut t = fixture_trade();
    t.commodity_id = CommodityId::new(commodity.id.get());
    t.qty = UnitQty::new(Qty::from_e4(qty), commodity.base_unit.clone());
    t
}

/// State with `reader` and a service that answers `trade` to every write.
fn state_with(reader: StockReader, trade: Trade) -> TradesState {
    TradesState::new(
        Arc::new(FakeService::new(Ok(trade))),
        Arc::new(reader),
        Arc::new(FakeEvents::new(Vec::new())),
    )
}

async fn send(state: &TradesState, req: Request<Body>) -> (StatusCode, HeaderMap, Value) {
    let resp = router::<TradesState>()
        .with_state(state.clone())
        .oneshot(req)
        .await
        .unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, headers, serde_json::from_slice(&body).unwrap())
}

async fn get(state: &TradesState) -> (StatusCode, HeaderMap, Value) {
    let req = Request::builder()
        .uri("/trades/101")
        .body(Body::empty())
        .unwrap();
    send(state, req).await
}

fn write(method: &str, uri: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("Idempotency-Key", "k1")
        .header("X-Source", "ui")
        .header(header::IF_MATCH, "2")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

fn bar(id: i64, bar_no: Option<&str>, e4: i64) -> AllottedBar {
    AllottedBar {
        bar_id: BarId::new(id),
        bar_no: bar_no.map(str::to_owned),
        weight: UnitQty::new(Qty::from_e4(e4), "kg"),
    }
}

#[tokio::test]
async fn cr_121_get_trade_silver_peti_count_is_ceil_kg_over_30() {
    for (qty, want) in [(300_000, 1), (300_010, 2), (9_550_000, 32)] {
        let reader = StockReader::new(trade_of(&silver(), qty), silver());
        let state = state_with(reader.clone(), trade_of(&silver(), qty));
        let (status, headers, body) = get(&state).await;
        assert_eq!(status, StatusCode::OK, "qty {qty}");
        assert_eq!(headers.get(header::ETAG).unwrap(), "2");
        assert_eq!(
            headers.get(header::CONTENT_TYPE).unwrap(),
            "application/json"
        );
        assert_eq!(body["peti_count"], json!(want), "qty {qty}");
        assert_eq!(body["qty"]["value"], json!(qty.to_string()));
        assert_eq!(body["allotted_bars"], json!([]));
        assert_eq!(reader.calls().len(), 1, "one reader call per GET");
    }
}

#[tokio::test]
async fn cr_121_get_trade_gold_has_no_peti_count_key() {
    let reader = StockReader::new(trade_of(&gold(), 1_000_000), gold());
    let state = state_with(reader.clone(), trade_of(&gold(), 1_000_000));
    let (status, _, body) = get(&state).await;
    assert_eq!(status, StatusCode::OK);
    let obj = body.as_object().unwrap();
    assert!(!obj.contains_key("peti_count"), "{body}");
    assert_eq!(body["allotted_bars"], json!([]));
    assert_eq!(reader.calls().len(), 1);
}

#[tokio::test]
async fn cr_121_get_trade_lists_allotted_bars_after_an_allot() {
    let reader = StockReader::new(trade_of(&silver(), 600_000), silver());
    let state = state_with(reader.clone(), trade_of(&silver(), 600_000));
    let (_, _, before) = get(&state).await;
    assert_eq!(before["allotted_bars"], json!([]));

    reader.allot(bar(11, Some("SB-0011"), 301_234));
    reader.allot(bar(12, None, 299_500));
    let (status, _, after) = get(&state).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        after["allotted_bars"],
        json!([
            {"bar_id": 11, "bar_no": "SB-0011", "weight": {"value": "301234", "unit_code": "kg"}},
            {"bar_id": 12, "weight": {"value": "299500", "unit_code": "kg"}},
        ])
    );
    assert_eq!(after["peti_count"], before["peti_count"]);
    assert_eq!(reader.calls().len(), 2, "one reader call per GET");
}

#[tokio::test]
async fn cr_121_default_get_view_sends_neither_field() {
    let reader = FakeReader::new(Ok(trade_of(&silver(), 300_000)));
    let state = TradesState::new(
        Arc::new(FakeService::new(Ok(fixture_trade()))),
        Arc::new(reader.clone()),
        Arc::new(FakeEvents::new(Vec::new())),
    );
    let (status, headers, body) = get(&state).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers.get(header::ETAG).unwrap(), "2");
    let obj = body.as_object().unwrap();
    assert!(!obj.contains_key("peti_count"), "{body}");
    assert!(!obj.contains_key("allotted_bars"), "{body}");
    assert_eq!(reader.calls().len(), 1);
}

#[tokio::test]
async fn cr_121_write_responses_send_neither_field() {
    let create = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts/fixtures/endpoints/createTrade/request.json"),
    )
    .unwrap();
    let writes = [
        ("POST", "/trades", create.as_str()),
        ("PATCH", "/trades/101", r#"{"premium_paise":"1"}"#),
        ("POST", "/trades/101/fix", r#"{"mcx_paise":"1"}"#),
        ("POST", "/trades/101/cancel", "{}"),
        ("POST", "/trades/101/side-fix", r#"{"side":"sell"}"#),
        ("POST", "/trades/101/premium", r#"{"premium_paise":"1"}"#),
    ];
    for (method, uri, body) in writes {
        let reader = StockReader::new(trade_of(&silver(), 300_000), silver());
        reader.allot(bar(11, Some("SB-0011"), 301_234));
        let state = state_with(reader.clone(), trade_of(&silver(), 300_000));
        let (status, _, got) = send(&state, write(method, uri, body)).await;
        assert!(status.is_success(), "{method} {uri}: {status} {got}");
        let obj = got.as_object().unwrap();
        assert!(!obj.contains_key("peti_count"), "{method} {uri}: {got}");
        assert!(!obj.contains_key("allotted_bars"), "{method} {uri}: {got}");
        assert!(reader.calls().is_empty(), "{method} {uri}: no reader call");
    }
}
