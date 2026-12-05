//! U2.60 (M23): FR-162 Extra / Short Settlement text, accepted only as one of the three templates
//! (04-lld/11-delta-v057-data §3-4); every other text is 2029 `EXTRA_SHORT_SETTLEMENT_INVALID`,
//! HTTP 400, 0 event, 0 write (04-lld/11-delta-v057-api §3, 04-lld/00-error-codes-2 line 21).
//!
//! CR-065: for silver DO net members the text may instead be the v061 combined template
//! (04-lld/12-delta-v061-api §6)
//! `inv {N} | {X} peti combined | net {EXTRA|SHORT} {kg} kg | {billed @rate | price diff @rate |
//! carry fwd}`, with only three pairings: EXTRA + `billed`, SHORT + `price diff`, SHORT +
//! `carry fwd`. `inv -` means the net had no link (LLD m6). `parse_settlement_text` reads both
//! forms; `parse_extra_short_settlement` keeps its v057-shaped result for either.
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
/// Largest combined `{kg}` in 1e-4 units: the `net_e4` CHECK bound.
const MAX_KG_E4: i64 = 1_000_000_000;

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

/// The direction of a combined net (04-lld/12-delta-v061-api §6 `net {EXTRA|SHORT}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetDirection {
    Extra,
    Short,
}

/// One accepted v061 combined settlement (04-lld/12-delta-v061-api §6):
/// `inv {N} | {X} peti combined | net {EXTRA|SHORT} {kg} kg | {billed @rate | price diff @rate |
/// carry fwd}`. `invoice_no` is `None` for `inv -` and otherwise borrows from the input; `kg_e4`
/// is `{kg}` in 1e-4 units; `rate` is `None` only for `carry fwd`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CombinedSettlement<'a> {
    pub invoice_no: Option<&'a str>,
    pub petis: u32,
    pub kg_e4: i64,
    pub kind: SettlementKind,
    pub rate: Option<Money>,
}

impl<'a> CombinedSettlement<'a> {
    /// `Extra` for `ExtraBilled`, `Short` for the two short kinds.
    pub const fn direction(self) -> NetDirection {
        match self.kind {
            SettlementKind::ExtraBilled => NetDirection::Extra,
            SettlementKind::ShortCarryFwd | SettlementKind::ShortPriceDiff => NetDirection::Short,
        }
    }

    /// The v057-shaped view: kind, rate and the invoice number in the text.
    pub const fn settlement(self) -> ExtraShortSettlement<'a> {
        ExtraShortSettlement {
            kind: self.kind,
            rate: self.rate,
            invoice_no: self.invoice_no,
        }
    }
}

/// An accepted FR-162 text: one of the three v057 templates or the v061 combined template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettlementText<'a> {
    /// `Extra billed @{rate} inv {N}`, `Short carry fwd` or `Short price diff @{rate}`.
    V057(ExtraShortSettlement<'a>),
    /// The combined template (04-lld/12-delta-v061-api §6).
    Combined(CombinedSettlement<'a>),
}

impl<'a> SettlementText<'a> {
    /// The v057-shaped view of either form.
    pub const fn settlement(self) -> ExtraShortSettlement<'a> {
        match self {
            SettlementText::V057(s) => s,
            SettlementText::Combined(c) => c.settlement(),
        }
    }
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

/// Reads one of the three FR-162 templates or the v061 combined template and returns its
/// v057-shaped view (`CombinedSettlement::settlement` for combined text). Anything else is
/// `Invalid`.
pub fn parse_extra_short_settlement(
    text: &str,
) -> Result<ExtraShortSettlement<'_>, ExtraShortSettlementErr> {
    parse_settlement_text(text).map(SettlementText::settlement)
}

/// Reads one of the three FR-162 v057 templates or the v061 combined template
/// (04-lld/12-delta-v061-api §6): ASCII case-insensitive, outer ASCII whitespace ignored, runs of
/// spaces or tabs between words count as one, whitespace around `|` optional. Text with a `|` is
/// only ever the combined template. Anything else is `Invalid`.
pub fn parse_settlement_text(text: &str) -> Result<SettlementText<'_>, ExtraShortSettlementErr> {
    if text.len() > MAX_TEXT_BYTES || !text.is_ascii() {
        return Err(ExtraShortSettlementErr::Invalid);
    }
    let text = text.trim_matches(|c: char| c.is_ascii_whitespace());
    if text.contains('|') {
        parse_combined(text).map(SettlementText::Combined)
    } else {
        parse_v057(text).map(SettlementText::V057)
    }
}

