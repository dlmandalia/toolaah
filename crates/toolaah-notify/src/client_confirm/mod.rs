//! U2.43 M22 client "Order Confirmed" text and enqueue (04-lld/07-delta-v038-confirm.md §2;
//! 06-delta-v032-data.md §2 B1, V12; FR-73, FR-130, FR-131).
//!
//! [`body`] builds the AMS body for a client trade, with the payable line on Client Buy only.
//! [`enqueue`] builds it once and writes one row per distinct saved number in one transaction,
//! or nothing when rows already exist for the trade. The outbox and the payable maths come in
//! through the traits below (ADR-024 R2); the real wiring is a later CR. Nothing here sends:
//! real sends stay off until Dipen approves (template: `client-booking-confirmation.md`).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::borrow::Cow;
use std::fmt::{self, Write};

use toolaah_ports::{Error, ErrorCode, FieldErr, Side};
use toolaah_types::{Money, Qty, TradeId};

/// Largest text M22 returns, in bytes (04-lld/01-budgets-core row M22).
const MAX_TEXT: usize = 4096;

/// Default payable wording; `<rate>` is the TDS percent, `<amount>` the whole-rupee payable (FR-131).
pub const DEFAULT_PAYABLE_WORDING: &str =
    "*RTGS PAYABLE AFTER TDS(<rate>) = APPROXIMATELY ₹<amount>*";

/// Metal of the booked product; fixes the rate unit and the bill unit (07-delta-v038 §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metal {
    /// Rates per 1 KG, quantity in kg with peti.
    Silver,
    /// Rates per 10 GM, quantity in grams, no peti.
    Gold,
}

/// IST wall-clock time of the confirmation (`Time:DD-MM-YY_hh:mm:ss AM/PM`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IstTime {
    /// Day of month, 1 to the month's length.
    pub day: u8,
    /// Month, 1-12.
    pub month: u8,
    /// Full year, 2000-2099; rendered as two digits.
    pub year: u16,
    /// Hour, 0-23.
    pub hour: u8,
    /// Minute, 0-59.
    pub minute: u8,
    /// Second, 0-59.
    pub second: u8,
}

/// Everything the body needs, read by the caller (07-delta-v038 §2 field rules).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientConfirmInput {
    /// Booking nickname or legal name.
    pub client_name: String,
    /// Product name from the Settings list (FR-134).
    pub product_name: String,
    /// Silver or gold.
    pub metal: Metal,
    /// MCX reference rate per booked unit, in paise.
    pub mcx_paise: Money,
    /// Signed premium per booked unit, in paise.
    pub premium_paise: Money,
    /// Quantity: kg for silver, grams for gold.
    pub qty: Qty,
    /// Entered peti count (silver); `None` gives ceil(kg / 30) (FR-125).
    pub peti: Option<u32>,
    /// Client side of the trade; Buy gets the payable line.
    pub side: Side,
    /// IST time of the confirmation.
    pub time: IstTime,
    /// Append ` (excl. GST)` after the Reference Rate (FR-138).
    pub excl_gst: bool,
    /// Payable wording with `<rate>` and `<amount>` (FR-131).
    pub payable_wording: String,
    /// TDS rate in parts per million (1000 = 0.1%).
    pub tds_ppm: u32,
}

/// Payable after TDS from a bill, same shape as U2.42 `payable` (06-delta-v032-data §2).
pub trait Payable {
    /// Error the payable maths returns.
    type Error;
    /// Payable in paise for `bill_paise` at `tds_ppm`.
    fn payable(&self, bill_paise: i64, tds_ppm: u32) -> Result<i64, Self::Error>;
}

/// One outbox row: one saved number of the client (FR-73).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfirmRow<'a> {
    /// Trade the confirmation is for; used for dedupe, never shown.
    pub trade_id: TradeId,
    /// Saved number, trimmed.
    pub to: &'a str,
    /// Text from [`body`].
    pub text: &'a str,
}

/// Outbox for the client confirmation, one transaction at a time (V12).
pub trait ConfirmOutbox {
    /// True when rows already exist for `trade_id`; called inside the open transaction.
    fn exists(&mut self, trade_id: TradeId) -> Result<bool, Error>;
    /// Opens the transaction.
    fn begin(&mut self) -> Result<(), Error>;
    /// Inserts one row in the open transaction.
    fn insert(&mut self, row: ConfirmRow<'_>) -> Result<(), Error>;
    /// Commits the open transaction.
    fn commit(&mut self) -> Result<(), Error>;
    /// Drops the open transaction; no row stays.
    fn rollback(&mut self);
}

/// Outcome of [`enqueue`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enqueued {
    /// This many rows were committed.
    Queued(usize),
    /// Rows already existed for the trade; nothing was written.
    AlreadyQueued,
}

