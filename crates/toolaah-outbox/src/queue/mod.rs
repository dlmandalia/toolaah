//! U1.46 M21 outbox queue (03-hld-modules §2 M21; contracts/sql/0012_outbox.sql;
//! 04-lld/00-contracts-db-ledger §3 step 5, §4; 04-lld/01-budgets-core M21; 02-prd FR-11).
//!
//! `Queue` implements the `Outbox` port: `enqueue` stages a `NEW` row in the caller's txn and wakes
//! workers through an in-process `Notify`, which is only a hint; the `outbox` table is the truth.
//! It also stages the FR-11 holding row (due 45 s after the message arrived) and marks it `DONE` in
//! the save txn, claims batches of up to 32 due rows (`FOR UPDATE SKIP LOCKED LIMIT 32`), and
//! finishes rows: `DONE`, back to `NEW` after a backoff, or `DEAD` after 10 failures. Delivery is
//! at-least-once; consumers dedupe on the row id. Storage goes through the `OutboxStore` seam;
//! `MemStore` is its in-memory impl and the Postgres impl lives with the wave integrator. Worker
//! loops and routing by kind are core-bin's (U2.02).
//!
//! Open values decided here (U1.46 spec, Assumptions):
//! - Claim lease `CLAIM_LEASE` = 60 s: above the slowest delivery call (vault p99.9 30 s).
//! - Jitter is 0 to `JITTER_MAX_PCT` (10 %) of the backoff, added on top, never subtracted.
//! - Attempts count failures, so the tenth failed delivery makes the row `DEAD`.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod mem;
mod store;

use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::Notify;
use toolaah_clock::{Clock, Mono, UtcTime};
use toolaah_ports::{Error, ErrorCode, FieldErr, Outbox, OutboxKind, Tx};
use toolaah_types::OutboxId;

pub use mem::MemStore;
pub use store::{ClaimedRow, OutboxStore, Row, RowState};

/// Rows per claim, `LIMIT 32` (sql/0012; 04-lld/01-budgets-core M21).
pub const BATCH: usize = 32;
/// Time from message arrival to the holding reply (02-prd FR-11; sql/0012).
pub const HOLDING_BUDGET: Duration = Duration::from_secs(45);
/// Backoff after the first failure; doubles per failure (sql/0012).
pub const BACKOFF_BASE: Duration = Duration::from_secs(1);
/// Backoff ceiling before jitter (sql/0012).
pub const BACKOFF_CAP: Duration = Duration::from_secs(300);
/// Failures after which a row is `DEAD` (sql/0012; 04-lld/01-budgets-core M21 F14).
pub const MAX_ATTEMPTS: u32 = 10;
/// `lock_timeout` for the Postgres binding of the claim (sql/0012).
pub const LOCK_TIMEOUT: Duration = Duration::from_secs(1);
/// How long a claim holds a row before another worker may take it (U1.46 assumption 1).
pub const CLAIM_LEASE: Duration = Duration::from_secs(60);
/// Upper bound of the jitter added to a backoff, in percent of it (U1.46 assumption 2).
pub const JITTER_MAX_PCT: u32 = 10;

/// Source of backoff jitter; injected so no rule reads a global RNG.
pub trait Jitter: Send + Sync {
    /// A delay in `[0, max]`; `backoff` clamps anything above `max`.
    fn sample(&self, max: Duration) -> Duration;
}

/// Delay before retry number `attempts` (failures so far, from 1):
/// `min(BACKOFF_BASE * 2^(attempts-1), BACKOFF_CAP)` plus jitter up to `JITTER_MAX_PCT` % of it.
pub fn backoff(attempts: u32, jitter: &dyn Jitter) -> Duration {
    let base = 1u32
        .checked_shl(attempts.saturating_sub(1))
        .map_or(BACKOFF_CAP, |factor| BACKOFF_BASE.saturating_mul(factor))
        .min(BACKOFF_CAP);
    let max = base
        .saturating_mul(JITTER_MAX_PCT)
        .checked_div(100)
        .unwrap_or(Duration::ZERO);
    base.saturating_add(jitter.sample(max).min(max))
}

/// The `outbox.kind` string for `kind` (sql/0012 `outbox.kind`).
pub fn kind_str(kind: OutboxKind) -> Result<&'static str, Error> {
    Ok(match kind {
        OutboxKind::WaReply => "wa_reply",
        OutboxKind::WaReact => "wa_react",
        OutboxKind::WaFile => "wa_file",
        OutboxKind::Holding => "holding",
        OutboxKind::Render => "render",
        OutboxKind::Reallot => "reallot",
        OutboxKind::VaultDeliver => "vault_deliver",
        OutboxKind::SheetMirror => "sheet_mirror",
        OutboxKind::Digest => "digest",
        OutboxKind::Reminder => "reminder",
        _ => return Err(validation("kind", "unknown outbox kind")),
    })
}

fn validation(path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, rule);
    err.fields.push(FieldErr::new(path, rule));
    err
}

/// M21 outbox rules over an `OutboxStore`.
pub struct Queue {
    store: Arc<dyn OutboxStore>,
    clock: Arc<dyn Clock>,
    jitter: Arc<dyn Jitter>,
    wake: Arc<Notify>,
}

