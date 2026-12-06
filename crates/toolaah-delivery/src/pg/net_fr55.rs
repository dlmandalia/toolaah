//! `PgNetFr55`: the production FR-55 seam of the delivery txn (12-delta-v061-txn.md §3 step 7).
//! It always refuses with the [`EXTRA_BILLING_CLOSED`] `VALIDATION` that `PgExtraShortStore`
//! returns and runs no statement, so an over-delivery on a non-member trade rolls the whole handover
//! back. The real writer (`excess_entry`, `invoice_line`, EXTRA_BILLED) is its own CR
//! (evidence/CR-076/defects.md c).

use async_trait::async_trait;
use toolaah_ports::{Error, NewEvent, Tx, UtcTime, WriteCtx};

#[cfg(doc)]
use super::extra_short_store::EXTRA_BILLING_CLOSED;
use super::extra_short_store::extra_billing_closed;
use crate::delivery_net::{Fr55Extra, NetFr55};

/// The refusing `NetFr55`: no ports, no statements, no events.
pub struct PgNetFr55;

#[async_trait]
impl NetFr55 for PgNetFr55 {
    async fn bill_extra(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        _at: UtcTime,
        _extra: &Fr55Extra,
    ) -> Result<Vec<NewEvent>, Error> {
        Err(extra_billing_closed())
    }
}
