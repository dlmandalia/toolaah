//! U2.29 M24 `qty_cut` routing tests (AT-FR-126-b, AT-FR-126-c, AT-FR-128-a, AT-FR-128-b): M20 is
//! `MockAsks`, M38 is `MockSettleService` with every call recorded; each test checks which port
//! was called, with what, and which was never called. `premium` covers the CR-165 premium parse.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_126_b;
mod at_fr_126_c;
mod at_fr_128_a;
mod at_fr_128_b;
mod premium;

use std::sync::{Arc, Mutex};

use toolaah_ports::{
    AskRef, Error, ErrorCode, IstDate, MockAsks, MockSettleService, QtyCut, Settlement, UtcTime,
    WriteCtx,
};
use toolaah_types::{AskId, Money, Qty, TradeId, Version};
use toolaah_wa_flow::qty_cut::{AskAnswer, InboundAskKind, QtyCutIntent};

pub const CHAT: &str = "120363000000000001@g.us";
/// Sender X: the member who posts the cut.
pub const X: &str = "919800000001";
/// Member Y: a different member who answers the `settle_prem` ask.
pub const Y: &str = "919800000002";
pub const TRADE: TradeId = TradeId::new(42);
pub const VERSION: Version = Version::new(7);
pub const QTY: Qty = Qty::from_e4(50_000);
pub const SQOFF: Money = Money::from_paise(9_150_000);
/// First ask id M38 hands out; each further open adds one.
pub const FIRST_ASK: i64 = 101;

/// A parsed WA `qty_cut` from X with cut message `msg`.
pub fn cut(msg: &str) -> QtyCutIntent {
    QtyCutIntent {
        trade: TRADE,
        version: VERSION,
        qty: QTY,
        sqoff_mcx: SQOFF,
        cut_msg_id: Some(msg.to_owned()),
        sender: X.to_owned(),
        chat_jid: CHAT.to_owned(),
    }
}

/// An answer `text` from `sender` (message `msg`) to ask `ask` of `kind`.
pub fn answer(ask: AskId, kind: InboundAskKind, text: &str, sender: &str, msg: &str) -> AskAnswer {
    AskAnswer {
        ask,
        kind,
        answer: text.to_owned(),
        sender: sender.to_owned(),
        msg_id: msg.to_owned(),
    }
}

/// M20 that fails the test on any `open` or `answer`.
pub fn no_m20() -> MockAsks {
    let mut m = MockAsks::new();
    m.expect_open().never();
    m.expect_answer().never();
    m
}

/// One recorded `SettleService::qty_cut` call (the open-settle-ask hand-off).
#[derive(Clone, Debug)]
pub struct CutCall {
    pub ctx: WriteCtx,
    pub trade: TradeId,
    pub expected: Option<Version>,
    pub cut: QtyCut,
}

/// One recorded `SettleService::confirm` call.
#[derive(Clone, Debug)]
pub struct ConfirmCall {
    pub ctx: WriteCtx,
    pub ask: AskId,
    pub answer: String,
}

/// Every M38 call the router made.
#[derive(Clone, Default)]
pub struct Recorded {
    cuts: Arc<Mutex<Vec<CutCall>>>,
    confirms: Arc<Mutex<Vec<ConfirmCall>>>,
}

impl Recorded {
    pub fn cuts(&self) -> Vec<CutCall> {
        self.cuts.lock().unwrap().clone()
    }

    pub fn confirms(&self) -> Vec<ConfirmCall> {
        self.confirms.lock().unwrap().clone()
    }
}

/// M38 that opens exactly `opens` asks (ids from `FIRST_ASK`) and confirms exactly `confirms`.
pub fn settle(opens: usize, confirms: usize) -> (MockSettleService, Recorded) {
    let rec = Recorded::default();
    let mut m = MockSettleService::new();
    let cuts = Arc::clone(&rec.cuts);
    m.expect_qty_cut()
        .times(opens)
        .returning(move |ctx, trade, expected, cut| {
            let mut c = cuts.lock().unwrap();
            c.push(CutCall {
                ctx: ctx.clone(),
                trade,
                expected,
                cut,
            });
            let n = i64::try_from(c.len()).unwrap();
            let id = FIRST_ASK + n - 1;
            Ok(AskRef::new(AskId::new(id), format!("Q-{id:03}")))
        });
    let done = Arc::clone(&rec.confirms);
    m.expect_confirm()
        .times(confirms)
        .returning(move |ctx, ask, answer| {
            done.lock().unwrap().push(ConfirmCall {
                ctx: ctx.clone(),
                ask,
                answer,
            });
            Ok((settlement(ask), None))
        });
    (m, rec)
}

/// M38 whose one `qty_cut` fails with `code`; it confirms nothing.
pub fn settle_open_fails(code: ErrorCode) -> (MockSettleService, Recorded) {
    let rec = Recorded::default();
    let mut m = MockSettleService::new();
    let cuts = Arc::clone(&rec.cuts);
    m.expect_qty_cut()
        .times(1)
        .returning(move |ctx, trade, expected, cut| {
            cuts.lock().unwrap().push(CutCall {
                ctx: ctx.clone(),
                trade,
                expected,
                cut,
            });
            Err(Error::new(code, "open failed"))
        });
    m.expect_confirm().never();
    (m, rec)
}

/// M38 whose one `confirm` fails with `code`; it opens nothing.
pub fn settle_confirm_fails(code: ErrorCode) -> (MockSettleService, Recorded) {
    let rec = Recorded::default();
    let mut m = MockSettleService::new();
    m.expect_qty_cut().never();
    let done = Arc::clone(&rec.confirms);
    m.expect_confirm()
        .times(1)
        .returning(move |ctx, ask, answer| {
            done.lock().unwrap().push(ConfirmCall {
                ctx: ctx.clone(),
                ask,
                answer,
            });
            Err(Error::new(code, "confirm failed"))
        });
    (m, rec)
}

/// A diff = 0 settlement for `ask` (no note).
pub fn settlement(ask: AskId) -> Settlement {
    let at = UtcTime::from_unix_micros(0);
    Settlement {
        id: toolaah_ports::SettlementId::new(1),
        trade_id: TRADE,
        ask_id: ask,
        cut_msg_id: None,
        qty: QTY,
        sell_net: SQOFF,
        buyback_net: SQOFF,
        diff_per_kg: Money::from_paise(0),
        sqoff_mcx: SQOFF,
        amount_rupee: 0,
        trade_version: VERSION,
        settle_dup_key: Vec::new(),
        dup_ord: 0,
        today_ist: IstDate::from_utc(at),
        at,
    }
}