impl Queue {
    /// A queue on `store`; `clock` times the waits and `jitter` spreads the retries.
    pub fn new(
        store: Arc<dyn OutboxStore>,
        clock: Arc<dyn Clock>,
        jitter: Arc<dyn Jitter>,
    ) -> Queue {
        Queue {
            store,
            clock,
            jitter,
            wake: Arc::new(Notify::new()),
        }
    }

    /// The in-process wake `enqueue` signals (04-lld/00-contracts-db-ledger §4).
    pub fn notifier(&self) -> Arc<Notify> {
        Arc::clone(&self.wake)
    }

    /// Stages the FR-11 holding row in the save path's `tx`, due at
    /// `now + (HOLDING_BUDGET - elapsed)`, or now once `elapsed` is past the budget.
    pub async fn enqueue_holding(
        &self,
        tx: &mut Box<dyn Tx>,
        payload: String,
        elapsed: Duration,
    ) -> Result<OutboxId, Error> {
        self.stage(
            tx,
            OutboxKind::Holding,
            payload,
            HOLDING_BUDGET.saturating_sub(elapsed),
        )
        .await
    }

    /// Marks holding row `id` `DONE` in the save txn `tx`, so it is never claimed
    /// (04-lld/00-contracts-db-ledger §3 step 5). A `DONE`/`DEAD` row is left as is.
    pub async fn holding_done(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<(), Error> {
        self.store.mark_done(tx, id).await
    }

    /// Clears `batch` and refills it with up to `BATCH` claimed rows, keeping its capacity; returns
    /// the earliest `due_at` of the `NEW` rows not yet due, to `sleep_until`.
    pub async fn claim_batch(&self, batch: &mut Vec<ClaimedRow>) -> Result<Option<UtcTime>, Error> {
        batch.clear();
        batch.reserve(BATCH);
        self.store.claim(BATCH, CLAIM_LEASE, batch).await?;
        self.store.next_due().await
    }

    /// Waits until `claim_batch` yields rows, sleeping until the earliest due row or a wake. The
    /// wake is armed before each claim (F11), so one fired during the claim is not missed.
    pub async fn next_batch(&self, batch: &mut Vec<ClaimedRow>) -> Result<(), Error> {
        loop {
            let mut woken = pin!(self.wake.notified());
            woken.as_mut().enable();
            let next = self.claim_batch(batch).await?;
            if !batch.is_empty() {
                return Ok(());
            }
            match next {
                Some(due) => {
                    let sleep = self.clock.sleep_until(self.deadline(due)?);
                    tokio::select! {
                        () = woken => {}
                        () = sleep => {}
                    }
                }
                None => woken.await,
            }
        }
    }

    /// Sets row `id` `DONE` after delivery. A `DONE`/`DEAD` row is left as is.
    pub async fn complete(&self, id: OutboxId) -> Result<(), Error> {
        self.store.complete(id).await
    }

    /// `complete` for a row whose kind is in `kinds` only. Any other kind is `NOT_FOUND`, the same
    /// as an unknown id, and the row is left unchanged. A `DONE`/`DEAD` row is left as is.
    pub async fn complete_kinds(&self, id: OutboxId, kinds: &[&'static str]) -> Result<(), Error> {
        self.store.complete_kinds(id, kinds).await
    }

    /// Records a failed delivery: `DEAD` at `MAX_ATTEMPTS`, else `NEW` after `backoff`.
    /// A `DONE`/`DEAD` row is left as is.
    pub async fn fail(&self, id: OutboxId) -> Result<(), Error> {
        let jitter = &*self.jitter;
        let retry =
            move |attempts: u32| (attempts < MAX_ATTEMPTS).then(|| backoff(attempts, jitter));
        self.store.fail(id, &retry).await
    }

    async fn stage(
        &self,
        tx: &mut Box<dyn Tx>,
        kind: OutboxKind,
        payload: String,
        delay: Duration,
    ) -> Result<OutboxId, Error> {
        if serde_json::from_str::<serde_json::Value>(&payload).is_err() {
            return Err(validation("payload", "payload must be valid JSON"));
        }
        let id = self
            .store
            .insert(tx, kind_str(kind)?, payload, delay)
            .await?;
        self.wake.notify_one();
        Ok(id)
    }

    /// Monotonic deadline for wall time `due`.
    fn deadline(&self, due: UtcTime) -> Result<Mono, Error> {
        let micros = due
            .unix_micros()
            .saturating_sub(self.clock.now_utc().unix_micros());
        let wait = Duration::from_micros(u64::try_from(micros).unwrap_or(0));
        self.clock
            .monotonic()
            .checked_add(wait)
            .ok_or_else(|| Error::new(ErrorCode::Internal, "outbox wait deadline overflow"))
    }
}

#[async_trait]
impl Outbox for Queue {
    async fn enqueue(
        &self,
        tx: &mut Box<dyn Tx>,
        kind: OutboxKind,
        payload: String,
    ) -> Result<OutboxId, Error> {
        self.stage(tx, kind, payload, Duration::ZERO).await
    }
}
