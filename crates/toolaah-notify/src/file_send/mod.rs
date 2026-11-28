//! U1.50 (M22): one-party file ask, caption and send plan (FR-116, FR-117; 03-hld-modules §2 M22).
//! Pure: no I/O, clock, DB, `Asks` or `Outbox` calls. Every failure is `VALIDATION` with no output.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::fmt::Write as _;

use toolaah_ports::{AskKind, AskOpen, DocState, DocVersion, Error, ErrorCode};
use toolaah_types::{DocVersionId, PartyId};

/// Text cap for every built string (04-lld/01-budgets-core.md row M22).
const MAX_TEXT: usize = 4096;

/// A ready one-party file and where to ask about it (FR-116; 03-hld-modules §2 M22).
#[derive(Clone, Copy, Debug)]
pub struct FileSendInput<'a> {
    /// The document version to send (sql/0004 `doc_version`).
    pub doc: &'a DocVersion,
    /// The party the file belongs to (FR-116).
    pub party_id: PartyId,
    /// The party's display name, used in the ask text (FR-116).
    pub party_name: &'a str,
    /// The group chat to ask in (sql/0005 `ask.chat_jid`).
    pub chat_jid: &'a str,
}

/// One file send to one saved WhatsApp number (FR-117; 03-hld-modules §2 M22).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSend {
    /// The trimmed saved number (FR-117).
    pub number: String,
    /// The file caption, from [`file_caption`] (port `Notify::file_send`).
    pub caption: String,
    /// The version sent (sql/0004 `doc_version.id`).
    pub doc_version_id: DocVersionId,
}

/// What to send after the file ask is answered (FR-116, FR-117; 03-hld-modules §2 M22).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendPlan {
    /// No yes yet: send nothing (FR-116).
    NotApproved,
    /// A yes, but the party has no saved number: the caller asks for one (FR-117, FR-75).
    NoNumber,
    /// A yes: one send per distinct saved number, in first-seen order (FR-117).
    Send(Vec<FileSend>),
}

fn invalid(detail: &'static str) -> Error {
    Error::new(ErrorCode::Validation, detail)
}

fn sendable(doc: &DocVersion) -> Result<(), Error> {
    if !matches!(doc.state, DocState::Issued | DocState::Sent) {
        return Err(invalid("file_send: version is not issued or sent"));
    }
    if doc.ver < 1 {
        return Err(invalid("file_send: version number must be >= 1"));
    }
    Ok(())
}

fn check_input<'a>(input: &FileSendInput<'a>) -> Result<(&'a str, &'a str), Error> {
    sendable(input.doc)?;
    let party = input.party_name.trim();
    if party.is_empty() {
        return Err(invalid("file_send: party_name is blank"));
    }
    let chat = input.chat_jid.trim();
    if chat.is_empty() {
        return Err(invalid("file_send: chat_jid is blank"));
    }
    Ok((party, chat))
}

fn fmt_err(_: std::fmt::Error) -> Error {
    invalid("file_send: text could not be built")
}

/// Caption for a one-party file, `File v{ver}`; implements port `Notify::file_send`
/// (03-hld-modules §2 M22; FR-117). Only an `ISSUED` or `SENT` version with `ver >= 1` is sendable.
pub fn file_caption(doc: &DocVersion) -> Result<String, Error> {
    sendable(doc)?;
    let mut caption = String::new();
    write!(caption, "File v{}", doc.ver).map_err(fmt_err)?;
    Ok(caption)
}

/// The group ask for a ready one-party file and the text to post with it (FR-116;
/// 03-hld-modules §2 M22). The payload holds only integers, so it needs no escaping.
pub fn file_ask(input: &FileSendInput<'_>) -> Result<(AskOpen, String), Error> {
    let (party, chat) = check_input(input)?;
    let doc = input.doc;
    let mut text = String::new();
    write!(
        text,
        "File v{} for {party} is ready. Send it to their saved WhatsApp numbers? Reply yes to send.",
        doc.ver
    )
    .map_err(fmt_err)?;
    if text.len() > MAX_TEXT {
        return Err(invalid("file_send: ask text is over 4096 bytes"));
    }
    let mut payload = String::new();
    write!(
        payload,
        "{{\"doc_version_id\":{},\"doc_id\":{},\"ver\":{},\"party_id\":{}}}",
        doc.id.get(),
        doc.doc_id.get(),
        doc.ver,
        input.party_id.get()
    )
    .map_err(fmt_err)?;
    Ok((AskOpen::new(AskKind::File, chat, payload), text))
}

/// True when a file ask answer is a yes: `yes` or the JSON string `"yes"`, any ASCII case,
/// after trimming (FR-116, FR-117).
pub fn is_yes(answer: &str) -> bool {
    let mut s = answer.trim_ascii();
    if s.len() >= 2
        && let Some(inner) = s.strip_prefix('"').and_then(|t| t.strip_suffix('"'))
    {
        s = inner.trim_ascii();
    }
    s.eq_ignore_ascii_case("yes")
}

/// The sends for a one-party file once its ask has an answer (FR-116, FR-117;
/// 03-hld-modules §2 M22). No yes means no sends; a yes from any member counts.
pub fn send_plan(
    input: &FileSendInput<'_>,
    answer: Option<&str>,
    numbers: &[&str],
) -> Result<SendPlan, Error> {
    check_input(input)?;
    if numbers.iter().any(|n| n.trim().is_empty()) {
        return Err(invalid("file_send: a saved number is blank"));
    }
    if !answer.is_some_and(is_yes) {
        return Ok(SendPlan::NotApproved);
    }
    if numbers.is_empty() {
        return Ok(SendPlan::NoNumber);
    }
    let caption = file_caption(input.doc)?;
    let mut sends: Vec<FileSend> = Vec::with_capacity(numbers.len());
    for number in numbers.iter().map(|n| n.trim()) {
        if sends.iter().all(|s| s.number != number) {
            sends.push(FileSend {
                number: number.to_string(),
                caption: caption.clone(),
                doc_version_id: input.doc.id,
            });
        }
    }
    Ok(SendPlan::Send(sends))
}
