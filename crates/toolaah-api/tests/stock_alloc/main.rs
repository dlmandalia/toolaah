//! U1.61 M25 stock and allotment routes against `MockStockService` / `MockAllocService`
//! (AT-FR-112-a; paths/stock.yaml, paths/alloc.yaml), and the CR-049 `PATCH /bars/{id}` and
//! `GET /allotments/impact` routes.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on every mock closure; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::error::Error as StdError;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::FromRef;
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::{Value, json};
use toolaah_api::routes::{alloc, stock};
use toolaah_ports::{
    AllocService, AllotRun, Bar, BarIn, BarPatch, Error, ErrorCode, FieldErr, ImpactPreview,
    IstDate, MockAllocService, MockStockService, Plan, PlanLine, Source, StockService, TradePatch,
    UnitQty, WriteCtx,
};
use toolaah_types::{BarId, Money, PartyId, Qty, ReceiptId, TradeId, Version};
use tower::ServiceExt;

type TestResult = Result<(), Box<dyn StdError>>;

/// A request-error case: uri, headers, body and an expected `fields[].path`.
type BadCase<'a> = (&'a str, &'a [(&'a str, &'a str)], String, &'a str);

/// The Path B cap: 10 MiB.
const CAP: usize = 10 * 1024 * 1024;

/// Headers of a WA write with every write header set.
const WA: &[(&str, &str)] = &[
    ("Idempotency-Key", "k-1"),
    ("X-Source", "wa"),
    ("X-Actor", "+919800000001"),
    ("X-Msg-Id", "wamid.1"),
];

/// Headers of a UI write with no `X-Actor`.
const UI: &[(&str, &str)] = &[("Idempotency-Key", "k-ui"), ("X-Source", "ui")];

/// Both port mocks behind `FromRef`, as `AppState` in core-bin will be.
#[derive(Clone)]
struct TestState {
    stock: Arc<dyn StockService>,
    alloc: Arc<dyn AllocService>,
}

impl FromRef<TestState> for Arc<dyn StockService> {
    fn from_ref(st: &TestState) -> Self {
        st.stock.clone()
    }
}

impl FromRef<TestState> for Arc<dyn AllocService> {
    fn from_ref(st: &TestState) -> Self {
        st.alloc.clone()
    }
}

/// One response: status, headers and the body as JSON (`Null` when empty).
struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

fn serve(stock_mock: MockStockService, alloc_mock: MockAllocService) -> Router {
    let state = TestState {
        stock: Arc::new(stock_mock),
        alloc: Arc::new(alloc_mock),
    };
    stock::router::<TestState>()
        .merge(alloc::router::<TestState>())
        .with_state(state)
}

async fn send(
    app: &Router,
    uri: &str,
    headers: &[(&str, &str)],
    content_type: Option<&str>,
    body: Vec<u8>,
) -> Result<Reply, Box<dyn StdError>> {
    send_method(app, "POST", uri, headers, content_type, body).await
}

async fn send_method(
    app: &Router,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    content_type: Option<&str>,
    body: Vec<u8>,
) -> Result<Reply, Box<dyn StdError>> {
    let mut req = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    if let Some(ct) = content_type {
        req = req.header(header::CONTENT_TYPE, ct);
    }
    let resp = app.clone().oneshot(req.body(Body::from(body))?).await?;
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await?;
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)?
    };
    Ok(Reply {
        status,
        headers,
        body,
    })
}

async fn send_json(
    app: &Router,
    uri: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<Reply, Box<dyn StdError>> {
    send(
        app,
        uri,
        headers,
        Some("application/json"),
        body.as_bytes().to_vec(),
    )
    .await
}

fn golden(op: &str, file: &str) -> Result<Value, Box<dyn StdError>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/fixtures/endpoints")
        .join(op)
        .join(file);
    Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
}

fn wa_ctx() -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Wa, "+919800000001");
    ctx.msg_id = Some("wamid.1".to_owned());
    ctx
}

fn bar(bar_no: &str, e4: i64) -> BarIn {
    BarIn::new(bar_no, UnitQty::new(Qty::from_e4(e4), "kg"))
}

