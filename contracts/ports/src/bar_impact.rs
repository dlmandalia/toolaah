//! Bar edit and allotment impact DTOs (04-lld/00-contracts-api §4; paths/stock.yaml `patchBar`,
//! paths/alloc.yaml `previewAllotmentImpact`).
//!
//! `BarPatch` and `Bar` are the `StockService::patch_bar` input and output; `ImpactPreview` is the
//! `AllocService::impact` output. The LLD names no fields; these are the smallest shapes that fit
//! (CR-049).
// The `Error` shape is fixed by 04-lld/00-error-codes §1, so result_large_err fires on the test
// impls; it is allowed here only, as in `service.rs`.
#![allow(clippy::result_large_err)]

use toolaah_types::{BarId, TradeId, Version};

use crate::dto::{Plan, UnitQty};

/// Partial edit of one bar; `None` keeps the stored value (paths/stock.yaml `patchBar`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct BarPatch {
    /// `bar_no` (paths/stock.yaml `patchBar`).
    pub bar_no: Option<String>,
    /// `weight` (paths/stock.yaml `patchBar`; core-v1.yaml `Qty`).
    pub weight: Option<UnitQty>,
}

/// One bar after an edit (paths/stock.yaml `patchBar` 200; sql/0003 `bar`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Bar {
    /// `bar.id` (sql/0003).
    pub id: BarId,
    /// `bar.bar_no` (sql/0003).
    pub bar_no: String,
    /// `bar.weight` (sql/0003; core-v1.yaml `Qty`).
    pub weight: UnitQty,
    /// Row version, sent back as `ETag` (04-lld/00-contracts-api §1).
    pub version: Version,
}

impl Bar {
    /// Builds a bar (paths/stock.yaml `patchBar` 200).
    pub fn new(id: BarId, bar_no: impl Into<String>, weight: UnitQty, version: Version) -> Bar {
        Bar {
            id,
            bar_no: bar_no.into(),
            weight,
            version,
        }
    }
}

/// Allotment before and after a proposed trade patch; nothing is written (paths/alloc.yaml
/// `previewAllotmentImpact`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImpactPreview {
    /// The trade the patch targets (paths/alloc.yaml `trade_id`).
    pub trade_id: TradeId,
    /// Allocations as stored now (sql/0003 `allocation`).
    pub current: Plan,
    /// Allocations if the patch were saved (03-hld-modules §2 M12).
    pub proposed: Plan,
}

impl ImpactPreview {
    /// Builds a preview (paths/alloc.yaml `previewAllotmentImpact` 200).
    pub fn new(trade_id: TradeId, current: Plan, proposed: Plan) -> ImpactPreview {
        ImpactPreview {
            trade_id,
            current,
            proposed,
        }
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use toolaah_types::{CommodityId, ReceiptId};

    use super::*;
    use crate::dto::{AllotRun, BarIn, Source, TradePatch, WriteCtx};
    use crate::error::{Error, ErrorCode};
    use crate::service::{AllocService, StockService};

    /// Implements only the required methods, as every pre-CR-049 impl does.
    struct Legacy;

    #[async_trait]
    impl StockService for Legacy {
        async fn receipt(
            &self,
            _: &WriteCtx,
            _: TradeId,
            _: Vec<BarIn>,
        ) -> Result<ReceiptId, Error> {
            Ok(ReceiptId::new(1))
        }
        fn tolerance(&self, _: CommodityId, _: &UnitQty) -> Result<(), Error> {
            Ok(())
        }
        async fn dup_bar(&self, _: &WriteCtx, _: BarId, _: Vec<BarIn>) -> Result<(), Error> {
            Ok(())
        }
    }

    #[async_trait]
    impl AllocService for Legacy {
        async fn commit(&self, _: &WriteCtx, _: AllotRun) -> Result<Plan, Error> {
            Ok(Plan::default())
        }
        async fn reallot(&self, _: TradeId, _: Version) -> Result<(), Error> {
            Ok(())
        }
        async fn path_b(&self, _: &WriteCtx, _: Vec<u8>) -> Result<Plan, Error> {
            Ok(Plan::default())
        }
    }

    /// Std-only block-on for the ready futures the defaults return; tokio is not a dependency.
    fn block_on<F: std::future::Future>(fut: F) -> F::Output {
        use std::task::{Context, Poll, Waker};
        let mut fut = std::pin::pin!(fut);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
                return out;
            }
            std::thread::yield_now();
        }
    }

    #[test]
    fn patch_bar_default_is_internal() {
        let ctx = WriteCtx::new(Source::Ui, "ui");
        let got = block_on(Legacy.patch_bar(
            &ctx,
            BarId::new(9001),
            Version::new(1),
            BarPatch::default(),
        ));
        assert_eq!(got.map_err(|e| e.code), Err(ErrorCode::Internal));
    }

    #[test]
    fn impact_default_is_internal() {
        let got = block_on(Legacy.impact(TradeId::new(101), TradePatch::default()));
        assert_eq!(got.map_err(|e| e.code), Err(ErrorCode::Internal));
    }
}
