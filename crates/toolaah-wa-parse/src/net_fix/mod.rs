#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing, clippy::float_arithmetic)]
//! U2.63 (M23): the FR-163 `net_fix` reply, `<MCX> <PREM>` in rupees, bound to the OPEN `net_fix`
//! ask by WA quote (04-lld/12-delta-v061-api.md §5; 12-delta-v061-txn2.md §2). An accepted reply
//! gives `fix_mcx_p`, `fix_prem_p` and `fix_rate_p = mcx + prem` in integer paise; anything else is
//! 2032 `NET_FIX_INVALID`, HTTP 400, with a fixed help text and no claim or transaction (api §1).
//!
//! Grammar: ASCII, at most 64 bytes, outer whitespace ignored, exactly two tokens split by spaces or
//! tabs. MCX is whole rupees as plain digits (no leading zero) or in canonical Indian grouping
//! (`1,52,000`), with an optional `.dd` paise part, above 0. PREM has the same amount format with an
//! optional `+` or `-` and may be 0. Each part fits in ±1e9 paise and `1 <= rate <= 1e9` paise (the
//! 0214 `fix_rate_p` CHECK). No float anywhere.
//!
//! Pure: no I/O, clock, global state or panics, and only `std` and `toolaah_types`, so
//! `toolaah-core-bin` `wire/net_fix.rs` compiles this same file with `#[path]`.

use toolaah_types::Money;

/// The 2032 code number (04-lld/12-delta-v061-api.md §1).
pub const CODE_NUM: u16 = 2032;
/// The 2032 code name.
pub const CODE: &str = "NET_FIX_INVALID";
/// The HTTP status of a 2032 reject.
pub const HTTP_STATUS: u16 = 400;
/// The help text of every 2032 reject; fixed, so it never echoes the input.
pub const HELP_TEXT: &str =
    "Reply to the ask with the MCX rate and the premium in rupees, e.g. \"1,52,000 500\".";

/// Longest reply looked at; anything longer is rejected before other work.
const MAX_TEXT_BYTES: usize = 64;
/// Largest absolute part and largest rate, in paise (the 0214 `fix_rate_p` CHECK bound).
const MAX_PAISE: i64 = 1_000_000_000;

/// One accepted fix reply, in integer paise; `rate = mcx + prem`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetFix {
    pub mcx: Money,
    pub prem: Money,
    pub rate: Money,
}

/// The M23 module error for this unit (04-lld/00-error-codes §1): `Copy`, no heap fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetFixErr {
    /// Not `<MCX> <PREM>` within bounds: 2032.
    Invalid,
}

impl NetFixErr {
    /// 2032.
    pub const fn code_num(self) -> u16 {
        CODE_NUM
    }

    /// `NET_FIX_INVALID`.
    pub const fn code(self) -> &'static str {
        CODE
    }

    /// 400.
    pub const fn http_status(self) -> u16 {
        HTTP_STATUS
    }

    /// The fixed [`HELP_TEXT`].
    pub const fn help_text(self) -> &'static str {
        HELP_TEXT
    }
}

/// Reads `<MCX> <PREM>`; anything else is `Invalid`.
pub fn parse_net_fix(text: &str) -> Result<NetFix, NetFixErr> {
    use NetFixErr::Invalid;
    if text.len() > MAX_TEXT_BYTES || !text.is_ascii() {
        return Err(Invalid);
    }
    let text = text.trim_matches(|c: char| c.is_ascii_whitespace());
    let mut words = text.split([' ', '\t']).filter(|w| !w.is_empty());
    let (Some(mcx), Some(prem), None) = (words.next(), words.next(), words.next()) else {
        return Err(Invalid);
    };
    let mcx = parse_amount(mcx)?;
    if mcx <= 0 {
        return Err(Invalid);
    }
    let prem = match prem.as_bytes().first() {
        Some(b'+') => parse_amount(prem.get(1..).ok_or(Invalid)?)?,
        Some(b'-') => -parse_amount(prem.get(1..).ok_or(Invalid)?)?,
        _ => parse_amount(prem)?,
    };
    let rate = mcx.checked_add(prem).ok_or(Invalid)?;
    if !(1..=MAX_PAISE).contains(&rate) {
        return Err(Invalid);
    }
    Ok(NetFix {
        mcx: Money::from_paise(mcx),
        prem: Money::from_paise(prem),
        rate: Money::from_paise(rate),
    })
}

/// Whole rupees (plain digits or canonical Indian grouping) and an optional `.dd`, as paise in
/// `0..=MAX_PAISE`. Integers only.
fn parse_amount(word: &str) -> Result<i64, NetFixErr> {
    use NetFixErr::Invalid;
    let (whole, frac) = match word.split_once('.') {
        Some((whole, frac)) if frac.len() == 2 => (whole, digits(frac)?),
        Some(_) => return Err(Invalid),
        None => (word, 0),
    };
    let rupees = if whole.contains(',') {
        grouped(whole)?
    } else {
        if whole.len() > 1 && whole.starts_with('0') {
            return Err(Invalid);
        }
        digits(whole)?
    };
    let paise = rupees
        .checked_mul(100)
        .and_then(|p| p.checked_add(frac))
        .ok_or(Invalid)?;
    if paise > MAX_PAISE {
        return Err(Invalid);
    }
    Ok(paise)
}

/// Canonical Indian grouping: a leading group of 1 or 2 digits (not starting with 0), then groups
/// of exactly 2 digits, then the last 3.
fn grouped(whole: &str) -> Result<i64, NetFixErr> {
    use NetFixErr::Invalid;
    let mut groups = whole.split(',').peekable();
    let first = groups.next().ok_or(Invalid)?;
    if first.len() > 2 || first.starts_with('0') {
        return Err(Invalid);
    }
    let mut rupees = digits(first)?;
    while let Some(group) = groups.next() {
        let (len, scale) = match groups.peek() {
            Some(_) => (2, 100),
            None => (3, 1000),
        };
        if group.len() != len {
            return Err(Invalid);
        }
        rupees = rupees
            .checked_mul(scale)
            .and_then(|r| r.checked_add(digits(group).ok()?))
            .ok_or(Invalid)?;
    }
    Ok(rupees)
}

/// A non-empty run of ASCII digits as `i64`, or `Invalid` (also on overflow).
fn digits(s: &str) -> Result<i64, NetFixErr> {
    if s.is_empty() {
        return Err(NetFixErr::Invalid);
    }
    s.bytes().try_fold(0_i64, |acc, b| {
        if !b.is_ascii_digit() {
            return Err(NetFixErr::Invalid);
        }
        acc.checked_mul(10)
            .and_then(|a| a.checked_add(i64::from(b - b'0')))
            .ok_or(NetFixErr::Invalid)
    })
}
