//! Row shapes both sides of the EOD check share: the uploaded file and the DB day.

use toolaah_ports::IstDate;
use toolaah_types::{Money, Qty};

/// Kind of document checked; invoices sort before DOs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DocKind {
    /// A tax invoice.
    Invoice,
    /// A delivery order.
    Do,
}

impl DocKind {
    /// The kind as named in a flag's detail.
    pub(crate) fn label(self) -> &'static str {
        match self {
            DocKind::Invoice => "invoice",
            DocKind::Do => "DO",
        }
    }
}

/// One invoice or DO, keyed by `(kind, number)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EodRow {
    /// Invoice or DO.
    pub kind: DocKind,
    /// Document number, matched byte for byte.
    pub number: String,
    /// Party name, matched byte for byte.
    pub party: String,
    /// Quantity on the document.
    pub qty: Qty,
    /// Document date.
    pub date: IstDate,
    /// Line amounts, matched by position.
    pub lines: Vec<Money>,
    /// Document total.
    pub total: Money,
}

/// What an `UploadReader` gets out of the day's file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EodUpload {
    /// The trade day the file covers; the DB rows for this day are loaded.
    pub day: IstDate,
    /// The documents in the file, in file order.
    pub rows: Vec<EodRow>,
}
