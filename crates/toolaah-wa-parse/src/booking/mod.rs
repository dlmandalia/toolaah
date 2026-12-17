//! U1.52 M23 booking parser: one Bullion-group deal message -> [`Intent`]
//! (03-hld-modules §2 M23, 03-hld-channels §1).
//!
//! [`parse`] has the `WaParse::parse` signature. It recognises a booking (`<n> peti [<prem>]
//! [<party>]`, with buy words, an `mcx price [is] <n>` or `with gst price <p>` clause and a
//! `<day> delivery` hint) as `trade`, an `mcx price` fix (single price or part lines) as `fix`,
//! and `cancel <party> <n> peti` as `cancel`. Rupees become paise (x100) with checked math; a
//! booking with no party or price is still a trade (FR-7). Anything else, limit orders included,
//! is `ParseErr::Unknown` (FR-61).
//!
//! CR-178, booking only: a bare `price [is] <n>` outside those clauses is the MCX price (a second
//! MCX price is `Unknown`; a bare `price` with no amount stays a party word), and a trailing
//! delivery phrase (`next week`), when it is the last unused words, is the `delivery_hint` as
//! typed (with a `<day> delivery` hint too it is `Unknown`).
//!
//! It never sets `party_match`, `commodity`, `qty`, `unit`, `price_type`, `total_mode`,
//! `is_limit_order` or `unsure_fields`, and never returns `Ambiguous` or `WrongGroup`. The one
//! `impl WaParse` and the order unit parsers are tried in belong to the wave integrator.
//! Command words live in [`words`] (PROVISIONAL).

mod words;

use toolaah_ports::{FixLine, Intent, ParseCtx, ParseErr, Side};
use toolaah_types::Money;

/// Longest message parsed, in bytes (04-lld/01-budgets-pure M23).
const MAX_TEXT: usize = 4096;
/// Most part-fix lines in one message (04-lld/01-budgets-pure M23).
const MAX_FIX_LINES: usize = 16;

/// A message word as typed and lower-cased.
struct Tok<'a> {
    raw: &'a str,
    low: String,
}

/// Parses one WA deal message; pure, so safe across threads.
pub fn parse(text: &str, ctx: &ParseCtx) -> Result<Intent, ParseErr> {
    if text.len() > MAX_TEXT {
        return Err(ParseErr::Unknown);
    }
    let toks: Vec<Tok> = text
        .split_whitespace()
        .map(|raw| Tok {
            raw,
            low: raw.to_lowercase(),
        })
        .collect();
    if words::LIMIT_ORDER.iter().any(|p| find(&toks, p).is_some()) {
        return Err(ParseErr::Unknown);
    }
    let peti_at = toks
        .windows(2)
        .position(|w| matches!(w, [n, p] if digits(n.raw) && p.low == words::PETI));
    let mut intent = match (
        find(&toks, &[words::CANCEL]),
        find(&toks, words::MCX_PRICE),
        peti_at,
    ) {
        (Some(0), _, _) => cancel(toks.get(1..).unwrap_or_default())?,
        (None, Some(m), p) if p.is_none_or(|p| m < p) => {
            fix(toks.get(m + words::MCX_PRICE.len()..).unwrap_or_default())?
        }
        (None, _, Some(p)) => booking(&toks, p)?,
        _ => return Err(ParseErr::Unknown),
    };
    intent.reply_to_msg_id = ctx.reply_to_msg_id.clone();
    Ok(intent)
}

