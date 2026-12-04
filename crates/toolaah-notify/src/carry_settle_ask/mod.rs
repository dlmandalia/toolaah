//! U2.56 M22 carry-or-settle ask text (FR-56, FR-158, FR-159, FR-162; 04-lld/10-delta-v053-txn.md
//! §3; 03-hld-modules §2 M22).
//!
//! Pure text builder for the OPEN `carry_settle` ask posted to LKS Delivery on a final short. The
//! delivery hook (`toolaah_delivery::carry_settle_ask`) builds the same text inside its F8 `outbox`
//! INSERT, from `trade.ref` and the short qty, so the two must stay equal for the same inputs. The
//! text is one `String` of at most 4096 bytes; every failure is a typed `VALIDATION` error with no
//! text (04-lld/01-budgets-core row M22). It never enqueues, writes, locks or commits anything.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::fmt::{self, Write};

use toolaah_ports::{Error, ErrorCode, FieldErr};
use toolaah_types::Qty;

/// Largest text M22 returns, in bytes (04-lld/01-budgets-core row M22).
const MAX_TEXT: usize = 4096;

/// `{q_no} Short on {trade_ref}: {qty} {unit}. Reply "{q_no} carry" or "{q_no} settle".`
///
/// The qty is the 1e-4 short trimmed of trailing zeros (`0.2`, `1.25`, `7`), integer maths only.
/// Inputs are trimmed. An empty `q_no`, `trade_ref` or `unit_code`, or a qty <= 0, is `VALIDATION`
/// on that field; a text over 4096 bytes is `VALIDATION` on `text`.
pub fn carry_settle_ask_text(
    q_no: &str,
    trade_ref: &str,
    short_qty: Qty,
    unit_code: &str,
) -> Result<String, Error> {
    let q = q_no.trim();
    if q.is_empty() {
        return Err(invalid("q_no", "required"));
    }
    let r = trade_ref.trim();
    if r.is_empty() {
        return Err(invalid("trade_ref", "required"));
    }
    let qty = short_qty.e4();
    if qty <= 0 {
        return Err(invalid("short_qty", "positive"));
    }
    let unit = unit_code.trim();
    if unit.is_empty() {
        return Err(invalid("unit_code", "required"));
    }
    let mut out = String::new();
    ask_text(&mut out, q, r, qty, unit).map_err(text_err)?;
    if out.len() > MAX_TEXT {
        return Err(invalid("text", "max_4096"));
    }
    Ok(out)
}

fn ask_text(out: &mut String, q: &str, r: &str, qty: i64, unit: &str) -> fmt::Result {
    write!(out, "{q} Short on {r}: ")?;
    push_e4(out, qty)?;
    write!(out, " {unit}. Reply \"{q} carry\" or \"{q} settle\".")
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
