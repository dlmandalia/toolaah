//! M27 shadow diff: compare system bookings with the sheet field by field, log each diff as
//! explained or unexplained, and measure the sheet's reply time and error rate (FR-41, FR-98, GC-10).
//!
//! Sheet layout (provisional until a contracts CR through M00 fixes a sheet layout): one booking
//! per row, six cells in this order:
//!
//! | # | column    | format                                          |
//! |---|-----------|-------------------------------------------------|
//! | 1 | id        | booking ref (`trade.ref`), non-blank, unique    |
//! | 2 | party     | text                                            |
//! | 3 | commodity | text                                            |
//! | 4 | qty       | unsigned decimal, at most 4 dp (`Qty`, e4)      |
//! | 5 | rate      | unsigned rupees, at most 2 dp (`Money`, paise)  |
//! | 6 | date      | `YYYY-MM-DD`, a valid calendar date (`IstDate`) |
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing, clippy::float_arithmetic)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;

use toolaah_ports::{Clock, Error, ErrorCode, FieldErr, IstDate};
use toolaah_types::{Money, Qty};

/// One sheet row as read: its 1-based row number and its cells in column order (FR-41; M27 LLD row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetRow {
    /// 1-based row number in the sheet, used in `Validation` paths (FR-41).
    pub row: u32,
    /// Cell texts in the provisional column order of this module (FR-41).
    pub cells: Vec<String>,
}

/// One booking as both sides see it, mirroring sql/0003 `trade` (FR-41, GC-10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShadowRecord {
    /// Booking ref, `trade.ref`; the match key (FR-41).
    pub id: String,
    /// Counterparty name (FR-41).
    pub party: String,
    /// Commodity name (FR-41).
    pub commodity: String,
    /// Quantity at 1e-4 of a unit (FR-41).
    pub qty: Qty,
    /// Rate in whole paise (FR-41).
    pub rate: Money,
    /// Promised date (FR-41).
    pub date: IstDate,
}

/// Failure reported by a seam; never shown to callers, who get `INTERNAL` (M27 LLD row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeamError {
    /// What failed, for logs only (M27 LLD row).
    pub detail: String,
}

impl SeamError {
    /// Builds a seam error (M27 LLD row).
    pub fn new(detail: impl Into<String>) -> SeamError {
        SeamError {
            detail: detail.into(),
        }
    }
}

/// Why a diff is explained (GC-10: logged edit or ruling).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExplanationKind {
    /// A logged edit on the system side covers the diff (GC-10).
    LoggedEdit,
    /// A recorded ruling covers the diff (GC-10).
    Ruling,
}

impl ExplanationKind {
    /// Text used in the GC-10 `reason` column (GC-10).
    pub const fn as_str(self) -> &'static str {
        match self {
            ExplanationKind::LoggedEdit => "logged edit",
            ExplanationKind::Ruling => "ruling",
        }
    }
}

/// An explanation for one id and field (GC-10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explanation {
    /// Logged edit or ruling (GC-10).
    pub kind: ExplanationKind,
    /// Free text from the edit or ruling (GC-10).
    pub note: String,
}

/// One diff with the GC-10 CSV columns: id, field, db, sheet, reason (GC-10, FR-41).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffRecord {
    /// Booking ref (GC-10 `id`).
    pub id: String,
    /// `party`, `commodity`, `qty`, `rate`, `date`, or `record` for a one-sided booking (GC-10 `field`).
    pub field: String,
    /// System value text, `-` when the system has no such booking (GC-10 `db`).
    pub db: String,
    /// Sheet value text, `-` when the sheet has no such booking (GC-10 `sheet`).
    pub sheet: String,
    /// Explanation kind and note, or `unexplained` (GC-10 `reason`).
    pub reason: String,
    /// True when a logged edit or ruling covers the diff (GC-10).
    pub explained: bool,
}

/// Sheet call counts and reply times of one run (FR-98).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measurement {
    /// Sheet reads made by the run (FR-98).
    pub sheet_calls: u32,
    /// Sheet reads that failed (FR-98).
    pub sheet_failures: u32,
    /// Reply time of each sheet read in whole milliseconds (FR-98).
    pub reply_ms: Vec<u64>,
    /// Unexplained diffs; `Some` only on a run that succeeded (FR-41 AT: 0 unexplained).
    pub unexplained: Option<u32>,
}

/// The single write of a run: its diffs and its measurement (FR-41, FR-98).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShadowRun {
    /// Every diff of a successful run; empty on a failed run (FR-41, GC-10).
    pub diffs: Vec<DiffRecord>,
    /// Sheet measurement, logged on every run (FR-98).
    pub measurement: Measurement,
}

/// Read-only access to the sheet (M27 LLD row: read-only role).
pub trait SheetReader: Send + Sync {
    /// Reads every sheet row for this run (FR-41).
    fn read_rows(&self) -> impl Future<Output = Result<Vec<SheetRow>, SeamError>> + Send;
}

