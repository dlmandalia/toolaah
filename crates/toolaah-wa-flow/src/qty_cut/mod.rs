#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! U2.29 M24 `qty_cut` routing (FR-126, FR-128; F12; 04-lld/05-delta-v027-layout §1).
//!
//! `QtyCutRouter::qty_cut` hands a parsed `qty_cut` to M38, which opens the `settle_prem` ask
//! (04-lld/05-delta-v027-notes §2). `QtyCutRouter::answer` sends a `settle_prem` answer only to
//! the M38 confirm, so M20 never marks that ask ANSWERED (F12); every other answer goes to
//! `Asks::answer`. M24 never opens an ask through M20, parses nothing, writes nothing and caches
//! nothing: every write, the ask CAS and the LKS post are M38's (04-lld/05-delta-v027-txn §2-§5).
//! Every `Err` is returned as received (04-lld/00-error-codes §1).
//!
//! [`premium_paise`] (CR-165) reads a group reply as the buyback premium in rupees per kg and gives
//! integer paise per kg, the only answer the M38 confirm takes: the trimmed text, an optional
//! leading `₹` or `rs` (any case, one optional space after it), an optional `-`, then ASCII digits
//! with an optional `.` and 1 or 2 decimals. Anything else, and an `i64` overflow, is `None`.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use toolaah_ports::{
    AskKind, AskRef, Asks, Error, Note, QtyCut, SettleService, Settlement, Source, WriteCtx,
};
use toolaah_types::{AskId, Money, Qty, TradeId, Version};

/// Kind of the ask an inbound answer replies to; the caller supplies it.
///
/// Stand-in until `AskKind::SettlePrem` lands in `toolaah_ports` (evidence/U2.29/defects.md D1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InboundAskKind {
    /// `settle_prem` (04-lld/05-delta-v027-notes §2): routed only to the M38 confirm.
    SettlePrem,
    /// Any M20 ask kind: routed to `Asks::answer`.
    Ask(AskKind),
}

/// An already-parsed WA `qty_cut` (04-lld/05-delta-v027-notes §2 payload).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QtyCutIntent {
    /// Trade id.
    pub trade: TradeId,
    /// `trade.version` the cut was made against (F6).
    pub version: Version,
    /// Qty to cut, 1e-4 base unit.
    pub qty: Qty,
    /// Sq-off MCX, paise.
    pub sqoff_mcx: Money,
    /// WA message id of the cut; `None` for a UI cut.
    pub cut_msg_id: Option<String>,
    /// Sender X, the member who posted the cut.
    pub sender: String,
    /// Chat the cut came from; `SettleService::qty_cut` takes no chat (defects.md D2).
    pub chat_jid: String,
}

/// An inbound answer to an open ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskAnswer {
    /// The ask answered.
    pub ask: AskId,
    /// Its kind.
    pub kind: InboundAskKind,
    /// Answer text as received.
    pub answer: String,
    /// WA number of the answering member.
    pub sender: String,
    /// WA message id of the answer.
    pub msg_id: String,
}

/// Where an answer went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Routed {
    /// M38 confirmed the `settle_prem` ask; the note is `None` when diff = 0 (boxed: >= 352 bytes).
    Settled(Box<(Settlement, Option<Note>)>),
    /// M20 took the answer.
    Answered,
}

/// M24 `qty_cut` router over the M20 and M38 ports; it holds nothing else.
pub struct QtyCutRouter<'a, A: ?Sized, S: ?Sized> {
    asks: &'a A,
    settle: &'a S,
}

impl<'a, A: Asks + ?Sized, S: SettleService + ?Sized> QtyCutRouter<'a, A, S> {
    /// Router over M20 `asks` and M38 `settle`.
    pub fn new(asks: &'a A, settle: &'a S) -> QtyCutRouter<'a, A, S> {
        QtyCutRouter { asks, settle }
    }

    /// Opens the `settle_prem` ask through M38 once, with sender X as the actor (FR-126, FR-128).
    pub async fn qty_cut(&self, cut: &QtyCutIntent) -> Result<AskRef, Error> {
        let mut ctx = WriteCtx::new(Source::Wa, cut.sender.as_str());
        ctx.msg_id = cut.cut_msg_id.clone();
        let body = QtyCut {
            qty: cut.qty,
            sqoff_mcx_paise: cut.sqoff_mcx,
        };
        self.settle
            .qty_cut(&ctx, cut.trade, Some(cut.version), body)
            .await
    }

    /// Routes an answer: `settle_prem` only to the M38 confirm with the answerer as the claim
    /// (F12), any other kind only to `Asks::answer`.
    pub async fn answer(&self, ans: &AskAnswer) -> Result<Routed, Error> {
        let mut ctx = WriteCtx::new(Source::Wa, ans.sender.as_str());
        ctx.msg_id = Some(ans.msg_id.clone());
        match ans.kind {
            InboundAskKind::SettlePrem => {
                let settled = self
                    .settle
                    .confirm(&ctx, ans.ask, ans.answer.clone())
                    .await?;
                Ok(Routed::Settled(Box::new(settled)))
            }
            InboundAskKind::Ask(_) => {
                self.asks.answer(&ctx, ans.ask, ans.answer.clone()).await?;
                Ok(Routed::Answered)
            }
        }
    }
}

/// A reply in rupees per kg as paise per kg (module doc): `300` is `30000`, `₹ 300.5` is `30050`;
/// `None` for anything that is not such a number.
pub fn premium_paise(text: &str) -> Option<i64> {
    let text = text.trim();
    let rest = text.strip_prefix('₹').or_else(|| {
        text.get(..2)
            .filter(|p| p.eq_ignore_ascii_case("rs"))
            .and_then(|_| text.get(2..))
    });
    let text = match rest {
        Some(r) => r.strip_prefix(' ').unwrap_or(r),
        None => text,
    };
    let (minus, text) = match text.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, text),
    };
    let (whole, decimals) = match text.split_once('.') {
        Some((w, d)) => (w, Some(d)),
        None => (text, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) {
        return None;
    }
    let fraction = match decimals {
        None => 0,
        Some(d) if digits(d) && d.len() == 1 => d.parse::<i64>().ok()? * 10,
        Some(d) if digits(d) && d.len() == 2 => d.parse::<i64>().ok()?,
        Some(_) => return None,
    };
    let paise = whole
        .parse::<i64>()
        .ok()?
        .checked_mul(100)?
        .checked_add(fraction)?;
    Some(if minus { -paise } else { paise })
}
