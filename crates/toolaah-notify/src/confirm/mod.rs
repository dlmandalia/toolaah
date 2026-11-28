//! U1.49 M22 confirm texts; owned by U1.49 (03-hld-modules §2 M22; 02-prd-channels FR-73, FR-88).
//!
//! Pure text builders, called before the outbox enqueue: the trade confirmation and one copy per
//! saved number (FR-73), the fixed group note per error code (04-lld/00-error-codes §3), and the
//! accountant note for an invoiced bar edit or swap (FR-88). Every text is built into one `String`
//! of at most 4096 bytes; every failure is a typed `VALIDATION` error with no text (04-lld
//! 01-budgets-core row M22). `impl Notify` and `file_send` live with the wave integrator and U1.50.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::borrow::Cow;
use std::fmt::{self, Write};

use toolaah_ports::{Error, ErrorCode, FieldErr, Side, Trade};

/// Largest text M22 returns, in bytes (04-lld/01-budgets-core row M22).
const MAX_TEXT: usize = 4096;

/// One confirmation to one saved number of the party (02-prd-channels FR-73).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmMsg {
    /// Saved number, trimmed (FR-73).
    pub to: String,
    /// Confirmation text from [`confirmation`] (FR-73).
    pub text: String,
}

/// Kind of change to an invoiced bar (02-prd-channels FR-88).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BarChangeKind {
    /// The bar was edited in place (FR-88).
    Edit,
    /// The bar was swapped for another bar (FR-88).
    Swap,
}

/// An edit or swap of a bar that is already invoiced (02-prd-channels FR-88).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvoicedBarChange {
    /// Ref of the trade the bar is allotted to (FR-88).
    pub trade_ref: String,
    /// Edit or swap (FR-88).
    pub kind: BarChangeKind,
    /// `bar_no` of the invoiced bar (FR-88).
    pub old_bar_no: String,
    /// `bar_no` of the replacement bar; set for a swap only (FR-88).
    pub new_bar_no: Option<String>,
}

/// Confirmation text for a saved trade; same types as `Notify::confirmation` (02-prd-channels FR-73).
pub fn confirmation(trade: &Trade) -> Result<String, Error> {
    let r = trade.r#ref.trim();
    if r.is_empty() {
        return Err(invalid("ref", "required"));
    }
    let qty = trade.qty.value.e4();
    if qty <= 0 {
        return Err(invalid("qty.value", "positive"));
    }
    let unit = trade.qty.unit_code.trim();
    if unit.is_empty() {
        return Err(invalid("qty.unit_code", "required"));
    }
    let (verb, prep) = match trade.side {
        Side::Buy => ("buy", "from"),
        Side::Sell => ("sell", "to"),
        _ => return Err(invalid("side", "unsupported")),
    };
    let mut out = String::new();
    confirmation_text(&mut out, trade, r, qty, unit, verb, prep).map_err(text_err)?;
    capped(out)
}

fn confirmation_text(
    out: &mut String,
    trade: &Trade,
    r: &str,
    qty: i64,
    unit: &str,
    verb: &str,
    prep: &str,
) -> fmt::Result {
    out.push_str("Trade confirmed: we ");
    out.push_str(verb);
    out.push(' ');
    push_e4(out, qty)?;
    write!(out, " {unit} {prep} you.\nRef: {r}")?;
    let rupees = [
        ("Premium: ", trade.premium_paise),
        ("MCX: ", trade.mcx_paise),
        ("GST-incl price: ", trade.gst_incl_price_paise),
        ("Duty per unit: ", trade.duty_inr_per_unit_paise),
    ];
    for (label, m) in rupees {
        if let Some(m) = m {
            out.push('\n');
            out.push_str(label);
            push_rs(out, m.paise())?;
        }
    }
    let decimals = [
        ("Spot: USD ", trade.spot_usd_oz_e4, "/oz"),
        ("Spot premium: USD ", trade.spot_prem_usd_oz_e4, "/oz"),
        ("USD/INR: ", trade.fx_usd_inr_e4, ""),
    ];
    for (label, v, suffix) in decimals {
        if let Some(v) = v {
            out.push('\n');
            out.push_str(label);
            push_e4(out, v)?;
            out.push_str(suffix);
        }
    }
    Ok(())
}

/// One confirmation per distinct saved number, in first-seen order (02-prd-channels FR-73).
pub fn confirmations(trade: &Trade, numbers: &[&str]) -> Result<Vec<ConfirmMsg>, Error> {
    let text = confirmation(trade)?;
    let mut msgs: Vec<ConfirmMsg> = Vec::new();
    for (i, n) in numbers.iter().enumerate() {
        let to = n.trim();
        if to.is_empty() {
            return Err(invalid(format!("numbers[{i}]"), "required"));
        }
        if !msgs.iter().any(|m| m.to == to) {
            msgs.push(ConfirmMsg {
                to: to.to_owned(),
                text: text.clone(),
            });
        }
    }
    Ok(msgs)
}