/// Read-only access to the system's bookings and their explanations (FR-41, GC-10).
pub trait SystemReader: Send + Sync {
    /// The system's bookings (FR-41).
    fn records(&self) -> impl Future<Output = Result<Vec<ShadowRecord>, SeamError>> + Send;
    /// The logged edit or ruling for `record_id` and `field`, if any (GC-10).
    fn explanation(
        &self,
        record_id: &str,
        field: &str,
    ) -> impl Future<Output = Result<Option<Explanation>, SeamError>> + Send;
}

/// Where runs are logged; the only write of this unit (FR-41, FR-98).
pub trait ShadowLog: Send + Sync {
    /// Logs one run (FR-41, FR-98).
    fn record(&self, run: &ShadowRun) -> impl Future<Output = Result<(), SeamError>> + Send;
}

/// The M27 `Sheet::shadow_diff` operation over its three seams and the clock (FR-41, FR-98, GC-10).
pub struct ShadowDiff<S, Y, L> {
    sheet: S,
    system: Y,
    log: L,
    clock: Arc<dyn Clock>,
}

impl<S: SheetReader, Y: SystemReader, L: ShadowLog> ShadowDiff<S, Y, L> {
    /// Builds the operation (FR-41, FR-98).
    pub fn new(sheet: S, system: Y, log: L, clock: Arc<dyn Clock>) -> ShadowDiff<S, Y, L> {
        ShadowDiff {
            sheet,
            system,
            log,
            clock,
        }
    }

    /// Logs shadow diffs against the sheet; returns how many (03-hld-modules §2 M27; FR-41, FR-98).
    ///
    /// One sheet read, timed with the clock; exactly one `ShadowLog::record` call. On `Err` that
    /// call carries the measurement only, so no diff is logged (01-budgets-common §2).
    pub async fn shadow_diff(&self) -> Result<u32, Error> {
        let start = self.clock.monotonic();
        let read = self.sheet.read_rows().await;
        let end = self.clock.monotonic();
        let reply_ms = u64::try_from(
            end.as_duration()
                .saturating_sub(start.as_duration())
                .as_millis(),
        )
        .unwrap_or(u64::MAX);
        let mut measurement = Measurement {
            sheet_calls: 1,
            sheet_failures: u32::from(read.is_err()),
            reply_ms: vec![reply_ms],
            unexplained: None,
        };
        match self.diffs(read).await {
            Ok((diffs, n, unexplained)) => {
                measurement.unexplained = Some(unexplained);
                let run = ShadowRun { diffs, measurement };
                self.log
                    .record(&run)
                    .await
                    .map_err(|_| internal("shadow log write failed"))?;
                Ok(n)
            }
            Err(e) => {
                let run = ShadowRun {
                    diffs: Vec::new(),
                    measurement,
                };
                // The original error wins over a failed measurement write.
                let _ = self.log.record(&run).await;
                Err(e)
            }
        }
    }

    /// Parses, compares and explains; returns the sorted diffs, their count and the unexplained count.
    async fn diffs(
        &self,
        read: Result<Vec<SheetRow>, SeamError>,
    ) -> Result<(Vec<DiffRecord>, u32, u32), Error> {
        let rows = read.map_err(|_| internal("sheet read failed"))?;
        let mut sheet = BTreeMap::new();
        for row in &rows {
            let rec = parse_row(row)?;
            if sheet.contains_key(&rec.id) {
                return Err(rejected(row.row, "id", "unique"));
            }
            sheet.insert(rec.id.clone(), rec);
        }
        let mut system = BTreeMap::new();
        for rec in self
            .system
            .records()
            .await
            .map_err(|_| internal("system read failed"))?
        {
            system.insert(rec.id.clone(), rec);
        }

        let mut raw: Vec<(String, Field, String, String)> = Vec::new();
        for (id, db) in &system {
            match sheet.get(id) {
                Some(sh) => {
                    for field in Field::COMPARED {
                        if !field.same(db, sh) {
                            raw.push((id.clone(), field, field.text(db), field.text(sh)));
                        }
                    }
                }
                None => raw.push((id.clone(), Field::Record, id.clone(), MISSING.to_string())),
            }
        }
        for id in sheet.keys().filter(|id| !system.contains_key(*id)) {
            raw.push((id.clone(), Field::Record, MISSING.to_string(), id.clone()));
        }
        raw.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));

        let mut diffs = Vec::with_capacity(raw.len());
        let mut unexplained: u32 = 0;
        for (id, field, db, sheet) in raw {
            let found = self
                .system
                .explanation(&id, field.name())
                .await
                .map_err(|_| internal("explanation read failed"))?;
            let (reason, explained) = match found {
                Some(e) => (format!("{}: {}", e.kind.as_str(), e.note), true),
                None => {
                    unexplained = unexplained
                        .checked_add(1)
                        .ok_or_else(|| internal("diff count overflow"))?;
                    ("unexplained".to_string(), false)
                }
            };
            diffs.push(DiffRecord {
                id,
                field: field.name().to_string(),
                db,
                sheet,
                reason,
                explained,
            });
        }
        let n = u32::try_from(diffs.len()).map_err(|_| internal("diff count overflow"))?;
        Ok((diffs, n, unexplained))
    }
}