/// A receipt bar: `bar` plus `brand` and `declared_weight` (kg).
fn receipt_bar(bar_no: &str, e4: i64, brand: &str, declared_e4: i64) -> BarIn {
    let mut b = bar(bar_no, e4);
    b.brand = Some(brand.to_owned());
    b.declared_weight = Some(UnitQty::new(Qty::from_e4(declared_e4), "kg"));
    b
}

fn plan(lines: Vec<PlanLine>) -> Plan {
    let mut plan = Plan::default();
    plan.lines = lines;
    plan
}

fn content_type(reply: &Reply) -> Option<&str> {
    reply
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
}

/// Asserts a problem+json reply with `status`, `code`, `code_num` and `trace_id`.
fn assert_problem(reply: &Reply, status: u16, code: &str, code_num: u16, trace: &str) {
    assert_eq!(reply.status.as_u16(), status, "status of {:?}", reply.body);
    assert_eq!(content_type(reply), Some("application/problem+json"));
    assert_eq!(reply.body.get("code"), Some(&json!(code)));
    assert_eq!(reply.body.get("code_num"), Some(&json!(code_num)));
    assert_eq!(reply.body.get("status"), Some(&json!(status)));
    assert_eq!(reply.body.get("title"), Some(&json!(code)));
    assert_eq!(
        reply.body.get("type"),
        Some(&json!(format!("urn:toolaah:err:{code}")))
    );
    assert_eq!(reply.body.get("trace_id"), Some(&json!(trace)));
}

