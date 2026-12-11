//! U2.54 `wire/pending_delivery.rs`: `GET /v1/reports/pending-delivery` passes the raw query,
//! headers and body to the report seam and maps its result to `application/json` or
//! `application/problem+json` (04-lld/10-delta-v053-api.md §1; 2026 400, 2027 403, 3007 503).

use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes, to_bytes};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use serde_json::Value;
use toolaah_core_bin::wire::pending_delivery::{
    PATH, PendingDeliveryError, PendingDeliverySeam, router,
};
use tower::ServiceExt;

/// What the seam was handed, and what it answers.
struct FakeSeam {
    seen: Mutex<Vec<(Option<String>, HeaderMap, Bytes)>>,
    answer: Result<String, PendingDeliveryError>,
}

impl PendingDeliverySeam for FakeSeam {
    async fn report(
        &self,
        query: Option<String>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<String, PendingDeliveryError> {
        self.seen.lock().unwrap().push((query, headers, body));
        self.answer.clone()
    }
}

fn seam(answer: Result<String, PendingDeliveryError>) -> Arc<FakeSeam> {
    Arc::new(FakeSeam {
        seen: Mutex::new(Vec::new()),
        answer,
    })
}

async fn call(seam: Arc<FakeSeam>, req: Request<Body>) -> (StatusCode, String, Bytes) {
    let res = router(seam).oneshot(req).await.unwrap();
    let status = res.status();
    let ct = res
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|v| v.to_str().unwrap().to_string())
        .unwrap_or_default();
    (
        status,
        ct,
        to_bytes(res.into_body(), usize::MAX).await.unwrap(),
    )
}

fn get(uri: &str) -> Request<Body> {
    Request::builder().uri(uri).body(Body::empty()).unwrap()
}

#[test]
fn wire_pending_delivery_path_constant() {
    assert_eq!(PATH, "/v1/reports/pending-delivery");
}

#[tokio::test]
async fn wire_pending_delivery_passes_query_headers_body_through() {
    let s = seam(Ok(r#"{"sections":[],"grand":[]}"#.to_string()));
    let req = Request::builder()
        .uri("/v1/reports/pending-delivery?Date=2026-12-01&x=%20")
        .header("x-party", "7")
        .body(Body::from(r#"{"from":1}"#))
        .unwrap();
    let (status, ct, body) = call(s.clone(), req).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ct, "application/json");
    assert_eq!(&body[..], br#"{"sections":[],"grand":[]}"#);
    let seen = s.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let (query, headers, body) = &seen[0];
    assert_eq!(query.as_deref(), Some("Date=2026-12-01&x=%20"));
    assert_eq!(headers.get("x-party").unwrap(), "7");
    assert_eq!(&body[..], br#"{"from":1}"#);
}

#[tokio::test]
async fn wire_pending_delivery_no_query_is_none() {
    let s = seam(Ok("{}".to_string()));
    call(s.clone(), get(PATH)).await;
    assert_eq!(s.seen.lock().unwrap()[0].0, None);
}

#[tokio::test]
async fn wire_pending_delivery_only_get_is_routed() {
    for method in [Method::POST, Method::PUT, Method::DELETE, Method::PATCH] {
        let s = seam(Ok("{}".to_string()));
        let req = Request::builder()
            .method(method.clone())
            .uri(PATH)
            .body(Body::empty())
            .unwrap();
        let (status, _, _) = call(s.clone(), req).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{method}");
        assert!(s.seen.lock().unwrap().is_empty());
    }
    let s = seam(Ok("{}".to_string()));
    let (status, _, _) = call(s.clone(), get("/v1/reports/pending")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn wire_pending_delivery_maps_errors_to_problem_json() {
    for (status, code, code_num) in [
        (400, "PENDING_DELIVERY_PARAM", 2026),
        (403, "PENDING_DELIVERY_ACTOR", 2027),
        (503, "STATEMENT_TIMEOUT", 3007),
        (500, "INTERNAL", 9001),
    ] {
        let s = seam(Err(PendingDeliveryError {
            status,
            code,
            code_num,
            detail: "no".to_string(),
            trace_id: "t-1".to_string(),
        }));
        let (got, ct, body) = call(s, get(PATH)).await;
        assert_eq!(got.as_u16(), status);
        assert_eq!(ct, "application/problem+json");
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["code"], code);
        assert_eq!(v["code_num"], code_num);
        assert_eq!(v["status"], status);
        assert_eq!(v["title"], code);
        assert_eq!(v["type"], format!("urn:toolaah:err:{code}"));
        assert_eq!(v["trace_id"], "t-1");
        assert_eq!(v["detail"], "no");
        assert!(v.get("sections").is_none(), "no partial body");
    }
}