/// `<n> peti [<prem>] [<party>]` plus buy words, clauses and a delivery hint, with `<n>` at `at`.
fn booking(toks: &[Tok], at: usize) -> Result<Intent, ParseErr> {
    let mut i = Intent::default();
    i.kind = Some(words::KIND_TRADE.to_owned());
    i.side = Some(Side::Sell);
    i.peti = Some(count(toks.get(at).map_or("", |t| t.raw))?);
    let mut used = vec![false; toks.len()];
    mark(&mut used, at, 2);
    if let Some(m) = find(toks, words::MCX_PRICE) {
        i.mcx = Some(clause(toks, &mut used, m, words::MCX_PRICE.len())?);
    }
    if let Some(g) = find(toks, words::WITH_GST_PRICE) {
        i.gst_incl_price = Some(clause(toks, &mut used, g, words::WITH_GST_PRICE.len())?);
    }
    for p in 0..toks.len() {
        if !bare_price(toks, &used, p) {
            continue;
        }
        if i.mcx.is_some() {
            return Err(ParseErr::Unknown);
        }
        i.mcx = Some(clause(toks, &mut used, p, words::PRICE.len())?);
    }
    for phrase in words::BUY {
        if let Some(b) = find(toks, phrase) {
            i.side = Some(Side::Buy);
            mark(&mut used, b, phrase.len());
        }
    }
    let from = find(toks, words::FROM);
    if let Some(f) = from {
        i.side = Some(Side::Buy);
        mark(&mut used, f, words::FROM.len());
    }
    let hint = toks.windows(2).position(|w| {
        matches!(w, [d, del] if words::HINT_DAYS.contains(&d.low.as_str()) && del.low == words::DELIVERY)
    });
    if let Some(h) = hint {
        i.delivery_hint = toks.get(h).map(|t| t.raw.to_owned());
        mark(&mut used, h, 2);
    }
    if let Some((t, n)) = trailing_hint(toks, &used) {
        if i.delivery_hint.is_some() {
            return Err(ParseErr::Unknown);
        }
        let hint: Vec<&str> = toks.iter().skip(t).take(n).map(|t| t.raw).collect();
        i.delivery_hint = Some(hint.join(" "));
        mark(&mut used, t, n);
    }
    let mut rest = Vec::new();
    for (k, (t, _)) in toks
        .iter()
        .zip(&used)
        .enumerate()
        .filter(|(_, (_, u))| !**u)
    {
        if amount_like(t.raw) {
            if i.premium.is_some() {
                return Err(ParseErr::Unknown);
            }
            i.premium = Some(rupees(t.raw)?);
        } else if from.is_none_or(|f| k > f) {
            rest.push(t);
        }
    }
    i.party_raw = party(&rest);
    Ok(i)
}

/// `mcx price [is]` followed by `rest`: one price, or part lines `<n> peti - <p>` split by commas.
fn fix(rest: &[Tok]) -> Result<Intent, ParseErr> {
    let rest = match rest {
        [is, tail @ ..] if words::IS.contains(&is.low.as_str()) => tail,
        _ => rest,
    };
    let mut i = Intent::default();
    i.kind = Some(words::KIND_FIX.to_owned());
    if let [one] = rest {
        i.mcx = Some(rupees(one.raw)?);
        return Ok(i);
    }
    let joined = rest
        .iter()
        .map(|t| t.low.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let lines = joined
        .split(words::FIX_LINE_SEP)
        .map(fix_line)
        .collect::<Result<Vec<_>, _>>()?;
    if lines.len() > MAX_FIX_LINES {
        return Err(ParseErr::Unknown);
    }
    i.fix_lines = Some(lines);
    Ok(i)
}

/// One part-fix line: `<n> peti - <p>` or `<n> peti -<p>` or `<n> peti <p>`.
fn fix_line(line: &str) -> Result<FixLine, ParseErr> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let (n, unit, price) = match words.as_slice() {
        [n, unit, sep, price] if *sep == words::FIX_PRICE_SEP => (*n, *unit, *price),
        [n, unit, price] => (
            *n,
            *unit,
            price.strip_prefix(words::FIX_PRICE_SEP).unwrap_or(price),
        ),
        _ => return Err(ParseErr::Unknown),
    };
    if unit != words::PETI || !digits(price) {
        return Err(ParseErr::Unknown);
    }
    let mut l = FixLine::default();
    l.peti = Some(count(n)?);
    l.mcx = Some(rupees(price)?);
    Ok(l)
}

/// `cancel <party> <n> peti`, given the words after `cancel`.
fn cancel(rest: &[Tok]) -> Result<Intent, ParseErr> {
    let [names @ .., n, unit] = rest else {
        return Err(ParseErr::Unknown);
    };
    if unit.low != words::PETI {
        return Err(ParseErr::Unknown);
    }
    let mut i = Intent::default();
    i.kind = Some(words::KIND_CANCEL.to_owned());
    i.peti = Some(count(n.raw)?);
    i.party_raw = party(&names.iter().collect::<Vec<_>>());
    Ok(i)
}