/// The `fields[].path` values of a problem body.
fn field_paths(reply: &Reply) -> Vec<String> {
    reply
        .body
        .get("fields")
        .and_then(Value::as_array)
        .map(|fields| {
            fields
                .iter()
                .filter_map(|f| f.get("path").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Mocks that fail the test on any port call.
fn no_stock() -> MockStockService {
    let mut mock = MockStockService::new();
    mock.expect_receipt().times(0);
    mock.expect_dup_bar().times(0);
    mock.expect_tolerance().times(0);
    mock.expect_patch_bar().times(0);
    mock
}

fn no_alloc() -> MockAllocService {
    let mut mock = MockAllocService::new();
    mock.expect_commit().times(0);
    mock.expect_path_b().times(0);
    mock.expect_reallot().times(0);
    mock.expect_impact().times(0);
    mock
}

#[tokio::test]
async fn stock_alloc_implements_port_against_mock() -> TestResult {
    let mut stock_mock = MockStockService::new();
    stock_mock
        .expect_receipt()
        .times(1)
        .withf(|ctx, trade_id, bars| {
            *ctx == wa_ctx()
                && *trade_id == TradeId::new(42)
                && *bars == vec![receipt_bar("S-000123", 300012, "MMTC-PAMP", 300000)]
        })
        .returning(|_, _, _| Ok(ReceiptId::new(55)));
    stock_mock
        .expect_dup_bar()
        .times(1)
        .withf(|ctx, id, bars| {
            *ctx == wa_ctx() && *id == BarId::new(9001) && *bars == vec![bar("S-000124", 300008)]
        })
        .returning(|_, _, _| Ok(()));
    let mut alloc_mock = MockAllocService::new();
    let run = AllotRun::new(
        IstDate {
            year: 2026,
            month: 11,
            day: 27,
        },
        PartyId::new(7),
        2,
    );
    alloc_mock
        .expect_commit()
        .times(1)
        .withf(move |ctx, r| *ctx == wa_ctx() && *r == run)
        .returning(|_, _| Ok(Plan::default()));
    let app = serve(stock_mock, alloc_mock);

    let cases = [
        ("createReceipt", "/receipts", "receipt_id"),
        ("markBarSameDistinct", "/bars/9001/same-distinct", "bar_id"),
        ("runAllotment", "/allotments/run", "lines"),
    ];
    for (op, uri, key) in cases {
        let request = golden(op, "request.json")?.to_string();
        let reply = send_json(&app, uri, WA, &request).await?;
        assert_eq!(reply.status, StatusCode::OK, "{op}: {:?}", reply.body);
        assert_eq!(content_type(&reply), Some("application/json"), "{op}");
        let want = golden(op, "response.json")?;
        assert_eq!(reply.body.get(key), want.get(key), "{op}");
        // Only the keys the port can supply; the rest are in contract-gaps.md.
        assert_eq!(reply.body.as_object().map(|o| o.len()), Some(1), "{op}");
    }
    Ok(())
}

#[tokio::test]
async fn stock_alloc_plan_lines_serialize() -> TestResult {
    let mut alloc_mock = MockAllocService::new();
    alloc_mock
        .expect_commit()
        .times(1)
        .withf(|ctx, _| ctx.source == Source::Ui && ctx.actor == "ui" && ctx.msg_id.is_none())
        .returning(|_, _| {
            Ok(plan(vec![
                PlanLine::new(BarId::new(9001), TradeId::new(41), true),
                PlanLine::new(BarId::new(9002), TradeId::new(42), false),
            ]))
        });
    let app = serve(no_stock(), alloc_mock);
    let request = golden("runAllotment", "request.json")?.to_string();
    let reply = send_json(&app, "/allotments/run", UI, &request).await?;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    assert_eq!(
        reply.body,
        json!({"lines": [
            {"bar_id": 9001, "trade_id": 41, "pinned": true},
            {"bar_id": 9002, "trade_id": 42, "pinned": false},
        ]})
    );
    Ok(())
}

#[tokio::test]
async fn stock_alloc_at_fr_112_a() -> TestResult {
    // A non-empty upload reaches `path_b` byte for byte, once.
    let xlsx: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
    let want = xlsx.clone();
    let mut alloc_mock = MockAllocService::new();
    alloc_mock
        .expect_path_b()
        .times(1)
        .withf(move |ctx, bytes| *ctx == wa_ctx() && *bytes == want)
        .returning(|_, _| {
            Ok(plan(vec![PlanLine::new(
                BarId::new(9001),
                TradeId::new(41),
                true,
            )]))
        });
    let app = serve(no_stock(), alloc_mock);
    let reply = send(&app, "/allotments/manual", WA, None, xlsx).await?;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    assert_eq!(
        reply.body,
        json!({"lines": [{"bar_id": 9001, "trade_id": 41, "pinned": true}]})
    );
    let golden_keys = golden("uploadManualAllotment", "response.json")?;
    assert!(golden_keys.get("lines").is_some());

    // FR-112 per-bar refusals from the service pass through unchanged.
    let mut alloc_mock = MockAllocService::new();
    alloc_mock.expect_path_b().times(1).returning(|_, _| {
        let mut err = Error::new(ErrorCode::BarAllocated, "bar S-000125 is already allotted");
        err.fields
            .push(FieldErr::new("bars[2].bar_no", "allocated"));
        Err(err)
    });
    let app = serve(no_stock(), alloc_mock);
    let reply = send(&app, "/allotments/manual", WA, None, b"PK\x03\x04".to_vec()).await?;
    assert_problem(&reply, 409, "BAR_ALLOCATED", 2003, "k-1");
    assert_eq!(
        reply.body.get("detail"),
        Some(&json!("bar S-000125 is already allotted"))
    );
    assert_eq!(
        reply.body.get("fields"),
        Some(&json!([{"path": "bars[2].bar_no", "rule": "allocated"}]))
    );

    let mut alloc_mock = MockAllocService::new();
    alloc_mock.expect_path_b().times(1).returning(|_, _| {
        Err(Error::new(
            ErrorCode::WeightTolerance,
            "bar 3 out of tolerance",
        ))
    });
    let app = serve(no_stock(), alloc_mock);
    let reply = send(&app, "/allotments/manual", WA, None, b"PK\x03\x04".to_vec()).await?;
    assert_problem(&reply, 422, "WEIGHT_TOLERANCE", 2004, "k-1");

    // One byte over the cap: 413 and no call.
    let app = serve(no_stock(), no_alloc());
    let reply = send(&app, "/allotments/manual", WA, None, vec![7u8; CAP + 1]).await?;
    assert_problem(&reply, 413, "PAYLOAD_TOO_LARGE", 1004, "k-1");

    // Exactly the cap is accepted.
    let mut alloc_mock = MockAllocService::new();
    alloc_mock
        .expect_path_b()
        .times(1)
        .withf(|_, bytes| bytes.len() == CAP)
        .returning(|_, _| Ok(Plan::default()));
    let app = serve(no_stock(), alloc_mock);
    let reply = send(&app, "/allotments/manual", WA, None, vec![7u8; CAP]).await?;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    assert_eq!(reply.body, json!({"lines": []}));
    Ok(())
}

#[tokio::test]
async fn stock_alloc_errors_typed_zero_writes() -> TestResult {
    let app = serve(no_stock(), no_alloc());
    let receipt = golden("createReceipt", "request.json")?.to_string();
    let run = golden("runAllotment", "request.json")?.to_string();
    let no_key: &[(&str, &str)] = &[("X-Source", "ui")];
    let no_source: &[(&str, &str)] = &[("Idempotency-Key", "k-2")];
    let bad_source: &[(&str, &str)] = &[("Idempotency-Key", "k-2"), ("X-Source", "sms")];
    let wa_no_actor: &[(&str, &str)] = &[("Idempotency-Key", "k-2"), ("X-Source", "wa")];
    let empty_key: &[(&str, &str)] = &[("Idempotency-Key", ""), ("X-Source", "ui")];
    let cases: [BadCase; 13] = [
        ("/receipts", no_key, receipt.clone(), "header.Idempotency-Key"),
        ("/receipts", empty_key, receipt.clone(), "header.Idempotency-Key"),
        ("/receipts", no_source, receipt.clone(), "header.X-Source"),
        ("/receipts", bad_source, receipt.clone(), "header.X-Source"),
        ("/receipts", wa_no_actor, receipt.clone(), "header.X-Actor"),
        ("/receipts", UI, r#"{"bars":[]}"#.to_owned(), "bars"),
        (
            "/receipts",
            UI,
            r#"{"bars":[{"bar_no":"S-1","weight":{"value":"1.5","unit_code":"kg"}}]}"#.to_owned(),
            "bars[0].weight.value",
        ),
        (
            "/receipts",
            UI,
            r#"{"bars":[{"bar_no":"S-1","weight":{"value":"99999999999999999999","unit_code":"kg"}}]}"#
                .to_owned(),
            "bars[0].weight.value",
        ),
        ("/receipts", UI, "{\"bars\": [".to_owned(), "body"),
        (
            "/allotments/run",
            UI,
            r#"{"date":"2026-11-27","party":7,"peti":0}"#.to_owned(),
            "peti",
        ),
        (
            "/allotments/run",
            UI,
            r#"{"date":"2026-02-30","party":7,"peti":2}"#.to_owned(),
            "date",
        ),
        (
            "/bars/abc/same-distinct",
            UI,
            golden("markBarSameDistinct", "request.json")?.to_string(),
            "id",
        ),
        ("/allotments/run", no_key, run.clone(), "header.Idempotency-Key"),
    ];
    for (uri, headers, body, path) in cases {
        let reply = send_json(&app, uri, headers, &body).await?;
        let trace = headers
            .iter()
            .find(|(n, _)| *n == "Idempotency-Key")
            .map_or("", |(_, v)| *v);
        assert_problem(&reply, 422, "VALIDATION", 1001, trace);
        assert!(
            field_paths(&reply).iter().any(|p| p == path),
            "{uri} {path}: {:?}",
            reply.body
        );
    }

    // Several failures are listed together.
    let reply = send_json(&app, "/allotments/run", wa_no_actor, r#"{"peti":"x"}"#).await?;
    assert_problem(&reply, 422, "VALIDATION", 1001, "k-2");
    let paths = field_paths(&reply);
    for path in ["header.X-Actor", "date", "party", "peti"] {
        assert!(paths.iter().any(|p| p == path), "{path}: {paths:?}");
    }

    // Empty manual upload.
    let reply = send(&app, "/allotments/manual", UI, None, Vec::new()).await?;
    assert_problem(&reply, 422, "VALIDATION", 1001, "k-ui");
    assert_eq!(field_paths(&reply), vec!["body".to_owned()]);

    // A wrong content type on a JSON route is problem+json, not axum's plain text.
    let reply = send(
        &app,
        "/receipts",
        UI,
        Some("text/plain"),
        receipt.clone().into_bytes(),
    )
    .await?;
    assert_problem(&reply, 422, "VALIDATION", 1001, "k-ui");
    assert_eq!(field_paths(&reply), vec!["header.Content-Type".to_owned()]);

    // A JSON body over axum's default limit is 413 problem+json.
    let big = format!(r#"{{"bars":[],"pad":"{}"}}"#, "x".repeat(3 * 1024 * 1024));
    let reply = send_json(&app, "/receipts", UI, &big).await?;
    assert_problem(&reply, 413, "PAYLOAD_TOO_LARGE", 1004, "k-ui");
    Ok(())
}

#[tokio::test]
async fn stock_alloc_errors_typed_service_pass_through() -> TestResult {
    let mut stock_mock = MockStockService::new();
    stock_mock
        .expect_receipt()
        .times(1)
        .returning(|_, _, _| Err(Error::new(ErrorCode::Busy, "permit full")));
    stock_mock
        .expect_dup_bar()
        .times(1)
        .returning(|_, _, _| Err(Error::new(ErrorCode::NotFound, "bar 9001 unknown")));
    let mut alloc_mock = MockAllocService::new();
    alloc_mock
        .expect_commit()
        .times(1)
        .returning(|_, _| Err(Error::new(ErrorCode::AiExhausted, "chain ended")));
    let app = serve(stock_mock, alloc_mock);

    let receipt = golden("createReceipt", "request.json")?.to_string();
    let reply = send_json(&app, "/receipts", WA, &receipt).await?;
    assert_problem(&reply, 503, "BUSY", 3004, "k-1");
    assert_eq!(reply.body.get("detail"), Some(&json!("permit full")));

    let dup = golden("markBarSameDistinct", "request.json")?.to_string();
    let reply = send_json(&app, "/bars/9001/same-distinct", WA, &dup).await?;
    assert_problem(&reply, 404, "NOT_FOUND", 1003, "k-1");

    let run = golden("runAllotment", "request.json")?.to_string();
    let reply = send_json(&app, "/allotments/run", WA, &run).await?;
    assert_problem(&reply, 500, "INTERNAL", 9001, "k-1");
    Ok(())
}

/// CR-067: `trade_id`, `bars[i].brand` and `bars[i].declared_weight` are required on
/// `POST /receipts`; each gap is 422 before the port is called.
#[tokio::test]
async fn stock_alloc_receipt_requires_trade_brand_declared_weight() -> TestResult {
    let app = serve(no_stock(), no_alloc());
    let w = r#"{"value":"300012","unit_code":"kg"}"#;
    let cases: Vec<(String, &str, &str)> = vec![
        (
            format!(
                r#"{{"bars":[{{"bar_no":"S-1","weight":{w},"brand":"A","declared_weight":{w}}}]}}"#
            ),
            "trade_id",
            "required",
        ),
        (
            format!(
                r#"{{"trade_id":"42","bars":[{{"bar_no":"S-1","weight":{w},"brand":"A","declared_weight":{w}}}]}}"#
            ),
            "trade_id",
            "type",
        ),
        (
            format!(
                r#"{{"trade_id":4.5,"bars":[{{"bar_no":"S-1","weight":{w},"brand":"A","declared_weight":{w}}}]}}"#
            ),
            "trade_id",
            "type",
        ),
        (
            format!(
                r#"{{"trade_id":42,"bars":[{{"bar_no":"S-1","weight":{w},"declared_weight":{w}}}]}}"#
            ),
            "bars[0].brand",
            "required",
        ),
        (
            format!(
                r#"{{"trade_id":42,"bars":[{{"bar_no":"S-1","weight":{w},"brand":7,"declared_weight":{w}}}]}}"#
            ),
            "bars[0].brand",
            "type",
        ),
        (
            format!(r#"{{"trade_id":42,"bars":[{{"bar_no":"S-1","weight":{w},"brand":"A"}}]}}"#),
            "bars[0].declared_weight",
            "required",
        ),
        (
            format!(
                r#"{{"trade_id":42,"bars":[{{"bar_no":"S-1","weight":{w},"brand":"A","declared_weight":"300012"}}]}}"#
            ),
            "bars[0].declared_weight",
            "type",
        ),
        (
            format!(
                r#"{{"trade_id":42,"bars":[{{"bar_no":"S-1","weight":{w},"brand":"A","declared_weight":{{"value":"1.5","unit_code":"kg"}}}}]}}"#
            ),
            "bars[0].declared_weight.value",
            "pattern",
        ),
        (
            format!(
                r#"{{"trade_id":42,"bars":[{{"bar_no":"S-1","weight":{w},"brand":"A","declared_weight":{{"value":"1"}}}}]}}"#
            ),
            "bars[0].declared_weight.unit_code",
            "required",
        ),
    ];
    for (body, path, rule) in &cases {
        let reply = send_json(&app, "/receipts", UI, body).await?;
        assert_problem(&reply, 422, "VALIDATION", 1001, "k-ui");
        assert_eq!(
            reply.body.get("fields"),
            Some(&json!([{"path": path, "rule": rule}])),
            "{path} {rule}: {body}"
        );
    }

    // A valid body reaches the port once with the parsed trade, brand (as sent) and declared weight.
    let mut stock_mock = MockStockService::new();
    stock_mock
        .expect_receipt()
        .times(1)
        .withf(|ctx, trade_id, bars| {
            *ctx == ui_ctx()
                && *trade_id == TradeId::new(7)
                && *bars
                    == vec![
                        receipt_bar("S-1", 300_012, " Acme ", 300_000),
                        receipt_bar("S-2", 299_990, "MMTC", 300_005),
                    ]
        })
        .returning(|_, _, _| Ok(ReceiptId::new(77)));
    let app = serve(stock_mock, no_alloc());
    let body = json!({
        "trade_id": 7,
        "bars": [
            {"bar_no": "S-1", "weight": {"value": "300012", "unit_code": "kg"},
             "brand": " Acme ", "declared_weight": {"value": "300000", "unit_code": "kg"}},
            {"bar_no": "S-2", "weight": {"value": "299990", "unit_code": "kg"},
             "brand": "MMTC", "declared_weight": {"value": "300005", "unit_code": "kg"}},
        ],
    })
    .to_string();
    let reply = send_json(&app, "/receipts", UI, &body).await?;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    assert_eq!(reply.body, json!({"receipt_id": 77}));
    Ok(())
}

/// CR-067: `POST /bars/{id}/same-distinct` keeps its `{bars:[{bar_no, weight}]}` body; it neither
/// needs nor reads `trade_id`, `brand` or `declared_weight`.
#[tokio::test]
async fn stock_alloc_same_distinct_body_unchanged() -> TestResult {
    let mut stock_mock = MockStockService::new();
    stock_mock.expect_receipt().times(0);
    stock_mock
        .expect_dup_bar()
        .times(1)
        .withf(|ctx, id, bars| {
            *ctx == ui_ctx() && *id == BarId::new(9001) && *bars == vec![bar("S-9", 300_008)]
        })
        .returning(|_, _, _| Ok(()));
    let app = serve(stock_mock, no_alloc());
    let body = r#"{"bars":[{"bar_no":"S-9","weight":{"value":"300008","unit_code":"kg"}}]}"#;
    let reply = send_json(&app, "/bars/9001/same-distinct", UI, body).await?;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    assert_eq!(reply.body, json!({"bar_id": 9001}));
    Ok(())
}

/// Headers of a UI bar edit at version 2.
const UI_V2: &[(&str, &str)] = &[
    ("Idempotency-Key", "k-ui"),
    ("X-Source", "ui"),
    ("If-Match", "2"),
];

fn ui_ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

fn kg(e4: i64) -> UnitQty {
    UnitQty::new(Qty::from_e4(e4), "kg")
}

fn stored_bar() -> Bar {
    Bar::new(BarId::new(9001), "S-000123", kg(300_010), Version::new(2))
}

async fn patch_bar(
    app: &Router,
    uri: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<Reply, Box<dyn StdError>> {
    send_method(
        app,
        "PATCH",
        uri,
        headers,
        Some("application/json"),
        body.as_bytes().to_vec(),
    )
    .await
}

async fn get(app: &Router, uri: &str) -> Result<Reply, Box<dyn StdError>> {
    send_method(app, "GET", uri, &[], None, Vec::new()).await
}

/// A stock mock whose `patch_bar` answers `err` once.
fn patch_bar_err(code: ErrorCode) -> MockStockService {
    let mut mock = no_stock();
    mock.expect_patch_bar()
        .times(1)
        .returning(move |_, _, _, _| Err(Error::new(code, "refused")));
    mock
}

#[tokio::test]
async fn stock_alloc_patch_bar_ok_echoes_bar_and_etag() -> TestResult {
    let mut want = BarPatch::default();
    want.weight = Some(kg(300_010));
    let mut stock_mock = no_stock();
    stock_mock
        .expect_patch_bar()
        .times(1)
        .withf(move |ctx, id, expected, patch| {
            *ctx == ui_ctx()
                && *id == BarId::new(9001)
                && *expected == Version::new(2)
                && *patch == want
        })
        .returning(|_, _, _, _| Ok(stored_bar()));
    let app = serve(stock_mock, no_alloc());
    let request = golden("patchBar", "request.json")?.to_string();
    let reply = patch_bar(&app, "/bars/9001", UI_V2, &request).await?;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    assert_eq!(content_type(&reply), Some("application/json"));
    assert_eq!(reply.body, golden("patchBar", "response.json")?);
    assert_eq!(
        reply
            .headers
            .get(header::ETAG)
            .and_then(|v| v.to_str().ok()),
        Some("2")
    );
    Ok(())
}

#[tokio::test]
async fn stock_alloc_patch_bar_passes_bar_no_and_empty_patch() -> TestResult {
    let mut renamed = BarPatch::default();
    renamed.bar_no = Some("S-000999".to_owned());
    let mut stock_mock = no_stock();
    stock_mock
        .expect_patch_bar()
        .times(1)
        .withf(move |_, id, expected, patch| {
            *id == BarId::new(77) && *expected == Version::new(5) && *patch == renamed
        })
        .returning(|_, _, _, _| Ok(stored_bar()));
    stock_mock
        .expect_patch_bar()
        .times(1)
        .withf(|_, _, _, patch| *patch == BarPatch::default())
        .returning(|_, _, _, _| Ok(stored_bar()));
    let app = serve(stock_mock, no_alloc());
    let quoted: &[(&str, &str)] = &[
        ("Idempotency-Key", "k-ui"),
        ("X-Source", "ui"),
        ("If-Match", "\"5\""),
    ];
    let reply = patch_bar(&app, "/bars/77", quoted, r#"{"bar_no":"S-000999"}"#).await?;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    let reply = patch_bar(&app, "/bars/77", quoted, "{}").await?;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    Ok(())
}

#[tokio::test]
async fn stock_alloc_patch_bar_port_errors() -> TestResult {
    let request = golden("patchBar", "request.json")?.to_string();
    let cases = [
        (ErrorCode::NotFound, 404, "NOT_FOUND", 1003),
        (ErrorCode::VersionStale, 409, "VERSION_STALE", 2001),
        (ErrorCode::BarAllocated, 409, "BAR_ALLOCATED", 2003),
        (ErrorCode::WeightTolerance, 422, "WEIGHT_TOLERANCE", 2004),
    ];
    for (code, status, name, num) in cases {
        let app = serve(patch_bar_err(code), no_alloc());
        let reply = patch_bar(&app, "/bars/9001", UI_V2, &request).await?;
        assert_problem(&reply, status, name, num, "k-ui");
    }
    Ok(())
}

#[tokio::test]
async fn stock_alloc_patch_bar_request_errors_zero_calls() -> TestResult {
    let app = serve(no_stock(), no_alloc());
    let request = golden("patchBar", "request.json")?.to_string();

    // No If-Match: 428, before anything else is read.
    let reply = patch_bar(&app, "/bars/abc", UI, "not json").await?;
    assert_problem(&reply, 428, "PRECONDITION_REQUIRED", 1006, "k-ui");

    let bad_if_match: &[(&str, &str)] = &[
        ("Idempotency-Key", "k-ui"),
        ("X-Source", "ui"),
        ("If-Match", "W/\"2\""),
    ];
    let cases: [BadCase; 6] = [
        ("/bars/9001", bad_if_match, request.clone(), "If-Match"),
        ("/bars/abc", UI_V2, request.clone(), "id"),
        (
            "/bars/9001",
            UI_V2,
            r#"{"weight":{"value":"1.5","unit_code":"kg"}}"#.to_owned(),
            "weight.value",
        ),
        (
            "/bars/9001",
            UI_V2,
            r#"{"weight":"300010"}"#.to_owned(),
            "weight",
        ),
        ("/bars/9001", UI_V2, r#"{"bar_no":7}"#.to_owned(), "bar_no"),
        (
            "/bars/9001",
            &[("If-Match", "2"), ("X-Source", "ui")],
            request.clone(),
            "header.Idempotency-Key",
        ),
    ];
    for (uri, headers, body, path) in cases {
        let reply = patch_bar(&app, uri, headers, &body).await?;
        let trace = headers
            .iter()
            .find(|(n, _)| *n == "Idempotency-Key")
            .map_or("", |(_, v)| *v);
        assert_problem(&reply, 422, "VALIDATION", 1001, trace);
        assert!(
            field_paths(&reply).iter().any(|p| p == path),
            "{uri} {path}: {:?}",
            reply.body
        );
    }
    Ok(())
}

/// `patch` query value for `{"premium_paise":"1"}`.
const PREMIUM_1: &str = "%7B%22premium_paise%22%3A%221%22%7D";

#[tokio::test]
async fn stock_alloc_impact_ok_decodes_patch() -> TestResult {
    let mut want = TradePatch::default();
    want.premium_paise = Some(Money::from_paise(1));
    let mut alloc_mock = no_alloc();
    alloc_mock
        .expect_impact()
        .times(1)
        .withf(move |id, patch| *id == TradeId::new(101) && *patch == want)
        .returning(|id, _| {
            Ok(ImpactPreview::new(
                id,
                plan(vec![PlanLine::new(BarId::new(9001), id, true)]),
                plan(vec![
                    PlanLine::new(BarId::new(9001), id, true),
                    PlanLine::new(BarId::new(9002), id, false),
                ]),
            ))
        });
    let app = serve(no_stock(), alloc_mock);
    let reply = get(
        &app,
        &format!("/allotments/impact?trade_id=101&patch={PREMIUM_1}"),
    )
    .await?;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    assert_eq!(content_type(&reply), Some("application/json"));
    assert_eq!(
        reply.body,
        json!({
            "trade_id": 101,
            "current": {"lines": [{"bar_id": 9001, "trade_id": 101, "pinned": true}]},
            "proposed": {"lines": [
                {"bar_id": 9001, "trade_id": 101, "pinned": true},
                {"bar_id": 9002, "trade_id": 101, "pinned": false},
            ]},
        })
    );
    Ok(())
}

#[tokio::test]
async fn stock_alloc_impact_not_found() -> TestResult {
    let mut alloc_mock = no_alloc();
    alloc_mock
        .expect_impact()
        .times(1)
        .returning(|_, _| Err(Error::new(ErrorCode::NotFound, "trade 404 unknown")));
    let app = serve(no_stock(), alloc_mock);
    let reply = get(
        &app,
        &format!("/allotments/impact?trade_id=404&patch={PREMIUM_1}"),
    )
    .await?;
    assert_problem(&reply, 404, "NOT_FOUND", 1003, "");
    Ok(())
}

#[tokio::test]
async fn stock_alloc_impact_request_errors_zero_calls() -> TestResult {
    let app = serve(no_stock(), no_alloc());
    let cases = [
        (format!("/allotments/impact?patch={PREMIUM_1}"), "trade_id"),
        (
            format!("/allotments/impact?trade_id=x1&patch={PREMIUM_1}"),
            "trade_id",
        ),
        ("/allotments/impact?trade_id=101".to_owned(), "patch"),
        (
            "/allotments/impact?trade_id=101&patch=not-json".to_owned(),
            "body",
        ),
        (
            "/allotments/impact?trade_id=101&patch=%7B%22colour%22%3A%22red%22%7D".to_owned(),
            "colour",
        ),
    ];
    for (uri, path) in cases {
        let reply = get(&app, &uri).await?;
        assert_problem(&reply, 422, "VALIDATION", 1001, "");
        assert!(
            field_paths(&reply).iter().any(|p| p == path),
            "{uri} {path}: {:?}",
            reply.body
        );
    }
    Ok(())
}
