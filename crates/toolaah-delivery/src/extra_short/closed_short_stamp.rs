//! CR-034: stamp `trade.closed_short_at` and `short_closed_qty` in the FR-159 settle transaction only
//! (04-lld/10-delta-v053-txn.md §2 step 3; 10-delta-v053-data.md §1). The FR-159 settle caller (U2.56)
//! runs the hook after its `trade FOR UPDATE` and before the FR-127 note. It is not called from the
//! initial short-final delivery, and not from FR-158 carry. On `false` the caller rolls back with
//! 2030; U2.57 inserts the note only on `true`, with the same `pending` kg. 0209 (U2.54) adds the
//! columns and the trigger that keeps a set stamp and qty immutable.

use toolaah_ports::{Error, ErrorCode, Param, Tx};
use toolaah_types::{Qty, TradeId};

/// The FR-159 settle stamp, 04-lld/10-delta-v053-txn.md §2 step 3: `$1` is the trade id, `$2` the
/// re-read pending kg in 1e-4. `closed_short_at IS NULL` makes a second settle hit 0 rows. Runs only
/// in the FR-159 settle transaction, never on the initial short or on FR-158 carry; the 0209 trigger
/// (U2.54) keeps a set stamp and qty immutable.
pub const SETTLE_CLOSED_SHORT_STAMP_SQL: &str = "UPDATE trade SET closed_short_at = clock_timestamp(), short_closed_qty = $2, version = version + 1 WHERE id = $1 AND closed_short_at IS NULL";

/// Stamps trade `id` closed short with `pending` in the FR-159 settle transaction `tx`
/// (04-lld/10-delta-v053-txn.md §2 step 3). Call it only after that transaction's `trade FOR UPDATE`
/// and before the FR-127 note; it is not called from the initial short-final delivery, and not from
/// FR-158 carry. It opens, commits and locks nothing.
///
/// Returns `true` on 1 row and `false` on 0 rows (already stamped). On `false` the caller rolls back
/// with 2030; U2.57 inserts the FR-127 note only on `true`, using the same `pending` kg. The 0209
/// trigger (U2.54) keeps a set stamp and qty immutable. `pending <= 0` is a caller bug and returns
/// `Internal` without running the statement; an `execute` error is returned unchanged.
pub async fn stamp_settle_closed_short(
    tx: &mut Box<dyn Tx>,
    id: TradeId,
    pending: Qty,
) -> Result<bool, Error> {
    if pending.e4() <= 0 {
        return Err(Error::new(
            ErrorCode::Internal,
            "settle stamp needs a pending short above 0",
        ));
    }
    let rows = tx
        .execute(
            SETTLE_CLOSED_SHORT_STAMP_SQL,
            &[Param::I64(id.get()), Param::I64(pending.e4())],
        )
        .await?;
    Ok(rows == 1)
}
