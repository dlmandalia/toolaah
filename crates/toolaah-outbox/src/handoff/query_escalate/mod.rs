//! U2.51 M21 `query_escalate` handoff (04-lld/09-delta-v048-txn.md §5 R2-1 and the F8 header;
//! 09-delta-v048-data.md §1 `outbox_qe_claimed_check`, §2 T7; 09-delta-v048-budgets.md §1 M21;
//! FR-150, FR-151). Taken over from U2.44; it neither mints nor uses `GatedRow`.
//!
//! `QeHandoff::handoff` moves one `NEW` row of kind `query_escalate` to `CLAIMED` in one txn: an
//! unlocked read, the row FOR UPDATE SKIP LOCKED with the NEW recheck, the `dipen_admin` rows of
//! `dest_jid` FOR SHARE by jid (outbox then the setting slot, F8), a class decided from those rows
//! only (the enqueued `dest_class` is not trusted), then exactly one UPDATE NEW -> CLAIMED that
//! stamps `dest_jid`, `allowlist_version` and `claim_until = now + 10 s`. On an empty or mismatched
//! destination a second UPDATE CLAIMED -> UNKNOWN follows in the same txn, so the row is never left
//! NEW after a commit. The banner is never touched, no event is appended and nothing is sent: the
//! send is the bridge's (CR-033). Storage goes through the `HandoffStore` seam, which `MemQeStore`
//! implements; the Postgres impl lives with the wave integrator.
//!
//! Open values decided here (U2.51 spec, Assumptions):
//! - Exactly one `dipen_admin` row is a destination; none is empty and two or more is a mismatch.
//! - On the empty or mismatch path the CLAIM update stamps `dest_jid` NULL and `allowlist_version`
//!   0 (no `dest_jid` row has version 0), which satisfies the CLAIMED CHECK without naming a JID.
//! - An unknown id is `NOT_FOUND`.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod mem;
mod store;

use std::sync::Arc;
use std::time::Duration;

use toolaah_clock::Clock;
use toolaah_ports::{Db, Error, ErrorCode};
use toolaah_types::OutboxId;

use crate::query_escalate::{ClaimStamp, DestClass, QeState};
pub use store::{DestJidRow, HandoffStore};

/// Lease of a claimed row: `claim_until = clock_timestamp() + 10 s` (txn §5).
pub const HANDOFF_LEASE: Duration = Duration::from_secs(10);

/// `allowlist_version` stamped when no single `dipen_admin` row exists.
const NO_ALLOWLIST_ROW: i32 = 0;

/// Result of one handoff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QeHandoffOutcome {
    /// `CLAIMED` and committed for the one `dipen_admin` JID.
    Claimed {
        /// The row.
        outbox_id: OutboxId,
        /// The classified destination.
        dest_jid: String,
        /// That `dest_jid` row's version.
        allowlist_version: i32,
        /// Lease left after the commit, in ms, saturating at 0.
        lease_ms_left: u64,
    },
    /// Empty or mismatched destination: CLAIMED then UNKNOWN in one committed txn.
    Unknown,
    /// The row is not `NEW` or another txn holds it; nothing written.
    Skipped,
}

/// The `query_escalate` handoff over a `HandoffStore`.
pub struct QeHandoff {
    db: Arc<dyn Db>,
    store: Arc<dyn HandoffStore>,
    clock: Arc<dyn Clock>,
}

impl QeHandoff {
    /// A handoff whose txns come from `db`, rows from `store` and times from `clock`.
    pub fn new(db: Arc<dyn Db>, store: Arc<dyn HandoffStore>, clock: Arc<dyn Clock>) -> QeHandoff {
        QeHandoff { db, store, clock }
    }

    /// Claims row `id` in one txn (txn §5 R2-1). Any `Err` writes nothing.
    pub async fn handoff(&self, id: OutboxId) -> Result<QeHandoffOutcome, Error> {
        let mut tx = self.db.tx().await?;
        if self.store.read_row(&mut tx, id).await?.is_none() {
            return Err(Error::new(ErrorCode::NotFound, "outbox row not found"));
        }
        let Some(row) = self.store.lock_row_skip_locked(&mut tx, id).await? else {
            return Ok(QeHandoffOutcome::Skipped);
        };
        if row.state != QeState::New {
            return Ok(QeHandoffOutcome::Skipped);
        }
        let mut admins = self.store.dest_jids(&mut tx, DestClass::DipenAdmin).await?;
        let dest = match (admins.pop(), admins.is_empty()) {
            (Some(one), true) => Some(one),
            _ => None,
        };

        let claim_until = self
            .clock
            .now_utc()
            .checked_add(HANDOFF_LEASE)
            .ok_or_else(|| Error::new(ErrorCode::Internal, "claim_until overflow"))?;
        let stamp = ClaimStamp {
            dest_jid: dest.as_ref().map(|d| d.jid.clone()),
            allowlist_version: dest
                .as_ref()
                .map_or(NO_ALLOWLIST_ROW, |d| d.allowlist_version),
            claim_until,
        };
        self.store
            .update_row(&mut tx, id, QeState::Claimed, Some(stamp))
            .await?;
        let Some(dest) = dest else {
            self.store
                .update_row(&mut tx, id, QeState::Unknown, None)
                .await?;
            tx.commit().await?;
            return Ok(QeHandoffOutcome::Unknown);
        };
        tx.commit().await?;

        let left_micros = claim_until
            .unix_micros()
            .saturating_sub(self.clock.now_utc().unix_micros());
        Ok(QeHandoffOutcome::Claimed {
            outbox_id: id,
            dest_jid: dest.jid,
            allowlist_version: dest.allowlist_version,
            lease_ms_left: u64::try_from(left_micros / 1_000).unwrap_or(0),
        })
    }
}
