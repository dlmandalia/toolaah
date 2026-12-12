#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]
// The port fixes `Error` (04-lld/00-error-codes §1, >= 256 bytes), as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U2.30 M09 `due_state` / `is_due` and `cut_qty` (FR-124, FR-126; 03-hld-delta-v027 SC-15).
//!
//! - [`due_state`] maps a trade's `promised_date` and the IST trade day to
//!   DUE / FUTURE / HOLD. An empty date is HOLD: the caller opens the B9 ask
//!   ([`DueState::needs_ask`]); this module does not.
//! - [`cut_qty`] lowers `trade.qty` (ADR-005 qty-down). Unallocated quantity
//!   goes first, then unreleased allocation rows, newest first, become
//!   `REVERSED` in one set-based UPDATE of at most [`MAX_CUT_ROWS`] rows. A
//!   cut below the delivered quantity is `RELEASED_LOCKED` (2005).
//!
//! Where the call sits: inside the caller's M38 confirm transaction, after
//! the caller has taken `trade FOR UPDATE` and done the F6 version check
//! (05-delta-v027-txn §2 steps 2-3, both U2.27's), at step 4. It opens and
//! commits no transaction and touches no ledger head, number, settlement or
//! note. Locks follow 05-delta-v027-txn §1: `trade` before `allocation`,
//! allocation rows `ORDER BY id`.
//!
//! Storage goes through [`CutStore`], which takes the caller's `Tx` and has
//! no operation on any other table. Its Postgres impl is `pg::PgCutStore`
//! (feature `postgres`): it locks with [`LOCK_ALLOCATIONS_SQL`] in the
//! caller's txn, then reads the snapshot through its pool with
//! [`SNAPSHOT_ALLOCATIONS_SQL`], after the locks and before this txn writes
//! `trade` or `allocation`, and reverses with [`REVERSE_ALLOCATIONS_TEXT_SQL`]
//! (the `Tx` port reads no rows and binds no array). Every refusal returns
//! before the first write call.

use std::future::Future;

use toolaah_ports::{Error, ErrorCode, IstDate, Tx};
use toolaah_types::{AllocationId, Qty, TradeId, Version};

/// Delivery-date state of a trade (SC-15 line 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DueState {
    /// The promised date is today or past: allot allowed.
    Due,
    /// The promised date is after today: hold until then.
    Future,
    /// No promised date: hold and ask (B9).
    Hold,
}

impl DueState {
    /// The wire value: `"DUE"`, `"FUTURE"` or `"HOLD"`.
    pub fn as_str(self) -> &'static str {
        match self {
            DueState::Due => "DUE",
            DueState::Future => "FUTURE",
            DueState::Hold => "HOLD",
        }
    }

    /// True only for [`DueState::Hold`]: the caller must open the B9 ask.
    pub fn needs_ask(self) -> bool {
        self == DueState::Hold
    }
}

/// `None` is HOLD, a date after `today_ist` is FUTURE, otherwise DUE
/// (inclusive: the delivery day itself is DUE). Pure: no clock, I/O or heap.
pub fn due_state(promised_date: Option<IstDate>, today_ist: IstDate) -> DueState {
    match promised_date {
        None => DueState::Hold,
        Some(d) if d > today_ist => DueState::Future,
        Some(_) => DueState::Due,
    }
}

/// `due_state(..) == DueState::Due`.
pub fn is_due(promised_date: Option<IstDate>, today_ist: IstDate) -> bool {
    due_state(promised_date, today_ist) == DueState::Due
}

/// Most allocation rows one cut may reverse (F3). More is refused, never looped.
pub const MAX_CUT_ROWS: usize = 32;

/// `allocation.state` (sql/0003).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllocState {
    /// `PREVIEW`: unreleased, reversible.
    Preview,
    /// `COMMITTED`: unreleased, reversible.
    Committed,
    /// `BILLED`: unreleased, reversible.
    Billed,
    /// `RELEASED`: delivered.
    Released,
    /// `RECEIVED`: delivered.
    Received,
    /// `REVERSED`: dead.
    Reversed,
}

impl AllocState {
    fn reversible(self) -> bool {
        matches!(
            self,
            AllocState::Preview | AllocState::Committed | AllocState::Billed
        )
    }
}

