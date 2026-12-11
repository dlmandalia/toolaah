//! AT-FR-1-a: no login, password or session route exists, and every GET route answers without a write.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use toolaah_ports::{MockDb, MockRead, MockSettings, Setting};
use toolaah_types::Version;

use crate::fakes::{app, get, page, send};

#[tokio::test]
async fn edge_read_at_fr_1_a() {
    let mut read = MockRead::new();
    read.expect_dashboard()
        .times(1)
        .returning(|_| Ok(page(&[], None)));
    read.expect_status()
        .times(1)
        .returning(|_| Ok(page(&[], None)));
    read.expect_pending()
        .times(1)
        .returning(|_| Ok(page(&[], None)));
    read.expect_events()
        .times(1)
        .returning(|_, _, _| Ok(page(&[], None)));
    let mut settings = MockSettings::new();
    settings
        .expect_get()
        .times(1)
        .returning(|k| Ok(Setting::new(k, Version::new(1), "true")));
    settings.expect_set().times(0);
    let mut db = MockDb::new();
    db.expect_quorum_probe().times(1).returning(|| Ok(()));
    let (app, _clock) = app(read, settings, db);

    for path in ["/v1/login", "/v1/password", "/v1/session"] {
        let (status, _, _) = send(&app, get(path)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "GET {path}");
        let post = Request::post(path).body(Body::from("{}")).expect("request");
        let (status, _, _) = send(&app, post).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "POST {path}");
    }

    for path in [
        "/v1/dashboard",
        "/v1/status",
        "/v1/pending",
        "/v1/events",
        "/v1/settings/ui.theme",
        "/v1/healthz",
        "/v1/readyz",
    ] {
        let (status, _, body) = send(&app, get(path)).await;
        assert_eq!(status, StatusCode::OK, "GET {path}: {body}");
    }
}
