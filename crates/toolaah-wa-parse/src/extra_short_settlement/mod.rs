//! U2.60 (M23): FR-162 Extra / Short Settlement text, accepted only as one of the three templates
//! (04-lld/11-delta-v057-data §3-4); every other text is 2029 `EXTRA_SHORT_SETTLEMENT_INVALID`,
//! HTTP 400, 0 event, 0 write (04-lld/11-delta-v057-api §3, 04-lld/00-error-codes-2 line 21).
//!
//! Pure: no I/O, clock, global state or panics, and only `std` and `toolaah_types`, so
//! `toolaah-core-bin` `wire/extra_short_settlement.rs` compiles this same file with `#[path]`.

use toolaah_types::Money;

/// The 2029 code number (04-lld/00-error-codes-2 line 21).
pub const CODE_NUM: u16 = 2029;
/// The 2029 code name.
pub const CODE: &str = "EXTRA_SHORT_SETTLEMENT_INVALID";
/// The HTTP status of a 2029 reject.
pub const HTTP_STATUS: u16 = 400;

/// Longest text looked at; anything longer is rejected before other work.
const MAX_TEXT_BYTES: usize = 256;
/// Longest invoice number token.
const MAX_INVOICE_CHARS: usize = 32;

/// The three FR-162 settlement kinds (04-lld/11-delta-v057-data §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettlementKind {
    /// `Extra billed @{rate} inv {N}`.
    ExtraBilled,
    /// `Short carry fwd`.
    ShortCarryFwd,
    /// `Short price diff @{rate}`.
    ShortPriceDiff,
}

impl SettlementKind {
    /// The stored kind name.
    pub const fn as_str(self) -> &'static str {
        match self {
            SettlementKind::ExtraBilled => "EXTRA_BILLED",
            SettlementKind::ShortCarryFwd => "SHORT_CARRY_FWD",
            SettlementKind::ShortPriceDiff => "SHORT_PRICE_DIFF",
        }
    }
}

/// One accepted settlement; `invoice_no` borrows from the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtraShortSettlement<'a> {
    pub kind: SettlementKind,
    pub rate: Option<Money>,
    pub invoice_no: Option<&'a str>,
}

/// The M23 module error for this unit (04-lld/00-error-codes §1): `Copy`, no heap fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtraShortSettlementErr {
    /// Not one of the three templates: 2029.
    Invalid,
}

impl ExtraShortSettlementErr {
    /// 2029.
    pub const fn code_num(self) -> u16 {
        CODE_NUM
    }

    /// `EXTRA_SHORT_SETTLEMENT_INVALID`.
    pub const fn code(self) -> &'static str {
        CODE
    }

    /// 400.
    pub const fn http_status(self) -> u16 {
        HTTP_STATUS
    }
}

/// Reads one of the three FR-162 templates: ASCII case-insensitive, outer ASCII whitespace
/// ignored, runs of spaces or tabs between words count as one. Anything else is `Invalid`.
pub fn parse_extra_short_settlement(
    text: &str,
) -> Result<ExtraShortSettlement<'_>, ExtraShortSettlementErr> {
    use ExtraShortSettlementErr::Invalid;
    if text.len() > MAX_TEXT_BYTES || !text.is_ascii() {
        return Err(Invalid);
    }
    let mut words = text
        .trim_matches(|c: char| c.is_ascii_whitespace())
        .split([' ', '\t'])
        .filter(|w| !w.is_empty());
    // The longest template has five words; a sixth is always an extra part.
    let found = [
        words.next(),
        words.next(),
        words.next(),
        words.next(),
        words.next(),
    ];
    if words.next().is_some() {
        return Err(Invalid);
    }
    let is = |word: &str, want: &str| word.eq_ignore_ascii_case(want);
    match found {
        [Some(a), Some(b), Some(rate), Some(c), Some(n)]
            if is(a, "extra") && is(b, "billed") && is(c, "inv") =>
        {
            Ok(ExtraShortSettlement {
                kind: SettlementKind::ExtraBilled,
                rate: Some(parse_rate(rate)?),
                invoice_no: Some(parse_invoice_no(n)?),
            })
        }
        [Some(a), Some(b), Some(c), None, None]
            if is(a, "short") && is(b, "carry") && is(c, "fwd") =>
        {
            Ok(ExtraShortSettlement {
                kind: SettlementKind::ShortCarryFwd,
                rate: None,
                invoice_no: None,
            })
        }
        [Some(a), Some(b), Some(c), Some(rate), None]
            if is(a, "short") && is(b, "price") && is(c, "diff") =>
        {
            Ok(ExtraShortSettlement {
                kind: SettlementKind::ShortPriceDiff,
                rate: Some(parse_rate(rate)?),
                invoice_no: None,
            })
        }
        _ => Err(Invalid),
    }
}

/// `@` then whole rupees in canonical Indian grouping, optional `.dd` paise; positive, in `i64`
/// paise, integers only.
fn parse_rate(word: &str) -> Result<Money, ExtraShortSettlementErr> {
    use ExtraShortSettlementErr::Invalid;
    let amount = word.strip_prefix('@').ok_or(Invalid)?;
    let (whole, frac) = match amount.split_once('.') {
        Some((whole, frac)) if frac.len() == 2 => (whole, digits(frac)?),
        Some(_) => return Err(Invalid),
        None => (amount, 0),
    };
    let mut groups = whole.split(',').peekable();
    let first = groups.next().ok_or(Invalid)?;
    let mut rupees = digits(first)?;
    if first.len() > 1 && first.starts_with('0') {
        return Err(Invalid);
    }
    if groups.peek().is_none() {
        // Below 1,000: up to 3 digits, no comma.
        if first.len() > 3 {
            return Err(Invalid);
        }
    } else if first.len() > 2 || rupees == 0 {
        return Err(Invalid);
    }
    // After the leading group: groups of exactly 2 digits, then the last 3.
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
    let paise = rupees
        .checked_mul(100)
        .and_then(|p| p.checked_add(frac))
        .ok_or(Invalid)?;
    if paise == 0 {
        return Err(Invalid);
    }
    Ok(Money::from_paise(paise))
}

/// A non-empty run of ASCII digits as `i64`, or `Invalid` (also on overflow).
fn digits(s: &str) -> Result<i64, ExtraShortSettlementErr> {
    if s.is_empty() {
        return Err(ExtraShortSettlementErr::Invalid);
    }
    s.bytes().try_fold(0_i64, |acc, b| {
        if !b.is_ascii_digit() {
            return Err(ExtraShortSettlementErr::Invalid);
        }
        acc.checked_mul(10)
            .and_then(|a| a.checked_add(i64::from(b - b'0')))
            .ok_or(ExtraShortSettlementErr::Invalid)
    })
}

/// 1 to 32 characters of ASCII letters, digits, `/`, `-`, `_` and `.`, returned as written.
fn parse_invoice_no(word: &str) -> Result<&str, ExtraShortSettlementErr> {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.');
    if word.len() <= MAX_INVOICE_CHARS && word.bytes().all(allowed) {
        Ok(word)
    } else {
        Err(ExtraShortSettlementErr::Invalid)
    }
}