/// One `allocation` row of the trade with its `bar.weight`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocRow {
    /// `allocation.id`.
    pub id: AllocationId,
    /// `allocation.state`.
    pub state: AllocState,
    /// `bar.weight`, in the trade's booked unit at 1e-4.
    pub weight: Qty,
}

/// What [`CutStore::lock_allocations`] reads under the allocation locks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutSnapshot {
    /// `trade.qty`.
    pub qty: Qty,
    /// `trade.version`.
    pub version: Version,
    /// `trade_delivery_v.delivered_qty`.
    pub delivered_qty: Qty,
    /// `trade_delivery_v.delivered_peti`.
    pub delivered_peti: i64,
    /// Every allocation row of the trade, ascending `id`.
    pub rows: Vec<AllocRow>,
}

/// Locks the trade's allocation rows `ORDER BY id` and reads them with
/// `trade.qty`, `trade.version` and the delivered columns of
/// `trade_delivery_v`, in one statement. One result row per allocation; a
/// trade without allocations gives one row with NULL allocation columns, and
/// no row means the trade is missing (`NOT_FOUND`). The caller already holds
/// `trade FOR UPDATE`, so the view reads a settled trade.
pub const LOCK_ALLOCATIONS_SQL: &str = "\
WITH locked AS (
    SELECT al.id, al.state, b.weight
    FROM allocation al
    JOIN bar b ON b.id = al.bar_id
    WHERE al.trade_id = $1
    ORDER BY al.id
    FOR UPDATE OF al
)
SELECT t.qty, t.version, v.delivered_qty, v.delivered_peti, l.id, l.state, l.weight
FROM trade t
JOIN trade_delivery_v v ON v.trade_id = t.id
LEFT JOIN locked l ON true
WHERE t.id = $1
ORDER BY l.id";

/// Reverses the planned rows in one set-based UPDATE; rows no longer
/// reversible are left alone, so the count shows any that moved.
pub const REVERSE_ALLOCATIONS_SQL: &str = "\
UPDATE allocation
SET state = 'REVERSED', version = version + 1, updated_at = now()
WHERE id = ANY($1) AND state IN ('PREVIEW', 'COMMITTED', 'BILLED')";

/// Mirrors [`LOCK_ALLOCATIONS_SQL`] read-only: the same columns, joins, filter
/// and order, no `FOR UPDATE`. Run on a pool after the locks are held.
pub const SNAPSHOT_ALLOCATIONS_SQL: &str = "\
WITH allocs AS (
    SELECT al.id, al.state, b.weight
    FROM allocation al
    JOIN bar b ON b.id = al.bar_id
    WHERE al.trade_id = $1
)
SELECT t.qty, t.version, v.delivered_qty, v.delivered_peti, l.id, l.state, l.weight
FROM trade t
JOIN trade_delivery_v v ON v.trade_id = t.id
LEFT JOIN allocs l ON true
WHERE t.id = $1
ORDER BY l.id";

/// Mirrors [`REVERSE_ALLOCATIONS_SQL`] with the ids bound as one text value,
/// comma-separated, cast to `bigint[]` (the `Tx` port has no array bind).
pub const REVERSE_ALLOCATIONS_TEXT_SQL: &str = "\
UPDATE allocation
SET state = 'REVERSED', version = version + 1, updated_at = now()
WHERE id = ANY(string_to_array($1, ',')::bigint[]) AND state IN ('PREVIEW', 'COMMITTED', 'BILLED')";

/// Storage for [`cut_qty`], always in the caller's txn. It touches only
/// `allocation` and `trade.qty` / `trade.version`.
pub trait CutStore: Send + Sync {
    /// [`LOCK_ALLOCATIONS_SQL`]. A missing trade is `NOT_FOUND`.
    fn lock_allocations(
        &self,
        tx: &mut Box<dyn Tx>,
        trade: TradeId,
    ) -> impl Future<Output = Result<CutSnapshot, Error>> + Send;

    /// [`REVERSE_ALLOCATIONS_SQL`] over `ids`; returns the rows updated.
    fn reverse_allocations(
        &self,
        tx: &mut Box<dyn Tx>,
        ids: &[AllocationId],
    ) -> impl Future<Output = Result<u64, Error>> + Send;

