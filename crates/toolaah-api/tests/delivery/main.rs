//! CR-049 M25 `POST /deliveries` against `MockDeliveryService` (paths/delivery.yaml
//! `createDelivery`; 04-lld/00-contracts-api §4).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on every mock closure; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::error::Error as StdError;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};
use toolaah_api::routes::delivery;
use toolaah_ports::{
    DeliveryService, Error, ErrorCode, IstDate, MockDeliveryService, Source, WriteCtx,
};
use toolaah_types::AllocationId;
use tower::ServiceExt;

type TestResult = Result<(), Box<dyn StdError>>;

/// Headers of a WA write with every write header set.
const WA: &[(&str, &str)] = &[
    ("Idempotency-Key", "k-1"),
    ("X-Source", "wa"),
    ("X-Actor", "+919800000001"),
    ("X-Msg-Id", "wamid.1"),
];

/// One response: status, `Content-Type` and the body as JSON.
struct Reply {
    status: StatusCode,
    content_type: Option<String>,
    body: Value,
}

fn serve(mock: MockDeliveryService) -> Router {
    let svc: Arc<dyn DeliveryService> = Arc::new(mock);
    delivery::router::<Arc<dyn DeliveryService>>().with_state(svc)
}

async fn post(
    app: &Router,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<Reply, Box<dyn StdError>> {
    let mut req = Request::builder()
        .method("POST")
        .uri("/deliveries")
        .header(header::CONTENT_TYPE, "application/json");
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let resp = app
        .clone()
        .oneshot(req.body(Body::from(body.to_owned()))?)
        .await?;
    let status = resp.status();
    let content_type = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = to_bytes(resp.into_body(), usize::MAX).await?;
    Ok(Reply {
        status,
        content_type,
        body: serde_json::from_slice(&bytes)?,
    })
}

fn wa_ctx() -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Wa, "+919800000001");
    ctx.msg_id = Some("wamid.1".to_owned());
    ctx
}

fn dec_4() -> IstDate {
    IstDate {
        year: 2026,
        month: 12,
        day: 4,
    }
}

/// A mock that fails the test on any port call.
fn no_delivery() -> MockDeliveryService {
    let mut mock = MockDeliveryService::new();
    mock.expect_handover().times(0);
    mock.expect_extra_short().times(0);
    mock
}

/// Asserts a problem+json reply with `status`, `code` and `code_num`.
fn assert_problem(reply: &Reply, status: u16, code: &str, code_num: u16) {
    assert_eq!(reply.status.as_u16(), status, "status of {:?}", reply.body);
    assert_eq!(
        reply.content_type.as_deref(),
        Some("application/problem+json")
    );
    assert_eq!(reply.body.get("code"), Some(&json!(code)));
    assert_eq!(reply.body.get("code_num"), Some(&json!(code_num)));
    assert_eq!(reply.body.get("trace_id"), Some(&json!("k-1")));
}

/// The `fields[]` of a problem body as `(path, rule)`.
fn fields(reply: &Reply) -> Vec<(String, String)> {
    reply
        .body
        .get("fields")
        .and_then(Value::as_array)
        .map(|fields| {
            fields
                .iter()
                .filter_map(|f| {
                    Some((
                        f.get("path")?.as_str()?.to_owned(),
                        f.get("rule")?.as_str()?.to_owned(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn delivery_handover_ok_echoes_request() -> TestResult {
    let mut mock = no_delivery();
    mock.expect_handover()
        .times(1)
        .withf(|ctx, allocations, date| {
            *ctx == wa_ctx()
                && *allocations
                    == vec![
                        AllocationId::new(3),
                        AllocationId::new(1),
                        AllocationId::new(2),
                    ]
                && *date == dec_4()
        })
        .returning(|_, _, _| Ok(()));
    let app = serve(mock);
    let reply = post(
        &app,
        WA,
        r#"{"allocations":[3,1,2],"delivery_date":"2026-12-04"}"#,
    )
    .await?;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    assert_eq!(reply.content_type.as_deref(), Some("application/json"));
    assert_eq!(
        reply.body,
        json!({"allocations": [3, 1, 2], "delivery_date": "2026-12-04"})
    );
    Ok(())
}

#[tokio::test]
async fn delivery_released_locked_passes_through() -> TestResult {
    let mut mock = no_delivery();
    mock.expect_handover()
        .times(1)
        .returning(|_, _, _| Err(Error::new(ErrorCode::ReleasedLocked, "allocation released")));
    let app = serve(mock);
    let reply = post(
        &app,
        WA,
        r#"{"allocations":[1],"delivery_date":"2026-12-04"}"#,
    )
    .await?;
    assert_problem(&reply, 409, "RELEASED_LOCKED", 2005);
    Ok(())
}

#[tokio::test]
async fn delivery_request_errors_zero_calls() -> TestResult {
    let app = serve(no_delivery());
    let cases = [
        (
            r#"{"allocations":[],"delivery_date":"2026-12-04"}"#,
            "allocations",
            "minItems",
        ),
        (
            r#"{"delivery_date":"2026-12-04"}"#,
            "allocations",
            "required",
        ),
        (
            r#"{"allocations":7,"delivery_date":"2026-12-04"}"#,
            "allocations",
            "type",
        ),
        (
            r#"{"allocations":[1,"2"],"delivery_date":"2026-12-04"}"#,
            "allocations[1]",
            "type",
        ),
        (
            r#"{"allocations":[1.5],"delivery_date":"2026-12-04"}"#,
            "allocations[0]",
            "type",
        ),
        (r#"{"allocations":[1]}"#, "delivery_date", "required"),
        (
            r#"{"allocations":[1],"delivery_date":"04-12-2026"}"#,
            "delivery_date",
            "format",
        ),
        (
            r#"{"allocations":[1],"delivery_date":"2026-02-30"}"#,
            "delivery_date",
            "format",
        ),
    ];
    for (body, path, rule) in cases {
        let reply = post(&app, WA, body).await?;
        assert_problem(&reply, 422, "VALIDATION", 1001);
        assert!(
            fields(&reply).contains(&(path.to_owned(), rule.to_owned())),
            "{body}: {:?}",
            reply.body
        );
    }

    // A missing write header is reported with the body errors.
    let no_source: &[(&str, &str)] = &[("Idempotency-Key", "k-1")];
    let reply = post(&app, no_source, r#"{"allocations":[]}"#).await?;
    assert_problem(&reply, 422, "VALIDATION", 1001);
    let got = fields(&reply);
    for path in ["header.X-Source", "allocations", "delivery_date"] {
        assert!(got.iter().any(|(p, _)| p == path), "{path}: {got:?}");
    }
    Ok(())
}
