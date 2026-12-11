//! U2.43 M09 `confirm_hook` tests: confirm only a complete client trade with MCX and premium
//! booked, once (AT-FR-73-c; 04-lld/07-delta-v038-confirm.md §1, 06-delta-v032-data.md §2).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on the sink fake; it is allowed in this test target only.
#![allow(clippy::result_large_err)]

use toolaah_ports::{
    Error, PartyRole, PricingType, ReallotState, Side, Trade, TradeCreate, UnitQty,
};
use toolaah_trade::confirm_hook::{ConfirmDecision, ConfirmSink, SkipReason, decide, on_trade};
use toolaah_types::{CommodityId, Money, PartyId, Qty, TradeId, Version};

/// Sink fake: records every requested trade id.
#[derive(Default)]
struct FakeSink {
    calls: Vec<TradeId>,
}

impl ConfirmSink for FakeSink {
    fn request(&mut self, trade_id: TradeId) -> Result<(), Error> {
        self.calls.push(trade_id);
        Ok(())
    }
}

/// Serial 111 trade with MCX and premium booked.
fn booked() -> Trade {
    let body = TradeCreate::new(
        Side::Buy,
        PricingType::FixedMcx,
        "standard",
        PartyId::new(11),
        CommodityId::new(1),
        UnitQty::new(Qty::from_e4(955 * 10_000), "kg"),
    );
    let mut t = Trade::new(
        TradeId::new(111),
        "T-111",
        Version::INITIAL,
        ReallotState::Done,
        body,
    );
    t.mcx_paise = Some(Money::from_paise(15_375_200));
    t.premium_paise = Some(Money::from_paise(-30_000));
    t
}

fn run(trade: &Trade, role: PartyRole, complete: bool) -> (ConfirmDecision, Vec<TradeId>) {
    let mut sink = FakeSink::default();
    let d = on_trade(trade, role, complete, &mut sink).expect("on_trade");
    (d, sink.calls)
}

#[test]
fn at_fr_73_c() {
    let t = booked();
    let (d, calls) = run(&t, PartyRole::Client, false);
    assert_eq!(d, ConfirmDecision::Skipped(SkipReason::Incomplete));
    assert!(calls.is_empty());

    let (d, calls) = run(&t, PartyRole::Client, true);
    assert_eq!(d, ConfirmDecision::Due);
    assert_eq!(calls, vec![TradeId::new(111)]);
}

#[test]
fn supplier_or_incomplete_enqueues_zero() {
    let t = booked();
    for (role, complete) in [
        (PartyRole::Client, false),
        (PartyRole::Supplier, true),
        (PartyRole::Supplier, false),
    ] {
        let (d, calls) = run(&t, role, complete);
        assert!(calls.is_empty(), "{role:?} complete={complete}");
        let want = if role == PartyRole::Supplier {
            SkipReason::NotClient
        } else {
            SkipReason::Incomplete
        };
        assert_eq!(d, ConfirmDecision::Skipped(want));
        assert_eq!(decide(&t, role, complete), d);
    }
}

#[test]
fn no_confirm_if_mcx_missing() {
    let mut t = booked();
    t.mcx_paise = None;
    let (d, calls) = run(&t, PartyRole::Client, true);
    assert_eq!(d, ConfirmDecision::Skipped(SkipReason::McxMissing));
    assert!(calls.is_empty());
}

#[test]
fn no_confirm_if_premium_missing() {
    let mut t = booked();
    t.premium_paise = None;
    let (d, calls) = run(&t, PartyRole::Client, true);
    assert_eq!(d, ConfirmDecision::Skipped(SkipReason::PremiumMissing));
    assert!(calls.is_empty());
}

#[test]
fn confirm_once_after_missing_field_booked() {
    let mut t = booked();
    t.premium_paise = None;
    let mut sink = FakeSink::default();
    let d = on_trade(&t, PartyRole::Client, true, &mut sink).expect("first");
    assert_eq!(d, ConfirmDecision::Skipped(SkipReason::PremiumMissing));
    assert!(sink.calls.is_empty());

    t.premium_paise = Some(Money::from_paise(-30_000));
    let d = on_trade(&t, PartyRole::Client, true, &mut sink).expect("second");
    assert_eq!(d, ConfirmDecision::Due);
    assert_eq!(sink.calls, vec![TradeId::new(111)]);
}
