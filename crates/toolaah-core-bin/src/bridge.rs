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
//!   row stays `CLAIMED` until its lease runs out. A post-only row (no `claim_key` and no
//!   `reply_to`, such as an ask question or the LKS Delivery post) is completed by its outbox id
//!   with `Queue::complete_kinds` as it is handed out, because the bridge cannot ack it (it keys
//!   its stamps on one of the two), so it is never handed out again (CR-165,
//!   evidence/CR-165/defects.md row 3). If that complete errors, the row is not handed out and the
//!   error is handled like a `fail` error, with its own stderr line. The ack is
//!   `Queue::complete_kinds` with [`KINDS`]: it completes only a row of a kind in [`KINDS`], and a
//!   repeat ack of such a row is `Ok`. An unknown id, or the id of a row of any other kind, is
//!   `NOT_FOUND` (404) and that row stays in its state (CR-150). `gowa_msg_id`, `sent_at`, `t0`,
//!   `t1` and `t7` are not stored.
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
use toolaah_api::routes::wa::{BridgeAuth, WaOutboxSource};
use toolaah_clock::Clock;
#[cfg(feature = "postgres")]
use toolaah_db::db::PgDb;
use toolaah_outbox::queue::{ClaimedRow, Queue};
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

/// The `GET /v1/wa/outbox` long-poll and its ack over an M21 queue.
pub struct WaOutbox {
    queue: Arc<Queue>,
    wait: Arc<dyn Clock>,
}

impl WaOutbox {
    /// A source over `queue`, waiting on `wait`, which can be a different clock from the one
    /// inside `queue`.
    pub fn new(queue: Arc<Queue>, wait: Arc<dyn Clock>) -> WaOutbox {
        WaOutbox { queue, wait }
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
                    Some(item) if item.claim_key.is_none() && item.reply_to.is_none() => {
                        match self.queue.complete_kinds(row.id, &KINDS).await {
                            Ok(()) => page.items.push(item),
                            Err(e) => {
                                eprintln!(
                                    "toolaah-core-bin: wa outbox row {}: complete error {:?}",
                                    row.id.get(),
                                    e.code
                                );
                                fail_err.get_or_insert(e);
                            }
                        }
                    }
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
        _ack: WaAck,
    ) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + '_>> {
        Box::pin(self.queue.complete_kinds(id, &KINDS))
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

/// The prod source: a queue over `PgOutboxStore::for_kinds(pg.outbox(), KINDS)` with the workers'
/// `SeqJitter::new(0)` on `clock` (core's `Clock`); the long-poll waits on `wait`, a real
/// monotonic clock (CR-163). A refused kind set is an `Err`, never an unscoped store.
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
    Ok(WaOutbox::new(Arc::new(queue), wait))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use toolaah_clock::{FakeClock, UtcTime};
    use toolaah_outbox::queue::CLAIM_LEASE;
    use toolaah_outbox::queue::{MemStore, OutboxStore, RowState};
    use toolaah_ports::MockTx;

    /// A `MemStore` queue on a `FakeClock`, and the source over it.
    fn source() -> (Arc<FakeClock>, Arc<MemStore>, WaOutbox) {
        let clock = Arc::new(FakeClock::new(UtcTime::from_unix_micros(
            1_800_000_000_000_000,
        )));
        let store = Arc::new(MemStore::new(clock.clone()));
        let queue = Queue::new(
            store.clone(),
            clock.clone(),
            Arc::new(crate::workers::outbox::SeqJitter::new(0)),
        );
        let src = WaOutbox::new(Arc::new(queue), clock.clone());
        (clock, store, src)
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

    /// CR-165 (defects row 3): a post-only row (no `claim_key`, no `reply_to`), such as the LKS
    /// Delivery post, is `DONE` as it is handed out, so it is never handed out again after the
    /// lease; a row with either key stays `CLAIMED` for the bridge's ack.
    #[tokio::test]
    async fn post_only_row_is_done_when_handed_out_and_never_again() {
        let (clock, store, src) = source();
        let post = insert(&store, r#"{"chat_jid":"g2","reply_to":null,"text":"post"}"#).await;
        let reply = insert(&store, r#"{"chat_jid":"g1","reply_to":"m1","text":"hi"}"#).await;
        let keyed = insert(
            &store,
            r#"{"chat_jid":"g1","claim_key":"k1","text":"hold"}"#,
        )
        .await;

        assert_eq!(poll_ids(&src).await, [post, reply, keyed]);
        assert_eq!(state(&store, post), RowState::Done);
        assert_eq!(state(&store, reply), RowState::Claimed);
        assert_eq!(state(&store, keyed), RowState::Claimed);

        clock.advance(CLAIM_LEASE + Duration::from_secs(1));
        assert_eq!(poll_ids(&src).await, [reply, keyed], "after the lease");
        src.ack(
            post,
            WaAck::new(
                "gowa-1",
                clock.now_utc(),
                clock.now_utc(),
                clock.now_utc(),
                clock.now_utc(),
            ),
        )
        .await
        .expect("an ack of the done post is Ok");
        assert_eq!(state(&store, post), RowState::Done);
    }
}
