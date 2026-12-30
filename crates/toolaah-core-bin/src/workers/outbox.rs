//! ORDER: 10
//! Worker `outbox`: delivers `render`, `vault_deliver`, `sheet_mirror`, `digest` and `reminder` rows
//! (04-lld/02-w2-core-bin §2 `outbox`, §4 "outbox wake"; contracts/sql/0012_outbox.sql).
//!
//! - **Trigger.** [`next_batch`]: the queue's in-process NOTIFY is armed before each claim (F11),
//!   else `Clock::sleep_until` the earliest `due_at`, rechecking at least every `holding::RECHECK`.
//!   NOTIFY is only a wake-up; the table is the truth.
//! - **DB class.** outbox+sweep, through the M21 queue. Each claim takes at most 32 due rows
//!   `FOR UPDATE SKIP LOCKED` and commits before any port is called, so no connection is held while
//!   rendering, mailing or writing Sheets.
//! - **Concurrency.** One loop, one batch at a time.
//! - **Contract.** Success is `Queue::complete`; failure is `Queue::fail` (backoff 1 s doubling to
//!   5 min plus jitter, `DEAD` after 10). The SQL and backoff rules are M21's; none is copied here.
//!   One exception (CR-212, ADR-051): a `sheet_mirror` row whose delivery is the Sheet not-enabled
//!   error (`features_disabled::is_not_enabled(.., "features.sheet")`) is logged with its id and
//!   made `DEAD` at once by `Queue::fail_permanent`, never `complete`d, and the batch goes on.
//!   Every other error, a real `BUSY` included, is `Queue::fail`.
//!   `holding` and `reallot` rows belong to their own workers and `wa_*` rows to the bridge long-poll
//!   (U2.08): the queue handed to [`spawn_with`] must claim only [`KINDS`]. A row of another kind is
//!   left to its claim lease.
//! - **Reminder** (CR-147; 02-prd-channels FR-72). A `reminder` row is delivered as one group
//!   `wa_reply` row to the LKS Bullion group (Settings `fr60_bullion_jid`), staged through the
//!   `Outbox` slot in its own `Db` txn; the bridge long-poll sends it. A bad payload or jid, or no
//!   `Settings`, `Outbox` or `Db`, is an `Err`, so the row backs off.
//!
//! This file also holds the restart supervisor every worker runs under ([`supervise`]): a panicking
//! body restarts after 1 s doubling to 30 s on `Clock`, and the worker counts as unhealthy for
//! `/readyz` from the panic until its first clean tick.
//!
//! The registered [`spawn`] (U2.00q) runs [`spawn_with`] with [`PortDelivery`] on a queue over the
//! CR-070 kind-scoped `PgOutboxStore::for_kinds(PgDb::outbox(), KINDS)`, so it never claims another
//! worker's rows; it idles until shutdown when the state has no `PgDb` (`MockDb` test connectors).
//! A refused kind set is a worker error ([`refused`]), never an unscoped store.
//!
//! **Startup retire** (CR-212, ADR-051 ruling 6). This worker never claims `invoice_sheet_mirror`
//! rows. When [`spawn`] starts with a `PgDb` and the startup Settings slot says `features.sheet`
//! is `"disabled"` (`features_disabled::disabled`, read once), each pass of the loop, before its
//! claim, first runs [`RETIRE_SQL`] in one transaction on the outbox pool under
//! `lock_timeout = '1s'`: every `NEW` or `CLAIMED` `invoice_sheet_mirror` row becomes `RETIRED`
//! with `claim_until` cleared. The first pass runs it before the first claim. A failure is logged
//! and the loop goes on delivering; the next pass (a claimed batch, or an idle recheck with
//! nothing claimed) retries it, once per pass, until it succeeds. Shutdown cancels a pending one.
//! Other workers' `next_batch` loops run no such step.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use serde::Deserialize;
use tokio::task::JoinHandle;
use toolaah_clock::Clock;
use toolaah_outbox::queue::{BATCH, ClaimedRow, Jitter, Queue};
use toolaah_ports::{Db, Error, ErrorCode, OutboxKind};

