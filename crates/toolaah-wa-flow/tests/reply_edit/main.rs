//! U1.58 M24 `reply_edit` tests: status (AT-FR-62-a), versioned edit (AT-FR-64-a) and allotment
//! file ask (AT-FR-111-a) against the mocked M05/M09/M22 ports and fake look-ups.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_111;
mod at_fr_62;
mod at_fr_64;
mod errors;
mod port;

use std::sync::Mutex;

use toolaah_ports::{
    DocState, DocVersion, Error, ErrorCode, Intent, MockAliasMatcher, MockNotify, MockTradeService,
    PricingType, ReallotState, Side, Trade, TradeCreate, UnitQty, UtcTime, WaInbound,
};
use toolaah_types::{CommodityId, DocId, DocVersionId, Money, PartyId, Qty, TradeId, Version};
use toolaah_wa_flow::reply_edit::{AllotmentFileLookup, Deps, Outcome, TradeLookup, handle};

pub const CHAT: &str = "120363000000000001@g.us";
pub const SENDER: &str = "919876543210";
pub const MSG: &str = "wamid.NEW";
pub const OLD: &str = "wamid.OLD";
pub const P1: PartyId = PartyId::new(1);
pub const P2: PartyId = PartyId::new(2);

/// Trade `id` with `ref`, buying 1 kg gold from `P1` at `version`.
pub fn trade(id: i64, r#ref: &str, version: i32) -> Trade {
    let body = TradeCreate::new(
        Side::Buy,
        PricingType::Outright,
        "BOOK",
        P1,
        CommodityId::new(7),
        UnitQty::new(Qty::from_e4(10_000), "kg"),
    );
    let mut t = Trade::new(
        TradeId::new(id),
        r#ref,
        Version::new(version),
        ReallotState::Done,
        body,
    );
    t.premium_paise = Some(Money::from_paise(50_000));
    t
}

/// Current allotment file of a party.
pub fn doc() -> DocVersion {
    DocVersion::new(
        DocVersionId::new(91),
        DocId::new(90),
        3,
        [7u8; 32],
        DocState::Issued,
    )
}

/// A new (not edited, not a reply) message in the group.
pub fn msg() -> WaInbound {
    WaInbound::new(MSG, CHAT, SENDER, UtcTime::from_unix_micros(0), false)
}

/// A reply to `OLD`.
pub fn reply_msg() -> WaInbound {
    let mut m = msg();
    m.reply_to_msg_id = Some(OLD.to_owned());
    m
}

/// An edit of the message `MSG` itself.
pub fn edited_msg() -> WaInbound {
    WaInbound::new(MSG, CHAT, SENDER, UtcTime::from_unix_micros(0), true)
}

/// Intent of `kind` naming `party`.
pub fn intent(kind: Option<&str>, party: Option<&str>) -> Intent {
    let mut i = Intent::default();
    i.kind = kind.map(str::to_owned);
    i.party_match = party.map(str::to_owned);
    i
}

/// Hand-written `TradeLookup` fake: returns `trades` (or fails with `fail`) and records each call.
pub struct FakeTrades {
    pub trades: Vec<Trade>,
    pub fail: Option<ErrorCode>,
    pub msg_calls: Mutex<Vec<String>>,
    pub party_calls: Mutex<Vec<(PartyId, Option<Qty>)>>,
}

impl FakeTrades {
    pub fn with(trades: Vec<Trade>) -> FakeTrades {
        FakeTrades {
            trades,
            fail: None,
            msg_calls: Mutex::new(Vec::new()),
            party_calls: Mutex::new(Vec::new()),
        }
    }

    pub fn failing(code: ErrorCode) -> FakeTrades {
        let mut f = FakeTrades::with(Vec::new());
        f.fail = Some(code);
        f
    }

    fn answer(&self) -> Result<Vec<Trade>, Error> {
        match self.fail {
            Some(code) => Err(Error::new(code, "lookup failed")),
            None => Ok(self.trades.clone()),
        }
    }

