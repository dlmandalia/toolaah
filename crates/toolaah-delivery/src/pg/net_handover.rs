//! The flag-on `PgDelivery::handover` (CR-076): checks, a short pre-read of the DO and the FR-56
//! final trades, then `DeliveryNet::deliver`, its refusals mapped by [`map_net_error`].

use std::collections::BTreeSet;
use std::fmt::Write as _;

use toolaah_ports::{Clock, Db, Error, ErrorCode, FieldErr, IstDate, Param, WriteCtx};
use toolaah_types::{AllocationId, DocId, TradeId};

use crate::delivery_net::{
    ALLOC_DO_SQL, ALLOC_TRADE_SQL, DeliveryNet, DeliveryNetError, DeliveryNetReq,
};
use crate::handover::sorted_ids;

/// Pre-read: the allocations of trade `$1` still booked (COMMITTED or BILLED) outside this
/// handover's ids `$2` (`{id,..}`); 0 means this handover is the trade's FR-56 final delivery.
pub const BOOKED_LEFT_SQL: &str = "SELECT count(*) FROM allocation WHERE trade_id = $1 AND state IN ('COMMITTED', 'BILLED') AND id <> ALL($2::text::bigint[])";

/// The flag-on handover: `msg_id` and the ids are checked before any database access, the DO and
/// the final trades are read on a txn dropped uncommitted, then the delivery txn runs.
pub(crate) async fn handover(
    net: &DeliveryNet,
    db: &dyn Db,
    clock: &dyn Clock,
    ctx: &WriteCtx,
    allocations: Vec<AllocationId>,
    delivery_date: IstDate,
) -> Result<(), Error> {
    let Some(key) = ctx.msg_id.clone() else {
        return Err(invalid(
            "msg_id",
            "required",
            "an idempotency key (msg_id) is required for a delivery-net handover",
        ));
    };
    let ids = sorted_ids(&allocations)?;
    let (do_id, final_trades) = pre_read(db, &ids).await?;
    let req = DeliveryNetReq {
        key,
        t0: clock.monotonic(),
        ctx: ctx.clone(),
        at: clock.now_utc(),
        do_id,
        allocations,
        delivery_date,
        final_trades,
    };
    net.deliver(&req).await.map(|_| ()).map_err(map_net_error)
}

/// Maps a delivery-txn error onto the port error: a port error passes through unchanged, and each
/// refusal is `RELEASED_LOCKED` (409) with `"<code> <NAME>"` first in `detail`, because
/// `ErrorCode` has no 2024, 2028, 2030 or 2033 (evidence/CR-076/defects.md d).
pub fn map_net_error(e: DeliveryNetError) -> Error {
    let (code, name) = match e {
        DeliveryNetError::Port(e) => return e,
        DeliveryNetError::HandoverDone => (
            DeliveryNetError::HANDOVER_DONE_CODE,
            DeliveryNetError::HANDOVER_DONE_NAME,
        ),
        DeliveryNetError::Refused => (
            DeliveryNetError::REFUSED_CODE,
            DeliveryNetError::REFUSED_NAME,
        ),
        DeliveryNetError::NetImmut => (
            DeliveryNetError::NET_IMMUT_CODE,
            DeliveryNetError::NET_IMMUT_NAME,
        ),
        DeliveryNetError::TradeClosedShort => (
            DeliveryNetError::TRADE_CLOSED_SHORT_CODE,
            DeliveryNetError::TRADE_CLOSED_SHORT_NAME,
        ),
    };
    Error::new(ErrorCode::ReleasedLocked, format!("{code} {name}"))
}

/// Plain reads on a txn that is dropped uncommitted: every allocation's trade (an unknown id is
/// `NOT_FOUND`), then its stamped DO (NULL or more than one is `VALIDATION`), then the trades with
/// no booked allocation left outside `ids`. No write, no `Idem`, no `Ledger`.
async fn pre_read(db: &dyn Db, ids: &[AllocationId]) -> Result<(DocId, Vec<TradeId>), Error> {
    let mut tx = db.tx().await?;
    let mut trades = BTreeSet::new();
    for id in ids {
        let trade = tx
            .fetch_i64(ALLOC_TRADE_SQL, &[Param::I64(id.get())])
            .await?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "allocation not found"))?;
        trades.insert(trade);
    }
    let mut dos = BTreeSet::new();
    for id in ids {
        let Some(do_id) = tx.fetch_i64(ALLOC_DO_SQL, &[Param::I64(id.get())]).await? else {
            return Err(invalid(
                "do_id",
                "required",
                "the allocation has no DO stamped",
            ));
        };
        dos.insert(do_id);
    }
    let mut dos = dos.into_iter();
    let (Some(do_id), None) = (dos.next(), dos.next()) else {
        return Err(invalid(
            "do_id",
            "single",
            "the allocations span more than one DO",
        ));
    };
    let set = id_array(ids);
    let mut finals = Vec::new();
    for trade in trades {
        let left = tx
            .fetch_i64(BOOKED_LEFT_SQL, &[Param::I64(trade), set.clone()])
            .await?
            .ok_or_else(|| Error::new(ErrorCode::Internal, "booked count returned no row"))?;
        if left == 0 {
            finals.push(TradeId::new(trade));
        }
    }
    drop(tx);
    Ok((DocId::new(do_id), finals))
}

/// `{1,2,3}`, bound as `$2::text::bigint[]`.
fn id_array(ids: &[AllocationId]) -> Param {
    let mut s = String::with_capacity(2 + 12 * ids.len());
    s.push('{');
    for (i, id) in ids.iter().enumerate() {
        let sep = if i == 0 { "" } else { "," };
        let _ = write!(s, "{sep}{}", id.get());
    }
    s.push('}');
    Param::Text(s.into())
}

fn invalid(path: &'static str, rule: &'static str, detail: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, detail);
    e.fields.push(FieldErr::new(path, rule));
    e
}
