//! An unset slot: every route of that router answers 503 `BUSY` 3004 with `retry_after_ms`, and
//! no port or seam is called. Mocks here have no expectations, so any call fails the test.

use std::sync::Arc;

use toolaah_api::router::router;
use toolaah_ports::{MockTradeService, MockWaFlow};

use crate::fakes::{Calls, FakeAuth, FakeOutbox, FakeReader, assert_busy, bare, routes, send};

#[tokio::test]
async fn router_no_slots_set_answers_busy_on_every_route() {
    let app = router(bare());
    for case in routes().iter().filter(|c| !c.bridge()) {
        assert_busy(&case.name(), send(&app, case.request()).await).await;
    }
}

#[tokio::test]
async fn router_trades_with_a_missing_seam_answers_busy() {
    let calls = Calls::default();
    let state = bare()
        .with_trade_service(Arc::new(MockTradeService::new()))
        .with_trade_reader(Arc::new(FakeReader(calls.clone())));
    let app = router(state);
    for case in routes().iter().filter(|c| c.uri.starts_with("/v1/trades")) {
        assert_busy(&case.name(), send(&app, case.request()).await).await;
    }
    assert_eq!(calls.count(), 0);
}

#[tokio::test]
async fn router_wa_with_a_missing_slot_answers_busy_after_the_bearer() {
    let calls = Calls::default();
    let flow_only = bare()
        .with_bridge_auth(Arc::new(FakeAuth))
        .with_wa_flow(Arc::new(MockWaFlow::new()));
    let outbox_only = bare()
        .with_bridge_auth(Arc::new(FakeAuth))
        .with_wa_outbox(Arc::new(FakeOutbox(calls.clone())));
    for state in [flow_only, outbox_only] {
        let app = router(state);
        for case in routes().iter().filter(|c| c.uri.starts_with("/v1/wa/")) {
            assert_busy(&case.name(), send(&app, case.request()).await).await;
        }
    }
    assert_eq!(calls.count(), 0);
}

#[tokio::test]
async fn router_asks_unset_answers_busy_with_or_without_bearer() {
    let app = router(bare().with_bridge_auth(Arc::new(FakeAuth)));
    for case in routes().iter().filter(|c| c.uri.starts_with("/v1/asks/")) {
        assert_busy(&case.name(), send(&app, case.request()).await).await;
        let bare_req = case.request_with(None);
        assert_busy(&case.name(), send(&app, bare_req).await).await;
    }
}
