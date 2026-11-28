//! Fixtures, a mock that allows no calls, and a single-poll executor (no tokio in this crate).

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use toolaah_ports::{
    MockTradeService, PricingType, ReallotState, Side, Source, Trade, TradeCreate, UnitQty,
    WriteCtx,
};
use toolaah_types::{CommodityId, Money, PartyId, Qty, TradeId, Version};

/// Polls `fut` once; the mock port resolves at once, so `Pending` fails the test.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    let poll = fut.as_mut().poll(&mut cx);
    assert!(poll.is_ready(), "future was pending after one poll");
    match poll {
        Poll::Ready(out) => out,
        Poll::Pending => unreachable!("checked above"),
    }
}

/// UI write context.
pub fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

/// Trade with no rate fields set.
pub fn trade(pricing_type: PricingType, version: Version) -> Trade {
    let body = TradeCreate::new(
        Side::Buy,
        pricing_type,
        "standard",
        PartyId::new(11),
        CommodityId::new(1),
        UnitQty::new(Qty::from_e4(1_000_000), "g"),
    );
    Trade::new(TradeId::new(42), "T-42", version, ReallotState::Done, body)
}

/// `FixedMcx` trade with MCX and no premium (GC-03a).
pub fn mcx_only(version: Version, mcx_paise: i64) -> Trade {
    let mut t = trade(PricingType::FixedMcx, version);
    t.mcx_paise = Some(Money::from_paise(mcx_paise));
    t
}

/// Mock that fails the test on any `TradeService` call.
pub fn mock_no_calls() -> MockTradeService {
    let mut mock = MockTradeService::new();
    mock.expect_create().never();
    mock.expect_edit().never();
    mock.expect_fix().never();
    mock.expect_cancel().never();
    mock.expect_total().never();
    mock.expect_more().never();
    mock.expect_side_fix().never();
    mock
}
