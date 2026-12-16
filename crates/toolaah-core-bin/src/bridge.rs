//! CR-144 (D-624; evidence/U2.08/defects.md D7): the two core-bin impls behind the api's bridge
//! seams, `toolaah_api::routes::wa::{BridgeAuth, WaOutboxSource}`; `app::api_state` sets both.
//!
//! - **Bearer.** [`BridgeToken::load`] reads [`BRIDGE_TOKEN_PATH`] (the `core_bridge_token` secret
//!   `deploy/compose.yaml` mounts into core) once, trimmed. A missing, unreadable, non-UTF-8 or
//!   empty file is no token, with one stderr line naming the path and the reason, never the
//!   contents; `bridge_auth` then stays unset and `/v1/wa/*` and `/v1/asks/*` answer 401.
//!   [`BridgeToken::verify`] is false for an empty or different-length token and compares equal
//!   lengths with an XOR fold over every byte, no early exit. `Debug` prints `BridgeToken(***)`
//!   and nothing returns the value.
//! - **Outbox.** [`WaOutbox`] is the `GET /v1/wa/outbox` long-poll over the M21 `Queue`: it claims
//!   due rows (lease `CLAIM_LEASE`) and returns them at once, else re-claims every [`POLL_STEP`]
//!   until `wait_ms` has passed, then returns an empty page. The `wait_ms` deadline and the
//!   [`POLL_STEP`] pauses are on a real monotonic wait clock given separately (CR-163, D-643: in
//!   the test stack core's `Clock` is a `FakeClock` whose monotonic time moves only on `advance`);
//!   the `Queue` stays on core's `Clock`. Each claim is the store's own txn, so no connection is
//!   held while sleeping. `cursor` is ignored and `next_cursor` is always
//!   `None`. A row whose payload is not a JSON object with a non-empty `chat_jid`, or whose kind
//!   is not in [`KINDS`], is not handed out: it gets `Queue::fail` (backoff, `DEAD` after 10) and
//!   one stderr line with its id only. A `fail` error is one more stderr line with the row id and
//!   the error code, and the poll goes on through the batch (CR-149): the good rows collected are
//!   still returned, and the first such error is returned only when no row was collected; that
//!   row stays `CLAIMED` until its lease runs out. Every row handed out stays `CLAIMED` until its
//!   ack, post-only rows (no `claim_key` and no `reply_to`, such as an ask question or the LKS
//!   Delivery post) included: delivery is at-least-once (CR-166, D-646; evidence/CR-165/defects.md
//!   row 3). A row not acked (a failed GOWA send) goes back to `NEW` once its lease has passed,
//!   with attempts +1 and the `Queue::fail` backoff, and is handed out again once that is due;
//!   after 10 lapsed leases it is `DEAD`, with the queue's ERROR line and `DEAD` count (CR-168).
//! - **Ack.** [`SentIds::record`] first stores the ack's `gowa_msg_id` for the row, then
//!   `Queue::complete_kinds` with [`KINDS`] marks it `DONE`. The Postgres [`PgSentIds`] appends the
//!   id to the JSON array `outbox.payload.gowa_msg_ids` (no new column), once per distinct id, only
//!   for a row of a kind in [`KINDS`]; `wire/wa_flow.rs` matches a reply's replied-to id against
//!   it. A record error is the ack's error and the row stays `CLAIMED`, so the bridge retries. A
//!   repeat ack of a `DONE` row is `Ok`, and a new id it carries (a re-sent copy) is still added.
//!   An unknown id, or the id of a row of any other kind, is `NOT_FOUND` (404) and that row stays
//!   as it was (CR-150). `sent_at`, `t0`, `t1` and `t7` are not stored.
//! - **Kinds.** [`outbox_from`] scopes the Postgres store to [`KINDS`] (`wa_reply`, `wa_react`,
//!   `wa_file`). `holding` rows stay with `workers/holding.rs`, which sends the holding reply only
//!   for an `IN_PROGRESS` claim (F19) as a `wa_reply` row this source then delivers
//!   (evidence/CR-144/defects.md).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::fmt;
use std::future::Future;
use std::io::ErrorKind;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value};
#[cfg(feature = "postgres")]
use sqlx::PgPool;
use toolaah_api::routes::wa::{BridgeAuth, WaOutboxSource};
use toolaah_clock::Clock;
#[cfg(feature = "postgres")]
use toolaah_db::db::PgDb;
use toolaah_outbox::queue::{ClaimedRow, Queue};
#[cfg(feature = "postgres")]
use toolaah_ports::ErrorCode;
use toolaah_ports::{Error, WaAck, WaOutKind, WaOutboxItem, WaOutboxPage};
use toolaah_types::OutboxId;