/// "Order Confirmed" body (04-lld/07-delta-v038-confirm.md §2). Calls `payable` on Client Buy only.
pub fn body<P: Payable>(input: &ClientConfirmInput, payable: &P) -> Result<String, Error> {
    let client = input.client_name.trim();
    if client.is_empty() {
        return Err(invalid("client_name", "required"));
    }
    let product = input.product_name.trim();
    if product.is_empty() {
        return Err(invalid("product_name", "required"));
    }
    let buy = match input.side {
        Side::Buy => true,
        Side::Sell => false,
        _ => return Err(invalid("side", "unsupported")),
    };
    let qty = input.qty.e4();
    if qty <= 0 {
        return Err(invalid("qty", "positive"));
    }
    if input.peti == Some(0) {
        return Err(invalid("peti", "positive"));
    }
    check_time(&input.time)?;
    let payable_line = if buy {
        Some(payable_line(input, payable)?)
    } else {
        None
    };
    let mut out = String::new();
    body_text(
        &mut out,
        input,
        client,
        product,
        buy,
        payable_line.as_deref(),
    )
    .map_err(text_err)?;
    if out.len() > MAX_TEXT {
        return Err(invalid("text", "max_4096"));
    }
    Ok(out)
}

fn body_text(
    out: &mut String,
    input: &ClientConfirmInput,
    client: &str,
    product: &str,
    buy: bool,
    payable_line: Option<&str>,
) -> fmt::Result {
    let unit = match input.metal {
        Metal::Silver => "1 KG",
        Metal::Gold => "10 GM",
    };
    write!(
        out,
        "Order Confirmed:\n\n*Religo Ventures LLP*\n\nClient Name:  {client}\nProduct Name:  {product}\n"
    )?;
    out.push_str("Reference Rate (MCX):  *");
    push_inr(out, input.mcx_paise.paise())?;
    write!(out, " / {unit}*")?;
    if input.excl_gst {
        out.push_str(" (excl. GST)");
    }
    out.push_str("\nPremium:  *");
    push_inr(out, input.premium_paise.paise())?;
    write!(out, " / {unit}*\nProduct Quantity:  *")?;
    let qty = input.qty.e4();
    push_e4(out, qty)?;
    match input.metal {
        Metal::Silver => {
            let peti = match input.peti {
                Some(p) => i64::from(p),
                // qty > 0 here; ceil(kg / 30) with kg in 1e-4.
                None => (qty + 299_999) / 300_000,
            };
            write!(out, " Kg/ {peti} Peti*")?;
        }
        Metal::Gold => out.push_str(" GM*"),
    }
    let side = if buy { "Buy" } else { "Sell" };
    let t = &input.time;
    let (h12, half) = match t.hour {
        0 => (12, "AM"),
        1..=11 => (t.hour, "AM"),
        12 => (12, "PM"),
        h => (h - 12, "PM"),
    };
    write!(
        out,
        "\nBuy/Sell Type:  {side}\n\nTime:{:02}-{:02}-{:02}_{h12:02}:{:02}:{:02} {half}",
        t.day,
        t.month,
        t.year % 100,
        t.minute,
        t.second
    )?;
    if let Some(line) = payable_line {
        write!(out, "\n\n{line}")?;
    }
    out.push_str("\n\nThank You & Regards,\nReligo Ventures LLP");
    Ok(())
}

/// Payable line: bill = (MCX + premium) x booked units, then the wording with rate and amount.
fn payable_line<P: Payable>(input: &ClientConfirmInput, payable: &P) -> Result<String, Error> {
    let net = i128::from(input.mcx_paise.paise()) + i128::from(input.premium_paise.paise());
    // Qty is in 1e-4 units; silver bills per kg, gold per 10 GM.
    let per = match input.metal {
        Metal::Silver => 10_000,
        Metal::Gold => 100_000,
    };
    let bill = round_div(net * i128::from(input.qty.e4()), per);
    let bill = i64::try_from(bill).map_err(|_| invalid("payable", "overflow"))?;
    let paid = payable
        .payable(bill, input.tds_ppm)
        .map_err(|_| invalid("payable", "invalid"))?;
    let mut rate = String::new();
    push_e4(&mut rate, i64::from(input.tds_ppm)).map_err(text_err)?;
    rate.push('%');
    let mut amount = String::new();
    let rupees = round_div(i128::from(paid), 100);
    if rupees < 0 {
        amount.push('-');
    }
    push_indian(&mut amount, rupees.unsigned_abs());
    Ok(input
        .payable_wording
        .replace("<rate>", &rate)
        .replace("<amount>", &amount))
}