use crate::features_disabled::{SHEET, is_not_enabled};
use crate::state::{AppState, BoxFut, Ports, Readiness, Shutdown};

/// Kinds this worker delivers (04-lld/02-w2-core-bin §2 `outbox`).
pub const KINDS: [&str; 5] = [
    "render",
    "vault_deliver",
    "sheet_mirror",
    "digest",
    "reminder",
];
/// First restart delay after a panic.
pub const RESTART_FIRST: Duration = Duration::from_secs(1);
/// Restart delay cap.
pub const RESTART_CAP: Duration = Duration::from_secs(30);
/// Pause after a failed claim before the next one.
pub const ERROR_PAUSE: Duration = Duration::from_secs(1);

/// `Queue::next_batch` with a bounded recheck: claims into `batch`, and while nothing is claimed
/// waits for the queue's wake, the earliest `due_at` or `holding::RECHECK`, whichever comes first.
/// The registered workers' queues are their own: rows staged through `Deps.outbox` or by SQL never
/// signal their wake, so without the recheck an idle worker would not see them.
pub(crate) async fn next_batch(
    queue: &Queue,
    clock: &dyn Clock,
    batch: &mut Vec<ClaimedRow>,
) -> Result<(), Error> {
    next_batch_with(queue, clock, batch, None).await
}

/// Work a loop runs once per pass, before the pass's claim (CR-212 startup retire).
trait BeforeClaim: Send + Sync {
    /// Runs the step; it reports its own errors and never fails the pass.
    fn run(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

/// [`next_batch`] that runs `before` (if any) at the start of every pass: each claim, including
/// the one after an idle recheck.
async fn next_batch_with(
    queue: &Queue,
    clock: &dyn Clock,
    batch: &mut Vec<ClaimedRow>,
    before: Option<&dyn BeforeClaim>,
) -> Result<(), Error> {
    let wake = queue.notifier();
    loop {
        if let Some(step) = before {
            step.run().await;
        }
        let mut woken = pin!(wake.notified());
        woken.as_mut().enable();
        let next = queue.claim_batch(batch).await?;
        if !batch.is_empty() {
            return Ok(());
        }
        tokio::select! {
            () = woken => {}
            () = clock.sleep_until(super::holding::next_wake(clock, next)) => {}
        }
    }
}

/// Delay before restart number `restarts` (from 1): 1 s doubling, capped at 30 s.
pub fn restart_delay(restarts: u32) -> Duration {
    1u32.checked_shl(restarts.saturating_sub(1))
        .map_or(RESTART_CAP, |f| RESTART_FIRST.saturating_mul(f))
        .min(RESTART_CAP)
}

/// Unhealthy worker count per `Readiness`, fed to `Readiness::set_unhealthy_workers`.
static UNHEALTHY: Mutex<Vec<(Weak<Readiness>, u32)>> = Mutex::new(Vec::new());

fn count_unhealthy(ready: &Arc<Readiness>, up: bool) {
    let mut list = UNHEALTHY.lock().unwrap_or_else(PoisonError::into_inner);
    list.retain(|(w, _)| w.strong_count() > 0);
    let pos = list
        .iter()
        .position(|(w, _)| std::ptr::eq(w.as_ptr(), Arc::as_ptr(ready)));
    let pos = pos.unwrap_or_else(|| {
        list.push((Arc::downgrade(ready), 0));
        list.len() - 1
    });
    if let Some((_, n)) = list.get_mut(pos) {
        *n = if up {
            n.saturating_add(1)
        } else {
            n.saturating_sub(1)
        };
        ready.set_unhealthy_workers(*n);
    }
}

/// A worker's liveness for `/readyz`: unhealthy from a panic until [`Health::clean_tick`].
#[derive(Clone)]
pub struct Health {
    ready: Arc<Readiness>,
    sick: Arc<AtomicBool>,
    restarts: Arc<AtomicU32>,
}

impl Health {
    fn new(ready: Arc<Readiness>) -> Health {
        Health {
            ready,
            sick: Arc::new(AtomicBool::new(false)),
            restarts: Arc::new(AtomicU32::new(0)),
        }
    }

    /// One tick or batch finished without a panic.
    pub fn clean_tick(&self) {
        self.restarts.store(0, Ordering::Relaxed);
        if self.sick.swap(false, Ordering::Relaxed) {
            count_unhealthy(&self.ready, false);
        }
    }

    /// No panic since the last clean tick.
    pub fn is_healthy(&self) -> bool {
        !self.sick.load(Ordering::Relaxed)
    }

    /// Marks a panic; the restart number since the last clean tick.
    fn panicked(&self) -> u32 {
        if !self.sick.swap(true, Ordering::Relaxed) {
            count_unhealthy(&self.ready, true);
        }
        self.restarts
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1)
    }
}

/// Runs `body` until it returns after shutdown; a panic restarts it after [`restart_delay`] on
/// `Clock`. The body watches `Shutdown` itself, so a task inside COMMIT is never abandoned.
pub fn supervise<F, Fut>(
    s: &AppState,
    sd: Shutdown,
    name: &'static str,
    mut body: F,
) -> JoinHandle<()>
where
    F: FnMut(Health) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let clock = s.clock.clone();
    let health = Health::new(s.ready.clone());
    tokio::spawn(async move {
        loop {
            let run = tokio::spawn(body(health.clone()));
            let restarts = match run.await {
                Ok(()) if sd.is_set() => return,
                Ok(()) => {
                    eprintln!("toolaah-core-bin: {name}: worker returned before shutdown");
                    health.panicked()
                }
                Err(e) if e.is_panic() => {
                    eprintln!("toolaah-core-bin: {name}: worker panicked; restarting");
                    health.panicked()
                }
                Err(_) => return,
            };
            if !pause(&*clock, &sd, restart_delay(restarts)).await {
                return;
            }
        }
    })
}

