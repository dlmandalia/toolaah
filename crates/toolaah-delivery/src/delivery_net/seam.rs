//! The FR-55 seam of txn §3 step 7 (M3). The production implementation is `pg::PgNetFr55`
//! (CR-076), which always refuses with `EXTRA_BILLING_CLOSED`, so an over-delivery on a non-member
//! trade rolls the handover back. The real writer (the CR-064 invoice line, `excess_entry`,
//! EXTRA_BILLED) is its own CR.

use async_trait::async_trait;
use toolaah_ports::{Error, NewEvent, Tx, UtcTime, WriteCtx};
use toolaah_types::{Qty, TradeId};

/// One FR-55 call: `extra = GREATEST(added_kg_t - GREATEST(qty_t - delivered_before_t, 0), 0)`,
/// always above 0, on the original (uncredited) `rem_t` / `add_t`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fr55Extra {
    /// The delivery trade.
    pub trade_id: TradeId,
    /// The over-delivery to bill, 1e-4 base unit.
    pub extra: Qty,
    /// The trade is a member of a net created in this txn. The flow never calls the seam for one
    /// (the net bills that kg), so production calls always pass `false`.
    pub new_member: bool,
}

/// FR-55 (v053) for one delivery trade, inside the delivery txn.
///
/// Contract: runs in the caller's `tx`, after every `delivery_net*` write and before `series`
/// (m11a; F8 `excess_entry → doc → invoice`). It writes its own rows (excess entry, invoice line)
/// and returns the events for the caller to append at `ledger_head`. It never commits, rolls back,
/// opens a transaction or calls `Ledger::append`.
#[async_trait]
pub trait NetFr55: Send + Sync {
    /// Bills `extra` and returns the events to append at step 12.
    async fn bill_extra(
        &self,
        tx: &mut Box<dyn Tx>,
        ctx: &WriteCtx,
        at: UtcTime,
        extra: &Fr55Extra,
    ) -> Result<Vec<NewEvent>, Error>;
}
