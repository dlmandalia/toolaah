//! With every slot set, each route of the eight newly mounted routers answers its contract status
//! through the full `router::router` (edge stack included); paths outside them stay 404.

use axum::http::StatusCode;
use toolaah_api::router::router;

use crate::fakes::{full, get_req, routes, send};

#[tokio::test]
async fn router_every_mounted_route_reaches_its_handler() {
    let (state, calls) = full();
    let app = router(state);
    let mut open = Vec::new();
    for case in routes() {
        let res = send(&app, case.request()).await;
        assert_eq!(res.status().as_u16(), case.status, "{}", case.name());
        // The SSE body stays open; keep it so its stream is not torn down mid-test.
        open.push(res);
    }
    // TradeReader::get, TradeEvents::subscribe, WaOutboxSource::outbox and ::ack: one each.
    assert_eq!(calls.count(), 4);
}

#[tokio::test]
async fn router_unknown_paths_stay_404_with_every_slot_set() {
    let (state, _) = full();
    let app = router(state);
    for path in ["/v1/login", "/v1/password", "/v1/session", "/v1/deliveries"] {
        let res = send(&app, get_req(path)).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "GET {path}");
    }
}