/// The three v057 templates on trimmed ASCII text.
fn parse_v057(text: &str) -> Result<ExtraShortSettlement<'_>, ExtraShortSettlementErr> {
    use ExtraShortSettlementErr::Invalid;
    let mut words = text.split([' ', '\t']).filter(|w| !w.is_empty());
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

/// The combined template on trimmed ASCII text: four `|` segments, each matched word by word.
fn parse_combined(text: &str) -> Result<CombinedSettlement<'_>, ExtraShortSettlementErr> {
    use ExtraShortSettlementErr::Invalid;
    let mut segments = text.split('|');
    let found = [
        segments.next(),
        segments.next(),
        segments.next(),
        segments.next(),
    ];
    let [Some(inv), Some(peti), Some(net), Some(settle)] = found else {
        return Err(Invalid);
    };
    if segments.next().is_some() {
        return Err(Invalid);
    }
    let is = |word: &str, want: &str| word.eq_ignore_ascii_case(want);
    let invoice_no = match segment_words(inv)? {
        [Some(a), Some("-"), None, None] if is(a, "inv") => None,
        [Some(a), Some(n), None, None] if is(a, "inv") => Some(parse_invoice_no(n)?),
        _ => return Err(Invalid),
    };
    let petis = match segment_words(peti)? {
        [Some(x), Some(a), Some(b), None] if is(a, "peti") && is(b, "combined") => parse_petis(x)?,
        _ => return Err(Invalid),
    };
    let (direction, kg_e4) = match segment_words(net)? {
        [Some(a), Some(dir), Some(kg), Some(b)] if is(a, "net") && is(b, "kg") => {
            let direction = if is(dir, "extra") {
                NetDirection::Extra
            } else if is(dir, "short") {
                NetDirection::Short
            } else {
                return Err(Invalid);
            };
            (direction, parse_kg_e4(kg)?)
        }
        _ => return Err(Invalid),
    };
    let (kind, rate) = match (direction, segment_words(settle)?) {
        (NetDirection::Extra, [Some(a), Some(rate), None, None]) if is(a, "billed") => {
            (SettlementKind::ExtraBilled, Some(parse_rate(rate)?))
        }
        (NetDirection::Short, [Some(a), Some(b), Some(rate), None])
            if is(a, "price") && is(b, "diff") =>
        {
            (SettlementKind::ShortPriceDiff, Some(parse_rate(rate)?))
        }
        (NetDirection::Short, [Some(a), Some(b), None, None]) if is(a, "carry") && is(b, "fwd") => {
            (SettlementKind::ShortCarryFwd, None)
        }
        _ => return Err(Invalid),
    };
    Ok(CombinedSettlement {
        invoice_no,
        petis,
        kg_e4,
        kind,
        rate,
    })
}

/// The words of one combined segment, split on spaces and tabs; more than four is `Invalid`.
fn segment_words(segment: &str) -> Result<[Option<&str>; 4], ExtraShortSettlementErr> {
    let mut words = segment.split([' ', '\t']).filter(|w| !w.is_empty());
    let found = [words.next(), words.next(), words.next(), words.next()];
    if words.next().is_some() {
        return Err(ExtraShortSettlementErr::Invalid);
    }
    Ok(found)
}

/// A positive `u32` peti count: ASCII digits, no sign and no leading zero.
fn parse_petis(word: &str) -> Result<u32, ExtraShortSettlementErr> {
    use ExtraShortSettlementErr::Invalid;
    if word.starts_with('0') {
        return Err(Invalid);
    }
    u32::try_from(digits(word)?).map_err(|_| Invalid)
}

/// `{kg}` as integer 1e-4 units: whole digits (no leading zero unless exactly `0`), then an
/// optional `.` and 1 to 4 digits; above 0 and at most `MAX_KG_E4`. No float.
fn parse_kg_e4(word: &str) -> Result<i64, ExtraShortSettlementErr> {
    use ExtraShortSettlementErr::Invalid;
    let (whole, frac) = match word.split_once('.') {
        Some((whole, frac)) if (1..=4).contains(&frac.len()) => (whole, frac),
        Some(_) => return Err(Invalid),
        None => (word, ""),
    };
    if whole.len() > 1 && whole.starts_with('0') {
        return Err(Invalid);
    }
    let mut frac_e4 = if frac.is_empty() { 0 } else { digits(frac)? };
    for _ in frac.len()..4 {
        frac_e4 *= 10;
    }
    let kg_e4 = digits(whole)?
        .checked_mul(10_000)
        .and_then(|w| w.checked_add(frac_e4))
        .ok_or(Invalid)?;
    if kg_e4 <= 0 || kg_e4 > MAX_KG_E4 {
        return Err(Invalid);
    }
    Ok(kg_e4)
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
