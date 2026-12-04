//! U2.59 (M22): allocation-weight message body, peti and gold (FR-160, FR-161;
//! 04-lld/11-delta-v057-data.md §2–§3, 04-lld/11-delta-v057-api.md §1).
//! Pure: no I/O, clock, DB or port calls; all maths in 1e-4 integers. Every failure is
//! `VALIDATION` with no output.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::fmt::{self, Write as _};

use toolaah_ports::{Error, ErrorCode};
use toolaah_types::Qty;

/// Text cap for every built string (04-lld/01-budgets-core.md row M22).
const MAX_TEXT: usize = 4096;

/// What a party booked (FR-160; 04-lld/11-delta-v057-data.md §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Booked {
    /// Peti count; booked = count × stamped `package_qty` (peti only).
    Peti(u32),
    /// Booked quantity in 1e-4 (gold only, no peti multiply).
    Qty(Qty),
}

/// One allotted bar and its actual weight (FR-161; 04-lld/11-delta-v057-data.md §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocBar<'a> {
    /// The bar number shown on the per-bar line.
    pub bar_no: &'a str,
    /// Actual weight in 1e-4.
    pub weight: Qty,
}

/// One party's booking and allotted bars (FR-160; 04-lld/11-delta-v057-data.md §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocParty<'a> {
    /// The party's display name, printed trimmed.
    pub party_name: &'a str,
    /// What the party booked.
    pub booked: Booked,
    /// The party's bars, in print order; actual is their sum.
    pub bars: &'a [AllocBar<'a>],
}

/// The allocation to render (FR-160, FR-161; 04-lld/11-delta-v057-data.md §2–§3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocWeightInput<'a> {
    /// The allocation's stamped `package_qty` (CR-036); `Some` means peti, `None` means gold.
    pub package_qty: Option<Qty>,
    /// The parties, in print order.
    pub parties: &'a [AllocParty<'a>],
}

fn invalid(detail: &'static str) -> Error {
    Error::new(ErrorCode::Validation, detail)
}

fn overflow() -> Error {
    invalid("alloc_weight: arithmetic overflow")
}

fn fmt_err(_: fmt::Error) -> Error {
    invalid("alloc_weight: text could not be built")
}

/// Prints a 1e-4 integer trimmed: `60`, `60.4`, `30.25` (04-lld/11-delta-v057-data.md §3, m6).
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

/// Prints a 1e-4 diff signed with exactly 2 dp, rounded half away from zero in integers;
/// ASCII `-`, and no sign on `0.00` (FR-161).
fn push_diff(out: &mut String, v: i64) -> fmt::Result {
    // |v| <= 2^63, so adding 50 cannot overflow u64.
    let cents = (v.unsigned_abs() + 50) / 100;
    let sign = match (cents, v > 0) {
        (0, _) => "",
        (_, true) => "+",
        (_, false) => "-",
    };
    write!(out, "{sign}{}.{:02}", cents / 100, cents % 100)
}

fn party_line(
    out: &mut String,
    party: &AllocParty<'_>,
    package_qty: Option<Qty>,
) -> Result<(), Error> {
    let name = party.party_name.trim();
    if name.is_empty() {
        return Err(invalid("alloc_weight: party_name is blank"));
    }
    let booked = match (party.booked, package_qty) {
        (Booked::Peti(0), _) => return Err(invalid("alloc_weight: peti count must be > 0")),
        (Booked::Peti(n), Some(pkg)) => pkg.e4().checked_mul(i64::from(n)).ok_or_else(overflow)?,
        (Booked::Qty(q), None) if q.e4() <= 0 => {
            return Err(invalid("alloc_weight: booked qty must be > 0"));
        }
        (Booked::Qty(q), None) => q.e4(),
        (Booked::Peti(_), None) => {
            return Err(invalid("alloc_weight: peti booking without package_qty"));
        }
        (Booked::Qty(_), Some(_)) => {
            return Err(invalid("alloc_weight: qty booking with package_qty"));
        }
    };
    let mut actual = Qty::from_e4(0);
    for bar in party.bars {
        if bar.bar_no.trim().is_empty() {
            return Err(invalid("alloc_weight: bar_no is blank"));
        }
        if bar.weight.e4() <= 0 {
            return Err(invalid("alloc_weight: bar weight must be > 0"));
        }
        actual = actual.checked_add(bar.weight).map_err(|_| overflow())?;
    }
    let actual = actual.e4();

    out.push_str(name);
    out.push_str(": ");
    if let Booked::Peti(n) = party.booked {
        write!(out, "{n} peti, ").map_err(fmt_err)?;
    }
    out.push_str("booked ");
    push_e4(out, booked).map_err(fmt_err)?;
    out.push_str(", actual ");
    push_e4(out, actual).map_err(fmt_err)?;
    // Sign rule (FR-160): the token carries the sign, the qty is always unsigned.
    let delta = actual.checked_sub(booked).ok_or_else(overflow)?;
    let magnitude = delta.checked_abs().ok_or_else(overflow)?;
    if delta != 0 {
        out.push_str(if delta > 0 { ", EXTRA " } else { ", SHORT " });
        push_e4(out, magnitude).map_err(fmt_err)?;
    }
    if let Some(pkg) = package_qty {
        for bar in party.bars {
            out.push_str("\n  ");
            out.push_str(bar.bar_no.trim());
            out.push(' ');
            push_e4(out, bar.weight.e4()).map_err(fmt_err)?;
            out.push(' ');
            let diff = bar.weight.checked_sub(pkg).map_err(|_| overflow())?;
            push_diff(out, diff.e4()).map_err(fmt_err)?;
        }
    }
    Ok(())
}

/// The allocation-weight message body (FR-160, FR-161; 04-lld/11-delta-v057-data.md §2–§3,
/// 04-lld/11-delta-v057-api.md §1). Peti if and only if `package_qty` is `Some`: each party
/// line shows the peti count, booked, actual and `EXTRA`/`SHORT` with an unsigned qty, then
/// one signed 2-dp diff line per bar. Gold shows only booked, actual and `EXTRA`/`SHORT`.
/// Lines are joined with `\n`; the text is never cut short past 4096 bytes.
pub fn alloc_weight_body(input: &AllocWeightInput<'_>) -> Result<String, Error> {
    if input.parties.is_empty() {
        return Err(invalid("alloc_weight: parties is empty"));
    }
    if input.package_qty.is_some_and(|q| q.e4() <= 0) {
        return Err(invalid("alloc_weight: package_qty must be > 0"));
    }
    let mut text = String::new();
    for (i, party) in input.parties.iter().enumerate() {
        if i > 0 {
            text.push('\n');
        }
        party_line(&mut text, party, input.package_qty)?;
    }
    if text.len() > MAX_TEXT {
        return Err(invalid("alloc_weight: text is over 4096 bytes"));
    }
    Ok(text)
}
