//! With a UI directory set, `/v1/*`, `/healthz` and `/readyz` answer as `router::router` does
//! without one; an unknown `/v1` path stays the edge 404.

use axum::Router;
use axum::http::StatusCode;
use serde_json::Value;
use toolaah_api::router::{router, router_with_ui};
use toolaah_ports::{MockRead, Page};

use crate::fakes::{Answer, TempUi, bare, get, state_with};

fn dashboard_read() -> MockRead {
    let mut read = MockRead::new();
    read.expect_dashboard().returning(|_| {
        let mut page = Page::default();
        page.items = vec!["{\"party_id\":\"p-1\"}".to_string()];
        Ok(page)
    });
    read
}

/// Same status, headers and body; a problem body's per-request `trace_id` is left out.
fn assert_same(path: &str, with_ui: &Answer, plain: &Answer) {
    assert_eq!(with_ui.status, plain.status, "{path}: status");
    assert_eq!(with_ui.headers, plain.headers, "{path}: headers");
    assert_eq!(untraced(with_ui), untraced(plain), "{path}: body");
}

fn untraced(answer: &Answer) -> Value {
    let mut body = serde_json::from_slice(&answer.body).unwrap_or(Value::String(answer.text()));
    if let Value::Object(map) = &mut body {
        map.remove("trace_id");
    }
    body
}

async fn both(ui: &Router, plain: &Router, path: &str) -> Answer {
    let a = get(ui, path).await;
    let b = get(plain, path).await;
    assert_same(path, &a, &b);
    a
}

#[tokio::test]
async fn ui_health_matches_router_without_ui() {
    let ui = TempUi::new();
    let with_ui = ui.app(bare());
    let plain = router(bare());
    for path in ["/v1/healthz", "/healthz"] {
        let res = both(&with_ui, &plain, path).await;
        assert_eq!(res.status, StatusCode::OK, "{path}");
    }
}

#[tokio::test]
async fn ui_dashboard_matches_router_without_ui() {
    let ui = TempUi::new();
    let with_ui = ui.app(state_with(dashboard_read()));
    let plain = router(state_with(dashboard_read()));
    let res = both(&with_ui, &plain, "/v1/dashboard?limit=200").await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.text().contains("p-1"));
}

#[tokio::test]
async fn ui_unwired_slot_matches_router_without_ui() {
    let ui = TempUi::new();
    let with_ui = ui.app(bare());
    let plain = router(bare());
    let res = both(&with_ui, &plain, "/v1/trades/7").await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn ui_unknown_v1_path_stays_404_without_nosniff() {
    let ui = TempUi::new();
    let with_ui = router_with_ui(bare(), &ui.root());
    let plain = router(bare());
    for path in ["/v1/login", "/v1", "/v1/assets/app.js"] {
        let res = both(&with_ui, &plain, path).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(res.header("x-content-type-options"), None, "{path}");
    }
}
