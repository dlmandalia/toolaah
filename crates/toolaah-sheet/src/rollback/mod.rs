//! M27 rollback drill: make the sheet master again with 0 lost events (FR-107, ADR-003).
//!
//! Step order, each step only after the previous one succeeded:
//!
//! 1. list the core's events, then the `seq` values the sheet already shows;
//! 2. work out which core events the sheet is missing (matched on `seq` only);
//! 3. push the missing events in ascending `seq` order, in batches of at most
//!    [`BATCH_MAX`] (none when nothing is missing);
//! 4. list the sheet's `seq` values again and check every core `seq` is there;
//! 5. hand over: the sheet becomes the writable master.
//!
//! Hand-over is always the last seam call and happens only after step 4 passed.
//! Any failure returns `INTERNAL`, makes no further seam call and never hands
//! over, so there is one master at a time (ADR-003; 01-budgets-common §2).
//! Rows the sheet shows but the core does not hold are left alone.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::future::Future;

use toolaah_ports::{Error, ErrorCode, WriteCtx};

/// Most events per push call (04-lld/01-budgets-edge row M27: batches of at most 500 rows).
pub const BATCH_MAX: usize = 500;

/// One core event as the sheet shows it (FR-107; sql/0010 `event.seq`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RollbackEvent {
    /// The core's `event.seq`, the match key on both sides (sql/0010; FR-107).
    pub seq: i64,
    /// The sheet row for this event, cells in column order (FR-107).
    pub cells: Vec<String>,
}

/// Failure reported by a seam; never shown to callers, who get `INTERNAL` (M27 budget row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeamError {
    /// What failed, for logs only (M27 budget row).
    pub detail: String,
}

impl SeamError {
    /// Builds a seam error (M27 budget row).
    pub fn new(detail: impl Into<String>) -> SeamError {
        SeamError {
            detail: detail.into(),
        }
    }
}

/// Read access to the core's events (FR-107).
pub trait CoreEvents: Send + Sync {
    /// Every event the core holds that the sheet should show, mirrored or not (FR-107).
    fn events(
        &self,
        ctx: &WriteCtx,
    ) -> impl Future<Output = Result<Vec<RollbackEvent>, SeamError>> + Send;
}

/// Access to the sheet that becomes master again (FR-107, ADR-003).
pub trait SheetMaster: Send + Sync {
    /// The `seq` values the sheet already shows (FR-107).
    fn seqs(&self, ctx: &WriteCtx) -> impl Future<Output = Result<Vec<i64>, SeamError>> + Send;
    /// Upserts one batch of at most [`BATCH_MAX`] events keyed by `seq` (FR-107; M27 budget row).
    fn push(
        &self,
        ctx: &WriteCtx,
        batch: &[RollbackEvent],
    ) -> impl Future<Output = Result<(), SeamError>> + Send;
    /// Makes the sheet the writable master again, for bots and people (ADR-003; FR-107).
    fn hand_over(&self, ctx: &WriteCtx) -> impl Future<Output = Result<(), SeamError>> + Send;
}

/// The M27 `Sheet::rollback` operation over its two seams (FR-107, ADR-003).
pub struct Rollback<C, S> {
    core: C,
    sheet: S,
}

impl<C: CoreEvents, S: SheetMaster> Rollback<C, S> {
    /// Builds the operation (FR-107).
    pub fn new(core: C, sheet: S) -> Rollback<C, S> {
        Rollback { core, sheet }
    }

    /// Rolls back to the sheet as master (03-hld-modules §2 M27; FR-107, ADR-003).
    ///
    /// Follows the module's step order; hand-over is the last call. Every `Err` is
    /// `INTERNAL` and leaves the sheet read-only (01-budgets-common §2).
    pub async fn rollback(&self, ctx: &WriteCtx) -> Result<(), Error> {
        let mut events = self
            .core
            .events(ctx)
            .await
            .map_err(|_| internal("core event list failed"))?;
        let shown: BTreeSet<i64> = self
            .sheet
            .seqs(ctx)
            .await
            .map_err(|_| internal("sheet seq list failed"))?
            .into_iter()
            .collect();

        events.sort_by_key(|e| e.seq);
        events.dedup_by_key(|e| e.seq);
        let wanted: Vec<i64> = events.iter().map(|e| e.seq).collect();
        events.retain(|e| !shown.contains(&e.seq));
        for batch in events.chunks(BATCH_MAX) {
            self.sheet
                .push(ctx, batch)
                .await
                .map_err(|_| internal("sheet push failed"))?;
        }

        let shown: BTreeSet<i64> = self
            .sheet
            .seqs(ctx)
            .await
            .map_err(|_| internal("sheet seq recheck failed"))?
            .into_iter()
            .collect();
        let mut missing = wanted.iter().filter(|s| !shown.contains(s));
        if let Some(lowest) = missing.next() {
            let count = missing.count().saturating_add(1);
            return Err(internal(format!(
                "events still missing on sheet: {count} event(s), lowest seq {lowest}"
            )));
        }

        self.sheet
            .hand_over(ctx)
            .await
            .map_err(|_| internal("sheet hand-over failed"))
    }
}

fn internal(detail: impl Into<Cow<'static, str>>) -> Error {
    Error::new(ErrorCode::Internal, detail)
}
