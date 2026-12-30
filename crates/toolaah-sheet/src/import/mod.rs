//! U1.68 M27 sheet history import (03-hld-modules §2 M27; 02-prd FR-41, FR-87).
//!
//! `HistoryImport::import` has the shape of the M27 port method `Sheet::import`, so the later
//! combined `impl Sheet` delegates to it. It covers the import half of FR-41 only: every history
//! row from a `SheetSource` is parsed into exact integer types and validated before the first
//! write, then sent to an `ImportStore` in batches of at most `BATCH_MAX` and committed once.
//! All or nothing: any error commits nothing.
//!
//! FR-87: old-sheet excess becomes an `OldExcessNote` with no quantity or money and goes to the
//! store as a note only. `HistoryImport` persists no notes (evidence/U1.68/defects.md D2); the
//! CR-208 `sheet_import` binary stores them in `sheet_old_excess_note`
//! (`contracts/sql/0232_sheet_import.sql`).
//!
//! CR-208: [`parse_booking`] parses one row for `sheet_import` with the same rules, except that
//! `booking_ref` must be a positive `int` (`trade.serial`) and `rate` may be blank (ADR-052).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::float_arithmetic
)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod parse;

use std::future::Future;

use toolaah_ports::{Error, ErrorCode, IstDate, WriteCtx};
use toolaah_types::{Money, Qty};

/// Most records (or notes) sent in one store call (04-lld/01-budgets-edge.md row M27).
pub const BATCH_MAX: usize = 500;

/// One history row as text, as read from the sheet.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SheetRow {
    /// Unique sheet row id, e.g. `Trades!42`.
    pub row_key: String,
    /// Booking reference; empty on a note-only row.
    pub booking_ref: String,
    /// Legal company name.
    pub legal_entity: String,
    /// Counterparty name.
    pub party: String,
    /// Commodity name.
    pub commodity: String,
    /// `buy` or `sell`, any case.
    pub side: String,
    /// Positive decimal, at most 4 fraction digits, in the commodity's own unit.
    pub qty: String,
    /// Non-negative rupees, at most 2 fraction digits.
    pub rate: String,
    /// Trade day, `YYYY-MM-DD`.
    pub date: String,
    /// Old-sheet excess cell, kept verbatim as a note (FR-87).
    pub old_excess: String,
}

/// Trade side of an imported booking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportSide {
    /// We buy.
    Buy,
    /// We sell.
    Sell,
}

/// A parsed booking row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportRecord {
    /// Sheet row id.
    pub row_key: String,
    /// Booking reference, unique within one import.
    pub booking_ref: String,
    /// Legal company name.
    pub legal_entity: String,
    /// Counterparty name.
    pub party: String,
    /// Commodity name.
    pub commodity: String,
    /// Trade side.
    pub side: ImportSide,
    /// Quantity at 1e-4 of the commodity's unit.
    pub qty: Qty,
    /// Rate in paise.
    pub rate: Money,
    /// Trade day.
    pub trade_day: IstDate,
}

/// FR-87 old-sheet excess, stored as a note only: no quantity, money, id or allocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldExcessNote {
    /// Sheet row id.
    pub row_key: String,
    /// Legal company name.
    pub legal_entity: String,
    /// Commodity name.
    pub commodity: String,
    /// The trimmed `old_excess` cell, verbatim.
    pub text: String,
    /// Cleared by hand; the import always sets `false`.
    pub cleared: bool,
}

/// A booking row parsed for `sheet_import` (CR-208, ADR-052 ruling 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetBooking {
    /// Sheet row id.
    pub row_key: String,
    /// `booking_ref` as the trade serial: a positive `int`.
    pub serial: i32,
    /// Legal company name.
    pub legal_entity: String,
    /// Counterparty name.
    pub party: String,
    /// Commodity name or code.
    pub commodity: String,
    /// Trade side.
    pub side: ImportSide,
    /// Quantity at 1e-4 of the commodity's base unit.
    pub qty: Qty,
    /// Rate in paise, or `None` when the cell is blank (an INCOMPLETE trade, FR-7).
    pub rate: Option<Money>,
    /// Trade day.
    pub trade_day: IstDate,
}

/// The `SheetRow` field a row failed on and the rule it broke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowRule {
    /// `SheetRow` field name.
    pub field: &'static str,
    /// The broken rule.
    pub rule: &'static str,
}

/// Parses one row for `sheet_import`: a booking row gives a `SheetBooking` (and a note if it has
/// old excess), a note-only row gives a note. Duplicates across rows are the caller's check.
pub fn parse_booking(
    row: &SheetRow,
) -> Result<(Option<SheetBooking>, Option<OldExcessNote>), RowRule> {
    parse::parse_booking(row).map_err(|(field, rule)| RowRule { field, rule })
}

/// Where history rows come from.
pub trait SheetSource: Send + Sync {
    /// Every history row, in sheet order.
    fn rows(&self) -> impl Future<Output = Result<Vec<SheetRow>, Error>> + Send;
}

/// Where imported records and notes go. Writes are staged until `commit`.
pub trait ImportStore: Send + Sync {
    /// Stages one batch of records.
    fn write_records(
        &self,
        ctx: &WriteCtx,
        batch: &[ImportRecord],
    ) -> impl Future<Output = Result<(), Error>> + Send;

    /// Stages one batch of notes.
    fn write_notes(
        &self,
        ctx: &WriteCtx,
        batch: &[OldExcessNote],
    ) -> impl Future<Output = Result<(), Error>> + Send;

    /// Makes everything staged durable.
    fn commit(&self, ctx: &WriteCtx) -> impl Future<Output = Result<(), Error>> + Send;

    /// Discards everything staged.
    fn rollback(&self);
}

/// The M27 history import over a source and a store.
pub struct HistoryImport<S: SheetSource, St: ImportStore> {
    source: S,
    store: St,
}

impl<S: SheetSource, St: ImportStore> HistoryImport<S, St> {
    /// An import reading `source` and writing `store`.
    pub fn new(source: S, store: St) -> HistoryImport<S, St> {
        HistoryImport { source, store }
    }

    /// Imports every history row, all or nothing (`Sheet::import`). Every row is validated before
    /// the first store call; on a store error the store is rolled back and nothing is committed.
    pub async fn import(&self, ctx: &WriteCtx) -> Result<(), Error> {
        let rows = self
            .source
            .rows()
            .await
            .map_err(|e| internal("source", &e))?;
        let (records, notes) = parse::parse_rows(&rows)?;
        if rows.is_empty() {
            return Ok(());
        }
        if let Err(e) = self.write(ctx, &records, &notes).await {
            self.store.rollback();
            return Err(internal("store", &e));
        }
        Ok(())
    }

    /// Stages records then notes in batches of at most `BATCH_MAX`, then commits once.
    async fn write(
        &self,
        ctx: &WriteCtx,
        records: &[ImportRecord],
        notes: &[OldExcessNote],
    ) -> Result<(), Error> {
        for batch in records.chunks(BATCH_MAX) {
            self.store.write_records(ctx, batch).await?;
        }
        for batch in notes.chunks(BATCH_MAX) {
            self.store.write_notes(ctx, batch).await?;
        }
        self.store.commit(ctx).await
    }
}

/// INTERNAL for a failed source or store, keeping the original code.
fn internal(what: &str, e: &Error) -> Error {
    Error::new(
        ErrorCode::Internal,
        format!(
            "sheet import: {what} failed: {} ({})",
            e.code.as_str(),
            e.detail
        ),
    )
}
