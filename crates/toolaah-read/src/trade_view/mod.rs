//! CR-121 M26 trade stock view: a trade's FR-125 peti count and its allotted bars for
//! `GET /v1/trades/{id}` (02-prd-channels FR-125; 03-hld-delta-v027 SC-15; D-604).
//!
//! [`build`] is pure. It gets the peti count only from `toolaah_stock::peti::peti_count` with the
//! count blank (`entered = None`), so silver gives `ceil(qty / package_qty)` (30.0 kg -> 1,
//! 30.001 -> 2, 955 -> 32) and gold gives `None`. A stored `qty <= 0` gives `None`, not an error;
//! any other `peti_count` error is `INTERNAL`. `trade.qty_packages` is not read. The allotted bars
//! are the bars with a live allocation to the trade, `allocation.state <> 'REVERSED'` (the rule of
//! `allocation_bar_live_uq` in sql/0003 and of `trade_delivery_v.allocated_peti` in sql/0216),
//! ordered by `bar.id`. `PgTradeView` (feature `postgres`) reads both in one READ ONLY transaction.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in src/pending_delivery/mod.rs.
#![allow(clippy::result_large_err)]

#[cfg(feature = "postgres")]
mod pg;

#[cfg(feature = "postgres")]
pub use pg::PgTradeView;

use toolaah_ports::{Commodity, Error, ErrorCode, UnitQty};
use toolaah_stock::peti::peti_count;
use toolaah_types::{BarId, Qty};

/// A trade's peti count and allotted bars.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeStockView {
    /// FR-125 blank-case peti count; `None` for a commodity without a package (gold).
    pub peti_count: Option<u32>,
    /// Bars with a live allocation to the trade, by `bar.id`.
    pub allotted_bars: Vec<AllottedBar>,
}

/// One bar with a live allocation to the trade (sql/0003 `bar`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllottedBar {
    /// `bar.id`.
    pub bar_id: BarId,
    /// `bar.bar_no`, null when the bar has none.
    pub bar_no: Option<String>,
    /// `bar.weight` in the commodity's base unit.
    pub weight: UnitQty,
}

/// The view of a trade of `qty` of `commodity` with `bars` (already live and in `bar.id` order).
pub fn build(
    commodity: &Commodity,
    qty: Qty,
    bars: Vec<AllottedBar>,
) -> Result<TradeStockView, Error> {
    let peti_count = if qty.e4() <= 0 {
        None
    } else {
        peti_count(commodity, qty, None)
            .map_err(|_| Error::new(ErrorCode::Internal, "peti count failed"))?
    };
    Ok(TradeStockView {
        peti_count,
        allotted_bars: bars,
    })
}

#[cfg(test)]
mod tests {
    use toolaah_ports::{Commodity, ErrorCode, UnitQty};
    use toolaah_types::{BarId, CommodityId, Qty, Version};

    use super::{AllottedBar, build};

    fn silver() -> Commodity {
        let mut c = Commodity::new(
            CommodityId::new(1),
            "silver",
            "Silver",
            "kg",
            Qty::from_e4(0),
            true,
            Version::new(1),
        );
        c.package_name = Some("peti".to_owned());
        c.package_qty = Some(Qty::from_e4(300_000));
        c
    }

    fn gold() -> Commodity {
        Commodity::new(
            CommodityId::new(2),
            "gold",
            "Gold",
            "g",
            Qty::from_e4(0),
            true,
            Version::new(1),
        )
    }

    fn peti(c: &Commodity, e4: i64) -> Option<u32> {
        build(c, Qty::from_e4(e4), Vec::new()).unwrap().peti_count
    }

    #[test]
    fn trade_view_silver_peti_is_ceil_kg_over_30() {
        assert_eq!(peti(&silver(), 300_000), Some(1));
        assert_eq!(peti(&silver(), 300_010), Some(2));
        assert_eq!(peti(&silver(), 9_550_000), Some(32));
    }

    #[test]
    fn trade_view_gold_has_no_peti() {
        assert_eq!(peti(&gold(), 1_000_000), None);
    }

    #[test]
    fn trade_view_qty_zero_or_less_has_no_peti() {
        assert_eq!(peti(&silver(), 0), None);
        assert_eq!(peti(&silver(), -300_000), None);
        assert_eq!(peti(&gold(), 0), None);
    }

    #[test]
    fn trade_view_bad_package_is_internal() {
        let mut c = silver();
        c.package_qty = Some(Qty::from_e4(0));
        let err = build(&c, Qty::from_e4(300_000), Vec::new()).unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal);
        assert!(err.fields.is_empty(), "{err:?}");
    }

    #[test]
    fn trade_view_bars_pass_through_in_order() {
        let bars = vec![
            AllottedBar {
                bar_id: BarId::new(7),
                bar_no: Some("B-7".to_owned()),
                weight: UnitQty::new(Qty::from_e4(301_234), "kg"),
            },
            AllottedBar {
                bar_id: BarId::new(9),
                bar_no: None,
                weight: UnitQty::new(Qty::from_e4(299_000), "kg"),
            },
        ];
        let view = build(&silver(), Qty::from_e4(600_000), bars.clone()).unwrap();
        assert_eq!(view.peti_count, Some(2));
        assert_eq!(view.allotted_bars, bars);
    }
}