/// `n / d` for `d > 0`, halves away from zero.
fn round_div(n: i128, d: i128) -> i128 {
    let half = d / 2;
    if n < 0 {
        (n - half) / d
    } else {
        (n + half) / d
    }
}

fn check_time(t: &IstTime) -> Result<(), Error> {
    if !(2000..=2099).contains(&t.year) {
        return Err(invalid("time.year", "range"));
    }
    let days = match t.month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if t.year.is_multiple_of(4) => 29,
        2 => 28,
        _ => return Err(invalid("time.month", "range")),
    };
    if t.day == 0 || t.day > days {
        return Err(invalid("time.day", "range"));
    }
    if t.hour > 23 {
        return Err(invalid("time.hour", "range"));
    }
    if t.minute > 59 {
        return Err(invalid("time.minute", "range"));
    }
    if t.second > 59 {
        return Err(invalid("time.second", "range"));
    }
    Ok(())
}

/// Builds the text once and writes one row per distinct trimmed number in one transaction (V12).
/// Rows already there for `trade_id`: nothing written, [`Enqueued::AlreadyQueued`]. Any outbox error
/// rolls back and is returned.
pub fn enqueue<P: Payable, O: ConfirmOutbox>(
    trade_id: TradeId,
    input: &ClientConfirmInput,
    numbers: &[&str],
    payable: &P,
    outbox: &mut O,
) -> Result<Enqueued, Error> {
    // Numbers are checked first so a blank one fails before the payable call.
    let mut tos: Vec<&str> = Vec::new();
    for (i, n) in numbers.iter().enumerate() {
        let to = n.trim();
        if to.is_empty() {
            return Err(invalid(format!("numbers[{i}]"), "required"));
        }
        if !tos.contains(&to) {
            tos.push(to);
        }
    }
    let text = body(input, payable)?;
    if tos.is_empty() {
        return Ok(Enqueued::Queued(0));
    }
    outbox.begin()?;
    match insert_all(trade_id, &tos, &text, outbox) {
        Ok(Enqueued::AlreadyQueued) => {
            outbox.rollback();
            Ok(Enqueued::AlreadyQueued)
        }
        Ok(done) => match outbox.commit() {
            Ok(()) => Ok(done),
            Err(e) => {
                outbox.rollback();
                Err(e)
            }
        },
        Err(e) => {
            outbox.rollback();
            Err(e)
        }
    }
}

fn insert_all<O: ConfirmOutbox>(
    trade_id: TradeId,
    tos: &[&str],
    text: &str,
    outbox: &mut O,
) -> Result<Enqueued, Error> {
    if outbox.exists(trade_id)? {
        return Ok(Enqueued::AlreadyQueued);
    }
    for to in tos {
        outbox.insert(ConfirmRow { trade_id, to, text })?;
    }
    Ok(Enqueued::Queued(tos.len()))
}

/// Sign + `₹` + Indian-comma rupees, then `.` + 2 paise digits only when not whole.
fn push_inr(out: &mut String, paise: i64) -> fmt::Result {
    if paise < 0 {
        out.push('-');
    }
    out.push('₹');
    let abs = paise.unsigned_abs();
    push_indian(out, u128::from(abs / 100));
    if !abs.is_multiple_of(100) {
        write!(out, ".{:02}", abs % 100)?;
    }
    Ok(())
}

/// Indian digit grouping: last three digits, then groups of two (`15,07,96,513`).
fn push_indian(out: &mut String, v: u128) {
    let digits = v.to_string();
    let len = digits.len();
    for (i, c) in digits.chars().enumerate() {
        let left = len - i;
        if i > 0 && left >= 3 && left % 2 == 1 {
            out.push(',');
        }
        out.push(c);
    }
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

/// `fmt::Write` into a `String` does not fail; kept typed so no result is dropped.
fn text_err(_: fmt::Error) -> Error {
    invalid("text", "format")
}

fn invalid(path: impl Into<Cow<'static, str>>, rule: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, "M22 client confirm input is invalid");
    e.fields.push(FieldErr::new(path, rule));
    e
}
