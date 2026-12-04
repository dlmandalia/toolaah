#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]
// The port fixes `Error` (04-lld/00-error-codes §1, >= 256 bytes), as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U2.30 M18 `cut_fence`: the handover / extra-short side of the qty-cut race
//! (FR-126; 03-hld-delta-v027 line 71; 05-delta-v027-layout §2).
//!
//! [`cut_fence`] takes `trade FOR SHARE`, then locks the trade's `allocation`
//! rows `FOR UPDATE ORDER BY id` (05-delta-v027-txn §1 order), and rechecks
//! `trade.version`, `delivered_peti` and the state of every row the caller
//! read earlier. Any difference is `RELEASED_LOCKED` (2005): a cut committed
//! in between. A cut still running holds `trade FOR UPDATE`, so the share
//! lock waits for it; there is no "in flight" flag.
//!
//! Handover and extra-short never write the trade row: `delivered_peti` /
//! `delivered_qty` come from `trade_delivery_v`. [`FenceStore`] has no write
//! method, so the fence cannot write it either. A future writer of `trade`
//! in this path must take `FOR NO KEY UPDATE` from the start, never upgrade
//! from SHARE (layout §2), or two fenced writers deadlock.
//!
//! This is not a port or service method (no change to `contracts/ports`).
//! U1.40 handover and U1.41 extra-short call it at the start of their
//! transaction and do their writes under the locks it took. Its Postgres
//! store is integrator work and must use [`TRADE_SHARE_SQL`] and
//! [`ALLOC_LOCK_RECHECK_SQL`].

use std::future::Future;

use toolaah_ports::{Error, ErrorCode, Tx};
use toolaah_types::{AllocationId, Qty, TradeId, Version};

/// `allocation.state` (sql/0003). Local because this crate does not depend on `toolaah-trade`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllocState {
    /// `PREVIEW`.
    Preview,
    /// `COMMITTED`.
    Committed,
    /// `BILLED`.
    Billed,
    /// `RELEASED`: delivered.
    Released,
    /// `RECEIVED`: delivered.
    Received,
    /// `REVERSED`: dead.
    Reversed,
}

/// An allocation row's id and state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FenceRow {
    /// `allocation.id`.
    pub id: AllocationId,
    /// `allocation.state`.
    pub state: AllocState,
}

/// What [`FenceStore::lock_allocations_recheck`] reads under the locks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FenceSnapshot {
    /// `trade.version`.
    pub version: Version,
    /// `trade_delivery_v.delivered_peti`.
    pub delivered_peti: i64,
    /// `trade_delivery_v.delivered_qty`.
    pub delivered_qty: Qty,
    /// Every allocation row of the trade, ascending `id`.
    pub rows: Vec<FenceRow>,
}

/// What the caller read before its transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FenceExpect<'a> {
    /// `trade.version` as read.
    pub version: Version,
    /// `delivered_peti` as read.
    pub delivered_peti: i64,
    /// The rows the caller is about to change, as read.
    pub rows: &'a [FenceRow],
}

/// Share-locks the trade row; no row means the trade is missing (`NOT_FOUND`).
pub const TRADE_SHARE_SQL: &str = "SELECT id FROM trade WHERE id = $1 FOR SHARE";

/// Locks the trade's allocation rows `ORDER BY id` and reads, in the same
/// statement, `trade.version`, the delivered columns of `trade_delivery_v`
/// and every row's state. One result row per allocation; a trade without
/// allocations gives one row with NULL allocation columns.
pub const ALLOC_LOCK_RECHECK_SQL: &str = "\
WITH locked AS (
    SELECT al.id, al.state
    FROM allocation al
    WHERE al.trade_id = $1
    ORDER BY al.id
    FOR UPDATE OF al
)
SELECT t.version, v.delivered_peti, v.delivered_qty, l.id, l.state
FROM trade t
JOIN trade_delivery_v v ON v.trade_id = t.id
LEFT JOIN locked l ON true
WHERE t.id = $1
ORDER BY l.id";

/// Storage for [`cut_fence`], in the caller's txn. Locks and reads only.
pub trait FenceStore: Send + Sync {
    /// [`TRADE_SHARE_SQL`]. A missing trade is `NOT_FOUND`.
    fn lock_trade_share(
        &self,
        tx: &mut Box<dyn Tx>,
        trade: TradeId,
    ) -> impl Future<Output = Result<(), Error>> + Send;

    /// [`ALLOC_LOCK_RECHECK_SQL`].
    fn lock_allocations_recheck(
        &self,
        tx: &mut Box<dyn Tx>,
        trade: TradeId,
    ) -> impl Future<Output = Result<FenceSnapshot, Error>> + Send;
}

/// Takes the fence locks in order and rechecks `expect`. Returns the snapshot
/// for the caller's writes, or `RELEASED_LOCKED` if a cut moved anything.
/// Store errors are returned as they are.
pub async fn cut_fence<S: FenceStore>(
    store: &S,
    tx: &mut Box<dyn Tx>,
    trade: TradeId,
    expect: &FenceExpect<'_>,
) -> Result<FenceSnapshot, Error> {
    store.lock_trade_share(&mut *tx, trade).await?;
    let snap = store.lock_allocations_recheck(tx, trade).await?;
    if snap.version != expect.version {
        return Err(locked(format!(
            "trade version {} is now {}",
            expect.version.get(),
            snap.version.get()
        )));
    }
    if snap.delivered_peti != expect.delivered_peti {
        return Err(locked(format!(
            "delivered_peti {} is now {}",
            expect.delivered_peti, snap.delivered_peti
        )));
    }
    for want in expect.rows {
        match snap.rows.iter().find(|r| r.id == want.id) {
            Some(row) if row.state == want.state => {}
            Some(row) => {
                return Err(locked(format!(
                    "allocation {} is now {:?}, was {:?}",
                    want.id.get(),
                    row.state,
                    want.state
                )));
            }
            None => {
                return Err(locked(format!("allocation {} is gone", want.id.get())));
            }
        }
    }
    Ok(snap)
}

fn locked(detail: String) -> Error {
    Error::new(ErrorCode::ReleasedLocked, format!("cut_fence: {detail}"))
}