/// Fixed group-note text for an error code; WA never shows the code (04-lld/00-error-codes §3).
pub fn group_note(code: ErrorCode) -> Result<String, Error> {
    let text = match code {
        ErrorCode::Validation => "Some details are missing or wrong. Please check and send again.",
        ErrorCode::Ambiguous => "This can be read two ways. Please answer the question asked.",
        ErrorCode::NotFound => "That item was not found. Please check the ref.",
        ErrorCode::PayloadTooLarge => "The file is too large. Please send a file under 10 MB.",
        ErrorCode::Unauthorized => "This message could not be accepted. Please tell the admin.",
        ErrorCode::PreconditionRequired => "Please open the latest version and edit again.",
        ErrorCode::VersionStale => {
            "Someone changed this just now. Please check the latest version and send again."
        }
        ErrorCode::DuplicateHeld => {
            "This looks like a repeat of an earlier trade. Please confirm before it is saved."
        }
        ErrorCode::BarAllocated => "That bar is already allotted to another trade.",
        ErrorCode::WeightTolerance => {
            "The bar weight is outside the allowed range for this commodity."
        }
        ErrorCode::ReleasedLocked => {
            "This cannot be changed because part of it is already delivered."
        }
        ErrorCode::BlockedDo => "The DO cannot go ahead: a check or pack part is missing.",
        ErrorCode::SeriesConflict => "That number is already used. Please use the next number.",
        ErrorCode::ClaimLeaseLost => "This message is already being handled. No change was made.",
        ErrorCode::QuorumLost => {
            "The system cannot save right now. It will retry; nothing was saved."
        }
        ErrorCode::AiExhausted => {
            "The message could not be read. Please answer the question asked."
        }
        ErrorCode::Deadline => "This took too long and was not saved. Please send again.",
        ErrorCode::Busy => "The system is busy. It will retry shortly.",
        ErrorCode::RetryExhausted => "This could not be saved. Please send again.",
        ErrorCode::Held => "This is not confirmed yet. Please wait for the confirmation.",
        ErrorCode::Internal => "Something went wrong and nothing was saved. Please tell the admin.",
        _ => "Something went wrong. Please check the screen.",
    };
    let mut out = String::with_capacity(text.len());
    out.push_str(text);
    Ok(out)
}

/// Accountant note in the WA group for an invoiced bar edit or swap (02-prd-channels FR-88).
pub fn accountant_note(change: &InvoicedBarChange) -> Result<String, Error> {
    let r = change.trade_ref.trim();
    if r.is_empty() {
        return Err(invalid("trade_ref", "required"));
    }
    let old = change.old_bar_no.trim();
    if old.is_empty() {
        return Err(invalid("old_bar_no", "required"));
    }
    let new = change.new_bar_no.as_deref().map(str::trim);
    let mut out = String::new();
    match (&change.kind, new) {
        (BarChangeKind::Swap, Some(new)) if !new.is_empty() => write!(
            out,
            "Accountant: invoiced bar {old} on trade {r} was swapped for bar {new}. \
             Please correct the invoice."
        ),
        (BarChangeKind::Swap, _) => return Err(invalid("new_bar_no", "required")),
        (BarChangeKind::Edit, None) => write!(
            out,
            "Accountant: invoiced bar {old} on trade {r} was edited. Please correct the invoice."
        ),
        (BarChangeKind::Edit, Some(_)) => return Err(invalid("new_bar_no", "not_allowed")),
    }
    .map_err(text_err)?;
    capped(out)
}

/// `Rs ` + sign + whole rupees + `.` + 2 paise digits, integer maths only.
fn push_rs(out: &mut String, paise: i64) -> fmt::Result {
    let sign = if paise < 0 { "-" } else { "" };
    let abs = paise.unsigned_abs();
    write!(out, "Rs {sign}{}.{:02}", abs / 100, abs % 100)
}

/// Sign + integer part, then `.` + the 1e-4 fraction without trailing zeros (none when zero).
fn push_e4(out: &mut String, v: i64) -> fmt::Result {
    let sign = if v < 0 { "-" } else { "" };
    let abs = v.unsigned_abs();
    write!(out, "{sign}{}", abs / 10_000)?;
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

/// Returns the text, or `VALIDATION` `text`/`max_4096` when it is over the cap; never cut short.
fn capped(out: String) -> Result<String, Error> {
    if out.len() > MAX_TEXT {
        return Err(invalid("text", "max_4096"));
    }
    Ok(out)
}

/// `fmt::Write` into a `String` does not fail; kept typed so no result is dropped.
fn text_err(_: fmt::Error) -> Error {
    invalid("text", "format")
}

fn invalid(path: impl Into<Cow<'static, str>>, rule: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, "M22 text input is invalid");
    e.fields.push(FieldErr::new(path, rule));
    e
}