/// The bridge token file core reads (`deploy/compose.yaml` secret `core_bridge_token`).
pub const BRIDGE_TOKEN_PATH: &str = "/run/secrets/core_bridge_token";
/// The outbox kinds the bridge long-poll claims and delivers.
pub const KINDS: [&str; 3] = ["wa_reply", "wa_react", "wa_file"];
/// Pause between claims while a long-poll finds nothing due.
pub const POLL_STEP: Duration = Duration::from_millis(500);

/// The bridge bearer token; `Debug` prints `BridgeToken(***)` and nothing returns the value.
pub struct BridgeToken(Box<[u8]>);

impl BridgeToken {
    /// The trimmed contents of `path`, read once. A missing, unreadable, non-UTF-8 or empty file
    /// is `None`, with one stderr line naming the path and the reason, never the contents.
    pub fn load(path: &Path) -> Option<BridgeToken> {
        let refuse = |reason: &str| {
            eprintln!(
                "toolaah-core-bin: bridge token file {}: {reason}; /wa/* and /asks/* answer 401",
                path.display()
            );
            None
        };
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return refuse("missing"),
            Err(_) => return refuse("unreadable"),
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return refuse("not UTF-8");
        };
        match text.trim() {
            "" => refuse("empty"),
            value => Some(BridgeToken(value.as_bytes().into())),
        }
    }
}

impl BridgeAuth for BridgeToken {
    /// False for an empty or different-length `token`; equal lengths are compared with an XOR
    /// fold over every byte, no early exit.
    fn verify(&self, token: &str) -> bool {
        let token = token.as_bytes();
        if token.is_empty() || token.len() != self.0.len() {
            return false;
        }
        self.0
            .iter()
            .zip(token)
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
    }
}

impl fmt::Debug for BridgeToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BridgeToken(***)")
    }
}

/// A boxed `Send` future, as the api seams use.
pub type SentIdsFuture<'a> = Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'a>>;

/// Where an ack stores the GOWA id its row was sent with, before the row is completed (CR-166).
pub trait SentIds: Send + Sync {
    /// Adds `gowa_msg_id` to the sent ids of row `id`; an id already there is a no-op.
    fn record<'a>(&'a self, id: OutboxId, gowa_msg_id: &'a str) -> SentIdsFuture<'a>;
}

/// The `GET /v1/wa/outbox` long-poll and its ack over an M21 queue.
pub struct WaOutbox {
    queue: Arc<Queue>,
    sent: Arc<dyn SentIds>,
    wait: Arc<dyn Clock>,
}

impl WaOutbox {
    /// A source over `queue`, storing acked ids in `sent` and waiting on `wait`, which can be a
    /// different clock from the one inside `queue`.
    pub fn new(queue: Arc<Queue>, sent: Arc<dyn SentIds>, wait: Arc<dyn Clock>) -> WaOutbox {
        WaOutbox { queue, sent, wait }
    }

    /// Claims until a claim yields rows to hand out or `wait_ms` has passed on the wait clock,
    /// pausing [`POLL_STEP`] on it between claims.
    async fn poll(&self, wait_ms: u32) -> Result<WaOutboxPage, Error> {
        let start = self.wait.monotonic();
        let deadline = start
            .checked_add(Duration::from_millis(wait_ms.into()))
            .unwrap_or(start);
        let mut batch = Vec::new();
        let mut page = WaOutboxPage::default();
        loop {
            self.queue.claim_batch(&mut batch).await?;
            let mut fail_err = None;
            for row in &batch {
                match item(row) {
                    Some(item) => page.items.push(item),
                    None => {
                        eprintln!(
                            "toolaah-core-bin: wa outbox row {}: bad payload",
                            row.id.get()
                        );
                        if let Err(e) = self.queue.fail(row.id).await {
                            eprintln!(
                                "toolaah-core-bin: wa outbox row {}: fail error {:?}",
                                row.id.get(),
                                e.code
                            );
                            fail_err.get_or_insert(e);
                        }
                    }
                }
            }
            if !page.items.is_empty() {
                return Ok(page);
            }
            if let Some(e) = fail_err {
                return Err(e);
            }
            let now = self.wait.monotonic();
            if now >= deadline {
                return Ok(page);
            }
            let next = now.checked_add(POLL_STEP).unwrap_or(deadline).min(deadline);
            self.wait.sleep_until(next).await;
        }
    }

