//! CR-144 (D-624; evidence/U2.08/defects.md D7): the bridge seams in `src/bridge.rs`.
//! `BridgeToken` loads the bridge token file and checks bearers; `WaOutbox` is the
//! `GET /v1/wa/outbox` long-poll and the ack over the M21 queue. The token and outbox cases run on
//! temp files, M21 `MemStore` and `FakeClock`; the CR-149 cases wrap `MemStore` in a test-local
//! `OutboxStore` whose `fail` errors for one row; the kind-scoping case runs on the test database
//! (prints `SKIP db` without one); the router cases call `app::router_with_bridge_token` on a
//! Test-mode state with the api's `Read` / `Settings` mocks. CR-158 (D-638): the right-bearer
//! router case runs on the test database, with `wire::wa` and `wire::wa_flow` on `Deps` carrying the
//! `PgDb`, so `/v1/wa/*` is mounted and answers 200 (prints `SKIP db` without one). CR-163
//! (D-643): `bridge_seams_pg_outbox_waits_on_real_time` runs `bridge::outbox_from` on the test
//! database with a never-advanced `FakeClock` and a `SystemClock` wait clock: an empty poll ends
//! after about `wait_ms` of real time and a row inserted during a poll is returned by it (prints
//! `SKIP db` without one). CR-166 (D-646): a post-only row stays `CLAIMED` until its ack and is
//! handed out again after the lease; the ack records the sent id through the `SentIds` seam (a
//! recording fake here, `PgSentIds` in `bridge_seams_pg_kinds_and_ack`) before the row is `DONE`.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use common::*;
use serde_json::Value;
use toolaah_api::routes::wa::{BridgeAuth, WaOutboxSource};
use toolaah_clock::{FakeClock, UtcTime};
use toolaah_core_bin::app;
use toolaah_core_bin::bridge::{BridgeToken, POLL_STEP, SentIds, SentIdsFuture, WaOutbox};
use toolaah_core_bin::state::{Mode, StateBuilder};
use toolaah_core_bin::workers::outbox::SeqJitter;
use toolaah_outbox::queue::{
    CLAIM_LEASE, ClaimedRow, DeadRow, MemStore, OutboxStore, Queue, RowState,
};
use toolaah_ports::*;
use toolaah_types::OutboxId;
use tower::ServiceExt;

const TOKEN: &str = "s3cret";

// ---------------------------------------------------------------- token

/// A fresh temp file path for `name` (not created).
fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("cr144-{name}-{}", std::process::id()))
}

/// `contents` written to a fresh temp file for `name`; its path.
fn token_file(name: &str, contents: &str) -> PathBuf {
    let path = temp_path(name);
    std::fs::write(&path, contents).unwrap();
    path
}

fn load(name: &str, contents: &str) -> Option<BridgeToken> {
    let path = token_file(name, contents);
    let token = BridgeToken::load(&path);
    std::fs::remove_file(&path).unwrap();
    token
}

#[test]
fn bridge_seams_token_right_is_true() {
    let token = load("right", "s3cret\n").expect("a token file loads");
    assert!(token.verify(TOKEN));
}

#[test]
fn bridge_seams_token_wrong_is_false() {
    let token = load("wrong", "s3cret\n").expect("a token file loads");
    for wrong in ["s3creT", "s3cre", "s3cret1", ""] {
        assert!(!token.verify(wrong), "{wrong:?} must not verify");
    }
}

#[test]
fn bridge_seams_token_missing_or_empty_is_none() {
    assert!(
        BridgeToken::load(&temp_path("missing")).is_none(),
        "missing"
    );
    assert!(load("empty", "").is_none(), "empty");
    assert!(load("blank", " \n\t \r\n").is_none(), "whitespace only");
}

#[test]
fn bridge_seams_token_value_never_printed() {
    let token = load("debug", "s3cret\n").expect("a token file loads");
    let debug = format!("{token:?}");
    assert!(!debug.contains(TOKEN), "{debug}");
    assert_eq!(debug, "BridgeToken(***)");
}

// ---------------------------------------------------------------- outbox

