//! CR-064 invoice lines: the N2/R-7 net extra amount and the line writer (12-delta-v061-txn2.md
//! §1, 12-delta-v061-data.md). A line is per trade (`trade_id`) or per net (`net_id`), never both
//! and never neither; one line per net (`ux_inv_line_net`).

use std::future::Future;

use toolaah_ports::Tx;

use super::error::{InvoiceError, StoreError};

/// N2/R-7: `(net_extra_e4 × fix_rate_p + 5000) / 10000`, half-up to paise, i64 checked.
///
/// Returns [`InvoiceError::AmountOverflow`] on overflow or when either input is <= 0 (the DB
/// CHECKs bound both to >= 1, and R-5 needs `amount_p > 0`).
pub fn net_extra_amount_paise(net_extra_e4: i64, fix_rate_p: i64) -> Result<i64, InvoiceError> {
    if net_extra_e4 <= 0 || fix_rate_p <= 0 {
        return Err(InvoiceError::AmountOverflow);
    }
    net_extra_e4
        .checked_mul(fix_rate_p)
        .and_then(|p| p.checked_add(5_000))
        .and_then(|p| p.checked_div(10_000))
        .ok_or(InvoiceError::AmountOverflow)
}

/// Amount of a new line: a per-trade line carries the caller's paise; a net line carries the net
/// extra in kg × 10^4 and its paise come from [`net_extra_amount_paise`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineAmount {
    Paise(i64),
    NetExtraE4(i64),
}

/// A line to write. Exactly one of `trade_id` / `net_id` is set. A net line's `rate_paise` is the
/// net's fix rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewInvoiceLine {
    pub invoice_id: i64,
    pub trade_id: Option<i64>,
    pub net_id: Option<i64>,
    pub rate_paise: i64,
    pub amount: LineAmount,
}

/// The `$1..$5` of [`super::sql::INVOICE_LINE_INSERT`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvoiceLineInsert {
    pub invoice_id: i64,
    pub trade_id: Option<i64>,
    pub net_id: Option<i64>,
    pub rate_paise: i64,
    pub amount_p: i64,
}

/// Invoice line rows, inside the caller's txn.
pub trait InvoiceLineStore: Sync {
    /// Runs [`super::sql::INVOICE_LINE_INSERT`]; returns the new line id.
    fn insert_invoice_line(
        &self,
        tx: &mut Box<dyn Tx>,
        line: &InvoiceLineInsert,
    ) -> impl Future<Output = Result<i64, StoreError>> + Send;
}

/// Writes one invoice line in the caller's txn and returns its id.
///
/// R-6 (iii) precondition: the caller already holds the target `invoice` row `FOR UPDATE` before
/// this INSERT (for a net line, [`super::sql::INVOICE_LOCK_CURRENT_BY_ROOT`]; see
/// [`super::NET_LINE_PLAN`]).
///
/// Both or neither of `trade_id` / `net_id`, a trade line without [`LineAmount::Paise`], or a net
/// line without [`LineAmount::NetExtraE4`] is [`InvoiceError::LineTarget`] with zero store calls.
/// An amount overflow is [`InvoiceError::AmountOverflow`] with zero store calls. Store errors map
/// through [`InvoiceError::from_store`]; a second line for a net (`ux_inv_line_net`) is 2019.
pub async fn write_invoice_line<S: InvoiceLineStore>(
    store: &S,
    tx: &mut Box<dyn Tx>,
    line: &NewInvoiceLine,
) -> Result<i64, InvoiceError> {
    let amount_p = match (line.trade_id, line.net_id, line.amount) {
        (Some(_), None, LineAmount::Paise(p)) => p,
        (None, Some(_), LineAmount::NetExtraE4(e4)) => net_extra_amount_paise(e4, line.rate_paise)?,
        _ => return Err(InvoiceError::LineTarget),
    };
    let insert = InvoiceLineInsert {
        invoice_id: line.invoice_id,
        trade_id: line.trade_id,
        net_id: line.net_id,
        rate_paise: line.rate_paise,
        amount_p,
    };
    store
        .insert_invoice_line(tx, &insert)
        .await
        .map_err(InvoiceError::from_store)
}
