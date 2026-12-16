//! CR-164 (D-644): `GET /v1/vaults` (paths/vaults.yaml `listVaults`) on the router core-bin serves,
//! `app::router`.
//!
//! - Test database: every `contracts/sql/NNNN_*.sql` on a fresh schema, a Test-mode state with
//!   the `PgDb` in `set_pg`. 200 with the two sql/0004 seed vaults in id order, exactly
//!   `{id, version, name, active}` each; after a third row by bound SQL the ids still ascend.
//!   Without `TOOLAAH_TEST_DB_URL` it prints `SKIP db`.
//! - No Postgres handle (`MockDb`): 503 / 3004.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::Value;
use toolaah_core_bin::app;
use toolaah_core_bin::state::{Mode, StateBuilder};
use toolaah_core_bin::wire::vaults::VAULTS;
use toolaah_ports::{MockDb, MockRead, MockSettings};
use tower::ServiceExt;

/// `GET` `uri` on `app`; the status and the JSON body (`Null` when empty).
async fn get(app: Router, uri: &str) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
}

/// With no Postgres handle (`MockDb`) the list is 503 / 3004.
#[tokio::test]
async fn wire_vaults_without_pg_is_503_3004() {
    let mut b = StateBuilder::new(
        common::clock(),
        Arc::new(MockDb::new()),
        Arc::new(common::FakeMon::healthy()),
    );
    b.set_read(Arc::new(MockRead::new()));
    b.set_settings(Arc::new(MockSettings::new()));
    b.mark_mock("Read");
    b.mark_mock("Settings");
    let state = match b.build(Mode::Test) {
        Ok(s) => s,
        Err(e) => panic!("test build failed: {e}"),
    };
    let app = match app::router(&state) {
        Ok(r) => r,
        Err(e) => panic!("router failed: exit {}: {e}", e.exit_code()),
    };
    let (st, body) = get(app, VAULTS).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["code_num"], 3004, "{body}");
}

/// With a `PgDb` on a fresh schema: the seeded vaults, then ascending ids after one more row.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wire_vaults_lists_the_seeded_vaults_in_id_order() {
    use toolaah_db::db::{DbConfig, PgDb};

    let Some(db) = common::full_db("cr164_vaults").await else {
        return;
    };
    let pg = Arc::new(
        PgDb::new(
            DbConfig::new(common::scoped_url(&db.schema)),
            common::clock(),
        )
        .unwrap(),
    );
    let mut b = StateBuilder::new(
        common::clock(),
        pg.clone(),
        Arc::new(common::FakeMon::healthy()),
    );
    b.set_pg(pg);
    b.set_read(Arc::new(MockRead::new()));
    b.set_settings(Arc::new(MockSettings::new()));
    b.mark_mock("Read");
    b.mark_mock("Settings");
    let state = match b.build(Mode::Test) {
        Ok(s) => s,
        Err(e) => panic!("test build failed: {e}"),
    };
    let app = app::router(&state).unwrap();

    let (st, body) = get(app.clone(), VAULTS).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let want: Value = serde_json::from_str(
        "[{\"id\":1,\"version\":1,\"name\":\"Brinks India Private Limited, Ahmedabad\",\
         \"active\":true},{\"id\":2,\"version\":1,\
         \"name\":\"Brink's India Private Limited, Gift City\",\"active\":false}]",
    )
    .unwrap();
    assert_eq!(body, want);
    for row in body.as_array().unwrap() {
        let mut keys: Vec<&str> = row
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["active", "id", "name", "version"], "{row}");
    }

    let mut c = db.connect().await;
    sqlx::query("INSERT INTO vault (name, active) VALUES ($1, $2)")
        .bind("CR-164 vault")
        .bind(true)
        .execute(&mut c)
        .await
        .unwrap();
    drop(c);
    let (st, body) = get(app, VAULTS).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let ids: Vec<i64> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids.len(), 3, "{body}");
    assert!(
        ids.windows(2).all(|w| w[0] < w[1]),
        "ids not ascending: {ids:?}"
    );

    db.drop_schema().await;
}
