//! One `TradesState` per `router::router` call: the 32-stream SSE cap holds across requests.

use axum::http::StatusCode;
use toolaah_api::router::router;

use crate::fakes::{assert_problem, full, get_req, send};

#[tokio::test]
async fn router_sse_cap_shared_33rd_stream_is_busy() {
    let (state, calls) = full();
    let app = router(state);
    let mut open = Vec::new();
    for n in 0..32 {
        let res = send(&app, get_req("/v1/trades/101/events")).await;
        assert_eq!(res.status(), StatusCode::OK, "stream {n}");
        open.push(res);
    }
    assert_eq!(calls.count(), 32);

    let res = send(&app, get_req("/v1/trades/101/events")).await;
    let body = assert_problem("33rd stream", res, 503, 3004).await;
    assert!(body["retry_after_ms"].is_u64(), "retry_after_ms in {body}");
    assert_eq!(calls.count(), 32, "no subscribe for the 33rd");

    drop(open.pop());
    let res = send(&app, get_req("/v1/trades/101/events")).await;
    assert_eq!(res.status(), StatusCode::OK, "a freed permit is reused");
    assert_eq!(calls.count(), 33);
}