/// Sleeps `d` on `clock`; `false` if shutdown came first.
pub(crate) async fn pause(clock: &dyn Clock, sd: &Shutdown, d: Duration) -> bool {
    let now = clock.monotonic();
    let until = now.checked_add(d).unwrap_or(now);
    tokio::select! {
        () = clock.sleep_until(until) => !sd.is_set(),
        () = sd.wait() => false,
    }
}

/// A worker with nothing to run on this base: logs `why` once and waits for shutdown.
pub(crate) fn idle(sd: Shutdown, name: &'static str, why: &'static str) -> JoinHandle<()> {
    tokio::spawn(async move {
        eprintln!("toolaah-core-bin: {name}: {why}");
        sd.wait().await;
    })
}

/// Delivers one row's payload through the port its kind names.
pub trait Deliver: Send + Sync {
    /// Delivers `payload` of outbox `kind`; `Err` makes the row back off.
    fn deliver<'a>(&'a self, kind: &'a str, payload: &'a str) -> BoxFut<'a, ()>;
}

/// [`Deliver`] over the `AppState` port slots.
///
/// `sheet_mirror` goes to `Sheet::mirror`. `reminder` becomes one group `wa_reply` row to the LKS
/// Bullion group, through `Settings` (`fr60_bullion_jid`), `Outbox` and the `Db` given to
/// [`PortDelivery::with_db`]; it is `Err` when any of them is missing. `render`, `vault_deliver` and
/// `digest` have no payload contract on this base (evidence/U2.02/defects.md), so they fail and back
/// off.
pub struct PortDelivery {
    ports: Arc<Ports>,
    db: Option<Arc<dyn Db>>,
}

/// Settings key of the LKS Bullion group jid (as `wire/wa_flow.rs` `BULLION_JID_KEY`).
const BULLION_JID_KEY: &str = "fr60_bullion_jid";

/// A `reminder` payload (`toolaah_outbox::scheduler` `payload`); other keys are ignored.
#[derive(Deserialize)]
struct Reminder {
    trade_id: u64,
    trade_ref: String,
    waited_min: u64,
}

