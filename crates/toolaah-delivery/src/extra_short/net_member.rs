//! CR-060: is a trade a member of a delivery net (FR-163)? A member is settled per net, so its short
//! final delivery opens no per-trade FR-56 ask (12-delta-v061-data.md §0 "a trade is never both";
//! -txn.md §3 step 9). Membership is a `delivery_net_trade` row in any net status (§1).

use toolaah_ports::{Error, Param, Tx};
use toolaah_types::TradeId;

/// Plain read under the caller's trade lock: a row when trade `$1` has a `delivery_net_trade` row
/// (index `ix_dnt_trade`). `1::bigint` because `Tx::fetch_i64` decodes column 0 as `bigint`.
pub const NET_MEMBER_EXISTS_SQL: &str =
    "SELECT 1::bigint FROM delivery_net_trade WHERE trade_id = $1 LIMIT 1";

/// `true` when trade `id` is a member of any delivery net, read once in `tx`. It opens, locks and
/// commits nothing; an error is returned unchanged.
pub async fn is_net_member(tx: &mut Box<dyn Tx>, id: TradeId) -> Result<bool, Error> {
    let row = tx
        .fetch_i64(NET_MEMBER_EXISTS_SQL, &[Param::I64(id.get())])
        .await?;
    Ok(row.is_some())
}
