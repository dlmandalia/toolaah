//! AT-NFR-2-a: the 65th concurrent request is shed at once with 503 BUSY, health still answers, and
//! the route-class deadline fires 504 DEADLINE only when the clock reaches it (5 s read, 1.5 s save;
//! 04-lld/02-w2-wiring.md §1).

use std::time::Duration;

use axum::http::StatusCode;
use toolaah_ports::{MockDb, MockRead, MockSettings};

use crate::fakes::{
    FakeClock, Gate, GatedRead, GatedSettings, app, assert_problem, get, page, patch, send,
};

/// Lets every ready task run without moving any clock.
async fn settle() {
    for _ in 0..64 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn edge_read_at_nfr_2_a() {
    // Part 1: 64 reads in flight hold every permit.
    let gate = Gate::closed();
    let mut inner = MockRead::new();
    inner
        .expect_dashboard()
        .times(64)
        .returning(|_| Ok(page(&["{\"n\":1}"], None)));
    let read = GatedRead {
        gate: gate.clone(),
        inner,
    };
    let (router, _clock) = app(read, MockSettings::new(), MockDb::new());
    let held: Vec<_> = (0..64)
        .map(|_| {
            let r = router.clone();
            tokio::spawn(async move { send(&r, get("/v1/dashboard")).await })
        })
        .collect();
    gate.wait_entered(64).await;

    let (status, headers, body) = send(&router, get("/v1/dashboard")).await;
    assert_problem(status, &headers, &body, 503, "BUSY");
    assert_eq!(body["code_num"], 3004);
    assert!(body["retry_after_ms"].is_u64(), "retry_after_ms: {body}");
    assert!(
        held.iter().all(|h| !h.is_finished()),
        "the 64 are still pending"
    );

    let (status, _, _) = send(&router, get("/v1/healthz")).await;
    assert_eq!(status, StatusCode::OK, "healthz while 64 permits are taken");

    gate.open(64);
    for h in held {
        let (status, _, _) = h.await.expect("task");
        assert_eq!(status, StatusCode::OK);
    }

    // Part 2: read deadline 5 s on the fake clock.
    let gate = Gate::closed();
    let read = GatedRead {
        gate: gate.clone(),
        inner: MockRead::new(),
    };
    let (router, clock) = app(read, MockSettings::new(), MockDb::new());
    let call = tokio::spawn(async move { send(&router, get("/v1/status")).await });
    gate.wait_entered(1).await;
    expire(&clock, &call, Duration::from_millis(5000)).await;
    let (status, headers, body) = call.await.expect("task");
    assert_problem(status, &headers, &body, 504, "DEADLINE");
    assert_eq!(body["code_num"], 3003);

    // Part 2: UI save deadline 1.5 s on the fake clock.
    let gate = Gate::closed();
    let settings = GatedSettings {
        gate: gate.clone(),
        inner: MockSettings::new(),
    };
    let (router, clock) = app(MockRead::new(), settings, MockDb::new());
    let call = tokio::spawn(async move {
        send(
            &router,
            patch("/v1/settings/ui.theme", "{\"value\":\"dark\"}"),
        )
        .await
    });
    gate.wait_entered(1).await;
    expire(&clock, &call, Duration::from_millis(1500)).await;
    let (status, headers, body) = call.await.expect("task");
    assert_problem(status, &headers, &body, 504, "DEADLINE");
}

/// Advances to 1 ms before `deadline` and checks the call is still open, then reaches it.
async fn expire<T>(clock: &FakeClock, call: &tokio::task::JoinHandle<T>, deadline: Duration) {
    clock.advance(deadline - Duration::from_millis(1));
    settle().await;
    assert!(!call.is_finished(), "no 504 before {deadline:?}");
    clock.advance(Duration::from_millis(1));
}