impl PortDelivery {
    /// Delivery over `ports` with no `Db`: `reminder` rows fail.
    pub fn new(ports: Arc<Ports>) -> PortDelivery {
        PortDelivery { ports, db: None }
    }

    /// Delivery over `ports`, staging `reminder` messages in txns on `db`.
    pub fn with_db(ports: Arc<Ports>, db: Arc<dyn Db>) -> PortDelivery {
        PortDelivery {
            ports,
            db: Some(db),
        }
    }

    /// Parses the payload, reads the group jid, then stages one `wa_reply` row in one txn.
    async fn reminder(&self, payload: &str) -> Result<(), Error> {
        let r = parse_reminder(payload)?;
        let jid = self.bullion_jid()?;
        let (Some(outbox), Some(db)) = (&self.ports.outbox, &self.db) else {
            return Err(Error::new(
                ErrorCode::Internal,
                "reminder: the Outbox port or the Db is not wired",
            ));
        };
        let text = format!(
            "Premium pending for {}: waiting {} min.",
            r.trade_ref.trim(),
            r.waited_min
        );
        let reply = serde_json::json!({"chat_jid": jid, "reply_to": null, "text": text});
        let mut tx = db.tx().await?;
        outbox
            .enqueue(&mut tx, OutboxKind::WaReply, reply.to_string())
            .await?;
        tx.commit().await
    }

    /// The `fr60_bullion_jid` value: a non-blank JSON string, quotes stripped and trimmed.
    fn bullion_jid(&self) -> Result<String, Error> {
        let Some(settings) = &self.ports.settings else {
            return Err(Error::new(
                ErrorCode::Internal,
                "reminder: the Settings port is not wired",
            ));
        };
        let text = settings.get(BULLION_JID_KEY)?.value;
        text.trim()
            .strip_prefix('"')
            .and_then(|t| t.strip_suffix('"'))
            .map(str::trim)
            .filter(|j| !j.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| {
                Error::new(
                    ErrorCode::Validation,
                    "reminder: fr60_bullion_jid is not a non-blank JSON string",
                )
            })
    }
}

/// A JSON object with `trade_id` >= 1, a non-blank `trade_ref` and `waited_min` >= 0.
fn parse_reminder(payload: &str) -> Result<Reminder, Error> {
    let bad = || {
        Error::new(
            ErrorCode::Validation,
            "reminder payload is not {trade_id >= 1, trade_ref, waited_min >= 0}",
        )
    };
    let value: serde_json::Value = serde_json::from_str(payload).map_err(|_| bad())?;
    if !value.is_object() {
        return Err(bad());
    }
    let r: Reminder = serde_json::from_value(value).map_err(|_| bad())?;
    if r.trade_id == 0 || r.trade_ref.trim().is_empty() {
        return Err(bad());
    }
    Ok(r)
}

impl Deliver for PortDelivery {
    fn deliver<'a>(&'a self, kind: &'a str, payload: &'a str) -> BoxFut<'a, ()> {
        Box::pin(async move {
            match (kind, &self.ports.sheet) {
                ("sheet_mirror", Some(sheet)) => sheet.mirror(payload.to_owned()).await,
                ("sheet_mirror", None) => Err(Error::new(
                    ErrorCode::Internal,
                    "sheet_mirror: the Sheet port is not wired",
                )),
                ("reminder", _) => self.reminder(payload).await,
                (other, _) => Err(Error::new(
                    ErrorCode::Internal,
                    format!("outbox kind {other}: no payload contract on this base"),
                )),
            }
        })
    }
}

/// Deterministic backoff jitter for `Queue::new`: a splitmix64 sequence from `seed`, no system time
/// or RNG.
pub struct SeqJitter {
    seed: u64,
    n: AtomicU64,
}

impl SeqJitter {
    /// A sequence starting at `seed`.
    pub fn new(seed: u64) -> SeqJitter {
        SeqJitter {
            seed,
            n: AtomicU64::new(0),
        }
    }
}

