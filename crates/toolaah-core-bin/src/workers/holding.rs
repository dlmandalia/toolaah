//! ORDER: 70
//! Worker `holding`: the FR-11 45 s holding reply (04-lld/02-w2-core-bin §2 `holding`;
//! 04-lld/00-claim-state F19; 04-lld/00-contracts-db-ledger §4).
//!
//! - **Trigger.** Due `holding` rows: the M21 queue's in-process wake (armed before each read,
//!   F11), else `Clock::sleep_until` the next `due_at`, rechecking at least every [`RECHECK`].
//! - **DB class.** outbox+sweep.
//! - **Concurrency.** 1; one row per txn.
//! - **Contract.** Each row runs the N1 protocol of contracts/sql/0020_outbox_holding_lock.sql in its
//!   own txn, in this order (msg_claim is before outbox in contracts/sql/lock_order.txt):
//!   0. `SET LOCAL lock_timeout = '1s'` ([`LOCK_TIMEOUT_SQL`], run by [`HoldingStore::begin`]);
//!   1. read the outbox row with no lock ([`READ_SQL`]);
//!   2. `msg_claim ... FOR SHARE` on its `claim_key` ([`CLAIM_SQL`]);
//!   3. `outbox ... state = 'NEW' FOR UPDATE SKIP LOCKED` ([`LOCK_SQL`]); 0 rows: stop.
//!
//!   No outbox row lock is held while `msg_claim` is locked. Only when the claim is `IN_PROGRESS`
//!   is the reply enqueued (M21 `Outbox::enqueue`, kind `wa_reply`, the holding payload) and the row
//!   marked done (M21 `Queue::holding_done`) in the same txn. For `DONE`/`ASKED`/`FAILED` nothing is
//!   sent and the row is left for the save txn to mark DONE (F19). A step error, including
//!   `lock_timeout` (55P03), gives up the row until the next pass.
//!
//! The Postgres [`HoldingStore`] runs the statements above and pairs them with the Postgres
//! `OutboxStore`; both belong to U2.00, so the registered [`spawn`] idles until shutdown and U2.00
//! calls [`spawn_with`].
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::task::JoinHandle;
use toolaah_clock::{Clock, Mono, UtcTime};
use toolaah_outbox::queue::{BATCH, Queue};
use toolaah_ports::{Error, Outbox, OutboxKind, Tx};
use toolaah_types::OutboxId;

use super::outbox::{ERROR_PAUSE, idle, pause, supervise};
use crate::state::{AppState, BoxFut, Shutdown};

/// Step 0, first in each row's txn.
pub const LOCK_TIMEOUT_SQL: &str = "SET LOCAL lock_timeout = '1s'";
/// Step 1: the holding row, no lock. Binds `$1` = outbox id; returns `claim_key`, `payload`.
pub const READ_SQL: &str = "SELECT payload->>'claim_key', payload::text FROM outbox \
     WHERE id = $1 AND kind = 'holding'";
/// Step 2: the claim, `FOR SHARE`. Binds `$1` = claim key; returns `state`.
pub const CLAIM_SQL: &str = "SELECT state FROM msg_claim WHERE key = $1 FOR SHARE";
/// Step 3: the row, locked only while still `NEW`. Binds `$1` = outbox id; 0 rows: stop.
pub const LOCK_SQL: &str =
    "SELECT id FROM outbox WHERE id = $1 AND state = 'NEW' FOR UPDATE SKIP LOCKED";
/// Due rows for a pass, no lock. Binds `$1` = limit.
pub const DUE_SQL: &str = "SELECT id FROM outbox WHERE kind = 'holding' AND state = 'NEW' \
     AND due_at <= now() ORDER BY due_at, id LIMIT $1";
/// Longest sleep between passes, so rows left for the save txn are rechecked.
pub const RECHECK: Duration = Duration::from_secs(1);
/// Claim state that lets the reply go out.
pub const IN_PROGRESS: &str = "IN_PROGRESS";

/// Step 1 result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoldingRow {
    /// Outbox id.
    pub id: OutboxId,
    /// `payload->>'claim_key'`.
    pub claim_key: String,
    /// The payload, sent as the reply.
    pub payload: String,
}

/// Due holding rows and the next `due_at` among those not due yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Due {
    /// Due `NEW` rows, oldest first.
    pub ids: Vec<OutboxId>,
    /// Earliest `due_at` of the `NEW` rows not yet due.
    pub next: Option<UtcTime>,
}

/// The N1 statements on one holding row, in one txn.
pub trait HoldingTx: Send {
    /// Step 1, [`READ_SQL`].
    fn read_unlocked(&mut self, id: OutboxId) -> BoxFut<'_, Option<HoldingRow>>;
    /// Step 2, [`CLAIM_SQL`]: the claim state, `None` if no claim row.
    fn claim_for_share<'a>(&'a mut self, key: &'a str) -> BoxFut<'a, Option<String>>;
    /// Step 3, [`LOCK_SQL`]: `true` if the row was locked while `NEW`.
    fn lock_new(&mut self, id: OutboxId) -> BoxFut<'_, bool>;
    /// The same txn as a port `Tx`, for the M21 calls.
    fn outbox_tx(&mut self) -> &mut Box<dyn Tx>;
    /// Commits; dropping instead rolls back.
    fn commit(self: Box<Self>) -> BoxFut<'static, ()>;
}

