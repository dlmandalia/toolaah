//! U1.56 M23 fuzz harness: turns fuzzer bytes into one [`Case`] and checks every reader in
//! [`readers`] against the M23 rule (never panic, typed `ParseErr`, inputs unchanged).
//!
//! Byte layout read by [`Case::decode`]: the bytes are decoded with
//! `String::from_utf8_lossy`. If a line that is exactly `---` appears, the lines before the
//! first one are a header of `key=value` lines and everything after it is the message text.
//! With no `---` line, the whole input is the message text, so a seed is mostly plain text.
//! Header keys: `chat` (`ctx.chat_jid`), `sender`, `reply` (`ctx.reply_to_msg_id`; absent
//! when the key is missing), `edited` (`1` is true, anything else false), `bullion` and
//! `delivery` (the two-group config jids), and `kind` (the group kind name). Unknown keys and
//! lines without `=` are ignored. Text is not capped. No input is rejected.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

pub mod readers;

use toolaah_ports::{Intent, ParseCtx, ParseErr, WaParse};

/// Line between the header and the message text.
const SEPARATOR: &str = "---";

/// The two WA groups a message can come from (FR-60).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupConfig {
    /// LKS Bullion group jid (bookings).
    pub bullion_jid: String,
    /// LKS Delivery group jid (allotments and deliveries).
    pub delivery_jid: String,
}

/// One decoded fuzz input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Case {
    /// Message text.
    pub text: String,
    /// Message context.
    pub ctx: ParseCtx,
    /// Two-group config.
    pub groups: GroupConfig,
    /// Group command kind name, for the `groups` route check.
    pub kind: String,
}

/// A reader broke the M23 rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Violation {
    /// Table label of the reader.
    pub reader: &'static str,
    /// The result was `Ok` or a known `ParseErr` variant.
    pub typed: bool,
    /// Text, ctx and group config were equal before and after the call.
    pub unchanged: bool,
}

impl Case {
    /// Decodes any bytes into a case (layout in the module doc).
    pub fn decode(bytes: &[u8]) -> Case {
        let all = String::from_utf8_lossy(bytes);
        let mut case = Case::default();
        let Some((header, text)) = split_header(&all) else {
            case.text = all.into_owned();
            return case;
        };
        for (key, value) in header.lines().filter_map(|line| line.split_once('=')) {
            let value = value.to_owned();
            match key {
                "chat" => case.ctx.chat_jid = value,
                "sender" => case.ctx.sender = value,
                "reply" => case.ctx.reply_to_msg_id = Some(value),
                "edited" => case.ctx.edited = value == "1",
                "bullion" => case.groups.bullion_jid = value,
                "delivery" => case.groups.delivery_jid = value,
                "kind" => case.kind = value,
                _ => {}
            }
        }
        case.text = text.to_owned();
        case
    }
}

/// Splits at the first line that is exactly [`SEPARATOR`]: (header, text).
fn split_header(all: &str) -> Option<(&str, &str)> {
    let mut start = 0;
    for line in all.split_inclusive('\n') {
        let end = start + line.len();
        if line.strip_suffix('\n').unwrap_or(line) == SEPARATOR {
            return Some((all.get(..start)?, all.get(end..)?));
        }
        start = end;
    }
    None
}

/// Decodes `bytes` and checks every table entry; the fuzz target's whole body.
pub fn run(bytes: &[u8]) -> Result<(), Violation> {
    check_case(&Case::decode(bytes))
}

/// Checks every reader in [`readers::TEXT_READERS`] on one case.
pub fn check_case(case: &Case) -> Result<(), Violation> {
    readers::TEXT_READERS
        .iter()
        .try_for_each(|&(label, reader)| check_call(label, case, reader))
}

/// Checks any `WaParse` impl with the same rules as the table readers.
pub fn check_port<P: WaParse + ?Sized>(
    label: &'static str,
    port: &P,
    text: &str,
    ctx: &ParseCtx,
) -> Result<(), Violation> {
    let case = Case {
        text: text.to_owned(),
        ctx: ctx.clone(),
        ..Case::default()
    };
    check_call(label, &case, |text, ctx| port.parse(text, ctx))
}

/// Calls one reader on a case and applies the M23 checks to it.
fn check_call(
    label: &'static str,
    case: &Case,
    reader: impl FnOnce(&str, &ParseCtx) -> Result<Intent, ParseErr>,
) -> Result<(), Violation> {
    let before = case.clone();
    let result = reader(&case.text, &case.ctx);
    let typed = matches!(
        result,
        Ok(_) | Err(ParseErr::Unknown | ParseErr::Ambiguous(_, _) | ParseErr::WrongGroup)
    );
    verdict(label, typed, *case == before)
}

/// `Ok` only when every check held.
fn verdict(reader: &'static str, typed: bool, unchanged: bool) -> Result<(), Violation> {
    if typed && unchanged {
        Ok(())
    } else {
        Err(Violation {
            reader,
            typed,
            unchanged,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdict_reports_each_failed_rule() {
        assert_eq!(verdict("r", true, true), Ok(()));
        for (typed, unchanged) in [(false, true), (true, false), (false, false)] {
            assert_eq!(
                verdict("r", typed, unchanged),
                Err(Violation {
                    reader: "r",
                    typed,
                    unchanged,
                })
            );
        }
    }

    #[test]
    fn separator_at_start_and_end() {
        assert_eq!(split_header("---\nhi"), Some(("", "hi")));
        assert_eq!(split_header("a=b\n---"), Some(("a=b\n", "")));
        assert_eq!(split_header("a\n--- \nb"), None);
    }
}