impl Jitter for SeqJitter {
    fn sample(&self, max: Duration) -> Duration {
        let i = self.n.fetch_add(1, Ordering::Relaxed);
        let mut z = self
            .seed
            .wrapping_add(i.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let micros = u64::try_from(max.as_micros()).unwrap_or(u64::MAX);
        match micros.checked_add(1) {
            Some(span) => Duration::from_micros(z % span),
            None => Duration::from_micros(z),
        }
    }
}

/// A worker whose kind-scoped store was refused: under [`supervise`] its body logs `e` and returns,
/// so the worker counts as unhealthy for `/readyz` and retries on the restart backoff.
#[cfg(feature = "postgres")]
pub(crate) fn refused(s: &AppState, sd: Shutdown, name: &'static str, e: Error) -> JoinHandle<()> {
    let e = Arc::new(e);
    supervise(s, sd, name, move |_| {
        let e = e.clone();
        async move { eprintln!("toolaah-core-bin: {name}: kind-scoped outbox store refused: {e}") }
    })
}

/// The registered worker: [`spawn_with`] on a queue over the kind-scoped `PgOutboxStore` for
/// [`KINDS`] on the `PgDb::outbox()` pool; idles when the state has no `PgDb`.
pub fn spawn(s: &AppState, sd: Shutdown) -> JoinHandle<()> {
    #[cfg(feature = "postgres")]
    if let Some(pg) = &s.pg {
        let store = match toolaah_outbox::pg::PgOutboxStore::for_kinds(pg.outbox().clone(), &KINDS)
        {
            Ok(store) => store,
            Err(e) => return refused(s, sd, "outbox", e),
        };
        let queue = Queue::new(
            Arc::new(store),
            s.clock.clone(),
            Arc::new(SeqJitter::new(0)),
        );
        let deliver = Arc::new(PortDelivery::with_db(s.ports.clone(), s.db.clone()));
        let sheet_off = s
            .ports
            .settings
            .as_deref()
            .is_some_and(|st| crate::features_disabled::disabled(st, SHEET));
        let retire = sheet_off.then(|| {
            Arc::new(Retire {
                pool: pg.outbox().clone(),
                done: AtomicBool::new(false),
            }) as Arc<dyn BeforeClaim>
        });
        return spawn_loop(s, sd, Arc::new(queue), deliver, retire);
    }
    #[cfg(not(feature = "postgres"))]
    let _ = s;
    idle(
        sd,
        "outbox",
        "no PgDb handle (MockDb connector); no Postgres outbox store to claim from",
    )
}

/// The startup retire of `invoice_sheet_mirror` rows (module doc): one transaction on the outbox
/// pool, after `SET LOCAL lock_timeout = '1s'`.
pub const RETIRE_SQL: &str = "UPDATE outbox SET state = 'RETIRED', claim_until = NULL \
     WHERE kind = 'invoice_sheet_mirror' AND state IN ('NEW', 'CLAIMED')";

/// `lock_timeout` of the retire transaction.
#[cfg(feature = "postgres")]
const RETIRE_LOCK_TIMEOUT: &str = "SET LOCAL lock_timeout = '1s'";

/// The retire step on the outbox pool; `done` once it has committed, then a no-op.
#[cfg(feature = "postgres")]
struct Retire {
    pool: sqlx::PgPool,
    done: AtomicBool,
}

#[cfg(feature = "postgres")]
impl Retire {
    async fn retire(&self) -> Result<u64, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(RETIRE_LOCK_TIMEOUT).execute(&mut *tx).await?;
        let n = sqlx::query(RETIRE_SQL)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
        Ok(n)
    }
}

