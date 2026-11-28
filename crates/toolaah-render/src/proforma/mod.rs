//! U1.31 M15 proforma and allotment files, one delivery date per file (FR-93; 03-hld-modules §2 M15;
//! 04-lld/01-budgets-pure M15).
//!
//! The integrator calls [`render_proforma`] from the one `Render` impl for `DocKind::Proforma` and
//! `DocKind::Allotment`, once per delivery date. This unit never splits a model into several files.
//!
//! # Model shape
//!
//! The model is JSON text:
//!
//! ```json
//! { "delivery_date": "YYYY-MM-DD",
//!   "lines": [ { "delivery_date": "YYYY-MM-DD", ... }, ... ],
//!   ... }
//! ```
//!
//! `delivery_date` is `doc.delivery_date` (sql/0004), written as exactly 10 characters: 4 ASCII
//! digits, `-`, 2 digits, `-`, 2 digits. `lines` is a non-empty array of objects, and every line's
//! `delivery_date` is byte-equal to the top-level one. Other fields, at the top level or in lines,
//! are ignored here and reach the template only through the untouched model text. Money and every
//! other value pass through as given.
//!
//! # Check order
//!
//! The first failure is returned, and nothing before step f calls the compile step:
//!
//! a. `kind` is not `Proforma` or `Allotment`: `RenderErr::Template`.
//! b. `template.kind != kind`: `RenderErr::Template`.
//! c. `template.body_typst` is missing, empty or only whitespace: `RenderErr::Template`.
//! d. `model` is not a JSON value of the shape above: `RenderErr::Template`.
//! e. The one-date rule above fails: `RenderErr::Template`.
//! f. [`Compile::compile`] runs once; its error is returned unchanged, so `Asset(sha)` keeps its sha.
//! g. Empty output gives `RenderErr::Template`; more than [`MAX_OUTPUT_BYTES`] gives
//!    `RenderErr::TooLarge`.
//! h. Otherwise the compiled bytes are returned as produced.
//!
//! # Compile seam
//!
//! [`Compile`] takes the Typst source, the model text exactly as the caller gave it, and the
//! template's `asset_shas`. U1.29's Typst world implements it at integration and reports a missing
//! asset as `RenderErr::Asset(sha)`.

use serde_json::Value;
use toolaah_ports::{DocKind, RenderErr, Template};

/// Output cap for one rendered file: 10 MB (FR-93; 03-hld-modules §2 M15; 04-lld/01-budgets-pure M15).
pub const MAX_OUTPUT_BYTES: usize = 10 * 1024 * 1024;

/// Compiles a Typst template with a JSON model into PDF bytes (FR-93; 03-hld-modules §2 M15;
/// 04-lld/01-budgets-pure M15).
///
/// `source` is the template's `body_typst`, `model` the caller's model text unchanged, and
/// `assets` the template's `asset_shas`. A missing asset is `RenderErr::Asset(sha)`.
pub trait Compile {
    /// Compiles `source` with `model` and `assets` into document bytes.
    fn compile(&self, source: &str, model: &str, assets: &[[u8; 32]])
    -> Result<Vec<u8>, RenderErr>;
}

/// Renders one proforma or allotment file for one delivery date (FR-93; 03-hld-modules §2 M15;
/// 04-lld/01-budgets-pure M15).
///
/// The first three parameters and the result are those of `Render::render`. The checks run in the
/// order given in the module docs; on `Err` no bytes are returned.
#[rustfmt::skip] // keep the port-shaped signature on one line
pub fn render_proforma(kind: DocKind, model: &str, template: &Template, compile: &dyn Compile) -> Result<Vec<u8>, RenderErr> {
    if !matches!(kind, DocKind::Proforma | DocKind::Allotment) || template.kind != kind {
        return Err(RenderErr::Template);
    }
    let body = match template.body_typst.as_deref() {
        Some(body) if !body.trim().is_empty() => body,
        _ => return Err(RenderErr::Template),
    };
    check_one_date(model)?;
    let bytes = compile.compile(body, model, &template.asset_shas)?;
    if bytes.is_empty() {
        Err(RenderErr::Template)
    } else if bytes.len() > MAX_OUTPUT_BYTES {
        Err(RenderErr::TooLarge)
    } else {
        Ok(bytes)
    }
}

/// Checks the model shape and that every line has the top-level `delivery_date`.
fn check_one_date(model: &str) -> Result<(), RenderErr> {
    let value: Value = serde_json::from_str(model).map_err(|_| RenderErr::Template)?;
    let date = value
        .get("delivery_date")
        .and_then(Value::as_str)
        .filter(|date| is_iso_date(date))
        .ok_or(RenderErr::Template)?;
    let lines = value
        .get("lines")
        .and_then(Value::as_array)
        .filter(|lines| !lines.is_empty())
        .ok_or(RenderErr::Template)?;
    if lines
        .iter()
        .all(|line| line.get("delivery_date").and_then(Value::as_str) == Some(date))
    {
        Ok(())
    } else {
        Err(RenderErr::Template)
    }
}

/// `YYYY-MM-DD` by form only: 4 ASCII digits, `-`, 2 digits, `-`, 2 digits.
fn is_iso_date(date: &str) -> bool {
    date.len() == 10
        && date.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}
