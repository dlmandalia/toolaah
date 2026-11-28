//! U1.32 (M15): one-party allotment Excel (FR-115; 03-hld-modules §2 M15).
//!
//! [`render_allotment`] turns one party's allotment model into one xlsx file
//! that holds only that party's bars. The caller makes one call per party:
//! two parties, two calls, two files. This module never splits a model.
//!
//! Pure: no I/O, clock, env, randomness, globals or logging. The workbook is
//! built in memory. Every `Err` returns no bytes and leaves the inputs (taken
//! by shared reference) as they were. The creation datetime is fixed at
//! 2000-01-01 00:00:00, so the same input always gives the same bytes.
//!
//! # Model shape
//!
//! `model` is JSON text:
//!
//! ```json
//! { "party": "<string>",
//!   "bars": [ { "party": "<string>", "<field>": "<string>", ... }, ... ] }
//! ```
//!
//! `party` is a non-empty string. `bars` is a non-empty array of objects.
//! Each bar's `party` is a string equal to the top-level `party`. Every field
//! a layout column names is a string; usually `bar_no` and `weight`, as in
//! `allot_extract.schema.json`, with `weight` already formatted by the
//! caller. Unknown extra keys are ignored.
//!
//! # Layout shape
//!
//! `template.xlsx_layout` is JSON text:
//!
//! ```json
//! { "columns": [ { "field": "<bar field name>", "header": "<header text>" }, ... ] }
//! ```
//!
//! `columns` is non-empty; each `field` is a non-empty string and each
//! `header` a string.
//!
//! # Output
//!
//! One worksheet named `Allotment`: row 1 holds the headers in layout order,
//! then one row per bar in model order. Every cell is plain text, exactly as
//! given: written as a string (so `=1+1` stays text, never a formula), with
//! no arithmetic, parsing, rounding, totals or styling.
//!
//! # Errors
//!
//! `RenderErr::Template` when `kind` or `template.kind` is not
//! `DocKind::Allotment`; when `xlsx_layout` is missing, not JSON, has no or
//! empty `columns` or a malformed column; when the model is not JSON or
//! breaks the model shape; when a bar lacks a column's field, or the field is
//! not a string; when a bar's `party` differs from the top-level `party`; and
//! on any rust_xlsxwriter error (e.g. a cell over 32,767 characters). Output
//! over [`MAX_BYTES`] is `RenderErr::TooLarge`. `RenderErr::Asset` is never
//! returned.
//!
//! # Integration
//!
//! The crate's one `impl Render` and the dispatch by `DocKind` (including
//! choosing between this xlsx and U1.31's PDF for `Allotment`) are left to
//! the wave integrator; [`render_allotment`] has `Render::render`'s shape so
//! it is called with no conversion.

use rust_xlsxwriter::{DocProperties, ExcelDateTime, Workbook, XlsxError};
use serde::Deserialize;
use serde_json::{Map, Value};
use toolaah_ports::{DocKind, RenderErr, Template};

/// Output cap for one allotment file: 10 MiB (04-lld/01-budgets-pure M15).
pub const MAX_BYTES: usize = 10 * 1024 * 1024;

/// The only worksheet's name.
const SHEET: &str = "Allotment";

/// `template.xlsx_layout`.
#[derive(Deserialize)]
struct Layout {
    columns: Vec<Column>,
}

/// One layout column.
#[derive(Deserialize)]
struct Column {
    field: String,
    header: String,
}

/// One party's allotment model.
#[derive(Deserialize)]
struct Model {
    party: String,
    bars: Vec<Map<String, Value>>,
}

/// Returns `bytes`, or `RenderErr::TooLarge` when they are over [`MAX_BYTES`].
pub fn cap(bytes: Vec<u8>) -> Result<Vec<u8>, RenderErr> {
    if bytes.len() > MAX_BYTES {
        Err(RenderErr::TooLarge)
    } else {
        Ok(bytes)
    }
}

/// Renders one party's allotment xlsx, as `Render::render` does for
/// `DocKind::Allotment` (FR-115). See the module docs for the shapes and
/// the error mapping.
pub fn render_allotment(
    kind: DocKind,
    model: &str,
    template: &Template,
) -> Result<Vec<u8>, RenderErr> {
    if kind != DocKind::Allotment || template.kind != DocKind::Allotment {
        return Err(RenderErr::Template);
    }
    let layout = template.xlsx_layout.as_deref().ok_or(RenderErr::Template)?;
    let layout: Layout = serde_json::from_str(layout).map_err(|_| RenderErr::Template)?;
    if layout.columns.is_empty() || layout.columns.iter().any(|c| c.field.is_empty()) {
        return Err(RenderErr::Template);
    }
    let model: Model = serde_json::from_str(model).map_err(|_| RenderErr::Template)?;
    if model.party.is_empty() || model.bars.is_empty() {
        return Err(RenderErr::Template);
    }
    let rows = model
        .bars
        .iter()
        .map(|bar| cells(bar, &model.party, &layout.columns))
        .collect::<Result<Vec<_>, _>>()?;
    let bytes = workbook(&layout.columns, &rows).map_err(|_| RenderErr::Template)?;
    cap(bytes)
}

/// One bar's cells in column order; the bar must belong to `party`.
fn cells<'a>(
    bar: &'a Map<String, Value>,
    party: &str,
    columns: &[Column],
) -> Result<Vec<&'a str>, RenderErr> {
    if text(bar, "party") != Some(party) {
        return Err(RenderErr::Template);
    }
    columns
        .iter()
        .map(|c| text(bar, &c.field).ok_or(RenderErr::Template))
        .collect()
}

/// The string value of `key`, if it is a JSON string.
fn text<'a>(bar: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    bar.get(key).and_then(Value::as_str)
}

/// Builds the workbook in memory: header row, then one text row per bar.
fn workbook(columns: &[Column], rows: &[Vec<&str>]) -> Result<Vec<u8>, XlsxError> {
    let created = ExcelDateTime::from_ymd(2000, 1, 1)?;
    let mut book = Workbook::new();
    book.set_properties(&DocProperties::new().set_creation_datetime(&created));
    let sheet = book.add_worksheet();
    sheet.set_name(SHEET)?;
    let headers = columns.iter().map(|c| c.header.as_str());
    for (r, values) in std::iter::once(headers.collect())
        .chain(rows.iter().cloned())
        .enumerate()
    {
        let r = u32::try_from(r).map_err(|_| XlsxError::RowColumnLimitError)?;
        for (c, value) in values.into_iter().enumerate() {
            let c = u16::try_from(c).map_err(|_| XlsxError::RowColumnLimitError)?;
            sheet.write_string(r, c, value)?;
        }
    }
    book.save_to_buffer()
}
