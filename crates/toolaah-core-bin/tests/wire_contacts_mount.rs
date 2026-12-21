//! CR-201 (D-681): `GET`/`POST`/`PATCH`/`DELETE /v1/parties/{id}/contacts` and
//! `PATCH /v1/parties/{id}/send-switch` (U2.45, paths/contacts.yaml) on the router core-bin serves,
//! `app::router`. The state is a Test-mode `StateBuilder` with the api's `Read` / `Settings` mocks.
//!
//! - No Postgres handle (`MockDb`): every method on both paths answers 503 / 3004, never 404 / 405.
//! - `X-Source: wa` with any bearer is 401 / 1005, slot set or unset, with or without a bridge
//!   token file: these routes always get the deny-all bridge auth.
//! - Test database: every `contracts/sql/NNNN_*.sql` on a fresh schema plus one party, the real
//!   `wire::contacts::wire` over the `PgDb`; `POST` 201, `GET` lists it, the switch `PATCH` with
//!   `If-Match: 1` is 200 with an `ETag`. Without `TOOLAAH_TEST_DB_URL` it prints `SKIP db`.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::{Value, json};
use toolaah_core_bin::app;
use toolaah_core_bin::state::{AppState, Deps, Mode, StateBuilder};
use toolaah_core_bin::wire::contacts::{CONTACTS, PATHS, SEND_SWITCH};
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ports::{MockDb, MockLedger, MockOutbox, MockRead, MockSettings};
use tower::ServiceExt;

const TOKEN: &str = "cr201-bridge-token";

/// A Test-mode builder over `db` with the api mocks.
fn builder(db: Arc<dyn toolaah_ports::Db>) -> StateBuilder {
    let mut b = StateBuilder::new(common::clock(), db, Arc::new(common::FakeMon::healthy()));
    b.set_read(Arc::new(MockRead::new()));
    b.set_settings(Arc::new(MockSettings::new()));
    b.mark_mock("Read");
    b.mark_mock("Settings");
    b
}

/// `Deps` over `pg` with mock settings, outbox and ledger.
fn deps(pg: Arc<PgDb>) -> Deps {
    Deps {
        db: pg.clone(),
        clock: common::clock(),
        settings: Arc::new(MockSettings::new()),
        outbox: Arc::new(MockOutbox::new()),
        ledger: Arc::new(MockLedger::new()),
        pg: Some(pg),
        units: None,
    }
}

/// A state without the contacts slot (no `PgDb`).
fn unset_state() -> AppState {
    let state = builder(Arc::new(MockDb::new())).build(Mode::Test).unwrap();
    assert!(state.contacts.is_none());
    state
}

/// A state whose contacts slot the real `wire` set over a lazy `PgDb` on an unreachable URL.
fn set_state() -> AppState {
    let pg = Arc::new(
        PgDb::new(
            DbConfig::new("postgres://toolaah_app@127.0.0.1:1/none"),
            common::clock(),
        )
        .unwrap(),
    );
    let mut b = builder(Arc::new(MockDb::new()));
    toolaah_core_bin::wire::contacts::wire(&mut b, &deps(pg));
    let state = b.build(Mode::Test).unwrap();
    assert!(state.contacts.is_some());
    state
}

fn served(state: &AppState) -> Router {
    match app::router(state) {
        Ok(r) => r,
        Err(e) => panic!("router failed: exit {}: {e}", e.exit_code()),
    }
}