/// Value text of the side that has no such booking (GC-10).
const MISSING: &str = "-";

/// Diff fields in output order; `Record` marks a booking on one side only (GC-10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    Record,
    Party,
    Commodity,
    Qty,
    Rate,
    Date,
}

impl Field {
    const COMPARED: [Field; 5] = [
        Field::Party,
        Field::Commodity,
        Field::Qty,
        Field::Rate,
        Field::Date,
    ];

    fn name(self) -> &'static str {
        match self {
            Field::Record => "record",
            Field::Party => "party",
            Field::Commodity => "commodity",
            Field::Qty => "qty",
            Field::Rate => "rate",
            Field::Date => "date",
        }
    }

    /// Exact typed comparison of this field.
    fn same(self, a: &ShadowRecord, b: &ShadowRecord) -> bool {
        match self {
            Field::Record => a.id == b.id,
            Field::Party => a.party == b.party,
            Field::Commodity => a.commodity == b.commodity,
            Field::Qty => a.qty == b.qty,
            Field::Rate => a.rate == b.rate,
            Field::Date => a.date == b.date,
        }
    }

    /// Value text for the GC-10 `db` and `sheet` columns.
    fn text(self, r: &ShadowRecord) -> String {
        match self {
            Field::Record => r.id.clone(),
            Field::Party => r.party.clone(),
            Field::Commodity => r.commodity.clone(),
            Field::Qty => fixed(r.qty.e4(), 10_000, 4),
            Field::Rate => fixed(r.rate.paise(), 100, 2),
            Field::Date => format!("{:04}-{:02}-{:02}", r.date.year, r.date.month, r.date.day),
        }
    }
}

/// Formats `v / scale` with `dp` decimals, integer maths only.
fn fixed(v: i64, scale: u64, dp: usize) -> String {
    let sign = if v < 0 { "-" } else { "" };
    let abs = v.unsigned_abs();
    let whole = abs.checked_div(scale).unwrap_or(0);
    let frac = abs.checked_rem(scale).unwrap_or(0);
    format!("{sign}{whole}.{frac:0dp$}")
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

/// `Validation` naming the row and column only, never the cell text (M27 LLD row).
fn rejected(row: u32, column: &str, rule: &'static str) -> Error {
    let mut e = Error::new(
        ErrorCode::Validation,
        format!("sheet row {row} rejected: {column}"),
    );
    e.fields
        .push(FieldErr::new(format!("row[{row}].{column}"), rule));
    e
}

/// Parses one row in the provisional layout (FR-41).
fn parse_row(row: &SheetRow) -> Result<ShadowRecord, Error> {
    let n = row.row;
    let [id, party, commodity, qty, rate, date] = row.cells.as_slice() else {
        return Err(rejected(n, "cells", "six_cells"));
    };
    if id.trim().is_empty() {
        return Err(rejected(n, "id", "required"));
    }
    let qty = parse_fixed(qty, 4).ok_or_else(|| rejected(n, "qty", "decimal_max_4dp"))?;
    let rate = parse_fixed(rate, 2).ok_or_else(|| rejected(n, "rate", "decimal_max_2dp"))?;
    let date = parse_date(date).ok_or_else(|| rejected(n, "date", "date_yyyy_mm_dd"))?;
    Ok(ShadowRecord {
        id: id.clone(),
        party: party.clone(),
        commodity: commodity.clone(),
        qty: Qty::from_e4(qty),
        rate: Money::from_paise(rate),
        date,
    })
}

/// Unsigned decimal with at most `dp` decimals, scaled by `10^dp`; `None` if malformed or too large.
fn parse_fixed(s: &str, dp: u32) -> Option<i64> {
    let (whole, frac) = match s.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (s, None),
    };
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) {
        return None;
    }
    let scale = 10_i64.checked_pow(dp)?;
    let mut v = whole.parse::<i64>().ok()?.checked_mul(scale)?;
    if let Some(f) = frac {
        let len = u32::try_from(f.len()).ok()?;
        if !digits(f) || len > dp {
            return None;
        }
        let pad = 10_i64.checked_pow(dp.checked_sub(len)?)?;
        v = v.checked_add(f.parse::<i64>().ok()?.checked_mul(pad)?)?;
    }
    Some(v)
}

/// `YYYY-MM-DD`, a valid proleptic Gregorian date.
fn parse_date(s: &str) -> Option<IstDate> {
    let mut parts = s.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    if ![y, m, d]
        .iter()
        .all(|t| t.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let year: i32 = y.parse().ok()?;
    let month: u8 = m.parse().ok()?;
    let day: u8 = d.parse().ok()?;
    let leap = (year.rem_euclid(4) == 0 && year.rem_euclid(100) != 0) || year.rem_euclid(400) == 0;
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day == 0 || day > last {
        return None;
    }
    Some(IstDate { year, month, day })
}
