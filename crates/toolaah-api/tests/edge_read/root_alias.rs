//! CR-148 (D-628): root `/healthz` and `/readyz` answer as `/v1/healthz` and `/v1/readyz`, in the
//! ready and the quorum-lost case, and stay outside the concurrency limit like the `/v1` paths.

use axum::http::StatusCode;
use serde_json::Value;
use toolaah_ports::{Error, ErrorCode, MockDb, MockRead, MockSettings};

use crate::fakes::{Gate, GatedRead, app, assert_problem, get, page, send};

/// The body without the per-process `trace_id`, so two problems compare equal.
fn untraced(mut body: Value) -> Value {
    if let Some(obj) = body.as_object_mut() {
        obj.remove("trace_id");
    }
    body
}

#[tokio::test]
async fn edge_read_root_alias_ready() {
    let mut db = MockDb::new();
    db.expect_quorum_probe().times(2).returning(|| Ok(()));
    let (app, _clock) = app(MockRead::new(), MockSettings::new(), db);

    for (root, v1) in [("/healthz", "/v1/healthz"), ("/readyz", "/v1/readyz")] {
        let (root_status, _, root_body) = send(&app, get(root)).await;
        let (v1_status, _, v1_body) = send(&app, get(v1)).await;
        assert_eq!(root_status, StatusCode::OK, "GET {root}: {root_body}");
        assert_eq!(root_status, v1_status, "GET {root} vs GET {v1}");
        assert_eq!(root_body, v1_body, "GET {root} vs GET {v1}");
    }
}

#[tokio::test]
async fn edge_read_root_alias_quorum_lost() {
    let mut db = MockDb::new();
    db.expect_quorum_probe()
        .times(2)
        .returning(|| Err(Error::new(ErrorCode::QuorumLost, "standby gone")));
    let (app, _clock) = app(MockRead::new(), MockSettings::new(), db);

    let (status, headers, root_body) = send(&app, get("/readyz")).await;
    assert_problem(status, &headers, &root_body, 503, "QUORUM_LOST");
    let (status, headers, v1_body) = send(&app, get("/v1/readyz")).await;
    assert_problem(status, &headers, &v1_body, 503, "QUORUM_LOST");
    assert_eq!(untraced(root_body), untraced(v1_body));

    let (status, _, body) = send(&app, get("/healthz")).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "GET /healthz with quorum lost: {body}"
    );
}

#[tokio::test]
async fn edge_read_root_alias_outside_limit() {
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
    let mut db = MockDb::new();
    db.expect_quorum_probe().times(1).returning(|| Ok(()));
    let (router, _clock) = app(read, MockSettings::new(), db);
    let held: Vec<_> = (0..64)
        .map(|_| {
            let r = router.clone();
            tokio::spawn(async move { send(&r, get("/v1/dashboard")).await })
        })
        .collect();
    gate.wait_entered(64).await;

    let (status, headers, body) = send(&router, get("/v1/dashboard")).await;
    assert_problem(status, &headers, &body, 503, "BUSY");
    for path in ["/healthz", "/readyz"] {
        let (status, _, body) = send(&router, get(path)).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "GET {path} while 64 permits are taken: {body}"
        );
    }
    assert!(
        held.iter().all(|h| !h.is_finished()),
        "the 64 are still pending"
    );

    gate.open(64);
    for h in held {
        let (status, _, _) = h.await.expect("task");
        assert_eq!(status, StatusCode::OK);
    }
}
