#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing, clippy::float_arithmetic)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U2.63 M22 net ask texts for silver DO final sell-side nets (FR-163; 04-lld/12-delta-v061-txn2.md
//! §2, §4; 03-hld-modules §2 M22).
//!
//! Pure text builders for the OPEN net `carry_settle` ask (net short) and the OPEN `net_fix` ask
//! (net extra, or the price-diff fix after a pick), posted to LKS Delivery. The delivery pick
//! (`toolaah_delivery::net_ask`) builds the same `net_fix` text inside its F8 `outbox` INSERT, so
//! the two must stay equal for the same inputs. Each text is one `String` of at most 4096 bytes;
//! every failure is a typed `VALIDATION` error with no text (04-lld/01-budgets-core row M22). They
//! never enqueue, write, lock or commit anything. The qty is the 1e-4 base-unit qty trimmed of
//! trailing zeros, integer maths only.

use std::fmt::{self, Write};

use toolaah_ports::{Error, ErrorCode, FieldErr};
use toolaah_types::Qty;

/// Largest text M22 returns, in bytes (04-lld/01-budgets-core row M22).
const MAX_TEXT: usize = 4096;

/// `{q_no} Net short {qty} {unit}, {petis} peti. Reply "{q_no} carry" or "{q_no} settle".`
///
/// Inputs are trimmed. An empty `q_no` or `unit_code`, a qty <= 0 or petis <= 0 is `VALIDATION`
/// on that field; a text over 4096 bytes is `VALIDATION` on `text`.
pub fn net_carry_settle_ask_text(
    q_no: &str,
    short_qty: Qty,
    petis: i64,
    unit_code: &str,
) -> Result<String, Error> {
    let (q, qty, unit) = inputs(q_no, short_qty, petis, unit_code)?;
    finish(|out| {
        write!(out, "{q} Net short ")?;
        push_e4(out, qty)?;
        write!(
            out,
            " {unit}, {petis} peti. Reply \"{q} carry\" or \"{q} settle\"."
        )
    })
}

/// `{q_no} Net {extra|short} {qty} {unit}, {petis} peti. Reply to this message with MCX and
/// premium, e.g. "1,52,000 500".` `extra` picks the word.
///
/// Inputs are trimmed. An empty `q_no` or `unit_code`, a qty <= 0 or petis <= 0 is `VALIDATION`
/// on that field; a text over 4096 bytes is `VALIDATION` on `text`.
pub fn net_fix_ask_text(
    q_no: &str,
    qty: Qty,
    petis: i64,
    unit_code: &str,
    extra: bool,
) -> Result<String, Error> {
    let (q, qty, unit) = inputs(q_no, qty, petis, unit_code)?;
    let word = if extra { "extra" } else { "short" };
    finish(|out| {
        write!(out, "{q} Net {word} ")?;
        push_e4(out, qty)?;
        write!(
            out,
            " {unit}, {petis} peti. Reply to this message with MCX and premium, e.g. \"1,52,000 500\"."
        )
    })
}

/// Trimmed `q_no` and `unit_code` and the qty in 1e-4, each checked in argument order.
fn inputs<'a>(
    q_no: &'a str,
    qty: Qty,
    petis: i64,
    unit_code: &'a str,
) -> Result<(&'a str, i64, &'a str), Error> {
    let q = q_no.trim();
    if q.is_empty() {
        return Err(invalid("q_no", "required"));
    }
    let qty = qty.e4();
    if qty <= 0 {
        return Err(invalid("qty", "positive"));
    }
    if petis <= 0 {
        return Err(invalid("petis", "positive"));
    }
    let unit = unit_code.trim();
    if unit.is_empty() {
        return Err(invalid("unit_code", "required"));
    }
    Ok((q, qty, unit))
}

/// Writes the text and checks the M22 size cap.
fn finish(write: impl FnOnce(&mut String) -> fmt::Result) -> Result<String, Error> {
    let mut out = String::new();
    write(&mut out).map_err(text_err)?;
    if out.len() > MAX_TEXT {
        return Err(invalid("text", "max_4096"));
    }
    Ok(out)
}

/// Integer part, then `.` + the 1e-4 fraction without trailing zeros (none when zero). `v > 0`.
fn push_e4(out: &mut String, v: i64) -> fmt::Result {
    let abs = v.unsigned_abs();
    write!(out, "{}", abs / 10_000)?;
    let mut frac = abs % 10_000;
    if frac == 0 {
        return Ok(());
    }
    let mut width = 4;
    while frac.is_multiple_of(10) {
        frac /= 10;
        width -= 1;
    }
    write!(out, ".{frac:0width$}")
}

/// `fmt::Write` into a `String` does not fail; kept typed so no result is dropped.
fn text_err(_: fmt::Error) -> Error {
    invalid("text", "format")
}

fn invalid(path: &'static str, rule: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, "M22 text input is invalid");
    e.fields.push(FieldErr::new(path, rule));
    e
}
