//! Pull one phone number out of an untrusted reply and normalise it to `+<cc><digits>`
//! (contracts/fixtures/endpoints/addPartyNumber/request.json).

use toolaah_ports::{Error, ErrorCode, FieldErr};

/// Longest reply read, in bytes (04-lld/01-budgets-core M20 4 KB payload).
pub const MAX_REPLY_BYTES: usize = 4096;

/// Runs with fewer digits than this are not counted as numbers (counts, booking numbers).
const MIN_CANDIDATE_DIGITS: usize = 7;

/// Returns the single number in `reply` as `+<cc><digits>`, or `VALIDATION` on field `wa_number`.
/// Makes no port call; the reply text never goes into the error.
pub fn parse_contact_number(reply: &str) -> Result<String, Error> {
    if reply.len() > MAX_REPLY_BYTES {
        return Err(invalid("too_long"));
    }
    let mut candidates = reply
        .split(|c: char| !is_number_char(c))
        .map(|run| run.trim_matches(is_separator))
        .filter(|run| run.chars().filter(char::is_ascii_digit).count() >= MIN_CANDIDATE_DIGITS);
    let (Some(candidate), None) = (candidates.next(), candidates.next()) else {
        return Err(invalid("one_number"));
    };
    let compact: String = candidate.chars().filter(|c| !is_separator(*c)).collect();
    normalise(&compact).ok_or_else(|| invalid("format"))
}

fn is_number_char(c: char) -> bool {
    c.is_ascii_digit() || c == '+' || is_separator(c)
}

fn is_separator(c: char) -> bool {
    matches!(c, ' ' | '-' | '(' | ')')
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// 10 digits whose first is 6 to 9: an Indian mobile without its country code.
fn is_in_mobile(s: &str) -> bool {
    s.len() == 10 && all_digits(s) && matches!(s.as_bytes().first(), Some(b'6'..=b'9'))
}

fn normalise(compact: &str) -> Option<String> {
    if let Some(rest) = compact.strip_prefix('+') {
        if !all_digits(rest) {
            return None;
        }
        if let Some(local) = rest.strip_prefix("91") {
            return is_in_mobile(local).then(|| format!("+91{local}"));
        }
        let ok = (8..=15).contains(&rest.len()) && !rest.starts_with('0');
        return ok.then(|| format!("+{rest}"));
    }
    if is_in_mobile(compact) {
        return Some(format!("+91{compact}"));
    }
    if let Some(local) = compact.strip_prefix("91")
        && is_in_mobile(local)
    {
        return Some(format!("+91{local}"));
    }
    if let Some(local) = compact.strip_prefix('0')
        && is_in_mobile(local)
    {
        return Some(format!("+91{local}"));
    }
    None
}

fn invalid(rule: &'static str) -> Error {
    let mut err = Error::new(
        ErrorCode::Validation,
        "reply has no single valid contact number",
    );
    err.fields.push(FieldErr::new("wa_number", rule));
    err
}
