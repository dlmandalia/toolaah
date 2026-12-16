//! CR-168 (D-648): `POST /v1/ops/outbox/requeue` (`wire::admin::requeue_router`) over a `MemStore`
//! with one `DEAD` and one `DONE` row.
//!
//! - The bridge bearer comes first: missing, wrong or not `Bearer` is 401 / 1005 with no store call,
//!   and so is any bearer on the `app::router` mount while no token file loads (deny-all).
//! - Then `X-Actor` (1-64 of `[A-Za-z0-9._@-]`) and the body (`{"ids":[...]}`, 1-100 positive
//!   integers, duplicates once): 422 / 1001. No store: 503 / 3004. In every refusal the row stays
//!   `DEAD`.
//! - Success is 200 `{"requeued":[..],"unchanged":[..]}`, ascending; a repeat call is harmless.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use toolaah_api::routes::wa::BridgeAuth;
use toolaah_core_bin::app;
use toolaah_core_bin::state::{Mode, StateBuilder};
use toolaah_core_bin::wire::admin::{PATHS, REQUEUE, requeue_router};
use toolaah_outbox::queue::{Jitter, MemStore, OutboxStore, Queue, Row, RowState};
use toolaah_ports::{MockDb, MockRead, MockSettings, MockTx, Outbox, OutboxKind};
use toolaah_types::OutboxId;
use tower::ServiceExt;

const TOKEN: &str = "bridge-secret-1";

/// The bridge token check: only [`TOKEN`] verifies.
struct Token;

impl BridgeAuth for Token {
    fn verify(&self, token: &str) -> bool {
        token == TOKEN
    }
}

struct NoJitter;

impl Jitter for NoJitter {
    fn sample(&self, _max: Duration) -> Duration {
        Duration::ZERO
    }
}