    /// Stores the sent id, then completes the row; a record error leaves it `CLAIMED`.
    async fn ack_row(&self, id: OutboxId, ack: WaAck) -> Result<(), Error> {
        self.sent.record(id, &ack.gowa_msg_id).await?;
        self.queue.complete_kinds(id, &KINDS).await
    }
}

impl WaOutboxSource for WaOutbox {
    fn outbox(
        &self,
        _cursor: Option<String>,
        wait_ms: u32,
    ) -> Pin<Box<dyn Future<Output = Result<WaOutboxPage, Error>> + Send + '_>> {
        Box::pin(self.poll(wait_ms))
    }

    fn ack(
        &self,
        id: OutboxId,
        ack: WaAck,
    ) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + '_>> {
        Box::pin(self.ack_row(id, ack))
    }
}

/// The contract item for `row`; `None` for a kind outside [`KINDS`] or a payload that is not a
/// JSON object with a non-empty `chat_jid`.
fn item(row: &ClaimedRow) -> Option<WaOutboxItem> {
    let kind = match row.kind {
        "wa_reply" => WaOutKind::Reply,
        "wa_react" => WaOutKind::React,
        "wa_file" => WaOutKind::File,
        _ => return None,
    };
    let Ok(Value::Object(payload)) = serde_json::from_str::<Value>(&row.payload) else {
        return None;
    };
    let text = |key: &str| field(&payload, key);
    let chat_jid = text("chat_jid").filter(|jid| !jid.is_empty())?;
    let mut item = WaOutboxItem::new(row.id, chat_jid, kind);
    item.reply_to = text("reply_to");
    item.text = text("text");
    item.emoji = text("emoji");
    item.doc_ref = text("doc_ref");
    item.claim_key = text("claim_key");
    Some(item)
}

/// The string at `key`; `None` when absent, null or not a string.
fn field(payload: &Map<String, Value>, key: &str) -> Option<String> {
    payload.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// Appends `$2` to `payload.gowa_msg_ids` (created as `[]` when absent) of row `$1` when its kind
/// is in `$3` and the array does not hold `$2` yet. Every value is a bound parameter.
#[cfg(feature = "postgres")]
const RECORD_SENT_ID: &str = "UPDATE outbox SET payload = jsonb_set(payload, '{gowa_msg_ids}', \
     COALESCE(payload->'gowa_msg_ids', '[]'::jsonb) || jsonb_build_array($2::text)) \
     WHERE id = $1 AND kind = ANY($3::text[]) AND jsonb_typeof(payload) = 'object' \
     AND NOT COALESCE(payload->'gowa_msg_ids', '[]'::jsonb) @> jsonb_build_array($2::text)";

/// As the outbox store: every outbox statement runs under a 1 s lock timeout (0012).
#[cfg(feature = "postgres")]
const LOCK_TIMEOUT: &str = "SET LOCAL lock_timeout = '1s'";

/// [`SentIds`] on `outbox.payload.gowa_msg_ids`, one `UPDATE` in its own txn on the outbox pool.
/// An unknown id or a row of a kind outside [`KINDS`] is left untouched and is still `Ok`: the
/// ack's `complete_kinds` then answers `NOT_FOUND`.
#[cfg(feature = "postgres")]
pub struct PgSentIds {
    pool: PgPool,
}

#[cfg(feature = "postgres")]
impl PgSentIds {
    /// A recorder over `pool`, the pool `PgDb::outbox()` returns; no I/O.
    pub fn new(pool: PgPool) -> PgSentIds {
        PgSentIds { pool }
    }

    async fn append(&self, id: OutboxId, gowa_msg_id: &str) -> Result<(), Error> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        sqlx::query(LOCK_TIMEOUT)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        sqlx::query(RECORD_SENT_ID)
            .bind(id.get())
            .bind(gowa_msg_id)
            .bind(&KINDS[..])
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)
    }
}

