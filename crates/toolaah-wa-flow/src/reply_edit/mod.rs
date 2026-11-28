#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! U1.58 M24 reply handlers (03-hld-modules §2 M24; 02-prd-channels FR-62, FR-64, FR-111).
//!
//! `handle` routes a parsed WA message to the status reply (FR-62), the versioned edit from an
//! edit of or reply to an old message (FR-64), or the allotment file send (FR-111), and returns a
//! typed `Outcome`. The caller (U1.57 / U2.08) enqueues the outbox row, opens the ask and finishes
//! the claim. Unclear requests become `Outcome::Ask` with zero writes; every `Err` is returned as
//! received (04-lld/00-error-codes §1). Nothing is held across `.await` (04-lld/01-budgets-edge M24).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::future::Future;

use toolaah_ports::{
    AliasMatcher, DocVersion, Error, ErrorCode, Intent, Notify, Source, Trade, TradePatch,
    TradeService, UnitQty, WaInbound, WriteCtx,
};
use toolaah_types::{DocId, PartyId, Qty};

/// `Intent.kind` of a status question (FR-62).
pub const KIND_STATUS: &str = "status";
/// `Intent.kind` of an allotment file request (FR-111).
pub const KIND_FILE: &str = "file";

const STATUS_POSTED: &str = "Posted:";
const STATUS_NOT_POSTED: &str = "This trade is not posted yet.";
const EDIT_SAVED: &str = "Updated";
const NO_FILE: &str = "There is no allotment file for this party yet.";
const ASK_WHICH_TRADE: &str = "Which trade do you mean?";
const ASK_WHICH_PARTY: &str = "Which party do you mean? Please send the party name.";
const ASK_NO_TRADE: &str = "No trade found for that message. Which trade should change?";
const ASK_EDIT_UNCLEAR: &str = "This change is not clear. Please send the full corrected trade.";
const ASK_NOTHING_CHANGES: &str = "Nothing changes in this trade. What should be edited?";

/// Read-only trade look-ups the ports do not offer (FR-62, FR-64).
pub trait TradeLookup {
    /// Trades made from, or last edited by, WA message `msg_id`.
    fn by_source_msg(&self, msg_id: &str)
    -> impl Future<Output = Result<Vec<Trade>, Error>> + Send;
    /// A party's trades, only those of `qty` when given.
    fn by_party(
        &self,
        party: PartyId,
        qty: Option<Qty>,
    ) -> impl Future<Output = Result<Vec<Trade>, Error>> + Send;
}

/// Read-only look-up of a party's current allotment file (FR-111).
pub trait AllotmentFileLookup {
    /// The current allotment file version of `party`, if one exists.
    fn current_for_party(
        &self,
        party: PartyId,
    ) -> impl Future<Output = Result<Option<DocVersion>, Error>> + Send;
}

/// The ports and look-ups `handle` uses.
pub struct Deps<'a, S: ?Sized, A: ?Sized, N: ?Sized, T, F> {
    /// M09 `TradeService`, for `edit` only.
    pub trades: &'a S,
    /// M05 `AliasMatcher`.
    pub alias: &'a A,
    /// M22 `Notify`, for `file_send` only.
    pub notify: &'a N,
    /// Trade look-up.
    pub lookup: &'a T,
    /// Allotment file look-up.
    pub files: &'a F,
}

/// What the caller sends back to the group; `chat_jid` is always the message's chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A text reply.
    Reply {
        /// Chat to reply in.
        chat_jid: String,
        /// Reply text.
        text: String,
    },
    /// A stored file to send.
    File {
        /// Chat to send to.
        chat_jid: String,
        /// The file's `doc_id`.
        doc_id: DocId,
        /// The file's version N.
        ver: i32,
        /// sha256 of the stored asset.
        asset_sha256: [u8; 32],
        /// Caption from `Notify::file_send`.
        caption: String,
    },
    /// Ask the group; nothing was written.
    Ask {
        /// Chat to ask in.
        chat_jid: String,
        /// The question.
        question: String,
    },
    /// Not a status, edit or file message.
    NotMine,
}

/// A party named in the intent, after `AliasMatcher`.
enum PartyRef {
    /// The intent names no party.
    Absent,
    /// Unknown or `AMBIGUOUS`: ask.
    Unclear,
    /// Exactly one party.
    Found(PartyId),
}

