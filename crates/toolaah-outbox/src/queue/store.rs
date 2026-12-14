//! Store seam for `Queue`: the row operations on `outbox` the M21 rules need
//! (contracts/sql/0012_outbox.sql). The Postgres impl belongs to the wave integrator.

use std::time::Duration;

use async_trait::async_trait;
use toolaah_clock::UtcTime;
use toolaah_ports::{Error, Tx};
use toolaah_types::OutboxId;

/// `outbox.state` (contracts/sql/0012_outbox.sql).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    /// `NEW`: waiting for `due_at`.
    New,
    /// `CLAIMED`: held by a worker until `claim_until`.
    Claimed,
    /// `DONE`: delivered or cancelled; never claimed again.
    Done,
    /// `DEAD`: failed `MAX_ATTEMPTS` times; never claimed again.
    Dead,
}

/// One committed `outbox` row (contracts/sql/0012_outbox.sql).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// `id`.
    pub id: OutboxId,
    /// `kind`, one of the ten `outbox.kind` strings.
    pub kind: &'static str,
    /// `payload`, valid JSON.
    pub payload: String,
    /// `due_at`.
    pub due_at: UtcTime,
    /// `state`.
    pub state: RowState,
    /// `attempts`: failed deliveries so far.
    pub attempts: u32,
    /// `claim_until`; set only while `CLAIMED`.
    pub claim_until: Option<UtcTime>,
}

/// A row handed to a worker by a claim (04-lld/01-budgets-core M21).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimedRow {
    /// `id`; delivery is at-least-once, so consumers dedupe on it.
    pub id: OutboxId,
    /// `kind`.
    pub kind: &'static str,
    /// `payload`.
    pub payload: String,
    /// `attempts` before this delivery.
    pub attempts: u32,
}

/// Storage the M21 rules run on. "now" is the store's clock (DB `now()` once bound to Postgres).
/// Every `Err` leaves the stored rows unchanged.
#[async_trait]
pub trait OutboxStore: Send + Sync {
    /// Stages a `NEW` row with attempts 0 and `due_at = now + delay` in `tx`; it is visible to
    /// claims only once `tx` commits.
    async fn insert(
        &self,
        tx: &mut Box<dyn Tx>,
        kind: &'static str,
        payload: String,
        delay: Duration,
    ) -> Result<OutboxId, Error>;

    /// Appends up to `limit` claimable rows to `out`, oldest `due_at` first (ties by id), and marks
    /// them `CLAIMED` until `now + lease`. Claimable: `NEW` and due, or `CLAIMED` with an expired
    /// lease. Rows locked by another worker or txn are skipped (`FOR UPDATE SKIP LOCKED`).
    async fn claim(
        &self,
        limit: usize,
        lease: Duration,
        out: &mut Vec<ClaimedRow>,
    ) -> Result<(), Error>;

    /// Sets row `id` `DONE`; a `DONE`/`DEAD` row is left as is. `NOT_FOUND` if `id` is unknown.
    async fn complete(&self, id: OutboxId) -> Result<(), Error>;

    /// `complete` scoped to `kinds`: sets row `id` `DONE` (`claim_until` NULL) only when its kind
    /// is in `kinds` and it is `NEW`/`CLAIMED`; a `DONE`/`DEAD` row of such a kind is left as is.
    /// `NOT_FOUND` ("outbox row not found", as for an unknown id) if `id` is unknown or its kind is
    /// not in `kinds`; that row's `state`, `attempts`, `due_at` and `claim_until` are unchanged.
    async fn complete_kinds(&self, id: OutboxId, kinds: &[&'static str]) -> Result<(), Error>;

    /// Adds 1 to `attempts`, then asks `retry(attempts)`: `None` sets `DEAD`, `Some(d)` sets `NEW`
    /// with `due_at = now + d`. A `DONE`/`DEAD` row is left as is. `NOT_FOUND` if `id` is unknown.
    async fn fail(
        &self,
        id: OutboxId,
        retry: &(dyn Fn(u32) -> Option<Duration> + Sync),
    ) -> Result<(), Error>;

    /// Sets row `id` `DONE` when `tx` commits; a `DONE`/`DEAD` row is left as is. `NOT_FOUND` if
    /// `id` is unknown.
    async fn mark_done(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<(), Error>;

    /// Earliest `due_at` among `NEW` rows not yet due.
    async fn next_due(&self) -> Result<Option<UtcTime>, Error>;
}
