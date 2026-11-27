//! U1.49 M22 `confirm` tests: trade confirmations, group notes, accountant note (AT-FR-73-a, AT-FR-88-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); fns returning it trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_73;
mod at_fr_88;
mod errors;
mod group_note;
mod port;

use std::fmt::Debug;

use toolaah_ports::{
    Error, ErrorCode, PricingType, ReallotState, Side, Trade, TradeCreate, UnitQty,
};
use toolaah_types::{CommodityId, PartyId, Qty, TradeId, Version};

/// A trade with no price fields set.
pub fn trade(side: Side, r: &str, qty_e4: i64, unit: &str) -> Trade {
    Trade::new(
        TradeId::new(1),
        r,
        Version::INITIAL,
        ReallotState::Pending,
        TradeCreate::new(
            side,
            PricingType::FixedMcx,
            "spot",
            PartyId::new(2),
            CommodityId::new(3),
            UnitQty::new(Qty::from_e4(qty_e4), unit),
        ),
    )
}

/// Asserts a typed `VALIDATION` error with a `FieldErr` at `path`, and that no value came back.
pub fn assert_validation<T: Debug>(res: Result<T, Error>, path: &str) {
    match res {
        Ok(v) => panic!("expected VALIDATION at {path}, got Ok({v:?})"),
        Err(e) => {
            assert_eq!(e.code, ErrorCode::Validation, "{e:?}");
            assert!(
                e.fields.iter().any(|f| f.path == path),
                "no field {path} in {e:?}"
            );
        }
    }
}
