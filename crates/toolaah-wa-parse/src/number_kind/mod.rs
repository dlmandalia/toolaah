//! U1.55 M23 number_kind: flag a price that could be MCX or net (FR-108; port `WaParse`,
//! 03-hld-modules §2 M23).
//!
//! Two shapes are ambiguous (03-hld-channels §1 "bare number"):
//! 1. a bare number, such as `150169`;
//! 2. a peti booking with exactly one unlabelled, unsigned price, such as
//!    `PURCHASE JJPL 1 PETI 150169`.
//!
//! [`parse`] never returns `Ok`: it gives `ParseErr::Ambiguous(MCX, NET)` for those shapes and
//! `ParseErr::Unknown` for everything else. On `Ambiguous` the caller must open an ask and write
//! nothing. The integrator owns `impl WaParse` and must run this check before the booking parser
//! (U1.52), which would otherwise take `JJPL 1 PETI 150169` as a booking with no price.

pub mod words;

use toolaah_ports::{Intent, ParseCtx, ParseErr};
use toolaah_types::Money;

/// Longest text the parser reads (04-lld/01-budgets-pure M23).
const MAX_TEXT_BYTES: usize = 4096;

/// FR-108 check with the port signature; `ctx` is not read.
pub fn parse(text: &str, _ctx: &ParseCtx) -> Result<Intent, ParseErr> {
    match ambiguous_number(text) {
        Some(_) => Err(ParseErr::Ambiguous(words::MCX, words::NET)),
        None => Err(ParseErr::Unknown),
    }
}

/// The ambiguous number in paise, exactly when [`parse`] returns `Ambiguous`.
pub fn ambiguous_number(text: &str) -> Option<Money> {
    if text.len() > MAX_TEXT_BYTES {
        return None;
    }
    let tokens: Vec<&str> = text.split_whitespace().collect();
    if let [only] = tokens.as_slice() {
        return if is_number(only) { paise(only) } else { None };
    }
    let count = tokens
        .iter()
        .zip(tokens.iter().skip(1))
        .position(|(n, next)| is_peti_count(n) && is_word(next, &[words::PETI]))?;
    let mut price = None;
    for (i, token) in tokens.iter().enumerate() {
        if is_word(token, words::PRICE_WORDS)
            || is_word(token, words::LIMIT_WORDS)
            || is_word(token, words::TOP_UP_WORDS)
        {
            return None;
        }
        if i == count {
            continue;
        }
        if is_number(token) {
            if price.is_some() {
                return None;
            }
            price = Some(*token);
        } else if token.bytes().any(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    paise(price?)
}

fn is_number(token: &str) -> bool {
    token.bytes().all(|b| b.is_ascii_digit())
}

fn is_peti_count(token: &str) -> bool {
    is_number(token) && token.parse::<u32>().is_ok_and(|n| n >= 1)
}

fn is_word(token: &str, table: &[&str]) -> bool {
    table.iter().any(|w| token.eq_ignore_ascii_case(w))
}

fn paise(digits: &str) -> Option<Money> {
    let rupees = digits.parse::<i64>().ok()?;
    rupees.checked_mul(100).map(Money::from_paise)
}