/// A `MemStore` with one `DEAD` row and one `DONE` row; `(store, dead, done)`.
async fn seeded() -> (Arc<MemStore>, OutboxId, OutboxId) {
    let clock = common::clock();
    let store = Arc::new(MemStore::new(clock.clone()));
    let q = Queue::new(store.clone(), clock, Arc::new(NoJitter));
    let mut inner = MockTx::new();
    inner.expect_commit().returning(|| Ok(()));
    let mut tx = store.begin(Box::new(inner));
    let dead = q
        .enqueue(&mut tx, OutboxKind::WaReply, r#"{"chat_jid":"g1"}"#.into())
        .await
        .unwrap();
    let done = q
        .enqueue(&mut tx, OutboxKind::WaReply, r#"{"chat_jid":"g1"}"#.into())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    for _ in 0..10 {
        q.fail(dead).await.unwrap();
    }
    q.complete(done).await.unwrap();
    assert_eq!(row(&store, dead).state, RowState::Dead);
    (store, dead, done)
}

fn row(store: &MemStore, id: OutboxId) -> Row {
    store
        .snapshot()
        .unwrap()
        .into_iter()
        .find(|r| r.id == id)
        .unwrap()
}

fn router(store: &Arc<MemStore>) -> Router {
    requeue_router(Arc::new(Token), Some(store.clone() as Arc<dyn OutboxStore>))
}

/// `POST` [`REQUEUE`] with `headers` and `body`; the status and the JSON body (`Null` if empty).
async fn post(app: Router, headers: &[(&str, &str)], body: &str) -> (StatusCode, Value) {
    let mut req = Request::builder().method("POST").uri(REQUEUE);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let res = app
        .oneshot(req.body(Body::from(body.to_owned())).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
}

fn bearer() -> String {
    format!("Bearer {TOKEN}")
}

fn ids_body(ids: &[OutboxId]) -> String {
    json!({"ids": ids.iter().map(|id| id.get()).collect::<Vec<_>>()}).to_string()
}

/// Criterion 8: no `Authorization`, a wrong bearer, a non-bearer scheme, an empty bearer, and a
/// wrong bearer with `X-Source: wa`: 401 / 1005, and the row stays `DEAD`.
#[tokio::test]
async fn requeue_missing_or_wrong_bearer_is_401_and_row_stays_dead() {
    let (store, dead, _) = seeded().await;
    let body = ids_body(&[dead]);
    let wrong = format!("Bearer {TOKEN}x");
    let basic = format!("Basic {TOKEN}");
    let cases: [Vec<(&str, &str)>; 6] = [
        vec![("X-Actor", "ops")],
        vec![("Authorization", &wrong), ("X-Actor", "ops")],
        vec![("Authorization", &basic), ("X-Actor", "ops")],
        vec![("Authorization", "Bearer "), ("X-Actor", "ops")],
        vec![("Authorization", TOKEN), ("X-Actor", "ops")],
        vec![
            ("Authorization", &wrong),
            ("X-Actor", "ops"),
            ("X-Source", "wa"),
        ],
    ];
    for headers in cases {
        let (st, problem) = post(router(&store), &headers, &body).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "{headers:?}: {problem}");
        assert_eq!(problem["code_num"], 1005, "{problem}");
        assert_eq!(row(&store, dead).state, RowState::Dead, "{headers:?}");
    }
    // The bearer is checked first: a bad actor and a bad body without a bearer are still 401.
    let (st, problem) = post(router(&store), &[("X-Actor", "a b")], "{}").await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{problem}");
    assert_eq!(row(&store, dead).attempts, 10);
}

/// Criterion 8: a missing or bad `X-Actor` and every bad body are 422 / 1001; the row stays `DEAD`.
#[tokio::test]
async fn requeue_bad_actor_or_body_is_422_and_row_stays_dead() {
    let (store, dead, _) = seeded().await;
    let auth = bearer();
    let body = ids_body(&[dead]);
    let long = "a".repeat(65);
    for actor in [
        None,
        Some(""),
        Some("a b"),
        Some("ops/1"),
        Some(long.as_str()),
    ] {
        let mut headers = vec![("Authorization", auth.as_str())];
        if let Some(a) = actor {
            headers.push(("X-Actor", a));
        }
        let (st, problem) = post(router(&store), &headers, &body).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{actor:?}: {problem}");
        assert_eq!(problem["code_num"], 1001, "{problem}");
    }
    let too_many = json!({"ids": (1..=101).collect::<Vec<i64>>()}).to_string();
    let extra = format!(r#"{{"ids":[{}],"all":true}}"#, dead.get());
    let bad_bodies = [
        "",
        "not json",
        "[1]",
        "{}",
        r#"{"ids":[]}"#,
        r#"{"ids":1}"#,
        r#"{"ids":["1"]}"#,
        r#"{"ids":[1.5]}"#,
        r#"{"ids":[0]}"#,
        r#"{"ids":[-3]}"#,
        r#"{"ids":[null]}"#,
        too_many.as_str(),
        extra.as_str(),
    ];
    let headers = [("Authorization", auth.as_str()), ("X-Actor", "ops")];
    for bad in bad_bodies {
        let (st, problem) = post(router(&store), &headers, bad).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {problem}");
        assert_eq!(problem["code_num"], 1001, "{problem}");
        assert_eq!(row(&store, dead).state, RowState::Dead, "{bad}");
    }
    let r = row(&store, dead);
    assert_eq!((r.state, r.attempts), (RowState::Dead, 10));
}

/// Criterion 8: no store (no `PgDb`) is 503 / 3004 once the bearer, actor and body pass.
#[tokio::test]
async fn requeue_without_store_is_503_3004() {
    let app = requeue_router(Arc::new(Token), None);
    let auth = bearer();
    let headers = [("Authorization", auth.as_str()), ("X-Actor", "ops")];
    let (st, problem) = post(app, &headers, r#"{"ids":[1]}"#).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{problem}");
    assert_eq!(problem["code_num"], 3004, "{problem}");
}

/// Criterion 9: the `DEAD` row is requeued (NEW, attempts 0), the `DONE` one is unchanged, both
/// ascending; the same call again requeues nothing; duplicates count once.
#[tokio::test]
async fn requeue_success_then_repeat_is_harmless() {
    let (store, dead, done) = seeded().await;
    let auth = bearer();
    let headers = [("Authorization", auth.as_str()), ("X-Actor", "ops")];
    let done_before = row(&store, done);

    let (st, body) = post(router(&store), &headers, &ids_body(&[done, dead, dead])).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({"requeued": [dead.get()], "unchanged": [done.get()]})
    );
    let r = row(&store, dead);
    assert_eq!(
        (r.state, r.attempts, r.claim_until),
        (RowState::New, 0, None)
    );
    assert_eq!(row(&store, done), done_before);

    let (st, body) = post(router(&store), &headers, &ids_body(&[dead, done])).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({"requeued": [], "unchanged": [dead.get(), done.get()]})
    );
    assert_eq!(row(&store, dead).state, RowState::New);
}

/// Criteria 8 and 9 on the served router (`app::router_with_bridge_token`): the route is mounted
/// at every `PATHS` entry. With no token file every bearer is 401 (deny-all); with one, the right
/// bearer reaches the handler, which answers 503 / 3004 on a state without a `PgDb`.
#[tokio::test]
async fn requeue_is_mounted_in_the_core_router() {
    assert_eq!(PATHS, [REQUEUE]);
    let mut b = StateBuilder::new(
        common::clock(),
        Arc::new(MockDb::new()),
        Arc::new(common::FakeMon::healthy()),
    );
    b.set_read(Arc::new(MockRead::new()));
    b.set_settings(Arc::new(MockSettings::new()));
    b.mark_mock("Read");
    b.mark_mock("Settings");
    let state = b.build(Mode::Test).unwrap();
    let auth = bearer();
    let headers = [("Authorization", auth.as_str()), ("X-Actor", "ops")];

    let dir = std::env::temp_dir().join(format!("cr168_requeue_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let missing = dir.join("missing");
    let app = app::router_with_bridge_token(&state, &missing).unwrap();
    let (st, problem) = post(app, &headers, r#"{"ids":[1]}"#).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "deny-all: {problem}");
    assert_eq!(problem["code_num"], 1005, "{problem}");

    let file = dir.join("token");
    std::fs::write(&file, TOKEN).unwrap();
    let app = app::router_with_bridge_token(&state, &file).unwrap();
    let (st, problem) = post(app.clone(), &headers, r#"{"ids":[1]}"#).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{problem}");
    assert_eq!(problem["code_num"], 3004, "{problem}");
    let (st, problem) = post(app, &[("X-Actor", "ops")], r#"{"ids":[1]}"#).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{problem}");
    std::fs::remove_dir_all(&dir).unwrap();
}