    /// `UPDATE trade SET qty = $3, version = version + 1 WHERE id = $1 AND
    /// version = $2`; returns the new version. 0 rows is `VERSION_STALE`.
    fn set_trade_qty(
        &self,
        tx: &mut Box<dyn Tx>,
        trade: TradeId,
        expected: Version,
        qty: Qty,
    ) -> impl Future<Output = Result<Version, Error>> + Send;
}

/// The result of a cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutOutcome {
    /// The new `trade.qty`.
    pub qty: Qty,
    /// The new `trade.version`.
    pub version: Version,
    /// The rows set to `REVERSED`, highest id first.
    pub reversed: Vec<AllocationId>,
}

/// Lowers the trade's qty by `cut` (booked unit at 1e-4; no unit conversion
/// or peti recompute) in the caller's txn. Refusals: `cut <= 0` or `cut` over
/// the booked qty is `VALIDATION`, a cut below `delivered_qty` is
/// `RELEASED_LOCKED`, more than [`MAX_CUT_ROWS`] rows to reverse is
/// `VALIDATION`. Store errors are returned as they are.
pub async fn cut_qty<S: CutStore>(
    store: &S,
    tx: &mut Box<dyn Tx>,
    trade: TradeId,
    cut: Qty,
) -> Result<CutOutcome, Error> {
    if cut.e4() <= 0 {
        return Err(Error::new(
            ErrorCode::Validation,
            "cut_qty: cut must be greater than 0",
        ));
    }
    let snap = store.lock_allocations(&mut *tx, trade).await?;
    if cut > snap.qty {
        return Err(Error::new(
            ErrorCode::Validation,
            format!(
                "cut_qty: cut {} is more than trade qty {}",
                cut.e4(),
                snap.qty.e4()
            ),
        ));
    }
    let new_qty = snap.qty.checked_sub(cut).map_err(overflow)?;
    if new_qty < snap.delivered_qty {
        return Err(Error::new(
            ErrorCode::ReleasedLocked,
            format!(
                "cut_qty: qty {} would be below delivered {}",
                new_qty.e4(),
                snap.delivered_qty.e4()
            ),
        ));
    }
    let plan = plan_reversal(&snap.rows, new_qty)?;
    if !plan.is_empty() {
        let n = store.reverse_allocations(&mut *tx, &plan).await?;
        if usize::try_from(n).ok() != Some(plan.len()) {
            return Err(Error::new(
                ErrorCode::Internal,
                format!("cut_qty: reversed {n} rows, planned {}", plan.len()),
            ));
        }
    }
    let version = store
        .set_trade_qty(tx, trade, snap.version, new_qty)
        .await?;
    Ok(CutOutcome {
        qty: new_qty,
        version,
        reversed: plan,
    })
}

/// The reversible rows, highest id first, to reverse until the live
/// (non-`REVERSED`) weight is no more than `new_qty`.
fn plan_reversal(rows: &[AllocRow], new_qty: Qty) -> Result<Vec<AllocationId>, Error> {
    let mut live = Qty::from_e4(0);
    for row in rows.iter().filter(|r| r.state != AllocState::Reversed) {
        live = live.checked_add(row.weight).map_err(overflow)?;
    }
    let mut plan = Vec::new();
    let mut candidates = rows.iter().rev().filter(|r| r.state.reversible());
    while live > new_qty {
        let Some(row) = candidates.next() else {
            return Err(Error::new(
                ErrorCode::Internal,
                format!(
                    "cut_qty: live weight {} stays above qty {} with every unreleased row reversed",
                    live.e4(),
                    new_qty.e4()
                ),
            ));
        };
        if plan.len() == MAX_CUT_ROWS {
            return Err(Error::new(
                ErrorCode::Validation,
                format!("cut_qty: cut needs more than {MAX_CUT_ROWS} allocation rows reversed"),
            ));
        }
        plan.push(row.id);
        live = live.checked_sub(row.weight).map_err(overflow)?;
    }
    Ok(plan)
}

fn overflow(_: toolaah_types::TypesError) -> Error {
    Error::new(ErrorCode::Internal, "cut_qty: qty overflow")
}
