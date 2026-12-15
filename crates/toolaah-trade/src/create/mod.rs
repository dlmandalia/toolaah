//! U1.14 M09 trade create (03-hld-modules §2 M09; 02-prd FR-7, FR-16, FR-17, FR-57, FR-104, FR-1).
//!
//! Covers `create` of the `TradeService` port as `TradeCreator::create`: qty > 0 (FR-16), the
//! trade-type list (FR-104), WA / UI as the only write sources (FR-1, narrowed to the service
//! check), one code path for buy and sell (FR-57), INCOMPLETE trades (FR-7, without
//! "counterparty missing") and the delivered / pending rule of `trade_delivery_v` (FR-17).
//!
//! Storage goes through the `CreateStore` seam: one `insert` is one transaction including its
//! commit, and every validation `Err` comes before it, so a rejected create writes nothing.
//! `create_in_tx` (CR-157) runs the same create on a `Tx` the caller hands in, never commits, and
//! returns the event for the caller to append after its `outbox` rows (the WA write txn).
//!
//! A trade is INCOMPLETE when the caller sends `trade_type` `INCOMPLETE` or a rate field its
//! `pricing_type` needs is missing. It is then saved with `trade_type` `INCOMPLETE` and
//! `OPEN_UNPRICED`. Otherwise `UNFIXED_MCX_LATER` starts `OPEN_UNPRICED` and the rest
//! `OPEN_PRICED` (ADR-010). Required rate fields:
//!
//! | pricing_type        | required                                                                     |
//! |---------------------|------------------------------------------------------------------------------|
//! | `FIXED_MCX`         | `premium_paise`, `mcx_paise`                                                 |
//! | `UNFIXED_MCX_LATER` | `premium_paise`                                                              |
//! | `OUTRIGHT`          | `gst_incl_price_paise`                                                       |
//! | `SPOT_USD`          | `spot_usd_oz_e4`, `spot_prem_usd_oz_e4`, `fx_usd_inr_e4`, `duty_inr_per_unit_paise` |
//!
//! The `impl TradeService`, the Postgres `CreateStore` (SQL, serial / ref, tax snapshot, dup key),
//! ledger events and "counterparty missing" (needs a contract CR) are elsewhere.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod creator;
mod delivery;
mod in_tx;
mod rules;
mod store;

pub use creator::TradeCreator;
pub use delivery::{Delivery, DeliveryStatus, delivery};
pub use in_tx::{TxCreated, create_in_tx};
pub use rules::{resolve, trade_types};
pub use store::{CreateStore, CreatedRow, NewTrade};
