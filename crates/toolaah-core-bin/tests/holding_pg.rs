#![cfg(feature = "postgres")]
//! U2.00z Postgres `HoldingStore` (`workers::holding::PgHoldingStore`) against the
//! `compose.test.yml` `db` profile: `holding::pass` runs N1 (contracts/sql/0020) on real rows, with
//! the M21 queue on the U2.00j `PgOutboxStore`. Each test builds a fresh schema and drops it at the
//! end; without `TOOLAAH_TEST_DB_URL` each test prints `SKIP db` and returns.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection, PgPool};
use toolaah_core_bin::workers::holding::{self, PgHoldingStore};
use toolaah_core_bin::workers::outbox::SeqJitter;
use toolaah_outbox::pg::PgOutboxStore;
use toolaah_outbox::queue::Queue;

const SQL: &[&str] = &[
    "0011_msg_claim.sql",
    "0012_outbox.sql",
    "0013_setting_metric.sql",
    "0020_outbox_holding_lock.sql",
    "0203_outbox_gate.sql",
];

/// A schema, a pool on it, the store and a queue over `PgOutboxStore`.
async fn setup(name: &str) -> Option<(TestDb, PgPool, PgHoldingStore, Queue)> {
    let Some(db) = test_db(name, SQL).await else {
        require_pg::skip("SKIP db: no test database");
        return None;
    };
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(db.opts.clone())
        .await
        .unwrap();
    let store = PgHoldingStore::new(pool.clone());
    let queue = Queue::new(
        Arc::new(PgOutboxStore::new(pool.clone())),
        clock(),
        Arc::new(SeqJitter::new(0)),
    );
    Some((db, pool, store, queue))
}

async fn claim(c: &mut PgConnection, key: &str, state: &str) {
    sqlx::query(
        "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) \
         VALUES ($1, $2, 1, 1, now() + interval '60 s')",
    )
    .bind(key)
    .bind(state)
    .execute(c)
    .await
    .unwrap();
}

/// A due `NEW` row of `kind`; its id.
async fn row(c: &mut PgConnection, kind: &str, payload: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO outbox (kind, payload, due_at) \
         VALUES ($1, $2::jsonb, now() - interval '1 s') RETURNING id",
    )
    .bind(kind)
    .bind(payload)
    .fetch_one(c)
    .await
    .unwrap()
}

async fn state_of(c: &mut PgConnection, id: i64) -> String {
    sqlx::query_scalar("SELECT state FROM outbox WHERE id = $1")
        .bind(id)
        .fetch_one(c)
        .await
        .unwrap()
}

async fn count(c: &mut PgConnection, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(c).await.unwrap()
}

/// A claim `IN_PROGRESS`: the row ends `DONE` with exactly one `wa_reply` queued.
#[tokio::test]
async fn holding_pg_in_progress_sends_once() {
    let Some((db, pool, store, queue)) = setup("hold_ip").await else {
        return;
    };
    let mut c = db.connect().await;
    claim(&mut c, "k1", "IN_PROGRESS").await;
    let id = row(&mut c, "holding", r#"{"claim_key":"k1","text":"hold"}"#).await;

    let pass = holding::pass(&store, &queue).await.unwrap();
    assert_eq!((pass.sent, pass.left, pass.skipped), (1, 0, 0));
    assert_eq!(state_of(&mut c, id).await, "DONE");
    assert_eq!(
        count(
            &mut c,
            "SELECT count(*) FROM outbox WHERE kind = 'wa_reply'"
        )
        .await,
        1
    );
    let reply: String =
        sqlx::query_scalar("SELECT payload->>'claim_key' FROM outbox WHERE kind = 'wa_reply'")
            .fetch_one(&mut c)
            .await
            .unwrap();
    assert_eq!(reply, "k1", "the holding payload is the reply");

    // A second pass finds nothing due.
    let pass = holding::pass(&store, &queue).await.unwrap();
    assert_eq!((pass.sent, pass.left, pass.skipped), (0, 0, 0));
    pool.close().await;
    drop(c);
    db.drop_schema().await;
}

/// A claim already `DONE`: nothing is sent and the row stays `NEW` for the save txn (F19).
#[tokio::test]
async fn holding_pg_done_claim_left() {
    let Some((db, pool, store, queue)) = setup("hold_done").await else {
        return;
    };
    let mut c = db.connect().await;
    claim(&mut c, "k2", "DONE").await;
    let id = row(&mut c, "holding", r#"{"claim_key":"k2"}"#).await;

    let pass = holding::pass(&store, &queue).await.unwrap();
    assert_eq!((pass.sent, pass.left, pass.skipped), (0, 1, 0));
    assert_eq!(state_of(&mut c, id).await, "NEW");
    assert_eq!(
        count(
            &mut c,
            "SELECT count(*) FROM outbox WHERE kind = 'wa_reply'"
        )
        .await,
        0
    );
    pool.close().await;
    drop(c);
    db.drop_schema().await;
}

/// A row locked by another open txn is skipped at once, not waited on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn holding_pg_locked_row_skipped() {
    let Some((db, pool, store, queue)) = setup("hold_lock").await else {
        return;
    };
    let mut c = db.connect().await;
    claim(&mut c, "k3", "IN_PROGRESS").await;
    let id = row(&mut c, "holding", r#"{"claim_key":"k3"}"#).await;

    let mut other = db.connect().await;
    let mut otx = other.begin().await.unwrap();
    sqlx::query("SELECT id FROM outbox WHERE id = $1 FOR UPDATE")
        .bind(id)
        .execute(&mut *otx)
        .await
        .unwrap();

    let pass = tokio::time::timeout(Duration::from_secs(5), holding::pass(&store, &queue))
        .await
        .expect("the pass never blocks on a locked row")
        .unwrap();
    assert_eq!((pass.sent, pass.left, pass.skipped), (0, 0, 1));
    otx.rollback().await.unwrap();
    assert_eq!(state_of(&mut c, id).await, "NEW");
    assert_eq!(
        count(
            &mut c,
            "SELECT count(*) FROM outbox WHERE kind = 'wa_reply'"
        )
        .await,
        0
    );
    pool.close().await;
    drop((c, other));
    db.drop_schema().await;
}

/// The holding pass touches only `holding` rows: due `render` and `reallot` rows stay `NEW` and
/// nothing is left `CLAIMED`.
#[tokio::test]
async fn holding_pg_claims_only_holding() {
    let Some((db, pool, store, queue)) = setup("hold_kinds").await else {
        return;
    };
    let mut c = db.connect().await;
    claim(&mut c, "k4", "IN_PROGRESS").await;
    let hold = row(&mut c, "holding", r#"{"claim_key":"k4"}"#).await;
    let render = row(&mut c, "render", "{}").await;
    let reallot = row(&mut c, "reallot", r#"{"trade_id":1,"version":1}"#).await;

    let pass = holding::pass(&store, &queue).await.unwrap();
    assert_eq!(pass.sent, 1);
    assert_eq!(state_of(&mut c, hold).await, "DONE");
    assert_eq!(state_of(&mut c, render).await, "NEW");
    assert_eq!(state_of(&mut c, reallot).await, "NEW");
    assert_eq!(
        count(
            &mut c,
            "SELECT count(*) FROM outbox WHERE state = 'CLAIMED'"
        )
        .await,
        0
    );
    pool.close().await;
    drop(c);
    db.drop_schema().await;
}
