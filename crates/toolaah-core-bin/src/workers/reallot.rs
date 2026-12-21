//! ORDER: 30
//! Worker `reallot`: runs M12 `AllocService::reallot` for `reallot` outbox rows, coalesced per trade
//! (04-lld/02-w2-core-bin §2 `reallot`, §4 "re-allot after COMMIT"; m9).
//!
//! - **Trigger.** `outbox::next_batch` (the M21 claim, its wake and the earliest `due_at`, rechecked
//!   at least every `holding::RECHECK`) on a queue that claims only `reallot` rows. The rows come
//!   from the save txns (CR-185: `toolaah-trade` pg `Writer`, `wire/apply_deal.rs`), which never
//!   reach this queue, so the saves signal the process-wide [`REALLOT_WAKE`] after COMMIT and
//!   [`spawn_with`] forwards each signal to the queue's own wake until shutdown. `next_batch`
//!   enables that wake before each claim and `Notify` keeps one permit for a signal with no
//!   waiter, so a signal during a claim or a pass is not lost.
//! - **DB class.** writes, inside M12's `reallot`; the claim itself is M21's.
//! - **Concurrency.** 1, under the `AppState.cpu.solver` permit. Acquire waits at most
//!   [`SOLVER_WAIT`] on `Clock`; on timeout the trade's rows go back with `Queue::fail` (retry after
//!   the M21 backoff), so the worker never waits in an unbounded queue.
//! - **Contract.** Latest version wins: per trade only the highest `version` in the batch is passed
//!   to `reallot(trade_id, version)`, once; on `Ok` every coalesced row is `complete`d and
//!   `SseHub::publish` runs once for the trade. `reallot_state = DONE` is written by M12, not here.
//! - **Failure handling (CR-189, D-669).** [`retryable`] decides: a `VALIDATION` error (infeasible,
//!   narrow by lot, too many bars, a plan line for another trade) is final for this trigger, as the
//!   same snapshot gives the same answer, so every coalesced row is `complete`d once, one line is
//!   logged and no SSE event is published; the next save enqueues a new row. Any other error (no
//!   `AllocService`, the solver-permit timeout, `VERSION_STALE`, `DEADLINE`, `BAR_ALLOCATED`,
//!   `RELEASED_LOCKED`, DB and lock-timeout errors) goes back with `Queue::fail` for the M21
//!   backoff (`DEAD` at `MAX_ATTEMPTS`). A bad-payload row is `fail`ed.
//! - **Lock order.** N1 (contracts/sql/0020_outbox_holding_lock.sql; contracts/sql/lock_order.txt):
//!   the claim commits before `reallot` runs, so no outbox row lock is held while M12 locks `trade`
//!   and the other tables listed before `outbox`.
//!
//! - **Latency row (CR-179, D-659).** One `metric_latency` row per coalesced trade, `path`
//!   `reallot`, µs from `Clock::monotonic`: **t_commit** is the UI save's stamp for (trade_id,
//!   coalesced version), taken out of the process-wide `toolaah_metrics::metrics::STAMPS` book
//!   (`app.rs` `StampTrades` puts it there), else `None`; **t_pickup** when `next_batch` /
//!   `claim_batch` returned the batch; **t_solve0**, **t_solve1** and **t_alloc_commit** from M12
//!   (`toolaah_alloc::reallot::with_stamps` scoped around `AllocService::reallot`); **t_visible**
//!   right after `s.publish` returns. `outcome` is `ok` (Ok and a solve committed), `noop` (Ok from
//!   the version gate or the M12 FR-124 skip of a sale not due, no solve) or `error` (any Err, a
//!   final `VALIDATION` one, no `AllocService` and the solver-permit timeout included), which
//!   keeps the points reached and has no t_visible. A bad-payload row
//!   writes no row. Failure rule: the row is written through `app::write_latency` (a detached
//!   task) after the permit is dropped and the rows are completed or failed, so a metrics error or
//!   a slow insert never changes or holds up the pass.
//!
//! The registered [`spawn`] (U2.00q) runs [`spawn_with`] on a queue over the CR-070 kind-scoped
//! `PgOutboxStore::for_kinds(PgDb::outbox(), ["reallot"])`, with the `AllocService` slot that
//! `wire/stock_alloc.rs` sets; it idles until shutdown when the state has no `PgDb` (`MockDb` test
//! connectors). A refused kind set is a worker error, never an unscoped store.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use serde::Deserialize;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use toolaah_alloc::reallot::{ReallotStamps, with_stamps};
use toolaah_clock::Mono;
use toolaah_metrics::metrics::{STAMPS, mono_micros};
use toolaah_outbox::queue::{BATCH, ClaimedRow, Queue};
use toolaah_ports::{Error, ErrorCode, LatencyRow};
use toolaah_types::{OutboxId, TradeId, Version};