#[cfg(feature = "postgres")]
impl SentIds for PgSentIds {
    fn record<'a>(&'a self, id: OutboxId, gowa_msg_id: &'a str) -> SentIdsFuture<'a> {
        Box::pin(self.append(id, gowa_msg_id))
    }
}

/// sqlx errors as in `toolaah-db`: pool timeout and `55P03` are `BUSY`, `40001`/`40P01` are
/// `RETRY_EXHAUSTED`, the rest `INTERNAL`; fixed details only.
#[cfg(feature = "postgres")]
fn db_err(e: sqlx::Error) -> Error {
    let code = match &e {
        sqlx::Error::PoolTimedOut => ErrorCode::Busy,
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some("55P03") => ErrorCode::Busy,
            Some("40001" | "40P01") => ErrorCode::RetryExhausted,
            _ => ErrorCode::Internal,
        },
        _ => ErrorCode::Internal,
    };
    Error::new(code, "wa outbox ack: database error")
}

/// The prod source: a queue over `PgOutboxStore::for_kinds(pg.outbox(), KINDS)` with the workers'
/// `SeqJitter::new(0)` on `clock` (core's `Clock`), and [`PgSentIds`] on the same pool; the
/// long-poll waits on `wait`, a real monotonic clock (CR-163). A refused kind set is an `Err`,
/// never an unscoped store.
#[cfg(feature = "postgres")]
pub fn outbox_from(
    pg: &Arc<PgDb>,
    clock: Arc<dyn Clock>,
    wait: Arc<dyn Clock>,
) -> Result<WaOutbox, Error> {
    let store = toolaah_outbox::pg::PgOutboxStore::for_kinds(pg.outbox().clone(), &KINDS)?;
    let queue = Queue::new(
        Arc::new(store),
        clock,
        Arc::new(crate::workers::outbox::SeqJitter::new(0)),
    );
    let sent = Arc::new(PgSentIds::new(pg.outbox().clone()));
    Ok(WaOutbox::new(Arc::new(queue), sent, wait))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use toolaah_clock::{FakeClock, UtcTime};
    use toolaah_outbox::queue::CLAIM_LEASE;
    use toolaah_outbox::queue::{MemStore, OutboxStore, RowState};
    use toolaah_ports::{ErrorCode, MockTx};

    /// A [`SentIds`] fake: records `(id, gowa_msg_id, row state at that moment)`, or fails every
    /// call with `BUSY` when `fail` is set.
    struct Recorder {
        store: Arc<MemStore>,
        fail: bool,
        seen: Mutex<Vec<(OutboxId, String, RowState)>>,
    }

    impl SentIds for Recorder {
        fn record<'a>(&'a self, id: OutboxId, gowa_msg_id: &'a str) -> SentIdsFuture<'a> {
            Box::pin(async move {
                if self.fail {
                    return Err(Error::new(ErrorCode::Busy, "recorder down"));
                }
                let now = state(&self.store, id);
                self.seen
                    .lock()
                    .unwrap()
                    .push((id, gowa_msg_id.to_owned(), now));
                Ok(())
            })
        }
    }

    /// A `MemStore` queue on a `FakeClock`, the recorder and the source over both.
    fn source(fail: bool) -> (Arc<FakeClock>, Arc<MemStore>, Arc<Recorder>, WaOutbox) {
        let clock = Arc::new(FakeClock::new(UtcTime::from_unix_micros(
            1_800_000_000_000_000,
        )));
        let store = Arc::new(MemStore::new(clock.clone()));
        let queue = Queue::new(
            store.clone(),
            clock.clone(),
            Arc::new(crate::workers::outbox::SeqJitter::new(0)),
        );
        let sent = Arc::new(Recorder {
            store: store.clone(),
            fail,
            seen: Mutex::new(Vec::new()),
        });
        let src = WaOutbox::new(Arc::new(queue), sent.clone(), clock.clone());
        (clock, store, sent, src)
    }

    /// A committed, due `wa_reply` row with `payload`; its id.
    async fn insert(store: &MemStore, payload: &str) -> OutboxId {
        let mut inner = MockTx::new();
        inner.expect_commit().returning(|| Ok(()));
        let mut tx = store.begin(Box::new(inner));
        let id = store
            .insert(&mut tx, "wa_reply", payload.to_owned(), Duration::ZERO)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        id
    }

    fn state(store: &MemStore, id: OutboxId) -> RowState {
        store
            .snapshot()
            .unwrap()
            .into_iter()
            .find(|r| r.id == id)
            .unwrap()
            .state
    }

    /// The ids handed out by one `wait_ms = 0` poll.
    async fn poll_ids(src: &WaOutbox) -> Vec<OutboxId> {
        src.poll(0)
            .await
            .unwrap()
            .items
            .iter()
            .map(|i| i.id)
            .collect()
    }

    fn ack(clock: &FakeClock, gowa_msg_id: &str) -> WaAck {
        let now = clock.now_utc();
        WaAck::new(gowa_msg_id, now, now, now, now)
    }

    /// CR-166 (D-646): a post-only row (no `claim_key`, no `reply_to`), such as the LKS Delivery
    /// post, stays `CLAIMED` when handed out, like a keyed row; unacked, it is handed out again
    /// after the lease and (CR-168) the first backoff. Its ack records the sent id while it is still `CLAIMED`, then makes it
    /// `DONE`, and it is not handed out again.
    #[tokio::test]
    async fn post_only_row_stays_claimed_until_acked_and_records_the_sent_id() {
        let (clock, store, sent, src) = source(false);
        let post = insert(&store, r#"{"chat_jid":"g2","reply_to":null,"text":"post"}"#).await;
        let reply = insert(&store, r#"{"chat_jid":"g1","reply_to":"m1","text":"hi"}"#).await;
        let keyed = insert(
            &store,
            r#"{"chat_jid":"g1","claim_key":"k1","text":"hold"}"#,
        )
        .await;

        assert_eq!(poll_ids(&src).await, [post, reply, keyed]);
        for id in [post, reply, keyed] {
            assert_eq!(state(&store, id), RowState::Claimed);
        }

        clock.advance(CLAIM_LEASE + Duration::from_secs(1));
        assert!(
            poll_ids(&src).await.is_empty(),
            "lapsed: NEW until the backoff"
        );
        for id in [post, reply, keyed] {
            assert_eq!(state(&store, id), RowState::New);
        }
        clock.advance(Duration::from_secs(2));
        // The backoff jitter differs per row, so they come back in due order, not id order.
        let mut again = poll_ids(&src).await;
        again.sort_unstable();
        assert_eq!(
            again,
            [post, reply, keyed],
            "unacked rows after the lease and the backoff"
        );

        src.ack(post, ack(&clock, "gowa-1")).await.unwrap();
        assert_eq!(state(&store, post), RowState::Done);
        assert_eq!(
            *sent.seen.lock().unwrap(),
            [(post, "gowa-1".to_owned(), RowState::Claimed)]
        );

        clock.advance(CLAIM_LEASE + Duration::from_secs(1));
        assert!(
            poll_ids(&src).await.is_empty(),
            "second lapse: NEW until the backoff"
        );
        clock.advance(Duration::from_secs(3));
        let mut again = poll_ids(&src).await;
        again.sort_unstable();
        assert_eq!(again, [reply, keyed], "after the ack");
        src.ack(post, ack(&clock, "gowa-2"))
            .await
            .expect("a repeat ack of the done post is Ok");
        assert_eq!(state(&store, post), RowState::Done);
        assert_eq!(sent.seen.lock().unwrap().len(), 2, "the late id is recorded");
    }

    /// CR-166: a record error is the ack's error and the row stays `CLAIMED`.
    #[tokio::test]
    async fn ack_whose_record_fails_is_err_and_leaves_the_row_claimed() {
        let (clock, store, _sent, src) = source(true);
        let post = insert(&store, r#"{"chat_jid":"g2","reply_to":null,"text":"post"}"#).await;
        assert_eq!(poll_ids(&src).await, [post]);
        let err = src.ack(post, ack(&clock, "gowa-1")).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Busy);
        assert_eq!(state(&store, post), RowState::Claimed);
    }
}
