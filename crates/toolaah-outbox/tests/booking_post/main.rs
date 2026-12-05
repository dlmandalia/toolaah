//! U2.47 booking_post tests: the txns over `MemBookingPostStore` with a `FakeClock` (04-lld/
//! 08-delta-v042-txn.md §2-5; -table.md §2), the path-aware F8 lock-order lint and the no-net-IO /
//! L13 lint. Every module name starts with `booking_post` so the gate filter selects all of them.
//! `tests/handoff/main.rs` (U2.44) does not declare `booking_post`, so the takeover tests in
//! `tests/handoff/booking_post/` are included here by `#[path]` (evidence/U2.47/defects.md).

/// Runs `$body` (a future using `$tx: &mut MemTxn`) in one txn of `$store`; commits only on Ok.
macro_rules! in_tx {
    ($store:expr, $tx:ident => $body:expr) => {{
        let mut txn = toolaah_outbox::booking_post::BookingPostStore::begin(&$store)
            .await
            .unwrap();
        let out = {
            let $tx = &mut txn;
            $body.await
        };
        if out.is_ok() {
            toolaah_outbox::booking_post::BookingPostStore::commit(&$store, txn)
                .await
                .unwrap();
        }
        out
    }};
}

#[path = "allowlist.rs"]
mod booking_post_allowlist;
#[path = "ask_answer.rs"]
mod booking_post_ask_answer;
#[path = "cas.rs"]
mod booking_post_cas;
#[path = "../handoff/booking_post/classify_fail.rs"]
mod booking_post_classify_fail;
#[path = "clerk.rs"]
mod booking_post_clerk;
#[path = "expiry.rs"]
mod booking_post_expiry;
#[path = "fail.rs"]
mod booking_post_fail;
#[path = "late_ack.rs"]
mod booking_post_late_ack;
#[path = "../handoff/booking_post/lease.rs"]
mod booking_post_lease;
#[path = "lint_lock_order.rs"]
mod booking_post_lint_lock_order;
#[path = "lint_net_io.rs"]
mod booking_post_lint_net_io;
#[path = "startup.rs"]
mod booking_post_startup;
#[path = "unhanded.rs"]
mod booking_post_unhanded;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use toolaah_clock::{FakeClock, UtcTime};
use toolaah_outbox::booking_post::txn::{ack_post, expire, intent};
use toolaah_outbox::booking_post::{
    BookingPost, BookingPostId, BookingPostStore, MemBookingPostStore, OutboxRow,
};
use toolaah_outbox::queue::Jitter;
use toolaah_types::OutboxId;

/// Fake clock start: 2026-11-27T00:00:00Z.
pub const T0: UtcTime = UtcTime::from_unix_micros(1_795_737_600_000_000);

/// Jitter source that always returns 0 or 100 % of `max`.
pub struct FixedJitter {
    pub full: bool,
}

impl Jitter for FixedJitter {
    fn sample(&self, max: Duration) -> Duration {
        if self.full { max } else { Duration::ZERO }
    }
}

/// A store on a fake clock at `T0`.
pub struct Fx {
    pub clock: FakeClock,
    pub store: MemBookingPostStore,
}

impl Default for Fx {
    fn default() -> Fx {
        Fx::new()
    }
}

impl Fx {
    pub fn new() -> Fx {
        let clock = FakeClock::new(T0);
        let store = MemBookingPostStore::new(Arc::new(clock.clone()));
        Fx { clock, store }
    }

    pub fn now(&self) -> UtcTime {
        self.store.clock_timestamp()
    }

    pub fn req(key: &str) -> intent::NewIntent {
        intent::NewIntent {
            idem_key: key.to_owned(),
            dup_key: format!("dup-{key}").into_bytes(),
            chat_jid: "120363000000000001@g.us".to_owned(),
            payload: format!("{{\"trade\":\"{key}\"}}"),
            msg_claim_key: format!("claim-{key}"),
        }
    }

    /// A committed intent: the row and its first outbox row.
    pub async fn intent(&self, key: &str) -> (BookingPostId, OutboxId) {
        let out = in_tx!(self.store, tx => intent::run(&self.store, tx, &self.clock, Fx::req(key)));
        match out.unwrap() {
            intent::IntentOutcome::Created { id, outbox_id } => (id, outbox_id),
            other => panic!("intent not created: {other:?}"),
        }
    }

    /// Hands outbox row `id` out until now + 10 s, as the U2.44 handoff + lease do.
    pub fn hand(&self, id: OutboxId) {
        let until = self.now().checked_add(Duration::from_secs(10)).unwrap();
        assert!(
            self.store.edit(|d| d.hand_out(id, until)),
            "row {id:?} not NEW"
        );
    }

    pub fn bp(&self, id: BookingPostId) -> BookingPost {
        self.store
            .snapshot()
            .booking_posts
            .into_iter()
            .find(|b| b.id == id)
            .unwrap()
    }

    pub fn outbox(&self, id: OutboxId) -> OutboxRow {
        self.store
            .snapshot()
            .outbox
            .into_iter()
            .find(|r| r.id == id)
            .unwrap()
    }

    /// Device ack of outbox row `id`, committed on Ok.
    pub async fn ack(&self, id: OutboxId) -> ack_post::AckOutcome {
        let ack = ack_post::DeviceAck { outbox_id: id };
        in_tx!(self.store, tx => ack_post::run(&self.store, tx, &self.clock, ack)).unwrap()
    }

    /// An intent whose lease ran out and the sweeper moved to SEND_UNKNOWN.
    pub async fn send_unknown(&self, key: &str) -> (BookingPostId, OutboxId) {
        let (id, row) = self.intent(key).await;
        self.hand(row);
        self.clock.advance(Duration::from_secs(11));
        assert_eq!(expire::sweep(&self.store).await.unwrap(), vec![id]);
        (id, row)
    }
}

/// The `toolaah-outbox` package dir at run time: a shared CARGO_TARGET_DIR can reuse a test binary
/// built in another worktree (ADR-024 R9).
pub fn manifest_dir() -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}