use super::outbox::{ERROR_PAUSE, idle, next_batch, pause, supervise};
use crate::app::write_latency;
use crate::state::{AppState, Shutdown, acquire};

/// Longest wait for the solver permit (04-lld/02-w2-core-bin §4 re-allot p99.9 3 s).
pub const SOLVER_WAIT: Duration = Duration::from_secs(3);
/// SSE event name for a finished re-allot.
pub const EVENT: &str = "reallot";

/// The process-wide re-allot wake (CR-185): a save signals it after COMMIT (`app.rs`
/// `StampTrades`, `wire/apply_deal.rs` `PetiDeal`) and [`spawn_with`] forwards it to its queue's
/// own wake until shutdown.
pub static REALLOT_WAKE: LazyLock<Arc<Notify>> = LazyLock::new(|| Arc::new(Notify::new()));

#[derive(Deserialize)]
struct Payload {
    trade_id: i64,
    version: i32,
}

/// One trade's rows in a batch and the highest version among them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coalesced {
    /// The trade.
    pub trade_id: TradeId,
    /// Highest version in the batch.
    pub version: Version,
    /// Every row for the trade.
    pub rows: Vec<OutboxId>,
}

/// Groups `reallot` rows by trade, keeping the highest version; also the rows whose payload is not
/// `{"trade_id": .., "version": ..}`. Rows of other kinds are skipped.
pub fn coalesce(rows: &[ClaimedRow]) -> (Vec<Coalesced>, Vec<OutboxId>) {
    let mut by_trade: BTreeMap<i64, Coalesced> = BTreeMap::new();
    let mut bad = Vec::new();
    for row in rows.iter().filter(|r| r.kind == "reallot") {
        let Ok(p) = serde_json::from_str::<Payload>(&row.payload) else {
            bad.push(row.id);
            continue;
        };
        let entry = by_trade.entry(p.trade_id).or_insert_with(|| Coalesced {
            trade_id: TradeId::new(p.trade_id),
            version: Version::new(p.version),
            rows: Vec::new(),
        });
        if p.version > entry.version.get() {
            entry.version = Version::new(p.version);
        }
        entry.rows.push(row.id);
    }
    (by_trade.into_values().collect(), bad)
}

/// Kinds this worker claims (04-lld/02-w2-core-bin §2 `reallot`).
pub const KINDS: [&str; 1] = ["reallot"];

/// The registered worker: [`spawn_with`] on a queue over the kind-scoped `PgOutboxStore` for
/// [`KINDS`] on the `PgDb::outbox()` pool; idles when the state has no `PgDb`.
pub fn spawn(s: &AppState, sd: Shutdown) -> JoinHandle<()> {
    #[cfg(feature = "postgres")]
    if let Some(pg) = &s.pg {
        let store = match toolaah_outbox::pg::PgOutboxStore::for_kinds(pg.outbox().clone(), &KINDS)
        {
            Ok(store) => store,
            Err(e) => return super::outbox::refused(s, sd, "reallot", e),
        };
        let queue = Queue::new(
            Arc::new(store),
            s.clock.clone(),
            Arc::new(super::outbox::SeqJitter::new(0)),
        );
        return spawn_with(s, sd, Arc::new(queue));
    }
    #[cfg(not(feature = "postgres"))]
    let _ = s;
    idle(
        sd,
        "reallot",
        "no PgDb handle (MockDb connector); no Postgres outbox store to claim from",
    )
}

/// The reallot loop on `queue` (which claims only `reallot` rows), under `supervise`, plus a task
/// that forwards [`REALLOT_WAKE`] to `queue`'s wake until shutdown.
pub fn spawn_with(s: &AppState, sd: Shutdown, queue: Arc<Queue>) -> JoinHandle<()> {
    let (wake, until) = (queue.notifier(), sd.clone());
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = REALLOT_WAKE.notified() => wake.notify_one(),
                () = until.wait() => return,
            }
        }
    });
    let state = s.clone();
    let stop = sd.clone();
    supervise(s, sd, "reallot", move |health| {
        let (s, queue, sd) = (state.clone(), queue.clone(), stop.clone());
        async move {
            let mut batch = Vec::with_capacity(BATCH);
            while !sd.is_set() {
                let got = tokio::select! {
                    r = next_batch(&queue, &*s.clock, &mut batch) => r,
                    () = sd.wait() => return,
                };
                match got {
                    Ok(()) => {
                        let t_pickup = s.clock.monotonic();
                        handle(&s, &queue, &batch, t_pickup).await;
                        health.clean_tick();
                    }
                    Err(e) => {
                        eprintln!("toolaah-core-bin: reallot: claim failed: {e}");
                        if !pause(&*s.clock, &sd, ERROR_PAUSE).await {
                            return;
                        }
                    }
                }
            }
        }
    })
}

