//! ORDER: 30
//! Worker `reallot`: runs M12 `AllocService::reallot` for `reallot` outbox rows, coalesced per trade
//! (04-lld/02-w2-core-bin §2 `reallot`, §4 "re-allot after COMMIT"; m9).
//!
//! - **Trigger.** `outbox::next_batch` (the M21 claim, its wake and the earliest `due_at`, rechecked
//!   at least every `holding::RECHECK`) on a queue that claims only `reallot` rows.
//! - **DB class.** writes, inside M12's `reallot`; the claim itself is M21's.
//! - **Concurrency.** 1, under the `AppState.cpu.solver` permit. Acquire waits at most
//!   [`SOLVER_WAIT`] on `Clock`; on timeout the trade's rows go back with `Queue::fail` (retry after
//!   the M21 backoff), so the worker never waits in an unbounded queue.
//! - **Contract.** Latest version wins: per trade only the highest `version` in the batch is passed
//!   to `reallot(trade_id, version)`, once; on `Ok` every coalesced row is `complete`d and
//!   `SseHub::publish` runs once for the trade. `reallot_state = DONE` is written by M12, not here.
//! - **Lock order.** N1 (contracts/sql/0020_outbox_holding_lock.sql; contracts/sql/lock_order.txt):
//!   the claim commits before `reallot` runs, so no outbox row lock is held while M12 locks `trade`
//!   and the other tables listed before `outbox`.
//!
//! The registered [`spawn`] (U2.00q) runs [`spawn_with`] on a queue over the CR-070 kind-scoped
//! `PgOutboxStore::for_kinds(PgDb::outbox(), ["reallot"])`, with the `AllocService` slot that
//! `wire/stock_alloc.rs` sets; it idles until shutdown when the state has no `PgDb` (`MockDb` test
//! connectors). A refused kind set is a worker error, never an unscoped store.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use tokio::task::JoinHandle;
use toolaah_outbox::queue::{BATCH, ClaimedRow, Queue};
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::{OutboxId, TradeId, Version};

use super::outbox::{ERROR_PAUSE, idle, next_batch, pause, supervise};
use crate::state::{AppState, Shutdown, acquire};

/// Longest wait for the solver permit (04-lld/02-w2-core-bin §4 re-allot p99.9 3 s).
pub const SOLVER_WAIT: Duration = Duration::from_secs(3);
/// SSE event name for a finished re-allot.
pub const EVENT: &str = "reallot";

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

/// The reallot loop on `queue` (which claims only `reallot` rows), under `supervise`.
pub fn spawn_with(s: &AppState, sd: Shutdown, queue: Arc<Queue>) -> JoinHandle<()> {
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
                        handle(&s, &queue, &batch).await;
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
    handle(s, queue, batch).await;
    Ok(batch.len())
}

async fn handle(s: &AppState, queue: &Queue, batch: &[ClaimedRow]) {
    let (groups, bad) = coalesce(batch);
    for id in bad {
        eprintln!(
            "toolaah-core-bin: reallot: row {} has no trade_id/version",
            id.get()
        );
        finish(queue.fail(id).await, id);
    }
    for g in groups {
        let done = reallot(s, &g).await;
        for id in &g.rows {
            let r = match &done {
                Ok(()) => queue.complete(*id).await,
                Err(_) => queue.fail(*id).await,
            };
            finish(r, *id);
        }
        match done {
            Ok(()) => {
                let t = g.trade_id.get();
                let data = format!(
                    "{{\"trade_id\":{t},\"reallot_state\":\"DONE\",\"version\":{}}}",
                    g.version.get()
                );
                s.publish(&t.to_string(), EVENT, &data);
            }
            Err(e) => eprintln!("toolaah-core-bin: reallot: trade {}: {e}", g.trade_id.get()),
        }
    }
}

/// `reallot(trade, version)` under the solver permit.
async fn reallot(s: &AppState, g: &Coalesced) -> Result<(), Error> {
    let Some(alloc) = &s.ports.alloc_service else {
        return Err(Error::new(
            ErrorCode::Internal,
            "the AllocService port is not wired",
        ));
    };
    let _permit = acquire(&s.cpu.solver, &*s.clock, SOLVER_WAIT).await?;
    alloc.reallot(g.trade_id, g.version).await
}

fn finish(r: Result<(), Error>, id: OutboxId) {
    if let Err(e) = r {
        eprintln!(
            "toolaah-core-bin: reallot: row {} not finished: {e}",
            id.get()
        );
    }
}