/// Routes `msg` by `intent.kind`, then by edit / reply-to (FR-62, FR-64, FR-111).
pub async fn handle<S, A, N, T, F>(
    msg: &WaInbound,
    intent: &Intent,
    deps: &Deps<'_, S, A, N, T, F>,
) -> Result<Outcome, Error>
where
    S: TradeService + ?Sized,
    A: AliasMatcher + ?Sized,
    N: Notify + ?Sized,
    T: TradeLookup,
    F: AllotmentFileLookup,
{
    match intent.kind.as_deref() {
        Some(KIND_STATUS) => status(msg, intent, deps).await,
        Some(KIND_FILE) => file(msg, intent, deps).await,
        _ if msg.edited || msg.reply_to_msg_id.is_some() => edit(msg, intent, deps).await,
        _ => Ok(Outcome::NotMine),
    }
}

/// FR-62: the trade the question points at, by replied-to message or by party. No writes.
async fn status<S, A, N, T, F>(
    msg: &WaInbound,
    intent: &Intent,
    deps: &Deps<'_, S, A, N, T, F>,
) -> Result<Outcome, Error>
where
    S: TradeService + ?Sized,
    A: AliasMatcher + ?Sized,
    N: Notify + ?Sized,
    T: TradeLookup,
    F: AllotmentFileLookup,
{
    let candidates = match &msg.reply_to_msg_id {
        Some(reply_to) => deps.lookup.by_source_msg(reply_to).await?,
        None => match party(deps.alias, intent)? {
            PartyRef::Found(p) => deps.lookup.by_party(p, intent.qty).await?,
            PartyRef::Absent | PartyRef::Unclear => return Ok(ask(msg, ASK_WHICH_PARTY)),
        },
    };
    let mut it = candidates.iter();
    Ok(match (it.next(), it.next()) {
        (None, _) => reply(msg, STATUS_NOT_POSTED.to_owned()),
        (Some(t), None) => reply(
            msg,
            format!("{STATUS_POSTED} {} v{}.", t.r#ref, t.version.get()),
        ),
        (Some(_), Some(_)) => which_trade(msg, &candidates),
    })
}

/// FR-64: one `TradeService::edit` of the trade made from the edited or replied-to message.
async fn edit<S, A, N, T, F>(
    msg: &WaInbound,
    intent: &Intent,
    deps: &Deps<'_, S, A, N, T, F>,
) -> Result<Outcome, Error>
where
    S: TradeService + ?Sized,
    A: AliasMatcher + ?Sized,
    N: Notify + ?Sized,
    T: TradeLookup,
    F: AllotmentFileLookup,
{
    let names_party = intent.party_match.is_some() || intent.party_raw.is_some();
    let edits = intent.side.is_some()
        || intent.qty.is_some()
        || intent.premium.is_some()
        || intent.gst_incl_price.is_some()
        || names_party;
    let fixes = intent.mcx.is_some() || intent.fix_lines.is_some();
    // MCX fixes and part-fix lines belong to the trade units (FR-50, FR-69).
    if fixes && !edits {
        return Ok(Outcome::NotMine);
    }
    if fixes
        || !intent.unsure_fields.is_empty()
        || intent.commodity.is_some()
        || intent.price_type.is_some()
        || (intent.qty.is_some() && intent.unit.is_none())
    {
        return Ok(ask(msg, ASK_EDIT_UNCLEAR));
    }
    let counterparty = match party(deps.alias, intent)? {
        PartyRef::Absent => None,
        PartyRef::Unclear => return Ok(ask(msg, ASK_WHICH_PARTY)),
        PartyRef::Found(p) => Some(p),
    };
    let source_msg = if msg.edited {
        &msg.msg_id
    } else {
        match &msg.reply_to_msg_id {
            Some(id) => id,
            None => return Ok(Outcome::NotMine),
        }
    };
    let candidates = deps.lookup.by_source_msg(source_msg).await?;
    let mut it = candidates.iter();
    let trade = match (it.next(), it.next()) {
        (None, _) => return Ok(ask(msg, ASK_NO_TRADE)),
        (Some(t), None) => t,
        (Some(_), Some(_)) => return Ok(which_trade(msg, &candidates)),
    };
    let Some(patch) = patch(trade, intent, counterparty) else {
        return Ok(ask(msg, ASK_EDIT_UNCLEAR));
    };
    if patch == TradePatch::default() {
        return Ok(ask(msg, ASK_NOTHING_CHANGES));
    }
    let mut ctx = WriteCtx::new(Source::Wa, msg.sender.clone());
    ctx.msg_id = Some(msg.msg_id.clone());
    let saved = deps
        .trades
        .edit(&ctx, trade.id, trade.version, patch)
        .await?;
    Ok(reply(
        msg,
        format!("{EDIT_SAVED} {} to v{}.", saved.r#ref, saved.version.get()),
    ))
}

/// The fields the intent states that differ from `trade`; `None` when the qty unit does not match.
fn patch(trade: &Trade, intent: &Intent, counterparty: Option<PartyId>) -> Option<TradePatch> {
    let mut p = TradePatch::default();
    p.side = intent.side.filter(|s| *s != trade.side);
    p.counterparty_id = counterparty.filter(|c| *c != trade.counterparty_id);
    p.premium_paise = intent.premium.filter(|m| Some(*m) != trade.premium_paise);
    p.gst_incl_price_paise = intent
        .gst_incl_price
        .filter(|m| Some(*m) != trade.gst_incl_price_paise);
    if let Some(value) = intent.qty {
        let unit = intent.unit.as_deref()?;
        if unit != trade.qty.unit_code {
            return None;
        }
        if value != trade.qty.value {
            p.qty = Some(UnitQty::new(value, unit));
        }
    }
    Some(p)
}

/// FR-111: the party's current allotment file, captioned by `Notify::file_send`. No writes.
async fn file<S, A, N, T, F>(
    msg: &WaInbound,
    intent: &Intent,
    deps: &Deps<'_, S, A, N, T, F>,
) -> Result<Outcome, Error>
where
    S: TradeService + ?Sized,
    A: AliasMatcher + ?Sized,
    N: Notify + ?Sized,
    T: TradeLookup,
    F: AllotmentFileLookup,
{
    let PartyRef::Found(p) = party(deps.alias, intent)? else {
        return Ok(ask(msg, ASK_WHICH_PARTY));
    };
    let Some(doc) = deps.files.current_for_party(p).await? else {
        return Ok(reply(msg, NO_FILE.to_owned()));
    };
    let caption = deps.notify.file_send(&doc)?;
    Ok(Outcome::File {
        chat_jid: msg.chat_jid.clone(),
        doc_id: doc.doc_id,
        ver: doc.ver,
        asset_sha256: doc.asset_sha256,
        caption,
    })
}

/// Resolves `party_match`, else `party_raw`; `AMBIGUOUS` from the matcher becomes `Unclear`.
fn party<A: AliasMatcher + ?Sized>(alias: &A, intent: &Intent) -> Result<PartyRef, Error> {
    let Some(text) = intent
        .party_match
        .as_deref()
        .or(intent.party_raw.as_deref())
    else {
        return Ok(PartyRef::Absent);
    };
    match alias.match_alias(text) {
        Ok(Some(p)) => Ok(PartyRef::Found(p)),
        Ok(None) => Ok(PartyRef::Unclear),
        Err(e) if e.code == ErrorCode::Ambiguous => Ok(PartyRef::Unclear),
        Err(e) => Err(e),
    }
}

fn reply(msg: &WaInbound, text: String) -> Outcome {
    Outcome::Reply {
        chat_jid: msg.chat_jid.clone(),
        text,
    }
}

fn ask(msg: &WaInbound, question: &str) -> Outcome {
    Outcome::Ask {
        chat_jid: msg.chat_jid.clone(),
        question: question.to_owned(),
    }
}

/// Asks which of `candidates` is meant, naming every ref.
fn which_trade(msg: &WaInbound, candidates: &[Trade]) -> Outcome {
    let refs: Vec<&str> = candidates.iter().map(|t| t.r#ref.as_str()).collect();
    Outcome::Ask {
        chat_jid: msg.chat_jid.clone(),
        question: format!("{ASK_WHICH_TRADE} {}", refs.join(", ")),
    }
}
