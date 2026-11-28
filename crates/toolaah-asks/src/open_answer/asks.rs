//! `OpenAnswer`: the M20 `Asks` port over an `AskStore` (02-prd FR-5).
//! Every check runs before the first store call, so each validation `Err` leaves zero writes.

use async_trait::async_trait;
use toolaah_ports::{AskKind, AskOpen, AskRef, Asks, Error, ErrorCode, FieldErr, WriteCtx};
use toolaah_types::AskId;

use super::store::{AnswerOutcome, AskStore, NewAsk};

/// Largest `payload` or `answer` in bytes (04-lld/01-budgets-core M20: payload <= 4 KB).
const MAX_TEXT: usize = 4096;

/// M20 `Asks` over a store. FR-5: any group member may answer, so `WriteCtx` only names the sender.
#[derive(Debug)]
pub struct OpenAnswer<S: AskStore> {
    store: S,
}

impl<S: AskStore> OpenAnswer<S> {
    /// Asks over `store`.
    pub fn new(store: S) -> OpenAnswer<S> {
        OpenAnswer { store }
    }
}

#[async_trait]
impl<S: AskStore> Asks for OpenAnswer<S> {
    /// Validates `ask`, takes the next Q-nnn and inserts one `OPEN` row.
    async fn open(&self, ask: AskOpen) -> Result<AskRef, Error> {
        if kind_str(ask.kind).is_none() {
            return Err(invalid("kind", "unknown"));
        }
        if is_blank(&ask.chat_jid) {
            return Err(invalid("chat_jid", "empty"));
        }
        check_text("payload", &ask.payload)?;
        if ask.claim_key.as_deref().is_some_and(is_blank) {
            return Err(invalid("claim_key", "empty"));
        }
        let n = self.store.next_q_seq().await?;
        if n == 0 {
            return Err(Error::new(ErrorCode::Internal, "ask series returned 0"));
        }
        let q_no = format_q_no(n);
        let id = self
            .store
            .insert_open(NewAsk {
                q_no: q_no.clone(),
                kind: ask.kind,
                chat_jid: ask.chat_jid,
                payload: ask.payload,
                claim_key: ask.claim_key,
            })
            .await?;
        Ok(AskRef::new(id, q_no))
    }

    /// Validates the sender and answer, then makes one atomic `OPEN -> ANSWERED` update.
    async fn answer(&self, ctx: &WriteCtx, id: AskId, answer: String) -> Result<(), Error> {
        if is_blank(&ctx.actor) {
            return Err(invalid("actor", "empty"));
        }
        check_text("answer", &answer)?;
        match self.store.answer_open(id, &answer, &ctx.actor).await? {
            AnswerOutcome::Answered => Ok(()),
            AnswerOutcome::NotFound => Err(Error::new(ErrorCode::NotFound, "ask not found")),
            AnswerOutcome::NotOpen => Err(invalid("state", "not_open")),
        }
    }
}

/// The sql `ask.kind` text for `kind`; `None` for a variant added after this unit.
pub fn kind_str(kind: AskKind) -> Option<&'static str> {
    match kind {
        AskKind::Alias => Some("alias"),
        AskKind::Merge => Some("merge"),
        AskKind::Gst => Some("gst"),
        AskKind::Unit => Some("unit"),
        AskKind::Ambiguous => Some("ambiguous"),
        AskKind::Do => Some("do"),
        AskKind::File => Some("file"),
        AskKind::Dup => Some("dup"),
        _ => None,
    }
}

/// `Q-` plus `n` zero-padded to at least 3 digits: `1` is `Q-001`, `1000` is `Q-1000`.
pub fn format_q_no(n: u64) -> String {
    format!("Q-{n:03}")
}

fn is_blank(s: &str) -> bool {
    s.trim().is_empty()
}

/// Untrusted group text: non-blank and at most `MAX_TEXT` bytes.
fn check_text(path: &'static str, text: &str) -> Result<(), Error> {
    if is_blank(text) {
        return Err(invalid(path, "empty"));
    }
    if text.len() > MAX_TEXT {
        return Err(invalid(path, "max_4kb"));
    }
    Ok(())
}

/// `VALIDATION` naming only the field and the rule, never the untrusted value.
fn invalid(path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, format!("{path} is invalid: {rule}"));
    err.fields.push(FieldErr::new(path, rule));
    err
}
