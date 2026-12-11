//! U2.34 (M23): free-text `qty_cut` reader for FR-126; no fixed WA words (SC-16/B3) and no new prompt (M30).

mod words;

use std::iter::Peekable;
use std::str::CharIndices;

use toolaah_ports::{Intent, ParseCtx};
use toolaah_types::{Money, Qty};

use words::{CURRENCY, CUT_WORDS, Cut, KIND, MCX_FIELD, QTY_FIELD, RATE_MARKERS, UNITS};

/// Longest message read, in bytes (04-lld/01-budgets-pure M23).
const MAX_TEXT: usize = 4096;
/// Decimals a qty may carry (`Qty` is 1e-4 of a unit).
const QTY_SCALE: usize = 4;
/// Decimals a rate may carry (`Money` is paise).
const MCX_SCALE: usize = 2;

/// A message token: a word (letters, `@` or `₹`) or a run of ASCII digits, `.` and `,`.
enum Tok<'a> {
    Word { raw: &'a str, low: String },
    Num { text: &'a str, minus: bool },
}

/// What a token is once the words are known.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Free,
    Cut(Cut),
    Marker,
    Currency,
    Unit(&'static str),
}

/// Reads one message as a qty cut: the cut qty and unit, the squared-off MCX rate and the leftover
/// words as `party_raw`. `None` when the message has no cut word or is over 4096 bytes. A qty or
/// rate that is missing or unclear is left empty and named in `unsure_fields`; nothing is guessed.
pub fn parse_qty_cut(text: &str, ctx: &ParseCtx) -> Option<Intent> {
    if text.len() > MAX_TEXT {
        return None;
    }
    let toks = lex(text);
    let roles = roles(&toks)?;

    let mut qtys = Vec::new();
    let mut loose = Vec::new();
    for (k, tok) in toks.iter().enumerate() {
        let Tok::Num { text, minus } = tok else {
            continue;
        };
        match roles.get(k + 1) {
            Some(Role::Unit(code)) => {
                qtys.push(amount(text, *minus, QTY_SCALE, false).map(|e4| (e4, *code)));
            }
            _ => loose.push((k, *text, *minus)),
        }
    }
    let qty = qtys
        .split_first()
        .and_then(|(first, rest)| first.filter(|f| rest.iter().all(|r| *r == Some(*f))));

    let marked: Vec<_> = loose
        .iter()
        .filter(|(k, _, _)| marked(&roles, *k))
        .collect();
    let rates: Vec<_> = if !marked.is_empty() {
        marked
    } else if qty.is_some() {
        loose.iter().collect()
    } else {
        Vec::new()
    };
    let mcx = match rates.as_slice() {
        [(_, text, minus)] => amount(text, *minus, MCX_SCALE, true),
        _ => None,
    };

    let party = toks
        .iter()
        .zip(&roles)
        .filter_map(|(tok, role)| match (tok, role) {
            (Tok::Word { raw, .. }, Role::Free)
                if raw.chars().next().is_some_and(char::is_alphanumeric) =>
            {
                Some(*raw)
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ");

    let mut intent = Intent::default();
    intent.kind = Some(KIND.to_owned());
    intent.qty = qty.map(|(e4, _)| Qty::from_e4(e4));
    intent.unit = qty.map(|(_, code)| code.to_owned());
    intent.mcx = mcx.map(Money::from_paise);
    intent.party_raw = (!party.is_empty()).then_some(party);
    if qty.is_none() {
        intent.unsure_fields.push(QTY_FIELD.to_owned());
    }
    if mcx.is_none() {
        intent.unsure_fields.push(MCX_FIELD.to_owned());
    }
    intent.reply_to_msg_id = ctx.reply_to_msg_id.clone();
    Some(intent)
}

/// Splits the message into words and numbers; anything else (spaces, punctuation, emoji) only
/// separates. A number right after `-` is marked `minus`.
fn lex(text: &str) -> Vec<Tok<'_>> {
    let mut toks = Vec::new();
    let mut chars = text.char_indices().peekable();
    let mut prev = ' ';
    while let Some((start, c)) = chars.next() {
        let minus = prev == '-';
        prev = c;
        let first_end = start + c.len_utf8();
        if c.is_ascii_digit() {
            let end = run_end(&mut chars, first_end, |d| {
                d.is_ascii_digit() || d == '.' || d == ','
            });
            let text = text
                .get(start..end)
                .unwrap_or_default()
                .trim_end_matches(['.', ',']);
            toks.push(Tok::Num { text, minus });
        } else if is_letter(c) || c == '@' || c == '₹' {
            let end = if is_letter(c) {
                run_end(&mut chars, first_end, is_letter)
            } else {
                first_end
            };
            let raw = text.get(start..end).unwrap_or_default();
            toks.push(Tok::Word {
                raw,
                low: raw.to_lowercase(),
            });
        }
    }
    toks
}

fn is_letter(c: char) -> bool {
    c.is_alphanumeric() && !c.is_ascii_digit()
}

/// Consumes chars while `keep` holds and returns the byte end of the run.
fn run_end(
    chars: &mut Peekable<CharIndices>,
    mut end: usize,
    keep: impl Fn(char) -> bool,
) -> usize {
    while let Some((i, d)) = chars.next_if(|&(_, d)| keep(d)) {
        end = i + d.len_utf8();
    }
    end
}

/// Tags cut phrases, rate markers, currency prefixes and unit words. `None` when there is no cut
/// word, so the message is not a qty cut.
fn roles(toks: &[Tok]) -> Option<Vec<Role>> {
    let mut roles = vec![Role::Free; toks.len()];
    let mut is_cut = false;
    let mut at = 0;
    while at < toks.len() {
        match longest_cut(toks, at) {
            Some((len, kind)) => {
                for role in roles.iter_mut().skip(at).take(len) {
                    *role = Role::Cut(kind);
                }
                is_cut = true;
                at += len;
            }
            None => at += 1,
        }
    }
    if !is_cut {
        return None;
    }
    for (k, (tok, role)) in toks.iter().zip(roles.iter_mut()).enumerate() {
        let Tok::Word { low, .. } = tok else {
            continue;
        };
        if *role != Role::Free {
            continue;
        }
        let after_num = k
            .checked_sub(1)
            .and_then(|p| toks.get(p))
            .is_some_and(|t| matches!(t, Tok::Num { .. }));
        let before_num = matches!(toks.get(k + 1), Some(Tok::Num { .. }));
        let unit = UNITS.iter().find(|(word, _)| word == low);
        *role = match unit {
            Some((_, code)) if after_num => Role::Unit(code),
            _ if RATE_MARKERS.contains(&low.as_str()) => Role::Marker,
            _ if before_num && CURRENCY.contains(&low.as_str()) => Role::Currency,
            _ => Role::Free,
        };
    }
    Some(roles)
}

/// The longest cut phrase starting at token `at`, as its length in tokens and its kind.
fn longest_cut(toks: &[Tok], at: usize) -> Option<(usize, Cut)> {
    CUT_WORDS
        .iter()
        .filter_map(|(phrase, kind)| {
            let mut len = 0;
            for part in phrase.split([' ', '-']).filter(|p| !p.is_empty()) {
                match toks.get(at + len) {
                    Some(Tok::Word { low, .. }) if low == part => len += 1,
                    _ => return None,
                }
            }
            (len > 0).then_some((len, *kind))
        })
        .max_by_key(|(len, _)| *len)
}

/// Whether the number at token `k` follows a rate marker or square-off word, past any currency.
fn marked(roles: &[Role], k: usize) -> bool {
    roles
        .iter()
        .take(k)
        .rev()
        .find(|role| **role != Role::Currency)
        .is_some_and(|role| matches!(role, Role::Marker | Role::Cut(Cut::SquareOff)))
}

/// `text` as a whole count of 10^-`scale` units. `None` when it is negative, zero, malformed,
/// has more than `scale` decimals, has commas without `grouping`, or overflows `i64`.
fn amount(text: &str, minus: bool, scale: usize, grouping: bool) -> Option<i64> {
    if minus {
        return None;
    }
    let (int, frac) = text.split_once('.').unwrap_or((text, ""));
    if frac.len() > scale || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits = ungroup(int, grouping)?;
    let mut value: i64 = 0;
    for b in digits.bytes().chain(frac.bytes()) {
        value = value
            .checked_mul(10)?
            .checked_add(i64::from(b.checked_sub(b'0')?))?;
    }
    for _ in frac.len()..scale {
        value = value.checked_mul(10)?;
    }
    (value > 0).then_some(value)
}

/// The integer part's digits with grouping commas removed. Indian (`1,52,739`) and Western
/// (`152,739`) grouping are allowed only when `grouping` is set; any other comma use is `None`.
fn ungroup(int: &str, grouping: bool) -> Option<String> {
    let parts: Vec<&str> = int.split(',').collect();
    if parts
        .iter()
        .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    if let [first, middle @ .., last] = parts.as_slice() {
        let group = middle.first().map_or(3, |m| m.len());
        let ok = grouping
            && last.len() == 3
            && (group == 2 || group == 3)
            && middle.iter().all(|m| m.len() == group)
            && (1..=group).contains(&first.len());
        if !ok {
            return None;
        }
    }
    Some(parts.concat())
}
