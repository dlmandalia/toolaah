//! CR-144 red-run stub of crates/toolaah-core-bin/src/bridge.rs (evidence/CR-144/run.sh red):
//! the same API with `verify` returning `STUB_VERIFY` (run.sh sets `false`, then `true`), an
//! outbox that always returns an empty page, and an ack that is always `Ok`.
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

/// Set by run.sh red.
const STUB_VERIFY: bool = false;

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
        let _ = token;
        STUB_VERIFY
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
    clock: Arc<dyn Clock>,
}

impl WaOutbox {
    /// A source over `queue`, waiting on `clock`.
    pub fn new(queue: Arc<Queue>, clock: Arc<dyn Clock>) -> WaOutbox {
        WaOutbox { queue, clock }
    }

    /// Stub: always an empty page.
    async fn poll(&self, _wait_ms: u32) -> Result<WaOutboxPage, Error> {
        let _ = (&self.queue, &self.clock, item as fn(&ClaimedRow) -> Option<WaOutboxItem>);
        Ok(WaOutboxPage::default())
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
        let _ = id;
        Box::pin(async { Ok(()) })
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
/// `SeqJitter::new(0)`. A refused kind set is an `Err`, never an unscoped store.
#[cfg(feature = "postgres")]
pub fn outbox_from(pg: &Arc<PgDb>, clock: Arc<dyn Clock>) -> Result<WaOutbox, Error> {
    let store = toolaah_outbox::pg::PgOutboxStore::for_kinds(pg.outbox().clone(), &KINDS)?;
    let queue = Queue::new(
        Arc::new(store),
        clock.clone(),
        Arc::new(crate::workers::outbox::SeqJitter::new(0)),
    );
    Ok(WaOutbox::new(Arc::new(queue), clock))
}