/// Source of holding rows and their txns.
pub trait HoldingStore: Send + Sync {
    /// Up to `limit` due rows, [`DUE_SQL`], in its own short read.
    fn due(&self, limit: usize) -> BoxFut<'_, Due>;
    /// A new txn that has run [`LOCK_TIMEOUT_SQL`].
    fn begin(&self) -> BoxFut<'_, Box<dyn HoldingTx>>;
}

/// What one row's step did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Claim `IN_PROGRESS`: reply enqueued and the row marked done.
    Sent,
    /// Claim not `IN_PROGRESS` (or missing): nothing sent; the row stays for the save txn.
    Left,
    /// Row gone, not `NEW`, or locked by another txn: nothing to do.
    Skipped,
}

/// What a pass did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pass {
    /// Replies sent.
    pub sent: usize,
    /// Rows left for the save txn.
    pub left: usize,
    /// Rows skipped or failed.
    pub skipped: usize,
    /// Earliest `due_at` not yet due.
    pub next: Option<UtcTime>,
}

/// One row through N1 in its own txn.
pub async fn step(store: &dyn HoldingStore, queue: &Queue, id: OutboxId) -> Result<Step, Error> {
    let mut tx = store.begin().await?;
    // 1. Unlocked read.
    let Some(row) = tx.read_unlocked(id).await? else {
        return Ok(Step::Skipped);
    };
    // 2. msg_claim FOR SHARE, before any outbox row lock.
    let claim = tx.claim_for_share(&row.claim_key).await?;
    // 3. outbox FOR UPDATE SKIP LOCKED, only while NEW.
    if !tx.lock_new(id).await? {
        return Ok(Step::Skipped);
    }
    if claim.as_deref() != Some(IN_PROGRESS) {
        // F19: the DONE/ASKED save txn marks this row DONE; dropping the txn releases the locks.
        return Ok(Step::Left);
    }
    queue
        .enqueue(tx.outbox_tx(), OutboxKind::WaReply, row.payload)
        .await?;
    queue.holding_done(tx.outbox_tx(), id).await?;
    tx.commit().await?;
    Ok(Step::Sent)
}

/// One pass over the due rows, one txn each.
pub async fn pass(store: &dyn HoldingStore, queue: &Queue) -> Result<Pass, Error> {
    let due = store.due(BATCH).await?;
    let mut out = Pass {
        next: due.next,
        ..Pass::default()
    };
    for id in due.ids {
        match step(store, queue, id).await {
            Ok(Step::Sent) => out.sent += 1,
            Ok(Step::Left) => out.left += 1,
            Ok(Step::Skipped) => out.skipped += 1,
            Err(e) => {
                eprintln!("toolaah-core-bin: holding: row {} given up: {e}", id.get());
                out.skipped += 1;
            }
        }
    }
    Ok(out)
}

/// The next wake: the next `due_at`, at most [`RECHECK`] away.
fn next_wake(clock: &dyn Clock, next: Option<UtcTime>) -> Mono {
    let now = clock.monotonic();
    let until_due = next.map_or(RECHECK, |due| {
        let micros = due
            .unix_micros()
            .saturating_sub(clock.now_utc().unix_micros());
        Duration::from_micros(u64::try_from(micros).unwrap_or(0))
    });
    now.checked_add(until_due.min(RECHECK)).unwrap_or(now)
}

/// The registered worker. No Postgres `HoldingStore`/`OutboxStore` on this base (U2.00): idles.
pub fn spawn(_s: &AppState, sd: Shutdown) -> JoinHandle<()> {
    idle(
        sd,
        "holding",
        "no Postgres HoldingStore/M21 queue on this base; U2.00 calls spawn_with",
    )
}

/// The holding loop over `store` and `queue`, under `supervise`.
pub fn spawn_with(
    s: &AppState,
    sd: Shutdown,
    store: Arc<dyn HoldingStore>,
    queue: Arc<Queue>,
) -> JoinHandle<()> {
    let clock = s.clock.clone();
    let stop = sd.clone();
    supervise(s, sd, "holding", move |health| {
        let (store, queue, clock, sd) = (store.clone(), queue.clone(), clock.clone(), stop.clone());
        async move {
            let wake = queue.notifier();
            while !sd.is_set() {
                let mut woken = pin!(wake.notified());
                woken.as_mut().enable();
                match pass(&*store, &queue).await {
                    Ok(p) => {
                        health.clean_tick();
                        tokio::select! {
                            () = woken => {}
                            () = clock.sleep_until(next_wake(&*clock, p.next)) => {}
                            () = sd.wait() => return,
                        }
                    }
                    Err(e) => {
                        eprintln!("toolaah-core-bin: holding: due read failed: {e}");
                        if !pause(&*clock, &sd, ERROR_PAUSE).await {
                            return;
                        }
                    }
                }
            }
        }
    })
}
