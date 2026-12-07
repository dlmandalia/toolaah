//! Read-only facts the DO checks run on (FR-89..91). `contracts/` has no DO invoice number or
//! logistics firm yet, so they live here until a CR via M00 adds them. The collector facts are the
//! request's `DoCreate` types (CR-086).

use toolaah_ports::{AuthorityLetter, Collector};
use toolaah_types::{BarId, IssuerId, Money, PartyId, Qty, TradeId};

/// Logistics firm a trade ships with; opaque id local to the DO checks (FR-91).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogisticsFirmId(i64);

impl LogisticsFirmId {
    /// Wraps a raw id.
    pub const fn new(id: i64) -> LogisticsFirmId {
        LogisticsFirmId(id)
    }

    /// The raw id.
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Invoiced total quantity and net amount (FR-90).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Totals {
    /// Total quantity.
    pub qty: Qty,
    /// Total amount.
    pub amount: Money,
}

impl Totals {
    /// Builds totals.
    pub fn new(qty: Qty, amount: Money) -> Totals {
        Totals { qty, amount }
    }
}

/// One trade on the DO (FR-90, FR-91).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeFacts {
    /// The trade.
    pub trade_id: TradeId,
    /// Price is fixed (FR-90).
    pub price_fixed: bool,
    /// Issuer (FR-91).
    pub issuer_id: IssuerId,
    /// Counterparty, compared by party id (FR-91).
    pub counterparty_id: PartyId,
    /// Logistics firm (FR-91).
    pub logistics_firm: LogisticsFirmId,
}

impl TradeFacts {
    /// Builds a trade's facts.
    pub fn new(
        trade_id: TradeId,
        price_fixed: bool,
        issuer_id: IssuerId,
        counterparty_id: PartyId,
        logistics_firm: LogisticsFirmId,
    ) -> TradeFacts {
        TradeFacts {
            trade_id,
            price_fixed,
            issuer_id,
            counterparty_id,
            logistics_firm,
        }
    }
}

/// The allotment for the DO's trades (FR-89).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allotment {
    /// Allotted bars.
    pub bars: Vec<BarId>,
    /// Allotted weight total, compared exactly with the invoice's (rule 8).
    pub qty: Qty,
    /// Allotted amount, weight x (premium + MCX) per trade; `None` when a trade has no rate. Only
    /// the non-blocking `invoice_amount_mismatch` warning reads it (CR-087).
    pub amount: Option<Money>,
}

impl Allotment {
    /// Builds an allotment.
    pub fn new(bars: Vec<BarId>, qty: Qty, amount: Option<Money>) -> Allotment {
        Allotment { bars, qty, amount }
    }
}

/// The invoice the DO is linked to (FR-89).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedInvoice {
    /// Invoice number; blank means unlinked.
    pub invoice_no: String,
    /// Invoiced bars.
    pub bars: Vec<BarId>,
    /// Invoiced totals.
    pub totals: Totals,
}

impl LinkedInvoice {
    /// Builds a linked invoice.
    pub fn new(invoice_no: String, bars: Vec<BarId>, totals: Totals) -> LinkedInvoice {
        LinkedInvoice {
            invoice_no,
            bars,
            totals,
        }
    }
}

/// Everything the checks need for one DO, as returned by `DoFactsLookup`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoFacts {
    /// One entry per requested trade, in any order.
    pub trades: Vec<TradeFacts>,
    /// The allotment, if any (FR-89).
    pub allotment: Option<Allotment>,
    /// The linked invoice, if any (FR-89).
    pub invoice: Option<LinkedInvoice>,
    /// Authority letter for this DO (FR-90); `DoChecks::checks` sets it from the request.
    pub expected_collector: Option<AuthorityLetter>,
    /// Collector presented for this DO (FR-90); `DoChecks::checks` sets it from the request.
    pub presented_collector: Option<Collector>,
}

impl DoFacts {
    /// Builds a DO's facts.
    pub fn new(
        trades: Vec<TradeFacts>,
        allotment: Option<Allotment>,
        invoice: Option<LinkedInvoice>,
        expected_collector: Option<AuthorityLetter>,
        presented_collector: Option<Collector>,
    ) -> DoFacts {
        DoFacts {
            trades,
            allotment,
            invoice,
            expected_collector,
            presented_collector,
        }
    }
}
