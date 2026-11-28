//! Delivered / pending / status, the rule of view `trade_delivery_v` (contracts/sql/0003; FR-17).

use toolaah_ports::{Error, ErrorCode};
use toolaah_types::Qty;

/// `trade_delivery_v.status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeliveryStatus {
    /// `OPEN`: nothing delivered.
    Open,
    /// `PART_DELIVERED`: some delivered, some pending.
    PartDelivered,
    /// `DELIVERED`: nothing pending.
    Delivered,
}

/// Delivered and pending qty of one trade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Delivery {
    /// Delivered qty.
    pub delivered: Qty,
    /// `qty - delivered`.
    pub pending: Qty,
    /// Status from `delivered` and `pending`.
    pub status: DeliveryStatus,
}

/// Delivered / pending / status for a trade of `qty` with `delivered` so far. Nothing is stored.
pub fn delivery(qty: Qty, delivered: Qty) -> Result<Delivery, Error> {
    let pending = qty
        .checked_sub(delivered)
        .map_err(|_| Error::new(ErrorCode::Internal, "pending qty overflows"))?;
    let status = if delivered.e4() == 0 {
        DeliveryStatus::Open
    } else if pending.e4() > 0 {
        DeliveryStatus::PartDelivered
    } else {
        DeliveryStatus::Delivered
    };
    Ok(Delivery {
        delivered,
        pending,
        status,
    })
}
