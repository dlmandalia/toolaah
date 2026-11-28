//! U1.16: the M09 `TradeService::total` (FR-70, "Total N") and `TradeService::more`
//! (FR-71, "N more" / "another N") logic (03-hld-modules §2 M09; 02-prd-channels FR-70, FR-71).
//!
//! Storage goes through the [`TotalMoreStore`] seam: read a trade with its void flag and the
//! commodity's `package_qty`, set its quantity on an expected version, or insert a new trade.
//! [`TotalMore`] makes at most one store write per call, and every refusal comes before it.
//!
//! `total(ctx, id, expected, peti)` checks, in order, and returns the first failure:
//! `peti == 0` (`VALIDATION`, `peti`); unknown id (`NOT_FOUND`); `expected` not the stored
//! version (`VERSION_STALE`); a void trade (`VALIDATION`, `id`); no `package_qty`, or
//! `peti × package_qty` overflowing (`VALIDATION`, `peti`); a target below the booked qty
//! (`VALIDATION`, `peti`: a trade is never reduced). A target equal to the booked qty returns
//! the trade with no write. Otherwise the one conditional write sets qty to the target; a stale
//! report is `VERSION_STALE`.
//!
//! `more(ctx, id, peti)` copies every term of the referenced trade except qty into one insert of
//! `peti × package_qty`; the referenced trade is never written.
//!
//! The `impl TradeService`, the store implementation (transaction, ledger event, commit) and
//! the ledger events live with the wave integrator, not here.

mod service;
mod store;

pub use service::TotalMore;
pub use store::{SetQty, StoreFuture, StoredTrade, TotalMoreStore};
