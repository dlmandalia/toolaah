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
//! [`PgHoldingStore`] (U2.00z, `postgres` feature) runs the statements above on the `PgDb::outbox()`
//! pool, and its txn is also the port `Tx` the M21 queue enqueues and marks done in. The queue sits
//! on the CR-070 kind-scoped `PgOutboxStore::for_kinds(PgDb::outbox(), ["holding"])` (U2.00q); it
//! only enqueues and calls `holding_done` and never claims, and the scope keeps it so if a claim is
//! ever added. The registered [`spawn`] runs [`spawn_with`] on them when the state holds a `PgDb`,
//! and idles until shutdown without one (`MockDb` test connectors). A refused kind set is a worker
//! error, never an unscoped store.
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

#[cfg(feature = "postgres")]
pub use self::pg::PgHoldingStore;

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
/// Longest sleep between passes, so rows left for the save txn are rechecked; also the outbox and
/// reallot recheck (`outbox::next_batch`).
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

/// The next wake: the next `due_at`, at most [`RECHECK`] away (also the outbox and reallot loops).
pub(super) fn next_wake(clock: &dyn Clock, next: Option<UtcTime>) -> Mono {
    let now = clock.monotonic();
    let until_due = next.map_or(RECHECK, |due| {
        let micros = due
            .unix_micros()
            .saturating_sub(clock.now_utc().unix_micros());
        Duration::from_micros(u64::try_from(micros).unwrap_or(0))
    });
    now.checked_add(until_due.min(RECHECK)).unwrap_or(now)
}

/// Kinds this worker's queue is scoped to (04-lld/02-w2-core-bin §2 `holding`).
pub const KINDS: [&str; 1] = ["holding"];