/// A `SentIds` fake over `store`: records each `(id, gowa_msg_id, row state then)`, or fails
/// every call with `BUSY` when `fail` is set.
struct Sent {
    store: Arc<MemStore>,
    fail: bool,
    seen: Mutex<Vec<(OutboxId, String, RowState)>>,
}

impl Sent {
    fn new(store: &Arc<MemStore>, fail: bool) -> Arc<Sent> {
        Arc::new(Sent {
            store: store.clone(),
            fail,
            seen: Mutex::new(Vec::new()),
        })
    }

    fn seen(&self) -> Vec<(OutboxId, String, RowState)> {
        self.seen.lock().unwrap().clone()
    }
}

impl SentIds for Sent {
    fn record<'a>(&'a self, id: OutboxId, gowa_msg_id: &'a str) -> SentIdsFuture<'a> {
        Box::pin(async move {
            if self.fail {
                return Err(Error::new(ErrorCode::Busy, "sent ids down"));
            }
            let state = self.store.snapshot()?.into_iter().find(|r| r.id == id);
            if let Some(row) = state {
                self.seen
                    .lock()
                    .unwrap()
                    .push((id, gowa_msg_id.to_owned(), row.state));
            }
            Ok(())
        })
    }
}

/// A `MemStore` queue on `clock`, and the source over it with a recording `SentIds`.
fn source(clock: &Arc<FakeClock>) -> (Arc<MemStore>, Arc<WaOutbox>) {
    let (store, _, src) = recorded_source(clock, false);
    (store, src)
}

/// As [`source`], also returning the `SentIds` fake (failing every call when `fail`).
fn recorded_source(
    clock: &Arc<FakeClock>,
    fail: bool,
) -> (Arc<MemStore>, Arc<Sent>, Arc<WaOutbox>) {
    let store = Arc::new(MemStore::new(clock.clone()));
    let queue = Queue::new(store.clone(), clock.clone(), Arc::new(SeqJitter::new(0)));
    let sent = Sent::new(&store, fail);
    let src = WaOutbox::new(Arc::new(queue), sent.clone(), clock.clone());
    (store, sent, Arc::new(src))
}

/// A committed, due row of `kind` with `payload`; its id.
async fn insert(store: &MemStore, kind: &'static str, payload: &str) -> OutboxId {
    let mut inner = MockTx::new();
    inner.expect_commit().returning(|| Ok(()));
    let mut tx = store.begin(Box::new(inner));
    let id = store
        .insert(&mut tx, kind, payload.to_string(), Duration::ZERO)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    id
}

fn ack() -> WaAck {
    ack_as("gowa-1")
}

fn ack_as(gowa_msg_id: &str) -> WaAck {
    let t = UtcTime::from_unix_micros(START);
    WaAck::new(gowa_msg_id, t, t, t, t)
}

fn state(store: &MemStore, id: OutboxId) -> RowState {
    let row = store.snapshot().unwrap().into_iter().find(|r| r.id == id);
    row.unwrap().state
}

/// The ids one `wait_ms = 0` poll hands out.
async fn poll_ids(src: &WaOutbox) -> Vec<OutboxId> {
    let page = src.outbox(None, 0).await.unwrap();
    page.items.iter().map(|i| i.id).collect()
}

#[tokio::test]
async fn bridge_seams_outbox_returns_due_reply() {
    let clock = clock();
    let (store, src) = source(&clock);
    let id = insert(
        &store,
        "wa_reply",
        r#"{"chat_jid":"g1","reply_to":"m1","text":"hi"}"#,
    )
    .await;

    let page = src.outbox(Some("c-1".into()), 0).await.unwrap();
    assert_eq!(page.next_cursor, None);
    assert_eq!(page.items.len(), 1, "{page:?}");
    let item = &page.items[0];
    assert_eq!(item.id, id);
    assert_eq!(item.kind, WaOutKind::Reply);
    assert_eq!(item.chat_jid, "g1");
    assert_eq!(item.reply_to.as_deref(), Some("m1"));
    assert_eq!(item.text.as_deref(), Some("hi"));
    assert_eq!(item.emoji, None);
}

