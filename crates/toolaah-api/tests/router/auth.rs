//! The bridge bearer on `/wa/*` and `/asks/*`: an unset `BridgeAuth` is 401 1005 for every request
//! (fail closed), and with `BridgeAuth` set `/wa/*` checks the bearer before the unset-slot 503.

use std::sync::Arc;

use toolaah_api::router::router;
use toolaah_ports::{MockAsks, MockWaFlow};

use crate::fakes::{
    Calls, FakeAuth, FakeOutbox, assert_busy, assert_unauthorized, bare, get_req, routes, send,
};

#[tokio::test]
async fn router_unset_bridge_auth_is_401_on_wa_and_asks() {
    let calls = Calls::default();
    // Every other wa and asks slot is set; the mocks fail on any call.
    let state = bare()
        .with_wa_flow(Arc::new(MockWaFlow::new()))
        .with_wa_outbox(Arc::new(FakeOutbox(calls.clone())))
        .with_asks(Arc::new(MockAsks::new()));
    let app = router(state);
    let bridge: Vec<_> = routes().into_iter().filter(|c| c.bridge()).collect();
    assert_eq!(bridge.len(), 4);
    for case in &bridge {
        for auth in [None, Some("Bearer bridge-secret"), Some("Bearer wrong")] {
            let res = send(&app, case.request_with(auth)).await;
            assert_unauthorized(&format!("{} auth {auth:?}", case.name()), res).await;
        }
    }
    assert_eq!(calls.count(), 0);
}

#[tokio::test]
async fn router_unset_bridge_auth_is_401_before_busy() {
    // No slot at all: the 401 still comes first on the bridge routes.
    let app = router(bare());
    for case in routes().iter().filter(|c| c.bridge()) {
        let res = send(&app, case.request()).await;
        assert_unauthorized(&case.name(), res).await;
    }
}

#[tokio::test]
async fn router_wa_bearer_checked_before_busy() {
    let calls = Calls::default();
    let state = bare()
        .with_bridge_auth(Arc::new(FakeAuth))
        .with_wa_outbox(Arc::new(FakeOutbox(calls.clone())));
    let app = router(state);

    let res = send(&app, get_req("/v1/wa/outbox")).await;
    assert_unauthorized("no bearer", res).await;
    let mut wrong = get_req("/v1/wa/outbox");
    wrong
        .headers_mut()
        .insert("authorization", "Bearer wrong".parse().unwrap());
    assert_unauthorized("wrong bearer", send(&app, wrong).await).await;
    let mut good = get_req("/v1/wa/outbox");
    good.headers_mut()
        .insert("authorization", "Bearer bridge-secret".parse().unwrap());
    assert_busy("valid bearer", send(&app, good).await).await;

    for case in routes().iter().filter(|c| c.uri.starts_with("/v1/wa/")) {
        let res = send(&app, case.request_with(None)).await;
        assert_unauthorized(&case.name(), res).await;
        assert_busy(&case.name(), send(&app, case.request()).await).await;
    }
    assert_eq!(calls.count(), 0);
}