/// The registered worker: [`spawn_with`] on [`PgHoldingStore`] and a queue over the kind-scoped
/// `PgOutboxStore` for [`KINDS`], both on the `PgDb::outbox()` pool; idles when the state has no
/// `PgDb`.
pub fn spawn(s: &AppState, sd: Shutdown) -> JoinHandle<()> {
    #[cfg(feature = "postgres")]
    if let Some(pg) = &s.pg {
        let pool = pg.outbox().clone();
        let store = match toolaah_outbox::pg::PgOutboxStore::for_kinds(pool.clone(), &KINDS) {
            Ok(store) => store,
            Err(e) => return super::outbox::refused(s, sd, "holding", e),
        };
        let queue = Queue::new(
            Arc::new(store),
            s.clock.clone(),
            Arc::new(super::outbox::SeqJitter::new(0)),
        );
        return spawn_with(s, sd, Arc::new(PgHoldingStore::new(pool)), Arc::new(queue));
    }
    #[cfg(not(feature = "postgres"))]
    let _ = s;
    idle(
        sd,
        "holding",
        "no PgDb handle (MockDb connector); no Postgres HoldingStore to run",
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

#[cfg(feature = "postgres")]
mod pg {
    use std::sync::Arc;

    use sqlx::postgres::PgArguments;
    use sqlx::query::Query;
    use sqlx::{PgPool, Postgres, Row, Transaction};
    use tokio::sync::Mutex;
    use toolaah_ports::{Error, ErrorCode, Param, Tx};
    use toolaah_types::OutboxId;

    use super::{
        CLAIM_SQL, DUE_SQL, Due, HoldingRow, HoldingStore, HoldingTx, LOCK_SQL, LOCK_TIMEOUT_SQL,
        READ_SQL,
    };
    use crate::state::BoxFut;

    /// One open txn, shared by [`PgHoldingTx`] and the port `Tx` the M21 queue writes through.
    type Shared = Arc<Mutex<Option<Transaction<'static, Postgres>>>>;

    /// sqlx errors as in `toolaah-db` (04-lld/00-error-codes §2): pool timeout and `55P03` are
    /// `BUSY`, `40001`/`40P01` are `RETRY_EXHAUSTED`, the rest `INTERNAL`; fixed details only.
    fn map(e: sqlx::Error) -> Error {
        let code = match &e {
            sqlx::Error::PoolTimedOut => ErrorCode::Busy,
            sqlx::Error::Database(db) => match db.code().as_deref() {
                Some("55P03") => ErrorCode::Busy,
                Some("40001" | "40P01") => ErrorCode::RetryExhausted,
                _ => ErrorCode::Internal,
            },
            _ => ErrorCode::Internal,
        };
        Error::new(code, "holding: database error")
    }

    fn closed() -> Error {
        Error::new(ErrorCode::Internal, "holding: txn already finished")
    }

    /// Postgres [`HoldingStore`] on the outbox pool (`PgDb::outbox()`).
    #[derive(Clone, Debug)]
    pub struct PgHoldingStore {
        pool: PgPool,
    }

    impl PgHoldingStore {
        /// Store over `pool`, the pool `PgDb::outbox()` returns.
        pub fn new(pool: PgPool) -> PgHoldingStore {
            PgHoldingStore { pool }
        }
    }

    impl HoldingStore for PgHoldingStore {
        /// [`DUE_SQL`] in its own short read. `next` is always `None`: no statement reads the next
        /// `due_at`, so the loop rechecks every `RECHECK`.
        fn due(&self, limit: usize) -> BoxFut<'_, Due> {
            Box::pin(async move {
                let limit = i64::try_from(limit).unwrap_or(i64::MAX);
                let ids: Vec<i64> = sqlx::query_scalar(DUE_SQL)
                    .bind(limit)
                    .fetch_all(&self.pool)
                    .await
                    .map_err(map)?;
                Ok(Due {
                    ids: ids.into_iter().map(OutboxId::new).collect(),
                    next: None,
                })
            })
        }

        fn begin(&self) -> BoxFut<'_, Box<dyn HoldingTx>> {
            Box::pin(async move {
                let mut tx = self.pool.begin().await.map_err(map)?;
                sqlx::query(LOCK_TIMEOUT_SQL)
                    .execute(&mut *tx)
                    .await
                    .map_err(map)?;
                let shared: Shared = Arc::new(Mutex::new(Some(tx)));
                let t: Box<dyn HoldingTx> = Box::new(PgHoldingTx {
                    port: Box::new(PortTx { tx: shared.clone() }),
                    tx: shared,
                });
                Ok(t)
            })
        }
    }

    /// One holding row's txn; dropping it rolls back.
    struct PgHoldingTx {
        tx: Shared,
        port: Box<dyn Tx>,
    }

    impl HoldingTx for PgHoldingTx {
        fn read_unlocked(&mut self, id: OutboxId) -> BoxFut<'_, Option<HoldingRow>> {
            Box::pin(async move {
                let mut guard = self.tx.lock().await;
                let tx = guard.as_mut().ok_or_else(closed)?;
                let row = sqlx::query(READ_SQL)
                    .bind(id.get())
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(map)?;
                let Some(row) = row else {
                    return Ok(None);
                };
                let key: Option<String> = row.try_get(0).map_err(map)?;
                let payload: String = row.try_get(1).map_err(map)?;
                // A holding row without a claim key has no claim to read; it is left as is.
                Ok(key.map(|claim_key| HoldingRow {
                    id,
                    claim_key,
                    payload,
                }))
            })
        }

        fn claim_for_share<'a>(&'a mut self, key: &'a str) -> BoxFut<'a, Option<String>> {
            Box::pin(async move {
                let mut guard = self.tx.lock().await;
                let tx = guard.as_mut().ok_or_else(closed)?;
                sqlx::query_scalar(CLAIM_SQL)
                    .bind(key)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(map)
            })
        }

        fn lock_new(&mut self, id: OutboxId) -> BoxFut<'_, bool> {
            Box::pin(async move {
                let mut guard = self.tx.lock().await;
                let tx = guard.as_mut().ok_or_else(closed)?;
                let got: Option<i64> = sqlx::query_scalar(LOCK_SQL)
                    .bind(id.get())
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(map)?;
                Ok(got.is_some())
            })
        }

        fn outbox_tx(&mut self) -> &mut Box<dyn Tx> {
            &mut self.port
        }

        fn commit(self: Box<Self>) -> BoxFut<'static, ()> {
            Box::pin(async move {
                let tx = self.tx.lock().await.take().ok_or_else(closed)?;
                tx.commit().await.map_err(map)
            })
        }
    }

    /// The holding txn as a port `Tx` for `Queue::enqueue` and `Queue::holding_done`; committing
    /// is the holding txn's job, so its own `commit` is refused.
    struct PortTx {
        tx: Shared,
    }

    fn bind<'q>(
        mut q: Query<'q, Postgres, PgArguments>,
        params: &[Param],
    ) -> Query<'q, Postgres, PgArguments> {
        for p in params {
            q = match *p {
                Param::I64(v) => q.bind(v),
                Param::Text(ref v) => q.bind(v.as_ref()),
                Param::Bool(v) => q.bind(v),
            };
        }
        q
    }

    // Written out as the `async_trait` expansion: `async-trait` is only a dev-dependency here.
    impl Tx for PortTx {
        fn commit<'async_trait>(self: Box<Self>) -> BoxFut<'async_trait, ()>
        where
            Self: 'async_trait,
        {
            Box::pin(async {
                Err(Error::new(
                    ErrorCode::Internal,
                    "holding: the outbox Tx commits with its holding txn",
                ))
            })
        }

        fn execute<'life0, 'life1, 'async_trait>(
            &'life0 mut self,
            sql: &'static str,
            params: &'life1 [Param],
        ) -> BoxFut<'async_trait, u64>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async move {
                let mut guard = self.tx.lock().await;
                let tx = guard.as_mut().ok_or_else(closed)?;
                let done = bind(sqlx::query(sql), params)
                    .execute(&mut **tx)
                    .await
                    .map_err(map)?;
                Ok(done.rows_affected())
            })
        }

        fn fetch_i64<'life0, 'life1, 'async_trait>(
            &'life0 mut self,
            sql: &'static str,
            params: &'life1 [Param],
        ) -> BoxFut<'async_trait, Option<i64>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async move {
                let mut guard = self.tx.lock().await;
                let tx = guard.as_mut().ok_or_else(closed)?;
                let row = bind(sqlx::query(sql), params)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(map)?;
                match row {
                    Some(row) => row.try_get::<i64, _>(0).map(Some).map_err(map),
                    None => Ok(None),
                }
            })
        }
    }
}
