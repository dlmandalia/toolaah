//! Store seam for the `query_escalate` handoff: the outbox row and the `dest_jid` rows it reads
//! (04-lld/09-delta-v048-txn.md §5; 09-delta-v048-data.md §1). The Postgres impl belongs to the
//! wave integrator.

use async_trait::async_trait;
use toolaah_ports::{Error, Tx};
use toolaah_types::OutboxId;

use crate::query_escalate::{ClaimStamp, DestClass, QeRow, QeState};

/// One `dest_jid` row as the handoff reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestJidRow {
    /// `jid`.
    pub jid: String,
    /// `allowlist_version`.
    pub allowlist_version: i32,
}

/// Storage the handoff runs on. Every method works in the caller's txn; every `Err` leaves the
/// stored rows unchanged. Only rows of kind `query_escalate` are seen.
#[async_trait]
pub trait HandoffStore: Send + Sync {
    /// Unlocked read of row `id`.
    async fn read_row(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<Option<QeRow>, Error>;

    /// Row `id` `FOR UPDATE SKIP LOCKED`; `None` if there is none or another txn holds it.
    async fn lock_row_skip_locked(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
    ) -> Result<Option<QeRow>, Error>;

    /// `dest_jid` rows of `class` `FOR SHARE ORDER BY jid`.
    async fn dest_jids(
        &self,
        tx: &mut Box<dyn Tx>,
        class: DestClass,
    ) -> Result<Vec<DestJidRow>, Error>;

    /// Sets row `id` to `state`, and writes `stamp` when given, under T7 and the CLAIMED CHECK.
    async fn update_row(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
        state: QeState,
        stamp: Option<ClaimStamp>,
    ) -> Result<(), Error>;
}