/// One pickup: claims due rows into `batch` and re-allots them; the rows claimed.
pub async fn pass(
    s: &AppState,
    queue: &Queue,
    batch: &mut Vec<ClaimedRow>,
) -> Result<usize, Error> {
    queue.claim_batch(batch).await?;
    let t_pickup = s.clock.monotonic();
    handle(s, queue, batch, t_pickup).await;
    Ok(batch.len())
}

async fn handle(s: &AppState, queue: &Queue, batch: &[ClaimedRow], t_pickup: Mono) {
    let (groups, bad) = coalesce(batch);
    for id in bad {
        eprintln!(
            "toolaah-core-bin: reallot: row {} has no trade_id/version",
            id.get()
        );
        finish(queue.fail(id).await, id);
    }
    for g in groups {
        let t_commit = STAMPS.take_commit(g.trade_id, g.version, s.clock.monotonic());
        let (done, m12) = reallot(s, &g).await;
        for id in &g.rows {
            let r = match &done {
                Err(e) if retryable(e) => queue.fail(*id).await,
                Ok(()) | Err(_) => queue.complete(*id).await,
            };
            finish(r, *id);
        }
        let t_visible = match &done {
            Ok(()) => {
                let t = g.trade_id.get();
                let data = format!(
                    "{{\"trade_id\":{t},\"reallot_state\":\"DONE\",\"version\":{}}}",
                    g.version.get()
                );
                s.publish(&t.to_string(), EVENT, &data);
                Some(s.clock.monotonic())
            }
            Err(e) => {
                let then = if retryable(e) {
                    "retry after the backoff"
                } else {
                    "final for this trigger"
                };
                eprintln!(
                    "toolaah-core-bin: reallot: trade {}: {e} ({then})",
                    g.trade_id.get()
                );
                None
            }
        };
        let outcome = match (&done, m12.t_alloc_commit) {
            (Ok(()), Some(_)) => "ok",
            (Ok(()), None) => "noop",
            (Err(_), _) => "error",
        };
        let mut row = LatencyRow::default();
        row.path = EVENT.to_owned();
        row.t_commit = t_commit.and_then(mono_micros);
        row.t_pickup = mono_micros(t_pickup);
        row.t_solve0 = m12.t_solve0.and_then(mono_micros);
        row.t_solve1 = m12.t_solve1.and_then(mono_micros);
        row.t_alloc_commit = m12.t_alloc_commit.and_then(mono_micros);
        row.t_visible = t_visible.and_then(mono_micros);
        row.outcome = outcome.to_owned();
        write_latency(s.ports.metrics.clone(), row);
    }
}

/// Whether a failed re-allot goes back for the M21 backoff: every error but `VALIDATION`, which
/// the same snapshot would give again (CR-189).
pub fn retryable(e: &Error) -> bool {
    e.code != ErrorCode::Validation
}

/// `reallot(trade, version)` under the solver permit, with the M12 stamps it reached; the permit
/// is dropped on return.
async fn reallot(s: &AppState, g: &Coalesced) -> (Result<(), Error>, ReallotStamps) {
    let Some(alloc) = &s.ports.alloc_service else {
        let e = Error::new(ErrorCode::Internal, "the AllocService port is not wired");
        return (Err(e), ReallotStamps::default());
    };
    let _permit = match acquire(&s.cpu.solver, &*s.clock, SOLVER_WAIT).await {
        Ok(permit) => permit,
        Err(e) => return (Err(e), ReallotStamps::default()),
    };
    with_stamps(alloc.reallot(g.trade_id, g.version)).await
}

fn finish(r: Result<(), Error>, id: OutboxId) {
    if let Err(e) = r {
        eprintln!(
            "toolaah-core-bin: reallot: row {} not finished: {e}",
            id.get()
        );
    }
}