    pub fn msg_calls(&self) -> Vec<String> {
        self.msg_calls.lock().unwrap().clone()
    }

    pub fn party_calls(&self) -> Vec<(PartyId, Option<Qty>)> {
        self.party_calls.lock().unwrap().clone()
    }
}

impl TradeLookup for FakeTrades {
    async fn by_source_msg(&self, msg_id: &str) -> Result<Vec<Trade>, Error> {
        self.msg_calls.lock().unwrap().push(msg_id.to_owned());
        self.answer()
    }

    async fn by_party(&self, party: PartyId, qty: Option<Qty>) -> Result<Vec<Trade>, Error> {
        self.party_calls.lock().unwrap().push((party, qty));
        self.answer()
    }
}

/// Hand-written `AllotmentFileLookup` fake.
pub struct FakeFiles {
    pub doc: Option<DocVersion>,
    pub fail: Option<ErrorCode>,
    pub calls: Mutex<Vec<PartyId>>,
}

impl FakeFiles {
    pub fn with(doc: Option<DocVersion>) -> FakeFiles {
        FakeFiles {
            doc,
            fail: None,
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn failing(code: ErrorCode) -> FakeFiles {
        let mut f = FakeFiles::with(None);
        f.fail = Some(code);
        f
    }

    pub fn calls(&self) -> Vec<PartyId> {
        self.calls.lock().unwrap().clone()
    }
}

impl AllotmentFileLookup for FakeFiles {
    async fn current_for_party(&self, party: PartyId) -> Result<Option<DocVersion>, Error> {
        self.calls.lock().unwrap().push(party);
        match self.fail {
            Some(code) => Err(Error::new(code, "file lookup failed")),
            None => Ok(self.doc),
        }
    }
}

/// Alias matcher resolving `ACME` to `P1`, `BETA` to `P2`, `TWIN` to `AMBIGUOUS` and the rest to unknown.
pub fn aliases() -> MockAliasMatcher {
    let mut m = MockAliasMatcher::new();
    m.expect_match_alias().returning(|text| match text {
        "ACME" => Ok(Some(P1)),
        "BETA" => Ok(Some(P2)),
        "TWIN" => Err(Error::new(ErrorCode::Ambiguous, "two parties")),
        _ => Ok(None),
    });
    m
}

/// Trade service that fails the test on any call.
pub fn no_trade_writes() -> MockTradeService {
    let mut s = MockTradeService::new();
    s.expect_edit().times(0);
    s
}

/// Runs `handle` and checks the WA text of the outcome carries no error code.
pub async fn run(
    msg: &WaInbound,
    intent: &Intent,
    trades: &MockTradeService,
    alias: &MockAliasMatcher,
    notify: &MockNotify,
    lookup: &FakeTrades,
    files: &FakeFiles,
) -> Result<Outcome, Error> {
    let deps = Deps {
        trades,
        alias,
        notify,
        lookup,
        files,
    };
    let out = handle(msg, intent, &deps).await;
    if let Ok(o) = &out {
        assert_no_error_code(o);
    }
    out
}

/// Every `Reply` text and `Ask` question is free of every `ErrorCode::as_str()` value.
pub fn assert_no_error_code(out: &Outcome) {
    let text = match out {
        Outcome::Reply { text, .. } => text,
        Outcome::Ask { question, .. } => question,
        _ => return,
    };
    for code in ErrorCode::ALL.iter() {
        assert!(
            !text.contains(code.as_str()),
            "WA text {text:?} shows {}",
            code.as_str()
        );
    }
}

pub fn reply_text(out: &Outcome) -> &str {
    match out {
        Outcome::Reply { chat_jid, text } => {
            assert_eq!(chat_jid, CHAT);
            text
        }
        other => panic!("expected Reply, got {other:?}"),
    }
}

pub fn ask_question(out: &Outcome) -> &str {
    match out {
        Outcome::Ask { chat_jid, question } => {
            assert_eq!(chat_jid, CHAT);
            question
        }
        other => panic!("expected Ask, got {other:?}"),
    }
}
