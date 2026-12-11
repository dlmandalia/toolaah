//! CR-060: stamp `trade.closed_short_at` and `short_closed_qty` for the members of a delivery net in
//! the U2.64 net settle transaction (04-lld/12-delta-v061-txn2.md §5 step 4). A member's settled qty is
//! its `resid_e4` less the sum of its `delivery_net_credit` rows. It is never called from the initial
//! short-final delivery, and not from FR-158 carry; the per-trade FR-159 settle keeps its own stamp
//! (CR-034). The 0209 trigger keeps a set stamp and qty immutable.

use toolaah_ports::{Error, Param, Tx};

/// The net settle stamp, 04-lld/12-delta-v061-txn2.md §5 step 4: `$1` is the net id. Credits are
/// summed per member in the sub-select before the join, so several credit rows never multiply a
/// member's row. Only members with a remainder above 0 and `closed_short_at IS NULL` are stamped, so
/// a second settle hits 0 rows.
pub const NET_MEMBERS_STAMP_SQL: &str = "UPDATE trade SET closed_short_at = clock_timestamp(), short_closed_qty = (dnt.resid_e4 - COALESCE(cr.c, 0))::bigint, version = version + 1 FROM delivery_net_trade dnt LEFT JOIN (SELECT trade_id, SUM(credit_e4)::bigint c FROM delivery_net_credit WHERE net_id = $1 GROUP BY trade_id) cr ON cr.trade_id = dnt.trade_id WHERE dnt.net_id = $1 AND trade.id = dnt.trade_id AND dnt.resid_e4 - COALESCE(cr.c, 0) > 0 AND trade.closed_short_at IS NULL";

/// Stamps every qualifying member of net `net_id` closed short in `tx`
/// (04-lld/12-delta-v061-txn2.md §5 step 4). It runs only in the U2.64 net settle transaction, after
/// the net CAS and the members' `trade FOR UPDATE`; it is never called from the initial short-final
/// delivery, and not from FR-158 carry. Credits are summed per member before the join, never
/// join-multiplied. It fetches, opens, locks and commits nothing.
///
/// Returns the number of members stamped; 0 is `Ok(0)`, not an error. The 0209 trigger keeps a set
/// stamp and qty immutable. An `execute` error is returned unchanged.
pub async fn stamp_net_members_closed_short(
    tx: &mut Box<dyn Tx>,
    net_id: i64,
) -> Result<u64, Error> {
    tx.execute(NET_MEMBERS_STAMP_SQL, &[Param::I64(net_id)])
        .await
}