/// Sends one request; the status, headers and the JSON body (`Null` when empty).
async fn send(
    app: Router,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, HeaderMap, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let req = match body {
        Some(b) => req
            .header("Content-Type", "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
    };
    (status, headers, body)
}

/// The UI write headers: `X-Source: ui`, `X-Actor`, `Idempotency-Key` and `If-Match`, no
/// `Authorization`.
const UI: [(&str, &str); 4] = [
    ("X-Source", "ui"),
    ("X-Actor", "ui"),
    ("Idempotency-Key", "k-cr201"),
    ("If-Match", "1"),
];

/// The five method / path pairs `wire::contacts::router` serves, with a valid body each.
fn calls() -> Vec<(&'static str, &'static str, Option<Value>)> {
    vec![
        ("GET", "/v1/parties/1/contacts", None),
        (
            "POST",
            "/v1/parties/1/contacts",
            Some(json!({"number": "919800000001", "nickname": "Ravi", "source_msg_id": "m-1"})),
        ),
        (
            "PATCH",
            "/v1/parties/1/contacts?contact_id=1",
            Some(json!({"nickname": "Ravi K"})),
        ),
        ("DELETE", "/v1/parties/1/contacts?contact_id=1", None),
        (
            "PATCH",
            "/v1/parties/1/send-switch",
            Some(json!({"on": true})),
        ),
    ]
}

/// 7a: with no Postgres handle every method on both paths is 503 / 3004, never 404 or 405.
#[tokio::test]
async fn contacts_mount_without_pg_is_503_3004() {
    assert_eq!(PATHS, [CONTACTS, SEND_SWITCH]);
    let app = served(&unset_state());
    for (method, uri, body) in calls() {
        let (st, _, problem) = send(app.clone(), method, uri, &UI, body).await;
        assert_eq!(
            st,
            StatusCode::SERVICE_UNAVAILABLE,
            "{method} {uri}: {problem}"
        );
        assert_eq!(problem["code_num"], 3004, "{method} {uri}: {problem}");
    }
}

/// `POST` a contact as `wa` with `bearer`; the status and the problem.
async fn wa_post(app: Router, bearer: &str) -> (StatusCode, Value) {
    let auth = format!("Bearer {bearer}");
    let headers = [
        ("X-Source", "wa"),
        ("X-Actor", "919800000001"),
        ("Idempotency-Key", "k-wa"),
        ("Authorization", auth.as_str()),
    ];
    let body = json!({"number": "919800000009"});
    let (st, _, problem) = send(app, "POST", "/v1/parties/1/contacts", &headers, Some(body)).await;
    (st, problem)
}

/// 7b: `X-Source: wa` with any bearer is 401 / 1005, slot set or unset, and with a bridge token
/// file whose token is the bearer sent.
#[tokio::test]
async fn contacts_mount_refuses_wa_whatever_the_bearer() {
    let dir = std::env::temp_dir().join(format!("cr201_contacts_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("token");
    std::fs::write(&file, TOKEN).unwrap();
    for (name, state) in [("unset", unset_state()), ("set", set_state())] {
        for bearer in ["anything", TOKEN] {
            let (st, problem) = wa_post(served(&state), bearer).await;
            assert_eq!(st, StatusCode::UNAUTHORIZED, "{name} {bearer}: {problem}");
            assert_eq!(problem["code_num"], 1005, "{name} {bearer}: {problem}");
        }
        let app = app::router_with_bridge_token(&state, &file).unwrap();
        for bearer in ["anything", TOKEN] {
            let (st, problem) = wa_post(app.clone(), bearer).await;
            assert_eq!(
                st,
                StatusCode::UNAUTHORIZED,
                "{name} file {bearer}: {problem}"
            );
            assert_eq!(problem["code_num"], 1005, "{name} file {bearer}: {problem}");
        }
        // A `ui` request carrying the loaded bridge token is refused too.
        let mut headers = UI.to_vec();
        let auth = format!("Bearer {TOKEN}");
        headers.push(("Authorization", auth.as_str()));
        let (st, _, problem) = send(app, "GET", "/v1/parties/1/contacts", &headers, None).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "{name} ui bearer: {problem}");
        assert_eq!(problem["code_num"], 1005, "{name} ui bearer: {problem}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The existing mounts still answer next to the contacts mount: readyz, the report slot and the
/// api's `/v1/parties` route (no route conflict).
#[tokio::test]
async fn contacts_mount_keeps_the_other_routes() {
    let app = served(&unset_state());
    let (st, _, body) = send(app.clone(), "GET", "/v1/readyz", &[], None).await;
    assert_ne!(st, StatusCode::NOT_FOUND, "readyz: {body}");
    let (st, _, body) = send(
        app.clone(),
        "GET",
        "/v1/reports/pending-delivery",
        &[("X-Source", "ui")],
        None,
    )
    .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "report: {body}");
    assert_eq!(body["code_num"], 3004, "report: {body}");
    let (st, _, body) = send(app, "GET", "/v1/parties/1", &[("X-Source", "ui")], None).await;
    assert_ne!(st, StatusCode::NOT_FOUND, "parties: {body}");
    assert_ne!(st, StatusCode::METHOD_NOT_ALLOWED, "parties: {body}");
}

/// 7c: on a fresh schema with one party, the real `wire` step: `POST` 201, `GET` lists it, the
/// switch `PATCH` with `If-Match: 1` is 200 with an `ETag`.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn contacts_mount_round_trips_on_postgres() {
    let Some(db) = common::full_db("cr201_contacts").await else {
        return;
    };
    let mut c = db.connect().await;
    let party: i64 = sqlx::query_scalar(
        "WITH le AS (INSERT INTO legal_entity (name, gstin) \
         VALUES ('Party C1', '24CCCCC0000C1Z5') RETURNING id) \
         INSERT INTO party (code, display_name, legal_entity_id) \
         SELECT 'C1', 'Party C1', id FROM le RETURNING id",
    )
    .fetch_one(&mut c)
    .await
    .unwrap();
    drop(c);
    let pg = Arc::new(
        PgDb::new(
            DbConfig::new(common::scoped_url(&db.schema)),
            common::clock(),
        )
        .unwrap(),
    );
    let mut b = builder(pg.clone());
    b.set_pg(pg.clone());
    toolaah_core_bin::wire::contacts::wire(&mut b, &deps(pg));
    let state = b.build(Mode::Test).unwrap();
    let app = served(&state);
    let uri = format!("/v1/parties/{party}/contacts");

    let body = json!({"number": "919800000001", "nickname": "Ravi", "source_msg_id": "m-1"});
    let (st, _, saved) = send(app.clone(), "POST", &uri, &UI[..3], Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{saved}");
    assert_eq!(saved["number"], "919800000001", "{saved}");

    let (st, _, list) = send(app.clone(), "GET", &uri, &[("X-Source", "ui")], None).await;
    assert_eq!(st, StatusCode::OK, "{list}");
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0]["id"], saved["id"], "{list:?}");

    let uri = format!("/v1/parties/{party}/send-switch");
    let (st, headers, sw) = send(app, "PATCH", &uri, &UI, Some(json!({"on": true}))).await;
    assert_eq!(st, StatusCode::OK, "{sw}");
    assert!(headers.contains_key("etag"), "{headers:?}");
    assert_eq!(sw["send_on"], true, "{sw}");

    db.drop_schema().await;
}