#[tokio::test]
async fn bridge_seams_outbox_maps_react_and_file() {
    let clock = clock();
    let (store, src) = source(&clock);
    insert(
        &store,
        "wa_react",
        r#"{"chat_jid":"g1","reply_to":"m1","emoji":"ok"}"#,
    )
    .await;
    insert(
        &store,
        "wa_file",
        r#"{"chat_jid":"g2","reply_to":null,"method":"wa","vault_id":3,"doc_version_ids":[1]}"#,
    )
    .await;

    let page = src.outbox(None, 0).await.unwrap();
    assert_eq!(page.items.len(), 2, "{page:?}");
    assert_eq!(page.items[0].kind, WaOutKind::React);
    assert_eq!(page.items[0].emoji.as_deref(), Some("ok"));
    assert_eq!(page.items[1].kind, WaOutKind::File);
    assert_eq!(page.items[1].chat_jid, "g2");
    assert_eq!(page.items[1].reply_to, None);
    assert_eq!(page.items[1].doc_ref, None);
}

#[tokio::test]
async fn bridge_seams_outbox_leased_row_not_handed_twice() {
    let clock = clock();
    let (store, src) = source(&clock);
    insert(&store, "wa_reply", r#"{"chat_jid":"g1","text":"hi"}"#).await;

    assert_eq!(src.outbox(None, 0).await.unwrap().items.len(), 1);
    clock.advance(Duration::from_secs(30));
    let again = src.outbox(None, 0).await.unwrap();
    assert!(again.items.is_empty(), "inside the lease: {again:?}");
}

#[tokio::test]
async fn bridge_seams_outbox_waits_on_clock_then_empty() {
    let clock = clock();
    let (_store, src) = source(&clock);
    let poll = tokio::spawn({
        let src = src.clone();
        async move { src.outbox(None, 2000).await }
    });
    settle().await;
    advance(&clock, Duration::from_millis(1500), POLL_STEP).await;
    assert!(!poll.is_finished(), "still waiting after 1.5 s");
    advance(&clock, Duration::from_millis(500), POLL_STEP).await;
    assert!(poll.is_finished(), "done once 2 s have passed");
    let page = poll.await.unwrap().unwrap();
    assert!(page.items.is_empty());
    assert_eq!(page.next_cursor, None);
}

#[tokio::test]
async fn bridge_seams_outbox_row_during_wait_returned_next_step() {
    let clock = clock();
    let (store, src) = source(&clock);
    let poll = tokio::spawn({
        let src = src.clone();
        async move { src.outbox(None, 2000).await }
    });
    settle().await;
    assert!(!poll.is_finished());
    let id = insert(&store, "wa_reply", r#"{"chat_jid":"g1","text":"late"}"#).await;
    advance(&clock, POLL_STEP, POLL_STEP).await;
    assert!(poll.is_finished(), "returned on the next poll step");
    let page = poll.await.unwrap().unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, id);
    assert_eq!(page.items[0].text.as_deref(), Some("late"));
}

#[tokio::test]
async fn bridge_seams_outbox_bad_payload_failed() {
    let clock = clock();
    let (store, src) = source(&clock);
    let no_jid = insert(&store, "wa_reply", r#"{"reply_to":"m1","text":"hi"}"#).await;
    let empty_jid = insert(&store, "wa_reply", r#"{"chat_jid":"","text":"hi"}"#).await;
    let not_object = insert(&store, "wa_reply", r#"["g1"]"#).await;
    let other_kind = insert(&store, "holding", r#"{"chat_jid":"g1","claim_key":"k"}"#).await;

    let page = src.outbox(None, 0).await.unwrap();
    assert!(page.items.is_empty(), "{page:?}");
    let rows = store.snapshot().unwrap();
    for id in [no_jid, empty_jid, not_object, other_kind] {
        let row = rows.iter().find(|r| r.id == id).unwrap();
        assert_eq!(row.attempts, 1, "{row:?}");
        assert_eq!(row.state, RowState::New, "{row:?}");
    }
}

/// A `MemStore` whose `fail` errors for one row: every other call goes to the inner store.
struct FailFault {
    inner: Arc<MemStore>,
    id: OutboxId,
}

#[async_trait::async_trait]
impl OutboxStore for FailFault {
    async fn insert(
        &self,
        tx: &mut Box<dyn Tx>,
        kind: &'static str,
        payload: String,
        delay: Duration,
    ) -> Result<OutboxId, Error> {
        self.inner.insert(tx, kind, payload, delay).await
    }

    async fn claim(
        &self,
        limit: usize,
        lease: Duration,
        out: &mut Vec<ClaimedRow>,
    ) -> Result<(), Error> {
        self.inner.claim(limit, lease, out).await
    }

    async fn complete(&self, id: OutboxId) -> Result<(), Error> {
        self.inner.complete(id).await
    }

    async fn complete_kinds(&self, id: OutboxId, kinds: &[&'static str]) -> Result<(), Error> {
        self.inner.complete_kinds(id, kinds).await
    }

    async fn fail(
        &self,
        id: OutboxId,
        retry: &(dyn Fn(u32) -> Option<Duration> + Sync),
    ) -> Result<Option<DeadRow>, Error> {
        if id == self.id {
            return Err(Error::new(ErrorCode::Internal, "fail fault"));
        }
        self.inner.fail(id, retry).await
    }

    async fn expire_leases(
        &self,
        limit: usize,
        retry: &(dyn Fn(u32) -> Option<Duration> + Sync),
        out: &mut Vec<DeadRow>,
    ) -> Result<(), Error> {
        self.inner.expire_leases(limit, retry, out).await
    }

    async fn requeue_dead(&self, ids: &[OutboxId]) -> Result<Vec<OutboxId>, Error> {
        self.inner.requeue_dead(ids).await
    }

    async fn mark_done(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<(), Error> {
        self.inner.mark_done(tx, id).await
    }

    async fn next_due(&self) -> Result<Option<UtcTime>, Error> {
        self.inner.next_due().await
    }
}

/// The source over `store` on `clock`, with `fail` erroring for row `id`.
fn fault_source(clock: &Arc<FakeClock>, store: &Arc<MemStore>, id: OutboxId) -> WaOutbox {
    let faulty = FailFault {
        inner: store.clone(),
        id,
    };
    let queue = Queue::new(Arc::new(faulty), clock.clone(), Arc::new(SeqJitter::new(0)));
    WaOutbox::new(Arc::new(queue), Sent::new(store, false), clock.clone())
}

/// CR-149: a `fail` error mid-batch is logged and the poll goes on; the good rows before and after
/// it are returned in claim order, and the faulting row stays `CLAIMED` with its attempts.
#[tokio::test]
async fn bridge_seams_outbox_fail_error_mid_batch_returns_collected() {
    let clock = clock();
    let (store, _) = source(&clock);
    let first = insert(&store, "wa_reply", r#"{"chat_jid":"g1","text":"one"}"#).await;
    let bad = insert(&store, "wa_reply", r#"{"text":"no jid"}"#).await;
    let last = insert(&store, "wa_reply", r#"{"chat_jid":"g2","text":"two"}"#).await;
    let src = fault_source(&clock, &store, bad);

    let page = src
        .outbox(None, 0)
        .await
        .expect("the good rows are returned");
    let ids: Vec<OutboxId> = page.items.iter().map(|i| i.id).collect();
    assert_eq!(ids, [first, last], "{page:?}");
    let rows = store.snapshot().unwrap();
    let row = rows.iter().find(|r| r.id == bad).unwrap();
    assert_eq!(row.state, RowState::Claimed, "{row:?}");
    assert_eq!(row.attempts, 0, "{row:?}");
}

/// CR-149: a batch with no good row whose `fail` errors is that error, not an empty page.
#[tokio::test]
async fn bridge_seams_outbox_fail_error_only_bad_row_is_err() {
    let clock = clock();
    let (store, _) = source(&clock);
    let bad = insert(&store, "wa_reply", r#"["g1"]"#).await;
    let src = fault_source(&clock, &store, bad);

    let err = src.outbox(None, 0).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal, "{err:?}");
}

#[tokio::test]
async fn bridge_seams_ack_sets_done_repeat_ok_unknown_not_found() {
    let clock = clock();
    let (store, src) = source(&clock);
    let id = insert(&store, "wa_reply", r#"{"chat_jid":"g1","text":"hi"}"#).await;
    assert_eq!(src.outbox(None, 0).await.unwrap().items.len(), 1);

    src.ack(id, ack()).await.unwrap();
    let row = store.snapshot().unwrap().into_iter().find(|r| r.id == id);
    assert_eq!(row.unwrap().state, RowState::Done);
    src.ack(id, ack()).await.expect("a repeat ack is Ok");
    let err = src.ack(OutboxId::new(999_999), ack()).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
}

/// CR-166 (D-646): a post-only row (no `claim_key`, no `reply_to`: an ask question, the Delivery
/// post) is `CLAIMED` after one poll and handed out again after the lease when not acked, like a
/// keyed row (CR-168: once the lapse's first backoff has passed too). Its ack records `(id, "gowa-1")` while the row is still `CLAIMED`, then makes it
/// `DONE`, and it is not handed out after another lease. Keyed rows behave as before.
#[tokio::test]
async fn bridge_seams_post_only_row_claimed_until_ack_records_sent_id() {
    let clock = clock();
    let (store, sent, src) = recorded_source(&clock, false);
    let post = insert(
        &store,
        "wa_reply",
        r#"{"chat_jid":"g2","reply_to":null,"text":"Q?"}"#,
    )
    .await;
    let keyed = insert(
        &store,
        "wa_reply",
        r#"{"chat_jid":"g1","reply_to":"m1","text":"hi"}"#,
    )
    .await;

    assert_eq!(poll_ids(&src).await, [post, keyed]);
    assert_eq!(state(&store, post), RowState::Claimed);
    assert_eq!(state(&store, keyed), RowState::Claimed);
    assert!(poll_ids(&src).await.is_empty(), "inside the lease");

    clock.advance(CLAIM_LEASE + Duration::from_secs(1));
    assert!(
        poll_ids(&src).await.is_empty(),
        "lapsed: NEW until the backoff"
    );
    clock.advance(Duration::from_secs(2));
    // The backoff jitter differs per row, so they come back in due order, not id order.
    let mut again = poll_ids(&src).await;
    again.sort_unstable();
    assert_eq!(again, [post, keyed], "not acked: again");

    src.ack(post, ack_as("gowa-1")).await.unwrap();
    assert_eq!(state(&store, post), RowState::Done);
    assert_eq!(
        sent.seen(),
        [(post, "gowa-1".to_owned(), RowState::Claimed)],
        "recorded before DONE"
    );
    src.ack(keyed, ack_as("gowa-k")).await.unwrap();
    assert_eq!(state(&store, keyed), RowState::Done);

    clock.advance(CLAIM_LEASE + Duration::from_secs(1));
    assert!(poll_ids(&src).await.is_empty(), "acked rows are done");
}

/// CR-166: a failing `SentIds` makes the ack `Err`, and the row stays `CLAIMED` for a retry.
#[tokio::test]
async fn bridge_seams_ack_record_error_is_err_row_stays_claimed() {
    let clock = clock();
    let (store, sent, src) = recorded_source(&clock, true);
    let post = insert(
        &store,
        "wa_reply",
        r#"{"chat_jid":"g2","reply_to":null,"text":"Q?"}"#,
    )
    .await;
    assert_eq!(poll_ids(&src).await, [post]);

    let err = src.ack(post, ack_as("gowa-1")).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Busy, "{err:?}");
    assert_eq!(state(&store, post), RowState::Claimed);
    assert!(sent.seen().is_empty());
}

/// CR-150: the ack completes only `KINDS` rows. A `holding` or `render` row id is `NOT_FOUND`
/// like an unknown id, and the row stays `NEW`, then `CLAIMED` after an unscoped claim.
#[tokio::test]
async fn bridge_seams_ack_other_kind_not_found_row_unchanged() {
    let clock = clock();
    let (store, src) = source(&clock);
    let holding = insert(&store, "holding", r#"{"claim_key":"k1","text":"hold"}"#).await;
    let render = insert(&store, "render", "{}").await;

    for want in [RowState::New, RowState::Claimed] {
        if want == RowState::Claimed {
            let mut out = Vec::new();
            store
                .claim(10, Duration::from_secs(60), &mut out)
                .await
                .unwrap();
            assert_eq!(out.len(), 2, "{out:?}");
        }
        for id in [holding, render] {
            let before = store.snapshot().unwrap();
            let err = src.ack(id, ack()).await.unwrap_err();
            assert_eq!(err.code, ErrorCode::NotFound, "{err:?}");
            assert_eq!(store.snapshot().unwrap(), before, "row {id:?} changed");
            let row = before.into_iter().find(|r| r.id == id).unwrap();
            assert_eq!(row.state, want, "{row:?}");
        }
    }
}

// ---------------------------------------------------------------- Postgres

#[cfg(feature = "postgres")]
const SQL: &[&str] = &[
    "0011_msg_claim.sql",
    "0012_outbox.sql",
    "0013_setting_metric.sql",
    "0020_outbox_holding_lock.sql",
    "0203_outbox_gate.sql",
];

/// `bridge::outbox_from` on real rows: only the three `wa_*` kinds are handed out, and the ack
/// finishes them; an ack of a `holding` or `render` id is `NOT_FOUND` and the row stays `NEW`.
/// CR-166: the post-only `wa_file` row is `CLAIMED` after the poll; its ack appends the sent id to
/// `payload.gowa_msg_ids` once per distinct id and makes it `DONE`; other kinds get no ids.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn bridge_seams_pg_kinds_and_ack() {
    use sqlx::PgConnection;
    use toolaah_core_bin::bridge;
    use toolaah_db::db::{DbConfig, PgDb};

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

    async fn ids_of(c: &mut PgConnection, id: i64) -> Option<Value> {
        let text: Option<String> =
            sqlx::query_scalar("SELECT (payload->'gowa_msg_ids')::text FROM outbox WHERE id = $1")
                .bind(id)
                .fetch_one(c)
                .await
                .unwrap();
        text.map(|t| serde_json::from_str(&t).unwrap())
    }

    let Some(db) = test_db("cr144_kinds", SQL).await else {
        require_pg::skip("SKIP db: no test database");
        return;
    };
    let mut c = db.connect().await;
    let reply = row(
        &mut c,
        "wa_reply",
        r#"{"chat_jid":"g1","reply_to":"m1","text":"hi"}"#,
    )
    .await;
    let react = row(&mut c, "wa_react", r#"{"chat_jid":"g1","emoji":"ok"}"#).await;
    let file = row(
        &mut c,
        "wa_file",
        r#"{"chat_jid":"g2","reply_to":null,"method":"wa","vault_id":3,"doc_version_ids":[1]}"#,
    )
    .await;
    let holding = row(&mut c, "holding", r#"{"claim_key":"k1","text":"hold"}"#).await;
    let render = row(&mut c, "render", "{}").await;

    let clock = clock();
    let pg = Arc::new(PgDb::new(DbConfig::new(scoped_url(&db.schema)), clock.clone()).unwrap());
    let src = bridge::outbox_from(&pg, clock.clone(), clock).unwrap();
    let page = src.outbox(None, 0).await.unwrap();
    let mut got: Vec<(i64, WaOutKind)> = page.items.iter().map(|i| (i.id.get(), i.kind)).collect();
    got.sort_by_key(|(id, _)| *id);
    assert_eq!(
        got,
        [
            (reply, WaOutKind::Reply),
            (react, WaOutKind::React),
            (file, WaOutKind::File)
        ]
    );
    assert_eq!(state_of(&mut c, holding).await, "NEW");
    assert_eq!(state_of(&mut c, render).await, "NEW");
    assert_eq!(state_of(&mut c, file).await, "CLAIMED", "post-only row");

    // CR-166: the post-only row is DONE on its ack, with the sent ids in its payload.
    src.ack(OutboxId::new(file), ack_as("gowa-A"))
        .await
        .unwrap();
    assert_eq!(state_of(&mut c, file).await, "DONE");
    assert_eq!(
        ids_of(&mut c, file).await,
        Some(serde_json::json!(["gowa-A"]))
    );
    src.ack(OutboxId::new(file), ack_as("gowa-A"))
        .await
        .expect("a repeat ack is Ok");
    assert_eq!(
        ids_of(&mut c, file).await,
        Some(serde_json::json!(["gowa-A"]))
    );
    src.ack(OutboxId::new(file), ack_as("gowa-B"))
        .await
        .expect("a late ack of another copy is Ok");
    assert_eq!(
        ids_of(&mut c, file).await,
        Some(serde_json::json!(["gowa-A", "gowa-B"]))
    );

    src.ack(OutboxId::new(reply), ack()).await.unwrap();
    assert_eq!(state_of(&mut c, reply).await, "DONE");
    src.ack(OutboxId::new(reply), ack())
        .await
        .expect("a repeat ack is Ok");
    let err = src.ack(OutboxId::new(999_999), ack()).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    // CR-150: a non-`wa_*` row id is `NOT_FOUND` like an unknown id, and the row stays `NEW`.
    for id in [holding, render] {
        let err = src.ack(OutboxId::new(id), ack()).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound, "{err:?}");
        assert_eq!(state_of(&mut c, id).await, "NEW");
        assert_eq!(ids_of(&mut c, id).await, None, "no ids on another kind");
    }

    pg.outbox().close().await;
    drop(c);
    db.drop_schema().await;
}

/// CR-163 (D-643): `bridge::outbox_from` with a `FakeClock` that is never advanced or set and a
/// real wait clock. A poll on an empty outbox returns an empty page after about `wait_ms` of real
/// time, and a due `wa_reply` row inserted while a poll waits is returned by that poll. Each poll
/// is bounded by `tokio::time::timeout`, so a wait on the fake clock fails instead of hanging.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn bridge_seams_pg_outbox_waits_on_real_time() {
    use toolaah_clock::{Clock, SystemClock};
    use toolaah_core_bin::bridge;
    use toolaah_db::db::{DbConfig, PgDb};

    const BOUND: Duration = Duration::from_secs(5);

    let Some(db) = test_db("cr163_wait", SQL).await else {
        require_pg::skip("SKIP db: no test database");
        return;
    };
    let fake = clock();
    let sys = Arc::new(SystemClock::new());
    let pg = Arc::new(PgDb::new(DbConfig::new(scoped_url(&db.schema)), fake.clone()).unwrap());
    let src = Arc::new(bridge::outbox_from(&pg, fake, sys.clone()).unwrap());

    // (a) empty outbox: an empty page after about `wait_ms` of real time.
    let start = sys.monotonic().as_duration();
    let page = tokio::time::timeout(BOUND, src.outbox(None, 600))
        .await
        .expect("an empty poll ends within 5 s of real time")
        .unwrap();
    let took = sys.monotonic().as_duration() - start;
    assert!(page.items.is_empty());
    assert!(
        took >= Duration::from_millis(600),
        "returned after {took:?}"
    );
    println!("cr163 empty poll wait_ms=600 took {took:?}");

    // (b) a due row inserted while a poll waits is returned by that poll.
    let start = sys.monotonic().as_duration();
    let poll = tokio::spawn({
        let src = src.clone();
        async move { tokio::time::timeout(BOUND, src.outbox(None, 4000)).await }
    });
    let after_first_claim = sys.monotonic().checked_add(POLL_STEP).unwrap();
    sys.sleep_until(after_first_claim).await;
    assert!(!poll.is_finished(), "still waiting after one POLL_STEP");
    let mut c = db.connect().await;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO outbox (kind, payload, due_at) \
         VALUES ('wa_reply', '{\"chat_jid\":\"g1\",\"text\":\"late\"}'::jsonb, \
         now() - interval '1 s') RETURNING id",
    )
    .fetch_one(&mut c)
    .await
    .unwrap();
    let page = poll
        .await
        .unwrap()
        .expect("the waiting poll returns the row within 5 s of real time")
        .unwrap();
    let took = sys.monotonic().as_duration() - start;
    let ids: Vec<i64> = page.items.iter().map(|i| i.id.get()).collect();
    assert_eq!(ids, [id]);
    assert!(
        took < Duration::from_millis(4000),
        "returned after {took:?}"
    );
    println!("cr163 row-during-wait poll wait_ms=4000 took {took:?}");

    pg.outbox().close().await;
    drop(c);
    db.drop_schema().await;
}

// ---------------------------------------------------------------- router

/// The served router over a Test-mode state with the api mocks and the token file `path`.
fn served(path: &std::path::Path) -> Router {
    let b = StateBuilder::new(
        clock(),
        Arc::new(MockDb::new()),
        Arc::new(FakeMon::healthy()),
    );
    serve(b, path)
}

/// `b` with the api's `Read` / `Settings` mocks, built in `Mode::Test` and served with the token
/// file `path`.
fn serve(mut b: StateBuilder, path: &std::path::Path) -> Router {
    b.set_read(Arc::new(MockRead::new()));
    b.set_settings(Arc::new(MockSettings::new()));
    b.mark_mock("Read");
    b.mark_mock("Settings");
    let state = b.build(Mode::Test).unwrap();
    match app::router_with_bridge_token(&state, path) {
        Ok(r) => r,
        Err(e) => panic!("router failed: exit {}: {e}", e.exit_code()),
    }
}

/// `GET /v1/wa/outbox` with `bearer`; the status and the problem `code_num`.
async fn outbox_get(app: Router, bearer: &str) -> (u16, Option<u64>) {
    let req = Request::builder()
        .method("GET")
        .uri("/v1/wa/outbox?wait_ms=0")
        .header("Authorization", format!("Bearer {bearer}"))
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body["code_num"].as_u64())
}

/// CR-158: on a `PgDb` the wired `WaFlow` and `wa_outbox` mount `/v1/wa/*`: the right bearer gets
/// 200 on the outbox, a wrong one 401 / 1005.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn bridge_seams_router_token_file_bearer_then_200() {
    use toolaah_core_bin::state::Deps;
    use toolaah_core_bin::wire;
    use toolaah_db::db::{DbConfig, PgDb};

    let Some(db) = test_db("cr158_router", SQL).await else {
        require_pg::skip("SKIP db: no test database");
        return;
    };
    let clock = clock();
    let pg = Arc::new(PgDb::new(DbConfig::new(scoped_url(&db.schema)), clock.clone()).unwrap());
    let dp = deps_ports();
    let deps = Deps {
        db: pg.clone(),
        clock: clock.clone(),
        settings: dp.settings,
        outbox: dp.outbox,
        ledger: dp.ledger,
        pg: Some(pg.clone()),
        units: None,
    };
    let mut b = StateBuilder::new(clock, pg.clone(), Arc::new(FakeMon::healthy()));
    b.set_pg(pg.clone());
    wire::wa::wire(&mut b, &deps);
    wire::wa_flow::wire(&mut b, &deps);
    let path = token_file("router", "s3cret\n");
    let router = serve(b, &path);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        outbox_get(router.clone(), TOKEN).await,
        (200, None),
        "right bearer: WaFlow mounted"
    );
    assert_eq!(
        outbox_get(router, "s3creT").await,
        (401, Some(1005)),
        "wrong bearer"
    );
    pg.outbox().close().await;
    db.drop_schema().await;
}

#[tokio::test]
async fn bridge_seams_router_no_token_file_is_401() {
    let router = served(&temp_path("router-missing"));
    assert_eq!(outbox_get(router.clone(), TOKEN).await.0, 401);
    assert_eq!(outbox_get(router, "anything").await.0, 401);
}
