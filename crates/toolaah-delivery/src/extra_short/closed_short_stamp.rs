//! CR-034: stamp `trade.closed_short_at` when an FR-56 short final delivery closes the trade
//! (04-lld/10-delta-v053-data.md §1). The stamp runs in the caller's transaction, after the trade is
//! locked `FOR UPDATE` and before the ledger event; 0209 (U2.54) adds the column and the trigger that
//! keeps a set stamp immutable.

use toolaah_ports::{Error, Param, Tx};
use toolaah_types::TradeId;

/// Sets the stamp once; `$1` is the trade id. `closed_short_at IS NULL` makes a second close a no-op.
pub const CLOSED_SHORT_STAMP_SQL: &str =
    "UPDATE trade SET closed_short_at = clock_timestamp() WHERE id = $1 AND closed_short_at IS NULL";

/// Stamps trade `id` closed short in `tx`. 0 rows means it is already stamped, which is not an error;
/// an `execute` error is returned unchanged.
pub async fn stamp_closed_short(tx: &mut Box<dyn Tx>, id: TradeId) -> Result<(), Error> {
    tx.execute(CLOSED_SHORT_STAMP_SQL, &[Param::I64(id.get())])
        .await?;
    Ok(())
}
