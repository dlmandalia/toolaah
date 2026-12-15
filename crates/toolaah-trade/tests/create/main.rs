//! U1.14 M09 `create` tests: `TradeCreator` against a mocked `CreateStore`
//! (AT-FR-7-a, AT-FR-16-a, AT-FR-17-a, AT-FR-57-a, AT-FR-104-a, AT-FR-1-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_1;
mod at_fr_104;
mod at_fr_16;
mod at_fr_17;
mod at_fr_57;
mod at_fr_7;
mod errors;
mod in_tx_order;
mod port;

use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::mock;
use toolaah_ports::{
    Error, ErrorCode, PricingType, ReallotState, Side, Source, TradeCreate, UnitQty, WriteCtx,
};
use toolaah_trade::create::{CreateStore, CreatedRow, NewTrade, TradeCreator};
use toolaah_types::{CommodityId, Money, PartyId, Qty, TradeId, Version};

mock! {
    pub Store {}

    #[async_trait]
    impl CreateStore for Store {
        async fn insert(&self, row: NewTrade) -> Result<CreatedRow, Error>;
    }
}

/// Runs a future that never waits; mock store futures are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

pub const T1: TradeId = TradeId::new(41);
pub const REF: &str = "T-0041";
pub const CP: PartyId = PartyId::new(7);
pub const GOLD: CommodityId = CommodityId::new(3);

/// The row the mocked store assigns.
pub fn row() -> CreatedRow {
    CreatedRow {
        id: T1,
        r#ref: REF.to_string(),
        version: Version::INITIAL,
        reallot_state: ReallotState::Pending,
    }
}

/// A complete `NORMAL` trade of 1 kg for `pricing_type`: every rate field it needs is set.
pub fn body(side: Side, pricing_type: PricingType) -> TradeCreate {
    let mut b = TradeCreate::new(
        side,
        pricing_type,
        "NORMAL",
        CP,
        GOLD,
        UnitQty::new(Qty::from_e4(10_000), "KG"),
    );
    match pricing_type {
        PricingType::FixedMcx => {
            b.premium_paise = Some(Money::from_paise(50_000));
            b.mcx_paise = Some(Money::from_paise(7_500_000));
        }
        PricingType::UnfixedMcxLater => b.premium_paise = Some(Money::from_paise(50_000)),
        PricingType::Outright => b.gst_incl_price_paise = Some(Money::from_paise(7_800_000)),
        PricingType::SpotUsd => {
            b.spot_usd_oz_e4 = Some(26_500_000);
            b.spot_prem_usd_oz_e4 = Some(20_000);
            b.fx_usd_inr_e4 = Some(840_000);
            b.duty_inr_per_unit_paise = Some(Money::from_paise(60_000));
        }
        _ => {}
    }
    b
}

/// A UI write context with message id `m-1`.
pub fn ctx(source: Source) -> WriteCtx {
    let mut c = WriteCtx::new(source, "ui");
    c.msg_id = Some("m-1".to_string());
    c
}

/// A store that expects exactly one `insert`, keeps its `NewTrade` in `seen` and returns `row()`.
pub fn store_capturing(seen: &Arc<Mutex<Vec<NewTrade>>>) -> MockStore {
    let seen = Arc::clone(seen);
    let mut store = MockStore::new();
    store
        .expect_insert()
        .times(1)
        .returning(move |new: NewTrade| {
            seen.lock().unwrap().push(new);
            Ok(row())
        });
    store
}

pub fn creator(store: MockStore) -> TradeCreator<MockStore> {
    TradeCreator::new(store)
}

/// Asserts `err` is `code` and its only field is `field`.
pub fn assert_err(err: &Error, code: ErrorCode, field: &str) {
    assert_eq!(err.code, code, "{err:?}");
    assert_eq!(err.fields.len(), 1, "{err:?}");
    assert_eq!(err.fields[0].path, field, "{err:?}");
}