/// Reads `<phrase> [is] <amount>` with the phrase at `at` and `len` words long, and marks it used.
fn clause(toks: &[Tok], used: &mut [bool], at: usize, len: usize) -> Result<Money, ParseErr> {
    let mut end = at + len;
    if toks
        .get(end)
        .is_some_and(|t| words::IS.contains(&t.low.as_str()))
    {
        end += 1;
    }
    let amount = toks.get(end).ok_or(ParseErr::Unknown)?;
    mark(used, at, end + 1 - at);
    rupees(amount.raw)
}

/// An unused bare `price [is] <amount>` at `at`, its amount unused too.
fn bare_price(toks: &[Tok], used: &[bool], at: usize) -> bool {
    let unused = |k: usize| used.get(k) == Some(&false);
    let mut end = at + words::PRICE.len();
    let phrase = toks.get(at..end).unwrap_or_default();
    if !unused(at) || !same(phrase, words::PRICE) {
        return false;
    }
    if toks
        .get(end)
        .is_some_and(|t| words::IS.contains(&t.low.as_str()))
    {
        end += 1;
    }
    unused(end) && toks.get(end).is_some_and(|t| amount_like(t.raw))
}

/// Start and length of a [`words::TRAILING_HINTS`] phrase that is the last unused words.
fn trailing_hint(toks: &[Tok], used: &[bool]) -> Option<(usize, usize)> {
    let unused: Vec<usize> = (0..toks.len())
        .filter(|&k| used.get(k) == Some(&false))
        .collect();
    words::TRAILING_HINTS.iter().find_map(|phrase| {
        let tail = unused.get(unused.len().checked_sub(phrase.len())?..)?;
        let start = *tail.first()?;
        let words = toks.get(start..start + phrase.len())?;
        let joined = tail.windows(2).all(|w| matches!(w, [a, b] if *b == a + 1));
        (joined && same(words, phrase)).then_some((start, phrase.len()))
    })
}

/// The party name: the words joined by one space, joining words trimmed from both ends.
fn party(toks: &[&Tok]) -> Option<String> {
    let is_name = |t: &&Tok| !words::JOINERS.contains(&t.low.as_str());
    let start = toks.iter().position(is_name)?;
    let end = toks.iter().rposition(is_name)?;
    let names: Vec<&str> = toks.get(start..=end)?.iter().map(|t| t.raw).collect();
    Some(names.join(" "))
}

/// First index where the lower-cased words start with `phrase`.
fn find(toks: &[Tok], phrase: &[&str]) -> Option<usize> {
    toks.windows(phrase.len().max(1))
        .position(|w| w.iter().map(|t| t.low.as_str()).eq(phrase.iter().copied()))
}

/// The lower-cased words are exactly `phrase`.
fn same(toks: &[Tok], phrase: &[&str]) -> bool {
    toks.iter()
        .map(|t| t.low.as_str())
        .eq(phrase.iter().copied())
}

/// Sets `n` flags from `at`.
fn mark(used: &mut [bool], at: usize, n: usize) {
    used.iter_mut().skip(at).take(n).for_each(|u| *u = true);
}

/// Whole ASCII digits only.
fn digits(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}

/// A peti count: whole digits, 1 to `u32::MAX`.
fn count(s: &str) -> Result<u32, ParseErr> {
    match s.parse::<u32>() {
        Ok(n) if n > 0 && digits(s) => Ok(n),
        _ => Err(ParseErr::Unknown),
    }
}

/// A word that reads as an amount: optional sign, then a digit.
fn amount_like(s: &str) -> bool {
    s.trim_start_matches(['+', '-'])
        .starts_with(|c: char| c.is_ascii_digit())
}

/// Signed whole rupees -> paise, with checked x100 and negation.
fn rupees(s: &str) -> Result<Money, ParseErr> {
    let (neg, num) = match s.strip_prefix('-') {
        Some(num) => (true, num),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if !digits(num) {
        return Err(ParseErr::Unknown);
    }
    let paise = num
        .parse::<i64>()
        .ok()
        .and_then(|r| r.checked_mul(100))
        .ok_or(ParseErr::Unknown)?;
    let paise = if neg {
        paise.checked_neg().ok_or(ParseErr::Unknown)?
    } else {
        paise
    };
    Ok(Money::from_paise(paise))
}