#[cfg(feature = "postgres")]
impl BeforeClaim for Retire {
    fn run(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            if self.done.load(Ordering::Relaxed) {
                return;
            }
            match self.retire().await {
                Ok(n) => {
                    self.done.store(true, Ordering::Relaxed);
                    eprintln!(
                        "toolaah-core-bin: outbox: Sheet disabled; retired {n} open invoice_sheet_mirror rows"
                    );
                }
                Err(e) => eprintln!(
                    "toolaah-core-bin: outbox: retiring open invoice_sheet_mirror rows failed: {e}; retrying next pass"
                ),
            }
        })
    }
}

/// The outbox loop on `queue`, delivering through `deliver`, under [`supervise`].
pub fn spawn_with(
    s: &AppState,
    sd: Shutdown,
    queue: Arc<Queue>,
    deliver: Arc<dyn Deliver>,
) -> JoinHandle<()> {
    spawn_loop(s, sd, queue, deliver, None)
}

/// [`spawn_with`] running `before` at the start of each pass.
fn spawn_loop(
    s: &AppState,
    sd: Shutdown,
    queue: Arc<Queue>,
    deliver: Arc<dyn Deliver>,
    before: Option<Arc<dyn BeforeClaim>>,
) -> JoinHandle<()> {
    let clock = s.clock.clone();
    let stop = sd.clone();
    supervise(s, sd, "outbox", move |health| {
        let (queue, deliver, sd, clock, before) = (
            queue.clone(),
            deliver.clone(),
            stop.clone(),
            clock.clone(),
            before.clone(),
        );
        async move {
            let mut batch = Vec::with_capacity(BATCH);
            while !sd.is_set() {
                let got = tokio::select! {
                    r = next_batch_with(&queue, &*clock, &mut batch, before.as_deref()) => r,
                    () = sd.wait() => return,
                };
                match got {
                    Ok(()) => {
                        deliver_batch(&queue, &*deliver, &batch, &sd).await;
                        health.clean_tick();
                    }
                    Err(e) => {
                        eprintln!("toolaah-core-bin: outbox: claim failed: {e}");
                        if !pause(&*clock, &sd, ERROR_PAUSE).await {
                            return;
                        }
                    }
                }
            }
        }
    })
}

/// One pickup: claims up to 32 due rows into `batch` and delivers them; the rows handled.
pub async fn pass(
    queue: &Queue,
    deliver: &dyn Deliver,
    batch: &mut Vec<ClaimedRow>,
    sd: &Shutdown,
) -> Result<usize, Error> {
    queue.claim_batch(batch).await?;
    Ok(deliver_batch(queue, deliver, batch, sd).await)
}

/// Delivers claimed rows one by one: `complete` on success, `fail` on error, except
/// `fail_permanent` for a `sheet_mirror` row on the Sheet not-enabled error (module doc). Stops
/// early on shutdown; rows not reached go back to the queue when their lease ends.
pub async fn deliver_batch(
    queue: &Queue,
    deliver: &dyn Deliver,
    batch: &[ClaimedRow],
    sd: &Shutdown,
) -> usize {
    let mut handled = 0;
    for row in batch {
        if sd.is_set() {
            break;
        }
        if !KINDS.contains(&row.kind) {
            eprintln!(
                "toolaah-core-bin: outbox: row {} kind {} is not delivered here; left to its lease",
                row.id.get(),
                row.kind
            );
            continue;
        }
        let done = match deliver.deliver(row.kind, &row.payload).await {
            Ok(()) => queue.complete(row.id).await,
            Err(e) if row.kind == "sheet_mirror" && is_not_enabled(&e, SHEET) => {
                eprintln!(
                    "toolaah-core-bin: outbox: row {} (sheet_mirror) not enabled: {e}; DEAD, not retried",
                    row.id.get()
                );
                queue.fail_permanent(row.id).await
            }
            Err(e) => {
                eprintln!(
                    "toolaah-core-bin: outbox: row {} ({}) failed: {e}",
                    row.id.get(),
                    row.kind
                );
                queue.fail(row.id).await
            }
        };
        if let Err(e) = done {
            eprintln!(
                "toolaah-core-bin: outbox: row {} not finished: {e}",
                row.id.get()
            );
        }
        handled += 1;
    }
    handled
}
